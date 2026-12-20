//! Bottom-up expression traversal for select normalization. Even a single
//! assignment may contain thousands of binary terms. Keep traversal and
//! reconstruction off the compiler thread's stack.

use super::sv::ir::{BinaryOp, Callee, Expr, SystemFunction};

enum Visit<'a> {
    Enter(&'a Expr, bool),
    Leave(&'a Expr, bool, usize),
}

type Rewrite<'a> = dyn FnMut(&Expr, bool, Option<Expr>) -> Option<Expr> + 'a;

/// Return a replacement only when at least one select changed. An unchanged
/// subtree needs no allocation unless an ancestor actually needs rebuilding.
pub(super) fn rewrite(
    expr: &Expr,
    four_state: bool,
    mut f: impl FnMut(&Expr, bool, Option<Expr>) -> Option<Expr>,
) -> Option<Expr> {
    walk(expr, four_state, Some(&mut f))
}

fn walk<'a>(
    expr: &'a Expr,
    four_state: bool,
    mut rewrite: Option<&mut Rewrite<'_>>,
) -> Option<Expr> {
    let mut work = vec![Visit::Enter(expr, four_state)];
    let mut results = Vec::<Option<Expr>>::new();
    while let Some(visit) = work.pop() {
        match visit {
            Visit::Enter(expr, four) => {
                if matches!(expr, Expr::Ident(_) | Expr::Literal(_)) {
                    results.push(rewrite.is_none().then(|| expr.clone()));
                    continue;
                }
                // Keep missing logic lanes as X until the comparison observes
                // the masks, even for a two-state destination (11.5.1, 11.4.5).
                let four = four
                    || matches!(
                        expr,
                        Expr::Binary {
                            op: BinaryOp::EqCase | BinaryOp::NeCase,
                            ..
                        } | Expr::Call {
                            callee: Callee::System(SystemFunction::Isunknown),
                            ..
                        }
                    );
                work.push(Visit::Leave(expr, four, results.len()));
                // Visit last operands first, so popping their results below
                // consumes them in source order.
                let mut push = |child: &'a Expr| work.push(Visit::Enter(child, four));
                match expr {
                    Expr::Select { expr, .. }
                    | Expr::Resize { expr, .. }
                    | Expr::Unary { expr, .. } => push(expr),
                    Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => {
                        parts.iter().for_each(push)
                    }
                    Expr::Binary { left, right, .. } => {
                        push(left);
                        push(right);
                    }
                    Expr::Mux {
                        condition,
                        then_expr,
                        else_expr,
                    } => {
                        push(condition);
                        push(then_expr);
                        push(else_expr);
                    }
                    Expr::Inside { expr, items } => {
                        push(expr);
                        items.iter().flat_map(|item| item.exprs()).for_each(push);
                    }
                    Expr::Call { args, .. } => args.iter().flatten().for_each(push),
                    Expr::Ident(_) | Expr::Literal(_) => unreachable!(),
                }
            }
            Visit::Leave(expr, four, start) => {
                let replacement = if let Some(f) = &mut rewrite
                    && matches!(expr, Expr::Select { .. })
                {
                    f(expr, four, results.pop().expect("select operand"))
                } else if rewrite.is_some() && !results[start..].iter().any(Option::is_some) {
                    results.truncate(start);
                    None
                } else {
                    // A changed sibling can force a copy of another deep tree.
                    // Copy mode builds every node without invoking the rewrite.
                    Some(rebuild(expr, |child| {
                        results
                            .pop()
                            .expect("operand")
                            .unwrap_or_else(|| walk(child, false, None).expect("copied operand"))
                    }))
                };
                debug_assert_eq!(results.len(), start);
                results.push(replacement);
            }
        }
    }
    results.pop().expect("root expression")
}

