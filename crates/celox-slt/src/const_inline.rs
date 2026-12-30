//! Fixpoint constant variable inlining and algebraic simplification for
//! combinational logic paths and edge-triggered next-state expressions.
//!
//! Detects variables whose *every* LogicPath target is a constant expression
//! (no runtime inputs), whose reads are all covered by those drivers, then
//! rewrites their `SLTNode::Input` references to precomputed constants while
//! folding constant subtrees and absorbing/identity operations (`Mux(const, t, f)`,
//! `0 & x -> 0`, `all_ones | x -> all_ones`, `Slice(Concat)`, and two-state
//! identities). Iterates to a fixpoint so disabled subsystems driven by tied-off
//! parameters or ports collapse completely out of steady-state evaluation.

use std::fmt::{Debug, Display};
use std::hash::Hash;

use num_bigint::BigUint;
use num_traits::{ToPrimitive, Zero};

use celox_design::{BinaryOp, BitAccess, UnaryOp};

use crate::{
    HashMap, HashSet, LogicPath, LogicPathTarget, NodeId, SLTForFoldGroupState, SLTNode,
    SLTNodeArena, SLTNodeFactsError, get_width,
};

fn is_all_ones(val: &BigUint, width: usize) -> bool {
    if width == 0 {
        return false;
    }
    if width <= 64 {
        let expected = u64::MAX >> (64 - width);
        val.to_u64() == Some(expected)
    } else {
        (0..width).all(|bit| val.bit(bit as u64))
    }
}

fn all_ones_biguint(width: usize) -> BigUint {
    if width == 0 {
        BigUint::zero()
    } else {
        (BigUint::from(1u32) << width) - 1u32
    }
}

type ConstEval = Option<(BigUint, BigUint, usize)>;

/// Evaluate a constant tree when this pass implements its operations. An
/// unevaluated operation must survive even within a two-state conversion,
/// which would turn an invented unknown into a known zero.
///
/// Uses iterative postorder traversal with memoization so deeply shared
/// constant DAGs (such as 4-state MOS strength-resolution networks) evaluate in
/// O(V + E) time without stack overflow.
fn eval_const_expr<A: Clone + Eq + Hash + Debug>(
    node: NodeId,
    arena: &SLTNodeArena<A>,
) -> ConstEval {
    let mut cache = HashMap::default();
    eval_const_expr_memo(node, arena, &mut cache).clone()
}

fn eval_const_expr_memo<'c, A: Clone + Eq + Hash + Debug>(
    root: NodeId,
    arena: &SLTNodeArena<A>,
    cache: &'c mut HashMap<NodeId, ConstEval>,
) -> &'c ConstEval {
    if !cache.contains_key(&root) {
        enum Step {
            Visit(NodeId),
            MuxBranch(NodeId),
            Eval(NodeId),
        }
        let mut stack = vec![Step::Visit(root)];
        while let Some(step) = stack.pop() {
            match step {
                Step::Visit(node) => {
                    if cache.contains_key(&node) {
                        continue;
                    }
                    match arena.get(node) {
                        SLTNode::Constant(val, msk, _, _) => {
                            let width = get_width(node, arena);
                            let width_mask = all_ones_biguint(width);
                            cache.insert(node, Some((val & &width_mask, msk & &width_mask, width)));
                        }
                        SLTNode::Concat(parts) => {
                            stack.push(Step::Eval(node));
                            for &(part, _) in parts {
                                if !cache.contains_key(&part) {
                                    stack.push(Step::Visit(part));
                                }
                            }
                        }
                        SLTNode::Slice { expr, .. } | SLTNode::Unary(_, expr) => {
                            stack.push(Step::Eval(node));
                            if !cache.contains_key(expr) {
                                stack.push(Step::Visit(*expr));
                            }
                        }
                        SLTNode::Binary(l, _, r) => {
                            stack.push(Step::Eval(node));
                            if !cache.contains_key(r) {
                                stack.push(Step::Visit(*r));
                            }
                            if !cache.contains_key(l) {
                                stack.push(Step::Visit(*l));
                            }
                        }
                        SLTNode::Mux { cond, .. } => {
                            stack.push(Step::MuxBranch(node));
                            if !cache.contains_key(cond) {
                                stack.push(Step::Visit(*cond));
                            }
                        }
                        _ => {
                            cache.insert(node, None);
                        }
                    }
                }
                Step::MuxBranch(node) => {
                    if cache.contains_key(&node) {
                        continue;
                    }
                    let SLTNode::Mux {
                        cond,
                        then_expr,
                        else_expr,
                    } = arena.get(node)
                    else {
                        unreachable!();
                    };
                    let width = get_width(node, arena);
                    let chosen = match cache.get(cond).and_then(|c| c.as_ref()) {
                        Some((cv, cm, _)) if cm.is_zero() => {
                            let branch = if !cv.is_zero() {
                                *then_expr
                            } else {
                                *else_expr
                            };
                            (get_width(branch, arena) == width).then_some(branch)
                        }
                        _ => None,
                    };
                    let Some(chosen) = chosen else {
                        cache.insert(node, None);
                        continue;
                    };
                    if let Some(res) = cache.get(&chosen) {
                        cache.insert(node, res.clone());
                    } else {
                        stack.push(Step::Eval(node));
                        stack.push(Step::Visit(chosen));
                    }
                }
                Step::Eval(node) => {
                    if cache.contains_key(&node) {
                        continue;
                    }
                    let res = eval_const_node(node, arena, cache);
                    cache.insert(node, res);
                }
            }
        }
    }
    cache.get(&root).expect("root evaluated")
}

fn eval_const_node<A: Clone + Eq + Hash + Debug>(
    node: NodeId,
    arena: &SLTNodeArena<A>,
    cache: &HashMap<NodeId, ConstEval>,
) -> ConstEval {
    let width = get_width(node, arena);
    let width_mask = all_ones_biguint(width);

    Some(match arena.get(node) {
        SLTNode::Constant(val, msk, _, _) => (val & &width_mask, msk & &width_mask, width),
        SLTNode::Concat(parts) => {
            let mut payload = BigUint::zero();
            let mut mask = BigUint::zero();
            // Parts are ordered most significant first. Preserve both planes:
            // a surrounding ToTwoState must clear only actual X/Z bits.
            for (part, part_width) in parts {
                let (value, unknown, _) = cache.get(part)?.as_ref()?;
                let part_mask = all_ones_biguint(*part_width);
                payload = (payload << part_width) | (value & &part_mask);
                mask = (mask << part_width) | (unknown & part_mask);
            }
            (payload, mask, width)
        }
        SLTNode::Slice { expr, access } => {
            let (val, msk, _) = cache.get(expr)?.as_ref()?;
            let slice_w = access.msb - access.lsb + 1;
            let slice_mask = all_ones_biguint(slice_w);
            (
                (val >> access.lsb) & &slice_mask,
                (msk >> access.lsb) & &slice_mask,
                slice_w,
            )
        }
        SLTNode::Mux {
            cond,
            then_expr,
            else_expr,
        } => {
            let (cv, cm, _) = cache.get(cond)?.as_ref()?;
            if !cm.is_zero() {
                return None;
            }
            let chosen = if !cv.is_zero() {
                *then_expr
            } else {
                *else_expr
            };
            if get_width(chosen, arena) != width {
                return None;
            }
            cache.get(&chosen)?.as_ref()?.clone()
        }
        SLTNode::Binary(l, op, r) => {
            let (lv, lm, lw) = cache.get(l)?.as_ref()?;
            let (rv, rm, rw) = cache.get(r)?.as_ref()?;
            let (lw, rw) = (*lw, *rw);
            if !lm.is_zero() || !rm.is_zero() {
                return None;
            }
            // Leave context-dependent operand extension to normal lowering.
            if lw != rw
                && !matches!(
                    op,
                    BinaryOp::Shl
                        | BinaryOp::Shr
                        | BinaryOp::Sar
                        | BinaryOp::LogicAnd
                        | BinaryOp::LogicOr
                        | BinaryOp::Float { .. }
                )
            {
                return None;
            }
            let result = match op {
                BinaryOp::Float { op, precision } => {
                    BigUint::from(celox_design::eval_float_binary(
                        *op,
                        *precision,
                        lv.iter_u64_digits().next().unwrap_or(0),
                        rv.iter_u64_digits().next().unwrap_or(0),
                    ))
                }
                BinaryOp::And => lv & rv,
                BinaryOp::Or => lv | rv,
                BinaryOp::Xor => lv ^ rv,
                BinaryOp::Mul => lv * rv,
                BinaryOp::Add => (lv + rv) & &width_mask,
                BinaryOp::Sub => {
                    // Two's complement subtraction
                    let total = (&width_mask + 1u32) + lv - rv;
                    total & &width_mask
                }
                BinaryOp::DivU if !rv.is_zero() => lv / rv,
                BinaryOp::RemU if !rv.is_zero() => lv % rv,
                BinaryOp::Shl | BinaryOp::Shr => match rv.to_usize().filter(|&shift| shift < lw) {
                    Some(shift) if *op == BinaryOp::Shl => lv << shift,
                    Some(shift) => lv >> shift,
                    None => BigUint::zero(),
                },
                BinaryOp::Sar if lw > 0 => {
                    let sign = lv.bit((lw - 1) as u64);
                    match rv.to_usize().filter(|&shift| shift < lw) {
                        Some(0) => lv.clone(),
                        Some(shift) => {
                            let shifted = lv >> shift;
                            if sign {
                                let fill = all_ones_biguint(shift) << (lw - shift);
                                shifted | fill
                            } else {
                                shifted
                            }
                        }
                        None => {
                            if sign {
                                all_ones_biguint(lw)
                            } else {
                                BigUint::zero()
                            }
                        }
                    }
                }
                BinaryOp::Eq | BinaryOp::EqCase | BinaryOp::EqWildcard => {
                    BigUint::from(u8::from(lv == rv))
                }
                BinaryOp::Ne | BinaryOp::NeCase | BinaryOp::NeWildcard => {
                    BigUint::from(u8::from(lv != rv))
                }
                BinaryOp::LogicAnd => BigUint::from(u8::from(!lv.is_zero() && !rv.is_zero())),
                BinaryOp::LogicOr => BigUint::from(u8::from(!lv.is_zero() || !rv.is_zero())),
                BinaryOp::LtU => BigUint::from(u8::from(lv < rv)),
                BinaryOp::LeU => BigUint::from(u8::from(lv <= rv)),
                BinaryOp::GtU => BigUint::from(u8::from(lv > rv)),
                BinaryOp::GeU => BigUint::from(u8::from(lv >= rv)),
                BinaryOp::LtS | BinaryOp::LeS | BinaryOp::GtS | BinaryOp::GeS if lw > 0 => {
                    let ls = lv.bit((lw - 1) as u64);
                    let rs = rv.bit((lw - 1) as u64);
                    let ord = match (ls, rs) {
                        (true, false) => std::cmp::Ordering::Less,
                        (false, true) => std::cmp::Ordering::Greater,
                        _ => lv.cmp(rv),
                    };
                    let hit = match op {
                        BinaryOp::LtS => ord.is_lt(),
                        BinaryOp::LeS => ord.is_le(),
                        BinaryOp::GtS => ord.is_gt(),
                        BinaryOp::GeS => ord.is_ge(),
                        _ => unreachable!(),
                    };
                    BigUint::from(u8::from(hit))
                }
                _ => return None,
            };
            (result & &width_mask, BigUint::from(0u32), width)
        }
        SLTNode::Unary(op, inner) => {
            let (v, m, inner_width) = cache.get(inner)?.as_ref()?;
            let inner_width = *inner_width;
            if matches!(op, UnaryOp::Ident) && inner_width == width {
                return Some((v & &width_mask, m & &width_mask, width));
            }
            if let UnaryOp::Float {
                op: float_op,
                precision,
            } = op
            {
                if matches!(
                    float_op,
                    celox_design::FloatUnaryOp::FromSigned { .. }
                        | celox_design::FloatUnaryOp::FromUnsigned { .. }
                ) {
                    let known = v & (all_ones_biguint(inner_width) ^ m);
                    return Some((
                        BigUint::from(celox_design::eval_float_unary(
                            *float_op,
                            *precision,
                            known.iter_u64_digits().next().unwrap_or(0),
                        )),
                        BigUint::from(0u8),
                        width,
                    ));
                }
            }
            if matches!(op, UnaryOp::ToTwoState) {
                return Some((
                    v & (&width_mask ^ (m & &width_mask)),
                    BigUint::from(0u32),
                    width,
                ));
            }
            if matches!(op, UnaryOp::LogicNot | UnaryOp::Or) {
                let inner_width_mask = all_ones_biguint(inner_width);
                let unknown = m & &inner_width_mask;
                let known = &inner_width_mask ^ &unknown;
                let definite_ones = (v & &inner_width_mask) & known;
                let has_unknown = !unknown.is_zero();
                let (value, mask) = match op {
                    UnaryOp::LogicNot => {
                        if !definite_ones.is_zero() {
                            (0u8, 0u8)
                        } else if has_unknown {
                            (1u8, 1u8)
                        } else {
                            (1u8, 0u8)
                        }
                    }
                    UnaryOp::Or => {
                        if !definite_ones.is_zero() {
                            (1u8, 0u8)
                        } else if has_unknown {
                            (1u8, 1u8)
                        } else {
                            (0u8, 0u8)
                        }
                    }
                    _ => unreachable!(),
                };
                return Some((BigUint::from(value), BigUint::from(mask), width));
            }
            if !m.is_zero() {
                return None;
            }
            let inner_mask = all_ones_biguint(inner_width);
            let result = match op {
                UnaryOp::Float { op, precision } => BigUint::from(celox_design::eval_float_unary(
                    *op,
                    *precision,
                    v.iter_u64_digits().next().unwrap_or(0),
                )),
                UnaryOp::BitNot => (&width_mask) ^ v,
                UnaryOp::Minus if inner_width == width => {
                    ((&width_mask + 1u32) - (v & &width_mask)) & &width_mask
                }
                UnaryOp::And if inner_width > 0 => {
                    BigUint::from(u8::from((v & &inner_mask) == inner_mask))
                }
                UnaryOp::Xor => {
                    let parity: usize = (v & &inner_mask)
                        .iter_u64_digits()
                        .map(|digit| digit.count_ones() as usize)
                        .sum();
                    BigUint::from(u8::from(parity & 1 != 0))
                }
                UnaryOp::PopCount => BigUint::from(
                    v.iter_u64_digits()
                        .map(|digit| digit.count_ones() as usize)
                        .sum::<usize>(),
                ),
                UnaryOp::CountLeadingZeros => {
                    BigUint::from(inner_width.saturating_sub(v.bits() as usize))
                }
                UnaryOp::CountTrailingZeros => {
                    let zeros = v
                        .iter_u64_digits()
                        .enumerate()
                        .find_map(|(index, digit)| {
                            (digit != 0).then_some(
                                index * u64::BITS as usize + digit.trailing_zeros() as usize,
                            )
                        })
                        .unwrap_or(inner_width)
                        .min(inner_width);
                    BigUint::from(zeros)
                }
                _ => return None,
            };
            (result & &width_mask, BigUint::from(0u32), width)
        }
        _ => return None,
    })
}

