//! Elaborate a module and lower its instance port assignments into its SLT arena.

use super::*;

/// What elaboration of each module reads of the waits of the whole design.
pub(crate) struct DesignWaits {
    /// Whether a module waits.
    any: bool,
    /// Whether a module switches a nonblocking write.
    nba_switches: bool,
    /// Whether a wait of a module has a gate.
    gated: bool,
}

impl DesignWaits {
    pub(crate) fn of(lowered_modules: &HashMap<ModuleId, LoweredSvModule>) -> Self {
        let modules = || lowered_modules.values().map(|module| &module.sim_module);
        Self {
            any: modules().any(|module| !module.wait_sites.is_empty()),
            nba_switches: modules().any(|module| !module.nba_switches.is_empty()),
            gated: modules().any(|module| {
                module
                    .wait_sites
                    .iter()
                    .any(|site| site.gates.iter().any(Option::is_some))
            }),
        }
    }
}

pub(crate) fn elaborate_instances(
    module: &mut SimModule,
    lowered: &LoweredSvModule,
    current_key: &LoweredSvModuleKey,
    module_ids: &HashMap<LoweredSvModuleKey, ModuleId>,
    lowered_modules: &HashMap<ModuleId, LoweredSvModule>,
    design_waits: &DesignWaits,
    port_drivers: &PortDrivers,
    four_state: bool,
    allow_inferred_latches: bool,
    foreign: bool,
    private_wires: bool,
    hierarchical_targets: &HashSet<String>,
    same_instance_aliased: &HashSet<String>,
    same_instance_alias_groups: &[Vec<String>],
    same_instance_alias_partitions: &[Vec<Vec<String>>],
    warnings: &mut Vec<crate::warning::PendingWarning>,
    calls: Option<&mut recursion::CallGraph>,
    guards: Option<&mut Vec<staging::CombGuard>>,
    design: &mut sv::Design,
) -> Result<hierarchical_net_drivers::DriverOrigins, FrontendError> {
    let mut signal_names = lowered.signal_names.clone();
    let mut parent_variables = lowered.variables.clone();
    let mut implicit_output_signals = HashSet::default();
    let mut resolved_instances = Vec::new();
    for instance in &lowered.instances {
        let child_key = LoweredSvModuleKey::instance_key(instance);
        let Some(child_id) = module_ids.get(&child_key).copied() else {
            return Err(unsupported_sv_instance(instance.module_name.clone()).into());
        };
        if &child_key == current_key {
            return Err(ParserError::unsupported(
                sv::SV_FRONTEND_TRACKING_ISSUE,
                LoweringPhase::SimulatorParser,
                "recursive systemverilog module instantiation",
                instance.module_name.clone(),
                None,
            )
            .into());
        }
        let Some(child) = lowered_modules.get(&child_id) else {
            return Err(unsupported_sv_instance(instance.module_name.clone()).into());
        };
        let authored_connections = expand_structure_connections(
            &instance.port_connections,
            &lowered.source,
            &child.source,
            Some(&mut *design),
        )?
        .into_owned();
        let (authored_for_check, mut connections) = match instance.array_element {
            Some((position, count)) => {
                if let Some(index) = instance.element_index()
                    && module
                        .indexed_instance_names
                        .insert(instance.instance_name.clone())
                    && index != 0
                {
                    module
                        .instance_index_bases
                        .insert(instance.instance_name.clone(), index);
                }
                let sliced = array_element_connections(
                    &authored_connections,
                    Some(design),
                    (&lowered.source, &child.source),
                    (&child.signal_names, &child.variables),
                    position,
                    count,
                    &parent_variables,
                    &signal_names,
                    &lowered.constants,
                    &lowered.parameter_types,
                )?;
                (Some(authored_connections), sliced)
            }
            None => (None, authored_connections),
        };
        for connection in &connections {
            note_packed_to_unpacked_port(
                connection,
                child,
                &parent_variables,
                &signal_names,
                warnings,
            );
        }
        // Patterns are bound in the context of a single formal and are
        // shared by the instances of an array.
        bind_port_patterns(&mut connections, &child.source, design)?;
        check_aggregate_port_connections(&lowered.source, &child.source, &connections, design)?;
        check_implicit_port_connections(
            &lowered.source,
            &child.source,
            authored_for_check.as_deref().unwrap_or(&connections),
            instance.array_element.map(|(_, count)| count),
            design,
        )?;
        ensure_parent_output_signals(
            module,
            &mut parent_variables,
            &mut signal_names,
            &mut implicit_output_signals,
            lowered.implicit_nets_allowed,
            &lowered.source,
            &lowered.constants,
            &lowered.parameter_types,
            child,
            &connections,
        )?;
        resolved_instances.push((instance, child_id, child, connections));
    }
    // Materialize state-reading input actuals as continuous assignments in
    // the parent, including reads through callees and omitted defaults.
    // Stateful lowering guards activation, so time alone (or an unrelated
    // input) cannot reevaluate a time-only actual.
    let mut port_assignments = Vec::new();
    let tables = procedural::ModuleTables::new(&lowered.source, SharedAlways::default());
    {
        let mut pm = procedural::ProcModule::new(
            &lowered.source,
            &tables,
            &mut parent_variables,
            &mut signal_names,
            &lowered.constants,
            &lowered.parameter_types,
            four_state,
            warnings,
        );
        let mut rows = std::collections::BTreeMap::<SourceVarId, PortAssignment>::new();
        for (_, _, child, connections) in &mut resolved_instances {
            for connection in connections {
                let Some(actual) = &connection.actual_expr else {
                    continue;
                };
                if let Some(row) = output_record_row(
                    &lowered.source,
                    actual,
                    &lowered.constants,
                    &lowered.parameter_types,
                ) && let Some(target) = pm.id(row.name)
                    && child
                        .signal_names
                        .get(&connection.formal)
                        .and_then(|id| child.variables.get(id))
                        .is_some_and(|p| p.kind == VariableKind::Output)
                {
                    let assignment = rows
                        .entry(target)
                        .or_insert_with(|| PortAssignment::new(target, Vec::new()));
                    let name = drive_record_row(&mut pm, row, assignment);
                    connection.actual_expr = Some(sv::ir::Expr::Ident(name.clone()));
                    connection.actual = name;
                    continue;
                }
                if !pm.reads_simulation_state(&[sv::ir::Stmt::Eval(actual.clone())]) {
                    continue;
                }
                let Some(port) =
                    child
                        .port_order
                        .iter()
                        .map(|id| &child.variables[id])
                        .find(|var| {
                            var.path.join(".") == connection.formal
                                && var.kind == VariableKind::Input
                        })
                else {
                    continue;
                };
                let (id, name) = pm.temp(
                    "port_time",
                    port.width,
                    port.signed,
                    four_state && port.is_4state,
                );
                if port.value_kind == celox_design::ValueKind::ObjRef {
                    pm.variables
                        .get_mut(&id)
                        .expect("new port buffer")
                        .value_kind = port.value_kind;
                }
                port_assignments.push(PortAssignment::new(
                    id,
                    vec![sv::ir::Stmt::Assign {
                        lhs: sv::ir::LValue::Ident(name.clone()),
                        rhs: actual.clone(),
                        nonblocking: false,
                    }],
                ));
                connection.actual_expr = Some(sv::ir::Expr::Ident(name));
            }
        }
        port_assignments.extend(rows.into_values());
        for id in &pm.created {
            module
                .variables
                .insert(*id, pm.variables[id].to_symbolic_variable());
        }
    }
    // An event expression is one more continuous assignment to a hidden
    // buffer the processes watch.
    port_assignments.extend(
        lowered
            .event_assignments
            .iter()
            .map(|(id, body)| PortAssignment::new(*id, body.clone())),
    );
    // The repeated writes of flip-flops and combinational processes are
    // counted only in a design with a wait, so a design without one, such
    // as pure RTL, lowers exactly as before.
    let waits = design_waits.any;
    // An `always_comb` alternative is kept only if a wait or a flip-flop
    // domain counts one of its targets. Within the module, they name its
    // wait terms, its triggers and whole-variable copies of them; beyond
    // it, ports, instance connections, package variables and the signals
    // hierarchical names reach, in either module. Every counter
    // a design declares also keeps nonblocking writes queued, so a design
    // with a nonblocking switch lowers every alternative, and so does a
    // module of a design with foreign modules, which this module does not see.
    let watch_seeds = (waits && !foreign && !design_waits.nba_switches).then(|| {
        // A gate is read at each write of its term's signal too.
        let mut seeds: HashSet<SourceVarId> = module
            .wait_sites
            .iter()
            .flat_map(|site| {
                site.terms
                    .iter()
                    .map(|&(signal, _)| signal)
                    .chain(site.gates.iter().flatten().map(|gate| gate.signal))
            })
            .collect();
        let triggers = module
            .event_bodies
            .keys()
            .chain(module.split_commit_ff_blocks.keys())
            .chain(module.parallel_ff_parts.keys());
        for trigger in triggers {
            seeds.insert(trigger.clock);
            seeds.extend(trigger.resets.iter().copied());
        }
        for &(copy, signal) in &lowered.event_copies {
            seeds.extend([copy, signal]);
        }
        seeds.extend(lowered.package_variables.iter().map(|(id, _, _)| *id));
        let instantiated = lowered_modules.values().any(|other| {
            other
                .instances
                .iter()
                .any(|instance| &LoweredSvModuleKey::instance_key(instance) == current_key)
        });
        if instantiated {
            seeds.extend(
                parent_variables
                    .iter()
                    .filter(|(_, variable)| variable.kind.is_port())
                    .map(|(id, _)| *id),
            );
        }
        let mut names = HashSet::default();
        for (_, _, _, connections) in &resolved_instances {
            for actual in connections.iter().filter_map(|c| c.actual_expr.as_ref()) {
                procedural::expr_idents(actual, &mut names);
            }
        }
        seeds.extend(
            names
                .iter()
                .filter_map(|name| signal_names.get(name).copied()),
        );
        seeds.extend(port_assignments.iter().map(|assignment| assignment.target));
        seeds.extend(module.hierarchical_bindings.keys().copied());
        seeds.extend(
            hierarchical_targets
                .iter()
                .filter_map(|name| signal_names.get(name).copied()),
        );
        seeds
    });
    let gated_waits = design_waits.gated;
    let mut origins = hierarchical_net_drivers::DriverOrigins::default();
    let (
        comb_blocks,
        arena,
        created,
        initial_strings,
        comb_observers,
        comb_sites,
        comb_alternatives,
    ) = lower_comb_processes(
        std::mem::take(&mut module.arena),
        &lowered.source,
        &tables,
        module_ids[current_key],
        port_drivers,
        &mut port_assignments,
        &mut parent_variables,
        &mut signal_names,
        &lowered.constants,
        &lowered.parameter_types,
        four_state,
        allow_inferred_latches,
        &mut module.runtime_errors,
        &mut module.extern_functions,
        warnings,
        waits,
        watch_seeds.as_ref(),
        gated_waits,
        same_instance_aliased,
        same_instance_alias_partitions,
        &mut origins.assignments,
        calls,
        guards,
    )
    .map_err(FrontendError::Analyzer)?;
    module.comb_boundaries = comb_boundaries(&comb_blocks);
    module.comb_blocks = comb_blocks;
    module.arena = arena;
    module.event_sensed_signals = lowered.event_copies.clone();
    for id in created {
        module
            .variables
            .insert(id, parent_variables[&id].to_symbolic_variable());
    }
    if !initial_strings.is_empty() {
        module
            .declaration_initial_memory_values
            .extend(initial_strings.iter().cloned());
        module.initial_memory_values.extend(initial_strings);
    }
    let interconnect_ids: HashSet<SourceVarId> = lowered
        .interconnect_names
        .iter()
        .filter_map(|name| signal_names.get(name).copied())
        .collect();
    let port_start = module.comb_blocks.len();
    let mut clock_inputs = std::collections::BTreeMap::new();
    for (instance, child_id, child, connections) in resolved_instances {
        let name = &instance.instance_name;
        let index = module.declare_instance(name, child_id);
        let mut references = HashMap::default();
        let mut child_ref = |id| {
            *references
                .entry(id)
                .or_insert_with(|| module.instance_ports.bind(name, index, id))
        };
        lower_port_connections(
            &mut module.arena,
            &mut module.comb_blocks,
            &mut child_ref,
            name,
            index,
            &mut module.ref_port_bindings,
            &parent_variables,
            &signal_names,
            &lowered.constants,
            &lowered.parameter_types,
            child,
            &connections,
            four_state,
            &interconnect_ids,
            &mut clock_inputs,
            &mut origins.zero_extensions,
        )?;
    }
    let port_paths = port_start..module.comb_blocks.len();
    if clock_inputs.values().any(|paths| paths.len() > 1) {
        let mut pm = procedural::ProcModule::new(
            &lowered.source,
            &tables,
            &mut parent_variables,
            &mut signal_names,
            &lowered.constants,
            &lowered.parameter_types,
            four_state,
            warnings,
        );
        // Give equal clock expressions a single source. The child ports
        // retain their own names and typed values, and ordinary clock wiring
        // now assigns their edge-sensitive consumers to the same domain.
        for ((expr, logic), paths) in clock_inputs {
            if paths.len() < 2 {
                continue;
            }
            if celox_slt::canon::reachable(&module.arena, [expr])
                .into_iter()
                .any(|n| {
                    matches!(
                        module.arena.get(n),
                        SLTNode::ForFold { .. }
                            | SLTNode::ForFoldGroup { .. }
                            | SLTNode::Capture { .. }
                    )
                })
            {
                continue;
            }
            let (id, _) = pm.module_temp("clock_expr", 1, false, logic);
            module
                .variables
                .insert(id, pm.var(id).to_symbolic_variable());
            let atom = VarAtomBase::new(id, 0, 0);
            let mut driver = module.comb_blocks[paths[0]].clone();
            driver.target = LogicPathTarget::Var(atom);
            module.comb_blocks.push(driver);
            let input = module
                .arena
                .alloc(SLTNode::Input {
                    variable: id,
                    signed: false,
                    index: Vec::new(),
                    access: atom.access,
                })
                .map_err(ParserError::from)?;
            for i in paths {
                let port = &mut module.comb_blocks[i];
                port.expr = input;
                port.sources = std::iter::once(atom).collect();
            }
        }
    }
    if !module.next_state.forms.is_empty() {
        let pm = procedural::ProcModule::new(
            &lowered.source,
            &tables,
            &mut parent_variables,
            &mut signal_names,
            &lowered.constants,
            &lowered.parameter_types,
            four_state,
            warnings,
        );
        let wires = lowered
            .source
            .signals()
            .iter()
            .filter(|signal| {
                private_wires
                    && signal.is_net()
                    && signal.package_variable().is_none()
                    && signal.hierarchical().is_none()
                    && !hierarchical_targets.contains(signal.name())
            })
            .filter_map(|signal| pm.id(signal.name()))
            .filter(|id| {
                !interconnect_ids.contains(id)
                    && !pm.var(*id).kind.is_port()
                    && pm.force_controls(*id).is_none()
                    && !pm.force_holds.contains_key(id)
            })
            .collect();
        lowered
            .edge_schedule
            .finish(module, &wires, four_state)
            .map_err(|detail| ParserError::illegal_context("edge schedule", detail, None))?;
    }
    // Signals a kernel or an imperative combinational unit may store twice
    // between two runtime checks get counters; assembly uses them only for
    // the ones a flip-flop domain or wait watches.
    let alias_groups: Vec<HashSet<SourceVarId>> = same_instance_alias_groups
        .iter()
        .filter_map(|group| {
            let ids: HashSet<SourceVarId> = group
                .iter()
                .filter_map(|name| signal_names.get(name).copied())
                .collect();
            (ids.len() > 1).then_some(ids)
        })
        .collect();
    let mut candidates = Vec::new();
    for process in &module.processes {
        candidates.extend(celox_frontend_core::watch::multi_store_candidates(
            &process.kernel,
            |address| (address.region == STABLE_REGION).then_some(address.var_id),
        ));
        candidates.extend(alias_group_multi_store_candidates(
            &process.kernel,
            &alias_groups,
            |address| (address.region == STABLE_REGION).then_some(address.var_id),
        ));
    }
    for path in &module.comb_blocks {
        if let LogicPathTarget::Process { unit, .. } = &path.target {
            candidates.extend(celox_frontend_core::watch::multi_store_candidates(
                unit,
                |address| Some(*address),
            ));
            candidates.extend(alias_group_multi_store_candidates(
                unit,
                &alias_groups,
                |address| Some(*address),
            ));
        }
    }
    // A flip-flop evaluation stores each update in the working state; two
    // of one execution are two update events (IEEE 1800-2023 4.3, 10.4.2).
    for unit in module
        .event_bodies
        .values()
        .filter_map(|body| body.sample.as_ref())
    {
        candidates.extend(celox_frontend_core::watch::multi_store_only_candidates(
            unit,
            |address| (address.region == WORKING_REGION).then_some(address.var_id),
        ));
    }
    for plan in module.next_state.evaluations.values() {
        use celox_frontend_core::symbolic::artifact::EdgeEvaluation;
        let mut written = HashSet::default();
        for batch in plan {
            match batch {
                EdgeEvaluation::Graph(form) => {
                    for target in form
                        .roots
                        .iter()
                        .map(|r| r.target)
                        .chain(form.ports.iter().map(|p| p.array))
                    {
                        if !written.insert(target) {
                            candidates.push(target);
                        }
                    }
                }
                EdgeEvaluation::Procedure(unit) => {
                    candidates.extend(celox_frontend_core::watch::multi_store_only_candidates(
                        unit,
                        |addr| (addr.region == WORKING_REGION).then_some(addr.var_id),
                    ));
                    let targets: HashSet<_> = unit
                        .blocks
                        .values()
                        .flat_map(|b| &b.instructions)
                        .filter_map(|i| match i {
                            SIRInstruction::Store(addr, ..) if addr.region == WORKING_REGION => {
                                Some(addr.var_id)
                            }
                            _ => None,
                        })
                        .collect();
                    for target in targets {
                        if !written.insert(target) {
                            candidates.push(target);
                        }
                    }
                }
            }
        }
    }
    // Combinational event sites follow the flip-flop ones, including the
    // events run-time loops emit.
    let site_base = module.runtime_event_sites.len() as u32;
    if site_base != 0 {
        let len = module.arena.len();
        module
            .arena
            .remap_for_fold_effect_sites(0..len, |site_id, fatal_error_code| {
                site_id
                    .checked_add(site_base)
                    .map(|site_id| Some((site_id, fatal_error_code.map(|_| i64::from(site_id)))))
                    .ok_or(celox_slt::SLTNodeArenaEditError::SiteIdOverflow {
                        site_id,
                        offset: site_base,
                    })
            })
            .map_err(|error| {
                ParserError::illegal_context(
                    "systemverilog loop runtime-event remap",
                    error.to_string(),
                    None,
                )
            })?;
    }
    for path in &mut module.comb_blocks {
        if let LogicPathTarget::Process { unit, .. } = &mut path.target {
            for block in unit.blocks.values_mut() {
                for inst in &mut block.instructions {
                    if let SIRInstruction::RuntimeEvent { site_id, .. } = inst {
                        *site_id += site_base;
                    }
                }
            }
        }
    }
    for mut observer in comb_observers {
        observer.site_id += site_base;
        observer.activation_group += site_base;
        module.comb_observers.push(observer);
    }
    module
        .runtime_event_sites
        .extend(comb_sites.into_iter().map(|mut site| {
            if let Some(celox_design::DeferredSite::Action { queue, .. }) = &mut site.deferred {
                *queue += site_base;
            }
            site
        }));
    // Combinational processes may read the time too.
    module.time_slot = signal_names.get(TIME_SLOT).copied();
    let (sample_shadows, initial_copies) =
        procedural::sampled_and_initial_copies(&lowered.source, &parent_variables);
    module.sample_shadows = sample_shadows;
    module.initial_copies = initial_copies;
    add_forced_net_drivers(module, &parent_variables, &lowered.source)?;
    join_interconnect_drivers(
        module,
        port_paths,
        lowered,
        &mut parent_variables,
        &signal_names,
        four_state,
    )?;
    candidates.extend(lowered.repeated_ff_writes.iter().map(|&(signal, _)| signal));
    if waits {
        for alternative in &comb_alternatives {
            candidates.extend(alternative.candidates.iter().copied());
        }
    }
    module.comb_alternatives = comb_alternatives;
    // Probe results are activation-local values, never global occurrences.
    let probe_results: HashSet<_> = module
        .processes
        .iter()
        .filter_map(|process| process.frame.as_ref())
        .flat_map(|frame| {
            frame
                .event_probes
                .iter()
                .flat_map(|probe| probe.scratch.iter().copied())
        })
        .collect();
    candidates.retain(|signal| !probe_results.contains(signal));
    // Monitors observe the entire time slot, not just the interval between
    // process suspensions. Even single writes therefore require counters.
    let monitored: Vec<_> = module
        .host_request_sites
        .iter()
        .filter(|site| {
            site.kind == celox_design::HostRequestKind::FileIo && matches!(site.operation, 17 | 18)
        })
        .flat_map(|site| {
            site.args
                .iter()
                .skip(usize::from(site.operation == 18))
                .map(|arg| arg.id)
        })
        .collect();
    // The buffer of an expression argument is hidden, but the monitor still
    // counts its changes (IEEE 1800-2023 21.2.3).
    let mut hidden_signals: Vec<_> = monitored
        .iter()
        .copied()
        .filter(|id| {
            module
                .variables
                .get(id)
                .is_some_and(|var| !var.module_affiliated)
        })
        .collect();
    // A static task formal is hidden too, but its copy-ins are writes to
    // shared storage (13.3.2). Count every write when a wait names it as
    // a term: two calls can restore its old value before the next settle.
    // Function-unit waits are already listed with the calling kernels.
    if !module.wait_sites.is_empty() {
        let terms: HashSet<_> = module
            .wait_sites
            .iter()
            .flat_map(|site| site.terms.iter().map(|&(id, _)| id))
            .collect();
        for task in lowered
            .source
            .subroutines()
            .iter()
            .filter(|s| s.is_task && !s.automatic)
        {
            for formal in &task.params {
                if !task.automatic_locals.contains(&formal.name)
                    && let Some(&id) = signal_names.get(&formal.name)
                    && terms.contains(&id)
                    && module
                        .variables
                        .get(&id)
                        .is_some_and(|var| !var.module_affiliated)
                {
                    hidden_signals.push(id);
                }
            }
        }
    }
    candidates.extend(monitored);
    module.counter_slots =
        celox_frontend_core::watch::declare_counter_slots(&mut module.variables, candidates);
    let declared: HashSet<_> = module
        .counter_slots
        .iter()
        .map(|slots| slots.signal)
        .collect();
    let hidden: Vec<_> = hidden_signals
        .into_iter()
        .filter(|id| !declared.contains(id))
        .collect();
    module
        .counter_slots
        .extend(celox_frontend_core::watch::declare_hidden_counter_slots(
            &mut module.variables,
            hidden,
        ));
    if waits {
        module.pending_slots = celox_frontend_core::watch::declare_pending_slots(
            &mut module.variables,
            lowered.repeated_ff_writes.iter().copied(),
        );
    }
    Ok(origins)
}

