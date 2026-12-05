//! Shared semantic runtime lookup table for native array-bound queries.
use super::*;

fn integer_word(value: Option<i128>) -> Expr {
    value
        .map(|number| Expr::Literal(format_typed_parameter_literal(number, 32, true)))
        .unwrap_or_else(|| Expr::Literal("32'bx".into()))
}

/// A fixed outer array can end in a variable-size character dimension. A
/// query of that inner dimension is an error only when selected (20.7.1).
pub(super) fn declared_dimension_query(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    function: SystemFunction,
    values: &[Option<i128>],
    dimension: Option<Expr>,
    context: &PackedDimensions,
) -> Converted<Option<Expr>> {
    if values.iter().all(Option::is_some) {
        return Ok(dimension_query(tree, session, values, dimension, context));
    }
    let selector = dimension.unwrap_or_else(|| integer_word(Some(1)));
    if let Some(index) = expr_to_index_const(tree, session, selector.clone(), context)
        .and_then(|expr| eval_ast_const_expr(&tree.functions, &expr, &context.const_env))
    {
        let slot = usize::try_from(index)
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| values.get(i));
        return match slot {
            Some(None) => Err(AnalyzerError::InvalidSystemTfCall {
                name: function.name().into(),
                detail: "an inner variable-sized dimension cannot be queried".into(),
            }),
            _ => Ok(Some(integer_word(slot.copied().flatten()))),
        };
    }
    let args = std::iter::once(Some(selector))
        .chain(
            values
                .iter()
                .map(|slot| slot.map(|value| integer_word(Some(value)))),
        )
        .collect();
    Ok(Some(Expr::Call {
        callee: Callee::Object(Box::new(ObjectOp::ArrayDimension)),
        args,
        arg_order: Vec::new(),
    }))
}

/// Select a signed integer result by its one-based dimension number (20.7).
pub(super) fn dimension_query(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    values: &[Option<i128>],
    dimension: Option<Expr>,
    context: &PackedDimensions,
) -> Option<Expr> {
    let functions = &tree.functions;
    let env = &context.const_env;
    let dimension = dimension.unwrap_or_else(|| integer_word(Some(1)));
    if let Some(index) = expr_to_index_const(tree, session, dimension.clone(), context)
        .and_then(|expr| eval_ast_const_expr(functions, &expr, env))
    {
        let value = usize::try_from(index)
            .ok()
            .and_then(|index| index.checked_sub(1))
            .and_then(|index| values.get(index))
            .copied()
            .flatten();
        return Some(integer_word(value));
    }
    // Arithmetic-shift a signed constant table whose top word is X, then
    // take its low integer. Out-of-range or unknown shifts return X through
    // the sign bit. The dimension appears once, preserving function effects.
    // Widen the index so a large dimension cannot wrap into a valid slot.
    let index_width = expr_static_width(tree, &dimension, context)
        .unwrap_or(32)
        .max(32)
        .checked_add(6)?;
    let offset = Expr::Binary {
        left: Box::new(Expr::Binary {
            left: Box::new(Expr::Resize {
                expr: Box::new(dimension),
                width: index_width,
                signed: false,
            }),
            op: BinaryOp::Sub,
            right: Box::new(Expr::Literal(format!("{index_width}'d1"))),
        }),
        op: BinaryOp::Mul,
        right: Box::new(Expr::Literal(format!("{index_width}'d32"))),
    };
    let table_width = values
        .len()
        .checked_add(1)?
        .checked_mul(32)?
        .checked_next_multiple_of(64)?;
    let padding = table_width.checked_sub(values.len().checked_mul(32)?)?;
    let table = Expr::Resize {
        expr: Box::new(Expr::Concat(
            std::iter::once(Expr::Literal(format!("{padding}'bx")))
                .chain(values.iter().rev().copied().map(integer_word))
                .collect(),
        )),
        width: table_width,
        signed: true,
    };
    Some(Expr::Resize {
        expr: Box::new(Expr::Binary {
            left: Box::new(table),
            op: BinaryOp::Sar,
            right: Box::new(offset),
        }),
        width: 32,
        signed: true,
    })
}
