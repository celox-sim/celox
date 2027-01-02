//! Parameterized classes (IEEE 1800-2023 8.25).
//!
//! Each unique set of parameter values and types of a parameterized class is
//! a specialization: a class of its own, named by the class and the set,
//! such as `C#(N=4,T=bit)`. A specialization keeps the constants and types
//! its declarations see: the parameters, and the scope `C::`, which inside
//! the class refers to the specialization being declared, while the type
//! `C` is the default specialization there too. A class without parameters
//! is its own only specialization.

use crate::ast::Session;
use std::sync::Arc;

use super::*;
use celox_sv_syntax::{Argument, ExprKind, ParameterKind};

/// The parameters of one specialization of a class.
#[derive(Debug)]
pub(in crate::ast) struct Specialization {
    /// The name of the class declaration.
    pub generic: String,
    /// The specialization whose body first requested this one during discovery.
    discovered_from: Option<Arc<Specialization>>,
    /// The values of the value parameters, with their markers.
    pub env: ConstEnv,
    /// The constants the value parameters hide without a value of their
    /// own, as a string or four-state value does.
    pub hidden: Vec<String>,
    /// The constants and types the class declares itself, which a class
    /// extending it inherits without the scope around the declaration.
    pub declared_env: HashMap<String, Option<i128>>,
    pub declared_aliases: TypeAliases,
    pub constant_types: HashMap<String, semantic_types::ConstantType>,
    /// Properties and methods also hide inherited constants.
    pub nonconstant_members: HashSet<String>,
    /// The literals that replace the value parameters.
    pub literals: HashMap<String, Expr>,
    /// The type parameters and typedefs, and the class name itself.
    pub aliases: TypeAliases,
    /// The class the specialization extends, or the interface classes an
    /// interface class extends, whose parameters and typedefs it inherits
    /// (IEEE 1800-2023 8.13, 8.26.3).
    pub bases: Vec<String>,
    /// The parameters of the port list, for `$typename`.
    pub arguments: Vec<type_names::ClassArgument>,
    /// The types visible in the class body, which its property types name.
    pub type_declarations: Arc<types::TypeDeclarations>,
}

impl Specialization {
    /// Whether the two declarations were discovered while binding the same
    /// class body. Independent root requests can share a batch as well.
    pub(super) fn same_discoverer(&self, other: &Self) -> bool {
        match (&self.discovered_from, &other.discovered_from) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

/// The types that a scope inside the class declared as `own` sees from
/// specialization `specialization` of its lineage: not the name of an
/// inherited class, which outside that class does not refer to its
/// specialization.
fn inherited<'a>(
    own: &'a str,
    specialization: &'a Specialization,
) -> impl Iterator<Item = (&'a String, &'a Type)> + 'a {
    specialization.aliases.iter().filter(move |(key, _)| {
        specialization.generic == own || **key != scope_key(&specialization.generic)
    })
}

/// The specialization `name` and the ones it inherits from, each after
/// those it inherits from.
fn lineage(session: &Session, name: &str) -> Vec<Arc<Specialization>> {
    let mut lineage: Vec<Arc<Specialization>> = Vec::new();
    let mut seen = HashSet::default();
    // A class that extends itself is rejected where it is laid out.
    let mut pending = vec![(name.to_owned(), false)];
    while let Some((name, visited)) = pending.pop() {
        let Some(specialization) = lookup(session, &name) else {
            continue;
        };
        if visited {
            lineage.push(specialization);
            continue;
        }
        if !seen.insert(name.clone()) {
            continue;
        }
        pending.push((name, true));
        pending.extend(
            specialization
                .bases
                .iter()
                .rev()
                .map(|base| (base.clone(), false)),
        );
    }
    lineage
}

/// Bound on specializations made while making another, which a class that
/// extends a specialization of itself would exceed.
const MAX_NESTING: usize = 64;

/// Retain the discovery budget previously available to a recursively
/// generated family. Iterative traversal does not consume Rust stack.
const RECURSIVE_DISCOVERY_BUDGET: usize = 1024;

/// The key under which the scope of a class finds the specialization being
/// declared: inside a parameterized class and its out-of-block methods,
/// its name alone as the prefix of `::` refers to it, while as a type the
/// name alone is the default specialization (IEEE 1800-2023 8.25, 8.25.1).
pub(in crate::ast) fn scope_key(generic: &str) -> String {
    format!("{generic}::")
}

/// The specialization `name`, if one has been made.
pub(in crate::ast) fn lookup(session: &Session, name: &str) -> Option<Arc<Specialization>> {
    session
        .class_specializations
        .iter()
        .find(|(known, _)| known == name)
        .map(|(_, specialization)| specialization.clone())
}

/// The class declaration that class `name` specializes.
pub(in crate::ast) fn generic(session: &Session, name: &str) -> String {
    lookup(session, name).map_or_else(
        || {
            session
                .foreign
                .generic(name)
                .unwrap_or_else(|| name.to_owned())
        },
        |specialization| specialization.generic.clone(),
    )
}

/// The specializations made of the class declared as `generic`, in the
/// order they were made.
pub(in crate::ast) fn of(session: &mut Session, generic: &str) -> Vec<String> {
    session
        .class_specializations
        .iter()
        .filter(|(_, specialization)| specialization.generic == generic)
        .map(|(name, _)| name.clone())
        .collect()
}

/// `env` and `aliases` with the parameters of class `name` added: the
/// scope the declarations of the class see.
pub(in crate::ast) fn scope(
    session: &mut Session,
    name: &str,
    env: &ConstEnv,
    aliases: &TypeAliases,
) -> (ConstEnv, TypeAliases) {
    let (env, aliases) = shared_scope(session, name, &env.clone().into(), &aliases.clone().into());
    (env.into_iter().collect(), aliases.into_iter().collect())
}

/// [`scope`] of shared tables, which are copied only when the class adds
/// parameters or inherited types to them.
pub(in crate::ast) fn shared_scope(
    session: &mut Session,
    name: &str,
    env: &SharedEnv,
    aliases: &SharedAliases,
) -> (SharedEnv, SharedAliases) {
    let mut env = env.clone();
    let mut aliases = aliases.clone();
    ScopeEdits::default().apply(session, name, &mut env, &mut aliases);
    (env, aliases)
}

/// The entries that the scope of a class changed in the tables around it,
/// with the values they had before, in the order they were changed.
#[derive(Default)]
struct ScopeEdits {
    env: Vec<(String, Option<i128>)>,
    aliases: Vec<(String, Option<Type>)>,
}

impl ScopeEdits {
    /// Add what class `name` adds to the scope around it to `env` and
    /// `aliases`, in order: its parameters and those it inherits, which may
    /// also hide a constant, and the types it inherits. An entry that holds
    /// its value already is left alone, so a shared table is copied only
    /// when the class changes it.
    fn apply(
        &mut self,
        session: &Session,
        name: &str,
        env: &mut SharedEnv,
        aliases: &mut SharedAliases,
    ) {
        let own = generic(session, name);
        for specialization in lineage(session, name) {
            for base in &specialization.bases {
                if lookup(session, base).is_none()
                    && let Some(scope) = session.foreign.declarations(base)
                {
                    for (key, value) in &scope.env {
                        self.set_constant(env, key, *value);
                    }
                    for (key, ty) in &scope.types {
                        self.set_type(aliases, key, ty);
                    }
                }
            }
            for (key, value) in &specialization.env {
                self.set_constant(env, key, Some(*value));
            }
            for key in &specialization.hidden {
                self.set_constant(env, key, None);
            }
            for (key, ty) in inherited(&own, &specialization) {
                self.set_type(aliases, key, ty);
            }
        }
    }

    fn set_constant(&mut self, env: &mut SharedEnv, key: &str, value: Option<i128>) {
        let old = env.get(key).copied();
        if old == value {
            return;
        }
        match value {
            Some(value) => env.insert(key.to_owned(), value),
            None => env.remove(key),
        };
        self.env.push((key.to_owned(), old));
    }

    fn set_type(&mut self, aliases: &mut SharedAliases, key: &str, ty: &Type) {
        if aliases.get(key) == Some(ty) {
            return;
        }
        let old = aliases.insert(key.to_owned(), ty.clone());
        self.aliases.push((key.to_owned(), old));
    }

    /// Take the changes back, the last one first.
    fn undo(self, env: &mut SharedEnv, aliases: &mut SharedAliases) {
        for (key, old) in self.env.into_iter().rev() {
            match old {
                Some(old) => env.insert(key, old),
                None => env.remove(&key),
            };
        }
        for (key, old) in self.aliases.into_iter().rev() {
            match old {
                Some(old) => aliases.insert(key, old),
                None => aliases.remove(&key),
            };
        }
    }
}

/// One copy of a scope's tables that the scopes of its classes are made
/// in, each from what its class adds, which is taken back afterwards:
/// making the scope of each specialization costs what the class adds, not
/// a copy of the tables around it.
pub(in crate::ast) struct ClassScopes {
    base: (SharedEnv, SharedAliases),
    env: SharedEnv,
    aliases: SharedAliases,
}

impl ClassScopes {
    pub(in crate::ast) fn new(env: &SharedEnv, aliases: &SharedAliases) -> Self {
        Self {
            base: (env.clone(), aliases.clone()),
            env: env.clone(),
            aliases: aliases.clone(),
        }
    }

    /// Call `f` with the scope of class `name` in the tables `env` and
    /// `aliases`, the same as [`shared_scope`] gives.
    pub(in crate::ast) fn with<R>(
        &mut self,
        session: &mut Session,
        name: &str,
        env: &SharedEnv,
        aliases: &SharedAliases,
        f: impl FnOnce(&mut Session, &SharedEnv, &SharedAliases) -> R,
    ) -> R {
        // The copy follows the tables it was made from.
        if self.base.0.identity() != env.identity() || self.base.1.identity() != aliases.identity()
        {
            *self = Self::new(env, aliases);
        }
        #[cfg(test)]
        let shared = (self.env.is_shared(), self.aliases.is_shared());
        // The entries before each edit, restored in reverse.
        let mut edits = ScopeEdits::default();
        edits.apply(session, name, &mut self.env, &mut self.aliases);
        #[cfg(test)]
        if !edits.env.is_empty() && shared.0 || !edits.aliases.is_empty() && shared.1 {
            super::super::dimensions::CLASS_SCOPE_COPIES.with(|count| count.set(count.get() + 1));
        }
        let result = f(session, &self.env, &self.aliases);
        edits.undo(&mut self.env, &mut self.aliases);
        result
    }
}

/// `env` and `aliases` with what class `name` and its bases declare added,
/// which class `own` extending it inherits (IEEE 1800-2023 8.13): not the
/// scope around their declarations.
fn inherit(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    name: &str,
    own: &str,
    env: &mut ConstEnv,
    aliases: &mut TypeAliases,
) {
    if lookup(session, name).is_none() {
        if let Some(scope) = session.foreign.declarations(name) {
            scope.apply(env, aliases);
        }
        if let Some(members) = scope::imported(tree).class_member_types.get(name) {
            aliases.extend(members.clone());
        }
    }
    for specialization in lineage(session, name) {
        for (key, value) in &specialization.declared_env {
            match value {
                Some(value) => env.insert(key.clone(), *value),
                None => env.remove(key),
            };
        }
        aliases.extend(
            specialization
                .declared_aliases
                .iter()
                .filter(|(key, _)| {
                    **key != scope_key(&specialization.generic) || specialization.generic == own
                })
                .map(|(key, ty)| (key.clone(), ty.clone())),
        );
    }
}

/// The tables that every specialization of class `name` is scoped in
/// apart from its parameters: those of `dimensions`, around the class, with
/// the constants and types of the scope that declares the class, which the
/// constants of each specialization start from (IEEE 1800-2023 8.25).
pub(in crate::ast) fn class_base(
    session: &Session,
    name: &str,
    dimensions: &PackedDimensions,
) -> ClassBase {
    let mut outer = PackedDimensions {
        const_env: dimensions.const_env.clone(),
        type_aliases: dimensions.type_aliases.clone(),
        parameter_values: dimensions.parameter_values.clone(),
        constant_types: dimensions.constant_types.clone(),
        ..PackedDimensions::default()
    };
    if let Some(DeclaringScope { env, aliases, .. }) = session
        .class_declaration_scopes
        .get(&generic(session, name))
    {
        // An entry that holds its value already is left alone: the tables
        // are copied only when the declaring scope changes them.
        if env.identity() != outer.const_env.identity() {
            for (key, value) in env.iter() {
                if outer.const_env.get(key) != Some(value) {
                    outer.const_env.insert(key.clone(), *value);
                }
            }
        }
        if aliases.identity() != outer.type_aliases.identity() {
            for (key, ty) in aliases.iter() {
                if outer.type_aliases.get(key) != Some(ty) {
                    outer.type_aliases.insert(key.clone(), ty.clone());
                }
            }
        }
    }
    ClassBase::of(&outer)
}

/// `dimensions` and `literals` with the parameters of class `name` added,
/// for binding the bodies of its methods.
pub(in crate::ast) fn body_scope(
    session: &mut Session,
    name: &str,
    dimensions: &PackedDimensions,
    literals: &HashMap<String, Expr>,
) -> (PackedDimensions, HashMap<String, Expr>) {
    let mut dimensions = dimensions.clone();
    dimensions.class_base = Some(class_base(session, name, &dimensions));
    let mut literals = literals.clone();
    let own = generic(session, name);
    for specialization in lineage(session, name) {
        for base in &specialization.bases {
            if lookup(session, base).is_none()
                && let Some(scope) = session.foreign.declarations(base)
            {
                scope.apply(&mut dimensions.const_env, &mut dimensions.type_aliases);
                extend_body_constant_types(
                    &mut dimensions,
                    &scope.env,
                    scope.types.keys().map(String::as_str),
                    &scope.constant_types,
                    &scope.nonconstant_members,
                );
                literals.extend(scope.literals.clone());
            }
        }
        extend_body_constant_types(
            &mut dimensions,
            &specialization.declared_env,
            specialization.declared_aliases.keys().map(String::as_str),
            &specialization.constant_types,
            &specialization.nonconstant_members,
        );
        dimensions.const_env.extend(specialization.env.clone());
        // The parameters hide constants of the scope around the class, also
        // the literals of those without an integral value.
        for key in &specialization.hidden {
            dimensions.const_env.remove(key);
            dimensions.parameter_values.remove(key);
        }
        dimensions
            .parameter_values
            .extend(specialization.literals.clone());
        for (key, ty) in inherited(&own, &specialization) {
            if dimensions.type_aliases.get(key) != Some(ty) {
                dimensions.type_aliases.insert(key.clone(), ty.clone());
            }
        }
        literals.extend(specialization.literals.clone());
    }
    (dimensions, literals)
}

