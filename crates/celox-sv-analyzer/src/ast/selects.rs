//! Lvalue parsing and flattening packed/unpacked selections.

use super::*;

pub(super) fn constant_packed_indices_in_range(
    functions: &const_functions::ConstantFunctions,
    name: &str,
    indices: &[ConstExpr],
    dimensions: &PackedDimensions,
) -> bool {
    let Some(variable) = dimensions.get(name) else {
        return false;
    };
    let Some(indices) = indices.get(variable.unpacked.len()..) else {
        return true;
    };
    if indices.len() > variable.packed.len().max(1) {
        return false;
    }
    indices.iter().enumerate().all(|(position, index)| {
        // A run-time index is bounded where the select is flattened.
        let Some(index) = eval_ast_const_expr(functions, index, &dimensions.const_env) else {
            return true;
        };
        let Some(dimension) = variable.packed.get(position) else {
            // A scalar integral member can only select bit zero.
            return index == 0;
        };
        let (Some(left), Some(right)) = (
            eval_ast_const_expr(functions, &dimension.left, &dimensions.const_env),
            eval_ast_const_expr(functions, &dimension.right, &dimensions.const_env),
        ) else {
            return false;
        };
        (left.min(right)..=left.max(right)).contains(&index)
    })
}

/// Why a select of `name` with constant `indices` and, for a part-select,
/// `bounds` has no representation.
fn select_error(
    functions: &const_functions::ConstantFunctions,
    name: &str,
    indices: &[ConstExpr],
    bounds: Option<(&ConstExpr, &ConstExpr)>,
    dimensions: &PackedDimensions,
) -> AnalyzerError {
    let what = if bounds.is_some() {
        "part-select"
    } else {
        "select"
    };
    let Some(variable) = dimensions.get(name) else {
        return unsupported(format!("{what} of `{name}`"));
    };
    let const_env = &dimensions.const_env;
    let ranges = variable
        .unpacked
        .iter()
        .map(|range| (&range.left, &range.right))
        .chain(
            variable
                .packed
                .iter()
                .map(|range| (&range.left, &range.right)),
        );
    for (position, (index, (left, right))) in indices.iter().zip(ranges.clone()).enumerate() {
        if const_expr_is_out_of_range(functions, index, left, right, const_env) {
            return unsupported(format!(
                "index {} of `{name}` outside its declared range",
                position + 1
            ));
        }
    }
    if let Some((msb, lsb)) = bounds
        && let Some((left, right)) = ranges.clone().nth(indices.len())
        && (const_expr_is_out_of_range(functions, msb, left, right, const_env)
            || const_expr_is_out_of_range(functions, lsb, left, right, const_env))
    {
        return unsupported(format!(
            "part-select of `{name}` outside its declared range"
        ));
    }
    unsupported(format!("{what} of `{name}`"))
}

fn fixed_int_literal(expr: &ConstExpr) -> Option<i32> {
    let ConstExpr::Literal(text) = expr else {
        return None;
    };
    fixed_int_text(text)
}

pub(super) fn fixed_int_text(text: &str) -> Option<i32> {
    let (value, width, signed) = typecheck::parse_small_bits(text)?;
    if !signed || width != 32 {
        return None;
    }
    i32::try_from(value).ok()
}

/// For flat coordinates only the numeric value is consumed. A known
/// unsigned literal promoted to 32 bits can participate in the bound.
/// Symbolic defaults and context-dependent arithmetic must remain intact.
fn fixed_dimension_bound(
    tree: &AnalysisContext<'_>,
    dims: &PackedDimensions,
    expr: &ConstExpr,
    depth: u8,
) -> Option<i32> {
    checked_int(expr, depth, true, &|n| {
        // Uninstantiated defaults remain symbolic. A selected generate
        // block in a specialization already substitutes the literal for
        // every occurrence, including parameters derived from overrides.
        let value = dims.const_env.get(n)?;
        if dims
            .generate_shadowed
            .as_ref()
            .is_some_and(|names| names.contains(n))
            || !tree.parameter_overrides.contains_key(n)
                && (tree.generate_scope.is_none()
                    || i128::from(*dims.bound_ints.as_ref()?.get(n)?) != *value)
        {
            return None;
        }
        let ty = parameter_type_from_const_env(&dims.const_env, n)?;
        if !ty.signed || ty.width != 32 {
            return None;
        }
        if dims.const_env.get(&parameter_marker(n)) != Some(value) {
            return None;
        }
        i32::try_from(*value).ok().filter(|i| *i >= 0)
    })
}

/// A shape shared by all specializations cannot freeze a parameter default.
pub(super) fn literal_bound(expr: &ConstExpr) -> Option<i32> {
    checked_int(expr, 0, false, &|_| None)
}

fn promoted_unsigned(expr: &ConstExpr) -> Option<i32> {
    let ConstExpr::Literal(text) = expr else {
        return None;
    };
    let (value, width, signed) = typecheck::parse_small_bits(text)?;
    if signed || width > 32 {
        return None;
    }
    i32::try_from(value).ok()
}

fn checked_int(
    expr: &ConstExpr,
    depth: u8,
    coordinate: bool,
    binding: &impl Fn(&str) -> Option<i32>,
) -> Option<i32> {
    if depth == 8 {
        return None;
    }
    match expr {
        ConstExpr::Ident(n) => binding(n),
        ConstExpr::Binary { left, op, right } => {
            let operation = match op {
                BinaryOp::Add => i32::checked_add,
                BinaryOp::Sub => i32::checked_sub,
                BinaryOp::Mul => i32::checked_mul,
                BinaryOp::Div => i32::checked_div,
                _ => return None,
            };
            // Require a full-width operand at every operation. Neither
            // widening nor switching to unsigned can change the result of
            // these operations on nonnegative values that fit signed int.
            // A stride also needs the signed type, so it never opts in.
            let (a, b) = match (
                checked_int(left, depth + 1, coordinate, binding),
                checked_int(right, depth + 1, coordinate, binding),
            ) {
                (Some(a), Some(b)) => (a, b),
                (Some(a), None) if coordinate => (a, promoted_unsigned(right)?),
                (None, Some(b)) if coordinate => (promoted_unsigned(left)?, b),
                _ => return None,
            };
            operation(a, b).filter(|i| *i >= 0)
        }
        _ => fixed_int_literal(expr),
    }
}

/// Count unpacked coordinates from the left and packed bits from the
/// right. The origin and last coordinate are nonnegative signed ints.
pub(super) struct FixedAxis {
    origin: i32,
    last: i32,
    pub(super) width: i32,
}

impl FixedAxis {
    pub(super) fn position(&self, prefix: i32, value: i32) -> Option<i32> {
        if !(self.origin.min(self.last)..=self.origin.max(self.last)).contains(&value) {
            return None;
        }
        prefix
            .checked_mul(self.width)?
            .checked_add((value - self.origin).abs())
    }
}

pub(super) fn fixed_axes<'a>(
    tree: &'a AnalysisContext<'_>,
    dims: &'a PackedDimensions,
    d: &'a VariableDimensions,
) -> impl Iterator<Item = Option<FixedAxis>> + 'a {
    d.unpacked
        .iter()
        .map(|r| (&r.left, &r.right))
        .chain(d.packed.iter().map(|r| (&r.right, &r.left)))
        .map(move |(origin, last)| {
            let origin = fixed_dimension_bound(tree, dims, origin, 0)?;
            let last = fixed_dimension_bound(tree, dims, last, 0)?;
            let width = (origin - last).abs().checked_add(1)?;
            Some(FixedAxis {
                origin,
                last,
                width,
            })
        })
}

/// A generate loop can instantiate the same selection thousands of times.
/// Form the two flat bounds before building guard, stride and direction
/// expressions. Limit this to known, nonnegative signed int coordinates:
/// each intermediate must fit the generated arithmetic's original width.
/// Unpacked coordinates count from the left, packed bits from the right.
/// A range uses the same prefix twice with a different last coordinate.
fn fixed_array_select(
    tree: &AnalysisContext<'_>,
    name: &str,
    indices: &[ConstExpr],
    dims: &PackedDimensions,
    suffix: Option<&ConstExpr>,
) -> Option<(i32, i32, bool)> {
    let d = dims.get(name)?;
    let unpacked = d.unpacked.len();
    // Ordinary single packed ranges still use declared coordinates.
    let count = indices.len() + usize::from(suffix.is_some());
    if count == 0
        || count < unpacked
        || count > unpacked + d.packed.len()
        || (unpacked == 0 && d.packed.len() == 1 && !d.packed[0].normalize_single)
        || d.dpi.open.is_some()
    {
        return None;
    }
    let mut total = 1i32;
    let mut offset = 0i32;
    let mut width = 1i32;
    let mut coordinates = indices.iter().chain(suffix);
    for axis in fixed_axes(tree, dims, d) {
        let axis = axis?;
        total = total.checked_mul(axis.width)?;
        if let Some(index) = coordinates.next() {
            offset = axis.position(offset, literal_bound(index)?)?;
        } else {
            offset = offset.checked_mul(axis.width)?;
            width = width.checked_mul(axis.width)?;
        }
    }
    let signed = if count == unpacked {
        d.signed
    } else {
        selects_signed_element(name, count - unpacked, dims)
    };
    debug_assert!(offset + width <= total);
    Some((offset + width - 1, offset, signed))
}