/// Join the drivers that several instances drive on one interconnect
/// net (23.3.3.7.1): each port output path that targeted the net is
/// redirected to a hidden driver variable, and one joined path with
/// the merged resolution (Table 23-1) drives the net itself, as
/// `net_resolution::join` does for continuous assignments.
fn join_interconnect_drivers(
    module: &mut SimModule,
    port_paths: std::ops::Range<usize>,
    lowered: &LoweredSvModule,
    parent_variables: &mut HashMap<SourceVarId, SvVariable>,
    signal_names: &VariableNames,
    four_state: bool,
) -> Result<(), ParserError> {
    if lowered.interconnect_resolutions.is_empty() {
        return Ok(());
    }
    let mut next_id = parent_variables
        .keys()
        .map(|id| id.0)
        .max()
        .unwrap_or_default()
        + 1;
    for (name, whole_resolution) in &lowered.interconnect_resolutions {
        let Some(&var_id) = signal_names.get(name) else {
            continue;
        };
        let Some(variable) = parent_variables.get(&var_id).cloned() else {
            continue;
        };
        // Each element of an interconnect array merges its own driver
        // resolution (6.6.8); drivers are joined per element.
        let elements: usize = variable.array_dims.iter().product::<usize>().max(1);
        let element_width = if elements > 1 {
            variable.width / elements
        } else {
            0
        };
        let resolution_of = |access: BitAccess| {
            if element_width > 0
                && let Some(per_element) = lowered.interconnect_element_resolutions.get(name)
                && let Some(resolution) = per_element.get(&(access.lsb / element_width))
            {
                *resolution
            } else {
                *whole_resolution
            }
        };
        let mut groups: Vec<(sv::ast::NetResolution, Vec<BitAccess>)> = Vec::new();
        for path in &module.comb_blocks[port_paths.clone()] {
            let LogicPathTarget::Var(target) = &path.target else {
                continue;
            };
            if target.id != var_id {
                continue;
            }
            let resolution = resolution_of(target.access);
            if matches!(
                resolution,
                sv::ast::NetResolution::Single | sv::ast::NetResolution::Interconnect
            ) {
                continue;
            }
            match groups
                .iter_mut()
                .find(|(group_resolution, _)| *group_resolution == resolution)
            {
                Some((_, accesses)) => accesses.push(target.access),
                None => groups.push((resolution, vec![target.access])),
            }
        }
        for (resolution, accesses) in groups {
            if accesses.len() < 2 {
                continue;
            }
            let mut joined = Vec::new();
            let mut index = 0;
            for path in &mut module.comb_blocks[port_paths.clone()] {
                let LogicPathTarget::Var(target) = &path.target else {
                    continue;
                };
                if target.id != var_id
                    || !accesses.contains(&target.access)
                    || resolution_of(target.access) != resolution
                {
                    continue;
                }
                let access = target.access;
                let driver_id = SourceVarId(next_id);
                next_id += 1;
                let mut hidden = variable.clone();
                hidden.hidden = true;
                hidden.path = vec!["$interconnect".to_string(), name.clone(), index.to_string()];
                index += 1;
                parent_variables.insert(driver_id, hidden.clone());
                module
                    .variables
                    .insert(driver_id, hidden.to_symbolic_variable());
                path.target =
                    LogicPathTarget::Var(VarAtomBase::new(driver_id, access.lsb, access.msb));
                let input = module.arena.alloc(SLTNode::Input {
                    variable: driver_id,
                    signed: variable.signed,
                    index: Vec::new(),
                    access,
                })?;
                joined.push(LogicPath {
                    target: LogicPathTarget::Var(VarAtomBase::new(var_id, access.lsb, access.msb)),
                    transparent_copy: false,
                    expr: input,
                    sources: [VarAtomBase::new(driver_id, access.lsb, access.msb)]
                        .into_iter()
                        .collect(),
                    previous_sources: HashSet::default(),
                    address_sources: HashSet::default(),
                    local_inputs: Vec::new(),
                    order_before: HashSet::default(),
                    comb_capture_enable_sites: Vec::new(),
                    comb_capture_enable_always: false,
                    pre_lower_nodes: Vec::new(),
                });
            }
            let joined = net_resolution::join(
                &mut module.arena,
                var_id,
                resolution,
                joined,
                None,
                four_state,
                !variable.is_4state,
                None,
                &[],
            )
            .map_err(|error| {
                ParserError::unsupported(
                    sv::SV_FRONTEND_TRACKING_ISSUE,
                    LoweringPhase::SimulatorParser,
                    "systemverilog interconnect driver resolution",
                    error.to_string(),
                    None,
                )
            })?;
            module.comb_blocks.extend(joined);
        }
    }
    Ok(())
}

