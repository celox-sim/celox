//! Native authored port connections and interface binding identities.
use super::*;
use celox_sv_syntax::{ConnectionValue, InstanceConnectionKind, InstanceDeclarator};

pub(super) fn connections(
    key: interface_binding::InstanceKey,
    native: &InstanceDeclarator,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    interface: Option<&ModuleInterface>,
) -> Result<Vec<PortConnection>, AnalyzerError> {
    let imported = scope::imported(tree);
    let binding = imported.interface_instances.get(&key);
    if native.connections.is_empty() {
        return Ok(Vec::new());
    }
    // The hierarchy below a module is elaborated from its declarations
    // before the hierarchical names of the module are resolved against it
    // (IEEE 1800-2023 23.6): an actual with such a name is left out there,
    // and bound when the module is analyzed with the objects the names
    // denote.
    let declarations_only = imported.declarations_only;
    let resolved = move |connection: Converted<PortConnection>| match connection {
        Err(error)
            if declarations_only
                && matches!(
                    error.source_error(),
                    AnalyzerError::HierarchicalReference { .. }
                ) =>
        {
            Ok(None)
        }
        connection => connection.map(Some),
    };
    let ordered = native
        .connections
        .iter()
        .all(|connection| matches!(connection.kind, InstanceConnectionKind::Ordered(_)));
    if !ordered
        && native
            .connections
            .iter()
            .any(|connection| matches!(connection.kind, InstanceConnectionKind::Ordered(_)))
    {
        return Err(unsupported("mixed named and ordered port connection"));
    }
    let mut lowered = Vec::new();
    if ordered {
        let all_empty = native
            .connections
            .iter()
            .all(|connection| matches!(connection.kind, InstanceConnectionKind::Ordered(None)));
        let ports = match interface {
            Some(interface) if !all_empty || !interface.ports.is_empty() => {
                interface.ports.as_slice()
            }
            Some(_) => return Ok(lowered),
            None if all_empty => return Ok(lowered),
            None => return Err(unsupported("ordered port connection")),
        };
        for (position, connection) in native.connections.iter().enumerate() {
            let InstanceConnectionKind::Ordered(value) = connection.kind else {
                unreachable!()
            };
            let formal = match ports.get(position) {
                Some(formal) => formal,
                None if all_empty => continue,
                None => return Err(unsupported("ordered port connection")),
            };
            if let Some(connections) = binding.and_then(|binding| binding.connections.get(formal)) {
                lowered.extend(connections.iter().cloned());
                continue;
            }
            if let Some(id) = value {
                lowered.extend(resolved(expression_connection(
                    formal.clone(),
                    id,
                    tree,
                    session,
                    dimensions,
                ))?);
            } else {
                lowered.push(PortConnection::new(formal.clone(), formal.clone(), None));
            }
        }
    } else {
        let mut wildcard = false;
        let mut named = HashSet::default();
        for connection in &native.connections {
            match &connection.kind {
                InstanceConnectionKind::Wildcard => wildcard = true,
                InstanceConnectionKind::Named { name, value } => {
                    let formal = normalize_identifier(&name.spelling);
                    named.insert(formal.clone());
                    if let Some(connections) =
                        binding.and_then(|binding| binding.connections.get(&formal))
                    {
                        lowered.extend(connections.iter().cloned());
                        continue;
                    }
                    if let ConnectionValue::Expression(id) = value {
                        lowered.extend(resolved(expression_connection(
                            formal, *id, tree, session, dimensions,
                        ))?);
                        continue;
                    }
                    let connection = match value {
                        ConnectionValue::Implicit => {
                            implicit_connection(formal, tree, session, dimensions)
                        }
                        ConnectionValue::Empty => PortConnection::new(formal.clone(), formal, None),
                        ConnectionValue::Expression(_) => unreachable!(),
                    };
                    lowered.push(connection);
                }
                InstanceConnectionKind::Ordered(_) => unreachable!(),
            }
        }
        if wildcard {
            // `.*` implicitly connects each remaining port to a
            // same-named signal or interface of the instantiating scope; an
            // explicit connection, including an empty one, takes its place
            // (23.3.2.4).
            let ports = interface
                .map(|interface| interface.ports.as_slice())
                .ok_or_else(|| unsupported("wildcard port connection"))?;
            for formal in ports {
                if named.contains(formal)
                    || lowered
                        .iter()
                        .any(|connection| connection.formal() == formal)
                {
                    continue;
                }
                if let Some(connections) =
                    binding.and_then(|binding| binding.connections.get(formal))
                {
                    lowered.extend(connections.iter().cloned());
                    continue;
                }
                if dimensions.get(formal).is_some() {
                    lowered.push(implicit_connection(
                        formal.clone(),
                        tree,
                        session,
                        dimensions,
                    ));
                }
            }
        }
    }
    Ok(lowered)
}

