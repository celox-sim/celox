//! Live mask-plane profiling, exclusion analysis (`U`), and monotonic startup
//! latch detection (`M`) for speculative two-state JIT.

use celox_design::{STABLE_REGION, StateAddr as AbsoluteAddr};
use celox_sir::{ExecutionUnit, RegisterId, SIRInstruction, SIROffset};
use num_traits::Zero;

use crate::backend::MemoryLayout;
use crate::ir::{LaidOutProgram, RegionedAbsoluteAddr};
use crate::{HashSet, SimulatorOptions};

use super::{is_pure_rtl_unit, is_rtl_callee_role};

/// Snapshot produced by sampling live four-state mask planes at a slot
/// boundary.
#[derive(Clone, Debug)]
pub(crate) struct SpeculativeProfile {
    /// Four-state objects (`layout.is_4states[a] == true`) currently observed
    /// with all-zero mask planes and eligible for two-state specialization.
    pub known_2s: HashSet<AbsoluteAddr>,
    /// Statically two-state objects (`layout.is_4states[a] == false`) plus
    /// `known_2s`, used to seed `known_two_state_registers_with_objects`.
    pub all_known_2s: HashSet<AbsoluteAddr>,
    /// Monotonic 1-bit two-state STABLE flags (such as `comb_fired` /
    /// `comb_initialized`) currently observed equal to `1`.
    pub monotonic_ones: HashSet<AbsoluteAddr>,
    /// Total number of eligible four-state objects considered.
    pub eligible_4s_count: usize,
}

fn collect_written_addrs(
    unit: &ExecutionUnit<RegionedAbsoluteAddr>,
    out: &mut HashSet<AbsoluteAddr>,
) {
    for block in unit.blocks.values() {
        for inst in &block.instructions {
            match inst {
                SIRInstruction::Store(addr, ..) => {
                    out.insert(addr.absolute_addr());
                }
                SIRInstruction::Commit(_, dst, ..) => {
                    out.insert(dst.absolute_addr());
                }
                _ => {}
            }
        }
    }
}

/// Exclusion metadata computed once per program.
///
/// Static `Initializer` and `Regular` processes (such as `logic x = 0;` or
/// `initial begin ... end`) that have already reached `ProcessStatus::Done`
/// before profiling can never execute again (unless a state restore occurs,
/// which independently triggers deoptimization), so their writes are excluded
/// only while those processes remain live.
pub(crate) struct ExclusionInfo {
    pub always_excluded: HashSet<AbsoluteAddr>,
    pub conditional_processes: Vec<(usize, Vec<AbsoluteAddr>)>,
    /// Four-state objects actually read or written by at least one pure-RTL
    /// execution unit (closed under physical offset aliasing). Limiting
    /// profiling to these avoids wasting scan time and distorting the
    /// `known_2s / eligible_4s` ratio on thousands of dead/elided wires.
    pub rtl_referenced: HashSet<AbsoluteAddr>,
}

/// Lightweight snapshot of live state bits captured on the simulation thread
/// so SIR exclusion/monotonic analysis and Tier 2 compilation run entirely on
/// the background compiler thread.
pub(crate) struct MemorySnapshot {
    /// `mask_start` byte offsets of 4-state `STABLE` objects whose mask plane
    /// was non-zero either at snapshot time or during earlier sampling.
    pub dirty_masks: HashSet<usize>,
    /// Process status byte offsets currently equal to `ProcessStatus::Done`.
    pub done_process_offsets: HashSet<usize>,
    /// Byte offsets of 1-bit two-state `STABLE` objects whose LSB is `1`.
    pub set_1bit_offsets: HashSet<usize>,
}

/// Build deduplicated `(mask_start, plane_size)` ranges directly from `layout`
/// (excluding large unpacked arrays `> 256` bytes so periodic transient-X
/// sampling never walks megabyte SRAMs).
pub(crate) fn build_fast_mask_ranges(layout: &MemoryLayout) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    for (&addr, &offset) in &layout.offsets {
        if !layout.is_4states.get(&addr).copied().unwrap_or(false) {
            continue;
        }
        let plane = layout.plane_size(&addr);
        if plane > 0 && plane <= 256 {
            ranges.push((offset.saturating_add(plane), plane));
        }
    }
    ranges.sort_unstable();
    ranges.dedup();
    ranges
}

