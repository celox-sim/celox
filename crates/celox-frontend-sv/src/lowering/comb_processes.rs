//! Lowering of the combinational processes of a module.

use super::*;

/// A continuous port or event expression. An output that updates one
/// row of a stored array reads a hidden buffer driven by the child.
/// Hidden variables do not contribute to ordinary implicit sensitivity.
pub(super) struct PortAssignment {
    pub target: SourceVarId,
    pub body: Vec<sv::ir::Stmt>,
    pub rows: Vec<((i128, i128), VarAtomBase<SourceVarId>)>,
}

impl PortAssignment {
    pub fn new(target: SourceVarId, body: Vec<sv::ir::Stmt>) -> Self {
        Self {
            target,
            body,
            rows: Vec::new(),
        }
    }

    fn reads(&self, pm: &procedural::ProcModule<'_>) -> HashSet<VarAtomBase<SourceVarId>> {
        let mut reads = pm.implicit_reads(&self.body, true);
        reads.extend(self.rows.iter().map(|&(_, buffer)| buffer));
        reads
    }
}

/// The scheduler needs one definition of the array handle. Append pure
/// copies reachable from a child-driven row in dataflow order, regardless
/// of declaration order. Other procedures keep their own sensitivity.
fn join_row_copies(
    module: &sv::ir::Module,
    pm: &procedural::ProcModule<'_>,
    assignments: &mut [PortAssignment],
    eligible: impl Fn(usize) -> bool,
) -> HashSet<usize> {
    use sv::ir::{CombProcessKind, Stmt};
    let mut joined = HashSet::default();
    if !assignments.iter().any(|a| !a.rows.is_empty()) {
        return joined;
    }
    let mut copies = HashMap::default();
    for (index, process) in module.comb_processes().iter().enumerate() {
        if let [Stmt::Eval(expr)] = process.body()
            && matches!(
                process.kind(),
                CombProcessKind::AlwaysComb | CombProcessKind::ContinuousAssign
            )
            && eligible(index)
            && condition_is_active(process.condition(), pm.constants, pm.parameter_types)
            && let Some((dst, source)) =
                record_row_assignment(module, expr, pm.constants, pm.parameter_types)
            && let Some(src) = output_record_row(module, source, pm.constants, pm.parameter_types)
            && src.name == dst.name
            && let Some(id) = pm.id(dst.name)
        {
            copies
                .entry((id, src.range))
                .or_insert_with(Vec::new)
                .push((index, dst.range));
        }
    }
    for assignment in assignments {
        let mut ready: Vec<_> = assignment.rows.iter().map(|&(range, _)| range).collect();
        let mut next = 0;
        while let Some(&range) = ready.get(next) {
            next += 1;
            let Some(users) = copies.remove(&(assignment.target, range)) else {
                continue;
            };
            for (index, dst) in users {
                // Leave conflicts to the ordinary driver diagnostics.
                if ready
                    .iter()
                    .any(|&other| net_driver_ranges_overlap(Some(other), Some(dst)))
                {
                    continue;
                }
                assignment
                    .body
                    .extend_from_slice(module.comb_processes()[index].body());
                joined.insert(index);
                ready.push(dst);
            }
        }
    }
    joined
}

pub(super) fn lower_comb_processes(
    mut arena: SLTNodeArena<SourceVarId>,
    module: &sv::ir::Module,
    tables: &procedural::ModuleTables,
    owner: ModuleId,
    port_drivers: &PortDrivers,
    port_assignments: &mut [PortAssignment],
    variables: &mut HashMap<SourceVarId, SvVariable>,
    name_to_id: &mut VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
    four_state: bool,
    allow_inferred_latches: bool,
    runtime_errors: &mut HashMap<i64, RuntimeErrorInfo<SourceVarId>>,
    extern_functions: &mut Vec<ExternFunction>,
    warnings: &mut Vec<crate::warning::PendingWarning>,
    waits: bool,
    watch_seeds: Option<&HashSet<SourceVarId>>,
    gated_waits: bool,
    same_instance_aliased: &HashSet<String>,
    same_instance_alias_partitions: &[Vec<Vec<String>>],
    assignment_origins: &mut HashMap<usize, usize>,
    calls: Option<&mut recursion::CallGraph>,
    mut guards: Option<&mut Vec<staging::CombGuard>>,
) -> Result<
    (
        Vec<LogicPath<SourceVarId>>,
        SLTNodeArena<SourceVarId>,
        Vec<SourceVarId>,
        Vec<InitialStateValue<SourceVarId>>,
        Vec<CombObserver<SourceVarId>>,
        Vec<RuntimeEventSite>,
        Vec<CombAlternative>,
    ),
    sv::AnalyzerError,
