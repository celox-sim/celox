use crate::HashSet;

use veryl_parser::resource_table::StrId;

pub(crate) use celox_frontend_veryl::BuildConfig;
pub(crate) mod loop_provenance;
use crate::ir::{RegionedAbsoluteAddr, RuntimeProgram, STABLE_REGION, SirProgram, UnoptimizedSir};

pub use celox_frontend_veryl::ParserError;

#[cfg(test)]
pub use celox_frontend_veryl::parse_ir;
use celox_frontend_veryl::parse_ir_with_loop_provenance;

/// Veryl projects the state accessed by its late-compiled testbench before
/// handing the remaining combinational nets to the shared graph optimizer.
fn veryl_schedule_options(
    options: &crate::optimizer::OptimizeOptions,
) -> celox_frontend_core::ParallelScheduleOptions {
    let mut schedule = crate::optimizer::parallel_schedule_options(options);
    schedule.unobserved_nets = options.unobserved_nets();
    schedule
}

fn apply_event_write_hints(
    scheduled: &mut celox_frontend_core::ScheduledRtl,
    hints: celox_frontend_core::EventWriteHints,
    diagnostics: &crate::RuntimeDiagnostics,
) -> Result<(), ParserError> {
    let mut pending = hints.direct_ff_writes.into_iter().collect::<Vec<_>>();
    pending.sort_unstable_by_key(|(event, _)| *event);
    while let Some((event, direct_ff_writes)) = pending.pop() {
        let Some(units) = scheduled
            .sir
            .updates
            .at(&event, celox_sir::UpdateEntry::FromInputs)
        else {
            return Err(ParserError::illegal_context(
                "fused comb/FF optimization hints",
                format!("event {event} has hints but no scheduled SIR"),
                None,
            ));
        };
        // Clock and reset events can share the exact same fused source SIR.
        // Establish equivalence before rewriting either copy; event-specific
        // triggers are injected after this pass. Hints must agree as well.
        let mut aliases = Vec::new();
        pending.retain(|(candidate, writes)| {
            if writes == &direct_ff_writes
                && scheduled
                    .sir
                    .updates
                    .at(candidate, celox_sir::UpdateEntry::FromInputs)
                    == Some(units)
            {
                aliases.push(*candidate);
                false
            } else {
                true
            }
        });
        let units = scheduled
            .sir
            .updates
            .events
            .get_mut(&event)
            .unwrap()
            .entry_mut(celox_sir::UpdateEntry::FromInputs)
            .unwrap();
        for unit in units {
            let start = diagnostics.phase_timing.then(crate::timing::now);
            let removed =
                crate::optimizer::sir::eliminate_shared_comb_state_stores(unit, &direct_ff_writes)
                    .map_err(|error| {
                        ParserError::illegal_context(
                            "shared comb/FF state-publication DSE",
                            error.to_string(),
                            None,
                        )
                    })?;
            if removed != 0 {
                crate::optimizer::sir::remove_dead_sir_definitions(unit);
            }
            if let Some(start) = start {
                tracing::debug!("[phase-timing] fused_state_dse: {:?}", start.elapsed());
            }
            let start = diagnostics.phase_timing.then(crate::timing::now);
            if crate::optimizer::sir::promote_fused_comb_static_slots(unit).map_err(|error| {
                ParserError::illegal_context(
                    "fused comb StateSSA promotion",
                    error.to_string(),
                    None,
                )
            })? {
                crate::optimizer::sir::remove_dead_sir_definitions(unit);
            }
            if let Some(start) = start {
                tracing::debug!("[phase-timing] fused_state_ssa: {:?}", start.elapsed());
            }
        }
        if diagnostics.phase_timing {
            tracing::debug!(
                "[fused-state-cache] event={event} aliases={}",
                aliases.len()
            );
        }
        for alias in aliases {
            let optimized = scheduled.sir.updates.events[&event]
                .entry(celox_sir::UpdateEntry::FromInputs)
                .unwrap()
                .clone();
            scheduled
                .sir
                .updates
                .events
                .get_mut(&alias)
                .unwrap()
                .set(celox_sir::UpdateEntry::FromInputs, optimized);
        }
    }
    Ok(())
}

fn dump_addr_map_if_requested(program: &RuntimeProgram, diagnostics: &crate::RuntimeDiagnostics) {
    let Some(raw_filter) = diagnostics.address_map_filter.as_deref() else {
        return;
    };

    let filter = parse_addr_map_filter(raw_filter);
    let mut entries = Vec::new();
    for instance in program.design.instances() {
        for address in instance.state_addresses() {
            let variable = program.design.variable(address).unwrap();
            let inst_key = instance.id.0.to_string();
            let var_key = normalized_addr_id(&variable.source_id.to_string());
            if let Some(filter) = &filter
                && !filter.contains(&(inst_key, var_key))
            {
                continue;
            }
            entries.push((instance, variable));
        }
    }

    entries.sort_by(|(a_instance, a_variable), (b_instance, b_variable)| {
        (a_instance.id.0, a_variable.source_id).cmp(&(b_instance.id.0, b_variable.source_id))
    });

    for (instance, variable) in entries {
        let metadata = &program.design.state_objects[&variable.address];
        tracing::debug!(
            "[addr-map] inst={} var={} state={} module={} path={} width={} array_dims={:?} 4state={} kind={:?} var_kind={}",
            instance.id,
            variable.source_id,
            variable.address,
            instance.module_name,
            program.get_path(&variable.address),
            metadata.width,
            metadata.array_dims,
            metadata.is_4state,
            metadata.kind,
            variable.var_kind.description(),
        );
    }
}

fn parse_addr_map_filter(raw: &str) -> Option<HashSet<(String, String)>> {
    if raw.is_empty() {
        return None;
    }
    let mut filter = HashSet::default();
    for item in raw
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
    {
        let Some((inst, var)) = item.split_once(':') else {
            continue;
        };
        filter.insert((normalized_addr_id(inst), normalized_addr_id(var)));
    }
    (!filter.is_empty()).then_some(filter)
}

fn normalized_addr_id(raw: &str) -> String {
    raw.trim()
        .trim_start_matches("inst")
        .trim_start_matches("var")
        .to_string()
}

#[derive(Clone, Copy)]
enum UnitRole {
    Observation,
    Event(celox_sir::UpdateEntry),
    Process,
    Function,
}

impl UnitRole {
    fn name(self) -> &'static str {
        use celox_sir::UpdateEntry::*;
        match self {
            Self::Observation => "observation",
            Self::Event(Transition) => "transition",
            Self::Event(FromInputs) => "from inputs",
            Self::Event(Sample) => "sample",
            Self::Event(Publish) => "publish",
            Self::Process => "processes",
            Self::Function => "functions",
        }
    }
}

fn verify_program_sir(
    sir: &SirProgram,
    program: &RuntimeProgram,
    phase: &'static str,
) -> Result<(), ParserError> {
    use celox_sir::UpdateEntry;
    let units = sir
        .updates
        .observe
        .iter()
        .enumerate()
        .map(|(i, eu)| (UnitRole::Observation, i, eu))
        .chain(sir.updates.events.values().flat_map(|event| {
            [
                UpdateEntry::Transition,
                UpdateEntry::FromInputs,
                UpdateEntry::Sample,
                UpdateEntry::Publish,
            ]
            .into_iter()
            .flat_map(|entry| {
                event
                    .entry(entry)
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .map(move |(i, eu)| (UnitRole::Event(entry), i, eu))
            })
        }))
        .chain(
            sir.processes
                .iter()
                .enumerate()
                .map(|(unit, eu)| (UnitRole::Process, unit, eu)),
        )
        .chain(
            sir.functions
                .iter()
                .enumerate()
                .map(|(unit, function)| (UnitRole::Function, unit, &function.unit)),
        );
    sir.verify_functions()
        .map_err(|error| ParserError::SirVerify {
            phase,
            group: "functions",
            unit: 0,
            error,
        })?;
    for (role, unit, eu) in units {
        let group = role.name();
        verify_memory_offset_contract(program, eu).map_err(|error| ParserError::SirVerify {
            phase,
            group,
            unit,
            error,
        })?;
        verify_region_contract(role, eu).map_err(|error| ParserError::SirVerify {
            phase,
            group,
            unit,
            error,
        })?;
        eu.verify_result().map_err(|error| ParserError::SirVerify {
            phase,
            group,
            unit,
            error,
        })?;
    }
    Ok(())
}

pub(crate) fn verify_memory_offset_contract(
    program: &RuntimeProgram,
    eu: &crate::ir::ExecutionUnit<RegionedAbsoluteAddr>,
) -> Result<(), crate::ir::verify::SirVerifyError> {
    celox_sir_opt::verify_memory_offset_contract(&program.design, eu)
}