fn ensure_parent_output_signals(
    parent: &mut SimModule,
    parent_variables: &mut HashMap<SourceVarId, SvVariable>,
    parent_signal_names: &mut VariableNames,
    implicit_output_signals: &mut HashSet<String>,
    implicit_nets_allowed: bool,
    parent_source: &sv::ir::Module,
    parent_constants: &HashMap<String, i128>,
    parent_parameter_types: &HashMap<String, (usize, bool)>,
    child: &LoweredSvModule,
    connections: &[LoweredSvPortConnection],
) -> Result<(), ParserError> {
    for child_port_id in &child.port_order {
        let child_var = &child.variables[child_port_id];
        let formal = child_var.path.join(".");
        let Some(connection) = connections
            .iter()
            .find(|connection| connection.formal == formal)
        else {
            continue;
        };
        if child_var.kind == VariableKind::Inout {
            check_inout_port_actual(
                connection,
                parent_variables,
                parent_signal_names,
                implicit_output_signals,
                parent_source,
                parent_constants,
                parent_parameter_types,
            )?;
        }
        if child_port_direction(child, child_var) != Some(VariableKind::Output) {
            continue;
        }
        let Some(actual) = connection
            .actual_expr
            .as_ref()
            .and_then(simple_output_lvalue_ident)
        else {
            continue;
        };
        if parent_signal_names.contains_key(actual) {
            if implicit_output_signals.contains(actual) {
                return Err(ParserError::illegal_context(
                    "systemverilog output port connection",
                    format!("multiple child outputs drive implicit net `{actual}`"),
                    None,
                ));
            }
            continue;
        }
        if parent_constants.contains_key(actual) {
            return Err(ParserError::illegal_context(
                "systemverilog output port connection",
                format!("cannot drive parameter `{actual}`"),
                None,
            ));
        }
        if !implicit_nets_allowed {
            return Err(ParserError::illegal_context(
                "systemverilog output port connection",
                format!("implicit net `{actual}` disabled by `default_nettype none"),
                None,
            ));
        }
        if !ModuleDrivers::new(parent_source, parent_constants, parent_parameter_types)
            .local(actual)
            .is_empty()
        {
            return Err(ParserError::illegal_context(
                "systemverilog output port connection",
                format!("multiple net drivers for `{actual}`"),
                None,
            ));
        }
        let mut next_id = SourceVarId::default();
        while parent.variables.contains_key(&next_id) {
            next_id.0 += 1;
        }
        parent_signal_names.insert(actual.to_string(), next_id);
        implicit_output_signals.insert(actual.to_string());
        let variable = SvVariable {
            float: None,

            value_kind: celox_design::ValueKind::Bits,
            path: vec![actual.to_string()],
            width: 1,
            signed: false,
            is_4state: true,
            is_unpacked_struct: false,
            embedded_strings: None,
            union_default: None,
            packed_ranges: Vec::new(),
            array_dims: Vec::new(),
            unpacked_ranges: Vec::new(),
            domain_kind: DomainKind::Other,
            kind: VariableKind::Variable,
            type_kind: PortTypeKind::Logic,
            source: None,
            hidden: false,
            force_control: None,
            sampled_from: None,
            history_of: None,
            activation_scratch: false,
        };
        parent
            .variables
            .insert(next_id, variable.to_symbolic_variable());
        parent_variables.insert(next_id, variable);
    }
    Ok(())
}

