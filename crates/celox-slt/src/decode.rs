//! Reduce priority mux chains over mutually exclusive two-state selector values.
mod decision;
mod lut_popcount;
mod one_hot;
mod slice_eq;
mod state_table;
use crate::{
    HashMap, HashSet, NodeId, SLTNode, SLTNodeArena, SLTNodeFactsError, canon, lower::bound_signed,
};
use celox_design::{BinaryOp, BitAccess, UnaryOp};
use num_traits::{ToPrimitive, Zero};
use std::hash::Hash;

#[derive(Copy, Clone)]
struct Row {
    selector: NodeId,
    label: u64,
    predicate: NodeId,
    value: NodeId,
    tail: NodeId,
}

fn row<A: Clone + Eq + Hash>(arena: &SLTNodeArena<A>, node: NodeId) -> Option<Row> {
    let SLTNode::Mux {
        cond,
        then_expr,
        else_expr,
    } = *arena.get(node)
    else {
        return None;
    };
    if arena.node_width(then_expr) != arena.node_width(else_expr) {
        return None;
    }
    let (selector, _, label) = literal_comparison(arena, cond)?;
    Some(Row {
        selector,
        label,
        predicate: cond,
        value: then_expr,
        tail: else_expr,
    })
}

fn boolean_child<A: Clone + Eq + Hash>(arena: &SLTNodeArena<A>, node: NodeId) -> Option<NodeId> {
    match *arena.get(node) {
        SLTNode::Unary(UnaryOp::Ident | UnaryOp::ToTwoState | UnaryOp::Or, child)
            if arena.node_width(child) == Some(1) =>
        {
            Some(child)
        }
        _ => None,
    }
}

/// An equality test on a scalar input and a known constant of its width.
/// A wildcard comparison is exact only when the right operand has no wildcard bits.
pub(super) fn exact_label<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    predicate: NodeId,
) -> Option<(NodeId, BinaryOp, u64)> {
    let test = literal_comparison(arena, predicate)?;
    matches!(arena.get(test.0), SLTNode::Input { index, .. } if index.is_empty()).then_some(test)
}

/// Like [`exact_label`], also accepting a bit-slice of a scalar input (such as
/// `ex_bop[11:0] == 12'h340`) when the slice lies within the input's width.
pub(super) fn exact_label_or_slice<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    predicate: NodeId,
) -> Option<(NodeId, BinaryOp, u64)> {
    let test = literal_comparison(arena, predicate)?;
    let ok = match arena.get(test.0) {
        SLTNode::Input { index, .. } => index.is_empty(),
        SLTNode::Slice { expr, access } => {
            matches!(arena.get(*expr), SLTNode::Input { index, .. } if index.is_empty())
                && access.msb < crate::get_width(*expr, arena)
        }
        _ => false,
    };
    ok.then_some(test)
}

fn literal_comparison<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    mut predicate: NodeId,
) -> Option<(NodeId, BinaryOp, u64)> {
    while let Some(inner) = boolean_child(arena, predicate) {
        predicate = inner;
    }
    let SLTNode::Binary(left, op @ (BinaryOp::Eq | BinaryOp::EqCase | BinaryOp::EqWildcard), right) =
        *arena.get(predicate)
    else {
        return None;
    };
    let (selector, literal) =
        if op != BinaryOp::EqWildcard && matches!(arena.get(left), SLTNode::Constant(..)) {
            (right, left)
        } else {
            (left, right)
        };
    let SLTNode::Constant(bits, mask, width, _) = arena.get(literal) else {
        return None;
    };
    if !mask.is_zero() || !(1..=64).contains(width) || arena.node_width(selector) != Some(*width) {
        return None;
    }
    let label = bits.to_u64()?;
    if *width < 64 && label >= (1u64 << width) {
        return None;
    }
    Some((selector, op, label))
}