> {
    let mut comb_blocks = Vec::new();
    let mut after_initials_targets: Vec<VarAtomBase<SourceVarId>> = Vec::new();
    let mut alternatives = Vec::new();
    let mut observers = Vec::new();
    let mut sites = Vec::new();
    let mut pm = procedural::ProcModule::new(
        module,
        tables,
        variables,
        name_to_id,
        constants,
        parameter_types,
        four_state,
        warnings,
    );
    pm.calls = calls;
    pm.runtime.errors = std::mem::take(runtime_errors);
    pm.externs.functions = std::mem::take(extern_functions);
    let random_seeds = process_random_seeds(module);
    let redundant = redundant_net_drivers(module);
    let hierarchical_nets: HashSet<_> = module
        .signals()
        .iter()
        .filter(|signal| signal.is_net() && signal.hierarchical().is_some())
        .filter_map(|signal| pm.id(signal.name()))
        .collect();
    let watchable =
        watch_seeds.map(|seeds| watchable_variables(&pm, module, port_assignments, seeds));
    // In two-state mode an `always @*` runs once at time zero like an
    // `always_comb` (#2021), and its sensitivity is its implicit reads. In
    // four-state mode it waits for its first source event (IEEE 1800-2023
    // 9.2.2.2), so a pure, latch-free `always @*` lowers its outputs as
    // fine-grained symbolic paths gated by a sticky 1-bit `comb_fired` latch
    // that flips 0 -> 1 on the first sensitivity change from declaration state.
    let build_drivers = || ModuleDrivers::new(module, constants, parameter_types);
    let mut drivers = None;
    let symbolic_star = |index, process: &sv::ir::CombProcess, drivers: &mut Option<_>| {
        if process.kind() != sv::ir::CombProcessKind::AlwaysStar {
            return false;
        }
        let drivers = drivers.get_or_insert_with(build_drivers);
        let mut names = HashSet::default();
        procedural::written_names_with_calls(module, process.body(), &mut names);
        // Another process or a continuous assignment may drive other bits of
        // the same variable, as of any symbolic definition. A variable an
        // `initial` block or declaration initializer writes keeps the guarded
        // unit: its time-zero run changes that value, which observers and
        // waiting processes see as a change.
        names.iter().all(|name| {
            drivers.writes.get(name.as_str()).is_none_or(|writes| {
                if writes.iter().any(|write| write.initial.is_some()) {
                    return false;
                }
                let bits = |write: &DriverWrite| write.range.or(write.element);
                let (own, others): (Vec<_>, Vec<_>) =
                    writes.iter().partition(|write| write.local == Some(index));
                others.iter().all(|other| {
                    (other.local.is_none() && other.continuous.is_none())
                        || own
                            .iter()
                            .all(|mine| !net_driver_ranges_overlap(bits(mine), bits(other)))
                })
            })
        })
    };
    // The nets that several continuous assignments drive on common bits get
    // one definition, the resolution of their drivers.
    let observing = pm
        .name_to_id
        .keys()
        .any(|name| strength_format::is_sample(name));
    let resolved_nets =
        if observing || continuous_targets_repeat(module) || high_impedance_drivers(module) {
            net_resolution::ResolvedNets::of(
                module,
                drivers.get_or_insert_with(build_drivers),
                four_state,
                |name| observing && pm.id(&strength_format::sample(name)).is_some(),
            )
        } else {
            net_resolution::ResolvedNets::default()
        };
    let resolved_ids: HashMap<SourceVarId, &str> = resolved_nets
        .names()
        .filter_map(|name| Some((pm.id(name)?, name)))
        .collect();
    let mut net_drivers: HashMap<SourceVarId, Vec<(LogicPath<SourceVarId>, net_strength::Drive)>> =
        HashMap::default();
    let driver_error = |process: &sv::ir::CombProcess| {
        let mut names = HashSet::default();
        procedural::written_names_with_calls(module, process.body(), &mut names);
        let mut names: Vec<_> = names
            .into_iter()
            .filter(|name| resolved_nets.net(name).is_some())
            .collect();
        names.sort_unstable();
        net_resolution::multiple_drivers(names.first().map_or("", |name| name.as_str()))
    };
    let joined = join_row_copies(module, &pm, port_assignments, |index| {
        !redundant.contains(&index) && !resolved_nets.drives(index)
    });
    for (index, process) in module.comb_processes().iter().enumerate() {
        if redundant.contains(&index) {
            continue;
        }
        if let Some(condition) = process.condition() {
            let condition =
                sv::typecheck::eval_const_expr_with_types(condition, constants, parameter_types)
                    .ok_or_else(|| {
                        sv::AnalyzerError::Unsupported(
                            "unknown conditional-generate condition".to_string(),
                        )
                    })?;
            if condition == 0 {
                continue;
            }
        }
        let net_driver = resolved_nets.drives(index);
        if joined.contains(&index) {
            continue;
        }
        pm.call_unit();
        // A wildcard control waits for its first source event even when
        // every output is assigned. A symbolic combinational definition
        // would instead execute during the initial fixed-point evaluation.
        // It also follows every variable its statement reads, while an
        // `always @*` is sensitive only to the arguments of the functions it
        // calls, not to what their bodies read (IEEE 1800-2023 9.2.2.2.2):
        // one whose callees read more keeps the guarded unit.
        let symbolic_star = symbolic_star(index, process, &mut drivers)
            && !pm.callees_read_beyond_wildcard(process);
        if (process.kind() == sv::ir::CombProcessKind::AlwaysStar && !symbolic_star)
            || pm.reads_simulation_state(process.body())
            // A memory file is read when the task executes.
            || pm.loads_memory_file(process.body())
            // The symbolic form would expand every call.
            || pm.calls_out_of_line(process.body())
            || (process.kind() != sv::ir::CombProcessKind::ContinuousAssign
                && pm.calls_task(process.body()))
            || (process.kind() != sv::ir::CombProcessKind::ContinuousAssign
                && !same_instance_aliased.is_empty()
                && {
                    let mut written = HashSet::default();
                    procedural::written_names_with_calls(module, process.body(), &mut written);
                    written.iter().any(|name| same_instance_aliased.contains(name))
                })
        {
            if net_driver {
                // Observing a single ordinary output does not require its
                // driver to be symbolic. The port completion pass can derive
                // its default strength from the guarded assignment's value.
                let mut names = HashSet::default();
                procedural::written_names_with_calls(module, process.body(), &mut names);
                let drivers = drivers.get_or_insert_with(build_drivers);
                if process.has_drive_strength()
                    || process.is_three_state_gate()
                    || names.iter().any(|name| {
                        resolved_nets.net(name).is_some()
                            && (drivers.continuous(name).len() != 1
                                || pm.id(name).is_some_and(|id| {
                                    port_drivers.shared.contains_key(&(owner, id))
                                }))
                    })
                {
                    return Err(driver_error(process));
                }
            }
            pm.runtime.event_sites = std::mem::take(&mut sites);
            let reads = pm.comb_reads(process);
            comb_blocks.extend(
                ff::Ff::new(&mut pm, random_seeds[&(2, index)])
                    .with_alias_partitions(same_instance_alias_partitions)
                    .lower_comb_process(
                        process.body(),
                        reads,
                        process.kind(),
                        allow_inferred_latches,
                        process.site(),
                        &[],
                        &mut arena,
                        guards
                            .as_deref_mut()
                            .map(|list| (process.process_id(), list)),
                    )
                    .map_err(|error| error.with_location(process.site().cloned()))?,
            );
            sites = std::mem::take(&mut pm.runtime.event_sites);
            continue;
        }
        // A process that latches falls back to Ff below.
        let star_checkpoint = (four_state && symbolic_star).then(|| pm.checkpoint());
        let star_reads = (four_state && symbolic_star).then(|| pm.comb_reads(process));
        pm.attempt_calls();
        let mut comb = comb::Comb::new(&mut pm, &mut arena);
        comb.events.site_base = sites.len() as u32;
        comb.continuous = process.kind() == sv::ir::CombProcessKind::ContinuousAssign;
        // A latch whose bits keep their value, and are not computed from
        // it, is defined bit by bit as any other logic: each output depends
        // on what it reads, and not on the other outputs' reads.
        comb.hold_latches = !comb.continuous
            && (allow_inferred_latches
                || matches!(
                    process.kind(),
                    sv::ir::CombProcessKind::AlwaysLatch | sv::ir::CombProcessKind::AlwaysStar
                ));
        let body = resolved_nets
            .one_driver(index)
            .map_or(process.body(), std::slice::from_ref);
        let mut lowered = comb.lower_process(body);
        if lowered.is_ok() && comb.held && process.kind() == sv::ir::CombProcessKind::AlwaysComb {
            comb.m
                .warn(crate::FrontendWarningKind::InferredLatch, process.site());
        }
        if four_state
            && symbolic_star
            && let Ok(ref paths) = lowered
            && !can_symbolize_four_state_star(
                comb.m,
                comb.held,
                comb.events.observers.is_empty(),
                comb.events.sites.is_empty(),
                paths,
                star_reads.as_ref().expect("wildcard reads"),
                comb.arena,
            )
        {
            lowered = Err(procedural::unsupported(
                "four-state wildcard requires guarded process",
            ));
        }
        // The guarded unit accepts whatever the symbolic form refuses of an
        // `always @*`, as it did before the symbolic attempt, and runs a
        // loop whose condition the symbolic form cannot bound, as in
        // `for (i = W - 2; done == 0; i = i - 1)`: the process executes its
        // statements, so the loop ends as the values make it end.
        let runtime_loop = matches!(
            &lowered,
            Err(sv::AnalyzerError::Unsupported(reason)) if reason == comb::RUNTIME_LOOP_CONDITION
        );
        let fallback = (symbolic_star && lowered.is_err())
            || runtime_loop
            || matches!(
                &lowered,
                Err(sv::AnalyzerError::Unsupported(reason))
                    if reason.starts_with("latch inference inside always_comb")
                        && process.kind() != sv::ir::CombProcessKind::ContinuousAssign
                        && (allow_inferred_latches
                            || matches!(
                                process.kind(),
                                sv::ir::CombProcessKind::AlwaysLatch
                                    | sv::ir::CombProcessKind::AlwaysStar
                            ))
            );
        comb.m.end_attempt_calls(!fallback);
        if fallback && let Some(checkpoint) = star_checkpoint {
            comb.m.rollback(checkpoint);
        }
        if net_driver {
            // A driver of a resolved net contributes its value to the net's
            // one definition instead of defining the bits itself.
            let paths = lowered.map_err(|_| driver_error(process))?;
            if !comb.events.observers.is_empty() || !comb.events.sites.is_empty() {
                return Err(driver_error(process));
            }
            let mut strength = process
                .drive_strength()
                .unwrap_or(sv::ir::DriveStrength::STRONG);
            let passed = comb.passed_strength(process)?;
            if passed.is_none()
                && let Some(zero) = resolved_nets.zero_driver(index)
            {
                let zero_paths = comb
                    .lower_process(std::slice::from_ref(zero))
                    .map_err(|_| driver_error(process))?;
                for path in zero_paths {
                    let Some(target) = path.target.var() else {
                        return Err(driver_error(process));
                    };
                    if !resolved_ids.contains_key(&target.id) || !net_resolution::joinable(&path) {
                        return Err(driver_error(process));
                    }
                    net_drivers.entry(target.id).or_default().push((
                        path,
                        net_strength::Drive::Fixed(sv::ir::DriveStrength { one: 0, ..strength }),
                    ));
                }
                strength.zero = 0;
            }
            drop(comb);
            for path in paths {
                let target = match &path.target {
                    LogicPathTarget::Var(target) => Some(target.id),
                    _ => None,
                };
                let net = target.filter(|id| resolved_ids.contains_key(id));
                match net {
                    Some(id) if net_resolution::joinable(&path) => {
                        let mut path = path;
                        let drive = if let Some((node, sources)) = &passed {
                            path.sources.extend(sources.iter().copied());
                            net_strength::Drive::Passed {
                                node: *node,
                                offset: 0,
                            }
                        } else {
                            net_strength::Drive::Fixed(strength)
                        };
                        net_drivers.entry(id).or_default().push((path, drive))
                    }
                    Some(_) => return Err(driver_error(process)),
                    None => {
                        if target.is_some_and(|id| hierarchical_nets.contains(&id)) {
                            assignment_origins.insert(comb_blocks.len(), index);
                        }
                        comb_blocks.push(path);
                    }
                }
            }
            continue;
        }
        let after_initials = matches!(
            process.kind(),
            sv::ir::CombProcessKind::AlwaysComb | sv::ir::CombProcessKind::AlwaysLatch
        ) || (process.kind() == sv::ir::CombProcessKind::AlwaysStar
            && !four_state);
        match lowered {
            // In a design with a wait, a variable the process stores twice
            // may be watched, so it also gets its imperative alternative.
            // A process with runtime events keeps only its symbolic form.
            Ok(mut paths)
                if waits
                    && (process.kind() == sv::ir::CombProcessKind::AlwaysComb || symbolic_star)
                    && comb.events.observers.is_empty()
                    && comb.events.sites.is_empty() =>
            {
                drop(comb);
                let mut targets: Vec<_> = paths
                    .iter()
                    .filter_map(|path| match &path.target {
                        LogicPathTarget::Var(target) => Some(*target),
                        _ => None,
                    })
                    .collect();
                targets.sort_unstable();
                targets.dedup();
                let symbolic_gate = if four_state && symbolic_star {
                    let (gate_id, gate_path) = gate_four_state_symbolic_star(
                        &mut pm,
                        process.process_id(),
                        star_reads.as_ref().expect("wildcard reads"),
                        &targets,
                        &mut paths,
                        &mut arena,
                        guards.as_deref_mut(),
                    )?;
                    comb_blocks.push(gate_path);
                    Some(gate_id)
                } else {
                    None
                };
                if after_initials {
                    after_initials_targets.extend(targets.iter().copied());
                }
                comb_blocks.extend(paths);
                if let Some(watchable) = &watchable
                    && targets
                        .iter()
                        .map(|target| target.id)
                        .chain(pm.written_variables(process.body()))
                        .all(|id| !watchable.contains(&id))
                {
                    continue;
                }
                if let Some((paths, alternative)) = lower_comb_alternative(
                    &mut pm,
                    process,
                    random_seeds[&(2, index)],
                    targets,
                    symbolic_gate,
                    gated_waits,
                    &mut arena,
                    guards.as_deref_mut(),
                ) {
                    comb_blocks.extend(paths);
                    alternatives.push(alternative);
                }
                continue;
            }
            Ok(mut paths) => {
                if four_state && symbolic_star {
                    drop(comb);
                    let mut targets: Vec<_> = paths
                        .iter()
                        .filter_map(|path| match &path.target {
                            LogicPathTarget::Var(target) => Some(*target),
                            _ => None,
                        })
                        .collect();
                    targets.sort_unstable();
                    targets.dedup();
                    let (_, gate_path) = gate_four_state_symbolic_star(
                        &mut pm,
                        process.process_id(),
                        star_reads.as_ref().expect("wildcard reads"),
                        &targets,
                        &mut paths,
                        &mut arena,
                        guards.as_deref_mut(),
                    )?;
                    comb_blocks.push(gate_path);
                    if !hierarchical_nets.is_empty() {
                        for (offset, path) in paths.iter().enumerate() {
                            if path
                                .target
                                .var()
                                .is_some_and(|a| hierarchical_nets.contains(&a.id))
                            {
                                assignment_origins.insert(comb_blocks.len() + offset, index);
                            }
                        }
                    }
                    comb_blocks.extend(paths);
                    continue;
                }
                if after_initials {
                    after_initials_targets.extend(paths.iter().filter_map(
                        |path| match &path.target {
                            LogicPathTarget::Var(target) => Some(*target),
                            _ => None,
                        },
                    ));
                }
                if !hierarchical_nets.is_empty() {
                    for (offset, path) in paths.iter().enumerate() {
                        if path
                            .target
                            .var()
                            .is_some_and(|a| hierarchical_nets.contains(&a.id))
                        {
                            assignment_origins.insert(comb_blocks.len() + offset, index);
                        }
                    }
                }
                comb_blocks.extend(paths);
            }
            // A continuous assignment is evaluated again when its own
            // target changes (IEEE 1800-2023 10.3.2), which a guarded unit,
            // scheduled after what it reads other than what it writes, does
            // not do. As in the symbolic form, one that reads the bits of its
            // target, also in the functions it calls, is refused; other bits
            // of the target variable, as in `assign y[3:0] = f(y[7:4]);`,
            // are read like any other variable.
            Err(_)
                if runtime_loop
                    && process.kind() == sv::ir::CombProcessKind::ContinuousAssign
                    && {
                        // The reads by longest static prefixes (9.2.2.2.1),
                        // so a constant select reads only its bits.
                        let target = comb.continuous_target_bits(process.body());
                        let written = comb.m.written_variables(process.body());
                        comb.m
                            .implicit_reads(process.body(), true)
                            .iter()
                            .any(|read| match &target {
                                // A variable of the target: the bits it writes.
                                Some(bits) if bits.iter().any(|(id, _)| *id == read.id) => {
                                    bits.iter().any(|(id, access)| {
                                        *id == read.id && read.access.overlaps(access)
                                    })
                                }
                                _ => written.contains(&read.id),
                            })
                    } =>
            {
                return Err(sv::AnalyzerError::Unsupported(
                    "continuous assignment that reads its own target through a loop whose \
                     condition depends on values"
                        .into(),
                ));
            }
            Err(_) if fallback => {
                // A retained output is procedural state. The guarded unit
                // executes once per implicit-sensitivity change, without
                // interpreting held values as a combinational feedback loop.
                drop(comb);
                pm.runtime.event_sites = std::mem::take(&mut sites);
                let reads = pm.comb_reads(process);
                comb_blocks.extend(
                    ff::Ff::new(&mut pm, random_seeds[&(2, index)])
                        .with_alias_partitions(same_instance_alias_partitions)
                        .lower_comb_process(
                            process.body(),
                            reads,
                            process.kind(),
                            allow_inferred_latches,
                            process.site(),
                            &[],
                            &mut arena,
                            guards
                                .as_deref_mut()
                                .map(|list| (process.process_id(), list)),
                        )?,
                );
                sites = std::mem::take(&mut pm.runtime.event_sites);
                continue;
            }
            Err(error) => return Err(error.with_location(process.site().cloned())),
        }
        if comb.events.observers.iter().any(|observer| {
            observer
                .sensitivity
                .iter()
                .any(|atom| !comb.m.var(atom.id).array_dims.is_empty())
        }) {
            // Symbolic array reads may conservatively depend on every element.
            // Process activation follows the syntactic static selection instead.
            let reads = comb.m.comb_reads(process);
            for observer in &mut comb.events.observers {
                observer.sensitivity = observer
                    .sensitivity
                    .iter()
                    .flat_map(|atom| {
                        if comb.m.var(atom.id).array_dims.is_empty() {
                            return vec![*atom];
                        }
                        let selected: Vec<_> = reads
                            .iter()
                            .filter(|read| read.id == atom.id && read.access.overlaps(&atom.access))
                            .map(|read| {
                                VarAtomBase::new(
                                    atom.id,
                                    read.access.lsb.max(atom.access.lsb),
                                    read.access.msb.min(atom.access.msb),
                                )
                            })
                            .collect();
                        if selected.is_empty() {
                            vec![*atom]
                        } else {
                            selected
                        }
                    })
                    .collect();
            }
        }
        // The sites of one process activate together. Every change of a
        // source schedules the process (IEEE 1800-2023 4.3), also one that a
        // later write of the same time slot undoes, so each sensitivity atom
        // counts its occurrences.
        let base = sites.len() as u32;
        let mut counters: Vec<(VarAtomBase<SourceVarId>, SourceVarId)> = Vec::new();
        for mut observer in std::mem::take(&mut comb.events.observers) {
            observer.activation_group = base;
            for atom in &observer.sensitivity {
                if !counters.iter().any(|(counted, _)| counted == atom) {
                    let (counter, _) = comb.m.temp(
                        "comb_occurrences",
                        celox_design::EVENT_COUNTER_WIDTH,
                        false,
                        false,
                    );
                    counters.push((*atom, counter));
                }
            }
            observer.sensitivity_counters = observer
                .sensitivity
                .iter()
                .map(|atom| {
                    *counters
                        .iter()
                        .find(|(counted, _)| counted == atom)
                        .expect("a counter for every sensitivity atom")
                })
                .collect();
            // A deferred action waits in the queue of its process.
            if let Some(celox_design::DeferredSite::Action { queue, .. }) =
                &mut comb.events.sites[(observer.site_id - base) as usize].deferred
            {
                *queue = base;
            }
            observers.push(observer);
        }
        sites.append(&mut comb.events.sites);
    }
    let mut resolved_ids: Vec<_> = resolved_ids.into_iter().collect();
    resolved_ids.sort_unstable_by_key(|(_, name)| *name);
    for (id, name) in resolved_ids {
        let Some(drivers) = net_drivers.remove(&id) else {
            continue;
        };
        let resolution = resolved_nets.net(name).expect("a resolved net");
        let (drivers, strengths): (Vec<_>, Vec<_>) = drivers.into_iter().unzip();
        comb_blocks.extend(net_resolution::join(
            &mut arena,
            id,
            resolution,
            drivers,
            resolved_nets
                .by_strength(name)
                .then_some(strengths.as_slice()),
            four_state,
            !pm.var(id).is_4state,
            if observing {
                pm.id(&strength_format::sample(name))
            } else {
                None
            }
            .map(|strength| net_resolution::Observed {
                strength,
                width: pm.var(id).width,
                ports: port_drivers
                    .disjoint
                    .get(&(owner, id))
                    .map_or(&[][..], Vec::as_slice),
            }),
            &[],
        )?);
    }
    for assignment in port_assignments.iter() {
        let PortAssignment { target, body, .. } = assignment;
        pm.call_unit();
        pm.runtime.event_sites = std::mem::take(&mut sites);
        let mut reads = assignment.reads(&pm);
        // The continuous expressions of event controls can refer directly
        // to a static task formal. It is hidden from implicit sensitivity
        // but a copy-in from another caller must refresh the event (9.4.2).
        if let [sv::ir::Stmt::Assign { rhs, .. }] = body.as_slice() {
            let mut names = HashSet::default();
            procedural::expr_idents(rhs, &mut names);
            for name in names {
                if let Some(id) = pm.id(&name)
                    && pm.is_hidden(id)
                    && pm.is_static_storage(id)
                {
                    reads.insert(VarAtomBase::new(id, 0, pm.var(id).width - 1));
                }
            }
        }
        comb_blocks.extend(ff::Ff::new(&mut pm, 0).lower_comb_process(
            body,
            reads,
            sv::ir::CombProcessKind::ContinuousAssign,
            false,
            None,
            &[*target],
            &mut arena,
            // The synthetic port buffer has no transferred value. Rebuild it.
            None,
        )?);
        sites = std::mem::take(&mut pm.runtime.event_sites);
    }
    if !after_initials_targets.is_empty() {
        after_initials_targets.sort_unstable();
        after_initials_targets.dedup();
        let (marker, _) = pm.temp("comb_after_initials", 1, false, false);
        let marker_atom = VarAtomBase::new(marker, 0, 0);
        let marker_expr = arena
            .alloc(SLTNode::Input {
                variable: marker,
                signed: false,
                index: Vec::new(),
                access: BitAccess::new(0, 0),
            })
            .map_err(procedural::slt_error)?;
        let mut b = SIRBuilder::<SourceVarId>::new();
        b.seal_block(SIRTerminator::Return);
        let (blocks, register_map, _) = b.drain();
        let unit = ExecutionUnit {
            entry_block_id: BlockId(0),
            blocks,
            register_map,
        };
        comb_blocks.push(LogicPath {
            transparent_copy: false,
            target: LogicPathTarget::Process {
                process: marker,
                after_initials: true,
                sensitivity_counters: Vec::new(),
                written_excluded_inputs: after_initials_targets
                    .into_iter()
                    .map(|target| (target, marker))
                    .collect(),
                startup: None,
                target: marker_atom,
                unit: Box::new(unit),
            },
            sources: HashSet::default(),
            previous_sources: HashSet::default(),
            address_sources: HashSet::default(),
            local_inputs: Vec::new(),
            order_before: HashSet::default(),
            comb_capture_enable_sites: Vec::new(),
            comb_capture_enable_always: false,
            pre_lower_nodes: Vec::new(),
            expr: marker_expr,
        });
    }
    *runtime_errors = std::mem::take(&mut pm.runtime.errors);
    *extern_functions = std::mem::take(&mut pm.externs.functions);
    let created = std::mem::take(&mut pm.created);
    let initial_strings = std::mem::take(&mut pm.initial_strings);
    Ok((
        comb_blocks,
        arena,
        created,
        initial_strings,
        observers,
        sites,
        alternatives,
    ))
}