/// Rejects a variable or an expression connected to an `inout` port: only
/// nets may be on either side of one (IEEE 1800-2023 23.3.3.2). An
/// undeclared identifier is an implicit net.
fn check_inout_port_actual(
    connection: &LoweredSvPortConnection,
    parent_variables: &HashMap<SourceVarId, SvVariable>,
    parent_signal_names: &VariableNames,
    implicit_nets: &HashSet<String>,
    parent_source: &sv::ir::Module,
    parent_constants: &HashMap<String, i128>,
    parent_parameter_types: &HashMap<String, (usize, bool)>,
) -> Result<(), ParserError> {
    let Some(actual) = connection.actual_expr.as_ref() else {
        return Ok(());
    };
    let is_net = |name: &str| {
        implicit_nets.contains(name)
            || parent_source
                .signals()
                .iter()
                .any(|signal| signal.name() == name && signal.is_net())
            || parent_source
                .ports()
                .iter()
                .any(|port| port.name() == name && port.is_net())
    };
    let error = |detail: String| {
        Err(ParserError::illegal_context(
            "systemverilog inout port connection",
            detail,
            None,
        ))
    };
    let Some(accesses) = output_lvalue_accesses(
        actual,
        parent_variables,
        parent_signal_names,
        parent_constants,
        parent_parameter_types,
    ) else {
        if simple_output_lvalue_ident(actual)
            .is_some_and(|name| !parent_signal_names.contains_key(name))
        {
            return Ok(());
        }
        return error(format!(
            "inout port `{}` must connect to a net, not `{}`",
            connection.formal, connection.actual
        ));
    };
    for OutputLvalueAccess { signal, .. } in accesses {
        let name = parent_variables[&signal].path.join(".");
        if !is_net(&name) {
            return error(format!(
                "inout port `{}` must connect to a net, not variable `{name}`",
                connection.formal
            ));
        }
    }
    Ok(())
}

/// The type of `variable` when it is an unpacked array.
fn unpacked_array_type(variable: &SvVariable) -> Option<sv::typecheck::UnpackedArrayType> {
    let element_width = unpacked_element_width(variable)?;
    Some(sv::typecheck::UnpackedArrayType {
        dims: variable.array_dims.clone(),
        element_width,
        signed: variable.signed,
        four_state: variable.is_4state,
        // Lowered variables keep only the bits of their elements, so a port
        // connection compares the integral shape of the element types.
        element: None,
    })
}

/// Rejects an unpacked array connected to an unpacked array input or output
/// port of an incompatible type: such a connection is an assignment-like
/// context (IEEE 1800-2023 10.8, 23.3.3), which requires equivalent element
/// types and equal element counts (7.6).
fn check_unpacked_port_connection(
    connection: &LoweredSvPortConnection,
    child: &LoweredSvModule,
    parent_variables: &HashMap<SourceVarId, SvVariable>,
    parent_signal_names: &VariableNames,
) -> Result<(), ParserError> {
    let Some(sv::ir::Expr::Ident(actual)) = connection.actual_expr.as_ref() else {
        return Ok(());
    };
    let Some(port) = child
        .signal_names
        .get(&connection.formal)
        .and_then(|id| child.variables.get(id))
        .filter(|port| matches!(port.kind, VariableKind::Input | VariableKind::Output))
    else {
        return Ok(());
    };
    let (Some(target), Some(actual_type)) = (
        unpacked_array_type(port),
        parent_signal_names
            .get(actual)
            .and_then(|id| parent_variables.get(id))
            .and_then(unpacked_array_type),
    ) else {
        return Ok(());
    };
    if actual_type.is_assignment_compatible_with(&target) {
        return Ok(());
    }
    let error = sv::AnalyzerError::IncompatibleUnpackedArray {
        context: format!("connection of port `{}`", connection.formal),
        actual: actual_type.to_string(),
        target: target.to_string(),
    };
    Err(ParserError::illegal_context(
        "systemverilog port connection",
        error.to_string(),
        None,
    ))
}

fn unpacked_range_size(range: &sv::ir::UnpackedRange) -> Option<usize> {
    let (left, right) = range.resolved_bounds()?;
    usize::try_from(left.abs_diff(right)).ok()?.checked_add(1)
}

fn integral_four_state(ty: &sv::ir::Type) -> Option<bool> {
    match ty.kind() {
        sv::ir::TypeKind::Bit => Some(false),
        sv::ir::TypeKind::Logic | sv::ir::TypeKind::Reg | sv::ir::TypeKind::Implicit => Some(true),
        _ => None,
    }
}

