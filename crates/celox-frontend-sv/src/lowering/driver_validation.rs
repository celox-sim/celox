//! Checks of the drivers of nets and variables, in a module and across its instances.

use super::*;

mod shared;

/// Record the `inout` ports whose net has its driver in their module or
/// below it. Both sides of an inout port connection form one net (IEEE
/// 1800-2023 23.3.3), so the connection carries the value away from the side
/// that drives it. A net driven on both sides is then identified by
/// [`validate_specialized_instance_net_drivers`].
pub(super) fn resolve_inout_drivers(
    module_ids: &HashMap<LoweredSvModuleKey, ModuleId>,
    modules: &mut HashMap<ModuleId, LoweredSvModule>,
) {
    loop {
        let mut driven = Vec::new();
        for (&module_id, module) in modules.iter() {
            let mut drivers = None;
            for port in module.source.ports() {
                if port.direction() != sv::ir::PortDirection::Inout
                    || module.inout_driven_inside.contains(port.name())
                {
                    continue;
                }
                let (local, children) = drivers.get_or_insert_with(|| {
                    (
                        ModuleDrivers::new(
                            &module.source,
                            &module.constants,
                            &module.parameter_types,
                        ),
                        child_output_drivers(module, module_ids, modules),
                    )
                });
                if !local.local(port.name()).is_empty()
                    || !child_output_driver_ranges(module, children, port.name()).is_empty()
                {
                    driven.push((module_id, port.name().to_string()));
                }
            }
        }
        if driven.is_empty() {
            return;
        }
        for (module_id, port) in driven {
            if let Some(module) = modules.get_mut(&module_id) {
                module.inout_driven_inside.insert(port);
            }
        }
    }
}

/// The host writes a top input directly, bypassing the procedural force
/// controls. Check the same declarations before starting either backend.
pub(super) fn validate_forced_inputs(module: &sv::ir::Module) -> Result<(), sv::AnalyzerError> {
    for signal in module.signals() {
        if let Some(control) = signal.force_control()
            && control.role == sv::ir::ForceRole::Enable
            && signal.hierarchical().is_none()
            && module.ports().iter().any(|port| {
                port.direction() == sv::ir::PortDirection::Input && port.name() == control.target
            })
        {
            return Err(sv::AnalyzerError::Unsupported(format!(
                "force or release of `{}`, an input port of the top module, which the host drives",
                control.target
            )));
        }
    }
    Ok(())
}

/// Reject a member of an interface instance that a hierarchical name forces
/// (IEEE 1800-2023 10.6.2) and that a procedure of another instance, or of
/// one below it that the interface port is passed on to, writes through an
/// interface port. The write reaches the member as an output
/// port connection does, so after a release the member would take the last
/// value written there instead of keeping the forced value until the next
/// write.
pub(super) fn validate_forced_interface_members<'m>(
    module_ids: &HashMap<LoweredSvModuleKey, ModuleId>,
    lookup: impl Fn(ModuleId) -> Option<(&'m sv::ir::Module, &'m [LoweredSvInstance])> + Copy,
    forced: &HashMap<ModuleId, Vec<String>>,
) -> Result<(), sv::AnalyzerError> {
    let mut written: HashMap<ModuleId, HashSet<String>> = HashMap::default();
    for (module_id, names) in forced {
        let Some((module, instances)) = lookup(*module_id) else {
            continue;
        };
        for instance in instances {
            let Some(&child_id) = module_ids.get(&LoweredSvModuleKey::instance_key(instance))
            else {
                continue;
            };
            for connection in &instance.port_connections {
                if !connection.formal.contains('$') || !names.contains(&connection.actual) {
                    continue;
                }
                let writes = interface_port_writes(
                    child_id,
                    module_ids,
                    lookup,
                    &mut written,
                    &mut Vec::new(),
                );
                if writes.contains(&connection.formal) {
                    return Err(sv::AnalyzerError::Unsupported(format!(
                        "force or release of interface member `{}` of `{}`, which a procedure \
                         of instance `{}` or of one below it writes through an interface port",
                        connection.actual.replace('$', "."),
                        module.name(),
                        instance.instance_name,
                    )));
                }
            }
        }
    }
    Ok(())
}

