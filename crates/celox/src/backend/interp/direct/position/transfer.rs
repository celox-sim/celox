//! Resolve the addresses of a strided byte transfer once for a run of
//! blocking assignments. The process still takes its normal yield backedge.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stream {
    first: usize,
    step: isize,
    mask: Option<usize>,
}

impl Stream {
    fn at(self, i: usize) -> usize {
        self.first
            .wrapping_add_signed(self.step.wrapping_mul(i as isize))
    }
}

#[derive(Clone, Copy)]
struct Series {
    index: usize,
    start: u32,
    increment: u32,
    count: u32,
}

impl Series {
    fn stream(self, signal: SignalSlot, pos: &Expr, memory: usize) -> Option<Stream> {
        if pos.width != 32 || signal.width > i32::MAX as usize || !signal.width.is_multiple_of(8) {
            return None;
        }
        let (pos, add) = ArrayPosition::decode(pos, true)?;
        if pos.index != self.index {
            return None;
        }
        let start = self.start.checked_add(add)?;
        let last = start.checked_add(self.increment.checked_mul(self.count - 1)?)?;
        if pos.lower < 0
            || pos.upper < pos.lower
            || start < pos.lower as u32
            || last > pos.upper as u32
            || pos.origin > i32::MAX as u32
        {
            return None;
        }
        let width = pos.stride as usize;
        let lane = pos.lane as usize;
        if !lane.is_multiple_of(8) || !width.is_multiple_of(8) || lane >= width {
            return None;
        }
        let (pitch, plane) = if let Some(l) = signal.array_layout {
            if width != l.element_width
                || width.checked_mul(l.element_count)? != signal.width
                || l.element_stride < width / 8
            {
                return None;
            }
            (l.element_stride, l.plane_size)
        } else {
            (width / 8, signal.width / 8)
        };
        let address = |i: u32| -> Option<usize> {
            let n = pos.displacement(i) as usize;
            if n.checked_mul(width)?.checked_add(lane + 8)? > signal.width {
                return None;
            }
            let byte = n.checked_mul(pitch)?.checked_add(lane / 8)?;
            if byte >= plane {
                return None;
            }
            let pos = signal.offset.checked_add(byte)?;
            if pos.checked_add(if signal.is_4state { plane } else { 0 })? >= memory {
                return None;
            }
            Some(pos)
        };
        // The index is monotone. Checking both endpoints proves that
        // every byte is in bounds and that no displacement wraps.
        let first = address(start)?;
        address(last)?;
        let step = isize::try_from(pitch.checked_mul(self.increment as usize)?).ok()?;
        Some(Stream {
            first,
            step: if pos.descending { step } else { -step },
            mask: signal.is_4state.then_some(plane),
        })
    }
}

#[derive(Clone, Copy)]
enum Transfer {
    Copy,
    ClearUnknownBits,
    ClearUnknownByte,
}

struct Lane {
    target: SignalSlot,
    source: SignalSlot,
    to: Stream,
    from: Stream,
    convert: Transfer,
}

fn byte(data: &Expr) -> Option<(usize, &Expr, usize)> {
    if data.width != 8 {
        return None;
    }
    let Op::Slice(base, pos) = &data.op else {
        return None;
    };
    let Op::Read(index) = base.op else {
        return None;
    };
    Some((index, pos, base.width))
}

fn overlaps(a: SignalSlot, b: SignalSlot) -> bool {
    let end = |s: SignalSlot| {
        s.offset.saturating_add(
            s.array_layout
                .map_or_else(|| get_byte_size(s.width), |l| l.plane_size)
                .saturating_mul(1 + usize::from(s.is_4state)),
        )
    };
    a.offset < end(b) && b.offset < end(a)
}

