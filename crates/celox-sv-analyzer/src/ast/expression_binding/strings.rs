//! `string` operands (IEEE 1800-2023 6.16).
//!
//! A string variable holds a heap handle, so the integral operators would
//! act on handles. Expressions with a string operand are rewritten into
//! [`Callee::String`] calls instead, which the frontend lowers to heap
//! operations. Equality stays an integral comparison of handles: equal
//! strings have equal handles.

use super::*;

/// Whether `expr` has type `string`.
pub(in crate::ast) fn string_value(expr: &Expr, dimensions: &PackedDimensions) -> bool {
    match expr {
        Expr::Call {
            callee:
                Callee::System(
                    crate::system_functions::SystemFunction::Sampled
                    | crate::system_functions::SystemFunction::Past,
                ),
            args,
            ..
        } => matches!(args.first(), Some(Some(arg)) if string_value(arg, dimensions)),
        Expr::Call {
            callee:
                Callee::System(crate::system_functions::SystemFunction::Process(
                    celox_design::ProcessOp::GetRandstate,
                )),
            ..
        } => true,
        Expr::Ident(name) => dimensions
            .get(name)
            .is_some_and(|ty| ty.string && ty.unpacked.is_empty()),
        Expr::Call {
            callee: Callee::String(op),
            ..
        } => op.returns_string(),
        Expr::Call {
            callee: Callee::Subroutine(name),
            ..
        } => {
            dimensions
                .functions
                .get(name)
                .is_some_and(|function| function.return_string)
                || dimensions
                    .function_return_types
                    .get(name)
                    .is_some_and(|metadata| metadata.string)
        }
        Expr::Call {
            callee: Callee::Object(op),
            ..
        } => {
            matches!(**op, ObjectOp::Load(field) if field.single_string_handle())
                || matches!(**op, ObjectOp::Pattern(_))
                // A member of the options of a covergroup that is a string.
                || matches!(
                    &**op,
                    ObjectOp::Coverage(
                        op @ (crate::system_functions::CoverageOp::GetOption { .. }
                            | crate::system_functions::CoverageOp::GetTypeOption { .. })
                    ) if op.returns_string()
                )
                || matches!(**op, ObjectOp::Container { op: ContainerOp::Get | ContainerOp::PopFront | ContainerOp::PopBack, ref layout } if layout.handle == Some(crate::system_functions::HandleProperty::String))
                || matches!(
                    **op,
                    ObjectOp::Stream(
                        crate::system_functions::StreamOp::ToString
                            | crate::system_functions::StreamOp::TakeString { .. }
                    )
                )
        }
        Expr::Mux {
            then_expr,
            else_expr,
            ..
        } => string_value(then_expr, dimensions) || string_value(else_expr, dimensions),
        _ => false,
    }
}

