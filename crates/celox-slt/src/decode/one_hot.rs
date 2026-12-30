//! Lower two-state one-hot constant-compare masked OR-trees
//! (`(|_i ({W{en & (sel == c_i)}} & v_i))`) into balanced bit-trees so
//! `InputBank` lowers them to O(1) `SIRTerminator::Switch` dispatch instead of
//! eagerly evaluating every arm.
use super::*;

fn strip_wrappers<A: Clone + Eq + Hash>(arena: &SLTNodeArena<A>, mut node: NodeId) -> NodeId {
    loop {
        match *arena.get(node) {
            SLTNode::Unary(UnaryOp::Ident, inner) => node = inner,
            SLTNode::Unary(UnaryOp::ToTwoState, inner) if known_selector(arena, inner) => {
                node = inner
            }
            SLTNode::Slice { expr, access }
                if access.lsb == 0 && arena.node_width(expr) == Some(access.msb + 1) =>
            {
                node = expr
            }
            _ => return node,
        }
    }
}

fn is_zero_const<A: Clone + Eq + Hash>(arena: &SLTNodeArena<A>, node: NodeId) -> bool {
    let node = strip_wrappers(arena, node);
    matches!(
        arena.get(node),
        SLTNode::Constant(v, m, ..) if v.is_zero() && m.is_zero()
    )
}

fn is_all_ones_const<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    node: NodeId,
    width: usize,
) -> bool {
    let node = strip_wrappers(arena, node);
    let SLTNode::Constant(v, m, w, _) = arena.get(node) else {
        return false;
    };
    if *w != width || !m.is_zero() || width == 0 {
        return false;
    }
    if width <= 64 {
        let expected = u64::MAX >> (64 - width);
        v.to_u64() == Some(expected)
    } else {
        (0..width).all(|bit| v.bit(bit as u64))
    }
}

/// Unwrap 1-bit identity/reduction wrappers, preserving `ToTwoState` whenever
/// its operand may carry unknown bits (e.g. feeding a dynamic `==?` pattern).
pub(super) fn safe_boolean_child<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    node: NodeId,
) -> Option<NodeId> {
    match *arena.get(node) {
        SLTNode::Unary(UnaryOp::Ident | UnaryOp::Or, child)
            if arena.node_width(child) == Some(1) =>
        {
            Some(child)
        }
        SLTNode::Unary(UnaryOp::ToTwoState, child)
            if arena.node_width(child) == Some(1) && known_selector(arena, child) =>
        {
            Some(child)
        }
        _ => None,
    }
}

/// Match `sel == const` or zero-extended `{0..., sel} == const` where the
/// constant fits in `sel`'s width (e.g. `picm_addr_ff[5:2] == 32'(i)`).
fn literal_comparison_ext<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    mut predicate: NodeId,
) -> Option<(NodeId, u64)> {
    while let Some(inner) = safe_boolean_child(arena, predicate) {
        predicate = inner;
    }
    let SLTNode::Binary(left, op @ (BinaryOp::Eq | BinaryOp::EqCase | BinaryOp::EqWildcard), right) =
        *arena.get(predicate)
    else {
        return None;
    };
    let (mut selector, literal) =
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
    selector = strip_wrappers(arena, selector);
    // Unwrap zero-extending Concat([0..., (inner, w)]) when `inner` is exactly
    // `w` bits wide (no truncation) and `label < 2^w`.
    if let SLTNode::Concat(parts) = arena.get(selector)
        && let Some((&(last, last_w), prefix)) = parts.split_last()
        && (1..=8).contains(&last_w)
        && arena.node_width(last) == Some(last_w)
        && prefix.iter().all(|&(p, _)| is_zero_const(arena, p))
    {
        if label >= (1u64 << last_w) {
            return None;
        }
        selector = strip_wrappers(arena, last);
    }
    let sel_w = arena.node_width(selector)?;
    if !(3..=8).contains(&sel_w) || label >= (1u64 << sel_w) {
        return None;
    }
    Some((selector, label))
}

