//! Backend-independent planning of lane-partitioned kernels.
//!
//! Compiled backends turn every planned task into one generated function and
//! execute the tasks with [`celox_runtime::parallel::LanePool`].

use celox_runtime::parallel::LaneTaskSpec;
use celox_sir::LaneUnit;
use celox_sir_opt::parallel::LaneTask;

use crate::ir::{AbsoluteAddr, ExecutionUnit, LaidOutProgram, RegionedAbsoluteAddr};

/// The simulation phase a partitioned kernel implements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LaneKernelKind {
    /// The combinational settle.
    Comb,
    /// The FF update of one canonical event.
    Event(AbsoluteAddr),
    /// The combinational settle followed by one event's FF update, as one
    /// kernel: a lane starts its FF work as soon as the settle work it
    /// depends on is done instead of after every lane's settle.
    Fused(AbsoluteAddr),
}

/// One partitioned kernel with its concurrency plan.
pub(crate) struct PlannedLaneKernel<'a> {
    pub(crate) kind: LaneKernelKind,
    pub(crate) diagnostic_id: String,
    pub(crate) diagnostic_program: String,
    units: Vec<std::borrow::Cow<'a, LaneUnit<RegionedAbsoluteAddr>>>,
    pub(crate) tasks: Vec<LaneTask>,
    /// Index of an earlier planned kernel with the same units, whose
    /// compiled tasks this kernel reuses. Events that trigger the same FF
    /// units, such as a clock and an asynchronous reset of one domain, would
    /// otherwise compile identical code twice.
    pub(crate) same_as: Option<usize>,
}

impl<'a> PlannedLaneKernel<'a> {
    /// Link the final runtime schedule to the units from which it was made.
    pub(crate) fn trace_schedule(&self, hazard_level: &str) {
        if !tracing::enabled!(target: "celox::parallel", tracing::Level::TRACE) {
            return;
        }
        let schedule = &self.diagnostic_id;
        let program = &self.diagnostic_program;
        for (task, spec) in self.tasks.iter().enumerate() {
            tracing::trace!(target: "celox::parallel", event = "compiled_task", schedule, program, hazard_level,
                kind = ?self.kind, task, lane = spec.lane, units = ?spec.items,
                waits = ?spec.waits.iter().map(|wait| [wait.lane, wait.completed_tasks]).collect::<Vec<_>>(),
                sir = ?self.task_units(task));
        }
    }

    /// The kernel's units, which task items index.
    #[cfg(test)]
    pub(crate) fn units(&self) -> Vec<&ExecutionUnit<RegionedAbsoluteAddr>> {
        self.units.iter().map(|unit| &unit.unit).collect()
    }

    /// Units of one task, in execution order.
    pub(crate) fn task_units(&self, task: usize) -> Vec<&ExecutionUnit<RegionedAbsoluteAddr>> {
        self.tasks[task]
            .items
            .iter()
            .map(|&unit| &self.units[unit].unit)
            .collect()
    }

    /// Runtime form of the task table.
    pub(crate) fn task_specs(&self) -> Vec<LaneTaskSpec> {
        self.tasks
            .iter()
            .map(|task| LaneTaskSpec {
                lane: task.lane,
                waits: task
                    .waits
                    .iter()
                    .map(|wait| (wait.lane, wait.completed_tasks))
                    .collect(),
            })
            .collect()
    }
}

/// Maximum number of events for which eager `plan_lane_kernels` builds
/// `Fused(Comb + Event)` kernels when a compiled scheduler is present.
/// Compiled schedulers dispatch `Comb` and `Event` separately; building
/// `Fused` for 50+ gated-clock events causes O(events * comb) compile blowup.
const MAX_EAGER_FUSED_SCHEDULER_EVENTS: usize = 4;

