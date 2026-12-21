//! Find the net connections contributing to a shared wire (IEEE
//! 1800-2023 23.3.3). Follow the drivers into child specializations,
//! without merging the actuals of distinct instances of the same child.
use super::*;
use sv::ast::NetResolution;

type Net = (ModuleId, SourceVarId);
type Connections = HashMap<SourceVarId, Drivers>;

struct Drivers {
    resolution: NetResolution,
    overlapping: bool,
    variable_drive: bool,
    children: Vec<Net>,
    siblings: Vec<SourceVarId>,
}

/// Even a single driver inside an inout needs the resolved value back
/// when its parent can override the net (10.6.2). A one-way output copy
/// would leave the child reading its own drive while the force is active.
pub(super) fn forced_inouts(
    owner: ModuleId,
    module_ids: &HashMap<LoweredSvModuleKey, ModuleId>,
    modules: &HashMap<ModuleId, LoweredSvModule>,
    roots: &mut Vec<Net>,
) {
    let module = &modules[&owner];
    let forced: HashSet<_> = module
        .variables
        .values()
        .filter_map(|var| var.force_control)
        .filter(|slot| slot.procedural && !slot.foreign && !slot.stored)
        .map(|slot| slot.target)
        .filter(|id| !module.variables[id].kind.is_port())
        .collect();
    if forced.is_empty() {
        return;
    }
    visit_child_outputs(module, module_ids, modules, |child, formal, expr| {
        if modules[&child].inout_driven_inside.contains(formal) {
            let mut names = Vec::new();
            output_connection_targets(expr, &mut names);
            for name in names {
                if let Some(&id) = module.signal_names.get(name)
                    && forced.contains(&id)
                {
                    roots.push((owner, id));
                }
            }
        }
    });
}

pub(super) fn participants(
    module_ids: &HashMap<LoweredSvModuleKey, ModuleId>,
    modules: &HashMap<ModuleId, LoweredSvModule>,
    four_state: bool,
    roots: Vec<Net>,
) -> Result<HashMap<Net, NetResolution>, sv::AnalyzerError> {
    let mut participants = HashMap::default();
    let mut connections = HashMap::default();
    for (owner, signal) in roots {
        let mut pending = vec![(owner, signal, None)];
        while let Some((scope, id, external)) = pending.pop() {
            let scope_connections = connections
                .entry(scope)
                .or_insert_with(|| collect(scope, module_ids, modules, four_state));
            let Some(drivers) = scope_connections.get(&id) else {
                // Preserve the diagnostic on the competing net even if
                // the unsupported driver is in a nested child.
                let name = &modules[&owner].variables[&signal].path[0];
                return Err(net_resolution::multiple_drivers(name));
            };
            // An external wired net dominates a wire/tri port (Table
            // 23-1). Its single driver per bit can be passed unchanged.
            // A pre-resolved wire would already have lost the distinction
            // between competing values and an actual X driver.
            if external.is_some_and(|kind| kind != drivers.resolution)
                && (drivers.resolution != NetResolution::Wire
                    || drivers.overlapping
                    || drivers.variable_drive
                    || !drivers.children.is_empty())
            {
                let name = &modules[&owner].variables[&signal].path[0];
                return Err(net_resolution::multiple_drivers(name));
            }
            if participants
                .insert((scope, id), drivers.resolution)
                .is_some()
            {
                continue;
            }
            pending.extend(
                drivers
                    .children
                    .iter()
                    .map(|&(child, port)| (child, port, Some(drivers.resolution))),
            );
            pending.extend(
                drivers
                    .siblings
                    .iter()
                    .map(|&sibling| (scope, sibling, None)),
            );
        }
    }
    Ok(participants)
}

