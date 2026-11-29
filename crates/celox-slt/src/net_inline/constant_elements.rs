//! Propagate known words through statically indexed, combinational arrays.
use super::*;
use celox_design::BinaryOp;
use num_bigint::BigUint;

/// Each accepted input is read at a fixed offset from a uniquely driven
/// element. Keep the original storage and writes for all other readers.
pub(super) fn fold<A: Copy + Eq + Hash + Debug>(
    paths: &mut [LogicPath<A>],
    arena: &mut SLTNodeArena<A>,
    producers: &HashMap<A, Vec<usize>>,
    widths: &HashMap<A, usize>,
    pinned: &HashSet<A>,
    cyclic: &HashSet<A>,
    foldable: &[bool],
) -> Result<Vec<usize>, SLTNodeFactsError> {
    let mut drivers = HashMap::default();
    let mut ready = Vec::new();
    for (array, width) in widths {
        if pinned.contains(array) || cyclic.contains(array) || *width == 0 {
            continue;
        }
        let Some(indices) = producers.get(array) else {
            continue;
        };
        let mut elements = HashSet::default();
        if !indices.iter().all(|&i| {
            let path = &paths[i];
            let target = path.target.var().unwrap();
            foldable[i]
                && target.access.lsb.is_multiple_of(*width)
                && target.access.msb - target.access.lsb + 1 == *width
                && elements.insert(target.access)
        }) {
            continue;
        }
        for &i in indices {
            let path = &paths[i];
            let target = *path.target.var().unwrap();
            if crate::get_width(path.expr, arena) == *width {
                drivers.insert(target, i);
                if path.sources.is_empty() {
                    ready.push(i);
                }
            }
        }
    }
    if ready.is_empty() {
        return Ok(vec![]);
    }
    let mut consumers = HashMap::<_, Vec<_>>::default();
    let mut pending = vec![0; paths.len()];
    for (i, path) in paths.iter().enumerate() {
        if foldable[i] && path.sources.iter().all(|s| drivers.contains_key(s)) {
            pending[i] = path.sources.len();
            for source in &path.sources {
                consumers.entry(*source).or_default().push(i);
            }
        }
    }
    // Visit consumers only when every declared input has a value. Retain
    // dependencies if the expression itself has an unsupported read.
    ready.sort_unstable();
    let mut known = HashMap::default();
    let mut memo = HashMap::default();
    let mut changed = Vec::new();
    while let Some(i) = ready.pop() {
        let path = &mut paths[i];
        if !evaluate(path.expr, arena, &known, &mut memo) {
            continue;
        }
        let target = *path.target.var().unwrap();
        let value = memo[&path.expr].clone();
        if !path.sources.is_empty() {
            path.expr = arena.alloc(SLTNode::Constant(
                value.clone(),
                0u8.into(),
                crate::get_width(path.expr, arena),
                crate::lower::bound_signed(path.expr, arena),
            ))?;
            path.sources.clear();
            changed.push(i);
        }
        if drivers.get(&target) != Some(&i) {
            continue;
        }
        known.insert(target, value);
        for &consumer in consumers.get(&target).into_iter().flatten() {
            pending[consumer] -= 1;
            if pending[consumer] == 0 {
                ready.push(consumer);
            }
        }
    }
    Ok(changed)
}

/// Fold ordinary, fully known expressions. Memoize successes only: another
/// element can become known later.
fn evaluate<A: Copy + Eq + Hash>(
    root: NodeId,
    arena: &SLTNodeArena<A>,
    known: &HashMap<VarAtomBase<A>, BigUint>,
    memo: &mut HashMap<NodeId, BigUint>,
) -> bool {
    let mut work = vec![(root, false)];
    while let Some((id, expanded)) = work.pop() {
        if memo.contains_key(&id) {
            continue;
        }
        let node = arena.get(id);
        if !expanded {
            work.push((id, true));
            work.extend(crate::canon::operands(node).into_iter().map(|c| (c, false)));
            continue;
        }
        let value = match node {
            SLTNode::Input {
                variable,
                index,
                access,
                ..
            } if index.is_empty() => known
                .get(&VarAtomBase {
                    id: *variable,
                    access: *access,
                })
                .cloned(),
            // Leave unequal operand widths to lowering's extension rules.
            SLTNode::Binary(l, _, r)
                if crate::get_width(*l, arena) != crate::get_width(*r, arena) =>
            {
                None
            }
            SLTNode::Concat(parts)
                if parts
                    .iter()
                    .any(|(part, width)| crate::get_width(*part, arena) != *width) =>
            {
                None
            }
            SLTNode::Binary(l, BinaryOp::LtU, r) => {
                Some(BigUint::from(u8::from(memo[l] < memo[r])))
            }
            SLTNode::Mux {
                cond,
                then_expr,
                else_expr,
            } if crate::get_width(*cond, arena) == 1
                && crate::get_width(*then_expr, arena) == crate::get_width(*else_expr, arena) =>
            {
                let arm = if memo[cond].bits() == 0 {
                    else_expr
                } else {
                    then_expr
                };
                Some(memo[arm].clone())
            }
            _ => crate::lower::eval_const_node(id, arena, |c| {
                Some((memo.get(&c)?.clone(), 0u8.into()))
            })
            .and_then(|(value, mask)| (mask.bits() == 0).then_some(value)),
        };
        let Some(value) = value else { return false };
        memo.insert(id, value);
    }
    true
}
