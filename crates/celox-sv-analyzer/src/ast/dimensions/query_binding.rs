//! Size and array queries consume native operands and semantic shape metadata.
use super::*;
use celox_sv_syntax::{DataTypeKind, DimensionKind, ExprId, ExprKind};

fn integer(value: i128) -> Expr {
    Expr::Literal(value.to_string())
}

#[cfg(test)]
thread_local! {
    /// How many variables [`query_context`] derived a shape or a signedness
    /// for.
    pub(in crate::ast) static QUERY_CONTEXT_VARIABLES: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// `context` for binding the query operands `operands`: with the shapes of
/// the variables the constant environment describes, and their signedness.
/// Only the variables the operands name are derived, so that a scope with
/// many variables and many queries, such as a function of many pattern
/// assignments, does not derive all of them for each operand.
fn query_context(
    session: &mut Session,
    tree: &AnalysisContext<'_>,
    context: &PackedDimensions,
    operands: &[ExprId],
) -> PackedDimensions {
    let mut query = context.clone();
    let (names, members) = operand_names(tree, context, operands);
    if !context.scope_types_complete {
        extend_variable_dimensions_of(&mut query, &context.const_env, &names);
    }
    let signedness = names
        .iter()
        .filter_map(|name| Some((name.clone(), context.get(name)?.signed)))
        .collect::<Vec<_>>();
    #[cfg(test)]
    QUERY_CONTEXT_VARIABLES.with(|count| count.set(count.get() + names.len()));
    query.expression_signedness.extend(signedness);
    query.functions = Arc::default();
    query.type_query = true;
    virtual_interface_calls::query_signatures(session, &mut query, &members);
    query
}

/// The names of variables that `operands` may read: each name, each dotted
/// prefix of a member path, which may name a variable of a generate block,
/// and the local signal that a hierarchical or interface name binds.
/// Also collect member names that can name interface functions.
fn operand_names(
    tree: &AnalysisContext<'_>,
    context: &PackedDimensions,
    operands: &[ExprId],
) -> (HashSet<String>, HashSet<String>) {
    let mut members = HashSet::default();
    let native = tree.declarations();
    let mut names = HashSet::default();
    let mut pending = operands.to_vec();
    let mut seen = HashSet::default();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        // A receiver need not be a dotted path, e.g. handles[i].read().
        if let ExprKind::Member {
            separator, name, ..
        } = &native.expression(id).kind
            && separator == "."
        {
            members.insert(instances::normalize_identifier(&name.spelling));
        }
        if let Some(path) = dotted_path(id, native) {
            for length in 1..=path.len() {
                names.insert(path[..length].join("."));
            }
            let mut bound = path;
            if packed_structs::bind_interface_path(tree, &mut bound, context)
                || packed_structs::bind_generate_path(&mut bound, context)
            {
                names.insert(bound[0].clone());
            }
        }
        pending.extend(parameters::skipped::children(id, native));
    }
    (names, members)
}

/// The components of `id` when it is a name or a dotted member path.
fn dotted_path(id: ExprId, native: &celox_sv_syntax::Declarations) -> Option<Vec<String>> {
    let mut parts = Vec::new();
    let mut id = id;
    loop {
        match &native.expression(id).kind {
            ExprKind::Name(name) => {
                parts.push(instances::normalize_identifier(&name.spelling));
                break;
            }
            ExprKind::Member {
                expression,
                separator,
                name,
            } if separator == "." => {
                parts.push(instances::normalize_identifier(&name.spelling));
                id = *expression;
            }
            _ => return None,
        }
    }
    parts.reverse();
    Some(parts)
}

/// These operands carry all type information in their literal leaves. Walking
/// declaration scopes cannot change their shape or signedness. Keep calls,
/// casts and names on the discovery path, including names in unevaluated arms.
fn literal_operand(root: ExprId, native: &celox_sv_syntax::Declarations) -> bool {
    arithmetic_operand(root, native, |_| false)
}

// During binding of an assignment pattern in a parameter port list,
// simple references to earlier integral parameters get their value,
// width and signedness from the prefix. No procedural or generate scope
// can intervene there. Do not infer ownership from a matching name in
// the ambient constant table alone.
fn header_operand(root: ExprId, tree: &AnalysisContext<'_>, context: &PackedDimensions) -> bool {
    let native = tree.declarations();
    let Some(parameters) = tree
        .scope_handle()
        .unit(native)
        .and_then(|unit| unit.parameters.as_ref())
    else {
        return false;
    };
    let target = native.expression(root).tokens;
    let Some(owner) = parameters
        .iter()
        .position(|p| p.tokens.start <= target.start && target.end <= p.tokens.end)
    else {
        return false;
    };
    arithmetic_operand(root, native, |reference| {
        let name = instances::normalize_identifier(&reference.spelling);
        if !context.const_env.contains_key(&name)
            || parameter_type_from_const_env(&context.const_env, &name).is_none()
            || context.get(&name).is_some()
            || scope::imported(tree).constant_types.contains_key(&name)
        {
            return false;
        }
        parameters[..owner].iter().rev().any(|p|{
            matches!(&p.kind,celox_sv_syntax::ParameterKind::Value{data_type,dimensions,..}
                if dimensions.is_empty() && matches!(native.data_type(*data_type).kind,DataTypeKind::Implicit)
                && native.data_type(*data_type).packed_dimensions.is_empty()
                && instances::normalize_identifier(&p.name.spelling)==name)
        })
    })
}

fn arithmetic_operand(
    root: ExprId,
    native: &celox_sv_syntax::Declarations,
    known: impl Fn(&celox_sv_syntax::Name) -> bool,
) -> bool {
    let root = expression_binding::ungroup(root, native);
    if matches!(native.expression(root).kind, ExprKind::Literal(_)) {
        return true;
    }
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        match &native.expression(id).kind {
            ExprKind::Literal(_) => {}
            ExprKind::Name(name) if known(name) => {}
            ExprKind::Group(inner)
            | ExprKind::Unary {
                expression: inner, ..
            } => {
                pending.push(*inner);
            }
            ExprKind::Binary { left, right, .. } => pending.extend([*left, *right]),
            ExprKind::Conditional {
                condition,
                then_expression,
                else_expression,
            } => {
                pending.extend([*condition, *then_expression, *else_expression]);
            }
            _ => return false,
        }
    }
    true
}

/// A data type whose syntax names nothing: a built-in type whose packed
/// dimensions are literal.
fn builtin_type(id: celox_sv_syntax::TypeId, native: &celox_sv_syntax::Declarations) -> bool {
    let data = native.data_type(id);
    matches!(data.kind, DataTypeKind::Builtin(_))
        && data
            .packed_dimensions
            .iter()
            .all(|dimension| match dimension.kind {
                DimensionKind::Unsized | DimensionKind::Wildcard | DimensionKind::Queue(None) => {
                    true
                }
                DimensionKind::Index(index) | DimensionKind::Queue(Some(index)) => {
                    literal_operand(index, native)
                }
                DimensionKind::Range { left, right } => {
                    literal_operand(left, native) && literal_operand(right, native)
                }
                DimensionKind::Indexed { base, width, .. } => {
                    literal_operand(base, native) && literal_operand(width, native)
                }
            })
}

/// Whether operand `root` is a type that `context` binds as it is where the
/// operand is written, so that the declarations of the scope cannot change
/// its shape: a built-in type, or a name that the tables give a type and
/// that nothing around the operand declares otherwise (IEEE 1800-2023
/// 20.6.2, 23.9). The scope's own typedefs are in the tables when their
/// names are, which bind them before any operand names them.
pub(super) fn bound_type_operand(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    context: &PackedDimensions,
) -> Converted<bool> {
    let native = tree.declarations();
    let root = expression_binding::ungroup(root, native);
    match &native.expression(root).kind {
        ExprKind::Type(id) => Ok(builtin_type(*id, native)),
        ExprKind::Name(name) => {
            let name = instances::normalize_identifier(&name.spelling);
            Ok(context.type_aliases.contains_key(&name)
                // What [`shape`] finds before the type of that name.
                && context.get(&name).is_none()
                && !context.const_env.contains_key(&name)
                && !context.parameter_values.contains_key(&name)
                && !scope::imported(tree).interface_members.contains_key(&name)
                && !discovery::hides_type_name(tree, native.expression(root).tokens, &name)?)
        }
        _ => Ok(false),
    }
}