/// Syntax-independent index-only assignment target flattening.
pub(super) fn lvalue_from_indices(
    tree: &AnalysisContext<'_>,
    name: String,
    indices: Vec<ConstExpr>,
    packed_dimensions: &PackedDimensions,
) -> Converted<LValue> {
    if let Some((msb, lsb, signed)) =
        fixed_array_select(tree, &name, &indices, packed_dimensions, None)
    {
        return Ok(LValue::Select {
            name,
            msb: ConstExpr::Literal(msb.to_string()),
            lsb: ConstExpr::Literal(lsb.to_string()),
            signed,
            array_slice_width: None,
            array_slice_reversed: false,
            window: None,
            is_2state: false,
        });
    }
    if let Some((array_offset, packed_indices)) =
        flatten_variable_select(&name, &indices, packed_dimensions)
    {
        if !packed_indices.is_empty() {
            if let Some((msb, lsb)) =
                flatten_packed_select(tree, &name, packed_indices, packed_dimensions)
            {
                let signed = selects_signed_element(&name, packed_indices.len(), packed_dimensions);
                return Ok(LValue::Select {
                    name,
                    msb: add_expr(array_offset.clone(), msb),
                    lsb: add_expr(array_offset, lsb),
                    signed,
                    array_slice_width: None,
                    array_slice_reversed: false,
                    window: None,
                    is_2state: false,
                });
            }
        } else if let Some(dimensions) = packed_dimensions.get(&name)
            && !dimensions.unpacked.is_empty()
            && indices.len() == dimensions.unpacked.len()
        {
            let width = packed_width(&dimensions.packed);
            return Ok(LValue::Select {
                name,
                msb: add_expr(
                    array_offset.clone(),
                    ConstExpr::Binary {
                        left: Box::new(width),
                        op: BinaryOp::Sub,
                        right: Box::new(ConstExpr::Literal("1".to_string())),
                    },
                ),
                lsb: array_offset,
                signed: dimensions.signed,
                array_slice_width: None,
                array_slice_reversed: false,
                window: None,
                is_2state: false,
            });
        } else if let Some(dimensions) = packed_dimensions.get(&name)
            && !dimensions.unpacked.is_empty()
            && !indices.is_empty()
            && indices.len() < dimensions.unpacked.len()
        {
            let width = remaining_unpacked_selection_width(dimensions, indices.len());
            // A row is still an array, even when just one element remains.
            // Preserve its stride so reads and writes of real-valued rows
            // copy the payload instead of converting a scalar (7.6).
            let array_slice_width = dimensions
                .real
                .then(|| remaining_unpacked_selection_width(dimensions, indices.len() + 1));
            return Ok(LValue::Select {
                name,
                msb: add_expr(
                    array_offset.clone(),
                    ConstExpr::Binary {
                        left: Box::new(width),
                        op: BinaryOp::Sub,
                        right: Box::new(ConstExpr::Literal("1".to_string())),
                    },
                ),
                lsb: array_offset,
                signed: dimensions.signed,
                array_slice_width,
                array_slice_reversed: false,
                window: None,
                is_2state: false,
            });
        }
    }
    if !indices.is_empty()
        && packed_dimensions
            .get(&name)
            .is_some_and(|dimensions| !dimensions.unpacked.is_empty())
    {
        return Err(select_error(
            &tree.functions,
            &name,
            &indices,
            None,
            packed_dimensions,
        ));
    }
    if indices.len() == 1 {
        let signed = selects_signed_element(&name, 1, packed_dimensions);
        let bit = indices.into_iter().next().unwrap();
        return Ok(LValue::Select {
            name,
            msb: bit.clone(),
            lsb: bit,
            signed,
            array_slice_width: None,
            array_slice_reversed: false,
            window: None,
            is_2state: false,
        });
    }

    Ok(LValue::Ident(name))
}

/// Fold the invalid-element sentinel emitted by `flatten_variable_select`.
/// Keep the selected integral type even in an unselected conditional arm:
/// both operands determine the conditional width and signedness (11.4.11).
pub(super) fn invalid_unpacked_read(
    tree: &AnalysisContext<'_>,
    table: &semantic_types::TyTable,
    source: &Expr,
    lhs: &LValue,
    dimensions: &PackedDimensions,
) -> Option<Expr> {
    let functions = &tree.functions;
    let LValue::Select {
        name,
        msb,
        lsb,
        signed,
        is_2state,
        array_slice_width,
        window,
        ..
    } = lhs
    else {
        return None;
    };
    // A clipped array slice must keep its receiver and bounds even if
    // every position is invalid. A constant would lose the destination
    // of an output or inout argument (7.4.5, 13.5).
    if array_slice_width.is_some() && window.is_some() {
        return None;
    }
    let variable = dimensions.get(name)?;
    if variable.unpacked.is_empty() || variable.real || variable.class_in(table).is_some() {
        return None;
    }
    let full_width =
        lvalue_expr_type(&tree.functions, &LValue::Ident(name.clone()), dimensions)?.width;
    let msb = eval_ast_const_expr(functions, msb, &dimensions.const_env)?;
    let lsb = eval_ast_const_expr(functions, lsb, &dimensions.const_env)?;
    if msb < lsb || lsb < i128::try_from(full_width).ok()? {
        return None;
    }
    let width = usize::try_from(msb.checked_sub(lsb)?)
        .ok()?
        .checked_add(1)?;
    let signing = if *signed { "s" } else { "" };
    // A string element defaults to the empty-string handle (7.4.5).
    // A two-state member of a four-state structure element reads its
    // default converted to two states (IEEE 1800-2023 7.2.1).
    let digit = if variable.string || variable.is_2state || *is_2state {
        "0"
    } else {
        "x"
    };
    let default = Expr::Literal(format!("{width}'{signing}b{digit}"));
    // The selection has a known value, but its receiver is still evaluated.
    // Truncating the concatenation retains that evaluation exactly once.
    Some(if inlining::effectful(source) {
        Expr::Resize {
            expr: Box::new(Expr::Concat(vec![source.clone(), default])),
            width,
            signed: *signed,
        }
    } else {
        default
    })
}

/// Shared syntax-independent assignment range flattening and array metadata.
pub(super) fn lvalue_from_range(
    tree: &AnalysisContext<'_>,
    name: String,
    indices: Vec<ConstExpr>,
    mut msb: ConstExpr,
    mut lsb: ConstExpr,
    clip_packed: bool,
    packed_dimensions: &PackedDimensions,
) -> Converted<LValue> {
    let (array_slice_width, array_slice_reversed) =
        unpacked_select_range_metadata(tree, &name, &indices, &msb, &lsb, packed_dimensions)
            .map_or((None, false), |(width, reversed)| (Some(width), reversed));
    if clip_packed
        && array_slice_width.is_none()
        && let Some(slice) =
            clipped_unpacked_range(tree, &name, &indices, &msb, &lsb, packed_dimensions)
    {
        return Ok(slice);
    }
    let window = if array_slice_width.is_none() {
        element_window(
            tree,
            &name,
            &indices,
            &msb,
            &lsb,
            packed_dimensions,
            clip_packed,
        )
    } else {
        None
    };
    let clip_normalized_single = clip_packed
        && indices.is_empty()
        && packed_dimensions.get(&name).is_some_and(|variable| {
            variable.unpacked.is_empty()
                && variable.packed.len() == 1
                && variable.packed[0].normalize_single
        });
    (msb, lsb) = flatten_select_range(
        tree,
        &name,
        &indices,
        msb.clone(),
        lsb.clone(),
        packed_dimensions,
        window.is_some() || clip_normalized_single,
    )
    .ok_or_else(|| {
        select_error(
            &tree.functions,
            &name,
            &indices,
            Some((&msb, &lsb)),
            packed_dimensions,
        )
    })?;
    Ok(LValue::Select {
        name,
        msb,
        lsb,
        signed: false,
        array_slice_width,
        array_slice_reversed,
        window,
        is_2state: false,
    })
}

/// The bits of the selected array element that a part-select may access
/// (IEEE 1800-2023 7.4.5, 11.5.1). A constant part-select needs this window
/// only if a bound crosses the element boundary. For a run-time select within
/// a constant unpacked element the frontend derives it from the element
/// offset of a typed variable. Keep the window for a substituted literal.
fn element_window(
    tree: &AnalysisContext<'_>,
    name: &str,
    indices: &[ConstExpr],
    msb: &ConstExpr,
    lsb: &ConstExpr,
    packed_dimensions: &PackedDimensions,
    clip_packed: bool,
) -> Option<crate::ast::SelectWindow> {
    let functions = &tree.functions;
    let constant =
        |expr: &ConstExpr| eval_ast_const_expr(functions, expr, &packed_dimensions.const_env);
    if indices.is_empty() {
        return None;
    }
    let dimensions = packed_dimensions.get(name)?;
    let unpacked = dimensions.unpacked.len();
    if indices.len() < unpacked {
        return None;
    }
    let packed_indices = indices.len() - unpacked;
    let dimension = dimensions.packed.get(packed_indices)?;
    let constant_element = indices.iter().all(|index| constant(index).is_some());
    if let (Some(msb), Some(lsb)) = (constant(msb), constant(lsb)) {
        let (left, right) = (constant(&dimension.left)?, constant(&dimension.right)?);
        let valid = left.min(right)..=left.max(right);
        if !clip_packed || (valid.contains(&msb) && valid.contains(&lsb)) {
            return None;
        }
    } else if unpacked > 0 && constant_element && !dimensions.literal_array {
        return None;
    }
    // The bits of the element: those of the dimension the select is in and
    // of the ones below it.
    let width = dimensions.packed[packed_indices..]
        .iter()
        .try_fold(1usize, |width, dimension| {
            width.checked_mul(usize::try_from(constant(&dimension.width)?).ok()?)
        })?;
    let (_, bottom) = flatten_select_range(
        tree,
        name,
        indices,
        dimension.left.clone(),
        dimension.right.clone(),
        packed_dimensions,
        false,
    )?;
    let msb = u32::try_from(width.checked_sub(1)?).ok()?;
    Some(
        match constant(&bottom).and_then(|bottom| u32::try_from(bottom).ok()) {
            Some(bottom) => crate::ast::SelectWindow::bits(bottom, bottom.checked_add(msb)?),
            None => crate::ast::SelectWindow {
                lsb: 0,
                msb,
                at: Some(Box::new(bottom)),
            },
        },
    )
}

/// Whether selecting `count` packed dimensions of `name` yields an element of
/// a signed named type, which keeps its signedness (IEEE 1800-2023 7.4.1).
fn selects_signed_element(name: &str, count: usize, packed_dimensions: &PackedDimensions) -> bool {
    packed_dimensions
        .get(name)
        .is_some_and(|dimensions| dimensions.signed_element_depth == Some(count))
}

/// The runtime start index, constant width, `+:` direction and the declared
/// packed range of a dynamic indexed part-select of `name`.
struct DynamicIndexed {
    start: ConstExpr,
    width: usize,
    plus: bool,
    ascending: bool,
}

/// Bind the declared packed range of a runtime indexed part-select.
fn dynamic_indexed_shape_values(
    functions: &const_functions::ConstantFunctions,
    name: &str,
    start: ConstExpr,
    width: usize,
    plus: bool,
    no_leading_indices: bool,
    dimensions: &PackedDimensions,
) -> Option<DynamicIndexed> {
    if width == 0 || !no_leading_indices {
        return None;
    }
    let variable = dimensions.get(name)?;
    if !variable.unpacked.is_empty() || variable.packed.len() != 1 {
        return None;
    }
    let dimension = &variable.packed[0];
    let left = eval_ast_const_expr(functions, &dimension.left, &dimensions.const_env)?;
    let right = eval_ast_const_expr(functions, &dimension.right, &dimensions.const_env)?;
    Some(DynamicIndexed {
        start,
        width,
        plus,
        ascending: left < right,
    })
}

fn const_sub(left: ConstExpr, right: ConstExpr) -> ConstExpr {
    ConstExpr::Binary {
        left: Box::new(left),
        op: BinaryOp::Sub,
        right: Box::new(right),
    }
}