/// The names that procedures of module `module_id` write, with the members
/// of its interface ports that procedures of the instances below it write
/// through interface ports they are passed on to.
fn interface_port_writes<'a, 'm>(
    module_id: ModuleId,
    module_ids: &HashMap<LoweredSvModuleKey, ModuleId>,
    lookup: impl Fn(ModuleId) -> Option<(&'m sv::ir::Module, &'m [LoweredSvInstance])> + Copy,
    written: &'a mut HashMap<ModuleId, HashSet<String>>,
    visiting: &mut Vec<ModuleId>,
) -> &'a HashSet<String> {
    if !written.contains_key(&module_id) {
        let mut writes = HashSet::default();
        // A cycle of instances, which the module graph validation reports,
        // forwards nothing.
        if let Some((module, instances)) = lookup(module_id)
            && !visiting.contains(&module_id)
        {
            visiting.push(module_id);
            for body in module
                .comb_processes()
                .iter()
                .filter(|process| process.kind() != sv::ir::CombProcessKind::ContinuousAssign)
                .map(sv::ir::CombProcess::body)
                .chain(module.ff_processes().iter().map(sv::ir::FfProcess::body))
                .chain(
                    module
                        .initial_processes()
                        .iter()
                        .map(|process| process.body()),
                )
            {
                procedural::written_names_with_calls(module, body, &mut writes);
            }
            for instance in instances {
                let Some(&child_id) = module_ids.get(&LoweredSvModuleKey::instance_key(instance))
                else {
                    continue;
                };
                let child = interface_port_writes(child_id, module_ids, lookup, written, visiting);
                writes.extend(
                    instance
                        .port_connections
                        .iter()
                        .filter(|connection| {
                            connection.formal.contains('$') && child.contains(&connection.formal)
                        })
                        .map(|connection| connection.actual.clone()),
                );
            }
            visiting.pop();
        }
        written.insert(module_id, writes);
    }
    &written[&module_id]
}

/// Connections that affect the lowering of a local continuous driver.
#[derive(Default)]
pub(crate) struct PortDrivers {
    pub(super) shared: HashMap<(ModuleId, SourceVarId), sv::ast::NetResolution>,
    pub(super) switches: strength_format::ports::shared::Switches,
    /// Child outputs driving other bits of a locally driven vector.
    pub(super) disjoint: HashMap<(ModuleId, SourceVarId), Vec<BitAccess>>,
}

