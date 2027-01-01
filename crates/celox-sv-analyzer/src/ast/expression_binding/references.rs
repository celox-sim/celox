//! Actual arguments of `ref` and `const ref` formals (IEEE 1800-2023
//! 13.5.2): only a variable, a class property, a member of an unpacked
//! structure, or an element of an unpacked array, of a type equivalent to the
//! formal's (6.22.2).
use super::*;

/// Check actual `actual` of formal `position` of subroutine `name` when that
/// formal is passed by reference.
pub(in crate::ast) fn check_actual(
    name: &str,
    position: usize,
    actual: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<()> {
    let Some(&direction) = dimensions
        .subroutine_directions
        .get(name)
        .and_then(|directions| directions.get(position))
        .filter(|direction| direction.is_reference())
    else {
        return Ok(());
    };
    let invalid = |detail: &str| AnalyzerError::InvalidRefArgument {
        subroutine: name.to_owned(),
        argument: dimensions
            .subroutine_param_names
            .get(name)
            .and_then(|names| names.get(position))
            .cloned()
            .unwrap_or_else(|| (position + 1).to_string()),
        detail: detail.to_owned(),
    };
    let actual = ungroup(actual, native);
    // A record array binds its underlying property for the lifetime of
    // the call. Other fixed array properties still lack a reference path.
    if let Some((property, _)) = object_property(tree, session, actual, native, dimensions)?
        && property.storage.is_some()
    {
        if property.r#type.unpacked_struct().is_none() {
            return Err(unsupported(
                "fixed-size array class property as a ref or const ref argument",
            ));
        }
        if direction == ParamDirection::Ref {
            check_writable(&property, dimensions, &session.types)?;
        }
    }
    let shape = match &native.expression(actual).kind {
        ExprKind::Name(variable) => {
            let variable = instances::normalize_identifier(&variable.spelling);
            match dimensions.get(&variable) {
                Some(shape)
                    if !dimensions.const_env.contains_key(&variable)
                        && !dimensions.parameter_values.contains_key(&variable) =>
                {
                    Some(shape.clone())
                }
                Some(_) => {
                    return Err(invalid(
                        "a constant is not a variable (IEEE 1800-2023 13.5.2)",
                    ));
                }
                None => property_shape(tree, session, actual, native, dimensions)?,
            }
        }
        ExprKind::Member { .. } => match property_shape(tree, session, actual, native, dimensions)?
        {
            Some(shape) => Some(shape),
            // A member of a variable of unpacked structure type is a
            // variable of its own (see `unpacked_structs`).
            None if let (parts, None) =
                direct::path(actual, native, tree, session, dimensions)?
                && let [variable] = parts.as_slice()
                && let Some(shape) = dimensions.get(variable)
                && !dimensions.const_env.contains_key(variable) =>
            {
                Some(shape.clone())
            }
            // A static property is a variable of its class's scope.
            None if let Some(variable) =
                objects::static_property(tree, session, actual, native, dimensions)? =>
            {
                match dimensions.get(&variable) {
                    Some(shape) => Some(shape.clone()),
                    None => return Ok(()),
                }
            }
            None => {
                return Err(unsupported(format!(
                    "ref argument of `{name}` bound to a structure member or hierarchical name"
                )));
            }
        },
        ExprKind::Select {
            expression,
            dimension,
        } if matches!(dimension.kind, DimensionKind::Index(_)) => {
            let mut indices = 1;
            let mut base = ungroup(*expression, native);
            while let ExprKind::Select {
                expression,
                dimension,
            } = &native.expression(base).kind
                && matches!(dimension.kind, DimensionKind::Index(_))
            {
                indices += 1;
                base = ungroup(*expression, native);
            }
            let variable = match &native.expression(base).kind {
                ExprKind::Name(name) => Some(instances::normalize_identifier(&name.spelling)),
                _ => None,
            };
            let property;
            let array = if let Some(shape) = variable.as_ref().and_then(|v| dimensions.get(v)) {
                shape
            } else if let Some(shape) = property_shape(tree, session, base, native, dimensions)? {
                property = shape;
                &property
            } else {
                return Err(unsupported(format!(
                    "ref argument of `{name}` bound to a member or element of an expression"
                )));
            };
            if array.unpacked.is_empty()
                && let Some(container) = array.container()
                && (container.fixed.is_none() || container.element.queue_layout().is_some())
                && indices == 1
                && !container.element.is_unpacked_struct_in(&session.types)
                && container.layout.fixed_elements.is_none()
                && container.record.is_none()
            {
                Some(procedural::dimensions_from_type(&container.element))
            } else {
                if indices > array.unpacked.len()
                    && containers::holds_container(array, tree, session, dimensions)
                {
                    if indices == 1 {
                        // Elements of dynamically sized arrays: their reference
                        // must outlive a resize or a deletion of the element.
                        return Err(unsupported(format!(
                            "ref argument of `{name}` bound to an element of a dynamic array, queue, or associative array"
                        )));
                    }
                    return Err(invalid("a select of a container element is not a variable"));
                }
                if indices > array.unpacked.len() {
                    return Err(invalid(
                        "a select of packed bits is not a variable (IEEE 1800-2023 13.5.2)",
                    ));
                }
                let Some(variable) = variable.filter(|v| dimensions.get(v).is_some()) else {
                    return Err(unsupported(
                        "ref argument bound to a fixed-size array class property element",
                    ));
                };
                array_compatibility::selected_unpacked_shape(&variable, indices, dimensions)
                    .or_else(|| {
                        (indices == array.unpacked.len()).then(|| {
                            array.derived_keeping_container(VariableShape {
                                declared: type_names::Declared::default(),
                                unpacked: Vec::new(),
                                ..array.clone_shape()
                            })
                        })
                    })
            }
        }
        _ => {
            return Err(invalid(
                "only a variable, a class property, a member of an unpacked structure, or an element of an unpacked array can be passed by reference (IEEE 1800-2023 13.5.2)",
            ));
        }
    };
    let Some(shape) = shape else {
        return Err(invalid(
            "only a variable, a class property, a member of an unpacked structure, or an element of an unpacked array can be passed by reference (IEEE 1800-2023 13.5.2)",
        ));
    };
    let formal = dimensions
        .subroutine_param_shapes
        .get(name)
        .and_then(|shapes| shapes.get(position));
    // A const ref reads the actual queue as-is (6.22.2, 13.5.2). Only
    // mutations through a writable formal could apply its own bound.
    if direction == ParamDirection::Ref
        && let (Some(formal), Some(actual)) = (
            formal.and_then(|formal| formal.container().map(|c| &**c)),
            shape.container().map(|c| &**c),
        )
        && let (
            system_functions::ContainerKind::Queue { capacity: bound },
            system_functions::ContainerKind::Queue { capacity },
        ) = (formal.layout.kind, actual.layout.kind)
        && bound != capacity
    {
        return Err(unsupported(format!(
            "ref argument of `{name}` binding queues with different bounds"
        )));
    }
    // The type table decides (6.22.2): integral types by their bits,
    // states and signing, a named type only with itself, arrays by their
    // dimensions and equivalent elements.
    if let Some(formal) = formal {
        let env = &dimensions.const_env;
        let types = formal
            .type_id(&mut session.types, &tree.functions, env)
            .zip(shape.type_id(&mut session.types, &tree.functions, env));
        if !types.is_some_and(|(formal, actual)| session.types.equivalent(actual, formal)) {
            return Err(invalid(
                "the actual's type is not equivalent to the formal's (IEEE 1800-2023 6.22.2)",
            ));
        }
    }
    Ok(())
}

/// The shape of class property `actual`, also of unpacked structure type.
fn property_shape(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    actual: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<VariableDimensions>> {
    if let Some((property, _)) = objects::property(tree, session, actual, native, dimensions)? {
        return Ok(Some(procedural::dimensions_from_type(&property.r#type)));
    }
    // `objects::aggregate_load` rejects a receiver that calls a subroutine,
    // which each member would evaluate again.
    let Some((aggregate, _, _)) =
        objects::aggregate_property(tree, session, actual, native, dimensions)?
    else {
        return Ok(None);
    };
    Ok(Some(procedural::dimensions_from_type(&aggregate.r#type)))
}
