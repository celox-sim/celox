//! Operator and call lowering for SystemVerilog expressions.

use super::*;

pub(super) fn parameter_value_bits(value: i128, width: usize) -> BigUint {
    let modulus = BigUint::from(1u8) << width;
    if value >= 0 {
        BigUint::from(value as u128) % modulus
    } else {
        let remainder = BigUint::from(value.unsigned_abs()) % &modulus;
        if remainder == BigUint::default() {
            remainder
        } else {
            modulus - remainder
        }
    }
}

fn slice<A: std::hash::Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    expr: NodeId,
    (lsb, width): (usize, usize),
) -> Option<NodeId> {
    if lsb == 0 && width == celox_slt::get_width(expr, arena) {
        return Some(expr);
    }
    arena
        .alloc(SLTNode::Slice {
            expr,
            access: BitAccess::new(lsb, lsb + width - 1),
        })
        .ok()
}

/// A [`sv::ir::Callee::Stream`] call as slices and concatenations of its
/// arguments, each lowered once. `lower` lowers an operand with a context
/// width and signedness.
pub(super) fn lower_stream<A: std::hash::Hash + Eq + Clone>(
    args: &[Option<sv::ir::Expr>],
    stream: &sv::ir::Stream,
    arena: &mut SLTNodeArena<A>,
    lower: &mut dyn FnMut(
        &sv::ir::Expr,
        &mut SLTNodeArena<A>,
        Option<usize>,
        Option<bool>,
    ) -> Option<NodeId>,
) -> Option<NodeId> {
    // The ranges of `expr`, the first in the most significant bits.
    fn gather<A: std::hash::Hash + Eq + Clone>(
        arena: &mut SLTNodeArena<A>,
        expr: NodeId,
        ranges: Vec<(usize, usize)>,
    ) -> Option<NodeId> {
        if let [range] = ranges.as_slice() {
            return slice(arena, expr, *range);
        }
        let parts = ranges
            .into_iter()
            .map(|range| Some((slice(arena, expr, range)?, range.1)))
            .collect::<Option<Vec<_>>>()?;
        arena.alloc(SLTNode::Concat(parts)).ok()
    }
    let mut parts = Vec::with_capacity(args.len());
    for (arg, layout) in args.iter().zip(&stream.args) {
        // An operand is evaluated in its own self-determined type (11.4.14.1).
        let node = lower(arg.as_ref()?, arena, None, None)?;
        let node = coerce_node_width(arena, node, Some(layout.width), false).ok()?;
        for field in layout.source_ranges() {
            let part = if let Some(lsb) = field.lsb {
                let part = slice(arena, node, (lsb, field.width))?;
                if field.two_state {
                    arena
                        .alloc(SLTNode::Unary(UnaryOp::ToTwoState, part))
                        .ok()?
                } else {
                    part
                }
            } else {
                let mask = if field.two_state {
                    BigUint::default()
                } else {
                    (BigUint::from(1u8) << field.width) - 1u8
                };
                arena
                    .alloc(SLTNode::Constant(mask.clone(), mask, field.width, false))
                    .ok()?
            };
            parts.push((part, field.width));
        }
    }
    let generic = match parts.as_slice() {
        [(node, _)] => *node,
        _ => arena.alloc(SLTNode::Concat(parts)).ok()?,
    };
    let (width, stream_width) = (stream.width(), stream.stream_width());
    let ordered = if stream.unpack {
        let source = stream.args.first()?.width;
        let packed = slice(
            arena,
            generic,
            (source.checked_sub(stream_width)?, stream_width),
        )?;
        // The packed stream holds the blocks most significant first: put
        // each back at its place in the stream.
        let mut lsb = stream_width;
        let mut blocks = stream
            .blocks(stream_width)
            .into_iter()
            .map(|(block, size)| {
                lsb -= size;
                (block, (lsb, size))
            })
            .collect::<Vec<_>>();
        blocks.sort_by_key(|block| std::cmp::Reverse(block.0));
        gather(
            arena,
            packed,
            blocks.into_iter().map(|(_, range)| range).collect(),
        )?
    } else {
        let ordered = gather(arena, generic, stream.blocks(stream_width))?;
        if width > stream_width {
            let fill = width - stream_width;
            let zeros = arena
                .alloc(SLTNode::Constant(
                    BigUint::default(),
                    BigUint::default(),
                    fill,
                    false,
                ))
                .ok()?;
            arena
                .alloc(SLTNode::Concat(vec![
                    (ordered, stream_width),
                    (zeros, fill),
                ]))
                .ok()?
        } else {
            ordered
        }
    };
    if stream.targets.iter().all(|target| target.element.is_none()) {
        return Some(ordered);
    }
    let mut lsb = width;
    let mut parts = Vec::with_capacity(stream.targets.len());
    for target in &stream.targets {
        lsb -= target.width;
        let part = slice(arena, ordered, (lsb, target.width))?;
        parts.push((
            gather(arena, part, target.elements(target.width))?,
            target.width,
        ));
    }
    arena.alloc(SLTNode::Concat(parts)).ok()
}