pub(super) fn validate_specialized_instance_net_drivers(
    module_ids: &HashMap<LoweredSvModuleKey, ModuleId>,
    modules: &HashMap<ModuleId, LoweredSvModule>,
    four_state: bool,
    allow_shared: bool,
) -> Result<PortDrivers, sv::AnalyzerError> {
    let mut disjoint = HashMap::default();
    let mut shared_nets = Vec::new();
    for (&owner, module) in modules {
        let drivers =
            ModuleDrivers::new(&module.source, &module.constants, &module.parameter_types);
        let children = child_output_drivers(module, module_ids, modules);
        if allow_shared {
            shared::forced_inouts(owner, module_ids, modules, &mut shared_nets);
        }
        // Table 10-1 permits procedural writes only to variables. Include
        // suspended processes and writes made by their called subroutines;
        // declaration initializers of nets remain continuous drivers.
        let mut procedural_writes = HashSet::default();
        for body in module
            .source
            .comb_processes()
            .iter()
            .filter(|process| process.kind() != sv::ir::CombProcessKind::ContinuousAssign)
            .map(sv::ir::CombProcess::body)
            .chain(
                module
                    .source
                    .ff_processes()
                    .iter()
                    .map(sv::ir::FfProcess::body),
            )
            .chain(
                module
                    .source
                    .initial_processes()
                    .iter()
                    .map(|process| process.body()),
            )
        {
            procedural::written_names_with_calls(&module.source, body, &mut procedural_writes);
        }
        // Hierarchical aliases keep the specific driver diagnostics below.
        for (name, site) in module
            .source
            .signals()
            .iter()
            .filter(|signal| signal.is_net() && signal.hierarchical().is_none())
            .map(|signal| (signal.name(), signal.site()))
            .chain(
                module
                    .source
                    .ports()
                    .iter()
                    .filter(|port| port.is_net())
                    .map(|port| (port.name(), port.site())),
            )
        {
            if procedural_writes.contains(name) {
                return Err(sv::AnalyzerError::ProceduralNetAssignment {
                    name: name.to_string(),
                }
                .with_location(site.cloned()));
            }
        }
        for port in module
            .source
            .ports()
            .iter()
            .filter(|port| port.direction() == sv::ir::PortDirection::Input)
        {
            if !child_output_driver_ranges(module, &children, port.name()).is_empty() {
                return Err(sv::AnalyzerError::Unsupported(format!(
                    "write to input port `{}`",
                    port.name()
                )));
            }
        }

        // Continuous net drivers are joined at the instance that owns the
        // net. Procedural writes and output-port aliases are checked here.
        for signal in module.source.signals() {
            let Some(name) = signal.hierarchical() else {
                continue;
            };
            let driven = signal.is_net() && procedural_writes.contains(signal.name());
            if driven || !child_output_driver_ranges(module, &children, signal.name()).is_empty() {
                return Err(sv::AnalyzerError::Unsupported(format!(
                    "{} through hierarchical name `{name}`",
                    if signal.is_net() {
                        "driver of a net"
                    } else {
                        "connection of an output port to a variable"
                    }
                )));
            }
        }

        let net_names = module
            .source
            .signals()
            .iter()
            .filter(|signal| signal.is_net() && signal.hierarchical().is_none())
            .map(|signal| signal.name())
            .chain(
                module
                    .source
                    .ports()
                    .iter()
                    .filter(|port| port.is_net())
                    .map(|port| port.name()),
            );
        let resolved_nets = if continuous_targets_repeat(&module.source)
            || high_impedance_drivers(&module.source)
        {
            net_resolution::ResolvedNets::of(&module.source, &drivers, four_state, |_| false)
        } else {
            net_resolution::ResolvedNets::default()
        };
        for signal_name in net_names {
            let child_driver_ranges = child_output_driver_ranges(module, &children, signal_name);
            // A generic interconnect that merged into a resolved net
            // (23.3.3.7.1) takes its drivers from every connected port;
            // elaboration joins the drivers with the merged resolution, which
            // each array element may merge separately (6.6.8).
            let resolved_kind = |resolution: &sv::ast::NetResolution| {
                !matches!(
                    resolution,
                    sv::ast::NetResolution::Single | sv::ast::NetResolution::Interconnect
                )
            };
            let interconnect_resolved = module
                .interconnect_resolutions
                .get(signal_name)
                .is_some_and(resolved_kind);
            let element_width = module
                .signal_names
                .get(signal_name)
                .and_then(|id| module.variables.get(id))
                .filter(|variable| !variable.array_dims.is_empty())
                .map(|variable| {
                    variable.width / variable.array_dims.iter().product::<usize>().max(1)
                })
                .unwrap_or(0);
            // Whether the drivers on one range may join: the merged
            // resolution of the element that range belongs to.
            let range_resolved = |range: Option<(i128, i128)>| {
                if interconnect_resolved {
                    return true;
                }
                let Some((lsb, _)) = range else {
                    return false;
                };
                element_width > 0
                    && module
                        .interconnect_element_resolutions
                        .get(signal_name)
                        .and_then(|per_element| per_element.get(&((lsb as usize) / element_width)))
                        .is_some_and(resolved_kind)
            };
            if validate_net_driver_ranges(
                &drivers,
                signal_name,
                &child_driver_ranges,
                resolved_nets.net(signal_name).is_some() || interconnect_resolved,
                &range_resolved,
            )? {
                if !allow_shared {
                    return Err(net_resolution::multiple_drivers(signal_name));
                }
                shared_nets.push((owner, module.signal_names[signal_name]));
            } else if !child_driver_ranges.is_empty() && !drivers.continuous(signal_name).is_empty()
            {
                let ranges = child_driver_ranges
                    .into_iter()
                    .filter_map(|(_, range)| {
                        range.map(|(lo, hi)| BitAccess::new(lo as usize, hi as usize))
                    })
                    .collect();
                disjoint.insert((owner, module.signal_names[signal_name]), ranges);
            }
        }

        let variable_names = module
            .source
            .signals()
            .iter()
            .filter(|signal| !signal.is_net() && signal.hierarchical().is_none())
            .map(|signal| signal.name())
            .chain(
                module
                    .source
                    .ports()
                    .iter()
                    .filter(|port| !port.is_net())
                    .map(|port| port.name()),
            );
        for signal_name in variable_names {
            let child_driver_ranges = child_output_driver_ranges(module, &children, signal_name);
            validate_output_drivers(&drivers, signal_name, child_driver_ranges)?;
        }
    }
    let switches = strength_format::ports::shared::switches(module_ids, modules, allow_shared)?;
    for (&owner, links) in &switches {
        shared_nets.extend(links.iter().flatten().map(|&(signal, _)| (owner, signal)));
    }
    Ok(PortDrivers {
        shared: shared::participants(module_ids, modules, four_state, shared_nets)?,
        switches,
        disjoint,
    })
}

