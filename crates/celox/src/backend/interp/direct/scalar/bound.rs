//! Bind fixed-width, side-effect-free assignments directly from the
//! source expressions. Resolve selections once and keep each driver's
//! reads and operations together for the interpreter's sparse passes.
use super::*;

mod transpose;
use transpose::Transpose;

#[derive(Clone, Copy)]
enum BitOp {
    Read,
    Not,
    Broadcast(u8),
    And,
    Or,
}

#[derive(Clone, Copy)]
enum Step {
    // Byte address, distance to the mask plane (zero for a two-state
    // signal), starting bit in the byte, and number of bits.
    Read(u32, u32, u8, u8),
    Bit(u32, u32, u8, BitOp),
    And,
    Or,
    Store(u32, u32, u8, u8),
    Constant(u32, u32),
    Unary(u8, u8, u8, bool),
    Binary(BinaryOp, u8, u8),
    Select(u8, u8),
    Concat(u8),
    Mux,
}

// UnaryOp can also hold full-width float conversion parameters. Index
// only the integer operations so a read or constant stays small.
const UNARY: [UnaryOp; 7] = [
    UnaryOp::Ident,
    UnaryOp::ToTwoState,
    UnaryOp::BitNot,
    UnaryOp::LogicNot,
    UnaryOp::And,
    UnaryOp::Or,
    UnaryOp::Xor,
];

fn unary_step(op: UnaryOp, input: u8, width: u8, signed: bool) -> Option<Step> {
    let index = UNARY.iter().position(|candidate| *candidate == op)?;
    unary(op, ZERO, usize::from(input), usize::from(width), signed)?;
    Some(Step::Unary(index as u8, input, width, signed))
}

#[derive(Clone, Copy, Default)]
enum Destination {
    // The target is the signal index for an observed or multi-store
    // assignment, or if its byte offset does not fit the binding.
    #[default]
    Signal,
    Observed,
    // A whole four-state lane can carry its byte offset as the target
    // and the size of one plane here, without growing an assignment.
    Planes(u8),
    // Like other slice stores, retain the signal for tracing. The start
    // index addresses a transpose instead of a sequence of scalar steps.
    Transpose,
}

#[derive(Clone, Copy, Default)]
struct Assignment {
    start: u32,
    target: u32,
    length: u16,
    destination: Destination,
}

#[derive(Default)]
pub(in super::super) struct Assignments {
    entries: Vec<Assignment>,
    transposes: Vec<Transpose>,
    steps: Vec<Step>,
    stack: Vec<Word>,
}