fn verify_region_contract(
    role: UnitRole,
    eu: &crate::ir::ExecutionUnit<RegionedAbsoluteAddr>,
) -> Result<(), crate::ir::verify::SirVerifyError> {
    use crate::ir::{SIRInstruction, SIROffset, SPARSE_WORKING_REGION};
    use celox_sir::UpdateEntry::{FromInputs, Publish, Sample, Transition};

    for block in eu.blocks.values() {
        for (index, inst) in block.instructions.iter().enumerate() {
            match inst {
                // The frame slots of a function unit.
                SIRInstruction::Load(_, addr, _, _)
                | SIRInstruction::Store(addr, _, _, _, _, _)
                    if addr.region == crate::ir::FRAME_REGION
                        && matches!(role, UnitRole::Function) => {}
                SIRInstruction::Load(_, addr, _, _)
                | SIRInstruction::Store(addr, _, _, _, _, _)
                    if addr.region > SPARSE_WORKING_REGION =>
                {
                    return Err(crate::ir::verify::SirVerifyError::instruction(
                        "REGION.KNOWN_MEMORY_REGION",
                        block.id,
                        index,
                        format!("unknown memory region {}", addr.region),
                    ));
                }
                SIRInstruction::Commit(src, dst, _, _, _)
                    if src.region > SPARSE_WORKING_REGION || dst.region > SPARSE_WORKING_REGION =>
                {
                    return Err(crate::ir::verify::SirVerifyError::instruction(
                        "REGION.KNOWN_MEMORY_REGION",
                        block.id,
                        index,
                        format!("unknown Commit region pair {}→{}", src.region, dst.region),
                    ));
                }
                SIRInstruction::Load(_, addr, _, _) if addr.region == SPARSE_WORKING_REGION => {
                    return Err(crate::ir::verify::SirVerifyError::instruction(
                        "REGION.SPARSE_IS_NOT_READABLE",
                        block.id,
                        index,
                        "FF sparse next-state storage cannot be loaded; FF RHS values read STABLE",
                    ));
                }
                SIRInstruction::Store(addr, _, _, _, _, _)
                    if addr.region == SPARSE_WORKING_REGION
                        && !matches!(role, UnitRole::Event(Transition | FromInputs | Sample)) =>
                {
                    return Err(crate::ir::verify::SirVerifyError::instruction(
                        "REGION.SPARSE_STORE_IN_EVALUATOR",
                        block.id,
                        index,
                        format!("SPARSE Store is not valid in {}", role.name()),
                    ));
                }
                SIRInstruction::Commit(src, dst, offset, _, triggers)
                    if src.region == SPARSE_WORKING_REGION =>
                {
                    if dst.region != STABLE_REGION
                        || !matches!(role, UnitRole::Event(Transition | FromInputs | Publish))
                        || !matches!(offset, SIROffset::Static(0))
                        || !triggers.is_empty()
                    {
                        return Err(crate::ir::verify::SirVerifyError::instruction(
                            "REGION.SPARSE_COMMIT_FORM",
                            block.id,
                            index,
                            "SPARSE Commit must be an untriggered full-range SPARSE→STABLE apply",
                        ));
                    }
                }
                SIRInstruction::Commit(_, dst, _, _, _) if dst.region == SPARSE_WORKING_REGION => {
                    return Err(crate::ir::verify::SirVerifyError::instruction(
                        "REGION.SPARSE_IS_NOT_COMMIT_DESTINATION",
                        block.id,
                        index,
                        "SPARSE is populated by Store, not by Commit",
                    ));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

pub(crate) fn finalize_scheduled_rtl(
    scheduled: celox_frontend_core::ScheduledRtlOutput,
    mut testbench_source: Option<celox_frontend_veryl::VerylTestbenchSource>,
    four_state: bool,
    trace_opts: &crate::debug::TraceOptions,
    trace: Option<&mut crate::debug::CompilationTrace>,
    optimize_options: &crate::optimizer::OptimizeOptions,
    diagnostics: &crate::RuntimeDiagnostics,
    preserve_element_storage_layout: bool,
    testbench_random_seed: Option<u64>,
    component_libraries: Vec<celox_testbench::ComponentLibrary>,
    component_file_base: Option<std::path::PathBuf>,
    bindings: Option<&mut crate::testbench_compile::staging::Bindings>,
) -> Result<crate::ir::OptimizedSir, ParserError> {
    let project_start = diagnostics.phase_timing.then(crate::timing::now);
    let projected = project_scheduled_rtl(
        scheduled,
        testbench_source.as_mut(),
        component_libraries,
        component_file_base,
        testbench_random_seed,
        four_state,
        diagnostics,
        bindings,
    );
    if let Some(start) = project_start {
        tracing::debug!("[phase-timing] project: {:?}", start.elapsed());
    }
    projected.and_then(|(sir, runtime)| {
        optimize_scheduled_program(
            sir,
            runtime,
            four_state,
            trace_opts,
            trace,
            optimize_options,
            diagnostics,
            preserve_element_storage_layout,
        )
    })
}

/// Lower scheduled RTL through testbench compilation and runtime projection,
/// stopping before the SIR optimization pipeline. The returned
/// [`UnoptimizedSir`] is complete input for either the cheap Tier-0 path or
/// the full optimizing path via [`optimize_scheduled_program`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn project_scheduled_rtl(
    mut scheduled: celox_frontend_core::ScheduledRtlOutput,
    testbench_source: Option<&mut celox_frontend_veryl::VerylTestbenchSource>,
    component_libraries: Vec<celox_testbench::ComponentLibrary>,
    component_file_base: Option<std::path::PathBuf>,
    testbench_random_seed: Option<u64>,
    four_state: bool,
    diagnostics: &crate::RuntimeDiagnostics,
    mut bindings: Option<&mut crate::testbench_compile::staging::Bindings>,
) -> Result<(crate::ir::SirProgram, crate::ir::RuntimeProgram), ParserError> {
    apply_event_write_hints(
        &mut scheduled.scheduled,
        scheduled.event_write_hints,
        diagnostics,
    )?;
    scheduled.scheduled.inject_triggers();
    let mut testbench = if let Some(testbench_source) = testbench_source {
        testbench_source.component_libraries = component_libraries;
        testbench_source.component_file_base = component_file_base;
        crate::testbench_compile::project_observability(
            &scheduled.scheduled.frontend_lookup,
            &mut scheduled.scheduled.runtime_schema,
            testbench_source,
        )?;
        crate::testbench_compile::compile_semantic_testbench(
            &scheduled.scheduled.frontend_lookup,
            scheduled.scheduled.runtime_schema.runtime_event_sites.len(),
            testbench_source,
            testbench_random_seed,
            bindings.as_deref_mut(),
        )?
    } else {
        None
    };
    let (mut sir, mut runtime) =
        RuntimeProgram::from_scheduled(scheduled.scheduled).map_err(|error| {
            ParserError::illegal_context("runtime design projection", error.to_string(), None)
        })?;
    if let Some(testbench) = &mut testbench {
        crate::testbench_compile::lower_expressions(&mut sir, &mut runtime, testbench, four_state)
            .and_then(|()| {
                // Staged kernels already folded waits at the shared Veryl
                // boundary, before assigning their continuation identities.
                if bindings.is_none() {
                    testbench.fold_clock_waits();
                }
                crate::testbench_compile::lower_processes(
                    &mut sir,
                    &mut runtime,
                    testbench,
                    four_state,
                    bindings,
                )
            })
            .map_err(|error| ParserError::illegal_context("testbench SIR lowering", error, None))?;
    }
    // TB expressions and processes are appended after symbolic scheduling.
    // Keep its per-process control arrays aligned with the final kernel list.
    if let Some(scheduler) = &mut runtime.runtime_schema.scheduler {
        while scheduler.slots.wake.len() < runtime.runtime_schema.processes.len() {
            scheduler
                .slots
                .wake
                .push(runtime.design.allocate_testbench_slot(64, false));
            scheduler
                .slots
                .waiting
                .push(runtime.design.allocate_testbench_slot(8, false));
            scheduler
                .slots
                .baseline
                .push(runtime.design.allocate_testbench_slot(8, false));
        }
    }
    runtime.testbench = testbench;
    dump_addr_map_if_requested(&runtime, diagnostics);
    Ok((sir, runtime))
}

/// Run the SIR optimization pipeline over a projected program and finalize
/// it into [`OptimizedSir`]. This is the second half of
/// [`finalize_scheduled_rtl`], split out so the tiered fast-start path can
/// build Tier-0 from [`project_scheduled_rtl`] output while the full
/// pipeline runs in the background.
#[allow(clippy::too_many_arguments)]
pub(crate) fn optimize_scheduled_program(
    sir: crate::ir::SirProgram,
    runtime: crate::ir::RuntimeProgram,
    four_state: bool,
    trace_opts: &crate::debug::TraceOptions,
    mut trace: Option<&mut crate::debug::CompilationTrace>,
    optimize_options: &crate::optimizer::OptimizeOptions,
    diagnostics: &crate::RuntimeDiagnostics,
    preserve_element_storage_layout: bool,
) -> Result<crate::ir::OptimizedSir, ParserError> {
    let phase_timing = diagnostics.phase_timing;
    macro_rules! timed_phase {
        ($label:expr, $body:expr) => {{
            if phase_timing {
                let start = crate::timing::now();
                let result = $body;
                tracing::debug!("[phase-timing] {}: {:?}", $label, start.elapsed());
                result
            } else {
                $body
            }
        }};
    }

    let mut program = UnoptimizedSir::new(sir, runtime);
    #[cfg(feature = "host-runtime")]
    if !optimize_options.value_change_objects().is_empty() {
        // The builder rejects a path that names no signal after layout.
        let watched = optimize_options
            .value_change_objects()
            .iter()
            .filter_map(|path| program.runtime.hierarchical_signal_addr(path))
            .collect();
        crate::value_change::instrument(&mut program.sir, &watched);
    }
    debug_assert!(
        program.sir.calls_summarized(),
        "the program's call effects are stale"
    );
    if let Some(t) = trace.as_deref_mut()
        && trace_opts.pre_optimized_sir
    {
        t.pre_optimized_sir = Some(program.clone());
    }

    let verify_boundaries =
        cfg!(debug_assertions) || optimize_options.diagnostics.verify_boundaries;
    if verify_boundaries {
        timed_phase!(
            "verify_sir_before_optimize",
            verify_program_sir(&program.sir, &program.runtime, "before optimization")
        )?;
    }
    // Phase timing also reports the optimizer's internal phases.
    let timed_options = (phase_timing && !optimize_options.diagnostics.pass_timing).then(|| {
        let mut options = optimize_options.clone();
        options.diagnostics.pass_timing = true;
        options
    });
    let optimize_options = timed_options.as_ref().unwrap_or(optimize_options);
    timed_phase!("optimize", {
        if preserve_element_storage_layout {
            crate::optimizer::optimize_preserving_element_storage(
                &mut program,
                four_state,
                optimize_options,
            )
        } else {
            crate::optimizer::optimize(&mut program, four_state, optimize_options)
        }
    });
    if verify_boundaries {
        timed_phase!(
            "verify_sir_after_optimize",
            verify_program_sir(&program.sir, &program.runtime, "after optimization")
        )?;
    }

    let program = program.into_optimized();
    if let Some(t) = trace
        && trace_opts.post_optimized_sir
    {
        t.post_optimized_sir = Some(program.clone());
    }
    Ok(program)
}

pub fn parse(
    top: &StrId,
    ir: &veryl_analyzer::ir::Ir,
    loop_provenance: &loop_provenance::LoopProvenance,
    config: &BuildConfig,
    ignored_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )],
    true_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )],
    four_state: bool,
    trace_opts: &crate::debug::TraceOptions,
    mut trace: Option<&mut crate::debug::CompilationTrace>,
    optimize_options: &crate::optimizer::OptimizeOptions,
    diagnostics: &crate::RuntimeDiagnostics,
    preserve_element_storage_layout: bool,
    testbench_random_seed: Option<u64>,
    component_libraries: Vec<celox_testbench::ComponentLibrary>,
    component_file_base: Option<std::path::PathBuf>,
    bindings: Option<&mut crate::testbench_compile::staging::Bindings>,
) -> Result<
    (
        crate::ir::OptimizedSir,
        Vec<celox_frontend_veryl::FrontendDiagnostic>,
    ),
    ParserError,
