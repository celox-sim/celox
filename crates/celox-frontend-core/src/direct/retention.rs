//! Definite assignments in one activation of a combinational process.
use super::{Action, BigUint, HashMap, Process, Stmt, VariableInfo, writers};
use crate::HashSet;
use std::collections::BTreeMap;

type Coverage = HashMap<usize, BigUint>;

impl Process {
    /// Check for a read of a previous value or a path missing a required
    /// store. Resolve aliases before comparing both reads and writes.
    pub fn activation_retains(
        &self,
        vars: &[VariableInfo],
        slots: &[usize],
        outputs: &HashSet<usize>,
    ) -> bool {
        let mut bound = self.clone();
        bound.bind_wait_sources(slots);
        let outputs: HashSet<_> = outputs.iter().map(|&i| slots[i]).collect();
        let full = |i: usize| (BigUint::from(1u8) << vars[i].width) - 1u8;
        let mut targets = Coverage::default();
        let body: Vec<_> = bound
            .actions
            .into_iter()
            .map(|a| {
                let stmt = match a {
                    Action::Assign(i, e) => Stmt::Assign(i, e),
                    Action::Execute(s) => s,
                    Action::IfFalse(e, _) | Action::Eval(e) => Stmt::Eval(e),
                    Action::Emit(i, args) => Stmt::Emit(i, args),
                    _ => return None,
                };
                // A single concatenation can drive disjoint slices of
                // several variables. Accumulate each leaf's actual range.
                stmt.access_ranges(&mut |_| {}, &mut |i, range| {
                    if outputs.contains(&i) {
                        let mask = range
                            .and_then(|(offset, width)| {
                                writers::written_bits(offset, width, vars[i].width)
                            })
                            .unwrap_or_else(|| full(i));
                        *targets.entry(i).or_default() |= mask;
                    }
                });
                Some(stmt)
            })
            .collect();
        // Bits driven by other processes need no assignment here.
        let entry: Coverage = targets
            .iter()
            .map(|(&i, mask)| (i, full(i) ^ mask))
            .collect();
        let mut pending = BTreeMap::from([(0, entry)]);
        let mut reads = Vec::new();
        // Walk the forward edges in program order, intersecting the
        // definitely assigned bits at each join. A backward edge cannot
        // invalidate a previous store or establish one on loop entry.
        while let Some((pc, mut bits)) = pending.pop_first() {
            let Some(action) = self.actions.get(pc) else {
                if incomplete(vars, &targets, &bits) {
                    return true;
                }
                continue;
            };
            if let Some(stmt) = &body[pc] {
                stmt.coverage(vars, &mut bits, &mut reads);
            }
            let mut forward = |to: usize, assigned: Coverage| {
                if to > pc {
                    pending
                        .entry(to)
                        .and_modify(|other| intersect(other, &assigned))
                        .or_insert(assigned);
                }
            };
            match action {
                Action::Jump(to) => forward(*to, bits),
                Action::IfFalse(_, to) => {
                    forward(*to, bits.clone());
                    forward(pc + 1, bits);
                }
                Action::Wait(_) => {
                    if incomplete(vars, &targets, &bits) {
                        return true;
                    }
                }
                _ => forward(pc + 1, bits),
            }
        }
        reads.iter().any(|i| targets.contains_key(i))
    }
}

fn incomplete(vars: &[VariableInfo], targets: &Coverage, bits: &Coverage) -> bool {
    targets.keys().any(|&i| {
        bits.get(&i)
            .is_none_or(|b| b.trailing_ones() < vars[i].width as u64)
    })
}

pub(super) fn intersect(dst: &mut Coverage, src: &Coverage) {
    dst.retain(|i, bits| {
        if let Some(other) = src.get(i) {
            *bits &= other;
            true
        } else {
            false
        }
    });
}