pub(super) fn validate_output_drivers(
    drivers: &ModuleDrivers,
    signal_name: &str,
    child_driver_ranges: Vec<(usize, Option<(i128, i128)>)>,
) -> Result<(), sv::AnalyzerError> {
    let local_drivers = drivers.local(signal_name);
    let child_overlaps = driver_ranges_overlap(&child_driver_ranges);
    let child_local_overlap = child_driver_ranges.iter().any(|(_, child_range)| {
        local_drivers
            .iter()
            .any(|(_, local_range)| net_driver_ranges_overlap(*child_range, *local_range))
    });
    let nested_overlap = drivers.inside_rows.get(signal_name).is_some_and(|ranges| {
        child_driver_ranges.iter().any(|(_, child)| {
            ranges
                .iter()
                .any(|&range| net_driver_ranges_overlap(*child, Some(range)))
        })
    });
    if child_overlaps || child_local_overlap || nested_overlap {
        return Err(sv::AnalyzerError::Unsupported(format!(
            "multiple variable drivers for `{signal_name}`"
        )));
    }
    // A variable written by a continuous assignment or an output
    // port may not also be written procedurally, including by its
    // initializer or an `initial` block (IEEE 1800-2023 6.5).
    let mut continuous = child_driver_ranges
        .into_iter()
        .chain(drivers.continuous(signal_name));
    let initial = drivers.initial(signal_name);
    if continuous.any(|(_, continuous)| {
        initial
            .iter()
            .any(|(_, initial)| net_driver_ranges_overlap(continuous, *initial))
    }) {
        return Err(sv::AnalyzerError::Unsupported(format!(
            "procedural initialization of `{signal_name}`, which a continuous assignment or output port also drives"
        )));
    }
    Ok(())
}

/// The ranges of the signals of `module` that output and driven `inout`
/// ports of its child instances drive, by signal, numbered per signal.
fn child_output_drivers(
    module: &LoweredSvModule,
    module_ids: &HashMap<LoweredSvModuleKey, ModuleId>,
    modules: &HashMap<ModuleId, LoweredSvModule>,
) -> ChildOutputDrivers {
    let mut drivers: ChildOutputDrivers = HashMap::default();
    let mut push = |signal_id, range| {
        let signal_drivers: &mut Vec<_> = drivers.entry(signal_id).or_default();
        signal_drivers.push((signal_drivers.len(), range));
    };
    visit_child_outputs(module, module_ids, modules, |_, _, actual_expr| {
        if let Some(RecordRow { name, range, .. }) = output_record_row(
            &module.source,
            actual_expr,
            &module.constants,
            &module.parameter_types,
        ) && let Some(id) = module.signal_names.get(name)
        {
            push(*id, Some(range));
            return;
        }
        // A whole handle drives every row, even beyond the handle's bit width.
        if let sv::ir::Expr::Ident(name) = actual_expr
            && let Some(id) = module.signal_names.get(name)
            && module
                .variables
                .get(id)
                .is_some_and(|v| v.value_kind == celox_design::ValueKind::ObjRef)
            && port_actual_type(&module.source, name)
                .and_then(sv::ir::Type::fixed_record_array)
                .is_some()
        {
            push(*id, None);
            return;
        }
        let Some(accesses) = output_lvalue_accesses(
            actual_expr,
            &module.variables,
            &module.signal_names,
            &module.constants,
            &module.parameter_types,
        ) else {
            let mut targets = Vec::new();
            output_connection_targets(actual_expr, &mut targets);
            let mut seen = HashSet::default();
            for target in targets {
                if let Some(&signal_id) = module.signal_names.get(target)
                    && seen.insert(signal_id)
                {
                    push(signal_id, None);
                }
            }
            return;
        };
        for OutputLvalueAccess { signal, access, .. } in accesses {
            push(signal, Some((access.lsb as i128, access.msb as i128)));
        }
    });
    drivers
}

/// Visit exactly the actuals that drive the parent. Instance arrays
/// and structure connections must expand identically when tracing a
/// shared net and when deciding whether drivers overlap.
fn visit_child_outputs(
    module: &LoweredSvModule,
    module_ids: &HashMap<LoweredSvModuleKey, ModuleId>,
    modules: &HashMap<ModuleId, LoweredSvModule>,
    mut visit: impl FnMut(ModuleId, &str, &sv::ir::Expr),
) {
    for instance in &module.instances {
        let key = LoweredSvModuleKey::instance_key(instance);
        let Some(child_id) = module_ids.get(&key).copied() else {
            continue;
        };
        let Some(child) = modules.get(&child_id) else {
            continue;
        };
        let Ok(authored_connections) = expand_structure_connections(
            &instance.port_connections,
            &module.source,
            &child.source,
            None,
        ) else {
            // Attaching the instance reports an invalid connection.
            continue;
        };
        let element_connections = match instance.array_element {
            Some((position, count)) => match array_element_connections(
                &authored_connections,
                None,
                (&module.source, &child.source),
                (&child.signal_names, &child.variables),
                position,
                count,
                &module.variables,
                &module.signal_names,
                &module.constants,
                &module.parameter_types,
            ) {
                Ok(connections) => Some(connections),
                // Building the instance reports the invalid connection.
                Err(_) => continue,
            },
            None => None,
        };
        let connections = element_connections
            .as_deref()
            .unwrap_or(&authored_connections);
        for connection in connections {
            if !child.source.ports().iter().any(|port| {
                port.name() == connection.formal
                    && match port.direction() {
                        sv::ir::PortDirection::Output => true,
                        sv::ir::PortDirection::Inout => {
                            child.inout_driven_inside.contains(port.name())
                        }
                        _ => false,
                    }
            }) {
                continue;
            }
            let Some(actual_expr) = connection.actual_expr.as_ref() else {
                continue;
            };
            visit(child_id, &connection.formal, actual_expr);
        }
    }
}