> {
    debug_assert!(
        loop_provenance.is_consistent_with(ir),
        "loop provenance must describe the analyzer IR passed to the parser"
    );
    let phase_timing = diagnostics.phase_timing;

    macro_rules! timed_phase {
        ($label:expr, $body:expr) => {{
            if phase_timing {
                let start = crate::timing::now();
                let result = $body;
                tracing::debug!("[phase-timing] {}: {:?}", $label, start.elapsed());
                result
            } else {
                $body
            }
        }};
    }

    let (result, hierarchy) = timed_phase!(
        "parse_ir",
        if let Some(b) = bindings.as_deref() {
            celox_frontend_veryl::hierarchy::parse_bound_testbench(
                ir,
                loop_provenance,
                config,
                top,
                &b.instances,
            )
            .map(|(source, hierarchy)| (source, Some(hierarchy)))
        } else {
            parse_ir_with_loop_provenance(ir, loop_provenance, config, top)
                .map(|source| (source, None))
        }
    )?;
    if let Some(t) = trace.as_deref_mut()
        && trace_opts.analyzer_ir
    {
        t.analyzer_ir = Some(ir.to_string());
    }
    let frontend_trace_options = trace_opts.frontend(diagnostics);
    let mut frontend_trace = celox_frontend_core::FrontendTrace::default();
    let scheduled = timed_phase!(
        "flatten",
        celox_frontend_veryl::schedule_with_hierarchy(
            result,
            hierarchy,
            config,
            ignored_loops,
            true_loops,
            four_state,
            &veryl_schedule_options(optimize_options),
            &frontend_trace_options,
            trace.is_some().then_some(&mut frontend_trace),
        )
    );
    if let Some(trace) = trace.as_deref_mut() {
        trace.absorb_frontend(frontend_trace);
    }
    let scheduled = scheduled?;
    let celox_frontend_veryl::VerylScheduledRtlOutput {
        scheduled,
        event_write_hints,
        testbench_source,
        dynamic_for_diagnostics,
    } = scheduled;
    let program = finalize_scheduled_rtl(
        celox_frontend_core::ScheduledRtlOutput {
            scheduled,
            event_write_hints,
        },
        Some(testbench_source),
        four_state,
        trace_opts,
        trace,
        optimize_options,
        diagnostics,
        preserve_element_storage_layout,
        testbench_random_seed,
        component_libraries,
        component_file_base,
        bindings,
    )?;
    Ok((program, dynamic_for_diagnostics))
}

/// SystemVerilog input to the lowering pipeline: either raw source text or
/// already-preprocessed token units (optionally accompanied by small generated
/// SV wrappers such as a multi-top root or mixed-language interface behavior).
#[derive(Clone, Copy)]
pub(crate) enum SvInput<'a> {
    Raw(&'a [(&'a str, &'a std::path::Path)]),
    Preprocessed(
        &'a celox_frontend_sv::PreprocessedSv,
        &'a [(&'a str, &'a std::path::Path)],
    ),
}

impl<'a> SvInput<'a> {
    #[cfg(feature = "host-runtime")]
    pub(crate) fn is_empty(&self) -> bool {
        match self {
            Self::Raw(sources) => sources.is_empty(),
            Self::Preprocessed(preprocessed, extra) => preprocessed.is_empty() && extra.is_empty(),
        }
    }

    pub(crate) fn component_names(
        &self,
        first_modules: bool,
    ) -> Result<fxhash::FxHashSet<String>, celox_frontend_sv::AnalyzerError> {
        match self {
            Self::Raw(sources) => celox_frontend_sv::component_names(sources, first_modules),
            Self::Preprocessed(preprocessed, extra) => {
                let mut names =
                    celox_frontend_sv::component_names_preprocessed(preprocessed, first_modules)?;
                if !extra.is_empty() {
                    names.extend(celox_frontend_sv::component_names(extra, first_modules)?);
                }
                Ok(names)
            }
        }
    }

    pub(crate) fn component_references(
        &self,
        first_modules: bool,
    ) -> Result<fxhash::FxHashSet<String>, celox_frontend_sv::AnalyzerError> {
        match self {
            Self::Raw(sources) => celox_frontend_sv::component_references(sources, first_modules),
            Self::Preprocessed(preprocessed, extra) => {
                celox_frontend_sv::component_references_preprocessed(
                    preprocessed,
                    extra,
                    first_modules,
                )
            }
        }
    }

    pub(crate) fn module_interfaces(
        &self,
        first_modules: bool,
    ) -> Result<celox_frontend_sv::ModuleInterfaces, celox_frontend_sv::AnalyzerError> {
        match self {
            Self::Raw(sources) => celox_frontend_sv::module_interfaces(sources, first_modules),
            Self::Preprocessed(preprocessed, extra) => {
                celox_frontend_sv::module_interfaces_preprocessed(
                    preprocessed,
                    extra,
                    first_modules,
                )
            }
        }
    }
}