/// Reject parallel plans whose cross-lane wait density is so high that
/// synchronization dominates computation in `ParallelPartition::Estimated` mode.
fn is_worthwhile_estimated_plan(
    tasks: &[LaneTask],
    units: &[&LaneUnit<RegionedAbsoluteAddr>],
    lanes: u32,
) -> bool {
    let waits: usize = tasks.iter().map(|task| task.waits.len()).sum();
    let max_cheap_waits = (lanes.max(1) as usize).saturating_mul(8);
    if waits <= max_cheap_waits {
        return true;
    }
    let total_insts: usize = units
        .iter()
        .map(|u| {
            u.unit
                .blocks
                .values()
                .map(|b| b.instructions.len())
                .sum::<usize>()
        })
        .sum();
    total_insts >= waits.saturating_mul(1024)
}

/// Plan every partitioned kernel of `laid_out`.
///
/// Kernels whose final dependencies leave all work in one lane are dropped:
/// their sequential function is faster.
#[cfg(test)]
pub(crate) fn plan_lane_kernels(
    laid_out: &LaidOutProgram,
    codegen: celox_sir_opt::parallel::CodegenFootprint,
) -> Result<(u32, Vec<PlannedLaneKernel<'_>>), crate::SimulatorError> {
    plan_lane_kernels_with_policy(laid_out, codegen, crate::ParallelPartition::Always)
}