struct Binder<'a> {
    signals: &'a [SignalSlot],
    steps: &'a mut Vec<Step>,
}
impl Binder<'_> {
    fn read(&mut self, id: usize, total: usize, lsb: usize, width: usize) -> Option<()> {
        let source = self.signals[id];
        if source.width != total {
            return None;
        }
        self.access(source, lsb, width, |byte, plane, shift, width| {
            if width == 1 {
                Step::Bit(byte, plane, shift, BitOp::Read)
            } else {
                Step::Read(byte, plane, shift, width)
            }
        })
    }

    fn access(
        &mut self,
        signal: SignalSlot,
        lsb: usize,
        width: usize,
        op: fn(u32, u32, u8, u8) -> Step,
    ) -> Option<()> {
        let (lane, bit, plane) = locate_lane(signal, lsb, width)?;
        let byte = u32::try_from(lane.offset + bit / 8).ok()?;
        let distance = if lane.is_4state {
            u32::try_from(plane).ok()?
        } else {
            0
        };
        self.steps
            .push(op(byte, distance, (bit % 8) as u8, width as u8));
        Some(())
    }

    // An expression contributes one value. Each level saves at most two
    // operands (the condition and true arm of a mux). Fold concatenations
    // left to right so their length does not increase the stack bound.
    const DEPTH: usize = 32;
    fn expr(&mut self, e: &Expr, depth: usize) -> Option<()> {
        let width = e.width;
        if !(1..=64).contains(&width) || depth == Self::DEPTH {
            return None;
        }
        let w = width as u8;
        let step = match &e.op {
            Op::Read(i) => return self.read(*i, width, 0, width),
            Op::Select(src, bit) if bit.checked_add(width)? <= src.width => {
                if let Op::Read(i) = src.op {
                    return self.read(i, src.width, *bit, width);
                }
                self.expr(src, depth + 1)?;
                Step::Select(*bit as u8, w)
            }
            Op::Const(bits, mask) => {
                let keep = narrow_mask(width) as u32;
                Step::Constant(bits.to_u32()? & keep, mask.to_u32()? & keep)
            }
            Op::Unary(op @ (UnaryOp::And | UnaryOp::Or | UnaryOp::Xor), a)
                if width == 1 && (65..=16 * 64).contains(&a.width) =>
            {
                // Limit cloning when e.g. a wide mux condition is
                // itself a reduction. Depth alone would allow the
                // generated program to grow exponentially.
                let start = self.steps.len();
                for lsb in (0..a.width).step_by(64) {
                    let bits = (a.width - lsb).min(64);
                    self.lane(a, lsb, bits, depth + 1)?;
                    self.steps.push(unary_step(*op, bits as u8, 1, false)?);
                    if lsb != 0 {
                        self.steps.push(match op {
                            UnaryOp::And => Step::And,
                            UnaryOp::Or => Step::Or,
                            _ => Step::Binary(BinaryOp::Xor, 1, 1),
                        });
                    }
                    if self.steps.len() - start > 1024 {
                        return None;
                    }
                }
                return Some(());
            }
            Op::Unary(op, a) => {
                self.expr(a, depth + 1)?;
                if *op == UnaryOp::Ident && width == a.width {
                    return Some(());
                }
                let step = unary_step(*op, a.width as u8, w, e.signed)?;
                if a.width == 1
                    && let Some(Step::Bit(_, _, _, action @ BitOp::Read)) = self.steps.last_mut()
                {
                    match op {
                        UnaryOp::BitNot | UnaryOp::LogicNot => {
                            *action = BitOp::Not;
                            return Some(());
                        }
                        UnaryOp::Ident if e.signed => {
                            *action = BitOp::Broadcast(w);
                            return Some(());
                        }
                        _ => {}
                    }
                }
                step
            }
            Op::Binary(op, a, b) => {
                // A long left-associated expression needs only one saved
                // value at a time. Keep short trees on the recursive path.
                if depth >= Self::DEPTH / 2 && matches!(a.op, Op::Binary(..)) {
                    let mut chain = Vec::new();
                    let mut left = a.as_ref();
                    while let Op::Binary(inner, x, y) = &left.op {
                        if !(1..=64).contains(&left.width) || chain.len() >= usize::from(u16::MAX) {
                            return None;
                        }
                        chain.push((*inner, x.width, y.as_ref(), left.width));
                        left = x;
                    }
                    self.expr(left, depth + 1)?;
                    for (inner, input, rhs, output) in chain.into_iter().rev() {
                        self.binary_rhs(inner, input, rhs, output, depth)?;
                    }
                } else {
                    self.expr(a, depth + 1)?;
                }
                return self.binary_rhs(*op, a.width, b, width, depth);
            }
            Op::Mux(test, yes, no) if yes.width == width && no.width == width => {
                self.expr(test, depth + 1)?;
                self.expr(yes, depth + 1)?;
                self.expr(no, depth + 1)?;
                Step::Mux
            }
            Op::Concat(parts) => {
                let mut total = 0;
                for part in parts {
                    self.expr(part, depth + 1)?;
                    if total != 0 {
                        self.steps.push(Step::Concat(part.width as u8));
                    }
                    total += part.width;
                    if total > width {
                        return None;
                    }
                }
                return (total == width).then_some(());
            }
            _ => return None,
        };
        self.steps.push(step);
        Some(())
    }

    // Keep the same width checks and operation order at every link.
    // Both inputs must bind, even for short-circuit operators.
    fn binary_rhs(
        &mut self,
        op: BinaryOp,
        input: usize,
        rhs: &Expr,
        width: usize,
        depth: usize,
    ) -> Option<()> {
        if input != rhs.width && !matches!(op, BinaryOp::Shl | BinaryOp::Shr) {
            return None;
        }
        self.expr(rhs, depth + 1)?;
        let op = match op {
            BinaryOp::LogicOr if width == 1 && input == 1 => BinaryOp::Or,
            BinaryOp::LogicAnd if width == 1 && input == 1 => BinaryOp::And,
            _ => op,
        };
        binary(op, ZERO, ZERO, input, width)?;
        // Fuse only the right-hand read. It is the one consumed
        // immediately, even when the left operand is a subtree.
        if input == 1
            && matches!(op, BinaryOp::And | BinaryOp::Or)
            && let Some(Step::Bit(_, _, _, action @ BitOp::Read)) = self.steps.last_mut()
        {
            *action = if op == BinaryOp::And {
                BitOp::And
            } else {
                BitOp::Or
            };
            return Some(());
        }
        self.steps.push(match op {
            BinaryOp::And => Step::And,
            BinaryOp::Or => Step::Or,
            _ => Step::Binary(op, input as u8, width as u8),
        });
        Some(())
    }

    fn independent(&self, target: SignalSlot, e: &Expr) -> bool {
        let (base, size) = comb_cache::extent(target);
        let mut overlap = false;
        e.reads(&mut |source| {
            let (other, n) = comb_cache::extent(self.signals[source]);
            overlap |= other < base.saturating_add(size) && base < other.saturating_add(n);
        });
        !overlap
    }

    // Only distribute operations whose result bits are independent of
    // adjacent words. A mux can repeat its test because expr accepts only
    // reads and pure operations, even in arms the test does not select.
    fn lane(&mut self, e: &Expr, lsb: usize, width: usize, depth: usize) -> Option<()> {
        if depth == Self::DEPTH || lsb.checked_add(width)? > e.width {
            return None;
        }
        if width == e.width {
            return self.expr(e, depth);
        }
        let w = width as u8;
        match &e.op {
            Op::Read(i) => self.read(*i, e.width, lsb, width)?,
            Op::Select(base, start) => {
                self.lane(base, start.checked_add(lsb)?, width, depth + 1)?
            }
            Op::Mux(test, a, b) if a.width == e.width && b.width == e.width => {
                self.expr(test, depth + 1)?;
                self.lane(a, lsb, width, depth + 1)?;
                self.lane(b, lsb, width, depth + 1)?;
                self.steps.push(Step::Mux);
            }
            Op::Binary(op @ (BinaryOp::And | BinaryOp::Or | BinaryOp::Xor), a, b)
                if a.width == e.width && b.width == e.width =>
            {
                self.lane(a, lsb, width, depth + 1)?;
                self.lane(b, lsb, width, depth + 1)?;
                self.steps.push(Step::Binary(*op, w, w));
            }
            Op::Concat(parts) if e.width <= 16 * 64 => {
                // Select only the intersecting members in MSB order.
                // A skipped expression must not consume a saved index,
                // make a call or report a diagnostic.
                let mut end = e.width;
                let mut used = 0;
                for part in parts {
                    if part.width == 0 {
                        return None;
                    }
                    let start = end.checked_sub(part.width)?;
                    let lo = start.max(lsb);
                    let hi = end.min(lsb + width);
                    if lo < hi {
                        self.lane(part, lo - start, hi - lo, depth + 1)?;
                        if used != 0 {
                            self.steps.push(Step::Concat((hi - lo) as u8));
                        }
                        used += hi - lo;
                    } else if !comb_cache::pure_with_indices(part, false) {
                        return None;
                    }
                    end = start;
                }
                if end != 0 || used != width {
                    return None;
                }
            }
            Op::Unary(UnaryOp::BitNot, input) if input.width == e.width => {
                self.lane(input, lsb, width, depth + 1)?;
                self.steps.push(unary_step(UnaryOp::BitNot, w, w, false)?);
            }
            Op::Unary(UnaryOp::Ident, input) if input.width == e.width => {
                self.lane(input, lsb, width, depth + 1)?;
            }
            // All lanes of a signed one-bit broadcast have the same value.
            Op::Unary(UnaryOp::Ident, input) if input.width == 1 && e.signed => {
                self.expr(input, depth + 1)?;
                self.steps.push(unary_step(UnaryOp::Ident, 1, w, true)?);
            }
            Op::Const(value, mask) => {
                let part = |number: &BigUint| {
                    let bits = (number >> lsb).iter_u64_digits().next().unwrap_or(0);
                    u32::try_from(bits & narrow_mask(width)).ok()
                };
                self.steps.push(Step::Constant(part(value)?, part(mask)?));
            }
            _ => return None,
        }
        Some(())
    }

    // Store each member at its logical bit position. This also covers
    // concatenations whose members straddle word boundaries.
    fn wide(&mut self, target: SignalSlot, offset: usize, e: &Expr, depth: usize) -> Option<()> {
        // Limit replication of large expression trees to sixteen lanes.
        if depth == Self::DEPTH || !(1..=16 * 64).contains(&e.width) {
            return None;
        }
        if let Op::Concat(parts) = &e.op {
            let mut bit = offset.checked_add(e.width)?;
            for part in parts {
                bit = bit.checked_sub(part.width)?;
                self.wide(target, bit, part, depth + 1)?;
            }
            return (bit == offset).then_some(());
        }
        for lsb in (0..e.width).step_by(64) {
            let width = (e.width - lsb).min(64);
            self.lane(e, lsb, width, depth)?;
            self.access(target, offset + lsb, width, Step::Store)?;
        }
        Some(())
    }

    // Run sequential writes in source order. For parallel writes,
    // interleaving each store with RHS evaluation is only valid when
    // no operand can see the destination, including through an alias.
    fn stores(&mut self, id: usize, parts: &[Stmt], parallel: bool) -> Option<()> {
        let target = self.signals[id];
        for part in parts {
            let Stmt::Store(i, pos, width, rhs) = part else {
                return None;
            };
            let Op::Const(lsb, mask) = &pos.op else {
                return None;
            };
            if *i != id
                || *width != rhs.width
                || pos.width == 0
                || !mask.is_zero()
                || pos.signed && lsb.bit(pos.width as u64 - 1)
            {
                return None;
            }
            self.expr(rhs, 0)?;
            if parallel && !self.independent(target, rhs) {
                return None;
            }
            self.access(target, lsb.to_usize()?, *width, Step::Store)?;
        }
        Some(())
    }

    fn assignment(&mut self, stmt: &Stmt, observer: &Observer) -> Option<Assignment> {
        if let Stmt::Parallel(parts) | Stmt::Block(parts) = stmt {
            let start = self.steps.len();
            let Stmt::Store(i, ..) = parts.first()? else {
                return None;
            };
            if observer.observed(*i) {
                return None;
            }
            self.stores(*i, parts, matches!(stmt, Stmt::Parallel(_)))?;
            return Some(Assignment {
                start: u32::try_from(start).ok()?,
                length: u16::try_from(self.steps.len() - start).ok()?,
                target: u32::try_from(*i).ok()?,
                destination: Destination::Signal,
            });
        }
        let Stmt::Assign(i, e) = stmt else {
            return None;
        };
        let target = self.signals[*i];
        if e.width != target.width || target.array_layout.is_some() {
            return None;
        }
        let start = self.steps.len();
        if e.width <= 64 {
            self.expr(e, 0)?;
        } else {
            if observer.observed(*i) {
                return None;
            }
            self.wide(target, 0, e, 0)?;
            // Earlier stores must never change later RHS reads.
            if !self.independent(target, e) {
                return None;
            }
        }
        let (target, destination) = if observer.observed(*i) {
            (u32::try_from(*i).ok()?, Destination::Observed)
        } else if target.is_4state
            && target.width <= 64
            && let Ok(offset) = u32::try_from(target.offset)
        {
            (
                offset,
                Destination::Planes(u8::try_from(get_byte_size(target.width)).ok()?),
            )
        } else {
            (u32::try_from(*i).ok()?, Destination::Signal)
        };
        Some(Assignment {
            start: u32::try_from(start).ok()?,
            length: u16::try_from(self.steps.len() - start).ok()?,
            target,
            destination,
        })
    }
}