fn element_equal<A: std::hash::Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    left: NodeId,
    right: NodeId,
    width: usize,
    element: &sv::ir::ConditionalElement,
) -> Option<NodeId> {
    use sv::ir::ConditionalElement;
    if let ConditionalElement::Record(record) = element {
        // The gaps between real fields contain integral values and handles.
        // A record never contains another record descriptor.
        let mut equal = None;
        let mut compare = |lsb, bits, kind| {
            let a = slice(arena, left, (lsb, bits))?;
            let b = slice(arena, right, (lsb, bits))?;
            let same = element_equal(arena, a, b, bits, &kind)?;
            equal = Some(match equal {
                Some(prev) => arena
                    .alloc(SLTNode::Binary(prev, BinaryOp::And, same))
                    .ok()?,
                None => same,
            });
            Some(())
        };
        let mut next = 0;
        for &(offset, precision) in &record.floats {
            if next < offset {
                compare(next, offset - next, ConditionalElement::Bits)?;
            }
            compare(
                offset,
                precision.width(),
                ConditionalElement::Real(precision),
            )?;
            next = offset + precision.width();
        }
        if next < width {
            compare(next, width - next, ConditionalElement::Bits)?;
        }
        return equal;
    }
    let &ConditionalElement::Real(precision) = element else {
        let equal = arena
            .alloc(SLTNode::Binary(left, BinaryOp::Eq, right))
            .ok()?;
        return arena.alloc(SLTNode::Unary(UnaryOp::ToTwoState, equal)).ok();
    };
    // A top-level element can itself be an array. Compare every real
    // numerically (+0 equals -0, NaN differs even from itself).
    let bits = precision.width();
    if !width.is_multiple_of(bits) {
        return None;
    }
    let op = BinaryOp::Float {
        op: celox_design::FloatBinaryOp::Eq,
        precision,
    };
    let mut equal = None;
    for lsb in (0..width).step_by(bits) {
        let a = slice(arena, left, (lsb, bits))?;
        let b = slice(arena, right, (lsb, bits))?;
        let same = arena.alloc(SLTNode::Binary(a, op, b)).ok()?;
        equal = Some(match equal {
            Some(prev) => arena
                .alloc(SLTNode::Binary(prev, BinaryOp::And, same))
                .ok()?,
            None => same,
        });
    }
    equal
}

/// For an ambiguous predicate, keep an element only when the two
/// elements compare logically equal (11.4.5, 11.4.11). An unknown
/// comparison takes the default for the entire element (Table 7-1).
pub(super) fn lower_element_conditional<A: std::hash::Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    condition: NodeId,
    then_expr: NodeId,
    else_expr: NodeId,
    layout: &sv::ir::ConditionalLayout,
) -> Option<NodeId> {
    let sv::ir::ConditionalLayout {
        width,
        element_width,
        ref element,
    } = *layout;
    let selected = arena
        .alloc(SLTNode::Mux {
            cond: condition,
            then_expr,
            else_expr,
        })
        .ok()?;
    if celox_slt::is_known_two_state_node(condition, arena) {
        return Some(selected);
    }
    if width != celox_slt::get_width(selected, arena)
        || element_width == 0
        || !width.is_multiple_of(element_width)
    {
        return None;
    }
    // A multi-bit predicate with any known one is unambiguously true.
    let truth = arena.alloc(SLTNode::Unary(UnaryOp::Or, condition)).ok()?;
    let inverse = arena.alloc(SLTNode::Unary(UnaryOp::LogicNot, truth)).ok()?;
    let definite = arena
        .alloc(SLTNode::Binary(truth, BinaryOp::Or, inverse))
        .ok()?;
    let known = arena
        .alloc(SLTNode::Unary(UnaryOp::ToTwoState, definite))
        .ok()?;
    let (value, mask) = match element {
        sv::ir::ConditionalElement::Logic => {
            let x = (BigUint::from(1u8) << element_width) - 1u8;
            (x.clone(), x)
        }
        sv::ir::ConditionalElement::Record(record) => {
            (record.default_value.clone(), record.default_mask.clone())
        }
        _ => (BigUint::default(), BigUint::default()),
    };
    let default = arena
        .alloc(SLTNode::Constant(value, mask, element_width, false))
        .ok()?;
    let mut elements = Vec::new();
    for index in (0..width / element_width).rev() {
        let lsb = index * element_width;
        let left = slice(arena, then_expr, (lsb, element_width))?;
        let right = slice(arena, else_expr, (lsb, element_width))?;
        let equal = element_equal(arena, left, right, element_width, element)?;
        let value = arena
            .alloc(SLTNode::Mux {
                cond: equal,
                then_expr: left,
                else_expr: default,
            })
            .ok()?;
        elements.push((value, element_width));
    }
    let merged = arena.alloc(SLTNode::Concat(elements)).ok()?;
    arena
        .alloc(SLTNode::Mux {
            cond: known,
            then_expr: selected,
            else_expr: merged,
        })
        .ok()
}