// Remember the type of an explicitly selected row before the selection
// becomes a flat bit range. The child port has not been specialized yet.
fn record_array_actual(
    table: &semantic_types::TyTable,
    ty: semantic_types::TyId,
) -> Option<crate::ir::RecordArrayPortType> {
    table.unpacked_element(ty, 1)?;
    table.unpacked_struct(ty)?;
    Some(crate::ir::RecordArrayPortType(ty))
}

fn plain_union_shape(shape: &VariableDimensions) -> bool {
    shape
        .members
        .first()
        .is_some_and(|member| member.declaration().is_unpacked_union() && !member.is_tagged())
}

/// An implicit connection identifies its actual by the formal name (23.3.2.3–4).
/// Keep its type before instance-array distribution turns it into a slice.
fn implicit_connection(
    name: String,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> PortConnection {
    let ty = dims
        .get(&name)
        .filter(|shape| plain_union_shape(shape))
        .and_then(|shape| shape.type_id(&mut session.types, &tree.functions, &dims.const_env));
    let record_array = dims
        .get(&name)
        .filter(|shape| {
            (!shape.unpacked.is_empty() && shape.is_unpacked_struct_in(&session.types))
                || shape
                    .container()
                    .is_some_and(|container| container.fixed.is_some())
        })
        .and_then(|shape| shape.type_id(&mut session.types, &tree.functions, &dims.const_env))
        .and_then(|ty| record_array_actual(&session.types, ty));
    let mut connection = PortConnection::new(name.clone(), name.clone(), Some(Expr::Ident(name)));
    connection.implicit = true;
    connection.union_actual = ty.map(crate::ir::UnionPortType);
    connection.record_array = record_array;
    connection
}

fn expression_connection(
    formal: String,
    root: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<PortConnection> {
    let native = tree.declarations();
    let root = expression_binding::ungroup(root, native);
    if matches!(
        native.expression(root).kind,
        celox_sv_syntax::ExprKind::Pattern { target: None, .. }
    ) {
        let mut connection = PortConnection::new(formal.clone(), formal, None);
        connection.bound_pattern = Some(bound_patterns::from_port(root, tree, session, dims)?);
        return Ok(connection);
    }
    // Bind a union-valued actual in its own type. The child port can only
    // be checked once its module has been specialized.
    let actual_type = expression_types::type_of(tree, session, root, native, dims).ok();
    let mut union = None;
    if let Some(ty) = actual_type
        && matches!(
            session.types.data(session.types.fixed_element(ty)),
            semantic_types::TyData::UnpackedUnion(_)
        )
    {
        let mut operand = root;
        while let celox_sv_syntax::ExprKind::Conditional {
            then_expression, ..
        } = native.expression(operand).kind
        {
            operand = expression_binding::ungroup(then_expression, native);
        }
        if let Some(property) = expression_binding::object_static_property_declaration(
            tree, session, operand, native, dims,
        )? {
            union =
                Some(procedural::dimensions_from_type(&property.r#type)).filter(plain_union_shape);
        } else if expression_binding::object_property(tree, session, operand, native, dims)?
            .is_some()
        {
            return Err(unsupported(
                "non-static class property in a nonprocedural port connection (IEEE 1800-2023 6.21)",
            ));
        } else {
            union =
                dimensions::operand_shape(operand, tree, session, dims)?.filter(plain_union_shape);
        }
    }
    let expr = expression_binding::bind_value(root, native, tree, session, dims, union.as_ref())?;
    let actual = unpacked_structs::native_member(root, native, &session.types, dims)
        .or_else(|| match &native.expression(root).kind {
            celox_sv_syntax::ExprKind::Name(name)
                if dims
                    .get(&normalize_identifier(&name.spelling))
                    .is_some_and(|ty| ty.is_unpacked_struct_in(&session.types)) =>
            {
                Some(normalize_identifier(&name.spelling))
            }
            _ => None,
        })
        .or_else(|| expr_ident_name(&expr))
        .unwrap_or_else(|| formal.clone());
    let mut connection = PortConnection::new(formal, actual, Some(expr));
    connection.union_actual = union.and(actual_type).map(crate::ir::UnionPortType);
    connection.record_array = actual_type.and_then(|ty| record_array_actual(&session.types, ty));
    let source = native.expression(root);
    if let Some(ty) = actual_type
        && let Some(value) = array_compatibility::packed_value(&source.kind, session.types.data(ty))
            .or_else(|| array_compatibility::fixed_unpacked_value(&session.types, ty))
    {
        connection.array_operand = Some(crate::ir::ArrayAssignmentOperand {
            value,
            site: procedural::source_span(source.tokens, tree),
        });
    }
    Ok(connection)
}
