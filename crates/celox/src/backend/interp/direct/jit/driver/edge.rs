//! Compile sampling and publication from the same ordered clocked body.
//! The sample entry captures guards as well as right-hand sides. A different
//! process can change any of the inputs before the publication entry runs.
use super::*;

mod lane;
mod memory;

pub(in crate::backend::interp::direct::jit) fn compile(
    signals: &[SignalRef],
    observer: &Observer,
    body: &[Stmt],
    masks: &[usize],
    slots: &[AbsoluteAddr],
    layout: &MemoryLayout,
    size: usize,
) -> Option<[HotspotCode; 2]> {
    if slots.is_empty() || slots.len() > 16_384 {
        return None;
    }
    let mut pair = Pair {
        signals,
        observer,
        slots: slots.iter(),
        layout,
        steps: [Vec::new(), Vec::new()],
    };

    // Cut only between complete top-level groups. A mask word and all
    // of its forward branches must stay within a single mapping. Sample
    // slots span mappings, and the scheduler still publishes the two
    // phases as one pair.
    let words = body.chunks(comb_cache::GROUP * 64);
    if !masks.is_empty() && masks.len() != words.len() {
        return None;
    }
    let mut blocks = Vec::new();
    for (i, word) in words.enumerate() {
        // The dispatcher already skipped a fully idle edge. A body
        // consisting of just one group has no additional mask to test.
        if body.len() > comb_cache::GROUP
            && let Some(&offset) = masks.get(i)
        {
            let offset = i32::try_from(offset).ok()?;
            let first = pair.guard(vec![Emit::Read(offset, 0, 0)]);
            for (bit, group) in word.chunks(comb_cache::GROUP).enumerate() {
                let start = pair.guard(vec![Emit::Read(offset, 0, bit as u8), Emit::Truncate(1)]);
                pair.group(group)?;
                pair.close_guard(start);
            }
            pair.close_guard(first);
        } else {
            pair.group(word)?;
        }
        // Bound the total work on first use, in addition to the
        // emitter's instruction and image checks for each mapping.
        if pair.steps.iter().any(|v| v.len() >= 3072) {
            blocks.push(std::mem::take(&mut pair.steps));
            if blocks.len() > 8 {
                return None;
            }
        }
    }
    if pair.slots.next().is_some() {
        return None;
    }
    if pair.steps.iter().any(|v| !v.is_empty()) {
        blocks.push(pair.steps);
    }
    if blocks.len() > 8 {
        return None;
    }
    let emit = |phase: usize| {
        HotspotCode::scalar_blocks(blocks.iter().map(|block| block[phase].as_slice()), size)
    };
    Some([emit(0)?, emit(1)?])
}

struct Pair<'a> {
    signals: &'a [SignalRef],
    observer: &'a Observer,
    slots: std::slice::Iter<'a, AbsoluteAddr>,
    layout: &'a MemoryLayout,
    steps: [Vec<Step>; 2],
}

// The truth values of !b and ~b agree for a one-bit input, including X/Z.
fn guard_input(e: &Expr) -> Option<(usize, bool)> {
    if e.width != 1 {
        return None;
    }
    let (read, invert) = match &e.op {
        Op::Unary(UnaryOp::LogicNot | UnaryOp::BitNot, a) if a.width == 1 => (a.as_ref(), true),
        _ => (e, false),
    };
    let Op::Read(i) = read.op else { return None };
    Some((i, invert))
}

