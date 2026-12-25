//! Integral conditional expressions shared by the source adapters.

use std::hash::Hash;

use celox_design::{BinaryOp, UnaryOp};
use celox_slt::{
    NodeId, SLTNode, SLTNodeArena, SLTNodeFactsError, get_width, is_known_two_state_node,
};
use num_bigint::BigUint;

/// Whether `node` is guaranteed never to contain a `Z` bit (`val=0, mask=1`).
///
/// Any IEEE 1800-2023 operator that normalizes `Z` to `X` (all arithmetic,
/// bitwise, comparison, reduction, and logical operators) produces Z-free
/// results regardless of its operands.
fn is_z_free<A: Hash + Eq + Clone>(
    arena: &SLTNodeArena<A>,
    node: NodeId,
    budget: &mut usize,
) -> bool {
    let Some(next) = budget.checked_sub(1) else {
        return false;
    };
    *budget = next;
    match arena.get(node) {
        SLTNode::Constant(value, mask, ..) => (value & mask) == *mask,
        SLTNode::Unary(UnaryOp::Ident, inner) => is_z_free(arena, *inner, budget),
        SLTNode::Unary(
            UnaryOp::ToTwoState
            | UnaryOp::ToPlanes
            | UnaryOp::BitNot
            | UnaryOp::LogicNot
            | UnaryOp::Minus
            | UnaryOp::And
            | UnaryOp::Or
            | UnaryOp::Xor
            | UnaryOp::PopCount
            | UnaryOp::CountLeadingZeros
            | UnaryOp::CountTrailingZeros,
            _,
        ) => true,
        SLTNode::Binary(_, op, _) => !matches!(
            op,
            BinaryOp::Shl | BinaryOp::Shr | BinaryOp::Sar | BinaryOp::Float { .. }
        ),
        SLTNode::Slice { expr, .. } => is_z_free(arena, *expr, budget),
        SLTNode::Concat(parts) => parts
            .iter()
            .all(|&(part, _)| is_z_free(arena, part, budget)),
        SLTNode::Mux {
            then_expr,
            else_expr,
            ..
        } => is_z_free(arena, *then_expr, budget) && is_z_free(arena, *else_expr, budget),
        _ => false,
    }
}

/// IEEE 1800-2023 11.4.11, Table 11-20. The internal Mux keeps matching
/// Z bits. An ambiguous integral conditional converts them to X.
pub fn integral_conditional<A: Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    cond: NodeId,
    then_expr: NodeId,
    else_expr: NodeId,
) -> Result<NodeId, SLTNodeFactsError> {
    let selected = arena.alloc(SLTNode::Mux {
        cond,
        then_expr,
        else_expr,
    })?;
    // Two-state guards always choose an arm, and whenever either arm is
    // guaranteed Z-free, no bit position can have matching Z bits in both arms.
    // Keep these muxes intact without the extra ambiguous-condition Z->X fixup.
    let mut budget = 64;
    let then_z_free = is_z_free(arena, then_expr, &mut budget);
    let mut budget = 64;
    let else_z_free = !then_z_free && is_z_free(arena, else_expr, &mut budget);
    if is_known_two_state_node(cond, arena) || then_z_free || else_z_free {
        return Ok(selected);
    }
    // For the reduced truth bit t, t | !t is 1 or X. Project that bit
    // only. A case comparison here would re-project the entire selector
    // expression on each iteration of an unrolled two-state loop.
    let truth = arena.alloc(SLTNode::Unary(UnaryOp::Or, cond))?;
    let inverse = arena.alloc(SLTNode::Unary(UnaryOp::LogicNot, truth))?;
    let definite = arena.alloc(SLTNode::Binary(truth, BinaryOp::Or, inverse))?;
    let known = arena.alloc(SLTNode::Unary(UnaryOp::ToTwoState, definite))?;
    let width = get_width(selected, arena);
    let zero = arena.alloc(SLTNode::Constant(
        BigUint::default(),
        BigUint::default(),
        width,
        true,
    ))?;
    let merged = arena.alloc(SLTNode::Binary(selected, BinaryOp::Xor, zero))?;
    arena.alloc(SLTNode::Mux {
        cond: known,
        then_expr: selected,
        else_expr: merged,
    })
}
