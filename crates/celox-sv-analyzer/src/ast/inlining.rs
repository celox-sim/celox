//! Function-call expansion and expression identifier substitution.

use super::*;
use crate::system_functions::CoverageOp;

pub(super) fn expr_signedness(
    expr: &Expr,
    identifiers: &impl Signedness,
    functions: &HashMap<String, Function>,
) -> Option<bool> {
    expr_signedness_with_return_types(expr, identifiers, functions, &HashMap::default())
}

pub(super) fn expr_signedness_with_return_types(
    expr: &Expr,
    identifiers: &impl Signedness,
    functions: &HashMap<String, Function>,
    function_return_types: &HashMap<String, FunctionReturnMetadata>,
) -> Option<bool> {
    expr_signedness_inner(expr, identifiers, functions, function_return_types, None)
}

pub(super) fn expr_signedness_with_constant_functions(
    expr: &Expr,
    identifiers: &impl Signedness,
    functions: &HashMap<String, Function>,
    function_return_types: &HashMap<String, FunctionReturnMetadata>,
    constant_functions: &const_functions::ConstantFunctions,
    const_env: &ConstEnv,
) -> Option<bool> {
    expr_signedness_inner(
        expr,
        identifiers,
        functions,
        function_return_types,
        Some((constant_functions, const_env)),
    )
}

fn expr_signedness_inner(
    expr: &Expr,
    identifiers: &impl Signedness,
    functions: &HashMap<String, Function>,
    function_return_types: &HashMap<String, FunctionReturnMetadata>,
    constant_functions: Option<(&const_functions::ConstantFunctions, &ConstEnv)>,
) -> Option<bool> {
    match expr {
        Expr::Ident(name) => identifiers.signedness(name),
        Expr::Literal(literal) => typecheck::integral_literal_type_metadata(literal)
            .map(|(_, signed)| signed)
            .or_else(|| {
                (literal.contains(['.', 'e', 'E'])
                    && literal.replace('_', "").parse::<f64>().is_ok())
                .then_some(true)
            }),
        Expr::Select { signed, .. } => Some(*signed),
        Expr::Concat(_) | Expr::RepeatConcat { .. } => Some(false),
        Expr::Resize { signed, .. } => Some(*signed),
        Expr::Unary { op, expr } => {
            if matches!(
                op,
                UnaryOp::LogicNot | UnaryOp::RedAnd | UnaryOp::RedOr | UnaryOp::RedXor
            ) {
                Some(false)
            } else {
                expr_signedness_inner(
                    expr,
                    identifiers,
                    functions,
                    function_return_types,
                    constant_functions,
                )
            }
        }
        Expr::Binary { left, op, right } => {
            if matches!(
                op,
                BinaryOp::LogicAnd
                    | BinaryOp::LogicOr
                    | BinaryOp::Eq
                    | BinaryOp::Ne
                    | BinaryOp::EqCase
                    | BinaryOp::NeCase
                    | BinaryOp::EqWildcard
                    | BinaryOp::NeWildcard
                    | BinaryOp::Lt
                    | BinaryOp::Le
                    | BinaryOp::Gt
                    | BinaryOp::Ge
            ) {
                Some(false)
            } else if matches!(
                op,
                BinaryOp::Shl | BinaryOp::Shr | BinaryOp::Sar | BinaryOp::Pow
            ) {
                expr_signedness_inner(
                    left,
                    identifiers,
                    functions,
                    function_return_types,
                    constant_functions,
                )
            } else {
                Some(
                    expr_signedness_inner(
                        left,
                        identifiers,
                        functions,
                        function_return_types,
                        constant_functions,
                    )? && expr_signedness_inner(
                        right,
                        identifiers,
                        functions,
                        function_return_types,
                        constant_functions,
                    )?,
                )
            }
        }
        // The internal zero-divisor arm represents an unknown value of the
        // guarded operation's type, not a separate source-language operand.
        Expr::Mux {
            then_expr,
            else_expr,
            ..
        } if matches!(&**then_expr, Expr::Literal(text) if text == crate::DIV_ZERO_UNKNOWN_LITERAL)
            || virtual_interfaces::is_placeholder_read(then_expr, else_expr) =>
        {
            expr_signedness_inner(
                else_expr,
                identifiers,
                functions,
                function_return_types,
                constant_functions,
            )
        }
        Expr::Mux {
            then_expr,
            else_expr,
            ..
        } => Some(
            expr_signedness_inner(
                then_expr,
                identifiers,
                functions,
                function_return_types,
                constant_functions,
            )? && expr_signedness_inner(
                else_expr,
                identifiers,
                functions,
                function_return_types,
                constant_functions,
            )?,
        ),
        Expr::Inside { .. } => Some(false),
        Expr::Call {
            callee: Callee::System(function),
            ..
        } => function.result_type().map(|(_, signed)| signed),
        Expr::Call {
            callee: Callee::String(op),
            ..
        } => Some(op.result_type().1),
        Expr::Call {
            callee: Callee::Checked { signed, .. } | Callee::Lookup { signed, .. },
            ..
        } => Some(*signed),
        Expr::Call {
            callee: Callee::Object(op),
            ..
        } => Some(op.result_type().1),
        Expr::Call {
            callee: Callee::Stream(_) | Callee::ElementConditional(_),
            ..
        } => Some(false),
        Expr::Call {
            callee: Callee::Subroutine(name),
            ..
        } => functions
            .get(name)
            .map(|function| function.return_signed)
            .or_else(|| {
                function_return_types
                    .get(name)
                    .map(|metadata| metadata.signed)
            })
            .or_else(|| {
                let (constant_functions, const_env) = constant_functions?;
                constant_functions
                    .return_type(name, const_env)
                    .map(|ty| ty.signed)
            }),
    }
}

