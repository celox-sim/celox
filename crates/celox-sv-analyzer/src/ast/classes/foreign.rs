//! Package class templates instantiated by scopes that use the package.
use super::*;
use crate::ast::scope::ScopeSymbols;
use specializations::BoundArguments;

/// The key under which `Registry` stores package or compilation-unit scope `name`.
pub(in crate::ast) fn owner_key(name: &str, tree: &SyntaxTree) -> String {
    if name == packages::UNIT {
        packages::unit_owner(tree.compilation_path())
    } else {
        name.to_owned()
    }
}

#[derive(Clone, Debug)]
struct Owner {
    package_order: usize,
    tree: Arc<SyntaxTree>,
    imports: ScopeSymbols,
    timescales: Arc<timescales::Timescales>,
    /// Package name, or [`packages::UNIT`] for a compilation unit.
    scope_name: String,
    /// State module / package-variable owner name (`$unit`, `$unit[N]`, or the package name).
    state_owner: String,
    /// `@<16-hex>` suffix identifying classes of this compilation unit, `None` for packages.
    unit_hash: Option<String>,
}

impl Owner {
    fn is_unit(&self) -> bool {
        self.scope_name == packages::UNIT
    }

    fn owns_class(&self, class: &str) -> bool {
        if let Some(suffix) = &self.unit_hash {
            class.starts_with("$unit::")
                && (class.ends_with(suffix) || class.contains(&format!("{suffix}#(")))
        } else {
            class.starts_with(&format!("{}::", self.scope_name))
        }
    }

    fn owns_subroutine(&self, name: &str) -> bool {
        if let Some(suffix) = &self.unit_hash {
            name.starts_with("$unit::")
                && (name.contains(suffix) || !name["$unit::".len()..].contains("::"))
        } else {
            name.starts_with(&format!("{}::", self.scope_name))
        }
    }

    fn rewrite_unit_state(
        &self,
        symbols: &mut ScopeSymbols,
        state: &mut Option<crate::ir::Module>,
    ) {
        if self.state_owner == self.scope_name {
            return;
        }
        for signal in &mut symbols.state_signals {
            if let Some((package, _)) = &mut signal.package_variable
                && package == &self.scope_name
            {
                package.clone_from(&self.state_owner);
            }
        }
        if let Some(module) = state {
            module.set_unit_owner(self.state_owner.clone());
        }
    }
}

#[derive(Clone, Debug)]
struct Request {
    generic: String,
    arguments: BoundArguments,
    name: Option<String>,
}

/// Bound declarations inherited from a class, excluding its enclosing package.
#[derive(Clone, Debug, Default)]
pub(in crate::ast) struct DeclarationScope {
    pub env: HashMap<String, Option<i128>>,
    pub types: HashMap<String, Type>,
    pub literals: HashMap<String, Expr>,
    pub constant_types: HashMap<String, semantic_types::ConstantType>,
    pub nonconstant_members: HashSet<String>,
}

impl DeclarationScope {
    pub fn apply(&self, env: &mut ConstEnv, types: &mut TypeAliases) {
        for (name, value) in &self.env {
            match value {
                Some(value) => {
                    env.insert(name.clone(), *value);
                }
                None => {
                    env.remove(name);
                }
            }
        }
        types.extend(self.types.clone());
    }
}

/// The symbols and modules of the specializations are shared, as the
/// isolated sessions of constant queries copy the registry (see
/// `expression_types::constant_session`).
#[derive(Clone, Debug, Default)]
pub(in crate::ast) struct Registry {
    owners: HashMap<String, Arc<Owner>>,
    templates: HashMap<String, String>,
    requests: HashMap<String, Vec<Request>>,
    prepared: HashMap<String, Arc<ScopeSymbols>>,
    complete: HashSet<String>,
    argument_symbols: Arc<ScopeSymbols>,
    active: HashSet<String>,
    states: HashMap<String, Arc<crate::ir::Module>>,
    revision: u64,
    generics: HashMap<String, String>,
    specializations: HashMap<String, Arc<specializations::Specialization>>,
    declarations: HashMap<String, Arc<DeclarationScope>>,
    /// What the last analysis of each package lowered for its classes.
    lowered: HashMap<String, Arc<crate::ast::procedural::Lowered>>,
    /// Of each package, the classes whose specializations may extend a
    /// class of the scopes that ask for them, when nothing else hides a
    /// name the package qualifies with its own (see `specialize`): its
    /// syntax and imports tell them, the same for every analysis.
    open: HashMap<String, Option<HashSet<String>>>,
    /// Of each package that declares class templates, what its last
    /// analysis made of its classes (see [`record_facts`]).
    facts: HashMap<String, Arc<OwnerFacts>>,
    /// Of each package, the declarations of the specializations of its
    /// class templates made at once for the scopes that asked for them (see
    /// [`declare`]), until a full analysis of the package makes them.
    declared: HashMap<String, Arc<ScopeSymbols>>,
    /// Of each package that declares class templates, its scope as its last
    /// analysis bound its declarations, in which the specializations of its
    /// templates lower their methods (see `Module::of_specializations`).
    scopes: HashMap<String, Arc<crate::ast::module_elaboration::ScopeSnapshot>>,
    /// Of each package that declares class templates and was analyzed
    /// before any scope asked for a specialization, its state as the
    /// analysis left it, which the specializations are linked with (see
    /// `packages::link_specializations`).
    own_states: HashMap<String, Arc<packages::PendingState>>,
    /// The names of the functions that constant expressions of the design
    /// may call, if known (see `const_functions::constant_call_names`).
    constant_calls: Option<Arc<HashSet<String>>>,
    /// The file the cross-check of [`Self::constant_calls`] reports to, when
    /// all functions are lowered to check it (see
    /// `const_functions::ConstantFunctions::check_scanned`).
    constant_calls_report: Option<Arc<std::path::Path>>,
    /// Whether a call the scan of [`Self::constant_calls`] missed fails the
    /// analysis also in a debug build, instead of stopping it (see
    /// `crate::AnalysisOptions::constant_call_scan_miss`).
    constant_call_misses_fail: bool,
}

/// What the analysis of a package that declares class templates made of its
/// classes: the tables of the scopes that declare them, the classes it laid
/// out and the specializations it made. A specialization a scope asks for is
/// made from these, as the package makes one of its own (see [`declare`]).
pub(in crate::ast) struct OwnerFacts {
    classes: HashMap<String, (Arc<Class>, Option<u64>)>,
    class_declaration_scopes: HashMap<String, specializations::DeclaringScope>,
    class_scope_recordings: u64,
    class_specializations: Vec<(String, Arc<specializations::Specialization>)>,
    /// The constants, types and constant functions of the package.
    const_env: ConstEnv,
    type_aliases: TypeAliases,
    functions: const_functions::ConstantFunctions,
    parameter_literals: SharedMap<Expr>,
    constant_types: ConstantTypes,
}

impl std::fmt::Debug for OwnerFacts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OwnerFacts")
            .field("classes", &self.classes.len())
            .field("class_specializations", &self.class_specializations.len())
            .finish_non_exhaustive()
    }
}

