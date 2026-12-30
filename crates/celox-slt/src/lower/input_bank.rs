//! Lower a scalar register bank to a multi-way selection, so each load
//! executes only on the edge which needs its value.
use super::*;
use celox_sir::SIRSwitchCase;

pub(super) struct InputBank {
    pub(super) selector: NodeId,
    arms: Vec<NodeId>,
    targets: Vec<usize>,
    default: usize,
    hoist: Vec<NodeId>,
}

fn selector_bit<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    condition: NodeId,
) -> Option<(NodeId, usize)> {
    match *arena.get(condition) {
        SLTNode::Slice { expr, access } if access.msb == access.lsb => Some((expr, access.lsb)),
        _ => None,
    }
}

// Lower literals with their original conversions, including nested concatenations of X/Z.
fn literal_arm<A: Clone + Eq + Hash>(arena: &SLTNodeArena<A>, node: NodeId) -> bool {
    let mut pending = vec![node];
    let mut seen = crate::HashSet::default();
    while let Some(node) = pending.pop() {
        if !seen.insert(node) {
            continue;
        }
        match arena.get(node) {
            SLTNode::Constant(..) => {}
            SLTNode::Concat(parts) => pending.extend(parts.iter().map(|&(value, _)| value)),
            SLTNode::Slice { expr, .. } | SLTNode::Unary(_, expr) => pending.push(*expr),
            _ => return false,
        }
    }
    true
}

// Pure, bounded, non-fold expressions can be lowered safely inside a Switch
// case block with cache rollback.
fn pure_arm<A: Clone + Eq + Hash>(arena: &SLTNodeArena<A>, node: NodeId) -> bool {
    const MAX_ARM_NODES: usize = 64;
    let mut pending = vec![node];
    let mut seen = crate::HashSet::default();
    while let Some(node) = pending.pop() {
        if !seen.insert(node) {
            continue;
        }
        if seen.len() > MAX_ARM_NODES {
            return false;
        }
        match arena.get(node) {
            SLTNode::ForFold { .. }
            | SLTNode::ForFoldGroup { .. }
            | SLTNode::Capture { .. }
            | SLTNode::Binary(
                _,
                BinaryOp::DivS | BinaryOp::DivU | BinaryOp::RemS | BinaryOp::RemU,
                _,
            ) => {
                return false;
            }
            SLTNode::Constant(..) => {}
            SLTNode::Input { index, .. } => pending.extend(index.iter().map(|i| i.node)),
            SLTNode::Binary(lhs, _, rhs) => pending.extend([*lhs, *rhs]),
            SLTNode::Unary(_, expr) | SLTNode::Slice { expr, .. } => pending.push(*expr),
            SLTNode::Mux {
                cond,
                then_expr,
                else_expr,
            } => pending.extend([*cond, *then_expr, *else_expr]),
            SLTNode::Concat(parts) => pending.extend(parts.iter().map(|&(value, _)| value)),
        }
    }
    true
}

