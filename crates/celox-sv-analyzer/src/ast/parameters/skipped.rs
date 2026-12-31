//! Validate unevaluated parameter operands by native ownership. Shape checks
//! visit authored items once, never materializing a replication or target array.
use super::*;
use celox_sv_syntax::{DimensionKind, ExprId, ExprKind};

fn integer(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<i128> {
    constant_binding::bind(root, tree, session, dims)?
        .and_then(|value| eval_ast_const_expr(&tree.functions, &value, &dims.const_env))
        .ok_or_else(|| unsupported("parameter shape expression that is not a known constant"))
}

/// Whether native expression `root` has a concatenation or replication with
/// a real operand.
fn real_concatenation(root: ExprId, tree: &AnalysisContext<'_>) -> bool {
    let native = tree.declarations();
    let tokens = native.expression(root).tokens;
    tree.spans()
        .expressions
        .within(&[tokens])
        .into_iter()
        .any(|id| match &native.expression(id).kind {
            ExprKind::Concatenation(operands)
            | ExprKind::Replication {
                expressions: operands,
                ..
            } => operands
                .iter()
                .any(|operand| super::super::validation::real_operand(*operand, native, tree)),
            _ => false,
        })
}

fn bound(
    root: ExprId,
    unknown: bool,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<()> {
    let value = constant_binding::bind(root, tree, session, dims)?
        .ok_or_else(|| unsupported("parameter selection bound that is not constant"))?;
    if eval_ast_const_expr(&tree.functions, &value, &dims.const_env).is_none()
        && !(unknown && selects::const_index_has_unknown_value(&value, dims))
    {
        return Err(unsupported(
            "parameter selection bound that is not constant",
        ));
    }
    Ok(())
}

fn dimension(
    kind: &DimensionKind,
    stream: bool,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<()> {
    match kind {
        DimensionKind::Index(index) => bound(*index, !stream, tree, session, dims),
        DimensionKind::Range { left, right } => {
            bound(*left, false, tree, session, dims)?;
            bound(*right, false, tree, session, dims)
        }
        DimensionKind::Indexed {
            base,
            width,
            operator,
        } => {
            bound(*base, !stream, tree, session, dims)?;
            let width = integer(*width, tree, session, dims)?;
            if width <= 0 {
                return Err(unsupported("indexed selection width must be positive"));
            }
            if stream {
                let start = integer(*base, tree, session, dims)?;
                let end = if operator == "+:" {
                    start.checked_add(width - 1)
                } else {
                    start.checked_sub(width - 1)
                };
                end.ok_or_else(|| unsupported("streaming with range bounds overflow"))?;
            }
            Ok(())
        }
        _ => Err(unsupported("parameter selection dimension")),
    }
}

fn value_name(
    functions: &const_functions::ConstantFunctions,
    name: &str,
    query: bool,
    dims: &PackedDimensions,
    unavailable: &HashSet<String>,
) -> Converted<()> {
    if unavailable.contains(name) {
        return Err(unsupported(format!(
            "parameter `{name}` is not in the declaration prefix"
        )));
    }
    let constant = dims.const_env.contains_key(name)
        || dims.parameter_values.contains_key(name)
        || dims
            .const_env
            .contains_key(&unbounded_parameter_marker(name));
    if constant
        || query
            && (dims.get(name).is_some()
                || dims.type_aliases.contains_key(name)
                || dims.const_env.contains_key(&variable_bits_marker(name)))
    {
        return Ok(());
    }
    // A zero-argument constant call may omit parentheses. A visible value
    // with the same spelling still shadows that callable, as in ordinary binding.
    if dims.get(name).is_none() && const_functions::is_constant_function(functions, name) {
        let (actuals, _) = expression_binding::arguments(name, &[], dims)?;
        return const_functions::validate_argument_bindings(
            functions,
            name,
            &actuals.iter().map(Option::is_some).collect::<Vec<_>>(),
        );
    }
    Err(AnalyzerError::NonConstantExpression {
        construct: "parameter operand".into(),
        name: name.into(),
    })
}

/// `names` is enabled for a folded value; class-header selection validation
/// retains the original policy of checking shapes without requiring values.
pub(in crate::ast) fn validate(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    unavailable: &HashSet<String>,
    names: bool,
) -> Converted<()> {
    let native = tree.declarations();
    let mut context = dimensions::query_context_for_operand(root, tree, session, dims)?;
    context.constant_indexed_base = true;
    let dims = &context;
    // Receiving shapes propagate only through groups, casts and function actuals.
    // Every other pattern requires its own explicit type.
    let mut jobs = vec![(root, false, None::<VariableDimensions>)];
    while let Some((id, query, receiving)) = jobs.pop() {
        let push = |jobs: &mut Vec<_>, id| jobs.push((id, query, None));
        match &native.expression(id).kind {
            ExprKind::Literal(_) | ExprKind::Type(_) => {}
            ExprKind::Name(name) => {
                let name = instances::normalize_identifier(&name.spelling);
                if names {
                    value_name(&tree.functions, &name, query, dims, unavailable)?;
                }
            }
            ExprKind::Group(inner) => jobs.push((*inner, query, receiving)),
            ExprKind::Unary { expression, .. } => push(&mut jobs, *expression),
            ExprKind::Binary { left, right, .. } | ExprKind::Assignment { left, right, .. } => {
                push(&mut jobs, *right);
                push(&mut jobs, *left);
            }
            ExprKind::Conditional {
                condition,
                then_expression,
                else_expression,
            } => {
                push(&mut jobs, *else_expression);
                push(&mut jobs, *then_expression);
                push(&mut jobs, *condition);
            }
            ExprKind::PatternMatch {
                expression,
                pattern,
            } => {
                let mut constants = Vec::new();
                pattern.constants(&mut constants);
                for id in constants {
                    push(&mut jobs, id);
                }
                push(&mut jobs, *expression);
            }
            ExprKind::Member {
                expression,
                separator,
                ..
            } => {
                if separator == "::"
                    && let Some(name) = expression_binding::native_name(tree, id, native)
                {
                    if names {
                        value_name(&tree.functions, &name, query, dims, unavailable)?;
                    }
                } else {
                    push(&mut jobs, *expression);
                }
            }
            ExprKind::Call {
                expression,
                arguments,
            } => {
                let name = expression_binding::callable_name(tree, *expression, native)
                    .ok_or_else(|| unsupported("function name in parameter operand"))?;
                if let Some(function) = SystemFunction::from_name(&name) {
                    let args = arguments
                        .iter()
                        .map(|arg| {
                            if arg.value.is_some() {
                                system_functions::Arg::Given
                            } else {
                                system_functions::Arg::Omitted
                            }
                        })
                        .collect::<Vec<_>>();
                    let positional = arguments.iter().all(|arg| arg.name.is_none());
                    system_functions::check_call(
                        &name,
                        positional.then_some(args.as_slice()),
                        system_functions::CallSite::Expression,
                    )?;
                    for (position, argument) in arguments.iter().enumerate() {
                        if let Some(value) = argument.value {
                            jobs.push((
                                value,
                                if function.has_unevaluated_operand() {
                                    position == 0
                                } else {
                                    query
                                },
                                None,
                            ));
                        }
                    }
                } else if name == "$sformatf" {
                    // A constant system function that is a string operation
                    // (IEEE 1800-2023 11.2.1, 21.3.3).
                    for argument in arguments {
                        if let Some(value) = argument.value {
                            jobs.push((value, query, None));
                        }
                    }
                } else if name.starts_with('$') {
                    return Err(AnalyzerError::UnknownSystemTf { name });
                } else {
                    if unavailable.contains(&name) {
                        return Err(unsupported(format!(
                            "parameter `{name}` is not in the declaration prefix"
                        )));
                    }
                    let (actuals, _) = expression_binding::arguments(&name, arguments, dims)?;
                    const_functions::validate_argument_bindings(
                        &tree.functions,
                        &name,
                        &actuals.iter().map(Option::is_some).collect::<Vec<_>>(),
                    )?;
                    for (position, value) in actuals.into_iter().enumerate() {
                        if let Some(value) = value {
                            let shape = dims
                                .subroutine_param_shapes
                                .get(&name)
                                .and_then(|shapes| shapes.get(position))
                                .cloned();
                            jobs.push((value, query, shape));
                        }
                    }
                }
            }
            ExprKind::Select {
                expression,
                dimension: selection,
            } => {
                dimension(&selection.kind, false, tree, session, dims)?;
                // Named aggregate selectors need declared rank/member checks. A
                // concatenation's huge payload remains unevaluated.
                let mut base = *expression;
                loop {
                    base = expression_binding::ungroup(base, native);
                    match native.expression(base).kind {
                        ExprKind::Select { expression, .. }
                        | ExprKind::Member { expression, .. } => base = expression,
                        _ => break,
                    }
                }
                if matches!(native.expression(base).kind, ExprKind::Name(_)) {
                    dimensions::operand_shape(id, tree, session, dims)?
                        .ok_or_else(|| unsupported("parameter selection shape"))?;
                }
                push(&mut jobs, *expression);
                dimension_jobs(&selection.kind, &mut jobs, query);
            }
            ExprKind::StreamSelect {
                expression,
                dimension: selection,
            } => {
                dimension(&selection.kind, true, tree, session, dims)?;
                let shape = dimensions::operand_shape(*expression, tree, session, dims)?
                    .ok_or_else(|| unsupported("streaming with operand shape"))?;
                if shape.unpacked.len() != 1 {
                    return Err(unsupported(
                        "streaming with requires a one-dimensional unpacked array",
                    ));
                }
                push(&mut jobs, *expression);
                dimension_jobs(&selection.kind, &mut jobs, query);
            }
            ExprKind::Cast { target, expression } => {
                let cast = expression_binding::cast_target_native(
                    *target,
                    *expression,
                    native,
                    tree,
                    session,
                    dims,
                )?;
                let shape =
                    if let Some(name) = expression_binding::native_name(tree, *target, native)
                        && let Some(ty) = dims.type_aliases.get(&name)
                    {
                        Some(procedural::dimensions_from_type(ty))
                    } else {
                        let width = match cast {
                            casts::RuntimeCastTarget::Integral { target, .. }
                            | casts::RuntimeCastTarget::Zero(target) => Some(target.width),
                            casts::RuntimeCastTarget::Signing(_)
                            | casts::RuntimeCastTarget::String => None,
                            casts::RuntimeCastTarget::Real { short } => {
                                Some(if short { 32 } else { 64 })
                            }
                        };
                        width.map(|width| {
                            let mut ty = Type::new(TypeKind::Logic);
                            ty.packed_ranges.push(PackedRange::new(
                                ConstExpr::Literal((width - 1).to_string()),
                                ConstExpr::Literal("0".into()),
                            ));
                            procedural::dimensions_from_type(&ty)
                        })
                    };
                jobs.push((*expression, query, shape));
            }
            ExprKind::Concatenation(parts) => {
                for part in parts {
                    push(&mut jobs, *part);
                }
            }
            ExprKind::Replication { count, expressions } => {
                if integer(*count, tree, session, dims)? < 0 {
                    return Err(unsupported(
                        "parameter repetition count must be a nonnegative known constant",
                    ));
                }
                jobs.push((*count, false, None));
                for part in expressions {
                    push(&mut jobs, *part);
                }
            }
            ExprKind::Streaming {
                slice, expressions, ..
            } => {
                if let Some(slice) = slice {
                    let valid = if let ExprKind::Type(ty) = native.expression(*slice).kind {
                        type_binding::bind(ty, tree, session, dims)?
                            .and_then(|ty| {
                                casts::expr_type_from_type(&tree.functions, &ty, &dims.const_env)
                            })
                            .is_some_and(|ty| ty.width > 0)
                    } else {
                        type_binding::argument_alias(*slice, native)
                            .and_then(|(name, dimensions)| dimensions.is_empty().then_some(name))
                            .and_then(|name| dims.type_aliases.get(&name))
                            .and_then(|ty| {
                                casts::expr_type_from_type(&tree.functions, ty, &dims.const_env)
                            })
                            .is_some_and(|ty| ty.width > 0)
                            || integer(*slice, tree, session, dims).is_ok_and(|size| size > 0)
                    };
                    if !valid {
                        return Err(unsupported(
                            "streaming slice size must be a positive known constant or a sized type",
                        ));
                    }
                }
                for part in expressions {
                    push(&mut jobs, *part);
                }
            }
            ExprKind::Pattern { .. } => {
                let shape = patterns::typed_shape(id, tree, dims)?
                    .or(receiving)
                    .ok_or_else(|| unsupported("assignment pattern without a target type"))?;
                for (value, shape) in pattern_items(id, &shape, tree, session, dims)? {
                    jobs.push((value, query, Some(shape)));
                }
            }
            ExprKind::Set(parts) => {
                for part in parts {
                    dimension_jobs(&part.kind, &mut jobs, query);
                }
            }
            ExprKind::Unique(items) => {
                for item in items {
                    dimension_jobs(&item.kind, &mut jobs, query);
                }
            }
            ExprKind::Dist { expression, items } => {
                push(&mut jobs, *expression);
                for item in items {
                    dimension_jobs(&item.value.kind, &mut jobs, query);
                    if let Some(weight) = item.weight {
                        push(&mut jobs, weight.value);
                    }
                }
            }
            ExprKind::MinTypMax {
                minimum,
                typical,
                maximum,
            } => {
                for part in [minimum, typical, maximum] {
                    push(&mut jobs, *part);
                }
            }
            ExprKind::Tagged { value, .. } => {
                if let Some(value) = value {
                    push(&mut jobs, *value);
                }
            }
            ExprKind::Copy(_) => {
                return Err(unsupported("shallow copy in skipped operand"));
            }
            ExprKind::ArrayMethodWith { .. } if array_reductions::is_reduction(id, native) => {
                expression_types::type_of(tree, session, id, native, dims)?;
            }
            ExprKind::ArrayMethodWith { .. }
            | ExprKind::RandomizeWith { .. }
            | ExprKind::ConstraintForeach { .. }
            | ExprKind::SoftConstraint { .. }
            | ExprKind::DisableSoft { .. }
            | ExprKind::SolveBefore { .. } => {
                return Err(unsupported("array method with expression"));
            }
            ExprKind::Parameterized { .. } => {
                return Err(unsupported("parameterized value in skipped operand"));
            }
        }
    }
    Ok(())
}

fn dimension_jobs(
    kind: &DimensionKind,
    jobs: &mut Vec<(ExprId, bool, Option<VariableDimensions>)>,
    query: bool,
) {
    match kind {
        DimensionKind::Index(id) => jobs.push((*id, query, None)),
        DimensionKind::Range { left, right } => {
            jobs.extend([(*left, false, None), (*right, false, None)])
        }
        DimensionKind::Indexed { base, width, .. } => {
            jobs.extend([(*base, query, None), (*width, false, None)])
        }
        _ => {}
    }
}

/// Sparse shape validation: each authored item is checked once, including a
/// repeated item and a default covering a huge target. No target-sized vector.
fn pattern_items(
    root: ExprId,
    shape: &VariableDimensions,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Vec<(ExprId, VariableDimensions)>> {
    use bound_patterns::{Key, NativeKind};
    let plan = bound_patterns::prepare_native(root, tree, session, dims, Some(shape))?;
    let wrong = || unsupported("assignment pattern items do not match the target shape");
    if shape.unpacked.is_empty() && shape.packed.len() <= 1 && !shape.members.is_empty() {
        if shape.members[0].in_union() {
            return Err(AnalyzerError::UnionAssignmentPattern);
        }
        let mut values = Vec::new();
        match plan.kind {
            NativeKind::List => {
                if plan.bindings.len() != shape.members.len() {
                    return Err(wrong());
                }
                for (value, member) in plan.bindings.into_iter().zip(&shape.members) {
                    values.push((value, procedural::dimensions_from_type(member.r#type())));
                }
            }
            NativeKind::Keyed(keys) => {
                let mut named = HashMap::default();
                let mut typed = Vec::new();
                let mut default = None;
                for (key, value) in keys.into_iter().zip(plan.bindings) {
                    match key {
                        Key::Member(name) => {
                            if !shape.members.iter().any(|member| member.name() == name) {
                                return Err(unsupported("assignment pattern structure key"));
                            }
                            named.insert(name, value);
                        }
                        Key::Type(id) => {
                            let ty = expression_types::cast_type(
                                tree,
                                session,
                                id,
                                tree.declarations(),
                                dims,
                            )
                            .ok_or_else(|| unsupported("assignment pattern type key"))?;
                            typed.push((ty, value));
                        }
                        Key::Default => default = Some(value),
                        Key::Index(_) | Key::Name { .. } => {
                            return Err(unsupported("structure assignment pattern form"));
                        }
                    }
                }
                for member in &shape.members {
                    // Member, then type, then default keys (10.9.2).
                    let value = named
                        .get(member.name())
                        .copied()
                        .or_else(|| {
                            let member_type = semantic_types::of_type(
                                &mut session.types,
                                &tree.functions,
                                member.r#type(),
                                &dims.const_env,
                            )?;
                            typed
                                .iter()
                                .rev()
                                .find(|(ty, _)| session.types.matches(member_type, *ty))
                                .map(|(_, value)| *value)
                        })
                        .or(default)
                        .ok_or_else(wrong)?;
                    values.push((value, procedural::dimensions_from_type(member.r#type())));
                }
            }
            NativeKind::Repeat(_) => return Err(unsupported("structure assignment pattern form")),
        }
        return Ok(values);
    }
    // Only the last branch models a packed integer vector as its bits;
    // its items are not array elements a type key can match (10.9).
    let (count, low, high, element, integer) =
        if let Some((dim, rest)) = shape.unpacked.split_first() {
            let left = eval_ast_const_expr(&tree.functions, &dim.left, &dims.const_env)
                .ok_or_else(wrong)?;
            let right = eval_ast_const_expr(&tree.functions, &dim.right, &dims.const_env)
                .ok_or_else(wrong)?;
            let count = usize::try_from(left.abs_diff(right))
                .ok()
                .and_then(|v| v.checked_add(1))
                .ok_or_else(wrong)?;
            (
                count,
                left.min(right),
                left.max(right),
                shape.derived(VariableShape {
                    declared: type_names::Declared::default(),
                    chandle: false,
                    real: false,
                    shortreal: false,
                    string: false,
                    unpacked: rest.to_vec(),
                    ..shape.clone_shape()
                }),
                false,
            )
        } else if let Some((dim, rest)) = shape.packed.split_first()
            && !rest.is_empty()
        {
            let left = eval_ast_const_expr(&tree.functions, &dim.left, &dims.const_env)
                .ok_or_else(wrong)?;
            let right = eval_ast_const_expr(&tree.functions, &dim.right, &dims.const_env)
                .ok_or_else(wrong)?;
            let count = usize::try_from(left.abs_diff(right))
                .ok()
                .and_then(|v| v.checked_add(1))
                .ok_or_else(wrong)?;
            (
                count,
                left.min(right),
                left.max(right),
                shape.derived(VariableShape {
                    declared: type_names::Declared::default(),
                    real: false,
                    shortreal: false,
                    string: false,
                    packed: rest.to_vec(),
                    ..shape.clone_shape()
                }),
                false,
            )
        } else {
            let count = patterns::shape_width(&tree.functions, shape, dims).ok_or_else(wrong)?;
            (
                count,
                0,
                count as i128 - 1,
                VariableDimensions::new(VariableShape {
                    declared: type_names::Declared::default(),
                    chandle: false,
                    randomizable: true,
                    real: false,
                    shortreal: false,
                    string: false,
                    packed: Vec::new(),
                    unpacked: Vec::new(),
                    members: Default::default(),
                    signed: false,
                    is_2state: shape.is_2state,
                    signed_element_depth: None,
                }),
                true,
            )
        };
    match plan.kind {
        NativeKind::List => {
            if plan.bindings.len() != count {
                return Err(wrong());
            }
        }
        NativeKind::Repeat(times) => {
            if times.checked_mul(plan.bindings.len()) != Some(count) {
                return Err(wrong());
            }
        }
        NativeKind::Keyed(keys) => {
            let mut indices = HashSet::default();
            let mut default = false;
            for (position, key) in keys.into_iter().enumerate() {
                match key {
                    Key::Index(index) => {
                        if !(low..=high).contains(&index) {
                            return Err(unsupported("assignment pattern index outside the target"));
                        }
                        indices.insert(index);
                    }
                    Key::Default => default = true,
                    // A type key that matches the element type covers the
                    // elements no index key sets (10.9.1), as a default does
                    // for this coverage estimate; a nonmatching type key
                    // sets no element.
                    Key::Type(id) => {
                        if integer {
                            return Err(unsupported("type key in an integer assignment pattern"));
                        }
                        let ty = expression_types::cast_type(
                            tree,
                            session,
                            id,
                            tree.declarations(),
                            dims,
                        )
                        .ok_or_else(|| unsupported("assignment pattern type key"))?;
                        if semantic_types::of_shape(
                            &mut session.types,
                            &tree.functions,
                            &element,
                            &dims.const_env,
                        )
                        .is_some_and(|element| session.types.matches(element, ty))
                        {
                            default = true;
                        }
                    }
                    Key::Member(_) | Key::Name { .. } => {
                        // This receiver is an array. A forward timing constant has
                        // no integer value yet, but its key still names an index.
                        if let ExprKind::Pattern { items, .. } =
                            &tree.declarations().expression(root).kind
                            && let Some(key) = items[position].key
                        {
                            validation::validate_pattern_index(key, tree, session, dims)?;
                        }
                        return Err(unsupported("member key in an array assignment pattern"));
                    }
                }
            }
            if !default && indices.len() != count {
                return Err(wrong());
            }
        }
    }
    Ok(plan
        .bindings
        .into_iter()
        .map(|value| (value, element.clone()))
        .collect())
}

/// Inspect only literal prefixes and shape roles. Huge value operands may be
/// proved irrelevant by logical short circuiting; huge shape operands may not.
pub(in crate::ast) fn literal_widths(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<ConstExpr>> {
    literal_widths_in(root, tree, session, |_| dims)
}

// A shape proof needs the visible declarations only when a width is
// oversized or a replication can expand an operand.
pub(super) fn literal_widths_in<'a>(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: impl FnOnce(&mut Session) -> &'a PackedDimensions,
) -> Converted<Option<ConstExpr>> {
    let native = tree.declarations();
    let mut jobs = vec![(root, true, false)];
    let mut oversized = None;
    let mut replication = false;
    let mut visited = Vec::new();
    while let Some((id, evaluated, shape)) = jobs.pop() {
        visited.push(id);
        let add = |jobs: &mut Vec<_>, id| jobs.push((id, evaluated, shape));
        match &native.expression(id).kind {
            ExprKind::ArrayMethodWith {
                expression,
                predicate,
            } if array_reductions::is_reduction(id, native) => {
                add(&mut jobs, *expression);
                add(&mut jobs, *predicate);
            }
            ExprKind::ArrayMethodWith { .. }
            | ExprKind::RandomizeWith { .. }
            | ExprKind::ConstraintForeach { .. }
            | ExprKind::SoftConstraint { .. }
            | ExprKind::DisableSoft { .. }
            | ExprKind::SolveBefore { .. } => {
                return Err(unsupported("array method with expression"));
            }
            ExprKind::Literal(text) if evaluated => {
                if let Some((prefix, _)) = text.split_once('\'')
                    && !prefix.is_empty()
                    && prefix.chars().all(|c| c.is_ascii_digit() || c == '_')
                {
                    let width = prefix
                        .replace('_', "")
                        .parse::<usize>()
                        .map_err(|_| unsupported("parameter literal width"))?;
                    if width > constant_folding::MAX_CONSTANT_VALUE_BITS {
                        if shape {
                            validate_parameter_materialization_width(Some(width))?;
                        }
                        oversized.get_or_insert(width);
                    }
                }
            }
            ExprKind::Group(inner)
            | ExprKind::Unary {
                expression: inner, ..
            }
            | ExprKind::Member {
                expression: inner, ..
            } => add(&mut jobs, *inner),
            ExprKind::Binary { left, right, .. } | ExprKind::Assignment { left, right, .. } => {
                add(&mut jobs, *left);
                add(&mut jobs, *right);
            }
            ExprKind::Conditional {
                condition,
                then_expression,
                else_expression,
            } => {
                for id in [condition, then_expression, else_expression] {
                    add(&mut jobs, *id);
                }
            }
            ExprKind::Call {
                expression,
                arguments,
            }
            | ExprKind::Parameterized {
                expression,
                arguments,
            } => {
                let query = expression_binding::native_name(tree, *expression, native)
                    .and_then(|name| SystemFunction::from_name(&name))
                    .is_some_and(SystemFunction::has_unevaluated_operand);
                for (index, arg) in arguments.iter().enumerate() {
                    if let Some(value) = arg.value {
                        if query && index == 0 {
                            jobs.push((value, false, false));
                        } else if query {
                            jobs.push((value, true, true));
                        } else {
                            add(&mut jobs, value);
                        }
                    }
                }
            }
            ExprKind::Cast { target, expression } => {
                jobs.push((*target, true, true));
                add(&mut jobs, *expression);
            }
            ExprKind::Select {
                expression,
                dimension,
            }
            | ExprKind::StreamSelect {
                expression,
                dimension,
            } => {
                add(&mut jobs, *expression);
                let mut children = Vec::new();
                dimension_jobs(&dimension.kind, &mut children, false);
                jobs.extend(children.into_iter().map(|(id, _, _)| (id, true, true)));
            }
            ExprKind::Replication { count, expressions } => {
                replication |= evaluated && !shape;
                jobs.push((*count, true, true));
                for value in expressions {
                    add(&mut jobs, *value);
                }
            }
            ExprKind::Concatenation(values) => {
                for value in values {
                    add(&mut jobs, *value);
                }
            }
            ExprKind::Streaming {
                slice, expressions, ..
            } => {
                if let Some(slice) = slice {
                    jobs.push((*slice, true, true));
                }
                for value in expressions {
                    add(&mut jobs, *value);
                }
            }
            ExprKind::Pattern { target, items } => {
                if let Some(target) = target {
                    jobs.push((*target, true, true));
                }
                for item in items {
                    if let Some(key) = item.key {
                        jobs.push((key, true, true));
                    }
                    add(&mut jobs, item.value);
                }
            }
            ExprKind::Type(id) => {
                for (id, type_shape) in type_expressions(*id, native) {
                    jobs.push(if type_shape {
                        (id, true, true)
                    } else {
                        (id, evaluated, shape)
                    });
                }
            }
            ExprKind::Set(parts) => {
                for part in parts {
                    let mut children = Vec::new();
                    dimension_jobs(&part.kind, &mut children, false);
                    jobs.extend(children.into_iter().map(|(id, _, _)| (id, true, true)));
                }
            }
            ExprKind::MinTypMax {
                minimum,
                typical,
                maximum,
            } => {
                for id in [minimum, typical, maximum] {
                    add(&mut jobs, *id);
                }
            }
            ExprKind::Tagged {
                value: Some(value), ..
            } => add(&mut jobs, *value),
            _ => {}
        }
    }
    if oversized.is_none() && !replication {
        return Ok(None);
    }
    let dims = context(session);
    let proof = proof(root, tree, session, dims)?;
    if let Some(proof) = expr_to_const(session, proof)
        && let Some(ty) = infer_const_expr_type_inner(
            &proof,
            &|name| dimensions::parameter_type_from_const_env(&dims.const_env, name),
            Some(&|name| tree.functions.return_type(name, &dims.const_env)),
            true,
        )
        && ty.width <= constant_folding::MAX_CONSTANT_VALUE_BITS
        && let Some(value) = eval_ast_const_expr(&tree.functions, &proof, &dims.const_env)
    {
        for id in visited {
            match &native.expression(id).kind {
                ExprKind::Call {
                    expression,
                    arguments,
                } => {
                    if let Some(name) = expression_binding::native_name(tree, *expression, native)
                        && name.starts_with('$')
                    {
                        let args = arguments
                            .iter()
                            .map(|arg| {
                                if arg.value.is_some() {
                                    system_functions::Arg::Given
                                } else {
                                    system_functions::Arg::Omitted
                                }
                            })
                            .collect::<Vec<_>>();
                        system_functions::check_call(
                            &name,
                            arguments
                                .iter()
                                .all(|arg| arg.name.is_none())
                                .then_some(args.as_slice()),
                            system_functions::CallSite::Expression,
                        )?;
                    }
                }
                ExprKind::Cast { target, expression } => {
                    expression_binding::cast_target_native(
                        *target,
                        *expression,
                        native,
                        tree,
                        session,
                        dims,
                    )?;
                }
                _ => {}
            }
        }
        return Ok(Some(ConstExpr::Literal(format_typed_parameter_literal(
            value, ty.width, ty.signed,
        ))));
    }
    validate_parameter_materialization_width(oversized)?;
    Ok(None)
}

fn proof(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Expr> {
    enum Job {
        Enter(ExprId),
        Unary(String),
        Binary(String),
    }
    let native = tree.declarations();
    let mut jobs = vec![Job::Enter(root)];
    let mut values = Vec::new();
    let unknown = || Expr::Ident("\0unmaterialized-parameter-operand".into());
    while let Some(job) = jobs.pop() {
        match job {
            Job::Enter(id) => match &native.expression(id).kind {
                ExprKind::Literal(text) => values.push(
                    if typecheck::integral_literal_type_metadata(text).is_some_and(|(width, _)| {
                        width <= constant_folding::MAX_CONSTANT_VALUE_BITS
                    }) {
                        Expr::Literal(text.clone())
                    } else {
                        unknown()
                    },
                ),
                ExprKind::Group(inner) => jobs.push(Job::Enter(*inner)),
                ExprKind::Name(_) | ExprKind::Member { .. }
                    if expression_binding::native_name(tree, id, native).is_some() =>
                {
                    let name = expression_binding::native_name(tree, id, native).unwrap();
                    values.push(
                        dims.parameter_values
                            .get(&name)
                            .filter(|value| {
                                expr_static_width(tree, value, dims).is_some_and(|width| {
                                    width <= constant_folding::MAX_CONSTANT_VALUE_BITS
                                })
                            })
                            .cloned()
                            .unwrap_or(Expr::Ident(name)),
                    );
                }
                ExprKind::Unary {
                    operator,
                    expression,
                    postfix: false,
                } => {
                    jobs.push(Job::Unary(operator.clone()));
                    jobs.push(Job::Enter(*expression));
                }
                ExprKind::Binary {
                    operator,
                    left,
                    right,
                } => {
                    jobs.push(Job::Binary(operator.clone()));
                    jobs.push(Job::Enter(*right));
                    jobs.push(Job::Enter(*left));
                }
                ExprKind::Select { .. } => {
                    let mut base = id;
                    while let ExprKind::Select { expression, .. } = native.expression(base).kind {
                        base = expression;
                    }
                    let safe =
                        expression_binding::native_name(tree, base, native).is_some_and(|name| {
                            dims.parameter_values
                                .get(&name)
                                .and_then(|value| expr_static_width(tree, value, dims))
                                .is_some_and(|width| {
                                    width <= constant_folding::MAX_CONSTANT_VALUE_BITS
                                })
                        });
                    values.push(if safe {
                        let mut context = dims.clone();
                        context.constant_indexed_base = true;
                        expression_binding::bind(id, tree, session, &context)
                            .ok()
                            .and_then(|value| {
                                selects::indexed_expression_value(tree, session, value, &context)
                            })
                            .map(const_expr_to_expr)
                            .unwrap_or_else(unknown)
                    } else {
                        unknown()
                    });
                }
                _ => values.push(unknown()),
            },
            Job::Unary(operator) => {
                let value = values
                    .pop()
                    .ok_or_else(|| unsupported("native bounded proof stack"))?;
                values.push(
                    constants::unary_expr_from_text(&operator, value).unwrap_or_else(unknown),
                );
            }
            Job::Binary(operator) => {
                let right = values
                    .pop()
                    .ok_or_else(|| unsupported("native bounded proof stack"))?;
                let left = values
                    .pop()
                    .ok_or_else(|| unsupported("native bounded proof stack"))?;
                values.push(
                    if let Some(op) = constants::binary_op_from_text(&operator) {
                        Expr::Binary {
                            left: Box::new(left),
                            op,
                            right: Box::new(right),
                        }
                    } else {
                        unknown()
                    },
                );
            }
        }
    }
    values
        .pop()
        .ok_or_else(|| unsupported("native bounded proof result"))
}

/// Native declaration ownership supplies every default, including captured
/// class headers. No original-node pairing, offset index, or name lookup.
pub(in crate::ast) fn validate_scope(
    owner: Option<celox_sv_syntax::BodyItemId>,
    is_module: bool,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<()> {
    use celox_sv_syntax::{BodyItemKind, LocalDeclaration, ParameterKind, StatementKind};
    let native = tree.declarations();
    let mut values = Vec::<(celox_sv_syntax::Parameter, SyntaxTree, bool)>::new();
    if owner.is_none()
        && !matches!(
            tree.scope_handle(),
            crate::source_tree::ScopeHandle::Compilation
        )
    {
        for parameter in tree.root_unit()?.parameters.iter().flatten() {
            values.push((parameter.clone(), tree.syntax_tree.clone(), true));
        }
    }
    let mut bodies = owner
        .map_or_else(|| tree.body_membership(), |id| Ok(vec![id]))?
        .into_iter()
        .rev()
        .map(|id| (id, tree.syntax_tree.clone(), true))
        .collect::<Vec<_>>();
    let mut statements = Vec::new();
    let mut seen = HashSet::default();
    while let Some((id, scope, prefix)) = bodies.pop() {
        if !seen.insert(id) {
            return Err(AnalyzerError::Parse(
                "duplicate native parameter validation owner".into(),
            ));
        }
        match &native.body_item(id).kind {
            BodyItemKind::Parameter(id) => {
                for parameter in &native.parameter_declaration(*id).parameters {
                    values.push((parameter.clone(), scope.clone(), prefix));
                }
            }
            BodyItemKind::Region(items) => {
                bodies.extend(items.iter().rev().map(|id| (*id, scope.clone(), prefix)))
            }
            BodyItemKind::Block { items, .. } | BodyItemKind::Unconverted { items, .. } => {
                bodies.extend(items.iter().rev().map(|id| (*id, scope.clone(), false)))
            }
            BodyItemKind::Conditional {
                then_body,
                otherwise,
                ..
            } if !is_module => {
                bodies.extend(otherwise.iter().map(|id| (*id, scope.clone(), false)));
                bodies.push((*then_body, scope, false));
            }
            BodyItemKind::Case { arms, .. } if !is_module => bodies.extend(
                arms.iter()
                    .rev()
                    .map(|arm| (arm.body, scope.clone(), false)),
            ),
            BodyItemKind::Loop { body, .. } if !is_module => bodies.push((*body, scope, false)),
            BodyItemKind::Procedure(id) => statements.extend(
                native
                    .procedure(*id)
                    .authored_statements
                    .iter()
                    .rev()
                    .map(|id| (*id, scope.clone())),
            ),
            BodyItemKind::Subroutine(id) => statements.extend(
                native
                    .subroutine(*id)
                    .authored_statements
                    .iter()
                    .rev()
                    .map(|id| (*id, scope.clone())),
            ),
            BodyItemKind::Unit(id) => {
                let scope = scope.scoped(crate::source_tree::ScopeHandle::Unit(*id))?;
                let unit = native.unit(*id);
                for parameter in unit.parameters.iter().flatten() {
                    values.push((parameter.clone(), scope.clone(), false));
                }
                bodies.extend(
                    unit.items
                        .iter()
                        .rev()
                        .map(|id| (*id, scope.clone(), false)),
                );
            }
            _ => {}
        }
    }
    let mut seen = HashSet::default();
    while let Some((id, scope)) = statements.pop() {
        if !seen.insert(id) {
            continue;
        }
        let kind = &native.statement(id).kind;
        if let StatementKind::Declaration(LocalDeclaration::Parameters(id)) = kind {
            for parameter in &native.parameter_declaration(*id).parameters {
                values.push((parameter.clone(), scope.clone(), false));
            }
        }
        statements.extend(kind.children().map(|id| (id, scope.clone())));
    }
    // This also runs for each statement scope. Avoid rescanning all module
    // variables in every scope that has no parameters to check.
    if values.is_empty() {
        return Ok(());
    }
    values.sort_by_key(|(parameter, _, _)| parameter.tokens.start);
    let prefix = values
        .iter()
        .filter(|(_, _, prefix)| *prefix)
        .map(|(parameter, _, _)| parameter)
        .collect::<Vec<_>>();
    reject_circular_parameters(&prefix, tree)?;
    let variables = super::super::validation::element_variables(tree);
    let mut declared = None;
    for (parameter, scope, is_prefix) in &values {
        // A parameter of the design element takes a constant value, which
        // reads no variable or net (IEEE 1800-2023 6.20.2, 11.2.1).
        if *is_prefix
            && let ParameterKind::Value {
                default: Some(root),
                ..
            } = parameter.kind
            && let Some(name) = super::super::validation::variable_read(
                root,
                native,
                tree.spans(),
                dimensions,
                &variables,
            )
        {
            return Err(AnalyzerError::NonConstantExpression {
                construct: format!(
                    "the value of parameter `{}`",
                    instances::normalize_identifier(&parameter.name.spelling)
                ),
                name,
            });
        }
        if *is_prefix {
            validate_default_arguments(parameter, tree, dimensions, &variables)?;
        }
        let scoped_context = tree.child(scope, &tree.parameter_overrides);
        let scope = &scoped_context;
        let ParameterKind::Value {
            default: Some(root),
            ..
        } = parameter.kind
        else {
            continue;
        };
        let mut unavailable = HashSet::default();
        unavailable.insert(instances::normalize_identifier(&parameter.name.spelling));
        if *is_prefix {
            unavailable.extend(
                prefix
                    .iter()
                    .filter(|other| other.tokens.start >= parameter.tokens.start)
                    .map(|other| instances::normalize_identifier(&other.name.spelling)),
            );
        }
        // Folding may discard a conditional branch or a short-circuit
        // operand. Every value reference in a plain initializer still has
        // to resolve (6.20.2, 26.3). Queries, calls and scoped names need
        // their own binding rules. A declared parameter can be symbolic.
        let may_skip = validate_operators(tree, root, native)?;
        if may_skip
            && *is_prefix
            && owner.is_none()
            && let Some(names) = super::initializer_names(root, native)
        {
            for name in names {
                if expressions::declared_value(tree, &name, dimensions)
                    || dimensions
                        .const_env
                        .contains_key(&unbounded_parameter_marker(&name))
                {
                    continue;
                }
                if declared.is_none() {
                    declared = Some(imports::scope_names(tree)?);
                }
                if !declared.as_ref().is_some_and(|names| names.contains(&name)) {
                    return Err(AnalyzerError::UndeclaredIdentifier {
                        name,
                        context: format!("initializer of parameter `{}`", parameter.name.value()),
                    });
                }
            }
        }
        if super::super::validation::Facts::specparam_default(tree, native.expression(root).tokens)
        {
            super::validate_timing_value(root, scope, session, dimensions, &unavailable)?;
        } else if literal_widths(root, scope, session, dimensions)?.is_some() {
            validate(root, scope, session, dimensions, &unavailable, true)?;
        } else if !matches!(
            native
                .expression(expression_binding::ungroup(root, native))
                .kind,
            ExprKind::Pattern { .. }
        ) && needs_selected(tree, root, native)
            && !(*is_prefix
                && array_parameters::uses_signal_representation(
                    parameter,
                    scope,
                    session,
                    &dimensions.const_env,
                    &dimensions.type_aliases,
                )?)
        {
            // Fold singular values here. The array parameter binder
            // evaluates an aggregate with its declared element type and
            // ranges, including casts and patterns (6.20.2, 10.9).
            let context = dimensions::query_context_for_operand(root, scope, session, dimensions)?;
            selects::selected_parameter_initializer(root, scope, session, &context, None)?;
        }
        // The value of a parameter without unpacked dimensions is no
        // unpacked array concatenation; a concatenation takes integral
        // operands (11.3, Table 11-1).
        if *is_prefix
            && let ParameterKind::Value {
                default: Some(root),
                dimensions: unpacked,
                ..
            } = &parameter.kind
            && unpacked.is_empty()
            && real_concatenation(*root, tree)
        {
            return Err(AnalyzerError::IllegalOperand {
                operator: "{}".into(),
                operand: "real",
            });
        }
    }
    Ok(())
}

/// The token ranges of the operands of `expressions` that are not
/// evaluated: the first argument of a data query or `$typename` (20.6.1).
fn unevaluated_operands(
    expressions: &[ExprId],
    tree: &AnalysisContext<'_>,
) -> Vec<celox_sv_syntax::TokenRange> {
    let native = tree.declarations();
    expressions
        .iter()
        .filter_map(|id| {
            let ExprKind::Call {
                expression,
                arguments,
            } = &native.expression(*id).kind
            else {
                return None;
            };
            let name = expression_binding::callable_name(tree, *expression, native)?;
            SystemFunction::from_name(&name)
                .filter(|function| function.has_unevaluated_operand())?;
            Some(native.expression(arguments.first()?.value?).tokens)
        })
        .collect()
}

fn within(ranges: &[celox_sv_syntax::TokenRange], tokens: celox_sv_syntax::TokenRange) -> bool {
    ranges
        .iter()
        .any(|range| range.start <= tokens.start && tokens.end <= range.end)
}

/// Validate omitted actuals in the function's declaring scope, including
/// calls in alternatives of a min:typ:max initializer (13.4.3).
pub(super) fn validate_default_arguments(
    parameter: &celox_sv_syntax::Parameter,
    tree: &AnalysisContext<'_>,
    dimensions: &PackedDimensions,
    variables: &HashMap<String, bool>,
) -> Converted<()> {
    if let Some(root) = super::ownership::default(parameter) {
        validate_initializer_arguments(parameter, root, tree, dimensions, variables)?;
    }
    Ok(())
}

pub(super) fn validate_initializer_arguments(
    parameter: &celox_sv_syntax::Parameter,
    root: ExprId,
    tree: &AnalysisContext<'_>,
    dimensions: &PackedDimensions,
    variables: &HashMap<String, bool>,
) -> Converted<()> {
    if let Some((construct, name)) = default_argument_read(root, tree, dimensions, variables) {
        return Err(AnalyzerError::NonConstantExpression {
            construct: format!(
                "{construct}, which the value of parameter `{}` calls,",
                parameter.name.value()
            ),
            name,
        });
    }
    Ok(())
}

/// A variable or net that the default of an argument reads, of a call in
/// native expression `root` of a function of the design element that omits
/// that argument: the call is no constant function call, whose defaults are
/// constant expressions (IEEE 1800-2023 13.4.3).
fn default_argument_read(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    dimensions: &PackedDimensions,
    variables: &HashMap<String, bool>,
) -> Option<(String, String)> {
    let native = tree.declarations();
    let unit = tree.root_unit().ok()?;
    let tokens = native.expression(root).tokens;
    let expressions = tree.spans().expressions.within(&[tokens]);
    // A call in an operand that is not evaluated is not made.
    let unevaluated = unevaluated_operands(&expressions, tree);
    for id in expressions {
        let ExprKind::Call {
            expression,
            arguments,
        } = &native.expression(id).kind
        else {
            continue;
        };
        if within(&unevaluated, native.expression(id).tokens) {
            continue;
        }
        let Some(name) = expression_binding::callable_name(tree, *expression, native) else {
            continue;
        };
        let Some(function) = unit
            .subroutines
            .iter()
            .map(|id| native.subroutine(*id))
            .find(|subroutine| {
                subroutine.kind == celox_sv_syntax::SubroutineKind::Function
                    && subroutine.scope.is_empty()
                    && instances::normalize_identifier(&subroutine.name.spelling) == name
            })
        else {
            continue;
        };
        for (position, port) in function.ports.iter().flatten().enumerate() {
            let (Some(default), Some(formal)) = (port.default, port.name.as_ref()) else {
                continue;
            };
            let formal = instances::normalize_identifier(&formal.spelling);
            let given = arguments.iter().enumerate().any(|(index, argument)| {
                argument.value.is_some()
                    && match &argument.name {
                        Some(named) => instances::normalize_identifier(&named.spelling) == formal,
                        None => index == position,
                    }
            });
            if given {
                continue;
            }
            if let Some(read) = super::super::validation::variable_read(
                default,
                native,
                tree.spans(),
                dimensions,
                variables,
            ) {
                return Some((
                    format!("the default of argument `{formal}` of function `{name}`"),
                    read,
                ));
            }
        }
    }
    None
}

/// Reject a parameter of the design element whose value depends on itself,
/// directly or through other parameters of the element: no constant value
/// satisfies it (IEEE 1800-2023 6.20.2).
fn reject_circular_parameters(
    parameters: &[&celox_sv_syntax::Parameter],
    tree: &AnalysisContext<'_>,
) -> Converted<()> {
    let native = tree.declarations();
    let spans = tree.spans();
    use celox_sv_syntax::ParameterKind;
    let names = parameters
        .iter()
        .map(|parameter| instances::normalize_identifier(&parameter.name.spelling))
        .collect::<Vec<_>>();
    // The parameters each value reads.
    let reads = parameters
        .iter()
        .map(|parameter| {
            let ParameterKind::Value {
                default: Some(root),
                ..
            } = parameter.kind
            else {
                return Vec::new();
            };
            let tokens = native.expression(root).tokens;
            let expressions = spans.expressions.within(&[tokens]);
            // The key of an assignment pattern item names a member or a
            // type, not a parameter, and the operand of a data query is not
            // evaluated.
            let mut keys = unevaluated_operands(&expressions, tree);
            keys.extend(
                expressions
                    .iter()
                    .filter_map(|id| match &native.expression(*id).kind {
                        ExprKind::Pattern { items, .. } => Some(items),
                        _ => None,
                    })
                    .flatten()
                    .filter_map(|item| item.key)
                    .map(|key| native.expression(key).tokens),
            );
            let mut read = expressions
                .into_iter()
                .filter_map(|id| {
                    let expression = native.expression(id);
                    match &expression.kind {
                        ExprKind::Name(name)
                            if !keys.iter().any(|key| {
                                key.start <= expression.tokens.start
                                    && expression.tokens.end <= key.end
                            }) =>
                        {
                            let name = instances::normalize_identifier(&name.spelling);
                            names.iter().position(|other| *other == name)
                        }
                        _ => None,
                    }
                })
                .collect::<Vec<_>>();
            read.sort_unstable();
            read.dedup();
            read
        })
        .collect::<Vec<_>>();
    // Depth-first search for a cycle: 1 while on the path, 2 when done.
    let mut state = vec![0u8; parameters.len()];
    for start in 0..parameters.len() {
        if state[start] != 0 {
            continue;
        }
        let mut path = vec![(start, 0usize)];
        state[start] = 1;
        while let Some((node, next)) = path.last_mut() {
            let node = *node;
            let Some(&target) = reads[node].get(*next) else {
                state[node] = 2;
                path.pop();
                continue;
            };
            *next += 1;
            match state[target] {
                0 => {
                    state[target] = 1;
                    path.push((target, 0));
                }
                1 => {
                    return Err(AnalyzerError::CircularParameter {
                        name: names[target].clone(),
                    });
                }
                _ => {}
            }
        }
    }
    Ok(())
}

pub(in crate::ast) fn needs_selected(
    tree: &AnalysisContext<'_>,
    root: ExprId,
    native: &celox_sv_syntax::Declarations,
) -> bool {
    let mut jobs = vec![root];
    while let Some(id) = jobs.pop() {
        // Data query operands contribute shape, not constant values. Their
        // operators are validated by the query binder in its type context.
        if let ExprKind::Call { expression, .. } = native.expression(id).kind
            && expression_binding::native_name(tree, expression, native)
                .and_then(|name| SystemFunction::from_name(&name))
                .is_some_and(SystemFunction::has_unevaluated_operand)
        {
            continue;
        }
        match &native.expression(id).kind {
            ExprKind::Cast { .. } => return true,
            // A reduction uses its operand's self-determined width and all its
            // four-state bits, even when the surrounding parameter is wider.
            ExprKind::Unary { operator, .. }
                if matches!(
                    operator.as_str(),
                    "&" | "|" | "^" | "~&" | "~|" | "~^" | "^~"
                ) =>
            {
                return true;
            }
            // The complement of a name has the width of what the name
            // denotes, which only the typed evaluation knows.
            ExprKind::Unary {
                operator,
                expression,
                ..
            } if operator == "~"
                && expression_binding::native_name(tree, *expression, native).is_some() =>
            {
                return true;
            }
            ExprKind::Select {
                expression,
                dimension,
            } if !matches!(dimension.kind, DimensionKind::Index(_))
                || matches!(
                    native
                        .expression(expression_binding::ungroup(*expression, native))
                        .kind,
                    ExprKind::Select { .. }
                ) =>
            {
                return true;
            }
            // The items of an assignment pattern take their types from the
            // pattern's target, whose binding evaluates them.
            ExprKind::Pattern { .. } => {}
            _ => jobs.extend(children(id, native)),
        }
    }
    false
}

/// Return whether folding can discard a conditional operand.
fn validate_operators(
    tree: &AnalysisContext<'_>,
    root: ExprId,
    native: &celox_sv_syntax::Declarations,
) -> Converted<bool> {
    let mut may_skip = false;
    let mut jobs = vec![root];
    while let Some(id) = jobs.pop() {
        // Data query operands contribute shape, not constant values. Their
        // operators are validated by the query binder in its type context.
        if let ExprKind::Call { expression, .. } = native.expression(id).kind
            && expression_binding::native_name(tree, expression, native)
                .and_then(|name| SystemFunction::from_name(&name))
                .is_some_and(SystemFunction::has_unevaluated_operand)
        {
            continue;
        }
        if matches!(&native.expression(id).kind,
            ExprKind::Concatenation(parts) | ExprKind::Replication { expressions: parts, .. } if parts.is_empty())
        {
            return Err(unsupported("empty parameter concatenation"));
        }
        may_skip |= match &native.expression(id).kind {
            ExprKind::Conditional { .. } => true,
            ExprKind::Binary { operator, .. } => matches!(operator.as_str(), "&&" | "||" | "->"),
            _ => false,
        };
        jobs.extend(children(id, native));
    }
    Ok(may_skip)
}

pub(in crate::ast) fn children(
    root: ExprId,
    native: &celox_sv_syntax::Declarations,
) -> Vec<ExprId> {
    let mut children = Vec::new();
    match &native.expression(root).kind {
        ExprKind::Group(inner)
        | ExprKind::Unary {
            expression: inner, ..
        }
        | ExprKind::Member {
            expression: inner, ..
        } => children.push(*inner),
        ExprKind::Binary { left, right, .. }
        | ExprKind::Assignment { left, right, .. }
        | ExprKind::Cast {
            target: left,
            expression: right,
        } => children.extend([*left, *right]),
        ExprKind::Conditional {
            condition,
            then_expression,
            else_expression,
        } => children.extend([*condition, *then_expression, *else_expression]),
        ExprKind::RandomizeWith {
            expression,
            constraints,
            ..
        } => {
            children.push(*expression);
            children.extend(constraints.iter().flatten());
        }
        ExprKind::ArrayMethodWith {
            expression,
            predicate,
        } => {
            children.extend([*expression, *predicate]);
        }
        ExprKind::ConstraintForeach { array, body, .. } => children.extend([*array, *body]),
        ExprKind::SoftConstraint { expression } => children.push(*expression),
        ExprKind::DisableSoft {
            variable,
            condition,
        } => {
            children.push(*variable);
            children.extend(*condition);
        }
        ExprKind::SolveBefore { before, after } => children.extend(before.iter().chain(after)),
        ExprKind::Call {
            expression,
            arguments,
        }
        | ExprKind::Parameterized {
            expression,
            arguments,
        } => {
            children.push(*expression);
            children.extend(arguments.iter().filter_map(|arg| arg.value));
        }
        ExprKind::Select {
            expression,
            dimension,
        }
        | ExprKind::StreamSelect {
            expression,
            dimension,
        } => {
            children.push(*expression);
            let mut jobs = Vec::new();
            dimension_jobs(&dimension.kind, &mut jobs, false);
            children.extend(jobs.into_iter().map(|(id, _, _)| id));
        }
        ExprKind::Concatenation(parts) => children.extend(parts),
        ExprKind::Streaming {
            slice, expressions, ..
        } => {
            children.extend(slice);
            children.extend(expressions);
        }
        ExprKind::Replication { count, expressions } => {
            children.push(*count);
            children.extend(expressions);
        }
        ExprKind::Pattern { target, items } => {
            children.extend(target);
            for item in items {
                children.extend(item.key);
                children.push(item.value);
            }
        }
        ExprKind::Set(parts) => {
            for part in parts {
                let mut jobs = Vec::new();
                dimension_jobs(&part.kind, &mut jobs, false);
                children.extend(jobs.into_iter().map(|(id, _, _)| id));
            }
        }
        ExprKind::MinTypMax {
            minimum,
            typical,
            maximum,
        } => children.extend([*minimum, *typical, *maximum]),
        ExprKind::Tagged { value, .. } => children.extend(value),
        ExprKind::Type(id) => {
            children.extend(type_expressions(*id, native).into_iter().map(|(id, _)| id))
        }
        _ => {}
    }
    children
}

/// The operands of the type operators (`type(expression)`, 6.23) in type
/// `root` and the types it is made of.
pub(in crate::ast) fn type_operator_operands(
    root: celox_sv_syntax::TypeId,
    native: &celox_sv_syntax::Declarations,
) -> Vec<ExprId> {
    use celox_sv_syntax::DataTypeKind;
    let mut types = vec![root];
    let mut operands = Vec::new();
    while let Some(id) = types.pop() {
        match &native.data_type(id).kind {
            DataTypeKind::TypeOf(operand) => operands.push(*operand),
            DataTypeKind::Struct { fields, .. } => {
                types.extend(fields.iter().map(|field| field.data_type))
            }
            DataTypeKind::Enum { base, .. } => types.extend(base),
            _ => {}
        }
    }
    operands
}

fn type_expressions(
    root: celox_sv_syntax::TypeId,
    native: &celox_sv_syntax::Declarations,
) -> Vec<(ExprId, bool)> {
    use celox_sv_syntax::DataTypeKind;
    let mut types = vec![root];
    let mut result = Vec::new();
    let dimensions = |dimensions: &[celox_sv_syntax::Dimension], result: &mut Vec<_>| {
        for dimension in dimensions {
            let mut jobs = Vec::new();
            dimension_jobs(&dimension.kind, &mut jobs, false);
            result.extend(jobs.into_iter().map(|(id, _, _)| (id, true)));
        }
    };
    while let Some(id) = types.pop() {
        let data = native.data_type(id);
        dimensions(&data.packed_dimensions, &mut result);
        match &data.kind {
            DataTypeKind::TypeOf(id) => result.push((*id, false)),
            DataTypeKind::Struct { fields, .. } => {
                for field in fields {
                    types.push(field.data_type);
                    dimensions(&field.dimensions, &mut result);
                    result.extend(field.default.map(|id| (id, false)));
                }
            }
            DataTypeKind::Enum { base, items } => {
                types.extend(base);
                for item in items {
                    dimensions(&item.dimensions, &mut result);
                    result.extend(item.value.map(|id| (id, false)));
                }
            }
            DataTypeKind::Named(path) => {
                for part in path {
                    result.extend(
                        part.arguments
                            .iter()
                            .flatten()
                            .filter_map(|arg| arg.value.map(|id| (id, false))),
                    );
                }
            }
            DataTypeKind::VirtualInterface { arguments, .. } => result.extend(
                arguments
                    .iter()
                    .flatten()
                    .filter_map(|arg| arg.value.map(|id| (id, false))),
            ),
            _ => {}
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(source: &str) -> SyntaxTree {
        crate::source_tree::parse_scope_fixture(source, Path::new("native-skipped.sv")).unwrap()
    }
    #[test]
    fn ordinary_parameter_initializers_resolve_unselected_names() {
        for value in ["Y ? A : missing", "!Y ? missing : A", "Y || missing"] {
            let source =
                format!("module M; parameter Y = 1, A = 0; parameter X = {value}; endmodule");
            let error = crate::analyze_source(&source, Path::new("unselected.sv")).unwrap_err();
            assert!(
                matches!(error.source_error(), AnalyzerError::UndeclaredIdentifier { name, .. } if name == "missing"),
                "{value}: {error}"
            );
        }
        crate::analyze_source(
            "package p; parameter A = 1; endpackage
             module M; import p::*; parameter Y = 1; parameter X = Y ? 0 : A; endmodule",
            Path::new("imported.sv"),
        )
        .unwrap();
    }

    #[test]
    fn skipped_streaming_with_validates_ranges_without_lowering_arrays() {
        let session = &mut Session::default();
        for (range, valid) in [
            ("0", true),
            ("0:1", true),
            ("0 +: 2", true),
            ("1 -: 2", true),
            ("-1 +: 4", true),
            ("0 +: (2 - 2)", false),
            ("0 -: -1", false),
            ("0 +: 1'bx", false),
            ("0 -: 1'bz", false),
            ("missing", false),
            ("0:missing", false),
            ("missing:0", false),
            ("1.5", false),
            ("170141183460469231731687303715884105727 +: 2", false),
        ] {
            let source = format!(
                "module M(input logic[7:0]data[0:1]);initial $display({{<<1{{data with[{range}]}}}});endmodule"
            );
            let tree = parse(&source);
            let tree = AnalysisContext::unspecialized(&tree);
            let root = tree
                .declarations()
                .expression_nodes()
                .find_map(|(id, node)| {
                    matches!(node.kind, ExprKind::StreamSelect { .. }).then_some(id)
                })
                .unwrap();
            let result = validate(
                root,
                &tree,
                session,
                &PackedDimensions::default(),
                &HashSet::default(),
                false,
            );
            assert_eq!(result.is_ok(), valid, "{range}: {result:?}");
        }
    }
    #[test]
    fn skipped_patterns_validate_billion_element_targets_without_expanding_them() {
        let session = &mut Session::default();
        for (items, valid) in [
            ("default:0", true),
            ("logic[7:0]:0", true),
            ("int:0", false),
            ("0:1, int:0", false),
            ("0:1, default:0", true),
            ("1000000000:1, default:0", false),
            ("1,2", false),
        ] {
            let tree = parse(&format!(
                "module M;typedef logic[7:0] T[0:999999999];localparam N=0&&T'{{{items}}};endmodule"
            ));
            let tree = AnalysisContext::unspecialized(&tree);
            let root = tree
                .declarations()
                .expression_nodes()
                .find_map(|(id, node)| matches!(node.kind, ExprKind::Pattern { .. }).then_some(id))
                .unwrap();
            let result = validate(
                root,
                &tree,
                session,
                &PackedDimensions::default(),
                &HashSet::default(),
                false,
            );
            assert_eq!(result.is_ok(), valid, "{items}: {result:?}");
        }
        // A packed integer target takes no type key at all (10.9), as in
        // the pattern binder, even one naming its bit type.
        for (items, valid) in [("default:0", true), ("bit:0", false)] {
            let tree = parse(&format!(
                "module M;typedef bit[999999999:0] word_t;localparam N=0&&word_t'{{{items}}};endmodule"
            ));
            let tree = AnalysisContext::unspecialized(&tree);
            let root = tree
                .declarations()
                .expression_nodes()
                .find_map(|(id, node)| matches!(node.kind, ExprKind::Pattern { .. }).then_some(id))
                .unwrap();
            let result = validate(
                root,
                &tree,
                session,
                &PackedDimensions::default(),
                &HashSet::default(),
                false,
            );
            assert_eq!(result.is_ok(), valid, "word_t {items}: {result:?}");
        }
    }
    #[test]
    fn native_bounded_proof_retains_precedence_without_parsing_huge_payloads() {
        let session = &mut Session::default();
        for (value, expected) in [
            ("0&&1000000000'd0", 0),
            ("1||1000000000'bx&&0", 1),
            ("(0&&1000000000'd0)||1", 1),
        ] {
            let tree = parse(&format!("module M;localparam N={value};endmodule"));
            let tree = AnalysisContext::unspecialized(&tree);
            let parameter = &tree.declarations().parameter_declarations[0].parameters[0];
            let root = ownership::default(parameter).unwrap();
            let value = literal_widths(root, &tree, session, &PackedDimensions::default())
                .unwrap()
                .unwrap();
            assert_eq!(
                eval_ast_const_expr(&tree.functions, &value, &ConstEnv::default()),
                Some(expected)
            );
        }
    }
    #[test]
    fn nested_query_type_ranges_keep_materialization_guards() {
        let session = &mut Session::default();
        let tree = parse(
            "module M;localparam N=0&&$bits(struct packed{logic[1000000000'd1:0]x;});endmodule",
        );
        let tree = AnalysisContext::unspecialized(&tree);
        let root = ownership::default(&tree.declarations().parameter_declarations[0].parameters[0])
            .unwrap();
        let error = literal_widths(root, &tree, session, &PackedDimensions::default()).unwrap_err();
        assert!(
            error.to_string().contains("constant materialization limit"),
            "{error}"
        );
    }
}
