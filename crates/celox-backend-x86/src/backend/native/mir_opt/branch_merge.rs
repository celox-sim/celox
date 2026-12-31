//! Merge adjacent diamonds that branch on the same SSA condition.
//!
//! Move the first diamond's phi nodes to the second diamond's merge, resolving
//! their uses in each arm. This avoids materializing and testing the condition
//! twice while preserving each arm's memory operations and their order.

use super::*;

#[cfg(test)]
mod tests;

struct Plan {
    parent: BlockId,
    edges: [BlockId; 2],
    join: BlockId,
    bodies: [BlockId; 2],
    tail: BlockId,
    aliases: [HashMap<VReg, VReg>; 2],
}

fn find_plan(func: &MFunction) -> Option<Plan> {
    let blocks = func
        .blocks
        .iter()
        .map(|block| (block.id, block))
        .collect::<HashMap<_, _>>();
    let mut predecessors = HashMap::<BlockId, BTreeSet<BlockId>>::default();
    for block in &func.blocks {
        for target in block.successors() {
            predecessors.entry(target).or_default().insert(block.id);
        }
    }
    let has_predecessors = |block, expected: &[BlockId]| {
        predecessors.get(&block).is_some_and(|actual| {
            actual.len() == expected.len() && expected.iter().all(|pred| actual.contains(pred))
        })
    };
    let jump = |id| match blocks[&id].terminator() {
        Some(MInst::Jump { target }) => Some(*target),
        _ => None,
    };
    func.blocks.iter().find_map(|parent| {
        let &MInst::Branch {
            cond,
            true_bb,
            false_bb,
        } = parent.terminator()?
        else {
            return None;
        };
        let edges = [true_bb, false_bb];
        if edges.iter().any(|edge| {
            let block = blocks[edge];
            !has_predecessors(*edge, &[parent.id])
                || !block.phis.is_empty()
                || block.insts.len() != 1
        }) {
            return None;
        }
        let join = jump(edges[0])?;
        if jump(edges[1])? != join || !has_predecessors(join, &edges) {
            return None;
        }
        let block = blocks[&join];
        let &[
            MInst::Branch {
                cond: next,
                true_bb,
                false_bb,
            },
        ] = block.insts.as_slice()
        else {
            return None;
        };
        if next != cond {
            return None;
        }
        let bodies = [true_bb, false_bb];
        if bodies.iter().any(|body| !has_predecessors(*body, &[join])) {
            return None;
        }
        let tail = jump(bodies[0])?;
        if jump(bodies[1])? != tail || !has_predecessors(tail, &bodies) {
            return None;
        }
        if [
            parent.id, edges[0], edges[1], join, bodies[0], bodies[1], tail,
        ]
        .into_iter()
        .collect::<HashSet<_>>()
        .len()
            != 7
        {
            return None;
        }
        let mut aliases = [HashMap::default(), HashMap::default()];
        for phi in &block.phis {
            if phi.sources.len() != 2 {
                return None;
            }
            for (arm, edge) in edges.into_iter().enumerate() {
                let source = phi
                    .sources
                    .iter()
                    .find_map(|&(pred, source)| (pred == edge).then_some(source))?;
                aliases[arm].insert(phi.dst, source);
            }
        }
        Some(Plan {
            parent: parent.id,
            edges,
            join,
            bodies,
            tail,
            aliases,
        })
    })
}

pub(super) fn run(func: &mut MFunction) {
    for _ in 0..256 {
        let Some(plan) = find_plan(func) else { break };
        let mut moved = Vec::new();
        for block in &mut func.blocks {
            if block.id == plan.parent {
                let Some(MInst::Branch {
                    true_bb, false_bb, ..
                }) = block.insts.last_mut()
                else {
                    unreachable!()
                };
                *true_bb = plan.bodies[0];
                *false_bb = plan.bodies[1];
            }
            if block.id == plan.join {
                moved = std::mem::take(&mut block.phis);
                for phi in &mut moved {
                    for (pred, _) in &mut phi.sources {
                        *pred = plan.bodies[usize::from(*pred == plan.edges[1])];
                    }
                }
            }
            if let Some(arm) = plan.bodies.iter().position(|&body| body == block.id) {
                for inst in &mut block.insts {
                    rewrite_uses(inst, &plan.aliases[arm]);
                }
                for phi in &mut block.phis {
                    for (pred, source) in &mut phi.sources {
                        *pred = plan.parent;
                        if let Some(&replacement) = plan.aliases[arm].get(source) {
                            *source = replacement;
                        }
                    }
                }
            }
            if block.id == plan.tail {
                for phi in &mut block.phis {
                    for (pred, source) in &mut phi.sources {
                        let arm = usize::from(*pred == plan.bodies[1]);
                        if let Some(&replacement) = plan.aliases[arm].get(source) {
                            *source = replacement;
                        }
                    }
                }
            }
        }
        func.blocks
            .iter_mut()
            .find(|block| block.id == plan.tail)
            .unwrap()
            .phis
            .extend(moved);
        func.blocks
            .retain(|block| block.id != plan.join && !plan.edges.contains(&block.id));
    }
}

