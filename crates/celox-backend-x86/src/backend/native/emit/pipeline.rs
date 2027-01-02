//! Prepared execution-unit compilation through selection, optimization, allocation, and emission.

use super::*;

// ────────────────────────────────────────────────────────────────
// Multi-EU chained emission
// ────────────────────────────────────────────────────────────────

/// Lower one fully prepared SIR function through x86 ISel, MIR optimization,
/// register allocation, and emission.
///
/// SIR merging and backend-boundary SIR optimization happen before this call;
/// the x86 crate therefore consumes an immutable backend-independent artifact.
pub fn emit_prepared_eu(
    sir_eu: &crate::ExecutionUnit<crate::RegionedAbsoluteAddr>,
    layout: &crate::MemoryLayout,
    four_state: bool,
    label: &str,
    options: &crate::X86BackendOptions,
    trace: Option<&mut NativeFunctionTrace>,
    is_cancelled: impl Fn() -> bool,
) -> Result<EmitResult, ChainedEmitError> {
    emit_prepared_eu_inner(
        std::borrow::Cow::Borrowed(sir_eu),
        layout,
        four_state,
        label,
        options,
        trace,
        is_cancelled,
    )
}

/// The features of the host the code is compiled for.
fn target_features(options: &crate::X86BackendOptions) -> crate::native::features::X86Features {
    #[cfg(test)]
    if let Some(features) = options.target_features {
        return features;
    }
    crate::native::features::X86Features::for_target_cpu(options.target_cpu)
}

/// Consume the prepared SIR so its storage can be released after instruction
/// selection, before MIR optimization and register allocation allocate analyses.
pub fn emit_owned_prepared_eu(
    sir_eu: crate::ExecutionUnit<crate::RegionedAbsoluteAddr>,
    layout: &crate::MemoryLayout,
    four_state: bool,
    label: &str,
    options: &crate::X86BackendOptions,
    trace: Option<&mut NativeFunctionTrace>,
    is_cancelled: impl Fn() -> bool,
) -> Result<EmitResult, ChainedEmitError> {
    emit_prepared_eu_inner(
        std::borrow::Cow::Owned(sir_eu),
        layout,
        four_state,
        label,
        options,
        trace,
        is_cancelled,
    )
}

/// Allocated native code whose private arena has not yet been placed.
///
/// Selection, optimization and allocation depend on semantic layout, not on
/// generated callees' scratch extents. Final emission must supply their actual
/// complete extents; no guessed reservation or relocation of live code is used.
pub struct AllocatedFunction {
    function: MFunction,
    allocation: crate::native::regalloc::RegallocResult,
    destruction: SsaDestructionPlan,
    pre_ra_cfg_hash: u64,
    semantic_size: usize,
    image_size: usize,
    scratch: Option<std::ops::Range<usize>>,
    tick_loop: bool,
    dual_entry: bool,
    check_runtime_events: bool,
    timing: bool,
    total_start: Option<std::time::Instant>,
}

/// Perform all allocation work before generated callees finish compiling.
/// Use `AllocatedFunction::emit` once their complete scratch extents are known.
pub fn allocate_owned_prepared_eu(
    sir_eu: crate::ExecutionUnit<crate::RegionedAbsoluteAddr>,
    layout: &crate::MemoryLayout,
    four_state: bool,
    label: &str,
    options: &crate::X86BackendOptions,
    trace: Option<&mut NativeFunctionTrace>,
    is_cancelled: impl Fn() -> bool,
) -> Result<AllocatedFunction, ChainedEmitError> {
    allocate_prepared_eu_inner(
        std::borrow::Cow::Owned(sir_eu),
        layout,
        four_state,
        label,
        options,
        None,
        trace,
        is_cancelled,
    )
}