// Only whole-lane expression programs can produce a ValueRange.
// A program that performs its own stores must retain the signal ID.
#[derive(Clone, Copy)]
pub(in super::super) struct ValueRange {
    start: u32,
    len: u16,
}

impl Assignments {
    pub(in super::super) fn bind(
        body: &[Stmt],
        signals: &[SignalSlot],
        observer: &Observer,
        copied: impl Fn(usize) -> bool,
    ) -> Self {
        let mut steps = Vec::new();
        let mut transposes = Vec::new();
        let entries = body
            .iter()
            .enumerate()
            .map(|(i, stmt)| {
                let start = steps.len();
                if !copied(i)
                    && !observer.sensitive(i)
                    && let Some(entry) = (Binder {
                        signals,
                        steps: &mut steps,
                    })
                    .assignment(stmt, observer)
                {
                    if entry.length >= 2 * 8 * 8
                        && matches!(entry.destination, Destination::Signal)
                        && let Some(matrix) = Transpose::bind(&steps[start..])
                        && let Ok(index) = u32::try_from(transposes.len())
                    {
                        steps.truncate(start);
                        transposes.push(matrix);
                        return Assignment {
                            start: index,
                            length: 1,
                            destination: Destination::Transpose,
                            ..entry
                        };
                    }
                    entry
                } else {
                    steps.truncate(start);
                    Assignment::default()
                }
            })
            .collect();
        Self {
            entries,
            transposes,
            steps,
            stack: vec![ZERO; Binder::DEPTH * 2],
        }
    }

