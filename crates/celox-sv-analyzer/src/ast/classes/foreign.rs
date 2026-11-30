//! Package class templates instantiated by scopes that use the package.
use super::*;
use crate::ast::scope::ScopeSymbols;
use specializations::BoundArguments;

#[derive(Debug)]
struct Owner {
    tree: Arc<SyntaxTree>,
    imports: ScopeSymbols,
    timescales: Arc<timescales::Timescales>,
}

#[derive(Clone, Debug)]
struct Request {
    generic: String,
    arguments: BoundArguments,
    name: Option<String>,
    /// Whether an analysis of the package has been made for the request.
    built: bool,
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
    /// What each scope of a round of package analyses would hand over to
    /// the specializations when it finishes, by scope, in the order the
    /// scopes were first analyzed (see `keep_finish`).
    kept: Vec<(Option<String>, Kept)>,
    /// Of each package that declares class templates, what its last
    /// analysis made of its classes (see [`record_facts`]).
    facts: HashMap<String, Arc<OwnerFacts>>,
    /// Of each package, the declarations of the specializations of its
    /// class templates made at once for the scopes that asked for them (see
    /// [`declare`]), until a full analysis of the package makes them.
    declared: HashMap<String, Arc<ScopeSymbols>>,
    /// The specializations [`declare`] made that the debug cross-check has
    /// compared with those an analysis of the package makes.
    #[cfg(debug_assertions)]
    checked: HashSet<String>,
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
    /// The constants and types of the package.
    const_env: ConstEnv,
    type_aliases: TypeAliases,
}

impl std::fmt::Debug for OwnerFacts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OwnerFacts")
            .field("classes", &self.classes.len())
            .field("class_specializations", &self.class_specializations.len())
            .finish_non_exhaustive()
    }
}

/// What a scope hands over to the specializations when it finishes (see
/// `finish`): the declarations it exports and its symbols.
#[derive(Clone, Debug)]
struct Kept {
    declarations: HashMap<String, Arc<DeclarationScope>>,
    symbols: Arc<ScopeSymbols>,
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
    /// Forget what the last analysis of package `name` lowered for its
    /// classes: a request of it waited, which left what names the
    /// specialization unbound in what it lowered.
    pub fn forget_lowered(&mut self, name: &str) {
        self.lowered.remove(name);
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
                tree: Arc::new(tree.clone()),
                imports: imports.clone(),
                timescales,
            }),
        );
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
            enclosing_unit(native, class.tokens).map(|unit| unit.tokens) == scope
                && format!(
                    "{}::{}",
                    owner_name,
                    instances::normalize_identifier(&class.name.spelling)
                ) == generic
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
                if requests.len() >= 1024 {
                    return Err(unsupported("more than 1024 foreign class specializations"));
                }
                requests.push(Request {
                    generic: generic.into(),
                    arguments,
                    name: None,
                    built: false,
                });
                registry.complete.remove(&owner_name);
                requests.len() - 1
            }
        }
    };
    let request = &session.foreign.requests[&owner_name][index];
    // The declarations of the specialization are made at once, as the
    // package makes those of its own (see `declare`).
    if request.name.is_none() && !request.built {
        declare(session, &owner_name, index)?;
    }
    let request = &session.foreign.requests[&owner_name][index];
    if request.name.is_none() {
        // Those `declare` cannot make wait for an analysis of the package:
        // a scope analysis that makes the requests when it ends analyzes
        // the package once for all those it makes (see `build_requested`);
        // until then the specialization has no name.
        if session.foreign_requests_wait && !request.built {
            session.foreign_waited = true;
            return Ok(None);
        }
        build(session, &owner_name, None)?;
    }
    Ok(session.foreign.requests[&owner_name][index].name.clone())
}

/// Analyzes each package that scopes asked for specializations no
/// analysis of it has made yet, once for all of them, as [`request`] would
/// for each. Returns whether there was one, and the scope that asked is to
/// be analyzed again.
pub(in crate::ast) fn build_requested(session: &mut Session) -> bool {
    let registry = &session.foreign;
    let mut names = registry
        .requests
        .iter()
        .filter(|(name, requests)| {
            !registry.active.contains(*name) && requests.iter().any(|request| !request.built)
        })
        .map(|(name, _)| name.clone())
        .collect::<Vec<_>>();
    names.sort();
    for name in &names {
        if build(session, name, None).is_err() {
            // The request makes the error where the scope asks for the
            // specialization again, as it would have without waiting.
            let registry = &mut session.foreign;
            for request in registry.requests.get_mut(name).into_iter().flatten() {
                request.built = true;
            }
            registry.revision += 1;
        }
    }
    !names.is_empty()
}

