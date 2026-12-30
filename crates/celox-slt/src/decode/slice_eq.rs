//! Coalesce conjunctions of contiguous slice equalities into wider comparisons.
//!
//! RTL frequently splits a wide equality into smaller slices for synthesis
//! timing (for example `assign eq[i] = a[i*4 +: 4] == b[i*4 +: 4]; ... &eq`),
//! or tests adjacent bitfields against constants (`a[1:0] == 2'b11 && a[6:2] == 5'b01100`).
//! In two-state simulation these conjunctions are equivalent to a single wider
//! comparison over the merged contiguous bit range.

use crate::{HashMap, NodeId, SLTNode, SLTNodeArena, SLTNodeFactsError};
use celox_design::{BinaryOp, BitAccess, UnaryOp};
use num_bigint::BigUint;
use num_traits::Zero;
use std::hash::Hash;

const MAX_FLATTEN_LEAVES: usize = 64;

#[derive(Clone, PartialEq, Eq)]
enum SliceBase<A> {
    Input(A),
    Expr(NodeId),
}

#[derive(Clone)]
struct SliceRef<A> {
    base: SliceBase<A>,
    access: BitAccess,
}

enum EqLeaf<A> {
    VarVar { lhs: SliceRef<A>, rhs: SliceRef<A> },
    VarConst { lhs: SliceRef<A>, value: BigUint },
}

struct VarVarGroup<A> {
    base_a: SliceBase<A>,
    base_b: SliceBase<A>,
    /// Constant bit offset `b.lsb - a.lsb`.
    delta: i128,
    pieces: Vec<(BitAccess, NodeId)>,
}

struct VarConstGroup<A> {
    base: SliceBase<A>,
    pieces: Vec<(BitAccess, BigUint, NodeId)>,
}

fn peel_ident<A: Clone + Eq + Hash>(arena: &SLTNodeArena<A>, mut node: NodeId) -> NodeId {
    for _ in 0..8 {
        match *arena.get(node) {
            SLTNode::Unary(UnaryOp::Ident, inner)
                if arena.node_width(inner) == arena.node_width(node) =>
            {
                node = inner;
            }
            _ => break,
        }
    }
    node
}

fn extract_slice_ref<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    node: NodeId,
) -> Option<SliceRef<A>> {
    let node = peel_ident(arena, node);
    let width = arena.node_width(node)?;
    if width == 0 {
        return None;
    }
    match arena.get(node) {
        SLTNode::Input {
            variable,
            index,
            access,
            ..
        } if index.is_empty() && access.msb - access.lsb + 1 == width => Some(SliceRef {
            base: SliceBase::Input(variable.clone()),
            access: *access,
        }),
        SLTNode::Slice { expr, access } if access.msb - access.lsb + 1 == width => {
            let inner = peel_ident(arena, *expr);
            if let SLTNode::Input {
                variable,
                index,
                access: base_acc,
                ..
            } = arena.get(inner)
                && index.is_empty()
                && base_acc
                    .lsb
                    .checked_add(access.msb)
                    .is_some_and(|msb| msb <= base_acc.msb)
            {
                return Some(SliceRef {
                    base: SliceBase::Input(variable.clone()),
                    access: BitAccess::new(base_acc.lsb + access.lsb, base_acc.lsb + access.msb),
                });
            }
            Some(SliceRef {
                base: SliceBase::Expr(inner),
                access: *access,
            })
        }
        SLTNode::Constant(..) => None,
        _ => Some(SliceRef {
            base: SliceBase::Expr(node),
            access: BitAccess::new(0, width - 1),
        }),
    }
}

fn const_value<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    node: NodeId,
    expected_width: usize,
) -> Option<BigUint> {
    let node = peel_ident(arena, node);
    let SLTNode::Constant(val, mask, w, _) = arena.get(node) else {
        return None;
    };
    if *w != expected_width || !mask.is_zero() {
        return None;
    }
    let keep = (BigUint::from(1u8) << expected_width) - BigUint::from(1u8);
    Some(val & keep)
}