/// A [`sv::ir::Callee::Lookup`] call as nested multiplexers of case
/// equalities. The selector is lowered once and its node shared by every
/// comparison, so nested lookups lower in linear time. `lower` lowers an
/// operand with a context width and signedness.
pub(super) fn lower_lookup<A: std::hash::Hash + Eq + Clone>(
    args: &[Option<sv::ir::Expr>],
    width: usize,
    signed: bool,
    arena: &mut SLTNodeArena<A>,
    lower: &mut dyn FnMut(
        &sv::ir::Expr,
        &mut SLTNodeArena<A>,
        Option<usize>,
        Option<bool>,
    ) -> Option<NodeId>,
) -> Option<NodeId> {
    let (selector, rest) = args.split_first()?;
    let (default, pairs) = rest.split_last()?;
    let (pairs, []) = pairs.as_chunks::<2>() else {
        return None;
    };
    let selector = lower(selector.as_ref()?, arena, None, None)?;
    let resized = |expr: &Option<sv::ir::Expr>| {
        Some(sv::ir::Expr::Resize {
            expr: Box::new(expr.clone()?),
            width,
            signed,
        })
    };
    let mut result = lower(&resized(default)?, arena, Some(width), Some(signed))?;
    for [key, value] in pairs.iter().rev() {
        let key = lower(key.as_ref()?, arena, None, None)?;
        let compared = celox_slt::get_width(selector, arena).max(celox_slt::get_width(key, arena));
        let left = coerce_node_width(arena, selector, Some(compared), false).ok()?;
        let right = coerce_node_width(arena, key, Some(compared), false).ok()?;
        let cond = arena
            .alloc(SLTNode::Binary(left, BinaryOp::EqCase, right))
            .ok()?;
        let then_expr = lower(&resized(value)?, arena, Some(width), Some(signed))?;
        result = arena
            .alloc(SLTNode::Mux {
                cond,
                then_expr,
                else_expr: result,
            })
            .ok()?;
    }
    Some(result)
}

/// A fixed-size array in an inside set can contribute thousands of terms.
/// Preserve evaluation order while bounding the depth of the lowered tree.
pub(super) fn any_match(mut terms: impl ExactSizeIterator<Item = sv::ir::Expr>) -> sv::ir::Expr {
    fn build(terms: &mut impl Iterator<Item = sv::ir::Expr>, count: usize) -> sv::ir::Expr {
        match count {
            0 => sv::ir::Expr::Literal("1'b0".into()),
            1 => terms.next().expect("iterator has its declared length"),
            _ => sv::ir::Expr::Binary {
                left: Box::new(build(terms, count / 2)),
                op: sv::ir::BinaryOp::LogicOr,
                right: Box::new(build(terms, count - count / 2)),
            },
        }
    }
    let count = terms.len();
    build(&mut terms, count)
}

/// IEEE 1800-2023 11.4.13: choose equality per value, so that a real
/// elsewhere in the set does not disable integral wildcard matching.
pub(super) fn inside_as_comparisons(
    expr: &sv::ir::Expr,
    items: &[sv::ir::InsideItem],
    strings: bool,
    is_real: impl Fn(&sv::ir::Expr) -> bool,
) -> sv::ir::Expr {
    let nonintegral = strings || is_real(expr);
    let compare =
        |left: sv::ir::Expr, op: sv::ir::BinaryOp, right: sv::ir::Expr| sv::ir::Expr::Binary {
            left: Box::new(left),
            op,
            right: Box::new(right),
        };
    let ordered = |left: &sv::ir::Expr, op, right: &sv::ir::Expr| {
        if strings {
            let ordering = sv::ir::Expr::Call {
                callee: sv::ir::Callee::String(sv::ir::StringOp::Compare),
                args: vec![Some(left.clone()), Some(right.clone())],
                arg_order: Vec::new(),
            };
            compare(ordering, op, sv::ir::Expr::Literal("0".into()))
        } else {
            compare(left.clone(), op, right.clone())
        }
    };
    any_match(items.iter().map(|item| match item {
        sv::ir::InsideItem::Value(value) => {
            let op = if nonintegral || is_real(value) {
                sv::ir::BinaryOp::Eq
            } else {
                sv::ir::BinaryOp::EqWildcard
            };
            compare(expr.clone(), op, value.clone())
        }
        sv::ir::InsideItem::Range { low, high } => {
            match (low.is_unbounded_endpoint(), high.is_unbounded_endpoint()) {
                // IEEE 1800-2023 11.4.13: if low > high, the range is empty
                // and membership is 1'b0 even when the LHS contains x/z.
                (false, false) => compare(
                    ordered(low, sv::ir::BinaryOp::Le, high),
                    sv::ir::BinaryOp::LogicAnd,
                    compare(
                        ordered(expr, sv::ir::BinaryOp::Ge, low),
                        sv::ir::BinaryOp::LogicAnd,
                        ordered(expr, sv::ir::BinaryOp::Le, high),
                    ),
                ),
                (true, false) => ordered(expr, sv::ir::BinaryOp::Le, high),
                (false, true) => ordered(expr, sv::ir::BinaryOp::Ge, low),
                (true, true) => compare(expr.clone(), sv::ir::BinaryOp::Eq, expr.clone()),
            }
        }
    }))
}