/// Driver ranges of the signals of a module, by signal.
type ChildOutputDrivers = HashMap<SourceVarId, Vec<(usize, Option<(i128, i128)>)>>;

/// The drivers of `signal_name` in `drivers` (see [`child_output_drivers`]).
fn child_output_driver_ranges(
    module: &LoweredSvModule,
    drivers: &ChildOutputDrivers,
    signal_name: &str,
) -> Vec<(usize, Option<(i128, i128)>)> {
    module
        .signal_names
        .get(signal_name)
        .and_then(|signal_id| drivers.get(signal_id))
        .cloned()
        .unwrap_or_default()
}

/// The names an output connection that is not an assignment target drives.
fn output_connection_targets<'a>(expr: &'a sv::ir::Expr, targets: &mut Vec<&'a str>) {
    if let Some((_, selected)) = ff::reversed_slice(expr) {
        return output_connection_targets(selected, targets);
    }
    match expr {
        sv::ir::Expr::Ident(name) => targets.push(name),
        sv::ir::Expr::Select { expr, .. }
        | sv::ir::Expr::Resize { expr, .. }
        | sv::ir::Expr::Unary {
            op: sv::ir::UnaryOp::ToTwoState,
            expr,
        } => output_connection_targets(expr, targets),
        sv::ir::Expr::Concat(parts) => parts
            .iter()
            .for_each(|part| output_connection_targets(part, targets)),
        _ => {}
    }
}

/// Return whether overlapping port drivers need a cross-instance join.
/// Independent conflicts among local drivers are still checked here.
fn validate_net_driver_ranges(
    drivers: &ModuleDrivers,
    signal_name: &str,
    child_driver_ranges: &[(usize, Option<(i128, i128)>)],
    resolved: bool,
    child_resolved: &dyn Fn(Option<(i128, i128)>) -> bool,
) -> Result<bool, sv::AnalyzerError> {
    let local_drivers = drivers.local(signal_name);
    let overlapping_local_drivers = local_drivers.iter().enumerate().any(|(index, left)| {
        local_drivers[index + 1..]
            .iter()
            .any(|right| left.0 != right.0 && net_driver_ranges_overlap(left.1, right.1))
    });
    let child_local_overlap = child_driver_ranges.iter().any(|(_, child_range)| {
        local_drivers
            .iter()
            .any(|(_, local_range)| net_driver_ranges_overlap(*child_range, *local_range))
    });
    // Each concatenation operand is a continuous driver, even when two
    // operands occur in the same authored assignment.
    let overlapping_continuous = driver_ranges_overlap(&drivers.continuous(signal_name));
    // Interconnect drivers already join where the merged resolution
    // permits it, independently for each array element (6.6.8).
    let unresolved_child_overlap = child_driver_ranges.iter().enumerate().any(|(index, left)| {
        child_driver_ranges[index + 1..].iter().any(|right| {
            net_driver_ranges_overlap(left.1, right.1)
                && !(child_resolved(left.1) && child_resolved(right.1))
        })
    });
    if !resolved && (overlapping_local_drivers || overlapping_continuous) {
        return Err(net_resolution::multiple_drivers(signal_name));
    }
    Ok(unresolved_child_overlap || child_local_overlap)
}

