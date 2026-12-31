//! Shared, read-only SIR queries used by CFG-producing optimization passes.

use crate::ir::cfg::SirCfg;
use crate::ir::*;
use crate::{HashMap, HashSet};
use num_traits::Zero;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::optimizer) enum UseSite {
    Instruction { block: BlockId, index: usize },
    BranchCondition { block: BlockId },
    TrueEdgeArgument { block: BlockId },
    FalseEdgeArgument { block: BlockId },
    JumpArgument { block: BlockId },
}

impl UseSite {
    pub(in crate::optimizer) fn block(self) -> BlockId {
        match self {
            Self::Instruction { block, .. }
            | Self::BranchCondition { block }
            | Self::TrueEdgeArgument { block }
            | Self::FalseEdgeArgument { block }
            | Self::JumpArgument { block } => block,
        }
    }
}

type Fact = (RegisterId, bool);

/// Necessary branch outcomes form paths in the dominator tree. A block
/// inherits its parent's path and contributes at most one new fact. A
/// priority chain can have thousands of such blocks, so keep one link per
/// contribution rather than copying all its ancestors into every block.
pub(in crate::optimizer) struct PredicateFacts<'a> {
    cfg: &'a SirCfg,
    heads: Vec<Option<usize>>,
    links: Vec<FactLink>,
    preorder: Vec<usize>,
    /// Outermost subtrees proving each outcome, in traversal order. For
    /// any one outcome these subtrees are disjoint.
    roots: HashMap<Fact, Vec<usize>>,
}

struct FactLink {
    parent: Option<usize>,
    fact: Fact,
    len: usize,
}

impl PredicateFacts<'_> {
    fn root(&self, block: usize, fact: &Fact) -> Option<usize> {
        let roots = self.roots.get(fact)?;
        let end = roots.partition_point(|&root| self.preorder[root] <= self.preorder[block]);
        let &root = roots[..end].last()?;
        self.cfg.dominators.dominates(root, block).then_some(root)
    }

    pub(in crate::optimizer) fn contains(&self, block: usize, fact: &Fact) -> bool {
        self.root(block, fact).is_some()
    }

    pub(in crate::optimizer) fn len(&self, block: usize) -> usize {
        self.heads[block].map_or(0, |id| self.links[id].len)
    }

    pub(in crate::optimizer) fn iter(&self, block: usize) -> impl Iterator<Item = &Fact> {
        std::iter::successors(self.heads[block], |&id| self.links[id].parent)
            .map(|id| &self.links[id].fact)
    }

    /// The incoming edge's own test takes precedence. Otherwise select
    /// the last distinct outcome on the path, as in a reverse path scan.
    pub(in crate::optimizer) fn on_edge(
        &self,
        predecessor: BlockId,
        edge: Option<Fact>,
        condition: RegisterId,
    ) -> Option<bool> {
        if let Some((reg, value)) = edge
            && reg == condition
        {
            return Some(value);
        }
        let block = self.cfg.block_index(predecessor)?;
        [false, true]
            .into_iter()
            .filter_map(|value| {
                self.root(block, &(condition, value))
                    .map(|root| (self.preorder[root], value))
            })
            .max()
            .map(|(_, value)| value)
    }
}

pub(in crate::optimizer) fn predicate_facts<'a>(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    cfg: &'a SirCfg,
) -> PredicateFacts<'a> {
    let mut facts = PredicateFacts {
        cfg,
        heads: vec![None; cfg.block_ids.len()],
        links: Vec::new(),
        preorder: vec![0; cfg.block_ids.len()],
        roots: HashMap::default(),
    };
    if cfg.block_ids.is_empty() {
        return facts;
    }
    let mut pending = vec![0];
    let mut visit = 0;
    while let Some(block) = pending.pop() {
        facts.preorder[block] = visit;
        visit += 1;
        pending.extend(cfg.dominators.children[block].iter().copied());
        let Some(parent) = cfg.dominators.idom[block] else {
            continue;
        };
        facts.heads[block] = facts.heads[parent];
        let SIRTerminator::Branch {
            cond,
            true_block,
            false_block,
        } = &eu.blocks[&cfg.block_ids[parent]].terminator
        else {
            continue;
        };
        let true_index = cfg.block_index(true_block.0).unwrap();
        let false_index = cfg.block_index(false_block.0).unwrap();
        // A successor dominating this block does not prove which edge was
        // taken: the other arm may join that same successor. Only infer an
        // outcome when the successor can be entered through this edge alone.
        // Reject entry/backedge and coincident-target cases conservatively.
        let exclusive_edge = |successor: usize| {
            successor != 0
                && true_index != false_index
                && cfg.predecessors[successor].as_slice() == [parent]
        };
        let fact = if exclusive_edge(true_index) && cfg.dominators.dominates(true_index, block) {
            Some((*cond, true))
        } else if exclusive_edge(false_index) && cfg.dominators.dominates(false_index, block) {
            Some((*cond, false))
        } else {
            None
        };
        if let Some(fact) = fact {
            let roots = facts.roots.entry(fact).or_default();
            if roots
                .last()
                .is_some_and(|&root| cfg.dominators.dominates(root, block))
            {
                continue;
            }
            roots.push(block);
            facts.heads[block] = Some(facts.links.len());
            facts.links.push(FactLink {
                parent: facts.heads[parent],
                fact,
                len: facts.len(parent) + 1,
            });
        }
    }
    facts
}

