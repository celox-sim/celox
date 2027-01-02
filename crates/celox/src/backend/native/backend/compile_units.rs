//! Compiling execution units to native functions and appending their code.

use super::*;

#[cfg(any(
    feature = "x86_64-codegen",
    all(target_arch = "x86_64", not(feature = "arm64-codegen"))
))]
pub(in crate::backend::native) struct AotPgoPendingUnit {
    pub(in crate::backend::native) pre_ra_cfg_hash: u64,
    pub(in crate::backend::native) func: celox_backend_x86::native::pgo::PgoFunction,
}

#[derive(Clone, Copy)]
#[cfg_attr(
    not(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    )),
    allow(dead_code)
)]
pub(in crate::backend::native) enum CompilePgoConfig<'a> {
    Off,
    OnlineCapture,
    AotGenerate,
    AotUse {
        profile: &'a crate::NativePgoProfile,
        hot_pct: u64,
        report: bool,
    },
}

impl CompilePgoConfig<'_> {
    fn from_online_capture(capture_pgo: bool) -> Self {
        if capture_pgo {
            Self::OnlineCapture
        } else {
            Self::Off
        }
    }
}

pub(in crate::backend::native) struct CompiledNativeFunction {
    pub(in crate::backend::native) code: Vec<u8>,
    pub(in crate::backend::native) symbols: Vec<jit_mem::JitSymbol>,
    pub(in crate::backend::native) trace: Option<emit::NativeFunctionTrace>,
    pub(in crate::backend::native) required_state_size: usize,
    /// End of the private workspace, including nested generated calls.
    /// The backing allocation may extend much further to hold indexed RAMs.
    pub(in crate::backend::native) arena_end: usize,
    pub(in crate::backend::native) required_native_features: u8,
    /// 16-byte-aligned offset of the internal region entry inside `code`, when
    /// compiled with a dual host/region entry.
    pub(in crate::backend::native) region_entry_offset: Option<usize>,
    /// Size of the hot prefix text (before any 64-byte PGO cold split barrier).
    #[cfg_attr(
        not(any(
            feature = "x86_64-codegen",
            all(target_arch = "x86_64", not(feature = "arm64-codegen"))
        )),
        allow(dead_code)
    )]
    pub(in crate::backend::native) hot_text_size: usize,
    /// Retained allocated MIR blueprint for online JIT-PGO re-emission.
    #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
    pub(in crate::backend::native) pgo: Option<celox_backend_x86::native::pgo::PgoFunction>,
    /// Deferred allocated MIR blueprint waiting for final `native_memory_size`
    /// before emitting 64-bit instrumented code in `--pgo-profile-generate` mode.
    #[cfg(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    ))]
    pub(in crate::backend::native) aot_pgo_pending: Option<AotPgoPendingUnit>,
    /// Optional per-function AOT PGO telemetry for `CELOX_PGO_REPORT=1`.
    #[cfg(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    ))]
    pub(in crate::backend::native) aot_pgo_stats:
        Option<celox_backend_x86::native::pgo::PgoEmitStats>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::backend::native) enum NativeEntryMode {
    Host,
    Region,
    Dual,
}

#[cfg_attr(
    any(
        all(feature = "arm64-codegen", not(target_arch = "aarch64")),
        all(feature = "x86_64-codegen", not(target_arch = "x86_64"))
    ),
    allow(dead_code)
)]
pub(crate) struct NativeCodegenTrace {
    pub optimized_sir: String,
    pub mir: String,
    pub reactive_graph: String,
    pub state_layout: String,
}

/// Optimization context of a merged native function. Diagnostic labels do
/// not describe whether pending values can be produced outside this function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::backend::native) enum NativeMergeKind {
    /// A complete sequential group of execution units.
    Complete,
    /// A self-contained transition scheduled from current inputs.
    FromInputs,
    /// One task of a partitioned kernel; other tasks may define pending state.
    Partial,
}

pub(in crate::backend::native) enum SirSources<'a> {
    Group(&'a [&'a ExecutionUnit<RegionedAbsoluteAddr>]),
    // The scheduler has just been generated and has no other consumers.
    // Move it through optimization and ISel without retaining a second
    // set of blocks, registers or provenance for a single source.
    #[cfg(hotspot_jit)]
    Scheduler(ExecutionUnit<RegionedAbsoluteAddr>),
}

