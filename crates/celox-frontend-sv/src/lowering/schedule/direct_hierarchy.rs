//! Bind each instance against the IR of its parameter specialization.
//! A port connection is an ordinary driver in the flattened evaluation order.
use super::*;
use celox_frontend_core::direct::{Expr, Op, Plan, Stmt};

pub(super) struct Hierarchy<'a> {
    pub modules: &'a HashMap<String, AnalyzedSvModule>,
    pub ids: &'a HashMap<LoweredSvModuleKey, ModuleId>,
    pub instances: &'a HashMap<ModuleId, hierarchy::ElaboratedModule>,
    pub analyses: &'a HashMap<ModuleId, sv::Ir>,
    pub resolved: &'a HashMap<ModuleId, sv::Ir>,
    pub references: &'a HashMap<ModuleId, Vec<hierarchy::HierarchicalReference>>,
    pub foreign_writes: &'a HashMap<ModuleId, HashMap<String, hierarchy::ForeignWrites>>,
    pub event_inputs: &'a event_inputs::Inputs,
    pub alias_partitions: &'a HashMap<ModuleId, Vec<ref_ports::AliasPartition>>,
    pub virtual_references: &'a HashMap<ModuleId, Vec<hierarchy::HierarchicalReference>>,
    pub virtual_instances: Option<&'a virtual_interfaces::Instances>,
    pub site_homes: &'a celox_design::SiteHomes,
    pub four_state: bool,
    pub mode: Interpretation,
    pub allow_inferred_latches: bool,
    pub temporaries: bool,
    pub foreign_references: &'a HashMap<ModuleId, HashSet<String>>,
}

// Only a plain nonblocking port has its writes ordered after *all*
// initial Active events, including a fill in another instance.
fn nonblocking_port(process: &sv::ir::FfProcess) -> bool {
    use sv::ir::Stmt;
    if process.events().len() != 1 {
        return false;
    }
    let mut calls = Vec::new();
    process.body().iter().all(|statement| {
        let mut plain = true;
        statement.walk(&mut |s| {
            plain &= matches!(
                s,
                Stmt::Assign {
                    nonblocking: true,
                    ..
                } | Stmt::If { .. }
                    | Stmt::Block { .. }
            );
            procedural::stmt_calls(s, &mut calls);
        });
        plain && calls.is_empty()
    })
}

/// Declaration initializers supply the starting values for each initial
/// block. A block may only read those values or its own prior assignments.
/// Keep this check after relocation so child blocks use absolute slots.
pub(super) fn constant_initializers(plan: &mut Plan) -> Option<()> {
    use celox_frontend_core::direct::{Action, Input};
    let mut declarations = HashSet::default();
    let mut overwritten = HashSet::default();
    plan.processes
        .sort_by_key(|p| p.kind != celox_design::ProcessKind::Initializer);
    for process in plan.processes.drain(..) {
        if process.frame.is_some() || process.assertion || process.deadline.is_some() {
            return None;
        }
        let initializer = process.kind == celox_design::ProcessKind::Initializer;
        let mut defined = declarations.clone();
        let mut writes = HashSet::default();
        let mut conditional_end = 0;
        for (pc, action) in process.actions.iter().enumerate() {
            let mut valid = true;
            let mut check = |input| {
                valid &= match input {
                    Input::Signal(id) => defined.contains(&id),
                    Input::Time => false,
                }
            };
            match action {
                Action::Assign(id, value) => {
                    // A partial memory load preserves untouched words from
                    // the declaration image or preceding procedural writes.
                    if let celox_frontend_core::direct::Op::ReadMemory(_, operands) = &value.op {
                        for arg in &operands[1..] {
                            arg.inputs(&mut check);
                        }
                    } else {
                        value.inputs(&mut check);
                    }
                    writes.insert(*id);
                    if pc >= conditional_end {
                        defined.insert(*id);
                    }
                }
                Action::Execute(stmt) => {
                    stmt.accesses(&mut check, &mut |id| {
                        writes.insert(id);
                    });
                    if pc >= conditional_end
                        && let celox_frontend_core::direct::Stmt::Store(id, _, _, _) = stmt
                    {
                        defined.insert(*id);
                    }
                }
                Action::IfFalse(test, target) => {
                    test.inputs(&mut check);
                    conditional_end = conditional_end.max(*target);
                }
                Action::Jump(target) => conditional_end = conditional_end.max(*target),
                _ => return None,
            }
            if !valid {
                return None;
            }
        }
        if initializer {
            declarations = defined;
        } else {
            // Other initial blocks cannot use this block's writes as
            // compile-time inputs, including a replaced declaration seed.
            overwritten.extend(writes);
            declarations.retain(|id| !overwritten.contains(id));
        }
        plan.startup.push(process.actions);
    }
    Some(())
}

// Both the final specialization identity and the source body matter.
// Interconnect resolution can clone a body into several specializations.
type ResolvedNets = HashMap<LoweredSvModuleKey, (ModuleId, NetModule<ModuleId>)>;

#[derive(Clone, Copy)]
struct Shared<'a> {
    keys: &'a [u32],
    names: &'a [String],
    time_format: bool,
    dump_ports: bool,
    nets: &'a ResolvedNets,
}

// A leaf has no child connections to bind in the shared design. Its
// local plan depends on its specialization and the fixed hierarchy-wide
// options. Record a first use without copying the plan. Only retain a
// template on repeat use, before connect relocates the local addresses.
type LeafPlans = HashMap<ModuleId, Option<Box<Plan>>>;

