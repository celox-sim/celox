//! The symbols one scope makes visible to another: the items of a package,
//! and the package items a module or package imports (IEEE 1800-2023 26).
//!
//! A package is analyzed once, with the collectors that analyze a module.
//! Its symbols are then exported under their qualified names, `p::x`, and
//! every reference a body makes to another item of the package, or to an
//! item the package imports, is bound to that item's qualified name. A scope
//! that uses packages starts its own analysis from the symbols of those
//! packages, plus an alias for each name its imports make visible.

use super::*;

/// Constants and type aliases of the enclosing module specialization
/// visible to an instance of a nested declaration (IEEE 1800-2023 23.4).
/// The sorted entries distinguish specializations without depending on
/// declaration traversal or hash table order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct EnclosingScope {
    // The same program under two interface instances must bind to
    // the corresponding signals and subroutines of its host (24.3).
    interface: Option<Vec<ProgramMember>>,
    aliases: Vec<(String, Type)>,
    constants: Vec<(String, i128)>,
    literals: Vec<(String, String)>,
    types: Vec<(String, EnclosingConstant)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ProgramMember {
    name: String,
    target: String,
    callable: bool,
}

// Interned type IDs belong to one analysis. Specializations can be visited
// again in another analysis, so compare their frozen declaration types.
#[derive(Debug, Clone)]
struct EnclosingConstant(semantic_types::ConstantType);

impl PartialEq for EnclosingConstant {
    fn eq(&self, other: &Self) -> bool {
        self.0.declared_type() == other.0.declared_type()
    }
}

impl Eq for EnclosingConstant {}

impl std::hash::Hash for EnclosingConstant {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.declared_type().hash(state);
    }
}

impl EnclosingScope {
    pub(super) fn children<'a>(tree: &'a AnalysisContext<'_>) -> HashSet<&'a str> {
        let native = tree.declarations();
        let Ok(parent) = tree.root_unit() else {
            return HashSet::default();
        };
        parent
            .children
            .iter()
            .filter_map(|id| {
                let child = native.unit(*id);
                (child.kind.is_module_like() && !child.external).then(|| tree.module_key(child))
            })
            .collect()
    }

    pub(super) fn capture(dims: &PackedDimensions) -> Option<Arc<Self>> {
        // Bind dimensions here, before a child can shadow a name used
        // in a typedef's declaration.
        let mut aliases = dims
            .type_aliases
            .iter()
            .filter(|(n, _)| !n.contains("::"))
            .map(|(n, ty)| {
                (
                    n.clone(),
                    procedural::scoped_type(ty.clone(), &dims.const_env),
                )
            })
            .collect::<Vec<_>>();
        let mut constants = dims
            .const_env
            .iter()
            .filter(|(k, _)| {
                !split_marker(k)
                    .map_or(k.as_str(), |(_, n)| n)
                    .contains("::")
            })
            .map(|(k, v)| (k.clone(), *v))
            .collect::<Vec<_>>();
        let mut literals = dims
            .parameter_values
            .iter()
            .filter_map(|(n, v)| match v {
                Expr::Literal(s) if !n.contains("::") => Some((n.clone(), s.clone())),
                _ => None,
            })
            .collect::<Vec<_>>();
        let mut types = dims
            .constant_types
            .iter()
            .filter(|(name, _)| !name.contains("::"))
            .map(|(name, ty)| (name.clone(), EnclosingConstant(ty.clone())))
            .collect::<Vec<_>>();
        if aliases.is_empty() && constants.is_empty() && literals.is_empty() && types.is_empty() {
            return None;
        }
        aliases.sort_by(|a, b| a.0.cmp(&b.0));
        types.sort_by(|a, b| a.0.cmp(&b.0));
        constants.sort_unstable();
        literals.sort_unstable();
        Some(Arc::new(Self {
            aliases,
            constants,
            literals,
            types,
            interface: None,
        }))
    }

    pub(super) fn bind_interface(
        enclosing: &mut Option<Arc<Self>>,
        names: &HashMap<String, String>,
        symbols: &ScopeSymbols,
    ) {
        let owner = Arc::make_mut(enclosing.get_or_insert_with(Arc::default));
        if let Some(members) = &mut owner.interface {
            // A further interface instance changes how the host names
            // these objects. It does not introduce new lexical members.
            for member in members {
                if let Some(bound) = names.get(&member.target) {
                    member.target.clone_from(bound);
                }
            }
            return;
        }
        let calls = symbols
            .subroutines
            .iter()
            .map(|s| s.name.as_str())
            .chain(symbols.subroutine_params.keys().map(String::as_str))
            .chain(symbols.dpi_imports.iter().map(|item| item.name()))
            .collect::<HashSet<_>>();
        // Keep the paths a program can spell (inner.value) alongside
        // the local names the binder uses for them (inner$value).
        let mut members = names
            .keys()
            .map(|name| (name, name))
            .chain(&symbols.interface_members)
            .filter_map(|(name, local)| {
                Some(ProgramMember {
                    name: name.clone(),
                    target: names.get(local)?.clone(),
                    callable: calls.contains(local.as_str()),
                })
            })
            .collect::<Vec<_>>();
        members.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        owner.interface = Some(members);
    }

    fn interface_member(&self, name: &str) -> Option<&ProgramMember> {
        let members = self.interface.as_ref()?;
        let i = members
            .binary_search_by(|m| m.name.as_str().cmp(name))
            .ok()?;
        Some(&members[i])
    }

    /// A call from a program looks in its interface before the host module.
    pub fn interface_subroutine(&self, name: &str) -> Option<&str> {
        self.interface_member(name)
            .filter(|m| m.callable)
            .map(|m| m.target.as_str())
    }

    /// A bare signal name can come from a program's lexical parent, but
    /// cannot cross an interface to the module instantiating it (24.3).
    pub fn parent_signal<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        if self.interface.is_none() {
            return Some(name);
        }
        self.interface_signal(name)
    }

    /// The host name of a signal or parameter in the program's enclosing interface.
    pub fn interface_signal(&self, name: &str) -> Option<&str> {
        self.interface_member(name)
            .filter(|m| !m.callable)
            .map(|m| m.target.as_str())
    }

    pub(super) fn symbols(&self) -> ScopeSymbols {
        let mut symbols = ScopeSymbols {
            type_aliases: self.aliases.iter().cloned().collect(),
            constant_types: self
                .types
                .iter()
                .map(|(name, ty)| (name.clone(), ty.0.clone()))
                .collect(),
            const_env: self.constants.iter().cloned().collect(),
            parameter_values: self
                .literals
                .iter()
                .map(|(n, v)| (n.clone(), Expr::Literal(v.clone())))
                .collect(),
            ..Default::default()
        };
        // Numeric parameters are normally omitted from parameter_values:
        // lowering can read the module's own parameter declarations. A
        // nested module has no such declaration for its parent's names.
        for (name, ty) in parameter_types_from_const_env(&symbols.const_env) {
            if let Some(&value) = symbols.const_env.get(&name)
                && ty.width <= MAX_CONSTANT_VALUE_BITS
            {
                symbols.parameter_values.entry(name).or_insert_with(|| {
                    Expr::Literal(format_typed_parameter_literal(value, ty.width, ty.signed))
                });
            }
        }
        symbols
    }
}