/// A fully-resolved constant value for one variable.
struct ConstVar {
    /// Combined payload (little-endian bit ordering: bit 0 = LSB).
    payload: BigUint,
    /// Combined 4-state mask.
    mask: BigUint,
    /// Sorted, merged driven ranges. Bits outside them retain their state.
    written: Vec<BitAccess>,
}

impl ConstVar {
    fn covers(&self, access: BitAccess) -> bool {
        let index = self.written.partition_point(|range| range.msb < access.lsb);
        self.written
            .get(index)
            .is_some_and(|range| range.lsb <= access.lsb && range.msb >= access.msb)
    }
}

/// Discovered compile-time constant variables that can be substituted into
/// other expressions sharing the same `SLTNodeArena`.
pub struct ConstantVars<A>(HashMap<A, ConstVar>);

impl<A: Clone + Eq + Hash + Debug + Display> ConstantVars<A> {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn contains(&self, var: &A) -> bool {
        self.0.contains_key(var)
    }

    /// Rewrite and algebraically simplify a single expression root using the
    /// discovered constant variables.
    pub fn rewrite_expr(
        &self,
        node: NodeId,
        arena: &mut SLTNodeArena<A>,
        four_state: bool,
        cache: &mut HashMap<NodeId, NodeId>,
    ) -> Result<NodeId, SLTNodeFactsError> {
        let mut ctx = SimplifyCtx::new(four_state);
        rewrite_and_simplify(node, arena, &self.0, cache, &mut ctx, true)
    }

    /// Create a stateful rewriter that shares caches (`rewrite_cache`,
    /// signedness, and effect memo tables) across many roots in the same arena.
    pub fn rewriter(&self, four_state: bool) -> ConstantRewriter<'_, A> {
        ConstantRewriter {
            const_vars: &self.0,
            cache: HashMap::default(),
            ctx: SimplifyCtx::new(four_state),
        }
    }
}

/// Reusable rewriter sharing memoization tables across multiple expression
/// roots in the same `SLTNodeArena`.
pub struct ConstantRewriter<'a, A> {
    const_vars: &'a HashMap<A, ConstVar>,
    cache: HashMap<NodeId, NodeId>,
    ctx: SimplifyCtx,
}

impl<A: Clone + Eq + Hash + Debug + Display> ConstantRewriter<'_, A> {
    pub fn rewrite(
        &mut self,
        node: NodeId,
        arena: &mut SLTNodeArena<A>,
    ) -> Result<NodeId, SLTNodeFactsError> {
        rewrite_and_simplify(
            node,
            arena,
            self.const_vars,
            &mut self.cache,
            &mut self.ctx,
            true,
        )
    }

    pub fn has_effect(&mut self, node: NodeId, arena: &SLTNodeArena<A>) -> bool {
        self.ctx.has_effect(node, arena)
    }
}

/// Cached O(1) amortized node facts used while simplifying a DAG.
struct SimplifyCtx {
    four_state: bool,
    /// 0 = unknown, 1 = false, 2 = true
    signed: Vec<u8>,
    /// 0 = unknown, 1 = false, 2 = true (contains Capture / ForFold / ForFoldGroup)
    effect: Vec<u8>,
    /// 0 = unknown, 1 = known-two-state, 2 = may produce X/Z even under two-state storage
    unknown: Vec<u8>,
}

impl SimplifyCtx {
    fn new(four_state: bool) -> Self {
        Self {
            four_state,
            signed: Vec::new(),
            effect: Vec::new(),
            unknown: Vec::new(),
        }
    }

    fn is_signed<A: Clone + Eq + Hash>(&mut self, root: NodeId, arena: &SLTNodeArena<A>) -> bool {
        if self.signed.len() < arena.len() {
            self.signed.resize(arena.len(), 0);
        }
        if self.signed[root.0] != 0 {
            return self.signed[root.0] == 2;
        }
        let mut stack = vec![(root, false)];
        while let Some((node, expanded)) = stack.pop() {
            if self.signed[node.0] != 0 {
                continue;
            }
            if !expanded {
                let deps: &[NodeId] = match arena.get(node) {
                    SLTNode::Input { signed, .. } | SLTNode::Constant(_, _, _, signed) => {
                        self.signed[node.0] = if *signed { 2 } else { 1 };
                        continue;
                    }
                    SLTNode::Binary(_, BinaryOp::DivS | BinaryOp::RemS, _)
                    | SLTNode::Unary(
                        UnaryOp::Float {
                            op: celox_design::FloatUnaryOp::ToSigned { .. },
                            ..
                        },
                        _,
                    )
                    | SLTNode::ForFold {
                        loop_signed: true,
                        result: crate::SLTForFoldResult::State(_),
                        ..
                    } => {
                        self.signed[node.0] = 2;
                        continue;
                    }
                    SLTNode::Binary(lhs, BinaryOp::Shl | BinaryOp::Shr | BinaryOp::Sar, _) => {
                        std::slice::from_ref(lhs)
                    }
                    SLTNode::Binary(
                        lhs,
                        BinaryOp::Add
                        | BinaryOp::Sub
                        | BinaryOp::Mul
                        | BinaryOp::And
                        | BinaryOp::Or
                        | BinaryOp::Xor,
                        rhs,
                    ) => {
                        stack.push((node, true));
                        if self.signed[rhs.0] == 0 {
                            stack.push((*rhs, false));
                        }
                        if self.signed[lhs.0] == 0 {
                            stack.push((*lhs, false));
                        }
                        continue;
                    }
                    SLTNode::Unary(
                        UnaryOp::Ident | UnaryOp::ToTwoState | UnaryOp::Minus | UnaryOp::BitNot,
                        inner,
                    )
                    | SLTNode::Capture { expr: inner, .. } => std::slice::from_ref(inner),
                    SLTNode::Mux {
                        then_expr,
                        else_expr,
                        ..
                    } => {
                        stack.push((node, true));
                        if self.signed[else_expr.0] == 0 {
                            stack.push((*else_expr, false));
                        }
                        if self.signed[then_expr.0] == 0 {
                            stack.push((*then_expr, false));
                        }
                        continue;
                    }
                    _ => {
                        self.signed[node.0] = 1;
                        continue;
                    }
                };
                stack.push((node, true));
                for &d in deps {
                    if self.signed[d.0] == 0 {
                        stack.push((d, false));
                    }
                }
            } else {
                let s = match arena.get(node) {
                    SLTNode::Binary(lhs, BinaryOp::Shl | BinaryOp::Shr | BinaryOp::Sar, _) => {
                        self.signed[lhs.0] == 2
                    }
                    SLTNode::Binary(lhs, _, rhs) => {
                        self.signed[lhs.0] == 2 && self.signed[rhs.0] == 2
                    }
                    SLTNode::Unary(_, inner) | SLTNode::Capture { expr: inner, .. } => {
                        self.signed[inner.0] == 2
                    }
                    SLTNode::Mux {
                        then_expr,
                        else_expr,
                        ..
                    } => self.signed[then_expr.0] == 2 && self.signed[else_expr.0] == 2,
                    _ => false,
                };
                self.signed[node.0] = if s { 2 } else { 1 };
            }
        }
        self.signed[root.0] == 2
    }

    fn has_effect<A: Clone + Eq + Hash>(&mut self, root: NodeId, arena: &SLTNodeArena<A>) -> bool {
        if self.effect.len() < arena.len() {
            self.effect.resize(arena.len(), 0);
        }
        if self.effect[root.0] != 0 {
            return self.effect[root.0] == 2;
        }
        let mut stack = vec![(root, false)];
        while let Some((node, expanded)) = stack.pop() {
            if self.effect[node.0] != 0 {
                continue;
            }
            if !expanded {
                match arena.get(node) {
                    SLTNode::Capture { .. }
                    | SLTNode::ForFold { .. }
                    | SLTNode::ForFoldGroup { .. } => {
                        self.effect[node.0] = 2;
                    }
                    SLTNode::Constant(..) => {
                        self.effect[node.0] = 1;
                    }
                    SLTNode::Input { index, .. } if index.is_empty() => {
                        self.effect[node.0] = 1;
                    }
                    other => {
                        stack.push((node, true));
                        for child in crate::canon::operands(other) {
                            if self.effect[child.0] == 0 {
                                stack.push((child, false));
                            }
                        }
                    }
                }
            } else {
                let eff = crate::canon::operands(arena.get(node))
                    .into_iter()
                    .any(|c| self.effect[c.0] == 2);
                self.effect[node.0] = if eff { 2 } else { 1 };
            }
        }
        self.effect[root.0] == 2
    }

