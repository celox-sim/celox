//! Checked accesses to the interpreter's packed and element-strided memory.
use super::*;
use celox_sir::SIROffset;

impl Compiler<'_> {
    fn imm64(&mut self, n: usize) -> RegisterId {
        let r = self.reg(64, false);
        self.b.emit(I::Imm(r, SIRValue::new(n as u64)));
        r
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
    fn array_word(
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
        let at = self.element_offset(safe, stride, 0);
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
        super::super::position::whole_elements(index, width, total, |i| {
            self.layout.widths[&self.source.addresses[i]] == 32
        })
    }

    pub(super) fn array_slice(
        &mut self,
        i: usize,
        index: &Expr,
        width: usize,
    ) -> Option<RegisterId> {
        let src = self.source.addresses[i];
        let stride = self.layout.unpacked_arrays[&src].element_width;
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
        let lo = self.array_word(src, offset, total, stride);
        if aligned {
            return Some(lo);
        }
        let step = self.imm64(stride);
        let next = self.reg(64, true);
        self.b.emit(I::Binary(next, offset, BinaryOp::Add, step));
        let hi = self.array_word(src, next, total, stride);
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