/// A downward scope has priority over the enclosing module name (23.8).
/// Only fold a module-qualified reference to a local one when no
/// downward scope visible at the reference shadows that qualifier.
pub(super) fn scope_name_unshadowed(
    native: &celox_sv_syntax::Declarations,
    unit: &celox_sv_syntax::Unit,
    qualifier: &str,
    at: usize,
) -> bool {
    use celox_sv_syntax::{BodyItemKind, TokenRange};
    let within = |range: TokenRange| unit.body.start <= range.start && range.end <= unit.body.end;
    // Resolve enclosing scopes only for names that actually collide.
    let mut blocks = None;
    let mut visible = |range: TokenRange, label: bool| {
        // A label is declared in the parent scope. An unbracketed
        // generate branch, in contrast, is already inside its implicit
        // block even if the two token ranges are identical.
        let excludes = |scope: TokenRange| {
            scope.start <= range.start
                && range.end <= scope.end
                && !(label && scope == range)
                && !scope.range().contains(&at)
        };
        let Ok(blocks) = blocks.get_or_insert_with(|| interfaces::generate_blocks(unit, native))
        else {
            return true;
        };
        !blocks
            .iter()
            .any(|&id| excludes(native.body_item(id).tokens))
            && !native.all_units().any(|unit| excludes(unit.tokens))
            && !native.classes.iter().any(|c| excludes(c.tokens))
            && !native
                .subroutines
                .iter()
                .any(|s| range != s.tokens && excludes(s.tokens))
            && !native
                .statements
                .iter()
                .any(|s| excludes(s.tokens) && statement_scope(s, native))
    };
    for statement in &native.statements {
        if within(statement.tokens)
            && statement_label(statement).is_some_and(|name| name.value() == qualifier)
            && visible(statement.tokens, true)
        {
            return false;
        }
    }
    for item in native.body_items.iter().filter(|i| within(i.tokens)) {
        let shadows = match &item.kind {
            BodyItemKind::Instance(id) => native
                .instantiation(*id)
                .instances
                .iter()
                .any(|i| i.name.value() == qualifier),
            BodyItemKind::Subroutine(id) => {
                let sub = native.subroutine(*id);
                sub.scope.is_empty() && sub.name.value() == qualifier
            }
            BodyItemKind::Block {
                leading_label,
                label,
                ..
            } => label
                .as_ref()
                .or(leading_label.as_ref())
                .is_some_and(|name| name.value() == qualifier),
            _ => false,
        };
        if shadows && visible(item.tokens, matches!(item.kind, BodyItemKind::Block { .. })) {
            return false;
        }
    }
    true
}

/// For and foreach labels name the block enclosing the iteration variables.
pub(super) fn statement_label(
    statement: &celox_sv_syntax::Statement,
) -> Option<&celox_sv_syntax::Name> {
    if let celox_sv_syntax::StatementKind::Loop { kind, .. } = &statement.kind
        && loop_scope(kind)
    {
        statement.label.as_ref()
    } else {
        statement.block_name()
    }
}

/// Even an unnamed block can introduce a scope (9.3.4, 12.7).
pub(super) fn statement_scope(
    statement: &celox_sv_syntax::Statement,
    native: &celox_sv_syntax::Declarations,
) -> bool {
    use celox_sv_syntax::StatementKind;
    match &statement.kind {
        StatementKind::Block { items, .. } | StatementKind::Parallel { items, .. } => {
            statement.block_name().is_some()
                || items
                    .iter()
                    .any(|id| matches!(native.statement(*id).kind, StatementKind::Declaration(_)))
        }
        StatementKind::Loop { kind, .. } => loop_scope(kind),
        _ => false,
    }
}

/// A loop that declares its iteration variables has an implicit
/// enclosing block (12.7.1, 12.7.3).
fn loop_scope(kind: &celox_sv_syntax::LoopSyntax) -> bool {
    use celox_sv_syntax::{ForInitialization, LoopSyntax};
    match kind {
        LoopSyntax::For(header) => matches!(
            header.initialization,
            Some(ForInitialization::Declarations(_))
        ),
        LoopSyntax::Foreach(_) => true,
        _ => false,
    }
}

/// Marks an already bound module signal during procedural name resolution.
/// A NUL cannot occur in a source identifier; this prefix never reaches the IR.
pub(super) const QUALIFIED_MODULE_SIGNAL: &str = "\0module:";

/// The symbols of a scope, independent of the syntax they came from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct ScopeSymbols {
    /// User package qualifiers precede implicit std declarations (26.7).
    pub package_scopes: HashSet<String>,
    /// The subroutines of every package of the design, which a scope copies
    /// when its calls reach them though it imports no package that has them
    /// (see [`packages::DesignSubroutines`]).
    pub design_subroutines: packages::SharedDesignSubroutines,
    /// Declaration inspection omits executable bodies; it is not simulation validation.
    pub declarations_only: bool,
    /// Constant values of parameters and enum members, with their type
    /// markers.
    pub const_env: ConstEnv,
    /// Literal values of parameters and enum members.
    pub parameter_values: HashMap<String, Expr>,
    pub parameters: Vec<Parameter>,
    pub type_aliases: TypeAliases,
    /// The names of every type the scope declares, also those the binder
    /// does not bind (yet), so that its importers tell a type that has no
    /// binding from a name that no type has.
    pub type_declarations: HashSet<String>,
    /// Bound type parameters, keyed by native declaration ownership.
    pub type_parameter_bindings: HashMap<celox_sv_syntax::ParameterId, Type>,
    pub pattern_parameter_bindings: HashMap<celox_sv_syntax::ParameterId, BoundPattern>,
    pub enum_constants: EnumMemberConstants,
    pub constant_types: HashMap<String, semantic_types::ConstantType>,
    pub functions: HashMap<String, Function>,
    pub function_return_types: HashMap<String, FunctionReturnMetadata>,
    pub constant_functions: const_functions::ConstantFunctions,
    pub subroutine_params: HashMap<String, Vec<String>>,
    pub subroutine_shapes: HashMap<String, Arc<Vec<VariableDimensions>>>,
    /// The direction of each argument of each subroutine the scope makes
    /// visible, from its declaration: a scope binds its calls without the
    /// subroutine's body.
    pub subroutine_directions: Arc<HashMap<String, Vec<crate::procedural::ParamDirection>>>,
    pub subroutines: Vec<Arc<Subroutine>>,
    pub locals: Vec<Arc<LocalVariable>>,
    pub dpi_imports: Vec<crate::ir::DpiImport>,
    /// Array parameters and constant variables, which are constant signals
    /// copied into each scope, and their initializers.
    pub signals: Vec<Signal>,
    pub ports: Vec<Port>,
    /// Package variables: each scope's signal denotes the package's object.
    pub state_signals: Vec<Signal>,
    pub initial_processes: Vec<InitialProcess>,
    pub comb_processes: Vec<CombProcess>,
    pub ff_processes: Vec<FfProcess>,
    /// The names imports make visible, and the qualified names they denote.
    pub aliases: HashMap<String, String>,
    /// Hierarchical interface member paths bound to semantic signal names.
    pub interface_members: HashMap<String, String>,
    /// Clocking blocks by bound event name. The clockvar names are local
    /// to the block, and their output skews are already in precision ticks.
    pub clocking_outputs: clocking::InterfaceOutputs,
    /// The hierarchical names of parameters of other instances, and the
    /// typed literals of their values (IEEE 1800-2023 23.6).
    pub hierarchical_constants: HashMap<String, (String, Type)>,
    /// The hierarchical names of the bodies of the scope's interface
    /// instances that their bodies do not declare, by instance handle, as
    /// the scope resolved them (IEEE 1800-2023 23.8; see
    /// [`crate::InterfaceBodyScope`]).
    pub outward_names: HashMap<String, Vec<HierarchicalSignal>>,
    /// The paths of `interface_members` that are hierarchical names of the
    /// scope's own declarations.
    pub local_aliases: HashSet<String>,
    pub instance_aliases: crate::ir::InstanceAliases,
    /// The variables and nets of the scope that `force` statements of
    /// other modules force through hierarchical names (IEEE 1800-2023
    /// 10.6.2), which have their force controls here.
    pub external_forces: Vec<String>,
    /// Parameters inherited from the ports of an interface instance. A consumer
    /// needs these alongside the instance's own parameters to rebuild its view.
    pub interface_port_parameters: HashMap<String, Vec<ParameterOverride>>,
    pub interface_types: HashMap<String, String>,
    /// Port handles (including array elements) through which an interface
    /// typedef may be referenced in this scope (IEEE 1800-2023 6.18).
    pub interface_port_handles: HashSet<String>,
    /// The modport of each interface port handle declared with one.
    pub interface_modports: HashMap<String, String>,
    /// The parameter values of each interface instance or port handle of a
    /// parameterized interface that virtual interface types name (25.9).
    pub interface_arguments: HashMap<String, Arc<[i128]>>,
    /// The generate blocks that hold each interface instance of a generate
    /// scope, outermost first (see [`crate::InterfaceBodyScope::blocks`]).
    pub interface_blocks: HashMap<String, Arc<[String]>>,
    pub interface_arrays: HashMap<String, interface_binding::ArrayBinding>,
    pub interface_scopes: HashMap<String, interface_binding::ScopeBinding>,
    pub interface_declarations: HashSet<celox_sv_syntax::BodyItemId>,
    /// The variables and subroutines of the interface instances the scope
    /// binds, by their bound names: state of the scope, as the instances'
    /// signals and processes are (see `ScopeElaboration::exported_locals`).
    pub instance_items: HashSet<String>,
    /// Programs of bound interface instances remain distinct children (24.3).
    pub interface_programs: Vec<Instance>,
    /// Callable names reached through an instance, including nested and
    /// generated interfaces (see [`crate::ir::GenerateScopes`]).
    pub interface_calls: HashMap<Vec<String>, (String, usize)>,
    pub interface_instances:
        HashMap<interface_binding::InstanceKey, interface_binding::InstanceBinding>,
    /// The names the imports of a generate block bind there to another
    /// declaration than outside it, by the native body identity of the block.
    pub generate_imports: HashMap<celox_sv_syntax::BodyItemId, HashMap<String, String>>,
    /// What the imports a procedural block or a subroutine body declares
    /// bind, by the source offset of its first import: the names the block
    /// references, with the declarations its imports give them, looked up
    /// as in generate blocks (IEEE 1800-2023 26.3). The block's statements
    /// after the import are analyzed with them.
    pub block_imports: HashMap<usize, HashMap<String, String>>,
    /// The names the imports of the procedural blocks being analyzed bind
    /// to package subroutines and DPI imports: a call of one calls that
    /// declaration, as a call naming it with its package does.
    pub block_calls: HashMap<String, String>,
    /// The classes the scope declares, laid out, by their qualified names
    /// (IEEE 1800-2023 26.3): a scope that uses them may be analyzed from
    /// another source, without their declarations.
    pub classes: Vec<Arc<classes::Class>>,
    /// The classes whose objects code the scope lowers for another scope
    /// may handle, beyond those it uses: those an interface instance bound
    /// into it sees, through its own imports, whose processes and
    /// subroutines the scope lowers. Their objects reach the dispatchers and
    /// casts lowered here (see [`classes::visible_classes`]), but the
    /// scope's own source does not see their names.
    pub object_classes: Vec<Arc<classes::Class>>,
    /// Class-declared types, frozen in each specialization's declaration
    /// environment before another source imports them (8.23, 8.25).
    pub class_member_types: HashMap<String, HashMap<String, Type>>,
    /// The scope-level covergroup types the scope declares (IEEE 1800-2023
    /// 19.3), which a scope that uses them finds by their names. Their
    /// subroutines are among `subroutines`.
    pub covergroups: Vec<Arc<covergroups::Covergroup>>,
    pub inline_randomizations: Vec<classes::constraints::InlineRequest>,
    /// The compilation unit of a scope that names none of its items, which
    /// it takes when a specialization of a package class it takes names an
    /// item of the unit (see `Module::from_selected_scope`).
    pub unit: Option<Arc<DeferredUnit>>,
    /// The functions and tasks of other instances that the scope's
    /// hierarchical names call (IEEE 1800-2023 23.8), by their signatures.
    pub hierarchical_subroutines: Vec<HierarchicalSubroutine>,
    /// Aliases for local subroutines and calls imported for interface bodies.
    pub local_calls: HashMap<String, String>,
    pub hierarchical_dpi: Vec<crate::ir::DpiImport>,
    /// Non-fatal IEEE 1800-2023 §20.11 elaboration messages exported by bound
    /// interface instances into their host scope.
    pub elaboration_messages: Vec<crate::ir::ElaborationDiagnostic>,
}

