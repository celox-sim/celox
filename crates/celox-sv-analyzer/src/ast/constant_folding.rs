//! Constant mux simplification and four-state literal folding.

use super::*;

#[cfg(test)]
mod tests;

/// The widest constant that a construct builds bit by bit or element by
/// element, such as a replication or a select node per bit.
pub(super) const MAX_CONSTANT_CONCAT_BITS: usize = 65_536;

/// The widest constant value, such as a parameter or the concatenation that
/// gives one. IEEE 1800-2023 lets an implementation limit the width of a
/// vector to no less than 65536 bits (6.9.1, 7.4.1); a value is held as one
/// integer, so this limit is higher, but still rejects a runaway width
/// before it is materialized.
pub(crate) const MAX_CONSTANT_VALUE_BITS: usize = 1 << 20;

/// IEEE 1800-2023 11.4.13: wildcard equality is only for integral pairs.
pub(super) fn inside_value(
    selector: &ConstExpr,
    item: ConstExpr,
    functions: Option<&const_functions::ConstantFunctions>,
) -> ConstExpr {
    let real = |operand| typecheck::const_expr_has_real_type_with(operand, functions);
    let op = if real(selector) || real(&item) {
        BinaryOp::Eq
    } else {
        BinaryOp::EqWildcard
    };
    ConstExpr::Binary {
        left: Box::new(selector.clone()),
        op,
        right: Box::new(item),
    }
}

/// Membership in a constant range (11.4.13). Missing endpoints are open.
pub(super) fn inside_range(
    selector: &ConstExpr,
    low: Option<ConstExpr>,
    high: Option<ConstExpr>,
) -> ConstExpr {
    let binary = |left, op, right| ConstExpr::Binary {
        left: Box::new(left),
        op,
        right: Box::new(right),
    };
    let in_selector_context = |bound: ConstExpr| ConstExpr::Mux {
        condition: Box::new(ConstExpr::Literal("1'b0".into())),
        then_expr: Box::new(selector.clone()),
        else_expr: Box::new(bound),
    };
    match (low, high) {
        (Some(low), Some(high)) => binary(
            binary(
                in_selector_context(low.clone()),
                BinaryOp::Le,
                in_selector_context(high.clone()),
            ),
            BinaryOp::LogicAnd,
            binary(
                binary(selector.clone(), BinaryOp::Ge, low),
                BinaryOp::LogicAnd,
                binary(selector.clone(), BinaryOp::Le, high),
            ),
        ),
        (Some(low), None) => binary(selector.clone(), BinaryOp::Ge, low),
        (None, Some(high)) => binary(selector.clone(), BinaryOp::Le, high),
        (None, None) => binary(selector.clone(), BinaryOp::Eq, selector.clone()),
    }
}

