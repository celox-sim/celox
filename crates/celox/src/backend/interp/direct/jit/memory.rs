//! Checked accesses to the interpreter's packed and element-strided memory.
use super::*;
use celox_sir::SIROffset;

// Short subscripts often reach the direct backend as a guarded
// multiplication. An aligned write either fits completely or misses.
// A non-power-of-two stride needs a proof that the product cannot wrap.
fn scaled_elements(index: &Expr, width: usize, total: usize) -> bool {
    fn literal(e: &Expr) -> Option<u64> {
        let Op::Const(v, m) = &e.op else {
            return None;
        };
        (m.is_zero() && v.bits() <= e.width as u64)
            .then(|| v.to_u64())
            .flatten()
    }
    fn maximum(e: &Expr) -> Option<u64> {
        let Op::Unary(UnaryOp::Ident, source) = &e.op else {
            return literal(e);
        };
        (!e.signed && (1..=e.width).contains(&source.width) && source.width <= 64)
            .then(|| u64::MAX >> (64 - source.width))
    }
    if width <= 1 || total == 0 || !total.is_multiple_of(width) || !(1..=64).contains(&index.width)
    {
        return false;
    }
    let limit = u64::MAX >> (64 - index.width);
    let max = limit >> u32::from(index.signed);
    let candidate = match &index.op {
        Op::Mux(_, hit, miss)
            if hit.width == index.width
                && miss.width == index.width
                && literal(miss).is_some_and(|n| n <= max && n.is_multiple_of(width as u64)) =>
        {
            hit.as_ref()
        }
        _ => index,
    };
    let Op::Binary(BinaryOp::Mul, value, stride) = &candidate.op else {
        return false;
    };
    if value.width != index.width
        || stride.width != index.width
        || literal(stride) != Some(width as u64)
    {
        return false;
    }
    if width.is_power_of_two() {
        return true;
    }
    // Positive products must fit the coordinate type. A negative
    // difference has magnitude at least one element after scaling.
    // In unsigned coordinates its wrapped value must miss the object.
    let stride = width as u64;
    let positive = |x: &Expr| maximum(x).is_some_and(|n| n <= max / stride);
    if let Op::Binary(BinaryOp::Sub, a, b) = &value.op {
        let negative = if index.signed {
            max
        } else {
            limit.saturating_sub(total as u64 - 1)
        };
        return a.width == index.width
            && b.width == index.width
            && positive(a)
            && maximum(b).is_some_and(|n| n <= negative / stride);
    }
    positive(value)
}

