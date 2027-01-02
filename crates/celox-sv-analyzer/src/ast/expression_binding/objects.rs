//! Class object handles (IEEE 1800-2023 clause 8).
//!
//! A property access through a handle becomes an [`ObjectOp`] call that
//! carries the property's layout, and a method call becomes a call of the
//! method's subroutine with the handle as its first argument. Inside a
//! method, unqualified property and method names refer to `this`.

use std::sync::Arc;

use super::*;
use crate::ast::classes::{self, Class, THIS};
use crate::system_functions::ObjectOp;

/// The class `name`, laid out.
pub(in crate::ast) fn class(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    name: &str,
) -> Converted<Arc<Class>> {
    classes::shared_class(
        tree,
        name,
        &dimensions.const_env,
        &dimensions.type_aliases,
        session,
    )
}

/// The class of native expression `id` when it is an object handle, judged
/// before it is bound: a handle variable, an element of an array of
/// handles, or a handle property.
pub(in crate::ast) fn native_class(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Option<String> {
    let ty = expression_types::type_of(tree, session, id, native, dimensions).ok()?;
    expression_types::class_name(&session.types, ty)
}

/// The class of the handles declared shape `shape` holds: of a handle, or of
/// the elements of a fixed-size array of handles (8.4), as its type tells.
/// A shape whose type cannot be formed with the constants of `dimensions`
/// is told by its element type, which a shape keeps across changes of its
/// unpacked dimensions.
pub(in crate::ast) fn shape_class(
    shape: &VariableDimensions,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Option<String> {
    class_of(
        shape,
        &mut session.types,
        &tree.functions,
        &dimensions.const_env,
    )
}

/// [`shape_class`] with the constants of `env`.
fn class_of(
    shape: &VariableDimensions,
    table: &mut semantic_types::TyTable,
    functions: &const_functions::ConstantFunctions,
    env: &ConstEnv,
) -> Option<String> {
    let Some(mut ty) = shape.type_id(table, functions, env) else {
        // A shape whose dimensions are not formed still holds handles of
        // the class of its element type.
        return shape
            .container()
            .is_none()
            .then(|| shape.class_in(table))
            .flatten()
            .map(|class| class.to_string());
    };
    while let semantic_types::TyData::Array {
        kind: semantic_types::ArrayKind::Fixed(_),
        element,
    } = table.data(ty)
    {
        ty = *element;
    }
    expression_types::class_name(table, ty)
}

/// Access depends on the lexical class, not the class of the receiver (8.18).
pub(in crate::ast) fn check_access(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    owner: &str,
    name: &str,
    local: bool,
    protected: bool,
) -> Converted<()> {
    if !local && !protected {
        return Ok(());
    }
    if let Some(scope) = dimensions.class_scope.as_deref() {
        if scope == owner
            || (!local
                && class(tree, session, dimensions, scope)?.derives_from(
                    tree,
                    session,
                    owner,
                    &dimensions.const_env,
                    &dimensions.type_aliases,
                ))
        {
            return Ok(());
        }
    }
    Err(AnalyzerError::InaccessibleClassMember {
        owner: owner.to_owned(),
        name: name.to_owned(),
        visibility: if local { "local" } else { "protected" },
    })
}

/// Reject `h.m`, a select or a method call through a handle `h` that no
/// binder resolved, when the class of `h` declares no member `m` (IEEE
/// 1800-2023 8.5): no property, method, constraint, parameter, local
/// parameter, enumeration label or typedef of that name in its member
/// tables, those of its bases or those of the interface classes it
/// implements. An undeclared name is an error of the source, not a shape
/// the analyzer leaves unsupported. In a chain `h.a.b` whose receiver
/// `h.a` has no class, the first link is checked. A class whose constants
/// and types are not at hand is left to the caller.
pub(in crate::ast) fn check_member_declared(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<()> {
    let ExprKind::Member {
        expression,
        separator,
        name,
    } = &native.expression(ungroup(id, native)).kind
    else {
        return Ok(());
    };
    if separator != "." {
        return Ok(());
    }
    let Some(class_name) = native_class(tree, session, *expression, native, dimensions) else {
        // `h.a.b`: the receiver `h.a` may name no member of the class of
        // `h`, which is the error.
        return check_member_declared(tree, session, *expression, native, dimensions);
    };
    if classes::builtin(&class_name) {
        return Ok(());
    }
    let member = instances::normalize_identifier(&name.spelling);
    let mut pending = vec![class_name.clone()];
    let mut seen = HashSet::default();
    while let Some(current) = pending.pop() {
        if !seen.insert(current.clone()) {
            continue;
        }
        let Ok(class) = class(tree, session, dimensions, &current) else {
            return Ok(());
        };
        match declares(session, &class, &member) {
            Some(false) => {}
            Some(true) | None => return Ok(()),
        }
        pending.extend(class.base.iter().cloned());
        pending.extend(class.interfaces.iter().cloned());
    }
    Err(AnalyzerError::UnknownClassMember {
        class: classes::specializations::generic(session, &class_name),
        name: member,
    })
}

/// Whether `class` itself declares a member `name` (IEEE 1800-2023 8.5),
/// or `None` when its constants and types are not known here.
fn declares(session: &Session, class: &Class, name: &str) -> Option<bool> {
    // A property of unpacked structure type is laid out as its leaves,
    // `s.a`, which its name `s` heads.
    let heads = |path: &str| {
        path == name
            || path
                .strip_prefix(name)
                .is_some_and(|rest| rest.starts_with('.'))
    };
    if class
        .properties
        .iter()
        .any(|property| heads(&property.name))
        || class
            .aggregates
            .iter()
            .any(|aggregate| heads(&aggregate.name))
        || class.statics.iter().any(|property| heads(&property.name))
        || class.method(name).is_some()
        || classes::RANDOMIZATION_HOOKS.contains(&name)
        || class
            .constraints
            .iter()
            .any(|(constraint, _)| constraint == name)
        || class
            .declarations
            .iter()
            .any(|(declared, _)| declared == name)
    {
        return Some(true);
    }
    // Parameters, local parameters, enumeration labels and typedefs: those
    // of the specialization this scope made, or of a package's class.
    if let Some(specialization) = classes::specializations::lookup(session, &class.name)
        .or_else(|| session.foreign.specialization(&class.name))
    {
        return Some(
            specialization.declared_env.contains_key(name)
                || specialization.declared_aliases.contains_key(name)
                || specialization.literals.contains_key(name)
                || specialization.constant_types.contains_key(name)
                || specialization.nonconstant_members.contains(name)
                || specialization.hidden.iter().any(|hidden| hidden == name),
        );
    }
    let declarations = session.foreign.declarations(&class.name)?;
    Some(
        declarations.env.contains_key(name)
            || declarations.types.contains_key(name)
            || declarations.literals.contains_key(name)
            || declarations.constant_types.contains_key(name)
            || declarations.nonconstant_members.contains(name),
    )
}

/// The class whose method is being bound, whose properties and methods
/// unqualified names may refer to.
pub(in crate::ast) fn scope_class(dimensions: &PackedDimensions) -> Option<String> {
    dimensions.class_scope.clone()
}

/// The base of the scope class, which `super` refers to inside a method that
/// has an object (IEEE 1800-2023 8.15).
pub(in crate::ast) fn super_class(
    tree: &AnalysisContext<'_>,
    dimensions: &PackedDimensions,
    session: &mut Session,
) -> Option<String> {
    dimensions.get(THIS)?;
    class(tree, session, dimensions, &scope_class(dimensions)?)
        .ok()?
        .base
        .clone()
}

/// Both `super` and `this.super` select the base class on the enclosing
/// method's `this` (IEEE 1800-2023 8.15, A.8.4).
pub(in crate::ast) fn is_super(id: ExprId, native: &Declarations) -> bool {
    match &native.expression(ungroup(id, native)).kind {
        ExprKind::Name(name) => name.spelling == "super",
        ExprKind::Member {
            expression,
            separator,
            name,
        } if separator == "." && name.spelling == "super" => {
            matches!(&native.expression(*expression).kind, ExprKind::Name(root) if root.spelling == THIS)
        }
        _ => false,
    }
}

/// The class that native expression `id` names, as the scope of `C::name`:
/// a class, or the specialization that a parameter value assignment or the
/// defaults of a parameterized class make (IEEE 1800-2023 8.25.1).
pub(in crate::ast) fn named_class(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<String>> {
    let (name, arguments) = match &native.expression(ungroup(id, native)).kind {
        // A class of a package, `p::C` (IEEE 1800-2023 26.3).
        ExprKind::Member {
            expression,
            separator,
            name,
        } if separator == "::" => {
            let ExprKind::Name(package) = &native.expression(*expression).kind else {
                // A type of a class scope that is itself qualified or
                // specialized, `p::C::T` or `C#(int)::T` (8.23).
                return Ok(
                    match named_class(tree, session, *expression, native, dimensions)? {
                        Some(scope_class) => classes::specializations::member_type(
                            tree,
                            session,
                            &scope_class,
                            &instances::normalize_identifier(&name.spelling),
                        )
                        .and_then(|ty| ty.class_in(&session.types).map(|class| class.to_string())),
                        None => None,
                    },
                );
            };
            let scope_name = instances::normalize_identifier(&package.spelling);
            let member_name = instances::normalize_identifier(&name.spelling);
            if let Some(scope_class) = dimensions
                .type_aliases
                .get(&scope_name)
                .and_then(|ty| ty.class_in(&session.types).map(|class| class.to_string()))
                .or_else(|| classes::resolve(tree, session, &scope_name))
                && let Some(ty) =
                    classes::specializations::member_type(tree, session, &scope_class, &member_name)
                && let Some(class) = ty.class_in(&session.types)
            {
                return Ok(Some(class.to_string()));
            }
            let class = scope::qualified_name(tree, &scope_name, &member_name);
            // A typedef of the package may name a class or a specialization.
            if let Some(aliased) = dimensions
                .type_aliases
                .get(&class)
                .and_then(|ty| ty.class_in(&session.types).map(|class| class.to_string()))
            {
                return Ok(Some(aliased));
            }
            if classes::handle_type(tree, session, &class).is_some() {
                return Ok(Some(class));
            }
            // Inside its package, `p::C` is a name of the package itself,
            // whose classes are declared under their qualified names.
            return Ok(classes::resolve(tree, session, &class)
                .filter(|class| classes::handle_type(tree, session, class).is_some()));
        }
        ExprKind::Name(name) => (instances::normalize_identifier(&name.spelling), None),
        ExprKind::Parameterized {
            expression,
            arguments,
        } => match &native.expression(*expression).kind {
            ExprKind::Name(name) => (
                instances::normalize_identifier(&name.spelling),
                Some(&arguments[..]),
            ),
            ExprKind::Member {
                expression,
                separator,
                name,
            } if separator == "::" => {
                let ExprKind::Name(package) = &native.expression(*expression).kind else {
                    return Ok(None);
                };
                (
                    format!(
                        "{}::{}",
                        instances::normalize_identifier(&package.spelling),
                        instances::normalize_identifier(&name.spelling)
                    ),
                    Some(&arguments[..]),
                )
            }
            _ => return Ok(None),
        },
        _ => return Ok(None),
    };
    if dimensions.get(&name).is_some() {
        return Ok(None);
    }
    // Inside a parameterized class and its out-of-block methods, its name
    // alone refers to the specialization.
    if arguments.is_none()
        && let Some(class) = dimensions
            .type_aliases
            .get(&classes::specializations::scope_key(&name))
            .or_else(|| {
                // A class of a package is declared under its qualified name.
                let class = classes::resolve(tree, session, &name)?;
                dimensions
                    .type_aliases
                    .get(&classes::specializations::scope_key(&class))
            })
            .or_else(|| dimensions.type_aliases.get(&name))
            .and_then(|ty| ty.class_in(&session.types).map(|class| class.to_string()))
    {
        return Ok(Some(class));
    }
    let Some(name) = classes::resolve(tree, session, &name) else {
        return Ok(None);
    };
    if !classes::is_parameterized(tree, session, &name) {
        if arguments.is_some_and(|arguments| !arguments.is_empty()) {
            return Err(unsupported(format!(
                "parameter value assignment of class `{name}`, which has no parameters"
            )));
        }
        return Ok(Some(name));
    }
    // Elsewhere a parameterized class needs a specialization, `C#()` for
    // the default one.
    let Some(arguments) = arguments else {
        return Err(AnalyzerError::UnspecializedClassScope { class: name });
    };
    classes::specializations::specialize(tree, session, &name, arguments, dimensions).map(Some)
}

/// The value of the class parameter that native expression `id` names,
/// `h.p` or `C::p` (IEEE 1800-2023 8.25), as a literal.
pub(in crate::ast) fn class_parameter(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<Expr>> {
    let ExprKind::Member {
        expression,
        separator,
        name,
    } = &native.expression(ungroup(id, native)).kind
    else {
        return Ok(None);
    };
    let class = match separator.as_str() {
        "." => native_class(tree, session, *expression, native, dimensions),
        "::" => named_class(tree, session, *expression, native, dimensions)?,
        _ => None,
    };
    let Some(class) = class else {
        return Ok(None);
    };
    let member = instances::normalize_identifier(&name.spelling);
    if let Some(value) = classes::specializations::parameter(session, &class, &member) {
        return Ok(Some(value));
    }
    // `C::p` of a class without parameter ports that nothing has made yet,
    // as when a typedef of its package names one of its constants before
    // any declaration uses the class: `p` is a constant of the class itself
    // (8.25), which its only specialization holds.
    let declares = |tree: &AnalysisContext<'_>, session: &mut Session| {
        classes::declaration(tree, session, &class).is_some_and(|declaration| {
            declaration
                .parameter_ports
                .iter()
                .chain(&declaration.parameters)
                .flat_map(|id| &tree.declarations().parameter_declaration(*id).parameters)
                .any(|parameter| {
                    instances::normalize_identifier(&parameter.name.spelling) == member
                })
        })
    };
    if separator == "::"
        && !classes::is_parameterized(tree, session, &class)
        && declares(tree, session)
    {
        let made = classes::specializations::specialize(tree, session, &class, &[], dimensions)?;
        return Ok(classes::specializations::parameter(session, &made, &member));
    }
    Ok(None)
}

/// The variable of the static property that native expression `id` names:
/// `h.p` or `C::p` (IEEE 1800-2023 8.9, 8.23). An unqualified name inside a
/// method of the class is renamed to it where the method's scope begins.
pub(in crate::ast) fn static_property(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<String>> {
    Ok(
        static_property_declaration(tree, session, id, native, dimensions)?
            .map(|property| property.variable),
    )
}

/// The static property that native expression `id` names, `h.p` or `C::p`,
/// as its class declares it.
pub(in crate::ast) fn static_property_declaration(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<classes::StaticProperty>> {
    let ExprKind::Member {
        expression,
        separator,
        name,
    } = &native.expression(ungroup(id, native)).kind
    else {
        return Ok(None);
    };
    let class_name = match separator.as_str() {
        "." => native_class(tree, session, *expression, native, dimensions),
        "::" => named_class(tree, session, *expression, native, dimensions)?,
        _ => None,
    };
    let Some(class_name) = class_name else {
        return Ok(None);
    };
    if classes::builtin(&class_name) {
        return Ok(None);
    }
    let class = class(tree, session, dimensions, &class_name)?;
    // The member the name denotes, which an instance property of a derived
    // class hides as a static one does (8.14).
    let Some(classes::Member::Static(index)) =
        class.member(&instances::normalize_identifier(&name.spelling))
    else {
        return Ok(None);
    };
    let property = &class.statics[index];
    check_access(
        tree,
        session,
        dimensions,
        &property.owner,
        &property.name,
        property.local,
        property.protected,
    )?;
    Ok(Some(property.clone()))
}

/// The class of the handle that the static property native expression `id`
/// names holds, `h.p` or `C::p`.
fn static_property_class(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<String>> {
    Ok(static_property_type(tree, id, native, dimensions, session)?
        .and_then(|ty| ty.class_in(&session.types).map(|class| class.to_string())))
}

/// The type of the static property that native expression `id` names,
/// `h.p` or `C::p`.
pub(in crate::ast) fn static_property_type(
    tree: &AnalysisContext<'_>,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
    session: &mut Session,
) -> Converted<Option<Type>> {
    let ExprKind::Member {
        expression,
        separator,
        name,
    } = &native.expression(ungroup(id, native)).kind
    else {
        return Ok(None);
    };
    let class_name = match separator.as_str() {
        "." => native_class(tree, session, *expression, native, dimensions),
        "::" => named_class(tree, session, *expression, native, dimensions)?,
        _ => None,
    };
    let Some(class_name) = class_name else {
        return Ok(None);
    };
    Ok(class(tree, session, dimensions, &class_name)?
        .static_property(&instances::normalize_identifier(&name.spelling))
        .map(|property| property.r#type.clone()))
}

/// The type of property `member` of class `owner`, an instance property
/// read through `receiver` or a static one.
pub(in crate::ast) fn member_type(
    tree: &AnalysisContext<'_>,
    dimensions: &PackedDimensions,
    owner: &str,
    member: &str,
    receiver: Option<ExprId>,
    session: &mut Session,
) -> Option<Type> {
    if let Some((property, _)) =
        property_in(tree, session, dimensions, owner, member, receiver).ok()?
    {
        return Some(property.r#type);
    }
    class(tree, session, dimensions, owner)
        .ok()?
        .static_property(member)
        .map(|property| property.r#type.clone())
}

/// The property that native expression `id` names, `h.p` or an unqualified
/// `p` inside a method of its class, with the receiver: the expression of
/// the handle, or `None` for the enclosing method's `this`.
/// Reject a write of `property` unless it is writable here: a constant
/// property is written only by the initializer of its declaration or,
/// without one, in the constructor of its class (IEEE 1800-2023 8.19), and
/// an embedded covergroup only in that constructor (19.4).
pub(in crate::ast) fn check_writable(
    property: &classes::Property,
    dimensions: &PackedDimensions,
    table: &semantic_types::TyTable,
) -> Converted<()> {
    // An embedded covergroup is assigned in the constructor of its class
    // alone (IEEE 1800-2023 19.4). A property of a covergroup type that a
    // scope declares is a handle like any other.
    if crate::ast::covergroups::embedded_property(property, table)
        && !(dimensions.constructor
            && dimensions.class_scope.as_deref() == Some(property.owner.as_str()))
    {
        return Err(AnalyzerError::CovergroupAssignment {
            owner: property.owner.clone(),
            name: property.name.clone(),
        });
    }
    if property.constant
        && !(property.initializer.is_none()
            && dimensions.constructor
            && dimensions.class_scope.as_deref() == Some(property.owner.as_str()))
    {
        return Err(AnalyzerError::ConstPropertyAssignment {
            owner: property.owner.clone(),
            name: property.name.clone(),
        });
    }
    Ok(())
}

pub(in crate::ast) fn property(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<(classes::Property, Option<ExprId>)>> {
    let Some((class, name, receiver)) = member_chain(tree, session, id, native, dimensions)? else {
        return Ok(None);
    };
    property_of(tree, session, dimensions, &class, &name, receiver)
}

/// The instance property `name` of class `class_name`, read through
/// `receiver` as [`property`] returns it.
fn property_in(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    class_name: &str,
    name: &str,
    receiver: Option<ExprId>,
) -> Converted<Option<(classes::Property, Option<ExprId>)>> {
    if classes::builtin(class_name) {
        return Ok(None);
    }
    let class = class(tree, session, dimensions, class_name)?;
    property_of(tree, session, dimensions, &class, name, receiver)
}

/// The instance property `name` of `class`, read through `receiver` as
/// [`property`] returns it.
fn property_of(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    class: &Class,
    name: &str,
    receiver: Option<ExprId>,
) -> Converted<Option<(classes::Property, Option<ExprId>)>> {
    let Some(property) = class.property(name) else {
        if let Some(property) = class.static_property(name) {
            check_access(
                tree,
                session,
                dimensions,
                &property.owner,
                &property.name,
                property.local,
                property.protected,
            )?;
        }
        return Ok(None);
    };
    check_access(
        tree,
        session,
        dimensions,
        &property.owner,
        &property.name,
        property.local,
        property.protected,
    )?;
    if receiver.is_none() && dimensions.get(THIS).is_none() {
        return Err(unsupported(format!(
            "non-static property `{}` in a static method",
            property.name
        )));
    }
    Ok(Some((property.clone(), receiver)))
}

/// The property of unpacked structure type, or member of one, that native
/// expression `id` names, with the receiver as for [`property`].
pub(in crate::ast) fn aggregate_property(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<(classes::AggregateProperty, Arc<Class>, Option<ExprId>)>> {
    let Some((class, name, receiver)) = member_chain(tree, session, id, native, dimensions)? else {
        return Ok(None);
    };
    let Some(aggregate) = class.aggregate(&name).cloned() else {
        return Ok(None);
    };
    check_access(
        tree,
        session,
        dimensions,
        &aggregate.owner,
        &aggregate.name,
        aggregate.local,
        aggregate.protected,
    )?;
    if receiver.is_none() && dimensions.get(THIS).is_none() {
        return Err(unsupported(format!(
            "non-static property `{}` in a static method",
            aggregate.name
        )));
    }
    Ok(Some((aggregate, class, receiver)))
}

/// The flat value of property `aggregate` of `class` in the object
/// `handle`: the concatenation of its leaf properties.
pub(in crate::ast) fn aggregate_load(
    aggregate: &classes::AggregateProperty,
    class: &Class,
    handle: &Expr,
    table: &semantic_types::TyTable,
) -> Converted<Expr> {
    let parts = aggregate_parts(aggregate, class, handle, table)?;
    // Each member is read through the receiver, so it must not change: a
    // subroutine call, pop or `$urandom` would be made once per member.
    if (parts.len() > 1 || matches!(parts.first(), Some(Expr::Concat(_))))
        && inlining::effectful(handle)
    {
        return Err(unsupported(
            "whole unpacked structure property read through a receiver with a side effect",
        ));
    }
    Ok(Expr::Concat(parts))
}

/// Leaf expressions for an aggregate read or a destination whose owner
/// will be captured once before the individual fields are updated.
pub(in crate::ast) fn aggregate_parts(
    aggregate: &classes::AggregateProperty,
    class: &Class,
    handle: &Expr,
    table: &semantic_types::TyTable,
) -> Converted<Vec<Expr>> {
    let leaves = aggregate
        .r#type
        .unpacked_struct_in(table)
        .expect("an unpacked structure property")
        .leaves();
    leaves
        .iter()
        .map(|leaf| {
            let property = class
                .property(&leaf.name(&aggregate.name))
                .ok_or_else(|| unsupported("unpacked structure property member"))?;
            let value = load(property, handle.clone());
            Ok(match &property.storage {
                Some(storage) => storage.record_array().read(&value.into()).into(),
                None => value,
            })
        })
        .collect()
}

/// The class, property path and receiver of `h.p`, `h.p.m`, or an
/// unqualified `p`/`p.m` inside a method of its class. A path names a
/// member of a property of unpacked structure type.
fn member_chain(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<(Arc<Class>, String, Option<ExprId>)>> {
    let mut names = Vec::new();
    let mut current = ungroup(id, native);
    let (class_name, receiver) = loop {
        match &native.expression(current).kind {
            ExprKind::Member {
                expression,
                separator,
                name,
            } if separator == "." => {
                names.push(instances::normalize_identifier(&name.spelling));
                if let Some(class) = native_class(tree, session, *expression, native, dimensions) {
                    break (
                        class,
                        (!is_super(*expression, native)).then_some(*expression),
                    );
                }
                current = ungroup(*expression, native);
            }
            ExprKind::Name(name) => {
                let name = instances::normalize_identifier(&name.spelling);
                if dimensions.get(&name).is_some() {
                    return Ok(None);
                }
                names.push(name);
                match scope_class(dimensions) {
                    Some(class) => break (class, None),
                    None => return Ok(None),
                }
            }
            _ => return Ok(None),
        }
    };
    names.reverse();
    // A process or event handle has no properties (IEEE 1800-2023 9.7,
    // 15.5).
    if classes::builtin(&class_name) {
        return Ok(None);
    }
    Ok(Some((
        class(tree, session, dimensions, &class_name)?,
        names.join("."),
        receiver,
    )))
}

/// The handle of the object that `receiver` of [`property`] refers to.
pub(in crate::ast) fn receiver(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    receiver: Option<ExprId>,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    match receiver {
        Some(receiver) => bind_value(receiver, native, tree, session, dimensions, None),
        None => Ok(this()),
    }
}

/// A read of property `property` of the object `handle`.
pub(in crate::ast) fn load(property: &classes::Property, handle: Expr) -> Expr {
    classes::object_call(ObjectOp::Load(property.field), vec![handle])
}

/// The unqualified name `name` inside a method of the scope class, when it
/// names one of its properties: a read through `this`.
pub(in crate::ast) fn unqualified_property(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    name: &str,
) -> Converted<Option<Expr>> {
    if dimensions.get(name).is_some() {
        return Ok(None);
    }
    let Some(class_name) = scope_class(dimensions) else {
        return Ok(None);
    };
    if classes::builtin(&class_name) {
        return Ok(None);
    }
    let class = class(tree, session, dimensions, &class_name)?;
    let Some(property) = class.property(name) else {
        if let Some(property) = class.static_property(name) {
            check_access(
                tree,
                session,
                dimensions,
                &property.owner,
                &property.name,
                property.local,
                property.protected,
            )?;
        }
        return Ok(None);
    };
    check_access(
        tree,
        session,
        dimensions,
        &property.owner,
        &property.name,
        property.local,
        property.protected,
    )?;
    if dimensions.get(THIS).is_none() {
        return Err(unsupported(format!(
            "non-static property `{name}` in a static method"
        )));
    }
    Ok(Some(load(property, this())))
}

/// The object a method is called on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ast) enum Receiver {
    /// The object of a handle expression.
    Handle(ExprId),
    /// The object of the enclosing method.
    This,
    /// None: a static method (IEEE 1800-2023 8.10).
    Static,
}

/// The method that native callee expression `id` names: through a handle
/// (`h.m`), `this.m`, `super.m`, `C::m`, or unqualified inside a method.
/// Returns the method's subroutine, the names of its formals, and the object
/// it is called on. A virtual method is called through its dispatcher,
/// except as `super.m`, which names the base's implementation (IEEE
/// 1800-2023 8.15, 8.20).
pub(in crate::ast) fn method(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<(String, Vec<Option<String>>, Receiver)>> {
    method_named(tree, session, id, native, dimensions, false)
}

/// The method that native expression `id` calls: the callee of a call
/// `c(...)`, or, as [`method`] resolves it, a method named without its
/// parentheses (13.5.5). Every resolution of a call goes through it, since
/// only a call knows that the name of the enclosing method `m` in `m(...)`
/// calls the method, where `m` alone is its result variable (IEEE 1800-2023
/// 13.4.1).
pub(in crate::ast) fn call_method(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<(String, Vec<Option<String>>, Receiver)>> {
    match &native.expression(ungroup(id, native)).kind {
        ExprKind::Call { expression, .. } => {
            method_named(tree, session, *expression, native, dimensions, true)
        }
        _ => method(tree, session, id, native, dimensions),
    }
}

/// The callee of call native expression `id`, or `id` itself when it is
/// not a call.
pub(in crate::ast) fn callee(id: ExprId, native: &Declarations) -> ExprId {
    match &native.expression(ungroup(id, native)).kind {
        ExprKind::Call { expression, .. } => *expression,
        _ => id,
    }
}

/// Whether unqualified `name` inside a method names a method of its class
/// rather than a declaration that hides it: a call of the enclosing method
/// by its name calls it, though the name alone is its result variable
/// (IEEE 1800-2023 13.4.1).
fn names_method(dimensions: &PackedDimensions, name: &str, called: bool) -> bool {
    (called && dimensions.method_name.as_deref() == Some(name)) || dimensions.get(name).is_none()
}

fn method_named(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
    called: bool,
) -> Converted<Option<(String, Vec<Option<String>>, Receiver)>> {
    let mut through_super = false;
    let (class_name, method_name, receiver) = match &native.expression(ungroup(id, native)).kind {
        ExprKind::Member {
            expression,
            separator,
            name,
        } if separator == "." => match native_class(tree, session, *expression, native, dimensions)
        {
            Some(class) if is_super(*expression, native) => {
                through_super = true;
                (class, name, Receiver::This)
            }
            Some(class) => (class, name, Receiver::Handle(*expression)),
            // A task or function of the interface instance a virtual
            // interface denotes (IEEE 1800-2023 25.9), which takes the
            // handle as a method takes its object.
            None => {
                return Ok(virtual_interfaces::method(
                    tree,
                    session,
                    *expression,
                    &instances::normalize_identifier(&name.spelling),
                    native,
                    dimensions,
                )?
                .map(|(name, formals)| (name, formals, Receiver::Handle(*expression))));
            }
        },
        ExprKind::Member {
            expression,
            separator,
            name,
        } if separator == "::" => {
            match named_class(tree, session, *expression, native, dimensions)? {
                Some(class) => (class, name, Receiver::Static),
                None => return Ok(None),
            }
        }
        ExprKind::Name(name) => {
            let normalized = instances::normalize_identifier(&name.spelling);
            if !names_method(dimensions, &normalized, called) {
                return Ok(None);
            }
            match scope_class(dimensions) {
                Some(class) => (class, name, Receiver::This),
                None => return Ok(None),
            }
        }
        _ => return Ok(None),
    };
    let method_name = instances::normalize_identifier(&method_name.spelling);
    if !called
        && matches!(
            &native.expression(ungroup(id, native)).kind,
            ExprKind::Name(_)
        )
        && !classes::builtin(&class_name)
    {
        let layout = class(tree, session, dimensions, &class_name)?;
        if layout.member_hides_method(&method_name)
            || constant_hides_method(session, &layout, &method_name)
            || (layout.method(&method_name).is_none()
                && dimensions.const_env.contains_key(&method_name))
        {
            return Ok(None);
        }
    }
    method_of(
        tree,
        session,
        dimensions,
        &class_name,
        &method_name,
        receiver,
        through_super,
    )
}

/// Whether a constant (`parameter`, `localparam`, or `enum` member) declared
/// in a more derived class of `layout`'s lineage hides any inherited method
/// named `name` (IEEE 1800-2023 8.14, 8.23).
fn constant_hides_method(session: &Session, layout: &Class, name: &str) -> bool {
    let method_owner = layout.method(name).map(|method| method.owner.as_str());
    for owner in &layout.lineage {
        if method_owner == Some(owner.as_str()) {
            return false;
        }
        if classes::specializations::lookup(session, owner).is_some_and(|spec| {
            spec.declared_env.contains_key(name) || spec.literals.contains_key(name)
        }) {
            return true;
        }
        if let Some(decl) = session.foreign.declarations(owner)
            && (decl.env.contains_key(name) || decl.literals.contains_key(name))
        {
            let inherited_from_method_owner = method_owner
                .and_then(|base| session.foreign.declarations(base))
                .is_some_and(|base| {
                    base.env.contains_key(name) || base.literals.contains_key(name)
                });
            if !inherited_from_method_owner {
                return true;
            }
        }
    }
    false
}

/// The method `method_name` of class `class_name` called on `receiver`, as
/// [`method`] returns it; `through_super` for a call as `super.m`.
pub(in crate::ast) fn method_of(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    class_name: &str,
    method_name: &str,
    receiver: Receiver,
    through_super: bool,
) -> Converted<Option<(String, Vec<Option<String>>, Receiver)>> {
    if classes::builtin(class_name) {
        return Ok(None);
    }
    let class = class(tree, session, dimensions, class_name)?;
    if method_name == "new" {
        return match receiver {
            // `C::new` is a constructor call, see [`constructor`].
            Receiver::Static => Ok(None),
            _ => Err(unsupported(
                "`super.new` that is not the first statement of a constructor",
            )),
        };
    }
    if class.member_hides_method(method_name) || constant_hides_method(session, &class, method_name)
    {
        return Ok(None);
    }
    // Explicit calls to pre_randomize and post_randomize are non-virtual
    // (IEEE 1800-2023 18.6.2). A user implementation, including an inherited
    // one, follows ordinary method resolution below. Otherwise the root
    // supplies an empty implementation, including for a call via super.
    let default_hook =
        classes::RANDOMIZATION_HOOKS.contains(&method_name) && class.method(method_name).is_none();
    if default_hook
        || matches!(
            method_name,
            "randomize" | "srandom" | "get_randstate" | "set_randstate"
        )
    {
        if receiver == Receiver::Static
            || (receiver == Receiver::This && dimensions.get(THIS).is_none())
        {
            return Err(unsupported(
                "class randomization requires an object receiver",
            ));
        }
        if method_name == "randomize" {
            class.check_randomize(&session.types)?;
        }
        let owner = if default_hook {
            class
                .lineage
                .last()
                .expect("a class belongs to its own lineage")
                .as_str()
        } else {
            class_name
        };
        let formals = if default_hook || method_name == "get_randstate" {
            Vec::new()
        } else {
            vec![None]
        };
        return Ok(Some((
            Class::subroutine_name(owner, method_name),
            formals,
            receiver,
        )));
    }
    let Some(method) = class.method(method_name) else {
        return Ok(None);
    };
    check_access(
        tree,
        session,
        dimensions,
        &method.owner,
        &method.name,
        method.qualifiers.local,
        method.qualifiers.protected,
    )?;
    if through_super && method.is_pure() {
        return Err(unsupported(format!(
            "pure virtual method `{}` called through `super`",
            method.name
        )));
    }
    let receiver = if method.qualifiers.is_static {
        Receiver::Static
    } else {
        match receiver {
            Receiver::This if dimensions.get(THIS).is_none() => {
                return Err(unsupported(format!(
                    "non-static method `{}` called from a static method",
                    method.name
                )));
            }
            Receiver::Static => {
                return Err(unsupported(format!(
                    "non-static method `{}` called through its class scope",
                    method.name
                )));
            }
            receiver => receiver,
        }
    };
    let formals = method.formals.clone();
    let subroutine = if method.is_virtual && !through_super && receiver != Receiver::Static {
        Class::dispatcher_name(&method.owner, &method.name)
    } else {
        Class::subroutine_name(&method.owner, &method.name)
    };
    Ok(Some((subroutine, formals, receiver)))
}

/// The callee and arguments of native expression `id` when it calls a
/// method: `h.m(...)`, or `h.m` with its empty parentheses omitted (IEEE
/// 1800-2023 13.5.5).
pub(in crate::ast) fn method_call<'a>(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &'a Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<(ExprId, &'a [celox_sv_syntax::Argument])>> {
    let (callee, arguments) = match &native.expression(id).kind {
        ExprKind::Call {
            expression,
            arguments,
        } => (*expression, arguments.as_slice()),
        ExprKind::Member { .. } => (id, &[][..]),
        ExprKind::Name(name) if !name.spelling.starts_with('$') => (id, &[][..]),
        _ => return Ok(None),
    };
    Ok(call_method(tree, session, id, native, dimensions)?.map(|_| (callee, arguments)))
}

/// Check that the handle native expression `id` evaluates to may be
/// assigned to a variable of class `target`: its class derives from or
/// implements `target`, or it is `null` or of a class not known before
/// binding (IEEE 1800-2023 8.16, 8.26.5), by [`assignments::check_assign`].
pub(in crate::ast) fn check_assignment(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
    target: &str,
    context: impl Fn() -> String,
) -> Converted<()> {
    let target = classes::handle_type_id(&mut session.types, target);
    assignments::check_assign(tree, session, id, native, dimensions, target, context)
}

/// Whether class `class_name` derives from or implements `ancestor`.
pub(in crate::ast) fn derives_from(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    class_name: &str,
    ancestor: &str,
) -> Converted<bool> {
    if class_name == ancestor {
        return Ok(true);
    }
    if classes::builtin(class_name) || classes::builtin(ancestor) {
        return Ok(false);
    }
    Ok(class(tree, session, dimensions, class_name)?.derives_from(
        tree,
        session,
        ancestor,
        &dimensions.const_env,
        &dimensions.type_aliases,
    ))
}

/// A `$cast(destination, source)` whose destination is a class handle
/// (IEEE 1800-2023 8.16).
pub(in crate::ast) enum Cast {
    /// A call of the destination class's [`Class::cast_name`] subroutine
    /// with the destination and the source.
    Call {
        name: String,
        destination: ExprId,
        source: ExprId,
    },
    /// The source's class is neither assignment nor cast compatible with
    /// the destination's, so the cast fails whatever the source's value.
    Fails,
}

/// The `$cast` with `arguments` when its destination is a variable or an
/// array element of a class handle type.
pub(in crate::ast) fn cast(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    arguments: &[celox_sv_syntax::Argument],
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<Cast>> {
    let [destination, source] = arguments else {
        return Ok(None);
    };
    let (Some(destination), Some(source), None, None) = (
        destination.value,
        source.value,
        &destination.name,
        &source.name,
    ) else {
        return Ok(None);
    };
    // A class property is cast to through a hidden handle, see
    // `BodyBuilder::cast_to_property`, where its body can hold one.
    if native_class(tree, session, destination, native, dimensions).is_some()
        && property(tree, session, destination, native, dimensions)?.is_some()
    {
        return Err(unsupported("`$cast` to a class property"));
    }
    cast_to(tree, session, destination, source, native, dimensions)
}

/// The `$cast` of handle `source` to `destination`, a class handle of any
/// kind of variable, element or property.
pub(in crate::ast) fn cast_to(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    destination: ExprId,
    source: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<Cast>> {
    let Some(target) = native_class(tree, session, destination, native, dimensions) else {
        return Ok(None);
    };
    let target_class = class(tree, session, dimensions, &target)?;
    // The source's class may be a base of the destination's, or an interface
    // class, whose object the call checks; any other class's cannot be
    // assigned (8.16).
    if let Some(source_class) = native_class(tree, session, source, native, dimensions)
        && source_class != target
    {
        // A process or event handle casts only to its own class.
        let castable = !classes::builtin(&source_class) && !classes::builtin(&target) && {
            let (env, aliases) = (&dimensions.const_env, &dimensions.type_aliases);
            let source_type = class(tree, session, dimensions, &source_class)?
                .record_lineage(tree, session, env, aliases);
            let target_type = target_class.record_lineage(tree, session, env, aliases);
            session.types.castable(source_type, target_type).is_ok()
        };
        if !castable {
            return Ok(Some(Cast::Fails));
        }
    }
    Ok(Some(Cast::Call {
        name: Class::cast_name(&target),
        destination,
        source,
    }))
}

/// The receiver of an unqualified method call inside a method.
pub(in crate::ast) fn this() -> Expr {
    Expr::Ident(THIS.into())
}

/// The constructor call that native expression `id` makes when it is `new`,
/// `new(args)`, `C::new` or `C::new(args)`, the plain forms creating an
/// object of class `class_name` (IEEE 1800-2023 8.7, 8.8). The call
/// allocates the object and passes it to the constructor, which initializes
/// it and returns it.
pub(in crate::ast) fn constructor(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
    class_name: &str,
) -> Converted<Option<Expr>> {
    constructor_on(tree, session, id, native, dimensions, class_name, None)
}

/// A constructor on assignment to a property. An embedded covergroup
/// belongs to the object selected by the left-hand side (19.4).
pub(in crate::ast) fn constructor_on(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
    class_name: &str,
    parent: Option<&Expr>,
) -> Converted<Option<Expr>> {
    // `new h` copies the properties of the object of `h` into a new object
    // of its class; handles are copied, not the objects they refer to (IEEE
    // 1800-2023 8.12).
    if let ExprKind::Copy(source) = &native.expression(ungroup(id, native)).kind {
        if crate::ast::covergroups::is_class(class_name) {
            return Err(unsupported(
                "covergroup shallow copy with new (IEEE 1800-2023 8.12, 19.3)",
            ));
        }
        if classes::builtin(class_name) {
            return Err(unsupported("copying a process or event with new"));
        }

        let source_class = match native_class(tree, session, *source, native, dimensions) {
            Some(class) => Some(class),
            None => static_property_class(tree, session, *source, native, dimensions)?,
        };
        let Some(source_class) = source_class else {
            return Err(unsupported(
                "shallow copy of a value that is not a class handle",
            ));
        };
        if !derives_from(tree, session, dimensions, &source_class, class_name)? {
            return Err(AnalyzerError::IncompatibleClassHandle {
                context: "shallow copy".to_owned(),
                actual: source_class,
                target: class_name.to_owned(),
            });
        }
        let handle = bind_value(*source, native, tree, session, dimensions, None)?;
        return Ok(Some(classes::object_call(ObjectOp::Copy, vec![handle])));
    }
    let (callee, arguments): (ExprId, &[celox_sv_syntax::Argument]) =
        match &native.expression(ungroup(id, native)).kind {
            ExprKind::Call {
                expression,
                arguments,
            } => (*expression, arguments),
            _ => (id, &[]),
        };
    let class_name = match &native.expression(ungroup(callee, native)).kind {
        ExprKind::Name(name) if name.spelling == "new" => class_name.to_owned(),
        ExprKind::Member {
            expression,
            separator,
            name,
        } if separator == "::" && name.spelling == "new" => {
            match named_class(tree, session, *expression, native, dimensions)? {
                Some(class) => {
                    if !derives_from(tree, session, dimensions, &class, class_name)? {
                        return Err(AnalyzerError::IncompatibleClassHandle {
                            context: format!("`{class}::new`"),
                            actual: class,
                            target: class_name.to_owned(),
                        });
                    }
                    class
                }
                None => return Ok(None),
            }
        }
        _ => return Ok(None),
    };
    if crate::ast::covergroups::is_class(&class_name) {
        return crate::ast::covergroups::construct(
            tree,
            session,
            arguments,
            native,
            dimensions,
            &class_name,
            parent,
        )
        .map(Some);
    }
    if class_name == super::super::semaphores::CLASS {
        return super::super::semaphores::new(tree, session, arguments, native, dimensions)
            .map(Some);
    }
    if super::super::mailboxes::is_class(&class_name) {
        return super::super::mailboxes::new(
            tree,
            session,
            arguments,
            native,
            dimensions,
            &class_name,
        )
        .map(Some);
    }
    if classes::builtin(&class_name) {
        return Err(unsupported("constructing a process or event with new"));
    }
    let class = class(tree, session, dimensions, &class_name)?;
    if let Some(method) = class.method("new") {
        check_access(
            tree,
            session,
            dimensions,
            &method.owner,
            &method.name,
            method.qualifiers.local,
            method.qualifiers.protected,
        )?;
    }
    if class.is_abstract {
        return Err(unsupported(format!(
            "object of abstract class `{class_name}`"
        )));
    }
    let mut args = vec![Some(class.allocation())];
    let (actuals, order) = class.constructor_arguments(arguments)?;
    // The object is the first formal.
    let name = Class::subroutine_name(&class_name, "new");
    for (position, actual) in actuals.into_iter().enumerate() {
        if let Some(value) = actual {
            direct::check_argument(
                &name,
                position + 1,
                position + 1,
                value,
                native,
                tree,
                dimensions,
                session,
            )?;
        }
        let target = super::direct::copied_in_target(dimensions, &name, position + 1);
        args.push(
            actual
                .map(|value| bind_value(value, native, tree, session, dimensions, target))
                .transpose()?,
        );
    }
    Ok(Some(Expr::Call {
        callee: Callee::Subroutine(name),
        args,
        // The allocation is passed first; the actuals are evaluated in the
        // order they are written (13.5.4).
        arg_order: std::iter::once(0)
            .chain(order.into_iter().map(|index| index + 1))
            .collect(),
    }))
}

/// Inline randomization names are resolved in the receiver's class, not in
/// the caller's scope (18.11). Bit zero distinguishes an explicit empty set.
pub(super) fn random_selection(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    name: &str,
    arguments: &[celox_sv_syntax::Argument],
    native: &Declarations,
    inline: bool,
) -> Converted<Expr> {
    let owner = name.strip_suffix("::randomize").expect("randomize method");
    let class = class(tree, session, dimensions, owner)?;
    // A selected property the constraint program cannot hold.
    let mut unsolvable = false;
    let mut bits = vec!['0'; class.properties.len() + class.static_slots.len() + 1];
    if !arguments.is_empty() {
        bits[0] = '1';
    }
    for argument in arguments {
        let id = argument
            .value
            .filter(|_| argument.name.is_none())
            .ok_or_else(|| unsupported("randomize arguments must be member names"))?;
        match &native.expression(ungroup(id, native)).kind {
            ExprKind::Literal(value) if value == "null" && arguments.len() == 1 => {}
            ExprKind::Name(name) => {
                let name = instances::normalize_identifier(&name.spelling);
                let index = match class.member(&name) {
                    Some(classes::Member::Instance(index)) => index,
                    // A static rand property is solved in the object's slot
                    // for it (see `classes::StaticProperty::rand`).
                    Some(classes::Member::Static(index)) => {
                        let property = &class.statics[index];
                        check_access(
                            tree,
                            session,
                            dimensions,
                            &property.owner,
                            &property.name,
                            property.local,
                            property.protected,
                        )?;
                        let slot = class
                            .static_slot(property)
                            .filter(|_| property.rand)
                            .ok_or_else(|| {
                                unsupported(format!(
                                    "randomize argument `{name}`, a static property that is not rand"
                                ))
                            })?;
                        bits[class.slot_bits[slot]] = '1';
                        continue;
                    }
                    Some(classes::Member::Aggregate(_)) | None => {
                        return Err(unsupported(format!(
                            "randomize argument `{name}` is not an instance property"
                        )));
                    }
                };
                let property = &class.properties[index];
                check_random_access(tree, session, dimensions, property)?;
                if property.constant {
                    return Err(unsupported("randomize argument is a const property"));
                }
                // A selected array is random for the call, as a rand one
                // (18.11).
                let array = classes::constraints::random_array(
                    property,
                    tree,
                    session,
                    &dimensions.const_env,
                );
                if (property.field.handle.is_some() && !array)
                    || property.r#type.holds_chandle()
                    || property.r#type.enumeration_in(&session.types).unresolved()
                    || (property.randc && property.cyclic_domain_size(&session.types).is_none())
                {
                    return Err(unsupported(
                        "randomize arguments require integral properties with a supported enum domain",
                    ));
                }
                unsolvable |= !classes::constraints::constrainable(property)
                    && !classes::constraints::independent_wide(property, &session.types)
                    && !array;
                bits[class.property_bits[index]] = '1';
            }
            _ => {
                return Err(unsupported(
                    "randomize arguments must be member names or a single null",
                ));
            }
        }
    }
    // The program of the solver holds only the properties a constraint may
    // name, and would leave another one unchanged. The solver randomizes
    // the call's properties when the call has constraints, or the class of
    // the object it dispatches to (18.6.2): this class or one derived from
    // it.
    if unsolvable
        && (inline
            || class.solved(&session.types)
            || classes::visible_classes(tree, session)
                .into_iter()
                .filter(|name| *name != class.name)
                .any(|name| {
                    self::class(tree, session, dimensions, &name).is_ok_and(|derived| {
                        derived.solved(&session.types)
                            && derived.derives_from(
                                tree,
                                session,
                                &class.name,
                                &dimensions.const_env,
                                &dimensions.type_aliases,
                            )
                    })
                }))
    {
        return Err(unsupported(
            "randomize argument wider than 64 bits under constraints",
        ));
    }
    Ok(Expr::Literal(format!(
        "{}'b{}",
        bits.len(),
        bits.into_iter().rev().collect::<String>()
    )))
}

/// Constraint block modes are independent of member rand_mode and inline constraints (18.9).
pub(in crate::ast) fn constraint_mode_call(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
    allow_set: bool,
) -> Converted<Option<Expr>> {
    let (callee, args) = match &native.expression(ungroup(id, native)).kind {
        ExprKind::Call {
            expression,
            arguments,
        } => (*expression, arguments.as_slice()),
        _ => (id, &[][..]),
    };
    let (owner, block, handle) = match &native.expression(ungroup(callee, native)).kind {
        ExprKind::Member {
            expression,
            separator,
            name,
        } if separator == "." && name.spelling == "constraint_mode" => {
            if let Some(owner) = native_class(tree, session, *expression, native, dimensions) {
                (
                    owner,
                    None,
                    receiver(tree, session, Some(*expression), native, dimensions)?,
                )
            } else {
                match &native.expression(ungroup(*expression, native)).kind {
                    ExprKind::Member {
                        expression: object,
                        separator,
                        name,
                    } if separator == "." => {
                        let Some(owner) = native_class(tree, session, *object, native, dimensions)
                        else {
                            return Ok(None);
                        };
                        (
                            owner,
                            Some(name.spelling.clone()),
                            receiver(tree, session, Some(*object), native, dimensions)?,
                        )
                    }
                    ExprKind::Name(name)
                        if scope_class(dimensions).is_some()
                            && dimensions.get(THIS).is_some()
                            && dimensions.get(&name.spelling).is_none() =>
                    {
                        (
                            scope_class(dimensions).unwrap(),
                            Some(name.spelling.clone()),
                            this(),
                        )
                    }
                    _ => return Ok(None),
                }
            }
        }
        ExprKind::Name(name)
            if name.spelling == "constraint_mode"
                && dimensions.get("constraint_mode").is_none() =>
        {
            let Some(owner) = scope_class(dimensions) else {
                return Ok(None);
            };
            if dimensions.get(THIS).is_none() {
                return Err(unsupported("constraint_mode requires an object receiver"));
            }
            (owner, None, this())
        }
        _ => return Ok(None),
    };
    let class = class(tree, session, dimensions, &owner)?;
    if class.constraints.iter().any(|(_, block)| {
        block
            .as_ref()
            .is_err_and(|reason| reason == "unsupported constraint block form")
    }) {
        return Err(unsupported(
            "constraint_mode for external or static constraint blocks",
        ));
    }
    let index = block
        .map(|name| {
            class
                .constraints
                .iter()
                .position(|(block, _)| *block == name)
                .map(|index| index as u32)
                .ok_or_else(|| unsupported(format!("unknown constraint block {name}")))
        })
        .transpose()?;
    if args.is_empty() {
        let index = index
            .ok_or_else(|| unsupported("constraint_mode getter requires one named constraint"))?;
        return Ok(Some(classes::object_call(
            ObjectOp::ConstraintModeGet(index),
            vec![handle],
        )));
    }
    if !allow_set {
        return Err(unsupported(
            "constraint_mode setter is void and cannot be used as a value",
        ));
    }
    if args.len() != 1 || args[0].name.is_some() || args[0].value.is_none() {
        return Err(unsupported(
            "constraint_mode setter requires one on_off argument",
        ));
    }
    let enabled = bind_value(
        args[0].value.unwrap(),
        native,
        tree,
        session,
        dimensions,
        None,
    )?;
    Ok(Some(classes::object_call(
        ObjectOp::ConstraintModeSet(index),
        vec![handle, enabled],
    )))
}

/// Bind rand_mode's void setter and integer getter separately (18.8).
/// A getter requires one random property; only the setter accepts an object.
/// `h.p.rand_mode()` or `h.p.rand_mode(on_off)` of a static rand property
/// `p`: the variable of the bit that turns it off for every object (see
/// `classes::StaticProperty::rand`), and the argument of the setter.
pub(in crate::ast) fn static_rand_mode(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<(String, Option<ExprId>)>> {
    let (callee, args) = match &native.expression(ungroup(id, native)).kind {
        ExprKind::Call {
            expression,
            arguments,
        } => (*expression, arguments.as_slice()),
        _ => (id, &[][..]),
    };
    let ExprKind::Member {
        expression,
        separator,
        name,
    } = &native.expression(ungroup(callee, native)).kind
    else {
        return Ok(None);
    };
    if separator != "." || name.spelling != "rand_mode" {
        return Ok(None);
    }
    // `p.rand_mode()` in a method of the class names the member `p` as
    // `this.p` would (8.9, 18.8): its static property, if that is it. A
    // local or formal `p` of the method hides it (6.21): the call is then
    // that variable's, an object's or an error.
    let unqualified = match &native.expression(ungroup(*expression, native)).kind {
        ExprKind::Name(name)
            if !dimensions
                .class_static_members
                .contains(&instances::normalize_identifier(&name.spelling)) =>
        {
            None
        }
        ExprKind::Name(name) => match scope_class(dimensions) {
            Some(scope) => {
                let class = class(tree, session, dimensions, &scope)?;
                match class.member(&instances::normalize_identifier(&name.spelling)) {
                    Some(classes::Member::Static(index)) => {
                        let property = &class.statics[index];
                        check_access(
                            tree,
                            session,
                            dimensions,
                            &property.owner,
                            &property.name,
                            property.local,
                            property.protected,
                        )?;
                        Some(property.clone())
                    }
                    _ => None,
                }
            }
            None => None,
        },
        _ => None,
    };
    let property = match unqualified {
        Some(property) => Some(property),
        None => static_property_declaration(tree, session, *expression, native, dimensions)?,
    };
    let Some(property) = property.filter(|property| property.rand) else {
        return Ok(None);
    };
    let off = classes::static_rand_mode_variable(&property.owner, &property.name);
    match args {
        [] => Ok(Some((off, None))),
        [argument] if argument.name.is_none() && argument.value.is_some() => {
            Ok(Some((off, argument.value)))
        }
        _ => Err(unsupported("rand_mode setter requires one on_off argument")),
    }
}

pub(in crate::ast) fn rand_mode_call(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
    allow_set: bool,
) -> Converted<Option<Expr>> {
    let (callee, args) = match &native.expression(ungroup(id, native)).kind {
        ExprKind::Call {
            expression,
            arguments,
        } => (*expression, arguments.as_slice()),
        _ => (id, &[][..]),
    };
    let (property, owner, handle) = match &native.expression(ungroup(callee, native)).kind {
        ExprKind::Member {
            expression,
            separator,
            name,
        } if separator == "." && name.spelling == "rand_mode" => {
            // That of a static rand property is shared by every object.
            if let Some((off, argument)) = static_rand_mode(tree, session, id, native, dimensions)?
            {
                if argument.is_some() {
                    return Err(unsupported(
                        "rand_mode setter is void and cannot be used as a value",
                    ));
                }
                // The getter's value is an `int` (IEEE 1800-2023 18.8), as
                // that of an instance property's mode.
                return Ok(Some(Expr::Mux {
                    condition: Box::new(Expr::Ident(off)),
                    then_expr: Box::new(Expr::Literal("32'sd0".into())),
                    else_expr: Box::new(Expr::Literal("32'sd1".into())),
                }));
            }
            let property_target = property(tree, session, *expression, native, dimensions)?;
            if let Some((property, object)) = property_target.filter(|(property, _)| {
                property.rand
                    || property.randc
                    || property.r#type.class_in(&session.types).is_none()
            }) {
                check_random_access(tree, session, dimensions, &property)?;
                if !property.rand && !property.randc {
                    return Err(unsupported("rand_mode requires a rand or randc property"));
                }
                (
                    Some(property),
                    None,
                    receiver(tree, session, object, native, dimensions)?,
                )
            } else if let Some(owner) = native_class(tree, session, *expression, native, dimensions)
            {
                (
                    None,
                    Some(owner),
                    bind_value(*expression, native, tree, session, dimensions, None)?,
                )
            } else {
                return Err(unsupported(
                    "rand_mode requires an object or random class property",
                ));
            }
        }
        ExprKind::Name(name)
            if name.spelling == "rand_mode" && dimensions.get("rand_mode").is_none() =>
        {
            let Some(owner) = scope_class(dimensions) else {
                return Ok(None);
            };
            if dimensions.get(THIS).is_none() {
                return Err(unsupported("rand_mode requires an object receiver"));
            }
            (None, Some(owner), this())
        }
        _ => return Ok(None),
    };
    if args.is_empty() {
        let property =
            property.ok_or_else(|| unsupported("rand_mode getter requires one random property"))?;
        return Ok(Some(classes::object_call(
            ObjectOp::ModeGet(property.field.offset, true),
            vec![handle],
        )));
    }
    if !allow_set {
        return Err(unsupported(
            "rand_mode setter is void and cannot be used as a value",
        ));
    }
    if args.len() != 1 || args[0].name.is_some() || args[0].value.is_none() {
        return Err(unsupported("rand_mode setter requires one on_off argument"));
    }
    let enabled = bind_value(
        args[0].value.unwrap(),
        native,
        tree,
        session,
        dimensions,
        None,
    )?;
    Ok(Some(match property {
        Some(property) => classes::object_call(
            ObjectOp::ModeSet(property.field.offset),
            vec![handle, enabled],
        ),
        None => Expr::Call {
            callee: Callee::Subroutine(Class::subroutine_name(&owner.unwrap(), "rand_mode")),
            args: vec![Some(handle), Some(enabled)],
            arg_order: Vec::new(),
        },
    }))
}

fn check_random_access(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    property: &classes::Property,
) -> Converted<()> {
    check_access(
        tree,
        session,
        dimensions,
        &property.owner,
        &property.name,
        property.local,
        property.protected,
    )
}

/// `std::randomize(v...) with { ... }` (IEEE 1800-2023 18.12.1), or
/// `randomize(v...) with` outside a class: the variables are the fields of
/// a constraint program solved in a new object and written back (see
/// [`ObjectOp::ScopeRandomize`]); `None` for a class randomize call.
#[allow(clippy::too_many_arguments)]
fn scope_randomize_with(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expression: ExprId,
    arguments: &[celox_sv_syntax::Argument],
    constraints: Option<&[ExprId]>,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<Expr>> {
    let callee = match &native.expression(ungroup(expression, native)).kind {
        ExprKind::Call { expression, .. } => *expression,
        _ => return Ok(None),
    };
    let scope = match &native.expression(ungroup(callee, native)).kind {
        ExprKind::Member {
            expression,
            separator,
            name,
        } => {
            separator == "::"
                && name.spelling == "randomize"
                && matches!(&native.expression(ungroup(*expression, native)).kind,
                    ExprKind::Name(root) if root.spelling == "std")
        }
        ExprKind::Name(name) => {
            name.spelling == "randomize"
                && scope_class(dimensions).is_none()
                && dimensions.get("randomize").is_none()
        }
        _ => false,
    };
    if !scope {
        return Ok(None);
    }
    let constraint_ids = constraints.ok_or_else(|| unsupported("inline constraint form"))?;
    // Each variable is a field of the program, read through a marked input
    // while the constraints are bound.
    let mut fields = Vec::new();
    let mut variables = Vec::new();
    let mut inputs = HashMap::default();
    for argument in arguments {
        let Some(id) = argument.value.filter(|_| argument.name.is_none()) else {
            return Err(unsupported(
                "scope randomize with a named or empty argument",
            ));
        };
        let ExprKind::Name(name) = &native.expression(ungroup(id, native)).kind else {
            return Err(unsupported("scope randomize of other than a variable"));
        };
        let name = instances::normalize_identifier(&name.spelling);
        // The name resolves as anywhere in the caller (18.12): a variable
        // of its scope, or else a property of the class of its method,
        // inherited ones included, which the call writes through `this`.
        let ty = expression_types::type_of(tree, session, id, native, dimensions).ok();
        let (width, signed, domain) = match dimensions.get(&name) {
            Some(variable) => {
                if variable.real
                    || variable.string
                    || variable.chandle
                    || !variable.randomizable
                    || variable.class_in(&session.types).is_some()
                    || variable.container().is_some()
                    || !variable.unpacked.is_empty()
                {
                    return Err(unsupported(
                        "scope randomize with constraints of other than an integral variable",
                    ));
                }
                let enumeration = variable.enumeration_in(&session.types);
                if enumeration.unresolved() {
                    return Err(unsupported(
                        "scope randomize of an enumeration with unresolved or unknown values",
                    ));
                }
                if !crate::ast::expressions::query_actual_is_writable(
                    &Expr::Ident(name.clone()),
                    dimensions,
                ) {
                    return Err(unsupported("scope randomize argument is not writable"));
                }
                let width = expr_static_width(tree, &Expr::Ident(name.clone()), dimensions)
                    .filter(|width| (1..=64).contains(width))
                    .ok_or_else(|| unsupported("scope randomize variable wider than 64 bits"))?
                    as u32;
                let mask = u64::MAX >> (64 - width);
                let domain = enumeration
                    .domain
                    .as_ref()
                    .map(|domain| {
                        domain
                            .values()
                            .into_iter()
                            .map(|value| value.bits() as u64 & mask)
                            .collect()
                    })
                    .unwrap_or_default();
                (width, variable.signed, domain)
            }
            None => {
                let class = match scope_class(dimensions) {
                    Some(scope) if !classes::builtin(&scope) => {
                        Some(class(tree, session, dimensions, &scope)?)
                    }
                    _ => None,
                };
                if !class
                    .as_ref()
                    .is_some_and(|class| class.member(&name).is_some())
                {
                    return Err(unsupported(format!("scope randomize variable `{name}`")));
                }
                let packed = match ty.map(|ty| session.types.data(ty)) {
                    Some(semantic_types::TyData::Packed(packed)) => packed,
                    _ => {
                        return Err(unsupported(
                            "scope randomize with constraints of other than an integral variable",
                        ));
                    }
                };
                let width = u32::try_from(packed.bits())
                    .ok()
                    .filter(|width| (1..=64).contains(width))
                    .ok_or_else(|| unsupported("scope randomize variable wider than 64 bits"))?;
                let signed = packed.signed;
                // `this.m` names the same variable in the constraints, as
                // does `super.m` for an inherited property.
                let class = class.expect("a class with the member");
                let property = class.property(&name);
                let member_ty = match class.member(&name) {
                    Some(classes::Member::Instance(idx)) => Some(&class.properties[idx].r#type),
                    Some(classes::Member::Static(idx)) => Some(&class.statics[idx].r#type),
                    _ => None,
                };
                let domain = if let Some(member_ty) = member_ty {
                    let enumeration = member_ty.enumeration_in(&session.types);
                    if enumeration.unresolved() {
                        return Err(unsupported(
                            "scope randomize of an enumeration with unresolved or unknown values",
                        ));
                    }
                    let mask = u64::MAX >> (64 - width);
                    enumeration
                        .domain
                        .as_ref()
                        .map(|domain| {
                            domain
                                .values()
                                .into_iter()
                                .map(|value| value.bits() as u64 & mask)
                                .collect()
                        })
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                let offset = property.map(|property| property.field.offset);
                let inherited = offset.is_some()
                    && class.base.as_ref().is_some_and(|base| {
                        self::class(tree, session, dimensions, base).is_ok_and(|base| {
                            base.property(&name).map(|property| property.field.offset) == offset
                        })
                    });
                for root in ["this", "super"] {
                    if root == "this" || inherited {
                        inputs.insert(
                            format!("{root}.{name}"),
                            classes::constraints::CallerInput {
                                index: classes::constraints::SCOPE_FIELDS + fields.len(),
                                width,
                                signed,
                                ty,
                            },
                        );
                    }
                }
                (width, signed, domain)
            }
        };
        inputs.insert(
            name.clone(),
            classes::constraints::CallerInput {
                index: classes::constraints::SCOPE_FIELDS + fields.len(),
                width,
                signed,
                ty,
            },
        );
        fields.push(celox_heap::randomization::Field {
            offset: 8 * fields.len() as u32,
            width,
            random: true,
            domain,
            cyclic: false,
            four_state: false,
        });
        variables.push(bind_value(id, native, tree, session, dimensions, None)?);
    }
    // Without variables the call checks the constraints and changes
    // nothing (18.12): a program without fields, whose solution is whether
    // they hold.
    let mut input_types = Vec::new();
    let mut input_values = Vec::new();
    // A scope randomization call reads the same caller expressions as an
    // inline class constraint, except that only the selected variables
    // (including their this/super aliases) are random (18.12).
    let selected = inputs.keys().cloned().collect::<HashSet<_>>();
    caller_inputs(
        tree,
        session,
        native,
        dimensions,
        constraint_ids,
        &|name| selected.contains(name),
        &|_, _| false,
        true,
        None,
        &|_| false,
        &mut inputs,
        0,
        &mut input_types,
        &mut input_values,
    )?;
    // A 4-state input passes its known bits, and after the inputs, the mask
    // of its X and Z bits, as one of `randomize() with` does.
    let mut unknown_inputs = Vec::new();
    let mut masks = Vec::new();
    for (index, ty) in input_types.iter().enumerate() {
        if ty.kind() == TypeKind::Logic
            && let Some(value) = input_values[index].take()
        {
            let (value, mask) = classes::known_bits(value);
            input_values[index] = Some(value);
            unknown_inputs.push((index, input_values.len() + masks.len()));
            masks.push(Some(mask));
        }
    }
    input_values.extend(masks);
    let scope = scope_class(dimensions);
    session
        .constraint_scopes
        .push((scope.clone().unwrap_or_default(), scope));
    let constraints = constraint_ids
        .iter()
        .enumerate()
        .map(|(index, &id)| {
            classes::constraints::bind_inputs(
                id,
                tree,
                session,
                &[],
                &classes::constraints::Names {
                    inline_literals: None,
                    dimensions,
                    lineage: &[],
                    scopes: &[],
                    aggregates: &[],
                    statics: &[],
                    inputs: &[],
                    slots: &[],
                    receiver: None,
                },
                &dimensions.const_env,
                &inputs,
            )
            .map(|constraint| {
                classes::constraints::scope_fields(classes::constraints::prioritize(
                    constraint,
                    classes::constraints::inline_priority(index),
                ))
            })
            .map_err(|reason| unsupported(format!("inline constraints: {reason}")))
        })
        .collect::<Converted<Vec<_>>>();
    session.constraint_scopes.pop();
    let program = celox_heap::randomization::Program {
        fields,
        constraints: constraints?,
        unknown_inputs,
        ..Default::default()
    };
    Ok(Some(Expr::Call {
        callee: Callee::Object(Box::new(ObjectOp::ScopeRandomize(program))),
        args: variables
            .into_iter()
            .map(Some)
            .chain(input_values)
            .collect(),
        arg_order: Vec::new(),
    }))
}

/// The caller's values that inline constraints `constraint_ids` name, other
/// than those `owned` names, added to `inputs` from index `first_input` on
/// with their types and values (IEEE 1800-2023 18.7): a variable of the
/// caller's scope, a member of the class of the caller's method, also
/// through `this.` or `super.` with `this_is_caller`, or an element of an
/// array of either at a position the caller gives (see
/// [`classes::constraints::caller_key`]), but not a constant, which the
/// constraint binds as its value.
#[allow(clippy::too_many_arguments)]
fn caller_inputs(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    native: &Declarations,
    dimensions: &PackedDimensions,
    constraint_ids: &[ExprId],
    owned: &dyn Fn(&str) -> bool,
    fixed: &dyn Fn(&str, bool) -> bool,
    this_is_caller: bool,
    receiver: Option<&str>,
    is_receiver: &dyn Fn(ExprId) -> bool,
    inputs: &mut HashMap<String, classes::constraints::CallerInput>,
    first_input: usize,
    input_types: &mut Vec<Type>,
    input_values: &mut Vec<Option<Expr>>,
) -> Converted<()> {
    // The caller's variables the constraints name, each with the variables
    // of the constraint loops around it, which are not the caller's. Every
    // node kind is listed, so that a new one has to say what it holds.
    let mut pending: Vec<(ExprId, Vec<String>)> =
        constraint_ids.iter().map(|&id| (id, Vec::new())).collect();
    // The names the caller's scope declares, which a value it computes
    // reads: its variables and constants, and the members of the class of
    // its method.
    let caller_class = match scope_class(dimensions) {
        Some(scope) if !classes::builtin(&scope) => Some(class(tree, session, dimensions, &scope)?),
        _ => None,
    };
    let declared = |name: &str| {
        dimensions.get(name).is_some()
            || dimensions.const_env.contains_key(name)
            || caller_class
                .as_ref()
                .is_some_and(|class| class.member(name).is_some())
    };
    // The guards of each constraint expression below a guard (18.5.12).
    let mut guarded: HashMap<ExprId, Vec<Guard>> = HashMap::default();
    while let Some((id, loops)) = pending.pop() {
        let first_child = pending.len();
        let around = guarded.get(&id).cloned().unwrap_or_default();
        // Whether a subexpression is one of state the caller reads, or of
        // state only the object's methods read by its names.
        let kind = |id: ExprId| {
            let reads = |fixed: &dyn Fn(&str, bool) -> bool| {
                caller_reads(
                    id,
                    native,
                    &CallerReads {
                        loops: &loops,
                        owned,
                        fixed,
                        declared: &declared,
                        receiver: is_receiver,
                        calls: false,
                    },
                    &mut false,
                )
            };
            if reads(fixed) {
                Some(true)
            } else {
                reads(&|name, _| fixed(name, false)).then_some(false)
            }
        };
        let candidate = match &native.expression(id).kind {
            // `$`, an open bound of a range (11.4.13), names no variable.
            ExprKind::Name(name) if name.spelling == "$" => None,
            ExprKind::Name(name) => {
                let name = instances::normalize_identifier(&name.spelling);
                if loops.contains(&name) || owned(&name) {
                    None
                } else {
                    Some((name.clone(), name))
                }
            }
            ExprKind::Member { name, .. }
                if classes::constraints::caller_key(id, native, this_is_caller).is_some() =>
            {
                Some((
                    classes::constraints::caller_key(id, native, this_is_caller).unwrap(),
                    instances::normalize_identifier(&name.spelling),
                ))
            }
            // A dotted name whose first identifier does not resolve into
            // the class, as one a restricted block does not list, resolves
            // in the caller's scope (IEEE 1800-2023 18.7), whose members
            // constraints do not read, unless it is the variable that holds
            // the object the call randomizes (see `Names::receiver`).
            // A value the caller computes from its own variables and the
            // properties of the object no randomization changes, such as
            // `req.rw`, `memory[rsp.addr]` or `h.size()`: the call supplies
            // it (18.7).
            ExprKind::Member { .. } | ExprKind::Select { .. } | ExprKind::Call { .. }
                if caller_expression(id, native, &loops, owned, fixed, &declared, is_receiver) =>
            {
                Some((
                    classes::constraints::expression_key(id, native),
                    String::new(),
                ))
            }
            // A comparison of handles the caller holds, as the guard
            // `h != null` (18.5.12): the call supplies its truth, as
            // constraints read no handle.
            ExprKind::Binary {
                left,
                operator,
                right,
            } if matches!(operator.as_str(), "==" | "!=" | "===" | "!==")
                && caller_expression(id, native, &loops, owned, fixed, &declared, is_receiver)
                && [*left, *right].into_iter().any(|operand| {
                    matches!(
                        &native.expression(ungroup(operand, native)).kind,
                        ExprKind::Literal(value) if value == "null"
                    ) || native_class(tree, session, operand, native, dimensions).is_some()
                }) =>
            {
                Some((
                    classes::constraints::expression_key(id, native),
                    String::new(),
                ))
            }
            ExprKind::Member {
                expression,
                separator,
                ..
            } if separator == "."
                && matches!(
                    &native.expression(ungroup(*expression, native)).kind,
                    ExprKind::Name(root) if !matches!(root.spelling.as_str(), "this" | "super") && {
                        let root = instances::normalize_identifier(&root.spelling);
                        !loops.contains(&root) && !owned(&root) && !is_receiver(ungroup(*expression, native))
                    }
                ) =>
            {
                return Err(unsupported(
                    "a member of a variable of the caller in inline constraints",
                ));
            }
            // An element of an array of the caller at a position the caller
            // gives (see `caller_key`): the call supplies its value.
            ExprKind::Select { .. }
                if classes::constraints::caller_key(id, native, this_is_caller).is_some()
                    && classes::constraints::element_names(id, native).is_some_and(
                        |(array, index)| {
                            let caller = |name: &String| {
                                !loops.contains(name)
                                    && !owned(name)
                                    && receiver != Some(name.as_str())
                            };
                            caller(&array) && index.as_ref().is_none_or(caller)
                        },
                    ) =>
            {
                let (array, _) =
                    classes::constraints::element_names(id, native).expect("an element select");
                Some((
                    classes::constraints::caller_key(id, native, this_is_caller)
                        .expect("an element key"),
                    array,
                ))
            }
            ExprKind::Group(id)
            | ExprKind::Unary { expression: id, .. }
            | ExprKind::Cast { expression: id, .. } => {
                pending.push((*id, loops));
                None
            }
            ExprKind::Binary {
                left,
                operator,
                right,
            } => {
                // A guarded constraint `!guard || constraint` (18.5.12), as
                // `if` and `->` are written: its values are read only when
                // the guard holds.
                if matches!(operator.as_str(), "||" | "->" | "&&") {
                    let mut inner = around.clone();
                    guards(*left, operator != "||", native, &kind, &mut inner);
                    guarded.insert(*right, inner);
                }
                pending.extend([(*right, loops.clone()), (*left, loops)]);
                None
            }
            ExprKind::Unique(items) => {
                for item in items {
                    if let celox_sv_syntax::DimensionKind::Index(id) = item.kind {
                        pending.push((id, loops.clone()));
                    }
                }
                None
            }
            ExprKind::Dist { expression, items } => {
                pending.push((*expression, loops.clone()));
                for item in items {
                    pending.extend(item.weight.map(|weight| (weight.value, loops.clone())));
                    match item.value.kind {
                        celox_sv_syntax::DimensionKind::Index(id) => {
                            pending.push((id, loops.clone()))
                        }
                        celox_sv_syntax::DimensionKind::Range { left, right } => {
                            pending.extend([(right, loops.clone()), (left, loops.clone())])
                        }
                        celox_sv_syntax::DimensionKind::Unsized
                        | celox_sv_syntax::DimensionKind::Indexed { .. }
                        | celox_sv_syntax::DimensionKind::Queue(_)
                        | celox_sv_syntax::DimensionKind::Wildcard => {}
                    }
                }
                None
            }
            ExprKind::Set(items) => {
                for item in items {
                    match item.kind {
                        celox_sv_syntax::DimensionKind::Index(id) => {
                            pending.push((id, loops.clone()))
                        }
                        celox_sv_syntax::DimensionKind::Range { left, right } => {
                            pending.extend([(right, loops.clone()), (left, loops.clone())])
                        }
                        celox_sv_syntax::DimensionKind::Unsized
                        | celox_sv_syntax::DimensionKind::Indexed { .. }
                        | celox_sv_syntax::DimensionKind::Queue(_)
                        | celox_sv_syntax::DimensionKind::Wildcard => {}
                    }
                }
                None
            }
            ExprKind::SoftConstraint { expression } => {
                pending.push((*expression, loops));
                None
            }
            ExprKind::DisableSoft {
                variable,
                condition,
            } => {
                pending.extend(condition.map(|condition| (condition, loops.clone())));
                pending.push((*variable, loops));
                None
            }
            ExprKind::SolveBefore { before, after } => {
                pending.extend(before.iter().chain(after).map(|id| (*id, loops.clone())));
                None
            }
            // The arguments of a bit-vector function (20.9) are operands of
            // the constraint, which may name the caller's variables.
            ExprKind::Call {
                expression,
                arguments,
            } if classes::constraints::bit_vector_function(*expression, native).is_some() => {
                pending.extend(
                    arguments
                        .iter()
                        .filter_map(|argument| argument.value)
                        .map(|value| (value, loops.clone())),
                );
                None
            }
            // A loop's body sees its variables (18.5.7.1).
            ExprKind::ConstraintForeach {
                variables, body, ..
            } => {
                let mut inner = loops;
                inner.extend(
                    variables
                        .iter()
                        .flatten()
                        .map(|variable| instances::normalize_identifier(&variable.spelling)),
                );
                pending.push((*body, inner));
                None
            }
            // Array reduction `with (predicate)` introduces an iterator variable
            // (`item` by default, or the first positional identifier argument).
            ExprKind::ArrayMethodWith {
                expression,
                predicate,
            } => {
                let mut inner = loops;
                let item = match &native.expression(*expression).kind {
                    ExprKind::Call { arguments, .. } => arguments
                        .first()
                        .and_then(|arg| arg.value)
                        .and_then(|v| match &native.expression(v).kind {
                            ExprKind::Name(n) => Some(instances::normalize_identifier(&n.spelling)),
                            _ => None,
                        })
                        .unwrap_or_else(|| "item".to_owned()),
                    _ => "item".to_owned(),
                };
                inner.push(item);
                pending.push((*predicate, inner));
                None
            }
            // A select of a class property, loop variable, or caller packed
            // scalar may read caller variables in its base or index/bounds
            // (e.g. `data[caller_i]`, `caller_mask[i]`). Do not descend into
            // an uncapturable caller array base such as `memory[rand_idx]`.
            ExprKind::Select {
                expression,
                dimension,
            } => {
                let mut root = ungroup(*expression, native);
                while let ExprKind::Select {
                    expression: inner, ..
                } = &native.expression(root).kind
                {
                    root = ungroup(*inner, native);
                }
                let uncapturable_caller_array = match &native.expression(root).kind {
                    ExprKind::Name(name) => {
                        let norm = instances::normalize_identifier(&name.spelling);
                        !loops.contains(&norm)
                            && !owned(&norm)
                            && !is_receiver(root)
                            && dimensions
                                .get(&norm)
                                .is_some_and(|v| !v.unpacked.is_empty() || v.container().is_some())
                    }
                    _ => false,
                };
                if !uncapturable_caller_array {
                    match dimension.kind {
                        celox_sv_syntax::DimensionKind::Index(index) => {
                            pending.push((index, loops.clone()));
                        }
                        celox_sv_syntax::DimensionKind::Range { left, right } => {
                            pending.extend([(right, loops.clone()), (left, loops.clone())]);
                        }
                        celox_sv_syntax::DimensionKind::Indexed { base, width, .. } => {
                            pending.extend([(width, loops.clone()), (base, loops.clone())]);
                        }
                        _ => {}
                    }
                    pending.push((*expression, loops));
                }
                None
            }
            ExprKind::Conditional {
                condition,
                then_expression,
                else_expression,
            } => {
                // Capture a caller-computed value only on the arm that
                // selects it. Preserve enclosing guards for nested choices.
                for (branch, truth) in [(*then_expression, true), (*else_expression, false)] {
                    let mut inner = around.clone();
                    guards(*condition, truth, native, &kind, &mut inner);
                    guarded.insert(branch, inner);
                }
                pending.extend([
                    (*else_expression, loops.clone()),
                    (*then_expression, loops.clone()),
                    (*condition, loops),
                ]);
                None
            }
            ExprKind::Concatenation(items) => {
                for &item in items.iter().rev() {
                    pending.push((item, loops.clone()));
                }
                None
            }
            ExprKind::Replication { expressions, .. } => {
                for &item in expressions.iter().rev() {
                    pending.push((item, loops.clone()));
                }
                None
            }
            // An element of a loop's array, a member of it or an array size
            // names properties; the forms constraints do not take name
            // nothing the call supplies, and their binding rejects them.
            ExprKind::Member { .. }
            | ExprKind::Call { .. }
            | ExprKind::Literal(_)
            | ExprKind::MinTypMax { .. }
            | ExprKind::Type(_)
            | ExprKind::Assignment { .. }
            | ExprKind::Tagged { .. }
            | ExprKind::Copy(_)
            | ExprKind::RandomizeWith { .. }
            | ExprKind::Parameterized { .. }
            | ExprKind::Pattern { .. }
            | ExprKind::PatternMatch { .. }
            | ExprKind::Streaming { .. }
            | ExprKind::StreamSelect { .. } => None,
        };
        for (child, _) in &pending[first_child..] {
            guarded.entry(*child).or_insert_with(|| around.clone());
        }
        let Some((key, name)) = candidate else {
            continue;
        };
        if inputs.contains_key(&key) {
            continue;
        }
        let computed = key == classes::constraints::expression_key(id, native);
        let through_this = computed || key.starts_with("this.") || key.starts_with("super.");
        // An element is read as the caller reads it, whose type gives the
        // input's.
        let element = matches!(native.expression(id).kind, ExprKind::Select { .. });
        let Some(variable) = dimensions.get(&name).filter(|_| !through_this && !element) else {
            // A member of the class of the caller's method, read as the
            // method reads it; a constant binds as its value.
            let member = match scope_class(dimensions) {
                Some(scope) if !classes::builtin(&scope) => {
                    class(tree, session, dimensions, &scope)?
                        .member(&name)
                        .is_some()
                }
                _ => false,
            } || (element && dimensions.get(&name).is_some());
            if !through_this && !member {
                if dimensions.const_env.contains_key(&name) {
                    continue;
                }
                return Err(unsupported(format!("inline local variable `{name}`")));
            }
            let ty = expression_types::type_of(tree, session, id, native, dimensions)?;
            let (width, signed, four_state) = match session.types.data(ty) {
                semantic_types::TyData::Chandle => {
                    return Err(AnalyzerError::IllegalChandleUse {
                        detail: "a chandle in a constraint".into(),
                    });
                }
                semantic_types::TyData::Packed(packed) => {
                    (packed.bits(), packed.signed, packed.four_state)
                }
                _ => {
                    return Err(unsupported(
                        "inline inputs require integral scalar variables of at most 64 bits",
                    ));
                }
            };
            let width = u32::try_from(width)
                .ok()
                .filter(|width| (1..=64).contains(width))
                .ok_or_else(|| {
                    unsupported(
                        "inline inputs require integral scalar variables of at most 64 bits",
                    )
                })?;
            let mut value = bind_value(id, native, tree, session, dimensions, None)?;
            // A value the caller computes under guards is read only when
            // they hold, after them: one the guards exclude is not needed,
            // and reading it may fail or have effects (18.5.12, 18.5.11).
            if computed && !around.is_empty() {
                if around.iter().any(|guard| !guard.readable) {
                    return Err(unsupported(
                        "a value the caller computes under a guard that names a property \
                         of the object outside its methods in inline constraints",
                    ));
                }
                let mut condition = None;
                for guard in &around {
                    let mut holds =
                        bind_value(guard.condition, native, tree, session, dimensions, None)?;
                    if !guard.truth {
                        holds = Expr::Unary {
                            op: UnaryOp::LogicNot,
                            expr: Box::new(holds),
                        };
                    }
                    condition = Some(match condition {
                        None => holds,
                        Some(before) => Expr::Binary {
                            left: Box::new(before),
                            op: BinaryOp::LogicAnd,
                            right: Box::new(holds),
                        },
                    });
                }
                value = Expr::Mux {
                    condition: Box::new(condition.expect("a guard")),
                    then_expr: Box::new(value),
                    else_expr: Box::new(Expr::Literal(format!("{width}'d0"))),
                };
            }
            let input_type = input_type(width as usize, signed, four_state);
            inputs.insert(
                key,
                classes::constraints::CallerInput {
                    index: first_input + input_types.len(),
                    width,
                    signed,
                    ty: Some(ty),
                },
            );
            input_types.push(input_type);
            input_values.push(Some(value));
            continue;
        };
        if variable.chandle {
            return Err(AnalyzerError::IllegalChandleUse {
                detail: "a chandle in a constraint".into(),
            });
        }
        if variable.real
            || variable.string
            || shape_class(variable, tree, session, dimensions).is_some()
            || containers::holds_container(variable, tree, session, dimensions)
            || !variable.unpacked.is_empty()
        {
            return Err(unsupported(
                "inline inputs require integral scalar variables of at most 64 bits",
            ));
        }
        let value = Expr::Ident(name);
        let width = expr_static_width(tree, &value, dimensions)
            .filter(|width| (1..=64).contains(width))
            .ok_or_else(|| unsupported("inline input width"))?;
        let ty = input_type(width, variable.signed, !variable.is_2state);
        inputs.insert(
            key,
            classes::constraints::CallerInput {
                index: first_input + input_types.len(),
                width: width as u32,
                signed: variable.signed,
                ty: expression_types::type_of(tree, session, id, native, dimensions).ok(),
            },
        );
        input_types.push(ty);
        input_values.push(Some(value));
    }
    Ok(())
}

/// The type of an input of inline constraints, a `width`-bit integral one:
/// a 4-state one keeps its X and Z bits, which a constraint may not read
/// (IEEE 1800-2023 18.3; see `Program::unknown_inputs`).
fn input_type(width: usize, signed: bool, four_state: bool) -> Type {
    let mut ty = classes::unsigned_type(width);
    ty.is_signed = signed;
    if four_state {
        ty.kind = TypeKind::Logic;
    }
    ty
}

pub(super) fn randomize_with(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expression: ExprId,
    constraints: Option<&[ExprId]>,
    restricted: Option<&[celox_sv_syntax::Name]>,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    let arguments = match &native.expression(ungroup(expression, native)).kind {
        ExprKind::Call { arguments, .. } => arguments.as_slice(),
        _ => &[][..],
    };
    if let Some(call) = scope_randomize_with(
        tree,
        session,
        expression,
        arguments,
        constraints,
        native,
        dimensions,
    )? {
        // A scope randomize has no object class to restrict names to
        // (18.7).
        if restricted.is_some() {
            return Err(AnalyzerError::Parse(
                "a restricted constraint block `with (...)` in a scope randomize call \
                 (IEEE 1800-2023 18.7)"
                    .into(),
            ));
        }
        return Ok(call);
    }
    let (method_name, _, receiver) = call_method(tree, session, expression, native, dimensions)?
        .filter(|(name, _, _)| name.ends_with("::randomize"))
        .ok_or_else(|| unsupported("inline constraints require class randomize"))?;
    let owner = method_name.strip_suffix("::randomize").unwrap();
    let class = class(tree, session, dimensions, owner)?;
    // Inline constraints need the solver even on otherwise unconstrained classes.
    class.check_constraint_program()?;
    let constraint_ids = constraints.ok_or_else(|| unsupported("inline constraint form"))?;
    // The static properties the constraints read are the first inputs of
    // the program; the caller's variables follow.
    let mut inputs = HashMap::default();
    let first_input = class.static_inputs.len();
    let mut input_types = Vec::new();
    let mut input_values = Vec::new();
    // A name resolves into the class of the object first, in a restricted
    // constraint block only one it lists, and otherwise in the caller's
    // scope (18.7): a member of the class, also a static property, is an
    // input or a solver variable of the program (see
    // `classes::StaticInput`), a name of the caller an input.
    let listed = restricted.map(|names| {
        names
            .iter()
            .map(|name| instances::normalize_identifier(&name.spelling))
            .collect::<HashSet<_>>()
    });
    // A listed name resolves into the class, so one the class does not
    // declare is an error, never a name of the caller (18.7).
    let mut literals = classes::specializations::class_literals(session, owner);
    if let Some(listed) = &listed {
        literals.retain(|name, _| listed.contains(name));
    }
    if let Some(missing) = restricted.into_iter().flatten().find(|name| {
        let name = instances::normalize_identifier(&name.spelling);
        class.member(&name).is_none() && !literals.contains_key(&name)
    }) {
        return Err(AnalyzerError::Parse(format!(
            "`{}` in the restricted constraint block `with (...)` is not a member of class \
             `{owner}` (IEEE 1800-2023 18.7)",
            missing.spelling
        )));
    }
    let owned = |name: &str| {
        literals.contains_key(name)
            || (class.member(name).is_some()
                && listed.as_ref().is_none_or(|listed| listed.contains(name)))
    };
    // The caller's variable through which the call names its object, as
    // `h` of `h.randomize() with {...}`, when its name resolves in the
    // caller's scope: read once as the call starts, it names that object
    // in the constraints (see `Names::receiver`).
    let receiver_name = match receiver {
        Receiver::Handle(handle) => match &native.expression(ungroup(handle, native)).kind {
            ExprKind::Name(name) => Some(instances::normalize_identifier(&name.spelling)),
            _ => None,
        },
        Receiver::This | Receiver::Static => None,
    }
    .filter(|name| !owned(name));
    // A property that no randomization of the object changes: neither rand
    // nor randc, nor reached through a rand handle (18.4). The caller reads
    // the object's properties by their names only in a method of the object,
    // as `this.randomize() with`.
    let this_receiver = match receiver {
        Receiver::This => true,
        Receiver::Handle(handle) => matches!(
            &native.expression(ungroup(handle, native)).kind,
            ExprKind::Name(name) if name.spelling == "this"
        ),
        Receiver::Static => false,
    };
    let fixed = |name: &str, bare: bool| {
        (this_receiver || !bare)
            && match class.member(name) {
                Some(classes::Member::Instance(index)) => {
                    !class.properties[index].rand && !class.properties[index].randc
                }
                Some(classes::Member::Static(index)) => !class.statics[index].rand,
                _ => false,
            }
    };
    // The expression through which the call names its object, of any form:
    // wherever the constraints spell it, it names that object, whose
    // properties it reads as `fixed` says.
    let receiver_expression = match receiver {
        Receiver::Handle(handle) if !this_receiver => {
            let handle = ungroup(handle, native);
            (!matches!(native.expression(handle).kind, ExprKind::Name(_))
                || receiver_name.is_some())
            .then_some(handle)
        }
        _ => None,
    };
    let is_receiver = |id: ExprId| {
        receiver_expression
            .is_some_and(|handle| same_expression(handle, ungroup(id, native), native))
    };
    caller_inputs(
        tree,
        session,
        native,
        dimensions,
        constraint_ids,
        &owned,
        &fixed,
        false,
        receiver_name.as_deref(),
        &is_receiver,
        &mut inputs,
        first_input,
        &mut input_types,
        &mut input_values,
    )?;
    let scopes = classes::scope_identifiers(tree, session, &class.lineage);
    // Inline constraints access members as the caller's class does (18.7).
    let scope = scope_class(dimensions);
    session
        .constraint_scopes
        .push((scope.clone().unwrap_or_default(), scope));
    let constraints = constraint_ids
        .iter()
        .enumerate()
        .map(|(index, &id)| {
            classes::constraints::bind_inputs(
                id,
                tree,
                session,
                &class.properties,
                &classes::constraints::Names {
                    inline_literals: Some(&literals),
                    dimensions,
                    lineage: &class.lineage,
                    scopes: &scopes,
                    aggregates: &class.aggregates,
                    statics: &class.statics,
                    inputs: &class.static_inputs,
                    slots: &class.static_slots,
                    receiver: receiver_name.as_deref(),
                },
                &dimensions.const_env,
                &inputs,
            )
            .map(|constraint| {
                classes::constraints::prioritize(
                    constraint,
                    classes::constraints::inline_priority(index),
                )
            })
            .map_err(|reason| unsupported(format!("inline constraints: {reason}")))
        })
        .collect::<Converted<Vec<_>>>();
    session.constraint_scopes.pop();
    let constraints = constraints?;
    let selection = random_selection(
        tree,
        session,
        dimensions,
        &method_name,
        arguments,
        native,
        true,
    )?;
    let handle = match receiver {
        Receiver::Handle(id) => bind_value(id, native, tree, session, dimensions, None)?,
        Receiver::This => this(),
        Receiver::Static => return Err(unsupported("inline randomize object receiver")),
    };
    let key = session.next_call_site;
    session.next_call_site = key + 1;
    let inline = classes::constraints::Inline {
        key,
        class,
        constraints,
        inputs: input_types,
        dimensions: dimensions.clone(),
    };
    let name = inline.name(owner);
    // Argument evaluation is left-to-right. Prepare the receiver and run its
    // pre-hook before sampling any caller-scope input. Evaluate the receiver once.
    let prepare = |capture: &str, handle: Expr| Expr::Call {
        callee: Callee::Subroutine(inline.prepare_name(owner)),
        args: vec![
            Some(handle),
            Some(selection.clone()),
            Some(Expr::Literal(capture.into())),
        ],
        arg_order: Vec::new(),
    };
    // A value the caller computes reads the object through the object the
    // call captured, not through the expression that named it, whose
    // variables the pre-hook may assign (18.6.2, see `caller_expression`):
    // the receiver, wherever the value reads it, is that object. Returning
    // it, the prepare reads no other argument.
    if matches!(receiver, Receiver::Handle(_)) && !this_receiver {
        let captured = prepare("0", Expr::Literal(format!("{}'d0", classes::HANDLE_WIDTH)));
        for (key, input) in &inputs {
            if key.starts_with('(') {
                let value = &mut input_values[input.index - first_input];
                *value = value
                    .take()
                    .map(|value| virtual_interfaces::replace(value, &handle, &captured));
            }
        }
    }
    let handle = if input_values.is_empty() {
        handle
    } else {
        prepare("1", handle)
    };
    session.inline_randomizations.push(inline);
    Ok(Expr::Call {
        callee: Callee::Subroutine(name),
        args: [vec![Some(handle), Some(selection)], input_values].concat(),
        arg_order: Vec::new(),
    })
}

/// The declared result type of the method that native expression `id`
/// calls, as [`call_method`] resolves the call (`h.m`, `C::m`, or
/// unqualified inside a method), when known.
pub(in crate::ast) fn method_result(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<Type>> {
    let called = matches!(
        native.expression(ungroup(id, native)).kind,
        ExprKind::Call { .. }
    );
    let (class_name, name) = match &native.expression(ungroup(callee(id, native), native)).kind {
        ExprKind::Member {
            expression,
            separator,
            name,
        } => match separator.as_str() {
            "." => (
                native_class(tree, session, *expression, native, dimensions),
                name,
            ),
            "::" => (
                named_class(tree, session, *expression, native, dimensions)?,
                name,
            ),
            _ => return Ok(None),
        },
        ExprKind::Name(name)
            if names_method(
                dimensions,
                &instances::normalize_identifier(&name.spelling),
                called,
            ) =>
        {
            (scope_class(dimensions), name)
        }
        _ => return Ok(None),
    };
    let Some(class_name) = class_name.filter(|name| !classes::builtin(name)) else {
        return Ok(None);
    };
    let class = class(tree, session, dimensions, &class_name)?;
    let Some(method) = class.method(&instances::normalize_identifier(&name.spelling)) else {
        return Ok(None);
    };
    // The layout may predate the class's local typedefs. If it
    // lacks the result type, use the signature bound in the declaring
    // class, even for an inherited method (IEEE 1800-2023 8.13).
    method
        .result
        .clone()
        .flatten()
        .or_else(|| {
            if !method.is_function {
                return None;
            }
            dimensions
                .function_return_types
                .get(&Class::subroutine_name(&method.owner, &method.name))?
                .declared_result
                .as_deref()
                .cloned()
        })
        .map(|ty| unpacked_structs::record_array_storage(ty, tree, &session.types, dimensions))
        .transpose()
}

/// Whether constraint expression `id`, a member select, element select or
/// call, is a value the caller computes before the call (IEEE 1800-2023
/// 18.7): one that reads no random variable of the object, nor a variable
/// of a constraint loop, and that the constraints do not read themselves.
/// It reads a variable of the caller, which `declared` names, or calls a
/// method; a property of the object, by its name or through the call's
/// receiver, which `receiver` recognizes, it reads only when `fixed` (see
/// `randomize_with`).
fn caller_expression(
    id: ExprId,
    native: &Declarations,
    loops: &[String],
    owned: &dyn Fn(&str) -> bool,
    fixed: &dyn Fn(&str, bool) -> bool,
    declared: &dyn Fn(&str) -> bool,
    receiver: &dyn Fn(ExprId) -> bool,
) -> bool {
    let mut caller = false;
    caller_reads(
        id,
        native,
        &CallerReads {
            loops,
            owned,
            fixed,
            declared,
            receiver,
            calls: true,
        },
        &mut caller,
    ) && caller
}

/// What [`caller_reads`] accepts (see [`caller_expression`]).
struct CallerReads<'a> {
    loops: &'a [String],
    owned: &'a dyn Fn(&str) -> bool,
    fixed: &'a dyn Fn(&str, bool) -> bool,
    declared: &'a dyn Fn(&str) -> bool,
    receiver: &'a dyn Fn(ExprId) -> bool,
    /// Calls of methods are read.
    calls: bool,
}

/// Whether constraint expression `id` reads no random variable, only what
/// `reads` accepts, and sets `caller` if it reads a variable of the caller.
fn caller_reads(
    id: ExprId,
    native: &Declarations,
    reads: &CallerReads<'_>,
    caller: &mut bool,
) -> bool {
    let mut recurse = |id| caller_reads(id, native, reads, caller);
    match &native.expression(id).kind {
        ExprKind::Literal(_) => true,
        ExprKind::Name(name) => {
            let name = instances::normalize_identifier(&name.spelling);
            if name == "$"
                || name == "this"
                || name == "super"
                || reads.loops.contains(&name)
                || (reads.receiver)(id)
            {
                false
            } else if (reads.owned)(&name) {
                (reads.fixed)(&name, true)
            } else {
                *caller = true;
                (reads.declared)(&name)
            }
        }
        ExprKind::Member {
            expression,
            separator,
            name,
        } if separator == "." => {
            // A property of the object the call randomizes, through the
            // receiver, whatever expression names it.
            if (reads.receiver)(ungroup(*expression, native)) {
                (reads.fixed)(&instances::normalize_identifier(&name.spelling), false)
            } else {
                recurse(*expression)
            }
        }
        ExprKind::Select {
            expression,
            dimension,
        } => {
            recurse(*expression)
                && match dimension.kind {
                    celox_sv_syntax::DimensionKind::Index(index) => recurse(index),
                    celox_sv_syntax::DimensionKind::Range { left, right } => {
                        recurse(left) && recurse(right)
                    }
                    _ => false,
                }
        }
        // A bit-vector function (20.9) of state is state, as an operator
        // of it is: it calls nothing.
        ExprKind::Call {
            expression,
            arguments,
        } if classes::constraints::bit_vector_function(*expression, native).is_some() => arguments
            .iter()
            .all(|argument| argument.value.is_some_and(&mut recurse)),
        // A method of an object, whose arguments read no random variable
        // either; a function of the class, or a method of an array the
        // object holds, the constraints call themselves (18.5.11,
        // 18.5.7.2).
        ExprKind::Call {
            expression,
            arguments,
        } if reads.calls => {
            let method = matches!(
                &native.expression(ungroup(*expression, native)).kind,
                ExprKind::Member { separator, expression, .. } if separator == "."
                    && !matches!(
                        &native.expression(ungroup(*expression, native)).kind,
                        ExprKind::Name(root)
                            if (reads.owned)(&instances::normalize_identifier(&root.spelling))
                    )
            );
            method && {
                let ExprKind::Member { expression, .. } =
                    &native.expression(ungroup(*expression, native)).kind
                else {
                    unreachable!("a method callee")
                };
                let read = recurse(*expression)
                    && arguments
                        .iter()
                        .all(|argument| argument.value.is_some_and(&mut recurse));
                *caller = true;
                read
            }
        }
        ExprKind::Group(id) | ExprKind::Unary { expression: id, .. } => recurse(*id),
        ExprKind::Binary { left, right, .. } => recurse(*left) && recurse(*right),
        _ => false,
    }
}

/// Whether native expressions `left` and `right` are spelled alike, which in
/// one scope makes them the same expression.
fn same_expression(left: ExprId, right: ExprId, native: &Declarations) -> bool {
    let spelling = |id: ExprId| {
        let tokens = native.expression(id).tokens;
        native
            .token_slice()
            .get_range(tokens.range())
            .into_iter()
            .flatten()
            .filter(|token| !token.is_trivia())
            .map(|token| token.text)
            .collect::<Vec<_>>()
    };
    spelling(left) == spelling(right)
}

/// A guard of a constraint (IEEE 1800-2023 18.5.12): an expression of the
/// caller's state, and the truth it must have for the constraints it guards
/// to be created.
#[derive(Clone, Copy)]
struct Guard {
    condition: ExprId,
    truth: bool,
    /// The caller reads it; otherwise it names a property of the object by
    /// its name, which only the object's methods read.
    readable: bool,
}

/// The guards without which constraint expression `id` has truth `truth`
/// whatever the random variables are: the subexpressions of state that
/// conjunctions to be true and disjunctions to be false need (18.5.12).
/// `kind` tells whether a subexpression is one of state, and readable.
fn guards(
    id: ExprId,
    truth: bool,
    native: &Declarations,
    kind: &dyn Fn(ExprId) -> Option<bool>,
    found: &mut Vec<Guard>,
) {
    let id = ungroup(id, native);
    if let Some(readable) = kind(id) {
        found.push(Guard {
            condition: id,
            truth,
            readable,
        });
        return;
    }
    match &native.expression(id).kind {
        ExprKind::Unary {
            operator,
            expression,
            ..
        } if operator == "!" => guards(*expression, !truth, native, kind, found),
        ExprKind::Binary {
            left,
            operator,
            right,
        } if (operator == "&&" && truth) || (operator == "||" && !truth) => {
            guards(*left, truth, native, kind, found);
            guards(*right, truth, native, kind, found);
        }
        _ => {}
    }
}

#[cfg(test)]
mod shape_class_tests {
    use super::*;

    /// `[N-1:0]`, a range that names `N`.
    fn symbolic_range() -> UnpackedRange {
        UnpackedRange::new(
            ConstExpr::Binary {
                left: Box::new(ConstExpr::Ident("N".into())),
                op: BinaryOp::Sub,
                right: Box::new(ConstExpr::Literal("1".into())),
            },
            ConstExpr::Literal("0".into()),
        )
    }

    #[test]
    fn shapes_whose_type_is_not_formed_keep_their_class() {
        // `C handles[N]` where the scope has no `N`: still handles of `C`.
        let mut table = semantic_types::TyTable::default();
        let mut ty = classes::handle(&mut table, "C");
        ty.unpacked_ranges_mut().push(symbolic_range());
        let shape = procedural::dimensions_from_type(&ty);
        let functions = const_functions::ConstantFunctions::default();
        assert!(
            shape
                .type_id(&mut table, &functions, &ConstEnv::default())
                .is_none()
        );
        assert_eq!(
            class_of(&shape, &mut table, &functions, &ConstEnv::default()).as_deref(),
            Some("C")
        );
        let env = ConstEnv::from_iter([("N".into(), 2)]);
        assert_eq!(
            class_of(&shape, &mut table, &functions, &env).as_deref(),
            Some("C")
        );
    }
}