/// Plan every partitioned kernel of `laid_out`, respecting `partition_policy`
/// for wait-density pruning.
pub(crate) fn plan_lane_kernels_with_policy(
    laid_out: &LaidOutProgram,
    codegen: celox_sir_opt::parallel::CodegenFootprint,
    partition_policy: crate::ParallelPartition,
) -> Result<(u32, Vec<PlannedLaneKernel<'_>>), crate::SimulatorError> {
    let Some(parallel) = &laid_out.sir.parallel else {
        return Ok((1, Vec::new()));
    };
    let lanes = parallel.lanes;
    let program = celox_runtime::parallel::new_diagnostic_id();
    if tracing::enabled!(target: "celox::parallel", tracing::Level::TRACE) {
        let layout = laid_out.layout();
        for (address, offset) in &layout.offsets {
            let source = laid_out
                .runtime()
                .design
                .variable(address)
                .map(|v| v.source_id);
            tracing::trace!(target: "celox::parallel", event = "signal", program, address = %address,
                source_address = source.map(|id| format!("AbsoluteAddr({}, {})", address.instance_id, id)).unwrap_or_default(),
                source_object = source.map(|id| id.0),
                name = laid_out.runtime().design.get_path(address), instance = address.instance_id.0,
                object = address.var_id.0, offset, width = layout.widths.get(address).copied().unwrap_or(0),
                working_offset = ?layout.working_offsets.get(address).map(|offset| layout.working_base_offset + offset),
                sparse_offset = ?layout.sparse_offsets.get(address).map(|offset| layout.sparse_base_offset + offset));
        }
    }
    if lanes < 2 {
        return Ok((1, Vec::new()));
    }
    let mut candidates: Vec<(
        LaneKernelKind,
        Vec<std::borrow::Cow<'_, LaneUnit<RegionedAbsoluteAddr>>>,
    )> = Vec::new();
    if !parallel.observe.is_empty() {
        candidates.push((
            LaneKernelKind::Comb,
            parallel
                .observe
                .iter()
                .map(std::borrow::Cow::Borrowed)
                .collect(),
        ));
    }
    let mut parallel_events = parallel.events.keys().copied().collect::<Vec<_>>();
    parallel_events.sort_unstable();
    for &event in &parallel_events {
        candidates.push((
            LaneKernelKind::Event(event),
            parallel.events[&event]
                .units()
                .map(std::borrow::Cow::Borrowed)
                .collect(),
        ));
    }
    // Fuse combinational settle and FF updates into a single cross-phase DAG
    // so lanes start FF evaluation as soon as their combinational inputs are
    // ready, avoiding two separate LanePool dispatches and barriers per cycle.
    // Skip eager fused explosion on large multi-clock compiled-scheduler SoCs
    // (which dispatch Comb and Event separately and never invoke Fused).
    let mut all_events: Vec<AbsoluteAddr> = laid_out
        .sir
        .updates
        .events
        .keys()
        .copied()
        .chain(parallel.events.keys().copied())
        .collect();
    all_events.sort_unstable();
    all_events.dedup();
    let allow_eager_fused = laid_out.runtime().runtime_schema.scheduler.is_none()
        || all_events.len() <= MAX_EAGER_FUSED_SCHEDULER_EVENTS;
    if allow_eager_fused {
        for event in all_events {
            if let Some(fused) = fused_lane_units(laid_out, parallel, event) {
                candidates.push((LaneKernelKind::Fused(event), fused));
            }
        }
    }
    let mut planned: Vec<PlannedLaneKernel<'_>> = Vec::new();
    let mut raw_inputs: Vec<Vec<std::borrow::Cow<'_, LaneUnit<RegionedAbsoluteAddr>>>> = Vec::new();
    for (kind, units) in candidates {
        let existing = raw_inputs.iter().position(|prev| *prev == units);
        let diagnostic_id = existing
            .map(|index| planned[index].diagnostic_id.clone())
            .unwrap_or_else(celox_runtime::parallel::new_diagnostic_id);
        let _diagnostic = tracing::trace_span!(target: "celox::parallel", "kernel_plan", program = program.as_str(), schedule = diagnostic_id.as_str(), hazard_level = "units", kind = ?kind, codegen = ?codegen).entered();
        if let Some(index) = existing {
            let tasks = planned[index].tasks.clone();
            let reused_units = planned[index].units.clone();
            planned.push(PlannedLaneKernel {
                kind,
                diagnostic_id,
                diagnostic_program: program.clone(),
                units: reused_units,
                tasks,
                same_as: Some(index),
            });
            raw_inputs.push(units);
            continue;
        }
        let unit_refs: Vec<&LaneUnit<RegionedAbsoluteAddr>> =
            units.iter().map(|u| u.as_ref()).collect();
        let mut tasks = celox_sir_opt::parallel::plan_parallel_kernel(
            &unit_refs,
            laid_out.layout(),
            lanes,
            codegen,
        )
        .map_err(|error| {
            crate::SimulatorError::from(crate::CodegenError::message(format!(
                "lane-partitioned kernel: {error}"
            )))
        })?;
        let mut owned_units = units.clone();
        let initial_waits: usize = tasks.iter().map(|task| task.waits.len()).sum();
        if initial_waits > 0 {
            let mut repcut_units: Vec<LaneUnit<RegionedAbsoluteAddr>> =
                unit_refs.iter().map(|&u| u.clone()).collect();
            let repcut_tasks = celox_sir_opt::parallel::apply_repcut_replication(
                &mut repcut_units,
                laid_out.layout(),
                lanes,
                codegen,
                celox_sir_opt::parallel::DEFAULT_REPCUT_BUDGET_PERCENT,
            )
            .map_err(|error| {
                crate::SimulatorError::from(crate::CodegenError::message(format!(
                    "lane-partitioned kernel repcut: {error}"
                )))
            })?;
            let repcut_waits: usize = repcut_tasks.iter().map(|task| task.waits.len()).sum();
            if repcut_waits < initial_waits {
                owned_units = repcut_units
                    .into_iter()
                    .map(std::borrow::Cow::Owned)
                    .collect();
                tasks = repcut_tasks;
            }
        }
        let used_lanes = tasks
            .iter()
            .map(|task| task.lane)
            .collect::<std::collections::BTreeSet<_>>();
        let final_refs: Vec<&LaneUnit<RegionedAbsoluteAddr>> =
            owned_units.iter().map(|u| u.as_ref()).collect();
        let worthwhile = partition_policy == crate::ParallelPartition::Always
            || is_worthwhile_estimated_plan(&tasks, &final_refs, lanes);
        tracing::debug!(
            "[parallel] kernel={kind:?} units={} tasks={} waits={} lanes={used_lanes:?} worthwhile={worthwhile}",
            units.len(),
            tasks.len(),
            tasks.iter().map(|task| task.waits.len()).sum::<usize>(),
        );
        if used_lanes.len() > 1 && worthwhile {
            planned.push(PlannedLaneKernel {
                kind,
                diagnostic_id,
                diagnostic_program: program.clone(),
                units: owned_units,
                tasks,
                same_as: None,
            });
            raw_inputs.push(units);
        }
    }
    Ok((lanes, planned))
}

