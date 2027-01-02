//! Analyzer IR produced after SystemVerilog semantic analysis.

use crate::{ast, symbol::ModuleId, typecheck};
use std::sync::Arc;

pub(crate) mod flat;
mod overrides;
mod record_array;
pub use crate::ast::module_overrides::MODULE_HANDLE;
pub use celox_sv_syntax::UnconnectedDrive;
pub use overrides::{ExportedOverride, ModuleClasses, ModuleMethods, OverrideArm, merge_overrides};
pub use record_array::RecordArray;

/// What expanding the instances of an elaborated design repeats analyzed
/// accesses for (see [`Module::expand_instances`]).
pub struct InstanceExpansion<'a> {
    /// The ids of the instances of each interface, and of each module
    /// specialization whose classes' overrides read its items, in id order.
    ids: &'a crate::HashMap<crate::ast::virtual_interfaces::DefinitionId, Vec<u32>>,
    /// The overrides of the module classes of the design.
    overrides: &'a [ExportedOverride],
}

impl<'a> InstanceExpansion<'a> {
    /// The expansion for the instances `ids` of a design whose module
    /// classes export `overrides` (see [`merge_overrides`]): every module
    /// expanded with it calls those overrides through its dispatchers.
    pub fn new(
        ids: &'a crate::HashMap<crate::ast::virtual_interfaces::DefinitionId, Vec<u32>>,
        overrides: &'a [ExportedOverride],
    ) -> Self {
        Self { ids, overrides }
    }
}

pub use crate::ast::warnings::AnalyzerWarning;

/// Severity of an IEEE 1800-2023 §20.11 elaboration system task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ElaborationSeverity {
    Fatal,
    Error,
    Warning,
    Info,
}

impl ElaborationSeverity {
    pub fn task_name(self) -> &'static str {
        match self {
            Self::Fatal => "$fatal",
            Self::Error => "$error",
            Self::Warning => "$warning",
            Self::Info => "$info",
        }
    }

    pub fn is_error(self) -> bool {
        matches!(self, Self::Fatal | Self::Error)
    }
}

/// Segment of an evaluated IEEE 1800-2023 §20.11 elaboration message.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ElaborationTextPart {
    Literal(String),
    /// `%m` / `%M`: resolves to the full hierarchical scope path once the
    /// concrete instance path is known.
    ScopeName,
}

/// An evaluated IEEE 1800-2023 §20.11 elaboration system task diagnostic.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ElaborationDiagnostic {
    pub severity: ElaborationSeverity,
    /// `finish_number` (`0`, `1`, or `2`) for `$fatal`; `None` for other tasks.
    pub finish_number: Option<u8>,
    pub parts: Vec<ElaborationTextPart>,
    /// Generate / interface / checker scope path relative to the owning module
    /// specialization (empty at module root).
    pub scope: String,
    /// Owning module name (replaced by concrete hierarchical path when bound).
    pub module: String,
    /// Source span of the elaboration system task call.
    pub site: Option<SourceSpan>,
}

impl ElaborationDiagnostic {
    /// Full hierarchical scope path for `%m` and instance identity.
    pub fn full_scope(&self, instance_path: Option<&str>) -> String {
        let base = instance_path.unwrap_or(&self.module);
        match (base.is_empty(), self.scope.is_empty()) {
            (true, true) => String::new(),
            (false, true) => base.to_string(),
            (true, false) => self.scope.clone(),
            (false, false) => format!("{base}.{}", self.scope),
        }
    }

    /// Render the formatted message text, resolving `%m` against `instance_path`
    /// (or `self.module` when standalone).
    pub fn render(&self, instance_path: Option<&str>) -> String {
        let mut out = String::new();
        let mut scope_text: Option<String> = None;
        for part in &self.parts {
            match part {
                ElaborationTextPart::Literal(text) => out.push_str(text),
                ElaborationTextPart::ScopeName => {
                    let scope = scope_text.get_or_insert_with(|| self.full_scope(instance_path));
                    out.push_str(scope);
                }
            }
        }
        out
    }

    /// Bind this diagnostic to concrete hierarchical instance `instance_path`,
    /// materializing any `%m` placeholders.
    pub fn bind_instance_path(&mut self, instance_path: &str) {
        let full = self.full_scope(Some(instance_path));
        if self
            .parts
            .iter()
            .any(|part| matches!(part, ElaborationTextPart::ScopeName))
        {
            let rendered = self.render(Some(instance_path));
            self.parts = vec![ElaborationTextPart::Literal(rendered)];
        }
        self.module = full;
        self.scope.clear();
    }

    /// Return a copy bound to concrete hierarchical instance `instance_path`.
    pub fn with_instance_path(&self, instance_path: &str) -> Self {
        let mut copy = self.clone();
        copy.bind_instance_path(instance_path);
        copy
    }
}

/// The variable that the checks of the tags a written place's selection
/// crosses read the place's value as: a system function output that is a
/// class property or container element comes with checks over it, which
/// its write applies to the value at the place it captured.
pub const PLACE_VALUE: &str = "$object_value";
/// Bound operands of the predicate in a tagged union comparison.
pub const TAGGED_OPERANDS: [&str; 2] = ["%tagged_left", "%tagged_right"];
/// A value sampled once before testing its tag and reading its payload.
pub const TAGGED_VALUE: &str = "%tagged_value";
pub use crate::procedural::{
    CaseKind, CaseLabel, EventEdge, LoopKind, ParamDirection, ProcessSite, SourceSpan, StmtBase,
    SystemTaskArg,
};
pub use crate::system_functions::{
    AccessCheck, AggregatePattern, ArrayQuery, BitStreamSize, Callee, ChangeKey, ContainerConcat,
    ContainerKind, ContainerLayout, ContainerOp, CoverageOp, CoverageQuery, HandleProperty,
    Locator, LocatorKey, LocatorMethod, LocatorSource, MemoryDumpKind, MemoryFormat, ObjectField,
    ObjectOp, Radix, Record, RecordDefault, Severity, Stream, StreamArg, StreamField, StreamItem,
    StreamOp, StreamPack, StreamRange, StreamSize, StringOp, SystemFunction, SystemTask, VcdTask,
};
pub use celox_design::{ConditionalElement, ConditionalLayout};

/// A procedural statement of the analyzed IR.
pub type Stmt = StmtBase<Expr, LValue>;
pub type CaseItem = crate::procedural::CaseItemBase<Expr, LValue>;
pub type EventItem = crate::procedural::EventItemBase<Expr>;
pub type LocalVariable = crate::procedural::LocalVariableBase<Type>;
pub type Subroutine = crate::procedural::SubroutineBase<Expr, LValue, Type>;
pub type SubroutineParam = crate::procedural::SubroutineParamBase<Expr, Type>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ir {
    modules: Vec<Module>,
    warnings: Vec<AnalyzerWarning>,
}

