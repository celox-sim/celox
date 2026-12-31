//! Lane-partitioned kernels of the native backend.
//!
//! Every task of a partitioned kernel is compiled into its own function. The
//! functions of one lane share a private spill/scratch arena placed after the
//! arenas of all lower lanes, so concurrently running tasks never share
//! native temporary storage. Lane 0 reuses the ordinary arena: it runs on the
//! dispatching thread, and no sequential kernel runs during a partitioned one.

#[expect(
    clippy::disallowed_types,
    reason = "cross-thread: scoped lane-task compile threads in compile_jobs claim the next job index from this shared counter"
)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use celox_runtime::parallel::{LaneSchedule, LaneTaskRunner, LaneTaskSpec};
use celox_sir_opt::parallel::Footprint;
use serde::{Deserialize, Serialize};

use super::backend::{
    CompiledNativeFunction, NativeCodeEntry, NativeCodeSymbol, NativeMergeKind, NativeSimFunc,
    append_native_code, codegen_message, compile_unit_refs_inspected, native_function_at,
};
use super::jit_mem;
use crate::backend::compile_cancel::CompileCancel;
use crate::backend::lanes::LaneKernelKind;
use crate::ir::{AbsoluteAddr, LaidOutProgram};
use crate::{HashMap, SimulatorError, SimulatorOptions};

/// Alignment of the first arena of each lane.
const LANE_ARENA_ALIGN: usize = celox_state_layout::LANE_SEGMENT_ALIGN;

/// Packed-image form of every partitioned kernel.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct NativeLaneImage {
    pub(super) lanes: u32,
    pub(super) comb: Option<NativeLaneKernelImage>,
    /// Kernels of canonical events, sorted by address.
    pub(super) events: Vec<(AbsoluteAddr, NativeLaneKernelImage)>,
    /// Settle-plus-event kernels of canonical events, sorted by address.
    pub(super) fused: Vec<(AbsoluteAddr, NativeLaneKernelImage)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct NativeLaneKernelImage {
    // Keep the wire format unchanged; loading an image starts a fresh identity.
    #[serde(skip, default = "celox_runtime::parallel::new_diagnostic_id")]
    diagnostic_id: String,
    pub(super) tasks: Vec<LaneTaskSpec>,
    /// Image offset of every task function.
    pub(super) offsets: Vec<usize>,
}

impl NativeLaneImage {
    pub(super) fn kernels(&self) -> impl Iterator<Item = &NativeLaneKernelImage> {
        self.comb.iter().chain(
            self.events
                .iter()
                .chain(&self.fused)
                .map(|(_, kernel)| kernel),
        )
    }

    pub(super) fn validate(
        &self,
        entry_offsets: &crate::HashSet<usize>,
        events: &HashMap<AbsoluteAddr, impl Sized>,
    ) -> Result<(), String> {
        if self.lanes < 2 || self.lanes > crate::MAX_SIMULATION_THREADS {
            return Err(format!("invalid lane count {}", self.lanes));
        }
        for kernel in self.kernels() {
            if kernel.tasks.len() != kernel.offsets.len() || kernel.tasks.is_empty() {
                return Err("lane kernel task table is malformed".into());
            }
            if kernel
                .offsets
                .iter()
                .any(|offset| !entry_offsets.contains(offset))
            {
                return Err("a lane task offset does not name an image entry".into());
            }
            LaneSchedule::new(self.lanes, kernel.tasks.clone())
                .map_err(|error| format!("invalid lane schedule: {error}"))?;
        }
        if self
            .events
            .iter()
            .chain(&self.fused)
            .any(|(event, _)| !events.contains_key(event))
        {
            return Err("a lane kernel names an unknown event".into());
        }
        Ok(())
    }
}

/// One partitioned kernel whose task functions are compiled but not packed.
pub(super) struct CompiledLaneKernel {
    diagnostic_id: String,
    tasks: Vec<LaneTaskSpec>,
    functions: Vec<CompiledNativeFunction>,
}

/// Every partitioned kernel of a program, compiled.
pub(super) struct CompiledLaneKernels {
    lanes: u32,
    /// Distinct compiled kernels. Kernels with the same units share one.
    kernels: Vec<CompiledLaneKernel>,
    /// The phase each kernel implements, with the index of its compiled form.
    slots: Vec<(LaneKernelKind, usize)>,
}