/// Match unique labels using one masked comparison or one immediate bitmap.
fn compact_membership<A: Clone + Eq + Hash>(
    arena: &mut SLTNodeArena<A>,
    selector: NodeId,
    labels: impl ExactSizeIterator<Item = u64> + Clone,
) -> Result<Option<NodeId>, SLTNodeFactsError> {
    let first = labels.clone().next().expect("nonempty decode group");
    let width = crate::get_width(selector, arena);
    let varying = labels.clone().fold(0, |diff, value| diff | (first ^ value));
    // Distinct labels exhaust all assignments to the varying bits.
    if 1usize.checked_shl(varying.count_ones()) == Some(labels.len()) {
        let mask = (u64::MAX >> (64 - width)) & !varying;
        if mask == 0 {
            return arena
                .alloc(SLTNode::Constant(1u8.into(), 0u8.into(), 1, false))
                .map(Some);
        }
        let literal = arena.alloc(SLTNode::Constant(
            (first & mask).into(),
            0u8.into(),
            width,
            false,
        ))?;
        let mask = arena.alloc(SLTNode::Constant(mask.into(), 0u8.into(), width, false))?;
        let masked = arena.alloc(SLTNode::Binary(selector, BinaryOp::And, mask))?;
        return arena
            .alloc(SLTNode::Binary(masked, BinaryOp::Eq, literal))
            .map(Some);
    }
    if width <= 6 && labels.len() > 2 {
        let table_width = 1usize << width;
        let bits = labels.fold(0u64, |bits, value| bits | (1u64 << value));
        let table = arena.alloc(SLTNode::Constant(
            bits.into(),
            0u8.into(),
            table_width,
            false,
        ))?;
        let shifted = arena.alloc(SLTNode::Binary(table, BinaryOp::Shr, selector))?;
        return arena
            .alloc(SLTNode::Slice {
                expr: shifted,
                access: BitAccess::new(0, 0),
            })
            .map(Some);
    }
    Ok(None)
}

fn membership<A: Clone + Eq + Hash>(
    arena: &mut SLTNodeArena<A>,
    selector: NodeId,
    labels: &[(u64, NodeId)],
) -> Result<NodeId, SLTNodeFactsError> {
    let (_, predicate) = labels[0];
    if labels.len() == 1 {
        return Ok(predicate);
    }
    if let Some(test) = compact_membership(arena, selector, labels.iter().map(|&(label, _)| label))?
    {
        return Ok(test);
    }
    any(arena, labels.iter().map(|&(_, node)| node).collect())
}

fn any<A: Clone + Eq + Hash>(
    arena: &mut SLTNodeArena<A>,
    mut conditions: Vec<NodeId>,
) -> Result<NodeId, SLTNodeFactsError> {
    while conditions.len() > 1 {
        let mut next = Vec::with_capacity(conditions.len().div_ceil(2));
        for pair in conditions.chunks(2) {
            next.push(if let [a, b] = *pair {
                arena.alloc(SLTNode::Binary(a, BinaryOp::Or, b))?
            } else {
                pair[0]
            });
        }
        conditions = next;
    }
    Ok(conditions[0])
}

// Even with two-state storage, an expression can introduce unknown bits.
// A bit-select tree is equivalent to exact comparisons only for a known address.
pub(super) fn known_selector<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    selector: NodeId,
) -> bool {
    let mut pending = vec![selector];
    let mut seen = HashSet::default();
    while let Some(node) = pending.pop() {
        if !seen.insert(node) {
            continue;
        }
        match arena.get(node) {
            SLTNode::Input { index, .. } if index.is_empty() => {}
            SLTNode::Constant(_, mask, ..) if mask.is_zero() => {}
            SLTNode::Unary(UnaryOp::ToTwoState, _) | SLTNode::Binary(_, BinaryOp::EqCase, _) => {}
            SLTNode::Slice { expr, access } if access.msb < crate::get_width(*expr, arena) => {
                pending.push(*expr)
            }
            n @ (SLTNode::Concat(_)
            | SLTNode::Mux { .. }
            | SLTNode::Binary(_, BinaryOp::Eq | BinaryOp::And | BinaryOp::Or, _)
            | SLTNode::Unary(
                UnaryOp::Ident | UnaryOp::BitNot | UnaryOp::LogicNot | UnaryOp::Or,
                _,
            )) => pending.extend(canon::operands(n)),
            _ => return false,
        }
    }
    true
}

