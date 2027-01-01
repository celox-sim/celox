//! Hierarchical names (IEEE 1800-2023 23.6, 23.8) resolved against the
//! elaborated hierarchy.
//!
//! The analyzer works on one module specialization at a time and cannot see
//! the instances below it. A module whose analysis meets a hierarchical name
//! is first elaborated from its declarations only, so that the hierarchy
//! below it can be specialized. Once every specialization is known, each of
//! its dotted names that starts at an instance of the module, at the module's
//! own name or at `$root` is followed through the specialized instances to a
//! signal. The module is then analyzed again with a local signal for each
//! such name, and assembly binds that local signal, per instance, to the
//! object of the instance the name denotes.

use celox_design::ModuleId;
use celox_frontend_core::SourceVarId;
use celox_frontend_core::symbolic::artifact::{HierarchicalBinding, HierarchicalStart};
use celox_sv_analyzer as sv;
use fxhash::{FxHashMap as HashMap, FxHashSet as HashSet};

pub(super) mod calls;

use super::{
    AnalyzedSvModule, LoweredSvInstance, LoweredSvModule, LoweredSvModuleKey, lower_instances,
    module_constants_with_overrides, module_parameter_types, propagate_force_signals,
    strength_format, unpacked_range_bounds,
};

/// A specialization as the hierarchy below it was elaborated: its
/// instances and the signals names can denote.
#[derive(Clone)]
pub(super) struct ElaboratedModule {
    name: String,
    is_program: bool,
    /// The interface instances and ports a virtual interface may denote.
    pub(super) interface_handles: Vec<sv::ir::InterfaceHandle>,
    /// The formal array name and declaration position of each interface
    /// port element, using the bounds of this specialization.
    pub(super) interface_port_elements: HashMap<String, (String, usize)>,
    /// See [`sv::ir::Module::home_handles`].
    pub(super) home_handles: Vec<sv::ir::InterfaceHandle>,
    /// Ports and signals, by local name, with their net kind.
    signals: Vec<(String, sv::ir::Type, bool)>,
    /// Variables that an external name may read but not write (6.20.6).
    read_only: HashSet<String>,
    module_methods: sv::ir::ModuleMethods,
    interface_scopes: HashSet<String>,
    instances: Vec<LoweredSvInstance>,
    constants: HashMap<String, i128>,
    parameter_types: HashMap<String, (usize, bool)>,
    /// The module's own parameters and local parameters, which hierarchical
    /// names can denote (IEEE 1800-2023 23.6), not the package parameters
    /// among `constants`, with the sized literal of the value of each that
    /// the specialization gives one.
    parameters: HashMap<String, ParameterValue>,
    /// Interface parameters have host-local names among the imported
    /// parameters. Only references through their declaring scope see them.
    interface_parameters: HashMap<String, ParameterValue>,
    enum_literals: sv::ir::EnumLiterals,
    generated_parameters: sv::ir::GeneratedParameterLiterals,
}

#[derive(Clone, Debug)]
struct ParameterValue {
    literal: Option<String>,
    packed: Option<sv::ir::PackedParameterLayout>,
    floating: Option<sv::ir::FloatingParameter>,
}

impl ElaboratedModule {
    /// Project declarations and instance bindings without lowering executable bodies.
    pub(super) fn from_declarations(
        source: &sv::ir::Module,
        key: &LoweredSvModuleKey,
    ) -> Result<Self, sv::AnalyzerError> {
        let parameter_types = module_parameter_types(source);
        let constants = module_constants_with_overrides(source, &[]);
        let mut instances = lower_instances(source, &constants, &parameter_types, &key.defparams)?;
        propagate_force_signals(&mut instances, &key.force_signals);
        let record = |parameter: &sv::ir::Parameter| {
            (
                parameter.name().to_string(),
                ParameterValue {
                    literal: parameter.resolved_literal().map(str::to_owned),
                    packed: parameter.packed_layout().cloned(),
                    floating: parameter.floating_value(),
                },
            )
        };
        let paths = source.generated_parameters().interface_parameters();
        let interface_parameters = if paths.is_empty() {
            HashMap::default()
        } else {
            let visible = paths.values().map(String::as_str).collect::<HashSet<_>>();
            source
                .imported_parameters()
                .iter()
                .filter(|parameter| visible.contains(parameter.name()))
                .map(record)
                .collect()
        };
        Ok(Self {
            name: source.name().to_string(),
            is_program: source.is_program(),
            interface_handles: source.interface_handles().to_vec(),
            interface_port_elements: source
                .interface_port_arrays()
                .iter()
                .flat_map(|(name, elements)| {
                    elements
                        .iter()
                        .enumerate()
                        .map(move |(index, element)| (element.clone(), (name.clone(), index)))
                })
                .collect(),
            home_handles: source.home_handles().to_vec(),
            signals: signals(source),
            read_only: source
                .signals()
                .iter()
                .filter(|s| s.is_const())
                .map(|s| s.name().to_string())
                .chain(
                    source
                        .ports()
                        .iter()
                        .filter(|p| p.is_const())
                        .map(|p| p.name().to_string()),
                )
                .collect(),
            module_methods: source.module_methods().clone(),
            interface_scopes: source.interface_scope_names().iter().cloned().collect(),
            instances,
            constants,
            parameter_types,
            enum_literals: source.enum_literals().clone(),
            generated_parameters: source.generated_parameters().clone(),
            parameters: source.parameters().iter().map(record).collect(),
            interface_parameters,
        })
    }

    fn generated(&self, components: &[String], lookup: Lookup) -> bool {
        let scopes = &self.generated_parameters;
        match lookup {
            Lookup::Signal => {
                scopes.parameter(components).is_some()
                    || scopes.floating_parameter(components).is_some()
            }
            Lookup::Subroutine => {
                scopes.subroutine(components).is_some()
                    || (components.len() > 2 && scopes.call_port(components).is_some())
            }
        }
    }

    pub(super) fn instances(&self) -> &[LoweredSvInstance] {
        &self.instances
    }

    /// Array elements with the same name can have different bindings.
    pub(super) fn instance_at(&self, segment: &(String, usize)) -> Option<&LoweredSvInstance> {
        instance_segments(self).find_map(|((name, index), child)| {
            (name == segment.0 && index == segment.1).then_some(child)
        })
    }
}

/// The ports and signals of a module that a hierarchical name can denote:
/// not those that denote another object themselves.
fn signals(module: &sv::ir::Module) -> Vec<(String, sv::ir::Type, bool)> {
    module
        .ports()
        .iter()
        .map(|port| {
            (
                port.name().to_string(),
                port.r#type().clone(),
                port.is_net(),
            )
        })
        .chain(
            module
                .signals()
                .iter()
                // Imported variables have storage in the module's IR, but
                // their declarations belong to the package (IEEE 1800-2023 26.3).
                .filter(|signal| {
                    signal.hierarchical().is_none() && signal.package_variable().is_none()
                })
                .map(|signal| {
                    (
                        signal.name().to_string(),
                        signal.r#type().clone(),
                        signal.is_net(),
                    )
                }),
        )
        .collect()
}

/// The signal of another instance that a hierarchical name of a module
/// denotes.
#[derive(Clone)]
pub(super) struct HierarchicalReference {
    pub signal: sv::ast::HierarchicalSignal,
    pub start: HierarchicalStart,
    pub path: Vec<(String, usize)>,
    /// The specializations that hold the signal, from the different
    /// instances of the module, and its local name in each.
    pub targets: Vec<(ModuleId, String)>,
}

/// A shared caller must be allowed to write the target in every
/// instance. Bind qualifiers before pruning unreachable subroutines.
pub(super) fn read_only_names<'a>(
    references: &'a [HierarchicalReference],
    elaborated: &HashMap<ModuleId, ElaboratedModule>,
) -> Vec<&'a str> {
    references
        .iter()
        .filter(|reference| {
            reference
                .targets
                .iter()
                .any(|(id, name)| elaborated[id].read_only.contains(name))
        })
        .map(|reference| reference.signal.name.as_str())
        .collect()
}

/// A function or task of another instance that a hierarchical name of a
/// module calls (IEEE 1800-2023 23.8).
#[derive(Clone)]
pub(super) struct HierarchicalCall {
    /// The path denotes the calling instance's own subroutine.
    pub local: bool,
    /// The name, as [`sv::ParsedSource::hierarchical_names`] spells it,
    /// which is also the name the module calls the subroutine by.
    pub written: String,
    pub start: HierarchicalStart,
    /// The instance path from the start to the instance that declares it.
    pub path: Vec<(String, usize)>,
    /// The specializations that declare the subroutine, from the different
    /// instances of the module, and its name in each.
    pub targets: Vec<(ModuleId, String)>,
    /// The variable of the target module that holds the receiver of a
    /// method call (IEEE 1800-2023 8.4).
    receiver: Option<String>,
}

/// What a hierarchical name is followed to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lookup {
    Signal,
    Subroutine,
}

/// The type a found subroutine carries in place of a signal's, which no
/// comparison of followings tells apart.
fn subroutine_placeholder_type() -> sv::ast::Type {
    sv::ast::Type::resolved(sv::ast::TypeKind::Logic, false, None, &[], &[])
}

/// The start and instance path, from a module, of the object that the
/// reference `start` and `path` names from the instance that `caller_start`
/// and `caller_path` name from the module: the references of a subroutine
/// that the module calls through a hierarchical name, seen from the module.
pub(super) fn compose(
    (caller_start, caller_path): (HierarchicalStart, &[(String, usize)]),
    (start, path): (HierarchicalStart, &[(String, usize)]),
) -> Option<(HierarchicalStart, Vec<(String, usize)>)> {
    let HierarchicalStart::Ancestor(levels) = start else {
        return Some((HierarchicalStart::Root, path.to_vec()));
    };
    let below = caller_path.len();
    let joined = |kept: &[(String, usize)]| [kept, path].concat();
    match caller_start {
        HierarchicalStart::Root => {
            let kept = below.checked_sub(levels)?;
            Some((HierarchicalStart::Root, joined(&caller_path[..kept])))
        }
        HierarchicalStart::Ancestor(above) => Some(if levels <= below {
            (
                HierarchicalStart::Ancestor(above),
                joined(&caller_path[..below - levels]),
            )
        } else {
            (
                HierarchicalStart::Ancestor(above + levels - below),
                path.to_vec(),
            )
        }),
    }
}

/// The instances of a child specialization in one parent, in source order.
#[derive(Clone)]
pub(super) struct Parent {
    id: ModuleId,
    indices: Vec<usize>,
}

