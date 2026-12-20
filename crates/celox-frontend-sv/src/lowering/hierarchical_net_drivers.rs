//! Continuous drivers in different scopes meet at a net instance (IEEE
//! 1800-2023 6.5, 6.6, 23.6). Keep the value of each driver in its source
//! scope and use the ordinary net resolution tables at their common root.
use super::*;
use celox_frontend_core::symbolic::artifact::{HierarchicalBinding, HierarchicalStart};

type Path = Vec<(String, usize)>;
type Address = (Path, SourceVarId);
type Net = (ModuleId, SourceVarId);

#[derive(Default)]
pub(crate) struct DriverOrigins {
    pub(super) assignments: HashMap<usize, usize>,
    // Path index and number of low bits supplied by an unsigned output.
    // The remaining high bits of this connection are driven zeros.
    pub(super) zero_extensions: Vec<(usize, usize)>,
}

fn unsupported(detail: impl Into<String>) -> ParserError {
    ParserError::unsupported(
        sv::SV_FRONTEND_TRACKING_ISSUE,
        LoweringPhase::SimulatorParser,
        "hierarchical net driver",
        detail.into(),
        None,
    )
}

fn private_variable(
    module: &mut SimModule,
    next: &mut u32,
    mut variable: SymbolicVariable,
) -> SourceVarId {
    let id = SourceVarId(*next);
    *next += 1;
    variable.path = vec![format!("$net_driver[{}]", id.0)];
    variable.kind = VariableKind::Variable;
    module.variables.insert(id, variable);
    id
}

fn root_reference(
    root: &mut SimModule,
    next: &mut u32,
    addr: &Address,
    owner: ModuleId,
    metadata: &SymbolicVariable,
) -> SourceVarId {
    if addr.0.is_empty() {
        return addr.1;
    }
    let id = private_variable(root, next, metadata.clone());
    root.hierarchical_bindings.insert(
        id,
        HierarchicalBinding {
            start: HierarchicalStart::Root,
            path: addr.0.clone(),
            targets: vec![(owner, addr.1)],
        },
    );
    id
}

/// The storage a path in an instance writes, including input connections
/// in its parent and references relative to the instance making the write.
fn destination(
    path: &Path,
    module: &SimModule,
    id: SourceVarId,
    instances: &HashMap<Path, ModuleId>,
) -> Option<Address> {
    if let Some(port) = module.instance_ports.get(id) {
        let mut child = path.clone();
        child.push((port.name.clone(), port.index));
        return Some((child, port.variable));
    }
    if let Some(binding) = module.hierarchical_bindings.get(&id) {
        let keep = match binding.start {
            HierarchicalStart::Root => 0,
            HierarchicalStart::Ancestor(levels) => path.len().saturating_sub(levels),
        };
        let mut target = path[..keep].to_vec();
        target.extend_from_slice(&binding.path);
        let owner = instances.get(&target)?;
        let (_, id) = binding.targets.iter().find(|(module, _)| module == owner)?;
        return Some((target, *id));
    }
    Some((path.clone(), id))
}

// An input connection is represented by a path in the parent targeting a
// child variable. Check possible targets once per specialization, before
// walking any concrete instance paths.
fn may_drive(module: &SimModule, owner: ModuleId, id: SourceVarId, nets: &HashSet<Net>) -> bool {
    if let Some(port) = module.instance_ports.get(id) {
        let base = module.instance_index(&port.name, 0);
        return nets.contains(&(
            module.instances[&port.name][port.index - base],
            port.variable,
        ));
    }
    module.hierarchical_bindings.get(&id).map_or_else(
        || nets.contains(&(owner, id)),
        |binding| binding.targets.iter().any(|net| nets.contains(net)),
    )
}

#[derive(Clone, Copy)]
struct Drive {
    strength: sv::ir::DriveStrength,
    // Local resolution has already combined drivers whose effective strength
    // can vary independently of the resulting logic value.
    mixed_strength: bool,
    unknown_literal: bool,
    floating: bool,
    inout_connection: bool,
}

impl Drive {
    const STRONG: Self = Self {
        strength: sv::ir::DriveStrength::STRONG,
        mixed_strength: false,
        unknown_literal: false,
        floating: false,
        inout_connection: false,
    };

