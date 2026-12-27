use std::collections::VecDeque;
use std::rc::Rc;

use crate::ir::*;
use crate::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct WorkingKey {
    addr: AbsoluteAddr,
    offset: usize,
    bits: usize,
}

impl WorkingKey {
    fn from_access(access: MemoryAccess<'_, RegionedAbsoluteAddr>) -> Option<Self> {
        if access.addr.region != WORKING_REGION {
            return None;
        }
        // Saturation would turn a nonempty range at usize::MAX into an
        // empty one. Leave such writes in place and treat reads as unknown.
        let offset = access.offset.constant_bit_offset()?;
        offset.checked_add(access.width)?;
        Some(Self {
            addr: access.addr.absolute_addr(),
            offset,
            bits: access.width,
        })
    }

    fn end(self) -> usize {
        self.offset + self.bits
    }

    fn overlaps(self, other: Self) -> bool {
        self.addr == other.addr && self.offset < other.end() && other.offset < self.end()
    }

    fn covers(self, other: Self) -> bool {
        self.addr == other.addr && self.offset <= other.offset && other.end() <= self.end()
    }
}

fn read_working_key(inst: &SIRInstruction<RegionedAbsoluteAddr>) -> Option<WorkingKey> {
    inst.memory_read().and_then(WorkingKey::from_access)
}

/// The WORKING ranges `inst` reads: its one static access, or every
/// WORKING object observed by a call, a trigger or a capture, each whole.
fn read_working_keys(
    inst: &SIRInstruction<RegionedAbsoluteAddr>,
) -> impl Iterator<Item = WorkingKey> + '_ {
    let objects = match inst.state_reads() {
        StateAccess::Objects(objects) => objects,
        _ => &[],
    };
    read_working_key(inst).into_iter().chain(
        objects
            .iter()
            .filter(|object| object.region == WORKING_REGION)
            .map(|object| WorkingKey {
                addr: object.absolute_addr(),
                offset: 0,
                bits: usize::MAX,
            }),
    )
}

/// A dynamic read, a native kernel, or a change notification that observes
/// the prior destination can make an otherwise dead working store observable.
fn may_observe_untracked_working_bits(inst: &SIRInstruction<RegionedAbsoluteAddr>) -> bool {
    matches!(inst.state_reads(), StateAccess::Everything)
        || inst.memory_read().is_some_and(|access| {
            access.addr.region == WORKING_REGION && WorkingKey::from_access(access).is_none()
        })
        || (inst.is_observable()
            && inst
                .memory_write()
                .is_some_and(|w| w.addr.region == WORKING_REGION))
}

fn working_store_key(inst: &SIRInstruction<RegionedAbsoluteAddr>) -> Option<WorkingKey> {
    inst.memory_write().and_then(WorkingKey::from_access)
}

fn successor_blocks(block: &BasicBlock<RegionedAbsoluteAddr>) -> Vec<BlockId> {
    match &block.terminator {
        SIRTerminator::Jump(dst, _) => vec![*dst],
        SIRTerminator::Branch {
            true_block,
            false_block,
            ..
        } => vec![true_block.0, false_block.0],
        SIRTerminator::Switch { cases, default, .. } => cases
            .iter()
            .map(|case| case.target)
            .chain(std::iter::once(*default))
            .collect(),
        SIRTerminator::Return | SIRTerminator::Error(_) => Vec::new(),
    }
}

// A block usually inherits nearly all of a successor's live set. Keep one
// word inline for small units and share unchanged subtrees for larger ones.
// Even a million identical live-ins then need only a million root handles.
#[derive(Clone, PartialEq, Eq)]
enum LiveBits {
    Word(u64),
    Split {
        half: usize,
        children: Rc<[Self; 2]>,
    },
}

impl LiveBits {
    fn with_len(bits: usize) -> Self {
        let mut root = Self::Word(0);
        let mut half = 64usize;
        while half < bits {
            root = Self::Split {
                half,
                children: Rc::new([root.clone(), root]),
            };
            half = half.saturating_mul(2);
        }
        root
    }