/// IEEE 1800-2023 12.5.1: `casez` treats `z` (payload 0, mask 1) in either
/// operand as don't-care, while `x` (payload 1, mask 1) is matched literally
/// like `===`. Both operands must already be coerced to the same width.
pub(super) fn casez_match_slt<A: std::hash::Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    consts: &mut procedural::ConstCache,
    left: NodeId,
    right: NodeId,
    four_state: bool,
) -> Result<NodeId, celox_slt::SLTNodeFactsError> {
    use num_traits::Zero;

    let width = celox_slt::get_width(left, arena).max(celox_slt::get_width(right, arena));
    if width == 0 {
        return arena.alloc(SLTNode::Constant(
            BigUint::from(1u8),
            BigUint::default(),
            1,
            false,
        ));
    }
    debug_assert_eq!(celox_slt::get_width(left, arena), width);
    debug_assert_eq!(celox_slt::get_width(right, arena), width);
    let all = (BigUint::from(1u8) << width) - BigUint::from(1u8);
    let l_const = procedural::slt_const4(arena, consts, left).map(|(v, m, _)| (v & &all, m & &all));
    let r_const =
        procedural::slt_const4(arena, consts, right).map(|(v, m, _)| (v & &all, m & &all));

    if let (Some((lv, lm)), Some((rv, rm))) = (&l_const, &r_const) {
        let lz = (&all ^ lv) & lm;
        let rz = (&all ^ rv) & rm;
        let care = &all ^ (&lz | &rz);
        let matched = (((lv ^ rv) | (lm ^ rm)) & &care).is_zero();
        return arena.alloc(SLTNode::Constant(
            BigUint::from(u8::from(matched)),
            BigUint::default(),
            1,
            false,
        ));
    }
    // An all-Z operand matches any value of the other operand.
    let all_z =
        |c: &Option<(BigUint, BigUint)>| c.as_ref().is_some_and(|(v, m)| ((&all ^ v) & m) == all);
    if all_z(&l_const) || all_z(&r_const) {
        return arena.alloc(SLTNode::Constant(
            BigUint::from(1u8),
            BigUint::default(),
            1,
            false,
        ));
    }

    let (lv, lm) = casez_planes(arena, consts, left, width, four_state)?;
    let (rv, rm) = casez_planes(arena, consts, right, width, four_state)?;

    match (lm, rm) {
        (None, None) => arena.alloc(SLTNode::Binary(lv, BinaryOp::Eq, rv)),
        (None, Some(rm_node)) => {
            if let Some((rv_val, rm_val)) = r_const {
                if !(&rv_val & &rm_val).is_zero() {
                    // Right requires an X bit, which a known-2-state left can never match.
                    return arena.alloc(SLTNode::Constant(
                        BigUint::default(),
                        BigUint::default(),
                        1,
                        false,
                    ));
                }
                let care = &all ^ &rm_val;
                let care_node = arena.alloc(SLTNode::Constant(
                    care.clone(),
                    BigUint::default(),
                    width,
                    false,
                ))?;
                let masked = arena.alloc(SLTNode::Binary(lv, BinaryOp::And, care_node))?;
                let expected = arena.alloc(SLTNode::Constant(
                    rv_val & care,
                    BigUint::default(),
                    width,
                    false,
                ))?;
                return arena.alloc(SLTNode::Binary(masked, BinaryOp::Eq, expected));
            }
            casez_match_one_masked(arena, lv, rv, rm_node, width)
        }
        (Some(lm_node), None) => {
            if let Some((lv_val, lm_val)) = l_const {
                if !(&lv_val & &lm_val).is_zero() {
                    // Left requires an X bit, which a known-2-state right can never match.
                    return arena.alloc(SLTNode::Constant(
                        BigUint::default(),
                        BigUint::default(),
                        1,
                        false,
                    ));
                }
                let care = &all ^ &lm_val;
                let care_node = arena.alloc(SLTNode::Constant(
                    care.clone(),
                    BigUint::default(),
                    width,
                    false,
                ))?;
                let masked = arena.alloc(SLTNode::Binary(rv, BinaryOp::And, care_node))?;
                let expected = arena.alloc(SLTNode::Constant(
                    lv_val & care,
                    BigUint::default(),
                    width,
                    false,
                ))?;
                return arena.alloc(SLTNode::Binary(masked, BinaryOp::Eq, expected));
            }
            casez_match_one_masked(arena, rv, lv, lm_node, width)
        }
        (Some(lm_node), Some(rm_node)) => {
            let not_lv = arena.alloc(SLTNode::Unary(UnaryOp::BitNot, lv))?;
            let lz = arena.alloc(SLTNode::Binary(not_lv, BinaryOp::And, lm_node))?;
            let not_rv = arena.alloc(SLTNode::Unary(UnaryOp::BitNot, rv))?;
            let rz = arena.alloc(SLTNode::Binary(not_rv, BinaryOp::And, rm_node))?;
            let any_z = arena.alloc(SLTNode::Binary(lz, BinaryOp::Or, rz))?;
            let care = arena.alloc(SLTNode::Unary(UnaryOp::BitNot, any_z))?;
            let v_diff = arena.alloc(SLTNode::Binary(lv, BinaryOp::Xor, rv))?;
            let m_diff = arena.alloc(SLTNode::Binary(lm_node, BinaryOp::Xor, rm_node))?;
            let diff = arena.alloc(SLTNode::Binary(v_diff, BinaryOp::Or, m_diff))?;
            let care_diff = arena.alloc(SLTNode::Binary(diff, BinaryOp::And, care))?;
            let zero = arena.alloc(SLTNode::Constant(
                BigUint::default(),
                BigUint::default(),
                width,
                false,
            ))?;
            arena.alloc(SLTNode::Binary(care_diff, BinaryOp::Eq, zero))
        }
    }
}