/// The compilation unit a scope takes only if a specialization it takes
/// names one of the unit's items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DeferredUnit {
    /// The identities of the items the unit declares, which tell them from
    /// the items of the units of other sources (3.12.1).
    pub items: Vec<String>,
    /// The unit's symbols, or why it cannot be analyzed, which the scope
    /// reports when it takes the unit.
    pub symbols: Result<ScopeSymbols, crate::AnalyzerError>,
}

impl DeferredUnit {
    /// Whether `name`, a qualified name such as that of a specialization,
    /// names an item of the unit.
    pub fn named_by(&self, name: &str) -> bool {
        name.contains("$unit::") && self.items.iter().any(|item| name.contains(item.as_str()))
    }

    /// The unit's symbols when one of `names`, those of the specializations
    /// the scope takes, names an item of it, or why the unit cannot be
    /// analyzed.
    pub fn taken<'a>(
        &self,
        mut names: impl Iterator<Item = &'a str>,
    ) -> Result<Option<&ScopeSymbols>, crate::AnalyzerError> {
        if !names.any(|name| self.named_by(name)) {
            return Ok(None);
        }
        self.symbols.as_ref().map(Some).map_err(Clone::clone)
    }
}

#[cfg(test)]
mod deferred_unit_tests {
    use super::*;

    #[test]
    fn a_deferred_unit_is_taken_only_for_its_items_and_reports_its_error() {
        let unit = |symbols| DeferredUnit {
            items: vec!["$unit::C@0000000000000001".into()],
            symbols,
        };
        let named = ["p::Reg#(T=$unit::C@0000000000000001)"];
        let other = ["p::Reg#(T=$unit::C@0000000000000002)", "p::Reg#(T=int)"];
        let analyzed = unit(Ok(ScopeSymbols::default()));
        assert!(analyzed.taken(other.into_iter()).unwrap().is_none());
        assert!(analyzed.taken(named.into_iter()).unwrap().is_some());
        // A unit that cannot be analyzed is reported when a specialization
        // names an item of it, and only then.
        let error = crate::AnalyzerError::Unsupported("union".into());
        let failed = unit(Err(error.clone()));
        assert!(failed.taken(other.into_iter()).unwrap().is_none());
        assert_eq!(failed.taken(named.into_iter()).unwrap_err(), error);
    }
}

/// The name a reference to item `name` of `package` has in the scope being
/// analyzed: `package::name`, or `name` inside the package itself.
pub(super) fn qualified_name(tree: &AnalysisContext<'_>, package: &str, name: &str) -> String {
    if tree.package.as_deref() == Some(package) {
        name.to_string()
    } else {
        format!("{package}::{name}")
    }
}

/// The symbols the scope being analyzed imports.
pub(super) fn imported(tree: &AnalysisContext<'_>) -> Arc<ScopeSymbols> {
    tree.imported.clone()
}