/// The number of strings in a fixed-size unpacked array expression.
pub(in crate::ast) fn array_elements(
    argument: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Option<usize>> {
    use semantic_types::{ArrayKind, TyData};
    let Ok(mut ty) =
        expression_types::type_of(tree, session, argument, tree.declarations(), dimensions)
    else {
        return Ok(None);
    };
    if !matches!(session.types.data(ty), TyData::Array { .. })
        || !matches!(
            session.types.data(session.types.fixed_element(ty)),
            TyData::String
        )
    {
        return Ok(None);
    }
    let mut count = 1usize;
    while let TyData::Array {
        kind: ArrayKind::Fixed(range),
        element,
    } = session.types.data(ty)
    {
        count = usize::try_from(range.size())
            .ok()
            .and_then(|size| count.checked_mul(size))
            .filter(|count| count.checked_mul(celox_design::HANDLE_WIDTH).is_some())
            .ok_or_else(|| unsupported("$bits of a string array that is too large"))?;
        ty = *element;
    }
    Ok(Some(count))
}

/// The bit-stream size of a string expression. A query may read its current
/// contents, but may not invoke a function returning a string (20.6.2).
pub(in crate::ast) fn bit_size(
    elements: usize,
    argument: ExprId,
    value: Expr,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    reject_dynamic_size_calls(argument, tree, session, dimensions)?;
    if !rereadable(&value) {
        return Err(unsupported(
            "$bits of a dynamically sized string expression with side effects",
        ));
    }
    if let Some(storage) =
        containers::native_type(argument, tree.declarations(), tree, session, dimensions)?
        && storage.fixed.is_some()
    {
        return containers::bit_size(&storage, value, &session.types);
    }
    Ok(call(StringOp::BitSize { elements }, vec![value]))
}

/// Check the authored operand before binding folds a call such as `$typename`
/// into a literal. Section 20.6.2 also applies inside patterns and conditionals.
pub(in crate::ast) fn reject_dynamic_size_calls(
    argument: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<()> {
    let native = tree.declarations();
    let mut pending = vec![argument];
    while let Some(id) = pending.pop() {
        let dynamic_call = match &native.expression(id).kind {
            ExprKind::Call { .. } => {
                id == argument
                    || native_string(tree, session, id, native, dimensions)
                    || expression_types::type_of(tree, session, id, native, dimensions)
                        .is_ok_and(|ty| session.types.bit_stream(ty) == Some(None))
            }
            ExprKind::Member { .. } => {
                method(tree, session, id, native, dimensions)
                    .is_some_and(|(op, _)| op.returns_string())
                    || enum_name(tree, session, id, native, dimensions)
                    || returns_string(tree, session, id, native, dimensions)
            }
            _ => false,
        };
        if dynamic_call {
            return Err(AnalyzerError::InvalidSystemTfCall {
                name: "$bits".into(),
                detail: "an enclosed function has a dynamically sized result".into(),
            });
        }
        pending.extend(parameters::skipped::children(id, native));
    }
    Ok(())
}

/// A call of string operation `op`.
pub(in crate::ast) fn call(op: StringOp, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::String(op),
        args: args.into_iter().map(Some).collect(),
        arg_order: Vec::new(),
    }
}

/// `expr` as a string: a string unchanged, or the bytes of an integral
/// value, as a string literal or a cast to `string` gives them.
pub(in crate::ast) fn to_string(expr: Expr, dimensions: &PackedDimensions) -> Expr {
    if string_value(&expr, dimensions) {
        expr
    } else {
        call(StringOp::FromBits, vec![expr])
    }
}

/// Give a range bound its string type in the IR, including when the value
/// is a packed selection containing an existing string handle.
pub(in crate::ast) fn range_bound(value: Expr, integral: bool) -> Expr {
    call(
        if integral {
            StringOp::FromBits
        } else {
            StringOp::FromHandle
        },
        vec![value],
    )
}

/// A binary operator with a string operand (11.4.4, 11.4.5, Table 6-9).
pub(in crate::ast) fn binary(
    op: &str,
    left: Expr,
    right: Expr,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    let left = to_string(left, dimensions);
    let right = to_string(right, dimensions);
    let compare = |op| Expr::Binary {
        left: Box::new(call(StringOp::Compare, vec![left.clone(), right.clone()])),
        op,
        right: Box::new(Expr::Literal("0".into())),
    };
    Ok(match op {
        "==" | "===" => Expr::Binary {
            left: Box::new(left),
            op: BinaryOp::Eq,
            right: Box::new(right),
        },
        "!=" | "!==" => Expr::Binary {
            left: Box::new(left),
            op: BinaryOp::Ne,
            right: Box::new(right),
        },
        "<" => compare(BinaryOp::Lt),
        "<=" => compare(BinaryOp::Le),
        ">" => compare(BinaryOp::Gt),
        ">=" => compare(BinaryOp::Ge),
        _ => return Err(unsupported(format!("operator `{op}` on a string operand"))),
    })
}

/// The arguments of string operation `op` after binding: the operands it
/// reads as strings are converted to strings.
pub(in crate::ast) fn operands(
    op: StringOp,
    operands: Vec<Expr>,
    dimensions: &PackedDimensions,
) -> Vec<Expr> {
    let strings = match op {
        // A format keeps its type: the frontend reads a literal one as text.
        StringOp::FromBits
        | StringOp::WildcardKeyText
        | StringOp::FromHandle
        | StringOp::Itoa(_)
        | StringOp::Realtoa
        | StringOp::Format { .. }
        | StringOp::Pattern(_) => 0,
        StringOp::Concat => usize::MAX,
        StringOp::Compare | StringOp::ICompare => 2,
        _ => 1,
    };
    operands
        .into_iter()
        .enumerate()
        .map(|(index, operand)| {
            // A concatenation converts each integral operand to its bytes.
            if index < strings {
                to_string(operand, dimensions)
            } else {
                operand
            }
        })
        .collect()
}

/// A declared name, including constant indices within an instance path.
pub(in crate::ast) fn alias_name(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Option<String> {
    type_binding::argument_alias(ungroup(id, native), native)
        .filter(|(_, selections)| selections.is_empty())
        .map(|(name, _)| name)
        .or_else(|| {
            interface_binding::is_handle_path(id, native)
                .then(|| {
                    interface_binding::actual_handle_key(
                        id,
                        tree,
                        session,
                        &dimensions.const_env,
                        &dimensions.type_aliases,
                    )
                    .ok()
                })
                .flatten()
        })
}

/// Whether native expression `id` has type `string`, as its type tells.
pub(in crate::ast) fn typed_string(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> bool {
    expression_types::type_of(tree, session, id, native, dimensions)
        .is_ok_and(|ty| matches!(session.types.data(ty), semantic_types::TyData::String))
}

/// Whether native expression `id` is an unpacked array, judged before it is
/// bound: a variable the scope declares with unpacked dimensions by its
/// shape, and a name or a member or element of a value by its semantic
/// type. Another expression is never one.
pub(in crate::ast) fn unpacked_array(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> bool {
    match &native.expression(ungroup(id, native)).kind {
        ExprKind::Name(name) => {
            if let Some(shape) = dimensions.get(&instances::normalize_identifier(&name.spelling)) {
                return !shape.unpacked.is_empty();
            }
        }
        ExprKind::Member { .. } | ExprKind::Select { .. } => {}
        _ => return false,
    }
    expression_types::type_of(tree, session, id, native, dimensions)
        .is_ok_and(|ty| matches!(session.types.data(ty), semantic_types::TyData::Array { .. }))
}

/// Whether native expression `id` has type `string`, judged before it is
/// bound: a string variable, or a method of a string value that returns one.
pub(in crate::ast) fn native_string(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> bool {
    // A local declaration takes precedence over retained import aliases,
    // including when its type is not string.
    if let ExprKind::Name(name) = &native.expression(ungroup(id, native)).kind
        && let Some(ty) = dimensions.get(&instances::normalize_identifier(&name.spelling))
    {
        return ty.string && ty.unpacked.is_empty();
    }
    if !dimensions.locator_iterators.is_empty()
        && let Ok(Some(Expr::Ident(index))) = locators::index(id, native, tree, session, dimensions)
        && dimensions.get(&index).is_some_and(|shape| shape.string)
    {
        return true;
    }
    if fixed_array_element(tree, session, id, native, dimensions) {
        return true;
    }
    // A virtual member has its interface declaration's type (25.9).
    // A clockvar has the type of its signal (14.5), including when a
    // modport exposes only the clocking block.
    if let ExprKind::Member {
        expression,
        separator,
        ..
    } = &native.expression(ungroup(id, native)).kind
        && separator == "."
        && (virtual_interfaces::native_type(tree, session, *expression, native, dimensions)
            .is_some()
            || virtual_interfaces::native_selected_member(tree, session, id, native, dimensions)
                .is_ok_and(|selected| selected.is_some())
            || clocking::clockvar_path(id, native, tree, session, dimensions)
                .is_some_and(|path| path.members.is_empty())
            || clocking::virtual_clockvar(id, native, tree, session, dimensions).is_some())
    {
        return typed_string(tree, session, id, native, dimensions);
    }
    // Hierarchical and interface names are bound to typed local aliases,
    // even when their native syntax is a dotted member expression.
    let alias = alias_name(tree, session, id, native, dimensions);
    if let Some(name) = alias {
        let imported = scope::imported(tree);
        if imported
            .member_binding(&name, dimensions)
            .as_deref()
            .or_else(|| imported.aliases.get(&name).map(String::as_str))
            .and_then(|binding| dimensions.get(binding))
            .is_some_and(|ty| ty.string && ty.unpacked.is_empty())
        {
            return true;
        }
    }
    match &native.expression(ungroup(id, native)).kind {
        ExprKind::Call { expression, .. } if matches!(&native.expression(*expression).kind, ExprKind::Member { expression: base, name, separator } if separator == "." && name.spelling == "get_randstate" && objects::native_class(tree, session, *base, native, dimensions).as_deref() == Some(super::super::processes::CLASS)) => {
            true
        }
        ExprKind::Select { expression, .. }
            if containers::native_type(*expression, native, tree, session, dimensions)
                .ok()
                .flatten()
                .is_some() =>
        {
            containers::native_type(*expression, native, tree, session, dimensions)
                .ok()
                .flatten()
                .is_some_and(|ty| {
                    ty.layout.handle == Some(crate::system_functions::HandleProperty::String)
                })
        }
        ExprKind::Call { expression, .. } if matches!(&native.expression(*expression).kind, ExprKind::Member { expression: base, name, .. } if matches!(name.spelling.as_str(), "pop_front" | "pop_back") && containers::native_type(*base, native, tree, session, dimensions).ok().flatten().is_some_and(|ty| ty.layout.handle == Some(crate::system_functions::HandleProperty::String))) => {
            true
        }
        ExprKind::Call { expression, .. } => {
            matches!(&native.expression(ungroup(*expression, native)).kind,
                ExprKind::Name(name) if matches!(name.spelling.as_str(), "$sformatf" | "$typename"))
                || method(tree, session, *expression, native, dimensions)
                    .is_some_and(|(op, _)| op.returns_string())
                || enum_name(tree, session, *expression, native, dimensions)
                || returns_string(tree, session, id, native, dimensions)
        }
        // `e.name` without parentheses (6.19.5.6, 6.19.5.7).
        ExprKind::Member { .. } if enum_name(tree, session, id, native, dimensions) => true,
        // A method called without parentheses (13.5.5).
        ExprKind::Member { .. }
            if objects::method(tree, session, id, native, dimensions)
                .is_ok_and(|method| method.is_some()) =>
        {
            returns_string(tree, session, id, native, dimensions)
        }
        // A string member of a container element of unpacked structure type.
        ExprKind::Member { .. }
            if containers::element_member(
                ungroup(id, native),
                native,
                tree,
                session,
                dimensions,
            )
            .ok()
            .flatten()
            .is_some() =>
        {
            containers::element_member(ungroup(id, native), native, tree, session, dimensions)
                .ok()
                .flatten()
                .is_some_and(|(ty, _)| {
                    ty.kind() == TypeKind::String && ty.unpacked_ranges().is_empty()
                })
        }
        // A string member of an unpacked structure variable.
        ExprKind::Member { .. }
            if unpacked_structs::native_member(
                ungroup(id, native),
                native,
                &session.types,
                dimensions,
            )
            .is_some() =>
        {
            unpacked_structs::native_member(ungroup(id, native), native, &session.types, dimensions)
                .and_then(|name| dimensions.get(&name))
                .is_some_and(|ty| ty.string && ty.unpacked.is_empty())
        }
        // A member of the options of a covergroup that is a string (IEEE
        // 1800-2023 19.10).
        ExprKind::Member { .. }
            if super::super::covergroups::result_type(tree, session, id, native, dimensions)
                .is_some_and(|ty| {
                    matches!(session.types.data(ty), semantic_types::TyData::String)
                }) =>
        {
            true
        }
        // A string property of a class object.
        _ => objects::property(tree, session, id, native, dimensions)
            .ok()
            .flatten()
            .is_some_and(|(property, _)| {
                property.field.handle == Some(crate::system_functions::HandleProperty::String)
                    && !property.string_array_field()
            }),
    }
}

/// The declared shape of a string array returned by a function.
pub(super) fn array_result(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Option<Type> {
    let ExprKind::Call { expression, .. } = native.expression(ungroup(id, native)).kind else {
        return None;
    };
    let name = super::direct::function_name(tree, session, expression, native, dimensions)?;
    dimensions
        .function_return_types
        .get(&name)
        .and_then(|metadata| metadata.pattern_type.as_ref())
        .or_else(|| {
            dimensions
                .functions
                .get(&name)
                .and_then(|function| function.return_type.as_ref())
        })
        .filter(|ty| ty.kind() == TypeKind::String && !ty.unpacked_ranges().is_empty())
        .cloned()
}

/// Only an index that consumes every unpacked dimension selects one string.
/// A slice or a remaining subarray is still an array, including extent one.
pub(in crate::ast) fn fixed_array_element(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    mut id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> bool {
    let mut indices = 0;
    loop {
        id = ungroup(id, native);
        match &native.expression(id).kind {
            ExprKind::Select {
                expression,
                dimension,
            } if matches!(dimension.kind, celox_sv_syntax::DimensionKind::Index(_)) => {
                indices += 1;
                id = *expression;
            }
            _ => break,
        }
    }
    // A scalar string inside an indexed record is a slice of the
    // record's bits, just like an element of a fixed string array.
    // Trailing indices apply only to the final member.
    if let ExprKind::Member { expression, .. } = native.expression(id).kind {
        let mut base = ungroup(expression, native);
        while let ExprKind::Member { expression, .. } = native.expression(base).kind {
            base = ungroup(expression, native);
        }
        if matches!(native.expression(base).kind, ExprKind::Select { .. })
            && let Ok(Some((_, ty))) = direct::member_context(id, native, tree, session, dimensions)
        {
            return ty.kind() == TypeKind::String && ty.unpacked_ranges().len() == indices;
        }
    }
    if indices == 0 {
        return false;
    }
    if let Some(ty) = array_result(id, native, tree, session, dimensions) {
        return ty.unpacked_ranges().len() == indices;
    }
    // A record field has its own dimensions, independent of any indices
    // selecting the enclosing record. Its elements hold string handles.
    if matches!(native.expression(id).kind, ExprKind::Member { .. }) {
        if let Some(name) = unpacked_structs::native_member(id, native, &session.types, dimensions)
            && let Some(ty) = dimensions.get(&name)
        {
            return ty.string && ty.unpacked.len() == indices;
        }
        if let Ok(Some((property, _))) = objects::property(tree, session, id, native, dimensions)
            && property.string_array_field()
        {
            return property.r#type.unpacked_ranges().len() == indices;
        }
        if let Ok(Some((ty, _))) = containers::element_member(id, native, tree, session, dimensions)
        {
            return ty.kind() == TypeKind::String && ty.unpacked_ranges().len() == indices;
        }
    }
    // Only the trailing selects consume the string array's dimensions.
    // The remaining path can still have generate or instance indices.
    let name = super::direct::call_name(tree, id, native)
        .or_else(|| alias_name(tree, session, id, native, dimensions));
    let imported = scope::imported(tree);
    name.and_then(|name| {
        dimensions.get(&name).or_else(|| {
            imported
                .member_binding(&name, dimensions)
                .as_deref()
                .or_else(|| imported.aliases.get(&name).map(String::as_str))
                .and_then(|binding| dimensions.get(binding))
        })
    })
    .is_some_and(|ty| ty.string && ty.unpacked.len() == indices)
}

/// Whether `id`, a call or a method named without parentheses, calls a
/// function or method that returns a `string`.
fn returns_string(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> bool {
    expression_types::function_result(tree, session, id, native, dimensions)
        .is_some_and(|ty| matches!(session.types.data(ty), semantic_types::TyData::String))
}

/// Whether native callee expression `id` names the `name` method of an
/// enumerated type (6.19.5.6).
fn enum_name(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> bool {
    enums::method(tree, session, id, native, dimensions)
        .ok()
        .flatten()
        .is_some_and(|(method, _, _)| method.returns_string())
}

/// The positional arguments of a string method, whether called as
/// an expression or as a statement (6.16). A handle is neither an
/// integral argument nor a string.
pub(in crate::ast) fn method_arguments(
    op: &StringOp,
    args: &[celox_sv_syntax::Argument],
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Vec<ExprId>> {
    let (_, count) = StringOp::method(&op.to_string()).expect("a method name");
    let values = args
        .iter()
        .map(|arg| arg.value.filter(|_| arg.name.is_none()))
        .collect::<Option<Vec<_>>>()
        .filter(|values| values.len() == count)
        .ok_or_else(|| unsupported(format!("arguments of string method `{op}`")))?;
    for &id in &values {
        virtual_interfaces::check_operator(tree, session, id, native, dimensions, "string method")?;
    }
    Ok(values)
}

/// The string method that native callee expression `id` names, with the
/// expression it is called on.
pub(in crate::ast) fn method(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Option<(StringOp, ExprId)> {
    let ExprKind::Member {
        expression,
        separator,
        name,
    } = &native.expression(ungroup(id, native)).kind
    else {
        return None;
    };
    if separator != "." {
        return None;
    }
    let (op, _) = StringOp::method(&name.spelling)?;
    if !native_string(tree, session, *expression, native, dimensions) {
        // A string parameter retains its declared type (6.20.2), even
        // though its constant value is stored as packed bytes. The normal
        // string operand conversion handles those bytes at the call.
        if op.updates_receiver() {
            return None;
        }
        let ty = expression_types::constant_binding(tree, session, *expression, native, dimensions)
            .ok()??
            .type_id(&mut session.types)?;
        if !matches!(session.types.data(ty), semantic_types::TyData::String) {
            return None;
        }
    }
    Some((op, *expression))
}