/// Alignment of the first task function of each lane in the packed image, so
/// a lane's code shares no cache line with another lane's.
const LANE_CODE_ALIGN: usize = 64;

impl CompiledLaneKernels {
    pub(super) fn functions(&self) -> impl Iterator<Item = &CompiledNativeFunction> {
        self.kernels.iter().flat_map(|kernel| &kernel.functions)
    }

    /// Append every task function to the packed image.
    ///
    /// The tasks of one lane are packed contiguously in the order the lane
    /// runs them, so each lane streams through its own region of code
    /// instead of skipping over the functions of the other lanes.
    pub(super) fn pack(
        self,
        image: &mut Vec<u8>,
        entries: &mut Vec<NativeCodeEntry>,
        symbols: &mut Vec<NativeCodeSymbol>,
    ) -> Result<NativeLaneImage, SimulatorError> {
        let mut images = Vec::with_capacity(self.kernels.len());
        for (index, kernel) in self.kernels.into_iter().enumerate() {
            let name = self
                .slots
                .iter()
                .find(|(_, compiled)| *compiled == index)
                .map(|(kind, _)| match kind {
                    LaneKernelKind::Comb => "lane_eval_comb".to_string(),
                    LaneKernelKind::Event(_) => format!("lane_eval_apply_ff[{index}]"),
                    LaneKernelKind::Fused(_) => format!("lane_fused[{index}]"),
                })
                .unwrap_or_else(|| format!("lane_kernel[{index}]"));
            let mut offsets = vec![0; kernel.functions.len()];
            for lane in 0..self.lanes {
                let mut first = true;
                for (task, function) in kernel.functions.iter().enumerate() {
                    if kernel.tasks[task].lane != lane {
                        continue;
                    }
                    if first {
                        let aligned = image.len().next_multiple_of(LANE_CODE_ALIGN);
                        image.resize(aligned, 0);
                        first = false;
                    }
                    offsets[task] = append_native_code(
                        image,
                        entries,
                        symbols,
                        format!("{name}.lane[{lane}].task[{task}]"),
                        function,
                    )?;
                }
            }
            images.push(NativeLaneKernelImage {
                diagnostic_id: kernel.diagnostic_id,
                tasks: kernel.tasks,
                offsets,
            });
        }
        let mut comb = None;
        let mut events = Vec::new();
        let mut fused = Vec::new();
        for (kind, index) in self.slots {
            let kernel = images[index].clone();
            match kind {
                LaneKernelKind::Comb => comb = Some(kernel),
                LaneKernelKind::Event(event) => events.push((event, kernel)),
                LaneKernelKind::Fused(event) => fused.push((event, kernel)),
            }
        }
        Ok(NativeLaneImage {
            lanes: self.lanes,
            comb,
            events,
            fused,
        })
    }
}

