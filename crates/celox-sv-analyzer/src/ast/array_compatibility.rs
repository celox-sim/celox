//! Assignment compatibility of unpacked arrays (IEEE 1800-2023 7.6).
//!
//! An unpacked array value is copied element by element, so it can only be
//! assigned to an array whose element type is equivalent (6.22.2) and whose
//! dimensions have the same element counts. Every assignment-like context
//! (10.8) follows this rule, including subroutine arguments of any direction
//! and the items of an assignment pattern.

use super::*;

use typecheck::UnpackedArrayType;

/// The identity of the element type of `shape` when it is not described by
/// its width, state count and signedness alone (IEEE 1800-2023 6.22.2): a
/// named type is equivalent only to itself.
fn element_identity(shape: &VariableDimensions, table: &semantic_types::TyTable) -> Option<String> {
    if let Some(class) = shape.class_in(table) {
        return Some(format!("class {class}"));
    }
    if shape.string {
        return Some("string".into());
    }
    if shape.real {
        return Some("real".into());
    }
    // The modport is part of the type (25.9), which the semantic type of
    // the array's element tells.
    let mut element = shape.bound(table);
    while let Some(semantic_types::TyData::Array { element: inner, .. }) =
        element.map(|id| table.data(id))
    {
        element = Some(*inner);
    }
    if let Some(id) = element
        && let semantic_types::TyData::VirtualInterface { .. } = table.data(id)
    {
        return Some(table.spell(id));
    }
    if let Some(aggregate) = shape.unpacked_struct_in(table) {
        return Some(format!("struct {}", aggregate.identity()));
    }
    let domain = shape.enumeration_in(table).domain?;
    // A named enumeration is its typedef; an anonymous one is told apart by
    // its members.
    Some(match type_names::declaration_of(shape) {
        Some(declaration) => format!("enum {declaration}"),
        None => format!(
            "enum {{{}}}",
            domain
                .members
                .iter()
                .map(|member| format!("{}={}", member.name, domain.value_of(member)))
                .collect::<Vec<_>>()
                .join(",")
        ),
    })
}

/// The type of an unpacked array of `shape`, or `None` when `shape` is not an
/// unpacked array or its type cannot be resolved.
pub(super) fn unpacked_array_type(
    functions: &const_functions::ConstantFunctions,
    table: &semantic_types::TyTable,
    shape: &VariableDimensions,
    dims: &PackedDimensions,
) -> Option<UnpackedArrayType> {
    Some(UnpackedArrayType {
        element: element_identity(shape, table),
        ..unpacked_array_sizes(functions, shape, dims)?
    })
}

/// [`unpacked_array_type`] without the identity of its element, for a reader
/// of its sizes only.
pub(super) fn unpacked_array_sizes(
    functions: &const_functions::ConstantFunctions,
    shape: &VariableDimensions,
    dims: &PackedDimensions,
) -> Option<UnpackedArrayType> {
    if shape.unpacked.is_empty() {
        return None;
    }
    let count = |width: &ConstExpr| {
        eval_ast_const_expr(functions, width, &dims.const_env)
            .and_then(|width| usize::try_from(width).ok())
    };
    Some(UnpackedArrayType {
        dims: shape
            .unpacked
            .iter()
            .map(|dimension| count(&dimension.width))
            .collect::<Option<_>>()?,
        element_width: shape.packed.iter().try_fold(1usize, |width, dimension| {
            width.checked_mul(count(&dimension.width)?)
        })?,
        signed: shape.signed,
        four_state: !shape.is_2state,
        element: None,
    })
}

