//! Case-label helpers: two-state expression classification.

use super::*;

pub(super) fn expr_is_two_state(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expr: &Expr,
    packed_dimensions: &PackedDimensions,
) -> bool {
    let functions = &tree.functions;
    match expr {
        Expr::Ident(name) => {
            packed_dimensions
                .get(name)
                .is_some_and(|dimensions| dimensions.is_2state)
                || packed_dimensions.const_env.contains_key(name)
        }
        Expr::Literal(value) => typecheck::parse_integral_literal(value)
            .is_some_and(|literal| literal.mask == num_bigint::BigUint::default()),
        Expr::Select { expr, msb, lsb, .. } => {
            expr_is_two_state(tree, session, expr, packed_dimensions)
                && select_bounds_are_statically_valid(tree, expr, msb, lsb, packed_dimensions)
        }
        Expr::Resize { expr, .. } => expr_is_two_state(tree, session, expr, packed_dimensions),
        Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => parts
            .iter()
            .all(|part| expr_is_two_state(tree, session, part, packed_dimensions)),
        Expr::Unary { op, expr } => {
            *op == UnaryOp::ToTwoState || expr_is_two_state(tree, session, expr, packed_dimensions)
        }
        Expr::Binary { left, op, right } => {
            matches!(op, BinaryOp::EqCase | BinaryOp::NeCase)
                || (expr_is_two_state(tree, session, left, packed_dimensions)
                    && expr_is_two_state(tree, session, right, packed_dimensions)
                    && (!matches!(op, BinaryOp::Div | BinaryOp::Mod)
                        || expr_to_const(session, (**right).clone())
                            .and_then(|right| {
                                eval_ast_const_expr(functions, &right, &packed_dimensions.const_env)
                            })
                            .is_some_and(|right| right != 0)))
        }
        Expr::Inside { expr, items } => {
            expr_is_two_state(tree, session, expr, packed_dimensions)
                && items.iter().all(|item| {
                    item.exprs()
                        .into_iter()
                        .all(|operand| expr_is_two_state(tree, session, operand, packed_dimensions))
                })
        }
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            expr_is_two_state(tree, session, then_expr, packed_dimensions)
                && (then_expr == else_expr
                    || (expr_is_two_state(tree, session, condition, packed_dimensions)
                        && expr_is_two_state(tree, session, else_expr, packed_dimensions)))
        }
        Expr::Call {
            callee: Callee::System(function),
            ..
        } => function.result_type().is_some(),
        Expr::Call {
            callee: Callee::String(op),
            ..
        } => !matches!(op, crate::system_functions::StringOp::Atoi(_)),
        // A stream is 2-state when all of its data are (11.4.14).
        Expr::Call {
            callee: Callee::Stream(_),
            args,
            ..
        } => args.iter().all(|arg| {
            arg.as_ref()
                .is_some_and(|arg| expr_is_two_state(tree, session, arg, packed_dimensions))
        }),
        // Properties are 2-state.
        Expr::Call {
            callee: Callee::Checked { .. },
            ..
        } => false,
        Expr::Call {
            callee: Callee::ElementConditional(layout),
            ..
        } => match &layout.element {
            crate::ir::ConditionalElement::Logic => false,
            crate::ir::ConditionalElement::Record(record) => !record.four_state,
            _ => true,
        },
        // The selector is compared with case equality; the result is a value
        // or the default.
        Expr::Call {
            callee: Callee::Lookup { .. },
            args,
            ..
        } => {
            let key = |index: usize| index % 2 == 1 && index + 1 != args.len();
            args.iter().enumerate().skip(1).all(|(index, arg)| {
                key(index)
                    || arg
                        .as_ref()
                        .is_some_and(|arg| expr_is_two_state(tree, session, arg, packed_dimensions))
            })
        }
        Expr::Call {
            callee: Callee::Object(op),
            ..
        } => match &**op {
            // A 4-state property or member of a record may hold X or Z.
            ObjectOp::Load(field) => !field.four_state,
            ObjectOp::Unbox(record) => !record.fields.iter().any(|field| field.four_state),
            // An invalid dimension or an empty associative array can produce X
            // independently of the element type (20.7).
            ObjectOp::ArrayDimension
            | ObjectOp::Container {
                op: ContainerOp::LowestKey | ContainerOp::HighestKey,
                ..
            } => false,
            ObjectOp::Container {
                op: ContainerOp::WideReduction { field, .. },
                ..
            } => !field.four_state,
            ObjectOp::Container { op, layout } => {
                // The elements of handles may be those of inner containers or
                // of records, whose X and Z bits make an equality unknown.
                layout.two_state
                    && !(*op == ContainerOp::Equal
                        && layout.handle == Some(crate::system_functions::HandleProperty::Object))
                    || !(op.reduction().is_some()
                        || matches!(
                            op,
                            ContainerOp::Get
                                | ContainerOp::PopFront
                                | ContainerOp::PopBack
                                | ContainerOp::Equal
                        ))
            }
            _ => true,
        },
        Expr::Call {
            callee: Callee::Subroutine(name),
            ..
        } => packed_dimensions
            .function_return_types
            .get(name)
            .is_some_and(|metadata| metadata.is_2state),
    }
}

fn select_bounds_are_statically_valid(
    tree: &AnalysisContext<'_>,
    expr: &Expr,
    msb: &ConstExpr,
    lsb: &ConstExpr,
    packed_dimensions: &PackedDimensions,
) -> bool {
    let functions = &tree.functions;
    let (Some(msb), Some(lsb)) = (
        eval_ast_const_expr(functions, msb, &packed_dimensions.const_env),
        eval_ast_const_expr(functions, lsb, &packed_dimensions.const_env),
    ) else {
        return false;
    };
    let (valid_low, valid_high) = if let Expr::Ident(name) = expr {
        let Some(LValue::Select { msb, lsb, .. }) = whole_packed_lvalue(name, packed_dimensions)
        else {
            return false;
        };
        let (Some(msb), Some(lsb)) = (
            eval_ast_const_expr(functions, &msb, &packed_dimensions.const_env),
            eval_ast_const_expr(functions, &lsb, &packed_dimensions.const_env),
        ) else {
            return false;
        };
        (msb.min(lsb), msb.max(lsb))
    } else {
        let Some(width) = expr_static_width(tree, expr, packed_dimensions)
            .and_then(|width| width.checked_sub(1))
            .and_then(|high| i128::try_from(high).ok())
        else {
            return false;
        };
        (0, width)
    };
    msb.min(lsb) >= valid_low && msb.max(lsb) <= valid_high
}