/// Combine successive `if cond { A }; if cond { B }` regions after register
/// predicate selection exposes identical comparisons. Preserve the order of
/// effects in A and B and the incoming values at their common continuation.
pub(crate) fn merge_guarded_updates(func: &mut MFunction) {
    if func.blocks.len() < 5 {
        return;
    }
    let indices: HashMap<_, _> = func
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.id, i))
        .collect();
    let mut incoming = vec![0usize; func.blocks.len()];
    for block in &func.blocks {
        for target in block.successors() {
            // Let CFG construction diagnose a malformed target.
            let Some(&index) = indices.get(&target) else {
                return;
            };
            incoming[index] += 1;
        }
    }
    let mut removed = HashSet::default();
    for head in 0..func.blocks.len() {
        while let Some((first, guard, second, tail)) =
            guarded_updates(func, &indices, &incoming, head)
        {
            let head_id = func.blocks[head].id;
            let first_id = func.blocks[first].id;
            let guard_id = func.blocks[guard].id;
            let second_id = func.blocks[second].id;
            let tail_id = func.blocks[tail].id;
            let mut branch = func.blocks[head].insts.pop().unwrap();
            branch.rewrite_successors(|id| if id == guard_id { tail_id } else { id });
            // Only constants can precede the second test. Keep them available
            // on both edges, including to phi operands in the continuation.
            func.blocks[guard].insts.pop();
            let constants = std::mem::take(&mut func.blocks[guard].insts);
            func.blocks[head].insts.extend(constants);
            func.blocks[head].insts.push(branch);
            func.blocks[first].insts.pop();
            let body = std::mem::take(&mut func.blocks[second].insts);
            func.blocks[first].insts.extend(body);
            for phi in &mut func.blocks[tail].phis {
                for (pred, _) in &mut phi.sources {
                    if *pred == second_id {
                        *pred = first_id;
                    } else if *pred == guard_id {
                        *pred = head_id;
                    }
                }
            }
            // Both outgoing edges to the tail are replaced one-for-one.
            // Incoming counts of every surviving block remain valid.
            removed.extend([guard_id, second_id]);
        }
    }
    func.blocks.retain(|block| !removed.contains(&block.id));
}

fn guarded_updates(
    func: &MFunction,
    indices: &HashMap<BlockId, usize>,
    incoming: &[usize],
    head: usize,
) -> Option<(usize, usize, usize, usize)> {
    let blocks = &func.blocks;
    let branch = blocks[head].terminator()?;
    let targets = |inst: &MInst| match (branch, inst) {
        (
            MInst::Branch { cond, .. },
            MInst::Branch {
                cond: next,
                true_bb,
                false_bb,
            },
        ) if cond == next => Some((*true_bb, *false_bb)),
        (
            MInst::BranchPred { predicate, .. },
            MInst::BranchPred {
                predicate: next,
                true_bb,
                false_bb,
            },
        ) if predicate == next
            && !matches!(
                predicate,
                BranchPredicate::MemoryNonZero { .. } | BranchPredicate::MemoryRangeNonZero { .. }
            ) =>
        {
            Some((*true_bb, *false_bb))
        }
        _ => None,
    };
    let (true_bb, false_bb) = targets(branch)?;
    let jump = |i: usize| match blocks[i].terminator()? {
        MInst::Jump { target } => Some(*target),
        _ => None,
    };
    for (taken, first, guard) in [(true, true_bb, false_bb), (false, false_bb, true_bb)] {
        let (first, guard) = (indices[&first], indices[&guard]);
        if incoming[first] != 1 || incoming[guard] != 2 || jump(first) != Some(blocks[guard].id) {
            continue;
        }
        let Some((test, prefix)) = blocks[guard].insts.split_last() else {
            continue;
        };
        let Some((yes, no)) = targets(test) else {
            continue;
        };
        if !blocks[guard].phis.is_empty()
            || !prefix
                .iter()
                .all(|inst| matches!(inst, MInst::LoadImm { .. }))
        {
            continue;
        }
        let (second, tail) = if taken { (yes, no) } else { (no, yes) };
        let (second, tail) = (indices[&second], indices[&tail]);
        let mut ids = [head, first, guard, second, tail];
        ids.sort_unstable();
        if incoming[second] == 1
            && blocks[second].phis.is_empty()
            && jump(second) == Some(blocks[tail].id)
            && ids.windows(2).all(|pair| pair[0] != pair[1])
        {
            return Some((first, guard, second, tail));
        }
    }
    None
}