    fn from_assignment(process: &sv::ir::CombProcess, four_state: bool) -> Self {
        Drive {
            strength: process
                .drive_strength()
                .unwrap_or(sv::ir::DriveStrength::STRONG),
            mixed_strength: process.is_three_state_gate(),
            unknown_literal: !four_state
                && process.body().iter().any(|statement| match statement {
                    sv::ir::Stmt::Assign { rhs, .. } | sv::ir::Stmt::AssignConcat { rhs, .. } => {
                        needs_state_mode_rewrite(rhs, false)
                    }
                    _ => true,
                }),
            ..Drive::STRONG
        }
    }

    fn merge(&mut self, other: Self) {
        self.mixed_strength |= other.mixed_strength || self.strength != other.strength;
        self.unknown_literal |= other.unknown_literal || self.floating != other.floating;
        self.floating &= other.floating;
        self.inout_connection |= other.inout_connection;
    }
}

/// Recover source-level facts before a lowered output connection loses
/// its net's strength or a two-state expression loses an X/Z literal.
struct DriverFacts<'a> {
    modules: &'a HashMap<ModuleId, SimModule>,
    instances: &'a HashMap<Path, ModuleId>,
    lowered: &'a HashMap<ModuleId, LoweredSvModule>,
    origins: &'a HashMap<ModuleId, DriverOrigins>,
    padding: HashSet<(ModuleId, usize)>,
    foreign: HashMap<Address, Vec<(Path, ModuleId, usize)>>,
    local: HashMap<(ModuleId, SourceVarId, BitAccess), Drive>,
    four_state: bool,
}