    // Only a whole, observed scalar can delegate its counter to the
    // single-word cache. Keep the original assignment for other passes.
    pub(in super::super) fn observed_lane(&self, index: usize) -> Option<(ValueRange, usize)> {
        let entry = self.entries.get(index)?;
        matches!(entry.destination, Destination::Observed).then_some((
            ValueRange {
                start: entry.start,
                len: entry.length,
            },
            entry.target as usize,
        ))
    }

    pub(in super::super) fn lane(&self, index: usize) -> Option<(ValueRange, u32, u8)> {
        let entry = self.entries.get(index)?;
        let Destination::Planes(bytes) = entry.destination else {
            return None;
        };
        Some((
            ValueRange {
                start: entry.start,
                len: entry.length,
            },
            entry.target,
            bytes,
        ))
    }

    #[inline]
    pub(in super::super) fn evaluate_lane(&mut self, range: ValueRange, image: &mut [u64]) -> Word {
        let start = range.start as usize;
        evaluate(
            &self.steps[start..start + usize::from(range.len)],
            image,
            &mut self.stack,
        )
        .expect("a bound whole-lane expression produces a value")
    }

    pub(in super::super) fn run(&mut self, index: usize, eval: &mut Eval<'_>) -> bool {
        let Some(entry) = self.entries.get(index) else {
            return false;
        };
        if entry.length == 0 {
            return false;
        }
        let start = entry.start as usize;
        let i = entry.target as usize;
        let image = eval.backend.memory.as_mut_slice();
        let result = if matches!(entry.destination, Destination::Transpose) {
            self.transposes[start].run(image);
            None
        } else {
            let steps = &self.steps[start..start + usize::from(entry.length)];
            evaluate(steps, image, &mut self.stack)
        };
        let Some(value) = result else {
            // Slice stores always retain the signal index for tracing.
            celox_runtime::backend::SimBackend::mark_vcd_signal(eval.backend, eval.signals[i]);
            return true;
        };
        if let Destination::Planes(bytes) = entry.destination {
            eval.put_lane_bytes(i, usize::from(bytes), true, value.0, value.1);
            return true;
        }
        let target = eval.signals[i];
        if matches!(entry.destination, Destination::Observed) {
            let old = read_lane(eval.backend, target, 0, target.width).expect("bound assignment");
            let new = if target.is_4state {
                value
            } else {
                (value.0 & !value.1, 0)
            };
            eval.put_lane(target, new.0, new.1);
            eval.observer.after_word(eval.backend, i, old, new);
        } else {
            eval.put_lane(target, value.0, value.1);
        }
        true
    }
}

// The binder splits wide assignments into lanes of at most 64 bits.
// The two planes can start at different positions within a word.
#[inline]
fn store_plane(image: &mut [u64], byte: usize, bit: usize, width: usize, value: u64) {
    if bit + width <= 8 {
        let field = (narrow_mask(width) as u8) << bit;
        let dest = &mut memory_bytes(image)[byte];
        *dest = (*dest & !field) | ((value as u8) << bit & field);
        return;
    }
    let word = byte / 8;
    let shift = byte % 8 * 8 + bit;
    let field = narrow_mask(width);
    let value = value & field;
    image[word] = (image[word] & !(field << shift)) | (value << shift);
    if shift + width > 64 {
        let first = 64 - shift;
        image[word + 1] = (image[word + 1] & !(field >> first)) | (value >> first);
    }
}

