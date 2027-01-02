//! Assignment helpers: right-hand side coercion, operator assignments, and procedural conditions.

use super::*;

/// The lvalue of a variable that `lhs` assigns, with a scope that declares
/// it: an object place is assigned as its selection of `OBJECT_VALUE`, a
/// variable of the value's type, which the place's value holds.
pub(in crate::ast) fn variable_view<'a>(
    lhs: &'a LValue,
    packed_dimensions: &'a PackedDimensions,
) -> (&'a LValue, std::borrow::Cow<'a, PackedDimensions>) {
    match lhs {
        LValue::Object { place, select, .. } => {
            let mut scope = packed_dimensions.clone();
            scope.insert(
                OBJECT_VALUE.to_owned(),
                procedural::dimensions_from_type(place.value_type()),
            );
            scope
                .expression_signedness
                .insert(OBJECT_VALUE.to_owned(), place.value_type().is_signed());
            (select, std::borrow::Cow::Owned(scope))
        }
        _ => (lhs, std::borrow::Cow::Borrowed(packed_dimensions)),
    }
}

pub(super) fn coerce_procedural_assignment_rhs(
    tree: &AnalysisContext<'_>,
    rhs: Expr,
    lhs: &LValue,
    packed_dimensions: &PackedDimensions,
) -> Expr {
    let (lhs, scope) = variable_view(lhs, packed_dimensions);
    let packed_dimensions = &*scope;
    let functions = &tree.functions;
    let Some(target_type) = lvalue_expr_type(functions, lhs, packed_dimensions) else {
        return rhs;
    };
    let Some(source_signed) = expr_signedness_with_return_types(
        &rhs,
        packed_dimensions,
        &HashMap::default(),
        &packed_dimensions.function_return_types,
    ) else {
        return rhs;
    };
    let assigned = if source_signed == target_type.signed
        && expr_static_width(tree, &rhs, packed_dimensions) == Some(target_type.width)
    {
        rhs
    } else {
        let assigned = Expr::Resize {
            expr: Box::new(rhs),
            width: target_type.width,
            signed: source_signed,
        };
        Expr::Resize {
            expr: Box::new(assigned),
            width: target_type.width,
            signed: target_type.signed,
        }
    };
    let name = lhs.name();
    if matches!(
        lhs,
        LValue::Select {
            is_2state: true,
            ..
        }
    ) || packed_dimensions
        .get(name)
        .is_some_and(|dimensions| dimensions.is_2state)
    {
        Expr::Unary {
            op: UnaryOp::ToTwoState,
            expr: Box::new(assigned),
        }
    } else {
        assigned
    }
}

pub(super) fn lvalue_expr_type(
    functions: &const_functions::ConstantFunctions,
    value: &LValue,
    packed_dimensions: &PackedDimensions,
) -> Option<ExprType> {
    match value {
        LValue::Object { .. } => {
            let (value, scope) = variable_view(value, packed_dimensions);
            lvalue_expr_type(functions, value, &scope)
        }
        LValue::Ident(name) => {
            let dimensions = packed_dimensions.get(name)?;
            variable_expr_type(functions, dimensions, &packed_dimensions.const_env)
        }
        LValue::Select {
            msb, lsb, signed, ..
        } => {
            let (msb_base, msb) = offset_from_base(functions, msb, packed_dimensions)?;
            // A member of a run-time element can have bounds (base +
            // width - 1, base) where base itself ends in a constant offset.
            // Keep that offset in the common base of both bounds.
            let (lsb_base, lsb) = if msb_base == Some(lsb) {
                (msb_base, 0)
            } else {
                offset_from_base(functions, lsb, packed_dimensions)?
            };
            if msb_base != lsb_base {
                return None;
            }
            Some(ExprType {
                width: usize::try_from(msb.abs_diff(lsb)).ok()?.checked_add(1)?,
                signed: *signed,
            })
        }
    }
}