/// `seeds` and every variable a combinational process or a port assignment
/// connects to them, in either direction. Clock-domain unification aliases
/// only whole-variable copies, but any variable a process writes and any it
/// writes or reads join one group, at any width and through any expression.
fn watchable_variables(
    pm: &procedural::ProcModule<'_>,
    module: &sv::ir::Module,
    port_assignments: &[PortAssignment],
    seeds: &HashSet<SourceVarId>,
) -> HashSet<SourceVarId> {
    let mut groups: Vec<Vec<SourceVarId>> = Vec::new();
    let mut group = |writes: HashSet<SourceVarId>, reads: HashSet<VarAtomBase<SourceVarId>>| {
        if !writes.is_empty() {
            groups.push(
                writes
                    .into_iter()
                    .chain(reads.iter().map(|read| read.id))
                    .collect(),
            );
        }
    };
    for process in module.comb_processes() {
        let mut reads = pm.implicit_reads(process.body(), true);
        reads.extend(pm.implicit_reads(process.sensitivity_body(), true));
        group(pm.written_variables(process.body()), reads);
    }
    for assignment in port_assignments {
        let PortAssignment { target, body, .. } = assignment;
        let mut writes = pm.written_variables(body);
        writes.insert(*target);
        group(writes, assignment.reads(pm));
    }
    let mut watchable = seeds.clone();
    loop {
        let before = groups.len();
        groups.retain(|group| {
            if !group.iter().any(|id| watchable.contains(id)) {
                return true;
            }
            watchable.extend(group.iter().copied());
            false
        });
        if groups.len() == before {
            return watchable;
        }
    }
}

