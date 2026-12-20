//! A full-width event expression normally has a continuous result and
//! an extra assignment on every arm. Its operand can supply both values
//! when it is a private wire written only by one earlier driver.
//! Adjacent edge-triggered assignments can also share a private sample
//! and its wait while keeping nonblocking updates in issue order.
use super::*;
use celox_design::{CounterKind, DomainKind, ValueKind};

fn regular_wait(p: &Process) -> bool {
    p.waits.len() == 1
        && p.kind == ProcessKind::Regular
        && !p.assertion
        && p.frame.is_none()
        && p.deadline.is_none()
        && p.program.is_none()
}

// A level-sensitive list in a two-state run yields once at time zero.
// The body then runs before every sample. Removing a trailing sample
// leaves earlier branch targets intact only if no branch can skip it.
fn delayed_wait(actions: &[Action]) -> bool {
    let [Action::Delay(0), run @ .., Action::Wait(0), Action::Jump(1)] = actions else {
        return false;
    };
    let Some(n) = run.iter().position(|a| matches!(a, Action::Sample(..))) else {
        return false;
    };
    let (body, samples) = run.split_at(n);
    samples.iter().all(|a| matches!(a, Action::Sample(..)))
        && body.iter().enumerate().all(|(index, a)| match a {
            Action::Jump(to) | Action::IfFalse(_, to) => *to > index + 1 && *to <= n + 1,
            Action::Assign(..) | Action::Execute(..) => true,
            _ => false,
        })
}

fn plain_wait(p: &Process) -> bool {
    if !p.repeats {
        return delayed_wait(&p.actions);
    }
    let samples = p
        .actions
        .iter()
        .take_while(|a| matches!(a, Action::Sample(..)))
        .count();
    samples != 0
        && matches!(p.actions.get(samples), Some(Action::Wait(0)))
        && p.actions[samples + 1..].iter().all(|a| match a {
            Action::IfFalse(_, target) | Action::Jump(target) => *target > samples,
            Action::Assign(..) | Action::Execute(..) => true,
            _ => false,
        })
}

// A fixed select of a packed vector, such as a generated clock bit.
#[derive(Clone, Copy, PartialEq, Eq)]
struct SelectedBit {
    source: usize,
    offset: usize,
}

fn selected_bit(e: &Expr, vars: &[VariableInfo]) -> Option<SelectedBit> {
    let Op::Select(a, offset) = &e.op else {
        return None;
    };
    let Op::Read(source) = a.op else {
        return None;
    };
    let v = &vars[source];
    (e.width == 1
        && *offset < a.width
        && a.width == v.width
        && v.array_dims.is_empty()
        && v.value_kind == ValueKind::Bits)
        .then_some(SelectedBit {
            source,
            offset: *offset,
        })
}

// Only forward branches and nonblocking assignments may follow the
// wait. Each RHS is sampled now and the update is published later.
fn sampled_edge(p: &Process, vars: &[VariableInfo]) -> Option<SelectedBit> {
    let [Action::Sample(i, e), Action::Wait(0), body @ ..] = &p.actions[..] else {
        return None;
    };
    let &(slot, CounterKind::Rises | CounterKind::Falls) = p.waits[0].first()? else {
        return None;
    };
    if !p.repeats || p.sv_index.is_none() || slot != *i || vars[slot].width != 1 {
        return None;
    }
    let mut writes = false;
    for (pc, a) in body.iter().enumerate() {
        let forward = |to: usize| to > pc + 2 && to <= p.actions.len();
        match a {
            Action::Nonblocking(_, Sample::Fixed(_), _, rhs, Sample::Fixed(0), None, false)
                if pure_sample(rhs) =>
            {
                writes = true
            }
            Action::IfFalse(cond, to) if forward(*to) && pure_sample(cond) => {}
            Action::Jump(to) if forward(*to) => {}
            _ => return None,
        }
    }
    if !writes {
        return None;
    }
    selected_bit(e, vars)
}

struct EdgeGroup {
    first: usize,
    last: usize,
    driver: usize,
    bit: SelectedBit,
}