/// Build the lane-unit list for a fused `Comb + Event` kernel when at least
/// one of the two phases is lane-partitioned in `parallel`.
fn fused_lane_units<'a>(
    laid_out: &'a LaidOutProgram,
    parallel: &'a celox_sir::ParallelSirProgram<AbsoluteAddr, RegionedAbsoluteAddr>,
    event: AbsoluteAddr,
) -> Option<Vec<std::borrow::Cow<'a, LaneUnit<RegionedAbsoluteAddr>>>> {
    let has_par_comb = !parallel.observe.is_empty();
    let par_event = parallel.events.get(&event);
    if !has_par_comb && par_event.is_none() {
        return None;
    }
    let mut fused: Vec<std::borrow::Cow<'a, LaneUnit<RegionedAbsoluteAddr>>> = Vec::new();
    if has_par_comb {
        fused.extend(parallel.observe.iter().map(std::borrow::Cow::Borrowed));
    } else {
        // Guarded partitioned settle units cannot safely run in a multi-cycle
        // fused loop whose parallel FF phase does not update settle flags.
        if laid_out.layout().settle.is_some() {
            return None;
        }
        fused.extend(
            laid_out
                .sir
                .updates
                .observe
                .iter()
                .map(|u| std::borrow::Cow::Owned(LaneUnit::new(0, u.clone()))),
        );
    }
    if let Some(kernel) = par_event {
        fused.extend(kernel.units().map(std::borrow::Cow::Borrowed));
    } else {
        let ff_units = laid_out
            .sir
            .updates
            .at(&event, celox_sir::UpdateEntry::Transition)?;
        if ff_units.is_empty() {
            return None;
        }
        fused.extend(
            ff_units
                .iter()
                .map(|u| std::borrow::Cow::Owned(LaneUnit::new(0, u.clone()))),
        );
    }
    (!fused.is_empty()).then_some(fused)
}

/// Correlate runtime activity weights (either per-unit directly or per
/// partitioned-settle partition via `layout.settle.objects`) onto `units`.
fn correlate_settle_weights(
    units: &[&ExecutionUnit<RegionedAbsoluteAddr>],
    layout: &crate::backend::MemoryLayout,
    weights: &[u64],
) -> Option<Vec<u64>> {
    if weights.is_empty() {
        return None;
    }
    if let Some(settle) = layout.settle.as_ref()
        && weights.len() == settle.partitions
    {
        let mut mapped = vec![0u64; units.len()];
        let mut any_nonzero = false;
        for (idx, unit) in units.iter().enumerate() {
            let mut best = 0u64;
            for inst in unit.blocks.values().flat_map(|b| &b.instructions) {
                let addr = match inst {
                    celox_sir::SIRInstruction::Load(_, a, ..)
                    | celox_sir::SIRInstruction::Store(a, ..) => Some(a),
                    celox_sir::SIRInstruction::Commit(src, ..) => Some(src),
                    _ => None,
                };
                if let Some(addr) = addr
                    && addr.region == celox_design::STABLE_REGION
                    && let Some(&offset) = layout.offsets.get(&addr.absolute_addr())
                {
                    let pos = settle.objects.partition_point(|obj| obj.end <= offset);
                    if let Some(obj) = settle.objects.get(pos)
                        && obj.start <= offset
                        && offset < obj.end
                    {
                        for &p in &obj.partitions {
                            if let Some(&runs) = weights.get(p as usize) {
                                best = best.max(runs);
                            }
                        }
                    }
                }
            }
            if best > 0 {
                any_nonzero = true;
            }
            mapped[idx] = best;
        }
        if any_nonzero {
            return Some(mapped);
        }
    }
    if weights.len() == units.len() && weights.iter().any(|&w| w > 0) {
        return Some(weights.to_vec());
    }
    None
}