/// Record what the analysis of package `name` made of its classes, which
/// the specializations of its class templates are made from (see
/// [`declare`]), unless the analysis is one of those that make them.
pub(in crate::ast) fn record_facts(session: &mut Session, name: &str, symbols: &ScopeSymbols) {
    if !session.foreign.owns(name) || !session.foreign_arguments.is_empty() {
        return;
    }
    let facts = OwnerFacts {
        classes: session.classes.clone(),
        class_declaration_scopes: session.class_declaration_scopes.clone(),
        class_scope_recordings: session.class_scope_recordings,
        class_specializations: session.class_specializations.clone(),
        const_env: symbols.const_env.clone(),
        type_aliases: symbols.type_aliases.clone(),
    };
    session.foreign.facts.insert(name.into(), Arc::new(facts));
}

/// The context of package `owner`, which its class templates are declared
/// in and their specializations made in.
fn owner_context<'a>(owner: &'a Owner, name: &str) -> Converted<AnalysisContext<'a>> {
    Ok(AnalysisContext {
        syntax_tree: &owner.tree,
        parameter_overrides: Cow::Owned(HashMap::default()),
        imported: Arc::new(owner.imports.clone()),
        functions: const_functions::ConstantFunctions::default(),
        root_subroutines: false,
        active_interfaces: Arc::default(),
        // Inside the package, `p::x` names its own item `x`.
        package: Some(name.into()),
        timescale: timescales::for_tree(owner.timescales.clone(), &owner.tree)?,
        interface_instance: None,
        instance_scope: None,
        declared_values: false,
        generate_scope: None,
    })
}

/// Make the declarations of request `index` of package `owner_name` at once,
/// as the package makes a specialization of a class template it declares
/// itself (IEEE 1800-2023 8.25): the specialization's class, its member
/// types, the signatures of its methods and its static properties, and
/// those of the specializations it is made of. The scope that asks for it
/// sees the class at once, and the rest in its next pass. Without what an
/// analysis of the package made of its classes, or if the declarations
/// cannot be made so, the request waits for an analysis of the package, as
/// before.
fn declare(session: &mut Session, owner_name: &str, index: usize) -> Converted<()> {
    let Some(facts) = session.foreign.facts.get(owner_name).cloned() else {
        return Ok(());
    };
    let owner = session.foreign.owners[owner_name].clone();
    let request = session.foreign.requests[owner_name][index].clone();
    let context = owner_context(&owner, owner_name)?;
    let mut scope = Session {
        classes: facts.classes.clone(),
        class_declaration_scopes: facts.class_declaration_scopes.clone(),
        class_scope_recordings: facts.class_scope_recordings,
        class_specializations: facts.class_specializations.clone(),
        foreign: std::mem::take(&mut session.foreign),
        types: std::mem::take(&mut session.types),
        virtual_interfaces: session.virtual_interfaces.clone(),
        ..Session::default()
    };
    let declared = declarations_of(&context, &mut scope, owner_name, &request, &facts);
    session.foreign = std::mem::take(&mut scope.foreign);
    session.types = std::mem::take(&mut scope.types);
    let Ok((name, made, symbols, declarations)) = declared else {
        return Ok(());
    };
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
    let request = &mut registry.requests.get_mut(owner_name).expect("the request")[index];
    request.name = Some(name);
    request.built = true;
    registry.revision += 1;
    Ok(())
}