impl DriverFacts<'_> {
    fn local(&mut self, owner: ModuleId, target: SourceVarId, access: BitAccess) -> Drive {
        if let Some(drive) = self.local.get(&(owner, target, access)) {
            return *drive;
        }
        let source = &self.lowered[&owner];
        let mut result: Option<Drive> = None;
        if let Some(variable) = source.variables.get(&target) {
            let processes = source.source.comb_processes();
            let drivers =
                ModuleDrivers::new(&source.source, &source.constants, &source.parameter_types);
            for (index, range) in drivers.continuous(&variable.path[0]) {
                if !net_driver_ranges_overlap(range, Some((access.lsb as i128, access.msb as i128)))
                {
                    continue;
                }
                let process = &processes[index];
                let drive = Drive::from_assignment(process, self.four_state);
                if let Some(previous) = &mut result {
                    previous.merge(drive);
                } else {
                    result = Some(drive);
                }
            }
        }
        let drive = result.unwrap_or(Drive::STRONG);
        self.local.insert((owner, target, access), drive);
        drive
    }

    /// Follow a net-to-net connection to the drivers in the actual instance.
    /// None means that the pending paths carry all bits of the connection.
    fn trace_net(
        &self,
        instance: &Path,
        owner: ModuleId,
        variable: SourceVarId,
        access: BitAccess,
        pending: &mut Vec<(Path, ModuleId, usize)>,
    ) -> Option<Drive> {
        let mut ranges = Vec::new();
        let mut add = |instance: &Path, module: ModuleId, index, bits: BitAccess| {
            if bits.msb >= access.lsb && bits.lsb <= access.msb {
                ranges.push((bits.lsb, bits.msb));
                pending.push((instance.clone(), module, index));
            }
        };
        let module = &self.modules[&owner];
        for (i, candidate) in module.comb_blocks.iter().enumerate() {
            if let Some(target) = candidate.target.var()
                && target.id == variable
            {
                add(instance, owner, i, target.access);
            }
        }
        if self.lowered[&owner].variables[&variable].kind == VariableKind::Input {
            let Some(((name, index), scope)) = instance.split_last() else {
                return Some(Drive::STRONG); // Host-driven input of the root.
            };
            let parent = scope.to_vec();
            let parent_id = self.instances[&parent];
            let parent_module = &self.modules[&parent_id];
            for (i, path) in parent_module.comb_blocks.iter().enumerate() {
                if let Some(target) = path.target.var()
                    && let Some(port) = parent_module.instance_ports.get(target.id)
                    && port.name == *name
                    && port.index == *index
                    && port.variable == variable
                {
                    add(&parent, parent_id, i, target.access);
                }
            }
        }
        if let Some(drivers) = self.foreign.get(&(instance.clone(), variable)) {
            for (scope, owner, i) in drivers {
                let target = self.modules[owner].comb_blocks[*i].target.var().unwrap();
                add(scope, *owner, *i, target.access);
            }
        }
        if ranges.is_empty() {
            return Some(Drive {
                floating: !self.four_state,
                ..Drive::STRONG
            });
        }
        if self.four_state {
            return None;
        }
        ranges.sort_unstable();
        let mut next = access.lsb;
        for (lsb, msb) in ranges {
            if lsb > next {
                break;
            }
            next = next.max(msb + 1);
        }
        (next <= access.msb).then_some(Drive {
            unknown_literal: true,
            ..Drive::STRONG
        })
    }

    fn path(&mut self, instance: &Path, owner: ModuleId, index: usize) -> Drive {
        let mut pending = vec![(instance.clone(), owner, index)];
        let mut result: Option<Drive> = None;
        let mut visited = HashSet::default();
        while let Some((instance, owner, index)) = pending.pop() {
            if !visited.insert((instance.clone(), index)) {
                continue;
            }
            let module = &self.modules[&owner];
            let path = &module.comb_blocks[index];
            let target = path.target.var().unwrap().id;
            let mut drive = Drive::STRONG;
            if self.padding.contains(&(owner, index)) {
                // Zero extension drives an ordinary strong zero.
            } else if let Some(&process) = self.origins[&owner].assignments.get(&index) {
                drive = Drive::from_assignment(
                    &self.lowered[&owner].source.comb_processes()[process],
                    self.four_state,
                );
            } else if let Some(port) = module.instance_ports.get(target) {
                let position = port.index - module.instance_index(&port.name, 0);
                let child = module.instances[&port.name][position];
                let formal = &self.lowered[&child].variables[&port.variable];
                drive.inout_connection = formal.kind == VariableKind::Inout;
                let actual = self.lowered[&owner]
                    .instances
                    .iter()
                    .filter(|i| i.instance_name == port.name)
                    .nth(position)
                    .and_then(|i| {
                        i.port_connections
                            .iter()
                            .find(|c| c.formal == formal.path[0])
                    })
                    .and_then(|c| c.actual_expr.as_ref());
                // A variable or expression drives the input at its own port
                // boundary. Connected nets transmit the source's strength.
                if formal.kind == VariableKind::Input
                    && let Some(sv::ir::Expr::Ident(name)) = actual
                    && let Some(&source) = self.lowered[&owner].signal_names.get(name)
                    && (self.lowered[&owner]
                        .source
                        .signals()
                        .iter()
                        .any(|s| s.name() == name && s.is_net())
                        || self.lowered[&owner]
                            .source
                            .ports()
                            .iter()
                            .any(|p| p.name() == name && p.is_net()))
                    && let Some(atom) = path.sources.iter().find(|atom| atom.id == source)
                {
                    let Some(found) =
                        self.trace_net(&instance, owner, source, atom.access, &mut pending)
                    else {
                        continue;
                    };
                    drive = found;
                } else if !self.four_state {
                    if let Some(actual) = actual {
                        drive.unknown_literal = needs_state_mode_rewrite(actual, false);
                    } else if formal.kind == VariableKind::Input {
                        let child = &self.lowered[&child];
                        if let Some(default) = child
                            .source
                            .ports()
                            .iter()
                            .find(|p| p.name() == formal.path[0])
                            .and_then(|p| p.default())
                        {
                            drive.unknown_literal =
                                sv::typecheck::context_size_const_integral_literal(
                                    default,
                                    &child.constants,
                                    &child.parameter_types,
                                    formal.width,
                                    formal.signed,
                                )
                                .is_none_or(|literal| literal.mask != BigUint::default());
                        } else {
                            // No external driver. A synthetic Z converted to two-state
                            // zero would incorrectly contend with a real driver.
                            drive.floating = true;
                        }
                    }
                }
            } else if path.transparent_copy
                && let Some((port, access)) = path
                    .sources
                    .iter()
                    .find_map(|a| Some((module.instance_ports.get(a.id)?, a.access)))
            {
                let position = port.index - module.instance_index(&port.name, 0);
                let child = module.instances[&port.name][position];
                let formal = &self.lowered[&child].variables[&port.variable];
                drive.inout_connection = formal.kind == VariableKind::Inout;
                if !drive.inout_connection
                    && self.lowered[&child]
                        .source
                        .ports()
                        .iter()
                        .any(|p| p.name() == formal.path[0] && p.is_net())
                {
                    let mut child_path = instance;
                    child_path.push((port.name.clone(), port.index));
                    let Some(found) =
                        self.trace_net(&child_path, child, port.variable, access, &mut pending)
                    else {
                        continue;
                    };
                    drive = found;
                }
            } else {
                drive = self.local(owner, target, path.target.var().unwrap().access);
            }
            if let Some(previous) = &mut result {
                previous.merge(drive);
            } else {
                result = Some(drive);
            }
        }
        result.unwrap_or(Drive::STRONG)
    }
}

