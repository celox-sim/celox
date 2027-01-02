//! Preliminary query metadata follows native lexical ownership, never an old
//! expression/statement pairing. Reentrant range queries see completed prefixes.
use super::*;
use celox_sv_syntax::{
    BodyItemId, BodyItemKind, DataTypeKind, ExprId, LocalDeclaration, ParameterKind, StatementId,
    StatementKind, SubroutineId, SubroutineKind, TokenRange, TypeAliasTarget,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    // Arena incarnation only disambiguates temporary reentrancy caches. Native
    // scope/body handles below select semantic ownership; this address never does.
    arena: usize,
    scope: crate::source_tree::ScopeHandle,
    path: Vec<BodyItemId>,
    /// The first token of the procedural block whose local constants
    /// [`local_constants`] binds, apart from the queries of its scope.
    block: Option<usize>,
    /// A typedef sees only variables declared before it (6.21).
    before: Option<usize>,
}
#[derive(Default)]
pub(in crate::ast) struct State {
    partial: HashMap<Key, PackedDimensions>,
    /// The class method signatures that discovery last published in each
    /// scope, by arena and scope.
    class_signatures:
        HashMap<(usize, crate::source_tree::ScopeHandle), std::sync::Arc<ClassSignatures>>,
    /// The declarations a query discovered in each scope, before the parts
    /// that depend on its operand, while the query's input and the set of
    /// specializations stay the same.
    settled: std::sync::Arc<HashMap<Key, Vec<std::sync::Arc<Settled>>>>,
    /// The last query context [`overlaid`] made, which the next query with
    /// the same base and input takes as it is: the queries of one
    /// declaration, such as the items of a parameter's assignment pattern,
    /// share both.
    overlaid: Option<std::sync::Arc<Overlaid>>,
}

/// A query context of [`State::overlaid`]. `base` and `input` are held so
/// that the identities of their tables stay unique.
struct Overlaid {
    base: PackedDimensions,
    input: PackedDimensions,
    context: PackedDimensions,
}

/// The most settled discoveries [`State::settled`] holds for one key: the
/// queries of a scope may alternate between a few own inputs, as constant
/// bindings that see only the argument names of the constant functions do.
const SETTLED_PER_KEY: usize = 4;

impl State {
    /// The state of a disposable session that binds constants for the
    /// session of `self`: it reads the scopes `self` has settled and the
    /// prefixes `self` has published, as a reentrant query of `self` does,
    /// while what it discovers itself stays its own, as its semantic types
    /// do.
    pub(in crate::ast) fn lend(&self) -> Self {
        Self {
            partial: self.partial.clone(),
            class_signatures: self.class_signatures.clone(),
            settled: self.settled.clone(),
            overlaid: None,
        }
    }
}

/// A settled discovery of [`State::settled`]. `input` is held so that the
/// identities of its tables stay unique.
struct Settled {
    /// Keeps the arena the key names from being freed for another arena at
    /// the same address, which would take this entry for its own.
    _arena: std::sync::Weak<celox_sv_syntax::Declarations>,
    input: PackedDimensions,
    specializations: usize,
    context: PackedDimensions,
}

/// Whether `a` and `b` hold the same tables: one is a clone of the other.
pub(in crate::ast) fn same_tables(a: &PackedDimensions, b: &PackedDimensions) -> bool {
    a.variables.identity() == b.variables.identity()
        && a.const_env.identity() == b.const_env.identity()
        && a.type_aliases.identity() == b.type_aliases.identity()
        && a.function_return_types.identity() == b.function_return_types.identity()
        && Arc::ptr_eq(&a.functions, &b.functions)
        && a.parameter_values.identity() == b.parameter_values.identity()
        && a.array_parameter_values.identity() == b.array_parameter_values.identity()
        && a.expression_signedness.identity() == b.expression_signedness.identity()
        && a.constant_indexed_base == b.constant_indexed_base
        && a.constant_function_bodies == b.constant_function_bodies
        && a.scope_types_complete == b.scope_types_complete
        && a.type_query == b.type_query
        && Arc::ptr_eq(&a.subroutine_param_shapes, &b.subroutine_param_shapes)
        && Arc::ptr_eq(&a.subroutine_directions, &b.subroutine_directions)
        && Arc::ptr_eq(&a.subroutine_param_names, &b.subroutine_param_names)
        && a.constant_types.ptr_eq(&b.constant_types)
        && a.class_scope == b.class_scope
        && a.constructor == b.constructor
        && a.method_name == b.method_name
        && a.scope_name == b.scope_name
}

/// The signature entries that discovering a scope's own declarations added
/// or changed, and the tables of the context they were bound in, held so
/// that their identities stay unique.
struct ClassSignatures {
    const_env: SharedEnv,
    type_aliases: SharedAliases,
    function_return_types: SharedMap<FunctionReturnMetadata>,
    specializations: usize,
    shapes: Vec<(String, Arc<Vec<VariableDimensions>>)>,
    names: Vec<(String, Vec<String>)>,
    returns: Vec<(String, FunctionReturnMetadata)>,
}
fn publish(state: &mut State, key: &Key, context: &PackedDimensions) {
    state.partial.insert(key.clone(), context.clone());
}
fn contains(outer: TokenRange, inner: TokenRange) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}
fn name(name: &celox_sv_syntax::Name) -> String {
    instances::normalize_identifier(&name.spelling)
}

struct Owners {
    frames: Vec<Vec<BodyItemId>>,
    path: Vec<BodyItemId>,
    subroutine: Option<SubroutineId>,
    statements: Vec<StatementId>,
}
fn owners(tree: &AnalysisContext<'_>, target: TokenRange) -> Converted<Owners> {
    let native = tree.declarations();
    let root = tree.body_membership()?;
    let mut result = Owners {
        frames: vec![root.clone()],
        path: Vec::new(),
        subroutine: None,
        statements: Vec::new(),
    };
    let mut pending = root.into_iter().rev().collect::<Vec<_>>();
    let mut seen = HashSet::default();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            return Err(AnalyzerError::Parse(
                "duplicate native query scope ownership".into(),
            ));
        }
        let item = native.body_item(id);
        if !contains(item.tokens, target) {
            continue;
        }
        match &item.kind {
            BodyItemKind::Region(items) => pending.extend(items.iter().rev()),
            BodyItemKind::Block { items, .. } | BodyItemKind::Unconverted { items, .. } => {
                result.path.push(id);
                result.frames.push(items.clone());
                pending.extend(items.iter().rev());
            }
            BodyItemKind::Conditional {
                then_body,
                otherwise,
                ..
            } => {
                for child in std::iter::once(then_body).chain(otherwise) {
                    if contains(native.body_item(*child).tokens, target) {
                        result.path.push(id);
                        result.frames.push(vec![*child]);
                        pending.push(*child);
                    }
                }
            }
            BodyItemKind::Case { arms, .. } => {
                for arm in arms {
                    if contains(native.body_item(arm.body).tokens, target) {
                        result.path.push(id);
                        result.frames.push(vec![arm.body]);
                        pending.push(arm.body);
                    }
                }
            }
            BodyItemKind::Loop { body, .. } => {
                if contains(native.body_item(*body).tokens, target) {
                    result.path.push(id);
                    result.frames.push(vec![*body]);
                    pending.push(*body);
                }
            }
            BodyItemKind::Subroutine(id) => {
                result.subroutine = Some(*id);
                result.statements = native.subroutine(*id).items.clone();
            }
            BodyItemKind::Procedure(id) => result.statements = vec![native.procedure(*id).body],
            BodyItemKind::Unit(_) => {
                return Err(AnalyzerError::Parse(
                    "query belongs to another native unit scope".into(),
                ));
            }
            _ => {}
        }
    }
    Ok(result)
}
fn direct(ids: &[BodyItemId], tree: &AnalysisContext<'_>) -> Converted<Vec<BodyItemId>> {
    let mut result = Vec::new();
    let mut pending = ids.iter().rev().copied().collect::<Vec<_>>();
    let mut seen = HashSet::default();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            return Err(AnalyzerError::Parse(
                "duplicate native declaration ownership".into(),
            ));
        }
        match &tree.declarations().body_item(id).kind {
            BodyItemKind::Region(items) => pending.extend(items.iter().rev()),
            _ => result.push(id),
        }
    }
    Ok(result)
}
fn type_with_dimensions(
    ty: Type,
    dimensions: &[celox_sv_syntax::Dimension],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Type> {
    containers::with_dimensions(ty, dimensions, tree, session, context)
}
fn same_shapes(a: &[VariableDimensions], b: &[VariableDimensions]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.same_declaration(b))
}