impl Registry {
    /// Whether a scope asked for a specialization.
    pub fn has_requests(&self) -> bool {
        self.request_count() > 0
    }
    /// The number of specializations scopes asked for.
    pub fn request_count(&self) -> usize {
        self.requests.values().map(Vec::len).sum()
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// Whether `name` is a package whose classes other scopes may ask
    /// specializations of.
    pub fn owns(&self, name: &str) -> bool {
        self.owners.contains_key(name)
    }
    /// What the last analysis of package `name` lowered for its classes.
    pub fn lowered(&self, name: &str) -> Option<Arc<crate::ast::procedural::Lowered>> {
        self.lowered.get(name).cloned()
    }
    pub fn record_lowered(&mut self, name: String, lowered: crate::ast::procedural::Lowered) {
        self.lowered.insert(name, Arc::new(lowered));
    }
    pub fn has_templates(&self) -> bool {
        !self.templates.is_empty()
    }
    pub fn generic(&self, name: &str) -> Option<String> {
        self.generics.get(name).cloned()
    }
    /// The specialization `name` that the scope of its class made.
    pub fn specialization(&self, name: &str) -> Option<Arc<specializations::Specialization>> {
        self.specializations.get(name).cloned()
    }
    pub fn parameter(&self, name: &str, parameter: &str) -> Option<Expr> {
        self.declarations
            .get(name)?
            .literals
            .get(parameter)
            .cloned()
    }
    pub fn declarations(&self, name: &str) -> Option<Arc<DeclarationScope>> {
        self.declarations.get(name).cloned()
    }
    pub fn member_type(&self, name: &str, member: &str) -> Option<Type> {
        self.prepared
            .values()
            .chain(self.declared.values())
            .find_map(|symbols| symbols.class_member_types.get(name)?.get(member).cloned())
    }
    pub fn names(&self) -> Vec<String> {
        self.templates.keys().cloned().collect()
    }
    pub fn contains(&self, name: &str) -> bool {
        self.templates.contains_key(name)
    }
    pub fn register(
        &mut self,
        name: &str,
        tree: &SyntaxTree,
        imports: &ScopeSymbols,
        timescales: Arc<timescales::Timescales>,
    ) {
        if self.owners.contains_key(name) {
            return;
        }
        let scope = tree.root_unit().ok().map(|unit| unit.tokens);
        for declaration in &tree.declarations().classes {
            if declaration.parameter_ports.is_some()
                && enclosing_unit(tree.declarations(), declaration.tokens).map(|unit| unit.tokens)
                    == scope
            {
                self.templates.insert(
                    format!(
                        "{}::{}",
                        name,
                        instances::normalize_identifier(&declaration.name.spelling)
                    ),
                    name.to_owned(),
                );
            }
        }
        self.owners.insert(
            name.into(),
            Arc::new(Owner {
                package_order: self.owners.len(),
                tree: Arc::new(tree.clone()),
                imports: imports.clone(),
                timescales,
                scope_name: name.to_owned(),
                state_owner: name.to_owned(),
                unit_hash: None,
            }),
        );
    }
    pub fn register_unit(
        &mut self,
        tree: &SyntaxTree,
        imports: &ScopeSymbols,
        timescales: Arc<timescales::Timescales>,
    ) {
        let key = packages::unit_owner(tree.compilation_path());
        if self.owners.contains_key(&key) {
            return;
        }
        let mut has_template = false;
        for declaration in &tree.declarations().classes {
            if declaration.parameter_ports.is_some()
                && enclosing_unit(tree.declarations(), declaration.tokens).is_none()
            {
                has_template = true;
                let item = instances::normalize_identifier(&declaration.name.spelling);
                self.templates.insert(
                    packages::unit_item_identity(tree.compilation_path(), &item),
                    key.clone(),
                );
            }
        }
        if !has_template {
            return;
        }
        let unit_hash = key.strip_prefix(packages::UNIT).map(str::to_owned);
        self.owners.insert(
            key,
            Arc::new(Owner {
                package_order: self.owners.len(),
                tree: Arc::new(tree.clone()),
                imports: imports.clone(),
                timescales,
                scope_name: packages::UNIT.to_owned(),
                state_owner: packages::UNIT.to_owned(),
                unit_hash,
            }),
        );
    }
    pub fn set_unit_state_owner(&mut self, owner_key: &str, state_owner: String) {
        if let Some(owner) = self.owners.get_mut(owner_key) {
            Arc::make_mut(owner).state_owner = state_owner;
        }
    }
    pub fn extend(&self, tree: &AnalysisContext<'_>, symbols: &mut ScopeSymbols) {
        let local_classes = scope_declarations(tree)
            .map(|class| declared_name(tree, class))
            .collect::<HashSet<_>>();
        // A member of a class or of one of its specializations: `class::`
        // or `class#(`.
        let local_member = |name: &str| {
            name.match_indices("::")
                .chain(name.match_indices("#("))
                .any(|(end, _)| local_classes.contains(&name[..end]))
        };
        for (owner, extra) in self.prepared.iter().chain(self.declared.iter()) {
            if self.active.contains(owner) {
                continue;
            }
            if self.owners.get(owner).is_some_and(|meta| {
                meta.is_unit() && meta.tree.compilation_path() != tree.compilation_path()
            }) {
                continue;
            }
            // An owner may import a caller's static field while binding T's
            // methods. Returning those symbols to the caller must not redeclare
            // storage that the caller's own class declarations already supply.
            // Storage the symbols already hold, as a signal or as state, is
            // not declared again under the other kind: a scope analyzed inside
            // another, such as a module bound to an interface instance, starts
            // from symbols this registry already extended.
            let present = symbols
                .signals
                .iter()
                .chain(&symbols.state_signals)
                .map(|signal| signal.name())
                .collect::<HashSet<_>>();
            let local_storage = extra
                .signals
                .iter()
                .chain(&extra.state_signals)
                .filter(|signal| present.contains(signal.name()) || local_member(signal.name()))
                .map(|signal| signal.name().to_owned())
                .collect::<HashSet<_>>();
            let declarations_only = symbols.declarations_only;
            if local_storage.is_empty() {
                symbols.extend(extra);
            } else {
                symbols.extend(&(**extra).clone().without(&local_storage));
            }
            symbols.declarations_only = declarations_only;
        }
        // A package sees what the specializations it sees were made with:
        // the routines and variables the scopes that asked for them handed
        // over, as a full analysis of their package does (see `specialize`).
        // Those of the packages analyzed after it reach it through the
        // specializations they asked for (see `Packages::analyze_packages`).
        if let Ok(unit) = tree.root_unit()
            && unit.kind == celox_sv_syntax::UnitKind::Package
            && !(self.prepared.is_empty() && self.declared.is_empty())
        {
            let package = instances::normalize_identifier(&unit.name.spelling);
            let view = caller_view(&self.argument_symbols, &package);
            let present = symbols
                .signals
                .iter()
                .chain(&symbols.state_signals)
                .map(|signal| signal.name())
                .collect::<HashSet<_>>();
            let local_storage = view
                .state_signals
                .iter()
                .filter(|signal| present.contains(signal.name()) || local_member(signal.name()))
                .map(|signal| signal.name().to_owned())
                .collect::<HashSet<_>>();
            let declarations_only = symbols.declarations_only;
            symbols.extend(&view.without(&local_storage));
            symbols.declarations_only = declarations_only;
        }
    }
    pub fn states(&self) -> &HashMap<String, Arc<crate::ir::Module>> {
        &self.states
    }

    pub fn into_states(self) -> Self {
        Self {
            states: self.states,
            ..Self::default()
        }
    }
    /// The names of the functions that constant expressions of the design
    /// may call, if known (see `const_functions::constant_call_names`).
    pub(in crate::ast) fn constant_calls(&self) -> Option<Arc<HashSet<String>>> {
        self.constant_calls.clone()
    }
    /// Keep `names` as [`Self::constant_calls`], and cross-check them,
    /// reporting to `report`, if given (see
    /// `crate::AnalysisOptions::constant_call_check`).
    pub(in crate::ast) fn set_constant_calls(
        &mut self,
        names: HashSet<String>,
        report: Option<Arc<std::path::Path>>,
        misses_fail: bool,
    ) {
        self.constant_calls = Some(Arc::new(names));
        self.constant_calls_report = report;
        self.constant_call_misses_fail = misses_fail;
    }
    /// See [`Self::constant_call_misses_fail`].
    pub(in crate::ast) fn constant_call_misses_fail(&self) -> bool {
        self.constant_call_misses_fail
    }
    /// The file the cross-check of the constant calls reports to, if any.
    pub(in crate::ast) fn constant_calls_report(&self) -> Option<Arc<std::path::Path>> {
        self.constant_calls_report.clone()
    }
    /// Keep `state`, the state of package `name` as its analysis left it
    /// (see [`Self::own_states`]).
    pub(in crate::ast) fn keep_own_state(
        &mut self,
        name: &str,
        state: Arc<packages::PendingState>,
    ) {
        self.own_states.insert(name.to_owned(), state);
    }
    /// Keep `snapshot`, the scope of package `name` with its declarations
    /// bound (see [`Self::scopes`]).
    pub(in crate::ast) fn keep_scope(
        &mut self,
        name: &str,
        snapshot: crate::ast::module_elaboration::ScopeSnapshot,
    ) {
        self.scopes.insert(name.to_owned(), Arc::new(snapshot));
    }
}

/// The name of the specialization of package class template `generic` with
/// `arguments`, which the scope of the package makes.
pub(in crate::ast) fn request(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    generic: &str,
    arguments: &[celox_sv_syntax::Argument],
    context: &PackedDimensions,
) -> Converted<Option<String>> {
    let registry = &session.foreign;
    let Some(owner_name) = registry.templates.get(generic).cloned() else {
        return Ok(None);
    };
    let owner = registry.owners[&owner_name].clone();
    let native = owner.tree.declarations();
    // The source can declare classes of the same name in other scopes;
    // the template is the one the owner package declares, as `register`
    // found it.
    let scope = owner.tree.root_unit().ok().map(|unit| unit.tokens);
    let declaration = native
        .classes
        .iter()
        .find(|class| {
            enclosing_unit(native, class.tokens).map(|unit| unit.tokens) == scope && {
                let item = instances::normalize_identifier(&class.name.spelling);
                if owner.is_unit() {
                    packages::unit_item_identity(owner.tree.compilation_path(), &item)
                } else {
                    format!("{}::{item}", owner.scope_name)
                }
            } == generic
        })
        .ok_or_else(|| unsupported(format!("class template `{generic}`")))?;
    let Some(arguments) = specializations::bind_arguments(
        tree,
        session,
        generic,
        declaration,
        native,
        arguments,
        context,
    )?
    else {
        return Ok(None);
    };
    // Module-local class names do not yet carry instance identity. They
    // cannot safely key a design-wide package specialization (8.25).
    fn module_class(
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        ty: &Type,
    ) -> Option<Arc<str>> {
        ty.class_in(&session.types)
            .filter(|class| {
                !class.contains("::")
                    || super::declaration(tree, session, class).is_some_and(|declaration| {
                        enclosing_unit(tree.declarations(), declaration.tokens)
                            .is_some_and(|unit| unit.kind != celox_sv_syntax::UnitKind::Package)
                    })
            })
            .or_else(|| {
                let container = ty.container()?;
                module_class(tree, session, &container.element).or_else(|| {
                    container
                        .key
                        .as_ref()
                        .and_then(|key| module_class(tree, session, key))
                })
            })
    }
    if let Some(class) = arguments
        .types
        .values()
        .find_map(|ty| module_class(tree, session, ty))
    {
        return Err(unsupported(format!(
            "module-local class `{class}` as a package class type argument"
        )));
    }
    let index = {
        let table = &mut session.types;
        let registry = &mut session.foreign;
        let requests = registry.requests.entry(owner_name.clone()).or_default();
        match requests
            .iter()
            .position(|r| r.generic == generic && r.arguments.same(&arguments, table))
        {
            Some(index) => index,
            None => {
                requests.push(Request {
                    generic: generic.into(),
                    arguments,
                    name: None,
                });
                registry.complete.remove(&owner_name);
                requests.len() - 1
            }
        }
    };
    // The declarations of the specialization are made at once, as the
    // package makes those of its own (see `declare`).
    if session.foreign.requests[&owner_name][index].name.is_none() {
        declare(tree, session, &owner_name, index)?;
    }
    Ok(session.foreign.requests[&owner_name][index].name.clone())
}

/// Record what the analysis of package `name` made of its classes, which
/// the specializations of its class templates are made from (see
/// [`declare`]), unless the analysis is one of those that make them.
pub(in crate::ast) fn record_facts(session: &mut Session, name: &str, symbols: &ScopeSymbols) {
    if !session.foreign.owns(name) || !session.foreign_arguments.is_empty() {
        return;
    }
    let parameter_literals: SharedMap<Expr> = symbols
        .parameter_values
        .iter()
        .filter(|(name, value)| {
            !symbols.const_env.contains_key(*name) && matches!(value, Expr::Literal(_))
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect::<HashMap<_, _>>()
        .into();
    let constant_types: ConstantTypes = symbols
        .constant_types
        .iter()
        .map(|(name, ty)| (name.clone(), ty.clone()))
        .collect();
    let facts = OwnerFacts {
        classes: session.classes.clone(),
        class_declaration_scopes: session.class_declaration_scopes.clone(),
        class_scope_recordings: session.class_scope_recordings,
        class_specializations: session.class_specializations.clone(),
        const_env: symbols.const_env.clone(),
        type_aliases: symbols.type_aliases.clone(),
        functions: symbols.constant_functions.clone(),
        parameter_literals,
        constant_types,
    };
    session.foreign.facts.insert(name.into(), Arc::new(facts));
}

/// The context of package `owner`, which its class templates are declared
/// in and their specializations made in.
fn owner_context<'a>(
    owner: &'a Owner,
    imported: ScopeSymbols,
    functions: const_functions::ConstantFunctions,
) -> Converted<AnalysisContext<'a>> {
    Ok(AnalysisContext {
        specify_index_checks: None,
        syntax_tree: &owner.tree,
        parameter_overrides: Cow::Owned(HashMap::default()),
        imported: Arc::new(imported),
        // The constant functions the package declares and imports, which
        // the dimensions of its classes may call (IEEE 1800-2023 13.4.3).
        functions,
        root_subroutines: false,
        active_interfaces: Arc::default(),
        // Inside the package, `p::x` names its own item `x`.
        package: Some(owner.scope_name.clone().into()),
        timescale: timescales::for_tree(owner.timescales.clone(), &owner.tree)?,
        interface_instance: None,
        interface_parent: None,
        instance_scope: None,
        declared_values: false,
        interface_port_view: false,
        generate_scope: None,
    })
}

/// Make the declarations of request `index` of package `owner_name` at once,
/// as the package makes a specialization of a class template it declares
/// itself (IEEE 1800-2023 8.25): the specialization's class, its member
/// types, the signatures of its methods and its static properties, and
/// those of the specializations it is made of. The scope that asks for it
/// sees the class at once, and the rest in its next pass. What makes the
/// declarations fail is the error of the request.
fn declare(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    owner_name: &str,
    index: usize,
) -> Converted<()> {
    // The package is analyzed before the scopes that use it.
    let Some(facts) = session.foreign.facts.get(owner_name).cloned() else {
        return Err(unsupported(format!(
            "a specialization of a class template of package `{owner_name}` before its analysis"
        )));
    };
    let owner = session.foreign.owners[owner_name].clone();
    let request = session.foreign.requests[owner_name][index].clone();
    // A specialization of a class template of a package the package uses,
    // such as the base of the one asked for, is made at once too, and seen
    // in the next attempt. So are the classes the arguments name, laid out
    // in the scope that asks, after an attempt without them fails: a
    // specialization may extend one (IEEE 1800-2023 8.25), which the package
    // does not see itself.
    let mut argument_classes: Option<Vec<Arc<Class>>> = None;
    let mut attempt = 0;
    let (declared, mut scope) = loop {
        attempt += 1;
        let others = |registry: &Registry| {
            registry
                .declared
                .iter()
                .filter(|(other, _)| *other != owner_name)
                .map(|(_, symbols)| symbols.classes.len())
                .sum::<usize>()
        };
        let before = others(&session.foreign);
        // The package sees the specializations made of the class templates
        // of the packages it uses, as an analysis of it does (see
        // `Registry::extend`): one of its class templates may extend one.
        let mut imported = owner.imports.clone();
        for (other, symbols) in session
            .foreign
            .prepared
            .iter()
            .chain(session.foreign.declared.iter())
        {
            if other != owner_name && owner.imports.package_scopes.contains(other) {
                imported.extend(symbols);
            }
        }
        for class in argument_classes.iter().flatten() {
            if !imported
                .classes
                .iter()
                .any(|known| known.name == class.name)
            {
                imported.classes.push(class.clone());
            }
        }
        let context = owner_context(&owner, imported, facts.functions.clone())?;
        let mut scope = Session {
            classes: facts.classes.clone(),
            class_declaration_scopes: facts.class_declaration_scopes.clone(),
            class_scope_recordings: facts.class_scope_recordings,
            class_specializations: facts.class_specializations.clone(),
            discovering_specialization: session.discovering_specialization.clone(),
            foreign: std::mem::take(&mut session.foreign),
            types: std::mem::take(&mut session.types),
            virtual_interfaces: session.virtual_interfaces.clone(),
            scope_parameter_literals: facts.parameter_literals.clone(),
            scope_constant_types: facts.constant_types.clone(),
            ..Session::default()
        };
        let declared = declarations_of(&context, &mut scope, &owner, &request, &facts);
        session.foreign = std::mem::take(&mut scope.foreign);
        session.types = std::mem::take(&mut scope.types);
        if declared.is_ok() || attempt >= 16 {
            break (declared, scope);
        }
        if argument_classes.is_none() {
            argument_classes = Some(arguments_classes(tree, session, &owner, &request));
            if argument_classes
                .as_ref()
                .is_some_and(|classes| !classes.is_empty())
            {
                continue;
            }
        }
        if others(&session.foreign) == before {
            break (declared, scope);
        }
    };
    let (name, made, symbols, declarations) = declared?;
    // The next specialization of the package is made with this one, as an
    // analysis of the package makes them all: one may extend another.
    session.foreign.facts.insert(
        owner_name.to_owned(),
        Arc::new(OwnerFacts {
            classes: std::mem::take(&mut scope.classes),
            class_declaration_scopes: std::mem::take(&mut scope.class_declaration_scopes),
            class_scope_recordings: scope.class_scope_recordings,
            class_specializations: std::mem::take(&mut scope.class_specializations),
            const_env: facts.const_env.clone(),
            type_aliases: facts.type_aliases.clone(),
            functions: facts.functions.clone(),
            parameter_literals: facts.parameter_literals.clone(),
            constant_types: facts.constant_types.clone(),
        }),
    );
    // The scope that asked sees the classes in the rest of its pass.
    for class in &symbols.classes {
        super::keep_layout(session, &class.name, class.clone());
    }
    let registry = &mut session.foreign;
    for (class, specialization) in made {
        registry
            .generics
            .insert(class.clone(), specialization.generic.clone());
        registry.specializations.insert(class, specialization);
    }
    registry.declarations.extend(declarations);
    match registry.declared.get_mut(owner_name) {
        Some(known) => Arc::make_mut(known).extend(&symbols),
        None => {
            registry
                .declared
                .insert(owner_name.to_owned(), Arc::new(symbols));
        }
    }
    registry.requests.get_mut(owner_name).expect("the request")[index].name = Some(name);
    registry.revision += 1;
    Ok(())
}

/// The classes the arguments of `request`, a request of `owner`, name that
/// are not the owner's, laid out in the scope `tree` that asks for the
/// specialization: its own classes, and the classes and specializations of
/// other packages, also of packages analyzed after `owner`, which `owner`
/// does not see.
fn arguments_classes(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    owner: &Owner,
    request: &Request,
) -> Vec<Arc<Class>> {
    let mut classes = Vec::new();
    for ty in request.arguments.types.values() {
        let Some(class) = ty.class_in(&session.types).map(|class| class.to_string()) else {
            continue;
        };
        // The owner makes its own; the scope that asks sees the others,
        // a specialization of a class template of another package among
        // them.
        if owner.owns_class(&class) {
            continue;
        }
        if let Ok(layout) = super::class(
            tree,
            session,
            &class,
            &ConstEnv::default(),
            &TypeAliases::default(),
        ) {
            classes.push(layout);
        }
    }
    classes
}

/// What [`declare`] makes in `scope`, the session of `owner`, for
/// `request`: the name of the specialization, the specializations made,
/// those after the first `before` of the session, and their symbols and
/// declarations.
#[allow(clippy::type_complexity)]
fn declarations_of(
    tree: &AnalysisContext<'_>,
    scope: &mut Session,
    owner: &Owner,
    request: &Request,
    facts: &OwnerFacts,
) -> Converted<(
    String,
    Vec<(String, Arc<specializations::Specialization>)>,
    ScopeSymbols,
    HashMap<String, Arc<DeclarationScope>>,
)> {
    let name =
        specializations::make_bound(tree, scope, &request.generic, request.arguments.clone())?;
    let mut symbols = ScopeSymbols::default();
    let made = declare_made(
        tree,
        scope,
        owner,
        facts,
        facts.class_specializations.len(),
        &mut symbols,
    )?;
    let names: Vec<String> = made.iter().map(|(name, _)| name.clone()).collect();
    let declarations =
        specializations::export_declarations_of(scope, &symbols.class_member_types, &names);
    Ok((name, made, symbols, declarations))
}

/// The declarations of the specializations of the class templates of
/// `owner` that `scope` made after its first `seen`, added to
/// `symbols`: their classes, member types, static properties and the
/// signatures of their methods. Binding the signatures may make more, such
/// as the specialization a formal's type names, until none is new.
fn declare_made(
    tree: &AnalysisContext<'_>,
    scope: &mut Session,
    owner: &Owner,
    facts: &OwnerFacts,
    mut seen: usize,
    symbols: &mut ScopeSymbols,
) -> Converted<Vec<(String, Arc<specializations::Specialization>)>> {
    // The specializations of the owner's own classes: making one may
    // record a class of the scope that asked, as one of its arguments.
    let mut made: Vec<(String, Arc<specializations::Specialization>)> = Vec::new();
    let mut directions = (*symbols.subroutine_directions).clone();
    // Keep siblings in one signature pass. Visit their newly discovered
    // families before taking another family from the stack, so branching
    // recursion reaches its ancestry check without materializing a generation.
    let mut pending = Vec::new();
    loop {
        let added = &scope.class_specializations[seen.min(scope.class_specializations.len())..];
        for siblings in added.chunk_by(|(_, a), (_, b)| a.same_discoverer(b)).rev() {
            let batch: Vec<_> = siblings
                .iter()
                .filter(|(_, specialization)| owner.owns_class(&specialization.generic))
                .cloned()
                .collect();
            if !batch.is_empty() {
                pending.push(batch);
            }
        }
        seen = scope.class_specializations.len();
        let Some(new) = pending.pop() else { break };
        let names: Vec<String> = new.iter().map(|(name, _)| name.clone()).collect();
        let caller = scope.discovering_specialization.clone();
        for (class, specialization) in &new {
            scope.discovering_specialization = Some(specialization.clone());
            super::class(tree, scope, class, &facts.const_env, &facts.type_aliases)?;
            let layout = Arc::new(
                super::exported_class(tree, scope, class, &facts.const_env)
                    .ok_or_else(|| unsupported(format!("class `{class}`")))?,
            );
            // The static properties of the class are variables of its
            // package (IEEE 1800-2023 8.9).
            for property in layout
                .statics
                .iter()
                .filter(|property| property.owner == *class)
            {
                let mut signal = Signal::new(property.variable.clone(), property.r#type.clone());
                signal.package_variable =
                    Some((owner.state_owner.clone(), property.variable.clone()));
                symbols.state_signals.push(signal);
            }
            symbols.classes.push(layout);
            symbols.class_member_types.insert(
                class.clone(),
                specializations::export_member_types_of(tree, scope, class),
            );
            symbols
                .constant_types
                .extend(specializations::export_constant_types_of(
                    tree, scope, class,
                ));
        }
        scope.discovering_specialization = caller;
        let set: HashMap<_, _> = new.iter().cloned().collect();
        let (params, shapes, new_directions) =
            procedural::specialization_argument_names(tree, scope, &set)?;
        symbols.subroutine_params.extend(params);
        symbols.subroutine_shapes.extend(
            shapes
                .into_iter()
                .map(|(name, shapes)| (name, Arc::new(shapes))),
        );
        directions.extend(new_directions);
        symbols
            .function_return_types
            .extend(dimensions::specialization_return_types(
                tree, scope, &names, &set,
            )?);
        made.extend(new);
    }
    symbols.subroutine_directions = Arc::new(directions);
    Ok(made)
}

fn build(session: &mut Session, name: &str, caller: &ScopeSymbols) -> Converted<()> {
    if session.foreign.active.len() >= 16 {
        return Err(unsupported("foreign class scopes nested more than 16 deep"));
    }
    if !session.foreign.active.insert(name.into()) {
        return Ok(());
    }
    let result =
        if session.declarations_only || session.foreign.owners[name].imports.declarations_only {
            // The declarations of the specializations are made at once (see
            // `declare`); their bodies come with the analysis that lowers them.
            Ok(())
        } else {
            match build_from_facts(session, name, caller) {
                Ok(true) => Ok(()),
                Ok(false) => build_inner(session, name, caller),
                Err(error) => Err(error),
            }
        };
    session.foreign.active.remove(name);
    result
}

/// Make the specializations of package `name`'s class templates from its
/// facts (see [`specialize_from_facts`]) and link its state with them
/// (see `packages::link_specializations`). `false` if the package has no
/// facts, scope or state to make them from, or its state does not link.
fn build_from_facts(session: &mut Session, name: &str, caller: &ScopeSymbols) -> Converted<bool> {
    let Some(own) = session.foreign.own_states.get(name).cloned() else {
        return Ok(false);
    };
    let Some(made) = specialize_from_facts(session, name, caller)? else {
        return Ok(false);
    };
    let owner = session.foreign.owners[name].clone();
    let Specialized {
        mut symbols,
        declarations,
        pending_state,
        ..
    } = made;
    let mut no_state = None;
    owner.rewrite_unit_state(&mut symbols, &mut no_state);
    let registry = &mut session.foreign;
    registry.declarations.extend(declarations);
    let previous = registry.prepared.insert(name.into(), Arc::new(symbols));
    // The state links with the specializations made, which a scope sees
    // while the package's are not being made.
    registry.active.remove(name);
    let linked = match &pending_state {
        Some(pending) => packages::link_specializations(
            &owner.scope_name,
            &owner.tree,
            owner.timescales.clone(),
            &own,
            pending,
            &owner.imports,
            session,
        ),
        None => Ok(Ok(None)),
    };
    session.foreign.active.insert(name.into());
    let mut state = match linked? {
        Ok(state) => state,
        Err(link::Unlinkable(_)) => {
            let registry = &mut session.foreign;
            match previous {
                Some(previous) => registry.prepared.insert(name.into(), previous),
                None => registry.prepared.remove(name),
            };
            return Ok(false);
        }
    };
    if let Some(module) = &mut state
        && owner.state_owner != owner.scope_name
    {
        module.set_unit_owner(owner.state_owner.clone());
    }
    let registry = &mut session.foreign;
    registry.complete.insert(name.into());
    if let Some(state) = state {
        registry
            .states
            .insert(owner.state_owner.clone(), Arc::new(state));
    }
    registry.revision += 1;
    Ok(true)
}

/// The specializations of package `name`'s class templates that `declare`
/// made, with their methods lowered in the package's scope as its last
/// analysis bound its declarations (see `Module::of_specializations`), in a
/// session made from the package's facts. `None` without them.
fn specialize_from_facts(
    session: &mut Session,
    name: &str,
    caller: &ScopeSymbols,
) -> Converted<Option<Specialized>> {
    let registry = &session.foreign;
    let (Some(snapshot), Some(facts), Some(signatures)) = (
        registry.scopes.get(name).cloned(),
        registry.facts.get(name).cloned(),
        registry.declared.get(name).cloned(),
    ) else {
        return Ok(None);
    };
    let owner = registry.owners[name].clone();
    let requests: Vec<_> = registry.requests[name]
        .iter()
        .map(|request| (request.generic.clone(), request.arguments.clone()))
        .collect();
    let mut signatures = (*signatures).clone();
    let mut scope = Session {
        classes: facts.classes.clone(),
        class_declaration_scopes: facts.class_declaration_scopes.clone(),
        class_scope_recordings: facts.class_scope_recordings,
        class_specializations: facts.class_specializations.clone(),
        foreign: std::mem::take(&mut session.foreign),
        types: std::mem::take(&mut session.types),
        body_facts: std::mem::take(&mut session.body_facts),
        published: std::mem::take(&mut session.published),
        virtual_interfaces: session.virtual_interfaces.clone(),
        virtual_interface_calls: session.virtual_interface_calls.clone(),
        next_call_site: session.next_call_site,
        scope_parameter_literals: facts.parameter_literals.clone(),
        scope_constant_types: facts.constant_types.clone(),
        ..Session::default()
    };
    let mut leaving = HashSet::default();
    let mut analyzed = Vec::new();
    let result = (|| -> Converted<Option<Specialized>> {
        let context = AnalysisContext {
            specify_index_checks: None,
            syntax_tree: &owner.tree,
            parameter_overrides: Cow::Owned(HashMap::default()),
            imported: Arc::default(),
            functions: const_functions::ConstantFunctions::default(),
            root_subroutines: false,
            active_interfaces: Arc::default(),
            package: Some(owner.scope_name.clone().into()),
            timescale: timescales::for_tree(owner.timescales.clone(), &owner.tree)?,
            interface_instance: None,
            interface_parent: None,
            instance_scope: None,
            declared_values: false,
            interface_port_view: false,
            generate_scope: None,
        };
        // The specializations the bodies of the requested ones name, such as
        // `Impl#(T)` in a method of `Db#(T)`, are made in their scopes, as the
        // discovery of an analysis of the package makes them (IEEE 1800-2023
        // 8.25), with their declarations.
        let seen = scope.class_specializations.len();
        {
            let context = owner_context(&owner, owner.imports.clone(), facts.functions.clone())?;
            scope.foreign_arguments = requests;
            specializations::collect(&context, &mut scope, snapshot.packed_dimensions());
            scope.foreign_arguments.clear();
            scope.foreign_names.clear();
            if let Some(error) = scope.foreign_error.take() {
                return Err(error);
            }
            declare_made(&context, &mut scope, &owner, &facts, seen, &mut signatures)?;
            // A specialization that extends a class of a scope that asks for
            // it may inherit members the package does not know of, which
            // hide the names it qualifies with its own (8.25, 26.3): the
            // package is analyzed again without its context for it (see
            // `specialize`).
            let open = match scope.foreign.open.get(name) {
                Some(open) => open.clone(),
                None => {
                    let open = packages::self_qualified_names_are_plain(
                        &owner.scope_name,
                        &context,
                        |package| owner.imports.package_scopes.contains(package),
                    )?;
                    scope.foreign.open.insert(name.into(), open.clone());
                    open
                }
            };
            match open {
                Some(open) => {
                    // The bases are told by every class the package knows,
                    // its own and the specializations made before.
                    let mut known = signatures.classes.clone();
                    let declared: HashSet<&str> =
                        known.iter().map(|class| class.name.as_str()).collect();
                    let laid_out: Vec<Arc<Class>> = scope
                        .classes
                        .values()
                        .map(|(class, _)| class.clone())
                        .filter(|class| !declared.contains(class.name.as_str()))
                        .collect();
                    known.extend(laid_out);
                    leaving = leaving_classes(&owner, &known, &open)
                        .into_iter()
                        .filter(|class| signatures.classes.iter().any(|made| made.name == *class))
                        .collect();
                }
                None => return Ok(None),
            }
        }
        // Those take the full analysis of the package, asked by their own
        // requests: a request of one that another only names is the
        // package's as a whole.
        if !leaving.is_empty() {
            let requested: Vec<_> = scope.foreign.requests[name]
                .iter()
                .filter(|request| {
                    request
                        .name
                        .as_ref()
                        .is_some_and(|made| leaving.contains(made))
                })
                .collect();
            if requested
                .iter()
                .filter_map(|request| request.name.as_ref())
                .collect::<HashSet<_>>()
                .len()
                != leaving.len()
            {
                return Ok(None);
            }
            analyzed = requested
                .into_iter()
                .map(|request| (request.generic.clone(), request.arguments.clone()))
                .collect();
        }
        let classes: HashSet<String> = signatures
            .classes
            .iter()
            .map(|class| class.name.clone())
            .filter(|class| !leaving.contains(class))
            .collect();
        let mut imports = specialization_imports(&mut scope, &owner, caller);
        // The inline randomizations of the package's own code are lowered
        // again over the classes the specializations add (IEEE 1800-2023
        // 18.7): their arms cover the specializations derived from the
        // classes they randomize.
        if let Some(own) = scope.foreign.own_states.get(name).cloned() {
            for request in &own.inline_randomizations {
                if !imports
                    .inline_randomizations
                    .iter()
                    .any(|known| known.key == request.key)
                {
                    imports.inline_randomizations.push(request.clone());
                }
            }
        }
        // The methods are lowered in the context the package's analysis
        // lowered its own in: without the package's, with its own items
        // imported by their qualified names, where a local hides them.
        let context = match snapshot.qualified() {
            Some(qualified) => {
                imports.extend(qualified);
                AnalysisContext {
                    package: None,
                    ..context
                }
            }
            None => context,
        };
        specialize_with(
            &mut scope,
            &owner,
            caller,
            &context,
            imports,
            Some(HashSet::default()),
            Some((&snapshot, &signatures, &classes)),
            false,
        )
        .map(Some)
    })();
    session.foreign = std::mem::take(&mut scope.foreign);
    session.types = std::mem::take(&mut scope.types);
    session.body_facts = std::mem::take(&mut scope.body_facts);
    session.published = std::mem::take(&mut scope.published);
    session.next_call_site = scope.next_call_site;
    let Some(mut made) = result? else {
        return Ok(None);
    };
    if !leaving.is_empty() {
        let full = analyze_for(session, name, caller, analyzed, true)?;
        made.symbols.extend(&full.symbols);
        made.declarations.extend(full.declarations);
        if let Some(analyzed) = &full.pending_state {
            made.pending_state = Some(Arc::new(packages::with_full_analysis(
                made.pending_state.as_deref(),
                analyzed,
                &leaving,
            )));
        }
    }
    Ok(Some(made))
}

/// Analyzes package `name` for the specializations requested of its class
/// templates, in a session of its own that takes over the registry, the
/// types and the call sites of `session` and gives them back.
fn build_inner(session: &mut Session, name: &str, caller: &ScopeSymbols) -> Converted<()> {
    let owner = session.foreign.owners[name].clone();
    let arguments = session.foreign.requests[name]
        .iter()
        .map(|r| (r.generic.clone(), r.arguments.clone()))
        .collect();
    let mut symbols = analyze_for(session, name, caller, arguments, false)?;
    owner.rewrite_unit_state(&mut symbols.symbols, &mut symbols.state_module);
    let registry = &mut session.foreign;
    registry.declarations.extend(symbols.declarations.drain());
    registry
        .prepared
        .insert(name.into(), Arc::new(symbols.symbols));
    // Keep the signatures, as build_from_facts does. A later request for
    // this owner builds on the layouts already recorded in its facts.
    registry.complete.insert(name.into());
    if let Some(module) = symbols.state_module {
        registry
            .states
            .insert(owner.state_owner.clone(), Arc::new(module));
    }
    registry.revision += 1;
    Ok(())
}

/// Analyze package `name` for the specializations `arguments` of its class
/// templates (see [`specialize`]) and register the specializations and the
/// names of the requests it made; with `pending`, keep its state module
/// unpublished.
fn analyze_for(
    session: &mut Session,
    name: &str,
    caller: &ScopeSymbols,
    arguments: Vec<(String, BoundArguments)>,
    pending: bool,
) -> Converted<Specialized> {
    let owner = session.foreign.owners[name].clone();
    let mut scope = Session {
        foreign_arguments: arguments,
        foreign: std::mem::take(&mut session.foreign),
        types: std::mem::take(&mut session.types),
        body_facts: std::mem::take(&mut session.body_facts),
        published: std::mem::take(&mut session.published),
        virtual_interfaces: session.virtual_interfaces.clone(),
        virtual_interface_calls: session.virtual_interface_calls.clone(),
        next_call_site: session.next_call_site,
        ..Session::default()
    };
    let result = specialize(&mut scope, &owner, name, caller, pending);
    session.foreign = scope.foreign;
    session.types = scope.types;
    session.body_facts = std::mem::take(&mut scope.body_facts);
    session.published = std::mem::take(&mut scope.published);
    session.next_call_site = scope.next_call_site;
    session.virtual_interfaces = scope.virtual_interfaces.take();
    let symbols = result?;
    let table = &mut session.types;
    let registry = &mut session.foreign;
    for request in registry.requests.get_mut(name).unwrap() {
        if let Some((_, _, bound)) = scope.foreign_names.iter().find(|(generic, arguments, _)| {
            generic == &request.generic && arguments.same(&request.arguments, table)
        }) {
            request.name = Some(bound.clone());
        }
    }
    for (class, specialization) in &scope.class_specializations {
        registry
            .generics
            .insert(class.clone(), specialization.generic.clone());
        registry
            .specializations
            .insert(class.clone(), specialization.clone());
    }
    Ok(symbols)
}

/// What analyzing a package for its specializations made.
struct Specialized {
    symbols: ScopeSymbols,
    declarations: HashMap<String, Arc<DeclarationScope>>,
    state_module: Option<crate::ir::Module>,
    /// Of specializations made from facts, their state, which the
    /// package's is linked with (see `packages::link_specializations`).
    pending_state: Option<Arc<packages::PendingState>>,
}

fn specialize(
    session: &mut Session,
    owner: &Owner,
    name: &str,
    caller: &ScopeSymbols,
    pending: bool,
) -> Converted<Specialized> {
    let context = AnalysisContext {
        specify_index_checks: None,
        syntax_tree: &owner.tree,
        parameter_overrides: Cow::Owned(HashMap::default()),
        imported: Arc::default(),
        functions: const_functions::ConstantFunctions::default(),
        root_subroutines: false,
        active_interfaces: Arc::default(),
        // Inside the package, `p::x` names its own item `x`.
        package: Some(owner.scope_name.clone().into()),
        timescale: timescales::for_tree(owner.timescales.clone(), &owner.tree)?,
        interface_instance: None,
        interface_parent: None,
        instance_scope: None,
        declared_values: false,
        interface_port_view: false,
        generate_scope: None,
    };

    let imports = specialization_imports(session, owner, caller);
    // The classes whose specializations may extend a class of the scopes
    // that ask for them, when nothing else hides a name the package
    // qualifies with its own.
    let open = match session.foreign.open.get(name) {
        Some(open) => open.clone(),
        None => {
            let open =
                packages::self_qualified_names_are_plain(&owner.scope_name, &context, |package| {
                    owner.imports.package_scopes.contains(package)
                })?;
            session.foreign.open.insert(name.into(), open.clone());
            open
        }
    };
    specialize_with(
        session, owner, caller, &context, imports, open, None, pending,
    )
}

/// What the specializations of `owner`'s class templates import:
/// the owner's imports, what `caller` hands over, and the interface
/// instances and their subroutines that virtual interfaces reach.
fn specialization_imports(
    session: &mut Session,
    owner: &Owner,
    caller: &ScopeSymbols,
) -> ScopeSymbols {
    let mut imports = owner.imports.clone();
    // Preserve the owner's existing bindings when caller metadata also
    // contains imported classes or routines from that package.
    imports.extend(&caller_view_for(
        caller,
        &owner.scope_name,
        &owner.state_owner,
    ));
    // Like every scope, a specialization may reach the interface
    // instances through virtual interfaces (IEEE 1800-2023 25.9).
    if let Some(declarations) = session.virtual_interfaces.clone() {
        for signal in
            crate::ast::virtual_interfaces::member_signals(&declarations, &mut session.types)
        {
            if !imports
                .state_signals
                .iter()
                .any(|known| known.name == signal.name)
            {
                imports.state_signals.push(signal);
            }
        }
    }
    // So may it call their tasks and functions, also those built for the
    // design: of a specialization of a parameterized interface, or whose
    // hierarchical names each instance resolves.
    let mut imports = Arc::new(imports);
    crate::ast::virtual_interface_calls::import_specializations(session, &mut imports);
    Arc::unwrap_or_clone(imports)
}

/// [`specialize`] in `context` with `imports`, or with `scope` only the
/// specializations it names in the package's scope it holds (see
/// `Module::of_specializations`).
#[allow(clippy::too_many_arguments)]
fn specialize_with(
    session: &mut Session,
    owner: &Owner,
    caller: &ScopeSymbols,
    context: &AnalysisContext<'_>,
    imports: ScopeSymbols,
    open: Option<HashSet<String>>,
    scope: Option<packages::SpecializationScope<'_>>,
    pending: bool,
) -> Converted<Specialized> {
    let context = context.clone();
    let mut package = packages::analyze_package_or_specializations(
        &owner.scope_name,
        &context,
        session,
        imports.clone(),
        HashMap::default(),
        None,
        scope,
        pending,
    )?;
    if !open.is_some_and(|open| inherits_within(owner, &package.symbols.classes, &open)) {
        let context = AnalysisContext {
            package: None,
            ..context.clone()
        };
        // Class statics already have qualified names. Unlike ordinary
        // package variables, their new declarations would collide with
        // the first pass's imported storage.
        let statics = package
            .symbols
            .classes
            .iter()
            .flat_map(|class| class.statics.iter())
            .filter(|property| owner.owns_class(&property.owner))
            .map(|property| property.variable.clone())
            .collect();
        let own_items = package.symbols.clone().without(&statics);
        package = packages::analyze_package_or_specializations(
            &owner.scope_name,
            &context,
            session,
            imports,
            HashMap::default(),
            Some(&own_items),
            scope,
            pending,
        )?;
    }
    if let Some(error) = session.foreign_error.take() {
        return Err(error);
    }
    let mut symbols = package.symbols;
    symbols.aliases.clear();
    symbols.declarations_only = false;
    with_caller_locals(&mut symbols, caller, owner);
    let declarations =
        specializations::export_declarations(&context, session, &symbols.class_member_types);
    Ok(Specialized {
        symbols,
        declarations,
        state_module: package.state_module,
        pending_state: package.pending_state,
    })
}

/// The symbols of `caller`, handed over by the scopes that asked for
/// specializations (see `hand_over`), that a scope sees besides its own:
/// the classes and their member types, the constants bound to their
/// members, the variables of other packages than `name`, and the
/// qualified routines with the variables they declare.
fn caller_view(caller: &ScopeSymbols, name: &str) -> ScopeSymbols {
    caller_view_for(caller, name, name)
}

fn caller_view_for(caller: &ScopeSymbols, scope_name: &str, state_owner: &str) -> ScopeSymbols {
    ScopeSymbols {
        classes: caller.classes.clone(),
        class_member_types: caller.class_member_types.clone(),
        // Only bound class members cross the template boundary. Module
        // constants must not become visible in the package's lexical scope.
        constant_types: caller
            .constant_types
            .iter()
            .filter(|(name, _)| {
                name.rsplit_once("::")
                    .is_some_and(|(owner, _)| caller.class_member_types.contains_key(owner))
            })
            .map(|(name, ty)| (name.clone(), ty.clone()))
            .collect(),
        state_signals: caller
            .state_signals
            .iter()
            .filter(|signal| {
                !signal.name().starts_with(&format!("{scope_name}::"))
                    && signal
                        .package_variable
                        .as_ref()
                        .is_none_or(|(owner, _)| owner != scope_name && owner != state_owner)
            })
            .cloned()
            .collect(),
        // Only qualified routines, the methods of classes the actual
        // type arguments name: a body of the package resolves an
        // unqualified call in its own scope, not the caller's (26.3).
        subroutine_params: qualified(&caller.subroutine_params),
        subroutine_shapes: qualified(&caller.subroutine_shapes),
        subroutine_directions: Arc::new(qualified(&caller.subroutine_directions)),
        subroutines: caller
            .subroutines
            .iter()
            .filter(|subroutine| subroutine.name.contains("::"))
            .cloned()
            .collect(),
        // With the variables they declare (see `handed_over`).
        locals: {
            let declared = caller
                .subroutines
                .iter()
                .filter(|subroutine| subroutine.name.contains("::"))
                .flat_map(|subroutine| declared_names(subroutine))
                .collect::<HashSet<_>>();
            caller
                .locals
                .iter()
                .filter(|local| declared.contains(local.name.as_str()))
                .cloned()
                .collect()
        },
        function_return_types: qualified(&caller.function_return_types),
        ..Default::default()
    }
}

/// Add to the `symbols` of `owner`'s specializations the variables
/// of the subroutines of other scopes among them, which `caller` handed over
/// with them (see [`hand_over`]): a scope that takes these subroutines from
/// the specializations (see [`Registry::extend`]) declares their formals and
/// locals as variables of its own, as it does those of the package's.
fn with_caller_locals(symbols: &mut ScopeSymbols, caller: &ScopeSymbols, owner: &Owner) {
    let declared = symbols
        .subroutines
        .iter()
        .filter(|subroutine| !owner.owns_subroutine(&subroutine.name))
        .flat_map(|subroutine| declared_names(subroutine))
        .collect::<HashSet<_>>();
    if declared.is_empty() {
        return;
    }
    let mut known = symbols
        .locals
        .iter()
        .map(|local| local.name.clone())
        .collect::<HashSet<_>>();
    let missing = LocalIndex::new(&caller.locals)
        .named(&declared)
        .into_iter()
        .filter(|local| known.insert(local.name.clone()))
        .cloned()
        .collect::<Vec<_>>();
    symbols.locals.extend(missing);
}

/// Whether each of `classes` that specializes one of the classes `open` of
/// `owner` inherits from classes of the owner alone, whose members
/// its syntax tells: through the class it extends, and for an interface
/// class through those it extends (IEEE 1800-2023 8.26.3).
fn inherits_within(owner: &Owner, classes: &[Arc<Class>], open: &HashSet<String>) -> bool {
    leaving_classes(owner, classes, open).is_empty()
}

/// Those of `classes` that specialize one of the classes `open` of
/// `owner` and inherit from a class that is not the owner's (see
/// [`inherits_within`]).
fn leaving_classes(
    owner: &Owner,
    classes: &[Arc<Class>],
    open: &HashSet<String>,
) -> HashSet<String> {
    if open.is_empty() {
        return HashSet::default();
    }
    let prefix = format!("{}::", owner.scope_name);
    let by_name = classes
        .iter()
        .map(|class| (class.name.as_str(), &**class))
        .collect::<HashMap<_, _>>();
    // The name of a specialization is that of its class with its
    // arguments after it; the name itself may hold any text.
    let specializes = |class: &Class| {
        if !owner.owns_class(&class.name) {
            return false;
        }
        let Some(rest) = class.name.strip_prefix(&prefix) else {
            return false;
        };
        open.iter().any(|open| {
            let after = rest.strip_prefix(open.as_str());
            let after = match (&owner.unit_hash, after) {
                (Some(suffix), Some(after)) => after.strip_prefix(suffix.as_str()),
                (None, after) => after,
                (Some(_), None) => None,
            };
            after.is_some_and(|arguments| arguments.is_empty() || arguments.starts_with("#("))
        })
    };
    let mut leaving = HashSet::default();
    for start in classes.iter().filter(|class| specializes(class)) {
        let mut seen = HashSet::default();
        let mut pending = vec![&**start];
        'walk: while let Some(class) = pending.pop() {
            if !seen.insert(class.name.as_str()) {
                continue;
            }
            let parents = class.base.iter().chain(
                class
                    .is_interface
                    .then_some(&class.interfaces)
                    .into_iter()
                    .flatten(),
            );
            for parent in parents {
                match by_name.get(parent.as_str()) {
                    Some(parent) if owner.owns_class(&parent.name) => pending.push(parent),
                    _ => {
                        leaving.insert(start.name.clone());
                        break 'walk;
                    }
                }
            }
        }
    }
    leaving
}

/// The package scope `tree` is, by name, or [`packages::UNIT`] for a
/// compilation unit; `None` for another scope.
fn package_owner(tree: &AnalysisContext<'_>) -> Option<String> {
    match tree.root_unit() {
        Ok(unit) if unit.kind == celox_sv_syntax::UnitKind::Package => {
            Some(instances::normalize_identifier(&unit.name.spelling))
        }
        Err(_) => Some(packages::UNIT.to_owned()),
        _ => None,
    }
}

/// Records what scope `tree` declared that specializations of package class
/// templates may name, and makes the specializations still to be made.
pub(in crate::ast) fn finish(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    caller: &ScopeSymbols,
) -> Converted<()> {
    record_declarations(tree, session, caller);
    // A full analysis inside build_inner reaches here before its
    // package has qualified the references in method bodies. The outer
    // completion loop publishes those methods through prepared. Handing
    // over the raw bodies first would shadow these qualified versions.
    if !session.foreign.active.is_empty() {
        return Ok(());
    }
    let package_owner = package_owner(tree);
    record_symbols(session, caller, package_owner.as_deref());
    complete(session)
}

/// Publish the class declarations as each package finishes. A specialization
/// request from a later package can clear the session's local class tables
/// before its derived methods bind inherited names (IEEE 1800-2023 8.13).
pub(in crate::ast) fn record_declarations(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    caller: &ScopeSymbols,
) {
    let declarations =
        specializations::export_declarations(tree, session, &caller.class_member_types);
    session.foreign.declarations.extend(declarations);
}

/// Hand over the packages in analysis order after qualifying their symbols.
/// A method supplied by a type argument resolves names in its declaring
/// package, even when the template owner has an item of the same name.
pub(in crate::ast) fn finish_packages<'a>(
    session: &mut Session,
    design: &packages::SharedDesignSubroutines,
    packages: impl Iterator<Item = (&'a str, &'a ScopeSymbols)>,
) -> Converted<()> {
    // A type argument can override a method with one that calls a
    // routine from a package analyzed after the template owner. Refresh
    // the index for linking those already-bound calls, leaving the
    // template's lexical imports unchanged (IEEE 1800-2023 8.25, 26.3).
    for owner in session.foreign.owners.values_mut() {
        Arc::make_mut(owner).imports.design_subroutines = design.clone();
    }
    for (name, symbols) in packages {
        if !symbols.declarations_only {
            record_symbols(session, symbols, Some(name));
        }
    }
    complete(session)
}