pub(in crate::optimizer) fn instruction_uses(
    inst: &SIRInstruction<RegionedAbsoluteAddr>,
) -> Vec<RegisterId> {
    let mut uses = Vec::new();
    inst.for_each_use(|register| uses.push(register));
    uses
}

pub(in crate::optimizer) fn collect_uses(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
) -> HashMap<RegisterId, Vec<UseSite>> {
    let mut result = HashMap::<RegisterId, Vec<UseSite>>::default();
    for block in eu.blocks.values() {
        for (index, inst) in block.instructions.iter().enumerate() {
            for reg in instruction_uses(inst) {
                result.entry(reg).or_default().push(UseSite::Instruction {
                    block: block.id,
                    index,
                });
            }
        }
        match &block.terminator {
            SIRTerminator::Jump(_, args) => {
                for &reg in args {
                    result
                        .entry(reg)
                        .or_default()
                        .push(UseSite::JumpArgument { block: block.id });
                }
            }
            SIRTerminator::Branch {
                cond,
                true_block,
                false_block,
            } => {
                result
                    .entry(*cond)
                    .or_default()
                    .push(UseSite::BranchCondition { block: block.id });
                for &reg in &true_block.1 {
                    result
                        .entry(reg)
                        .or_default()
                        .push(UseSite::TrueEdgeArgument { block: block.id });
                }
                for &reg in &false_block.1 {
                    result
                        .entry(reg)
                        .or_default()
                        .push(UseSite::FalseEdgeArgument { block: block.id });
                }
            }
            SIRTerminator::Switch { selector, .. } => {
                result
                    .entry(*selector)
                    .or_default()
                    .push(UseSite::BranchCondition { block: block.id });
            }
            SIRTerminator::Return | SIRTerminator::Error(_) => {}
        }
    }
    result
}

/// Compute the set of SSA registers in `eu` whose four-state X/Z mask is
/// statically guaranteed to be all-zero on every execution.
///
/// Only instructions that unconditionally clear or avoid X/Z (such as
/// `ToTwoState`, `EqCase`/`NeCase`, and known immediates) seed the set;
/// `Load` instructions are intentionally not trusted here without storage
/// metadata so the result is sound for any four-state memory layout.
pub(in crate::optimizer) fn known_two_state_registers<A>(
    eu: &ExecutionUnit<A>,
) -> HashSet<RegisterId> {
    infer_two_state(eu, |_, _| false, |_| false, |_| false)
}

// Reserve linear space even for SIR whose IDs approach usize::MAX.
struct RegisterSet {
    dense: Vec<bool>,
    sparse: HashSet<RegisterId>,
}

impl RegisterSet {
    fn new(capacity: usize) -> Self {
        Self {
            dense: vec![false; capacity],
            sparse: HashSet::default(),
        }
    }

    fn insert(&mut self, reg: RegisterId) {
        if let Some(bit) = self.dense.get_mut(reg.0) {
            *bit = true;
        } else {
            self.sparse.insert(reg);
        }
    }

    fn contains(&self, reg: RegisterId) -> bool {
        self.dense
            .get(reg.0)
            .copied()
            .unwrap_or_else(|| self.sparse.contains(&reg))
    }

    fn finish(mut self) -> HashSet<RegisterId> {
        for (idx, flag) in self.dense.into_iter().enumerate() {
            if flag {
                self.sparse.insert(RegisterId(idx));
            }
        }
        self.sparse
    }
}