/// The full stored width, including every fixed unpacked dimension.
pub(super) fn variable_expr_type(
    functions: &const_functions::ConstantFunctions,
    dimensions: &VariableDimensions,
    env: &ConstEnv,
) -> Option<ExprType> {
    let width = dimensions
        .packed
        .iter()
        .map(|dimension| &dimension.width)
        .chain(dimensions.unpacked.iter().map(|dimension| &dimension.width))
        .try_fold(1usize, |width, dimension| {
            let dimension_width = eval_ast_const_expr(functions, dimension, env)?;
            width.checked_mul(usize::try_from(dimension_width).ok()?)
        })?;
    Some(ExprType {
        width: width.max(1),
        signed: dimensions.signed,
    })
}

/// A bound of a selection as a run-time base and a constant offset from it:
/// the bounds of a constant range in an element selected at run time, such
/// as `m[i].y`, are the element's position plus constants, so the selection
/// still has a constant width. A constant bound has no base.
pub(super) fn offset_from_base<'e>(
    functions: &const_functions::ConstantFunctions,
    bound: &'e ConstExpr,
    packed_dimensions: &PackedDimensions,
) -> Option<(Option<&'e ConstExpr>, i128)> {
    let constant = |expr| eval_ast_const_expr(functions, expr, &packed_dimensions.const_env);
    if let Some(value) = constant(bound) {
        return Some((None, value));
    }
    match bound {
        ConstExpr::Binary {
            left,
            op: BinaryOp::Add,
            right,
        } if let Some(offset) = constant(right) => Some((Some(left), offset)),
        // The lower endpoint of a descending indexed part-select
        // is its run-time base minus the constant width less one.
        ConstExpr::Binary {
            left,
            op: BinaryOp::Sub,
            right,
        } if let Some(offset) = constant(right) => Some((Some(left), offset.checked_neg()?)),
        _ => Some((Some(bound), 0)),
    }
}

pub(super) fn simplify_condition(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expression: Expr,
    packed_dimensions: &PackedDimensions,
) -> Expr {
    // Prove this before call expansion, while scoped return metadata can tell
    // two-state functions apart from four-state functions of the same name.
    if let Expr::Binary {
        left,
        op: BinaryOp::LogicOr,
        right,
    } = &expression
        && two_state_conditions_are_complements(tree, session, left, right, packed_dimensions)
    {
        return Expr::Literal("1'b1".to_string());
    }
    expression
}

pub(super) fn assignment_op_expr(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    lhs: &LValue,
    op: &str,
    rhs: Expr,
    packed_dimensions: &PackedDimensions,
) -> Converted<Expr> {
    let left = expr_from_lvalue(tree, &session.types, lhs, packed_dimensions);
    assignment_op_value(tree, session, left, op, rhs, packed_dimensions)
}

/// The value `left op rhs` that the assignment operator `op` (`+=`, ...)
/// writes, `left` being the value of its target (IEEE 1800-2023 11.4.1).
pub(super) fn assignment_op_value(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    left: Expr,
    op: &str,
    rhs: Expr,
    packed_dimensions: &PackedDimensions,
) -> Converted<Expr> {
    let operator = || unsupported(format!("assignment operator `{op}`"));
    let op = match op.strip_suffix('=').ok_or_else(operator)? {
        "+" => BinaryOp::Add,
        "-" => BinaryOp::Sub,
        "*" => BinaryOp::Mul,
        "/" => BinaryOp::Div,
        "%" => BinaryOp::Mod,
        "<<" => BinaryOp::Shl,
        "<<<" => BinaryOp::Shl,
        ">>" => BinaryOp::Shr,
        ">>>" => BinaryOp::Sar,
        "&" => BinaryOp::BitAnd,
        "|" => BinaryOp::BitOr,
        "^" => BinaryOp::BitXor,
        _ => return Err(operator()),
    };
    if (expression_binding::real_value(&left, packed_dimensions)
        || expression_binding::real_value(&rhs, packed_dimensions))
        && !matches!(
            op,
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div
        )
    {
        return Err(unsupported("assignment operator on a real operand"));
    }
    Ok(expression_binding::remove_real_division_guards(
        guard_zero_divisions(
            tree,
            session,
            Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(rhs),
            },
        ),
        packed_dimensions,
    ))
}