/// Plan one partitioned kernel on demand for Tier 3 lazy parallel JIT.
///
/// Prefers pre-lowered `sir.parallel` lane units when present (remapping to
/// `target_lanes` if Online PGO selected fewer lanes than originally built, or
/// repartitioning them with live activity weights when `pgo_weights` are
/// supplied), and falls back to the Post-Opt SIR partitioner over
/// already-optimized sequential SIR units when `sir.parallel` is absent.
pub(crate) fn plan_single_lane_kernel<'a>(
    laid_out: &'a LaidOutProgram,
    kind: LaneKernelKind,
    target_lanes: u32,
    pgo_weights: Option<&[u64]>,
    codegen: celox_sir_opt::parallel::CodegenFootprint,
) -> Result<Option<PlannedLaneKernel<'a>>, crate::SimulatorError> {
    let target_lanes = target_lanes.max(1);
    if target_lanes < 2 {
        return Ok(None);
    }
    let program = celox_runtime::parallel::new_diagnostic_id();
    let diagnostic_id = celox_runtime::parallel::new_diagnostic_id();
    let layout = laid_out.layout();

    // First try pre-lowered parallel units when present.
    if let Some(parallel) = &laid_out.sir.parallel
        && parallel.lanes >= 2
    {
        let raw: Option<Vec<std::borrow::Cow<'a, LaneUnit<RegionedAbsoluteAddr>>>> = match kind {
            LaneKernelKind::Comb => (!parallel.observe.is_empty()).then(|| {
                parallel
                    .observe
                    .iter()
                    .map(std::borrow::Cow::Borrowed)
                    .collect()
            }),
            LaneKernelKind::Event(event) => parallel
                .events
                .get(&event)
                .map(|kernel| kernel.units().map(std::borrow::Cow::Borrowed).collect()),
            LaneKernelKind::Fused(event) => fused_lane_units(laid_out, parallel, event),
        };
        if let Some(raw) = raw {
            // If live Online PGO settle weights are available, repartition the
            // parallel units using those activity weights + RepCut.
            if let Some(weights) = pgo_weights {
                let eu_refs: Vec<&ExecutionUnit<RegionedAbsoluteAddr>> =
                    raw.iter().map(|u| &u.unit).collect();
                if eu_refs.len() >= 2
                    && let Some(unit_weights) = correlate_settle_weights(&eu_refs, layout, weights)
                    && let Some((assigned_units, tasks)) =
                        celox_sir_opt::parallel::partition_sir_units(
                            &eu_refs,
                            layout,
                            target_lanes,
                            Some(&unit_weights),
                            codegen,
                        )
                        .map_err(|error| {
                            crate::SimulatorError::from(crate::CodegenError::message(format!(
                                "tier3 pgo parallel partition: {error}"
                            )))
                        })?
                {
                    let used_lanes = tasks
                        .iter()
                        .map(|task| task.lane)
                        .collect::<std::collections::BTreeSet<_>>();
                    if used_lanes.len() > 1 {
                        return Ok(Some(PlannedLaneKernel {
                            kind,
                            diagnostic_id,
                            diagnostic_program: program,
                            units: assigned_units
                                .into_iter()
                                .map(std::borrow::Cow::Owned)
                                .collect(),
                            tasks,
                            same_as: None,
                        }));
                    }
                }
            }
            let mut distinct_lanes: Vec<u32> = raw.iter().map(|u| u.lane).collect();
            distinct_lanes.sort_unstable();
            distinct_lanes.dedup();
            let needs_remap = distinct_lanes
                .iter()
                .enumerate()
                .any(|(i, &lane)| lane as usize != i)
                || distinct_lanes.len() as u32 > target_lanes;
            let mut units: Vec<std::borrow::Cow<'a, LaneUnit<RegionedAbsoluteAddr>>> =
                if !needs_remap {
                    raw
                } else {
                    // Compact distinct lanes into `0..distinct_lanes.len()` first
                    // so sparse assignments like `{0, 2}` map to `{0, 1}` instead
                    // of colliding modulo `target_lanes`, then fold into `0..target_lanes`.
                    raw.into_iter()
                        .map(|unit| {
                            let dense = distinct_lanes
                                .binary_search(&unit.lane)
                                .expect("lane in distinct_lanes")
                                as u32;
                            std::borrow::Cow::Owned(LaneUnit::new(
                                dense % target_lanes,
                                unit.into_owned().unit,
                            ))
                        })
                        .collect()
                };
            let refs: Vec<&LaneUnit<RegionedAbsoluteAddr>> =
                units.iter().map(|u| u.as_ref()).collect();
            let lanes = (distinct_lanes.len() as u32).min(target_lanes).max(1);
            let mut tasks =
                celox_sir_opt::parallel::plan_parallel_kernel(&refs, layout, lanes, codegen)
                    .map_err(|error| {
                        crate::SimulatorError::from(crate::CodegenError::message(format!(
                            "tier3 lane-partitioned kernel: {error}"
                        )))
                    })?;
            let initial_waits: usize = tasks.iter().map(|task| task.waits.len()).sum();
            if initial_waits > 0 {
                let mut repcut_units: Vec<LaneUnit<RegionedAbsoluteAddr>> =
                    units.iter().map(|u| u.as_ref().clone()).collect();
                let repcut_tasks = celox_sir_opt::parallel::apply_repcut_replication(
                    &mut repcut_units,
                    layout,
                    lanes,
                    codegen,
                    celox_sir_opt::parallel::DEFAULT_REPCUT_BUDGET_PERCENT,
                )
                .map_err(|error| {
                    crate::SimulatorError::from(crate::CodegenError::message(format!(
                        "tier3 repcut kernel: {error}"
                    )))
                })?;
                let repcut_waits: usize = repcut_tasks.iter().map(|task| task.waits.len()).sum();
                if repcut_waits < initial_waits {
                    units = repcut_units
                        .into_iter()
                        .map(std::borrow::Cow::Owned)
                        .collect();
                    tasks = repcut_tasks;
                }
            }
            let used_lanes = tasks
                .iter()
                .map(|task| task.lane)
                .collect::<std::collections::BTreeSet<_>>();
            let final_refs: Vec<&LaneUnit<RegionedAbsoluteAddr>> =
                units.iter().map(|u| u.as_ref()).collect();
            if used_lanes.len() > 1 && is_worthwhile_estimated_plan(&tasks, &final_refs, lanes) {
                return Ok(Some(PlannedLaneKernel {
                    kind,
                    diagnostic_id,
                    diagnostic_program: program,
                    units,
                    tasks,
                    same_as: None,
                }));
            }
        }
    }

    // Post-Opt SIR partitioner fallback (used when `sir.parallel` is None).
    let sequential: Vec<&ExecutionUnit<RegionedAbsoluteAddr>> = match kind {
        LaneKernelKind::Comb => laid_out.sir.updates.observe.iter().collect(),
        LaneKernelKind::Event(event) => laid_out
            .sir
            .updates
            .at(&event, celox_sir::UpdateEntry::Transition)
            .map(|units| units.iter().collect())
            .unwrap_or_default(),
        LaneKernelKind::Fused(event) => {
            let Some(ff_units) = laid_out
                .sir
                .updates
                .at(&event, celox_sir::UpdateEntry::Transition)
            else {
                return Ok(None);
            };
            laid_out
                .sir
                .updates
                .observe
                .iter()
                .chain(ff_units.iter())
                .collect()
        }
    };
    if sequential.len() < 2 {
        return Ok(None);
    }
    let mapped_weights =
        pgo_weights.and_then(|weights| correlate_settle_weights(&sequential, layout, weights));
    let Some((assigned_units, tasks)) = celox_sir_opt::parallel::partition_sir_units(
        &sequential,
        layout,
        target_lanes,
        mapped_weights.as_deref(),
        codegen,
    )
    .map_err(|error| {
        crate::SimulatorError::from(crate::CodegenError::message(format!(
            "post-opt sir parallel partition: {error}"
        )))
    })?
    else {
        return Ok(None);
    };
    let used_lanes = tasks
        .iter()
        .map(|task| task.lane)
        .collect::<std::collections::BTreeSet<_>>();
    if used_lanes.len() <= 1 {
        return Ok(None);
    }
    Ok(Some(PlannedLaneKernel {
        kind,
        diagnostic_id,
        diagnostic_program: program,
        units: assigned_units
            .into_iter()
            .map(std::borrow::Cow::Owned)
            .collect(),
        tasks,
        same_as: None,
    }))
}