/// What [`declare`] makes in `scope`, the session of package `owner`, for
/// `request`: the name of the specialization, the specializations made,
/// those after the first `before` of the session, and their symbols and
/// declarations.
#[allow(clippy::type_complexity)]
fn declarations_of(
    tree: &AnalysisContext<'_>,
    scope: &mut Session,
    owner: &str,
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
    // The specializations of the package's own classes: making one may
    // record a class of the scope that asked, as one of its arguments.
    // Binding the signatures of their methods may make more, such as the
    // specialization a formal's type names, until none is new.
    let own = format!("{owner}::");
    let mut made: Vec<(String, Arc<specializations::Specialization>)> = Vec::new();
    let mut seen = facts.class_specializations.len();
    let mut symbols = ScopeSymbols::default();
    let mut directions = lifetimes::Directions::default();
    loop {
        let new: Vec<_> = scope.class_specializations
            [seen.min(scope.class_specializations.len())..]
            .iter()
            .filter(|(_, specialization)| specialization.generic.starts_with(&own))
            .cloned()
            .collect();
        seen = scope.class_specializations.len();
        if new.is_empty() {
            break;
        }
        let names: Vec<String> = new.iter().map(|(name, _)| name.clone()).collect();
        for class in &names {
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
                signal.package_variable = Some((owner.to_owned(), property.variable.clone()));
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
        let set: HashSet<String> = names.iter().cloned().collect();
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
                tree, scope, &names,
            )?);
        made.extend(new);
    }
    symbols.subroutine_directions = Arc::new(directions);
    let names: Vec<String> = made.iter().map(|(name, _)| name.clone()).collect();
    let declarations =
        specializations::export_declarations_of(scope, &symbols.class_member_types, &names);
    Ok((name, made, symbols, declarations))
}

fn build(session: &mut Session, name: &str, caller: Option<&ScopeSymbols>) -> Converted<()> {
    if session.foreign.active.len() >= 16 {
        return Err(unsupported("foreign class scopes nested more than 16 deep"));
    }
    if !session.foreign.active.insert(name.into()) {
        return Ok(());
    }
    let result = build_inner(session, name, caller);
    session.foreign.active.remove(name);
    result
}