pub(super) fn expr_from_lvalue(
    tree: &AnalysisContext<'_>,
    table: &semantic_types::TyTable,
    lhs: &LValue,
    packed_dimensions: &PackedDimensions,
) -> Expr {
    match lhs {
        // The value at the place, selected, read under the place's checks of
        // the tags its selection crosses, which read the value at the place
        // (IEEE 1800-2023 7.3.2).
        LValue::Object { place, guards, .. } => {
            let (select, scope) = variable_view(lhs, packed_dimensions);
            let load = place.load();
            let normalized = selects::normalize_single_object_select(tree, select, &scope);
            let select = normalized.as_ref().unwrap_or(select);
            let value = expr_from_selection(tree, table, load.clone(), select, &scope);
            if guards.is_empty() {
                return value;
            }
            fn substitute(expr: Expr, value: &Expr) -> Expr {
                match expr {
                    Expr::Ident(name) if name == OBJECT_VALUE => value.clone(),
                    expr => virtual_interfaces::map_children(expr, &mut |child| {
                        substitute(child, value)
                    }),
                }
            }
            let ty = lvalue_expr_type(&tree.functions, select, &scope);
            packed_structs::checked_typed_value(
                guards
                    .iter()
                    .map(|guard| substitute(guard.clone(), &load))
                    .collect(),
                value,
                ty.as_ref().map_or(1, |ty| ty.width),
                ty.is_some_and(|ty| ty.signed),
            )
        }
        _ => expr_from_selection(
            tree,
            table,
            Expr::Ident(lhs.name().to_owned()),
            lhs,
            packed_dimensions,
        ),
    }
}

// An indexed slice spells both bounds as row + offset
// (possibly + width - 1). Only the inner select should
// evaluate a side-effecting row index.
fn row_offset(position: &ConstExpr, row: &ConstExpr) -> Option<ConstExpr> {
    let ConstExpr::Binary {
        left,
        op: BinaryOp::Add,
        right,
    } = position
    else {
        return None;
    };
    if **left == *row {
        return Some((**right).clone());
    }
    Some(selects::add_expr(row_offset(left, row)?, (**right).clone()))
}

