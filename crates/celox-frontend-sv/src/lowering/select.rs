//! Packed selects and array element accesses at constant and run-time positions.

use super::*;

mod traversal;

/// A write to a packed vector whose selected position is a runtime value.
pub(super) struct DynamicPackedWrite {
    /// Number of bits written.
    pub(super) select_width: usize,
    /// Where the selected bits sit; see [`RuntimePosition`].
    pub(super) up: sv::ir::Expr,
    pub(super) down: sv::ir::Expr,
    /// For a run-time select inside a constant element of an array, the
    /// bits of that element: only they are written.
    pub(super) window: Option<BitAccess>,
    /// For a select inside an array element at a run-time index, the bits
    /// it stays within: only they are written.
    pub(super) moving: Option<MovingWindow>,
}

/// The bits `lsb..lsb + width` above run-time position `at` of a variable: a
/// member or the bits of an array element at a run-time index (see
/// [`sv::ir::SelectWindow`]). Past the variable for an element outside the
/// array, so that no bit of it is written.
pub(super) struct MovingWindow {
    pub(super) at: sv::ir::Expr,
    /// `at` as the bit offset of an element of an unpacked array.
    pub(super) element: sv::ir::ConstExpr,
    pub(super) lsb: usize,
    pub(super) width: usize,
}

/// Recover a constant outer element for a checked dynamic bit select of a
/// one-bit packed element. Its only valid inner index is its declared bound.
/// An arbitrary dynamic unpacked element permits more than one index and must
/// retain its dynamic element addressing.
fn single_bit_select_window(
    lsb: &sv::ir::ConstExpr,
    width: usize,
    constants: &HashMap<String, i128>,
    types: &HashMap<String, (usize, bool)>,
) -> Option<BitAccess> {
    use sv::ir::{BinaryOp, ConstExpr};
    fn selected<'a>(
        mut expr: &'a ConstExpr,
        constants: &HashMap<String, i128>,
        types: &HashMap<String, (usize, bool)>,
    ) -> &'a ConstExpr {
        while let ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } = expr
        {
            match sv::typecheck::eval_const_expr_with_types(condition, constants, types) {
                Some(0) => expr = else_expr,
                Some(_) => expr = then_expr,
                None => break,
            }
        }
        expr
    }
    let (base, offset) = split_dynamic_array_offset(lsb, constants, types)?;
    let ConstExpr::Mux {
        condition,
        then_expr,
        else_expr,
    } = selected(base, constants, types)
    else {
        return None;
    };
    let ConstExpr::Binary {
        left,
        op: BinaryOp::LogicAnd,
        right,
    } = selected(condition, constants, types)
    else {
        return None;
    };
    let bound = |expr, expected| {
        let ConstExpr::Binary { left, op, right } = selected(expr, constants, types) else {
            return None;
        };
        let ConstExpr::Ident(name) = left.as_ref() else {
            return None;
        };
        if *op != expected {
            return None;
        }
        Some((
            name,
            sv::typecheck::eval_const_expr_with_types(right, constants, types)?,
        ))
    };
    let lower = bound(left, BinaryOp::Ge)?;
    let upper = bound(right, BinaryOp::Le)?;
    if lower != upper {
        return None;
    }
    let invalid = sv::typecheck::eval_const_expr_with_types(else_expr, constants, types)?
        .checked_add(offset)?;
    let width = i128::try_from(width).ok()?;
    if (0..width).contains(&invalid) {
        return None;
    }
    // The index at its checked value, with the other names of the
    // expression bound as the module binds them.
    let checked_index = bound_environment([&**then_expr], |name| {
        if name == lower.0 {
            Some(lower.1)
        } else {
            constants.get(name).copied()
        }
    })
    .unwrap_or_else(|| {
        let mut checked_index = constants.clone();
        checked_index.insert(lower.0.clone(), lower.1);
        checked_index
    });
    let position = sv::typecheck::eval_const_expr_with_types(then_expr, &checked_index, types)?
        .checked_add(offset)?;
    if !(0..width).contains(&position) {
        return None;
    }
    let position = usize::try_from(position).ok()?;
    Some(BitAccess::new(position, position))
}