impl SirSources<'_> {
    pub(super) fn merge(self) -> (ExecutionUnit<RegionedAbsoluteAddr>, Vec<BlockId>) {
        match self {
            Self::Group(units) => {
                let (unit, provenance) = celox_sir::merge_sir_eu_refs_with_provenance(units);
                (unit, provenance.unit_entries[1..].to_vec())
            }
            #[cfg(hotspot_jit)]
            Self::Scheduler(unit) => (unit, Vec::new()),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::backend::native) fn prepare_merged_sir_pre_chain(
    sources: SirSources<'_>,
    label: &str,
    merge_kind: NativeMergeKind,
    diagnostics: &crate::optimizer::SirDiagnostics,
    cancel: Option<&CompileCancel>,
    baseline: bool,
    calls_functions: bool,
    scheduler_calls: Option<&[u32]>,
) -> Result<
    (
        crate::ir::ExecutionUnit<crate::ir::RegionedAbsoluteAddr>,
        bool,
    ),
    SimulatorError,
> {
    let verify_enabled = cfg!(debug_assertions) || diagnostics.verify_boundaries;
    let mut phase_start = diagnostics.pass_timing.then(crate::timing::now);
    let mut report_phase = |phase: &str| {
        if let Some(start) = phase_start {
            tracing::debug!(
                "[native-sir-timing] label={label} phase={phase} elapsed={:?}",
                start.elapsed()
            );
            phase_start = Some(crate::timing::now());
        }
    };
    if verify_enabled {
        #[cfg(hotspot_jit)]
        let single;
        let units = match &sources {
            SirSources::Group(units) => *units,
            #[cfg(hotspot_jit)]
            SirSources::Scheduler(unit) => {
                single = [unit];
                &single
            }
        };
        for (unit_index, unit) in units.iter().enumerate() {
            if let Err(error) = unit.verify_result() {
                return Err(codegen_err(CodegenError::SirVerification {
                    phase: format!(
                        "invalid SIR before x86 source-unit merge: {label} source unit {unit_index}"
                    ),
                    source: error,
                }));
            }
        }
    }

    let (mut sir_eu, boundaries) = sources.merge();
    // Bind calls on the unit that will proceed to optimization.
    if let Some(calls) = scheduler_calls {
        super::compile_program::bind_scheduler_callees(
            &mut sir_eu,
            crate::scheduler::CALLEE_PLACEHOLDER,
            calls,
        )?;
    }
    let verify = |eu: &crate::ir::ExecutionUnit<crate::ir::RegionedAbsoluteAddr>,
                  phase: &'static str| {
        if verify_enabled {
            eu.verify_result().map_err(|source| {
                codegen_err(CodegenError::SirVerification {
                    phase: phase.to_string(),
                    source,
                })
            })
        } else {
            Ok(())
        }
    };

    verify(&sir_eu, "before x86 merged-SIR optimization")?;
    report_phase("merge");
    if cancelled(cancel) {
        return Err(cancelled_error());
    }
    // The baseline tier keeps the finalized source-unit order and every
    // state store; the optional cross-unit transforms belong to the
    // optimizing tier. ISel/legalize/regalloc/emit still run below.
    if baseline {
        return Ok((sir_eu, false));
    }
    // These rewrites read the unit's own loads and stores, not the effects
    // of the functions it calls, nor frame slots, which no other unit sees.
    if calls_functions {
        return Ok((sir_eu, false));
    }
    if merge_kind == NativeMergeKind::FromInputs
        && crate::optimizer::sir::promote_fused_comb_static_slots(&mut sir_eu).map_err(
            |source| {
                codegen_err(CodegenError::Optimization {
                    context: "final fused comb StateSSA promotion",
                    source,
                })
            },
        )?
    {
        crate::optimizer::sir::remove_dead_sir_definitions(&mut sir_eu);
        verify(&sir_eu, "after final fused comb StateSSA promotion")?;
    }
    report_phase("comb_state_ssa");
    match merge_kind {
        NativeMergeKind::Partial => {
            crate::optimizer::sir::pass_eliminate_working_round_trip::eliminate_partial_working_round_trip(&mut sir_eu);
        }
        NativeMergeKind::Complete | NativeMergeKind::FromInputs => {
            crate::optimizer::sir::pass_eliminate_working_round_trip::eliminate_working_round_trip(
                &mut sir_eu,
                &boundaries,
            );
        }
    }
    verify(&sir_eu, "after x86 direct working rewrite")?;
    if cancelled(cancel) {
        return Err(cancelled_error());
    }
    let promoted_working =
        crate::optimizer::sir::promote_eval_apply_working_round_trips(&mut sir_eu);
    if promoted_working {
        verify(&sir_eu, "after x86 working StateSSA")?;
        crate::optimizer::sir::remove_dead_sir_definitions(&mut sir_eu);
        verify(&sir_eu, "after x86 working StateSSA DCE")?;
    }
    report_phase("working_state_ssa");
    if cancelled(cancel) {
        return Err(cancelled_error());
    }
    Ok((sir_eu, true))
}

#[allow(clippy::too_many_arguments)]
pub(in crate::backend::native) fn finalize_merged_sir_chain(
    sir_eu: &mut crate::ir::ExecutionUnit<crate::ir::RegionedAbsoluteAddr>,
    layout: &MemoryLayout,
    four_state: bool,
    label: &str,
    merge_kind: NativeMergeKind,
    diagnostics: &crate::optimizer::SirDiagnostics,
    cancel: Option<&CompileCancel>,
) -> Result<(), SimulatorError> {
    let verify_enabled = cfg!(debug_assertions) || diagnostics.verify_boundaries;
    let phase_start = diagnostics.pass_timing.then(crate::timing::now);
    crate::optimizer::sir::optimize_native_merged_chain(
        sir_eu,
        layout,
        four_state,
        merge_kind == NativeMergeKind::FromInputs,
        diagnostics,
        || cancelled(cancel),
    )
    .map_err(|source| {
        if source.kind() == celox_sir_opt::OptimizationErrorKind::Cancelled {
            codegen_err(CodegenError::Cancelled)
        } else {
            codegen_err(CodegenError::Optimization {
                context: "native merged-chain optimization",
                source,
            })
        }
    })?;
    if verify_enabled {
        sir_eu.verify_result().map_err(|source| {
            codegen_err(CodegenError::SirVerification {
                phase: "after x86 merged-chain cleanup".to_string(),
                source,
            })
        })?;
    }
    if let Some(start) = phase_start {
        tracing::debug!(
            "[native-sir-timing] label={label} phase=merged_chain elapsed={:?}",
            start.elapsed()
        );
    }
    Ok(())
}