/// Whether a call of `callee` only reads: a container element, size or
/// membership, an object property, a string operation or an enumeration
/// lookup.
pub(super) fn reads_only(callee: &Callee) -> bool {
    match callee {
        Callee::System(
            SystemFunction::Bitstoreal
            | SystemFunction::Bitstoshortreal
            | SystemFunction::Realtobits
            | SystemFunction::Shortrealtobits,
        )
        | Callee::String(_)
        | Callee::Lookup { .. }
        | Callee::Stream(_)
        | Callee::ElementConditional(_) => true,
        Callee::Subroutine(name)
            if name.ends_with("::$type") && super::covergroups::is_class(name) =>
        {
            true
        }
        Callee::Object(op) => matches!(
            **op,
            ObjectOp::RecordArrayBits(_)
                | ObjectOp::Load(_)
                | ObjectOp::Unbox(_)
                | ObjectOp::Coverage(
                    CoverageOp::GetOption { .. }
                        | CoverageOp::GetTypeOption { .. }
                        | CoverageOp::InstCoverage { .. }
                        | CoverageOp::TypeCoverage { .. }
                        | CoverageOp::Overall
                )
                | ObjectOp::Container {
                    op: ContainerOp::Get
                        | ContainerOp::Size
                        | ContainerOp::Exists
                        | ContainerOp::Position { .. },
                    ..
                }
        ),
        _ => false,
    }
}

/// Whether evaluating select position `expr` calls anything that does not
/// only read (see [`reads_only`]).
pub(super) fn effectful_position(expr: &ConstExpr) -> bool {
    let constant = effectful_position;
    match expr {
        ConstExpr::Function { callee, args, .. } => {
            !reads_only(callee) || args.iter().any(constant)
        }
        ConstExpr::SelectRange { expr, msb, lsb, .. } => {
            constant(expr) || constant(msb) || constant(lsb)
        }
        ConstExpr::Select { expr, bit } => constant(expr) || constant(bit),
        ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => constant(expr),
        ConstExpr::Binary { left, right, .. } => constant(left) || constant(right),
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => constant(condition) || constant(then_expr) || constant(else_expr),
        ConstExpr::Literal(_) | ConstExpr::Ident(_) => false,
    }
}