/// The imperative unit of an `always_comb` process lowered symbolically to
/// `targets`, and its [`CombAlternative`]. Keep even single-store alternatives:
/// assembly resolves cross-module gated wait dependencies only after lowering.
/// It chooses imperative execution only when those global dependencies or
/// occurrence counters require preserving procedural order.
fn lower_comb_alternative(
    pm: &mut procedural::ProcModule<'_>,
    process: &sv::ir::CombProcess,
    random_seed: u32,
    targets: Vec<VarAtomBase<SourceVarId>>,
    symbolic_gate: Option<SourceVarId>,
    gated_waits: bool,
    arena: &mut SLTNodeArena<SourceVarId>,
    mut guards: Option<&mut Vec<staging::CombGuard>>,
) -> Option<(Vec<LogicPath<SourceVarId>>, CombAlternative)> {
    let previous = guards.as_ref().map_or(0, |v| v.len());
    let checkpoint = pm.checkpoint();
    pm.attempt_calls();
    let mut scratch = SLTNodeArena::new();
    let reads = pm.comb_reads(process);
    let lowered = ff::Ff::new(pm, random_seed)
        .without_input_occurrences()
        .lower_comb_process(
            process.body(),
            reads,
            process.kind(),
            false,
            process.site(),
            &[],
            &mut scratch,
            guards
                .as_deref_mut()
                .map(|list| (process.process_id(), list)),
        );
    let alternative = match lowered {
        Ok(paths) if pm.runtime.event_sites.len() == checkpoint.runtime_event_sites() => paths
            .first()
            .and_then(|path| match &path.target {
                LogicPathTarget::Process { process, unit, .. } => Some((*process, unit)),
                _ => None,
            })
            .map(|(id, unit)| {
                let candidates: Vec<_> =
                    celox_frontend_core::watch::multi_store_candidates(unit, |&address| {
                        (!pm.is_hidden(address) && pm.var(address).array_dims.is_empty())
                            .then_some(address)
                    });
                (id, candidates)
            })
            .filter(|(_, candidates)| gated_waits || !candidates.is_empty())
            .map(|(process, candidates)| (paths, process, candidates)),
        _ => None,
    };
    pm.end_attempt_calls(alternative.is_some());
    let Some((mut paths, process, mut candidates)) = alternative else {
        if let Some(guards) = guards {
            guards.truncate(previous);
        }
        pm.rollback(checkpoint);
        return None;
    };
    for path in &mut paths {
        path.expr = arena
            .alloc(scratch.get(path.expr).clone())
            .expect("an input node of a fresh arena");
    }
    candidates.sort_unstable();
    candidates.dedup();
    Some((
        paths,
        CombAlternative {
            process,
            symbolic_gate,
            targets,
            candidates,
        },
    ))
}