#[cfg(hotspot_jit)]
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_merged_sir(
    sources: SirSources<'_>,
    layout: &MemoryLayout,
    four_state: bool,
    label: &str,
    merge_kind: NativeMergeKind,
    diagnostics: &crate::optimizer::SirDiagnostics,
    cancel: Option<&CompileCancel>,
    baseline: bool,
    calls_functions: bool,
    scheduler_calls: Option<&[u32]>,
) -> Result<crate::ir::ExecutionUnit<crate::ir::RegionedAbsoluteAddr>, SimulatorError> {
    let (mut sir_eu, run_chain) = prepare_merged_sir_pre_chain(
        sources,
        label,
        merge_kind,
        diagnostics,
        cancel,
        baseline,
        calls_functions,
        scheduler_calls,
    )?;
    if run_chain {
        finalize_merged_sir_chain(
            &mut sir_eu,
            layout,
            four_state,
            label,
            merge_kind,
            diagnostics,
            cancel,
        )?;
    }
    Ok(sir_eu)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn compile_units_with_entry(
    units: &[crate::ir::ExecutionUnit<crate::ir::RegionedAbsoluteAddr>],
    layout: &MemoryLayout,
    four_state: bool,
    label: &str,
    pgo_name: &str,
    x86_options: &crate::backend::X86BackendOptions,
    capture_trace: bool,
    pgo: CompilePgoConfig<'_>,
    diagnostics: &crate::optimizer::SirDiagnostics,
    cancel: Option<&CompileCancel>,
    entry_mode: NativeEntryMode,
) -> Result<CompiledNativeFunction, SimulatorError> {
    let units = units.iter().collect::<Vec<_>>();
    compile_unit_refs_with_entry(
        &units,
        layout,
        four_state,
        label,
        pgo_name,
        NativeMergeKind::Complete,
        x86_options,
        capture_trace,
        pgo,
        diagnostics,
        cancel,
        entry_mode,
        None,
        &mut |_| {},
    )
}

pub(super) fn compile_units(
    units: &[crate::ir::ExecutionUnit<crate::ir::RegionedAbsoluteAddr>],
    layout: &MemoryLayout,
    four_state: bool,
    label: &str,
    x86_options: &crate::backend::X86BackendOptions,
    capture_trace: bool,
    diagnostics: &crate::optimizer::SirDiagnostics,
    cancel: Option<&CompileCancel>,
) -> Result<CompiledNativeFunction, SimulatorError> {
    compile_units_with_entry(
        units,
        layout,
        four_state,
        label,
        label,
        x86_options,
        capture_trace,
        CompilePgoConfig::Off,
        diagnostics,
        cancel,
        NativeEntryMode::Host,
    )
}

pub(in crate::backend::native) fn compile_unit_refs(
    units: &[&crate::ir::ExecutionUnit<crate::ir::RegionedAbsoluteAddr>],
    layout: &MemoryLayout,
    four_state: bool,
    label: &str,
    merge_kind: NativeMergeKind,
    x86_options: &crate::backend::X86BackendOptions,
    capture_trace: bool,
    diagnostics: &crate::optimizer::SirDiagnostics,
    cancel: Option<&CompileCancel>,
) -> Result<CompiledNativeFunction, SimulatorError> {
    compile_unit_refs_inspected(
        units,
        layout,
        four_state,
        label,
        merge_kind,
        x86_options,
        capture_trace,
        false,
        diagnostics,
        cancel,
        false,
        None,
        &mut |_| {},
    )
}

/// [`compile_unit_refs`] that shows the merged SIR, after every SIR rewrite
/// of the native pipeline, to `inspect_prepared` before instruction
/// selection. It is not called for an empty unit list.
#[allow(clippy::too_many_arguments)]
pub(in crate::backend::native) fn compile_unit_refs_inspected(
    units: &[&crate::ir::ExecutionUnit<crate::ir::RegionedAbsoluteAddr>],
    layout: &MemoryLayout,
    four_state: bool,
    label: &str,
    merge_kind: NativeMergeKind,
    x86_options: &crate::backend::X86BackendOptions,
    capture_trace: bool,
    capture_pgo: bool,
    diagnostics: &crate::optimizer::SirDiagnostics,
    cancel: Option<&CompileCancel>,
    region_entry: bool,
    scheduler_calls: Option<&[u32]>,
    inspect_prepared: &mut dyn FnMut(&crate::ir::ExecutionUnit<crate::ir::RegionedAbsoluteAddr>),
) -> Result<CompiledNativeFunction, SimulatorError> {
    let entry_mode = if region_entry {
        NativeEntryMode::Region
    } else {
        NativeEntryMode::Host
    };
    compile_unit_refs_with_entry(
        units,
        layout,
        four_state,
        label,
        label,
        merge_kind,
        x86_options,
        capture_trace,
        CompilePgoConfig::from_online_capture(capture_pgo),
        diagnostics,
        cancel,
        entry_mode,
        scheduler_calls,
        inspect_prepared,
    )
}

#[allow(clippy::too_many_arguments)]
pub(in crate::backend::native) fn compile_unit_refs_with_entry(
    units: &[&crate::ir::ExecutionUnit<crate::ir::RegionedAbsoluteAddr>],
    layout: &MemoryLayout,
    four_state: bool,
    label: &str,
    pgo_name: &str,
    merge_kind: NativeMergeKind,
    x86_options: &crate::backend::X86BackendOptions,
    capture_trace: bool,
    pgo: CompilePgoConfig<'_>,
    diagnostics: &crate::optimizer::SirDiagnostics,
    cancel: Option<&CompileCancel>,
    entry_mode: NativeEntryMode,
    scheduler_calls: Option<&[u32]>,
    inspect_prepared: &mut dyn FnMut(&crate::ir::ExecutionUnit<crate::ir::RegionedAbsoluteAddr>),
) -> Result<CompiledNativeFunction, SimulatorError> {
    if cancelled(cancel) {
        return Err(cancelled_error());
    }
    debug_assert!(entry_mode != NativeEntryMode::Region || (NATIVE_REGIONS && !units.is_empty()));
    debug_assert!(entry_mode != NativeEntryMode::Dual || NATIVE_REGIONS);
    let timing = x86_options.diagnostics.phase_timing;
    if units.is_empty() {
        // Empty function: just return 0
        #[cfg(any(
            feature = "x86_64-codegen",
            all(target_arch = "x86_64", not(feature = "arm64-codegen"))
        ))]
        let (empty_result, empty_mir) = {
            let mut empty_func =
                super::super::mir::MFunction::new(super::super::mir::VRegAllocator::new(), vec![]);
            if entry_mode == NativeEntryMode::Dual {
                // `xor eax, eax; ret` touches neither callee-saved registers nor
                // the segment base, so offset 0 serves both host and region calls.
                empty_func.set_region_entry(true);
            }
            let mut block = super::super::mir::MBlock::new(super::super::mir::BlockId(0));
            block.push(super::super::mir::MInst::Return);
            empty_func.push_block(block);
            let mut empty_result = emit::emit(&empty_func, &regalloc::AssignmentMap::default(), 0)
                .map_err(|source| codegen_err(CodegenError::NativeEmission { source }))?;
            if entry_mode == NativeEntryMode::Dual {
                empty_result.region_entry_offset = Some(0);
            }
            let empty_mir = empty_func.to_string();
            (empty_result, empty_mir)
        };
        #[cfg(any(
            feature = "arm64-codegen",
            all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
        ))]
        let (empty_result, empty_mir) = {
            let state_size = layout
                .merged_total_size
                .checked_add(layout.triggered_bits_total_size)
                .ok_or_else(|| {
                    codegen_err(CodegenError::NativeEmission {
                        source: emit::EmitError::Range("AArch64 simulation-state size overflow"),
                    })
                })?;
            let result = emit::emit_empty(state_size)
                .map_err(|source| codegen_err(CodegenError::NativeEmission { source }))?;
            (result, "bb0:\n  Return\n".to_string())
        };
        let trace = capture_trace.then(|| emit::NativeFunctionTrace {
            optimized_sir: "<empty native function>\n".into(),
            reactive_graph: String::new(),
            state_layout: String::new(),
            mir_before_regalloc: empty_mir.clone(),
            mir_after_late_memory_folds: empty_mir.clone(),
            mir_after_scheduling: empty_mir.clone(),
            mir_after_regalloc: empty_mir,
            register_assignment: String::new(),
            spill_frame_size: 0,
            disassembly: emit::disassemble(&empty_result.code[..empty_result.text_size], 0),
        });
        let symbols = perf_symbols_for_emit_result(label, &empty_result);
        return Ok(CompiledNativeFunction {
            code: empty_result.code,
            symbols,
            trace,
            required_state_size: layout
                .merged_total_size
                .max(empty_result.required_state_size as usize),
            arena_end: empty_result.required_state_size as usize,
            #[cfg(any(
                feature = "x86_64-codegen",
                all(target_arch = "x86_64", not(feature = "arm64-codegen"))
            ))]
            required_native_features: empty_result.required_image_features,
            #[cfg(any(
                feature = "arm64-codegen",
                all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
            ))]
            required_native_features: 0,
            #[cfg(any(
                feature = "x86_64-codegen",
                all(target_arch = "x86_64", not(feature = "arm64-codegen"))
            ))]
            region_entry_offset: empty_result.region_entry_offset,
            #[cfg(any(
                feature = "arm64-codegen",
                all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
            ))]
            region_entry_offset: None,
            #[cfg(any(
                feature = "x86_64-codegen",
                all(target_arch = "x86_64", not(feature = "arm64-codegen"))
            ))]
            hot_text_size: empty_result.hot_text_size,
            #[cfg(any(
                feature = "arm64-codegen",
                all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
            ))]
            hot_text_size: empty_result.text_size,
            #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
            pgo: None,
            #[cfg(any(
                feature = "x86_64-codegen",
                all(target_arch = "x86_64", not(feature = "arm64-codegen"))
            ))]
            aot_pgo_pending: None,
            #[cfg(any(
                feature = "x86_64-codegen",
                all(target_arch = "x86_64", not(feature = "arm64-codegen"))
            ))]
            aot_pgo_stats: None,
        });
    }

    // Merge all EUs and compile the exact SIR/MIR function used at runtime.
    if timing {
        tracing::debug!(
            "[native-timing] compile_units start label={label} eus={}",
            units.len()
        );
    }
    let start = timing.then(crate::timing::now);
    // Phase timing also reports the merged-SIR phases.
    let timed_diagnostics = (timing && !diagnostics.pass_timing).then(|| {
        let mut diagnostics = diagnostics.clone();
        diagnostics.pass_timing = true;
        diagnostics
    });
    let active_diagnostics = timed_diagnostics.as_ref().unwrap_or(diagnostics);
    // A function unit, or a unit that calls one.
    let calls_functions = x86_options.function.is_some()
        || units.iter().any(|unit| {
            unit.blocks.values().any(|block| {
                block
                    .instructions
                    .iter()
                    .any(|instruction| matches!(instruction, SIRInstruction::Call { .. }))
            })
        });
    let (mut sir_eu, run_chain) = prepare_merged_sir_pre_chain(
        SirSources::Group(units),
        label,
        merge_kind,
        active_diagnostics,
        cancel,
        x86_options.baseline,
        calls_functions,
        scheduler_calls,
    )?;

    #[cfg(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    ))]
    let dual_path_plan = if four_state
        && run_chain
        && scheduler_calls.is_none()
        && !matches!(
            pgo,
            CompilePgoConfig::AotGenerate | CompilePgoConfig::AotUse { .. }
        ) {
        crate::optimizer::sir::remove_dead_sir_definitions(&mut sir_eu);
        super::four_state_fast_path::analyze_dual_path(&sir_eu, layout, label)
    } else {
        None
    };

    if run_chain {
        finalize_merged_sir_chain(
            &mut sir_eu,
            layout,
            four_state,
            label,
            merge_kind,
            active_diagnostics,
            cancel,
        )?;
    }
    inspect_prepared(&sir_eu);
    if cancelled(cancel) {
        return Err(cancelled_error());
    }
    let mut trace = capture_trace.then(emit::NativeFunctionTrace::default);
    #[cfg(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    ))]
    let (
        emit::ImageEmission {
            native: emit_result,
            required_state_size,
        },
        pgo_blueprint,
        aot_pgo_pending,
        aot_pgo_stats,
    ) = if let Some(mut plan) = dual_path_plan {
        finalize_merged_sir_chain(
            &mut plan.fast_sir,
            layout,
            false,
            label,
            merge_kind,
            active_diagnostics,
            cancel,
        )?;
        let mut fast_alloc = emit::allocate_owned_prepared_eu(
            plan.fast_sir,
            layout,
            false,
            label,
            x86_options,
            None,
            || cancelled(cancel),
        )
        .map_err(|source| {
            if matches!(source, emit::ChainedEmitError::Cancelled) {
                codegen_err(CodegenError::Cancelled)
            } else {
                codegen_err(CodegenError::NativePipeline { source })
            }
        })?;
        let mut slow_alloc = emit::allocate_owned_prepared_eu(
            sir_eu,
            layout,
            true,
            label,
            x86_options,
            trace.as_mut(),
            || cancelled(cancel),
        )
        .map_err(|source| {
            if matches!(source, emit::ChainedEmitError::Cancelled) {
                codegen_err(CodegenError::Cancelled)
            } else {
                codegen_err(CodegenError::NativePipeline { source })
            }
        })?;
        match entry_mode {
            NativeEntryMode::Host => {}
            NativeEntryMode::Region => {
                fast_alloc = fast_alloc.into_region();
                slow_alloc = slow_alloc.into_region();
            }
            NativeEntryMode::Dual => {
                fast_alloc = fast_alloc.into_dual_entry();
                slow_alloc = slow_alloc.into_dual_entry();
            }
        }
        let emitted = emit::emit_dual_path_image(
            fast_alloc,
            slow_alloc,
            &plan.guard,
            x86_options.arena_base,
            trace.as_mut(),
            || cancelled(cancel),
        )
        .map_err(|source| {
            if matches!(source, emit::ChainedEmitError::Cancelled) {
                codegen_err(CodegenError::Cancelled)
            } else {
                codegen_err(CodegenError::NativePipeline { source })
            }
        })?;
        (emitted, None, None, None)
    } else {
        let aot_fn_profile = match pgo {
            CompilePgoConfig::AotUse { profile, .. } if !x86_options.baseline => profile
                .get(pgo_name)
                .map(crate::NativePgoFunctionProfile::to_x86),
            _ => None,
        };
        let allocated = emit::allocate_owned_prepared_eu_with_pgo(
            sir_eu,
            layout,
            four_state,
            label,
            x86_options,
            aot_fn_profile.as_ref(),
            trace.as_mut(),
            || cancelled(cancel),
        )
        .map_err(|source| {
            if matches!(source, emit::ChainedEmitError::Cancelled) {
                codegen_err(CodegenError::Cancelled)
            } else {
                codegen_err(CodegenError::NativePipeline { source })
            }
        })?;
        let allocated = match entry_mode {
            NativeEntryMode::Host => allocated,
            NativeEntryMode::Region => allocated.into_region(),
            NativeEntryMode::Dual => allocated.into_dual_entry(),
        };
        match pgo {
            CompilePgoConfig::AotGenerate
                if !capture_trace && !x86_options.baseline && allocated.aot_pgo_eligible() =>
            {
                let (required_state_size, arena_end) = allocated
                    .state_size_requirements(x86_options.arena_base)
                    .map_err(|source| {
                        if matches!(source, emit::ChainedEmitError::Cancelled) {
                            codegen_err(CodegenError::Cancelled)
                        } else {
                            codegen_err(CodegenError::NativePipeline { source })
                        }
                    })?;
                let (pre_ra_cfg_hash, func) =
                    allocated.into_aot_pgo_function(x86_options.arena_base);
                let placeholder = emit::ImageEmission {
                    native: emit::EmitResult {
                        code: Vec::new(),
                        text_size: 0,
                        hot_text_size: 0,
                        frame_size: 0,
                        required_state_size: arena_end as u32,
                        block_offsets: Vec::new(),
                        required_image_features: 0,
                        region_entry_offset: None,
                    },
                    required_state_size,
                };
                (
                    placeholder,
                    None,
                    Some(AotPgoPendingUnit {
                        pre_ra_cfg_hash,
                        func,
                    }),
                    None,
                )
            }
            CompilePgoConfig::AotUse {
                hot_pct, report, ..
            } if !x86_options.baseline => {
                let emit_options = celox_backend_x86::native::pgo::PgoEmitOptions {
                    hot_pct,
                    need_block_offsets: x86_options.diagnostics.perf_map || report,
                };
                let (emission, stats) = allocated
                    .emit_for_image_with_aot_pgo(
                        x86_options.arena_base,
                        trace.as_mut(),
                        aot_fn_profile.as_ref(),
                        emit_options,
                        || cancelled(cancel),
                    )
                    .map_err(|source| {
                        if matches!(source, emit::ChainedEmitError::Cancelled) {
                            codegen_err(CodegenError::Cancelled)
                        } else {
                            codegen_err(CodegenError::NativePipeline { source })
                        }
                    })?;
                (emission, None, None, stats)
            }
            _ => {
                let capture_pgo = matches!(pgo, CompilePgoConfig::OnlineCapture)
                    && cfg!(all(target_arch = "x86_64", not(feature = "arm64-codegen")))
                    && !capture_trace
                    && !x86_options.baseline;
                let (emission, blueprint) = allocated
                    .emit_for_image_with_pgo(
                        x86_options.arena_base,
                        trace.as_mut(),
                        capture_pgo,
                        || cancelled(cancel),
                    )
                    .map_err(|source| {
                        if matches!(source, emit::ChainedEmitError::Cancelled) {
                            codegen_err(CodegenError::Cancelled)
                        } else {
                            codegen_err(CodegenError::NativePipeline { source })
                        }
                    })?;
                (emission, blueprint, None, None)
            }
        }
    };
    // Cross-codegen emits x86 code but cannot collect online PGO on this host.
    #[cfg(all(feature = "x86_64-codegen", not(target_arch = "x86_64")))]
    debug_assert!(pgo_blueprint.is_none());
    #[cfg(any(
        feature = "arm64-codegen",
        all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
    ))]
    let _ = (pgo, pgo_name);
    #[cfg(any(
        feature = "arm64-codegen",
        all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
    ))]
    let emit_result = emit::emit_prepared_eu_with_functions(
        &sir_eu,
        layout,
        four_state,
        label,
        x86_options.native_tick_loop,
        x86_options.arena_base,
        x86_options
            .functions
            .as_deref()
            .map(|functions| celox_backend_arm64::FunctionCalls {
                frames: &functions.frames,
                first_slot: functions.first_slot,
                function: x86_options.function,
            }),
        trace.as_mut(),
        || cancelled(cancel),
    )
    .map_err(|source| {
        if matches!(source, emit::ChainedEmitError::Cancelled) {
            codegen_err(CodegenError::Cancelled)
        } else {
            codegen_err(CodegenError::NativePipeline { source })
        }
    })?;
    if let Some(start) = start {
        tracing::debug!(
            "[native-timing] compile_units done label={label} bytes={} elapsed={:?}",
            emit_result.code.len(),
            start.elapsed()
        );
    }
    let symbols = perf_symbols_for_emit_result(label, &emit_result);
    #[cfg(any(
        feature = "arm64-codegen",
        all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
    ))]
    let required_state_size = emit_result.required_state_size as usize;
    Ok(CompiledNativeFunction {
        code: emit_result.code,
        symbols,
        trace,
        required_state_size,
        arena_end: emit_result.required_state_size as usize,
        #[cfg(any(
            feature = "x86_64-codegen",
            all(target_arch = "x86_64", not(feature = "arm64-codegen"))
        ))]
        required_native_features: emit_result.required_image_features,
        #[cfg(any(
            feature = "arm64-codegen",
            all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
        ))]
        required_native_features: 0,
        #[cfg(any(
            feature = "x86_64-codegen",
            all(target_arch = "x86_64", not(feature = "arm64-codegen"))
        ))]
        region_entry_offset: emit_result.region_entry_offset,
        #[cfg(any(
            feature = "arm64-codegen",
            all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
        ))]
        region_entry_offset: None,
        #[cfg(any(
            feature = "x86_64-codegen",
            all(target_arch = "x86_64", not(feature = "arm64-codegen"))
        ))]
        hot_text_size: emit_result.hot_text_size,
        #[cfg(any(
            feature = "arm64-codegen",
            all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
        ))]
        hot_text_size: emit_result.text_size,
        #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
        pgo: pgo_blueprint,
        #[cfg(any(
            feature = "x86_64-codegen",
            all(target_arch = "x86_64", not(feature = "arm64-codegen"))
        ))]
        aot_pgo_pending,
        #[cfg(any(
            feature = "x86_64-codegen",
            all(target_arch = "x86_64", not(feature = "arm64-codegen"))
        ))]
        aot_pgo_stats,
    })
}