/// Read a dense bank of scalar inputs by the bits of its selector. Missing
/// addresses use the original default, including its uninitialized bits.
fn input_bank<A: Clone + Eq + Hash>(
    arena: &mut SLTNodeArena<A>,
    selector: NodeId,
    groups: &[(NodeId, Vec<(u64, NodeId)>)],
    default: NodeId,
) -> Result<Option<NodeId>, SLTNodeFactsError> {
    let width = crate::get_width(selector, arena);
    if !(3..=8).contains(&width) || groups.len() < 8 {
        return Ok(None);
    }
    let entries = 1usize << width;
    let is_scalar_input =
        |node| matches!(arena.get(node), SLTNode::Input { index, .. } if index.is_empty());
    // All arms have the result width. A scalar read from two-state storage
    // and a literal with a zero mask already have their converted payload.
    let bank_value = |value| match *arena.get(value) {
        SLTNode::Unary(UnaryOp::ToTwoState, inner)
            if is_scalar_input(inner)
                || matches!(arena.get(inner), SLTNode::Constant(_, mask, ..) if mask.is_zero()) =>
        {
            inner
        }
        _ => value,
    };
    // Limit table growth for sparse decodes and keep value grouping for
    // cases dominated by repeated constants.
    let scalar_inputs = groups
        .iter()
        .filter(|(value, _)| is_scalar_input(bank_value(*value)))
        .count();
    if scalar_inputs < 8
        || scalar_inputs < groups.len().div_ceil(2)
        || groups.iter().map(|(_, labels)| labels.len()).sum::<usize>() < entries / 2
    {
        return Ok(None);
    }
    if !known_selector(arena, selector) {
        return Ok(None);
    }
    let mut values = vec![bank_value(default); entries];
    for (value, labels) in groups {
        let value = bank_value(*value);
        for &(label, _) in labels {
            values[label as usize] = value;
        }
    }
    for bit in 0..width {
        let cond = arena.alloc(SLTNode::Slice {
            expr: selector,
            access: BitAccess::new(bit, bit),
        })?;
        for i in 0..values.len() / 2 {
            let (low, high) = (values[2 * i], values[2 * i + 1]);
            values[i] = if low == high {
                low
            } else {
                arena.alloc(SLTNode::Mux {
                    cond,
                    then_expr: high,
                    else_expr: low,
                })?
            };
        }
        values.truncate(values.len() / 2);
    }
    Ok(Some(values[0]))
}

fn reduce_chain<A: Clone + Eq + Hash>(
    arena: &mut SLTNodeArena<A>,
    node: NodeId,
    selector: NodeId,
    rows: &HashMap<NodeId, Row>,
    interior: &HashSet<NodeId>,
    mapped: impl Fn(&NodeId) -> NodeId,
) -> Result<Option<NodeId>, SLTNodeFactsError> {
    let mut cursor = node;
    let mut seen = HashSet::default();
    let mut groups = Vec::<(NodeId, Vec<(u64, NodeId)>)>::new();
    let mut indices = HashMap::default();
    let mut count = 0;
    loop {
        let row = rows[&cursor];
        count += 1;
        if seen.insert(row.label) {
            let value = mapped(&row.value);
            let i = *indices.entry(value).or_insert_with(|| {
                groups.push((value, Vec::new()));
                groups.len() - 1
            });
            groups[i].1.push((row.label, row.predicate));
        }
        cursor = row.tail;
        if !interior.contains(&cursor) {
            break;
        }
    }
    let mut result = mapped(&cursor);
    if let Some(bank) = input_bank(arena, selector, &groups, result)?
        && bound_signed(bank, arena) == bound_signed(node, arena)
    {
        return Ok(Some(bank));
    }
    if !matches!(arena.get(selector), SLTNode::Input { index, .. } if index.is_empty()) {
        return Ok(None);
    }
    // Keep small constant tables recognizable as a whole by later lowering.
    // Grouping their rows separately can cost more than the original decode.
    let width = crate::get_width(selector, arena);
    if width <= 6
        && crate::get_width(result, arena) <= (64 >> width)
        && matches!(arena.get(result), SLTNode::Constant(..))
        && groups
            .iter()
            .all(|(value, _)| matches!(arena.get(*value), SLTNode::Constant(..)))
    {
        return Ok(None);
    }
    if let Some(table) = state_table::tabulate(arena, selector, &groups, result, node)? {
        return Ok(Some(table));
    }
    groups.retain(|(v, _)| *v != result);
    if groups.len() == count {
        return Ok(None);
    }
    for (value, labels) in groups.into_iter().rev() {
        let cond = membership(arena, selector, &labels)?;
        result = arena.alloc(SLTNode::Mux {
            cond,
            then_expr: value,
            else_expr: result,
        })?;
    }
    // The replacement may have exposed a signed arm by removing the last mux.
    Ok((!canon::signed_register(arena, result)
        && bound_signed(node, arena) == bound_signed(result, arena))
    .then_some(result))
}

