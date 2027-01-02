"""Check the three entry points of the complete-event SIR merger.

The projection follows offsets and control flow. Calls renumbering the
instruction operands are checked at their boundary only.
"""

import re

from typed_rules import PathReader, blocks

SLICES = "merge_sir_eus"
REFS = "merge_sir_eu_refs"
MERGE = "merge_sir_eu_refs_with_provenance"


def from_source(_function, one, path):
    contents = path.read_text()
    functions = [one(rf"(?ms)^pub\x20fn\s+{name}<.*?^\}}", contents)
                 for name in (SLICES, REFS, MERGE)]
    source = re.sub(r"//[^\n]*", "", "".join(functions))
    expected = """
pub fn merge_sir_eus<A: Clone>(units: &[ExecutionUnit<A>]) -> (ExecutionUnit<A>, Vec<BlockId>) {
    let units = units.iter().collect::<Vec<_>>();
    merge_sir_eu_refs(&units)
}

pub fn merge_sir_eu_refs<A: Clone>(
    units: &[&ExecutionUnit<A>],
) -> (ExecutionUnit<A>, Vec<BlockId>) {
    let (merged, provenance) = merge_sir_eu_refs_with_provenance(units);
    (merged, provenance.unit_entries[1..].to_vec())
}

pub fn merge_sir_eu_refs_with_provenance<A: Clone>(
    units: &[&ExecutionUnit<A>],
) -> (ExecutionUnit<A>, SirMergeProvenance) {
    assert!(!units.is_empty(), "cannot merge an empty SIR EU list");
    if units.len() SINGLE 1 {
        return (
            (*units[0]).clone(),
            SirMergeProvenance {
                register_offsets: vec![0],
                unit_entries: vec![units[0].entry_block_id],
                block_units: units[0]
                    .blocks
                    .keys()
                    .copied()
                    .map(|block| (block, 0))
                    .collect(),
            },
        );
    }

    let mut merged_blocks = HashMap::default();
    let mut merged_regs = HashMap::default();
    let mut block_units = HashMap::default();
    let mut reg_offset = 0usize;
    let mut block_offset = 0usize;
    let mut reg_offsets = Vec::new();
    let mut block_offsets = Vec::new();

    for eu in units {
        reg_offsets.push(reg_offset);
        block_offsets.push(block_offset);
        let max_reg = eu.register_map.keys().map(|r| r.0).max().unwrap_or(0);
        reg_offset += max_reg + 1;
        let max_block = eu.blocks.keys().map(|b| b.0).EXTREME().unwrap_or(BASE);
        block_offset += max_block + GAP;
    }
    let entry_blocks: Vec<BlockId> = units
        .iter()
        .enumerate()
        .map(|(i, eu)| BlockId(eu.entry_block_id.0 + block_offsets[i]))
        .collect();

    for (eu_idx, eu) in units.iter().enumerate() {
        let ro = reg_offsets[eu_idx];
        let bo = block_offsets[eu_idx];
        let is_last = eu_idx FINAL units.len() - TAIL;
        let next_entry = if !is_last {
            Some(entry_blocks[eu_idx + SKIP])
        } else {
            None
        };
        for (&reg_id, reg_type) in &eu.register_map {
            merged_regs.insert(RegisterId(reg_id.0 + ro), reg_type.clone());
        }
        for (&block_id, block) in &eu.blocks {
            let new_block_id = BlockId(block_id.0 + bo);
            block_units.insert(new_block_id, eu_idx);
            let r = |reg: RegisterId| RegisterId(reg.0 + ro);
            let b = |bid: BlockId| BlockId(bid.0 + bo);

            let new_params: Vec<RegisterId> = block.params.iter().map(|p| r(*p)).collect();
            let new_insts: Vec<SIRInstruction<A>> = block
                .instructions
                .iter()
                .map(|inst| renumber_sir_inst(inst, ro, bo))
                .collect();

            let new_terminator = match &block.terminator {
                SIRTerminator::Return => {
                    if is_last {
                        SIRTerminator::Return
                    } else {
                        SIRTerminator::Jump(next_entry.unwrap(), vec![])
                    }
                }
                SIRTerminator::Error(code) => SIRTerminator::Error(*code),
                SIRTerminator::Jump(target, args) => {
                    let new_args: Vec<RegisterId> = args.iter().map(|a| r(*a)).collect();
                    SIRTerminator::Jump(b(*target), new_args)
                }
                SIRTerminator::Branch {
                    cond,
                    true_block,
                    false_block,
                } => SIRTerminator::Branch {
                    cond: r(*cond),
                    true_block: (
                        b(true_block.0),
                        true_block.1.iter().map(|a| r(*a)).collect(),
                    ),
                    false_block: (
                        b(false_block.0),
                        false_block.1.iter().map(|a| r(*a)).collect(),
                    ),
                },
                SIRTerminator::Switch {
                    selector,
                    cases,
                    default,
                } => SIRTerminator::Switch {
                    selector: r(*selector),
                    cases: cases
                        .iter()
                        .map(|case| SIRSwitchCase {
                            value: case.value.clone(),
                            target: b(case.target),
                        })
                        .collect(),
                    default: b(*default),
                },
            };

            merged_blocks.insert(
                new_block_id,
                BasicBlock {
                    id: new_block_id,
                    params: new_params,
                    instructions: new_insts,
                    terminator: new_terminator,
                },
            );
        }
    }

    (
        ExecutionUnit {
            entry_block_id: entry_blocks[FIRST],
            blocks: merged_blocks,
            register_map: merged_regs,
        },
        SirMergeProvenance {
            register_offsets: reg_offsets,
            unit_entries: entry_blocks,
            block_units,
        },
    )
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    for name in ("SINGLE", "FINAL"):
        pattern = pattern.replace(name, "(==|!=)")
    pattern = pattern.replace("EXTREME", "(max|min)")
    for name in ("BASE", "GAP", "TAIL", "SKIP", "FIRST"):
        pattern = pattern.replace(name, "([0-9]+)")
    return one("^" + pattern + "$", re.sub(r"\s+", "", source))


def reader(text, name):
    def normalize(line):
        for old, new in (
            ("std::collections::", ""),
            ("std::vec::", ""),
            ("std::hash::", ""),
            ("fxhash::", ""),
            ("std::slice::", ""),
            ("std::iter::", ""),
            ("std::option::", ""),
            ("transform::", ""),
            ("std::ops::", ""),
            ("std::boxed::", ""),
            ("BuildHasherDefault<FxHasher>", "H"),
            ("ExecutionUnit<A>", "EU"),
            ("BasicBlock<A>", "Block"),
            ("SIRInstruction<A>", "Inst"),
            ("BasicBlock::<A>", "Block"),
            ("ExecutionUnit::<A>", "EU"),
            ("HashMap<BlockId, Block, H>", "Blocks"),
            ("HashMap::<BlockId, Block, H>", "Blocks"),
            ("HashMap<RegisterId, RegisterType, H>", "Registers"),
            ("HashMap::<RegisterId, RegisterType, H>", "Registers"),
            ("HashMap<BlockId, usize, H>", "Owners"),
            ("HashMap::<BlockId, usize, H>", "Owners"),
        ):
            line = line.replace(old, new)
        return re.sub(r"\{closure@crates/celox-sir/src/transform\.rs:\d+:\d+: \d+:\d+\}",
                      "Closure", line)

    return PathReader({k: normalize(v) for k, v in blocks(text, name).items()})


def complete(p):
    if p.seen != p.graph.keys():
        raise ValueError("unaccounted SIR merge blocks")
    return p.bound


def from_mir(text):
    p = reader(text, SLICES)
    p.normal("$iter = core::slice::<impl [EU]>::iter(copy _1)")
    p.normal("$collected = <Iter<'_, EU> as Iterator>::collect::<Vec<&EU>>(move $iter)")
    p.call("$_a = &$collected; $refs = <Vec<&EU> as Deref>::deref(copy $_a)")
    p.call("_0 = merge_sir_eu_refs::<A>(copy $refs)")
    p.normal("drop($collected)")
    p.block("return;")
    complete(p)
    p = reader(text, REFS)
    p.normal("$live = const false; $output = merge_sir_eu_refs_with_provenance::<A>(copy _1)")
    p.call("$live = const true; $_a = move ($output.0: EU); $provenance = move ($output.1: SirMergeProvenance); "
           "$live = const false; $merged = move $_a; $_b = &($provenance.1: Vec<BlockId>); $_c = "
           "RangeFrom::<usize> { start: const 1_usize }; $slice = <Vec<BlockId> as "
           "Index<RangeFrom<usize>>>::index(move $_b, move $_c)")
    p.call("$entries = slice::<impl [BlockId]>::to_vec(copy $slice)")
    p.call("_0 = (move $merged, move $entries); drop($provenance)")
    p.block("$live = const false; return;")
    complete(p)
    p = reader(text, MERGE)
    p.normal("$ownBlocks = const false; $ownRegs = const false; $ownOwners = const false; $ownOffsets = const "
             "false; $ownBases = const false; $ownEntries = const false; $empty = core::slice::<impl "
             "[&EU]>::is_empty(copy _1)")
    p.block("switchInt(move $empty) -> [0: @checkSize, otherwise: @panic];")
    p.at("panic").normal("$args = Arguments::<'_>::from_str(const \"cannot merge an empty SIR EU list\")")
    p.block("$_a = std::rt::panic_fmt(move $args) -> unwind continue;")

    # Singleton fast path with provenance.
    p.at("checkSize").block("$_a = PtrMetadata(copy _1); $_b = %singleTest(move $_a, const 1_usize); "
                            "switchInt(move $_b) -> [0: @many, otherwise: @singleton];")
    p.at("singleton").block("$zero = const 0_usize; $_a = PtrMetadata(copy _1); $_b = Lt(copy $zero, copy $_a); "
                            "assert(move $_b, \"index out of bounds: the length is {} but the index is {}\", move "
                            "$_a, copy $zero) -> [success: @_next, unwind continue];")
    p.normal("$_a = no_retag copy (*_1)[$zero]; $cloned = <EU as Clone>::clone(copy $_a)")
    p.call("$regBox = Box::<[usize; 1]>::new_uninit()")
    p.block("$regPtr = copy ($regBox.0: BoxRaw<std::mem::MaybeUninit<[usize; 1]>>) as *const "
            "std::mem::MaybeUninit<[usize; 1]> (BoxDerefTransmute); $_a = copy $regPtr as *const () (PtrToPtr); "
            "$_b = copy $_a as usize (Transmute); $_c = Sub(const <std::mem::MaybeUninit<[usize; 1]> as "
            "std::mem::SizedTypeProperties>::ALIGN, const 1_usize); $_d = BitAnd(copy $_b, copy $_c); $_e = "
            "Eq(copy $_d, const 0_usize); assert(copy $_e, \"misaligned pointer dereference: address must be a "
            "multiple of {} but is {}\", const <std::mem::MaybeUninit<[usize; 1]> as "
            "std::mem::SizedTypeProperties>::ALIGN, copy $_b) -> [success: @_next, unwind unreachable];")
    p.block("$_a = copy $regPtr as *const () (PtrToPtr); $_b = copy $_a as usize (Transmute); $_c = Ne(const "
            "<std::mem::MaybeUninit<[usize; 1]> as std::mem::SizedTypeProperties>::SIZE, const 0_usize); $_d = "
            "Eq(copy $_b, const 0_usize); $_e = BitAnd(copy $_d, copy $_c); $_f = Not(copy $_e); assert(copy "
            "$_f, \"null pointer dereference occurred\") -> [success: @_next, unwind unreachable];")
    p.call("(((*$regPtr).1: std::mem::ManuallyDrop<[usize; 1]>).0: [usize; 1]) = [const 0_usize]; $oneReg = "
           "box_assume_init_into_vec_unsafe::<usize, 1>(copy $regBox)")
    p.call("$blockBox = Box::<[BlockId; 1]>::new_uninit()")
    p.block("$first = const 0_usize; $_a = PtrMetadata(copy _1); $_b = Lt(copy $first, copy $_a); assert(move "
            "$_b, \"index out of bounds: the length is {} but the index is {}\", move $_a, copy $first) -> "
            "[success: @_next, unwind: @_cleanup];")
    p.block("$_a = no_retag copy (*_1)[$first]; $entry = copy ((*$_a).0: BlockId); $blockPtr = copy "
            "($blockBox.0: BoxRaw<std::mem::MaybeUninit<[BlockId; 1]>>) as *const "
            "std::mem::MaybeUninit<[BlockId; 1]> (BoxDerefTransmute); $_b = copy $blockPtr as *const () "
            "(PtrToPtr); $_c = copy $_b as usize (Transmute); $_d = Sub(const <std::mem::MaybeUninit<[BlockId; "
            "1]> as std::mem::SizedTypeProperties>::ALIGN, const 1_usize); $_e = BitAnd(copy $_c, copy $_d); "
            "$_f = Eq(copy $_e, const 0_usize); assert(copy $_f, \"misaligned pointer dereference: address must "
            "be a multiple of {} but is {}\", const <std::mem::MaybeUninit<[BlockId; 1]> as "
            "std::mem::SizedTypeProperties>::ALIGN, copy $_c) -> [success: @_next, unwind unreachable];")
    p.block("$_a = copy $blockPtr as *const () (PtrToPtr); $_b = copy $_a as usize (Transmute); $_c = Ne(const "
            "<std::mem::MaybeUninit<[BlockId; 1]> as std::mem::SizedTypeProperties>::SIZE, const 0_usize); $_d "
            "= Eq(copy $_b, const 0_usize); $_e = BitAnd(copy $_d, copy $_c); $_f = Not(copy $_e); assert(copy "
            "$_f, \"null pointer dereference occurred\") -> [success: @_next, unwind unreachable];")
    p.call("(((*$blockPtr).1: std::mem::ManuallyDrop<[BlockId; 1]>).0: [BlockId; 1]) = [move $entry]; $_a = "
           "move $blockBox; $oneBlock = box_assume_init_into_vec_unsafe::<BlockId, 1>(move $_a)")
    p.block("$sourceKeys = const 0_usize; $_a = PtrMetadata(copy _1); $_b = Lt(copy $sourceKeys, copy $_a); "
            "assert(move $_b, \"index out of bounds: the length is {} but the index is {}\", move $_a, copy "
            "$sourceKeys) -> [success: @_next, unwind: @_cleanup];")
    p.call("$_a = no_retag copy (*_1)[$sourceKeys]; $_b = &((*$_a).1: Blocks); $copiedKeys = Blocks::keys(move "
           "$_b)")
    p.call("$indexed = <hash_map::Keys<'_, BlockId, Block> as Iterator>::copied::<'_, BlockId>(move $copiedKeys)")
    p.call("$owners = <Copied<hash_map::Keys<'_, BlockId, Block>> as Iterator>::map::<(BlockId, usize), "
           "Closure>(move $indexed, const ZeroSized: Closure)")
    p.call("$blocks = <Map<Copied<hash_map::Keys<'_, BlockId, Block>>, Closure> as "
           "Iterator>::collect::<Owners>(move $owners)")
    p.block("$_a = SirMergeProvenance { register_offsets: move $oneReg, unit_entries: move $oneBlock, "
            "block_units: move $blocks }; _0 = (move $cloned, move $_a); goto -> @done;")

    # Allocate one disjoint range per input.
    p.at("many").normal("$ownBlocks = const true; $regs = <Blocks as Default>::default()")
    p.call("$sources = <Registers as Default>::default()")
    p.call("$ownRegs = const true; $ro = <Owners as Default>::default()")
    p.call("$ownOwners = const true; $bo = const 0_usize; $offsets = const 0_usize; $bases = Vec::<usize>::new()")
    p.call("$ownOffsets = const true; $iter = Vec::<usize>::new()")
    p.call("$units = <&[&EU] as IntoIterator>::into_iter(copy _1)")
    p.block("$offsetUnits = move $units; goto -> @offsetsLoop;")
    p.at("offsetsLoop").call("$_a = &mut $offsetUnits; $item = <Iter<'_, &EU> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($item); switchInt(move $_a) -> [0: @makeEntries, 1: @itemBody, otherwise: "
            "@invalid];")
    p.at("invalid").block("unreachable;")
    p.at("itemBody").call("$eu = copy (($item as Some).0: &&EU); $_a = &mut $bases; $_b = copy $bo; $_c = "
                          "Vec::<usize>::push(move $_a, move $_b)")
    p.call("$_a = &mut $iter; $_b = copy $offsets; $_c = Vec::<usize>::push(move $_a, move $_b)")
    p.call("$_a = no_retag copy (*$eu); $_b = &((*$_a).2: Registers); $regKeys = Registers::keys(move $_b)")
    p.call("$regIds = <hash_map::Keys<'_, RegisterId, RegisterType> as Iterator>::map::<usize, Closure>(move "
           "$regKeys, const ZeroSized: Closure)")
    p.call("$regMax = <Map<hash_map::Keys<'_, RegisterId, RegisterType>, Closure> as Iterator>::max(move "
           "$regIds)")
    p.call("$lastReg = Option::<usize>::unwrap_or(move $regMax, const 0_usize)")
    p.block("$regSize = AddWithOverflow(copy $lastReg, const 1_usize); assert(!move ($regSize.1: bool), "
            "\"attempt to compute `{} + {}`, which would overflow\", copy $lastReg, const 1_usize) -> [success: "
            "@_next, unwind: @_cleanup];")
    p.block("$_a = move ($regSize.0: usize); $regSum = AddWithOverflow(copy $bo, copy $_a); assert(!move "
            "($regSum.1: bool), \"attempt to compute `{} + {}`, which would overflow\", copy $bo, move $_a) -> "
            "[success: @_next, unwind: @_cleanup];")
    p.call("$bo = move ($regSum.0: usize); $_a = no_retag copy (*$eu); $_b = &((*$_a).1: Blocks); $blockKeys = "
           "Blocks::keys(move $_b)")
    p.call("$blockIds = <hash_map::Keys<'_, BlockId, Block> as Iterator>::map::<usize, Closure>(move "
           "$blockKeys, const ZeroSized: Closure)")
    p.call("$blockMax = <Map<hash_map::Keys<'_, BlockId, Block>, Closure> as Iterator>::%extreme(move $blockIds)")
    p.call("$lastBlock = Option::<usize>::unwrap_or(move $blockMax, const %fallbackMax)")
    p.block("$blockSize = AddWithOverflow(copy $lastBlock, const %gap); assert(!move ($blockSize.1: bool), "
            "\"attempt to compute `{} + {}`, which would overflow\", copy $lastBlock, const %gap) -> [success: "
            "@_next, unwind: @_cleanup];")
    p.block("$_a = move ($blockSize.0: usize); $blockSum = AddWithOverflow(copy $offsets, copy $_a); "
            "assert(!move ($blockSum.1: bool), \"attempt to compute `{} + {}`, which would overflow\", copy "
            "$offsets, move $_a) -> [success: @_next, unwind: @_cleanup];")
    p.block("$offsets = move ($blockSum.0: usize); goto -> @offsetsLoop;")

    # Compute the renumbered entries, then copy each unit.
    p.at("makeEntries").call("$entryIter = core::slice::<impl [&EU]>::iter(copy _1)")
    p.call("$entryPairs = <Iter<'_, &EU> as Iterator>::enumerate(move $entryIter)")
    p.call("$_a = &$iter; $_b = Closure { block_offsets: move $_a }; $adjusted = <Enumerate<Iter<'_, &EU>> as "
           "Iterator>::map::<BlockId, Closure>(move $entryPairs, move $_b)")
    p.call("$entries = <Map<Enumerate<Iter<'_, &EU>>, Closure> as Iterator>::collect::<Vec<BlockId>>(move "
           "$adjusted)")
    p.call("$copyIter = core::slice::<impl [&EU]>::iter(copy _1)")
    p.call("$copies = <Iter<'_, &EU> as Iterator>::enumerate(move $copyIter)")
    p.call("$moveUnits = <Enumerate<Iter<'_, &EU>> as IntoIterator>::into_iter(move $copies)")
    p.block("$copyUnits = move $moveUnits; goto -> @copyLoop;")
    p.at("copyLoop").call("$_a = &mut $copyUnits; $orig = <Enumerate<Iter<'_, &EU>> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($orig); switchInt(move $_a) -> [0: @finish, 1: @copyBody, otherwise: @invalid];")
    p.at("copyBody").call("$idx = copy ((($orig as Some).0: (usize, &&EU)).0: usize); $source = copy ((($orig "
                          "as Some).0: (usize, &&EU)).1: &&EU); $_a = &$bases; $regIndex = <Vec<usize> as "
                          "Index<usize>>::index(move $_a, copy $idx)")
    p.call("$regOff = copy (*$regIndex); $_a = &$iter; $blockIndex = <Vec<usize> as Index<usize>>::index(move "
           "$_a, copy $idx)")
    p.block("$blockOff = copy (*$blockIndex); $_a = PtrMetadata(copy _1); $endIndex = SubWithOverflow(copy $_a, "
            "const %tailCount); assert(!move ($endIndex.1: bool), \"attempt to compute `{} - {}`, which would "
            "overflow\", move $_a, const %tailCount) -> [success: @_next, unwind: @_cleanup];")
    p.block("$_a = move ($endIndex.0: usize); $last = %lastTest(copy $idx, move $_a); switchInt(copy $last) -> "
            "[0: @linkNext, otherwise: @finalUnit];")
    p.at("finish").call("$_a = &$entries; $entryIndex = <Vec<BlockId> as Index<usize>>::index(move $_a, const "
                        "%firstIndex)")
    p.call("$_a = copy (*$entryIndex); $ownBlocks = const false; $_b = move $regs; $ownRegs = const false; $_c "
           "= move $sources; $_d = EU { entry_block_id: move $_a, blocks: move $_b, register_map: move $_c }; "
           "$ownOffsets = const false; $_e = move $bases; $_f = move $entries; $ownOwners = const false; $_g = "
           "move $ro; $_h = SirMergeProvenance { register_offsets: move $_e, unit_entries: move $_f, "
           "block_units: move $_g }; _0 = (move $_d, move $_h); drop($iter)")
    p.block("$ownOffsets = const false; $ownOwners = const false; $ownRegs = const false; $ownBlocks = const "
            "false; goto -> @done;")
    p.at("linkNext").block("$allEntries = &$entries; $incr = AddWithOverflow(copy $idx, const %skip); "
                           "assert(!move ($incr.1: bool), \"attempt to compute `{} + {}`, which would overflow\", "
                           "copy $idx, const %skip) -> [success: @_next, unwind: @_cleanup];")
    p.call("$_a = move ($incr.0: usize); $nextIndex = <Vec<BlockId> as Index<usize>>::index(move $allEntries, "
           "move $_a)")
    p.block("$_a = copy (*$nextIndex); $next = Option::<BlockId>::Some(move $_a); goto -> @copyRegs;")
    p.at("finalUnit").block("$next = Option::<BlockId>::None; goto -> @copyRegs;")
    p.at("copyRegs").call("$_a = no_retag copy (*$source); $_b = &((*$_a).2: Registers); $regEntries = "
                          "<&Registers as IntoIterator>::into_iter(move $_b)")
    p.block("$regPairs = move $regEntries; goto -> @regLoop;")

    # Register map.
    p.at("regLoop").call("$_a = &mut $regPairs; $regPair = <hash_map::Iter<'_, RegisterId, RegisterType> as "
                         "Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($regPair); switchInt(move $_a) -> [0: @copyBlocks, 1: @regBody, otherwise: "
            "@invalid];")
    p.at("regBody").block("$_a = no_retag copy ((($regPair as Some).0: (&RegisterId, &RegisterType)).0: "
                          "&RegisterId); $_b = copy (*$_a); $kind = copy ((($regPair as Some).0: (&RegisterId, "
                          "&RegisterType)).1: &RegisterType); $dstRegs = &mut $sources; $_c = copy ($_b.0: "
                          "usize); $bumped = AddWithOverflow(copy $_c, copy $regOff); assert(!move ($bumped.1: "
                          "bool), \"attempt to compute `{} + {}`, which would overflow\", move $_c, copy $regOff) "
                          "-> [success: @_next, unwind: @_cleanup];")
    p.call("$_a = move ($bumped.0: usize); $regId = RegisterId(move $_a); $newType = <RegisterType as "
           "Clone>::clone(copy $kind)")
    p.call("$_a = Registers::insert(move $dstRegs, move $regId, move $newType)")
    p.block("goto -> @regLoop;")
    p.at("copyBlocks").call("$_a = no_retag copy (*$source); $_b = &((*$_a).1: Blocks); $blockEntries = "
                            "<&Blocks as IntoIterator>::into_iter(move $_b)")
    p.block("$blockPairs = move $blockEntries; goto -> @blockLoop;")

    # Block contents and renamed operands.
    p.at("blockLoop").call("$_a = &mut $blockPairs; $blockPair = <hash_map::Iter<'_, BlockId, Block> as "
                           "Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($blockPair); switchInt(move $_a) -> [0: @copyLoop, 1: @blockBody, otherwise: "
            "@invalid];")
    p.at("blockBody").block("$_a = no_retag copy ((($blockPair as Some).0: (&BlockId, &Block)).0: &BlockId); "
                            "$_b = copy (*$_a); $srcBlock = copy ((($blockPair as Some).0: (&BlockId, "
                            "&Block)).1: &Block); $_c = copy ($_b.0: usize); $shifted = AddWithOverflow(copy "
                            "$_c, copy $blockOff); assert(!move ($shifted.1: bool), \"attempt to compute `{} + "
                            "{}`, which would overflow\", move $_c, copy $blockOff) -> [success: @_next, unwind: "
                            "@_cleanup];")
    p.call("$_a = move ($shifted.0: usize); $blockId = BlockId(move $_a); $_b = &mut $ro; $_c = "
           "Owners::insert(move $_b, copy $blockId, copy $idx)")
    p.call("$_a = &$regOff; $renReg = Closure { ro: move $_a }; $_b = &$blockOff; $renBlock = Closure { bo: "
           "move $_b }; $_c = &((*$srcBlock).1: Vec<RegisterId>); $rawParams = <Vec<RegisterId> as "
           "Deref>::deref(move $_c)")
    p.call("$paramIter = core::slice::<impl [RegisterId]>::iter(copy $rawParams)")
    p.call("$_a = &$renReg; $_b = Closure { r: move $_a }; $paramMap = <Iter<'_, RegisterId> as "
           "Iterator>::map::<RegisterId, Closure>(move $paramIter, move $_b)")
    p.call("$params = <Map<Iter<'_, RegisterId>, Closure> as Iterator>::collect::<Vec<RegisterId>>(move "
           "$paramMap)")
    p.call("$ownBases = const true; $_a = &((*$srcBlock).2: Vec<Inst>); $rawInsts = <Vec<Inst> as "
           "Deref>::deref(move $_a)")
    p.call("$instIter = core::slice::<impl [Inst]>::iter(copy $rawInsts)")
    p.call("$_a = &$regOff; $_b = &$blockOff; $_c = Closure { ro: move $_a, bo: move $_b }; $instMap = "
           "<Iter<'_, Inst> as Iterator>::map::<Inst, Closure>(move $instIter, move $_c)")
    p.call("$insts = <Map<Iter<'_, Inst>, Closure> as Iterator>::collect::<Vec<Inst>>(move $instMap)")
    p.block("$ownEntries = const true; $term = &((*$srcBlock).3: SIRTerminator); $_a = discriminant((*$term)); "
            "switchInt(move $_a) -> [0: @jumpCase, 1: @branchCase, 2: @switchCase, 3: @retCase, 4: @errorCase, "
            "otherwise: @invalid];")
    p.at("switchCase").call("$_a = &(((*$term) as Switch).0: RegisterId); $cases = &(((*$term) as Switch).1: "
                            "Vec<SIRSwitchCase>); $fallback = &(((*$term) as Switch).2: BlockId); $_b = "
                            "&$renReg; $_c = copy (*$_a); $_d = (move $_c,); $selector = <Closure as "
                            "Fn<(RegisterId,)>>::call(move $_b, move $_d)")
    p.call("$rawCases = <Vec<SIRSwitchCase> as Deref>::deref(copy $cases)")
    p.call("$switchIter = core::slice::<impl [SIRSwitchCase]>::iter(copy $rawCases)")
    p.call("$_a = &$renBlock; $_b = Closure { b: move $_a }; $caseMap = <Iter<'_, SIRSwitchCase> as "
           "Iterator>::map::<SIRSwitchCase, Closure>(move $switchIter, move $_b)")
    p.call("$newCases = <Map<Iter<'_, SIRSwitchCase>, Closure> as Iterator>::collect::<Vec<SIRSwitchCase>>(move "
           "$caseMap)")
    p.call("$_a = &$renBlock; $_b = copy (*$fallback); $_c = (move $_b,); $newDefault = <Closure as "
           "Fn<(BlockId,)>>::call(move $_a, move $_c)")
    p.block("$terminator = SIRTerminator::Switch { selector: move $selector, cases: move $newCases, default: "
            "move $newDefault }; goto -> @insert;")
    p.at("branchCase").call("$_a = &(((*$term) as Branch).0: RegisterId); $left = &(((*$term) as Branch).1: "
                            "(BlockId, Vec<RegisterId>)); $right = &(((*$term) as Branch).2: (BlockId, "
                            "Vec<RegisterId>)); $_b = &$renReg; $_c = copy (*$_a); $_d = (move $_c,); $pred = "
                            "<Closure as Fn<(RegisterId,)>>::call(move $_b, move $_d)")
    p.call("$_a = &$renBlock; $_b = copy ((*$left).0: BlockId); $_c = (move $_b,); $yes = <Closure as "
           "Fn<(BlockId,)>>::call(move $_a, move $_c)")
    p.call("$_a = &((*$left).1: Vec<RegisterId>); $rawYes = <Vec<RegisterId> as Deref>::deref(move $_a)")
    p.call("$yesIter = core::slice::<impl [RegisterId]>::iter(copy $rawYes)")
    p.call("$_a = &$renReg; $_b = Closure { r: move $_a }; $yesMap = <Iter<'_, RegisterId> as "
           "Iterator>::map::<RegisterId, Closure>(move $yesIter, move $_b)")
    p.call("$yesArgs = <Map<Iter<'_, RegisterId>, Closure> as Iterator>::collect::<Vec<RegisterId>>(move "
           "$yesMap)")
    p.call("$taken = (move $yes, move $yesArgs); $_a = &$renBlock; $_b = copy ((*$right).0: BlockId); $_c = "
           "(move $_b,); $no = <Closure as Fn<(BlockId,)>>::call(move $_a, move $_c)")
    p.call("$_a = &((*$right).1: Vec<RegisterId>); $rawNo = <Vec<RegisterId> as Deref>::deref(move $_a)")
    p.call("$noIter = core::slice::<impl [RegisterId]>::iter(copy $rawNo)")
    p.call("$_a = &$renReg; $_b = Closure { r: move $_a }; $noMap = <Iter<'_, RegisterId> as "
           "Iterator>::map::<RegisterId, Closure>(move $noIter, move $_b)")
    p.call("$noArgs = <Map<Iter<'_, RegisterId>, Closure> as Iterator>::collect::<Vec<RegisterId>>(move $noMap)")
    p.block("$_a = (move $no, move $noArgs); $terminator = SIRTerminator::Branch { cond: move $pred, "
            "true_block: move $taken, false_block: move $_a }; goto -> @insert;")
    p.at("jumpCase").call("$target = &(((*$term) as Jump).0: BlockId); $_a = &(((*$term) as Jump).1: "
                          "Vec<RegisterId>); $rawArgs = <Vec<RegisterId> as Deref>::deref(copy $_a)")
    p.call("$argIter = core::slice::<impl [RegisterId]>::iter(copy $rawArgs)")
    p.call("$_a = &$renReg; $_b = Closure { r: move $_a }; $argMap = <Iter<'_, RegisterId> as "
           "Iterator>::map::<RegisterId, Closure>(move $argIter, move $_b)")
    p.call("$jumpArgs = <Map<Iter<'_, RegisterId>, Closure> as Iterator>::collect::<Vec<RegisterId>>(move "
           "$argMap)")
    p.call("$_a = &$renBlock; $_b = copy (*$target); $_c = (move $_b,); $jumpTarget = <Closure as "
           "Fn<(BlockId,)>>::call(move $_a, move $_c)")
    p.block("$_a = move $jumpArgs; $terminator = SIRTerminator::Jump(move $jumpTarget, move $_a); goto -> "
            "@insert;")
    p.at("errorCase").block("$_a = &(((*$term) as Error).0: i64); $_b = copy (*$_a); $terminator = "
                            "SIRTerminator::Error(move $_b); goto -> @insert;")

    # Only a non-final return becomes an edge to the next entry.
    p.at("retCase").block("switchInt(copy $last) -> [0: @makeJump, otherwise: @keepReturn];")
    p.at("keepReturn").block("$terminator = SIRTerminator::Return; goto -> @insert;")
    p.at("makeJump").call("$_a = copy $next; $link = Option::<BlockId>::unwrap(move $_a)")
    p.call("$none = Vec::<RegisterId>::new()")
    p.block("$terminator = SIRTerminator::Jump(move $link, move $none); goto -> @insert;")

    # Insert the complete block.
    p.at("insert").call("$_a = &mut $regs; $ownBases = const false; $_b = move $params; $ownEntries = const "
                        "false; $_c = move $insts; $_d = move $terminator; $_e = Block { id: copy $blockId, "
                        "params: move $_b, instructions: move $_c, terminator: move $_d }; $oldBlock = "
                        "Blocks::insert(move $_a, copy $blockId, move $_e)")
    p.call("drop($oldBlock)")
    p.block("$ownEntries = const false; $ownBases = const false; goto -> @blockLoop;")
    p.at("done").block("return;")
    bindings = complete(p)
    # Check all twelve mapping closures independently.
    def closure(index):
        return reader(text, MERGE + f"::{{closure#{index}}}")

    p = closure(0)
    p.block("_0 = (copy _2, const 0_usize); return;")
    complete(p)
    for index in (1, 2):
        p = closure(index)
        p.block("_0 = copy ((*_2).0: usize); return;")
        complete(p)
    p = closure(3)
    p.normal("$_a = copy (_2.0: usize); $_b = copy (_2.1: &&EU); $_c = no_retag copy (*$_b); $entry = copy "
             "(((*$_c).0: BlockId).0: usize); $_d = no_retag copy ((*_1).0: &Vec<usize>); $slot = <Vec<usize> "
             "as Index<usize>>::index(copy $_d, copy $_a)")
    p.block("$_a = copy (*$slot); $sum = AddWithOverflow(copy $entry, copy $_a); assert(!move ($sum.1: bool), "
            "\"attempt to compute `{} + {}`, which would overflow\", move $entry, move $_a) -> [success: @_next, "
            "unwind continue];")
    p.block("$_a = move ($sum.0: usize); _0 = BlockId(move $_a); return;")
    complete(p)
    p = closure(4)
    p.block("$_a = copy (_2.0: usize); $_b = no_retag copy ((*_1).0: &usize); $_c = copy (*$_b); $sum = "
            "AddWithOverflow(copy $_a, copy $_c); assert(!move ($sum.1: bool), \"attempt to compute `{} + {}`, "
            "which would overflow\", move $_a, move $_c) -> [success: @_next, unwind continue];")
    p.block("$_a = move ($sum.0: usize); _0 = RegisterId(move $_a); return;")
    complete(p)
    p = closure(5)
    p.block("$_a = copy (_2.0: usize); $_b = no_retag copy ((*_1).0: &usize); $_c = copy (*$_b); $sum = "
            "AddWithOverflow(copy $_a, copy $_c); assert(!move ($sum.1: bool), \"attempt to compute `{} + {}`, "
            "which would overflow\", move $_a, move $_c) -> [success: @_next, unwind continue];")
    p.block("$_a = move ($sum.0: usize); _0 = BlockId(move $_a); return;")
    complete(p)
    for index in (6, 8, 9, 10):
        p = closure(index)
        p.normal("$_a = no_retag copy ((*_1).0: &Closure); $_b = copy (*_2); $_c = (move $_b,); _0 = <Closure as "
                 "Fn<(RegisterId,)>>::call(copy $_a, move $_c)")
        p.block("return;")
        complete(p)
    p = closure(7)
    p.normal("$_a = no_retag copy ((*_1).0: &usize); $_b = copy (*$_a); $_c = no_retag copy ((*_1).1: &usize); "
             "$_d = copy (*$_c); _0 = renumber_sir_inst::<A>(copy _2, move $_b, move $_d)")
    p.block("return;")
    complete(p)
    p = closure(11)
    p.normal("$_a = &((*_2).0: num_bigint::BigUint); $literal = <num_bigint::BigUint as Clone>::clone(move $_a)")
    p.call("$_a = no_retag copy ((*_1).0: &Closure); $_b = copy ((*_2).1: BlockId); $_c = (move $_b,); $target "
           "= <Closure as Fn<(BlockId,)>>::call(copy $_a, move $_c)")
    p.block("_0 = SIRSwitchCase { value: move $literal, target: move $target }; return;")
    complete(p)

    def value(name):
        return re.fullmatch(r"([0-9]+)_usize", bindings[name])[1]

    compare = {"Eq": "==", "Ne": "!="}
    return (compare[bindings["singleTest"]], bindings["extreme"], value("fallbackMax"),
            value("gap"), compare[bindings["lastTest"]], value("tailCount"),
            value("skip"), value("firstIndex"))


def emit(rules):
    single, extreme, base, gap, last, tail, skip, first = rules
    return f"""
namespace Optimizer.Projected.Merge

def singleton (n : Nat) := n {single} 1
def highest (xs : List Nat) := xs.{extreme}?.getD {base}
def bound (xs : List Nat) := highest xs + {gap}
def finalUnit (i n : Nat) := i {last} (n - {tail})
def following (i : Nat) := i + {skip}
def first : Nat := {first}

theorem merge_singleton (n : Nat) : singleton n = (n == 1) := by rfl
theorem merge_highest (xs : List Nat) : highest xs = xs.max?.getD 0 := by rfl
theorem merge_bound (xs : List Nat) : bound xs = highest xs + 1 := by rfl
theorem merge_final (i n : Nat) : finalUnit i n = (i == (n - 1)) := by rfl
theorem merge_following (i : Nat) : following i = i + 1 := by rfl
theorem merge_first : first = 0 := by rfl
#print axioms merge_singleton
#print axioms merge_highest
#print axioms merge_bound
#print axioms merge_final
#print axioms merge_following
#print axioms merge_first
end Optimizer.Projected.Merge
"""