/// Only direct connections of resolved nets can share their bit ranges
/// and resolved value. A conversion or a variable starts a new driver.
fn collect(
    owner: ModuleId,
    module_ids: &HashMap<LoweredSvModuleKey, ModuleId>,
    modules: &HashMap<ModuleId, LoweredSvModule>,
    four_state: bool,
) -> Connections {
    let module = &modules[&owner];
    let wires = module
        .source
        .signals()
        .iter()
        .filter(|s| s.is_net() && s.hierarchical().is_none() && !s.is_unresolved_net())
        .map(|s| (s.name(), s.net_resolution()))
        .chain(
            module
                .source
                .ports()
                .iter()
                .filter(|p| p.is_net() && !p.is_unresolved_net())
                .map(|p| (p.name(), p.net_resolution())),
        );
    let local = ModuleDrivers::new(&module.source, &module.constants, &module.parameter_types);
    let resolved = net_resolution::ResolvedNets::of(&module.source, &local, four_state, |_| true);
    let mut connections = Connections::default();
    for (name, resolution) in wires {
        if !matches!(
            resolution,
            NetResolution::Wire | NetResolution::And | NetResolution::Or
        ) {
            continue;
        }
        let Some(&id) = module.signal_names.get(name) else {
            continue;
        };
        let var = &module.variables[&id];
        if var.is_4state
            && matches!(
                array_assignment_value(var),
                Some(sv::ir::ArrayAssignmentValue::Packed(_))
            )
            && !module.interconnect_names.contains(name)
            && (local.local(name).is_empty() || resolved.by_strength(name))
        {
            connections.insert(
                id,
                Drivers {
                    resolution,
                    overlapping: driver_ranges_overlap(&local.continuous(name)),
                    variable_drive: false,
                    children: Vec::new(),
                    siblings: Vec::new(),
                },
            );
        }
    }
    // The analyzer has already resolved bidirectional switches and
    // independently delayed bits locally. A drive arriving at such a
    // terminal would have to enter that circuit before its resolution.
    for key in module.signal_names.keys() {
        if let Some((name, _)) = strength_format::terminal(key)
            && let Some(id) = module.signal_names.get(name)
        {
            connections.remove(id);
        }
    }
    for var in module.variables.values() {
        if let Some(slot) = var.force_control
            && (!slot.procedural || slot.foreign || module.variables[&slot.target].kind.is_port())
        {
            connections.remove(&slot.target);
        }
    }
    visit_child_outputs(module, module_ids, modules, |child_id, formal, expr| {
        let child = &modules[&child_id];
        let parts = strength_format::ports::input_parts(
            expr,
            &module.variables,
            &module.signal_names,
            &module.constants,
            &module.parameter_types,
        );
        let Some((port, parts)) =
            child
                .signal_names
                .get(formal)
                .copied()
                .zip(parts)
                .filter(|(port, parts)| {
                    let width = parts.iter().try_fold(0usize, |sum, p| {
                        sum.checked_add(p.access.msb - p.access.lsb + 1)
                    });
                    let formal = &child.variables[port];
                    !parts.is_empty()
                        && width.is_some_and(|width| {
                            formal.kind == VariableKind::Inout || width == formal.width
                        })
                })
        else {
            let mut targets = Vec::new();
            output_connection_targets(expr, &mut targets);
            for name in targets {
                if let Some(id) = module.signal_names.get(name) {
                    connections.remove(id);
                }
            }
            return;
        };
        // An output variable drives the receiving net by an implicit
        // continuous assignment (23.3.3.2). There is no readback into
        // its storage or connection between separate actuals.
        if strength_format::ports::variable_output(child, port) {
            for part in parts {
                if let Some(drivers) = connections.get_mut(&part.signal) {
                    drivers.variable_drive = true;
                }
            }
            return;
        }
        // A split port needs its complete readback, including the bits
        // that do not themselves have competing drivers. Link all the
        // pieces via one common endpoint to keep this linear in size.
        let first = parts[0].signal;
        if let Some(drivers) = connections.get_mut(&first) {
            drivers.children.push((child_id, port));
            drivers.siblings.extend(parts[1..].iter().map(|p| p.signal));
        }
        for part in &parts[1..] {
            if let Some(drivers) = connections.get_mut(&part.signal) {
                drivers.children.push((child_id, port));
                drivers.siblings.push(first);
            }
        }
    });
    connections
}