/// Rank candidate branch guards so simple inputs/slices win over compound tests.
pub(super) fn guard_cost_rank<A: Clone + Eq + Hash>(arena: &SLTNodeArena<A>, node: NodeId) -> u8 {
    match arena.get(node) {
        SLTNode::Input { index, .. } if index.is_empty() => 0,
        SLTNode::Slice { expr, .. } if matches!(arena.get(*expr), SLTNode::Input { index, .. } if index.is_empty()) => {
            1
        }
        SLTNode::Unary(
            UnaryOp::Ident | UnaryOp::ToTwoState | UnaryOp::BitNot | UnaryOp::LogicNot,
            inner,
        ) => guard_cost_rank(arena, *inner).saturating_add(1),
        _ => 4,
    }
}

/// True if `node` is a cheap known two-state 1-bit guard suitable as a branch
/// condition (a scalar input, slice of an input, negation, or small conjunction
/// / constant comparison over cheap operands).
pub(super) fn is_cheap_guard<A: Clone + Eq + Hash>(arena: &SLTNodeArena<A>, node: NodeId) -> bool {
    fn check<A: Clone + Eq + Hash>(arena: &SLTNodeArena<A>, node: NodeId, depth: usize) -> bool {
        if depth == 0 {
            return false;
        }
        match arena.get(node) {
            SLTNode::Input { index, .. } => index.is_empty(),
            SLTNode::Constant(_, mask, ..) => mask.is_zero(),
            SLTNode::Slice { expr, access } => {
                access.msb < crate::get_width(*expr, arena) && check(arena, *expr, depth - 1)
            }
            SLTNode::Unary(
                UnaryOp::Ident
                | UnaryOp::ToTwoState
                | UnaryOp::BitNot
                | UnaryOp::LogicNot
                | UnaryOp::Or,
                inner,
            ) => check(arena, *inner, depth - 1),
            SLTNode::Binary(
                lhs,
                BinaryOp::And
                | BinaryOp::LogicAnd
                | BinaryOp::Eq
                | BinaryOp::EqCase
                | BinaryOp::Ne
                | BinaryOp::NeCase,
                rhs,
            ) => check(arena, *lhs, depth - 1) && check(arena, *rhs, depth - 1),
            _ => false,
        }
    }
    arena.node_width(node) == Some(1) && known_selector(arena, node) && check(arena, node, 4)
}

/// Bounded check for whether `root`'s DAG contains at least `min_nodes` unique
/// non-trivial (non-constant, non-scalar-input) SLT nodes.
pub(super) fn subtree_nontrivial_at_least<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    root: NodeId,
    min_nodes: usize,
) -> bool {
    let mut seen = HashSet::default();
    let mut stack = vec![root];
    let mut count = 0usize;
    while let Some(node) = stack.pop() {
        if !seen.insert(node) {
            continue;
        }
        match arena.get(node) {
            SLTNode::Constant(..) => continue,
            SLTNode::Input { index, .. } if index.is_empty() => continue,
            _ => {
                count += 1;
                if count >= min_nodes {
                    return true;
                }
                stack.extend(canon::operands(arena.get(node)));
            }
        }
    }
    false
}

