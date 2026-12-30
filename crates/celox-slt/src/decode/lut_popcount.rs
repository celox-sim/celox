//! Recognize 4-bit LUT-synthesized population count patterns and fold them to
//! `UnaryOp::PopCount`.
//!
//! FPGA/ASIC RTL commonly decomposes a 4-bit nibble popcount into three
//! independent 4-input truth tables:
//! ```systemverilog
//! localparam logic [15:0] COUNT_MIDDLE = 16'h7ee8;
//! assign pop4 = {&nibble, COUNT_MIDDLE[nibble], ^nibble};
//! ```
//! For every known 4-bit `nibble in 0..=15`:
//! - bit 2 = `&nibble` (1 iff `nibble == 4'hf`, popcount == 4)
//! - bit 1 = `(16'h7ee8 >> nibble) & 1` (1 iff popcount in `{2, 3}`)
//! - bit 0 = `^nibble` (popcount parity)
//!
//! Rewriting this 3-bit concatenation to `UnaryOp::PopCount(nibble)` lets the
//! backend lower it directly to a single hardware `popcnt` instruction.

use crate::{HashSet, NodeId, SLTNode, SLTNodeArena, SLTNodeFactsError};
use celox_design::{BinaryOp, UnaryOp};
use num_bigint::BigUint;
use num_traits::{ToPrimitive, Zero};
use std::hash::Hash;

const POPCOUNT4_MIDDLE_LUT: u16 = 0x7ee8;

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

fn known_const_u64<A: Clone + Eq + Hash>(arena: &SLTNodeArena<A>, node: NodeId) -> Option<u64> {
    let node = peel_ident(arena, node);
    let SLTNode::Constant(val, mask, width, _) = arena.get(node) else {
        return None;
    };
    if *width == 0 || *width > 64 || !mask.is_zero() {
        return None;
    }
    let keep = (BigUint::from(1u8) << *width) - BigUint::from(1u8);
    (val & keep).to_u64()
}

fn is_known_zero<A: Clone + Eq + Hash>(arena: &SLTNodeArena<A>, node: NodeId) -> bool {
    let node = peel_ident(arena, node);
    matches!(arena.get(node), SLTNode::Constant(v, m, ..) if v.is_zero() && m.is_zero())
}

/// Check whether `expr` is structurally equal to `target` or a zero-extension
/// of `target` (`Concat([0..., target])`).
fn is_zext_of<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    expr: NodeId,
    target: NodeId,
    depth: usize,
) -> bool {
    let expr = peel_ident(arena, expr);
    if expr == target {
        return true;
    }
    if depth == 0 {
        return false;
    }
    if let SLTNode::Concat(parts) = arena.get(expr) {
        let mut idx = 0usize;
        while idx < parts.len() {
            let (part, pw) = parts[idx];
            if pw == 0 || is_known_zero(arena, part) {
                idx += 1;
            } else {
                break;
            }
        }
        if idx + 1 == parts.len() {
            let (tail, tw) = parts[idx];
            return arena.node_width(tail) == Some(tw)
                && is_zext_of(arena, tail, target, depth - 1);
        }
    }
    false
}