/// The declared shape of operand `root` of a data query when it names a
/// variable of the generate block around it that the block has already
/// declared in `context` (its markers say so) and nothing nearer replaces
/// ([`discovery::nearest_block_variable`]). The shape is that of the
/// declaration's type, bound in the type table in the environment of the
/// block, so the query reads the declaration without discovering the other
/// declarations of the scope. The markers keep only the variable's ranges,
/// not its type.
fn block_variable_operand(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Option<(String, VariableDimensions)>> {
    let native = tree.declarations();
    let root = expression_binding::ungroup(root, native);
    let ExprKind::Name(name) = &native.expression(root).kind else {
        return Ok(None);
    };
    let name = instances::normalize_identifier(&name.spelling);
    if context.class_scope.is_some()
        || context.class_base.is_some()
        || !context
            .const_env
            .contains_key(&variable_dimensions_marker(&name))
    {
        return Ok(None);
    }
    let Some(declaration) =
        discovery::nearest_block_variable(tree, native.expression(root).tokens, &name)?
    else {
        return Ok(None);
    };
    let mut signals = Vec::new();
    signals_from_body_item(
        declaration,
        tree,
        session,
        &context.type_aliases,
        None,
        &context.const_env,
        Some(&name),
        &mut signals,
    )?;
    let Some(signal) = signals.iter().find(|signal| signal.name() == name) else {
        return Ok(None);
    };
    let shape = procedural::bound_dimensions_from_type(
        signal.r#type(),
        &tree.functions,
        &mut session.types,
        &context.const_env,
    );
    Ok(Some((name, shape)))
}

/// The context that the operand `root` of a query is bound in: `context`
/// with the declarations of the scope that the operand may name.
pub(in crate::ast) fn query_context_for_operand(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<PackedDimensions> {
    operand_context(root, None, tree, session, context, None)
}

/// In a typedef the operand of a type reference can see earlier values
/// but cannot refer to the hierarchy (6.21, 6.23).
pub(in crate::ast) fn type_reference_context(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<PackedDimensions> {
    let native = tree.declarations();
    if literal_operand(root, native) || bound_type_operand(root, tree, context)? {
        return Ok(context.clone());
    }
    let before = native.expression(root).tokens.start;
    // A pass revisiting typedefs can already have the final values of
    // parameters declared later. Hide those until declared (6.5).
    let mut prefix = context.clone();
    if let Ok(unit) = tree.root_unit() {
        for parameter in &unit.body_parameters {
            if parameter.tokens.start > before {
                let name = instances::normalize_identifier(&parameter.name.spelling);
                for key in parameters::binding_keys(&name, &prefix.const_env, 0) {
                    prefix.const_env.remove(&key);
                }
            }
        }
    }
    let declarations = discovery::discover_operand(root, tree, session, &prefix, Some(before))?;
    Ok(query_context(session, tree, &declarations, &[root]))
}

/// The leaves of one assignment pattern share a lexical scope and an
/// immutable input. Discover that scope on demand, then derive the names
/// and signedness of each leaf separately. Keep the cache local to this
/// binding so a new declaration or specialization cannot reuse it.
pub(in crate::ast) fn pattern_operands<'a>(
    tree: &'a AnalysisContext<'_>,
    context: &'a PackedDimensions,
) -> impl FnMut(ExprId, &mut Session) -> Converted<PackedDimensions> + 'a {
    let mut scope = PatternScope::default();
    move |root, session| operand_context(root, None, tree, session, context, Some(&mut scope))
}

#[derive(Default)]
struct PatternScope {
    declarations: Option<(usize, PackedDimensions)>,
}

/// [`query_context_for_operand`], for a context that expression `evaluated`
/// is bound in as well, which may name any declaration of the scope.
fn operand_context(
    root: ExprId,
    evaluated: Option<ExprId>,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
    pattern: Option<&mut PatternScope>,
) -> Converted<PackedDimensions> {
    let native = tree.declarations();
    let operands: Vec<_> = [Some(root), evaluated].into_iter().flatten().collect();
    // Aggregate port defaults commonly repeat literal arithmetic. Rediscovering
    // all declarations for each item repeatedly snapshots the growing prefix.
    if context.scope_types_complete
        || literal_operand(root, native)
        || (pattern.is_some() && !unshared_discovery() && header_operand(root, tree, context))
        || (evaluated.is_none_or(|evaluated| literal_operand(evaluated, native))
            && bound_type_operand(root, tree, context)?)
    {
        return Ok(query_context(session, tree, context, &operands));
    }
    // A dotted alias can add a generated declaration specific to this
    // operand in `query_published`. It must neither use nor seed the cache.
    if let Some(pattern) = pattern
        && !unshared_discovery()
        && !type_binding::argument_alias(root, native).is_some_and(|(name, _)| name.contains('.'))
    {
        if let Some((count, declarations)) = &pattern.declarations
            && *count == session.class_specializations.len()
        {
            return Ok(query_context(session, tree, declarations, &operands));
        }
        let declarations = query_operand_dimensions_id(root, tree, session, context)?;
        let result = query_context(session, tree, &declarations, &operands);
        pattern.declarations = Some((session.class_specializations.len(), declarations));
        return Ok(result);
    }
    let operand = query_operand_dimensions_id(root, tree, session, context)?;
    Ok(query_context(session, tree, &operand, &operands))
}

pub(in crate::ast) fn validate_data_operand(
    root: ExprId,
    function: SystemFunction,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<()> {
    reject_unbounded(root, function, tree, session, context)
}

pub(in crate::ast) fn query_value(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Option<Expr>> {
    let native = tree.declarations();
    let ExprKind::Call {
        expression,
        arguments,
    } = &native.expression(root).kind
    else {
        return Ok(None);
    };
    let ExprKind::Name(name) = &native.expression(*expression).kind else {
        return Ok(None);
    };
    let Some(
        function @ (SystemFunction::Bits
        | SystemFunction::Size
        | SystemFunction::Dimensions
        | SystemFunction::UnpackedDimensions
        | SystemFunction::ArrayQuery(_)),
    ) = SystemFunction::from_name(&name.spelling)
    else {
        return Ok(None);
    };
    let maximum = if matches!(
        function,
        SystemFunction::Size | SystemFunction::ArrayQuery(_)
    ) {
        2
    } else {
        1
    };
    if arguments.is_empty()
        || arguments.len() > maximum
        || arguments
            .iter()
            .any(|a| a.name.is_some() || a.value.is_none())
    {
        return Err(unsupported(format!("arguments of `{}`", name.spelling)));
    }
    let argument = arguments[0].value.unwrap();
    let dimension = arguments.get(1).and_then(|argument| argument.value);
    // The dimension number is bound in the context of the operand. A
    // literal one names nothing that the scope declares.
    let declared = if !context.scope_types_complete
        && dimension.is_none_or(|dimension| literal_operand(dimension, native))
    {
        block_variable_operand(argument, tree, session, context)?
    } else {
        None
    };
    let context = if let Some((name, shape)) = declared {
        let mut query = query_context(session, tree, context, &[argument]);
        query.insert(name, shape);
        query
    } else {
        operand_context(argument, dimension, tree, session, context, None)?
    };
    reject_unbounded(argument, function, tree, session, &context)?;
    if function != SystemFunction::Bits {
        // Array variables supply bounds at run time. A dynamically sized
        // array type identifier cannot be queried directly (20.7).
        let operand = expression_binding::ungroup(argument, native);
        let dynamic_type = |ty: &Type| {
            ty.container()
                .is_some_and(|container| container.fixed.is_none())
                || ty.kind() == TypeKind::String && ty.unpacked_ranges.is_empty()
        };
        let is_dynamic_type = match &native.expression(operand).kind {
            ExprKind::Name(id) => {
                let name = instances::normalize_identifier(&id.spelling);
                context.type_aliases.get(&name).is_some_and(dynamic_type)
                    && context.get(&name).is_none()
                    && !context.const_env.contains_key(&name)
                    && !context.parameter_values.contains_key(&name)
                    && !scope::imported(tree).interface_members.contains_key(&name)
            }
            ExprKind::Member { separator, .. } if separator == "::" => {
                classes::specializations::scoped_type(tree, session, operand, &context)?
                    .as_ref()
                    .is_some_and(dynamic_type)
            }
            _ => false,
        };
        if is_dynamic_type {
            let identifier = native.token_text(native.expression(operand).tokens);
            return Err(AnalyzerError::InvalidSystemTfCall {
                name: function.name().into(),
                detail: format!(
                    "dynamically sized array type identifier `{identifier}` is not valid in an array query"
                ),
            });
        }
    }
    // A constant parameter can be bound before module variable types are
    // available. Check the container again in the operand's resolved scope.
    if function != SystemFunction::Bits
        && session.constant_query == Some(root)
        && let Some(value) = containers::query(root, native, tree, session, &context, |_| true)?
    {
        return Ok(Some(value));
    }
    if function == SystemFunction::Size
        && let Some(value) = interface_array_size(
            root,
            argument,
            arguments.get(1).and_then(|a| a.value),
            tree,
            session,
            &context,
        )?
    {
        return Ok(Some(value));
    }
    // Declaration discovery may have supplied the container type after the
    // first lookup. Its current bit-stream size is a value. In a fixed array
    // of queues or dynamic arrays, the declared dimensions also extend past
    // the handles that store each element (20.7.1).
    if let Some(value) = containers::query(root, native, tree, session, &context, |storage| {
        function == SystemFunction::Bits || storage.mixed_dimensions()
    })? {
        return Ok(Some(value));
    }
    if function == SystemFunction::Bits
        && expression_binding::native_string(tree, session, argument, native, &context)
    {
        let value = expression_binding::bind(argument, tree, session, &context)?;
        return expression_binding::string_bit_size(1, argument, value, tree, session, &context)
            .map(Some);
    }
    let mut shape = shape(argument, tree, session, &context)?;
    if shape
        .as_ref()
        .and_then(|s| s.container())
        .is_some_and(|c| c.mixed_dimensions())
        && bound_type_operand(argument, tree, &context)?
    {
        return Err(AnalyzerError::InvalidSystemTfCall {
            name: name.spelling.clone(),
            detail: "array query on a dynamically sized type identifier (20.7)".into(),
        });
    }
    if function == SystemFunction::Bits
        && let Some(shape) = &shape
        && shape.unpacked.is_empty()
        && let Some(aggregate) = shape.unpacked_struct_in(&session.types).cloned()
        && let Some(value) =
            structure_bit_size(&aggregate, argument, None, tree, session, &context)?
    {
        return Ok(Some(value));
    }
    if function == SystemFunction::Bits
        && let Some(shape) = &shape
        && shape.string
        && !shape.unpacked.is_empty()
        && !bound_type_operand(argument, tree, &context)?
        && !matches!(
            native
                .expression(expression_binding::ungroup(argument, native))
                .kind,
            ExprKind::Type(_)
        )
    {
        let elements =
            expression_binding::string_array_elements(argument, tree, session, &context)?
                .ok_or_else(|| unsupported("$bits of a string array of unknown size"))?;
        let value = expression_binding::bind(argument, tree, session, &context)?;
        return expression_binding::string_bit_size(
            elements, argument, value, tree, session, &context,
        )
        .map(Some);
    }
    if function == SystemFunction::Bits
        && shape.as_ref().is_some_and(|shape| {
            shape.container().is_some_and(|c| c.fixed.is_none()) || shape.string
        })
    {
        return Err(AnalyzerError::InvalidSystemTfCall {
            name: "$bits".into(),
            detail: "a dynamically sized type identifier has no bit-stream size".into(),
        });
    }
    // A value whose shape is rebuilt from its bits, such as a conditional
    // choosing between chandles, is still a chandle.
    if let Some(shape) = &mut shape
        && !shape.chandle
        && shape.unpacked.is_empty()
        && expression_binding::native_chandle(tree, argument, native, &context, session)
    {
        shape.chandle = true;
    }
    // A chandle's storage and an unpacked structure's flattened members
    // contribute to `$bits` but add no packed dimension (6.14, 7.2, 20.7).
    let bits = shape.clone();
    let operand_ty = if function == SystemFunction::Bits {
        None
    } else {
        shape
            .as_ref()
            .and_then(|shape| shape.bound(&session.types))
            .or_else(|| expression_types::type_of(tree, session, argument, native, &context).ok())
            .or_else(|| {
                // A module-local class declaration introduces a type name (8.3),
                // even when it has no entry among the module's typedefs.
                let operand = expression_binding::ungroup(argument, native);
                let ExprKind::Name(name) = &native.expression(operand).kind else {
                    return None;
                };
                if shape.is_some() {
                    return None;
                }
                let name = instances::normalize_identifier(&name.spelling);
                let class = classes::scope_declarations(tree).find(|class| {
                    class.parameter_ports.is_none()
                        && class.tokens.start <= native.expression(operand).tokens.start
                        && instances::normalize_identifier(&class.name.spelling) == name
                })?;
                Some(classes::handle_type_id(
                    &mut session.types,
                    &classes::declared_name(tree, class),
                ))
            })
    };
    let structure_dims = operand_ty.and_then(|ty| session.types.unpacked_struct_dimensions(ty));
    if let Some(shape) = &mut shape
        && (shape.chandle || shape.is_unpacked_union() || structure_dims.is_some())
    {
        shape.packed.clear();
    }
    let dimension = if let Some(argument) = arguments.get(1) {
        // The dimension number is evaluated, unlike the queried operand, so
        // it is bound as a value (IEEE 1800-2023 20.7).
        let mut evaluated = context.clone();
        evaluated.type_query = false;
        Some(expression_binding::bind(
            argument.value.unwrap(),
            tree,
            session,
            &evaluated,
        )?)
    } else {
        None
    };
    // Reals and class handles have no packed dimension. A string adds
    // one character dimension of variable length (6.4, 6.16, 20.7).
    let declared_ty = operand_ty.or_else(|| {
        shape
            .as_ref()
            .filter(|shape| (shape.real || shape.string) && function != SystemFunction::Bits)
            .and_then(|shape| {
                shape.type_id(&mut session.types, &tree.functions, &context.const_env)
            })
    });
    if let Some(ty) = declared_ty.filter(|ty| {
        let element = session.types.fixed_element(*ty);
        match session.types.data(element) {
            semantic_types::TyData::Real | semantic_types::TyData::Shortreal => true,
            semantic_types::TyData::String => element != *ty,
            semantic_types::TyData::Class(_) => session
                .types
                .handle_class(element)
                .is_some_and(|class| !classes::builtin(class)),
            _ => false,
        }
    }) {
        let (total, unpacked) = session.types.dimension_counts(ty);
        return match function {
            SystemFunction::Dimensions => Ok(Some(integer(total as i128))),
            SystemFunction::UnpackedDimensions => Ok(Some(integer(unpacked as i128))),
            SystemFunction::Size | SystemFunction::ArrayQuery(_) => {
                let values = session
                    .types
                    .array_dimensions(ty)
                    .map(|kind| match kind {
                        semantic_types::ArrayKind::Fixed(range) => Some(match function {
                            SystemFunction::ArrayQuery(query) => {
                                query.at_bounds(range.left, range.right)
                            }
                            _ => range.size() as i128,
                        }),
                        // The terminal character dimension of a string (6.16).
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                super::queries::declared_dimension_query(
                    tree, session, function, &values, dimension, &context,
                )
            }
            _ => Ok(None),
        };
    }
    if matches!(
        function,
        SystemFunction::Size | SystemFunction::ArrayQuery(_)
    ) && (operand_ty
        .is_some_and(|ty| matches!(session.types.data(ty), semantic_types::TyData::String))
        || shape
            .as_ref()
            .is_some_and(|shape| shape.string && shape.unpacked.is_empty()))
    {
        return string_dimension_query(
            root, argument, function, dimension, tree, session, &context,
        )
        .map(Some);
    }
    let value = match function {
        SystemFunction::Bits => {
            let width = if let Some(shape) = &bits {
                shape
                    .unpacked
                    .iter()
                    .map(|d| &d.width)
                    .chain(shape.packed.iter().map(|d| &d.width))
                    .try_fold(1usize, |value, width| {
                        value.checked_mul(
                            usize::try_from(eval_ast_const_expr(
                                &tree.functions,
                                width,
                                &context.const_env,
                            )?)
                            .ok()?,
                        )
                    })
            } else {
                type_binding::expression_type(argument, tree, session, &context)?.map(|ty| ty.width)
            };
            width.map(|width| integer(width as i128))
        }
        SystemFunction::Dimensions | SystemFunction::UnpackedDimensions => {
            if let Some(count) = structure_dims {
                return Ok(Some(integer(count as i128)));
            }
            let declared_return = if function == SystemFunction::Dimensions {
                function_dimension_count(argument, tree, &context)
            } else {
                None
            };
            let declared_parameter = parameter_dimension_count(argument, tree, &context, function);
            let count = if let Some(count) = declared_return.or(declared_parameter) {
                Some(count)
            } else if let Some(shape) = &shape {
                Some(if function == SystemFunction::Dimensions {
                    shape.unpacked.len() + if shape.real { 0 } else { shape.packed.len() }
                } else {
                    shape.unpacked.len()
                })
            } else {
                parameter_dimension_count(argument, tree, &context, function)
                    .or_else(|| special_dimension_count(argument, tree, function))
            };
            count.map(|count| integer(count as i128))
        }
        SystemFunction::Size => {
            // A constant call missed by the dependency scan must still be
            // diagnosed, even when it is in an unselected dimension.
            if let Some(expr) = dimension
                .clone()
                .and_then(|expr| expr_to_const(session, expr))
            {
                tree.functions.reject_missed(&expr)?;
            }
            if let Some(shape) = &shape {
                let mut sizes = Vec::new();
                for width in shape
                    .unpacked
                    .iter()
                    .map(|d| &d.width)
                    .chain(shape.packed.iter().map(|d| &d.width))
                {
                    tree.functions.reject_missed(width)?;
                    sizes.push(eval_ast_const_expr(
                        &tree.functions,
                        width,
                        &context.const_env,
                    ));
                }
                if structure_dims.is_none() {
                    if let Some(width) = function_first_width(argument, tree, &context) {
                        let first = Some(width as i128);
                        if let Some(slot) = sizes.first_mut() {
                            *slot = first;
                        } else {
                            sizes.push(first);
                        }
                    } else if sizes.is_empty() && !shape.chandle {
                        sizes.push(Some(1));
                    }
                }
                super::queries::dimension_query(tree, session, &sizes, dimension, &context)
            } else {
                None
            }
        }
        SystemFunction::ArrayQuery(query) => {
            let bounds = shape.as_ref().and_then(|shape| {
                if shape.unpacked.is_empty() && part_selected(argument, tree) {
                    let width = shape
                        .unpacked
                        .iter()
                        .map(|d| &d.width)
                        .chain(shape.packed.iter().map(|d| &d.width))
                        .next()
                        .and_then(|width| {
                            eval_ast_const_expr(&tree.functions, width, &context.const_env)
                        })?;
                    return Some(vec![Some(query.at_bounds(width - 1, 0))]);
                }
                let mut values = Vec::new();
                for (left, right) in shape
                    .unpacked
                    .iter()
                    .map(|d| (&d.left, &d.right))
                    .chain(shape.packed.iter().map(|d| (&d.left, &d.right)))
                {
                    let left = eval_ast_const_expr(&tree.functions, left, &context.const_env)?;
                    let right = eval_ast_const_expr(&tree.functions, right, &context.const_env)?;
                    values.push(Some(query.at_bounds(left, right)));
                }
                Some(values)
            });
            bounds.and_then(|bounds| {
                super::queries::dimension_query(tree, session, &bounds, dimension, &context)
            })
        }
        _ => unreachable!(),
    };
    value
        .map(Some)
        .ok_or_else(|| unsupported(format!("operand of `{}`", name.spelling)))
}

/// A string's character indices run from zero to its current length minus one
/// (6.16). Only a query of that dimension can read the string value (20.7).
fn string_dimension_query(
    root: ExprId,
    argument: ExprId,
    function: SystemFunction,
    dimension: Option<Expr>,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Expr> {
    if bound_type_operand(argument, tree, context)? {
        return Err(AnalyzerError::InvalidSystemTfCall {
            name: function.name().into(),
            detail: "a dynamically sized string type has no current bounds".into(),
        });
    }
    if session.constant_query == Some(root) {
        return Err(AnalyzerError::InvalidSystemTfCall {
            name: function.name().into(),
            detail: "a query of a dynamically sized string cannot be a constant expression".into(),
        });
    }
    let value = match function {
        SystemFunction::ArrayQuery(ArrayQuery::Left | ArrayQuery::Low) => integer(0),
        SystemFunction::ArrayQuery(ArrayQuery::Increment) => Expr::Literal("32'shffffffff".into()),
        _ => {
            let mut evaluated = context.clone();
            evaluated.type_query = false;
            let string = expression_binding::bind(argument, tree, session, &evaluated)?;
            // String parameters reach lowering as packed constant bytes.
            let packed = matches!(&string, Expr::Literal(_))
                || matches!(&string, Expr::Ident(name) if evaluated.const_env.contains_key(name)
                    || evaluated.parameter_values.contains_key(name));
            let string = if packed {
                expression_binding::string_call(StringOp::FromBits, vec![string])
            } else {
                string
            };
            let len = expression_binding::string_call(StringOp::Len, vec![string]);
            if function == SystemFunction::Size {
                len
            } else {
                Expr::Binary {
                    left: Box::new(len),
                    op: BinaryOp::Sub,
                    right: Box::new(integer(1)),
                }
            }
        }
    };
    Ok(match dimension {
        None => value,
        Some(dimension) => Expr::Mux {
            condition: Box::new(Expr::Binary {
                left: Box::new(dimension),
                op: BinaryOp::EqCase,
                right: Box::new(integer(1)),
            }),
            then_expr: Box::new(value),
            else_expr: Box::new(Expr::Literal("32'sbx".into())),
        },
    })
}

/// Query interface array metadata without admitting interface handles as data
/// expressions. This extension supports `$size` only; it adds no packed rank.
fn interface_array_size(
    call: ExprId,
    mut argument: ExprId,
    dimension: Option<ExprId>,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Option<Expr>> {
    let native = tree.declarations();
    let mut selected = Vec::new();
    loop {
        argument = expression_binding::ungroup(argument, native);
        match &native.expression(argument).kind {
            ExprKind::Select {
                expression,
                dimension,
            } => {
                let DimensionKind::Index(index) = dimension.kind else {
                    return Ok(None);
                };
                selected.push(index);
                argument = *expression;
            }
            _ => break,
        }
    }
    let Ok(handle) = interface_binding::actual_handle_key(
        argument,
        tree,
        session,
        &context.const_env,
        &context.type_aliases,
    ) else {
        return Ok(None);
    };
    let receiver = handle.split(['.', '[']).next().unwrap_or(&handle);
    if context.get(receiver).is_some()
        || context.const_env.contains_key(receiver)
        || context.parameter_values.contains_key(receiver)
    {
        return Ok(None);
    }
    let imported = scope::imported(tree);
    let Some(array) = imported.interface_arrays.get(&handle) else {
        return Ok(None);
    };
    let Some(shape) = array
        .shape
        .get(selected.len()..)
        .filter(|shape| !shape.is_empty())
    else {
        return Ok(None);
    };
    for index in selected {
        validate_index(index, tree, session, context)?;
    }
    let dimension = match dimension {
        Some(id) => constant_binding::bind(id, tree, session, context)?
            .and_then(|value| eval_ast_const_expr(&tree.functions, &value, &context.const_env))
            .ok_or_else(|| unsupported("nonconstant interface array query dimension"))?,
        None => 1,
    };
    let value = usize::try_from(dimension)
        .ok()
        .and_then(|d| d.checked_sub(1))
        .and_then(|index| shape.get(index))
        .map(|size| integer(*size as i128))
        .unwrap_or_else(|| Expr::Literal("32'sbx".into()));
    warnings::append(
        &mut session.diagnostics,
        [warnings::AnalyzerWarning::InterfaceArrayQuery {
            site: procedural::source_span(native.expression(call).tokens, tree),
        }],
    );
    Ok(Some(value))
}

fn parameter_dimension_count(
    mut root: ExprId,
    tree: &AnalysisContext<'_>,
    context: &PackedDimensions,
    function: SystemFunction,
) -> Option<usize> {
    let native = tree.declarations();
    while let ExprKind::Group(inner) = native.expression(root).kind {
        root = inner;
    }
    let (name, dimensions) = type_binding::argument_alias(root, native)?;
    if !dimensions.is_empty() {
        return None;
    }
    let rank = usize::try_from(*context.const_env.get(&parameter_rank_marker(&name))?).ok()?;
    Some(if function == SystemFunction::Dimensions {
        rank
    } else {
        0
    })
}

fn function_first_width(
    mut root: ExprId,
    tree: &AnalysisContext<'_>,
    context: &PackedDimensions,
) -> Option<usize> {
    let native = tree.declarations();
    while let ExprKind::Group(inner) = native.expression(root).kind {
        root = inner;
    }
    let callee = match native.expression(root).kind {
        ExprKind::Call { expression, .. } => expression,
        _ => root,
    };
    let (name, dimensions) = type_binding::argument_alias(callee, native)?;
    if !dimensions.is_empty()
        || context.get(&name).is_some()
        || context.const_env.contains_key(&name)
    {
        return None;
    }
    context
        .function_return_types
        .get(&name)
        // A chandle result has no packed dimension (IEEE 1800-2023 6.14).
        .filter(|metadata| !metadata.chandle)?
        .first_packed_dimension_width
}

fn reject_unbounded(
    root: ExprId,
    function: SystemFunction,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<()> {
    let native = tree.declarations();
    if matches!(native.expression(root).kind, ExprKind::Type(_)) {
        return Ok(());
    }
    let mut jobs = vec![root];
    let mut seen = HashSet::default();
    while let Some(id) = jobs.pop() {
        if matches!(&native.expression(id).kind, ExprKind::Name(name) if name.spelling == "$")
            && context.effect_values.contains_key(&id)
        {
            continue;
        }
        if !seen.insert(id) {
            continue;
        }
        if let Some((name, dimensions)) = type_binding::argument_alias(id, native)
            && dimensions.is_empty()
            && (name == "$"
                || context
                    .const_env
                    .get(&parameters::unbounded_parameter_marker(&name))
                    == Some(&1))
        {
            return Err(AnalyzerError::InvalidSystemTfCall {
                name: function.name().into(),
                detail: "unbounded parameter is not valid in this data query".into(),
            });
        }
        match &native.expression(id).kind {
            ExprKind::Literal(text) if text == "$" => {
                return Err(AnalyzerError::InvalidSystemTfCall {
                    name: function.name().into(),
                    detail: "unbounded parameter is not valid in this data query".into(),
                });
            }
            ExprKind::Call {
                expression,
                arguments,
            }
            | ExprKind::Parameterized {
                expression,
                arguments,
            } => {
                if matches!(&native.expression(*expression).kind,ExprKind::Name(name) if name.spelling=="$isunbounded")
                {
                    continue;
                }
                jobs.extend(arguments.iter().filter_map(|a| a.value));
            }
            ExprKind::Group(inner)
            | ExprKind::Unary {
                expression: inner, ..
            }
            | ExprKind::Member {
                expression: inner, ..
            } => jobs.push(*inner),
            ExprKind::Binary { left, right, .. }
            | ExprKind::Assignment { left, right, .. }
            | ExprKind::Cast {
                target: left,
                expression: right,
            } => jobs.extend([*left, *right]),
            ExprKind::Conditional {
                condition,
                then_expression,
                else_expression,
            } => jobs.extend([*condition, *then_expression, *else_expression]),
            ExprKind::Concatenation(parts) => jobs.extend(parts),
            ExprKind::Replication { count, expressions } => {
                jobs.push(*count);
                jobs.extend(expressions);
            }
            ExprKind::Select {
                expression,
                dimension,
            }
            | ExprKind::StreamSelect {
                expression,
                dimension,
            } => {
                jobs.push(*expression);
                selection_jobs(
                    *expression,
                    &dimension.kind,
                    &mut jobs,
                    tree,
                    session,
                    context,
                    Some(function),
                )?;
            }
            ExprKind::Pattern { target, items } => {
                jobs.extend(target);
                for item in items {
                    jobs.extend(item.key);
                    jobs.push(item.value);
                }
            }
            ExprKind::Set(parts) => {
                expression_binding::push_inside_operands(parts, native, context, &mut jobs);
            }
            ExprKind::Streaming {
                slice, expressions, ..
            } => {
                jobs.extend(slice);
                jobs.extend(expressions);
            }
            ExprKind::MinTypMax {
                minimum,
                typical,
                maximum,
            } => jobs.extend([*minimum, *typical, *maximum]),
            ExprKind::Tagged { value, .. } => jobs.extend(value),
            _ => {}
        }
    }
    Ok(())
}

/// Validate a queue index as an expression without evaluating it (20.6.2,
/// 20.7). A dummy int supplies the type of the queue's last index. This
/// does not change the meaning of an unbounded parameter elsewhere.
fn selection_jobs(
    base: ExprId,
    dimension: &DimensionKind,
    jobs: &mut Vec<ExprId>,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
    query: Option<SystemFunction>,
) -> Converted<()> {
    let native = tree.declarations();
    if let DimensionKind::Index(index) = dimension
        && let Some(bound) = containers::queue_index_context(*index, native, context, || {
            Ok(Expr::Literal("0".into()))
        })?
        && containers::native_type(base, native, tree, session, context)?
            .is_some_and(|ty| matches!(ty.layout.kind, ContainerKind::Queue { .. }))
    {
        if let Some(function) = query {
            reject_unbounded(*index, function, tree, session, &bound)?;
        } else {
            validate_index(*index, tree, session, &bound)?;
        }
        return Ok(());
    }
    dimension_jobs(dimension, jobs);
    Ok(())
}

fn dimension_jobs(dimension: &DimensionKind, jobs: &mut Vec<ExprId>) {
    match dimension {
        DimensionKind::Index(id) => jobs.push(*id),
        DimensionKind::Range { left, right } => jobs.extend([*left, *right]),
        DimensionKind::Indexed { base, width, .. } => jobs.extend([*base, *width]),
        DimensionKind::Queue(value) => jobs.extend(value),
        _ => {}
    }
}

/// Unevaluated array queries still require every selection operand to be
/// well typed (20.7). A comparison's one-bit result cannot hide an unknown name.
fn validate_index(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<()> {
    let value = expression_binding::bind(root, tree, session, context)?;
    if expr_static_width(tree, &value, context).is_none() {
        return Err(unsupported("query index type"));
    }
    validate_query_references(root, tree, session, context, |id, session| {
        type_binding::expression_type(id, tree, session, context)?
            .map(|_| ())
            .ok_or_else(|| unsupported("query index type"))
    })
}

pub(in crate::ast) fn validate_query_actual(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<()> {
    validate_query_references(root, tree, session, context, |id, session| {
        expression_types::type_of(tree, session, id, tree.declarations(), context).map(|_| ())
    })
}

/// Visit the value references of an unevaluated operand. A known result type
/// does not excuse an unknown argument or a malformed index.
fn validate_query_references(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
    mut validate: impl FnMut(ExprId, &mut Session) -> Converted<()>,
) -> Converted<()> {
    let native = tree.declarations();
    let mut jobs = vec![root];
    while let Some(id) = jobs.pop() {
        if matches!(&native.expression(id).kind, ExprKind::Name(name) if name.spelling == "$")
            && context.effect_values.contains_key(&id)
        {
            continue;
        }
        match &native.expression(id).kind {
            ExprKind::Name(_) | ExprKind::Literal(_) => {
                validate(id, session)?;
            }
            ExprKind::Member { .. } | ExprKind::Select { .. } => {
                validate(id, session)?;
                let mut base = id;
                loop {
                    match &native.expression(base).kind {
                        ExprKind::Member { expression, .. } => base = *expression,
                        ExprKind::Select {
                            expression,
                            dimension,
                        } => {
                            selection_jobs(
                                *expression,
                                &dimension.kind,
                                &mut jobs,
                                tree,
                                session,
                                context,
                                None,
                            )?;
                            base = *expression;
                        }
                        _ => break,
                    }
                }
            }
            ExprKind::Group(inner)
            | ExprKind::Unary {
                expression: inner, ..
            } => jobs.push(*inner),
            ExprKind::Binary { left, right, .. } | ExprKind::Assignment { left, right, .. } => {
                jobs.extend([*left, *right])
            }
            ExprKind::Conditional {
                condition,
                then_expression,
                else_expression,
            } => jobs.extend([*condition, *then_expression, *else_expression]),
            ExprKind::Cast { expression, .. } => jobs.push(*expression),
            ExprKind::Call {
                expression,
                arguments,
            } => {
                if expression_binding::native_name(tree, *expression, native)
                    .as_deref()
                    .and_then(SystemFunction::from_name)
                    .is_some_and(SystemFunction::has_unevaluated_operand)
                {
                    continue;
                }
                jobs.extend(arguments.iter().filter_map(|argument| argument.value));
            }
            ExprKind::Set(parts) => {
                expression_binding::push_inside_operands(parts, native, context, &mut jobs);
            }
            ExprKind::Concatenation(parts) => jobs.extend(parts),
            ExprKind::Replication { count, expressions } => {
                jobs.push(*count);
                jobs.extend(expressions);
            }
            _ => {}
        }
    }
    Ok(())
}

fn part_selected(mut root: ExprId, tree: &AnalysisContext<'_>) -> bool {
    loop {
        match &tree.declarations().expression(root).kind {
            ExprKind::Group(inner) => root = *inner,
            ExprKind::Select { dimension, .. } => {
                return matches!(
                    dimension.kind,
                    DimensionKind::Range { .. } | DimensionKind::Indexed { .. }
                );
            }
            _ => return false,
        }
    }
}

fn function_dimension_count(
    mut root: ExprId,
    tree: &AnalysisContext<'_>,
    context: &PackedDimensions,
) -> Option<usize> {
    let native = tree.declarations();
    loop {
        match &native.expression(root).kind {
            ExprKind::Group(inner) => root = *inner,
            ExprKind::Unary {
                operator,
                expression,
                ..
            } if matches!(operator.as_str(), "+" | "-" | "~") => root = *expression,
            ExprKind::Binary { operator, left, .. }
                if matches!(operator.as_str(), "<<" | ">>" | "<<<" | ">>>") =>
            {
                root = *left
            }
            _ => break,
        }
    }
    let callee = match native.expression(root).kind {
        ExprKind::Call { expression, .. } => expression,
        _ => root,
    };
    let (name, dimensions) = type_binding::argument_alias(callee, native)?;
    if !dimensions.is_empty()
        || context.get(&name).is_some()
        || context.const_env.contains_key(&name)
    {
        return None;
    }
    context.function_return_types.get(&name)?.dimensions
}

fn special_dimension_count(
    mut root: ExprId,
    tree: &AnalysisContext<'_>,
    function: SystemFunction,
) -> Option<usize> {
    loop {
        root = match &tree.declarations().expression(root).kind {
            ExprKind::Group(inner) => *inner,
            ExprKind::Unary {
                operator,
                expression,
                ..
            } if matches!(operator.as_str(), "+" | "-" | "~") => *expression,
            ExprKind::Binary { operator, left, .. }
                if matches!(operator.as_str(), "<<" | ">>" | "<<<" | ">>>") =>
            {
                *left
            }
            _ => break,
        };
    }
    match &tree.declarations().expression(root).kind {
        ExprKind::Type(id) => match &tree.declarations().data_type(*id).kind {
            celox_sv_syntax::DataTypeKind::Builtin(name) if name == "string" => {
                Some(usize::from(function == SystemFunction::Dimensions))
            }
            celox_sv_syntax::DataTypeKind::Builtin(name)
                if matches!(
                    name.as_str(),
                    "real" | "shortreal" | "realtime" | "chandle" | "event"
                ) =>
            {
                Some(0)
            }
            _ => None,
        },
        ExprKind::Literal(text)
            if !text.contains('\'')
                && text.replace('_', "").parse::<f64>().is_ok()
                && text.contains(['.', 'e', 'E']) =>
        {
            Some(0)
        }
        _ => None,
    }
}

fn scalar(width: usize, signed: bool, packed: bool) -> VariableDimensions {
    let mut ty = Type::new(TypeKind::Logic);
    ty.is_signed = signed;
    if packed {
        ty.packed_ranges.push(PackedRange::new(
            ConstExpr::Literal(width.saturating_sub(1).to_string()),
            ConstExpr::Literal("0".into()),
        ));
    }
    procedural::dimensions_from_type(&ty)
}

pub(in crate::ast) fn shape(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Option<VariableDimensions>> {
    enum Job {
        Enter(ExprId),
        /// An index, or `None` for `$`, the last element of a queue.
        Index(Option<ExprId>),
        /// Explicit endpoints, or a base and width with a +: or -: direction.
        Range(ExprId, ExprId, Option<bool>),
        Member(String),
    }
    let native = tree.declarations();
    let mut jobs = vec![Job::Enter(root)];
    let mut values = Vec::<VariableDimensions>::new();
    while let Some(job) = jobs.pop() {
        match job {
            Job::Enter(id) => {
                // A coverage query or an option member of a covergroup is
                // a value of the type 19.8 and 19.10 give it.
                if let Some(shape) =
                    super::super::covergroups::result_shape(tree, session, id, native, context)
                {
                    values.push(shape);
                    continue;
                }
                if let Some(shape) =
                    array_reductions::query_shape(id, native, tree, session, context)?
                {
                    values.push(shape);
                    continue;
                }
                // Array queries use the declared bounds even when the array
                // lives in a container, including a fixed array property.
                if let Some(storage) = containers::native_type(id, native, tree, session, context)?
                    && let Some(declared) = storage.fixed_type()
                {
                    values.push(procedural::bound_dimensions_from_type(
                        &declared,
                        &tree.functions,
                        &mut session.types,
                        &context.const_env,
                    ));
                    continue;
                }
                let callee = match native.expression(id).kind {
                    ExprKind::Call { expression, .. } => expression,
                    _ => id,
                };
                if let ExprKind::Member {
                    expression, name, ..
                } = &native.expression(callee).kind
                    && let Some(container) =
                        containers::native_type(*expression, native, tree, session, context)?
                {
                    // Validate the call without executing it. Pop returns the
                    // declared element type, including packed dimensions and
                    // authored bounds, rather than a flattened bit vector.
                    let value = expression_binding::bind(id, tree, session, context)?;
                    let shape = if matches!(name.spelling.as_str(), "pop_front" | "pop_back") {
                        procedural::dimensions_from_type(&container.element)
                    } else {
                        let ty = bound_bits_type(tree, &value, context)
                            .ok_or_else(|| unsupported("container method result type"))?;
                        scalar(ty.width, ty.signed, ty.width > 1)
                    };
                    values.push(shape);
                    continue;
                }
                if let Some((name, dimensions)) = type_binding::argument_alias(id, native)
                    && dimensions.is_empty()
                {
                    let imported = scope::imported(tree);
                    let receiver = name.split('.').next().unwrap_or(&name);
                    let local_receiver = context.get(receiver).is_some()
                        || context.const_env.contains_key(receiver)
                        || context.parameter_values.contains_key(receiver);
                    let binding = if local_receiver {
                        None
                    } else {
                        imported.member_binding(&name, context)
                    };
                    if let Some(shape) = context.get(binding.as_deref().unwrap_or(&name)) {
                        values.push(shape.clone());
                        continue;
                    }
                    if !context.const_env.contains_key(&name)
                        && !context.parameter_values.contains_key(&name)
                        && let Some(ty) = context.type_aliases.get(&name)
                    {
                        values.push(procedural::dimensions_from_type(ty));
                        continue;
                    }
                    if let Some(ty) = parameter_type_from_const_env(&context.const_env, &name) {
                        let count = context
                            .const_env
                            .get(&parameter_dimensions_marker(&name))
                            .and_then(|n| usize::try_from(*n).ok());
                        let rank = context
                            .const_env
                            .get(&parameter_rank_marker(&name))
                            .copied();
                        let mut shape = scalar(
                            ty.width,
                            ty.signed,
                            ty.width > 1 || rank.is_some_and(|rank| rank > 0),
                        );
                        if let Some(count) = count {
                            let ranges = (0..count)
                                .map(|index| {
                                    Some(PackedRange::new(
                                        ConstExpr::Literal(
                                            context
                                                .const_env
                                                .get(&parameter_dimension_marker(
                                                    &name, index, "left",
                                                ))?
                                                .to_string(),
                                        ),
                                        ConstExpr::Literal(
                                            context
                                                .const_env
                                                .get(&parameter_dimension_marker(
                                                    &name, index, "right",
                                                ))?
                                                .to_string(),
                                        ),
                                    ))
                                })
                                .collect::<Option<Vec<_>>>();
                            if let Some(ranges) = ranges
                                && (count > 0 || rank == Some(0))
                            {
                                shape.packed = signal_packed_dimension_widths(&ranges);
                            }
                        }
                        values.push(shape);
                        continue;
                    }
                }
                match &native.expression(id).kind {
                    ExprKind::Call { expression, .. }
                        if let Some(name) =
                            expression_binding::callable_name(tree, *expression, native)
                            && let Some(ty) = context
                                .function_return_types
                                .get(&name)
                                .and_then(|meta| meta.pattern_type.as_ref())
                                .or_else(|| {
                                    context
                                        .functions
                                        .get(&name)
                                        .and_then(|f| f.return_type.as_ref())
                                })
                            && ty.plain_union_identity().is_some() =>
                    {
                        let shape = procedural::dimensions_from_type(ty);
                        expression_binding::bind_value(
                            id,
                            native,
                            tree,
                            session,
                            context,
                            Some(&shape),
                        )?;
                        values.push(shape);
                    }
                    // Before a hierarchical target is bound, a type
                    // query can reach the root scope (23.3.1). It has
                    // no value of its own. Let binding resolve the full
                    // name and retry the query with its declared shape.
                    ExprKind::Name(name)
                        if name.spelling == "$root"
                            && matches!(jobs.last(), Some(Job::Member(_))) =>
                    {
                        return Ok(None);
                    }
                    ExprKind::Group(inner) => jobs.push(Job::Enter(*inner)),
                    ExprKind::Type(ty) => {
                        let Some(ty) = type_binding::bind(*ty, tree, session, context)? else {
                            return Ok(None);
                        };
                        values.push(procedural::dimensions_from_type(&ty));
                    }
                    ExprKind::Select {
                        expression,
                        dimension,
                    } => {
                        // A character selected from a string has the fixed type
                        // byte regardless of its current length (6.16).
                        if let DimensionKind::Index(index) = dimension.kind
                            && expression_binding::native_string(
                                tree,
                                session,
                                *expression,
                                native,
                                context,
                            )
                        {
                            expression_binding::bind(*expression, tree, session, context)?;
                            validate_index(index, tree, session, context)?;
                            values.push(scalar(8, true, true));
                            continue;
                        }
                        // An element of a dynamic array, a queue or an
                        // associative array has the element type of the
                        // container, whatever the index, which a query
                        // does not evaluate (IEEE 1800-2023 20.6.2, 20.7).
                        if matches!(
                            dimension.kind,
                            DimensionKind::Index(_) | DimensionKind::Queue(None)
                        ) && let Some(container) =
                            containers::native_type(*expression, native, tree, session, context)?
                        {
                            // The container is not evaluated either, but
                            // the expression that produces it must still
                            // be well typed: `native_type` above reads a
                            // function result or a conditional from its
                            // type metadata without checking the call's
                            // arguments or the conditional's condition
                            // and other branch. Validate the base
                            // without using its value, as the normal
                            // path validates the operand it enters.
                            expression_binding::bind(*expression, tree, session, context)?;
                            validate_index(*expression, tree, session, context)?;
                            // The index is not evaluated, but it must
                            // still be well typed, as on the `Job::Index`
                            // path below (IEEE 1800-2023 20.7). So must
                            // the indices of any container selects in the
                            // base, which this shortcut also bypasses.
                            let mut base = id;
                            let mut indices = Vec::new();
                            while let ExprKind::Select {
                                expression: inner,
                                dimension: inner_dimension,
                            } = &native.expression(base).kind
                            {
                                if matches!(inner_dimension.kind, DimensionKind::Index(_)) {
                                    selection_jobs(
                                        *inner,
                                        &inner_dimension.kind,
                                        &mut indices,
                                        tree,
                                        session,
                                        context,
                                        None,
                                    )?;
                                }
                                base = *inner;
                            }
                            for index in indices {
                                validate_index(index, tree, session, context)?;
                            }
                            // An element that is itself a container is a
                            // whole container, whose size depends on its
                            // elements: reject it rather than describing
                            // its handle as a packed range.
                            // A fixed-size array element has the
                            // dimensions of its type.
                            if let Some(fixed) = container
                                .element
                                .container()
                                .and_then(|inner| inner.fixed_type())
                            {
                                values.push(procedural::dimensions_from_type(&fixed));
                                continue;
                            }
                            if container.element.container().is_some() {
                                return Err(unsupported("query of a container element"));
                            }
                            values.push(procedural::dimensions_from_type(&container.element));
                            continue;
                        }
                        match dimension.kind {
                            DimensionKind::Index(index) => jobs.push(Job::Index(Some(index))),
                            DimensionKind::Queue(None) => jobs.push(Job::Index(None)),
                            DimensionKind::Range { left, right } => {
                                jobs.push(Job::Range(left, right, None))
                            }
                            DimensionKind::Indexed {
                                base,
                                width,
                                ref operator,
                            } => jobs.push(Job::Range(base, width, Some(operator == "+:"))),
                            _ => return Err(unsupported("query selection")),
                        }
                        jobs.push(Job::Enter(*expression));
                    }
                    ExprKind::Member {
                        expression,
                        separator,
                        name,
                    } if separator == "." => {
                        if let Some(bound) =
                            expression_binding::path_signal(tree, session, id, native, context)
                            && let Some(shape) = context.get(&bound)
                        {
                            values.push(shape.clone());
                            continue;
                        }
                        jobs.push(Job::Member(instances::normalize_identifier(&name.spelling)));
                        jobs.push(Job::Enter(*expression));
                    }
                    ExprKind::Unary {
                        operator,
                        expression,
                        ..
                    } if matches!(operator.as_str(), "+" | "-" | "~") => {
                        jobs.push(Job::Enter(*expression))
                    }
                    ExprKind::Binary {
                        operator,
                        left,
                        right,
                    } if matches!(operator.as_str(), "<<" | ">>" | "<<<" | ">>>") => {
                        expression_binding::bind(*right, tree, session, context)?;
                        jobs.push(Job::Enter(*left));
                    }
                    ExprKind::Cast { target, .. } => {
                        expression_binding::bind(id, tree, session, context)?;
                        let ty = match native.expression(*target).kind {
                            ExprKind::Type(ty) => type_binding::bind(ty, tree, session, context)?,
                            _ => type_binding::argument_alias(*target, native)
                                .filter(|(_, dimensions)| dimensions.is_empty())
                                .and_then(|(name, _)| context.type_aliases.get(&name).cloned()),
                        };
                        if let Some(ty) = ty {
                            values.push(procedural::dimensions_from_type(&ty));
                        } else {
                            let value = expression_binding::bind(id, tree, session, context)?;
                            let Some(ty) = bound_bits_type(tree, &value, context) else {
                                return Ok(None);
                            };
                            values.push(scalar(ty.width, ty.signed, true));
                        }
                    }
                    _ => {
                        if special_dimension_count(id, tree, SystemFunction::Dimensions).is_some() {
                            return Ok(None);
                        }
                        let value = expression_binding::bind(id, tree, session, context)?;
                        // Retain the function's declared dimensions and bounds, even
                        // when there is no dispatcher in this scope (20.7, 25.9).
                        if let Expr::Call {
                            callee: Callee::Subroutine(name),
                            ..
                        } = &value
                            && let Some(ty) = context
                                .function_return_types
                                .get(name)
                                .and_then(|result| result.declared_result.as_ref())
                        {
                            values.push(procedural::dimensions_from_type(ty));
                            continue;
                        }
                        let Some(ty) = bound_bits_type(tree, &value, context) else {
                            return Ok(None);
                        };
                        let mut shape = scalar(
                            ty.width,
                            ty.signed,
                            ty.width > 1
                                || matches!(
                                    value,
                                    Expr::Literal(_)
                                        | Expr::Concat(_)
                                        | Expr::RepeatConcat { .. }
                                        | Expr::Resize { .. }
                                ),
                        );
                        if let Expr::Call {
                            callee: Callee::Subroutine(name),
                            ..
                        } = &value
                            && let Some(metadata) = context.function_return_types.get(name)
                            && let Some(count) = metadata.dimensions
                        {
                            // The bits of a chandle are its storage, not a
                            // packed dimension (IEEE 1800-2023 6.14).
                            if metadata.chandle {
                                shape.chandle = true;
                            } else if count == 0 {
                                shape.packed.clear();
                            }
                        }
                        values.push(shape);
                    }
                }
            }
            Job::Index(index) => {
                if let Some(index) = index {
                    validate_index(index, tree, session, context)?;
                }
                let shape = values
                    .last_mut()
                    .ok_or_else(|| unsupported("query shape"))?;
                if !shape.unpacked.is_empty() {
                    shape.unpacked_mut().remove(0);
                } else if !shape.packed.is_empty() {
                    shape.packed.remove(0);
                    if shape.packed.is_empty() {
                        shape.members = Default::default();
                    }
                } else {
                    return Err(unsupported("query selection of scalar"));
                }
            }
            Job::Range(left, right, plus) => {
                let shape = values
                    .last_mut()
                    .ok_or_else(|| unsupported("query shape"))?;
                let value = |expr: &ConstExpr| {
                    eval_ast_const_expr(&tree.functions, expr, &context.const_env)
                };
                let left = if plus.is_some() {
                    validate_index(left, tree, session, context)?;
                    if shape.unpacked.is_empty() {
                        None
                    } else {
                        // A variable base is legal. Only a constant one
                        // contributes bounds to the type of the slice.
                        constant_binding::bind_query(
                            left, native, tree, session, context, &mut None,
                        )
                        .ok()
                        .flatten()
                        .as_ref()
                        .and_then(value)
                    }
                } else {
                    constant_binding::bind(left, tree, session, context)?
                        .as_ref()
                        .and_then(value)
                };
                let right = constant_binding::bind(right, tree, session, context)?
                    .as_ref()
                    .and_then(value);
                let width = if plus.is_some() {
                    right
                } else {
                    left.zip(right)
                        .and_then(|(l, r)| i128::try_from(l.abs_diff(r)).ok()?.checked_add(1))
                };
                let Some(width) = width
                    .and_then(|v| usize::try_from(v).ok())
                    .filter(|v| *v > 0)
                else {
                    return Err(unsupported("query part-select width"));
                };
                if let Some(dim) = shape.unpacked.first() {
                    let bounds = match plus {
                        None => left.zip(right),
                        Some(plus) => left.zip(value(&dim.left).zip(value(&dim.right))).and_then(
                            |(base, (l, r))| {
                                selects::indexed_bounds(base, width as i128, plus, l < r)
                            },
                        ),
                    };
                    let (left, right) = bounds.unwrap_or((width as i128 - 1, 0));
                    shape.unpacked_mut()[0] = UnpackedDimension {
                        left: types::bound_literal(left),
                        right: types::bound_literal(right),
                        width: ConstExpr::Literal(width.to_string()),
                    };
                    continue;
                }
                if shape.packed.is_empty() {
                    return Err(unsupported("query part-select"));
                }
                // Preserve the remaining declared rank; the selected dimension
                // has its authored range width, with lower dimensions intact.
                shape.packed[0] = scalar(width, false, true).packed.remove(0);
                shape.signed = false;
                shape.members = Default::default();
            }
            Job::Member(name) => {
                let shape = values
                    .last_mut()
                    .ok_or_else(|| unsupported("query member shape"))?;
                if !shape.unpacked.is_empty() {
                    return Err(unsupported("query array member"));
                }
                if let Some(member) = shape
                    .unpacked_struct_in(&session.types)
                    .and_then(|record| record.member(&name))
                {
                    *shape = procedural::dimensions_from_type(&member.r#type);
                    continue;
                }
                let Some(member) = shape.members.iter().find(|member| member.name() == name) else {
                    return Ok(None);
                };
                *shape = procedural::dimensions_from_type(member.r#type());
            }
        }
    }
    Ok(values.pop())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_queries_preserve_declared_shape_without_running_operands() {
        let session = &mut Session::default();
        let source = "module M; logic[1:0][3:0] a; logic[7:0] memory[2:5]; int counter;function automatic logic[1:0][3:0] f();counter++;return '0;endfunction assign y=$bits(a)+$size(a)+$dimensions(a)+$left(a)+$right(a)+$low(a)+$high(a)+$increment(a)+$bits(memory)+$size(memory)+$dimensions(memory)+$unpacked_dimensions(memory)+$bits(memory[2])+$size(memory[2])+$dimensions(memory[2])+$unpacked_dimensions(memory[2])+$dimensions(1'b1)+$dimensions(1.25)+$unpacked_dimensions(memory[2+:1])+$bits(a[1:0])+$dimensions(a[1:0])+$size(a[1:0])+$bits(f())+$size(f())+$dimensions(f())+$bits(type(logic[3:0]))+$bits(type(int'(0)));endmodule";
        let tree = crate::source_tree::parse_source(
            source,
            std::path::Path::new("native-query-shapes.sv"),
        )
        .unwrap();
        let tree = AnalysisContext::unspecialized(&tree);
        let mut context = PackedDimensions {
            scope_types_complete: true,
            ..PackedDimensions::default()
        };
        context.function_return_types.insert(
            "f".into(),
            FunctionReturnMetadata {
                declared_result: None,
                semantic_type: None,
                arguments: Some(Arc::from([])),
                width: Some(8),
                first_packed_dimension_width: Some(2),
                dimensions: Some(2),
                signed: false,
                is_2state: false,
                string: false,
                chandle: false,
                pattern_type: None,
                container: None,
            },
        );
        for declaration in &tree.declarations().data_declarations {
            let celox_sv_syntax::DataDeclaration::Variables(declaration) = declaration else {
                continue;
            };
            let base = type_binding::bind(declaration.data_type, &tree, session, &context)
                .unwrap()
                .unwrap();
            for variable in &declaration.variables {
                let ty = types::type_with_unpacked_ranges(
                    base.clone(),
                    constant_binding::bind_unpacked_ranges(
                        &variable.dimensions,
                        &tree,
                        session,
                        &context,
                    )
                    .unwrap(),
                )
                .unwrap();
                context.insert(
                    instances::normalize_identifier(&variable.name.spelling),
                    procedural::dimensions_from_type(&ty),
                );
            }
        }
        let mut calls = tree
            .declarations()
            .expression_nodes()
            .filter_map(|(id, expression)| {
                let ExprKind::Call {
                    expression: callee, ..
                } = &expression.kind
                else {
                    return None;
                };
                let ExprKind::Name(name) = &tree.declarations().expression(*callee).kind else {
                    return None;
                };
                name.spelling
                    .starts_with('$')
                    .then_some((id, expression.tokens))
            })
            .collect::<Vec<_>>();
        calls.sort_by_key(|(_, range)| range.start);
        let actual = calls
            .into_iter()
            .map(|(root, _)| {
                let value = query_value(root, &tree, session, &context)
                    .unwrap()
                    .unwrap();
                expr_to_const(session, value)
                    .and_then(|value| {
                        eval_ast_const_expr(&tree.functions, &value, &context.const_env)
                    })
                    .unwrap()
            })
            .collect::<Vec<_>>();
        assert_eq!(
            actual,
            [
                8, 2, 2, 1, 0, 0, 1, 1, 32, 4, 2, 1, 8, 8, 1, 0, 1, 0, 1, 8, 2, 2, 8, 2, 2, 4, 32
            ]
        );
    }
}