    fn maybe_unknown<A: Clone + Eq + Hash>(
        &mut self,
        root: NodeId,
        arena: &SLTNodeArena<A>,
    ) -> bool {
        if self.four_state {
            return true;
        }
        if self.unknown.len() < arena.len() {
            self.unknown.resize(arena.len(), 0);
        }
        if self.unknown[root.0] != 0 {
            return self.unknown[root.0] == 2;
        }
        let mut stack = vec![(root, false)];
        while let Some((node, expanded)) = stack.pop() {
            if self.unknown[node.0] != 0 {
                continue;
            }
            if !expanded {
                match arena.get(node) {
                    SLTNode::Unary(UnaryOp::ToTwoState, _) => {
                        self.unknown[node.0] = 1;
                    }
                    SLTNode::Constant(_, mask, ..) => {
                        self.unknown[node.0] = if mask.is_zero() { 1 } else { 2 };
                    }
                    SLTNode::Input { index, .. } => {
                        self.unknown[node.0] = if index.is_empty() { 1 } else { 2 };
                    }
                    SLTNode::Unary(UnaryOp::FromPlanes, _)
                    | SLTNode::Binary(
                        _,
                        BinaryOp::EqWildcard
                        | BinaryOp::NeWildcard
                        | BinaryOp::DivU
                        | BinaryOp::DivS
                        | BinaryOp::RemU
                        | BinaryOp::RemS,
                        _,
                    )
                    | SLTNode::Capture { .. }
                    | SLTNode::ForFold { .. }
                    | SLTNode::ForFoldGroup { .. } => {
                        self.unknown[node.0] = 2;
                    }
                    SLTNode::Slice { expr, access }
                        if arena.node_width(*expr).is_none_or(|w| access.msb >= w) =>
                    {
                        self.unknown[node.0] = 2;
                    }
                    other => {
                        stack.push((node, true));
                        for child in crate::canon::operands(other) {
                            if self.unknown[child.0] == 0 {
                                stack.push((child, false));
                            }
                        }
                    }
                }
            } else {
                let unk = crate::canon::operands(arena.get(node))
                    .into_iter()
                    .any(|c| self.unknown[c.0] == 2);
                self.unknown[node.0] = if unk { 2 } else { 1 };
            }
        }
        self.unknown[root.0] == 2
    }
}

/// Inline constant variables: rewrite Input references → Constant nodes and
/// simplify constant expressions to a fixpoint.
///
/// Returns `true` if any rewriting or simplification was performed.
pub fn inline_constant_variables<A: Clone + Eq + Hash + Debug + Display>(
    paths: &mut [LogicPath<A>],
    arena: &mut SLTNodeArena<A>,
) -> Result<bool, SLTNodeFactsError> {
    Ok(inline_constant_variables_with_options(paths, arena, true, true, &HashSet::default())?.0)
}

/// Fixpoint constant propagation and algebraic simplification with explicit
/// four-state mode, optional algebraic simplification, and externally-excluded
/// variables (e.g. FF/process/port targets when invoked before event lowering).
pub fn inline_constant_variables_with_options<A: Clone + Eq + Hash + Debug + Display>(
    paths: &mut [LogicPath<A>],
    arena: &mut SLTNodeArena<A>,
    four_state: bool,
    simplify: bool,
    excluded: &HashSet<A>,
) -> Result<(bool, ConstantVars<A>), SLTNodeFactsError> {
    // Pre-scan arena reads once: rewriting never introduces a new Input variable
    // or a wider/indexed read that was not already present.
    let mut dynamic_indexed: HashSet<A> = HashSet::default();
    let mut read_accesses: HashMap<A, Vec<BitAccess>> = HashMap::default();
    for node in arena.iter() {
        if let SLTNode::Input {
            variable,
            index,
            access,
            ..
        } = node
        {
            if !index.is_empty() {
                dynamic_indexed.insert(variable.clone());
            } else {
                read_accesses
                    .entry(variable.clone())
                    .or_default()
                    .push(*access);
            }
        }
    }

    // Exclude variables bound as `local_inputs` in any LogicPath so local
    // bindings are never substituted by module-level constants.
    for path in paths.iter() {
        for (local_var, _) in &path.local_inputs {
            dynamic_indexed.insert(local_var.clone());
        }
    }

    let mut ctx = SimplifyCtx::new(four_state);
    let mut eval_cache: HashMap<NodeId, ConstEval> = HashMap::default();
    let mut any_changed = false;
    let mut all_const_vars: HashMap<A, ConstVar> = HashMap::default();
    let mut rewrite_cache: HashMap<NodeId, NodeId> = HashMap::default();

    // Pass 0: algebraically simplify expressions already containing constants
    // (such as parameter-tied Mux(0, ..., ...) or 0 & x) so downstream wires
    // become constant on the first discovery round.
    if simplify {
        let empty = HashMap::default();
        for path in paths.iter_mut() {
            if matches!(path.target, LogicPathTarget::Process { .. }) {
                continue;
            }
            if contains_legacy_fold(path.expr, arena) {
                continue;
            }
            let new_expr =
                rewrite_and_simplify(path.expr, arena, &empty, &mut rewrite_cache, &mut ctx, true)?;
            if new_expr != path.expr {
                path.expr = new_expr;
                prune_dead_sources(path, arena);
                any_changed = true;
            }
        }
    }

    const MAX_ITERATIONS: usize = 16;
    for _ in 0..MAX_ITERATIONS {
        // 1. Identify newly-constant variables whose every LogicPath target is
        //    a known constant expression covering all reads.
        let mut const_candidates: HashMap<A, Vec<(BitAccess, NodeId)>> = HashMap::default();
        let mut non_const: HashSet<A> = HashSet::default();

        for path in paths.iter() {
            let Some(target) = path.target.var() else {
                continue;
            };
            let var = &target.id;
            if all_const_vars.contains_key(var)
                || non_const.contains(var)
                || excluded.contains(var)
                || dynamic_indexed.contains(var)
            {
                continue;
            }
            let is_known_const = matches!(arena.get(path.expr), SLTNode::Constant(_, m, ..) if m.is_zero())
                || (!simplify
                    && eval_const_expr_memo(path.expr, arena, &mut eval_cache)
                        .as_ref()
                        .is_some_and(|(_, m, _)| m.is_zero()));
            if is_known_const {
                const_candidates
                    .entry(var.clone())
                    .or_default()
                    .push((target.access, path.expr));
            } else {
                non_const.insert(var.clone());
                const_candidates.remove(var);
            }
        }

        if const_candidates.is_empty() {
            break;
        }

        let mut new_const_vars: HashMap<A, ConstVar> = HashMap::default();
        'candidate: for (var, mut entries) in const_candidates {
            entries.sort_unstable_by_key(|(access, _)| access.lsb);
            // Reject overlapping constant drivers on the same variable.
            for pair in entries.windows(2) {
                if pair[1].0.lsb <= pair[0].0.msb {
                    continue 'candidate;
                }
            }
            let total_width: usize = entries
                .iter()
                .map(|(access, _)| access.msb + 1)
                .max()
                .unwrap_or(0);
            if total_width == 0 {
                continue;
            }

            let mut payload = BigUint::zero();
            let mut mask = BigUint::zero();

            for &(access, expr) in &entries {
                let Some((val, msk, expr_w)) =
                    eval_const_expr_memo(expr, arena, &mut eval_cache).clone()
                else {
                    continue 'candidate;
                };
                let entry_width = access.msb - access.lsb + 1;
                if expr_w < entry_width && ctx.is_signed(expr, arena) {
                    continue 'candidate;
                }
                let entry_mask_bits = all_ones_biguint(entry_width);
                payload |= (&val & &entry_mask_bits) << access.lsb;
                mask |= (&msk & &entry_mask_bits) << access.lsb;
            }

            if !mask.is_zero() {
                continue;
            }

            let mut written: Vec<_> = entries.iter().map(|(access, _)| *access).collect();
            written.dedup_by(|next, previous| {
                if next.lsb <= previous.msb.saturating_add(1) {
                    previous.msb = previous.msb.max(next.msb);
                    true
                } else {
                    false
                }
            });

            let cv = ConstVar {
                payload,
                mask,
                written,
            };
            if let Some(reads) = read_accesses.get(&var)
                && reads.iter().any(|&access| !cv.covers(access))
            {
                continue;
            }
            new_const_vars.insert(var, cv);
        }

        if new_const_vars.is_empty() {
            break;
        }

        for (k, v) in new_const_vars {
            all_const_vars.insert(k, v);
        }

        // Only nodes that depend on newly-constant variables need fresh cache entries;
        // clearing the per-round cache is O(touched) because we only walk paths whose
        // sources intersect `all_const_vars`.
        rewrite_cache.clear();
        let mut round_changed = false;
        for path in paths.iter_mut() {
            if matches!(path.target, LogicPathTarget::Process { .. }) {
                continue;
            }
            if !path
                .sources
                .iter()
                .any(|s| all_const_vars.contains_key(&s.id))
            {
                continue;
            }
            if contains_legacy_fold(path.expr, arena) {
                continue;
            }
            let new_expr = rewrite_and_simplify(
                path.expr,
                arena,
                &all_const_vars,
                &mut rewrite_cache,
                &mut ctx,
                simplify,
            )?;
            if new_expr != path.expr {
                path.expr = new_expr;
                prune_dead_sources(path, arena);
                round_changed = true;
                any_changed = true;
            }
        }
        if !round_changed {
            break;
        }
    }

    // Note: we do NOT remove LogicPaths that target constant variables.
    // Their Stores must persist so that other EUs (FF evaluation / time-zero
    // observers) reading from working memory see the correct values. Because
    // their sources are empty, the settle scheduler places them in an
    // input-free partition that executes only at startup.
    Ok((any_changed, ConstantVars(all_const_vars)))
}

fn prune_dead_sources<A: Clone + Eq + Hash>(path: &mut LogicPath<A>, arena: &SLTNodeArena<A>) {
    let mut live: HashSet<A> = HashSet::default();
    let mut pending = vec![path.expr];
    pending.extend(path.pre_lower_nodes.iter().copied());
    for (local_var, local_expr) in &path.local_inputs {
        live.insert(local_var.clone());
        pending.push(*local_expr);
    }
    let mut visited = HashSet::default();
    while let Some(node) = pending.pop() {
        if !visited.insert(node) {
            continue;
        }
        match arena.get(node) {
            SLTNode::Input {
                variable, index, ..
            } => {
                live.insert(variable.clone());
                pending.extend(index.iter().map(|entry| entry.node));
            }
            SLTNode::Constant(..) => {}
            SLTNode::Binary(lhs, _, rhs) => pending.extend([*lhs, *rhs]),
            SLTNode::Unary(_, child)
            | SLTNode::Slice { expr: child, .. }
            | SLTNode::Capture { expr: child, .. } => pending.push(*child),
            SLTNode::Mux {
                cond,
                then_expr,
                else_expr,
            } => pending.extend([*cond, *then_expr, *else_expr]),
            SLTNode::Concat(parts) => pending.extend(parts.iter().map(|(child, _)| *child)),
            SLTNode::ForFoldGroup {
                entry_guard,
                states,
                ..
            } => {
                pending.push(*entry_guard);
                for state in states {
                    pending.push(state.initial);
                    pending.push(state.update);
                }
            }
            SLTNode::ForFold { .. } => {
                // Legacy folds are never pruned.
                return;
            }
        }
    }
    path.sources.retain(|src| live.contains(&src.id));
    path.previous_sources.retain(|src| live.contains(&src.id));
    path.address_sources.retain(|src| live.contains(&src.id));
}

fn contains_legacy_fold<A: Clone + Eq + Hash>(root: NodeId, arena: &SLTNodeArena<A>) -> bool {
    let mut pending = vec![root];
    let mut visited = HashSet::default();
    while let Some(node) = pending.pop() {
        if !visited.insert(node) {
            continue;
        }
        match arena.get(node) {
            SLTNode::ForFold { .. } => return true,
            SLTNode::Binary(lhs, _, rhs) => pending.extend([*lhs, *rhs]),
            SLTNode::Unary(_, child)
            | SLTNode::Slice { expr: child, .. }
            | SLTNode::Capture { expr: child, .. } => pending.push(*child),
            SLTNode::Mux {
                cond,
                then_expr,
                else_expr,
            } => pending.extend([*cond, *then_expr, *else_expr]),
            SLTNode::Concat(parts) => pending.extend(parts.iter().map(|(child, _)| *child)),
            SLTNode::Input { index, .. } => pending.extend(index.iter().map(|entry| entry.node)),
            // Grouped folds cannot contain legacy folds (verified at allocation).
            SLTNode::ForFoldGroup { .. } | SLTNode::Constant(..) => {}
        }
    }
    false
}

fn is_known_zero<A: Clone + Eq + Hash>(node: NodeId, arena: &SLTNodeArena<A>) -> bool {
    matches!(arena.get(node), SLTNode::Constant(v, m, ..) if v.is_zero() && m.is_zero())
}

fn is_known_one<A: Clone + Eq + Hash>(node: NodeId, arena: &SLTNodeArena<A>) -> bool {
    matches!(arena.get(node), SLTNode::Constant(v, m, ..) if m.is_zero() && v.to_u64() == Some(1))
}