/// Whether a member belongs to a base class or one of its ancestors (8.13).
/// The enclosing scope of a base does not contribute inherited declarations.
pub(in crate::ast) fn has_member(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    name: &str,
    member: &str,
    dimensions: &PackedDimensions,
) -> bool {
    if lookup(session, name).is_none() && super::is_declared(tree, session, name) {
        let _ = specialize_if_ready(tree, session, name, &[], dimensions);
    }
    let foreign = |base: &str| {
        session.foreign.declarations(base).is_some_and(|scope| {
            scope.env.contains_key(member)
                || scope.types.contains_key(member)
                || scope.nonconstant_members.contains(member)
        })
    };
    foreign(name)
        || lineage(session, name).iter().any(|class| {
            class.declared_env.contains_key(member)
                || class.declared_aliases.contains_key(member)
                || class.nonconstant_members.contains(member)
                || class.bases.iter().any(|base| foreign(base))
        })
}

/// The value of parameter `parameter` of class `name`, as a literal.
pub(in crate::ast) fn parameter(
    session: &mut Session,
    name: &str,
    parameter: &str,
) -> Option<Expr> {
    lineage(session, name)
        .iter()
        .rev()
        .find_map(|specialization| {
            specialization.literals.get(parameter).cloned().or_else(|| {
                specialization
                    .bases
                    .iter()
                    .filter(|base| lookup(session, base).is_none())
                    .find_map(|base| session.foreign.parameter(base, parameter))
            })
        })
        .or_else(|| session.foreign.parameter(name, parameter))
}

pub(in crate::ast) fn export_declarations(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    members: &HashMap<String, HashMap<String, Type>>,
) -> HashMap<String, Arc<super::foreign::DeclarationScope>> {
    // Only compilation-unit and package declarations have a design-wide name.
    if tree
        .root_unit()
        .is_ok_and(|unit| unit.kind != celox_sv_syntax::UnitKind::Package)
    {
        return HashMap::default();
    }
    let own = super::scope_declarations(tree)
        .map(|class| super::declared_name(tree, class))
        .collect::<HashSet<_>>();
    session
        .class_specializations
        .iter()
        .filter(|(_, specialization)| own.contains(&specialization.generic))
        .map(|(name, _)| {
            (
                name.clone(),
                Arc::new(declaration_scope_of(session, name, members)),
            )
        })
        .collect()
}

/// The declarations [`export_declarations`] exports of specialization
/// `name`, whose member types `members` holds.
fn declaration_scope_of(
    session: &Session,
    name: &str,
    members: &HashMap<String, HashMap<String, Type>>,
) -> super::foreign::DeclarationScope {
    let mut scope = super::foreign::DeclarationScope::default();
    for specialization in lineage(session, name) {
        for base in &specialization.bases {
            if lookup(session, base).is_none()
                && let Some(parent) = session.foreign.declarations(base)
            {
                scope.env.extend(parent.env.clone());
                apply_foreign_declarations(
                    &parent,
                    Some(&mut scope.literals),
                    Some(&mut scope.constant_types),
                );
                scope
                    .nonconstant_members
                    .extend(parent.nonconstant_members.iter().cloned());
            }
        }
        extend_constant_types(
            &mut scope.constant_types,
            &specialization.declared_env,
            specialization.declared_aliases.keys().map(String::as_str),
            &specialization.constant_types,
            &specialization.nonconstant_members,
        );
        scope
            .nonconstant_members
            .extend(specialization.nonconstant_members.iter().cloned());
        scope.env.extend(specialization.declared_env.clone());
        // An importing unit must see the same shadowing as a use
        // inside the unit declaring the class.
        extend_class_literals(&mut scope.literals, &specialization);
    }
    scope.types = members.get(name).cloned().unwrap_or_default();
    scope
}

/// [`export_declarations`] of the specializations `names` only.
pub(in crate::ast) fn export_declarations_of(
    session: &Session,
    members: &HashMap<String, HashMap<String, Type>>,
    names: &[String],
) -> HashMap<String, Arc<super::foreign::DeclarationScope>> {
    names
        .iter()
        .map(|name| {
            (
                name.clone(),
                Arc::new(declaration_scope_of(session, name, members)),
            )
        })
        .collect()
}

/// The type parameter or typedef `member` of class `name`, declared in it
/// or inherited.
pub(in crate::ast) fn member_type(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    name: &str,
    member: &str,
) -> Option<Type> {
    if name == super::super::processes::CLASS {
        return (member == "state").then(super::super::processes::state_type);
    }
    let generic = generic(session, name);
    lineage(session, name)
        .iter()
        .rev()
        .find_map(|specialization| {
            // The class name itself is not a member.
            (member != scope_key(&specialization.generic) && member != scope_key(&generic))
                .then(|| specialization.aliases.get(member).cloned())
                .flatten()
        })
        .or_else(|| {
            scope::imported(tree)
                .class_member_types
                .get(name)?
                .get(member)
                .cloned()
        })
        .or_else(|| session.foreign.member_type(name, member))
}

/// Only types declared by a class and its bases cross the scope boundary.
/// Resolve bounds in their owning specialization, before caller names can
/// reinterpret them (6.18, 8.13, 8.23, 8.25).
pub(in crate::ast) fn export_member_types(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
) -> HashMap<String, HashMap<String, Type>> {
    let imported = scope::imported(tree);
    let mut result = imported.class_member_types.clone();
    for declaration in super::scope_declarations(tree) {
        for name in super::specializations_of(tree, session, declaration) {
            let members = export_member_types_of(tree, session, &name);
            result.insert(name, members);
        }
    }
    result
}

/// The member types [`export_member_types`] gives specialization `name`.
pub(in crate::ast) fn export_member_types_of(
    tree: &AnalysisContext<'_>,
    session: &Session,
    name: &str,
) -> HashMap<String, Type> {
    let imported = scope::imported(tree);
    let mut members = HashMap::default();
    for specialization in lineage(session, name) {
        for base in &specialization.bases {
            if lookup(session, base).is_none()
                && let Some(inherited) = imported.class_member_types.get(base)
            {
                members.extend(inherited.clone());
            }
        }
        for (member, ty) in &specialization.declared_aliases {
            if let Some(ty) =
                type_parameters::resolve(&tree.functions, ty.clone(), &specialization.env)
            {
                members.insert(member.clone(), ty);
            }
        }
    }
    members
}

/// The specialization of class `generic` that `arguments`, bound in
/// `context`, assign its parameters (IEEE 1800-2023 8.25), made if it is new.
pub(in crate::ast) fn specialize(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    generic: &str,
    arguments: &[Argument],
    context: &PackedDimensions,
) -> Converted<String> {
    match bind_specialization(tree, session, generic, arguments, context)? {
        Binding::Ready(name) => Ok(name),
        Binding::Deferred(error) => Err(error),
    }
}

/// Initial typedef discovery runs before enclosing constants are collected.
/// A missing value, or a type argument whose bounds need such a constant, may
/// be retried after that collection; actual type uses and
/// subsequent typedef passes still require every parameter to be constant.
pub(in crate::ast) fn specialize_if_ready(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    generic: &str,
    arguments: &[Argument],
    context: &PackedDimensions,
) -> Converted<Option<String>> {
    Ok(
        match bind_specialization(tree, session, generic, arguments, context)? {
            Binding::Ready(name) => Some(name),
            Binding::Deferred(_) => None,
        },
    )
}

enum Binding {
    Ready(String),
    /// Waiting for enclosing constants, with the error a use reports.
    Deferred(AnalyzerError),
}

fn unresolved_parameter(name: &str) -> AnalyzerError {
    unsupported(format!("class parameter `{name}` without a constant value"))
}

fn bind_specialization(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    generic: &str,
    arguments: &[Argument],
    context: &PackedDimensions,
) -> Converted<Binding> {
    if session.class_specialization_depth >= MAX_NESTING {
        return Err(unsupported(format!(
            "class specializations nested more than {MAX_NESTING} deep, as when class `{generic}` extends a specialization of itself"
        )));
    }
    session.class_specialization_depth += 1;
    let binding = bind_nested_specialization(tree, session, generic, arguments, context);
    session.class_specialization_depth -= 1;
    binding
}

/// [`bind_specialization`] inside the specializations being made.
fn bind_nested_specialization(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    generic: &str,
    arguments: &[Argument],
    context: &PackedDimensions,
) -> Converted<Binding> {
    if super::foreign::is_foreign(tree, session, generic) {
        return match super::foreign::request(tree, session, generic, arguments, context) {
            Ok(Some(name)) => Ok(Binding::Ready(name)),
            Ok(None) => Ok(Binding::Deferred(unsupported("class type parameter value"))),
            Err(error) if error.is_unsupported() => Ok(Binding::Deferred(error)),
            Err(error) => Err(error),
        };
    }
    // Parameter binding and body construction have large temporary values.
    // Keep those phases off the stack while resolving an inherited class.
    let pending = match prepare(tree, session, generic, arguments, context)? {
        Preparation::Existing(name) => return Ok(Binding::Ready(name)),
        Preparation::Deferred(name) => return Ok(Binding::Deferred(name)),
        Preparation::Pending(pending) => pending,
    };
    session
        .class_specializations_building
        .push(pending.name.clone());
    let scoped = push_class_scope(tree, session, generic, &pending.name);
    let name = bind_bases(
        tree,
        session,
        generic,
        &pending.parameters,
        &pending.env,
        &pending.aliases,
    )
    .and_then(|bases| finish_specialization(tree, session, generic, pending, bases));
    if scoped {
        session.class_scopes.pop();
    }
    session.class_specializations_building.pop();
    name.map(Binding::Ready)
}

/// The specialization of class `generic` that the bound `arguments` assign
/// its parameters, made in the tables of `tree`, the scope that declares
/// the class, as one the scope names is (see [`bind_nested_specialization`]).
/// A scope that uses the class's package asks for it (see
/// `foreign::declare`).
pub(in crate::ast) fn make_bound(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    generic: &str,
    arguments: BoundArguments,
) -> Converted<String> {
    let pending = match prepare_bound(
        tree,
        session,
        generic,
        arguments,
        &PackedDimensions::default(),
    )? {
        Preparation::Existing(name) => return Ok(name),
        Preparation::Deferred(error) => return Err(error),
        Preparation::Pending(pending) => pending,
    };
    session
        .class_specializations_building
        .push(pending.name.clone());
    let scoped = push_class_scope(tree, session, generic, &pending.name);
    let name = bind_bases(
        tree,
        session,
        generic,
        &pending.parameters,
        &pending.env,
        &pending.aliases,
    )
    .and_then(|bases| finish_specialization(tree, session, generic, pending, bases));
    if scoped {
        session.class_scopes.pop();
    }
    session.class_specializations_building.pop();
    name
}

/// Record that specialization `name` of class `generic` is being made, so
/// that the types its declaration declares are its own (see
/// [`types::declaring_scope`]); whether the class is declared in `tree`.
fn push_class_scope(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    generic: &str,
    name: &str,
) -> bool {
    let Some(tokens) =
        super::declaration(tree, session, generic).map(|declaration| declaration.tokens)
    else {
        return false;
    };
    session
        .class_scopes
        .push(types::ClassScope::new(name, tree.declarations(), tokens));
    true
}

struct PendingSpecialization {
    name: String,
    parameters: Parameters,
    env: ConstEnv,
    aliases: TypeAliases,
}

enum Preparation {
    Existing(String),
    Deferred(AnalyzerError),
    Pending(Box<PendingSpecialization>),
}

/// The specialization that `arguments` named in the tables `env` and
/// `aliases`. The entry keeps their identities from being reused, not their
/// entries.
#[derive(Debug)]
pub(in crate::ast) struct Named {
    arguments: BoundArguments,
    env: std::sync::Weak<ConstEnv>,
    aliases: std::sync::Weak<TypeAliases>,
    name: String,
}

impl Named {
    fn of(&self, env: &SharedEnv, aliases: &SharedAliases) -> bool {
        self.env.as_ptr() as usize == env.identity()
            && self.aliases.as_ptr() as usize == aliases.identity()
    }

    /// Whether the tables have been dropped, so that no lookup finds it.
    fn stale(&self) -> bool {
        self.env.strong_count() == 0 || self.aliases.strong_count() == 0
    }
}

/// Whether a value assigned to an untyped class value parameter has a
/// two-state integral, four-state integral, or `string` type (IEEE 1800-2023
/// 6.20.2, 8.25).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::ast) enum ValueKind {
    #[default]
    FourState,
    TwoState,
    String,
}

#[derive(Clone, Debug, Default)]
pub(in crate::ast) struct BoundArguments {
    pub values: HashMap<String, ConstExpr>,
    pub value_kinds: HashMap<String, ValueKind>,
    pub types: TypeAliases,
}

impl BoundArguments {
    /// Whether `other` names the same specialization. Ordinary type equality
    /// ignores nominal declaration identity; specialization matching must
    /// distinguish separately declared enum and aggregate types (8.25).
    pub(in crate::ast) fn same(&self, other: &Self, table: &mut semantic_types::TyTable) -> bool {
        // The types are fixed in the scope that assigns them.
        let functions = const_functions::ConstantFunctions::default();
        let env = ConstEnv::default();
        self.values == other.values
            && self.value_kinds == other.value_kinds
            && self.types.len() == other.types.len()
            && self.types.iter().all(|(name, ty)| {
                other.types.get(name).is_some_and(|other| {
                    spelling(ty, table, &functions, &env)
                        == spelling(other, table, &functions, &env)
                })
            })
    }
}

