//! Runtime and constant operands bind directly from native expression arenas.
use super::*;
use celox_sv_syntax::{Declarations, DimensionKind, ExprId, ExprKind};
mod calls;
mod chandles;
mod direct;
mod element_members;
pub(in crate::ast) use element_members::element_member as fixed_array_member;
mod enums;
mod format_patterns;
mod lvalues;
pub(super) mod objects;
mod references;
pub(in crate::ast) use references::check_actual as check_reference_actual;
#[cfg(test)]
mod selected;
mod streams;
mod strings;
pub(super) mod type_references;
pub(super) mod value_selects;
pub(super) use calls::{statement as call_statement, statement_root as call_statement_root};
pub(super) use chandles::{
    check_assignment as check_chandle_assignment, check_equality as check_chandle_equality,
    check_memory as check_chandle_memory, check_scalar as check_chandle_array_operand,
    check_target as check_chandle_target, holds_chandle, native_chandle,
    read as check_chandle_read, type_holds_chandle,
};
pub(super) use direct::bind_argument;
pub(super) use direct::interface_member_name;
pub(super) use direct::selected_lvalue;
pub(super) use direct::{
    arguments, array_value, bind_chandle_value, bind_discarded_value, bind_value,
    call_name as native_name, callable_name, cast_shape, cast_target_class, cast_target_native,
    check_argument, check_queue_argument, copied_in_target, formal_arguments, format_arguments,
    function_name, hierarchical_callee, hierarchical_member, holds_tagged, member_context,
    object_place, place_output, real_value, remove_real_division_guards, scoped_name,
    string_literal_bytes, string_literal_content, target_type, targets_tagged_union, ungroup,
    writable_system_actual,
};
pub(super) use enums::{domain as enum_domain, membership as enum_membership};
pub(in crate::ast) use format_patterns::ScopeName;
pub(super) use format_patterns::{
    aggregate_text as format_aggregate_text, bytes_literal, format as format_call, has_pattern,
    pattern as format_pattern, pattern_argument as format_pattern_argument, rewrite_format,
    rewrite_template, scoped_template,
};
pub(super) use lvalues::{integral_net_lvalue, net_lvalue, variable_lvalue};
pub(super) use objects::{
    Cast as ObjectCast, Receiver as ObjectReceiver,
    aggregate_property as object_aggregate_property, call_method as object_call_method,
    callee as call_callee, cast_to as object_cast_to, check_access as check_member_access,
    check_assignment as check_handle_assignment, check_member_declared, check_writable,
    class as object_class, constraint_mode_call as object_constraint_mode_call,
    constructor as object_constructor, method as object_method,
    method_result as object_method_result, named_class, native_class as object_native_class,
    property as object_property, rand_mode_call as object_rand_mode_call,
    receiver as object_receiver, static_property as object_static_property,
    static_property_declaration as object_static_property_declaration,
    static_rand_mode as object_static_rand_mode, this as object_this,
};
pub(super) use streams::{
    Receiver as StreamReceiver, Unpack as StreamUnpack, fixed_chandle_item, fixed_from_container,
    formatted_byte_sequence, free as stream_free, is_stream, pack as pack_stream,
    take as stream_take, unpack as stream_unpack,
};
pub(super) use strings::{
    alias_name, array_elements as string_array_elements, bit_size as string_bit_size,
    call as string_call, fixed_array_element as fixed_string_array_element,
    method as string_method, method_arguments as string_method_arguments, native_string,
    range_bound as string_range_bound, reject_dynamic_size_calls, string_value,
    to_string as string_operand, typed_string, unpacked_array,
};
/// A fixed array of packed values, strings or reals stored in the module or frame.
/// The bounds' directions affect traversal order only, which 11.4.13 leaves open.
pub(super) struct InsideArray {
    count: usize,
    element: ExprType,
    precision: Option<TypeKind>,
}

