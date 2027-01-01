//! Instances of a module: parameter overrides and port connections.

use super::*;

pub(super) fn evaluated_parameter_overrides(
    parameter_overrides: &[LoweredSvParameterOverride],
) -> Result<HashMap<String, sv::ir::ConstExpr>, sv::AnalyzerError> {
    let constants = HashMap::default();
    let mut evaluated = HashMap::default();
    for parameter in parameter_overrides {
        let Some(value) = parameter.value.as_ref() else {
            continue;
        };
        if !matches!(value, sv::ir::ConstExpr::Literal(value) if value == "$") {
            let integral = sv::typecheck::eval_const_integral_literal_with_types(
                value,
                &constants,
                &HashMap::default(),
            );
            if integral.is_none()
                && sv::typecheck::eval_const_real_expr(value, &constants).is_none()
            {
                return Err(sv::AnalyzerError::Unsupported(format!(
                    "nonconstant module parameter override `{}`",
                    parameter.name
                )));
            }
        }
        evaluated.insert(parameter.name.clone(), value.clone());
    }
    Ok(evaluated)
}

/// The instances of a specialized module, one per element of an instance
/// array, without those of false conditional-generate branches.
pub(super) fn lower_instances(
    module: &sv::ir::Module,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
    defparams: &[LoweredDefparam],
) -> Result<Vec<LoweredSvInstance>, sv::AnalyzerError> {
    // A string parameter longer than an `i128` has no entry in `constants`;
    // keep its literal so a `$sformatf` override can still take its value.
    // Resolve the parameters in declaration order, with the wider literals
    // already kept substituted in, so a parameter that takes its value from
    // an earlier one (`TAG = ID`) is kept as well.
    let mut literals: HashMap<String, sv::ir::ConstExpr> = HashMap::default();
    for parameter in module
        .parameters()
        .iter()
        .chain(module.imported_parameters())
    {
        let Some(value) = parameter.value() else {
            continue;
        };
        let value = substitute_parameter_literals(value.clone(), &literals);
        let Some(literal) = sv::typecheck::eval_const_integral_literal_with_types(
            &value,
            constants,
            parameter_types,
        ) else {
            continue;
        };
        if literal.width > 128 {
            literals.insert(
                parameter.name().to_string(),
                sv::ir::ConstExpr::Literal(sv::typecheck::format_integral_literal_binary(&literal)),
            );
        }
    }
    // Resolve each downward path in this specialization. A parent
    // override can itself change generate blocks and array bounds.
    let mut inherited: HashMap<usize, Vec<LoweredDefparam>> = HashMap::default();
    for binding in defparams {
        let (index, target) = binding.target.descend(module.instances())?;
        inherited.entry(index).or_default().push(LoweredDefparam {
            target,
            value: binding.value.clone(),
        });
    }
    let mut instances = Vec::new();
    for (index, instance) in module.instances().iter().enumerate() {
        if let Some(condition) = instance.condition() {
            let condition =
                sv::typecheck::eval_const_expr_with_types(condition, constants, parameter_types)
                    .ok_or_else(|| {
                        sv::AnalyzerError::Unsupported(
                            "unknown conditional-generate condition".to_string(),
                        )
                    })?;
            if condition == 0 {
                continue;
            }
        }
        // List elements in increasing numeric order. Port slicing still
        // uses declaration order (IEEE 1800-2023 23.3.3.5).
        let lower_bound = match instance.array_range() {
            Some((left, right)) => {
                if left.max(right) > usize::MAX as i128 {
                    return Err(sv::AnalyzerError::Unsupported(format!(
                        "module instance array `{}` with an unaddressable index",
                        instance.name()
                    )));
                }
                left.min(right)
            }
            None => 0,
        };
        let array_len = instance.array_len();
        let count = array_len.unwrap_or(1);
        instances.try_reserve(count).map_err(|error| {
            sv::AnalyzerError::Unsupported(format!(
                "cannot allocate storage for {count} module instances of `{}`: {error}",
                instance.name()
            ))
        })?;
        let descending = instance
            .array_range()
            .is_some_and(|(left, right)| left >= right);
        let lower = |parameter: &sv::ir::ParameterOverride| {
            lower_parameter_override(parameter, constants, parameter_types, &literals)
        };
        let mut bindings: HashMap<Option<i128>, Vec<LoweredDefparam>> = HashMap::default();
        for binding in inherited.remove(&index).unwrap_or_default() {
            bindings
                .entry(binding.target.element)
                .or_default()
                .push(binding);
        }
        if let Some(local) = instance.defparams() {
            for (target, value) in local.forwarded() {
                bindings
                    .entry(target.element)
                    .or_default()
                    .push(LoweredDefparam {
                        target: target.clone(),
                        value: lower(value),
                    });
            }
        }
        for offset in 0..count {
            let array_element = array_len.map(|len| {
                let position = if descending { len - 1 - offset } else { offset };
                (position, len)
            });
            let mut parameter_overrides: Vec<_> =
                instance.parameter_overrides().iter().map(lower).collect();
            let mut defparams = Vec::new();
            let element = array_len.map(|_| lower_bound + offset as i128);
            if let Some(mut assigned) = bindings.remove(&element) {
                // Source order, independent of how many scopes the paths
                // traversed. A defparam supersedes an instance assignment.
                assigned.sort_by_key(|binding| binding.target.position);
                for binding in assigned {
                    if !binding.target.reached() {
                        defparams.push(binding);
                        continue;
                    }
                    let name = &binding.value.name;
                    if instance
                        .defparams()
                        .is_some_and(|local| !local.accepts(name, binding.target.position))
                    {
                        continue;
                    }
                    parameter_overrides.retain(|p| p.name != *name);
                    parameter_overrides.push(binding.value);
                }
            }
            instances.push(LoweredSvInstance {
                enclosing: instance.enclosing().cloned(),
                unnamed_scope_len: instance.defparams().map_or(0, |d| d.unnamed_scope_len()),
                module_name: instance.module_name().to_string(),
                instance_name: match element {
                    Some(index) if index < 0 => {
                        LoweredSvInstance::negative_name(instance.name(), index)
                    }
                    _ => instance.name().to_string(),
                },
                force_signals: Vec::new(),
                interconnect_descriptor: Vec::new(),
                upward_variant: None,
                parameter_overrides,
                defparams,
                port_connections: instance
                    .port_connections()
                    .iter()
                    .map(|connection| LoweredSvPortConnection {
                        formal: connection.formal().to_string(),
                        actual: connection.actual().to_string(),
                        actual_expr: connection.actual_expr().cloned(),
                        implicit: connection.is_implicit(),
                        bound_pattern: connection.bound_pattern().cloned(),
                        union_actual: connection.unpacked_union_actual(),
                        record_array: connection.fixed_record_array_actual(),
                        array_operand: connection.array_assignment_operand().cloned(),
                    })
                    .collect(),
                array_element,
                array_index: element,
                interface_actuals: instance.interface_actuals().to_vec(),
                interface_array_actuals: instance.interface_array_actuals().to_vec(),
            });
        }
    }
    if !inherited.is_empty() {
        return Err(sv::AnalyzerError::InvalidDefparam(
            "target is in an inactive generate block".into(),
        ));
    }
    Ok(instances)
}

