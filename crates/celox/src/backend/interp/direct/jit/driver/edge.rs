//! Compile sampling and publication from the same ordered clocked body.
//! The sample entry captures guards as well as right-hand sides. A different
//! process can change any of the inputs before the publication entry runs.
use super::*;

mod lane;
mod memory;

pub(in crate::backend::interp::direct::jit) fn compile(
    signals: &[SignalSlot],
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
    signals: &'a [SignalSlot],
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
            four_state: self.layout.four_state,
            signals: self.signals,
            ops: Vec::with_capacity(12),
        };
        ops.expression(e, 0)?;
        Some(ops.ops)
    }

    // Match updates::edge_operands. The slot follows the image mode,
    // independent of the declared destination type. Within a four-state
    // image, conversion to bit still happens at publication.
    fn slot(&mut self, e: &Expr) -> Option<usize> {
        let addr = self.slots.next()?;
        if self.layout.widths.get(addr) != Some(&e.width)
            || self.layout.is_4states.get(addr) != Some(&self.layout.four_state)
            || self.layout.unpacked_arrays.contains_key(addr)
        {
            return None;
        }
        self.layout.offsets.get(addr).copied()
    }

    fn sample_to(&mut self, e: &Expr) -> Option<usize> {
        let offset = self.slot(e)?;
        self.sample_into(e, offset)?;
        Some(offset)
    }

    fn sample_into(&mut self, e: &Expr, offset: usize) -> Option<()> {
        if let Some(read) = self.read_element(e, offset) {
            self.steps[0].push(read);
            return Some(());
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
                four_state: self.layout.four_state,
                changes: None,
                rises: None,
                falls: None,
            },
        ));
        Some(())
    }

    fn sample(&mut self, e: &Expr) -> Option<Vec<Emit>> {
        // A literal has the same value on every pending edge. Emit it at
        // publication, consuming its slot to keep later operands aligned.
        // Keep the first write when needed to anchor an all-literal block.
        if !self.steps[0].is_empty() && matches!(e.op, Op::Const(..)) {
            self.slot(e)?;
            return self.expression(e);
        }
        let offset = self.sample_to(e)?;
        let width = u8::try_from(e.width).ok().filter(|&w| w <= 64)?;
        self.captured(offset, width)
    }

    fn captured(&self, offset: usize, width: u8) -> Option<Vec<Emit>> {
        let plane = if self.layout.four_state {
            i32::from(width.div_ceil(8))
        } else {
            0
        };
        Some(vec![
            Emit::Read(offset.try_into().ok()?, plane, 0),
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

    // One complete, deferred assignment. A partial store must still
    // read the other bits at publication, after any intervening writes.
    fn complete<'a>(&self, arm: &'a [Stmt]) -> Option<(usize, &'a Expr)> {
        let (i, rhs) = match arm {
            [Stmt::Assign(i, rhs)] => (*i, rhs),
            [Stmt::Store(i, pos, width, rhs)]
                if *width == rhs.width
                    && pos.width != 0
                    && matches!(&pos.op, Op::Const(n, m) if n.is_zero() && m.is_zero()) =>
            {
                (*i, rhs)
            }
            _ => return None,
        };
        (self.signals[i].width == rhs.width && (1..=64).contains(&rhs.width)).then_some((i, rhs))
    }

    // When every arm writes the same destination, select the value
    // once, in the sampler. Only that arm may evaluate its RHS. The
    // publisher needs neither the guards nor a copy of the branch tree.
    fn choice<'a>(
        &mut self,
        mut cond: &'a Expr,
        mut yes: &'a [Stmt],
        mut no: &'a [Stmt],
    ) -> Option<bool> {
        let Some((target, _)) = self.complete(yes) else {
            return Some(false);
        };
        let Some(out) = destination(self.signals, target, self.observer, self.layout.four_state)
        else {
            return Some(false);
        };
        // Check the entire chain before advancing the shared slot cursor.
        let mut arms = Vec::new();
        let last = loop {
            let Some((i, rhs)) = self.complete(yes) else {
                return Some(false);
            };
            if i != target || arms.len() >= 32 {
                return Some(false);
            }
            let Some(test) = self.expression(cond) else {
                return Some(false);
            };
            arms.push((cond, test, rhs));
            if let [Stmt::If(next, arm, rest)] = no {
                cond = next;
                yes = arm;
                no = rest;
            } else {
                let Some((j, rhs)) = self.complete(no) else {
                    return Some(false);
                };
                if j != target {
                    return Some(false);
                }
                break rhs;
            }
        };

        // Consume the normal layout for saved and queued edges. Both
        // halves agree to use the first value slot regardless of the arm.
        let mut result = None;
        let mut exits = Vec::with_capacity(arms.len());
        for (guard, test, value) in arms {
            self.slot(guard)?;
            let slot = self.slot(value)?;
            let begin = self.steps[0].len();
            self.steps[0].push(Step::Unless(test, 0));
            self.sample_into(value, *result.get_or_insert(slot))?;
            exits.push(self.steps[0].len());
            self.steps[0].push(Step::Jump(0));
            let end = self.steps[0].len();
            let Step::Unless(_, to) = &mut self.steps[0][begin] else {
                unreachable!()
            };
            *to = end;
        }
        self.slot(last)?;
        let slot = result?;
        self.sample_into(last, slot)?;
        for exit in exits {
            self.steps[0][exit] = Step::Jump(self.steps[0].len());
        }
        self.steps[1].push(Step::Write(self.captured(slot, out.width)?, out));
        Some(true)
    }

    fn branch<'a>(
        &mut self,
        mut cond: &'a Expr,
        mut yes: &'a [Stmt],
        mut no: &'a [Stmt],
        depth: usize,
        parallel: bool,
    ) -> Option<()> {
        if self.choice(cond, yes, no)? {
            return Some(());
        }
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
                        self.steps[1].push(slice(
                            self.signals,
                            self.observer,
                            *i,
                            pos,
                            *w,
                            value,
                            self.layout.four_state,
                        )?);
                    }
                    continue;
                }
                _ => return None,
            };
            let out = destination(self.signals, i, self.observer, self.layout.four_state)?;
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