/// Perform all allocation work with an optional offline AOT PGO profile that
/// guides register allocation spill/reload placement when its pre-RA CFG
/// fingerprint matches.
#[allow(clippy::too_many_arguments)]
pub fn allocate_owned_prepared_eu_with_pgo(
    sir_eu: crate::ExecutionUnit<crate::RegionedAbsoluteAddr>,
    layout: &crate::MemoryLayout,
    four_state: bool,
    label: &str,
    options: &crate::X86BackendOptions,
    aot_pgo_profile: Option<&crate::native::pgo::PgoFunctionProfile>,
    trace: Option<&mut NativeFunctionTrace>,
    is_cancelled: impl Fn() -> bool,
) -> Result<AllocatedFunction, ChainedEmitError> {
    allocate_prepared_eu_inner(
        std::borrow::Cow::Owned(sir_eu),
        layout,
        four_state,
        label,
        options,
        aot_pgo_profile,
        trace,
        is_cancelled,
    )
}

fn emit_prepared_eu_inner(
    sir_eu: std::borrow::Cow<'_, crate::ExecutionUnit<crate::RegionedAbsoluteAddr>>,
    layout: &crate::MemoryLayout,
    four_state: bool,
    label: &str,
    options: &crate::X86BackendOptions,
    mut trace: Option<&mut NativeFunctionTrace>,
    is_cancelled: impl Fn() -> bool,
) -> Result<EmitResult, ChainedEmitError> {
    let allocated = allocate_prepared_eu_inner(
        sir_eu,
        layout,
        four_state,
        label,
        options,
        None,
        trace.as_deref_mut(),
        &is_cancelled,
    )?;
    allocated.emit(options.arena_base, trace, is_cancelled)
}