/// `expr` with each identifier that `literals` holds replaced by its
/// literal, as `substitute_typed_constants` does for the values that fit
/// an `i128`.
fn substitute_parameter_literals(
    expr: sv::ir::ConstExpr,
    literals: &HashMap<String, sv::ir::ConstExpr>,
) -> sv::ir::ConstExpr {
    let sub = |expr: sv::ir::ConstExpr| substitute_parameter_literals(expr, literals);
    match expr {
        sv::ir::ConstExpr::Ident(name) => literals
            .get(&name)
            .cloned()
            .unwrap_or(sv::ir::ConstExpr::Ident(name)),
        sv::ir::ConstExpr::Literal(_) => expr,
        sv::ir::ConstExpr::SelectRange {
            expr,
            msb,
            lsb,
            signed,
        } => sv::ir::ConstExpr::SelectRange {
            expr: Box::new(sub(*expr)),
            msb: Box::new(sub(*msb)),
            lsb: Box::new(sub(*lsb)),
            signed,
        },
        sv::ir::ConstExpr::Select { expr, bit } => sv::ir::ConstExpr::Select {
            expr: Box::new(sub(*expr)),
            bit: Box::new(sub(*bit)),
        },
        sv::ir::ConstExpr::Function { callee, args, site } => sv::ir::ConstExpr::Function {
            callee,
            args: args.into_iter().map(sub).collect(),
            site,
        },
        sv::ir::ConstExpr::Resize {
            expr,
            width,
            signed,
        } => sv::ir::ConstExpr::Resize {
            expr: Box::new(sub(*expr)),
            width,
            signed,
        },
        sv::ir::ConstExpr::Unary { op, expr } => sv::ir::ConstExpr::Unary {
            op,
            expr: Box::new(sub(*expr)),
        },
        sv::ir::ConstExpr::Binary { left, op, right } => sv::ir::ConstExpr::Binary {
            left: Box::new(sub(*left)),
            op,
            right: Box::new(sub(*right)),
        },
        sv::ir::ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => sv::ir::ConstExpr::Mux {
            condition: Box::new(sub(*condition)),
            then_expr: Box::new(sub(*then_expr)),
            else_expr: Box::new(sub(*else_expr)),
        },
    }
}

