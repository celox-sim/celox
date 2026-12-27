//! Eliminate working memory round-trip for independent FF patterns.
//!
//! A normal eval/apply EU does
//! `Seed(STABLE→WORKING) + compute + Store(WORKING) + Apply(WORKING→STABLE)`.
//! Dynamic FF arrays instead write a sparse next-state region and publish its
//! dirty chunks at the event tail.  When the complete event CFG proves that no
//! old STABLE observation or competing write occurs before publication, both
//! forms can write STABLE directly.

use crate::ir::*;

/// Eliminate the WORKING memory round-trip for independent variables.
///
/// `eu_boundary_blocks`: block IDs that start a new original EU (after SIR merge).
/// Analysis covers the whole CFG in both single and merged units.
pub fn eliminate_working_round_trip(
    eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    _eu_boundary_blocks: &[BlockId],
) {
    eliminate_working_round_trip_impl(eu, false);
}

/// Optimize one partial event task. Pending values can have producers outside
/// this function, so publication requires proof of a local definition on every
/// path. Sparse publication can also consume dirty entries from other tasks.
pub fn eliminate_partial_working_round_trip(eu: &mut ExecutionUnit<RegionedAbsoluteAddr>) {
    eliminate_working_round_trip_impl(eu, true);
}

fn eliminate_working_round_trip_impl(eu: &mut ExecutionUnit<RegionedAbsoluteAddr>, partial: bool) {
    use crate::HashMap;
    // An image-local callee can observe or publish any working slot. Its
    // contents are outside this function's proof of independent publication.
    if eu
        .blocks
        .values()
        .flat_map(|block| &block.instructions)
        .any(|instruction| {
            instruction.accesses_unknown_state()
                || instruction.call_effects().is_some_and(|effects| {
                    effects
                        .reads
                        .iter()
                        .chain(&effects.writes)
                        .any(|addr| addr.region != celox_design::STABLE_REGION)
                })
        })
    {
        return;
    }

    // Redirect one whole object at a time. An independently written STABLE
    // value could invalidate an earlier seed even before any pending Store.
    // A foreign Commit or a notification can still observe the private slot.
    let mut blocked = crate::HashSet::default();
    let mut dense = crate::HashSet::default();
    let mut sparse_stores = crate::HashSet::default();
    let mut stable_addrs = HashMap::default();
    let mut sparse_stable_addrs = HashMap::default();

    for inst in eu.blocks.values().flat_map(|b| &b.instructions) {
        // The hazard sets use half-open ranges with usize endpoints.
        // Saturating an end can hide a nonempty store or publication.
        if let Some(access) = inst.memory_read().or(inst.memory_write())
            && let Some(start) = access.offset.constant_bit_offset()
            && start.checked_add(access.width).is_none()
        {
            blocked.insert(access.addr.absolute_addr());
        }
        match inst {
            SIRInstruction::Commit(src, dst, offset, _, triggers) => {
                let abs = src.absolute_addr();
                if abs != dst.absolute_addr() || !triggers.is_empty() || offset.is_dynamic() {
                    blocked.insert(abs);
                    blocked.insert(dst.absolute_addr());
                    continue;
                }
                match (src.region, dst.region) {
                    (STABLE_REGION, WORKING_REGION) => {
                        dense.insert(abs);
                    }
                    (WORKING_REGION, STABLE_REGION) => {
                        dense.insert(abs);
                        stable_addrs.insert(abs, *dst);
                    }
                    (SPARSE_WORKING_REGION, STABLE_REGION)
                        if !partial && matches!(offset, SIROffset::Static(0)) =>
                    {
                        sparse_stable_addrs.insert(abs, *dst);
                    }
                    _ => {
                        blocked.insert(abs);
                    }
                }
            }
            SIRInstruction::Load(_, addr, ..) if addr.region == WORKING_REGION => {
                dense.insert(addr.absolute_addr());
            }
            SIRInstruction::Load(_, addr, ..) if addr.region == SPARSE_WORKING_REGION => {
                blocked.insert(addr.absolute_addr());
            }
            SIRInstruction::Store(addr, _, _, _, triggers, sites) => {
                let abs = addr.absolute_addr();
                if addr.region == STABLE_REGION || !triggers.is_empty() || !sites.is_empty() {
                    blocked.insert(abs);
                } else if addr.region == WORKING_REGION {
                    dense.insert(abs);
                } else if addr.region == SPARSE_WORKING_REGION {
                    sparse_stores.insert(abs);
                }
            }
            _ => {
                if let Some(effects) = inst.call_effects() {
                    blocked.extend(effects.writes.iter().map(|addr| addr.absolute_addr()));
                }
            }
        }
    }

    // A sparse publication may use a lazy copy of the stable slot.
    // Do not mix the dense and sparse protocols on the same object.
    stable_addrs.retain(|addr, _| {
        !blocked.contains(addr)
            && !sparse_stores.contains(addr)
            && !sparse_stable_addrs.contains_key(addr)
    });
    sparse_stable_addrs.retain(|addr, _| {
        !blocked.contains(addr) && !dense.contains(addr) && sparse_stores.contains(addr)
    });
    if stable_addrs.is_empty() && sparse_stable_addrs.is_empty() {
        return;
    }

    let unsafe_after_store = super::commit_ops::direct_stable_store_hazards(eu);
    stable_addrs.retain(|addr, _| !unsafe_after_store.contains_addr(*addr));
    sparse_stable_addrs.retain(|addr, _| !unsafe_after_store.contains_addr(*addr));
    if !stable_addrs.is_empty() {
        // A complete event can also leave part of a WORKING slot undefined.
        // Every read and publication must have a seed or a covering write
        // on every path, including branches and loop entry.
        let undefined = super::commit_ops::uninitialized_working_observations(eu);
        stable_addrs.retain(|addr, _| !undefined.contains_addr(*addr));
    }
    if stable_addrs.is_empty() && sparse_stable_addrs.is_empty() {
        return;
    }

    for block in eu.blocks.values_mut() {
        block.instructions.retain_mut(|inst| {
            match inst {
                // Remove seed and apply Commits for eligible variables
                SIRInstruction::Commit(src, dst, _, _, _) => {
                    if src.region == STABLE_REGION && dst.region == WORKING_REGION {
                        let abs = src.absolute_addr();
                        if stable_addrs.contains_key(&abs) {
                            return false;
                        } // remove seed
                    }
                    if src.region == WORKING_REGION && dst.region == STABLE_REGION {
                        let abs = src.absolute_addr();
                        if stable_addrs.contains_key(&abs) {
                            return false;
                        } // remove apply
                    }
                    if src.region == SPARSE_WORKING_REGION && dst.region == STABLE_REGION {
                        let abs = src.absolute_addr();
                        if sparse_stable_addrs.contains_key(&abs) {
                            return false;
                        }
                    }
                    true
                }
                // Redirect Load from WORKING to STABLE
                SIRInstruction::Load(_, addr, _, _) if addr.region == WORKING_REGION => {
                    let abs = addr.absolute_addr();
                    if let Some(stable) = stable_addrs.get(&abs) {
                        *addr = *stable;
                    }
                    true
                }
                // Redirect Store from WORKING to STABLE
                SIRInstruction::Store(addr, _, _, _, _, _) if addr.region == WORKING_REGION => {
                    let abs = addr.absolute_addr();
                    if let Some(stable) = stable_addrs.get(&abs) {
                        *addr = *stable;
                    }
                    true
                }
                // A proved sparse Store needs neither its lazy chunk copy nor
                // dirty metadata once it publishes directly to STABLE.
                SIRInstruction::Store(addr, _, _, _, _, _)
                    if addr.region == SPARSE_WORKING_REGION =>
                {
                    let abs = addr.absolute_addr();
                    if let Some(stable) = sparse_stable_addrs.get(&abs) {
                        *addr = *stable;
                    }
                    true
                }
                _ => true,
            }
        });
    }
}

#[cfg(test)]
mod tests;