/// Extract the 16-bit constant window `[offset .. offset + 16)` from `node`,
/// returning `Some(bits)` only when every bit in that 16-bit window is a
/// statically known two-state constant (`mask == 0`). Out-of-window bits (such
/// as `1'bx` boundary sentinels from packed vector select lowering) are ignored.
fn const_window_u16<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    node: NodeId,
    offset: usize,
    depth: usize,
) -> Option<u16> {
    if depth == 0 {
        return None;
    }
    let node = peel_ident(arena, node);
    let node_w = arena.node_width(node)?;
    if offset.checked_add(16)? > node_w {
        return None;
    }
    match arena.get(node) {
        SLTNode::Unary(UnaryOp::ToTwoState, inner) if arena.node_width(*inner) == Some(node_w) => {
            const_window_u16(arena, *inner, offset, depth - 1)
        }
        SLTNode::Constant(val, mask, w, _) if *w == node_w => {
            let win_mask = BigUint::from(0xffffu16);
            if ((mask >> offset) & &win_mask).is_zero() {
                ((val >> offset) & win_mask).to_u16()
            } else {
                None
            }
        }
        SLTNode::Concat(parts) => {
            let total_w: usize = parts.iter().map(|&(_, pw)| pw).sum();
            if total_w != node_w {
                return None;
            }
            let win_lo = offset;
            let win_hi = offset + 15;
            let mut rem = total_w;
            let mut assembled = 0u16;
            let mut covered = 0usize;
            for &(part, pw) in parts {
                if pw == 0 {
                    continue;
                }
                let part_lo = rem.checked_sub(pw)?;
                let part_hi = rem - 1;
                rem = part_lo;
                if part_hi < win_lo || part_lo > win_hi {
                    continue;
                }
                let ov_lo = win_lo.max(part_lo);
                let ov_hi = win_hi.min(part_hi);
                let ov_w = ov_hi - ov_lo + 1;
                let part_node = peel_ident(arena, part);
                let SLTNode::Constant(val, mask, cw, _) = arena.get(part_node) else {
                    return None;
                };
                if *cw < pw {
                    return None;
                }
                let shift_in_part = ov_lo - part_lo;
                let ov_keep = (BigUint::from(1u8) << ov_w) - BigUint::from(1u8);
                let pm = (mask >> shift_in_part) & &ov_keep;
                if !pm.is_zero() {
                    return None;
                }
                let pv = ((val >> shift_in_part) & ov_keep).to_u16()?;
                let dest_shift = ov_lo - win_lo;
                assembled |= pv << dest_shift;
                covered += ov_w;
            }
            (covered == 16).then_some(assembled)
        }
        _ => None,
    }
}

