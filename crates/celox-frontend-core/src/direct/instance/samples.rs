//! A full-width event expression normally has a continuous result and
//! an extra assignment on every arm. Its operand can supply both values
//! when it is a private wire written only by one earlier driver.
use super::*;
use celox_design::{CounterKind, DomainKind, ValueKind};

fn plain_wait(p: &Process) -> bool {
    if !p.repeats
        || p.waits.len() != 1
        || p.kind != ProcessKind::Regular
        || p.assertion
        || p.frame.is_some()
        || p.deadline.is_some()
        || p.program.is_some()
    {
        return false;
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
}

impl Plan {
    // Called with the combinational body detached. Temporarily separate
    // plain event loops so their reads can coexist with the chosen driver.
    // All other observers and writers, including clocked code, private call
    // storage, and host or frame references, pin the entire signal.
    pub(super) fn forward_wait_samples(&mut self, body: &mut [Stmt]) -> Vec<(usize, usize)> {
        let mut waits = Vec::new();
        for (id, p) in self.processes.iter_mut().enumerate() {
            if plain_wait(p) {
                waits.push((
                    id,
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
        for (_, actions, _) in &mut waits {
            for action in actions {
                match action {
                    Action::Sample(slot, e) => {
                        if std::mem::replace(&mut access[*slot].sampled, true) {
                            mark.index(*slot);
                        }
                        e.relocate(&mut mark);
                    }
                    Action::Assign(slot, e) => {
                        mark.index(*slot);
                        e.relocate(&mut mark);
                    }
                    Action::Execute(stmt) => stmt.relocate(&mut mark),
                    Action::IfFalse(e, _) => e.relocate(&mut mark),
                    Action::Wait(_) | Action::Jump(_) => {}
                    _ => unreachable!(),
                }
            }
        }

        for (id, _, sites) in &waits {
            for (ordinal, &(slot, kind)) in sites[0].iter().enumerate() {
                if access[slot].sampled
                    && (kind != CounterKind::Changes
                        || access[slot].waiter.replace((*id, ordinal)).is_some())
                {
                    mark.index(slot);
                }
            }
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
        for (id, mut actions, mut sites) in waits {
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
                Action::IfFalse(_, target) | Action::Jump(target) => {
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