/// Whether `parameter` is a value parameter declared without a data type,
/// packed range, signing, or unpacked dimensions, so that it takes the type
/// of its final value (IEEE 1800-2023 6.20.2).
fn is_untyped_value_parameter(
    native: &celox_sv_syntax::Declarations,
    parameter: &celox_sv_syntax::Parameter,
) -> bool {
    let ParameterKind::Value {
        data_type,
        dimensions,
        ..
    } = &parameter.kind
    else {
        return false;
    };
    let data = native.data_type(*data_type);
    matches!(data.kind, celox_sv_syntax::DataTypeKind::Implicit)
        && data.packed_dimensions.is_empty()
        && data.signed.is_none()
        && dimensions.is_empty()
}

pub(in crate::ast) fn bind_arguments(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    generic: &str,
    declaration: &celox_sv_syntax::ClassDeclaration,
    native: &celox_sv_syntax::Declarations,
    arguments: &[Argument],
    context: &PackedDimensions,
) -> Converted<Option<BoundArguments>> {
    // The parameters an assignment may set: those of the parameter port
    // list that are not local, in order.
    let ports = declaration
        .parameter_ports
        .iter()
        .flat_map(|&id| &native.parameter_declaration(id).parameters)
        .filter(|parameter| !parameter.local)
        .collect::<Vec<_>>();
    let mut values = HashMap::<String, ConstExpr>::default();
    let mut value_kinds = HashMap::<String, ValueKind>::default();
    let mut types = TypeAliases::default();
    // The formals assigned, also by an empty named assignment.
    let mut assigned = HashSet::<String>::default();
    let mut named = false;
    for (index, argument) in arguments.iter().enumerate() {
        let parameter = match &argument.name {
            Some(name) => {
                named = true;
                let name = instances::normalize_identifier(&name.spelling);
                ports
                    .iter()
                    .find(|parameter| {
                        instances::normalize_identifier(&parameter.name.spelling) == name
                    })
                    .ok_or_else(|| AnalyzerError::UnknownClassParameter {
                        class: generic.to_owned(),
                        name,
                    })?
            }
            // An ordered assignment cannot follow a named one (A.1.3).
            None if named => {
                return Err(unsupported("positional parameter value after a named one"));
            }
            None => ports.get(index).ok_or_else(|| {
                unsupported(format!("more parameter values than class `{generic}` has"))
            })?,
        };
        let name = instances::normalize_identifier(&parameter.name.spelling);
        if !assigned.insert(name.clone()) {
            return Err(unsupported(format!(
                "duplicate parameter assignment `{name}`"
            )));
        }
        // An empty named assignment keeps the default.
        let Some(value) = argument.value else {
            continue;
        };
        match parameter.kind {
            ParameterKind::Type { .. } => match type_argument(tree, session, value, context)? {
                Some(ty) => {
                    types.insert(name, ty);
                }
                None => {
                    return Ok(None);
                }
            },
            ParameterKind::Value { .. } => {
                let bound = value_argument(tree, session, value, context)?;
                if is_untyped_value_parameter(native, parameter) {
                    let kind = expression_value_kind(tree, session, value, context);
                    if kind != ValueKind::FourState {
                        value_kinds.insert(name.clone(), kind);
                    }
                }
                values.insert(name, bound);
            }
        }
    }
    Ok(Some(BoundArguments {
        values,
        value_kinds,
        types,
    }))
}

// These boundaries keep the recursive inheritance frame small in debug and
// optimized builds alike; the specialization limit must produce a diagnostic
// before the host thread runs out of stack.
#[inline(never)]
fn prepare(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    generic: &str,
    arguments: &[Argument],
    context: &PackedDimensions,
) -> Converted<Preparation> {
    let native = tree.declarations();
    let declaration = super::declaration(tree, session, generic)
        .ok_or_else(|| unsupported(format!("class `{generic}`")))?;
    if session.class_declarations_repeated.contains(generic) {
        return Err(unsupported(format!(
            "class `{generic}` declared in a loop generate block"
        )));
    }
    let arguments = match bind_arguments(
        tree,
        session,
        generic,
        declaration,
        native,
        arguments,
        context,
    ) {
        Ok(Some(arguments)) => arguments,
        Ok(None) => {
            return Ok(Preparation::Deferred(unsupported(
                "class type parameter value",
            )));
        }
        // A value that names a constant of the enclosing scope, such as a
        // parameter of the package that declares the typedef, waits for
        // those constants as a type argument does (see
        // [`specialize_if_ready`]); a use reports the error.
        Err(error) if error.is_unsupported() => return Ok(Preparation::Deferred(error)),
        Err(error) => return Err(error),
    };
    prepare_bound(tree, session, generic, arguments, context)
}

fn prepare_bound(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    generic: &str,
    arguments: BoundArguments,
    context: &PackedDimensions,
) -> Converted<Preparation> {
    let declaration = super::declaration(tree, session, generic)
        .ok_or_else(|| unsupported(format!("class `{generic}`")))?;
    // The declarations of the class are bound in the scope that declares it,
    // the actuals in the scope that names the specialization.
    let (base_env, base_aliases) = declaration_scope(session, generic)
        .unwrap_or_else(|| (context.const_env.clone(), context.type_aliases.clone()));
    // The same arguments in the same tables name the same specialization:
    // a made one needs neither a copy of the tables nor its parameters bound
    // again.
    let named = |session: &Session, name: &String| {
        lookup(session, name).is_some() || session.class_specializations_building.contains(name)
    };
    if let Some(name) = session
        .class_specialization_names
        .get(generic)
        .and_then(|known| {
            known.iter().find(|known| {
                known.of(&base_env, &base_aliases)
                    && known.arguments.same(&arguments, &mut session.types)
            })
        })
        .map(|known| known.name.clone())
        .filter(|name| named(session, name))
    {
        return Ok(Preparation::Existing(name));
    }
    #[cfg(test)]
    super::super::dimensions::SPECIALIZATION_PREPARATIONS.with(|count| count.set(count.get() + 1));
    let bound = arguments.clone();
    let BoundArguments {
        values,
        value_kinds,
        types,
    } = arguments;
    let mut env = (*base_env).clone();
    let mut aliases = (*base_aliases).clone();
    let mut parameters = Parameters {
        values,
        value_kinds,
        types,
        literals: HashMap::default(),
        lowered: Vec::new(),
        spelled: Vec::new(),
        arguments: Vec::new(),
        own_env: HashMap::default(),
        own_aliases: TypeAliases::default(),
        constant_types: HashMap::default(),
    };
    if let Some(id) = declaration.parameter_ports
        && let Some(name) = parameters.bind(
            tree,
            session,
            declaration,
            id,
            true,
            &[],
            &mut env,
            &mut aliases,
        )?
    {
        return Ok(Preparation::Deferred(unresolved_parameter(&name)));
    }
    if let Some(name) = parameters
        .values
        .keys()
        .chain(parameters.types.keys())
        .next()
    {
        return Err(unsupported(format!(
            "assignment of local parameter `{name}`"
        )));
    }
    let name = if declaration.parameter_ports.is_some() {
        format!("{generic}#({})", parameters.spelled.join(","))
    } else {
        generic.to_owned()
    };
    {
        let names = &mut session.class_specialization_names;
        let known = names.entry(generic.to_owned()).or_default();
        known.retain(|known| !known.stale());
        known.push(Named {
            arguments: bound,
            env: base_env.downgrade(),
            aliases: base_aliases.downgrade(),
            name: name.clone(),
        });
    }
    // A declaration of the class may name the specialization being made,
    // as the type `C` of the default specialization does (8.25).
    if named(session, &name) {
        return Ok(Preparation::Existing(name));
    }
    if session.class_specializations_frozen {
        return Err(unsupported(format!(
            "specialization `{name}` that only a procedure names, as with a value of a procedural localparam"
        )));
    }
    // A body may repeatedly request its own generic with changing arguments.
    // Independent specializations do not consume this recursion budget.
    let mut repeats = 0;
    let mut ancestor = session.discovering_specialization.as_deref();
    while let Some(parent) = ancestor {
        if parent.generic == generic {
            repeats += 1;
            if repeats >= RECURSIVE_DISCOVERY_BUDGET {
                return Err(AnalyzerError::RecursiveClassSpecialization(
                    generic.to_owned(),
                ));
            }
        }
        ancestor = parent.discovered_from.as_deref();
    }
    Ok(Preparation::Pending(Box::new(PendingSpecialization {
        name,
        parameters,
        env,
        aliases,
    })))
}

#[inline(never)]
fn bind_bases(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    generic: &str,
    parameters: &Parameters,
    env: &ConstEnv,
    aliases: &TypeAliases,
) -> Converted<Vec<String>> {
    let native = tree.declarations();
    let declaration = super::declaration(tree, session, generic)
        .ok_or_else(|| unsupported(format!("class `{generic}`")))?;
    // The bases are named in the scope of the parameters; a class does not
    // inherit the declarations of the interface classes it implements.
    let inherited = match &declaration.base {
        Some(base) => vec![base.data_type],
        None if declaration.interface => declaration.interfaces.clone(),
        None => Vec::new(),
    };
    let context = parameters.context(session, &[], env, aliases);
    let mut bases = Vec::new();
    for id in inherited {
        if let Some(base) = type_binding::binding::bind_in(id, native, tree, session, &context)?
            .and_then(|ty| ty.class_in(&session.types).map(|class| class.to_string()))
        {
            bases.push(base);
        }
    }
    Ok(bases)
}

/// The types visible in the body of class `declaration`, as a binding
/// context records them: those of its scope, its own type parameters and
/// typedefs, each after its declaration, and those of the classes it
/// extends (IEEE 1800-2023 6.18, 8.13, 8.25). Of a class declared in
/// another source, whose declarations this tree does not hold, the record
/// has the types that source exports for it.
fn class_type_declarations(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    declaration: &celox_sv_syntax::ClassDeclaration,
    bases: &[String],
) -> Converted<Arc<types::TypeDeclarations>> {
    let native = tree.declarations();
    let mut record = (*types::scope_type_declarations(tree)?).clone();
    types::declare_class(native, declaration, true, &mut record);
    let imported = scope::imported(tree);
    let generics = bases
        .iter()
        .flat_map(|base| {
            let lineage = lineage(session, base);
            if lineage.is_empty() {
                vec![base.clone()]
            } else {
                lineage
                    .iter()
                    .map(|specialization| specialization.generic.clone())
                    .collect()
            }
        })
        .collect::<Vec<_>>();
    for generic in &generics {
        match super::declaration(tree, session, generic) {
            Some(base) => types::declare_class(native, base, false, &mut record),
            None => {
                for name in imported
                    .class_member_types
                    .get(generic)
                    .into_iter()
                    .flat_map(HashMap::keys)
                {
                    record.entry(name.clone()).or_insert(None);
                }
            }
        }
    }
    Ok(Arc::new(record))
}