/// Scan clean `ranges` in `memory` and record any `mask_start` byte offset
/// currently holding `X`/`Z` bits, removing it from `ranges` so subsequent
/// samples neither re-scan dirty masks nor perform `HashSet` probes.
pub(crate) fn accumulate_dirty_masks_from_ranges(
    memory: &[u8],
    ranges: &mut Vec<(usize, usize)>,
    dirty: &mut HashSet<usize>,
) {
    let mut i = 0;
    while i < ranges.len() {
        let (mask_start, plane) = ranges[i];
        let is_dirty = memory
            .get(mask_start..mask_start + plane)
            .is_some_and(|slice| slice.iter().any(|&b| b != 0));
        if is_dirty {
            dirty.insert(mask_start);
            ranges.swap_remove(i);
        } else {
            i += 1;
        }
    }
}

/// Capture a lightweight snapshot of live state mask planes, process statuses,
/// and 1-bit two-state flags without walking SIR.
pub(crate) fn capture_memory_snapshot(
    memory: &[u8],
    layout: &MemoryLayout,
    program: &LaidOutProgram,
    observed_dirty_masks: &HashSet<usize>,
) -> MemorySnapshot {
    let mut dirty_masks = observed_dirty_masks.clone();
    let mut scanned: HashSet<(usize, usize)> = HashSet::default();
    let mut set_1bit_offsets = HashSet::default();

    for (&addr, &offset) in &layout.offsets {
        let is_4s = layout.is_4states.get(&addr).copied().unwrap_or(false);
        if is_4s {
            let plane = layout.plane_size(&addr);
            if plane == 0 {
                continue;
            }
            let mask_start = offset.saturating_add(plane);
            if dirty_masks.contains(&mask_start) || !scanned.insert((mask_start, plane)) {
                continue;
            }
            if let Some(slice) = memory.get(mask_start..mask_start + plane)
                && slice.iter().any(|&b| b != 0)
            {
                dirty_masks.insert(mask_start);
            }
        } else if layout.widths.get(&addr).copied() == Some(1)
            && offset < memory.len()
            && (memory[offset] & 1) != 0
        {
            set_1bit_offsets.insert(offset);
        }
    }

    let done = celox_design::ProcessStatus::Done.code();
    let mut done_process_offsets = HashSet::default();
    for proc in &program.runtime.runtime_schema.processes {
        if let Some(&off) = layout.offsets.get(&proc.status)
            && memory.get(off).copied() == Some(done)
        {
            done_process_offsets.insert(off);
        }
    }

    MemorySnapshot {
        dirty_masks,
        done_process_offsets,
        set_1bit_offsets,
    }
}

