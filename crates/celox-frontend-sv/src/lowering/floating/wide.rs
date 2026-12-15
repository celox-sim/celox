use super::*;

/// Convert a wide integer after the X/Z bits have been cleared (IEEE
/// 1800-2023 6.12.1). Only the final conversion of the significand rounds.
pub(super) fn from_integer<A: std::hash::Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    node: NodeId,
    width: usize,
    signed: bool,
    precision: FP,
) -> Option<NodeId> {
    debug_assert!(width > 64);
    let constant = |value: usize, bits| {
        SLTNode::Constant(BigUint::from(value), BigUint::default(), bits, false)
    };
    let mut alloc = |n| arena.alloc(n).ok();
    let (sign, magnitude) = if signed {
        let sign = alloc(SLTNode::Slice {
            expr: node,
            access: BitAccess::new(width - 1, width - 1),
        })?;
        let negated = alloc(SLTNode::Unary(UnaryOp::Minus, node))?;
        let magnitude = alloc(SLTNode::Mux {
            cond: sign,
            then_expr: negated,
            else_expr: node,
        })?;
        (sign, magnitude)
    } else {
        (alloc(constant(0, 1))?, node)
    };

    // Keep the leading 64 significant bits, or the entire value if it fits.
    let count_width = UnaryOp::CountLeadingZeros.result_width(width);
    let excess = alloc(constant(width - 64, count_width))?;
    let leading = alloc(SLTNode::Unary(UnaryOp::CountLeadingZeros, magnitude))?;
    let needs_shift = alloc(SLTNode::Binary(leading, BinaryOp::LtU, excess))?;
    let difference = alloc(SLTNode::Binary(excess, BinaryOp::Sub, leading))?;
    let zero = alloc(constant(0, count_width))?;
    let shift = alloc(SLTNode::Mux {
        cond: needs_shift,
        then_expr: difference,
        else_expr: zero,
    })?;
    let shifted = alloc(SLTNode::Binary(magnitude, BinaryOp::Shr, shift))?;
    let head = alloc(SLTNode::Slice {
        expr: shifted,
        access: BitAccess::new(0, 63),
    })?;

    // A discarded one breaks a midpoint tie. Bit 0 is below the rounding
    // bit for both precisions whenever any bits have been discarded.
    let trailing = alloc(SLTNode::Unary(UnaryOp::CountTrailingZeros, magnitude))?;
    let sticky = alloc(SLTNode::Binary(trailing, BinaryOp::LtU, shift))?;
    let significand = alloc(SLTNode::Binary(head, BinaryOp::Or, sticky))?;
    let rounded = alloc(SLTNode::Unary(
        UnaryOp::Float {
            op: FU::FromUnsigned { width: 64 },
            precision,
        },
        significand,
    ))?;

    // Restore the scale by adding the shift to the IEEE exponent. For
    // shift > 0 the leading bit of the significand is at position 63.
    // A carry from rounding at the largest exponent gives infinity.
    let (fraction, max_exponent) = match precision {
        FP::F32 => (23, 127),
        FP::F64 => (52, 1023),
    };
    let exponent_bits = precision.width() - fraction - 1;
    let exponent = coerce_node_width(arena, shift, Some(exponent_bits), false).ok()?;
    let mut alloc = |n| arena.alloc(n).ok();
    let padding = alloc(constant(0, fraction))?;
    let payload = |e| SLTNode::Concat(vec![(sign, 1), (e, exponent_bits), (padding, fraction)]);
    let offset = alloc(payload(exponent))?;
    let result = alloc(SLTNode::Binary(rounded, BinaryOp::Add, offset))?;
    if width <= max_exponent + 1 {
        return Some(result);
    }

    // Test the original count before narrowing it to the exponent field.
    let limit = alloc(constant(max_exponent - 63, count_width))?;
    let overflow = alloc(SLTNode::Binary(shift, BinaryOp::GtU, limit))?;
    let ones = alloc(constant(2 * max_exponent + 1, exponent_bits))?;
    let infinity = alloc(payload(ones))?;
    alloc(SLTNode::Mux {
        cond: overflow,
        then_expr: infinity,
        else_expr: result,
    })
}
/// A finite value whose exponent reaches the fraction width is already
/// integral. Place its significand at the indicated bit position. Smaller
/// values fit in a machine word, where the ordinary conversion
/// handles rounding (6.12.1), subnormals and the non-finite fallback.
pub(super) fn to_integer<A: std::hash::Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    node: NodeId,
    precision: FP,
    width: usize,
    round: bool,
) -> Option<NodeId> {
    let (fraction_bits, bias) = match precision {
        FP::F32 => (23, 127),
        FP::F64 => (52, 1023),
    };
    let sign = precision.width() - 1;
    let exponent_bits = sign - fraction_bits;
    let mut slice = |lsb, msb| {
        arena
            .alloc(SLTNode::Slice {
                expr: node,
                access: BitAccess::new(lsb, msb),
            })
            .ok()
    };
    let negative = slice(sign, sign)?;
    let absolute_bits = slice(0, sign - 1)?;
    let exponent = slice(fraction_bits, sign - 1)?;
    let fraction = slice(0, fraction_bits - 1)?;
    let mut constant = |n: usize, bits| {
        arena
            .alloc(SLTNode::Constant(n.into(), BigUint::default(), bits, false))
            .ok()
    };
    let zero = constant(0, 1)?;
    let one = constant(1, 1)?;
    let threshold = constant(bias + fraction_bits, exponent_bits)?;
    let infinity = constant(2 * bias + 1, exponent_bits)?;
    let finite = arena
        .alloc(SLTNode::Binary(exponent, BinaryOp::Ne, infinity))
        .ok()?;
    let integral = arena
        .alloc(SLTNode::Binary(exponent, BinaryOp::GeU, threshold))
        .ok()?;
    let large = arena
        .alloc(SLTNode::Binary(finite, BinaryOp::And, integral))
        .ok()?;
    let offset = arena
        .alloc(SLTNode::Binary(exponent, BinaryOp::Sub, threshold))
        .ok()?;
    let mantissa = arena
        .alloc(SLTNode::Concat(vec![(one, 1), (fraction, fraction_bits)]))
        .ok()?;
    let magnitude = coerce_node_width(arena, mantissa, Some(width), false).ok()?;
    let shifted = arena
        .alloc(SLTNode::Binary(magnitude, BinaryOp::Shl, offset))
        .ok()?;
    let absolute = arena
        .alloc(SLTNode::Concat(vec![(zero, 1), (absolute_bits, sign)]))
        .ok()?;
    let small = convert(arena, absolute, Some(precision), None, 64, false, round)?;
    let extended = coerce_node_width(arena, small, Some(width), false).ok()?;
    let integer = arena
        .alloc(SLTNode::Mux {
            cond: large,
            then_expr: shifted,
            else_expr: extended,
        })
        .ok()?;
    let negated = arena.alloc(SLTNode::Unary(UnaryOp::Minus, integer)).ok()?;
    arena
        .alloc(SLTNode::Mux {
            cond: negative,
            then_expr: negated,
            else_expr: integer,
        })
        .ok()
}