impl Compiler<'_> {
    fn imm64(&mut self, n: usize) -> RegisterId {
        let r = self.reg(64, false);
        self.b.emit(I::Imm(r, SIRValue::new(n as u64)));
        r
    }

    pub(super) fn extend_index(
        &mut self,
        index: &Expr,
        raw: RegisterId,
        bits: usize,
    ) -> RegisterId {
        if bits == index.width {
            raw
        } else {
            let ext = self.reg(bits, true);
            let high = if index.signed {
                let sign = self.reg(1, true);
                self.b.emit(I::Slice(sign, raw, index.width - 1, 1));
                vec![sign; bits - index.width]
            } else {
                let zero = self.reg(bits - index.width, false);
                self.b.emit(I::Imm(zero, SIRValue::new(0u8)));
                vec![zero]
            };
            self.b
                .emit(I::Concat(ext, high.into_iter().chain([raw]).collect()));
            ext
        }
    }

    /// Capture the same intersection as Eval::window at issue time.
    /// Test the original index width before narrowing to scheduler slots.
    pub(super) fn sample_nba_part(
        &mut self,
        pos: &Expr,
        total: usize,
        width: usize,
        rhs: &Expr,
        slots: celox_design::NbaPosition<AbsoluteAddr>,
        miss: celox_sir::BlockId,
    ) -> Option<RegisterId> {
        let raw = self.expr(pos)?;
        if let Some((at, _, _)) = self.guard_element(pos, raw, total, width, miss) {
            self.store(slots.offset, at)?;
            self.put(slots.width, width as u64)?;
            return self.value(rhs, self.flow.stream.is_some());
        }
        // Bias signed positions so the first bit that can overlap is
        // zero. Negative starts before that wrap past the unsigned limit.
        let pad = if pos.signed { width.checked_sub(1)? } else { 0 };
        let limit = total.checked_add(pad)?;
        let bits = pos.width.max(64);
        let mut start = self.extend_index(pos, raw, bits);
        if pad != 0 {
            let bias = self.reg(bits, false);
            self.b.emit(I::Imm(bias, SIRValue::new(pad as u64)));
            let shifted = self.reg(bits, true);
            self.b.emit(I::Binary(shifted, start, BinaryOp::Add, bias));
            start = shifted;
        }
        let bound = self.reg(bits, false);
        self.b.emit(I::Imm(bound, SIRValue::new(limit as u64)));
        let fits = self.reg(1, true);
        self.b.emit(I::Binary(fits, start, BinaryOp::LtU, bound));
        let cond = self.branch_bits(fits);
        let hit = self.b.new_block();
        self.b.seal_block(Term::Branch {
            cond,
            true_block: (hit, vec![]),
            false_block: (miss, vec![]),
        });
        self.b.switch_to_block(hit);
        let index = self.reg(64, false);
        self.b.emit(I::Slice(index, start, 0, 64));
        let mut count = self.imm64(width);
        let mut value = self.value(rhs, self.flow.stream.is_some())?;
        let at = if pad == 0 {
            index
        } else {
            // A start below zero drops low bits from both RHS planes.
            let zero = self.imm64(0);
            let bias = self.imm64(pad);
            let below = self.reg(1, false);
            let left = self.reg(64, false);
            let right = self.reg(64, false);
            let skip = self.reg(64, false);
            let at = self.reg(64, false);
            self.b.emit(I::Binary(below, index, BinaryOp::LtU, bias));
            self.b.emit(I::Binary(left, bias, BinaryOp::Sub, index));
            self.b.emit(I::Binary(right, index, BinaryOp::Sub, bias));
            self.b.emit(I::Mux(skip, below, left, zero));
            self.b.emit(I::Mux(at, below, zero, right));
            let remaining = self.reg(64, false);
            self.b
                .emit(I::Binary(remaining, count, BinaryOp::Sub, skip));
            count = remaining;
            let shifted = self.reg(rhs.width, true);
            self.b.emit(I::Binary(shifted, value, BinaryOp::Shr, skip));
            value = shifted;
            at
        };
        self.store(slots.offset, at)?;
        if width == 1 {
            self.put(slots.width, 1)?;
        } else {
            let size = self.imm64(total);
            let room = self.reg(64, false);
            let shorter = self.reg(1, false);
            let clipped = self.reg(64, false);
            self.b.emit(I::Binary(room, size, BinaryOp::Sub, at));
            self.b.emit(I::Binary(shorter, room, BinaryOp::LtU, count));
            self.b.emit(I::Mux(clipped, shorter, room, count));
            self.store(slots.width, clipped)?;
        }
        Some(value)
    }

    fn extend_offset(&mut self, raw: RegisterId, width: usize) -> Option<RegisterId> {
        if width == 64 {
            return Some(raw);
        }
        if width == 0 || width > 64 {
            return None;
        }
        let hi = self.reg(64 - width, false);
        self.b.emit(I::Imm(hi, SIRValue::new(0u8)));
        let r = self.reg(64, true);
        self.b.emit(I::Concat(r, vec![hi, raw]));
        Some(r)
    }

    // Prove that a selection either fits in full or misses. For signed,
    // guarded addresses the frontend may leave the arithmetic explicit.
    // Keep the test *before* any NBA issue or native memory access.
    pub(super) fn guard_element(
        &mut self,
        pos: &Expr,
        raw: RegisterId,
        total: usize,
        width: usize,
        miss: celox_sir::BlockId,
    ) -> Option<(RegisterId, usize, usize)> {
        let (stride, lane) = match pos.op {
            Op::ElementOffset(_, stride, lane) => (stride, lane),
            _ if self.whole_elements(pos, width, total) => (width, 0),
            _ => return None,
        };
        let hi = total.checked_sub(width)?;
        if stride == 0 || lane.checked_add(width)? > stride || !total.is_multiple_of(stride) {
            return None;
        }
        Some((self.guard_offset(pos, raw, hi, miss)?, stride, lane))
    }

    pub(super) fn guard_offset(
        &mut self,
        pos: &Expr,
        raw: RegisterId,
        hi: usize,
        miss: celox_sir::BlockId,
    ) -> Option<RegisterId> {
        if pos.signed && hi >= 1usize.checked_shl(pos.width.checked_sub(1)? as u32)? {
            return None;
        }
        let offset = self.extend_offset(raw, pos.width)?;
        let fits = self.reg(1, true);
        let limit = self.imm64(hi);
        self.b.emit(I::Binary(fits, offset, BinaryOp::LeU, limit));
        let cond = self.branch_bits(fits);
        let store = self.b.new_block();
        self.b.seal_block(Term::Branch {
            cond,
            true_block: (store, vec![]),
            false_block: (miss, vec![]),
        });
        self.b.switch_to_block(store);
        Some(offset)
    }

    // The address guard has already ruled out unknown or invalid
    // logical offsets. Split the index before accounting for padding.
    // A bit write never straddles two elements.
    pub(super) fn bit_offset(
        &mut self,
        dst: AbsoluteAddr,
        offset: RegisterId,
    ) -> Option<SIROffset> {
        let Some(array) = self.layout.unpacked_arrays.get(&dst) else {
            return Some(SIROffset::Dynamic(offset));
        };
        let width = array.element_width;
        if width == 0 {
            return None;
        }
        if width == 1 {
            return Some(self.element_offset(offset, 1, 0));
        }
        let offset = self.branch_bits(offset);
        let divisor = self.imm64(width);
        let index = self.reg(64, false);
        let bit = self.reg(64, false);
        self.b
            .emit(I::Binary(index, offset, BinaryOp::DivU, divisor));
        self.b.emit(I::Binary(bit, offset, BinaryOp::RemU, divisor));
        Some(SIROffset::Element {
            index,
            element_width: width,
            bit_offset: 0,
            dynamic_bit_offset: Some(bit),
        })
    }

    pub(super) fn element_offset(
        &mut self,
        offset: RegisterId,
        stride: usize,
        lane: usize,
    ) -> SIROffset {
        let index = self.reg(64, false);
        if stride == 1 {
            self.b.emit(I::Unary(index, UnaryOp::ToTwoState, offset));
        } else {
            let divisor = self.imm64(stride);
            self.b
                .emit(I::Binary(index, offset, BinaryOp::DivU, divisor));
        }
        SIROffset::Element {
            index,
            element_width: stride,
            bit_offset: lane,
            dynamic_bit_offset: None,
        }
    }

    // Clamp *before* loading, including when this expression occurs inside
    // an unselected mux arm. Never read padding as part of the next word.
    fn memory_word(
        &mut self,
        src: AbsoluteAddr,
        offset: RegisterId,
        total: usize,
        stride: usize,
    ) -> RegisterId {
        let limit = self.imm64(total);
        let fits = self.reg(1, true);
        let valid = self.reg(1, false);
        self.b.emit(I::Binary(fits, offset, BinaryOp::LtU, limit));
        self.b.emit(I::Unary(valid, UnaryOp::ToTwoState, fits));
        let zero = self.imm64(0);
        let safe = self.reg(64, false);
        self.b.emit(I::Mux(safe, valid, offset, zero));
        let at = if self.layout.unpacked_arrays.contains_key(&src) {
            self.element_offset(safe, stride, 0)
        } else {
            // Packed storage has no element padding. Read only the aligned
            // word containing the checked bit, even in an untaken mux arm.
            let mask = self.imm64(!63usize);
            let aligned = self.reg(64, false);
            self.b.emit(I::Binary(aligned, safe, BinaryOp::And, mask));
            SIROffset::Dynamic(aligned)
        };
        let word = self.reg(stride, self.layout.is_4states[&src]);
        self.b.emit(I::Load(word, stable(src), at, stride));
        let pad = self.reg(stride, true);
        let mask = if self.layout.four_state {
            low_mask(stride)
        } else {
            BigUint::zero()
        };
        self.b
            .emit(I::Imm(pad, SIRValue::new_four_state(mask.clone(), mask)));
        let r = self.reg(stride, true);
        self.b.emit(I::Mux(r, valid, word, pad));
        r
    }

    pub(super) fn whole_elements(&self, index: &Expr, width: usize, total: usize) -> bool {
        scaled_elements(index, width, total)
            || super::super::position::whole_elements(index, width, total, |i| {
                self.layout.widths[&self.source.addresses[i]] == 32
            })
    }

    // A small window on a wide packed vector needs at most two adjacent
    // words. Both loads must fit the allocation. Leaving a high index bit
    // clear prevents the second word from wrapping back to the first.
    pub(super) fn packed_window(&self, i: usize, total: usize, index: &Expr, width: usize) -> bool {
        width <= 64
            && total >= 256
            && total.is_multiple_of(64)
            && self.layout.widths[&self.source.addresses[i]] == total
            && !index.signed
            && (1..=63).contains(&index.width)
    }

    // Only two adjacent words can reach the result of a truncated
    // right shift. Materialize the final partial word separately so that
    // a checked load can never run into padding or an adjacent signal.
    pub(super) fn narrow_shift(&mut self, e: &Expr, width: usize) -> Option<RegisterId> {
        // A fixed slice can arrive as a second shift whose constant
        // position still contains width-limited coordinate arithmetic.
        // Evaluate only pure, equally sized terms with known bits.
        fn position(e: &Expr) -> Option<u64> {
            if !(1..=64).contains(&e.width) {
                return None;
            }
            let n = match &e.op {
                Op::Const(n, m) if m.is_zero() => n.to_u64()?,
                Op::Binary(op @ (BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul), l, r)
                    if l.width == e.width && r.width == e.width =>
                {
                    let (a, b) = (position(l)?, position(r)?);
                    match op {
                        BinaryOp::Add => a.wrapping_add(b),
                        BinaryOp::Sub => a.wrapping_sub(b),
                        BinaryOp::Mul => a.wrapping_mul(b),
                        _ => unreachable!(),
                    }
                }
                _ => return None,
            };
            Some(n & narrow_mask(e.width))
        }
        let total = e.width;
        let (input, bias) = match &e.op {
            Op::Binary(BinaryOp::Shr, left, right)
                if left.width == total
                    && matches!(left.op, Op::Binary(BinaryOp::Sar | BinaryOp::Shr, ..)) =>
            {
                (left.as_ref(), usize::try_from(position(right)?).ok()?)
            }
            _ => (e, 0),
        };
        let Op::Binary(op @ (BinaryOp::Shr | BinaryOp::Sar), value, amount) = &input.op else {
            return None;
        };
        let Op::Read(i) = value.op else {
            return None;
        };
        let src = self.source.addresses[i];
        if total != value.width
            || total != self.layout.widths[&src]
            || self.layout.unpacked_arrays.contains_key(&src)
            || total > u32::MAX as usize
            || bias.checked_add(width)? > total
            || !(1..=63).contains(&amount.width)
            || !(1..=64).contains(&width)
            || total < 64
        {
            return None;
        }
        // Leave a high bit clear for the bias and the second address.
        // Shift distances are unsigned, regardless of their declared type.
        let raw = self.expr(amount)?;
        let raw = self.extend_offset(raw, amount.width)?;
        let offset = self.reg(64, true);
        let extra = self.imm64(bias);
        self.b.emit(I::Binary(offset, raw, BinaryOp::Add, extra));
        let aligned = self.reg(64, true);
        let mask = self.imm64(!63usize);
        self.b.emit(I::Binary(aligned, offset, BinaryOp::And, mask));
        let zero = self.imm64(0);
        let logic = self.layout.is_4states[&src];
        let fill = if *op == BinaryOp::Sar {
            let sign = self.reg(1, logic);
            self.b
                .emit(I::Load(sign, stable(src), Static(total - 1), 1));
            let fill = self.reg(64, logic);
            self.b.emit(I::Concat(fill, vec![sign; 64]));
            fill
        } else {
            zero
        };
        let last = total % 64;
        let limit = self.imm64(total - last);
        let tail = if last == 0 {
            None
        } else {
            let low = self.reg(last, logic);
            let high = self.reg(64 - last, true);
            self.b
                .emit(I::Load(low, stable(src), Static(total - last), last));
            self.b.emit(I::Slice(high, fill, 0, 64 - last));
            let mixed = self.reg(64, true);
            self.b.emit(I::Concat(mixed, vec![high, low]));
            Some(mixed)
        };
        let step = self.imm64(64);
        let second = self.reg(64, true);
        self.b.emit(I::Binary(second, aligned, BinaryOp::Add, step));
        let words = [second, aligned].map(|at| {
            let full = self.reg(1, true);
            self.b.emit(I::Binary(full, at, BinaryOp::LtU, limit));
            let valid = self.branch_bits(full);
            let safe = self.reg(64, false);
            self.b.emit(I::Mux(safe, valid, at, zero));
            let word = self.reg(64, logic);
            self.b
                .emit(I::Load(word, stable(src), SIROffset::Dynamic(safe), 64));
            let rest = if let Some(tail) = tail {
                let equal = self.reg(1, false);
                self.b.emit(I::Binary(equal, at, BinaryOp::EqCase, limit));
                let rest = self.reg(64, true);
                self.b.emit(I::Mux(rest, equal, tail, fill));
                rest
            } else {
                fill
            };
            let result = self.reg(64, true);
            self.b.emit(I::Mux(result, valid, word, rest));
            result
        });
        let pair = self.reg(128, true);
        self.b.emit(I::Concat(pair, words.to_vec()));
        // Use the remainder, not a slice: a masked high distance bit
        // must make the entire shift unknown.
        let shift = self.reg(64, true);
        self.b.emit(I::Binary(shift, offset, BinaryOp::RemU, step));
        let moved = self.reg(128, true);
        self.b.emit(I::Binary(moved, pair, BinaryOp::Shr, shift));
        let result = self.reg(width, true);
        self.b.emit(I::Slice(result, moved, 0, width));
        Some(result)
    }

    pub(super) fn memory_slice(
        &mut self,
        i: usize,
        index: &Expr,
        width: usize,
    ) -> Option<RegisterId> {
        let src = self.source.addresses[i];
        let stride = self
            .layout
            .unpacked_arrays
            .get(&src)
            .map_or(64, |array| array.element_width);
        let total = self.layout.widths[&src];
        if !(1..=63).contains(&index.width) || width > stride || stride > 2048 {
            return None;
        }
        let aligned = width == stride && self.whole_elements(index, width, total);
        // For a signed position, zero extension of a negative bit pattern
        // must lead to a miss. A partial selection may still overlap bit 0.
        if index.signed && (!aligned || total > 1usize.checked_shl((index.width - 1) as u32)?) {
            return None;
        }
        let raw = self.expr(index)?;
        let offset = self.extend_offset(raw, index.width)?;
        let lo = self.memory_word(src, offset, total, stride);
        if aligned {
            return Some(lo);
        }
        let step = self.imm64(stride);
        let next = self.reg(64, true);
        self.b.emit(I::Binary(next, offset, BinaryOp::Add, step));
        let hi = self.memory_word(src, next, total, stride);
        let pair = self.reg(2 * stride, true);
        self.b.emit(I::Concat(pair, vec![hi, lo]));
        let shift = self.reg(64, true);
        self.b.emit(I::Binary(shift, offset, BinaryOp::RemU, step));
        let moved = self.reg(2 * stride, true);
        self.b.emit(I::Binary(moved, pair, BinaryOp::Shr, shift));
        let r = self.reg(width, true);
        self.b.emit(I::Slice(r, moved, 0, width));
        Some(r)
    }
}

#[cfg(test)]
#[test]
fn scaled_offsets_cannot_wrap_into_partial_elements() {
    let expr = |op| Expr {
        width: 8,
        signed: false,
        op,
    };
    let literal = |n: u8| Box::new(expr(Op::Const(n.into(), BigUint::default())));
    let product = |n| expr(Op::Binary(BinaryOp::Mul, Box::new(expr(n)), literal(3)));
    let delta = |a, b| product(Op::Binary(BinaryOp::Sub, literal(a), literal(b)));
    // At 86, multiplication by 3 wraps the eight-bit offset to 2.
    assert!(scaled_elements(&delta(85, 0), 3, 18));
    assert!(!scaled_elements(&delta(86, 0), 3, 18));
    assert!(!scaled_elements(&delta(0, 80), 3, 18));
    assert!(scaled_elements(&delta(0, 79), 3, 18));
    assert!(!scaled_elements(&delta(42, 0), 3, 17));
    let mut signed = delta(85, 0);
    signed.signed = true;
    assert!(!scaled_elements(&signed, 3, 18));
}
