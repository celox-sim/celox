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
        let pos = ArrayPosition::parse(position)?;
        if self.signals[pos.index].width != 32 {
            return None;
        }
        let (value, mask) = self.lane_bits(pos.index, 0, 32)?;
        if mask != 0 {
            return None;
        }
        let i = value as u32;
        let offset = if (i as i32) < pos.lower || (i as i32) > pos.upper {
            pos.invalid
        } else {
            pos.displacement(i).wrapping_mul(pos.stride)
        };
        Some(offset.wrapping_add(pos.lane))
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

/// An unsigned stride applied after checking both signed index bounds.
/// Keep the operand order of the subtraction for ascending arrays.
struct ArrayPosition {
    index: usize,
    lower: i32,
    upper: i32,
    origin: u32,
    descending: bool,
    stride: u32,
    lane: u32,
    invalid: u32,
}

fn reads_index(e: &Expr, index: usize) -> bool {
    e.width == 32 && matches!(e.op, Op::Read(i) if i == index)
}

impl ArrayPosition {
    fn parse(position: &Expr) -> Option<Self> {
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
        let Op::Read(index) = first.op else {
            return None;
        };
        let Op::Binary(BinaryOp::Mul, distance, stride) = &element.op else {
            return None;
        };
        let Op::Binary(BinaryOp::Sub, a, b) = &distance.op else {
            return None;
        };
        if position.width != 32
            || !reads_index(first, index)
            || !reads_index(second, index)
            || test.width != 1
            || low.width != 1
            || high.width != 1
            || element.width != 32
            || distance.width != 32
        {
            return None;
        }
        let (origin, descending) = if reads_index(a, index) {
            (literal(b)?, true)
        } else if reads_index(b, index) {
            (literal(a)?, false)
        } else {
            return None;
        };
        Some(Self {
            index,
            lower: literal(lower)? as i32,
            upper: literal(upper)? as i32,
            origin,
            descending,
            stride: literal(stride)?,
            lane,
            invalid: literal(invalid)?,
        })
    }
    fn displacement(&self, index: u32) -> u32 {
        if self.descending {
            index.wrapping_sub(self.origin)
        } else {
            self.origin.wrapping_sub(index)
        }
    }
}

struct ZeroFill {
    signal: SignalRef,
    data: std::ops::Range<usize>,
    mask: Option<std::ops::Range<usize>>,
}