/// How fixed-size unpacked arrays of types `actual` and `target` are
/// spelled if the first may not be assigned to the second (IEEE 1800-2023
/// 7.6): their elements are not equivalent types or they have another
/// number of elements.
pub(super) fn incompatible_types(
    table: &semantic_types::TyTable,
    actual: semantic_types::TyId,
    target: semantic_types::TyId,
) -> Option<(String, String)> {
    let fixed = |id| {
        matches!(
            table.data(id),
            semantic_types::TyData::Array {
                kind: semantic_types::ArrayKind::Fixed(_),
                ..
            }
        )
    };
    // A fixed-size array takes another array of equivalent elements: a
    // fixed-size one of as many, or a dynamically sized one, whose size is
    // checked at run time (IEEE 1800-2023 7.6).
    let array = |id| matches!(table.data(id), semantic_types::TyData::Array { .. });
    (array(actual) && fixed(target) && table.assignable_array(actual, target).is_err())
        .then(|| (table.spell(actual), table.spell(target)))
}

/// How fixed-size unpacked arrays of `actual` and `target` are spelled if
/// the first may not be assigned to the second (see [`incompatible_types`]).
pub(super) fn incompatible(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    actual: &VariableDimensions,
    target: &VariableDimensions,
    dims: &PackedDimensions,
) -> Option<(String, String)> {
    let table = &mut session.types;
    let actual = actual.type_id(table, &tree.functions, &dims.const_env)?;
    let target = target.type_id(table, &tree.functions, &dims.const_env)?;
    incompatible_types(table, actual, target)
}

/// The shape of a variable `name` after `indices` index selects, when that
/// is still an unpacked array.
pub(super) fn selected_unpacked_shape(
    name: &str,
    indices: usize,
    dims: &PackedDimensions,
) -> Option<VariableDimensions> {
    let shape = dims.get(name)?;
    let unpacked = shape
        .unpacked
        .get(indices..)
        .filter(|rest| !rest.is_empty())?;
    // A subarray has the element type of the whole array; `$typename`
    // compares the declared dimensions before it uses the declared type.
    Some(shape.subarray(unpacked.to_vec()))
}