fn infer_two_state<A>(
    eu: &ExecutionUnit<A>,
    trusted_load: impl Fn(RegisterId, &A) -> bool,
    trusted_call: impl Fn(RegisterId) -> bool,
    guarded: impl Fn(RegisterId) -> bool,
) -> HashSet<RegisterId> {
    // Reverse postorder so acyclic CFGs converge in a single pass.
    let mut rpo = Vec::with_capacity(eu.blocks.len());
    if eu.blocks.contains_key(&eu.entry_block_id) {
        let mut visited = HashSet::default();
        let mut stack: Vec<(BlockId, bool)> = vec![(eu.entry_block_id, false)];
        while let Some((bid, expanded)) = stack.pop() {
            if expanded {
                rpo.push(bid);
                continue;
            }
            if !visited.insert(bid) {
                continue;
            }
            let Some(block) = eu.blocks.get(&bid) else {
                continue;
            };
            stack.push((bid, true));
            let mut push = |target: BlockId| {
                if !visited.contains(&target) && eu.blocks.contains_key(&target) {
                    stack.push((target, false));
                }
            };
            match &block.terminator {
                SIRTerminator::Jump(target, _) => push(*target),
                SIRTerminator::Branch {
                    true_block,
                    false_block,
                    ..
                } => {
                    push(false_block.0);
                    push(true_block.0);
                }
                SIRTerminator::Switch { cases, default, .. } => {
                    push(*default);
                    for case in cases.iter().rev() {
                        push(case.target);
                    }
                }
                SIRTerminator::Return | SIRTerminator::Error(_) => {}
            }
        }
        rpo.reverse();
    }

    let capacity = eu.register_map.len().saturating_mul(2);
    let mut known_bits = RegisterSet::new(capacity);
    let mut nonzero_imm = RegisterSet::new(capacity);
    let mut incoming: HashMap<(BlockId, usize), Vec<RegisterId>> = HashMap::default();
    let mut pred_count: HashMap<BlockId, usize> = HashMap::default();
    let mut has_phi_blocks = false;

    for &bid in &rpo {
        let block = &eu.blocks[&bid];
        if bid != eu.entry_block_id && !block.params.is_empty() {
            has_phi_blocks = true;
        }
        for inst in &block.instructions {
            match inst {
                SIRInstruction::Imm(dst, val) if val.mask.is_zero() => {
                    known_bits.insert(*dst);
                    if !val.payload.is_zero() {
                        nonzero_imm.insert(*dst);
                    }
                }
                SIRInstruction::Unary(dst, UnaryOp::ToTwoState, _)
                | SIRInstruction::Binary(dst, _, BinaryOp::EqCase | BinaryOp::NeCase, _) => {
                    known_bits.insert(*dst);
                }
                SIRInstruction::Load(dst, addr, _, _) if trusted_load(*dst, addr) => {
                    known_bits.insert(*dst);
                }
                SIRInstruction::ExternCall { dst: Some(dst), .. }
                | SIRInstruction::Call { dst: Some(dst), .. }
                    if trusted_call(*dst) =>
                {
                    known_bits.insert(*dst);
                }
                _ => {}
            }
        }
        let mut record_edge = |target: BlockId, args: &[RegisterId]| {
            *pred_count.entry(target).or_insert(0) += 1;
            for (idx, &arg) in args.iter().enumerate() {
                incoming.entry((target, idx)).or_default().push(arg);
            }
        };
        match &block.terminator {
            SIRTerminator::Jump(target, args) => record_edge(*target, args),
            SIRTerminator::Branch {
                true_block,
                false_block,
                ..
            } => {
                record_edge(true_block.0, &true_block.1);
                record_edge(false_block.0, &false_block.1);
            }
            SIRTerminator::Switch { cases, default, .. } => {
                for case in cases {
                    *pred_count.entry(case.target).or_insert(0) += 1;
                }
                *pred_count.entry(*default).or_insert(0) += 1;
            }
            SIRTerminator::Return | SIRTerminator::Error(_) => {}
        }
    }

    let mut is_first_pass = true;
    loop {
        let mut changed = false;
        for &bid in &rpo {
            let block = &eu.blocks[&bid];
            if has_phi_blocks
                && bid != eu.entry_block_id
                && !block.params.is_empty()
                && let Some(&preds) = pred_count.get(&bid)
                && preds > 0
            {
                for (idx, &param) in block.params.iter().enumerate() {
                    if known_bits.contains(param) {
                        continue;
                    }
                    if let Some(args) = incoming.get(&(bid, idx))
                        && args.len() == preds
                        && args.iter().all(|&arg| known_bits.contains(arg))
                    {
                        known_bits.insert(param);
                        changed = true;
                    }
                }
            }
            for inst in &block.instructions {
                match inst {
                    SIRInstruction::Unary(dst, op, src)
                        if !known_bits.contains(*dst)
                            && !matches!(
                                op,
                                UnaryOp::FromPlanes | UnaryOp::ToPlanes | UnaryOp::Float { .. }
                            )
                            && known_bits.contains(*src) =>
                    {
                        known_bits.insert(*dst);
                        changed = true;
                    }
                    SIRInstruction::Binary(dst, lhs, op, rhs) if !known_bits.contains(*dst) => {
                        let produces_two_state = match op {
                            BinaryOp::EqWildcard | BinaryOp::NeWildcard => {
                                known_bits.contains(*lhs)
                            }
                            BinaryOp::DivU | BinaryOp::DivS | BinaryOp::RemU | BinaryOp::RemS => {
                                known_bits.contains(*lhs)
                                    && known_bits.contains(*rhs)
                                    && (nonzero_imm.contains(*rhs) || guarded(*dst))
                            }
                            BinaryOp::Float { .. } => false,
                            _ => known_bits.contains(*lhs) && known_bits.contains(*rhs),
                        };
                        if produces_two_state {
                            known_bits.insert(*dst);
                            changed = true;
                        }
                    }
                    SIRInstruction::Mux(dst, cond, true_val, false_val)
                        if !known_bits.contains(*dst)
                            && known_bits.contains(*cond)
                            && known_bits.contains(*true_val)
                            && known_bits.contains(*false_val) =>
                    {
                        known_bits.insert(*dst);
                        changed = true;
                    }
                    SIRInstruction::Slice(dst, src, ..)
                        if !known_bits.contains(*dst) && known_bits.contains(*src) =>
                    {
                        known_bits.insert(*dst);
                        changed = true;
                    }
                    SIRInstruction::Concat(dst, args)
                        if !known_bits.contains(*dst)
                            && args.iter().all(|&arg| known_bits.contains(arg)) =>
                    {
                        known_bits.insert(*dst);
                        changed = true;
                    }
                    _ => {}
                }
            }
        }
        // Without phi blocks or back-edges, a single RPO pass visits every
        // definition before all of its uses.
        if !changed || (!has_phi_blocks && is_first_pass) {
            break;
        }
        is_first_pass = false;
    }

    known_bits.finish()
}