fn casez_match_one_masked<A: std::hash::Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    known: NodeId,
    other_v: NodeId,
    other_m: NodeId,
    width: usize,
) -> Result<NodeId, celox_slt::SLTNodeFactsError> {
    let not_v = arena.alloc(SLTNode::Unary(UnaryOp::BitNot, other_v))?;
    let other_z = arena.alloc(SLTNode::Binary(not_v, BinaryOp::And, other_m))?;
    let care = arena.alloc(SLTNode::Unary(UnaryOp::BitNot, other_z))?;
    let v_diff = arena.alloc(SLTNode::Binary(known, BinaryOp::Xor, other_v))?;
    let diff = arena.alloc(SLTNode::Binary(v_diff, BinaryOp::Or, other_m))?;
    let care_diff = arena.alloc(SLTNode::Binary(diff, BinaryOp::And, care))?;
    let zero = arena.alloc(SLTNode::Constant(
        BigUint::default(),
        BigUint::default(),
        width,
        false,
    ))?;
    arena.alloc(SLTNode::Binary(care_diff, BinaryOp::Eq, zero))
}

fn casez_planes<A: std::hash::Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    consts: &mut procedural::ConstCache,
    node: NodeId,
    width: usize,
    four_state: bool,
) -> Result<(NodeId, Option<NodeId>), celox_slt::SLTNodeFactsError> {
    use num_traits::Zero;

    let all = (BigUint::from(1u8) << width) - BigUint::from(1u8);
    if let Some((val, mask, _)) = procedural::slt_const4(arena, consts, node) {
        let v = arena.alloc(SLTNode::Constant(
            val & &all,
            BigUint::default(),
            width,
            false,
        ))?;
        let mask = mask & &all;
        let m = if mask.is_zero() {
            None
        } else {
            Some(arena.alloc(SLTNode::Constant(mask, BigUint::default(), width, false))?)
        };
        return Ok((v, m));
    }
    if matches!(arena.get(node), SLTNode::Unary(UnaryOp::ToTwoState, _)) {
        return Ok((node, None));
    }
    if !four_state {
        if case_equality::is_known(arena, node)? {
            return Ok((node, None));
        }
        let (v, m) = project_two_state_planes(arena, consts, node)?;
        return Ok((v, Some(m)));
    }
    let words = width.next_multiple_of(64);
    let padded = if words == width {
        node
    } else {
        let zero = arena.alloc(SLTNode::Constant(
            BigUint::default(),
            BigUint::default(),
            words - width,
            false,
        ))?;
        arena.alloc(SLTNode::Concat(vec![(zero, words - width), (node, width)]))?
    };
    let planes = arena.alloc(SLTNode::Unary(UnaryOp::ToPlanes, padded))?;
    let val = arena.alloc(SLTNode::Slice {
        expr: planes,
        access: BitAccess::new(0, width - 1),
    })?;
    let mask = arena.alloc(SLTNode::Slice {
        expr: planes,
        access: BitAccess::new(words, words + width - 1),
    })?;
    Ok((val, Some(mask)))
}