pub fn parse_sv(
    sources: SvInput<'_>,
    top: &str,
    parameter_overrides: &[(String, celox_frontend_sv::analyzer_ir::ConstExpr)],
    config: &BuildConfig,
    ignored_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )],
    true_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )],
    four_state: bool,
    trace_opts: &crate::debug::TraceOptions,
    mut trace: Option<&mut crate::debug::CompilationTrace>,
    optimize_options: &crate::optimizer::OptimizeOptions,
    diagnostics: &crate::RuntimeDiagnostics,
    diagnostic_policy: &crate::DiagnosticPolicy,
    sv_timescale: Option<crate::SvTimescale>,
    legacy_empty_reductions: bool,
    preserve_element_storage_layout: bool,
    testbench_random_seed: Option<u64>,
    component_libraries: Vec<celox_testbench::ComponentLibrary>,
    component_file_base: Option<std::path::PathBuf>,
    warnings: &mut Vec<celox_frontend_sv::FrontendWarning>,
    force_signals: &[String],
    tops: &[String],
    execution: Option<celox_frontend_core::direct::Interpretation>,
    tier: Option<&mut dyn celox_frontend_sv::TieredCompilation>,
) -> Result<Option<celox_frontend_core::direct::Lowered<crate::ir::OptimizedSir>>, ParserError> {
    use celox_frontend_core::direct::Lowered;
    let mut analysis_options = celox_frontend_sv::AnalysisOptions {
        recursion_report: diagnostics
            .sv_recursion_report
            .as_deref()
            .map(std::sync::Arc::from),
        force_out_of_line_calls: diagnostics.sv_force_out_of_line,
        ff_next_state: optimize_options.is_enabled(crate::optimizer::SirPass::NextStateDag),
        ff_next_state_report: diagnostics
            .sv_ff_next_state_report
            .as_deref()
            .map(std::sync::Arc::from),
        constant_call_check: diagnostics
            .sv_constant_call_check
            .as_deref()
            .map(std::sync::Arc::from),
        ..diagnostic_policy.sv_options(sv_timescale, legacy_empty_reductions)
    };
    // Several top-level modules are instantiated by one root that stands
    // for `$root` (IEEE 1800-2023 23.3.1); one top is the root itself.
    // The explicit :config suffix distinguishes the config namespace from
    // modules, which may use the same name (33.4.1.1). An escaped module
    // name can itself contain a colon.
    let configured;
    let tops = if !top.starts_with('\\')
        && let Some(name) = top.strip_suffix(":config")
        && tops.len() <= 1
    {
        let plan = match sources {
            SvInput::Raw(raw) => celox_frontend_sv::configuration_plan(
                raw,
                name,
                analysis_options.first_duplicate_module,
            ),
            SvInput::Preprocessed(preprocessed, _) => {
                celox_frontend_sv::configuration_plan_preprocessed(
                    preprocessed,
                    name,
                    analysis_options.first_duplicate_module,
                )
            }
        }
        .map_err(|error| sv_analysis_error(error, sources))?;
        configured = std::sync::Arc::new(plan);
        analysis_options.configuration = Some(configured.clone());
        configured.tops.as_slice()
    } else {
        tops
    };
    let root_name;
    let root_source;
    let mut joint_sources;
    let (sources, top) = if tops.len() > 1 {
        // A parameter override names a parameter of the one top.
        if !parameter_overrides.is_empty() {
            return Err(sv_analysis_error(
                celox_frontend_sv::AnalyzerError::Unsupported(
                    "parameter overrides of a design with several top-level modules".into(),
                ),
                sources,
            ));
        }
        let names: Vec<_> = tops.iter().map(String::as_str).collect();
        (root_name, root_source) = match sources {
            SvInput::Raw(raw) => {
                celox_frontend_sv::top_level_root_source(raw, &names, analysis_options.clone())
            }
            SvInput::Preprocessed(preprocessed, _) => {
                celox_frontend_sv::top_level_root_source_preprocessed(
                    preprocessed,
                    &names,
                    analysis_options.clone(),
                )
            }
        }
        .map_err(|error| sv_analysis_error(error, sources))?;
        analysis_options.generated_root = true;
        let root_entry = (
            root_source.as_str(),
            std::path::Path::new("<top-level modules>"),
        );
        let sv_input = match sources {
            SvInput::Raw(raw) => {
                joint_sources = raw.to_vec();
                joint_sources.push(root_entry);
                SvInput::Raw(joint_sources.as_slice())
            }
            SvInput::Preprocessed(preprocessed, extra) => {
                joint_sources = extra.to_vec();
                joint_sources.push(root_entry);
                SvInput::Preprocessed(preprocessed, joint_sources.as_slice())
            }
        };
        (sv_input, root_name.as_str())
    } else if let [top] = tops {
        (sources, top.as_str())
    } else {
        (sources, top)
    };
    let configured_parameters;
    let parameter_overrides = if let Some(configuration) = &analysis_options.configuration
        && tops.len() == 1
    {
        configured_parameters = configuration.top_parameters(top, parameter_overrides);
        &configured_parameters
    } else {
        parameter_overrides
    };
    let frontend_trace_options = trace_opts.frontend(diagnostics);
    let mut frontend_trace = celox_frontend_core::FrontendTrace::default();
    let schedule_options = || {
        let mut schedule_options = crate::optimizer::parallel_schedule_options(optimize_options);
        if !force_signals.is_empty() {
            // Native code applies explicit forces to reads the SLT has already
            // folded, outside any partition's dependencies.
            schedule_options.settle = celox_frontend_core::SettlePartitionMode::Off;
        } else {
            // Every reader of a pure SystemVerilog design is one of its own
            // units, which the frontend sees; a host testbench compiled after
            // it could read any signal.
            schedule_options.unobserved_nets = optimize_options.unobserved_nets();
        }
        schedule_options
    };
    let frontend_start = diagnostics.phase_timing.then(crate::timing::now);
    let scheduled = match sources {
        SvInput::Raw(raw) => celox_frontend_sv::elaborate_sources_with_tiering(
            raw,
            top,
            parameter_overrides,
            ignored_loops,
            true_loops,
            four_state,
            schedule_options,
            &frontend_trace_options,
            trace.is_some().then_some(&mut frontend_trace),
            config.allow_inferred_latches,
            warnings,
            analysis_options,
            force_signals,
            execution,
            tier,
        ),
        SvInput::Preprocessed(preprocessed, extra) => {
            celox_frontend_sv::elaborate_preprocessed_with_tiering(
                preprocessed,
                extra,
                top,
                parameter_overrides,
                ignored_loops,
                true_loops,
                four_state,
                schedule_options,
                &frontend_trace_options,
                trace.is_some().then_some(&mut frontend_trace),
                config.allow_inferred_latches,
                warnings,
                analysis_options,
                force_signals,
                execution,
                tier,
            )
        }
    }
    .map_err(|error| match error {
        celox_frontend_sv::FrontendError::Lowering(error) => error.into(),
        celox_frontend_sv::FrontendError::Analyzer(error) => sv_analysis_error(error, sources),
    })?;
    if let Some(start) = frontend_start {
        tracing::debug!("[phase-timing] sv_frontend: {:?}", start.elapsed());
    }
    if let Some(trace) = trace.as_deref_mut() {
        trace.absorb_frontend(frontend_trace);
    }
    let scheduled = match scheduled {
        None => return Ok(None),
        Some(Lowered::Direct(plan)) => return Ok(Some(Lowered::Direct(plan))),
        Some(Lowered::Scheduled(scheduled)) => scheduled,
    };
    let mut program = finalize_scheduled_rtl(
        scheduled,
        None,
        four_state,
        trace_opts,
        trace,
        optimize_options,
        diagnostics,
        preserve_element_storage_layout,
        testbench_random_seed,
        component_libraries,
        component_file_base,
        None,
    )?;
    set_sv_reflection_paths(&mut program.runtime.design);
    Ok(Some(Lowered::Scheduled(program)))
}

/// SV generate scopes can share a display path component with their child
/// instance. Expose each scope separately without changing instance lookup.
pub(crate) fn set_sv_reflection_paths(design: &mut crate::ir::RuntimeDesign) {
    let paths = design
        .instances()
        .filter(|instance| instance.display_path.iter().any(|part| part.contains('.')))
        .filter_map(|instance| {
            let scopes = sv_reflection_scope_segments(&instance.display_path);
            (scopes != instance.display_path).then_some((instance.id, scopes))
        })
        .collect();
    design.set_reflection_instance_paths(paths);
}

/// Split only SystemVerilog hierarchy separators. Escaped identifiers retain
/// their spelling and whitespace terminator (IEEE 1800-2023 5.6.1).
fn sv_reflection_scope_segments(segments: &[String]) -> Vec<String> {
    let mut result = Vec::new();
    for segment in segments {
        let mut start = 0;
        let mut escaped = false;
        for (index, character) in segment.char_indices() {
            if escaped {
                if character.is_ascii_whitespace() {
                    escaped = false;
                }
            } else if character == '\\' {
                escaped = true;
            } else if character == '.' {
                result.push(segment[start..index].to_string());
                start = index + 1;
            }
        }
        result.push(segment[start..].to_string());
    }
    result
}

/// Strip a leading `<path>:<line>:<column>: ` prefix when a structured source
/// location has already been resolved for miette rendering.
fn strip_location_prefix(text: &str) -> &str {
    let mut rest = text;
    while let Some(at) = rest.find(": ") {
        let (before, after) = (&rest[..at], &rest[at + 2..]);
        let mut fields = before.rsplitn(3, ':');
        let Some(column) = fields.next() else {
            break;
        };
        let line = fields.next();
        let numeric =
            |field: &str| !field.is_empty() && field.bytes().all(|byte| byte.is_ascii_digit());
        if numeric(column) && line.is_some_and(numeric) && fields.next().is_some() {
            return after;
        }
        rest = after;
    }
    text
}

/// Parse a leading `<path>:<line>:<column>: ` location from a diagnostic
/// string when no structured span was attached.
fn parse_location_prefix(text: &str) -> Option<(&str, usize, usize)> {
    let mut offset = 0;
    while let Some(rel) = text[offset..].find(": ") {
        let at = offset + rel;
        let before = &text[..at];
        let mut fields = before.rsplitn(3, ':');
        let column = fields.next()?;
        let line = fields.next();
        let path = fields.next();
        if let (Some(path), Some(line_str)) = (path, line)
            && !column.is_empty()
            && !line_str.is_empty()
            && column.bytes().all(|b| b.is_ascii_digit())
            && line_str.bytes().all(|b| b.is_ascii_digit())
            && let (Ok(line_num), Ok(col_num)) =
                (line_str.parse::<usize>(), column.parse::<usize>())
        {
            return Some((path, line_num, col_num));
        }
        offset = at + 2;
    }
    None
}

fn find_source_text(path: &std::path::Path, sources: SvInput<'_>) -> Option<std::sync::Arc<str>> {
    let raw = match sources {
        SvInput::Raw(raw) => raw,
        SvInput::Preprocessed(_, extra) => extra,
    };
    raw.iter()
        .find(|(_, candidate)| *candidate == path)
        .map(|(code, _)| std::sync::Arc::from(*code))
        .or_else(|| match sources {
            SvInput::Raw(_) => None,
            SvInput::Preprocessed(preprocessed, _) => preprocessed
                .observed_files()
                .iter()
                .find(|file| file.path == path)
                .map(|file| file.text.clone()),
        })
        .or_else(|| std::fs::read_to_string(path).ok().map(std::sync::Arc::from))
}

