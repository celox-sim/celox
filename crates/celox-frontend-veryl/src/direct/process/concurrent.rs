//! All initial blocks in a module share the same clock generators. Resume
//! ready blocks in declaration order, apply simultaneous transitions together,
//! then sleep until the earliest generator reaches its next transition.
use super::*;
use std::collections::BTreeMap;

struct Clock {
    period: u64,
    delay: usize,
    counters: Vec<usize>,
}

struct Wait {
    resume: usize,
    ready: Expr,
    release: Option<Action>,
}

pub(super) struct Concurrent {
    step: usize,
    clocks: BTreeMap<usize, Clock>,
    waits: Vec<Wait>,
}

fn read(slot: usize) -> Expr {
    Expr {
        width: 64,
        signed: false,
        op: Op::Read(slot),
    }
}

fn zero(slot: usize) -> Expr {
    unary(UnaryOp::LogicNot, read(slot), false)
}

impl Builder<'_> {
    pub(super) fn concurrent_block(&mut self, body: &[Statement]) -> Option<()> {
        let schedule = self.concurrent.as_ref()?;
        let first = schedule.waits.len();
        let start = self.actions.len();
        // The first pass starts every block. Subsequent passes enter only
        // the continuation of a wait whose last cycle has ended.
        self.actions.extend([
            Action::IfFalse(read(schedule.step), start + 2),
            Action::Jump(0),
        ]);
        self.body(body)?;
        let done = self.actions.len();
        self.actions.push(Action::Jump(0));
        self.actions[start + 1] = Action::Jump(self.actions.len());
        let waits = &self.concurrent.as_ref()?.waits[first..];
        for wait in waits {
            self.actions.extend([
                Action::IfFalse(wait.ready.clone(), self.actions.len() + 2),
                Action::Jump(wait.resume),
            ]);
        }
        let end = self.actions.len();
        self.actions[done] = Action::Jump(end);
        for wait in waits {
            self.actions[wait.resume - 1] = Action::Jump(end);
        }
        Some(())
    }

    pub(super) fn concurrent_wait(
        &mut self,
        signal: usize,
        period: u64,
        cycles: u64,
        release: Option<Action>,
    ) -> Option<()> {
        let counter = self.slot()?;
        let mut schedule = self.concurrent.take()?;
        let clock = match schedule.clocks.entry(signal) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => entry.insert(Clock {
                period,
                delay: self.slot()?,
                counters: Vec::new(),
            }),
        };
        clock.counters.push(counter);
        // Zero is inactive, one counts the final low phase. A new waiter
        // never counts a rising edge which already occurred.
        self.actions.extend([
            Action::Assign(counter, literal(cycles.checked_add(1)?, 64)),
            Action::Jump(0),
        ]);
        let idle = binary(
            BinaryOp::LogicAnd,
            zero(clock.delay),
            unary(UnaryOp::LogicNot, self.adapter.read(signal), false),
            1,
        );
        let last = binary(BinaryOp::Eq, read(counter), literal(1, 64), 1);
        schedule.waits.push(Wait {
            resume: self.actions.len(),
            ready: binary(BinaryOp::LogicAnd, idle, last, 1),
            release,
        });
        self.actions.push(Action::Assign(counter, literal(0, 64)));
        self.concurrent = Some(schedule);
        Some(())
    }
}

impl Concurrent {
    pub(super) fn new(step: usize) -> Self {
        Self {
            step,
            clocks: BTreeMap::new(),
            waits: Vec::new(),
        }
    }

    pub(super) fn finish(self, actions: &mut Vec<Action>) {
        let step = self.step;
        actions.push(Action::Assign(step, literal(0, 64)));
        for (&signal, clock) in &self.clocks {
            let delay = clock.delay;
            // A positive phase delay leaves this generator undisturbed,
            // even when another initial block starts waiting on it.
            let skip = actions.len();
            actions.push(Action::Jump(0));
            let high = Expr {
                width: 1,
                signed: false,
                op: Op::Read(signal),
            };
            let rising = clock
                .counters
                .iter()
                .map(|&counter| {
                    Stmt::If(
                        read(counter),
                        vec![
                            Stmt::Assign(
                                counter,
                                binary(BinaryOp::Sub, read(counter), literal(1, 64), 64),
                            ),
                            Stmt::Assign(signal, literal(1, 1)),
                            Stmt::Assign(delay, literal(clock.period.div_ceil(2), 64)),
                        ],
                        vec![],
                    )
                })
                .collect();
            actions.push(Action::Execute(Stmt::If(
                high,
                vec![
                    Stmt::Assign(signal, literal(0, 1)),
                    Stmt::Assign(delay, literal(clock.period / 2, 64)),
                ],
                rising,
            )));
            actions[skip] = Action::IfFalse(zero(delay), actions.len());
            // Find the shortest positive time to an edge or cycle boundary.
            let sooner = binary(BinaryOp::LtU, read(delay), read(step), 1);
            let minimum = binary(BinaryOp::LogicOr, zero(step), sooner, 1);
            actions.push(Action::Execute(Stmt::If(
                binary(BinaryOp::LogicAnd, read(delay), minimum, 1),
                vec![Stmt::Assign(step, read(delay))],
                vec![],
            )));
        }
        let done = actions.len();
        actions.extend([Action::Jump(0), Action::Pause(read(step), true)]);
        for clock in self.clocks.values() {
            let delay = clock.delay;
            actions.push(Action::Execute(Stmt::If(
                read(delay),
                vec![Stmt::Assign(
                    delay,
                    binary(BinaryOp::Sub, read(delay), read(step), 64),
                )],
                vec![],
            )));
        }
        for wait in self.waits {
            if let Some(release) = wait.release {
                actions.extend([Action::IfFalse(wait.ready, actions.len() + 2), release]);
            }
        }
        actions.push(Action::Jump(0));
        actions[done] = Action::IfFalse(read(step), actions.len());
    }
}