/// Rewrite `{W{cond}} & decoded_mux` (or `cond & decoded_mux` for 1-bit) into
/// `Mux(cond, decoded_mux, 0)` so `SLTToSIRLowerer` can emit a single branch
/// around the decoded switch/mux tree when `cond` is false.
fn guard_decoded_mux_and<A: Clone + Eq + Hash>(
    arena: &mut SLTNodeArena<A>,
    candidate: NodeId,
    orig_lhs: NodeId,
    orig_rhs: NodeId,
    uses: &HashMap<NodeId, usize>,
    decoded_muxes: &HashSet<NodeId>,
    maybe_unknown: &HashSet<NodeId>,
) -> Result<Option<NodeId>, SLTNodeFactsError> {
    let SLTNode::Binary(lhs, BinaryOp::And, rhs) = *arena.get(candidate) else {
        return Ok(None);
    };
    let Some(width) = arena.node_width(candidate) else {
        return Ok(None);
    };
    if width == 0 || arena.node_width(lhs) != Some(width) || arena.node_width(rhs) != Some(width) {
        return Ok(None);
    }
    for (mask_side, data_side, orig_data) in [(lhs, rhs, orig_rhs), (rhs, lhs, orig_lhs)] {
        if mask_side == data_side
            || uses.get(&orig_data).copied().unwrap_or(0) != 1
            || !decoded_muxes.contains(&data_side)
            || maybe_unknown.contains(&orig_data)
        {
            continue;
        }
        let cond = if width == 1 {
            Some((mask_side, true))
        } else {
            one_hot::replicated_mask_bit(arena, mask_side, width)
        };
        let Some((bit, positive)) = cond else {
            continue;
        };
        if !known_selector(arena, bit) {
            continue;
        }
        let zero = arena.alloc(SLTNode::Constant(0u8.into(), 0u8.into(), width, false))?;
        let (then_expr, else_expr) = if positive {
            (data_side, zero)
        } else {
            (zero, data_side)
        };
        let mux = arena.alloc(SLTNode::Mux {
            cond: bit,
            then_expr,
            else_expr,
        })?;
        if !canon::signed_register(arena, mux)
            && bound_signed(mux, arena) == bound_signed(candidate, arena)
        {
            return Ok(Some(mux));
        }
    }
    Ok(None)
}

