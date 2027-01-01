//! Selected values and places: the paths, selects and members of variables,
//! class properties and container elements.
use super::*;

/// The value of select operand `id` that is a constant expression, such as
/// a bound of a part-select or the width of an indexed one (IEEE 1800-2023
/// 11.5.1): a call of a function that runs a system task is a constant
/// function call, which ignores the task (13.4.3), and folds.
pub(super) fn index_value(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<ConstExpr> {
    operand_value(id, native, tree, session, dimensions, false)
}

/// The value of select operand `id` that is evaluated at run time, an index
/// or the start of an indexed select (11.5.1): a call of a function that
/// runs a system task runs it, and is not folded to its value.
pub(in crate::ast::expression_binding) fn runtime_index_value(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<ConstExpr> {
    if let Some(index) = dimensions.member_indices.get(&id) {
        return Ok(index.clone());
    }
    operand_value(id, native, tree, session, dimensions, true)
}

fn operand_value(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    runs: bool,
) -> Converted<ConstExpr> {
    // A numeric literal is already a self-determined bound. Preserve its
    // spelling (including size and signedness) for constant evaluation.
    if let ExprKind::Literal(text) = &native.expression(id).kind
        && typecheck::parse_small_bits(text).is_some()
    {
        return Ok(ConstExpr::Literal(text.clone()));
    }
    chandles::check_scalar(id, native, tree, session, dimensions)?;
    virtual_interfaces::check_operator(tree, session, id, native, dimensions, "index")?;
    let value = bind_value(id, native, tree, session, dimensions, None)?;
    if real_value(&value, dimensions) {
        return Err(unsupported("real-valued select index"));
    }
    let value = expand_expr_calls(
        value,
        &dimensions.functions,
        &dimensions.expression_signedness,
        0,
        true,
    );
    // An index that calls a function that runs a system task runs it, and
    // is not folded to its value (13.4.3). Where the runtime index cannot
    // represent its operand, such as a call with named arguments, the call
    // is folded as any other, and its task does not run.
    if runs
        && tree.functions.calls_system_tasks(&value)
        && let Some(index) =
            constants::expr_to_runtime_index_const(tree, session, value.clone(), dimensions)
    {
        return Ok(index);
    }
    if let Some(folded) =
        selects::indexed_expression_value(tree, session, value.clone(), dimensions)
        && (matches!(folded, ConstExpr::Literal(_))
            || eval_ast_const_expr(&tree.functions, &folded, &dimensions.const_env).is_some())
    {
        if matches!(&folded, ConstExpr::Literal(text) if real_value(&Expr::Literal(text.clone()), dimensions))
        {
            return Err(unsupported("real-valued select index"));
        }
        return Ok(folded);
    }
    (if dimensions.constant_indexed_base {
        selects::indexed_expression_value(tree, session, value, dimensions)
    } else {
        expr_to_index_const(tree, session, value, dimensions)
    })
    .ok_or_else(|| unsupported("index expression"))
}

pub(super) fn read_index_value(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<ConstExpr> {
    index_value(id, native, tree, session, dimensions)
}

/// [`runtime_index_value`] of a read.
pub(super) fn read_runtime_index_value(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<ConstExpr> {
    runtime_index_value(id, native, tree, session, dimensions)
}

/// The local signal or template of an interface member or a clockvar,
/// followed by any field names in its packed value.
pub(in crate::ast::expression_binding) fn interface_path(
    root: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Option<Vec<String>>> {
    // A member through a virtual interface is selected in its template,
    // which the caller applies to the member of each instance.
    if virtual_interfaces::declarations(session).is_some() {
        let mut id = ungroup(root, native);
        let mut fields = Vec::new();
        while let ExprKind::Member {
            expression,
            separator,
            name,
        } = &native.expression(id).kind
        {
            if separator != "." {
                break;
            }
            if let Some((_, ty, member)) =
                virtual_interfaces::native_member(tree, session, id, native, dimensions)
                    .transpose()?
            {
                virtual_interfaces::member(session, &ty, &member)?;
                fields.push(virtual_interfaces::template(&ty.key(), &member));
                fields.reverse();
                unpacked_structs::collapse(&mut fields, &session.types, dimensions);
                return Ok(Some(fields));
            }
            fields.push(instances::normalize_identifier(&name.spelling));
            id = ungroup(*expression, native);
        }
    }
    // A clockvar reads the value its clocking block sampled (14.13).
    if let Some(path) = clocking::clockvar_path(root, native, tree, session, dimensions) {
        let mut parts = vec![if session.clockvar_drive == Some(ungroup(root, native)) {
            path.target(tree, dimensions)?
        } else if dimensions.type_query {
            path.type_signal(tree, dimensions)?
        } else {
            path.read(tree, dimensions)?
        }];
        parts.extend(path.members);
        unpacked_structs::collapse(&mut parts, &session.types, dimensions);
        return Ok(Some(parts));
    }
    Ok(None)
}

/// The components of a selected path and its qualified name, if any.
pub(in crate::ast::expression_binding) fn path(
    mut root: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<(Vec<String>, Option<String>)> {
    let authored = root;
    if let Some(parts) = interface_path(root, native, tree, session, dimensions)? {
        return Ok((parts, None));
    }
    // A static class property is a variable of the module.
    if let Some(variable) = objects::static_property(tree, session, root, native, dimensions)? {
        return Ok((vec![variable], None));
    }
    objects::check_member_declared(tree, session, root, native, dimensions)?;
    let mut parts = Vec::new();
    let mut qualified = None;
    loop {
        match &native.expression(root).kind {
            ExprKind::Name(name) => {
                parts.push(instances::normalize_identifier(&name.spelling));
                break;
            }
            ExprKind::Member {
                expression,
                separator,
                name,
            } => {
                parts.push(instances::normalize_identifier(&name.spelling));
                if separator == "::" {
                    qualified = Some(parts.len());
                }
                root = *expression;
            }
            ExprKind::Select {
                expression,
                dimension,
            } if matches!(dimension.kind, DimensionKind::Index(_)) => {
                let DimensionKind::Index(index) = dimension.kind else {
                    unreachable!()
                };
                let value = index_value(index, native, tree, session, dimensions)?;
                let Some(value) =
                    eval_ast_const_expr(&tree.functions, &value, &dimensions.const_env)
                else {
                    // A run-time index of an array that a hierarchical name
                    // of another instance's variable denotes, or a member of
                    // it: the caller resolves the name, whose elements are
                    // then selected as those of a variable (23.6, 7.4.5).
                    // Its components may select elements of instance arrays
                    // by constant indices, as `key_vault[1].hwif_out`.
                    return Err(match path(*expression, native, tree, session, dimensions) {
                        Ok((name, None))
                            if name.len() > 1
                                && dimensions.get(&name[0]).is_none()
                                && !packed_structs::bind_interface_path(
                                    tree,
                                    &mut name.clone(),
                                    dimensions,
                                )
                                && !packed_structs::bind_generate_path(
                                    &mut name.clone(),
                                    dimensions,
                                ) =>
                        {
                            AnalyzerError::HierarchicalReference {
                                path: name.join("."),
                                components: name,
                                interface: None,
                            }
                        }
                        Err(error)
                            if matches!(
                                error.source_error(),
                                AnalyzerError::HierarchicalReference { .. }
                            ) =>
                        {
                            error
                        }
                        _ => unsupported("hierarchical index"),
                    });
                };
                let (mut prefix, base) = path(*expression, native, tree, session, dimensions)?;
                let local = base.is_some()
                    || prefix
                        .first()
                        .is_some_and(|root| dimensions.get(root).is_some());
                let last = prefix.last_mut().ok_or_else(disagreement)?;
                if local {
                    last.push_str(&format!("[{value}]"));
                } else {
                    instances::push_hierarchical_index(last, value);
                }
                prefix.extend(parts.into_iter().rev());
                if base.is_none()
                    && let Some(name) = interface_binding::unindexed_parameter(
                        &prefix, tree, session, dimensions, authored,
                    )
                {
                    return Ok((vec![name], None));
                }
                return Ok((prefix, base));
            }
            _ => return Err(unsupported("member receiver")),
        }
    }
    parts.reverse();
    if qualified.is_none() {
        // Resolve a relative scope before appending any index to its
        // name. An escaped identifier can itself contain brackets.
        if let Some(prefix) = dimensions.generate_blocks.get(&parts[0])
            && dimensions.get(&parts[0]).is_none()
        {
            parts[0] = generate::scope_component(&parts[0]);
            parts.splice(..0, prefix.iter().cloned());
        }
        unpacked_structs::collapse(&mut parts, &session.types, dimensions);
    }
    if qualified.is_none()
        && let Some(name) =
            interface_binding::unindexed_parameter(&parts, tree, session, dimensions, authored)
    {
        return Ok((vec![name], None));
    }

    if let Some(length) = qualified {
        if parts.len() == length + 1 {
            // Inside its package, the item itself.
            let base = scope::qualified_name(tree, &parts[0], &parts[1]);
            parts.drain(..1);
            qualified = None;
            let _ = qualified;
            return Ok((parts, Some(base)));
        }
    }
    Ok((parts, None))
}

/// Find the call and its callee under a sequence of member and
/// array selections such as make().field[i] or make()[i].
pub(super) fn selected_call(root: ExprId, native: &Declarations) -> Option<(ExprId, ExprId)> {
    let root = ungroup(root, native);
    let mut base = root;
    loop {
        base = match &native.expression(base).kind {
            ExprKind::Select { expression, .. } => ungroup(*expression, native),
            ExprKind::Member {
                expression,
                separator,
                ..
            } if separator == "." => ungroup(*expression, native),
            ExprKind::Call { expression, .. } if base != root => return Some((base, *expression)),
            _ => return None,
        };
    }
}

/// A call used as an implicit variable has the declared result type
/// (IEEE 1800-2023 13.4.1). Read a selection from the single returned
/// value, including when a further select is out of range.
fn read_call_selection(
    root: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Option<Expr>> {
    use value_selects::Step;
    let Some((base, callee)) = selected_call(root, native) else {
        return Ok(None);
    };
    let steps = value_selects::steps(root, base, native).ok_or_else(disagreement)?;
    let method = objects::method_result(tree, session, base, native, dimensions)?;
    let Some(result) = method.as_ref().or_else(|| {
        let name = function_name(tree, session, callee, native, dimensions)?;
        dimensions
            .function_return_types
            .get(&name)
            .and_then(|meta| meta.declared_result.as_deref())
            .or_else(|| dimensions.functions.get(&name)?.return_type.as_ref())
            .or_else(|| tree.functions.result_type(&name))
    }) else {
        return Ok(None);
    };
    if !result.unpacked_ranges().is_empty() && result.container().is_none() {
        let ty = result.clone();
        let value = array_value(base, native, tree, session, dimensions)?;
        // A select directly on a real array reads a floating-point
        // element. Keep the bits until the selected value is decoded.
        let value = if matches!(ty.kind(), TypeKind::Real | TypeKind::Shortreal) {
            Expr::Concat(vec![value])
        } else {
            value
        };
        return value_selects::read(value, &ty, &steps, native, tree, session, dimensions)
            .map(Some);
    }
    if !matches!(steps.first(), Some(Step::Member(_)))
        || result.container().is_some()
        || (result.members.is_empty() && !result.is_unpacked_struct_in(&session.types))
    {
        return Ok(None);
    }

    // Unpacked results hold the leaves in declaration order, most
    // significant first. Slice the path once, stopping at a packed
    // member whose own layout determines any remaining selects.
    let mut ty = result;
    let mut suffix = steps.as_slice();
    let mut offset = 0;
    let mut width = None;
    while let [Step::Member(name), rest @ ..] = suffix
        && ty.unpacked_ranges().is_empty()
        && let Some(record) = ty.unpacked_struct_in(&session.types)
    {
        if !record.variants.is_empty() {
            return Err(unsupported("member of a tagged structure result"));
        }
        let member = record
            .member(name)
            .ok_or_else(|| unsupported(format!("unknown structure member `{name}`")))?;
        offset += record
            .members()
            .iter()
            .rev()
            .take_while(|m| m.name != *name)
            .map(|m| m.width)
            .sum::<usize>();
        width = Some(member.width);
        ty = &member.r#type;
        suffix = rest;
    }
    let ty = ty.clone();
    let mut value = bind_value(base, native, tree, session, dimensions, None)?;
    if let Some(width) = width {
        value = Expr::Select {
            expr: Box::new(value),
            msb: ConstExpr::Literal((offset + width - 1).to_string()),
            lsb: ConstExpr::Literal(offset.to_string()),
            signed: ty.is_signed(),
        };
        if matches!(ty.kind(), TypeKind::Real | TypeKind::Shortreal)
            && ty.container().is_none()
            && ty.unpacked_ranges().is_empty()
        {
            if !suffix.is_empty() {
                return Err(unsupported("bit-select or part-select of a real variable"));
            }
            return Ok(Some(unpacked_structs::real_from_bits(
                Some(ty.kind()),
                value,
            )));
        }
    }
    value_selects::read(value, &ty, suffix, native, tree, session, dimensions).map(Some)
}

pub(super) fn selected_value(
    root: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    // In u.PARAM.field the hierarchical name ends at PARAM. Apply the
    // remaining selects to its value using the child's member layout.
    if !scope::imported(tree).hierarchical_constants.is_empty() {
        let mut base = root;
        loop {
            base = match &native.expression(base).kind {
                ExprKind::Member {
                    expression,
                    separator,
                    ..
                } if separator == "." => *expression,
                ExprKind::Select { expression, .. } => *expression,
                _ => break,
            };
            if let Some((literal, ty)) =
                hierarchical_constant(base, native, tree, session, dimensions)
                && ty.has_packed_members()
            {
                let steps = value_selects::steps(root, base, native).ok_or_else(disagreement)?;
                return value_selects::read(
                    Expr::Literal(literal),
                    &ty,
                    &steps,
                    native,
                    tree,
                    session,
                    dimensions,
                );
            }
        }
    }
    // A member of a class property of packed structure type, such as
    // `h.p.m` or `h.p.m[1:0]`, selects the property's value.
    if let Some((base, property, receiver)) =
        property_member_base(root, native, tree, session, dimensions)?
    {
        let steps = value_selects::steps(root, base, native).ok_or_else(disagreement)?;
        let handle = objects::receiver(tree, session, receiver, native, dimensions)?;
        return value_selects::read(
            objects::load(&property, handle),
            &property.r#type,
            &steps,
            native,
            tree,
            session,
            dimensions,
        );
    }
    // A select of an element of a container, or of a member of one, such
    // as `d[i][8*j+:8]` or `q[i].m[k]`, selects the element's value.
    if let Some((element, r#type)) =
        selected_container_element(root, native, tree, session, dimensions)?
    {
        let steps = value_selects::steps(root, element, native).ok_or_else(disagreement)?;
        let value = array_value(element, native, tree, session, dimensions)?;
        return value_selects::read(value, &r#type, &steps, native, tree, session, dimensions);
    }
    if let Some(value) = read_call_selection(root, native, tree, session, dimensions)? {
        return Ok(value);
    }
    let mut base = root;
    let mut suffix = Vec::new();
    while let ExprKind::Select {
        expression,
        dimension,
    } = &native.expression(base).kind
    {
        suffix.push(&dimension.kind);
        base = *expression;
    }
    suffix.reverse();
    if !suffix.is_empty()
        && let Some(ty) = strings::array_result(base, native, tree, session, dimensions)
    {
        let steps = value_selects::steps(root, base, native).ok_or_else(disagreement)?;
        let value = bind_value(base, native, tree, session, dimensions, None)?;
        return value_selects::read(value, &ty, &steps, native, tree, session, dimensions);
    }
    // Read a packed subarray of a memory word from that word. A runtime
    // select then has the word's bounds even when the word address varies.
    if let ExprKind::Name(name) = &native.expression(base).kind
        && let Some(shape) = dimensions.get(&instances::normalize_identifier(&name.spelling))
        && !shape.unpacked.is_empty()
        && suffix.len() > shape.unpacked.len()
        && suffix.len() < shape.unpacked.len() + shape.packed.len()
        && suffix.iter().all(|d| matches!(d, DimensionKind::Index(_)))
        && suffix[shape.unpacked.len()..].iter().any(|dimension| {
            let DimensionKind::Index(index) = dimension else {
                return false;
            };
            constant_binding::bind_in(*index, native, tree, session, dimensions)
                .ok()
                .flatten()
                .and_then(|i| eval_ast_const_expr(&tree.functions, &i, &dimensions.const_env))
                .is_none()
        })
        && let Some(mut ty) = type_names::declared_type(shape).cloned()
        && ty.unpacked_ranges().len() == shape.unpacked.len()
    {
        let mut word = root;
        for _ in shape.unpacked.len()..suffix.len() {
            let ExprKind::Select { expression, .. } = &native.expression(word).kind else {
                return Err(disagreement());
            };
            word = *expression;
        }
        ty.unpacked_ranges_mut().clear();
        let value = bind_value(word, native, tree, session, dimensions, None)?;
        let steps = value_selects::steps(root, word, native).ok_or_else(disagreement)?;
        return value_selects::read(value, &ty, &steps, native, tree, session, dimensions);
    }
    // Take the parameter's bounds from the declaring specialization, but
    // bind the indices in the caller, also for a package-qualified handle
    // (IEEE 1800-2023 7.4.5, 8.25 and 23.6).
    let parameter = if suffix.is_empty() {
        None
    } else if let Some(value) = hierarchical_constant(base, native, tree, session, dimensions) {
        Some(value)
    } else if let Some(Expr::Literal(literal)) =
        objects::class_parameter(tree, session, base, native, dimensions)?
        && let Some(binding) =
            expression_types::constant_binding(tree, session, base, native, dimensions)?
    {
        Some((literal, (*binding.declared_type()).clone()))
    } else {
        None
    };
    if let Some((literal, ty)) = parameter {
        if matches!(ty.kind(), TypeKind::Real | TypeKind::Shortreal) {
            return Err(unsupported("bit-select or part-select of a real parameter"));
        }
        // The literal is stored at bit offsets even for a single packed dimension.
        let key = "$selected_parameter";
        let mut shape = procedural::dimensions_from_type(&ty);
        for dimension in &mut shape.packed {
            dimension.normalize_single = true;
        }
        let mut scope = dimensions.clone();
        scope.insert(key.to_owned(), shape);
        let selected = parameter_suffix(key.to_owned(), &suffix, native, tree, session, &scope)?;
        return Ok(substitute_expr_idents(
            selected,
            &HashMap::from_iter([(key.to_owned(), Expr::Literal(literal))]),
        ));
    }
    if let ExprKind::Name(name) = &native.expression(base).kind
        && dimensions
            .get(&instances::normalize_identifier(&name.spelling))
            .is_some_and(|ty| ty.real && suffix.len() > ty.unpacked.len())
    {
        return Err(unsupported("bit-select or part-select of a real variable"));
    }
    // A select of a class property selects its value, read through its
    // handle, as a select of a variable of its type (IEEE 1800-2023 11.5.1).
    if !suffix.is_empty()
        && let Some((property, receiver)) =
            objects::property(tree, session, base, native, dimensions)?
        && (property.field.handle.is_none() || property.string_array_field())
        && property.r#type.container().is_none()
        && !property.r#type.is_unpacked_struct_in(&session.types)
    {
        if !property.string_array_field()
            && property.r#type.packed_ranges().is_empty()
            && property.r#type.unpacked_ranges().is_empty()
            && !matches!(property.r#type.kind(), TypeKind::Real | TypeKind::Shortreal)
            && !property.r#type.is_chandle()
        {
            return Err(unsupported(
                "bit-select or part-select of a scalar class property",
            ));
        }
        let steps = value_selects::steps(root, base, native).ok_or_else(disagreement)?;
        let handle = objects::receiver(tree, session, receiver, native, dimensions)?;
        return value_selects::read(
            objects::load(&property, handle),
            &property.r#type,
            &steps,
            native,
            tree,
            session,
            dimensions,
        );
    }
    // A select of the iterator of a locator over elements kept in records,
    // such as `item[31:0]`, selects the element's value.
    if !suffix.is_empty()
        && let ExprKind::Name(name) = &native.expression(base).kind
        && dimensions
            .get(&instances::normalize_identifier(&name.spelling))
            .is_none()
        && let Some((container, handle)) = locators::record_iterator(base, native, dimensions)
        && !container.element_is_unpacked_struct(&session.types)
        && (!container.element.packed_ranges().is_empty()
            || !container.element.unpacked_ranges().is_empty())
    {
        let steps = value_selects::steps(root, base, native).ok_or_else(disagreement)?;
        return value_selects::read(
            containers::element_read(&container, &session.types, handle),
            &container.element,
            &steps,
            native,
            tree,
            session,
            dimensions,
        );
    }
    // An element wider than 64 bits is held in a record, whose packed
    // selects, such as `q[0][129]`, are not bound yet.
    if let ExprKind::Name(name) = &native.expression(base).kind
        && let Some(shape) = dimensions.get(&instances::normalize_identifier(&name.spelling))
        && let Some(mut container) = shape.container().map(|c| &**c)
    {
        let mut levels = shape.unpacked.len() + 1;
        while let Some(inner) = container.element.container().map(|c| &**c) {
            container = inner;
            levels += 1;
        }
        if suffix.len() > levels
            && container.record.is_some()
            && !container.element_is_unpacked_struct(&session.types)
        {
            return Err(unsupported(
                "bit-select or part-select of a container element wider than 64 bits",
            ));
        }
    }
    if let ExprKind::Name(name) = &native.expression(base).kind
        && dimensions
            .get(&instances::normalize_identifier(&name.spelling))
            .is_some_and(|ty| ty.chandle && suffix.len() > ty.unpacked.len())
    {
        return Err(chandles::packed_select());
    }
    // Nor does a chandle member, property or call result.
    if !suffix.is_empty()
        && !matches!(native.expression(base).kind, ExprKind::Name(_))
        && chandles::native_chandle(tree, base, native, dimensions, session)
    {
        return Err(chandles::packed_select());
    }
    // A select of a member of a container element reads the member first.
    let element_member = if suffix.is_empty() {
        None
    } else {
        containers::element_member(base, native, tree, session, dimensions)?
    };
    if element_member.is_some()
        || matches!(
            native.expression(base).kind,
            ExprKind::Concatenation(_) | ExprKind::Replication { .. }
        )
    {
        let expr = match element_member {
            Some((ty, value)) if !ty.unpacked_ranges().is_empty() => {
                let steps = value_selects::steps(root, base, native).ok_or_else(disagreement)?;
                return value_selects::read(value, &ty, &steps, native, tree, session, dimensions);
            }
            Some((ty, value)) => {
                // The select indices are offsets from bit 0, which only a
                // `[N-1:0]` range declares.
                let zero_based = match ty.packed_ranges() {
                    [range] => {
                        eval_ast_const_expr(&tree.functions, range.right(), &dimensions.const_env)
                            == Some(0)
                            && eval_ast_const_expr(
                                &tree.functions,
                                range.left(),
                                &dimensions.const_env,
                            )
                            .is_some_and(|left| left >= 0)
                    }
                    _ => false,
                };
                if !zero_based || ty.is_unpacked_struct_in(&session.types) || !ty.members.is_empty()
                {
                    return Err(unsupported(
                        "select of a container element member that is not declared [N-1:0]",
                    ));
                }
                value
            }
            None => bind_value(base, native, tree, session, dimensions, None)?,
        };
        if suffix.len() != 1 {
            return Err(unsupported("concatenation select"));
        }
        let selection = match suffix[0] {
            DimensionKind::Range { left, right } => {
                selects::AggregateSelection::Range(selects::ParameterRange::Bounds(
                    read_index_value(*left, native, tree, session, dimensions)?,
                    read_index_value(*right, native, tree, session, dimensions)?,
                ))
            }
            DimensionKind::Index(id) => selects::AggregateSelection::Index(
                read_runtime_index_value(*id, native, tree, session, dimensions)?,
            ),
            DimensionKind::Indexed {
                base,
                operator,
                width,
            } => selects::AggregateSelection::Range(selects::ParameterRange::Indexed {
                base: read_runtime_index_value(*base, native, tree, session, dimensions)?,
                width: read_index_value(*width, native, tree, session, dimensions)?,
                plus: operator == "+:",
            }),
            _ => return Err(unsupported("concatenation select")),
        };
        return selects::aggregate_selection_value(tree, expr, selection, dimensions);
    }
    let mut shared = None;
    let (parts, qualified) =
        match element_members::element_member(base, native, tree, session, dimensions) {
            Some(element) => {
                if let Some(step) = element.nested.last() {
                    let receiver = step.element;
                    let (_, ty) = member_context(receiver, native, tree, session, dimensions)?
                        .ok_or_else(|| unsupported("nested array element type"))?;
                    let value = bind_value(receiver, native, tree, session, dimensions, None)?;
                    let steps =
                        value_selects::steps(root, receiver, native).ok_or_else(disagreement)?;
                    return value_selects::read(
                        value, &ty, &steps, native, tree, session, dimensions,
                    );
                }
                // The selected lvalue and its guard are bound independently.
                // Give both the same authored indices, including the sites of
                // any effectful calls. Two separate occurrences remain distinct.
                if let Some(shape) = dimensions.get(&element.name) {
                    let mut members = &shape.members;
                    for name in element.prefix.iter().chain(&element.first.members) {
                        let Some(member) = members.iter().find(|m| m.name() == name) else {
                            break;
                        };
                        if member.is_tagged() {
                            let mut scope = Box::new(dimensions.clone());
                            for id in element.first.indices {
                                let index =
                                    runtime_index_value(id, native, tree, session, dimensions)?;
                                Arc::make_mut(&mut scope.member_indices).insert(id, index);
                            }
                            shared = Some(scope);
                            break;
                        }
                        members = &member.r#type().members;
                    }
                }
                (Vec::new(), None)
            }
            None => path(base, native, tree, session, dimensions)?,
        };
    let dimensions = shared.as_deref().unwrap_or(dimensions);
    if dimensions.constant_indexed_base && parts.len() == 1 {
        let name = qualified.clone().unwrap_or_else(|| parts[0].clone());
        return parameter_suffix(name, &suffix, native, tree, session, dimensions);
    }
    for dimension in &suffix {
        if let DimensionKind::Index(id) = dimension
            && matches!(
                native.expression(ungroup(*id, native)).kind,
                ExprKind::Conditional { .. }
            )
        {
            read_runtime_index_value(*id, native, tree, session, dimensions)?;
        }
    }
    let mut lvalue = selected_lvalue(root, native, tree, session, dimensions, false)?;
    let member = member_context(root, native, tree, session, dimensions)?;
    let kind = member
        .as_ref()
        .and_then(|(_, ty)| ty.unpacked_ranges().is_empty().then(|| ty.kind()));
    value_selects::member_state(&mut lvalue, kind);
    let value = expr_from_lvalue(tree, &session.types, &lvalue, dimensions);
    let storage_guards = unpacked_structs::member_tag_checks(base, native, dimensions);
    if let Expr::Ident(name) = &value
        && let Some(value) = unpacked_structs::whole(name, dimensions)
    {
        return packed_structs::checked_value(storage_guards, value, tree, dimensions);
    }
    if !storage_guards.is_empty()
        && let Some(shape) = packed_structs::real_leaf(&lvalue, dimensions)
    {
        return Ok(packed_structs::checked_real(
            storage_guards,
            value,
            shape.shortreal,
        ));
    }
    let value = packed_structs::checked_value(storage_guards, value, tree, dimensions)?;
    let Some((guards, _)) = member else {
        return Ok(value);
    };
    let value = packed_structs::checked_value(guards, value, tree, dimensions)?;
    Ok(unpacked_structs::real_from_bits(kind, value))
}

fn parameter_suffix(
    name: String,
    suffix: &[&DimensionKind],
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    let mut indices = Vec::new();
    let mut range = None;
    let mut ranged = false;
    for dimension in suffix {
        if ranged {
            return Err(unsupported("select following a part-select"));
        }
        ranged = !matches!(dimension, DimensionKind::Index(_));
        match dimension {
            DimensionKind::Index(id) => indices.push(read_runtime_index_value(
                *id, native, tree, session, dimensions,
            )?),
            DimensionKind::Range { left, right } => {
                range = Some(selects::ParameterRange::Bounds(
                    read_index_value(*left, native, tree, session, dimensions)?,
                    read_index_value(*right, native, tree, session, dimensions)?,
                ))
            }
            DimensionKind::Indexed {
                base,
                operator,
                width,
            } => {
                range = Some(selects::ParameterRange::Indexed {
                    base: read_runtime_index_value(*base, native, tree, session, dimensions)?,
                    width: read_index_value(*width, native, tree, session, dimensions)?,
                    plus: operator == "+:",
                })
            }
            _ => return Err(unsupported("select dimension")),
        }
    }
    if let Some(range) = range {
        selects::indexed_parameter_range(tree, &session.types, name, indices, range, dimensions)
    } else {
        selects::indexed_parameter_indices(tree, &session.types, name, indices, dimensions)
    }
}

/// The output actual of a system function that writes place `place`, an
/// [`LValue::Object`]: the bits of the value at the place that its
/// selection names, under the place's checks of the tags its selection
/// crosses, which read the place's value as [`crate::ir::PLACE_VALUE`]: the
/// write captures the place and applies them to the value at the place it
/// captured (IEEE 1800-2023 7.3.2).
pub(in crate::ast) fn place_output(
    place: &LValue,
    tree: &AnalysisContext<'_>,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    let LValue::Object {
        place: object,
        select,
        guards,
        ..
    } = place
    else {
        unreachable!("a place is an object place");
    };
    let load = object.load();
    let ty = object.value_type();
    // Keep the same singleton concatenation that expr_from_selection
    // uses for a whole real row, even when it holds only one element.
    let value = match &**select {
        LValue::Ident(_) => load,
        LValue::Select {
            msb,
            lsb,
            signed,
            array_slice_width,
            array_slice_reversed: false,
            ..
        } => {
            let row = array_slice_width.is_some();
            if row && !matches!(ty.kind(), TypeKind::Real | TypeKind::Shortreal) {
                return Err(unsupported("output actual of a slice of a place"));
            }
            let selected = Expr::Select {
                expr: Box::new(if row { Expr::Concat(vec![load]) } else { load }),
                msb: msb.clone(),
                lsb: lsb.clone(),
                signed: *signed,
            };
            // Value-result transfers the full row as bits but converts
            // individual elements at their declared precision (13.5).
            if !row && !ty.unpacked_ranges().is_empty() {
                unpacked_structs::real_from_bits(Some(ty.kind()), selected)
            } else {
                selected
            }
        }
        _ => return Err(unsupported("output actual of a slice of a place")),
    };
    packed_structs::checked_value(guards.clone(), value, tree, dimensions)
}

/// A whole string property or container element already binds to the load
/// whose address a file or scan function captures for its output (21.3).
pub(super) fn writable_string_place(
    id: ExprId,
    value: &Expr,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<bool> {
    let Expr::Call {
        callee: Callee::Object(op),
        ..
    } = value
    else {
        return Ok(false);
    };
    match op.as_ref() {
        ObjectOp::Load(field) if field.single_string_handle() => {
            let Some((property, _)) = objects::property(tree, session, id, native, dimensions)?
            else {
                return Ok(false);
            };
            objects::check_writable(&property, dimensions, &session.types)?;
        }
        ObjectOp::Container {
            op: ContainerOp::Get,
            layout,
        } if layout.handle == Some(system_functions::HandleProperty::String) => {
            containers::check_written_storage(id, tree, session, dimensions)?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// The place of property `property` of the object that native expression
/// `receiver` denotes, or of `this` without one. Every property place is
/// made here, and every write of a property's place is a write of the
/// property, so a property that is not writable here has none (IEEE
/// 1800-2023 8.19).
pub(super) fn property_place(
    property: classes::Property,
    receiver: Option<ExprId>,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<ObjectPlace> {
    objects::check_writable(&property, dimensions, &session.types)?;
    let handle = objects::receiver(tree, session, receiver, native, dimensions)?;
    Ok(ObjectPlace::Property {
        field: property.field,
        handle,
        r#type: property.r#type,
    })
}

/// The place of the member of an element of unpacked structure type of a
/// container that native expression `root` writes or selects into:
/// `q[i].m`, `q[i].s.m[3:0]`, `q[i].p.f` of a packed member `p`. The place
/// holds the leaves of the member that the members of `root` name down to
/// the first that is no unpacked structure, or that no member follows; it
/// is returned with that member's native expression, which the rest of
/// `root` selects into as into a value of its type (7.2, 7.4).
fn struct_member_place(
    root: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Option<(ObjectPlace, ExprId)>> {
    // The members and selects above the element, innermost last.
    let mut above = Vec::new();
    let mut id = ungroup(root, native);
    let (target, container, index) = loop {
        let next = match &native.expression(id).kind {
            ExprKind::Member {
                expression,
                separator,
                ..
            } if separator == "." => *expression,
            ExprKind::Select { expression, .. } => {
                let member_above = above.last().is_some_and(|above: &ExprId| {
                    matches!(native.expression(*above).kind, ExprKind::Member { .. })
                });
                if member_above
                    && let Some(found) =
                        containers::struct_element_place(id, tree, session, dimensions)?
                {
                    break found;
                }
                *expression
            }
            _ => return Ok(None),
        };
        above.push(id);
        id = ungroup(next, native);
    };
    let aggregate = target
        .element_struct(&session.types)
        .expect("an element of unpacked structure type")
        .clone();
    // The members that name the place, from the element up.
    let mut names = Vec::new();
    let mut member = None;
    let mut current = aggregate.as_ref();
    for &id in above.iter().rev() {
        let ExprKind::Member { name, .. } = &native.expression(id).kind else {
            break;
        };
        let name = instances::normalize_identifier(&name.spelling);
        let Some(declared) = current.member(&name) else {
            return Ok(None);
        };
        names.push(name);
        member = Some(id);
        match declared.r#type.unpacked_struct_in(&session.types) {
            Some(inner) if declared.r#type.unpacked_ranges.is_empty() => current = inner,
            _ => break,
        }
    }
    let Some(member) = member else {
        return Ok(None);
    };
    let Some((member_type, leaves)) = unpacked_structs::member_leaves(&aggregate, &names) else {
        return Ok(None);
    };
    let offset = leaves.iter().map(|leaf| leaf.offset).min().unwrap_or(0);
    let width = leaves.iter().map(|leaf| leaf.width).sum::<usize>();
    let end = leaves
        .iter()
        .map(|leaf| leaf.offset + leaf.width)
        .max()
        .unwrap_or(0);
    if width == 0 || end - offset != width {
        return Err(unsupported(
            "assignment to a structure member whose members are not adjacent in its element",
        ));
    }
    let outer_width = aggregate
        .leaves()
        .iter()
        .map(|leaf| leaf.offset + leaf.width)
        .max()
        .unwrap_or(0);
    let element = ObjectPlace::Element {
        container,
        index,
        layout: target.layout.clone(),
        element: target.element.clone(),
        record: target.record.clone().map(Box::new),
    };
    Ok(Some((
        ObjectPlace::Member {
            outer: Box::new(element),
            offset,
            width,
            outer_width,
            r#type: member_type,
        },
        member,
    )))
}

/// The target that native expression `root` assigns when it is a class
/// property of integral type, a select of one, or a select of an element
/// that a container holds by value: an [`LValue::Object`], whose selection
/// is that of a variable of the value's type (see `value_selects`).
pub(in crate::ast) fn object_place(
    root: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Option<LValue>> {
    // A place is found in the declarations of the scope.
    if !std::ptr::eq(native, tree.declarations()) {
        return Ok(None);
    }
    let mut base = ungroup(root, native);
    while let ExprKind::Select { expression, .. } = &native.expression(base).kind {
        base = ungroup(*expression, native);
    }
    // A member of a property of packed structure type, `h.p.m[1:0]`.
    let member = property_member_base(root, native, tree, session, dimensions)?;
    let (place, base) = if let Some((base, property, receiver)) = member {
        let place = property_place(property, receiver, native, tree, session, dimensions)?;
        (place, base)
    } else if let Some((property, receiver)) =
        objects::property(tree, session, base, native, dimensions)?
        && (property.field.handle.is_none() || property.string_array_field())
        && property.r#type.container().is_none()
        && !property.r#type.is_unpacked_struct_in(&session.types)
    {
        let place = property_place(property, receiver, native, tree, session, dimensions)?;
        (place, base)
    } else if let Some((element, target, container, index)) =
        containers::selected_element(root, tree, session, dimensions)?
    {
        containers::check_written_storage(root, tree, session, dimensions)?;
        (
            ObjectPlace::Element {
                container,
                index,
                layout: target.layout.clone(),
                element: target.element.clone(),
                record: target.record.clone().map(Box::new),
            },
            element,
        )
    } else if let Some((place, member)) =
        struct_member_place(root, native, tree, session, dimensions)?
    {
        containers::check_written_storage(root, tree, session, dimensions)?;
        (place, member)
    } else {
        return Ok(None);
    };
    let steps = value_selects::steps(root, base, native).ok_or_else(disagreement)?;
    let selection = value_selects::selection(
        OBJECT_VALUE,
        Expr::Ident(OBJECT_VALUE.into()),
        place.value_type(),
        &steps,
        native,
        tree,
        session,
        dimensions,
    )?;
    Ok(Some(LValue::Object {
        place: Box::new(place),
        select: Box::new(selection.lvalue),
        guards: selection.guards,
        whole: base,
    }))
}

pub(in crate::ast) fn selected_lvalue(
    root: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    net: bool,
) -> Converted<LValue> {
    let mut base = root;
    let mut suffix = Vec::new();
    while let ExprKind::Select {
        expression,
        dimension,
    } = &native.expression(base).kind
    {
        suffix.push(&dimension.kind);
        base = *expression;
    }
    suffix.reverse();
    if let Some(element) = element_members::element_member(base, native, tree, session, dimensions)
    {
        return indexed_members::lvalue(element, &suffix, native, tree, session, dimensions, net);
    }
    let (parts, qualified) = path(base, native, tree, session, dimensions)?;
    if suffix.is_empty() && parts.len() > 1 {
        return packed_structs::whole_member(tree, parts, qualified, dimensions);
    }
    let mut finish = |name: String, context: &PackedDimensions, strict: bool| {
        select_suffix(
            name, &suffix, native, tree, session, context, dimensions, strict, net,
        )
    };
    if parts.len() > 1 {
        packed_structs::select_member(tree, parts, qualified, dimensions, finish)
    } else {
        finish(
            qualified.unwrap_or_else(|| parts[0].clone()),
            dimensions,
            false,
        )
    }
}

/// The selection that `suffix`, the selects of a native expression, make of
/// variable `name`, whose layout `context` holds; `strict` rejects constant
/// indices outside it, and `net` selects of a net. The indices and bounds
/// are expressions of the scope `scope`, where a member's `context` does not
/// stand for the variable that holds the member.
#[allow(clippy::too_many_arguments)]
pub(in crate::ast::expression_binding) fn select_suffix(
    name: String,
    suffix: &[&DimensionKind],
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
    scope: &PackedDimensions,
    strict: bool,
    net: bool,
) -> Converted<LValue> {
    if context.get(&name).is_some_and(|ty| {
        ty.members
            .first()
            .is_some_and(packed_structs::PackedMember::is_tagged)
            && suffix.len() >= ty.unpacked.len() + ty.packed.len()
    }) {
        return Err(unsupported("bit-select or part-select of a tagged union"));
    }
    if context
        .get(&name)
        .is_some_and(|ty| ty.chandle && suffix.len() > ty.unpacked.len())
    {
        return Err(chandles::packed_select());
    }
    if virtual_interfaces::declarations(session).is_some()
        && context.get(&name).is_some_and(|shape| {
            suffix.len() > shape.unpacked.len()
                && virtual_interfaces::holds_virtual_interface(shape, tree, session, context)
        })
    {
        return Err(unsupported(
            "bit-select or part-select of a virtual interface",
        ));
    }
    if context
        .get(&name)
        .is_some_and(|ty| ty.real && suffix.len() > ty.unpacked.len())
    {
        return Err(unsupported("bit-select or part-select of a real variable"));
    }
    let mut indices = Vec::new();
    let mut range = None;
    let mut ranged = false;
    for dimension in suffix {
        if ranged {
            return Err(unsupported("select following a part-select"));
        }
        ranged = !matches!(dimension, DimensionKind::Index(_));
        match dimension {
            DimensionKind::Index(id) => {
                let index = runtime_index_value(*id, native, tree, session, scope)?;
                indices.push(selects::self_determined_index(tree, index, scope))
            }
            DimensionKind::Range { left, right } => {
                for bound in [*left, *right] {
                    validation::reject_object_method_calls(
                        bound,
                        "a bound of a part-select",
                        native,
                        tree,
                        session,
                        scope,
                    )?;
                }
                range = Some((
                    index_value(*left, native, tree, session, scope)?,
                    index_value(*right, native, tree, session, scope)?,
                    false,
                ))
            }
            DimensionKind::Indexed {
                base,
                operator,
                width,
            } => {
                validation::reject_object_method_calls(
                    *width,
                    "the width of an indexed part-select",
                    native,
                    tree,
                    session,
                    scope,
                )?;
                let start = runtime_index_value(*base, native, tree, session, scope)?;
                let width = index_value(*width, native, tree, session, scope)?;
                if !net
                    && !strict
                    && indices.len() + 1 == suffix.len()
                    && let Some(slice) = selects::indexed_unpacked_slice(
                        tree,
                        &name,
                        &indices,
                        &start,
                        &width,
                        operator == "+:",
                        context,
                    )
                {
                    return Ok(slice);
                }
                let ((msb, lsb), dynamic) = if net {
                    let width = eval_ast_const_expr(&tree.functions, &width, &context.const_env)
                        .ok_or_else(|| {
                            unsupported("indexed part-select width that is not constant")
                        })?;
                    (
                        selects::indexed_select_bounds_values(
                            tree,
                            start,
                            operator == "+:",
                            width,
                            (Some(&name), indices.len()),
                            context,
                        )?,
                        false,
                    )
                } else {
                    selects::indexed_range_values(
                        tree,
                        &name,
                        start,
                        width,
                        operator == "+:",
                        indices.len(),
                        context,
                    )?
                };
                range = Some((msb, lsb, dynamic));
            }
            _ => return Err(unsupported("select dimension")),
        }
    }
    if strict
        && !selects::constant_packed_indices_in_range(&tree.functions, &name, &indices, context)
    {
        return Err(unsupported(format!(
            "constant select of `{name}` outside its declared range"
        )));
    }
    // Non-strict normalized single packed dimensions (such as loaded class
    // property values) hold 0-based bit offsets, so dynamic indexed selects
    // must flatten through `lvalue_from_range`. Strict structure-member views
    // also set `normalize_single` for constant/bit selects, but pass declared
    // coordinates into `dynamic_member_select`.
    let normalize_single = !strict
        && indices.is_empty()
        && context.get(&name).is_some_and(|variable| {
            variable.unpacked.is_empty()
                && variable.packed.len() == 1
                && variable.packed[0].normalize_single
        });
    match range {
        Some((msb, lsb, true)) if !normalize_single => Ok(LValue::Select {
            name,
            msb,
            lsb,
            signed: false,
            array_slice_width: None,
            array_slice_reversed: false,
            window: None,
            is_2state: false,
        }),
        Some((msb, lsb, _)) => {
            selects::lvalue_from_range(tree, name, indices, msb, lsb, !net && !strict, context)
        }
        None => selects::lvalue_from_indices(tree, name, indices, context),
    }
}

/// A packed member may carry a type conversion around its underlying variable.
pub(in crate::ast) fn writable_system_actual(
    id: ExprId,
    native: &Declarations,
    value: &Expr,
    dimensions: &PackedDimensions,
) -> bool {
    let mut id = ungroup(id, native);
    while let ExprKind::Select { expression, .. } = native.expression(id).kind {
        id = ungroup(expression, native);
    }
    if matches!(native.expression(id).kind, ExprKind::Member { .. }) {
        expressions::member_actual_is_writable(value, dimensions)
    } else {
        expressions::query_actual_is_writable(value, dimensions)
    }
}