impl InsideArray {
    pub(super) fn of(
        id: ExprId,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        dims: &PackedDimensions,
    ) -> Converted<Self> {
        let unsupported_array = || unsupported("an unpacked array in the set of inside");
        let native = tree.declarations();
        // Fixed class properties are heap containers. Only a variable stored
        // as contiguous elements (or a selection of that variable) can be sliced.
        let mut base = ungroup(id, native);
        while let ExprKind::Select { expression, .. } = native.expression(base).kind {
            base = ungroup(expression, native);
        }
        let ExprKind::Name(name) = &native.expression(base).kind else {
            return Err(unsupported_array());
        };
        if !dims
            .get(&instances::normalize_identifier(&name.spelling))
            .is_some_and(|shape| !shape.unpacked.is_empty())
        {
            return Err(unsupported_array());
        }
        let mut ty = expression_types::type_of(tree, session, id, native, dims)?;
        let mut count = 1usize;
        while let semantic_types::TyData::Array {
            kind: semantic_types::ArrayKind::Fixed(range),
            element,
        } = session.types.data(ty)
        {
            let size = usize::try_from(range.size()).map_err(|_| unsupported_array())?;
            count = count.checked_mul(size).ok_or_else(unsupported_array)?;
            ty = *element;
        }
        let (width, signed, precision) = match session.types.data(ty) {
            semantic_types::TyData::Packed(packed) => (
                usize::try_from(packed.bits()).map_err(|_| unsupported_array())?,
                packed.signed,
                None,
            ),
            semantic_types::TyData::Real => (64, false, Some(TypeKind::Real)),
            semantic_types::TyData::Shortreal => (32, false, Some(TypeKind::Shortreal)),
            semantic_types::TyData::String => (classes::HANDLE_WIDTH, false, None),
            _ => return Err(unsupported_array()),
        };
        let element = ExprType { width, signed };
        // Each element becomes a comparison in the elaborated design.
        if count > 65_536 {
            return Err(unsupported(
                "inside set expansion above 65536 array elements",
            ));
        }
        if count.checked_mul(element.width).is_none() {
            return Err(unsupported_array());
        }
        Ok(Self {
            count,
            element,
            precision,
        })
    }

    pub(super) fn elements(&self, array: Expr) -> Converted<impl Iterator<Item = Expr> + '_> {
        // Reusing the expression below must not repeat an effectful call.
        if inlining::effectful(&array) {
            return Err(unsupported(
                "an effectful array expression in the set of inside",
            ));
        }
        // A selected row is represented by its payload bits. Recover the
        // element precision for each comparison, just as for a scalar read.
        let precision = if matches!(array, Expr::Ident(_)) {
            None
        } else {
            self.precision
        };
        Ok((0..self.count).map(move |index| {
            let offset = index * self.element.width;
            let selected = Expr::Select {
                expr: Box::new(array.clone()),
                msb: ConstExpr::Literal((offset + self.element.width - 1).to_string()),
                lsb: ConstExpr::Literal(offset.to_string()),
                signed: self.element.signed,
            };
            unpacked_structs::real_from_bits(precision, selected)
        }))
    }
}

/// An unpacked array of strings contributes string values to a membership
/// comparison even when its other operands have integral types.
pub(super) fn inside_string(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> bool {
    inside_element_type(tree, session, id, native, dimensions)
        .is_some_and(|ty| matches!(session.types.data(ty), semantic_types::TyData::String))
}

/// All packed operands contribute their width and signedness, including
/// the elements of unpacked arrays (11.4.13, 12.5.4).
pub(super) fn inside_context<'a>(
    mut types: impl Iterator<Item = Option<&'a semantic_types::TyData>>,
) -> Option<ExprType> {
    types.try_fold(
        ExprType {
            width: 1,
            signed: true,
        },
        |context, ty| {
            let semantic_types::TyData::Packed(packed) = ty? else {
                return None;
            };
            Some(ExprType {
                width: context.width.max(usize::try_from(packed.bits()).ok()?),
                signed: context.signed && packed.signed,
            })
        },
    )
}

/// The full set supplies one comparison context. Apply it before arithmetic
/// and before the selector is saved or split across comparisons (11.8.2).
pub(super) fn inside_selector(selector: Expr, context: Option<ExprType>) -> Expr {
    match context {
        Some(ExprType { width, signed }) => Expr::Resize {
            expr: Box::new(selector),
            width,
            signed,
        },
        None => selector,
    }
}

/// Size a fill before an inside set is lowered to individual comparisons.
pub(super) fn size_inside_fill(operand: &mut Expr, width: usize) {
    if let Expr::Literal(text) = operand
        && let Some(filled) = casts::resize_unbased_fill_literal_for_cast(text, width, false)
    {
        *text = filled;
    }
}

