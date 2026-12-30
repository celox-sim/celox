//! Scheduling the combinational logic of a design.

use super::*;

/// Finish the symbolic logic before it is scheduled: inline constants, order
/// `always_comb` processes, build the capture paths of the observers, and
/// verify the result. Returns the width of every variable.
pub(super) fn prepare_comb_logic(
    design: &Design,
    logic: &mut StateGraph,
    units: &mut Units,
    four_state: bool,
    simplify: bool,
    trace_opts: &FrontendTraceOptions,
    trace: &mut Option<&mut FrontendTrace>,
) -> Result<HashMap<AbsoluteAddr, usize>, ParserError> {
    let Design {
        instance_modules,
        modules,
        bindings,
        unpacked_element_widths,
        ..
    } = design;
    let StateGraph {
        global_arena,
        comb_blocks,
        comb_observers,
        ..
    } = logic;
    let Units {
        runtime_errors,
        runtime_event_sites,
        ..
    } = units;

    if let Some(t) = trace.as_deref_mut()
        && trace_opts.flattened_comb_blocks
    {
        t.flattened_comb_blocks = Some((comb_blocks.clone(), global_arena.clone()));
    }

    // Constant variable inlining: detect variables whose every LogicPath
    // is a constant, then replace all Input references with Constant nodes
    // and simplify to a fixpoint. Exclude variables written by imperative
    // combinational processes so partial-driver mixes stay intact.
    let mut process_written = HashSet::default();
    for path in comb_blocks.iter() {
        if let LogicPathTarget::Process { unit, .. } = &path.target {
            for block in unit.blocks.values() {
                for inst in &block.instructions {
                    if matches!(
                        inst,
                        SIRInstruction::Store(..) | SIRInstruction::Call { .. }
                    ) {
                        process_written.extend(super::super::super::written_objects(inst).copied());
                    }
                }
            }
        }
    }
    let (_, comb_consts) = celox_slt::const_inline::inline_constant_variables_with_options(
        comb_blocks,
        global_arena,
        four_state,
        simplify,
        &process_written,
    )?;
    tracing::debug!(
        "[flatten] const_inline (comb): {} constant variables",
        comb_consts.len()
    );
    apply_always_comb_previous_source_ordering(comb_blocks);

    let var_widths: HashMap<AbsoluteAddr, usize> = instance_modules
        .iter()
        .flat_map(|(&inst_id, &mod_id)| {
            modules[&mod_id]
                .variables
                .iter()
                .map(move |(var_id, var)| (bindings.locate(inst_id, *var_id), var.metadata.width))
        })
        .collect();
    let var_signedness: HashMap<AbsoluteAddr, bool> = instance_modules
        .iter()
        .flat_map(|(&inst_id, &mod_id)| {
            modules[&mod_id]
                .variables
                .iter()
                .map(move |(var_id, var)| (bindings.locate(inst_id, *var_id), var.signed))
        })
        .collect();

    build_comb_observer_capture_paths(
        comb_blocks,
        comb_observers,
        runtime_event_sites,
        global_arena,
        unpacked_element_widths,
    )?;
    for (site_id, site) in runtime_event_sites.iter().enumerate() {
        if !site.kind.is_fatal() {
            continue;
        }
        runtime_errors
            .entry(site_id as i64)
            .or_insert_with(|| RuntimeErrorInfo {
                message: site
                    .template
                    .clone()
                    .unwrap_or_else(|| "assertion failed".to_string()),
                signals: Vec::new(),
            });
    }

    celox_slt::verify_symbolic_roots(
        global_arena,
        comb_blocks,
        comb_observers,
        &var_widths,
        &var_signedness,
    )
    .map_err(|error| ParserError::SltVerify {
        phase: "after flattening symbolic logic",
        error,
    })?;
    Ok(var_widths)
}

/// Source-scheduled actions of each event alongside their
/// the combinational paths, widths and loop options over stable addresses.
pub(super) type SourceUpdateInputs = (
    HashMap<AbsoluteAddr, Vec<EventAction>>,
    SLTNodeArena<RegionedAbsoluteAddr>,
    Vec<LogicPath<RegionedAbsoluteAddr>>,
    HashMap<RegionedAbsoluteAddr, usize>,
    HashMap<RegionedAbsoluteAddr, usize>,
    HashSet<(RegionedAbsoluteAddr, RegionedAbsoluteAddr)>,
    HashMap<(RegionedAbsoluteAddr, RegionedAbsoluteAddr), usize>,
);