#[allow(clippy::too_many_arguments)]
fn allocate_prepared_eu_inner(
    sir_eu: std::borrow::Cow<'_, crate::ExecutionUnit<crate::RegionedAbsoluteAddr>>,
    layout: &crate::MemoryLayout,
    four_state: bool,
    label: &str,
    options: &crate::X86BackendOptions,
    aot_pgo_profile: Option<&crate::native::pgo::PgoFunctionProfile>,
    mut trace: Option<&mut NativeFunctionTrace>,
    is_cancelled: impl Fn() -> bool,
) -> Result<AllocatedFunction, ChainedEmitError> {
    use crate::native::{isel, regalloc};
    // Shared borrow so the checkpoint closure and downstream callees observe
    // the same predicate without moving it.
    let is_cancelled = &is_cancelled;
    let diagnostics = &options.diagnostics;
    let timing = diagnostics.phase_timing;
    let mir_stats = diagnostics.mir_stats;
    let copy_stats =
        timing || mir_stats || diagnostics.regalloc_timing || diagnostics.regalloc_stats;
    let total_start = timing.then(crate::timing::now);
    // Observed between emission stages so a cancelled compile unwinds at the
    // next boundary instead of finishing the remaining phases. Callers
    // without cancellation pass `|| false`, which folds away after inlining.
    let checkpoint = || -> Result<(), ChainedEmitError> {
        if is_cancelled() {
            Err(ChainedEmitError::Cancelled)
        } else {
            Ok(())
        }
    };

    // A function unit's slots are state objects in its frame window, which
    // the caller placed in `layout` (`place_frame_slots`).
    let functions = options.functions.as_deref();
    let mut frame_window = None;
    let sir_eu = match options.function {
        Some(function) => {
            let frame = &functions
                .expect("a function unit is compiled with the program's functions")
                .frames[function.0 as usize];
            let (unit, window) = crate::native::function_unit::prepare(&sir_eu, layout, frame)
                .map_err(|message| ChainedEmitError::Analysis {
                    phase: "function unit frame window",
                    message,
                })?;
            frame_window = Some(window);
            std::borrow::Cow::Owned(unit)
        }
        None => sir_eu,
    };
    let sir_eu = match crate::native::function_unit::split_at_calls(&sir_eu) {
        Some(unit) => std::borrow::Cow::Owned(unit),
        None => sir_eu,
    };
    if cfg!(debug_assertions) || diagnostics.verify_sir {
        sir_eu
            .verify_result()
            .map_err(|error| ChainedEmitError::Sir {
                phase: "at x86 backend boundary",
                error,
            })?;
    }
    let verify_mir = |mfunc: &MFunction, phase| {
        if cfg!(debug_assertions) || diagnostics.verify_mir {
            mfunc
                .verify_result()
                .map_err(|error| ChainedEmitError::Mir { phase, error })
        } else {
            Ok(())
        }
    };
    if let Some(trace) = trace.as_deref_mut() {
        trace.optimized_sir = sir_eu.to_string();
    }
    if timing {
        log_sir_width_stats(&sir_eu);
    }

    // Single ISel + optimize + regalloc + emit
    let isel_start = timing.then(crate::timing::now);
    let mut mfunc = isel::lower_execution_unit_with_functions_for_target(
        &sir_eu,
        layout,
        four_state,
        diagnostics,
        functions,
        target_features(options),
    );
    mfunc.call_stack = layout.call_stack;
    mfunc.frame_window = frame_window;
    if let Some(start) = isel_start {
        tracing::debug!(
            "[native-timing] emit_chained isel mir_blocks={} mir_insts={} vregs={} elapsed={:?}",
            mfunc.blocks.len(),
            mir_inst_count(&mfunc),
            mfunc.vregs.count(),
            start.elapsed()
        );
    }
    dump_native_block_context(label, "after_isel", &sir_eu, &mfunc, diagnostics);
    let check_runtime_events = label == "eval_comb_apply_ff"
        && options.native_tick_loop
        && crate::native::function_unit::may_raise_runtime_events(&sir_eu);
    // Later SIR access is only for an explicitly requested block dump. Traces
    // already own their textual SIR, and runtime-event presence is captured above.
    let sir_eu = if diagnostics.dump.is_some() {
        Some(sir_eu)
    } else {
        drop(sir_eu);
        None
    };
    if timing {
        tracing::debug!("[native-timing] emit_chained verify after_isel label={label}");
    }
    verify_mir(&mfunc, "after native instruction selection")?;
    checkpoint()?;
    let legalize_start = timing.then(crate::timing::now);
    crate::native::mir_legalize::legalize(&mut mfunc);
    if let Some(start) = legalize_start {
        tracing::debug!(
            "[native-timing] emit_chained legalize mir_blocks={} mir_insts={} vregs={} elapsed={:?}",
            mfunc.blocks.len(),
            mir_inst_count(&mfunc),
            mfunc.vregs.count(),
            start.elapsed()
        );
    }
    if let Some(sir_eu) = sir_eu.as_deref() {
        dump_native_block_context(label, "after_legalize", sir_eu, &mfunc, diagnostics);
    }
    if timing {
        tracing::debug!("[native-timing] emit_chained verify after_legalize label={label}");
    }
    verify_mir(&mfunc, "after MIR legalization")?;
    checkpoint()?;
    let opt_start = timing.then(crate::timing::now);
    if options.baseline {
        crate::native::mir_opt::optimize_baseline(&mut mfunc, diagnostics);
    } else {
        crate::native::mir_opt::optimize_with_diagnostics(&mut mfunc, diagnostics);
    }
    if let Some(start) = opt_start {
        tracing::debug!(
            "[native-timing] emit_chained mir_opt label={label} mir_blocks={} mir_insts={} vregs={} elapsed={:?}",
            mfunc.blocks.len(),
            mir_inst_count(&mfunc),
            mfunc.vregs.count(),
            start.elapsed()
        );
    }
    verify_mir(&mfunc, "after MIR optimization before x86 SLP")?;
    checkpoint()?;
    let slp_stats = if options.slp && !options.baseline {
        crate::native::x86_slp::select(&mut mfunc)
    } else {
        crate::native::x86_slp::SlpStats::default()
    };
    verify_mir(&mfunc, "after x86 SLP before VReg compaction")?;
    if timing {
        tracing::debug!(
            "[native-timing] emit_chained x86_slp vector_zeroes={} vector_packs={} vector_loads={} vector_binary_ops={} vector_stores={} scalar_instructions_removed={}",
            slp_stats.vector_zeroes,
            slp_stats.vector_packs,
            slp_stats.vector_loads,
            slp_stats.vector_binary_ops,
            slp_stats.vector_stores,
            slp_stats.scalar_instructions_removed,
        );
    }
    let compact_start = timing.then(crate::timing::now);
    let compacted = crate::native::mir_opt::compact_vregs(&mut mfunc);
    if let Some(start) = compact_start {
        tracing::debug!(
            "[native-timing] emit_chained compact_vregs before={} after={} removed={} elapsed={:?}",
            compacted.before,
            compacted.after,
            compacted.before - compacted.after,
            start.elapsed()
        );
    }
    if mir_stats {
        log_mir_stats(label, "after_mir_opt", &mfunc);
    }
    if diagnostics.mir_block_stats {
        log_mir_block_stats(label, "after_mir_opt", &mfunc);
    }
    if let Some(sir_eu) = sir_eu.as_deref() {
        dump_native_block_context(label, "after_mir_opt", sir_eu, &mfunc, diagnostics);
    }
    if timing {
        tracing::debug!("[native-timing] emit_chained verify after_mir_opt label={label}");
    }
    verify_mir(&mfunc, "after MIR optimization")?;
    checkpoint()?;
    if let Some(trace) = trace.as_deref_mut() {
        trace.mir_before_regalloc = mfunc.to_string();
    }
    let regalloc_start = timing.then(crate::timing::now);
    let mut regalloc_trace = trace.as_ref().map(|_| regalloc::RegallocTrace::default());
    // The baseline image uses the linear allocator. If it has to fall back
    // to the optimizing allocator, unique spill slots avoid global stack
    // liveness/coloring; their frame stays below half the tiered image's
    // reserved headroom, and larger frames use exact slot reuse.
    let strategy = if options.baseline {
        regalloc::RegallocStrategy::Baseline {
            spill_budget: (layout.merged_total_size / 8).max(4096),
        }
    } else {
        regalloc::RegallocStrategy::Optimizing
    };
    let pre_ra_cfg_hash = crate::native::pgo::compute_cfg_hash(&mfunc);
    let matched_regalloc_profile =
        aot_pgo_profile.filter(|profile| profile.pre_ra_cfg_hash == pre_ra_cfg_hash);
    let ra = regalloc::run_regalloc_for_codegen_with_pgo(
        &mut mfunc,
        label,
        regalloc_trace.as_mut(),
        diagnostics,
        options.native_tick_loop,
        strategy,
        matched_regalloc_profile,
        is_cancelled,
    )
    .map_err(|error| {
        if regalloc::is_cancellation(&error) {
            ChainedEmitError::Cancelled
        } else {
            ChainedEmitError::Regalloc(error)
        }
    })?;
    if let (Some(trace), Some(regalloc_trace)) = (trace.as_deref_mut(), regalloc_trace.as_mut()) {
        trace.mir_after_late_memory_folds =
            std::mem::take(&mut regalloc_trace.mir_after_late_memory_folds);
        trace.mir_after_scheduling = std::mem::take(&mut regalloc_trace.mir_after_scheduling);
    }
    if let Some(start) = regalloc_start {
        tracing::debug!(
            "[native-timing] emit_chained regalloc mir_blocks={} mir_insts={} vregs={} spill_frame={} elapsed={:?}",
            mfunc.blocks.len(),
            mir_inst_count(&mfunc),
            mfunc.vregs.count(),
            ra.spill_frame_size,
            start.elapsed()
        );
    }
    let post_regalloc_start = timing.then(crate::timing::now);
    crate::native::mir_opt::post_regalloc_peephole(&mut mfunc, &ra.assignment);
    crate::native::mir_opt::post_regalloc_cleanup(&mut mfunc);
    crate::native::mir_opt::post_regalloc_direct_load_cse(&mut mfunc, &ra.assignment);
    if cfg!(debug_assertions) || diagnostics.verify_regalloc {
        regalloc::verify_assignment(&mfunc, &ra.assignment)?;
    }
    if let Some(start) = post_regalloc_start {
        tracing::debug!(
            "[native-timing] emit_chained post_regalloc_cleanup mir_blocks={} mir_insts={} vregs={} elapsed={:?}",
            mfunc.blocks.len(),
            mir_inst_count(&mfunc),
            mfunc.vregs.count(),
            start.elapsed()
        );
    }
    verify_mir(&mfunc, "after post-allocation MIR peepholes")?;
    checkpoint()?;
    if let Some(trace) = trace {
        trace.mir_after_regalloc = mfunc.to_string();
        trace.register_assignment.clear();
        for (vreg, preg) in ra.assignment.sorted_entries() {
            trace
                .register_assignment
                .push_str(&format!("  {vreg} -> {preg}\n"));
        }
        trace.spill_frame_size = ra.spill_frame_size;
    }
    if mir_stats {
        log_mir_stats(label, "after_regalloc", &mfunc);
    }
    if diagnostics.mir_block_stats {
        log_mir_block_stats(label, "after_regalloc", &mfunc);
    }
    if let Some(sir_eu) = sir_eu.as_deref() {
        dump_native_block_context(label, "after_regalloc", sir_eu, &mfunc, diagnostics);
    }
    // Post-allocation peepholes and CFG cleanup can change the physical value
    // present on a phi edge. Build the edge-copy plan from this final MIR, not
    // from the pre-cleanup allocation input.
    let ssa_destruction = SsaDestructionPlan::build(&mfunc, &ra.assignment)?;
    if cfg!(debug_assertions) || diagnostics.verify_regalloc {
        ssa_destruction.verify(&mfunc, &ra.assignment, ra.spill_frame_size)?;
    }
    if copy_stats {
        let stats = ssa_destruction.stats();
        tracing::debug!(
            "[native-edge-copy-stats] label={label} edges={} rows={} identity_rows={} effective_copies={} identity_only_edges={} direct_moves={} register_swaps={} cycle_breaks={} temporary_cycle_breaks={} ready_pops={} dependency_releases={} max_effective_per_edge={}",
            stats.edges,
            stats.rows,
            stats.identity_rows,
            stats.effective_copies,
            stats.identity_only_edges,
            stats.direct_moves,
            stats.register_swaps,
            stats.cycle_breaks,
            stats.temporary_cycle_breaks,
            stats.ready_queue_pops,
            stats.dependency_releases,
            stats.max_effective_copies_per_edge,
        );
    }
    checkpoint()?;
    let semantic_size = layout
        .merged_total_size
        .checked_add(layout.triggered_bits_total_size)
        .expect("native simulation-state size overflow");
    mfunc.settle_flags = layout.settle.as_ref().and_then(|settle| {
        let flags = settle.flags();
        Some(i32::try_from(flags.start).ok()?..i32::try_from(flags.end).ok()?)
    });
    Ok(AllocatedFunction {
        function: mfunc,
        allocation: ra,
        destruction: ssa_destruction,
        pre_ra_cfg_hash,
        semantic_size,
        image_size: layout.merged_total_size,
        scratch: layout.embedded_scratch(),
        tick_loop: label == "eval_comb_apply_ff" && options.native_tick_loop,
        dual_entry: false,
        check_runtime_events,
        timing,
        total_start,
    })
}

