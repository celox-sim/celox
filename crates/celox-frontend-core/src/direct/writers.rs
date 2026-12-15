//! Check clocked ownership per bit. Multiple statements in the same process
//! can update the same bits. Distinct processes must own disjoint ranges.

use super::{BigUint, HashMap, Op, Stmt};

pub(super) struct Writers {
    owners: Vec<Option<usize>>,
    // Only partial writes need bit sets. Track this process separately so
    // writing a lane twice in a conditional is permitted.
    parts: HashMap<usize, (BigUint, BigUint)>,
}

impl Writers {
    pub(super) fn new(count: usize) -> Self {
        Self {
            owners: vec![None; count],
            parts: HashMap::default(),
        }
    }

    pub(super) fn contains(&self, signal: usize) -> bool {
        self.owners[signal].is_some()
    }

    pub(super) fn add(
        &mut self,
        process: usize,
        body: &[Stmt],
        comb: &[Option<usize>],
        variables: &[super::VariableInfo],
    ) -> Option<()> {
        for stmt in body {
            let signal = match stmt {
                Stmt::Assign(i, _) | Stmt::Store(i, ..) => *i,
                Stmt::Block(body)
                | Stmt::Parallel(body)
                | Stmt::Call(body)
                | Stmt::OnChange(_, body, _) => {
                    self.add(process, body, comb, variables)?;
                    continue;
                }
                Stmt::If(_, yes, no) => {
                    self.add(process, yes, comb, variables)?;
                    self.add(process, no, comb, variables)?;
                    continue;
                }
                Stmt::For(spec) => {
                    self.add(process, &spec.body, comb, variables)?;
                    continue;
                }
                Stmt::Active(store) => {
                    self.add(
                        process,
                        std::slice::from_ref(store.as_ref()),
                        comb,
                        variables,
                    )?;
                    continue;
                }
                // Plain blocking stores are frame-local.
                Stmt::Eval(_) | Stmt::Blocking(_) | Stmt::Break | Stmt::Emit(..) => continue,
            };
            if comb[signal].is_some() {
                return None;
            }
            let previous = self.owners[signal].replace(process);
            if let Stmt::Store(_, offset, width, _) = stmt
                && let Op::Const(start, mask) = &offset.op
                && mask.bits() == 0
                && let Ok(start) = usize::try_from(start)
                && start
                    .checked_add(*width)
                    .is_some_and(|end| end <= variables[signal].width)
            {
                if previous.is_none() {
                    self.parts.insert(signal, Default::default());
                }
                if let Some((earlier, current)) = self.parts.get_mut(&signal) {
                    if previous != Some(process) {
                        *earlier |= std::mem::take(current);
                    }
                    let bits = ((BigUint::from(1u8) << *width) - 1u8) << start;
                    if (&*earlier & &bits).bits() > 0 {
                        return None;
                    }
                    *current |= bits;
                    continue;
                }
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