#[inline(never)]
fn finish_specialization(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    generic: &str,
    pending: Box<PendingSpecialization>,
    bases: Vec<String>,
) -> Converted<String> {
    let PendingSpecialization {
        name,
        mut parameters,
        mut env,
        mut aliases,
    } = *pending;
    let native = tree.declarations();
    let declaration = super::declaration(tree, session, generic)
        .ok_or_else(|| unsupported(format!("class `{generic}`")))?;
    // The body sees the parameters and types of the bases, hidden by the
    // class's own, and the scope of the specialization (8.25.1).
    for base in &bases {
        inherit(tree, session, base, generic, &mut env, &mut aliases);
    }
    for (key, value) in &parameters.own_env {
        match value {
            Some(value) => env.insert(key.clone(), *value),
            None => env.remove(key),
        };
    }
    aliases.extend(
        parameters
            .own_aliases
            .iter()
            .map(|(key, ty)| (key.clone(), ty.clone())),
    );
    aliases.insert(scope_key(generic), super::handle(&mut session.types, &name));
    // The body parameters, typedefs and properties of an enumeration type it
    // declares in place, in the order the body declares them.
    let mut body = declaration
        .parameters
        .iter()
        .map(|&id| (native.parameter_declaration(id).tokens.start, Ok(id)))
        .chain(declaration.type_aliases.iter().filter_map(|&id| {
            let alias = native.type_alias(id);
            let celox_sv_syntax::TypeAliasTarget::DataType(target) = alias.target else {
                return None;
            };
            Some((alias.tokens.start, Err((Some(id), target))))
        }))
        .chain(declaration.properties.iter().filter_map(|property| {
            let target = property.declaration.data_type;
            matches!(
                native.data_type(target).kind,
                celox_sv_syntax::DataTypeKind::Enum { .. }
            )
            .then_some((property.declaration.tokens.start, Err((None, target))))
        }))
        .collect::<Vec<_>>();
    body.sort_by_key(|(start, _)| *start);
    let declarations = class_type_declarations(tree, session, declaration, &bases)?;
    for (_, item) in body {
        match item {
            Ok(id) => {
                if let Some(name) = parameters.bind(
                    tree,
                    session,
                    declaration,
                    id,
                    false,
                    &bases,
                    &mut env,
                    &mut aliases,
                )? {
                    return Err(unresolved_parameter(&name));
                }
            }
            // A property's enumeration type is a type of the class scope as
            // a typedef's is, whose members the class's methods name (IEEE
            // 1800-2023 6.19, 8.3).
            Err((alias_id, target)) => {
                let alias = alias_id.map(|id| native.type_alias(id));
                // The type is fixed in the scope of the parameters, whose
                // string values without an integral one it reads as their
                // literals. A typedef that cannot be bound is left out; a
                // use of it reports the type unknown.
                // A name that no type visible in the class has is an error,
                // also in a typedef no use binds (IEEE 1800-2023 6.18).
                let mut context = parameters.context(session, &bases, &env, &aliases);
                context.type_declarations = Some(declarations.clone());
                let bound =
                    match type_binding::binding::bind_in(target, native, tree, session, &context) {
                        Ok(ty) => ty,
                        Err(error)
                            if matches!(
                                error.source_error(),
                                AnalyzerError::UndeclaredIdentifier { .. }
                            ) =>
                        {
                            return Err(error);
                        }
                        Err(_) => None,
                    };
                let ty = bound.and_then(|ty| {
                    // A typedef's unpacked dimensions may make it a
                    // dynamic container (IEEE 1800-2023 7.5, 7.8, 7.10).
                    let ty = match alias {
                        Some(alias) => containers::with_dimensions(
                            ty,
                            &alias.dimensions,
                            tree,
                            session,
                            &context,
                        )
                        .ok()?,
                        None => ty,
                    };
                    type_parameters::resolve(&tree.functions, ty, &env)
                });
                if let Some(mut ty) = ty {
                    let alias =
                        alias.map(|alias| instances::normalize_identifier(&alias.name.spelling));
                    if let Some(alias) = &alias {
                        // A specialization names its typedefs apart already.
                        ty.name_declaration(None, || {
                            (
                                format!("{name}::{alias}"),
                                type_names::TypedefName::Class {
                                    class: name.as_str().into(),
                                    name: alias.as_str().into(),
                                },
                            )
                        });
                    }
                    let enum_binding = crate::ast::parameters::enum_constant_type(
                        tree, session, target, &ty, &env, &aliases,
                    )?;
                    // The members of an enumeration the class declares are
                    // constants of the class scope (IEEE 1800-2023 6.19,
                    // 8.18), with their type, which a derived class inherits
                    // too. A typedef of another enumeration declares none.
                    if matches!(
                        native.data_type(target).kind,
                        celox_sv_syntax::DataTypeKind::Enum { .. }
                    ) && let Some(domain) = ty
                        .enumeration()
                        .and_then(|enumeration| enumeration.domain.clone())
                    {
                        for member in &domain.members {
                            for key in crate::ast::parameters::binding_keys(&member.name, &env, 0) {
                                env.remove(&key);
                                parameters.own_env.insert(key, None);
                            }
                            let mut constants = ConstEnv::default();
                            if member.mask == 0 {
                                constants.insert(member.name.clone(), member.value);
                                constants
                                    .insert(dimensions::enum_marker(&member.name), member.value);
                            } else {
                                constants.insert(dimensions::enum_marker(&member.name), 1);
                            }
                            dimensions::insert_parameter_type_markers(
                                &mut constants,
                                &member.name,
                                ExprType {
                                    width: domain.width,
                                    signed: domain.signed,
                                },
                            );
                            for (key, value) in constants {
                                env.insert(key.clone(), value);
                                parameters.own_env.insert(key, Some(value));
                            }
                            // `C::NAME` reads it as a parameter of the class.
                            parameters.literals.insert(
                                member.name.clone(),
                                Expr::Literal(
                                    domain.value_of(member).literal(domain.width, domain.signed),
                                ),
                            );
                        }
                    }
                    if let Some(binding) = enum_binding
                        && let celox_sv_syntax::DataTypeKind::Enum { items, .. } =
                            &native.data_type(target).kind
                    {
                        for member in items {
                            if binding.domain().is_none() {
                                let member = instances::normalize_identifier(&member.name.spelling);
                                for key in crate::ast::parameters::binding_keys(&member, &env, 0) {
                                    env.remove(&key);
                                    parameters.own_env.insert(key, None);
                                }
                                parameters.literals.remove(&member);
                            }
                            parameters.constant_types.insert(
                                instances::normalize_identifier(&member.name.spelling),
                                binding.clone(),
                            );
                        }
                    }
                    if let Some(alias) = alias {
                        parameters.constant_types.remove(&alias);
                        parameters.own_aliases.insert(alias.clone(), ty.clone());
                        aliases.insert(alias, ty);
                    }
                }
            }
        }
    }
    session.class_specializations.push((
        name.clone(),
        Arc::new(Specialization {
            discovered_from: session.discovering_specialization.clone(),
            generic: generic.to_owned(),
            hidden: parameters
                .own_env
                .iter()
                .filter(|(key, value)| value.is_none() && !env.contains_key(*key))
                .map(|(key, _)| key.clone())
                .collect(),
            declared_env: parameters.own_env,
            declared_aliases: parameters.own_aliases,
            constant_types: parameters.constant_types,
            nonconstant_members: declaration
                .properties
                .iter()
                .flat_map(|property| &property.declaration.variables)
                .map(|variable| instances::normalize_identifier(&variable.name.spelling))
                .chain(declaration.methods.iter().map(|method| {
                    instances::normalize_identifier(
                        &native.subroutine(method.subroutine).name.spelling,
                    )
                }))
                .collect(),
            env,
            literals: parameters.literals,
            aliases,
            bases,
            arguments: parameters.arguments,
            type_declarations: declarations,
        }),
    ));
    Ok(name)
}

/// The parameters of a specialization as [`specialize`] binds them.
struct Parameters {
    /// The values and types the assignment gives, until they are bound.
    values: HashMap<String, ConstExpr>,
    value_kinds: HashMap<String, ValueKind>,
    types: TypeAliases,
    literals: HashMap<String, Expr>,
    lowered: Vec<Parameter>,
    /// The parameters of the port list as the name of the specialization
    /// spells them.
    spelled: Vec<String>,
    /// The parameters of the port list as `$typename` writes them.
    arguments: Vec<type_names::ClassArgument>,
    /// The constants and types the class declares itself, which hide those
    /// of its bases; a constant without a value hides one of a base too.
    own_env: HashMap<String, Option<i128>>,
    own_aliases: TypeAliases,
    constant_types: HashMap<String, semantic_types::ConstantType>,
}

impl Parameters {
    /// Parameter literals visible to declarations in this specialization:
    /// enclosing scope, inherited bases, and prior own parameters, with
    /// shadowing applied.
    fn visible_literals(&self, session: &Session, bases: &[String]) -> HashMap<String, Expr> {
        let mut literals = (*session.scope_parameter_literals).clone();
        for base in bases {
            apply_class_lineage(session, base, Some(&mut literals), None);
        }
        for key in self.own_env.keys().chain(self.own_aliases.keys()) {
            literals.remove(key);
        }
        literals.extend(self.literals.clone());
        literals
    }

    /// Binding context carrying the enclosing scope's, inherited bases', and
    /// this specialization's constant types and parameter literals.
    fn context(
        &self,
        session: &Session,
        bases: &[String],
        env: &ConstEnv,
        aliases: &TypeAliases,
    ) -> PackedDimensions {
        let mut context = PackedDimensions::new(HashMap::default(), env, aliases);
        let mut literals = (*session.scope_parameter_literals).clone();
        context.constant_types = session.scope_constant_types.clone();
        for base in bases {
            apply_class_lineage(
                session,
                base,
                Some(&mut literals),
                Some(&mut context.constant_types),
            );
        }
        for key in self.own_env.keys().chain(self.own_aliases.keys()) {
            literals.remove(key);
        }
        literals.extend(self.literals.clone());
        context.parameter_values = literals.into();
        extend_constant_types(
            &mut context.constant_types,
            &self.own_env,
            self.own_aliases.keys().map(String::as_str),
            &self.constant_types,
            &HashSet::default(),
        );
        context.constant_types_bound = true;
        context
    }

    /// Record type parameter `ty` of the port list for `$typename`. This and
    /// [`Self::record_value`] stay off the recursive specialization frames,
    /// as the phases below do.
    #[inline(never)]
    fn record_type(&mut self, ty: &Type) {
        self.arguments
            .push(type_names::ClassArgument::Type(ty.clone()));
    }

    /// Record the value of value parameter `parameter` of the port list,
    /// lowered from `first` on, for `$typename`, which writes the value of
    /// an integral parameter.
    #[inline(never)]
    fn record_value(
        &mut self,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        parameter: &celox_sv_syntax::Parameter,
        first: usize,
        env: &ConstEnv,
        aliases: &TypeAliases,
        kind: ValueKind,
    ) {
        let ParameterKind::Value {
            data_type,
            dimensions,
            ..
        } = &parameter.kind
        else {
            return;
        };
        let context = self.context(session, &[], env, aliases);
        let integral = kind != ValueKind::String
            && dimensions.is_empty()
            && self.lowered[first..]
                .iter()
                .all(|parameter| parameter.floating.is_none())
            && type_binding::binding::bind_in(
                *data_type,
                tree.declarations(),
                tree,
                session,
                &context,
            )
            .ok()
            .flatten()
            .is_some_and(|ty| {
                matches!(
                    ty.kind(),
                    TypeKind::Bit
                        | TypeKind::Chandle
                        | TypeKind::Logic
                        | TypeKind::Reg
                        | TypeKind::Implicit
                ) && ty.container().is_none()
                    && ty.class_in(&session.types).is_none()
                    && ty.unpacked_ranges.is_empty()
            });
        let name = instances::normalize_identifier(&parameter.name.spelling);
        self.arguments.push(type_names::ClassArgument::Value(
            env.get(&name).copied().filter(|_| integral),
        ));
    }

    /// Bind parameter declaration `id` of class `declaration`, one of its
    /// parameter port list when `port`, in `env` and `aliases`. Return the
    /// first value parameter that cannot yet be evaluated, without publishing
    /// a partially bound specialization.
    #[allow(clippy::too_many_arguments)]
    fn bind(
        &mut self,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        declaration: &celox_sv_syntax::ClassDeclaration,
        id: celox_sv_syntax::ParameterDeclarationId,
        port: bool,
        bases: &[String],
        env: &mut ConstEnv,
        aliases: &mut TypeAliases,
    ) -> Converted<Option<String>> {
        let native = tree.declarations();
        for parameter in &native.parameter_declaration(id).parameters {
            let name = instances::normalize_identifier(&parameter.name.spelling);
            // A body parameter of a class with a parameter port list is
            // local (8.25, 6.20.1).
            let local = parameter.local || !port && declaration.parameter_ports.is_some();
            match parameter.kind {
                ParameterKind::Type { default } => {
                    let ty = match self.types.remove(&name).filter(|_| !local) {
                        Some(ty) => ty,
                        None => {
                            let id = default.ok_or_else(|| {
                                unsupported(format!("type parameter `{name}` without a type"))
                            })?;
                            let context = self.context(session, bases, &*env, &*aliases);
                            type_binding::binding::bind_in(id, native, tree, session, &context)?
                                .ok_or_else(|| {
                                    unsupported(format!("type of type parameter `{name}`"))
                                })?
                        }
                    };
                    // The type is fixed in the scope that assigns it.
                    let ty = type_parameters::resolve(&tree.functions, ty, env)
                        .ok_or_else(|| unsupported(format!("type of type parameter `{name}`")))?;
                    if port {
                        let spelled = spelling(&ty, &mut session.types, &tree.functions, env);
                        self.spelled.push(format!("{name}={spelled}"));
                        self.record_type(&ty);
                    }
                    aliases.insert(name.clone(), ty.clone());
                    self.constant_types.remove(&name);
                    self.own_aliases.insert(name, ty);
                }
                ParameterKind::Value { default, .. } => {
                    let untyped_value = is_untyped_value_parameter(native, parameter);
                    let mut overrides = HashMap::default();
                    let overridden = if !local && let Some(value) = self.values.remove(&name) {
                        overrides.insert(name.clone(), value);
                        true
                    } else {
                        false
                    };
                    let override_kind = self.value_kinds.remove(&name).filter(|_| overridden);
                    let kind = if untyped_value {
                        if overridden {
                            override_kind.unwrap_or_default()
                        } else if let Some(default) = default {
                            let default_context = self.context(session, bases, &*env, &*aliases);
                            expression_value_kind(tree, session, default, &default_context)
                        } else {
                            ValueKind::FourState
                        }
                    } else {
                        ValueKind::FourState
                    };
                    // The parameter hides all of a constant of the same
                    // name, whose value a string or four-state value
                    // does not replace.
                    let mut keys = parameters::binding_keys(&name, env, 0);
                    for key in &keys {
                        env.remove(key);
                    }
                    self.constant_types.remove(&name);
                    let first = self.lowered.len();
                    parameters::parameters_from_native(
                        &[parameter],
                        tree,
                        session,
                        &mut self.lowered,
                        local,
                        env,
                        aliases,
                        &overrides,
                    )?;
                    let mut typed = true;
                    for mut lowered in self.lowered[first..].iter().cloned() {
                        typed &= lowered.has_declared_type;
                        if untyped_value && lowered.floating.is_none() {
                            match kind {
                                ValueKind::TwoState => {
                                    lowered.declared_is_2state = true;
                                    if let Some(ty) =
                                        lowered.semantic_type.as_ref().and_then(|ty| {
                                            ty.with_two_state(
                                                &tree.functions,
                                                &mut session.types,
                                                env,
                                            )
                                        })
                                    {
                                        lowered.semantic_type = Some(ty);
                                    }
                                }
                                ValueKind::String => {
                                    if let Some(ty) = semantic_types::ConstantType::of_string(
                                        &mut session.types,
                                        tree,
                                        parameter,
                                    ) {
                                        lowered.semantic_type = Some(ty);
                                    }
                                }
                                ValueKind::FourState => {}
                            }
                        }
                        if let Some(ty) = &lowered.semantic_type {
                            self.constant_types.insert(name.clone(), ty.clone());
                        }
                        keys.extend(parameters::binding_keys(
                            &name,
                            env,
                            lowered.packed_ranges.len(),
                        ));
                        let mut borrowed = Vec::new();
                        if (!session.scope_parameter_literals.is_empty() || !bases.is_empty())
                            && let Some(value) = lowered.value()
                        {
                            let mut names = Vec::new();
                            parameters::const_expr_identifiers(value, &mut names);
                            let missing: Vec<_> = names
                                .into_iter()
                                .filter(|ident| {
                                    !env.contains_key(ident) && !self.literals.contains_key(ident)
                                })
                                .collect();
                            if !missing.is_empty() {
                                let visible = self.visible_literals(session, bases);
                                for ident in missing {
                                    if let Some(literal) = visible.get(&ident).cloned() {
                                        borrowed.push((ident, literal));
                                    }
                                }
                            }
                        }
                        if borrowed.is_empty() {
                            constants::bind_generate_parameter(
                                tree,
                                session,
                                lowered,
                                env,
                                &mut self.literals,
                            );
                        } else {
                            let mut literals = self.literals.clone();
                            for (ident, literal) in borrowed {
                                literals.insert(ident, literal);
                            }
                            let target = lowered.name().to_owned();
                            constants::bind_generate_parameter(
                                tree,
                                session,
                                lowered,
                                env,
                                &mut literals,
                            );
                            if let Some(literal) = literals.remove(&target) {
                                self.literals.insert(target, literal);
                            }
                        }
                    }
                    // A parameter without a type takes the type of its value,
                    // which tells specializations apart too (6.20.2). A
                    // string or four-state value has its literal only.
                    let base_spelling = match (env.get(&name), self.literals.get(&name)) {
                        (Some(value), _) if typed => value.to_string(),
                        (_, Some(Expr::Literal(literal))) => literal.clone(),
                        (Some(value), _) => value.to_string(),
                        _ => {
                            return Ok(Some(name));
                        }
                    };
                    let spelling = if untyped_value {
                        match kind {
                            ValueKind::TwoState => format!("bit:{base_spelling}"),
                            ValueKind::String => format!("string:{base_spelling}"),
                            ValueKind::FourState => base_spelling,
                        }
                    } else {
                        base_spelling
                    };
                    if port {
                        self.spelled.push(format!("{name}={spelling}"));
                        self.record_value(tree, session, parameter, first, env, aliases, kind);
                    }
                    for key in keys {
                        let value = env.get(&key).copied();
                        self.own_env.insert(key, value);
                    }
                }
            }
        }
        Ok(None)
    }
}