/// The name a constant-environment marker key describes, with the marker
/// text before it.
pub(super) fn split_marker(key: &str) -> Option<(&str, &str)> {
    const FIXED: [&str; 17] = [
        "__parameter::element_members::",
        "__parameter::local::",
        "__parameter::members::",
        "__parameter::elements::",
        "__parameter::unbounded::",
        "__parameter::width::",
        "__parameter::signed_element::",
        "__parameter::signed::",
        "__parameter::two_state::",
        "__parameter::dimensions::",
        "__parameter::rank::",
        "__enum::",
        "__variable::bits::",
        "__variable::size::",
        "__variable::signed::",
        "__variable::unpacked_dimensions::",
        "__variable::dimensions::",
    ];
    for prefix in FIXED {
        if let Some(name) = key.strip_prefix(prefix) {
            return Some((prefix, name));
        }
    }
    // `__{parameter,variable}::dimension::{index}::{bound}::{name}`
    if let Some(rest) = key
        .strip_prefix("__parameter::dimension::")
        .or_else(|| key.strip_prefix("__variable::dimension::"))
    {
        let mut parts = rest.splitn(3, "::");
        let (index, bound, name) = (parts.next()?, parts.next()?, parts.next()?);
        let prefix_len = key.len() - name.len();
        debug_assert_eq!(&key[prefix_len - 2..prefix_len], "::");
        let _ = (index, bound);
        return Some((&key[..prefix_len], name));
    }
    // `__parameter::element_member::{offset,type}::{path}::{name}`
    if let Some(rest) = key.strip_prefix("__parameter::element_member::") {
        let mut parts = rest.splitn(3, "::");
        let (_, _, name) = (parts.next()?, parts.next()?, parts.next()?);
        return Some((&key[..key.len() - name.len()], name));
    }
    // `__parameter::element::{fact}::{name}`
    if let Some(rest) = key.strip_prefix("__parameter::element::") {
        let (_, name) = rest.split_once("::")?;
        return Some((&key[..key.len() - name.len()], name));
    }
    // `__parameter::member::{value,type}::{path}::{name}`
    if let Some(rest) = key.strip_prefix("__parameter::member::") {
        let mut parts = rest.splitn(3, "::");
        let (_, _, name) = (parts.next()?, parts.next()?, parts.next()?);
        return Some((&key[..key.len() - name.len()], name));
    }
    key.strip_prefix("__parameter::")
        .map(|name| ("__parameter::", name))
}

