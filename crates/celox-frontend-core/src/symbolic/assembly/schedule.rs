//! Scheduling the symbolic RTL of a design.

use super::*;

/// Evaluate `$body`, logging how long it took as `$label` if
/// `$flatten_timing`.
macro_rules! timed_sub {
    ($flatten_timing:expr, $label:expr, $body:expr) => {{
        if $flatten_timing {
            let start = std::time::Instant::now();
            let result = $body;
            tracing::debug!("[flatten] {}: {:?}", $label, start.elapsed());
            result
        } else {
            $body
        }
    }};
}

mod comb;
mod comb_startup_elim;
mod dependencies;
mod design;
mod flip_flops;
mod instrument;
mod next_state;
mod projection;
mod state;
use comb::*;
use dependencies::StateDependencies;
use design::*;
use flip_flops::*;
use instrument::*;
use next_state::*;
use projection::*;
use state::*;

/// The hierarchy of a design and what every phase of scheduling it reads of
/// its instances and variables.
struct Design {
    modules: HashMap<ModuleId, SimModule>,
    module_names: HashMap<ModuleId, String>,
    root_id: ModuleId,
    /// See [`SymbolicRtl::hidden_root`].
    hidden_root: bool,
    time_precision: celox_design::TimePrecision,
    expanded: HashMap<InstancePath, InstanceId>,
    instance_modules: HashMap<InstanceId, ModuleId>,
    indexed_instances: HashSet<InstanceId>,
    /// The process kernels of all instances.
    process_count: usize,
    scheduler_slots: Option<celox_design::SchedulerSlots<SourceVarId>>,
    package_instances: HashMap<ModuleId, InstanceId>,
    instance_time_scales: HashMap<InstanceId, celox_design::TimeScale>,
    bindings: PackageBindings,
    global_boundaries: HashMap<AbsoluteAddr, BTreeSet<usize>>,
    unpacked_element_widths: HashMap<AbsoluteAddr, usize>,
    clock_domains: HashMap<AbsoluteAddr, AbsoluteAddr>,
    sensed_signals: HashMap<AbsoluteAddr, AbsoluteAddr>,
    /// The readiness bit gated `always_comb` units read, if any is gated.
    startup_ready: Option<AbsoluteAddr>,
    /// See [`SymbolicRtl::site_homes`].
    site_homes: celox_design::SiteHomes,
}

impl Design {
    /// The instances of the design's top-level modules: the root, or the
    /// instances below a root generated for several of them (IEEE 1800-2023
    /// 23.3.1), whose ports `PreserveTopPorts` keeps.
    fn top_instances(&self) -> HashSet<InstanceId> {
        top_instances(&self.expanded, self.hidden_root, &self.package_instances)
    }
}

/// See [`Design::top_instances`].
fn top_instances(
    expanded: &HashMap<InstancePath, InstanceId>,
    hidden_root: bool,
    package_instances: &HashMap<ModuleId, InstanceId>,
) -> HashSet<InstanceId> {
    let root = InstancePath(Vec::new());
    if !hidden_root {
        return expanded.get(&root).copied().into_iter().collect();
    }
    expanded
        .iter()
        .filter(|(path, id)| {
            path.0.len() == 1 && !package_instances.values().any(|package| package == *id)
        })
        .map(|(_, id)| *id)
        .collect()
}

/// Value definitions, observation paths and triggered updates refer to the
/// same relocated SLT nodes throughout scheduling.
struct StateGraph {
    evaluations: EventEvaluations,
    transitions: BTreeMap<AbsoluteAddr, celox_slt::next_state::NextStateForm<AbsoluteAddr>>,
    global_arena: SLTNodeArena<AbsoluteAddr>,
    comb_blocks: Vec<LogicPath<AbsoluteAddr>>,
    comb_observers: Vec<CombObserver<AbsoluteAddr>>,
}

/// The relocated units of a design and what relocating them numbered.
struct Units {
    updates: ScheduledUpdates,
    processes: Vec<RelocatedProcess>,
    functions: Vec<celox_sir::FunctionUnit<RegionedAbsoluteAddr>>,
    function_frames: Vec<celox_design::FunctionFrame>,
    ff_runtime_relocations: HashMap<InstanceId, FfRuntimeRelocation>,
    runtime_errors: HashMap<i64, RuntimeErrorInfo<AbsoluteAddr>>,
    runtime_event_sites: Vec<RuntimeEventSite>,
    extern_functions: Vec<ExternFunction>,
    next_runtime_error_code: i64,
    timing: TimingMetadata,
}

