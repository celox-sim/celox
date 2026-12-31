//! Lowering of expressions to combinational nodes.

use super::*;

fn lower_expr(
    expr: &sv::ir::Expr,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
    arena: &mut SLTNodeArena<SourceVarId>,
) -> Option<(celox_slt::NodeId, HashSet<VarAtomBase<SourceVarId>>)> {
    lower_expr_with_context(
        expr,
        variables,
        name_to_id,
        constants,
        parameter_types,
        arena,
        None,
        None,
    )
}

/// The value of `node` when it is computed from constants alone, such as
/// parameters and enumeration members, and has no unknown bits: a constant,
/// or the equality, logical connective or negation of such values, the
/// forms a condition on a parameter is written in (`Pass`,
/// `Impl == ImplDom`, `!Pass && Mode != ModeOff`). A logical connective
/// with one operand that decides it has its value whatever the other is:
/// `x || 1` is 1 and `x && 0` is 0 (IEEE 1800-2023 11.4.7).
fn known_value(arena: &SLTNodeArena<SourceVarId>, node: celox_slt::NodeId) -> Option<BigUint> {
    known_value_bounded(arena, node, 16)
}

fn known_value_bounded(
    arena: &SLTNodeArena<SourceVarId>,
    node: celox_slt::NodeId,
    depth: usize,
) -> Option<BigUint> {
    if depth == 0 {
        return None;
    }
    let zero = BigUint::from(0u32);
    let truth = |value: bool| BigUint::from(u32::from(value));
    let width = celox_slt::get_width(node, arena);
    if width == 0 {
        return None;
    }
    let mask = (BigUint::from(1u32) << width) - 1u32;
    match arena.get(node) {
        SLTNode::Constant(value, unknown, _, _) if *unknown == zero => Some(value & mask),
        SLTNode::Unary(UnaryOp::Ident | UnaryOp::ToTwoState, operand) => {
            Some(known_value_bounded(arena, *operand, depth - 1)? & mask)
        }
        SLTNode::Unary(UnaryOp::LogicNot, operand) => Some(truth(
            known_value_bounded(arena, *operand, depth - 1)? == zero,
        )),
        SLTNode::Unary(UnaryOp::Minus, operand) => {
            let v = known_value_bounded(arena, *operand, depth - 1)? & &mask;
            Some(((BigUint::from(1u32) << width) - v) & mask)
        }
        SLTNode::Unary(UnaryOp::BitNot, operand) => {
            let v = known_value_bounded(arena, *operand, depth - 1)? & &mask;
            Some((&mask ^ v) & mask)
        }
        SLTNode::Slice { expr, access } => {
            let v = known_value_bounded(arena, *expr, depth - 1)?;
            Some((v >> access.lsb) & mask)
        }
        SLTNode::Concat(parts) => {
            let mut acc = BigUint::from(0u32);
            let mut shift = 0usize;
            for &(part, part_width) in parts.iter().rev() {
                let value = known_value_bounded(arena, part, depth - 1)?;
                let pmask = (BigUint::from(1u32) << part_width) - 1u32;
                acc |= (value & pmask) << shift;
                shift += part_width;
            }
            Some(acc & mask)
        }
        SLTNode::Binary(left, op @ (BinaryOp::LogicAnd | BinaryOp::LogicOr), right) => {
            let deciding = *op == BinaryOp::LogicOr;
            let left = known_value_bounded(arena, *left, depth - 1).map(|value| value != zero);
            let right = known_value_bounded(arena, *right, depth - 1).map(|value| value != zero);
            match (left, right) {
                (Some(value), _) | (_, Some(value)) if value == deciding => Some(truth(deciding)),
                (Some(_), Some(_)) => Some(truth(!deciding)),
                _ => None,
            }
        }
        SLTNode::Binary(left, op, right) => {
            let lw = celox_slt::get_width(*left, arena);
            let rw = celox_slt::get_width(*right, arena);
            let lv = known_value_bounded(arena, *left, depth - 1)?;
            let rv = known_value_bounded(arena, *right, depth - 1)?;
            let signed_cmp = || {
                let w = lw.max(rw);
                if w == 0 {
                    return std::cmp::Ordering::Equal;
                }
                let sign_bit = BigUint::from(1u32) << (w - 1);
                let l_neg = (&lv & &sign_bit) != zero;
                let r_neg = (&rv & &sign_bit) != zero;
                match (l_neg, r_neg) {
                    (true, false) => std::cmp::Ordering::Less,
                    (false, true) => std::cmp::Ordering::Greater,
                    _ => lv.cmp(&rv),
                }
            };
            match op {
                BinaryOp::Eq | BinaryOp::EqCase => Some(truth(lv == rv)),
                BinaryOp::Ne | BinaryOp::NeCase => Some(truth(lv != rv)),
                BinaryOp::LtU => Some(truth(lv < rv)),
                BinaryOp::LeU => Some(truth(lv <= rv)),
                BinaryOp::GtU => Some(truth(lv > rv)),
                BinaryOp::GeU => Some(truth(lv >= rv)),
                BinaryOp::LtS => Some(truth(signed_cmp().is_lt())),
                BinaryOp::LeS => Some(truth(signed_cmp().is_le())),
                BinaryOp::GtS => Some(truth(signed_cmp().is_gt())),
                BinaryOp::GeS => Some(truth(signed_cmp().is_ge())),
                BinaryOp::Add => Some((lv + rv) & mask),
                BinaryOp::Sub => {
                    Some(((BigUint::from(1u32) << width) + (lv & &mask) - (rv & &mask)) & mask)
                }
                BinaryOp::Mul => Some((lv * rv) & mask),
                BinaryOp::And => Some((lv & rv) & mask),
                BinaryOp::Or => Some((lv | rv) & mask),
                BinaryOp::Xor => Some((lv ^ rv) & mask),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The truth of `node` when [`known_value`] knows its value.
fn known_truth(arena: &SLTNodeArena<SourceVarId>, node: celox_slt::NodeId) -> Option<bool> {
    Some(known_value(arena, node)? != BigUint::from(0u32))
}

/// A comparison of two-state scalars, such as an int loop index and an
/// int delay, always selects one arm. Avoid emitting a four-state merge
/// for every copy of the comparison in an unrolled process.
fn two_state_comparison(
    arena: &SLTNodeArena<SourceVarId>,
    variables: &HashMap<SourceVarId, SvVariable>,
    condition: NodeId,
) -> bool {
    let two_state = |node| match arena.get(node) {
        SLTNode::Input {
            variable, index, ..
        } => index.is_empty() && variables.get(variable).is_some_and(|v| !v.is_4state),
        SLTNode::Constant(_, mask, ..) => *mask == BigUint::default(),
        SLTNode::Unary(UnaryOp::ToTwoState, _) => true,
        _ => false,
    };
    matches!(arena.get(condition),
        SLTNode::Binary(left, BinaryOp::Eq | BinaryOp::Ne |
            BinaryOp::LtS | BinaryOp::LtU | BinaryOp::LeS | BinaryOp::LeU |
            BinaryOp::GtS | BinaryOp::GtU | BinaryOp::GeS | BinaryOp::GeU, right)
        if two_state(*left) && two_state(*right))
}

pub(super) fn lower_expr_with_context(
    expr: &sv::ir::Expr,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
    arena: &mut SLTNodeArena<SourceVarId>,
    context_width: Option<usize>,
    context_signed: Option<bool>,
) -> Option<(celox_slt::NodeId, HashSet<VarAtomBase<SourceVarId>>)> {
    if floating::handles(expr, variables, name_to_id) {
        return floating::lower(
            expr,
            variables,
            name_to_id,
            constants,
            parameter_types,
            arena,
        );
    }
    lower_bits_with_context(
        expr,
        variables,
        name_to_id,
        constants,
        parameter_types,
        arena,
        context_width,
        context_signed,
    )
}

/// [`lower_expr_with_context`] of the bits of `expr`, also where they hold
/// a real value: an element of an array of reals reads its payload.
pub(super) fn lower_bits_with_context(
    expr: &sv::ir::Expr,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
    arena: &mut SLTNodeArena<SourceVarId>,
    context_width: Option<usize>,
    context_signed: Option<bool>,
) -> Option<(celox_slt::NodeId, HashSet<VarAtomBase<SourceVarId>>)> {
    // Keep the mux intact through call hoisting. Lower each operand once,
    // using the original arms to compare complete unpacked elements.
    let (expr, context_width, context_signed, elements) = if let sv::ir::Expr::Call {
        callee: sv::ir::Callee::ElementConditional(layout),
        args,
        ..
    } = expr
    {
        let [Some(value @ sv::ir::Expr::Mux { .. })] = args.as_slice() else {
            return None;
        };
        (
            value,
            Some(layout.width),
            Some(false),
            Some(layout.as_ref()),
        )
    } else {
        (expr, context_width, context_signed, None)
    };
    match expr {
        sv::ir::Expr::Ident(name) => {
            let Some(id) = name_to_id.get(name).copied() else {
                let value = constants.get(name)?;
                let (width, signed) = parameter_types.get(name).copied().unwrap_or((32, false));
                let node = arena
                    .alloc(SLTNode::Constant(
                        parameter_value_bits(*value, width),
                        BigUint::from(0u32),
                        width,
                        signed,
                    ))
                    .ok()?;
                return Some((
                    coerce_node_width(arena, node, context_width, context_signed.unwrap_or(signed))
                        .ok()?,
                    HashSet::default(),
                ));
            };
            let var = variables.get(&id)?;
            let width = var.width;
            let node = arena
                .alloc(SLTNode::Input {
                    variable: id,
                    signed: var.signed,
                    index: Vec::new(),
                    access: BitAccess::new(0, width - 1),
                })
                .ok()?;
            let mut sources = HashSet::default();
            sources.insert(VarAtomBase::new(id, 0, width - 1));
            Some((
                coerce_node_width(
                    arena,
                    node,
                    context_width,
                    context_signed.unwrap_or(var.signed),
                )
                .ok()?,
                sources,
            ))
        }
        sv::ir::Expr::Select {
            expr,
            msb,
            lsb,
            signed,
        } => {
            if let Some((id, element_width, access)) = dynamic_packed_element_subselection(
                expr,
                msb,
                lsb,
                variables,
                name_to_id,
                constants,
                parameter_types,
            ) && let Some((offset, mut sources)) = lower_dynamic_array_element_index_slt(
                lsb,
                variables,
                name_to_id,
                constants,
                parameter_types,
                arena,
                element_width,
            ) && let Some(variable) = variables.get(&id)
                && let Some(element_count) = variable.width.checked_div(element_width)
                && let Some((offset, valid)) =
                    dynamic_array_index_guard_slt(arena, offset, element_count)
                && let Some(node) = lower_dynamic_array_selection_slt(
                    arena,
                    id,
                    *signed,
                    offset,
                    access,
                    element_width,
                    variable,
                )
                && let Some(node) = guard_dynamic_array_read_slt(
                    arena,
                    valid,
                    node,
                    access.msb - access.lsb + 1,
                    variable.is_4state,
                )
                && let Some(last_bit) = variable.width.checked_sub(1)
            {
                sources.insert(VarAtomBase::new(id, 0, last_bit));
                return Some((
                    coerce_node_width(
                        arena,
                        node,
                        context_width,
                        context_signed.unwrap_or(*signed),
                    )
                    .ok()?,
                    sources,
                ));
            }
            if let Some(rewritten) = runtime_select_as_shift(
                expr,
                msb,
                lsb,
                *signed,
                variables,
                name_to_id,
                constants,
                parameter_types,
                false,
            ) {
                return lower_expr_with_context(
                    &rewritten,
                    variables,
                    name_to_id,
                    constants,
                    parameter_types,
                    arena,
                    context_width,
                    context_signed,
                );
            }
            if let Some((id, element_width, access)) = dynamic_array_element_subselection(
                expr,
                msb,
                lsb,
                variables,
                name_to_id,
                constants,
                parameter_types,
            ) {
                let (offset, mut sources) = lower_dynamic_array_element_index_slt(
                    lsb,
                    variables,
                    name_to_id,
                    constants,
                    parameter_types,
                    arena,
                    element_width,
                )?;
                let variable = variables.get(&id)?;
                let element_count = variable.width.checked_div(element_width)?;
                let (offset, valid) = dynamic_array_index_guard_slt(arena, offset, element_count)?;
                let node = lower_dynamic_array_selection_slt(
                    arena,
                    id,
                    *signed,
                    offset,
                    access,
                    element_width,
                    variable,
                )?;
                let node = guard_dynamic_array_read_slt(
                    arena,
                    valid,
                    node,
                    access.msb - access.lsb + 1,
                    variable.is_4state,
                )?;
                sources.insert(VarAtomBase::new(id, 0, variable.width.checked_sub(1)?));
                return Some((
                    coerce_node_width(
                        arena,
                        node,
                        context_width,
                        context_signed.unwrap_or(*signed),
                    )
                    .ok()?,
                    sources,
                ));
            }
            if let Some(rewritten) = runtime_select_as_shift(
                expr,
                msb,
                lsb,
                *signed,
                variables,
                name_to_id,
                constants,
                parameter_types,
                true,
            ) {
                return lower_expr_with_context(
                    &rewritten,
                    variables,
                    name_to_id,
                    constants,
                    parameter_types,
                    arena,
                    context_width,
                    context_signed,
                );
            }
            let (inner, mut sources) = lower_expr(
                expr,
                variables,
                name_to_id,
                constants,
                parameter_types,
                arena,
            )?;
            let msb_value =
                sv::typecheck::eval_const_expr_with_types(msb, constants, parameter_types)?;
            let lsb_value =
                sv::typecheck::eval_const_expr_with_types(lsb, constants, parameter_types)?;
            let (msb, lsb) =
                packed_expr_select_offsets(expr, msb_value, lsb_value, variables, name_to_id)?;
            let access = BitAccess::new(msb.min(lsb), msb.max(lsb));
            let node = arena
                .alloc(SLTNode::Slice {
                    expr: inner,
                    access,
                })
                .ok()?;
            sources = select_sources(expr, sources, access)?;
            Some((
                coerce_node_width(
                    arena,
                    node,
                    context_width,
                    context_signed.unwrap_or(*signed),
                )
                .ok()?,
                sources,
            ))
        }
        sv::ir::Expr::Concat(parts) => {
            let mut nodes = Vec::new();
            let mut sources = HashSet::default();
            for part in parts {
                let (node, part_sources) = lower_expr_with_context(
                    part,
                    variables,
                    name_to_id,
                    constants,
                    parameter_types,
                    arena,
                    expr_unbased_fill_literal(part).map(|_| 1),
                    None,
                )?;
                let width = celox_slt::get_width(node, arena);
                if width != 0 {
                    nodes.push((node, width));
                }
                sources.extend(part_sources);
            }
            Some((arena.alloc(SLTNode::Concat(nodes)).ok()?, sources))
        }
        sv::ir::Expr::RepeatConcat { count, parts } => {
            let count =
                sv::typecheck::eval_const_expr_with_types(count, constants, parameter_types)?;
            let count = usize::try_from(count).ok()?;
            let mut repeated = Vec::new();
            let mut sources = HashSet::default();
            for _ in 0..count {
                for part in parts {
                    let (node, part_sources) = lower_expr_with_context(
                        part,
                        variables,
                        name_to_id,
                        constants,
                        parameter_types,
                        arena,
                        expr_unbased_fill_literal(part).map(|_| 1),
                        None,
                    )?;
                    let width = celox_slt::get_width(node, arena);
                    repeated.push((node, width));
                    sources.extend(part_sources);
                }
            }
            Some((arena.alloc(SLTNode::Concat(repeated)).ok()?, sources))
        }
        sv::ir::Expr::Literal(literal) => {
            if let Some(fill) = unbased_fill_literal(literal) {
                // In a self-determined context an unbased unsized literal is
                // one bit wide (IEEE 1800-2023 5.7.1).
                return Some((
                    lower_unbased_fill_literal_slt(arena, fill, context_width.unwrap_or(1))?,
                    HashSet::default(),
                ));
            }
            let literal = sv::typecheck::parse_integral_literal_for_width(literal, context_width)?;
            let signed = literal.signed;
            let node = arena
                .alloc(SLTNode::Constant(
                    literal.value,
                    literal.mask,
                    literal.width,
                    signed,
                ))
                .ok()?;
            Some((
                coerce_node_width(arena, node, context_width, context_signed.unwrap_or(signed))
                    .ok()?,
                HashSet::default(),
            ))
        }
        sv::ir::Expr::Unary { op, expr } => {
            let one_bit_result = matches!(
                op,
                sv::ir::UnaryOp::LogicNot
                    | sv::ir::UnaryOp::RedAnd
                    | sv::ir::UnaryOp::RedOr
                    | sv::ir::UnaryOp::RedXor
            );
            let operand_context = (!one_bit_result).then_some(context_width).flatten();
            let operand_signed = (!one_bit_result).then_some(context_signed).flatten();
            let (inner, sources) = lower_expr_with_context(
                expr,
                variables,
                name_to_id,
                constants,
                parameter_types,
                arena,
                operand_context,
                operand_signed,
            )?;
            // A self-determined operand (such as a concatenation) is extended
            // to the context width before the operator applies.
            let inner = coerce_node_width(
                arena,
                inner,
                operand_context,
                operand_signed.unwrap_or(false),
            )
            .ok()?;
            if *op == sv::ir::UnaryOp::Plus {
                // Unary plus is arithmetic: an unknown operand bit makes the
                // whole result unknown (IEEE 1800-2023 11.4.3).
                let width = celox_slt::get_width(inner, arena);
                let zero = arena
                    .alloc(SLTNode::Constant(
                        BigUint::default(),
                        BigUint::default(),
                        width,
                        procedural::node_is_signed(arena, inner),
                    ))
                    .ok()?;
                return Some((
                    arena
                        .alloc(SLTNode::Binary(inner, BinaryOp::Add, zero))
                        .ok()?,
                    sources,
                ));
            }
            Some((
                arena
                    .alloc(SLTNode::Unary(unary_op_from_sv(*op)?, inner))
                    .ok()?,
                sources,
            ))
        }
        sv::ir::Expr::Resize {
            expr,
            width,
            signed,
        } => {
            let (inner, sources) = lower_expr_with_context(
                expr,
                variables,
                name_to_id,
                constants,
                parameter_types,
                arena,
                Some(*width),
                Some(*signed),
            )?;
            let resized = coerce_node_width(arena, inner, Some(*width), *signed).ok()?;
            Some((
                coerce_node_width(
                    arena,
                    resized,
                    context_width,
                    context_signed.unwrap_or(*signed),
                )
                .ok()?,
                sources,
            ))
        }
        sv::ir::Expr::Binary { left, op, right } => {
            let comparison = matches!(
                op,
                sv::ir::BinaryOp::Eq
                    | sv::ir::BinaryOp::Ne
                    | sv::ir::BinaryOp::EqCase
                    | sv::ir::BinaryOp::NeCase
                    | sv::ir::BinaryOp::EqWildcard
                    | sv::ir::BinaryOp::NeWildcard
                    | sv::ir::BinaryOp::Lt
                    | sv::ir::BinaryOp::Le
                    | sv::ir::BinaryOp::Gt
                    | sv::ir::BinaryOp::Ge
            );
            let shift = matches!(
                op,
                sv::ir::BinaryOp::Shl | sv::ir::BinaryOp::Shr | sv::ir::BinaryOp::Sar
            );
            let logical = matches!(op, sv::ir::BinaryOp::LogicAnd | sv::ir::BinaryOp::LogicOr);
            let context_determined = !comparison && !logical;
            // An unsigned context makes the operands of a context-determined
            // operator unsigned, and `>>>` a logical shift (IEEE 1800-2023
            // 11.8.2).
            let unsigned_context = context_determined && context_signed == Some(false);
            let left_signed = !unsigned_context
                && sv_expr_is_signed_with_parameters(left, variables, name_to_id, parameter_types);
            let operands_signed = left_signed
                && sv_expr_is_signed_with_parameters(right, variables, name_to_id, parameter_types);
            let operator_signed = if matches!(op, sv::ir::BinaryOp::Sar) {
                left_signed
            } else {
                operands_signed
            };
            let natural_width =
                sv_expr_natural_width(expr, variables, name_to_id, constants, parameter_types);
            let operation_context = context_width
                .map(|width| width.max(natural_width.unwrap_or(width)))
                .or(natural_width);
            if matches!(op, sv::ir::BinaryOp::Pow) {
                // The base is context-determined and gives the result its
                // type; the exponent is self-determined (IEEE 1800-2023 11.6.1).
                let (base, mut sources) = lower_expr_with_context(
                    left,
                    variables,
                    name_to_id,
                    constants,
                    parameter_types,
                    arena,
                    operation_context,
                    Some(left_signed),
                )?;
                let base = coerce_node_width(arena, base, operation_context, left_signed).ok()?;
                let exponent_signed = sv_expr_is_signed_with_parameters(
                    right,
                    variables,
                    name_to_id,
                    parameter_types,
                );
                let (exponent, exponent_sources) = lower_expr_with_context(
                    right,
                    variables,
                    name_to_id,
                    constants,
                    parameter_types,
                    arena,
                    None,
                    None,
                )?;
                sources.extend(exponent_sources);
                let width = celox_slt::get_width(base, arena);
                let node = celox_frontend_core::symbolic::pow::lower_runtime_pow(
                    arena,
                    base,
                    exponent,
                    width,
                    exponent_signed,
                    left_signed,
                )
                .ok()?;
                return Some((node, sources));
            }
            let comparison_context = comparison
                .then(|| {
                    sv_comparison_operand_width(
                        left,
                        right,
                        variables,
                        name_to_id,
                        constants,
                        parameter_types,
                    )
                })
                .flatten();
            let left_context = if comparison {
                comparison_context
            } else {
                context_determined.then_some(operation_context).flatten()
            };
            let right_context = if comparison {
                comparison_context
            } else {
                (context_determined && !shift)
                    .then_some(operation_context)
                    .flatten()
            };
            // Self-determined operands (shift RHS and both operands of `&&`/`||`)
            // must not inherit outer or sibling signedness (IEEE 1800-2023 11.6.1, 11.8.2).
            let left_signed_context = if logical {
                None
            } else if shift {
                Some(left_signed)
            } else {
                Some(operands_signed)
            };
            let right_signed_context = if logical || shift {
                None
            } else {
                Some(operands_signed)
            };
            let left_fill = (comparison || shift)
                .then(|| expr_unbased_fill_literal(left))
                .flatten();
            let right_fill = (comparison || shift)
                .then(|| expr_unbased_fill_literal(right))
                .flatten();
            let ((mut left, mut sources), (mut right, right_sources)) =
                match (left_fill, right_fill) {
                    (Some(left_fill), Some(right_fill)) => {
                        let left_width = if shift { left_context.unwrap_or(1) } else { 1 };
                        (
                            (
                                lower_unbased_fill_literal_slt(arena, left_fill, left_width)?,
                                HashSet::default(),
                            ),
                            (
                                lower_unbased_fill_literal_slt(arena, right_fill, 1)?,
                                HashSet::default(),
                            ),
                        )
                    }
                    (Some(fill), None) => {
                        let right = lower_expr_with_context(
                            right,
                            variables,
                            name_to_id,
                            constants,
                            parameter_types,
                            arena,
                            right_context,
                            right_signed_context,
                        )?;
                        let width = if shift {
                            left_context.unwrap_or(1)
                        } else {
                            celox_slt::get_width(right.0, arena)
                        };
                        (
                            (
                                lower_unbased_fill_literal_slt(arena, fill, width)?,
                                HashSet::default(),
                            ),
                            right,
                        )
                    }
                    (None, Some(fill)) => {
                        let left = lower_expr_with_context(
                            left,
                            variables,
                            name_to_id,
                            constants,
                            parameter_types,
                            arena,
                            left_context,
                            left_signed_context,
                        )?;
                        let width = if shift {
                            1
                        } else {
                            celox_slt::get_width(left.0, arena)
                        };
                        (
                            left,
                            (
                                lower_unbased_fill_literal_slt(arena, fill, width)?,
                                HashSet::default(),
                            ),
                        )
                    }
                    (None, None) => (
                        lower_expr_with_context(
                            left,
                            variables,
                            name_to_id,
                            constants,
                            parameter_types,
                            arena,
                            left_context,
                            left_signed_context,
                        )?,
                        lower_expr_with_context(
                            right,
                            variables,
                            name_to_id,
                            constants,
                            parameter_types,
                            arena,
                            right_context,
                            right_signed_context,
                        )?,
                    ),
                };
            // An operand of a known value that decides `&&` or `||` is the
            // result: a left one leaves the right operand unevaluated (IEEE
            // 1800-2023 11.4.7), and a right one decides it whatever the left
            // operand is, an unknown included (`x || 1` is 1, `x && 0` is 0).
            // Lowered expressions have no side effects, so the result reads
            // neither: a parameter that turns a term off, as in
            // `Pass && wvalid_i` or `full_q || Pass == 1'b0`, leaves it
            // reading nothing.
            let deciding = |node| {
                known_truth(arena, node).filter(|&truth| {
                    matches!(
                        (op, truth),
                        (sv::ir::BinaryOp::LogicAnd, false) | (sv::ir::BinaryOp::LogicOr, true)
                    )
                })
            };
            if let Some(truth) = deciding(left).or_else(|| deciding(right)) {
                let node = arena
                    .alloc(SLTNode::Constant(
                        BigUint::from(u32::from(truth)),
                        BigUint::from(0u32),
                        1,
                        false,
                    ))
                    .ok()?;
                return Some((node, HashSet::default()));
            }
            sources.extend(right_sources);
            if context_determined {
                left = coerce_node_width(
                    arena,
                    left,
                    left_context,
                    if shift { left_signed } else { operands_signed },
                )
                .ok()?;
                if !shift {
                    right = coerce_node_width(arena, right, right_context, operands_signed).ok()?;
                }
            }
            if comparison {
                let common_width =
                    celox_slt::get_width(left, arena).max(celox_slt::get_width(right, arena));
                left = coerce_node_width(arena, left, Some(common_width), operands_signed).ok()?;
                right =
                    coerce_node_width(arena, right, Some(common_width), operands_signed).ok()?;
            }
            Some((
                arena
                    .alloc(SLTNode::Binary(
                        left,
                        binary_op_from_sv(*op, operator_signed)?,
                        right,
                    ))
                    .ok()?,
                sources,
            ))
        }
        sv::ir::Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            let arms_signed = sv_expr_is_signed_with_parameters(
                then_expr,
                variables,
                name_to_id,
                parameter_types,
            ) && sv_expr_is_signed_with_parameters(
                else_expr,
                variables,
                name_to_id,
                parameter_types,
            ) && context_signed != Some(false);
            let arm_context =
                sv_expr_natural_width(expr, variables, name_to_id, constants, parameter_types)
                    .map(|natural_width| {
                        context_width.map_or(natural_width, |width| width.max(natural_width))
                    })
                    .or(context_width);
            let float_condition = floating::condition(condition, variables, name_to_id);
            let (condition, mut sources) = lower_expr(
                &float_condition,
                variables,
                name_to_id,
                constants,
                parameter_types,
                arena,
            )?;
            let (mut then_expr, then_sources) = lower_expr_with_context(
                then_expr,
                variables,
                name_to_id,
                constants,
                parameter_types,
                arena,
                arm_context,
                Some(arms_signed),
            )?;
            let (mut else_expr, else_sources) = lower_expr_with_context(
                else_expr,
                variables,
                name_to_id,
                constants,
                parameter_types,
                arena,
                arm_context,
                Some(arms_signed),
            )?;
            let width =
                celox_slt::get_width(then_expr, arena).max(celox_slt::get_width(else_expr, arena));
            then_expr = coerce_node_width(arena, then_expr, Some(width), arms_signed).ok()?;
            else_expr = coerce_node_width(arena, else_expr, Some(width), arms_signed).ok()?;
            // A condition of a known value selects its arm, without the
            // other, which is not evaluated (IEEE 1800-2023 11.4.11).
            if let Some(truth) = known_truth(arena, condition) {
                let (arm, arm_sources) = if truth {
                    (then_expr, then_sources)
                } else {
                    (else_expr, else_sources)
                };
                sources.extend(arm_sources);
                return Some((arm, sources));
            }
            sources.extend(then_sources);
            sources.extend(else_sources);
            let node = if two_state_comparison(arena, variables, condition) {
                arena.alloc(SLTNode::Mux {
                    cond: condition,
                    then_expr,
                    else_expr,
                })
            } else if let Some(layout) = elements {
                let node =
                    lower_element_conditional(arena, condition, then_expr, else_expr, layout)?;
                return Some((node, sources));
            } else {
                celox_frontend_core::symbolic::conditional::integral_conditional(
                    arena, condition, then_expr, else_expr,
                )
            };
            Some((node.ok()?, sources))
        }
        sv::ir::Expr::Call {
            callee: sv::ir::Callee::Lookup { width, signed },
            args,
            ..
        } => {
            let mut sources = HashSet::default();
            let node = lower_lookup(
                args,
                *width,
                *signed,
                arena,
                &mut |expr, arena, context_width, context_signed| {
                    let (node, expr_sources) = lower_expr_with_context(
                        expr,
                        variables,
                        name_to_id,
                        constants,
                        parameter_types,
                        arena,
                        context_width,
                        context_signed,
                    )?;
                    sources.extend(expr_sources);
                    Some(node)
                },
            )?;
            Some((node, sources))
        }
        sv::ir::Expr::Call {
            callee: sv::ir::Callee::Stream(stream),
            args,
            ..
        } => {
            let mut sources = HashSet::default();
            let node = lower_stream(
                args,
                stream,
                arena,
                &mut |expr, arena, context_width, context_signed| {
                    let (node, expr_sources) = lower_expr_with_context(
                        expr,
                        variables,
                        name_to_id,
                        constants,
                        parameter_types,
                        arena,
                        context_width,
                        context_signed,
                    )?;
                    sources.extend(expr_sources);
                    Some(node)
                },
            )?;
            Some((
                coerce_node_width(arena, node, context_width, context_signed.unwrap_or(false))
                    .ok()?,
                sources,
            ))
        }
        sv::ir::Expr::Inside { expr, items } => lower_inside_expr(
            expr,
            items,
            variables,
            name_to_id,
            constants,
            parameter_types,
            arena,
            context_width,
            context_signed,
        ),
        sv::ir::Expr::Call {
            callee: sv::ir::Callee::System(function),
            args,
            ..
        } if function.result_type().is_some() => {
            let mut operands = Vec::with_capacity(args.len());
            let mut sources = HashSet::default();

            for arg in args {
                let arg = arg.as_ref()?;
                let width =
                    sv_expr_natural_width(arg, variables, name_to_id, constants, parameter_types)?;
                let (inner, arg_sources) = lower_expr_with_context(
                    arg,
                    variables,
                    name_to_id,
                    constants,
                    parameter_types,
                    arena,
                    Some(width),
                    None,
                )?;
                operands.push(inner);
                sources.extend(arg_sources);
            }
            Some((
                lower_bit_vector_function_slt(
                    arena,
                    *function,
                    &operands,
                    context_width,
                    context_signed,
                )?,
                sources,
            ))
        }
        sv::ir::Expr::Call { .. } => None,
    }
}

fn select_can_narrow_source_ranges(expr: &sv::ir::Expr) -> bool {
    match expr {
        sv::ir::Expr::Ident(_) => true,
        sv::ir::Expr::Select { expr, .. } => select_can_narrow_source_ranges(expr),
        _ => false,
    }
}

pub(super) fn select_sources<A: std::hash::Hash + Eq + Clone>(
    expr: &sv::ir::Expr,
    sources: HashSet<VarAtomBase<A>>,
    access: BitAccess,
) -> Option<HashSet<VarAtomBase<A>>> {
    if !select_can_narrow_source_ranges(expr) {
        return Some(sources);
    }
    sources
        .into_iter()
        .map(|source| {
            Some(VarAtomBase::new(
                source.id,
                source.access.lsb.checked_add(access.lsb)?,
                source.access.lsb.checked_add(access.msb)?,
            ))
        })
        .collect()
}

/// Lower `selector inside { items }` directly to SLT nodes (IEEE 1800-2023
/// 11.4.13). Bounded ranges `[low:high]` guard against empty ranges (`low > high`)
/// using the full `(selector, low, high)` width, signedness, and float precision
/// context, while each membership bound comparison preserves its pair context.
#[allow(clippy::too_many_arguments)]
fn lower_inside_expr(
    selector: &sv::ir::Expr,
    items: &[sv::ir::InsideItem],
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
    arena: &mut SLTNodeArena<SourceVarId>,
    context_width: Option<usize>,
    context_signed: Option<bool>,
) -> Option<(celox_slt::NodeId, HashSet<VarAtomBase<SourceVarId>>)> {
    use celox_sir::{FloatBinaryOp as FB, FloatPrecision as FP};

    let common_fp = |a: Option<FP>, b: Option<FP>| match (a, b) {
        (Some(FP::F64), _) | (_, Some(FP::F64)) => Some(FP::F64),
        _ => a.or(b),
    };
    let mut sources = HashSet::default();
    if items.is_empty() {
        let zero = arena
            .alloc(SLTNode::Constant(
                BigUint::default(),
                BigUint::default(),
                1,
                false,
            ))
            .ok()?;
        let coerced =
            coerce_node_width(arena, zero, context_width, context_signed.unwrap_or(false)).ok()?;
        return Some((coerced, sources));
    }

    let sel_fp = floating::precision(selector, variables, name_to_id);
    let sel_signed =
        sv_expr_is_signed_with_parameters(selector, variables, name_to_id, parameter_types);
    let width_of = |e: &sv::ir::Expr| -> Option<Option<usize>> {
        if expr_unbased_fill_literal(e).is_some() {
            Some(None)
        } else {
            Some(Some(sv_expr_natural_width(
                e,
                variables,
                name_to_id,
                constants,
                parameter_types,
            )?))
        }
    };
    let lower_sized_integral = |e: &sv::ir::Expr,
                                width: usize,
                                signed: bool,
                                arena: &mut SLTNodeArena<SourceVarId>,
                                sources: &mut HashSet<VarAtomBase<SourceVarId>>|
     -> Option<celox_slt::NodeId> {
        if let Some(fill) = expr_unbased_fill_literal(e) {
            return lower_unbased_fill_literal_slt(arena, fill, width);
        }
        let (node, expr_sources) = lower_expr_with_context(
            e,
            variables,
            name_to_id,
            constants,
            parameter_types,
            arena,
            Some(width),
            Some(signed),
        )?;
        sources.extend(expr_sources);
        coerce_node_width(arena, node, Some(width), signed).ok()
    };
    let lower_binary = |left: &sv::ir::Expr,
                        op: sv::ir::BinaryOp,
                        right: &sv::ir::Expr,
                        arena: &mut SLTNodeArena<SourceVarId>,
                        sources: &mut HashSet<VarAtomBase<SourceVarId>>|
     -> Option<celox_slt::NodeId> {
        let expr = sv::ir::Expr::Binary {
            left: Box::new(left.clone()),
            op,
            right: Box::new(right.clone()),
        };
        let (node, expr_sources) = lower_expr_with_context(
            &expr,
            variables,
            name_to_id,
            constants,
            parameter_types,
            arena,
            Some(1),
            Some(false),
        )?;
        sources.extend(expr_sources);
        Some(node)
    };
    let mut terms = Vec::with_capacity(items.len());
    for item in items {
        let term = match item {
            sv::ir::InsideItem::Value(value) => {
                let op = if sel_fp.is_some()
                    || floating::precision(value, variables, name_to_id).is_some()
                {
                    sv::ir::BinaryOp::Eq
                } else {
                    sv::ir::BinaryOp::EqWildcard
                };
                lower_binary(selector, op, value, arena, &mut sources)?
            }
            sv::ir::InsideItem::Range { low, high } => {
                match (low.is_unbounded_endpoint(), high.is_unbounded_endpoint()) {
                    (true, true) => lower_binary(
                        selector,
                        sv::ir::BinaryOp::Eq,
                        selector,
                        arena,
                        &mut sources,
                    )?,
                    (false, true) => {
                        lower_binary(selector, sv::ir::BinaryOp::Ge, low, arena, &mut sources)?
                    }
                    (true, false) => {
                        lower_binary(selector, sv::ir::BinaryOp::Le, high, arena, &mut sources)?
                    }
                    (false, false) => {
                        let lo_fp = floating::precision(low, variables, name_to_id);
                        let hi_fp = floating::precision(high, variables, name_to_id);
                        let guard_fp = common_fp(common_fp(sel_fp, lo_fp), hi_fp);
                        let non_empty = if let Some(p) = guard_fp {
                            let float_bound =
                                |bound: &sv::ir::Expr,
                                 bound_fp: Option<FP>,
                                 arena: &mut SLTNodeArena<SourceVarId>,
                                 sources: &mut HashSet<VarAtomBase<SourceVarId>>|
                                 -> Option<celox_slt::NodeId> {
                                    if let Some(from) = bound_fp {
                                        let (node, s) = lower_expr_with_context(
                                            bound,
                                            variables,
                                            name_to_id,
                                            constants,
                                            parameter_types,
                                            arena,
                                            None,
                                            None,
                                        )?;
                                        sources.extend(s);
                                        return floating::convert(
                                            arena,
                                            node,
                                            Some(from),
                                            Some(p),
                                            0,
                                            false,
                                            true,
                                        );
                                    }
                                    let bound_signed = sv_expr_is_signed_with_parameters(
                                        bound,
                                        variables,
                                        name_to_id,
                                        parameter_types,
                                    );
                                    let (node, signed) = if sel_fp.is_some() {
                                        let (n, s) = lower_expr_with_context(
                                            bound,
                                            variables,
                                            name_to_id,
                                            constants,
                                            parameter_types,
                                            arena,
                                            None,
                                            None,
                                        )?;
                                        sources.extend(s);
                                        (n, bound_signed)
                                    } else {
                                        let w = width_of(selector)?
                                            .into_iter()
                                            .chain(width_of(bound)?)
                                            .max()
                                            .unwrap_or(1);
                                        let s = sel_signed && bound_signed;
                                        (lower_sized_integral(bound, w, s, arena, sources)?, s)
                                    };
                                    floating::convert(arena, node, None, Some(p), 0, signed, true)
                                };
                            let l = float_bound(low, lo_fp, arena, &mut sources)?;
                            let h = float_bound(high, hi_fp, arena, &mut sources)?;
                            arena
                                .alloc(SLTNode::Binary(
                                    l,
                                    BinaryOp::Float {
                                        op: FB::Le,
                                        precision: p,
                                    },
                                    h,
                                ))
                                .ok()?
                        } else {
                            let w_all = [width_of(selector)?, width_of(low)?, width_of(high)?]
                                .into_iter()
                                .flatten()
                                .max()
                                .unwrap_or(1);
                            let s_all = sel_signed
                                && sv_expr_is_signed_with_parameters(
                                    low,
                                    variables,
                                    name_to_id,
                                    parameter_types,
                                )
                                && sv_expr_is_signed_with_parameters(
                                    high,
                                    variables,
                                    name_to_id,
                                    parameter_types,
                                );
                            let l = lower_sized_integral(low, w_all, s_all, arena, &mut sources)?;
                            let h = lower_sized_integral(high, w_all, s_all, arena, &mut sources)?;
                            let le_op = if s_all { BinaryOp::LeS } else { BinaryOp::LeU };
                            arena.alloc(SLTNode::Binary(l, le_op, h)).ok()?
                        };
                        let ge_low =
                            lower_binary(selector, sv::ir::BinaryOp::Ge, low, arena, &mut sources)?;
                        let le_high = lower_binary(
                            selector,
                            sv::ir::BinaryOp::Le,
                            high,
                            arena,
                            &mut sources,
                        )?;
                        let in_bounds = arena
                            .alloc(SLTNode::Binary(ge_low, BinaryOp::LogicAnd, le_high))
                            .ok()?;
                        arena
                            .alloc(SLTNode::Binary(non_empty, BinaryOp::LogicAnd, in_bounds))
                            .ok()?
                    }
                }
            }
        };
        terms.push(term);
    }
    fn combine(
        terms: &mut impl Iterator<Item = celox_slt::NodeId>,
        count: usize,
        arena: &mut SLTNodeArena<SourceVarId>,
    ) -> Option<celox_slt::NodeId> {
        match count {
            0 => None,
            1 => terms.next(),
            _ => {
                let half = count / 2;
                let left = combine(terms, half, arena)?;
                let right = combine(terms, count - half, arena)?;
                arena
                    .alloc(SLTNode::Binary(left, BinaryOp::LogicOr, right))
                    .ok()
            }
        }
    }
    let count = terms.len();
    let result = combine(&mut terms.into_iter(), count, arena)?;
    let coerced = coerce_node_width(
        arena,
        result,
        context_width,
        context_signed.unwrap_or(false),
    )
    .ok()?;
    Some((coerced, sources))
}