pub(super) fn perf_symbols_for_emit_result(
    label: &str,
    result: &emit::EmitResult,
) -> Vec<jit_mem::JitSymbol> {
    let code_len = result.text_size;
    if result.block_offsets.is_empty() {
        return Vec::new();
    }

    let mut blocks = result.block_offsets.clone();
    blocks.sort_by_key(|(_, offset)| *offset);

    let mut symbols = Vec::with_capacity(blocks.len() + 2);
    let first_offset = blocks[0].1 as usize;
    if first_offset > 0 {
        symbols.push(jit_mem::JitSymbol {
            offset: 0,
            size: first_offset,
            name: format!("{label}.prologue"),
        });
    }

    for (idx, (block_id, offset)) in blocks.iter().enumerate() {
        let start = *offset as usize;
        let end = blocks
            .get(idx + 1)
            .map(|(_, next)| *next as usize)
            .unwrap_or(code_len);
        if end > start {
            let name = if block_id.0 == u32::MAX {
                format!("{label}.slow")
            } else {
                format!("{label}.bb{}", block_id.0)
            };
            symbols.push(jit_mem::JitSymbol {
                offset: start,
                size: end - start,
                name,
            });
        }
    }

    symbols
}

pub(super) const NATIVE_CODE_ENTRY_ALIGNMENT: usize = 16;

