//! Integral conditional expressions shared by the source adapters.

use std::hash::Hash;

use celox_design::{BinaryOp, UnaryOp};
use celox_slt::{NodeId, SLTNode, SLTNodeArena, SLTNodeFactsError, get_width};
use num_bigint::BigUint;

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
    // Two-state guards always choose an arm. A logical result can be X
    // but never Z, so it rules out shared Z bits just like a Z-free
    // constant. Keep these muxes intact for word-scan recognition.
    if matches!(
        arena.get(cond),
        SLTNode::Unary(UnaryOp::ToTwoState, _)
            | SLTNode::Binary(_, BinaryOp::EqCase | BinaryOp::NeCase, _)
    ) || [then_expr, else_expr]
        .iter()
        .any(|&arm| match arena.get(arm) {
            SLTNode::Constant(value, mask, ..) => value & mask == *mask,
            SLTNode::Unary(UnaryOp::LogicNot | UnaryOp::ToTwoState, _)
            | SLTNode::Binary(_, BinaryOp::LogicAnd | BinaryOp::LogicOr, _) => true,
            _ => false,
        })
    {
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