/// Reject a package variable that several drivers write, counting every
/// instance of a module that writes it (IEEE 1800-2023 6.5). The checks of
/// one module and its children cannot see writes from other subtrees.
pub(super) fn validate_package_variable_drivers<'a>(
    roots: impl IntoIterator<Item = &'a LoweredSvModuleKey>,
    module_ids: &HashMap<LoweredSvModuleKey, ModuleId>,
    modules: &HashMap<ModuleId, LoweredSvModule>,
) -> Result<(), sv::AnalyzerError> {
    // How many instances of each module the design holds.
    let mut instances: HashMap<ModuleId, usize> = HashMap::default();
    fn count(
        key: &LoweredSvModuleKey,
        multiplicity: usize,
        module_ids: &HashMap<LoweredSvModuleKey, ModuleId>,
        modules: &HashMap<ModuleId, LoweredSvModule>,
        instances: &mut HashMap<ModuleId, usize>,
    ) {
        // A child of another frontend has no package variables here.
        let Some(&module_id) = module_ids.get(key) else {
            return;
        };
        *instances.entry(module_id).or_default() += multiplicity;
        for instance in &modules[&module_id].instances {
            count(
                &LoweredSvModuleKey::instance_key(instance),
                multiplicity,
                module_ids,
                modules,
                instances,
            );
        }
    }
    for root in roots {
        count(root, 1, module_ids, modules, &mut instances);
    }
    // A driver is one process, child output or initial block of one
    // instance; a process may assign the variable several times.
    #[derive(Clone, Copy, PartialEq)]
    enum Source {
        Process,
        Child,
        Initial,
    }
    type Driver = (ModuleId, usize, Source, usize);
    struct Writer {
        driver: Driver,
        range: Option<(i128, i128)>,
        /// Treated as the only writer of what it writes.
        exclusive: bool,
        /// The only writer the standard allows, which an initial block
        /// must not write either.
        restricted: bool,
    }
    let mut drivers: HashMap<(String, String), Vec<Writer>> = HashMap::default();
    for (&module_id, module) in modules {
        let multiplicity = instances.get(&module_id).copied().unwrap_or(0);
        if module.package_variables.is_empty() {
            continue;
        }
        let module_drivers =
            ModuleDrivers::new(&module.source, &module.constants, &module.parameter_types);
        let child_drivers = child_output_drivers(module, module_ids, modules);
        for (var_id, package, variable) in &module.package_variables {
            let name = &module.variables[var_id].path[0];
            let local = module_drivers.local(name);
            let children = child_output_driver_ranges(module, &child_drivers, name);
            // One-shot initial blocks; repeating ones are among `local`.
            let initial = module_drivers
                .initial(name)
                .into_iter()
                .filter(|(driver, _)| !module.source.initial_processes()[*driver].repeats())
                .collect::<Vec<_>>();
            let entry = drivers
                .entry((package.clone(), variable.clone()))
                .or_default();
            for copy in 0..multiplicity {
                for &(driver, range) in &local {
                    entry.push(Writer {
                        driver: (module_id, copy, Source::Process, driver),
                        range,
                        exclusive: exclusive_driver(&module.source, driver),
                        restricted: restricted_driver(&module.source, driver),
                    });
                }
                for &(driver, range) in &children {
                    entry.push(Writer {
                        driver: (module_id, copy, Source::Child, driver),
                        range,
                        exclusive: true,
                        restricted: true,
                    });
                }
                for &(driver, range) in &initial {
                    entry.push(Writer {
                        driver: (module_id, copy, Source::Initial, driver),
                        range,
                        exclusive: false,
                        restricted: false,
                    });
                }
            }
        }
    }
    // Processes of several instances may write a package variable, as any
    // processes may write a variable, unless one of them must be its only
    // writer (IEEE 1800-2023 6.5, 9.2.2); an initial block conflicts only
    // with a writer the standard restricts.
    for ((package, variable), writers) in drivers {
        let conflict = |left: &Writer, right: &Writer| {
            let initial = left.driver.2 == Source::Initial || right.driver.2 == Source::Initial;
            left.driver != right.driver
                && if initial {
                    left.restricted || right.restricted
                } else {
                    left.exclusive || right.exclusive
                }
                && net_driver_ranges_overlap(left.range, right.range)
        };
        let overlap = writers.iter().enumerate().any(|(index, left)| {
            writers[index + 1..]
                .iter()
                .any(|right| conflict(left, right))
        });
        if overlap {
            return Err(sv::AnalyzerError::Unsupported(format!(
                "multiple drivers of package variable `{package}::{variable}`"
            )));
        }
    }
    Ok(())
}

fn driver_ranges_overlap(drivers: &[(usize, Option<(i128, i128)>)]) -> bool {
    drivers.iter().enumerate().any(|(index, left)| {
        drivers[index + 1..]
            .iter()
            .any(|right| net_driver_ranges_overlap(left.1, right.1))
    })
}

