//! Parameter environments, enum constants, and typed parameter substitution.

use super::*;
pub(super) use crate::typecheck::format_typed_parameter_literal;
mod declaration_types;
pub(super) mod ownership;
pub(super) mod skipped;

/// Presence also distinguishes a bounded value parameter from a variable or
/// enum constant; the payload is 1 for `$` and 0 for a bounded value.
pub(crate) fn unbounded_parameter_marker(name: &str) -> String {
    ["__parameter::unbounded::", name].concat()
}

/// IEEE 1800-2023 20.6.3 requires a value parameter. A parameter may not
/// have an environment entry yet during initial constant discovery.
pub(super) fn isunbounded_operand(
    tree: &AnalysisContext<'_>,
    operand: Option<celox_sv_syntax::ExprId>,
    native: &celox_sv_syntax::Declarations,
    env: &ConstEnv,
) -> Converted<Option<bool>> {
    if let Some(id) = operand {
        if let Some(name) = expression_binding::native_name(tree, id, native) {
            return Ok(env
                .get(&unbounded_parameter_marker(&name))
                .map(|&value| value == 1));
        }
        if isunbounded_literal(id, native) {
            return Ok(Some(false));
        }
    }
    Err(AnalyzerError::InvalidSystemTfCall {
        name: "$isunbounded".into(),
        detail: "argument must name a value parameter".into(),
    })
}

/// The recoverable extension to 20.6.3: a bounded integer literal, possibly signed.
pub(super) fn isunbounded_literal(
    id: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
) -> bool {
    use celox_sv_syntax::ExprKind;
    let mut id = expression_binding::ungroup(id, native);
    if let ExprKind::Unary {
        operator,
        expression,
        postfix: false,
    } = &native.expression(id).kind
        && matches!(operator.as_str(), "+" | "-")
    {
        id = expression_binding::ungroup(*expression, native);
    }
    matches!(&native.expression(id).kind, ExprKind::Literal(text)
        if !text.starts_with('"') && typecheck::integral_literal_type_metadata(text).is_some())
}

/// All constant/type projections of one binding. Include the old and new
/// packed bounds so scope exit can remove newly introduced dimension keys.
pub(super) fn binding_keys(name: &str, env: &ConstEnv, packed_count: usize) -> Vec<String> {
    let dimensions = parameter_dimensions_marker(name);
    let variable_dimensions = variable_dimensions_marker(name);
    let variable_count = env.get(&variable_dimensions);
    let count = env
        .get(&dimensions)
        .and_then(|count| usize::try_from(*count).ok())
        .unwrap_or(0)
        .max(packed_count);
    let mut keys = vec![
        name.to_string(),
        parameter_marker(name),
        local_parameter_marker(name),
        unbounded_parameter_marker(name),
        parameter_width_marker(name),
        parameter_signed_marker(name),
        dimensions::parameter_two_state_marker(name),
        parameter_rank_marker(name),
        dimensions,
        parameter_signed_element_marker(name),
        enum_marker(name),
        variable_bits_marker(name),
        variable_size_marker(name),
        variable_signed_marker(name),
        variable_dimensions,
        variable_unpacked_dimensions_marker(name),
    ];
    for index in 0..count {
        keys.push(parameter_dimension_marker(name, index, "left"));
        keys.push(parameter_dimension_marker(name, index, "right"));
    }
    if let Some(count) = variable_count {
        for index in 0..*count {
            if let Ok(index) = usize::try_from(index) {
                keys.push(dimensions::variable_dimension_marker(name, index, "left"));
                keys.push(dimensions::variable_dimension_marker(name, index, "right"));
            }
        }
    }
    keys.extend(member_keys(name, env));
    keys.extend(element_keys(name, env));
    keys
}

// Removing a missing key from a shared persistent map can still detach
// the path to it. A fresh declaration generally shadows no existing keys.
fn clear_binding(env: &mut ConstEnv, name: &str, packed_count: usize) {
    // In a small scope, rule out a shadow before allocating the whole
    // set of projection keys. Every key in `binding_keys` ends with the
    // binding name, even for a declaration with only a type or a mask.
    // A shared suffix only requires the usual exact lookups. Cap the
    // scan to keep the cost per declaration bounded in large packages.
    if env.is_empty() || (env.len() <= 96 && !env.keys().any(|key| key.ends_with(name))) {
        return;
    }
    for key in binding_keys(name, env, packed_count) {
        if env.contains_key(&key) {
            env.remove(&key);
        }
    }
}

/// Member paths do not have dense indices. For a prefix that shadows
/// multiple structures in a large scope, collect them with one traversal.
/// Keep each binding intact until its declaration is evaluated.
fn member_shadows<'a>(
    env: &ConstEnv,
    names: impl ExactSizeIterator<Item = &'a str>,
) -> HashMap<&'a str, Vec<String>> {
    if env.len() <= 96 || names.len() < 2 {
        return HashMap::default();
    }
    let mut shadows: HashMap<_, _> = names
        .filter(|name| env.contains_key(&parameter_members_marker(name)))
        .map(|name| (name, Vec::new()))
        .collect();
    if shadows.len() < 2 {
        return HashMap::default();
    }
    for key in env.keys() {
        if key.starts_with("__parameter::member::")
            && let Some((_, name)) = scope::split_marker(key)
            && let Some(paths) = shadows.get_mut(name)
        {
            paths.push(key.clone());
        }
    }
    shadows
}

fn clear_member_shadow(env: &mut ConstEnv, shadows: &mut HashMap<&str, Vec<String>>, name: &str) {
    if let Some(paths) = shadows.remove(name) {
        for key in paths {
            env.remove(&key);
        }
        env.remove(&parameter_members_marker(name));
    }
}

fn clear_bindings<'a>(
    env: &mut ConstEnv,
    names: impl ExactSizeIterator<Item = (&'a str, usize)> + Clone,
) {
    let mut shadows = member_shadows(env, names.clone().map(|(name, _)| name));
    for (name, depth) in names {
        clear_member_shadow(env, &mut shadows, name);
        clear_binding(env, name, depth);
    }
}

/// The keys of the element constants `env` holds for the unpacked array
/// parameter `name`.
pub(super) fn element_keys(name: &str, env: &ConstEnv) -> Vec<String> {
    let count = dimensions::parameter_elements_marker(name);
    let Some(elements) = env
        .get(&count)
        .and_then(|count| usize::try_from(*count).ok())
    else {
        return Vec::new();
    };
    let mut keys = vec![
        count,
        dimensions::parameter_element_marker(name, "left"),
        dimensions::parameter_element_marker(name, "right"),
        dimensions::parameter_element_marker(name, "type"),
    ];
    if let Some(width) = env
        .get(&dimensions::parameter_element_marker(name, "type"))
        .and_then(|ty| usize::try_from(ty >> 2).ok())
        .and_then(|width| width.checked_mul(elements))
    {
        for chunk in 0..width.div_ceil(128) {
            keys.extend(array_chunk_keys(name, chunk));
        }
    }
    let real = dimensions::parameter_element_marker(name, "real");
    if env.contains_key(&real) {
        keys.push(real);
    }
    let packed = dimensions::parameter_element_marker(name, "packed");
    if let Some(count) = env.get(&packed).copied() {
        for dimension in 0..count {
            keys.push(element_packed_marker(name, dimension, "left"));
            keys.push(element_packed_marker(name, dimension, "right"));
        }
        keys.push(packed);
    }
    let members = parameter_element_members_marker(name);
    if env.contains_key(&members) {
        keys.push(members);
        keys.extend(
            env.keys()
                .filter(|key| {
                    key.starts_with("__parameter::element_member::")
                        && key.ends_with(name)
                        && scope::split_marker(key).is_some_and(|(_, marked)| marked == name)
                })
                .cloned(),
        );
    }
    keys
}

/// The `left` or `right` bound of the packed dimension `dimension`,
/// outermost first, of the elements of the unpacked array parameter `name`.
fn element_packed_marker(name: &str, dimension: i128, bound: &str) -> String {
    dimensions::parameter_element_marker(name, format!("packed_{dimension}_{bound}"))
}