/// Compute static exclusion info for `program` and `options`.
pub(crate) fn compute_exclusion_info(
    program: &LaidOutProgram,
    options: &SimulatorOptions,
) -> ExclusionInfo {
    let mut excluded = HashSet::default();
    let mut conditional_processes = Vec::new();
    let schema = &program.runtime.runtime_schema;
    let layout = program.layout();

    // 1. Every object written by any live process unit (including
    //    CompiledScheduler and any small RTL units inlined into it) or
    //    function. Initializer and Regular processes that can finish at time 0
    //    are checked dynamically against `ProcessStatus::Done` at profile time.
    for (idx, unit) in program.sir.processes.iter().enumerate() {
        if let Some(proc) = schema.processes.get(idx)
            && matches!(
                proc.kind,
                celox_design::ProcessKind::Initializer | celox_design::ProcessKind::Regular
            )
            && let Some(&status_offset) = layout.offsets.get(&proc.status)
        {
            let mut writes = HashSet::default();
            collect_written_addrs(unit, &mut writes);
            if !writes.is_empty() {
                conditional_processes.push((status_offset, writes.into_iter().collect()));
            }
        } else {
            collect_written_addrs(unit, &mut excluded);
        }
    }
    for func in &program.sir.functions {
        collect_written_addrs(&func.unit, &mut excluded);
    }

    // 2. Non-RTL scheduler callees (wait checks, process bodies, callees that
    //    invoke other callees, or callees with side-effectful calls).
    for (idx, callee) in program.scheduler_callees.iter().enumerate() {
        let role = program
            .scheduler_callee_roles
            .get(idx)
            .map(String::as_str)
            .unwrap_or("");
        let is_eligible_callee = is_rtl_callee_role(role)
            && is_pure_rtl_unit(callee)
            && !calls_any_scheduler_callee(callee);
        if !is_eligible_callee {
            collect_written_addrs(callee, &mut excluded);
        }
    }

    // 3. Any unspecializable RTL unit (contains CombCaptureEvent / Call /
    //    non-NativeMemoryOp ExternCall).
    for unit in &program.sir.updates.observe {
        if !is_pure_rtl_unit(unit) {
            collect_written_addrs(unit, &mut excluded);
        }
    }
    for event in program.sir.updates.events.values() {
        for unit in event.units() {
            if !is_pure_rtl_unit(unit) {
                collect_written_addrs(unit, &mut excluded);
            }
        }
    }

    // 4. Runtime-managed / non-RTL-written state objects.
    for site in &schema.nba_sites {
        excluded.insert(site.target);
        excluded.insert(site.value);
        if let Some(pending) = site.pending {
            excluded.insert(pending);
        }
    }
    for site in &schema.host_request_sites {
        for arg in &site.args {
            excluded.insert(arg.id);
        }
        for result in &site.results {
            excluded.insert(result.id);
        }
    }
    for &slot in &schema.time_slots {
        excluded.insert(slot);
    }
    for &(_, copy) in &schema.sample_shadows {
        excluded.insert(copy);
    }
    for &(_, counter) in &schema.occurrence_probes {
        excluded.insert(counter);
    }
    for watch in &schema.watches {
        for counter in [watch.changes, watch.rises, watch.falls]
            .into_iter()
            .flatten()
        {
            excluded.insert(counter);
        }
    }
    for proc in &schema.processes {
        excluded.insert(proc.status);
        excluded.insert(proc.delay);
        excluded.insert(proc.resume);
        if let Some(call_top) = proc.call_top {
            excluded.insert(call_top);
        }
    }
    if let Some(sched) = &schema.scheduler {
        let _ = sched.slots.clone().map(|addr| {
            excluded.insert(addr);
        });
    }
    let _ = options;
    // Do NOT exclude `design.events.ordered_events` / `events.aliases`: on real
    // ASIC CPUs (e.g. XuanTie-E902/E906), thousands of internal ICG clock-gating
    // wires live there and are driven by specialized `eval_comb`. Top-level
    // testbench/host-driven clocks are already excluded by step 1
    // (`sched_unit` / live `conditional_processes`), and external X writes
    // trigger `deopt_on_external_x`.
    if let Some(settle) = &schema.settle_partitions {
        excluded.insert(settle.flags);
    }

    close_under_aliases(&mut excluded, layout);
    // Collect all objects actually read or written by pure-RTL units so
    // `sample_profile` ignores dead/elided layout entries.
    let mut rtl_referenced: HashSet<AbsoluteAddr> = HashSet::default();
    let collect_rw = |unit: &ExecutionUnit<RegionedAbsoluteAddr>,
                      out: &mut HashSet<AbsoluteAddr>| {
        for block in unit.blocks.values() {
            for inst in &block.instructions {
                match inst {
                    SIRInstruction::Load(_, addr, ..) | SIRInstruction::Store(addr, ..) => {
                        out.insert(addr.absolute_addr());
                    }
                    SIRInstruction::Commit(src, dst, ..) => {
                        out.insert(src.absolute_addr());
                        out.insert(dst.absolute_addr());
                    }
                    _ => {}
                }
            }
        }
    };
    for unit in &program.sir.updates.observe {
        if is_pure_rtl_unit(unit) {
            collect_rw(unit, &mut rtl_referenced);
        }
    }
    for event in program.sir.updates.events.values() {
        for unit in event.units() {
            if is_pure_rtl_unit(unit) {
                collect_rw(unit, &mut rtl_referenced);
            }
        }
    }
    for (idx, callee) in program.scheduler_callees.iter().enumerate() {
        let role = program
            .scheduler_callee_roles
            .get(idx)
            .map(String::as_str)
            .unwrap_or("");
        if is_rtl_callee_role(role)
            && is_pure_rtl_unit(callee)
            && !calls_any_scheduler_callee(callee)
        {
            collect_rw(callee, &mut rtl_referenced);
        }
    }
    close_under_aliases(&mut rtl_referenced, layout);

    ExclusionInfo {
        always_excluded: excluded,
        conditional_processes,
        rtl_referenced,
    }
}