/// Compute the set of registers proven to have an all-zero four-state mask
/// under `options`, or `None` in two-state mode.
///
/// Unlike [`known_two_state_registers_with_objects`], this never treats
/// `RegisterType::Bit` on a `Load` or `Call` as sufficient proof on its own;
/// a `Load` is trusted only when `options.known_two_state_objects` explicitly
/// certifies its target object as two-state.
pub(in crate::optimizer) fn known_two_state_registers_for_options(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    options: &crate::PassOptions,
) -> Option<HashSet<RegisterId>> {
    if !options.four_state {
        return None;
    }
    Some(match options.known_two_state_objects.as_deref() {
        Some(objects) => infer_two_state(
            eu,
            |_, addr| known_load(addr, objects),
            |_| false,
            |_| false,
        ),
        None => known_two_state_registers(eu),
    })
}

/// Return proven mask-free registers. None means every register is clear.
///
/// Two-state execution discards masks on immediate values and narrow loads.
/// Entry arguments, wide loads and function results can still supply masks.
/// A Bit declaration alone does not certify any of those sources.
pub(in crate::optimizer) fn proven_clear_registers(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    options: &crate::PassOptions,
) -> Option<HashSet<RegisterId>> {
    if options.four_state {
        return known_two_state_registers_for_options(eu, options);
    }
    if eu
        .blocks
        .get(&eu.entry_block_id)
        .is_none_or(|entry| entry.params.is_empty())
        && !eu.blocks.values().any(|block| {
            block.instructions.iter().any(|inst| {
                matches!(
                    inst,
                    SIRInstruction::Load(_, _, _, 65..) | SIRInstruction::Call { dst: Some(_), .. }
                )
            })
        })
    {
        return None;
    }
    Some(infer_two_state(
        eu,
        |dst, addr| {
            eu.register_map.get(&dst).is_some_and(|ty| ty.width() <= 64)
                || options
                    .known_two_state_objects
                    .as_deref()
                    .is_some_and(|objects| known_load(addr, objects))
        },
        |_| false,
        |_| true,
    ))
}

/// A narrow two-state Load reads just the payload. A copy, slice or
/// concatenation of stored registers would preserve any incoming mask.
pub(in crate::optimizer) fn can_forward_planes(
    four_state: bool,
    load_width: usize,
    source: RegisterId,
    known: Option<&HashSet<RegisterId>>,
) -> bool {
    four_state || load_width > 64 || known.is_none_or(|set| set.contains(&source))
}