/// Extract the replicated 1-bit predicate from a full-width bitmask:
/// `{W{bit}}` (`Concat([(bit, 1); W])`) or `Mux(bit, all_ones, 0)`.
pub(super) fn replicated_mask_bit<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    node: NodeId,
    width: usize,
) -> Option<(NodeId, bool)> {
    let node = strip_wrappers(arena, node);
    match arena.get(node) {
        SLTNode::Concat(parts) if parts.len() == width && width > 1 => {
            let &(bit, 1) = parts.first()? else {
                return None;
            };
            if arena.node_width(bit) == Some(1) && parts.iter().all(|&p| p == (bit, 1)) {
                Some((bit, true))
            } else {
                None
            }
        }
        SLTNode::Mux {
            cond,
            then_expr,
            else_expr,
        } if arena.node_width(*cond) == Some(1) => {
            if is_all_ones_const(arena, *then_expr, width) && is_zero_const(arena, *else_expr) {
                Some((*cond, true))
            } else if is_zero_const(arena, *then_expr)
                && is_all_ones_const(arena, *else_expr, width)
            {
                Some((*cond, false))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Collect flat 1-bit `And`/`LogicAnd` conjuncts of `pred`, stopping at 32
/// conjuncts so shared DAGs stay bounded.
fn collect_conjuncts<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    pred: NodeId,
    out: &mut Vec<NodeId>,
) -> bool {
    let mut stack = vec![pred];
    let mut seen = HashSet::default();
    while let Some(mut node) = stack.pop() {
        while let Some(inner) = safe_boolean_child(arena, node) {
            node = inner;
        }
        node = strip_wrappers(arena, node);
        if !seen.insert(node) {
            continue;
        }
        match *arena.get(node) {
            SLTNode::Binary(lhs, BinaryOp::LogicAnd | BinaryOp::And, rhs)
                if arena.node_width(lhs) == Some(1) && arena.node_width(rhs) == Some(1) =>
            {
                stack.push(rhs);
                stack.push(lhs);
            }
            _ => {
                if arena.node_width(node) != Some(1) || out.len() >= 32 {
                    return false;
                }
                out.push(node);
            }
        }
    }
    true
}

struct ParsedTerm {
    /// `(selector, label)` comparisons found in this term's predicate conjuncts.
    cmps: Vec<(NodeId, u64, NodeId)>,
    /// All 1-bit predicate conjuncts (for common-guard factoring).
    conjuncts: Vec<NodeId>,
    /// Value selected when predicate holds (width `W`). For `W == 1`, `None`
    /// means the value is the conjunction of non-comparison conjuncts itself.
    value: Option<NodeId>,
    /// Whether the original term was wrapped in `UnaryOp::ToTwoState` around an
    /// expression that may carry unknown bits (e.g. flowing into `==?`).
    wrap_two_state: bool,
}

fn parse_term<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    leaf: NodeId,
    width: usize,
) -> Option<ParsedTerm> {
    let mut s = strip_wrappers(arena, leaf);
    let mut wrap_two_state = false;
    if let SLTNode::Unary(UnaryOp::ToTwoState, inner) = *arena.get(s) {
        wrap_two_state = true;
        s = strip_wrappers(arena, inner);
    }
    if width == 1 {
        let mut conjuncts = Vec::new();
        if !collect_conjuncts(arena, s, &mut conjuncts) || conjuncts.is_empty() {
            return None;
        }
        let cmps: Vec<_> = conjuncts
            .iter()
            .filter_map(|&c| literal_comparison_ext(arena, c).map(|(sel, lbl)| (sel, lbl, c)))
            .collect();
        if cmps.is_empty() {
            return None;
        }
        return Some(ParsedTerm {
            cmps,
            conjuncts,
            value: None,
            wrap_two_state,
        });
    }

    let (pred, positive, value) = match *arena.get(s) {
        SLTNode::Binary(lhs, BinaryOp::And, rhs) => {
            if let Some((bit, pos)) = replicated_mask_bit(arena, lhs, width)
                && arena.node_width(rhs) == Some(width)
            {
                (bit, pos, rhs)
            } else if let Some((bit, pos)) = replicated_mask_bit(arena, rhs, width)
                && arena.node_width(lhs) == Some(width)
            {
                (bit, pos, lhs)
            } else {
                return None;
            }
        }
        SLTNode::Mux {
            cond,
            then_expr,
            else_expr,
        } if arena.node_width(cond) == Some(1)
            && arena.node_width(then_expr) == Some(width)
            && arena.node_width(else_expr) == Some(width) =>
        {
            if is_zero_const(arena, else_expr) {
                (cond, true, then_expr)
            } else if is_zero_const(arena, then_expr) {
                (cond, false, else_expr)
            } else {
                return None;
            }
        }
        _ => return None,
    };

    if !positive {
        return None;
    }
    let mut conjuncts = Vec::new();
    if !collect_conjuncts(arena, pred, &mut conjuncts) || conjuncts.is_empty() {
        return None;
    }
    let cmps: Vec<_> = conjuncts
        .iter()
        .filter_map(|&c| literal_comparison_ext(arena, c).map(|(sel, lbl)| (sel, lbl, c)))
        .collect();
    if cmps.is_empty() {
        return None;
    }
    Some(ParsedTerm {
        cmps,
        conjuncts,
        value: Some(value),
        wrap_two_state,
    })
}

fn and_all<A: Clone + Eq + Hash>(
    arena: &mut SLTNodeArena<A>,
    mut nodes: Vec<NodeId>,
) -> Result<NodeId, SLTNodeFactsError> {
    while nodes.len() > 1 {
        let mut next = Vec::with_capacity(nodes.len().div_ceil(2));
        for pair in nodes.chunks(2) {
            next.push(if let [a, b] = *pair {
                arena.alloc(SLTNode::Binary(a, BinaryOp::And, b))?
            } else {
                pair[0]
            });
        }
        nodes = next;
    }
    Ok(nodes[0])
}

/// Collect known two-state 1-bit guard predicates `g` such that whenever `g`
/// is 0, `node` (or bit `bit_slice` of `node`) evaluates to 0.
fn extract_zero_guards<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    mut node: NodeId,
    bit_slice: Option<usize>,
    depth: usize,
) -> Vec<NodeId> {
    if depth == 0 {
        return Vec::new();
    }
    loop {
        match *arena.get(node) {
            SLTNode::Unary(UnaryOp::Ident, inner) => node = inner,
            SLTNode::Unary(UnaryOp::ToTwoState, inner) if known_selector(arena, inner) => {
                node = inner
            }
            SLTNode::Unary(UnaryOp::Or, inner)
                if bit_slice.is_none() && arena.node_width(inner) == Some(1) =>
            {
                node = inner
            }
            SLTNode::Slice { expr, access }
                if access.lsb == 0 && arena.node_width(expr) == Some(access.msb + 1) =>
            {
                node = expr
            }
            _ => break,
        }
    }
    if let Some(bit) = bit_slice {
        match arena.get(node) {
            SLTNode::Slice { expr, access } => {
                return extract_zero_guards(arena, *expr, Some(access.lsb + bit), depth - 1);
            }
            SLTNode::Concat(parts) => {
                // Parts are MSB-first; walk from LSB to find the part owning `bit`.
                let mut offset = 0usize;
                for &(part, w) in parts.iter().rev() {
                    if bit < offset + w {
                        let inner_bit = (w > 1).then_some(bit - offset);
                        return extract_zero_guards(arena, part, inner_bit, depth - 1);
                    }
                    offset += w;
                }
                return Vec::new();
            }
            SLTNode::Mux {
                cond,
                then_expr,
                else_expr,
            } if arena.node_width(*cond) == Some(1) => {
                let cond = *cond;
                let then_expr = *then_expr;
                let else_expr = *else_expr;
                if is_zero_const(arena, else_expr) {
                    let mut out = extract_zero_guards(arena, then_expr, Some(bit), depth - 1);
                    out.extend(extract_zero_guards(arena, cond, None, depth - 1));
                    return out;
                }
                let mut lhs = extract_zero_guards(arena, then_expr, Some(bit), depth - 1);
                if lhs.is_empty() {
                    return lhs;
                }
                let rhs = extract_zero_guards(arena, else_expr, Some(bit), depth - 1);
                lhs.retain(|g| rhs.contains(g));
                return lhs;
            }
            SLTNode::Binary(lhs, BinaryOp::And, rhs) => {
                let (lhs, rhs) = (*lhs, *rhs);
                let mut out = extract_zero_guards(arena, lhs, Some(bit), depth - 1);
                out.extend(extract_zero_guards(arena, rhs, Some(bit), depth - 1));
                return out;
            }
            _ => return Vec::new(),
        }
    }

    let Some(width) = arena.node_width(node) else {
        return Vec::new();
    };
    if width == 1 {
        let mut out = Vec::new();
        if known_selector(arena, node) {
            out.push(node);
        }
        match *arena.get(node) {
            SLTNode::Binary(lhs, BinaryOp::And | BinaryOp::LogicAnd, rhs)
                if arena.node_width(lhs) == Some(1) && arena.node_width(rhs) == Some(1) =>
            {
                out.extend(extract_zero_guards(arena, lhs, None, depth - 1));
                out.extend(extract_zero_guards(arena, rhs, None, depth - 1));
            }
            SLTNode::Slice { expr, access } if access.lsb == access.msb => {
                out.extend(extract_zero_guards(
                    arena,
                    expr,
                    Some(access.lsb),
                    depth - 1,
                ));
            }
            SLTNode::Mux {
                cond,
                then_expr,
                else_expr,
            } if arena.node_width(cond) == Some(1) => {
                if is_zero_const(arena, else_expr) {
                    out.extend(extract_zero_guards(arena, cond, None, depth - 1));
                    out.extend(extract_zero_guards(arena, then_expr, None, depth - 1));
                } else {
                    let mut a = extract_zero_guards(arena, then_expr, None, depth - 1);
                    if !a.is_empty() {
                        let b = extract_zero_guards(arena, else_expr, None, depth - 1);
                        a.retain(|g| b.contains(g));
                        out.extend(a);
                    }
                }
            }
            _ => {}
        }
        return out;
    }

    match *arena.get(node) {
        SLTNode::Binary(lhs, BinaryOp::And, rhs)
            if arena.node_width(lhs) == Some(width) && arena.node_width(rhs) == Some(width) =>
        {
            let mut out = Vec::new();
            if let Some((bit, true)) = replicated_mask_bit(arena, lhs, width) {
                out.extend(extract_zero_guards(arena, bit, None, depth - 1));
            } else {
                out.extend(extract_zero_guards(arena, lhs, None, depth - 1));
            }
            if let Some((bit, true)) = replicated_mask_bit(arena, rhs, width) {
                out.extend(extract_zero_guards(arena, bit, None, depth - 1));
            } else {
                out.extend(extract_zero_guards(arena, rhs, None, depth - 1));
            }
            out
        }
        SLTNode::Mux {
            cond,
            then_expr,
            else_expr,
        } if arena.node_width(cond) == Some(1)
            && arena.node_width(then_expr) == Some(width)
            && arena.node_width(else_expr) == Some(width) =>
        {
            if is_zero_const(arena, else_expr) {
                let mut out = extract_zero_guards(arena, cond, None, depth - 1);
                out.extend(extract_zero_guards(arena, then_expr, None, depth - 1));
                out
            } else {
                let mut a = extract_zero_guards(arena, then_expr, None, depth - 1);
                if a.is_empty() {
                    return a;
                }
                let b = extract_zero_guards(arena, else_expr, None, depth - 1);
                a.retain(|g| b.contains(g));
                a
            }
        }
        _ => Vec::new(),
    }
}

/// If every leaf of a non-trivial, Z-free masked-OR tree shares a common cheap
/// known two-state 1-bit guard `g`, wrap the tree as `Mux(g, root, 0)` so
/// `SLTToSIRLowerer` / `pass_branchify_mux` can skip the entire tree when `g`
/// is false (e.g. an idle bitmanip/ALU datapath gated by `ex_result_active`).
pub(super) fn factor_common_guard<A: Clone + Eq + Hash>(
    arena: &mut SLTNodeArena<A>,
    root: NodeId,
    uses: &HashMap<NodeId, usize>,
) -> Result<Option<NodeId>, SLTNodeFactsError> {
    let Some(width) = arena.node_width(root) else {
        return Ok(None);
    };
    if width == 0 {
        return Ok(None);
    }
    let mut leaves = Vec::new();
    let mut seen = HashSet::default();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if !seen.insert(node) {
            continue;
        }
        if node != root && uses.get(&node).copied().unwrap_or(0) > 1 && is_or_node(arena, node) {
            leaves.push(node);
            continue;
        }
        let s = strip_wrappers(arena, node);
        if node != root && uses.get(&s).copied().unwrap_or(0) > 1 && is_or_node(arena, s) {
            leaves.push(node);
            continue;
        }
        if let SLTNode::Binary(lhs, BinaryOp::Or, rhs) = *arena.get(s)
            && arena.node_width(lhs) == Some(width)
            && arena.node_width(rhs) == Some(width)
        {
            stack.push(rhs);
            stack.push(lhs);
        } else if !is_zero_const(arena, s) {
            leaves.push(node);
        }
    }
    // Only guard multi-bit masked-OR datapath muxes (e.g. an idle 32-bit
    // execution unit gated by `ex_result_active`), leaving narrow 1-bit
    // predicates branchless to avoid branch mispredictions.
    if width <= 1 || leaves.len() < 4 || !subtree_nontrivial_at_least(arena, root, 48) {
        return Ok(None);
    }
    let mut common = extract_zero_guards(arena, leaves[0], None, 8);
    common.sort_unstable_by_key(|n| n.0);
    common.dedup();
    if common.is_empty() {
        return Ok(None);
    }
    for &leaf in &leaves[1..] {
        let leaf_guards = extract_zero_guards(arena, leaf, None, 8);
        common.retain(|g| leaf_guards.contains(g));
        if common.is_empty() {
            return Ok(None);
        }
    }
    // Prefer the simplest scalar/slice guard so the branch test is cheap.
    let guard = common
        .into_iter()
        .filter(|&g| is_cheap_guard(arena, g))
        .min_by_key(|&g| (guard_cost_rank(arena, g), g.0));
    let Some(guard) = guard else {
        return Ok(None);
    };
    let zero = arena.alloc(SLTNode::Constant(0u8.into(), 0u8.into(), width, false))?;
    let mux = arena.alloc(SLTNode::Mux {
        cond: guard,
        then_expr: root,
        else_expr: zero,
    })?;
    if canon::signed_register(arena, mux) || bound_signed(mux, arena) != bound_signed(root, arena) {
        return Ok(None);
    }
    Ok(Some(mux))
}