/// Check the drivers of the variables that processes of other modules write
/// through hierarchical names as if those processes were the module's own: a
/// continuous or `always_comb` driver excludes every other writer (IEEE
/// 1800-2023 6.5, 9.2.2.2), an `always_ff` one every other process
/// (9.2.2.4), and two repeating processes may only write a shared memory,
/// whose edge writes update selected elements, unless all of them are
/// ordinary `always` processes run as processes, whose writes store into
/// the variable as they execute.
pub(super) fn validate_foreign_drivers(
    module: &sv::ir::Module,
    drivers: &ModuleDrivers,
    shared_memories: &HashSet<String>,
    foreign_writes: &HashMap<String, hierarchy::ForeignWrites>,
) -> Result<(), sv::AnalyzerError> {
    if foreign_writes.is_empty() {
        return Ok(());
    }
    let first_ff = module.comb_processes().len();
    let mut written_once = None;
    let mut always_ff = None;
    for (name, writes) in foreign_writes {
        if !writes.overlapping {
            continue;
        }
        // Nets resolve continuous drivers at instance elaboration.
        if module
            .signals()
            .iter()
            .any(|signal| signal.name() == name && signal.is_net())
            || module
                .ports()
                .iter()
                .any(|port| port.name() == name && port.is_net())
        {
            continue;
        }
        let continuous = drivers.writes.get(name).is_some_and(|writes| {
            writes.iter().any(|write| {
                write.local.is_some_and(|id| id < first_ff)
                    || write
                        .initial
                        .is_some_and(|index| scheduled_comb(&module.initial_processes()[index]))
            })
        });
        let drivers = drivers.local(name);
        let repeating = writes.overlapping_repeating + usize::from(!drivers.is_empty());
        let local_always_ff = always_ff
            .get_or_insert_with(|| {
                let mut written = HashSet::default();
                for process in module.ff_processes().iter().filter(|p| p.is_always_ff()) {
                    procedural::written_names_with_calls(module, process.body(), &mut written);
                }
                // An `always_ff` that runs as a process is still one (IEEE
                // 1800-2023 9.2.2.4).
                for process in module.initial_processes().iter().filter(|process| {
                    process.repeats()
                        && process
                            .site()
                            .is_some_and(|site| site.construct == "always_ff")
                }) {
                    procedural::written_names_with_calls(module, process.body(), &mut written);
                }
                written
            })
            .contains(name);
        let local_once = written_once
            .get_or_insert_with(|| {
                let mut written = HashSet::default();
                for process in module
                    .initial_processes()
                    .iter()
                    .filter(|p| !p.repeats() && !p.is_initializer() && !p.is_final())
                {
                    procedural::written_names_with_calls(module, process.body(), &mut written);
                }
                written
            })
            .contains(name);
        let reason = if continuous {
            Some("its module drives it continuously or from always_comb")
        } else if writes.combinational
            && (!drivers.is_empty() || local_once || writes.overlapping_repeating > 1)
        {
            Some("another module drives it continuously or from always_comb")
        } else if writes.always_ff
            && (!drivers.is_empty() || local_once || writes.overlapping_repeating > 1)
        {
            Some("an always_ff process writes it")
        } else if local_always_ff {
            Some("an always_ff process of its module writes it")
        } else if repeating > 1
            && !shared_memories.contains(name)
            && (writes.exclusive
                || drivers
                    .iter()
                    .any(|(driver, _)| !shares_variables(module, *driver)))
        {
            Some("another process writes it too")
        } else {
            None
        };
        if let Some(reason) = reason {
            return Err(sv::AnalyzerError::Unsupported(format!(
                "multiple variable drivers for `{name}`, which another module writes through a \
                 hierarchical name: {reason}"
            )));
        }
    }
    Ok(())
}

/// The scheduler accepts several ordinary processes writing one variable.
/// A scheduled always_comb or always_latch still excludes overlapping
/// writes by other processes, even a one-shot initial (9.2.2.2, 9.2.2.3).
/// Check the source ranges before direct lowering loses that distinction.
pub(super) fn validate_scheduled_comb_drivers(
    module: &sv::ir::Module,
    drivers: &ModuleDrivers,
) -> Result<(), sv::AnalyzerError> {
    let processes = module.initial_processes();
    for (name, writes) in &drivers.writes {
        for write in writes {
            let Some(index) = write.initial else { continue };
            if !scheduled_comb(&processes[index]) {
                continue;
            }
            if writes.iter().any(|other| {
                other.initial.is_none_or(|peer| {
                    peer != index
                        && !processes[peer].is_initializer()
                        && !processes[peer].is_synthetic()
                }) && net_driver_ranges_overlap(
                    write.range.or(write.element),
                    other.range.or(other.element),
                )
            }) {
                return Err(sv::AnalyzerError::Unsupported(format!(
                    "multiple variable drivers for `{name}`"
                )));
            }
        }
    }
    Ok(())
}