/// Hand over the argument symbols of a scope (possibly a package).
fn record_symbols(session: &mut Session, caller: &ScopeSymbols, package_owner: Option<&str>) {
    #[cfg(debug_assertions)]
    let mut by_scans = (*session.foreign.argument_symbols).clone();
    hand_over(
        Arc::make_mut(&mut session.foreign.argument_symbols),
        caller,
        package_owner,
    );
    #[cfg(debug_assertions)]
    {
        hand_over_by_scans(&mut by_scans, caller, package_owner);
        debug_assert!(
            by_scans == *session.foreign.argument_symbols,
            "the symbols handed over by name sets differ from those of the scans"
        );
    }
}

/// Make the specializations no full analysis has made yet, with every
/// symbol handed over.
fn complete(session: &mut Session) -> Converted<()> {
    let mut relink = HashSet::default();
    loop {
        let registry = &session.foreign;
        let before = registry.request_count();
        let caller = Arc::clone(&registry.argument_symbols);
        let mut names = registry
            .requests
            .keys()
            .filter(|name| !registry.complete.contains(*name) && !registry.active.contains(*name))
            .cloned()
            .collect::<Vec<_>>();
        // A static initializer may call a specialization that another
        // scope already requested. Build packages in dependency order so
        // the initializer sees its imported methods even when the set of
        // requests stays unchanged throughout this pass.
        names.sort_unstable_by_key(|name| registry.owners[name].package_order);
        for name in &names {
            build(session, name, &caller)?;
        }
        // A method body can request a specialization of a package already
        // visited in this pass. The request marks its owner incomplete.
        // Finish those requests before the package linker takes its view
        // of the classes, so virtual dispatch sees every implementation.
        if session.foreign.request_count() != before {
            // A new request can also affect another package in this pass:
            // its initializer may call the requesting method transitively.
            // Revisit those states once all the method bodies are ready.
            relink.extend(names.into_iter().filter(|name| {
                session
                    .foreign
                    .owners
                    .get(name)
                    .is_some_and(|owner| session.foreign.states.contains_key(&owner.state_owner))
            }));
            continue;
        }
        // A specialized package state is linked as its methods are built.
        // If its initializers called a new specialization, only declarations
        // were available then. Refresh those states with the method bodies.
        if relink.is_empty() {
            return Ok(());
        }
        for name in relink.drain() {
            session.foreign.complete.remove(&name);
        }
    }
}