fn lower_parameter_override(
    parameter: &sv::ir::ParameterOverride,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
    literals: &HashMap<String, sv::ir::ConstExpr>,
) -> LoweredSvParameterOverride {
    let value = parameter.value().cloned().map(|value| {
        let value = substitute_parameter_literals(value, literals);
        let value = sv::typecheck::substitute_typed_constants(value, constants, parameter_types);
        // `$sformatf` of constants is the string it makes (IEEE
        // 1800-2023 11.2.1), which specializes the instance.
        if let sv::ir::ConstExpr::Function {
            callee: sv::ir::Callee::String(sv::ir::StringOp::Format { .. }),
            ..
        } = &value
            && let Some(literal) = sv::typecheck::eval_const_integral_literal_with_types(
                &value,
                constants,
                parameter_types,
            )
        {
            return sv::ir::ConstExpr::Literal(sv::typecheck::format_integral_literal_binary(
                &literal,
            ));
        }
        if const_expr_references_identifier(&value) {
            sv::typecheck::eval_const_expr_with_types(&value, constants, parameter_types)
                .map(const_expr_from_i128)
                .unwrap_or(value)
        } else {
            value
        }
    });
    LoweredSvParameterOverride {
        name: parameter.name().to_string(),
        value,
        bound_type: parameter.bound_type().cloned(),
        bound_pattern: parameter.bound_pattern().cloned(),
    }
}

pub(super) fn const_expr_references_identifier(expr: &sv::ir::ConstExpr) -> bool {
    match expr {
        sv::ir::ConstExpr::Ident(_) => true,
        sv::ir::ConstExpr::Literal(_) => false,
        sv::ir::ConstExpr::SelectRange { expr, msb, lsb, .. } => {
            const_expr_references_identifier(expr)
                || const_expr_references_identifier(msb)
                || const_expr_references_identifier(lsb)
        }
        sv::ir::ConstExpr::Select { expr, bit } => {
            const_expr_references_identifier(expr) || const_expr_references_identifier(bit)
        }
        sv::ir::ConstExpr::Function { args, .. } => {
            args.iter().any(const_expr_references_identifier)
        }
        sv::ir::ConstExpr::Resize { expr, .. } | sv::ir::ConstExpr::Unary { expr, .. } => {
            const_expr_references_identifier(expr)
        }
        sv::ir::ConstExpr::Binary { left, right, .. } => {
            const_expr_references_identifier(left) || const_expr_references_identifier(right)
        }
        sv::ir::ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            const_expr_references_identifier(condition)
                || const_expr_references_identifier(then_expr)
                || const_expr_references_identifier(else_expr)
        }
    }
}

pub(super) fn const_expr_from_i128(value: i128) -> sv::ir::ConstExpr {
    if value < 0 {
        sv::ir::ConstExpr::Unary {
            op: sv::ir::UnaryOp::Minus,
            expr: Box::new(sv::ir::ConstExpr::Literal(value.unsigned_abs().to_string())),
        }
    } else {
        sv::ir::ConstExpr::Literal(value.to_string())
    }
}

/// An unpacked port takes a whole row if the slowest varying dimension
/// matches the instance array and the remaining dimensions match the port
/// (23.3.3.5). A singleton array also consumes its outer dimension.
pub(super) fn distributes_row(actual: &[usize], port: &[usize], count: usize) -> bool {
    !port.is_empty() && actual.split_first() == Some((&count, port))
}

/// Position is in declaration order. Unpacked elements are laid out
/// first-to-last, whereas a packed vector starts with its low bits.
pub(super) fn element_lsb(
    array_dims: &[usize],
    packed_ranges: &[(i128, i128)],
    position: usize,
    count: usize,
    port_width: usize,
) -> Option<usize> {
    let index = if array_dims == [count] {
        position
    } else if array_dims.is_empty() && matches!(packed_ranges, [] | [(_, 0)]) {
        count - 1 - position
    } else {
        return None;
    };
    index.checked_mul(port_width)
}

