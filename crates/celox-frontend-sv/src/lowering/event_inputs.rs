//! Find writers that can change a sampled event expression. A module body
//! has one code image for all its instances. Merge bindings of that body,
//! but never conflate equal local names in different specializations.

use super::*;

#[derive(Clone, Copy, Default)]
pub(super) enum Shared<'a> {
    #[default]
    Local,
    /// A foreign language can connect any of the module's exposed signals.
    Ports,
    Bound {
        signals: Option<&'a HashSet<String>>,
        properties: &'a HashSet<String>,
    },
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Scope {
    Body(ModuleId),
    Package(String),
}

type Signal = (Scope, String);

#[derive(Default)]
pub(super) struct Inputs {
    armed: HashMap<Scope, HashSet<String>>,
    // The compiler inserts the same package-backed property counters into
    // every writer after binding. Store the observed subset once per design.
    properties: HashSet<String>,
}

#[derive(Default)]
struct Connections {
    // Share each driver's inputs across all its outputs. Expanding the
    // cartesian product for a large always_comb block can be quadratic.
    drivers: HashMap<Signal, Vec<usize>>,
    inputs: Vec<Vec<Signal>>,
}

/// A task can observe or write the same cell through any number of ref
/// formals. Collect the aliases before traversing instance bindings (13.5.2).
pub(super) fn references(
    module: &sv::ir::Module,
    calls: &impl CallDefinitions,
) -> Vec<(String, Vec<String>)> {
    if !module
        .subroutines()
        .iter()
        .any(|sub| sub.params.iter().any(|p| p.direction.is_reference()))
    {
        return Vec::new();
    }
    let mut refs = Some(Vec::new());
    let mut visited = HashSet::default();
    let mut writes = HashSet::default();
    for body in module
        .initial_processes()
        .iter()
        .map(|p| p.body())
        .chain(module.ff_processes().iter().map(|p| p.body()))
        .chain(module.comb_processes().iter().map(|p| p.body()))
    {
        kernel_written_names(calls, body, &mut writes, &mut visited, 0, &mut refs);
    }
    refs.unwrap_or_default()
}

impl Connections {
    // Ref ports and hierarchical names can be written from either side.
    // Include both directions for shared nets and aliased actuals too.
    fn connect(&mut self, a: Signal, b: Signal) {
        let group = self.inputs.len();
        self.drivers.entry(a.clone()).or_default().push(group);
        self.drivers.entry(b.clone()).or_default().push(group);
        self.inputs.push(vec![a, b]);
    }

    fn module(&mut self, scope: &Scope, module: &sv::ir::Module) {
        for signal in module.signals() {
            if let Some((package, name)) = signal.package_variable() {
                self.connect(
                    (scope.clone(), signal.name().to_owned()),
                    (Scope::Package(package.to_owned()), name.to_owned()),
                );
            }
        }
        let bodies = module
            .comb_processes()
            .iter()
            .map(|p| (p.body(), p.explicit_sensitivity()))
            // These are still initial processes until level-sensitive
            // lowering classifies the explicit event list.
            .chain(
                module
                    .initial_processes()
                    .iter()
                    .filter_map(|p| p.level_sensitive().map(|(items, body)| (body, Some(items)))),
            );
        if module.subroutines().is_empty() && bodies.clone().next().is_none() {
            return;
        }
        let scan = DriverScan::of(module);
        for (formal, actuals) in references(module, &scan) {
            for actual in actuals {
                self.connect((scope.clone(), formal.clone()), (scope.clone(), actual));
            }
        }
        let mut outputs = HashSet::default();
        for (body, sensitivity) in bodies {
            kernel_written_names(
                &scan,
                body,
                &mut outputs,
                &mut HashSet::default(),
                0,
                &mut None,
            );
            let mut inputs = ff::driver_reads(body, &scan);
            // The authored list may include signals absent from the RHS.
            for item in sensitivity.unwrap_or_default() {
                ff::collect_level_reads(&item.expr, &mut inputs, |name| scan.subroutine(name));
            }
            if inputs.is_empty() {
                outputs.clear();
                continue;
            }
            let group = self.inputs.len();
            for name in outputs.drain() {
                self.drivers
                    .entry((scope.clone(), name))
                    .or_default()
                    .push(group);
            }
            self.inputs.push(
                inputs
                    .into_iter()
                    .map(|name| (scope.clone(), name))
                    .collect(),
            );
        }
    }
}