/// True if `node` is a top-level `Or` root of a multi-term OR tree (not an
/// interior single-use child of an enclosing `Or`).
pub(super) fn is_or_node<A: Clone + Eq + Hash>(arena: &SLTNodeArena<A>, node: NodeId) -> bool {
    matches!(arena.get(node), SLTNode::Binary(_, BinaryOp::Or, _))
}

/// Attempt to rewrite a two-state one-hot constant-compare masked OR-tree into
/// a balanced selector bit-tree (lowered to `SIRTerminator::Switch` by
/// `InputBank`), optionally wrapped in a factored common enable `Mux`.
pub(super) fn reduce<A: Clone + Eq + Hash>(
    arena: &mut SLTNodeArena<A>,
    root: NodeId,
    uses: &HashMap<NodeId, usize>,
) -> Result<Option<NodeId>, SLTNodeFactsError> {
    let Some(width) = arena.node_width(root) else {
        return Ok(None);
    };
    if width == 0 {
        return Ok(None);
    }

    // Flatten the OR tree without descending into shared interior OR nodes.
    let mut leaves = Vec::new();
    let mut seen = HashSet::default();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if !seen.insert(node) {
            continue;
        }
        if node != root && uses.get(&node).copied().unwrap_or(0) > 1 && is_or_node(arena, node) {
            leaves.push(node);
            continue;
        }
        let s = strip_wrappers(arena, node);
        if node != root && uses.get(&s).copied().unwrap_or(0) > 1 && is_or_node(arena, s) {
            leaves.push(node);
            continue;
        }
        if let SLTNode::Binary(lhs, BinaryOp::Or, rhs) = *arena.get(s)
            && arena.node_width(lhs) == Some(width)
            && arena.node_width(rhs) == Some(width)
        {
            stack.push(rhs);
            stack.push(lhs);
        } else if !is_zero_const(arena, s) {
            leaves.push(node);
        }
    }
    if leaves.len() < 6 {
        return Ok(None);
    }

    // Parse candidate masked terms and vote for the selector with the most
    // distinct constant labels.
    let mut parsed: Vec<(NodeId, Option<ParsedTerm>)> = Vec::with_capacity(leaves.len());
    let mut selector_labels: HashMap<NodeId, HashSet<u64>> = HashMap::default();
    for &leaf in &leaves {
        let term = parse_term(arena, leaf, width);
        if let Some(t) = &term {
            for &(sel, lbl, _) in &t.cmps {
                selector_labels.entry(sel).or_default().insert(lbl);
            }
        }
        parsed.push((leaf, term));
    }

    let best = selector_labels
        .into_iter()
        .filter(|&(sel, ref labels)| labels.len() >= 6 && known_selector(arena, sel))
        .max_by_key(|&(sel, ref labels)| (labels.len(), std::cmp::Reverse(sel.0)));
    let Some((selector, _)) = best else {
        return Ok(None);
    };
    let sel_width = crate::get_width(selector, arena);
    let entries = 1usize << sel_width;

    // Split leaves into matched (constraining `selector`) vs residual.
    struct MatchedLeaf {
        label: u64,
        extra_conjuncts: Vec<NodeId>,
        value: Option<NodeId>,
        wrap_two_state: bool,
    }
    let mut matched = Vec::new();
    let mut residual = Vec::new();
    for (leaf, term) in parsed {
        let Some(t) = term else {
            residual.push(leaf);
            continue;
        };
        let mut sel_label: Option<u64> = None;
        let mut contradictory = false;
        let mut cmp_nodes = Vec::new();
        for &(sel, lbl, cmp_node) in &t.cmps {
            if sel == selector {
                cmp_nodes.push(cmp_node);
                if sel_label.replace(lbl).is_some_and(|prev| prev != lbl) {
                    contradictory = true;
                }
            }
        }
        if contradictory {
            // `(sel == c1) & (sel == c2)` with `c1 != c2` is identically 0.
            continue;
        }
        let Some(label) = sel_label else {
            residual.push(leaf);
            continue;
        };
        let extra_conjuncts: Vec<NodeId> = t
            .conjuncts
            .into_iter()
            .filter(|c| !cmp_nodes.contains(c))
            .collect();
        matched.push(MatchedLeaf {
            label,
            extra_conjuncts,
            value: t.value,
            wrap_two_state: t.wrap_two_state,
        });
    }
    if matched.len() < 6 {
        return Ok(None);
    }

    // Factor common 1-bit guards shared by every matched leaf (e.g. `rden0` and
    // `gpr_bank_id == 0` in `dec_gpr_ctl.sv`). When any leaf wraps its term in
    // `ToTwoState`, only factor guards proved known two-state so X/Z conversion
    // of a guard is never lost.
    let any_wrap_two_state = matched.iter().any(|l| l.wrap_two_state);
    let mut common_guards: Vec<NodeId> = matched[0].extra_conjuncts.clone();
    for leaf in &matched[1..] {
        common_guards.retain(|g| leaf.extra_conjuncts.contains(g));
        if common_guards.is_empty() {
            break;
        }
    }
    if any_wrap_two_state {
        common_guards.retain(|&g| known_selector(arena, g));
    }
    common_guards.sort_unstable_by_key(|n| n.0);
    common_guards.dedup();

    // Build arm values per selector label.
    let zero = arena.alloc(SLTNode::Constant(0u8.into(), 0u8.into(), width, false))?;
    let mut arm_values: Vec<Option<NodeId>> = vec![None; entries];
    let mut distinct_non_zero_arms = HashSet::default();
    for leaf in matched {
        let rem: Vec<NodeId> = leaf
            .extra_conjuncts
            .into_iter()
            .filter(|c| !common_guards.contains(c))
            .collect();
        let mut val = match leaf.value {
            Some(v) => {
                if rem.is_empty() {
                    v
                } else {
                    let cond = and_all(arena, rem)?;
                    arena.alloc(SLTNode::Mux {
                        cond,
                        then_expr: v,
                        else_expr: zero,
                    })?
                }
            }
            None => {
                // 1-bit term: remaining conjuncts ARE the 1-bit value.
                if rem.is_empty() {
                    arena.alloc(SLTNode::Constant(1u8.into(), 0u8.into(), 1, false))?
                } else {
                    and_all(arena, rem)?
                }
            }
        };
        if leaf.wrap_two_state {
            val = arena.alloc(SLTNode::Unary(UnaryOp::ToTwoState, val))?;
        }
        let slot = &mut arm_values[leaf.label as usize];
        *slot = Some(match *slot {
            None => val,
            Some(prev) => arena.alloc(SLTNode::Binary(prev, BinaryOp::Or, val))?,
        });
    }

    for &val in arm_values.iter().flatten() {
        if !is_zero_const(arena, val) {
            distinct_non_zero_arms.insert(val);
        }
    }
    // Require at least 6 distinct non-zero arm expressions so `InputBank`
    // lowers the bit-tree into a `Switch` jump table rather than leaving a
    // dense mux tree for constant/small decodes.
    if distinct_non_zero_arms.len() < 6 {
        return Ok(None);
    }

    // Build the balanced selector bit-tree (`InputBank` canonical shape).
    let mut values: Vec<NodeId> = arm_values.into_iter().map(|v| v.unwrap_or(zero)).collect();
    for bit in 0..sel_width {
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
    let mut selected = values[0];

    if !common_guards.is_empty() {
        let guard = and_all(arena, common_guards)?;
        selected = arena.alloc(SLTNode::Mux {
            cond: guard,
            then_expr: selected,
            else_expr: zero,
        })?;
    }

    if !residual.is_empty() {
        residual.push(selected);
        selected = any(arena, residual)?;
    }

    if canon::signed_register(arena, selected)
        || bound_signed(selected, arena) != bound_signed(root, arena)
    {
        return Ok(None);
    }
    Ok(Some(selected))
}
