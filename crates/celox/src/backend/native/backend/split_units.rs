//! Compiling a unit list too large for one native function as chunks that
//! run one after another.

use super::*;
use celox_sir::BasicBlock;

/// The most SIR instructions (terminators included) one native function is
/// compiled from: a larger unit list compiles as chunks of at most this
/// many where its cuts allow it. Native codegen holds about 1.3 KB per
/// instruction at its peak (register allocation), so a chunk stays near
/// 0.35 GB however large the unit is.
pub(super) const UNIT_SPLIT_INSTRUCTIONS: usize = 262_144;

/// `units`, merged as one native function would merge them, as chunks that
/// run one after another, each of at most `limit` instructions where the
/// merged unit's cuts allow it; `None` when it fits, or makes a call, or has
/// no cut.
///
/// A cut is the start of a block `k`, in reverse postorder of the merged
/// unit, such that the chunks before and after it share nothing but state:
/// - no block after `k` is entered from before it, other than `k` itself
///   (and the error exits, which each chunk gets a copy of), and `k` takes
///   no parameter;
/// - no register is live across `k`, other than constants and loads of
///   state the unit never writes, which the later chunk computes again;
/// - no object written before `k` is read after it, so no store-to-load
///   forwarding or other rewrite across the cut is given up;
/// - no block before `k` returns: the merged unit returns only past it.
///
/// The merged unit must be acyclic: its cuts are found in one forward pass.
pub(super) fn split_units(units: &[&NativeUnit], limit: usize) -> Option<Vec<NativeUnit>> {
    let size: usize = units
        .iter()
        .flat_map(|unit| unit.blocks.values())
        .map(|block| block.instructions.len() + 1)
        .sum();
    if size <= limit
        || units
            .iter()
            .flat_map(|unit| unit.blocks.values())
            .flat_map(|block| &block.instructions)
            .any(|instruction| {
                matches!(
                    instruction,
                    SIRInstruction::Call { .. } | SIRInstruction::ExternCall { .. }
                ) || instruction.call_effects().is_some()
                    || instruction.accesses_unknown_state()
            })
    {
        return None;
    }
    let (merged, _) = celox_sir::merge_sir_eu_refs_with_provenance(units);
    let order = celox_sir::analysis::reverse_postorder(&merged);
    let blocks = order.len();
    let index: HashMap<BlockId, usize> = order
        .iter()
        .enumerate()
        .map(|(position, &block)| (block, position))
        .collect();
    let block = |position: usize| &merged.blocks[&order[position]];
    let successors = |position: usize| {
        celox_sir::cfg::terminator_successors(&block(position).terminator)
            .into_iter()
            .map(|target| index[&target])
            .collect::<Vec<_>>()
    };
    // An error exit: no instruction, so a chunk branching to it gets a copy.
    let error_exit = |position: usize| {
        let block = block(position);
        block.instructions.is_empty() && matches!(block.terminator, SIRTerminator::Error(_))
    };

    // Acyclic, every block reached, and the earliest predecessor of each.
    let mut earliest_predecessor = vec![usize::MAX; blocks];
    for position in 0..blocks {
        for successor in successors(position) {
            if successor <= position {
                return None;
            }
            earliest_predecessor[successor] = earliest_predecessor[successor].min(position);
        }
    }
    if (1..blocks).any(|position| earliest_predecessor[position] == usize::MAX) {
        return None;
    }

    // The block defining each register, with its instruction when that is a
    // constant or a static load (what a later chunk can compute again), and
    // what writes each object.
    let mut definitions: HashMap<
        RegisterId,
        (usize, Option<SIRInstruction<RegionedAbsoluteAddr>>),
    > = HashMap::default();
    let mut written = HashSet::default();
    for position in 0..blocks {
        let block = block(position);
        for &parameter in &block.params {
            definitions.insert(parameter, (position, None));
        }
        for instruction in &block.instructions {
            match instruction {
                SIRInstruction::Store(address, ..) => {
                    written.insert(*address);
                }
                SIRInstruction::Commit(_, destination, ..) => {
                    written.insert(*destination);
                }
                _ => {}
            }
            if let Some(register) = instruction.defined_register() {
                let copy = matches!(
                    instruction,
                    SIRInstruction::Imm(..) | SIRInstruction::Load(_, _, SIROffset::Static(_), _)
                )
                .then(|| instruction.clone());
                definitions.insert(register, (position, copy));
            }
        }
    }
    let recomputable = |instruction: &SIRInstruction<RegionedAbsoluteAddr>| match instruction {
        SIRInstruction::Imm(..) => true,
        SIRInstruction::Load(_, address, SIROffset::Static(_), _) => !written.contains(address),
        _ => false,
    };

    // Per cut position k (the start of block k): what crosses it, counted
    // with difference arrays over the half-open ranges (from, to].
    let mut crossings = vec![0i64; blocks + 1];
    let mut cross = |from: usize, to: usize| {
        if from < to {
            crossings[from + 1] += 1;
            crossings[to + 1] -= 1;
        }
    };
    for (position, &predecessor) in earliest_predecessor.iter().enumerate().skip(1) {
        // Entering a block past the cut from before it, other than the cut
        // block itself: (earliest predecessor, position - 1].
        if !error_exit(position) {
            cross(predecessor, position - 1);
        }
    }
    let mut last_read = HashMap::<RegionedAbsoluteAddr, usize>::default();
    let mut first_write = HashMap::<RegionedAbsoluteAddr, usize>::default();
    for position in 0..blocks {
        let block = block(position);
        let mut used = |register: RegisterId| {
            let (definition, instruction) = &definitions[&register];
            if !instruction.as_ref().is_some_and(&recomputable) {
                cross(*definition, position);
            }
        };
        for instruction in &block.instructions {
            instruction.for_each_use(&mut used);
            let (reads, writes) = match instruction {
                SIRInstruction::Load(_, address, ..) => (Some(*address), None),
                SIRInstruction::Store(address, ..) => (None, Some(*address)),
                SIRInstruction::Commit(source, destination, ..) => {
                    (Some(*source), Some(*destination))
                }
                _ => (None, None),
            };
            if let Some(address) = reads {
                last_read.insert(address, position);
            }
            if let Some(address) = writes {
                first_write.entry(address).or_insert(position);
            }
        }
        block.terminator.for_each_use(&mut used);
    }
    // A write before a read of the same object: its earliest write and
    // latest read bound every cut between them.
    for (address, &write) in &first_write {
        if let Some(&read) = last_read.get(address) {
            cross(write, read);
        }
    }
    let first_return = (0..blocks)
        .find(|&position| matches!(block(position).terminator, SIRTerminator::Return))
        .unwrap_or(blocks);
    let mut eligible = Vec::new();
    let mut open = 0i64;
    let mut starts = Vec::with_capacity(blocks + 1);
    let mut start = 0usize;
    for (position, delta) in crossings.iter().take(blocks).enumerate() {
        open += delta;
        starts.push(start);
        start += block(position).instructions.len() + 1;
        if position > 0
            && position <= first_return
            && open == 0
            && block(position).params.is_empty()
            && !error_exit(position)
        {
            eligible.push(position);
        }
    }
    starts.push(start);

    // Each chunk ends at the last cut within `limit` of its start, or at the
    // first one past it when none is that close.
    let mut cuts = Vec::new();
    let mut chunk_start = 0usize;
    let mut next = 0usize;
    while starts[blocks] - starts[chunk_start] > limit {
        while next < eligible.len() && eligible[next] <= chunk_start {
            next += 1;
        }
        let Some(&first) = eligible.get(next) else {
            break;
        };
        let mut cut = first;
        let mut candidate = next;
        while let Some(&further) = eligible.get(candidate)
            && starts[further] - starts[chunk_start] <= limit
        {
            cut = further;
            candidate += 1;
        }
        cuts.push(cut);
        chunk_start = cut;
    }
    if cuts.is_empty() {
        return None;
    }

    let fresh_block = merged.blocks.keys().map(|block| block.0).max().unwrap_or(0) + 1;
    let bounds = std::iter::once(0)
        .chain(cuts.iter().copied())
        .chain(std::iter::once(blocks))
        .collect::<Vec<_>>();
    let mut chunks = Vec::with_capacity(bounds.len() - 1);
    for (chunk, range) in bounds.windows(2).enumerate() {
        let (first, end) = (range[0], range[1]);
        let next_cut = (end < blocks).then(|| order[end]);
        let return_block = BlockId(fresh_block + chunk);
        let mut chunk_blocks = HashMap::default();
        let mut returns = false;
        let mut exits = Vec::new();
        for position in first..end {
            let mut block = block(position).clone();
            let mut retarget = |target: &mut BlockId| -> Option<()> {
                match index[target] {
                    inside if (first..end).contains(&inside) => {}
                    _ if Some(*target) == next_cut => {
                        *target = return_block;
                        returns = true;
                    }
                    outside if error_exit(outside) => exits.push(outside),
                    _ => return None,
                }
                Some(())
            };
            if let SIRTerminator::Jump(target, arguments) = &block.terminator
                && Some(*target) == next_cut
            {
                debug_assert!(arguments.is_empty(), "a cut block takes no parameter");
                block.terminator = SIRTerminator::Return;
            }
            match &mut block.terminator {
                SIRTerminator::Jump(target, _) => retarget(target)?,
                SIRTerminator::Branch {
                    true_block,
                    false_block,
                    ..
                } => {
                    retarget(&mut true_block.0)?;
                    retarget(&mut false_block.0)?;
                }
                SIRTerminator::Switch { cases, default, .. } => {
                    for case in cases.iter_mut() {
                        retarget(&mut case.target)?;
                    }
                    retarget(default)?;
                }
                SIRTerminator::Return | SIRTerminator::Error(_) => {}
            }
            chunk_blocks.insert(block.id, block);
        }
        for exit in exits {
            let exit = block(exit).clone();
            chunk_blocks.entry(exit.id).or_insert(exit);
        }
        if returns {
            chunk_blocks.insert(
                return_block,
                BasicBlock {
                    id: return_block,
                    params: Vec::new(),
                    instructions: Vec::new(),
                    terminator: SIRTerminator::Return,
                },
            );
        }
        let entry = order[first];
        // The registers the chunk reads that an earlier chunk defines: each
        // computed again at the chunk's entry.
        let mut referenced = HashSet::default();
        let mut uses = Vec::new();
        for block in chunk_blocks.values() {
            referenced.extend(block.params.iter().copied());
            for instruction in &block.instructions {
                referenced.extend(instruction.defined_register());
                instruction.for_each_use(|register| uses.push(register));
            }
            block
                .terminator
                .for_each_use(|register| uses.push(register));
        }
        let mut recomputed = Vec::new();
        let mut seen = HashSet::default();
        for register in uses {
            referenced.insert(register);
            let (definition, instruction) = &definitions[&register];
            if *definition < first && seen.insert(register) {
                recomputed.push((register, instruction.clone()));
            }
        }
        recomputed.sort_unstable_by_key(|(register, _)| *register);
        let head = recomputed
            .into_iter()
            .map(|(_, instruction)| instruction.filter(|instruction| recomputable(instruction)))
            .collect::<Option<Vec<_>>>()?;
        if !head.is_empty() {
            let entry_block = chunk_blocks.get_mut(&entry).expect("the chunk's entry");
            entry_block.instructions.splice(0..0, head);
        }
        let register_map = merged
            .register_map
            .iter()
            .filter(|(register, _)| referenced.contains(*register))
            .map(|(&register, ty)| (register, ty.clone()))
            .collect();
        let chunk = ExecutionUnit {
            entry_block_id: entry,
            blocks: chunk_blocks,
            register_map,
        };
        if chunk.verify_result().is_err() {
            debug_assert!(false, "a split chunk failed verification");
            return None;
        }
        chunks.push(chunk);
    }
    Some(chunks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use celox_design::{STABLE_REGION, WORKING_REGION};

    fn addr(region: u32, id: usize) -> RegionedAbsoluteAddr {
        RegionedAbsoluteAddr::from_absolute_addr(
            region,
            crate::ir::AbsoluteAddr {
                instance_id: celox_design::InstanceId(0),
                var_id: celox_design::StateObjectId(u32::try_from(id).unwrap()),
            },
        )
    }

    fn load(register: usize, region: u32, id: usize) -> SIRInstruction<RegionedAbsoluteAddr> {
        SIRInstruction::Load(
            RegisterId(register),
            addr(region, id),
            SIROffset::Static(0),
            8,
        )
    }

    fn store(region: u32, id: usize, register: usize) -> SIRInstruction<RegionedAbsoluteAddr> {
        SIRInstruction::Store(
            addr(region, id),
            SIROffset::Static(0),
            8,
            RegisterId(register),
            Vec::new(),
            Vec::new(),
        )
    }

    /// A unit of one block per list of instructions, each jumping to the
    /// next, the last returning.
    fn unit(blocks: Vec<Vec<SIRInstruction<RegionedAbsoluteAddr>>>) -> NativeUnit {
        let count = blocks.len();
        let mut registers = HashSet::default();
        let blocks = blocks
            .into_iter()
            .enumerate()
            .map(|(index, instructions)| {
                for instruction in &instructions {
                    registers.extend(instruction.defined_register());
                    instruction.for_each_use(|register| {
                        registers.insert(register);
                    });
                }
                let terminator = if index + 1 == count {
                    SIRTerminator::Return
                } else {
                    SIRTerminator::Jump(BlockId(index + 1), Vec::new())
                };
                let block = BasicBlock {
                    id: BlockId(index),
                    params: Vec::new(),
                    instructions,
                    terminator,
                };
                (BlockId(index), block)
            })
            .collect();
        let unit = ExecutionUnit {
            entry_block_id: BlockId(0),
            blocks,
            register_map: registers
                .into_iter()
                .map(|register| {
                    (
                        register,
                        celox_sir::RegisterType::Bit {
                            width: 8,
                            signed: false,
                        },
                    )
                })
                .collect(),
        };
        unit.verify_result().unwrap();
        unit
    }

    fn instructions(unit: &NativeUnit) -> usize {
        unit.blocks
            .values()
            .map(|block| block.instructions.len())
            .sum()
    }

    /// Whether some chunk both writes `written` and reads `read`.
    fn together(
        chunks: &[NativeUnit],
        written: RegionedAbsoluteAddr,
        read: RegionedAbsoluteAddr,
    ) -> bool {
        chunks.iter().any(|chunk| {
            let instructions = || chunk.blocks.values().flat_map(|block| &block.instructions);
            instructions().any(|i| matches!(i, SIRInstruction::Store(a, ..) if *a == written))
                && instructions().any(|i| matches!(i, SIRInstruction::Load(_, a, ..) if *a == read))
        })
    }

    #[test]
    fn independent_units_run_as_chunks_within_the_limit() {
        // Eight units, each copying a stable object into a working one.
        let units = (0..8)
            .map(|index| {
                unit(vec![vec![
                    load(0, STABLE_REGION, index),
                    store(WORKING_REGION, 100 + index, 0),
                ]])
            })
            .collect::<Vec<_>>();
        let refs = units.iter().collect::<Vec<_>>();
        assert!(split_units(&refs, 1 << 20).is_none(), "fits");
        let chunks = split_units(&refs, 7).expect("split");
        // Three instructions per unit (two and the jump): two units a chunk.
        assert_eq!(chunks.len(), 4);
        assert_eq!(chunks.iter().map(instructions).sum::<usize>(), 16);
        for chunk in &chunks {
            chunk.verify_result().unwrap();
            assert!(
                chunk
                    .blocks
                    .values()
                    .map(|block| block.instructions.len() + 1)
                    .sum::<usize>()
                    <= 8
            );
        }
    }

    #[test]
    fn a_read_of_what_an_earlier_unit_wrote_stays_with_it() {
        // The second unit reads the working object the first writes.
        let units = [
            unit(vec![vec![
                load(0, STABLE_REGION, 1),
                store(WORKING_REGION, 5, 0),
            ]]),
            unit(vec![vec![
                load(0, WORKING_REGION, 5),
                store(WORKING_REGION, 6, 0),
            ]]),
            unit(vec![vec![
                load(0, STABLE_REGION, 2),
                store(WORKING_REGION, 7, 0),
            ]]),
            unit(vec![vec![
                load(0, STABLE_REGION, 3),
                store(WORKING_REGION, 8, 0),
            ]]),
        ];
        let refs = units.iter().collect::<Vec<_>>();
        let chunks = split_units(&refs, 3).expect("split");
        assert!(chunks.len() >= 2);
        assert!(
            together(&chunks, addr(WORKING_REGION, 5), addr(WORKING_REGION, 5)),
            "never cut between a store and its load"
        );
    }

    #[test]
    fn a_constant_live_across_a_cut_is_computed_again_after_it() {
        let units = [unit(vec![
            vec![
                SIRInstruction::Imm(RegisterId(0), celox_sir::SIRValue::new(3u8)),
                store(WORKING_REGION, 1, 0),
            ],
            vec![load(1, STABLE_REGION, 2), store(WORKING_REGION, 2, 1)],
            vec![store(WORKING_REGION, 3, 0)],
        ])];
        let refs = units.iter().collect::<Vec<_>>();
        let chunks = split_units(&refs, 4).expect("split");
        let last = chunks.last().unwrap();
        let entry = &last.blocks[&last.entry_block_id];
        assert!(
            matches!(
                entry.instructions.first(),
                Some(SIRInstruction::Imm(RegisterId(0), _))
            ),
            "{last}"
        );
    }

    #[test]
    fn a_value_the_unit_could_not_compute_again_keeps_its_uses_together() {
        // Object 9 is written, so a load of it is not computed again.
        let units = [unit(vec![
            vec![load(0, STABLE_REGION, 9), store(STABLE_REGION, 9, 0)],
            vec![load(1, STABLE_REGION, 2), store(WORKING_REGION, 2, 1)],
            vec![store(WORKING_REGION, 3, 0)],
        ])];
        let refs = units.iter().collect::<Vec<_>>();
        assert!(split_units(&refs, 4).is_none());
    }

    #[test]
    fn a_unit_that_calls_is_not_split() {
        let units = (0..4)
            .map(|index| {
                unit(vec![vec![
                    load(0, STABLE_REGION, index),
                    SIRInstruction::ExternCall {
                        dst: None,
                        func: 7,
                        args: vec![RegisterId(0)],
                    },
                ]])
            })
            .collect::<Vec<_>>();
        let refs = units.iter().collect::<Vec<_>>();
        assert!(split_units(&refs, 3).is_none());
    }
}