impl Ir {
    // The only exported type references of these modules are their
    // ports, signals, locals and the pattern targets of the ports.
    pub(crate) fn structural(&self) -> bool {
        self.modules.iter().all(|module| {
            module
                .ports
                .iter()
                .map(|p| &p.r#type)
                .chain(module.signals.iter().map(|s| &s.r#type))
                .chain(module.locals.iter().map(|v| &v.r#type))
                .all(|ty| {
                    ty.structure.is_none()
                        && ty.packed_structure.is_none()
                        && ty.container.is_none()
                        && ty.enumeration.is_none()
                        && ty.class.is_none()
                        && !ty.chandle
                })
                && module.subroutines.is_empty()
                && module.declaration_subroutines.is_empty()
                && module.dpi_imports.is_empty()
                && module.enum_literals.is_empty()
                && module.interface_handles.is_empty()
                && module.home_handles.is_empty()
                && module.exported_overrides.is_empty()
                && module.instances.iter().all(|i| {
                    i.defparams.is_none()
                        && i.parameter_overrides
                            .iter()
                            .all(|p| p.bound_type.is_none() && p.bound_pattern.is_none())
                        && i.port_connections
                            .iter()
                            .all(|p| p.bound_pattern.is_none() && p.union_actual.is_none())
                })
        })
    }

    pub(crate) fn remap_types(
        &mut self,
        translate: impl Fn(crate::ast::semantic_types::TyId) -> crate::ast::semantic_types::TyId,
        mut bind: impl FnMut(&mut crate::ast::Type),
    ) {
        for module in &mut self.modules {
            for port in &mut module.ports {
                if let Some(ty) = &mut port.pattern_target {
                    bind(ty);
                }
            }
            for ty in module
                .ports
                .iter_mut()
                .map(|p| &mut p.r#type)
                .chain(module.signals.iter_mut().map(|s| &mut s.r#type))
                .chain(
                    module
                        .locals
                        .iter_mut()
                        .map(|v| &mut Arc::make_mut(v).r#type),
                )
            {
                ty.semantic = ty.semantic.map(&translate);
            }
        }
    }

    pub(crate) fn new(modules: Vec<Module>) -> Self {
        Self {
            modules,
            warnings: Vec::new(),
        }
    }

    /// Merge warnings from nested analyses, reporting each source call once.
    pub(crate) fn with_warnings(mut self, warnings: Vec<AnalyzerWarning>) -> Self {
        for warning in warnings {
            if !self.warnings.contains(&warning) {
                self.warnings.push(warning);
            }
        }
        self
    }

    pub fn modules(&self) -> &[Module] {
        &self.modules
    }

    /// The module `name`, to supply it what its analysis left to the caller
    /// (see [`Module::import_subroutines`]).
    pub fn module_mut(&mut self, name: &str) -> Option<&mut Module> {
        self.modules.iter_mut().find(|module| module.name == name)
    }

    /// The modules, to lower them from their own bodies.
    /// See [`Module::expand_instances`], for each module.
    pub fn expand_instances(&mut self, expansion: &InstanceExpansion<'_>) {
        for module in &mut self.modules {
            module.expand_instances(expansion);
        }
    }

    pub fn into_modules(self) -> Vec<Module> {
        self.modules
    }

    /// Source diagnostics of the analyzed declarations, including functions
    /// whose bodies disappear during constant elaboration.
    pub fn warnings(&self) -> &[AnalyzerWarning] {
        &self.warnings
    }
}

/// Stop with an internal error if `name`, which a lookup of the variables of
/// module `module` missed, is one of `pruned`, the locals the module does
/// not carry (see [`Module::pruned_local`]): the lowering found a reference
/// the analysis did not.
pub fn check_local_carried(module: &str, pruned: &[String], name: &str) {
    if pruned
        .binary_search_by(|known| known.as_str().cmp(name))
        .is_ok()
    {
        panic!(
            "internal error: the lowering of `{module}` names `{name}`, a local the module does \
             not carry: the analysis found no reference of it in the module's code"
        );
    }
}

/// Stop with an internal error if `name`, which a lookup of the subroutines
/// of module `module` missed, is one of `pruned`, those the module does not
/// carry (see [`Module::pruned`]): the lowering found a call the analysis
/// did not, and inlining or skipping it would change what the call does.
pub fn check_carried(module: &str, pruned: &[String], name: &str) {
    if pruned
        .binary_search_by(|known| known.as_str().cmp(name))
        .is_ok()
    {
        panic!(
            "internal error: the lowering of `{module}` calls `{name}`, which the module does \
             not carry: the analysis found no call of it from the module's processes, \
             initializers and own subroutines"
        );
    }
}

/// Module-scope enumeration members with their sized values and frozen
/// declaration types, shared with the hierarchical name resolver.
pub type EnumLiterals = Arc<crate::HashMap<String, (String, Arc<ast::Type>)>>;

/// Parameters and subroutines of generate blocks and interface instances
/// by qualified name within one specialization (IEEE 1800-2023 25.3, 27.2).
pub type GeneratedParameterLiterals = Arc<GenerateScopes>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GenerateScopes {
    /// Authored paths to the value parameters of bound interface instances.
    pub(crate) interface_parameters: crate::HashMap<String, String>,
    pub(crate) port_calls: crate::HashMap<Vec<String>, (String, usize)>,
    pub(crate) parameters: crate::HashMap<Vec<String>, GeneratedParameter>,
    pub(crate) floating: crate::HashMap<Vec<String>, FloatingParameter>,
    /// Elaborated name and the length in bytes of the innermost
    /// synthesized scope prefix, or zero for an externally visible name.
    pub(crate) subroutines: crate::HashMap<Vec<String>, (String, usize)>,
    pub(crate) roots: fxhash::FxHashSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedParameter {
    pub literal: String,
    pub layout: PackedParameterLayout,
}

/// IEEE floating-point representation, after rounding in the declaring specialization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatingParameter {
    Real(u64),
    Shortreal(u32),
}

impl FloatingParameter {
    pub fn bits_and_type(self) -> (String, ast::Type) {
        let (bits, kind) = match self {
            Self::Real(bits) => (format!("64'h{bits:016x}"), ast::TypeKind::Real),
            Self::Shortreal(bits) => (format!("32'h{bits:08x}"), ast::TypeKind::Shortreal),
        };
        (bits, ast::Type::resolved(kind, true, None, &[], &[]))
    }
}

/// Packed coordinates and element type of an integral parameter in one specialization.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PackedParameterLayout {
    /// The member layout belongs to the declaring specialization.
    pub(crate) aggregate: Option<Arc<ast::Type>>,
    pub(crate) ranges: Vec<(i128, i128)>,
    pub(crate) two_state: bool,
    pub(crate) signed_element_depth: Option<usize>,
}

impl PackedParameterLayout {
    pub fn value_type(&self, width: usize, signed: bool) -> ast::Type {
        let implicit = [(width as i128 - 1, 0)];
        let ranges = if self.ranges.is_empty() {
            &implicit
        } else {
            self.ranges.as_slice()
        };
        let kind = if self.two_state {
            ast::TypeKind::Bit
        } else {
            ast::TypeKind::Logic
        };
        let ty = ast::Type::resolved(kind, signed, self.signed_element_depth, ranges, &[]);
        match &self.aggregate {
            Some(aggregate) => ty.with_members_of(aggregate),
            None => ty,
        }
    }
}

impl GenerateScopes {
    /// Interface port element a hierarchical call passes through (25.3,
    /// 25.7). The caller must follow the connection to find its owner.
    pub fn call_port(&self, path: &[String]) -> Option<&str> {
        self.call_port_from(path, 0)
    }

    /// As for [`Self::call_port`], but the first `enclosing` components
    /// belong to the caller's enclosing scope. Only those components
    /// may include an unnamed generate block (27.6).
    pub fn call_port_from(&self, path: &[String], enclosing: usize) -> Option<&str> {
        let (port, hidden) = self.port_calls.get(path)?;
        if *hidden > 0 {
            let visible: usize = path.iter().take(enclosing).map(|part| part.len() + 1).sum();
            if *hidden >= visible {
                return None;
            }
        }
        Some(port)
    }

    /// Each interface parameter's qualified path and local name in its host.
    pub fn interface_parameters(&self) -> &crate::HashMap<String, String> {
        &self.interface_parameters
    }

    pub fn parameter(&self, path: &[String]) -> Option<&GeneratedParameter> {
        self.parameters.get(path)
    }

    pub fn literal(&self, path: &[String]) -> Option<&str> {
        self.parameter(path).map(|p| p.literal.as_str())
    }

    pub fn floating_parameter(&self, path: &[String]) -> Option<FloatingParameter> {
        self.floating.get(path).copied()
    }

    /// A hierarchical call can be the only use of a bound interface
    /// subroutine. Keep such targets during import pruning (23.8).
    pub(crate) fn subroutine_targets(&self) -> impl Iterator<Item = &String> {
        self.subroutines.values().map(|(name, _)| name)
    }

    /// The elaborated name of a task, function or DPI import declared
    /// in a generate block or interface instance visible to another
    /// instance (23.6, 25.3, 27.6).
    pub fn subroutine(&self, path: &[String]) -> Option<&str> {
        self.subroutines
            .get(path)
            .and_then(|(name, private)| (*private == 0).then_some(name.as_str()))
    }

    /// Resolve a call from a child instance through its enclosing generate
    /// blocks, innermost first (23.8). An unnamed block is visible from
    /// within but its synthesized name cannot be used to enter it (27.6).
    pub fn enclosing_subroutine(&self, instance: &str, components: &[String]) -> Option<&str> {
        if self.subroutines.is_empty() {
            return None;
        }
        self.find_enclosing_call(instance, components, |_, name| name)
    }

    /// Visit the path of a call relative to each enclosing generate
    /// block, starting in the block where the child was instantiated.
    /// A path can name a subroutine of the block itself or lead into a
    /// sibling instance, whose contents the elaborated hierarchy knows.
    pub fn find_enclosing_call<'a, T>(
        &'a self,
        instance: &str,
        components: &[String],
        mut visit: impl FnMut(&[String], Option<&'a str>) -> Option<T>,
    ) -> Option<T> {
        if self.subroutines.is_empty() && components.len() == 1 {
            return None;
        }
        // An escaped component can contain dots. It keeps its whitespace
        // terminator before a generate index or the next component (5.6.1).
        let mut path = Vec::new();
        let mut rest = instance;
        loop {
            let tail = if rest.starts_with('\\') {
                rest.split_once(' ').map_or("", |(_, suffix)| suffix)
            } else {
                rest
            };
            let Some((_, next)) = tail.split_once('.') else {
                break;
            };
            path.push(rest[..rest.len() - next.len() - 1].to_owned());
            rest = next;
        }
        // Include the trailing dot in the prefix length.
        let mut prefix = instance.len() - rest.len();
        while !path.is_empty() {
            let count = path.len();
            path.extend_from_slice(components);
            let local = self
                .subroutines
                .get(&path)
                .and_then(|(name, private)| (*private < prefix).then_some(name.as_str()));
            if let Some(found) = visit(&path, local) {
                return Some(found);
            }
            prefix -= path[count - 1].len() + 1;
            path.truncate(count - 1);
        }
        None
    }

    pub fn declares(&self, component: &str) -> bool {
        self.roots.contains(component)
            || component
                .strip_suffix(']')
                .and_then(|indexed| indexed.rsplit_once('['))
                .is_some_and(|(name, index)| {
                    index.parse::<i128>().is_ok() && self.roots.contains(name)
                })
    }
}

pub(crate) type DpiProperties = Arc<crate::HashMap<ObjectField, ast::Type>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    id: ModuleId,
    name: String,
    parameters: Vec<Parameter>,
    ports: Vec<Port>,
    signals: Vec<Signal>,
    instances: Vec<Instance>,
    assignments: crate::assignment_view::AssignmentView<Assignment>,
    comb_processes: Vec<CombProcess>,
    ff_processes: Vec<FfProcess>,
    initial_processes: Vec<InitialProcess>,
    /// Shared with the scopes that import them, as a class library's are.
    locals: Vec<Arc<LocalVariable>>,
    /// Shared with the modules that call them, as their locals are.
    subroutines: Vec<Arc<Subroutine>>,
    declaration_subroutines: Vec<Subroutine>,
    dpi_imports: Vec<DpiImport>,
    dpi_properties: DpiProperties,
    imported_parameters: Vec<Parameter>,
    enum_literals: EnumLiterals,
    generated_parameters: GeneratedParameterLiterals,
    interface_scope_names: Vec<String>,
    interface_handles: Vec<InterfaceHandle>,
    interface_port_arrays: Vec<(String, Vec<String>)>,
    home_handles: Vec<InterfaceHandle>,
    /// The overrides of the module's classes that other scopes call.
    exported_overrides: Vec<ExportedOverride>,
    pub(crate) module_methods: ModuleMethods,
    pub(crate) instance_aliases: InstanceAliases,
    program: bool,
    unconnected_drive: UnconnectedDrive,
    /// The subroutines the module does not carry, as nothing it runs reaches
    /// them, in name order (see [`Self::pruned`]).
    pruned_subroutines: Arc<[String]>,
    /// The locals the module does not carry, as nothing it carries declares
    /// or names them, in name order (see [`Self::pruned_local`]).
    pruned_locals: Arc<[String]>,
    /// Non-fatal IEEE 1800-2023 §20.11 elaboration system task messages
    /// (`$warning`, `$info`) emitted while elaborating this specialization.
    elaboration_messages: Vec<ElaborationDiagnostic>,
}

/// Interface connections before specializing the child. The child
/// declares the bounds of a formal array, so its elements and the
/// actuals are paired by declaration order (23.3.3.5).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct InterfaceActuals {
    pub scalar: Vec<(String, String)>,
    pub arrays: Vec<(String, Vec<String>)>,
}

/// An interface instance or interface port of a module that a virtual
/// interface may denote (IEEE 1800-2023 25.9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceHandle {
    /// The instance or port, as the module's flattened names spell it.
    pub handle: String,
    pub interface: String,
    /// A port of the module, which denotes the instance connected to it.
    pub port: bool,
    /// The signal or port of the module that holds each member.
    pub members: Vec<(String, String)>,
    /// The generate blocks that hold the instance, outermost first, each as
    /// a hierarchical name spells it (see [`crate::InterfaceBodyScope::blocks`]).
    pub blocks: Vec<String>,
}

/// Pairs of hierarchical and local names that denote the same signal
/// in at least one instance of this specialization (IEEE 1800-2023 23.8).
/// This relation is symmetric but not transitive. In two instances u
/// and v, Top.u.clk and Top.v.clk can each denote the local clk without
/// ever denoting each other.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct InstanceAliases(pub(crate) Vec<(String, String)>);

impl InstanceAliases {
    /// Does `used` hold for `name` or one of its instance-specific aliases?
    pub fn any(&self, name: &str, used: impl Fn(&str) -> bool) -> bool {
        used(name)
            || self
                .0
                .iter()
                .any(|(a, b)| (name == a && used(b)) || (name == b && used(a)))
    }
}

impl Module {
    /// Names that may alias when checking procedural clock uses.
    pub fn instance_aliases(&self) -> &InstanceAliases {
        &self.instance_aliases
    }

    /// Whether the module can construct a covergroup (IEEE 1800-2023 19.3):
    /// one of its subroutines, its own or one of a package or class it
    /// reaches, is the constructor of a covergroup type. A design none of
    /// whose modules can has no covergroup instance.
    pub fn constructs_covergroup(&self) -> bool {
        self.subroutines
            .iter()
            .map(|subroutine| &**subroutine)
            .chain(&self.declaration_subroutines)
            .any(|subroutine| crate::ast::covergroup_constructor(&subroutine.name))
    }

    /// Represent selected edge procedures as scheduled processes. A host
    /// request must finish synchronously before the following statement runs.
    pub fn schedule_edge_processes(self, select: impl FnMut(&FfProcess) -> bool) -> Self {
        self.edge_processes_as_processes(select, true)
    }

    /// Run selected plain `always` edge procedures as ordinary processes that
    /// wait on the same events, for those that do not fit the flip-flop shape.
    pub fn run_edge_processes_as_processes(self, select: impl FnMut(&FfProcess) -> bool) -> Self {
        self.edge_processes_as_processes(select, false)
    }

    fn edge_processes_as_processes(
        mut self,
        mut select: impl FnMut(&FfProcess) -> bool,
        scheduled_edge: bool,
    ) -> Self {
        let mut retained = Vec::new();
        for process in std::mem::take(&mut self.ff_processes) {
            if !select(&process) {
                retained.push(process);
                continue;
            }
            let mut body = vec![Stmt::WaitEvent(
                process
                    .events
                    .iter()
                    .map(|event| EventItem {
                        edge: match event.edge {
                            FfEdge::Pos => EventEdge::Pos,
                            FfEdge::Neg => EventEdge::Neg,
                        },
                        expr: Expr::Ident(event.signal.clone()),
                        iff: None,
                    })
                    .collect(),
            )];
            let assertion_clock_uses = process
                .events
                .iter()
                .map(FfEvent::only_in_assertions)
                .collect();
            body.extend(Arc::unwrap_or_clone(process.body));
            self.initial_processes.push(InitialProcess {
                process_id: process.process_id,
                creation_order: process.creation_order,
                site: process.site,
                scheduled_edge,
                condition: None,
                body: vec![Stmt::Loop {
                    kind: LoopKind::Forever,
                    init: Vec::new(),
                    condition: None,
                    step: Vec::new(),
                    body,
                }],
                kind: celox_design::ProcessKind::Regular,
                synthetic: false,
                repeats: true,
                assertion_clock_uses,
                assertion_actions: false,
                arms_before_initial: false,
                deadline: None,
            });
        }
        self.ff_processes = retained;
        self.initial_processes
            .sort_by_key(|process| (!process.is_initializer(), process.creation_order));
        self
    }

    /// Convert selected `always @*` processes, by index among
    /// [`Self::comb_processes`], from combinational processes into repeating
    /// processes that wait on their implicit event expression (IEEE 1800-2023
    /// 9.4.2.2) before each run of their statement. When `run_at_time_zero` is
    /// set (two-state mode, matching `lower_comb_process`), each process runs
    /// once at time zero after active startup work (`#0`) before its first
    /// wait.
    pub fn run_comb_processes_as_processes(
        self,
        run_at_time_zero: bool,
        mut select: impl FnMut(usize, &CombProcess) -> bool,
    ) -> Self {
        self.run_comb_processes_with_deferred_rearm(run_at_time_zero, |index, process| {
            select(index, process).then_some(false)
        })
    }

    /// Like `run_comb_processes_as_processes`: `None` keeps a combinational
    /// process, `Some(false)` converts it, and `Some(true)` additionally lets
    /// other Active work run between its body and its next implicit wait (4.7).
    pub fn run_comb_processes_with_deferred_rearm(
        self,
        run_at_time_zero: bool,
        mut select: impl FnMut(usize, &CombProcess) -> Option<bool>,
    ) -> Self {
        self.run_implicit_processes(run_at_time_zero, |i, p| {
            (p.kind == CombProcessKind::AlwaysStar)
                .then(|| select(i, p))
                .flatten()
        })
    }

    /// Run selected always_comb and always_latch blocks at time zero and
    /// suspend on their implicit sensitivity between activations.
    pub fn run_comb_and_latch_processes(self, select: impl Fn(&CombProcess) -> bool) -> Self {
        self.run_implicit_processes(true, |_, p| {
            (matches!(
                p.kind,
                CombProcessKind::AlwaysComb | CombProcessKind::AlwaysLatch
            ) && select(p))
            .then_some(false)
        })
    }

    fn run_implicit_processes(
        mut self,
        run_at_time_zero: bool,
        mut select: impl FnMut(usize, &CombProcess) -> Option<bool>,
    ) -> Self {
        let mut retained = Vec::new();
        for (index, process) in std::mem::take(&mut self.comb_processes)
            .into_iter()
            .enumerate()
        {
            let selection = select(index, &process);
            let Some(defer_rearm) = selection else {
                retained.push(process);
                continue;
            };
            let wait = if let Some(items) = process.explicit_sensitivity {
                Stmt::WaitEvent(items)
            } else {
                // Include reads from branches removed by constant folding.
                let reads = process
                    .body
                    .iter()
                    .chain(&process.sensitivity_body)
                    .cloned()
                    .collect();
                Stmt::WaitImplicit {
                    reads,
                    always_comb: process.kind != CombProcessKind::AlwaysStar,
                }
            };
            let mut body = Vec::new();
            let mut loop_body = Vec::new();
            if run_at_time_zero {
                body.push(Stmt::Delay {
                    amount: Expr::Literal("0".to_string()),
                    ticks_per_unit: 1,
                    ticks_per_precision: 1,
                    precision_steps_per_tick: 1,
                });
                loop_body.extend(Arc::unwrap_or_clone(process.body));
                if defer_rearm {
                    loop_body.push(Stmt::DeferActive);
                }
                loop_body.push(wait);
            } else {
                loop_body.push(wait);
                loop_body.extend(Arc::unwrap_or_clone(process.body));
                if defer_rearm {
                    loop_body.push(Stmt::DeferActive);
                }
            }
            body.push(Stmt::Loop {
                kind: LoopKind::Forever,
                init: Vec::new(),
                condition: None,
                step: Vec::new(),
                body: loop_body,
            });
            self.initial_processes.push(InitialProcess {
                process_id: process.process_id,
                creation_order: process.creation_order,
                site: process.process_site,
                scheduled_edge: false,
                condition: process.condition,
                body,
                kind: celox_design::ProcessKind::Regular,
                synthetic: false,
                repeats: true,
                assertion_clock_uses: Box::default(),
                assertion_actions: false,
                arms_before_initial: false,
                deadline: None,
            });
        }
        self.comb_processes = retained;
        self.initial_processes
            .sort_by_key(|process| (!process.is_initializer(), process.creation_order));
        self
    }

    /// Rewrite the statements of the combinational processes, by index
    /// among [`Self::comb_processes`]: their bodies, and the statements that
    /// only describe their implicit sensitivity (`true`; see
    /// [`CombProcess::sensitivity_body`]).
    pub fn map_comb_process_bodies(
        self,
        rewrite: impl FnMut(usize, Vec<Stmt>, bool) -> Vec<Stmt>,
    ) -> Self {
        self.map_selected_comb_process_bodies(|_| true, rewrite)
    }

    /// Rewrite only selected blocks. Specializations can share the unchanged
    /// statement trees with the original module, including continuous drivers.
    pub fn map_selected_comb_process_bodies(
        mut self,
        select: impl Fn(usize) -> bool,
        mut rewrite: impl FnMut(usize, Vec<Stmt>, bool) -> Vec<Stmt>,
    ) -> Self {
        for (index, process) in self.comb_processes.iter_mut().enumerate() {
            if !select(index) {
                continue;
            }
            let body = Arc::make_mut(&mut process.body);
            *body = rewrite(index, std::mem::take(body), false);
            process.sensitivity_body =
                rewrite(index, std::mem::take(&mut process.sensitivity_body), true);
        }
        self
    }

    /// Add the clocked storage and the two Preponed samples used to
    /// evaluate a continuous value change function (16.5.1, 16.9.3).
    /// The frontend binds the sample and initialization copies when it
    /// allocates variables. Only the history register has an edge writer.
    #[doc(hidden)]
    pub fn add_clocked_history(
        &mut self,
        ty: &Type,
        clock: String,
        edge: FfEdge,
        current: String,
        history: String,
        prior: String,
    ) {
        for name in [&current, &history, &prior] {
            self.signals
                .push(Signal::new(name.clone(), ty.clone(), false));
        }
        let mut process = FfProcess::new(
            vec![FfEvent::new(edge, clock)],
            vec![Stmt::Assign {
                lhs: LValue::Ident(history),
                rhs: Expr::Ident(current),
                nonblocking: true,
            }],
        );
        process.synthetic = true;
        self.ff_processes.push(process);
    }

    /// Declare a variable local to a procedural block (see [`Self::locals`]).
    pub fn add_local(mut self, local: LocalVariable) -> Self {
        self.locals.push(Arc::new(local));
        self
    }

    /// Represent selected [`InitialProcess::level_sensitive`] processes as
    /// combinational logic. Preserve the authored event expression for a
    /// guarded implementation that must replay intermediate writes.
    pub fn lower_level_sensitive_processes(
        mut self,
        mut select: impl FnMut(&InitialProcess) -> bool,
    ) -> Self {
        let mut retained = Vec::new();
        for process in std::mem::take(&mut self.initial_processes) {
            let Some((items, body)) = process.level_sensitive().filter(|_| select(&process)) else {
                retained.push(process);
                continue;
            };
            let at = self
                .comb_processes
                .partition_point(|comb| comb.creation_order <= process.creation_order);
            let mut comb = CombProcess::new(
                CombProcessKind::AlwaysStar,
                None,
                Some(Vec::new()),
                body.to_vec(),
            );
            comb.explicit_sensitivity = Some(items.to_vec());
            comb.process_id = process.process_id;
            comb.creation_order = process.creation_order;
            self.comb_processes.insert(at, comb);
        }
        self.initial_processes = retained;
        self
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        id: ModuleId,
        name: String,
        parameters: Vec<Parameter>,
        ports: Vec<Port>,
        signals: Vec<Signal>,
        instances: Vec<Instance>,
        comb_processes: Vec<CombProcess>,
        ff_processes: Vec<FfProcess>,
        initial_processes: Vec<InitialProcess>,
        locals: Vec<Arc<LocalVariable>>,
        subroutines: Vec<Arc<Subroutine>>,
    ) -> Self {
        Self {
            id,
            name,
            parameters,
            ports,
            signals,
            instances,
            assignments: crate::assignment_view::AssignmentView::new(),
            comb_processes,
            ff_processes,
            initial_processes,
            locals,
            subroutines,
            declaration_subroutines: Vec::new(),
            dpi_imports: Vec::new(),
            dpi_properties: Default::default(),
            imported_parameters: Vec::new(),
            program: false,
            unconnected_drive: UnconnectedDrive::None,
            enum_literals: Default::default(),
            generated_parameters: Default::default(),
            interface_scope_names: Vec::new(),
            interface_handles: Vec::new(),
            interface_port_arrays: Vec::new(),
            home_handles: Vec::new(),
            exported_overrides: Vec::new(),
            module_methods: ModuleMethods::default(),
            instance_aliases: InstanceAliases::default(),
            pruned_subroutines: Arc::default(),
            pruned_locals: Arc::default(),
            elaboration_messages: Vec::new(),
        }
        .number_processes()
    }

    fn number_processes(mut self) -> Self {
        let slots = self
            .comb_processes
            .iter_mut()
            .map(|p| &mut p.process_id)
            .chain(self.ff_processes.iter_mut().map(|p| &mut p.process_id))
            .chain(self.initial_processes.iter_mut().map(|p| &mut p.process_id));
        for (index, slot) in slots.enumerate() {
            *slot = ProcessId(index);
        }
        self
    }

    /// The state module of a package named `package` that no source
    /// declares, holding the variables `names` of `width` bits each, which
    /// [`Self::with_shared_variables`] lets modules share.
    pub fn shared_variables(package: &str, names: &[String], width: usize) -> Self {
        Self::new(
            ModuleId::synthetic(),
            package.to_string(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
        .with_signals(names, width, None)
    }

    /// The module with signals `names` of `width` bits each, which denote
    /// the variables of package `package` that
    /// [`Self::shared_variables`] holds.
    pub fn with_shared_variables(self, package: &str, names: &[String], width: usize) -> Self {
        self.with_signals(names, width, Some(package))
    }

    /// The module with signals `names` of `width` bits each, which denote
    /// the variables of `package` of the same names, if any.
    fn with_signals(mut self, names: &[String], width: usize, package: Option<&str>) -> Self {
        self.signals.extend(names.iter().map(|name| {
            Signal::new(name.clone(), Type::bits(width), false)
                .with_package_variable(package.map(|package| (package, name.as_str())))
        }));
        self
    }

    /// Elaborated interface instance and port scopes, including empty interfaces.
    pub fn interface_scope_names(&self) -> &[String] {
        &self.interface_scope_names
    }

    pub fn enum_literals(&self) -> &EnumLiterals {
        &self.enum_literals
    }

    pub fn generated_parameters(&self) -> &GeneratedParameterLiterals {
        &self.generated_parameters
    }

    pub(crate) fn with_hierarchical_constants(
        mut self,
        enum_literals: EnumLiterals,
        generated_parameters: GeneratedParameterLiterals,
    ) -> Self {
        self.enum_literals = enum_literals;
        self.generated_parameters = generated_parameters;
        self
    }

    pub(crate) fn with_interface_scope_names(mut self, names: Vec<String>) -> Self {
        self.interface_scope_names = names;
        self
    }

    /// Non-fatal IEEE 1800-2023 §20.11 elaboration messages (`$warning`, `$info`)
    /// collected in this specialization (and its bound interface instances).
    pub fn elaboration_messages(&self) -> &[ElaborationDiagnostic] {
        &self.elaboration_messages
    }

    pub(crate) fn with_elaboration_messages(
        mut self,
        messages: Vec<ElaborationDiagnostic>,
    ) -> Self {
        self.elaboration_messages = messages;
        self
    }

    /// The interface instances and ports a virtual interface may denote.
    pub fn interface_handles(&self) -> &[InterfaceHandle] {
        &self.interface_handles
    }

    /// The name and element handles of each interface array port in
    /// this specialization. Match them to [`Instance::interface_array_actuals`]
    /// in declaration order, independently of bounds.
    pub fn interface_port_arrays(&self) -> &[(String, Vec<String>)] {
        &self.interface_port_arrays
    }

    pub(crate) fn with_interface_handles(
        mut self,
        handles: Vec<InterfaceHandle>,
        arrays: Vec<(String, Vec<String>)>,
    ) -> Self {
        self.interface_handles = handles;
        self.interface_port_arrays = arrays;
        self
    }

    /// Every interface instance and port of the module, with the signals or
    /// ports that hold their members: what the connections of its instances
    /// tell the interface instance each port denotes, which `%m` in the
    /// subroutines the port imports names (see [`celox_design::SiteHomes::ports`]).
    pub fn home_handles(&self) -> &[InterfaceHandle] {
        &self.home_handles
    }

    pub(crate) fn with_home_handles(mut self, handles: Vec<InterfaceHandle>) -> Self {
        self.home_handles = handles;
        self
    }

    pub(crate) fn with_program(mut self, program: bool) -> Self {
        self.program = program;
        self
    }

    /// Whether this is a program (IEEE 1800-2023 24.3): its `initial`
    /// procedures run in the reactive region set (24.3.1).
    pub fn is_program(&self) -> bool {
        self.program
    }

    pub(crate) fn with_unconnected_drive(mut self, unconnected_drive: UnconnectedDrive) -> Self {
        self.unconnected_drive = unconnected_drive;
        self
    }

    /// The `` `unconnected_drive `` directive active when the module was
    /// declared (IEEE 1800-2023 22.9).
    pub fn unconnected_drive(&self) -> UnconnectedDrive {
        self.unconnected_drive
    }

    pub(crate) fn with_imported_parameters(mut self, parameters: Vec<Parameter>) -> Self {
        self.imported_parameters = parameters;
        self
    }

    pub(crate) fn with_declaration_subroutines(mut self, subroutines: Vec<Subroutine>) -> Self {
        self.declaration_subroutines = subroutines;
        self
    }

    /// Constant-function bodies with symbolic module parameter references,
    /// used to inspect declaration dependencies before default substitution.
    pub fn declaration_subroutines(&self) -> &[Subroutine] {
        &self.declaration_subroutines
    }

    /// The parameters of the packages the module uses (IEEE 1800-2023 26.3),
    /// by qualified name `p::x` and by the names its imports bind.
    pub fn imported_parameters(&self) -> &[Parameter] {
        &self.imported_parameters
    }

    /// The module with only the subroutines `kept` and without the locals
    /// `dropped` (see `ast::Module::reached_code`), which it records as
    /// [`Self::pruned`] and [`Self::pruned_local`].
    pub(crate) fn keeping(
        mut self,
        kept: &fxhash::FxHashSet<String>,
        dropped: &fxhash::FxHashSet<String>,
    ) -> Self {
        let (subroutines, pruned): (Vec<_>, Vec<_>) = std::mem::take(&mut self.subroutines)
            .into_iter()
            .partition(|subroutine| kept.contains(&subroutine.name));
        let (locals, unused): (Vec<_>, Vec<_>) = std::mem::take(&mut self.locals)
            .into_iter()
            .partition(|local| !dropped.contains(&local.name));
        self.subroutines = subroutines;
        self.locals = locals;
        self.with_pruned(
            pruned
                .into_iter()
                .map(|subroutine| subroutine.name.clone())
                .collect(),
            unused.into_iter().map(|local| local.name.clone()).collect(),
        )
    }

    /// The module without the subroutines `names`, which its processes and
    /// initializers do not reach (see [`Self::pruned`]).
    pub(crate) fn with_pruned(
        mut self,
        mut subroutines: Vec<String>,
        mut locals: Vec<String>,
    ) -> Self {
        subroutines.sort_unstable();
        self.pruned_subroutines = subroutines.into();
        locals.sort_unstable();
        self.pruned_locals = locals.into();
        self
    }

    /// Whether local `name` is one the module does not carry because
    /// nothing it carries declares or names it (see [`Self::pruned`]). A
    /// lowering that resolves a name to one of them has found a reference
    /// the analysis did not, which is an internal error.
    pub fn pruned_local(&self, name: &str) -> bool {
        self.pruned_locals
            .binary_search_by(|known| known.as_str().cmp(name))
            .is_ok()
    }

    /// The names [`Self::pruned_local`] tells, in name order.
    pub fn pruned_locals(&self) -> &Arc<[String]> {
        &self.pruned_locals
    }

    /// Whether subroutine `name` is one the module does not carry because
    /// nothing it runs reaches it: a package's state module carries only the
    /// subroutines its processes and initializers reach, through any chain
    /// of calls, and another module those and the subroutines it declares
    /// outside classes reach (see `ast::Module::reached_code`). A lowering that resolves a call to one of them has found a
    /// call the analysis did not, which is an internal error, not a call
    /// to inline from elsewhere.
    pub fn pruned(&self, name: &str) -> bool {
        self.pruned_subroutines
            .binary_search_by(|known| known.as_str().cmp(name))
            .is_ok()
    }

    /// The names [`Self::pruned`] tells, in name order.
    pub fn pruned_subroutines(&self) -> &Arc<[String]> {
        &self.pruned_subroutines
    }

    /// Stop with an internal error if `name`, which a lookup of the
    /// module's subroutines missed, is one the module does not carry (see
    /// [`Self::pruned`]).
    pub fn check_carried(&self, name: &str) {
        check_carried(&self.name, &self.pruned_subroutines, name);
    }

    pub(crate) fn with_dpi_imports(
        mut self,
        dpi_imports: Vec<DpiImport>,
        properties: DpiProperties,
    ) -> Self {
        self.dpi_imports = dpi_imports;
        self.dpi_properties = properties;
        self
    }

    /// Layouts of array properties passed through a DPI array argument.
    pub fn dpi_properties(&self) -> impl Iterator<Item = (ObjectField, &ast::Type)> {
        self.dpi_properties.iter().map(|(&field, ty)| (field, ty))
    }

    /// Functions imported from C through DPI-C.
    pub fn dpi_imports(&self) -> &[DpiImport] {
        &self.dpi_imports
    }

    /// `initial` processes, which run once at the start of simulation.
    pub fn initial_processes(&self) -> &[InitialProcess] {
        &self.initial_processes
    }

    /// Variables declared inside procedural blocks and subroutines.
    pub fn locals(&self) -> &[Arc<LocalVariable>] {
        &self.locals
    }

    /// Functions and tasks, with their statement bodies.
    pub fn subroutines(&self) -> &[Arc<Subroutine>] {
        &self.subroutines
    }

    /// Supply the module the body of a subroutine of another instance that
    /// its hierarchical names call (see [`crate::ast::HierarchicalSubroutine`]),
    /// with the signals and locals the body names: the signals denote objects
    /// of other instances or packages, the locals belong to the module.
    pub fn import_subroutines(
        &mut self,
        subroutines: Vec<Subroutine>,
        signals: Vec<Signal>,
        locals: Vec<LocalVariable>,
        dpi_imports: Vec<DpiImport>,
    ) {
        self.subroutines
            .extend(subroutines.into_iter().map(Arc::new));
        self.signals.extend(signals);
        self.locals.extend(locals.into_iter().map(Arc::new));
        self.dpi_imports.extend(dpi_imports);
    }

    pub fn id(&self) -> ModuleId {
        self.id
    }

    pub(crate) fn set_unit_owner(&mut self, owner: String) {
        // The second analysis of a self-qualifying scope can retain
        // references to its own variables in its initializers.
        for signal in &mut self.signals {
            if let Some((package, _)) = &mut signal.package_variable
                && *package == self.name
            {
                package.clone_from(&owner);
            }
        }
        self.name = owner;
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn ports(&self) -> &[Port] {
        &self.ports
    }

    /// Coerce net ports used in the opposite direction by a continuous
    /// driver of an input (IEEE 1800-2023 23.3.3.1). The instance must
    /// still connect each such port to a net, as for an explicit inout.
    pub fn coerce_driven_input_nets(&self) -> Option<Self> {
        let inputs = self
            .ports
            .iter()
            .filter(|p| p.is_net && p.direction == PortDirection::Input)
            .map(Port::name)
            .collect::<fxhash::FxHashSet<_>>();
        if inputs.is_empty() {
            return None;
        }
        let drivers = self
            .comb_processes
            .iter()
            .filter(|p| p.kind == CombProcessKind::ContinuousAssign)
            .flat_map(CombProcess::assignments)
            .filter(|a| inputs.contains(a.lhs()))
            .collect::<Vec<_>>();
        if drivers.is_empty() {
            return None;
        }
        let mut module = self.clone();
        for port in module.ports.iter_mut().filter(|p| p.is_net) {
            let reverse = match port.direction {
                PortDirection::Input => drivers.iter().any(|a| a.lhs() == port.name()),
                PortDirection::Output => drivers.iter().any(|a| a.rhs().reads(port.name())),
                _ => false,
            };
            if reverse {
                port.direction = PortDirection::Inout;
            }
        }
        Some(module)
    }

    pub fn signals(&self) -> &[Signal] {
        &self.signals
    }

    pub fn parameters(&self) -> &[Parameter] {
        &self.parameters
    }

    pub fn instances(&self) -> &[Instance] {
        &self.instances
    }

    pub fn assignments(&self) -> &[Assignment] {
        self.assignments.get(
            self.comb_processes
                .iter()
                .flat_map(CombProcess::assignments),
        )
    }

    pub fn comb_processes(&self) -> &[CombProcess] {
        &self.comb_processes
    }

    pub fn ff_processes(&self) -> &[FfProcess] {
        &self.ff_processes
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    name: String,
    value: Option<ConstExpr>,
    declaration_value: Option<ConstExpr>,
    packed_ranges: Vec<PackedRange>,
    packed_layout: Option<PackedParameterLayout>,
    floating: Option<FloatingParameter>,
    resolved_value: Option<i128>,
    resolved_literal: Option<String>,
    resolved_width: Option<usize>,
    resolved_signed: Option<bool>,
    declared_width: Option<usize>,
    declared_signed: Option<bool>,
}

impl Parameter {
    pub(crate) fn new(
        name: String,
        value: Option<ConstExpr>,
        resolved_value: Option<i128>,
        resolved_literal: Option<String>,
        resolved_width: Option<usize>,
        resolved_signed: Option<bool>,
        declared_width: Option<usize>,
        declared_signed: Option<bool>,
    ) -> Self {
        Self {
            name,
            value,
            declaration_value: None,
            packed_ranges: Vec::new(),
            packed_layout: None,
            floating: None,
            resolved_value,
            resolved_literal,
            resolved_width,
            resolved_signed,
            declared_width,
            declared_signed,
        }
    }

    pub(crate) fn with_declaration(
        mut self,
        value: Option<ConstExpr>,
        packed_ranges: Vec<PackedRange>,
        packed_layout: Option<PackedParameterLayout>,
        floating: Option<FloatingParameter>,
    ) -> Self {
        self.floating = floating;
        self.declaration_value = value;
        self.packed_ranges = packed_ranges;
        self.packed_layout = packed_layout;
        self
    }

    pub fn floating_value(&self) -> Option<FloatingParameter> {
        self.floating
    }

    pub fn packed_layout(&self) -> Option<&PackedParameterLayout> {
        self.packed_layout.as_ref()
    }

    /// The default with native constant-function expression bodies expanded,
    /// retaining references to parameters for later specialization.
    pub fn declaration_value(&self) -> Option<&ConstExpr> {
        self.declaration_value.as_ref().or(self.value.as_ref())
    }

    /// Symbolic declared packed ranges, before resolving parameter defaults.
    pub fn packed_ranges(&self) -> &[PackedRange] {
        &self.packed_ranges
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn value(&self) -> Option<&ConstExpr> {
        self.value.as_ref()
    }

    pub fn resolved_value(&self) -> Option<i128> {
        self.resolved_value
    }

    /// The elaborated literal after conversion to the declared parameter type,
    /// when the value cannot be represented by a known integer.
    pub fn resolved_literal(&self) -> Option<&str> {
        self.resolved_literal.as_deref()
    }

    pub fn resolved_width(&self) -> Option<usize> {
        self.resolved_width
    }

    pub fn resolved_signed(&self) -> Option<bool> {
        self.resolved_signed
    }

    pub fn declared_width(&self) -> Option<usize> {
        self.declared_width
    }

    pub fn declared_signed(&self) -> Option<bool> {
        self.declared_signed
    }
}

/// An unconditional bidirectional switch between two passive inout
/// terminals. Bit offsets are measured from each port's right bound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranLink {
    pub bit: usize,
    pub other_port: String,
    pub other_bit: usize,
}

/// The distinction needed when a sampled-value expression reads an
/// input clockvar (IEEE 1800-2023 16.5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockingInputSkew {
    /// The clocking block supplies the value sampled with `#1step`.
    OneStep,
    /// Other skews may be read directly but cannot be sampled again.
    Other,
}

#[derive(Debug, Clone, Eq)]
pub struct Port {
    pub(crate) tran_links: Vec<TranLink>,
    pub(crate) clocking_input: Option<ClockingInputSkew>,
    name: String,
    direction: PortDirection,
    r#type: Type,
    is_const: bool,
    is_net: bool,
    unresolved_net: bool,
    net_resolution: crate::ast::NetResolution,
    net_kind: crate::ast::NetKind,
    default: Option<ConstExpr>,
    pattern_target: Option<crate::ast::Type>,
    site: Option<SourceSpan>,
}

impl PartialEq for Port {
    fn eq(&self, other: &Self) -> bool {
        self.tran_links == other.tran_links
            && self.clocking_input == other.clocking_input
            && self.name == other.name
            && self.direction == other.direction
            && self.r#type == other.r#type
            && self.is_const == other.is_const
            && self.is_net == other.is_net
            && self.unresolved_net == other.unresolved_net
            && self.net_resolution == other.net_resolution
            && self.net_kind == other.net_kind
            && self.default == other.default
            && self.pattern_target == other.pattern_target
    }
}

#[derive(Debug, Clone, Eq)]
pub struct Signal {
    name: String,
    r#type: Type,
    is_const: bool,
    is_net: bool,
    unresolved_net: bool,
    net_resolution: crate::ast::NetResolution,
    net_kind: crate::ast::NetKind,
    package_variable: Option<(String, String)>,
    hierarchical: Option<String>,
    pub(crate) shared_process_control: bool,
    pub(crate) clocking_input: Option<ClockingInputSkew>,
    force_control: Option<ForceControl>,
    site: Option<SourceSpan>,
}

impl PartialEq for Signal {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.r#type == other.r#type
            && self.is_const == other.is_const
            && self.is_net == other.is_net
            && self.unresolved_net == other.unresolved_net
            && self.net_resolution == other.net_resolution
            && self.net_kind == other.net_kind
            && self.package_variable == other.package_variable
            && self.hierarchical == other.hierarchical
            && self.shared_process_control == other.shared_process_control
            && self.clocking_input == other.clocking_input
            && self.force_control == other.force_control
    }
}

/// What a hidden variable holds for the procedural force of a variable or
/// net of its module (IEEE 1800-2023 10.6.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForceRole {
    /// Whether the target is forced. Every write of the target stores the
    /// forced value while it is set.
    Enable,
    /// The forced value.
    Value,
    /// Whether a released target that an `always_comb`, `always_latch` or
    /// `always @*` procedure assigns still holds the forced value: until
    /// the procedure executes again (IEEE 1800-2023 10.6.2, 9.2.2.2), its
    /// writes store the forced value as while forced.
    Hold,
}

/// The name of the force control `role` of target `target`: one name for
/// each target, which no declaration can have, so that a module forcing
/// the target through a hierarchical name can name the control too.
pub fn force_control_name(role: &ForceRole, target: &str) -> String {
    let role = match role {
        ForceRole::Enable => "enable",
        ForceRole::Value => "value",
        ForceRole::Hold => "hold",
    };
    format!("%force_{role}:{target}")
}

/// The force control a hidden variable is (see [`ForceRole`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForceControl {
    /// The name of the forced variable or net in the module.
    pub target: String,
    pub role: ForceRole,
    /// Whether a force stores its value into the target: a variable that
    /// procedures write, or an input port. A target that continuous
    /// assignments or port connections drive takes the value through them,
    /// and a net with no driver takes it from a driver the frontend adds.
    pub stored: bool,
}

impl Signal {
    pub(crate) fn new(name: String, r#type: Type, is_net: bool) -> Self {
        Self {
            name,
            r#type,
            is_const: false,
            is_net,
            unresolved_net: false,
            net_resolution: crate::ast::NetResolution::Wire,
            net_kind: crate::ast::NetKind::Wire,
            package_variable: None,
            hierarchical: None,
            shared_process_control: false,
            clocking_input: None,
            force_control: None,
            site: None,
        }
    }

    pub(crate) fn with_site(mut self, site: Option<&SourceSpan>) -> Self {
        self.site = site.cloned();
        self
    }

    pub fn site(&self) -> Option<&SourceSpan> {
        self.site.as_ref()
    }

    /// A signal `name` of type `r#type` that denotes the object of another
    /// instance hierarchical name `name` names (see [`Self::hierarchical`]).
    pub fn hierarchical_alias(name: String, r#type: Type, is_net: bool) -> Self {
        let path = name.clone();
        Self::new(name, r#type, is_net).with_hierarchical(Some(&path))
    }

    /// Scheduler storage shared by the processes that disable a named
    /// block or control a procedural continuous assignment (9.6.2, 10.6).
    pub fn is_shared_process_control(&self) -> bool {
        self.shared_process_control || self.force_control.is_some()
    }

    pub(crate) fn with_force_control(mut self, control: Option<&ForceControl>) -> Self {
        self.force_control = control.cloned();
        self
    }

    /// The force control the signal is, for a hidden variable that the
    /// lowering of `force` declares.
    pub fn force_control(&self) -> Option<&ForceControl> {
        self.force_control.as_ref()
    }

    pub(crate) fn with_hierarchical(mut self, hierarchical: Option<&str>) -> Self {
        self.hierarchical = hierarchical.map(str::to_string);
        self
    }

    /// The hierarchical name (IEEE 1800-2023 23.6) of the signal of another
    /// instance the signal denotes: the module reads and writes that object,
    /// bound by the caller that resolved the name (see
    /// [`crate::ast::HierarchicalSignal`]).
    pub fn hierarchical(&self) -> Option<&str> {
        self.hierarchical.as_deref()
    }

    pub(crate) fn with_package_variable(mut self, package_variable: Option<(&str, &str)>) -> Self {
        self.package_variable =
            package_variable.map(|(package, variable)| (package.to_string(), variable.to_string()));
        self
    }

    /// The package variable (IEEE 1800-2023 26.2) the signal denotes, as
    /// `(package, variable)`: every module that uses it shares that object,
    /// the signal `variable` of the package's
    /// [`state module`](crate::Packages::state_modules).
    pub fn package_variable(&self) -> Option<(&str, &str)> {
        self.package_variable
            .as_ref()
            .map(|(package, variable)| (package.as_str(), variable.as_str()))
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn r#type(&self) -> &Type {
        &self.r#type
    }

    /// The input skew if this declaration carries a clocking block sample.
    pub fn clocking_input(&self) -> Option<ClockingInputSkew> {
        self.clocking_input
    }

    pub(crate) fn with_const(mut self, is_const: bool) -> Self {
        self.is_const = is_const;
        self
    }

    /// Whether the signal was declared `const`.
    pub fn is_const(&self) -> bool {
        self.is_const
    }

    pub fn is_net(&self) -> bool {
        self.is_net
    }

    /// Whether this is a generic interconnect net (6.6.8).
    pub fn is_interconnect(&self) -> bool {
        self.is_net && self.net_resolution == crate::ast::NetResolution::Interconnect
    }

    /// Whether this is an unresolved, single-driver `uwire` net (6.6.2).
    pub fn is_unresolved_net(&self) -> bool {
        self.unresolved_net
    }

    pub(crate) fn with_unresolved_net(mut self, unresolved: bool) -> Self {
        self.unresolved_net = unresolved;
        self
    }

    /// How several drivers of the net combine (IEEE 1800-2023 6.6).
    pub fn net_resolution(&self) -> crate::ast::NetResolution {
        self.net_resolution
    }

    pub(crate) fn with_net_resolution(mut self, resolution: crate::ast::NetResolution) -> Self {
        self.net_resolution = resolution;
        self
    }

    /// The authored net-type identity of the net (IEEE 1800-2023 6.6, 23.3.2.3).
    pub fn net_kind(&self) -> crate::ast::NetKind {
        self.net_kind
    }

    pub(crate) fn with_net_kind(mut self, kind: crate::ast::NetKind) -> Self {
        self.net_kind = kind;
        self
    }
}

impl Port {
    pub(crate) fn new(name: String, direction: PortDirection, r#type: Type, is_net: bool) -> Self {
        Self {
            tran_links: Vec::new(),
            clocking_input: None,
            name,
            direction,
            r#type,
            is_const: false,
            is_net,
            unresolved_net: false,
            net_resolution: crate::ast::NetResolution::Wire,
            net_kind: crate::ast::NetKind::Wire,
            default: None,
            pattern_target: None,
            site: None,
        }
    }

    pub(crate) fn with_site(mut self, site: Option<&SourceSpan>) -> Self {
        self.site = site.cloned();
        self
    }

    pub fn site(&self) -> Option<&SourceSpan> {
        self.site.as_ref()
    }

    /// Passive switches solved at the connected nets in the caller (28.8).
    pub fn tran_links(&self) -> &[TranLink] {
        &self.tran_links
    }

    pub(crate) fn with_pattern_target(mut self, target: Option<crate::ast::Type>) -> Self {
        self.pattern_target = target;
        self
    }

    /// Bind an aggregate pattern as independently typed values for the leaf
    /// ports, in the types of `design`: the design whose analysis published
    /// the port, which bound its type there.
    pub fn bind_structure_pattern(
        &self,
        pattern: &crate::ast::BoundPattern,
        design: &mut crate::Design,
    ) -> Result<Vec<Expr>, crate::AnalyzerError> {
        let target = self.pattern_target.as_ref().ok_or_else(|| {
            crate::AnalyzerError::Unsupported("unpacked structure port pattern type".into())
        })?;
        pattern.bind_structure_port(target, design)
    }

    /// Bind caller-owned pattern values in this specialized port's type, in
    /// the types of `design` (see [`Self::bind_structure_pattern`]).
    pub fn bind_pattern(
        &self,
        pattern: &crate::ast::BoundPattern,
        design: &mut crate::Design,
    ) -> Result<Expr, crate::AnalyzerError> {
        let target = self.pattern_target.as_ref().ok_or_else(|| {
            crate::AnalyzerError::Unsupported("assignment pattern port type".into())
        })?;
        pattern.bind_port(target, design)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn direction(&self) -> PortDirection {
        self.direction
    }

    pub(crate) fn with_const(mut self, is_const: bool) -> Self {
        self.is_const = is_const;
        self
    }

    /// Whether this is a `const ref` port.
    pub fn is_const(&self) -> bool {
        self.is_const
    }

    pub fn r#type(&self) -> &Type {
        &self.r#type
    }

    /// The input skew if this declaration carries a clocking block sample.
    pub fn clocking_input(&self) -> Option<ClockingInputSkew> {
        self.clocking_input
    }

    pub fn is_net(&self) -> bool {
        self.is_net
    }

    /// Whether this is a generic interconnect port (6.6.8).
    pub fn is_interconnect(&self) -> bool {
        self.is_net && self.net_resolution == crate::ast::NetResolution::Interconnect
    }

    /// Whether this is an unresolved, single-driver `uwire` net (6.6.2).
    pub fn is_unresolved_net(&self) -> bool {
        self.unresolved_net
    }

    pub(crate) fn with_unresolved_net(mut self, unresolved: bool) -> Self {
        self.unresolved_net = unresolved;
        self
    }

    /// How several drivers of the net combine (IEEE 1800-2023 6.6).
    pub fn net_resolution(&self) -> crate::ast::NetResolution {
        self.net_resolution
    }

    pub(crate) fn with_net_resolution(mut self, resolution: crate::ast::NetResolution) -> Self {
        self.net_resolution = resolution;
        self
    }

    /// The authored net-type identity of the port's net (IEEE 1800-2023 6.6, 23.3.2.3).
    pub fn net_kind(&self) -> crate::ast::NetKind {
        self.net_kind
    }

    pub(crate) fn with_net_kind(mut self, kind: crate::ast::NetKind) -> Self {
        self.net_kind = kind;
        self
    }

    pub(crate) fn with_default(mut self, default: Option<ConstExpr>) -> Self {
        self.default = default;
        self
    }

    pub fn default(&self) -> Option<&ConstExpr> {
        self.default.as_ref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    enclosing: Option<Arc<ast::EnclosingScope>>,
    defparams: Option<Box<ast::Defparams>>,
    module_name: String,
    name: String,
    parameter_names: Vec<String>,
    parameter_overrides: Vec<ParameterOverride>,
    condition: Option<ConstExpr>,
    port_names: Vec<String>,
    port_connections: Vec<PortConnection>,
    /// The declared `[left:right]` bounds of an instance array.
    array_range: Option<(i128, i128)>,
    interface_actuals: crate::ir::InterfaceActuals,
}

impl Instance {
    pub(crate) fn new(
        module_name: String,
        name: String,
        parameter_names: Vec<String>,
        parameter_overrides: Vec<ParameterOverride>,
        condition: Option<ConstExpr>,
        port_names: Vec<String>,
        port_connections: Vec<PortConnection>,
        array_range: Option<(i128, i128)>,
    ) -> Self {
        Self {
            module_name,
            name,
            parameter_names,
            parameter_overrides,
            condition,
            port_names,
            port_connections,
            array_range,
            defparams: None,
            enclosing: None,
            interface_actuals: crate::ir::InterfaceActuals::default(),
        }
    }

    pub(crate) fn with_defparams(mut self, bindings: Option<Box<ast::Defparams>>) -> Self {
        self.defparams = bindings;
        self
    }

    /// Downward parameter overrides and their precedence (23.10.1, 33.4.3).
    pub fn defparams(&self) -> Option<&ast::Defparams> {
        self.defparams.as_deref()
    }

    pub(crate) fn with_enclosing(mut self, enclosing: Option<Arc<ast::EnclosingScope>>) -> Self {
        self.enclosing = enclosing;
        self
    }

    /// Constants and types of the module enclosing this nested declaration.
    pub fn enclosing(&self) -> Option<&Arc<ast::EnclosingScope>> {
        self.enclosing.as_ref()
    }

    pub(crate) fn with_interface_actuals(mut self, actuals: crate::ir::InterfaceActuals) -> Self {
        self.interface_actuals = actuals;
        self
    }

    /// The interface instance or port of the instantiating module that each
    /// interface port of the child is connected to, as handles spell them
    /// (the child's port, the actual): what `%m` in a subroutine the port
    /// imports names (see [`celox_design::SiteHomes::ports`]). Ports that
    /// are arrays are not listed.
    pub fn interface_actuals(&self) -> &[(String, String)] {
        &self.interface_actuals.scalar
    }

    /// The child port name and the actual interface handles of each
    /// interface array connection, in declaration order.
    pub fn interface_array_actuals(&self) -> &[(String, Vec<String>)] {
        &self.interface_actuals.arrays
    }

    /// The number of elements of an instance array, if this is one.
    pub fn array_len(&self) -> Option<usize> {
        self.array_range
            .and_then(|(left, right)| usize::try_from(left.abs_diff(right)).ok()?.checked_add(1))
    }

    /// The declared `[left:right]` bounds of an instance array, if this is one.
    pub fn array_range(&self) -> Option<(i128, i128)> {
        self.array_range
    }

    pub fn module_name(&self) -> &str {
        &self.module_name
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn parameter_names(&self) -> &[String] {
        &self.parameter_names
    }

    pub fn parameter_overrides(&self) -> &[ParameterOverride] {
        &self.parameter_overrides
    }

    pub fn condition(&self) -> Option<&ConstExpr> {
        self.condition.as_ref()
    }

    pub fn port_names(&self) -> &[String] {
        &self.port_names
    }

    pub fn port_connections(&self) -> &[PortConnection] {
        &self.port_connections
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterOverride {
    name: String,
    value: Option<ConstExpr>,
    bound_type: Option<crate::ast::Type>,
    bound_pattern: Option<crate::ast::BoundPattern>,
}

impl ParameterOverride {
    pub(crate) fn new(
        name: String,
        value: Option<ConstExpr>,
        bound_type: Option<crate::ast::Type>,
        bound_pattern: Option<crate::ast::BoundPattern>,
    ) -> Self {
        Self {
            name,
            value,
            bound_type,
            bound_pattern,
        }
    }

    /// A constant assignment pattern, evaluated in the caller scope.
    pub fn bound_pattern(&self) -> Option<&crate::ast::BoundPattern> {
        self.bound_pattern.as_ref()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn value(&self) -> Option<&ConstExpr> {
        self.value.as_ref()
    }

    /// The data type resolved in the instantiating scope.
    pub fn bound_type(&self) -> Option<&crate::ast::Type> {
        self.bound_type.as_ref()
    }
}

/// The type of an unpacked-union port actual in the design's published type table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnionPortType(pub(crate) crate::ast::semantic_types::TyId);

/// The fixed array type of a record port actual in the published type table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordArrayPortType(pub(crate) crate::ast::semantic_types::TyId);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortConnection {
    formal: String,
    actual: String,
    actual_expr: Option<Expr>,
    implicit: bool,
    bound_pattern: Option<crate::ast::BoundPattern>,
    pub(crate) union_actual: Option<UnionPortType>,
    pub(crate) record_array: Option<RecordArrayPortType>,
    array_operand: Option<ArrayAssignmentOperand>,
}

/// The type information needed to detect packed-to-unpacked compatibility
/// extensions after the connected module's ports have been specialized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrayAssignmentValue {
    Packed(u128),
    PackedConcat {
        bits: u128,
        parts: u128,
    },
    UnbasedFill,
    FixedUnpacked {
        bits: u128,
        packed_elements: Option<u128>,
    },
}

impl ArrayAssignmentValue {
    /// Whether this assignment relies on the whole-array packed copy or fill.
    pub fn uses_packed_to_unpacked_extension(self, target: Self) -> bool {
        let Self::FixedUnpacked {
            bits,
            packed_elements,
        } = target
        else {
            return false;
        };
        match self {
            Self::Packed(width) => width == bits,
            // A concatenation of packed values can supply one packed
            // element per operand in an unpacked array concatenation (10.10).
            Self::PackedConcat { bits: width, parts } => {
                width == bits && packed_elements != Some(parts)
            }
            Self::UnbasedFill => true,
            Self::FixedUnpacked { .. } => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArrayAssignmentOperand {
    pub value: ArrayAssignmentValue,
    pub site: Option<SourceSpan>,
}

impl PortConnection {
    pub(crate) fn new(
        formal: String,
        actual: String,
        actual_expr: Option<Expr>,
        bound_pattern: Option<crate::ast::BoundPattern>,
        array_operand: Option<ArrayAssignmentOperand>,
    ) -> Self {
        Self {
            formal,
            actual,
            actual_expr,
            implicit: false,
            bound_pattern,
            array_operand,
            union_actual: None,
            record_array: None,
        }
    }

    pub(crate) fn with_implicit(mut self, implicit: bool) -> Self {
        self.implicit = implicit;
        self
    }

    /// Whether this connection was authored as an implicit named (`.name`)
    /// or wildcard (`.*`) port connection (IEEE 1800-2023 23.3.2.3–23.3.2.4).
    pub fn is_implicit(&self) -> bool {
        self.implicit
    }

    /// An untyped assignment pattern with caller-owned values. The receiving
    /// port supplies its element types after parameter specialization.
    pub fn bound_pattern(&self) -> Option<&crate::ast::BoundPattern> {
        self.bound_pattern.as_ref()
    }

    pub fn formal(&self) -> &str {
        &self.formal
    }

    pub fn actual(&self) -> &str {
        &self.actual
    }

    pub fn actual_expr(&self) -> Option<&Expr> {
        self.actual_expr.as_ref()
    }

    pub fn unpacked_union_actual(&self) -> Option<UnionPortType> {
        self.union_actual
    }

    pub fn fixed_record_array_actual(&self) -> Option<RecordArrayPortType> {
        self.record_array
    }

    pub fn array_assignment_operand(&self) -> Option<&ArrayAssignmentOperand> {
        self.array_operand.as_ref()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortDirection {
    Input,
    Output,
    Inout,
    Ref,
    Unspecified,
}

impl From<ast::PortDirection> for PortDirection {
    fn from(direction: ast::PortDirection) -> Self {
        match direction {
            ast::PortDirection::Input => PortDirection::Input,
            ast::PortDirection::Output => PortDirection::Output,
            ast::PortDirection::Inout => PortDirection::Inout,
            ast::PortDirection::Ref => PortDirection::Ref,
            ast::PortDirection::Unspecified => PortDirection::Unspecified,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Type {
    structure: Option<std::sync::Arc<StructureType>>,
    tagged_identity: Option<String>,
    unpacked_union: bool,
    kind: TypeKind,
    is_signed: bool,
    packed_ranges: Vec<PackedRange>,
    unpacked_ranges: Vec<UnpackedRange>,
    resolved_width: Option<usize>,
    /// The bounds of `packed_ranges` as the analysis's type table resolved
    /// them, outermost first; `None` for a type built without the table.
    packed_bounds: Option<Box<[(i128, i128)]>>,
    signed_element_depth: Option<usize>,
    class: Option<String>,
    /// A `chandle`, held as 64 bits (IEEE 1800-2023 6.14).
    chandle: bool,
    /// The type of an associative or dynamic array or of a queue, whose
    /// variable holds the handle of the container.
    container: Option<std::sync::Arc<ast::Type>>,
    /// Set on a wrapper formal only, never on the underlying SV declaration.
    dpi_formal: ast::DpiFormal,
    /// The declared type of a packed structure or union, or of a packed
    /// array of them, whose members a name of the variable from another
    /// scope selects (IEEE 1800-2023 7.2, 23.6).
    packed_structure: Option<std::sync::Arc<ast::Type>>,
    /// The declared type of an enumeration, or of a packed array of them,
    /// whose named values a name of the variable from another scope has
    /// (IEEE 1800-2023 6.19, 23.6).
    enumeration: Option<std::sync::Arc<ast::Type>>,
    /// The interned semantic type in [`crate::Design`]'s `TyTable`, if bound.
    semantic: Option<crate::ast::semantic_types::TyId>,
}

impl PartialEq for Type {
    fn eq(&self, other: &Self) -> bool {
        self.structure == other.structure
            && self.tagged_identity == other.tagged_identity
            && self.kind == other.kind
            && self.is_signed == other.is_signed
            && self.packed_ranges == other.packed_ranges
            && self.unpacked_ranges == other.unpacked_ranges
            && self.resolved_width == other.resolved_width
            && self.packed_bounds == other.packed_bounds
            && self.signed_element_depth == other.signed_element_depth
            && self.class == other.class
            && self.chandle == other.chandle
            && self.container == other.container
            && self.dpi_formal == other.dpi_formal
            && self.packed_structure == other.packed_structure
            && self.enumeration == other.enumeration
    }
}

impl Eq for Type {}

/// Shared metadata, allocated only for unpacked structure types. Ordinary
/// scalar types and cloning their declarations do not copy a member layout.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StructureType {
    identity: String,
    leaves: Vec<(String, Type)>,
}

impl Type {
    /// The declared type of a packed structure or union, or of a packed
    /// array of them (see [`ast::Type::with_members_of`]).
    pub fn packed_structure(&self) -> Option<&ast::Type> {
        self.packed_structure.as_deref()
    }

    /// The declared type of an enumeration, or of a packed array of them
    /// (see [`ast::Type::with_enumeration_of`]).
    pub fn enumeration(&self) -> Option<&ast::Type> {
        self.enumeration.as_deref()
    }

    /// Nominal element type and dimension lengths for comparing fixed
    /// arrays of unpacked structures (6.22.2, 7.6). A uniform integral
    /// array has a flat layout. Other records use a heap sequence.
    pub fn fixed_record_array(&self) -> Option<(&str, Vec<u128>)> {
        if !self.unpacked_ranges().is_empty() {
            let identity = self.structure_identity()?;
            let lengths = self
                .unpacked_ranges()
                .iter()
                .map(|range| {
                    let (left, right) = range.resolved_bounds()?;
                    left.abs_diff(right).checked_add(1)
                })
                .collect::<Option<Vec<_>>>()?;
            return Some((identity, lengths));
        }
        let mut ty = self.container()?;
        let mut lengths = Vec::new();
        while let Some((bounds, element)) = ty.sequence_dimension() {
            let (left, right) = bounds?;
            lengths.push(left.abs_diff(right).checked_add(1)?);
            ty = element;
        }
        Some((ty.structure_identity()?, lengths))
    }

    /// Nominal identity of a non-storage unpacked structure declaration.
    pub fn structure_identity(&self) -> Option<&str> {
        self.structure
            .as_ref()
            .map(|structure| structure.identity.as_str())
    }

    /// Leaf member paths and types in declaration order. Each leaf has its own storage.
    pub fn structure_leaves(&self) -> &[(String, Type)] {
        self.structure
            .as_ref()
            .map_or(&[], |structure| structure.leaves.as_slice())
    }

    /// Whether the type is a `chandle`, which other analyses of names of
    /// this signal must keep (see [`crate::ast::Type::with_chandle`]).
    pub fn is_chandle(&self) -> bool {
        self.chandle
    }

    pub(crate) fn with_dpi_formal(mut self, formal: ast::DpiFormal) -> Self {
        self.dpi_formal = formal;
        self
    }

    /// Preserve how the wrapper passes this parameter when binding a
    /// call from another instance. Its SV type alone only describes the
    /// element of an open array, or the value of a hidden argument.
    pub fn dpi_formal(&self) -> ast::DpiFormal {
        self.dpi_formal
    }

    /// A fixed-size DPI argument whose wrapper can forward a sequence
    /// directly to a helper import for conversion to C layout.
    pub fn is_dpi_sized_formal(&self) -> bool {
        self.dpi_formal.sized
    }

    /// An output or inout value of a generated DPI wrapper.
    pub fn is_dpi_scalar_output(&self) -> bool {
        self.dpi_formal.scalar_output
    }

    /// The number of unpacked dimensions forwarded by a DPI wrapper.
    /// An unsized packed argument alone has rank zero.
    pub fn dpi_open_rank(&self) -> Option<usize> {
        self.dpi_formal.open_rank()
    }

    pub(crate) fn semantic_type(&self) -> Option<crate::ast::semantic_types::TyId> {
        self.semantic
    }

    /// The type of the container a variable of this type holds the handle
    /// of, as its declaration gives it; analyses of names that denote the
    /// variable from other scopes must keep it.
    pub fn container(&self) -> Option<&ast::Type> {
        self.container.as_deref()
    }

    /// How many leading packed dimensions select an element of a signed
    /// named type (IEEE 1800-2023 7.4.1).
    pub fn signed_element_depth(&self) -> Option<usize> {
        self.signed_element_depth
    }

    /// Whether this value is a plain unpacked union (IEEE 1800-2023 7.3).
    pub fn is_unpacked_union(&self) -> bool {
        self.unpacked_union
    }

    /// Semantic type of an untagged unpacked union, including any fixed array dimensions.
    pub fn unpacked_union_port_type(&self) -> Option<UnionPortType> {
        self.packed_structure()?.plain_union_identity()?;
        self.semantic.map(UnionPortType)
    }

    /// The initial stored value of this union, or a fixed-size array of it (7.3).
    pub fn union_initial_value(&self, width: usize) -> Option<typecheck::IntegralLiteral> {
        self.packed_structure()?.union_initial_value(width)
    }

    /// Whether the first member of an unpacked union defaults to zero (7.3).
    pub fn union_has_zero_default(&self) -> bool {
        self.resolved_width
            .and_then(|width| self.union_initial_value(width))
            .is_some_and(|initial| {
                initial.value == Default::default() && initial.mask == Default::default()
            })
    }

    /// Nominal identity of a tagged union, retained for port type checking.
    pub fn tagged_identity(&self) -> Option<&str> {
        self.tagged_identity.as_deref()
    }

    pub fn kind(&self) -> TypeKind {
        self.kind
    }

    /// The class of an object handle type.
    pub fn class(&self) -> Option<&str> {
        self.class.as_deref()
    }

    pub fn is_signed(&self) -> bool {
        self.is_signed
    }

    pub fn packed_ranges(&self) -> &[PackedRange] {
        &self.packed_ranges
    }

    pub fn unpacked_ranges(&self) -> &[UnpackedRange] {
        &self.unpacked_ranges
    }

    pub fn resolved_width(&self) -> Option<usize> {
        self.resolved_width
    }

    /// The bounds of [`Self::packed_ranges`], outermost first, as the
    /// analysis resolved them in its type table: the ranges may name
    /// constants of scopes, such as a package, that a consumer of the IR
    /// does not have.
    pub fn packed_bounds(&self) -> Option<&[(i128, i128)]> {
        self.packed_bounds.as_deref()
    }

    /// This type with its packed and unpacked bounds evaluated by `bound` in
    /// the scope that declares it, as literals, so that another scope, whose
    /// constants differ, can declare a variable of it (see
    /// [`Module::import_subroutines`]). `None` if a bound does not evaluate.
    pub fn with_literal_bounds(&self, bound: &dyn Fn(&ConstExpr) -> Option<i128>) -> Option<Self> {
        let literal = |value: i128| ConstExpr::Literal(value.to_string());
        let packed = match self.packed_bounds() {
            Some(bounds) => bounds.to_vec(),
            None => self
                .packed_ranges
                .iter()
                .map(|range| Some((bound(range.left())?, bound(range.right())?)))
                .collect::<Option<Vec<_>>>()?,
        };
        let mut ty = self.clone();
        ty.packed_ranges = packed
            .iter()
            .map(|&(left, right)| PackedRange::new(literal(left), literal(right)))
            .collect();
        ty.packed_bounds = Some(packed.into_boxed_slice());
        for range in &mut ty.unpacked_ranges {
            let (left, right) = match range.resolved_bounds {
                Some(bounds) => bounds,
                None => (bound(&range.left)?, bound(&range.right)?),
            };
            range.left = literal(left);
            range.right = literal(right);
            range.resolved_bounds = Some((left, right));
        }
        Some(ty)
    }

    /// This type with resolved packed bounds `bounds` (see
    /// [`Self::packed_bounds`]), when there is one per packed range.
    pub(crate) fn with_packed_bounds(mut self, bounds: Option<Vec<(i128, i128)>>) -> Self {
        self.packed_bounds = bounds
            .filter(|bounds| bounds.len() == self.packed_ranges.len())
            .map(Vec::into_boxed_slice);
        self
    }

    /// Preserve resolved layout while rebinding names in declaration contracts.
    pub(crate) fn map_range_expressions(
        mut self,
        mut map: impl FnMut(ConstExpr) -> ConstExpr,
    ) -> Self {
        for range in &mut self.packed_ranges {
            range.left = map(range.left.clone());
            range.right = map(range.right.clone());
        }
        for range in &mut self.unpacked_ranges {
            range.left = map(range.left.clone());
            range.right = map(range.right.clone());
        }
        self
    }

    pub(crate) fn has_symbolic_ranges(
        &self,
        functions: &crate::ast::const_functions::ConstantFunctions,
    ) -> bool {
        let values = fxhash::FxHashMap::default();
        let constants = crate::ast::const_functions::Environment {
            constants: &values,
            functions,
        };
        self.packed_ranges.iter().any(|range| {
            typecheck::eval_const_expr_in_env(range.left(), &constants).is_none()
                || typecheck::eval_const_expr_in_env(range.right(), &constants).is_none()
        }) || self.unpacked_ranges.iter().any(|range| {
            typecheck::eval_const_expr_in_env(range.left(), &constants).is_none()
                || typecheck::eval_const_expr_in_env(range.right(), &constants).is_none()
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeKind {
    Real,
    Shortreal,
    /// IEEE 1800-2023 6.16: a dynamically sized string, held as a heap handle.
    String,
    /// IEEE 1800-2023 8.4: a handle of a class object.
    Object,
    /// A scheduler-owned process reference (9.7), independent of the heap.
    Process,
    /// A handle of the synchronization object of a named event (15.5), or
    /// `null`.
    Event,
    Bit,
    Logic,
    Reg,
    Implicit,
}

impl Type {
    /// `bit [width - 1:0]`.
    fn bits(width: usize) -> Self {
        Self {
            structure: None,
            tagged_identity: None,
            unpacked_union: false,
            kind: TypeKind::Bit,
            is_signed: false,
            packed_ranges: vec![PackedRange::new(
                ConstExpr::Literal((width - 1).to_string()),
                ConstExpr::Literal("0".to_string()),
            )],
            unpacked_ranges: Vec::new(),
            resolved_width: Some(width),
            packed_bounds: Some(Box::new([(width as i128 - 1, 0)])),
            signed_element_depth: None,
            class: None,
            chandle: false,
            container: None,
            dpi_formal: ast::DpiFormal::default(),
            packed_structure: None,
            enumeration: None,
            semantic: None,
        }
    }

    pub(crate) fn from_ast(
        r#type: ast::Type,
        constants: &dyn typecheck::ConstantEnvironment,
        resolve: &mut dyn FnMut(
            &ast::Type,
        )
            -> (Option<String>, Option<crate::ast::semantic_types::TyId>),
    ) -> Self {
        let structure = r#type.structure_identity().map(|identity| {
            std::sync::Arc::new(StructureType {
                identity: identity.to_owned(),
                leaves: r#type
                    .structure_leaves()
                    .into_iter()
                    .map(|(name, ty)| (name, Self::from_ast(ty, constants, resolve)))
                    .collect(),
            })
        });
        let unpacked_union = r#type.is_unpacked_union();
        let tagged_identity = r#type.tagged_identity().map(str::to_owned);
        let kind = r#type.kind().into();
        let is_signed = r#type.is_signed();
        let (class, semantic) = resolve(&r#type);
        let signed_element_depth = r#type.signed_element_depth();
        let chandle = r#type.is_chandle();
        // The declaration's bounds, resolved where its constant functions
        // are known: a name of the variable from another scope takes the
        // type with these bounds.
        let container = r#type.is_container().then(|| {
            std::sync::Arc::new(
                r#type
                    .with_resolved_container_bounds(&|expr| {
                        typecheck::eval_const_expr_in_env(expr, constants)
                    })
                    .unwrap_or_else(|| r#type.clone()),
            )
        });
        let packed_structure = (r#type.has_packed_members() && container.is_none())
            .then(|| std::sync::Arc::new(r#type.clone()));
        let enumeration = (r#type.has_enumeration() && container.is_none())
            .then(|| std::sync::Arc::new(r#type.clone()));
        let (packed_ranges, unpacked_ranges, resolved_width) = convert_type(r#type, constants);
        Self {
            structure,
            tagged_identity,
            unpacked_union,
            kind,
            is_signed,
            packed_ranges,
            unpacked_ranges,
            resolved_width,
            packed_bounds: None,
            signed_element_depth,
            class,
            chandle,
            container,
            dpi_formal: ast::DpiFormal::default(),
            packed_structure,
            enumeration,
            semantic,
        }
    }
}

fn convert_type(
    r#type: ast::Type,
    constants: &dyn typecheck::ConstantEnvironment,
) -> (Vec<PackedRange>, Vec<UnpackedRange>, Option<usize>) {
    let packed_ranges: Vec<_> = r#type
        .packed_ranges()
        .iter()
        .map(|range| PackedRange::new(range.left().clone(), range.right().clone()))
        .collect();
    let unpacked_ranges: Vec<_> = r#type
        .unpacked_ranges()
        .iter()
        .map(|range| {
            let left = range.left().clone();
            let right = range.right().clone();
            let resolved_bounds = typecheck::eval_const_expr_in_env(&left, constants)
                .zip(typecheck::eval_const_expr_in_env(&right, constants));
            UnpackedRange {
                left,
                right,
                resolved_bounds,
            }
        })
        .collect();
    let packed_width = typecheck::resolve_packed_width_in_env(&packed_ranges, constants);
    let unpacked_width = unpacked_ranges.iter().try_fold(1usize, |acc, range| {
        let (left, right) = range.resolved_bounds()?;
        let width = usize::try_from(left.abs_diff(right)).ok()?.checked_add(1)?;
        acc.checked_mul(width)
    });
    let resolved_width = packed_width.and_then(|width| width.checked_mul(unpacked_width?));
    (packed_ranges, unpacked_ranges, resolved_width)
}

impl From<ast::TypeKind> for TypeKind {
    fn from(kind: ast::TypeKind) -> Self {
        match kind {
            ast::TypeKind::Real => TypeKind::Real,
            ast::TypeKind::Shortreal => TypeKind::Shortreal,
            ast::TypeKind::String => TypeKind::String,
            ast::TypeKind::Object => TypeKind::Object,
            ast::TypeKind::Process => TypeKind::Process,
            ast::TypeKind::Event => TypeKind::Event,
            // The IR keeps a chandle as its bits, marked by its own flag
            // (`Type::is_chandle`).
            ast::TypeKind::Chandle | ast::TypeKind::Bit => TypeKind::Bit,
            ast::TypeKind::Logic => TypeKind::Logic,
            ast::TypeKind::Reg => TypeKind::Reg,
            ast::TypeKind::Implicit => TypeKind::Implicit,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackedRange {
    left: ConstExpr,
    right: ConstExpr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnpackedRange {
    left: ConstExpr,
    right: ConstExpr,
    resolved_bounds: Option<(i128, i128)>,
}

impl UnpackedRange {
    /// Bounds evaluated in the declaring scope, including its constant
    /// functions. The original expressions remain available for contracts
    /// that must be specialized again with different parameters.
    pub fn resolved_bounds(&self) -> Option<(i128, i128)> {
        self.resolved_bounds
    }

    pub fn left(&self) -> &ConstExpr {
        &self.left
    }

    pub fn right(&self) -> &ConstExpr {
        &self.right
    }
}

impl PackedRange {
    pub(crate) fn new(left: ConstExpr, right: ConstExpr) -> Self {
        Self { left, right }
    }

    pub fn left(&self) -> &ConstExpr {
        &self.left
    }

    pub fn right(&self) -> &ConstExpr {
        &self.right
    }
}

// Selection bounds and generate expressions retain their syntax and
// call sites throughout analysis. Moving them to the IR needs no tree walk.
pub use crate::ast::{BinaryOp, ConstExpr, UnaryOp};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignment {
    lhs: LValue,
    rhs: Expr,
}

impl Assignment {
    pub(crate) fn new(lhs: LValue, rhs: Expr) -> Self {
        Self { lhs, rhs }
    }

    pub fn lhs(&self) -> &str {
        self.lhs.name()
    }

    pub fn lhs_value(&self) -> &LValue {
        &self.lhs
    }

    pub fn rhs(&self) -> &Expr {
        &self.rhs
    }
}

/// The bits `lsb..=msb` of a variable that a run-time select stays within:
/// those of the packed structure member or the array element the select is
/// written on. The select's positions count from bit 0 of the variable, as
/// those of a constant select of the member do; what it selects outside the
/// window reads X and is not written (IEEE 1800-2023 11.5.1), as outside a
/// vector.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SelectWindow {
    pub lsb: u32,
    pub msb: u32,
    /// For the member or bits of an array element at a run-time index: the
    /// position of the element's bit 0, which `lsb` and `msb` then count
    /// from; past the variable for an index outside the array.
    pub at: Option<Box<ConstExpr>>,
}

impl SelectWindow {
    /// The constant window of bits `lsb..=msb` of the variable.
    pub fn bits(lsb: u32, msb: u32) -> Self {
        Self { lsb, msb, at: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LValue {
    Ident(String),
    Select {
        name: String,
        msb: ConstExpr,
        lsb: ConstExpr,
        array_slice_width: Option<Box<ConstExpr>>,
        array_slice_reversed: bool,
        /// The bits of the variable a run-time select stays within: those of
        /// the structure member it is written on (see [`SelectWindow`]).
        window: Option<SelectWindow>,
    },
}

impl LValue {
    pub fn name(&self) -> &str {
        match self {
            LValue::Ident(name) | LValue::Select { name, .. } => name,
        }
    }
}

// A continuous driver often has two identical trees, one for execution
// and one for the public assignment slice. Keep the original statements
// alive even if a specialization later rewrites the executable body.
#[derive(Debug, Clone)]
enum ProcessAssignments {
    Explicit(Vec<Assignment>),
    FromBody {
        body: Arc<Vec<Stmt>>,
        #[expect(
            clippy::disallowed_types,
            reason = "lowering workers may request the same process-local immutable slice"
        )]
        view: std::sync::OnceLock<Vec<Assignment>>,
    },
}

impl ProcessAssignments {
    fn collect(body: &[Stmt]) -> Vec<Assignment> {
        body.iter()
            .map(|stmt| {
                // Checked against the authored assignments before converting the AST.
                let Stmt::Assign {
                    lhs,
                    rhs,
                    nonblocking: false,
                } = stmt
                else {
                    unreachable!()
                };
                Assignment::new(lhs.clone(), rhs.clone())
            })
            .collect()
    }

    fn as_slice(&self) -> &[Assignment] {
        match self {
            Self::Explicit(values) => values,
            Self::FromBody { body, view } => view.get_or_init(|| Self::collect(body)),
        }
    }

    fn make_mut(&mut self) -> &mut [Assignment] {
        if let Self::FromBody { body, view } = self {
            *self = Self::Explicit(view.take().unwrap_or_else(|| Self::collect(body)));
        }
        let Self::Explicit(values) = self else {
            unreachable!()
        };
        values
    }
}

// Equality is independent of which views have been requested.
impl PartialEq for ProcessAssignments {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}
impl Eq for ProcessAssignments {}

/// Identity in a specialized module before any scheduling decisions.
/// Several distinct processes can originate from one module item, with
/// the same creation order. Changing a process's kind preserves its ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProcessId(usize);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CombProcess {
    process_id: ProcessId,
    creation_order: usize,
    site: Option<SourceSpan>,
    /// Where an `always` procedure is written, for diagnostics about it as
    /// a process.
    process_site: Option<ProcessSite>,
    kind: CombProcessKind,
    condition: Option<ConstExpr>,
    assignments: Arc<ProcessAssignments>,
    body: Arc<Vec<Stmt>>,
    sensitivity_body: Vec<Stmt>,
    explicit_sensitivity: Option<Vec<EventItem>>,
    drive_strength: Option<DriveStrength>,
    three_state_gate: bool,
}

/// The strengths a driver drives its 0 and its 1 with (IEEE 1800-2023
/// 28.11, Table 28-7): 7 for supply, 6 strong, 5 pull, 3 weak and 0 high
/// impedance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DriveStrength {
    pub zero: u8,
    pub one: u8,
}

impl DriveStrength {
    /// The strength of a driver that states none (28.3.2, 10.3.4).
    pub const STRONG: Self = Self { zero: 6, one: 6 };
    /// Pull strength on both polarities (28.11, Table 28-7).
    pub const PULL: Self = Self { zero: 5, one: 5 };
    pub(crate) const SUPPLY: Self = Self { zero: 7, one: 7 };
}

impl CombProcess {
    pub fn site(&self) -> Option<&SourceSpan> {
        self.site.as_ref()
    }

    /// Whether the continuous assignment or gate states a drive strength
    /// (IEEE 1800-2023 10.3.4, 28.11).
    pub fn has_drive_strength(&self) -> bool {
        self.drive_strength.is_some()
    }

    /// The drive strength the continuous assignment or gate states.
    pub fn drive_strength(&self) -> Option<DriveStrength> {
        self.drive_strength
    }

    /// Whether the process drives a three-state logic gate or MOS switch.
    /// A plain mux per bit with a disabled Z arm marks an undelayed
    /// buffer or inverter whose L/H outputs resolve by strength (28.12.2).
    pub fn is_three_state_gate(&self) -> bool {
        self.three_state_gate
    }

    /// Where an `always` procedure is written, as a process.
    pub fn process_site(&self) -> Option<&ProcessSite> {
        self.process_site.as_ref()
    }

    /// Reads removed from executable branches still affect implicit sensitivity.
    pub fn sensitivity_body(&self) -> &[Stmt] {
        &self.sensitivity_body
    }

    /// The authored level-sensitive list of a process lowered to combinational logic.
    pub fn explicit_sensitivity(&self) -> Option<&[EventItem]> {
        self.explicit_sensitivity.as_deref()
    }

    /// Identity assigned before selecting a representation for this process.
    pub fn process_id(&self) -> ProcessId {
        self.process_id
    }

    /// Position among elaborated module items, shared across process kinds.
    pub fn creation_order(&self) -> usize {
        self.creation_order
    }

    pub(crate) fn new(
        kind: CombProcessKind,
        condition: Option<ConstExpr>,
        // None means the blocking statements are the assignments. Some([])
        // is an empty authored list, even if the body contains assignments.
        assignments: Option<Vec<Assignment>>,
        body: Vec<Stmt>,
    ) -> Self {
        let body = Arc::new(body);
        let assignments = match assignments {
            Some(values) => ProcessAssignments::Explicit(values),
            None => ProcessAssignments::FromBody {
                body: body.clone(),
                view: Default::default(),
            },
        };
        Self {
            process_id: ProcessId(0),
            creation_order: 0,
            site: None,
            process_site: None,
            sensitivity_body: Vec::new(),
            explicit_sensitivity: None,
            drive_strength: None,
            three_state_gate: false,
            kind,
            condition,
            assignments: Arc::new(assignments),
            body,
        }
    }

    /// The statements of an `always_comb` (or `always @*`) process. A
    /// continuous assignment has one blocking assignment statement.
    pub fn body(&self) -> &[Stmt] {
        &self.body
    }

    pub fn kind(&self) -> CombProcessKind {
        self.kind
    }

    pub fn condition(&self) -> Option<&ConstExpr> {
        self.condition.as_ref()
    }

    pub fn assignments(&self) -> &[Assignment] {
        self.assignments.as_slice()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombProcessKind {
    ContinuousAssign,
    AlwaysComb,
    AlwaysLatch,
    AlwaysStar,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfProcess {
    always_ff: bool,
    synthetic: bool,
    process_id: ProcessId,
    creation_order: usize,
    site: Option<ProcessSite>,
    events: Vec<FfEvent>,
    body: Arc<Vec<Stmt>>,
}

impl FfProcess {
    /// Whether the source clock has no uses outside its event control
    /// and assertion statements (IEEE 1800-2023 16.14.6 c.2).
    pub fn clock_only_in_assertions(&self) -> bool {
        matches!(self.events(), [event] if event.only_in_assertions())
    }

    /// Whether the source used the restricted always_ff procedure.
    pub fn is_always_ff(&self) -> bool {
        self.always_ff
    }

    /// A procedure the analysis generates (the sampler of a covergroup's
    /// clocking event), which is no process of the source and so draws no
    /// seed (IEEE 1800-2023 18.14.1).
    pub fn is_synthetic(&self) -> bool {
        self.synthetic
    }

    /// Identity assigned before selecting a representation for this process.
    pub fn process_id(&self) -> ProcessId {
        self.process_id
    }

    /// Position among elaborated module items, shared across process kinds.
    pub fn creation_order(&self) -> usize {
        self.creation_order
    }

    /// Where the procedure is written.
    pub fn site(&self) -> Option<&ProcessSite> {
        self.site.as_ref()
    }

    pub(crate) fn new(events: Vec<FfEvent>, body: Vec<Stmt>) -> Self {
        Self {
            always_ff: false,
            synthetic: false,
            process_id: ProcessId(0),
            creation_order: 0,
            site: None,
            events,
            body: Arc::new(body),
        }
    }

    pub fn events(&self) -> &[FfEvent] {
        &self.events
    }

    pub fn body(&self) -> &[Stmt] {
        &self.body
    }
}

/// A scheduled procedure, including initial/always processes and final procedures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitialProcess {
    assertion_clock_uses: Box<[bool]>,
    process_id: ProcessId,
    creation_order: usize,
    site: Option<ProcessSite>,
    scheduled_edge: bool,
    condition: Option<ConstExpr>,
    body: Vec<Stmt>,
    kind: celox_design::ProcessKind,
    synthetic: bool,
    /// An `always` process: its body runs forever.
    repeats: bool,
    /// See [`InitialProcess::runs_assertion_actions`].
    assertion_actions: bool,
    /// Whether this repeating synthetic monitor snapshots initial signal
    /// values and arms its leading wait at time zero before ordinary `initial`
    /// procedures execute (specify timing checks, sequential UDPs).
    arms_before_initial: bool,
    /// See [`InitialProcess::deadline`].
    deadline: Option<String>,
}

impl InitialProcess {
    /// Whether the source clock has no uses outside its event control
    /// and assertion statements (IEEE 1800-2023 16.14.6 c.2).
    pub fn clock_only_in_assertions(&self) -> bool {
        *self.assertion_clock_uses == [true]
    }

    /// Whether each source edge term occurs only in its event and assertions.
    /// The order is that of the leading wait, even after signal renaming.
    pub fn assertion_clock_uses(&self) -> &[bool] {
        &self.assertion_clock_uses
    }

    /// The variable holding the absolute time, in ticks of the global
    /// precision, until which the process's level waits wait at most
    /// ([`celox_design::ProcessSlots::deadline`]).
    pub fn deadline(&self) -> Option<&str> {
        self.deadline.as_deref()
    }

    /// This process represents an edge procedure requiring host services.
    pub fn is_scheduled_edge(&self) -> bool {
        self.scheduled_edge
    }

    /// Identity assigned before selecting a representation for this process.
    pub fn process_id(&self) -> ProcessId {
        self.process_id
    }

    /// Position among elaborated module items, shared across process kinds.
    pub fn creation_order(&self) -> usize {
        self.creation_order
    }

    /// Where the procedure is written.
    pub fn site(&self) -> Option<&ProcessSite> {
        self.site.as_ref()
    }

    pub(crate) fn new(
        condition: Option<ConstExpr>,
        body: Vec<Stmt>,
        kind: celox_design::ProcessKind,
    ) -> Self {
        Self {
            process_id: ProcessId(0),
            creation_order: 0,
            site: None,
            scheduled_edge: false,
            condition,
            body,
            kind,
            synthetic: false,
            assertion_clock_uses: Box::default(),
            assertion_actions: false,
            arms_before_initial: false,
            deadline: None,
            repeats: false,
        }
    }

    /// The procedure's simulation phase.
    pub fn kind(&self) -> celox_design::ProcessKind {
        self.kind
    }

    /// A final procedure runs once when the simulation finishes (9.2.3).
    pub fn is_final(&self) -> bool {
        self.kind == celox_design::ProcessKind::Final
    }

    /// Compiler-generated storage initialization, without a user static process.
    pub fn is_synthetic(&self) -> bool {
        self.synthetic
    }

    /// Whether this process holds variable declaration initializers, which
    /// run before every `initial` and `always` procedure.
    pub fn is_initializer(&self) -> bool {
        self.kind == celox_design::ProcessKind::Initializer
    }

    /// Whether this is an `always` process, which runs its body forever and
    /// never finishes on its own.
    pub fn repeats(&self) -> bool {
        self.repeats
    }

    /// Whether this process snapshots initial signal values and arms its
    /// leading wait at time zero before ordinary `initial` procedures run.
    pub fn arms_before_initial(&self) -> bool {
        self.arms_before_initial
    }

    /// Whether this process runs the actions of a module's concurrent
    /// assertion (IEEE 1800-2023 16.14): the assertion's process, or the
    /// final procedure that fails the pending attempts of a strong until
    /// property.
    pub fn runs_assertion_actions(&self) -> bool {
        self.assertion_actions
    }

    /// The event list and statement of `always @(list) statement`, when no
    /// list item has an edge.
    pub fn level_sensitive(&self) -> Option<(&[EventItem], &[Stmt])> {
        if !self.repeats || self.scheduled_edge || self.condition.is_some() {
            return None;
        }
        let [
            Stmt::Loop {
                kind: LoopKind::Forever,
                init,
                condition: None,
                step,
                body,
            },
        ] = self.body.as_slice()
        else {
            return None;
        };
        let (Stmt::WaitEvent(items), body) = body.split_first()? else {
            return None;
        };
        (init.is_empty()
            && step.is_empty()
            && items
                .iter()
                .all(|item| item.edge == EventEdge::Any && item.iff.is_none())
            && !leaves_the_process_loop(body))
        .then_some((items.as_slice(), body))
    }

    /// The condition of the enclosing conditional generate block, if any.
    pub fn condition(&self) -> Option<&ConstExpr> {
        self.condition.as_ref()
    }

    pub fn body(&self) -> &[Stmt] {
        &self.body
    }
}

/// Whether `body` has a `break`, `continue` or `return` outside its own
/// loops, which would leave the loop of its `always` process.
fn leaves_the_process_loop(body: &[Stmt]) -> bool {
    body.iter().any(|stmt| match stmt {
        Stmt::Break | Stmt::Continue | Stmt::Return(_) => true,
        Stmt::If {
            then_body,
            else_body,
            ..
        } => leaves_the_process_loop(then_body) || leaves_the_process_loop(else_body),
        Stmt::Case { items, default, .. } => {
            items.iter().any(|item| leaves_the_process_loop(&item.body))
                || default.as_deref().is_some_and(leaves_the_process_loop)
        }
        _ => false,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FfEdge {
    Pos,
    Neg,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfEvent {
    edge: FfEdge,
    signal: String,
    only_in_assertions: bool,
}

impl FfEvent {
    pub(crate) fn new(edge: FfEdge, signal: String) -> Self {
        Self {
            edge,
            signal,
            only_in_assertions: false,
        }
    }

    /// Whether this event's signal occurs outside the event control
    /// only in assertion statements (IEEE 1800-2023 16.14.6 c.2).
    pub fn only_in_assertions(&self) -> bool {
        self.only_in_assertions
    }

    pub fn edge(&self) -> FfEdge {
        self.edge
    }

    pub fn signal(&self) -> &str {
        &self.signal
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    Ident(String),
    Literal(String),
    Select {
        expr: Box<Expr>,
        msb: ConstExpr,
        lsb: ConstExpr,
        signed: bool,
    },
    Concat(Vec<Expr>),
    RepeatConcat {
        count: ConstExpr,
        parts: Vec<Expr>,
    },
    Resize {
        expr: Box<Expr>,
        width: usize,
        signed: bool,
    },
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        left: Box<Expr>,
        op: BinaryOp,
        right: Box<Expr>,
    },
    Mux {
        condition: Box<Expr>,
        then_expr: Box<Expr>,
        else_expr: Box<Expr>,
    },
    Call {
        callee: Callee,
        /// Missing actuals retain their formal slots for declaration-scope defaults.
        args: Vec<Option<Expr>>,
        /// Formal positions in source evaluation/copy-out order; empty means positional.
        arg_order: Vec<usize>,
    },
    /// `expr inside { items }`: true when `expr` matches any item.
    Inside {
        expr: Box<Expr>,
        items: Vec<InsideItem>,
    },
}

impl crate::procedural::VisitFormats for Expr {
    fn visit_formats_mut(
        &mut self,
        f: &mut impl FnMut(&mut crate::system_functions::FormatOptions),
    ) {
        match self {
            Expr::Ident(_) | Expr::Literal(_) => {}
            Expr::Select { expr, .. } | Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => {
                expr.visit_formats_mut(f)
            }
            Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => {
                for part in parts {
                    part.visit_formats_mut(f);
                }
            }
            Expr::Binary { left, right, .. } => {
                left.visit_formats_mut(f);
                right.visit_formats_mut(f);
            }
            Expr::Mux {
                condition,
                then_expr,
                else_expr,
            } => {
                condition.visit_formats_mut(f);
                then_expr.visit_formats_mut(f);
                else_expr.visit_formats_mut(f);
            }
            Expr::Call { callee, args, .. } => {
                if let Some(options) = callee.format_options_mut() {
                    f(options);
                }
                for arg in args.iter_mut().flatten() {
                    arg.visit_formats_mut(f);
                }
            }
            Expr::Inside { expr, items } => {
                expr.visit_formats_mut(f);
                for item in items {
                    match item {
                        InsideItem::Value(value) => value.visit_formats_mut(f),
                        InsideItem::Range { low, high } => {
                            low.visit_formats_mut(f);
                            high.visit_formats_mut(f);
                        }
                    }
                }
            }
        }
    }
}

/// One item of an `inside` set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InsideItem {
    /// A value matched with wildcard equality (`==?`).
    Value(Expr),
    /// An inclusive range `[low:high]`.
    Range { low: Expr, high: Expr },
}

impl InsideItem {
    /// The operand expressions of the item.
    pub fn exprs(&self) -> Vec<&Expr> {
        match self {
            InsideItem::Value(value) => vec![value],
            InsideItem::Range { low, high } => vec![low, high],
        }
    }

    /// Rebuild the item with `f` applied to each operand.
    pub fn map(&self, f: &mut impl FnMut(&Expr) -> Expr) -> InsideItem {
        match self {
            InsideItem::Value(value) => InsideItem::Value(f(value)),
            InsideItem::Range { low, high } => InsideItem::Range {
                low: f(low),
                high: f(high),
            },
        }
    }
}

impl Callee {
    /// Names bound within argument `index` by this operation. A selected
    /// member may itself supply an index (11.5.2). Keep the nested check
    /// intact until its own receiver is available.
    pub fn tagged_bindings(&self, index: usize) -> &'static [&'static str] {
        let Self::Object(op) = self else {
            return &[];
        };
        match (index, op.as_ref()) {
            (1, ObjectOp::TaggedAccess { .. }) => &[TAGGED_VALUE],
            (2, ObjectOp::TaggedEquality { .. }) => &TAGGED_OPERANDS,
            _ => &[],
        }
    }
}

impl Expr {
    /// A virtual interface member access (25.9). Return the receiver and
    /// each pair of instance id and selected value. Only the dispatch
    /// ending in the matching null check denotes an assignable member.
    pub fn virtual_member_read(&self) -> Option<(Self, Vec<(Self, Self)>)> {
        if !matches!(self, Self::Mux { .. }) {
            return None;
        }
        let expr = ast::Expr::from(self.clone());
        let (handle, arms) = ast::virtual_interfaces::read_chain(&expr)?;
        Some((
            handle.clone().into(),
            arms.into_iter()
                .map(|(id, value)| (id.clone().into(), value.clone().into()))
                .collect(),
        ))
    }

    /// The per-instance signals of a single virtual member read (25.9).
    /// Its generated selection and null check are part of one access.
    pub fn virtual_member_signals(&self) -> Option<Vec<String>> {
        if !matches!(self, Self::Mux { .. }) {
            return None;
        }
        let expr = ast::Expr::from(self.clone());
        let (_, arms) = ast::virtual_interfaces::read_chain(&expr)?;
        arms.into_iter()
            .map(|(_, value)| match value {
                ast::Expr::Ident(name) => Some(name.clone()),
                _ => None,
            })
            .collect()
    }

    /// The value of a container handle, discarding captured queue locations.
    pub fn container_value(self) -> Self {
        Self::Call {
            callee: Callee::Object(Box::new(ObjectOp::ContainerValue)),
            args: vec![Some(self)],
            arg_order: Vec::new(),
        }
    }

    /// An unbounded endpoint of an inside range (11.4.13).
    pub fn is_unbounded_endpoint(&self) -> bool {
        matches!(self, Self::Literal(text) if text == "$")
    }

    /// The subscript and replacement byte of a lowered string character write.
    /// A blocking write evaluates the complete `putc` expression. An NBA
    /// samples only these operands and updates the then-current handle.
    pub fn string_character_write(&self) -> Option<(&Self, &Self)> {
        let Self::Call {
            callee: Callee::String(StringOp::Putc),
            args,
            ..
        } = self
        else {
            return None;
        };
        let [_, Some(index), Some(byte)] = args.as_slice() else {
            return None;
        };
        Some((index, byte))
    }

    /// `self` with each identifier `name` replaced by `value`, also in the
    /// positions of its selects; `None` when a position reads `name` and
    /// `value` cannot be written in one.
    pub fn substitute(&self, name: &str, value: &Expr) -> Option<Expr> {
        let position = |bound: &ConstExpr| -> Option<ConstExpr> {
            if !bound.reads(name) {
                return Some(bound.clone());
            }
            Some(bound.substitute(name, &value.to_const()?))
        };
        let go = |expr: &Expr| expr.substitute(name, value).map(Box::new);
        let all = |exprs: &[Expr]| {
            exprs
                .iter()
                .map(|expr| expr.substitute(name, value))
                .collect::<Option<Vec<_>>>()
        };
        Some(match self {
            Expr::Ident(ident) if ident == name => value.clone(),
            Expr::Ident(_) | Expr::Literal(_) => self.clone(),
            Expr::Select {
                expr,
                msb,
                lsb,
                signed,
            } => Expr::Select {
                expr: go(expr)?,
                msb: position(msb)?,
                lsb: position(lsb)?,
                signed: *signed,
            },
            Expr::Concat(parts) => Expr::Concat(all(parts)?),
            Expr::RepeatConcat { count, parts } => Expr::RepeatConcat {
                count: position(count)?,
                parts: all(parts)?,
            },
            Expr::Resize {
                expr,
                width,
                signed,
            } => Expr::Resize {
                expr: go(expr)?,
                width: *width,
                signed: *signed,
            },
            Expr::Unary { op, expr } => Expr::Unary {
                op: *op,
                expr: go(expr)?,
            },
            Expr::Binary { left, op, right } => Expr::Binary {
                left: go(left)?,
                op: *op,
                right: go(right)?,
            },
            Expr::Mux {
                condition,
                then_expr,
                else_expr,
            } => Expr::Mux {
                condition: go(condition)?,
                then_expr: go(then_expr)?,
                else_expr: go(else_expr)?,
            },
            Expr::Call {
                callee,
                args,
                arg_order,
            } => Expr::Call {
                callee: callee.clone(),
                args: args
                    .iter()
                    .enumerate()
                    .map(|(index, arg)| match arg {
                        Some(arg) if callee.tagged_bindings(index).contains(&name) => {
                            Some(Some(arg.clone()))
                        }
                        Some(arg) => arg.substitute(name, value).map(Some),
                        None => Some(None),
                    })
                    .collect::<Option<Vec<_>>>()?,
                arg_order: arg_order.clone(),
            },
            Expr::Inside { expr, items } => {
                let mut substituted = true;
                let items = items
                    .iter()
                    .map(|item| {
                        item.map(&mut |expr| {
                            expr.substitute(name, value).unwrap_or_else(|| {
                                substituted = false;
                                expr.clone()
                            })
                        })
                    })
                    .collect();
                if !substituted {
                    return None;
                }
                Expr::Inside {
                    expr: go(expr)?,
                    items,
                }
            }
        })
    }

    /// `self` as a select position: a value whose operands are such
    /// values, or `None`.
    pub fn to_const(&self) -> Option<ConstExpr> {
        let go = |expr: &Expr| expr.to_const().map(Box::new);
        Some(match self {
            Expr::Ident(name) => ConstExpr::Ident(name.clone()),
            Expr::Literal(text) => ConstExpr::Literal(text.clone()),
            Expr::Select {
                expr,
                msb,
                lsb,
                signed,
            } => ConstExpr::SelectRange {
                expr: go(expr)?,
                msb: Box::new(msb.clone()),
                lsb: Box::new(lsb.clone()),
                signed: *signed,
            },
            Expr::Resize {
                expr,
                width,
                signed,
            } => ConstExpr::Resize {
                expr: go(expr)?,
                width: *width,
                signed: *signed,
            },
            Expr::Unary { op, expr } => ConstExpr::Unary {
                op: *op,
                expr: go(expr)?,
            },
            Expr::Binary { left, op, right } => ConstExpr::Binary {
                left: go(left)?,
                op: *op,
                right: go(right)?,
            },
            Expr::Mux {
                condition,
                then_expr,
                else_expr,
            } => ConstExpr::Mux {
                condition: go(condition)?,
                then_expr: go(then_expr)?,
                else_expr: go(else_expr)?,
            },
            Expr::Call { callee, args, .. } => ConstExpr::Function {
                callee: callee.clone(),
                args: args
                    .iter()
                    .map(|arg| arg.as_ref()?.to_const())
                    .collect::<Option<Vec<_>>>()?,
                site: None,
            },
            Expr::Concat(_) | Expr::RepeatConcat { .. } | Expr::Inside { .. } => return None,
        })
    }

    /// Whether `self` reads identifier `name`.
    pub fn reads(&self, name: &str) -> bool {
        self.reads_any(&|ident| ident == name)
    }

    /// Whether `self` reads an identifier that `read` holds for.
    pub fn reads_any(&self, read: &impl Fn(&str) -> bool) -> bool {
        match self {
            Expr::Ident(ident) => read(ident),
            Expr::Literal(_) => false,
            Expr::Select { expr, msb, lsb, .. } => {
                expr.reads_any(read) || msb.reads_any(read) || lsb.reads_any(read)
            }
            Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => expr.reads_any(read),
            Expr::Concat(parts) => parts.iter().any(|part| part.reads_any(read)),
            Expr::RepeatConcat { count, parts } => {
                count.reads_any(read) || parts.iter().any(|part| part.reads_any(read))
            }
            Expr::Binary { left, right, .. } => left.reads_any(read) || right.reads_any(read),
            Expr::Mux {
                condition,
                then_expr,
                else_expr,
            } => {
                condition.reads_any(read) || then_expr.reads_any(read) || else_expr.reads_any(read)
            }
            Expr::Call { args, .. } => args.iter().flatten().any(|arg| arg.reads_any(read)),
            Expr::Inside { expr, items } => {
                expr.reads_any(read)
                    || items
                        .iter()
                        .any(|item| item.exprs().iter().any(|e| e.reads_any(read)))
            }
        }
    }

    /// Whether evaluating `self` again has no effects: its calls only read
    /// strings, properties or container elements.
    fn rereadable(&self) -> bool {
        match self {
            Expr::Ident(_) | Expr::Literal(_) => true,
            Expr::Select { expr, msb, lsb, .. } => {
                expr.rereadable() && msb.rereadable() && lsb.rereadable()
            }
            Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => expr.rereadable(),
            Expr::Concat(parts) => parts.iter().all(Expr::rereadable),
            Expr::RepeatConcat { count, parts } => {
                count.rereadable() && parts.iter().all(Expr::rereadable)
            }
            Expr::Binary { left, right, .. } => left.rereadable() && right.rereadable(),
            Expr::Mux {
                condition,
                then_expr,
                else_expr,
            } => condition.rereadable() && then_expr.rereadable() && else_expr.rereadable(),
            Expr::Call { callee, args, .. } => {
                reads_only(callee) && args.iter().flatten().all(Expr::rereadable)
            }
            Expr::Inside { expr, items } => {
                expr.rereadable()
                    && items
                        .iter()
                        .all(|item| item.exprs().into_iter().all(Expr::rereadable))
            }
        }
    }
}

/// Whether a call of `callee` only reads strings, properties or container
/// elements.
fn reads_only(callee: &Callee) -> bool {
    match callee {
        Callee::String(_)
        | Callee::ElementConditional(_)
        | Callee::Lookup { .. }
        | Callee::Checked { .. } => true,
        Callee::Object(op) => matches!(
            **op,
            ObjectOp::Load(_)
                | ObjectOp::Container {
                    op: ContainerOp::Get | ContainerOp::Size,
                    ..
                }
        ),
        _ => false,
    }
}

impl ConstExpr {
    /// Whether the expression calls a user subroutine.
    pub fn calls_subroutine(&self) -> bool {
        self.any_node(&|e| {
            matches!(
                e,
                Self::Function {
                    callee: Callee::Subroutine(_),
                    ..
                }
            )
        })
    }

    /// Test nodes in source order. Short-circuit without collecting
    /// operands into a temporary vector for each operator.
    pub(crate) fn any_node(&self, test: &impl Fn(&Self) -> bool) -> bool {
        if test(self) {
            return true;
        }
        let visit = |node: &Self| node.any_node(test);
        match self {
            Self::Literal(_) | Self::Ident(_) => false,
            Self::Select { expr, bit } => visit(expr) || visit(bit),
            Self::SelectRange { expr, msb, lsb, .. } => visit(expr) || visit(msb) || visit(lsb),
            Self::Resize { expr, .. } | Self::Unary { expr, .. } => visit(expr),
            Self::Function { args, .. } => args.iter().any(visit),
            Self::Binary { left, right, .. } => visit(left) || visit(right),
            Self::Mux {
                condition,
                then_expr,
                else_expr,
            } => visit(condition) || visit(then_expr) || visit(else_expr),
        }
    }

    /// Rewrite in evaluation order, keeping the boxes and argument vectors
    /// of nodes that survive substitution. A replacement is not revisited.
    #[doc(hidden)]
    pub fn rewrite(&mut self, replace: &mut impl FnMut(&mut Self) -> bool) {
        if replace(self) {
            return;
        }
        match self {
            Self::Literal(_) | Self::Ident(_) => {}
            Self::Select { expr, bit } => {
                expr.rewrite(replace);
                bit.rewrite(replace);
            }
            Self::SelectRange { expr, msb, lsb, .. } => {
                expr.rewrite(replace);
                msb.rewrite(replace);
                lsb.rewrite(replace);
            }
            Self::Resize { expr, .. } | Self::Unary { expr, .. } => expr.rewrite(replace),
            Self::Function { args, .. } => {
                for arg in args {
                    arg.rewrite(replace);
                }
            }
            Self::Binary { left, right, .. } => {
                left.rewrite(replace);
                right.rewrite(replace);
            }
            Self::Mux {
                condition,
                then_expr,
                else_expr,
            } => {
                condition.rewrite(replace);
                then_expr.rewrite(replace);
                else_expr.rewrite(replace);
            }
        }
    }

    /// The expression with each identifier `name` replaced by `f(name)`.
    /// For a subroutine name only an identifier can replace it.
    pub(crate) fn map_idents(mut self, f: &mut impl FnMut(String) -> ConstExpr) -> ConstExpr {
        self.rewrite(&mut |node| {
            if let Self::Function {
                callee: Callee::Subroutine(name),
                ..
            } = node
                && let Self::Ident(renamed) = f(name.clone())
            {
                *name = renamed;
            }
            if let Self::Ident(name) = node {
                *node = f(std::mem::take(name));
                true
            } else {
                false
            }
        });
        self
    }

    /// The expression with each value identifier `name` replaced by `f(name)`.
    pub(crate) fn map_values(mut self, f: &mut impl FnMut(String) -> ConstExpr) -> ConstExpr {
        self.rewrite(&mut |node| {
            if let Self::Ident(name) = node {
                *node = f(std::mem::take(name));
                true
            } else {
                false
            }
        });
        self
    }

    /// Whether `self` reads identifier `name`.
    pub fn reads(&self, name: &str) -> bool {
        self.reads_any(&|ident| ident == name)
    }

    /// Whether `self` reads an identifier that `read` holds for.
    pub fn reads_any(&self, read: &impl Fn(&str) -> bool) -> bool {
        self.any_node(&|e| matches!(e,Self::Ident(ident) if read(ident)))
    }

    /// Whether evaluating `self` again has no effects.
    fn rereadable(&self) -> bool {
        !self.any_node(&|e| matches!(e,Self::Function{callee,..} if !reads_only(callee)))
    }

    /// `self` with each identifier `name` replaced by `value`.
    pub fn substitute(&self, name: &str, value: &ConstExpr) -> ConstExpr {
        let go = |expr: &ConstExpr| Box::new(expr.substitute(name, value));
        match self {
            ConstExpr::Ident(ident) if ident == name => value.clone(),
            ConstExpr::Ident(_) | ConstExpr::Literal(_) => self.clone(),
            ConstExpr::Select { expr, bit } => ConstExpr::Select {
                expr: go(expr),
                bit: go(bit),
            },
            ConstExpr::SelectRange {
                expr,
                msb,
                lsb,
                signed,
            } => ConstExpr::SelectRange {
                expr: go(expr),
                msb: go(msb),
                lsb: go(lsb),
                signed: *signed,
            },
            ConstExpr::Resize {
                expr,
                width,
                signed,
            } => ConstExpr::Resize {
                expr: go(expr),
                width: *width,
                signed: *signed,
            },
            ConstExpr::Function { callee, args, site } => ConstExpr::Function {
                callee: callee.clone(),
                args: args
                    .iter()
                    .enumerate()
                    .map(|(index, arg)| {
                        if callee.tagged_bindings(index).contains(&name) {
                            arg.clone()
                        } else {
                            arg.substitute(name, value)
                        }
                    })
                    .collect(),
                site: *site,
            },
            ConstExpr::Unary { op, expr } => ConstExpr::Unary {
                op: *op,
                expr: go(expr),
            },
            ConstExpr::Binary { left, op, right } => ConstExpr::Binary {
                left: go(left),
                op: *op,
                right: go(right),
            },
            ConstExpr::Mux {
                condition,
                then_expr,
                else_expr,
            } => ConstExpr::Mux {
                condition: go(condition),
                then_expr: go(then_expr),
                else_expr: go(else_expr),
            },
        }
    }
}

impl crate::procedural::SubroutineBase<Expr, LValue, Type> {
    /// Whether a call with `args` uses a default that uses the object of
    /// the method, which [`Self::actual`] evaluates with the receiver.
    pub fn defaults_read_object(&self, args: &[Option<Expr>]) -> bool {
        let Some(this) = self
            .params
            .first()
            .filter(|this| this.source_name == "this")
        else {
            return false;
        };
        self.params
            .iter()
            .enumerate()
            .skip(1)
            .any(|(position, param)| {
                args.get(position).is_none_or(Option::is_none)
                    && param
                        .default
                        .as_ref()
                        .is_some_and(|default| default.reads(&this.name))
            })
    }

    /// The actual of formal `position` of a call with `args`: the given
    /// one, or the formal's default. The default of a method is evaluated in
    /// the scope of the method (IEEE 1800-2023 13.5.3), where the handle of
    /// its object is the receiver of the call, its first actual; one that
    /// uses the object evaluates the receiver again, so the receiver may not
    /// have effects. Unless the caller keeps the receiver's value in a
    /// variable that only the call writes (`receiver_kept`), the receiver may
    /// also not be changed by what is evaluated after it and before that use:
    /// so neither the other arguments of the call nor the default before it
    /// reads the object may have effects.
    pub fn actual(
        &self,
        position: usize,
        args: &[Option<Expr>],
        receiver_kept: bool,
    ) -> Result<Option<Expr>, String> {
        if let Some(actual) = args.get(position).cloned().flatten() {
            return Ok(Some(actual));
        }
        let Some(default) = self
            .params
            .get(position)
            .and_then(|param| param.default.clone())
        else {
            return Ok(None);
        };
        match (self.params.first(), args.first().cloned().flatten()) {
            (Some(this), Some(receiver))
                if position > 0 && this.source_name == "this" && default.reads(&this.name) =>
            {
                if !receiver.rereadable() {
                    return Err(format!(
                        "default of `{}` of a method called on an object with effects",
                        self.params[position].source_name
                    ));
                }
                // A call reads its arguments before it runs.
                let reads_first = match &default {
                    Expr::Call { args, .. } => args.iter().flatten().all(Expr::rereadable),
                    default => default.rereadable(),
                };
                let others_rereadable = (1..self.params.len())
                    .filter(|&other| other != position)
                    .filter_map(|other| {
                        args.get(other)
                            .cloned()
                            .flatten()
                            .or_else(|| self.params[other].default.clone())
                    })
                    .all(|other| other.rereadable());
                if !receiver_kept && (!reads_first || !others_rereadable) {
                    return Err(format!(
                        "default of `{}` that uses the object after an argument with effects",
                        self.params[position].source_name
                    ));
                }
                default.substitute(&this.name, &receiver).map(Some).ok_or_else(|| {
                    format!(
                        "default of `{}` that selects at a position of the object of its receiver",
                        self.params[position].source_name
                    )
                })
            }
            _ => Ok(Some(default)),
        }
    }
}

impl From<ast::InsideItem> for InsideItem {
    fn from(item: ast::InsideItem) -> Self {
        match item {
            ast::InsideItem::Value(value) => InsideItem::Value(value.into()),
            ast::InsideItem::Range { low, high } => InsideItem::Range {
                low: low.into(),
                high: high.into(),
            },
        }
    }
}

impl From<InsideItem> for ast::InsideItem {
    fn from(item: InsideItem) -> Self {
        match item {
            InsideItem::Value(value) => ast::InsideItem::Value(value.into()),
            InsideItem::Range { low, high } => ast::InsideItem::Range {
                low: low.into(),
                high: high.into(),
            },
        }
    }
}

impl From<ast::Assignment> for Assignment {
    fn from(assignment: ast::Assignment) -> Self {
        let (lhs, rhs) = assignment.into_parts();
        Assignment::new(lhs.into(), rhs.into())
    }
}

impl From<ast::SelectWindow> for SelectWindow {
    fn from(window: ast::SelectWindow) -> Self {
        SelectWindow {
            lsb: window.lsb,
            msb: window.msb,
            at: window.at,
        }
    }
}

impl From<SelectWindow> for ast::SelectWindow {
    fn from(window: SelectWindow) -> Self {
        ast::SelectWindow {
            lsb: window.lsb,
            msb: window.msb,
            at: window.at,
        }
    }
}

impl From<ast::LValue> for LValue {
    fn from(value: ast::LValue) -> Self {
        match value {
            ast::LValue::Object { .. } => ast::lowered_object(),
            ast::LValue::Ident(name) => LValue::Ident(name),
            ast::LValue::Select {
                name,
                msb,
                lsb,
                array_slice_width,
                array_slice_reversed,
                window,
                ..
            } => LValue::Select {
                name,
                msb,
                lsb,
                array_slice_width: array_slice_width.map(Box::new),
                array_slice_reversed,
                window: window.map(Into::into),
            },
        }
    }
}

impl From<ast::CombProcess> for CombProcess {
    fn from(mut process: ast::CombProcess) -> Self {
        let assignments = process.take_assignments();
        let body = process.take_body();
        // Elaboration can transform the statements independently. Never
        // reconstruct procedural, reordered or rewritten assignment lists.
        let shared = !assignments.is_empty()
            && assignments.len() == body.len()
            && assignments.iter().zip(&body).all(|(assignment, stmt)| {
                matches!(
                    stmt,
                    ast::Stmt::Assign { lhs, rhs, nonblocking: false }
                        if assignment.lhs_value() == lhs && assignment.rhs() == rhs
                )
            });
        let mut result = CombProcess::new(
            process.kind().into(),
            process.condition().cloned(),
            (!shared).then(|| assignments.into_iter().map(Into::into).collect()),
            body.into_iter()
                .map(|stmt| stmt.map(&mut Into::into, &mut Into::into))
                .collect(),
        );
        result.creation_order = process.creation_order();
        result.site = process.site().cloned();
        result.process_site = process.process_site().cloned();
        result.drive_strength = process.drive_strength();
        result.three_state_gate = process.is_three_state_gate();
        result.sensitivity_body = process
            .take_sensitivity_body()
            .into_iter()
            .map(|stmt| stmt.map(&mut Into::into, &mut Into::into))
            .collect();
        result
    }
}

impl From<ast::CombProcessKind> for CombProcessKind {
    fn from(kind: ast::CombProcessKind) -> Self {
        match kind {
            ast::CombProcessKind::ContinuousAssign => CombProcessKind::ContinuousAssign,
            ast::CombProcessKind::AlwaysComb => CombProcessKind::AlwaysComb,
            ast::CombProcessKind::AlwaysLatch => CombProcessKind::AlwaysLatch,
            ast::CombProcessKind::AlwaysStar => CombProcessKind::AlwaysStar,
        }
    }
}

impl From<ast::FfProcess> for FfProcess {
    fn from(mut process: ast::FfProcess) -> Self {
        let mut result = Self::new(
            process.events().iter().cloned().map(Into::into).collect(),
            process
                .take_body()
                .into_iter()
                .map(|stmt| stmt.map(&mut Into::into, &mut Into::into))
                .collect(),
        );
        result.always_ff = process.is_always_ff();
        result.synthetic = process.is_synthetic();
        result.creation_order = process.creation_order();
        result.site = process.site().cloned();
        result
    }
}

impl From<ast::InitialProcess> for InitialProcess {
    fn from(mut process: ast::InitialProcess) -> Self {
        let mut result = Self::new(
            process.condition().cloned(),
            process
                .take_body()
                .into_iter()
                .map(|stmt| stmt.map(&mut Into::into, &mut Into::into))
                .collect(),
            process.kind(),
        );
        result.assertion_clock_uses = std::mem::take(&mut process.assertion_clock_uses.events);
        result.creation_order = process.creation_order();
        result.site = process.site().cloned();
        result.synthetic = process.is_synthetic();
        result.repeats = process.repeats();
        result.assertion_actions = process.runs_assertion_actions();
        result.arms_before_initial = process.arms_before_initial();
        result.deadline = process.deadline().map(str::to_string);
        result
    }
}

impl From<ast::FfEdge> for FfEdge {
    fn from(edge: ast::FfEdge) -> Self {
        match edge {
            ast::FfEdge::Pos => FfEdge::Pos,
            ast::FfEdge::Neg => FfEdge::Neg,
        }
    }
}

impl From<ast::FfEvent> for FfEvent {
    fn from(event: ast::FfEvent) -> Self {
        Self {
            edge: event.edge().into(),
            signal: event.signal().to_string(),
            only_in_assertions: event.only_in_assertions,
        }
    }
}

impl From<ast::Expr> for Expr {
    fn from(expr: ast::Expr) -> Self {
        match expr {
            ast::Expr::Ident(name) => Expr::Ident(name),
            ast::Expr::Literal(value) => Expr::Literal(value),
            ast::Expr::Select {
                expr,
                msb,
                lsb,
                signed,
            } => Expr::Select {
                expr: Box::new((*expr).into()),
                msb,
                lsb,
                signed,
            },
            ast::Expr::Concat(parts) => Expr::Concat(parts.into_iter().map(Into::into).collect()),
            ast::Expr::RepeatConcat { count, parts } => Expr::RepeatConcat {
                count,
                parts: parts.into_iter().map(Into::into).collect(),
            },
            ast::Expr::Resize {
                expr,
                width,
                signed,
            } => Expr::Resize {
                expr: Box::new((*expr).into()),
                width,
                signed,
            },
            ast::Expr::Unary { op, expr } => Expr::Unary {
                op,
                expr: Box::new((*expr).into()),
            },
            ast::Expr::Binary { left, op, right } => Expr::Binary {
                left: Box::new((*left).into()),
                op,
                right: Box::new((*right).into()),
            },
            ast::Expr::Mux {
                condition,
                then_expr,
                else_expr,
            } => Expr::Mux {
                condition: Box::new((*condition).into()),
                then_expr: Box::new((*then_expr).into()),
                else_expr: Box::new((*else_expr).into()),
            },
            ast::Expr::Call {
                callee,
                args,
                arg_order,
            } => Expr::Call {
                arg_order: arg_order.clone(),
                callee,
                args: args.into_iter().map(|arg| arg.map(Into::into)).collect(),
            },
            ast::Expr::Inside { expr, items } => Expr::Inside {
                expr: Box::new((*expr).into()),
                items: items.into_iter().map(Into::into).collect(),
            },
        }
    }
}

impl From<Expr> for ast::Expr {
    fn from(expr: Expr) -> Self {
        match expr {
            Expr::Ident(name) => ast::Expr::Ident(name),
            Expr::Literal(value) => ast::Expr::Literal(value),
            Expr::Select {
                expr,
                msb,
                lsb,
                signed,
            } => ast::Expr::Select {
                expr: Box::new((*expr).into()),
                msb,
                lsb,
                signed,
            },
            Expr::Concat(parts) => ast::Expr::Concat(parts.into_iter().map(Into::into).collect()),
            Expr::RepeatConcat { count, parts } => ast::Expr::RepeatConcat {
                count,
                parts: parts.into_iter().map(Into::into).collect(),
            },
            Expr::Resize {
                expr,
                width,
                signed,
            } => ast::Expr::Resize {
                expr: Box::new((*expr).into()),
                width,
                signed,
            },
            Expr::Unary { op, expr } => ast::Expr::Unary {
                op,
                expr: Box::new((*expr).into()),
            },
            Expr::Binary { left, op, right } => ast::Expr::Binary {
                left: Box::new((*left).into()),
                op,
                right: Box::new((*right).into()),
            },
            Expr::Mux {
                condition,
                then_expr,
                else_expr,
            } => ast::Expr::Mux {
                condition: Box::new((*condition).into()),
                then_expr: Box::new((*then_expr).into()),
                else_expr: Box::new((*else_expr).into()),
            },
            Expr::Call {
                callee,
                args,
                arg_order,
            } => ast::Expr::Call {
                arg_order: arg_order.clone(),
                callee,
                args: args.into_iter().map(|arg| arg.map(Into::into)).collect(),
            },
            Expr::Inside { expr, items } => ast::Expr::Inside {
                expr: Box::new((*expr).into()),
                items: items.into_iter().map(Into::into).collect(),
            },
        }
    }
}

/// The type of an argument or result of a DPI-C import, which decides the
/// C type it is passed as (IEEE 1800-2023 35.5.6, H.7.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DpiType {
    /// `bit`, passed as `svBit`.
    Bit,
    /// `logic` or `reg`, passed as `svLogic`.
    Logic,
    /// `byte`, `shortint`, `int` or `longint`, passed as the C integer of
    /// that width.
    Integer { width: usize, signed: bool },
    /// `real` or `realtime`, passed as C `double`.
    Real,
    /// `shortreal`, passed as C `float`.
    Shortreal,
    /// `string`, passed as `const char *`: a heap handle in the design.
    String,
    /// `chandle`, passed as a C pointer (IEEE 1800-2023 6.14).
    Chandle,
    /// A packed array of `bit`, passed as a pointer to `svBitVecVal`
    /// words.
    BitVector { width: usize, signed: bool },
    /// A packed array of `logic` or `reg`, `integer` or `time`, passed as a
    /// pointer to `svLogicVecVal` words.
    LogicVector { width: usize, signed: bool },
}

impl DpiType {
    /// Identify the element representation, dimensions and record layout of
    /// a C aggregate at both adapter preparation and extern-table construction.
    pub fn aggregate_layout(
        self,
        dimensions: &[Option<(i32, i32)>],
        structure: Option<&DpiStructure>,
    ) -> u64 {
        fxhash::hash64(&(self, dimensions, structure))
    }

    /// A flat list of field offsets alone cannot distinguish an array
    /// of records from a record with array fields of the same total size.
    pub fn aggregate_layout_with_records(
        self,
        dimensions: &[Option<(i32, i32)>],
        structure: Option<&DpiStructure>,
        arrays: &[Vec<DpiRecordArray>],
    ) -> u64 {
        if arrays.iter().all(Vec::is_empty) {
            return self.aggregate_layout(dimensions, structure);
        }
        fxhash::hash64(&(self, dimensions, structure, arrays))
    }

    /// Bytes occupied by one value in a C array or structure, including
    /// all the words of a canonical packed vector (IEEE 1800-2023 H.7).
    pub fn c_bytes(self) -> usize {
        match self {
            Self::String => 8,
            Self::BitVector { width, .. } => 4 * width.div_ceil(32),
            Self::LogicVector { width, .. } => 8 * width.div_ceil(32),
            _ => self.width().div_ceil(8),
        }
    }

    pub fn float_precision(self) -> Option<celox_design::FloatPrecision> {
        match self {
            Self::Real => Some(celox_design::FloatPrecision::F64),
            Self::Shortreal => Some(celox_design::FloatPrecision::F32),
            _ => None,
        }
    }

    pub fn width(&self) -> usize {
        match self {
            DpiType::Bit | DpiType::Logic => 1,
            DpiType::Integer { width, .. }
            | DpiType::BitVector { width, .. }
            | DpiType::LogicVector { width, .. } => *width,
            DpiType::String => celox_design::HANDLE_WIDTH,
            DpiType::Chandle | DpiType::Real => 64,
            DpiType::Shortreal => 32,
        }
    }

    pub fn is_signed(&self) -> bool {
        matches!(
            self,
            DpiType::Real
                | DpiType::Shortreal
                | DpiType::Integer { signed: true, .. }
                | DpiType::BitVector { signed: true, .. }
                | DpiType::LogicVector { signed: true, .. }
        )
    }

    pub fn is_4state(&self) -> bool {
        matches!(self, DpiType::Logic | DpiType::LogicVector { .. })
    }

    /// Whether the type is a packed array, which C takes by pointer even as
    /// an `input`.
    pub fn is_vector(&self) -> bool {
        matches!(
            self,
            DpiType::BitVector { .. } | DpiType::LogicVector { .. }
        )
    }
}

/// A UVM DPI-C function that Celox provides itself, so UVM runs without
/// its C library (UVM `src/dpi`). It binds by C name and UVM's prototype.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DpiBuiltin {
    HdlRead,
    ReComp,
    ReExec,
    ReFree,
    ReCompExec,
    ReCompExecFree,
    ReBuffer,
    ReDeglobbed,
    NextArg,
    ToolName,
    ToolVersion,
    /// UVM 1.2's `uvm_re_match(re, str)`: `0` when `str` matches `re`.
    ReMatch,
    /// UVM 1.2's `uvm_glob_to_re(glob)`.
    GlobToRe,
    /// UVM 1.2's `uvm_dpi_regcomp(regex)`: `regex` compiled as it is
    /// written, or `null`. Its `uvm_dpi_regexec` and `uvm_dpi_regfree` are
    /// [`Self::ReExec`] and [`Self::ReFree`].
    RegComp,
    /// The integer field of number `field` of the report a function above
    /// recorded, or with field `0`, whether one was recorded, which then
    /// is the one the other fields read (see `procedural::dpi_reports`).
    ReportInt,
    /// The string field of number `field` of that report.
    ReportString,
    /// UVM 1.2's `uvm_dump_re_cache()`, which only reports that its cache
    /// is not implemented: it does nothing.
    DumpReCache,
    /// A function of UVM's C library that Celox does not provide yet: it
    /// returns 0 (`null`, failure) and writes no output, so UVM reports the
    /// facility as unavailable.
    Unavailable,
}

/// The direction of an argument of a DPI-C import (IEEE 1800-2023
/// 35.5.1.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DpiDirection {
    Input,
    Output,
    Inout,
}

/// One leaf member in both the flat SV value and the C representation
/// of an unpacked structure (IEEE 1800-2023 H.7.8).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DpiField {
    /// Start of the SV leaf. For a record-array leaf, combine it with
    /// the offsets and strides from [`DpiArgument::record_arrays`].
    pub bit_offset: usize,
    /// C offset at the lowest numerical index in each dimension.
    pub byte_offset: usize,
    pub ty: DpiType,
    /// Unpacked dimensions along the path to the member, outermost first.
    pub bounds: Vec<(i32, i32)>,
}

/// An enclosing array of unpacked records. SV concatenates the bits of
/// each record and C repeats the full structure including tail padding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DpiRecordArray {
    /// How many dimensions of the member path select a record here.
    pub rank: usize,
    /// Offset of this field in each repeated SV record.
    pub member_bit: usize,
    pub bits: usize,
    pub bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DpiStructure {
    /// Size including tail padding, also the stride of a C array.
    pub bytes: usize,
    pub fields: Vec<DpiField>,
}

/// An argument of a DPI-C import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DpiArgument {
    name: String,
    r#type: DpiType,
    pub(crate) has_default: bool,
    pub(crate) packed_bounds: Vec<(i128, i128)>,
    /// The SV element type, before conversion to the C representation.
    pub(crate) element: Option<Box<ast::Type>>,
    pub(crate) structure: Option<std::sync::Arc<DpiStructure>>,
    pub(crate) record_arrays: Vec<Vec<DpiRecordArray>>,
    pub(crate) sequence_record: Option<Arc<crate::system_functions::Record>>,
    direction: DpiDirection,
    dimensions: Vec<Option<(i32, i32)>>,
    open_packed: bool,
}

impl DpiArgument {
    pub(crate) fn new(name: String, r#type: DpiType) -> Self {
        Self::with_direction(name, r#type, DpiDirection::Input)
    }

    pub(crate) fn with_direction(name: String, r#type: DpiType, direction: DpiDirection) -> Self {
        Self {
            name,
            r#type,
            has_default: false,
            packed_bounds: Vec::new(),
            element: None,
            structure: None,
            record_arrays: Vec::new(),
            sequence_record: None,
            direction,
            dimensions: Vec::new(),
            open_packed: false,
        }
    }

    pub(crate) fn with_dimensions(
        mut self,
        dimensions: Vec<Option<(i32, i32)>>,
        open_packed: bool,
    ) -> Self {
        self.dimensions = dimensions;
        self.open_packed = open_packed;
        self
    }

    /// Unpacked bounds in declaration order. An open dimension takes its
    /// bounds from the actual at the call site (IEEE 1800-2023 H.7.6).
    pub fn dimensions(&self) -> &[Option<(i32, i32)>] {
        &self.dimensions
    }

    /// Arrays of records enclosing a field in declaration order,
    /// listed from the innermost record out.
    pub fn record_arrays(&self, field: usize) -> &[DpiRecordArray] {
        self.record_arrays.get(field).map_or(&[], Vec::as_slice)
    }

    /// The representation the callback adapter must use for this port.
    pub fn aggregate_layout(&self) -> u64 {
        self.r#type.aggregate_layout_with_records(
            self.dimensions(),
            self.structure(),
            &self.record_arrays,
        )
    }

    pub fn structure(&self) -> Option<&DpiStructure> {
        self.structure.as_deref()
    }

    /// SV heap storage for a record in a computed sequence argument.
    pub fn sequence_record(&self) -> Option<&crate::system_functions::Record> {
        self.sequence_record.as_deref()
    }

    pub fn open_packed(&self) -> bool {
        self.open_packed
    }

    pub fn is_array(&self) -> bool {
        self.open_packed || !self.dimensions.is_empty()
    }

    pub fn is_open(&self) -> bool {
        self.open_packed || self.dimensions.iter().any(Option::is_none)
    }

    /// Whether the call writes the actual: an `output` or `inout`.
    pub fn is_output(&self) -> bool {
        self.direction != DpiDirection::Input
    }

    /// Whether the call reads the actual: an `input` or `inout`.
    pub fn is_input(&self) -> bool {
        self.direction != DpiDirection::Output
    }

    pub fn direction(&self) -> DpiDirection {
        self.direction
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn r#type(&self) -> DpiType {
        self.r#type
    }
}

/// A function imported from C through DPI-C (IEEE 1800-2023 35.5.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DpiImport {
    name: String,
    c_name: String,
    legacy_specifier: bool,
    pure: bool,
    /// Declared `context` (IEEE 1800-2023 35.5.3): the C code may call
    /// exported subroutines and reach the SystemVerilog state of the scope.
    context: bool,
    return_type: Option<DpiType>,
    /// The result type before mapping it to its C ABI (20.6.1, 35.5.5).
    pub(crate) declared_result: Option<Arc<ast::Type>>,
    arguments: Vec<DpiArgument>,
    builtin: Option<DpiBuiltin>,
}

impl DpiImport {
    /// This import under the SystemVerilog name `name`, keeping its C name.
    pub fn renamed(&self, name: String) -> Self {
        Self {
            name,
            ..self.clone()
        }
    }

    pub(crate) fn new(
        name: String,
        c_name: String,
        pure: bool,
        return_type: Option<DpiType>,
        arguments: Vec<DpiArgument>,
    ) -> Self {
        Self {
            name,
            c_name,
            legacy_specifier: false,
            pure,
            context: false,
            return_type,
            declared_result: None,
            arguments,
            builtin: None,
        }
    }

    /// An SV3.1a declaration. The specifier is part of the linkage
    /// signature even when all arguments have identical representations.
    pub(crate) fn with_legacy_specifier(mut self, legacy: bool) -> Self {
        self.legacy_specifier = legacy;
        self
    }

    /// This import declared `context` if `context`.
    pub(crate) fn with_context(mut self, context: bool) -> Self {
        self.context = context;
        self
    }

    /// Whether the import is declared `context`.
    pub fn is_context(&self) -> bool {
        self.context
    }

    /// This import bound to a function Celox provides.
    pub(crate) fn with_builtin(mut self, builtin: DpiBuiltin) -> Self {
        self.builtin = Some(builtin);
        self
    }

    /// The function Celox provides for this import, if any.
    pub fn builtin(&self) -> Option<DpiBuiltin> {
        self.builtin
    }

    /// The path operation of a UVM HDL lookup, including a renamed import.
    pub fn hdl_read_operation(&self) -> Option<u32> {
        use celox_design::hdl_read;
        if self.builtin != Some(DpiBuiltin::HdlRead) {
            return None;
        }
        Some(match self.c_name() {
            "uvm_hdl_check_path" => hdl_read::CHECK_PATH,
            "uvm_hdl_signal_size" => hdl_read::SIGNAL_SIZE,
            _ => hdl_read::READ,
        })
    }

    /// The name SystemVerilog calls the function by.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The C symbol the function is linked by.
    pub fn c_name(&self) -> &str {
        &self.c_name
    }

    /// Whether the import is declared `pure`.
    pub fn is_pure(&self) -> bool {
        self.pure
    }

    /// The result type, or `None` for a `void` function.
    pub fn return_type(&self) -> Option<DpiType> {
        self.return_type
    }

    pub fn arguments(&self) -> &[DpiArgument] {
        &self.arguments
    }

    /// The enum declarations referenced by this prototype (6.22, 35.5.4).
    /// Position zero denotes the result, then arguments are numbered from
    /// one. Each declaration is identified by its name and declaring scope.
    pub fn prototype_enumerations(&self) -> impl Iterator<Item = (usize, &str, Option<&str>)> {
        std::iter::once(self.declared_result.as_deref())
            .chain(self.arguments.iter().map(|arg| arg.element.as_deref()))
            .enumerate()
            .filter_map(|(index, ty)| {
                let (name, scope) = ty?.enumeration_identity()?;
                Some((index, name, scope))
            })
    }

    /// Linkage compares SV types before the C ABI erases array bounds,
    /// signedness and context. Formal names and defaults are local (35.5.4).
    pub fn same_prototype(&self, other: &Self) -> bool {
        self.legacy_specifier == other.legacy_specifier
            && self.pure == other.pure
            && self.context == other.context
            && self.return_type == other.return_type
            && self.arguments.len() == other.arguments.len()
            && self
                .prototype_enumerations()
                .eq(other.prototype_enumerations())
            && self.arguments.iter().zip(&other.arguments).all(|(a, b)| {
                a.r#type == b.r#type
                    && a.direction == b.direction
                    && a.open_packed == b.open_packed
                    && a.dimensions == b.dimensions
                    && a.packed_bounds == b.packed_bounds
                    && a.structure == b.structure
                    && a.record_arrays == b.record_arrays
            })
    }

    pub fn packed_bounds(&self) -> impl Iterator<Item = &[(i128, i128)]> {
        self.arguments.iter().map(|a| a.packed_bounds.as_slice())
    }

    /// Whether a call passes a pointer: an `output` or `inout` argument, a
    /// packed array, or a string argument or result.
    pub fn uses_call_area(&self) -> bool {
        self.return_type == Some(DpiType::String)
            || self.arguments.iter().any(|argument| {
                argument.is_output()
                    || argument.is_array()
                    || argument.r#type().is_vector()
                    || argument.r#type() == DpiType::String
            })
    }
}

/// `expr` with `f` applied to each of its operands (not to the constant
/// expressions of its selects).
fn map_operands(expr: Expr, f: &mut impl FnMut(Expr) -> Expr) -> Expr {
    let mut boxed = |expr: Box<Expr>| Box::new(f(*expr));
    match expr {
        Expr::Ident(_) | Expr::Literal(_) => expr,
        Expr::Select {
            expr,
            msb,
            lsb,
            signed,
        } => Expr::Select {
            expr: boxed(expr),
            msb,
            lsb,
            signed,
        },
        Expr::Concat(parts) => Expr::Concat(parts.into_iter().map(&mut *f).collect()),
        Expr::RepeatConcat { count, parts } => Expr::RepeatConcat {
            count,
            parts: parts.into_iter().map(&mut *f).collect(),
        },
        Expr::Resize {
            expr,
            width,
            signed,
        } => Expr::Resize {
            expr: boxed(expr),
            width,
            signed,
        },
        Expr::Unary { op, expr } => Expr::Unary {
            op,
            expr: boxed(expr),
        },
        Expr::Binary { left, op, right } => Expr::Binary {
            left: boxed(left),
            op,
            right: boxed(right),
        },
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => Expr::Mux {
            condition: boxed(condition),
            then_expr: boxed(then_expr),
            else_expr: boxed(else_expr),
        },
        Expr::Call {
            callee,
            args,
            arg_order,
        } => Expr::Call {
            callee,
            args: args.into_iter().map(|arg| arg.map(&mut *f)).collect(),
            arg_order,
        },
        Expr::Inside { expr, items } => Expr::Inside {
            expr: boxed(expr),
            items: items
                .iter()
                .map(|item| item.map(&mut |expr| f(expr.clone())))
                .collect(),
        },
    }
}

/// The placeholders of the virtual interface accesses of a module, which
/// the frontend replaces with the signals of each interface instance of the
/// elaborated design (see [`Module::expand_instances`]).
mod virtual_instances {
    use super::*;
    use crate::HashMap;
    use crate::ast::virtual_interfaces::{
        DefinitionId, VirtualInterfaceSignal, placeholder_interface,
    };

    /// Bit width of a virtual interface value (an instance id).
    const WIDTH: usize = 32;

    fn id_literal(id: u32) -> Expr {
        Expr::Literal(format!("{WIDTH}'d{id}"))
    }

    /// The interface whose instance id placeholder `expr` is.
    fn instance(expr: &Expr) -> Option<DefinitionId> {
        match expr {
            Expr::Ident(name) => match VirtualInterfaceSignal::of(name)? {
                VirtualInterfaceSignal::Instance { definition } => Some(definition),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether `subroutine` names a placeholder, which expanding the
    /// instances replaces: one that does not stays as it is.
    pub(super) fn mentioned_by(subroutine: &Subroutine) -> bool {
        let placeholder = |name: &str| VirtualInterfaceSignal::of(name).is_some();
        let mut found = subroutine
            .persistent_locals
            .iter()
            .any(|name| placeholder(name))
            || subroutine
                .params
                .iter()
                .filter_map(|param| param.default.as_ref())
                .any(|default| default.reads_any(&placeholder));
        for stmt in subroutine.body.iter().chain(&subroutine.sensitivity_body) {
            if found {
                break;
            }
            let mut indexed_target = false;
            stmt.visit(
                &mut |expr| found |= expr.reads_any(&placeholder),
                &mut |lhs| {
                    if let LValue::Select {
                        msb,
                        lsb,
                        array_slice_width,
                        window,
                        ..
                    } = lhs
                    {
                        indexed_target |= msb.reads_any(&placeholder)
                            || lsb.reads_any(&placeholder)
                            || array_slice_width
                                .as_ref()
                                .is_some_and(|width| width.reads_any(&placeholder))
                            || window
                                .as_ref()
                                .and_then(|w| w.at.as_ref())
                                .is_some_and(|at| at.reads_any(&placeholder));
                    }
                },
                &mut |_| {},
            );
            found |= indexed_target;
        }
        found
    }

    /// The interface whose placeholders `expr` reads, if any.
    fn mentioned(expr: &Expr) -> Option<DefinitionId> {
        let mut found = None;
        let _ = map_operands(expr.clone(), &mut |child| {
            if found.is_none() {
                found = mentioned(&child);
            }
            child
        });
        match expr {
            Expr::Ident(name) => placeholder_interface(name),
            _ => found,
        }
    }

    /// `name` with the member placeholder of interface `interface` replaced
    /// by the signal of the member of its instance `id`.
    pub(super) fn member_name(name: &str, interface: DefinitionId, id: u32) -> Option<String> {
        match VirtualInterfaceSignal::of(name)? {
            VirtualInterfaceSignal::Placeholder {
                definition: of,
                member,
            } if of == interface => Some(VirtualInterfaceSignal::Member { id, member }.name()),
            VirtualInterfaceSignal::StaticPlaceholder {
                definition: of,
                name,
            } if of == interface => Some(VirtualInterfaceSignal::Static { id, name }.name()),
            _ => None,
        }
    }

    /// The names of static variable placeholder `name` for each instance of
    /// its interface in `ids`, or `name` itself.
    pub(super) fn static_names(name: &str, ids: &HashMap<DefinitionId, Vec<u32>>) -> Vec<String> {
        match VirtualInterfaceSignal::of(name) {
            Some(VirtualInterfaceSignal::StaticPlaceholder {
                definition: interface,
                name,
            }) => ids
                .get(&interface)
                .into_iter()
                .flatten()
                .map(|&id| {
                    VirtualInterfaceSignal::Static {
                        id,
                        name: name.clone(),
                    }
                    .name()
                })
                .collect(),
            _ => vec![name.to_string()],
        }
    }

    /// `expr` for instance `id` of interface `interface`.
    pub(super) fn for_instance(expr: Expr, interface: DefinitionId, id: u32) -> Expr {
        match expr {
            Expr::Call {
                callee: Callee::Subroutine(name),
                args,
                arg_order,
            } => Expr::Call {
                callee: Callee::Subroutine(member_name(&name, interface, id).unwrap_or(name)),
                args: args
                    .into_iter()
                    .map(|arg| arg.map(|expr| for_instance(expr, interface, id)))
                    .collect(),
                arg_order,
            },
            Expr::Ident(name) => {
                if instance(&Expr::Ident(name.clone())).is_some_and(|of| of == interface) {
                    return id_literal(id);
                }
                Expr::Ident(member_name(&name, interface, id).unwrap_or(name))
            }
            // A select's bounds may read the members too, as `a[i]` does at
            // run time.
            Expr::Select {
                expr,
                msb,
                lsb,
                signed,
            } => Expr::Select {
                expr: Box::new(for_instance(*expr, interface, id)),
                msb: const_for_instance(msb, interface, id),
                lsb: const_for_instance(lsb, interface, id),
                signed,
            },
            expr => map_operands(expr, &mut |child| for_instance(child, interface, id)),
        }
    }

    /// The bounds `expr` of a select for instance `id` of `interface`, as
    /// [`for_instance`] makes an expression.
    fn const_for_instance(expr: ConstExpr, interface: DefinitionId, id: u32) -> ConstExpr {
        expr.map_idents(&mut |name| {
            if instance(&Expr::Ident(name.clone())).is_some_and(|of| of == interface) {
                return ConstExpr::Literal(format!("{WIDTH}'d{id}"));
            }
            ConstExpr::Ident(member_name(&name, interface, id).unwrap_or(name))
        })
    }

    fn lvalue_for_instance(lvalue: &mut LValue, interface: DefinitionId, id: u32) {
        let (LValue::Ident(name) | LValue::Select { name, .. }) = lvalue;
        if let Some(renamed) = member_name(name, interface, id) {
            *name = renamed;
        }
        map_bounds(lvalue, |expr| {
            *expr = const_for_instance(
                std::mem::replace(expr, ConstExpr::Literal(String::new())),
                interface,
                id,
            );
        });
    }

    fn map_bounds(lvalue: &mut LValue, mut map: impl FnMut(&mut ConstExpr)) {
        if let LValue::Select {
            msb,
            lsb,
            array_slice_width,
            window,
            ..
        } = lvalue
        {
            map(msb);
            map(lsb);
            if let Some(width) = array_slice_width {
                map(width);
            }
            if let Some(at) = window.as_mut().and_then(|window| window.at.as_mut()) {
                map(at);
            }
        }
    }

    fn stmt_for_instance(mut stmt: Stmt, interface: DefinitionId, id: u32) -> Stmt {
        stmt.visit_mut(
            &mut |expr| {
                *expr = for_instance(
                    std::mem::replace(expr, Expr::Literal(String::new())),
                    interface,
                    id,
                );
            },
            &mut |lvalue| lvalue_for_instance(lvalue, interface, id),
            &mut |name| {
                if let Some(renamed) = member_name(name, interface, id) {
                    *name = renamed;
                }
            },
        );
        stmt
    }

    /// A run-time index is stored as a ConstExpr. Expand its virtual
    /// interface reads in place, preserving the sites of calls that the
    /// bounds of a flattened selection share.
    fn expand_bound(bound: &mut ConstExpr, ids: &HashMap<DefinitionId, Vec<u32>>) {
        bound.rewrite(&mut |node| {
            if let ConstExpr::Mux {
                condition,
                then_expr,
                else_expr,
            } = node
                && let ConstExpr::Binary {
                    op: BinaryOp::Eq,
                    right,
                    ..
                } = &**condition
                && let ConstExpr::Ident(name) = &**right
                && let Some(VirtualInterfaceSignal::Instance { definition }) =
                    VirtualInterfaceSignal::of(name)
            {
                expand_bound(condition, ids);
                expand_bound(then_expr, ids);
                expand_bound(else_expr, ids);
                let mut value =
                    std::mem::replace(&mut **else_expr, ConstExpr::Literal(String::new()));
                for &id in ids.get(&definition).into_iter().flatten().rev() {
                    value = ConstExpr::Mux {
                        condition: Box::new(const_for_instance(
                            (**condition).clone(),
                            definition,
                            id,
                        )),
                        then_expr: Box::new(const_for_instance(
                            (**then_expr).clone(),
                            definition,
                            id,
                        )),
                        else_expr: Box::new(value),
                    };
                }
                *node = value;
                return true;
            }
            false
        });
    }

    pub(super) fn expand_lvalue(lhs: &mut LValue, ids: &HashMap<DefinitionId, Vec<u32>>) {
        map_bounds(lhs, |bound| expand_bound(bound, ids));
    }

    /// `expr` with each selection arm that compares a handle with the id
    /// placeholder of an interface repeated for each of its instances in
    /// `ids`, in id order.
    pub(super) fn expand_expr(expr: Expr, ids: &HashMap<DefinitionId, Vec<u32>>) -> Expr {
        let mut expr = map_operands(expr, &mut |child| expand_expr(child, ids));
        if let Expr::Select { msb, lsb, .. } = &mut expr {
            expand_bound(msb, ids);
            expand_bound(lsb, ids);
        }
        let Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } = expr
        else {
            return expr;
        };
        let interface = match &*condition {
            Expr::Binary {
                op: BinaryOp::Eq,
                right,
                ..
            } => instance(right),
            _ => None,
        };
        let Some(interface) = interface else {
            return Expr::Mux {
                condition,
                then_expr,
                else_expr,
            };
        };
        let mut value = *else_expr;
        for &id in ids.get(&interface).into_iter().flatten().rev() {
            value = Expr::Mux {
                condition: Box::new(for_instance((*condition).clone(), interface, id)),
                then_expr: Box::new(for_instance((*then_expr).clone(), interface, id)),
                else_expr: Box::new(value),
            };
        }
        value
    }

    pub(super) fn expand_stmts(stmts: &mut [Stmt], ids: &HashMap<DefinitionId, Vec<u32>>) {
        for stmt in stmts {
            expand_stmt(stmt, ids);
        }
    }

    /// Statement `stmt` with selections expanded as [`expand_expr`] does,
    /// each case item labelled with an id placeholder repeated for each
    /// instance, and each event item that watches a placeholder repeated for
    /// each instance.
    fn expand_stmt(stmt: &mut Stmt, ids: &HashMap<DefinitionId, Vec<u32>>) {
        stmt.visit_mut(
            &mut |expr| {
                *expr = expand_expr(std::mem::replace(expr, Expr::Literal(String::new())), ids);
            },
            &mut |lhs| expand_lvalue(lhs, ids),
            &mut |_| {},
        );
        stmt.walk_mut(&mut |stmt| match stmt {
            Stmt::Case { items, .. } => {
                let placeholder = |item: &crate::procedural::CaseItemBase<Expr, LValue>| {
                    item.labels.iter().find_map(|label| match label {
                        crate::procedural::CaseLabel::Value(value) => instance(value),
                        _ => None,
                    })
                };
                if !items.iter().any(|item| placeholder(item).is_some()) {
                    return;
                }
                let mut expanded = Vec::new();
                for item in std::mem::take(items) {
                    let Some(interface) = placeholder(&item) else {
                        expanded.push(item);
                        continue;
                    };
                    for &id in ids.get(&interface).into_iter().flatten() {
                        expanded.push(crate::procedural::CaseItemBase {
                            labels: vec![crate::procedural::CaseLabel::Value(id_literal(id))],
                            body: {
                                let mut body: Vec<_> = item
                                    .body
                                    .iter()
                                    .cloned()
                                    .map(|stmt| stmt_for_instance(stmt, interface, id))
                                    .collect();
                                // A dispatcher's arm (a copy of a subroutine,
                                // see `procedural::arm_home`) runs it for
                                // instance `id`, whose scope its `%m` names;
                                // the arms of member accesses have no such
                                // homes and keep the caller's scope. The
                                // arms of the cases inside are expanded
                                // after this one, so they see the number.
                                let arm = crate::procedural::arm_home();
                                crate::procedural::visit_site_homes(&mut body, &mut |home| {
                                    if home.as_ref() == Some(&arm) {
                                        *home = Some(celox_design::SiteHome::Instance(id));
                                    }
                                });
                                body
                            },
                        });
                    }
                }
                *items = expanded;
            }
            Stmt::WaitEvent(events) => {
                let watched = |event: &crate::procedural::EventItemBase<Expr>| {
                    mentioned(&event.expr).or_else(|| event.iff.as_ref().and_then(mentioned))
                };
                if !events.iter().any(|event| watched(event).is_some()) {
                    return;
                }
                let mut expanded = Vec::new();
                for event in std::mem::take(events) {
                    let Some(interface) = watched(&event) else {
                        expanded.push(event);
                        continue;
                    };
                    for &id in ids.get(&interface).into_iter().flatten() {
                        expanded.push(crate::procedural::EventItemBase {
                            edge: event.edge,
                            expr: for_instance(event.expr.clone(), interface, id),
                            iff: event
                                .iff
                                .clone()
                                .map(|iff| for_instance(iff, interface, id)),
                        });
                    }
                }
                *events = expanded;
            }
            _ => {}
        });
    }

    /// The signals of the members of each instance in `ids` of the
    /// interfaces whose member placeholders `signals` declares.
    pub(super) fn instance_signals(
        signals: &[Signal],
        ids: &HashMap<DefinitionId, Vec<u32>>,
    ) -> Vec<Signal> {
        let mut found = Vec::new();
        for signal in signals {
            // A static variable of an interface subroutine refers to
            // the storage of the selected interface instance (13.3.2).
            if let Some(VirtualInterfaceSignal::StaticPlaceholder { .. }) =
                VirtualInterfaceSignal::of(&signal.name)
            {
                found.extend(
                    static_names(&signal.name, ids)
                        .into_iter()
                        .map(|name| Signal {
                            hierarchical: Some(name.clone()),
                            name,
                            ..signal.clone()
                        }),
                );
                continue;
            }
            let Some(VirtualInterfaceSignal::Placeholder {
                definition: interface,
                member,
            }) = VirtualInterfaceSignal::of(&signal.name)
            else {
                continue;
            };
            for &id in ids.get(&interface).into_iter().flatten() {
                let name = VirtualInterfaceSignal::Member {
                    id,
                    member: member.clone(),
                }
                .name();
                found.push(Signal {
                    hierarchical: Some(name.clone()),
                    name,
                    ..signal.clone()
                });
            }
        }
        found
    }
}

impl Module {
    /// Replace the placeholders through which this module's virtual
    /// interface accesses reach the selected interface instance with the
    /// instances of the elaborated design, `ids` mapping each interface to
    /// the ids of its instances (IEEE 1800-2023 25.9). Analysis builds each
    /// access once, independently of the elaborated hierarchy; this repeats
    /// it for each instance, and declares the signals of the instances'
    /// members in place of the placeholders.
    ///
    /// The overrides of the module classes of the design (see
    /// [`ExportedOverride`]) join the module's dispatchers first: those
    /// that read the items of their module instance select it as a call
    /// through a virtual interface selects an interface instance, and are
    /// repeated for each instance alike.
    pub fn expand_instances(&mut self, expansion: &InstanceExpansion<'_>) {
        use virtual_instances::{expand_expr, expand_stmts};
        self.inject_overrides(expansion);
        let ids = expansion.ids;
        let expand = |expr: &mut Expr| {
            *expr = expand_expr(std::mem::replace(expr, Expr::Literal(String::new())), ids);
        };
        self.assignments.clear();
        for process in &mut self.comb_processes {
            for assignment in Arc::make_mut(&mut process.assignments).make_mut() {
                expand(&mut assignment.rhs);
                virtual_instances::expand_lvalue(&mut assignment.lhs, ids);
            }
            expand_stmts(Arc::make_mut(&mut process.body).as_mut_slice(), ids);
            expand_stmts(&mut process.sensitivity_body, ids);
        }
        for process in &mut self.ff_processes {
            expand_stmts(Arc::make_mut(&mut process.body).as_mut_slice(), ids);
        }
        for process in &mut self.initial_processes {
            expand_stmts(&mut process.body, ids);
        }
        let expand_subroutine = |subroutine: &mut Subroutine| {
            expand_stmts(&mut subroutine.body, ids);
            expand_stmts(&mut subroutine.sensitivity_body, ids);
            subroutine.persistent_locals = std::mem::take(&mut subroutine.persistent_locals)
                .iter()
                .flat_map(|name| virtual_instances::static_names(name, ids))
                .collect();
            for param in &mut subroutine.params {
                if let Some(default) = &mut param.default {
                    expand(default);
                }
            }
        };
        // A subroutine shared with other modules is copied for this one
        // when it reaches the instances, as those of its classes may.
        for subroutine in &mut self.subroutines {
            if virtual_instances::mentioned_by(subroutine) {
                expand_subroutine(Arc::make_mut(subroutine));
            } else {
                #[cfg(debug_assertions)]
                {
                    let mut expanded = (**subroutine).clone();
                    expand_subroutine(&mut expanded);
                    debug_assert!(
                        expanded == **subroutine,
                        "expanding the instances changes `{}`, which names no placeholder",
                        subroutine.name
                    );
                }
            }
        }
        for subroutine in &mut self.declaration_subroutines {
            expand_subroutine(subroutine);
        }
        let members = virtual_instances::instance_signals(&self.signals, ids);
        self.signals
            .retain(|signal| !crate::ast::virtual_interfaces::is_placeholder_signal(&signal.name));
        self.signals.extend(members);
    }
}

#[cfg(test)]
mod pruned_tests {
    #[test]
    #[should_panic(expected = "internal error: the lowering of `p` calls `p::f`")]
    fn a_call_of_a_subroutine_the_module_does_not_carry_is_an_internal_error() {
        super::check_carried("p", &["p::f".to_owned(), "p::g".to_owned()], "p::f");
    }

    #[test]
    fn a_name_the_module_never_had_is_no_error() {
        // A DPI-C import, which no module carries as a subroutine.
        super::check_carried("p", &["p::f".to_owned()], "c_function");
    }
}
