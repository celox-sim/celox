//! Check clocked ownership per bit. Multiple statements in the same process
//! can update the same bits. Distinct processes must own disjoint ranges.

use super::{BigUint, HashMap, Stmt};

pub(super) struct Writers {
    owners: Vec<Option<usize>>,
    // Shared blocking variables are updated in process order, before
    // any queued nonblocking store becomes visible.
    active: HashMap<usize, usize>,
    // Only partial writes need bit sets. Track this process separately so
    // writing a lane twice in a conditional is permitted.
    parts: HashMap<usize, (BigUint, BigUint)>,
}

impl Writers {
    pub(super) fn new(count: usize) -> Self {
        Self {
            owners: vec![None; count],
            active: Default::default(),
            parts: HashMap::default(),
        }
    }

    pub(super) fn contains(&self, signal: usize) -> bool {
        self.owners[signal].is_some() || self.active.contains_key(&signal)
    }

    pub(super) fn add(
        &mut self,
        process: usize,
        body: &[Stmt],
        comb: &[Option<usize>],
        comb_body: &[Stmt],
        variables: &[super::VariableInfo],
    ) -> Option<()> {
        for stmt in body {
            let signal = match stmt {
                Stmt::Assign(i, _) | Stmt::Store(i, ..) => *i,
                Stmt::Named(_, _, body)
                | Stmt::RandomStream { body, .. }
                | Stmt::Block(body)
                | Stmt::Parallel(body)
                | Stmt::Call(body)
                | Stmt::OnChange(_, body, _) => {
                    self.add(process, body, comb, comb_body, variables)?;
                    continue;
                }
                Stmt::If(_, yes, no)
                | Stmt::Loop {
                    body: yes,
                    step: no,
                    ..
                } => {
                    self.add(process, yes, comb, comb_body, variables)?;
                    self.add(process, no, comb, comb_body, variables)?;
                    continue;
                }
                Stmt::For(spec) => {
                    self.add(process, &spec.body, comb, comb_body, variables)?;
                    continue;
                }
                Stmt::Active(store) => {
                    let mut conflict = false;
                    store.visit(&mut |_| {}, &mut |i| {
                        conflict |= comb[i].is_some()
                            || self.owners[i].is_some_and(|owner| owner != process);
                        self.active
                            .entry(i)
                            .and_modify(|owner| {
                                if *owner != process {
                                    *owner = usize::MAX
                                }
                            })
                            .or_insert(process);
                    });
                    if conflict {
                        return None;
                    }
                    continue;
                }
                // Plain blocking stores are frame-local.
                Stmt::Continue
                | Stmt::Disable(_)
                | Stmt::Eval(_)
                | Stmt::Blocking(_)
                | Stmt::Break
                | Stmt::Emit(..) => continue,
            };
            if comb[signal].is_some() && !matches!(stmt, Stmt::Store(..))
                || self
                    .active
                    .get(&signal)
                    .is_some_and(|&owner| owner != process)
            {
                return None;
            }
            let previous = self.owners[signal].replace(process);
            if let Stmt::Store(_, offset, width, _) = stmt
                && let Some((start, len)) = offset.store_range(*width)
                && start
                    .checked_add(len)
                    .is_some_and(|end| end <= variables[signal].width)
            {
                if previous.is_none() {
                    self.parts.insert(signal, Default::default());
                }
                if let Some((earlier, current)) = self.parts.get_mut(&signal) {
                    if previous != Some(process) {
                        *earlier |= std::mem::take(current);
                    }
                    let bits = ((BigUint::from(1u8) << len) - 1u8) << start;
                    if let Some(d) = comb[signal]
                        && !super::wiring::written_mask(&comb_body[d], variables, signal)
                            .is_some_and(|mask| (mask & &bits).bits() == 0)
                    {
                        return None;
                    }
                    if (&*earlier & &bits).bits() > 0 {
                        return None;
                    }
                    *current |= bits;
                    continue;
                }
            }
            if comb[signal].is_some() {
                return None;
            }
            // A dynamic or whole-variable write may overlap every lane.
            if previous.is_some_and(|i| i != process)
                || self
                    .parts
                    .remove(&signal)
                    .is_some_and(|(earlier, _)| earlier.bits() != 0)
            {
                return None;
            }
        }
        Some(())
    }
}