fn evaluate(steps: &[Step], image: &mut [u64], stack: &mut [Word]) -> Option<Word> {
    let mut top = 0;
    for &step in steps {
        let next = match step {
            Step::Bit(byte, plane, shift, op) => {
                let bytes = memory_bytes(image);
                let byte = byte as usize;
                let bit = u64::from(bytes[byte] >> shift & 1);
                let mask = if plane == 0 {
                    0
                } else {
                    u64::from(bytes[byte + plane as usize] >> shift & 1)
                };
                match op {
                    BitOp::Not => ((bit ^ 1) | mask, mask),
                    BitOp::Broadcast(width) => {
                        let keep = narrow_mask(usize::from(width));
                        (bit.wrapping_neg() & keep, mask.wrapping_neg() & keep)
                    }
                    BitOp::And => {
                        top -= 1;
                        bitwise_and(stack[top], (bit, mask))
                    }
                    BitOp::Or => {
                        top -= 1;
                        bitwise_or(stack[top], (bit, mask))
                    }
                    BitOp::Read => (bit, mask),
                }
            }
            Step::And | Step::Or => {
                top -= 2;
                if matches!(step, Step::And) {
                    bitwise_and(stack[top], stack[top + 1])
                } else {
                    bitwise_or(stack[top], stack[top + 1])
                }
            }
            Step::Read(byte, plane, bit, width) => {
                let byte = byte as usize;
                let read =
                    |offset| read_lane_plane(image, offset, usize::from(bit), usize::from(width));
                (
                    read(byte),
                    if plane == 0 {
                        0
                    } else {
                        read(byte + plane as usize)
                    },
                )
            }
            Step::Store(byte, plane, bit, width) => {
                top -= 1;
                let (bits, mask) = stack[top];
                let start = usize::from(bit);
                let width = usize::from(width);
                let mut store = |base, value| store_plane(image, base, start, width, value);
                if plane != 0 {
                    store(byte as usize, bits);
                    store(byte as usize + plane as usize, mask);
                } else {
                    store(byte as usize, bits & !mask);
                }
                continue;
            }
            Step::Constant(bits, mask) => (u64::from(bits), u64::from(mask)),
            Step::Unary(op, a, w, signed) => {
                top -= 1;
                unary(
                    UNARY[usize::from(op)],
                    stack[top],
                    usize::from(a),
                    usize::from(w),
                    signed,
                )
                .expect("bound unary operation")
            }
            Step::Binary(op, a, w) => {
                top -= 2;
                binary(
                    op,
                    stack[top],
                    stack[top + 1],
                    usize::from(a),
                    usize::from(w),
                )
                .expect("bound binary operation")
            }
            Step::Select(lsb, width) => {
                top -= 1;
                let (bits, mask) = stack[top];
                let keep = narrow_mask(usize::from(width));
                (bits >> lsb & keep, mask >> lsb & keep)
            }
            Step::Concat(width) => {
                top -= 2;
                let (a, am) = stack[top];
                let (b, bm) = stack[top + 1];
                (a << width | b, am << width | bm)
            }
            Step::Mux => {
                top -= 3;
                let a = stack[top + 1];
                let b = stack[top + 2];
                match truth(stack[top]) {
                    ONE => a,
                    ZERO => b,
                    _ => merged_arms(a, b),
                }
            }
        };
        stack[top] = next;
        top += 1;
    }
    debug_assert!(top <= 1);
    (top == 1).then_some(stack[0])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn expr(width: usize, op: Op) -> Expr {
        Expr {
            width,
            signed: false,
            op,
        }
    }
    fn bit(v: u8) -> Expr {
        expr(1, Op::Const(v.into(), 0u8.into()))
    }
    fn mux(test: Expr, yes: Expr, no: Expr) -> Expr {
        expr(
            yes.width,
            Op::Mux(Box::new(test), Box::new(yes), Box::new(no)),
        )
    }
    #[test]
    fn bound_binary_chains_preserve_order_widths_and_unknowns() {
        let bind = |e: &Expr| {
            let mut steps = Vec::new();
            Binder {
                signals: &[],
                steps: &mut steps,
            }
            .expr(e, 0)?;
            evaluate(&steps, &mut [], &mut [ZERO; Binder::DEPTH * 2])
        };
        let value = |n: u8| expr(8, Op::Const(n.into(), 0u8.into()));
        let binary =
            |op, left: Expr, right: Expr| expr(8, Op::Binary(op, Box::new(left), Box::new(right)));
        let extend = |mut e: Expr| {
            for _ in 0..96 {
                e = binary(BinaryOp::Or, e, value(0));
            }
            e
        };
        // (11 - 3) >> 1 uses a one-bit count and an eight-bit result.
        let sub = binary(BinaryOp::Sub, value(11), value(3));
        let chain = extend(binary(BinaryOp::Shr, sub, bit(1)));
        assert_eq!(bind(&chain), Some((4, 0)));
        let z = expr(8, Op::Const(0u8.into(), 0x12u8.into()));
        let unknown = binary(BinaryOp::And, z, value(0x0f));
        assert_eq!(bind(&extend(unknown)), Some((2, 2)));
        assert_eq!(bind(&extend(binary(BinaryOp::And, value(7), bit(1)))), None);
        assert_eq!(
            bind(&extend(binary(
                BinaryOp::Or,
                value(255),
                expr(8, Op::Error("rhs"))
            ))),
            None
        );
        // A right-nested chain still requires a stack slot per level.
        let mut right = value(0);
        for _ in 0..Binder::DEPTH {
            right = binary(BinaryOp::Or, value(1), right);
        }
        assert_eq!(bind(&right), None);
    }

    #[test]
    fn bound_logical_shifts_use_the_whole_self_determined_count() {
        let signals = [SignalSlot {
            offset: 0,
            width: 64,
            is_4state: true,
            array_layout: None,
        }];
        let shift = |op, width, count: Expr| {
            let mut steps = Vec::new();
            let input = expr(5, Op::Const(0b10110u8.into(), 0b01100u8.into()));
            let tree = expr(width, Op::Binary(op, Box::new(input), Box::new(count)));
            Binder {
                signals: &signals,
                steps: &mut steps,
            }
            .expr(&tree, 0)
            .map(|()| steps)
        };
        let run = |steps: &[Step], mut image: [u64; 2]| {
            evaluate(steps, &mut image, &mut [ZERO; Binder::DEPTH * 2]).unwrap()
        };
        for (op, expected) in [
            (BinaryOp::Shl, (0b01100, 0b11000)),
            (BinaryOp::Shr, (0b01011, 0b00110)),
        ] {
            let short = shift(op, 5, bit(1)).unwrap();
            assert_eq!(run(&short, [0, 0]), expected);
            let wide = shift(op, 5, expr(64, Op::Read(0))).unwrap();
            assert_eq!(run(&wide, [1, 0]), expected);
            for count in [5, 64, (1 << 40) | 1, u64::MAX] {
                assert_eq!(run(&wide, [count, 0]), ZERO);
            }
            assert_eq!(run(&wide, [1, 1 << 56]), (31, 31));
            assert_eq!(run(&wide, [u64::MAX, 1]), (31, 31));
            // Widening the left operand would also require promotion.
            assert!(shift(op, 8, bit(1)).is_none());
        }
    }

    #[test]
    fn bound_bit_operations_preserve_all_four_states_and_operand_order() {
        let signals = [SignalSlot {
            offset: 1,
            width: 16,
            is_4state: true,
            array_layout: None,
        }];
        let read = |bit| expr(1, Op::Select(Box::new(expr(16, Op::Read(0))), bit));
        let eval = |tree: &Expr, a: Word, b: Word, length| {
            let mut steps = Vec::new();
            Binder {
                signals: &signals,
                steps: &mut steps,
            }
            .expr(tree, 0)
            .unwrap();
            assert_eq!(steps.len(), length);
            let mut image = [0u64; 1];
            let bytes = memory_bytes(&mut image);
            bytes[1] = (a.0 as u8) << 3;
            bytes[2] = (b.0 as u8) << 7;
            bytes[3] = (a.1 as u8) << 3;
            bytes[4] = (b.1 as u8) << 7;
            evaluate(&steps, &mut image, &mut [ZERO; Binder::DEPTH * 2]).unwrap()
        };
        let states = [ZERO, ONE, X, (0, 1)];
        let inverted = [ONE, ZERO, X, X];
        let and = [
            [ZERO; 4],
            [ZERO, ONE, X, X],
            [ZERO, X, X, X],
            [ZERO, X, X, X],
        ];
        let or = [[ZERO, ONE, X, X], [ONE; 4], [X, ONE, X, X], [X, ONE, X, X]];
        for (i, a) in states.into_iter().enumerate() {
            for op in [UnaryOp::BitNot, UnaryOp::LogicNot] {
                let tree = expr(1, Op::Unary(op, Box::new(read(3))));
                assert_eq!(eval(&tree, a, ZERO, 1), inverted[i]);
            }
            let mut broadcast = expr(64, Op::Unary(UnaryOp::Ident, Box::new(read(3))));
            broadcast.signed = true;
            assert_eq!(
                eval(&broadcast, a, ZERO, 1),
                (a.0 * u64::MAX, a.1 * u64::MAX)
            );
            for (j, b) in states.into_iter().enumerate() {
                for (op, table) in [(BinaryOp::And, &and), (BinaryOp::Or, &or)] {
                    let tree = expr(1, Op::Binary(op, Box::new(read(3)), Box::new(read(15))));
                    assert_eq!(eval(&tree, a, b, 2), table[i][j]);
                    // The last read already includes a NOT. The outer
                    // operation must consume its result, never replace it.
                    let rhs = expr(1, Op::Unary(UnaryOp::BitNot, Box::new(read(15))));
                    let tree = expr(1, Op::Binary(op, Box::new(read(3)), Box::new(rhs)));
                    let col = [1, 0, 2, 2][j];
                    assert_eq!(eval(&tree, a, b, 3), table[i][col]);
                }
            }
        }
    }

    #[test]
    fn bound_assignment_keeps_both_planes_of_an_unaligned_selection() {
        let signals = [SignalSlot {
            offset: 7,
            width: 128,
            is_4state: true,
            array_layout: None,
        }];
        let mut image = [0u64; 5];
        let mut bytes = [0u8; 40];
        let bits = 0xabce_0199_2063_2713u64;
        let mask = 0x40f0_4fec_0b54_f71eu64;
        for (i, value) in [bits, mask].into_iter().enumerate() {
            let start = 7 + 16 * i;
            bytes[start..start + 16].copy_from_slice(&(u128::from(value) << 5).to_le_bytes());
        }
        for (out, &b) in image.iter_mut().zip(bytes.as_chunks::<8>().0) {
            *out = u64::from_le_bytes(b);
        }
        let part = |lsb| expr(32, Op::Select(Box::new(expr(128, Op::Read(0))), lsb));
        let both = expr(64, Op::Concat(vec![part(37), part(5)]));
        for (v, m, want) in [
            (1u8, 0u8, (bits, mask)),
            (0, 1, (bits | mask, mask)),
            (1, 1, (bits | mask, mask)),
            (0, 0, (bits, mask)),
        ] {
            let tree = mux(
                expr(1, Op::Const(v.into(), m.into())),
                both.clone(),
                both.clone(),
            );
            let mut steps = Vec::new();
            Binder {
                signals: &signals,
                steps: &mut steps,
            }
            .expr(&tree, 0)
            .unwrap();
            assert_eq!(
                evaluate(&steps, &mut image, &mut [ZERO; Binder::DEPTH * 2]).unwrap(),
                want
            );
        }
    }
    fn store(lsb: u8, value: Expr) -> Stmt {
        let pos = expr(128, Op::Const(lsb.into(), 0u8.into()));
        Stmt::Store(0, pos, value.width, value)
    }

    #[test]
    fn bound_stores_keep_neighboring_bits_on_both_sides_of_a_word_boundary() {
        for position in 0..64 {
            for width in 1..=64 {
                for value in [0, u64::MAX, 0xacbd_5678_9abc_d125] {
                    let mut image = [0xa5a5_9595_5555_0153, 0x4321_4321_4321_4321];
                    let mut expected = image;
                    pack_u64(memory_bytes(&mut expected), position, width, value);
                    store_plane(&mut image, position / 8, position % 8, width, value);
                    assert_eq!(image, expected, "position={position}, width={width}");
                }
            }
        }
    }

    #[test]
    fn bound_slices_forward_sequential_values_and_exclude_parallel_aliases() {
        let target = SignalSlot {
            offset: 1,
            width: 15,
            is_4state: true,
            array_layout: None,
        };
        // The subview covers a byte of the target's mask, even though
        // the signal IDs and the start addresses differ.
        let alias = SignalSlot {
            offset: 3,
            width: 5,
            is_4state: false,
            array_layout: None,
        };
        let signals = [target, alias];
        let mut steps = Vec::new();
        let mut bind = Binder {
            signals: &signals,
            steps: &mut steps,
        };
        let value = expr(5, Op::Const(0x1cu8.into(), 0x11u8.into()));
        let read = expr(5, Op::Select(Box::new(expr(15, Op::Read(0))), 1));
        let parts = [store(1, value), store(6, read)];
        assert!(bind.stores(0, &parts, true).is_none());
        bind.steps.clear();
        assert!(
            bind.stores(0, &[store(2, expr(5, Op::Read(1)))], true)
                .is_none()
        );
        bind.steps.clear();
        bind.stores(0, &parts, false).unwrap();
        let mut image = [0x101u64];
        assert!(evaluate(bind.steps, &mut image, &mut [ZERO; Binder::DEPTH * 2]).is_none());
        assert_eq!(
            image[0],
            0x101 | (0x1c << 9) | (0x1c << 14) | (0x11 << 25) | (0x11 << 30)
        );
    }

    #[test]
    fn bound_slices_address_strided_arrays_and_convert_each_plane() {
        for four in [false, true] {
            let target = SignalSlot {
                offset: 2,
                width: 30,
                is_4state: four,
                array_layout: Some(celox_runtime::SignalArrayLayout {
                    element_count: 3,
                    element_width: 10,
                    element_stride: 2,
                    plane_size: 8,
                }),
            };
            let mut steps = Vec::new();
            let mut bind = Binder {
                signals: &[target],
                steps: &mut steps,
            };
            let value = expr(5, Op::Const(0x1bu8.into(), 0x1du8.into()));
            // A part spanning two physical elements is not a single lane.
            assert!(bind.stores(0, &[store(19, value.clone())], true).is_none());
            bind.steps.clear();
            bind.stores(0, &[store(25, value), store(10, bit(1))], true)
                .unwrap();
            let mut image = [0u64; 2];
            assert!(evaluate(bind.steps, &mut image, &mut [ZERO; Binder::DEPTH * 2]).is_none());
            let payload: u64 = if four { 0x1b } else { 0x02 };
            assert_eq!(image[0], (payload << 53) | (1 << 32));
            assert_eq!(image[1], if four { 0x1d << 53 } else { 0 });
        }
    }

    #[test]
    fn bound_wide_copies_unaligned_members_across_word_boundaries() {
        let source = SignalSlot {
            offset: 1,
            width: 127,
            is_4state: true,
            array_layout: None,
        };
        let target = SignalSlot {
            offset: 33,
            width: 81,
            ..source
        };
        let data = 0x6382_9103_e702_1ed5_c58b_d3ce_8828_4d6au128;
        let mask = 0x291a_139f_bab2_37be_287a_e8c6_488f_b116u128;
        let mut image = [0; 7];
        let bytes = memory_bytes(&mut image);
        bytes[1..17].copy_from_slice(&data.to_le_bytes());
        bytes[17..33].copy_from_slice(&mask.to_le_bytes());
        bytes[55] = 0xae;
        let from = expr(77, Op::Select(Box::new(expr(127, Op::Read(0))), 11));
        let rhs = expr(
            81,
            Op::Concat(vec![
                bit(1),
                from,
                expr(3, Op::Const(3u8.into(), 5u8.into())),
            ]),
        );
        let mut bind = Binder {
            signals: &[source],
            steps: &mut Vec::new(),
        };
        assert!(bind.independent(target, &rhs));
        assert!(!bind.independent(
            SignalSlot {
                offset: 32,
                ..target
            },
            &rhs
        ));
        bind.wide(target, 0, &rhs, 0).unwrap();
        assert!(evaluate(bind.steps, &mut image, &mut [ZERO; Binder::DEPTH * 2]).is_none());
        let bytes = memory_bytes(&mut image);
        let read = |start: usize| {
            let mut buf = [0; 16];
            buf[..11].copy_from_slice(&bytes[start..start + 11]);
            u128::from_le_bytes(buf)
        };
        let part = |n: u128| ((n >> 11) & ((1 << 77) - 1)) << 3;
        assert_eq!(read(33), 1 << 80 | part(data) | 3);
        assert_eq!(read(44), part(mask) | 5);
        assert_eq!(bytes[55], 0xae);
    }

    #[test]
    fn bound_wide_preserves_unknowns_in_broadcasts_and_muxes() {
        let target = SignalSlot {
            offset: 0,
            width: 73,
            is_4state: true,
            array_layout: None,
        };
        let mut asserted = expr(73, Op::Unary(UnaryOp::Ident, Box::new(bit(1))));
        asserted.signed = true;
        let x = expr(1, Op::Const(0u8.into(), 1u8.into()));
        let value = 0x1d4u128 << 64 | 7;
        let rhs = expr(73, Op::Const(value.into(), 0u8.into()));
        let masked = expr(
            73,
            Op::Binary(
                BinaryOp::And,
                Box::new(asserted.clone()),
                Box::new(rhs.clone()),
            ),
        );
        let tree = mux(x, asserted, masked);
        let mut bind = Binder {
            signals: &[],
            steps: &mut Vec::new(),
        };
        bind.wide(target, 0, &tree, 0).unwrap();
        let mut image = [0; 3];
        assert!(evaluate(bind.steps, &mut image, &mut [ZERO; Binder::DEPTH * 2]).is_none());
        let all = (1u128 << 73) - 1;
        let bytes = memory_bytes(&mut image);
        assert_eq!(&bytes[..10], &all.to_le_bytes()[..10]);
        assert_eq!(&bytes[10..20], &(all ^ value).to_le_bytes()[..10]);
        bind.steps.clear();
        let carry = expr(
            73,
            Op::Binary(BinaryOp::Add, Box::new(rhs.clone()), Box::new(rhs)),
        );
        assert!(bind.wide(target, 0, &carry, 0).is_none());
        let invalid = mux(bit(1), tree, expr(73, Op::Error("unused")));
        assert!(bind.wide(target, 0, &invalid, 0).is_none());
    }

    #[test]
    fn bound_reduction_combines_known_and_unknown_lanes() {
        for width in [65usize, 127, 128, 129, 144, 1024] {
            let signal = SignalSlot {
                offset: 1,
                width,
                is_4state: true,
                array_layout: None,
            };
            let len = width.div_ceil(8);
            let mut image = [0; 34];
            let top = BigUint::from(1u8) << (width - 1);
            let mid = BigUint::from(1u8) << 63usize;
            let ones = low_mask(width);
            for op in [UnaryOp::And, UnaryOp::Or, UnaryOp::Xor] {
                let mut steps = Vec::new();
                Binder {
                    signals: &[signal],
                    steps: &mut steps,
                }
                .expr(
                    &expr(1, Op::Unary(op, Box::new(expr(width, Op::Read(0))))),
                    0,
                )
                .unwrap();
                for data in [&BigUint::default(), &top, &mid, &ones, &(&ones ^ &mid)] {
                    for mask in [&BigUint::default(), &top, &mid, &(&top | &mid)] {
                        let bytes = memory_bytes(&mut image);
                        for (at, plane) in [(1, data), (1 + len, mask)] {
                            let input = plane.to_bytes_le();
                            bytes[at..at + len].fill(0);
                            bytes[at..at + input.len()].copy_from_slice(&input);
                        }
                        let (bits, x) =
                            evaluate(&steps, &mut image, &mut [ZERO; Binder::DEPTH * 2]).unwrap();
                        let input = SIRValue::new_four_state(data.clone(), mask.clone());
                        let expected =
                            crate::interpreter::alu_unary(&op, &input, width, false, 1).unwrap();
                        assert_eq!(
                            SIRValue::new_four_state(bits, x),
                            expected,
                            "{op:?} {width} {data} {mask}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn bound_reduction_selects_overlapping_members_and_checks_skipped_operands() {
        let mut bind = Binder {
            signals: &[],
            steps: &mut Vec::new(),
        };
        let data = 0x1_8000_0000_0012_3456u128;
        let mask = 0x1_0000_0000_0000_0080u128;
        let member = expr(65, Op::Const(data.into(), mask.into()));
        let pair = expr(66, Op::Concat(vec![member, bit(0)]));
        let inverted = expr(66, Op::Unary(UnaryOp::BitNot, Box::new(pair)));
        for (lsb, width) in [(0, 64), (61, 5), (64, 2)] {
            bind.steps.clear();
            bind.lane(&inverted, lsb, width, 0).unwrap();
            let select = |n: u128| (n >> lsb) as u64 & narrow_mask(width);
            assert_eq!(
                evaluate(bind.steps, &mut [], &mut [ZERO; Binder::DEPTH * 2]),
                Some((select(!(data << 1) | (mask << 1)), select(mask << 1)))
            );
        }
        let error = expr(65, Op::Concat(vec![expr(64, Op::Error("skipped")), bit(0)]));
        assert!(bind.lane(&error, 0, 1, 0).is_none());
    }

    #[test]
    fn bound_reduction_limits_replicated_mux_tests() {
        let mut bind = Binder {
            signals: &[],
            steps: &mut Vec::new(),
        };
        let empty = expr(1024, Op::Const(0u8.into(), 0u8.into()));
        let mut condition = bit(1);
        for _ in 0..8 {
            condition = expr(
                1,
                Op::Unary(
                    UnaryOp::Or,
                    Box::new(mux(condition, empty.clone(), empty.clone())),
                ),
            );
        }
        assert!(bind.expr(&condition, 0).is_none());
        assert!(bind.steps.len() < 2048);
    }

    #[test]
    fn bound_assignment_checks_untaken_arms_and_limits_saved_operands() {
        let mut steps = Vec::new();
        let mut bind = Binder {
            signals: &[],
            steps: &mut steps,
        };
        let error = expr(1, Op::Error("untaken"));
        assert!(bind.expr(&mux(bit(1), bit(1), error.clone()), 0).is_none());
        let short = expr(
            1,
            Op::Binary(BinaryOp::LogicAnd, Box::new(bit(0)), Box::new(error)),
        );
        assert!(bind.expr(&short, 0).is_none());
        bind.steps.clear();
        let mut tree = bit(1);
        for _ in 1..Binder::DEPTH {
            tree = mux(bit(0), bit(0), tree);
        }
        bind.expr(&tree, 0).unwrap();
        assert_eq!(
            evaluate(bind.steps, &mut [], &mut [ZERO; Binder::DEPTH * 2]).unwrap(),
            ONE
        );
        assert!(bind.expr(&mux(bit(0), bit(0), tree), 0).is_none());
    }
}