pub(in crate::backend::native) fn append_native_code(
    image: &mut Vec<u8>,
    entries: &mut Vec<NativeCodeEntry>,
    image_symbols: &mut Vec<NativeCodeSymbol>,
    name: String,
    compiled: &CompiledNativeFunction,
) -> Result<usize, SimulatorError> {
    let offset = image
        .len()
        .checked_add(NATIVE_CODE_ENTRY_ALIGNMENT - 1)
        .map(|value| value & !(NATIVE_CODE_ENTRY_ALIGNMENT - 1))
        .ok_or_else(|| codegen_message("packed native code image alignment overflow"))?;
    append_native_code_at(image, entries, image_symbols, name, compiled, offset, 0)
}

/// Append a hot native function with 4 KiB VIPT L1i cache-set coloring
/// (`target_mod = hot_cursor % 4096`) and `0xCC` trap padding so hot functions
/// do not collide on L1i sets even when cold tails sit between them.
#[cfg(any(
    feature = "x86_64-codegen",
    all(target_arch = "x86_64", not(feature = "arm64-codegen"))
))]
pub(in crate::backend::native) fn append_native_code_colored(
    image: &mut Vec<u8>,
    entries: &mut Vec<NativeCodeEntry>,
    image_symbols: &mut Vec<NativeCodeSymbol>,
    name: String,
    compiled: &CompiledNativeFunction,
    hot_cursor: &mut usize,
) -> Result<usize, SimulatorError> {
    let target_mod = *hot_cursor % 4096;
    let cur_mod = image.len() % 4096;
    let align_pad = if target_mod >= cur_mod {
        target_mod - cur_mod
    } else {
        4096 - cur_mod + target_mod
    };
    let offset = image
        .len()
        .checked_add(align_pad)
        .ok_or_else(|| codegen_message("packed native code image alignment overflow"))?;
    let res = append_native_code_at(image, entries, image_symbols, name, compiled, offset, 0xCC)?;
    *hot_cursor = hot_cursor.saturating_add(compiled.hot_text_size.max(1).next_multiple_of(64));
    Ok(res)
}