/// Validates IEEE 1800-2023 §23.3.2.3–23.3.2.4 type equivalence for implicit
/// named (`.name`) and wildcard (`.*`) port connections.
pub(super) fn check_implicit_port_connections(
    parent: &sv::ir::Module,
    child: &sv::ir::Module,
    connections: &[LoweredSvPortConnection],
    array_count: Option<usize>,
    design: &sv::Design,
) -> Result<(), ParserError> {
    for connection in connections {
        if !connection.implicit {
            continue;
        }
        let Some(sv::ir::Expr::Ident(actual_name)) = &connection.actual_expr else {
            continue;
        };
        let Some(formal_port) = child
            .ports()
            .iter()
            .find(|port| port.name() == connection.formal)
        else {
            continue;
        };
        if formal_port.direction() == sv::ir::PortDirection::Ref || formal_port.is_interconnect() {
            continue;
        }
        let formal_ty = formal_port.r#type();
        // Aggregate nominal types are validated by expand_structure_connections
        // and check_aggregate_port_connections with their dedicated diagnostics.
        if is_structure_parent(formal_ty)
            || formal_ty.unpacked_union_port_type().is_some()
            || formal_ty.fixed_record_array().is_some()
            || formal_ty.tagged_identity().is_some()
        {
            continue;
        }
        let (actual_ty, actual_is_net, actual_is_interconnect, actual_net_kind) =
            if let Some(port) = parent.ports().iter().find(|p| p.name() == actual_name) {
                (
                    port.r#type(),
                    port.is_net(),
                    port.is_interconnect(),
                    port.net_kind(),
                )
            } else if let Some(signal) = parent.signals().iter().find(|s| s.name() == actual_name) {
                (
                    signal.r#type(),
                    signal.is_net(),
                    signal.is_interconnect(),
                    signal.net_kind(),
                )
            } else {
                continue;
            };
        if actual_is_interconnect {
            continue;
        }
        if matches!(
            design.check_ref_port_type_equivalent(actual_ty, formal_ty),
            Ok(()) | Err(sv::RefPortTypeError::QueueBoundsDiffer)
        ) {
            continue;
        }
        // IEEE 1800-2023 §23.3.2.3 sole exception: dissimilar net types of the
        // same bit width.
        if actual_is_net
            && formal_port.is_net()
            && actual_net_kind != formal_port.net_kind()
            && actual_ty.unpacked_ranges().is_empty()
            && formal_ty.unpacked_ranges().is_empty()
            && actual_ty.resolved_width().is_some()
            && actual_ty.resolved_width() == formal_ty.resolved_width()
        {
            continue;
        }
        // For an instance array, a distributed unpacked array or packed vector
        // matches element-by-element across the array elements (23.3.3.5).
        if let Some(count) = array_count {
            let same_scalar_kind = actual_ty.is_signed() == formal_ty.is_signed()
                && actual_ty.class() == formal_ty.class()
                && actual_ty.is_chandle() == formal_ty.is_chandle()
                && actual_ty.tagged_identity() == formal_ty.tagged_identity()
                && (actual_ty.kind() == formal_ty.kind()
                    || integral_four_state(actual_ty).is_some()
                        && integral_four_state(actual_ty) == integral_four_state(formal_ty));
            if same_scalar_kind {
                let actual_dims = actual_ty.unpacked_ranges();
                let formal_dims = formal_ty.unpacked_ranges();
                let distributed_unpacked = actual_dims.len() == formal_dims.len() + 1
                    && unpacked_range_size(&actual_dims[0]) == Some(count)
                    && actual_dims[1..].iter().zip(formal_dims).all(|(a, b)| {
                        unpacked_range_size(a).is_some()
                            && unpacked_range_size(a) == unpacked_range_size(b)
                    })
                    && match (actual_ty.resolved_width(), formal_ty.resolved_width()) {
                        (Some(actual_width), Some(formal_width)) => {
                            formal_width.checked_mul(count) == Some(actual_width)
                        }
                        (None, None) => true,
                        _ => false,
                    };
                let distributed_packed = actual_dims.is_empty()
                    && formal_dims.is_empty()
                    && integral_four_state(actual_ty).is_some()
                    && actual_ty.resolved_width().is_some()
                    && formal_ty
                        .resolved_width()
                        .and_then(|w| w.checked_mul(count))
                        == actual_ty.resolved_width();
                if distributed_unpacked || distributed_packed {
                    continue;
                }
            }
        }
        return Err(ParserError::illegal_context(
            "systemverilog implicit port connection",
            format!(
                "implicit port connection `.{}` requires equivalent data types (IEEE 1800-2023 23.3.2.3)",
                connection.formal
            ),
            None,
        ));
    }
    Ok(())
}

/// Diagnose the same compatibility extension on port connections (10.8)
/// once the formal's specialized type is known.
fn note_packed_to_unpacked_port(
    connection: &LoweredSvPortConnection,
    child: &LoweredSvModule,
    parent_variables: &HashMap<SourceVarId, SvVariable>,
    parent_signal_names: &VariableNames,
    warnings: &mut Vec<crate::warning::PendingWarning>,
) {
    let Some(port) = child
        .signal_names
        .get(&connection.formal)
        .map(|id| &child.variables[id])
    else {
        return;
    };
    let actual = connection
        .array_operand
        .as_ref()
        .map(|actual| actual.value)
        .or_else(|| {
            let Some(sv::ir::Expr::Ident(actual)) = &connection.actual_expr else {
                return None;
            };
            let id = parent_signal_names.get(actual)?;
            array_assignment_value(&parent_variables[id])
        });
    let formal = array_assignment_value(port);
    let (source, target) = match port.kind {
        VariableKind::Input => (actual, formal),
        VariableKind::Output => (formal, actual),
        _ => return,
    };
    if let (Some(source), Some(target)) = (source, target)
        && source.uses_packed_to_unpacked_extension(target)
    {
        warnings.push((
            crate::FrontendWarningKind::PackedToUnpackedAssignment,
            connection
                .array_operand
                .as_ref()
                .and_then(|actual| actual.site.clone()),
        ));
    }
}

/// A collapsed inout joins only the overlapping low bits. Unconnected
/// bits on the wider side have no driver, even for a signed net.
fn connect_port_bits(
    arena: &mut SLTNodeArena<SourceVarId>,
    value: NodeId,
    width: usize,
    signed: bool,
    inout: bool,
) -> Result<NodeId, ParserError> {
    if inout {
        let bits = celox_slt::get_width(value, arena);
        if bits < width {
            let high = width - bits;
            let mask = (BigUint::from(1u8) << high) - BigUint::from(1u8);
            let z = arena.alloc(SLTNode::Constant(BigUint::default(), mask, high, false))?;
            return Ok(arena.alloc(SLTNode::Concat(vec![(z, high), (value, bits)]))?);
        }
    }
    Ok(coerce_node_width(arena, value, Some(width), signed)?)
}

/// A row is a sequence handle, not a bit range within the outer handle.
/// Let the child drive a typed buffer and update all driven rows of the
/// parent in one continuous process. A write preserves undriven rows.
fn drive_record_row(
    pm: &mut procedural::ProcModule<'_>,
    row: RecordRow<'_>,
    assignment: &mut PortAssignment,
) -> String {
    use sv::ir::{Callee, ContainerOp, Expr, ObjectOp, Stmt};
    let width = celox_design::HANDLE_WIDTH;
    let (buffer, name) = pm.module_temp("port_row", width, false, false);
    pm.variables
        .get_mut(&buffer)
        .expect("new port buffer")
        .value_kind = celox_design::ValueKind::ObjRef;
    assignment.body.push(Stmt::Eval(Expr::Call {
        callee: Callee::Object(Box::new(ObjectOp::Container {
            op: ContainerOp::Set,
            layout: row.layout.clone(),
        })),
        args: vec![
            Some(row.receiver.clone()),
            Some(Expr::Literal(format!("64'd{}", row.position))),
            Some(Expr::Ident(name.clone())),
        ],
        arg_order: Vec::new(),
    }));
    assignment
        .rows
        .push((row.range, VarAtomBase::new(buffer, 0, width - 1)));
    name
}