impl ExclusionInfo {
    /// Materialize the active exclusion set against a captured snapshot,
    /// skipping processes whose status slot already held `ProcessStatus::Done`.
    pub(crate) fn active_excluded_from_snapshot(
        &self,
        done_process_offsets: &HashSet<usize>,
        layout: &MemoryLayout,
    ) -> HashSet<AbsoluteAddr> {
        let mut excluded = self.always_excluded.clone();
        let mut added = false;
        for (status_offset, writes) in &self.conditional_processes {
            if !done_process_offsets.contains(status_offset) {
                for &addr in writes {
                    excluded.insert(addr);
                }
                added = true;
            }
        }
        if added {
            close_under_aliases(&mut excluded, layout);
        }
        excluded
    }
}

fn calls_any_scheduler_callee(unit: &ExecutionUnit<RegionedAbsoluteAddr>) -> bool {
    unit.blocks.values().any(|block| {
        block.instructions.iter().any(|inst| {
            matches!(
                inst,
                SIRInstruction::ExternCall { func, .. }
                    if celox_sir::extern_abi::native_kernel_index(*func)
                        .is_some_and(|idx| idx >= crate::scheduler::CALLEE_PLACEHOLDER)
            )
        })
    })
}

/// Close `set` under physical offset aliasing in `layout.offsets`.
pub(crate) fn close_under_aliases(set: &mut HashSet<AbsoluteAddr>, layout: &MemoryLayout) {
    if set.is_empty() {
        return;
    }
    let mut dirty_offsets: HashSet<usize> = HashSet::default();
    for addr in set.iter() {
        if let Some(&off) = layout.offsets.get(addr) {
            dirty_offsets.insert(off);
        }
    }
    for (&addr, &off) in &layout.offsets {
        if dirty_offsets.contains(&off) {
            set.insert(addr);
        }
    }
}

/// Identify 1-bit statically two-state `STABLE` flags (such as `comb_fired`
/// and `comb_initialized` used for `symbolic_star` startup) that are provably
/// monotonic `0 -> 1`: across the entire program, every write to the flag is a
/// static store of constant `1`.
pub(crate) fn collect_monotonic_candidates(
    program: &LaidOutProgram,
    excluded: &HashSet<AbsoluteAddr>,
) -> Vec<AbsoluteAddr> {
    let layout = program.layout();
    let mut seen_one_store: HashSet<AbsoluteAddr> = HashSet::default();
    let mut disqualified: HashSet<AbsoluteAddr> = HashSet::default();

    let inspect_unit = |unit: &ExecutionUnit<RegionedAbsoluteAddr>,
                        seen_one: &mut HashSet<AbsoluteAddr>,
                        bad: &mut HashSet<AbsoluteAddr>| {
        let mut imm_is_one: HashSet<RegisterId> = HashSet::default();
        for block in unit.blocks.values() {
            for inst in &block.instructions {
                if let SIRInstruction::Imm(dst, val) = inst
                    && val.mask.is_zero()
                    && val.payload.to_u64_digits().as_slice() == [1]
                {
                    imm_is_one.insert(*dst);
                }
            }
        }
        for block in unit.blocks.values() {
            for inst in &block.instructions {
                match inst {
                    SIRInstruction::Store(addr, offset, width, src, ..) => {
                        let abs = addr.absolute_addr();
                        if addr.region == STABLE_REGION
                            && matches!(offset, SIROffset::Static(0))
                            && *width == 1
                            && imm_is_one.contains(src)
                        {
                            seen_one.insert(abs);
                        } else {
                            bad.insert(abs);
                        }
                    }
                    SIRInstruction::Commit(_, dst, ..) => {
                        bad.insert(dst.absolute_addr());
                    }
                    _ => {}
                }
            }
        }
    };

    for unit in &program.sir.updates.observe {
        inspect_unit(unit, &mut seen_one_store, &mut disqualified);
    }
    for event in program.sir.updates.events.values() {
        for unit in event.units() {
            inspect_unit(unit, &mut seen_one_store, &mut disqualified);
        }
    }
    for unit in &program.sir.processes {
        inspect_unit(unit, &mut seen_one_store, &mut disqualified);
    }
    for func in &program.sir.functions {
        inspect_unit(func.unit_ref(), &mut seen_one_store, &mut disqualified);
    }
    for unit in &program.scheduler_callees {
        inspect_unit(unit, &mut seen_one_store, &mut disqualified);
    }

    // Disqualify any offset that aliases a disqualified or excluded address.
    close_under_aliases(&mut disqualified, layout);
    let mut excluded_offsets: HashSet<usize> = HashSet::default();
    for addr in excluded {
        if let Some(&off) = layout.offsets.get(addr) {
            excluded_offsets.insert(off);
        }
    }

    let mut candidates: Vec<AbsoluteAddr> = seen_one_store
        .into_iter()
        .filter(|addr| {
            !disqualified.contains(addr)
                && !excluded.contains(addr)
                && layout.widths.get(addr).copied() == Some(1)
                && !layout.is_4states.get(addr).copied().unwrap_or(false)
                && !layout.unpacked_arrays.contains_key(addr)
                && layout
                    .offsets
                    .get(addr)
                    .is_some_and(|off| !excluded_offsets.contains(off))
        })
        .collect();
    candidates.sort_unstable();
    candidates
}