pub(super) fn port_actual_type<'a>(
    parent: &'a sv::ir::Module,
    name: &str,
) -> Option<&'a sv::ir::Type> {
    parent
        .ports()
        .iter()
        .find(|port| port.name() == name)
        .map(|port| port.r#type())
        .or_else(|| {
            parent
                .signals()
                .iter()
                .find(|signal| signal.name() == name)
                .map(|signal| signal.r#type())
        })
}

/// Each fixed sequence is represented by one handle, irrespective of its
/// rank. Select a row before applying the equal-width broadcast rule.
pub(super) fn record_port_row(
    parent: &sv::ir::Module,
    child: &sv::ir::Module,
    connection: &LoweredSvPortConnection,
    position: usize,
    count: usize,
    design: Option<&sv::Design>,
) -> Option<LoweredSvPortConnection> {
    use sv::ir::{Callee, ContainerOp, Expr, ObjectOp};
    let actual = connection.actual_expr.as_ref()?;
    let (name, indices) = record_path(actual)?;
    let ty = port_actual_type(parent, name)?;
    let (_, dimensions) = ty.fixed_record_array()?;
    let dimensions = dimensions.get(indices.len()..)?;
    let mut array = ty.container()?;
    for _ in indices {
        array = array.sequence_dimension()?.1;
    }
    let layout = array.sequence_layout()?;
    let port = child
        .ports()
        .iter()
        .find(|p| p.name() == connection.formal)?;
    if port.direction() == sv::ir::PortDirection::Ref {
        return None;
    }
    let (_, formal) = port.r#type().fixed_record_array()?;
    if dimensions.split_first()? != (&(count as u128), formal.as_slice()) {
        return None;
    }
    let mut selected = connection.clone();
    selected.actual_expr = Some(Expr::Call {
        callee: Callee::Object(Box::new(ObjectOp::Container {
            op: ContainerOp::Get,
            layout: layout.clone(),
        })),
        args: vec![
            Some(actual.clone()),
            Some(Expr::Literal(format!("64'd{position}"))),
        ],
        arg_order: Vec::new(),
    });
    selected.record_array = connection
        .record_array
        .and_then(|array| design?.record_port_array_element(array));
    Some(selected)
}

/// A heap-backed array stores one handle per row. Keep the receiver of
/// the final store and the occupied range of records in declaration order.
pub(super) struct RecordRow<'a> {
    pub name: &'a str,
    pub receiver: &'a sv::ir::Expr,
    pub position: i128,
    pub range: (i128, i128),
    pub layout: &'a sv::ir::ContainerLayout,
}

pub(super) fn output_record_row<'a>(
    parent: &'a sv::ir::Module,
    actual: &'a sv::ir::Expr,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<RecordRow<'a>> {
    let (receiver, index) = sequence_get(actual)?;
    // Output connections drive a subarray. A procedural SET can also
    // replace the boxed record at the last dimension.
    record_row_store(parent, receiver, index, constants, parameter_types)
        .filter(|row| row.layout.fixed_elements.is_some())
}

/// A statically selected SET in a combinational process. A dynamic
/// index cannot be used to establish ownership of one row.
pub(super) fn record_row_assignment<'a>(
    module: &'a sv::ir::Module,
    expr: &'a sv::ir::Expr,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<(RecordRow<'a>, &'a sv::ir::Expr)> {
    use sv::ir::{Callee, ContainerOp, Expr, ObjectOp};
    if let Expr::Call {
        callee: Callee::Object(op),
        args,
        ..
    } = expr
        && matches!(
            **op,
            ObjectOp::Container {
                op: ContainerOp::Set,
                ..
            }
        )
        && let [Some(receiver), Some(index), Some(source)] = args.as_slice()
    {
        let row = record_row_store(module, receiver, index, constants, parameter_types)?;
        return Some((row, source));
    }
    None
}

fn record_row_store<'a>(
    parent: &'a sv::ir::Module,
    receiver: &'a sv::ir::Expr,
    index: &'a sv::ir::Expr,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<RecordRow<'a>> {
    let (name, mut path) = record_path(receiver)?;
    path.push(index);
    let ty = port_actual_type(parent, name)?;
    let rows = selected_rows(ty, &path, constants, parameter_types)?;
    let (position, layout) = rows.slot?;
    Some(RecordRow {
        name,
        receiver,
        position,
        layout,
        range: rows.range,
    })
}

pub(super) fn record_path(mut base: &sv::ir::Expr) -> Option<(&str, Vec<&sv::ir::Expr>)> {
    let mut indices = Vec::new();
    while let Some((outer, key)) = sequence_get(base) {
        indices.push(key);
        base = outer;
    }
    let sv::ir::Expr::Ident(name) = base else {
        return None;
    };
    indices.reverse();
    Some((name, indices))
}