/// Symbolic `(msb, lsb)` of a dynamic indexed part-select used as a write
/// target, in declared index coordinates.
fn dynamic_bounds_from_shape(shape: DynamicIndexed) -> (ConstExpr, ConstExpr) {
    let tail = const_expr_from_i128(shape.width as i128 - 1);
    let add = |left: ConstExpr, right: ConstExpr| ConstExpr::Binary {
        left: Box::new(left),
        op: BinaryOp::Add,
        right: Box::new(right),
    };
    // Index range of the selection, most-significant end first.
    match (shape.ascending, shape.plus) {
        (false, true) => (add(shape.start.clone(), tail), shape.start),
        (false, false) => (shape.start.clone(), const_sub(shape.start, tail)),
        (true, true) => (shape.start.clone(), add(shape.start, tail)),
        (true, false) => (const_sub(shape.start.clone(), tail), shape.start),
    }
}

/// An indexed slice of an unpacked array has constant size but its
/// first element can vary (IEEE 1800-2023 7.4.5). Unpacked dimensions
/// start at their left bound in storage, unlike packed dimensions.
pub(super) fn indexed_unpacked_slice(
    tree: &AnalysisContext<'_>,
    name: &str,
    indices: &[ConstExpr],
    base: &ConstExpr,
    width: &ConstExpr,
    plus: bool,
    dimensions: &PackedDimensions,
) -> Option<LValue> {
    dimensions.get(name)?.unpacked.get(indices.len())?;
    let constant =
        |expr: &ConstExpr| eval_ast_const_expr(&tree.functions, expr, &dimensions.const_env);
    if constant(base).is_some() && !tree.functions.constant_calls_system_tasks(base) {
        return None;
    }
    let count = usize::try_from(constant(width)?).ok().filter(|n| *n > 0)?;
    windowed_unpacked_slice(tree, name, indices, base, count, plus, dimensions)
}

/// A constant range that extends beyond a row has the same clipping
/// rules as an indexed slice (7.4.5). A reversed range also reverses
/// the order of elements, including the invalid slots.
fn clipped_unpacked_range(
    tree: &AnalysisContext<'_>,
    name: &str,
    indices: &[ConstExpr],
    first: &ConstExpr,
    last: &ConstExpr,
    dimensions: &PackedDimensions,
) -> Option<LValue> {
    let dimension = dimensions.get(name)?.unpacked.get(indices.len())?;
    let constant =
        |expr: &ConstExpr| eval_ast_const_expr(&tree.functions, expr, &dimensions.const_env);
    let (left, right) = (constant(&dimension.left)?, constant(&dimension.right)?);
    let (a, b) = (constant(first)?, constant(last)?);
    let range = left.min(right)..=left.max(right);
    if range.contains(&a) && range.contains(&b) {
        return None;
    }
    let count = usize::try_from(a.abs_diff(b)).ok()?.checked_add(1)?;
    let mut slice = windowed_unpacked_slice(tree, name, indices, first, count, a <= b, dimensions)?;
    if let LValue::Select {
        array_slice_reversed,
        ..
    } = &mut slice
    {
        *array_slice_reversed = a != b && (a < b) != (left < right);
    }
    Some(slice)
}

fn windowed_unpacked_slice(
    tree: &AnalysisContext<'_>,
    name: &str,
    indices: &[ConstExpr],
    base: &ConstExpr,
    count: usize,
    plus: bool,
    dimensions: &PackedDimensions,
) -> Option<LValue> {
    let variable = dimensions.get(name)?;
    let dimension = variable.unpacked.get(indices.len())?;
    let constant =
        |expr: &ConstExpr| eval_ast_const_expr(&tree.functions, expr, &dimensions.const_env);
    let stride = remaining_unpacked_selection_width(variable, indices.len() + 1);
    let bits = usize::try_from(constant(&stride)?)
        .ok()?
        .checked_mul(count)?;
    if bits > constant_folding::MAX_CONSTANT_VALUE_BITS {
        return None;
    }
    let (left, right) = (constant(&dimension.left)?, constant(&dimension.right)?);
    let start = self_determined_index(tree, base.clone(), dimensions);
    // Compare in signed coordinates even when the authored start is
    // unsigned. Reserve a zero sign bit before changing its signedness.
    let index_type = self_determined_type(tree, base, dimensions).or_else(|| {
        let ty = dimensions::bound_bits_type(tree, &const_expr_to_expr(base.clone()), dimensions)?;
        Some((ty.width, ty.signed))
    });
    let start = if let Some((width, signed)) = index_type {
        // Finish the arithmetic in its own type before widening it to
        // compare against a bound beyond INT_MAX or below INT_MIN.
        let start = ConstExpr::Resize {
            expr: Box::new(start),
            width,
            signed,
        };
        if signed {
            start
        } else {
            let width = width.max(32).checked_add(1)?;
            ConstExpr::Resize {
                expr: Box::new(ConstExpr::Resize {
                    expr: Box::new(start),
                    width,
                    signed: false,
                }),
                width,
                signed: true,
            }
        }
    } else {
        start
    };
    // Check for overlap in element coordinates. A very large invalid
    // position can wrap back into the row when multiplied by its stride.
    let tail = count as i128 - 1;
    let low = left.min(right).checked_sub(if plus { tail } else { 0 })?;
    let high = left.max(right).checked_add(if plus { 0 } else { tail })?;
    // An endpoint expanded by the slice width can exceed the signed
    // range of an unsized decimal even for a four-element array.
    let bound = |value: i128| match i32::try_from(value) {
        Ok(n) if n >= 0 => ConstExpr::Literal(n.to_string()),
        Ok(n) => ConstExpr::Literal(format!("32'sh{:x}", n as u32)),
        Err(_) => ConstExpr::Literal(format!("128'sh{:x}", value as u128)),
    };
    let overlaps = dimension_contains(&start, &bound(low), &bound(high));
    let (first, _) = dynamic_bounds_from_shape(DynamicIndexed {
        start,
        width: count,
        plus,
        ascending: left < right,
    });
    let (offset, _) = flatten_variable_select(name, indices, dimensions)?;
    // Use the evaluated left bound here too. A wider index must not
    // change the meaning of a declaration such as [-2147483648:-2147483645].
    let element = if left < right {
        const_sub(first, bound(left))
    } else {
        const_sub(bound(left), first)
    };
    let relative = ConstExpr::Binary {
        left: Box::new(element),
        op: BinaryOp::Mul,
        right: Box::new(stride.clone()),
    };
    let row = remaining_unpacked_selection_width(variable, indices.len());
    let lsb = add_expr(
        offset.clone(),
        ConstExpr::Mux {
            condition: Box::new(overlaps),
            then_expr: Box::new(relative),
            else_expr: Box::new(row.clone()),
        },
    );
    let msb = add_expr(
        lsb.clone(),
        ConstExpr::Literal(bits.checked_sub(1)?.to_string()),
    );
    // Keep the complete row as a window. Clipping this select to a
    // single packed element would discard all but its first column.
    let window = Some(crate::ast::SelectWindow {
        lsb: 0,
        msb: u32::try_from(constant(&row)?.checked_sub(1)?).ok()?,
        at: (!indices.is_empty()).then(|| Box::new(offset)),
    });
    Some(LValue::Select {
        name: name.to_owned(),
        msb,
        lsb,
        signed: false,
        array_slice_width: Some(stride),
        array_slice_reversed: false,
        window,
        is_2state: false,
    })
}

/// Syntax-independent static or supported dynamic indexed range endpoints.
pub(super) fn indexed_range_values(
    tree: &AnalysisContext<'_>,
    name: &str,
    base: ConstExpr,
    width: ConstExpr,
    plus: bool,
    index_count: usize,
    dimensions: &PackedDimensions,
) -> Converted<((ConstExpr, ConstExpr), bool)> {
    let functions = &tree.functions;
    let width = eval_ast_const_expr(functions, &width, &dimensions.const_env)
        .ok_or_else(|| unsupported("indexed part-select width that is not constant"))?;
    let start = self_determined_index(tree, base.clone(), dimensions);
    // A start that calls a function that runs a system task runs it, and is
    // not folded to its value (13.4.3).
    if (eval_ast_const_expr(functions, &start, &dimensions.const_env).is_none()
        || functions.constant_calls_system_tasks(&start))
        && let Ok(width) = usize::try_from(width)
        && let Some(shape) = dynamic_indexed_shape_values(
            &tree.functions,
            name,
            start,
            width,
            plus,
            index_count == 0,
            dimensions,
        )
    {
        // Parameters are read from their folded bit layout, whose bits start
        // at zero.
        let declared = !dimensions.const_env.contains_key(&parameter_marker(name));
        return Ok((dynamic_bounds_from_shape(shape), declared));
    }
    indexed_select_bounds_values(
        tree,
        base,
        plus,
        width,
        (Some(name), index_count),
        dimensions,
    )
    .map(|bounds| (bounds, false))
}

fn flatten_variable_select<'a>(
    name: &str,
    indices: &'a [ConstExpr],
    packed_dimensions: &PackedDimensions,
) -> Option<(ConstExpr, &'a [ConstExpr])> {
    let dimensions = packed_dimensions.get(name)?;
    let unpacked_count = dimensions.unpacked.len();
    let selected_unpacked_count = indices.len().min(unpacked_count);

    let mut offset = ConstExpr::Literal("0".to_string());
    let mut valid = None;
    for (index, value) in indices[..selected_unpacked_count].iter().enumerate() {
        // Constant and runtime invalid indices have the same semantics:
        // read the element type's default value and ignore writes (7.4.5).
        // Route both through the guard below instead of rejecting constants.
        let dimension = &dimensions.unpacked[index];
        let dimension_valid = dimension_contains(value, &dimension.left, &dimension.right);
        valid = Some(match valid {
            Some(previous) => ConstExpr::Binary {
                left: Box::new(previous),
                op: BinaryOp::LogicAnd,
                right: Box::new(dimension_valid),
            },
            None => dimension_valid,
        });
        let stride = remaining_unpacked_selection_width(dimensions, index + 1);
        let index = unpacked_index_offset(&dimensions.unpacked[index], value.clone());
        let term = if is_one(&stride) {
            index
        } else {
            ConstExpr::Binary {
                left: Box::new(index),
                op: BinaryOp::Mul,
                right: Box::new(stride),
            }
        };
        offset = add_expr(offset, term);
    }
    if let Some(valid) = valid {
        offset = ConstExpr::Mux {
            condition: Box::new(valid),
            then_expr: Box::new(offset),
            else_expr: Box::new(remaining_unpacked_selection_width(dimensions, 0)),
        };
    }
    Some((offset, &indices[selected_unpacked_count..]))
}