/// Whether a four-state `always @*` whose body lowered symbolically can use a
/// sticky 1-bit `comb_fired` startup gate instead of a monolithic guarded
/// process, preserving exact IEEE 1800-2023 9.2.2.2 startup semantics.
fn can_symbolize_four_state_star(
    pm: &procedural::ProcModule<'_>,
    held: bool,
    observers_empty: bool,
    sites_empty: bool,
    paths: &[LogicPath<SourceVarId>],
    reads: &HashSet<VarAtomBase<SourceVarId>>,
    arena: &SLTNodeArena<SourceVarId>,
) -> bool {
    if held || !observers_empty || !sites_empty || paths.is_empty() || reads.is_empty() {
        return false;
    }
    if reads.iter().any(|read| {
        let var = pm.var(read.id);
        var.float.is_some() || var.value_kind != celox_design::ValueKind::Bits
    }) {
        return false;
    }
    let mut read_ranges: HashMap<SourceVarId, Vec<BitAccess>> = HashMap::default();
    for read in reads {
        read_ranges.entry(read.id).or_default().push(read.access);
    }
    for ranges in read_ranges.values_mut() {
        ranges.sort_unstable_by_key(|r| (r.lsb, r.msb));
        let mut merged: Vec<BitAccess> = Vec::new();
        for r in ranges.drain(..) {
            match merged.last_mut() {
                Some(last) if r.lsb <= last.msb + 1 => last.msb = last.msb.max(r.msb),
                _ => merged.push(r),
            }
        }
        *ranges = merged;
    }
    let reads_cover = |atom: &VarAtomBase<SourceVarId>| {
        read_ranges.get(&atom.id).is_some_and(|ranges| {
            ranges
                .iter()
                .any(|r| r.lsb <= atom.access.lsb && atom.access.msb <= r.msb)
        })
    };
    let reads_overlap = |atom: &VarAtomBase<SourceVarId>| {
        read_ranges
            .get(&atom.id)
            .is_some_and(|ranges| ranges.iter().any(|r| r.overlaps(&atom.access)))
    };
    paths.iter().all(|path| {
        let LogicPathTarget::Var(target) = &path.target else {
            return false;
        };
        let var = pm.var(target.id);
        let width = target.access.msb - target.access.lsb + 1;
        !pm.is_hidden(target.id)
            && var.array_dims.is_empty()
            && var.float.is_none()
            && var.value_kind == celox_design::ValueKind::Bits
            && !pm.procedurally_forced.contains(&target.id)
            && !pm.forceable.contains_key(&target.id)
            && !pm.force_holds.contains_key(&target.id)
            && path.previous_sources.is_empty()
            && path.local_inputs.is_empty()
            && path.pre_lower_nodes.is_empty()
            && path.order_before.is_empty()
            && path.comb_capture_enable_sites.is_empty()
            && arena.node_width(path.expr) == Some(width)
            && !reads_overlap(target)
            && path.sources.iter().all(reads_cover)
            && path.address_sources.iter().all(reads_cover)
    })
}