/// Record `env` and `aliases`, the tables of the current scope as they stand,
/// as the scope that declares each class of it, until [`collect`] finds the
/// generate scopes around their declarations: elaborating those scopes binds
/// the types they declare, specializations among them. The scope records
/// them again whenever its tables change, before it lays out a class, so a
/// class is laid out in the scope that declares it however it is first
/// named (IEEE 1800-2023 8.13).
pub(in crate::ast) fn declare_scopes(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &SharedEnv,
    aliases: &SharedAliases,
) {
    let native = tree.declarations();
    let scope = tree.root_unit().ok().map(|unit| unit.tokens);
    for class in &native.classes {
        if super::enclosing_unit(native, class.tokens).map(|unit| unit.tokens) == scope {
            record_scope(
                session,
                super::declared_name(tree, class),
                env.clone(),
                aliases.clone(),
                true,
            );
        }
    }
}

/// The tables of the scope that declares a class, as the scope recorded
/// them. Each recording has a number of its own, so that a layout of the
/// class in tables the scope has replaced since is not used again.
#[derive(Clone)]
pub(in crate::ast) struct DeclaringScope {
    env: SharedEnv,
    aliases: SharedAliases,
    recording: u64,
}

/// Record `env` and `aliases` as the tables of the scope that declares
/// class `name`. Tables with the entries of the recorded ones keep that
/// recording, and with it the layouts made in them.
fn record_scope(
    session: &mut Session,
    name: String,
    env: SharedEnv,
    aliases: SharedAliases,
    invalidate_specializations: bool,
) {
    if session
        .class_declaration_scopes
        .get(&name)
        .is_some_and(|scope| scope.env == env && scope.aliases == aliases)
    {
        return;
    }
    session.class_scope_recordings += 1;
    let recording = session.class_scope_recordings;
    // Early alias discovery can specialize a local class before the enclosing
    // scope's parameters or enum members are bound (IEEE 1800-2023 6.18, 8.25).
    // Drop those stale specializations (and subclasses built on them) so the
    // next pass rebuilds their typedefs and parameters with the new tables.
    // Do not drop already-collected specializations of top-level classes during
    // `collect`, where `specialize_from_facts` restores foreign specializations
    // before calling `collect` with a post-declaration snapshot.
    if invalidate_specializations && !session.class_specializations_frozen {
        let mut stale: HashSet<String> = session
            .class_specializations
            .iter()
            .filter(|(_, specialization)| specialization.generic == name)
            .map(|(spec_name, _)| spec_name.clone())
            .collect();
        if !stale.is_empty() {
            loop {
                let before = stale.len();
                for (spec_name, specialization) in &session.class_specializations {
                    if specialization.bases.iter().any(|base| stale.contains(base)) {
                        stale.insert(spec_name.clone());
                    }
                }
                if stale.len() == before {
                    break;
                }
            }
            let stale_generics: HashSet<String> = session
                .class_specializations
                .iter()
                .filter(|(spec_name, _)| stale.contains(spec_name))
                .map(|(_, specialization)| specialization.generic.clone())
                .collect();
            session
                .class_specializations
                .retain(|(spec_name, _)| !stale.contains(spec_name));
            for generic in stale_generics {
                session.class_specialization_names.remove(&generic);
            }
        }
    }
    session.class_declaration_scopes.insert(
        name,
        DeclaringScope {
            env,
            aliases,
            recording,
        },
    );
}

/// The constants and types of the scope that declares class `generic`,
/// which [`declare_scopes`] and [`collect`] record.
fn declaration_scope(session: &Session, generic: &str) -> Option<(SharedEnv, SharedAliases)> {
    let scope = session.class_declaration_scopes.get(generic)?;
    Some((scope.env.clone(), scope.aliases.clone()))
}

/// The tables of the scope that declares class `name`, a specialization or
/// not, once that scope has recorded them.
pub(in crate::ast) fn declaring_tables(
    session: &Session,
    name: &str,
) -> Option<(SharedEnv, SharedAliases)> {
    declaration_scope(session, &generic(session, name))
}

/// Which recording of the tables of the scope that declares class `name`
/// is the current one, if the scope has recorded them.
pub(in crate::ast) fn declaring_recording(session: &Session, name: &str) -> Option<u64> {
    session
        .class_declaration_scopes
        .get(&generic(session, name))
        .map(|scope| scope.recording)
}

/// The type that argument `id` of a type parameter names, or `None` while a
/// bound of it needs a constant that `context` does not know yet.
pub(in crate::ast) fn type_argument(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: celox_sv_syntax::ExprId,
    context: &PackedDimensions,
) -> Converted<Option<Type>> {
    let native = tree.declarations();
    let ty = match &native.expression(id).kind {
        ExprKind::Type(ty) => type_binding::bind(*ty, tree, session, context)?,
        ExprKind::Name(name) => {
            let name = instances::normalize_identifier(&name.spelling);
            match context.type_aliases.get(&name) {
                Some(ty) => Some(ty.clone()),
                None => match super::resolve(tree, session, &name) {
                    // A built-in class such as `process` has no declaration.
                    Some(name) if super::builtin(&name) => {
                        Some(super::handle(&mut session.types, &name))
                    }
                    Some(name) => {
                        let name = specialize(tree, session, &name, &[], context)?;
                        Some(super::handle(&mut session.types, &name))
                    }
                    // A mailbox without an explicit type argument has
                    // the default dynamic message type (15.4.9).
                    None if name == "mailbox" => Some(super::handle(
                        &mut session.types,
                        super::super::mailboxes::UNTYPED,
                    )),
                    None => None,
                },
            }
        }
        ExprKind::Parameterized {
            expression,
            arguments,
        } => {
            // `mailbox #(T)` is a built-in type, not a class declaration.
            let segment = |name: &celox_sv_syntax::Name, arguments| celox_sv_syntax::TypeSegment {
                name: name.clone(),
                arguments,
            };
            let path = match &native.expression(*expression).kind {
                ExprKind::Name(name) => vec![segment(name, Some(arguments.clone()))],
                ExprKind::Member {
                    expression: scope,
                    separator,
                    name,
                } if separator == "::" => match &native.expression(*scope).kind {
                    ExprKind::Name(scope) => {
                        vec![segment(scope, None), segment(name, Some(arguments.clone()))]
                    }
                    _ => Vec::new(),
                },
                _ => Vec::new(),
            };
            match super::super::mailboxes::named_type(&path, tree, session, context)? {
                Some(ty) => Some(*ty),
                None => expression_binding::named_class(tree, session, id, native, context)?
                    .map(|name| super::handle(&mut session.types, &name)),
            }
        }
        ExprKind::Member { separator, .. } if separator == "::" => {
            scoped_type(tree, session, id, context)?
        }
        _ => None,
    };
    finish(ty, context, tree)
}

/// The type that scope-qualified name `id` names: a type of a class, `C::T`
/// or `C#(...)::T`, or of a package (IEEE 1800-2023 8.23, 26.3).
pub(in crate::ast) fn scoped_type(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: celox_sv_syntax::ExprId,
    context: &PackedDimensions,
) -> Converted<Option<Type>> {
    let native = tree.declarations();
    let ExprKind::Member {
        expression,
        separator,
        name,
    } = &native.expression(id).kind
    else {
        return Ok(None);
    };
    if separator != "::" {
        return Ok(None);
    }
    let member = instances::normalize_identifier(&name.spelling);
    let class = match &native.expression(*expression).kind {
        ExprKind::Name(scope) => {
            let scope = instances::normalize_identifier(&scope.spelling);
            if let Some(class) = super::resolve(tree, session, &scope) {
                // Inside the class, its name refers to the
                // specialization being declared (8.25).
                match context
                    .type_aliases
                    .get(&scope_key(&scope))
                    .or_else(|| context.type_aliases.get(&scope_key(&class)))
                    .and_then(|ty| ty.class_in(&session.types).map(|class| class.to_string()))
                {
                    Some(specialization) => Some(specialization),
                    None if super::is_declared(tree, session, &class) => {
                        Some(specialize(tree, session, &class, &[], context)?)
                    }
                    None => Some(class),
                }
            } else {
                let qualified = scope::qualified_name(tree, &scope, &member);
                return Ok(context.type_aliases.get(&qualified).cloned().or_else(
                    || match qualified.as_str() {
                        "std::process" => Some(super::handle(
                            &mut session.types,
                            super::super::processes::CLASS,
                        )),
                        "std::mailbox" => Some(super::handle(
                            &mut session.types,
                            super::super::mailboxes::UNTYPED,
                        )),
                        "std::semaphore" => Some(super::handle(
                            &mut session.types,
                            super::super::semaphores::CLASS,
                        )),
                        _ => None,
                    },
                ));
            }
        }
        // A class of a package, `p::C::T`, or a specialization.
        ExprKind::Member { .. } | ExprKind::Parameterized { .. } => {
            expression_binding::named_class(tree, session, *expression, native, context)?
        }
        _ => None,
    };
    Ok(class.and_then(|class: String| member_type(tree, session, &class, &member)))
}

/// The type argument `ty`, bound in `context`, fixed there and checked.
fn finish(
    ty: Option<Type>,
    context: &PackedDimensions,
    tree: &AnalysisContext<'_>,
) -> Converted<Option<Type>> {
    let ty = ty.ok_or_else(|| unsupported("class type parameter value"))?;
    // The bounds are those of the scope that assigns the type.
    let Some(ty) = type_parameters::resolve(&tree.functions, ty, &context.const_env) else {
        return Ok(None);
    };
    // Each enumeration declaration is a type of its own (6.19), and so is
    // each struct or union declaration (6.22.1): a typedef names it, which
    // tells it apart from another of the same structure. An anonymous one is
    // not told apart.
    let named = ty.declaration_name().is_some();
    if ty.enumeration().is_some() && !named {
        return Err(unsupported(
            "enumeration type as a class type parameter value",
        ));
    }
    if !ty.members.is_empty() && !named {
        return Err(unsupported(
            "struct or union type as a class type parameter value",
        ));
    }
    Ok(Some(ty))
}

/// Whether expression `id` in `context` has a two-state integral, four-state
/// integral, or `string` type (IEEE 1800-2023 6.20.2, 8.25).
fn expression_value_kind(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: celox_sv_syntax::ExprId,
    context: &PackedDimensions,
) -> ValueKind {
    let has_class_scope = context.type_aliases.keys().any(|key| key.ends_with("::"));
    let ty = if !context.constant_types_bound
        && context.constant_types.is_empty()
        && (!session.scope_constant_types.is_empty() || has_class_scope)
    {
        let mut typed = context.clone();
        typed.constant_types = session.scope_constant_types.clone();
        let classes: Vec<String> = context
            .type_aliases
            .iter()
            .filter_map(|(key, ty)| {
                key.ends_with("::")
                    .then(|| ty.class_in(&session.types).map(|class| class.to_string()))
                    .flatten()
            })
            .collect();
        for class in &classes {
            apply_class_lineage(session, class, None, Some(&mut typed.constant_types));
        }
        typed.constant_types_bound = true;
        expression_types::type_of(tree, session, id, tree.declarations(), &typed)
    } else {
        expression_types::type_of(tree, session, id, tree.declarations(), context)
    };
    match ty.ok().map(|id| session.types.data(id)) {
        Some(semantic_types::TyData::Packed(packed)) if !packed.four_state => ValueKind::TwoState,
        Some(semantic_types::TyData::String) => ValueKind::String,
        _ => ValueKind::FourState,
    }
}