/// Plan and compile every partitioned kernel of `laid_out`.
///
/// When `min_arena_floor` is `Some(floor)` (e.g. when lane kernels may be
/// invoked from inside a compiled scheduler whose own spills occupy lower
/// arena bytes), every lane including lane 0 starts at or above `floor`.
pub(super) fn compile_lane_kernels(
    laid_out: &LaidOutProgram,
    options: &SimulatorOptions,
    cancel: Option<&CompileCancel>,
    min_arena_floor: Option<usize>,
) -> Result<Option<CompiledLaneKernels>, SimulatorError> {
    if !options.compile_lane_kernels {
        return Ok(None);
    }
    let codegen = celox_sir_opt::parallel::CodegenFootprint::Native;
    let (lanes, planned) = crate::backend::lanes::plan_lane_kernels_with_policy(
        laid_out,
        codegen,
        options.optimize_options.parallel_partition(),
    )?;
    if planned.is_empty() {
        return Ok(None);
    }
    let layout = laid_out.layout();
    let semantic_size = layout
        .merged_total_size
        .checked_add(layout.triggered_bits_total_size)
        .ok_or_else(|| codegen_message("native semantic-memory size overflow"))?;
    let mut functions = planned
        .iter()
        .map(|kernel| {
            if kernel.same_as.is_some() {
                return Vec::new();
            }
            (0..kernel.tasks.len())
                .map(|_| None)
                .collect::<Vec<Option<(CompiledNativeFunction, Footprint)>>>()
        })
        .collect::<Vec<_>>();
    // Lane 0 shares the ordinary arena unless a live caller (such as the
    // compiled scheduler) requires disjoint spill storage above `min_arena_floor`.
    // Every later lane starts after the largest arena used by any lower lane.
    let base_floor = layout.embedded_scratch().map_or(semantic_size, |r| r.start);
    let isolate_lane0 = min_arena_floor.is_some_and(|floor| floor > base_floor);
    let mut arena_floor = match min_arena_floor {
        Some(floor) if floor > base_floor => floor
            .div_ceil(LANE_ARENA_ALIGN)
            .saturating_mul(LANE_ARENA_ALIGN),
        _ => base_floor,
    };
    for lane in 0..lanes {
        let jobs = planned
            .iter()
            .enumerate()
            .filter(|(_, planned)| planned.same_as.is_none())
            .flat_map(|(kernel, planned)| {
                planned
                    .tasks
                    .iter()
                    .enumerate()
                    .filter(move |(_, task)| task.lane == lane)
                    .map(move |(task, _)| (kernel, task))
            })
            .collect::<Vec<_>>();
        if jobs.is_empty() {
            continue;
        }
        let mut lane_options = options.x86_options.clone();
        lane_options.arena_base = (lane > 0 || isolate_lane0).then_some(arena_floor);
        let compiled = compile_jobs(
            &jobs,
            options.optimize_options.compile_threads(),
            |&(kernel, task)| {
                let units = planned[kernel].task_units(task);
                let mut footprint = None;
                let function = compile_unit_refs_inspected(
                    &units,
                    layout,
                    options.four_state,
                    "lane_task",
                    NativeMergeKind::Partial,
                    &lane_options,
                    false,
                    false,
                    &options.optimize_options.diagnostics,
                    cancel,
                    false,
                    None,
                    &mut |prepared| {
                        footprint = Some(Footprint::of_unit(prepared, layout, codegen));
                        tracing::trace!(target: "celox::parallel", event = "native_task_sir",
                        schedule = planned[kernel].diagnostic_id.as_str(),
                        program = planned[kernel].diagnostic_program.as_str(),
                        kind = ?planned[kernel].kind, task, sir = ?prepared);
                    },
                )?;
                let footprint = footprint.unwrap_or_else(Footprint::empty);
                Ok((function, footprint))
            },
        )?;
        let lane_end = compiled
            .iter()
            .map(|(function, _)| function.arena_end)
            .max()
            .unwrap_or(arena_floor);
        arena_floor = arena_floor
            .max(lane_end)
            .div_ceil(LANE_ARENA_ALIGN)
            .saturating_mul(LANE_ARENA_ALIGN);
        for (&(kernel, task), function) in jobs.iter().zip(compiled) {
            functions[kernel][task] = Some(function);
        }
    }

    let mut kernels: Vec<CompiledLaneKernel> = Vec::new();
    let mut compiled_index: Vec<usize> = Vec::with_capacity(planned.len());
    let mut slots = Vec::with_capacity(planned.len());
    for (mut planned, functions) in planned.into_iter().zip(functions) {
        let _diagnostic = tracing::trace_span!(target: "celox::parallel", "final_native_plan", program = planned.diagnostic_program.as_str(), schedule = planned.diagnostic_id.as_str(), hazard_level = "tasks", kind = ?planned.kind).entered();
        if let Some(original) = planned.same_as {
            let index = compiled_index[original];
            for (task, final_task) in planned.tasks.iter_mut().zip(&kernels[index].tasks) {
                task.waits = final_task
                    .waits
                    .iter()
                    .map(
                        |&(lane, completed_tasks)| celox_sir_opt::parallel::LaneWait {
                            lane,
                            completed_tasks,
                        },
                    )
                    .collect();
            }
            planned.trace_schedule("tasks");
            compiled_index.push(index);
            slots.push((planned.kind, index));
            continue;
        }
        let (functions, footprints): (Vec<_>, Vec<_>) = functions
            .into_iter()
            .map(|compiled| compiled.expect("every lane task was compiled"))
            .unzip();
        // Merged-SIR rewrites may change the bytes a task writes; order the
        // tasks by their final effects.
        let task_lanes = planned
            .tasks
            .iter()
            .map(|task| task.lane)
            .collect::<Vec<_>>();
        let final_tasks = celox_sir_opt::parallel::plan_fixed_tasks(lanes, &task_lanes, footprints)
            .map_err(|error| codegen_message(format!("lane-partitioned kernel: {error}")))?;
        for (task, final_task) in planned.tasks.iter_mut().zip(final_tasks) {
            task.waits = final_task.waits;
        }
        planned.trace_schedule("tasks");
        compiled_index.push(kernels.len());
        slots.push((planned.kind, kernels.len()));
        kernels.push(CompiledLaneKernel {
            diagnostic_id: planned.diagnostic_id.clone(),
            tasks: planned.task_specs(),
            functions,
        });
    }
    Ok(Some(CompiledLaneKernels {
        lanes,
        kernels,
        slots,
    }))
}