/// Project the expression arena only when a source scheduler has events.
pub(super) fn source_update_inputs(
    actions: HashMap<AbsoluteAddr, Vec<EventAction>>,
    design: &Design,
    logic: &StateGraph,
    var_widths: &HashMap<AbsoluteAddr, usize>,
    ignored_loops: &HashSet<(AbsoluteAddr, AbsoluteAddr)>,
    true_loops: &HashMap<(AbsoluteAddr, AbsoluteAddr), usize>,
) -> Result<Option<SourceUpdateInputs>, ParserError> {
    let unpacked_element_widths = &design.unpacked_element_widths;
    let StateGraph {
        global_arena,
        comb_blocks,
        ..
    } = logic;

    let source_inputs = if !actions.is_empty() {
        let mut clock_arena = SLTNodeArena::<RegionedAbsoluteAddr>::new();
        let mut clock_node_cache = HashMap::default();
        let clock_comb_blocks = comb_blocks
            .iter()
            .map(|path| {
                path.map_addr(
                    global_arena,
                    &mut clock_arena,
                    &mut clock_node_cache,
                    &|addr| RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, *addr),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let clock_var_widths = var_widths
            .iter()
            .map(|(&addr, &width)| {
                (
                    RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, addr),
                    width,
                )
            })
            .collect::<HashMap<_, _>>();
        let clock_unpacked_element_widths = unpacked_element_widths
            .iter()
            .map(|(&addr, &element_width)| {
                (
                    RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, addr),
                    element_width,
                )
            })
            .collect::<HashMap<_, _>>();
        let clock_ignored_loops = ignored_loops
            .iter()
            .map(|&(from, to)| {
                (
                    RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, from),
                    RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, to),
                )
            })
            .collect::<HashSet<_>>();
        let clock_true_loops = true_loops
            .iter()
            .map(|(&(from, to), &limit)| {
                (
                    (
                        RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, from),
                        RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, to),
                    ),
                    limit,
                )
            })
            .collect::<HashMap<_, _>>();
        Some((
            actions,
            clock_arena,
            clock_comb_blocks,
            clock_var_widths,
            clock_unpacked_element_widths,
            clock_ignored_loops,
            clock_true_loops,
        ))
    } else {
        None
    };
    Ok(source_inputs)
}

/// The event signals and their aliases.
pub(super) fn event_nets(
    events: &HashSet<AbsoluteAddr>,
    clock_domains: &HashMap<AbsoluteAddr, AbsoluteAddr>,
) -> HashSet<AbsoluteAddr> {
    events
        .iter()
        .copied()
        .chain(
            clock_domains
                .iter()
                .filter(|(_, canonical)| events.contains(canonical))
                .map(|(alias, _)| *alias),
        )
        .collect()
}

pub(super) fn startup_source(
    mut source: VarAtomBase<AbsoluteAddr>,
    copies: &TransparentCopies<'_>,
    global_arena: &SLTNodeArena<AbsoluteAddr>,
    variables: &HashMap<AbsoluteAddr, (usize, bool)>,
    four_state: bool,
) -> VarAtomBase<AbsoluteAddr> {
    let mut seen = HashSet::default();
    while seen.insert(source) {
        let upstream = copies
            .get(&source.id)
            .into_iter()
            .flatten()
            .find_map(|&(target, expr)| {
                if target.access.lsb > source.access.lsb || target.access.msb < source.access.msb {
                    return None;
                }
                let celox_slt::SLTNode::Input {
                    variable,
                    access,
                    index,
                    ..
                } = global_arena.get(expr)
                else {
                    return None;
                };
                if !index.is_empty()
                    || access.msb - access.lsb != target.access.msb - target.access.lsb
                    || (four_state && variables[variable].1 != variables[&target.id].1)
                {
                    return None;
                }
                Some(VarAtomBase::new(
                    *variable,
                    access.lsb + source.access.lsb - target.access.lsb,
                    access.lsb + source.access.msb - target.access.lsb,
                ))
            });
        let Some(upstream) = upstream else {
            break;
        };
        source = upstream;
    }
    source
}

/// The state combinational processes keep from one settle to the next, and
/// the startup of every wildcard process by the object that marks it
/// initialized.
pub(super) fn comb_process_state(
    logic: &StateGraph,
    variables: &HashMap<AbsoluteAddr, (usize, bool)>,
    four_state: bool,
) -> (
    HashSet<AbsoluteAddr>,
    BTreeMap<AbsoluteAddr, celox_slt::CombStartup<AbsoluteAddr>>,
) {
    let StateGraph {
        global_arena,
        comb_blocks,
        ..
    } = logic;

    let mut persistent_comb_state = HashSet::default();
    let mut copies = None;
    let mut comb_startups = BTreeMap::new();
    for path in comb_blocks {
        if let LogicPathTarget::Process { unit, startup, .. } = &path.target {
            if let Some(startup) = startup {
                comb_startups.entry(startup.initialized).or_insert_with(|| {
                    let mut startup = startup.clone();
                    // Transparent ports/wires already have their upstream
                    // declaration value before wildcard processes begin
                    // waiting. Their unconnected net default (Z) is not a
                    // startup event. Resolve only direct equal-type copies;
                    // constant/expression continuous drivers still run at
                    // time zero and can wake the process.
                    for (source, _) in &mut startup.inputs {
                        let paths = copies.get_or_insert_with(|| transparent_copies(comb_blocks));
                        *source =
                            startup_source(*source, paths, global_arena, variables, four_state);
                    }
                    startup
                });
            }
            for block in unit.blocks.values() {
                for inst in &block.instructions {
                    // The stores of the process, and what its calls write.
                    if matches!(
                        inst,
                        SIRInstruction::Store(..) | SIRInstruction::Call { .. }
                    ) {
                        persistent_comb_state
                            .extend(super::super::super::written_objects(inst).copied());
                    }
                }
            }
        }
    }
    (persistent_comb_state, comb_startups)
}