/// Extract the 4-bit `nibble` from bit 2 (`&nibble` or `nibble == 4'hf`).
fn extract_all_ones_nibble<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    bit2: NodeId,
) -> Option<NodeId> {
    let bit2 = peel_ident(arena, bit2);
    match *arena.get(bit2) {
        SLTNode::Unary(UnaryOp::And, inner) => {
            let inner = peel_ident(arena, inner);
            (arena.node_width(inner) == Some(4)).then_some(inner)
        }
        SLTNode::Binary(lhs, BinaryOp::Eq | BinaryOp::EqCase, rhs) => {
            let lhs = peel_ident(arena, lhs);
            let rhs = peel_ident(arena, rhs);
            if arena.node_width(lhs) != Some(4) || arena.node_width(rhs) != Some(4) {
                return None;
            }
            if known_const_u64(arena, rhs) == Some(0xf) {
                Some(lhs)
            } else if known_const_u64(arena, lhs) == Some(0xf) {
                Some(rhs)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Check that `bit0` computes the parity (`^nibble`) of `nibble`.
fn matches_nibble_parity<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    bit0: NodeId,
    nibble: NodeId,
) -> bool {
    let bit0 = peel_ident(arena, bit0);
    matches!(
        *arena.get(bit0),
        SLTNode::Unary(UnaryOp::Xor, inner) if peel_ident(arena, inner) == nibble
    )
}

/// Check that `bit1` computes `(16'h7ee8 >> nibble) & 1` with no unknown bits
/// reachable for any 4-bit `nibble in 0..=15`.
fn matches_nibble_middle_lut<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    bit1: NodeId,
    nibble: NodeId,
) -> bool {
    let bit1 = peel_ident(arena, bit1);
    let shifted = match *arena.get(bit1) {
        SLTNode::Slice { expr, access } if access.lsb == 0 && access.msb == 0 => expr,
        SLTNode::Binary(lhs, BinaryOp::And, rhs) if known_const_u64(arena, rhs) == Some(1) => lhs,
        SLTNode::Binary(lhs, BinaryOp::And, rhs) if known_const_u64(arena, lhs) == Some(1) => rhs,
        _ => return false,
    };
    let shifted = peel_ident(arena, shifted);
    let SLTNode::Binary(lut, BinaryOp::Shr, shift_amt) = *arena.get(shifted) else {
        return false;
    };
    let shift_amt = peel_ident(arena, shift_amt);
    let Some(shift_w) = arena.node_width(shift_amt) else {
        return false;
    };
    if shift_w < 4 {
        return false;
    }

    let offset_k: usize = if is_zext_of(arena, shift_amt, nibble, 4) {
        0
    } else if let SLTNode::Binary(a, BinaryOp::Add, b) = *arena.get(shift_amt) {
        if arena.node_width(a) != Some(shift_w) || arena.node_width(b) != Some(shift_w) {
            return false;
        }
        let k = if let Some(k) = known_const_u64(arena, a)
            && is_zext_of(arena, b, nibble, 4)
        {
            k
        } else if let Some(k) = known_const_u64(arena, b)
            && is_zext_of(arena, a, nibble, 4)
        {
            k
        } else {
            return false;
        };
        if k > 48 {
            return false;
        }
        // Ensure `nibble + k` cannot wrap modulo `2^shift_w`.
        let max_sum = 15u128 + u128::from(k);
        if shift_w < 64 && max_sum >= (1u128 << shift_w) {
            return false;
        }
        k as usize
    } else if let SLTNode::Binary(a, BinaryOp::Sub, b) = *arena.get(shift_amt)
        && arena.node_width(a) == Some(shift_w)
        && arena.node_width(b) == Some(shift_w)
        && is_known_zero(arena, b)
        && is_zext_of(arena, a, nibble, 4)
    {
        0
    } else {
        return false;
    };

    const_window_u16(arena, lut, offset_k, 4) == Some(POPCOUNT4_MIDDLE_LUT)
}

/// Fold 4-bit LUT popcount triples inside a `Concat` node into
/// `UnaryOp::PopCount(nibble)` when `nibble` is known two-state.
pub(super) fn reduce<A: Clone + Eq + Hash>(
    arena: &mut SLTNodeArena<A>,
    node: NodeId,
    maybe_unknown: &HashSet<NodeId>,
) -> Result<Option<NodeId>, SLTNodeFactsError> {
    let SLTNode::Concat(parts) = arena.get(node) else {
        return Ok(None);
    };
    if parts.len() < 3 {
        return Ok(None);
    }
    let parts = parts.clone();
    let mut new_parts: Vec<(NodeId, usize)> = Vec::with_capacity(parts.len());
    let mut replaced_any = false;
    let mut i = 0usize;
    while i < parts.len() {
        if i + 3 <= parts.len()
            && parts[i].1 == 1
            && parts[i + 1].1 == 1
            && parts[i + 2].1 == 1
            && arena.node_width(parts[i].0) == Some(1)
            && arena.node_width(parts[i + 1].0) == Some(1)
            && arena.node_width(parts[i + 2].0) == Some(1)
            && let Some(nibble) = extract_all_ones_nibble(arena, parts[i].0)
            && !maybe_unknown.contains(&nibble)
            && matches_nibble_parity(arena, parts[i + 2].0, nibble)
            && matches_nibble_middle_lut(arena, parts[i + 1].0, nibble)
        {
            let pop = arena.alloc(SLTNode::Unary(UnaryOp::PopCount, nibble))?;
            if arena.node_width(pop) == Some(3) {
                new_parts.push((pop, 3));
                replaced_any = true;
                i += 3;
                continue;
            }
        }
        new_parts.push(parts[i]);
        i += 1;
    }

    if !replaced_any {
        return Ok(None);
    }
    if new_parts.len() == 1 && new_parts[0].1 == 3 {
        Ok(Some(new_parts[0].0))
    } else {
        Ok(Some(arena.alloc(SLTNode::Concat(new_parts))?))
    }
}