impl ScopeSymbols {
    /// Constant arrays are exported as signals and their initializing
    /// assignments. A package import can also expose a local alias.
    pub(super) fn array_parameter_values(&self) -> impl Iterator<Item = (String, Expr)> + '_ {
        self.initial_processes.iter().flat_map(|process| {
            process.body.iter().filter_map(|statement| match statement {
                Stmt::Assign {
                    lhs: LValue::Ident(name),
                    rhs,
                    ..
                } => Some((name.clone(), rhs.clone())),
                _ => None,
            })
        })
    }

    /// The signal bound to a hierarchical or interface path in this scope.
    /// A qualified reference to this module keeps the module declaration's
    /// storage and shape when a local declaration hides its simple name.
    pub(super) fn member_binding(
        &self,
        path: &str,
        dimensions: &PackedDimensions,
    ) -> Option<Cow<'_, str>> {
        let name = self.interface_members.get(path)?;
        if self.local_aliases.contains(path) {
            for prefix in [generate::OUTER_BINDING, QUALIFIED_MODULE_SIGNAL] {
                let qualified = format!("{prefix}{name}");
                if dimensions.get(&qualified).is_some() {
                    return Some(Cow::Owned(qualified));
                }
            }
        }
        Some(Cow::Borrowed(name))
    }

    /// The subroutine a hierarchical path calls (IEEE 1800-2023 23.8).
    pub(super) fn hierarchical_subroutine(&self, path: &str) -> Option<&str> {
        self.local_calls.get(path).map(String::as_str).or_else(|| {
            self.hierarchical_subroutines
                .iter()
                .find(|subroutine| subroutine.paths.iter().any(|candidate| candidate == path))
                .map(|subroutine| subroutine.name.as_str())
        })
    }

    /// Add the symbols of `other` that this scope does not already have.
    pub fn extend(&mut self, other: &ScopeSymbols) {
        self.package_scopes
            .extend(other.package_scopes.iter().cloned());
        extend_unnamed(
            &mut self.inline_randomizations,
            &other.inline_randomizations,
            |request| &request.key,
        );
        extend_unnamed(&mut self.classes, &other.classes, |class| &*class.name);
        extend_unnamed(&mut self.object_classes, &other.object_classes, |class| {
            &*class.name
        });
        extend_unnamed(&mut self.covergroups, &other.covergroups, |model| {
            &*model.name
        });
        extend_missing(&mut self.class_member_types, &other.class_member_types);
        for (name, value) in &other.const_env {
            self.const_env.entry(name.clone()).or_insert(*value);
        }
        for (name, value) in &other.parameter_values {
            self.parameter_values
                .entry(name.clone())
                .or_insert_with(|| value.clone());
        }
        extend_unnamed(&mut self.parameters, &other.parameters, |parameter| {
            &*parameter.name
        });
        extend_missing(&mut self.interface_members, &other.interface_members);
        extend_missing(&mut self.clocking_outputs, &other.clocking_outputs);
        extend_missing(
            &mut self.hierarchical_constants,
            &other.hierarchical_constants,
        );
        extend_missing(
            &mut self.interface_port_parameters,
            &other.interface_port_parameters,
        );
        extend_missing(&mut self.interface_types, &other.interface_types);
        self.interface_port_handles
            .extend(other.interface_port_handles.iter().cloned());
        extend_missing(&mut self.interface_arguments, &other.interface_arguments);
        extend_missing(&mut self.interface_blocks, &other.interface_blocks);
        extend_missing(&mut self.interface_arrays, &other.interface_arrays);
        extend_missing(&mut self.interface_scopes, &other.interface_scopes);
        self.interface_declarations
            .extend(other.interface_declarations.iter().copied());
        self.instance_items
            .extend(other.instance_items.iter().cloned());
        extend_missing(&mut self.type_aliases, &other.type_aliases);
        self.type_declarations
            .extend(other.type_declarations.iter().cloned());
        extend_missing(
            &mut self.enum_constants.numbers,
            &other.enum_constants.numbers,
        );
        extend_missing(&mut self.enum_constants.exprs, &other.enum_constants.exprs);
        extend_missing(&mut self.enum_constants.types, &other.enum_constants.types);
        extend_missing(
            &mut self.enum_constants.declarations,
            &other.enum_constants.declarations,
        );
        extend_missing(&mut self.constant_types, &other.constant_types);
        extend_missing(&mut self.functions, &other.functions);
        extend_missing(
            &mut self.function_return_types,
            &other.function_return_types,
        );
        self.constant_functions
            .extend_missing(&other.constant_functions);
        extend_missing(&mut self.subroutine_params, &other.subroutine_params);
        extend_missing(&mut self.subroutine_shapes, &other.subroutine_shapes);
        // Shared until a scope adds to them.
        if self.subroutine_directions.is_empty() {
            self.subroutine_directions = other.subroutine_directions.clone();
        } else if !other.subroutine_directions.is_empty()
            && !Arc::ptr_eq(&self.subroutine_directions, &other.subroutine_directions)
        {
            extend_missing(
                Arc::make_mut(&mut self.subroutine_directions),
                &other.subroutine_directions,
            );
        }
        extend_unnamed(&mut self.subroutines, &other.subroutines, |subroutine| {
            &*subroutine.name
        });
        extend_unnamed(&mut self.locals, &other.locals, |local| &*local.name);
        extend_unnamed(&mut self.state_signals, &other.state_signals, |signal| {
            &*signal.name
        });
        let added = extend_unnamed(&mut self.signals, &other.signals, |signal| &*signal.name);
        if added > 0 {
            let added = self.signals[self.signals.len() - added..]
                .iter()
                .map(|signal| signal.name.as_str())
                .collect::<HashSet<_>>();
            for process in &other.initial_processes {
                if initializes_any(process, &added) && !self.initial_processes.contains(process) {
                    self.initial_processes.push(process.clone());
                }
            }
        }
        self.ports.extend(other.ports.iter().cloned());
        self.comb_processes
            .extend(other.comb_processes.iter().cloned());
        self.ff_processes.extend(other.ff_processes.iter().cloned());
        extend_unnamed(&mut self.dpi_imports, &other.dpi_imports, |import| {
            import.name()
        });
    }

    /// Import a group of names in order. Index only the targets' marker
    /// keys so a large wildcard import visits the package constants once.
    pub(super) fn alias_many<'a>(
        &mut self,
        mut bindings: impl ExactSizeIterator<Item = (&'a str, &'a str)> + Clone,
    ) {
        if bindings.len() <= 1 {
            if let Some((name, target)) = bindings.next() {
                self.alias(name, target);
            }
            return;
        }
        let mut markers: HashMap<&str, Vec<String>> = bindings
            .clone()
            .map(|(_, target)| (target, Vec::new()))
            .collect();
        for key in self.const_env.keys() {
            if let Some((_, target)) = split_marker(key)
                && let Some(keys) = markers.get_mut(target)
            {
                keys.push(key.clone());
            }
        }
        for (name, target) in bindings {
            let mut updates = Vec::new();
            if let Some(&value) = self.const_env.get(target) {
                updates.push((name.to_owned(), value));
            }
            for key in &markers[target] {
                let prefix = &key[..key.len() - target.len()];
                updates.push((format!("{prefix}{name}"), self.const_env[key]));
            }
            // A later binding can import an earlier one. Read its current
            // values and index any additional keys produced by this import.
            for (key, value) in updates {
                if let Some((_, marked)) = split_marker(&key)
                    && let Some(keys) = markers.get_mut(marked)
                    && !self.const_env.contains_key(&key)
                {
                    keys.push(key.clone());
                }
                self.const_env.insert(key, value);
            }
            self.alias_declarations(name, target);
        }
    }

    /// Make the symbol `target` visible as `name` too, as an import makes a
    /// package item visible by its simple name (IEEE 1800-2023 26.3).
    /// Subroutines and DPI imports keep one entry: calls of `name` are bound
    /// to `target` after the scope is analyzed.
    pub fn alias(&mut self, name: &str, target: &str) {
        let markers: Vec<_> = self
            .const_env
            .iter()
            .filter_map(|(key, value)| {
                if key == target {
                    return Some((name.to_string(), *value));
                }
                let (prefix, marked) = split_marker(key)?;
                (marked == target).then(|| (format!("{prefix}{name}"), *value))
            })
            .collect();
        self.const_env.extend(markers);
        self.alias_declarations(name, target);
    }

    fn alias_declarations(&mut self, name: &str, target: &str) {
        self.aliases.insert(name.to_string(), target.to_string());
        if let Some(parameter) = self
            .parameters
            .iter()
            .find(|parameter| parameter.name == target)
            .cloned()
        {
            self.parameters.push(Parameter {
                name: name.to_string(),
                ..parameter
            });
        }
        alias_entry(&mut self.parameter_values, name, target);
        alias_entry(&mut self.type_aliases, name, target);
        if self.type_declarations.contains(target) {
            self.type_declarations.insert(name.to_string());
        }
        alias_entry(&mut self.enum_constants.numbers, name, target);
        alias_entry(&mut self.enum_constants.exprs, name, target);
        alias_entry(&mut self.enum_constants.types, name, target);
        alias_entry(&mut self.enum_constants.declarations, name, target);
        alias_entry(&mut self.constant_types, name, target);
        alias_entry(&mut self.functions, name, target);
        alias_entry(&mut self.function_return_types, name, target);
        self.constant_functions.alias(name, target);
        alias_entry(&mut self.subroutine_params, name, target);
        alias_entry(&mut self.subroutine_shapes, name, target);
        // A package variable is denoted by a signal of that name too.
        if let Some(signal) = self
            .state_signals
            .iter()
            .find(|signal| signal.name == target)
            .cloned()
        {
            self.state_signals.push(Signal {
                name: name.to_string(),
                ..signal
            });
        }
        // A constant signal, such as an array parameter, is copied with its
        // initializer under the name.
        if let Some(signal) = self.signals.iter().find(|signal| signal.name == target) {
            let signal = Signal {
                name: name.to_string(),
                ..signal.clone()
            };
            let names = HashMap::from_iter([(target.to_string(), name.to_string())]);
            let rename = Renamer { names: &names };
            let initializers: Vec<_> = self
                .initial_processes
                .iter()
                .filter(|process| initializes(process, target))
                .map(|process| InitialProcess {
                    creation_order: process.creation_order,
                    site: process.site.clone(),
                    condition: process.condition.clone(),
                    body: process
                        .body
                        .iter()
                        .filter(|stmt| stmt_initializes(stmt, target))
                        .cloned()
                        .map(|stmt| rename.stmt(stmt))
                        .collect(),
                    kind: process.kind,
                    validation_body: process
                        .validation_body
                        .iter()
                        .cloned()
                        .map(|stmt| rename.stmt(stmt))
                        .collect(),
                    synthetic: process.synthetic,
                    repeats: process.repeats,
                    assertion_clock_uses: process.assertion_clock_uses.clone(),
                    assertion_actions: process.assertion_actions,
                    arms_before_initial: process.arms_before_initial,
                    deadline: process.deadline.as_deref().map(|name| rename.name(name)),
                })
                .collect();
            self.signals.push(signal);
            self.initial_processes.extend(initializers);
        }
    }

    /// These symbols without those named in `names`.
    pub fn without(mut self, names: &HashSet<String>) -> ScopeSymbols {
        let kept = |name: &String| !names.contains(name);
        self.const_env.retain(|key, _| {
            !names.contains(split_marker(key).map_or(key.as_str(), |(_, name)| name))
        });
        self.parameter_values.retain(|name, _| kept(name));
        self.parameters.retain(|parameter| kept(&parameter.name));
        self.type_aliases.retain(|name, _| kept(name));
        self.type_declarations.retain(|name| kept(name));
        self.enum_constants.numbers.retain(|name, _| kept(name));
        self.enum_constants.exprs.retain(|name, _| kept(name));
        self.enum_constants.types.retain(|name, _| kept(name));
        self.enum_constants
            .declarations
            .retain(|name, _| kept(name));
        self.constant_types.retain(|name, _| kept(name));
        self.functions.retain(|name, _| kept(name));
        self.function_return_types.retain(|name, _| kept(name));
        self.constant_functions
            .retain(|name| kept(&name.to_string()));
        self.subroutine_params.retain(|name, _| kept(name));
        self.subroutine_shapes.retain(|name, _| kept(name));
        if names
            .iter()
            .any(|name| self.subroutine_directions.contains_key(name))
        {
            Arc::make_mut(&mut self.subroutine_directions).retain(|name, _| kept(name));
        }
        self.subroutines.retain(|subroutine| kept(&subroutine.name));
        self.locals.retain(|local| kept(&local.name));
        self.dpi_imports
            .retain(|import| kept(&import.name().to_string()));
        self.initial_processes.retain(|process| {
            !self
                .signals
                .iter()
                .any(|signal| names.contains(&signal.name) && initializes(process, &signal.name))
        });
        self.signals.retain(|signal| kept(&signal.name));
        self.state_signals.retain(|signal| kept(&signal.name));
        self
    }

    /// The names of the locals of the scope's subroutines and constant
    /// functions, including their arguments and result variables.
    pub fn local_names(&self) -> HashSet<String> {
        let mut names: HashSet<String> =
            self.locals.iter().map(|local| local.name.clone()).collect();
        for subroutine in &self.subroutines {
            names.extend(subroutine.params.iter().map(|param| param.name.clone()));
            names.extend(subroutine.return_var.clone());
            names.extend(subroutine.persistent_locals.iter().cloned());
        }
        names.extend(self.constant_functions.local_names().cloned());
        names
    }

    /// These symbols with every name in `names` replaced, in keys and in the
    /// bodies and values that refer to them.
    pub fn renamed(&self, names: &HashMap<String, String>) -> ScopeSymbols {
        self.renamed_with(names, self.subroutines.clone(), self.locals.clone())
    }

    /// Qualifying a package consumes the unqualified symbols. A method
    /// that belongs only to that scope can give its body to the renamer.
    pub fn into_renamed(mut self, names: &HashMap<String, String>) -> ScopeSymbols {
        let subroutines = std::mem::take(&mut self.subroutines);
        let locals = std::mem::take(&mut self.locals);
        self.renamed_with(names, subroutines, locals)
    }

    fn renamed_with(
        &self,
        names: &HashMap<String, String>,
        subroutines: Vec<Arc<Subroutine>>,
        locals: Vec<Arc<LocalVariable>>,
    ) -> ScopeSymbols {
        let rename = Renamer { names };
        let key = |name: &String| rename.name(name);
        let const_env = self
            .const_env
            .iter()
            .map(|(name, value)| {
                let name = match split_marker(name) {
                    Some((prefix, marked)) => format!("{prefix}{}", rename.name(marked)),
                    None => rename.name(name),
                };
                (name, *value)
            })
            .collect();
        ScopeSymbols {
            // The symbols of a package, renamed for the scopes that use it,
            // do not carry a compilation unit.
            unit: None,
            package_scopes: self.package_scopes.clone(),
            design_subroutines: self.design_subroutines.clone(),
            // Classes have their qualified names already.
            classes: self.classes.clone(),
            object_classes: self.object_classes.clone(),
            class_member_types: self.class_member_types.clone(),
            // Covergroup types have their design-wide names already.
            covergroups: self.covergroups.clone(),
            inline_randomizations: self.inline_randomizations.clone(),
            hierarchical_subroutines: self.hierarchical_subroutines.clone(),
            local_calls: self.local_calls.clone(),
            hierarchical_dpi: self.hierarchical_dpi.clone(),
            elaboration_messages: Vec::new(),
            declarations_only: self.declarations_only,
            interface_instances: self.interface_instances.clone(),
            interface_types: self.interface_types.clone(),
            interface_port_parameters: self.interface_port_parameters.clone(),
            interface_port_handles: self.interface_port_handles.clone(),
            interface_modports: self.interface_modports.clone(),
            interface_arguments: self.interface_arguments.clone(),
            interface_blocks: self.interface_blocks.clone(),
            interface_arrays: self.interface_arrays.clone(),
            interface_scopes: self.interface_scopes.clone(),
            interface_declarations: self.interface_declarations.clone(),
            interface_programs: Vec::new(),
            interface_calls: HashMap::default(),
            instance_items: self
                .instance_items
                .iter()
                .map(|name| rename.name(name))
                .collect(),
            clocking_outputs: self
                .clocking_outputs
                .iter()
                .map(|(name, outputs)| (rename.name(name), outputs.clone()))
                .collect(),
            interface_members: self
                .interface_members
                .iter()
                .map(|(path, name)| (path.clone(), rename.name(name)))
                .collect(),
            local_aliases: self.local_aliases.clone(),
            instance_aliases: self.instance_aliases.clone(),
            hierarchical_constants: self.hierarchical_constants.clone(),
            // The names belong to the scope that instantiates the
            // interfaces, which renaming does not move.
            outward_names: self.outward_names.clone(),
            external_forces: self.external_forces.clone(),
            type_parameter_bindings: self.type_parameter_bindings.clone(),
            pattern_parameter_bindings: self.pattern_parameter_bindings.clone(),
            const_env,
            parameter_values: self
                .parameter_values
                .iter()
                .map(|(name, value)| (key(name), rename.expr(value.clone())))
                .collect(),
            parameters: {
                let mut parameters: Vec<Parameter> = Vec::new();
                for parameter in &self.parameters {
                    let parameter = rename.parameter(parameter.clone());
                    if !parameters.iter().any(|known| known.name == parameter.name) {
                        parameters.push(parameter);
                    }
                }
                parameters
            },
            type_aliases: self
                .type_aliases
                .iter()
                .map(|(name, r#type)| (key(name), rename.r#type(r#type.clone())))
                .collect(),
            type_declarations: self.type_declarations.iter().map(key).collect(),
            enum_constants: EnumMemberConstants {
                declarations: self
                    .enum_constants
                    .declarations
                    .iter()
                    .map(|(name, ty)| (key(name), ty.clone()))
                    .collect(),
                numbers: self
                    .enum_constants
                    .numbers
                    .iter()
                    .map(|(name, value)| (key(name), *value))
                    .collect(),
                exprs: self
                    .enum_constants
                    .exprs
                    .iter()
                    .map(|(name, value)| (key(name), rename.expr(value.clone())))
                    .collect(),
                types: self
                    .enum_constants
                    .types
                    .iter()
                    .map(|(name, value)| (key(name), *value))
                    .collect(),
            },
            constant_types: self
                .constant_types
                .iter()
                .map(|(name, ty)| (key(name), ty.clone()))
                .collect(),
            functions: self
                .functions
                .iter()
                .map(|(name, function)| (key(name), rename.function(function.clone())))
                .collect(),
            function_return_types: self
                .function_return_types
                .iter()
                .map(|(name, value)| (key(name), value.clone()))
                .collect(),
            constant_functions: self
                .constant_functions
                .renamed(&mut |name| rename.name(name), &mut |stmt| rename.stmt(stmt)),
            subroutine_params: self
                .subroutine_params
                .iter()
                // The formal names bind named arguments; they are not
                // references.
                .map(|(name, params)| (key(name), params.clone()))
                .collect(),
            subroutine_shapes: self
                .subroutine_shapes
                .iter()
                .map(|(name, shapes)| {
                    (
                        key(name),
                        Arc::new(
                            shapes
                                .iter()
                                .map(|shape| rename.dimensions(shape.clone()))
                                .collect(),
                        ),
                    )
                })
                .collect(),
            subroutine_directions: Arc::new(
                self.subroutine_directions
                    .iter()
                    .map(|(name, directions)| (key(name), directions.clone()))
                    .collect(),
            ),
            subroutines: subroutines
                .into_iter()
                .map(|subroutine| Arc::new(rename.subroutine(Arc::unwrap_or_clone(subroutine))))
                .collect(),
            locals: locals
                .into_iter()
                .map(|mut local| {
                    if let Some(name) = names.get(&local.name) {
                        Arc::make_mut(&mut local).name.clone_from(name);
                    }
                    local
                })
                .collect(),
            dpi_imports: self
                .dpi_imports
                .iter()
                .map(|import| import.renamed(rename.name(import.name())))
                .collect(),
            ports: self
                .ports
                .iter()
                .map(|port| {
                    Port::new(
                        rename.name(&port.name),
                        port.direction,
                        rename.r#type(port.r#type.clone()),
                        port.is_net,
                    )
                    .with_unresolved_net(port.unresolved_net)
                    .with_net_resolution(port.net_resolution)
                    .with_net_kind(port.net_kind)
                    .with_default(port.default.clone().map(|value| rename.const_expr(value)))
                })
                .collect(),
            signals: self
                .signals
                .iter()
                .map(|signal| Signal {
                    name: rename.name(&signal.name),
                    r#type: rename.r#type(signal.r#type.clone()),
                    ..signal.clone()
                })
                .collect(),
            state_signals: self
                .state_signals
                .iter()
                .map(|signal| Signal {
                    name: rename.name(&signal.name),
                    r#type: rename.r#type(signal.r#type.clone()),
                    ..signal.clone()
                })
                .collect(),
            comb_processes: self
                .comb_processes
                .iter()
                .cloned()
                .map(|process| rename.comb_process(process))
                .collect(),
            ff_processes: self
                .ff_processes
                .iter()
                .cloned()
                .map(|process| rename.ff_process(process))
                .collect(),
            initial_processes: self
                .initial_processes
                .iter()
                .map(|process| InitialProcess {
                    creation_order: process.creation_order,
                    site: process.site.clone(),
                    condition: process
                        .condition
                        .clone()
                        .map(|condition| rename.const_expr(condition)),
                    body: process
                        .body
                        .iter()
                        .cloned()
                        .map(|stmt| rename.stmt(stmt))
                        .collect(),
                    kind: process.kind,
                    validation_body: process
                        .validation_body
                        .iter()
                        .cloned()
                        .map(|stmt| rename.stmt(stmt))
                        .collect(),
                    synthetic: process.synthetic,
                    repeats: process.repeats,
                    assertion_clock_uses: process.assertion_clock_uses.clone(),
                    assertion_actions: process.assertion_actions,
                    arms_before_initial: process.arms_before_initial,
                    deadline: process.deadline.as_deref().map(|name| rename.name(name)),
                })
                .collect(),
            aliases: HashMap::default(),
            generate_imports: HashMap::default(),
            block_imports: HashMap::default(),
            block_calls: HashMap::default(),
        }
    }
}

/// Whether `process` assigns the signal `name`.
pub(super) fn initializes(process: &InitialProcess, name: &str) -> bool {
    !process.is_final() && process.body.iter().any(|stmt| stmt_initializes(stmt, name))
}

fn stmt_initializes(stmt: &Stmt, name: &str) -> bool {
    match stmt {
        Stmt::Assign { lhs, .. } => lhs.name() == name,
        Stmt::AssignConcat { parts, .. } => parts.iter().any(|part| part.name() == name),
        _ => false,
    }
}

/// Whether `process` [`initializes`] one of the signals `names`.
fn initializes_any(process: &InitialProcess, names: &HashSet<&str>) -> bool {
    !process.is_final()
        && process.body.iter().any(|stmt| match stmt {
            Stmt::Assign { lhs, .. } => names.contains(lhs.name()),
            Stmt::AssignConcat { parts, .. } => {
                parts.iter().any(|part| names.contains(part.name()))
            }
            _ => false,
        })
}

/// Append the items of `other` that `known` does not name yet, each name
/// once, and tell how many were appended.
fn extend_unnamed<T: Clone, K: Eq + std::hash::Hash + ?Sized>(
    known: &mut Vec<T>,
    other: &[T],
    name: impl for<'a> Fn(&'a T) -> &'a K,
) -> usize {
    if other.is_empty() {
        return 0;
    }
    let mut names = known.iter().map(&name).collect::<HashSet<_>>();
    let missing = other
        .iter()
        .filter(|item| names.insert(name(item)))
        .cloned()
        .collect::<Vec<_>>();
    let added = missing.len();
    known.extend(missing);
    added
}