/// Build the sticky 1-bit `comb_fired` startup gate for a four-state symbolic
/// `always @*` and wrap each output path in `Mux(comb_fired, expr, default)`.
/// Returns `(initialized_id, gate_path)`.
fn gate_four_state_symbolic_star(
    pm: &mut procedural::ProcModule<'_>,
    process_id: sv::ir::ProcessId,
    reads: &HashSet<VarAtomBase<SourceVarId>>,
    targets: &[VarAtomBase<SourceVarId>],
    paths: &mut [LogicPath<SourceVarId>],
    arena: &mut SLTNodeArena<SourceVarId>,
    guards: Option<&mut Vec<staging::CombGuard>>,
) -> Result<(SourceVarId, LogicPath<SourceVarId>), sv::AnalyzerError> {
    let mut sources: Vec<_> = reads.iter().copied().collect();
    sources.sort_by_key(|atom| (atom.id.0, atom.access.lsb, atom.access.msb));
    let (initialized, _) = pm.temp("comb_initialized", 1, false, false);
    let (fired, _) = pm.temp("comb_fired", 1, false, false);

    let mut b = SIRBuilder::<SourceVarId>::new();
    let cur_fired = b.alloc_bit(1, false);
    b.emit(SIRInstruction::Load(
        cur_fired,
        fired,
        SIROffset::Static(0),
        1,
    ));
    let check_init = b.new_block();
    let done = b.new_block();
    b.seal_block(SIRTerminator::Branch {
        cond: cur_fired,
        true_block: (done, vec![]),
        false_block: (check_init, vec![]),
    });

    b.switch_to_block(check_init);
    let init = b.alloc_bit(1, false);
    b.emit(SIRInstruction::Load(
        init,
        initialized,
        SIROffset::Static(0),
        1,
    ));
    let capture = b.new_block();
    let first_check = b.new_block();
    b.seal_block(SIRTerminator::Branch {
        cond: init,
        true_block: (first_check, vec![]),
        false_block: (capture, vec![]),
    });

    let mut snapshots = Vec::with_capacity(sources.len());
    for source in &sources {
        let width = source.access.msb - source.access.lsb + 1;
        let (saved, _) = pm.temp(
            "comb_input",
            width,
            false,
            pm.four_state && pm.var(source.id).is_4state,
        );
        snapshots.push((saved, width));
    }

    b.switch_to_block(capture);
    for (source, &(saved, width)) in sources.iter().zip(&snapshots) {
        let current = b.alloc_logic(width);
        let offset = sv_memory_offset(pm.var(source.id), source.access.lsb, width);
        b.emit(SIRInstruction::Load(current, source.id, offset, width));
        b.emit(SIRInstruction::Store(
            saved,
            SIROffset::Static(0),
            width,
            current,
            Vec::new(),
            Vec::new(),
        ));
    }
    let one_init = b.alloc_bit(1, false);
    b.emit(SIRInstruction::Imm(one_init, SIRValue::new(1u8)));
    b.emit(SIRInstruction::Store(
        initialized,
        SIROffset::Static(0),
        1,
        one_init,
        Vec::new(),
        Vec::new(),
    ));
    b.seal_block(SIRTerminator::Jump(done, vec![]));

    let fire = b.new_block();
    b.switch_to_block(first_check);
    let mut changed = b.alloc_bit(1, false);
    b.emit(SIRInstruction::Imm(changed, SIRValue::new(0u8)));
    for (ordinal, (source, &(saved, width))) in sources.iter().zip(&snapshots).enumerate() {
        let current = b.alloc_logic(width);
        let previous = b.alloc_logic(width);
        let offset = sv_memory_offset(pm.var(source.id), source.access.lsb, width);
        b.emit(SIRInstruction::Load(current, source.id, offset, width));
        b.emit(SIRInstruction::Load(
            previous,
            saved,
            SIROffset::Static(0),
            width,
        ));
        let differs = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Binary(
            differs,
            current,
            BinaryOp::NeCase,
            previous,
        ));
        let next_changed = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Binary(
            next_changed,
            changed,
            BinaryOp::Or,
            differs,
        ));
        changed = next_changed;
        if (ordinal + 1).is_multiple_of(4) || ordinal + 1 == sources.len() {
            let next = if ordinal + 1 == sources.len() {
                done
            } else {
                b.new_block()
            };
            b.seal_block(SIRTerminator::Branch {
                cond: changed,
                true_block: (fire, vec![]),
                false_block: (next, vec![]),
            });
            if next != done {
                b.switch_to_block(next);
                changed = b.alloc_bit(1, false);
                b.emit(SIRInstruction::Imm(changed, SIRValue::new(0u8)));
            }
        }
    }

    b.switch_to_block(fire);
    let one_fire = b.alloc_bit(1, false);
    b.emit(SIRInstruction::Imm(one_fire, SIRValue::new(1u8)));
    b.emit(SIRInstruction::Store(
        fired,
        SIROffset::Static(0),
        1,
        one_fire,
        Vec::new(),
        Vec::new(),
    ));
    b.seal_block(SIRTerminator::Jump(done, vec![]));

    b.switch_to_block(done);
    b.seal_block(SIRTerminator::Return);
    let (blocks, register_map, _) = b.drain();
    let unit = ExecutionUnit {
        entry_block_id: BlockId(0),
        blocks,
        register_map,
    };

    let fired_atom = VarAtomBase::new(fired, 0, 0);
    let fired_input = arena
        .alloc(SLTNode::Input {
            variable: fired,
            signed: false,
            index: Vec::new(),
            access: BitAccess::new(0, 0),
        })
        .map_err(procedural::slt_error)?;
    let fired_cond = arena
        .alloc(SLTNode::Unary(UnaryOp::ToTwoState, fired_input))
        .map_err(procedural::slt_error)?;

    let mut fired_targets = Vec::with_capacity(targets.len());
    for target in targets {
        let (def_val, def_mask) = pm.var(target.id).default_bits(pm.four_state);
        let width = target.access.msb - target.access.lsb + 1;
        let keep = (BigUint::from(1u8) << width) - 1u8;
        let slice_val = (def_val >> target.access.lsb) & &keep;
        let slice_mask = (def_mask >> target.access.lsb) & keep;
        fired_targets.push((*target, slice_val, slice_mask));
    }

    for path in paths.iter_mut() {
        let LogicPathTarget::Var(target) = &path.target else {
            unreachable!("validated symbolic star target");
        };
        let (def_val, def_mask) = pm.var(target.id).default_bits(pm.four_state);
        let width = target.access.msb - target.access.lsb + 1;
        let keep = (BigUint::from(1u8) << width) - 1u8;
        let slice_val = (def_val >> target.access.lsb) & &keep;
        let slice_mask = (def_mask >> target.access.lsb) & keep;
        let default_node = arena
            .alloc(SLTNode::Constant(slice_val, slice_mask, width, false))
            .map_err(procedural::slt_error)?;
        path.expr = arena
            .alloc(SLTNode::Mux {
                cond: fired_cond,
                then_expr: path.expr,
                else_expr: default_node,
            })
            .map_err(procedural::slt_error)?;
        path.sources.insert(fired_atom);
        path.transparent_copy = false;
    }

    let startup_inputs: Vec<_> = sources
        .iter()
        .copied()
        .zip(snapshots.iter().map(|&(saved, _)| saved))
        .collect();
    if let Some(guards) = guards {
        guards.push(staging::CombGuard {
            process: process_id,
            streams: staging::Streams::default(),
            initialized,
            inputs: startup_inputs.clone(),
            fired: Some((fired, fired_targets)),
        });
    }

    let gate_path = LogicPath {
        transparent_copy: false,
        target: LogicPathTarget::Process {
            process: initialized,
            sensitivity_counters: Vec::new(),
            written_excluded_inputs: Vec::new(),
            startup: Some(celox_slt::CombStartup {
                initialized,
                counters: Vec::new(),
                inputs: startup_inputs,
            }),
            after_initials: false,
            target: fired_atom,
            unit: Box::new(unit),
        },
        sources: reads.clone(),
        previous_sources: HashSet::default(),
        address_sources: HashSet::default(),
        local_inputs: Vec::new(),
        order_before: HashSet::default(),
        comb_capture_enable_sites: Vec::new(),
        comb_capture_enable_always: false,
        pre_lower_nodes: Vec::new(),
        expr: fired_input,
    };
    Ok((initialized, gate_path))
}

/// The bit boundaries at which combinational processes write or statically
/// read each variable. Flattening splits paths at these boundaries (and at
/// those propagated through ports), so bit-disjoint dependencies on one
/// variable are scheduled independently instead of forming a false loop.
pub(super) fn comb_boundaries(
    paths: &[LogicPath<SourceVarId>],
) -> HashMap<SourceVarId, BTreeSet<usize>> {
    let mut boundaries: HashMap<SourceVarId, BTreeSet<usize>> = HashMap::default();
    for path in paths {
        for atom in path.target.var().into_iter().chain(&path.sources) {
            boundaries
                .entry(atom.id)
                .or_default()
                .extend([atom.access.lsb, atom.access.msb + 1]);
        }
    }
    boundaries
}