fn rebuild(expr: &Expr, mut next: impl FnMut(&Expr) -> Expr) -> Expr {
    match expr {
        Expr::Select {
            expr,
            msb,
            lsb,
            signed,
        } => Expr::Select {
            expr: Box::new(next(expr)),
            msb: msb.clone(),
            lsb: lsb.clone(),
            signed: *signed,
        },
        Expr::Resize {
            expr,
            width,
            signed,
        } => Expr::Resize {
            expr: Box::new(next(expr)),
            width: *width,
            signed: *signed,
        },
        Expr::Unary { op, expr } => Expr::Unary {
            op: *op,
            expr: Box::new(next(expr)),
        },
        Expr::Binary { left, op, right } => Expr::Binary {
            left: Box::new(next(left)),
            op: *op,
            right: Box::new(next(right)),
        },
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => Expr::Mux {
            condition: Box::new(next(condition)),
            then_expr: Box::new(next(then_expr)),
            else_expr: Box::new(next(else_expr)),
        },
        Expr::Concat(parts) => Expr::Concat(parts.iter().map(next).collect()),
        Expr::RepeatConcat { count, parts } => Expr::RepeatConcat {
            count: count.clone(),
            parts: parts.iter().map(next).collect(),
        },
        Expr::Inside { expr, items } => Expr::Inside {
            expr: Box::new(next(expr)),
            items: items.iter().map(|item| item.map(&mut next)).collect(),
        },
        Expr::Call {
            callee,
            args,
            arg_order,
        } => Expr::Call {
            callee: callee.clone(),
            args: args.iter().map(|arg| arg.as_ref().map(&mut next)).collect(),
            arg_order: arg_order.clone(),
        },
        Expr::Ident(_) | Expr::Literal(_) => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::out_of_range_constant_selects;
    use super::*;
    use crate::lowering::{HashMap, SourceVarId, SvVariable, VariableNames};
    use celox_sv_analyzer::ir::ConstExpr;

    #[test]
    fn deep_expression_rewrites_and_copies_operands_on_a_small_stack() {
        let mut variables = HashMap::default();
        let mut names = VariableNames::default();
        let id = SourceVarId(0);
        names.insert("v".to_owned(), id);
        variables.insert(id, SvVariable::temporary("v".to_owned(), 4, false, true));
        let chain = |mut value| {
            for _ in 0..4096 {
                value = Expr::Binary {
                    left: Box::new(value),
                    op: BinaryOp::BitOr,
                    right: Box::new(Expr::Literal("1'b0".into())),
                };
            }
            value
        };
        let bit = Expr::Select {
            expr: Box::new(Expr::Ident("v".into())),
            msb: ConstExpr::Literal("8".into()),
            lsb: ConstExpr::Literal("8".into()),
            signed: false,
        };
        let expr = Expr::Binary {
            op: BinaryOp::EqCase,
            left: Box::new(chain(bit)),
            right: Box::new(chain(Expr::Literal("1'b1".into()))),
        };
        let result = std::thread::scope(|scope| {
            std::thread::Builder::new()
                .stack_size(256 * 1024)
                .spawn_scoped(scope, || {
                    out_of_range_constant_selects(
                        &expr,
                        &variables,
                        &names,
                        &HashMap::default(),
                        &HashMap::default(),
                        false,
                        true,
                    )
                })
                .unwrap()
                .join()
                .unwrap()
        })
        .unwrap();
        let peel = |mut operand: Expr| {
            while let Expr::Binary { left, right, .. } = operand {
                assert!(matches!(*right, Expr::Literal(ref s) if s=="1'b0"));
                operand = *left;
            }
            operand
        };
        let Expr::Binary { left, right, .. } = result else {
            panic!("expected the comparison")
        };
        assert!(
            matches!(peel(*left),Expr::Concat(ref bits) if matches!(&bits[..], [Expr::Literal(x)] if x=="1'bx"))
        );
        assert!(matches!(peel(*right),Expr::Literal(ref x) if x=="1'b1"));
        // Avoid recursive destruction of the input on the test harness stack.
        if let Expr::Binary { left, right, .. } = expr {
            peel(*left);
            peel(*right);
        }
    }
}