impl InputBank {
    pub(super) fn recognize<A: Clone + Eq + Hash>(
        arena: &SLTNodeArena<A>,
        root: NodeId,
        cache: &crate::HashMap<NodeId, RegisterId>,
        slice_cache: &crate::HashMap<(NodeId, BitAccess), RegisterId>,
        allow_cache: bool,
    ) -> Option<Self> {
        let SLTNode::Mux { cond, .. } = *arena.get(root) else {
            return None;
        };
        let (selector, high) = selector_bit(arena, cond)?;
        let width = arena.node_width(selector)?;
        if !(3..=8).contains(&width) || high != width - 1 {
            return None;
        }
        let result_width = arena.node_width(root)?;
        let mut targets = Vec::with_capacity(1 << width);
        let mut arms = Vec::new();
        let mut arm_indices = crate::HashMap::default();
        let mut counts = Vec::new();
        let mut input_count = 0;
        let mut input_entries = 0;
        // A test can be absent when both bit values lead to the same subtree.
        // Follow at most eight tests per address, including across such holes.
        for address in 0..1usize << width {
            let mut node = root;
            let mut upper_bit = width;
            while let SLTNode::Mux {
                cond,
                then_expr,
                else_expr,
            } = *arena.get(node)
            {
                let (source, bit) = selector_bit(arena, cond)?;
                if source != selector
                    || bit >= upper_bit
                    || cache.contains_key(&node)
                    || cache.contains_key(&cond)
                    || slice_cache.contains_key(&(source, BitAccess::new(bit, bit)))
                {
                    return None;
                }
                upper_bit = bit;
                node = if address & (1 << bit) == 0 {
                    else_expr
                } else {
                    then_expr
                };
            }
            if arena.node_width(node)? != result_width {
                return None;
            }
            let is_literal = literal_arm(arena, node);
            let is_dynamic = !is_literal;
            input_entries += usize::from(is_dynamic);
            let arm = if let Some(&arm) = arm_indices.get(&node) {
                arm
            } else {
                if is_dynamic && !pure_arm(arena, node) {
                    return None;
                }
                input_count += usize::from(is_dynamic);
                let arm = arms.len();
                arms.push(node);
                counts.push(0usize);
                arm_indices.insert(node, arm);
                arm
            };
            targets.push(arm);
            counts[arm] += 1;
        }
        if input_count < 6 || input_entries < 6 || !crate::decode::known_selector(arena, selector) {
            return None;
        }
        // Find maximal non-constant uncached subexpressions shared by 2+
        // distinct arms so `emit` hoists them once before switching instead of
        // duplicating them across every case block (which can blow up
        // exponentially on nested selector trees). Keeping only nodes referenced
        // directly from an arm root or a non-shared parent preserves nested
        // `InputBank` recognition on hoisted subtrees.
        let mut arm_uses: crate::HashMap<NodeId, usize> = crate::HashMap::default();
        let mut arm_reachable: Vec<Vec<NodeId>> = Vec::new();
        for &arm in &arms {
            if literal_arm(arena, arm) {
                continue;
            }
            let mut pending = vec![arm];
            let mut seen = crate::HashSet::default();
            let mut nodes = Vec::new();
            while let Some(node) = pending.pop() {
                if !seen.insert(node) || cache.contains_key(&node) {
                    continue;
                }
                nodes.push(node);
                if !matches!(arena.get(node), SLTNode::Constant(..)) {
                    *arm_uses.entry(node).or_default() += 1;
                }
                pending.extend(crate::canon::operands(arena.get(node)));
            }
            arm_reachable.push(nodes);
        }
        let is_shared = |n: NodeId| arm_uses.get(&n).copied().unwrap_or(0) >= 2;
        let mut hoist_set = crate::HashSet::default();
        for nodes in &arm_reachable {
            for &node in nodes {
                if !is_shared(node) {
                    for child in crate::canon::operands(arena.get(node)) {
                        if is_shared(child) {
                            hoist_set.insert(child);
                        }
                    }
                }
            }
        }
        for &arm in &arms {
            if is_shared(arm) {
                hoist_set.insert(arm);
            }
        }
        let mut hoist: Vec<NodeId> = hoist_set.into_iter().collect();
        if !hoist.is_empty() && !allow_cache {
            return None;
        }
        hoist.sort_unstable_by_key(|n| n.0);

        let default = (0..arms.len()).max_by_key(|&i| counts[i])?;
        Some(Self {
            selector,
            arms,
            targets,
            default,
            hoist,
        })
    }

    pub(super) fn emit<A: Hash + Eq + Clone + std::fmt::Debug + std::fmt::Display>(
        self,
        lowerer: &mut SLTToSIRLowerer,
        builder: &mut SIRBuilder<A>,
        selector: RegisterId,
        arena: &SLTNodeArena<A>,
        cache: &mut crate::HashMap<NodeId, RegisterId>,
        allow_cache: bool,
    ) -> RegisterId {
        for node in self.hoist {
            if !cache.contains_key(&node) {
                let _ = lowerer.lower_inner(builder, node, arena, cache, None, true);
            }
        }
        let blocks: Vec<_> = self.arms.iter().map(|_| builder.new_block()).collect();
        let cases = self
            .targets
            .iter()
            .enumerate()
            .filter(|(_, arm)| **arm != self.default)
            .map(|(key, arm)| SIRSwitchCase {
                value: key.into(),
                target: blocks[*arm],
            })
            .collect();
        let result = builder.alloc_logic(crate::get_width(self.arms[0], arena));
        let merge = builder.new_block_with(vec![result]);
        builder.seal_block(SIRTerminator::Switch {
            selector,
            cases,
            default: blocks[self.default],
        });
        for (block, arm) in blocks.into_iter().zip(self.arms) {
            builder.switch_to_block(block);
            let transaction = lowerer.cache_transaction();
            let value = lowerer.lower_inner(builder, arm, arena, cache, None, allow_cache);
            builder.seal_block(SIRTerminator::Jump(merge, vec![value]));
            lowerer.rollback_cache(cache, transaction);
        }
        builder.switch_to_block(merge);
        result
    }
}