fn lower_port_connections(
    arena: &mut SLTNodeArena<SourceVarId>,
    paths: &mut Vec<LogicPath<SourceVarId>>,
    child_ref: &mut impl FnMut(SourceVarId) -> SourceVarId,
    instance_name: &str,
    instance_index: usize,
    ref_port_bindings: &mut Vec<RefPortBinding>,
    parent_variables: &HashMap<SourceVarId, SvVariable>,
    parent_signal_names: &VariableNames,
    parent_constants: &HashMap<String, i128>,
    parent_parameter_types: &HashMap<String, (usize, bool)>,
    child: &LoweredSvModule,
    connections: &[LoweredSvPortConnection],
    four_state: bool,
    interconnect_ids: &HashSet<SourceVarId>,
    clock_inputs: &mut std::collections::BTreeMap<(NodeId, bool), Vec<usize>>,
    zero_extensions: &mut Vec<(usize, usize)>,
) -> Result<(), ParserError> {
    let mut connected_formals = HashSet::default();
    for connection in connections {
        let matches = child
            .port_order
            .iter()
            .filter(|port_id| child.variables[port_id].path.join(".") == connection.formal)
            .count();
        if matches != 1 || !connected_formals.insert(connection.formal.clone()) {
            return Err(ParserError::unsupported(
                sv::SV_FRONTEND_TRACKING_ISSUE,
                LoweringPhase::SimulatorParser,
                "unknown or duplicate systemverilog child port connection",
                connection.formal.clone(),
                None,
            ));
        }
        check_unpacked_port_connection(connection, child, parent_variables, parent_signal_names)?;
    }

    for child_port_id in &child.port_order {
        let child_var = &child.variables[child_port_id];
        let formal = child_var.path.join(".");
        let connection = connections
            .iter()
            .find(|connection| connection.formal == formal);
        let width = child_var.width;
        let inout = child_var.kind == VariableKind::Inout;
        let Some(direction) = child_port_direction(child, child_var) else {
            return Err(unsupported_sv_inout(formal));
        };
        match direction {
            VariableKind::Input => {
                let mut collapse_unknown_literal = !four_state
                    && connection
                        .and_then(|item| item.actual_expr.as_ref())
                        .is_some_and(expr_is_unknown_literal);
                let (mut expr, sources) = if let Some(actual_expr) =
                    connection.and_then(|item| item.actual_expr.as_ref())
                {
                    let actual_expr = expr_for_state_mode(actual_expr, four_state);
                    let actual = connection.map_or("", |item| item.actual.as_str());
                    let to = child_var.float;
                    let from = if to.is_some()
                        && reads_interconnect(&actual_expr, &|name| {
                            parent_signal_names
                                .get(name)
                                .is_some_and(|id| interconnect_ids.contains(id))
                        }) {
                        // The interconnect carries the port's own bits.
                        to
                    } else {
                        floating::precision(&actual_expr, parent_variables, parent_signal_names)
                    };
                    let (expr, sources) = lower_expr_with_context(
                        &actual_expr,
                        parent_variables,
                        parent_signal_names,
                        parent_constants,
                        parent_parameter_types,
                        arena,
                        if inout || from.is_some() || to.is_some() {
                            None
                        } else {
                            Some(width)
                        },
                        Some(sv_expr_is_signed_with_parameters(
                            &actual_expr,
                            parent_variables,
                            parent_signal_names,
                            parent_parameter_types,
                        )),
                    )
                    .ok_or_else(|| {
                        ParserError::unsupported(
                            sv::SV_FRONTEND_TRACKING_ISSUE,
                            LoweringPhase::SimulatorParser,
                            "systemverilog input port connection",
                            format!("{formal} -> {actual}"),
                            None,
                        )
                    })?;
                    let source_signed = sv_expr_is_signed_with_parameters(
                        &actual_expr,
                        parent_variables,
                        parent_signal_names,
                        parent_parameter_types,
                    );
                    let expr = floating::convert(
                        arena,
                        expr,
                        from,
                        to,
                        width,
                        if from.is_none() {
                            source_signed
                        } else {
                            child_var.signed
                        },
                        true,
                    )
                    .ok_or_else(|| {
                        ParserError::unsupported(
                            sv::SV_FRONTEND_TRACKING_ISSUE,
                            LoweringPhase::SimulatorParser,
                            "real input port conversion",
                            formal.clone(),
                            None,
                        )
                    })?;
                    let expr = connect_port_bits(arena, expr, width, source_signed, inout)?;
                    (expr, sources)
                } else if connection.is_none()
                    && let Some(default) = child
                        .source
                        .ports()
                        .iter()
                        .find(|port| port.name() == formal)
                        .and_then(|port| port.default())
                {
                    // IEEE 1800-2023 23.2.2.4: defaults belong to the child's
                    // parameter scope, and apply only to omitted connections.
                    let literal = sv::typecheck::context_size_const_integral_literal(
                        default,
                        &child.constants,
                        &child.parameter_types,
                        width,
                        child_var.signed,
                    )
                    .ok_or_else(|| {
                        ParserError::illegal_context(
                            "systemverilog input port default",
                            formal.clone(),
                            None,
                        )
                    })?;
                    // As for an explicit literal, collapse unknown bits only
                    // after the typed default has been evaluated.
                    collapse_unknown_literal = !four_state && literal.mask != BigUint::default();
                    (
                        arena.alloc(SLTNode::Constant(
                            literal.value,
                            literal.mask,
                            width,
                            child_var.signed,
                        ))?,
                        HashSet::default(),
                    )
                } else {
                    let source_port = child
                        .source
                        .ports()
                        .iter()
                        .find(|port| port.name() == formal);
                    let is_net = source_port.is_none_or(|port| port.is_net());
                    if !is_net {
                        // IEEE 1800-2023 23.3.3.2 & Table 6-7: an unconnected
                        // variable input port has its data type's default value.
                        let (value, mask) = child_var.default_bits(four_state);
                        (
                            arena.alloc(SLTNode::Constant(value, mask, width, child_var.signed))?,
                            HashSet::default(),
                        )
                    } else {
                        let drive = if !inout {
                            child.source.unconnected_drive()
                        } else {
                            sv::ir::UnconnectedDrive::None
                        };
                        let (value, mask) = match drive {
                            sv::ir::UnconnectedDrive::Pull0 => {
                                (BigUint::default(), BigUint::default())
                            }
                            sv::ir::UnconnectedDrive::Pull1 => (
                                (BigUint::from(1u8) << width) - BigUint::from(1u8),
                                BigUint::default(),
                            ),
                            sv::ir::UnconnectedDrive::None => (
                                BigUint::default(),
                                (BigUint::from(1u8) << width) - BigUint::from(1u8),
                            ),
                        };
                        (
                            arena.alloc(SLTNode::Constant(value, mask, width, false))?,
                            HashSet::default(),
                        )
                    }
                };
                if !child_var.is_4state || collapse_unknown_literal {
                    expr = arena.alloc(SLTNode::Unary(UnaryOp::ToTwoState, expr))?;
                }
                let mut sources = sources;
                let force = procedural_force_controls(&child.variables, *child_port_id)
                    .map(|(enabled, value)| (child_ref(enabled), child_ref(value)));
                if let Some(controls) = force {
                    expr = force_select(
                        arena,
                        &mut sources,
                        controls,
                        BitAccess::new(0, width - 1),
                        expr,
                        child_var.is_4state && !collapse_unknown_literal,
                    )?;
                }
                if let Some(sv::ir::Expr::Ident(name)) =
                    connection.and_then(|c| c.actual_expr.as_ref())
                    && let Some(id) = parent_signal_names.get(name)
                    && sources.len() == 1
                    && let Some(actual) = parent_variables.get(id)
                    && !actual.signed
                    && actual.float.is_none()
                    && child_var.float.is_none()
                    && actual.width < width
                    && !inout
                {
                    zero_extensions.push((paths.len(), actual.width));
                }
                if width == 1
                    && celox_design::edges::polarity(child_var.domain_kind).is_some()
                    && !sources.is_empty()
                    && !matches!(arena.get(expr), SLTNode::Input { .. })
                {
                    clock_inputs
                        .entry((expr, four_state && child_var.is_4state))
                        .or_default()
                        .push(paths.len());
                }
                paths.push(LogicPath {
                    transparent_copy: true,
                    target: LogicPathTarget::Var(VarAtomBase::new(
                        child_ref(*child_port_id),
                        0,
                        width - 1,
                    )),
                    expr,
                    sources,
                    address_sources: HashSet::default(),
                    previous_sources: HashSet::default(),
                    local_inputs: Vec::new(),
                    order_before: HashSet::default(),
                    comb_capture_enable_sites: Vec::new(),
                    comb_capture_enable_always: false,
                    pre_lower_nodes: Vec::new(),
                });
                if let Some(&sample) = child.signal_names.get(&strength_format::sample(&formal)) {
                    let source_port = child
                        .source
                        .ports()
                        .iter()
                        .find(|port| port.name() == formal);
                    let unconnected_pull = if !inout
                        && connection.and_then(|c| c.actual_expr.as_ref()).is_none()
                        && !(connection.is_none()
                            && source_port.is_some_and(|port| port.default().is_some()))
                        && source_port.is_none_or(|port| port.is_net())
                    {
                        match child.source.unconnected_drive() {
                            sv::ir::UnconnectedDrive::Pull0 => Some(0x22u8),
                            sv::ir::UnconnectedDrive::Pull1 => Some(0xDDu8),
                            sv::ir::UnconnectedDrive::None => None,
                        }
                    } else {
                        None
                    };
                    let start = paths.len();
                    if let Some(byte) = unconnected_pull {
                        let range = arena.alloc(SLTNode::Constant(
                            BigUint::from_bytes_le(&vec![byte; width]),
                            BigUint::default(),
                            width * 8,
                            false,
                        ))?;
                        paths.push(LogicPath {
                            transparent_copy: false,
                            target: LogicPathTarget::Var(VarAtomBase::new(
                                child_ref(sample),
                                0,
                                width * 8 - 1,
                            )),
                            expr: range,
                            sources: HashSet::default(),
                            address_sources: HashSet::default(),
                            previous_sources: HashSet::default(),
                            local_inputs: Vec::new(),
                            order_before: HashSet::default(),
                            comb_capture_enable_sites: Vec::new(),
                            comb_capture_enable_always: false,
                            pre_lower_nodes: Vec::new(),
                        });
                    } else {
                        let parts = connection
                            .and_then(|c| c.actual_expr.as_ref())
                            .and_then(|expr| {
                                strength_format::ports::input_parts(
                                    expr,
                                    parent_variables,
                                    parent_signal_names,
                                    parent_constants,
                                    parent_parameter_types,
                                )
                            })
                            .unwrap_or_default();
                        strength_format::ports::input(
                            arena,
                            paths,
                            child_ref(sample),
                            &parts,
                            |id| {
                                parent_signal_names
                                    .get(&strength_format::sample(&parent_variables[&id].path[0]))
                                    .copied()
                            },
                            width,
                            inout,
                            four_state,
                        )?;
                    }
                    if let Some(controls) = force {
                        for block in &mut paths[start..] {
                            strength_format::ports::apply_force(
                                arena, block, controls, four_state,
                            )?;
                        }
                    }
                }
            }
            VariableKind::Output => {
                let Some(connection) = connection else {
                    continue;
                };
                let actual = connection.actual.as_str();
                let Some(actual_expr) = connection.actual_expr.as_ref() else {
                    continue;
                };
                let Some(accesses) = output_lvalue_accesses(
                    actual_expr,
                    parent_variables,
                    parent_signal_names,
                    parent_constants,
                    parent_parameter_types,
                ) else {
                    return Err(ParserError::unsupported(
                        sv::SV_FRONTEND_TRACKING_ISSUE,
                        LoweringPhase::SimulatorParser,
                        "systemverilog output port lvalue connection",
                        format!("{formal} -> {actual}: {actual_expr:?}"),
                        None,
                    ));
                };
                let target_width = accesses.iter().try_fold(0usize, |width, target| {
                    let access = &target.access;
                    width.checked_add(access.msb - access.lsb + 1)
                });
                let Some(target_width) = target_width.filter(|target_width| *target_width != 0)
                else {
                    return Err(ParserError::unsupported(
                        sv::SV_FRONTEND_TRACKING_ISSUE,
                        LoweringPhase::SimulatorParser,
                        "systemverilog output port lvalue connection",
                        format!("{formal} -> {actual}: {actual_expr:?}"),
                        None,
                    ));
                };
                let child_input = arena.alloc(SLTNode::Input {
                    variable: child_ref(*child_port_id),
                    signed: child_var.signed,
                    index: Vec::new(),
                    access: BitAccess::new(0, width - 1),
                })?;
                let target_float = if let [target] = accesses.as_slice() {
                    // An interconnect target carries the port's own
                    // bits, without a value conversion (6.6.8).
                    if interconnect_ids.contains(&target.signal) && child_var.float.is_some() {
                        child_var.float
                    } else {
                        parent_variables[&target.signal].float
                    }
                } else {
                    None
                };
                if child_var.float.is_some() && accesses.len() != 1 {
                    return Err(ParserError::unsupported(
                        sv::SV_FRONTEND_TRACKING_ISSUE,
                        LoweringPhase::SimulatorParser,
                        "real output port concatenation",
                        formal.clone(),
                        None,
                    ));
                }
                let target_signed = if let [target] = accesses.as_slice() {
                    parent_variables[&target.signal].signed
                } else {
                    child_var.signed
                };
                let child_input = floating::convert(
                    arena,
                    child_input,
                    child_var.float,
                    target_float,
                    target_width,
                    if child_var.float.is_none() {
                        child_var.signed
                    } else {
                        target_signed
                    },
                    true,
                )
                .ok_or_else(|| {
                    ParserError::unsupported(
                        sv::SV_FRONTEND_TRACKING_ISSUE,
                        LoweringPhase::SimulatorParser,
                        "real output port conversion",
                        formal.clone(),
                        None,
                    )
                })?;
                let child_node =
                    connect_port_bits(arena, child_input, target_width, child_var.signed, inout)?;
                let mut child_lsb = target_width;
                for OutputLvalueAccess {
                    signal: parent_signal_id,
                    access,
                    is_2state,
                } in accesses
                {
                    let parent_var = &parent_variables[&parent_signal_id];
                    let part_width = access.msb - access.lsb + 1;
                    child_lsb -= part_width;
                    let child_expr = if child_lsb == 0 && part_width == target_width {
                        child_node
                    } else {
                        arena.alloc(SLTNode::Slice {
                            expr: child_node,
                            access: BitAccess::new(child_lsb, child_lsb + part_width - 1),
                        })?
                    };
                    let mut expr =
                        coerce_node_width(arena, child_expr, Some(part_width), child_var.signed)?;
                    if is_2state || !parent_var.is_4state {
                        expr = arena.alloc(SLTNode::Unary(UnaryOp::ToTwoState, expr))?;
                    }
                    let mut sources = HashSet::default();
                    sources.insert(VarAtomBase::new(child_ref(*child_port_id), 0, width - 1));
                    if let Some(controls) =
                        procedural_force_controls(parent_variables, parent_signal_id)
                    {
                        expr = force_select(
                            arena,
                            &mut sources,
                            controls,
                            access,
                            expr,
                            parent_var.is_4state && !is_2state,
                        )?;
                    }
                    if !child_var.signed
                        && child_var.float.is_none()
                        && target_float.is_none()
                        && child_lsb + part_width > width
                        && !inout
                        && sources.len() == 1
                    {
                        zero_extensions.push((paths.len(), width.saturating_sub(child_lsb)));
                    }
                    paths.push(LogicPath {
                        transparent_copy: true,
                        target: LogicPathTarget::Var(VarAtomBase::new(
                            parent_signal_id,
                            access.lsb,
                            access.msb,
                        )),
                        expr,
                        sources,
                        address_sources: HashSet::default(),
                        previous_sources: HashSet::default(),
                        local_inputs: Vec::new(),
                        order_before: HashSet::default(),
                        comb_capture_enable_sites: Vec::new(),
                        comb_capture_enable_always: false,
                        pre_lower_nodes: Vec::new(),
                    });
                    let Some(&sample) =
                        parent_signal_names.get(&strength_format::sample(&parent_var.path[0]))
                    else {
                        continue;
                    };
                    if strength_format::ports::variable_output(child, *child_port_id) {
                        strength_format::ports::drive_output(arena, paths, sample, four_state)?;
                    } else if let Some(&child_sample) =
                        child.signal_names.get(&strength_format::sample(&formal))
                        && (inout || child_lsb + part_width <= width)
                    {
                        let shared = part_width.min(width.saturating_sub(child_lsb));
                        if shared != 0 {
                            strength_format::ports::copy(
                                arena,
                                paths,
                                sample,
                                access.lsb,
                                child_ref(child_sample),
                                child_lsb,
                                shared,
                            )?;
                        }
                        if shared < part_width {
                            strength_format::ports::floating(
                                arena,
                                paths,
                                sample,
                                access.lsb + shared,
                                part_width - shared,
                            )?;
                        }
                    }
                }
            }
            VariableKind::Ref => {
                let Some(sv::ir::Expr::Ident(actual_name)) =
                    connection.and_then(|item| item.actual_expr.as_ref())
                else {
                    return Err(ParserError::illegal_context(
                        "systemverilog ref port",
                        format!(
                            "ref port `{formal}` requires a connected variable (IEEE 1800-2023 23.3.3.2)"
                        ),
                        None,
                    ));
                };
                let Some(&parent_var) = parent_signal_names.get(actual_name) else {
                    return Err(ParserError::illegal_context(
                        "systemverilog ref port",
                        format!("ref port `{formal}` bound to unknown variable `{actual_name}`"),
                        None,
                    ));
                };
                ref_port_bindings.push(RefPortBinding {
                    instance: instance_name.to_owned(),
                    index: instance_index,
                    child_port: *child_port_id,
                    parent_var,
                });
            }
            _ => {}
        }
    }

    Ok(())
}