fn append_native_code_at(
    image: &mut Vec<u8>,
    entries: &mut Vec<NativeCodeEntry>,
    image_symbols: &mut Vec<NativeCodeSymbol>,
    name: String,
    compiled: &CompiledNativeFunction,
    offset: usize,
    pad_byte: u8,
) -> Result<usize, SimulatorError> {
    image.resize(offset, pad_byte);
    let end = offset
        .checked_add(compiled.code.len())
        .ok_or_else(|| codegen_message("packed native code image size overflow"))?;
    image.extend_from_slice(&compiled.code);

    if compiled.symbols.is_empty() {
        image_symbols.push(NativeCodeSymbol {
            offset,
            size: compiled.code.len(),
            name: name.clone(),
        });
    } else {
        for symbol in &compiled.symbols {
            let symbol_end = symbol
                .offset
                .checked_add(symbol.size)
                .ok_or_else(|| codegen_message("native function symbol range overflow"))?;
            if symbol_end > compiled.code.len() {
                return Err(codegen_message(format!(
                    "native function symbol `{}` exceeds its emitted code",
                    symbol.name
                )));
            }
            image_symbols.push(NativeCodeSymbol {
                offset: offset + symbol.offset,
                size: symbol.size,
                name: format!("{name}.{}", symbol.name),
            });
        }
    }

    if let Some(region_offset) = compiled.region_entry_offset.filter(|&off| off > 0) {
        debug_assert!(region_offset.is_multiple_of(NATIVE_CODE_ENTRY_ALIGNMENT));
        entries.push(NativeCodeEntry {
            name: name.clone(),
            offset,
            size: region_offset,
        });
        entries.push(NativeCodeEntry {
            name: format!("{name}.region"),
            offset: offset + region_offset,
            size: end - (offset + region_offset),
        });
    } else {
        entries.push(NativeCodeEntry {
            name,
            offset,
            size: end - offset,
        });
    }
    Ok(offset)
}