/// The specialized hierarchy, for following names through it.
pub(super) struct Hierarchy<'a> {
    root: ModuleId,
    /// The root is the generated root of several top-level modules, which
    /// stands for `$root` (23.3.1).
    hidden_root: bool,
    keys: &'a HashMap<ModuleId, &'a LoweredSvModuleKey>,
    module_ids: &'a HashMap<LoweredSvModuleKey, ModuleId>,
    elaborated: &'a HashMap<ModuleId, ElaboratedModule>,
    analyzed: &'a HashMap<String, AnalyzedSvModule>,
    /// The specializations that instantiate each specialization.
    parents: HashMap<ModuleId, Vec<Parent>>,
}

/// Distinguish an invalid name from a valid name whose binding differs
/// between instances of the same caller (IEEE 1800-2023 23.6, 23.8).
pub(super) enum ResolutionError {
    Invalid(sv::AnalyzerError),
    Specialize {
        child: ModuleId,
        groups: Vec<Parent>,
    },
}

impl From<sv::AnalyzerError> for ResolutionError {
    fn from(error: sv::AnalyzerError) -> Self {
        Self::Invalid(error)
    }
}

/// Resolve a name the analysis needs. The initial lexical scan only
/// collects candidates, which include names in inactive generate blocks.
/// `enclosing` counts leading generate scopes supplied by lexical lookup.
pub(super) fn bind(
    hierarchy: &Hierarchy<'_>,
    module: ModuleId,
    components: &[String],
    enclosing: usize,
    references: &mut Vec<HierarchicalReference>,
    calls: &mut Vec<HierarchicalCall>,
) -> Result<bool, ResolutionError> {
    Ok(resolve_name(hierarchy, module, components, references)?
        || resolve_call(hierarchy, module, components, enclosing, calls)?)
}

/// Instances sharing a binding use one specialization, keeping the
/// original id for the first group in source order. If a caller
/// is further below this fork, resolving again propagates the distinction
/// down to that caller without duplicating unrelated siblings.
pub(super) fn split(
    child: ModuleId,
    original: LoweredSvModuleKey,
    mut groups: Vec<Parent>,
    modules: &mut HashMap<LoweredSvModuleKey, ModuleId>,
    elaborated: &mut HashMap<ModuleId, ElaboratedModule>,
    pending: &mut Vec<ModuleId>,
    complete: &mut HashMap<ModuleId, sv::Ir>,
) {
    groups.sort_unstable_by_key(|group| (group.id, group.indices[0]));
    for group in groups.into_iter().skip(1) {
        let id = ModuleId(modules.len());
        let mut key = original.clone();
        key.upward_variant = Some(id);
        let parent = elaborated.get_mut(&group.id).unwrap();
        for index in group.indices {
            parent.instances[index].upward_variant = Some(id);
        }
        modules.insert(key, id);
        elaborated.insert(id, elaborated[&child].clone());
        if let Some(ir) = complete.get(&child) {
            complete.insert(id, ir.clone());
        } else {
            pending.push(id);
        }
    }
}

/// A name followed to a signal, relative to where the following started.
#[derive(Clone, PartialEq, Eq)]
struct Found {
    /// Whether the following started at the top instance: `path` is then the
    /// path of the signal's instance in the design and `levels` is zero.
    rooted: bool,
    /// How many instances above the name's module the following started.
    levels: usize,
    path: Vec<(String, usize)>,
    /// How many leading components name the signal.
    length: usize,
    /// Whether the last of them also selects an element of the signal, as
    /// `r[0]` of `top.u.r[0].f` does: the name scan spells a constant index
    /// followed by a member as part of the component, as it does those of
    /// instance arrays and generate blocks.
    selects: bool,
    /// The typed literal of the named constant the path denotes,
    /// which no signal holds.
    constant: Option<String>,
    /// A class method has a receiver. A generate block also qualifies
    /// its subroutines but contributes no argument to a call.
    receiver: Option<String>,
    /// A call entering an interface port follows the connection to
    /// its owner. Until then, target is the subroutine's declared name.
    call_port: Option<String>,
    target: String,
    r#type: sv::ast::Type,
    is_net: bool,
    /// The specializations that hold the signal.
    modules: Vec<ModuleId>,
}

impl HierarchicalReference {
    /// Different spellings of the same object, such as Top.u.clk
    /// and $root.Top.u.clk, use a single bound signal (23.8).
    fn denotes(
        &self,
        hierarchy: &Hierarchy<'_>,
        module: ModuleId,
        start: HierarchicalStart,
        found: &Found,
    ) -> bool {
        if self.signal.local
            || !self
                .targets
                .iter()
                .map(|(id, target)| (*id, target))
                .eq(found.modules.iter().map(|id| (*id, &found.target)))
        {
            return false;
        }
        if self.start == start {
            return self.path == found.path;
        }
        hierarchy
            .absolute(module, self.start, &self.path)
            .is_some_and(|known| {
                hierarchy.absolute(module, start, &found.path).as_ref() == Some(&known)
            })
    }

    /// A reference from the top instance along `path` to `targets`.
    pub(super) fn rooted(
        signal: sv::ast::HierarchicalSignal,
        path: Vec<(String, usize)>,
        targets: Vec<(ModuleId, String)>,
    ) -> Self {
        Self {
            signal,
            start: HierarchicalStart::Root,
            path,
            targets,
        }
    }
}

impl Found {
    fn subroutine(
        module: ModuleId,
        path: Vec<(String, usize)>,
        length: usize,
        target: String,
        receiver: Option<String>,
    ) -> Self {
        Self {
            rooted: false,
            levels: 0,
            path,
            length,
            selects: false,
            constant: None,
            call_port: None,
            receiver,
            target,
            r#type: subroutine_placeholder_type(),
            is_net: false,
            modules: vec![module],
        }
    }

    /// Program signals and subroutines may be referenced from another
    /// program, but design code cannot read or write those signals or
    /// call that code (24.3, 24.3.1). A parameter is a named constant.
    fn check_program_access(
        &self,
        hierarchy: &Hierarchy<'_>,
        caller: ModuleId,
        components: &[String],
    ) -> Result<(), sv::AnalyzerError> {
        if self.constant.is_none()
            && !hierarchy.elaborated[&caller].is_program
            && self
                .modules
                .iter()
                .any(|owner| hierarchy.elaborated[owner].is_program)
        {
            return Err(sv::AnalyzerError::Parse(format!(
                "hierarchical access to `{}` from outside a program is illegal (IEEE 1800-2023 24.3)",
                self.written(components)
            )));
        }
        Ok(())
    }

    /// The leading components of `components` that name the signal,
    /// without the index of an element of it that the last one selects.
    fn named(&self, components: &[String]) -> Vec<String> {
        let mut named = components[..self.length.min(components.len())].to_vec();
        if self.selects
            && let Some(last) = named.last_mut()
            && let Some(name) = without_index(last)
        {
            *last = name.to_string();
        }
        named
    }

    /// The name of the signal, as [`Self::named`] spells it.
    fn written(&self, components: &[String]) -> String {
        self.named(components).join(".")
    }

    /// Whether two followings reach the same relative object, if from
    /// different specializations.
    fn same_object(&self, other: &Found) -> bool {
        (
            self.rooted,
            self.levels,
            &self.path,
            self.length,
            self.selects,
            &self.constant,
            &self.receiver,
            &self.call_port,
            &self.target,
            &self.r#type,
            self.is_net,
        ) == (
            other.rooted,
            other.levels,
            &other.path,
            other.length,
            other.selects,
            &other.constant,
            &other.receiver,
            &other.call_port,
            &other.target,
            &other.r#type,
            other.is_net,
        )
    }
}

impl<'a> Hierarchy<'a> {
    pub(super) fn new(
        root: ModuleId,
        hidden_root: bool,
        keys: &'a HashMap<ModuleId, &'a LoweredSvModuleKey>,
        module_ids: &'a HashMap<LoweredSvModuleKey, ModuleId>,
        elaborated: &'a HashMap<ModuleId, ElaboratedModule>,
        analyzed: &'a HashMap<String, AnalyzedSvModule>,
    ) -> Self {
        let mut parents: HashMap<ModuleId, Vec<Parent>> = HashMap::default();
        for (&parent, module) in elaborated {
            for (index, instance) in module.instances().iter().enumerate() {
                if let Some(&child) = module_ids.get(&LoweredSvModuleKey::instance_key(instance)) {
                    let parents = parents.entry(child).or_default();
                    if let Some(last) = parents.last_mut()
                        && last.id == parent
                    {
                        last.indices.push(index);
                    } else {
                        parents.push(Parent {
                            id: parent,
                            indices: vec![index],
                        });
                    }
                }
            }
        }
        Self {
            root,
            hidden_root,
            keys,
            module_ids,
            elaborated,
            analyzed,
            parents,
        }
    }

    /// The name `module` has in the source, which hierarchical names spell.
    fn authored_name(&self, module: ModuleId) -> &str {
        let name = &self.keys[&module].name;
        self.analyzed.get(name).map_or(name, |analyzed| {
            analyzed.packages.authored_module_name(name)
        })
    }