fn unpacked_select_range_metadata(
    tree: &AnalysisContext<'_>,
    name: &str,
    indices: &[ConstExpr],
    msb: &ConstExpr,
    lsb: &ConstExpr,
    packed_dimensions: &PackedDimensions,
) -> Option<(ConstExpr, bool)> {
    let functions = &tree.functions;
    let dimensions = packed_dimensions.get(name)?;
    let dimension = dimensions.unpacked.get(indices.len())?;
    if const_expr_is_out_of_range(
        &tree.functions,
        msb,
        &dimension.left,
        &dimension.right,
        &packed_dimensions.const_env,
    ) || const_expr_is_out_of_range(
        &tree.functions,
        lsb,
        &dimension.left,
        &dimension.right,
        &packed_dimensions.const_env,
    ) {
        return None;
    }
    let msb_offset = eval_ast_const_expr(
        functions,
        &unpacked_index_offset(dimension, msb.clone()),
        &packed_dimensions.const_env,
    )?;
    let lsb_offset = eval_ast_const_expr(
        functions,
        &unpacked_index_offset(dimension, lsb.clone()),
        &packed_dimensions.const_env,
    )?;
    let stride = remaining_unpacked_selection_width(dimensions, indices.len() + 1);
    Some((stride, msb_offset > lsb_offset))
}

fn remaining_unpacked_selection_width(
    dimensions: &VariableDimensions,
    selected_unpacked_count: usize,
) -> ConstExpr {
    multiply_widths(
        dimensions.unpacked[selected_unpacked_count..]
            .iter()
            .map(|d| &d.width)
            .chain(dimensions.packed.iter().map(|d| &d.width)),
    )
}

fn flatten_unpacked_select_range(
    functions: &const_functions::ConstantFunctions,
    name: &str,
    indices: &[ConstExpr],
    msb: ConstExpr,
    lsb: ConstExpr,
    dimensions: &VariableDimensions,
    packed_dimensions: &PackedDimensions,
) -> Option<(ConstExpr, ConstExpr)> {
    let dimension = dimensions.unpacked.get(indices.len())?;
    if const_expr_is_out_of_range(
        functions,
        &msb,
        &dimension.left,
        &dimension.right,
        &packed_dimensions.const_env,
    ) || const_expr_is_out_of_range(
        functions,
        &lsb,
        &dimension.left,
        &dimension.right,
        &packed_dimensions.const_env,
    ) {
        return None;
    }
    let (array_offset, packed_indices) = flatten_variable_select(name, indices, packed_dimensions)?;
    if !packed_indices.is_empty() {
        return None;
    }
    let msb_offset = unpacked_index_offset(dimension, msb);
    let lsb_offset = unpacked_index_offset(dimension, lsb);
    let stride = remaining_unpacked_selection_width(dimensions, indices.len() + 1);
    let scale = |offset: ConstExpr| {
        if is_one(&stride) {
            offset
        } else {
            ConstExpr::Binary {
                left: Box::new(offset),
                op: BinaryOp::Mul,
                right: Box::new(stride.clone()),
            }
        }
    };
    let stride_minus_one = ConstExpr::Binary {
        left: Box::new(stride.clone()),
        op: BinaryOp::Sub,
        right: Box::new(ConstExpr::Literal("1".to_string())),
    };
    let descending = ConstExpr::Binary {
        left: Box::new(msb_offset.clone()),
        op: BinaryOp::Ge,
        right: Box::new(lsb_offset.clone()),
    };
    let high = ConstExpr::Mux {
        condition: Box::new(descending.clone()),
        then_expr: Box::new(add_expr(
            scale(msb_offset.clone()),
            stride_minus_one.clone(),
        )),
        else_expr: Box::new(add_expr(scale(lsb_offset.clone()), stride_minus_one)),
    };
    let low = ConstExpr::Mux {
        condition: Box::new(descending),
        then_expr: Box::new(scale(lsb_offset)),
        else_expr: Box::new(scale(msb_offset)),
    };
    Some((
        add_expr(array_offset.clone(), high),
        add_expr(array_offset, low),
    ))
}

fn flatten_select_range(
    tree: &AnalysisContext<'_>,
    name: &str,
    indices: &[ConstExpr],
    mut msb: ConstExpr,
    mut lsb: ConstExpr,
    packed_dimensions: &PackedDimensions,
    clip_packed: bool,
) -> Option<(ConstExpr, ConstExpr)> {
    let functions = &tree.functions;
    let Some(dimensions) = packed_dimensions.get(name) else {
        return indices.is_empty().then_some((msb, lsb));
    };
    if indices.is_empty()
        && dimensions.unpacked.is_empty()
        && dimensions.packed.len() == 1
        && !dimensions.packed[0].normalize_single
    {
        return Some((msb, lsb));
    }
    if indices.len() < dimensions.unpacked.len() {
        return flatten_unpacked_select_range(
            &tree.functions,
            name,
            indices,
            msb,
            lsb,
            dimensions,
            packed_dimensions,
        );
    }
    // Out-of-bounds selections still need the offset guards and, for a
    // partially overlapping slice, the window of the enclosing element.
    if let Some((top, _, _)) =
        fixed_array_select(tree, name, indices, packed_dimensions, Some(&msb))
        && let Some((_, bottom, _)) =
            fixed_array_select(tree, name, indices, packed_dimensions, Some(&lsb))
    {
        return Some((
            ConstExpr::Literal(top.to_string()),
            ConstExpr::Literal(bottom.to_string()),
        ));
    }
    let (array_offset, packed_indices) = flatten_variable_select(name, indices, packed_dimensions)?;
    let dimension = dimensions.packed.get(packed_indices.len())?;
    if !clip_packed
        && (const_expr_is_out_of_range(
            functions,
            &msb,
            &dimension.left,
            &dimension.right,
            &packed_dimensions.const_env,
        ) || const_expr_is_out_of_range(
            functions,
            &lsb,
            &dimension.left,
            &dimension.right,
            &packed_dimensions.const_env,
        ))
    {
        return None;
    }
    msb = packed_index_offset(dimension, msb);
    lsb = packed_index_offset(dimension, lsb);

    let stride = packed_width(&dimensions.packed[packed_indices.len() + 1..]);
    if !is_one(&stride) {
        msb = add_expr(
            ConstExpr::Binary {
                left: Box::new(msb),
                op: BinaryOp::Mul,
                right: Box::new(stride.clone()),
            },
            ConstExpr::Binary {
                left: Box::new(stride.clone()),
                op: BinaryOp::Sub,
                right: Box::new(ConstExpr::Literal("1".to_string())),
            },
        );
        lsb = ConstExpr::Binary {
            left: Box::new(lsb),
            op: BinaryOp::Mul,
            right: Box::new(stride),
        };
    }

    let prefix_offset = if packed_indices.is_empty() {
        ConstExpr::Literal("0".to_string())
    } else {
        let (_, offset) = flatten_packed_select(tree, name, packed_indices, packed_dimensions)?;
        offset
    };
    let offset = add_expr(array_offset, prefix_offset);
    Some((add_expr(offset.clone(), msb), add_expr(offset, lsb)))
}

/// The two directions use the same operands at the same width. Avoid
/// duplicating a nested run-time index when the declaration itself fixes
/// the order. A parameter default can still change at specialization.
fn dimension_order(left: &ConstExpr, right: &ConstExpr) -> Option<bool> {
    Some(literal_bound(left)? >= literal_bound(right)?)
}

fn dimension_contains(index: &ConstExpr, left: &ConstExpr, right: &ConstExpr) -> ConstExpr {
    let binary = |l, op, r| ConstExpr::Binary {
        left: Box::new(l),
        op,
        right: Box::new(r),
    };
    let between = |low: &ConstExpr, high: &ConstExpr| {
        binary(
            binary(index.clone(), BinaryOp::Ge, low.clone()),
            BinaryOp::LogicAnd,
            binary(index.clone(), BinaryOp::Le, high.clone()),
        )
    };
    match dimension_order(left, right) {
        Some(true) => between(right, left),
        Some(false) => between(left, right),
        None => ConstExpr::Mux {
            condition: Box::new(binary(left.clone(), BinaryOp::Ge, right.clone())),
            then_expr: Box::new(between(right, left)),
            else_expr: Box::new(between(left, right)),
        },
    }
}

fn flatten_packed_select(
    tree: &AnalysisContext<'_>,
    name: &str,
    indices: &[ConstExpr],
    packed_dimensions: &PackedDimensions,
) -> Option<(ConstExpr, ConstExpr)> {
    let functions = &tree.functions;
    let variable_dimensions = packed_dimensions.get(name)?;
    let dimensions = &variable_dimensions.packed;
    if dimensions.is_empty() {
        if variable_dimensions.unpacked.is_empty() || indices.len() != 1 {
            return None;
        }
        let zero = ConstExpr::Literal("0".to_string());
        if eval_ast_const_expr(functions, &indices[0], &packed_dimensions.const_env) != Some(0) {
            return None;
        }
        return Some((zero.clone(), zero));
    }
    if indices.is_empty()
        || indices.len() > dimensions.len()
        || (variable_dimensions.unpacked.is_empty()
            && dimensions.len() == 1
            && !dimensions[0].normalize_single)
    {
        return None;
    }

    let env = &packed_dimensions.const_env;
    let mut in_range = None;
    let mut offset = ConstExpr::Literal("0".into());
    for (idx, index) in indices.iter().enumerate() {
        let dimension = &dimensions[idx];
        if let Some(value) = eval_ast_const_expr(functions, index, env) {
            if index_outside(functions, value, &dimension.left, &dimension.right, env) {
                if variable_dimensions.unpacked.is_empty()
                    && dimensions.len() == 1
                    && dimensions[0].normalize_single
                {
                    let total_width = remaining_unpacked_selection_width(variable_dimensions, 0);
                    return Some((total_width.clone(), total_width));
                }
                return None;
            }
        } else {
            if variable_dimensions.unpacked.is_empty()
                && dimensions.len() == 1
                && env.contains_key(&parameter_marker(name))
            {
                // No adjacent element can be reached. The final select
                // handles invalid offsets, including negative bounds.
                let offset = packed_index_offset(dimension, index.clone());
                return Some((offset.clone(), offset));
            }
            let test = dimension_contains(index, &dimension.left, &dimension.right);
            in_range = Some(match in_range {
                None => test,
                Some(previous) => ConstExpr::Binary {
                    left: Box::new(previous),
                    op: BinaryOp::LogicAnd,
                    right: Box::new(test),
                },
            });
        }
        let stride = packed_width(&dimensions[idx + 1..]);
        let index = packed_index_offset(dimension, index.clone());
        let term = if is_one(&stride) {
            index
        } else {
            ConstExpr::Binary {
                left: Box::new(index),
                op: BinaryOp::Mul,
                right: Box::new(stride),
            }
        };
        offset = add_expr(offset, term);
    }

    // A runtime index past its own dimension can still flatten to a position
    // in another element. Move the whole selection above the variable
    // instead, past every unpacked element the selection may be added to,
    // where a read gives X and a write is ignored (IEEE 1800-2023 11.5.1).
    if let Some(in_range) = in_range {
        let total_width = remaining_unpacked_selection_width(variable_dimensions, 0);
        offset = ConstExpr::Mux {
            condition: Box::new(in_range),
            then_expr: Box::new(offset),
            else_expr: Box::new(total_width),
        };
    }

    let remaining_width = packed_width(&dimensions[indices.len()..]);
    if is_one(&remaining_width) {
        return Some((offset.clone(), offset));
    }
    let msb = ConstExpr::Binary {
        left: Box::new(offset.clone()),
        op: BinaryOp::Add,
        right: Box::new(ConstExpr::Binary {
            left: Box::new(remaining_width),
            op: BinaryOp::Sub,
            right: Box::new(ConstExpr::Literal("1".to_string())),
        }),
    };
    Some((msb, offset))
}