/// Compile independent jobs on up to four host threads, and no more than the
/// `threads` compiling may use, preserving order.
fn compile_jobs<J: Sync, T: Send>(
    jobs: &[J],
    threads: usize,
    compile: impl Fn(&J) -> Result<T, SimulatorError> + Sync,
) -> Result<Vec<T>, SimulatorError> {
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(4)
        .min(threads.max(1))
        .min(jobs.len());
    if workers <= 1 {
        return jobs.iter().map(&compile).collect();
    }
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: scoped lane-task compile threads in compile_jobs claim the next job index from this shared counter"
    )]
    let next = AtomicUsize::new(0);
    let dispatcher = tracing::dispatcher::get_default(Clone::clone);
    let results = std::thread::scope(|scope| {
        let handles = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let _dispatch = tracing::dispatcher::set_default(&dispatcher);
                    let mut compiled = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(job) = jobs.get(index) else {
                            break;
                        };
                        compiled.push((index, compile(job)?));
                    }
                    Ok::<_, SimulatorError>(compiled)
                })
            })
            .collect::<Vec<_>>();
        let mut results = Vec::with_capacity(jobs.len());
        for handle in handles {
            results.extend(
                handle
                    .join()
                    .map_err(|_| codegen_message("native lane-task compile thread panicked"))??,
            );
        }
        Ok::<_, SimulatorError>(results)
    })?;
    let mut ordered = results;
    ordered.sort_unstable_by_key(|(index, _)| *index);
    Ok(ordered.into_iter().map(|(_, function)| function).collect())
}

/// Executable form of one partitioned kernel.
pub(super) struct NativeLaneKernel {
    pub(super) schedule: LaneSchedule,
    pub(super) functions: Vec<NativeSimFunc>,
}

/// Standalone JIT-compiled lane kernel produced asynchronously by Tier 3.
pub(super) struct DynamicLaneKernel {
    pub(super) lanes: u32,
    pub(super) kernel: NativeLaneKernel,
    pub(super) required_state_size: usize,
    /// Owns the executable mapping backing `kernel.functions`.
    _code: jit_mem::JitCode,
}