/// Bind every instance before checking the writers of shared state.
/// Elaboration needs the same canonical addresses as simulation, but does
/// not require the combinational network to have a static evaluation order.
pub fn check_symbolic_rtl(
    symbolic: SymbolicRtl,
    four_state: bool,
    parallel: &ParallelScheduleOptions,
    trace_opts: &FrontendTraceOptions,
    mut trace: Option<&mut FrontendTrace>,
) -> Result<(), ParserError> {
    let timing = trace_opts.phase_timing;
    let (mut design, _) =
        expand_design(symbolic, None, timing, four_state, trace_opts, &mut trace)?;
    let (mut logic, ..) = relocate_design(
        &mut design,
        parallel,
        four_state,
        timing,
        trace_opts,
        &mut trace,
    )?;
    // A process can have both symbolic and imperative paths until
    // occurrence instrumentation picks one. Elaboration needs no event
    // counters or gated waits, so keep its symbolic definitions alone.
    choose_comb_alternatives(
        &design.bindings,
        &design.instance_modules,
        &design.modules,
        &BTreeMap::new(),
        &HashSet::default(),
        &mut logic.comb_blocks,
    );
    check_package_variable_drivers(
        &design.bindings,
        &design.instance_modules,
        &design.modules,
        &design.package_instances,
        &logic.comb_blocks,
    )?;
    if let Err(error) = scheduler::validate_logic_path_drivers(&logic.comb_blocks) {
        return Err(scheduler_error(error, design, &logic.global_arena)?);
    }
    Ok(())
}

pub fn schedule_symbolic_rtl_reporting_loops(
    symbolic: SymbolicRtl,
    event_factory: Option<&dyn EventLoweringFactory>,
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
    parallel: &ParallelScheduleOptions,
    trace_opts: &FrontendTraceOptions,
    trace: Option<&mut FrontendTrace>,
    loop_members: &mut Vec<LoopMember>,
) -> Result<ScheduledRtlOutput, ParserError> {
    schedule_with_hierarchy(
        symbolic,
        None,
        event_factory,
        ignored_loops,
        true_loops,
        four_state,
        parallel,
        trace_opts,
        trace,
        loop_members,
    )
}