/// Add to `known`, the symbols a foreign specialization's lowering sees, those
/// of `caller` it does not have yet: the static variables of `caller`'s
/// classes and their methods, its classes, and its subroutines as a scope
/// that is not `package_owner` lowers them, with their variables. Each is
/// told apart by its name.
fn hand_over(known: &mut ScopeSymbols, caller: &ScopeSymbols, package_owner: Option<&str>) {
    known
        .class_member_types
        .extend(caller.class_member_types.clone());
    // The static properties of its classes, and the static variables of
    // their methods, are variables of the scope, which a package lowering
    // those methods for a specialization shares (IEEE 1800-2023 6.21, 8.9).
    let class_names = caller
        .classes
        .iter()
        .map(|class| class.name.as_str())
        .collect::<HashSet<_>>();
    // A method of a class is named by the class and `::`, and a class name
    // may hold `::` itself.
    let is_method = |name: &str| {
        (0..name.len()).any(|end| {
            name.is_char_boundary(end)
                && name[end..].starts_with("::")
                && class_names.contains(&name[..end])
        })
    };
    let method_statics = caller
        .subroutines
        .iter()
        .filter(|subroutine| is_method(&subroutine.name))
        .flat_map(|subroutine| subroutine.persistent_locals.iter().map(String::as_str));
    let variables = caller
        .classes
        .iter()
        .flat_map(|class| {
            class
                .statics
                .iter()
                .map(|property| property.variable.as_str())
        })
        .chain(method_statics)
        .collect::<HashSet<_>>();
    let mut known_signals = known
        .state_signals
        .iter()
        .map(|signal| signal.name.clone())
        .collect::<HashSet<_>>();
    for signal in caller
        .signals
        .iter()
        .chain(&caller.state_signals)
        .filter(|signal| variables.contains(signal.name()))
    {
        if known_signals.insert(signal.name.clone()) {
            let mut signal = signal.clone();
            if signal.package_variable.is_none()
                && let Some(owner) = package_owner
            {
                signal.package_variable = Some((owner.to_owned(), signal.name().into()));
            }
            known.state_signals.push(signal);
        }
    }

    let mut known_classes = known
        .classes
        .iter()
        .map(|class| class.name.clone())
        .collect::<HashSet<_>>();
    for class in &caller.classes {
        if known_classes.insert(class.name.clone()) {
            known.classes.push(class.clone());
        }
    }
    known
        .subroutine_params
        .extend(caller.subroutine_params.clone());
    known
        .subroutine_shapes
        .extend(caller.subroutine_shapes.clone());
    Arc::make_mut(&mut known.subroutine_directions).extend(
        caller
            .subroutine_directions
            .iter()
            .map(|(name, directions)| (name.clone(), directions.clone())),
    );
    let mut known_subroutines = known
        .subroutines
        .iter()
        .map(|subroutine| subroutine.name.clone())
        .collect::<HashSet<_>>();
    let mut known_locals = known
        .locals
        .iter()
        .map(|local| local.name.clone())
        .collect::<HashSet<_>>();
    let caller_locals = LocalIndex::new(&caller.locals);
    for subroutine in &caller.subroutines {
        if known_subroutines.insert(subroutine.name.clone()) {
            let (subroutine, locals) = handed_over(subroutine, &caller_locals, package_owner);
            known.subroutines.push(subroutine);
            for local in locals {
                if known_locals.insert(local.name.clone()) {
                    known.locals.push(local);
                }
            }
        }
    }
    known
        .function_return_types
        .extend(caller.function_return_types.clone());
}