fn is_known_nonzero<A: Clone + Eq + Hash>(node: NodeId, arena: &SLTNodeArena<A>) -> bool {
    matches!(arena.get(node), SLTNode::Constant(v, m, ..) if !v.is_zero() && m.is_zero())
}

fn is_known_all_ones<A: Clone + Eq + Hash>(
    node: NodeId,
    width: usize,
    arena: &SLTNodeArena<A>,
) -> bool {
    matches!(
        arena.get(node),
        SLTNode::Constant(v, m, w, _) if *w == width && m.is_zero() && is_all_ones(v, width)
    )
}

fn known_const_u<A: Clone + Eq + Hash>(
    node: NodeId,
    expected_width: usize,
    arena: &SLTNodeArena<A>,
) -> Option<BigUint> {
    let SLTNode::Constant(v, m, w, _) = arena.get(node) else {
        return None;
    };
    if *w != expected_width || !m.is_zero() {
        return None;
    }
    Some(v & all_ones_biguint(expected_width))
}

/// Conservative inclusive upper bound on the unsigned value of `node` when its
/// width is at most 128 bits. Used to fold tautological bounds checks and
/// redundant bit masks in two-state expressions.
fn unsigned_upper_bound<A: Clone + Eq + Hash>(
    node: NodeId,
    arena: &SLTNodeArena<A>,
    depth: usize,
) -> Option<BigUint> {
    let w = arena.node_width(node)?;
    if w == 0 || w > 128 {
        return None;
    }
    if depth == 0 {
        return Some(all_ones_biguint(w));
    }
    match arena.get(node) {
        SLTNode::Constant(v, m, cw, _) if *cw == w && m.is_zero() => Some(v & all_ones_biguint(w)),
        SLTNode::Unary(UnaryOp::Ident | UnaryOp::ToTwoState, inner)
            if arena.node_width(*inner) == Some(w) =>
        {
            unsigned_upper_bound(*inner, arena, depth - 1)
        }
        SLTNode::Concat(parts) => {
            let mut idx = 0usize;
            while idx < parts.len() {
                let (part, pw) = parts[idx];
                if pw == 0 || is_known_zero(part, arena) {
                    idx += 1;
                } else {
                    break;
                }
            }
            let rem = &parts[idx..];
            let rem_w: usize = rem.iter().map(|&(_, pw)| pw).sum();
            if rem_w == 0 {
                return Some(BigUint::zero());
            }
            if rem.len() == 1
                && arena.node_width(rem[0].0) == Some(rem[0].1)
                && let Some(ub) = unsigned_upper_bound(rem[0].0, arena, depth - 1)
            {
                return Some(ub);
            }
            Some(all_ones_biguint(rem_w))
        }
        SLTNode::Slice { expr, access } if access.lsb == 0 => {
            if let Some(ub) = unsigned_upper_bound(*expr, arena, depth - 1)
                && ub.bits() <= w as u64
            {
                return Some(ub);
            }
            Some(all_ones_biguint(w))
        }
        SLTNode::Binary(l, BinaryOp::And, r)
            if arena.node_width(*l) == Some(w) && arena.node_width(*r) == Some(w) =>
        {
            match (
                unsigned_upper_bound(*l, arena, depth - 1),
                unsigned_upper_bound(*r, arena, depth - 1),
            ) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => Some(all_ones_biguint(w)),
            }
        }
        SLTNode::Binary(l, BinaryOp::Add, r)
            if arena.node_width(*l) == Some(w) && arena.node_width(*r) == Some(w) =>
        {
            if let (Some(a), Some(b)) = (
                unsigned_upper_bound(*l, arena, depth - 1),
                unsigned_upper_bound(*r, arena, depth - 1),
            ) {
                let sum = a + b;
                if sum.bits() <= w as u64 {
                    return Some(sum);
                }
            }
            Some(all_ones_biguint(w))
        }
        SLTNode::Binary(l, BinaryOp::Mul, r)
            if arena.node_width(*l) == Some(w) && arena.node_width(*r) == Some(w) =>
        {
            if let (Some(a), Some(b)) = (
                unsigned_upper_bound(*l, arena, depth - 1),
                unsigned_upper_bound(*r, arena, depth - 1),
            ) {
                let prod = a * b;
                if prod.bits() <= w as u64 {
                    return Some(prod);
                }
            }
            Some(all_ones_biguint(w))
        }
        SLTNode::Mux {
            then_expr,
            else_expr,
            ..
        } if arena.node_width(*then_expr) == Some(w) && arena.node_width(*else_expr) == Some(w) => {
            if let (Some(a), Some(b)) = (
                unsigned_upper_bound(*then_expr, arena, depth - 1),
                unsigned_upper_bound(*else_expr, arena, depth - 1),
            ) {
                return Some(a.max(b));
            }
            Some(all_ones_biguint(w))
        }
        _ => Some(all_ones_biguint(w)),
    }
}

fn check_replace<A: Clone + Eq + Hash>(
    orig: NodeId,
    candidate: NodeId,
    orig_w: usize,
    orig_signed: bool,
    arena: &SLTNodeArena<A>,
    ctx: &mut SimplifyCtx,
) -> bool {
    arena.node_width(candidate) == Some(orig_w)
        && ctx.is_signed(candidate, arena) == orig_signed
        && (crate::canon::signed_register(arena, orig)
            || !crate::canon::signed_register(arena, candidate))
}