/// Whether evaluating `expr` calls anything that does not only read (see
/// [`reads_only`]), also in the positions of a select.
pub(super) fn effectful(expr: &Expr) -> bool {
    effectful_except(expr, |_, _| false)
}

/// A driver can observe a function through its arguments if evaluating
/// the function neither reads hidden state nor has visible side effects.
pub(super) fn driver_call(
    callee: &Callee,
    args: &[Option<Expr>],
    subroutines: &[Subroutine],
) -> bool {
    let Callee::Subroutine(name) = callee else {
        return matches!(
            callee,
            Callee::System(SystemFunction::Rtoi | SystemFunction::Itor)
        );
    };
    let Some(f) = subroutines.iter().find(|f| &f.name == name) else {
        return false;
    };
    if f.is_task || !f.persistent_locals.is_empty() {
        return false;
    }
    for (i, param) in f.params.iter().enumerate() {
        if param.direction != crate::procedural::ParamDirection::Input {
            return false;
        }
        if args.get(i).is_none_or(Option::is_none) {
            let Some(default) = &param.default else {
                return false;
            };
            let mut reads = false;
            procedural_assigns::reads(default, &mut |_| reads = true);
            if reads || effectful(default) {
                return false;
            }
        }
    }
    let result = match f.body.as_slice() {
        [Stmt::Return(Some(value))] => value,
        [
            Stmt::Assign {
                lhs: LValue::Ident(target),
                rhs,
                nonblocking: false,
            },
        ] if Some(target) == f.return_var.as_ref() => rhs,
        _ => return false,
    };
    let mut external = false;
    procedural_assigns::reads(result, &mut |name| {
        external |= !f.params.iter().any(|param| param.name == name);
    });
    !external && !effectful(result)
}

pub(super) fn effectful_except(
    expr: &Expr,
    allowed: impl Fn(&Callee, &[Option<Expr>]) -> bool,
) -> bool {
    let constant = effectful_position;
    let mut pending = vec![expr];
    while let Some(expr) = pending.pop() {
        match expr {
            Expr::Call { callee, args, .. } => {
                if !reads_only(callee) && !allowed(callee, args) {
                    return true;
                }
                pending.extend(args.iter().flatten());
            }
            Expr::Select { expr, msb, lsb, .. } => {
                if constant(msb) || constant(lsb) {
                    return true;
                }
                pending.push(expr)
            }
            Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => pending.push(expr),
            Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => pending.extend(parts),
            Expr::Binary { left, right, .. } => {
                pending.push(left);
                pending.push(right);
            }
            Expr::Mux {
                condition,
                then_expr,
                else_expr,
            } => {
                pending.push(condition);
                pending.push(then_expr);
                pending.push(else_expr);
            }
            Expr::Inside { expr, items } => {
                pending.push(expr);
                for item in items {
                    match item {
                        InsideItem::Value(value) => pending.push(value),
                        InsideItem::Range { low, high } => {
                            pending.push(low);
                            pending.push(high);
                        }
                    }
                }
            }
            Expr::Ident(_) | Expr::Literal(_) => {}
        }
    }
    false
}