/// Inline the nets nothing observes into their readers, where the options
/// and the design allow it. Returns the nets that left the program.
pub(super) fn inline_unobserved_nets(
    parallel: &ParallelScheduleOptions,
    actions: &HashMap<AbsoluteAddr, Vec<EventAction>>,
    four_state: bool,
    design: &Design,
    logic: &mut StateGraph,
    units: &Units,
    parallel_ff_units: &FfParts,
    split_commits: &SplitCommits,
    topological_clocks: &[AbsoluteAddr],
    counted: &BTreeMap<AbsoluteAddr, EventWatch<AbsoluteAddr>>,
    occurrence_probes: &[(VarAtomBase<AbsoluteAddr>, AbsoluteAddr)],
    declaration_probes: &[(VarAtomBase<AbsoluteAddr>, AbsoluteAddr)],
    comb_startups: &BTreeMap<AbsoluteAddr, celox_slt::CombStartup<AbsoluteAddr>>,
) -> Result<Vec<AbsoluteAddr>, ParserError> {
    let Design {
        instance_modules,
        modules,
        bindings,
        clock_domains,
        unpacked_element_widths,
        ..
    } = design;
    let StateGraph {
        global_arena,
        comb_blocks,
        comb_observers,
        ..
    } = logic;
    let Units {
        updates,
        processes,
        functions,
        timing,
        ..
    } = units;

    // Nets nothing observes leave the program before it is scheduled. A
    // source clock recipe must still find the state named in its summary.
    // A `$dumpvars` may select any object at run time.
    let mut inlined_nets: Vec<AbsoluteAddr> = Vec::new();
    if parallel.unobserved_nets != celox_design::DeadStorePolicy::Off
        && !timing
            .host_request_sites
            .iter()
            .any(|site| site.kind == celox_design::HostRequestKind::Vcd)
    {
        let mut pinned = pinned_nets(
            parallel.unobserved_nets,
            &design.top_instances(),
            instance_modules,
            modules,
            bindings,
            PinnedUnits {
                flip_flops: updates
                    .units()
                    .chain(
                        parallel_ff_units
                            .values()
                            .flatten()
                            .flat_map(|(_, part)| [&part.evaluate, &part.apply]),
                    )
                    .chain(
                        split_commits
                            .values()
                            .flatten()
                            .flatten()
                            .flat_map(|split| [&split.active, &split.nba]),
                    )
                    .chain(processes.iter().map(|process| &process.kernel))
                    .chain(functions.iter().map(|function| &function.unit))
                    .collect(),
                events: updates
                    .events
                    .keys()
                    .chain(topological_clocks)
                    .copied()
                    .collect(),
            },
            clock_domains,
            timing,
            counted.keys().copied(),
            occurrence_probes
                .iter()
                .chain(declaration_probes)
                .map(|(source, _)| source.id),
            comb_observers,
            comb_blocks,
            unpacked_element_widths,
        );
        if four_state {
            // Two-state nets clear unknown bits when written, so inlining a
            // four-state driver across one would drop the conversion. Keep
            // two-state nets and resolved wildcard startup inputs pinned.
            for (&instance_id, module_id) in instance_modules {
                let module = &modules[module_id];
                for (&var_id, info) in &module.variables {
                    if !info.metadata.is_4state {
                        pinned.insert(bindings.locate(instance_id, var_id));
                    }
                }
            }
            for startup in comb_startups.values() {
                pinned.insert(startup.initialized);
                pinned.extend(startup.inputs.iter().map(|(source, _)| source.id));
            }
        }
        // Clock bodies regenerated from source still access their declared
        // state. Both schedules consume the same optimized wire drivers.
        for action in actions.values().flatten() {
            pinned.extend(
                action
                    .summary
                    .reads
                    .iter()
                    .chain(&action.summary.writes)
                    .map(|atom| atom.id.absolute_addr()),
            );
            pinned.extend(
                action
                    .summary
                    .dynamic_writes
                    .iter()
                    .map(|id| id.absolute_addr()),
            );
        }
        let report = celox_slt::net_inline::inline_nets_with_arrays(
            comb_blocks,
            global_arena,
            &pinned,
            unpacked_element_widths,
        )?;
        tracing::debug!(
            "[flatten] net_inline: {} paths to {}, {} nets inlined, {} copied, {} unread",
            report.paths_before,
            report.paths_after,
            report.inlined,
            report.duplicated,
            report.dead
        );
        inlined_nets = report.removed;
    }
    Ok(inlined_nets)
}