impl Pair<'_> {
    fn expression(&self, e: &Expr) -> Option<Vec<Emit>> {
        let mut ops = Expression {
            signals: self.signals,
            ops: Vec::with_capacity(12),
        };
        ops.expression(e, 0)?;
        Some(ops.ops)
    }

    // Match updates::edge_operands. Each private slot is four-state, even
    // for a two-state destination. Conversion happens at the actual write.
    fn slot(&mut self, e: &Expr) -> Option<usize> {
        let addr = self.slots.next()?;
        if self.layout.widths.get(addr) != Some(&e.width)
            || self.layout.is_4states.get(addr) != Some(&true)
            || self.layout.unpacked_arrays.contains_key(addr)
        {
            return None;
        }
        self.layout.offsets.get(addr).copied()
    }

    fn sample_to(&mut self, e: &Expr) -> Option<usize> {
        let offset = self.slot(e)?;
        if let Some(read) = self.read_element(e, offset) {
            self.steps[0].push(read);
            return Some(offset);
        }
        let ops = if let Some((read, select)) = self.selected_read(e, offset) {
            self.steps[0].push(read);
            select
        } else {
            self.expression(e)?
        };
        let width = u8::try_from(e.width).ok()?;
        self.steps[0].push(Step::Write(
            ops,
            Output {
                offset,
                width,
                four_state: true,
                changes: None,
                rises: None,
                falls: None,
            },
        ));
        Some(offset)
    }

    fn sample(&mut self, e: &Expr) -> Option<Vec<Emit>> {
        let offset = self.sample_to(e)?;
        let width = u8::try_from(e.width).ok().filter(|&w| w <= 64)?;
        Some(vec![
            Emit::Read(offset.try_into().ok()?, i32::from(width.div_ceil(8)), 0),
            Emit::Truncate(width),
        ])
    }

    fn guard(&mut self, test: Vec<Emit>) -> [usize; 2] {
        let begin = self.steps.each_ref().map(Vec::len);
        self.steps[0].push(Step::Unless(test.clone(), 0));
        self.steps[1].push(Step::Unless(test, 0));
        begin
    }

    fn close_guard(&mut self, begin: [usize; 2]) {
        for (block, from) in self.steps.iter_mut().zip(begin) {
            let to = block.len();
            let Step::Unless(_, target) = &mut block[from] else {
                unreachable!()
            };
            *target = to;
        }
    }

    // Adjacent flops often share the same reset. Only share guards
    // within one mask bit and when neither arm of the first statement
    // can update the input before the second test.
    fn group(&mut self, body: &[Stmt]) -> Option<()> {
        let [Stmt::If(first, a, b), Stmt::If(second, x, y)] = body else {
            return self.body(body, 0, false);
        };
        let mut skip = 0;
        if guard_input(first).is_none()
            || guard_input(first) != guard_input(second)
            || updates::operands(a, &mut |_| Some(())).is_none()
            || updates::operands(b, &mut |_| {
                skip += 1;
                Some(())
            })
            .is_none()
        {
            return self.body(body, 0, false);
        }
        let test = self.sample(first)?;
        let begin = self.guard(test);
        self.body(a, 1, false)?;

        // Layout stays in source order (first, a, b, second, x, y).
        // Emit both taken arms together, then the two untaken arms.
        let mut other = self.slots.clone();
        if skip != 0 {
            self.slots.nth(skip - 1)?;
        }
        self.slot(second)?;
        self.body(x, 1, false)?;
        if b.is_empty() && y.is_empty() {
            self.close_guard(begin);
            return Some(());
        }

        let exit = self.jump();
        self.close_guard(begin);
        std::mem::swap(&mut self.slots, &mut other);
        self.alternative(b)?;
        std::mem::swap(&mut self.slots, &mut other);
        self.alternative(y)?;
        self.close_jump(exit);
        Some(())
    }

    fn alternative(&mut self, body: &[Stmt]) -> Option<()> {
        if let [Stmt::If(test, yes, no)] = body {
            self.branch(test, yes, no, 0, false)
        } else {
            self.body(body, 1, false)
        }
    }

    fn jump(&mut self) -> [usize; 2] {
        let start = self.steps.each_ref().map(Vec::len);
        for block in &mut self.steps {
            block.push(Step::Jump(0));
        }
        start
    }

    fn close_jump(&mut self, exit: [usize; 2]) {
        for (block, from) in self.steps.iter_mut().zip(exit) {
            block[from] = Step::Jump(block.len());
        }
    }

    fn branch<'a>(
        &mut self,
        mut cond: &'a Expr,
        mut yes: &'a [Stmt],
        mut no: &'a [Stmt],
        depth: usize,
        parallel: bool,
    ) -> Option<()> {
        // A case is lowered to an if / else-if chain. Only nested bodies
        // need a deeper stack. Every taken arm jumps to the same end,
        // in both the sampler and the publisher.
        let mut exits = Vec::new();
        loop {
            let test = self.sample(cond)?;
            let begin = self.guard(test);
            self.body(yes, depth + 1, parallel)?;
            if no.is_empty() {
                self.close_guard(begin);
                break;
            }
            exits.push(self.jump());
            self.close_guard(begin);
            if let [Stmt::If(next, arm, rest)] = no {
                if self.steps.iter().any(|steps| steps.len() >= 8192) {
                    return None;
                }
                cond = next;
                yes = arm;
                no = rest;
            } else {
                self.body(no, depth + 1, parallel)?;
                break;
            }
        }
        for exit in exits {
            self.close_jump(exit);
        }
        Some(())
    }

    fn body(&mut self, body: &[Stmt], depth: usize, parallel: bool) -> Option<()> {
        if depth > 32 {
            return None;
        }
        for s in body {
            if self.steps.iter().any(|steps| steps.len() >= 8192) {
                return None;
            }
            let (i, rhs, active) = match s {
                Stmt::If(cond, yes, no) => {
                    self.branch(cond, yes, no, depth, parallel)?;
                    continue;
                }
                Stmt::Block(parts) | Stmt::Parallel(parts) => {
                    self.body(parts, depth + 1, parallel || matches!(s, Stmt::Parallel(_)))?;
                    continue;
                }
                Stmt::Active(inner) | Stmt::Blocking(inner) if !parallel => {
                    let Stmt::Assign(i, e) = &**inner else {
                        return None;
                    };
                    (*i, e, true)
                }
                Stmt::Assign(i, e) if e.width > 64 && e.width == self.signals[*i].width => {
                    self.transfer(*i, 0, e)?;
                    continue;
                }
                Stmt::Assign(i, e) => (*i, e, false),
                Stmt::Store(i, pos, w, e) if *w == e.width => {
                    let signal = self.signals[*i];
                    if !matches!(pos.op, Op::Const(..)) {
                        self.store_element(*i, pos, e)?;
                    } else if signal.width > 64 || signal.array_layout.is_some() {
                        let Op::Const(n, m) = &pos.op else {
                            return None;
                        };
                        if !m.is_zero()
                            || pos.width == 0
                            || pos.signed && n.bit(pos.width as u64 - 1)
                        {
                            return None;
                        }
                        self.transfer(*i, n.to_usize()?, e)?;
                    } else {
                        let value = self.sample(e)?;
                        self.steps[1].push(slice(self.signals, self.observer, *i, pos, *w, value)?);
                    }
                    continue;
                }
                _ => return None,
            };
            let out = destination(self.signals, i, self.observer)?;
            if usize::from(out.width) != rhs.width {
                return None;
            }
            if active {
                let ops = self.expression(rhs)?;
                self.steps[0].push(Step::Write(ops, out));
            } else {
                let value = self.sample(rhs)?;
                self.steps[1].push(Step::Write(value, out));
            }
        }
        Some(())
    }
}