fn project_two_state_planes<A: std::hash::Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    consts: &mut procedural::ConstCache,
    node: NodeId,
) -> Result<(NodeId, NodeId), celox_slt::SLTNodeFactsError> {
    let width = celox_slt::get_width(node, arena);
    if let Some((val, mask, _)) = procedural::slt_const4(arena, consts, node) {
        let all = (BigUint::from(1u8) << width) - BigUint::from(1u8);
        let v = arena.alloc(SLTNode::Constant(
            val & &all,
            BigUint::default(),
            width,
            false,
        ))?;
        let m = arena.alloc(SLTNode::Constant(
            mask & &all,
            BigUint::default(),
            width,
            false,
        ))?;
        return Ok((v, m));
    }
    match arena.get(node).clone() {
        SLTNode::Unary(UnaryOp::Ident, inner) | SLTNode::Capture { expr: inner, .. } => {
            project_two_state_planes(arena, consts, inner)
        }
        SLTNode::Unary(UnaryOp::ToTwoState, _) => {
            let zero = arena.alloc(SLTNode::Constant(
                BigUint::default(),
                BigUint::default(),
                width,
                false,
            ))?;
            Ok((node, zero))
        }
        SLTNode::Slice { expr, access } => {
            let (v, m) = project_two_state_planes(arena, consts, expr)?;
            Ok((
                arena.alloc(SLTNode::Slice { expr: v, access })?,
                arena.alloc(SLTNode::Slice { expr: m, access })?,
            ))
        }
        SLTNode::Concat(parts) => {
            let mut v_parts = Vec::with_capacity(parts.len());
            let mut m_parts = Vec::with_capacity(parts.len());
            for (part, part_width) in parts {
                let (pv, pm) = project_two_state_planes(arena, consts, part)?;
                v_parts.push((pv, part_width));
                m_parts.push((pm, part_width));
            }
            Ok((
                arena.alloc(SLTNode::Concat(v_parts))?,
                arena.alloc(SLTNode::Concat(m_parts))?,
            ))
        }
        SLTNode::Mux {
            cond,
            then_expr,
            else_expr,
        } => {
            let (tv, tm) = project_two_state_planes(arena, consts, then_expr)?;
            let (ev, em) = project_two_state_planes(arena, consts, else_expr)?;
            let cond = arena.alloc(SLTNode::Unary(UnaryOp::ToTwoState, cond))?;
            Ok((
                arena.alloc(SLTNode::Mux {
                    cond,
                    then_expr: tv,
                    else_expr: ev,
                })?,
                arena.alloc(SLTNode::Mux {
                    cond,
                    then_expr: tm,
                    else_expr: em,
                })?,
            ))
        }
        _ => {
            let zero = arena.alloc(SLTNode::Constant(
                BigUint::default(),
                BigUint::default(),
                width,
                false,
            ))?;
            Ok((node, zero))
        }
    }
}