/// Whether `expr` calls a subroutine, which may have side effects.
pub(super) fn calls_subroutine(expr: &Expr) -> bool {
    fn constant(expr: &ConstExpr) -> bool {
        match expr {
            ConstExpr::Function { callee, args, .. } => {
                (callee.subroutine().is_some() || matches!(callee, Callee::Checked { .. }))
                    || args.iter().any(constant)
            }
            ConstExpr::SelectRange { expr, msb, lsb, .. } => {
                constant(expr) || constant(msb) || constant(lsb)
            }
            ConstExpr::Select { expr, bit } => constant(expr) || constant(bit),
            ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => constant(expr),
            ConstExpr::Binary { left, right, .. } => constant(left) || constant(right),
            ConstExpr::Mux {
                condition,
                then_expr,
                else_expr,
            } => constant(condition) || constant(then_expr) || constant(else_expr),
            ConstExpr::Literal(_) | ConstExpr::Ident(_) => false,
        }
    }
    match expr {
        Expr::Call { callee, args, .. } => {
            callee.subroutine().is_some()
                || matches!(callee, Callee::Checked { .. })
                || args.iter().flatten().any(calls_subroutine)
        }
        Expr::Ident(_) | Expr::Literal(_) => false,
        Expr::Select { expr, msb, lsb, .. } => {
            calls_subroutine(expr) || constant(msb) || constant(lsb)
        }
        Expr::Concat(parts) => parts.iter().any(calls_subroutine),
        Expr::RepeatConcat { count, parts } => {
            constant(count) || parts.iter().any(calls_subroutine)
        }
        Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => calls_subroutine(expr),
        Expr::Binary { left, right, .. } => calls_subroutine(left) || calls_subroutine(right),
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            calls_subroutine(condition)
                || calls_subroutine(then_expr)
                || calls_subroutine(else_expr)
        }
        Expr::Inside { expr, items } => {
            calls_subroutine(expr)
                || items
                    .iter()
                    .any(|item| item.exprs().into_iter().any(calls_subroutine))
        }
    }
}