/// The value of selection `lhs` of a variable, applied to `base`, the value
/// of that variable: a value of the variable's type, whose layout
/// `packed_dimensions` holds under the variable's name.
pub(in crate::ast) fn expr_from_selection(
    tree: &AnalysisContext<'_>,
    table: &semantic_types::TyTable,
    variable: Expr,
    lhs: &LValue,
    packed_dimensions: &PackedDimensions,
) -> Expr {
    let functions = &tree.functions;
    if let Some(value) =
        selects::invalid_unpacked_read(tree, table, &variable, lhs, packed_dimensions)
    {
        return value;
    }
    // A fixed array loaded from a record or substituted as a local
    // parameter literal is a raw bit payload. Decode just the selected
    // element, keeping slices as arrays of stored bits.
    let shape = packed_dimensions.get(lhs.name());
    let real = shape.filter(|shape| shape.real);
    let stored_bits = matches!(
        variable,
        Expr::Select { .. }
            | Expr::Call {
                callee: Callee::Object(_),
                ..
            }
    ) || real.is_some_and(|shape| shape.literal_array);
    // An unpacked slice is an array, even when it contains one real element
    // (7.4.6, 7.6). Select its stored payload, so its flattened bit bounds
    // cannot be mistaken for a scalar real element read.
    let variable = if matches!(
        lhs,
        LValue::Select {
            array_slice_width: Some(_),
            ..
        }
    ) && real.is_some()
    {
        Expr::Concat(vec![variable])
    } else {
        variable
    };
    // A substituted literal no longer has typed storage. Restore the
    // default for invalid indices on the element read (7.4.5), before
    // any packed part-select that can itself introduce X (11.5.1).
    let load = |value, msb, lsb, signed| {
        let bits = Expr::Select {
            expr: Box::new(value),
            msb,
            lsb,
            signed,
        };
        if shape.is_some_and(|s| s.literal_array && s.is_2state) {
            Expr::Unary {
                op: UnaryOp::ToTwoState,
                expr: Box::new(bits),
            }
        } else {
            bits
        }
    };
    let (base, array_slice_width, array_slice_reversed) = match lhs {
        LValue::Ident(_) => return variable,
        LValue::Object { .. } => return expr_from_lvalue(tree, table, lhs, packed_dimensions),
        LValue::Select {
            msb,
            lsb,
            signed,
            array_slice_width,
            array_slice_reversed,
            window,
            ..
        } => (
            match window {
                // A run-time select of a structure member is a select of the
                // member's value, at positions counted from its lowest bit:
                // the bits it selects outside the member read X, as those
                // outside any vector do (IEEE 1800-2023 11.5.1).
                // A window at a run-time position, of a member of an array
                // element at a run-time index, is the element's member read
                // as such a member is.
                Some(window) => {
                    // Both bounds are the element's position plus a constant,
                    // the form of an element read.
                    let bound = |value: u32| {
                        let literal = ConstExpr::Literal(value.to_string());
                        match &window.at {
                            Some(at) => ConstExpr::Binary {
                                left: at.clone(),
                                op: BinaryOp::Add,
                                right: Box::new(literal),
                            },
                            None => literal,
                        }
                    };
                    let within = |position: &ConstExpr| {
                        if array_slice_width.is_some()
                            && window.lsb == 0
                            && let Some(row) = &window.at
                            && let Some(offset) = row_offset(position, row)
                        {
                            return offset;
                        }
                        ConstExpr::Binary {
                            left: Box::new(position.clone()),
                            op: BinaryOp::Sub,
                            right: Box::new(bound(window.lsb)),
                        }
                    };
                    Expr::Select {
                        expr: Box::new(load(variable, bound(window.msb), bound(window.lsb), false)),
                        msb: within(msb),
                        lsb: within(lsb),
                        signed: *signed,
                    }
                }
                None => load(variable, msb.clone(), lsb.clone(), *signed),
            },
            array_slice_width,
            *array_slice_reversed,
        ),
    };
    let base = if matches!(
        lhs,
        LValue::Select {
            is_2state: true,
            ..
        }
    ) {
        // A selection at run-time positions, such as a member of an element
        // `m[i].b`, has no constant bounds; the conversion keeps its width.
        let Some(r#type) = lvalue_expr_type(&tree.functions, lhs, packed_dimensions) else {
            return Expr::Unary {
                op: UnaryOp::ToTwoState,
                expr: Box::new(base),
            };
        };
        Expr::Resize {
            expr: Box::new(Expr::Unary {
                op: UnaryOp::ToTwoState,
                expr: Box::new(base),
            }),
            width: r#type.width,
            signed: r#type.signed,
        }
    } else {
        base
    };
    if stored_bits
        && array_slice_width.is_none()
        && let Some(shape) = real.filter(|shape| !shape.unpacked.is_empty())
    {
        let kind = if shape.shortreal {
            TypeKind::Shortreal
        } else {
            TypeKind::Real
        };
        return unpacked_structs::real_from_bits(Some(kind), base);
    }
    if !array_slice_reversed {
        return base;
    }
    let Some(array_slice_width) = array_slice_width else {
        return base;
    };
    let Some(element_width) =
        eval_ast_const_expr(functions, array_slice_width, &packed_dimensions.const_env)
            .and_then(|width| usize::try_from(width).ok())
            .filter(|width| *width != 0)
    else {
        return base;
    };
    let Some(ty) = lvalue_expr_type(functions, lhs, packed_dimensions) else {
        return base;
    };
    if !ty.width.is_multiple_of(element_width) || ty.width <= element_width {
        return base;
    }
    // Reverse complete elements, including all trailing dimensions. A
    // streaming permutation evaluates the receiver and row index once.
    // Keep the anonymous array wrapper here so methods and ordinary
    // subroutines both retain the writable selection for copy-out.
    use system_functions::{Stream, StreamArg};
    Expr::Concat(vec![Expr::Call {
        callee: Callee::Stream(Box::new(Stream {
            args: vec![StreamArg::packed(ty.width)],
            slice: Some(element_width),
            unpack: false,
            targets: vec![StreamArg::packed(ty.width)],
        })),
        args: vec![Some(base)],
        arg_order: Vec::new(),
    }])
}