/// The request for a partitioned settle, if the program is to have one. The
/// flag object is declared once the partitions are known; its address is
/// reserved here.
pub(super) fn plan_settle_flags(
    parallel: &ParallelScheduleOptions,
    design: &Design,
    logic: &StateGraph,
    units: &Units,
    counted: &BTreeMap<AbsoluteAddr, EventWatch<AbsoluteAddr>>,
    clock_nets: &HashSet<AbsoluteAddr>,
    write_domains: &HashMap<AbsoluteAddr, Vec<AbsoluteAddr>>,
) -> Option<scheduler::SettlePartitioning<AbsoluteAddr>> {
    let Design {
        expanded, modules, ..
    } = design;
    let root_id = design.root_id;
    let process_count = design.process_count;
    let StateGraph {
        global_arena,
        comb_blocks,
        ..
    } = logic;
    let Units {
        updates, timing, ..
    } = units;

    let root_instance = expanded[&InstancePath(Vec::new())];
    settle_partitioning(
        parallel,
        comb_blocks,
        global_arena,
        updates.groups(UpdateEntry::Transition).count(),
    )
    .map(|target_cost| {
        let var_id = SourceVarId(
            modules[&root_id]
                .variables
                .keys()
                .map(|id| id.0 + 1)
                .max()
                .unwrap_or(0),
        );
        // The wait flags follow the partition flags: a partition
        // changing a signal an edge wait watches, or the counter for
        // the edge it awaits, sets its process's flag
        // (`SettlePartitions::waits`). A pulse that returns to the
        // starting value within one partition changes only the
        // counters.
        let mut external_readers: HashMap<AbsoluteAddr, Vec<usize>> = HashMap::default();
        for site in &timing.wait_sites {
            for &(signal, kind) in &site.terms {
                let counter = counted.get(&signal).and_then(|watch| watch.counter(kind));
                for watched in std::iter::once(signal).chain(counter) {
                    let readers = external_readers.entry(watched).or_default();
                    if !readers.contains(&site.process) {
                        readers.push(site.process);
                    }
                }
            }
        }
        scheduler::SettlePartitioning {
            flags: AbsoluteAddr {
                instance_id: root_instance,
                var_id,
            },
            target_cost,
            external_readers,
            clock_nets: clock_nets.clone(),
            write_domains: write_domains.clone(),
            profile: parallel.settle_profile.then_some(process_count),
        }
    })
}

/// The error of a program the scheduler rejected, in the names of the
/// design.
pub(super) fn scheduler_error(
    error: SchedulerError<AbsoluteAddr>,
    design: Design,
    global_arena: &SLTNodeArena<AbsoluteAddr>,
) -> Result<ParserError, ParserError> {
    let Design {
        modules,
        expanded,
        instance_modules,
        indexed_instances,
        package_instances,
        ..
    } = design;

    // A level-sensitive loop can lead to another schedule. Resolve only
    // the names the diagnostic actually uses on this attempt.
    let frontend_lookup = FrontendLookup {
        instance_ids: expanded,
        indexed_instances,
        package_instances: package_instances.values().copied().collect(),
        ..Default::default()
    };
    let source_locations = scheduler_source_locations(&error, &modules, &instance_modules);
    let mut target_arena = SLTNodeArena::new();
    let error = error.map_addr(global_arena, &mut target_arena, &|addr| {
        let module = &modules[&instance_modules[&addr.instance_id]];
        let path = module
            .variables
            .get(&addr.var_id)
            .filter(|v| owns_variable(module, addr.var_id, v.kind))
            .map(|v| v.path.as_slice());
        frontend_lookup.variable_path(addr.instance_id, path)
    })?;
    Ok(if source_locations.is_empty() {
        ParserError::Scheduler(error)
    } else {
        ParserError::SchedulerWithLocation {
            error,
            source_locations,
        }
    })
}