/// An explicit initial block is a separate writer under IEEE 1800-2023
/// 9.2.2.4. Keep simulating this common initialization idiom by default.
/// Check the original selections before lowering moves edges to the scheduler.
pub(super) fn warn_initial_always_ff_writes(
    module: &sv::ir::Module,
    drivers: &ModuleDrivers,
    warnings: &mut Vec<crate::warning::PendingWarning>,
) {
    for (name, writes) in &drivers.writes {
        if !writes.iter().any(|write| write.always_ff) {
            continue;
        }
        let overlap = writes.iter().any(|write| {
            let Some(index) = write.initial else {
                return false;
            };
            let process = &module.initial_processes()[index];
            !process.repeats()
                && !process.is_initializer()
                && !process.is_final()
                && !process.is_synthetic()
                && writes.iter().any(|other| {
                    other.always_ff
                        && net_driver_ranges_overlap(
                            write.range.or(write.element),
                            other.range.or(other.element),
                        )
                })
        });
        if overlap {
            warnings.push((
                crate::FrontendWarningKind::MultipleAlwaysFfDrivers {
                    module: module.name().into(),
                    signal: name.clone(),
                },
                None,
            ));
        }
    }
}

pub(super) fn validate_variable_driver_ranges(
    module: &sv::ir::Module,
    drivers: &ModuleDrivers,
    shared: &HashSet<String>,
) -> Result<(), sv::AnalyzerError> {
    if module.initial_processes().iter().any(scheduled_comb) {
        validate_scheduled_comb_drivers(module, drivers)?;
    }
    for port in module
        .ports()
        .iter()
        .filter(|port| port.direction() == sv::ir::PortDirection::Input)
    {
        if !drivers.local(port.name()).is_empty() {
            return Err(sv::AnalyzerError::Unsupported(format!(
                "write to input port `{}`",
                port.name()
            )));
        }
    }

    let variable_names = module
        .signals()
        .iter()
        .filter(|signal| !signal.is_net())
        .map(|signal| signal.name())
        .chain(
            module
                .ports()
                .iter()
                .filter(|port| !port.is_net())
                .map(|port| port.name()),
        );
    for signal_name in variable_names {
        let local = drivers.local(signal_name);
        // Several ordinary `always` processes run as processes may write
        // one variable: each write stores into the variable when it
        // executes, and the last one determines the value (IEEE 1800-2023
        // 6.5). Any other procedure is the only writer of what it writes.
        let exclusive = local
            .iter()
            .map(|(driver, _)| !shares_variables(module, *driver))
            .collect::<Vec<_>>();
        let has_overlap = local.iter().enumerate().any(|(index, left)| {
            local[index + 1..].iter().zip(&exclusive[index + 1..]).any(
                |(right, right_exclusive)| {
                    left.0 != right.0
                        && (exclusive[index] || *right_exclusive)
                        && net_driver_ranges_overlap(left.1, right.1)
                },
            )
        });
        let continuous = drivers.continuous(signal_name);
        let function_storage = module.subroutines().iter().any(|subroutine| {
            subroutine
                .persistent_locals
                .iter()
                .any(|name| name == signal_name)
        });
        // Multiple statements in a function are one procedural driver for
        // its static storage, even when the caller is a continuous assignment.
        let overlapping_continuous = continuous.iter().enumerate().any(|(index, left)| {
            continuous[index + 1..].iter().any(|right| {
                (!function_storage || left.0 != right.0)
                    && net_driver_ranges_overlap(left.1, right.1)
            })
        });
        if overlapping_continuous || (has_overlap && !shared.contains(signal_name)) {
            let mut sites: Vec<String> = local
                .iter()
                .filter_map(|(driver, _)| driver_site(module, *driver))
                .collect();
            sites.sort_unstable();
            sites.dedup();
            let at = if sites.is_empty() {
                String::new()
            } else {
                format!(", written at {}", sites.join(", "))
            };
            let span = local
                .iter()
                .find_map(|(driver, _)| driver_span(module, *driver))
                .or_else(|| {
                    module
                        .signals()
                        .iter()
                        .find(|s| s.name() == signal_name)
                        .and_then(|s| s.site().cloned())
                })
                .or_else(|| {
                    module
                        .ports()
                        .iter()
                        .find(|p| p.name() == signal_name)
                        .and_then(|p| p.site().cloned())
                });
            return Err(sv::AnalyzerError::MultipleVariableDrivers {
                signal: signal_name.to_string(),
                detail: at,
            }
            .with_location(span));
        }
    }
    Ok(())
}