fn extract_eq_leaf<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    node: NodeId,
) -> Option<EqLeaf<A>> {
    let node = peel_ident(arena, node);
    let SLTNode::Binary(lhs, BinaryOp::Eq | BinaryOp::EqCase, rhs) = *arena.get(node) else {
        return None;
    };
    let lw = arena.node_width(lhs)?;
    let rw = arena.node_width(rhs)?;
    if lw == 0 || lw != rw {
        return None;
    }
    if let Some(val) = const_value(arena, rhs, lw) {
        let lhs_ref = extract_slice_ref(arena, lhs)?;
        return Some(EqLeaf::VarConst {
            lhs: lhs_ref,
            value: val,
        });
    }
    if let Some(val) = const_value(arena, lhs, rw) {
        let rhs_ref = extract_slice_ref(arena, rhs)?;
        return Some(EqLeaf::VarConst {
            lhs: rhs_ref,
            value: val,
        });
    }
    let lhs_ref = extract_slice_ref(arena, lhs)?;
    let rhs_ref = extract_slice_ref(arena, rhs)?;
    Some(EqLeaf::VarVar {
        lhs: lhs_ref,
        rhs: rhs_ref,
    })
}

fn build_slice_node<A: Clone + Eq + Hash>(
    arena: &mut SLTNodeArena<A>,
    base: &SliceBase<A>,
    access: BitAccess,
) -> Result<NodeId, SLTNodeFactsError> {
    match base {
        SliceBase::Input(variable) => arena.alloc(SLTNode::Input {
            variable: variable.clone(),
            signed: false,
            index: Vec::new(),
            access,
        }),
        SliceBase::Expr(expr) => {
            let span_w = access.msb - access.lsb + 1;
            if access.lsb == 0 && arena.node_width(*expr) == Some(span_w) {
                Ok(*expr)
            } else {
                arena.alloc(SLTNode::Slice {
                    expr: *expr,
                    access,
                })
            }
        }
    }
}

fn collect_concat_bits<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    node: NodeId,
    out: &mut Vec<NodeId>,
    depth: usize,
) -> bool {
    if depth == 0 || out.len() > MAX_FLATTEN_LEAVES {
        return false;
    }
    match arena.get(node) {
        SLTNode::Concat(parts) => {
            for &(part, part_w) in parts {
                if part_w == 0 {
                    continue;
                }
                if arena.node_width(part) != Some(part_w) {
                    return false;
                }
                if part_w == 1 {
                    if out.len() >= MAX_FLATTEN_LEAVES {
                        return false;
                    }
                    out.push(part);
                } else if !collect_concat_bits(arena, part, out, depth - 1) {
                    return false;
                }
            }
            true
        }
        _ => false,
    }
}

fn collect_and_leaves<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    root: NodeId,
    uses: &HashMap<NodeId, usize>,
    out: &mut Vec<NodeId>,
) {
    let mut stack = vec![(root, true)];
    while let Some((node, is_root)) = stack.pop() {
        let can_split = out.len() + stack.len() + 2 <= MAX_FLATTEN_LEAVES
            && (is_root || uses.get(&node).copied().unwrap_or(0) <= 1)
            && arena.node_width(node) == Some(1);
        if can_split
            && let SLTNode::Binary(lhs, BinaryOp::And | BinaryOp::LogicAnd, rhs) = *arena.get(node)
            && arena.node_width(lhs) == Some(1)
            && arena.node_width(rhs) == Some(1)
        {
            stack.push((rhs, false));
            stack.push((lhs, false));
            continue;
        }
        out.push(node);
    }
}