// IEEE 1800-2023 20.9: bit vector functions return known counts/predicates.
pub(super) fn lower_bit_vector_function_slt<A: std::hash::Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    function: sv::ir::SystemFunction,
    operands: &[NodeId],
    context_width: Option<usize>,
    context_signed: Option<bool>,
) -> Option<NodeId> {
    let inner = *operands.first()?;
    let known = arena
        .alloc(SLTNode::Unary(UnaryOp::ToTwoState, inner))
        .ok()?;
    use sv::ir::SystemFunction;
    let (width, signed) = function.result_type()?;
    let result = match function {
        // The analyzer folds the code coverage calls to literals, and
        // `$get_coverage` is a coverage operation of the heap; none reach
        // here.
        SystemFunction::CoverageControl
        | SystemFunction::CoverageGetMax
        | SystemFunction::CoverageGet
        | SystemFunction::CoverageMerge
        | SystemFunction::CoverageSave
        | SystemFunction::GetCoverage => return None,
        SystemFunction::Process(_) => return None,
        SystemFunction::ResolveStrength => {
            net_strength::channel(arena, inner, Some(*operands.get(1)?), false).ok()?
        }
        SystemFunction::PassStrength { resistive } => {
            net_strength::channel(arena, inner, None, resistive).ok()?
        }
        SystemFunction::Countbits => {
            let controls = operands[1..]
                .iter()
                .map(|&expr| {
                    arena
                        .alloc(SLTNode::Slice {
                            expr,
                            access: BitAccess::new(0, 0),
                        })
                        .ok()
                })
                .collect::<Option<Vec<_>>>()?;
            let operand_width = celox_slt::get_width(inner, arena);
            let mut matches = Vec::with_capacity(operand_width);
            for bit in (0..operand_width).rev() {
                let selected = arena
                    .alloc(SLTNode::Slice {
                        expr: inner,
                        access: BitAccess::new(bit, bit),
                    })
                    .ok()?;
                let mut matched = None;
                for &control in &controls {
                    // Case equality distinguishes all four states and returns a
                    // known bit. OR makes repeated controls count only once.
                    let equal = arena
                        .alloc(SLTNode::Binary(selected, BinaryOp::EqCase, control))
                        .ok()?;
                    matched = Some(match matched {
                        None => equal,
                        Some(previous) => arena
                            .alloc(SLTNode::Binary(previous, BinaryOp::Or, equal))
                            .ok()?,
                    });
                }
                matches.push((matched?, 1));
            }
            let matching_bits = arena.alloc(SLTNode::Concat(matches)).ok()?;
            let count = arena
                .alloc(SLTNode::Unary(UnaryOp::PopCount, matching_bits))
                .ok()?;
            coerce_node_width(arena, count, Some(32), false).ok()?
        }
        SystemFunction::Clog2 => {
            // ceil(log2(x)): the bit length of x - 1, and 0 for x <= 1
            // (IEEE 1800-2023 20.8.1).
            let operand_width = celox_slt::get_width(known, arena);
            let constant = |arena: &mut SLTNodeArena<A>, value: usize, width: usize| {
                arena
                    .alloc(SLTNode::Constant(
                        BigUint::from(value),
                        BigUint::default(),
                        width,
                        false,
                    ))
                    .ok()
            };
            let one = constant(arena, 1, operand_width)?;
            let decremented = arena
                .alloc(SLTNode::Binary(known, BinaryOp::Sub, one))
                .ok()?;
            let zeros = arena
                .alloc(SLTNode::Unary(UnaryOp::CountLeadingZeros, decremented))
                .ok()?;
            let zeros = coerce_node_width(arena, zeros, Some(32), false).ok()?;
            let total = constant(arena, operand_width, 32)?;
            let bits = arena
                .alloc(SLTNode::Binary(total, BinaryOp::Sub, zeros))
                .ok()?;
            let small = arena
                .alloc(SLTNode::Binary(known, BinaryOp::LeU, one))
                .ok()?;
            let zero = constant(arena, 0, 32)?;
            arena
                .alloc(SLTNode::Mux {
                    cond: small,
                    then_expr: zero,
                    else_expr: bits,
                })
                .ok()?
        }
        SystemFunction::Isunknown => {
            // Case inequality detects either X or Z, including unknown bits whose
            // value plane is zero and would disappear during two-state conversion.
            arena
                .alloc(SLTNode::Binary(inner, BinaryOp::NeCase, known))
                .ok()?
        }
        SystemFunction::Countones | SystemFunction::Onehot | SystemFunction::Onehot0 => {
            let count = arena.alloc(SLTNode::Unary(UnaryOp::PopCount, known)).ok()?;
            // PopCount has a minimal unsigned width; $countones returns signed int.
            let count = coerce_node_width(arena, count, Some(32), false).ok()?;
            if function == SystemFunction::Countones {
                count
            } else {
                let one = arena
                    .alloc(SLTNode::Constant(
                        BigUint::from(1u8),
                        BigUint::default(),
                        32,
                        false,
                    ))
                    .ok()?;
                let op = if function == SystemFunction::Onehot {
                    BinaryOp::Eq
                } else {
                    BinaryOp::LeU
                };
                arena.alloc(SLTNode::Binary(count, op, one)).ok()?
            }
        }
        // The random number and time functions need process state, and the
        // analyzer folds the other functions to constants.
        SystemFunction::Ln
        | SystemFunction::Log10
        | SystemFunction::Exp
        | SystemFunction::Sqrt
        | SystemFunction::Floor
        | SystemFunction::Ceil
        | SystemFunction::Sin
        | SystemFunction::Cos
        | SystemFunction::Tan
        | SystemFunction::Asin
        | SystemFunction::Acos
        | SystemFunction::Atan
        | SystemFunction::Sinh
        | SystemFunction::Cosh
        | SystemFunction::Tanh
        | SystemFunction::Asinh
        | SystemFunction::Acosh
        | SystemFunction::Atanh
        | SystemFunction::Pow
        | SystemFunction::Atan2
        | SystemFunction::Hypot
        | SystemFunction::Rtoi
        | SystemFunction::Itor
        | SystemFunction::Realtobits
        | SystemFunction::Bitstoreal
        | SystemFunction::Shortrealtobits
        | SystemFunction::Bitstoshortreal
        | SystemFunction::Time
        | SystemFunction::Stime
        | SystemFunction::Realtime
        | SystemFunction::Random
        | SystemFunction::DistUniform
        | SystemFunction::DistNormal
        | SystemFunction::DistExponential
        | SystemFunction::DistPoisson
        | SystemFunction::DistChiSquare
        | SystemFunction::DistT
        | SystemFunction::DistErlang
        | SystemFunction::TestPlusargs
        | SystemFunction::QFull
        | SystemFunction::ValuePlusargs
        | SystemFunction::Urandom
        | SystemFunction::UrandomRange
        | SystemFunction::System
        | SystemFunction::Fopen
        | SystemFunction::ScopeRandomize
        | SystemFunction::ScopeRandomizeEnum
        | SystemFunction::Fread
        | SystemFunction::Fgets
        | SystemFunction::Ferror
        | SystemFunction::Ftell
        | SystemFunction::Fseek
        | SystemFunction::Rewind
        | SystemFunction::Fgetc
        | SystemFunction::Ungetc
        | SystemFunction::Feof
        | SystemFunction::Sscanf
        | SystemFunction::Fscanf
        | SystemFunction::ScopedScan { .. }
        | SystemFunction::DelayTicks { .. }
        | SystemFunction::Timeunit
        | SystemFunction::Timeprecision
        | SystemFunction::GetInitialRandomSeed
        | SystemFunction::Isunbounded
        | SystemFunction::Signed
        | SystemFunction::Unsigned
        | SystemFunction::Sampled
        | SystemFunction::Past
        | SystemFunction::Rose
        | SystemFunction::Fell
        | SystemFunction::Stable
        | SystemFunction::Changed
        | SystemFunction::Typename
        | SystemFunction::Bits
        | SystemFunction::Size
        | SystemFunction::Dimensions
        | SystemFunction::UnpackedDimensions
        | SystemFunction::ArrayQuery(_) => return None,
    };
    coerce_node_width(
        arena,
        result,
        Some(context_width.unwrap_or(width)),
        context_signed.unwrap_or(signed),
    )
    .ok()
}