/// Analyzes package `name` for the specializations requested of its class
/// templates, in a session of its own that takes over the registry, the
/// types and the call sites of `session` and gives them back.
fn build_inner(session: &mut Session, name: &str, caller: Option<&ScopeSymbols>) -> Converted<()> {
    let owner = session.foreign.owners[name].clone();
    let requests = &session.foreign.requests[name];
    let mut scope = Session {
        foreign_arguments: requests
            .iter()
            .map(|r| (r.generic.clone(), r.arguments.clone()))
            .collect(),
        foreign: std::mem::take(&mut session.foreign),
        types: std::mem::take(&mut session.types),
        body_facts: std::mem::take(&mut session.body_facts),
        published: std::mem::take(&mut session.published),
        virtual_interfaces: session.virtual_interfaces.clone(),
        virtual_interface_calls: session.virtual_interface_calls.clone(),
        next_call_site: session.next_call_site,
        ..Session::default()
    };
    let result = specialize(&mut scope, &owner, name, caller);
    session.foreign = scope.foreign;
    session.types = scope.types;
    session.body_facts = std::mem::take(&mut scope.body_facts);
    session.published = std::mem::take(&mut scope.published);
    session.next_call_site = scope.next_call_site;
    session.virtual_interfaces = scope.virtual_interfaces.take();
    let mut symbols = result?;
    let table = &mut session.types;
    let registry = &mut session.foreign;
    for request in registry.requests.get_mut(name).unwrap() {
        request.built = true;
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
    registry.declarations.extend(symbols.declarations.drain());
    registry
        .prepared
        .insert(name.into(), Arc::new(symbols.symbols));
    if caller.is_some() {
        registry.declared.remove(name);
        registry.complete.insert(name.into());
        if let Some(module) = symbols.state_module {
            registry.states.insert(name.into(), Arc::new(module));
        }
    }
    registry.revision += 1;
    Ok(())
}

/// What analyzing a package for its specializations made.
struct Specialized {
    symbols: ScopeSymbols,
    declarations: HashMap<String, Arc<DeclarationScope>>,
    state_module: Option<crate::ir::Module>,
}

fn specialize(
    session: &mut Session,
    owner: &Owner,
    name: &str,
    caller: Option<&ScopeSymbols>,
) -> Converted<Specialized> {
    let context = AnalysisContext {
        syntax_tree: &owner.tree,
        parameter_overrides: Cow::Owned(HashMap::default()),
        imported: Arc::default(),
        functions: const_functions::ConstantFunctions::default(),
        root_subroutines: false,
        active_interfaces: Arc::default(),
        // Inside the package, `p::x` names its own item `x`.
        package: Some(name.into()),
        timescale: timescales::for_tree(owner.timescales.clone(), &owner.tree)?,
        interface_instance: None,
        instance_scope: None,
        declared_values: false,
        generate_scope: None,
    };

    let mut imports = owner.imports.clone();
    if let Some(caller) = caller {
        // Preserve the owner's existing bindings when caller metadata also
        // contains imported classes or routines from that package.
        imports.extend(&caller_view(caller, name));
    } else {
        imports.declarations_only = true;
    }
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
    let imports = Arc::unwrap_or_clone(imports);
    // The classes whose specializations may extend a class of the scopes
    // that ask for them, when nothing else hides a name the package
    // qualifies with its own.
    let open = match session.foreign.open.get(name) {
        Some(open) => open.clone(),
        None => {
            let open = packages::self_qualified_names_are_plain(name, &context, |package| {
                owner.imports.package_scopes.contains(package)
            })?;
            session.foreign.open.insert(name.into(), open.clone());
            open
        }
    };
    let mut package = packages::analyze_package_with_symbols(
        name,
        &context,
        session,
        imports.clone(),
        HashMap::default(),
        None,
    )?;
    if !open.is_some_and(|open| inherits_within(name, &package.symbols.classes, &open)) {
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
            .filter(|property| property.owner.starts_with(&format!("{name}::")))
            .map(|property| property.variable.clone())
            .collect();
        let own_items = package.symbols.clone().without(&statics);
        package = packages::analyze_package_with_symbols(
            name,
            &context,
            session,
            imports,
            HashMap::default(),
            Some(&own_items),
        )?;
    }
    if let Some(error) = session.foreign_error.take() {
        return Err(error);
    }
    let mut symbols = package.symbols;
    symbols.aliases.clear();
    symbols.declarations_only = false;
    if let Some(caller) = caller {
        with_caller_locals(&mut symbols, caller, name);
    }
    let declarations =
        specializations::export_declarations(&context, session, &symbols.class_member_types);
    Ok(Specialized {
        symbols,
        declarations,
        state_module: package.state_module.filter(|_| caller.is_some()),
    })
}

/// The symbols of `caller`, handed over by the scopes that asked for
/// specializations (see `hand_over`), that a scope sees besides its own:
/// the classes and their member types, the constants bound to their
/// members, the variables of other packages than `name`, and the
/// qualified routines with the variables they declare.
fn caller_view(caller: &ScopeSymbols, name: &str) -> ScopeSymbols {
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
                !signal.name().starts_with(&format!("{name}::"))
                    && signal
                        .package_variable
                        .as_ref()
                        .is_none_or(|(owner, _)| owner != name)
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

/// Add to the `symbols` of package `name`'s specializations the variables
/// of the subroutines of other scopes among them, which `caller` handed over
/// with them (see [`hand_over`]): a scope that takes these subroutines from
/// the specializations (see [`Registry::extend`]) declares their formals and
/// locals as variables of its own, as it does those of the package's.
fn with_caller_locals(symbols: &mut ScopeSymbols, caller: &ScopeSymbols, name: &str) {
    let own = format!("{name}::");
    let declared = symbols
        .subroutines
        .iter()
        .filter(|subroutine| !subroutine.name.starts_with(&own))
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
        .map(|local| Arc::new(local.clone()))
        .collect::<Vec<_>>();
    symbols.locals.extend(missing);
}

/// Whether each of `classes` that specializes one of the classes `open` of
/// package `name` inherits from classes of the package alone, whose members
/// its syntax tells: through the class it extends, and for an interface
/// class through those it extends (IEEE 1800-2023 8.26.3).
fn inherits_within(name: &str, classes: &[Arc<Class>], open: &HashSet<String>) -> bool {
    if open.is_empty() {
        return true;
    }
    let prefix = format!("{name}::");
    let by_name = classes
        .iter()
        .map(|class| (class.name.as_str(), &**class))
        .collect::<HashMap<_, _>>();
    // The name of a specialization is that of its class with its
    // arguments after it; the name itself may hold any text.
    let specializes = |class: &Class| {
        class.name.strip_prefix(&prefix).is_some_and(|generic| {
            open.iter().any(|open| {
                generic
                    .strip_prefix(open.as_str())
                    .is_some_and(|arguments| arguments.is_empty() || arguments.starts_with("#("))
            })
        })
    };
    let mut seen = HashSet::default();
    let mut pending = classes
        .iter()
        .map(|class| &**class)
        .filter(|class| specializes(class))
        .collect::<Vec<_>>();
    while let Some(class) = pending.pop() {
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
                Some(parent) if parent.name.starts_with(&prefix) => pending.push(parent),
                _ => return false,
            }
        }
    }
    true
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
    let declarations =
        specializations::export_declarations(tree, session, &caller.class_member_types);
    let package_owner = package_owner(tree);
    record(session, declarations, caller, package_owner.as_deref());
    complete(session)
}