/// Convert a single-dimension packed `LValue::Select` in declared coordinates
/// (used by `LValue::Object` writes through a typed temporary) to 0-based
/// physical bit coordinates for direct reads of the loaded object payload
/// (e.g. compound assignments like `c.p[8:5] += 1`).
pub(super) fn normalize_single_object_select(
    tree: &AnalysisContext<'_>,
    select: &LValue,
    dimensions: &PackedDimensions,
) -> Option<LValue> {
    let LValue::Select {
        name,
        msb,
        lsb,
        signed,
        array_slice_width: None,
        array_slice_reversed: false,
        window: None,
        is_2state,
    } = select
    else {
        return None;
    };
    let shape = dimensions.get(name)?;
    if !shape.unpacked.is_empty() || shape.packed.len() != 1 || shape.packed[0].normalize_single {
        return None;
    }
    let dimension = &shape.packed[0];
    let env = &dimensions.const_env;
    if eval_ast_const_expr(&tree.functions, &dimension.right, env) == Some(0)
        && eval_ast_const_expr(&tree.functions, &dimension.left, env).is_some_and(|left| left >= 0)
    {
        return None;
    }
    let (msb, lsb) = if msb == lsb {
        if let Some(value) = eval_ast_const_expr(&tree.functions, msb, env) {
            if index_outside(
                &tree.functions,
                value,
                &dimension.left,
                &dimension.right,
                env,
            ) {
                let total_width = remaining_unpacked_selection_width(shape, 0);
                (total_width.clone(), total_width)
            } else {
                let bit = packed_index_offset(dimension, msb.clone());
                (bit.clone(), bit)
            }
        } else {
            let bit = ConstExpr::Mux {
                condition: Box::new(dimension_contains(msb, &dimension.left, &dimension.right)),
                then_expr: Box::new(packed_index_offset(dimension, msb.clone())),
                else_expr: Box::new(remaining_unpacked_selection_width(shape, 0)),
            };
            (bit.clone(), bit)
        }
    } else {
        (
            packed_index_offset(dimension, msb.clone()),
            packed_index_offset(dimension, lsb.clone()),
        )
    };
    Some(LValue::Select {
        name: name.clone(),
        msb,
        lsb,
        signed: *signed,
        array_slice_width: None,
        array_slice_reversed: false,
        window: None,
        is_2state: *is_2state,
    })
}

pub(super) fn packed_index_offset(dimension: &PackedDimension, index: ConstExpr) -> ConstExpr {
    // Packed bits are numbered from the right bound.
    index_offset(&dimension.left, &dimension.right, index, true)
}

fn unpacked_index_offset(dimension: &UnpackedDimension, index: ConstExpr) -> ConstExpr {
    // Unpacked elements are stored from the left bound.
    index_offset(&dimension.left, &dimension.right, index, false)
}

fn index_offset(left: &ConstExpr, right: &ConstExpr, index: ConstExpr, packed: bool) -> ConstExpr {
    let origin = if packed { right } else { left };
    let offset = |i, descending| {
        if packed == descending {
            const_sub(i, origin.clone())
        } else {
            const_sub(origin.clone(), i)
        }
    };
    if let Some(descending) = dimension_order(left, right) {
        return offset(index, descending);
    }
    ConstExpr::Mux {
        condition: Box::new(ConstExpr::Binary {
            left: Box::new(left.clone()),
            op: BinaryOp::Ge,
            right: Box::new(right.clone()),
        }),
        then_expr: Box::new(offset(index.clone(), true)),
        else_expr: Box::new(offset(index, false)),
    }
}

pub(in crate::ast) fn const_index_has_unknown_value(
    index: &ConstExpr,
    dimensions: &PackedDimensions,
) -> bool {
    // Evaluate the index's mask rather than looking for X/Z syntax: bitwise
    // operations and case equality can make such an expression fully known.
    typecheck::eval_const_integral_literal_with_lookup(index, &*dimensions.const_env, &|name| {
        parameter_type_from_const_env(&dimensions.const_env, name).map(|ty| (ty.width, ty.signed))
    })
    .is_some_and(|value| value.mask != Default::default())
}

fn const_expr_is_out_of_range(
    functions: &const_functions::ConstantFunctions,
    index: &ConstExpr,
    left: &ConstExpr,
    right: &ConstExpr,
    const_env: &ConstEnv,
) -> bool {
    eval_ast_const_expr(functions, index, const_env)
        .is_some_and(|index| index_outside(functions, index, left, right, const_env))
}

fn index_outside(
    functions: &const_functions::ConstantFunctions,
    index: i128,
    left: &ConstExpr,
    right: &ConstExpr,
    const_env: &ConstEnv,
) -> bool {
    let (Some(left), Some(right)) = (
        eval_ast_const_expr(functions, left, const_env),
        eval_ast_const_expr(functions, right, const_env),
    ) else {
        return false;
    };
    index < left.min(right) || index > left.max(right)
}

fn packed_width(dimensions: &[PackedDimension]) -> ConstExpr {
    multiply_widths(dimensions.iter().map(|d| &d.width))
}

pub(super) fn product_expr(parts: &[ConstExpr]) -> ConstExpr {
    multiply_widths(parts.iter())
}

// Preserve the left-associated expression and clone only the factors
// that will actually be owned by the stride.
fn multiply_widths<'a>(parts: impl Iterator<Item = &'a ConstExpr>) -> ConstExpr {
    parts
        .cloned()
        .reduce(|left, right| ConstExpr::Binary {
            left: Box::new(left),
            op: BinaryOp::Mul,
            right: Box::new(right),
        })
        .unwrap_or_else(|| ConstExpr::Literal("1".to_string()))
}

pub(super) fn add_expr(left: ConstExpr, right: ConstExpr) -> ConstExpr {
    if is_zero(&left) {
        right
    } else if is_zero(&right) {
        left
    } else {
        ConstExpr::Binary {
            left: Box::new(left),
            op: BinaryOp::Add,
            right: Box::new(right),
        }
    }
}

fn is_zero(expr: &ConstExpr) -> bool {
    matches!(expr, ConstExpr::Literal(value) if value == "0")
}

fn is_one(expr: &ConstExpr) -> bool {
    matches!(expr, ConstExpr::Literal(value) if value == "1")
}

// IEEE 1800-2023 11.5.1: +:/-: specify an index direction, while the
// declaration determines which endpoint is more significant. Reuse ordinary
// range flattening after recovering those endpoints.

/// Shared indexed endpoint arithmetic in declared coordinates.
pub(super) fn indexed_select_bounds_values(
    tree: &AnalysisContext<'_>,
    base: ConstExpr,
    plus: bool,
    width: i128,
    selection: (Option<&str>, usize),
    dimensions: &PackedDimensions,
) -> Converted<(ConstExpr, ConstExpr)> {
    let functions = &tree.functions;
    if width <= 0 {
        return Err(unsupported(format!("indexed part-select width {width}")));
    }
    let (name, index_count) = selection;
    let ascending = name
        .and_then(|name| dimensions.get(name))
        .and_then(|dims| {
            let (left, right) = if let Some(dim) = dims.unpacked.get(index_count) {
                (&dim.left, &dim.right)
            } else {
                let dim = dims
                    .packed
                    .get(index_count.checked_sub(dims.unpacked.len())?)?;
                (&dim.left, &dim.right)
            };
            Some(
                eval_ast_const_expr(functions, left, &dimensions.const_env)?
                    < eval_ast_const_expr(functions, right, &dimensions.const_env)?,
            )
        })
        .unwrap_or(false);
    // The base is self-determined; endpoint arithmetic must not inherit its
    // unsigned type or truncate a carry across the base expression's width.
    let Some(base_value) = eval_ast_const_expr(functions, &base, &dimensions.const_env) else {
        // A procedural loop index is not constant while its body is bound.
        // Keep the endpoints in declared coordinates so normal range flattening
        // retains preceding unpacked and packed indices. Lowering can then unroll
        // the loop before requiring a constant selection inside the selected word.
        let selected_word = name.is_some_and(|name| {
            if let Some(shape) = dimensions.get(name) {
                index_count >= shape.unpacked.len()
                    && index_count + 1 == shape.unpacked.len() + shape.packed.len()
            } else {
                index_count == 0
                    && dimensions::parameter_type_from_const_env(&dimensions.const_env, name)
                        .is_some_and(|ty| ty.width > 1)
            }
        });
        let ty = self_determined_type(tree, &base, dimensions).filter(|ty| ty.0 <= 32);
        let Some(ty) = ty.filter(|_| selected_word) else {
            return Err(unsupported("indexed part-select start"));
        };
        let base = ConstExpr::Resize {
            expr: Box::new(self_determined_index(tree, base, dimensions)),
            width: 64,
            signed: ty.1,
        };
        // Zero-extend unsigned indices before using signed endpoint arithmetic.
        let base = ConstExpr::Resize {
            expr: Box::new(base),
            width: 64,
            signed: true,
        };
        let other = ConstExpr::Binary {
            left: Box::new(base.clone()),
            op: if plus { BinaryOp::Add } else { BinaryOp::Sub },
            right: Box::new(ConstExpr::Literal(format!("64'sd{}", width - 1))),
        };
        return Ok(if plus == ascending {
            (base, other)
        } else {
            (other, base)
        });
    };
    let (left, right) = indexed_bounds(base_value, width, plus, ascending)
        .ok_or_else(|| unsupported("indexed part-select bounds"))?;
    Ok((const_expr_from_i128(left), const_expr_from_i128(right)))
}