/// The constant value of argument `id` of a value parameter, as a literal
/// independent of the scope it was written in, with the width and signing
/// of the expression, which a parameter without a type takes (6.20.2).
fn value_argument(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: celox_sv_syntax::ExprId,
    context: &PackedDimensions,
) -> Converted<ConstExpr> {
    let expr = constant_binding::bind(id, tree, session, context)?
        .ok_or_else(|| unsupported("class parameter value that is not constant"))?;
    // An unbased unsized literal such as `'1` fills the width of the formal,
    // which it takes when the parameter is bound (5.7.1).
    if let ConstExpr::Literal(literal) = &expr
        && literal.len() == 2
        && literal.starts_with('\'')
    {
        return Ok(expr);
    }
    let Some(value) = eval_ast_const_expr(&tree.functions, &expr, &context.const_env) else {
        // A string or four-state value is its literal, and so is the value
        // of a real expression, or of a parameter with such a value.
        return match expr {
            ConstExpr::Literal(_) => Ok(expr),
            ConstExpr::Ident(name)
                if let Some(literal) = literal_parameter(session, &name, context) =>
            {
                Ok(ConstExpr::Literal(literal))
            }
            other => {
                let mut names = Vec::new();
                parameters::const_expr_identifiers(&other, &mut names);
                let mut literals = HashMap::default();
                for name in names {
                    if !context.const_env.contains_key(&name)
                        && let Some(literal) = literal_parameter(session, &name, context)
                    {
                        literals.insert(name, Expr::Literal(literal));
                    }
                }
                let substituted = constants::substitute_expr_constants_with_parameter_literals(
                    tree,
                    session,
                    parameters::const_expr_to_expr(other.clone()),
                    &context.const_env,
                    &literals,
                );
                if let Expr::Literal(literal) =
                    constant_folding::fold_const_integral_expr_preserving_mask(
                        tree,
                        session,
                        substituted,
                        &context.const_env,
                    )
                {
                    return Ok(ConstExpr::Literal(literal));
                }
                match parameters::real_literal(
                    &other,
                    TypeKind::Real,
                    &tree.functions,
                    &context.const_env,
                    &literals,
                ) {
                    Some(Expr::Literal(literal)) => Ok(ConstExpr::Literal(literal)),
                    _ => Err(unsupported("class parameter value that is not constant")),
                }
            }
        };
    };
    let ty = type_binding::expression_type(id, tree, session, context)?
        .ok_or_else(|| unsupported("class parameter value without a type"))?;
    Ok(ConstExpr::Literal(format_typed_parameter_literal(
        value, ty.width, ty.signed,
    )))
}

/// The literal of parameter `name` without an integral value, such as a
/// string wider than a constant holds or a four-state constant: a parameter
/// of the scope, of a specialization whose declarations the scope is in, or
/// retained by the enclosing module/package scope.
fn literal_parameter(
    session: &mut Session,
    name: &str,
    context: &PackedDimensions,
) -> Option<String> {
    if let Some(value) = context.parameter_values.get(name) {
        return match value {
            Expr::Literal(literal) => Some(literal.clone()),
            _ => None,
        };
    }
    if context.constant_types_bound {
        return None;
    }
    for (key, ty) in context.type_aliases.iter() {
        if !key.ends_with("::") {
            continue;
        }
        let Some(class) = ty.class_in(&session.types) else {
            continue;
        };
        for specialization in lineage(session, &class).into_iter().rev() {
            if specialization.nonconstant_members.contains(name)
                || specialization.declared_aliases.contains_key(name)
            {
                return None;
            }
            if specialization.declared_env.contains_key(name)
                || specialization.hidden.iter().any(|hidden| hidden == name)
            {
                return match specialization.literals.get(name) {
                    Some(Expr::Literal(literal)) => Some(literal.clone()),
                    _ => None,
                };
            }
            for base in &specialization.bases {
                if lookup(session, base).is_none()
                    && let Some(parent) = session.foreign.declarations(base)
                {
                    if parent.nonconstant_members.contains(name) || parent.types.contains_key(name)
                    {
                        return None;
                    }
                    if parent.env.contains_key(name) {
                        return match parent.literals.get(name) {
                            Some(Expr::Literal(literal)) => Some(literal.clone()),
                            _ => None,
                        };
                    }
                }
            }
        }
    }
    if !context.const_env.contains_key(name)
        && context.get(name).is_none()
        && let Some(Expr::Literal(literal)) = session.scope_parameter_literals.get(name)
    {
        return Some(literal.clone());
    }
    None
}

/// A spelling of type `ty`, whose bounds name constants of `env`, that
/// tells it apart from other types, for the name of a specialization: the
/// same for types that match (IEEE 1800-2023 6.22.1), and the same in every
/// run.
pub(in crate::ast) fn spelling(
    ty: &Type,
    table: &mut semantic_types::TyTable,
    functions: &const_functions::ConstantFunctions,
    env: &ConstEnv,
) -> String {
    let id = semantic_types::of_type(table, functions, ty, env);
    spelled(ty, id, table)
}

/// [`spelling`] of `ty`, whose semantic type is `id` if it has one.
fn spelled(ty: &Type, id: Option<semantic_types::TyId>, table: &semantic_types::TyTable) -> String {
    // A virtual interface type is its interface and modport (IEEE 1800-2023
    // 25.9), not the number that holds its value.
    if let Some(id) = id
        && let semantic_types::TyData::VirtualInterface { .. } = table.data(id)
    {
        return table.spell(id);
    }
    // A handle type is its class (8.4), which a container element without
    // a binding of its own takes from the container's semantic type.
    let class = id
        .and_then(|id| table.handle_class(id))
        .map(|class| &**class);
    let mut spelled = if let Some(container) = ty.container() {
        // The element and key types of a container are those of its
        // semantic type, where they are not bound themselves.
        let (element, key) = match id.map(|id| table.data(id)) {
            Some(semantic_types::TyData::Array { kind, element }) => (
                Some(*element),
                match kind {
                    semantic_types::ArrayKind::Associative { key } => *key,
                    _ => None,
                },
            ),
            _ => (None, None),
        };
        let element = container.element.binding.get(table).or(element);
        format!(
            "container({:?},{},{})",
            container.layout,
            spelled(&container.element, element, table),
            container
                .key
                .as_ref()
                .map(|ty| spelled(ty, ty.binding.get(table).or(key), table))
                .unwrap_or_default()
        )
    } else {
        match (class, ty.kind()) {
            (Some(class), _) => class.to_owned(),
            (None, TypeKind::Real) => "real".to_owned(),
            (None, TypeKind::Shortreal) => "shortreal".to_owned(),
            (None, TypeKind::String) => "string".to_owned(),
            (None, TypeKind::Object) => "object".to_owned(),
            (None, TypeKind::Process) => "process".to_owned(),
            (None, TypeKind::Event) => "event".to_owned(),
            (None, TypeKind::Chandle) => "chandle".to_owned(),
            (None, TypeKind::Bit) => "bit".to_owned(),
            // `reg` is `logic` (6.11.2).
            (None, TypeKind::Logic | TypeKind::Implicit | TypeKind::Reg) => "logic".to_owned(),
        }
    };
    let integral = ty.container().is_none()
        && class.is_none()
        && !matches!(
            ty.kind(),
            TypeKind::Real
                | TypeKind::Shortreal
                | TypeKind::String
                | TypeKind::Object
                | TypeKind::Process
                | TypeKind::Event
        );
    if integral && ty.is_signed() {
        spelled.push_str(" signed");
    }
    let bound = canonical_text::const_expr;
    if integral {
        for range in ty.packed_ranges() {
            spelled.push_str(&format!("[{}:{}]", bound(&range.left), bound(&range.right)));
        }
        // An element of a signed named type is signed although the array
        // is not (7.4.1).
        if let Some(depth) = ty.signed_element_depth {
            spelled.push_str(&format!(" signed@{depth}"));
        }
    }
    // Unpacked dimensions of any element type are part of the type, told
    // apart from packed ones; `[2]` is `[0:1]` (7.4.2).
    for range in ty.unpacked_ranges() {
        spelled.push_str(&format!(
            " [{}:{}]",
            bound(&range.left),
            bound(&range.right)
        ));
    }
    // An enumeration, structure or union is a type of its declaration
    // (6.19, 6.22.1), which its semantic type names.
    let declaration = id.and_then(|id| table.declaration_key(id));
    debug_assert!(
        declaration.is_some() || ty.enumeration().is_none() && ty.members.is_empty(),
        "a type argument of an enumeration, structure or union type has a semantic type"
    );
    if let Some(declaration) = declaration {
        spelled.push_str(&format!("@{declaration}"));
    }
    spelled
}

/// A file may import a class even when only one of its modules uses
/// it. Retain just the syntax positions that can name a specialization.
/// The order is the original arena order. Names, arguments and enclosing
/// scopes are resolved against each elaboration's own bindings.
#[derive(Debug)]
pub(super) struct Sites {
    named_types: Vec<usize>,
    parameterized: Vec<usize>,
    units: crate::source_tree::Ranges,
}

impl Sites {
    fn get<'a>(tree: &'a AnalysisContext<'_>) -> &'a Self {
        tree.spans().classes.sites.get_or_init(|| {
            let native = tree.declarations();
            Box::new(Self {
                named_types: native
                    .types
                    .iter()
                    .enumerate()
                    .filter_map(|(i, ty)| {
                        matches!(ty.kind, celox_sv_syntax::DataTypeKind::Named(_)).then_some(i)
                    })
                    .collect(),
                parameterized: native
                    .expressions
                    .iter()
                    .enumerate()
                    .filter_map(|(i, expr)| {
                        matches!(expr.kind, ExprKind::Parameterized { .. }).then_some(i)
                    })
                    .collect(),
                units: crate::source_tree::Ranges::new(native.all_units().map(|unit| unit.tokens)),
            })
        })
    }
}

