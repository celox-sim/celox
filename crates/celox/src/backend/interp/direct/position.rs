//! Word-sized dynamic array positions in the direct interpreter.
use super::*;

impl Eval<'_> {
    pub(super) fn position_word(&self, position: &Expr) -> Option<u64> {
        // Constant, irregular and wide positions use the ordinary expression
        // evaluator. Only try to combine reads in the sized array arithmetic.
        if position.width == 32
            && let Some(value) = self.guarded_offset(position)
        {
            return Some(value.into());
        }
        self.word(position)
    }

    /// The frontend guards an element offset with signed lower and upper
    /// bounds, then adds the lane within that element. A single pure read
    /// supplies the comparisons and subtraction. Preserve the actual out-of-
    /// range value and wrap at the expression width, including the final add.
    fn guarded_offset(&self, position: &Expr) -> Option<u32> {
        let position = match &position.op {
            Op::ElementOffset(inner, ..) if inner.width == 32 => inner.as_ref(),
            _ => position,
        };
        let (base, lane) = match &position.op {
            Op::Binary(BinaryOp::Add, base, lane) if base.width == 32 => {
                (base.as_ref(), literal(lane)?)
            }
            _ => (position, 0),
        };
        let Op::Mux(test, element, invalid) = &base.op else {
            return None;
        };
        let Op::Binary(BinaryOp::LogicAnd, low, high) = &test.op else {
            return None;
        };
        let Op::Binary(BinaryOp::GeS, first, lower) = &low.op else {
            return None;
        };
        let Op::Binary(BinaryOp::LeS, second, upper) = &high.op else {
            return None;
        };
        let Op::Read(slot) = first.op else {
            return None;
        };
        let same_read = |e: &Expr| e.width == 32 && matches!(e.op, Op::Read(i) if i == slot);
        if !same_read(first)
            || !same_read(second)
            || self.signals[slot].width != 32
            || test.width != 1
            || low.width != 1
            || high.width != 1
            || element.width != 32
            || invalid.width != 32
        {
            return None;
        }
        let (value, mask) = self.lane_bits(slot, 0, 32)?;
        if mask != 0 {
            return None;
        }
        let index = value as u32;
        let offset =
            if (index as i32) < literal(lower)? as i32 || (index as i32) > literal(upper)? as i32 {
                literal(invalid)?
            } else {
                let Op::Binary(BinaryOp::Mul, distance, stride) = &element.op else {
                    return None;
                };
                if distance.width != 32 {
                    return None;
                }
                let Op::Binary(BinaryOp::Sub, a, b) = &distance.op else {
                    return None;
                };
                let delta = if same_read(a) {
                    index.wrapping_sub(literal(b)?)
                } else if same_read(b) {
                    literal(a)?.wrapping_sub(index)
                } else {
                    return None;
                };
                delta.wrapping_mul(literal(stride)?)
            };
        Some(offset.wrapping_add(lane))
    }
}

fn literal(e: &Expr) -> Option<u32> {
    if let Op::Const(value, mask) = &e.op
        && e.width == 32
        && mask.is_zero()
    {
        value.to_u32()
    } else {
        None
    }
}

impl Eval<'_> {
    /// A reduction XOR produces X if any input bit is X or Z. For a
    /// case comparison to X, only the slice's mask is needed.
    pub(super) fn parity_unknown(&self, parity: &Expr, constant: &Expr) -> Option<bool> {
        let Op::Const(bits, mask) = &constant.op else {
            return None;
        };
        if constant.width != 1
            || parity.width != 1
            || bits.to_u64() != Some(1)
            || mask.to_u64() != Some(1)
        {
            return None;
        }
        let Op::Unary(UnaryOp::Xor, input) = &parity.op else {
            return None;
        };
        let (base, start) = match &input.op {
            Op::Slice(base, pos) => {
                let start = self.position_word(pos)?;
                if pos.signed && start >> (pos.width - 1) != 0 {
                    return None;
                }
                (base.as_ref(), usize::try_from(start).ok()?)
            }
            Op::Select(base, start) => (base.as_ref(), *start),
            _ => (input.as_ref(), 0),
        };
        let Op::Read(slot) = base.op else { return None };
        if base.width != self.signals[slot].width || start.checked_add(input.width)? > base.width {
            return None;
        }
        let (_, mask) = self.lane_bits(slot, start, input.width)?;
        Some(mask != 0)
    }
}