/// Try to algebraically simplify a rebuilt node while preserving its exact
/// width and signedness (`bound_signed`).
fn simplify_node<A: Clone + Eq + Hash + Debug + Display>(
    orig: NodeId,
    node: NodeId,
    arena: &mut SLTNodeArena<A>,
    ctx: &mut SimplifyCtx,
) -> Result<NodeId, SLTNodeFactsError> {
    let orig_w = get_width(orig, arena);
    let orig_signed = ctx.is_signed(orig, arena);

    match arena.get(node).clone() {
        SLTNode::Constant(..) => return Ok(node),
        SLTNode::Mux {
            cond,
            then_expr,
            else_expr,
        } => {
            if let SLTNode::Constant(cv, cm, _, _) = arena.get(cond)
                && cm.is_zero()
            {
                let (chosen, discarded) = if !cv.is_zero() {
                    (then_expr, else_expr)
                } else {
                    (else_expr, then_expr)
                };
                if !ctx.has_effect(discarded, arena)
                    && check_replace(orig, chosen, orig_w, orig_signed, arena, ctx)
                {
                    return Ok(chosen);
                }
            }
            if !ctx.four_state
                && then_expr == else_expr
                && !ctx.has_effect(cond, arena)
                && check_replace(orig, then_expr, orig_w, orig_signed, arena, ctx)
            {
                return Ok(then_expr);
            }
        }
        SLTNode::Binary(l, op, r) => {
            if matches!(arena.get(l), SLTNode::Constant(_, lm, ..) if lm.is_zero())
                && matches!(arena.get(r), SLTNode::Constant(_, rm, ..) if rm.is_zero())
                && let Some((v, m, w)) = eval_const_expr(node, arena)
                && m.is_zero()
                && w == orig_w
            {
                return arena.alloc(SLTNode::Constant(v, m, w, orig_signed));
            }
            let lw = get_width(l, arena);
            let rw = get_width(r, arena);
            match op {
                BinaryOp::And if lw == orig_w && rw == orig_w => {
                    if (is_known_zero(l, arena) && !ctx.has_effect(r, arena))
                        || (is_known_zero(r, arena) && !ctx.has_effect(l, arena))
                    {
                        return arena.alloc(SLTNode::Constant(
                            BigUint::zero(),
                            BigUint::zero(),
                            orig_w,
                            orig_signed,
                        ));
                    }
                    if !ctx.four_state {
                        if is_known_all_ones(l, orig_w, arena)
                            && check_replace(orig, r, orig_w, orig_signed, arena, ctx)
                        {
                            return Ok(r);
                        }
                        if is_known_all_ones(r, orig_w, arena)
                            && check_replace(orig, l, orig_w, orig_signed, arena, ctx)
                        {
                            return Ok(l);
                        }
                        if l == r
                            && !ctx.has_effect(l, arena)
                            && check_replace(orig, l, orig_w, orig_signed, arena, ctx)
                        {
                            return Ok(l);
                        }
                        if let Some(rv) = known_const_u(r, orig_w, arena)
                            && !ctx.maybe_unknown(l, arena)
                            && let Some(ub_l) = unsigned_upper_bound(l, arena, 4)
                            && check_replace(orig, l, orig_w, orig_signed, arena, ctx)
                        {
                            let cover = all_ones_biguint(ub_l.bits() as usize);
                            if (&rv & &cover) == cover {
                                return Ok(l);
                            }
                        }
                        if let Some(lv) = known_const_u(l, orig_w, arena)
                            && !ctx.maybe_unknown(r, arena)
                            && let Some(ub_r) = unsigned_upper_bound(r, arena, 4)
                            && check_replace(orig, r, orig_w, orig_signed, arena, ctx)
                        {
                            let cover = all_ones_biguint(ub_r.bits() as usize);
                            if (&lv & &cover) == cover {
                                return Ok(r);
                            }
                        }
                    }
                }
                BinaryOp::Or if lw == orig_w && rw == orig_w => {
                    if (is_known_all_ones(l, orig_w, arena) && !ctx.has_effect(r, arena))
                        || (is_known_all_ones(r, orig_w, arena) && !ctx.has_effect(l, arena))
                    {
                        return arena.alloc(SLTNode::Constant(
                            all_ones_biguint(orig_w),
                            BigUint::zero(),
                            orig_w,
                            orig_signed,
                        ));
                    }
                    if !ctx.four_state {
                        if is_known_zero(l, arena)
                            && check_replace(orig, r, orig_w, orig_signed, arena, ctx)
                        {
                            return Ok(r);
                        }
                        if is_known_zero(r, arena)
                            && check_replace(orig, l, orig_w, orig_signed, arena, ctx)
                        {
                            return Ok(l);
                        }
                        if l == r
                            && !ctx.has_effect(l, arena)
                            && check_replace(orig, l, orig_w, orig_signed, arena, ctx)
                        {
                            return Ok(l);
                        }
                    }
                }
                BinaryOp::Xor if !ctx.four_state && lw == orig_w && rw == orig_w => {
                    if is_known_zero(l, arena)
                        && check_replace(orig, r, orig_w, orig_signed, arena, ctx)
                    {
                        return Ok(r);
                    }
                    if is_known_zero(r, arena)
                        && check_replace(orig, l, orig_w, orig_signed, arena, ctx)
                    {
                        return Ok(l);
                    }
                }
                BinaryOp::LogicAnd if orig_w == 1 => {
                    if (is_known_zero(l, arena) && !ctx.has_effect(r, arena))
                        || (is_known_zero(r, arena) && !ctx.has_effect(l, arena))
                    {
                        return arena.alloc(SLTNode::Constant(
                            BigUint::zero(),
                            BigUint::zero(),
                            1,
                            orig_signed,
                        ));
                    }
                    if !ctx.four_state {
                        if is_known_nonzero(l, arena)
                            && rw == 1
                            && check_replace(orig, r, 1, orig_signed, arena, ctx)
                        {
                            return Ok(r);
                        }
                        if is_known_nonzero(r, arena)
                            && lw == 1
                            && check_replace(orig, l, 1, orig_signed, arena, ctx)
                        {
                            return Ok(l);
                        }
                    }
                }
                BinaryOp::LogicOr if orig_w == 1 => {
                    if (is_known_nonzero(l, arena) && !ctx.has_effect(r, arena))
                        || (is_known_nonzero(r, arena) && !ctx.has_effect(l, arena))
                    {
                        return arena.alloc(SLTNode::Constant(
                            BigUint::from(1u8),
                            BigUint::zero(),
                            1,
                            orig_signed,
                        ));
                    }
                    if !ctx.four_state {
                        if is_known_zero(l, arena)
                            && rw == 1
                            && check_replace(orig, r, 1, orig_signed, arena, ctx)
                        {
                            return Ok(r);
                        }
                        if is_known_zero(r, arena)
                            && lw == 1
                            && check_replace(orig, l, 1, orig_signed, arena, ctx)
                        {
                            return Ok(l);
                        }
                    }
                }
                BinaryOp::Add if !ctx.four_state && lw == orig_w && rw == orig_w => {
                    if is_known_zero(l, arena)
                        && check_replace(orig, r, orig_w, orig_signed, arena, ctx)
                    {
                        return Ok(r);
                    }
                    if is_known_zero(r, arena)
                        && check_replace(orig, l, orig_w, orig_signed, arena, ctx)
                    {
                        return Ok(l);
                    }
                }
                BinaryOp::Sub if !ctx.four_state && lw == orig_w && rw == orig_w => {
                    if is_known_zero(r, arena)
                        && check_replace(orig, l, orig_w, orig_signed, arena, ctx)
                    {
                        return Ok(l);
                    }
                }
                BinaryOp::Mul if !ctx.four_state && lw == orig_w && rw == orig_w => {
                    if (is_known_zero(l, arena) && !ctx.has_effect(r, arena))
                        || (is_known_zero(r, arena) && !ctx.has_effect(l, arena))
                    {
                        return arena.alloc(SLTNode::Constant(
                            BigUint::zero(),
                            BigUint::zero(),
                            orig_w,
                            orig_signed,
                        ));
                    }
                    if is_known_one(l, arena)
                        && check_replace(orig, r, orig_w, orig_signed, arena, ctx)
                    {
                        return Ok(r);
                    }
                    if is_known_one(r, arena)
                        && check_replace(orig, l, orig_w, orig_signed, arena, ctx)
                    {
                        return Ok(l);
                    }
                }
                BinaryOp::Shl | BinaryOp::Shr | BinaryOp::Sar
                    if !ctx.four_state && lw == orig_w =>
                {
                    if is_known_zero(r, arena)
                        && check_replace(orig, l, orig_w, orig_signed, arena, ctx)
                    {
                        return Ok(l);
                    }
                    if is_known_zero(l, arena) && !ctx.has_effect(r, arena) {
                        return arena.alloc(SLTNode::Constant(
                            BigUint::zero(),
                            BigUint::zero(),
                            orig_w,
                            orig_signed,
                        ));
                    }
                }
                BinaryOp::GeU | BinaryOp::LtU | BinaryOp::LeU | BinaryOp::GtU
                    if !ctx.four_state
                        && orig_w == 1
                        && lw == rw
                        && !ctx.has_effect(l, arena)
                        && !ctx.has_effect(r, arena)
                        && !ctx.maybe_unknown(l, arena)
                        && !ctx.maybe_unknown(r, arena) =>
                {
                    let folded = match op {
                        BinaryOp::GeU if is_known_zero(r, arena) => Some(true),
                        BinaryOp::LtU if is_known_zero(r, arena) => Some(false),
                        BinaryOp::LeU if is_known_zero(l, arena) => Some(true),
                        BinaryOp::GtU if is_known_zero(l, arena) => Some(false),
                        _ => {
                            if let Some(rv) = known_const_u(r, rw, arena)
                                && let Some(ub_l) = unsigned_upper_bound(l, arena, 4)
                            {
                                match op {
                                    BinaryOp::LeU if ub_l <= rv => Some(true),
                                    BinaryOp::LtU if ub_l < rv => Some(true),
                                    BinaryOp::GtU if ub_l <= rv => Some(false),
                                    BinaryOp::GeU if ub_l < rv => Some(false),
                                    _ => None,
                                }
                            } else if let Some(lv) = known_const_u(l, lw, arena)
                                && let Some(ub_r) = unsigned_upper_bound(r, arena, 4)
                            {
                                match op {
                                    BinaryOp::GeU if lv >= ub_r => Some(true),
                                    BinaryOp::GtU if lv > ub_r => Some(true),
                                    BinaryOp::LtU if lv >= ub_r => Some(false),
                                    BinaryOp::LeU if lv > ub_r => Some(false),
                                    _ => None,
                                }
                            } else {
                                None
                            }
                        }
                    };
                    if let Some(val) = folded {
                        return arena.alloc(SLTNode::Constant(
                            BigUint::from(u8::from(val)),
                            BigUint::zero(),
                            1,
                            orig_signed,
                        ));
                    }
                }
                BinaryOp::LtS | BinaryOp::GeS | BinaryOp::LeS | BinaryOp::GtS
                    if !ctx.four_state
                        && orig_w == 1
                        && lw == rw
                        && lw >= 1
                        && !ctx.has_effect(l, arena)
                        && !ctx.has_effect(r, arena)
                        && !ctx.maybe_unknown(l, arena)
                        && !ctx.maybe_unknown(r, arena) =>
                {
                    let sign_bit = BigUint::from(1u8) << (lw - 1);
                    let folded = if let Some(rv) = known_const_u(r, rw, arena)
                        && rv < sign_bit
                        && let Some(ub_l) = unsigned_upper_bound(l, arena, 4)
                        && ub_l < sign_bit
                    {
                        match op {
                            BinaryOp::LtS if rv.is_zero() => Some(false),
                            BinaryOp::GeS if rv.is_zero() => Some(true),
                            BinaryOp::LeS if ub_l <= rv => Some(true),
                            BinaryOp::LtS if ub_l < rv => Some(true),
                            BinaryOp::GtS if ub_l <= rv => Some(false),
                            BinaryOp::GeS if ub_l < rv => Some(false),
                            _ => None,
                        }
                    } else if let Some(lv) = known_const_u(l, lw, arena)
                        && lv < sign_bit
                        && let Some(ub_r) = unsigned_upper_bound(r, arena, 4)
                        && ub_r < sign_bit
                    {
                        match op {
                            BinaryOp::LeS if lv.is_zero() => Some(true),
                            BinaryOp::GtS if lv.is_zero() => Some(false),
                            BinaryOp::GeS if lv >= ub_r => Some(true),
                            BinaryOp::GtS if lv > ub_r => Some(true),
                            BinaryOp::LtS if lv >= ub_r => Some(false),
                            BinaryOp::LeS if lv > ub_r => Some(false),
                            _ => None,
                        }
                    } else {
                        None
                    };
                    if let Some(val) = folded {
                        return arena.alloc(SLTNode::Constant(
                            BigUint::from(u8::from(val)),
                            BigUint::zero(),
                            1,
                            orig_signed,
                        ));
                    }
                }
                BinaryOp::Eq | BinaryOp::Ne
                    if !ctx.four_state
                        && orig_w == 1
                        && lw == rw
                        && !ctx.has_effect(l, arena)
                        && !ctx.has_effect(r, arena)
                        && !ctx.maybe_unknown(l, arena)
                        && !ctx.maybe_unknown(r, arena) =>
                {
                    let impossible = (known_const_u(r, rw, arena)
                        .zip(unsigned_upper_bound(l, arena, 4))
                        .is_some_and(|(rv, ub_l)| ub_l < rv))
                        || (known_const_u(l, lw, arena)
                            .zip(unsigned_upper_bound(r, arena, 4))
                            .is_some_and(|(lv, ub_r)| ub_r < lv));
                    if impossible {
                        return arena.alloc(SLTNode::Constant(
                            BigUint::from(u8::from(matches!(op, BinaryOp::Ne))),
                            BigUint::zero(),
                            1,
                            orig_signed,
                        ));
                    }
                }
                _ => {}
            }
        }
        SLTNode::Unary(op, inner) => {
            // Only fold unary ops on known two-state constants (`im == 0`), and
            // never fold `signed_register` ops (`ToTwoState`, `ToPlanes`,
            // `Float`) when `orig_signed` is true, because `SLTNode::Constant`
            // lowers to an unsigned SIR register while those ops allocate a
            // signed `RegisterType::Bit { signed: true }`.
            let keeps_signed_reg = orig_signed
                && matches!(
                    op,
                    UnaryOp::ToTwoState | UnaryOp::ToPlanes | UnaryOp::Float { .. }
                );
            if !keeps_signed_reg
                && matches!(arena.get(inner), SLTNode::Constant(_, im, ..) if im.is_zero())
                && let Some((v, m, w)) = eval_const_expr(node, arena)
                && m.is_zero()
                && w == orig_w
            {
                return arena.alloc(SLTNode::Constant(v, m, w, orig_signed));
            }
            if !ctx.four_state
                && matches!(op, UnaryOp::Ident)
                && check_replace(orig, inner, orig_w, orig_signed, arena, ctx)
            {
                return Ok(inner);
            }
        }
        SLTNode::Slice { expr, access } => {
            if matches!(arena.get(expr), SLTNode::Constant(_, em, ..) if em.is_zero())
                && let Some((v, m, w)) = eval_const_expr(node, arena)
                && m.is_zero()
                && w == orig_w
            {
                return arena.alloc(SLTNode::Constant(v, m, w, orig_signed));
            }
            if access.lsb == 0
                && arena.node_width(expr) == Some(orig_w)
                && check_replace(orig, expr, orig_w, orig_signed, arena, ctx)
            {
                return Ok(expr);
            }
            match arena.get(expr).clone() {
                SLTNode::Slice {
                    expr: inner,
                    access: inner_acc,
                } if inner_acc
                    .lsb
                    .checked_add(access.msb)
                    .is_some_and(|msb| msb <= inner_acc.msb) =>
                {
                    let composed = arena.alloc(SLTNode::Slice {
                        expr: inner,
                        access: BitAccess::new(
                            inner_acc.lsb + access.lsb,
                            inner_acc.lsb + access.msb,
                        ),
                    })?;
                    return simplify_node(orig, composed, arena, ctx);
                }
                SLTNode::Concat(parts) if parts.iter().all(|&(p, _)| !ctx.has_effect(p, arena)) => {
                    let total_w: usize = parts.iter().map(|&(_, w)| w).sum();
                    let mut rem = total_w;
                    let mut single_part = None;
                    let mut all_overlapping_const = true;
                    let mut const_val = BigUint::zero();
                    let mut const_mask = BigUint::zero();
                    let mut covered = 0usize;
                    for &(part, part_w) in &parts {
                        if part_w == 0 {
                            continue;
                        }
                        let part_lsb = rem - part_w;
                        let part_msb = rem - 1;
                        rem = part_lsb;
                        if access.lsb > part_msb || access.msb < part_lsb {
                            continue;
                        }
                        if access.lsb >= part_lsb && access.msb <= part_msb {
                            single_part = Some((part, part_w, part_lsb));
                        }
                        let ov_lsb = access.lsb.max(part_lsb);
                        let ov_msb = access.msb.min(part_msb);
                        let ov_w = ov_msb - ov_lsb + 1;
                        covered += ov_w;
                        if all_overlapping_const {
                            if let SLTNode::Constant(v, m, _, _) = arena.get(part) {
                                let part_mask = all_ones_biguint(part_w);
                                let pv = v & &part_mask;
                                let pm = m & &part_mask;
                                let shift_in_part = ov_lsb - part_lsb;
                                let ov_mask = all_ones_biguint(ov_w);
                                let dest_shift = ov_lsb - access.lsb;
                                const_val |= ((&pv >> shift_in_part) & &ov_mask) << dest_shift;
                                const_mask |= ((&pm >> shift_in_part) & &ov_mask) << dest_shift;
                            } else {
                                all_overlapping_const = false;
                            }
                        }
                    }
                    if all_overlapping_const && const_mask.is_zero() && covered == orig_w {
                        return arena.alloc(SLTNode::Constant(
                            const_val,
                            const_mask,
                            orig_w,
                            orig_signed,
                        ));
                    }
                    if let Some((part, part_w, part_lsb)) = single_part
                        && arena.node_width(part) == Some(part_w)
                    {
                        let sub_lsb = access.lsb - part_lsb;
                        let sub_msb = access.msb - part_lsb;
                        if sub_lsb == 0
                            && sub_msb + 1 == part_w
                            && check_replace(orig, part, orig_w, orig_signed, arena, ctx)
                        {
                            return Ok(part);
                        }
                        let sliced = arena.alloc(SLTNode::Slice {
                            expr: part,
                            access: BitAccess::new(sub_lsb, sub_msb),
                        })?;
                        return simplify_node(orig, sliced, arena, ctx);
                    }
                }
                _ => {}
            }
        }
        SLTNode::Concat(parts) => {
            if !ctx.four_state
                && parts.len() == 1
                && parts[0].1 == orig_w
                && check_replace(orig, parts[0].0, orig_w, orig_signed, arena, ctx)
            {
                return Ok(parts[0].0);
            }
            if parts
                .iter()
                .all(|&(p, _)| matches!(arena.get(p), SLTNode::Constant(_, pm, ..) if pm.is_zero()))
                && let Some((v, m, w)) = eval_const_expr(node, arena)
                && m.is_zero()
                && w == orig_w
            {
                return arena.alloc(SLTNode::Constant(v, m, w, orig_signed));
            }
        }
        _ => {}
    }

    Ok(node)
}