/// The positions of the variables of a scope, by name.
struct LocalIndex<'a> {
    locals: &'a [Arc<LocalVariable>],
    positions: HashMap<&'a str, Vec<usize>>,
}

impl<'a> LocalIndex<'a> {
    fn new(locals: &'a [Arc<LocalVariable>]) -> Self {
        let mut positions: HashMap<&str, Vec<usize>> = HashMap::default();
        for (position, local) in locals.iter().enumerate() {
            positions
                .entry(local.name.as_str())
                .or_default()
                .push(position);
        }
        Self { locals, positions }
    }

    /// The variables named in `names`, in the order of the scope.
    fn named(&self, names: &HashSet<&str>) -> Vec<&'a Arc<LocalVariable>> {
        let mut positions = names
            .iter()
            .filter_map(|name| self.positions.get(name))
            .flatten()
            .copied()
            .collect::<Vec<_>>();
        positions.sort_unstable();
        positions
            .into_iter()
            .map(|position| &self.locals[position])
            .collect()
    }
}

/// [`hand_over`] as it was written before it told the symbols apart by
/// name sets: a debug build checks that both agree.
#[cfg(debug_assertions)]
fn hand_over_by_scans(
    known: &mut ScopeSymbols,
    caller: &ScopeSymbols,
    package_owner: Option<&str>,
) {
    known
        .class_member_types
        .extend(caller.class_member_types.clone());
    let method_statics = caller
        .subroutines
        .iter()
        .filter(|subroutine| {
            caller.classes.iter().any(|class| {
                subroutine
                    .name
                    .strip_prefix(class.name.as_str())
                    .is_some_and(|method| method.starts_with("::"))
            })
        })
        .flat_map(|subroutine| subroutine.persistent_locals.iter().map(String::as_str));
    let variables = caller
        .classes
        .iter()
        .flat_map(|class| {
            class
                .statics
                .iter()
                .map(|property| property.variable.as_str())
        })
        .chain(method_statics)
        .collect::<HashSet<_>>();
    for signal in caller
        .signals
        .iter()
        .chain(&caller.state_signals)
        .filter(|signal| variables.contains(signal.name()))
    {
        if !known
            .state_signals
            .iter()
            .any(|old| old.name == signal.name)
        {
            let mut signal = signal.clone();
            if signal.package_variable.is_none()
                && let Some(owner) = package_owner
            {
                signal.package_variable = Some((owner.to_owned(), signal.name().into()));
            }
            known.state_signals.push(signal);
        }
    }
    for class in &caller.classes {
        if !known.classes.iter().any(|old| old.name == class.name) {
            known.classes.push(class.clone());
        }
    }
    known
        .subroutine_params
        .extend(caller.subroutine_params.clone());
    known
        .subroutine_shapes
        .extend(caller.subroutine_shapes.clone());
    Arc::make_mut(&mut known.subroutine_directions).extend(
        caller
            .subroutine_directions
            .iter()
            .map(|(name, directions)| (name.clone(), directions.clone())),
    );
    for subroutine in &caller.subroutines {
        if !known
            .subroutines
            .iter()
            .any(|old| old.name == subroutine.name)
        {
            let declared = declared_names(subroutine);
            let declarations = caller
                .locals
                .iter()
                .filter(|local| declared.contains(local.name.as_str()))
                .map(|local| (local.name.as_str(), local))
                .collect::<HashMap<_, _>>();
            let (subroutine, locals) =
                rename_handed_over(subroutine, &declared, &declarations, package_owner);
            known.subroutines.push(subroutine);
            for local in locals {
                if !known.locals.iter().any(|old| old.name == local.name) {
                    known.locals.push(local);
                }
            }
        }
    }
    known
        .function_return_types
        .extend(caller.function_return_types.clone());
}