pub(super) fn expand_expr_calls(
    expr: Expr,
    functions: &HashMap<String, Function>,
    expression_signedness: &impl Signedness,
    depth: usize,
    apply_return_type: bool,
) -> Expr {
    if functions.is_empty() || depth > 32 {
        return expr;
    }
    match expr {
        Expr::Ident(name) => Expr::Ident(name),
        Expr::Literal(value) => Expr::Literal(value),
        Expr::Select {
            expr,
            msb,
            lsb,
            signed,
        } => Expr::Select {
            expr: Box::new(expand_expr_calls(
                *expr,
                functions,
                expression_signedness,
                depth,
                apply_return_type,
            )),
            msb,
            lsb,
            signed,
        },
        Expr::Concat(parts) => Expr::Concat(
            parts
                .into_iter()
                .map(|part| {
                    expand_expr_calls(
                        part,
                        functions,
                        expression_signedness,
                        depth,
                        apply_return_type,
                    )
                })
                .collect(),
        ),
        Expr::RepeatConcat { count, parts } => Expr::RepeatConcat {
            count,
            parts: parts
                .into_iter()
                .map(|part| {
                    expand_expr_calls(
                        part,
                        functions,
                        expression_signedness,
                        depth,
                        apply_return_type,
                    )
                })
                .collect(),
        },
        Expr::Resize {
            expr,
            width,
            signed,
        } => Expr::Resize {
            expr: Box::new(expand_expr_calls(
                *expr,
                functions,
                expression_signedness,
                depth,
                apply_return_type,
            )),
            width,
            signed,
        },
        Expr::Unary { op, expr } => Expr::Unary {
            op,
            expr: Box::new(expand_expr_calls(
                *expr,
                functions,
                expression_signedness,
                depth,
                apply_return_type,
            )),
        },
        Expr::Binary { left, op, right } => Expr::Binary {
            left: Box::new(expand_expr_calls(
                *left,
                functions,
                expression_signedness,
                depth,
                apply_return_type,
            )),
            op,
            right: Box::new(expand_expr_calls(
                *right,
                functions,
                expression_signedness,
                depth,
                apply_return_type,
            )),
        },
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => Expr::Mux {
            condition: Box::new(expand_expr_calls(
                *condition,
                functions,
                expression_signedness,
                depth,
                apply_return_type,
            )),
            then_expr: Box::new(expand_expr_calls(
                *then_expr,
                functions,
                expression_signedness,
                depth,
                apply_return_type,
            )),
            else_expr: Box::new(expand_expr_calls(
                *else_expr,
                functions,
                expression_signedness,
                depth,
                apply_return_type,
            )),
        },
        Expr::Inside { expr, items } => Expr::Inside {
            expr: Box::new(expand_expr_calls(
                *expr,
                functions,
                expression_signedness,
                depth,
                apply_return_type,
            )),
            items: items
                .into_iter()
                .map(|item| {
                    item.map(&mut |operand| {
                        expand_expr_calls(
                            operand,
                            functions,
                            expression_signedness,
                            depth,
                            apply_return_type,
                        )
                    })
                })
                .collect(),
        },
        Expr::Call {
            callee,
            args,
            arg_order,
        } => {
            let args = args
                .into_iter()
                .map(|arg| {
                    arg.map(|arg| {
                        expand_expr_calls(
                            arg,
                            functions,
                            expression_signedness,
                            depth,
                            apply_return_type,
                        )
                    })
                })
                .collect::<Vec<_>>();
            let Some(function) = callee.subroutine().and_then(|name| functions.get(name)) else {
                return Expr::Call {
                    callee,
                    args,
                    arg_order,
                };
            };
            let Some(function_body) = &function.body else {
                return Expr::Call {
                    callee,
                    args,
                    arg_order,
                };
            };
            // Inlining copies or drops an argument with its parameter, and
            // copies the calls of the body with their sites; a subroutine call
            // in either runs once per evaluation instead.
            if function.params.len() != args.len()
                || args.iter().any(Option::is_none)
                || args.iter().flatten().any(calls_subroutine)
            {
                return Expr::Call {
                    callee,
                    args,
                    arg_order,
                };
            }
            let call_args = args.clone();
            let env = function
                .params
                .iter()
                .zip(args.into_iter().flatten())
                .map(|(param, arg)| {
                    let mut arg = if apply_return_type && let Some(width) = param.width {
                        let assigned = Expr::Resize {
                            signed: expr_signedness(&arg, expression_signedness, functions)
                                .unwrap_or(false),
                            expr: Box::new(arg),
                            width,
                        };
                        Expr::Resize {
                            expr: Box::new(assigned),
                            width,
                            signed: param.signed,
                        }
                    } else {
                        arg
                    };
                    if param.is_2state {
                        arg = Expr::Unary {
                            op: UnaryOp::ToTwoState,
                            expr: Box::new(arg),
                        };
                    }
                    (param.name.clone(), arg)
                })
                .collect::<HashMap<_, _>>();
            let body = substitute_expr_idents(function_body.clone(), &env);
            let expanded = expand_expr_calls(
                body,
                functions,
                expression_signedness,
                depth + 1,
                apply_return_type,
            );
            if calls_subroutine(&expanded) {
                return Expr::Call {
                    arg_order,
                    callee,
                    args: call_args,
                };
            }
            let mut expanded = if apply_return_type && let Some(width) = function.return_width {
                let expression_signed =
                    expr_signedness(&expanded, expression_signedness, functions).unwrap_or(false);
                let assigned = if expression_signed == function.return_signed {
                    expanded
                } else {
                    Expr::Resize {
                        signed: expression_signed,
                        expr: Box::new(expanded),
                        width,
                    }
                };
                Expr::Resize {
                    expr: Box::new(assigned),
                    width,
                    signed: function.return_signed,
                }
            } else {
                expanded
            };
            if function.return_is_2state {
                expanded = Expr::Unary {
                    op: UnaryOp::ToTwoState,
                    expr: Box::new(expanded),
                };
            }
            expanded
        }
    }
}

pub(super) fn substitute_expr_idents(mut expr: Expr, env: &HashMap<String, Expr>) -> Expr {
    fn substitute(expr: &mut Expr, env: &HashMap<String, Expr>) {
        if let Expr::Ident(name) = expr {
            if let Some(value) = env.get(name) {
                *expr = value.clone();
            }
        } else {
            expr.for_each_operand_mut(|operand| substitute(operand, env));
        }
    }

    if !env.is_empty() {
        substitute(&mut expr, env);
    }
    expr
}