fn sv_source_location_from_span(
    span: &celox_frontend_sv::analyzer_ir::SourceSpan,
    sources: SvInput<'_>,
) -> Option<celox_frontend_veryl::SourceLocation> {
    let text = find_source_text(&span.path, sources)?;
    let start = span.start.min(text.len());
    let end = span.end.clamp(start, text.len());
    let len = if end > start {
        end - start
    } else {
        usize::from(start < text.len())
    };
    Some(
        celox_frontend_core::SourceLocation {
            path: span.path.display().to_string(),
            text,
            span: miette::SourceSpan::new(start.into(), len),
        }
        .into(),
    )
}

fn sv_source_location_from_prefix(
    message: &str,
    sources: SvInput<'_>,
) -> Option<celox_frontend_veryl::SourceLocation> {
    let (path_str, line, col) = parse_location_prefix(message)?;
    let path = std::path::Path::new(path_str);
    let text = find_source_text(path, sources)?;
    let mut current_line = 1usize;
    let mut line_start = 0usize;
    if line > 1 {
        for (idx, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                current_line += 1;
                if current_line == line {
                    line_start = idx + 1;
                    break;
                }
            }
        }
        if current_line != line {
            return None;
        }
    }
    let start = (line_start + col.saturating_sub(1)).min(text.len());
    let len = usize::from(start < text.len());
    Some(
        celox_frontend_core::SourceLocation {
            path: path_str.to_string(),
            text,
            span: miette::SourceSpan::new(start.into(), len),
        }
        .into(),
    )
}

/// An analyzer error as a parser error: a construct the analyzer does not
/// support stays unsupported, and anything else is an error in the source.
pub(crate) fn sv_analysis_error(
    error: celox_frontend_sv::AnalyzerError,
    sources: SvInput<'_>,
) -> ParserError {
    let issue = error.tracking_issue();
    let (inner, span, _) = error.into_parts();
    let span_location = span
        .as_ref()
        .and_then(|span| sv_source_location_from_span(span, sources));
    match inner {
        celox_frontend_sv::AnalyzerError::Unsupported(message) => {
            let source_location =
                span_location.or_else(|| sv_source_location_from_prefix(&message, sources));
            let clean = if source_location.is_some() {
                strip_location_prefix(&message)
            } else {
                message.as_str()
            };
            ParserError::Unsupported {
                issue,
                phase: celox_frontend_veryl::LoweringPhase::SimulatorParser,
                feature: "SystemVerilog",
                detail: format!("Unsupported SystemVerilog construct: {clean}"),
                source_location,
            }
        }
        celox_frontend_sv::AnalyzerError::Parse(message) => {
            let source_location =
                span_location.or_else(|| sv_source_location_from_prefix(&message, sources));
            let clean = if source_location.is_some() {
                strip_location_prefix(&message)
            } else {
                message.as_str()
            };
            ParserError::IllegalContext {
                feature: "SystemVerilog syntax error",
                detail: clean.to_string(),
                source_location,
            }
        }
        celox_frontend_sv::AnalyzerError::MemoryFile(detail) => ParserError::MemoryFile {
            detail,
            source_location: span_location,
        },
        celox_frontend_sv::AnalyzerError::Elaboration {
            diagnostic,
            additional,
        } => {
            let feature = if diagnostic.severity == celox_frontend_sv::ElaborationSeverity::Fatal {
                "elaboration $fatal"
            } else {
                "elaboration $error"
            };
            let mut detail = diagnostic.render(None);
            for extra in &additional {
                let text = extra.render(None);
                let line = if text.is_empty() {
                    format!("elaboration {}", extra.severity.task_name())
                } else {
                    format!("elaboration {}: {text}", extra.severity.task_name())
                };
                if !detail.is_empty() {
                    detail.push('\n');
                }
                detail.push_str(&line);
            }
            ParserError::IllegalContext {
                feature,
                detail,
                source_location: span_location,
            }
        }
        error => ParserError::IllegalContext {
            feature: "SystemVerilog analysis",
            detail: error.to_string(),
            source_location: span_location,
        },
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn parse_mixed(
    top: &StrId,
    ir: &mut veryl_analyzer::ir::Ir,
    context: &mut veryl_analyzer::Context,
    loop_provenance: &loop_provenance::LoopProvenance,
    sv_sources: SvInput<'_>,
    foreign_declarations: &[(&str, &std::path::Path)],
    top_parameters: &[(String, u64)],
    requests: &[celox_frontend_sv::SvModuleRequest],
    sv_interfaces: &[celox_frontend_sv::InterfaceSignature],
    used_names: &mut fxhash::FxHashSet<String>,
    names: crate::simulator::mixed::EmittedNames,
    config: &BuildConfig,
    ignored_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )],
    true_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )],
    four_state: bool,
    trace_opts: &crate::debug::TraceOptions,
    trace: Option<&mut crate::debug::CompilationTrace>,
    optimize_options: &crate::optimizer::OptimizeOptions,
    diagnostics: &crate::RuntimeDiagnostics,
    diagnostic_policy: &crate::DiagnosticPolicy,
    sv_timescale: Option<crate::SvTimescale>,
    legacy_empty_reductions: bool,
    preserve_element_storage_layout: bool,
    testbench_random_seed: Option<u64>,
    component_libraries: Vec<celox_testbench::ComponentLibrary>,
    component_file_base: Option<std::path::PathBuf>,
    sv_warnings: &mut Vec<celox_frontend_sv::FrontendWarning>,
    interpretation: celox_frontend_core::direct::Interpretation,
) -> Result<
    (
        celox_frontend_core::direct::Lowered<crate::ir::OptimizedSir>,
        Vec<celox_frontend_veryl::FrontendDiagnostic>,
    ),
    ParserError,