    fn insert(&mut self, bit: usize) {
        if !self.contains(bit) {
            *self.word_mut(bit) |= 1u64 << (bit % 64);
        }
    }

    fn remove(&mut self, bit: usize) {
        if self.contains(bit) {
            *self.word_mut(bit) &= !(1u64 << (bit % 64));
        }
    }

    fn word_mut(&mut self, bit: usize) -> &mut u64 {
        match self {
            Self::Word(word) => word,
            Self::Split { half, children } => {
                let index = usize::from(bit >= *half);
                Rc::make_mut(children)[index].word_mut(bit - index * *half)
            }
        }
    }

    fn contains(&self, bit: usize) -> bool {
        match self {
            Self::Word(word) => word & (1u64 << bit) != 0,
            Self::Split { half, children } => {
                let index = usize::from(bit >= *half);
                children[index].contains(bit - index * *half)
            }
        }
    }

    // Preserve sharing at joins too. Two different paths can turn back
    // into one of their inputs, e.g. when only one overwrites a store.
    fn union_with(&mut self, other: &Self) {
        match (self, other) {
            (Self::Word(word), Self::Word(rhs)) => *word |= rhs,
            (Self::Split { children, .. }, Self::Split { children: rhs, .. }) => {
                if Rc::ptr_eq(children, rhs) {
                    return;
                }
                let mut joined = children.as_ref().clone();
                for (child, other) in joined.iter_mut().zip(rhs.iter()) {
                    child.union_with(other);
                }
                if joined == **rhs {
                    Rc::clone_from(children, rhs);
                } else if joined != **children {
                    *children = Rc::new(joined);
                }
            }
            _ => unreachable!("all live sets in a unit have the same width"),
        }
    }
}

fn live_out(
    successors: &[usize],
    live_in: &[LiveBits],
    unknown_in: &[bool],
    exit: &LiveBits,
) -> (LiveBits, bool) {
    let Some((&first, rest)) = successors.split_first() else {
        return (exit.clone(), false);
    };
    let mut bits = live_in[first].clone();
    let mut unknown = unknown_in[first];
    for &successor in rest {
        bits.union_with(&live_in[successor]);
        unknown |= unknown_in[successor];
    }
    (bits, unknown)
}

#[derive(Default)]
struct StoreTransfer {
    overlapping_reads: Vec<usize>,
    covered_reads: Vec<usize>,
}

fn store_transfer(
    key: WorkingKey,
    reads_by_addr: &HashMap<AbsoluteAddr, Vec<(WorkingKey, usize)>>,
) -> StoreTransfer {
    let mut transfer = StoreTransfer::default();
    if let Some(reads) = reads_by_addr.get(&key.addr) {
        for &(read, index) in reads {
            if key.overlaps(read) {
                transfer.overlapping_reads.push(index);
            }
            if key.covers(read) {
                transfer.covered_reads.push(index);
            }
        }
    }
    transfer
}

/// A call or halt can expose pending values to the caller. Notifications
/// implicitly read the old destination and a non-static read may alias any
/// tracked range. Earlier writes still die if overwritten before this point.
fn observes_pending_state(inst: &SIRInstruction<RegionedAbsoluteAddr>) -> bool {
    inst.is_host_interaction() || inst.may_fail() || may_observe_untracked_working_bits(inst)
}

fn transfer_block(
    block: &BasicBlock<RegionedAbsoluteAddr>,
    mut live: LiveBits,
    mut unknown: bool,
    read_index: &HashMap<WorkingKey, usize>,
    store_transfers: &HashMap<WorkingKey, StoreTransfer>,
    external: Option<&LiveBits>,
) -> (LiveBits, bool) {
    for inst in block.instructions.iter().rev() {
        if let Some(external) = external
            && observes_pending_state(inst)
        {
            live.union_with(external);
        } else if may_observe_untracked_working_bits(inst) {
            unknown = true;
        } else if inst.has_opaque_state_access() {
            for key in read_working_keys(inst) {
                live.insert(read_index[&key]);
            }
        } else if let Some(key) = read_working_key(inst) {
            live.insert(read_index[&key]);
        } else if let Some(key) = working_store_key(inst)
            && !unknown
        {
            for &read in &store_transfers[&key].covered_reads {
                live.remove(read);
            }
        }
    }
    (live, unknown)
}