/// The constants that publish the layout of the members of an element of
/// the unpacked array parameter `name` of packed structures `members`, with
/// the members of their members: a member select of an element of a
/// parameter is a constant expression (IEEE 1800-2023 11.2.1, A.8.4
/// `constant_select`) of the member's declared width and sign (7.2.1).
pub(super) fn element_member_markers(
    functions: &const_functions::ConstantFunctions,
    env: &ConstEnv,
    name: &str,
    members: &[packed_structs::PackedMember],
) -> Vec<(String, i128)> {
    let mut markers = Vec::new();
    for (path, offset, r#type, two_state) in
        packed_structs::constant_members(functions, members, env)
    {
        let Ok(offset) = i128::try_from(offset) else {
            continue;
        };
        markers.push((
            parameter_element_member_marker(name, "offset", &path),
            offset,
        ));
        markers.push((
            parameter_element_member_marker(name, "type", &path),
            ((r#type.width as i128) << 2)
                | (i128::from(two_state) << 1)
                | i128::from(r#type.signed),
        ));
    }
    if !markers.is_empty() {
        markers.push((
            parameter_element_members_marker(name),
            (markers.len() / 2) as i128,
        ));
    }
    markers
}

/// The typed literal of member `path` of the element that `index` selects
/// in the unpacked array parameter `name`, when its elements and their
/// layout are published. An index out of range reads the member of a
/// nonexistent entry: zero for a two-state element type and X otherwise
/// (IEEE 1800-2023 Table 7-1).
pub(super) fn array_element_member_literal(
    name: &str,
    index: i128,
    path: &str,
    env: &ConstEnv,
) -> Option<String> {
    let offset =
        usize::try_from(*env.get(&parameter_element_member_marker(name, "offset", path))?).ok()?;
    let r#type = *env.get(&parameter_element_member_marker(name, "type", path))?;
    let width = usize::try_from(r#type >> 2).ok()?;
    array_element_field(
        name,
        index,
        Ok((offset, width)),
        r#type & 1 != 0,
        r#type & 2 != 0,
        env,
    )
}

/// The constants that publish the elements of an unpacked array parameter:
/// an element select of a parameter is a constant expression (IEEE 1800-2023
/// 11.2.1, A.8.4 `constant_select`), of the element's width and sign.
pub(super) fn element_markers(
    name: &str,
    elements: &array_parameters::ConstantElements,
) -> Vec<(String, i128)> {
    let mut markers = vec![
        (
            dimensions::parameter_elements_marker(name),
            (elements.storage.width / elements.width) as i128,
        ),
        (
            dimensions::parameter_element_marker(name, "left"),
            elements.left,
        ),
        (
            dimensions::parameter_element_marker(name, "right"),
            elements.right,
        ),
        (
            dimensions::parameter_element_marker(name, "type"),
            ((elements.width as i128) << 2)
                | (i128::from(elements.two_state) << 1)
                | i128::from(elements.signed),
        ),
    ];
    if elements.real {
        markers.push((
            dimensions::parameter_element_marker(name, "real"),
            elements.width as i128,
        ));
    }
    let mut values = elements.storage.value.iter_u64_digits();
    let mut masks = elements.storage.mask.iter_u64_digits();
    for chunk in 0..elements.storage.width.div_ceil(128) {
        let [value_key, mask_key] = array_chunk_keys(name, chunk);
        markers.push((value_key, next_chunk(&mut values) as i128));
        markers.push((mask_key, next_chunk(&mut masks) as i128));
    }
    if !elements.packed.is_empty() {
        markers.push((
            dimensions::parameter_element_marker(name, "packed"),
            elements.packed.len() as i128,
        ));
        for (dimension, (left, right)) in (0i128..).zip(&elements.packed) {
            markers.push((element_packed_marker(name, dimension, "left"), *left));
            markers.push((element_packed_marker(name, dimension, "right"), *right));
        }
    }
    markers
}

/// Give each of `parameters` its own type in `constant_types`, hiding a
/// constant of the same name of a package (IEEE 1800-2023 26.3); one whose
/// type is not known has none.
pub(super) fn hide_constant_types(
    constant_types: &mut impl ConstantTypeTable,
    parameters: &[Parameter],
) {
    for parameter in parameters {
        match &parameter.semantic_type {
            Some(r#type) => constant_types.bind_type(parameter.name().to_string(), r#type.clone()),
            None => constant_types.hide_type(parameter.name()),
        }
    }
}

/// The typed literal of the element that `index` selects in the unpacked
/// array parameter `name`, when its elements are published. An index out of
/// range reads the value of a nonexistent entry of the element type: zero
/// for a two-state type and X otherwise (IEEE 1800-2023 Table 7-1).
pub(super) fn array_element_value(name: &str, index: i128, env: &ConstEnv) -> Option<Expr> {
    let ty = env.get(&dimensions::parameter_element_marker(name, "type"))?;
    let width = usize::try_from(ty >> 2).ok()?;
    let text = array_element_field(name, index, Ok((0, width)), ty & 1 != 0, ty & 2 != 0, env)?;
    Some(unpacked_structs::real_from_bits(
        array_element_precision(name, env),
        Expr::Literal(text),
    ))
}

pub(super) fn array_element_precision(name: &str, env: &ConstEnv) -> Option<TypeKind> {
    env.get(&dimensions::parameter_element_marker(name, "real"))
        .map(|width| {
            if *width == 32 {
                TypeKind::Shortreal
            } else {
                TypeKind::Real
            }
        })
}

/// Value and X/Z mask of one 128-bit chunk in the packed array storage.
fn array_chunk_keys(name: &str, chunk: usize) -> [String; 2] {
    [
        dimensions::parameter_element_marker(name, format!("value{chunk}")),
        dimensions::parameter_element_marker(name, format!("mask{chunk}")),
    ]
}

/// Read only the storage chunks overlapping this field, including a field
/// that crosses an element or chunk boundary.
fn array_storage_literal(
    name: &str,
    offset: usize,
    width: usize,
    signed: bool,
    two_state: bool,
    env: &ConstEnv,
) -> Option<String> {
    use num_bigint::BigUint;
    let first = offset / 128;
    let end = offset.checked_add(width)?.div_ceil(128);
    let mut values = Vec::new();
    let mut masks = Vec::new();
    for chunk in first..end {
        let [value_key, mask_key] = array_chunk_keys(name, chunk);
        let mut value = *env.get(&value_key)?;
        let mask = *env.get(&mask_key)?;
        if two_state {
            value &= !mask;
        } else if mask != 0 {
            masks.resize((chunk - first) * 16, 0);
            masks.extend_from_slice(&mask.to_le_bytes());
        }
        values.extend_from_slice(&value.to_le_bytes());
    }
    let window = (BigUint::from(1u8) << width) - 1u8;
    let field = |bytes: &[u8]| (BigUint::from_bytes_le(bytes) >> (offset % 128)) & &window;
    let value = field(&values);
    let mask = field(&masks);
    if width <= 128 && mask.bits() == 0 {
        return Some(format_typed_parameter_literal(
            u128::try_from(value).ok()? as i128,
            width,
            signed,
        ));
    }
    Some(typecheck::format_integral_literal_binary(
        &typecheck::IntegralLiteral {
            width,
            signed,
            value,
            mask,
        },
    ))
}

/// Select a field relative to an unpacked element. Either index may be
/// out of range, in which case the selected type determines the fill.
fn array_element_field(
    name: &str,
    index: i128,
    field: Result<(usize, usize), usize>,
    signed: bool,
    two_state: bool,
    env: &ConstEnv,
) -> Option<String> {
    let ty = env.get(&dimensions::parameter_element_marker(name, "type"))?;
    let stride = usize::try_from(ty >> 2).ok()?;
    let left = *env.get(&dimensions::parameter_element_marker(name, "left"))?;
    let right = *env.get(&dimensions::parameter_element_marker(name, "right"))?;
    let invalid_width = match field {
        Ok((offset, width)) if (left.min(right)..=left.max(right)).contains(&index) => {
            let position = usize::try_from(index.abs_diff(left)).ok()?;
            let start = position.checked_mul(stride)?.checked_add(offset)?;
            return array_storage_literal(name, start, width, signed, two_state, env);
        }
        Ok((_, width)) | Err(width) => width,
    };
    let fill = if two_state || ty & 2 != 0 { "0" } else { "x" };
    let signing = if signed { "s" } else { "" };
    Some(format!(
        "{invalid_width}'{signing}b{}",
        fill.repeat(invalid_width)
    ))
}

/// The keys of the member constants `env` holds for the packed structure
/// parameter `name`. Only a binding with the count marker has any, so no
/// other binding scans the environment.
pub(super) fn member_keys(name: &str, env: &ConstEnv) -> Vec<String> {
    let count = parameter_members_marker(name);
    if !env.contains_key(&count) {
        return Vec::new();
    }
    #[cfg(test)]
    MEMBER_SCANS.set(MEMBER_SCANS.get() + 1);
    let mut keys = vec![count];
    keys.extend(
        env.keys()
            .filter(|key| {
                key.starts_with("__parameter::member::")
                    && key.ends_with(name)
                    && scope::split_marker(key).is_some_and(|(_, marked)| marked == name)
            })
            .cloned(),
    );
    keys
}

/// The typed literal of the member that `path` selects in the packed
/// structure parameter `name`, when its constant is published.
pub(super) fn member_literal(name: &str, path: &str, env: &ConstEnv) -> Option<String> {
    let r#type = *env.get(&parameter_member_type_marker(name, path))?;
    let width = usize::try_from(r#type >> 1).ok()?;
    let signed = r#type & 1 != 0;
    if width <= 128 && !env.contains_key(&dimensions::parameter_member_mask_marker(name, path, 0)) {
        let value = *env.get(&parameter_member_value_marker(name, path))?;
        return Some(format_typed_parameter_literal(value, width, signed));
    }
    let mut bits = Vec::new();
    let mut mask = Vec::new();
    for chunk in 0..width.div_ceil(128) {
        let value = *env.get(&parameter_member_chunk_marker(name, path, chunk))?;
        let unknown = env.get(&dimensions::parameter_member_mask_marker(name, path, chunk));
        bits.extend_from_slice(&value.to_le_bytes());
        if let Some(unknown) = unknown {
            mask.resize(chunk * 16, 0);
            mask.extend_from_slice(&unknown.to_le_bytes());
        }
    }
    Some(typecheck::format_integral_literal_binary(
        &typecheck::IntegralLiteral {
            width,
            signed,
            value: num_bigint::BigUint::from_bytes_le(&bits),
            mask: num_bigint::BigUint::from_bytes_le(&mask),
        },
    ))
}

/// Publish the members of a parameter of packed structure type as constants:
/// a member select of a parameter is a constant expression (IEEE 1800-2023
/// 11.2.1, A.8.4 `constant_select`), of the member's declared width and sign
/// (7.2.1), including the conversion on reading a two-state member.
fn insert_parameter_member_markers(
    functions: &const_functions::ConstantFunctions,
    env: &mut ConstEnv,
    parameter: &Parameter,
    value: Option<i128>,
    literal: Option<&Expr>,
    mut published: Option<&mut Vec<String>>,
) {
    if parameter.members.is_empty() || parameter.packed_ranges.len() != 1 {
        return;
    }
    let (bits, unknown) = match (value, literal) {
        (Some(value), _) => {
            // The numeric environment holds a value wider than its 128 bits
            // by those bits, which a negative one extends by its sign.
            let mut bits = num_bigint::BigUint::from(value as u128);
            if value < 0
                && let Some(width) = parameter.declared_width().filter(|width| *width > 128)
            {
                bits |= ((num_bigint::BigUint::from(1u8) << (width - 128)) - 1u8) << 128;
            }
            (bits, num_bigint::BigUint::default())
        }
        (None, Some(Expr::Literal(text))) => {
            let Some(literal) = typecheck::parse_integral_literal(text) else {
                return;
            };
            (literal.value, literal.mask)
        }
        _ => return,
    };
    let name = parameter.name();
    let mut count = 0i128;
    let members = packed_structs::constant_members(functions, &parameter.members, env);
    let mut insert = |key: String, value| {
        if let Some(keys) = &mut published {
            keys.push(key.clone());
        }
        env.insert(key, value);
    };
    for (path, offset, r#type, two_state) in members {
        let member = &bits >> offset;
        let mask = &unknown >> offset;
        let mut values = member.iter_u64_digits();
        let mut masks = mask.iter_u64_digits();
        for chunk in 0..r#type.width.div_ceil(128) {
            let width = (r#type.width - chunk * 128).min(128);
            let window = u128::MAX >> (128 - width);
            let mut value = next_chunk(&mut values) & window;
            let unknown = next_chunk(&mut masks) & window;
            if two_state {
                value &= !unknown;
            } else if unknown != 0 {
                insert(
                    dimensions::parameter_member_mask_marker(name, &path, chunk),
                    unknown as i128,
                );
            }
            insert(
                parameter_member_chunk_marker(name, &path, chunk),
                value as i128,
            );
        }
        insert(
            parameter_member_type_marker(name, &path),
            ((r#type.width as i128) << 1) | i128::from(r#type.signed),
        );
        count += 1;
    }
    if count > 0 {
        insert(parameter_members_marker(name), count);
    }
}

/// Pack two little-endian digits into one numeric environment entry.
fn next_chunk(digits: &mut impl Iterator<Item = u64>) -> u128 {
    let low = digits.next().unwrap_or(0);
    let high = digits.next().unwrap_or(0);
    u128::from(low) | (u128::from(high) << 64)
}

pub(super) fn is_unbounded(value: &ConstExpr, env: &ConstEnv) -> bool {
    match value {
        ConstExpr::Literal(value) => value == "$",
        ConstExpr::Ident(name) => env.get(&unbounded_parameter_marker(name)) == Some(&1),
        _ => false,
    }
}

pub(super) fn contains_unbounded_operand(value: &ConstExpr, env: &ConstEnv) -> bool {
    match value {
        ConstExpr::Literal(_) | ConstExpr::Ident(_) => is_unbounded(value, env),
        ConstExpr::SelectRange { expr, msb, lsb, .. } => {
            contains_unbounded_operand(expr, env)
                || contains_unbounded_operand(msb, env)
                || contains_unbounded_operand(lsb, env)
        }
        ConstExpr::Select { expr, bit } => {
            contains_unbounded_operand(expr, env) || contains_unbounded_operand(bit, env)
        }
        ConstExpr::Function {
            callee: Callee::System(SystemFunction::Isunbounded),
            ..
        } => false,
        ConstExpr::Function { args, .. } => {
            args.iter().any(|arg| contains_unbounded_operand(arg, env))
        }
        ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => {
            contains_unbounded_operand(expr, env)
        }
        ConstExpr::Binary { left, right, .. } => {
            contains_unbounded_operand(left, env) || contains_unbounded_operand(right, env)
        }
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            contains_unbounded_operand(condition, env)
                || contains_unbounded_operand(then_expr, env)
                || contains_unbounded_operand(else_expr, env)
        }
    }
}

/// Apply explicit parameter overrides by declaration name.
pub(super) fn apply_parameter_overrides(
    parameters: &mut [Parameter],
    overrides: &HashMap<String, ConstExpr>,
) -> Result<(), AnalyzerError> {
    if overrides.is_empty() {
        return Ok(());
    }
    if let Some(name) = overrides
        .keys()
        .find(|name| !parameters.iter().any(|parameter| parameter.name() == *name))
    {
        return Err(AnalyzerError::UnknownParameterOverride { name: name.clone() });
    }
    if let Some(name) = overrides.keys().find(|name| {
        parameters
            .iter()
            .any(|parameter| parameter.name() == *name && parameter.is_local)
    }) {
        return Err(AnalyzerError::LocalParameterOverride { name: name.clone() });
    }
    for parameter in parameters {
        if let Some(value) = overrides.get(parameter.name()) {
            parameter.value = normalize_unbased_unsized_parameter_value(
                Some(value.clone()),
                parameter.declared_width(),
                parameter.declared_signed(),
            );
        }
    }
    Ok(())
}

pub(super) fn const_expr_from_i128(value: i128) -> ConstExpr {
    if value < 0 {
        ConstExpr::Unary {
            op: UnaryOp::Minus,
            expr: Box::new(ConstExpr::Literal(value.unsigned_abs().to_string())),
        }
    } else {
        ConstExpr::Literal(value.to_string())
    }
}

pub(super) struct SpecifyBlockPaths<'a> {
    pub pulse_limits: Vec<(String, continuous_delays::PulseLimits)>,
    pub paths: Vec<(
        &'a celox_sv_syntax::ModulePath,
        continuous_delays::PathDelay,
    )>,
    pub dimensions: PackedDimensions,
    /// End of each visible specparam declaration, with private names shadowing module names.
    pub specparam_ends: HashMap<String, usize>,
}

/// Elaborate an IEEE 1800-2023 30.3 specify block in its private block
/// name space (3.13). Only its timing items can consume the local values.
pub(super) fn specify_block_paths<'a>(
    block: &'a celox_sv_syntax::SpecifyBlock,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<SpecifyBlockPaths<'a>> {
    let declarations = &block.declarations;
    let native = tree.declarations();
    let mut specparam_ends = HashMap::default();
    let mut pulse_limits = Vec::new();
    let mut error_limits = HashMap::default();
    for item in &block.pulse_controls {
        if let celox_sv_syntax::PulseControl::ErrorLimit { parameter, value } = item {
            error_limits.insert(*parameter, *value);
        }
    }
    for id in declarations {
        for p in &native.parameter_declaration(*id).parameters {
            if specparam_ends
                .insert(p.name.value().to_owned(), p.tokens.end)
                .is_some()
            {
                return Err(AnalyzerError::InvalidSpecparamUse {
                    name: p.name.value().into(),
                    reason: "declared more than once in one specify block",
                });
            }
        }
    }
    let module_specparams: HashMap<_, _> = tree
        .root_unit()?
        .parameter_declarations
        .iter()
        .map(|id| native.parameter_declaration(*id))
        .filter(|declaration| declaration.specparam)
        .flat_map(|declaration| &declaration.parameters)
        .map(|parameter| (parameter.name.value(), parameter.tokens.end))
        .collect();
    // A named key reads a value only when its target makes it an array index
    // (10.9). The assignment-pattern binder makes that decision.
    let check_name = |scoped: &mut AnalysisContext<'_>, id, check: Converted<()>| {
        if validation::Facts::named_pattern_key(tree, id) {
            Arc::make_mut(scoped.specify_index_checks.get_or_insert_with(Arc::default))
                .insert(id, check);
            Ok(())
        } else {
            check
        }
    };
    let validate_names =
        |scoped: &mut AnalysisContext<'_>, range, forbidden: &HashSet<&str>, reason| {
            for id in tree.spans().expressions.within(&[range]) {
                let Some(name) = validation::Facts::of(tree).bare_value_name(native, id) else {
                    continue;
                };
                let check = if forbidden.contains(name) {
                    Err(AnalyzerError::InvalidSpecparamUse {
                        name: name.into(),
                        reason,
                    })
                } else {
                    Ok(())
                };
                check_name(scoped, id, check)?;
            }
            Ok(())
        };
    let forbidden_in_range = specparam_ends
        .keys()
        .map(String::as_str)
        .chain(module_specparams.keys().copied())
        .collect::<HashSet<_>>();
    let mut scoped = tree.clone();
    Arc::make_mut(&mut scoped.imported).parameter_values.extend(
        dimensions
            .parameter_values
            .iter()
            .map(|(k, v)| (k.clone(), v.clone())),
    );
    let mut values = Vec::new();
    let mut env = ParameterEnvironment::new(
        &scoped,
        session,
        &[],
        &dimensions.const_env,
        &specparam_ends.keys().cloned().collect::<Vec<_>>(),
    );
    let mut available = dimensions.clone();
    for name in specparam_ends.keys() {
        available.remove(name);
        available.parameter_values.remove(name);
        available.array_parameter_values.remove(name);
        available.constant_types.remove(name);
        available.type_aliases.remove(name);
        available.expression_signedness.remove(name);
    }
    available.parameter_values.extend(
        env.literals
            .iter()
            .map(|(name, value)| (name.clone(), value.clone())),
    );
    let start = declarations
        .first()
        .map_or(0, |id| native.parameter_declaration(*id).tokens.start);
    let mut variables = None;
    let mut unavailable = specparam_ends
        .keys()
        .map(String::as_str)
        .chain(
            module_specparams
                .iter()
                .filter(|(_, end)| **end > start)
                .map(|(&name, _)| name),
        )
        .collect::<HashSet<_>>();
    for id in declarations {
        let declaration = native.parameter_declaration(*id);
        // A specparam may be used in a later initializer, but no declaration
        // range may depend on a specparam (IEEE 1800-2023 6.20.5).
        if let Some(parameter) = declaration.parameters.first()
            && let celox_sv_syntax::ParameterKind::Value { data_type, .. } = parameter.kind
        {
            for range in &native.data_type(data_type).packed_dimensions {
                validate_names(
                    &mut scoped,
                    range.tokens,
                    &forbidden_in_range,
                    "used in a declaration range",
                )?;
            }
        }
        for parameter in &declaration.parameters {
            let name = parameter.name.value();
            let default = ownership::default(parameter).expect("a parsed specparam initializer");
            let error = error_limits.get(&parameter.id).copied();
            available.const_env = env.constants.clone().into();
            for value in std::iter::once(default).chain(error) {
                validate_names(
                    &mut scoped,
                    native.expression(value).tokens,
                    &unavailable,
                    "referenced before its declaration",
                )?;
                skipped::validate_initializer_arguments(
                    parameter,
                    value,
                    tree,
                    dimensions,
                    variables.get_or_insert_with(|| validation::element_variables(tree)),
                )?;
                validate_timing_value(value, &scoped, session, &available, &HashSet::default())?;
            }
            if name.starts_with("PATHPULSE$") {
                let mut limit = |value| {
                    timescales::constant_delay(value, &scoped, session, &available, || {
                        AnalyzerError::Parse(
                            "PATHPULSE$ requires a nonnegative constant limit".into(),
                        )
                    })
                };
                let reject = limit(default)?;
                let error = error.map(limit).transpose()?.unwrap_or(reject);
                if error < reject {
                    return Err(AnalyzerError::Parse(
                        "PATHPULSE$ error limit must be at least the reject limit".into(),
                    ));
                }
                pulse_limits.push((
                    name.to_owned(),
                    continuous_delays::PulseLimits { reject, error },
                ));
            }
            parameters_from_native_with_environment(
                &[parameter],
                &scoped,
                session,
                &mut values,
                true,
                &dimensions.const_env,
                &dimensions.type_aliases,
                &HashMap::default(),
                &mut env,
            )?;
            if let Some(bound) = values.last() {
                available.extend(parameter_packed_dimensions(std::slice::from_ref(bound)));
                if let Some(ty) = &bound.semantic_type {
                    available.constant_types.insert(name.into(), ty.clone());
                }
            }
            if let Some(value) = env.literals.get(name) {
                available
                    .parameter_values
                    .insert(name.into(), value.clone());
            }
            if let Some(ty) = env.types.get(name) {
                available
                    .expression_signedness
                    .insert(name.into(), ty.signed);
            }
            unavailable.remove(name);
        }
    }
    // Module-scope specparams must precede their use (6.20.5). A local
    // specparam in this specify block shadows the module declaration.
    let facts = validation::Facts::of(tree);
    for select in block
        .paths
        .iter()
        .flat_map(|path| path.sources.iter().chain(&path.destinations))
        .filter_map(|terminal| terminal.select.as_ref())
    {
        for id in tree.spans().expressions.within(&[select.tokens]) {
            if let Some(name) = facts.bare_value_name(native, id)
                && !specparam_ends.contains_key(name)
                && let Some(&end) = module_specparams.get(name)
                && native.expression(id).tokens.start < end
            {
                return Err(AnalyzerError::InvalidSpecparamUse {
                    name: name.into(),
                    reason: "referenced before its declaration",
                });
            }
        }
    }
    // Declaration-only blocks have already been validated.
    if block.paths.is_empty() && block.setup_checks.is_empty() {
        return Ok(SpecifyBlockPaths {
            pulse_limits,
            paths: Vec::new(),
            dimensions: available,
            specparam_ends,
        });
    }
    available.const_env = env.constants.into();
    available.parameter_values.extend(env.literals);
    // A timing check limit may use any constant expression (31.2).
    // A module path delay has the narrower operand rules of 30.5.
    for check in &block.setup_checks {
        validate_timing_value(
            check.limit,
            &scoped,
            session,
            &available,
            &HashSet::default(),
        )?;
    }
    let mut ticks = |delay| {
        let tokens = native.expression(delay).tokens;
        let invalid = |name| AnalyzerError::NonConstantExpression {
            construct: "module path delay, which permits literals and specparams".into(),
            name,
        };
        let expressions = tree.spans().expressions.within(&[tokens]);
        let type_operands: HashSet<_> = expressions
            .iter()
            .filter_map(|&id| match native.expression(id).kind {
                celox_sv_syntax::ExprKind::Cast { target, .. }
                | celox_sv_syntax::ExprKind::Pattern {
                    target: Some(target),
                    ..
                } => Some(expression_binding::ungroup(target, native)),
                _ => None,
            })
            .collect();
        for id in expressions {
            let expression = native.expression(id);
            // A type name supplies the conversion, whereas a parameter used
            // as a cast width contributes a value to the delay (6.24.1, 30.5).
            if type_operands.contains(&id)
                && expression_binding::native_name(tree, id, native)
                    .is_some_and(|name| available.type_aliases.contains_key(&name))
            {
                continue;
            }
            if let celox_sv_syntax::ExprKind::Member {
                separator, name, ..
            } = &expression.kind
                && separator == "::"
                && !facts.namespace_qualifiers.contains(&id)
            {
                // Package and class constants can initialize specparams, but only
                // literals and specparams can supply the path delay itself (30.5).
                let qualified = expression_binding::native_name(tree, id, native)
                    .unwrap_or_else(|| name.value().into());
                return Err(invalid(qualified));
            }
            if let Some(name) = facts.bare_value_name(native, id) {
                let check = if specparam_ends.contains_key(name) {
                    Ok(())
                } else {
                    match module_specparams.get(name) {
                        Some(end) if expression.tokens.start >= *end => Ok(()),
                        Some(_) => Err(AnalyzerError::InvalidSpecparamUse {
                            name: name.into(),
                            reason: "referenced before its declaration",
                        }),
                        None => Err(invalid(name.into())),
                    }
                };
                check_name(&mut scoped, id, check)?;
            }
        }
        validate_timing_value(delay, &scoped, session, &available, &HashSet::default())?;
        timescales::module_path_delay(delay, &scoped, session, &available)
    };
    let paths = block
        .paths
        .iter()
        .map(|path| {
            let values = path
                .delays
                .iter()
                .copied()
                .map(&mut ticks)
                .collect::<Converted<Vec<_>>>()?;
            Ok((path, continuous_delays::PathDelay::new(&values)?))
        })
        .collect::<Converted<_>>()?;
    for (name, end) in module_specparams {
        specparam_ends.entry(name.to_owned()).or_insert(end);
    }
    Ok(SpecifyBlockPaths {
        pulse_limits,
        paths,
        dimensions: available,
        specparam_ends,
    })
}

/// Validate all alternatives before selecting a timing constant's typical value.
fn validate_timing_value(
    root: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    unavailable: &HashSet<String>,
) -> Converted<()> {
    let native = tree.declarations();
    let expressions = tree
        .spans()
        .expressions
        .within(&[native.expression(root).tokens]);
    validation::validate_constant_calls(tree, session, dimensions, None, &expressions, |_| true)?;
    skipped::validate(root, tree, session, dimensions, unavailable, true)?;
    // Binding a min:typ:max subtree selects its typical value. Its minimum
    // and maximum operands still must type-check, including nested alternatives.
    expression_binding::bind(root, tree, session, dimensions)?;
    validation::validate_zero_replications(&expressions, tree, session, dimensions)?;
    for id in expressions {
        use celox_sv_syntax::ExprKind;
        match &native.expression(id).kind {
            ExprKind::MinTypMax {
                minimum, maximum, ..
            } => {
                for &arm in [minimum, maximum] {
                    expression_binding::bind(arm, tree, session, dimensions)?;
                }
            }
            // Timing constants have no unpacked dimensions. Every operand
            // of a concatenation, including a replicated one, must therefore
            // be integral (11.4.12), even in an unselected delay alternative.
            ExprKind::Concatenation(operands)
            | ExprKind::Replication {
                expressions: operands,
                ..
            } => {
                for &operand in operands {
                    let real =
                        match expression_types::type_of(tree, session, operand, native, dimensions)
                        {
                            Ok(ty) => matches!(
                                session.types.data(ty),
                                semantic_types::TyData::Real | semantic_types::TyData::Shortreal
                            ),
                            Err(_) => {
                                let value =
                                    expression_binding::bind(operand, tree, session, dimensions)?;
                                expression_binding::real_value(&value, dimensions)
                            }
                        };
                    if real {
                        return Err(AnalyzerError::IllegalOperand {
                            operator: "{}".into(),
                            operand: "real",
                        });
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn parameters_from_native(
    authored: &[&celox_sv_syntax::Parameter],
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    parameters: &mut Vec<Parameter>,
    is_local: bool,
    base_const_env: &ConstEnv,
    type_aliases: &TypeAliases,
    parameter_overrides: &HashMap<String, ConstExpr>,
) -> Result<(), AnalyzerError> {
    let mut environment = ParameterEnvironment::new(
        syntax_tree,
        session,
        parameters,
        base_const_env,
        &authored
            .iter()
            .map(|parameter| instances::normalize_identifier(&parameter.name.spelling))
            .collect::<Vec<_>>(),
    );
    parameters_from_native_with_environment(
        authored,
        syntax_tree,
        session,
        parameters,
        is_local,
        base_const_env,
        type_aliases,
        parameter_overrides,
        &mut environment,
    )
}

// Consecutive initializers often see a large, identical package scope.
// Borrow a working copy, record only local edits, then restore the imports.
// Taking the map leaves the cache empty even if binding returns an error.
#[derive(Default)]
struct InitializerImports {
    owner: Option<Arc<scope::ScopeSymbols>>,
    values: HashMap<String, Expr>,
}

type ImportEdits = Vec<(String, Option<Expr>)>;

impl InitializerImports {
    fn take(&mut self, scope: &Arc<scope::ScopeSymbols>) -> HashMap<String, Expr> {
        if self
            .owner
            .take()
            .is_some_and(|owner| Arc::ptr_eq(&owner, scope))
        {
            std::mem::take(&mut self.values)
        } else {
            scope.parameter_values.clone()
        }
    }

    fn hide(values: &mut HashMap<String, Expr>, name: &str, edits: &mut ImportEdits) {
        if let Some((key, value)) = values.remove_entry(name) {
            edits.push((key, Some(value)));
        }
    }

    fn bind(
        values: &mut HashMap<String, Expr>,
        name: String,
        value: Expr,
        edits: &mut ImportEdits,
    ) {
        let old = values.insert(name.clone(), value);
        edits.push((name, old));
    }

    fn put(
        &mut self,
        scope: &Arc<scope::ScopeSymbols>,
        mut values: HashMap<String, Expr>,
        edits: ImportEdits,
    ) {
        for (name, prior) in edits.into_iter().rev() {
            if let Some(prior) = prior {
                values.insert(name, prior);
            } else {
                values.remove(&name);
            }
        }
        self.values = values;
        self.owner = Some(scope.clone());
    }
}

/// A declaration-order prefix, independent of the inherited environment.
/// Keep that prefix separate: its values and type markers override inherited
/// bindings, but inherited values must not resolve a forward prefix reference.
pub(super) struct ParameterEnvironment<'a> {
    base: &'a ConstEnv,
    values: ConstEnv,
    // Evaluation sees inherited constants except declarations of this scope.
    // Keep it incremental, while `values` remains the local prefix projection.
    bindings: ConstEnv,
    types: HashMap<String, ExprType>,
    constants: ConstEnv,
    // Only a nonnumeric prefix binding with an inherited numeric value makes
    // the range-lowering and width-evaluation projections differ. Track that
    // conservatively as the prefix grows, without rescanning its literals.
    has_inherited_literal_shadow: bool,
    // Numeric environments cannot represent X/Z. Keep resolved literals for
    // evaluating later declarations without dropping their state bits.
    literals: HashMap<String, Expr>,
    /// The values of the scope's array parameters declared so far, and of
    /// the packages it uses, that are constants: a later array parameter
    /// may take its value from one.
    arrays: HashMap<String, Expr>,
    /// The shapes of the variables that hold the array parameters declared
    /// so far.
    array_shapes: HashMap<String, VariableDimensions>,
    /// The packed dimensions of the parameters a scope imports, with the
    /// imported symbols they were built from: built once,
    /// not again for each declaration of the scope (see
    /// [`Self::packed_dimensions`]).
    imported_dimensions: Option<(Arc<scope::ScopeSymbols>, ScopedMap<VariableDimensions>)>,
    initializer_imports: InitializerImports,
}

/// The rest of the keys that a successful `bind_parameter` may publish.
fn add_parameter_keys(keys: &mut Vec<String>, parameter: &Parameter) {
    let name = parameter.name();
    keys.extend([
        name.to_string(),
        parameter_marker(name),
        unbounded_parameter_marker(name),
        local_parameter_marker(name),
        parameter_width_marker(name),
        parameter_signed_marker(name),
        dimensions::parameter_two_state_marker(name),
        parameter_dimensions_marker(name),
        parameter_rank_marker(name),
        parameter_signed_element_marker(name),
    ]);
    for index in 0..parameter.packed_ranges.len() {
        keys.push(parameter_dimension_marker(name, index, "left"));
        keys.push(parameter_dimension_marker(name, index, "right"));
    }
}

impl<'a> ParameterEnvironment<'a> {
    pub(super) fn new(
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        parameters: &[Parameter],
        base: &'a ConstEnv,
        shadowed: &[String],
    ) -> Self {
        // Both lookups hide the prefix. Clear inherited structures and
        // their member paths once, before the maps diverge. Only value
        // lookup masks the names of declarations still to be bound.
        let mut constants = base.clone();
        clear_bindings(
            &mut constants,
            parameters.iter().map(|p| (p.name(), p.packed_ranges.len())),
        );
        let mut bindings = constants.clone();
        clear_bindings(
            &mut bindings,
            shadowed.iter().map(|name| (name.as_str(), 0)),
        );
        let shadowed: HashSet<&str> = shadowed
            .iter()
            .map(String::as_str)
            .chain(parameters.iter().map(Parameter::name))
            .collect();
        // Removing the last inherited key can leave an empty trie with
        // its own root. Share that empty prefix so `append` can keep the
        // evaluation and local values in one map as declarations arrive.
        let mut values = if bindings.is_empty() {
            bindings.clone()
        } else {
            ConstEnv::default()
        };
        let mut types = parameter_types_from_const_env(&bindings);
        let mut literals = scope::imported(tree)
            .parameter_values
            .iter()
            .filter(|(name, value)| {
                let mut literal = *value;
                while let Expr::Resize { expr, .. } = literal {
                    literal = expr;
                }
                matches!(literal, Expr::Literal(_))
                    && !bindings.contains_key(*name)
                    && !shadowed.contains(name.as_str())
            })
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        for parameter in parameters {
            let mut keys = Vec::new();
            if !bind_parameter_tracking_members(
                tree,
                session,
                &mut bindings,
                &mut types,
                &mut literals,
                parameter,
                Some(&mut keys),
            ) {
                continue;
            }
            add_parameter_keys(&mut keys, parameter);
            for key in keys {
                if let Some(value) = bindings.get(&key) {
                    values.insert(key, *value);
                }
            }
        }
        let has_inherited_literal_shadow = parameters.iter().any(|parameter| {
            !values.contains_key(parameter.name()) && base.contains_key(parameter.name())
        });
        constants.extend(values.iter().map(|(name, value)| (name.clone(), *value)));
        Self {
            base,
            values,
            bindings,
            types,
            constants,
            has_inherited_literal_shadow,
            literals,
            arrays: HashMap::default(),
            array_shapes: HashMap::default(),
            imported_dimensions: None,
            initializer_imports: InitializerImports::default(),
        }
    }

    /// Seed already-elaborated array parameters (such as generate-local or
    /// enclosing array parameters) so constant casts and indexed selects in
    /// subsequent parameter initializers can fold their elements and members.
    pub(super) fn seed_arrays<'b>(
        &mut self,
        shapes: impl IntoIterator<Item = (&'b String, &'b VariableDimensions)>,
        env: &ConstEnv,
    ) {
        for (name, shape) in shapes {
            self.array_shapes.insert(name.clone(), shape.clone());
            if let Some(text) = array_parameter_literal(name, env) {
                self.arrays.insert(name.clone(), Expr::Literal(text));
            }
        }
    }

    /// The packed dimensions of the parameters that `tree` imports and of
    /// `parameters`, which shadow imported ones of their names, as
    /// [`module_elaboration::parameter_packed_dimensions_with_imported`]
    /// gives them; those of the imported parameters are built once.
    pub(super) fn packed_dimensions(
        &mut self,
        tree: &AnalysisContext<'_>,
        parameters: &[Parameter],
    ) -> ScopedMap<VariableDimensions> {
        let imported = scope::imported(tree);
        let mut dimensions = match &self.imported_dimensions {
            Some((cached, base)) if Arc::ptr_eq(cached, &imported) => base.shared(),
            _ => {
                let mut base: ScopedMap<VariableDimensions> =
                    dimensions::parameter_packed_dimensions(&imported.parameters).into();
                for signal in &imported.signals {
                    if base.get(signal.name()).is_none() {
                        base.insert(
                            signal.name().to_string(),
                            procedural::dimensions_from_type(signal.r#type()),
                        );
                    }
                }
                self.imported_dimensions = Some((imported.clone(), base.shared()));
                base
            }
        };
        // A local scalar or implicitly typed parameter also shadows an
        // imported packed parameter.
        for parameter in parameters {
            dimensions.remove(parameter.name());
        }
        dimensions.extend(dimensions::parameter_packed_dimensions(parameters));
        for (array, shape) in &self.array_shapes {
            if !parameters.iter().any(|parameter| parameter.name() == array) {
                dimensions.insert(array.clone(), shape.clone());
            }
        }
        dimensions
    }

    fn append(&mut self, tree: &AnalysisContext<'_>, session: &mut Session, parameter: &Parameter) {
        // With no inherited differences, a scalar or packed parameter adds
        // exactly the same keys to the evaluation and prefix maps. Release
        // the extra references before binding so the shared paths can be
        // updated in place. Unresolved declarations can still add a rank
        // only to the range context below.
        let name = parameter.name();
        let depth = parameter.packed_ranges.len();
        let share_values = parameter.members.is_empty() && self.bindings.ptr_eq(&self.values);
        // Inherited names are absent from `values` but can be common
        // to both evaluation and range lookup. Track that pair independently.
        let share_constants = parameter.members.is_empty() && self.bindings.ptr_eq(&self.constants);
        if share_values {
            self.values.clear();
        }
        if share_constants {
            self.constants.clear();
        }
        let mut keys = Vec::new();
        let bound = bind_parameter_tracking_members(
            tree,
            session,
            &mut self.bindings,
            &mut self.types,
            &mut self.literals,
            parameter,
            Some(&mut keys),
        );
        if bound && !(share_values && share_constants) {
            add_parameter_keys(&mut keys, parameter);
        }
        if share_values {
            self.values = self.bindings.clone();
        } else {
            clear_binding(&mut self.values, name, depth);
            for key in &keys {
                if let Some(value) = self.bindings.get(key) {
                    self.values.insert(key.clone(), *value);
                }
            }
        }
        if share_constants {
            self.constants = self.bindings.clone();
        } else {
            clear_binding(&mut self.constants, name, depth);
        }
        self.has_inherited_literal_shadow |=
            !self.values.contains_key(parameter.name()) && self.base.contains_key(parameter.name());
        if !bound {
            // A type query does not evaluate its operand. Preserve a known
            // rank for following declarations even when an imported alias's
            // value is deferred; do not publish an inherited numeric value.
            if let Some(ty) = parameter.resolved_type(&self.types) {
                let rank = if parameter.floating.is_some() {
                    0
                } else if parameter.packed_ranges.is_empty() {
                    usize::from(!parameter.has_declared_type || ty.width > 1)
                } else {
                    parameter.packed_ranges.len()
                };
                self.constants
                    .insert(parameter_rank_marker(parameter.name()), rank as i128);
            }
            return;
        }
        if share_constants {
            return;
        }
        if self.literals.contains_key(name) && !self.values.contains_key(name) {
            self.constants.remove(name);
            self.has_inherited_literal_shadow |= self.base.contains_key(name);
        }
        for key in keys {
            if let Some(value) = self.values.get(&key) {
                self.constants.insert(key, *value);
            }
        }
    }
}

/// Whether a `parameter` declared in the body of the scope of `tree` is a
/// local parameter, as `localparam` is: in the compilation-unit scope, a
/// package, a generate block or a class body `parameter` is a synonym for
/// `localparam` (IEEE 1800-2023 6.20.4), and so is it in a module,
/// interface or program with a parameter port list (6.20.1). Generate
/// blocks and class bodies declare their parameters local themselves.
pub(super) fn body_parameters_are_local(tree: &AnalysisContext<'_>) -> bool {
    match tree.scope_handle().unit(tree.declarations()) {
        None => true,
        Some(unit) if unit.external => true,
        Some(unit) => unit.kind == celox_sv_syntax::UnitKind::Package || unit.parameters.is_some(),
    }
}

// A direct selection, reduction or concatenation names all of its
// operands in the expression, including the bounds of each select.
// Calls, type queries and scoped paths can refer to additional bindings.
fn initializer_names(
    root: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
) -> Option<HashSet<String>> {
    use celox_sv_syntax::ExprKind;
    let mut names = HashSet::default();
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        match &native.expression(id).kind {
            ExprKind::Name(name) if !name.spelling.starts_with('$') => {
                names.insert(instances::normalize_identifier(&name.spelling));
            }
            ExprKind::Literal(_) => {}
            ExprKind::Group(_)
            | ExprKind::Unary { postfix: false, .. }
            | ExprKind::Binary { .. }
            | ExprKind::Conditional { .. }
            | ExprKind::Concatenation(_)
            | ExprKind::Replication { .. }
            | ExprKind::Select { .. } => pending.extend(skipped::children(id, native)),
            _ => return None,
        }
    }
    Some(names)
}

// In ordinary integral arithmetic the binder keeps names symbolic.
// Later evaluation reads their values, widths and signs from the numeric
// prefix. A cast, query, reduction, sized literal or nonnumeric binding
// can need the full shape or four-state literal instead.
fn numeric_initializer(
    root: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
    env: &ParameterEnvironment<'_>,
) -> bool {
    use celox_sv_syntax::ExprKind;
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        match &native.expression(id).kind {
            ExprKind::Literal(text) if text.bytes().all(|b| b.is_ascii_digit() || b == b'_') => {}
            ExprKind::Name(reference) if !reference.spelling.starts_with('$') => {
                let name = instances::normalize_identifier(&reference.spelling);
                if !env.values.contains_key(&name)
                    || !env.constants.contains_key(&name)
                    || !env.types.contains_key(&name)
                    || env.literals.contains_key(&name)
                {
                    return false;
                }
            }
            ExprKind::Group(inner) => pending.push(*inner),
            ExprKind::Unary {
                operator,
                expression,
                postfix: false,
            } if matches!(operator.as_str(), "+" | "-" | "!") => pending.push(*expression),
            ExprKind::Binary {
                left,
                right,
                operator,
            } if operator != "inside" => pending.extend([*left, *right]),
            ExprKind::Conditional {
                condition,
                then_expression,
                else_expression,
            } => pending.extend([*condition, *then_expression, *else_expression]),
            _ => return false,
        }
    }
    true
}

pub(super) fn parameters_from_native_with_environment(
    authored: &[&celox_sv_syntax::Parameter],
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    parameters: &mut Vec<Parameter>,
    is_local: bool,
    base_const_env: &ConstEnv,
    type_aliases: &TypeAliases,
    parameter_overrides: &HashMap<String, ConstExpr>,
    environment: &mut ParameterEnvironment<'_>,
) -> Result<(), AnalyzerError> {
    if authored.is_empty() {
        return Ok(());
    }
    let native_prefix =
        declaration_types::prefix(authored.first().copied(), syntax_tree, type_aliases)?
            .ok_or_else(|| AnalyzerError::Parse("native parameter type is missing".into()))?;
    let declared_alias = native_prefix.alias.clone();
    let parameter_width = parameter_declared_width(
        authored,
        syntax_tree,
        session,
        base_const_env,
        environment,
        type_aliases,
        parameter_overrides,
        &native_prefix,
    )?;
    // Check the source width before normalizing fill literals or building
    // declaration-order value environments, even for a narrow later select.
    validate_parameter_materialization_width(parameter_width)?;
    let has_declared_type = native_prefix.has_declared_type();
    let alias_has_use_site_dimensions =
        declared_alias.is_some() && !native_prefix.data.packed_dimensions.is_empty();
    let parameter_signed = parameter_width
        .map(|_| {
            declared_alias
                .as_ref()
                .map(|alias| alias.is_signed() && !alias_has_use_site_dimensions)
                .unwrap_or_else(|| native_prefix.signed())
        })
        // A signing without a type or range still applies, to the range of
        // the final value (IEEE 1800-2023 6.20.2).
        .or_else(|| {
            (!has_declared_type)
                .then_some(native_prefix.data.signed)
                .flatten()
        });
    let parameter_signed_element_depth = native_prefix.signed_element_depth();
    // A range may select a member of an earlier parameter (`[Info.size*8-1:0]`),
    // a constant of the scope those parameters bind (IEEE 1800-2023 6.20.2).
    let parameter_ranges =
        native_prefix.ranges(syntax_tree, session, &environment.constants, type_aliases)?;
    let simple_bit_vector = parameter_ranges.len() <= 1
        && declared_alias
            .as_ref()
            .is_none_or(|alias| alias.members.is_empty() && alias.unpacked_ranges.is_empty());
    if declared_alias
        .as_ref()
        .is_some_and(|alias| alias.is_unpacked_struct_in(&session.types))
    {
        return Err(unsupported("parameter of unpacked structure type"));
    }
    let parameter_members = declared_alias
        .as_ref()
        .map(|ty| ty.members.clone())
        .unwrap_or_default();
    let parameter_is_2state = native_prefix.is_2state();
    for &native in authored {
        let mut pattern_value = None;
        if array_parameters::uses_signal_representation(
            native,
            syntax_tree,
            session,
            &environment.constants,
            type_aliases,
        )? || scope::imported(syntax_tree)
            .pattern_parameter_bindings
            .contains_key(&native.id)
        {
            // A pattern of constants for a packed type gives a value like
            // any other initializer (6.20.2, 10.9). Only an unpacked array
            // parameter, or a pattern whose constants are not yet known,
            // is a constant variable instead.
            let imported = scope::imported(syntax_tree);
            let mut context = PackedDimensions::new(
                environment.packed_dimensions(syntax_tree, parameters),
                &environment.constants,
                type_aliases,
            );
            context.parameter_values = parameter_value_env_with_imported(
                syntax_tree,
                session,
                parameters,
                &environment.constants,
                &imported,
            )
            .into();
            context.parameter_values.extend(
                environment
                    .literals
                    .iter()
                    .map(|(name, value)| (name.clone(), value.clone())),
            );
            pattern_value =
                array_parameters::packed_pattern_value(native, syntax_tree, session, &context);
            if pattern_value.is_none() {
                let name = instances::normalize_identifier(&native.name.spelling);
                for key in element_keys(&name, &environment.constants) {
                    environment.values.remove(&key);
                    environment.constants.remove(&key);
                }
                let marker = unbounded_parameter_marker(&name);
                environment.values.insert(marker.clone(), 0);
                environment.constants.insert(marker, 0);
                // The variable holds the array; its elements are constants
                // of the scope when its value is one here, also a value it
                // takes from an earlier array parameter. An item may name a
                // member of an enumeration, which has its type (IEEE
                // 1800-2023 6.19.3), and an earlier parameter of the scope
                // has its own type, also when a package it uses has a
                // constant of its name (26.3).
                let mut constant_types = session.enum_constant_types.clone().unwrap_or_else(|| {
                    imported
                        .constant_types
                        .iter()
                        .map(|(name, r#type)| (name.clone(), r#type.clone()))
                        .collect()
                });
                hide_constant_types(&mut constant_types, parameters);
                context.constant_types = constant_types;
                if environment.arrays.is_empty() {
                    environment.arrays.extend(imported.array_parameter_values());
                }
                context.array_parameter_values = environment.arrays.clone().into();
                for (array, shape) in &environment.array_shapes {
                    context.insert(array.clone(), shape.clone());
                }
                if let Some((elements, shape)) = array_parameters::constant_elements_and_shape(
                    native,
                    syntax_tree,
                    session,
                    &context,
                ) {
                    environment.array_shapes.insert(name.clone(), shape);
                    if let Some(elements) = elements {
                        let members = element_member_markers(
                            &syntax_tree.functions,
                            &environment.constants,
                            &name,
                            &parameter_members,
                        );
                        for (key, value) in
                            element_markers(&name, &elements).into_iter().chain(members)
                        {
                            environment.values.insert(key.clone(), value);
                            environment.constants.insert(key, value);
                        }
                        environment.arrays.insert(name, elements.value);
                    }
                }
                continue;
            }
        }
        let name = instances::normalize_identifier(&native.name.spelling);
        // The declaration already binds its name while its initializer is
        // analyzed. Neither an imported value nor an earlier projection
        // of this binding may resolve a self-reference.
        clear_binding(&mut environment.constants, &name, parameter_ranges.len());
        environment.literals.remove(&name);

        let replaced_pattern = !is_local
            && parameter_overrides.contains_key(&name)
            && array_parameters::is_array_parameter(native, syntax_tree.declarations());
        let mut value = if pattern_value.is_some() {
            pattern_value
        } else if replaced_pattern {
            parameter_overrides.get(&name).cloned()
        } else if let Some(root) = ownership::default(native) {
            let numeric = matches!(
                syntax_tree.declarations().expression(root).kind,
                celox_sv_syntax::ExprKind::Literal(_)
            ) || numeric_initializer(root, syntax_tree.declarations(), environment);
            let scope_dimensions = if numeric {
                ScopedMap::default()
            } else {
                environment.packed_dimensions(syntax_tree, parameters)
            };
            let const_env = &environment.constants;
            let imported = scope::imported(syntax_tree);
            // Selected initializers bind against a separate value map.
            // Build the preliminary context only for a width proof or a
            // plain binding, and share it when both are needed.
            let mut preliminary = None;
            let mut edits = Vec::new();
            let reuse = !numeric && imported.parameter_values.len() > parameters.len();
            let mut proof_context = |session: &mut Session| {
                let mut context =
                    PackedDimensions::new(scope_dimensions.clone(), const_env, type_aliases);
                if !numeric {
                    // Only resolved earlier declarations are available for a
                    // width proof. A later local must not reveal an import.
                    context.remove(&name);
                    let resolved_numeric = parameters
                        .iter()
                        .filter(|p| environment.values.contains_key(p.name()))
                        .map(|p| p.name().to_string())
                        .collect();
                    let prefix = parameter_value_env_filtered(
                        syntax_tree,
                        session,
                        parameters,
                        const_env,
                        Some(&resolved_numeric),
                    );
                    let hidden = parameters
                        .iter()
                        .map(Parameter::name)
                        .chain([name.as_str()]);
                    let mut values = if reuse {
                        let mut values = environment.initializer_imports.take(&imported);
                        for key in hidden {
                            InitializerImports::hide(&mut values, key, &mut edits);
                        }
                        for (key, value) in prefix {
                            InitializerImports::bind(&mut values, key, value, &mut edits);
                        }
                        values
                    } else {
                        let mut values = imported.parameter_values.clone();
                        for key in hidden {
                            values.remove(key);
                        }
                        values.extend(prefix);
                        values
                    };
                    for (key, value) in &environment.literals {
                        if reuse {
                            if values.get(key) != Some(value) {
                                InitializerImports::bind(
                                    &mut values,
                                    key.clone(),
                                    value.clone(),
                                    &mut edits,
                                );
                            }
                        } else {
                            values.insert(key.clone(), value.clone());
                        }
                    }
                    context.parameter_values = values.into();
                    let mut arrays: HashMap<String, Expr> =
                        imported.array_parameter_values().collect();
                    arrays.extend(
                        environment
                            .arrays
                            .iter()
                            .map(|(k, v)| (k.clone(), v.clone())),
                    );
                    arrays.remove(&name);
                    context.array_parameter_values = arrays.into();
                }
                context
            };
            let value = if let Some(value) =
                skipped::literal_widths_in(root, syntax_tree, session, |session| {
                    preliminary.insert(proof_context(session))
                })? {
                Some(value)
            } else if native_prefix.floating().is_none()
                && skipped::needs_selected(syntax_tree, root, syntax_tree.declarations())
            {
                let mut dimensions =
                    PackedDimensions::new(scope_dimensions.clone(), const_env, type_aliases);
                dimensions.parameter_values = if imported.parameter_values.is_empty()
                    && let Some(names) = initializer_names(root, syntax_tree.declarations())
                {
                    parameter_value_env_for_references(
                        syntax_tree,
                        session,
                        parameters,
                        const_env,
                        &names,
                    )
                } else {
                    parameter_value_env_with_imported(
                        syntax_tree,
                        session,
                        parameters,
                        const_env,
                        &imported,
                    )
                }
                .into();
                let mut arrays: HashMap<String, Expr> = imported.array_parameter_values().collect();
                arrays.extend(
                    environment
                        .arrays
                        .iter()
                        .map(|(k, v)| (k.clone(), v.clone())),
                );
                arrays.remove(&name);
                dimensions.array_parameter_values = arrays.into();
                // Enum constants are unavailable during preliminary collection.
                // Leave unresolved values for the subsequent lowering pass;
                // final validation rejects anything that still cannot be lowered.
                match selects::selected_parameter_initializer(
                    ownership::default(native).ok_or_else(|| {
                        AnalyzerError::Parse("native parameter default is missing".into())
                    })?,
                    syntax_tree,
                    session,
                    &dimensions,
                    parameter_width,
                ) {
                    Ok(value) => Some(value),
                    // Deferred name/type resolution may be completed by a
                    // later collection pass. Native shape/identity errors
                    // are final and must not disappear with that deferral.
                    Err(error) if matches!(error.source_error(), AnalyzerError::Parse(_)) => {
                        return Err(error);
                    }
                    Err(_) => None,
                }
            } else {
                let proof_context = preliminary.get_or_insert_with(|| proof_context(session));
                match constant_binding::bind(root, syntax_tree, session, proof_context) {
                    Ok(value) => value,
                    // An initializer that names an earlier parameter of the
                    // scope whose value is not known yet, as one that names
                    // an enumeration member before the members are, is left
                    // to a later collection pass like that parameter, as
                    // its selected values are, when only those values are
                    // missing: it is a constant once they are given any value.
                    Err(error) if !matches!(error.source_error(), AnalyzerError::Parse(_)) => {
                        let unresolved = unresolved_parameters(
                            root,
                            syntax_tree.declarations(),
                            parameters,
                            environment,
                        );
                        if unresolved.is_empty() {
                            return Err(error);
                        }
                        let mut placeholder = proof_context.clone();
                        for name in &unresolved {
                            placeholder.const_env.insert(name.clone(), 1);
                            placeholder
                                .const_env
                                .insert(parameter_width_marker(name), 32);
                            placeholder
                                .const_env
                                .insert(parameter_signed_marker(name), 1);
                        }
                        if !matches!(
                            constant_binding::bind(root, syntax_tree, session, &placeholder),
                            Ok(Some(_))
                        ) {
                            return Err(error);
                        }
                        None
                    }
                    Err(error) => return Err(error),
                }
            };
            if reuse && let Some(context) = preliminary {
                environment.initializer_imports.put(
                    &imported,
                    context.parameter_values.into_inner(),
                    edits,
                );
            }
            value
        } else {
            None
        };
        // Apply overrides as each declaration is collected so later
        // parameter initializers (including casts) are evaluated from the
        // specialized values rather than defaults that will be replaced
        // only after collection has finished.
        if !is_local && let Some(override_value) = parameter_overrides.get(&name) {
            value = Some(override_value.clone());
        }
        let const_env = &environment.constants;
        value = normalize_unbased_unsized_parameter_value(value, parameter_width, parameter_signed);
        if value
            .as_ref()
            .is_some_and(|expression| is_unbounded(expression, const_env))
            && !simple_bit_vector
        {
            return Err(AnalyzerError::Unsupported(format!(
                "unbounded parameter `{name}` requires a simple bit vector type"
            )));
        }
        if let Some(expression) = &value
            && !is_unbounded(expression, const_env)
            && contains_unbounded_operand(expression, const_env)
        {
            let lowered = substitute_expr_idents(
                const_expr_to_expr(expression.clone()),
                &environment.literals,
            );
            if !matches!(
                fold_const_integral_expr_preserving_mask(syntax_tree, session, lowered, const_env),
                Expr::Literal(_)
            ) {
                return Err(AnalyzerError::Unsupported(format!(
                    "numeric use of unbounded parameter in `{name}`"
                )));
            }
        }
        if value
            .as_ref()
            .is_some_and(|value| is_unbounded(value, const_env))
        {
            value = Some(ConstExpr::Literal("$".into()));
        }
        let mut parameter = Parameter::new(
            name,
            value,
            parameter_width,
            parameter_signed,
            parameter_is_2state,
            has_declared_type,
            is_local,
        );
        parameter.floating = native_prefix.floating().or_else(|| {
            // A range without a type still declares an integral parameter
            // (IEEE 1800-2023 6.20.2); only a parameter with neither takes
            // a real type from its value.
            if has_declared_type || !native_prefix.data.packed_dimensions.is_empty() {
                return None;
            }
            let expanded = substitute_expr_idents(
                const_expr_to_expr(parameter.value()?.clone()),
                &environment.literals,
            );
            let expr = expr_to_const(session, expanded)?;
            typecheck::const_expr_has_real_type_with(&expr, Some(&syntax_tree.functions))
                .then_some(TypeKind::Real)
        });
        parameter.packed_ranges = parameter_ranges.clone();
        parameter.members = parameter_members.clone();
        parameter.signed_element_depth = parameter_signed_element_depth;
        validate_parameter_materialization_width(
            parameter
                .resolved_type(&environment.types)
                .map(|ty| ty.width),
        )?;
        parameter.semantic_type = native_prefix
            .constant_type(
                &parameter,
                &environment.types,
                &syntax_tree.functions,
                &mut session.types,
                const_env,
            )
            .map(|ty| ty.for_parameter(syntax_tree, native));
        environment.append(syntax_tree, session, &parameter);
        let captured = syntax_tree.let_parameters.contains(&native.id).then(|| {
            // A later initializer can call a constant function that uses this
            // private binding. Publish it in the same declaration-order prefix.
            let mut alias = parameter.clone();
            alias.value = Some(ConstExpr::Ident(alias.name().to_owned()));
            alias.name = lets::parameter_alias(alias.name());
            alias.is_local = true;
            alias
        });
        parameters.push(parameter);
        if let Some(alias) = captured {
            environment.append(syntax_tree, session, &alias);
            parameters.push(alias);
        }
    }
    Ok(())
}

fn validate_parameter_materialization_width(width: Option<usize>) -> Result<(), AnalyzerError> {
    if let Some(width) = width
        && width > constant_folding::MAX_CONSTANT_VALUE_BITS
    {
        return Err(unsupported(format!(
            "parameter width {width} exceeds the {}-bit constant materialization limit",
            constant_folding::MAX_CONSTANT_VALUE_BITS
        )));
    }
    Ok(())
}

fn parameter_declared_width(
    authored: &[&celox_sv_syntax::Parameter],
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    base_const_env: &ConstEnv,
    environment: &ParameterEnvironment<'_>,
    type_aliases: &TypeAliases,
    parameter_overrides: &HashMap<String, ConstExpr>,
    native: &declaration_types::Prefix<'_>,
) -> Converted<Option<usize>> {
    let declared_alias = native.alias.clone();
    if declared_alias.is_none() && native.data.packed_dimensions.is_empty() {
        return Ok(native.scalar_width(&syntax_tree.functions));
    }
    // With the same immutable base and no inherited numeric value shadowed
    // by a nonnumeric literal, both former copies have exactly the contents
    // of `constants`. A pure type header has no sibling assignments to seed
    // or self-values to mask.
    if std::ptr::eq(environment.base, base_const_env) && !environment.has_inherited_literal_shadow {
        return parameter_width_from_environments(
            syntax_tree,
            session,
            type_aliases,
            &environment.constants,
            &environment.constants,
            native,
        );
    }
    #[cfg(test)]
    DECLARATION_ENV_COPIES.with(|count| count.set(count.get() + 2));
    let mut range_env = environment.constants.clone();
    // Numeric-size casts in a later parameter declaration can refer to an
    // earlier assignment in the same parameter-port list. Seed range lowering
    // from those assignments while retaining the separate environment below
    // for evaluating the resulting symbolic ranges without stale self-values.
    for &native in authored {
        let name = instances::normalize_identifier(&native.name.spelling);
        let value = parameter_overrides
            .get(&name)
            .cloned()
            .or_else(|| {
                ownership::default(native).and_then(|_| {
                    constant_binding::expression(
                        ownership::default(native)?,
                        syntax_tree.declarations(),
                        syntax_tree,
                        session,
                        &range_env,
                        type_aliases,
                    )
                    .ok()
                    .flatten()
                })
            })
            .and_then(|value| eval_ast_const_expr(&syntax_tree.functions, &value, &range_env));
        if let Some(value) = value {
            range_env.insert(name, value);
        }
    }
    let mut env = base_const_env.clone();
    // A second lowering pass receives values from the first pass in the base
    // environment. Do not let stale values for parameters declared by this
    // same syntax node resolve its declaration ranges; only constants from
    // outside the declaration (such as enum members) belong here.
    for native in authored {
        env.remove(&instances::normalize_identifier(&native.name.spelling));
    }
    env.extend(
        environment
            .values
            .iter()
            .map(|(name, value)| (name.clone(), *value)),
    );
    parameter_width_from_environments(syntax_tree, session, type_aliases, &range_env, &env, native)
}

fn parameter_width_from_environments(
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    type_aliases: &TypeAliases,
    range_env: &ConstEnv,
    env: &ConstEnv,
    native: &declaration_types::Prefix<'_>,
) -> Converted<Option<usize>> {
    let prefix = native;
    let ranges = prefix.ranges(syntax_tree, session, range_env, type_aliases)?;
    if ranges.is_empty() {
        return Ok(if prefix.alias.is_some() {
            Some(1)
        } else {
            prefix.scalar_width(&syntax_tree.functions)
        });
    }
    let mut width = 1usize;
    for range in ranges {
        let (Some(left), Some(right)) = (
            eval_ast_const_expr(&syntax_tree.functions, range.left(), env),
            eval_ast_const_expr(&syntax_tree.functions, range.right(), env),
        ) else {
            return Ok(None);
        };
        width = usize::try_from(left.abs_diff(right))
            .ok()
            .and_then(|width| width.checked_add(1))
            .and_then(|part| width.checked_mul(part))
            .ok_or_else(|| unsupported("parameter width exceeds constant materialization limit"))?;
    }
    Ok(Some(width))
}

fn normalize_unbased_unsized_parameter_value(
    value: Option<ConstExpr>,
    width: Option<usize>,
    signed: Option<bool>,
) -> Option<ConstExpr> {
    let signing = if signed.unwrap_or(false) { "s" } else { "" };
    match (value, width) {
        (Some(ConstExpr::Literal(value)), Some(width)) if value == "'1" => {
            let literal = if width <= 128 {
                let bits = if width == 128 {
                    u128::MAX
                } else {
                    (1u128 << width) - 1
                };
                format!("{width}'{signing}d{bits}")
            } else {
                format!("{width}'{signing}b{}", "1".repeat(width))
            };
            Some(ConstExpr::Literal(literal))
        }
        (Some(ConstExpr::Literal(value)), Some(width)) if value == "'0" => {
            Some(ConstExpr::Literal(format!("{width}'{signing}d0")))
        }
        (Some(ConstExpr::Literal(value)), Some(width))
            if matches!(value.as_str(), "'x" | "'X" | "'z" | "'Z" | "'?") =>
        {
            let fill = value.chars().nth(1)?;
            Some(ConstExpr::Literal(format!("{width}'{signing}b{fill}")))
        }
        (value, _) => value,
    }
}

#[cfg(test)]
pub(super) fn const_env_from_parameters(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    parameters: &[Parameter],
) -> ConstEnv {
    let mut env = ConstEnv::default();
    extend_const_env_with_parameters(tree, session, &mut env, parameters);
    env
}

pub(super) fn extend_const_env_with_parameters(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &mut ConstEnv,
    parameters: &[Parameter],
) {
    let mut parameter_types = parameter_types_from_const_env(env);
    let mut literals = HashMap::default();
    let mut shadows = member_shadows(env, parameters.iter().map(Parameter::name));
    for parameter in parameters {
        clear_member_shadow(env, &mut shadows, parameter.name());
        bind_parameter(
            tree,
            session,
            env,
            &mut parameter_types,
            &mut literals,
            parameter,
        );
    }
}

/// The parameters of `parameters` that expression `root` names and that
/// have neither a value nor a literal in `environment` yet.
fn unresolved_parameters(
    root: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
    parameters: &[Parameter],
    environment: &ParameterEnvironment<'_>,
) -> Vec<String> {
    let mut names = Vec::new();
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        if let celox_sv_syntax::ExprKind::Name(name) = &native.expression(id).kind {
            let name = instances::normalize_identifier(&name.spelling);
            if parameters.iter().any(|parameter| parameter.name() == name)
                && !environment.constants.contains_key(&name)
                && !environment.literals.contains_key(&name)
                && !names.contains(&name)
            {
                names.push(name);
            }
        }
        pending.extend(skipped::children(id, native));
    }
    names
}

/// [`extend_const_env_with_parameters`] for parameters that may name the
/// constants of the scopes they import, whose literals `imported` holds:
/// one wider than the numeric environment holds, such as a structure of
/// 256 bits, is known only by its literal, which a parameter it initializes
/// takes, with its members (IEEE 1800-2023 26.3).
pub(super) fn extend_const_env_with_imported_parameters(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &mut ConstEnv,
    parameters: &[Parameter],
    imported: &HashMap<String, Expr>,
) -> HashMap<String, Expr> {
    let mut parameter_types = parameter_types_from_const_env(env);
    let mut literals = HashMap::default();
    let own: HashSet<&str> = parameters.iter().map(Parameter::name).collect();
    let mut shadows = member_shadows(env, parameters.iter().map(Parameter::name));
    for parameter in parameters {
        if let Some(value) = parameter.value() {
            let mut names = Vec::new();
            const_expr_identifiers(value, &mut names);
            for name in names {
                if !own.contains(name.as_str())
                    && !literals.contains_key(&name)
                    && let Some(literal @ Expr::Literal(_)) = imported.get(&name)
                {
                    literals.insert(name, literal.clone());
                }
            }
        }
        clear_member_shadow(env, &mut shadows, parameter.name());
        bind_parameter(
            tree,
            session,
            env,
            &mut parameter_types,
            &mut literals,
            parameter,
        );
    }
    literals
}

/// `value` with each name of an imported constant wider than the numeric
/// environment holds, which `imported` knows only by its literal, replaced by
/// that literal (IEEE 1800-2023 26.3): a parameter it initializes, such as
/// OpenTitan's `LpgMap = alert_handler_reg_pkg::LpgMap` of 325 bits, then has
/// that value wherever it is read, not only in the constants of the scope.
pub(super) fn substitute_wide_imported_literals(
    value: ConstExpr,
    own: &HashSet<&str>,
    imported: &HashMap<String, Expr>,
) -> ConstExpr {
    let recurse =
        |expr: Box<ConstExpr>| Box::new(substitute_wide_imported_literals(*expr, own, imported));
    match value {
        ConstExpr::Ident(name) => match imported.get(&name) {
            Some(Expr::Literal(text))
                if !own.contains(name.as_str())
                    && typecheck::parse_integral_literal(text)
                        .is_some_and(|literal| literal.width > 128) =>
            {
                ConstExpr::Literal(text.clone())
            }
            _ => ConstExpr::Ident(name),
        },
        ConstExpr::Literal(_) => value,
        ConstExpr::Select { expr, bit } => ConstExpr::Select {
            expr: recurse(expr),
            bit: recurse(bit),
        },
        ConstExpr::SelectRange {
            expr,
            msb,
            lsb,
            signed,
        } => ConstExpr::SelectRange {
            expr: recurse(expr),
            msb: recurse(msb),
            lsb: recurse(lsb),
            signed,
        },
        ConstExpr::Resize {
            expr,
            width,
            signed,
        } => ConstExpr::Resize {
            expr: recurse(expr),
            width,
            signed,
        },
        ConstExpr::Unary { op, expr } => ConstExpr::Unary {
            op,
            expr: recurse(expr),
        },
        ConstExpr::Function { callee, args, site } => ConstExpr::Function {
            callee,
            args: args
                .into_iter()
                .map(|arg| substitute_wide_imported_literals(arg, own, imported))
                .collect(),
            site,
        },
        ConstExpr::Binary { left, op, right } => ConstExpr::Binary {
            left: recurse(left),
            op,
            right: recurse(right),
        },
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => ConstExpr::Mux {
            condition: recurse(condition),
            then_expr: recurse(then_expr),
            else_expr: recurse(else_expr),
        },
    }
}

/// The identifiers `expr` names.
pub(super) fn const_expr_identifiers(expr: &ConstExpr, names: &mut Vec<String>) {
    match expr {
        ConstExpr::Ident(name) => names.push(name.clone()),
        ConstExpr::Literal(_) => {}
        ConstExpr::Select { expr, bit } => {
            const_expr_identifiers(expr, names);
            const_expr_identifiers(bit, names);
        }
        ConstExpr::SelectRange { expr, msb, lsb, .. } => {
            const_expr_identifiers(expr, names);
            const_expr_identifiers(msb, names);
            const_expr_identifiers(lsb, names);
        }
        ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => {
            const_expr_identifiers(expr, names);
        }
        ConstExpr::Function { args, .. } => {
            for arg in args {
                const_expr_identifiers(arg, names);
            }
        }
        ConstExpr::Binary { left, right, .. } => {
            const_expr_identifiers(left, names);
            const_expr_identifiers(right, names);
        }
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            const_expr_identifiers(condition, names);
            const_expr_identifiers(then_expr, names);
            const_expr_identifiers(else_expr, names);
        }
    }
}

pub(super) fn bind_parameter(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &mut ConstEnv,
    types: &mut HashMap<String, ExprType>,
    literals: &mut HashMap<String, Expr>,
    parameter: &Parameter,
) -> bool {
    bind_parameter_tracking_members(tree, session, env, types, literals, parameter, None)
}

// Member paths and mask chunks depend on the resolved value. Keep their
// keys at publication time for a prefix that must project this binding
// into another map, without searching every other declaration.
fn bind_parameter_tracking_members(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &mut ConstEnv,
    types: &mut HashMap<String, ExprType>,
    literals: &mut HashMap<String, Expr>,
    parameter: &Parameter,
    published: Option<&mut Vec<String>>,
) -> bool {
    let functions = &tree.functions;
    #[cfg(test)]
    PARAMETER_BINDINGS.with(|count| count.set(count.get() + 1));
    clear_binding(env, parameter.name(), parameter.packed_ranges.len());
    types.remove(parameter.name());
    literals.remove(parameter.name());
    // `$` is an elaboration value, never an integer sentinel. Preserve it
    // separately so typed parameters, aliases and overrides cannot turn it
    // into an ordinary number (IEEE 1800-2023 6.20.7, 20.6.3).
    if parameter
        .value()
        .is_some_and(|value| is_unbounded(value, env))
    {
        env.remove(parameter.name());
        env.remove(&parameter_marker(parameter.name()));
        env.remove(&local_parameter_marker(parameter.name()));
        env.insert(unbounded_parameter_marker(parameter.name()), 1);
        literals.insert(parameter.name().to_string(), Expr::Literal("$".into()));
        if let Some(ty) = parameter.resolved_type(types) {
            types.insert(parameter.name().to_string(), ty);
            insert_parameter_type_markers(env, parameter.name(), ty);
            env.insert(
                dimensions::parameter_two_state_marker(parameter.name()),
                i128::from(parameter.declared_is_2state),
            );
            let rank = if parameter.floating.is_some() {
                0
            } else if parameter.packed_ranges.is_empty() {
                usize::from(!parameter.has_declared_type || ty.width > 1)
            } else {
                parameter.packed_ranges.len()
            };
            env.insert(parameter_rank_marker(parameter.name()), rank as i128);
        }
        insert_parameter_dimension_markers(functions, env, parameter);
        return true;
    }
    let (value, literal) =
        parameter.resolved_value_and_literal(tree, session, env, types, literals);
    if value.is_none() && literal.is_none() {
        return false;
    }
    env.insert(unbounded_parameter_marker(parameter.name()), 0);
    if let Some(ty) = parameter.resolved_type(types) {
        types.insert(parameter.name().to_string(), ty);
        insert_parameter_type_markers(env, parameter.name(), ty);
        env.insert(
            dimensions::parameter_two_state_marker(parameter.name()),
            i128::from(parameter.declared_is_2state),
        );
        let rank = if parameter.floating.is_some() {
            0
        } else if parameter.packed_ranges.is_empty() {
            usize::from(!parameter.has_declared_type || ty.width > 1)
        } else {
            parameter.packed_ranges.len()
        };
        env.insert(parameter_rank_marker(parameter.name()), rank as i128);
    }
    if let Some(literal) = literal {
        // Shadow a numeric inherited binding with the four-state declaration.
        env.remove(parameter.name());
        insert_parameter_dimension_markers(functions, env, parameter);
        insert_parameter_member_markers(functions, env, parameter, None, Some(&literal), published);
        literals.insert(parameter.name().to_string(), literal);
        return true;
    }
    let value = value.expect("a known value or a resolved literal was checked above");
    env.insert(parameter.name().to_string(), value);
    env.insert(parameter_marker(parameter.name()), value);
    if parameter.is_local {
        env.insert(local_parameter_marker(parameter.name()), value);
    }
    insert_parameter_dimension_markers(functions, env, parameter);
    insert_parameter_member_markers(functions, env, parameter, Some(value), None, published);
    true
}

/// Publish the member constants of a generate-local parameter, replacing
/// those of a binding of the name that it shadows.
pub(super) fn bind_generate_parameter_members(
    functions: &const_functions::ConstantFunctions,
    env: &mut ConstEnv,
    parameter: &Parameter,
    value: Option<i128>,
    literal: Option<&Expr>,
) {
    for key in member_keys(parameter.name(), env) {
        env.remove(&key);
    }
    insert_parameter_member_markers(functions, env, parameter, value, literal, None);
}

/// Record packed bounds for parameter selects and array queries.
fn insert_parameter_dimension_markers(
    functions: &const_functions::ConstantFunctions,
    env: &mut ConstEnv,
    parameter: &Parameter,
) {
    let name = parameter.name();
    if parameter.packed_ranges.is_empty() {
        return;
    }
    let Some(bounds) = parameter
        .packed_ranges
        .iter()
        .map(|range| {
            Some((
                eval_ast_const_expr(functions, range.left(), env)?,
                eval_ast_const_expr(functions, range.right(), env)?,
            ))
        })
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    let Ok(count) = i128::try_from(bounds.len()) else {
        return;
    };
    env.insert(parameter_dimensions_marker(name), count);
    for (index, (left, right)) in bounds.into_iter().enumerate() {
        env.insert(parameter_dimension_marker(name, index, "left"), left);
        env.insert(parameter_dimension_marker(name, index, "right"), right);
    }
    if let Some(depth) = parameter
        .signed_element_depth
        .and_then(|depth| i128::try_from(depth).ok())
    {
        env.insert(parameter_signed_element_marker(name), depth);
    }
}

/// The element of a packed parameter selected by constant `indices`, as a
/// sized literal: the remaining dimensions, signed when the element is of a
/// signed named type (IEEE 1800-2023 7.4.1). An index out of range gives X
/// bits (11.5.1).
pub(super) fn parameter_element_literal(
    name: &str,
    indices: &[i128],
    env: &ConstEnv,
) -> Option<String> {
    let (bounds, signed) = parameter_element_shape(name, indices, env)?;
    let fill = if dimensions::parameter_is_two_state_in_const_env(env, name) {
        '0'
    } else {
        'x'
    };
    packed_select_literal(&bounds, indices, signed, fill, || env.get(name).copied())
}

/// The bounds of the packed dimensions of the packed parameter `name`,
/// outermost first, and whether the element that `indices` select is of a
/// signed named type (IEEE 1800-2023 7.4.1), when `indices` select within
/// its dimensions.
fn parameter_element_shape(
    name: &str,
    indices: &[i128],
    env: &ConstEnv,
) -> Option<(Vec<(i128, i128)>, bool)> {
    let count = usize::try_from(*env.get(&parameter_dimensions_marker(name))?).ok()?;
    if indices.is_empty() || indices.len() > count {
        return None;
    }
    let bounds = (0..count)
        .map(|index| {
            Some((
                *env.get(&parameter_dimension_marker(name, index, "left"))?,
                *env.get(&parameter_dimension_marker(name, index, "right"))?,
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    let signed = env
        .get(&parameter_signed_element_marker(name))
        .is_some_and(|depth| usize::try_from(*depth).ok() == Some(indices.len()));
    Some((bounds, signed))
}

/// The number of packed dimensions of the parameter `name`, when `env`
/// publishes them.
pub(super) fn parameter_rank(name: &str, env: &ConstEnv) -> Option<usize> {
    usize::try_from(*env.get(&parameter_dimensions_marker(name))?).ok()
}

/// Where constant `indices` select in the packed parameter `name`, of any
/// width: the element's bits, from the least significant one, of its width
/// and sign, or `Err` of its width and sign when an index is out of range
/// (IEEE 1800-2023 7.4.1, 11.5.1).
pub(super) fn parameter_element_window(
    name: &str,
    indices: &[i128],
    env: &ConstEnv,
) -> Option<(Result<(usize, usize), usize>, bool)> {
    let (bounds, signed) = parameter_element_shape(name, indices, env)?;
    Some((packed_element_window(&bounds, indices)?, signed))
}

/// The bits that the constant packed `selects` make of the element that
/// `index` selects in the unpacked array parameter `name`, such as
/// `table_p[0][1]`, when its elements and their packed dimensions are
/// published: an unsigned literal of the remaining dimensions (IEEE 1800-2023
/// 11.8.1). An index out of range of either kind gives the bits of a
/// nonexistent entry: zero for a two-state element type and X otherwise
/// (Table 7-1, 11.5.1).
pub(super) fn array_element_select_literal(
    name: &str,
    index: i128,
    selects: &[i128],
    env: &ConstEnv,
) -> Option<String> {
    let dimensions = *env.get(&dimensions::parameter_element_marker(name, "packed"))?;
    let bounds = (0..dimensions)
        .map(|dimension| {
            Some((
                *env.get(&element_packed_marker(name, dimension, "left"))?,
                *env.get(&element_packed_marker(name, dimension, "right"))?,
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    let bounds = bounds.as_slice();
    let ty = env.get(&dimensions::parameter_element_marker(name, "type"))?;
    let width = usize::try_from(ty >> 2).ok()?;
    if selects.is_empty() || selects.len() > bounds.len() || packed_width(bounds) != Some(width) {
        return None;
    }
    array_element_field(
        name,
        index,
        packed_element_window(bounds, selects)?,
        false,
        ty & 2 != 0,
        env,
    )
}

/// The number of bits of packed dimensions `bounds`.
pub(super) fn packed_width(bounds: &[(i128, i128)]) -> Option<usize> {
    bounds.iter().try_fold(1usize, |acc, (left, right)| {
        acc.checked_mul(
            usize::try_from(left.abs_diff(*right))
                .ok()?
                .checked_add(1)?,
        )
    })
}

/// Where constant `indices` select in a value of packed dimensions `bounds`,
/// outermost first: the offset of the selected element's least significant
/// bit and its width, or `Err` of its width when an index is out of range.
fn packed_element_window(
    bounds: &[(i128, i128)],
    indices: &[i128],
) -> Option<Result<(usize, usize), usize>> {
    let element_width = packed_width(&bounds[indices.len()..])?;
    let mut offset = 0usize;
    for (position, index) in indices.iter().enumerate() {
        let (left, right) = bounds[position];
        if *index < left.min(right) || *index > left.max(right) {
            return Some(Err(element_width));
        }
        // The right bound is the least significant element.
        let from_right = usize::try_from(index.abs_diff(right)).ok()?;
        offset =
            offset.checked_add(from_right.checked_mul(packed_width(&bounds[position + 1..])?)?)?;
    }
    Some(Ok((offset, element_width)))
}

/// The bits that constant `indices` select in the value of packed dimensions
/// `bounds`, outermost first, that `value` gives, as a sized literal of the
/// remaining dimensions; an index out of range gives `fill` bits (IEEE
/// 1800-2023 11.5.1).
fn packed_select_literal(
    bounds: &[(i128, i128)],
    indices: &[i128],
    signed: bool,
    fill: char,
    value: impl FnOnce() -> Option<i128>,
) -> Option<String> {
    let total_width = packed_width(bounds)?;
    if total_width > 128 {
        return None;
    }
    let signing = if signed { "s" } else { "" };
    let (offset, element_width) = match packed_element_window(bounds, indices)? {
        Ok(window) => window,
        Err(element_width) => {
            return Some(format!(
                "{element_width}'{signing}b{}",
                fill.to_string().repeat(element_width)
            ));
        }
    };
    let mask = |width| {
        if width == 128 {
            u128::MAX
        } else {
            (1u128 << width) - 1
        }
    };
    let value = value()? as u128 & mask(total_width);
    let element = (value >> offset) & mask(element_width);
    Some(format!(
        "{element_width}'{signing}b{element:0element_width$b}"
    ))
}

pub(super) fn coerce_const_parameter_value(value: i128, width: usize, signed: bool) -> i128 {
    if width >= 128 {
        return value;
    }
    if width == 0 {
        return 0;
    }
    let mask = (1u128 << width) - 1;
    let bits = (value as u128) & mask;
    if signed && bits & (1u128 << (width - 1)) != 0 {
        (bits | !mask) as i128
    } else {
        bits as i128
    }
}

pub(super) fn enum_initializer_fits_base_type(
    value: i128,
    value_type: ExprType,
    base_type: ExprType,
) -> bool {
    // A same-width initializer may change its numeric interpretation when
    // the enum base has different signedness, but it does not lose any bits.
    if value_type.width <= base_type.width || base_type.width >= 128 {
        return true;
    }
    if base_type.width == 0 {
        return false;
    }
    if base_type.signed {
        let magnitude = 1i128 << (base_type.width - 1);
        (-magnitude..magnitude).contains(&value)
    } else if value < 0 {
        false
    } else if base_type.width >= 127 {
        true
    } else {
        value < (1i128 << base_type.width)
    }
}

/// IEEE 1800-2023 6.19: truncation may discard only zeros for an unsigned
/// base, or copies of the result's sign bit for a signed base.
fn enum_literal_fits_base_type(literal: &typecheck::IntegralLiteral, base: ExprType) -> bool {
    if literal.width <= base.width {
        return true;
    }
    if base.width == 0 {
        return false;
    }
    let extension = (num_bigint::BigUint::from(1u8) << (literal.width - base.width))
        - num_bigint::BigUint::from(1u8);
    let expected = if base.signed && literal.value.bit((base.width - 1) as u64) {
        extension
    } else {
        Default::default()
    };
    (&literal.value >> base.width) == expected
}

/// Collect enum member constants declared in the module. Native
/// initializer nodes may reference preceding members;
/// implicit successors and type coercion retain the existing semantic kernel.
pub(super) fn enum_member_constants_from_scope(
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    base_const_env: &ConstEnv,
    type_aliases: &TypeAliases,
    parameter_overrides: &HashMap<String, ConstExpr>,
) -> Result<EnumMemberConstants, AnalyzerError> {
    let items = syntax_tree.body_membership()?;
    enum_member_constants_from_items(
        syntax_tree,
        session,
        &items,
        base_const_env,
        type_aliases,
        parameter_overrides,
        None,
    )
}

/// An inline enum introduces its member names in the declaring scope.
/// A function result belongs to that scope, while the formals are local
/// to the subroutine (6.19, 13.4).
pub(super) fn inline_enum(
    native: &celox_sv_syntax::Declarations,
    id: celox_sv_syntax::BodyItemId,
) -> Option<(
    celox_sv_syntax::TypeId,
    Option<celox_sv_syntax::TypeAliasId>,
)> {
    use celox_sv_syntax::{BodyItemKind, DataDeclaration, DataTypeKind, TypeAliasTarget};
    let (data_type, alias) = match native.body_item(id).kind {
        BodyItemKind::TypeAlias(alias) => {
            let TypeAliasTarget::DataType(id) = native.type_alias(alias).target else {
                return None;
            };
            (id, Some(alias))
        }
        BodyItemKind::Data(id) => match native.data_declaration(id) {
            DataDeclaration::Variables(declaration) | DataDeclaration::Constructed(declaration) => {
                (declaration.data_type, None)
            }
            DataDeclaration::Unconverted(_) => return None,
        },
        BodyItemKind::Subroutine(id) if native.subroutine(id).scope.is_empty() => {
            (native.subroutine(id).return_type?, None)
        }
        BodyItemKind::Dpi(id) => (native.dpi_declaration(id).return_type?, None),
        _ => return None,
    };
    matches!(native.data_type(data_type).kind, DataTypeKind::Enum { .. })
        .then_some((data_type, alias))
}

pub(super) fn enum_member_constants_from_items(
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    declarations: &[celox_sv_syntax::BodyItemId],
    base_const_env: &ConstEnv,
    type_aliases: &TypeAliases,
    parameter_overrides: &HashMap<String, ConstExpr>,
    generate_scope: Option<&str>,
) -> Result<EnumMemberConstants, AnalyzerError> {
    use celox_sv_syntax::{BodyItemKind, DataTypeKind};
    let native = syntax_tree.declarations();
    let enum_type = |id| inline_enum(native, id);
    // The module or generate scope binds the complete parameter list.
    // Only the prefix preceding an enum can contribute to its members.
    let Some(last_enum) = declarations.iter().rposition(|id| enum_type(*id).is_some()) else {
        return Ok(EnumMemberConstants::default());
    };
    let mut constants = EnumMemberConstants::default();
    let mut eval_env = base_const_env.clone();
    let mut resolved_type_aliases = type_aliases.clone();
    let mut parameters = Vec::new();
    let no_overrides = HashMap::default();
    for &id in &declarations[..=last_enum] {
        if let BodyItemKind::Parameter(_) = native.body_item(id).kind {
            let authored = ownership::body(id, syntax_tree)?;
            let local = body_parameters_are_local(syntax_tree)
                || authored.first().is_some_and(|parameter| parameter.local);
            parameters_from_native(
                &authored,
                syntax_tree,
                session,
                &mut parameters,
                local,
                &eval_env,
                &resolved_type_aliases,
                if local {
                    &no_overrides
                } else {
                    parameter_overrides
                },
            )?;
            extend_const_env_with_parameters(syntax_tree, session, &mut eval_env, &parameters);
            resolved_type_aliases = types::type_aliases_from_body_with_env(
                syntax_tree,
                session,
                declarations,
                &eval_env,
                &resolved_type_aliases,
                generate_scope,
            )?;
            continue;
        }
        let Some((id, alias)) = enum_type(id) else {
            continue;
        };
        // Resolve the base before these members can shadow an enclosing
        // parameter used in its bounds (6.19, 27.4).
        let declared = match alias {
            Some(alias) => {
                let name = instances::normalize_identifier(&native.type_alias(alias).name.spelling);
                resolved_type_aliases.get(&name).cloned()
            }
            None => type_binding::bind(
                id,
                syntax_tree,
                session,
                &PackedDimensions::new(HashMap::default(), &eval_env, &resolved_type_aliases),
            )?,
        };
        let binding = match declared.as_ref() {
            Some(declared) => enum_constant_type(
                syntax_tree,
                session,
                id,
                declared,
                &eval_env,
                &resolved_type_aliases,
            )?,
            None => None,
        };
        enum_members_of(
            syntax_tree,
            session,
            id,
            &mut eval_env,
            &resolved_type_aliases,
            &mut constants,
        )?;
        if let Some(binding) = binding
            && let DataTypeKind::Enum { items, .. } = &native.data_type(id).kind
        {
            for item in items {
                constants.declarations.insert(
                    instances::normalize_identifier(&item.name.spelling),
                    binding.clone(),
                );
            }
        }
        // A later typedef may use a cast or range that depends on this
        // enum's members. Rebuild aliases from the enriched environment
        // before resolving a subsequent enum base through that typedef.
        resolved_type_aliases = types::type_aliases_from_body_with_env(
            syntax_tree,
            session,
            declarations,
            &eval_env,
            &resolved_type_aliases,
            generate_scope,
        )?;
    }
    Ok(constants)
}

/// Add the members of enumeration declaration `id` to `constants`, with
/// their values, types and literals, and to `eval_env` with their type
/// markers, after checking its initializers (IEEE 1800-2023 6.19).
pub(super) fn enum_members_of(
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: celox_sv_syntax::TypeId,
    eval_env: &mut ConstEnv,
    resolved_type_aliases: &TypeAliases,
    constants: &mut EnumMemberConstants,
) -> Result<(), AnalyzerError> {
    use celox_sv_syntax::DataTypeKind;
    let native = syntax_tree.declarations();
    let DataTypeKind::Enum { base, items } = &native.data_type(id).kind else {
        return Ok(());
    };
    let member_base = match base {
        Some(id) => type_binding::enum_constant_base(
            *id,
            syntax_tree,
            session,
            &*eval_env,
            resolved_type_aliases,
        )?,
        None => type_binding::builtin_type("int", None),
    }
    .ok_or_else(|| unsupported("enum base type"))?;
    type_binding::binding::validate_enum_initializers(
        id,
        native,
        syntax_tree,
        session,
        &PackedDimensions::new(HashMap::default(), &*eval_env, resolved_type_aliases),
        &member_base,
        false,
    )?;
    let member_type = expr_type_from_type(&syntax_tree.functions, &member_base, &*eval_env)
        .ok_or_else(|| unsupported("enum base type"))?;
    let mut next_enum_value = 0i128;
    let mut previous_literal: Option<typecheck::IntegralLiteral> = None;
    for new in items {
        let name = instances::normalize_identifier(&new.name.spelling);
        if constants.types.contains_key(&name) {
            return types::invalid_enumeration(format!("duplicate enumeration member `{name}`"));
        }
        if !new.dimensions.is_empty() {
            return Err(unsupported(format!("ranged enum member `{name}`")));
        }
        let value = match new.value {
            Some(id) => constant_binding::expression(
                id,
                syntax_tree.declarations(),
                syntax_tree,
                session,
                &*eval_env,
                resolved_type_aliases,
            )?
            .ok_or_else(|| unsupported(format!("enum member `{name}` value")))?,
            // An unvalued member follows its predecessor (the first is 0).
            None => {
                if let Some(mut previous) = previous_literal.take() {
                    if previous.mask != Default::default() {
                        return Err(unsupported(format!(
                            "enum member `{name}` cannot implicitly increment an X/Z value"
                        )));
                    }
                    let magnitude_bits = member_type.width - usize::from(member_type.signed);
                    let maximum = (num_bigint::BigUint::from(1u8) << magnitude_bits)
                        - num_bigint::BigUint::from(1u8);
                    if previous.value == maximum {
                        return Err(unsupported(format!(
                            "enum member `{name}` cannot increment the maximum base value"
                        )));
                    }
                    previous.value += 1u8;
                    ConstExpr::Literal(resize_integral_literal_for_cast(
                        previous,
                        member_type.width,
                        member_type.signed,
                    ))
                } else {
                    ConstExpr::Literal(format_typed_parameter_literal(
                        next_enum_value,
                        member_type.width,
                        member_type.signed,
                    ))
                }
            }
        };
        let value = match value {
            ConstExpr::Literal(literal) => ConstExpr::Literal(
                resize_unbased_fill_literal_for_cast(
                    &literal,
                    member_type.width,
                    member_type.signed,
                )
                .or_else(|| {
                    typecheck::unsized_based_xz_extension(&literal).and_then(|_| {
                        let resized = typecheck::parse_integral_literal_for_width(
                            &literal,
                            Some(member_type.width),
                        )?;
                        Some(resize_integral_literal_for_cast(
                            resized,
                            member_type.width,
                            member_type.signed,
                        ))
                    })
                })
                .unwrap_or(literal),
            ),
            value => value,
        };
        // The numeric environment cannot represent X/Z. Substitute earlier
        // enumerators from their literal expressions before evaluating this one.
        let substituted = substitute_expr_constants_with_parameter_literals(
            syntax_tree,
            session,
            const_expr_to_expr(value.clone()),
            eval_env,
            &constants.exprs,
        );
        let value = expr_to_const(session, substituted).unwrap_or(value);
        let number = eval_ast_const_expr(&syntax_tree.functions, &value, &*eval_env);
        if let Some(literal) =
            typecheck::eval_const_integral_literal_with_lookup(&value, eval_env, &|name| {
                dimensions::parameter_type_from_const_env(eval_env, name)
                    .map(|ty| (ty.width, ty.signed))
            })
            && (literal.mask != Default::default() || number.is_none())
        {
            if literal.mask == Default::default()
                && !enum_literal_fits_base_type(&literal, member_type)
            {
                return Err(unsupported(format!(
                    "enum member `{name}` value does not fit its base type"
                )));
            }
            // Substitution of a wide predecessor may reveal an X/Z value
            // that signature-time initializer validation could not resolve.
            if literal.mask != Default::default()
                && (base.is_none() || matches!(member_base.kind, TypeKind::Bit | TypeKind::Chandle))
            {
                return Err(unsupported(format!(
                    "enum member `{name}` X/Z value requires an explicit four-state base type"
                )));
            }
            // The numeric environment cannot represent X/Z or large known
            // values. Preserve their full literal for subsequent references.
            let literal =
                resize_integral_literal_for_cast(literal, member_type.width, member_type.signed);
            previous_literal = typecheck::parse_integral_literal(&literal);
            eval_env.remove(&name);
            insert_parameter_type_markers(eval_env, &name, member_type);
            constants.types.insert(name.clone(), member_type);
            constants.exprs.insert(name, Expr::Literal(literal));
            continue;
        }
        let value_type =
            infer_const_expr_type_with_functions(&syntax_tree.functions, &value, eval_env)
                .ok_or_else(|| {
                    AnalyzerError::Unsupported(format!("enum member `{name}` value type"))
                })?;
        let number = number.ok_or_else(|| {
            AnalyzerError::Unsupported(format!("unresolved enum member `{name}` value"))
        })?;
        if !enum_initializer_fits_base_type(number, value_type, member_type) {
            return Err(AnalyzerError::Unsupported(format!(
                "enum member `{name}` value does not fit its base type"
            )));
        }
        let number = coerce_const_parameter_value(number, member_type.width, member_type.signed);
        next_enum_value = number.wrapping_add(1);
        previous_literal = None;
        constants.numbers.insert(name.clone(), number);
        eval_env.insert(name.clone(), number);
        insert_parameter_type_markers(eval_env, &name, member_type);
        constants.types.insert(name.clone(), member_type);
        constants.exprs.insert(
            name,
            Expr::Literal(format_typed_parameter_literal(
                number,
                member_type.width,
                member_type.signed,
            )),
        );
    }
    Ok(())
}

pub(super) fn parameter_value_env(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    parameters: &[Parameter],
    const_env: &ConstEnv,
) -> HashMap<String, Expr> {
    parameter_value_env_filtered(tree, session, parameters, const_env, None)
}

/// Materialize only referenced values and their initializer dependencies.
/// Preserve the full declaration-order type prefix, including unused parameters.
pub(super) fn parameter_value_env_for_references(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    parameters: &[Parameter],
    const_env: &ConstEnv,
    references: &HashSet<String>,
) -> HashMap<String, Expr> {
    let mut needed: HashSet<String> = parameters
        .iter()
        .filter(|parameter| references.contains(parameter.name()))
        .map(|parameter| parameter.name().to_string())
        .collect();
    if needed.is_empty() {
        return HashMap::default();
    }
    if needed.iter().all(|name| const_env.contains_key(name)) {
        return parameter_value_env_filtered(tree, session, parameters, const_env, Some(&needed));
    }
    // Include all declarations of a name so the projection preserves even
    // repeated-name prefixes used during preliminary collection.
    let mut by_name: HashMap<&str, Vec<&Parameter>> = HashMap::default();
    for parameter in parameters {
        by_name.entry(parameter.name()).or_default().push(parameter);
    }
    let mut pending: Vec<_> = needed.iter().cloned().collect();
    while let Some(name) = pending.pop() {
        // The original value environment uses an inherited number directly.
        // Its initializer's values are not needed; types are handled below.
        if const_env.contains_key(&name) {
            continue;
        }
        let Some(declarations) = by_name.get(name.as_str()) else {
            continue;
        };
        for parameter in declarations {
            let mut expressions: Vec<_> = parameter.value().into_iter().collect();
            while let Some(expr) = expressions.pop() {
                match expr {
                    ConstExpr::Ident(name) => {
                        if by_name.contains_key(name.as_str()) && needed.insert(name.clone()) {
                            pending.push(name.clone());
                        }
                    }
                    ConstExpr::SelectRange { expr, msb, lsb, .. } => {
                        expressions.extend([&**expr, &**msb, &**lsb]);
                    }
                    ConstExpr::Select { expr, bit } => {
                        expressions.push(expr);
                        expressions.push(bit);
                    }
                    ConstExpr::Function { args, .. } => expressions.extend(args),
                    ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => {
                        expressions.push(expr)
                    }
                    ConstExpr::Binary { left, right, .. } => {
                        expressions.push(left);
                        expressions.push(right);
                    }
                    ConstExpr::Mux {
                        condition,
                        then_expr,
                        else_expr,
                    } => {
                        expressions.push(condition);
                        expressions.push(then_expr);
                        expressions.push(else_expr);
                    }
                    ConstExpr::Literal(_) => {}
                }
            }
        }
    }
    parameter_value_env_filtered(tree, session, parameters, const_env, Some(&needed))
}

fn parameter_value_env_filtered(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    parameters: &[Parameter],
    const_env: &ConstEnv,
    needed: Option<&HashSet<String>>,
) -> HashMap<String, Expr> {
    let mut values = HashMap::default();
    let mut parameter_types = HashMap::default();
    let own: HashSet<&str> = parameters.iter().map(Parameter::name).collect();
    for parameter in parameters {
        if let Some(kind) = parameter.floating {
            if let Some(value) = parameter
                .value()
                .and_then(|value| real_literal(value, kind, &tree.functions, const_env, &values))
            {
                values.insert(parameter.name.clone(), value);
            }
            continue;
        }
        if parameter.value().is_none() {
            continue;
        }
        if parameter
            .value()
            .is_some_and(|value| is_unbounded(value, const_env))
        {
            if needed.is_none_or(|needed| needed.contains(parameter.name())) {
                #[cfg(test)]
                PARAMETER_VALUE_MATERIALIZATIONS.with(|count| count.set(count.get() + 1));
                values.insert(parameter.name().to_string(), Expr::Literal("$".into()));
            }
            continue;
        }
        // Earlier parameters of this scope live in `parameter_types`; constants
        // imported from packages (including four-state literals absent from the
        // numeric map) carry their width/sign markers in `const_env` (6.20.2).
        let inferred_type = parameter.value().and_then(|value| {
            infer_parameter_value_type_with(value, parameter.has_declared_type, &|name| {
                parameter_types.get(name).copied().or_else(|| {
                    (!own.contains(name))
                        .then(|| dimensions::parameter_type_from_const_env(const_env, name))
                        .flatten()
                })
            })
        });
        let width = parameter
            .declared_width
            .or(inferred_type.map(|r#type| r#type.width));
        let signed = parameter
            .declared_signed
            .or(inferred_type.map(|r#type| r#type.signed))
            .unwrap_or(false);
        if let Some(width) = width {
            parameter_types.insert(parameter.name().to_string(), ExprType { width, signed });
        }

        if needed.is_some_and(|needed| !needed.contains(parameter.name())) {
            continue;
        }
        #[cfg(test)]
        PARAMETER_VALUE_MATERIALIZATIONS.with(|count| count.set(count.get() + 1));

        let mut value = if let Some(value) = const_env.get(parameter.name()).copied() {
            let resolved = width
                .map(|width| ExprType { width, signed })
                .or_else(|| dimensions::parameter_type_from_const_env(const_env, parameter.name()));
            if let Some(ExprType { width, signed }) = resolved {
                Expr::Literal(format_typed_parameter_literal(value, width, signed))
            } else if value.is_negative() {
                let width = (128 - (!value as u128).leading_zeros() as usize + 1).max(32);
                let mask = if width == 128 {
                    u128::MAX
                } else {
                    (1u128 << width) - 1
                };
                Expr::Literal(format!("{width}'sd{}", (value as u128) & mask))
            } else if let Some(ConstExpr::Literal(literal)) = parameter.value() {
                Expr::Literal(literal.clone())
            } else {
                Expr::Literal(value.to_string())
            }
        } else if let Some(value) = parameter.value().cloned() {
            let value =
                substitute_typed_parameter_literals_with_lookup(value, const_env, &|name| {
                    parameter_types.get(name).copied().or_else(|| {
                        (!own.contains(name))
                            .then(|| dimensions::parameter_type_from_const_env(const_env, name))
                            .flatten()
                    })
                });
            let value = replace_oob_const_selects_with_unknown(tree, value, const_env);
            let value = substitute_expr_constants_with_parameter_literals(
                tree,
                session,
                const_expr_to_expr(value),
                const_env,
                &values,
            );
            if let Some(width) = width {
                match value {
                    Expr::Literal(literal) => {
                        let resized = resize_unbased_fill_literal_for_cast(&literal, width, signed)
                            .or_else(|| {
                                typecheck::parse_integral_literal_for_width(&literal, Some(width))
                                    .map(|literal| {
                                        resize_integral_literal_for_cast(literal, width, signed)
                                    })
                            });
                        resized.map_or_else(
                            || Expr::Resize {
                                expr: Box::new(Expr::Literal(literal)),
                                width,
                                signed,
                            },
                            Expr::Literal,
                        )
                    }
                    value => Expr::Resize {
                        expr: Box::new(value),
                        width,
                        signed,
                    },
                }
            } else {
                value
            }
        } else {
            continue;
        };
        if parameter.declared_is_2state {
            value = Expr::Unary {
                op: UnaryOp::ToTwoState,
                expr: Box::new(value),
            };
        }
        value = fold_const_integral_expr_preserving_mask(tree, session, value, const_env);
        values.insert(parameter.name().to_string(), value);
    }
    values
}

fn replace_oob_const_selects_with_unknown(
    tree: &AnalysisContext<'_>,
    expr: ConstExpr,
    const_env: &ConstEnv,
) -> ConstExpr {
    let functions = &tree.functions;
    match expr {
        ConstExpr::SelectRange {
            expr,
            msb,
            lsb,
            signed,
        } => ConstExpr::SelectRange {
            expr: Box::new(replace_oob_const_selects_with_unknown(
                tree, *expr, const_env,
            )),
            msb: Box::new(replace_oob_const_selects_with_unknown(
                tree, *msb, const_env,
            )),
            lsb: Box::new(replace_oob_const_selects_with_unknown(
                tree, *lsb, const_env,
            )),
            signed,
        },
        ConstExpr::Select { expr, bit } => {
            let expr = replace_oob_const_selects_with_unknown(tree, *expr, const_env);
            let bit = replace_oob_const_selects_with_unknown(tree, *bit, const_env);
            let (two_state, literal) = match &expr {
                ConstExpr::Unary {
                    op: UnaryOp::ToTwoState,
                    expr,
                } => match expr.as_ref() {
                    ConstExpr::Literal(literal) => (true, Some(literal)),
                    _ => (false, None),
                },
                ConstExpr::Literal(literal) => (false, Some(literal)),
                _ => (false, None),
            };
            if let Some(literal) = literal
                && let Some(width) =
                    typecheck::parse_integral_literal(literal).map(|literal| literal.width)
                && match eval_ast_const_expr(functions, &bit, const_env) {
                    Some(bit_index) => {
                        usize::try_from(bit_index).map_or(true, |bit_index| bit_index >= width)
                    }
                    None => const_expr_contains_unknown_literal(&bit),
                }
            {
                ConstExpr::Literal(if two_state { "1'b0" } else { "1'bx" }.to_string())
            } else {
                ConstExpr::Select {
                    expr: Box::new(expr),
                    bit: Box::new(bit),
                }
            }
        }
        ConstExpr::Function { callee, args, site } => ConstExpr::Function {
            callee,
            site,
            args: args
                .into_iter()
                .map(|arg| replace_oob_const_selects_with_unknown(tree, arg, const_env))
                .collect(),
        },
        ConstExpr::Resize {
            expr,
            width,
            signed,
        } => ConstExpr::Resize {
            expr: Box::new(replace_oob_const_selects_with_unknown(
                tree, *expr, const_env,
            )),
            width,
            signed,
        },
        ConstExpr::Unary { op, expr } => ConstExpr::Unary {
            op,
            expr: Box::new(replace_oob_const_selects_with_unknown(
                tree, *expr, const_env,
            )),
        },
        ConstExpr::Binary { left, op, right } => ConstExpr::Binary {
            left: Box::new(replace_oob_const_selects_with_unknown(
                tree, *left, const_env,
            )),
            op,
            right: Box::new(replace_oob_const_selects_with_unknown(
                tree, *right, const_env,
            )),
        },
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => ConstExpr::Mux {
            condition: Box::new(replace_oob_const_selects_with_unknown(
                tree, *condition, const_env,
            )),
            then_expr: Box::new(replace_oob_const_selects_with_unknown(
                tree, *then_expr, const_env,
            )),
            else_expr: Box::new(replace_oob_const_selects_with_unknown(
                tree, *else_expr, const_env,
            )),
        },
        ConstExpr::Ident(name) => ConstExpr::Ident(name),
        ConstExpr::Literal(value) => ConstExpr::Literal(value),
    }
}

fn const_expr_contains_unknown_literal(expr: &ConstExpr) -> bool {
    match expr {
        ConstExpr::Literal(literal) => typecheck::parse_integral_literal(literal)
            .is_some_and(|literal| literal.mask != Default::default()),
        ConstExpr::Ident(_) => false,
        ConstExpr::SelectRange { expr, msb, lsb, .. } => {
            const_expr_contains_unknown_literal(expr)
                || const_expr_contains_unknown_literal(msb)
                || const_expr_contains_unknown_literal(lsb)
        }
        ConstExpr::Select { expr, bit } => {
            const_expr_contains_unknown_literal(expr) || const_expr_contains_unknown_literal(bit)
        }
        ConstExpr::Function { args, .. } => args.iter().any(const_expr_contains_unknown_literal),
        ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => {
            const_expr_contains_unknown_literal(expr)
        }
        ConstExpr::Binary { left, right, .. } => {
            const_expr_contains_unknown_literal(left) || const_expr_contains_unknown_literal(right)
        }
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            const_expr_contains_unknown_literal(condition)
                || const_expr_contains_unknown_literal(then_expr)
                || const_expr_contains_unknown_literal(else_expr)
        }
    }
}

pub(super) fn const_expr_to_expr(expr: ConstExpr) -> Expr {
    match expr {
        ConstExpr::Literal(value) => Expr::Literal(value),
        ConstExpr::Ident(name) => Expr::Ident(name),
        ConstExpr::SelectRange {
            expr,
            msb,
            lsb,
            signed,
        } => Expr::Select {
            expr: Box::new(const_expr_to_expr(*expr)),
            msb: *msb,
            lsb: *lsb,
            signed,
        },
        ConstExpr::Select { expr, bit } => Expr::Select {
            expr: Box::new(const_expr_to_expr(*expr)),
            msb: (*bit).clone(),
            lsb: *bit,
            signed: false,
        },
        ConstExpr::Resize {
            expr,
            width,
            signed,
        } => Expr::Resize {
            expr: Box::new(const_expr_to_expr(*expr)),
            width,
            signed,
        },
        ConstExpr::Function { callee, args, .. } => Expr::Call {
            arg_order: Vec::new(),
            callee,
            args: args
                .into_iter()
                .map(|arg| Some(const_expr_to_expr(arg)))
                .collect(),
        },
        ConstExpr::Unary { op, expr } => Expr::Unary {
            op,
            expr: Box::new(const_expr_to_expr(*expr)),
        },
        ConstExpr::Binary { left, op, right } => Expr::Binary {
            left: Box::new(const_expr_to_expr(*left)),
            op,
            right: Box::new(const_expr_to_expr(*right)),
        },
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => Expr::Mux {
            condition: Box::new(const_expr_to_expr(*condition)),
            then_expr: Box::new(const_expr_to_expr(*then_expr)),
            else_expr: Box::new(const_expr_to_expr(*else_expr)),
        },
    }
}

pub(super) fn substitute_typed_parameter_literals(
    expr: ConstExpr,
    constants: &ConstEnv,
    parameter_types: &HashMap<String, ExprType>,
) -> ConstExpr {
    substitute_typed_parameter_literals_with_lookup(expr, constants, &|name| {
        parameter_types.get(name).copied()
    })
}

pub(super) fn substitute_typed_parameter_literals_with_lookup(
    mut expr: ConstExpr,
    constants: &ConstEnv,
    parameter_types: &impl Fn(&str) -> Option<ExprType>,
) -> ConstExpr {
    let literal_for = |name: &str| {
        let (Some(value), Some(ty)) = (constants.get(name), parameter_types(name)) else {
            return None;
        };
        Some(ConstExpr::Literal(format_typed_parameter_literal(
            *value, ty.width, ty.signed,
        )))
    };
    expr.rewrite(&mut |node| match node {
        ConstExpr::Select { expr, .. } | ConstExpr::SelectRange { expr, .. } => {
            if let ConstExpr::Ident(name) = expr.as_ref()
                && dimensions::parameter_is_two_state_in_const_env(constants, name)
                && let Some(literal) = literal_for(name)
            {
                **expr = ConstExpr::Unary {
                    op: UnaryOp::ToTwoState,
                    expr: Box::new(literal),
                };
            }
            false
        }
        ConstExpr::Ident(name) => {
            if let Some(literal) = literal_for(name) {
                *node = literal;
            }
            true
        }
        ConstExpr::Function {
            callee: Callee::System(SystemFunction::Isunbounded),
            args,
            ..
        } => {
            // Even unresolved calls need their original parameter name.
            if let [ConstExpr::Ident(parameter)] = args.as_slice()
                && let Some(value) = constants.get(&unbounded_parameter_marker(parameter))
            {
                *node = ConstExpr::Literal(format!("1'b{}", usize::from(*value == 1)));
            }
            true
        }
        _ => false,
    });
    expr
}

/// The value of unpacked array parameter `name` whose elements are
/// constants of `constants` (see [`element_markers`]), as one literal of
/// its elements with the element of the left bound least significant: how
/// a constant function holds such an array when it receives it.
pub(super) fn array_parameter_literal(name: &str, constants: &ConstEnv) -> Option<String> {
    let count =
        usize::try_from(*constants.get(&dimensions::parameter_elements_marker(name))?).ok()?;
    let r#type = *constants.get(&dimensions::parameter_element_marker(name, "type"))?;
    let width = usize::try_from(r#type >> 2).ok()?;
    array_storage_literal(
        name,
        0,
        width.checked_mul(count)?,
        false,
        r#type & 2 != 0,
        constants,
    )
}

/// `value` with each argument of a constant function call that names an
/// unpacked array parameter with constant elements replaced by the literal
/// of the array (IEEE 1800-2023 13.4.3): the function receives the array by
/// value, such as OpenTitan's `max_info_pages(InfoTypeSize)`.
pub(super) fn substitute_array_parameter_arguments(
    value: ConstExpr,
    constants: &ConstEnv,
) -> ConstExpr {
    let recurse =
        |expr: Box<ConstExpr>| Box::new(substitute_array_parameter_arguments(*expr, constants));
    match value {
        ConstExpr::Function { callee, args, site } => ConstExpr::Function {
            callee,
            args: args
                .into_iter()
                .map(|arg| match arg {
                    ConstExpr::Ident(name) => array_parameter_literal(&name, constants)
                        .map_or(ConstExpr::Ident(name), ConstExpr::Literal),
                    arg => substitute_array_parameter_arguments(arg, constants),
                })
                .collect(),
            site,
        },
        ConstExpr::Ident(_) | ConstExpr::Literal(_) => value,
        ConstExpr::Select { expr, bit } => ConstExpr::Select {
            expr: recurse(expr),
            bit: recurse(bit),
        },
        ConstExpr::SelectRange {
            expr,
            msb,
            lsb,
            signed,
        } => ConstExpr::SelectRange {
            expr: recurse(expr),
            msb: recurse(msb),
            lsb: recurse(lsb),
            signed,
        },
        ConstExpr::Resize {
            expr,
            width,
            signed,
        } => ConstExpr::Resize {
            expr: recurse(expr),
            width,
            signed,
        },
        ConstExpr::Unary { op, expr } => ConstExpr::Unary {
            op,
            expr: recurse(expr),
        },
        ConstExpr::Binary { left, op, right } => ConstExpr::Binary {
            left: recurse(left),
            op,
            right: recurse(right),
        },
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => ConstExpr::Mux {
            condition: recurse(condition),
            then_expr: recurse(then_expr),
            else_expr: recurse(else_expr),
        },
    }
}

pub(super) fn infer_const_expr_type(
    expr: &ConstExpr,
    parameter_types: &HashMap<String, ExprType>,
) -> Option<ExprType> {
    infer_const_expr_type_inner(
        expr,
        &|name| parameter_types.get(name).copied(),
        None,
        false,
    )
}

/// [`infer_const_expr_type`] with parameter types looked up in `const_env`
/// and constant function calls resolved against `functions`
/// (IEEE 1800-2023 13.4.3).
pub(super) fn infer_const_expr_type_with_functions(
    functions: &const_functions::ConstantFunctions,
    expr: &ConstExpr,
    const_env: &ConstEnv,
) -> Option<ExprType> {
    infer_const_expr_type_inner(
        expr,
        &|name| dimensions::parameter_type_from_const_env(const_env, name),
        Some(&|name| functions.return_type(name, const_env)),
        false,
    )
}

// Only the bounded proof may infer a logical result without resolving its
// opaque skipped operands. Ordinary type queries must resolve both operands.
fn infer_const_expr_type_inner(
    expr: &ConstExpr,
    parameter_types: &dyn Fn(&str) -> Option<ExprType>,
    function_types: Option<&dyn Fn(&str) -> Option<ExprType>>,
    bounded_proof: bool,
) -> Option<ExprType> {
    match expr {
        ConstExpr::Literal(literal) => {
            let literal = typecheck::parse_integral_literal(literal)?;
            Some(ExprType {
                width: literal.width,
                signed: literal.signed,
            })
        }
        ConstExpr::Ident(name) => parameter_types(name),
        ConstExpr::SelectRange {
            msb, lsb, signed, ..
        } => Some(ExprType {
            width: typecheck::select_range_width(msb, lsb, &ConstEnv::default())?,
            signed: *signed,
        }),
        ConstExpr::Resize { width, signed, .. } => Some(ExprType {
            width: *width,
            signed: *signed,
        }),
        ConstExpr::Select { .. } => Some(ExprType {
            width: 1,
            signed: false,
        }),
        ConstExpr::Function {
            callee: Callee::System(function),
            args,
            ..
        } => match function {
            SystemFunction::Signed | SystemFunction::Unsigned => {
                let [arg] = args.as_slice() else { return None };
                let mut ty = infer_const_expr_type_inner(
                    arg,
                    parameter_types,
                    function_types,
                    bounded_proof,
                )?;
                ty.signed = *function == SystemFunction::Signed;
                Some(ty)
            }
            function => function
                .result_type()
                .map(|(width, signed)| ExprType { width, signed }),
        },
        ConstExpr::Function {
            callee: Callee::Subroutine(name),
            ..
        } => function_types.and_then(|lookup| lookup(name)),
        ConstExpr::Function { .. } => None,
        ConstExpr::Unary { op, expr } => {
            let operand =
                infer_const_expr_type_inner(expr, parameter_types, function_types, bounded_proof)?;
            if matches!(
                op,
                UnaryOp::LogicNot | UnaryOp::RedAnd | UnaryOp::RedOr | UnaryOp::RedXor
            ) {
                Some(ExprType {
                    width: 1,
                    signed: false,
                })
            } else {
                Some(operand)
            }
        }
        ConstExpr::Binary { left, op, right } => {
            if bounded_proof && matches!(op, BinaryOp::LogicAnd | BinaryOp::LogicOr) {
                return Some(ExprType {
                    width: 1,
                    signed: false,
                });
            }
            let left =
                infer_const_expr_type_inner(left, parameter_types, function_types, bounded_proof)?;
            let right =
                infer_const_expr_type_inner(right, parameter_types, function_types, bounded_proof)?;
            match op {
                BinaryOp::LogicAnd
                | BinaryOp::LogicOr
                | BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::EqCase
                | BinaryOp::NeCase
                | BinaryOp::EqWildcard
                | BinaryOp::NeWildcard
                | BinaryOp::Lt
                | BinaryOp::Le
                | BinaryOp::Gt
                | BinaryOp::Ge => Some(ExprType {
                    width: 1,
                    signed: false,
                }),
                BinaryOp::Shl | BinaryOp::Shr | BinaryOp::Sar | BinaryOp::Pow => Some(left),
                _ => Some(ExprType {
                    width: left.width.max(right.width),
                    signed: left.signed && right.signed,
                }),
            }
        }
        ConstExpr::Mux {
            then_expr,
            else_expr,
            ..
        } => {
            let then_type = infer_const_expr_type_inner(
                then_expr,
                parameter_types,
                function_types,
                bounded_proof,
            )?;
            let else_type = infer_const_expr_type_inner(
                else_expr,
                parameter_types,
                function_types,
                bounded_proof,
            )?;
            Some(ExprType {
                width: then_type.width.max(else_type.width),
                signed: then_type.signed && else_type.signed,
            })
        }
    }
}

pub(super) fn infer_parameter_value_type(
    value: &ConstExpr,
    has_declared_type: bool,
    parameter_types: &HashMap<String, ExprType>,
) -> Option<ExprType> {
    infer_parameter_value_type_with(value, has_declared_type, &|name| {
        parameter_types.get(name).copied()
    })
}

fn infer_parameter_value_type_with(
    value: &ConstExpr,
    has_declared_type: bool,
    parameter_type: &dyn Fn(&str) -> Option<ExprType>,
) -> Option<ExprType> {
    if !has_declared_type
        && let ConstExpr::Literal(literal) = value
        && matches!(
            literal.trim(),
            "'0" | "'1" | "'x" | "'X" | "'z" | "'Z" | "'?"
        )
    {
        Some(ExprType {
            width: 1,
            signed: false,
        })
    } else {
        infer_const_expr_type_inner(value, parameter_type, None, false)
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static PARAMETER_VALUE_MATERIALIZATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static DECLARATION_ENV_COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static MEMBER_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static PARAMETER_BINDINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static LITERAL_ENV_COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static LITERAL_RESOLUTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests;

/// Resolve real parameter expressions without passing IEEE payloads through integer arithmetic.
pub(super) fn real_literal(
    expr: &ConstExpr,
    kind: TypeKind,
    functions: &const_functions::ConstantFunctions,
    constants: &ConstEnv,
    literals: &HashMap<String, Expr>,
) -> Option<Expr> {
    let expanded = substitute_expr_idents(const_expr_to_expr(expr.clone()), literals);
    let expr = expr_to_const(&mut Session::default(), expanded)?;
    let value = typecheck::eval_real_const_expr(
        &expr,
        &const_functions::Environment {
            constants,
            functions,
        },
    )?;
    let value = if kind == TypeKind::Shortreal {
        f64::from(value as f32)
    } else {
        value
    };
    Some(real_value_literal(value))
}

pub(super) fn real_value_literal(value: f64) -> Expr {
    if value.is_finite() {
        Expr::Literal(format!("{value:?}"))
    } else {
        Expr::Call {
            callee: Callee::System(SystemFunction::Bitstoreal),
            args: vec![Some(Expr::Literal(format!("64'h{:x}", value.to_bits())))],
            arg_order: Vec::new(),
        }
    }
}

/// The resolved scalar type of the constants declared by this native enum.
/// Its base bounds and nominal declaration are retained independently of the
/// numeric value, and of any array dimensions surrounding the enum typedef.
pub(super) fn enum_constant_type(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: celox_sv_syntax::TypeId,
    declaration: &Type,
    env: &ConstEnv,
    aliases: &TypeAliases,
) -> Converted<Option<semantic_types::ConstantType>> {
    let celox_sv_syntax::DataTypeKind::Enum { base, .. } = &tree.declarations().data_type(id).kind
    else {
        return Ok(None);
    };
    let base = match base {
        Some(id) => type_binding::enum_constant_base(*id, tree, session, env, aliases)?,
        None => type_binding::builtin_type("int", None),
    };
    Ok(base.and_then(|base| {
        semantic_types::ConstantType::enum_member(
            base,
            declaration,
            &tree.functions,
            &mut session.types,
            env,
        )
    }))
}

/// A preliminary query's scalar parameter type. Settled analysis supplies a
/// retained binding; otherwise use the declaration and its final type markers,
/// without evaluating or materializing the parameter's numeric value.
pub(super) fn native_constant_type(
    parameter: &celox_sv_syntax::Parameter,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    scalar_binding: bool,
) -> Option<semantic_types::ConstantType> {
    let celox_sv_syntax::ParameterKind::Value { dimensions, .. } = &parameter.kind else {
        return None;
    };
    if !dimensions.is_empty() {
        return None;
    }
    let prefix = declaration_types::prefix(Some(parameter), tree, &dims.type_aliases).ok()??;
    let name = instances::normalize_identifier(&parameter.name.spelling);
    let marker = dims.const_env.get(&unbounded_parameter_marker(&name));
    if marker == Some(&1) {
        return None;
    }
    let mut ty = if scalar_binding {
        // A genvar iteration's implicit localparam can hide an authored
        // parameter. Its elaborated markers, rather than that outer syntax,
        // determine the type.
        Type::new(TypeKind::Logic)
    } else {
        let celox_sv_syntax::ParameterKind::Value { data_type, .. } = parameter.kind else {
            return None;
        };
        type_binding::bind(data_type, tree, session, dims).ok()??
    };
    if ty.container().is_some()
        || !ty.unpacked_ranges.is_empty()
        || ty.is_unpacked_struct_in(&session.types)
    {
        return None;
    }
    let implicit = scalar_binding || !prefix.has_declared_type();
    if implicit && ty.packed_ranges.is_empty() {
        let metadata = dimensions::parameter_type_from_const_env(&dims.const_env, &name);
        let final_literal = dims
            .parameter_values
            .get(&name)
            .cloned()
            .and_then(|value| expr_to_const(session, value));
        let value = if final_literal.is_some() {
            final_literal
        } else if metadata.is_none() {
            let celox_sv_syntax::ParameterKind::Value {
                default: Some(id), ..
            } = parameter.kind
            else {
                return None;
            };
            Some(constant_binding::bind(id, tree, session, dims).ok()??)
        } else {
            None
        };
        if value
            .as_ref()
            .is_some_and(|value| is_unbounded(value, &dims.const_env))
        {
            return None;
        }
        if value.as_ref().is_some_and(|value| {
            typecheck::const_expr_has_real_type_with(value, Some(&tree.functions))
        }) {
            ty = type_binding::builtin_type("real", None)?;
        } else {
            let inferred = metadata.or_else(|| {
                infer_parameter_value_type_with(value.as_ref()?, false, &|name| {
                    dimensions::parameter_type_from_const_env(&dims.const_env, name)
                })
            })?;
            ty.is_signed = prefix.data.signed.unwrap_or(inferred.signed);
            ty.packed_ranges.push(PackedRange {
                left: ConstExpr::Literal((inferred.width.checked_sub(1)?).to_string()),
                right: ConstExpr::Literal("0".into()),
            });
        }
    }
    semantic_types::ConstantType::of_type(ty, &tree.functions, &mut session.types, &dims.const_env)
        .map(|ty| ty.for_parameter(tree, parameter))
}