impl Hierarchy<'_> {
    fn resolve_nets(&self) -> Option<ResolvedNets> {
        let mut ids = self.ids.clone();
        let mut modules = HashMap::default();
        for (key, &id) in self.ids {
            let module = self.source(key)?;
            let constants = module_constants_with_overrides(module, &[]);
            let parameter_types = module_parameter_types(module);
            let decl = declare_variables(
                module,
                &constants,
                &parameter_types,
                &HashMap::default(),
                DeclarationMode::Direct,
                &mut Vec::new(),
            )
            .ok()?;
            modules.insert(
                id,
                NetModule {
                    source: std::sync::Arc::new(module.clone()),
                    variables: decl.variables,
                    signal_names: decl.name_to_id,
                    constants,
                    parameter_types,
                    instances: self.instances.get(&id)?.instances().to_vec(),
                    interconnect_names: interconnect_names(module),
                    interconnect_resolutions: HashMap::default(),
                    interconnect_element_resolutions: HashMap::default(),
                    inout_driven_inside: HashSet::default(),
                    body: id,
                },
            );
        }
        resolve_types(&mut ids, &mut modules, HashMap::default()).ok()?;
        ids.into_iter()
            .map(|(key, id)| Some((key, (id, modules.remove(&id)?))))
            .collect()
    }

    pub(super) fn lower(
        &self,
        key: &LoweredSvModuleKey,
        packages: &sv::Packages,
        design: &mut sv::Design,
        warnings: &mut Vec<crate::warning::PendingWarning>,
        failure: &mut Option<String>,
        identities: &mut Option<staging::Identities>,
    ) -> Result<Option<Plan>, sv::AnalyzerError> {
        // A diagnosed source error must not trigger a second lowering.
        let mut diagnostic = direct::Diagnostics {
            staged: identities.is_some(),
            ..Default::default()
        };
        let plan = self.try_lower(key, packages, design, &mut diagnostic, identities);
        if plan.is_some() {
            warnings.extend(diagnostic.warnings);
        }
        *failure = diagnostic.failure;
        match diagnostic.error {
            Some(error) => Err(error),
            None => Ok(plan),
        }
    }

    fn try_lower(
        &self,
        key: &LoweredSvModuleKey,
        packages: &sv::Packages,
        design: &mut sv::Design,
        diagnostic: &mut direct::Diagnostics,
        identities: &mut Option<staging::Identities>,
    ) -> Option<Plan> {
        // An object can be written through a handle in any instance.
        // Bind all its writers and waits to a single change counter.
        let mut properties = BTreeSet::default();
        let mut has_nets = false;
        let has_packages = packages
            .specialized_state_modules_unordered(design)
            .next()
            .is_some();
        let mut time_format = packages_call_time_format(packages, design);
        let mut dump_ports = false;
        {
            for (key, id) in self.ids {
                let source = self.resolved.get(id).or_else(|| self.analyses.get(id))?;
                let module = source.modules().iter().find(|m| m.name() == key.name)?;
                let tasks = ff::shared_tasks(module);
                time_format |= tasks.time_format;
                dump_ports |= tasks.dump_ports;
                if self.ids.len() > 1 || has_packages || diagnostic.staged {
                    ff::watched_properties(module, &mut properties);
                }
                has_nets |= module.ports().iter().any(|p| p.is_interconnect())
                    || module.signals().iter().any(|s| s.is_interconnect());
            }
            package_watched_properties(packages, design, &mut properties);
        }
        let names = property_change_names(&properties);
        let keys: Vec<_> = properties.into_iter().collect();
        let nets = if has_nets {
            self.resolve_nets()?
        } else {
            ResolvedNets::default()
        };
        let shared = Shared {
            keys: &keys,
            names: &names,
            time_format,
            dump_ports,
            nets: &nets,
        };
        let mut plan = self.instance(
            key,
            0,
            shared,
            design,
            &mut LeafPlans::default(),
            diagnostic,
            identities.as_mut(),
        )?;
        if !self.references.is_empty()
            || self.virtual_instances.is_some()
            || !plan.bindings.is_empty()
        {
            self.bind_references(&mut plan, self.ids[key], identities.as_mut())
                .or_else(|| {
                    diagnostic.failure.get_or_insert_with(|| {
                        format!("hierarchical references in module `{}`", key.name)
                    });
                    None
                })?;
        }
        if has_packages || !keys.is_empty() || time_format {
            self.packages(&mut plan, packages, design, shared, diagnostic, identities)
                .or_else(|| {
                    diagnostic
                        .failure
                        .get_or_insert_with(|| format!("package state in module `{}`", key.name));
                    None
                })?;
        }
        if self.mode == Interpretation::Rtl && !plan.processes.is_empty() {
            constant_initializers(&mut plan).or_else(|| {
                diagnostic.failure.get_or_insert_with(|| {
                    format!(
                        "initial block requires timed simulation in module `{}`",
                        key.name
                    )
                });
                None
            })?;
        }
        direct::bind_forces(&mut plan, self.four_state)?;
        super::bind_direct_events(&mut plan, self.mode).or_else(|| {
            diagnostic.failure.get_or_insert_with(|| {
                format!("clock and reset connections in module `{}`", key.name)
            });
            None
        })?;
        plan.bind_host_scopes(self.site_homes).or_else(|| {
            diagnostic
                .failure
                .get_or_insert_with(|| format!("runtime event scopes in module `{}`", key.name));
            None
        })?;
        // Bindings use flattened names. Restore the declared paths only
        // after resolving the references, including forwarded formals.
        if self
            .modules
            .values()
            .any(|m| !m.interface_member_paths.is_empty())
        {
            let mut end = plan.variables.len();
            for (name, first) in plan
                .instances
                .iter()
                .rev()
                .map(|instance| (&instance.name, instance.first))
                .chain(std::iter::once((&plan.name, 0)))
            {
                if let Some(module) = self.modules.get(name)
                    && !module.interface_member_paths.is_empty()
                {
                    for variable in &mut plan.variables[first..end] {
                        if let [flat] = variable.path.as_slice()
                            && let Some(path) =
                                restore_interface_path(flat, &module.interface_member_paths)
                        {
                            variable.path = path;
                        }
                    }
                }
                end = first;
            }
        }
        // Package initialization added no per-instance root declaration.
        if let Some(ids) = identities {
            ids.procedures.resize(plan.processes.len(), None);
        }
        plan.try_schedule_with_swaps(|i, j| {
            if let Some(ids) = identities {
                ids.procedures.swap(i, j);
            }
        })
        .map_err(|reason| diagnostic.failure = Some(reason))
        .ok()
    }

    // Every specialization and every imported function shares one
    // instance of each package. Resolve imports only after allocating
    // the packages, which can themselves import other packages.
    fn packages(
        &self,
        plan: &mut Plan,
        packages: &sv::Packages,
        design: &sv::Design,
        shared: Shared<'_>,
        diagnostic: &mut direct::Diagnostics,
        identities: &mut Option<staging::Identities>,
    ) -> Option<()> {
        let Shared {
            keys,
            names,
            time_format,
            ..
        } = shared;
        let mut storage = HashMap::default();
        let modules = shared_package_states(
            packages.specialized_state_modules(design),
            names,
            time_format,
        );
        for (index, module) in modules.into_iter().enumerate() {
            let mut state = direct::lower_with(
                &module,
                self.four_state,
                self.mode,
                self.allow_inferred_latches,
                SharedAlways {
                    event_inputs: self.event_inputs.package(module.name()),
                    ..Default::default()
                },
                &HashMap::default(),
                &[],
                keys,
                false,
                None,
                || Some(HashSet::default()),
                &HashMap::default(),
                diagnostic,
                identities.as_mut().map(|ids| {
                    let id = ModuleId(self.ids.len().max(shared.nets.len()) + index);
                    ids.package(id)
                }),
                |_, _, _| Some(()),
            )?;
            let name = module.name();
            state.scale = super::super::specialize::scope_time_scale(packages, name).ok()?;
            let base = plan.variables.len();
            let mut names = HashMap::default();
            for (slot, variable) in state.variables.iter().enumerate() {
                if let [name] = variable.path.as_slice() {
                    names.insert(name.clone(), base + slot);
                }
            }
            if storage.insert(name.to_owned(), names).is_some() {
                return None;
            }
            plan.append(&format!("{name}::"), state);
        }
        let mut slots: Vec<_> = (0..plan.variables.len()).collect();
        for (alias, package, name) in plan.imports.drain(..) {
            let slot = *storage.get(&package)?.get(&name)?;
            if plan.variables[alias].metadata != plan.variables[slot].metadata
                || plan.variables[alias].kind != celox_design::DomainKind::Other
            {
                return None;
            }
            slots[alias] = slot;
        }
        // A ref actual or a hierarchical name can itself be an import.
        // Host state addresses must resolve to the package in one lookup.
        for owner in plan.bindings.values_mut() {
            *owner = slots[*owner];
        }
        plan.bind_references(&slots);
        Some(())
    }

    // Bind after linking the entire tree. Different instances of one
    // specialization can refer to different objects in their parents.
    fn bind_references(
        &self,
        plan: &mut Plan,
        root: ModuleId,
        identities: Option<&mut staging::Identities>,
    ) -> Option<()> {
        use celox_frontend_core::symbolic::artifact::HierarchicalStart;
        let mut scopes = HashMap::default();
        let mut scopes_in_order = std::iter::once((&[][..], 0, root)).collect::<Vec<_>>();
        scopes.insert(&[][..], (0, root));
        for (i, instance) in plan.instances.iter().enumerate() {
            let (name, parent) = instance.path.split_last()?;
            let (_, module) = scopes.get(parent)?;
            let child = self.instances[module].instance_at(name)?;
            let id = *self.ids.get(&LoweredSvModuleKey::instance_key(child))?;
            scopes.insert(instance.path.as_slice(), (i + 1, id));
            scopes_in_order.push((instance.path.as_slice(), i + 1, id));
        }
        let find = |scope: usize, name: &str| {
            let start = if scope == 0 {
                0
            } else {
                plan.instances[scope - 1].first
            };
            let end = plan
                .instances
                .get(scope)
                .map_or(plan.variables.len(), |i| i.first);
            (start..end).find(|&i| plan.variables[i].path.first().is_some_and(|s| s == name))
        };
        let mut slots: Vec<usize> = (0..plan.variables.len()).collect();
        let mut referenced_nets = HashMap::default();
        for (path, scope, module) in scopes_in_order {
            if let Some(instances) = self.virtual_instances {
                // A specialization can be instantiated repeatedly. Bind
                // its identity in this scope, before declaration initializers.
                let start = if scope == 0 {
                    0
                } else {
                    plan.instances[scope - 1].first
                };
                let end = plan
                    .instances
                    .get(scope)
                    .map_or(plan.variables.len(), |i| i.first);
                for address in start..end {
                    let var = &plan.variables[address];
                    let [name] = var.path.as_slice() else {
                        continue;
                    };
                    if let Some(sv::VirtualInterfaceSignal::Identity { handle }) =
                        sv::VirtualInterfaceSignal::of(name)
                    {
                        let value = instances.identity(path, handle)?;
                        plan.initial.push(InitialStateValue {
                            address,
                            data: celox_design::InitialStateData::Packed {
                                value: value.into(),
                                mask: BigUint::default(),
                                written_mask: (BigUint::from(1u8) << var.width) - 1u8,
                            },
                        });
                    }
                }
            }
            for reference in self
                .references
                .get(&module)
                .into_iter()
                .chain(self.virtual_references.get(&module))
                .flatten()
            {
                if reference.signal.local || reference.signal.constant.is_some() {
                    continue;
                }
                let mut target = match reference.start {
                    HierarchicalStart::Root => Vec::new(),
                    HierarchicalStart::Ancestor(levels) => {
                        path[..path.len().checked_sub(levels)?].to_vec()
                    }
                };
                target.extend(reference.path.iter().cloned());
                let &(owner, id) = scopes.get(target.as_slice())?;
                let (_, name) = reference.targets.iter().find(|(key, _)| *key == id)?;
                let alias = find(scope, &reference.signal.name)?;
                let slot = find(owner, name)?;
                if plan.variables[alias].width != plan.variables[slot].width {
                    return None;
                }
                if reference.signal.is_net {
                    let (key, _) = self.ids.iter().find(|(_, target)| **target == id)?;
                    let target = self.source(key)?;
                    if let Some(kind) = target
                        .signals()
                        .iter()
                        .find(|s| s.name() == name)
                        .map(|s| s.net_resolution())
                        .or_else(|| {
                            target
                                .ports()
                                .iter()
                                .find(|p| p.name() == name)
                                .map(|p| p.net_resolution())
                        })
                    {
                        referenced_nets.insert(slot, kind);
                    }
                }
                if let Some(local) = plan.forces.iter().find(|f| f.target == alias) {
                    let target = plan.forces.iter().find(|f| f.target == slot)?;
                    slots[local.enable] = target.enable;
                    slots[local.value] = target.value;
                    if let (Some(left), Some(right)) = (local.hold, target.hold) {
                        slots[left] = right;
                    }
                }
                slots[alias] = slot;
            }
        }
        // Each ref formal names a variable in its parent. Follow these
        // edges through other formals and hierarchical references before
        // relocating any instructions, so every reader sees the same cell.
        for (formal, actual) in std::mem::take(&mut plan.bindings) {
            slots[formal] = actual;
        }
        for i in 0..slots.len() {
            let mut owner = slots[i];
            let mut remaining = slots.len();
            while slots[owner] != owner {
                owner = slots[owner];
                remaining = remaining.checked_sub(1)?;
            }
            slots[i] = owner;
        }
        for (alias, &target) in slots.iter().enumerate() {
            if alias == target {
                continue;
            }
            // Ordinary wire inouts have collapsed to their final owner.
            // Resolve the relocated drivers there so every formal reads
            // the same value, including through nested port connections.
            if plan.variables[alias].var_kind == VariableKind::Inout {
                referenced_nets.insert(target, sv::ast::NetResolution::Wire);
            }
            let source = plan.variables[alias].metadata.clone();
            if source.kind != celox_design::DomainKind::Other {
                let actual = &mut plan.variables[target].metadata;
                if actual.kind != celox_design::DomainKind::Other && actual.kind != source.kind {
                    return None;
                }
                actual.kind = source.kind;
                actual.type_kind = source.type_kind;
                plan.variables[alias].metadata.kind = celox_design::DomainKind::Other;
            }
        }
        // Literal-only initial blocks can initialize clocked storage.
        // A write through a hierarchical name must follow the owner's
        // declaration initializer, even if the parent was linked first.
        let writes_foreign = |p: &celox_frontend_core::direct::Process| {
            p.kind == celox_design::ProcessKind::Initializer && p.actions.iter().any(|action| {
                matches!(action, celox_frontend_core::direct::Action::Assign(i, _) if slots[*i] != *i)
            })
        };
        if plan.processes.iter().any(writes_foreign) {
            if let Some(ids) = identities {
                assert_eq!(ids.procedures.len(), plan.processes.len());
                let mut paired: Vec<_> = plan
                    .processes
                    .drain(..)
                    .zip(ids.procedures.drain(..))
                    .collect();
                paired.sort_by_key(|(p, _)| writes_foreign(p));
                (plan.processes, ids.procedures) = paired.into_iter().unzip();
            } else {
                plan.processes.sort_by_key(writes_foreign);
            }
            // The group key is the position of the first process in a
            // program instance. Preserve membership across the move.
            let mut programs = HashMap::default();
            for (index, p) in plan.processes.iter_mut().enumerate() {
                if let Some(group) = &mut p.program {
                    *group = *programs.entry(*group).or_insert(index);
                }
            }
        }
        plan.bind_references(&slots);
        direct::join_references(plan, &referenced_nets, self.four_state)
    }

    fn source(&self, key: &LoweredSvModuleKey) -> Option<&sv::ir::Module> {
        let id = if key.interconnect_descriptor.is_empty() {
            self.ids.get(key)?
        } else {
            self.ids.get(&cloned_from(key))?
        };
        self.resolved
            .get(id)
            .or_else(|| self.analyses.get(id))?
            .modules()
            .iter()
            .find(|m| m.name() == key.name)
    }

    // A lone local drive can meet other drivers on either side of an
    // inout. Split its polarities before a two-state assignment loses Z.
    fn inout_nets<'a>(
        &self,
        module: &'a sv::ir::Module,
        children: &'a [LoweredSvInstance],
    ) -> Option<HashSet<&'a str>> {
        use sv::ir::PortDirection::Inout;

        let mut names: HashSet<_> = module
            .ports()
            .iter()
            .filter(|p| p.direction() == Inout)
            .map(|p| p.name())
            .collect();
        for instance in children {
            let source = self.source(&LoweredSvModuleKey::instance_key(instance))?;
            // Match the effective directions used when lowering the child.
            let coerced = source.coerce_driven_input_nets();
            let child = coerced.as_ref().unwrap_or(source);
            let ports: HashSet<_> = child
                .ports()
                .iter()
                .filter(|p| p.direction() == Inout)
                .map(|p| p.name())
                .collect();
            for connection in &instance.port_connections {
                if ports.contains(connection.formal.as_str())
                    && let Some(sv::ir::Expr::Ident(name)) = &connection.actual_expr
                {
                    names.insert(name.as_str());
                }
            }
        }
        Some(names)
    }

    #[allow(clippy::too_many_arguments)]
    fn instance(
        &self,
        key: &LoweredSvModuleKey,
        depth: usize,
        properties: Shared<'_>,
        design: &mut sv::Design,
        leaves: &mut LeafPlans,
        diagnostic: &mut direct::Diagnostics,
        identities: Option<&mut staging::Identities>,
    ) -> Option<Plan> {
        let Shared {
            keys,
            names: property_names,
            time_format,
            dump_ports,
            nets,
        } = properties;
        let resolved = nets.get(key).map(|(_, graph)| graph);
        let id = match resolved {
            Some(graph) => graph.body,
            None => *self.ids.get(key)?,
        };
        if depth >= self.ids.len() || !key.force_signals.is_empty() {
            return None;
        }
        let children = match resolved {
            Some(graph) => graph.instances.as_slice(),
            None => self.instances.get(&id)?.instances(),
        };
        // Resolved interconnects can specialize the same module body
        // with different port descriptors. Bind each such graph separately.
        let reusable = depth != 0 && resolved.is_none() && children.is_empty();
        if reusable && let Some(Some(template)) = leaves.get(&id) {
            if let Some(ids) = identities {
                ids.instance(id);
            }
            return Some((**template).clone());
        }
        let warnings = diagnostic.warnings.len();
        let module = self.source(key)?;
        let coerced = (depth != 0)
            .then(|| module.coerce_driven_input_nets())
            .flatten();
        let module = coerced.as_ref().unwrap_or(module);
        if depth == 0
            && module
                .ports()
                .iter()
                .any(|p| p.direction() == sv::ir::PortDirection::Inout)
        {
            return None;
        }
        if self.virtual_instances.is_none() && !module.interface_handles().is_empty() {
            return None;
        }
        let shared;
        let module = if keys.is_empty() {
            module
        } else {
            shared = module.clone().with_shared_variables(
                ff::PROPERTY_CHANGES,
                property_names,
                ff::PROPERTY_CHANGES_WIDTH,
            );
            &shared
        };
        let formatted;
        let module = if time_format {
            formatted = module.clone().with_shared_variables(
                ff::TIME_FORMAT,
                &[ff::TIME_FORMAT.to_owned()],
                celox_design::time_format::WIDTH,
            );
            &formatted
        } else {
            module
        };
        // A blocking write from another instance can interleave a local
        // nonblocking update to the same word. Keep the queued write's
        // mask and position in the common process kernel.
        let timed;
        let module = if self.mode == Interpretation::Timed
            && let Some(foreign) = self.foreign_writes.get(&id)
            && !module.ff_processes().is_empty()
        {
            let shared = |process: &sv::ir::FfProcess| {
                if process.is_always_ff() {
                    return false;
                }
                let mut written = HashSet::default();
                procedural::written_names_with_calls(module, process.body(), &mut written);
                written.iter().any(|name| {
                    // A memory filled only at startup has no competing
                    // foreign update when the clocked port publishes.
                    foreign.get(name).is_some_and(|writes| {
                        writes.repeating != 0
                            || writes.deferred
                            || !nonblocking_port(process)
                            || !module.signals().iter().any(|signal| {
                                signal.name() == name
                                    && !signal.r#type().unpacked_ranges().is_empty()
                            })
                    }) || self
                        .references
                        .get(&id)
                        .is_some_and(|refs| refs.iter().any(|r| r.signal.name == *name))
                })
            };
            timed = module.clone().run_edge_processes_as_processes(shared);
            &timed
        } else {
            module
        };
        let mut resized_nets = std::collections::BTreeMap::new();
        let mut plan = direct::lower_with(
            module,
            self.four_state,
            self.mode,
            self.allow_inferred_latches,
            SharedAlways {
                temporaries: self.temporaries,
                event_inputs: self.event_inputs.module(id),
                foreign_references: self
                    .foreign_references
                    .get(&id)
                    .unwrap_or(&HashSet::default()),
                ..Default::default()
            },
            self.foreign_writes.get(&id).unwrap_or(&HashMap::default()),
            self.alias_partitions.get(&id).map_or(&[], Vec::as_slice),
            keys,
            dump_ports,
            resolved,
            || self.inout_nets(module, children),
            &self.modules[&key.name].interface_member_paths,
            diagnostic,
            identities.map(|ids| ids.recording(id, nets.get(key).map_or(id, |(id, _)| *id))),
            |ctx, plan, mut identities| {
                let mut indices = HashMap::default();
                let mut row_drivers = HashMap::default();
                let has_aggregate = !children.is_empty()
                    && (module
                        .ports()
                        .iter()
                        .any(|p| needs_aggregate_check(p.r#type()))
                        || module
                            .signals()
                            .iter()
                            .any(|s| needs_aggregate_check(s.r#type())));
                for instance in children {
                    // Static interface members use the ordinary port connections.
                    // The separate interface actuals identify the home of %m
                    // in imported tasks, which are checked at the call site.
                    // Instance records arrive in increasing numeric index order,
                    // independent of the declaration order used for port slices.
                    let offset = indices.entry(&instance.instance_name).or_insert(0usize);
                    if *offset >= instance.array_element.map_or(1, |(_, count)| count) {
                        return None;
                    }
                    let index = instance.element_index().unwrap_or(0);
                    *offset += 1;
                    let key = LoweredSvModuleKey::instance_key(instance);
                    let source = self.source(&key)?;
                    // Bind patterns against the specialized formal type. Keep
                    // ordinary connections borrowed throughout elaboration.
                    let mut connections = expand_structure_connections(
                        &instance.port_connections,
                        module,
                        source,
                        Some(design),
                    )
                    .ok()?;
                    if connections.iter().any(|conn| conn.bound_pattern.is_some()) {
                        bind_port_patterns(connections.to_mut(), source, design).ok()?;
                    }
                    if has_aggregate
                        || source
                            .ports()
                            .iter()
                            .any(|p| needs_aggregate_check(p.r#type()))
                        || connections.iter().any(|c| c.union_actual.is_some())
                    {
                        for i in 0..connections.len() {
                            if let Some((position, count)) = instance.array_element
                                && let Some(selected) = record_port_row(
                                    module,
                                    source,
                                    &connections[i],
                                    position,
                                    count,
                                    Some(design),
                                )
                            {
                                connections.to_mut()[i] = selected;
                            }
                            let conn = &connections[i];
                            if let Some(expr) = &conn.actual_expr
                                && let Some(port) =
                                    source.ports().iter().find(|p| p.name() == conn.formal)
                                && port.direction() == sv::ir::PortDirection::Output
                                && port.r#type().container().is_some()
                                && port.r#type().fixed_record_array().is_some()
                            {
                                let (name, range) = match expr {
                                    sv::ir::Expr::Ident(name) => (name.as_str(), None),
                                    _ => {
                                        let RecordRow { name, range, .. } = output_record_row(
                                            module,
                                            expr,
                                            ctx.constants,
                                            ctx.parameters,
                                        )?;
                                        (name, Some(range))
                                    }
                                };
                                let drivers: &mut Vec<_> =
                                    row_drivers.entry(name.to_owned()).or_default();
                                drivers.push((drivers.len(), range));
                            }
                        }
                        check_aggregate_port_connections(module, source, &connections, design)
                            .ok()?;
                    }
                    if connections.iter().any(|c| c.implicit) {
                        check_implicit_port_connections(
                            module,
                            source,
                            &connections,
                            instance.array_element.map(|(_, count)| count),
                            design,
                        )
                        .ok()?;
                    }
                    let child = self.instance(
                        &key,
                        depth + 1,
                        properties,
                        design,
                        leaves,
                        ctx.diagnostic,
                        identities.as_deref_mut(),
                    )?;
                    connect(
                        ctx,
                        plan,
                        child,
                        Some(source),
                        &connections,
                        instance,
                        index,
                        &mut resized_nets,
                    )
                    .or_else(|| {
                        ctx.diagnostic.failure = Some(format!(
                            "port connection on `{}.{}`",
                            module.name(),
                            instance.instance_name
                        ));
                        None
                    })?;
                }
                if !row_drivers.is_empty() {
                    let drivers = ModuleDrivers::new(module, ctx.constants, ctx.parameters);
                    for (name, ranges) in row_drivers {
                        validate_output_drivers(&drivers, &name, ranges).ok()?;
                    }
                }
                Some(())
            },
        )
        .or_else(|| {
            diagnostic.failure.get_or_insert_with(|| {
                format!("signal or process declarations in module `{}`", key.name)
            });
            None
        })?;
        if !resized_nets.is_empty() {
            join_inouts(&mut plan, resized_nets, self.four_state)?;
        }
        let base = self.modules.get(&key.name)?;
        plan.scale = super::super::specialize::scope_time_scale(&base.packages, &base.name).ok()?;
        // Emit diagnostics for every instance, including repeated warnings.
        if reusable
            && diagnostic.warnings.len() == warnings
            && diagnostic.error.is_none()
            && diagnostic.failure.is_none()
        {
            leaves
                .entry(id)
                .and_modify(|slot| *slot = Some(Box::new(plan.clone())))
                .or_default();
        }
        Some(plan)
    }
}

/// A driver which crosses the end of the connected range supplies both
/// the actual and the private high bits. Evaluate its expression once.
fn split_drive(plan: &mut Plan, value: Expr, low: usize, four_state: bool) -> Option<(Expr, Expr)> {
    let width = value.width;
    let source = if matches!(value.op, Op::Read(_) | Op::Const(..)) {
        value
    } else {
        let slot = direct::stateful::slot(plan, "inout_drive", width, four_state)?;
        plan.comb.push(Stmt::Assign(slot, value));
        Expr {
            width,
            signed: false,
            op: Op::Read(slot),
        }
    };
    Some((
        Expr {
            width: low,
            signed: false,
            op: Op::Select(Box::new(source.clone()), 0),
        },
        Expr {
            width: width - low,
            signed: false,
            op: Op::Select(Box::new(source), low),
        },
    ))
}

/// Move each formal's raw drives to the matching range of the actual
/// (23.3.3). A wider formal resolves its unconnected bits locally.
pub(super) fn join_inouts(
    plan: &mut Plan,
    ports: std::collections::BTreeMap<usize, (usize, usize)>,
    four_state: bool,
) -> Option<()> {
    let nets: HashMap<_, _> = ports
        .values()
        .map(|&(id, _)| (id, sv::ast::NetResolution::Wire))
        .collect();
    let mut private = HashMap::default();
    for stmt in std::mem::take(&mut plan.comb) {
        let (slot, start, value) = match stmt {
            Stmt::Assign(id, value) if ports.contains_key(&id) => (id, 0, value),
            Stmt::Store(id, pos, width, value)
                if ports.contains_key(&id) || nets.contains_key(&id) =>
            {
                let Op::Const(offset, mask) = pos.op else {
                    return None;
                };
                let offset = usize::try_from(&offset).ok()?;
                if mask.bits() != 0
                    || value.width != width
                    || offset.checked_add(width)? > plan.variables[id].width
                {
                    return None;
                }
                (id, offset, value)
            }
            stmt => {
                plan.comb.push(stmt);
                continue;
            }
        };
        let (target, base) = ports.get(&slot).copied().unwrap_or((slot, 0));
        let width = plan.variables[target].width;
        let (drives, inputs) = if let Op::Resolve(drives, inputs) = value.op {
            (drives, inputs)
        } else {
            let strong = sv::ir::DriveStrength::STRONG;
            (vec![(0, strong.zero, strong.one)], vec![value])
        };
        let mut shared = Vec::new();
        let mut values = Vec::new();
        for ((bit, zero, one), input) in drives.into_iter().zip(inputs) {
            let offset = base + start + bit;
            let overlap = width.saturating_sub(offset);
            if input.width <= overlap {
                shared.push((offset, zero, one));
                values.push(input);
                continue;
            }
            let high = if overlap == 0 {
                input
            } else {
                let (low, high) = split_drive(plan, input, overlap, four_state)?;
                shared.push((offset, zero, one));
                values.push(low);
                high
            };
            let (ranges, values) = private
                .entry(slot)
                .or_insert_with(|| (Vec::new(), Vec::new()));
            ranges.push((offset.saturating_sub(width), zero, one));
            values.push(high);
        }
        plan.comb.push(Stmt::Assign(
            target,
            Expr {
                width,
                signed: false,
                op: Op::Resolve(shared, values),
            },
        ));
    }
    direct::join_references(plan, &nets, four_state)?;
    for (id, (actual, offset)) in ports {
        let width = plan.variables[id].width;
        let connected = plan.variables[actual].width;
        let bus = Expr {
            width: connected,
            signed: false,
            op: Op::Read(actual),
        };
        let op = if width < connected {
            Op::Select(Box::new(bus), offset)
        } else {
            let (drives, values) = private.remove(&id).unwrap_or_default();
            let high = Expr {
                width: width - connected,
                signed: false,
                op: Op::Resolve(drives, values),
            };
            Op::Concat(vec![high, bus])
        };
        plan.comb.push(Stmt::Assign(
            id,
            Expr {
                width,
                signed: false,
                op,
            },
        ));
    }
    Some(())
}

pub(super) fn connect(
    ctx: &mut direct::Context<'_>,
    parent: &mut Plan,
    mut child: Plan,
    source: Option<&sv::ir::Module>,
    connections: &[LoweredSvPortConnection],
    instance: &LoweredSvInstance,
    element: usize,
    resized_nets: &mut std::collections::BTreeMap<usize, (usize, usize)>,
) -> Option<()> {
    fn port_formal(path: &[String]) -> Option<std::borrow::Cow<'_, str>> {
        match path {
            [single] => Some(std::borrow::Cow::Borrowed(single.as_str())),
            [] => None,
            parts => Some(std::borrow::Cow::Owned(parts.join("$"))),
        }
    }
    let first_child = child
        .instances
        .first()
        .map_or(child.variables.len(), |instance| instance.first);
    let mut ports = child.variables[..first_child]
        .iter()
        .enumerate()
        .filter(|(_, v)| v.var_kind.is_port())
        .map(|(i, v)| Some((port_formal(&v.path)?, (i, None))))
        .collect::<Option<HashMap<_, _>>>()?;
    let base = parent.variables.len();
    parent.bindings.extend(
        child
            .bindings
            .drain()
            .map(|(formal, actual)| (base + formal, base + actual)),
    );
    // Port expressions can register access checks. Their site indices must
    // include earlier instances, and the child is relocated after these sites.
    std::mem::swap(&mut ctx.sites, &mut parent.sites);
    for conn in connections {
        let (index, connected) = ports.get_mut(conn.formal.as_str())?;
        if connected.replace(conn.actual_expr.is_some()).is_some() {
            return None;
        }
        let index = *index;
        let port = &child.variables[index];
        if port.var_kind == VariableKind::Inout {
            // Collapse equivalent ordinary wires before scheduling, including
            // reads back through nested inouts. Interconnects have their own
            // resolution rules and retain separate driver contributions.
            let Some(expr) = &conn.actual_expr else {
                continue;
            };
            if let sv::ir::Expr::Ident(name) = expr
                && let Some(source) = source
            {
                use sv::ast::NetResolution::Wire;
                let formal = source.ports().iter().find(|p| p.name() == conn.formal)?;
                let wire = ctx.module.signals().iter().any(|s| {
                    s.name() == name
                        && s.is_net()
                        && s.net_resolution() == Wire
                        && !s.is_interconnect()
                }) || ctx.module.ports().iter().any(|p| {
                    p.name() == name
                        && p.is_net()
                        && p.net_resolution() == Wire
                        && !p.is_interconnect()
                });
                if wire
                    && formal.is_net()
                    && formal.net_resolution() == Wire
                    && !formal.is_interconnect()
                {
                    let actual = ctx.lookup(name)?;
                    let net = &parent.variables[actual];
                    if !net.array_dims.is_empty() || !port.array_dims.is_empty() {
                        return None;
                    }
                    if net.width != port.width {
                        // A distributed instance array selects its element
                        // before ordinary inout sizing (23.3.3.5).
                        let offset = if let Some((position, count)) = instance.array_element {
                            if port.width.checked_mul(count)? != net.width {
                                return None;
                            }
                            super::super::instances::element_lsb(
                                &net.array_dims,
                                &net.packed_ranges,
                                position,
                                count,
                                port.width,
                            )?
                        } else {
                            0
                        };
                        if parent.bindings.values().any(|v| *v == base + index) {
                            return None;
                        }
                        let mut driven = false;
                        for stmt in &child.comb {
                            stmt.visit(&mut |_| {}, &mut |i| driven |= i == index);
                        }
                        if driven {
                            ctx.target(name, direct::Driver::Continuous)?;
                            if child.forces.iter().any(|force| force.target == index) {
                                return None;
                            }
                            resized_nets.insert(base + index, (actual, offset));
                            continue;
                        }
                        let (src, dst, from, to) = (actual, base + index, net.width, port.width);
                        let value = Expr {
                            width: from,
                            signed: false,
                            op: Op::Read(src),
                        };
                        let rhs = if from > to {
                            Expr {
                                width: to,
                                signed: false,
                                op: Op::Select(Box::new(value), offset),
                            }
                        } else {
                            let mask = (BigUint::from(1u8) << (to - from)) - 1u8;
                            let high = Expr {
                                width: to - from,
                                signed: false,
                                op: Op::Const(BigUint::default(), mask),
                            };
                            Expr {
                                width: to,
                                signed: false,
                                op: Op::Concat(vec![high, value]),
                            }
                        };
                        direct::push_continuous(&mut parent.comb, Stmt::Assign(dst, rhs));
                        continue;
                    }
                    parent.bindings.insert(base + index, actual);
                    continue;
                }
            }
            // A driver-only inout contributes its own value to the
            // connected net. A child reading the resolved net needs the
            // reverse dependency too.
            let names = ctx.interconnects?;
            if !reads_interconnect(conn.actual_expr.as_ref()?, &|n| names.contains(n))
                || !child.ff.is_empty()
                || !child.processes.is_empty()
            {
                return None;
            }
            let mut read = false;
            let mut driven = false;
            for stmt in &child.comb {
                stmt.visit(&mut |i| read |= i == index, &mut |i| driven |= i == index);
            }
            if read || !driven {
                return None;
            }
        }
        let Some(expr) = &conn.actual_expr else {
            // Explicitly open inputs stay unconnected (defaults apply only when omitted).
            continue;
        };
        // Whole unpacked arrays need equal element counts in each
        // dimension and equivalent element types (IEEE 1800-2023 7.6).
        // Equal total widths alone would silently reinterpret the bits.
        // Keep the normal diagnostics for packed-to-unpacked extensions.
        let actual = match expr {
            sv::ir::Expr::Ident(name) => ctx.lookup(name),
            _ => None,
        };
        if port.var_kind == VariableKind::Ref {
            // The common ref-port analysis validates equivalent types,
            // constness and conflicting writes across all instances.
            parent.bindings.insert(base + index, actual?);
            continue;
        }
        if port.value_kind == celox_design::ValueKind::ObjRef
            && let Some(row) = output_record_row(ctx.module, expr, ctx.constants, ctx.parameters)
        {
            let id = base + index;
            let stmt = match port.var_kind {
                VariableKind::Input => Stmt::Assign(id, ctx.expr(expr, Some(port.width))?),
                VariableKind::Output => ctx.drive_record_row(
                    row,
                    Expr {
                        width: port.width,
                        signed: false,
                        op: Op::Read(id),
                    },
                    direct::Driver::Continuous,
                )?,
                _ => return None,
            };
            parent.comb.push(stmt);
            continue;
        }
        if let Some((position, count)) = instance.array_element {
            let i = actual?;
            let var = &parent.variables[i];
            let row = distributes_row(&var.array_dims, &port.array_dims, count);
            if row || var.width != port.width {
                if port.width.checked_mul(count)? != var.width {
                    return None;
                }
                let lsb = if row {
                    if var.signed != port.signed
                        || var.is_4state != port.is_4state
                        || var.value_kind != port.value_kind
                        || var.type_kind != port.type_kind
                    {
                        return None;
                    }
                    position.checked_mul(port.width)?
                } else {
                    if !port.array_dims.is_empty() {
                        return None;
                    }
                    element_lsb(
                        &var.array_dims,
                        &var.packed_ranges,
                        position,
                        count,
                        port.width,
                    )?
                };
                let port_id = base + index;
                let stmt = match port.var_kind {
                    VariableKind::Input => {
                        let value = Expr {
                            width: var.width,
                            signed: var.signed,
                            op: Op::Read(i),
                        };
                        Stmt::Assign(
                            port_id,
                            Expr {
                                width: port.width,
                                signed: false,
                                op: Op::Select(Box::new(value), lsb),
                            },
                        )
                    }
                    VariableKind::Output => {
                        let sv::ir::Expr::Ident(name) = expr else {
                            return None;
                        };
                        ctx.target(name, direct::Driver::Continuous)?;
                        let offset = Expr {
                            width: 128,
                            signed: true,
                            op: Op::Const(lsb.into(), 0u8.into()),
                        };
                        let value = Expr {
                            width: port.width,
                            signed: port.signed,
                            op: Op::Read(port_id),
                        };
                        Stmt::Store(i, offset, port.width, value)
                    }
                    _ => return None,
                };
                parent.comb.push(stmt);
                continue;
            }
        }
        if let Some(i) = actual {
            let var = &parent.variables[i];
            if (!port.array_dims.is_empty() || !var.array_dims.is_empty())
                && (port.array_dims != var.array_dims
                    || port.width != var.width
                    || port.signed != var.signed
                    || port.is_4state != var.is_4state)
            {
                return None;
            }
        } else if !port.array_dims.is_empty() && port.var_kind == VariableKind::Input {
            use sv::ir::ArrayAssignmentValue::FixedUnpacked;
            let target = FixedUnpacked {
                bits: port.width as u128,
                packed_elements: match port.array_dims.as_slice() {
                    [count] => Some(*count as u128),
                    _ => None,
                },
            };
            // A bound assignment pattern already has the specialized
            // formal's shape. Like note_packed_to_unpacked_port, only
            // diagnose a conversion for a typed array operand.
            if conn
                .array_operand
                .as_ref()
                .is_some_and(|operand| operand.value.uses_packed_to_unpacked_extension(target))
            {
                return None;
            }
        }
        let port_id = base + index;
        let precision = match port.type_kind {
            PortTypeKind::Real => Some(celox_design::FloatPrecision::F64),
            PortTypeKind::ShortReal => Some(celox_design::FloatPrecision::F32),
            _ => None,
        };
        // Elements of a heterogeneous interconnect array use a shared
        // bit representation even when this particular port carries a real.
        let precision = precision.filter(|_| {
            ctx.precision(expr).is_some()
                || !ctx
                    .interconnects
                    .is_some_and(|names| reads_interconnect(expr, &|n| names.contains(n)))
        });
        let stmt = match port.var_kind {
            VariableKind::Input => {
                let value = ctx.port_input(expr, port.width, precision)?;
                // Time queries sample the parent scope, but time passing
                // alone is not an event on a continuous port connection.
                let mut time = false;
                value
                    .inputs(&mut |i| time |= matches!(i, celox_frontend_core::direct::Input::Time));
                if time {
                    let mut terms = Vec::new();
                    value.reads(&mut |i| terms.push((i, 0, parent.variables[i].width)));
                    terms.sort_unstable();
                    terms.dedup();
                    Stmt::OnChange(terms, vec![Stmt::Assign(port_id, value)], None)
                } else {
                    Stmt::Assign(port_id, value)
                }
            }
            VariableKind::Output | VariableKind::Inout => {
                let value = Expr {
                    width: port.width,
                    signed: port.signed,
                    op: Op::Read(port_id),
                };
                ctx.port_output(expr, value, precision)?
            }
            _ => return None,
        };
        direct::push_continuous(&mut parent.comb, stmt);
    }
    std::mem::swap(&mut ctx.sites, &mut parent.sites);
    // Declaration binding has already evaluated each default with the
    // child's parameter overrides. Omitted inputs with defaults take their
    // default; explicitly empty or default-less inputs use variable type
    // defaults (23.3.3.2), `unconnected_drive` pull (22.9), or Z for nets.
    for (index, port) in child.variables[..first_child].iter().enumerate() {
        if !matches!(
            port.var_kind,
            VariableKind::Input | VariableKind::Ref | VariableKind::Inout
        ) {
            continue;
        }
        let formal_name = port_formal(&port.path)?;
        let conn_state = ports.get(formal_name.as_ref())?.1;
        if conn_state == Some(true) {
            continue;
        }
        if port.var_kind == VariableKind::Ref {
            return None;
        }
        if port.var_kind == VariableKind::Inout {
            let mut driven = false;
            for stmt in &child.comb {
                stmt.visit(&mut |_| {}, &mut |i| driven |= i == index);
            }
            if driven || parent.bindings.values().any(|&slot| slot == base + index) {
                continue;
            }
        }
        let omitted = conn_state.is_none();
        let formal = match source {
            Some(source) => {
                let Some(formal) = source
                    .ports()
                    .iter()
                    .find(|p| p.name() == formal_name.as_ref())
                else {
                    continue;
                };
                Some(formal)
            }
            None => {
                // Veryl interface-capture expansion retains a modport handle
                // input alongside the flattened `handle$member` ports; skip
                // that handle placeholder when its members exist.
                if port.path.len() == 1
                    && child.variables[..first_child]
                        .iter()
                        .any(|other| other.path.len() > 1 && other.path[0] == port.path[0])
                {
                    continue;
                }
                None
            }
        };
        let has_default = omitted && formal.is_some_and(|p| p.default().is_some());
        let is_net = formal.is_none_or(|p| p.is_net());
        let (value, mask) = if has_default {
            let init = child.initial.iter().find(|init| init.address == index)?;
            let InitialStateData::Packed { value, mask, .. } = &init.data else {
                return None;
            };
            (value.clone(), mask.clone())
        } else {
            // An explicitly empty connection overrides any port default that
            // declaration lowering seeded into `child.initial` (23.2.2.4).
            if formal.is_some_and(|p| p.default().is_some()) {
                child.initial.retain(|init| init.address != index);
            }
            if !is_net {
                if formal.is_some_and(|p| p.default().is_none())
                    && let Some(init) = child.initial.iter().find(|init| init.address == index)
                    && let InitialStateData::Packed { value, mask, .. } = &init.data
                {
                    if ctx.four_state {
                        (value.clone(), mask.clone())
                    } else {
                        (value ^ (value & mask), BigUint::default())
                    }
                } else if ctx.four_state && port.is_4state {
                    let mask = (BigUint::from(1u8) << port.width) - 1u8;
                    (mask.clone(), mask)
                } else {
                    (BigUint::default(), BigUint::default())
                }
            } else {
                let drive = if port.var_kind == VariableKind::Input {
                    source.map_or(
                        sv::ir::UnconnectedDrive::None,
                        sv::ir::Module::unconnected_drive,
                    )
                } else {
                    sv::ir::UnconnectedDrive::None
                };
                match drive {
                    sv::ir::UnconnectedDrive::Pull0 => (BigUint::default(), BigUint::default()),
                    sv::ir::UnconnectedDrive::Pull1 => {
                        ((BigUint::from(1u8) << port.width) - 1u8, BigUint::default())
                    }
                    sv::ir::UnconnectedDrive::None => {
                        (BigUint::default(), (BigUint::from(1u8) << port.width) - 1u8)
                    }
                }
            }
        };
        parent.comb.push(Stmt::Assign(
            base + index,
            Expr {
                width: port.width,
                signed: port.signed,
                op: Op::Const(value, mask),
            },
        ));
    }
    if instance.element_index().is_some() {
        let first = parent.instances.len();
        let name = &instance.instance_name;
        parent.append(
            &celox_frontend_core::InstancePath::element_name(name, element),
            child,
        );
        parent.instances[first].indexed = true;
        for record in &mut parent.instances[first..] {
            record.path[0] = (name.clone(), element);
        }
    } else {
        parent.append(&instance.instance_name, child);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lower_rtl(source: &str) -> Result<Lowered<ScheduledRtlOutput>, FrontendError> {
        lower(source, Interpretation::Rtl)
    }

    fn lower(
        source: &str,
        mode: Interpretation,
    ) -> Result<Lowered<ScheduledRtlOutput>, FrontendError> {
        lower_sources(
            &[(source, Path::new("ports.sv"))],
            "Top",
            &[],
            &[],
            &[],
            true,
            Default::default,
            &Default::default(),
            None,
            false,
            &mut Vec::new(),
            Default::default(),
            &[],
            mode,
        )
    }

    #[test]
    fn direct_diagnostics_reuse_resolved_specializations_after_discovery() {
        let code="module Leaf #(parameter int N=8) (input logic [N-1:0] a[2],output logic [N-1:0] q);
                     assign q=a[0];
                  endmodule
                  module Top(input logic [7:0] a[2], input logic [3:0] b[2],output logic [7:0] qa,output logic [3:0] qb);
                     Leaf u(.a(a),.q(qa));
                     Leaf #(.N(4)) v(.a(b),.q(qb));
                  endmodule";
        let invalid = code.replace("logic [3:0] b[2]", "logic [3:0] b[3]");
        for mode in [Interpretation::Timed, Interpretation::Rtl] {
            assert!(matches!(lower(code, mode).unwrap(), Lowered::Direct(_)));
            let error = lower(&invalid, mode).err().expect("array length mismatch");
            assert!(
                error.to_string().contains("not assignment compatible"),
                "{error}"
            );
        }
    }

    #[test]
    fn direct_foreign_memory_writes_keep_timed_ports_ordered() {
        for (writer, clocked) in [
            ("initial ram.mem[0] = 4;", true),
            ("initial ram.mem[0] = 4; initial #0 ram.mem[1] = 3;", false),
            ("initial for (int i=0; i<4; i++) ram.mem[i] = i;", true),
            ("initial #1 ram.mem[0] = 4;", false),
            (
                "initial begin ram.mem[0] = 4; #0 ram.mem[1] = 8; end",
                false,
            ),
            ("initial ram.mem[0] <= 4;", false),
            ("initial @(posedge clk) ram.mem[2] = 5;", false),
            ("task fill; ram.mem[0] <= 3; endtask initial fill();", false),
            (
                "initial ram.mem[1] = 0; initial @(posedge clk) ram.mem[2] = 3;",
                false,
            ),
            ("initial ram.mem[0] = 4; initial #2 ram.mem[1] = 3;", false),
        ] {
            let source = format!(
                "module Bank(input logic clk, we, input logic [1:0] a,
                    input logic [7:0] d, output logic [7:0] q);
                  logic [7:0] mem [0:3];
                  always @(posedge clk)
                    if (we) mem[a] <= d; else q <= mem[a];
                endmodule
                module Top(input logic clk, we, input logic [1:0] a,
                    input logic [7:0] d, output wire [7:0] q);
                  Bank ram(.*);
                  {writer}
                endmodule"
            );
            let Lowered::Direct(plan) =
                lower(&source, Interpretation::Timed).unwrap_or_else(|e| panic!("{writer}: {e:?}"))
            else {
                panic!("{writer}")
            };
            assert_eq!(plan.ff.len(), usize::from(clocked), "{writer}");
            if clocked {
                let blocking = source.replace("mem[a] <= d;", "mem[a] = d;");
                let Lowered::Direct(plan) = lower(&blocking, Interpretation::Timed).unwrap() else {
                    panic!("{writer}")
                };
                assert!(plan.ff.is_empty(), "{writer}");
            }
        }
    }

    fn compare_leaf_plans(source: &str, mode: Interpretation) {
        let bind = |text: &str| {
            let Lowered::Direct(plan) = lower(text, mode).unwrap() else {
                panic!("expected a direct plan");
            };
            // Include local addresses, port drivers, process and report scopes,
            // event sites and initialization, even for private variables.
            format!("{plan:?}")
        };
        // Vary an unused type parameter to require a distinct specialization per
        // instance, preserving source positions and all generated names.
        let independent = source.replace(".TAG(logic [0:0])", ".TAG(logic [i:0])");
        assert_ne!(source, independent);
        assert_eq!(bind(source), bind(&independent));
    }

    #[test]
    fn direct_leaf_templates_keep_independent_ports_and_clocked_state() {
        let source = "module Cell #(parameter int N=4, parameter type TAG=logic)(input logic clk, input logic [N-1:0] d, output logic [N-1:0] q);
                      logic [N-1:0] last;
                      always_ff @(posedge clk) begin
                          last <= d;
                          q <= last ^ d;
                      end
                  endmodule
                  module Top(input logic clk, input logic [15:0] a, output wire [15:0] y, output wire [15:0] z);
                      for (genvar i=0; i<4; i++) begin : row
                          Cell #(.TAG(logic [0:0])) cells(clk, a[4*i +: 4], y[4*i +: 4]);
                      end
                      Cell #(.N(8)) lo(clk, a[7:0], z[7:0]);
                      Cell #(.N(8)) hi(clk, a[15:8], z[15:8]);
                  endmodule";
        for mode in [Interpretation::Timed, Interpretation::Rtl] {
            compare_leaf_plans(source, mode);
        }
    }

    #[test]
    fn direct_leaf_templates_relocate_timed_process_and_report_scopes() {
        let source = r#"module Child #(parameter type TAG=logic)(input logic clk, input logic d, output logic q);
                      initial begin
                          q = 0;
                          forever begin
                              @(posedge clk);
                              q <= d;
                              $display("%m %b", d);
                          end
                      end
                  endmodule
                  module Parent #(parameter type TAG=logic)(input logic clk, input logic d, output wire q);
                      Child #(.TAG(TAG)) leaf(clk, d, q);
                  endmodule
                  module Top(input logic clk, input logic [3:0] a, output wire [3:0] y);
                      for (genvar i=0; i<4; i++) begin : row
                          Parent #(.TAG(logic [0:0])) bank(clk, a[i], y[i]);
                      end
                  endmodule"#;
        compare_leaf_plans(source, Interpretation::Timed);
    }

    #[test]
    fn direct_and_scheduled_instance_ids_follow_declaration_order() {
        let source = "module Cell(input wire [1:0] a, output wire [1:0] y);
                          assign y = ~a;
                      endmodule
                      module Pair(input wire [3:0] a, output wire [3:0] y);
                          Cell cells[4:3](a, y);
                      endmodule
                      module Top(input wire [15:0] a, output wire [15:0] y);
                          Pair z(a[3:0], y[3:0]);
                          Pair x(a[7:4], y[7:4]);
                          Pair u(a[11:8], y[11:8]);
                          Pair a_last(a[15:12], y[15:12]);
                      endmodule";
        let Lowered::Direct(plan) = lower(source, Interpretation::Timed).unwrap() else {
            panic!("expected a direct plan");
        };
        let scheduled = lower(source, Interpretation::Disabled).unwrap().scheduled();
        let lookup = &scheduled.scheduled.frontend_lookup;
        assert_eq!(plan.instances.len(), 12);
        assert_eq!(lookup.instance_ids.len(), 13);
        for (ordinal, child) in plan.instances.iter().enumerate() {
            let (path, _) = lookup
                .instance_ids
                .iter()
                .find(|(_, id)| id.0 == ordinal + 1)
                .unwrap();
            assert_eq!(path.0, child.path);
        }
    }

    #[test]
    fn direct_instance_array_paths_keep_declared_indices() {
        let source = "module Cell(input wire a, output wire y);
                          assign y = ~a;
                      endmodule
                      module Top(input logic [1:0] a, output wire [1:0] y);
                          Cell cells[4:3](a, y);
                      endmodule";
        let Lowered::Direct(plan) = lower_rtl(source).unwrap() else {
            panic!("static module arrays should use the direct plan");
        };
        assert_eq!(plan.instances.len(), 2);
        for (index, instance) in plan.instances.iter().enumerate() {
            assert!(instance.indexed);
            assert_eq!(instance.path, [("cells".into(), index + 3)]);
        }
    }

    #[test]
    fn direct_binds_a_static_result_referenced_from_an_interface_in_a_child() {
        let source = r#"
            interface Reader;
                initial $display("%0d %0d", $bits(get_value()), get_value());
            endinterface
            module Link; Reader reader(); endmodule
            module Top;
                function logic [63:0] get_value(); return 42; endfunction
                Link link();
            endmodule
        "#;
        let Lowered::Direct(plan) = lower(source, Interpretation::Timed).unwrap() else {
            panic!("expected direct binding");
        };
        let call = plan
            .processes
            .iter()
            .flat_map(|p| &p.actions)
            .find_map(|action| {
                let celox_frontend_core::direct::Action::Emit(_, args) = action else {
                    return None;
                };
                let Op::Invoke(call) = &args.last()?.op else {
                    return None;
                };
                Some(call)
            })
            .expect("invocation of the enclosing function");
        let result = plan.functions[&call.function].result.unwrap();
        assert!(result < plan.instances[0].first);
    }

    #[test]
    fn direct_static_interface_clock_follows_the_external_input() {
        let source = "interface Bus(input logic clk);
                          modport reader(input clk);
                      endinterface
                      module Sample(Bus.reader bus, output logic q);
                          always_ff @(posedge bus.clk) q <= ~q;
                      endmodule
                      module Top(input logic clk, output logic q);
                          Bus bus(clk);
                          Sample u(bus, q);
                      endmodule";
        let Lowered::Direct(plan) = lower_rtl(source).unwrap() else {
            panic!("static interface ports should use the direct plan");
        };
        let [(clock, _)] = plan.ff.as_slice() else {
            panic!("expected a single clocked block");
        };
        assert_eq!(plan.variables[*clock].path, ["clk"]);
        assert!(*clock < plan.instances[0].first);
    }

    #[test]
    fn untimed_level_controls_keep_whole_identifiers_and_explicit_bit_ranges() {
        let source = "module Child(input logic [3:0] x, output logic y, q);
                          always @(x[1]) y = x[1];
                          always @* if (x[0]) q = ~q;
                      endmodule
                      module Top(input logic [3:0] a, output logic b, c);
                          Child u(.x(a), .y(b), .q(c));
                      endmodule";
        let Lowered::Direct(plan) = lower_rtl(source).unwrap() else {
            panic!("RTL level controls should not require timed simulation")
        };
        assert!(plan.processes.is_empty());
        let base = plan.instances[0].first;
        let controls: Vec<_> = plan
            .comb
            .iter()
            .filter_map(|stmt| match stmt {
                Stmt::OnChange(terms, _, _) => Some(terms.as_slice()),
                _ => None,
            })
            .collect();
        assert_eq!(controls.len(), 2);
        assert!(controls.contains(&[(base, 1, 1)].as_slice()));
        assert!(controls.contains(&[(base, 0, 4), (base + 2, 0, 1)].as_slice()));
        // The input port driver must settle before either guard is sampled.
        assert!(matches!(plan.comb.first(), Some(Stmt::Assign(i, _)) if *i == base));
    }

    #[test]
    fn direct_interconnect_binds_only_the_connected_array_element() {
        let source = "module Source(output logic [6:0] data);
                          assign data = 7'h57;
                      endmodule
                      module Sink(input logic [6:0] data, output logic [6:0] y);
                          assign y = data;
                      endmodule
                      module Top(output logic [6:0] y);
                          interconnect bus[2];
                          Source send(bus[0]);
                          Sink recv(bus[0], y);
                      endmodule";
        let Lowered::Direct(plan) = lower_rtl(source).unwrap() else {
            panic!("expected a direct interconnect");
        };
        let bus = plan.variables.iter().find(|v| v.path == ["bus"]).unwrap();
        assert_eq!(bus.width, 14);
        assert_eq!(bus.array_dims, [2]);
    }

    #[test]
    fn direct_pattern_binds_against_the_specialized_array_port() {
        let source = "module Child #(parameter N=2)(input logic [3:0] a [N], output logic [3:0] y);
                          assign y = a[N-1];
                      endmodule
                      module Top(input logic [3:0] x, output logic [3:0] y);
                          Child #(.N(3)) u(.a('{0, 1, x}), .y(y));
                      endmodule";
        assert!(matches!(lower_rtl(source), Ok(Lowered::Direct(_))));
    }

    #[test]
    fn direct_instance_arrays_distribute_whole_unpacked_rows() {
        let source = "module Child(input logic [3:0] a[2:1], output logic [3:0] y[1:0]);
                          assign y[1] = a[1];
                          assign y[0] = a[2];
                      endmodule
                      module Top(input logic [3:0] a[4:5][6:7], output logic [3:0] y[3:2][-2:-1]);
                          Child u[1:0](a, y);
                      endmodule";
        assert!(matches!(lower_rtl(source), Ok(Lowered::Direct(_))));
        for ty in ["bit", "logic signed"] {
            let wrong = source.replace(
                "input logic [3:0] a[4:5]",
                &format!("input {ty} [3:0] a[4:5]"),
            );
            assert!(lower_rtl(&wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn direct_comb_reads_follow_disjoint_output_row_stores() {
        let source = r#"
            typedef struct { int n = 7; } item_t;
            module Child(output item_t row[3]);
                initial #1 row[0].n = 2;
            endmodule
            module Top(output int result);
                item_t dst[2][2][3];
                Child a(dst[1][0]);
                Child b(dst[1][1]);
                always_comb result = dst[0][0][0].n + dst[1][1][0].n;
                always_comb dst[0][0] = dst[1][0];
            endmodule
        "#;
        let Lowered::Direct(plan) = lower(source, Interpretation::Timed).unwrap() else {
            panic!("expected a direct plan");
        };
        // Both child stores must precede the parent read. The row copy
        // also reads dst explicitly, so it must follow its source.
        assert!(plan.feedback.is_empty());
        assert_eq!(plan.comb.len(), 4);
        assert!(matches!(plan.comb.last(), Some(Stmt::Assign(i, _))
            if plan.variables[*i].path == ["result"]));
    }

    #[test]
    fn direct_comb_row_feedback_tracks_the_updated_array() {
        // At handle granularity the two row copies form a cycle. A
        // change to the inner row must trigger another pass.
        let source = r#"
            typedef struct { int n = 7; } item_t;
            module Top;
                item_t dst[3][2];
                always_comb dst[2] = dst[1];
                always_comb dst[1] = dst[0];
                initial begin
                    #1 dst[0][0].n = 2;
                    #1 $display("%0d", dst[2][0].n);
                end
            endmodule
        "#;
        let Lowered::Direct(plan) = lower(source, Interpretation::Timed).unwrap() else {
            panic!("expected a direct plan");
        };
        assert!(plan.feedback.iter().any(|group| {
            group
                .signals
                .iter()
                .any(|&i| plan.variables[i].path == ["dst"])
        }));
    }

    #[test]
    fn direct_record_row_drivers_must_be_disjoint() {
        let source = r#"
            typedef struct { int n = 7; } item_t;
            module Child(output item_t row[3]);
                initial #1 row[0].n = 2;
            endmodule
            module Top;
                item_t dst[4:3][0:2], src[3];
                Child u(dst[4]);
                always_comb dst[3] = src;
                initial #2 $display("%0d %0d", dst[4][0].n, dst[3][0].n);
            endmodule
        "#;
        assert!(matches!(
            lower(source, Interpretation::Timed).unwrap(),
            Lowered::Direct(_)
        ));
        for write in ["always_comb dst[4] = src;", "initial dst[4][0].n = 3;"] {
            let bad = source.replace("always_comb dst[3] = src;", write);
            let error = lower(&bad, Interpretation::Timed)
                .err()
                .expect("overlapping row drivers");
            assert!(
                error.to_string().contains("multiple variable drivers"),
                "{error}"
            );
        }
    }

    #[test]
    fn direct_output_rows_use_the_entire_static_prefix() {
        let source = r#"
            typedef struct { int n = 7; } item_t;
            module Child(output item_t row[3]);
                initial #1 row[0].n = 2;
            endmodule
            module Top;
                item_t dst[7:6][-4:-3][0:2], src[3];
                Child u(dst[6][-4]);
                always_comb dst[6][-3] = src;
                initial #2 $display("%0d", dst[6][-4][0].n);
            endmodule
        "#;
        assert!(matches!(
            lower(source, Interpretation::Timed).unwrap(),
            Lowered::Direct(_)
        ));
        for write in [
            "Child v(dst[6][-4]);",
            "initial dst[6][-4][0].n = 3;",
            "int i = -3; initial dst[6][i][0].n = 3;",
        ] {
            let bad = source.replace("always_comb dst[6][-3] = src;", write);
            let err = lower(&bad, Interpretation::Timed)
                .err()
                .expect("a write overlapping the driven row");
            assert!(
                err.to_string().contains("multiple variable drivers"),
                "{err}"
            );
        }
    }

    #[test]
    fn direct_array_ports_require_equivalent_elements_and_matching_counts() {
        let lower = |actual: &str| {
            let source = format!(
                "module Child(input logic signed [7:0] a [2], output logic [7:0] y);
                     assign y = a[0];
                 endmodule
                 module Top(input {actual}, output logic [7:0] y);
                     Child u(.a(a), .y(y));
                 endmodule"
            );
            lower_rtl(&source)
        };
        // The bounds may differ as long as each dimension has the same count.
        assert!(matches!(
            lower("logic signed [7:0] a [3:2]"),
            Ok(Lowered::Direct(_))
        ));
        for actual in [
            "logic [7:0] a [2]",
            "bit signed [7:0] a [2]",
            "logic signed [3:0] a [4]",
            "logic signed [7:0] a [1][2]",
        ] {
            let error = lower(actual).err().expect("incompatible array port");
            assert!(
                error.to_string().contains("not assignment compatible"),
                "{error}"
            );
        }
    }
}
