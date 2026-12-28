//! Assignment patterns (IEEE 1800-2023 10.9): `'{a, b}`, `'{i: a, default:
//! b}`, `'{n{a}}`, and typed `T'{...}`, for unpacked arrays, packed structures
//! and packed vectors. A pattern lowers to the concatenation of its elements
//! in the flat bit layout of the target, element 0 of an unpacked dimension
//! (its left bound) in the least significant bits.

use super::*;

mod binding;
pub(super) use binding::expression as native_expression;
pub(super) use binding::{
    bind_native, bind_pattern, check_output_pattern, constant_native, typed_shape,
};

fn eval(
    functions: &const_functions::ConstantFunctions,
    expr: &ConstExpr,
    dims: &PackedDimensions,
) -> Option<i128> {
    eval_ast_const_expr(functions, expr, &dims.const_env)
}

pub(super) fn shape_width(
    functions: &const_functions::ConstantFunctions,
    shape: &VariableDimensions,
    dims: &PackedDimensions,
) -> Option<usize> {
    let mut width = 1usize;
    for dimension in &shape.unpacked {
        width =
            width.checked_mul(usize::try_from(eval(functions, &dimension.width, dims)?).ok()?)?;
    }
    for dimension in &shape.packed {
        width =
            width.checked_mul(usize::try_from(eval(functions, &dimension.width, dims)?).ok()?)?;
    }
    Some(width)
}

/// After binding structure members and outer dimensions, the final
/// pattern still needs a vector dimension (6.9, 10.9.1). Width alone
/// cannot distinguish a scalar from a one-element vector.
pub(super) fn vector_pattern_width(
    functions: &const_functions::ConstantFunctions,
    shape: &VariableDimensions,
    dims: &PackedDimensions,
) -> Converted<usize> {
    if shape.packed.is_empty() {
        return Err(AnalyzerError::Parse(
            "an assignment pattern requires an array or structure (IEEE 1800-2023 10.9)".into(),
        ));
    }
    shape_width(functions, shape, dims)
        .ok_or_else(|| unsupported("assignment pattern target width"))
}