fn extend_missing<V: Clone + 'static, M: Table<V>>(map: &mut M, other: &M) {
    for (name, value) in other.entries() {
        if !map.has(name) {
            map.put(name.clone(), value.clone());
        }
    }
}

fn alias_entry<V: Clone + 'static, M: Table<V>>(map: &mut M, name: &str, target: &str) {
    if let Some(value) = map.find(target).cloned() {
        map.put(name.to_string(), value);
    }
}

/// The tables a scope merges: plain tables and environments of constants.
trait Table<V: 'static> {
    fn entries(&self) -> impl Iterator<Item = (&String, &V)>;
    fn has(&self, name: &str) -> bool;
    fn find(&self, name: &str) -> Option<&V>;
    fn put(&mut self, name: String, value: V);
}

impl<V: 'static> Table<V> for HashMap<String, V> {
    fn entries(&self) -> impl Iterator<Item = (&String, &V)> {
        self.iter()
    }
    fn has(&self, name: &str) -> bool {
        self.contains_key(name)
    }
    fn find(&self, name: &str) -> Option<&V> {
        self.get(name)
    }
    fn put(&mut self, name: String, value: V) {
        self.insert(name, value);
    }
}

impl Table<Type> for TypeAliases {
    fn entries(&self) -> impl Iterator<Item = (&String, &Type)> {
        self.iter()
    }
    fn has(&self, name: &str) -> bool {
        self.contains_key(name)
    }
    fn find(&self, name: &str) -> Option<&Type> {
        self.get(name)
    }
    fn put(&mut self, name: String, value: Type) {
        self.insert(name, value);
    }
}