/// Make the specializations that the types and class scopes of the current
/// module name, and the default specialization of each parameterized
/// interface class, which is checked even when nothing names it. A name
/// inside a class is bound in each specialization of the class, until no
/// new specialization appears. The result is the first name that the scope's
/// own class declarations or types name and no visible type has, which
/// makes the scope illegal also where nothing uses the class (IEEE
/// 1800-2023 6.18); a specialization that cannot be made otherwise reports
/// why where it is used.
pub(in crate::ast) fn collect(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Option<AnalyzerError> {
    session.class_specializations_frozen = false;
    for (generic, arguments) in session.foreign_arguments.clone() {
        let pending = match prepare_bound(tree, session, &generic, arguments.clone(), context) {
            Ok(Preparation::Pending(pending)) => pending,
            Ok(Preparation::Existing(name)) => {
                session.foreign_names.push((generic, arguments, name));
                continue;
            }
            Ok(Preparation::Deferred(error)) | Err(error) => {
                session.foreign_error = Some(error);
                return None;
            }
        };
        session
            .class_specializations_building
            .push(pending.name.clone());
        let scoped = push_class_scope(tree, session, &generic, &pending.name);
        let result = bind_bases(
            tree,
            session,
            &generic,
            &pending.parameters,
            &pending.env,
            &pending.aliases,
        )
        .and_then(|bases| finish_specialization(tree, session, &generic, pending, bases));
        if scoped {
            session.class_scopes.pop();
        }
        session.class_specializations_building.pop();
        match result {
            Ok(name) => session.foreign_names.push((generic, arguments, name)),
            Err(error) => {
                session.foreign_error = Some(error);
                return None;
            }
        }
    }
    let native = tree.declarations();
    // This pass only specializes declared classes and imported templates.
    // Most RTL sources have neither. Avoid scanning the entire syntax arena
    // for class references again for every module and generate scope.
    let foreign_names = session.foreign.names();
    if native.classes.is_empty() && foreign_names.is_empty() {
        return None;
    }
    let within = |outer: celox_sv_syntax::TokenRange, inner: celox_sv_syntax::TokenRange| {
        outer.start <= inner.start && inner.end <= outer.end
    };
    // The current scope: a module, interface, program or package, or the
    // compilation unit outside them.
    let sites = Sites::get(tree);
    let unit = tree.root_unit().ok().map(|unit| unit.tokens);
    let in_scope = |tokens: celox_sv_syntax::TokenRange| match unit {
        Some(unit) => within(unit, tokens),
        None => !sites.units.contains(tokens),
    };
    let classes = native
        .classes
        .iter()
        .filter(|class| super::enclosing_unit(native, class.tokens).map(|unit| unit.tokens) == unit)
        .collect::<Vec<_>>();
    // The classes of the scope by the names its declarations use.
    let mut names = classes
        .iter()
        .map(|class| {
            (
                instances::normalize_identifier(&class.name.spelling),
                super::declared_name(tree, class),
            )
        })
        .collect::<HashMap<_, _>>();
    for name in foreign_names {
        names.entry(name.clone()).or_insert(name);
    }
    for (alias, name) in &scope::imported(tree).aliases {
        if session.foreign.contains(name) {
            names.entry(alias.clone()).or_insert(name.clone());
        }
    }
    let package_scope = tree
        .root_unit()
        .is_ok_and(|unit| unit.kind == celox_sv_syntax::UnitKind::Package);
    if !package_scope && unit.is_some() {
        for class in &native.classes {
            if super::enclosing_unit(native, class.tokens).is_none() {
                let declared = super::declared_name(tree, class);
                if session.foreign.contains(&declared) {
                    let short = instances::normalize_identifier(&class.name.spelling);
                    names
                        .entry(short.clone())
                        .or_insert_with(|| declared.clone());
                    names
                        .entry(format!("{}::{short}", packages::UNIT))
                        .or_insert(declared);
                }
            }
        }
    }
    // The class scopes: each class declaration, and each out-of-block
    // method definition, which is in the scope of its class (8.24).
    let mut scopes = classes
        .iter()
        .map(|class| (class.tokens, super::declared_name(tree, class)))
        .collect::<Vec<_>>();
    for id in native.subroutine_ids() {
        let subroutine = native.subroutine(id);
        if let [scope] = subroutine.scope.as_slice()
            && in_scope(subroutine.tokens)
            && let Some(class) = names.get(&instances::normalize_identifier(&scope.name.spelling))
        {
            scopes.push((subroutine.tokens, class.clone()));
        }
    }
    // The innermost class scope that contains `tokens`.
    let enclosing = |tokens: celox_sv_syntax::TokenRange| {
        scopes
            .iter()
            .filter(|(scope, _)| within(*scope, tokens))
            .min_by_key(|(scope, _)| scope.end - scope.start)
            .map(|(_, class)| class.clone())
    };
    let mut references: Vec<(
        Option<String>,
        String,
        &[Argument],
        celox_sv_syntax::TokenRange,
    )> = Vec::new();
    for class in &classes {
        if class.parameter_ports.is_none() || class.interface {
            references.push((None, super::declared_name(tree, class), &[], class.tokens));
        }
    }
    for &id in &sites.named_types {
        let ty = &native.types[id];
        if !in_scope(ty.tokens) {
            continue;
        }
        // A class, or the class scope of a type it declares, `C#(...)::T`.
        // An unadorned `C::T` names the specialization being declared
        // inside `C`, and needs a specialization elsewhere (8.25.1).
        if let celox_sv_syntax::DataTypeKind::Named(path) = &ty.kind
            && let [segment] | [segment, _] = path.as_slice()
            && (path.len() == 1 || segment.arguments.is_some())
        {
            let name = instances::normalize_identifier(&segment.name.spelling);
            if let Some(name) = names.get(&name).cloned() {
                references.push((
                    enclosing(ty.tokens),
                    name,
                    segment.arguments.as_deref().unwrap_or_default(),
                    ty.tokens,
                ));
            }
        }
    }
    for &id in &sites.named_types {
        let ty = &native.types[id];
        if !in_scope(ty.tokens) {
            continue;
        }
        if let celox_sv_syntax::DataTypeKind::Named(path) = &ty.kind
            && let [package, member] = path.as_slice()
            && member.arguments.is_some()
        {
            let name = format!(
                "{}::{}",
                instances::normalize_identifier(&package.name.spelling),
                instances::normalize_identifier(&member.name.spelling)
            );
            if let Some(target) = names
                .get(&name)
                .cloned()
                .or_else(|| session.foreign.contains(&name).then_some(name))
            {
                references.push((
                    enclosing(ty.tokens),
                    target,
                    member.arguments.as_deref().unwrap(),
                    ty.tokens,
                ));
            }
        }
    }
    for &id in &sites.parameterized {
        let expression = &native.expressions[id];
        if !in_scope(expression.tokens) {
            continue;
        }
        if let ExprKind::Parameterized {
            expression: scope,
            arguments,
        } = &expression.kind
        {
            let name = match &native.expression(*scope).kind {
                ExprKind::Name(name) => instances::normalize_identifier(&name.spelling),
                ExprKind::Member {
                    expression,
                    separator,
                    name,
                } if separator == "::" => {
                    let ExprKind::Name(package) = &native.expression(*expression).kind else {
                        continue;
                    };
                    format!(
                        "{}::{}",
                        instances::normalize_identifier(&package.spelling),
                        instances::normalize_identifier(&name.spelling)
                    )
                }
                _ => continue,
            };
            if let Some(name) = names.get(&name).cloned() {
                references.push((
                    enclosing(expression.tokens),
                    name,
                    arguments,
                    expression.tokens,
                ));
            }
        }
    }
    // Outside classes, an assignment is bound in each generate scope that
    // contains it, which may give its genvars different values. Elaborating
    // the scopes also makes the specializations their declarations name.
    let items = generate::items(tree, session, &context.const_env, &context.type_aliases)
        .unwrap_or_default();
    // The scope that declares each class: the innermost generate scope
    // around its declaration, or the module.
    for class in &classes {
        let item = items
            .iter()
            .filter(|item| within(native.body_item(item.id).tokens, class.tokens))
            .min_by_key(|item| {
                let tokens = native.body_item(item.id).tokens;
                tokens.end - tokens.start
            });
        let scope = match item {
            Some(item) => (
                SharedMap::from((*item.env).clone()),
                SharedMap::from(item.type_aliases(&context.type_aliases).into_owned()),
            ),
            None => (context.const_env.clone(), context.type_aliases.clone()),
        };
        let name = super::declared_name(tree, class);
        if item.is_some_and(|item| items.iter().filter(|other| other.id == item.id).count() > 1) {
            session.class_declarations_repeated.insert(name.clone());
        }
        record_scope(session, name, scope.0, scope.1, false);
    }
    // Generate items can establish class scopes even when no syntax
    // names a specialization. Only references need local declarations.
    if references.is_empty() {
        return None;
    }
    // Whether `tokens` is in a block of a generate construct.
    let generated = |tokens: celox_sv_syntax::TokenRange| {
        native.body_items.iter().any(|item| {
            let contains =
                |id: &celox_sv_syntax::BodyItemId| within(native.body_item(*id).tokens, tokens);
            in_scope(item.tokens)
                && match &item.kind {
                    celox_sv_syntax::BodyItemKind::Conditional {
                        then_body,
                        otherwise,
                        ..
                    } => contains(then_body) || otherwise.as_ref().is_some_and(contains),
                    celox_sv_syntax::BodyItemKind::Case { arms, .. } => {
                        arms.iter().any(|arm| contains(&arm.body))
                    }
                    celox_sv_syntax::BodyItemKind::Loop { body, .. } => contains(body),
                    _ => false,
                }
        })
    };
    let module_scopes = |tokens: celox_sv_syntax::TokenRange| {
        let mut scopes = items
            .iter()
            .filter(|item| within(native.body_item(item.id).tokens, tokens))
            .map(|item| item.dimensions(context))
            .collect::<Vec<_>>();
        // A name in a generate block that elaboration does not select is
        // in no scope (27.5).
        if scopes.is_empty() && !generated(tokens) {
            scopes.push(context.clone());
        }
        scopes
    };
    // The procedural blocks, and the bodies of subroutines, that declare
    // local parameters or typedefs: a type inside one is named in the scope
    // of their declarations (6.18, 6.20.2), which the discovery of the
    // block's declarations binds.
    let local_constant = |id: &celox_sv_syntax::StatementId| {
        matches!(
            &native.statement(*id).kind,
            celox_sv_syntax::StatementKind::Declaration(
                celox_sv_syntax::LocalDeclaration::Parameters(_)
                    | celox_sv_syntax::LocalDeclaration::TypeAlias(_)
            )
        )
    };
    let blocks = native
        .statements
        .iter()
        .filter_map(|statement| match &statement.kind {
            celox_sv_syntax::StatementKind::Block { items, .. }
            | celox_sv_syntax::StatementKind::Parallel { items, .. } => {
                Some((statement.tokens, items))
            }
            _ => None,
        })
        .chain(
            native
                .subroutines
                .iter()
                .map(|subroutine| (subroutine.body_tokens, &subroutine.items)),
        )
        .filter(|(tokens, items)| in_scope(*tokens) && items.iter().any(local_constant))
        .map(|(tokens, _)| tokens)
        .collect::<Vec<_>>();
    // The innermost of those blocks around `tokens`.
    let block_of = |tokens: celox_sv_syntax::TokenRange| {
        blocks
            .iter()
            .filter(|block| within(**block, tokens))
            .min_by_key(|block| block.end - block.start)
            .copied()
    };
    // `context` with the local constants around reference `tokens`; none
    // when they cannot be bound, as the reference then names no
    // specialization that can be made before the procedure.
    let local =
        |session: &mut Session, tokens: celox_sv_syntax::TokenRange, context: &PackedDimensions| {
            let mut context = context.clone();
            crate::ast::dimensions::local_constants(tokens, tree, session, &mut context)?;
            Ok(context)
        };
    // A class scope's references with the same spelling name the same
    // specialization: each is made once, in the scope's context built once.
    let mut spelled = HashSet::<(String, String, String)>::default();
    let mut contexts = HashMap::<String, Option<PackedDimensions>>::default();
    let mut undeclared = None;
    let mut by_class = HashMap::<&str, Vec<usize>>::default();
    for (index, (scope, name, arguments, tokens)) in references.iter().enumerate() {
        if let Some(scope) = scope {
            by_class.entry(scope.as_str()).or_default().push(index);
            continue;
        }
        for context in module_scopes(*tokens) {
            let context = match block_of(*tokens) {
                Some(_) => local(session, *tokens, &context).ok(),
                None => Some(context),
            };
            if let Some(context) = context
                && let Err(error) = specialize(tree, session, name, arguments, &context)
                && matches!(
                    error.source_error(),
                    AnalyzerError::UndeclaredIdentifier { .. }
                )
            {
                undeclared.get_or_insert(error);
            }
        }
    }
    // Visit newly discovered bodies first so a recursively expanding class
    // reaches its recursion diagnostic without expanding sibling branches.
    let mut pending: Vec<_> = (0..session.class_specializations.len()).rev().collect();
    while let Some(index) = pending.pop() {
        let (scope, specialization) = session.class_specializations[index].clone();
        let Some(sites) = by_class.get(specialization.generic.as_str()) else {
            continue;
        };
        let before = session.class_specializations.len();
        for &site in sites {
            let (_, name, arguments, tokens) = &references[site];
            let block = block_of(*tokens);
            let shared = !crate::ast::dimensions::unshared_discovery();
            // A spelling names the same specialization within one block.
            let lexical = match block {
                Some(block) => format!("{scope}@{}", block.start),
                None => scope.clone(),
            };
            if shared
                && !spelled.insert((
                    lexical.clone(),
                    name.clone(),
                    argument_spelling(native, arguments),
                ))
            {
                continue;
            }
            if !shared {
                contexts.remove(&lexical);
            }
            #[cfg(test)]
            crate::ast::dimensions::CLASS_REFERENCE_SPECIALIZATIONS
                .with(|count| count.set(count.get() + 1));
            let previous = session
                .discovering_specialization
                .replace(specialization.clone());
            let result = (|| {
                if !contexts.contains_key(&lexical) {
                    let mut scoped = context.clone();
                    if !scoped.constant_types_bound
                        && scoped.constant_types.is_empty()
                        && !session.scope_constant_types.is_empty()
                    {
                        scoped.constant_types = session.scope_constant_types.clone();
                    }
                    let (env, aliases) =
                        shared_scope(session, &scope, &scoped.const_env, &scoped.type_aliases);
                    scoped.const_env = env;
                    scoped.type_aliases = aliases;
                    for spec in lineage(session, &scope) {
                        for base in &spec.bases {
                            if lookup(session, base).is_none()
                                && let Some(parent) = session.foreign.declarations(base)
                            {
                                extend_body_constant_types(
                                    &mut scoped,
                                    &parent.env,
                                    parent.types.keys().map(String::as_str),
                                    &parent.constant_types,
                                    &parent.nonconstant_members,
                                );
                                for key in parent
                                    .env
                                    .keys()
                                    .chain(parent.types.keys())
                                    .chain(parent.nonconstant_members.iter())
                                {
                                    scoped.parameter_values.remove(key);
                                }
                                scoped.parameter_values.extend(parent.literals.clone());
                            }
                        }
                        extend_body_constant_types(
                            &mut scoped,
                            &spec.declared_env,
                            spec.declared_aliases.keys().map(String::as_str),
                            &spec.constant_types,
                            &spec.nonconstant_members,
                        );
                        for key in spec
                            .hidden
                            .iter()
                            .chain(spec.declared_env.keys())
                            .chain(spec.declared_aliases.keys())
                            .chain(spec.nonconstant_members.iter())
                        {
                            scoped.parameter_values.remove(key);
                        }
                        scoped.parameter_values.extend(spec.literals.clone());
                    }
                    scoped.constant_types_bound = true;
                    let scoped = match block {
                        Some(_) => match local(session, *tokens, &scoped) {
                            Ok(scoped) => Some(scoped),
                            Err(error @ AnalyzerError::RecursiveClassSpecialization(_)) => {
                                return Err(error);
                            }
                            Err(_) => None,
                        },
                        None => Some(scoped),
                    };
                    contexts.insert(lexical.clone(), scoped);
                }
                if let Some(context) = &contexts[&lexical] {
                    specialize(tree, session, name, arguments, context)?;
                }
                Ok(())
            })();
            session.discovering_specialization = previous;
            if let Err(error @ AnalyzerError::RecursiveClassSpecialization(_)) = result {
                return Some(error);
            }
        }
        pending.extend((before..session.class_specializations.len()).rev());
    }
    undeclared
}

/// The source text of the parameter value assignment `arguments`.
fn argument_spelling(native: &celox_sv_syntax::Declarations, arguments: &[Argument]) -> String {
    arguments
        .iter()
        .map(|argument| {
            let name = argument
                .name
                .as_ref()
                .map_or("", |name| name.spelling.as_str());
            let value = argument.value.map_or_else(String::new, |value| {
                native.token_text(native.expression(value).tokens)
            });
            format!("{name}={value}")
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Apply a foreign class specialization's declared literals and constant types,
/// honoring shadowing of enclosing declarations.
fn apply_foreign_declarations(
    parent: &super::foreign::DeclarationScope,
    literals: Option<&mut HashMap<String, Expr>>,
    constant_types: Option<&mut impl ConstantTypeTable>,
) {
    if let Some(literals) = literals {
        for key in parent
            .env
            .keys()
            .chain(parent.types.keys())
            .chain(parent.nonconstant_members.iter())
        {
            literals.remove(key);
        }
        literals.extend(parent.literals.clone());
    }
    if let Some(constant_types) = constant_types {
        extend_constant_types(
            constant_types,
            &parent.env,
            parent.types.keys().map(String::as_str),
            &parent.constant_types,
            &parent.nonconstant_members,
        );
    }
}

/// Constants visible through a class, including inherited enum labels.
/// Exclude names declared only in the scope surrounding that class.
pub(in crate::ast) fn class_literals(session: &Session, class: &str) -> HashMap<String, Expr> {
    let mut literals = HashMap::default();
    apply_class_lineage(session, class, Some(&mut literals), None);
    literals
}

fn extend_class_literals(literals: &mut HashMap<String, Expr>, spec: &Specialization) {
    for key in spec
        .hidden
        .iter()
        .chain(spec.declared_env.keys())
        .chain(spec.declared_aliases.keys())
        .chain(spec.nonconstant_members.iter())
    {
        literals.remove(key);
    }
    literals.extend(spec.literals.clone());
}

/// Apply the declared literals and constant types of `class` and its ancestors
/// in inheritance order, honoring shadowing.
fn apply_class_lineage(
    session: &Session,
    class: &str,
    mut literals: Option<&mut HashMap<String, Expr>>,
    mut constant_types: Option<&mut ConstantTypes>,
) {
    if lookup(session, class).is_none()
        && let Some(parent) = session.foreign.declarations(class)
    {
        apply_foreign_declarations(
            &parent,
            literals.as_deref_mut(),
            constant_types.as_deref_mut(),
        );
    }
    for spec in lineage(session, class) {
        for base in &spec.bases {
            if lookup(session, base).is_none()
                && let Some(parent) = session.foreign.declarations(base)
            {
                apply_foreign_declarations(
                    &parent,
                    literals.as_deref_mut(),
                    constant_types.as_deref_mut(),
                );
            }
        }
        if let Some(literals) = literals.as_deref_mut() {
            extend_class_literals(literals, &spec);
        }
        if let Some(constant_types) = constant_types.as_deref_mut() {
            extend_constant_types(
                constant_types,
                &spec.declared_env,
                spec.declared_aliases.keys().map(String::as_str),
                &spec.constant_types,
                &spec.nonconstant_members,
            );
        }
    }
}

/// Populate `context`'s constant types and parameter literals for laying out
/// class `name` (enclosing scope shadowed by `name` and its bases).
pub(in crate::ast) fn populate_class_constants(
    session: &Session,
    name: &str,
    context: &mut PackedDimensions,
) {
    let mut literals = (*session.scope_parameter_literals).clone();
    context.constant_types = session.scope_constant_types.clone();
    apply_class_lineage(
        session,
        name,
        Some(&mut literals),
        Some(&mut context.constant_types),
    );
    context.parameter_values = literals.into();
    context.constant_types_bound = true;
}

/// Remove enclosing layouts as well as constant types when entering a class
/// method. A class parameter with no semantic type (such as `$`) cannot fall
/// back to a module variable or parameter of the same name.
fn extend_body_constant_types<'a>(
    dimensions: &mut PackedDimensions,
    env: &HashMap<String, Option<i128>>,
    aliases: impl Iterator<Item = &'a str>,
    bindings: &HashMap<String, semantic_types::ConstantType>,
    nonconstant_members: &HashSet<String>,
) {
    let aliases: Vec<&str> = aliases.collect();
    let prefix = crate::ast::parameters::unbounded_parameter_marker("");
    for name in aliases
        .iter()
        .copied()
        .chain(env.keys().filter_map(|key| key.strip_prefix(&prefix)))
        .chain(nonconstant_members.iter().map(String::as_str))
    {
        dimensions.remove(name);
    }
    extend_constant_types(
        &mut dimensions.constant_types,
        env,
        aliases.iter().copied(),
        bindings,
        nonconstant_members,
    );
}

/// Apply only the declarations of a class to a visible constant-type map.
/// Hiding a parameter without a supported type must also hide an enclosing one.
fn extend_constant_types<'a>(
    target: &mut impl ConstantTypeTable,
    env: &HashMap<String, Option<i128>>,
    aliases: impl Iterator<Item = &'a str>,
    bindings: &HashMap<String, semantic_types::ConstantType>,
    nonconstant_members: &'a HashSet<String>,
) {
    for name in aliases.chain(nonconstant_members.iter().map(String::as_str)) {
        target.hide_type(name);
    }
    let prefix = crate::ast::parameters::unbounded_parameter_marker("");
    for key in env.keys() {
        if let Some(name) = key.strip_prefix(&prefix) {
            target.hide_type(name);
        }
    }
    target.extend(bindings.iter().map(|(name, ty)| (name.clone(), ty.clone())));
}

/// Constant declaration types of the resolved class and its bases. A derived
/// declaration hides the base binding, independently of its numeric value.
pub(in crate::ast) fn constant_types(
    tree: &AnalysisContext<'_>,
    session: &Session,
    class: &str,
) -> HashMap<String, semantic_types::ConstantType> {
    let imported = scope::imported(tree);
    let mut result = HashMap::default();
    let prefix = format!("{class}::");
    for (name, binding) in &imported.constant_types {
        if let Some(member) = name.strip_prefix(&prefix)
            && !member.contains("::")
        {
            result.insert(member.to_owned(), binding.clone());
        }
    }
    if lookup(session, class).is_none()
        && let Some(scope) = session.foreign.declarations(class)
    {
        extend_constant_types(
            &mut result,
            &scope.env,
            scope.types.keys().map(String::as_str),
            &scope.constant_types,
            &scope.nonconstant_members,
        );
    }
    for specialization in lineage(session, class) {
        for base in &specialization.bases {
            if lookup(session, base).is_none()
                && let Some(scope) = session.foreign.declarations(base)
            {
                extend_constant_types(
                    &mut result,
                    &scope.env,
                    scope.types.keys().map(String::as_str),
                    &scope.constant_types,
                    &scope.nonconstant_members,
                );
            }
        }
        extend_constant_types(
            &mut result,
            &specialization.declared_env,
            specialization.declared_aliases.keys().map(String::as_str),
            &specialization.constant_types,
            &specialization.nonconstant_members,
        );
    }
    result
}

pub(in crate::ast) fn export_constant_types(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
) -> HashMap<String, semantic_types::ConstantType> {
    let mut result = HashMap::default();
    for declaration in super::scope_declarations(tree) {
        for class in super::specializations_of(tree, session, declaration) {
            result.extend(export_constant_types_of(tree, session, &class));
        }
    }
    result
}

/// The constant types [`export_constant_types`] gives class `class`.
pub(in crate::ast) fn export_constant_types_of(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    class: &str,
) -> HashMap<String, semantic_types::ConstantType> {
    constant_types(tree, session, class)
        .into_iter()
        .map(|(member, binding)| (format!("{class}::{member}"), binding))
        .collect()
}

#[cfg(test)]
mod tests {

    use std::path::Path;

    use super::super::super::semantic_types;
    use super::super::super::shared_map::{SharedAliases, SharedEnv};
    use super::super::super::virtual_interfaces::{VirtualInterface, value_type};
    use super::super::super::{AnalysisContext, ConstEnv, Session, TypeAliases};
    use super::spelling;

    #[test]
    fn specialization_sites_follow_the_syntax_across_compilation_and_module_scopes() {
        let tree = crate::source_tree::parse_source(
            "class C #(int N = 1); static function int value(); return N; endfunction endclass
             C#(2) root;
             module A; C#(3) a; initial $display(C#(4)::value()); endmodule
             module B; bit [7:0] v; assign v = 1+2; endmodule",
            Path::new("specialization-sites.sv"),
        )
        .unwrap();
        let file = AnalysisContext::unspecialized(&tree);
        let sites = super::Sites::get(&file);
        let native = file.declarations();
        let mut inside = false;
        let mut outside = false;
        for (i, ty) in native.types.iter().enumerate() {
            let named = matches!(ty.kind, celox_sv_syntax::DataTypeKind::Named(_));
            assert_eq!(sites.named_types.contains(&i), named);
            let enclosed = super::super::enclosing_unit(native, ty.tokens).is_some();
            assert_eq!(sites.units.contains(ty.tokens), enclosed);
            inside |= named && enclosed;
            outside |= named && !enclosed;
        }
        assert!(inside && outside);
        assert!(!sites.parameterized.is_empty());
        assert!(sites.parameterized.len() < native.expressions.len());
        for (i, expr) in native.expressions.iter().enumerate() {
            assert_eq!(
                sites.parameterized.contains(&i),
                matches!(expr.kind, celox_sv_syntax::ExprKind::Parameterized { .. })
            );
        }
        let handles = tree.root_scopes().unwrap();
        assert!(handles.len() >= 2);
        for handle in handles {
            let unit = tree.scoped(handle).unwrap();
            let scoped = AnalysisContext::unspecialized(&unit);
            assert!(std::ptr::eq(sites, super::Sites::get(&scoped)));
        }
    }

    /// A virtual interface type argument is spelled by the semantic type it
    /// was bound to: its interface and modport (IEEE 1800-2023 25.9), so two
    /// modports of one interface name different specializations.
    #[test]
    fn virtual_interface_type_arguments_are_spelled_by_their_semantic_types() {
        let mut table = semantic_types::TyTable::default();
        let mut spelled = |modport: Option<&str>, arguments: &[i128]| {
            let ty = value_type(
                &mut table,
                VirtualInterface::new("bus_if".into(), modport.map(Into::into), arguments.into()),
            );
            spelling(
                &ty,
                &mut table,
                &crate::ast::const_functions::ConstantFunctions::default(),
                &ConstEnv::default(),
            )
        };
        assert_eq!(spelled(None, &[]), "virtual bus_if");
        assert_eq!(spelled(Some("m"), &[]), "virtual bus_if.m");
        // The parameter values of a specialization are part of the type.
        assert_eq!(spelled(None, &[8, 4]), "virtual bus_if#(8, 4)");
        assert_ne!(spelled(None, &[8]), spelled(None, &[16]));
    }

    #[test]
    fn a_class_is_laid_out_again_once_its_scope_records_new_tables() {
        // A class laid out in tables its scope has since replaced, such as
        // those before the scope's constants were all known, is not served
        // again: the scope's new tables lay it out.
        let session = &mut Session::default();
        let tree = crate::source_tree::parse_scope_fixture(
            "module Top; class C; bit [W-1:0] x; endclass endmodule",
            Path::new("relaid-class.sv"),
        )
        .unwrap();
        let module_scope = AnalysisContext::unspecialized(&tree)
            .root_scopes()
            .unwrap()
            .into_iter()
            .find(|handle| {
                handle.unit(tree.declarations()).unwrap().kind == celox_sv_syntax::UnitKind::Module
            })
            .unwrap();
        let tree = tree.scoped(module_scope).unwrap();
        let tree = AnalysisContext::unspecialized(&tree);
        let width = |session: &mut Session, w: i128| {
            let env = SharedEnv::from(ConstEnv::from_iter([("W".to_owned(), w)]));
            super::declare_scopes(&tree, session, &env, &SharedAliases::default());
            let name = session
                .class_declaration_scopes
                .keys()
                .next()
                .unwrap()
                .clone();
            let class = super::super::class(
                &tree,
                session,
                &name,
                &ConstEnv::default(),
                &TypeAliases::default(),
            )
            .unwrap();
            class.properties[0].field.width
        };
        assert_eq!(width(session, 4), 4);
        assert_eq!(width(session, 12), 12);
    }

    #[test]
    fn independent_class_specializations_share_no_design_wide_limit() {
        let mut source = String::from("module Top; class C #(int N = 0); endclass ");
        for n in 0..1030 {
            source.push_str(&format!("C#({n}) h{n}; "));
        }
        source.push_str("endmodule");
        crate::analyze_source(&source, Path::new("many-specializations.sv")).unwrap();
    }

    #[test]
    fn recursively_expanding_body_reports_its_class() {
        let error = crate::analyze_source(
            "module Top;
             class C #(parameter longint N = 0);
               C#(N + 1) left; C#(N - 1) right;
             endclass
             C#(0) root; endmodule",
            Path::new("recursive-specializations.sv"),
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("recursive specialization of class `C`"),
            "{error}"
        );
    }

    #[test]
    fn expanding_foreign_class_properties_report_recursion() {
        let error = crate::analyze_source(
            "package p; class C #(longint N=0); C#(N == 0 ? 0 : N+1) next; endclass endpackage
             module Top; p::C#(1) root; endmodule",
            Path::new("foreign-recursion.sv"),
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("recursive specialization"),
            "{error}"
        );
    }

    #[test]
    fn branching_foreign_class_properties_and_method_signatures_are_declared() {
        crate::analyze_source(
            "package p; class C #(int N=0);
               C#(N > 1 ? N-1 : 0) left;
               function C#(N > 2 ? N-2 : 0) right(); return null; endfunction
             endclass endpackage
             module Top; p::C#(16) root; endmodule",
            Path::new("finite-package-tree.sv"),
        )
        .unwrap();
    }

    #[test]
    fn procedural_typedefs_and_finite_chains_share_body_discovery() {
        crate::analyze_source(
            "module Top; class C #(int N = 0); C#(N > 0 ? N - 1 : 0) next; endclass C#(100) head; endmodule",
            Path::new("finite-specializations.sv"),
        ).unwrap();
        let error = crate::analyze_source(
            "module Top; class C #(longint N = 0); function void f(); typedef C#(N + 1) next_t; endfunction endclass C#(0) root; endmodule",
            Path::new("recursive-typedef.sv"),
        ).unwrap_err();
        assert!(
            matches!(error, crate::AnalyzerError::RecursiveClassSpecialization(_)),
            "{error}"
        );
    }

    #[test]
    fn inheritance_specialization_uses_the_default_thread_stack() {
        std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(|| {
                let mut source = String::from("module Top;");
                for index in 0..16 {
                    source.push_str(&format!(
                        "class Layer{index} #(int N = 0) extends Layer{}#(N + 1); endclass ",
                        index + 1,
                    ));
                }
                source.push_str(
                    "class Layer16 #(int N = 0); localparam int VALUE = N; endclass
                     Layer0#() object; initial $display(Layer0#()::VALUE); endmodule",
                );
                crate::analyze_source(&source, Path::new("deep-class-inheritance.sv")).unwrap();

                let error = crate::analyze_source(
                    "module Top;
                     class Recursive #(int N = 0) extends Recursive#(N + 1); endclass
                     Recursive object; endmodule",
                    Path::new("unbounded-class-inheritance.sv"),
                )
                .unwrap_err()
                .to_string();
                assert!(error.contains("nested more than 64 deep"), "{error}");
                assert!(error.contains("class `Recursive`"), "{error}");
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