fn coalesce_leaves<A: Clone + Eq + Hash>(
    arena: &mut SLTNodeArena<A>,
    leaves: &[NodeId],
    uses: &HashMap<NodeId, usize>,
) -> Result<Option<NodeId>, SLTNodeFactsError> {
    if leaves.len() < 2 {
        return Ok(None);
    }

    let mut var_var_groups: Vec<VarVarGroup<A>> = Vec::new();
    let mut var_const_groups: Vec<VarConstGroup<A>> = Vec::new();
    let mut residuals: Vec<NodeId> = Vec::new();

    for &leaf in leaves {
        // Keep shared equality leaves untouched so we do not synthesize a wider
        // comparison while the narrower leaf remains live for other users.
        if uses.get(&leaf).copied().unwrap_or(1) > 1 {
            residuals.push(leaf);
            continue;
        }
        match extract_eq_leaf(arena, leaf) {
            Some(EqLeaf::VarVar { lhs, rhs }) => {
                let delta_ab = rhs.access.lsb as i128 - lhs.access.lsb as i128;
                let delta_ba = -delta_ab;
                if let Some(group) = var_var_groups.iter_mut().find(|g| {
                    (g.base_a == lhs.base && g.base_b == rhs.base && g.delta == delta_ab)
                        || (g.base_a == rhs.base && g.base_b == lhs.base && g.delta == delta_ba)
                }) {
                    let acc = if group.base_a == lhs.base && group.delta == delta_ab {
                        lhs.access
                    } else {
                        rhs.access
                    };
                    group.pieces.push((acc, leaf));
                } else {
                    var_var_groups.push(VarVarGroup {
                        base_a: lhs.base,
                        base_b: rhs.base,
                        delta: delta_ab,
                        pieces: vec![(lhs.access, leaf)],
                    });
                }
            }
            Some(EqLeaf::VarConst { lhs, value }) => {
                if let Some(group) = var_const_groups.iter_mut().find(|g| g.base == lhs.base) {
                    group.pieces.push((lhs.access, value, leaf));
                } else {
                    var_const_groups.push(VarConstGroup {
                        base: lhs.base,
                        pieces: vec![(lhs.access, value, leaf)],
                    });
                }
            }
            None => residuals.push(leaf),
        }
    }

    let mut merged_any = false;
    let mut terms: Vec<NodeId> = residuals;

    for mut group in var_var_groups {
        if group.pieces.len() < 2 {
            terms.push(group.pieces[0].1);
            continue;
        }
        group.pieces.sort_unstable_by_key(|(acc, _)| acc.lsb);
        let mut idx = 0usize;
        while idx < group.pieces.len() {
            let start = idx;
            let span_lsb = group.pieces[idx].0.lsb;
            let mut span_msb = group.pieces[idx].0.msb;
            idx += 1;
            while idx < group.pieces.len() && group.pieces[idx].0.lsb <= span_msb.saturating_add(1)
            {
                span_msb = span_msb.max(group.pieces[idx].0.msb);
                idx += 1;
            }
            if idx - start == 1 {
                terms.push(group.pieces[start].1);
            } else {
                let a_span = BitAccess::new(span_lsb, span_msb);
                let Some(b_lsb) = usize::try_from(span_lsb as i128 + group.delta).ok() else {
                    for &(_, leaf) in &group.pieces[start..idx] {
                        terms.push(leaf);
                    }
                    continue;
                };
                let Some(b_msb) = usize::try_from(span_msb as i128 + group.delta).ok() else {
                    for &(_, leaf) in &group.pieces[start..idx] {
                        terms.push(leaf);
                    }
                    continue;
                };
                let b_span = BitAccess::new(b_lsb, b_msb);
                let a_node = build_slice_node(arena, &group.base_a, a_span)?;
                let b_node = build_slice_node(arena, &group.base_b, b_span)?;
                let eq = arena.alloc(SLTNode::Binary(a_node, BinaryOp::Eq, b_node))?;
                terms.push(eq);
                merged_any = true;
            }
        }
    }

    for mut group in var_const_groups {
        if group.pieces.len() < 2 {
            terms.push(group.pieces[0].2);
            continue;
        }
        group.pieces.sort_unstable_by_key(|(acc, _, _)| acc.lsb);
        let mut idx = 0usize;
        while idx < group.pieces.len() {
            let start = idx;
            let span_lsb = group.pieces[idx].0.lsb;
            let mut span_msb = group.pieces[idx].0.msb;
            idx += 1;
            while idx < group.pieces.len() && group.pieces[idx].0.lsb <= span_msb.saturating_add(1)
            {
                span_msb = span_msb.max(group.pieces[idx].0.msb);
                idx += 1;
            }
            if idx - start == 1 {
                terms.push(group.pieces[start].2);
            } else {
                let mut combined = BigUint::zero();
                let mut covered = BigUint::zero();
                let mut contradiction = false;
                for (acc, val, _) in &group.pieces[start..idx] {
                    let pw = acc.msb - acc.lsb + 1;
                    let shift = acc.lsb - span_lsb;
                    let pmask = ((BigUint::from(1u8) << pw) - BigUint::from(1u8)) << shift;
                    let pval = val << shift;
                    let overlap = &covered & &pmask;
                    if (&combined & &overlap) != (&pval & &overlap) {
                        contradiction = true;
                        break;
                    }
                    combined |= pval;
                    covered |= pmask;
                }
                if contradiction {
                    return Ok(Some(arena.alloc(SLTNode::Constant(
                        BigUint::zero(),
                        BigUint::zero(),
                        1,
                        false,
                    ))?));
                }
                let span = BitAccess::new(span_lsb, span_msb);
                let span_w = span_msb - span_lsb + 1;
                let a_node = build_slice_node(arena, &group.base, span)?;
                let c_node =
                    arena.alloc(SLTNode::Constant(combined, BigUint::zero(), span_w, false))?;
                let eq = arena.alloc(SLTNode::Binary(a_node, BinaryOp::Eq, c_node))?;
                terms.push(eq);
                merged_any = true;
            }
        }
    }

    if !merged_any {
        return Ok(None);
    }

    let mut iter = terms.into_iter();
    let mut acc = iter.next().expect("non-empty coalesced terms");
    for term in iter {
        acc = arena.alloc(SLTNode::Binary(acc, BinaryOp::And, term))?;
    }
    Ok(Some(acc))
}