/// Iteratively rewrite an expression DAG in postorder, replacing constant
/// variable inputs with `Constant` nodes and algebraically simplifying every
/// rebuilt node.
fn rewrite_and_simplify<A: Clone + Eq + Hash + Debug + Display>(
    root: NodeId,
    arena: &mut SLTNodeArena<A>,
    const_vars: &HashMap<A, ConstVar>,
    cache: &mut HashMap<NodeId, NodeId>,
    ctx: &mut SimplifyCtx,
    simplify: bool,
) -> Result<NodeId, SLTNodeFactsError> {
    if let Some(&cached) = cache.get(&root) {
        return Ok(cached);
    }

    let mut stack = vec![(root, false)];
    while let Some((node, expanded)) = stack.pop() {
        if cache.contains_key(&node) {
            continue;
        }
        if !expanded {
            match arena.get(node) {
                SLTNode::Constant(..) | SLTNode::ForFold { .. } => {
                    cache.insert(node, node);
                }
                SLTNode::Input {
                    variable,
                    signed,
                    index,
                    access,
                } if index.is_empty() => {
                    let result = if let Some(cv) = const_vars.get(variable) {
                        let width = access.msb - access.lsb + 1;
                        let bit_mask = all_ones_biguint(width);
                        let val = (&cv.payload >> access.lsb) & &bit_mask;
                        let msk = (&cv.mask >> access.lsb) & &bit_mask;
                        let signed = *signed;
                        arena.alloc(SLTNode::Constant(val, msk, width, signed))?
                    } else {
                        node
                    };
                    cache.insert(node, result);
                }
                SLTNode::ForFoldGroup {
                    loop_var,
                    entry_guard,
                    states,
                    ..
                } => {
                    if const_vars.contains_key(loop_var)
                        || states
                            .iter()
                            .any(|state| const_vars.contains_key(&state.target.id))
                    {
                        // Never replace loop-scoped bindings with a module-level constant.
                        cache.insert(node, node);
                    } else {
                        stack.push((node, true));
                        if !cache.contains_key(entry_guard) {
                            stack.push((*entry_guard, false));
                        }
                        for state in states {
                            if !cache.contains_key(&state.initial) {
                                stack.push((state.initial, false));
                            }
                            if !cache.contains_key(&state.update) {
                                stack.push((state.update, false));
                            }
                        }
                    }
                }
                other => {
                    stack.push((node, true));
                    for child in crate::canon::operands(other) {
                        if !cache.contains_key(&child) {
                            stack.push((child, false));
                        }
                    }
                }
            }
        } else {
            let rebuilt = match arena.get(node).clone() {
                SLTNode::Input {
                    variable,
                    signed,
                    index,
                    access,
                } => {
                    let new_index: Vec<_> = index
                        .iter()
                        .map(|entry| crate::SLTIndex {
                            node: cache[&entry.node],
                            stride: entry.stride,
                            kind: entry.kind,
                        })
                        .collect();
                    if new_index == index {
                        node
                    } else {
                        arena.alloc(SLTNode::Input {
                            variable,
                            signed,
                            index: new_index,
                            access,
                        })?
                    }
                }
                SLTNode::Slice { expr, access } => {
                    let new_expr = cache[&expr];
                    let cand = if new_expr == expr {
                        node
                    } else {
                        arena.alloc(SLTNode::Slice {
                            expr: new_expr,
                            access,
                        })?
                    };
                    if simplify {
                        simplify_node(node, cand, arena, ctx)?
                    } else {
                        cand
                    }
                }
                SLTNode::Binary(l, op, r) => {
                    let new_l = cache[&l];
                    let new_r = cache[&r];
                    let cand = if new_l == l && new_r == r {
                        node
                    } else {
                        arena.alloc(SLTNode::Binary(new_l, op, new_r))?
                    };
                    if simplify {
                        simplify_node(node, cand, arena, ctx)?
                    } else {
                        cand
                    }
                }
                SLTNode::Unary(op, inner) => {
                    let new_inner = cache[&inner];
                    let cand = if new_inner == inner {
                        node
                    } else {
                        arena.alloc(SLTNode::Unary(op, new_inner))?
                    };
                    if simplify {
                        simplify_node(node, cand, arena, ctx)?
                    } else {
                        cand
                    }
                }
                SLTNode::Concat(parts) => {
                    let new_parts: Vec<_> = parts.iter().map(|&(id, w)| (cache[&id], w)).collect();
                    let cand = if new_parts.iter().zip(parts.iter()).all(|(a, b)| a.0 == b.0) {
                        node
                    } else {
                        arena.alloc(SLTNode::Concat(new_parts))?
                    };
                    if simplify {
                        simplify_node(node, cand, arena, ctx)?
                    } else {
                        cand
                    }
                }
                SLTNode::Mux {
                    cond,
                    then_expr,
                    else_expr,
                } => {
                    let new_cond = cache[&cond];
                    let new_then = cache[&then_expr];
                    let new_else = cache[&else_expr];
                    let cand = if new_cond == cond && new_then == then_expr && new_else == else_expr
                    {
                        node
                    } else {
                        arena.alloc(SLTNode::Mux {
                            cond: new_cond,
                            then_expr: new_then,
                            else_expr: new_else,
                        })?
                    };
                    if simplify {
                        simplify_node(node, cand, arena, ctx)?
                    } else {
                        cand
                    }
                }
                SLTNode::Capture { key, expr } => {
                    let new_expr = cache[&expr];
                    if new_expr == expr {
                        node
                    } else {
                        arena.alloc(SLTNode::Capture {
                            key,
                            expr: new_expr,
                        })?
                    }
                }
                SLTNode::ForFoldGroup {
                    loop_var,
                    loop_width,
                    loop_signed,
                    start,
                    step,
                    trip_count,
                    entry_guard,
                    states,
                } => {
                    let new_entry_guard = cache[&entry_guard];
                    let new_states: Vec<_> = states
                        .iter()
                        .map(|state| SLTForFoldGroupState {
                            target: state.target.clone(),
                            initial: cache[&state.initial],
                            update: cache[&state.update],
                        })
                        .collect();
                    let unchanged = new_entry_guard == entry_guard
                        && new_states.iter().zip(&states).all(|(new, old)| {
                            new.initial == old.initial && new.update == old.update
                        });
                    if unchanged {
                        node
                    } else {
                        arena.alloc(SLTNode::ForFoldGroup {
                            loop_var,
                            loop_width,
                            loop_signed,
                            start,
                            step,
                            trip_count,
                            entry_guard: new_entry_guard,
                            states: new_states,
                        })?
                    }
                }
                _ => node,
            };
            cache.insert(node, rebuilt);
        }
    }

    Ok(cache[&root])
}

#[cfg(test)]
mod tests {
    use crate::{SLTNode, SLTNodeArena};
    use celox_design::UnaryOp;
    use num_bigint::BigUint;

    use super::eval_const_expr;

    #[test]
    fn only_inlines_reads_covered_by_constant_drivers() {
        use crate::{LogicPath, LogicPathTarget};
        use celox_design::{BitAccess, VarAtomBase};

        for bridge_gap in [false, true] {
            for access in [
                BitAccess::new(2, 3),
                BitAccess::new(0, 3),
                BitAccess::new(4, 7),
                BitAccess::new(0, 7),
            ] {
                let mut arena = SLTNodeArena::<u32>::new();
                let one = arena
                    .alloc(SLTNode::Constant(1u8.into(), 0u8.into(), 1, false))
                    .unwrap();
                let zero = arena
                    .alloc(SLTNode::Constant(0u8.into(), 0u8.into(), 1, false))
                    .unwrap();
                let three = arena
                    .alloc(SLTNode::Constant(3u8.into(), 0u8.into(), 2, false))
                    .unwrap();
                let make_path = |variable, access, expr, sources: crate::HashSet<_>| LogicPath {
                    transparent_copy: false,
                    target: LogicPathTarget::Var(VarAtomBase {
                        id: variable,
                        access,
                    }),
                    previous_sources: sources.clone(),
                    address_sources: sources.clone(),
                    sources,
                    local_inputs: vec![],
                    order_before: Default::default(),
                    comb_capture_enable_sites: vec![],
                    comb_capture_enable_always: false,
                    pre_lower_nodes: vec![],
                    expr,
                };
                // Non-sorted fragments. Filling bit 1 makes 0..=3 contiguous,
                // but never covers higher bits. Unobserved gaps do not stop
                // reads confined to the driven bits from being inlined.
                let mut paths = vec![
                    make_path(1, BitAccess::new(2, 3), three, Default::default()),
                    make_path(1, BitAccess::new(0, 0), one, Default::default()),
                ];
                if bridge_gap {
                    paths.push(make_path(1, BitAccess::new(1, 1), zero, Default::default()));
                }
                let input = arena
                    .alloc(SLTNode::Input {
                        variable: 1,
                        signed: false,
                        index: vec![],
                        access,
                    })
                    .unwrap();
                let source = VarAtomBase { id: 1, access };
                paths.push(make_path(
                    2,
                    BitAccess::new(0, access.msb - access.lsb),
                    input,
                    [source].into_iter().collect(),
                ));
                let inlined = access == BitAccess::new(2, 3)
                    || (access == BitAccess::new(0, 3) && bridge_gap);
                assert_eq!(
                    super::inline_constant_variables(&mut paths, &mut arena).unwrap(),
                    inlined
                );
                let path = paths.last().unwrap();
                if inlined {
                    let expected = if access.lsb == 2 { 3u8 } else { 13u8 };
                    assert_eq!(
                        super::eval_const_expr(path.expr, &arena).unwrap(),
                        (expected.into(), 0u8.into(), access.msb - access.lsb + 1)
                    );
                } else {
                    assert_eq!(
                        path.expr, input,
                        "read of an undriven bit became a constant"
                    );
                }
                for edges in [&path.sources, &path.previous_sources, &path.address_sources] {
                    assert_eq!(
                        edges.contains(&source),
                        !inlined,
                        "dependency of an unrewritten read was removed"
                    );
                }
            }
        }
    }

    #[test]
    fn floating_operations_fold_ieee_payloads_and_result_widths() {
        use celox_design::{BinaryOp, FloatBinaryOp, FloatPrecision, FloatUnaryOp};
        let mut arena = SLTNodeArena::<u32>::new();
        let left = arena
            .alloc(SLTNode::Constant(
                1.5f32.to_bits().into(),
                0u8.into(),
                32,
                false,
            ))
            .unwrap();
        let right = arena
            .alloc(SLTNode::Constant(
                2.0f32.to_bits().into(),
                0u8.into(),
                32,
                false,
            ))
            .unwrap();
        let sum = arena
            .alloc(SLTNode::Binary(
                left,
                BinaryOp::Float {
                    op: FloatBinaryOp::Add,
                    precision: FloatPrecision::F32,
                },
                right,
            ))
            .unwrap();
        assert_eq!(
            eval_const_expr(sum, &arena).unwrap(),
            (BigUint::from(3.5f32.to_bits()), 0u8.into(), 32)
        );
        let comparison = arena
            .alloc(SLTNode::Binary(
                left,
                BinaryOp::Float {
                    op: FloatBinaryOp::Lt,
                    precision: FloatPrecision::F32,
                },
                right,
            ))
            .unwrap();
        assert_eq!(
            eval_const_expr(comparison, &arena).unwrap(),
            (1u8.into(), 0u8.into(), 1)
        );
        let integer = arena
            .alloc(SLTNode::Unary(
                UnaryOp::Float {
                    op: FloatUnaryOp::ToSigned {
                        width: 8,
                        round: true,
                    },
                    precision: FloatPrecision::F32,
                },
                sum,
            ))
            .unwrap();
        assert_eq!(
            eval_const_expr(integer, &arena).unwrap(),
            (4u8.into(), 0u8.into(), 8)
        );
    }