pub(super) fn sequence_get(expr: &sv::ir::Expr) -> Option<(&sv::ir::Expr, &sv::ir::Expr)> {
    use sv::ir::{Callee, ContainerOp, Expr, ObjectOp};
    if let Expr::Call {
        callee: Callee::Object(op),
        args,
        ..
    } = expr
        && matches!(
            **op,
            ObjectOp::Container {
                op: ContainerOp::Get,
                ..
            }
        )
        && let [Some(base), Some(index)] = args.as_slice()
    {
        Some((base, index))
    } else {
        None
    }
}

pub(super) struct SelectedRows<'a> {
    pub range: (i128, i128),
    slot: Option<(i128, &'a sv::ir::ContainerLayout)>,
}

/// Each static index narrows the range to a contiguous set of records.
/// A variable index ends the longest static prefix (IEEE 1800-2023 6.5).
/// Only a fully static selection of an array can be a port destination.
pub(super) fn selected_rows<'a>(
    ty: &'a sv::ir::Type,
    indices: &[&sv::ir::Expr],
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<SelectedRows<'a>> {
    let (_, dimensions) = ty.fixed_record_array()?;
    let mut current = ty.container()?;
    let mut count = dimensions
        .iter()
        .try_fold(1i128, |n, &size| n.checked_mul(i128::try_from(size).ok()?))?;
    let mut first = 0;
    let mut slot = None;
    for (depth, index) in indices.iter().enumerate() {
        let (bounds, element) = current.sequence_dimension()?;
        let Some(position) = record_row_position(index, bounds?, constants, parameter_types) else {
            break;
        };
        count /= i128::try_from(*dimensions.get(depth)?).ok()?;
        first += count * position;
        if depth + 1 == indices.len() {
            slot = Some((position, current.sequence_layout()?));
        }
        current = element;
    }
    Some(SelectedRows {
        range: (first, first + count - 1),
        slot,
    })
}