/// Keep what scope `tree`, analyzed in a round of package analyses, would
/// hand over when it finishes, in place of what an earlier round kept of
/// it: [`finish_kept`] hands it over once the rounds end.
pub(in crate::ast) fn keep_finish(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    caller: &ScopeSymbols,
) {
    let declarations =
        specializations::export_declarations(tree, session, &caller.class_member_types);
    let owner = package_owner(tree);
    let kept = Kept {
        declarations,
        symbols: Arc::new(caller.clone()),
    };
    let registry = &mut session.foreign;
    match registry.kept.iter_mut().find(|(known, _)| *known == owner) {
        Some((_, known)) => *known = kept,
        None => registry.kept.push((owner, kept)),
    }
}

/// Hand over what the scopes of the rounds of package analyses kept, in
/// the order they were analyzed, and make the specializations still to be
/// made, once for all of them (see [`keep_finish`]).
pub(in crate::ast) fn finish_kept(session: &mut Session) -> Converted<()> {
    for (owner, kept) in std::mem::take(&mut session.foreign.kept) {
        record(session, kept.declarations, &kept.symbols, owner.as_deref());
    }
    complete(session)
}

/// Record the declarations scope `package_owner` (none for a scope other
/// than a package) exports, and hand its symbols `caller` over.
fn record(
    session: &mut Session,
    declarations: HashMap<String, Arc<DeclarationScope>>,
    caller: &ScopeSymbols,
    package_owner: Option<&str>,
) {
    session.foreign.declarations.extend(declarations);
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
    #[cfg(debug_assertions)]
    check_declared(session);
    let registry = &session.foreign;
    let caller = Arc::clone(&registry.argument_symbols);
    let names = registry
        .requests
        .keys()
        .filter(|name| !registry.complete.contains(*name) && !registry.active.contains(*name))
        .cloned()
        .collect::<Vec<_>>();
    for name in names {
        build(session, &name, Some(&*caller))?;
    }
    Ok(())
}

/// Compare the declarations of each specialization [`declare`] made with
/// those an analysis of its package for its specializations makes, as the
/// requests waited for before, in a copy of the session state that analysis
/// changes. The class, its member types, constant types, the signatures of
/// its methods (formal names, shapes, directions and return types, the
/// built-in methods and dispatchers among them), its static properties and
/// its declarations must be equal.
#[cfg(debug_assertions)]
fn check_declared(session: &mut Session) {
    let mut owners: Vec<String> = session.foreign.declared.keys().cloned().collect();
    owners.sort();
    for owner in owners {
        let declared = session.foreign.declared[&owner].clone();
        let names: Vec<String> = declared
            .classes
            .iter()
            .map(|class| class.name.clone())
            .filter(|name| !session.foreign.checked.contains(name))
            .collect();
        if names.is_empty() {
            continue;
        }
        let saved = (
            session.foreign.clone(),
            session.types.clone(),
            std::mem::take(&mut session.body_facts),
            std::mem::take(&mut session.published),
            session.next_call_site,
            session.virtual_interfaces.clone(),
        );
        let built = build(session, &owner, None);
        let analyzed = session.foreign.prepared.get(&owner).cloned();
        let analyzed_declarations: Vec<Option<Arc<DeclarationScope>>> = names
            .iter()
            .map(|name| session.foreign.declarations.get(name).cloned())
            .collect();
        let made_declarations: Vec<Option<Arc<DeclarationScope>>> = names
            .iter()
            .map(|name| saved.0.declarations.get(name).cloned())
            .collect();
        (
            session.foreign,
            session.types,
            session.body_facts,
            session.published,
            session.next_call_site,
            session.virtual_interfaces,
        ) = saved;
        if let Err(error) = built {
            panic!("the analysis of `{owner}` for its specializations fails: {error}");
        }
        let analyzed = analyzed.unwrap_or_else(|| panic!("the analysis of `{owner}` has symbols"));
        for ((name, made), analyzed_declaration) in names
            .iter()
            .zip(made_declarations)
            .zip(analyzed_declarations)
        {
            if let Some(what) = declared_difference(name, &declared, &analyzed).or_else(|| {
                declaration_difference(made.as_deref(), analyzed_declaration.as_deref())
            }) {
                panic!(
                    "the declarations of `{name}` made at once differ from those an analysis of \
                     `{owner}` makes: {what}"
                );
            }
            session.foreign.checked.insert(name.clone());
        }
    }
}