/// An indexed selection has the direction of its array. The operator
/// determines which endpoint the base identifies (7.4.5, 11.5.1).
pub(super) fn indexed_bounds(
    base: i128,
    width: i128,
    plus: bool,
    ascending: bool,
) -> Option<(i128, i128)> {
    let offset = width.checked_sub(1).filter(|&offset| offset >= 0)?;
    let other = if plus {
        base.checked_add(offset)?
    } else {
        base.checked_sub(offset)?
    };
    Some(if plus == ascending {
        (base, other)
    } else {
        (other, base)
    })
}

// Use the complete typed expression path: the lightweight constant-expression
// parser can discard selections, and cannot resolve typedef casts.

/// Bound expressions keep both mux arms until typed folding establishes width.
pub(super) fn indexed_expression_value(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expression: Expr,
    dimensions: &PackedDimensions,
) -> Option<ConstExpr> {
    let expression = substitute_indexed_parameter_values(tree, session, expression, dimensions);
    let folded =
        fold_const_integral_expr_preserving_mask(tree, session, expression, &dimensions.const_env);
    expr_to_const(session, folded)
}

/// The constant operand of an assignment-like context, such as a cast, with
/// only its self-determined operands folded: the context sizes the others
/// (IEEE 1800-2023 6.24.1, 11.6.1).
pub(super) fn indexed_context_operand(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expression: Expr,
    dimensions: &PackedDimensions,
) -> Option<ConstExpr> {
    let expression = substitute_indexed_parameter_values(tree, session, expression, dimensions);
    let const_env = &dimensions.const_env;
    constant_folding::constant_with_folded_selections_with_lookup(
        tree,
        session,
        &expression,
        const_env,
        &|name| parameter_type_from_const_env(const_env, name).map(|ty| (ty.width, ty.signed)),
    )
    .or_else(|| {
        let folded = fold_const_integral_expr_preserving_mask(tree, session, expression, const_env);
        expr_to_const(session, folded)
    })
}