impl Table<i128> for ConstEnv {
    fn entries(&self) -> impl Iterator<Item = (&String, &i128)> {
        self.iter()
    }
    fn has(&self, name: &str) -> bool {
        self.contains_key(name)
    }
    fn find(&self, name: &str) -> Option<&i128> {
        self.get(name)
    }
    fn put(&mut self, name: String, value: i128) {
        self.insert(name, value);
    }
}

/// Replaces names in the expressions, statements and types of exported
/// symbols. Every name a body uses for a scope item is a key of `names`
/// when it must change; locals already have scope-unique names.
pub(super) struct Renamer<'a> {
    pub names: &'a HashMap<String, String>,
}

impl Renamer<'_> {
    pub fn comb_process(&self, mut process: CombProcess) -> CombProcess {
        process.condition = process.condition.map(|expr| self.const_expr(expr));
        process.body = process
            .body
            .into_iter()
            .map(|stmt| self.stmt(stmt))
            .collect();
        process.sensitivity_body = process
            .sensitivity_body
            .into_iter()
            .map(|stmt| self.stmt(stmt))
            .collect();
        for assignment in &mut process.assignments {
            assignment.lhs = self.lvalue(assignment.lhs.clone());
            assignment.rhs = self.expr(assignment.rhs.clone());
        }
        process
    }

    pub fn ff_process(&self, mut process: FfProcess) -> FfProcess {
        process.body = process
            .body
            .into_iter()
            .map(|stmt| self.stmt(stmt))
            .collect();
        for event in &mut process.events {
            event.signal = self.name(&event.signal);
        }
        process
    }

    pub fn name(&self, name: &str) -> String {
        self.names
            .get(name)
            .cloned()
            .unwrap_or_else(|| name.to_string())
    }

    pub fn const_expr(&self, expr: ConstExpr) -> ConstExpr {
        match expr {
            ConstExpr::Ident(name) => ConstExpr::Ident(self.name(&name)),
            ConstExpr::Literal(value) => ConstExpr::Literal(value),
            ConstExpr::SelectRange {
                expr,
                msb,
                lsb,
                signed,
            } => ConstExpr::SelectRange {
                expr: Box::new(self.const_expr(*expr)),
                msb: Box::new(self.const_expr(*msb)),
                lsb: Box::new(self.const_expr(*lsb)),
                signed,
            },
            ConstExpr::Select { expr, bit } => ConstExpr::Select {
                expr: Box::new(self.const_expr(*expr)),
                bit: Box::new(self.const_expr(*bit)),
            },
            ConstExpr::Function { callee, args, site } => ConstExpr::Function {
                callee: callee.map_subroutine(|name| self.name(&name)),
                args: args.into_iter().map(|arg| self.const_expr(arg)).collect(),
                site,
            },
            ConstExpr::Resize {
                expr,
                width,
                signed,
            } => ConstExpr::Resize {
                expr: Box::new(self.const_expr(*expr)),
                width,
                signed,
            },
            ConstExpr::Unary { op, expr } => ConstExpr::Unary {
                op,
                expr: Box::new(self.const_expr(*expr)),
            },
            ConstExpr::Binary { left, op, right } => ConstExpr::Binary {
                left: Box::new(self.const_expr(*left)),
                op,
                right: Box::new(self.const_expr(*right)),
            },
            ConstExpr::Mux {
                condition,
                then_expr,
                else_expr,
            } => ConstExpr::Mux {
                condition: Box::new(self.const_expr(*condition)),
                then_expr: Box::new(self.const_expr(*then_expr)),
                else_expr: Box::new(self.const_expr(*else_expr)),
            },
        }
    }

    pub fn expr(&self, expr: Expr) -> Expr {
        let boxed = |expr: Box<Expr>| Box::new(self.expr(*expr));
        match expr {
            Expr::Ident(name) => Expr::Ident(self.name(&name)),
            Expr::Literal(value) => Expr::Literal(value),
            Expr::Select {
                expr,
                msb,
                lsb,
                signed,
            } => Expr::Select {
                expr: boxed(expr),
                msb: self.const_expr(msb),
                lsb: self.const_expr(lsb),
                signed,
            },
            Expr::Concat(parts) => {
                Expr::Concat(parts.into_iter().map(|part| self.expr(part)).collect())
            }
            Expr::RepeatConcat { count, parts } => Expr::RepeatConcat {
                count: self.const_expr(count),
                parts: parts.into_iter().map(|part| self.expr(part)).collect(),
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
                arg_order: arg_order.clone(),
                callee: callee.map_subroutine(|name| self.name(&name)),
                args: args
                    .into_iter()
                    .map(|arg| arg.map(|arg| self.expr(arg)))
                    .collect(),
            },
            Expr::Inside { expr, items } => Expr::Inside {
                expr: boxed(expr),
                items: items
                    .into_iter()
                    .map(|item| match item {
                        InsideItem::Value(value) => InsideItem::Value(self.expr(value)),
                        InsideItem::Range { low, high } => InsideItem::Range {
                            low: self.expr(low),
                            high: self.expr(high),
                        },
                    })
                    .collect(),
            },
        }
    }

    pub fn lvalue(&self, lvalue: LValue) -> LValue {
        match lvalue {
            LValue::Object { .. } => lowered_object(),
            LValue::Ident(name) => LValue::Ident(self.name(&name)),
            LValue::Select {
                name,
                msb,
                lsb,
                signed,
                array_slice_width,
                array_slice_reversed,
                window,
                is_2state,
            } => LValue::Select {
                name: self.name(&name),
                msb: self.const_expr(msb),
                lsb: self.const_expr(lsb),
                signed,
                array_slice_width: array_slice_width.map(|width| self.const_expr(width)),
                array_slice_reversed,
                // The position of a run-time element names the index.
                window: window.map(|window| crate::ast::SelectWindow {
                    at: window.at.map(|at| Box::new(self.const_expr(*at))),
                    ..window
                }),
                is_2state,
            },
        }
    }

    pub fn stmt(&self, stmt: Stmt) -> Stmt {
        let mut stmt = stmt.map(&mut |expr| self.expr(expr), &mut |lvalue| {
            self.lvalue(lvalue)
        });
        // `map` reaches the expressions of every nested body, fork branches
        // included; rename the call and local names there as well.
        stmt.visit_mut(&mut |_| {}, &mut |_| {}, &mut |name| {
            *name = self.name(name);
        });
        stmt
    }

    pub fn parameter(&self, mut parameter: Parameter) -> Parameter {
        parameter.name = self.name(&parameter.name);
        parameter.value = parameter.value.map(|value| self.const_expr(value));
        for range in &mut parameter.packed_ranges {
            *range = self.packed_range(range.clone());
        }
        parameter.members = parameter
            .members
            .into_iter()
            .map(|member| member.with_type(|ty| self.r#type(ty)))
            .collect();
        parameter
    }

    fn packed_range(&self, range: PackedRange) -> PackedRange {
        PackedRange::new(self.const_expr(range.left), self.const_expr(range.right))
    }

    pub fn r#type(&self, mut r#type: Type) -> Type {
        // The names it renames denote what they did, so the type keeps its
        // semantic type.
        let shape = r#type.shape_keeping_binding();
        shape.packed_ranges = std::mem::take(&mut shape.packed_ranges)
            .into_iter()
            .map(|range| self.packed_range(range))
            .collect();
        for range in &mut shape.unpacked_ranges {
            range.left = self.const_expr(range.left.clone());
            range.right = self.const_expr(range.right.clone());
            range.size = range.size.take().map(|size| self.const_expr(size));
        }
        shape.members = std::mem::take(&mut shape.members)
            .into_iter()
            .map(|member| member.with_type(|ty| self.r#type(ty)))
            .collect();
        // The type keeps its container, renamed.
        if let Some(container) = r#type.container().cloned() {
            r#type.keep_container(Some(self.container(&container)));
        }
        r#type
    }

    /// Container type `container` with the bounds of its element and index
    /// types renamed; its layout holds their evaluated widths already.
    pub(super) fn container(&self, container: &ContainerType) -> Arc<ContainerType> {
        let mut container = container.clone();
        container.key = container.key.map(|key| self.r#type(key));
        container.element = self.r#type(container.element);
        Arc::new(container)
    }

    pub fn dimensions(&self, dimensions: VariableDimensions) -> VariableDimensions {
        dimensions.renamed(self)
    }

    /// An expression function. Its parameters shadow the names of the scope
    /// in its body.
    pub fn function(&self, mut function: Function) -> Function {
        let mut names = self.names.clone();
        for param in &function.params {
            names.remove(&param.name);
        }
        let inner = Renamer { names: &names };
        function.name = self.name(&function.name);
        function.body = function.body.map(|body| inner.expr(body));
        function.outputs = function
            .outputs
            .into_iter()
            .map(|(name, value)| (name, inner.expr(value)))
            .collect();
        for param in &mut function.params {
            for dimension in &mut param.packed_dimensions {
                dimension.left = self.const_expr(dimension.left.clone());
                dimension.right = self.const_expr(dimension.right.clone());
                dimension.width = self.const_expr(dimension.width.clone());
            }
        }
        function
    }

    pub fn subroutine(&self, subroutine: Subroutine) -> Subroutine {
        // A hierarchical caller resolves the signature in the host.
        // Bounds that name an interface parameter must still refer to
        // that instance, even if the host declares the same name.
        let signature =
            |ty: crate::ir::Type| ty.map_range_expressions(|expr| self.const_expr(expr));
        Subroutine {
            name: self.name(&subroutine.name),
            return_type: subroutine.return_type.map(signature),
            automatic_locals: subroutine
                .automatic_locals
                .into_iter()
                .map(|name| self.name(&name))
                .collect(),
            persistent_locals: subroutine
                .persistent_locals
                .into_iter()
                .map(|name| self.name(&name))
                .collect(),
            params: subroutine
                .params
                .into_iter()
                .map(|param| crate::procedural::SubroutineParamBase {
                    name: self.name(&param.name),
                    r#type: signature(param.r#type),
                    default: param.default.map(|default| self.expr(default)),
                    leaves: param.leaves.iter().map(|leaf| self.name(leaf)).collect(),
                    ..param
                })
                .collect(),
            return_var: subroutine.return_var.map(|name| self.name(&name)),
            result_leaves: subroutine
                .result_leaves
                .iter()
                .map(|leaf| self.name(leaf))
                .collect(),
            sensitivity_body: subroutine
                .sensitivity_body
                .into_iter()
                .map(|stmt| self.stmt(stmt))
                .collect(),
            body: subroutine
                .body
                .into_iter()
                .map(|stmt| self.stmt(stmt))
                .collect(),
            ..subroutine
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_constants_copy_all_markers_in_binding_order() {
        let mut scope = ScopeSymbols::default();
        for (key, value) in [
            ("p::A", 3),
            ("__parameter::width::p::A", 8),
            ("__parameter::member::value::field::p::A", 4),
            ("__parameter::dimension::0::right::p::A", 1),
            ("__parameter::element::type::p::A", 9),
            ("__enum::p::A", 3),
            ("__parameter::width::xp::A", 12),
            ("B", 7),
            ("__parameter::width::B", 16),
        ] {
            scope.const_env.insert(key.into(), value);
        }
        let mut single = scope.clone();
        let bindings = [
            ("q::A", "p::A"),
            ("B", "q::A"),
            ("A", "B"),
            ("Z", "p::A"),
            ("T", "no_value"),
        ];
        for (name, target) in bindings {
            single.alias(name, target);
        }
        scope.alias_many(bindings.into_iter());
        assert_eq!(scope, single);
        assert_eq!(scope.const_env.get("__parameter::width::A"), Some(&8));
        assert_eq!(
            scope.const_env.get("__parameter::member::value::field::A"),
            Some(&4)
        );
        assert_eq!(
            scope.const_env.get("__parameter::dimension::0::right::Z"),
            Some(&1)
        );
    }

    #[test]
    fn extend_unnamed_appends_each_new_name_once() {
        // As a scan of the known items for each new one appends them: in
        // their order, the first of each name, and none that is known.
        let mut known = vec![("a", 1), ("b", 2)];
        let other = [("b", 3), ("c", 4), ("a", 5), ("c", 6), ("d", 7)];
        assert_eq!(extend_unnamed(&mut known, &other, |item| item.0), 2);
        assert_eq!(known, [("a", 1), ("b", 2), ("c", 4), ("d", 7)]);
        assert_eq!(extend_unnamed(&mut known, &[], |item| item.0), 0);
    }
}