    #[test]
    fn evaluates_constant_concat_payload_and_mask_at_declared_widths() {
        let mut arena = SLTNodeArena::<u32>::new();
        let high = arena
            .alloc(SLTNode::Constant(0xabu32.into(), 0x48u32.into(), 8, false))
            .unwrap();
        let low = arena
            .alloc(SLTNode::Constant(0xdu32.into(), 0x6u32.into(), 4, false))
            .unwrap();
        let concat = arena
            .alloc(SLTNode::Concat(vec![(high, 8), (low, 4)]))
            .unwrap();
        assert_eq!(
            eval_const_expr(concat, &arena).unwrap(),
            (0xabdu32.into(), 0x486u32.into(), 12),
        );
        let converted = arena
            .alloc(SLTNode::Unary(UnaryOp::ToTwoState, concat))
            .unwrap();
        assert_eq!(
            eval_const_expr(converted, &arena).unwrap(),
            (0xa39u32.into(), 0u32.into(), 12),
        );
        let wide_low = arena
            .alloc(SLTNode::Constant(0xdu32.into(), 0x6u32.into(), 128, false))
            .unwrap();
        let wide = arena
            .alloc(SLTNode::Concat(vec![(concat, 12), (wide_low, 128)]))
            .unwrap();
        assert_eq!(
            eval_const_expr(wide, &arena).unwrap(),
            (
                (BigUint::from(0xabdu32) << 128) | BigUint::from(0xdu32),
                (BigUint::from(0x486u32) << 128) | BigUint::from(0x6u32),
                140,
            ),
        );
    }

    #[test]
    fn preserves_constant_dependencies_inside_legacy_fold() {
        use crate::{
            LogicPath, LogicPathTarget, SLTForFoldResult, SLTForUpdate, SLTLoopBound, SLTStepOp,
        };
        use celox_design::{BitAccess, VarAtomBase};
        let mut arena = SLTNodeArena::<u32>::new();
        let value = arena
            .alloc(SLTNode::Constant(2u32.into(), 0u32.into(), 32, true))
            .unwrap();
        let enabled = arena
            .alloc(SLTNode::Constant(1u32.into(), 0u32.into(), 1, false))
            .unwrap();
        let input = arena
            .alloc(SLTNode::Input {
                variable: 1,
                signed: true,
                index: vec![],
                access: BitAccess::new(0, 31),
            })
            .unwrap();
        let target = VarAtomBase::new(2, 0, 31);
        let fold = arena
            .alloc(SLTNode::ForFold {
                loop_var: 3,
                loop_width: 32,
                loop_signed: true,
                start: SLTLoopBound::TypedExpr {
                    node: input,
                    signed: true,
                },
                end: SLTLoopBound::Const(4),
                inclusive: false,
                step: 1,
                step_op: SLTStepOp::Add,
                reverse: false,
                result: SLTForFoldResult::State(target),
                initials: vec![SLTForUpdate {
                    target,
                    expr: value,
                }],
                updates: vec![SLTForUpdate {
                    target,
                    expr: value,
                }],
                effects: vec![],
                continue_cond: enabled,
            })
            .unwrap();
        let make_path = |variable, expr, sources| LogicPath {
            transparent_copy: false,
            target: LogicPathTarget::Var(VarAtomBase::new(variable, 0, 31)),
            sources,
            previous_sources: Default::default(),
            address_sources: Default::default(),
            local_inputs: vec![],
            order_before: Default::default(),
            comb_capture_enable_sites: vec![],
            comb_capture_enable_always: false,
            pre_lower_nodes: vec![],
            expr,
        };
        let source = VarAtomBase::new(1, 0, 31);
        let mut paths = [
            make_path(1, value, Default::default()),
            make_path(2, fold, [source].into_iter().collect()),
        ];
        super::inline_constant_variables(&mut paths, &mut arena).unwrap();
        assert!(paths[1].sources.contains(&source));
    }

    #[test]
    fn evaluates_two_state_bit_count_constants() {
        let mut arena = SLTNodeArena::<u32>::new();
        let value = arena
            .alloc(SLTNode::Constant(
                BigUint::from(0b0011_0100u8),
                BigUint::from(0u8),
                8,
                false,
            ))
            .unwrap();

        for (op, expected) in [
            (UnaryOp::PopCount, 3u8),
            (UnaryOp::CountLeadingZeros, 2u8),
            (UnaryOp::CountTrailingZeros, 2u8),
        ] {
            let node = arena.alloc(SLTNode::Unary(op, value)).unwrap();
            assert_eq!(
                eval_const_expr(node, &arena).unwrap(),
                (BigUint::from(expected), BigUint::from(0u8), 4),
            );
        }
    }

    #[test]
    fn zero_has_full_operand_width_leading_and_trailing_zero_counts() {
        let mut arena = SLTNodeArena::<u32>::new();
        let zero = arena
            .alloc(SLTNode::Constant(
                BigUint::from(0u8),
                BigUint::from(0u8),
                8,
                false,
            ))
            .unwrap();

        for op in [UnaryOp::CountLeadingZeros, UnaryOp::CountTrailingZeros] {
            let node = arena.alloc(SLTNode::Unary(op, zero)).unwrap();
            assert_eq!(
                eval_const_expr(node, &arena).unwrap(),
                (BigUint::from(8u8), BigUint::from(0u8), 4),
            );
        }
    }

    #[test]
    fn logical_not_and_reduction_or_constants_use_dominant_known_one() {
        let mut arena = SLTNodeArena::<u32>::new();
        let known_one_and_x = arena
            .alloc(SLTNode::Constant(
                BigUint::from(0b1000_0100u8),
                BigUint::from(0b0000_0100u8),
                8,
                false,
            ))
            .unwrap();
        let only_x = arena
            .alloc(SLTNode::Constant(
                BigUint::from(0b0000_0100u8),
                BigUint::from(0b0000_0100u8),
                8,
                false,
            ))
            .unwrap();
        let only_z = arena
            .alloc(SLTNode::Constant(
                BigUint::from(0u8),
                BigUint::from(0b0000_0100u8),
                8,
                false,
            ))
            .unwrap();

        let known_not = arena
            .alloc(SLTNode::Unary(UnaryOp::LogicNot, known_one_and_x))
            .unwrap();
        let known_or = arena
            .alloc(SLTNode::Unary(UnaryOp::Or, known_one_and_x))
            .unwrap();
        assert_eq!(
            eval_const_expr(known_not, &arena).unwrap(),
            (BigUint::from(0u8), BigUint::from(0u8), 1),
        );
        assert_eq!(
            eval_const_expr(known_or, &arena).unwrap(),
            (BigUint::from(1u8), BigUint::from(0u8), 1),
        );

        for inner in [only_x, only_z] {
            for op in [UnaryOp::LogicNot, UnaryOp::Or] {
                let node = arena.alloc(SLTNode::Unary(op, inner)).unwrap();
                assert_eq!(
                    eval_const_expr(node, &arena).unwrap(),
                    (BigUint::from(1u8), BigUint::from(1u8), 1),
                    "{op:?}",
                );
            }
        }
    }

    #[test]
    fn fixpoint_propagates_tied_zero_through_and_mux_slice_and_prunes_sources() {
        use crate::{LogicPath, LogicPathTarget};
        use celox_design::{BinaryOp, BitAccess, VarAtomBase};

        let mut arena = SLTNodeArena::<u32>::new();
        let zero1 = arena
            .alloc(SLTNode::Constant(0u8.into(), 0u8.into(), 1, false))
            .unwrap();
        let runtime_a = arena
            .alloc(SLTNode::Input {
                variable: 100,
                signed: false,
                index: vec![],
                access: BitAccess::new(0, 0),
            })
            .unwrap();
        let runtime_b = arena
            .alloc(SLTNode::Input {
                variable: 101,
                signed: false,
                index: vec![],
                access: BitAccess::new(0, 7),
            })
            .unwrap();
        let v1_in = arena
            .alloc(SLTNode::Input {
                variable: 1,
                signed: false,
                index: vec![],
                access: BitAccess::new(0, 0),
            })
            .unwrap();
        let v2_in = arena
            .alloc(SLTNode::Input {
                variable: 2,
                signed: false,
                index: vec![],
                access: BitAccess::new(0, 0),
            })
            .unwrap();
        let v3_in = arena
            .alloc(SLTNode::Input {
                variable: 3,
                signed: false,
                index: vec![],
                access: BitAccess::new(0, 7),
            })
            .unwrap();
        // v1 = 0
        // v2 = v1 & runtime_a        -> simplifies to 0 (drops runtime_a)
        // v3 = v2 ? runtime_b : 8'h5 -> simplifies to 8'h5 (drops runtime_b)
        // v4 = (v3 | runtime_b) & 0  -> simplifies to 0; slice of concat extracts v3[3:0]
        let v2_expr = arena
            .alloc(SLTNode::Binary(v1_in, BinaryOp::And, runtime_a))
            .unwrap();
        let c5 = arena
            .alloc(SLTNode::Constant(5u8.into(), 0u8.into(), 8, false))
            .unwrap();
        let v3_expr = arena
            .alloc(SLTNode::Mux {
                cond: v2_in,
                then_expr: runtime_b,
                else_expr: c5,
            })
            .unwrap();
        let packed = arena
            .alloc(SLTNode::Concat(vec![(runtime_b, 8), (v3_in, 8)]))
            .unwrap();
        let v4_expr = arena
            .alloc(SLTNode::Slice {
                expr: packed,
                access: BitAccess::new(0, 3),
            })
            .unwrap();

        let make_path = |id, msb, expr, srcs: Vec<(u32, usize)>| {
            let sources: crate::HashSet<_> = srcs
                .into_iter()
                .map(|(s, m)| VarAtomBase::new(s, 0, m))
                .collect();
            LogicPath {
                transparent_copy: false,
                target: LogicPathTarget::Var(VarAtomBase::new(id, 0, msb)),
                previous_sources: sources.clone(),
                address_sources: sources.clone(),
                sources,
                local_inputs: vec![],
                order_before: Default::default(),
                comb_capture_enable_sites: vec![],
                comb_capture_enable_always: false,
                pre_lower_nodes: vec![],
                expr,
            }
        };

        let mut paths = vec![
            make_path(1, 0, zero1, vec![]),
            make_path(2, 0, v2_expr, vec![(1, 0), (100, 0)]),
            make_path(3, 7, v3_expr, vec![(2, 0), (101, 7)]),
            make_path(4, 3, v4_expr, vec![(3, 7), (101, 7)]),
        ];
        let (changed, consts) = super::inline_constant_variables_with_options(
            &mut paths,
            &mut arena,
            false,
            true,
            &Default::default(),
        )
        .unwrap();
        assert!(changed);
        assert!(consts.contains(&1));
        assert!(consts.contains(&2));
        assert!(consts.contains(&3));
        assert!(consts.contains(&4));
        assert_eq!(
            eval_const_expr(paths[1].expr, &arena).unwrap(),
            (0u8.into(), 0u8.into(), 1)
        );
        assert_eq!(
            eval_const_expr(paths[2].expr, &arena).unwrap(),
            (5u8.into(), 0u8.into(), 8)
        );
        assert_eq!(
            eval_const_expr(paths[3].expr, &arena).unwrap(),
            (5u8.into(), 0u8.into(), 4)
        );
        assert!(paths[1].sources.is_empty());
        assert!(paths[2].sources.is_empty());
        assert!(paths[3].sources.is_empty());
    }

    #[test]
    fn mux_simplification_preserves_signedness_and_keeps_capture_effects() {
        use celox_design::BitAccess;

        let mut arena = SLTNodeArena::<u32>::new();
        let zero1 = arena
            .alloc(SLTNode::Constant(0u8.into(), 0u8.into(), 1, false))
            .unwrap();
        let unsigned_in = arena
            .alloc(SLTNode::Input {
                variable: 1,
                signed: false,
                index: vec![],
                access: BitAccess::new(0, 7),
            })
            .unwrap();
        let signed_in = arena
            .alloc(SLTNode::Input {
                variable: 2,
                signed: true,
                index: vec![],
                access: BitAccess::new(0, 7),
            })
            .unwrap();
        // Mux(0, unsigned_in, signed_in) is UNSIGNED (`bound_signed == false`),
        // so it must NOT simplify to `signed_in` directly.
        let mixed_mux = arena
            .alloc(SLTNode::Mux {
                cond: zero1,
                then_expr: unsigned_in,
                else_expr: signed_in,
            })
            .unwrap();
        let cap = arena
            .alloc(SLTNode::Capture {
                key: 0,
                expr: unsigned_in,
            })
            .unwrap();
        let cap_mux = arena
            .alloc(SLTNode::Mux {
                cond: zero1,
                then_expr: cap,
                else_expr: unsigned_in,
            })
            .unwrap();

        let consts = super::ConstantVars(Default::default());
        let mut cache = Default::default();
        assert_eq!(
            consts
                .rewrite_expr(mixed_mux, &mut arena, false, &mut cache)
                .unwrap(),
            mixed_mux
        );
        assert_eq!(
            consts
                .rewrite_expr(cap_mux, &mut arena, false, &mut cache)
                .unwrap(),
            cap_mux
        );
    }