/// Code and allocation bounds for a state image. The native emitter
/// works in a signed-displacement window. Only the caller's full image
/// requirement is suitable for checking the size at invocation.
pub struct ImageEmission {
    /// Machine code, symbols and the end of its native scratch window.
    pub native: EmitResult,
    /// Minimum size of the complete backing allocation, including RAMs.
    pub required_state_size: usize,
}

impl AllocatedFunction {
    /// Use the allocator's non-tick vector inventory. The caller owns the
    /// simulation state base and accounts for all allocatable GPR clobbers.
    pub fn into_region(mut self) -> Self {
        assert!(!self.tick_loop && self.function.frame_window.is_none());
        self.function.region_entry = true;
        self.dual_entry = false;
        self
    }

    /// Emit a 16-byte-aligned C-ABI host entry trampoline at offset 0 in front
    /// of a `region_entry` body at `EmitResult::region_entry_offset`.
    pub fn into_dual_entry(mut self) -> Self {
        assert!(!self.tick_loop && self.function.frame_window.is_none());
        self.function.region_entry = true;
        self.dual_entry = true;
        self
    }

    pub(super) fn region_entry(&self) -> bool {
        self.function.region_entry
    }

    pub(super) fn dual_entry(&self) -> bool {
        self.dual_entry
    }