/// The variables `subroutine` declares: its formals, result and locals.
fn declared_names(subroutine: &Subroutine) -> HashSet<&str> {
    let mut declared: HashSet<&str> = subroutine
        .params
        .iter()
        .flat_map(|param| std::iter::once(&param.name).chain(&param.leaves))
        .chain(&subroutine.return_var)
        .chain(&subroutine.automatic_locals)
        .chain(&subroutine.persistent_locals)
        .map(String::as_str)
        .collect();
    for stmt in &subroutine.body {
        stmt.walk(&mut |stmt| {
            if let crate::procedural::StmtBase::Local { name, .. } = stmt {
                declared.insert(name.as_str());
            }
        });
    }
    declared
}

/// A subroutine of a scope as another scope lowers it, such as a method
/// of a class a package specialization takes, with the variables it
/// declares. A variable its subroutine and declaration name (see
/// `BodyBuilder::declare_owned`, `LocalVariable::owned`) keeps its name.
/// One the counter of the scope's analysis named would read as a variable
/// of the other scope that its own count gave the same name: it is named
/// after the scope and the subroutine instead.
fn handed_over(
    subroutine: &Arc<Subroutine>,
    locals: &LocalIndex<'_>,
    scope: Option<&str>,
) -> (Arc<Subroutine>, Vec<Arc<LocalVariable>>) {
    let declared = declared_names(subroutine);
    let mut declarations = HashMap::default();
    for local in locals.named(&declared) {
        declarations.insert(local.name.as_str(), local);
    }
    rename_handed_over(subroutine, &declared, &declarations, scope)
}