/// Compile one lane-partitioned kernel on demand for Tier 3 lazy parallel JIT.
///
/// Uses `target_lanes` (selected from Online PGO) and places every lane's
/// private spill arena strictly above `min_arena_floor`, so the compiled
/// kernel is safe to invoke even while a compiled scheduler's own spills are
/// live on the stack.
#[allow(clippy::too_many_arguments)]
pub(super) fn compile_single_lane_kernel(
    laid_out: &LaidOutProgram,
    options: &SimulatorOptions,
    kind: LaneKernelKind,
    target_lanes: u32,
    min_arena_floor: usize,
    pgo_weights: Option<&[u64]>,
    cancel: &CompileCancel,
) -> Result<Option<DynamicLaneKernel>, SimulatorError> {
    let target_lanes = target_lanes.max(1);
    if target_lanes < 2 || cancel.is_cancelled() {
        return Ok(None);
    }
    let codegen = celox_sir_opt::parallel::CodegenFootprint::Native;
    let planned = crate::backend::lanes::plan_single_lane_kernel(
        laid_out,
        kind,
        target_lanes,
        pgo_weights,
        codegen,
    )?;
    let Some(mut planned) = planned else {
        return Ok(None);
    };
    let effective_lanes = planned
        .tasks
        .iter()
        .map(|task| task.lane + 1)
        .max()
        .unwrap_or(1)
        .min(target_lanes);
    if effective_lanes < 2 {
        return Ok(None);
    }
    let layout = laid_out.layout();
    let semantic_size = layout
        .merged_total_size
        .checked_add(layout.triggered_bits_total_size)
        .ok_or_else(|| codegen_message("native semantic-memory size overflow"))?;
    let base_floor = layout
        .embedded_scratch()
        .map_or(semantic_size, |r| r.start)
        .max(min_arena_floor);
    let mut arena_floor = base_floor
        .div_ceil(LANE_ARENA_ALIGN)
        .saturating_mul(LANE_ARENA_ALIGN);

    let mut compiled_tasks: Vec<Option<(CompiledNativeFunction, Footprint)>> =
        (0..planned.tasks.len()).map(|_| None).collect();
    for lane in 0..effective_lanes {
        if cancel.is_cancelled() {
            return Err(crate::backend::compile_cancel::cancelled_error());
        }
        let jobs: Vec<usize> = planned
            .tasks
            .iter()
            .enumerate()
            .filter_map(|(task, spec)| (spec.lane == lane).then_some(task))
            .collect();
        if jobs.is_empty() {
            continue;
        }
        let mut lane_options = options.x86_options.clone();
        lane_options.baseline = false;
        lane_options.arena_base = Some(arena_floor);
        let compiled = compile_jobs(&jobs, options.optimize_options.compile_threads(), |&task| {
            let units = planned.task_units(task);
            let mut footprint = None;
            let function = compile_unit_refs_inspected(
                &units,
                layout,
                options.four_state,
                "tier3_lane_task",
                NativeMergeKind::Partial,
                &lane_options,
                false,
                false,
                &options.optimize_options.diagnostics,
                Some(cancel),
                false,
                None,
                &mut |prepared| {
                    footprint = Some(Footprint::of_unit(prepared, layout, codegen));
                },
            )?;
            let footprint = footprint.unwrap_or_else(Footprint::empty);
            Ok((function, footprint))
        })?;
        let lane_end = compiled
            .iter()
            .map(|(function, _)| function.arena_end)
            .max()
            .unwrap_or(arena_floor);
        arena_floor = arena_floor
            .max(lane_end)
            .div_ceil(LANE_ARENA_ALIGN)
            .saturating_mul(LANE_ARENA_ALIGN);
        for (&task, pair) in jobs.iter().zip(compiled) {
            compiled_tasks[task] = Some(pair);
        }
    }

    let (functions, footprints): (Vec<_>, Vec<_>) = compiled_tasks
        .into_iter()
        .map(|compiled| compiled.expect("every tier3 lane task was compiled"))
        .unzip();
    let required_state_size = functions
        .iter()
        .map(|f| f.required_state_size)
        .fold(semantic_size, usize::max);
    let task_lanes: Vec<u32> = planned.tasks.iter().map(|task| task.lane).collect();
    let final_tasks =
        celox_sir_opt::parallel::plan_fixed_tasks(effective_lanes, &task_lanes, footprints)
            .map_err(|error| codegen_message(format!("tier3 lane kernel: {error}")))?;
    for (task, final_task) in planned.tasks.iter_mut().zip(final_tasks) {
        task.waits = final_task.waits;
    }

    let mut image = Vec::new();
    let mut entries = Vec::new();
    let mut symbols = Vec::new();
    let mut offsets = vec![0usize; functions.len()];
    for lane in 0..effective_lanes {
        let mut first = true;
        for (task, function) in functions.iter().enumerate() {
            if planned.tasks[task].lane != lane {
                continue;
            }
            if first {
                let aligned = image.len().next_multiple_of(LANE_CODE_ALIGN);
                image.resize(aligned, 0);
                first = false;
            }
            offsets[task] = append_native_code(
                &mut image,
                &mut entries,
                &mut symbols,
                format!("tier3_{kind:?}.lane[{lane}].task[{task}]"),
                function,
            )?;
        }
    }
    let jit_symbols: Vec<jit_mem::JitSymbol> = symbols
        .into_iter()
        .map(|sym| jit_mem::JitSymbol {
            offset: sym.offset,
            size: sym.size,
            name: sym.name,
        })
        .collect();
    let code = jit_mem::JitCode::new_named_with_symbols_profiled(
        &image,
        "celox_tier3_lane_kernel",
        &jit_symbols,
        options.x86_options.diagnostics.perf_map,
    )
    .map_err(|source| SimulatorError::from(crate::CodegenError::NativeMemory { source }))?;
    let fn_ptrs = offsets
        .iter()
        .map(|&offset| native_function_at(&code, offset))
        .collect::<Result<Vec<_>, _>>()?;
    let schedule = LaneSchedule::new(effective_lanes, planned.task_specs())
        .map_err(|error| codegen_message(format!("invalid tier3 lane schedule: {error}")))?
        .with_diagnostic_id(planned.diagnostic_id);
    Ok(Some(DynamicLaneKernel {
        lanes: effective_lanes,
        kernel: NativeLaneKernel {
            schedule,
            functions: fn_ptrs,
        },
        required_state_size,
        _code: code,
    }))
}