fn record_row_position(
    index: &sv::ir::Expr,
    (left, right): (i128, i128),
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<i128> {
    use sv::ir::{Callee, ContainerOp, Expr, ObjectOp};
    let constant = |expr: &Expr| {
        sv::typecheck::eval_const_expr_with_types(&expr.to_const()?, constants, parameter_types)
    };
    let position = if let Expr::Call {
        callee: Callee::Object(op),
        args,
        ..
    } = index
        && let ObjectOp::Container {
            op: ContainerOp::Position { .. },
            ..
        } = **op
        && let [Some(value)] = args.as_slice()
    {
        let index = constant(value)?;
        if !(left.min(right)..=left.max(right)).contains(&index) {
            return None;
        }
        i128::try_from(left.abs_diff(index)).ok()?
    } else {
        constant(index)?
    };
    (position >= 0 && position as u128 <= left.abs_diff(right)).then_some(position)
}

/// The port connections of element `position` of an array of `count`
/// instances. A connection as wide as the port is shared by every element; one
/// `count` times as wide is divided between them, the first element taking the
/// most significant slice.
pub(super) fn array_element_connections(
    connections: &[LoweredSvPortConnection],
    design: Option<&sv::Design>,
    (parent, child): (&sv::ir::Module, &sv::ir::Module),
    (child_names, child_variables): (&VariableNames, &HashMap<SourceVarId, SvVariable>),
    position: usize,
    count: usize,
    parent_variables: &HashMap<SourceVarId, SvVariable>,
    parent_signal_names: &VariableNames,
    parent_constants: &HashMap<String, i128>,
    parent_parameter_types: &HashMap<String, (usize, bool)>,
) -> Result<Vec<LoweredSvPortConnection>, ParserError> {
    let unsupported = |detail: String| {
        ParserError::unsupported(
            sv::SV_FRONTEND_TRACKING_ISSUE,
            LoweringPhase::SimulatorParser,
            "systemverilog module instance array",
            detail,
            None,
        )
    };
    connections
        .iter()
        .map(|connection| {
            let Some(actual_expr) = connection.actual_expr.as_ref() else {
                return Ok(connection.clone());
            };
            let Some(port_var) = child_names.get(&connection.formal)
                .and_then(|id| child_variables.get(id))
            else {
                return Ok(connection.clone());
            };
            if port_var.value_kind == celox_design::ValueKind::ObjRef
                && let Some(selected) = record_port_row(
                    parent, child, connection, position, count, design,
                )
            {
                return Ok(selected);
            }
            let port_width = port_var.width;
            let Some(actual_width) = sv_expr_natural_width(
                actual_expr,
                parent_variables,
                parent_signal_names,
                parent_constants,
                parent_parameter_types,
            ) else {
                return Ok(connection.clone());
            };
            let distributed_width = (port_width as u128) * (count as u128);
            if port_var.kind == VariableKind::Ref {
                if actual_width == port_width {
                    return Ok(connection.clone());
                }
                if let sv::ir::Expr::Ident(name) = actual_expr
                    && parent_signal_names
                        .get(name)
                        .and_then(|id| parent_variables.get(id))
                        .is_some_and(|variable| {
                            variable.array_dims == [count] && actual_width as u128 == distributed_width
                        })
                {
                    return Err(unsupported(format!(
                        "instance array element-by-element ref port connection on `{}`",
                        connection.formal
                    )));
                }
                return Err(ParserError::illegal_context(
                    "systemverilog ref port",
                    format!(
                        "ref port `{}` of instance array requires an equivalent variable \
                         (IEEE 1800-2023 23.3.3.2, 23.3.3.5)",
                        connection.formal
                    ),
                    None,
                ));
            }
            let variable = match actual_expr {
                sv::ir::Expr::Ident(name) => parent_signal_names
                    .get(name)
                    .and_then(|id| parent_variables.get(id)),
                _ => None,
            };
            let row = variable.is_some_and(|var| {
                distributes_row(&var.array_dims, &port_var.array_dims, count)
            });
            if !row && actual_width == port_width {
                return Ok(connection.clone());
            }
            // Any other width is an error (IEEE 1800-2023 23.3.3.5), including
            // a fill literal ('0 is one bit) or an unsized constant (32 bits).
            let mismatch = || {
                ParserError::illegal_context(
                    "systemverilog module instance array connection",
                    format!(
                        "`{}` is {actual_width} bits wide; a {port_width}-bit port of {count} elements needs {port_width} or {distributed_width} bits",
                        connection.formal
                    ),
                    None,
                )
            };
            if actual_width as u128 != distributed_width {
                return Err(mismatch());
            }
            let Some(var) = variable else {
                return Err(unsupported(format!(
                    "`{}` is split between the elements only from a named vector or array",
                    connection.formal
                )));
            };
            let offset = if row {
                if var.signed != port_var.signed
                    || var.is_4state != port_var.is_4state
                    || var.value_kind != port_var.value_kind
                    || var.float != port_var.float
                {
                    return Err(ParserError::illegal_context(
                        "systemverilog module instance array connection",
                        format!("port `{}` requires an equivalent array element type", connection.formal),
                        None,
                    ));
                }
                position.checked_mul(port_width)
            } else {
                element_lsb(&var.array_dims, &var.packed_ranges, position, count, port_width)
            };
            let Some(lsb) = offset else {
                return Err(unsupported(format!(
                    "`{}` is split between the elements only from a vector declared [N-1:0]",
                    connection.formal
                )));
            };
            let slice = sv::ir::Expr::Select {
                expr: Box::new(actual_expr.clone()),
                msb: sv::ir::ConstExpr::Literal((lsb + port_width - 1).to_string()),
                lsb: sv::ir::ConstExpr::Literal(lsb.to_string()),
                signed: false,
            };
            let operand = if row {
                array_assignment_value(port_var)
            } else {
                array_assignment_value(var).map(|_| sv::ir::ArrayAssignmentValue::Packed(port_width as u128))
            };
            Ok(LoweredSvPortConnection {
                formal: connection.formal.clone(),
                actual: connection.actual.clone(),
                actual_expr: Some(slice),
                implicit: false,
                bound_pattern: None,
                union_actual: connection.union_actual.map(|actual| {
                    design.and_then(|d| d.union_port_array_element(actual)).unwrap_or(actual)
                }),
                record_array: connection.record_array.and_then(|array| {
                    design?.record_port_array_element(array)
                }),
                array_operand: operand.map(|value| sv::ir::ArrayAssignmentOperand {
                    value,
                    site: connection.array_operand.as_ref().and_then(|actual| actual.site.clone()),
                }),
            })
        })
        .collect()
}

/// The integral shape used by packed-to-unpacked assignment diagnostics.
pub(super) fn array_assignment_value(
    variable: &SvVariable,
) -> Option<sv::ir::ArrayAssignmentValue> {
    use sv::ir::ArrayAssignmentValue;
    if variable.value_kind != celox_design::ValueKind::Bits
        || variable.float.is_some()
        || variable.is_unpacked_struct
    {
        return None;
    }
    let bits = variable.width as u128;
    Some(if variable.array_dims.is_empty() {
        ArrayAssignmentValue::Packed(bits)
    } else {
        ArrayAssignmentValue::FixedUnpacked {
            bits,
            packed_elements: match variable.array_dims.as_slice() {
                [count] => Some(*count as u128),
                _ => None,
            },
        }
    })
}

/// Keep the fast path for ordinary scalar connections in direct plans.
/// A heap-backed sequence carries its element type in the container.
pub(super) fn needs_aggregate_check(ty: &sv::ir::Type) -> bool {
    ty.tagged_identity().is_some()
        || ty.unpacked_union_port_type().is_some()
        || ty.container().is_some()
        || (ty.structure_identity().is_some() && !ty.unpacked_ranges().is_empty())
}

/// A connection must preserve the nominal types of tagged unions and
/// fixed arrays of unpacked structures, including heap-backed records.
pub(super) fn check_aggregate_port_connections(
    parent: &sv::ir::Module,
    child: &sv::ir::Module,
    connections: &[LoweredSvPortConnection],
    design: &sv::Design,
) -> Result<(), ParserError> {
    let type_of = |name: &str| port_actual_type(parent, name);
    for connection in connections {
        let Some(port) = child
            .ports()
            .iter()
            .find(|port| port.name() == connection.formal)
        else {
            continue;
        };
        let Some(expr) = &connection.actual_expr else {
            continue;
        };
        let actual = if let sv::ir::Expr::Ident(name) = expr {
            type_of(name)
        } else {
            None
        };
        let formal_array = port.r#type().fixed_record_array();
        let actual_array = actual
            .and_then(sv::ir::Type::fixed_record_array)
            .or_else(|| design.record_port_array_shape(connection.record_array?));
        if formal_array != actual_array {
            return Err(ParserError::illegal_context(
                "systemverilog unpacked structure port connection",
                format!(
                    "port `{}` requires a fixed array of the same unpacked structure type and shape",
                    port.name()
                ),
                None,
            ));
        }
        let writes_actual = matches!(
            port.direction(),
            sv::ir::PortDirection::Output
                | sv::ir::PortDirection::Inout
                | sv::ir::PortDirection::Ref
        );
        let mut writes_tagged = false;
        if writes_actual {
            let mut pending = vec![expr];
            while let Some(part) = pending.pop() {
                match part {
                    sv::ir::Expr::Ident(name) => {
                        writes_tagged |=
                            type_of(name).is_some_and(|ty| ty.tagged_identity().is_some());
                    }
                    sv::ir::Expr::Concat(parts) => pending.extend(parts),
                    sv::ir::Expr::Select { expr, .. } | sv::ir::Expr::Resize { expr, .. } => {
                        pending.push(expr)
                    }
                    _ => {}
                }
            }
        }
        let target = port.r#type();
        let actual_union = connection
            .union_actual
            .or_else(|| actual.and_then(|ty| ty.unpacked_union_port_type()));
        let compatible = match (actual_union, target.unpacked_union_port_type()) {
            (Some(a), Some(b)) => design.equivalent_union_ports(a, b),
            (None, None) => true,
            _ => false,
        };
        if !compatible {
            return Err(ParserError::illegal_context(
                "systemverilog unpacked union port",
                format!(
                    "port `{}` requires a connection of the same unpacked union type",
                    connection.formal
                ),
                None,
            ));
        }
        if target.tagged_identity().is_none() && !writes_tagged {
            continue;
        }
        if !actual.is_some_and(|ty| {
            ty.tagged_identity() == target.tagged_identity()
                && ty.resolved_width() == target.resolved_width()
                && ty.unpacked_ranges() == target.unpacked_ranges()
        }) {
            return Err(ParserError::illegal_context(
                "systemverilog tagged union port",
                format!(
                    "port `{}` requires a signal of the same tagged union type",
                    connection.formal
                ),
                None,
            ));
        }
    }
    Ok(())
}

/// Connect unpacked structures through their independently typed leaf ports.
/// Aggregate declarations remain in source metadata for nominal type checking.
/// An assignment pattern connected to a structure port is bound in the types
/// of `design`, which the child's analysis published its ports with; without
/// a design, as for the drivers of the parent's signals, which an input port
/// pattern makes none of, its leaf connections are left out.
pub(super) fn expand_structure_connections<'a>(
    connections: &'a [LoweredSvPortConnection],
    parent: &sv::ir::Module,
    child: &sv::ir::Module,
    mut design: Option<&mut sv::Design>,
) -> Result<std::borrow::Cow<'a, [LoweredSvPortConnection]>, ParserError> {
    if !child
        .ports()
        .iter()
        .any(|port| is_structure_parent(port.r#type()))
    {
        return Ok(std::borrow::Cow::Borrowed(connections));
    }
    let mut expanded = Vec::new();
    let mut connected_structures = HashSet::default();
    for connection in connections {
        let Some(port) = child
            .ports()
            .iter()
            .find(|port| port.name() == connection.formal && is_structure_parent(port.r#type()))
        else {
            expanded.push(connection.clone());
            continue;
        };
        let invalid = |message: String| {
            ParserError::illegal_context(
                "systemverilog unpacked structure port connection",
                message,
                None,
            )
        };
        if !connected_structures.insert(&connection.formal) {
            return Err(invalid(format!(
                "duplicate connection of port `{}`",
                connection.formal
            )));
        }
        if let Some(pattern) = &connection.bound_pattern {
            if port.direction() != sv::ir::PortDirection::Input {
                return Err(invalid(if port.direction() == sv::ir::PortDirection::Ref {
                    "a ref port requires a variable".into()
                } else {
                    "an output structure port requires a variable".into()
                }));
            }
            let Some(design) = design.as_deref_mut() else {
                continue;
            };
            let parts = port
                .bind_structure_pattern(pattern, design)
                .map_err(|error| invalid(error.to_string()))?;
            for ((member, _), value) in port.r#type().structure_leaves().iter().zip(parts) {
                expanded.push(LoweredSvPortConnection {
                    formal: format!("{}.{member}", connection.formal),
                    actual: connection.actual.clone(),
                    actual_expr: Some(value),
                    implicit: false,
                    bound_pattern: None,
                    union_actual: None,
                    record_array: None,
                    array_operand: None,
                });
            }
            continue;
        }
        if connection.actual_expr.is_none() {
            // An explicitly open port leaves all of its leaf ports open.
            continue;
        }
        let actual = parent
            .ports()
            .iter()
            .find(|p| p.name() == connection.actual)
            .map(|p| p.r#type())
            .or_else(|| {
                parent
                    .signals()
                    .iter()
                    .find(|s| s.name() == connection.actual)
                    .map(|s| s.r#type())
            });
        if actual.and_then(|ty| ty.structure_identity()) != port.r#type().structure_identity() {
            return Err(invalid(format!(
                "port `{}` requires a variable of the same unpacked structure type",
                connection.formal
            )));
        }
        let expected = sv::ir::Expr::Concat(
            port.r#type()
                .structure_leaves()
                .iter()
                .map(|(member, _)| sv::ir::Expr::Ident(format!("{}.{member}", connection.actual)))
                .collect(),
        );
        if connection.actual_expr.as_ref() != Some(&expected)
            && connection.actual_expr.as_ref()
                != Some(&sv::ir::Expr::Ident(connection.actual.clone()))
        {
            return Err(invalid("an unpacked structure port currently requires a named variable or an input assignment pattern".into()));
        }
        for (member, _) in port.r#type().structure_leaves() {
            let actual = format!("{}.{member}", connection.actual);
            expanded.push(LoweredSvPortConnection {
                formal: format!("{}.{member}", connection.formal),
                actual: actual.clone(),
                actual_expr: Some(sv::ir::Expr::Ident(actual)),
                implicit: false,
                bound_pattern: None,
                union_actual: None,
                record_array: None,
                array_operand: None,
            });
        }
    }
    Ok(std::borrow::Cow::Owned(expanded))
}

pub(super) fn bind_port_patterns(
    connections: &mut [LoweredSvPortConnection],
    child: &sv::ir::Module,
    design: &mut sv::Design,
) -> Result<(), ParserError> {
    for connection in connections {
        let Some(pattern) = connection.bound_pattern.take() else {
            continue;
        };
        let port = child
            .ports()
            .iter()
            .find(|port| port.name() == connection.formal)
            .ok_or_else(|| {
                ParserError::illegal_context(
                    "systemverilog port assignment pattern",
                    format!("unknown port `{}`", connection.formal),
                    None,
                )
            })?;
        if port.direction() != sv::ir::PortDirection::Input {
            return Err(ParserError::illegal_context(
                "systemverilog port assignment pattern",
                "only input port assignment patterns are supported",
                None,
            ));
        }
        connection.actual_expr = Some(port.bind_pattern(&pattern, design).map_err(|error| {
            ParserError::illegal_context(
                "systemverilog port assignment pattern",
                error.to_string(),
                None,
            )
        })?);
    }
    Ok(())
}

impl LoweredSvInstance {
    /// Hierarchy indices use usize. A negative element, like a generated
    /// scope, carries its complete indexed name and uses a scalar slot.
    /// Keep the terminator of an escaped identifier before its index.
    pub(super) fn negative_name(name: &str, index: i128) -> String {
        let terminator = if name.starts_with('\\') && !name.contains(' ') {
            " "
        } else {
            ""
        };
        format!("{name}{terminator}[{index}]")
    }

    /// A separate index only for elements addressed numerically by the
    /// hierarchy. Unindexed instances and negative elements both use slot 0.
    pub(super) fn element_index(&self) -> Option<usize> {
        self.array_index.and_then(|index| index.try_into().ok())
    }
}