    #[test]
    fn signed_to_two_state_constant_keeps_signed_register_wrapper() {
        let mut arena = SLTNodeArena::<u32>::new();
        let signed_neg = arena
            .alloc(SLTNode::Constant(15u8.into(), 0u8.into(), 4, true))
            .unwrap();
        let unsigned_val = arena
            .alloc(SLTNode::Constant(15u8.into(), 0u8.into(), 4, false))
            .unwrap();
        let signed_cast = arena
            .alloc(SLTNode::Unary(UnaryOp::ToTwoState, signed_neg))
            .unwrap();
        let unsigned_cast = arena
            .alloc(SLTNode::Unary(UnaryOp::ToTwoState, unsigned_val))
            .unwrap();

        let consts = super::ConstantVars(Default::default());
        let mut cache = Default::default();
        assert_eq!(
            consts
                .rewrite_expr(signed_cast, &mut arena, false, &mut cache)
                .unwrap(),
            signed_cast,
            "signed ToTwoState(Constant) must stay wrapped to keep RegisterType::Bit {{ signed: true }}"
        );
        assert_eq!(
            consts
                .rewrite_expr(unsigned_cast, &mut arena, false, &mut cache)
                .unwrap(),
            unsigned_val,
            "unsigned known ToTwoState(Constant) can fold directly to Constant"
        );
    }

    #[test]
    fn grouped_fold_children_are_traversed_and_simplified() {
        use crate::{LogicPath, LogicPathTarget, SLTForFoldGroupState};
        use celox_design::{BinaryOp, BitAccess, VarAtomBase};

        let mut arena = SLTNodeArena::<u32>::new();
        let one = arena
            .alloc(SLTNode::Constant(1u8.into(), 0u8.into(), 1, false))
            .unwrap();
        let zero8 = arena
            .alloc(SLTNode::Constant(0u8.into(), 0u8.into(), 8, false))
            .unwrap();
        let c_var = arena
            .alloc(SLTNode::Input {
                variable: 10,
                signed: false,
                index: vec![],
                access: BitAccess::new(0, 7),
            })
            .unwrap();
        let acc = arena
            .alloc(SLTNode::Input {
                variable: 20,
                signed: false,
                index: vec![],
                access: BitAccess::new(0, 7),
            })
            .unwrap();
        let init = arena
            .alloc(SLTNode::Binary(zero8, BinaryOp::Or, c_var))
            .unwrap();
        let update = arena
            .alloc(SLTNode::Binary(acc, BinaryOp::Add, c_var))
            .unwrap();
        let guard = arena
            .alloc(SLTNode::Binary(one, BinaryOp::And, one))
            .unwrap();
        let fold = arena
            .alloc(SLTNode::ForFoldGroup {
                loop_var: 1,
                loop_width: 4,
                loop_signed: false,
                start: 0.into(),
                step: 1.into(),
                trip_count: 4,
                entry_guard: guard,
                states: vec![SLTForFoldGroupState {
                    target: VarAtomBase {
                        id: 20,
                        access: BitAccess::new(0, 7),
                    },
                    initial: init,
                    update,
                }],
            })
            .unwrap();

        // 1. Unconditional simplification with empty constant map must not panic
        //    on ForFoldGroup children and should simplify entry_guard/initial.
        let empty = super::ConstantVars(Default::default());
        let mut cache = Default::default();
        let simplified = empty
            .rewrite_expr(fold, &mut arena, false, &mut cache)
            .unwrap();
        let SLTNode::ForFoldGroup {
            entry_guard: sg,
            states: s_states,
            ..
        } = arena.get(simplified)
        else {
            panic!("expected ForFoldGroup");
        };
        assert_eq!(*sg, one);
        assert_eq!(s_states[0].initial, c_var);

        // 2. Constant propagation substitutes constant variable inside children.
        let five = arena
            .alloc(SLTNode::Constant(5u8.into(), 0u8.into(), 8, false))
            .unwrap();
        let make_path = |id, expr, sources: crate::HashSet<_>| LogicPath {
            transparent_copy: false,
            target: LogicPathTarget::Var(VarAtomBase {
                id,
                access: BitAccess::new(0, 7),
            }),
            previous_sources: sources.clone(),
            address_sources: sources.clone(),
            sources,
            local_inputs: vec![],
            order_before: Default::default(),
            comb_capture_enable_sites: vec![],
            comb_capture_enable_always: false,
            pre_lower_nodes: vec![],
            expr,
        };
        let mut paths = vec![
            make_path(10, five, Default::default()),
            make_path(
                20,
                fold,
                [VarAtomBase {
                    id: 10,
                    access: BitAccess::new(0, 7),
                }]
                .into_iter()
                .collect(),
            ),
        ];
        super::inline_constant_variables_with_options(
            &mut paths,
            &mut arena,
            false,
            true,
            &Default::default(),
        )
        .unwrap();
        let SLTNode::ForFoldGroup { states, .. } = arena.get(paths[1].expr) else {
            panic!("expected ForFoldGroup after constant propagation");
        };
        assert_eq!(
            eval_const_expr(states[0].initial, &arena),
            Some((5u8.into(), 0u8.into(), 8))
        );
    }

    #[test]
    fn eval_const_expr_memoizes_deep_shared_constant_dags() {
        let mut arena: SLTNodeArena<u32> = SLTNodeArena::new();
        let mut node = arena
            .alloc(SLTNode::Constant(1u8.into(), 0u8.into(), 8, false))
            .unwrap();
        // A 40-level shared diamond DAG would take 2^40 recursive visits
        // without memoization.
        for _ in 0..40 {
            node = arena
                .alloc(SLTNode::Binary(node, celox_design::BinaryOp::Or, node))
                .unwrap();
        }
        assert_eq!(
            eval_const_expr(node, &arena),
            Some((1u8.into(), 0u8.into(), 8))
        );
    }

    #[test]
    fn folds_tautological_unsigned_and_nonneg_signed_bounds_in_two_state() {
        use super::{LogicPath, LogicPathTarget};
        use celox_design::{BitAccess, VarAtomBase};
        let mut arena: SLTNodeArena<u32> = SLTNodeArena::new();
        let idx2 = arena
            .alloc(SLTNode::Input {
                variable: 1,
                signed: false,
                index: vec![],
                access: BitAccess::new(0, 1),
            })
            .unwrap();
        let z30 = arena
            .alloc(SLTNode::Constant(0u8.into(), 0u8.into(), 30, false))
            .unwrap();
        let idx32 = arena
            .alloc(SLTNode::Concat(vec![(z30, 30), (idx2, 2)]))
            .unwrap();
        let c0 = arena
            .alloc(SLTNode::Constant(0u8.into(), 0u8.into(), 32, false))
            .unwrap();
        let c3 = arena
            .alloc(SLTNode::Constant(3u8.into(), 0u8.into(), 32, false))
            .unwrap();
        let c12 = arena
            .alloc(SLTNode::Constant(12u8.into(), 0u8.into(), 32, false))
            .unwrap();
        let ge0 = arena
            .alloc(SLTNode::Binary(idx32, celox_design::BinaryOp::GeU, c0))
            .unwrap();
        let le3 = arena
            .alloc(SLTNode::Binary(idx32, celox_design::BinaryOp::LeU, c3))
            .unwrap();
        let in_bounds = arena
            .alloc(SLTNode::Binary(ge0, celox_design::BinaryOp::LogicAnd, le3))
            .unwrap();
        let scaled = arena
            .alloc(SLTNode::Binary(idx32, celox_design::BinaryOp::Mul, c3))
            .unwrap();
        let guarded = arena
            .alloc(SLTNode::Mux {
                cond: in_bounds,
                then_expr: scaled,
                else_expr: c12,
            })
            .unwrap();
        let is_neg = arena
            .alloc(SLTNode::Binary(guarded, celox_design::BinaryOp::LtS, c0))
            .unwrap();
        let clamped_neg = arena
            .alloc(SLTNode::Mux {
                cond: is_neg,
                then_expr: c0,
                else_expr: guarded,
            })
            .unwrap();
        let over_hi = arena
            .alloc(SLTNode::Binary(
                clamped_neg,
                celox_design::BinaryOp::GtU,
                c12,
            ))
            .unwrap();
        let final_offset = arena
            .alloc(SLTNode::Mux {
                cond: over_hi,
                then_expr: c12,
                else_expr: clamped_neg,
            })
            .unwrap();

        let mut paths = vec![LogicPath {
            target: LogicPathTarget::Var(VarAtomBase {
                id: 2,
                access: BitAccess::new(0, 31),
            }),
            sources: [VarAtomBase {
                id: 1,
                access: BitAccess::new(0, 1),
            }]
            .into_iter()
            .collect(),
            previous_sources: Default::default(),
            address_sources: Default::default(),
            local_inputs: vec![],
            order_before: Default::default(),
            comb_capture_enable_sites: vec![],
            comb_capture_enable_always: false,
            pre_lower_nodes: vec![],
            transparent_copy: false,
            expr: final_offset,
        }];
        super::inline_constant_variables_with_options(
            &mut paths,
            &mut arena,
            false,
            true,
            &Default::default(),
        )
        .unwrap();
        // Entire `(idx2 >= 0 && idx2 <= 3) ? idx2 * 3 : 12` plus `< 0` and `> 12`
        // clamps collapses directly to `Concat([30'd0, idx2]) * 3`.
        assert_eq!(paths[0].expr, scaled);

        // Redundant mask `(Concat([30'd0, idx2]) & 3)` folds to `idx32`.
        let masked = arena
            .alloc(SLTNode::Binary(idx32, celox_design::BinaryOp::And, c3))
            .unwrap();
        paths[0].expr = masked;
        super::inline_constant_variables_with_options(
            &mut paths,
            &mut arena,
            false,
            true,
            &Default::default(),
        )
        .unwrap();
        assert_eq!(paths[0].expr, idx32);

        // OR with a covering constant (`x | 32'd3`) must NOT simplify to `x`!
        let ored = arena
            .alloc(SLTNode::Binary(idx32, celox_design::BinaryOp::Or, c3))
            .unwrap();
        paths[0].expr = ored;
        super::inline_constant_variables_with_options(
            &mut paths,
            &mut arena,
            false,
            true,
            &Default::default(),
        )
        .unwrap();
        assert_eq!(paths[0].expr, ored);

        // Relational comparisons over expressions containing X/Z must NOT fold
        // away even under two-state storage (case equality can observe X).
        let bit_in = arena
            .alloc(SLTNode::Input {
                variable: 1,
                signed: false,
                index: vec![],
                access: BitAccess::new(0, 0),
            })
            .unwrap();
        let x1 = arena
            .alloc(SLTNode::Constant(0u8.into(), 1u8.into(), 1, false))
            .unwrap();
        let with_x = arena
            .alloc(SLTNode::Concat(vec![(bit_in, 1), (x1, 1)]))
            .unwrap();
        let zero2 = arena
            .alloc(SLTNode::Constant(0u8.into(), 0u8.into(), 2, false))
            .unwrap();
        let ge_with_x = arena
            .alloc(SLTNode::Binary(with_x, celox_design::BinaryOp::GeU, zero2))
            .unwrap();
        paths[0].target = LogicPathTarget::Var(VarAtomBase {
            id: 2,
            access: BitAccess::new(0, 0),
        });
        paths[0].expr = ge_with_x;
        super::inline_constant_variables_with_options(
            &mut paths,
            &mut arena,
            false,
            true,
            &Default::default(),
        )
        .unwrap();
        assert_eq!(paths[0].expr, ge_with_x);
    }
}