pub(in crate::backend::native) fn native_function_at(
    image: &jit_mem::JitCode,
    offset: usize,
) -> Result<NativeSimFunc, SimulatorError> {
    let ptr = image
        .entry_ptr(offset)
        .ok_or_else(|| codegen_message("native function entry exceeds packed code image"))?;
    // Safety: `offset` was returned by `append_native_code` for a complete
    // function emitted with `NativeSimFunc`'s target ABI. `image` owns the
    // executable allocation for at least as long as the returned pointer.
    Ok(unsafe { std::mem::transmute::<*const u8, NativeSimFunc>(ptr) })
}

pub(super) struct NativeCompileTask<'a> {
    pub(super) units: Vec<&'a crate::ir::ExecutionUnit<crate::ir::RegionedAbsoluteAddr>>,
    pub(super) label: &'static str,
    pub(super) merge_kind: NativeMergeKind,
    pub(super) bindings: Vec<String>,
}

pub(super) type NativeTaskBindings = HashMap<(&'static str, AbsoluteAddr), usize>;

pub(super) type NativeUnit = crate::ir::ExecutionUnit<crate::ir::RegionedAbsoluteAddr>;

/// Intern structurally equal units so identical event entries can use one native function.
#[derive(Default)]
pub(super) struct NativeUnitClasses<'a> {
    pub(super) by_unit: HashMap<*const NativeUnit, usize>,
    pub(super) by_hash: HashMap<u64, Vec<(&'a NativeUnit, usize)>>,
    pub(super) count: usize,
}

impl<'a> NativeUnitClasses<'a> {
    pub(super) fn class(&mut self, unit: &'a NativeUnit) -> usize {
        if let Some(class) = self.by_unit.get(&std::ptr::from_ref(unit)) {
            return *class;
        }
        let bucket = self.by_hash.entry(native_unit_hash(unit)).or_default();
        let class = match bucket.iter().find(|(other, _)| *other == unit) {
            Some((_, class)) => *class,
            None => {
                let class = self.count;
                self.count += 1;
                bucket.push((unit, class));
                class
            }
        };
        self.by_unit.insert(std::ptr::from_ref(unit), class);
        class
    }

    pub(super) fn classes(&mut self, units: &[&'a NativeUnit]) -> Vec<usize> {
        units.iter().map(|unit| self.class(unit)).collect()
    }
}

/// A hash of `unit` that equal units share, independent of the iteration
/// order of its maps.
pub(super) fn native_unit_hash(unit: &NativeUnit) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = fxhash::FxHasher::default();
    unit.entry_block_id.hash(&mut hasher);
    let mut blocks = unit.blocks.iter().collect::<Vec<_>>();
    blocks.sort_unstable_by_key(|(id, _)| **id);
    for (id, block) in blocks {
        id.hash(&mut hasher);
        block.id.hash(&mut hasher);
        block.params.hash(&mut hasher);
        block.instructions.hash(&mut hasher);
        block.terminator.hash(&mut hasher);
    }
    let mut registers = unit.register_map.iter().collect::<Vec<_>>();
    registers.sort_unstable_by_key(|(id, _)| **id);
    registers.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn collect_event_compile_tasks(
    sir: &LaidOutProgram,
) -> (Vec<NativeCompileTask<'_>>, NativeTaskBindings) {
    let mut tasks = Vec::new();
    let mut task_bindings = HashMap::default();
    let mut classes = NativeUnitClasses::default();
    // Edge tasks of every label share one index: a task is reused for any
    // edge trigger with equal units.
    let mut ff_tasks = HashMap::default();
    for (entry, label) in [
        (celox_sir::UpdateEntry::Transition, "eval_apply_ff"),
        (celox_sir::UpdateEntry::Sample, "eval_only_ff"),
        (celox_sir::UpdateEntry::Publish, "apply_ff"),
        (celox_sir::UpdateEntry::FromInputs, "eval_comb_apply_ff"),
    ] {
        collect_event_entry_tasks(
            sir,
            entry,
            label,
            &mut classes,
            &mut ff_tasks,
            &mut tasks,
            &mut task_bindings,
        );
    }
    (tasks, task_bindings)
}

pub(super) fn collect_event_entry_tasks<'a>(
    sir: &'a LaidOutProgram,
    entry: celox_sir::UpdateEntry,
    label: &'static str,
    classes: &mut NativeUnitClasses<'a>,
    ff_tasks: &mut HashMap<Vec<usize>, usize>,
    tasks: &mut Vec<NativeCompileTask<'a>>,
    task_bindings: &mut NativeTaskBindings,
) {
    for (addr, units) in sir.sir.updates.groups(entry) {
        let unit_refs = units.iter().collect::<Vec<_>>();
        let binding = format!("{label} trigger={}", sir.get_path(addr));
        let key = classes.classes(&unit_refs);
        let index = if let Some(&index) = ff_tasks.get(&key) {
            tasks[index].bindings.push(binding);
            index
        } else {
            let index = tasks.len();
            tasks.push(NativeCompileTask {
                units: unit_refs,
                label,
                merge_kind: if entry == celox_sir::UpdateEntry::FromInputs {
                    NativeMergeKind::FromInputs
                } else {
                    NativeMergeKind::Complete
                },
                bindings: vec![binding],
            });
            ff_tasks.insert(key, index);
            index
        };
        task_bindings.insert((label, *addr), index);
    }
}