/// Executable partitioned kernels of a loaded image.
pub(super) struct NativeLaneKernels {
    pub(super) lanes: u32,
    pub(super) comb: Option<NativeLaneKernel>,
    /// Kernels indexed by event id.
    pub(super) events: Vec<Option<NativeLaneKernel>>,
    /// Settle-plus-event kernels indexed by event id.
    pub(super) fused: Vec<Option<NativeLaneKernel>>,
}

impl NativeLaneKernels {
    pub(super) fn materialize(
        image: &NativeLaneImage,
        code: &jit_mem::JitCode,
        event_ids: impl Fn(&AbsoluteAddr) -> Option<usize>,
        event_count: usize,
    ) -> Result<Self, SimulatorError> {
        let kernel = |kernel: &NativeLaneKernelImage, _kind: LaneKernelKind| {
            Ok::<_, SimulatorError>(NativeLaneKernel {
                schedule: LaneSchedule::new(image.lanes, kernel.tasks.clone())
                    .map_err(|error| {
                        codegen_message(format!("invalid native lane schedule: {error}"))
                    })?
                    .with_diagnostic_id(kernel.diagnostic_id.clone()),
                functions: kernel
                    .offsets
                    .iter()
                    .map(|&offset| native_function_at(code, offset))
                    .collect::<Result<Vec<_>, _>>()?,
            })
        };
        let by_event = |kernels: &[(AbsoluteAddr, NativeLaneKernelImage)], fused: bool| {
            let mut table = (0..event_count).map(|_| None).collect::<Vec<_>>();
            for (event, image) in kernels {
                let id = event_ids(event)
                    .filter(|id| *id < event_count)
                    .ok_or_else(|| codegen_message("native lane kernel names an unknown event"))?;
                table[id] = Some(kernel(
                    image,
                    if fused {
                        LaneKernelKind::Fused(*event)
                    } else {
                        LaneKernelKind::Event(*event)
                    },
                )?);
            }
            Ok::<_, SimulatorError>(table)
        };
        let events = by_event(&image.events, false)?;
        let fused = by_event(&image.fused, true)?;
        Ok(Self {
            lanes: image.lanes,
            comb: image
                .comb
                .as_ref()
                .map(|image| kernel(image, LaneKernelKind::Comb))
                .transpose()?,
            events,
            fused,
        })
    }
}

/// Runs native task functions against one simulation state image.
pub(super) struct NativeTaskRunner<'a> {
    pub(super) memory: *mut u8,
    pub(super) functions: &'a [NativeSimFunc],
}

// SAFETY: the lane schedule only runs tasks concurrently when their state
// accesses are ordered or disjoint, and each lane uses its own native arena.
unsafe impl Sync for NativeTaskRunner<'_> {}

impl LaneTaskRunner for NativeTaskRunner<'_> {
    fn run_task(&self, task: usize) -> i64 {
        // SAFETY: `memory` is the backend's live state image, sized for every
        // compiled function including the per-lane arenas.
        unsafe { (self.functions[task])(self.memory) }
    }
}

#[cfg(test)]
mod diagnostic_tests {
    use super::*;

    #[test]
    fn image_diagnostic_identity_is_not_persisted_or_reused_on_load() {
        let image = NativeLaneKernelImage {
            diagnostic_id: celox_runtime::parallel::new_diagnostic_id(),
            tasks: vec![LaneTaskSpec {
                lane: 0,
                waits: vec![],
            }],
            offsets: vec![16],
        };
        assert_eq!(image.clone().diagnostic_id, image.diagnostic_id);
        let bytes = postcard::to_allocvec(&image).unwrap();
        // The wire layout remains the original (tasks, offsets) pair.
        assert_eq!(
            bytes,
            postcard::to_allocvec(&(image.tasks.clone(), image.offsets.clone())).unwrap()
        );
        let first: NativeLaneKernelImage = postcard::from_bytes(&bytes).unwrap();
        let second: NativeLaneKernelImage = postcard::from_bytes(&bytes).unwrap();
        assert_ne!(first.diagnostic_id, image.diagnostic_id);
        assert_ne!(first.diagnostic_id, second.diagnostic_id);
    }
}