    pub(super) fn tick_loop(&self) -> bool {
        self.tick_loop
    }

    pub(super) fn target_features(&self) -> crate::native::features::X86Features {
        self.function.target_features
    }

    /// The layout used for selection also owns the scratch reservation.
    /// Its bounds cannot be replaced between allocation and linking.
    pub fn emit_for_image(
        self,
        arena_base: Option<usize>,
        trace: Option<&mut NativeFunctionTrace>,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<ImageEmission, ChainedEmitError> {
        self.emit_for_image_ref(arena_base, trace, is_cancelled)
    }

    /// Emit Tier 1 machine code and optionally extract a compact, re-emittable
    /// [`crate::native::pgo::PgoFunction`] blueprint for online JIT-PGO.
    pub fn emit_for_image_with_pgo(
        self,
        arena_base: Option<usize>,
        trace: Option<&mut NativeFunctionTrace>,
        capture_pgo: bool,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<(ImageEmission, Option<crate::native::pgo::PgoFunction>), ChainedEmitError> {
        let emission = self.emit_for_image_ref(arena_base, trace, is_cancelled)?;
        let pgo = if capture_pgo && self.pgo_eligible() {
            Some(self.into_pgo_function(arena_base))
        } else {
            None
        };
        Ok((emission, pgo))
    }

    /// Structural CFG fingerprint computed immediately before register
    /// allocation, used to match offline AOT PGO profiles safely.
    pub fn pre_ra_cfg_hash(&self) -> u64 {
        self.pre_ra_cfg_hash
    }

    /// Whether this allocated function is a worthwhile online JIT-PGO target.
    pub fn pgo_eligible(&self) -> bool {
        self.function.frame_window.is_none()
            && !self.tick_loop
            && self.function.blocks.len() >= crate::native::pgo::MIN_PGO_BLOCKS
    }

    /// Whether this allocated function can be instrumented and optimized by
    /// offline AOT PGO (including small functions for whole-image ordering and
    /// Veryl `tick_loop` kernels).
    pub fn aot_pgo_eligible(&self) -> bool {
        self.function.frame_window.is_none() && !self.function.blocks.is_empty()
    }

    /// Compute the exact `(required_state_size, arena_end)` byte requirements
    /// of this function without running machine-code emission (used by offline
    /// AOT PGO instrumentation to place the shared `u64` counter buffer above
    /// every function's arena).
    pub fn state_size_requirements(
        &self,
        arena_base: Option<usize>,
    ) -> Result<(usize, usize), ChainedEmitError> {
        let start = if let Some(range) = &self.scratch {
            let fail = || {
                EmitError::from(EmitInputError::new(
                    "EMIT.NATIVE_ARENA_RANGE",
                    None,
                    None,
                    None,
                    "native arena exceeds reserved scratch",
                ))
            };
            if range.is_empty()
                || range.start < celox_state_layout::STATE_HEADER_SIZE
                || range.end > self.image_size
                || arena_base.is_some_and(|base| base > range.end)
            {
                return Err(fail().into());
            }
            range.start
        } else {
            self.semantic_size
        };
        let state_size = start.max(arena_base.unwrap_or_default());
        let arena_end = NativeArenaLayout::required_state_size(
            &self.function,
            &self.allocation.assignment,
            state_size,
            self.allocation.spill_frame_size,
            self.tick_loop,
        )
        .map_err(EmitError::from)? as usize;
        if let Some(range) = &self.scratch
            && arena_end > range.end
        {
            return Err(EmitError::from(EmitInputError::new(
                "EMIT.NATIVE_ARENA_RANGE",
                None,
                None,
                None,
                "native arena exceeds reserved scratch",
            ))
            .into());
        }
        Ok((self.image_size.max(arena_end), arena_end))
    }

    /// Consume this allocated function into a [`crate::native::pgo::PgoFunction`]
    /// blueprint without emitting uninstrumented machine code first (used by
    /// offline AOT PGO `--pgo-profile-generate` builds).
    pub fn into_aot_pgo_function(
        self,
        arena_base: Option<usize>,
    ) -> (u64, crate::native::pgo::PgoFunction) {
        let pre_ra_cfg_hash = self.pre_ra_cfg_hash;
        (pre_ra_cfg_hash, self.into_pgo_function(arena_base))
    }

    /// Emit machine code directly with an offline AOT PGO profile when the
    /// profile matches `self.pre_ra_cfg_hash` and recorded `entry_count > 0`.
    /// Falls back cleanly to standard unprofiled emission when the function is
    /// unexecuted, unprofiled, or has a mismatched CFG fingerprint.
    pub fn emit_for_image_with_aot_pgo(
        self,
        arena_base: Option<usize>,
        trace: Option<&mut NativeFunctionTrace>,
        profile: Option<&crate::native::pgo::PgoFunctionProfile>,
        options: crate::native::pgo::PgoEmitOptions,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<(ImageEmission, Option<crate::native::pgo::PgoEmitStats>), ChainedEmitError> {
        if self.aot_pgo_eligible()
            && let Some(fn_profile) = profile
            && fn_profile.pre_ra_cfg_hash == self.pre_ra_cfg_hash
            && fn_profile.entry_count() > 0
            && let Some(reconstructed) = fn_profile.reconstruct_for_post_ra(&self.function)
            && reconstructed.entry_count() > 0
        {
            let mut emit_options = options;
            if trace.is_some() {
                emit_options.need_block_offsets = true;
            }
            let pgo_fn = self.into_pgo_function(arena_base);
            let (emission, stats) = match pgo_fn.emit_pgo_with_profile(
                reconstructed,
                emit_options,
                false,
                &is_cancelled,
            )? {
                Some((emission, stats)) => (emission, Some(stats)),
                None => (
                    pgo_fn.emit_plain(emit_options.need_block_offsets, &is_cancelled)?,
                    None,
                ),
            };
            if let Some(trace) = trace {
                trace.disassembly = disassemble_with_block_offsets(
                    &emission.native.code[..emission.native.text_size],
                    0,
                    &emission.native.block_offsets,
                );
            }
            return Ok((emission, stats));
        }
        let emission = self.emit_for_image_ref(arena_base, trace, is_cancelled)?;
        Ok((emission, None))
    }

    fn into_pgo_function(mut self, arena_base: Option<usize>) -> crate::native::pgo::PgoFunction {
        self.function.spill_descs.clear();
        self.function.spill_descs.shrink_to_fit();
        self.function.load_known_bits.clear();
        self.function.load_known_bits.shrink_to_fit();
        self.allocation.assignment.edge_spill_slots.clear();
        self.allocation.assignment.edge_spill_slots.shrink_to_fit();
        self.allocation.assignment.edge_locations.clear();
        self.allocation.assignment.edge_locations.shrink_to_fit();
        self.allocation.assignment.edge_location_points.clear();
        self.allocation
            .assignment
            .edge_location_points
            .shrink_to_fit();
        self.allocation.assignment.phi_edge_locations.clear();
        self.allocation
            .assignment
            .phi_edge_locations
            .shrink_to_fit();
        // Retain `self.destruction` intact (including `edge.rows` on identity
        // edges): `count_vreg_uses` and `select_spill_register_cache` both
        // consult `edge.rows` during emission.
        crate::native::pgo::PgoFunction {
            function: self.function,
            assignment: self.allocation.assignment,
            spill_frame_size: self.allocation.spill_frame_size,
            destruction: self.destruction,
            semantic_size: self.semantic_size,
            image_size: self.image_size,
            scratch: self.scratch,
            arena_base,
            tick_loop: self.tick_loop,
            dual_entry: self.dual_entry,
            check_runtime_events: self.check_runtime_events,
        }
    }

    fn emit_for_image_ref(
        &self,
        arena_base: Option<usize>,
        trace: Option<&mut NativeFunctionTrace>,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<ImageEmission, ChainedEmitError> {
        let image_size = self.image_size;
        let native = if let Some(range) = self.scratch.clone() {
            let fail = || {
                EmitError::from(EmitInputError::new(
                    "EMIT.NATIVE_ARENA_RANGE",
                    None,
                    None,
                    None,
                    "native arena exceeds reserved scratch",
                ))
            };
            if range.is_empty()
                || range.start < celox_state_layout::STATE_HEADER_SIZE
                || range.end > image_size
                || arena_base.is_some_and(|base| base > range.end)
            {
                return Err(fail().into());
            }
            let result = self.emit_above(range.start, arena_base, trace, is_cancelled)?;
            if result.required_state_size as usize > range.end {
                return Err(fail().into());
            }
            result
        } else {
            self.emit_ref(arena_base, trace, is_cancelled)?
        };
        Ok(ImageEmission {
            required_state_size: image_size.max(native.required_state_size as usize),
            native,
        })
    }

    /// Emit using an arena above every generated callee's complete
    /// `required_state_size`, including its nested callees. Generated calls
    /// without a nonzero extent are rejected by the emitter.
    pub fn emit(
        self,
        arena_base: Option<usize>,
        trace: Option<&mut NativeFunctionTrace>,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<EmitResult, ChainedEmitError> {
        self.emit_ref(arena_base, trace, is_cancelled)
    }

    fn emit_ref(
        &self,
        arena_base: Option<usize>,
        trace: Option<&mut NativeFunctionTrace>,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<EmitResult, ChainedEmitError> {
        let start = self.semantic_size;
        self.emit_above(start, arena_base, trace, is_cancelled)
    }

    fn emit_above(
        &self,
        start: usize,
        arena_base: Option<usize>,
        trace: Option<&mut NativeFunctionTrace>,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<EmitResult, ChainedEmitError> {
        if is_cancelled() {
            return Err(ChainedEmitError::Cancelled);
        }
        let emit_start = self.timing.then(crate::timing::now);
        let state_size = start.max(arena_base.unwrap_or_default());
        let native_callee_end = [arena_base.unwrap_or(0)];
        let callee_ends = if arena_base.is_some() {
            &native_callee_end[..]
        } else {
            &[]
        };
        let result = if self.tick_loop {
            emit_with_plan_tick_loop(
                &self.function,
                &self.allocation.assignment,
                self.allocation.spill_frame_size,
                state_size,
                callee_ends,
                &self.destruction,
                self.check_runtime_events,
            )?
        } else {
            let mut emitted = emit_with_plan(
                &self.function,
                &self.allocation.assignment,
                self.allocation.spill_frame_size,
                state_size,
                callee_ends,
                &self.destruction,
            )?;
            if self.dual_entry {
                emitted = super::prepend_host_entry_trampoline(
                    emitted,
                    self.function.target_features.state_base(),
                )?;
            }
            emitted
        };
        if let Some(trace) = trace {
            trace.disassembly = disassemble_with_block_offsets(
                &result.code[..result.text_size],
                0,
                &result.block_offsets,
            );
        }
        if let Some(start) = emit_start {
            tracing::debug!(
                "[native-timing] emit_chained emit bytes={} elapsed={:?}",
                result.code.len(),
                start.elapsed()
            );
        }
        if let Some(start) = self.total_start {
            tracing::debug!(
                "[native-timing] emit_chained total elapsed={:?}",
                start.elapsed()
            );
        }
        Ok(result)
    }
}