/// Give a procedurally forced target that a force does not store into,
/// and that no continuous assignment or port connection of the module
/// drives, the driver `E ? V : 'z`: the target is an undriven net, which
/// takes the forced value while forced and is high impedance after the
/// release (IEEE 1800-2023 10.6.2).
fn add_forced_net_drivers(
    module: &mut SimModule,
    variables: &HashMap<SourceVarId, SvVariable>,
    source: &sv::ir::Module,
) -> Result<(), ParserError> {
    // A name of another instance's net denotes the net there, which its own
    // module drives.
    let hierarchical = |target: SourceVarId| {
        source.signals().iter().any(|signal| {
            signal.hierarchical().is_some() && signal.name() == variables[&target].path[0]
        })
    };
    let mut targets: Vec<_> = variables
        .values()
        .filter_map(|variable| variable.force_control)
        .filter(|slot| slot.procedural && slot.role == ForceSlotRole::Enable && !slot.stored)
        .map(|slot| slot.target)
        .filter(|&target| !hierarchical(target))
        .collect();
    targets.sort_by_key(|target| target.0);
    for target in targets {
        let Some((enabled, forced)) = procedural_force_controls(variables, target) else {
            continue;
        };
        let variable = &variables[&target];
        let width = variable.width;
        // The bits its drivers drive take the forced value through their
        // writes; each range of the others gets a driver of its own.
        let mut driven: Vec<BitAccess> = module
            .comb_blocks
            .iter()
            .filter_map(|path| path.target.var())
            .filter(|var| var.id == target)
            .map(|var| var.access)
            .collect();
        driven.sort_by_key(|access| access.lsb);
        let mut undriven = Vec::new();
        let mut next = 0;
        for access in driven {
            if access.lsb > next {
                undriven.push(BitAccess::new(next, access.lsb - 1));
            }
            next = next.max(access.msb + 1);
        }
        if next < width {
            undriven.push(BitAccess::new(next, width - 1));
        }
        for access in undriven {
            let part = access.msb - access.lsb + 1;
            let mask = if variable.is_4state {
                (BigUint::from(1u8) << part) - BigUint::from(1u8)
            } else {
                BigUint::default()
            };
            let arena = &mut module.arena;
            let high_impedance =
                arena.alloc(SLTNode::Constant(BigUint::default(), mask, part, false))?;
            let input = |arena: &mut SLTNodeArena<SourceVarId>, variable| {
                arena.alloc(SLTNode::Input {
                    variable,
                    signed: false,
                    index: Vec::new(),
                    access,
                })
            };
            let mask = input(arena, enabled)?;
            let replacement = input(arena, forced)?;
            let expr = super::masked::select_masked(
                arena,
                mask,
                replacement,
                high_impedance,
                part,
                variable.is_4state,
            )?;
            module.comb_blocks.push(LogicPath {
                transparent_copy: false,
                target: LogicPathTarget::Var(VarAtomBase::new(target, access.lsb, access.msb)),
                expr,
                sources: [
                    VarAtomBase::new(enabled, access.lsb, access.msb),
                    VarAtomBase::new(forced, access.lsb, access.msb),
                ]
                .into_iter()
                .collect(),
                address_sources: HashSet::default(),
                previous_sources: HashSet::default(),
                local_inputs: Vec::new(),
                order_before: HashSet::default(),
                comb_capture_enable_sites: Vec::new(),
                comb_capture_enable_always: false,
                pre_lower_nodes: Vec::new(),
            });
        }
    }
    Ok(())
}