/// Runtime selection policy for a compiled program.
pub(crate) fn kernel_selection(
    options: &crate::SimulatorOptions,
) -> celox_runtime::parallel::KernelSelection {
    if options.optimize_options.parallel_partition() == crate::ParallelPartition::Always {
        celox_runtime::parallel::KernelSelection::Parallel
    } else {
        celox_runtime::parallel::KernelSelection::Measured
    }
}

/// A kernel whose partitioned and sequential implementations compete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LaneKernelSlot {
    Comb,
    Event(usize),
    /// Combinational settle followed by one event, against the fused
    /// sequential function.
    Fused(usize),
}

/// Per-kernel selection state of one simulator instance.
#[derive(Debug, Default)]
pub(crate) struct LaneSelectors {
    comb: Option<celox_runtime::parallel::KernelSelector>,
    events: Vec<Option<celox_runtime::parallel::KernelSelector>>,
    fused: Vec<Option<celox_runtime::parallel::KernelSelector>>,
}

impl LaneSelectors {
    /// Account for `calls` executions of a kernel's decided implementation
    /// that ran without going through [`run_selected`], such as a native
    /// tick loop.
    pub(crate) fn advance(&mut self, slot: LaneKernelSlot, calls: u64) {
        let entry = match slot {
            LaneKernelSlot::Comb => self.comb.as_mut(),
            LaneKernelSlot::Event(id) => self.events.get_mut(id).and_then(Option::as_mut),
            LaneKernelSlot::Fused(id) => self.fused.get_mut(id).and_then(Option::as_mut),
        };
        if let Some(selector) = entry {
            selector.advance(calls);
        }
    }