/// The first difference between the symbols of specialization `name` in
/// `made` and in `analyzed`.
#[cfg(debug_assertions)]
fn declared_difference(name: &str, made: &ScopeSymbols, analyzed: &ScopeSymbols) -> Option<String> {
    let prefix = format!("{name}::");
    let of = |key: &str| key.starts_with(&prefix);
    fn entries<V: Clone>(
        table: &HashMap<String, V>,
        of: &dyn Fn(&str) -> bool,
    ) -> HashMap<String, V> {
        table
            .iter()
            .filter(|(key, _)| of(key))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }
    let class = |symbols: &ScopeSymbols| {
        symbols
            .classes
            .iter()
            .find(|class| class.name == name)
            .cloned()
    };
    if class(made) != class(analyzed) {
        let (made, analyzed) = (
            format!("{:?}", class(made)),
            format!("{:?}", class(analyzed)),
        );
        let at = made
            .bytes()
            .zip(analyzed.bytes())
            .position(|(a, b)| a != b)
            .unwrap_or(made.len().min(analyzed.len()));
        let window = |text: &str| {
            text.get(at.saturating_sub(300)..(at + 300).min(text.len()))
                .unwrap_or("")
                .to_owned()
        };
        return Some(format!(
            "class: made …{}… analyzed …{}…",
            window(&made),
            window(&analyzed)
        ));
    }
    let checks: [(&str, bool); 7] = [
        (
            "member types",
            made.class_member_types.get(name) != analyzed.class_member_types.get(name),
        ),
        (
            "constant types",
            entries(&made.constant_types, &of) != entries(&analyzed.constant_types, &of),
        ),
        (
            "formal names",
            entries(&made.subroutine_params, &of) != entries(&analyzed.subroutine_params, &of),
        ),
        (
            "formal shapes",
            entries(&made.subroutine_shapes, &of) != entries(&analyzed.subroutine_shapes, &of),
        ),
        (
            "formal directions",
            entries(&made.subroutine_directions, &of)
                != entries(&analyzed.subroutine_directions, &of),
        ),
        (
            "return types",
            entries(&made.function_return_types, &of)
                != entries(&analyzed.function_return_types, &of),
        ),
        ("static properties", {
            let statics = |symbols: &ScopeSymbols| {
                let mut statics: Vec<String> = symbols
                    .state_signals
                    .iter()
                    .filter(|signal| of(signal.name()))
                    .map(|signal| format!("{signal:?}"))
                    .collect();
                statics.sort();
                statics
            };
            statics(made) != statics(analyzed)
        }),
    ];
    checks
        .iter()
        .find(|(_, differs)| *differs)
        .map(|(what, _)| {
            let keys = |symbols: &ScopeSymbols| {
                let mut keys: Vec<&String> = match *what {
                    "formal names" => symbols
                        .subroutine_params
                        .keys()
                        .filter(|key| of(key))
                        .collect(),
                    "return types" => symbols
                        .function_return_types
                        .keys()
                        .filter(|key| of(key))
                        .collect(),
                    "formal directions" => symbols
                        .subroutine_directions
                        .keys()
                        .filter(|key| of(key))
                        .collect(),
                    "formal shapes" => symbols
                        .subroutine_shapes
                        .keys()
                        .filter(|key| of(key))
                        .collect(),
                    "constant types" => symbols
                        .constant_types
                        .keys()
                        .filter(|key| of(key))
                        .collect(),
                    _ => Vec::new(),
                };
                keys.sort();
                keys.into_iter().cloned().collect::<Vec<_>>()
            };
            format!(
                "{what}: made {:?}, analyzed {:?}",
                keys(made),
                keys(analyzed)
            )
        })
}