    /// Follow `components[at..]` down from an instance of `module`: the
    /// longest instance name at each level, which may carry generate scope
    /// prefixes (`g[1].u`) or an array index (`u[3]`), then the longest
    /// signal name of the last instance. The first `enclosing` components
    /// are scopes surrounding the caller (23.8, 27.6).
    fn walk(
        &self,
        mut module: ModuleId,
        components: &[String],
        mut at: usize,
        lookup: Lookup,
        enclosing: usize,
    ) -> Result<Option<Found>, sv::AnalyzerError> {
        let mut path = Vec::new();
        let mut parents = Vec::new();
        'instances: while at < components.len() {
            let elaborated = &self.elaborated[&module];
            for end in (at + 1..components.len()).rev() {
                let name = instance_spelling(&components[at..end]);
                if let Some((segment, child)) = find_instance(elaborated, &name) {
                    // Only the prefix supplied by lexical lookup can
                    // enter an unnamed generate block (23.6, 27.6).
                    if lookup == Lookup::Subroutine && child.unnamed_scope_len != 0 {
                        let visible: usize = components
                            .get(at..enclosing)
                            .unwrap_or_default()
                            .iter()
                            .map(|part| part.len() + 1)
                            .sum();
                        if child.unnamed_scope_len >= visible {
                            return Ok(None);
                        }
                    }
                    if lookup == Lookup::Subroutine {
                        parents.push((module, child));
                    }
                    module = *self
                        .module_ids
                        .get(&LoweredSvModuleKey::instance_key(child))
                        .ok_or_else(|| {
                            sv::AnalyzerError::Unsupported(format!(
                                "instance `{name}` of hierarchical reference `{}`",
                                components.join(".")
                            ))
                        })?;
                    path.push(segment);
                    at = end;
                    continue 'instances;
                }
            }
            break;
        }
        if lookup == Lookup::Subroutine {
            let elaborated = &self.elaborated[&module];
            let analyzed = &self.analyzed[&elaborated.name];
            // A function or task of the module's own scope (23.8).
            let member = &components[at..];
            if let Some(port) = elaborated
                .generated_parameters
                .call_port_from(member, enclosing.saturating_sub(at))
            {
                let mut found = Found::subroutine(
                    module,
                    path,
                    components.len(),
                    member.last().unwrap().clone(),
                    None,
                );
                found.call_port = Some(port.to_owned());
                for (parent, instance) in parents.into_iter().rev() {
                    if found.call_port.is_none() {
                        break;
                    }
                    if self.connect_call(&mut found, parent, instance).is_none() {
                        return Ok(None);
                    }
                    found.path.pop();
                }
                return Ok(Some(found));
            }
            let (target, receiver) =
                if let Some(target) = elaborated.generated_parameters.subroutine(member) {
                    (target.to_owned(), None)
                } else {
                    match member {
                        [name]
                            if analyzed
                                .parsed()
                                .subroutine_names(&analyzed.name, &analyzed.packages)
                                .contains(name) =>
                        {
                            (name.clone(), None)
                        }
                        [handle, method] => {
                            let handle = handle.trim_end();
                            let Some(target) = find_signal(elaborated, analyzed, handle)
                                .filter(|(_, ty, _)| ty.unpacked_ranges().is_empty())
                                .and_then(|(_, ty, _)| ty.class())
                                .and_then(|class| elaborated.module_methods.target(class, method))
                            else {
                                return Ok(None);
                            };
                            (target.to_owned(), Some(handle.to_owned()))
                        }
                        _ => return Ok(None),
                    }
                };
            return Ok(Some(Found::subroutine(
                module,
                path,
                components.len(),
                target,
                receiver,
            )));
        }
        self.walk_signal(module, components, at, path, None)
    }

    /// A port runs the subroutine of the connected instance. Array
    /// declarations can use different bounds on the two sides (25.3).
    fn connect_call(
        &self,
        found: &mut Found,
        parent: ModuleId,
        instance: &LoweredSvInstance,
    ) -> Option<()> {
        let actual = super::virtual_interfaces::connected_handle(
            &self.elaborated[&found.modules[0]],
            instance,
            found.call_port.as_deref()?,
        )?;
        let enclosing = &self.elaborated[&parent];
        if enclosing
            .home_handles
            .iter()
            .any(|h| h.port && h.handle == *actual)
        {
            // A forwarding port can itself select a modport.
            let path = [
                instance_spelling(std::slice::from_ref(actual)),
                found.target.clone(),
            ];
            let port = enclosing.generated_parameters.call_port(&path)?;
            found.call_port = Some(port.to_owned());
        } else {
            let target = enclosing.home_handles.iter().find_map(|handle| {
                // A program bound out of an interface can connect to an
                // instance nested under that interface (24.3).
                let field = if handle.handle == *actual {
                    &found.target
                } else {
                    let tail = actual.strip_prefix(&handle.handle)?.strip_prefix('.')?;
                    &format!("{tail}.{}", found.target)
                };
                handle
                    .members
                    .iter()
                    .find(|(name, _)| name == field)
                    .map(|(_, target)| target)
            })?;
            found.target.clone_from(target);
            found.call_port = None;
        }
        found.modules[0] = parent;
        Some(())
    }

    /// A relative name can stop below the interface that owns the call.
    /// Split the specialization when the same port reaches different
    /// instances, just as for upward subroutine references (23.8).
    fn follow_port(
        &self,
        start: &mut HierarchicalStart,
        found: &mut Found,
    ) -> Result<bool, ResolutionError> {
        let mut visited = HashSet::default();
        while let Some(port) = &found.call_port {
            let HierarchicalStart::Ancestor(n) = start else {
                return Ok(false);
            };
            let child = found.modules[0];
            if !visited.insert(child) {
                return Ok(false);
            }
            let Some(parents) = self
                .parents
                .get(&child)
                .filter(|parents| !parents.is_empty())
            else {
                return Ok(false);
            };
            let [parent] = parents.as_slice() else {
                return Err(ResolutionError::Specialize {
                    child,
                    groups: parents.clone(),
                });
            };
            let instances = &self.elaborated[&parent.id].instances;
            let mut bindings = HashMap::<_, Vec<usize>>::default();
            for &index in &parent.indices {
                let handle = super::virtual_interfaces::connected_handle(
                    &self.elaborated[&child],
                    &instances[index],
                    port,
                );
                bindings.entry(handle).or_default().push(index);
            }
            if bindings.len() > 1 {
                return Err(ResolutionError::Specialize {
                    child,
                    groups: bindings
                        .into_values()
                        .map(|indices| Parent {
                            id: parent.id,
                            indices,
                        })
                        .collect(),
                });
            }
            if self
                .connect_call(found, parent.id, &instances[parent.indices[0]])
                .is_none()
            {
                return Ok(false);
            }
            *n += 1;
        }
        Ok(true)
    }

    /// Match the longest signal prefix before applying element and field
    /// selects. A nested program can spell this prefix relative to the
    /// enclosing interface even though the host holds its signals (24.3).
    fn walk_signal(
        &self,
        module: ModuleId,
        components: &[String],
        at: usize,
        path: Vec<(String, usize)>,
        enclosing: Option<&sv::ast::EnclosingScope>,
    ) -> Result<Option<Found>, sv::AnalyzerError> {
        let elaborated = &self.elaborated[&module];
        let analyzed = &self.analyzed[&elaborated.name];
        let signal = |name: &str| {
            let name = match enclosing {
                Some(scope) => scope.interface_signal(name)?,
                None => name,
            };
            find_signal(elaborated, analyzed, name)
        };
        let Some((length, selects, target, r#type, is_net)) =
            (at + 1..=components.len()).rev().find_map(|end| {
                let name = components[at..end].join(".");
                if let Some((target, r#type, is_net)) = signal(&name) {
                    return Some((end, false, target, r#type, is_net));
                }
                // An element of the signal, whose members the rest of the
                // name selects (IEEE 1800-2023 7.4.5, 23.6).
                let name = without_index(&name)?;
                let (target, r#type, is_net) = signal(name)?;
                Some((end, true, target, r#type, is_net))
            })
        else {
            // A named constant can be followed by packed member selects.
            // Prefer the longest path, including generated scopes, and let
            // the expression binder apply the suffix to the typed value.
            for end in (at + 1..=components.len()).rev() {
                if let Some((constant, r#type)) =
                    constant(elaborated, &components[at..end], enclosing)?
                {
                    return Ok(Some(Found {
                        rooted: false,
                        levels: 0,
                        path,
                        length: end,
                        selects: false,
                        constant: Some(constant),
                        call_port: None,
                        receiver: None,
                        target: components[at].clone(),
                        r#type,
                        is_net: false,
                        modules: vec![module],
                    }));
                }
            }
            return Ok(None);
        };
        // A handle of a covergroup of an interface instance belongs to the
        // body of the instance (IEEE 1800-2023 19.3, 25.3).
        if let Some(rejection) = sv::interface_covergroup_type_reference(r#type) {
            return Err(rejection);
        }
        if r#type.is_unpacked_union() && length == components.len() {
            return Err(sv::AnalyzerError::Unsupported(format!(
                "hierarchical reference `{}` to an unpacked union",
                components[..length].join(".")
            )));
        }
        let r#type = resolved_type(elaborated, r#type).ok_or_else(|| {
            sv::AnalyzerError::Unsupported(format!(
                "hierarchical reference `{}` to a signal of this type",
                components[..length].join(".")
            ))
        })?;
        Ok(Some(Found {
            rooted: false,
            levels: 0,
            path,
            length,
            selects,
            constant: None,
            call_port: None,
            receiver: None,
            target,
            r#type,
            is_net,
            modules: vec![module],
        }))
    }

    /// Follow a name written in `module` down from it: from an instance of
    /// it, a local interface, or from the module's own name (23.8).
    fn downward(
        &self,
        module: ModuleId,
        components: &[String],
        lookup: Lookup,
    ) -> Result<Option<Found>, sv::AnalyzerError> {
        let elaborated = &self.elaborated[&module];
        if lookup == Lookup::Subroutine && components.len() == 1 {
            // Check each ancestor itself, nearest first (23.8.1).
            return self.walk(module, components, 0, lookup, 0);
        }
        if starts_at_instance(elaborated, components) {
            return Ok(self
                .walk(module, components, 0, lookup, 0)?
                .filter(|found| !found.path.is_empty() || lookup == Lookup::Subroutine));
        }
        if elaborated.generated(components, lookup) {
            return self.walk(module, components, 0, lookup, 0);
        }
        // Interface instances are flattened into the module's signals, rather
        // than retained as child modules. Their scopes still participate in
        // upwards lookup (IEEE 1800-2023 23.8).
        if (1..components.len()).any(|end| {
            elaborated
                .interface_scopes
                .contains(&components[..end].join("."))
        }) {
            return self.walk(module, components, 0, lookup, 0);
        }
        if components[0] == self.authored_name(module) {
            return self.walk(module, components, 1, lookup, 0);
        }
        Ok(None)
    }

    /// The instantiation's parent scope may be a generate block (23.8).
    /// Only a call that distinguishes blocks needs separate analyses of
    /// two instances of the same child under this parent.
    fn enclosing_call(
        &self,
        parent: &Parent,
        child: ModuleId,
        components: &[String],
    ) -> Result<Option<Found>, ResolutionError> {
        if let Some(scope) = self.keys[&child].enclosing.as_deref()
            && let Some(bound) = scope.interface_subroutine(&components.join("."))
        {
            return Ok(Some(Found::subroutine(
                parent.id,
                Vec::new(),
                components.len(),
                bound.to_owned(),
                None,
            )));
        }
        let module = &self.elaborated[&parent.id];
        let target = |index: usize| {
            let instance = &module.instances[index].instance_name;
            module
                .generated_parameters
                .find_enclosing_call(instance, components, |path, local| {
                    if let Some(name) = local {
                        return Some(Ok(Found::subroutine(
                            parent.id,
                            Vec::new(),
                            components.len(),
                            name.to_owned(),
                            None,
                        )));
                    }
                    if components.len() < 2
                        || (!starts_at_instance(module, path)
                            && module
                                .generated_parameters
                                .call_port_from(path, path.len() - components.len())
                                .is_none())
                    {
                        return None;
                    }
                    // The block prefix belongs to the path of the instance,
                    // but is not part of the name written by the caller.
                    self.walk(
                        parent.id,
                        path,
                        0,
                        Lookup::Subroutine,
                        path.len() - components.len(),
                    )
                    .map(|found| {
                        found.map(|f| Found {
                            length: components.len(),
                            ..f
                        })
                    })
                    .transpose()
                })
                .transpose()
        };
        let first = target(parent.indices[0])?;
        for &index in &parent.indices[1..] {
            if target(index)? == first {
                continue;
            }
            let mut groups = HashMap::default();
            for &index in &parent.indices {
                let key = target(index)?.map(|f| (f.path, f.target, f.receiver, f.call_port));
                groups.entry(key).or_insert_with(Vec::new).push(index);
            }
            return Err(ResolutionError::Specialize {
                child,
                groups: groups
                    .into_values()
                    .map(|indices| Parent {
                        id: parent.id,
                        indices,
                    })
                    .collect(),
            });
        }
        Ok(first)
    }

    /// Follow a name upwards from every instance of `module` (IEEE 1800-2023
    /// 23.8): at each enclosing instance, from an instance of its scope or
    /// from its module name. The name must denote the same relative object
    /// from each instance, or the same object of the design (see
    /// [`Self::rooted`]); `None` if it denotes none from some instance.
    fn upward(
        &self,
        module: ModuleId,
        components: &[String],
        memo: &mut HashMap<ModuleId, Option<Found>>,
        lookup: Lookup,
    ) -> Result<Option<Found>, ResolutionError> {
        let mut found: Option<Found> = None;
        let parents = self.parents.get(&module).map_or(&[][..], Vec::as_slice);
        if parents.is_empty() {
            return Ok(None);
        }
        for group in parents {
            let parent = group.id;
            let from_parent = if lookup == Lookup::Subroutine
                && let Some(found) = self.enclosing_call(group, module, components)?
            {
                Some(found)
            } else if lookup == Lookup::Signal
                && let Some(scope) = self.keys[&module].enclosing.as_deref()
                && let Some(found) =
                    self.walk_signal(parent, components, 0, Vec::new(), Some(scope))?
            {
                Some(found)
            } else {
                match memo.get(&parent) {
                    Some(cached) => cached.clone(),
                    None => {
                        let resolved = match self.downward(parent, components, lookup)? {
                            Some(found) => Some(found),
                            None => self.upward(parent, components, memo, lookup)?,
                        };
                        memo.insert(parent, resolved.clone());
                        resolved
                    }
                }
            };
            let Some(mut from_parent) = from_parent else {
                return Ok(None);
            };
            if !from_parent.rooted {
                from_parent.levels += 1;
            }
            match &mut found {
                None => found = Some(from_parent),
                // A constant has one value and a subroutine has one body
                // per analysis. Unlike a signal, neither can be rebound
                // through a per-instance storage alias.
                Some(first)
                    if (lookup == Lookup::Subroutine
                        && (first.modules != from_parent.modules
                            || first.target != from_parent.target
                            || first.call_port != from_parent.call_port))
                        || (first.constant.is_some()
                            && from_parent.constant.is_some()
                            && !first.same_object(&from_parent)) =>
                {
                    return Err(ResolutionError::Specialize {
                        child: module,
                        groups: parents.to_vec(),
                    });
                }
                Some(found) if found.same_object(&from_parent) => {
                    for module in from_parent.modules {
                        if !found.modules.contains(&module) {
                            found.modules.push(module);
                        }
                    }
                }
                // The instances are at different depths below the scope the
                // name starts at, or below different scopes of that name.
                Some(_) => {
                    return match self.rooted(module, components, &mut HashMap::default(), lookup)? {
                        Some(rooted) => Ok(Some(rooted)),
                        None => Err(ResolutionError::Invalid(sv::AnalyzerError::Unsupported(
                            format!(
                                "upward hierarchical reference `{}` that denotes different \
                             objects in instances of module `{}`",
                                components.join("."),
                                self.authored_name(module)
                            ),
                        ))),
                    };
                }
            }
        }
        Ok(found)
    }

    /// Follow a name upwards from every instance of `module` to one object
    /// of the design: the scope the name starts at is found above each
    /// instance, as [`Self::upward`] finds it, and is a single instance.
    /// `None` if the instances denote different objects, or some none.
    fn rooted(
        &self,
        module: ModuleId,
        components: &[String],
        memo: &mut HashMap<ModuleId, Option<Found>>,
        lookup: Lookup,
    ) -> Result<Option<Found>, sv::AnalyzerError> {
        let mut found: Option<Found> = None;
        for group in self.parents.get(&module).map_or(&[][..], Vec::as_slice) {
            let parent = group.id;
            let from_parent = match memo.get(&parent) {
                Some(cached) => cached.clone(),
                None => {
                    let resolved = match self.downward(parent, components, lookup)? {
                        Some(mut found) => self.instance_path(parent).map(|mut path| {
                            path.append(&mut found.path);
                            Found {
                                rooted: true,
                                levels: 0,
                                path,
                                ..found
                            }
                        }),
                        None => self.rooted(parent, components, memo, lookup)?,
                    };
                    memo.insert(parent, resolved.clone());
                    resolved
                }
            };
            let Some(from_parent) = from_parent else {
                return Ok(None);
            };
            match &found {
                None => found = Some(from_parent),
                Some(found) if found.same_object(&from_parent) => {}
                Some(_) => return Ok(None),
            }
        }
        Ok(found)
    }

    /// Follow the written path back up before treating a call as local.
    /// If a specialization covers both the target and other instances,
    /// distinguish those bindings first. The lexical scan skips this call
    /// until analysis actually needs it, as for upward resolution (23.8).
    fn calls_self(
        &self,
        mut module: ModuleId,
        start: HierarchicalStart,
        found: &Found,
    ) -> Result<bool, ResolutionError> {
        if found.receiver.is_some()
            || found.modules != [module]
            || matches!(start, HierarchicalStart::Ancestor(n) if n != found.path.len())
        {
            return Ok(false);
        }
        for step in found.path.iter().rev() {
            let Some(parents) = self.parents.get(&module) else {
                return Ok(false);
            };
            let [parent] = parents.as_slice() else {
                return Err(ResolutionError::Specialize {
                    child: module,
                    groups: parents.clone(),
                });
            };
            let target = instance_segments(&self.elaborated[&parent.id])
                .position(|((name, index), _)| name == step.0 && index == step.1);
            let Some(index) = target.filter(|i| parent.indices.contains(i)) else {
                return Ok(false);
            };
            if parent.indices.len() > 1 {
                let mut siblings = parent.clone();
                siblings.indices.retain(|&i| i != index);
                let selected = Parent {
                    id: parent.id,
                    indices: vec![index],
                };
                return Err(ResolutionError::Specialize {
                    child: module,
                    groups: vec![selected, siblings],
                });
            }
            module = parent.id;
        }
        Ok(start != HierarchicalStart::Root || module == self.root)
    }

    /// The path of the only instance of `module` in the design, from the top
    /// instance; `None` if it has several instances.
    fn instance_path(&self, module: ModuleId) -> Option<Vec<(String, usize)>> {
        if module == self.root {
            return Some(Vec::new());
        }
        let [parent] = self.parents.get(&module)?.as_slice() else {
            return None;
        };
        let segment = self.only_segment(parent.id, module)?;
        let mut path = self.instance_path(parent.id)?;
        path.push(segment);
        Some(path)
    }

    /// The segment of the only instance of `module` under `parent`.
    fn only_segment(&self, parent: ModuleId, module: ModuleId) -> Option<(String, usize)> {
        let mut matches = instance_segments(&self.elaborated[&parent]).filter(|(_, instance)| {
            self.module_ids
                .get(&LoweredSvModuleKey::instance_key(instance))
                == Some(&module)
        });
        let ((name, index), _) = matches.next()?;
        matches.next().is_none().then(|| (name.to_owned(), index))
    }

    /// Variables, enumeration constants and subroutine signatures of a
    /// specialization name types of the same instance (IEEE 1800-2023 6.22).
    fn qualify_enumerations(
        &self,
        ty: &mut sv::ast::Type,
        owner: ModuleId,
        caller: ModuleId,
        start: HierarchicalStart,
        path: &[(String, usize)],
    ) {
        ty.qualify_instance_enumerations(|scope| {
            let mut path = path;
            let mut owners = vec![owner];
            while owners.iter().any(|&id| self.forwards_enum(id, scope)) {
                path = path.split_last()?.1;
                owners = self.parents_of(&owners);
            }
            if owners.iter().any(|&id| self.declares_enum(id, scope)) {
                self.enum_instance(caller, start, path)
            } else {
                None
            }
        });
    }

    // In a recursive instantiation, the forwarding module and its
    // parent can have the same name. Follow the type argument first.
    fn forwards_enum(&self, id: ModuleId, scope: &str) -> bool {
        self.keys[&id]
            .parameter_overrides
            .iter()
            .filter_map(|arg| arg.bound_type.as_ref())
            .any(|ty| ty.contains_enumeration_from(scope))
    }

    fn declares_enum(&self, id: ModuleId, scope: &str) -> bool {
        let name = &self.keys[&id].name;
        let packages = &self.analyzed[name].packages;
        let name = packages.configured_module_name(name).unwrap_or(name);
        scope
            .strip_prefix(name)
            .is_some_and(|rest| rest.starts_with('#'))
    }

    /// A specialization is analyzed once, but each instance declares its
    /// own local enum (6.22). Reusing one C symbol for all of them would
    /// silently collapse distinct prototypes. Forwarding a parent's enum
    /// to several children is fine if they share that declaring instance.
    pub(super) fn dpi_enum_instance(
        &self,
        module: ModuleId,
        scope: &str,
        symbol: &str,
        name: &str,
    ) -> Result<Option<ModuleId>, celox_frontend_core::ParserError> {
        // Paths to a shared specialization can forward the same enum
        // through different numbers of parameters. Stop at the declaration
        // on each path, visiting a shared ancestor only once.
        let mut pending = vec![module];
        let mut seen = HashSet::default();
        let mut owner = None;
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            if self.forwards_enum(id, scope) {
                if let Some(parents) = self.parents.get(&id) {
                    pending.extend(parents.iter().map(|parent| parent.id));
                }
            } else if self.declares_enum(id, scope) {
                if owner.is_some() || self.instance_path(id).is_none() {
                    return Err(celox_frontend_core::ParserError::ExternSignatureMismatch {
                        name: symbol.into(),
                        first: format!("enum {name} in one instance"),
                        second: format!("enum {name} in another instance (6.22)"),
                    });
                }
                owner = Some(id);
            }
        }
        Ok(owner)
    }

    /// The possible parent specializations, keeping each once when several
    /// paths through the hierarchy reach it.
    fn parents_of(&self, modules: &[ModuleId]) -> Vec<ModuleId> {
        modules
            .iter()
            .flat_map(|id| {
                self.parents
                    .get(id)
                    .into_iter()
                    .flatten()
                    .map(|parent| parent.id)
            })
            .collect::<HashSet<_>>()
            .into_iter()
            .collect()
    }

    /// All instances sharing this analysis must be inside the named
    /// instance. Siblings may share a parent even when they have no single
    /// path of their own. Visit each parent specialization at most once.
    fn all_under(&self, module: ModuleId, path: &[(String, usize)]) -> bool {
        let mut pending = vec![module];
        let mut seen = HashSet::default();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            if let Some(here) = self.instance_path(id) {
                if !here.starts_with(path) {
                    return false;
                }
            } else if let Some(parents) = self.parents.get(&id) {
                pending.extend(parents.iter().map(|parent| parent.id));
            } else {
                return false;
            }
        }
        true
    }

    /// The instance that owns a hierarchical enumeration. A name returning
    /// to the referring instance keeps the original declaration (6.22).
    fn enum_instance(
        &self,
        module: ModuleId,
        start: HierarchicalStart,
        mut path: &[(String, usize)],
    ) -> Option<String> {
        let HierarchicalStart::Ancestor(mut above) = start else {
            if path.is_empty() || self.all_under(module, path) {
                return None;
            }
            return Some(format!("root{path:?}"));
        };
        // Each step can have several parent specializations. Cancel a
        // descent only if every possible parent returns to the caller
        // through the same single child (including array indices).
        let mut level = vec![module];
        let mut below = Vec::new();
        for _ in 0..above {
            let parents = self.parents_of(&level);
            below.push(level);
            level = parents;
        }
        while let Some((children, segment)) = below.last().zip(path.first()) {
            if !children.iter().all(|&child| {
                self.parents.get(&child).is_some_and(|parents| {
                    parents
                        .iter()
                        .all(|parent| self.only_segment(parent.id, child).as_ref() == Some(segment))
                })
            }) {
                break;
            }
            level = below.pop().unwrap();
            above -= 1;
            path = &path[1..];
        }
        if path.is_empty() {
            return None;
        }
        // Names from the root and from a uniquely located ancestor may
        // denote the same instance. Use the resolved segments, never the
        // spelling of the name or the signal it selects.
        if let [owner] = level.as_slice()
            && let Some(mut absolute) = self.instance_path(*owner)
        {
            absolute.extend_from_slice(path);
            return Some(format!("root{absolute:?}"));
        }
        Some(format!("ancestor{above}{path:?}"))
    }

    /// The path from the top instance of the instance that a name written
    /// in `module` reaches from `start` along `path`; `None` if `module` has
    /// more than one possible starting instance at the requested level.
    fn absolute(
        &self,
        module: ModuleId,
        start: HierarchicalStart,
        path: &[(String, usize)],
    ) -> Option<Vec<(String, usize)>> {
        let mut absolute = match start {
            HierarchicalStart::Root => Vec::new(),
            HierarchicalStart::Ancestor(levels) => {
                let mut level = vec![module];
                for _ in 0..levels {
                    level = self.parents_of(&level);
                }
                let [owner] = level.as_slice() else {
                    return None;
                };
                self.instance_path(*owner)?
            }
        };
        absolute.extend(path.iter().cloned());
        Some(absolute)
    }
}

/// Resolve the hierarchical names of specialization `module` that its
/// source spells with literal instance indices: the signals of other
/// instances they denote, and the subroutines they call.
pub(super) fn resolve(
    hierarchy: &Hierarchy<'_>,
    module: ModuleId,
) -> (Vec<HierarchicalReference>, Vec<HierarchicalCall>) {
    let analyzed = &hierarchy.analyzed[&hierarchy.keys[&module].name];
    let mut references = Vec::new();
    let mut calls = Vec::new();
    // The lexical scan loses the boundary between an escaped identifier
    // and a following index. It also cannot distinguish a module's
    // interface from a same-named instance in a generate block. Let the
    // typed call supply those paths in the scope of the call site (23.8).
    let interfaces = &hierarchy.elaborated[&module].interface_scopes;
    let precise = |components: &[String]| {
        !components.iter().any(|part| part.starts_with('\\'))
            && !components
                .first()
                .is_some_and(|name| interfaces.contains(name))
    };
    for components in analyzed
        .parsed()
        .hierarchical_names(&analyzed.name, &analyzed.packages)
    {
        if let [name] = components.as_slice() {
            // Nested programs see their enclosing module's declarations
            // unless one of their own hides it (IEEE 1800-2023 24.3).
            // Use the same per-instance storage as an upward reference.
            let target = hierarchy.keys[&module]
                .enclosing
                .as_deref()
                .map_or(Some(name.as_str()), |scope| scope.parent_signal(name));
            let local = &hierarchy.elaborated[&module];
            if let Some(target) = target
                && !declares(local, name)
                && !local.parameters.contains_key(name)
                && let Some(parents) = hierarchy.parents.get(&module)
                && let Some(&Parent { id: parent, .. }) = parents.first()
                && hierarchy.elaborated[&parent]
                    .signals
                    .iter()
                    .any(|(candidate, ..)| candidate == target)
            {
                let path = [
                    hierarchy.authored_name(parent).to_owned(),
                    target.to_owned(),
                ];
                if let Ok(true) = resolve_name(hierarchy, module, &path, &mut references) {
                    let written = path.join(".");
                    let reference = references
                        .iter_mut()
                        .find(|r| r.signal.paths.contains(&written))
                        .unwrap();
                    reference.signal.name = name.clone();
                    reference.signal.paths.push(name.clone());
                }
            }
            continue;
        }
        // The scan also finds names in inactive generate branches. A name
        // the analysis uses reaches `resolve_name` again with its error.
        if !matches!(
            resolve_name(hierarchy, module, &components, &mut references),
            Ok(true)
        ) && precise(&components)
        {
            let _ = resolve_call(hierarchy, module, &components, 0, &mut calls);
        }
    }
    // A name indexed by a genvar, which analysis evaluates per element,
    // stands for its names with each element index the design has, so that
    // the analysis does not stop at each in turn.
    for pattern in analyzed
        .parsed()
        .hierarchical_name_patterns(&analyzed.name, &analyzed.packages)
    {
        for components in expand_pattern(hierarchy, &pattern) {
            if !matches!(
                resolve_name(hierarchy, module, &components, &mut references),
                Ok(true)
            ) && precise(&components)
            {
                let _ = resolve_call(hierarchy, module, &components, 0, &mut calls);
            }
        }
    }
    (references, calls)
}

/// The names that `pattern` (see `ParsedSource::hierarchical_name_patterns`)
/// stands for: each `name[*]` replaced by `name[k]` for every element index
/// `k` of an instance array or interface instance array of that name in the
/// design. At most [`MAX_PATTERN_EXPANSIONS`] names; a pattern of more
/// stands for none, and the analysis resolves its names one by one.
fn expand_pattern(hierarchy: &Hierarchy<'_>, pattern: &[String]) -> Vec<Vec<String>> {
    let mut expanded: Vec<Vec<String>> = vec![Vec::new()];
    for component in pattern {
        let Some(base) = component.strip_suffix("[*]") else {
            for name in &mut expanded {
                name.push(component.clone());
            }
            continue;
        };
        let indices = element_indices(hierarchy, base);
        if indices.is_empty()
            || expanded.len().saturating_mul(indices.len()) > MAX_PATTERN_EXPANSIONS
        {
            return Vec::new();
        }
        expanded = expanded
            .into_iter()
            .flat_map(|name| {
                indices.iter().map(move |index| {
                    let mut name = name.clone();
                    name.push(format!("{base}[{index}]"));
                    name
                })
            })
            .collect();
    }
    expanded
}

/// The most names one pattern of hierarchical names stands for.
const MAX_PATTERN_EXPANSIONS: usize = 4096;

/// The element indices of the instance arrays and interface instance arrays
/// named `base` in any specialization of the design.
fn element_indices(hierarchy: &Hierarchy<'_>, base: &str) -> std::collections::BTreeSet<i128> {
    let mut indices = std::collections::BTreeSet::new();
    for module in hierarchy.elaborated.values() {
        for instance in &module.instances {
            if let Some(index) = instance.array_index
                && (if index < 0 {
                    instance.instance_name == LoweredSvInstance::negative_name(base, index)
                } else {
                    instance.instance_name == base.trim_end()
                })
            {
                indices.insert(index);
            }
        }
        for scope in &module.interface_scopes {
            if let Some(index) = scope
                .strip_prefix(base)
                .and_then(|rest| rest.strip_prefix('['))
                .and_then(|rest| rest.strip_suffix(']'))
                .and_then(|index| index.parse::<i128>().ok())
            {
                indices.insert(index);
            }
        }
    }
    indices
}

/// Follow the hierarchical name `components` of `module` to an object
/// that `lookup` finds, and where the following started.
fn follow(
    hierarchy: &Hierarchy<'_>,
    module: ModuleId,
    components: &[String],
    lookup: Lookup,
) -> Result<Option<(HierarchicalStart, Found)>, ResolutionError> {
    let elaborated = &hierarchy.elaborated[&module];
    Ok(if components[0] == "$root" {
        root_name(hierarchy, components, lookup)?
    } else if starts_at_instance(elaborated, components)
        || components[0] == hierarchy.authored_name(module)
        || elaborated.generated(components, lookup)
    {
        hierarchy
            .downward(module, components, lookup)?
            .map(|found| (HierarchicalStart::Ancestor(0), found))
    } else if declares(elaborated, &components[0]) {
        // A variable, generate block or interface of the module.
        None
    } else {
        hierarchy
            .upward(module, components, &mut HashMap::default(), lookup)?
            .map(|found| {
                let start = if found.rooted {
                    HierarchicalStart::Root
                } else {
                    HierarchicalStart::Ancestor(found.levels)
                };
                (start, found)
            })
    })
}

/// What name `components`, which starts at `$root`, denotes (IEEE 1800-2023
/// 23.3.1), from whichever scope it is written in, an object that `lookup`
/// finds. The root of several top-level modules stands for `$root`, and its
/// instances are the tops.
fn root_name(
    hierarchy: &Hierarchy<'_>,
    components: &[String],
    lookup: Lookup,
) -> Result<Option<(HierarchicalStart, Found)>, sv::AnalyzerError> {
    let start = if hierarchy.hidden_root {
        1
    } else if components
        .get(1)
        .is_some_and(|name| name == hierarchy.authored_name(hierarchy.root))
    {
        2
    } else {
        return Ok(None);
    };
    Ok(hierarchy
        .walk(hierarchy.root, components, start, lookup, 0)?
        .map(|found| (HierarchicalStart::Root, found)))
}

/// A name that goes up and back down to the only instance of this
/// module denotes its own object (23.8), just like a name from $root.
/// In particular, an ordinary reference to Top.u.clk in instance u
/// is a use of the local clk when inferring a clock (16.14.6).
fn relative(
    hierarchy: &Hierarchy<'_>,
    module: ModuleId,
    start: HierarchicalStart,
    mut found: Found,
) -> (HierarchicalStart, Found) {
    if found.modules == [module]
        && start != HierarchicalStart::Ancestor(0)
        && let Some(path) = hierarchy.instance_path(module)
        && match start {
            HierarchicalStart::Root => path == found.path,
            HierarchicalStart::Ancestor(levels) => {
                levels == found.path.len() && path.ends_with(&found.path)
            }
        }
    {
        found.levels = 0;
        found.path.clear();
        return (HierarchicalStart::Ancestor(0), found);
    }
    if let Some(&owner) = found.modules.first() {
        hierarchy.qualify_enumerations(&mut found.r#type, owner, module, start, &found.path);
    }
    (start, found)
}

/// Add the reference of the hierarchical name `components` of `module` to
/// `references`. Whether the name denotes a signal not referenced yet.
fn resolve_name(
    hierarchy: &Hierarchy<'_>,
    module: ModuleId,
    components: &[String],
    references: &mut Vec<HierarchicalReference>,
) -> Result<bool, ResolutionError> {
    let Some((start, found)) = follow(hierarchy, module, components, Lookup::Signal)?
        .map(|(start, found)| relative(hierarchy, module, start, found))
    else {
        return Ok(false);
    };
    found.check_program_access(hierarchy, module, components)?;
    let written = found.written(components);
    if references
        .iter()
        .any(|reference| reference.signal.paths.contains(&written))
    {
        return Ok(false);
    }
    // A named constant is read as its value, which no signal holds (23.6).
    if let Some(constant) = found.constant {
        references.push(HierarchicalReference {
            signal: sv::ast::HierarchicalSignal {
                paths: vec![written.clone()],
                name: written,
                r#type: found.r#type,
                is_net: false,
                local: false,
                interface_instance: None,
                aliased: None,
                constant: Some(constant),
            },
            start,
            path: found.path,
            targets: Vec::new(),
        });
        return Ok(true);
    }
    // A name that starts at the module's own name and names no instance
    // denotes the module's own signal (IEEE 1800-2023 23.8).
    if found.levels == 0 && found.path.is_empty() && start == HierarchicalStart::Ancestor(0) {
        references.push(HierarchicalReference {
            signal: sv::ast::HierarchicalSignal {
                paths: vec![written],
                name: found.target,
                r#type: found.r#type,
                is_net: found.is_net,
                local: true,
                interface_instance: None,
                aliased: None,
                constant: None,
            },
            start,
            path: Vec::new(),
            targets: Vec::new(),
        });
        return Ok(true);
    }
    // When the specialization is shared, Top.u.clk can denote the local
    // clk in u and another instance's clk in v. Keep the binding relative
    // to each instance, but check clock uses in both (16.14.6).
    let may_be_local = found.modules.contains(&module)
        && match start {
            HierarchicalStart::Root => true,
            HierarchicalStart::Ancestor(levels) => levels == found.path.len(),
        };
    if let Some(reference) = references.iter_mut().find(|reference| {
        reference.signal.interface_instance.is_none()
            && reference.denotes(hierarchy, module, start, &found)
    }) {
        reference.signal.paths.push(written);
        return Ok(true);
    }
    references.push(HierarchicalReference {
        signal: sv::ast::HierarchicalSignal {
            paths: vec![written.clone()],
            name: written,
            r#type: found.r#type,
            is_net: found.is_net,
            local: false,
            interface_instance: None,
            aliased: may_be_local.then(|| found.target.clone()),
            constant: None,
        },
        start,
        path: found.path,
        targets: found
            .modules
            .into_iter()
            .map(|module| (module, found.target.clone()))
            .collect(),
    });
    Ok(true)
}

pub(super) enum InterfaceCall {
    Local(String),
    Sibling(Vec<String>),
}

/// A generated block and a sibling instance can introduce the same
/// spelling. Search them together, starting in the innermost block.
/// A nearer instance without the requested subroutine still permits
/// an outer match (IEEE 1800-2023 23.8 b).
pub(super) fn interface_call(
    hierarchy: &Hierarchy<'_>,
    module: ModuleId,
    scope: &sv::InterfaceBodyScope,
    components: &[String],
) -> Result<Option<InterfaceCall>, sv::AnalyzerError> {
    let parent = &hierarchy.elaborated[&module];
    let generated = &parent.generated_parameters;
    let found = generated
        .find_enclosing_call(&scope.handle, components, |path, local| {
            if let Some(name) = local {
                return Some(Ok(InterfaceCall::Local(name.to_owned())));
            }
            if !starts_at_instance(parent, path)
                && generated
                    .call_port_from(path, path.len() - components.len())
                    .is_none()
            {
                return None;
            }
            hierarchy
                .walk(
                    module,
                    path,
                    0,
                    Lookup::Subroutine,
                    path.len() - components.len(),
                )
                .map(|found| found.map(|_| InterfaceCall::Sibling(path.to_vec())))
                .transpose()
        })
        .transpose()?;
    Ok(found.or_else(|| {
        generated
            .subroutine(components)
            .map(|name| InterfaceCall::Local(name.to_owned()))
    }))
}

/// Add the reference of hierarchical name `components` of the body of
/// interface instance `scope` of `module` to `references` (IEEE 1800-2023
/// 23.8): the body does not declare it, so it is searched for in the scope
/// that instantiates the instance, the generate blocks that hold it
/// innermost first and then the module, and upward from the module as a
/// name of the module is; a name that starts at `$root` as from any scope
/// (23.3.1). Whether the name denotes a signal not referenced yet.
pub(super) fn resolve_interface_name(
    hierarchy: &Hierarchy<'_>,
    module: ModuleId,
    scope: &sv::InterfaceBodyScope,
    components: &[String],
    references: &mut Vec<HierarchicalReference>,
) -> Result<bool, sv::AnalyzerError> {
    // The generate blocks that hold the instance, outermost first: `g[1].u`
    // is instance `u` of block `g[1]`.
    let blocks = &scope.blocks;
    let resolved = if components[0] == "$root" {
        // A name that starts at `$root` denotes the same object from every
        // scope.
        root_name(hierarchy, components, Lookup::Signal)?
    } else {
        let mut resolved = None;
        for depth in (0..=blocks.len()).rev() {
            let mut name = blocks[..depth].to_vec();
            name.extend(components.iter().cloned());
            if let Some(found) = hierarchy.downward(module, &name, Lookup::Signal)? {
                // The components of the blocks precede those of the name.
                resolved = Some((
                    HierarchicalStart::Ancestor(0),
                    Found {
                        length: found.length.saturating_sub(depth),
                        ..found
                    },
                ));
                break;
            }
        }
        match resolved {
            Some(resolved) => Some(resolved),
            None => hierarchy
                .upward(module, components, &mut HashMap::default(), Lookup::Signal)
                .map_err(|error| match error {
                    ResolutionError::Invalid(error) => error,
                    ResolutionError::Specialize { child: id, .. } => sv::AnalyzerError::Unsupported(format!(
                        "upward hierarchical reference `{}` that denotes different objects in instances of module `{}`",
                        components.join("."), hierarchy.authored_name(id)
                    )),
                })?
                .map(|found| {
                    let start = if found.rooted {
                        HierarchicalStart::Root
                    } else {
                        HierarchicalStart::Ancestor(found.levels)
                    };
                    (start, found)
                }),
        }
    };
    let Some((start, found)) =
        resolved.map(|(start, found)| relative(hierarchy, module, start, found))
    else {
        return Ok(false);
    };
    found.check_program_access(hierarchy, module, components)?;
    // The components that name the signal; the rest select in it.
    let named = found.named(components);
    let written = named.join(".");
    let body = |reference: &&mut HierarchicalReference| {
        reference.signal.interface_instance.as_deref() == Some(scope.handle.as_str())
    };
    if references
        .iter_mut()
        .filter(body)
        .any(|reference| reference.signal.paths.contains(&written))
    {
        return Ok(false);
    }
    let own = found.levels == 0 && found.path.is_empty() && start == HierarchicalStart::Ancestor(0);
    // Another spelling of an object a name of the body already denotes,
    // such as `Top.sig` and `$root.Top.sig`, is another name of the same
    // signal: one object, written by each process once.
    if let Some(reference) = references.iter_mut().filter(body).find(|reference| {
        if own {
            reference.signal.aliased.as_ref() == Some(&found.target)
        } else {
            reference.denotes(hierarchy, module, start, &found)
        }
    }) {
        reference.signal.paths.push(written);
        return Ok(true);
    }
    // The body names every object of the scope by its placeholder, apart
    // from its own members.
    let name = sv::ast::virtual_interfaces::upward_signal(&scope.interface, &scope.handle, &named);
    // The module's own signal, which the body reads as the module does.
    if own {
        references.push(HierarchicalReference {
            signal: sv::ast::HierarchicalSignal {
                paths: vec![written],
                name,
                r#type: found.r#type,
                is_net: found.is_net,
                local: true,
                interface_instance: Some(scope.handle.clone()),
                aliased: Some(found.target),
                constant: None,
            },
            start,
            path: Vec::new(),
            targets: Vec::new(),
        });
        return Ok(true);
    }
    references.push(HierarchicalReference {
        signal: sv::ast::HierarchicalSignal {
            paths: vec![written],
            name,
            r#type: found.r#type,
            is_net: found.is_net,
            local: false,
            interface_instance: Some(scope.handle.clone()),
            aliased: None,
            constant: None,
        },
        start,
        path: found.path,
        targets: found
            .modules
            .into_iter()
            .map(|module| (module, found.target.clone()))
            .collect(),
    });
    Ok(true)
}

/// Add the call of the hierarchical name `components` of `module` to
/// `calls`. Whether the name calls a subroutine not called yet.
fn resolve_call(
    hierarchy: &Hierarchy<'_>,
    module: ModuleId,
    components: &[String],
    enclosing: usize,
    calls: &mut Vec<HierarchicalCall>,
) -> Result<bool, ResolutionError> {
    let target = if enclosing == 0 {
        follow(hierarchy, module, components, Lookup::Subroutine)?
    } else {
        hierarchy
            .walk(module, components, 0, Lookup::Subroutine, enclosing)?
            .map(|found| (HierarchicalStart::Ancestor(0), found))
    };
    let Some((mut start, mut found)) = target else {
        return Ok(false);
    };
    if !hierarchy.follow_port(&mut start, &mut found)? {
        return Ok(false);
    }
    found.check_program_access(hierarchy, module, components)?;
    let written = components.join(".");
    if calls.iter().any(|call| call.written == written) {
        return Ok(false);
    }
    calls.push(HierarchicalCall {
        local: hierarchy.calls_self(module, start, &found)?,
        written,
        start,
        path: found.path,
        receiver: found.receiver,
        targets: found
            .modules
            .into_iter()
            .map(|module| (module, found.target.clone()))
            .collect(),
    });
    Ok(true)
}

/// The object that hierarchical name `components` of a task or function of
/// interface instance `scope` of `module` denotes, called through a virtual
/// interface: the one the body of the instance would name (IEEE 1800-2023
/// 23.8), from the instance's parent.
pub(super) struct OutwardObject {
    pub(super) r#type: sv::ast::Type,
    pub(super) is_net: bool,
    start: HierarchicalStart,
    path: Vec<(String, usize)>,
    /// The specializations that hold it, and its name in each.
    pub(super) targets: Vec<(ModuleId, String)>,
}

impl OutwardObject {
    /// A module class method may be called from another instance. Resolve
    /// its hierarchical operands relative to the instance owning the object.
    pub(super) fn from_reference(reference: &HierarchicalReference) -> Self {
        Self {
            r#type: reference.signal.r#type.clone(),
            is_net: reference.signal.is_net,
            start: reference.start,
            path: reference.path.clone(),
            targets: reference.targets.clone(),
        }
    }

    /// The path from the top instance of the instance that holds the object,
    /// for the instance of `module` at `instance`.
    pub(super) fn rooted(&self, instance: &[(String, usize)]) -> Option<Vec<(String, usize)>> {
        let mut rooted = match self.start {
            HierarchicalStart::Root => Vec::new(),
            HierarchicalStart::Ancestor(levels) => {
                instance[..instance.len().checked_sub(levels)?].to_vec()
            }
        };
        rooted.extend(self.path.iter().cloned());
        Some(rooted)
    }
}

/// The [`OutwardObject`] of name `components` of interface instance `scope`
/// of `module`, if the hierarchy has one.
pub(super) fn outward_object(
    hierarchy: &Hierarchy<'_>,
    module: ModuleId,
    scope: &sv::InterfaceBodyScope,
    components: &[String],
) -> Result<Option<OutwardObject>, sv::AnalyzerError> {
    let mut found = Vec::new();
    if !resolve_interface_name(hierarchy, module, scope, components, &mut found)? {
        return Ok(None);
    }
    let Some(reference) = found.pop() else {
        return Ok(None);
    };
    let signal = reference.signal;
    Ok(Some(match signal.aliased {
        // The parent's own signal.
        Some(own) => OutwardObject {
            r#type: signal.r#type,
            is_net: signal.is_net,
            start: HierarchicalStart::Ancestor(0),
            path: Vec::new(),
            targets: vec![(module, own)],
        },
        None => OutwardObject {
            r#type: signal.r#type,
            is_net: signal.is_net,
            start: reference.start,
            path: reference.path,
            targets: reference.targets,
        },
    }))
}

/// The bindings of the local signals of `references` in `lowered`.
pub(super) fn bindings(
    references: &[HierarchicalReference],
    lowered: &LoweredSvModule,
    lowered_modules: &HashMap<ModuleId, LoweredSvModule>,
) -> Result<HashMap<SourceVarId, HierarchicalBinding>, sv::AnalyzerError> {
    let mut bindings = signal_bindings(references, lowered, lowered_modules)?;
    // Read the strength of a hierarchical net at the very same
    // instance as its value. Only observed nets have a sample.
    for reference in references {
        if reference.signal.local || !reference.signal.is_net {
            continue;
        }
        let name = strength_format::sample(&reference.signal.name);
        let Some(&id) = lowered.signal_names.get(&name) else {
            continue;
        };
        let targets = reference
            .targets
            .iter()
            .map(|(module, target)| {
                (
                    *module,
                    lowered_modules[module].signal_names[&strength_format::sample(target)],
                )
            })
            .collect();
        bindings.insert(
            id,
            HierarchicalBinding {
                start: reference.start,
                path: reference.path.clone(),
                targets,
            },
        );
    }
    // The controls of a force through a hierarchical name denote the
    // controls of the target in its own module (IEEE 1800-2023 10.6.2). A
    // target that no procedure of its module holds has no hold, and the
    // forcing module's hold stays its own.
    for signal in lowered.source.signals() {
        let (Some(control), Some(_)) = (signal.force_control(), signal.hierarchical()) else {
            continue;
        };
        let Some(reference) = references
            .iter()
            .find(|reference| reference.signal.name == control.target)
        else {
            continue;
        };
        let targets: Option<Vec<_>> = reference
            .targets
            .iter()
            .map(|(module, target)| {
                let name = sv::ir::force_control_name(&control.role, target);
                Some((*module, *lowered_modules[module].signal_names.get(&name)?))
            })
            .collect();
        let Some(targets) = targets else {
            if control.role == sv::ir::ForceRole::Hold {
                continue;
            }
            return Err(sv::AnalyzerError::Unsupported(format!(
                "force of `{}` through a hierarchical name",
                reference.signal.name
            )));
        };
        bindings.insert(
            lowered.signal_names[signal.name()],
            HierarchicalBinding {
                start: reference.start,
                path: reference.path.clone(),
                targets,
            },
        );
    }
    Ok(bindings)
}

fn signal_bindings(
    references: &[HierarchicalReference],
    lowered: &LoweredSvModule,
    lowered_modules: &HashMap<ModuleId, LoweredSvModule>,
) -> Result<HashMap<SourceVarId, HierarchicalBinding>, sv::AnalyzerError> {
    references
        .iter()
        .filter(|reference| !reference.signal.local && reference.signal.constant.is_none())
        .map(|reference| {
            let var_id = lowered.signal_names[&reference.signal.name];
            let targets = reference
                .targets
                .iter()
                .map(|(module, target)| {
                    let var_id = lowered_modules[module]
                        .signal_names
                        .get(target)
                        .copied()
                        .ok_or_else(|| {
                            sv::AnalyzerError::Unsupported(format!(
                                "hierarchical reference `{}`",
                                reference.signal.name
                            ))
                        })?;
                    Ok((*module, var_id))
                })
                .collect::<Result<_, sv::AnalyzerError>>()?;
            Ok((
                var_id,
                HierarchicalBinding {
                    start: reference.start,
                    path: reference.path.clone(),
                    targets,
                },
            ))
        })
        .collect()
}

/// How processes of other modules write a signal through hierarchical names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ForeignWrites {
    /// The number of module specializations whose processes that run
    /// repeatedly (all but `initial` ones) write the signal.
    pub repeating: usize,
    /// A one-shot writer can suspend or publish after the initial
    /// Active region. Repeating writers are counted separately.
    pub deferred: bool,
    /// Overlapping foreign repeating writers for whole-variable validation of
    /// hierarchical and virtual-interface drivers.
    pub overlapping_repeating: usize,
    /// Whether an `always_ff` process writes it.
    pub always_ff: bool,
    /// Whether a process that is the only writer of what it writes does: an
    /// `always_ff`, or a combinational process. A plain `always` that writes
    /// through a hierarchical name runs as a process (see
    /// `runs_as_process`), whose writes store into the variable as they
    /// execute.
    pub exclusive: bool,
    /// Whether a continuous assignment or a combinational process drives
    /// it, which excludes every other writer.
    pub combinational: bool,
    /// Whether any foreign write range overlaps a local driver of the signal.
    pub overlapping: bool,
    /// Whether a non-exclusive foreign writer (`always` / `initial`) overlaps
    /// a local driver of the signal.
    pub overlapping_non_exclusive: bool,
}

// A plain module initializer can fill an unpacked memory through a
// hierarchical reference without making its clocked port a second
// timed process. Require the entire initializer to finish its blocking
// stores in the initial Active region. A subroutine can hide a delayed
// or nonblocking write even when the call itself does not suspend.
fn immediate_initializer(process: &sv::ir::InitialProcess) -> bool {
    use sv::ir::{Callee, Stmt, SystemTask};
    if process.is_scheduled_edge()
        || process.runs_assertion_actions()
        || process.deadline().is_some()
        || !matches!(
            process.kind(),
            celox_design::ProcessKind::Regular | celox_design::ProcessKind::Initializer
        )
    {
        return false;
    }
    let mut calls = Vec::new();
    for statement in process.body() {
        let mut immediate = true;
        statement.walk(&mut |s| {
            immediate &= matches!(
                s,
                Stmt::Assign {
                    nonblocking: false,
                    ..
                } | Stmt::AssignConcat {
                    nonblocking: false,
                    ..
                } | Stmt::If { .. }
                    | Stmt::Case { .. }
                    | Stmt::Loop { .. }
                    | Stmt::Block { .. }
                    | Stmt::Local { .. }
                    | Stmt::Break
                    | Stmt::Continue
                    | Stmt::SystemTask {
                        task: SystemTask::Display(_)
                            | SystemTask::Write(_)
                            | SystemTask::Readmem(_)
                            | SystemTask::Sreadmem(_),
                        assertion: None,
                        ..
                    }
            );
            super::procedural::stmt_calls(s, &mut calls);
        });
        if !immediate {
            return false;
        }
    }
    calls
        .iter()
        .all(|(callee, _)| matches!(callee, Callee::System(_)))
}

/// Add the signals that the hierarchical names of `module` (`module_id`),
/// which denote `references`, write to `writes`, by specialization and local
/// name.
pub(super) fn collect_foreign_writes(
    module: &sv::ir::Module,
    references: &[HierarchicalReference],
    writes: &mut HashMap<ModuleId, HashMap<String, ForeignWrites>>,
) {
    if references.is_empty() {
        return;
    }
    let mut once = HashSet::default();
    let mut deferred = HashSet::default();
    let mut repeatedly = HashSet::default();
    let mut always_ff = HashSet::default();
    let mut combinational = HashSet::default();
    let mut exclusive = HashSet::default();
    for process in module.initial_processes() {
        // Specialized always procedures retain their single-writer
        // restrictions even when lowered as processes (9.2.2).
        let written = if !process.repeats() {
            if module.is_program() || !immediate_initializer(process) {
                &mut deferred
            } else {
                &mut once
            }
        } else if super::scheduled_comb(process) {
            &mut combinational
        } else if process
            .site()
            .is_some_and(|site| site.construct == "always_ff")
        {
            &mut always_ff
        } else {
            &mut repeatedly
        };
        super::procedural::written_names_with_calls(module, process.body(), written);
    }
    for process in module.comb_processes() {
        super::procedural::written_names_with_calls(module, process.body(), &mut combinational);
    }
    exclusive.extend(combinational.iter().cloned());
    for process in module.ff_processes() {
        let written = if process.is_always_ff() {
            &mut always_ff
        } else {
            &mut repeatedly
        };
        super::procedural::written_names_with_calls(module, process.body(), written);
    }
    for reference in references {
        let name = &reference.signal.name;
        let by_always_ff = always_ff.contains(name);
        let by_exclusive = by_always_ff || exclusive.contains(name);
        let repeating = by_exclusive || repeatedly.contains(name);
        if !repeating && !once.contains(name) && !deferred.contains(name) {
            continue;
        }
        for (target_module, target) in &reference.targets {
            let entry = writes
                .entry(*target_module)
                .or_default()
                .entry(target.clone())
                .or_default();
            entry.deferred |= deferred.contains(name);
            entry.repeating += usize::from(repeating);
            entry.overlapping_repeating += usize::from(repeating);
            entry.always_ff |= by_always_ff;
            entry.exclusive |= by_exclusive;
            entry.combinational |= combinational.contains(name);
            entry.overlapping = true;
            entry.overlapping_non_exclusive |= !by_exclusive;
        }
    }
}

/// [`collect_foreign_writes`] for `references` to the members of the
/// interface instances that virtual interfaces of `module` may denote: each
/// instance of a specialization may denote the same instances, so the
/// specialization counts once for each signal it writes.
pub(super) fn collect_virtual_writes(
    module: &sv::ir::Module,
    references: &[HierarchicalReference],
    writes: &mut HashMap<ModuleId, HashMap<String, ForeignWrites>>,
) {
    let mut own = HashMap::default();
    collect_foreign_writes(module, references, &mut own);
    for (target_module, targets) in own {
        for (target, foreign) in targets {
            let entry = writes
                .entry(target_module)
                .or_default()
                .entry(target)
                .or_default();
            // Virtual dispatch may select this target at run time.
            entry.deferred = true;
            entry.repeating += foreign.repeating.min(1);
            entry.overlapping_repeating += foreign.overlapping_repeating.min(1);
            entry.always_ff |= foreign.always_ff;
            entry.exclusive |= foreign.exclusive;
            entry.combinational |= foreign.combinational;
            entry.overlapping |= foreign.overlapping;
            entry.overlapping_non_exclusive |= foreign.overlapping_non_exclusive;
        }
    }
}

/// Generated paths include the whitespace that terminates each escaped
/// identifier. A literal \a[1] ends after the bracket, unlike \a [1].
fn instance_spelling(components: &[String]) -> String {
    let mut name = String::new();
    for component in components {
        if !name.is_empty() {
            name.push('.');
        }
        name.push_str(component);
        if component.starts_with('\\') && !component.contains(' ') {
            name.push(' ');
        }
    }
    name
}

/// Whether leading components of a name name an instance of the module.
fn starts_at_instance(module: &ElaboratedModule, components: &[String]) -> bool {
    (1..components.len())
        .any(|end| find_instance(module, &instance_spelling(&components[..end])).is_some())
}

/// Whether `name` is declared in the module, other than as an instance, so
/// that a dotted name starting with it is not an upward reference.
fn declares(module: &ElaboratedModule, name: &str) -> bool {
    let scoped = |candidate: &str| {
        candidate == name
            || candidate
                .strip_prefix(name)
                .is_some_and(|rest| rest.starts_with(['.', '[', '$']))
    };
    module.signals.iter().any(|(signal, _, _)| scoped(signal))
        || module.generated_parameters.declares(name)
        || module.interface_scopes.iter().any(|scope| {
            scoped(scope)
                || name
                    .strip_prefix(scope.as_str())
                    .is_some_and(|rest| rest.starts_with('['))
        })
        || module
            .instances
            .iter()
            .any(|instance| instance.instance_name.starts_with(&format!("{name}.")))
}

/// Hierarchical array indices follow listing order, including nonzero bounds.
fn instance_segments(
    module: &ElaboratedModule,
) -> impl Iterator<Item = ((&str, usize), &LoweredSvInstance)> {
    module.instances().iter().map(|instance| {
        let index = instance.element_index().unwrap_or(0);
        ((instance.instance_name.as_str(), index), instance)
    })
}

/// The instance path segment and instance of the element named `name`.
fn find_instance<'a>(
    module: &'a ElaboratedModule,
    name: &str,
) -> Option<((String, usize), &'a LoweredSvInstance)> {
    for ((_, index), instance) in instance_segments(module) {
        let Some(suffix) = name.strip_prefix(instance.instance_name.as_str()) else {
            continue;
        };
        // A top-level escaped identifier is stored without its whitespace
        // terminator. A call keeps that boundary before an array index.
        let suffix = if instance.instance_name.starts_with('\\') {
            suffix.strip_prefix(' ').unwrap_or(suffix)
        } else {
            suffix
        };
        let matches = if instance.element_index().is_some() {
            suffix == format!("[{index}]")
        } else {
            suffix.is_empty()
        };
        if matches {
            return Some(((instance.instance_name.clone(), index), instance));
        }
    }
    None
}

/// The selected specialization's constant value and declared type. Integral
/// values use their packed coordinates and floating-point values carry the
/// IEEE representation used by the corresponding bit conversion function.
fn constant(
    module: &ElaboratedModule,
    name: &[String],
    enclosing: Option<&sv::ast::EnclosingScope>,
) -> Result<Option<(String, sv::ast::Type)>, sv::AnalyzerError> {
    if let Some(scope) = enclosing {
        return match scope.interface_signal(&name.join(".")) {
            Some(bound) => parameter_value(module, bound, module.interface_parameters.get(bound)),
            None => Ok(None),
        };
    }
    let [name] = name else {
        if !module.interface_parameters.is_empty()
            && let Some(bound) = module
                .generated_parameters
                .interface_parameters()
                .get(&name.join("."))
        {
            return parameter_value(module, bound, module.interface_parameters.get(bound));
        }
        if let Some(floating) = module.generated_parameters.floating_parameter(name) {
            return Ok(Some(floating.bits_and_type()));
        }
        let Some(parameter) = module.generated_parameters.parameter(name) else {
            return Ok(None);
        };
        let literal = &parameter.literal;
        let layout = &parameter.layout;
        let Some((width, signed)) = sv::typecheck::integral_literal_type_metadata(literal) else {
            return Ok(None);
        };
        return Ok(typed_literal(None, Some(literal), width, signed, layout));
    };
    if let Some((literal, ty)) = module.enum_literals.get(name) {
        return Ok(Some((literal.clone(), (**ty).clone())));
    }
    parameter_value(module, name, module.parameters.get(name))
}

fn parameter_value(
    module: &ElaboratedModule,
    name: &str,
    value: Option<&ParameterValue>,
) -> Result<Option<(String, sv::ast::Type)>, sv::AnalyzerError> {
    let Some(value) = value else {
        return Ok(None);
    };
    if let Some(floating) = value.floating {
        return Ok(Some(floating.bits_and_type()));
    }
    let layout = value.packed.as_ref().ok_or_else(|| {
        sv::AnalyzerError::Unsupported(format!(
            "unresolved packed dimensions of hierarchical parameter `{name}`"
        ))
    })?;
    let Some(&(width, signed)) = module.parameter_types.get(name) else {
        return Ok(None);
    };
    Ok(typed_literal(
        module.constants.get(name).copied(),
        value.literal.as_deref(),
        width,
        signed,
        layout,
    ))
}

/// The literal of the value of parameter `name` of `width` bits, of its
/// signedness, and its type.
fn typed_literal(
    value: Option<i128>,
    literal: Option<&str>,
    width: usize,
    signed: bool,
    layout: &sv::ir::PackedParameterLayout,
) -> Option<(String, sv::ast::Type)> {
    let literal = match literal {
        Some(text) => {
            let digits = text.strip_prefix(&format!("{width}'"))?;
            let digits = digits.strip_prefix(['s', 'S']).unwrap_or(digits);
            let signing = if signed { "s" } else { "" };
            format!("{width}'{signing}{digits}")
        }
        None => sv::typecheck::format_typed_parameter_literal(value?, width, signed),
    };
    Some((literal, layout.value_type(width, signed)))
}

/// `name` without the constant index `[n]` that ends it, as the name scan
/// spells an element of an array that a member select follows.
/// Drop the whitespace before the index of an escaped name in both
/// signal lookup and the path bound for member selection.
fn without_index(name: &str) -> Option<&str> {
    let (name, index) = name.strip_suffix(']')?.rsplit_once('[')?;
    (!index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit())).then(|| name.trim_end())
}

/// The local name, type and net kind of signal `name` of a module.
fn find_signal<'a>(
    module: &'a ElaboratedModule,
    analyzed: &AnalyzedSvModule,
    name: &str,
) -> Option<(String, &'a sv::ir::Type, bool)> {
    let flat = analyzed
        .interface_member_paths
        .iter()
        .find(|(_, path)| path.segments.join(".") == name)
        .map_or(name, |(flat, _)| flat.as_str());
    let signal = |flat: &str| {
        module
            .signals
            .iter()
            .find(|(candidate, _, _)| candidate == flat)
            .map(|(candidate, r#type, is_net)| (candidate.clone(), r#type, *is_net))
    };
    signal(flat).or_else(|| {
        // A member or a port of an interface instance of the module is the
        // signal `instance$member` of the module.
        module.interface_scopes.iter().find_map(|scope| {
            let member = name.strip_prefix(scope.as_str())?.strip_prefix('.')?;
            signal(&format!("{scope}${member}"))
        })
    })
}

/// `r#type` with the bounds it has in its specialization.
fn resolved_type(module: &ElaboratedModule, r#type: &sv::ir::Type) -> Option<sv::ast::Type> {
    // An associative or dynamic array or a queue is denoted by its handle;
    // the name has the container type of the declaration.
    if let Some(container) = r#type.container() {
        return container.with_resolved_container_bounds(&|expr| {
            sv::typecheck::eval_const_expr_with_types(
                expr,
                &module.constants,
                &module.parameter_types,
            )
        });
    }
    let kind = match r#type.kind() {
        sv::ir::TypeKind::Bit => sv::ast::TypeKind::Bit,
        sv::ir::TypeKind::Logic => sv::ast::TypeKind::Logic,
        sv::ir::TypeKind::Reg => sv::ast::TypeKind::Reg,
        sv::ir::TypeKind::Implicit => sv::ast::TypeKind::Implicit,
        sv::ir::TypeKind::String => sv::ast::TypeKind::String,
        sv::ir::TypeKind::Real => sv::ast::TypeKind::Real,
        sv::ir::TypeKind::Shortreal => sv::ast::TypeKind::Shortreal,
        sv::ir::TypeKind::Event => sv::ast::TypeKind::Event,
        _ => return None,
    };
    let eval = |expr| {
        sv::typecheck::eval_const_expr_with_types(expr, &module.constants, &module.parameter_types)
    };
    let packed = r#type
        .packed_ranges()
        .iter()
        .map(|range| Some((eval(range.left())?, eval(range.right())?)))
        .collect::<Option<Vec<_>>>()?;
    let unpacked = r#type
        .unpacked_ranges()
        .iter()
        .map(|range| unpacked_range_bounds(range, &module.constants, &module.parameter_types))
        .collect::<Option<Vec<_>>>()?;
    let resolved = sv::ast::Type::resolved(
        kind,
        r#type.is_signed(),
        r#type.signed_element_depth(),
        &packed,
        &unpacked,
    )
    .with_chandle(r#type.is_chandle());
    // The members of a packed structure, which the name selects.
    let resolved = match r#type.packed_structure() {
        Some(structure) => resolved.with_members_of(structure),
        None => resolved,
    };
    // The named values of an enumeration, which `%p` and the enumeration
    // methods show.
    Some(match r#type.enumeration() {
        Some(enumeration) => resolved.with_enumeration_of(enumeration),
        None => resolved,
    })
}