trait FunctionUnitRef {
    fn unit_ref(&self) -> &ExecutionUnit<RegionedAbsoluteAddr>;
}

impl FunctionUnitRef for celox_sir::FunctionUnit<RegionedAbsoluteAddr> {
    fn unit_ref(&self) -> &ExecutionUnit<RegionedAbsoluteAddr> {
        &self.unit
    }
}

/// Build a [`SpeculativeProfile`] from a captured [`MemorySnapshot`]. Returns
/// `None` if too few eligible four-state objects are all-known (`mask == 0`).
pub(crate) fn profile_from_snapshot(
    snapshot: &MemorySnapshot,
    layout: &MemoryLayout,
    excluded: &HashSet<AbsoluteAddr>,
    rtl_referenced: &HashSet<AbsoluteAddr>,
    quarantined: &HashSet<AbsoluteAddr>,
    monotonic_candidates: &[AbsoluteAddr],
    min_ratio_pct: usize,
) -> Option<SpeculativeProfile> {
    if !layout.four_state {
        return None;
    }

    // Close quarantined addresses under physical offset aliasing.
    let mut quarantined_offsets: HashSet<usize> = HashSet::default();
    for addr in quarantined {
        if let Some(&off) = layout.offsets.get(addr) {
            quarantined_offsets.insert(off);
        }
    }

    let mut known_2s: HashSet<AbsoluteAddr> = HashSet::default();
    let mut all_known_2s: HashSet<AbsoluteAddr> = HashSet::default();
    let mut eligible_4s_count: usize = 0;

    for (&addr, &offset) in &layout.offsets {
        let is_4s = layout.is_4states.get(&addr).copied().unwrap_or(false);
        if !is_4s {
            all_known_2s.insert(addr);
            continue;
        }
        if excluded.contains(&addr) || !rtl_referenced.contains(&addr) {
            continue;
        }
        if quarantined_offsets.contains(&offset) {
            continue;
        }
        let plane_size = layout.plane_size(&addr);
        if plane_size == 0 {
            continue;
        }
        eligible_4s_count += 1;
        let mask_start = offset.saturating_add(plane_size);
        if !snapshot.dirty_masks.contains(&mask_start) {
            known_2s.insert(addr);
            all_known_2s.insert(addr);
        }
    }

    if eligible_4s_count == 0 || known_2s.is_empty() {
        return None;
    }
    if known_2s.len().saturating_mul(100) < eligible_4s_count.saturating_mul(min_ratio_pct) {
        return None;
    }

    let mut monotonic_ones = HashSet::default();
    for &addr in monotonic_candidates {
        if let Some(&offset) = layout.offsets.get(&addr)
            && snapshot.set_1bit_offsets.contains(&offset)
        {
            monotonic_ones.insert(addr);
        }
    }

    Some(SpeculativeProfile {
        known_2s,
        all_known_2s,
        monotonic_ones,
        eligible_4s_count,
    })
}