fn constant_pattern_value(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    value: Expr,
    shape: &VariableDimensions,
    dims: &PackedDimensions,
) -> Converted<bound_patterns::Value> {
    let values = dims
        .parameter_values
        .iter()
        .filter(|(name, _)| !dims.const_env.contains_key(*name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let value = substitute_expr_idents(value, &dims.array_parameter_values);
    let value = substitute_expr_constants_with_parameter_literals(
        tree,
        session,
        value,
        &dims.const_env,
        &values,
    );
    let Expr::Literal(value) =
        fold_const_integral_expr_preserving_mask(tree, session, value, &dims.const_env)
    else {
        return Err(unsupported("nonconstant typed parameter pattern"));
    };
    let value = typecheck::parse_integral_literal(&value)
        .ok_or_else(|| unsupported("typed parameter pattern value"))?;
    pattern_value(tree, &value, shape, 0, dims)
}

fn pattern_value(
    tree: &AnalysisContext<'_>,
    value: &typecheck::IntegralLiteral,
    shape: &VariableDimensions,
    offset: usize,
    dims: &PackedDimensions,
) -> Converted<bound_patterns::Value> {
    let functions = &tree.functions;
    let mut parts = Vec::new();
    if let Some((dimension, rest)) = shape.unpacked.split_first() {
        let (_, _, count) =
            dimension_bounds(&tree.functions, &dimension.left, &dimension.right, dims)?;
        let element = shape.derived(VariableShape {
            declared: type_names::Declared::default(),
            real: false,
            shortreal: false,
            string: false,
            unpacked: rest.to_vec(),
            ..shape.clone_shape()
        });
        let width = shape_width(&tree.functions, &element, dims)
            .ok_or_else(|| unsupported("typed pattern element width"))?;
        for position in 0..count {
            parts.push(pattern_value(
                tree,
                value,
                &element,
                offset + position * width,
                dims,
            )?);
        }
    } else {
        let width = shape_width(&tree.functions, shape, dims)
            .ok_or_else(|| unsupported("typed pattern value width"))?;
        let mask = (num_bigint::BigUint::from(1u8) << width) - num_bigint::BigUint::from(1u8);
        let mut literal = typecheck::IntegralLiteral {
            value: (&value.value >> offset) & &mask,
            mask: (&value.mask >> offset) & &mask,
            width,
            signed: shape.signed,
        };
        if shape.is_2state {
            literal.value ^= &literal.value & &literal.mask;
            literal.mask = num_bigint::BigUint::default();
        }
        return Ok(bound_patterns::Value::Expression {
            expr: Expr::Literal(typecheck::format_integral_literal_binary(&literal)),
            signed: Some(shape.signed),
            value_type: Box::new(bound_patterns::ValueType::Known(
                shape.pattern_type(functions, dims),
            )),
        });
    }
    Ok(bound_patterns::Value::list(parts))
}

fn dimension_bounds(
    functions: &const_functions::ConstantFunctions,
    left: &ConstExpr,
    right: &ConstExpr,
    dims: &PackedDimensions,
) -> Converted<(i128, i128, usize)> {
    let bounds = || unsupported("assignment pattern target bounds");
    let left = eval(functions, left, dims).ok_or_else(bounds)?;
    let right = eval(functions, right, dims).ok_or_else(bounds)?;
    let count = usize::try_from(left.abs_diff(right))
        .ok()
        .and_then(|count| count.checked_add(1))
        .ok_or_else(bounds)?;
    Ok((left, right, count))
}

/// Apply the assignment context of a selected pattern element. A default
/// descends through subarrays and structures; state conversion happens at
/// the leaf so mixed bit/logic aggregates preserve their member types.
pub(super) fn assignment_value(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    value: &Expr,
    signed: bool,
    value_type: Option<&Type>,
    shape: &VariableDimensions,
    dims: &PackedDimensions,
    default: bool,
) -> Converted<Expr> {
    let functions = &tree.functions;
    // A structure-valued default of the member's own type is one whole
    // value. Preserve its leaf expressions instead of resizing the handles
    // and state bits together as an integral vector (10.9.2).
    if shape.unpacked.is_empty()
        && let Some(target) = shape.unpacked_struct_in(&session.types)
        && value_type.is_some_and(|ty| {
            ty.unpacked_ranges().is_empty()
                && ty
                    .unpacked_struct_in(&session.types)
                    .is_some_and(|actual| actual.same_type(target))
        })
    {
        return Ok(value.clone());
    }
    let default = default
        && !value_type
            .is_some_and(|ty| shape.pattern_type(&tree.functions, dims).as_ref() == Some(ty));
    if default {
        let array = if let Some((dim, rest)) = shape.unpacked.split_first() {
            Some((
                &dim.width,
                shape.derived(VariableShape {
                    declared: type_names::Declared::default(),
                    unpacked: rest.to_vec(),
                    ..shape.clone_shape()
                }),
            ))
        } else if let Some((dim, rest)) = shape.packed.split_first()
            && !rest.is_empty()
        {
            Some((
                &dim.width,
                shape.derived(VariableShape {
                    declared: type_names::Declared::default(),
                    packed: rest.to_vec(),
                    signed: shape.signed_element_depth == Some(1),
                    signed_element_depth: shape
                        .signed_element_depth
                        .and_then(|n| n.checked_sub(1))
                        .filter(|n| *n > 0),
                    ..shape.clone_shape()
                }),
            ))
        } else {
            None
        };
        if let Some((width, element)) = array {
            let count = eval_ast_const_expr(functions, width, &dims.const_env)
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| unsupported("pattern target array size"))?;
            return Ok(Expr::Concat(vec![
                assignment_value(
                    tree, session, value, signed, value_type, &element, dims, true
                )?;
                count
            ]));
        }
        if let Some(aggregate) = shape.unpacked_struct_in(&session.types).cloned() {
            return Ok(Expr::Concat(
                aggregate
                    .members()
                    .iter()
                    .map(|member| {
                        assignment_value(
                            tree,
                            session,
                            value,
                            signed,
                            value_type,
                            &shape.member_shape(&session.types, &member.name, &member.r#type),
                            dims,
                            true,
                        )
                    })
                    .collect::<Converted<_>>()?,
            ));
        }
        if shape
            .members
            .iter()
            .any(packed_structs::PackedMember::is_tagged)
        {
            return Err(AnalyzerError::Parse(
                "a default for a tagged union requires a value of its union type (IEEE 1800-2023 7.3.2)".into(),
            ));
        }
        // A default reaches the members of a nested structure only (10.9.2):
        // a packed union member takes the value as a whole, as any other
        // packed member does (7.3.1).
        if shape
            .members
            .first()
            .is_some_and(|member| !member.in_union())
        {
            return Ok(Expr::Concat(
                shape
                    .members
                    .iter()
                    .map(|member| {
                        assignment_value(
                            tree,
                            session,
                            value,
                            signed,
                            value_type,
                            &shape.member_shape(&session.types, member.name(), member.r#type()),
                            dims,
                            true,
                        )
                    })
                    .collect::<Converted<_>>()?,
            ));
        }
    }
    // Structure metadata on an array describes its element, not a scalar
    // structure value. Array-valued items use the compatibility path below.
    if (shape.unpacked.is_empty() && unpacked_structs::holds_struct(shape, tree, session, dims))
        // The type of the value expression is made from its operands,
        // without a semantic type of its own.
        || value_type
            .is_some_and(|ty| ty.unpacked_ranges().is_empty() && ty.unpacked_struct().is_some())
    {
        return Err(unsupported(
            "assignment pattern with incompatible unpacked structure operand or target",
        ));
    }
    let actual_shape = value_type.map(procedural::dimensions_from_type);
    let actual = actual_shape.as_ref().and_then(|actual| {
        array_compatibility::unpacked_array_type(&tree.functions, &session.types, actual, dims)
    });
    let target =
        array_compatibility::unpacked_array_type(&tree.functions, &session.types, shape, dims);
    if let Some((actual, target)) = actual_shape
        .as_ref()
        .and_then(|actual| array_compatibility::incompatible(tree, session, actual, shape, dims))
    {
        return Err(AnalyzerError::IncompatibleUnpackedArray {
            context: "assignment pattern element".into(),
            actual,
            target,
        });
    }
    match (actual, target) {
        (Some(_), None) => {
            return Err(unsupported(
                "unpacked array assignment pattern item for scalar",
            ));
        }
        (None, Some(_)) => {
            return Err(unsupported(
                "scalar assignment pattern item for unpacked array",
            ));
        }
        _ => {}
    }
    if shape.real && shape.unpacked.is_empty() && shape.container().is_none() {
        return Ok(unpacked_structs::real_bits(shape.shortreal, value.clone()));
    }
    let width = shape_width(&tree.functions, shape, dims)
        .ok_or_else(|| unsupported("assignment pattern element width"))?;
    let resized = Expr::Resize {
        expr: Box::new(value.clone()),
        width,
        signed,
    };
    Ok(if shape.is_2state {
        Expr::Unary {
            op: UnaryOp::ToTwoState,
            expr: Box::new(resized),
        }
    } else {
        resized
    })
}