/// The variable an expression selects from, as the dotted path of its
/// name, with how many index selects it makes and the element count of a
/// slice it ends with: a variable, one of its subarrays selected by
/// indices, or a slice of either with a constant element count. Other
/// expressions (member selects, calls, concatenations) are not resolved.
fn native_selection(
    mut id: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Option<(String, usize, Option<u128>)> {
    use celox_sv_syntax::{DimensionKind, ExprKind};
    let native = tree.declarations();
    let mut constant = |id| {
        constant_binding::bind(id, tree, session, dims)
            .ok()
            .flatten()
            .and_then(|value| eval_ast_const_expr(&tree.functions, &value, &dims.const_env))
    };
    let mut indices = 0;
    // A slice selects from the dimension that the indices inside it leave
    // first; only the last select of an operand can be one (7.4.6).
    let mut slice = None;
    let mut outermost = true;
    loop {
        match &native.expression(id).kind {
            ExprKind::Group(inner) => id = *inner,
            ExprKind::Select {
                expression,
                dimension,
            } => {
                match &dimension.kind {
                    DimensionKind::Index(_) => indices += 1,
                    DimensionKind::Range { left, right } if outermost => {
                        let count = constant(*left)?
                            .abs_diff(constant(*right)?)
                            .checked_add(1)?;
                        slice = Some(count);
                    }
                    DimensionKind::Indexed { width, .. } if outermost => {
                        slice = Some(u128::try_from(constant(*width)?).ok()?);
                    }
                    _ => return None,
                }
                outermost = false;
                id = *expression;
            }
            // A hierarchical name is known by its dotted path.
            ExprKind::Name(_) | ExprKind::Member { .. } => {
                return Some((dotted_path(id, native)?, indices, slice));
            }
            _ => return None,
        }
    }
}

/// The shape of the unpacked array an expression names (see
/// [`native_selection`]).
pub(super) fn native_unpacked_shape(
    id: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Option<VariableDimensions> {
    let (path, indices, slice) = native_selection(id, tree, session, dims)?;
    let mut shape = selected_unpacked_shape(&path, indices, dims)?;
    // The selection has the type of the selected array (or of a slice of
    // it), which binds its shape.
    if let Some(ty) = native_unpacked_type(id, tree, session, dims) {
        shape.bind_to(&session.types, ty);
    }
    if let Some(count) = slice {
        let count = ConstExpr::Literal(count.to_string());
        shape.unpacked_mut()[0] = UnpackedDimension {
            left: ConstExpr::Literal("0".into()),
            right: ConstExpr::Binary {
                left: Box::new(count.clone()),
                op: BinaryOp::Sub,
                right: Box::new(ConstExpr::Literal("1".into())),
            },
            width: count,
        };
    }
    Some(shape)
}

/// The type of the unpacked array an expression names (see
/// [`native_selection`]): each index select takes an element of the array,
/// and a slice is a fixed-size array of its element count (7.4.6).
fn native_unpacked_type(
    id: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Option<semantic_types::TyId> {
    use semantic_types::{ArrayKind, Range, TyData};
    let (path, indices, slice) = native_selection(id, tree, session, dims)?;
    let table = &mut session.types;
    let mut ty = dims
        .get(&path)?
        .type_id(table, &tree.functions, &dims.const_env)?;
    for _ in 0..indices {
        let TyData::Array { element, .. } = table.data(ty) else {
            return None;
        };
        ty = *element;
    }
    if let Some(count) = slice {
        let &TyData::Array { element, .. } = table.data(ty) else {
            return None;
        };
        ty = table.intern(TyData::Array {
            kind: ArrayKind::Fixed(Range {
                left: 0,
                right: i128::try_from(count).ok()?.checked_sub(1)?,
            }),
            element,
        });
    }
    Some(ty)
}

/// The dotted path of a name or a hierarchical name `a.b.c`.
fn dotted_path(
    id: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
) -> Option<String> {
    use celox_sv_syntax::ExprKind;
    match &native.expression(id).kind {
        ExprKind::Name(name) => Some(instances::normalize_identifier(&name.spelling)),
        ExprKind::Member {
            expression,
            separator,
            name,
        } if separator == "." => Some(format!(
            "{}.{}",
            dotted_path(*expression, native)?,
            instances::normalize_identifier(&name.spelling)
        )),
        // An item of a package is known by its qualified name (26.3).
        ExprKind::Member {
            expression,
            separator,
            name,
        } if separator == "::" => {
            let ExprKind::Name(package) = &native.expression(*expression).kind else {
                return None;
            };
            Some(format!(
                "{}::{}",
                instances::normalize_identifier(&package.spelling),
                instances::normalize_identifier(&name.spelling)
            ))
        }
        _ => None,
    }
}

/// Check that the unpacked array value of native expression `id` may be
/// assigned to an array of `target` (IEEE 1800-2023 7.6). Each operand of a
/// conditional operator that selects the value is checked (11.4.11).
pub(super) fn check_native_unpacked_assignment(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: celox_sv_syntax::ExprId,
    target: &VariableDimensions,
    context: impl Fn() -> String,
    dims: &PackedDimensions,
) -> Converted<()> {
    let target = target.type_id(&mut session.types, &tree.functions, &dims.const_env);
    check_assignment(tree, session, id, target, &context, dims)
}

/// A clockvar names the signal through its block. The type of a
/// selection already includes the bounds of any slice (7.4.5). Check
/// the array assignment before the drive saves the payload as bits.
pub(super) fn check_clockvar_drive(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    left: celox_sv_syntax::ExprId,
    right: celox_sv_syntax::ExprId,
    dims: &PackedDimensions,
) -> Converted<()> {
    let target = expression_types::type_of(tree, session, left, tree.declarations(), dims).ok();
    check_assignment(
        tree,
        session,
        right,
        target,
        &|| "synchronous drive".into(),
        dims,
    )
}

fn check_assignment(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: celox_sv_syntax::ExprId,
    target: Option<semantic_types::TyId>,
    context: &dyn Fn() -> String,
    dims: &PackedDimensions,
) -> Converted<()> {
    let native = tree.declarations();
    let expr = native.expression(expression_binding::ungroup(id, native));
    if let celox_sv_syntax::ExprKind::Conditional {
        then_expression,
        else_expression,
        ..
    } = &expr.kind
    {
        check_assignment(tree, session, *then_expression, target, context, dims)?;
        return check_assignment(tree, session, *else_expression, target, context, dims);
    }
    // A selection of a variable is typed through its declaration; any other
    // expression, such as a call returning an array, by its own type.
    let actual = native_unpacked_type(id, tree, session, dims)
        .or_else(|| expression_types::type_of(tree, session, id, tree.declarations(), dims).ok());
    let Some((actual, target)) = actual.zip(target) else {
        return Ok(());
    };
    // An array value given to a fixed-size array is judged by the type
    // table (see `assignments::check_types`); other values are checked by
    // their own kind.
    let table = &session.types;
    let array = matches!(table.data(actual), semantic_types::TyData::Array { .. });
    let fixed = matches!(
        table.data(target),
        semantic_types::TyData::Array {
            kind: semantic_types::ArrayKind::Fixed(_),
            ..
        }
    );
    if fixed && !array && is_scalar_operand(id, native) {
        // A value that is no unpacked array, such as an integral or real
        // variable, an element of an array or an operation on them, is not
        // assignment compatible with a fixed-size unpacked array (7.6).
        // Celox assigns a packed value of the array's size bit for bit.
        let rejected = match table.data(actual) {
            semantic_types::TyData::Packed(packed) => {
                fixed_array_bits(table, target) != Some(packed.bits())
            }
            semantic_types::TyData::Real
            | semantic_types::TyData::Shortreal
            | semantic_types::TyData::String
            | semantic_types::TyData::UnpackedStruct(_)
            | semantic_types::TyData::Null => true,
            _ => false,
        };
        if rejected {
            return Err(AnalyzerError::NotUnpackedArray {
                context: context(),
                target: table.spell(target),
            });
        }
    }
    // Selecting the last unpacked dimension leaves a packed target.
    // An array cannot drive that element even at the same bit width.
    if array && (fixed || matches!(table.data(target), semantic_types::TyData::Packed(_))) {
        return assignments::check_types(tree, session, dims, actual, target, context);
    }
    note_packed_assignment(tree, session, expr, actual, target);
    Ok(())
}

/// The bits of fixed-size unpacked array type `id` of packed elements.
fn fixed_array_bits(table: &semantic_types::TyTable, mut id: semantic_types::TyId) -> Option<u128> {
    if !matches!(table.data(id), semantic_types::TyData::Array { .. }) {
        return None;
    }
    let mut count = 1u128;
    loop {
        match table.data(id) {
            semantic_types::TyData::Array {
                kind: semantic_types::ArrayKind::Fixed(range),
                element,
            } => {
                count = count.checked_mul(range.size())?;
                id = *element;
            }
            semantic_types::TyData::Packed(packed) => return count.checked_mul(packed.bits()),
            _ => return None,
        }
    }
}

/// Describe a value that the packed-to-unpacked extension can copy.
/// Context-typed patterns, streams,
/// and string literals that can initialize byte arrays (5.9) have their own rules.
pub(super) fn packed_value(
    kind: &celox_sv_syntax::ExprKind,
    actual: &semantic_types::TyData,
) -> Option<crate::ir::ArrayAssignmentValue> {
    use crate::ir::ArrayAssignmentValue;
    use celox_sv_syntax::ExprKind;
    let semantic_types::TyData::Packed(packed) = actual else {
        return None;
    };
    match kind {
        ExprKind::Concatenation(parts) => Some(ArrayAssignmentValue::PackedConcat {
            bits: packed.bits(),
            parts: parts.len() as u128,
        }),
        ExprKind::Pattern { .. } | ExprKind::Streaming { .. } => None,
        ExprKind::Literal(text) if text.starts_with('"') => None,
        ExprKind::Literal(text)
            if casts::resize_unbased_fill_literal_for_cast(text, 1, false).is_some() =>
        {
            Some(ArrayAssignmentValue::UnbasedFill)
        }
        _ => Some(ArrayAssignmentValue::Packed(packed.bits())),
    }
}

pub(super) fn fixed_unpacked_value(
    table: &semantic_types::TyTable,
    target: semantic_types::TyId,
) -> Option<crate::ir::ArrayAssignmentValue> {
    use semantic_types::{ArrayKind, TyData};
    let TyData::Array {
        kind: ArrayKind::Fixed(range),
        element,
    } = table.data(target)
    else {
        return None;
    };
    Some(crate::ir::ArrayAssignmentValue::FixedUnpacked {
        bits: fixed_array_bits(table, target)?,
        packed_elements: matches!(table.data(*element), TyData::Packed(_)).then(|| range.size()),
    })
}

fn note_packed_assignment(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expr: &celox_sv_syntax::Expr,
    actual: semantic_types::TyId,
    target: semantic_types::TyId,
) {
    let table = &session.types;
    if let Some(target) = fixed_unpacked_value(table, target)
        && packed_value(&expr.kind, table.data(actual))
            .is_some_and(|value| value.uses_packed_to_unpacked_extension(target))
    {
        warnings::append(
            &mut session.diagnostics,
            [warnings::AnalyzerWarning::PackedToUnpackedAssignment {
                site: procedural::source_span(expr.tokens, tree),
            }],
        );
    }
}

/// Diagnose the extension in an initializer already checked by its binder.
pub(super) fn note_packed_initializer(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    root: celox_sv_syntax::ExprId,
    target: &VariableDimensions,
    dims: &PackedDimensions,
) {
    if target.unpacked.is_empty() {
        return;
    }
    let Some(target) = target.type_id(&mut session.types, &tree.functions, &dims.const_env) else {
        return;
    };
    let native = tree.declarations();
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        let id = expression_binding::ungroup(id, native);
        let expr = native.expression(id);
        if let celox_sv_syntax::ExprKind::Conditional {
            then_expression,
            else_expression,
            ..
        } = expr.kind
        {
            pending.extend([else_expression, then_expression]);
        } else if let Ok(actual) = expression_types::type_of(tree, session, id, native, dims) {
            note_packed_assignment(tree, session, expr, actual, target);
        }
    }
}

/// Whether native expression `id` is a number, a name, a select, a cast or
/// an operator, whose value has the type of its operands: not a string
/// literal, which an unpacked array of bytes takes (5.9), an unbased
/// unsized literal, which Celox fills an unpacked array with, an
/// assignment pattern, a concatenation or a stream, which an unpacked
/// array may take as its elements (IEEE 1800-2023 10.9, 10.10, 11.4.14).
/// A call of a user function is one; one that returns an unpacked array has
/// that type.
fn is_scalar_operand(id: celox_sv_syntax::ExprId, native: &celox_sv_syntax::Declarations) -> bool {
    use celox_sv_syntax::ExprKind;
    match &native
        .expression(expression_binding::ungroup(id, native))
        .kind
    {
        ExprKind::Literal(text) => !text.starts_with(['"', '\'']),
        // A system function, such as `$cast`, has the type of its own
        // definition.
        ExprKind::Call { expression, .. } => !matches!(
            &native.expression(*expression).kind,
            ExprKind::Name(name) if name.spelling.starts_with('$')
        ),
        kind => matches!(
            kind,
            ExprKind::Name(_)
                | ExprKind::Select { .. }
                | ExprKind::Member { .. }
                | ExprKind::Unary { .. }
                | ExprKind::Binary { .. }
                | ExprKind::Cast { .. }
        ),
    }
}