/// Coalesce a private reduction-AND over a concatenation of 1-bit slice
/// equalities (`&{a[31:28]==b[31:28], ..., a[3:0]==b[3:0]}`), or a 1-bit
/// bitwise/logical AND tree over contiguous slice equalities.
///
/// Caller must ensure `node` is pure and two-state (`!impure && !maybe_unknown`).
pub(super) fn reduce<A: Clone + Eq + Hash>(
    arena: &mut SLTNodeArena<A>,
    node: NodeId,
    uses: &HashMap<NodeId, usize>,
) -> Result<Option<NodeId>, SLTNodeFactsError> {
    if arena.node_width(node) != Some(1) {
        return Ok(None);
    }
    match *arena.get(node) {
        SLTNode::Unary(UnaryOp::And, inner) => {
            if uses.get(&inner).copied().unwrap_or(1) > 1 {
                return Ok(None);
            }
            let mut leaves = Vec::new();
            if !collect_concat_bits(arena, inner, &mut leaves, 4) || leaves.len() < 2 {
                return Ok(None);
            }
            coalesce_leaves(arena, &leaves, uses)
        }
        SLTNode::Binary(lhs, BinaryOp::And | BinaryOp::LogicAnd, rhs)
            if arena.node_width(lhs) == Some(1) && arena.node_width(rhs) == Some(1) =>
        {
            let mut leaves = Vec::new();
            collect_and_leaves(arena, node, uses, &mut leaves);
            coalesce_leaves(arena, &leaves, uses)
        }
        _ => Ok(None),
    }
}