/// Preserve each writer's locally resolved range in its own instance,
/// just like the private logic drivers. Pair the paths by net, including
/// connections that target the input port of a particular child instance.
fn separate_samples(
    owner: ModuleId,
    module: &mut SimModule,
    lowered: &HashMap<ModuleId, LoweredSvModule>,
    samples: &HashSet<Net>,
    relevant: &[(usize, SourceVarId)],
    next: &mut u32,
    local: &mut HashMap<(ModuleId, usize), SourceVarId>,
) {
    let signal = |module: &SimModule, id| {
        module
            .instance_ports
            .get(id)
            .map_or((None, owner, id), |port| {
                let pos = port.index - module.instance_index(&port.name, 0);
                let child = module.instances[&port.name][pos];
                (Some((port.name.clone(), port.index)), child, port.variable)
            })
    };
    let mut slots = HashMap::default();
    for index in 0..module.comb_blocks.len() {
        if let Some(&target) = module.comb_blocks[index].target.var()
            && may_drive(module, owner, target.id, samples)
        {
            let (instance, scope, sample) = signal(module, target.id);
            let id = *slots.entry((instance, scope, sample)).or_insert_with(|| {
                let variable = lowered[&scope].variables[&sample].to_symbolic_variable();
                private_variable(module, next, variable)
            });
            module.comb_blocks[index].target =
                LogicPathTarget::Var(VarAtomBase::new(id, target.access.lsb, target.access.msb));
        }
    }
    if slots.is_empty() {
        return;
    }
    for &(index, id) in relevant {
        let (instance, scope, var) = signal(module, id);
        let info = &lowered[&scope];
        let name = &info.variables[&var].path[0];
        if let Some(&sample) = info.signal_names.get(&strength_format::sample(name))
            && let Some(&slot) = slots.get(&(instance, scope, sample))
        {
            local.insert((owner, index), slot);
        }
    }
}

#[derive(Clone)]
struct Contribution {
    instance: Path,
    owner: ModuleId,
    index: usize,
    access: BitAccess,
    drive: Drive,
}

