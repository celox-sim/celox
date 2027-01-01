//! Packed/unpacked dimension metadata and size-query type discovery.

use super::*;
mod discovery;
pub(super) use discovery::State;
pub(super) use discovery::all_class_signatures;
pub(super) use discovery::hides_scope_item;
pub(super) use discovery::local_constants;
pub(super) use discovery::same_tables;
pub(super) use discovery::specialization_return_types;
mod query_binding;
mod structure_bits;
pub(super) use discovery::query_operand_dimensions_id;
#[cfg(test)]
pub(super) use query_binding::QUERY_CONTEXT_VARIABLES;
pub(super) use structure_bits::structure_bit_size;
mod queries;
pub(super) use query_binding::{
    pattern_operands, query_context_for_operand, query_value, shape as operand_shape,
    type_reference_context, validate_data_operand, validate_query_actual,
};

/// Imported interface member shapes remain visible during native discovery.
fn extend_interface_dimensions(tree: &AnalysisContext<'_>, dimensions: &mut PackedDimensions) {
    let imported = scope::imported(tree);
    if imported.interface_members.is_empty() {
        return;
    }
    for (name, ty) in imported
        .ports
        .iter()
        .map(|port| (port.name(), port.r#type()))
        .chain(
            imported
                .signals
                .iter()
                .map(|signal| (signal.name(), signal.r#type())),
        )
    {
        if dimensions.get(name).is_none() {
            dimensions.insert(name.to_string(), procedural::dimensions_from_type(ty));
        }
    }
}

pub(super) fn bound_bits_type(
    tree: &AnalysisContext<'_>,
    expression: &Expr,
    dimensions: &PackedDimensions,
) -> Option<ExprType> {
    let width = expr_static_width(tree, expression, dimensions)?;
    let signed = expr_signedness_with_constant_functions(
        expression,
        &SizeQuerySignedness {
            dimensions,
            const_env: &dimensions.const_env,
        },
        &dimensions.functions,
        &dimensions.function_return_types,
        &tree.functions,
        &dimensions.const_env,
    )?;
    Some(ExprType {
        width: width.max(1),
        signed,
    })
}

/// Resolve signedness recursively from lexical declarations and parameter types.
pub(super) fn expression_signedness(
    expression: &Expr,
    dimensions: &PackedDimensions,
    const_env: &ConstEnv,
) -> Option<bool> {
    expr_signedness_with_return_types(
        expression,
        &SizeQuerySignedness {
            dimensions,
            const_env,
        },
        &dimensions.functions,
        &dimensions.function_return_types,
    )
}

/// The same precedence as the former eagerly collected signedness table,
/// looking up only the identifiers used by the query operand.
struct SizeQuerySignedness<'a> {
    dimensions: &'a PackedDimensions,
    const_env: &'a ConstEnv,
}

impl Signedness for SizeQuerySignedness<'_> {
    fn signedness(&self, name: &str) -> Option<bool> {
        if let Some(variable) = self.dimensions.get(name) {
            return Some(variable.signed);
        }
        if let Some(signed) = self.const_env.get(&variable_signed_marker(name)) {
            return Some(*signed != 0);
        }
        parameter_type_from_const_env(self.const_env, name)
            .map(|ty| ty.signed)
            // A constant too wide for the numeric environment, such as a
            // wide enumeration member, is known by its literal.
            .or_else(|| match self.dimensions.parameter_values.get(name) {
                Some(Expr::Literal(literal)) => {
                    typecheck::parse_integral_literal(literal).map(|literal| literal.signed)
                }
                _ => None,
            })
            .or_else(|| self.const_env.contains_key(name).then_some(true))
    }
}

/// Locals shadow every constant projection of the enclosing binding. Retain
/// their declared shapes while checking unevaluated output/inout actuals.
pub(super) fn extend_query_local_dimensions(
    context: &mut PackedDimensions,
    locals: impl IntoIterator<Item = (String, VariableDimensions)>,
) {
    for (name, ty) in locals {
        for key in parameters::binding_keys(&name, &context.const_env, ty.packed.len()) {
            context.const_env.remove(&key);
        }
        context.parameter_values.remove(&name);
        context.const_env.insert(
            variable_dimensions_marker(&name),
            (ty.unpacked.len() + ty.packed.len()) as i128,
        );
        context.const_env.insert(
            variable_unpacked_dimensions_marker(&name),
            ty.unpacked.len() as i128,
        );
        context.insert(name, ty);
    }
}

pub(super) fn packed_dimensions_from_ports_and_signals(
    ports: &[Port],
    signals: &[Signal],
    const_env: &ConstEnv,
    type_aliases: &TypeAliases,
) -> PackedDimensions {
    let mut dimensions = HashMap::default();
    for port in ports {
        dimensions.insert(
            port.name().to_string(),
            VariableDimensions::bound_to(
                VariableShape {
                    declared: type_names::Declared::new(port.r#type()),
                    chandle: port.r#type().is_chandle(),
                    randomizable: port.r#type().container().is_none()
                        && !port.r#type().holds_chandle()
                        && port.randomizable,
                    real: matches!(port.r#type().kind(), TypeKind::Real | TypeKind::Shortreal),
                    shortreal: matches!(port.r#type().kind(), TypeKind::Shortreal),
                    string: matches!(port.r#type().kind(), TypeKind::String),
                    packed: signal_packed_dimension_widths(port.r#type().packed_ranges()),
                    unpacked: unpacked_dimension_widths(port.r#type().unpacked_ranges()),
                    signed: port.r#type().is_signed(),
                    is_2state: matches!(
                        port.r#type().kind(),
                        TypeKind::Bit
                            | TypeKind::Chandle
                            | TypeKind::Real
                            | TypeKind::Shortreal
                            | TypeKind::String
                            | TypeKind::Object
                            | TypeKind::Process
                            | TypeKind::Event
                    ),
                    members: port.r#type().members.clone(),
                    signed_element_depth: port.r#type().signed_element_depth,
                },
                // The shape has the type the port was declared with.
                port.r#type(),
            )
            .with_read_only_variable(!port.is_net() && !port.randomizable),
        );
    }
    for port in ports {
        if port.r#type().unpacked_ranges().is_empty()
            && let Some(aggregate) = port.r#type().unpacked_struct()
        {
            for (name, ty) in unpacked_structs::aggregates(port.name(), port.r#type()) {
                dimensions.insert(name, procedural::dimensions_from_type(&ty));
            }
            for leaf in aggregate.leaves() {
                let mut dims = procedural::dimensions_from_type(&leaf.r#type);
                dims.randomizable &= port.randomizable;
                dimensions.insert(leaf.name(port.name()), dims);
            }
        }
    }
    for signal in signals {
        dimensions.insert(
            signal.name().to_string(),
            VariableDimensions::bound_to(
                VariableShape {
                    declared: type_names::Declared::new(signal.r#type()),
                    chandle: signal.r#type().is_chandle(),
                    randomizable: signal.r#type().container().is_none()
                        && !signal.r#type().holds_chandle()
                        && !signal.is_net()
                        && !signal.is_const,
                    real: matches!(signal.r#type().kind(), TypeKind::Real | TypeKind::Shortreal),
                    shortreal: matches!(signal.r#type().kind(), TypeKind::Shortreal),
                    string: matches!(signal.r#type().kind(), TypeKind::String),
                    packed: signal_packed_dimension_widths(signal.r#type().packed_ranges()),
                    unpacked: unpacked_dimension_widths(signal.r#type().unpacked_ranges()),
                    signed: signal.r#type().is_signed(),
                    is_2state: matches!(
                        signal.r#type().kind(),
                        TypeKind::Bit
                            | TypeKind::Chandle
                            | TypeKind::Real
                            | TypeKind::Shortreal
                            | TypeKind::String
                            | TypeKind::Object
                            | TypeKind::Process
                            | TypeKind::Event
                    ),
                    members: signal.r#type().members.clone(),
                    signed_element_depth: signal.r#type().signed_element_depth,
                },
                // The shape has the type the signal was declared with.
                signal.r#type(),
            )
            .with_read_only_variable(signal.is_const),
        );
    }
    PackedDimensions::new(dimensions, const_env, type_aliases)
}

// Avoid carrying two copies of each subtraction and a direction
// test into every array stride, select guard and instance. Preserve
// signed int promotion, including a factor of one: the plain "1"
// sentinel would discard it in select arithmetic.
fn literal_stride(left: &ConstExpr, right: &ConstExpr) -> Option<ConstExpr> {
    let left = selects::literal_bound(left)?;
    let right = selects::literal_bound(right)?;
    let width = (left - right).abs().checked_add(1)?;
    Some(ConstExpr::Literal(if width == 1 {
        "32'sd1".into()
    } else {
        width.to_string()
    }))
}

pub(super) fn signal_packed_dimension_widths(ranges: &[PackedRange]) -> Vec<PackedDimension> {
    ranges
        .iter()
        .map(|range| {
            let left = range.left().clone();
            let right = range.right().clone();
            if let Some(width) = literal_stride(&left, &right) {
                return PackedDimension {
                    left,
                    right,
                    width,
                    normalize_single: false,
                };
            }
            let width = |high: ConstExpr, low: ConstExpr| ConstExpr::Binary {
                left: Box::new(ConstExpr::Binary {
                    left: Box::new(high),
                    op: BinaryOp::Sub,
                    right: Box::new(low),
                }),
                op: BinaryOp::Add,
                right: Box::new(ConstExpr::Literal("1".to_string())),
            };
            let width = ConstExpr::Mux {
                condition: Box::new(ConstExpr::Binary {
                    left: Box::new(left.clone()),
                    op: BinaryOp::Ge,
                    right: Box::new(right.clone()),
                }),
                then_expr: Box::new(width(left.clone(), right.clone())),
                else_expr: Box::new(width(right.clone(), left.clone())),
            };
            PackedDimension {
                left,
                right,
                width,
                normalize_single: false,
            }
        })
        .collect()
}

pub(super) fn unpacked_dimension_widths(ranges: &[UnpackedRange]) -> Vec<UnpackedDimension> {
    ranges
        .iter()
        .map(|range| {
            let left = range.left().clone();
            let right = range.right().clone();
            if let Some(width) = literal_stride(&left, &right) {
                return UnpackedDimension { left, right, width };
            }
            let width = ConstExpr::Mux {
                condition: Box::new(ConstExpr::Binary {
                    left: Box::new(left.clone()),
                    op: BinaryOp::Ge,
                    right: Box::new(right.clone()),
                }),
                then_expr: Box::new(ConstExpr::Binary {
                    left: Box::new(left.clone()),
                    op: BinaryOp::Sub,
                    right: Box::new(right.clone()),
                }),
                else_expr: Box::new(ConstExpr::Binary {
                    left: Box::new(right.clone()),
                    op: BinaryOp::Sub,
                    right: Box::new(left.clone()),
                }),
            };
            UnpackedDimension {
                left,
                right,
                width: add_expr(width, ConstExpr::Literal("1".to_string())),
            }
        })
        .collect()
}

pub(super) fn function_packed_dimension_widths(ranges: &[PackedRange]) -> Vec<PackedDimension> {
    signal_packed_dimension_widths(ranges)
        .into_iter()
        .map(|mut dimension| {
            dimension.normalize_single = true;
            dimension
        })
        .collect()
}

pub(super) fn parameter_marker(name: &str) -> String {
    ["__parameter::", name].concat()
}

pub(super) fn local_parameter_marker(name: &str) -> String {
    ["__parameter::local::", name].concat()
}

pub(super) fn enum_marker(name: &str) -> String {
    ["__enum::", name].concat()
}

pub(super) fn parameter_width_marker(name: &str) -> String {
    ["__parameter::width::", name].concat()
}

pub(super) fn parameter_signed_marker(name: &str) -> String {
    ["__parameter::signed::", name].concat()
}

pub(super) fn parameter_two_state_marker(name: &str) -> String {
    ["__parameter::two_state::", name].concat()
}

pub(super) fn parameter_is_two_state_in_const_env(const_env: &ConstEnv, name: &str) -> bool {
    const_env
        .get(&parameter_two_state_marker(name))
        .is_some_and(|two_state| *two_state != 0)
}

pub(super) fn parameter_rank_marker(name: &str) -> String {
    ["__parameter::rank::", name].concat()
}

pub(super) fn parameter_dimensions_marker(name: &str) -> String {
    ["__parameter::dimensions::", name].concat()
}

pub(super) fn parameter_dimension_marker(name: &str, index: usize, bound: &str) -> String {
    format!("__parameter::dimension::{index}::{bound}::{name}")
}

pub(super) fn parameter_signed_element_marker(name: &str) -> String {
    ["__parameter::signed_element::", name].concat()
}

/// Present for a parameter of unpacked array type whose element constants
/// are published; the payload is their count.
pub(super) fn parameter_elements_marker(name: &str) -> String {
    ["__parameter::elements::", name].concat()
}

/// A fact about the published elements of the unpacked array parameter
/// `name`: the `left` and `right` bounds of its dimension, the `type` of an
/// element (its width shifted left by two, whether it is two-state in bit
/// one, and its sign in bit zero), the value and mask chunks of packed
/// storage (`valueN`, `maskN`, least significant first), or the number of
/// packed dimensions (`packed`) and their bounds, outermost first.
pub(super) fn parameter_element_marker(name: &str, fact: impl std::fmt::Display) -> String {
    format!("__parameter::element::{fact}::{name}")
}

/// Present for an unpacked array parameter of packed structures whose
/// element constants are published with the layout of their members; the
/// payload is the number of members.
pub(super) fn parameter_element_members_marker(name: &str) -> String {
    ["__parameter::element_members::", name].concat()
}

/// The `offset` of member `path` (`a.b` for a member of a member) in an
/// element of the unpacked array parameter `name`, or its `type`: its width
/// shifted left by two, the two-state flag in bit one, and the sign in bit zero.
pub(super) fn parameter_element_member_marker(name: &str, fact: &str, path: &str) -> String {
    format!("__parameter::element_member::{fact}::{path}::{name}")
}

/// Present for a parameter of packed structure type whose member constants
/// are published; the payload is their count.
pub(super) fn parameter_members_marker(name: &str) -> String {
    ["__parameter::members::", name].concat()
}

/// The value of member `path` (`a.b` for a member of a member) of the packed
/// structure parameter `name`.
pub(super) fn parameter_member_value_marker(name: &str, path: &str) -> String {
    format!("__parameter::member::value::{path}::{name}")
}

/// One 128-bit chunk of the member value, starting at bit `128 * chunk`.
pub(super) fn parameter_member_chunk_marker(name: &str, path: &str, chunk: usize) -> String {
    if chunk == 0 {
        return parameter_member_value_marker(name, path);
    }
    format!("__parameter::member::value{chunk}::{path}::{name}")
}

/// Unknown bits in a 128-bit chunk of a packed structure member.
pub(super) fn parameter_member_mask_marker(name: &str, path: &str, chunk: usize) -> String {
    format!("__parameter::member::mask{chunk}::{path}::{name}")
}

/// The type of that member: its width, shifted left by one, and its sign.
pub(super) fn parameter_member_type_marker(name: &str, path: &str) -> String {
    format!("__parameter::member::type::{path}::{name}")
}

pub(super) fn variable_bits_marker(name: &str) -> String {
    ["__variable::bits::", name].concat()
}

pub(super) fn variable_size_marker(name: &str) -> String {
    ["__variable::size::", name].concat()
}

pub(super) fn variable_signed_marker(name: &str) -> String {
    ["__variable::signed::", name].concat()
}

pub(super) fn variable_dimensions_marker(name: &str) -> String {
    ["__variable::dimensions::", name].concat()
}

pub(super) fn variable_unpacked_dimensions_marker(name: &str) -> String {
    ["__variable::unpacked_dimensions::", name].concat()
}

pub(super) fn variable_dimension_marker(name: &str, index: usize, bound: &str) -> String {
    format!("__variable::dimension::{index}::{bound}::{name}")
}

/// Preliminary module discovery cannot see unqualified generate-local names.
/// Restore their declared ranges before lowering selections, so an unpacked
/// index removes an array dimension rather than selecting one packed bit.
fn extend_variable_dimensions_from_const_env(context: &mut PackedDimensions, const_env: &ConstEnv) {
    for (key, count) in const_env {
        let Some(name) = key.strip_prefix("__variable::dimensions::") else {
            continue;
        };
        extend_variable_dimensions_from_markers(context, const_env, name, *count);
    }
}

/// [`extend_variable_dimensions_from_const_env`] for the variables `names`
/// only.
fn extend_variable_dimensions_of(
    context: &mut PackedDimensions,
    const_env: &ConstEnv,
    names: &HashSet<String>,
) {
    for name in names {
        if let Some(count) = const_env.get(&variable_dimensions_marker(name)) {
            extend_variable_dimensions_from_markers(context, const_env, name, *count);
        }
    }
}

/// The shape of variable `name` that the markers of `const_env` describe,
/// `count` dimensions of it, in `context`.
fn extend_variable_dimensions_from_markers(
    context: &mut PackedDimensions,
    const_env: &ConstEnv,
    name: &str,
    count: i128,
) {
    {
        let Some(unpacked) = const_env.get(&variable_unpacked_dimensions_marker(name)) else {
            return;
        };
        let ranges = (0..count)
            .map(|index| {
                let index = usize::try_from(index).ok()?;
                let left = *const_env.get(&variable_dimension_marker(name, index, "left"))?;
                let right = *const_env.get(&variable_dimension_marker(name, index, "right"))?;
                Some(PackedRange::new(
                    types::bound_literal(left),
                    types::bound_literal(right),
                ))
            })
            .collect::<Option<Vec<_>>>();
        let Some(mut ranges) = ranges else { return };
        let Ok(unpacked) = usize::try_from(*unpacked) else {
            return;
        };
        if unpacked > ranges.len() {
            return;
        }
        let packed_ranges = ranges.split_off(unpacked);
        let ty = Type::from(TypeShape {
            kind: TypeKind::Logic,
            is_signed: variable_type_is_signed(const_env, name),
            packed_ranges,
            unpacked_ranges: ranges
                .into_iter()
                .map(|range| UnpackedRange::new(range.left, range.right))
                .collect(),
            members: Default::default(),
            signed_element_depth: None,
            keyword: type_names::Keyword::default(),
        });
        let mut shape = procedural::dimensions_from_type(&ty);
        // The markers keep the shape, not the declared type.
        shape.declared = type_names::Declared::default();
        if let Some(existing) = context.get(name) {
            shape.declared = existing.declared.clone();
            shape.randomizable = existing.randomizable;
            shape.members = existing.members.clone();
            shape.is_2state = existing.is_2state;
            shape.signed_element_depth = existing.signed_element_depth;
            shape = shape.with_enumeration(existing.retained_enumeration());
            // The marker keeps the container type the variable keeps, after
            // the changes above, which forget it.
            if let Some(container) = existing.container_declaration() {
                shape.keep_container(Some(container.clone()));
            }
        }
        context.insert(name.to_string(), shape);
    }
}

pub(super) fn variable_size_function_width(
    const_env: &ConstEnv,
    name: &str,
    first_dimension_only: bool,
) -> Option<usize> {
    let marker = if first_dimension_only {
        variable_size_marker(name)
    } else {
        variable_bits_marker(name)
    };
    usize::try_from(*const_env.get(&marker)?).ok()
}

fn variable_type_is_signed(const_env: &ConstEnv, name: &str) -> bool {
    const_env
        .get(&variable_signed_marker(name))
        .is_some_and(|signed| *signed != 0)
}

pub(super) fn extend_const_env_with_variable_types<'a>(
    functions: &const_functions::ConstantFunctions,
    const_env: &mut ConstEnv,
    variables: impl Iterator<Item = (&'a str, &'a Type)>,
) {
    for (name, r#type) in variables {
        const_env.insert(
            variable_dimensions_marker(name),
            (r#type.unpacked_ranges().len() + r#type.packed_ranges().len()) as i128,
        );
        const_env.insert(
            variable_unpacked_dimensions_marker(name),
            r#type.unpacked_ranges().len() as i128,
        );
        for (index, (left, right)) in r#type
            .unpacked_ranges()
            .iter()
            .map(|range| (range.left(), range.right()))
            .chain(
                r#type
                    .packed_ranges()
                    .iter()
                    .map(|range| (range.left(), range.right())),
            )
            .enumerate()
        {
            for (bound, value) in [("left", left), ("right", right)] {
                let key = variable_dimension_marker(name, index, bound);
                if let Some(value) = eval_ast_const_expr(functions, value, const_env) {
                    const_env.insert(key, value);
                } else {
                    const_env.remove(&key);
                }
            }
        }
        let dimension_width = |range: &PackedRange| {
            let left = eval_ast_const_expr(functions, range.left(), const_env)?;
            let right = eval_ast_const_expr(functions, range.right(), const_env)?;
            usize::try_from(left.abs_diff(right)).ok()?.checked_add(1)
        };
        let unpacked_widths = r#type
            .unpacked_ranges()
            .iter()
            .map(|range| {
                let left = eval_ast_const_expr(functions, range.left(), const_env)?;
                let right = eval_ast_const_expr(functions, range.right(), const_env)?;
                usize::try_from(left.abs_diff(right)).ok()?.checked_add(1)
            })
            .collect::<Option<Vec<_>>>();
        let packed_widths = r#type
            .packed_ranges()
            .iter()
            .map(dimension_width)
            .collect::<Option<Vec<_>>>();
        let (Some(unpacked_widths), Some(packed_widths)) = (unpacked_widths, packed_widths) else {
            continue;
        };
        let bits = unpacked_widths
            .iter()
            .chain(&packed_widths)
            .try_fold(1usize, |width, dimension| width.checked_mul(*dimension));
        let size = unpacked_widths
            .first()
            .or_else(|| packed_widths.first())
            .copied()
            .unwrap_or(1);
        if let Some(bits) = bits.and_then(|bits| i128::try_from(bits).ok()) {
            const_env.insert(variable_bits_marker(name), bits);
        }
        if let Ok(size) = i128::try_from(size) {
            const_env.insert(variable_size_marker(name), size);
        }
        const_env.insert(variable_signed_marker(name), r#type.is_signed() as i128);
    }
}

pub(crate) fn insert_parameter_type_markers(
    const_env: &mut ConstEnv,
    name: &str,
    r#type: ExprType,
) {
    if let Ok(width) = i128::try_from(r#type.width) {
        const_env.insert(parameter_width_marker(name), width);
        const_env.insert(parameter_signed_marker(name), r#type.signed as i128);
    }
}

pub(super) fn parameter_types_from_const_env(const_env: &ConstEnv) -> HashMap<String, ExprType> {
    #[cfg(test)]
    PARAMETER_TYPE_SCAN_ENTRIES.with(|count| count.set(count.get() + const_env.len()));
    const PREFIX: &str = "__parameter::width::";
    const_env
        .iter()
        .filter_map(|(marker, width)| {
            let name = marker.strip_prefix(PREFIX)?;
            let width = usize::try_from(*width).ok()?;
            let signed = const_env
                .get(&parameter_signed_marker(name))
                .is_some_and(|signed| *signed != 0);
            Some((name.to_string(), ExprType { width, signed }))
        })
        .collect()
}

/// Read one parameter's type without reconstructing the whole environment.
pub(super) fn parameter_type_from_const_env(const_env: &ConstEnv, name: &str) -> Option<ExprType> {
    parameter_type_from_lookup(name, &|marker| const_env.get(marker).copied())
}

pub(super) fn parameter_type_from_lookup(
    name: &str,
    lookup: &impl Fn(&str) -> Option<i128>,
) -> Option<ExprType> {
    let width = usize::try_from(lookup(&parameter_width_marker(name))?).ok()?;
    let signed = lookup(&parameter_signed_marker(name)).is_some_and(|signed| signed != 0);
    Some(ExprType { width, signed })
}

#[cfg(test)]
thread_local! {
    static SYNTAX_TYPE_DISCOVERIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static PARAMETER_TYPE_SCAN_ENTRIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static CLASS_SIGNATURE_BINDINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Preparations of a class specialization that copy the scope tables.
    pub(in crate::ast) static SPECIALIZATION_PREPARATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Copies of the scope tables that the scopes of classes are made in.
    pub(in crate::ast) static CLASS_SCOPE_COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Scope discoveries that queries settle.
    pub(super) static SCOPE_SETTLES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Class signature bindings of the discoveries that bind them.
    pub(super) static SETTLE_CLASS_BINDINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Specializations made for the references of class scopes.
    pub(super) static CLASS_REFERENCE_SPECIALIZATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Discover without the settled scopes and repeated references that
    /// queries share, to compare with the shared results.
    pub(super) static UNSHARED_DISCOVERY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a test asked for [`UNSHARED_DISCOVERY`].
pub(super) fn unshared_discovery() -> bool {
    #[cfg(test)]
    return UNSHARED_DISCOVERY.with(std::cell::Cell::get);
    #[cfg(not(test))]
    false
}

#[cfg(test)]
mod tests;

pub(super) fn parameter_packed_dimensions(parameters: &[Parameter]) -> VariablePackedDimensions {
    // The enumerated type a parameter is declared with (6.19), also one too
    // wide for its members to be materialized.
    let enumeration = |parameter: &Parameter| {
        parameter
            .semantic_type
            .as_ref()
            .map(semantic_types::ConstantType::enumeration)
            .unwrap_or_default()
    };
    parameters
        .iter()
        .filter(|parameter| {
            !parameter.packed_ranges.is_empty() || enumeration(parameter).declaration().is_some()
        })
        .map(|parameter| {
            (
                parameter.name.clone(),
                VariableDimensions::new(VariableShape {
                    declared: type_names::Declared::default(),
                    chandle: false,
                    randomizable: true,
                    real: false,
                    shortreal: false,
                    string: false,
                    packed: function_packed_dimension_widths(&parameter.packed_ranges),
                    unpacked: Vec::new(),
                    signed: parameter.declared_signed.unwrap_or(false),
                    is_2state: parameter.declared_is_2state,
                    members: parameter.members.clone(),
                    signed_element_depth: parameter.signed_element_depth,
                })
                .with_enumeration(enumeration(parameter)),
            )
        })
        .collect()
}
