//! Factor a case item's exact labels by the high bits of its selector.
use super::*;
use std::collections::BTreeMap;

/// Return the root OR underneath wrappers preserving a one-bit predicate.
pub(super) fn disjunction<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    mut node: NodeId,
) -> Option<NodeId> {
    while let Some(inner) = boolean_child(arena, node) {
        node = inner;
    }
    matches!(
        arena.get(node),
        SLTNode::Binary(_, BinaryOp::Or | BinaryOp::LogicOr, _)
    )
    .then_some(node)
}

fn test_values<A: Clone + Eq + Hash>(
    arena: &mut SLTNodeArena<A>,
    input: NodeId,
    labels: &[u64],
) -> Result<NodeId, SLTNodeFactsError> {
    if labels.len() > 1
        && let Some(compact) = compact_membership(arena, input, labels.iter().copied())?
    {
        return Ok(compact);
    }
    let width = crate::get_width(input, arena);
    let mut tests = Vec::with_capacity(labels.len());
    for &label in labels {
        let literal = arena.alloc(SLTNode::Constant(label.into(), 0u8.into(), width, false))?;
        tests.push(arena.alloc(SLTNode::Binary(input, BinaryOp::Eq, literal))?);
    }
    any(arena, tests)
}

pub(super) fn reduce<A: Clone + Eq + Hash>(
    arena: &mut SLTNodeArena<A>,
    root: NodeId,
    uses: &HashMap<NodeId, usize>,
) -> Result<Option<NodeId>, SLTNodeFactsError> {
    // Flatten the 1-bit OR tree without descending into shared interior OR
    // nodes. Deduplicate visited nodes so DAGs like `p_{k+1} = p_k | p_k` stay
    // linear, and preserve `ToTwoState` wrappers around potentially-unknown
    // residuals by only unwrapping `one_hot::safe_boolean_child`.
    let mut leaves = Vec::new();
    let mut seen = HashSet::default();
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if !seen.insert(node) {
            continue;
        }
        if node != root
            && uses.get(&node).copied().unwrap_or(0) > 1
            && disjunction(arena, node).is_some()
        {
            leaves.push(node);
            continue;
        }
        if let Some(inner) = one_hot::safe_boolean_child(arena, node) {
            pending.push(inner);
        } else if let SLTNode::Binary(a, BinaryOp::Or | BinaryOp::LogicOr, b) = *arena.get(node) {
            if arena.node_width(a) != Some(1) || arena.node_width(b) != Some(1) {
                return Ok(None);
            }
            pending.extend([a, b]);
        } else {
            leaves.push(node);
        }
    }
    if leaves.len() < 8 {
        return Ok(None);
    }

    // Group exact-label comparisons by selector, allowing both scalar inputs
    // and whole-word/bit slices of scalar inputs (e.g. `ex_bop[11:0] == 12'h340`).
    let mut selector_pages = HashMap::<NodeId, BTreeMap<u64, u64>>::default();
    let mut parsed = Vec::with_capacity(leaves.len());
    for &leaf in &leaves {
        let label = exact_label_or_slice(arena, leaf);
        if let Some((sel, _, lbl)) = label {
            *selector_pages
                .entry(sel)
                .or_default()
                .entry(lbl >> 6)
                .or_default() |= 1 << (lbl & 63);
        }
        parsed.push((leaf, label));
    }

    let best = selector_pages
        .into_iter()
        .filter_map(|(sel, pages)| {
            let nlabels: usize = pages.values().map(|v| v.count_ones() as usize).sum();
            (nlabels >= 8).then_some((sel, pages, nlabels))
        })
        .max_by_key(|(sel, _, nlabels)| (*nlabels, std::cmp::Reverse(sel.0)));
    let Some((selector, pages, nlabels)) = best else {
        return Ok(None);
    };
    let width = crate::get_width(selector, arena);
    let mut patterns = BTreeMap::<u64, Vec<u64>>::new();
    for (&high, &word) in &pages {
        patterns.entry(word).or_default().push(high);
    }
    // Isolated labels on separate pages gain nothing from testing two pieces.
    if pages.len() + 2 * patterns.len() >= nlabels {
        return Ok(None);
    }
    let low = if width <= 6 {
        selector
    } else {
        arena.alloc(SLTNode::Slice {
            expr: selector,
            access: BitAccess::new(0, 5),
        })?
    };
    let high = if width > 6 {
        Some(arena.alloc(SLTNode::Slice {
            expr: selector,
            access: BitAccess::new(6, width - 1),
        })?)
    } else {
        None
    };
    let mut tests = Vec::with_capacity(patterns.len());
    for (word, prefixes) in patterns {
        let prefix = high
            .map(|input| test_values(arena, input, &prefixes))
            .transpose()?;
        if let Some(test) = prefix
            && word == u64::MAX
        {
            tests.push(test);
            continue;
        }
        let low_values: Vec<_> = (0..64).filter(|bit| word & (1u64 << bit) != 0).collect();
        let bits = test_values(arena, low, &low_values)?;
        let test = match prefix {
            Some(prefix) => arena.alloc(SLTNode::Binary(prefix, BinaryOp::And, bits))?,
            None => bits,
        };
        tests.push(test);
    }
    for (leaf, label) in parsed {
        if !matches!(label, Some((sel, _, _)) if sel == selector) {
            tests.push(leaf);
        }
    }
    any(arena, tests).map(Some)
}
