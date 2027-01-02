//! Identity Store bypass: detect Store(B, identity_copy_from_A), remove the
//! Store, and register B as an alias of A in the memory layout.  When B must
//! remain distinct, replace the register copy with an exact memory Commit.
//!
//! After aliasing, Load(B) reads from A's physical memory (correct because
//! the Store was writing A's exact value to B). The Store removal cascades
//! through DCE to eliminate the Concat chain that assembled the copy.
//!
//! Safety: aliases are selected only after collecting accesses from every
//! combinational execution unit.  In particular, a store that happens to be
//! unique inside one unit is not a unique writer of its address.

use super::cost_model::estimate_clif_cost;
use super::shared::{def_reg, sir_value_to_u64};
use crate::ir::*;
use crate::{HashMap, HashSet, OptimizationContext};
use celox_design::InitialStateData;

#[derive(Clone, Copy)]
struct AddressMetadata {
    width: usize,
    is_4state: bool,
}

#[derive(Clone, Copy, Default)]
struct AddressFacts {
    reads: usize,
    writes: usize,
}

#[derive(Clone, Copy)]
struct IdentitySource {
    address: RegionedAbsoluteAddr,
    /// True when the copy preserves raw four-state bits (including Z vs X)
    /// without passing through ALU operations (`Shr`/`And`) that normalize Z to X.
    z_preserving: bool,
}

#[derive(Clone, Copy)]
struct StoreCandidate {
    eu_index: usize,
    block: BlockId,
    instruction_index: usize,
    address: RegionedAbsoluteAddr,
    width: usize,
    source: RegisterId,
    identity_source: Option<IdentitySource>,
    commit_is_profitable: bool,
    shape_is_aliasable: bool,
    effects_are_removable: bool,
}

struct GlobalIdentityFacts {
    accesses: HashMap<AbsoluteAddr, AddressFacts>,
    stores: Vec<StoreCandidate>,
    /// The indices in `stores` of the stores of each address, in order.
    stores_by_address: HashMap<AbsoluteAddr, Vec<usize>>,
    /// In a partitioned settle, where each address is loaded and the
    /// immediate dominators of every unit (see [`reads_follow_store`]).
    settle_loads: Option<SettleLoads>,
    /// Whether a unit reaches a native kernel, which may read and write any
    /// address: then no access count above is complete, and nothing is
    /// proved.
    unknown_accesses: bool,
    /// In a partitioned settle, the copies its plan treats as aliases,
    /// source by target.
    copies: Option<HashMap<AbsoluteAddr, AbsoluteAddr>>,
}

impl GlobalIdentityFacts {
    /// The stores of `address`, in the order of `stores`.
    fn stores_of(&self, address: AbsoluteAddr) -> impl Iterator<Item = &StoreCandidate> {
        self.stores_by_address
            .get(&address)
            .into_iter()
            .flatten()
            .map(|&index| &self.stores[index])
    }
}

struct SettleLoads {
    /// The load sites of each address: unit, block, instruction, and
    /// whether the loaded value only feeds change comparisons (the
    /// snapshot a partition takes of what it writes, before it runs).
    sites: HashMap<AbsoluteAddr, Vec<(usize, BlockId, usize, bool)>>,
    immediate_dominators: Vec<HashMap<BlockId, BlockId>>,
}

/// Analyze all combinational units before selecting any whole-program address
/// alias or memory-copy replacement. Alias selection has priority; the
/// returned stores are still present until `OptimizedSir::into_laid_out` validates
/// the selected aliases.
pub(in crate::optimizer) fn optimize_program_identity_stores(
    program: &mut OptimizationContext,
    four_state: bool,
) -> HashMap<AbsoluteAddr, AbsoluteAddr> {
    let metadata = address_metadata(program);

    // Without a phase-correct StateSSA proof, both FF reads and writes require
    // a distinct persistent home. The split FF forms contain the exact FF
    // accesses without misclassifying the fused unit's complete comb graph.
    let Some(external) = ff_referenced_addresses(program) else {
        return HashMap::default();
    };
    let mut blocked_aliases = external.written.clone();
    blocked_aliases.extend(
        program
            .runtime_schema
            .comb_observers
            .iter()
            .flat_map(|observer| observer.written_inputs.iter().copied()),
    );
    // Two homes merge only when they start with the same value. Two-state
    // memory starts at zero; four-state storage starts at all-X (v=1, m=1)
    // and applies `initial_state` entries in order. Non-packed entries
    // (`Writes`, `MemoryFile`, `String`) keep their own home.
    let mut initial: HashMap<AbsoluteAddr, Option<(num_bigint::BigUint, num_bigint::BigUint)>> =
        HashMap::default();
    for init in &program.design.initial_state {
        let Some(info) = metadata.get(&init.address) else {
            initial.insert(init.address, None);
            continue;
        };
        let all_ones = (num_bigint::BigUint::from(1u8) << info.width) - 1u8;
        let default_pair = if four_state && info.is_4state {
            (all_ones.clone(), all_ones.clone())
        } else {
            (
                num_bigint::BigUint::default(),
                num_bigint::BigUint::default(),
            )
        };
        let entry = initial.entry(init.address).or_insert(Some(default_pair));
        match (&mut *entry, &init.data) {
            (
                Some((cur_val, cur_mask)),
                InitialStateData::Packed {
                    value,
                    mask,
                    written_mask,
                },
            ) => {
                let written = written_mask & &all_ones;
                let keep = &all_ones ^ &written;
                if four_state && info.is_4state {
                    *cur_val = (&*cur_val & &keep) | (value & &written);
                    *cur_mask = (&*cur_mask & &keep) | (mask & &written);
                } else {
                    let known_written = &written ^ (&written & mask);
                    *cur_val = (&*cur_val & &keep) | (value & &known_written);
                    *cur_mask = num_bigint::BigUint::default();
                }
            }
            _ => *entry = None,
        }
    }

    let settle = settle(program);
    optimize_eval_comb_identity_stores(
        &mut program.sir.updates.observe,
        &metadata,
        &blocked_aliases,
        &external,
        &initial,
        program.layout_requirements.state_aliases(),
        four_state,
        settle.as_ref(),
    )
}