> {
    let external_roots = reachable_external_sv_roots(ir, top);
    let mut external_roots: HashSet<_> = external_roots
        .into_iter()
        .map(|name| veryl_parser::resource_table::get_str_value(name).unwrap_or_default())
        .collect();
    let top_name = veryl_parser::resource_table::get_str_value(*top).unwrap_or_default();
    let native_top = ir.components.iter().any(|component| matches!(component, veryl_analyzer::ir::Component::Module(module) if module.name.to_string() == top_name));
    if !native_top {
        external_roots.insert(top_name.clone());
    }
    // SV instantiates a Veryl module by its emitted name. The linker binds
    // that name back to the Veryl body by its position, since modules of
    // different projects can share a source name; an SV module declaring the
    // same name is a duplicate the SV analyzer reports.
    let foreign =
        celox_frontend_veryl::external_signatures_named(ir, config, |module| names.module(module))?;
    let mut native_modules = crate::HashMap::default();
    for (index, component) in ir.components.iter().enumerate() {
        if let veryl_analyzer::ir::Component::Module(module) = component
            && celox_frontend_veryl::has_concrete_signature(module)
        {
            native_modules.insert(names.module(module), index);
        }
    }
    let sv_top_parameters = (!native_top).then_some((top_name.as_str(), top_parameters));
    let base = ir.clone();
    let mut specializations = Vec::new();
    let mut signatures: fxhash::FxHashMap<
        _,
        celox_frontend_core::symbolic::artifact::ExternalModule,
    > = fxhash::FxHashMap::default();
    let mut requests = requests.to_vec();
    let (preprocessed_sv, mut sources) = match sv_sources {
        SvInput::Raw(raw) => (
            None,
            raw.iter()
                .map(|(source, path)| (source.to_string(), path.to_path_buf()))
                .collect::<Vec<_>>(),
        ),
        SvInput::Preprocessed(preprocessed, extra) => (
            Some(preprocessed),
            extra
                .iter()
                .map(|(source, path)| (source.to_string(), path.to_path_buf()))
                .collect::<Vec<_>>(),
        ),
    };
    let sv_options = diagnostic_policy.sv_options(sv_timescale, legacy_empty_reductions);

    if interpretation != celox_frontend_core::direct::Interpretation::Disabled {
        let mut pass_warnings = Vec::new();
        let (sv_hierarchy, mut sv_state) = loop {
            let mut warnings = Vec::new();
            let borrowed_sources = sources
                .iter()
                .map(|(source, path)| (source.as_str(), path.as_path()))
                .collect::<Vec<_>>();
            let mut pending_sources = Vec::new();
            let mut pending_requests = Vec::new();
            let mut pending_roots = Vec::new();
            let mut resolver =
                |name: &str, parameters: &[(String, celox_frontend_sv::SvParameterValue)]| {
                    let key = (name.to_string(), parameters.to_vec());
                    if let Some(signature) = signatures.get(&key) {
                        return Ok(signature.clone());
                    }
                    if signatures
                        .keys()
                        .filter(|(module, _)| module == name)
                        .count()
                        >= 64
                    {
                        return Err(celox_frontend_core::ParserError::illegal_context(
                            "foreign module specialization",
                            format!("too many specializations of `{name}`"),
                            None,
                        ));
                    }
                    let mut prepare = || -> Result<_, ParserError> {
                        let &index = native_modules.get(name).ok_or_else(|| {
                            ParserError::illegal_context(
                                "foreign module specialization",
                                format!("`{name}` is not a Veryl module"),
                                None,
                            )
                        })?;
                        let module = crate::simulator::mixed::specialize_foreign_module(
                            &base, context, index, name, parameters, used_names,
                        )?;
                        let mut specialized = veryl_analyzer::ir::Ir {
                            components: vec![veryl_analyzer::ir::Component::Module(module)],
                        };
                        let behavior = crate::simulator::mixed::attach_sv_interface_behavior(
                            &mut specialized,
                            sv_interfaces,
                            context,
                            used_names,
                        )?;
                        let mut joint_sources = borrowed_sources.clone();
                        joint_sources.extend(behavior.iter().map(|source| {
                            (
                                source.as_str(),
                                std::path::Path::new("<sv-interface-behavior>"),
                            )
                        }));
                        let joint_input = match preprocessed_sv {
                            Some(preprocessed) => {
                                SvInput::Preprocessed(preprocessed, &joint_sources)
                            }
                            None => SvInput::Raw(&joint_sources),
                        };
                        let requests = crate::simulator::mixed::specialize_sv_instances(
                            &mut specialized,
                            joint_input,
                            context,
                            used_names,
                            names,
                            sv_options.first_duplicate_module,
                        )?;
                        let exported =
                            celox_frontend_veryl::external_signatures(&specialized, config)?;
                        let signature =
                            exported.modules.values().next().cloned().ok_or_else(|| {
                                ParserError::illegal_context(
                                    "foreign module specialization",
                                    format!("no concrete signature for `{name}`"),
                                    None,
                                )
                            })?;
                        pending_roots.extend(signature.unresolved_instances.iter().cloned());
                        pending_sources.extend(behavior);
                        pending_requests.extend(requests);
                        specializations.extend(specialized.components);
                        Ok(signature)
                    };
                    let signature = prepare().map_err(|error| {
                        celox_frontend_core::ParserError::illegal_context(
                            "foreign module specialization",
                            error.to_string(),
                            None,
                        )
                    })?;
                    signatures.insert(key, signature.clone());
                    Ok(signature)
                };
            let prepared = match preprocessed_sv {
                Some(preprocessed) => {
                    celox_frontend_sv::prepare_direct_external_hierarchy_preprocessed(
                        preprocessed,
                        &borrowed_sources,
                        &external_roots,
                        &foreign,
                        foreign_declarations,
                        four_state,
                        Some(&mut resolver),
                        sv_top_parameters,
                        &requests,
                        config.allow_inferred_latches,
                        &mut warnings,
                        sv_options.clone(),
                    )
                }
                None => celox_frontend_sv::prepare_direct_external_hierarchy(
                    &borrowed_sources,
                    &external_roots,
                    &foreign,
                    foreign_declarations,
                    four_state,
                    Some(&mut resolver),
                    sv_top_parameters,
                    &requests,
                    config.allow_inferred_latches,
                    &mut warnings,
                    sv_options.clone(),
                ),
            };
            let prepared = match prepared {
                Ok(prepared) => prepared,
                Err(error) => {
                    for warning in warnings {
                        if !pass_warnings.contains(&warning) {
                            pass_warnings.push(warning);
                        }
                    }
                    sv_warnings.extend(pass_warnings);
                    return Err(match error {
                        celox_frontend_sv::FrontendError::Lowering(error) => error.into(),
                        celox_frontend_sv::FrontendError::Analyzer(error) => sv_analysis_error(
                            error,
                            match preprocessed_sv {
                                Some(preprocessed) => {
                                    SvInput::Preprocessed(preprocessed, &borrowed_sources)
                                }
                                None => SvInput::Raw(&borrowed_sources),
                            },
                        ),
                    });
                }
            };
            pass_warnings = warnings;
            if pending_sources.is_empty() && pending_requests.is_empty() {
                break prepared;
            }
            external_roots.extend(pending_roots);
            external_roots.extend(pending_requests.iter().map(|request| request.alias.clone()));
            requests.extend(pending_requests);
            sources.extend(
                pending_sources
                    .into_iter()
                    .map(|source| (source, std::path::PathBuf::from("<sv-interface-behavior>"))),
            );
        };
        for (index, component) in specializations.iter().enumerate() {
            if let veryl_analyzer::ir::Component::Module(module) = component {
                native_modules.insert(module.name.to_string(), ir.components.len() + index);
            }
        }
        ir.components.append(&mut specializations);

        let borrowed_sources = sources
            .iter()
            .map(|(source, path)| (source.as_str(), path.as_path()))
            .collect::<Vec<_>>();
        let direct_sv_input = match preprocessed_sv {
            Some(preprocessed) => SvInput::Preprocessed(preprocessed, &borrowed_sources),
            None => SvInput::Raw(&borrowed_sources),
        };
        let mut direct_diagnostics = Vec::new();
        let mut active_veryl = Vec::new();
        let direct_plan = if native_top {
            let top_index = ir
                .components
                .iter()
                .rposition(|component| matches!(component, veryl_analyzer::ir::Component::Module(module) if module.name.to_string() == top_name))
                .ok_or_else(|| ParserError::TopNotFound {
                    name: top_name.clone(),
                })?;
            let veryl_analyzer::ir::Component::Module(top_module) = &ir.components[top_index]
            else {
                unreachable!();
            };
            if top_module
                .variables
                .values()
                .any(|variable| variable.r#type.is_unknown())
            {
                return Err(ParserError::GenericTop { name: top_name });
            }
            active_veryl.push(top_index);
            let plan = lower_veryl_mixed_direct(
                top_module,
                ir,
                &native_modules,
                &sv_hierarchy,
                direct_sv_input,
                &mut sv_state,
                &mut active_veryl,
                config,
                four_state,
                interpretation,
                &mut direct_diagnostics,
            )?;
            active_veryl.pop();
            plan
        } else if sv_hierarchy.contains_sv_root(&top_name) {
            let mut foreign_lowerer =
                |veryl_name: &str, state: &mut celox_frontend_sv::DirectExternalState| {
                    lower_veryl_by_name_direct(
                        veryl_name,
                        ir,
                        &native_modules,
                        &sv_hierarchy,
                        direct_sv_input,
                        state,
                        &mut active_veryl,
                        config,
                        four_state,
                        interpretation,
                        &mut direct_diagnostics,
                    )
                    .map_err(veryl_error_to_core)
                };
            sv_hierarchy
                .lower_root(
                    &top_name,
                    interpretation,
                    true,
                    &mut sv_state,
                    &mut foreign_lowerer,
                )
                .map_err(|error| match error {
                    celox_frontend_sv::FrontendError::Lowering(error) => error.into(),
                    celox_frontend_sv::FrontendError::Analyzer(error) => {
                        sv_analysis_error(error, direct_sv_input)
                    }
                })?
                .map(|child| child.plan)
        } else {
            return Err(ParserError::TopNotFound { name: top_name });
        };

        if let Some(plan) = direct_plan {
            let finalized = sv_hierarchy
                .finalize_root(
                    plan,
                    interpretation,
                    (!native_top).then_some(top_name.as_str()),
                    &mut sv_state,
                )
                .map_err(|error| match error {
                    celox_frontend_sv::FrontendError::Lowering(error) => error.into(),
                    celox_frontend_sv::FrontendError::Analyzer(error) => {
                        sv_analysis_error(error, direct_sv_input)
                    }
                })?;
            if let Some(mut plan) = finalized {
                sv_warnings.extend(pass_warnings);
                sv_state.drain_warnings_with_preprocessed(
                    &borrowed_sources,
                    preprocessed_sv,
                    sv_warnings,
                );
                plan.testbench_random_seed = testbench_random_seed;
                return Ok((
                    celox_frontend_core::direct::Lowered::Direct(Box::new(plan)),
                    direct_diagnostics,
                ));
            }
        }
        // Direct lowering declined a construct outside its scope; fall back
        // to the symbolic mixed-language pipeline using the already-resolved
        // specializations.
    }
    // A native specialization can introduce further SV specializations and
    // interface behavior. Analyze the expanded requests until every alternating
    // language boundary has been prepared; cache native elaboration by key.
    // Each pass lowers every SV module again, so a successful pass replaces
    // the warnings of the previous one. A failing pass may stop before the
    // modules that warned, so its warnings join the previous pass's.
    let mut pass_warnings = Vec::new();
    let external = loop {
        let mut warnings = Vec::new();
        let borrowed_sources = sources
            .iter()
            .map(|(source, path)| (source.as_str(), path.as_path()))
            .collect::<Vec<_>>();
        let mut pending_sources = Vec::new();
        let mut pending_requests = Vec::new();
        let mut pending_roots = Vec::new();
        let mut resolver =
            |name: &str, parameters: &[(String, celox_frontend_sv::SvParameterValue)]| {
                let key = (name.to_string(), parameters.to_vec());
                if let Some(signature) = signatures.get(&key) {
                    return Ok(signature.clone());
                }
                if signatures
                    .keys()
                    .filter(|(module, _)| module == name)
                    .count()
                    >= 64
                {
                    return Err(celox_frontend_core::ParserError::illegal_context(
                        "foreign module specialization",
                        format!("too many specializations of `{name}`"),
                        None,
                    ));
                }
                let mut prepare = || -> Result<_, ParserError> {
                    let &index = native_modules.get(name).ok_or_else(|| {
                        ParserError::illegal_context(
                            "foreign module specialization",
                            format!("`{name}` is not a Veryl module"),
                            None,
                        )
                    })?;
                    let module = crate::simulator::mixed::specialize_foreign_module(
                        &base, context, index, name, parameters, used_names,
                    )?;
                    let mut specialized = veryl_analyzer::ir::Ir {
                        components: vec![veryl_analyzer::ir::Component::Module(module)],
                    };
                    let behavior = crate::simulator::mixed::attach_sv_interface_behavior(
                        &mut specialized,
                        sv_interfaces,
                        context,
                        used_names,
                    )?;
                    let mut joint_sources = borrowed_sources.clone();
                    joint_sources.extend(behavior.iter().map(|source| {
                        (
                            source.as_str(),
                            std::path::Path::new("<sv-interface-behavior>"),
                        )
                    }));
                    let joint_input = match preprocessed_sv {
                        Some(preprocessed) => SvInput::Preprocessed(preprocessed, &joint_sources),
                        None => SvInput::Raw(&joint_sources),
                    };
                    let requests = crate::simulator::mixed::specialize_sv_instances(
                        &mut specialized,
                        joint_input,
                        context,
                        used_names,
                        names,
                        sv_options.first_duplicate_module,
                    )?;
                    let exported = celox_frontend_veryl::external_signatures(&specialized, config)?;
                    let signature = exported.modules.values().next().cloned().ok_or_else(|| {
                        ParserError::illegal_context(
                            "foreign module specialization",
                            format!("no concrete signature for `{name}`"),
                            None,
                        )
                    })?;
                    pending_roots.extend(signature.unresolved_instances.iter().cloned());
                    pending_sources.extend(behavior);
                    pending_requests.extend(requests);
                    specializations.extend(specialized.components);
                    Ok(signature)
                };
                let signature = prepare().map_err(|error| {
                    celox_frontend_core::ParserError::illegal_context(
                        "foreign module specialization",
                        error.to_string(),
                        None,
                    )
                })?;
                signatures.insert(key, signature.clone());
                Ok(signature)
            };
        let external = match preprocessed_sv {
            Some(preprocessed) => celox_frontend_sv::prepare_external_hierarchy_preprocessed(
                preprocessed,
                &borrowed_sources,
                &external_roots,
                &foreign,
                foreign_declarations,
                four_state,
                Some(&mut resolver),
                sv_top_parameters,
                &requests,
                config.allow_inferred_latches,
                &mut warnings,
                sv_options.clone(),
            ),
            None => {
                celox_frontend_sv::prepare_external_hierarchy_with_foreign_resolver_with_options_and_latch_policy(
                    &borrowed_sources,
                    &external_roots,
                    &foreign,
                    foreign_declarations,
                    four_state,
                    Some(&mut resolver),
                    sv_top_parameters,
                    &requests,
                    config.allow_inferred_latches,
                    &mut warnings,
                    sv_options.clone(),
                )
            }
        };
        let external = match external {
            Ok(external) => external,
            Err(error) => {
                for warning in warnings {
                    if !pass_warnings.contains(&warning) {
                        pass_warnings.push(warning);
                    }
                }
                sv_warnings.extend(pass_warnings);
                return Err(match error {
                    celox_frontend_sv::FrontendError::Lowering(error) => error.into(),
                    celox_frontend_sv::FrontendError::Analyzer(error) => sv_analysis_error(
                        error,
                        match preprocessed_sv {
                            Some(preprocessed) => {
                                SvInput::Preprocessed(preprocessed, &borrowed_sources)
                            }
                            None => SvInput::Raw(&borrowed_sources),
                        },
                    ),
                });
            }
        };
        pass_warnings = warnings;
        if pending_sources.is_empty() && pending_requests.is_empty() {
            sv_warnings.extend(pass_warnings);
            break external;
        }
        external_roots.extend(pending_roots);
        external_roots.extend(pending_requests.iter().map(|request| request.alias.clone()));
        requests.extend(pending_requests);
        sources.extend(
            pending_sources
                .into_iter()
                .map(|source| (source, std::path::PathBuf::from("<sv-interface-behavior>"))),
        );
    };
    for (index, component) in specializations.iter().enumerate() {
        if let veryl_analyzer::ir::Component::Module(module) = component {
            native_modules.insert(module.name.to_string(), ir.components.len() + index);
        }
    }
    ir.components.extend(specializations);
    let (sir, diagnostics) = parse_with_external_hierarchy(
        top,
        ir,
        loop_provenance,
        &external,
        Some(&native_modules),
        config,
        ignored_loops,
        true_loops,
        four_state,
        trace_opts,
        trace,
        optimize_options,
        diagnostics,
        preserve_element_storage_layout,
        testbench_random_seed,
        component_libraries,
        component_file_base,
    )?;
    Ok((
        celox_frontend_core::direct::Lowered::Scheduled(sir),
        diagnostics,
    ))
}

#[allow(clippy::too_many_arguments)]
fn lower_veryl_by_name_direct(
    veryl_name: &str,
    ir: &veryl_analyzer::ir::Ir,
    native_modules: &crate::HashMap<String, usize>,
    sv_hierarchy: &celox_frontend_sv::DirectExternalHierarchy,
    sv_sources: SvInput<'_>,
    sv_state: &mut celox_frontend_sv::DirectExternalState,
    active_veryl: &mut Vec<usize>,
    config: &BuildConfig,
    four_state: bool,
    interpretation: celox_frontend_core::direct::Interpretation,
    diagnostics: &mut Vec<celox_frontend_veryl::FrontendDiagnostic>,
) -> Result<Option<celox_frontend_core::direct::Plan>, ParserError> {
    let &index =
        native_modules
            .get(veryl_name)
            .ok_or_else(|| ParserError::MissingExternalModule {
                name: veryl_name.to_owned(),
                source_location: None,
            })?;
    if active_veryl.contains(&index) {
        return Err(ParserError::illegal_context(
            "recursive mixed-language module instantiation",
            veryl_name.to_owned(),
            None,
        ));
    }
    let veryl_analyzer::ir::Component::Module(child) = &ir.components[index] else {
        return Ok(None);
    };
    active_veryl.push(index);
    let result = lower_veryl_mixed_direct(
        child,
        ir,
        native_modules,
        sv_hierarchy,
        sv_sources,
        sv_state,
        active_veryl,
        config,
        four_state,
        interpretation,
        diagnostics,
    );
    active_veryl.pop();
    result
}

#[allow(clippy::too_many_arguments)]
fn lower_veryl_mixed_direct(
    module: &veryl_analyzer::ir::Module,
    ir: &veryl_analyzer::ir::Ir,
    native_modules: &crate::HashMap<String, usize>,
    sv_hierarchy: &celox_frontend_sv::DirectExternalHierarchy,
    sv_sources: SvInput<'_>,
    sv_state: &mut celox_frontend_sv::DirectExternalState,
    active_veryl: &mut Vec<usize>,
    config: &BuildConfig,
    four_state: bool,
    interpretation: celox_frontend_core::direct::Interpretation,
    diagnostics: &mut Vec<celox_frontend_veryl::FrontendDiagnostic>,
) -> Result<Option<celox_frontend_core::direct::Plan>, ParserError> {
    let mut local_diagnostics = Vec::new();
    let timed = interpretation == celox_frontend_core::direct::Interpretation::Timed;
    let plan = {
        let mut external = |sv_name: &str| {
            let mut foreign =
                |veryl_name: &str, state: &mut celox_frontend_sv::DirectExternalState| {
                    lower_veryl_by_name_direct(
                        veryl_name,
                        ir,
                        native_modules,
                        sv_hierarchy,
                        sv_sources,
                        state,
                        active_veryl,
                        config,
                        four_state,
                        interpretation,
                        diagnostics,
                    )
                    .map_err(veryl_error_to_core)
                };
            match sv_hierarchy.lower_root(sv_name, interpretation, false, sv_state, &mut foreign) {
                Ok(Some(child)) => Ok(Some(celox_frontend_veryl::direct::ExternalChildPlan {
                    plan: child.plan,
                    port_order: child.port_order,
                })),
                Ok(None) => Ok(None),
                Err(celox_frontend_sv::FrontendError::Lowering(error)) => Err(error.into()),
                Err(celox_frontend_sv::FrontendError::Analyzer(error)) => {
                    Err(sv_analysis_error(error, sv_sources))
                }
            }
        };
        celox_frontend_veryl::direct::lower_module_with_external(
            module,
            config,
            four_state,
            timed,
            &mut external,
            &mut local_diagnostics,
        )?
    };
    for diagnostic in local_diagnostics {
        if !diagnostics.iter().any(|d| d.same_site(&diagnostic)) {
            diagnostics.push(diagnostic);
        }
    }
    Ok(plan)
}

fn veryl_error_to_core(error: ParserError) -> celox_frontend_core::ParserError {
    match error {
        ParserError::ProcessRequiresSimulation(origin) => {
            celox_frontend_core::ParserError::ProcessRequiresSimulation(origin)
        }
        ParserError::MissingExternalModule { name, .. } => {
            celox_frontend_core::ParserError::MissingExternalModule {
                name,
                source_location: None,
            }
        }
        ParserError::TopNotFound { name } => celox_frontend_core::ParserError::TopNotFound { name },
        ParserError::GenericTop { name } => celox_frontend_core::ParserError::GenericTop { name },
        ParserError::Unsupported {
            issue,
            phase,
            feature,
            detail,
            ..
        } => {
            let phase = match phase {
                celox_frontend_veryl::LoweringPhase::FfLowering => {
                    celox_frontend_core::LoweringPhase::FfLowering
                }
                celox_frontend_veryl::LoweringPhase::CombLowering => {
                    celox_frontend_core::LoweringPhase::CombLowering
                }
                celox_frontend_veryl::LoweringPhase::SimulatorParser => {
                    celox_frontend_core::LoweringPhase::SimulatorParser
                }
            };
            celox_frontend_core::ParserError::unsupported(issue, phase, feature, detail, None)
        }
        ParserError::IllegalContext {
            feature, detail, ..
        } => celox_frontend_core::ParserError::illegal_context(feature, detail, None),
        ParserError::MemoryFile { detail, .. } => celox_frontend_core::ParserError::MemoryFile {
            detail,
            source_location: None,
        },
        other => celox_frontend_core::ParserError::illegal_context(
            "mixed-language direct lowering",
            other.to_string(),
            None,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn parse_with_external_hierarchy(
    top: &StrId,
    ir: &veryl_analyzer::ir::Ir,
    loop_provenance: &loop_provenance::LoopProvenance,
    external: &celox_frontend_core::symbolic::artifact::ExternalHierarchy,
    native_modules: Option<&crate::HashMap<String, usize>>,
    config: &BuildConfig,
    ignored_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )],
    true_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )],
    four_state: bool,
    trace_opts: &crate::debug::TraceOptions,
    mut trace: Option<&mut crate::debug::CompilationTrace>,
    optimize_options: &crate::optimizer::OptimizeOptions,
    diagnostics: &crate::RuntimeDiagnostics,
    preserve_element_storage_layout: bool,
    testbench_random_seed: Option<u64>,
    component_libraries: Vec<celox_testbench::ComponentLibrary>,
    component_file_base: Option<std::path::PathBuf>,
) -> Result<
    (
        crate::ir::OptimizedSir,
        Vec<celox_frontend_veryl::FrontendDiagnostic>,
    ),
    ParserError,