impl EdgeGroup {
    // Two continuous samples must also agree between arms. Bound the
    // search and reject any intervening write or call that could change
    // the selected vector during a pass.
    fn stable_through(&self, driver: usize, body: &[Stmt]) -> bool {
        let lo = self.driver.min(driver);
        let hi = self.driver.max(driver);
        lo < hi
            && hi - lo <= 64
            && body[lo + 1..hi].iter().all(|stmt| {
                matches!(stmt, Stmt::Assign(slot, e) if *slot != self.bit.source && pure_sample(e))
            })
    }
}

// The private samples are equal both on entry and on each settle.
// Keep the first sample and wait at their original position, including
// at time zero. Branches to the original end now enter the next body.
fn join(
    first: &mut Process,
    next: &Process,
    actions: &mut Vec<Action>,
    terms: &[(usize, CounterKind)],
) -> bool {
    // Bound the combined code size and stay within a 64-site mask.
    if first.actions.len() + actions.len() > 64
        || first.origin.scope != next.origin.scope
        || first.waits[0][0].1 != terms[0].1
        || first.waits[0][1..] != terms[1..]
    {
        return false;
    }
    let shift = first.actions.len() - 2;
    for mut action in std::mem::take(actions).into_iter().skip(2) {
        if let Action::IfFalse(_, to) | Action::Jump(to) = &mut action {
            *to += shift;
        }
        first.actions.push(action);
    }
    true
}

fn identity(e: &Expr, variables: &[VariableInfo]) -> Option<usize> {
    let value = match &e.op {
        Op::Select(base, 0) if base.width == e.width => base.as_ref(),
        _ => e,
    };
    let Op::Read(source) = value.op else {
        return None;
    };
    (variables[source].width == e.width).then_some(source)
}

#[derive(Default, Clone)]
struct Access {
    driver: Option<usize>,
    waiter: Option<(usize, usize)>,
    sampled: bool,
    initialized: bool,
}