/// The enable and value of a procedural force of variable `target`, if
/// one forces it (IEEE 1800-2023 10.6.2).
fn procedural_force_controls(
    variables: &HashMap<SourceVarId, SvVariable>,
    target: SourceVarId,
) -> Option<(SourceVarId, SourceVarId)> {
    let control = |role: ForceSlotRole| {
        variables.iter().find_map(|(&id, variable)| {
            variable
                .force_control
                .is_some_and(|slot| slot.procedural && slot.target == target && slot.role == role)
                .then_some(id)
        })
    };
    Some((
        control(ForceSlotRole::Enable)?,
        control(ForceSlotRole::Value)?,
    ))
}

/// `value`, written to bits `access` of a variable, or the forced value of
/// the variable while the force `controls` is on: a port connection is a
/// driver of the variable the force overrides, and drives it again when
/// the force is released.
fn force_select(
    arena: &mut SLTNodeArena<SourceVarId>,
    sources: &mut HashSet<VarAtomBase<SourceVarId>>,
    (enabled, forced): (SourceVarId, SourceVarId),
    access: BitAccess,
    value: NodeId,
    four_state: bool,
) -> Result<NodeId, ParserError> {
    let input = |arena: &mut SLTNodeArena<SourceVarId>, variable| {
        arena.alloc(SLTNode::Input {
            variable,
            signed: false,
            index: Vec::new(),
            access,
        })
    };
    let mask = input(arena, enabled)?;
    let replacement = input(arena, forced)?;
    for control in [enabled, forced] {
        sources.insert(VarAtomBase::new(control, access.lsb, access.msb));
    }
    Ok(super::masked::select_masked(
        arena,
        mask,
        replacement,
        value,
        access.msb - access.lsb + 1,
        four_state,
    )?)
}

/// The direction in which the connection of `port` carries its value. An
/// `inout` port carries the value of its net out of the child when the child
/// drives the net, and into it otherwise. `None` is an inout port that the
/// child's frontend does not describe.
pub(super) fn child_port_direction(
    child: &LoweredSvModule,
    port: &SvVariable,
) -> Option<VariableKind> {
    if port.kind != VariableKind::Inout {
        return Some(port.kind);
    }
    let name = port.path.join(".");
    child
        .source
        .ports()
        .iter()
        .any(|source| source.name() == name && source.direction() == sv::ir::PortDirection::Inout)
        .then(|| {
            if child.inout_driven_inside.contains(&name) {
                VariableKind::Output
            } else {
                VariableKind::Input
            }
        })
}

fn simple_output_lvalue_ident(expr: &sv::ir::Expr) -> Option<&str> {
    match expr {
        sv::ir::Expr::Ident(name) => Some(name),
        sv::ir::Expr::Resize { expr, .. } => simple_output_lvalue_ident(expr),
        _ => None,
    }
}

fn output_lvalue_access(
    expr: &sv::ir::Expr,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<(SourceVarId, BitAccess)> {
    match expr {
        sv::ir::Expr::Ident(name) => {
            let id = *name_to_id.get(name)?;
            let variable = variables.get(&id)?;
            Some((id, BitAccess::new(0, variable.width.checked_sub(1)?)))
        }
        sv::ir::Expr::Resize { expr, .. } => {
            output_lvalue_access(expr, variables, name_to_id, constants, parameter_types)
        }
        // A constant select of a constant select, as of a member of an
        // element of a packed array member (`s.regs[2].q`), selects bits of
        // the inner select's value: the analyzer gives its bounds as offsets
        // from bit 0 of that value, whatever the member's declared range.
        sv::ir::Expr::Select {
            expr: inner,
            msb,
            lsb,
            ..
        } if matches!(&**inner, sv::ir::Expr::Select { .. }) => {
            let (id, outer) =
                output_lvalue_access(inner, variables, name_to_id, constants, parameter_types)?;
            let msb = sv::typecheck::eval_const_expr_with_types(msb, constants, parameter_types)?;
            let lsb = sv::typecheck::eval_const_expr_with_types(lsb, constants, parameter_types)?;
            let (low, high) = (
                usize::try_from(msb.min(lsb)).ok()?,
                usize::try_from(msb.max(lsb)).ok()?,
            );
            let access = BitAccess::new(outer.lsb.checked_add(low)?, outer.lsb.checked_add(high)?);
            (access.msb <= outer.msb).then_some((id, access))
        }
        sv::ir::Expr::Select { expr, msb, lsb, .. } => {
            let sv::ir::Expr::Ident(name) = &**expr else {
                return None;
            };
            let id = *name_to_id.get(name)?;
            let variable = variables.get(&id)?;
            let msb = sv::typecheck::eval_const_expr_with_types(msb, constants, parameter_types)?;
            let lsb = sv::typecheck::eval_const_expr_with_types(lsb, constants, parameter_types)?;
            let (msb, lsb) = packed_expr_select_offsets(expr, msb, lsb, variables, name_to_id)?;
            let access = BitAccess::new(msb.min(lsb), msb.max(lsb));
            (access.msb < variable.width).then_some((id, access))
        }
        _ => None,
    }
}

pub(super) struct OutputLvalueAccess {
    pub(super) signal: SourceVarId,
    pub(super) access: BitAccess,
    is_2state: bool,
}

pub(super) fn output_lvalue_accesses(
    expr: &sv::ir::Expr,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<Vec<OutputLvalueAccess>> {
    map_output_lvalues(expr, |part, is_2state| {
        let (signal, access) =
            output_lvalue_access(part, variables, name_to_id, constants, parameter_types)?;
        Some(OutputLvalueAccess {
            signal,
            access,
            is_2state,
        })
    })
}

/// Split the output actual in declaration order. A bit member carries a
/// read conversion in the analyzed expression. Apply that conversion to
/// the incoming value of just this part, even in a four-state structure.
pub(super) fn map_output_lvalues<T>(
    expr: &sv::ir::Expr,
    mut part: impl FnMut(&sv::ir::Expr, bool) -> Option<T>,
) -> Option<Vec<T>> {
    fn collect<T>(
        expr: &sv::ir::Expr,
        two_state: bool,
        reversed: Option<&sv::ir::Stream>,
        part: &mut impl FnMut(&sv::ir::Expr, bool) -> Option<T>,
        out: &mut Vec<T>,
    ) -> Option<()> {
        use sv::ir::{ConstExpr, Expr, UnaryOp};
        if let Some((stream, selected)) = ff::reversed_slice(expr) {
            return collect(selected, two_state, Some(stream), part, out);
        }
        match (expr, reversed) {
            (Expr::Concat(parts), None) if !parts.is_empty() => {
                for member in parts {
                    collect(member, two_state, None, part, out)?;
                }
            }
            (Expr::Resize { expr, .. }, _) => collect(expr, two_state, reversed, part, out)?,
            (
                Expr::Unary {
                    op: UnaryOp::ToTwoState,
                    expr,
                },
                _,
            ) => collect(expr, true, reversed, part, out)?,
            // A child drives a reversed slice from the low end of the
            // selected storage, one whole element per part. Preserve the
            // original select so its offset still applies to every part.
            (Expr::Select { .. }, Some(stream)) => {
                let step = stream.slice?;
                for low in (0..stream.width()).step_by(step) {
                    let target = Expr::Select {
                        expr: Box::new(expr.clone()),
                        msb: ConstExpr::Literal((low + step - 1).to_string()),
                        lsb: ConstExpr::Literal(low.to_string()),
                        signed: false,
                    };
                    out.push(part(&target, two_state)?);
                }
            }
            _ => out.push(part(expr, two_state)?),
        }
        Some(())
    }
    let mut out = Vec::new();
    collect(expr, false, None, &mut part, &mut out)?;
    Some(out)
}

fn alias_group_multi_store_candidates<A>(
    unit: &celox_sir::ExecutionUnit<A>,
    alias_groups: &[HashSet<SourceVarId>],
    key: impl Fn(&A) -> Option<SourceVarId>,
) -> Vec<SourceVarId> {
    let mut result = Vec::new();
    for group in alias_groups {
        let mut ids: HashSet<SourceVarId> = HashSet::default();
        for block in unit.blocks.values() {
            for instruction in &block.instructions {
                if let Some(id) = celox_frontend_core::watch::write_destination(instruction)
                    .and_then(&key)
                    .filter(|id| group.contains(id))
                {
                    ids.insert(id);
                }
            }
        }
        if ids.len() > 1
            && !celox_frontend_core::watch::multi_write_candidates(unit, |instruction| {
                celox_frontend_core::watch::write_destination(instruction)
                    .and_then(&key)
                    .filter(|id| group.contains(id))
                    .map(|_| ())
            })
            .is_empty()
        {
            result.extend(ids);
        }
    }
    result
}