> {
    let symbolic = if let Some(native_modules) = native_modules {
        celox_frontend_veryl::parse_ir_with_external_hierarchy_and_native_modules(
            ir,
            loop_provenance,
            external,
            config,
            top,
            native_modules,
        )?
    } else {
        celox_frontend_veryl::parse_ir_with_external_hierarchy(
            ir,
            loop_provenance,
            external,
            config,
            top,
        )?
    };
    if let Some(trace) = trace.as_deref_mut()
        && trace_opts.analyzer_ir
    {
        trace.analyzer_ir = Some(ir.to_string());
    }
    let frontend_trace_options = trace_opts.frontend(diagnostics);
    let mut frontend_trace = celox_frontend_core::FrontendTrace::default();
    let scheduled = celox_frontend_veryl::schedule_symbolic_rtl(
        symbolic,
        config,
        ignored_loops,
        true_loops,
        four_state,
        &veryl_schedule_options(optimize_options),
        &frontend_trace_options,
        trace.is_some().then_some(&mut frontend_trace),
    )?;
    if let Some(trace) = trace.as_deref_mut() {
        trace.absorb_frontend(frontend_trace);
    }
    let celox_frontend_veryl::VerylScheduledRtlOutput {
        scheduled,
        event_write_hints,
        testbench_source,
        dynamic_for_diagnostics,
    } = scheduled;
    let program = finalize_scheduled_rtl(
        celox_frontend_core::ScheduledRtlOutput {
            scheduled,
            event_write_hints,
        },
        Some(testbench_source),
        four_state,
        trace_opts,
        trace,
        optimize_options,
        diagnostics,
        preserve_element_storage_layout,
        testbench_random_seed,
        component_libraries,
        component_file_base,
        None,
    )?;
    Ok((program, dynamic_for_diagnostics))
}