impl Inputs {
    pub(super) fn module(&self, id: ModuleId) -> Shared<'_> {
        Shared::Bound {
            signals: self.armed.get(&Scope::Body(id)),
            properties: &self.properties,
        }
    }

    pub(super) fn package(&self, name: &str) -> Shared<'_> {
        Shared::Bound {
            signals: self.armed.get(&Scope::Package(name.to_owned())),
            properties: &self.properties,
        }
    }

    pub(super) fn bind<'a>(
        ids: &HashMap<LoweredSvModuleKey, ModuleId>,
        instances: &HashMap<ModuleId, hierarchy::ElaboratedModule>,
        source: impl Fn(ModuleId) -> Option<&'a sv::ir::Module>,
        references: impl Iterator<Item = (&'a ModuleId, &'a Vec<hierarchy::HierarchicalReference>)>,
        packages: &sv::Packages,
        design: &mut sv::Design,
    ) -> Result<Self, FrontendError> {
        let mut result = Self::default();
        let mut pending = Vec::new();
        let mut seed = |scope: Scope, module: &sv::ir::Module| {
            pending.extend(
                procedural::ModuleTables::event_sources(module, &mut result.properties)
                    .into_iter()
                    .map(|name| (scope.clone(), name)),
            );
        };
        for &id in ids.values() {
            if let Some(module) = source(id) {
                seed(Scope::Body(id), module);
            }
        }
        for module in packages.specialized_state_modules_unordered(design) {
            seed(Scope::Package(module.name().to_owned()), module);
        }
        // Ordinary event controls need neither a graph nor a publication
        // boundary at each blocking assignment.
        if pending.is_empty() {
            return Ok(result);
        }
        let mut edges = Connections::default();
        for (id, refs) in references {
            for reference in refs {
                for (target, name) in &reference.targets {
                    edges.connect(
                        (Scope::Body(*id), reference.signal.name.clone()),
                        (Scope::Body(*target), name.clone()),
                    );
                }
            }
        }
        for module in packages.specialized_state_modules_unordered(design) {
            edges.module(&Scope::Package(module.name().to_owned()), module);
        }
        for (&id, body) in instances {
            let Some(module) = source(id) else { continue };
            edges.module(&Scope::Body(id), module);
            let mut scan = None;
            for child in body.instances() {
                let Some(&target) = ids.get(&LoweredSvModuleKey::instance_key(child)) else {
                    continue;
                };
                let Some(formals) = source(target) else {
                    continue;
                };
                let mut ports = expand_structure_connections(
                    &child.port_connections,
                    module,
                    formals,
                    Some(design),
                )?;
                if ports.iter().any(|p| p.bound_pattern.is_some()) {
                    bind_port_patterns(ports.to_mut(), formals, design)?;
                }
                for port in ports.iter() {
                    let Some(expr) = &port.actual_expr else {
                        continue;
                    };
                    let mut actuals = HashSet::default();
                    let scan = scan.get_or_insert_with(|| DriverScan::of(module));
                    ff::collect_level_reads(expr, &mut actuals, |name| scan.subroutine(name));
                    for actual in actuals {
                        edges.connect(
                            (Scope::Body(id), actual),
                            (Scope::Body(target), port.formal.clone()),
                        );
                    }
                }
            }
        }
        while let Some(signal) = pending.pop() {
            if let Some(drivers) = edges.drivers.remove(&signal) {
                for driver in drivers {
                    // Each block or connection is visited at most once,
                    // even across feedback cycles and multiply bound ports.
                    pending.append(&mut edges.inputs[driver]);
                }
            }
            result.armed.entry(signal.0).or_default().insert(signal.1);
        }
        Ok(result)
    }
}