    /// The settled choice of one kernel, if its selector has decided.
    #[cfg(test)]
    pub(crate) fn decided(
        &self,
        slot: LaneKernelSlot,
    ) -> Option<celox_runtime::parallel::KernelChoice> {
        let entry = match slot {
            LaneKernelSlot::Comb => self.comb.as_ref(),
            LaneKernelSlot::Event(id) => self.events.get(id).and_then(Option::as_ref),
            LaneKernelSlot::Fused(id) => self.fused.get(id).and_then(Option::as_ref),
        };
        entry.and_then(celox_runtime::parallel::KernelSelector::decided)
    }

    /// Return the settled choice and maximum batch size before recalibration,
    /// initializing the selector according to `selection` if needed.
    pub(crate) fn batch_choice(
        &mut self,
        slot: LaneKernelSlot,
        selection: celox_runtime::parallel::KernelSelection,
    ) -> Option<(celox_runtime::parallel::KernelChoice, u64)> {
        self.selector(slot, selection).batch_choice()
    }

    fn selector(
        &mut self,
        slot: LaneKernelSlot,
        selection: celox_runtime::parallel::KernelSelection,
    ) -> &mut celox_runtime::parallel::KernelSelector {
        let entry = match slot {
            LaneKernelSlot::Comb => &mut self.comb,
            LaneKernelSlot::Event(id) | LaneKernelSlot::Fused(id) => {
                let table = if matches!(slot, LaneKernelSlot::Event(_)) {
                    &mut self.events
                } else {
                    &mut self.fused
                };
                if table.len() <= id {
                    table.resize_with(id + 1, || None);
                }
                &mut table[id]
            }
        };
        entry.get_or_insert_with(|| celox_runtime::parallel::KernelSelector::new(selection))
    }
}

