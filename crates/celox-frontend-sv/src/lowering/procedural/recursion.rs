//! Expand tail calls and bounded recursive descents into loops before
//! assigning activation storage or numbering the suspension points.
use super::*;
use sv::ir::{Expr as SourceExpr, LValue, LoopKind, ParamDirection, Stmt};

/// A tail call with a single changing input needs no return stack. Re-enter
/// through the same loop header, including after a wait or a joined fork.
/// A detached child can still see the old input, so bind a fresh cell then.
pub(in crate::lowering) fn task_body<'a>(
    task: &'a sv::ir::Subroutine,
    saved: Option<&SourceExpr>,
) -> Option<std::borrow::Cow<'a, [Stmt]>> {
    use std::borrow::Cow;
    let body = task.body.as_slice();
    let (prefix, condition, before, tail, other) = match body {
        [
            prefix @ ..,
            Stmt::If {
                condition,
                then_body,
                else_body,
            },
        ] if !then_body.is_empty() => {
            let (tail, before) = then_body.split_last()?;
            (prefix, Some(condition), before, tail, else_body.as_slice())
        }
        [prefix @ .., tail @ Stmt::Call { .. }] => (prefix, None, &[][..], tail, &[][..]),
        _ => return Some(Cow::Borrowed(body)),
    };
    let Stmt::Call {
        name,
        args,
        arg_order,
    } = tail
    else {
        return Some(Cow::Borrowed(body));
    };
    if *name != task.name {
        return Some(Cow::Borrowed(body));
    }
    if !arg_order.is_sorted() || args.len() != task.params.len() {
        return None;
    }
    let mut update = None;
    for (arg, formal) in args.iter().zip(&task.params) {
        let value = arg.as_ref()?;
        if matches!(value, SourceExpr::Ident(var) if *var == formal.name) {
            continue;
        }
        if update.is_some() || formal.direction != ParamDirection::Input {
            return None;
        }
        update = Some((&formal.name, value));
    }
    let (formal, value) = update?;
    let mut steps = before.to_vec();
    if let Some(read @ SourceExpr::Ident(temp)) = saved {
        steps.push(Stmt::Assign {
            lhs: LValue::Ident(temp.clone()),
            rhs: value.clone(),
            nonblocking: false,
        });
        steps.push(Stmt::Local {
            name: formal.clone(),
            init: Some(read.clone()),
        });
    } else {
        steps.push(Stmt::Assign {
            lhs: LValue::Ident(formal.clone()),
            rhs: value.clone(),
            nonblocking: false,
        });
    }
    let mut iteration = prefix.to_vec();
    if let Some(condition) = condition {
        let mut exit = other.to_vec();
        exit.push(Stmt::Break);
        iteration.push(Stmt::If {
            condition: condition.clone(),
            then_body: steps,
            else_body: exit,
        });
    } else {
        iteration.extend(steps);
    }
    Some(Cow::Owned(vec![Stmt::Loop {
        kind: LoopKind::Forever,
        init: Vec::new(),
        condition: None,
        step: Vec::new(),
        body: iteration,
    }]))
}

/// A descending automatic function with invariant inputs can use two
/// loops instead of expanding a recursive call graph. Open a fresh cell
/// on each return so a detached child retains that invocation's argument.
pub(in crate::lowering) struct Descent<'a> {
    pub count: &'a SourceExpr,
    counter: &'a String,
    decrement: SourceExpr,
    prefix: &'a [Stmt],
    suffix: &'a [Stmt],
}

pub(in crate::lowering) fn descent<'a>(
    calls: &impl CallDefinitions,
    task: &'a sv::ir::Subroutine,
) -> Option<Descent<'a>> {
    use sv::ir::{BinaryOp as B, Expr as E};
    if !task.automatic
        || task.return_type.is_some()
        || task
            .params
            .iter()
            .any(|p| p.direction != ParamDirection::Input)
    {
        return None;
    }
    let at = task
        .body
        .iter()
        .position(|s| matches!(s, Stmt::If { .. }))?;
    let (prefix, rest) = task.body.split_at(at);
    let [
        Stmt::If {
            condition:
                E::Binary {
                    left,
                    op: B::Gt,
                    right,
                },
            then_body,
            else_body,
        },
        suffix @ ..,
    ] = rest
    else {
        return None;
    };
    let [
        Stmt::Call {
            name,
            args,
            arg_order,
        },
    ] = then_body.as_slice()
    else {
        return None;
    };
    let E::Ident(counter) = left.as_ref() else {
        return None;
    };
    if name != &task.name
        || !else_body.is_empty()
        || !matches!(&**right,E::Literal(n) if n=="0")
        || !arg_order.is_sorted()
        || args.len() != task.params.len()
        || !prefix.iter().all(|s| {
            matches!(
                s,
                Stmt::Assign {
                    nonblocking: false,
                    ..
                }
            )
        })
        || task
            .automatic_locals
            .iter()
            .any(|n| !task.params.iter().any(|p| p.name == *n))
    {
        return None;
    }
    let mut written = HashSet::default();
    for body in [prefix, suffix] {
        kernel_written_names(
            calls,
            body,
            &mut written,
            &mut HashSet::default(),
            0,
            &mut None,
        );
    }
    let mut update = None;
    for (p, arg) in task.params.iter().zip(args) {
        let value = arg.as_ref()?;
        if written.contains(&p.name) {
            return None;
        }
        if p.name == *counter {
            let E::Binary {
                left,
                op: B::Sub,
                right,
            } = value
            else {
                return None;
            };
            if !matches!(left.as_ref(),E::Ident(n) if n==counter)
                || !matches!(right.as_ref(),E::Literal(n) if n=="1")
            {
                return None;
            }
            update = Some(value.clone());
        } else if !matches!(value,E::Ident(n) if *n==p.name) {
            return None;
        }
    }
    let decrement = update?;

    Some(Descent {
        count: left,
        counter,
        decrement,
        prefix,
        suffix,
    })
}

impl Descent<'_> {
    pub fn expand(self, scratch: String) -> Vec<Stmt> {
        use sv::ir::{BinaryOp as B, Expr as E};
        let Self {
            count,
            counter,
            decrement,
            prefix,
            suffix,
        } = self;
        let saved = E::Ident(scratch.clone());
        let mut down = prefix.to_vec();
        down.push(Stmt::Assign {
            lhs: LValue::Ident(counter.clone()),
            rhs: decrement,
            nonblocking: false,
        });
        let mut up = vec![
            Stmt::Assign {
                lhs: LValue::Ident(scratch.clone()),
                rhs: E::Binary {
                    left: Box::new(count.clone()),
                    op: B::Add,
                    right: Box::new(E::Literal("1".into())),
                },
                nonblocking: false,
            },
            Stmt::Local {
                name: counter.clone(),
                init: Some(saved.clone()),
            },
        ];
        up.extend_from_slice(suffix);
        // Repeat captures its count at entry, so the second loop can reuse
        // the saved count to carry the value across the change of binding.
        let repeat = |body| Stmt::Loop {
            kind: LoopKind::Repeat(saved.clone()),
            init: Vec::new(),
            condition: None,
            step: Vec::new(),
            body,
        };
        let mut result = vec![repeat(down)];
        result.extend_from_slice(prefix);
        result.extend_from_slice(suffix);
        result.push(repeat(up));
        result
    }
}