/// Record the plan of a partitioned settle in the trace, if asked for.
pub(super) fn trace_settle_plan(
    trace: &mut Option<&mut FrontendTrace>,
    trace_opts: &FrontendTraceOptions,
    settle_partitions: &[scheduler::SettlePartition<AbsoluteAddr>],
    design: &Design,
) {
    let Design {
        expanded,
        instance_modules,
        modules,
        ..
    } = design;

    if let Some(t) = trace.as_deref_mut()
        && trace_opts.settle_plan
        && !settle_partitions.is_empty()
    {
        let instance_paths: HashMap<InstanceId, String> = expanded
            .iter()
            .map(|(path, &id)| {
                let text = path
                    .0
                    .iter()
                    .map(|(name, index)| {
                        if *index == 0 {
                            name.clone()
                        } else {
                            format!("{name}[{index}]")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(".");
                (id, text)
            })
            .collect();
        t.settle_plan = Some(super::super::super::settle_plan::format(
            settle_partitions,
            |address| {
                let variable = instance_modules
                    .get(&address.instance_id)
                    .and_then(|module| modules.get(module))
                    .and_then(|module| module.variables.get(&address.var_id));
                match variable {
                    Some(variable) => format!(
                        "{}.{}",
                        instance_paths
                            .get(&address.instance_id)
                            .map_or("", String::as_str),
                        variable.path.join(".")
                    ),
                    None => address.to_string(),
                }
            },
        ));
    }
}

/// Declare the flags of a partitioned settle, which keep what changed from
/// one settle to the next.
pub(super) fn declare_partitioned_settle(
    design: &mut Design,
    settle_flags: &Option<scheduler::SettlePartitioning<AbsoluteAddr>>,
    settle_partitions: &[scheduler::SettlePartition<AbsoluteAddr>],
    persistent_comb_state: &mut HashSet<AbsoluteAddr>,
) {
    let root_id = design.root_id;
    let process_count = design.process_count;
    let modules = &mut design.modules;

    if let Some(settle) = settle_flags {
        tracing::debug!(
            partitions = settle_partitions.len(),
            target_cost = settle.target_cost,
            "partitioned combinational settle"
        );
        // The flags carry what changed from one settle to the next.
        persistent_comb_state.insert(settle.flags);
        declare_settle_flags(
            modules,
            root_id,
            settle.flags.var_id,
            if settle.profile.is_some() {
                celox_design::settle_profile_offset(settle_partitions.len(), process_count)
                    + celox_design::settle_profile_bytes(settle_partitions.len())
            } else {
                celox_design::settle_flag_count(settle_partitions.len(), process_count)
            },
        );
    }
}

/// The lane-partitioned schedule of the combinational paths kept for it, if
/// partitioning them pays.
pub(super) fn sort_comb_lanes(
    parallel_comb_blocks: Option<Vec<LogicPath<AbsoluteAddr>>>,
    parallel: &ParallelScheduleOptions,
    lane0_objects: &Option<HashSet<AbsoluteAddr>>,
    design: &Design,
    units: &Units,
    parallel_ff_units: &FfParts,
    object_sizes: super::super::super::parallel::ObjectSizes<'_>,
    global_arena: &SLTNodeArena<AbsoluteAddr>,
    schedule: &scheduler::ScheduleResult<AbsoluteAddr>,
    ignored_loops: &HashSet<(AbsoluteAddr, AbsoluteAddr)>,
    true_loops: &HashMap<(AbsoluteAddr, AbsoluteAddr), usize>,
    var_widths: &HashMap<AbsoluteAddr, usize>,
    four_state: bool,
) -> Result<Option<scheduler::LaneScheduleResult<AbsoluteAddr>>, ParserError> {
    let Design {
        expanded,
        unpacked_element_widths,
        ..
    } = design;
    let Units { runtime_errors, .. } = units;
    let next_runtime_error_code = units.next_runtime_error_code;

    let parallel_comb = match parallel_comb_blocks {
        Some(paths) => {
            let first_code = runtime_errors
                .keys()
                .chain(schedule.runtime_errors.keys())
                .copied()
                .max()
                .map_or(next_runtime_error_code, |code| code + 1)
                .max(next_runtime_error_code);
            let options = scheduler::LanePartitionOptions {
                lanes: parallel.lanes,
                synchronization_cost: parallel.synchronization_cost,
                lane0_targets: lane0_objects.clone().unwrap_or_default(),
                minimum_speedup_percent: parallel.minimum_speedup_percent,
                hierarchy: Some({
                    let parents = instance_parents(expanded);
                    let extra_costs = super::super::super::parallel::instance_ff_costs(
                        parallel_ff_units,
                        parents.len(),
                        object_sizes,
                    );
                    scheduler::InstanceHierarchy {
                        instance_of: |address: &AbsoluteAddr| address.instance_id.0,
                        parents,
                        extra_costs,
                    }
                }),
            };
            let partitioned = scheduler::sort_lanes(
                paths,
                global_arena,
                ignored_loops,
                true_loops,
                four_state,
                var_widths,
                unpacked_element_widths,
                first_code,
                &options,
            )
            .map_err(|error| {
                ParserError::illegal_context(
                    "lane-partitioned combinational schedule",
                    format!("{error}"),
                    None,
                )
            })?;
            if let Some(partitioned) = &partitioned {
                tracing::debug!(
                    "[parallel] comb lanes={} units={} estimated_makespan={} total_cost={}",
                    parallel.lanes,
                    partitioned.units.len(),
                    partitioned.estimated_makespan,
                    partitioned.total_cost
                );
            }
            partitioned
        }
        None => None,
    };
    Ok(parallel_comb)
}

/// The scheduled combinational units over stable addresses: the targets
/// that keep state between settles, the units, and the lane units. The
/// runtime errors of the schedules join `runtime_errors`.
pub(super) fn stable_comb_units(
    schedule: scheduler::ScheduleResult<AbsoluteAddr>,
    parallel_comb: Option<scheduler::LaneScheduleResult<AbsoluteAddr>>,
    runtime_errors: &mut HashMap<i64, RuntimeErrorInfo<AbsoluteAddr>>,
) -> (
    Option<Vec<RegionedAbsoluteAddr>>,
    Vec<ExecutionUnit<RegionedAbsoluteAddr>>,
    Vec<LaneUnit<RegionedAbsoluteAddr>>,
) {
    runtime_errors.extend(schedule.runtime_errors);
    let eval_comb_stateful = schedule.stateful_targets.as_ref().map(|targets| {
        targets
            .iter()
            .map(|target| RegionedAbsoluteAddr {
                region: STABLE_REGION,
                instance_id: target.id.instance_id,
                var_id: target.id.var_id,
            })
            .collect::<Vec<_>>()
    });
    let stable_unit = |eu: ExecutionUnit<AbsoluteAddr>| ExecutionUnit {
        entry_block_id: eu.entry_block_id,
        blocks: eu
            .blocks
            .into_iter()
            .map(|(id, bb)| {
                (
                    id,
                    BasicBlock {
                        id: bb.id,
                        params: bb.params,
                        instructions: bb
                            .instructions
                            .into_iter()
                            .map(|inst| {
                                inst.into_map_addr(|addr| RegionedAbsoluteAddr {
                                    region: STABLE_REGION,
                                    instance_id: addr.instance_id,
                                    var_id: addr.var_id,
                                })
                            })
                            .collect(),
                        terminator: bb.terminator,
                    },
                )
            })
            .collect(),
        register_map: eu.register_map,
    };
    let eval_comb: Vec<ExecutionUnit<RegionedAbsoluteAddr>> = schedule
        .execution_units
        .into_iter()
        .map(stable_unit)
        .collect();
    let parallel_eval_comb = parallel_comb
        .map(|partitioned| {
            runtime_errors.extend(partitioned.runtime_errors);
            partitioned
                .units
                .into_iter()
                .map(|unit| LaneUnit::new(unit.lane, stable_unit(unit.unit)))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    (eval_comb_stateful, eval_comb, parallel_eval_comb)
}

/// Propagate provably constant combinational wires into `comb_blocks` and
/// edge-triggered `evaluations` after sample placement and enable banking so
/// tied-off features (e.g. `ENABLE_*=0`, `scan_mode=0`, disabled debug/DMA/
/// cache ports) collapse without disturbing sample placement heuristics.
pub(super) fn propagate_constants_into_events(
    design: &Design,
    logic: &mut StateGraph,
    units: &Units,
    initial: &[crate::symbolic::artifact::InstanceValue],
    split_commits: &SplitCommits,
    four_state: bool,
) -> Result<(), ParserError> {
    fn collect_unit_writes(
        unit: &ExecutionUnit<RegionedAbsoluteAddr>,
        out: &mut HashSet<AbsoluteAddr>,
    ) {
        for block in unit.blocks.values() {
            for inst in &block.instructions {
                if matches!(
                    inst,
                    SIRInstruction::Store(..)
                        | SIRInstruction::Commit(..)
                        | SIRInstruction::Call { .. }
                ) {
                    out.extend(
                        super::super::super::written_objects(inst).map(|a| a.absolute_addr()),
                    );
                }
            }
        }
    }

    let mut excluded: HashSet<AbsoluteAddr> = HashSet::default();

    for plan in logic.evaluations.values() {
        for batch in plan {
            match batch {
                crate::symbolic::artifact::EdgeEvaluation::Graph(form) => {
                    excluded.extend(form.roots.iter().map(|r| r.target));
                    excluded.extend(form.ports.iter().map(|p| p.array));
                }
                crate::symbolic::artifact::EdgeEvaluation::Procedure(unit) => {
                    collect_unit_writes(unit, &mut excluded);
                }
            }
        }
    }
    for unit in units.updates.units() {
        collect_unit_writes(unit, &mut excluded);
    }
    for process in &units.processes {
        collect_unit_writes(&process.kernel, &mut excluded);
    }
    for function in &units.functions {
        collect_unit_writes(&function.unit, &mut excluded);
    }
    for groups in split_commits.values() {
        for split in groups.iter().flatten() {
            collect_unit_writes(&split.active, &mut excluded);
            collect_unit_writes(&split.nba, &mut excluded);
        }
    }
    for path in &logic.comb_blocks {
        if let LogicPathTarget::Process { unit, process, .. } = &path.target {
            excluded.insert(*process);
            for block in unit.blocks.values() {
                for inst in &block.instructions {
                    if matches!(
                        inst,
                        SIRInstruction::Store(..)
                            | SIRInstruction::Commit(..)
                            | SIRInstruction::Call { .. }
                    ) {
                        excluded.extend(super::super::super::written_objects(inst).copied());
                    }
                }
            }
        }
    }

    excluded.extend(design.clock_domains.keys().copied());
    excluded.extend(design.clock_domains.values().copied());
    excluded.extend(design.sensed_signals.keys().copied());
    excluded.extend(design.sensed_signals.values().copied());
    if let Some(ready) = design.startup_ready {
        excluded.insert(ready);
    }

    for site in &units.timing.wait_sites {
        excluded.extend(site.terms.iter().map(|(sig, _)| *sig));
    }
    for site in &units.timing.nba_sites {
        excluded.insert(site.target);
    }
    excluded.extend(units.timing.time_slots.iter().copied());
    for &(a, b) in &units.timing.sample_shadows {
        excluded.insert(a);
        excluded.insert(b);
    }
    for &(a, b) in &units.timing.initial_copies {
        excluded.insert(a);
        excluded.insert(b);
    }
    for sw in &units.timing.nba_switches {
        excluded.insert(sw.value);
        excluded.insert(sw.switch);
        excluded.insert(sw.queued);
    }

    let tops = design.top_instances();
    for (&instance, module_id) in &design.instance_modules {
        let module = &design.modules[module_id];
        let locate = |id| design.bindings.locate(instance, id);
        excluded.extend(module.testbench_variables.iter().copied().map(locate));
        for alt in &module.comb_alternatives {
            excluded.insert(locate(alt.process));
            excluded.extend(alt.candidates.iter().copied().map(locate));
            excluded.extend(alt.targets.iter().map(|t| locate(t.id)));
            if let Some(gate) = alt.symbolic_gate {
                excluded.insert(locate(gate));
            }
        }
        excluded.extend(
            module
                .initial_memory_values
                .iter()
                .chain(&module.declaration_initial_memory_values)
                .filter(|v| match &v.data {
                    InitialStateData::Packed {
                        value,
                        mask,
                        written_mask,
                    } => {
                        let bits = value & written_mask;
                        (&bits & mask) != bits
                    }
                    _ => true,
                })
                .chain(&module.folded_initial_memory_values)
                .map(|v| locate(v.address)),
        );
        for (&var, info) in &module.variables {
            if (info.kind.is_port() && tops.contains(&instance))
                || !info.metadata.array_dims.is_empty()
            {
                excluded.insert(locate(var));
            }
        }
    }
    for value in initial {
        if let Some(&instance) = design.expanded.get(&InstancePath(value.path.clone())) {
            excluded.insert(design.bindings.locate(instance, value.variable));
        }
    }

    let (_, consts) = celox_slt::const_inline::inline_constant_variables_with_options(
        &mut logic.comb_blocks,
        &mut logic.global_arena,
        four_state,
        true,
        &excluded,
    )?;

    let mut rewriter = consts.rewriter(four_state);
    let mut dropped_roots = 0usize;
    let mut dropped_ports = 0usize;
    let mut rewritten_event_nodes = 0usize;

    // Count total graph root writes per target across ALL events, and collect
    // all non-graph writers (procedures, updates, processes, split_commits, RAM
    // ports) so we only drop a two-state `q <= q` identity root when it is the
    // sole writer to `q` in the entire design.
    let mut global_root_writes: HashMap<AbsoluteAddr, usize> = HashMap::default();
    let mut other_writers: HashSet<AbsoluteAddr> = HashSet::default();
    for unit in units.updates.units() {
        collect_unit_writes(unit, &mut other_writers);
    }
    for process in &units.processes {
        collect_unit_writes(&process.kernel, &mut other_writers);
    }
    for function in &units.functions {
        collect_unit_writes(&function.unit, &mut other_writers);
    }
    for groups in split_commits.values() {
        for split in groups.iter().flatten() {
            collect_unit_writes(&split.active, &mut other_writers);
            collect_unit_writes(&split.nba, &mut other_writers);
        }
    }
    for plan in logic.evaluations.values() {
        for batch in plan {
            match batch {
                crate::symbolic::artifact::EdgeEvaluation::Graph(form) => {
                    for root in &form.roots {
                        *global_root_writes.entry(root.target).or_default() += 1;
                    }
                    for port in &form.ports {
                        other_writers.insert(port.array);
                    }
                }
                crate::symbolic::artifact::EdgeEvaluation::Procedure(unit) => {
                    collect_unit_writes(unit, &mut other_writers);
                }
            }
        }
    }

    for plan in logic.evaluations.values_mut() {
        for batch in plan.iter_mut() {
            let crate::symbolic::artifact::EdgeEvaluation::Graph(form) = batch else {
                continue;
            };
            for root in &mut form.roots {
                let new_val = rewriter.rewrite(root.value, &mut logic.global_arena)?;
                if new_val != root.value {
                    root.value = new_val;
                    rewritten_event_nodes += 1;
                }
                if let Some(enable) = &mut root.enable {
                    let new_cond = rewriter.rewrite(enable.condition, &mut logic.global_arena)?;
                    let new_data = rewriter.rewrite(enable.data, &mut logic.global_arena)?;
                    if new_cond != enable.condition || new_data != enable.data {
                        enable.condition = new_cond;
                        enable.data = new_data;
                        rewritten_event_nodes += 1;
                    }
                }
            }
            for port in &mut form.ports {
                let new_idx = rewriter.rewrite(port.index, &mut logic.global_arena)?;
                let new_val = rewriter.rewrite(port.value, &mut logic.global_arena)?;
                let new_guard = rewriter.rewrite(port.guard, &mut logic.global_arena)?;
                if new_idx != port.index || new_val != port.value || new_guard != port.guard {
                    port.index = new_idx;
                    port.value = new_val;
                    port.guard = new_guard;
                    rewritten_event_nodes += 1;
                }
            }

            if !four_state {
                let before_roots = form.roots.len();
                form.roots.retain(|root| {
                    if root.enable.is_some()
                        || other_writers.contains(&root.target)
                        || global_root_writes.get(&root.target).copied().unwrap_or(0) != 1
                    {
                        return true;
                    }
                    let mut n = root.value;
                    while let celox_slt::SLTNode::Unary(
                        celox_design::UnaryOp::Ident | celox_design::UnaryOp::ToTwoState,
                        inner,
                    ) = *logic.global_arena.get(n)
                    {
                        n = inner;
                    }
                    !matches!(
                        logic.global_arena.get(n),
                        celox_slt::SLTNode::Input {
                            variable,
                            index,
                            access,
                            ..
                        } if *variable == root.target && index.is_empty() && *access == root.access
                    )
                });
                dropped_roots += before_roots - form.roots.len();

                let before_ports = form.ports.len();
                form.ports.retain(|port| {
                    let guard_zero = matches!(
                        logic.global_arena.get(port.guard),
                        celox_slt::SLTNode::Constant(v, m, ..) if v.bits() == 0 && m.bits() == 0
                    );
                    if !guard_zero {
                        return true;
                    }
                    rewriter.has_effect(port.index, &logic.global_arena)
                        || rewriter.has_effect(port.value, &logic.global_arena)
                });
                dropped_ports += before_ports - form.ports.len();
            }
        }
    }

    tracing::debug!(
        "[flatten] const_inline (pre-events): {} constant vars, {} event nodes rewritten, {} dead FF roots dropped, {} dead RAM ports dropped",
        consts.len(),
        rewritten_event_nodes,
        dropped_roots,
        dropped_ports
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_inputs_follow_the_first_covering_same_kind_copy() {
        let addr = |n| AbsoluteAddr {
            instance_id: InstanceId(3),
            var_id: SourceVarId(n),
        };
        let range = |n, lo, hi| VarAtomBase::new(addr(n), lo, hi);
        let mut arena = SLTNodeArena::new();
        let mut input = |n, lo, hi| {
            arena
                .alloc(celox_slt::SLTNode::Input {
                    variable: addr(n),
                    signed: false,
                    index: vec![],
                    access: BitAccess::new(lo, hi),
                })
                .unwrap()
        };
        let back = input(0, 2, 5);
        let variables = (0..5).map(|n| (addr(n), (16, n != 1))).collect();
        let mut copies = TransparentCopies::default();
        let first = range(0, 2, 5);
        let second = range(2, 8, 11);
        let partial = range(0, 2, 3);
        copies.insert(
            addr(0),
            vec![
                (&partial, input(4, 0, 1)),
                (&first, input(4, 0, 4)), // Different widths
                (&first, input(1, 4, 7)), // Different state kinds
                (&first, input(2, 8, 11)),
                (&first, input(4, 8, 11)),
            ],
        );
        copies.insert(addr(2), vec![(&second, input(3, 0, 3))]);
        let source = range(0, 3, 4);
        assert_eq!(
            startup_source(source, &copies, &arena, &variables, false),
            range(1, 5, 6)
        );
        assert_eq!(
            startup_source(source, &copies, &arena, &variables, true),
            range(3, 1, 2)
        );
        let outside = range(0, 1, 4);
        assert_eq!(
            startup_source(outside, &copies, &arena, &variables, true),
            outside
        );
        let cycle = range(3, 0, 3);
        copies.insert(addr(3), vec![(&cycle, back)]);
        assert_eq!(
            startup_source(source, &copies, &arena, &variables, true),
            source
        );
    }
}