/// Run one kernel through its selector, timing it while the selector
/// calibrates.
pub(crate) fn run_selected<B, R>(
    backend: &mut B,
    selectors: impl Fn(&mut B) -> &mut LaneSelectors,
    slot: LaneKernelSlot,
    selection: celox_runtime::parallel::KernelSelection,
    parallel: impl FnOnce(&mut B) -> R,
    sequential: impl FnOnce(&mut B) -> R,
) -> R {
    use celox_runtime::parallel::KernelChoice;
    // A capture subscriber can open a bounded window before work starts,
    // without tracing worker tasks during selector calibration.
    let _capture_scope =
        tracing::trace_span!(target: "celox::parallel::call", "kernel_selection").entered();
    tracing::trace!(target: "celox::parallel::call", event = "kernel_call", slot = ?slot);
    let (choice, timed) = selectors(backend).selector(slot, selection).next();
    let diagnostic = tracing::enabled!(target: "celox::parallel", tracing::Level::TRACE);
    let start = (timed || diagnostic).then(std::time::Instant::now);
    let result = match choice {
        KernelChoice::Parallel => parallel(backend),
        KernelChoice::Sequential => sequential(backend),
    };
    let selector = selectors(backend).selector(slot, selection);
    if diagnostic {
        tracing::trace!(target: "celox::parallel", event = "kernel_choice", slot = ?slot,
            choice = ?choice, calibrating = timed,
            elapsed_ns = start.map_or(0, |start| start.elapsed().as_nanos() as u64));
    }
    match start {
        Some(start) if timed => {
            let nanos = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
            selector.record(choice, nanos);
            if let Some(decision) = selector.decided() {
                tracing::debug!(target: "celox::parallel::selection", event = "selector_slot",
                    selector = selector.diagnostic_id(), slot = ?slot, decision = ?decision);
            }
        }
        _ => selector.advance(1),
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use celox_runtime::parallel::KernelSelection;

    #[test]
    fn selector_identity_survives_table_growth_and_is_unique_per_simulator() {
        let mut seen = fxhash::FxHashSet::default();
        for _ in 0..2 {
            let mut selectors = LaneSelectors::default();
            for slot in [LaneKernelSlot::Event(0), LaneKernelSlot::Fused(0)] {
                let id = selectors
                    .selector(slot, KernelSelection::Measured)
                    .diagnostic_id()
                    .to_owned();
                assert!(seen.insert(id.clone()));
                // Grow both tables after recording the first slot's identity.
                for index in 1..64 {
                    selectors.selector(LaneKernelSlot::Event(index), KernelSelection::Measured);
                    selectors.selector(LaneKernelSlot::Fused(index), KernelSelection::Measured);
                }
                while selectors.decided(slot).is_none() {
                    run_selected(
                        &mut selectors,
                        |selectors| selectors,
                        slot,
                        KernelSelection::Measured,
                        |_| (),
                        |_| (),
                    );
                }
                assert_eq!(
                    selectors
                        .selector(slot, KernelSelection::Measured)
                        .diagnostic_id(),
                    id
                );
            }
        }
    }
}
