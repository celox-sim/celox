//! Declaration-scoped parameter bindings.

use super::*;

/// Bind native declarations in this module's parameter scope by stable ID.
/// A nested local type named T must not inherit the module parameter's binding.
pub(super) fn bind(
    tree: &SyntaxTree,
    overrides: &[(String, Type)],
    plan: Option<&interfaces::NativeModulePlan>,
) -> Result<HashMap<celox_sv_syntax::ParameterId, Type>, AnalyzerError> {
    let mut declarations = HashMap::default();
    let unit = tree.root_unit()?;
    let has_port_list = unit.parameters.is_some();
    for parameter in unit.parameters.iter().flatten() {
        if matches!(parameter.kind, celox_sv_syntax::ParameterKind::Type { .. }) {
            declarations.insert(
                instances::normalize_identifier(&parameter.name.spelling),
                (parameter.id, parameter.local),
            );
        }
    }
    let mut pending = tree
        .body_membership()?
        .into_iter()
        .rev()
        .collect::<Vec<_>>();
    while let Some(id) = pending.pop() {
        match &tree.declarations().body_item(id).kind {
            celox_sv_syntax::BodyItemKind::Region(items) => pending.extend(items.iter().rev()),
            celox_sv_syntax::BodyItemKind::Parameter(id) => {
                for parameter in tree
                    .declarations()
                    .parameter_declaration(*id)
                    .parameters
                    .iter()
                {
                    if matches!(parameter.kind, celox_sv_syntax::ParameterKind::Type { .. }) {
                        declarations.insert(
                            instances::normalize_identifier(&parameter.name.spelling),
                            (parameter.id, parameter.local || has_port_list),
                        );
                    }
                }
            }
            _ => {}
        }
    }
    let mut bindings = HashMap::default();
    for (name, ty) in overrides {
        if plan.is_some_and(|plan| plan.is_port_parameter(name)) {
            continue;
        }
        let &(offset, local) = declarations
            .get(name)
            .ok_or_else(|| AnalyzerError::UnknownParameterOverride { name: name.clone() })?;
        if local {
            return Err(AnalyzerError::Unsupported(format!(
                "localparam override `{name}`"
            )));
        }
        if bindings.insert(offset, ty.clone()).is_some() {
            return Err(AnalyzerError::Unsupported(format!(
                "duplicate parameter override `{name}`"
            )));
        }
    }
    Ok(bindings)
}

/// Freeze every dimension in the caller's environment before crossing the
/// instance boundary. A child's parameters must not reinterpret caller names.
pub(super) fn resolve(
    functions: &const_functions::ConstantFunctions,
    mut ty: Type,
    env: &ConstEnv,
) -> Option<Type> {
    fn bound(
        functions: &const_functions::ConstantFunctions,
        expr: &ConstExpr,
        env: &ConstEnv,
    ) -> Option<ConstExpr> {
        let value = eval_ast_const_expr(functions, expr, env)?;
        Some(if value >= 0 {
            ConstExpr::Literal(value.to_string())
        } else {
            ConstExpr::Literal(format_typed_parameter_literal(value, 128, true))
        })
    }
    // The bounds take their values in the scope whose names they are, so
    // the type keeps its semantic type.
    let shape = ty.shape_keeping_binding();
    for range in &mut shape.packed_ranges {
        range.left = bound(functions, &range.left, env)?;
        range.right = bound(functions, &range.right, env)?;
    }
    for range in &mut shape.unpacked_ranges {
        range.left = bound(functions, &range.left, env)?;
        range.right = bound(functions, &range.right, env)?;
        if let Some(size) = &range.size {
            range.size = Some(bound(functions, size, env)?);
        }
    }
    let mut members = Vec::new();
    for member in std::mem::take(&mut ty.shape_keeping_binding().members) {
        let resolved = resolve(functions, member.r#type().clone(), env)?;
        members.push(member.with_type(|_| resolved));
    }
    ty.shape_keeping_binding().members = members.into();
    Some(ty)
}

/// Locate value-pattern bindings by declaration, so nested names stay local.
pub(super) fn bind_patterns(
    tree: &SyntaxTree,
    overrides: &[(String, BoundPattern)],
) -> Converted<HashMap<celox_sv_syntax::ParameterId, BoundPattern>> {
    let unit = tree.root_unit()?;
    let mut declarations = HashMap::default();
    for parameter in unit.parameters.iter().flatten() {
        if matches!(parameter.kind, celox_sv_syntax::ParameterKind::Value { .. }) {
            declarations.insert(
                instances::normalize_identifier(&parameter.name.spelling),
                (parameter.id, parameter.local),
            );
        }
    }
    let mut pending = tree.body_membership()?;
    while let Some(id) = pending.pop() {
        match &tree.declarations().body_item(id).kind {
            celox_sv_syntax::BodyItemKind::Region(items) => pending.extend(items),
            celox_sv_syntax::BodyItemKind::Parameter(id) => {
                for parameter in &tree.declarations().parameter_declaration(*id).parameters {
                    if matches!(parameter.kind, celox_sv_syntax::ParameterKind::Value { .. }) {
                        declarations.insert(
                            instances::normalize_identifier(&parameter.name.spelling),
                            (parameter.id, parameter.local || unit.parameters.is_some()),
                        );
                    }
                }
            }
            _ => {}
        }
    }
    let mut bindings = HashMap::default();
    for (name, value) in overrides {
        let &(key, local) = declarations.get(name).ok_or_else(|| {
            unsupported(format!(
                "pattern override of non-overridable parameter `{name}`"
            ))
        })?;
        if local {
            return Err(unsupported(format!(
                "pattern override of non-overridable parameter `{name}`"
            )));
        }
        if bindings.insert(key, value.clone()).is_some() {
            return Err(unsupported(format!(
                "duplicate parameter override `{name}`"
            )));
        }
    }
    Ok(bindings)
}

/// The names of the type parameters the root unit of `tree` declares, in its
/// parameter port list and among its body items.
pub(super) fn names(tree: &SyntaxTree) -> Converted<Vec<String>> {
    let unit = tree.root_unit()?;
    let mut names = unit
        .parameters
        .iter()
        .flatten()
        .filter(|parameter| matches!(parameter.kind, celox_sv_syntax::ParameterKind::Type { .. }))
        .map(|parameter| instances::normalize_identifier(&parameter.name.spelling))
        .collect::<Vec<_>>();
    let mut pending = tree.body_membership()?;
    while let Some(id) = pending.pop() {
        match &tree.declarations().body_item(id).kind {
            celox_sv_syntax::BodyItemKind::Region(items) => pending.extend(items.iter().copied()),
            celox_sv_syntax::BodyItemKind::Parameter(id) => names.extend(
                tree.declarations()
                    .parameter_declaration(*id)
                    .parameters
                    .iter()
                    .filter(|parameter| {
                        matches!(parameter.kind, celox_sv_syntax::ParameterKind::Type { .. })
                    })
                    .map(|parameter| instances::normalize_identifier(&parameter.name.spelling)),
            ),
            _ => {}
        }
    }
    Ok(names)
}
