//! Transfer a complete memory element, preserving the packed offset at
//! the sampling boundary even if the port address subsequently changes.
use super::*;
use crate::backend::native::scalar_driver::block::{Direction, Transfer};

// Bound a zero-extended index, including a subtraction for
// an unpacked dimension in either direction. An unknown operand makes the product
// unknown. For a known index neither subtraction nor scaling may wrap.
fn scaled_fits(index: &Expr, stride: usize) -> bool {
    fn maximum(index: &Expr) -> Option<u64> {
        let Op::Unary(UnaryOp::Ident, child) = &index.op else {
            return None;
        };
        if index.signed || child.width == 0 || child.width > index.width {
            return None;
        }
        Some(u64::MAX >> (64 - child.width))
    }
    let limit = (u64::MAX >> (64 - index.width)) / stride as u64;
    match &index.op {
        Op::Binary(BinaryOp::Sub, a, b) if a.width == index.width && b.width == index.width => {
            // Both i - 0 and last - i are common after flattening.
            match (&a.op, &b.op) {
                (_, Op::Const(v, m)) if v.is_zero() && m.is_zero() => {
                    maximum(a).is_some_and(|n| n <= limit)
                }
                (Op::Const(v, m), _) if m.is_zero() => v
                    .to_u64()
                    .is_some_and(|last| last <= limit && maximum(b).is_some_and(|n| n <= last)),
                _ => false,
            }
        }
        _ => maximum(index).is_some_and(|n| n <= limit),
    }
}

// A whole-row transfer is legal only if every possible known offset is
// aligned. In particular a partial selection near the end of a memory
// can have some in-range bits and cannot be treated as a complete miss.
fn aligned(e: &Expr, width: usize, depth: usize) -> bool {
    if depth > 16 || e.signed || !(1..=64).contains(&e.width) {
        return false;
    }
    if width == 1 {
        return true;
    }
    match &e.op {
        Op::ElementOffset(inner, stride, 0) if *stride == width && inner.width == e.width => true,
        Op::Const(v, m) => !m.is_zero() || v.to_usize().is_some_and(|n| n.is_multiple_of(width)),
        Op::Mux(_, a, b) if e.width == a.width && e.width == b.width => {
            aligned(a, width, depth + 1) && aligned(b, width, depth + 1)
        }
        // A power-of-two stride preserves alignment even after wrap.
        Op::Binary(BinaryOp::Mul, a, b) if e.width == a.width && a.width == b.width => {
            matches!(&b.op, Op::Const(v, m) if m.is_zero() && v.to_usize() == Some(width))
                && (width.is_power_of_two() || scaled_fits(a, width))
        }
        _ => false,
    }
}

impl Pair<'_> {
    fn indexed(
        &self,
        i: usize,
        pos: &Expr,
        width: usize,
        slot: usize,
        direction: Direction,
    ) -> Option<Transfer> {
        let memory = self.p.signals[i];
        if !memory.is_4state
            || pos.signed
            || width == 0
            || !aligned(pos, width, 0)
                && !position::whole_elements(pos, width, memory.width, |j| {
                    self.p.signals[j].width == 32
                })
        {
            return None;
        }
        let (count, stride, plane) = match memory.array_layout {
            Some(layout)
                if layout.element_width == width
                    && layout.element_count.checked_mul(width)? == memory.width =>
            {
                (
                    layout.element_count,
                    layout.element_stride,
                    layout.plane_size,
                )
            }
            // A flat packed vector has the same layout only for complete
            // byte-aligned elements. There is no padding between them.
            None if width.is_multiple_of(8) && memory.width.is_multiple_of(width) => {
                (memory.width / width, width / 8, memory.width / 8)
            }
            _ => return None,
        };
        Some(Transfer {
            direction,
            data: memory.offset,
            mask: memory.offset.checked_add(plane)?,
            count,
            stride,
            width,
            slot,
        })
    }

    pub(super) fn read_element(&self, e: &Expr, slot: usize) -> Option<Step> {
        let Op::Slice(base, pos) = &e.op else {
            return None;
        };
        let Op::Read(i) = base.op else {
            return None;
        };
        if self.p.signals[i].width != base.width {
            return None;
        }
        let load = self.indexed(i, pos, e.width, slot, Direction::Load)?;
        Some(Step::Indexed(self.expression(pos)?, load))
    }

    pub(super) fn store_element(&mut self, i: usize, pos: &Expr, e: &Expr) -> Option<()> {
        let signal = self.p.signals[i];
        if e.width == 1 && !pos.signed && signal.array_layout.is_none() && signal.width <= 64 {
            // The index and value are sampled at the edge. Read the other
            // bits at publication to retain intervening and earlier writes.
            let mut word = Expression {
                signals: &self.p.signals,
                ops: Vec::new(),
            };
            word.read(i, signal.width, 0)?;
            let mut ops = word.ops;
            ops.push(Emit::Save);
            ops.extend(self.sample(pos)?);
            ops.push(Emit::Save);
            ops.extend(self.sample(e)?);
            ops.push(Emit::InsertBit(signal.width as u8));
            self.steps[1].push(Step::Write(
                ops,
                destination(&self.p.signals, i, &self.p.observer)?,
            ));
            return Some(());
        }
        if self.p.observer.observed(i) || self.p.observer.needs_service(i) {
            return None;
        }
        let offset = self.sample(pos)?;
        let slot = if e.width > 64 {
            let slot = self.slot(e)?;
            self.capture_wide(e, slot)?;
            slot
        } else {
            self.sample_to(e)?
        };
        let store = self.indexed(i, pos, e.width, slot, Direction::Store)?;
        self.steps[1].push(Step::Indexed(offset, store));
        Some(())
    }
}