pub(super) fn unary_op_from_sv(op: sv::ir::UnaryOp) -> Option<UnaryOp> {
    match op {
        sv::ir::UnaryOp::Plus => Some(UnaryOp::Ident),
        sv::ir::UnaryOp::Minus => Some(UnaryOp::Minus),
        sv::ir::UnaryOp::BitNot => Some(UnaryOp::BitNot),
        sv::ir::UnaryOp::LogicNot => Some(UnaryOp::LogicNot),
        sv::ir::UnaryOp::ToTwoState => Some(UnaryOp::ToTwoState),
        sv::ir::UnaryOp::RedAnd => Some(UnaryOp::And),
        sv::ir::UnaryOp::RedOr => Some(UnaryOp::Or),
        sv::ir::UnaryOp::RedXor => Some(UnaryOp::Xor),
    }
}

pub(super) fn binary_op_from_sv(op: sv::ir::BinaryOp, operands_signed: bool) -> Option<BinaryOp> {
    Some(match op {
        // Exponentiation exists only in constant expressions; hardware for a
        // run-time exponent is not lowered.
        sv::ir::BinaryOp::Pow => return None,
        sv::ir::BinaryOp::Add => BinaryOp::Add,
        sv::ir::BinaryOp::Sub => BinaryOp::Sub,
        sv::ir::BinaryOp::Mul => BinaryOp::Mul,
        sv::ir::BinaryOp::Div if operands_signed => BinaryOp::DivS,
        sv::ir::BinaryOp::Div => BinaryOp::DivU,
        sv::ir::BinaryOp::Mod if operands_signed => BinaryOp::RemS,
        sv::ir::BinaryOp::Mod => BinaryOp::RemU,
        sv::ir::BinaryOp::Shl => BinaryOp::Shl,
        sv::ir::BinaryOp::Shr => BinaryOp::Shr,
        sv::ir::BinaryOp::Sar if operands_signed => BinaryOp::Sar,
        sv::ir::BinaryOp::Sar => BinaryOp::Shr,
        sv::ir::BinaryOp::BitAnd => BinaryOp::And,
        sv::ir::BinaryOp::BitOr => BinaryOp::Or,
        sv::ir::BinaryOp::BitXor => BinaryOp::Xor,
        sv::ir::BinaryOp::LogicAnd => BinaryOp::LogicAnd,
        sv::ir::BinaryOp::LogicOr => BinaryOp::LogicOr,
        sv::ir::BinaryOp::Eq => BinaryOp::Eq,
        sv::ir::BinaryOp::Ne => BinaryOp::Ne,
        sv::ir::BinaryOp::EqCase => BinaryOp::EqCase,
        sv::ir::BinaryOp::NeCase => BinaryOp::NeCase,
        sv::ir::BinaryOp::EqWildcard => BinaryOp::EqWildcard,
        sv::ir::BinaryOp::NeWildcard => BinaryOp::NeWildcard,
        sv::ir::BinaryOp::Lt if operands_signed => BinaryOp::LtS,
        sv::ir::BinaryOp::Lt => BinaryOp::LtU,
        sv::ir::BinaryOp::Le if operands_signed => BinaryOp::LeS,
        sv::ir::BinaryOp::Le => BinaryOp::LeU,
        sv::ir::BinaryOp::Gt if operands_signed => BinaryOp::GtS,
        sv::ir::BinaryOp::Gt => BinaryOp::GtU,
        sv::ir::BinaryOp::Ge if operands_signed => BinaryOp::GeS,
        sv::ir::BinaryOp::Ge => BinaryOp::GeU,
    })
}