/// Whether `alias` and `canonical` start with the same value, so that one
/// home may hold both (`initial`: each object's effective initial `(value, mask)`,
/// `None` when it cannot be compared; absent objects start at all-X for
/// four-state storage and zero otherwise).
fn initial_values_agree(
    initial: &HashMap<AbsoluteAddr, Option<(num_bigint::BigUint, num_bigint::BigUint)>>,
    metadata: &HashMap<AbsoluteAddr, AddressMetadata>,
    alias: AbsoluteAddr,
    canonical: AbsoluteAddr,
    four_state: bool,
) -> bool {
    let default_pair = |addr: AbsoluteAddr| {
        let info = metadata.get(&addr)?;
        if four_state && info.is_4state {
            let all = (num_bigint::BigUint::from(1u8) << info.width) - 1u8;
            Some((all.clone(), all))
        } else {
            Some((
                num_bigint::BigUint::default(),
                num_bigint::BigUint::default(),
            ))
        }
    };
    let resolve = |addr: AbsoluteAddr| match initial.get(&addr) {
        Some(Some(pair)) => Some(std::borrow::Cow::Borrowed(pair)),
        Some(None) => None,
        None => default_pair(addr).map(std::borrow::Cow::Owned),
    };
    match (resolve(alias), resolve(canonical)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// The state the FF and process units access, outside the combinational
/// schedule.
#[derive(Default)]
struct ExternalAccesses {
    read: HashSet<AbsoluteAddr>,
    written: HashSet<AbsoluteAddr>,
}

/// A partitioned settle, whose guards skip a partition only when it would
/// store what memory already holds.
struct Settle {
    flags: AbsoluteAddr,
    /// The copies the settle's plan treats as aliases, source by target: a
    /// reader of the target is a reader of the source there, and of the
    /// source's source, so a writer up the chain marks it once the copy's
    /// store is gone. No other identity copy may lose its store in a
    /// partitioned settle.
    copies: HashMap<AbsoluteAddr, AbsoluteAddr>,
}

fn settle(program: &OptimizationContext) -> Option<Settle> {
    program
        .runtime_schema
        .settle_partitions
        .as_ref()
        .map(|settle| Settle {
            flags: settle.flags,
            copies: settle.copies.iter().copied().collect(),
        })
}

fn address_metadata(program: &OptimizationContext) -> HashMap<AbsoluteAddr, AddressMetadata> {
    program
        .design
        .state_objects
        .iter()
        .map(|(&address, metadata)| {
            (
                address,
                AddressMetadata {
                    width: metadata.width,
                    is_4state: metadata.is_4state,
                },
            )
        })
        .collect()
}

fn optimize_eval_comb_identity_stores(
    units: &mut [ExecutionUnit<RegionedAbsoluteAddr>],
    metadata: &HashMap<AbsoluteAddr, AddressMetadata>,
    blocked_aliases: &HashSet<AbsoluteAddr>,
    external: &ExternalAccesses,
    initial: &HashMap<AbsoluteAddr, Option<(num_bigint::BigUint, num_bigint::BigUint)>>,
    existing_aliases: &HashMap<AbsoluteAddr, AbsoluteAddr>,
    four_state: bool,
    settle: Option<&Settle>,
) -> HashMap<AbsoluteAddr, AbsoluteAddr> {
    let facts = collect_global_facts(units, metadata, four_state, settle);
    let aliases = select_aliases(
        &facts,
        metadata,
        blocked_aliases,
        external,
        initial,
        existing_aliases,
        four_state,
    );
    let commits = select_identity_commits(&facts, metadata, existing_aliases, &aliases, four_state);
    rewrite_identity_stores_as_commits(units, &commits);
    aliases
}

/// An FF or process read can reach a written object through several
/// copies. For C -> B -> A, a reader of C still needs the previous settle
/// after a write to A. Keep B's store by cutting the link into A. The
/// other copies can still share B, and unrelated chains are unaffected.
fn protect_external_reads(
    aliases: &mut HashMap<AbsoluteAddr, AbsoluteAddr>,
    existing: &HashMap<AbsoluteAddr, AbsoluteAddr>,
    external: &ExternalAccesses,
) {
    if aliases.is_empty() || external.written.is_empty() {
        return;
    }
    let mut read = HashSet::default();
    for &alias in aliases.keys().chain(existing.keys()) {
        if !external.read.contains(&alias) {
            continue;
        }
        let mut address = alias;
        while let Some(&source) = aliases.get(&address).or_else(|| existing.get(&address)) {
            // Each reachable edge is traversed once, even with shared
            // suffixes or cycles in a proposed alias map.
            if !read.insert(address) {
                break;
            }
            address = source;
        }
    }
    aliases.retain(|alias, source| {
        !(external.written.contains(alias)
            || read.contains(alias) && external.written.contains(source))
    });
}

/// Revalidate whole-object aliases against the final optimized SIR.
///
/// Alias discovery runs before the final comb cleanup and fused units are
/// lowered independently.  Therefore address identity alone is not enough:
/// every remaining write to the removable side must still be the exact
/// full-width identity recipe that justified sharing its home.
pub(crate) fn retain_final_identity_aliases(program: &mut OptimizationContext, four_state: bool) {
    if program.layout_requirements.state_aliases().is_empty() {
        return;
    }
    let metadata = address_metadata(program);
    let aliases = program.layout_requirements.state_aliases().clone();
    let mut valid = aliases.keys().copied().collect::<HashSet<_>>();

    let settle = settle(program);
    retain_aliases_valid_for_units(
        &program.sir.updates.observe,
        &aliases,
        &metadata,
        four_state,
        settle.as_ref(),
        &mut valid,
    );
    for units in program
        .sir
        .updates
        .groups(celox_sir::UpdateEntry::FromInputs)
        .map(|(_, units)| units)
    {
        retain_aliases_valid_for_units(
            units,
            &aliases,
            &metadata,
            four_state,
            settle.as_ref(),
            &mut valid,
        );
    }
    // The lane-partitioned combinational kernel is one more projection of the
    // same comb logic, lowered and optimized independently.
    with_parallel_comb_units(program, |units| {
        retain_aliases_valid_for_units(
            units,
            &aliases,
            &metadata,
            four_state,
            settle.as_ref(),
            &mut valid,
        );
    });
    // The final kernels and the union of all proposals may expose a
    // chain that was absent when the individual copies were selected.
    let external = ff_referenced_addresses(program);
    let aliases = program.layout_requirements.state_aliases_mut();
    aliases.retain(|alias, _| valid.contains(alias));
    if let Some(external) = external {
        protect_external_reads(aliases, &HashMap::default(), &external);
    } else {
        aliases.clear();
    }
}

/// Run `body` over the partitioned comb units as one contiguous unit list,
/// preserving every unit's lane and position.
fn with_parallel_comb_units(
    program: &mut OptimizationContext,
    body: impl FnOnce(&mut Vec<ExecutionUnit<RegionedAbsoluteAddr>>),
) {
    let Some(parallel) = program.sir.parallel.as_mut() else {
        return;
    };
    if parallel.observe.is_empty() {
        return;
    }
    let lanes = parallel
        .observe
        .iter()
        .map(|unit| unit.lane)
        .collect::<Vec<_>>();
    let mut units = std::mem::take(&mut parallel.observe)
        .into_iter()
        .map(|unit| unit.unit)
        .collect::<Vec<_>>();
    body(&mut units);
    parallel.observe = lanes
        .into_iter()
        .zip(units)
        .map(|(lane, unit)| celox_sir::LaneUnit::new(lane, unit))
        .collect();
}

/// Remove only the exact final-SIR Store sites whose identity recipes were
/// re-proved and whose homes were actually merged by MemoryLayout.
pub(crate) fn remove_final_identity_alias_stores(
    program: &mut OptimizationContext,
    validated_aliases: &HashMap<AbsoluteAddr, AbsoluteAddr>,
    four_state: bool,
) {
    if validated_aliases.is_empty() {
        return;
    }
    let metadata = address_metadata(program);
    let settle = settle(program);
    remove_proven_alias_stores(
        &mut program.sir.updates.observe,
        validated_aliases,
        &metadata,
        four_state,
        settle.as_ref(),
    );
    for units in program
        .sir
        .updates
        .groups_mut(celox_sir::UpdateEntry::FromInputs)
        .map(|(_, units)| units)
    {
        remove_proven_alias_stores(
            units,
            validated_aliases,
            &metadata,
            four_state,
            settle.as_ref(),
        );
    }
    with_parallel_comb_units(program, |units| {
        remove_proven_alias_stores(
            units,
            validated_aliases,
            &metadata,
            four_state,
            settle.as_ref(),
        );
    });
}

/// Name every stable-region access of a merged alias by its canonical
/// address.
///
/// Once the layout gives both addresses one home they denote the same bytes,
/// but address-keyed analyses would still treat a Store to the canonical
/// address and a Load of the alias as independent: dead-store elimination
/// could drop the Store, and a lane task merging both units could move the
/// Load above it.
pub(crate) fn redirect_final_alias_accesses(
    program: &mut OptimizationContext,
    aliases: &HashMap<AbsoluteAddr, AbsoluteAddr>,
) {
    if aliases.is_empty() {
        return;
    }
    // Every access names the root of its alias chain: a link may name another
    // alias (`a -> b -> c`), and two accesses of one home under different
    // names look independent to the passes that order memory accesses by
    // address, which may then move a load of `b` above the store of `c`.
    let root = |mut address: AbsoluteAddr| {
        for _ in 0..aliases.len() {
            match aliases.get(&address) {
                Some(&next) if next != address => address = next,
                _ => break,
            }
        }
        address
    };
    let aliases: HashMap<AbsoluteAddr, AbsoluteAddr> =
        aliases.keys().map(|&alias| (alias, root(alias))).collect();
    let redirect = |address: &mut RegionedAbsoluteAddr| {
        if address.region == STABLE_REGION
            && let Some(&canonical) = aliases.get(&address.absolute_addr())
        {
            *address = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, canonical);
        }
    };
    let sir = &mut *program.sir;
    let units = sir
        .updates
        .observe
        .iter_mut()
        .chain(sir.updates.events.values_mut().flat_map(|e| e.units_mut()))
        .chain(sir.processes.iter_mut())
        .chain(
            sir.parallel
                .iter_mut()
                .flat_map(|parallel| parallel.units_mut().map(|unit| &mut unit.unit)),
        );
    // A function's accesses are redirected like its callers'; its calls'
    // effects are then recomputed from the redirected bodies.
    let functions = sir.functions.iter_mut().map(|function| &mut function.unit);
    for unit in units.chain(functions) {
        for block in unit.blocks.values_mut() {
            for instruction in &mut block.instructions {
                match instruction {
                    SIRInstruction::Load(_, address, ..) | SIRInstruction::Store(address, ..) => {
                        redirect(address);
                    }
                    SIRInstruction::Commit(source, destination, ..) => {
                        redirect(source);
                        redirect(destination);
                    }
                    _ => {}
                }
            }
        }
    }
    sir.summarize_calls();
}

fn retain_aliases_valid_for_units(
    units: &[ExecutionUnit<RegionedAbsoluteAddr>],
    aliases: &HashMap<AbsoluteAddr, AbsoluteAddr>,
    metadata: &HashMap<AbsoluteAddr, AddressMetadata>,
    four_state: bool,
    settle: Option<&Settle>,
    valid: &mut HashSet<AbsoluteAddr>,
) {
    let facts = collect_global_facts(units, metadata, four_state, settle);
    valid.retain(|alias| {
        aliases.get(alias).is_some_and(|canonical| {
            proven_alias_store(&facts, *alias, *canonical, metadata, four_state).is_some()
        })
    });
}

/// `Some(None)` means that this projection leaves both homes alone.
/// `Some(Some(store))` names the one exact removable identity Store.
/// `None` means the projection can make the two homes observably diverge.
fn proven_alias_store(
    facts: &GlobalIdentityFacts,
    alias: AbsoluteAddr,
    canonical: AbsoluteAddr,
    metadata: &HashMap<AbsoluteAddr, AddressMetadata>,
    four_state: bool,
) -> Option<Option<StoreCandidate>> {
    if facts.unknown_accesses {
        return None;
    }
    let canonical_writes = facts
        .accesses
        .get(&canonical)
        .map_or(0, |access| access.writes);
    let access = facts.accesses.get(&alias).copied().unwrap_or_default();
    match access.writes {
        // Another projection may omit the copy. A write to the source
        // would then change the otherwise untouched alias.
        0 => return (canonical_writes == 0 && access.reads == 0).then_some(None),
        1 => {}
        _ => return None,
    }

    let store = facts.stores_of(alias).next().copied()?;
    if !store.shape_is_aliasable || !store.effects_are_removable {
        return None;
    }

    // Each projection must keep the original load order on both sides.
    // A read of the alias before its copy could see the new source value.
    // A later write to the source (e.g. a fused FF publication) could
    // change what subsequent alias reads see.
    let identity_copy = (access.reads == 0 || reads_follow_store(facts, &store))
        && canonical_fixed_before(facts, &store, canonical)
        && plan_treats_as_copy(facts, alias, canonical)
        && store.identity_source.is_some_and(|source| {
            source.address.region == STABLE_REGION
                && source.address.absolute_addr() == canonical
                && (!four_state
                    || source.z_preserving
                    || metadata.get(&alias).is_some_and(|info| !info.is_4state))
        });
    let duplicate_store = access.reads == 0
        && canonical_writes == 1
        && facts.stores_of(canonical).any(|other| {
            other.eu_index == store.eu_index
                && other.block == store.block
                && other.source == store.source
                && other.width == store.width
                && other.shape_is_aliasable
                && other.effects_are_removable
        });
    (identity_copy || duplicate_store).then_some(Some(store))
}

fn remove_proven_alias_stores(
    units: &mut [ExecutionUnit<RegionedAbsoluteAddr>],
    aliases: &HashMap<AbsoluteAddr, AbsoluteAddr>,
    metadata: &HashMap<AbsoluteAddr, AddressMetadata>,
    four_state: bool,
    settle: Option<&Settle>,
) {
    let facts = collect_global_facts(units, metadata, four_state, settle);
    let mut sites = aliases
        .iter()
        .filter_map(|(&alias, &canonical)| {
            proven_alias_store(&facts, alias, canonical, metadata, four_state).flatten()
        })
        .collect::<Vec<_>>();
    sites.sort_unstable_by_key(|store| {
        (
            store.eu_index,
            store.block,
            std::cmp::Reverse(store.instruction_index),
        )
    });

    for store in sites {
        let Some(block) = units
            .get_mut(store.eu_index)
            .and_then(|unit| unit.blocks.get_mut(&store.block))
        else {
            continue;
        };
        if block
            .instructions
            .get(store.instruction_index)
            .is_some_and(|instruction| {
                matches!(
                    instruction,
                    SIRInstruction::Store(
                        address,
                        SIROffset::Static(0),
                        width,
                        source,
                        triggers,
                        capture_sites,
                    ) if *address == store.address
                        && *width == store.width
                        && *source == store.source
                        && triggers.is_empty()
                        && capture_sites.is_empty()
                )
            })
        {
            block.instructions.remove(store.instruction_index);
        }
    }
}

#[cfg(test)]
fn analyze_eval_comb_aliases(
    units: &[ExecutionUnit<RegionedAbsoluteAddr>],
    metadata: &HashMap<AbsoluteAddr, AddressMetadata>,
    blocked_aliases: &HashSet<AbsoluteAddr>,
    existing_aliases: &HashMap<AbsoluteAddr, AbsoluteAddr>,
    four_state: bool,
) -> HashMap<AbsoluteAddr, AbsoluteAddr> {
    // Phase 1: collect every read/write and every syntactic store candidate.
    // No alias decision is made while the scan is incomplete.
    let facts = collect_global_facts(units, metadata, four_state, None);

    // Phase 2: require the completed global facts for both identity and
    // duplicate-store proofs.
    select_aliases(
        &facts,
        metadata,
        blocked_aliases,
        &ExternalAccesses::default(),
        &HashMap::default(),
        existing_aliases,
        four_state,
    )
}

fn collect_global_facts(
    units: &[ExecutionUnit<RegionedAbsoluteAddr>],
    metadata: &HashMap<AbsoluteAddr, AddressMetadata>,
    four_state: bool,
    settle: Option<&Settle>,
) -> GlobalIdentityFacts {
    // An error makes the state at the point of failure observable. A copy
    // in a later unit cannot restore it. Use the actual CFG in a fallible
    // schedule, where an exit may cut a partitioned settle short.
    let exits: Vec<_> = units.iter().map(early_exits).collect();
    let first_fallible = exits
        .iter()
        .position(|sites| !sites.is_empty())
        .unwrap_or(units.len());
    let settle_flags = settle
        .filter(|_| first_fallible == units.len())
        .map(|settle| settle.flags);
    let mut accesses = HashMap::<AbsoluteAddr, AddressFacts>::default();
    let mut stores = Vec::new();
    let mut unknown_accesses = false;
    // A partitioned settle skips a partition only when it would store what
    // memory already holds, so dominance treats the partition guards as
    // taken, as `must_execute_blocks` does.
    let mut settle_loads = settle_flags.map(|flags| SettleLoads {
        sites: HashMap::default(),
        immediate_dominators: units
            .iter()
            .map(|eu| {
                immediate_dominators_with(eu, &|terminator| {
                    guarded_successors(eu, Some(flags), terminator)
                })
            })
            .collect(),
    });
    for (eu_index, eu) in units.iter().enumerate() {
        let defs = identity_definitions(eu);
        // Profitability must count only definitions that the existing
        // post-bypass DCE can actually remove. Build use counts once per EU;
        // each candidate applies a sparse decrement map rather than cloning
        // this whole table.
        let use_counts = register_use_counts(eu);
        let exits = &exits[eu_index];
        let must_execute = if eu_index <= first_fallible {
            must_execute_blocks(eu, settle_flags, exits)
        } else {
            HashSet::default()
        };
        let compare_only = match settle_flags {
            Some(flags) if settle_loads.is_some() => compare_only_registers(eu, flags),
            _ => HashSet::default(),
        };

        for block in eu.blocks.values() {
            for (instruction_index, inst) in block.instructions.iter().enumerate() {
                match inst {
                    SIRInstruction::Load(register, address, _, _) => {
                        increment_saturating(
                            &mut accesses.entry(address.absolute_addr()).or_default().reads,
                        );
                        if let Some(loads) = &mut settle_loads {
                            loads
                                .sites
                                .entry(address.absolute_addr())
                                .or_default()
                                .push((
                                    eu_index,
                                    block.id,
                                    instruction_index,
                                    compare_only.contains(register),
                                ));
                        }
                    }
                    SIRInstruction::Store(
                        address,
                        offset,
                        width,
                        source,
                        triggers,
                        capture_sites,
                    ) => {
                        let absolute = address.absolute_addr();
                        increment_saturating(&mut accesses.entry(absolute).or_default().writes);
                        let full_width = metadata
                            .get(&absolute)
                            .is_some_and(|info| info.width == *width);
                        let followed_by_capture = matches!(
                            block.instructions.get(instruction_index + 1),
                            Some(SIRInstruction::CombCaptureEnableIfChanged { sites, .. })
                                if !sites.is_empty()
                        );
                        let shape_is_aliasable = address.region == STABLE_REGION
                            && matches!(offset, SIROffset::Static(0))
                            && full_width
                            && must_execute.contains(&block.id)
                            && exits
                                .get(&block.id)
                                .is_none_or(|&stop| instruction_index < stop);
                        let identity_source = (address.region == STABLE_REGION
                            && matches!(offset, SIROffset::Static(0))
                            && full_width)
                            .then(|| {
                                trace_identity_source(*source, *width, &defs, &eu.register_map)
                            })
                            .flatten();
                        let commit_is_profitable = identity_source.is_some_and(|identity_source| {
                            identity_commit_is_profitable(
                                inst,
                                *address,
                                identity_source.address,
                                *source,
                                *width,
                                &defs,
                                &use_counts,
                                &eu.register_map,
                                four_state,
                            )
                        });
                        stores.push(StoreCandidate {
                            eu_index,
                            block: block.id,
                            instruction_index,
                            address: *address,
                            width: *width,
                            source: *source,
                            identity_source,
                            commit_is_profitable,
                            shape_is_aliasable,
                            effects_are_removable: triggers.is_empty()
                                && capture_sites.is_empty()
                                && !followed_by_capture,
                        });
                    }
                    SIRInstruction::Commit(source, destination, _, _, _) => {
                        increment_saturating(
                            &mut accesses.entry(source.absolute_addr()).or_default().reads,
                        );
                        if let Some(loads) = &mut settle_loads {
                            // A commit reads its source outside any proof here.
                            loads
                                .sites
                                .entry(source.absolute_addr())
                                .or_default()
                                .push((usize::MAX, block.id, instruction_index, false));
                        }
                        increment_saturating(
                            &mut accesses
                                .entry(destination.absolute_addr())
                                .or_default()
                                .writes,
                        );
                    }
                    // A call reads and writes the objects its effects list,
                    // at no point a proof here can place.
                    other if other.has_opaque_state_access() => {
                        match (other.state_reads(), other.state_writes()) {
                            (StateAccess::Objects(reads), StateAccess::Objects(writes)) => {
                                for object in reads {
                                    increment_saturating(
                                        &mut accesses
                                            .entry(object.absolute_addr())
                                            .or_default()
                                            .reads,
                                    );
                                    if let Some(loads) = &mut settle_loads {
                                        loads
                                            .sites
                                            .entry(object.absolute_addr())
                                            .or_default()
                                            .push((usize::MAX, block.id, instruction_index, false));
                                    }
                                }
                                for object in writes {
                                    increment_saturating(
                                        &mut accesses
                                            .entry(object.absolute_addr())
                                            .or_default()
                                            .writes,
                                    );
                                }
                            }
                            _ => unknown_accesses = true,
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    stores.sort_unstable_by_key(|store| {
        (
            store.eu_index,
            store.block,
            store.instruction_index,
            store.address,
        )
    });
    let mut stores_by_address = HashMap::<AbsoluteAddr, Vec<usize>>::default();
    for (index, store) in stores.iter().enumerate() {
        stores_by_address
            .entry(store.address.absolute_addr())
            .or_default()
            .push(index);
    }
    GlobalIdentityFacts {
        accesses,
        stores,
        stores_by_address,
        settle_loads,
        unknown_accesses,
        copies: settle.map(|settle| settle.copies.clone()),
    }
}

/// Whether the identity copy of `canonical` into `alias` may lose its
/// store: in a partitioned settle only a copy its plan knows (`Settle`),
/// directly or through a chain of copies the optimizer forwarded through.
fn plan_treats_as_copy(
    facts: &GlobalIdentityFacts,
    alias: AbsoluteAddr,
    canonical: AbsoluteAddr,
) -> bool {
    let Some(copies) = &facts.copies else {
        return true;
    };
    let mut current = alias;
    for _ in 0..=copies.len() {
        match copies.get(&current) {
            Some(&source) if source == canonical => return true,
            Some(&source) => current = source,
            None => return false,
        }
    }
    false
}

/// A canonical home must be fixed from the first load of the copy onward.
/// A sole Store in an earlier unit is safe. In the same unit every load in
/// the identity recipe has already passed [`identity_definitions`].
fn canonical_fixed_before(
    facts: &GlobalIdentityFacts,
    store: &StoreCandidate,
    canonical: AbsoluteAddr,
) -> bool {
    match facts
        .accesses
        .get(&canonical)
        .map_or(0, |access| access.writes)
    {
        0 => true,
        1 => facts
            .stores_of(canonical)
            .any(|writer| writer.eu_index <= store.eu_index),
        _ => false,
    }
}

/// Only expose loads that cannot capture an earlier version of their source.
/// Filter individual definitions so that every contributing load, including
/// each slice of a concatenation, must pass the same check.
fn identity_definitions(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
) -> HashMap<RegisterId, &SIRInstruction<RegionedAbsoluteAddr>> {
    let components = strongly_connected_components(eu);
    // Multiple writes and non-Store writers are rejected by the global
    // check. Only the site of a sole local Store is needed here.
    let mut writers = HashMap::default();
    for block in eu.blocks.values() {
        for (index, inst) in block.instructions.iter().enumerate() {
            if let SIRInstruction::Store(address, ..) = inst {
                writers.insert(address.absolute_addr(), (block.id, index));
            }
        }
    }

    let mut defs = HashMap::default();
    for block in eu.blocks.values() {
        for (index, inst) in block.instructions.iter().enumerate() {
            if let SIRInstruction::Load(_, address, ..) = inst
                && let Some(&writer) = writers.get(&address.absolute_addr())
                && !store_precedes_load(&components, writer, (block.id, index))
            {
                continue;
            }
            if let Some(dst) = def_reg(inst) {
                defs.insert(dst, inst);
            }
        }
    }
    defs
}

/// Tarjan numbers components as it pops them, in reverse topological order.
/// A load can never reach a writer with a larger component number. Within a
/// component only instruction order in a single acyclic block suffices.
fn store_precedes_load(
    components: &HashMap<BlockId, (usize, bool)>,
    writer: (BlockId, usize),
    load: (BlockId, usize),
) -> bool {
    let (Some(&(w, cyclic)), Some(&(r, _))) = (components.get(&writer.0), components.get(&load.0))
    else {
        return false;
    };
    w > r || (writer.0 == load.0 && !cyclic && writer.1 < load.1)
}

/// The strongly connected component of each reachable block of `eu`, with
/// whether the component has a cycle: another block, or an edge to itself.
fn strongly_connected_components(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
) -> HashMap<BlockId, (usize, bool)> {
    struct State {
        index: HashMap<BlockId, usize>,
        low: HashMap<BlockId, usize>,
        on_stack: HashSet<BlockId>,
        stack: Vec<BlockId>,
        next: usize,
        components: HashMap<BlockId, (usize, bool)>,
        count: usize,
    }
    let mut state = State {
        index: HashMap::default(),
        low: HashMap::default(),
        on_stack: HashSet::default(),
        stack: Vec::new(),
        next: 0,
        components: HashMap::default(),
        count: 0,
    };
    // Iterative Tarjan: (block, next successor to visit).
    let mut work: Vec<(BlockId, usize)> = Vec::new();
    let roots = reverse_postorder_with(eu, &terminator_successors);
    for root in roots {
        if state.index.contains_key(&root) {
            continue;
        }
        state.index.insert(root, state.next);
        state.low.insert(root, state.next);
        state.next += 1;
        state.stack.push(root);
        state.on_stack.insert(root);
        work.push((root, 0));
        while let Some(&mut (block, ref mut position)) = work.last_mut() {
            let successors = eu
                .blocks
                .get(&block)
                .map(|block| terminator_successors(&block.terminator))
                .unwrap_or_default();
            if let Some(&successor) = successors.get(*position) {
                *position += 1;
                if !state.index.contains_key(&successor) {
                    state.index.insert(successor, state.next);
                    state.low.insert(successor, state.next);
                    state.next += 1;
                    state.stack.push(successor);
                    state.on_stack.insert(successor);
                    work.push((successor, 0));
                } else if state.on_stack.contains(&successor) {
                    let low = state.low[&block].min(state.index[&successor]);
                    state.low.insert(block, low);
                }
                continue;
            }
            work.pop();
            if let Some(&(parent, _)) = work.last() {
                let low = state.low[&parent].min(state.low[&block]);
                state.low.insert(parent, low);
            }
            if state.low[&block] == state.index[&block] {
                let mut members = Vec::new();
                while let Some(member) = state.stack.pop() {
                    state.on_stack.remove(&member);
                    members.push(member);
                    if member == block {
                        break;
                    }
                }
                let cyclic = members.len() > 1 || successors.contains(&block);
                for member in members {
                    state.components.insert(member, (state.count, cyclic));
                }
                state.count += 1;
            }
        }
    }
    state.components
}

/// Whether every read of `store`'s address comes after the store: later in
/// its block, in a block it dominates, or in a later unit, which the
/// topological order runs after it. Then an alias reads what the store
/// would have written.
///
/// A read before the store in the same unit that only feeds change
/// comparisons is the snapshot the store's partition takes of what it
/// writes: with the alias, the partition finds the copy unchanged, and the
/// source's writer marks the copy's readers (`Settle::copies`).
///
/// Only a partitioned settle relaxes the unread rule this way: there a
/// reader in a later partition loads a copy's target from memory, where the
/// single pass forwards the stored register.
fn reads_follow_store(facts: &GlobalIdentityFacts, store: &StoreCandidate) -> bool {
    let Some(loads) = &facts.settle_loads else {
        return false;
    };
    let address = store.address.absolute_addr();
    let Some(sites) = loads.sites.get(&address) else {
        return true;
    };
    sites
        .iter()
        .all(|&(eu_index, block, instruction_index, compare_only)| {
            if eu_index == usize::MAX {
                return false;
            }
            if eu_index != store.eu_index {
                return eu_index > store.eu_index;
            }
            if compare_only {
                return true;
            }
            if block == store.block {
                return instruction_index > store.instruction_index;
            }
            let dominators = &loads.immediate_dominators[eu_index];
            let mut current = block;
            while let Some(&parent) = dominators.get(&current) {
                if parent == store.block {
                    return true;
                }
                if parent == current {
                    return false;
                }
                current = parent;
            }
            false
        })
}

/// The registers of `eu` that are only the settle's change snapshots: every
/// use is a `NeCase` whose result decides nothing but whether to publish,
/// through `Or`s into a branch whose taken edge only stores `flags`. A case
/// comparison that controls design logic reads its operands like any load.
fn compare_only_registers(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    flags: AbsoluteAddr,
) -> HashSet<RegisterId> {
    enum Use<'a> {
        Instruction(&'a SIRInstruction<RegionedAbsoluteAddr>),
        Terminator(&'a SIRTerminator),
    }
    let mut users: HashMap<RegisterId, Vec<Use<'_>>> = HashMap::default();
    let mut uses = Vec::new();
    for block in eu.blocks.values() {
        for instruction in &block.instructions {
            uses.clear();
            instruction_uses(instruction, &mut uses);
            for &register in &uses {
                users
                    .entry(register)
                    .or_default()
                    .push(Use::Instruction(instruction));
            }
        }
        uses.clear();
        terminator_uses(&block.terminator, &mut uses);
        for &register in &uses {
            users
                .entry(register)
                .or_default()
                .push(Use::Terminator(&block.terminator));
        }
    }
    // A change in this comparison may skip only a silent flags update.
    // The taken edge must resume at the very block the other edge enters.
    let publishes_flags = |target: BlockId, resume: BlockId| {
        eu.blocks.get(&target).is_some_and(|block| {
            matches!(&block.terminator, SIRTerminator::Jump(join, args)
                if *join == resume && args.is_empty())
                && block
                    .instructions
                    .iter()
                    .all(|instruction| match instruction {
                        SIRInstruction::Imm(..) => true,
                        SIRInstruction::Store(address, _, _, _, triggers, sites) => {
                            address.region == STABLE_REGION
                                && address.absolute_addr() == flags
                                && triggers.is_empty()
                                && sites.is_empty()
                        }
                        _ => false,
                    })
        })
    };
    // Whether `register` only decides publishing; memoized, acyclic in SSA.
    fn decides_publishing(
        register: RegisterId,
        users: &HashMap<RegisterId, Vec<Use<'_>>>,
        publishes_flags: &dyn Fn(BlockId, BlockId) -> bool,
        memo: &mut HashMap<RegisterId, bool>,
    ) -> bool {
        if let Some(&known) = memo.get(&register) {
            return known;
        }
        memo.insert(register, false);
        let result = users.get(&register).is_some_and(|list| {
            list.iter().all(|user| match user {
                Use::Instruction(SIRInstruction::Binary(dst, _, BinaryOp::Or, _)) => {
                    decides_publishing(*dst, users, publishes_flags, memo)
                }
                Use::Terminator(SIRTerminator::Branch {
                    cond,
                    true_block,
                    false_block,
                }) => {
                    *cond == register
                        && true_block.1.is_empty()
                        && false_block.1.is_empty()
                        && publishes_flags(true_block.0, false_block.0)
                }
                _ => false,
            })
        });
        memo.insert(register, result);
        result
    }
    let mut memo = HashMap::default();
    let mut compared = HashSet::default();
    for (&register, list) in &users {
        let snapshot = list.iter().all(|user| {
            matches!(
                user,
                Use::Instruction(SIRInstruction::Binary(dst, _, BinaryOp::NeCase, _))
                    if decides_publishing(*dst, &users, &publishes_flags, &mut memo)
            )
        });
        if snapshot {
            compared.insert(register);
        }
    }
    compared
}

/// The immediate dominator of every block of `eu` reachable from its entry
/// through `successors_of`; the entry is its own.
fn immediate_dominators_with(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    successors_of: &dyn Fn(&SIRTerminator) -> Vec<BlockId>,
) -> HashMap<BlockId, BlockId> {
    let blocks = reverse_postorder_with(eu, successors_of);
    let indices = blocks
        .iter()
        .copied()
        .enumerate()
        .map(|(index, block)| (block, index))
        .collect::<HashMap<_, _>>();
    let mut predecessors = vec![Vec::new(); blocks.len()];
    for (index, block_id) in blocks.iter().enumerate() {
        if let Some(block) = eu.blocks.get(block_id) {
            for successor in successors_of(&block.terminator) {
                if let Some(&successor_index) = indices.get(&successor) {
                    predecessors[successor_index].push(index);
                }
            }
        }
    }
    let mut immediate_dominator = vec![None; blocks.len()];
    if blocks.is_empty() {
        return HashMap::default();
    }
    immediate_dominator[0] = Some(0);
    let mut changed = true;
    while changed {
        changed = false;
        for block in 1..blocks.len() {
            let mut defined = predecessors[block]
                .iter()
                .copied()
                .filter(|&predecessor| immediate_dominator[predecessor].is_some());
            let Some(mut new_dominator) = defined.next() else {
                continue;
            };
            for predecessor in defined {
                if let Some(intersection) =
                    intersect_dominators(predecessor, new_dominator, &immediate_dominator)
                {
                    new_dominator = intersection;
                }
            }
            if immediate_dominator[block] != Some(new_dominator) {
                immediate_dominator[block] = Some(new_dominator);
                changed = true;
            }
        }
    }
    immediate_dominator
        .into_iter()
        .enumerate()
        .filter_map(|(index, dominator)| Some((blocks[index], blocks[dominator?])))
        .collect()
}

fn identity_commit_is_profitable(
    original_store: &SIRInstruction<RegionedAbsoluteAddr>,
    destination: RegionedAbsoluteAddr,
    identity_source: RegionedAbsoluteAddr,
    source_register: RegisterId,
    width: usize,
    defs: &HashMap<RegisterId, &SIRInstruction<RegionedAbsoluteAddr>>,
    use_counts: &HashMap<RegisterId, usize>,
    register_map: &HashMap<RegisterId, RegisterType>,
    four_state: bool,
) -> bool {
    // Compare the existing lowering-calibrated costs, not a width threshold.
    // The removable side includes only definitions that become dead after the
    // Store's one source use disappears; shared definitions contribute zero.
    let removed_definition_cost = removable_definition_cost_after_removing_use(
        source_register,
        defs,
        use_counts,
        register_map,
        four_state,
    );
    let old_cost = estimate_clif_cost(original_store, register_map, four_state)
        .saturating_add(removed_definition_cost);
    let replacement = SIRInstruction::Commit(
        identity_source,
        destination,
        SIROffset::Static(0),
        width,
        Vec::new(),
    );
    let replacement_cost = estimate_clif_cost(&replacement, register_map, four_state);
    replacement_cost < old_cost
}

fn removable_definition_cost_after_removing_use(
    root: RegisterId,
    defs: &HashMap<RegisterId, &SIRInstruction<RegionedAbsoluteAddr>>,
    use_counts: &HashMap<RegisterId, usize>,
    register_map: &HashMap<RegisterId, RegisterType>,
    four_state: bool,
) -> usize {
    // Sparse reference-count simulation of the existing mark/sweep DCE. A
    // definition is charged only when every one of its uses is removed. This
    // handles shared and reconvergent DAGs without cloning the EU-sized count
    // table for every Store candidate.
    let mut removed_uses = HashMap::<RegisterId, usize>::default();
    let mut dead = HashSet::default();
    let mut work = vec![root];
    let mut operands = Vec::new();
    let mut cost = 0usize;

    while let Some(register) = work.pop() {
        let removed = removed_uses.entry(register).or_default();
        *removed = removed.saturating_add(1);
        let total = use_counts.get(&register).copied().unwrap_or(0);
        if total == 0 || *removed != total {
            continue;
        }
        let Some(instruction) = defs.get(&register).copied() else {
            // Block parameters and external values have no removable defining
            // instruction in this EU.
            continue;
        };
        if !dead.insert(register) {
            continue;
        }

        cost = cost.saturating_add(estimate_clif_cost(instruction, register_map, four_state));
        operands.clear();
        instruction_uses(instruction, &mut operands);
        work.extend(operands.iter().copied());
    }

    cost
}

fn register_use_counts(eu: &ExecutionUnit<RegionedAbsoluteAddr>) -> HashMap<RegisterId, usize> {
    let mut counts = HashMap::<RegisterId, usize>::default();
    let mut uses = Vec::new();
    for block in eu.blocks.values() {
        for instruction in &block.instructions {
            uses.clear();
            instruction_uses(instruction, &mut uses);
            for register in uses.iter().copied() {
                let count = counts.entry(register).or_default();
                *count = count.saturating_add(1);
            }
        }
        uses.clear();
        terminator_uses(&block.terminator, &mut uses);
        for register in uses.iter().copied() {
            let count = counts.entry(register).or_default();
            *count = count.saturating_add(1);
        }
    }
    counts
}

fn instruction_uses(
    instruction: &SIRInstruction<RegionedAbsoluteAddr>,
    uses: &mut Vec<RegisterId>,
) {
    instruction.for_each_use(|register| uses.push(register));
}

fn terminator_uses(terminator: &SIRTerminator, uses: &mut Vec<RegisterId>) {
    match terminator {
        SIRTerminator::Jump(_, arguments) => uses.extend(arguments.iter().copied()),
        SIRTerminator::Branch {
            cond,
            true_block,
            false_block,
        } => {
            uses.push(*cond);
            uses.extend(true_block.1.iter().copied());
            uses.extend(false_block.1.iter().copied());
        }
        SIRTerminator::Switch { selector, .. } => uses.push(*selector),
        SIRTerminator::Return | SIRTerminator::Error(_) => {}
    }
}

fn select_aliases(
    facts: &GlobalIdentityFacts,
    metadata: &HashMap<AbsoluteAddr, AddressMetadata>,
    blocked_aliases: &HashSet<AbsoluteAddr>,
    external: &ExternalAccesses,
    initial: &HashMap<AbsoluteAddr, Option<(num_bigint::BigUint, num_bigint::BigUint)>>,
    existing_aliases: &HashMap<AbsoluteAddr, AbsoluteAddr>,
    four_state: bool,
) -> HashMap<AbsoluteAddr, AbsoluteAddr> {
    let mut aliases = HashMap::default();
    if facts.unknown_accesses {
        return aliases;
    }

    // Store(B, identity_copy(A)): B must be globally unread and uniquely
    // written, or read only after its copy, while A must hold the copied
    // value from the copy on (`canonical_fixed_before`).
    let diagnostic = tracing::enabled!(target: "celox::alias", tracing::Level::DEBUG);
    let mut rejected = HashMap::<&'static str, usize>::default();
    for store in &facts.stores {
        let alias = store.address.absolute_addr();
        let Some(identity_source) = store.identity_source else {
            continue;
        };
        let canonical_address = identity_source.address;
        let canonical = canonical_address.absolute_addr();
        let reason = if alias == canonical {
            "self"
        } else if !store.shape_is_aliasable {
            "shape"
        } else if !store.effects_are_removable {
            "effects"
        } else if blocked_aliases.contains(&alias) {
            "blocked"
        } else if !initial_values_agree(initial, metadata, alias, canonical, four_state) {
            "initial"
        } else if external.read.contains(&alias) && external.written.contains(&canonical) {
            // An FF or process unit reading the copy expects the value the
            // settle left there, while another of them may have moved the
            // source since (a fused unit publishes FF values in place).
            "read-by-ff-of-ff-value"
        } else if existing_aliases.contains_key(&alias) {
            "existing"
        } else if !(is_unique_unread_alias(alias, &facts.accesses)
            || (facts
                .accesses
                .get(&alias)
                .is_some_and(|access| access.writes == 1)
                && reads_follow_store(facts, store)))
        {
            if facts
                .accesses
                .get(&alias)
                .is_some_and(|access| access.writes == 1)
            {
                "reads-precede"
            } else {
                "multi-writer"
            }
        } else if !canonical_fixed_before(facts, store, canonical) {
            "canonical-written"
        } else if !plan_treats_as_copy(facts, alias, canonical) {
            "not-plan-copy"
        } else if canonical_address.region != STABLE_REGION {
            "region"
        } else if !storage_is_compatible(
            alias,
            canonical,
            metadata,
            four_state,
            identity_source.z_preserving,
        ) {
            "storage"
        } else {
            aliases.insert(alias, canonical);
            "aliased"
        };
        if diagnostic {
            *rejected.entry(reason).or_default() += 1;
            tracing::trace!(target: "celox::alias", reason, alias = ?alias, canonical = ?canonical, "identity store");
        }
    }
    if diagnostic {
        let mut counts: Vec<_> = rejected.into_iter().collect();
        counts.sort_unstable();
        let plan_copies = facts.copies.as_ref().map_or(0, |copies| copies.len());
        tracing::debug!(target: "celox::alias", identity_stores = ?counts, plan_copies, "identity alias selection");
    }

    // Store(A, src), Store(B, src): RegisterIds are local to an EU, and the
    // same block parameter can carry different values across loop iterations.
    // Requiring the same block proves that both stores execute together with
    // the same dynamic source value.  The removed side must additionally be
    // effect-free and globally unread.
    let mut duplicate_groups =
        HashMap::<(usize, BlockId, RegisterId, usize), Vec<usize>>::default();
    for (index, store) in facts.stores.iter().enumerate() {
        let address = store.address.absolute_addr();
        if store.shape_is_aliasable
            && facts
                .accesses
                .get(&address)
                .is_some_and(|access| access.writes == 1)
            && !aliases.contains_key(&address)
            && !existing_aliases.contains_key(&address)
        {
            duplicate_groups
                .entry((store.eu_index, store.block, store.source, store.width))
                .or_default()
                .push(index);
        }
    }

    for members in duplicate_groups.values_mut() {
        if members.len() < 2 {
            continue;
        }
        // Prefer an address that is read somewhere as the retained canonical;
        // it could not be the removable side.  Address order makes the choice
        // deterministic when the access facts are otherwise equal.
        members.sort_unstable_by_key(|&index| {
            let address = facts.stores[index].address.absolute_addr();
            let unread = facts
                .accesses
                .get(&address)
                .is_none_or(|access| access.reads == 0);
            (unread, address)
        });
        let canonical = facts.stores[members[0]].address.absolute_addr();
        for &index in members.iter().skip(1) {
            let store = facts.stores[index];
            let alias = store.address.absolute_addr();
            if alias == canonical
                || aliases.contains_key(&alias)
                || !store.effects_are_removable
                || blocked_aliases.contains(&alias)
                || !initial_values_agree(initial, metadata, alias, canonical, four_state)
                || !is_unique_unread_alias(alias, &facts.accesses)
                || !storage_is_compatible(alias, canonical, metadata, four_state, true)
            {
                continue;
            }
            aliases.insert(alias, canonical);
        }
    }

    protect_external_reads(&mut aliases, existing_aliases, external);
    aliases
}

fn select_identity_commits(
    facts: &GlobalIdentityFacts,
    metadata: &HashMap<AbsoluteAddr, AddressMetadata>,
    existing_aliases: &HashMap<AbsoluteAddr, AbsoluteAddr>,
    selected_aliases: &HashMap<AbsoluteAddr, AbsoluteAddr>,
    four_state: bool,
) -> Vec<StoreCandidate> {
    // A Commit must not participate in either an already-established alias or
    // one selected above. In particular, the removable alias Store keeps its
    // old form until MemoryLayout validates and removes it.
    if facts.unknown_accesses {
        return Vec::new();
    }
    let alias_addresses = existing_aliases
        .iter()
        .chain(selected_aliases)
        .flat_map(|(&alias, &canonical)| [alias, canonical])
        .collect::<HashSet<_>>();

    facts
        .stores
        .iter()
        .copied()
        .filter(|store| {
            let Some(identity_source) = store.identity_source else {
                return false;
            };
            let source = identity_source.address;
            let source_absolute = source.absolute_addr();
            let destination_absolute = store.address.absolute_addr();
            store.shape_is_aliasable
                && store.effects_are_removable
                && source != store.address
                && !alias_addresses.contains(&source_absolute)
                && !alias_addresses.contains(&destination_absolute)
                && facts
                    .accesses
                    .get(&source_absolute)
                    .is_some_and(|access| access.writes == 0)
                && store.commit_is_profitable
                && commit_storage_is_compatible(
                    source_absolute,
                    destination_absolute,
                    store.width,
                    metadata,
                    four_state,
                    identity_source.z_preserving,
                )
        })
        .collect()
}

fn commit_storage_is_compatible(
    source: AbsoluteAddr,
    destination: AbsoluteAddr,
    width: usize,
    metadata: &HashMap<AbsoluteAddr, AddressMetadata>,
    four_state: bool,
    z_preserving: bool,
) -> bool {
    metadata
        .get(&source)
        .zip(metadata.get(&destination))
        .is_some_and(|(source_info, destination_info)| {
            source_info.width == width
                && destination_info.width == width
                && (!four_state
                    || (source_info.is_4state == destination_info.is_4state
                        && (!source_info.is_4state || z_preserving)))
        })
}

fn rewrite_identity_stores_as_commits(
    units: &mut [ExecutionUnit<RegionedAbsoluteAddr>],
    candidates: &[StoreCandidate],
) {
    for candidate in candidates {
        let Some(instruction) = units
            .get_mut(candidate.eu_index)
            .and_then(|unit| unit.blocks.get_mut(&candidate.block))
            .and_then(|block| block.instructions.get_mut(candidate.instruction_index))
        else {
            continue;
        };
        let SIRInstruction::Store(
            destination,
            SIROffset::Static(0),
            width,
            source_register,
            triggers,
            capture_sites,
        ) = instruction
        else {
            continue;
        };
        let Some(identity_source) = candidate.identity_source else {
            continue;
        };
        let source = identity_source.address;
        if *destination != candidate.address
            || *width != candidate.width
            || *source_register != candidate.source
            || !triggers.is_empty()
            || !capture_sites.is_empty()
        {
            continue;
        }
        *instruction = SIRInstruction::Commit(
            source,
            *destination,
            SIROffset::Static(0),
            *width,
            Vec::new(),
        );
    }
}

fn is_unique_unread_alias(
    address: AbsoluteAddr,
    accesses: &HashMap<AbsoluteAddr, AddressFacts>,
) -> bool {
    accesses
        .get(&address)
        .is_some_and(|access| access.writes == 1 && access.reads == 0)
}

fn storage_is_compatible(
    alias: AbsoluteAddr,
    canonical: AbsoluteAddr,
    metadata: &HashMap<AbsoluteAddr, AddressMetadata>,
    four_state: bool,
    z_preserving: bool,
) -> bool {
    metadata
        .get(&alias)
        .zip(metadata.get(&canonical))
        .is_some_and(|(alias_info, canonical_info)| {
            if !four_state || (!alias_info.is_4state && !canonical_info.is_4state) {
                alias_info.width <= canonical_info.width
            } else {
                alias_info.is_4state
                    && canonical_info.is_4state
                    && alias_info.width == canonical_info.width
                    && z_preserving
            }
        })
}

fn increment_saturating(value: &mut usize) {
    *value = value.saturating_add(1);
}

/// The addresses the FF and process units read and write, or `None` when
/// one of them may access any state.
fn ff_referenced_addresses(program: &OptimizationContext) -> Option<ExternalAccesses> {
    let mut addresses = ExternalAccesses::default();
    // Do not scan eval_comb_apply_ffs here.  Those units contain the complete
    // combinational graph as well as FF actions, so treating every address in
    // them as FF state disables identity aliasing for ordinary comb outputs.
    // The split FF forms below are retained even when the native fused form is
    // selected and therefore remain the authoritative FF-state inventory.
    let units = program
        .sir
        .updates
        .groups(celox_sir::UpdateEntry::Transition)
        .flat_map(|(_, units)| units)
        .chain(
            program
                .sir
                .updates
                .groups(celox_sir::UpdateEntry::Sample)
                .flat_map(|(_, units)| units),
        )
        .chain(
            program
                .sir
                .updates
                .groups(celox_sir::UpdateEntry::Publish)
                .flat_map(|(_, units)| units),
        )
        // A process kernel reads and writes state at times the
        // combinational schedule does not see, like an FF domain does.
        .chain(&program.sir.processes);
    for eu in units {
        for block in eu.blocks.values() {
            for inst in &block.instructions {
                match inst {
                    SIRInstruction::Load(_, address, _, _) => {
                        addresses.read.insert(address.absolute_addr());
                    }
                    SIRInstruction::Store(address, _, _, _, _, _) => {
                        addresses.written.insert(address.absolute_addr());
                    }
                    SIRInstruction::Commit(source, destination, _, _, _) => {
                        addresses.read.insert(source.absolute_addr());
                        addresses.written.insert(destination.absolute_addr());
                    }
                    // What an FF unit's call accesses is FF state too; a
                    // native kernel there may access any state, which the
                    // caller treats as blocking every alias.
                    other => {
                        for object in other.opaque_accessed_objects()? {
                            addresses.read.insert(object.absolute_addr());
                            addresses.written.insert(object.absolute_addr());
                        }
                    }
                }
            }
        }
    }
    Some(addresses)
}

/// The first instruction that can interrupt each block, or its error
/// terminator. A possible exit also leaves the normal successors reachable.
fn early_exits(eu: &ExecutionUnit<RegionedAbsoluteAddr>) -> HashMap<BlockId, usize> {
    eu.blocks
        .values()
        .filter_map(|block| {
            let stop = block
                .instructions
                .iter()
                .position(SIRInstruction::may_fail)
                .or_else(|| {
                    matches!(block.terminator, SIRTerminator::Error(_))
                        .then_some(block.instructions.len())
                })?;
            Some((block.id, stop))
        })
        .collect()
}

/// Blocks entered on every terminating path. They dominate all reachable
/// returns and all possible early exits. Within such a block the caller
/// must still check the store precedes its first possible exit.
///
/// A partitioned settle skips a partition only when its stores would write
/// what memory already holds, so for an identity copy the partition counts
/// as executed: its guard (a branch into a block that stores to
/// `settle_flags`) is treated as always taken.
fn must_execute_blocks(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    settle_flags: Option<AbsoluteAddr>,
    exits: &HashMap<BlockId, usize>,
) -> HashSet<BlockId> {
    let successors = |terminator: &SIRTerminator| guarded_successors(eu, settle_flags, terminator);
    let blocks = reverse_postorder_with(eu, &successors);
    if blocks.is_empty() {
        return HashSet::default();
    }
    let indices = blocks
        .iter()
        .copied()
        .enumerate()
        .map(|(index, block)| (block, index))
        .collect::<HashMap<_, _>>();
    let mut predecessors = vec![Vec::new(); blocks.len()];
    let mut terminals = Vec::new();
    let mut has_return = false;
    for (index, block_id) in blocks.iter().copied().enumerate() {
        let Some(block) = eu.blocks.get(&block_id) else {
            return HashSet::default();
        };
        let successors = successors(&block.terminator);
        let returns = matches!(block.terminator, SIRTerminator::Return);
        has_return |= returns;
        if returns || exits.contains_key(&block_id) {
            terminals.push(index);
        }
        for successor in successors {
            let Some(&successor_index) = indices.get(&successor) else {
                return HashSet::default();
            };
            predecessors[successor_index].push(index);
        }
    }
    let Some((&first_terminal, remaining_terminals)) =
        terminals.split_first().filter(|_| has_return)
    else {
        return HashSet::default();
    };

    let mut immediate_dominator = vec![None; blocks.len()];
    immediate_dominator[0] = Some(0);
    let mut changed = true;
    while changed {
        changed = false;
        for block in 1..blocks.len() {
            let mut defined_predecessors = predecessors[block]
                .iter()
                .copied()
                .filter(|&predecessor| immediate_dominator[predecessor].is_some());
            let Some(mut new_dominator) = defined_predecessors.next() else {
                continue;
            };
            for predecessor in defined_predecessors {
                let Some(intersection) =
                    intersect_dominators(predecessor, new_dominator, &immediate_dominator)
                else {
                    return HashSet::default();
                };
                new_dominator = intersection;
            }
            if immediate_dominator[block] != Some(new_dominator) {
                immediate_dominator[block] = Some(new_dominator);
                changed = true;
            }
        }
    }

    let mut common_dominator = first_terminal;
    for &terminal in remaining_terminals {
        let Some(intersection) =
            intersect_dominators(common_dominator, terminal, &immediate_dominator)
        else {
            return HashSet::default();
        };
        common_dominator = intersection;
    }

    let mut result = HashSet::default();
    loop {
        result.insert(blocks[common_dominator]);
        let Some(parent) = immediate_dominator[common_dominator] else {
            return HashSet::default();
        };
        if parent == common_dominator {
            break;
        }
        common_dominator = parent;
    }
    result
}

/// The successors of `terminator`, with the guard of a partition, or of a
/// group of partitions, taken: a partition is skipped only when its stores
/// would write what memory already holds. A partition's body clears its flag
/// in `settle_flags`; a group's body tests the flag of its first partition.
fn guarded_successors(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    settle_flags: Option<AbsoluteAddr>,
    terminator: &SIRTerminator,
) -> Vec<BlockId> {
    if let (
        Some(flags),
        SIRTerminator::Branch {
            true_block: (body, _),
            ..
        },
    ) = (settle_flags, terminator)
        && eu.blocks.get(body).is_some_and(|block| {
            block.instructions.iter().any(|instruction| {
                matches!(instruction, SIRInstruction::Store(address, ..) | SIRInstruction::Load(_, address, ..)
                    if address.region == STABLE_REGION && address.absolute_addr() == flags)
            })
        })
    {
        return vec![*body];
    }
    terminator_successors(terminator)
}

fn intersect_dominators(
    mut lhs: usize,
    mut rhs: usize,
    immediate_dominator: &[Option<usize>],
) -> Option<usize> {
    while lhs != rhs {
        while lhs > rhs {
            lhs = *immediate_dominator.get(lhs)?.as_ref()?;
        }
        while rhs > lhs {
            rhs = *immediate_dominator.get(rhs)?.as_ref()?;
        }
    }
    Some(lhs)
}

fn reverse_postorder_with(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    successors_of: &dyn Fn(&SIRTerminator) -> Vec<BlockId>,
) -> Vec<BlockId> {
    if !eu.blocks.contains_key(&eu.entry_block_id) {
        return Vec::new();
    }
    let mut seen = HashSet::default();
    let mut postorder = Vec::new();
    let mut stack = vec![(eu.entry_block_id, false)];
    while let Some((block_id, expanded)) = stack.pop() {
        if expanded {
            postorder.push(block_id);
            continue;
        }
        if !seen.insert(block_id) {
            continue;
        }
        let Some(block) = eu.blocks.get(&block_id) else {
            return Vec::new();
        };
        stack.push((block_id, true));
        let mut successors = successors_of(&block.terminator);
        successors.reverse();
        stack.extend(successors.into_iter().map(|successor| (successor, false)));
    }
    postorder.reverse();
    postorder
}

fn terminator_successors(terminator: &SIRTerminator) -> Vec<BlockId> {
    match terminator {
        SIRTerminator::Jump(target, _) => vec![*target],
        SIRTerminator::Branch {
            true_block,
            false_block,
            ..
        } => vec![true_block.0, false_block.0],
        SIRTerminator::Switch { cases, default, .. } => cases
            .iter()
            .map(|case| case.target)
            .chain(std::iter::once(*default))
            .collect(),
        SIRTerminator::Return | SIRTerminator::Error(_) => Vec::new(),
    }
}

/// Trace a register to determine if it's an identity copy of some address.
/// Returns the source address and whether the copy preserves raw four-state
/// bits (including Z vs X) without Z-normalizing ALU operations (`Shr`/`And`).
fn trace_identity_source(
    reg: RegisterId,
    expected_width: usize,
    defs: &HashMap<RegisterId, &SIRInstruction<RegionedAbsoluteAddr>>,
    register_map: &HashMap<RegisterId, RegisterType>,
) -> Option<IdentitySource> {
    if expected_width == 0 || register_map.get(&reg)?.width() != expected_width {
        return None;
    }
    let def = defs.get(&reg).copied()?;

    match def {
        // Direct Load: Store(B, Load(A)) where widths match
        SIRInstruction::Load(_, addr, SIROffset::Static(0), width) if *width == expected_width => {
            Some(IdentitySource {
                address: *addr,
                z_preserving: true,
            })
        }

        // Concat of sequential 1-bit Loads from same address (MSB first)
        SIRInstruction::Concat(_, args) if args.len() == expected_width => {
            trace_concat_identity(args, expected_width, defs, register_map)
        }

        // Concat of multi-bit chunks that together form an identity copy.
        // Pattern: Load(A,W) → Shr+And per chunk → Concat → Store(B,W)
        // (generated by atomize_logic_paths for array port glue)
        SIRInstruction::Concat(_, args) => {
            trace_concat_chunks_identity(args, expected_width, defs, register_map)
        }

        // Look through identity/cast
        SIRInstruction::Unary(_, UnaryOp::Ident, inner) => {
            trace_identity_source(*inner, expected_width, defs, register_map)
        }

        _ => None,
    }
}

/// Check if a Concat of multi-bit chunks forms an identity copy.
///
/// Pattern (generated by atomize for array port glue):
///   r0 = Load(A, 0, W)
///   r_lo = (r0 >> 0) & mask_lo
///   r_hi = (r0 >> K) & mask_hi
///   result = Concat([r_hi, r_lo])   // MSB first
fn trace_concat_chunks_identity(
    args: &[RegisterId],
    expected_width: usize,
    defs: &HashMap<RegisterId, &SIRInstruction<RegionedAbsoluteAddr>>,
    register_map: &HashMap<RegisterId, RegisterType>,
) -> Option<IdentitySource> {
    let mut chunks: Vec<(RegionedAbsoluteAddr, usize, usize, bool)> = Vec::new();
    for &arg in args {
        chunks.push(trace_chunk_source(arg, defs, register_map)?);
    }

    let source_addr = chunks.first()?.0;
    if !chunks
        .iter()
        .all(|(address, _, _, _)| *address == source_addr)
    {
        return None;
    }

    // Concat is MSB-first; chunks in reverse should tile [0, expected_width).
    let mut total_width = 0;
    let mut z_preserving = true;
    for (_, offset, width, chunk_z) in chunks.iter().rev() {
        if *offset != total_width {
            return None;
        }
        total_width += width;
        z_preserving &= *chunk_z;
    }
    if total_width != expected_width {
        return None;
    }

    Some(IdentitySource {
        address: source_addr,
        z_preserving,
    })
}

/// The interpreter treats an unrepresentable shift as an overshift. Its
/// low bits alone cannot identify a slice on a 32-bit target.
fn identity_shift(value: &SIRValue) -> Option<usize> {
    usize::try_from(sir_value_to_u64(value)?).ok()
}

/// Trace a single chunk: Load(A, off, w), Slice(Load(A), off, w), or (value >> shift) & mask.
fn trace_chunk_source(
    reg: RegisterId,
    defs: &HashMap<RegisterId, &SIRInstruction<RegionedAbsoluteAddr>>,
    register_map: &HashMap<RegisterId, RegisterType>,
) -> Option<(RegionedAbsoluteAddr, usize, usize, bool)> {
    let def = defs.get(&reg).copied()?;
    match def {
        SIRInstruction::Load(_, addr, SIROffset::Static(offset), width)
            if register_map.get(&reg)?.width() == *width =>
        {
            Some((*addr, *offset, *width, true))
        }
        SIRInstruction::Slice(_, src, slice_offset, width)
            if register_map.get(&reg)?.width() == *width =>
        {
            match defs.get(src).copied()? {
                SIRInstruction::Load(load, addr, SIROffset::Static(load_offset), load_width)
                    if register_map.get(load)?.width() == *load_width
                        && slice_offset
                            .checked_add(*width)
                            .is_some_and(|end| end <= *load_width) =>
                {
                    Some((*addr, load_offset.checked_add(*slice_offset)?, *width, true))
                }
                _ => None,
            }
        }
        // (src >> shift) & mask  or  src & mask  (shift=0) — normalizes Z to X.
        SIRInstruction::Binary(_, lhs, BinaryOp::And, mask_reg) => {
            let chunk_width = match defs.get(mask_reg).copied()? {
                SIRInstruction::Imm(_, v) => {
                    if !v.mask.to_u64_digits().is_empty() {
                        return None;
                    }
                    let bits = usize::try_from(v.payload.bits()).ok()?;
                    if bits == 0 {
                        return None;
                    }
                    let expected =
                        (num_bigint::BigUint::from(1u32) << bits) - num_bigint::BigUint::from(1u32);
                    if v.payload != expected {
                        return None;
                    }
                    bits
                }
                _ => return None,
            };
            if register_map.get(&reg)?.width() != chunk_width {
                return None;
            }

            match defs.get(lhs).copied()? {
                SIRInstruction::Load(load, addr, SIROffset::Static(load_offset), load_width)
                    if register_map.get(load)?.width() == *load_width
                        && *load_width >= chunk_width =>
                {
                    Some((*addr, *load_offset, chunk_width, false))
                }
                SIRInstruction::Binary(_, src, BinaryOp::Shr, shift_reg) => {
                    if register_map.get(lhs)?.width() < chunk_width {
                        return None;
                    }
                    let shift = match defs.get(shift_reg).copied()? {
                        SIRInstruction::Imm(_, v) => identity_shift(v)?,
                        _ => return None,
                    };
                    match defs.get(src).copied()? {
                        SIRInstruction::Load(
                            load,
                            addr,
                            SIROffset::Static(load_offset),
                            load_width,
                        ) if register_map.get(load)?.width() == *load_width
                            && shift
                                .checked_add(chunk_width)
                                .is_some_and(|end| end <= *load_width) =>
                        {
                            Some((*addr, load_offset.checked_add(shift)?, chunk_width, false))
                        }
                        _ => None,
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Check if a Concat's args form an identity copy: each arg at position i
/// loads bit (W-1-i) from the same address.
fn trace_concat_identity(
    args: &[RegisterId],
    width: usize,
    defs: &HashMap<RegisterId, &SIRInstruction<RegionedAbsoluteAddr>>,
    register_map: &HashMap<RegisterId, RegisterType>,
) -> Option<IdentitySource> {
    let mut source_addr: Option<RegionedAbsoluteAddr> = None;
    let mut z_preserving = true;

    for (i, &arg) in args.iter().enumerate() {
        if register_map.get(&arg)?.width() != 1 {
            return None;
        }
        let expected_bit = width - 1 - i; // MSB first in Concat
        let arg_def = defs.get(&arg).copied()?;

        let (addr, bit, arg_z) = match arg_def {
            // Direct 1-bit Load
            SIRInstruction::Load(_, addr, SIROffset::Static(offset), 1) => (*addr, *offset, true),

            // Direct 1-bit Slice of Load
            SIRInstruction::Slice(_, src, slice_offset, 1) => {
                let SIRInstruction::Load(load, addr, SIROffset::Static(load_offset), load_width) =
                    defs.get(src).copied()?
                else {
                    return None;
                };
                if register_map.get(load)?.width() != *load_width || *slice_offset >= *load_width {
                    return None;
                }
                (*addr, load_offset.checked_add(*slice_offset)?, true)
            }

            // Bit extract: (Load(A) >> K) & 1 — normalizes Z to X.
            SIRInstruction::Binary(_, shifted, BinaryOp::And, mask_reg) => {
                let mask_def = defs.get(mask_reg).copied()?;
                let SIRInstruction::Imm(_, mask_val) = mask_def else {
                    return None;
                };
                if sir_value_to_u64(mask_val)? != 1 {
                    return None;
                }

                match defs.get(shifted).copied()? {
                    SIRInstruction::Binary(_, src, BinaryOp::Shr, shift_reg) => {
                        if register_map.get(shifted)?.width() < 1 {
                            return None;
                        }
                        let SIRInstruction::Imm(_, sv) = defs.get(shift_reg).copied()? else {
                            return None;
                        };
                        let shift = identity_shift(sv)?;
                        // src must be a Load
                        let SIRInstruction::Load(load, addr, SIROffset::Static(0), load_width) =
                            defs.get(src).copied()?
                        else {
                            return None;
                        };
                        if register_map.get(load)?.width() != *load_width || shift >= *load_width {
                            return None;
                        }
                        (*addr, shift, false)
                    }
                    // No shift: bit 0
                    SIRInstruction::Load(load, addr, SIROffset::Static(0), load_width)
                        if register_map.get(load)?.width() == *load_width && *load_width >= 1 =>
                    {
                        (*addr, 0, false)
                    }
                    _ => return None,
                }
            }

            _ => return None,
        };

        if bit != expected_bit {
            return None;
        }
        z_preserving &= arg_z;

        match &source_addr {
            Some(a) if *a != addr => return None,
            None => source_addr = Some(addr),
            _ => {}
        }
    }

    source_addr.map(|address| IdentitySource {
        address,
        z_preserving,
    })
}

#[cfg(test)]
mod tests;