impl Eval<'_> {
    fn transfer_lane(
        &self,
        dest: Series,
        source: Series,
        i: usize,
        position: &Expr,
        value: &Expr,
    ) -> Option<Lane> {
        if self.observer.observed(i) || self.observer.needs_service(i) || value.width != 8 {
            return None;
        }
        let size = self.backend.memory.len_words() * 8;
        let target = self.signals[i];
        let to = dest.stream(target, position, size)?;
        let input = |e: &Expr| -> Option<(usize, Stream)> {
            let (id, pos, width) = byte(e)?;
            let s = self.signals[id];
            if s.width != width {
                return None;
            }
            Some((id, source.stream(s, pos, size)?))
        };
        let (field, convert) = match &value.op {
            Op::Unary(UnaryOp::ToTwoState, x) => (input(x)?, Transfer::ClearUnknownBits),
            // (^byte === 1'bx) ? 0 : byte
            Op::Mux(cond, zero, x)
                if cond.width == 1
                    && zero.width == 8
                    && matches!(&zero.op,Op::Const(d,m) if d.is_zero()&&m.is_zero()) =>
            {
                let Op::Binary(BinaryOp::EqCase, parity, constant) = &cond.op else {
                    return None;
                };
                if parity.width != 1
                    || constant.width != 1
                    || !matches!(&constant.op,Op::Const(d,m) if d.to_u64()==Some(1)&&m.to_u64()==Some(1))
                {
                    return None;
                }
                let Op::Unary(UnaryOp::Xor, b) = &parity.op else {
                    return None;
                };
                let field = input(x)?;
                if field != input(b)? {
                    return None;
                }
                (field, Transfer::ClearUnknownByte)
            }
            _ => (input(value)?, Transfer::Copy),
        };
        let (id, from) = field;
        Some(Lane {
            target,
            source: self.signals[id],
            to,
            from,
            convert,
        })
    }

    /// In addition to i++, handle an unrolled word loader that copies n
    /// bytes from j, incrementing it after each byte and setting i = j / n.
    /// Require a complete word and a consistent pair of starting indices.
    pub(super) fn copy_bytes(
        &mut self,
        body: &[Action],
        index: usize,
        start: u32,
        count: u32,
        step: &Expr,
    ) -> Option<()> {
        if body.len() > 256 || !self.backend.four_state {
            return None;
        }
        let (source, n) = match &step.op {
            Op::Binary(BinaryOp::Add, a, b) if reads_index(a, index) && literal(b) == Some(1) => {
                (index, 1)
            }
            Op::Binary(BinaryOp::DivS | BinaryOp::DivU, a, b) if a.width == 32 => {
                let Op::Read(i) = a.op else {
                    return None;
                };
                let n = literal(b)?;
                if i == index
                    || n == 0
                    || n > body.len() as u32
                    || overlaps(self.signals[i], self.signals[index])
                {
                    return None;
                }
                (i, n)
            }
            _ => return None,
        };
        let other = self.signals[source];
        if other.width != 32 || self.observer.needs_service(source) || other.array_layout.is_some()
        {
            return None;
        }
        let (j, mask) = self.lane_bits(source, 0, 32)?;
        if mask != 0 {
            return None;
        }
        let j = j as u32;
        if start.checked_mul(n)? != j || (start + count).checked_mul(n)? > i32::MAX as u32 {
            return None;
        }
        let out = Series {
            index,
            start,
            increment: 1,
            count,
        };
        let mut lanes = Vec::new();
        let mut advanced = 0;
        for action in body {
            match action {
                Action::Assign(i, expr) if source != index && *i == source && expr.width == 32 => {
                    let Op::Binary(BinaryOp::Add, a, b) = &expr.op else {
                        return None;
                    };
                    if !reads_index(a, source) || literal(b) != Some(1) {
                        return None;
                    }
                    advanced += 1;
                    if advanced > n {
                        return None;
                    }
                }
                Action::Execute(Stmt::Store(i, pos, 8, val)) => {
                    let input = Series {
                        index: source,
                        start: j + advanced,
                        increment: n,
                        count,
                    };
                    let lane = self.transfer_lane(out, input, *i, pos, val)?;
                    for id in [source, index] {
                        if overlaps(self.signals[id], lane.source)
                            || overlaps(self.signals[id], lane.target)
                        {
                            return None;
                        }
                    }
                    lanes.push(lane);
                }
                _ => return None,
            }
        }
        if lanes.is_empty() || source != index && advanced != n {
            return None;
        }
        // Prove independence before touching any destination. Keep the
        // original statement order for multiple writes to the same byte.
        for lane in &lanes {
            if lanes.iter().any(|x| overlaps(lane.target, x.source)) {
                return None;
            }
        }
        for lane in &lanes {
            celox_runtime::backend::SimBackend::mark_vcd_signal(self.backend, lane.target);
        }
        let image = self.backend.memory.as_mut_bytes();
        for step in 0..count as usize {
            for lane in &lanes {
                let from = lane.from.at(step);
                let to = lane.to.at(step);
                let data = image[from];
                let mask = lane.from.mask.map_or(0, |plane| image[from + plane]);
                let (data, mask) = match lane.convert {
                    Transfer::Copy => (data, mask),
                    Transfer::ClearUnknownBits => (data & !mask, 0),
                    Transfer::ClearUnknownByte => (if mask == 0 { data } else { 0 }, 0),
                };
                if let Some(plane) = lane.to.mask {
                    image[to] = data;
                    image[to + plane] = mask;
                } else {
                    image[to] = data & !mask;
                }
            }
        }
        if source != index {
            self.advance_index(source, j, count * n);
        }
        Some(())
    }
}