fn shape(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &mut PackedDimensions,
    name: String,
    ty: &Type,
    local: bool,
) {
    if context.constant_types.contains_key(&name) {
        context.constant_types.remove(&name);
    }
    let value = procedural::bound_dimensions_from_type(
        ty,
        &tree.functions,
        &mut session.types,
        &context.const_env,
    );
    if local {
        extend_query_local_dimensions(context, [(name, value)]);
    } else {
        context.insert(name, value);
    }
}
// Binding the declaration's type/ranges may reenter discovery and needs the
// completed prefix. The following table edit itself performs no queries. Drop
// only our own old snapshot during that edit, so ScopedMap need not copy its
// growing overlay on every declaration, then publish before the next query.
fn publish_shape(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    key: &Key,
    context: &mut PackedDimensions,
    name: String,
    ty: &Type,
    local: bool,
) {
    session.dimensions.partial.remove(key);
    shape(tree, session, context, name, ty, local);
    publish(&mut session.dimensions, key, context);
}
fn variables(
    declaration: &celox_sv_syntax::VariableDeclaration,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &mut PackedDimensions,
    key: &Key,
    local: bool,
) -> Converted<()> {
    let Some(base) = type_binding::bind(declaration.data_type, tree, session, context)? else {
        return Ok(());
    };
    publish_enum_constants(declaration.data_type, &base, tree, session, context)?;
    for variable in &declaration.variables {
        let ty = type_with_dimensions(base.clone(), &variable.dimensions, tree, session, context)?;
        publish_shape(
            tree,
            session,
            key,
            context,
            name(&variable.name),
            &ty,
            local,
        );
    }
    Ok(())
}
/// The value of local parameter `parameter`, bound with its declared type as
/// procedural lowering binds it (IEEE 1800-2023 6.20.2).
fn local_parameter_value(
    parameter: &celox_sv_syntax::Parameter,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Option<i128> {
    let mut bound = Vec::new();
    parameters::parameters_from_native(
        &[parameter],
        tree,
        session,
        &mut bound,
        true,
        &context.const_env,
        &context.type_aliases,
        &HashMap::default(),
    )
    .ok()?;
    let [bound] = bound.as_slice() else {
        return None;
    };
    let mut env = (*context.const_env).clone();
    let mut types = parameter_types_from_const_env(&env);
    let mut literals = HashMap::default();
    parameters::bind_parameter(tree, session, &mut env, &mut types, &mut literals, bound)
        .then(|| env.get(bound.name()).copied())
        .flatten()
}
fn parameter(
    parameter: &celox_sv_syntax::Parameter,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &mut PackedDimensions,
    key: &Key,
    local: bool,
) -> Converted<()> {
    let n = name(&parameter.name);
    let retained = context.constant_types.get(&n).cloned();
    if retained.is_some() {
        context.constant_types.remove(&n);
    }
    match &parameter.kind {
        ParameterKind::Type { default: Some(id) } => {
            if !context.type_aliases.contains_key(&n)
                && let Some(ty) = type_binding::bind(*id, tree, session, context)?
            {
                context.type_aliases.insert(n, ty);
            }
        }
        ParameterKind::Value {
            data_type,
            dimensions,
            default,
        } => {
            // A local parameter takes its value as procedural lowering binds
            // it: converted to the parameter's type.
            let value = if local && default.is_some() {
                local_parameter_value(parameter, tree, session, context)
            } else {
                None
            };
            // Elaborated bindings may shadow this authored parameter (notably
            // an implicit genvar localparam). Its scalar type markers then own
            // the type; restoring the outer declaration would lose that scope.
            let scalar_binding = !local
                && context.const_env.contains_key(&parameter_width_marker(&n))
                && !context
                    .const_env
                    .contains_key(&parameter_dimensions_marker(&n));
            if !scalar_binding
                && let Some(base) = type_binding::bind(*data_type, tree, session, context)?
            {
                let ty = type_with_dimensions(base, dimensions, tree, session, context)?;
                if !dimensions.is_empty() || !ty.packed_ranges().is_empty() {
                    publish_shape(tree, session, key, context, n.clone(), &ty, local);
                }
            }
            // After its shape, which hides an outer name as that of a local
            // variable does: a local parameter is a constant (6.20.2).
            if let Some(value) = value {
                context.const_env.insert(n.clone(), value);
            }
            // Retain only this declaration's final binding. An imported
            // parameter or enumerator with the same name belongs to another
            // declaration; an implicit genvar binding has no retained type.
            let binding = retained
                .filter(|ty| !local && ty.declares_parameter(tree, parameter))
                .or_else(|| {
                    parameters::native_constant_type(
                        parameter,
                        tree,
                        session,
                        context,
                        scalar_binding,
                    )
                });
            if let Some(binding) = binding {
                context.constant_types.insert(n, binding);
            }
        }
        _ => {}
    }
    publish(&mut session.dimensions, key, context);
    Ok(())
}
/// Discover declaration `id`, which `top` says is an item of the unit
/// rather than of a generate block.
fn declaration(
    id: BodyItemId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &mut PackedDimensions,
    key: &Key,
    top: bool,
) -> Converted<()> {
    let native = tree.declarations();
    match &native.body_item(id).kind {
        BodyItemKind::Data(id) => {
            if let celox_sv_syntax::DataDeclaration::Variables(data)
            | celox_sv_syntax::DataDeclaration::Constructed(data) = native.data_declaration(*id)
            {
                variables(data, tree, session, context, key, false)?;
            }
        }
        BodyItemKind::Net(id) => {
            let data = native.net_declaration(*id);
            if let Some(base) = type_binding::bind(data.data_type, tree, session, context)? {
                for variable in &data.variables {
                    let ty = type_with_dimensions(
                        base.clone(),
                        &variable.dimensions,
                        tree,
                        session,
                        context,
                    )?;
                    publish_shape(
                        tree,
                        session,
                        key,
                        context,
                        name(&variable.name),
                        &ty,
                        false,
                    );
                }
            }
        }
        BodyItemKind::Parameter(id) => {
            for item in &native.parameter_declaration(*id).parameters {
                parameter(item, tree, session, context, key, false)?;
            }
        }
        BodyItemKind::Dpi(_) | BodyItemKind::Subroutine(_) => {
            if let Some((ty, _)) = parameters::inline_enum(native, id)
                && let Some(declared) = type_binding::bind(ty, tree, session, context)?
            {
                publish_enum_constants(ty, &declared, tree, session, context)?;
                publish(&mut session.dimensions, key, context);
            }
        }
        BodyItemKind::TypeAlias(id) => {
            let alias = native.type_alias(*id);
            if let TypeAliasTarget::DataType(id) = alias.target
                && let Some(base) = type_binding::bind(id, tree, session, context)?
            {
                let mut ty = type_with_dimensions(base, &alias.dimensions, tree, session, context)?;
                // The typedef names its type, as when the scope's typedefs
                // are bound; that of a generate block is named by the path
                // of its elaborated scope.
                let generate = tree
                    .generate_scope
                    .as_ref()
                    .filter(|scope| scope.holds(native, alias.tokens))
                    .map(|scope| scope.path.as_ref());
                if (top || generate.is_some()) && !types::is_type_reference(native, alias) {
                    let scope = types::declaring_scope(
                        classes::enclosing_unit(tree.declarations(), alias.tokens),
                        tree.declarations(),
                        alias.tokens,
                        tree,
                        ty.has_enumeration(),
                        session,
                    );
                    ty.name_declaration(scope, || types::declaration_name(tree, alias, generate));
                }
                if context.constant_types.contains_key(&name(&alias.name)) {
                    context.constant_types.remove(&name(&alias.name));
                }
                publish_enum_constants(id, &ty, tree, session, context)?;
                context.type_aliases.insert(name(&alias.name), ty);
                publish(&mut session.dimensions, key, context);
            }
        }
        _ => {}
    }
    Ok(())
}
fn formal_types(
    subroutine: &celox_sv_syntax::Subroutine,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Vec<(FunctionArgumentMetadata, Type)>> {
    let mut result = Vec::new();
    let mut local = context.clone();
    let mut direction = ParamDirection::Input;
    let mut previous: Option<Type> = None;
    // A formal is declared in `local` only once a later formal is bound:
    // declaring it copies the tables `local` shares with `context`.
    let mut declared: Option<(String, Type)> = None;
    let groups = subroutine.ports.as_deref().into_iter().chain(
        subroutine
            .port_declarations
            .iter()
            .map(|group| group.ports.as_slice()),
    );
    for ports in groups {
        for port in ports {
            if let Some((name, ty)) = declared.take() {
                shape(tree, session, &mut local, name, &ty, true);
            }
            if let Some(d) = port.direction {
                if port.static_reference {
                    return Err(unsupported("ref static subroutine argument"));
                }
                direction = ParamDirection::declared(d, port.constant);
            }
            let data = tree.declarations().data_type(port.data_type);
            // A prototype's lone identifier that names no type is the
            // formal's name, its type omitted.
            let renamed = classes::prototype_formal_name(port, tree, session, &local);
            let omitted = renamed.is_some()
                || matches!(data.kind, DataTypeKind::Implicit)
                    && data.signed.is_none()
                    && data.packed_dimensions.is_empty();
            let forwarded = dpi::OpenArray::forwarded(port, tree, session, &local)?;
            let add_dimensions = forwarded.is_none();
            let mut base = if let Some((_, element)) = forwarded {
                element
            } else if port.direction.is_none() && omitted && previous.is_some() {
                previous.clone().unwrap()
            } else if renamed.is_some() {
                Type::new(TypeKind::Logic)
            } else {
                let Some(mut ty) = type_binding::bind(port.data_type, tree, session, &local)?
                else {
                    return Err(unsupported("unsupported function formal data type"));
                };
                if matches!(data.kind, DataTypeKind::Implicit) {
                    ty.kind = TypeKind::Logic;
                }
                ty
            };
            previous = Some(base.clone());
            if add_dimensions {
                base = type_with_dimensions(base, &port.dimensions, tree, session, &local)?;
            }
            let n = port
                .name
                .as_ref()
                .map(name)
                .or(renamed)
                .ok_or_else(|| unsupported("subroutine argument without a name"))?;
            declared = Some((n.clone(), base.clone()));
            // A method call can use the discovered signature before its
            // body binds. Keep the same storage as subroutine_formals:
            // a managed array formal receives a handle, not flat bits.
            if base.unpacked_struct().is_some() && !base.unpacked_ranges.is_empty() {
                semantic_types::bind_declared(
                    &mut session.types,
                    &tree.functions,
                    &mut base,
                    &local.const_env,
                );
                base = unpacked_structs::record_array_storage(base, tree, &session.types, &local)?;
            }
            result.push((
                FunctionArgumentMetadata {
                    name: n,
                    direction,
                    has_default: port.default.is_some(),
                },
                base,
            ));
        }
    }
    Ok(result)
}
fn signature(
    id: SubroutineId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &mut PackedDimensions,
    key: &Key,
) -> Converted<()> {
    let subroutine = tree.declarations().subroutine(id);
    let formals = formal_types(subroutine, tree, session, context)?;
    let result = return_type(subroutine, tree, session, context)?;
    // As in `publish_shape`, the table edits perform no queries.
    session.dimensions.partial.remove(key);
    publish_signature(
        name(&subroutine.name),
        formals,
        result,
        tree,
        session,
        context,
    );
    Ok(())
}
/// The return type of a function, `None` for a task.
fn return_type(
    subroutine: &celox_sv_syntax::Subroutine,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Option<Option<Type>>> {
    if subroutine.kind != SubroutineKind::Function {
        return Ok(None);
    }
    let mut ty = subroutine
        .return_type
        .map(|id| type_binding::bind(id, tree, session, context))
        .transpose()?
        .flatten();
    if subroutine.return_type.is_some_and(|id| {
        matches!(
            tree.declarations().data_type(id).kind,
            DataTypeKind::Implicit
        )
    }) && let Some(ty) = &mut ty
    {
        ty.kind = TypeKind::Logic;
    }
    // A call can bind against this signature before the body is bound.
    // Publish the same storage as the definition so indexing a managed
    // array of records reads its elements through the container handle.
    let ty = ty
        .map(|ty| unpacked_structs::record_array_storage(ty, tree, &session.types, context))
        .transpose()?;
    Ok(Some(ty))
}
/// The methods of `class` as subroutines `class::method`: a method that is
/// not static takes the handle `this` before its formals, and the
/// constructor, declared or implicit, returns `this` once it has
/// initialized it (IEEE 1800-2023 8.6, 8.7, 8.10).
/// The return types of the methods of the specializations `names`, made of
/// class templates that the scope of `tree` declares, as
/// [`all_class_signatures`] publishes them in the scope: those of their
/// declared methods and dispatchers, their built-in methods and their
/// constructors.
pub(in crate::ast) fn specialization_return_types(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    names: &[String],
    specializations: &HashMap<String, std::sync::Arc<classes::specializations::Specialization>>,
) -> Converted<HashMap<String, FunctionReturnMetadata>> {
    let mut context = PackedDimensions::default();
    let mut scopes =
        classes::specializations::ClassScopes::new(&context.const_env, &context.type_aliases);
    for name in names {
        let Some(class) = classes::declaration(tree, session, name) else {
            return Err(crate::ast::unsupported(format!("class `{name}`")));
        };
        let caller = session
            .discovering_specialization
            .replace(specializations[name].clone());
        let result = class_signatures(class, name, tree, session, &mut context, &mut scopes);
        session.discovering_specialization = caller;
        result?;
    }
    Ok(context
        .function_return_types
        .iter()
        .filter(|(method, _)| {
            names.iter().any(|name| {
                method
                    .strip_prefix(name.as_str())
                    .is_some_and(|rest| rest.starts_with("::"))
            })
        })
        .map(|(method, metadata)| (method.clone(), metadata.clone()))
        .collect())
}

fn class_signatures(
    class: &celox_sv_syntax::ClassDeclaration,
    class_name: &str,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &mut PackedDimensions,
    scopes: &mut classes::specializations::ClassScopes,
) -> Converted<()> {
    let Some(handle) = classes::handle_type(tree, session, class_name) else {
        return Ok(());
    };
    let this = (
        FunctionArgumentMetadata {
            name: classes::THIS.into(),
            direction: ParamDirection::Input,
            has_default: false,
        },
        handle.clone(),
    );
    let mut constructor = false;
    // Formals and results are bound in the scope of the specialization.
    let (env, aliases) = (context.const_env.clone(), context.type_aliases.clone());
    let signatures = scopes.with(
        session,
        class_name,
        &env,
        &aliases,
        |session: &mut Session, env: &SharedEnv, aliases: &SharedAliases| {
            let mut scope = context.clone();
            scope.class_base = Some(classes::specializations::class_base(
                session, class_name, context,
            ));
            scope.const_env = env.clone();
            scope.type_aliases = aliases.clone();
            method_signatures(
                class,
                class_name,
                tree,
                &scope,
                &this,
                &handle,
                &mut constructor,
                session,
            )
        },
    )?;
    drop((env, aliases));
    for (name, formals, result) in signatures {
        publish_signature(name, formals, result, tree, session, context);
    }
    class_builtin_signatures(
        class,
        class_name,
        tree,
        context,
        &handle,
        constructor,
        session,
    )
}

type Signature = (
    String,
    Vec<(FunctionArgumentMetadata, Type)>,
    Option<Option<Type>>,
);

/// The signatures of the declared methods of `class` as `class_name`, bound
/// in `scope`.
fn method_signatures(
    class: &celox_sv_syntax::ClassDeclaration,
    class_name: &str,
    tree: &AnalysisContext<'_>,
    scope: &PackedDimensions,
    this: &(FunctionArgumentMetadata, Type),
    handle: &Type,
    constructor: &mut bool,
    session: &mut Session,
) -> Converted<Vec<Signature>> {
    let mut signatures = Vec::new();
    for method in &class.methods {
        let subroutine = tree.declarations().subroutine(method.subroutine);
        let mut formals = formal_types(subroutine, tree, session, scope)?;
        if !method.qualifiers.is_static {
            formals.insert(0, this.clone());
        }
        let result = if subroutine.kind == SubroutineKind::Constructor {
            *constructor = true;
            Some(Some(handle.clone()))
        } else {
            return_type(subroutine, tree, session, scope)?
        };
        // A method that may be virtual also has a dispatcher (8.20).
        if !method.qualifiers.is_static && subroutine.kind != SubroutineKind::Constructor {
            signatures.push((
                classes::Class::dispatcher_name(class_name, &name(&subroutine.name)),
                formals.clone(),
                result.clone(),
            ));
        }
        signatures.push((
            classes::Class::subroutine_name(class_name, &name(&subroutine.name)),
            formals,
            result,
        ));
    }
    Ok(signatures)
}

/// Publish the built-in methods of `class` as `class_name`, and its
/// implicit constructor unless it declares one.
fn class_builtin_signatures(
    class: &celox_sv_syntax::ClassDeclaration,
    class_name: &str,
    tree: &AnalysisContext<'_>,
    context: &mut PackedDimensions,
    handle: &Type,
    constructor: bool,
    session: &mut Session,
) -> Converted<()> {
    for method in procedural::randomization::builtin_methods(class.base.is_none(), |hook| {
        class
            .methods
            .iter()
            .any(|method| name(&tree.declarations().subroutine(method.subroutine).name) == hook)
    }) {
        let mut formals = vec![(
            FunctionArgumentMetadata {
                name: classes::THIS.into(),
                direction: ParamDirection::Input,
                has_default: false,
            },
            handle.clone(),
        )];
        // Signature discovery must not require an otherwise unused class
        // to have a supported layout. A call validates the layout before
        // using this selection formal; lowering reports layout errors.
        let argument = procedural::randomization::randomization_method_argument(method, || {
            classes::shared_class(
                tree,
                class_name,
                &context.const_env,
                &context.type_aliases,
                session,
            )
            .map_or_else(
                |_| classes::unsigned_type(1),
                |layout| layout.selection_type(),
            )
        });
        if let Some((argument, ty)) = argument {
            let ty = semantic_types::bound_builtin(&mut session.types, &tree.functions, ty);
            formals.push((
                FunctionArgumentMetadata {
                    name: argument.into(),
                    direction: ParamDirection::Input,
                    has_default: false,
                },
                ty,
            ));
        }
        publish_signature(
            classes::Class::subroutine_name(class_name, method),
            formals,
            Some(
                match method {
                    "randomize" => Some(procedural::int_type()),
                    "get_randstate" => Some(procedural::randomization::string_type()),
                    _ => None,
                }
                .map(|ty| semantic_types::bound_builtin(&mut session.types, &tree.functions, ty)),
            ),
            tree,
            session,
            context,
        );
    }
    if !constructor && !class.interface {
        let this = (
            FunctionArgumentMetadata {
                name: classes::THIS.into(),
                direction: ParamDirection::Input,
                has_default: false,
            },
            handle.clone(),
        );
        publish_signature(
            classes::Class::subroutine_name(class_name, "new"),
            vec![this],
            Some(Some(handle.clone())),
            tree,
            session,
            context,
        );
    }
    // `$cast` to a variable of the class (8.16).
    let formal = |name: &str, direction| {
        (
            FunctionArgumentMetadata {
                name: name.into(),
                direction,
                has_default: false,
            },
            handle.clone(),
        )
    };
    publish_signature(
        classes::Class::cast_name(class_name),
        vec![
            formal(procedural::CAST_DESTINATION, ParamDirection::Inout),
            formal(procedural::CAST_SOURCE, ParamDirection::Input),
        ],
        Some(Some(semantic_types::bound_builtin(
            &mut session.types,
            &tree.functions,
            procedural::int_type(),
        ))),
        tree,
        session,
        context,
    );
    Ok(())
}
/// Publish the signatures of the methods of every class the current scope
/// declares, of each specialization of a parameterized class that the scope
/// names (IEEE 1800-2023 8.25).
pub(in crate::ast) fn all_class_signatures(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &mut PackedDimensions,
) {
    bind_class_signatures(tree, context, false, session);
}

/// [`all_class_signatures`]; with `retry`, the classes whose signatures fail
/// are bound again while that publishes more of them, as a signature may
/// name a method of a class bound after it. A class publishes its
/// signatures only when all of them bind.
fn bind_class_signatures(
    tree: &AnalysisContext<'_>,
    context: &mut PackedDimensions,
    retry: bool,
    session: &mut Session,
) {
    classes::specializations::collect(tree, session, context);
    // The classes of other scopes keep the signatures their scopes publish.
    let mut scopes =
        classes::specializations::ClassScopes::new(&context.const_env, &context.type_aliases);
    let mut failed = Vec::new();
    for class in classes::scope_declarations(tree) {
        for class_name in classes::specializations_of(tree, session, class) {
            if class_signatures(class, &class_name, tree, session, context, &mut scopes).is_err() {
                failed.push((class, class_name));
            }
        }
    }
    while retry && !failed.is_empty() {
        let before = failed.len();
        failed.retain(|(class, class_name)| {
            class_signatures(class, class_name, tree, session, context, &mut scopes).is_err()
        });
        if failed.len() == before {
            break;
        }
    }
    session.class_specializations_frozen = true;
}

/// The signatures of the classes of the current scope and of its other
/// subroutines, bound once from `base` and the scope's own declarations
/// `scope`, without those around a query, and kept while `base` and the set
/// of specializations stay the same. Each query and each of its discovery
/// passes publishes them again instead of binding every class again.
fn scope_class_signatures(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    scope: &[BodyItemId],
    key: &Key,
    base: &PackedDimensions,
) -> Converted<std::sync::Arc<ClassSignatures>> {
    let cache_key = (
        tree.declarations() as *const _ as usize,
        tree.scope_handle(),
    );
    let specializations = session.class_specializations.len();
    if let Some(cached) = session
        .dimensions
        .class_signatures
        .get(&cache_key)
        .filter(|cached| {
            cached.specializations == specializations
                && (cached.const_env.identity() == base.const_env.identity()
                    || *cached.const_env == *base.const_env)
                && (cached.type_aliases.identity() == base.type_aliases.identity()
                    || *cached.type_aliases == *base.type_aliases)
                && (cached.function_return_types.identity()
                    == base.function_return_types.identity()
                    || *cached.function_return_types == *base.function_return_types)
        })
    {
        return Ok(cached.clone());
    }
    #[cfg(test)]
    super::CLASS_SIGNATURE_BINDINGS.with(|count| count.set(count.get() + 1));
    let mut bound = base.clone();
    settle(
        &[scope.to_vec()],
        tree,
        session,
        key,
        &mut bound,
        Classes::Bind,
    )?;
    // Only the methods of the scope's classes, `class::method`: the scope's
    // other subroutines are discovered with each query, where a generate
    // block may hide them.
    let classes = classes::scope_declarations(tree)
        .flat_map(|class| classes::specializations_of(tree, session, class))
        .collect::<HashSet<_>>();
    fn changed<V: Clone>(
        classes: &HashSet<String>,
        before: &HashMap<String, V>,
        after: &HashMap<String, V>,
        same: impl Fn(&V, &V) -> bool,
    ) -> Vec<(String, V)> {
        after
            .iter()
            .filter(|(name, value)| {
                name.rsplit_once("::")
                    .is_some_and(|(owner, _)| classes.contains(owner))
                    && before.get(*name).is_none_or(|old| !same(old, *value))
            })
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect()
    }
    let signatures = std::sync::Arc::new(ClassSignatures {
        const_env: base.const_env.clone(),
        type_aliases: base.type_aliases.clone(),
        function_return_types: base.function_return_types.clone(),
        specializations: session.class_specializations.len(),
        shapes: changed(
            &classes,
            &base.subroutine_param_shapes,
            &bound.subroutine_param_shapes,
            |a, b| same_shapes(a, b),
        ),
        names: changed(
            &classes,
            &base.subroutine_param_names,
            &bound.subroutine_param_names,
            |a, b| a == b,
        ),
        returns: changed(
            &classes,
            &base.function_return_types,
            &bound.function_return_types,
            |a, b| a == b,
        ),
    });
    session
        .dimensions
        .class_signatures
        .insert(cache_key, signatures.clone());
    Ok(signatures)
}

impl ClassSignatures {
    fn publish(&self, session: &mut Session, context: &mut PackedDimensions) {
        if !self.shapes.is_empty() {
            Arc::make_mut(&mut context.subroutine_param_shapes).extend(self.shapes.iter().cloned());
        }
        if !self.names.is_empty() {
            Arc::make_mut(&mut context.subroutine_param_names).extend(self.names.iter().cloned());
        }
        if !self.returns.is_empty() {
            context
                .function_return_types
                .extend(self.returns.iter().cloned());
        }
        session.class_specializations_frozen = true;
    }
}

/// Discover the declarations of `frames` in `context` until they settle,
/// with the class signatures `classes` gives.
fn settle(
    frames: &[Vec<BodyItemId>],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    key: &Key,
    context: &mut PackedDimensions,
    classes: Classes<'_>,
) -> Converted<()> {
    // Resolve forward return-range dependencies using the same published prefix
    // as value declarations. Each pass publishes useful metadata before queries
    // in subsequent ranges recurse; no native call stack follows dependency depth.
    let declarations = frames.iter().map(Vec::len).sum::<usize>();
    let Classes::Bind = classes else {
        for _ in 0..=declarations {
            let before = context.clone();
            subroutine_signatures(frames, tree, key, context, session);
            classes.publish(session, context);
            publish(&mut session.dimensions, key, context);
            declare(frames, tree, key, context, session)?;
            if *context == before {
                break;
            }
        }
        return Ok(());
    };
    // The class signatures are bound once the declarations settle, and bound
    // again only when the declarations or the specializations change after
    // that: a pass that changes neither would bind the same signatures. A
    // signature naming a method of a class bound after it is retried within
    // the binding.
    // The first pass makes the specializations the declarations may name
    // before declaring them, as binding the signatures does.
    let mut bound: Option<(PackedDimensions, usize)> = None;
    let unchanged = |bound: &Option<(PackedDimensions, usize)>,
                     context: &PackedDimensions,
                     specializations: usize| {
        bound
            .as_ref()
            .is_some_and(|(after, count)| after == context && *count == specializations)
    };
    for pass in 0..=2 * declarations + 1 {
        let before = context.clone();
        subroutine_signatures(frames, tree, key, context, session);
        if pass == 0 {
            classes::specializations::collect(tree, session, context);
            session.class_specializations_frozen = true;
        }
        declare(frames, tree, key, context, session)?;
        if *context != before {
            continue;
        }
        if unchanged(&bound, context, session.class_specializations.len()) {
            return Ok(());
        }
        #[cfg(test)]
        super::SETTLE_CLASS_BINDINGS.with(|count| count.set(count.get() + 1));
        bind_class_signatures(tree, context, true, session);
        publish(&mut session.dimensions, key, context);
        bound = Some((context.clone(), session.class_specializations.len()));
    }
    // Declarations that never settle still get the signatures of the last
    // pass, as every pass binds them.
    if !unchanged(&bound, context, session.class_specializations.len()) {
        bind_class_signatures(tree, context, true, session);
        publish(&mut session.dimensions, key, context);
    }
    Ok(())
}

/// Publish the signatures of the subroutines and DPI imports of `frames`.
fn subroutine_signatures(
    frames: &[Vec<BodyItemId>],
    tree: &AnalysisContext<'_>,
    key: &Key,
    context: &mut PackedDimensions,
    session: &mut Session,
) {
    let native = tree.declarations();
    for frame in frames {
        for id in frame {
            if let BodyItemKind::Subroutine(id) = native.body_item(*id).kind
                && native.subroutine(id).scope.is_empty()
            {
                let _ = signature(id, tree, session, context, key);
                publish(&mut session.dimensions, key, context);
            } else if let BodyItemKind::Dpi(id) = native.body_item(*id).kind
                && let Ok(import) = dpi::import(id, tree, session, context)
                && let Some(metadata) = FunctionReturnMetadata::from_dpi(&import, session)
            {
                session.dimensions.partial.remove(key);
                context
                    .function_return_types
                    .insert(import.name().to_string(), metadata);
                publish(&mut session.dimensions, key, context);
            }
        }
    }
}

/// Discover the header parameters and ports of the scope and the
/// declarations of `frames`.
fn declare(
    frames: &[Vec<BodyItemId>],
    tree: &AnalysisContext<'_>,
    key: &Key,
    context: &mut PackedDimensions,
    session: &mut Session,
) -> Converted<()> {
    if let Ok(unit) = tree.root_unit() {
        if let Some(parameters) = &unit.parameters {
            for parameter_node in parameters {
                let _ = parameter(parameter_node, tree, session, context, key, false);
            }
        }
        for index in tree.header_port_ids()? {
            let port = &unit.ports[index];
            if let Some(id) = port.data_type
                && let Ok(Some(base)) = type_binding::bind(id, tree, session, context)
                && let Ok(ty) = type_with_dimensions(base, &port.dimensions, tree, session, context)
                && let celox_sv_syntax::PortKind::Named(n) = &port.kind
            {
                publish_shape(tree, session, key, context, name(n), &ty, false);
            }
        }
    }
    for (depth, frame) in frames.iter().enumerate() {
        for id in frame {
            let _ = declaration(*id, tree, session, context, key, depth == 0);
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Classes<'a> {
    /// Bind the signatures of the scope's classes once its declarations
    /// settle.
    Bind,
    /// Publish signatures bound before.
    Published(&'a ClassSignatures),
}

impl Classes<'_> {
    fn publish(self, session: &mut Session, context: &mut PackedDimensions) {
        if let Self::Published(signatures) = self {
            signatures.publish(session, context);
        }
    }
}

fn publish_signature(
    n: String,
    formals: Vec<(FunctionArgumentMetadata, Type)>,
    result: Option<Option<Type>>,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &mut PackedDimensions,
) {
    let arguments = formals
        .iter()
        .map(|(argument, _)| argument.clone())
        .collect::<Arc<[_]>>();
    // Each pass of a discovery publishes every signature again: an
    // unchanged one leaves the tables, which snapshots may share, alone.
    let shapes = formals
        .iter()
        .map(|(_, ty)| {
            procedural::bound_dimensions_from_type(
                ty,
                &tree.functions,
                &mut session.types,
                &context.const_env,
            )
        })
        .collect::<Vec<_>>();
    if !context
        .subroutine_param_shapes
        .get(&n)
        .is_some_and(|old| same_shapes(old, &shapes))
    {
        Arc::make_mut(&mut context.subroutine_param_shapes).insert(n.clone(), Arc::new(shapes));
    }
    let names = formals
        .iter()
        .map(|(argument, _)| argument.name.clone())
        .collect::<Vec<_>>();
    if context.subroutine_param_names.get(&n) != Some(&names) {
        Arc::make_mut(&mut context.subroutine_param_names).insert(n.clone(), names);
    }
    if let Some(ty) = result {
        let metadata =
            FunctionReturnMetadata::from_type(tree, session, ty.as_ref(), arguments, context);
        if context.function_return_types.get(&n) != Some(&metadata) {
            context.function_return_types.insert(n, metadata);
        }
    }
}
fn local_declaration(
    item: &LocalDeclaration,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &mut PackedDimensions,
    key: &Key,
) -> Converted<()> {
    match item {
        LocalDeclaration::Variables(data) | LocalDeclaration::Constructed(data) => {
            variables(data, tree, session, context, key, true)?
        }
        LocalDeclaration::Parameters(id) => {
            for parameter_node in &tree.declarations().parameter_declaration(*id).parameters {
                parameter(parameter_node, tree, session, context, key, true)?;
            }
        }
        LocalDeclaration::TypeAlias(id) => {
            let alias = tree.declarations().type_alias(*id);
            // Bound as procedural lowering binds it, with the same identity
            // and its bounds frozen in its own scope.
            if let TypeAliasTarget::DataType(id) = alias.target
                && let Some(ty) = types::bind_local_alias(
                    tree,
                    session,
                    alias,
                    &context.const_env,
                    &context.type_aliases,
                    None,
                    &mut EnumMemberConstants::default(),
                )?
            {
                if context.constant_types.contains_key(&name(&alias.name)) {
                    context.constant_types.remove(&name(&alias.name));
                }
                publish_enum_constants(id, &ty, tree, session, context)?;
                context.type_aliases.insert(name(&alias.name), ty);
            }
        }
        _ => {}
    }
    Ok(())
}
/// Bind the local parameters and typedefs of the procedural blocks around
/// `target`, a type inside a subroutine or procedure, in `context`, each in
/// its own block as a query there binds them, so that the specializations
/// the type names are discovered with those of the declarations of the scope
/// (IEEE 1800-2023 6.18, 6.20.2, 8.25).
pub(in crate::ast) fn local_constants(
    target: TokenRange,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &mut PackedDimensions,
) -> Converted<()> {
    let native = tree.declarations();
    // The body around `target`: of the innermost subroutine, or of a
    // procedure.
    let roots = native
        .subroutines
        .iter()
        .filter(|subroutine| contains(subroutine.body_tokens, target))
        .min_by_key(|subroutine| subroutine.body_tokens.end - subroutine.body_tokens.start)
        .map(|subroutine| (subroutine.body_tokens, subroutine.items.clone()))
        .or_else(|| {
            native
                .procedures
                .iter()
                .map(|procedure| (native.statement(procedure.body).tokens, procedure.body))
                .find(|(tokens, _)| contains(*tokens, target))
                .map(|(tokens, body)| (tokens, vec![body]))
        });
    let Some((body, roots)) = roots else {
        return Ok(());
    };
    let key = Key {
        arena: native as *const _ as usize,
        scope: tree.scope_handle(),
        path: Vec::new(),
        block: Some(body.start),
        before: None,
    };
    let result = lexical_scopes(&roots, target, tree, None).and_then(|scopes| {
        for lexical in scopes {
            let Lexical::Statements(items) = lexical else {
                continue;
            };
            for id in items {
                if let StatementKind::Declaration(
                    item @ (LocalDeclaration::Parameters(_) | LocalDeclaration::TypeAlias(_)),
                ) = &native.statement(id).kind
                {
                    local_declaration(item, tree, session, context, &key)?;
                }
            }
        }
        Ok(())
    });
    session.dimensions.partial.remove(&key);
    result
}
/// A lexical scope of a procedural body.
enum Lexical {
    Statements(Vec<StatementId>),
    For(Vec<celox_sv_syntax::ForVariableDeclaration>),
    Foreach(Vec<celox_sv_syntax::Name>),
}
/// The lexical scopes among the statements `ids` that contain `target`,
/// outer scopes first.
fn lexical_scopes(
    ids: &[StatementId],
    target: TokenRange,
    tree: &AnalysisContext<'_>,
    inside: Option<TokenRange>,
) -> Converted<Vec<Lexical>> {
    let mut scopes = Vec::new();
    if inside.is_none() {
        scopes.push(Lexical::Statements(ids.to_vec()));
    }
    let mut pending = ids.iter().rev().copied().collect::<Vec<_>>();
    let mut seen = HashSet::default();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            return Err(AnalyzerError::Parse(
                "duplicate native query statement ownership".into(),
            ));
        }
        let statement = tree.declarations().statement(id);
        if !contains(statement.tokens, target) {
            continue;
        }
        if inside.is_some_and(|scope| contains(statement.tokens, scope)) {
            pending.extend(statement.kind.children());
            continue;
        }
        match &statement.kind {
            StatementKind::Block { items, .. } | StatementKind::Parallel { items, .. } => {
                scopes.push(Lexical::Statements(items.clone()))
            }
            StatementKind::Loop {
                kind: celox_sv_syntax::LoopSyntax::For(header),
                ..
            } => {
                if let Some(celox_sv_syntax::ForInitialization::Declarations(declarations)) =
                    &header.initialization
                {
                    scopes.push(Lexical::For(declarations.clone()));
                }
            }
            StatementKind::Loop {
                kind: celox_sv_syntax::LoopSyntax::Foreach(header),
                ..
            } => scopes.push(Lexical::Foreach(
                header.variables.iter().flatten().cloned().collect(),
            )),
            _ => {}
        }
        pending.extend(statement.kind.children());
    }
    Ok(scopes)
}
/// Whether a declaration around `target` gives `wanted` to something other
/// than a typedef of the scope itself: a declaration of the blocks, of the
/// subroutine or of the nested scopes around `target`, or one of the scope
/// or its header that is no typedef. Where `target` is, such a declaration
/// hides a type of that name which the tables of a query bind (IEEE
/// 1800-2023 23.9). A type parameter hides none: its type is the one the
/// tables bind, which its discovery leaves alone. An item whose names the
/// syntax does not tell declares `wanted` when it spells it.
pub(in crate::ast) fn hides_type_name(
    tree: &AnalysisContext<'_>,
    target: TokenRange,
    wanted: &str,
) -> Converted<bool> {
    hides(tree, target, wanted, Hidden::TypeName)
}

/// Whether a declaration nested in the scope around `target` declares
/// `wanted`: one of the blocks, of the subroutine or of the nested scopes
/// around `target`, such as a class. Where `target` is, such a declaration
/// hides an item of the scope itself of that name (IEEE 1800-2023 23.9). An
/// import there may bring any name (26.3). A block restricts the search to scopes
/// nested inside that generate block.
pub(in crate::ast) fn hides_scope_item(
    tree: &AnalysisContext<'_>,
    target: TokenRange,
    wanted: &str,
    block: Option<TokenRange>,
) -> Converted<bool> {
    hides(tree, target, wanted, Hidden::ScopeItem(block))
}

/// The declaration of the variable that name `wanted` at `target` denotes,
/// when the nearest declaration of the name is a variable or a net of the
/// generate block immediately around `target`: none when the name is a
/// formal, the result or a local of the subroutine or the statements around
/// it, when the block declares the name as anything else as well (an
/// enumeration member, a parameter, a type, a genvar, an import), or when
/// the declaration is further out, where the declarations between may give
/// the names of its type another meaning (IEEE 1800-2023 23.9). A method
/// declared outside its class sees the members of the class, which the
/// syntax around it does not tell (8.24).
pub(in crate::ast) fn nearest_block_variable(
    tree: &AnalysisContext<'_>,
    target: TokenRange,
    wanted: &str,
) -> Converted<Option<BodyItemId>> {
    if hides(tree, target, wanted, Hidden::MarkedVariable)? {
        return Ok(None);
    }
    let native = tree.declarations();
    let owners = owners(tree, target)?;
    // The items of the scope itself are no block's.
    let [_, .., frame] = owners.frames.as_slice() else {
        return Ok(None);
    };
    let named = |declared: &celox_sv_syntax::Name| name(declared) == wanted;
    let mut variable = None;
    for id in direct(frame, tree)? {
        let item = native.body_item(id);
        let declares = match &item.kind {
            BodyItemKind::Loop { variable, .. } => named(variable),
            // An import may declare any name (26.3).
            BodyItemKind::PackageBinding(_) => true,
            BodyItemKind::Modport(_)
            | BodyItemKind::Covergroup(_)
            | BodyItemKind::Unconverted { .. } => native
                .token_slice()
                .range(item.tokens.range())
                .any(|token| instances::normalize_identifier(token.text) == wanted),
            _ => imports::item_names(id, tree).contains(wanted),
        };
        if !declares {
            continue;
        }
        let declared_variable = match &item.kind {
            BodyItemKind::Data(data) => match native.data_declaration(*data) {
                celox_sv_syntax::DataDeclaration::Variables(value)
                | celox_sv_syntax::DataDeclaration::Constructed(value) => {
                    value.variables.iter().any(|variable| named(&variable.name))
                }
                celox_sv_syntax::DataDeclaration::Unconverted(_) => false,
            },
            BodyItemKind::Net(net) => native
                .net_declaration(*net)
                .variables
                .iter()
                .any(|variable| named(&variable.name)),
            _ => false,
        };
        // An enumeration member the type of the declaration declares is
        // no variable either.
        if !declared_variable || variable.is_some() {
            return Ok(None);
        }
        variable = Some(id);
    }
    Ok(variable)
}

/// What the declarations around a name may hide.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hidden {
    /// A type that the tables of a query bind: [`hides_type_name`].
    TypeName,
    /// An item of the scope itself: [`hides_scope_item`].
    ScopeItem(Option<TokenRange>),
    /// A variable of a generate block: [`nearest_block_variable`].
    MarkedVariable,
}

fn hides(
    tree: &AnalysisContext<'_>,
    target: TokenRange,
    wanted: &str,
    hidden: Hidden,
) -> Converted<bool> {
    let native = tree.declarations();
    let named = |declared: &celox_sv_syntax::Name| name(declared) == wanted;
    let spelled = |tokens: TokenRange| {
        !contains(tokens, target)
            && native
                .token_slice()
                .range(tokens.range())
                .any(|token| instances::normalize_identifier(token.text) == wanted)
    };
    let member = |id: celox_sv_syntax::TypeId| {
        matches!(
            &native.data_type(id).kind,
            DataTypeKind::Enum { items, .. } if items.iter().any(|item| named(&item.name))
        )
    };
    let parameter = |parameter: &celox_sv_syntax::Parameter| match &parameter.kind {
        ParameterKind::Type { .. } => hidden != Hidden::TypeName && named(&parameter.name),
        ParameterKind::Value { data_type, .. } => named(&parameter.name) || member(*data_type),
    };
    // An import may declare any name (26.3): the one it spells, or any
    // through a wildcard.
    let import = |tokens: TokenRange| hidden != Hidden::TypeName || spelled(tokens);
    if hidden == Hidden::TypeName
        && let Ok(unit) = tree.root_unit()
        && (unit.parameters.iter().flatten().any(parameter)
            || unit.ports.iter().any(|port| match &port.kind {
                celox_sv_syntax::PortKind::Named(port)
                | celox_sv_syntax::PortKind::Explicit { name: port, .. } => named(port),
                celox_sv_syntax::PortKind::NonAnsi(Some(port)) => {
                    spelled(native.expression(*port).tokens)
                }
                celox_sv_syntax::PortKind::NonAnsi(None) | celox_sv_syntax::PortKind::Wildcard => {
                    false
                }
            }))
    {
        return Ok(true);
    }
    let owners = owners(tree, target)?;
    // The index of a generate loop around `target` is a constant of each
    // of its blocks (27.4), which hides an item of the scope.
    let declaring_scope = match hidden {
        Hidden::ScopeItem(scope) => scope,
        _ => None,
    };
    let declaring_depth = declaring_scope.map_or(0, |scope| {
        owners
            .path
            .iter()
            .take_while(|id| contains(native.body_item(**id).tokens, scope))
            .count()
    });
    if matches!(hidden, Hidden::ScopeItem(_))
        && owners.path.iter().skip(declaring_depth).any(|id| {
            matches!(&native.body_item(*id).kind,
                BodyItemKind::Loop { variable, .. } if named(variable))
        })
    {
        return Ok(true);
    }
    // The items of the scope and of its blocks replace no marker.
    let frames: &[Vec<BodyItemId>] = if hidden == Hidden::MarkedVariable {
        &[]
    } else {
        &owners.frames
    };
    for (depth, frame) in frames.iter().enumerate() {
        // The items of the scope itself hide none of them.
        if matches!(hidden, Hidden::ScopeItem(_)) && depth <= declaring_depth {
            continue;
        }
        for id in direct(frame, tree)? {
            let item = native.body_item(id);
            let declares = match &item.kind {
                // The typedef whose type the tables bind.
                BodyItemKind::TypeAlias(alias)
                    if depth == 0 && named(&native.type_alias(*alias).name) =>
                {
                    false
                }
                BodyItemKind::Data(data)
                    if matches!(
                        native.data_declaration(*data),
                        celox_sv_syntax::DataDeclaration::Unconverted(_)
                    ) =>
                {
                    spelled(item.tokens)
                }
                BodyItemKind::Parameter(declaration) => native
                    .parameter_declaration(*declaration)
                    .parameters
                    .iter()
                    .any(parameter),
                BodyItemKind::Data(_)
                | BodyItemKind::Net(_)
                | BodyItemKind::TypeAlias(_)
                | BodyItemKind::Subroutine(_)
                | BodyItemKind::Dpi(_)
                | BodyItemKind::Specify(_)
                | BodyItemKind::Clocking(_)
                | BodyItemKind::Instance(_) => imports::item_names(id, tree).contains(wanted),
                BodyItemKind::Unconverted { category, .. } if category == "let" => {
                    native.lets.iter().any(|declaration| {
                        declaration.tokens.start == item.tokens.start && named(&declaration.name)
                    })
                }
                BodyItemKind::Unconverted { category, .. } if category == "class" => {
                    imports::item_names(id, tree).contains(wanted)
                }
                BodyItemKind::Loop { variable, .. } => named(variable),
                BodyItemKind::CheckerInstance { name, .. } => named(name),
                BodyItemKind::PackageBinding(_) => import(item.tokens),
                BodyItemKind::Modport(_)
                | BodyItemKind::Covergroup(_)
                | BodyItemKind::Unconverted { .. } => spelled(item.tokens),
                BodyItemKind::Assign(_)
                | BodyItemKind::Defparam(_)
                | BodyItemKind::ElaborationTask(_)
                | BodyItemKind::LogicGate(_)
                | BodyItemKind::Procedure(_)
                | BodyItemKind::Time(_)
                | BodyItemKind::Unit(_)
                | BodyItemKind::Assertion(_)
                | BodyItemKind::Region(_)
                | BodyItemKind::Block { .. }
                | BodyItemKind::Conditional { .. }
                | BodyItemKind::Case { .. } => false,
            };
            if declares {
                return Ok(true);
            }
        }
    }
    let declared_in_subroutine = owners.subroutine.is_some_and(|id| {
        declaring_scope.is_some_and(|scope| contains(native.subroutine(id).tokens, scope))
    });
    if let Some(id) = owners.subroutine
        && !declared_in_subroutine
    {
        let subroutine = native.subroutine(id);
        if hidden == Hidden::MarkedVariable && !subroutine.scope.is_empty() {
            return Ok(true);
        }
        // In its body, the name of a function is also its result (13.4.1).
        if hidden != Hidden::TypeName && named(&subroutine.name) {
            return Ok(true);
        }
        let ports = subroutine.ports.as_deref().into_iter().flatten().chain(
            subroutine
                .port_declarations
                .iter()
                .flat_map(|group| &group.ports),
        );
        for port in ports {
            // A prototype's lone identifier may be the name of its formal.
            if port
                .name
                .as_ref()
                .map_or_else(|| spelled(port.tokens), named)
            {
                return Ok(true);
            }
        }
    }
    let local_scope = declaring_scope.filter(|scope| {
        declared_in_subroutine
            || owners
                .statements
                .iter()
                .any(|id| contains(native.statement(*id).tokens, *scope))
    });
    for lexical in lexical_scopes(&owners.statements, target, tree, local_scope)? {
        let declares = match lexical {
            Lexical::Statements(items) => items.into_iter().any(|id| {
                let statement = native.statement(id);
                match &statement.kind {
                    StatementKind::Declaration(
                        LocalDeclaration::Variables(data) | LocalDeclaration::Constructed(data),
                    ) => {
                        data.variables.iter().any(|variable| named(&variable.name))
                            || member(data.data_type)
                    }
                    StatementKind::Declaration(LocalDeclaration::Parameters(id)) => native
                        .parameter_declaration(*id)
                        .parameters
                        .iter()
                        .any(parameter),
                    StatementKind::Declaration(LocalDeclaration::TypeAlias(id)) => {
                        let alias = native.type_alias(*id);
                        named(&alias.name)
                            || matches!(alias.target, TypeAliasTarget::DataType(id) if member(id))
                    }
                    StatementKind::Declaration(LocalDeclaration::PackageBinding(_)) => {
                        import(statement.tokens)
                    }
                    StatementKind::Declaration(LocalDeclaration::Let(tokens)) => native
                        .lets
                        .iter()
                        .any(|item| item.tokens.start == tokens.start && named(&item.name)),
                    StatementKind::Declaration(LocalDeclaration::Unconverted(_)) => {
                        spelled(statement.tokens)
                    }
                    _ => false,
                }
            }),
            Lexical::For(declarations) => declarations.iter().any(|declaration| {
                declaration
                    .variables
                    .iter()
                    .any(|variable| named(&variable.name))
            }),
            Lexical::Foreach(names) => names.iter().any(named),
        };
        if declares {
            return Ok(true);
        }
    }
    Ok(false)
}
fn statement_scope(
    ids: &[StatementId],
    target: TokenRange,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &mut PackedDimensions,
    key: &Key,
) -> Converted<()> {
    let scopes = lexical_scopes(ids, target, tree, None)?;
    for lexical in scopes {
        match lexical {
            Lexical::Statements(items) => {
                for id in items {
                    if let StatementKind::Declaration(item) =
                        &tree.declarations().statement(id).kind
                    {
                        local_declaration(item, tree, session, context, key)?;
                        publish(&mut session.dimensions, key, context);
                    }
                }
            }
            Lexical::For(declarations) => {
                for declaration in declarations {
                    if let Some(ty) =
                        type_binding::bind(declaration.data_type, tree, session, context)?
                    {
                        for variable in declaration.variables {
                            publish_shape(
                                tree,
                                session,
                                key,
                                context,
                                name(&variable.name),
                                &ty,
                                true,
                            );
                        }
                    }
                }
            }
            Lexical::Foreach(names) => {
                let ty = type_binding::builtin_type("int", None)
                    .ok_or_else(|| unsupported("foreach index type"))?;
                for n in names {
                    publish_shape(tree, session, key, context, name(&n), &ty, true);
                }
            }
        }
    }
    Ok(())
}

/// `base` with the declarations of `input` overlaid (see [`overlay`]),
/// the context of the last query if it had the same base and input.
fn overlaid(
    state: &mut State,
    mut base: PackedDimensions,
    input: &PackedDimensions,
) -> PackedDimensions {
    if let Some(last) = &state.overlaid
        && same_overlay_input(&last.input, input)
        && last.base == base
    {
        return last.context.clone();
    }
    let unchanged = base.clone();
    overlay(&mut base, input);
    state.overlaid = Some(std::sync::Arc::new(Overlaid {
        base: unchanged,
        input: input.clone(),
        context: base.clone(),
    }));
    base
}

/// Whether [`overlay`] reads the same tables of `a` and `b`: each table is
/// the same snapshot.
fn same_overlay_input(a: &PackedDimensions, b: &PackedDimensions) -> bool {
    a.variables.identity() == b.variables.identity()
        && a.const_env.identity() == b.const_env.identity()
        && a.type_aliases.identity() == b.type_aliases.identity()
        && a.function_return_types.identity() == b.function_return_types.identity()
        && a.parameter_values.identity() == b.parameter_values.identity()
        && a.constant_types.ptr_eq(&b.constant_types)
        && a.class_base == b.class_base
        && a.class_scope == b.class_scope
        && a.constructor == b.constructor
}

fn overlay(context: &mut PackedDimensions, input: &PackedDimensions) {
    context.extend(
        input
            .iter()
            .map(|(name, shape)| (name.clone(), shape.clone())),
    );
    // Discovery starts from the scope's constants. Most queries supply
    // that same table or a subset of it. Only insert changed bindings so
    // rebuilding an overlay does not copy an entire package's trie.
    if !context.const_env.ptr_eq(&input.const_env) {
        for (name, value) in input.const_env.iter() {
            if context.const_env.get(name) != Some(value) {
                context.const_env.insert(name.clone(), *value);
            }
        }
    }
    context.type_aliases.extend(input.type_aliases.clone());
    context
        .function_return_types
        .extend(input.function_return_types.clone());
    context.parameter_values = input.parameter_values.clone();
    // A specialization's parameters hide the constants of the scope around
    // its class, and its enumeration constants those of the scope.
    if let Some(base) = &input.class_base {
        for key in base.0.const_env.keys() {
            if !input.const_env.contains_key(key) {
                context.const_env.remove(key);
            }
        }
        for (name, binding) in input.constant_types.iter() {
            if base.0.constant_types.get(name) != Some(binding) {
                context.constant_types.insert(name.clone(), binding.clone());
            }
        }
        context.class_scope = input.class_scope.clone();
        context.constructor = input.constructor;
        context.class_base = input.class_base.clone();
    }
    if !input.constant_types.is_empty() {
        for (name, binding) in input.constant_types.iter() {
            if !context.constant_types.contains_key(name) {
                context.constant_types.insert(name.clone(), binding.clone());
            }
        }
    }
}
fn finish(mut context: PackedDimensions) -> PackedDimensions {
    let signedness = context
        .iter()
        .map(|(name, shape)| (name.clone(), shape.signed))
        .collect::<Vec<_>>();
    context.expression_signedness.extend(signedness);
    context.functions = Arc::default();
    context.type_query = true;
    context
}
/// The declarations of the scope of a query with owners `owners`, discovered
/// from `input`, before the parts that depend on the query's operand.
fn settle_scope(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    owners: &Owners,
    key: &Key,
    input: &PackedDimensions,
) -> Converted<PackedDimensions> {
    #[cfg(test)]
    super::SCOPE_SETTLES.with(|count| count.set(count.get() + 1));
    let mut context = input.clone();
    for (name, binding) in &scope::imported(tree).constant_types {
        context
            .constant_types
            .entry(name.clone())
            .or_insert_with(|| binding.clone());
    }
    for (name, metadata) in &scope::imported(tree).function_return_types {
        context
            .function_return_types
            .entry(name.clone())
            .or_insert_with(|| metadata.clone());
    }
    for parameter in &scope::imported(tree).parameters {
        if let Some(ty) = &parameter.semantic_type {
            context
                .constant_types
                .entry(parameter.name().into())
                .or_insert_with(|| ty.clone());
        }
    }
    extend_interface_dimensions(tree, &mut context);
    extend_variable_dimensions_from_const_env(&mut context, &input.const_env);
    publish(&mut session.dimensions, key, &context);
    // Reentrant queries see the published prefix until the scope settles.
    let settled = settle_published(tree, session, owners, key, context);
    session.dimensions.partial.remove(key);
    settled
}

fn settle_published(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    owners: &Owners,
    key: &Key,
    mut context: PackedDimensions,
) -> Converted<PackedDimensions> {
    let mut frames = owners
        .frames
        .iter()
        .map(|items| direct(items, tree))
        .collect::<Converted<Vec<_>>>()?;
    if let Some(before) = key.before {
        // A variable must precede a simple reference to it (6.21).
        // Retain subroutine signatures even for calls to later functions.
        for frame in &mut frames {
            frame.retain(|id| {
                let item = tree.declarations().body_item(*id);
                item.tokens.end <= before || matches!(item.kind, BodyItemKind::Subroutine(_))
            });
        }
    }
    // A class's signatures are bound in the scope that declares it, from
    // that scope's declarations alone, once for all of its queries.
    let base = context.clone();
    // Without classes of its own, the scope has no signatures to bind once.
    if classes::scope_declarations(tree).next().is_none() {
        settle(&frames, tree, session, key, &mut context, Classes::Bind)?;
    } else {
        let classes = scope_class_signatures(tree, session, &frames[0], key, &base)?;
        settle(
            &frames,
            tree,
            session,
            key,
            &mut context,
            Classes::Published(&classes),
        )?;
    }
    Ok(context)
}

/// Preliminary array/function query context for one authored native expression.
pub(in crate::ast) fn query_operand_dimensions_id(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    input: &PackedDimensions,
) -> Converted<PackedDimensions> {
    discover_operand(root, tree, session, input, None)
}

pub(super) fn discover_operand(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    input: &PackedDimensions,
    before: Option<usize>,
) -> Converted<PackedDimensions> {
    if input.scope_types_complete {
        return Ok(finish(input.clone()));
    }
    #[cfg(test)]
    SYNTAX_TYPE_DISCOVERIES.with(|count| count.set(count.get() + 1));
    let native = tree.declarations();
    let target = native.expression(root).tokens;
    let owners = owners(tree, target)?;
    let key = Key {
        arena: native as *const _ as usize,
        scope: tree.scope_handle(),
        path: owners.path.clone(),
        block: None,
        before,
    };
    if let Some(partial) = session.dimensions.partial.get(&key).cloned() {
        return Ok(finish(overlaid(&mut session.dimensions, partial, input)));
    }
    // The scope's declarations are discovered from the scope's own inputs,
    // without the locals the query's scope adds and the operand values of
    // its statement. Every query of a scope with the same own inputs
    // discovers the same declarations, so a scope's queries settle them once
    // and each overlays its own context.
    let own = scope_inputs(input);
    let specializations = session.class_specializations.len();
    let settled = session
        .dimensions
        .settled
        .get(&key)
        .into_iter()
        .flatten()
        .find(|settled| {
            !unshared_discovery()
                && settled.specializations == specializations
                && settled.input == own
        })
        .map(|settled| settled.context.clone());
    let mut context = match settled {
        Some(context) => context,
        // A typedef has its own prefix. Avoid keeping a snapshot of
        // every prefix for the lifetime of the scope.
        None if before.is_some() => settle_scope(tree, session, &owners, &key, &own)?,
        None => {
            let context = settle_scope(tree, session, &owners, &key, &own)?;
            let specializations = session.class_specializations.len();
            let entries = std::sync::Arc::make_mut(&mut session.dimensions.settled)
                .entry(key.clone())
                .or_default();
            // Entries of fewer specializations are never found again.
            entries.retain(|settled| settled.specializations == specializations);
            if entries.len() == SETTLED_PER_KEY {
                entries.remove(0);
            }
            entries.push(std::sync::Arc::new(Settled {
                _arena: tree.declarations_incarnation(),
                input: own,
                specializations,
                context: context.clone(),
            }));
            context
        }
    };
    with_query_context(&mut context, input);
    publish(&mut session.dimensions, &key, &context);
    // Reentrant queries see the published prefix until this one finishes.
    let result = query_published(root, tree, session, input, &owners, &key, context);
    session.dimensions.partial.remove(&key);
    result
}

/// The inputs of a query that its scope's declarations are discovered from:
/// `input` without the locals and their signedness that the query's own
/// scope adds to the shared tables, without the operand values of the
/// statement it is in, and without the method it is in and its `%m` name.
fn scope_inputs(input: &PackedDimensions) -> PackedDimensions {
    let mut own = PackedDimensions {
        variables: input.variables.shared(),
        expression_signedness: input.expression_signedness.shared(),
        effect_values: Default::default(),
        last_indices: Default::default(),
        // The method a query is in only tells its own calls from its result
        // variable, which the scope does not declare (13.4.1); its `%m`
        // name only the formats it binds (21.2.1.5).
        method_name: None,
        scope_name: None,
        // A query discovers declarations; it reports no undeclared name.
        declared_values: false,
        ..input.clone()
    };
    // In a class specialization, the tables of the scope around the class,
    // the same for all of its specializations, which [`overlay`] adds the
    // specialization back to.
    if let Some(base) = own.class_base.take() {
        own.const_env = base.0.const_env.clone();
        own.type_aliases = base.0.type_aliases.clone();
        own.parameter_values = base.0.parameter_values.clone();
        own.constant_types = base.0.constant_types.clone();
        own.class_scope = None;
        own.constructor = false;
    }
    own
}

/// Give a scope's settled declarations the context of the query: the parts
/// of `input` that [`scope_inputs`] leaves out. The query's locals follow
/// from [`overlay`], which gives the query's tables precedence.
fn with_query_context(context: &mut PackedDimensions, input: &PackedDimensions) {
    context.method_name = input.method_name.clone();
    context.scope_name = input.scope_name.clone();
    context.effect_values = input.effect_values.clone();
    context.last_indices = input.last_indices.clone();
    context.expression_signedness.extend(
        input
            .expression_signedness
            .iter()
            .map(|(name, signed)| (name.clone(), *signed)),
    );
}

fn query_published(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    input: &PackedDimensions,
    owners: &Owners,
    key: &Key,
    mut context: PackedDimensions,
) -> Converted<PackedDimensions> {
    let native = tree.declarations();
    let target = native.expression(root).tokens;
    context = overlaid(&mut session.dimensions, context, input);
    if let Some(id) = owners.subroutine {
        let subroutine = native.subroutine(id);
        for (argument, ty) in formal_types(subroutine, tree, session, &context)? {
            publish_shape(tree, session, key, &mut context, argument.name, &ty, true);
        }
        if contains(subroutine.body_tokens, target)
            && subroutine.kind == SubroutineKind::Function
            && let Some(id) = subroutine.return_type
            && let Some(mut ty) = type_binding::bind(id, tree, session, &context)?
        {
            if matches!(native.data_type(id).kind, DataTypeKind::Implicit) {
                ty.kind = TypeKind::Logic;
            }
            publish_shape(
                tree,
                session,
                key,
                &mut context,
                name(&subroutine.name),
                &ty,
                true,
            );
        }
    }
    statement_scope(&owners.statements, target, tree, session, &mut context, key)?;
    // A hierarchical operand can name a declaration in an active generate
    // branch. Use the same explicit specialization as normal elaboration;
    // typed wide/four-state overrides must remain parameter literals.
    if key.before.is_none()
        && let Some((wanted, _)) = type_binding::argument_alias(root, native)
        && wanted.contains('.')
        && context.get(&wanted).is_none()
    {
        for item in
            generate::items(tree, session, &context.const_env, &context.type_aliases)?.iter()
        {
            if !matches!(
                native.body_item(item.id).kind,
                BodyItemKind::Data(_) | BodyItemKind::Net(_)
            ) {
                continue;
            }
            let declared = imports::item_names(item.id, tree)
                .into_iter()
                .find(|name| item.name(name) == wanted);
            let Some(declared) = declared else {
                continue;
            };
            let tree = &item.enter(tree);
            let tree = &item.scoped(tree);
            let mut signals = Vec::new();
            declarations::signals_from_body_item(
                item.id,
                tree,
                session,
                &item.type_aliases(&context.type_aliases),
                None,
                &item.env,
                Some(&declared),
                &mut signals,
            )?;
            for signal in signals {
                context.insert(
                    item.name(signal.name()),
                    procedural::bound_dimensions_from_type(
                        signal.r#type(),
                        &tree.functions,
                        &mut session.types,
                        &item.env,
                    ),
                );
            }
            publish(&mut session.dimensions, key, &context);
        }
    }
    Ok(finish(context))
}

fn publish_enum_constants(
    id: celox_sv_syntax::TypeId,
    declared: &Type,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &mut PackedDimensions,
) -> Converted<()> {
    if let Some(binding) = parameters::enum_constant_type(
        tree,
        session,
        id,
        declared,
        &context.const_env,
        &context.type_aliases,
    )? && let DataTypeKind::Enum { items, .. } = &tree.declarations().data_type(id).kind
    {
        for member in items {
            // The member hides a variable of an outer scope (IEEE 1800-2023
            // 23.9).
            context.remove(&name(&member.name));
            context
                .constant_types
                .insert(name(&member.name), binding.clone());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn query_overlay_preserves_shared_constants_until_a_binding_changes() {
        let mut base = PackedDimensions::default();
        for i in 0..256 {
            base.const_env.insert(format!("P{i}"), i);
        }
        let mut context = base.clone();
        let input = base.clone();
        overlay(&mut context, &input);
        assert_eq!(context.const_env.identity(), base.const_env.identity());

        // A scope can have additional declarations, and a query can
        // repeat exactly the same values in a separately built table.
        context.const_env.insert("outer".into(), 42);
        let inherited = context.const_env.clone();
        let mut independent = PackedDimensions::default();
        for i in (0..256).rev() {
            independent.const_env.insert(format!("P{i}"), i);
        }
        overlay(&mut context, &independent);
        assert_eq!(context.const_env.identity(), inherited.identity());
        independent.const_env.insert("P42".into(), -1);
        independent.const_env.insert("Q".into(), 0);
        overlay(&mut context, &independent);
        assert_eq!(context.const_env.get("outer"), Some(&42));
        assert_eq!(context.const_env.get("P42"), Some(&-1));
        assert_eq!(context.const_env.get("Q"), Some(&0));
        assert_eq!(inherited.get("P42"), Some(&42));
        assert!(!inherited.contains_key("Q"));
    }

    fn parse(code: &str) -> SyntaxTree {
        crate::source_tree::parse_scope_fixture(code, Path::new("native-query-scope.sv")).unwrap()
    }
    fn argument(tree: &AnalysisContext<'_>) -> ExprId {
        tree.declarations().expression_nodes().find_map(|(_,expression)|{
            if let celox_sv_syntax::ExprKind::Call{expression,arguments}=&expression.kind
                && matches!(&tree.declarations().expression(*expression).kind,celox_sv_syntax::ExprKind::Name(n) if n.spelling=="$bits") {
                arguments[0].value
            }else{None}
        }).unwrap()
    }
    fn width(
        functions: &const_functions::ConstantFunctions,
        shape: &VariableDimensions,
        context: &PackedDimensions,
    ) -> Option<i128> {
        shape.packed.iter().try_fold(1i128, |all, dimension| {
            all.checked_mul(eval_ast_const_expr(
                functions,
                &dimension.width,
                &context.const_env,
            )?)
        })
    }
    #[test]
    fn native_query_formals_shadow_outer_constant_values() {
        let session = &mut Session::default();
        let tree = parse(
            "module M;parameter N=16;function int f(input logic[3:0]N);return $bits(N);endfunction endmodule",
        );
        let tree = AnalysisContext::unspecialized(&tree);
        let input = PackedDimensions::new(
            HashMap::default(),
            &[("N".to_string(), 16)].into_iter().collect::<ConstEnv>(),
            &TypeAliases::default(),
        );
        let context = query_operand_dimensions_id(argument(&tree), &tree, session, &input).unwrap();
        assert_eq!(
            width(&tree.functions, context.get("N").unwrap(), &context),
            Some(4)
        );
        assert!(!context.const_env.contains_key("N"));
        assert_eq!(context.function_return_types["f"].width, Some(32));
        assert_eq!(
            context.function_return_types["f"]
                .arguments
                .as_ref()
                .unwrap()[0]
                .name,
            "N"
        );
    }
    #[test]
    fn native_generate_ancestor_dpi_shadows_root_return_metadata() {
        let session = &mut Session::default();
        let tree = parse(
            "module M;import \"DPI-C\" function int f();if(1)begin:g import \"DPI-C\" function byte f();localparam N=$bits(f());end endmodule",
        );
        let tree = AnalysisContext::unspecialized(&tree);
        let input = PackedDimensions::new(
            HashMap::default(),
            &ConstEnv::default(),
            &TypeAliases::default(),
        );
        let context = query_operand_dimensions_id(argument(&tree), &tree, session, &input).unwrap();
        assert_eq!(context.function_return_types["f"].width, Some(8));
        assert!(context.functions.is_empty());
        assert!(context.type_query);
    }
    #[test]
    fn native_function_local_array_shapes_survive_preliminary_queries() {
        let session = &mut Session::default();
        let tree = parse(
            "module M;function int f();logic[7:0]a[0:3];begin logic[2:0]a[0:1];return $bits(a);end endfunction endmodule",
        );
        let tree = AnalysisContext::unspecialized(&tree);
        let input = PackedDimensions::new(
            HashMap::default(),
            &ConstEnv::default(),
            &TypeAliases::default(),
        );
        let context = query_operand_dimensions_id(argument(&tree), &tree, session, &input).unwrap();
        let shape = context.get("a").unwrap();
        assert_eq!(width(&tree.functions, shape, &context), Some(3));
        assert_eq!(
            eval_ast_const_expr(
                &tree.functions,
                &shape.unpacked[0].width,
                &context.const_env
            ),
            Some(2)
        );
    }
    #[test]
    fn native_query_discovery_retains_ordinary_constructed_siblings() {
        let session = &mut Session::default();
        let tree = parse(
            "module M; function int f(); int dyn[]=new[2], ordinary=3; return $bits(ordinary); endfunction endmodule",
        );
        let tree = AnalysisContext::unspecialized(&tree);
        let context = query_operand_dimensions_id(
            argument(&tree),
            &tree,
            session,
            &PackedDimensions::default(),
        )
        .unwrap();
        assert_eq!(
            width(&tree.functions, context.get("ordinary").unwrap(), &context),
            Some(32)
        );
        assert!(context.get("dyn").unwrap().container().is_some());
    }
}