/// For a run-time select inside one element of an unpacked array, such as
/// `mem[1][i]`, the bits of that element: the constant part of the flattened
/// position names the element, and the run-time part moves within it.
pub(super) fn runtime_select_window(
    lsb: &sv::ir::ConstExpr,
    element_width: usize,
    width: usize,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<BitAccess> {
    // A checked bit select inside a one-bit element can only write its zero
    // bit. Preserve the constant outer element in both driver analysis and
    // lowering; an arbitrary run-time array index remains unconstrained.
    if element_width == 1 {
        return single_bit_select_window(lsb, width, constants, parameter_types);
    }
    if element_width == 0 || element_width == width {
        return None;
    }
    let (base, offset) = split_dynamic_array_offset(lsb, constants, parameter_types)?;
    // A run-time element index can reach every element.
    if dynamic_array_base_steps_elements(
        base,
        i128::try_from(element_width).ok()?,
        constants,
        parameter_types,
    ) {
        return None;
    }
    let element = usize::try_from(offset).ok()? / element_width;
    let lsb = element.checked_mul(element_width)?;
    let msb = lsb.checked_add(element_width - 1)?;
    (msb < width).then(|| BitAccess::new(lsb, msb))
}

pub(super) fn dynamic_packed_write(
    lvalue: &sv::ir::LValue,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<DynamicPackedWrite> {
    let sv::ir::LValue::Select {
        name,
        msb,
        lsb,
        array_slice_width,
        window: member,
        ..
    } = lvalue
    else {
        return None;
    };
    let id = *name_to_id.get(name)?;
    let variable = variables.get(&id)?;
    if array_slice_width.is_some() && member.is_none() {
        return None;
    }
    let moving = match member {
        Some(sv::ir::SelectWindow {
            lsb,
            msb,
            at: Some(at),
        }) => Some(MovingWindow {
            at: expr_from_const_expr(at)?,
            element: (**at).clone(),
            lsb: *lsb as usize,
            width: (msb.checked_sub(*lsb)? as usize).checked_add(1)?,
        }),
        _ => None,
    };
    // Callers try the element lowering of an array first.
    let position = runtime_select_position(
        name,
        msb,
        lsb,
        variables,
        name_to_id,
        constants,
        parameter_types,
        true,
        false,
        member.is_some(),
    )?;
    if moving.is_some() {
        return Some(DynamicPackedWrite {
            select_width: position.width,
            up: position.up,
            down: position.down,
            window: None,
            moving,
        });
    }
    // A select of a structure member stays in the member's bits.
    let window = member
        .as_ref()
        .map(|member| BitAccess::new(member.lsb as usize, member.msb as usize))
        .or_else(|| {
            (!variable.is_unpacked_struct)
                .then(|| unpacked_element_width(variable))
                .flatten()
                .and_then(|element_width| {
                    runtime_select_window(
                        lsb,
                        element_width,
                        variable.width,
                        constants,
                        parameter_types,
                    )
                })
        });
    Some(DynamicPackedWrite {
        select_width: position.width,
        up: position.up,
        down: position.down,
        window,
        moving: None,
    })
}

pub(super) fn permute_reversed_lvalue_rhs_slt(
    lvalue: &sv::ir::LValue,
    expr: NodeId,
    target_width: usize,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
    arena: &mut SLTNodeArena<SourceVarId>,
) -> Option<NodeId> {
    let sv::ir::LValue::Select {
        array_slice_width: Some(array_slice_width),
        array_slice_reversed: true,
        ..
    } = lvalue
    else {
        return Some(expr);
    };
    let element_width = usize::try_from(sv::typecheck::eval_const_expr_with_types(
        array_slice_width,
        constants,
        parameter_types,
    )?)
    .ok()
    .filter(|width| *width != 0)?;
    if !target_width.is_multiple_of(element_width) {
        return None;
    }
    let element_count = target_width / element_width;
    if element_count <= 1 {
        return Some(expr);
    }
    let mut parts = Vec::with_capacity(element_count);
    for lsb in (0..target_width).step_by(element_width) {
        let msb = lsb.checked_add(element_width)?.checked_sub(1)?;
        let part = arena
            .alloc(SLTNode::Slice {
                expr,
                access: BitAccess::new(lsb, msb),
            })
            .ok()?;
        parts.push((part, element_width));
    }
    arena.alloc(SLTNode::Concat(parts)).ok()
}

pub(super) fn packed_index_offset(variable: &SvVariable, index: i128) -> Option<usize> {
    if !variable.array_dims.is_empty() {
        return usize::try_from(index)
            .ok()
            .filter(|offset| *offset < variable.width);
    }
    let offset = match variable.packed_ranges.as_slice() {
        [(left, right)] if left >= right => index.checked_sub(*right)?,
        [(_, right)] => right.checked_sub(index)?,
        _ => index,
    };
    usize::try_from(offset)
        .ok()
        .filter(|offset| *offset < variable.width)
}

/// The bit position of declared index `index` of `variable`, which may lie
/// outside it; see [`packed_index_offset`].
pub(super) fn packed_index_position(variable: &SvVariable, index: i128) -> Option<i128> {
    if !variable.array_dims.is_empty() {
        return Some(index);
    }
    match variable.packed_ranges.as_slice() {
        [(left, right)] if left >= right => index.checked_sub(*right),
        [(_, right)] => right.checked_sub(index),
        _ => Some(index),
    }
}

pub(super) fn unpacked_element_width(variable: &SvVariable) -> Option<usize> {
    if variable.array_dims.is_empty() {
        return None;
    }
    let element_count = variable
        .array_dims
        .iter()
        .copied()
        .try_fold(1usize, usize::checked_mul)?;
    (element_count != 0).then(|| variable.width.checked_div(element_count))?
}

/// Innermost element width of a wide multi-dimensional packed array
/// (`logic [N-1:0][W-1:0]`) whose flattened dynamic element selects can use
/// indexed memory accesses and write ports instead of wide whole-vector shifts.
pub(super) fn packed_array_element_width(variable: &SvVariable) -> Option<usize> {
    if !variable.array_dims.is_empty()
        || variable.is_unpacked_struct
        || variable.packed_ranges.len() < 2
        || variable.width <= 64
    {
        return None;
    }
    let &(left, right) = variable.packed_ranges.last()?;
    let width = usize::try_from(left.abs_diff(right)).ok()?.checked_add(1)?;
    if width < 2 || width >= variable.width || !variable.width.is_multiple_of(width) {
        return None;
    }
    Some(width)
}

/// A single column folds into the element index. A slice spanning
/// several columns instead uses the stride of its enclosing row, with
/// the selected columns in the access range.
fn dynamic_array_selection(
    variable: &SvVariable,
    msb: &sv::ir::ConstExpr,
    lsb: &sv::ir::ConstExpr,
    packed_element_width: usize,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<(usize, BitAccess)> {
    let (base, high) = split_dynamic_array_offset(msb, constants, parameter_types)?;
    let (other, low) = split_dynamic_array_offset(lsb, constants, parameter_types)?;
    if base != other {
        return None;
    }
    let high = usize::try_from(high).ok()?;
    let low = usize::try_from(low).ok()?;
    let access = BitAccess::new(low.min(high), low.max(high));
    let width = access.msb.checked_sub(access.lsb)?.checked_add(1)?;
    let slice = width > packed_element_width;
    if slice {
        if !width.is_multiple_of(packed_element_width)
            || !access.lsb.is_multiple_of(packed_element_width)
        {
            return None;
        }
    } else if access.msb / packed_element_width != access.lsb / packed_element_width {
        return None;
    }
    let mut stride = packed_element_width;
    if access.msb >= stride {
        // Only a larger enclosing subarray can contain the column.
        // A packed select past one element must not reach its neighbor.
        if !variable.array_dims.is_empty() {
            for &dimension in variable.array_dims.iter().skip(1).rev() {
                stride = stride.checked_mul(dimension)?;
                if access.msb < stride {
                    break;
                }
            }
        } else if variable.packed_ranges.len() >= 3 {
            for &(left, right) in variable.packed_ranges[1..variable.packed_ranges.len() - 1]
                .iter()
                .rev()
            {
                let dimension = usize::try_from(left.abs_diff(right)).ok()?.checked_add(1)?;
                stride = stride.checked_mul(dimension)?;
                if access.msb < stride {
                    break;
                }
            }
        }
        if access.msb >= stride {
            return None;
        }
    }
    if stride > 1
        && !dynamic_array_base_has_stride(
            base,
            i128::try_from(stride).ok()?,
            constants,
            parameter_types,
        )
    {
        return None;
    }
    if slice {
        return Some((stride, access));
    }
    Some((
        packed_element_width,
        BitAccess::new(
            access.lsb % packed_element_width,
            access.msb % packed_element_width,
        ),
    ))
}

fn dynamic_array_index_kind(variable: &SvVariable, element_width: usize) -> SLTIndexKind {
    if unpacked_element_width(variable) == Some(element_width) {
        SLTIndexKind::Unpacked { element_width }
    } else {
        SLTIndexKind::Packed
    }
}

pub(super) fn lower_dynamic_array_selection_slt<A: std::hash::Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    variable: A,
    signed: bool,
    index: NodeId,
    access: BitAccess,
    element_width: usize,
    variable_info: &SvVariable,
) -> Option<NodeId> {
    let packed_element_width = unpacked_element_width(variable_info)
        .or_else(|| packed_array_element_width(variable_info))?;
    if element_width == packed_element_width {
        return dynamic_array_input_slt(
            arena,
            variable,
            signed,
            SLTIndex {
                node: index,
                stride: element_width,
                kind: dynamic_array_index_kind(variable_info, element_width),
            },
            access,
            variable_info.width,
        );
    }
    let inner_count = element_width.checked_div(packed_element_width)?;
    let inner_count_literal = arena
        .alloc(SLTNode::Constant(
            BigUint::from(inner_count),
            BigUint::default(),
            64,
            false,
        ))
        .ok()?;
    let scaled_index = arena
        .alloc(SLTNode::Binary(index, BinaryOp::Mul, inner_count_literal))
        .ok()?;
    let first = access.lsb / packed_element_width;
    let last = access.msb / packed_element_width;
    let mut nodes = Vec::with_capacity(last - first + 1);
    for inner_index in (first..=last).rev() {
        let node = if inner_index == 0 {
            scaled_index
        } else {
            let inner_index_literal = arena
                .alloc(SLTNode::Constant(
                    BigUint::from(inner_index),
                    BigUint::default(),
                    64,
                    false,
                ))
                .ok()?;
            arena
                .alloc(SLTNode::Binary(
                    scaled_index,
                    BinaryOp::Add,
                    inner_index_literal,
                ))
                .ok()?
        };
        let node = dynamic_array_input_slt(
            arena,
            variable.clone(),
            signed,
            SLTIndex {
                node,
                stride: packed_element_width,
                kind: dynamic_array_index_kind(variable_info, packed_element_width),
            },
            BitAccess::new(0, packed_element_width - 1),
            variable_info.width,
        )?;
        nodes.push((node, packed_element_width));
    }
    arena.alloc(SLTNode::Concat(nodes)).ok()
}

/// Bits `access` of the element `index` selects. The input itself spans the
/// whole variable, because shared dependency analysis takes an indexed input's
/// footprint from its access range: a run-time index may reach any element.
/// Lowering composes the outer slice into the indexed load, so the selected
/// element is still loaded directly.
pub(super) fn dynamic_array_input_slt<A: std::hash::Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    variable: A,
    signed: bool,
    index: SLTIndex,
    access: BitAccess,
    variable_width: usize,
) -> Option<NodeId> {
    let input = arena
        .alloc(SLTNode::Input {
            variable,
            signed,
            index: vec![index],
            access: BitAccess::new(0, variable_width.checked_sub(1)?),
        })
        .ok()?;
    arena
        .alloc(SLTNode::Slice {
            expr: input,
            access,
        })
        .ok()
}

pub(super) fn sv_memory_offset(
    variable: &SvVariable,
    bit_offset: usize,
    width: usize,
) -> SIROffset {
    match unpacked_element_width(variable) {
        Some(element_width)
            if element_width != 0
                && width > element_width
                && bit_offset.is_multiple_of(element_width)
                && width.is_multiple_of(element_width) =>
        {
            SIROffset::PackedElements {
                bit_offset,
                element_width,
            }
        }
        _ => SIROffset::Static(bit_offset),
    }
}

/// The physical extent of a selection's enclosing array element or member.
pub(super) fn constant_window_bounds(
    window: &sv::ir::SelectWindow,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<(i128, i128)> {
    let base = match &window.at {
        Some(at) => sv::typecheck::eval_const_expr_with_types(at, constants, parameter_types)?,
        None => 0,
    };
    Some((
        base.checked_add(window.lsb.into())?,
        base.checked_add(window.msb.into())?,
    ))
}

/// The bits of `variable` that a constant select from declared index `msb`
/// to `lsb` writes, and the number of low bits of the assigned value that
/// fall below the variable. A select partly outside the variable writes only
/// the bits inside, one wholly outside writes none (IEEE 1800-2023 11.5.1).
pub(super) fn constant_select_write(
    variable: &SvVariable,
    msb: i128,
    lsb: i128,
    window: Option<(i128, i128)>,
) -> Option<(Option<BitAccess>, usize)> {
    let (msb, lsb) = (
        packed_index_position(variable, msb)?,
        packed_index_position(variable, lsb)?,
    );
    let (low, high) = (msb.min(lsb), msb.max(lsb));
    let top = i128::try_from(variable.width).ok()? - 1;
    let (bottom, limit) = window.unwrap_or((0, top));
    let (start, end) = (low.max(0).max(bottom), high.min(top).min(limit));
    if start > end {
        return Some((None, 0));
    }
    Some((
        Some(BitAccess::new(
            usize::try_from(start).ok()?,
            usize::try_from(end).ok()?,
        )),
        usize::try_from(start.abs_diff(low)).ok()?,
    ))
}

/// The most bits of the run-time variable a select's position is enumerated
/// over (see [`enumerated_select`]): 64 constant selects.
const ENUMERATED_SELECTOR_BITS: usize = 6;

/// A select whose position one small run-time value decides, at each value
/// of it: a constant select per value, which reads or writes only its bits,
/// instead of shifts of the whole vector by the run-time position.
pub(super) struct EnumeratedSelect {
    /// The value, a variable or a constant select of one, two-state or of a
    /// two-state simulation, and its width.
    pub(super) selector: sv::ir::Expr,
    pub(super) selector_width: usize,
    /// For each value of the selector, as an unsigned number of its width:
    /// the declared bounds of the select and, when given, the position of
    /// its window.
    pub(super) cases: Vec<EnumeratedCase>,
}

pub(super) struct EnumeratedCase {
    pub(super) value: u128,
    pub(super) msb: i128,
    pub(super) lsb: i128,
    pub(super) at: Option<i128>,
}

/// The run-time values `expr` reads, each a variable or a constant bit or
/// part-select of one, such as `trans_id_i[1]` of a packed array of
/// pointers; `None` when it calls a function, whose body may read others.
fn selector_terms(
    expr: &sv::ir::ConstExpr,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
    terms: &mut Vec<sv::ir::ConstExpr>,
) -> Option<()> {
    use sv::ir::ConstExpr;
    let runtime =
        |expr: &ConstExpr| matches!(expr, ConstExpr::Ident(name) if !constants.contains_key(name));
    let constant = |expr: &ConstExpr| {
        sv::typecheck::eval_const_expr_with_types(expr, constants, parameter_types).is_some()
    };
    let mut push = |term: &ConstExpr| {
        if !terms.contains(term) {
            terms.push(term.clone());
        }
    };
    let mut pending = vec![expr];
    while let Some(expr) = pending.pop() {
        match expr {
            ConstExpr::Literal(_) => {}
            ConstExpr::Ident(_) => {
                if runtime(expr) {
                    push(expr);
                }
            }
            ConstExpr::Select { expr: base, bit } if runtime(base) && constant(bit) => push(expr),
            ConstExpr::SelectRange {
                expr: base,
                msb,
                lsb,
                ..
            } if runtime(base) && constant(msb) && constant(lsb) => push(expr),
            ConstExpr::Select { expr, bit } => pending.extend([&**expr, &**bit]),
            ConstExpr::SelectRange { expr, msb, lsb, .. } => {
                pending.extend([&**expr, &**msb, &**lsb]);
            }
            ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => pending.push(expr),
            ConstExpr::Binary { left, right, .. } => pending.extend([&**left, &**right]),
            ConstExpr::Mux {
                condition,
                then_expr,
                else_expr,
            } => pending.extend([&**condition, &**then_expr, &**else_expr]),
            ConstExpr::Function { .. } => return None,
        }
    }
    Some(())
}

/// `expr` with each occurrence of `term` replaced by `value`.
fn substituted(
    expr: &sv::ir::ConstExpr,
    term: &sv::ir::ConstExpr,
    value: &sv::ir::ConstExpr,
) -> sv::ir::ConstExpr {
    use sv::ir::ConstExpr;
    if expr == term {
        return value.clone();
    }
    let sub = |expr: &ConstExpr| Box::new(substituted(expr, term, value));
    match expr {
        ConstExpr::Literal(_) | ConstExpr::Ident(_) | ConstExpr::Function { .. } => expr.clone(),
        ConstExpr::Select { expr, bit } => ConstExpr::Select {
            expr: sub(expr),
            bit: sub(bit),
        },
        ConstExpr::SelectRange {
            expr,
            msb,
            lsb,
            signed,
        } => ConstExpr::SelectRange {
            expr: sub(expr),
            msb: sub(msb),
            lsb: sub(lsb),
            signed: *signed,
        },
        ConstExpr::Resize {
            expr,
            width,
            signed,
        } => ConstExpr::Resize {
            expr: sub(expr),
            width: *width,
            signed: *signed,
        },
        ConstExpr::Unary { op, expr } => ConstExpr::Unary {
            op: *op,
            expr: sub(expr),
        },
        ConstExpr::Binary { left, op, right } => ConstExpr::Binary {
            left: sub(left),
            op: *op,
            right: sub(right),
        },
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => ConstExpr::Mux {
            condition: sub(condition),
            then_expr: sub(then_expr),
            else_expr: sub(else_expr),
        },
    }
}

/// The select `[msb:lsb]` of packed vector `variable` (and the window at
/// `at`) at each value of the one run-time value its position reads (see
/// [`selector_terms`]), when that value has at most
/// [`ENUMERATED_SELECTOR_BITS`] bits and its variable no unknown value: a
/// two-state variable, or any in a two-state simulation. An unknown
/// position reads X and writes nothing (IEEE 1800-2023 11.5.1), which a
/// choice between its known values would not do. `None` otherwise, and for
/// a position below the vector at some value.
pub(super) fn enumerated_select(
    variable: &SvVariable,
    msb: &sv::ir::ConstExpr,
    lsb: &sv::ir::ConstExpr,
    at: Option<&sv::ir::ConstExpr>,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
    four_state: bool,
) -> Option<EnumeratedSelect> {
    use sv::ir::ConstExpr;
    // Positions in an unpacked array count within its elements (see
    // `keep_element_window`).
    if !variable.array_dims.is_empty() || variable.is_unpacked_struct {
        return None;
    }
    let mut terms = Vec::new();
    for expr in [msb, lsb].into_iter().chain(at) {
        selector_terms(expr, constants, parameter_types, &mut terms)?;
    }
    let [term] = &terms[..] else {
        return None;
    };
    let eval = |expr: &ConstExpr| {
        sv::typecheck::eval_const_expr_with_types(expr, constants, parameter_types)
    };
    let (name, width, signed) = match term {
        ConstExpr::Ident(name) => {
            let source = name_to_id.get(name).and_then(|id| variables.get(id))?;
            (name, source.width, source.signed)
        }
        ConstExpr::Select { expr, .. } => {
            let ConstExpr::Ident(name) = &**expr else {
                return None;
            };
            (name, 1, false)
        }
        ConstExpr::SelectRange {
            expr,
            msb,
            lsb,
            signed,
        } => {
            let ConstExpr::Ident(name) = &**expr else {
                return None;
            };
            let width = usize::try_from(eval(msb)?.abs_diff(eval(lsb)?)).ok()? + 1;
            (name, width, *signed)
        }
        _ => return None,
    };
    let source = name_to_id.get(name).and_then(|id| variables.get(id))?;
    if !source.array_dims.is_empty()
        || source.float.is_some()
        || source.value_kind != celox_design::ValueKind::Bits
        || (four_state && source.is_4state)
        || width == 0
        || width > ENUMERATED_SELECTOR_BITS
        || width > source.width
    {
        return None;
    }
    let count = 1u128 << width;
    let mut cases = Vec::with_capacity(count as usize);
    for value in 0..count {
        // The term at this value, of its width and signedness, as typed
        // constants are substituted.
        let literal = ConstExpr::Literal(format!(
            "{width}'{}h{value:x}",
            if signed { "s" } else { "" }
        ));
        let at_value = |expr: &ConstExpr| eval(&substituted(expr, term, &literal));
        let (case_msb, case_lsb) = (at_value(msb)?, at_value(lsb)?);
        let case_at = match at {
            Some(at) => Some(at_value(at)?),
            None => None,
        };
        if packed_index_position(variable, case_msb)?
            .min(packed_index_position(variable, case_lsb)?)
            < 0
        {
            return None;
        }
        cases.push(EnumeratedCase {
            value,
            msb: case_msb,
            lsb: case_lsb,
            at: case_at,
        });
    }
    let width_of = |case: &EnumeratedCase| case.msb.abs_diff(case.lsb);
    if cases
        .iter()
        .any(|case| width_of(case) != width_of(&cases[0]))
    {
        return None;
    }
    Some(EnumeratedSelect {
        selector: expr_from_const_expr(term)?,
        selector_width: width,
        cases,
    })
}

/// Whether a choice between `count` selects of `select_width` bits costs less
/// than placing the select by shifts of the `vector_width`-bit vector, which
/// moves every word of it several times.
pub(super) fn enumeration_pays(count: usize, select_width: usize, vector_width: usize) -> bool {
    count * select_width.div_ceil(64) <= 2 * vector_width.div_ceil(64)
}

/// A flattened position can include an unpacked column or a packed
/// select that reaches past its element. Only the analyzer's window
/// distinguishes those two positions once the dimensions are flattened.
fn within_element_window(
    window: &sv::ir::SelectWindow,
    msb: &sv::ir::ConstExpr,
    lsb: &sv::ir::ConstExpr,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> bool {
    let Some(at) = window.at.as_deref() else {
        // A dynamic index into a fixed member needs clipping at run time.
        return false;
    };
    let (origin, start) =
        split_dynamic_array_offset(at, constants, parameter_types).unwrap_or((at, 0));
    let range = i128::from(window.lsb)..=i128::from(window.msb);
    [msb, lsb].into_iter().all(|position| {
        split_dynamic_array_offset(position, constants, parameter_types).is_some_and(
            |(base, offset)| {
                base == origin
                    && offset
                        .checked_sub(start)
                        .is_some_and(|bit| range.contains(&bit))
            },
        )
    })
}

/// `folded`, the select `original` with the values its position reads
/// substituted, unless that turned a run-time select within one array
/// element into a constant one reaching past the element: the run-time form
/// keeps its write within the element (see `dynamic_packed_write`), while
/// the constant position counts from bit 0 of the whole array.
pub(super) fn keep_element_window(
    original: &sv::ir::LValue,
    folded: sv::ir::LValue,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> sv::ir::LValue {
    let constant =
        |expr| sv::typecheck::eval_const_expr_with_types(expr, constants, parameter_types);
    let (
        sv::ir::LValue::Select {
            msb: original_msb,
            lsb: original_lsb,
            ..
        },
        sv::ir::LValue::Select { msb, lsb, .. },
    ) = (original, &folded)
    else {
        return folded;
    };
    if constant(original_msb).is_some() && constant(original_lsb).is_some() {
        return folded;
    }
    // A window at a run-time position: the folded select is kept when its
    // positions are the window's position plus constants within it, the
    // select of an element at a run-time index that the element lowering
    // keeps within the element; otherwise the run-time form, which stays
    // within the window.
    if let sv::ir::LValue::Select {
        window: Some(window),
        ..
    } = original
        && window.at.is_some()
    {
        return if within_element_window(window, msb, lsb, constants, parameter_types) {
            folded
        } else {
            original.clone()
        };
    }
    let (Some(msb), Some(lsb)) = (constant(msb), constant(lsb)) else {
        return folded;
    };
    let Some(window) =
        dynamic_packed_write(original, variables, name_to_id, constants, parameter_types)
            .and_then(|write| write.window)
    else {
        return folded;
    };
    let inside = |position: i128| {
        usize::try_from(position)
            .is_ok_and(|position| (window.lsb..=window.msb).contains(&position))
    };
    if inside(msb) && inside(lsb) {
        folded
    } else {
        original.clone()
    }
}

pub(super) fn packed_expr_select_offsets(
    expr: &sv::ir::Expr,
    msb: i128,
    lsb: i128,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
) -> Option<(usize, usize)> {
    if let sv::ir::Expr::Ident(name) = expr {
        if let Some(variable) = name_to_id.get(name).and_then(|id| variables.get(id)) {
            return Some((
                packed_index_offset(variable, msb)?,
                packed_index_offset(variable, lsb)?,
            ));
        }
    }
    Some((usize::try_from(msb).ok()?, usize::try_from(lsb).ok()?))
}

fn peel_common_select_offset<'a>(
    mut msb: &'a sv::ir::ConstExpr,
    mut lsb: &'a sv::ir::ConstExpr,
) -> (&'a sv::ir::ConstExpr, &'a sv::ir::ConstExpr) {
    loop {
        match (msb, lsb) {
            (
                sv::ir::ConstExpr::Binary {
                    left: ml,
                    op: sv::ir::BinaryOp::Add,
                    right: mr,
                },
                sv::ir::ConstExpr::Binary {
                    left: ll,
                    op: sv::ir::BinaryOp::Add,
                    right: lr,
                },
            ) if ml == ll => {
                msb = mr;
                lsb = lr;
            }
            (
                sv::ir::ConstExpr::Binary {
                    left: ml,
                    op: sv::ir::BinaryOp::Sub,
                    right: mr,
                },
                sv::ir::ConstExpr::Binary {
                    left: ll,
                    op: sv::ir::BinaryOp::Sub,
                    right: lr,
                },
            ) if ml == ll => {
                msb = lr;
                lsb = mr;
            }
            (
                sv::ir::ConstExpr::Binary {
                    left: ml,
                    op: op_m @ (sv::ir::BinaryOp::Add | sv::ir::BinaryOp::Sub),
                    right: mr,
                },
                sv::ir::ConstExpr::Binary {
                    left: ll,
                    op: op_l @ (sv::ir::BinaryOp::Add | sv::ir::BinaryOp::Sub),
                    right: lr,
                },
            ) if op_m == op_l && mr == lr => {
                msb = ml;
                lsb = ll;
            }
            _ => return (msb, lsb),
        }
    }
}

/// Width of a packed select whose bounds depend on a runtime value. `None`
/// when both bounds are constants.
pub(super) fn runtime_select_width(
    msb: &sv::ir::ConstExpr,
    lsb: &sv::ir::ConstExpr,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<usize> {
    let constant = |bound: &sv::ir::ConstExpr| {
        sv::typecheck::eval_const_expr_with_types(bound, constants, parameter_types)
    };
    if constant(msb).is_some() && constant(lsb).is_some() {
        return None;
    }
    let (peeled_msb, peeled_lsb) = peel_common_select_offset(msb, lsb);
    if peeled_msb == peeled_lsb {
        return Some(1);
    }
    if let (Some(high), Some(low)) = (constant(peeled_msb), constant(peeled_lsb)) {
        return usize::try_from(high.abs_diff(low)).ok()?.checked_add(1);
    }
    // Flattened array accesses have the form [base + (size - 1):base] or
    // [base:base - (size - 1)]. The base may contain calls or a division whose
    // divisor vanishes when sampled at zero. Only the constant distance matters.
    if let sv::ir::ConstExpr::Binary {
        left,
        op: sv::ir::BinaryOp::Add,
        right,
    } = peeled_msb
        && left.as_ref() == peeled_lsb
        && let Some(distance) = constant(right)
    {
        return usize::try_from(distance.unsigned_abs())
            .ok()?
            .checked_add(1);
    }
    if let sv::ir::ConstExpr::Binary {
        left,
        op: sv::ir::BinaryOp::Sub,
        right,
    } = peeled_lsb
        && left.as_ref() == peeled_msb
        && let Some(distance) = constant(right)
    {
        return usize::try_from(distance.unsigned_abs())
            .ok()?
            .checked_add(1);
    }
    // A slice of a selected row can have a nonzero offset at both
    // ends. Its common base may include calls that cannot be sampled.
    if let Some((base, high)) = split_dynamic_array_offset(peeled_msb, constants, parameter_types)
        && let Some((other, low)) =
            split_dynamic_array_offset(peeled_lsb, constants, parameter_types)
        && base == other
    {
        return usize::try_from(high.abs_diff(low)).ok()?.checked_add(1);
    }
    // The width is the same for every value of the runtime operands: sample
    // them at zero, also the elements and bits selected from variables,
    // such as `idx[x][y]` of an unpacked array in `v[idx[x][y]*4 +: 4]`,
    // whose whole value may be wider than the evaluator's 128 bits.
    let msb = zero_variable_selects(msb, name_to_id, constants);
    let lsb = zero_variable_selects(lsb, name_to_id, constants);
    // The names the bounds read, each a constant or a variable at zero.
    let sample = bound_environment([&msb, &lsb], |name| {
        constants
            .get(name)
            .copied()
            .or_else(|| name_to_id.contains_key(name).then_some(0))
    })
    .unwrap_or_else(|| {
        let mut sample = constants.clone();
        for name in name_to_id.keys() {
            sample.entry(name.clone()).or_insert(0);
        }
        sample
    });
    let sampled = |bound: &sv::ir::ConstExpr| {
        sv::typecheck::eval_const_expr_with_types(bound, &sample, parameter_types)
    };
    usize::try_from(sampled(&msb)?.abs_diff(sampled(&lsb)?))
        .ok()?
        .checked_add(1)
}

/// The values of the names that `exprs` read, as `value` gives them, for
/// evaluating them without a copy of every constant and variable of the
/// module; names `value` does not give are left out, as they would be
/// absent from the module's tables. `None` when an expression calls a
/// function, whose body may read other names.
fn bound_environment<'a>(
    exprs: impl IntoIterator<Item = &'a sv::ir::ConstExpr>,
    value: impl Fn(&str) -> Option<i128>,
) -> Option<HashMap<String, i128>> {
    use sv::ir::ConstExpr;
    let mut environment = HashMap::default();
    let mut pending: Vec<&ConstExpr> = exprs.into_iter().collect();
    while let Some(expr) = pending.pop() {
        match expr {
            ConstExpr::Literal(_) => {}
            ConstExpr::Ident(name) => {
                if !environment.contains_key(name)
                    && let Some(value) = value(name)
                {
                    environment.insert(name.clone(), value);
                }
            }
            ConstExpr::Select { expr, bit } => pending.extend([&**expr, &**bit]),
            ConstExpr::SelectRange { expr, msb, lsb, .. } => {
                pending.extend([&**expr, &**msb, &**lsb]);
            }
            ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => pending.push(expr),
            ConstExpr::Binary { left, right, .. } => pending.extend([&**left, &**right]),
            ConstExpr::Mux {
                condition,
                then_expr,
                else_expr,
            } => pending.extend([&**condition, &**then_expr, &**else_expr]),
            ConstExpr::Function { .. } => return None,
        }
    }
    Some(environment)
}

/// `bound` with each select from a variable, a run-time operand, replaced by
/// zero.
fn zero_variable_selects(
    bound: &sv::ir::ConstExpr,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
) -> sv::ir::ConstExpr {
    use sv::ir::ConstExpr;
    let variable = |expr: &ConstExpr| {
        let mut base = expr;
        loop {
            match base {
                ConstExpr::Select { expr, .. } | ConstExpr::SelectRange { expr, .. } => {
                    base = expr;
                }
                ConstExpr::Ident(name) => {
                    return name_to_id.contains_key(name) && !constants.contains_key(name);
                }
                _ => return false,
            }
        }
    };
    let zero = |expr: &ConstExpr| Box::new(zero_variable_selects(expr, name_to_id, constants));
    match bound {
        ConstExpr::Select { expr, .. } | ConstExpr::SelectRange { expr, .. } if variable(expr) => {
            ConstExpr::Literal("0".to_string())
        }
        ConstExpr::Literal(_) | ConstExpr::Ident(_) => bound.clone(),
        ConstExpr::Select { expr, bit } => ConstExpr::Select {
            expr: zero(expr),
            bit: zero(bit),
        },
        ConstExpr::SelectRange {
            expr,
            msb,
            lsb,
            signed,
        } => ConstExpr::SelectRange {
            expr: zero(expr),
            msb: zero(msb),
            lsb: zero(lsb),
            signed: *signed,
        },
        ConstExpr::Resize {
            expr,
            width,
            signed,
        } => ConstExpr::Resize {
            expr: zero(expr),
            width: *width,
            signed: *signed,
        },
        ConstExpr::Function { callee, args, site } => ConstExpr::Function {
            callee: callee.clone(),
            args: args
                .iter()
                .map(|arg| zero_variable_selects(arg, name_to_id, constants))
                .collect(),
            site: *site,
        },
        ConstExpr::Unary { op, expr } => ConstExpr::Unary {
            op: *op,
            expr: zero(expr),
        },
        ConstExpr::Binary { left, op, right } => ConstExpr::Binary {
            left: zero(left),
            op: *op,
            right: zero(right),
        },
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => ConstExpr::Mux {
            condition: zero(condition),
            then_expr: zero(then_expr),
            else_expr: zero(else_expr),
        },
    }
}

/// How far a runtime-positioned select sits from bit 0 of its vector.
///
/// The lowest selected bit lies at position `low` (it is negative when the
/// select hangs over the bottom of the vector). `up` is `low` when it is
/// non-negative and zero otherwise; `down` is `-low` when it is negative and
/// zero otherwise. A write places a value with `(value << up) >> down`; a read
/// brings the selected bits back to bit 0 with `(value << down) >> up`.
struct RuntimePosition {
    width: usize,
    vector_width: usize,
    up: sv::ir::Expr,
    down: sv::ir::Expr,
    /// The bits of the array element the select stays within, when the
    /// position is measured from its bottom rather than from bit 0.
    window: Option<BitAccess>,
    /// For a descending non-negative packed range `[left:right]` indexed by a
    /// self-determined unsigned `< 32`-bit expression (`0..=(2^bits - 1)`),
    /// record `(right, index_expr, bits)` so read lowering can shift directly
    /// without two-sided clamping.
    direct_unsigned: Option<(usize, sv::ir::Expr, usize)>,
}

/// If `expr` is a self-determined unsigned expression whose value is strictly
/// bounded by `0..=(2^width - 1)` with `1 <= width < 32`, return `width`.
///
/// Composite arithmetic expressions (`a + b`, `a - b`, etc.) are excluded
/// because widening them in a 64-bit context can produce carries or wraps
/// outside their self-determined width.
fn unsigned_bounded_index_width(
    expr: &sv::ir::Expr,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<usize> {
    if sv_expr_is_signed_with_parameters(expr, variables, name_to_id, parameter_types) {
        return None;
    }
    let width = match expr {
        sv::ir::Expr::Ident(name) => {
            if let Some(var) = name_to_id.get(name).and_then(|id| variables.get(id)) {
                if !var.array_dims.is_empty() {
                    return None;
                }
                var.width
            } else if let Some(&value) = constants.get(name) {
                let width = parameter_types.get(name).map_or(32, |(w, _)| *w);
                if value < 0 || width >= 32 || (value as u128) >= (1u128 << width) {
                    return None;
                }
                width
            } else {
                return None;
            }
        }
        sv::ir::Expr::Select { .. }
        | sv::ir::Expr::Concat(_)
        | sv::ir::Expr::RepeatConcat { .. }
        | sv::ir::Expr::Resize { signed: false, .. } => {
            sv_expr_natural_width(expr, variables, name_to_id, constants, parameter_types)?
        }
        _ => return None,
    };
    (1..32).contains(&width).then_some(width)
}

/// The select width and runtime position of the `lsb` index for a packed
/// select of `name` whose bounds depend on a runtime value. A variable keeps
/// its declared range; a parameter is a zero-based vector. With
/// `element_window`, a select within one array element is measured within
/// that element, so a position outside it selects no bits.
#[allow(clippy::too_many_arguments)]
fn runtime_select_position(
    name: &str,
    msb: &sv::ir::ConstExpr,
    lsb: &sv::ir::ConstExpr,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
    flat_arrays: bool,
    element_window: bool,
    confined: bool,
) -> Option<RuntimePosition> {
    let mut window = None;
    let mut whole_array = false;
    let (left, right) = match name_to_id.get(name).and_then(|id| variables.get(id)) {
        Some(variable) if variable.is_unpacked_struct => {
            // Whole structures cannot be bit selected in authored SV. These
            // coordinates come from member selection, which guards each
            // member's own window before flattening its array indices.
            if !flat_arrays {
                return None;
            }
            (i128::try_from(variable.width).ok()?.checked_sub(1)?, 0)
        }
        Some(variable) if !variable.array_dims.is_empty() => {
            // A select the element lowering cannot express, such as a
            // run-time bit of a constant element, addresses the flattened
            // bits of the array.
            if !flat_arrays {
                return None;
            }
            // The analyzer moves a bit select whose inner index is out of
            // range past the whole array, so its flattened position never
            // reaches a neighbouring element. Within a constant element, the
            // position can be measured within it.
            // A write stays in its constant element through its own window
            // (see `dynamic_packed_write`).
            let element = unpacked_element_width(variable).and_then(|element_width| {
                runtime_select_window(
                    lsb,
                    element_width,
                    variable.width,
                    constants,
                    parameter_types,
                )
            });
            // A single element spans the whole array. A select confined to
            // a window at a run-time position reaches no other element.
            whole_array = !confined
                && element.is_none()
                && unpacked_element_width(variable) != Some(variable.width);
            window = element.filter(|_| element_window);
            match window {
                Some(window) => (
                    i128::try_from(window.msb).ok()?,
                    i128::try_from(window.lsb).ok()?,
                ),
                None => (i128::try_from(variable.width).ok()?.checked_sub(1)?, 0),
            }
        }
        Some(variable) => {
            match variable.packed_ranges.as_slice() {
                [range] => *range,
                // The analyzer flattens the selects of several packed
                // dimensions into bit offsets from bit 0.
                [_, _, ..] => (i128::try_from(variable.width).ok()?.checked_sub(1)?, 0),
                [] => return None,
            }
        }
        None => {
            constants.get(name)?;
            let (width, _) = parameter_types.get(name).copied()?;
            (i128::try_from(width).ok()?.checked_sub(1)?, 0)
        }
    };
    runtime_select_position_in_range(
        left,
        right,
        window,
        whole_array,
        msb,
        lsb,
        variables,
        name_to_id,
        constants,
        parameter_types,
    )
}

fn runtime_select_position_in_range(
    left: i128,
    right: i128,
    window: Option<BitAccess>,
    whole_array: bool,
    msb: &sv::ir::ConstExpr,
    lsb: &sv::ir::ConstExpr,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<RuntimePosition> {
    let width = runtime_select_width(msb, lsb, name_to_id, constants, parameter_types)?;
    // Only a bit select (the same position for both bounds) is moved past
    // the whole array when out of range; a part-select, even of one bit,
    // could reach a neighbouring element.
    if whole_array && (width != 1 || msb != lsb) {
        return None;
    }
    let index = expr_from_const_expr(&fold_constant_calls(lsb, constants, parameter_types))?;
    let width_of = |expr: &sv::ir::Expr| {
        sv_expr_natural_width(expr, variables, name_to_id, constants, parameter_types)
    };
    let resize = |expr, width, signed| sv::ir::Expr::Resize {
        expr: Box::new(expr),
        width,
        signed,
    };
    let descending = left >= right;
    let boundary = expr_from_const_expr(&const_expr_from_i128(right))?;
    let signed = sv_expr_is_signed_with_parameters(&index, variables, name_to_id, parameter_types);
    let direct_unsigned = if descending && right >= 0 && !signed {
        let right_u = usize::try_from(right).ok();
        let idx_width =
            unsigned_bounded_index_width(&index, variables, name_to_id, constants, parameter_types);
        match (right_u, idx_width) {
            (Some(r), Some(w)) if window.is_none() || r == 0 => Some((r, index.clone(), w)),
            _ => None,
        }
    } else {
        None
    };
    let index = if left < 0 || right < 0 || signed {
        // Compute the coordinate at its own width, then extend it with its
        // own sign. Both operands of the distance calculation must be signed,
        // including when the authored index is unsigned. Reserve a sign bit
        // for that conversion and a carry bit for their difference.
        let index_width = width_of(&index)?;
        let width = index_width.max(width_of(&boundary)?).checked_add(2)?;
        let value = resize(index, index_width, signed);
        resize(resize(value, width, signed), width, true)
    } else {
        // An index such as `i - 1` wraps when it should be negative. Widen it
        // with its sign to detect a select hanging over the bottom.
        let wide = width_of(&index).is_some_and(|width| width >= 32);
        resize(index, 64, wide)
    };
    let boundary = || boundary.clone();
    let zero = || sv::ir::Expr::Literal("0".to_string());
    let binary = |left, op, right| sv::ir::Expr::Binary {
        left: Box::new(left),
        op,
        right: Box::new(right),
    };
    let select = |condition, then_expr, else_expr| sv::ir::Expr::Mux {
        condition: Box::new(condition),
        then_expr: Box::new(then_expr),
        else_expr: Box::new(else_expr),
    };
    // `above` is the index's distance past the declared bit 0; it is
    // negative when the select hangs over the bottom of the vector.
    let (hangs_over, above, below) = if descending {
        (
            binary(index.clone(), sv::ir::BinaryOp::Lt, boundary()),
            binary(index.clone(), sv::ir::BinaryOp::Sub, boundary()),
            binary(boundary(), sv::ir::BinaryOp::Sub, index),
        )
    } else {
        (
            binary(index.clone(), sv::ir::BinaryOp::Gt, boundary()),
            binary(boundary(), sv::ir::BinaryOp::Sub, index.clone()),
            binary(index, sv::ir::BinaryOp::Sub, boundary()),
        )
    };
    Some(RuntimePosition {
        width,
        vector_width: usize::try_from(left.abs_diff(right)).ok()?.checked_add(1)?,
        up: select(hangs_over.clone(), zero(), above),
        down: select(hangs_over, below, zero()),
        window,
        direct_unsigned,
    })
}

/// Rewrite `v[msb:lsb]` of a packed vector, whose bounds depend on a runtime
/// value, as `(v >> low)[width-1:0]`, where `low` is the bit position of the
/// `lsb` index. Positions outside a four-state vector read as X (IEEE
/// 1800-2023 11.5.1); a two-state vector, or simulation, reads zero.
pub(super) fn runtime_select_as_shift(
    expr: &sv::ir::Expr,
    msb: &sv::ir::ConstExpr,
    lsb: &sv::ir::ConstExpr,
    signed: bool,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
    flat_arrays: bool,
) -> Option<sv::ir::Expr> {
    let position = if let sv::ir::Expr::Ident(name) = expr {
        runtime_select_position(
            name,
            msb,
            lsb,
            variables,
            name_to_id,
            constants,
            parameter_types,
            flat_arrays,
            flat_arrays,
            false,
        )?
    } else {
        let width = sv_expr_natural_width(expr, variables, name_to_id, constants, parameter_types)?;
        runtime_select_position_in_range(
            i128::try_from(width).ok()?.checked_sub(1)?,
            0,
            None,
            false,
            msb,
            lsb,
            variables,
            name_to_id,
            constants,
            parameter_types,
        )?
    };
    // Within an array element, only the element's bits can be selected.
    let vector = match position.window {
        Some(window) => sv::ir::Expr::Select {
            expr: Box::new(expr.clone()),
            msb: sv::ir::ConstExpr::Literal(window.msb.to_string()),
            lsb: sv::ir::ConstExpr::Literal(window.lsb.to_string()),
            signed: false,
        },
        None => expr.clone(),
    };
    fn four_state(
        expr: &sv::ir::Expr,
        variables: &HashMap<SourceVarId, SvVariable>,
        name_to_id: &VariableNames,
    ) -> bool {
        match expr {
            sv::ir::Expr::Ident(name) => name_to_id
                .get(name)
                .and_then(|id| variables.get(id))
                .is_some_and(|variable| variable.is_4state),
            sv::ir::Expr::Select { expr, .. } => four_state(expr, variables, name_to_id),
            _ => true,
        }
    }
    use sv::ir::{BinaryOp, Expr};
    let binary = |left, op, right| Expr::Binary {
        left: Box::new(left),
        op,
        right: Box::new(right),
    };
    let is_four_state = four_state(expr, variables, name_to_id);
    let literal = |n| Expr::Literal(format!("64'd{n}"));
    let cap = |distance: Expr, limit| {
        // Compute the distance at its own width before the unsigned
        // offset arithmetic can change the extension of a signed index.
        let distance = Expr::Concat(vec![distance]);
        Expr::Mux {
            condition: Box::new(binary(distance.clone(), BinaryOp::Gt, literal(limit))),
            then_expr: Box::new(literal(limit)),
            else_expr: Box::new(distance),
        }
    };
    let selected = if let Some((right_u, raw_index, idx_width)) = position.direct_unsigned
        && (right_u <= position.width
            || (right_u <= 8 && right_u.saturating_add(position.vector_width) <= 64))
        && let Some(limit) = right_u.checked_add(position.vector_width)
    {
        let max_idx = (1u128 << idx_width) - 1;
        if is_four_state {
            let need_top_pad = max_idx + (position.width as u128) > (limit as u128);
            let need_cap = max_idx > (limit as u128);
            let mut parts = Vec::with_capacity(3);
            if need_top_pad {
                parts.push(Expr::Literal(format!("{}'bx", position.width)));
            }
            parts.push(vector);
            if right_u > 0 {
                parts.push(Expr::Literal(format!("{right_u}'bx")));
            }
            let padded = if parts.len() == 1 {
                parts.pop().unwrap()
            } else {
                Expr::Concat(parts)
            };
            let offset = if need_cap {
                cap(
                    Expr::Resize {
                        expr: Box::new(raw_index),
                        width: 64,
                        signed: false,
                    },
                    limit,
                )
            } else {
                raw_index
            };
            binary(padded, BinaryOp::Shr, offset)
        } else {
            let padded = if right_u > 0 {
                Expr::Concat(vec![vector, Expr::Literal(format!("{right_u}'b0"))])
            } else {
                vector
            };
            let padded = if position.width > limit {
                Expr::Resize {
                    expr: Box::new(padded),
                    width: position.width,
                    signed: false,
                }
            } else {
                padded
            };
            binary(padded, BinaryOp::Shr, raw_index)
        }
    } else if is_four_state {
        // Bitwise AND/OR masks turn a selected Z into X. Pad each side
        // with one result's worth of X instead. Capping each distance at
        // the last all-X window also handles indices far outside the vector.
        let padding = Expr::Literal(format!("{}'bx", position.width));
        let padded = Expr::Concat(vec![padding.clone(), vector, padding]);
        let start = binary(
            literal(position.width),
            BinaryOp::Sub,
            cap(position.down, position.width),
        );
        let offset = binary(
            start,
            BinaryOp::Add,
            cap(position.up, position.vector_width),
        );
        binary(padded, BinaryOp::Shr, offset)
    } else {
        // Zero-fill the overhang of a two-state selection. Widen before
        // the left shift if the selected range is wider than its source.
        let vector = if position.width > position.vector_width {
            Expr::Resize {
                expr: Box::new(vector),
                width: position.width,
                signed: false,
            }
        } else {
            vector
        };
        let raised = binary(vector, BinaryOp::Shl, position.down);
        binary(raised, BinaryOp::Shr, position.up)
    };
    Some(sv::ir::Expr::Select {
        expr: Box::new(selected),
        msb: sv::ir::ConstExpr::Literal((position.width - 1).to_string()),
        lsb: sv::ir::ConstExpr::Literal("0".to_string()),
        signed,
    })
}

/// The expression of select position `expr`, its calls of system
/// functions that have a constant value, such as the `$clog2(N)` of an
/// element width, replaced by their values (see [`fold_constant_calls`]).
pub(super) fn expr_from_select_position(
    expr: &sv::ir::ConstExpr,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<sv::ir::Expr> {
    expr_from_const_expr(&fold_constant_calls(expr, constants, parameter_types))
}

/// `expr` with each call of a system function that has a constant value,
/// such as the `$clog2(N)` of an element width in a select position,
/// replaced by that value: an `integer` (IEEE 1800-2023 20.8.1).
fn fold_constant_calls(
    expr: &sv::ir::ConstExpr,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> sv::ir::ConstExpr {
    use sv::ir::ConstExpr;
    let fold = |expr: &ConstExpr| Box::new(fold_constant_calls(expr, constants, parameter_types));
    match expr {
        ConstExpr::Literal(_) | ConstExpr::Ident(_) => expr.clone(),
        ConstExpr::Function {
            callee: sv::ir::Callee::System(sv::ir::SystemFunction::Clog2),
            ..
        } => match sv::typecheck::eval_const_expr_with_types(expr, constants, parameter_types) {
            Some(value) => ConstExpr::Literal(value.to_string()),
            None => expr.clone(),
        },
        ConstExpr::Function { .. } => expr.clone(),
        ConstExpr::SelectRange {
            expr,
            msb,
            lsb,
            signed,
        } => ConstExpr::SelectRange {
            expr: fold(expr),
            msb: fold(msb),
            lsb: fold(lsb),
            signed: *signed,
        },
        ConstExpr::Select { expr, bit } => ConstExpr::Select {
            expr: fold(expr),
            bit: fold(bit),
        },
        ConstExpr::Resize {
            expr,
            width,
            signed,
        } => ConstExpr::Resize {
            expr: fold(expr),
            width: *width,
            signed: *signed,
        },
        ConstExpr::Unary { op, expr } => ConstExpr::Unary {
            op: *op,
            expr: fold(expr),
        },
        ConstExpr::Binary { left, op, right } => ConstExpr::Binary {
            left: fold(left),
            op: *op,
            right: fold(right),
        },
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => ConstExpr::Mux {
            condition: fold(condition),
            then_expr: fold(then_expr),
            else_expr: fold(else_expr),
        },
    }
}

pub(super) fn expr_from_const_expr(expr: &sv::ir::ConstExpr) -> Option<sv::ir::Expr> {
    expr_from_const_expr_with_calls(expr, false)
}

/// Reconstruct a select operand, optionally retaining nested runtime calls.
pub(super) fn expr_from_const_expr_with_calls(
    expr: &sv::ir::ConstExpr,
    allow_calls: bool,
) -> Option<sv::ir::Expr> {
    let convert = |expr| expr_from_const_expr_with_calls(expr, allow_calls);
    Some(match expr {
        sv::ir::ConstExpr::Literal(value) => sv::ir::Expr::Literal(value.clone()),
        sv::ir::ConstExpr::Ident(name) => sv::ir::Expr::Ident(name.clone()),
        sv::ir::ConstExpr::SelectRange {
            expr,
            msb,
            lsb,
            signed,
        } => sv::ir::Expr::Select {
            expr: Box::new(convert(expr)?),
            msb: (**msb).clone(),
            lsb: (**lsb).clone(),
            signed: *signed,
        },
        sv::ir::ConstExpr::Select { expr, bit } => sv::ir::Expr::Select {
            expr: Box::new(convert(expr)?),
            msb: (**bit).clone(),
            lsb: (**bit).clone(),
            signed: false,
        },
        sv::ir::ConstExpr::Resize {
            expr,
            width,
            signed,
        } => sv::ir::Expr::Resize {
            expr: Box::new(convert(expr)?),
            width: *width,
            signed: *signed,
        },
        sv::ir::ConstExpr::Function { callee, args, .. } if allow_calls => sv::ir::Expr::Call {
            callee: callee.clone(),
            arg_order: Vec::new(),
            args: args
                .iter()
                .map(|arg| convert(arg).map(Some))
                .collect::<Option<_>>()?,
        },
        sv::ir::ConstExpr::Function { .. } => return None,
        sv::ir::ConstExpr::Unary { op, expr } => sv::ir::Expr::Unary {
            op: *op,
            expr: Box::new(convert(expr)?),
        },
        sv::ir::ConstExpr::Binary { left, op, right } => sv::ir::Expr::Binary {
            left: Box::new(convert(left)?),
            op: *op,
            right: Box::new(convert(right)?),
        },
        sv::ir::ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => sv::ir::Expr::Mux {
            condition: Box::new(convert(condition)?),
            then_expr: Box::new(convert(then_expr)?),
            else_expr: Box::new(convert(else_expr)?),
        },
    })
}

fn is_flattened_packed_array_offset(
    base: &sv::ir::ConstExpr,
    variable_width: usize,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> bool {
    let sv::ir::ConstExpr::Mux { else_expr, .. } = base else {
        return false;
    };
    sv::typecheck::eval_const_expr_with_types(else_expr, constants, parameter_types)
        == i128::try_from(variable_width).ok()
}

pub(super) fn dynamic_packed_element_subselection(
    expr: &sv::ir::Expr,
    msb: &sv::ir::ConstExpr,
    lsb: &sv::ir::ConstExpr,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<(SourceVarId, usize, BitAccess)> {
    let sv::ir::Expr::Ident(name) = expr else {
        return None;
    };
    let id = *name_to_id.get(name)?;
    let variable = variables.get(&id)?;
    let packed_element_width = packed_array_element_width(variable)?;
    let is_dynamic = sv::typecheck::eval_const_expr_with_types(msb, constants, parameter_types)
        .is_none()
        || sv::typecheck::eval_const_expr_with_types(lsb, constants, parameter_types).is_none();
    if !is_dynamic {
        return None;
    }
    // Require the bounds-guarded `Mux { else: variable.width }` shape emitted
    // by multi-dimensional element flattening so a raw user part-select
    // `v[i * W +: W]` or user ternary keeps shift semantics.
    let (base, _) = split_dynamic_array_offset(lsb, constants, parameter_types)?;
    if !is_flattened_packed_array_offset(base, variable.width, constants, parameter_types) {
        return None;
    }
    let (element_width, access) = dynamic_array_selection(
        variable,
        msb,
        lsb,
        packed_element_width,
        constants,
        parameter_types,
    )?;
    Some((id, element_width, access))
}

pub(super) fn dynamic_array_element_subselection(
    expr: &sv::ir::Expr,
    msb: &sv::ir::ConstExpr,
    lsb: &sv::ir::ConstExpr,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<(SourceVarId, usize, BitAccess)> {
    let sv::ir::Expr::Ident(name) = expr else {
        return None;
    };
    let id = *name_to_id.get(name)?;
    let variable = variables.get(&id)?;
    let packed_element_width = unpacked_element_width(variable).filter(|width| *width != 0)?;
    let is_dynamic = sv::typecheck::eval_const_expr_with_types(msb, constants, parameter_types)
        .is_none()
        || sv::typecheck::eval_const_expr_with_types(lsb, constants, parameter_types).is_none();
    if !is_dynamic {
        return None;
    }
    // This is a dynamic bit inside one constant one-bit element, rather
    // than a dynamic element of the whole array. Let the packed lowering
    // retain the checked element window.
    if packed_element_width == 1
        && single_bit_select_window(lsb, variable.width, constants, parameter_types).is_some()
    {
        return None;
    }
    let (element_width, access) = dynamic_array_selection(
        variable,
        msb,
        lsb,
        packed_element_width,
        constants,
        parameter_types,
    )?;
    Some((id, element_width, access))
}

pub(super) fn split_dynamic_array_offset<'a>(
    expr: &'a sv::ir::ConstExpr,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<(&'a sv::ir::ConstExpr, i128)> {
    if sv::typecheck::eval_const_expr_with_types(expr, constants, parameter_types).is_some() {
        return None;
    }
    if let sv::ir::ConstExpr::Binary { left, op, right } = expr
        && *op == sv::ir::BinaryOp::Add
    {
        if let Some(offset) =
            sv::typecheck::eval_const_expr_with_types(right, constants, parameter_types)
            && sv::typecheck::eval_const_expr_with_types(left, constants, parameter_types).is_none()
        {
            return Some((left, offset));
        }
        if let Some(offset) =
            sv::typecheck::eval_const_expr_with_types(left, constants, parameter_types)
            && sv::typecheck::eval_const_expr_with_types(right, constants, parameter_types)
                .is_none()
        {
            return Some((right, offset));
        }
    }
    Some((expr, 0))
}

/// Whether some run-time term of the base steps by whole elements, as a
/// run-time element index does.
fn dynamic_array_base_steps_elements(
    expr: &sv::ir::ConstExpr,
    element_width: i128,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> bool {
    let steps =
        |expr| dynamic_array_base_steps_elements(expr, element_width, constants, parameter_types);
    let constant =
        |expr| sv::typecheck::eval_const_expr_with_types(expr, constants, parameter_types);
    match expr {
        sv::ir::ConstExpr::Binary { left, op, right } => {
            if *op == sv::ir::BinaryOp::Mul {
                let (left_value, right_value) = (constant(left), constant(right));
                if left_value.is_some_and(|value| value > 0 && value % element_width == 0)
                    && right_value.is_none()
                    || right_value.is_some_and(|value| value > 0 && value % element_width == 0)
                        && left_value.is_none()
                {
                    return true;
                }
            }
            steps(left) || steps(right)
        }
        sv::ir::ConstExpr::Mux {
            then_expr,
            else_expr,
            ..
        } => steps(then_expr) || steps(else_expr),
        _ => false,
    }
}

fn dynamic_array_base_has_stride(
    expr: &sv::ir::ConstExpr,
    element_width: i128,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> bool {
    // Every value of the base must be a multiple of the element width: a
    // run-time term without the stride, such as an inner bit index, moves
    // within an element.
    if let Some(value) = sv::typecheck::eval_const_expr_with_types(expr, constants, parameter_types)
    {
        return value % element_width == 0;
    }
    let has_stride =
        |expr| dynamic_array_base_has_stride(expr, element_width, constants, parameter_types);
    match expr {
        sv::ir::ConstExpr::Binary { left, op, right } => match op {
            sv::ir::BinaryOp::Mul => has_stride(left) || has_stride(right),
            sv::ir::BinaryOp::Add | sv::ir::BinaryOp::Sub => has_stride(left) && has_stride(right),
            _ => false,
        },
        sv::ir::ConstExpr::Mux {
            then_expr,
            else_expr,
            ..
        } => has_stride(then_expr) && has_stride(else_expr),
        _ => false,
    }
}

pub(super) fn dynamic_packed_element_lvalue(
    lvalue: &sv::ir::LValue,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<(SourceVarId, usize, sv::ir::ConstExpr, BitAccess)> {
    let sv::ir::LValue::Select {
        name,
        msb,
        lsb,
        array_slice_width: None,
        window: None,
        ..
    } = lvalue
    else {
        return None;
    };
    let id = *name_to_id.get(name)?;
    let variable = variables.get(&id)?;
    let packed_element_width = packed_array_element_width(variable)?;
    let is_dynamic = sv::typecheck::eval_const_expr_with_types(msb, constants, parameter_types)
        .is_none()
        || sv::typecheck::eval_const_expr_with_types(lsb, constants, parameter_types).is_none();
    if !is_dynamic {
        return None;
    }
    let (base, _) = split_dynamic_array_offset(lsb, constants, parameter_types)?;
    if !is_flattened_packed_array_offset(base, variable.width, constants, parameter_types) {
        return None;
    }
    let (element_width, access) = dynamic_array_selection(
        variable,
        msb,
        lsb,
        packed_element_width,
        constants,
        parameter_types,
    )?;
    // Only single-element writes can become a single `RamWritePort` store.
    if access.msb >= element_width {
        return None;
    }
    Some((id, element_width, lsb.clone(), access))
}

pub(super) fn dynamic_array_element_lvalue(
    lvalue: &sv::ir::LValue,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<(SourceVarId, usize, sv::ir::ConstExpr, BitAccess)> {
    let sv::ir::LValue::Select {
        name,
        msb,
        lsb,
        window,
        ..
    } = lvalue
    else {
        return None;
    };
    let id = *name_to_id.get(name)?;
    let variable = variables.get(&id)?;
    let packed_element_width = unpacked_element_width(variable).filter(|width| *width != 0)?;
    if let Some(window) = window
        && !within_element_window(window, msb, lsb, constants, parameter_types)
    {
        return None;
    }
    let is_dynamic = sv::typecheck::eval_const_expr_with_types(msb, constants, parameter_types)
        .is_none()
        || sv::typecheck::eval_const_expr_with_types(lsb, constants, parameter_types).is_none();
    if !is_dynamic {
        return None;
    }
    // This is a dynamic bit inside one constant one-bit element, rather
    // than a dynamic element of the whole array. Let the packed lowering
    // retain the checked element window.
    if packed_element_width == 1
        && single_bit_select_window(lsb, variable.width, constants, parameter_types).is_some()
    {
        return None;
    }
    let (element_width, access) = dynamic_array_selection(
        variable,
        msb,
        lsb,
        packed_element_width,
        constants,
        parameter_types,
    )?;
    Some((id, element_width, lsb.clone(), access))
}

/// A select of one bit of an unpacked array at a run-time position that may
/// move within an element too, such as `mem[addr][i]` in a loop that is not
/// unrolled: the variable, its element width and the flattened position.
/// The analyzer moves a bit select whose inner or outer index is out of
/// range past the whole array, so the position's element is the selected
/// one, or none, and the bit stays in it.
pub(super) fn dynamic_array_bit_lvalue(
    lvalue: &sv::ir::LValue,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<(SourceVarId, usize, sv::ir::ConstExpr)> {
    let sv::ir::LValue::Select {
        name,
        msb,
        lsb,
        array_slice_width: None,
        ..
    } = lvalue
    else {
        return None;
    };
    if msb != lsb
        || sv::typecheck::eval_const_expr_with_types(lsb, constants, parameter_types).is_some()
    {
        return None;
    }
    let id = *name_to_id.get(name)?;
    let variable = variables.get(&id)?;
    if variable.is_unpacked_struct {
        return None;
    }
    let element_width = unpacked_element_width(variable).filter(|width| *width > 1)?;
    Some((id, element_width, lsb.clone()))
}

/// The element index of `offset`, the run-time position of an element of an
/// unpacked array with `element_width`-bit elements, read off the
/// position's own terms. The analyzer builds the position as an index times
/// a stride that is a multiple of the element width, summed over the
/// dimensions and moved past the array when an index is out of range or
/// unknown; each such term gives its index times the stride over the width,
/// so the position need not be divided at run time. `None` when some term
/// does not step by whole elements: the caller then divides.
///
/// The index this gives is in range exactly when the position's quotient
/// is: both come from the same in-range index, and the moved position
/// becomes the element count.
pub(super) fn element_index_position(
    offset: &sv::ir::ConstExpr,
    element_width: usize,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<sv::ir::ConstExpr> {
    use sv::ir::ConstExpr;
    let width = i128::try_from(element_width)
        .ok()
        .filter(|width| *width > 0)?;
    let constant = |expr: &ConstExpr| {
        sv::typecheck::eval_const_expr_with_types(expr, constants, parameter_types)
    };
    let whole = |value: i128| (value >= 0 && value % width == 0).then_some(value / width);
    if let Some(value) = constant(offset) {
        return whole(value).map(|index| ConstExpr::Literal(index.to_string()));
    }
    let index = |expr: &ConstExpr| {
        element_index_position(expr, element_width, constants, parameter_types).map(Box::new)
    };
    match offset {
        ConstExpr::Binary { left, op, right } => match op {
            sv::ir::BinaryOp::Mul => {
                let (scaled, stride) = match (constant(left), constant(right)) {
                    (None, Some(stride)) => (left, stride),
                    (Some(stride), None) => (right, stride),
                    _ => return None,
                };
                let steps = whole(stride)?;
                Some(if steps == 1 {
                    (**scaled).clone()
                } else {
                    ConstExpr::Binary {
                        left: scaled.clone(),
                        op: sv::ir::BinaryOp::Mul,
                        right: Box::new(ConstExpr::Literal(steps.to_string())),
                    }
                })
            }
            sv::ir::BinaryOp::Add | sv::ir::BinaryOp::Sub => Some(ConstExpr::Binary {
                left: index(left)?,
                op: *op,
                right: index(right)?,
            }),
            _ => None,
        },
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => Some(ConstExpr::Mux {
            condition: condition.clone(),
            then_expr: index(then_expr)?,
            else_expr: index(else_expr)?,
        }),
        _ => None,
    }
}

pub(super) fn lower_dynamic_array_element_index_slt(
    offset: &sv::ir::ConstExpr,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
    arena: &mut SLTNodeArena<SourceVarId>,
    element_width: usize,
) -> Option<(celox_slt::NodeId, HashSet<VarAtomBase<SourceVarId>>)> {
    let index = (element_width > 1)
        .then(|| element_index_position(offset, element_width, constants, parameter_types))
        .flatten();
    let offset_expr =
        expr_from_select_position(index.as_ref().unwrap_or(offset), constants, parameter_types)?;
    let (offset, sources) = lower_expr_with_context(
        &offset_expr,
        variables,
        name_to_id,
        constants,
        parameter_types,
        arena,
        None,
        None,
    )?;
    let element_index = if index.is_some() {
        // As wide as the quotient it replaces.
        let width = celox_slt::get_width(offset, arena).max(64);
        coerce_node_width(arena, offset, Some(width), false).ok()?
    } else if element_width == 1 {
        offset
    } else {
        let divisor = arena
            .alloc(SLTNode::Constant(
                BigUint::from(element_width),
                BigUint::default(),
                64,
                false,
            ))
            .ok()?;
        arena
            .alloc(SLTNode::Binary(offset, BinaryOp::DivU, divisor))
            .ok()?
    };
    Some((element_index, sources))
}

fn same_pure_slt_node<A: std::hash::Hash + Eq + Clone>(
    arena: &SLTNodeArena<A>,
    a: NodeId,
    b: NodeId,
    depth: usize,
) -> bool {
    if a == b {
        return true;
    }
    if depth == 0 {
        return false;
    }
    match (arena.get(a), arena.get(b)) {
        (
            SLTNode::Input {
                variable: va,
                access: aa,
                index: ia,
                signed: sa,
            },
            SLTNode::Input {
                variable: vb,
                access: ab,
                index: ib,
                signed: sb,
            },
        ) => va == vb && aa == ab && sa == sb && ia.is_empty() && ib.is_empty(),
        (SLTNode::Constant(va, ma, wa, sa), SLTNode::Constant(vb, mb, wb, sb)) => {
            va == vb && ma == mb && wa == wb && sa == sb
        }
        (SLTNode::Unary(oa, xa), SLTNode::Unary(ob, xb)) => {
            oa == ob && same_pure_slt_node(arena, *xa, *xb, depth - 1)
        }
        (
            SLTNode::Slice {
                expr: ea,
                access: aa,
            },
            SLTNode::Slice {
                expr: eb,
                access: ab,
            },
        ) => aa == ab && same_pure_slt_node(arena, *ea, *eb, depth - 1),
        (SLTNode::Binary(la, oa, ra), SLTNode::Binary(lb, ob, rb)) => {
            oa == ob
                && same_pure_slt_node(arena, *la, *lb, depth - 1)
                && same_pure_slt_node(arena, *ra, *rb, depth - 1)
        }
        (SLTNode::Concat(pa), SLTNode::Concat(pb)) => {
            pa.len() == pb.len()
                && pa.iter().zip(pb).all(|(&(na, wa), &(nb, wb))| {
                    wa == wb && same_pure_slt_node(arena, na, nb, depth - 1)
                })
        }
        _ => false,
    }
}

fn peel_zero_ext_slt<A: std::hash::Hash + Eq + Clone>(
    arena: &SLTNodeArena<A>,
    mut node: NodeId,
) -> NodeId {
    for _ in 0..8 {
        match arena.get(node) {
            SLTNode::Unary(UnaryOp::Ident, inner)
                if arena.node_width(node) == arena.node_width(*inner) =>
            {
                node = *inner;
            }
            SLTNode::Concat(parts) if parts.len() >= 2 => {
                let first_non_zero = parts.iter().position(|&(part, _)| {
                    !matches!(
                        arena.get(part),
                        SLTNode::Constant(val, mask, ..) if val.bits() == 0 && mask.bits() == 0
                    )
                });
                if let Some(idx) = first_non_zero
                    && idx + 1 == parts.len()
                {
                    node = parts[idx].0;
                    continue;
                }
                break;
            }
            _ => break,
        }
    }
    node
}

fn const_known_u64_slt<A: std::hash::Hash + Eq + Clone>(
    arena: &SLTNodeArena<A>,
    node: NodeId,
) -> Option<u64> {
    const_known_u64_slt_bounded(arena, node, 16)
}

fn const_known_u64_slt_bounded<A: std::hash::Hash + Eq + Clone>(
    arena: &SLTNodeArena<A>,
    node: NodeId,
    depth: usize,
) -> Option<u64> {
    if depth == 0 {
        return None;
    }
    let width = arena.node_width(node)?;
    if width == 0 || width > 64 {
        return None;
    }
    let keep = if width == 64 {
        u64::MAX
    } else {
        (1u64 << width) - 1
    };
    let val = match arena.get(node) {
        SLTNode::Constant(val, mask, _, _) => {
            if mask.bits() != 0 {
                return None;
            }
            let digits = val.to_u64_digits();
            match digits.as_slice() {
                [] => 0,
                [d] => *d,
                _ => return None,
            }
        }
        SLTNode::Unary(UnaryOp::Ident | UnaryOp::ToTwoState, inner) => {
            const_known_u64_slt_bounded(arena, *inner, depth - 1)?
        }
        SLTNode::Slice { expr, access } => {
            const_known_u64_slt_bounded(arena, *expr, depth - 1)?.checked_shr(access.lsb as u32)?
        }
        SLTNode::Concat(parts) => {
            let mut acc = 0u64;
            let mut shift = 0usize;
            for &(part, pw) in parts.iter().rev() {
                if pw > 64 || shift + pw > 64 {
                    return None;
                }
                let pv = const_known_u64_slt_bounded(arena, part, depth - 1)?;
                let pmask = if pw == 64 { u64::MAX } else { (1u64 << pw) - 1 };
                acc |= (pv & pmask) << shift;
                shift += pw;
            }
            acc
        }
        SLTNode::Binary(l, op, r) => {
            let lv = const_known_u64_slt_bounded(arena, *l, depth - 1)?;
            let rv = const_known_u64_slt_bounded(arena, *r, depth - 1)?;
            match op {
                BinaryOp::Add => lv.wrapping_add(rv),
                BinaryOp::Sub => lv.wrapping_sub(rv),
                BinaryOp::Mul => lv.wrapping_mul(rv),
                BinaryOp::DivU if rv != 0 => lv / rv,
                BinaryOp::RemU if rv != 0 => lv % rv,
                BinaryOp::And => lv & rv,
                BinaryOp::Or => lv | rv,
                BinaryOp::Xor => lv ^ rv,
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(val & keep)
}

fn peel_index_wrappers_slt<A: std::hash::Hash + Eq + Clone>(
    arena: &SLTNodeArena<A>,
    mut node: NodeId,
) -> NodeId {
    for _ in 0..12 {
        match arena.get(node) {
            SLTNode::Unary(UnaryOp::Ident, inner)
                if arena.node_width(node) == arena.node_width(*inner) =>
            {
                node = *inner;
            }
            SLTNode::Concat(parts) if parts.len() >= 2 => {
                let first_non_zero = parts.iter().position(|&(part, _)| {
                    !matches!(
                        arena.get(part),
                        SLTNode::Constant(val, mask, ..) if val.bits() == 0 && mask.bits() == 0
                    )
                });
                if let Some(idx) = first_non_zero
                    && idx + 1 == parts.len()
                {
                    node = parts[idx].0;
                    continue;
                }
                break;
            }
            SLTNode::Binary(l, BinaryOp::Add, r) => {
                if const_known_u64_slt(arena, *l) == Some(0)
                    && arena.node_width(*r) == arena.node_width(node)
                {
                    node = *r;
                } else if const_known_u64_slt(arena, *r) == Some(0)
                    && arena.node_width(*l) == arena.node_width(node)
                {
                    node = *l;
                } else {
                    break;
                }
            }
            SLTNode::Binary(l, BinaryOp::Mul, r) => {
                if const_known_u64_slt(arena, *l) == Some(1)
                    && arena.node_width(*r) == arena.node_width(node)
                {
                    node = *r;
                } else if const_known_u64_slt(arena, *r) == Some(1)
                    && arena.node_width(*l) == arena.node_width(node)
                {
                    node = *l;
                } else {
                    break;
                }
            }
            SLTNode::Binary(l, BinaryOp::DivU, r)
                if const_known_u64_slt(arena, *r) == Some(1)
                    && arena.node_width(*l) == arena.node_width(node) =>
            {
                node = *l;
            }
            _ => break,
        }
    }
    node
}

/// Simplify a bounds-checked 1D unpacked array index produced by
/// `flatten_variable_select` directly into a two-state address calculation
/// guarded by the pre-extension index's knownness (`EqCase(inner, ToTwoState(inner))`).
///
/// Matches:
/// `Mux((x >= lo) && (x <= hi), hi - x [or x - lo], invalid)` where `x` is an
/// unsigned zero-extension of `inner` (`1 <= width(inner) <= 63`),
/// `lo <= hi`, `hi - lo < element_count`, and `invalid >= element_count`.
///
/// Exact four-state equivalence:
/// - If `inner` has any X/Z bit: original `x >= lo` and `x <= hi` are X,
///   `cond` is X, `then_expr` has unknown bits (all-X for subtraction, or
///   `inner`'s X/Z bits for identity), and `invalid` is a known constant, so
///   the merged mux always contains unknown bits and the outer `known` check
///   evaluates to 0 (`valid = 0, safe_index = 0`).
/// - If `inner` is fully known: `inner === ToTwoState(inner)` and `x` is
///   non-negative, so checking `lo <= x_64 <= hi` and computing the offset in
///   two-state 64-bit arithmetic yields the exact same `(safe_index, valid)`.
fn try_simplify_guarded_array_index_slt<A: std::hash::Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    index: NodeId,
    element_count: usize,
) -> Option<(NodeId, NodeId)> {
    let element_count_u64 = u64::try_from(element_count).ok()?;
    if element_count_u64 == 0 {
        return None;
    }
    let root = peel_index_wrappers_slt(arena, index);
    let SLTNode::Mux {
        mut cond,
        then_expr,
        else_expr,
    } = *arena.get(root)
    else {
        return None;
    };
    while let SLTNode::Unary(UnaryOp::Ident | UnaryOp::Or, inner) = *arena.get(cond) {
        cond = inner;
    }
    let invalid = const_known_u64_slt(arena, else_expr)?;
    if invalid < element_count_u64 {
        return None;
    }
    let SLTNode::Binary(left_cmp, BinaryOp::LogicAnd, right_cmp) = *arena.get(cond) else {
        return None;
    };
    let parse_bounds = |a: NodeId, b: NodeId| -> Option<(NodeId, usize, u64, u64)> {
        let SLTNode::Binary(x1, op_lo @ (BinaryOp::GeU | BinaryOp::GeS), lo_node) = *arena.get(a)
        else {
            return None;
        };
        let SLTNode::Binary(x2, op_hi @ (BinaryOp::LeU | BinaryOp::LeS), hi_node) = *arena.get(b)
        else {
            return None;
        };
        let cmp_w = arena.node_width(x1)?;
        if arena.node_width(x2) != Some(cmp_w) || cmp_w == 0 || cmp_w > 64 {
            return None;
        }
        let inner = peel_zero_ext_slt(arena, x1);
        if !same_pure_slt_node(arena, peel_zero_ext_slt(arena, x2), inner, 8) {
            return None;
        }
        let inner_w = arena.node_width(inner)?;
        if !(1..=63).contains(&inner_w) {
            return None;
        }
        let lo = const_known_u64_slt(arena, lo_node)?;
        let hi = const_known_u64_slt(arena, hi_node)?;
        if lo > hi || hi - lo >= element_count_u64 {
            return None;
        }
        if matches!(op_lo, BinaryOp::GeS) || matches!(op_hi, BinaryOp::LeS) {
            // Signed comparisons require strictly zero-extended x and
            // non-negative bounds within the comparison width.
            if inner_w >= cmp_w || u128::from(hi) >= (1u128 << (cmp_w - 1)) {
                return None;
            }
        }
        Some((inner, inner_w, lo, hi))
    };
    let (inner, inner_w, lo, hi) =
        parse_bounds(left_cmp, right_cmp).or_else(|| parse_bounds(right_cmp, left_cmp))?;

    let then_w = arena.node_width(then_expr)?;
    if then_w == 0 || then_w > 64 || u128::from(hi) >= (1u128 << then_w) {
        return None;
    }
    let then_core = peel_index_wrappers_slt(arena, then_expr);
    let descending = match *arena.get(then_core) {
        SLTNode::Binary(base_node, BinaryOp::Sub, sub_rhs)
            if const_known_u64_slt(arena, base_node) == Some(hi)
                && arena.node_width(sub_rhs) == Some(then_w)
                && same_pure_slt_node(arena, peel_zero_ext_slt(arena, sub_rhs), inner, 8) =>
        {
            true
        }
        SLTNode::Binary(sub_lhs, BinaryOp::Sub, base_node)
            if const_known_u64_slt(arena, base_node) == Some(lo)
                && arena.node_width(sub_lhs) == Some(then_w)
                && same_pure_slt_node(arena, peel_zero_ext_slt(arena, sub_lhs), inner, 8) =>
        {
            false
        }
        _ if lo == 0
            && same_pure_slt_node(arena, peel_zero_ext_slt(arena, then_core), inner, 8) =>
        {
            false
        }
        _ => return None,
    };

    let inner_2s = arena
        .alloc(SLTNode::Unary(UnaryOp::ToTwoState, inner))
        .ok()?;
    let known = arena
        .alloc(SLTNode::Binary(inner, BinaryOp::EqCase, inner_2s))
        .ok()?;
    let x_64 = coerce_node_width(arena, inner_2s, Some(64), false).ok()?;
    let max_inner = (1u128 << inner_w) - 1;
    let mut valid = known;
    if lo > 0 {
        let lo_64 = arena
            .alloc(SLTNode::Constant(
                BigUint::from(lo),
                BigUint::default(),
                64,
                false,
            ))
            .ok()?;
        let ge = arena
            .alloc(SLTNode::Binary(x_64, BinaryOp::GeU, lo_64))
            .ok()?;
        valid = arena
            .alloc(SLTNode::Binary(valid, BinaryOp::LogicAnd, ge))
            .ok()?;
    }
    if u128::from(hi) < max_inner {
        let hi_64 = arena
            .alloc(SLTNode::Constant(
                BigUint::from(hi),
                BigUint::default(),
                64,
                false,
            ))
            .ok()?;
        let le = arena
            .alloc(SLTNode::Binary(x_64, BinaryOp::LeU, hi_64))
            .ok()?;
        valid = arena
            .alloc(SLTNode::Binary(valid, BinaryOp::LogicAnd, le))
            .ok()?;
    }
    let pos_64 = if descending {
        let hi_64 = arena
            .alloc(SLTNode::Constant(
                BigUint::from(hi),
                BigUint::default(),
                64,
                false,
            ))
            .ok()?;
        arena
            .alloc(SLTNode::Binary(hi_64, BinaryOp::Sub, x_64))
            .ok()?
    } else if lo == 0 {
        x_64
    } else {
        let lo_64 = arena
            .alloc(SLTNode::Constant(
                BigUint::from(lo),
                BigUint::default(),
                64,
                false,
            ))
            .ok()?;
        arena
            .alloc(SLTNode::Binary(x_64, BinaryOp::Sub, lo_64))
            .ok()?
    };
    let zero = arena
        .alloc(SLTNode::Constant(
            BigUint::default(),
            BigUint::default(),
            64,
            false,
        ))
        .ok()?;
    let safe_index = arena
        .alloc(SLTNode::Mux {
            cond: valid,
            then_expr: pos_64,
            else_expr: zero,
        })
        .ok()?;
    Some((safe_index, valid))
}

pub(super) fn dynamic_array_index_guard_slt<A: std::hash::Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    index: NodeId,
    element_count: usize,
) -> Option<(NodeId, NodeId)> {
    if let Some(simplified) = try_simplify_guarded_array_index_slt(arena, index, element_count) {
        return Some(simplified);
    }
    let element_count = BigUint::from(element_count);
    let two_state_index = arena
        .alloc(SLTNode::Unary(UnaryOp::ToTwoState, index))
        .ok()?;
    let known = arena
        .alloc(SLTNode::Binary(index, BinaryOp::EqCase, two_state_index))
        .ok()?;
    let bound = arena
        .alloc(SLTNode::Constant(
            element_count,
            BigUint::default(),
            64,
            false,
        ))
        .ok()?;
    // When `known` is 1, `two_state_index == index`; when `known` is 0,
    // `known && in_range` is 0 regardless of `in_range`. Using the two-state
    // projection keeps the range check, `valid`, and `safe_index` mask-free.
    let in_range = arena
        .alloc(SLTNode::Binary(two_state_index, BinaryOp::LtU, bound))
        .ok()?;
    let valid = arena
        .alloc(SLTNode::Binary(known, BinaryOp::LogicAnd, in_range))
        .ok()?;
    let zero = arena
        .alloc(SLTNode::Constant(
            BigUint::default(),
            BigUint::default(),
            64,
            false,
        ))
        .ok()?;
    let safe_index = arena
        .alloc(SLTNode::Mux {
            cond: valid,
            then_expr: two_state_index,
            else_expr: zero,
        })
        .ok()?;
    Some((safe_index, valid))
}

pub(super) fn guard_dynamic_array_read_slt<A: std::hash::Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    valid: NodeId,
    value: NodeId,
    value_width: usize,
    is_4state: bool,
) -> Option<NodeId> {
    let unknown_mask = if is_4state {
        (BigUint::from(1u8) << value_width) - BigUint::from(1u8)
    } else {
        BigUint::default()
    };
    // An invalid index reads X: both the value and the mask bit are set
    // (IEEE 1800-2023 7.4.6).
    let unknown = arena
        .alloc(SLTNode::Constant(
            unknown_mask.clone(),
            unknown_mask,
            value_width,
            false,
        ))
        .ok()?;
    arena
        .alloc(SLTNode::Mux {
            cond: valid,
            then_expr: value,
            else_expr: unknown,
        })
        .ok()
}

/// `expr` with each constant select of a packed vector variable that lies
/// partly or wholly outside the vector replaced by the bits it reads: those
/// outside read as X, or 0 for a two-state value (IEEE 1800-2023 11.5.1).
/// Such a select can arise where a loop is unrolled, as in the branch of
/// `(i != N - 1) ? v[i + 1] : 1'b1` that the last iteration does not take.
/// With `enumerate`, a select of a vector variable whose position one small
/// run-time variable decides is also replaced, by the choice of the constant
/// selects at its values (see [`enumerated_select`]) where that costs less
/// than shifting the vector. `None` when `expr` has none.
pub(super) fn out_of_range_constant_selects(
    expr: &sv::ir::Expr,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
    four_state: bool,
    enumerate: bool,
) -> Option<sv::ir::Expr> {
    use sv::ir::Expr;
    traversal::rewrite(expr, four_state, |expr, four_state, replacement| {
        let Expr::Select {
            expr: expr_of_select,
            msb,
            lsb,
            signed,
        } = expr
        else {
            unreachable!("select callback")
        };
        let inner = expr_of_select;
        if enumerate
            && let Expr::Ident(name) = &**inner
            && let Some(variable) = name_to_id.get(name).and_then(|id| variables.get(id))
            && let Some(choice) = enumerated_select(
                variable,
                msb,
                lsb,
                None,
                variables,
                name_to_id,
                constants,
                parameter_types,
                four_state,
            )
            && !(choice.cases.len() >= 8
                && dynamic_packed_element_subselection(
                    inner,
                    msb,
                    lsb,
                    variables,
                    name_to_id,
                    constants,
                    parameter_types,
                )
                .is_some())
            && enumeration_pays(
                choice.cases.len(),
                usize::try_from(choice.cases[0].msb.abs_diff(choice.cases[0].lsb)).ok()? + 1,
                variable.width,
            )
        {
            let literal = |value: i128| sv::ir::ConstExpr::Literal(value.to_string());
            let select = |case: &EnumeratedCase| Expr::Select {
                expr: inner.clone(),
                msb: literal(case.msb),
                lsb: literal(case.lsb),
                signed: *signed,
            };
            let (last, rest) = choice.cases.split_last()?;
            let mut chosen = select(last);
            for case in rest.iter().rev() {
                chosen = Expr::Mux {
                    condition: Box::new(Expr::Binary {
                        left: Box::new(choice.selector.clone()),
                        op: sv::ir::BinaryOp::Eq,
                        right: Box::new(Expr::Literal(format!(
                            "{}'d{}",
                            choice.selector_width, case.value
                        ))),
                    }),
                    then_expr: Box::new(select(case)),
                    else_expr: Box::new(chosen),
                };
            }
            // The constant selects past the vector read as the rest does.
            return Some(
                out_of_range_constant_selects(
                    &chosen,
                    variables,
                    name_to_id,
                    constants,
                    parameter_types,
                    four_state,
                    false,
                )
                .unwrap_or(chosen),
            );
        }
        if let Expr::Ident(name) = &**inner
            && let Some(variable) = name_to_id.get(name).and_then(|id| variables.get(id))
            && let Some(msb) =
                sv::typecheck::eval_const_expr_with_types(msb, constants, parameter_types)
            && let Some(lsb) =
                sv::typecheck::eval_const_expr_with_types(lsb, constants, parameter_types)
            && let (Some(left), Some(right)) = (
                packed_index_position(variable, msb),
                packed_index_position(variable, lsb),
            )
        {
            let (low, high) = (left.min(right), left.max(right));
            let width = i128::try_from(variable.width).ok()?;
            if low >= 0 && high < width {
                return None;
            }
            let fill = if four_state && variable.is_4state {
                'x'
            } else {
                '0'
            };
            let fill = |bits: i128| Expr::Literal(format!("{bits}'b{fill}"));
            // Unpacked arrays already use flat bit positions here.
            let index = |position: i128| match (
                variable.array_dims.as_slice(),
                variable.packed_ranges.as_slice(),
            ) {
                ([], [(left, right)]) if left >= right => position + right,
                ([], [(_, right)]) => right - position,
                _ => position,
            };
            let literal = |value: i128| sv::ir::ConstExpr::Literal(value.to_string());
            // Most significant part first.
            let mut parts = Vec::new();
            if high >= width {
                parts.push(fill(high - width.max(low) + 1));
            }
            if high >= 0 && low < width {
                parts.push(Expr::Select {
                    expr: inner.clone(),
                    msb: literal(index(high.min(width - 1))),
                    lsb: literal(index(low.max(0))),
                    signed: *signed,
                });
            }
            if low < 0 {
                parts.push(fill(high.min(-1) - low + 1));
            }
            return Some(assembled(parts, high - low + 1, *signed));
        }
        let inner = replacement;
        let base = inner.as_ref().unwrap_or(&**expr_of_select);
        // A select of a subexpression, such as `a[1][i + 4]` once `a[1]`
        // is a part of `a`, counts from bit 0 of the subexpression.
        if !matches!(base, Expr::Ident(_))
            && let Some(msb) =
                sv::typecheck::eval_const_expr_with_types(msb, constants, parameter_types)
            && let Some(lsb) =
                sv::typecheck::eval_const_expr_with_types(lsb, constants, parameter_types)
            && let Some(width) =
                sv_expr_natural_width(base, variables, name_to_id, constants, parameter_types)
            && let Ok(width) = i128::try_from(width)
            && (msb.min(lsb) < 0 || msb.max(lsb) >= width)
        {
            let (low, high) = (msb.min(lsb), msb.max(lsb));
            let unknown = four_state && base_is_four_state(base, variables, name_to_id);
            let fill = if unknown { 'x' } else { '0' };
            let fill = |bits: i128| Expr::Literal(format!("{bits}'b{fill}"));
            let literal = |value: i128| sv::ir::ConstExpr::Literal(value.to_string());
            let mut parts = Vec::new();
            if high >= width {
                parts.push(fill(high - width.max(low) + 1));
            }
            if high >= 0 && low < width {
                parts.push(Expr::Select {
                    expr: Box::new(base.clone()),
                    msb: literal(high.min(width - 1)),
                    lsb: literal(low.max(0)),
                    signed: *signed,
                });
            }
            if low < 0 {
                parts.push(fill(high.min(-1) - low + 1));
            }
            return Some(assembled(parts, high - low + 1, *signed));
        }
        // A run-time index may read past a vector too, as in
        // `data[addr[i + 1]]`.
        let bound = |bound: &sv::ir::ConstExpr| {
            out_of_range_index_selects(
                bound,
                variables,
                name_to_id,
                constants,
                parameter_types,
                four_state,
            )
        };
        let (new_msb, new_lsb) = (bound(msb), bound(lsb));
        if inner.is_none() && new_msb.is_none() && new_lsb.is_none() {
            return None;
        }
        Some(Expr::Select {
            expr: Box::new(inner.unwrap_or_else(|| (**expr_of_select).clone())),
            msb: new_msb.unwrap_or_else(|| msb.clone()),
            lsb: new_lsb.unwrap_or_else(|| lsb.clone()),
            signed: *signed,
        })
    })
}

/// The concatenation of `parts`, `width` bits, with the signedness of the
/// select they replace (IEEE 1800-2023 11.8.1).
fn assembled(parts: Vec<sv::ir::Expr>, width: i128, signed: bool) -> sv::ir::Expr {
    let concat = sv::ir::Expr::Concat(parts);
    if !signed {
        return concat;
    }
    sv::ir::Expr::Select {
        expr: Box::new(concat),
        msb: sv::ir::ConstExpr::Literal((width - 1).to_string()),
        lsb: sv::ir::ConstExpr::Literal("0".into()),
        signed: true,
    }
}

/// Index expression `expr` with each constant select of a packed vector
/// variable that lies partly or wholly outside the vector replaced by the
/// bits it reads: those outside read X, or 0 for a two-state value (IEEE
/// 1800-2023 11.5.1). `None` when it has none.
fn out_of_range_index_selects(
    expr: &sv::ir::ConstExpr,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
    four_state: bool,
) -> Option<sv::ir::ConstExpr> {
    use sv::ir::ConstExpr;
    let rewrite = |expr: &ConstExpr| {
        out_of_range_index_selects(
            expr,
            variables,
            name_to_id,
            constants,
            parameter_types,
            four_state,
        )
    };
    let rewrite_all = |exprs: &[&ConstExpr]| -> Option<Vec<ConstExpr>> {
        let rewritten: Vec<_> = exprs.iter().map(|expr| rewrite(expr)).collect();
        rewritten.iter().any(Option::is_some).then(|| {
            rewritten
                .into_iter()
                .zip(exprs)
                .map(|(rewritten, expr)| rewritten.unwrap_or_else(|| (*expr).clone()))
                .collect()
        })
    };
    // The bits that a select of `[msb:lsb]` of variable `base` reads when
    // they lie wholly outside it.
    let outside = |base: &ConstExpr, msb: &ConstExpr, lsb: &ConstExpr, signed: bool| {
        let ConstExpr::Ident(name) = base else {
            return None;
        };
        let variable = name_to_id.get(name).and_then(|id| variables.get(id))?;
        if !variable.array_dims.is_empty() {
            return None;
        }
        let msb = sv::typecheck::eval_const_expr_with_types(msb, constants, parameter_types)?;
        let lsb = sv::typecheck::eval_const_expr_with_types(lsb, constants, parameter_types)?;
        let left = packed_index_position(variable, msb)?;
        let right = packed_index_position(variable, lsb)?;
        let width = i128::try_from(variable.width).ok()?;
        let (low, high) = (left.min(right), left.max(right));
        if low >= 0 && high < width {
            return None;
        }
        let fill = if four_state && variable.is_4state {
            'x'
        } else {
            '0'
        };
        let bits = usize::try_from(high - low + 1).ok()?;
        // Bit `k` of the select is the vector's bit at position `low + k`;
        // those inside the vector keep their value, the others read `fill`.
        let (inside_low, inside_high) = (low.max(0), high.min(width - 1));
        let fill_bits = (low..=high)
            .rev()
            .map(|position| {
                if (inside_low..=inside_high).contains(&position) {
                    '0'
                } else {
                    fill
                }
            })
            .collect::<String>();
        let fill_bits = ConstExpr::Literal(format!("{bits}'b{fill_bits}"));
        let value = if inside_low > inside_high {
            fill_bits
        } else {
            // The declared index of bit position `position`.
            let index = |position: i128| match variable.packed_ranges.as_slice() {
                [(left, right)] if left >= right => position + right,
                [(_, right)] => right - position,
                _ => position,
            };
            let literal = |value: i128| Box::new(ConstExpr::Literal(value.to_string()));
            let inside = ConstExpr::Binary {
                left: Box::new(ConstExpr::Resize {
                    expr: Box::new(ConstExpr::SelectRange {
                        expr: Box::new(base.clone()),
                        msb: literal(index(inside_high)),
                        lsb: literal(index(inside_low)),
                        signed: false,
                    }),
                    width: bits,
                    signed: false,
                }),
                op: sv::ir::BinaryOp::Shl,
                right: literal(inside_low - low),
            };
            // An unknown bit ORed with 0 stays unknown (11.4.8).
            if fill == '0' {
                inside
            } else {
                ConstExpr::Binary {
                    left: Box::new(inside),
                    op: sv::ir::BinaryOp::BitOr,
                    right: Box::new(fill_bits),
                }
            }
        };
        Some(if signed {
            ConstExpr::Resize {
                expr: Box::new(value),
                width: bits,
                signed: true,
            }
        } else {
            value
        })
    };
    match expr {
        ConstExpr::Literal(_) | ConstExpr::Ident(_) => None,
        ConstExpr::Select { expr, bit } => outside(expr, bit, bit, false).or_else(|| {
            rewrite_all(&[expr, bit]).map(|mut operands| {
                let bit = operands.pop().expect("two operands");
                let expr = operands.pop().expect("two operands");
                ConstExpr::Select {
                    expr: Box::new(expr),
                    bit: Box::new(bit),
                }
            })
        }),
        ConstExpr::SelectRange {
            expr,
            msb,
            lsb,
            signed,
        } => outside(expr, msb, lsb, *signed).or_else(|| {
            rewrite_all(&[expr, msb, lsb]).map(|mut operands| {
                let lsb = operands.pop().expect("three operands");
                let msb = operands.pop().expect("three operands");
                let expr = operands.pop().expect("three operands");
                ConstExpr::SelectRange {
                    expr: Box::new(expr),
                    msb: Box::new(msb),
                    lsb: Box::new(lsb),
                    signed: *signed,
                }
            })
        }),
        ConstExpr::Resize {
            expr,
            width,
            signed,
        } => rewrite(expr).map(|expr| ConstExpr::Resize {
            expr: Box::new(expr),
            width: *width,
            signed: *signed,
        }),
        ConstExpr::Function { callee, args, site } => rewrite_all(&args.iter().collect::<Vec<_>>())
            .map(|args| ConstExpr::Function {
                callee: callee.clone(),
                args,
                site: *site,
            }),
        ConstExpr::Unary { op, expr } => rewrite(expr).map(|expr| ConstExpr::Unary {
            op: *op,
            expr: Box::new(expr),
        }),
        ConstExpr::Binary { left, op, right } => rewrite_all(&[left, right]).map(|mut operands| {
            let right = operands.pop().expect("two operands");
            let left = operands.pop().expect("two operands");
            ConstExpr::Binary {
                left: Box::new(left),
                op: *op,
                right: Box::new(right),
            }
        }),
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => rewrite_all(&[condition, then_expr, else_expr]).map(|mut operands| {
            let else_expr = operands.pop().expect("three operands");
            let then_expr = operands.pop().expect("three operands");
            let condition = operands.pop().expect("three operands");
            ConstExpr::Mux {
                condition: Box::new(condition),
                then_expr: Box::new(then_expr),
                else_expr: Box::new(else_expr),
            }
        }),
    }
}

/// Whether the vectors `expr` reads are four-state: an unknown bit past a
/// subexpression reads as X only where its bits can be X.
fn base_is_four_state(
    expr: &sv::ir::Expr,
    variables: &HashMap<SourceVarId, SvVariable>,
    name_to_id: &VariableNames,
) -> bool {
    use sv::ir::Expr;
    let any = |exprs: &[&Expr]| {
        exprs
            .iter()
            .any(|expr| base_is_four_state(expr, variables, name_to_id))
    };
    match expr {
        Expr::Ident(name) => name_to_id
            .get(name)
            .and_then(|id| variables.get(id))
            .is_some_and(|variable| variable.is_4state),
        // A conversion to two states, such as a cast to `bit`, reads no X.
        Expr::Unary {
            op: sv::ir::UnaryOp::ToTwoState,
            ..
        } => false,
        Expr::Literal(text) => text
            .chars()
            .any(|digit| matches!(digit, 'x' | 'X' | 'z' | 'Z' | '?')),
        Expr::Select { expr, .. } | Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => {
            base_is_four_state(expr, variables, name_to_id)
        }
        Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => {
            any(&parts.iter().collect::<Vec<_>>())
        }
        Expr::Binary { left, right, .. } => any(&[left, right]),
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => any(&[condition, then_expr, else_expr]),
        Expr::Inside { .. } | Expr::Call { .. } => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sv::ir::{BinaryOp, ConstExpr};

    #[test]
    fn element_write_respects_the_selected_column_window() {
        let id = SourceVarId(0);
        let mut array = SvVariable::temporary("data".to_owned(), 2 * 5 * 8, false, true);
        array.array_dims = vec![2, 5];
        let mut variables = HashMap::default();
        variables.insert(id, array);
        let mut names = VariableNames::default();
        names.insert("data".to_owned(), id);
        let row = ConstExpr::Binary {
            left: Box::new(ConstExpr::Ident("i".to_owned())),
            op: BinaryOp::Mul,
            right: Box::new(ConstExpr::Literal("40".to_owned())),
        };
        let bound = |offset: usize| ConstExpr::Binary {
            left: Box::new(row.clone()),
            op: BinaryOp::Add,
            right: Box::new(ConstExpr::Literal(offset.to_string())),
        };
        // The same flattened positions describe data[i][0][13:10]
        // and data[i][1][5:2]. Only the latter is a whole in-bounds write.
        let select = |at| {
            let lhs = sv::ir::LValue::Select {
                name: "data".to_owned(),
                msb: bound(13),
                lsb: bound(10),
                window: Some(sv::ir::SelectWindow {
                    lsb: 0,
                    msb: 7,
                    at: Some(Box::new(at)),
                }),
                array_slice_width: None,
                array_slice_reversed: false,
            };
            dynamic_array_element_lvalue(
                &lhs,
                &variables,
                &names,
                &HashMap::default(),
                &HashMap::default(),
            )
            .map(|(_, width, _, access)| (width, access))
        };
        assert_eq!(select(row.clone()), None);
        assert_eq!(select(bound(8)), Some((8, BitAccess::new(2, 5))));
        assert_eq!(select(bound(4)), None);
    }

    #[test]
    fn constant_column_is_part_of_the_element_index_only_with_a_row_stride() {
        let mut array = SvVariable::temporary("data".to_owned(), 2 * 5 * 8, false, true);
        array.array_dims = vec![2, 5];
        let select = |stride: usize, low: usize, high: usize| {
            let bound = |offset: usize| ConstExpr::Binary {
                left: Box::new(ConstExpr::Binary {
                    left: Box::new(ConstExpr::Ident("i".to_owned())),
                    op: BinaryOp::Mul,
                    right: Box::new(ConstExpr::Literal(stride.to_string())),
                }),
                op: BinaryOp::Add,
                right: Box::new(ConstExpr::Literal(offset.to_string())),
            };
            dynamic_array_selection(
                &array,
                &bound(high),
                &bound(low),
                8,
                &HashMap::default(),
                &HashMap::default(),
            )
        };
        // data[i][4][5:2]
        assert_eq!(select(40, 34, 37), Some((8, BitAccess::new(2, 5))));
        // A three-column slice of a five-column row.
        assert_eq!(select(40, 8, 31), Some((40, BitAccess::new(8, 31))));
        assert_eq!(select(40, 9, 32), None);
        assert_eq!(select(40, 8, 30), None);
        assert_eq!(select(8, 8, 31), None);
        // A packed select crossing an element or escaping the entire row
        // must still go through the normal out-of-range handling.
        assert_eq!(select(40, 30, 33), None);
        assert_eq!(select(40, 40, 43), None);
        assert_eq!(select(8, 10, 13), None);
    }

    #[test]
    fn runtime_select_as_shift_uses_direct_shift_for_bounded_unsigned_indices() {
        let mut variables = HashMap::default();
        let mut names = VariableNames::default();
        let mut add_var = |id: u32, name: &str, width: usize, range: (i128, i128), signed: bool| {
            let mut v = SvVariable::temporary(name.to_owned(), width, signed, true);
            v.packed_ranges = vec![range];
            variables.insert(SourceVarId(id), v);
            names.insert(name.to_owned(), SourceVarId(id));
        };
        add_var(0, "vec32", 32, (31, 0), false);
        add_var(1, "vec31_lsb1", 31, (31, 1), false);
        add_var(2, "vec32_asc", 32, (0, 31), false);
        add_var(3, "idx5", 5, (4, 0), false);
        add_var(4, "idx6", 6, (5, 0), false);
        add_var(5, "sidx5", 5, (4, 0), true);

        let constants = HashMap::default();
        let params = HashMap::default();
        let lower = |vec_name: &str, bound: &ConstExpr| {
            runtime_select_as_shift(
                &sv::ir::Expr::Ident(vec_name.to_owned()),
                bound,
                bound,
                false,
                &variables,
                &names,
                &constants,
                &params,
                false,
            )
            .expect("shift lowering")
        };

        // 1) In-bounds 5-bit unsigned index into [31:0]: direct `vec32 >> idx5`, no X padding or cap.
        let idx5 = ConstExpr::Ident("idx5".to_owned());
        assert_eq!(
            lower("vec32", &idx5),
            sv::ir::Expr::Select {
                expr: Box::new(sv::ir::Expr::Binary {
                    left: Box::new(sv::ir::Expr::Ident("vec32".to_owned())),
                    op: BinaryOp::Shr,
                    right: Box::new(sv::ir::Expr::Ident("idx5".to_owned())),
                }),
                msb: ConstExpr::Literal("0".to_owned()),
                lsb: ConstExpr::Literal("0".to_owned()),
                signed: false,
            }
        );

        // 2) 5-bit unsigned index into [31:1]: bottom-padded `{vec31_lsb1, 1'bx} >> idx5`, no cap/mux.
        assert_eq!(
            lower("vec31_lsb1", &idx5),
            sv::ir::Expr::Select {
                expr: Box::new(sv::ir::Expr::Binary {
                    left: Box::new(sv::ir::Expr::Concat(vec![
                        sv::ir::Expr::Ident("vec31_lsb1".to_owned()),
                        sv::ir::Expr::Literal("1'bx".to_owned()),
                    ])),
                    op: BinaryOp::Shr,
                    right: Box::new(sv::ir::Expr::Ident("idx5".to_owned())),
                }),
                msb: ConstExpr::Literal("0".to_owned()),
                lsb: ConstExpr::Literal("0".to_owned()),
                signed: false,
            }
        );

        // 3) 6-bit unsigned index into [31:0]: top-padded `{1'bx, vec32}` with single cap, no low pad.
        let idx6 = ConstExpr::Ident("idx6".to_owned());
        let sv::ir::Expr::Select { expr: shifted6, .. } = lower("vec32", &idx6) else {
            panic!("expected Select");
        };
        let sv::ir::Expr::Binary {
            left: padded6,
            op: BinaryOp::Shr,
            right: offset6,
        } = *shifted6
        else {
            panic!("expected Shr");
        };
        assert_eq!(
            *padded6,
            sv::ir::Expr::Concat(vec![
                sv::ir::Expr::Literal("1'bx".to_owned()),
                sv::ir::Expr::Ident("vec32".to_owned()),
            ])
        );
        assert!(matches!(*offset6, sv::ir::Expr::Mux { .. }));

        // 4) Signed index, ascending vector, and wrapping subtraction must keep full two-sided padding.
        for (vec_name, bound) in [
            ("vec32", ConstExpr::Ident("sidx5".to_owned())),
            ("vec32_asc", idx5.clone()),
            (
                "vec32",
                ConstExpr::Binary {
                    left: Box::new(idx5),
                    op: BinaryOp::Sub,
                    right: Box::new(ConstExpr::Literal("1".to_owned())),
                },
            ),
        ] {
            let sv::ir::Expr::Select { expr: shifted, .. } = lower(vec_name, &bound) else {
                panic!("expected Select");
            };
            let sv::ir::Expr::Binary { left: padded, .. } = *shifted else {
                panic!("expected Shr");
            };
            let sv::ir::Expr::Concat(parts) = *padded else {
                panic!("expected two-sided padded Concat for {vec_name}");
            };
            assert_eq!(parts.len(), 3, "expected both top and bottom X padding");
        }
    }
}