// Backward dataflow should visit successors before predecessors. Block IDs
// cease to reflect execution order after control-flow rewrites; reversing
// their numeric order can propagate one read through a long chain repeatedly.
// Include disconnected blocks, which this pass has always analyzed as well.
fn backward_order(successors: &[Vec<usize>]) -> VecDeque<usize> {
    let mut visited = vec![false; successors.len()];
    let mut order = VecDeque::with_capacity(successors.len());
    let mut stack = Vec::new();
    for root in 0..successors.len() {
        if visited[root] {
            continue;
        }
        visited[root] = true;
        stack.push((root, 0));
        while let Some((block, next)) = stack.last_mut() {
            if *next == successors[*block].len() {
                order.push_back(*block);
                stack.pop();
                continue;
            }
            let successor = successors[*block][*next];
            *next += 1;
            if !visited[successor] {
                visited[successor] = true;
                stack.push((successor, 0));
            }
        }
    }
    order
}

pub(in crate::optimizer) fn eliminate_dead_working_stores(
    eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
) {
    eliminate_stores(eu, false);
}

/// The caller may publish any pending range after this unit returns.
/// A store can still be dead if every path overwrites it before observation.
pub(in crate::optimizer) fn eliminate_overwritten_working_stores(
    eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
) -> bool {
    eliminate_stores(eu, true)
}