fn substitute_indexed_parameter_values(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expression: Expr,
    dimensions: &PackedDimensions,
) -> Expr {
    // Unpacked parameter values use the declared array layout, while selections
    // have already been translated to bit offsets in that layout.
    let mut expression = substitute_expr_idents(expression, &dimensions.array_parameter_values);
    // Known values come from the current environment, which may include a
    // generate index shadowing a parameter. Supply expressions only for values
    // absent from that numeric environment, including X/Z parameters.
    fn needs_literal(expr: &mut Expr, dims: &PackedDimensions) -> bool {
        let visible = |name: &str| {
            !dims.const_env.contains_key(name) && dims.parameter_values.contains_key(name)
        };
        match expr {
            Expr::Ident(name) => return visible(name),
            Expr::Literal(_) => return false,
            Expr::Select { msb, lsb, .. } if msb.reads_any(&visible) || lsb.reads_any(&visible) => {
                return true;
            }
            Expr::RepeatConcat { count, .. } if count.reads_any(&visible) => return true,
            _ => {}
        }
        let mut needed = false;
        expr.for_each_operand_mut(|operand| needed = needed || needs_literal(operand, dims));
        needed
    }

    // Numeric operands and generate indices need no literal table.
    // Check the normalized operand first, including bounds and repeat counts,
    // before copying wide literals out of the surrounding scope.
    if dimensions.parameter_values.is_empty() || !needs_literal(&mut expression, dimensions) {
        return substitute_expr_constants_with_parameter_literals(
            tree,
            session,
            expression,
            &dimensions.const_env,
            &HashMap::default(),
        );
    }
    let values: HashMap<String, Expr> = dimensions
        .parameter_values
        .iter()
        .filter(|(name, _)| !dimensions.const_env.contains_key(*name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    // A value may name another parameter wider than 128 bits, such as a
    // default `Seed = SeedDefault` of a package (6.20.2): substitute until
    // no name is left. A chain of distinct parameters takes at most one step
    // for each of them; one that takes more repeats a parameter, which no
    // valid design does (6.20.2), and stops there.
    for _ in 0..=values.len() {
        let next = substitute_expr_constants_with_parameter_literals(
            tree,
            session,
            expression.clone(),
            &dimensions.const_env,
            &values,
        );
        if next == expression {
            break;
        }
        expression = next;
    }
    expression
}

// Parameter arithmetic receives the assignment width after self-determined
// selection operands have been folded, rather than the index expression context.
pub(super) fn selected_parameter_initializer(
    native: celox_sv_syntax::ExprId,
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    assignment_width: Option<usize>,
) -> Converted<ConstExpr> {
    let mut dimensions = dimensions.clone();
    dimensions.constant_indexed_base = true;
    constant_binding::indexed_expression(
        native,
        syntax_tree.declarations(),
        syntax_tree,
        session,
        &dimensions,
    )
    .and_then(|expression| {
        fold_parameter_selection(
            syntax_tree,
            session,
            expression,
            &dimensions,
            assignment_width,
        )
    })
    .or_else(|error| {
        // The value binder reads an element of an array parameter, `Cap[k]`,
        // as a select of the array, which the constant binder folds to the
        // element (11.2.1).
        let Ok(Some(constant)) = constant_binding::bind_in(
            native,
            syntax_tree.declarations(),
            syntax_tree,
            session,
            &dimensions,
        ) else {
            return Err(error);
        };
        fold_parameter_selection(
            syntax_tree,
            session,
            const_expr_to_expr(constant),
            &dimensions,
            assignment_width,
        )
        .map_err(|_| error)
    })
}

fn fold_parameter_selection(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expression: Expr,
    dimensions: &PackedDimensions,
    assignment_width: Option<usize>,
) -> Converted<ConstExpr> {
    let expression = substitute_indexed_parameter_values(tree, session, expression, dimensions);
    if let Expr::Literal(text) = &expression
        && text.contains(['.', 'e', 'E'])
        && text.parse::<f64>().is_ok()
    {
        return Ok(ConstExpr::Literal(text.clone()));
    }

    // An array or struct initializer may select just one element of a
    // large package. Use the same type markers for folding and sizing
    // without constructing two maps of every visible declaration.
    let env: &ConstEnv = &dimensions.const_env;
    let integral_type =
        |name: &str| parameter_type_from_const_env(env, name).map(|ty| (ty.width, ty.signed));
    let not_constant = || unsupported("parameter initializer that is not constant");
    let constant = constant_folding::constant_with_folded_selections_with_lookup(
        tree,
        session,
        &expression,
        env,
        &integral_type,
    )
    .ok_or_else(not_constant)?;
    let expression_type =
        parameters::infer_const_expr_type_with_functions(&tree.functions, &constant, env)
            .ok_or_else(not_constant)?;
    let literal = typecheck::eval_case_operand_in_env(
        &constant,
        env,
        &integral_type,
        assignment_width.unwrap_or(0).max(expression_type.width),
        expression_type.signed,
    )
    .ok_or_else(not_constant)?;
    Ok(ConstExpr::Literal(
        typecheck::format_integral_literal_binary(&literal),
    ))
}

fn unknown_indexed_range_literal(
    functions: &const_functions::ConstantFunctions,
    width: i128,
    stride: &ConstExpr,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    let width = eval_ast_const_expr(functions, stride, &dimensions.const_env)
        .and_then(|stride| width.checked_mul(stride))
        .and_then(|width| usize::try_from(width).ok())
        .filter(|width| *width > 0 && *width <= constant_folding::MAX_CONSTANT_VALUE_BITS)
        .ok_or_else(|| unsupported("constant indexed part-select materialization width"))?;
    // IEEE 1800-2023 11.5.1: an X/Z part-select base reads as X,
    // including for two-state sources. Part-select results are unsigned.
    Ok(Expr::Literal(format!("{width}'bx")))
}

/// Explicit remaining typed-primary kernel. Native operator/control binding
/// must call this only for its declared leaf classes, never as an error retry.
pub(super) fn indexed_parameter_indices(
    tree: &AnalysisContext<'_>,
    table: &semantic_types::TyTable,
    name: String,
    indices: Vec<ConstExpr>,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    let functions = &tree.functions;
    if !indices.is_empty()
        && let Some(variable) = dimensions.get(&name)
        && variable.unpacked.is_empty()
        && indices.len() <= variable.packed.len()
    {
        if indices.iter().zip(&variable.packed).any(|(index, range)| {
            const_expr_is_out_of_range(
                &tree.functions,
                index,
                &range.left,
                &range.right,
                &dimensions.const_env,
            ) || const_index_has_unknown_value(index, dimensions)
        }) {
            let width = packed_width(&variable.packed[indices.len()..]);
            let width = eval_ast_const_expr(functions, &width, &dimensions.const_env)
                .and_then(|width| usize::try_from(width).ok())
                .ok_or_else(|| unsupported("constant parameter element width"))?;
            let signing = if selects_signed_element(&name, indices.len(), dimensions) {
                "s"
            } else {
                ""
            };
            let digit = if variable.is_2state { "0" } else { "x" };
            return Ok(Expr::Literal(format!(
                "{width}'{signing}b{}",
                digit.repeat(width)
            )));
        }
    }
    let indices_were_empty = indices.is_empty();
    let mut selected = lvalue_from_indices(
        tree,
        name.clone(),
        indices
            .into_iter()
            .map(|index| self_determined_index(tree, index, dimensions))
            .collect(),
        dimensions,
    )?;
    if matches!(selected, LValue::Ident(_)) && !indices_were_empty {
        return Err(unsupported(format!("constant select of `{name}`")));
    }
    // An invalid bit or element index reads the default value of its
    // element type, also when the index is known only at run time (11.5.1).
    if let LValue::Select { is_2state, .. } = &mut selected
        && dimensions
            .get(&name)
            .is_some_and(|variable| variable.unpacked.is_empty() && variable.is_2state)
    {
        *is_2state = true;
    }
    Ok(expr_from_lvalue(tree, table, &selected, dimensions))
}

/// Already-bound range coordinates; syntax/source ownership remains outside
/// declared-dimension clipping, stride and unknown-base value semantics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ParameterRange {
    Bounds(ConstExpr, ConstExpr),
    Indexed {
        base: ConstExpr,
        width: ConstExpr,
        plus: bool,
    },
}
fn parameter_range_bounds(
    tree: &AnalysisContext<'_>,
    range: ParameterRange,
    selection: (Option<&str>, usize),
    dimensions: &PackedDimensions,
) -> Converted<(ConstExpr, ConstExpr)> {
    let functions = &tree.functions;
    match range {
        ParameterRange::Bounds(left, right) => Ok((left, right)),
        ParameterRange::Indexed { base, width, plus } => {
            if let (Some(name), index_count) = selection {
                return indexed_range_values(
                    tree,
                    name,
                    base,
                    width,
                    plus,
                    index_count,
                    dimensions,
                )
                .map(|(bounds, _)| bounds);
            }
            let width = eval_ast_const_expr(functions, &width, &dimensions.const_env)
                .ok_or_else(|| unsupported("indexed part-select width that is not constant"))?;
            indexed_select_bounds_values(tree, base, plus, width, selection, dimensions)
        }
    }
}
pub(super) fn indexed_parameter_range(
    tree: &AnalysisContext<'_>,
    table: &semantic_types::TyTable,
    name: String,
    indices: Vec<ConstExpr>,
    range: ParameterRange,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    let functions = &tree.functions;
    let index_count = indices.len();
    if let Some(variable) = dimensions.get(&name)
        && variable.unpacked.is_empty()
        && !variable.packed.is_empty()
    {
        let dimension = variable.packed.get(index_count).ok_or_else(|| {
            unsupported(format!("part-select of `{name}` with invalid packed rank"))
        })?;
        // Clip to the selected element before its final range, without cloning
        // or altering original syntax to manufacture an element view.
        let element = indexed_parameter_indices(tree, table, name.clone(), indices, dimensions)?;
        let stride = packed_width(&variable.packed[index_count + 1..]);
        if let ParameterRange::Indexed { base, width, .. } = &range
            && const_index_has_unknown_value(base, dimensions)
        {
            let width = eval_ast_const_expr(functions, width, &dimensions.const_env)
                .ok_or_else(|| unsupported("indexed part-select width that is not constant"))?;
            if width <= 0 {
                return Err(unsupported(format!("indexed part-select width {width}")));
            }
            return unknown_indexed_range_literal(&tree.functions, width, &stride, dimensions);
        }
        let (msb, lsb) =
            parameter_range_bounds(tree, range, (Some(&name), index_count), dimensions)?;
        let mut msb = packed_index_offset(dimension, msb);
        let mut lsb = packed_index_offset(dimension, lsb);
        if !is_one(&stride) {
            msb = add_expr(
                ConstExpr::Binary {
                    left: Box::new(msb),
                    op: BinaryOp::Mul,
                    right: Box::new(stride.clone()),
                },
                ConstExpr::Binary {
                    left: Box::new(stride.clone()),
                    op: BinaryOp::Sub,
                    right: Box::new(ConstExpr::Literal("1".into())),
                },
            );
            lsb = ConstExpr::Binary {
                left: Box::new(lsb),
                op: BinaryOp::Mul,
                right: Box::new(stride),
            };
        }
        return Ok(Expr::Select {
            expr: Box::new(element),
            msb,
            lsb,
            signed: false,
        });
    }
    let (msb, lsb) = parameter_range_bounds(tree, range, (Some(&name), index_count), dimensions)?;
    let selected = lvalue_from_range(tree, name, indices, msb, lsb, false, dimensions)?;
    Ok(expr_from_lvalue(tree, table, &selected, dimensions))
}

pub(super) enum AggregateSelection {
    Index(ConstExpr),
    Range(ParameterRange),
}
/// Select a self-determined concatenated value in descending bit coordinates.
/// Syntax adapters supply values; unknown indexed bases retain four-state X.
pub(super) fn aggregate_selection_value(
    tree: &AnalysisContext<'_>,
    expression: Expr,
    selection: AggregateSelection,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    let functions = &tree.functions;
    let (msb, lsb) = match selection {
        AggregateSelection::Index(bit) => (bit.clone(), bit),
        AggregateSelection::Range(range) => {
            if let ParameterRange::Indexed { base, width, .. } = &range
                && const_index_has_unknown_value(base, dimensions)
            {
                let width = eval_ast_const_expr(functions, width, &dimensions.const_env)
                    .ok_or_else(|| unsupported("indexed part-select width that is not constant"))?;
                if width <= 0 {
                    return Err(unsupported(format!("indexed part-select width {width}")));
                }
                return unknown_indexed_range_literal(
                    &tree.functions,
                    width,
                    &ConstExpr::Literal("1".into()),
                    dimensions,
                );
            }
            parameter_range_bounds(tree, range, (None, 0), dimensions)?
        }
    };
    Ok(Expr::Select {
        expr: Box::new(expression),
        msb,
        lsb,
        signed: false,
    })
}

fn self_determined_type(
    tree: &AnalysisContext<'_>,
    expr: &ConstExpr,
    dimensions: &PackedDimensions,
) -> Option<(usize, bool)> {
    let functions = &tree.functions;
    let const_env = &dimensions.const_env;
    match expr {
        ConstExpr::Literal(value) => {
            let literal = typecheck::parse_integral_literal(value)?;
            Some((literal.width, literal.signed))
        }
        ConstExpr::Ident(name) => {
            let Some(variable) = dimensions.get(name) else {
                return dimensions::parameter_type_from_const_env(const_env, name)
                    .map(|ty| (ty.width, ty.signed))
                    .or_else(|| const_env.contains_key(name).then_some((32, true)));
            };
            if !variable.unpacked.is_empty() {
                return None;
            }
            let mut width = 1usize;
            for dimension in &variable.packed {
                let size =
                    usize::try_from(eval_ast_const_expr(functions, &dimension.width, const_env)?)
                        .ok()?;
                width = width.checked_mul(size)?;
            }
            Some((width, variable.signed))
        }
        ConstExpr::SelectRange {
            msb, lsb, signed, ..
        } => Some((typecheck::select_range_width(msb, lsb, const_env)?, *signed)),
        ConstExpr::Resize { width, signed, .. } => Some((*width, *signed)),
        ConstExpr::Select { .. } => Some((1, false)),
        ConstExpr::Function { .. } => None,
        ConstExpr::Unary { op, expr } => match op {
            UnaryOp::Plus | UnaryOp::Minus | UnaryOp::BitNot | UnaryOp::ToTwoState => {
                self_determined_type(tree, expr, dimensions)
            }
            UnaryOp::LogicNot | UnaryOp::RedAnd | UnaryOp::RedOr | UnaryOp::RedXor => {
                Some((1, false))
            }
        },
        ConstExpr::Binary { left, op, right } => match op {
            BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Mod
            | BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor => {
                let (left_width, left_signed) = self_determined_type(tree, left, dimensions)?;
                let (right_width, right_signed) = self_determined_type(tree, right, dimensions)?;
                Some((left_width.max(right_width), left_signed && right_signed))
            }
            BinaryOp::Pow | BinaryOp::Shl | BinaryOp::Shr | BinaryOp::Sar => {
                self_determined_type(tree, left, dimensions)
            }
            _ => Some((1, false)),
        },
        ConstExpr::Mux {
            then_expr,
            else_expr,
            ..
        } => {
            let (then_width, then_signed) = self_determined_type(tree, then_expr, dimensions)?;
            let (else_width, else_signed) = self_determined_type(tree, else_expr, dimensions)?;
            Some((then_width.max(else_width), then_signed && else_signed))
        }
    }
}

/// A select index as the value it has in its self-determined context
/// (IEEE 1800-2023 11.5.1): the flattening adds it to offsets at the width of
/// unsized literals, where `j + 2'd1` would not wrap.
pub(super) fn self_determined_index(
    tree: &AnalysisContext<'_>,
    index: ConstExpr,
    dimensions: &PackedDimensions,
) -> ConstExpr {
    if matches!(
        index,
        ConstExpr::Literal(_) | ConstExpr::Ident(_) | ConstExpr::Select { .. }
    ) {
        return index;
    }
    let Some((width, signed)) = self_determined_type(tree, &index, dimensions) else {
        return index;
    };
    if width == 0 || width >= 32 {
        return index;
    }
    let literal = |value: i128| ConstExpr::Literal(value.to_string());
    let binary = |left: ConstExpr, op, right: ConstExpr| ConstExpr::Binary {
        left: Box::new(left),
        op,
        right: Box::new(right),
    };
    if !signed {
        return binary(index, BinaryOp::BitAnd, literal((1 << width) - 1));
    }
    // A signed index is computed with its operands sign-extended to the
    // offsets' width, which leaves its low bits as they are except under a
    // logical right shift: shift in zeros from the operand's own width.
    let index = zero_extend_logical_shifts(tree, index, dimensions);
    let masked = binary(index, BinaryOp::BitAnd, literal((1 << width) - 1));
    // Sign-extend from the top bit: (x ^ s) - s.
    let sign = literal(1 << (width - 1));
    binary(
        binary(masked, BinaryOp::BitXor, sign.clone()),
        BinaryOp::Sub,
        sign,
    )
}

/// `expr` with the left operand of each logical right shift reduced to its own
/// width, so that a wider signed context does not shift its sign bits in.
fn zero_extend_logical_shifts(
    tree: &AnalysisContext<'_>,
    expr: ConstExpr,
    dimensions: &PackedDimensions,
) -> ConstExpr {
    let go = |expr: Box<ConstExpr>| Box::new(zero_extend_logical_shifts(tree, *expr, dimensions));
    match expr {
        ConstExpr::Binary {
            left,
            op: BinaryOp::Shr,
            right,
        } => {
            let left = zero_extend_logical_shifts(tree, *left, dimensions);
            let left = match self_determined_type(tree, &left, dimensions) {
                Some((width, true)) if width < 32 => ConstExpr::Binary {
                    left: Box::new(left),
                    op: BinaryOp::BitAnd,
                    right: Box::new(ConstExpr::Literal(((1i128 << width) - 1).to_string())),
                },
                _ => left,
            };
            ConstExpr::Binary {
                left: Box::new(left),
                op: BinaryOp::Shr,
                right,
            }
        }
        ConstExpr::Binary { left, op, right } => ConstExpr::Binary {
            left: go(left),
            op,
            right: go(right),
        },
        ConstExpr::Resize {
            expr,
            width,
            signed,
        } => ConstExpr::Resize {
            expr: go(expr),
            width,
            signed,
        },
        ConstExpr::Unary { op, expr } => ConstExpr::Unary { op, expr: go(expr) },
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => ConstExpr::Mux {
            condition,
            then_expr: go(then_expr),
            else_expr: go(else_expr),
        },
        expr => expr,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dynamic_indices_only_build_the_reachable_direction_of_literal_ranges() {
        let ident = || ConstExpr::Ident("i".into());
        let lit = |n: i32| ConstExpr::Literal(n.to_string());
        let functions = const_functions::ConstantFunctions::default();
        let mut env = ConstEnv::default();
        for (a, b) in [(7, 2), (1, 6), (3, 3)] {
            let packed = PackedDimension {
                left: lit(a),
                right: lit(b),
                width: lit(i32::abs(a - b) + 1),
                normalize_single: true,
            };
            let unpacked = UnpackedDimension {
                left: lit(a),
                right: lit(b),
                width: packed.width.clone(),
            };
            let bit = packed_index_offset(&packed, ident());
            let elem = unpacked_index_offset(&unpacked, ident());
            let test = dimension_contains(&ident(), &packed.left, &packed.right);
            for expr in [&bit, &elem, &test] {
                assert!(matches!(expr, ConstExpr::Binary { .. }), "{expr:?}");
            }
            for i in 0..=9 {
                env.insert("i".into(), i128::from(i));
                let eval = |e| eval_ast_const_expr(&functions, e, &env).unwrap();
                assert_eq!(eval(&bit), i128::from(if a >= b { i - b } else { b - i }));
                assert_eq!(eval(&elem), i128::from(if a >= b { a - i } else { i - a }));
                assert_eq!(eval(&test), i128::from((a.min(b)..=a.max(b)).contains(&i)));
            }
        }
        // Unsettled declarations must still specialize in either direction.
        let symbolic = PackedDimension {
            left: ConstExpr::Ident("N".into()),
            right: lit(2),
            width: lit(4),
            normalize_single: true,
        };
        let offset = packed_index_offset(&symbolic, ident());
        let test = dimension_contains(&ident(), &symbolic.left, &symbolic.right);
        env.insert("i".into(), 3);
        for (n, delta, inside) in [(5, 1, 1), (0, -1, 0)] {
            env.insert("N".into(), n);
            assert_eq!(eval_ast_const_expr(&functions, &offset, &env), Some(delta));
            assert_eq!(eval_ast_const_expr(&functions, &test, &env), Some(inside));
        }
    }

    #[test]
    fn mixed_selects_borrow_the_packed_suffix_and_preserve_stride_order() {
        let literal = |s: &str| ConstExpr::Literal(s.into());
        let mut ty = Type::new(TypeKind::Logic);
        ty.unpacked_ranges
            .push(UnpackedRange::new(literal("1"), literal("0")));
        ty.unpacked_ranges
            .push(UnpackedRange::new(literal("0"), literal("2")));
        ty.packed_ranges
            .push(PackedRange::new(literal("3"), literal("0")));
        ty.packed_ranges
            .push(PackedRange::new(literal("4"), literal("0")));
        let mut dims = PackedDimensions::default();
        dims.insert("bus".into(), procedural::dimensions_from_type(&ty));
        let variable = dims.get("bus").unwrap();
        let functions = Default::default();
        let eval =
            |expr: &ConstExpr| eval_ast_const_expr(&functions, expr, &dims.const_env).unwrap();
        for (position, want) in [120, 60, 20].into_iter().enumerate() {
            let width = remaining_unpacked_selection_width(variable, position);
            assert_eq!(eval(&width), want);
        }
        for (a, b, want) in [("1", "0", 0), ("0", "2", 100), ("1", "3", 120)] {
            let indices = [literal(a), literal(b), ConstExpr::Ident("i".into())];
            let (offset, packed) = flatten_variable_select("bus", &indices, &dims).unwrap();
            assert_eq!(eval(&offset), want);
            assert!(std::ptr::eq(packed, &indices[2..]));
        }
    }

    #[test]
    fn packed_guards_distinguish_runtime_coordinates_from_out_of_range_constants() {
        let source = crate::source_tree::SourceTree::empty();
        let tree = AnalysisContext::unspecialized(&source);
        let mut dims = PackedDimensions::default();
        let mut ty = Type::new(TypeKind::Logic);
        let number = |n: i128| ConstExpr::Literal(n.to_string());
        ty.packed_ranges
            .push(PackedRange::new(number(0), number(1)));
        ty.packed_ranges
            .push(PackedRange::new(number(5), number(3)));
        dims.insert("m".into(), procedural::dimensions_from_type(&ty));
        let coord = |s: &str| ConstExpr::Ident(s.into());
        let select = |i, j| flatten_packed_select(&tree, "m", &[i, j], &dims);
        assert!(select(coord("i"), number(2)).is_none());
        assert!(select(number(2), coord("j")).is_none());
        let (_, mixed) = select(coord("i"), number(4)).unwrap();
        let (_, both) = select(coord("i"), coord("j")).unwrap();
        let env = |i, j| ConstEnv::from_iter([("i".into(), i), ("j".into(), j)]);
        let eval = |expr: &ConstExpr, i, j| {
            eval_ast_const_expr(&tree.functions, expr, &env(i, j)).unwrap()
        };
        assert_eq!(eval(&mixed, 0, 0), 4);
        assert_eq!(eval(&mixed, 1, 0), 1);
        assert_eq!(eval(&mixed, 2, 0), 6);
        for (i, j, expected) in [(0, 3, 3), (1, 5, 2), (0, 2, 6), (1, 6, 6), (2, 5, 6)] {
            assert_eq!(eval(&both, i, j), expected);
        }
    }

    #[test]
    fn indexed_substitution_follows_only_visible_literal_chains() {
        let source = crate::source_tree::SourceTree::empty();
        let tree = AnalysisContext::unspecialized(&source);
        let session = &mut Session::default();
        let mut dims = PackedDimensions::default();
        for i in 0..256 {
            dims.parameter_values
                .insert(format!("P{i}"), Expr::Literal("1'bx".into()));
        }
        dims.const_env.insert("P8".into(), 2);
        dims.array_parameter_values
            .insert("A".into(), Expr::Ident("Wide".into()));
        dims.parameter_values
            .insert("Wide".into(), Expr::Ident("pkg::Mask".into()));
        dims.parameter_values
            .insert("pkg::Mask".into(), Expr::Literal("4'bxz10".into()));
        dims.parameter_values
            .insert("TopBit".into(), Expr::Literal("3".into()));
        let selected = Expr::Select {
            expr: Box::new(Expr::Ident("A".into())),
            msb: ConstExpr::Ident("TopBit".into()),
            lsb: ConstExpr::Ident("P8".into()),
            signed: false,
        };
        assert_eq!(
            substitute_indexed_parameter_values(&tree, session, selected, &dims),
            Expr::Literal("2'bxz".into())
        );
        let mut parts = Vec::with_capacity(32);
        parts.push(Expr::Ident("P8".into()));
        let storage = parts.as_ptr();
        let Expr::Concat(parts) =
            substitute_indexed_parameter_values(&tree, session, Expr::Concat(parts), &dims)
        else {
            panic!()
        };
        assert_eq!(parts, [Expr::Literal("2".into())]);
        assert_eq!(parts.as_ptr(), storage);
    }

    #[test]
    fn selected_fixed_coordinates_accept_only_nonnegative_promoted_arithmetic() {
        let lit = |text: &str| ConstExpr::Literal(text.into());
        let op = |left, op, right| ConstExpr::Binary {
            left: Box::new(left),
            op,
            right: Box::new(right),
        };
        let divide = |left, right| op(left, BinaryOp::Div, right);
        let tree = crate::source_tree::parse_scope_fixture(
            "module Top; endmodule",
            std::path::Path::new("coordinates.sv"),
        )
        .unwrap();
        let tree = AnalysisContext::unspecialized(&tree);
        let axes = |bound| {
            let mut ty = Type::new(TypeKind::Logic);
            ty.packed_ranges.push(PackedRange::new(bound, lit("0")));
            ty.packed_ranges.push(PackedRange::new(lit("0"), lit("7")));
            let mut dims = PackedDimensions::default();
            dims.insert("bus".into(), procedural::dimensions_from_type(&ty));
            dims
        };
        for bound in [
            op(divide(lit("17'd128"), lit("32")), BinaryOp::Sub, lit("1")),
            op(divide(lit("128"), lit("32")), BinaryOp::Sub, lit("1")),
            op(lit("15'd4"), BinaryOp::Sub, lit("1")),
        ] {
            let dims = axes(bound);
            let slice = |i: &str| fixed_array_select(&tree, "bus", &[lit(i)], &dims, None);
            assert_eq!(slice("32'sd2"), Some((23, 16, false)));
            assert!(slice("4").is_none());
            assert_eq!(
                fixed_array_select(&tree, "bus", &[lit("2"), lit("1")], &dims, None),
                Some((22, 22, false))
            );
        }
        for bound in [
            divide(lit("17'd128"), lit("0")),
            divide(lit("17'd128"), lit("4'd2")),
            op(lit("3'sb110"), BinaryOp::Add, lit("4")),
            op(lit("2'd1"), BinaryOp::Sub, lit("2")),
            op(lit("4'bxz01"), BinaryOp::Add, lit("3")),
            op(lit("32'd2147483647"), BinaryOp::Add, lit("1")),
            op(lit("64'd3"), BinaryOp::Add, lit("4")),
            op(ConstExpr::Ident("P".into()), BinaryOp::Sub, lit("1")),
        ] {
            let dims = axes(bound);
            assert!(fixed_array_select(&tree, "bus", &[lit("0")], &dims, None).is_none());
        }
        // The signed stride shortcut must still reject mixed arithmetic.
        assert_eq!(literal_bound(&divide(lit("17'd128"), lit("32"))), None);
        assert_eq!(literal_bound(&divide(lit("17"), lit("3"))), Some(5));
    }

    #[test]
    fn parameter_selection_reads_only_the_operand_types() {
        let source = crate::source_tree::SourceTree::empty();
        let tree = AnalysisContext::unspecialized(&source);
        let mut session = Session::default();
        let mut dims = PackedDimensions::default();
        for i in 0..256 {
            dimensions::insert_parameter_type_markers(
                &mut dims.const_env,
                &format!("P{i}"),
                ExprType {
                    width: 8,
                    signed: true,
                },
            );
        }
        dims.const_env.insert("P42".into(), -2);
        dims.const_env.insert("P43".into(), 1);
        let selection = |value: Expr| Expr::Select {
            expr: Box::new(value),
            msb: ConstExpr::Literal("4".into()),
            lsb: ConstExpr::Literal("1".into()),
            signed: false,
        };
        dimensions::PARAMETER_TYPE_SCAN_ENTRIES.set(0);
        for (expr, want) in [
            (selection(Expr::Ident("P42".into())), "12'b000000001111"),
            (
                selection(Expr::Literal("8'b000xz010".into())),
                "12'b00000000xz01",
            ),
            (
                Expr::Binary {
                    left: Box::new(Expr::Ident("P42".into())),
                    op: BinaryOp::Add,
                    right: Box::new(Expr::Ident("P43".into())),
                },
                "12'sb111111111111",
            ),
        ] {
            let actual =
                fold_parameter_selection(&tree, &mut session, expr, &dims, Some(12)).unwrap();
            assert_eq!(actual, ConstExpr::Literal(want.into()));
        }
        assert!(
            fold_parameter_selection(
                &tree,
                &mut session,
                Expr::Ident("unknown".into()),
                &dims,
                Some(8)
            )
            .is_err()
        );
        assert_eq!(dimensions::PARAMETER_TYPE_SCAN_ENTRIES.get(), 0);
    }
}