pub(super) fn simplify_constant_mux_conditions(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expr: Expr,
    const_env: &ConstEnv,
) -> Expr {
    let functions = &tree.functions;
    match expr {
        Expr::Select {
            expr,
            msb,
            lsb,
            signed,
        } => Expr::Select {
            expr: Box::new(simplify_constant_mux_conditions(
                tree, session, *expr, const_env,
            )),
            msb,
            lsb,
            signed,
        },
        Expr::Concat(parts) => Expr::Concat(
            parts
                .into_iter()
                .map(|part| simplify_constant_mux_conditions(tree, session, part, const_env))
                .collect(),
        ),
        Expr::RepeatConcat { count, parts } => Expr::RepeatConcat {
            count,
            parts: parts
                .into_iter()
                .map(|part| simplify_constant_mux_conditions(tree, session, part, const_env))
                .collect(),
        },
        Expr::Resize {
            expr,
            width,
            signed,
        } => {
            let expr = simplify_constant_mux_conditions(tree, session, *expr, const_env);
            if let Some(constant) = expr_to_const(session, expr.clone()) {
                let parameter_types = parameter_types_from_const_env(const_env)
                    .into_iter()
                    .map(|(name, r#type)| (name, (r#type.width, r#type.signed)))
                    .collect();
                if let Some(literal) = typecheck::context_size_const_integral_literal(
                    &constant,
                    const_env,
                    &parameter_types,
                    width,
                    signed,
                ) {
                    return Expr::Literal(typecheck::format_integral_literal_binary(&literal));
                }
                if let Some(value) = eval_ast_const_expr(functions, &constant, const_env) {
                    return Expr::Literal(format_typed_parameter_literal(value, width, signed));
                }
            }
            Expr::Resize {
                expr: Box::new(expr),
                width,
                signed,
            }
        }
        Expr::Unary { op, expr } => Expr::Unary {
            op,
            expr: Box::new(simplify_constant_mux_conditions(
                tree, session, *expr, const_env,
            )),
        },
        Expr::Binary { left, op, right } => Expr::Binary {
            left: Box::new(simplify_constant_mux_conditions(
                tree, session, *left, const_env,
            )),
            op,
            right: Box::new(simplify_constant_mux_conditions(
                tree, session, *right, const_env,
            )),
        },
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            let condition = simplify_constant_mux_conditions(tree, session, *condition, const_env);
            let mut then_expr =
                simplify_constant_mux_conditions(tree, session, *then_expr, const_env);
            let mut else_expr =
                simplify_constant_mux_conditions(tree, session, *else_expr, const_env);
            let parameter_types = parameter_types_from_const_env(const_env);
            let arm_type = |session: &mut Session, arm: &Expr| {
                if let Expr::Literal(literal) = arm
                    && resize_unbased_fill_literal_for_cast(literal, 1, false).is_some()
                {
                    Some(ExprType {
                        width: 1,
                        signed: false,
                    })
                } else if let Expr::Resize { width, signed, .. } = arm {
                    Some(ExprType {
                        width: *width,
                        signed: *signed,
                    })
                } else {
                    infer_const_expr_type(&expr_to_const(session, arm.clone())?, &parameter_types)
                }
            };
            let result_type = arm_type(session, &then_expr)
                .zip(arm_type(session, &else_expr))
                .map(|(then_type, else_type)| ExprType {
                    width: then_type.width.max(else_type.width),
                    signed: then_type.signed && else_type.signed,
                });
            // Repeated-condition mux folding is only valid for a condition
            // that cannot be X/Z. Procedural guards are explicitly coerced
            // to two state, but source-level ternaries need not be.
            let known_condition = expr_is_intrinsically_two_state(&condition, const_env);
            if known_condition {
                if let Expr::Mux {
                    condition: nested_condition,
                    then_expr: nested_then,
                    ..
                } = &then_expr
                    && **nested_condition == condition
                {
                    then_expr = (**nested_then).clone();
                }
                if let Expr::Mux {
                    condition: nested_condition,
                    else_expr: nested_else,
                    ..
                } = &else_expr
                    && **nested_condition == condition
                {
                    else_expr = (**nested_else).clone();
                }
            }
            // Even identical arms can contain Z. An ambiguous condition
            // converts those bits to X (IEEE 1800-2023 Table 11-20).
            if then_expr == else_expr
                && (known_condition || expr_is_intrinsically_two_state(&then_expr, const_env))
            {
                return then_expr;
            }
            if let Some(value) =
                equivalent_constant_mux_value(session, &then_expr, &else_expr, const_env)
            {
                return value;
            }
            match expr_to_const(session, condition.clone())
                .and_then(|condition| eval_ast_const_expr(functions, &condition, const_env))
            {
                Some(value) => {
                    let (selected, unselected) = if value == 0 {
                        (else_expr, then_expr)
                    } else {
                        (then_expr, else_expr)
                    };
                    let Some(result_type) = result_type else {
                        return selected;
                    };
                    if let Expr::Literal(literal) = &selected {
                        if let Some(resized) = resize_unbased_fill_literal_for_cast(
                            literal,
                            result_type.width,
                            result_type.signed,
                        ) {
                            return Expr::Literal(resized);
                        }
                    }
                    let Some(selected_type) = arm_type(session, &selected) else {
                        return selected;
                    };
                    // A signed ternary is extended in the context of its
                    // enclosing expression (IEEE 1800-2023 11.8.2), which may
                    // turn it unsigned. Keep the ternary so that context can
                    // still reach the chosen operand.
                    if result_type.signed {
                        let (then_expr, else_expr) = if value == 0 {
                            (unselected, selected)
                        } else {
                            (selected, unselected)
                        };
                        return Expr::Mux {
                            condition: Box::new(condition),
                            then_expr: Box::new(then_expr),
                            else_expr: Box::new(else_expr),
                        };
                    }
                    // Both arms determine a ternary's type, even when its
                    // condition is known. Set that signedness before extending
                    // the chosen value so an unsigned peer prevents sign extension.
                    let selected = Expr::Resize {
                        expr: Box::new(selected),
                        width: selected_type.width,
                        signed: result_type.signed,
                    };
                    simplify_constant_mux_conditions(
                        tree,
                        session,
                        Expr::Resize {
                            expr: Box::new(selected),
                            width: result_type.width,
                            signed: result_type.signed,
                        },
                        const_env,
                    )
                }
                None => Expr::Mux {
                    condition: Box::new(condition),
                    then_expr: Box::new(then_expr),
                    else_expr: Box::new(else_expr),
                },
            }
        }
        Expr::Inside { expr, items } => Expr::Inside {
            expr: Box::new(simplify_constant_mux_conditions(
                tree, session, *expr, const_env,
            )),
            items: items
                .into_iter()
                .map(|item| {
                    item.map(&mut |operand| {
                        simplify_constant_mux_conditions(tree, session, operand, const_env)
                    })
                })
                .collect(),
        },
        Expr::Call {
            callee,
            args,
            arg_order,
        } => Expr::Call {
            arg_order: arg_order.clone(),
            callee,
            args: args
                .into_iter()
                .map(|arg| {
                    arg.map(|arg| simplify_constant_mux_conditions(tree, session, arg, const_env))
                })
                .collect(),
        },
        Expr::Ident(_) | Expr::Literal(_) => expr,
    }
}

pub(super) fn fold_const_integral_expr_preserving_mask(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expr: Expr,
    const_env: &ConstEnv,
) -> Expr {
    // Keep unbased fill literals available for their later comparison context.
    // Literal expressions already retain their value, type, and X/Z mask.
    if matches!(expr, Expr::Literal(_)) {
        return expr;
    }
    // Most parameter values are already literals wrapped in a two-state
    // conversion. Do not scan every visible binding to fold each such value.
    let parameter_types =
        |name: &str| parameter_type_from_const_env(const_env, name).map(|ty| (ty.width, ty.signed));
    eval_const_integral_expr_preserving_mask(tree, session, &expr, const_env, &parameter_types)
        .map(|literal| Expr::Literal(typecheck::format_integral_literal_binary(&literal)))
        .unwrap_or(expr)
}

pub(super) fn eval_const_integral_expr_preserving_mask(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expr: &Expr,
    const_env: &ConstEnv,
    parameter_types: &impl Fn(&str) -> Option<(usize, bool)>,
) -> Option<typecheck::IntegralLiteral> {
    let functions = &tree.functions;
    match expr {
        Expr::Select {
            expr,
            msb,
            lsb,
            signed,
        } => {
            let msb = eval_ast_const_expr(functions, msb, const_env)?;
            let lsb = eval_ast_const_expr(functions, lsb, const_env)?;
            let width = usize::try_from(msb.checked_sub(lsb)?.checked_add(1)?).ok()?;
            if width > MAX_CONSTANT_VALUE_BITS {
                return None;
            }
            let two_state = select_expr_is_two_state(expr, const_env);
            let operand = eval_const_integral_expr_preserving_mask(
                tree,
                session,
                expr,
                const_env,
                parameter_types,
            )?;
            let mut value = num_bigint::BigUint::default();
            let mut mask = num_bigint::BigUint::default();
            let oob = if two_state {
                (false, false)
            } else {
                (true, true)
            };
            for offset in 0..width {
                let bit = lsb.checked_add(i128::try_from(offset).ok()?)?;
                let index = usize::try_from(bit).ok().filter(|bit| *bit < operand.width);
                let (value_bit, mask_bit) = match index {
                    Some(index) => (
                        operand.value.bit(index as u64),
                        operand.mask.bit(index as u64),
                    ),
                    // Out-of-range bits of a constant part-select are 0 for
                    // two-state vectors and X for four-state vectors (11.5.1).
                    None => oob,
                };
                value.set_bit(offset as u64, value_bit);
                mask.set_bit(offset as u64, mask_bit);
            }
            Some(typecheck::IntegralLiteral {
                width,
                signed: *signed,
                value,
                mask,
            })
        }

        Expr::Resize {
            expr,
            width,
            signed,
        } => {
            // The width is the context of the operand's context-determined
            // operands (IEEE 1800-2023 6.24.1, 11.6.1).
            // Both evaluation paths require a constant operand. If folding
            // a nested selection or cast failed, retrying it below would
            // double the work at every outer cast.
            let operand = constant_with_folded_selections_with_lookup(
                tree,
                session,
                expr,
                const_env,
                parameter_types,
            )?;
            if let Some(literal) = typecheck::eval_const_integral_literal_with_lookup(
                &crate::ir::ConstExpr::Resize {
                    expr: Box::new(operand),
                    width: *width,
                    signed: *signed,
                },
                const_env,
                parameter_types,
            ) {
                return Some(literal);
            }
            let operand = eval_const_integral_expr_preserving_mask(
                tree,
                session,
                expr,
                const_env,
                parameter_types,
            )?;
            typecheck::parse_integral_literal(&resize_integral_literal_for_cast(
                operand, *width, *signed,
            ))
        }
        Expr::Concat(parts) => concat_integral_literals(
            parts
                .iter()
                .map(|part| {
                    eval_const_integral_expr_preserving_mask(
                        tree,
                        session,
                        part,
                        const_env,
                        parameter_types,
                    )
                })
                .collect::<Option<Vec<_>>>()?,
        ),
        Expr::Call {
            callee: Callee::Stream(stream),
            args,
            ..
        } => {
            let values = args
                .iter()
                .map(|arg| {
                    eval_const_integral_expr_preserving_mask(
                        tree,
                        session,
                        arg.as_ref()?,
                        const_env,
                        parameter_types,
                    )
                })
                .collect::<Option<Vec<_>>>()?;
            packed_stream_literal(stream, &values)
        }
        Expr::Call {
            callee: Callee::ElementConditional(layout),
            args,
            ..
        } => {
            let [
                Some(Expr::Mux {
                    condition,
                    then_expr,
                    else_expr,
                }),
            ] = args.as_slice()
            else {
                return None;
            };
            if layout.width > MAX_CONSTANT_VALUE_BITS {
                return None;
            }
            let mut evaluate = |arg| {
                eval_const_integral_expr_preserving_mask(
                    tree,
                    session,
                    arg,
                    const_env,
                    parameter_types,
                )
            };
            let cond = evaluate(condition.as_ref())?;
            let left = evaluate(then_expr.as_ref())?;
            let right = evaluate(else_expr.as_ref())?;
            if left.width != layout.width || right.width != layout.width {
                return None;
            }
            match typecheck::integral_literal_truth(&cond) {
                Some(true) => Some(left),
                Some(false) => Some(right),
                None => {
                    let (value, mask) = layout
                        .merge_elements((left.value, left.mask), (right.value, right.mask))?;
                    Some(typecheck::IntegralLiteral {
                        width: layout.width,
                        signed: false,
                        value,
                        mask,
                    })
                }
            }
        }
        // A constant string value, as `$typename` makes of its type name,
        // is the packed value of its bytes (6.16).
        Expr::Call {
            callee: Callee::String(StringOp::FromBits),
            args,
            ..
        } => {
            let [arg] = args.as_slice() else { return None };
            let operand = eval_const_integral_expr_preserving_mask(
                tree,
                session,
                arg.as_ref()?,
                const_env,
                parameter_types,
            )?;
            typecheck::packed_string_literal(&operand)
        }
        // `$sformatf` of constants is a constant system function call (IEEE
        // 1800-2023 11.2.1): the packed value of the string it makes.
        Expr::Call {
            callee: Callee::String(StringOp::Format { .. }),
            args,
            ..
        } => typecheck::constant_format(
            &args
                .iter()
                .map(|arg| {
                    eval_const_integral_expr_preserving_mask(
                        tree,
                        session,
                        arg.as_ref()?,
                        const_env,
                        parameter_types,
                    )
                })
                .collect::<Option<Vec<_>>>()?,
        ),
        // String concatenation and replication of constants (6.16, 11.4.12.2).
        Expr::Call {
            callee: Callee::String(StringOp::Concat),
            args,
            ..
        } => {
            let mut bytes = Vec::new();
            for arg in args {
                let operand = eval_const_integral_expr_preserving_mask(
                    tree,
                    session,
                    arg.as_ref()?,
                    const_env,
                    parameter_types,
                )?;
                let packed = typecheck::packed_string_literal(&operand)?;
                let raw = packed.value.to_bytes_be();
                let width = packed.width.div_ceil(8);
                let mut padded = vec![0u8; width.saturating_sub(raw.len())];
                padded.extend(&raw[raw.len().saturating_sub(width)..]);
                bytes.extend(padded.into_iter().filter(|&b| b != 0));
                if bytes.len().saturating_mul(8) > MAX_CONSTANT_CONCAT_BITS {
                    return None;
                }
            }
            Some(typecheck::IntegralLiteral {
                width: (bytes.len() * 8).max(8),
                signed: false,
                value: num_bigint::BigUint::from_bytes_be(&bytes),
                mask: num_bigint::BigUint::default(),
            })
        }
        Expr::Call {
            callee: Callee::String(StringOp::Replicate),
            args,
            ..
        } => {
            let [Some(part), Some(count)] = args.as_slice() else {
                return None;
            };
            let part = eval_const_integral_expr_preserving_mask(
                tree,
                session,
                part,
                const_env,
                parameter_types,
            )?;
            let count = eval_const_integral_expr_preserving_mask(
                tree,
                session,
                count,
                const_env,
                parameter_types,
            )?;
            let count = typecheck::integral_literal_as_i128(&count, count.signed)
                .and_then(|v| usize::try_from(v).ok())?;
            let packed = typecheck::packed_string_literal(&part)?;
            let raw = packed.value.to_bytes_be();
            let width = packed.width.div_ceil(8);
            let mut padded = vec![0u8; width.saturating_sub(raw.len())];
            padded.extend(&raw[raw.len().saturating_sub(width)..]);
            let unit: Vec<u8> = padded.into_iter().filter(|&b| b != 0).collect();
            let total_bytes = unit.len().checked_mul(count)?;
            if total_bytes.saturating_mul(8) > MAX_CONSTANT_CONCAT_BITS {
                return None;
            }
            let mut bytes = Vec::with_capacity(total_bytes);
            for _ in 0..count {
                bytes.extend_from_slice(&unit);
            }
            Some(typecheck::IntegralLiteral {
                width: (bytes.len() * 8).max(8),
                signed: false,
                value: num_bigint::BigUint::from_bytes_be(&bytes),
                mask: num_bigint::BigUint::default(),
            })
        }
        Expr::RepeatConcat { count, parts } => {
            let count = usize::try_from(eval_ast_const_expr(functions, count, const_env)?).ok()?;
            let part = concat_integral_literals(
                parts
                    .iter()
                    .map(|part| {
                        eval_const_integral_expr_preserving_mask(
                            tree,
                            session,
                            part,
                            const_env,
                            parameter_types,
                        )
                    })
                    .collect::<Option<Vec<_>>>()?,
            )?;
            if count > MAX_CONSTANT_CONCAT_BITS
                || part.width.checked_mul(count)? > MAX_CONSTANT_CONCAT_BITS
            {
                return None;
            }
            concat_integral_literals(std::iter::repeat_n(part, count))
        }
        _ => {
            let constant: crate::ir::ConstExpr = constant_with_folded_selections_with_lookup(
                tree,
                session,
                expr,
                const_env,
                parameter_types,
            )?;
            typecheck::eval_const_integral_literal_with_lookup(
                &constant,
                const_env,
                parameter_types,
            )
        }
    }
}

// Fold only self-determined operands. Keep arithmetic nodes intact so the
// constant evaluator can propagate expression widths across compound trees.
pub(super) fn constant_with_folded_selections(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expr: &Expr,
    const_env: &ConstEnv,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<ConstExpr> {
    constant_with_folded_selections_with_lookup(tree, session, expr, const_env, &|name| {
        parameter_types.get(name).copied()
    })
}

pub(super) fn constant_with_folded_selections_with_lookup(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expr: &Expr,
    const_env: &ConstEnv,
    parameter_types: &impl Fn(&str) -> Option<(usize, bool)>,
) -> Option<ConstExpr> {
    let functions = &tree.functions;
    let convert = |session: &mut Session, expr: &Expr| {
        constant_with_folded_selections_with_lookup(tree, session, expr, const_env, parameter_types)
    };
    match expr {
        Expr::Select { .. } | Expr::Concat(_) | Expr::RepeatConcat { .. } | Expr::Resize { .. } => {
            let literal = eval_const_integral_expr_preserving_mask(
                tree,
                session,
                expr,
                const_env,
                parameter_types,
            )?;
            Some(ConstExpr::Literal(
                typecheck::format_integral_literal_binary(&literal),
            ))
        }
        Expr::Unary { op, expr } => Some(ConstExpr::Unary {
            op: *op,
            expr: Box::new(convert(session, expr)?),
        }),
        Expr::Binary { left, op, right } => Some(ConstExpr::Binary {
            left: Box::new(convert(session, left)?),
            op: *op,
            right: Box::new(convert(session, right)?),
        }),
        // The zero-divisor guard of a division or modulus (see
        // `guard_zero_divisions`): constant evaluation gives one by zero
        // unknown bits itself (IEEE 1800-2023 11.4.2).
        Expr::Mux {
            then_expr,
            else_expr,
            ..
        } if matches!(&**then_expr, Expr::Literal(text) if text == crate::DIV_ZERO_UNKNOWN_LITERAL) => {
            convert(session, else_expr)
        }
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => Some(ConstExpr::Mux {
            condition: Box::new(convert(session, condition)?),
            then_expr: Box::new(convert(session, then_expr)?),
            else_expr: Box::new(convert(session, else_expr)?),
        }),
        Expr::Call { callee, args, .. } => {
            // Materialize a constant function's self-determined return type
            // before the enclosing selection/arithmetic receives its context.
            if let Some(literal) =
                const_functions::eval_expression_literal(functions, expr, const_env)
            {
                return Some(ConstExpr::Literal(
                    typecheck::format_integral_literal_binary(&literal),
                ));
            }
            Some(ConstExpr::call(
                callee.clone(),
                args.iter()
                    .map(|arg| convert(session, arg.as_ref()?))
                    .collect::<Option<Vec<_>>>()?,
                session,
            ))
        }
        _ => expr_to_const(session, expr.clone()),
    }
}

/// A fixed-size bit-stream cast or streaming concatenation (IEEE
/// 1800-2023 6.24.3, 11.4.14). The expression consumes the operands in
/// declaration order and produces one result. Keep both planes of the
/// literal through the permutation, including for streams wider than i128.
fn packed_stream_literal(
    stream: &crate::ir::Stream,
    operands: &[typecheck::IntegralLiteral],
) -> Option<typecheck::IntegralLiteral> {
    let [target] = stream.targets.as_slice() else {
        return None;
    };
    if stream.unpack
        || target.width > MAX_CONSTANT_VALUE_BITS
        || operands.len() != stream.args.len()
    {
        return None;
    }
    let mut source = Vec::with_capacity(target.width);
    for (arg, layout) in operands.iter().zip(&stream.args) {
        if layout.width > MAX_CONSTANT_VALUE_BITS {
            return None;
        }
        for field in layout.source_ranges() {
            if field.width > target.width - source.len() {
                return None;
            }
            for offset in (0..field.width).rev() {
                let (value, mask) = if let Some(lsb) = field.lsb {
                    let bit = lsb.checked_add(offset)? as u64;
                    (arg.value.bit(bit), arg.mask.bit(bit))
                } else {
                    // An out-of-range element has its type's default value.
                    (true, true)
                };
                source.push(if field.two_state {
                    (value && !mask, false)
                } else {
                    (value, mask)
                });
            }
        }
    }
    // The leftmost stream bit enters the first element. The array
    // representation places that element at the low end of the literal.
    let width = source.len();
    let mut bits = stream
        .blocks(width)
        .into_iter()
        .flat_map(|(lsb, size)| source[width - lsb - size..width - lsb].iter().copied());
    let mut value = num_bigint::BigUint::default();
    let mut mask = num_bigint::BigUint::default();
    for (lsb, size) in target.elements(target.width) {
        for bit in (lsb..lsb + size).rev() {
            // A shorter stream is padded on the right (11.4.14.3).
            let (v, m) = bits.next().unwrap_or_default();
            value.set_bit(bit as u64, v);
            mask.set_bit(bit as u64, m);
        }
    }
    Some(typecheck::IntegralLiteral {
        width: target.width,
        signed: false,
        value,
        mask,
    })
}

fn concat_integral_literals(
    parts: impl IntoIterator<Item = typecheck::IntegralLiteral>,
) -> Option<typecheck::IntegralLiteral> {
    let mut width = 0usize;
    let mut value = num_bigint::BigUint::default();
    let mut mask = num_bigint::BigUint::default();
    for part in parts {
        width = width.checked_add(part.width)?;
        if width > MAX_CONSTANT_VALUE_BITS {
            return None;
        }
        value = (value << part.width) | part.value;
        mask = (mask << part.width) | part.mask;
    }
    Some(typecheck::IntegralLiteral {
        width,
        signed: false,
        value,
        mask,
    })
}

fn select_expr_is_two_state(expr: &Expr, const_env: &ConstEnv) -> bool {
    match expr {
        Expr::Ident(name) => dimensions::parameter_is_two_state_in_const_env(const_env, name),
        Expr::Unary {
            op: UnaryOp::ToTwoState,
            ..
        } => true,
        _ => false,
    }
}

fn expr_is_intrinsically_two_state(expr: &Expr, const_env: &ConstEnv) -> bool {
    match expr {
        Expr::Ident(name) => const_env.contains_key(name),
        Expr::Literal(value) => typecheck::parse_integral_literal(value)
            .is_some_and(|literal| literal.mask == num_bigint::BigUint::default()),
        Expr::Unary {
            op: UnaryOp::ToTwoState,
            ..
        } => true,
        Expr::Unary { expr, .. } => expr_is_intrinsically_two_state(expr, const_env),
        Expr::Binary {
            op: BinaryOp::EqCase | BinaryOp::NeCase,
            ..
        } => true,
        Expr::Binary {
            left,
            op: BinaryOp::LogicAnd | BinaryOp::LogicOr,
            right,
        } => {
            expr_is_intrinsically_two_state(left, const_env)
                && expr_is_intrinsically_two_state(right, const_env)
        }
        _ => false,
    }
}

fn equivalent_constant_mux_value(
    state: &mut Session,
    then_expr: &Expr,
    else_expr: &Expr,
    const_env: &ConstEnv,
) -> Option<Expr> {
    let parameter_types = parameter_types_from_const_env(const_env);
    let ir_parameter_types = parameter_types
        .iter()
        .map(|(name, r#type)| (name.clone(), (r#type.width, r#type.signed)))
        .collect::<HashMap<_, _>>();
    let then_value = typecheck::eval_const_integral_literal_with_types(
        &expr_to_const(state, then_expr.clone())?,
        const_env,
        &ir_parameter_types,
    )?;
    let else_value = typecheck::eval_const_integral_literal_with_types(
        &expr_to_const(state, else_expr.clone())?,
        const_env,
        &ir_parameter_types,
    )?;
    // A Z bit in the common value still depends on the selector.
    if (&then_value.value & &then_value.mask) != then_value.mask {
        return None;
    }
    let width = then_value.width.max(else_value.width);
    let signed = then_value.signed && else_value.signed;
    let then_value = resize_integral_literal_for_cast(then_value, width, signed);
    let else_value = resize_integral_literal_for_cast(else_value, width, signed);
    (then_value == else_value).then_some(Expr::Literal(then_value))
}

#[cfg(test)]
mod constant_concat_limits_tests {
    use super::*;

    #[test]
    fn bounds_repeated_constant_concatenation() {
        let session = &mut Session::default();
        let syntax = crate::source_tree::SourceTree::empty();
        let tree = AnalysisContext::unspecialized(&syntax);
        for (count, accepted) in [(65_536, true), (65_537, false), (1_000_000_000, false)] {
            let expr = Expr::RepeatConcat {
                count: ConstExpr::Literal(count.to_string()),
                parts: vec![Expr::Literal("1'bx".to_string())],
            };
            let result = eval_const_integral_expr_preserving_mask(
                &tree,
                session,
                &expr,
                &ConstEnv::default(),
                &|_| None,
            );
            assert_eq!(result.is_some(), accepted);
            if let Some(result) = result {
                assert_eq!(result.width, count);
                assert!(result.mask.bit((count - 1) as u64));
            }
        }
        let expr = Expr::RepeatConcat {
            count: ConstExpr::Literal("40000".to_string()),
            parts: vec![Expr::Literal("2'bxz".to_string())],
        };
        assert!(
            eval_const_integral_expr_preserving_mask(
                &tree,
                session,
                &expr,
                &ConstEnv::default(),
                &|_| None
            )
            .is_none()
        );
    }
}