/// [`handed_over`] with the variables it declares, `declared`, and the
/// variables of the scope among them, `declarations`.
fn rename_handed_over(
    subroutine: &Arc<Subroutine>,
    declared: &HashSet<&str>,
    declarations: &HashMap<&str, &Arc<LocalVariable>>,
    scope: Option<&str>,
) -> (Arc<Subroutine>, Vec<Arc<LocalVariable>>) {
    let mut names = HashMap::default();
    for name in declared {
        let local = declarations.get(name);
        // A static variable is one object of the scope, which the scope
        // hands over as one of its variables, by its name (IEEE 1800-2023
        // 6.21).
        if local.is_some_and(|local| local.owned)
            || subroutine
                .persistent_locals
                .iter()
                .any(|local| local == *name)
        {
            continue;
        }
        let source = local.map_or(*name, |local| local.source_name.as_str());
        let key = fxhash::hash64(&(scope, subroutine.name.as_str(), *name));
        names.insert(name.to_string(), format!("{source}%{key:016x}@0"));
    }
    // Most methods already own their local names. Specializations may
    // share those declarations and the entire body, including any nested
    // expressions. A counted name still needs the full scope rewrite.
    let rename = scope::Renamer { names: &names };
    let locals = declarations
        .values()
        .map(|&local| {
            if local.owned {
                return Arc::clone(local);
            }
            Arc::new(LocalVariable {
                name: rename.name(&local.name),
                owned: true,
                ..(**local).clone()
            })
        })
        .collect();
    let subroutine = if names.is_empty() {
        Arc::clone(subroutine)
    } else {
        Arc::new(rename.subroutine((**subroutine).clone()))
    };
    (subroutine, locals)
}