/// The first difference between the declarations `made` and `analyzed` of
/// a specialization.
#[cfg(debug_assertions)]
fn declaration_difference(
    made: Option<&DeclarationScope>,
    analyzed: Option<&DeclarationScope>,
) -> Option<String> {
    match (made, analyzed) {
        (None, None) => None,
        (Some(made), Some(analyzed)) => {
            if made.env != analyzed.env {
                Some(format!(
                    "declared constants: made {:?}, analyzed {:?}",
                    made.env, analyzed.env
                ))
            } else if made.types != analyzed.types {
                let mut keys: Vec<&String> =
                    made.types.keys().chain(analyzed.types.keys()).collect();
                keys.sort();
                keys.dedup();
                let differing: Vec<String> = keys
                    .into_iter()
                    .filter(|key| made.types.get(*key) != analyzed.types.get(*key))
                    .map(|key| {
                        format!(
                            "{key}: made {:?}, analyzed {:?}",
                            made.types
                                .get(key)
                                .map(|ty| format!("{ty:?}").chars().take(300).collect::<String>()),
                            analyzed
                                .types
                                .get(key)
                                .map(|ty| format!("{ty:?}").chars().take(300).collect::<String>())
                        )
                    })
                    .collect();
                Some(format!("declared types: {differing:?}"))
            } else if made.literals != analyzed.literals {
                Some("parameter values".into())
            } else if made.constant_types != analyzed.constant_types {
                Some("declared constant types".into())
            } else if made.nonconstant_members != analyzed.nonconstant_members {
                Some("nonconstant members".into())
            } else {
                None
            }
        }
        (made, analyzed) => Some(format!(
            "declarations: made {}, analyzed {}",
            made.is_some(),
            analyzed.is_some()
        )),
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
            known.subroutines.push(Arc::new(subroutine));
            for local in locals {
                if known_locals.insert(local.name.clone()) {
                    known.locals.push(Arc::new(local));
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
    fn named(&self, names: &HashSet<&str>) -> Vec<&'a LocalVariable> {
        let mut positions = names
            .iter()
            .filter_map(|name| self.positions.get(name))
            .flatten()
            .copied()
            .collect::<Vec<_>>();
        positions.sort_unstable();
        positions
            .into_iter()
            .map(|position| &*self.locals[position])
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
                .map(|local| (local.name.as_str(), &**local))
                .collect::<HashMap<_, _>>();
            let (subroutine, locals) =
                rename_handed_over(subroutine, &declared, &declarations, package_owner);
            known.subroutines.push(Arc::new(subroutine));
            for local in locals {
                if !known.locals.iter().any(|old| old.name == local.name) {
                    known.locals.push(Arc::new(local));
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
    subroutine: &Subroutine,
    locals: &LocalIndex<'_>,
    scope: Option<&str>,
) -> (Subroutine, Vec<LocalVariable>) {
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
    subroutine: &Subroutine,
    declared: &HashSet<&str>,
    declarations: &HashMap<&str, &LocalVariable>,
    scope: Option<&str>,
) -> (Subroutine, Vec<LocalVariable>) {
    let mut names = HashMap::default();
    for name in declared {
        let local = declarations.get(name);
        // A static variable is one object of the scope, which the scope
        // hands over as one of its variables, by its name (IEEE 1800-2023
        // 6.21).
        if local.is_some_and(|local| local.owned)
            || subroutine.persistent_locals.contains(&name.to_string())
        {
            continue;
        }
        let source = local.map_or(*name, |local| local.source_name.as_str());
        let key = fxhash::hash64(&(scope, subroutine.name.as_str(), *name));
        names.insert(name.to_string(), format!("{source}%{key:016x}@0"));
    }
    let rename = scope::Renamer { names: &names };
    let locals = declarations
        .values()
        .map(|local| LocalVariable {
            name: rename.name(&local.name),
            owned: true,
            ..(*local).clone()
        })
        .collect();
    (rename.subroutine(subroutine.clone()), locals)
}

pub(in crate::ast) fn is_foreign(
    tree: &AnalysisContext<'_>,
    session: &Session,
    generic: &str,
) -> bool {
    let Some(owner) = session.foreign.templates.get(generic) else {
        return false;
    };
    tree.root_unit()
        .ok()
        .map(|unit| instances::normalize_identifier(&unit.name.spelling))
        .as_deref()
        != Some(owner.as_str())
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
        let (handed, locals) = handed_over(
            &subroutine,
            &LocalIndex::new(&locals.map(Arc::new)),
            Some("$unit"),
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