fn reachable_external_sv_roots(ir: &veryl_analyzer::ir::Ir, top: &StrId) -> HashSet<StrId> {
    use veryl_analyzer::ir::{Component, Declaration};

    let Some(root) = ir
        .components
        .iter()
        .rev()
        .find_map(|component| match component {
            Component::Module(module) if module.name == *top => Some(module),
            _ => None,
        })
    else {
        return HashSet::default();
    };

    let mut roots = HashSet::default();
    let mut visited = HashSet::default();
    let mut queue = vec![root];
    while let Some(module) = queue.pop() {
        if !visited.insert(std::ptr::from_ref(module) as usize) {
            continue;
        }
        for declaration in &module.declarations {
            let Declaration::Inst(instance) = declaration else {
                continue;
            };
            match instance.component.as_ref() {
                Component::SystemVerilog(system_verilog) => {
                    roots.insert(system_verilog.name);
                }
                Component::Module(child) => queue.push(child),
                Component::Interface(_) => {}
            }
        }
    }
    roots
}

#[cfg(test)]
mod fused_hint_tests {
    use super::*;
    use crate::ir::{
        AbsoluteAddr, BasicBlock, BlockId, ExecutionUnit, InstanceId, RegisterId, RegisterType,
        SIRInstruction, SIROffset, SIRTerminator, SIRValue,
    };

    #[test]
    fn cached_fused_hints_require_equal_code_and_protected_writes() {
        let event = |id| AbsoluteAddr {
            instance_id: InstanceId(0),
            var_id: celox_design::StateObjectId::from_raw(id),
        };
        let address = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, event(10));
        let unit = |value: u8| ExecutionUnit {
            entry_block_id: BlockId(0),
            blocks: [(
                BlockId(0),
                BasicBlock {
                    id: BlockId(0),
                    params: Vec::new(),
                    instructions: vec![
                        SIRInstruction::Imm(RegisterId(0), SIRValue::new(value)),
                        SIRInstruction::Store(
                            address,
                            SIROffset::Static(0),
                            8,
                            RegisterId(0),
                            Vec::new(),
                            Vec::new(),
                        ),
                    ],
                    terminator: SIRTerminator::Return,
                },
            )]
            .into_iter()
            .collect(),
            register_map: [(
                RegisterId(0),
                RegisterType::Bit {
                    width: 8,
                    signed: false,
                },
            )]
            .into_iter()
            .collect(),
        };
        let original = unit(23);
        let distinct = unit(77);
        let mut scheduled = celox_frontend_core::ScheduledRtl {
            sir: SirProgram {
                updates: celox_sir::StateUpdates::from_groups(
                    Vec::new(),
                    None,
                    [(
                        celox_sir::UpdateEntry::FromInputs,
                        [
                            (event(0), vec![original.clone()]),
                            (event(1), vec![original.clone()]),
                            (event(2), vec![distinct.clone()]),
                            (event(3), vec![original.clone()]),
                        ]
                        .into_iter()
                        .collect(),
                    )],
                ),
                parallel: None,
                processes: Vec::new(),
                functions: Vec::new(),
            },
            design: Default::default(),
            frontend_lookup: Default::default(),
            runtime_schema: Default::default(),
        };
        let protected = vec![celox_design::VarAtomBase::new(address, 0, 7)];
        let hints = celox_frontend_core::EventWriteHints {
            direct_ff_writes: [
                (event(0), protected.clone()),
                (event(1), Vec::new()),
                (event(2), protected.clone()),
                (event(3), protected),
            ]
            .into_iter()
            .collect(),
        };
        apply_event_write_hints(&mut scheduled, hints, &Default::default()).unwrap();
        let group = |id| {
            &scheduled.sir.updates.events[&event(id)]
                .entry(celox_sir::UpdateEntry::FromInputs)
                .unwrap()[..]
        };
        assert_eq!(group(0), vec![original.clone()]);
        assert_eq!(group(3), vec![original]);
        assert_eq!(group(2), vec![distinct]);
        assert!(group(1)[0].blocks[&BlockId(0)].instructions.is_empty());
    }
}

#[cfg(test)]
mod sv_scope_tests {
    use super::sv_reflection_scope_segments;

    #[cfg(all(
        feature = "host-runtime",
        any(
            target_arch = "x86_64",
            feature = "arm64-codegen",
            target_arch = "aarch64"
        )
    ))]
    #[test]
    fn direct_sv_reflection_keeps_generated_parent_scopes() {
        let source = r#"
            module Child(input logic x, output logic y);
                assign y = x;
            endmodule
            module Top(input logic x, output logic y);
                if (1) begin : g
                    Child u(.x(x), .y(y));
                end
            endmodule
        "#;
        let sim = crate::Simulator::from_sv_sources(
            vec![(source, std::path::Path::new("gen.sv"))],
            "Top",
        )
        .build_interpreter()
        .unwrap();
        assert!(sim.backend_ref().is_direct());
        let reflection = sim.program().build_design_reflection(sim.layout());
        let (group, _) = reflection.scope_by_name("Top.g").unwrap();
        let (id, child) = reflection.scope_by_name("Top.g.u").unwrap();
        assert_eq!(child.name, "u");
        assert_eq!(child.parent, Some(group));
        assert_eq!(reflection.signal_by_name("Top.g.u.x").unwrap().1.parent, id);
    }

    #[test]
    fn lexical_scopes_preserve_escaped_dots_and_instance_paths() {
        let slash = char::from(92u8);
        let generated = format!("bank[2].{slash}literal.with.dots .u");
        let leaf = format!("{slash}leaf.with.dots");
        let source = vec![generated.clone(), leaf.clone()];
        let scopes = sv_reflection_scope_segments(&source);
        assert_eq!(
            scopes,
            vec![
                "bank[2]".to_string(),
                format!("{slash}literal.with.dots "),
                "u".to_string(),
                leaf
            ]
        );
        assert_eq!(scopes.join("."), source.join("."));
    }
}