impl Plan {
    // Called with the combinational body detached. Temporarily separate
    // eligible event loops so their reads can coexist with the chosen driver.
    // All other observers and writers, including clocked code, private call
    // storage, and host or frame references, pin the entire signal.
    pub(super) fn forward_wait_samples(
        &mut self,
        body: &mut [Stmt],
        joined: &mut dyn FnMut(usize, usize),
    ) -> Vec<(usize, usize)> {
        let mut waits = Vec::new();
        for (id, p) in self.processes.iter_mut().enumerate() {
            if !regular_wait(p) {
                continue;
            }
            let edge = sampled_edge(p, &self.variables);
            if edge.is_some() || plain_wait(p) {
                waits.push((
                    id,
                    edge,
                    std::mem::take(&mut p.actions),
                    std::mem::take(&mut p.waits),
                ));
            }
        }
        if waits.is_empty() {
            return Vec::new();
        }
        let n = self.variables.len();
        let mut pinned = vec![false; n];
        let mut mark = Relocation {
            referenced: &mut pinned,
            ..Default::default()
        };
        self.relocate(&mut mark, 0, None);
        for (&a, &b) in self.aliases.iter().chain(&self.bindings) {
            mark.index(a);
            mark.index(b);
        }
        for &(slot, _, _) in &self.imports {
            mark.index(slot);
        }
        for group in &self.feedback {
            for stmt in &mut body[group.range.clone()] {
                stmt.relocate(&mut mark);
            }
        }
        let mut access = vec![Access::default(); n];
        let mut read = vec![false; n];
        mark.reads = &mut read;
        for (i, stmt) in body.iter_mut().enumerate() {
            if let Stmt::Assign(slot, expr) = stmt {
                if access[*slot].driver.replace(i).is_some() {
                    mark.index(*slot);
                }
                expr.relocate(&mut mark);
            } else {
                stmt.relocate(&mut mark);
            }
        }
        for (_, _, actions, _) in &mut waits {
            for action in actions {
                match action {
                    Action::Sample(slot, e) => {
                        if std::mem::replace(&mut access[*slot].sampled, true) {
                            mark.index(*slot);
                        }
                        e.relocate(&mut mark);
                    }
                    // An edge candidate has only fixed, zero-delay sites.
                    Action::Assign(slot, e) | Action::Nonblocking(slot, _, _, e, _, _, _) => {
                        mark.index(*slot);
                        e.relocate(&mut mark);
                    }
                    Action::Execute(stmt) | Action::ForceStore(stmt) => stmt.relocate(&mut mark),
                    Action::IfFalse(e, _) => e.relocate(&mut mark),
                    Action::Delay(0) | Action::Wait(_) | Action::Jump(_) => {}
                    _ => unreachable!(),
                }
            }
        }

        for (id, edge, _, sites) in &waits {
            for (ordinal, &(slot, kind)) in sites[0].iter().enumerate() {
                let first_edge = ordinal == 0 && edge.is_some();
                if access[slot].sampled
                    && ((!first_edge && kind != CounterKind::Changes)
                        || access[slot].waiter.replace((*id, ordinal)).is_some())
                {
                    mark.index(slot);
                }
            }
        }
        // Hidden event copies in initial state can start at different levels.
        for init in &self.initial {
            access[init.address].initialized = true;
        }
        let variables = &self.variables;
        let top = self.instances[0].first;
        let private = |slot: usize| {
            let v = &variables[slot];
            slot >= top
                && !pinned[slot]
                && v.kind == DomainKind::Other
                && v.value_kind == ValueKind::Bits
                && v.is_4state
                && v.width > 0
                && v.array_dims.is_empty()
        };
        let mut forwarded = Vec::new();
        let mut previous: Option<EdgeGroup> = None;
        for (id, edge, mut actions, mut sites) in waits {
            if let Some(bit) = edge {
                let slot = sites[0][0].0;
                if private(slot)
                    && !access[slot].initialized
                    && !read[slot]
                    && access[slot].waiter == Some((id, 0))
                    && let Some(driver) = access[slot].driver
                    && let Stmt::Assign(_, rhs) = &body[driver]
                    && selected_bit(rhs, variables) == Some(bit)
                {
                    let (before, tail) = self.processes.split_at_mut(id);
                    if let Some(group) = &mut previous
                        && group.last + 1 == id
                        && group.bit == bit
                        && group.stable_through(driver, body)
                        && join(&mut before[group.first], &tail[0], &mut actions, &sites[0])
                    {
                        // Keep all process indices stable, including the
                        // first process of any subsequent program.
                        joined(id, group.first);
                        tail[0].repeats = false;
                        group.last = id;
                        continue;
                    }
                    previous = Some(EdgeGroup {
                        first: id,
                        last: id,
                        driver,
                        bit,
                    });
                }
                self.processes[id].actions = actions;
                self.processes[id].waits = sites;
                continue;
            }

            // Only leading samples shift the body. A delayed loop ends
            // with a jump back to instruction one, before all its samples.
            let leading = self.processes[id].repeats;
            let mut removed = 0;
            actions.retain_mut(|a| match a {
                Action::Sample(slot, e) => {
                    // At each arm the sample reads the operand directly.
                    // Between arms, both change on the same pass and can
                    // only be observed after both assignments have run.
                    let i = *slot;
                    if private(i)
                        && !read[i]
                        && variables[i].width == e.width
                        && let Some((owner, ordinal)) = access[i].waiter
                        && owner == id
                        && let Some(j) = identity(e, variables)
                        && private(j)
                        && !access[j].sampled
                        && let Some(copy) = access[i].driver
                        && access[j].driver.is_some_and(|driver| driver < copy)
                        && let Stmt::Assign(_, rhs) = &body[copy]
                        && identity(rhs, variables) == Some(j)
                    {
                        sites[0][ordinal].0 = j;
                        forwarded.push((i, j));
                        removed += 1;
                        return false;
                    }
                    true
                }
                Action::IfFalse(_, target) | Action::Jump(target) if leading => {
                    *target -= removed;
                    true
                }
                _ => true,
            });
            self.processes[id].actions = actions;
            self.processes[id].waits = sites;
        }
        forwarded
    }
}