/// Schedule the hierarchy that the direct binder has already expanded.
/// A standalone compilation expands its symbolic modules here instead.
pub fn schedule_with_hierarchy(
    symbolic: SymbolicRtl,
    hierarchy: Option<BoundHierarchy>,
    event_factory: Option<&dyn EventLoweringFactory>,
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
    parallel: &ParallelScheduleOptions,
    trace_opts: &FrontendTraceOptions,
    mut trace: Option<&mut FrontendTrace>,
    loop_members: &mut Vec<LoopMember>,
) -> Result<ScheduledRtlOutput, ParserError> {
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: process-wide trace ID counter; simulator builds on different caller threads (parallel test threads, embedders) each draw a unique source-program ID"
    )]
    use std::sync::atomic::AtomicU64;
    use std::sync::atomic::Ordering;
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: process-wide trace ID counter; simulator builds on different caller threads (parallel test threads, embedders) each draw a unique source-program ID"
    )]
    static NEXT_SOURCE_PROGRAM: AtomicU64 = AtomicU64::new(1);
    let _diagnostic = tracing::trace_span!(target: "celox::parallel", "source_program",
        source_program = NEXT_SOURCE_PROGRAM
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .expect("source program identity exhausted").to_string())
    .entered();
    let flatten_timing = trace_opts.phase_timing;
    let (mut design, instance_values) = expand_design(
        symbolic,
        hierarchy,
        flatten_timing,
        four_state,
        trace_opts,
        &mut trace,
    )?;
    let (mut logic, mut units, mut parallel_ff_units, mut split_commits) = relocate_design(
        &mut design,
        parallel,
        four_state,
        flatten_timing,
        trace_opts,
        &mut trace,
    )?;
    let mut variables = variable_shapes(&design);
    let measure_graphs = tracing::enabled!(target: "celox::next_state", tracing::Level::INFO);
    let actions = if event_factory.is_some() {
        build_event_actions(
            &design.bindings,
            &design.modules,
            &design.instance_modules,
            &design.clock_domains,
            &units.ff_runtime_relocations,
        )
    } else {
        HashMap::default()
    };
    let EventSchedule {
        graph_clocks,
        write_domains,
        shared_calculations,
    } = logic.lower_events(
        &mut design,
        &mut units,
        &instance_values,
        &mut split_commits,
        &mut variables,
        parallel,
        four_state,
        &actions,
        measure_graphs,
    )?;
    let declared_domains = declared_event_domains(&design);
    let (counted, declaration_probes, occurrence_probes) = instrument_occurrences(
        &design,
        &declared_domains,
        &mut logic,
        &mut units,
        &mut parallel_ff_units,
        &mut split_commits,
        &variables,
        four_state,
    );
    // Combinational values and the variables they are computed from.
    let comb_sources = comb_sources(&logic.comb_blocks, &logic.global_arena);
    check_package_variable_drivers(
        &design.bindings,
        &design.instance_modules,
        &design.modules,
        &design.package_instances,
        &logic.comb_blocks,
    )?;
    release_module_units(&mut design.modules);
    let ignored_loops = parse_ignored_loops(
        ignored_loops,
        &design.instance_modules,
        &design.modules,
        &design.expanded,
    );
    let true_loops = parse_true_loops(
        true_loops,
        &design.instance_modules,
        &design.modules,
        &design.expanded,
    );

    flattening::refine_cyclic_logic_paths(
        &mut logic.comb_blocks,
        // Relocation is complete. Refinement consumes the boundary index
        // so it can extend the intervals in place and release them here.
        std::mem::take(&mut design.global_boundaries),
        &design.unpacked_element_widths,
        &mut logic.global_arena,
    )?;

    let reset_clock_map = reset_clocks(&design);

    let clocks = timed_sub!(
        flatten_timing,
        "analyze_clock_dependencies",
        analyze_clock_dependencies(
            &design.bindings,
            &mut units.updates,
            &declared_domains,
            &logic.comb_blocks,
            &logic.global_arena,
            &design.clock_domains,
            &design.sensed_signals,
            &design.expanded,
            &design.instance_modules,
            &design.modules,
        )
    );

    let var_widths = prepare_comb_logic(
        &design,
        &mut logic,
        &mut units,
        four_state,
        parallel.unobserved_nets != celox_design::DeadStorePolicy::Off,
        trace_opts,
        &mut trace,
    )?;

    // The event signals and their aliases: a partitioned settle keeps their
    // paths apart from the rest.
    let mut clock_nets = event_nets(
        &clocks.topological_clocks.iter().copied().collect(),
        &design.clock_domains,
    );
    clock_nets.extend(design.sensed_signals.values().copied());
    // Stores to event signals update shared trigger bytes; their writers stay
    // in one lane of a partitioned schedule.
    let lane0_objects = parallel.enabled().then(|| clock_nets.clone());
    comb_startup_elim::eliminate_time_zero_wildcard_gates(
        &design, &mut logic, &units, &variables, four_state,
    );
    let (mut persistent_comb_state, comb_startups) =
        comb_process_state(&logic, &variables, four_state);
    let inlined_nets = inline_unobserved_nets(
        parallel,
        &actions,
        four_state,
        &design,
        &mut logic,
        &units,
        &parallel_ff_units,
        &split_commits,
        &clocks.topological_clocks,
        &counted,
        &occurrence_probes,
        &declaration_probes,
        &comb_startups,
    )?;
    if !four_state {
        celox_slt::decode::reduce_two_state_decodes(
            &mut logic.global_arena,
            logic
                .comb_blocks
                .iter_mut()
                .filter(|path| {
                    matches!(path.target, celox_slt::LogicPathTarget::Var(_))
                        && path.local_inputs.is_empty()
                        && path.pre_lower_nodes.is_empty()
                })
                .map(|p| &mut p.expr),
        )?;
    }
    let source_inputs = source_update_inputs(
        actions,
        &design,
        &logic,
        &var_widths,
        &ignored_loops,
        &true_loops,
    )?;

    // Release the diagnostic DAGs before scheduling the combinational paths.
    if measure_graphs {
        drop(next_state_dags(&logic.transitions, &logic));
    }
    let parallel_comb_blocks = parallel.enabled().then(|| logic.comb_blocks.clone());
    // The flag object of a partitioned settle is declared once the
    // partitions are known; reserve its address now.
    let settle_flags = plan_settle_flags(
        parallel,
        &design,
        &logic,
        &units,
        &counted,
        &clock_nets,
        &write_domains,
    );
    let graph_ticks = if !parallel.enabled()
        && settle_flags.is_none()
        && counted.is_empty()
        && occurrence_probes.is_empty()
        && declaration_probes.is_empty()
        && !logic.comb_blocks.is_empty()
        && logic.comb_observers.is_empty()
        && ignored_loops.is_empty()
        && true_loops.is_empty()
    {
        logic.tick_programs(
            &graph_clocks,
            &clock_nets,
            &shared_calculations,
            &design.unpacked_element_widths,
            four_state,
        )
    } else {
        EventUnits::default()
    };
    let sched_start = flatten_timing.then(std::time::Instant::now);
    let grouping = if let Some(request) = settle_flags.clone() {
        scheduler::CombGrouping::Partitioned(request)
    } else if !parallel.enabled() && !units.updates.events.is_empty() {
        let clock_inputs = clock_nets
            .iter()
            .copied()
            .filter(|addr| !write_domains.contains_key(addr))
            .chain(units.timing.time_slots.iter().copied())
            .collect();
        scheduler::CombGrouping::EventDomains {
            write_domains,
            clock_inputs,
        }
    } else {
        scheduler::CombGrouping::Whole
    };
    let mut cyclic_writes = Vec::new();
    let schedule = match scheduler::sort_with_loop_members(
        logic.comb_blocks,
        &logic.global_arena,
        &ignored_loops,
        &true_loops,
        four_state,
        &var_widths,
        &design.unpacked_element_widths,
        units.next_runtime_error_code,
        grouping,
        &mut cyclic_writes,
    ) {
        Ok(schedule) => schedule,
        Err(error) => {
            loop_members.extend(cyclic_writes.into_iter().filter_map(|var| {
                Some((
                    *design.instance_modules.get(&var.id.instance_id)?,
                    VarAtomBase::new(var.id.var_id, var.access.lsb, var.access.msb),
                ))
            }));
            drop(units);
            return Err(scheduler_error(error, design, &logic.global_arena)?);
        }
    };
    let settle_partitions = schedule.partitions.clone();
    let settle_copies = schedule.copies.clone();
    trace_settle_plan(&mut trace, trace_opts, &settle_partitions, &design);

    let settle_flags = settle_flags.filter(|_| !settle_partitions.is_empty());
    declare_partitioned_settle(
        &mut design,
        &settle_flags,
        &settle_partitions,
        &mut persistent_comb_state,
    );
    let object_sizes = super::super::parallel::ObjectSizes {
        widths: &var_widths,
        element_widths: &design.unpacked_element_widths,
    };
    let parallel_comb = sort_comb_lanes(
        parallel_comb_blocks,
        parallel,
        &lane0_objects,
        &design,
        &units,
        &parallel_ff_units,
        object_sizes,
        &logic.global_arena,
        &schedule,
        &ignored_loops,
        &true_loops,
        &var_widths,
        four_state,
    )?;
    // All graph programs now own their sampled instructions.
    drop(logic.global_arena);
    if let Some(s) = sched_start {
        tracing::debug!("[flatten] scheduler::sort: {:?}", s.elapsed());
    }
    let (eval_comb_stateful, eval_comb, parallel_eval_comb) =
        stable_comb_units(schedule, parallel_comb, &mut units.runtime_errors);
    // Merging a small design lets the FF sample comb values in registers.
    // Keep a single settle program when it owns a calculation shared with
    // another clock or an observer, or when copying it for every event is
    // too expensive. Partitioned settles also retain skipped outputs.
    let specialize_inputs = units.updates.groups(UpdateEntry::Transition).count()
        <= MAX_SPECIALIZED_EVENTS
        && settle_flags.is_none()
        && shared_calculations.is_empty();
    let direct_writes_by_event = schedule_source_updates(
        event_factory,
        source_inputs,
        &mut units.updates,
        specialize_inputs,
        four_state,
        units.next_runtime_error_code,
        flatten_timing,
    )?;

    for (event, body) in graph_ticks {
        units
            .updates
            .events
            .entry(event)
            .or_default()
            .set(UpdateEntry::FromInputs, body);
    }
    if let Some(t) = trace
        && trace_opts.scheduled_units
    {
        t.scheduled_units = Some(eval_comb.clone());
    }

    // The unified function is the normal fast path.  Split evaluator/apply
    // functions are needed only when scheduling can evaluate several active
    // domains or must cascade through a derived clock.
    let active_ff_domains = units
        .updates
        .groups(UpdateEntry::Transition)
        .map(|(_, units)| units)
        .filter(|units| !units.is_empty())
        .count();
    let halt_sites: HashSet<u32> = units
        .runtime_event_sites
        .iter()
        .enumerate()
        .filter(|(_, site)| {
            matches!(
                site.kind,
                celox_design::RuntimeEventKind::Finish | celox_design::RuntimeEventKind::Stop
            ) || site.kind.is_fatal()
        })
        .map(|(index, _)| index as u32)
        .collect();
    let unit_directly_halts = |unit: &ExecutionUnit<RegionedAbsoluteAddr>| {
        unit.blocks
            .values()
            .any(|block| matches!(block.terminator, celox_sir::SIRTerminator::Error(_)))
            || unit
                .blocks
                .values()
                .flat_map(|block| &block.instructions)
                .any(|inst| {
                    inst.may_fail()
                        || matches!(
                            inst,
                            celox_sir::SIRInstruction::RuntimeEvent { site_id, .. }
                                if halt_sites.contains(site_id)
                        )
                })
    };
    let mut fn_halts: Vec<bool> = units
        .functions
        .iter()
        .map(|func| unit_directly_halts(&func.unit))
        .collect();
    loop {
        let mut changed = false;
        for (idx, func) in units.functions.iter().enumerate() {
            if fn_halts[idx] {
                continue;
            }
            if func
                .unit
                .blocks
                .values()
                .flat_map(|block| &block.instructions)
                .any(|inst| {
                    matches!(
                        inst,
                        celox_sir::SIRInstruction::Call { function, .. }
                            if fn_halts.get(function.0 as usize).copied().unwrap_or(false)
                    )
                })
            {
                fn_halts[idx] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let unit_may_halt = |unit: &ExecutionUnit<RegionedAbsoluteAddr>| {
        unit_directly_halts(unit)
            || unit
                .blocks
                .values()
                .flat_map(|block| &block.instructions)
                .any(|inst| {
                    matches!(
                        inst,
                        celox_sir::SIRInstruction::Call { function, .. }
                            if fn_halts.get(function.0 as usize).copied().unwrap_or(false)
                    )
                })
    };
    let mut halt_domains: Vec<AbsoluteAddr> = units
        .updates
        .groups(UpdateEntry::Transition)
        .filter(|(_, eus)| eus.iter().any(unit_may_halt))
        .map(|(&domain, _)| domain)
        .collect();
    halt_domains.sort_unstable();
    halt_domains.dedup();
    // With process kernels, a round in which a zero delay is pending after
    // domains triggered evaluates them before the inactive region and
    // publishes them in the NBA region (IEEE 1800-2023 4.5). Domains that may
    // halt (`$finish`, `$fatal`, runtime error) also need split units so NBAs
    // are not published when evaluation halts.
    let needs_split_path = active_ff_domains > 1
        || !clocks.cascaded_clocks.is_empty()
        || !units.processes.is_empty()
        || !halt_domains.is_empty();
    let parallel_sir = plan_parallel_sir(
        parallel,
        &units.updates,
        parallel_ff_units,
        &lane0_objects,
        parallel_eval_comb,
        object_sizes,
    );
    let active_commits = commit_observed_domains(
        &mut units,
        split_commits,
        &comb_sources,
        &design.clock_domains,
    );
    if !needs_split_path {
        for update in units.updates.events.values_mut() {
            update.take(UpdateEntry::Sample);
            update.take(UpdateEntry::Publish);
        }
    }

    size_scheduler_slots(&mut design, &counted, &units.timing, four_state);
    let (initial_memory_values, state_objects, declaration_startup) = initial_state(
        &design,
        instance_values,
        &settle_flags,
        &settle_partitions,
        &units.processes,
        &comb_startups,
        declaration_probes,
        four_state,
    )?;
    let runtime_comb_observers = runtime_comb_observers(&logic.comb_observers);
    units.updates.observe = eval_comb;
    units.updates.retained = eval_comb_stateful;
    stage_nba_sites(
        &design,
        &clocks,
        &mut units,
        &runtime_comb_observers,
        &comb_sources,
    );
    check_function_stores(&design, &clocks, &units)?;
    project_design(
        design,
        clocks,
        units,
        reset_clock_map,
        parallel_sir,
        state_objects,
        initial_memory_values,
        runtime_comb_observers,
        direct_writes_by_event,
        counted,
        active_commits,
        halt_domains,
        settle_flags,
        settle_partitions,
        settle_copies,
        declaration_startup,
        occurrence_probes,
        persistent_comb_state,
        inlined_nets,
        four_state,
        parallel.compile_workers,
    )
}