pub(super) fn resolve(
    root_id: ModuleId,
    modules: &mut HashMap<ModuleId, SimModule>,
    lowered: &HashMap<ModuleId, LoweredSvModule>,
    origins: &HashMap<ModuleId, DriverOrigins>,
    shared: &HashMap<Net, sv::ast::NetResolution>,
    four_state: bool,
    warnings: &mut Vec<crate::warning::PendingWarning>,
) -> Result<(), ParserError> {
    let mut nets = HashSet::<Net>::default();
    for (id, source) in lowered {
        let module = &modules[id];
        if module.hierarchical_bindings.is_empty() {
            continue;
        }
        let aliases: HashSet<_> = source
            .source
            .signals()
            .iter()
            .filter(|s| s.is_net() && s.hierarchical().is_some())
            .map(|s| source.signal_names[s.name()])
            .collect();
        if aliases.is_empty() {
            continue;
        }
        for target in module
            .comb_blocks
            .iter()
            .filter_map(|path| path.target.var())
        {
            if aliases.contains(&target.id)
                && let Some(binding) = module.hierarchical_bindings.get(&target.id)
            {
                nets.extend(binding.targets.iter().copied());
            }
        }
    }
    if nets.is_empty() {
        return Ok(());
    }

    // Both rewrites would otherwise claim the same local drivers and
    // publish competing values to the net's strength sample.
    if let Some(&(owner, id)) = nets.iter().find(|net| shared.contains_key(*net)) {
        let name = &lowered[&owner].variables[&id].path[0];
        return Err(unsupported(format!(
            "hierarchical drive of shared port net `{name}`"
        )));
    }

    // Split unsigned output padding before tracing net drivers through ports.
    // A high-impedance output leaves its data bits floating, while widening
    // still drives zero on the extension bits (also in a concatenated actual).
    let mut padding = HashSet::default();
    for (owner, origin) in origins {
        let module = modules.get_mut(owner).unwrap();
        for &(index, data_bits) in &origin.zero_extensions {
            let path = &module.comb_blocks[index];
            let target = path.target.var().unwrap();
            let (id, access) = (target.id, target.access);
            let mut upper = path.clone();
            let first = access.lsb + data_bits;
            upper.target = LogicPathTarget::Var(VarAtomBase::new(id, first, access.msb));
            upper.expr = module.arena.alloc(SLTNode::Constant(
                BigUint::default(),
                BigUint::default(),
                access.msb - first + 1,
                false,
            ))?;
            upper.sources.clear();
            upper.transparent_copy = false;
            if data_bits == 0 {
                module.comb_blocks[index] = upper;
                padding.insert((*owner, index));
            } else {
                let path = &mut module.comb_blocks[index];
                path.target = LogicPathTarget::Var(VarAtomBase::new(id, access.lsb, first - 1));
                path.expr = module.arena.alloc(SLTNode::Slice {
                    expr: path.expr,
                    access: BitAccess::new(0, data_bits - 1),
                })?;
                padding.insert((*owner, module.comb_blocks.len()));
                module.comb_blocks.push(upper);
            }
        }
    }

    let mut kinds = HashMap::default();
    let mut observed = HashMap::<_, HashMap<_, _>>::default();
    let mut samples = HashSet::default();
    for &(owner, id) in &nets {
        let source = &lowered[&owner];
        let name = &source.variables[&id].path[0];
        if (owner == root_id && source.variables[&id].kind == VariableKind::Input)
            || source
                .variables
                .values()
                .any(|v| v.force_control.is_some_and(|slot| slot.target == id))
        {
            return Err(unsupported(format!(
                "external or forced driver of `{name}`"
            )));
        }
        if source.variables[&id].kind == VariableKind::Input {
            warnings.push((
                crate::warning::FrontendWarningKind::DrivenInputPort {
                    port: format!("{}.{name}", source.source.name()),
                },
                None,
            ));
        }
        let resolution = source
            .source
            .signals()
            .iter()
            .find(|s| s.name() == name)
            .map(|s| s.net_resolution())
            .or_else(|| {
                source
                    .source
                    .ports()
                    .iter()
                    .find(|p| p.name() == name)
                    .map(|p| p.net_resolution())
            })
            .ok_or_else(|| unsupported(format!("missing net declaration for `{name}`")))?;
        kinds.insert((owner, id), resolution);
        if matches!(
            resolution,
            sv::ast::NetResolution::Wire | sv::ast::NetResolution::Single
        ) && let Some(&sample) = source.signal_names.get(&strength_format::sample(name))
        {
            observed.entry(owner).or_default().insert(id, sample);
            samples.insert((owner, sample));
        }
    }
    let mut instances = HashMap::default();
    let mut pending = vec![(Vec::new(), root_id)];
    while let Some((path, id)) = pending.pop() {
        let module = &modules[&id];
        for (name, children) in &module.instances {
            for (position, &child) in children.iter().enumerate() {
                let mut child_path = path.clone();
                child_path.push((name.clone(), module.instance_index(name, position)));
                pending.push((child_path, child));
            }
        }
        instances.insert(path, id);
    }

    // Plan the rewrite before touching shared module specializations. One
    // private slot per source path gives each concrete instance its own driver.
    let mut slots = std::collections::BTreeMap::new();
    let mut groups = std::collections::BTreeMap::<Address, Vec<Contribution>>::new();
    let relevant: HashMap<_, _> = modules
        .iter()
        .map(|(&owner, module)| {
            let indices: Vec<_> = module
                .comb_blocks
                .iter()
                .enumerate()
                .filter_map(|(i, driver)| {
                    let target = driver.target.var()?;
                    may_drive(module, owner, target.id, &nets).then_some((i, target.id))
                })
                .collect();
            (owner, indices)
        })
        .collect();
    let mut foreign = HashMap::<_, Vec<_>>::default();
    for (path, owner) in &instances {
        let module = &modules[owner];
        for &(index, id) in &relevant[owner] {
            if module.hierarchical_bindings.contains_key(&id) {
                let address = destination(path, module, id, &instances)
                    .ok_or_else(|| unsupported("unresolved net driver destination"))?;
                foreign
                    .entry(address)
                    .or_default()
                    .push((path.clone(), *owner, index));
            }
        }
    }
    let mut facts = DriverFacts {
        modules,
        instances: &instances,
        lowered,
        origins,
        padding,
        foreign,
        local: HashMap::default(),
        four_state,
    };
    for (path, owner) in &instances {
        let module = &modules[owner];
        let indices = &relevant[owner];
        for &(index, _) in indices {
            let driver = &module.comb_blocks[index];
            let target = driver.target.var().unwrap();
            let address = destination(path, module, target.id, &instances)
                .ok_or_else(|| unsupported("unresolved net driver destination"))?;
            let net = (instances[&address.0], address.1);
            if !nets.contains(&net) {
                continue;
            }
            if !net_resolution::joinable(driver) {
                return Err(unsupported("non-continuous net driver"));
            }
            slots
                .entry((*owner, index))
                .or_insert_with(|| modules[&net.0].variables[&net.1].clone());
            let drive = facts.path(path, *owner, index);
            if drive.floating {
                // The undriven bits already have their two-state default.
                continue;
            }
            groups.entry(address).or_default().push(Contribution {
                instance: path.clone(),
                owner: *owner,
                index,
                access: target.access,
                drive,
            });
        }
    }
    let mut next: HashMap<_, _> = modules
        .iter()
        .map(|(id, m)| (*id, m.variables.keys().map(|v| v.0).max().unwrap_or(0) + 1))
        .collect();
    let mut private = HashMap::default();
    for ((owner, index), metadata) in slots {
        let module = modules.get_mut(&owner).unwrap();
        let id = private_variable(module, next.get_mut(&owner).unwrap(), metadata);
        let target = module.comb_blocks[index].target.var().unwrap();
        module.comb_blocks[index].target =
            LogicPathTarget::Var(VarAtomBase::new(id, target.access.lsb, target.access.msb));
        private.insert((owner, index), id);
    }
    let mut local_samples = HashMap::default();
    if !observed.is_empty() {
        for (&owner, module) in modules.iter_mut() {
            separate_samples(
                owner,
                module,
                lowered,
                &samples,
                &relevant[&owner],
                next.get_mut(&owner).unwrap(),
                &mut local_samples,
            );
        }
        // A specialization may also have entirely undriven instances.
        for (path, owner) in &instances {
            if let Some(nets) = observed.get(owner) {
                for &id in nets.keys() {
                    groups.entry((path.clone(), id)).or_default();
                }
            }
        }
    }
    for (address, mut sources) in groups {
        let owner = instances[&address.0];
        let metadata = modules[&owner].variables[&address.1].clone();
        let resolution = kinds[&(owner, address.1)];
        sources.sort_by(|a, b| (&a.instance, a.index).cmp(&(&b.instance, b.index)));
        // Only competing bits require resolution. A disjoint part-select
        // may contain X/Z or use another strength independently.
        let mut ranges: Vec<_> = sources.iter().collect();
        ranges.sort_unstable_by_key(|source| source.access.lsb);
        let mut furthest = None;
        let mut competing = Vec::new();
        for (i, &source) in ranges.iter().enumerate() {
            if furthest.is_some_and(|msb| source.access.lsb <= msb)
                || ranges
                    .get(i + 1)
                    .is_some_and(|next| next.access.lsb <= source.access.msb)
            {
                competing.push(source);
            }
            furthest =
                Some(furthest.map_or(source.access.msb, |msb: usize| msb.max(source.access.msb)));
        }
        if sources.iter().any(|s| s.drive.inout_connection) {
            return Err(unsupported(format!(
                "hierarchical driver across the bidirectional connection of `{}`",
                metadata.path.join(".")
            )));
        }
        if competing.iter().any(|s| s.drive.unknown_literal) {
            return Err(unsupported(format!(
                "two-state resolution of an X/Z driver for `{}`",
                metadata.path.join(".")
            )));
        }
        let strengths: Vec<_> = sources
            .iter()
            .map(|source| {
                // Mixed-strength paths already carry their locally resolved value.
                // An unopposed path needs no second strength conversion.
                if source.drive.mixed_strength {
                    sv::ir::DriveStrength::STRONG
                } else {
                    source.drive.strength
                }
            })
            .collect();
        let explicit = strengths
            .iter()
            .any(|s| *s != sv::ir::DriveStrength::STRONG);
        if !competing.is_empty()
            && (matches!(
                resolution,
                sv::ast::NetResolution::Single | sv::ast::NetResolution::Interconnect
            ) || (resolution != sv::ast::NetResolution::Wire
                && competing
                    .iter()
                    .any(|s| s.drive.strength != sv::ir::DriveStrength::STRONG))
                || competing.iter().any(|source| source.drive.mixed_strength))
        {
            return Err(unsupported(format!(
                "multiple drivers with unresolved net type or strengths for `{}`",
                metadata.path.join(".")
            )));
        }
        let storage = observed
            .get(&owner)
            .and_then(|nets| nets.get(&address.1))
            .map(|&id| (id, modules[&owner].variables[&id].clone()));
        let root = modules.get_mut(&root_id).unwrap();
        let next = next.get_mut(&root_id).unwrap();
        let target = root_reference(root, next, &address, owner, &metadata);
        let sample = storage.as_ref().map(|(id, variable)| {
            let width = lowered[&owner].variables[&address.1].width;
            let id = root_reference(root, next, &(address.0, *id), owner, variable);
            net_resolution::Observed {
                strength: id,
                width,
                ports: &[],
            }
        });
        let mut drivers = Vec::new();
        let mut ranges = Vec::new();
        for Contribution {
            instance: path,
            owner: module,
            index,
            access,
            ..
        } in sources
        {
            if let Some((_, variable)) = &storage {
                ranges.push(
                    local_samples.get(&(module, index)).map(|&id| {
                        root_reference(root, next, &(path.clone(), id), module, variable)
                    }),
                );
            }
            let id = root_reference(
                root,
                next,
                &(path, private[&(module, index)]),
                module,
                &metadata,
            );
            let atom = VarAtomBase::new(id, access.lsb, access.msb);
            let expr = root.arena.alloc(SLTNode::Input {
                variable: id,
                signed: false,
                index: Vec::new(),
                access,
            })?;
            drivers.push(LogicPath {
                transparent_copy: true,
                target: LogicPathTarget::Var(VarAtomBase::new(target, access.lsb, access.msb)),
                expr,
                sources: [atom].into_iter().collect(),
                previous_sources: HashSet::default(),
                address_sources: HashSet::default(),
                local_inputs: Vec::new(),
                order_before: HashSet::default(),
                comb_capture_enable_sites: Vec::new(),
                comb_capture_enable_always: false,
                pre_lower_nodes: Vec::new(),
            });
        }
        let strengths = (explicit || sample.is_some()).then(|| {
            strengths
                .into_iter()
                .map(net_strength::Drive::Fixed)
                .collect::<Vec<_>>()
        });
        let joined = net_resolution::join(
            &mut root.arena,
            target,
            resolution,
            drivers,
            strengths.as_deref(),
            four_state,
            !metadata.metadata.is_4state,
            sample,
            &ranges,
        )
        .map_err(|error| unsupported(error.to_string()))?;
        root.comb_blocks.extend(joined);
    }
    Ok(())
}