pub(super) fn inside_element_type(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Option<semantic_types::TyId> {
    let mut ty = expression_types::type_of(tree, session, id, native, dimensions).ok()?;
    while let semantic_types::TyData::Array { element, .. } = session.types.data(ty) {
        ty = *element;
    }
    Some(ty)
}

fn disagreement() -> AnalyzerError {
    AnalyzerError::Parse("invalid native expression ownership".into())
}
pub(super) fn bind(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    bind_value(root, tree.declarations(), tree, session, dimensions, None)
}

/// An unbounded range endpoint, written as `$` or as a parameter set to `$`.
pub(super) fn unbounded_endpoint(
    id: ExprId,
    native: &Declarations,
    dims: &PackedDimensions,
) -> bool {
    let ExprKind::Name(name) = &native.expression(ungroup(id, native)).kind else {
        return false;
    };
    name.spelling == "$"
        || parameters::is_unbounded(
            &ConstExpr::Ident(instances::normalize_identifier(&name.spelling)),
            &dims.const_env,
        )
}

/// Visit expressions in an inside set. The standalone endpoints in
/// [$:high] and [low:$] denote unbounded ranges (6.20.7, 11.4.13),
/// even inside a queue select where other uses of $ name its last index.
pub(super) fn push_inside_operands(
    items: &[celox_sv_syntax::Dimension],
    native: &Declarations,
    dims: &PackedDimensions,
    jobs: &mut Vec<ExprId>,
) {
    for item in items {
        match item.kind {
            DimensionKind::Index(value) => jobs.push(value),
            DimensionKind::Range { left, right } => {
                jobs.extend(
                    [left, right]
                        .into_iter()
                        .filter(|&id| !unbounded_endpoint(id, native, dims)),
                );
            }
            _ => {}
        }
    }
}

/// Bind a selected destination for values whose type depends on its
/// context: assignment patterns take the selected element type (10.8,
/// 10.9), and fixed chandle arrays may only be copied to compatible arrays.
pub(super) fn selected_assignment(
    left: ExprId,
    right: ExprId,
    lhs: &LValue,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Option<Expr>> {
    if matches!(lhs, LValue::Select { .. })
        && let Some(structure) =
            unpacked_structs::value_struct(left, tree.declarations(), tree, session, dimensions)
    {
        unpacked_structs::check_value(
            structure,
            right,
            tree.declarations(),
            tree,
            session,
            dimensions,
        )?;
    }
    let native = tree.declarations();
    let selected = match lhs {
        LValue::Select { .. } => true,
        LValue::Object { select, .. } => matches!(**select, LValue::Select { .. }),
        LValue::Ident(_) => false,
    };
    // A selected chandle array receives a value in its own array type,
    // even a fill literal. A packed selection must also check an opaque
    // array source or a virtual interface value against the selected type.
    if !selected
        || (!direct::needs_assignment_context(right, native)
            && chandles::array_operand(left, native, tree, session, dimensions).is_none()
            && chandles::array_operand(right, native, tree, session, dimensions).is_none()
            && virtual_interfaces::operand(tree, session, right, native, dimensions).is_none()
            // The destination supplies the nominal union type even for a
            // plain integral RHS. Its bits cannot set the tag (7.3.2).
            && !direct::targets_tagged_union(left, native, tree, session, dimensions)?)
    {
        return Ok(None);
    }
    // A selected target's type is the select typing's (`target_type`).
    let Some(ty) = direct::target_type(left, native, tree, session, dimensions)? else {
        return Ok(None);
    };
    let shape = procedural::dimensions_from_type(&ty);
    bind_value(right, native, tree, session, dimensions, Some(&shape)).map(Some)
}

/// Whether evaluating bound `value` again has no effects: its calls only
/// read strings, properties or container elements, or have no effects.
pub(super) fn rereadable(value: &Expr) -> bool {
    use system_functions::{ContainerOp, ObjectOp};
    let mut effects = false;
    lifetimes::visit_calls(value, &mut |callee, _| {
        effects |= match callee {
            Callee::String(_) | Callee::Checked { .. } => false,
            Callee::Object(_) if inlining::reads_only(callee) => false,
            Callee::Object(op) => !matches!(
                **op,
                ObjectOp::Container {
                    op: ContainerOp::Literal
                        | ContainerOp::Convert
                        | ContainerOp::Bound { .. }
                        | ContainerOp::Slice
                        | ContainerOp::IndexedSlice { .. }
                        | ContainerOp::Conditional
                        | ContainerOp::BitSize { .. },
                    ..
                }
            ),
            callee => callee.is_effectful(),
        }
    });
    !effects
}

/// The variable that `id`, a path through an interface, names: a signal of
/// the interface, bound as a variable of the scope.
pub(super) fn interface_variable(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Option<String> {
    let ExprKind::Member { .. } = &native.expression(id).kind else {
        return None;
    };
    let Ok((mut parts, None)) = direct::path(id, native, tree, session, dimensions) else {
        return None;
    };
    // A query may already have resolved the whole path to one signal,
    // e.g. a clockvar or the template for a virtual interface member.
    // Keep the signal's declared bounds instead of just its bit count.
    if dimensions.type_query && parts.len() == 1 {
        return parts.pop();
    }
    if parts.len() < 2 || !packed_structs::bind_interface_path(tree, &mut parts, dimensions) {
        return None;
    }
    let [variable] = parts.as_slice() else {
        return None;
    };
    Some(variable.clone())
}

/// Bind `right` as the value place `left` receives, which is written as
/// `lhs`: as [`expression`] does, and for a whole element of an array of
/// unpacked unions as a value of the union type (IEEE 1800-2023 7.3).
pub(super) fn assigned(
    left: ExprId,
    right: ExprId,
    native: &Declarations,
    lhs: &LValue,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    if matches!(lhs, LValue::Select { .. })
        && unpacked_structs::native_union(left, native, tree, session, dimensions)?.is_some()
        && let Some(shape) = crate::ast::dimensions::operand_shape(left, tree, session, dimensions)?
    {
        return bind_value(right, native, tree, session, dimensions, Some(&shape));
    }
    expression(right, native, lhs, tree, session, dimensions)
}

pub(super) fn expression(
    root: ExprId,
    native: &Declarations,
    lhs: &LValue,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    expression_inner(root, native, lhs, tree, session, dimensions).map_err(|error| {
        error.with_location(procedural::source_span_in(
            native.expression(root).tokens,
            native,
        ))
    })
}

fn expression_inner(
    root: ExprId,
    native: &Declarations,
    lhs: &LValue,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    // A place is assigned as a variable of its value's type.
    let (lhs, scope) = statements::variable_view(lhs, dimensions);
    let dimensions = &*scope;
    let shape = match lhs {
        LValue::Ident(name) => dimensions.get(name),
        _ => None,
    };
    // A stream fills its target (IEEE 1800-2023 11.4.14): a variable of its
    // shape, or a selection aligned to the left.
    if streams::is_stream(root, native) {
        let receiver = match shape {
            Some(shape) => streams::receiver(shape, &session.types, &tree.functions, dimensions)?,
            None => streams::selection_receiver(
                lhs,
                lvalue_expr_type(&tree.functions, lhs, dimensions)
                    .map(|ty| ty.width)
                    .ok_or_else(|| {
                        unsupported("streaming concatenation into a selection of unknown width")
                    })?,
                &tree.functions,
                dimensions,
            )?,
        };
        return streams::pack(root, Some(receiver), native, tree, session, dimensions);
    }
    if let Some(target) = shape.and_then(|shape| shape.container().map(|c| &**c)) {
        return containers::assignment(root, tree, session, dimensions, target);
    }
    // `new` creates an object of the class of the variable or of the
    // element of an array of handles (IEEE 1800-2023 8.7).
    let class = match lhs {
        LValue::Object { .. } => None,
        LValue::Ident(_) => {
            shape.and_then(|shape| objects::shape_class(shape, tree, session, dimensions))
        }
        LValue::Select {
            name,
            array_slice_width: None,
            ..
        } => dimensions
            .get(name)
            .filter(|shape| !shape.unpacked.is_empty())
            .and_then(|shape| objects::shape_class(shape, tree, session, dimensions)),
        LValue::Select { .. } => None,
    };
    if let Some(class) = class.as_deref() {
        if let Some(call) = objects::constructor(tree, session, root, native, dimensions, class)? {
            return Ok(call);
        }
        objects::check_assignment(tree, session, root, native, dimensions, class, || {
            "assignment".to_owned()
        })?;
    }
    let value = bind_value(root, native, tree, session, dimensions, shape)?;
    // A string literal or integral value assigned to a string becomes its
    // bytes (IEEE 1800-2023 6.16).
    Ok(
        if shape.is_some_and(|shape| shape.string && shape.unpacked.is_empty()) {
            string_operand(value, dimensions)
        } else {
            value
        },
    )
}

/// A scalar chandle can be tested as a Boolean. An unpacked array of
/// handles has no Boolean conversion (6.14, 7.6).
pub(super) fn condition(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Expr> {
    let native = tree.declarations();
    chandles::check_scalar(id, native, tree, session, dims)?;
    virtual_interfaces::check_operator(tree, session, id, native, dims, "condition")?;
    bind_chandle_value(id, native, tree, session, dims, None)
}

pub(super) fn value(
    root: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    bind_value(root, native, tree, session, dimensions, None)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deep_native_runtime_groups_and_native_literal_values() {
        let session = &mut Session::default();
        let path = Path::new("native-runtime-groups.sv");
        let tree =
            crate::source_tree::parse_source("module M(output int y); assign y=7; endmodule", path)
                .unwrap();
        let tree = AnalysisContext::unspecialized(&tree);
        let lhs = LValue::Ident("y".into());
        let source = format!(
            "module M; assign y={}7{}; endmodule",
            "(".repeat(10_000),
            ")".repeat(10_000)
        );
        let native = celox_sv_syntax::Declarations::parse(&source, path).unwrap();
        let root = native.assign_statements[0].assignments[0].right;
        assert_eq!(
            expression(
                root,
                &native,
                &lhs,
                &tree,
                session,
                &PackedDimensions::default()
            )
            .unwrap(),
            Expr::Literal("7".into())
        );
        for (text, expected) in [("8", 8), ("7+8", 15)] {
            let native = celox_sv_syntax::Declarations::parse(
                &format!("module M;assign y={text};endmodule"),
                path,
            )
            .unwrap();
            let root = native.assign_statements[0].assignments[0].right;
            let value = expression(
                root,
                &native,
                &lhs,
                &tree,
                session,
                &PackedDimensions::default(),
            )
            .unwrap();
            assert_eq!(
                expr_to_const(session, value).and_then(|value| eval_ast_const_expr(
                    &tree.functions,
                    &value,
                    &ConstEnv::default()
                )),
                Some(expected)
            );
        }
    }
}

#[cfg(test)]
mod query_depth_tests {
    use super::*;
    #[test]
    fn deeply_nested_bits_uses_native_jobs_on_default_stack() {
        let session = &mut Session::default();
        let tree = std::thread::Builder::new()
            .stack_size(128 * 1024 * 1024)
            .spawn(|| {
                let source = format!(
                    "module M;parameter N={}1{};endmodule",
                    "$bits(".repeat(500),
                    ")".repeat(500)
                );
                crate::source_tree::parse_source(&source, Path::new("deep-native-bits.sv")).unwrap()
            })
            .unwrap()
            .join()
            .unwrap();
        let tree = AnalysisContext::unspecialized(&tree);
        let root = tree
            .declarations()
            .expression_nodes()
            .filter(|(_, expr)| matches!(expr.kind, ExprKind::Call { .. }))
            .min_by_key(|(_, expr)| expr.tokens.start)
            .map(|(id, _)| id)
            .unwrap();
        let context = PackedDimensions {
            scope_types_complete: true,
            ..PackedDimensions::default()
        };
        let value = bind(root, &tree, session, &context);
        drop(tree);
        assert_eq!(value.unwrap(), Expr::Literal("32".into()));
    }
}

/// The signal of another scope, such as a variable of an interface
/// instance, that path native expression `id` names, by its name in this
/// scope (IEEE 1800-2023 25.5).
pub(super) fn path_signal(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dims: &PackedDimensions,
) -> Option<String> {
    let (mut parts, None) = direct::path(id, native, tree, session, dims).ok()? else {
        return None;
    };
    if parts.len() < 2 || !packed_structs::bind_interface_path(tree, &mut parts, dims) {
        return None;
    }
    match parts.as_slice() {
        [name] => Some(name.clone()),
        _ => None,
    }
}