impl Eval<'_> {
    fn zero_fill(&self, action: &Action, index: usize, start: u32, last: u32) -> Option<ZeroFill> {
        let Action::Execute(Stmt::Store(id, offset, width, value)) = action else {
            return None;
        };
        let Op::Const(data, mask) = &value.op else {
            return None;
        };
        if !data.is_zero()
            || !mask.is_zero()
            || !width.is_multiple_of(8)
            || *width == 0
            || value.width != *width
            || self.observer.observed(*id)
            || offset.width != 32
        {
            return None;
        }
        if let Op::ElementOffset(inner, stride, lane) = &offset.op
            && (stride != width || *lane != 0 || inner.width != 32)
        {
            return None;
        }
        let pos = ArrayPosition::parse(offset)?;
        if pos.index != index
            || pos.lane != 0
            || pos.stride as usize != *width
            || (start as i32) < pos.lower
            || (last as i32) > pos.upper
        {
            return None;
        }
        let signal = self.signals[*id];
        let bytes = width / 8;
        let plane = if let Some(layout) = signal.array_layout {
            if layout.element_stride != bytes
                || layout.element_width != *width
                || layout.element_count.checked_mul(*width)? != signal.width
            {
                return None;
            }
            layout.plane_size
        } else {
            get_byte_size(signal.width)
        };
        // Both endpoint addresses must fit without wrapping. Since the
        // displacement changes by one each time, all intervening elements fit.
        let (a, b) = (
            pos.displacement(start) as usize,
            pos.displacement(last) as usize,
        );
        let count = (last - start + 1) as usize;
        let first = a.min(b);
        if a.abs_diff(b) != count - 1
            || signal.width > i32::MAX as usize
            || first.checked_add(count)? > signal.width / width
        {
            return None;
        }
        let lo = signal.offset.checked_add(first * bytes)?;
        let hi = lo.checked_add(count * bytes)?;
        let mask = if self.backend.four_state && signal.is_4state {
            Some(lo.checked_add(plane)?..hi.checked_add(plane)?)
        } else {
            None
        };
        let counter = self.signals[index];
        for part in std::iter::once(&(lo..hi)).chain(mask.as_ref()) {
            if part.end > self.backend.memory.len_words() * 8
                || part.start < counter.offset + 8 && counter.offset < part.end
            {
                return None;
            }
        }
        Some(ZeroFill {
            signal,
            data: lo..hi,
            mask,
        })
    }

    /// Fill whole, adjacent elements while execution cannot suspend. The
    /// caller executes the last backedge, including a possible budget yield.
    pub(super) fn fill_loop(
        &mut self,
        actions: &[Action],
        pc: usize,
        end: usize,
        budget: u32,
    ) -> Option<u32> {
        if end <= pc + 3
            || budget < 16
            || !matches!(actions.get(end-1),Some(Action::Jump(to)) if *to==pc)
            || self.working.is_some()
            || !self.references.is_empty()
        {
            return None;
        }
        let Action::IfFalse(test, _) = &actions[pc] else {
            return None;
        };
        let Op::Binary(BinaryOp::LtU | BinaryOp::LtS, first, bound) = &test.op else {
            return None;
        };
        let Op::Read(index) = first.op else {
            return None;
        };
        let counter = self.signals[index];
        if counter.width != 32
            || counter.array_layout.is_some()
            || first.width != 32
            || test.width != 1
            || self.observer.needs_service(index)
        {
            return None;
        }
        let limit = literal(bound)?;
        if !(16..=i32::MAX as u32).contains(&limit) {
            return None;
        }
        let Action::Assign(dest, step) = &actions[end - 2] else {
            return None;
        };
        let Op::Binary(BinaryOp::Add, old, add) = &step.op else {
            return None;
        };
        if *dest != index || step.width != 32 || !reads_index(old, index) || literal(add) != Some(1)
        {
            return None;
        }
        let (start, mask) = self.lane_bits(index, 0, 32)?;
        if mask != 0 {
            return None;
        }
        let start = start as u32;
        let count = limit.checked_sub(start)?.min(budget);
        if count < 16 {
            return None;
        }
        let last = start + count - 1;
        // Check the complete body before mutating even its first destination.
        let fills = actions[pc + 1..end - 2]
            .iter()
            .map(|a| self.zero_fill(a, index, start, last))
            .collect::<Option<Vec<_>>>()?;
        for fill in fills {
            celox_runtime::backend::SimBackend::mark_vcd_signal(self.backend, fill.signal);
            let bytes = self.backend.memory.as_mut_bytes();
            bytes[fill.data].fill(0);
            if let Some(mask) = fill.mask {
                bytes[mask].fill(0);
            }
        }
        // Every step changes the counter and toggles its least significant
        // bit. Gated and part-select observers were excluded above.
        if let Some(c) = self.observer.counters(index) {
            let rises = count / 2 + ((count & 1) & !(start & 1));
            for (dest, n) in [
                (c.changes, count),
                (c.rises, rises),
                (c.falls, count - rises),
            ] {
                if let Some(dest) = dest {
                    let old = self.backend.get_as::<u32>(dest);
                    self.backend.set(dest, old.wrapping_add(n));
                }
            }
        }
        self.backend.set(counter, start + count);
        Some(count)
    }
}

/// Whether every known position selects a complete element or misses.
/// The signed guard compares the same index used in the multiplication.
/// Endpoints inside the array and a unit step prove that no intermediate
/// displacement wraps, even for non-power-of-two element widths.
#[cfg(hotspot_jit)]
pub(super) fn whole_elements(
    index: &Expr,
    width: usize,
    total: usize,
    full_index: impl Fn(usize) -> bool,
) -> bool {
    if width == 1 {
        return true;
    }
    let Some(pos) = ArrayPosition::parse(index) else {
        return false;
    };
    if width == 0
        || !full_index(pos.index)
        || pos.stride as usize != width
        || pos.lane != 0
        || !total.is_multiple_of(width)
        || total > i32::MAX as usize
        || pos.invalid as usize != total
        || pos.lower < 0
        || pos.upper < pos.lower
    {
        return false;
    }
    let a = pos.displacement(pos.lower as u32);
    let b = pos.displacement(pos.upper as u32);
    (a.max(b) as usize) < total / width && a.abs_diff(b) == (pos.upper - pos.lower) as u32
}