pub(in crate::optimizer) fn known_load(
    addr: &RegionedAbsoluteAddr,
    objects: &HashSet<AbsoluteAddr>,
) -> bool {
    matches!(
        addr.region,
        STABLE_REGION | WORKING_REGION | SPARSE_WORKING_REGION
    ) && objects.contains(&addr.absolute_addr())
}

/// Compute the set of SSA registers in `eu` whose four-state X/Z mask is
/// guaranteed to be all-zero on every execution path that does not trap,
/// seeded by a known-two-state object set `known_two_state_objects` (statically
/// two-state objects plus speculatively known-two-state objects `K`).
///
/// Any `Load` from `known_two_state_objects` produces a zero mask because SIR
/// `Load` instructions only read the object's stored mask plane (out-of-bounds
/// and X-index semantics are already lowered to explicit `Branch`/`Mux`
/// instructions before the `Load`). `Div`/`Rem` operations with non-constant
/// divisors are trusted only when listed in `guarded_div_rems`.
pub fn known_two_state_registers_with_objects(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    known_two_state_objects: &HashSet<AbsoluteAddr>,
    guarded_div_rems: &HashSet<RegisterId>,
) -> HashSet<RegisterId> {
    let bit = |reg| matches!(eu.register_map.get(&reg), Some(RegisterType::Bit { .. }));
    infer_two_state(
        eu,
        |reg, addr| bit(reg) || known_load(addr, known_two_state_objects),
        bit,
        |reg| guarded_div_rems.contains(&reg),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(
        branches: &[(usize, usize, usize)],
        count: usize,
    ) -> ExecutionUnit<RegionedAbsoluteAddr> {
        let blocks = (0..count)
            .map(|i| {
                let terminator = match branches.get(i) {
                    Some(&(cond, t, f)) => SIRTerminator::Branch {
                        cond: RegisterId(cond),
                        true_block: (BlockId(t), Vec::new()),
                        false_block: (BlockId(f), Vec::new()),
                    },
                    None => SIRTerminator::Return,
                };
                let id = BlockId(i);
                (
                    id,
                    BasicBlock {
                        id,
                        params: Vec::new(),
                        instructions: Vec::new(),
                        terminator,
                    },
                )
            })
            .collect();
        ExecutionUnit {
            entry_block_id: BlockId(0),
            blocks,
            register_map: Default::default(),
        }
    }

    #[test]
    fn branch_paths_share_facts_with_their_dominators() {
        const DEPTH: usize = 4096;
        let branches: Vec<_> = (0..DEPTH).map(|i| (i, i + 1, DEPTH + 1)).collect();
        let eu = tree(&branches, DEPTH + 2);
        let cfg = SirCfg::analyze_forward_structure(&eu).unwrap();
        let facts = predicate_facts(&eu, &cfg);
        let deepest = cfg.block_index(BlockId(DEPTH)).unwrap();
        assert_eq!(facts.links.len(), DEPTH);
        assert_eq!(facts.len(deepest), DEPTH);
        assert_eq!(facts.iter(deepest).count(), DEPTH);
        assert_eq!(facts.len(cfg.block_index(BlockId(DEPTH + 1)).unwrap()), 0);
        for i in [0, DEPTH / 2, DEPTH - 1] {
            let test = RegisterId(i);
            assert!(facts.contains(deepest, &(test, true)));
            assert!(!facts.contains(deepest, &(test, false)));
            assert_eq!(facts.on_edge(BlockId(i), None, test), None);
            assert_eq!(facts.on_edge(BlockId(i + 1), None, test), Some(true));
            assert_eq!(
                facts.on_edge(BlockId(i + 1), Some((test, false)), test),
                Some(false)
            );
        }
    }

    #[test]
    fn repeated_tests_do_not_leak_across_siblings() {
        let eu = tree(&[(0, 1, 2), (1, 3, 4), (1, 5, 6), (1, 7, 8)], 9);
        let cfg = SirCfg::analyze_forward_structure(&eu).unwrap();
        let facts = predicate_facts(&eu, &cfg);
        for (block, parent, value) in [
            (4, true, false),
            (5, false, true),
            (6, false, false),
            (7, true, true),
            (8, true, false),
        ] {
            let id = BlockId(block);
            assert_eq!(facts.on_edge(id, None, RegisterId(0)), Some(parent));
            assert_eq!(facts.on_edge(id, None, RegisterId(1)), Some(value));
        }
        assert_eq!(facts.len(cfg.block_index(BlockId(7)).unwrap()), 2);
        assert_eq!(facts.len(cfg.block_index(BlockId(8)).unwrap()), 3);
    }
}