pub(in crate::ast) fn is_foreign(
    tree: &AnalysisContext<'_>,
    session: &Session,
    generic: &str,
) -> bool {
    let Some(owner) = session.foreign.templates.get(generic) else {
        return false;
    };
    let current = match tree.root_unit() {
        Ok(unit) if unit.kind == celox_sv_syntax::UnitKind::Package => {
            Some(instances::normalize_identifier(&unit.name.spelling))
        }
        Ok(_) => None,
        Err(_) => Some(packages::unit_owner(tree.compilation_path())),
    };
    current.as_deref() != Some(owner.as_str())
}

/// The entries of `table` with qualified names, `scope::name`.
fn qualified<V: Clone>(table: &HashMap<String, V>) -> HashMap<String, V> {
    table
        .iter()
        .filter(|(name, _)| name.contains("::"))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::procedural::{ParamDirection, StmtBase, SubroutineParamBase};

    #[test]
    fn every_variable_of_a_subroutine_is_named_by_it() {
        // Blocks, loops, `foreach`, locators and the temporaries of calls:
        // whichever analysis lowers a subroutine, of its scope or of a
        // package that takes its class, names its variables the same, and
        // after the subroutine (see `BodyBuilder::declare`).
        let source = "package p;
            class Obj; virtual function int code(int x); return x; endfunction endclass
            function automatic int twice(int x); return 2 * x; endfunction
            function automatic int total(int n);
                int sum;
                int q[$];
                for (int i = 0; i < n; i++) begin int t; t = twice(i); q.push_back(t); end
                foreach (q[k]) sum += q[k];
                begin int found[$]; found = q.find with (item > 2); sum += found.size(); end
                return sum;
            endfunction
            class Registry #(type T = Obj);
                static int registered = register();
                static function int register(); T t = new; return t.code(total(3)); endfunction
            endclass
        endpackage
        import p::*;
        class Item extends Obj;
            virtual function int code(int x);
                int v;
                for (int j = 0; j < x; j++) begin int w; w = twice(j); v += w; end
                return v;
            endfunction
        endclass
        module Top(output int o);
            typedef Registry#(Item) R;
            // The module calls what the specialization's initializer calls.
            initial begin Item it; it = new; o = R::registered + it.code(2) + total(2); end
        endmodule";
        let ir = crate::analyze_source(source, std::path::Path::new("names.sv"))
            .expect("the source analyzes");
        let mut checked = 0;
        for module in ir.modules() {
            let owned = module
                .locals()
                .iter()
                .map(|local| (local.name.as_str(), local.owned))
                .collect::<HashMap<_, _>>();
            for subroutine in module.subroutines() {
                let mut declared: Vec<String> = subroutine
                    .params
                    .iter()
                    .map(|param| param.name.clone())
                    .chain(subroutine.return_var.clone())
                    .collect();
                for stmt in &subroutine.body {
                    stmt.walk(&mut |stmt| {
                        if let StmtBase::Local { name, .. } = stmt {
                            declared.push(name.clone());
                        }
                    });
                }
                for name in declared {
                    assert_eq!(
                        owned.get(name.as_str()),
                        Some(&true),
                        "`{name}` of `{}`",
                        subroutine.name
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 10, "{checked}");
    }

    #[test]
    fn handed_over_variables_never_take_a_counted_name_of_the_receiver() {
        // `$unit`'s count named the method's locals `v@8` and, escaped,
        // `\v%foo@8`; the package that takes the method may have named
        // locals of its own so too. The method's must not become those,
        // whatever their spelling holds.
        let logic =
            crate::ir::Type::from_ast(Type::new(TypeKind::Logic), &HashMap::default(), &mut |_| {
                (None, None)
            });
        let local = |name: &str, source: &str, owned: bool| LocalVariable {
            name: name.into(),
            source_name: source.into(),
            r#type: logic.clone(),
            owned,
        };
        let this = "this%0123456789abcdef@5";
        let assign = |lhs: &str, rhs: &str| StmtBase::Assign {
            lhs: LValue::Ident(lhs.into()),
            rhs: Expr::Ident(rhs.into()),
            nonblocking: false,
        };
        let declare = |name: &str| StmtBase::Local {
            name: name.into(),
            init: None,
        };
        let subroutine = Subroutine {
            name: "$unit::Item::code".into(),
            is_task: false,
            automatic: true,
            automatic_locals: Vec::new(),
            // A static local, a variable of the scope now, not a local.
            result_leaves: Vec::new(),
            persistent_locals: vec!["s%fedcba9876543210@3".into()],
            return_type: None,
            params: vec![SubroutineParamBase {
                name: this.into(),
                source_name: "this".into(),
                direction: ParamDirection::Input,
                r#type: logic.clone(),
                default: None,
                leaves: Vec::new(),
            }],
            return_var: None,
            body: vec![
                declare("v@8"),
                declare("\\v%foo@8"),
                assign("v@8", "w@9"),
                assign("\\v%foo@8", "v@8"),
                assign("s%fedcba9876543210@3", "v@8"),
            ],
            sensitivity_body: Vec::new(),
            class_member: true,
        };
        let locals = [
            local("v@8", "v", false),
            local("\\v%foo@8", "\\v%foo", false),
            local(this, "this", true),
            local("w@9", "w", false),
        ];
        let subroutine = Arc::new(subroutine);
        let (handed, locals) = handed_over(
            &subroutine,
            &LocalIndex::new(&locals.map(Arc::new)),
            Some("$unit"),
        );
        assert!(!Arc::ptr_eq(&handed, &subroutine));
        let (again, shared) = handed_over(&handed, &LocalIndex::new(&locals), Some("other"));
        assert!(Arc::ptr_eq(&handed, &again));
        assert_eq!(shared.len(), locals.len());
        assert!(
            shared
                .iter()
                .all(|v| locals.iter().any(|l| Arc::ptr_eq(v, l)))
        );
        let declared = |index: usize| match &handed.body[index] {
            StmtBase::Local { name, .. } => name.clone(),
            other => panic!("{other:?}"),
        };
        let (v, escaped) = (declared(0), declared(1));
        assert!(v.starts_with("v%") && v != "v@8", "{v}");
        assert!(
            escaped.starts_with("\\v%foo%") && escaped != "\\v%foo@8",
            "{escaped}"
        );
        // Not a variable of the method: the name it reads stays.
        assert_eq!(handed.body[2], assign(&v, "w@9"));
        assert_eq!(handed.body[3], assign(&escaped, &v));
        // The static keeps its name, which the scope hands over.
        assert_eq!(handed.body[4], assign("s%fedcba9876543210@3", &v));
        assert_eq!(handed.persistent_locals, ["s%fedcba9876543210@3"]);
        // The formal named by its method keeps its name.
        assert_eq!(handed.params[0].name, this);
        // The declarations go with it, named by it now; `w@9`, which it
        // does not declare, does not.
        let mut names = locals
            .iter()
            .map(|local| (local.name.clone(), local.owned))
            .collect::<Vec<_>>();
        names.sort();
        let mut expected = vec![(this.to_string(), true), (v, true), (escaped, true)];
        expected.sort();
        assert_eq!(names, expected);
    }
}