/// Group equal-valued arms and balance dense scalar-input selections. Call
/// only for two-state storage: masking a differing selector bit would hide X/Z.
pub fn reduce_two_state_decodes<'a, A: Clone + Eq + Hash>(
    arena: &mut SLTNodeArena<A>,
    roots: impl IntoIterator<Item = &'a mut NodeId>,
) -> Result<(), SLTNodeFactsError> {
    let roots: Vec<_> = roots.into_iter().collect();
    let mut pending: Vec<_> = roots.iter().map(|n| **n).collect();
    let mut uses = HashMap::<NodeId, usize>::default();
    let mut order = Vec::new();
    let mut rows = HashMap::default();
    let mut disjunctions = HashSet::default();
    let mut or_nodes = HashSet::default();
    let mut interior_or = HashSet::default();
    let mut and_nodes = HashSet::default();
    let mut interior_and = HashSet::default();
    let mut reduce_and_nodes = HashSet::default();
    let mut pop4_concat_nodes = HashSet::default();
    while let Some(n) = pending.pop() {
        let uses = uses.entry(n).or_default();
        *uses += 1;
        if *uses > 1 {
            continue;
        }
        order.push(n);
        if let SLTNode::Mux { cond, .. } = *arena.get(n)
            && let Some(disjunction) = decision::disjunction(arena, cond)
        {
            disjunctions.insert(disjunction);
        }
        if let SLTNode::Binary(lhs, BinaryOp::Or | BinaryOp::LogicOr, rhs) = *arena.get(n) {
            or_nodes.insert(n);
            if one_hot::is_or_node(arena, lhs) || decision::disjunction(arena, lhs).is_some() {
                interior_or.insert(lhs);
            }
            if one_hot::is_or_node(arena, rhs) || decision::disjunction(arena, rhs).is_some() {
                interior_or.insert(rhs);
            }
        }
        if let SLTNode::Binary(lhs, BinaryOp::And | BinaryOp::LogicAnd, rhs) = *arena.get(n)
            && arena.node_width(n) == Some(1)
            && arena.node_width(lhs) == Some(1)
            && arena.node_width(rhs) == Some(1)
        {
            and_nodes.insert(n);
            if matches!(
                arena.get(lhs),
                SLTNode::Binary(_, BinaryOp::And | BinaryOp::LogicAnd, _)
            ) {
                interior_and.insert(lhs);
            }
            if matches!(
                arena.get(rhs),
                SLTNode::Binary(_, BinaryOp::And | BinaryOp::LogicAnd, _)
            ) {
                interior_and.insert(rhs);
            }
        }
        if let SLTNode::Unary(UnaryOp::And, inner) = *arena.get(n)
            && matches!(arena.get(inner), SLTNode::Concat(parts) if parts.len() >= 2)
        {
            reduce_and_nodes.insert(n);
        }
        if let SLTNode::Concat(parts) = arena.get(n)
            && parts
                .windows(3)
                .any(|w| w[0].1 == 1 && w[1].1 == 1 && w[2].1 == 1)
        {
            pop4_concat_nodes.insert(n);
        }
        if let Some(r) = row(arena, n) {
            rows.insert(n, r);
        }
        pending.extend(canon::operands(arena.get(n)));
    }
    // Visit each private chain once. A shared suffix is an independent value.
    let interior: HashSet<_> = rows
        .values()
        .filter(|r| {
            uses[&r.tail] == 1 && rows.get(&r.tail).is_some_and(|t| r.selector == t.selector)
        })
        .map(|r| r.tail)
        .collect();
    // Visit maximal OR-tree roots (skip single-use interior OR nodes).
    let one_hot_roots: HashSet<_> = or_nodes
        .into_iter()
        .filter(|n| !interior_or.contains(n) || uses[n] > 1)
        .collect();
    // Visit maximal 1-bit AND-tree roots (skip single-use interior AND nodes).
    let slice_eq_roots: HashSet<_> = and_nodes
        .into_iter()
        .filter(|n| !interior_and.contains(n) || uses[n] > 1)
        .chain(reduce_and_nodes)
        .collect();
    // Any maximal 1-bit OR root is also a candidate for decision compaction.
    for &n in &one_hot_roots {
        if arena.node_width(n) == Some(1) {
            disjunctions.insert(n);
        }
    }
    if interior.is_empty()
        && disjunctions.is_empty()
        && one_hot_roots.is_empty()
        && slice_eq_roots.is_empty()
        && pop4_concat_nodes.is_empty()
    {
        return Ok(());
    }
    // Arena operands precede their users, so replacements propagate in one pass.
    order.sort_unstable();
    let mut changed = HashMap::default();
    let mut decoded_muxes = HashSet::default();
    let mut impure = HashSet::default();
    let mut maybe_unknown = HashSet::default();
    for node in order {
        let children = canon::operands(arena.get(node));
        if matches!(
            arena.get(node),
            SLTNode::ForFold { .. }
                | SLTNode::ForFoldGroup { .. }
                | SLTNode::Capture { .. }
                | SLTNode::Binary(
                    _,
                    BinaryOp::DivS | BinaryOp::DivU | BinaryOp::RemS | BinaryOp::RemU,
                    _
                )
        ) || children.iter().any(|c| impure.contains(c))
        {
            impure.insert(node);
        }
        if !matches!(arena.get(node), SLTNode::Unary(UnaryOp::ToTwoState, _))
            && (matches!(arena.get(node), SLTNode::Constant(_, mask, ..) if !mask.is_zero())
                || matches!(arena.get(node), SLTNode::Input { index, .. } if !index.is_empty())
                || matches!(arena.get(node), SLTNode::Unary(UnaryOp::FromPlanes, _))
                || matches!(
                    arena.get(node),
                    SLTNode::Binary(_, BinaryOp::EqWildcard | BinaryOp::NeWildcard, _)
                )
                || children.iter().any(|c| maybe_unknown.contains(c)))
        {
            maybe_unknown.insert(node);
        }
        let mapped = |id: &NodeId| changed.get(id).copied().unwrap_or(*id);
        let mut replacement = None;
        if !impure.contains(&node)
            && !interior.contains(&node)
            && let Some(head) = rows.get(&node)
            && interior.contains(&head.tail)
        {
            replacement = reduce_chain(arena, node, head.selector, &rows, &interior, mapped)?;
            if let Some(rewritten) = replacement
                && matches!(arena.get(rewritten), SLTNode::Mux { .. })
            {
                decoded_muxes.insert(rewritten);
            }
        }
        if replacement.is_none()
            && children.iter().any(|c| changed.contains_key(c))
            && let Some(expr) = canon::map_expression(arena.get(node), mapped)
        {
            replacement = Some(arena.alloc(expr)?);
        }
        if !impure.contains(&node)
            && !maybe_unknown.contains(&node)
            && slice_eq_roots.contains(&node)
        {
            let candidate = replacement.unwrap_or(node);
            if let Some(coalesced) = slice_eq::reduce(arena, candidate, &uses)?
                && !canon::signed_register(arena, coalesced)
                && bound_signed(coalesced, arena) == bound_signed(node, arena)
            {
                replacement = Some(coalesced);
            }
        }
        let mut known_from_lut_popcount = false;
        if !impure.contains(&node) && pop4_concat_nodes.contains(&node) {
            let candidate = replacement.unwrap_or(node);
            if let Some(folded) = lut_popcount::reduce(arena, candidate, &maybe_unknown)?
                && !canon::signed_register(arena, folded)
                && bound_signed(folded, arena) == bound_signed(node, arena)
            {
                known_from_lut_popcount =
                    matches!(arena.get(folded), SLTNode::Unary(UnaryOp::PopCount, _));
                replacement = Some(folded);
            }
        }
        if !impure.contains(&node) && disjunctions.contains(&node) {
            let candidate = replacement.unwrap_or(node);
            if let Some(rewritten) = decision::reduce(arena, candidate, &uses)?
                && !canon::signed_register(arena, rewritten)
                && bound_signed(rewritten, arena) == bound_signed(node, arena)
            {
                replacement = Some(rewritten);
            }
        }
        if !impure.contains(&node) && one_hot_roots.contains(&node) {
            let candidate = replacement.unwrap_or(node);
            if let Some(rewritten) = one_hot::reduce(arena, candidate, &uses)? {
                replacement = Some(rewritten);
                if matches!(arena.get(rewritten), SLTNode::Mux { .. }) {
                    decoded_muxes.insert(rewritten);
                }
            } else if !maybe_unknown.contains(&node)
                && let Some(guarded) = one_hot::factor_common_guard(arena, candidate, &uses)?
            {
                replacement = Some(guarded);
                decoded_muxes.insert(guarded);
            }
        }
        if !impure.contains(&node)
            && let SLTNode::Binary(orig_lhs, BinaryOp::And, orig_rhs) = *arena.get(node)
        {
            let candidate = replacement.unwrap_or(node);
            if let Some(guarded) = guard_decoded_mux_and(
                arena,
                candidate,
                orig_lhs,
                orig_rhs,
                &uses,
                &decoded_muxes,
                &maybe_unknown,
            )? {
                replacement = Some(guarded);
                decoded_muxes.insert(guarded);
            }
        }
        let result = replacement.unwrap_or(node);
        match *arena.get(node) {
            SLTNode::Unary(UnaryOp::Ident | UnaryOp::ToTwoState, inner)
                if uses.get(&inner).copied().unwrap_or(0) == 1
                    && decoded_muxes.contains(&mapped(&inner)) =>
            {
                decoded_muxes.insert(result);
            }
            SLTNode::Slice { expr, access }
                if uses.get(&expr).copied().unwrap_or(0) == 1
                    && access.lsb == 0
                    && arena.node_width(expr) == Some(access.msb + 1)
                    && decoded_muxes.contains(&mapped(&expr)) =>
            {
                decoded_muxes.insert(result);
            }
            _ => {}
        }
        if let Some(result) = replacement
            && result != node
        {
            let orig_uses = uses.get(&node).copied().unwrap_or(1);
            *uses.entry(result).or_default() += orig_uses;
            if maybe_unknown.contains(&node) && !known_from_lut_popcount {
                maybe_unknown.insert(result);
            }
            changed.insert(node, result);
        }
    }
    for root in roots {
        if let Some(&n) = changed.get(root) {
            *root = n;
        }
    }
    Ok(())
}