fn eliminate_stores(eu: &mut ExecutionUnit<RegionedAbsoluteAddr>, live_at_exit: bool) -> bool {
    let mut read_keys = Vec::new();
    let mut read_index = HashMap::default();
    let mut store_keys = HashSet::default();
    let mut repeated = false;
    for block in eu.blocks.values() {
        for inst in &block.instructions {
            for key in read_working_keys(inst) {
                read_index.entry(key).or_insert_with(|| {
                    read_keys.push(key);
                    read_keys.len() - 1
                });
            }
            if let Some(key) = working_store_key(inst) {
                repeated |= !store_keys.insert(key);
            }
        }
    }
    if store_keys.is_empty() || (live_at_exit && !repeated) {
        return false;
    }
    if live_at_exit {
        for &key in &store_keys {
            read_index.entry(key).or_insert_with(|| {
                read_keys.push(key);
                read_keys.len() - 1
            });
        }
    }
    let mut exit = LiveBits::with_len(read_keys.len());
    if live_at_exit {
        for key in &store_keys {
            exit.insert(read_index[key]);
        }
    }

    let mut reads_by_addr: HashMap<AbsoluteAddr, Vec<(WorkingKey, usize)>> = HashMap::default();
    for (index, &key) in read_keys.iter().enumerate() {
        reads_by_addr
            .entry(key.addr)
            .or_default()
            .push((key, index));
    }
    let store_transfers = store_keys
        .into_iter()
        .map(|key| (key, store_transfer(key, &reads_by_addr)))
        .collect::<HashMap<_, _>>();

    let mut block_ids = eu.blocks.keys().copied().collect::<Vec<_>>();
    block_ids.sort_unstable();
    let block_index = block_ids
        .iter()
        .enumerate()
        .map(|(index, &block)| (block, index))
        .collect::<HashMap<_, _>>();
    let successors = block_ids
        .iter()
        .map(|block| {
            successor_blocks(&eu.blocks[block])
                .into_iter()
                .filter_map(|target| block_index.get(&target).copied())
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let mut predecessors = vec![Vec::new(); block_ids.len()];
    for (block, targets) in successors.iter().enumerate() {
        for &target in targets {
            predecessors[target].push(block);
        }
    }

    // In an outlined function, keep the last pending value even on a
    // non-returning path unless a later store definitely replaces it.
    let external = live_at_exit.then_some(&exit);
    let mut live_in = vec![exit.clone(); block_ids.len()];
    let mut unknown_in = vec![false; block_ids.len()];
    let mut queued = vec![true; block_ids.len()];
    let mut work = backward_order(&successors);
    while let Some(block) = work.pop_front() {
        queued[block] = false;
        let (out, out_unknown) = live_out(&successors[block], &live_in, &unknown_in, &exit);
        let (next, next_unknown) = transfer_block(
            &eu.blocks[&block_ids[block]],
            out,
            out_unknown,
            &read_index,
            &store_transfers,
            external,
        );
        if next == live_in[block] && next_unknown == unknown_in[block] {
            continue;
        }
        live_in[block] = next;
        unknown_in[block] = next_unknown;
        for &predecessor in &predecessors[block] {
            if !queued[predecessor] {
                queued[predecessor] = true;
                work.push_back(predecessor);
            }
        }
    }

    let mut keep = Vec::new();
    let mut changed = false;
    for (block, block_id) in block_ids.into_iter().enumerate() {
        let (mut live, mut unknown) = live_out(&successors[block], &live_in, &unknown_in, &exit);
        let body = eu.blocks.get_mut(&block_id).expect("indexed block exists");
        keep.clear();
        keep.resize(body.instructions.len(), true);
        for index in (0..body.instructions.len()).rev() {
            let inst = &body.instructions[index];
            if let Some(external) = external
                && observes_pending_state(inst)
            {
                live.union_with(external);
            } else if may_observe_untracked_working_bits(inst) {
                unknown = true;
            } else if inst.has_opaque_state_access() {
                for key in read_working_keys(inst) {
                    live.insert(read_index[&key]);
                }
            } else if let Some(key) = read_working_key(inst) {
                live.insert(read_index[&key]);
            } else if let Some(key) = working_store_key(inst) {
                let transfer = &store_transfers[&key];
                if !unknown
                    && !transfer
                        .overlapping_reads
                        .iter()
                        .any(|&read| live.contains(read))
                {
                    keep[index] = false;
                    changed = true;
                }
                if !unknown {
                    for &read in &transfer.covered_reads {
                        live.remove(read);
                    }
                }
            }
        }
        let mut index = 0usize;
        body.instructions.retain(|_| {
            let retain = keep[index];
            index += 1;
            retain
        });
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{InstanceId, RegisterType};
    use celox_design::StateObjectId as VarId;

    fn address(region: u32, instance: usize) -> RegionedAbsoluteAddr {
        RegionedAbsoluteAddr {
            region,
            instance_id: InstanceId(instance),
            var_id: VarId::default(),
        }
    }

    fn store(
        address: RegionedAbsoluteAddr,
        offset: usize,
        bits: usize,
        source: usize,
    ) -> SIRInstruction<RegionedAbsoluteAddr> {
        SIRInstruction::Store(
            address,
            SIROffset::Static(offset),
            bits,
            RegisterId(source),
            Vec::new(),
            Vec::new(),
        )
    }

    fn unit(
        blocks: impl IntoIterator<Item = BasicBlock<RegionedAbsoluteAddr>>,
    ) -> ExecutionUnit<RegionedAbsoluteAddr> {
        ExecutionUnit {
            entry_block_id: BlockId(0),
            blocks: blocks.into_iter().map(|block| (block.id, block)).collect(),
            register_map: (0..4)
                .map(|register| {
                    (
                        RegisterId(register),
                        RegisterType::Bit {
                            width: 16,
                            signed: false,
                        },
                    )
                })
                .collect(),
        }
    }

    #[test]
    fn live_words_share_unchanged_halves_and_match_dense_unions() {
        for n in [1, 63, 64, 65, 128, 129, 4099] {
            let mut base = LiveBits::with_len(n);
            for bit in (0..n).step_by(3) {
                base.insert(bit);
            }
            let mut left = base.clone();
            let mut right = base.clone();
            for bit in (0..n).step_by(5) {
                left.remove(bit);
                right.insert(bit);
            }
            let mut masked = right.clone();
            for bit in (0..n).step_by(7) {
                masked.remove(bit);
            }
            left.union_with(&masked);
            for bit in 0..n {
                let a = bit % 3 == 0;
                let b = bit % 5 == 0;
                let c = bit % 7 == 0;
                assert_eq!(base.contains(bit), a);
                assert_eq!(right.contains(bit), a || b);
                assert_eq!(left.contains(bit), (a && !b) || ((a || b) && !c));
            }
        }

        let mut published = LiveBits::with_len(1_000_000);
        published.insert(123);
        published.insert(999_999);
        let mut branch = published.clone();
        branch.remove(999_999);
        let LiveBits::Split {
            children: before, ..
        } = &published
        else {
            unreachable!()
        };
        let LiveBits::Split {
            children: after, ..
        } = &branch
        else {
            unreachable!()
        };
        let (LiveBits::Split { children: a, .. }, LiveBits::Split { children: b, .. }) =
            (&before[0], &after[0])
        else {
            unreachable!()
        };
        assert!(Rc::ptr_eq(a, b));
        assert!(!Rc::ptr_eq(before, after));
        branch.union_with(&published);
        let LiveBits::Split {
            children: merged, ..
        } = &branch
        else {
            unreachable!()
        };
        assert!(Rc::ptr_eq(before, merged));
    }

    #[test]
    fn many_working_stores_remain_live_if_only_one_branch_overwrites() {
        let block = |id, addresses: std::ops::Range<usize>, terminator| BasicBlock {
            id: BlockId(id),
            params: vec![],
            instructions: addresses
                .map(|i| store(address(WORKING_REGION, i), 0, 16, 0))
                .collect(),
            terminator,
        };
        let mut eu = unit([
            block(
                0,
                0..1025,
                SIRTerminator::Branch {
                    cond: RegisterId(1),
                    true_block: (BlockId(1), vec![]),
                    false_block: (BlockId(2), vec![]),
                },
            ),
            block(1, 0..890, SIRTerminator::Return),
            block(2, 128..1025, SIRTerminator::Return),
        ]);
        assert!(eliminate_overwritten_working_stores(&mut eu));
        let kept = &eu.blocks[&BlockId(0)].instructions;
        let expected = (0..128)
            .chain(890..1025)
            .map(|i| store(address(WORKING_REGION, i), 0, 16, 0))
            .collect::<Vec<_>>();
        assert_eq!(kept, &expected);
        assert_eq!(eu.blocks[&BlockId(1)].instructions.len(), 890);
        assert_eq!(eu.blocks[&BlockId(2)].instructions.len(), 1025 - 128);
    }

    #[test]
    fn end_overflow_does_not_hide_a_working_read_or_kill_its_source() {
        let working = address(WORKING_REGION, 0);
        let stable = address(STABLE_REGION, 0);
        for (offset, bits) in [(usize::MAX, 1), (usize::MAX - 1, 2)] {
            let mut eu = unit([BasicBlock {
                id: BlockId(0),
                params: Vec::new(),
                instructions: vec![
                    SIRInstruction::Imm(RegisterId(0), SIRValue::new(1u8)),
                    store(working, offset, 1, 0),
                    SIRInstruction::Commit(
                        working,
                        stable,
                        SIROffset::Static(offset),
                        bits,
                        Vec::new(),
                    ),
                ],
                terminator: SIRTerminator::Return,
            }]);
            eu.verify_result().unwrap();
            let original = eu.blocks[&BlockId(0)].instructions.clone();
            eliminate_dead_working_stores(&mut eu);
            assert_eq!(eu.blocks[&BlockId(0)].instructions, original);
        }
    }

    #[test]
    fn exact_stage_makes_the_older_seed_dead() {
        let stable = address(STABLE_REGION, 0);
        let working = address(WORKING_REGION, 0);
        let stage = store(working, 0, 8, 0);
        let apply = SIRInstruction::Commit(working, stable, SIROffset::Static(0), 8, Vec::new());
        let mut eu = unit([BasicBlock {
            id: BlockId(0),
            params: Vec::new(),
            instructions: vec![
                SIRInstruction::Commit(stable, working, SIROffset::Static(0), 8, Vec::new()),
                stage.clone(),
                apply.clone(),
            ],
            terminator: SIRTerminator::Return,
        }]);

        eliminate_dead_working_stores(&mut eu);

        assert_eq!(eu.blocks[&BlockId(0)].instructions, vec![stage, apply]);
    }

    #[test]
    fn packed_array_accesses_use_the_same_logical_ranges_as_element_stores() {
        let working = address(WORKING_REGION, 0);
        let stable = address(STABLE_REGION, 0);
        let packed = SIROffset::PackedElements {
            bit_offset: 8,
            element_width: 8,
        };
        let before = store(working, 0, 8, 0);
        let low = store(working, 8, 8, 0);
        let high = store(working, 16, 8, 1);
        let after = store(working, 24, 8, 1);
        let seed = SIRInstruction::Commit(stable, working, packed.clone(), 16, vec![]);
        let load = SIRInstruction::Load(RegisterId(2), working, packed.clone(), 16);
        let commit = SIRInstruction::Commit(working, stable, packed, 16, vec![]);

        for read in [load, commit] {
            let mut eu = unit([BasicBlock {
                id: BlockId(0),
                params: vec![],
                instructions: vec![
                    before.clone(),
                    low.clone(),
                    seed.clone(),
                    high.clone(),
                    read.clone(),
                    after.clone(),
                ],
                terminator: SIRTerminator::Return,
            }]);
            eliminate_dead_working_stores(&mut eu);
            assert_eq!(
                eu.blocks[&BlockId(0)].instructions,
                vec![seed.clone(), high.clone(), read]
            );
        }
    }

    #[test]
    fn notifying_packed_write_preserves_the_previous_working_value() {
        let working = address(WORKING_REGION, 0);
        let initial = store(working, 0, 8, 0);
        let notify = SIRInstruction::Store(
            working,
            SIROffset::PackedElements {
                bit_offset: 0,
                element_width: 8,
            },
            16,
            RegisterId(1),
            vec![],
            vec![0],
        );
        let mut eu = unit([BasicBlock {
            id: BlockId(0),
            params: vec![],
            instructions: vec![initial.clone(), notify.clone(), store(working, 0, 8, 2)],
            terminator: SIRTerminator::Return,
        }]);
        eliminate_dead_working_stores(&mut eu);
        assert_eq!(eu.blocks[&BlockId(0)].instructions, vec![initial, notify]);
    }

    #[test]
    fn external_publication_keeps_the_last_write_on_each_path() {
        let working = address(WORKING_REGION, 0);
        let first = store(working, 0, 16, 0);
        let last = store(working, 0, 16, 1);
        let part = store(working, 0, 8, 2);
        for (other, exit, remove_first) in [
            (vec![last.clone()], SIRTerminator::Return, true),
            (vec![part], SIRTerminator::Return, false),
            (vec![], SIRTerminator::Error(1), false),
            (vec![], SIRTerminator::Jump(BlockId(2), vec![]), false),
        ] {
            let mut eu = unit([
                BasicBlock {
                    id: BlockId(0),
                    params: vec![],
                    instructions: vec![first.clone()],
                    terminator: SIRTerminator::Branch {
                        cond: RegisterId(3),
                        true_block: (BlockId(1), vec![]),
                        false_block: (BlockId(2), vec![]),
                    },
                },
                BasicBlock {
                    id: BlockId(1),
                    params: vec![],
                    instructions: vec![last.clone()],
                    terminator: SIRTerminator::Return,
                },
                BasicBlock {
                    id: BlockId(2),
                    params: vec![],
                    instructions: other.clone(),
                    terminator: exit,
                },
            ]);
            assert_eq!(eliminate_overwritten_working_stores(&mut eu), remove_first);
            assert_eq!(eu.blocks[&BlockId(0)].instructions.is_empty(), remove_first);
            assert_eq!(
                eu.blocks[&BlockId(1)].instructions.as_slice(),
                std::slice::from_ref(&last)
            );
            assert_eq!(eu.blocks[&BlockId(2)].instructions, other);
        }
    }

    #[test]
    fn observed_pending_values_survive_an_overwrite() {
        let working = address(WORKING_REGION, 0);
        let first = store(working, 0, 16, 0);
        let last = store(working, 0, 16, 1);
        let mut notifying = last.clone();
        if let SIRInstruction::Store(_, _, _, _, _, sites) = &mut notifying {
            sites.push(0);
        }
        for instructions in [
            vec![
                first.clone(),
                SIRInstruction::Load(RegisterId(2), working, SIROffset::Static(7), 1),
                last.clone(),
            ],
            vec![
                first.clone(),
                SIRInstruction::Load(RegisterId(2), working, SIROffset::Dynamic(RegisterId(3)), 1),
                last,
            ],
            vec![first, notifying],
        ] {
            let mut eu = unit([BasicBlock {
                id: BlockId(0),
                params: vec![],
                instructions: instructions.clone(),
                terminator: SIRTerminator::Return,
            }]);
            assert!(!eliminate_overwritten_working_stores(&mut eu));
            assert_eq!(eu.blocks[&BlockId(0)].instructions, instructions);
        }
    }

    #[test]
    fn overwrite_elimination_resumes_on_both_sides_of_a_dynamic_read() {
        let working = address(WORKING_REGION, 0);
        let dead = store(working, 0, 8, 0);
        let before = store(working, 0, 8, 1);
        let after = store(working, 0, 8, 2);
        let read =
            SIRInstruction::Load(RegisterId(3), working, SIROffset::Dynamic(RegisterId(4)), 1);
        let mut eu = unit([BasicBlock {
            id: BlockId(0),
            params: vec![],
            instructions: vec![
                dead.clone(),
                before.clone(),
                read.clone(),
                dead,
                after.clone(),
            ],
            terminator: SIRTerminator::Return,
        }]);

        assert!(eliminate_overwritten_working_stores(&mut eu));
        assert_eq!(
            eu.blocks[&BlockId(0)].instructions,
            vec![before, read, after]
        );
    }

    #[test]
    fn partial_stage_keeps_the_wide_seed_for_uncovered_bits() {
        let stable = address(STABLE_REGION, 0);
        let working = address(WORKING_REGION, 0);
        let seed = SIRInstruction::Commit(stable, working, SIROffset::Static(0), 16, Vec::new());
        let stage = store(working, 0, 8, 0);
        let apply = SIRInstruction::Commit(working, stable, SIROffset::Static(0), 16, Vec::new());
        let mut eu = unit([BasicBlock {
            id: BlockId(0),
            params: Vec::new(),
            instructions: vec![seed.clone(), stage.clone(), apply.clone()],
            terminator: SIRTerminator::Return,
        }]);

        eliminate_dead_working_stores(&mut eu);

        assert_eq!(
            eu.blocks[&BlockId(0)].instructions,
            vec![seed, stage, apply]
        );
    }

    #[test]
    fn seed_stays_live_when_only_one_branch_overwrites_it() {
        let stable = address(STABLE_REGION, 0);
        let working = address(WORKING_REGION, 0);
        let seed = SIRInstruction::Commit(stable, working, SIROffset::Static(0), 8, Vec::new());
        let stage = store(working, 0, 8, 0);
        let apply = SIRInstruction::Commit(working, stable, SIROffset::Static(0), 8, Vec::new());
        let mut eu = unit([
            BasicBlock {
                id: BlockId(0),
                params: Vec::new(),
                instructions: vec![seed.clone()],
                terminator: SIRTerminator::Branch {
                    cond: RegisterId(1),
                    true_block: (BlockId(1), Vec::new()),
                    false_block: (BlockId(2), Vec::new()),
                },
            },
            BasicBlock {
                id: BlockId(1),
                params: Vec::new(),
                instructions: vec![stage.clone()],
                terminator: SIRTerminator::Jump(BlockId(3), Vec::new()),
            },
            BasicBlock {
                id: BlockId(2),
                params: Vec::new(),
                instructions: Vec::new(),
                terminator: SIRTerminator::Jump(BlockId(3), Vec::new()),
            },
            BasicBlock {
                id: BlockId(3),
                params: Vec::new(),
                instructions: vec![apply.clone()],
                terminator: SIRTerminator::Return,
            },
        ]);

        eliminate_dead_working_stores(&mut eu);

        assert_eq!(eu.blocks[&BlockId(0)].instructions, vec![seed]);
        assert_eq!(eu.blocks[&BlockId(1)].instructions, vec![stage]);
        assert_eq!(eu.blocks[&BlockId(3)].instructions, vec![apply]);
    }

    #[test]
    fn dynamic_read_keeps_every_preceding_working_store() {
        let working = address(WORKING_REGION, 0);
        let first = store(working, 0, 8, 0);
        let second = store(working, 8, 8, 1);
        let dynamic =
            SIRInstruction::Load(RegisterId(2), working, SIROffset::Dynamic(RegisterId(3)), 1);
        let mut eu = unit([BasicBlock {
            id: BlockId(0),
            params: Vec::new(),
            instructions: vec![first.clone(), second.clone(), dynamic.clone()],
            terminator: SIRTerminator::Return,
        }]);

        eliminate_dead_working_stores(&mut eu);

        assert_eq!(
            eu.blocks[&BlockId(0)].instructions,
            vec![first, second, dynamic]
        );
    }

    #[test]
    fn shuffled_blocks_preserve_loop_and_dynamic_read_liveness() {
        const BLOCKS: usize = 128;
        let working = address(WORKING_REGION, 0);
        for shuffled in [false, true] {
            let id = |logical| {
                BlockId(if shuffled && logical < BLOCKS {
                    (logical * 73 + 19) % BLOCKS
                } else {
                    logical
                })
            };
            for dynamic in [false, true] {
                let mut eu = unit((0..=BLOCKS).map(|logical| {
                    let mut instructions = vec![store(working, 0, 8, 0)];
                    if dynamic && logical == 32 {
                        instructions.insert(
                            0,
                            SIRInstruction::Load(
                                RegisterId(2),
                                working,
                                SIROffset::Dynamic(RegisterId(3)),
                                8,
                            ),
                        );
                    }
                    if logical == BLOCKS - 1 {
                        instructions.push(SIRInstruction::Load(
                            RegisterId(2),
                            working,
                            SIROffset::Static(0),
                            8,
                        ));
                    }
                    BasicBlock {
                        id: id(logical),
                        params: Vec::new(),
                        instructions,
                        terminator: if logical >= BLOCKS - 1 {
                            SIRTerminator::Return
                        } else if logical == 64 {
                            SIRTerminator::Branch {
                                cond: RegisterId(1),
                                true_block: (id(16), Vec::new()),
                                false_block: (id(65), Vec::new()),
                            }
                        } else {
                            SIRTerminator::Jump(id(logical + 1), Vec::new())
                        },
                    }
                }));
                eu.entry_block_id = id(0);
                eliminate_dead_working_stores(&mut eu);
                for logical in 0..=BLOCKS {
                    let kept = eu.blocks[&id(logical)]
                        .instructions
                        .iter()
                        .any(|inst| working_store_key(inst).is_some());
                    assert_eq!(
                        kept,
                        logical == BLOCKS - 1 || (dynamic && logical <= 64),
                        "shuffled={shuffled} dynamic={dynamic} block={logical}"
                    );
                }
            }
        }
    }

    #[test]
    fn long_shuffled_chain_propagates_reads_in_one_sweep() {
        const BLOCKS: usize = 4096;
        let id = |logical| (logical * 2017 + 127) % BLOCKS;
        let mut successors = vec![Vec::new(); BLOCKS + 1];
        for logical in 0..BLOCKS - 1 {
            successors[id(logical)].push(id(logical + 1));
        }
        let order = backward_order(&successors);
        assert_eq!(order.len(), successors.len());
        let mut live = vec![false; successors.len()];
        live[id(BLOCKS - 1)] = true;
        for block in order {
            for &successor in &successors[block] {
                live[block] |= live[successor];
            }
        }
        assert!(live[..BLOCKS].iter().all(|&live| live));
        assert!(!live[BLOCKS]);
    }
}
