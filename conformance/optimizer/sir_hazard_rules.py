"""Read the complete-event pending-store worklist and its propagation closure."""

import re

from typed_rules import PathReader, blocks

RUN = "direct_stable_store_hazards"
PROPAGATE = RUN + "::{closure#1}"


def from_source(_function, one, path):
    body = one(r"(?ms)^pub\(crate\)\s+fn\s+direct_stable_store_hazards\(.*?^\}", path.read_text())
    expected = """
pub(crate) fn direct_stable_store_hazards(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
) -> DirectStableStoreHazards {
    use std::collections::VecDeque;
    let mut hazards = DirectStableStoreHazards::default();
    let segments = PendingSegments::build(eu);
    if segments.count == 0 {
        return hazards;
    }
    hazards.exclusive_reads = exclusive_working_reads(eu);
    let word_count = segments.count.div_ceil(SPAN);
    let mut in_written: HashMap<BlockId, Vec<u64>> = HashMap::default();
    let mut worklist = VecDeque::new();
    in_written.insert(eu.entry_block_id, vec![BASE; word_count]);
    worklist.push_back(eu.entry_block_id);
    while let Some(bid) = worklist.pop_front() {
        let Some(block) = eu.blocks.get(&bid) else {
            continue;
        };
        let mut written = in_written
            .get(&bid)
            .cloned()
            .unwrap_or_else(|| vec![0; word_count]);
        for inst in &block.instructions {
            if inst.may_fail() {
                segments.record_pending(&mut hazards, &written);
            }
            match inst {
                SIRInstruction::Store(addr, _, 0, _, _, _)
                    if addr.region == STABLE_REGION && !inst.state_reads().is_none() =>
                {
                    segments.record_observation(
                        &mut hazards,
                        &written,
                        addr.absolute_addr(),
                        0,
                        usize::MAX,
                    );
                }
                SIRInstruction::Load(_, addr, offset, bits) if addr.region == STABLE_REGION => {
                    let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                    segments.record_observation(
                        &mut hazards,
                        &written,
                        addr.absolute_addr(),
                        start,
                        end,
                    );
                }
                SIRInstruction::Commit(src, _, offset, bits, _) if src.region == STABLE_REGION => {
                    let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                    segments.record_observation(
                        &mut hazards,
                        &written,
                        src.absolute_addr(),
                        start,
                        end,
                    );
                }
                _ => {}
            }
            match inst {
                SIRInstruction::Store(addr, offset, bits, _, _, _)
                    if addr.region == WORKING_REGION || addr.region == SPARSE_WORKING_REGION =>
                {
                    let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                    if let Some(range) = segments.segment_range(addr.absolute_addr(), start, end) {
                        update_segments(&mut written, range, SET);
                    }
                }
                SIRInstruction::Store(addr, offset, bits, _, _, _)
                    if addr.region == STABLE_REGION =>
                {
                    let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                    segments.record_observation(
                        &mut hazards,
                        &written,
                        addr.absolute_addr(),
                        start,
                        end,
                    );
                }
                SIRInstruction::Commit(src, dst, offset, bits, _)
                    if dst.region == STABLE_REGION
                        && (src.region == WORKING_REGION
                            || src.region == SPARSE_WORKING_REGION)
                        && src.absolute_addr() == dst.absolute_addr() =>
                {
                    let addr = src.absolute_addr();
                    if src.region == SPARSE_WORKING_REGION && matches!(offset, SIROffset::Static(0))
                    {
                        if let Some((base, endpoints)) = segments.by_addr.get(&addr) {
                            update_segments(
                                &mut written,
                                *base..(*base + endpoints.len() - 1),
                                FLUSH,
                            );
                        }
                    } else {
                        let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                        if let Some(range) = segments.segment_range(addr, start, end) {
                            update_segments(&mut written, range, CLEAR);
                        }
                    }
                }
                SIRInstruction::Commit(_, dst, offset, bits, _) if dst.region == STABLE_REGION => {
                    let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                    segments.record_observation(
                        &mut hazards,
                        &written,
                        dst.absolute_addr(),
                        start,
                        end,
                    );
                }
                _ if inst.has_opaque_state_access() => {
                    match (inst.state_reads(), inst.state_writes()) {
                        (StateAccess::Objects(reads), StateAccess::Objects(writes)) => {
                            for object in reads.iter().chain(writes) {
                                if object.region == STABLE_REGION {
                                    segments.record_observation(
                                        &mut hazards,
                                        &written,
                                        object.absolute_addr(),
                                        0,
                                        usize::MAX,
                                    );
                                }
                            }
                            for object in writes {
                                if matches!(object.region, WORKING_REGION | SPARSE_WORKING_REGION) {
                                    update_object_segments(
                                        &segments,
                                        &mut written,
                                        object.absolute_addr(),
                                        CALL,
                                    );
                                }
                            }
                        }
                        _ => {
                            segments.record_pending(&mut hazards, &written);
                            written.fill(u64::UNKNOWN);
                        }
                    }
                }
                _ => {}
            }
        }
        let mut propagate = |succ: BlockId| {
            let is_new = MISSING in_written.contains_key(&succ);
            let entry = in_written
                .entry(succ)
                .or_insert_with(|| vec![0; word_count]);
            let mut changed = is_new;
            for (destination, source) in entry.iter_mut().zip(&written) {
                let merged = *destination UNION *source;
                changed COMBINE= merged COMPARE *destination;
                *destination = merged;
            }
            if changed {
                worklist.push_back(succ);
            }
        };
        match &block.terminator {
            SIRTerminator::Jump(dst, _) => propagate(*dst),
            SIRTerminator::Branch {
                true_block,
                false_block,
                ..
            } => {
                propagate(true_block.0);
                propagate(false_block.0);
            }
            SIRTerminator::Switch { cases, default, .. } => {
                for case in cases {
                    propagate(case.target);
                }
                propagate(*default);
            }
            SIRTerminator::Return | SIRTerminator::Error(_) => {
                segments.record_pending(&mut hazards, &written);
            }
        }
    }
    hazards
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    for name in ("SPAN", "BASE"):
        pattern = pattern.replace(name, r"(\d+)")
    for name in ("SET", "FLUSH", "CLEAR", "CALL"):
        pattern = pattern.replace(name, "(true|false)")
    pattern = pattern.replace("UNKNOWN", "(MAX|MIN)")
    pattern = pattern.replace("MISSING", "(!?)")
    pattern = pattern.replace("UNION", "([|&^])").replace("COMBINE", "([|&^])")
    pattern = pattern.replace("COMPARE", "([!=]=)")
    return one("^" + pattern + "$", re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", body)))


def reader(text, name):
    def normalize(line):
        for old, new in (
            ("celox_design::", ""),
            ("celox_sir::", ""),
            ("std::collections::", ""),
            ("std::vec::", ""),
            ("std::hash::", ""),
            ("fxhash::", ""),
            ("RegionedAbsoluteAddrBase<StateObjectId>", "Addr"),
            ("AbsoluteAddrBase<StateObjectId>", "Abs"),
            ("BuildHasherDefault<FxHasher>", "H"),
            ("ExecutionUnit<Addr>", "EU"),
            ("BasicBlock<Addr>", "Block"),
            ("SIRInstruction<Addr>", "Inst"),
            ("{closure@UpdateEntry::groups_mut<Abs, Addr>::{closure#0}}", "Filter"),
            ("std::slice::", ""),
            ("std::iter::", ""),
            ("RegionedAbsoluteAddrBase::<StateObjectId>", "Addr"),
            ("hash_map::Values<'_, BlockId, Block>", "Blocks"),
            ("hash_map::ValuesMut<'_, BlockId, Block>", "WriteBlocks"),
            ("HashMap<Abs, usize, H>", "Reads"),
            ("HashMap<usize, usize, H>", "Moves"),
            ("Iter<'_, EU>", "Units"),
            ("IterMut<'_, EU>", "WriteUnits"),
            ("HashSet<Abs, H>", "Objects"),
            ("HashMap<BlockId, Vec<u64>, H>", "Incoming"),
            ("HashMap::<BlockId, Vec<u64>, H>", "Incoming"),
            ("VecDeque<BlockId>", "Queue"),
            ("VecDeque::<BlockId>", "Queue"),
            ("Vec<u64>", "Words"),
            ("Vec::<u64>", "Words"),
            ("std::ops::", ""),
            ("std::option::", ""),
            ("std::cmp::", ""),
            ("hash_map::Entry::<'_, BlockId, Words>", "Destination"),
        ):
            line = line.replace(old, new)
        return re.sub(r"\{closure@crates/celox-sir-opt/src/optimizer/passes/memory/commit_ops\.rs:\d+:\d+: \d+:\d+\}",
                      "Closure", line)

    return PathReader({k: normalize(v) for k, v in blocks(text, name).items()})


def complete(p):
    if p.seen != p.graph.keys():
        raise ValueError("unaccounted hazard blocks")
    return p.bound


def check_zeros(text, name):
    p = reader(text, name)
    p.normal("$_a = no_retag copy (_1.0: &usize); $_b = copy (*$_a); _0 = from_elem_global::<u64>(const 0_u64, "
             "move $_b)")
    p.block("return;")
    complete(p)


def propagation(text):
    p = reader(text, PROPAGATE)
    p.normal("$_a = no_retag copy ((*_1).0: &mut Incoming); $_b = &(*$_a); $_c = &_2; $known = "
             "Incoming::contains_key::<BlockId>(move $_b, copy $_c)")
    unseen = "!" if "Not(" in p.graph[p.label] else ""
    source = "Not(move $known)" if unseen else "move $known"
    p.normal("$missing = " + source + "; $_a = no_retag copy ((*_1).0: &mut Incoming); $destination = "
             "Incoming::entry(copy $_a, copy _2)")
    p.normal("$_a = no_retag copy ((*_1).1: &usize); $_b = Closure { word_count: copy $_a }; $entry = "
             "Destination::or_insert_with::<Closure>(move $destination, move $_b)")
    p.normal("$changed = copy $missing; $slice = <Words as DerefMut>::deref_mut(copy $entry)")
    p.normal("$iter = core::slice::<impl [u64]>::iter_mut(copy $slice)")
    p.normal("$_a = no_retag copy ((*_1).2: &Words); $zip = <IterMut<'_, u64> as Iterator>::zip::<&Words>(move "
             "$iter, copy $_a)")
    p.normal("$pairs = <Zip<IterMut<'_, u64>, Iter<'_, u64>> as IntoIterator>::into_iter(move $zip)")
    p.block("$cursor = move $pairs; goto -> @word;")
    p.at("word").normal("$_a = &mut $cursor; $item = <Zip<IterMut<'_, u64>, Iter<'_, u64>> as "
                        "Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($item); switchInt(move $_a) -> [0: @branch, 1: @update, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("update").block("$_a = move ((($item as Some).0: (&mut u64, &u64)).0: &mut u64); $_b = copy ((($item "
                         "as Some).0: (&mut u64, &u64)).1: &u64); $_c = copy (*$_a); $_d = copy (*$_b); $_e = "
                         "%unionOp(move $_c, move $_d); $_f = copy (*$_a); $_g = %changeOp(copy $_e, move $_f); "
                         "$changed = %combineOp(copy $changed, move $_g); (*$_a) = copy $_e; goto -> @word;")
    p.at("branch").block("$_a = copy $changed; switchInt(move $_a) -> [0: @skip, otherwise: @enqueue];")
    p.at("enqueue").normal("$_a = no_retag copy ((*_1).3: &mut Queue); $_b = Queue::push_back(copy $_a, copy _2)")
    p.block("_0 = const (); goto -> @done;")
    p.at("skip").block("_0 = const (); goto -> @done;")
    p.at("done").block("return;")
    data = complete(p)
    op = {"BitOr": "|", "BitAnd": "&", "BitXor": "^"}
    return unseen, op[data["unionOp"]], op[data["combineOp"]], {"Eq": "==", "Ne": "!="}[data["changeOp"]]


def from_mir(text):
    check_zeros(text, RUN + "::{closure#0}")
    check_zeros(text, PROPAGATE + "::{closure#0}")
    p = reader(text, RUN)

    # Build the segment table and start at the event entry.
    p.normal("$dropFirst = const false; $dropSecond = const false; $dropFirst = const true; $dropSecond = const "
             "true; $hazards = <DirectStableStoreHazards as Default>::default()")
    p.call("$segments = PendingSegments::build(copy _1)")
    p.block("$_a = copy ($segments.1: usize); $_b = Eq(move $_a, const 0_usize); switchInt(move $_b) -> [0: "
            "@init, otherwise: @trivial];")
    p.at("trivial").call("$dropFirst = const false; $dropSecond = const false; _0 = move $hazards; "
                         "drop($segments)")
    p.block("$dropFirst = const false; $dropSecond = const false; goto -> @done;")
    p.at("init").call("$exclusive = exclusive_working_reads(copy _1)")
    p.call("drop(($hazards.1: HashSet<(Abs, usize, usize), H>))")
    p.call("$dropSecond = const true; ($hazards.1: HashSet<(Abs, usize, usize), H>) = move $exclusive; $_a = "
           "copy ($segments.1: usize); $wordCount = core::num::<impl usize>::div_ceil(move $_a, const %span)")
    p.call("$incoming = <Incoming as Default>::default()")
    p.call("$queue = Queue::new()")
    p.call("$mapMut = &mut $incoming; $entry = copy ((*_1).0: BlockId); $zeros = from_elem_global::<u64>(const "
           "%entryValue, copy $wordCount)")
    p.call("$previous = Incoming::insert(move $mapMut, move $entry, move $zeros)")
    p.call("drop($previous)")
    p.call("$_a = &mut $queue; $_b = copy ((*_1).0: BlockId); $_c = Queue::push_back(move $_a, move $_b)")
    p.block("goto -> @pop;")

    # Scan each queued block with its current incoming word vector.
    p.at("pop").call("$_a = &mut $queue; $current = Queue::pop_front(move $_a)")
    p.block("$_a = discriminant($current); switchInt(move $_a) -> [1: @foundBlock, 0: @finishLoop, otherwise: "
            "@impossible];")
    p.at("foundBlock").call("$bid = copy (($current as Some).0: BlockId); $_a = &((*_1).1: HashMap<BlockId, "
                            "Block, H>); $_b = &$bid; $found = HashMap::<BlockId, Block, "
                            "H>::get::<BlockId>(move $_a, copy $_b)")
    p.block("$_a = discriminant($found); switchInt(move $_a) -> [1: @scanBlock, 0: @pop, otherwise: "
            "@impossible];")
    p.at("scanBlock").call("$block = copy (($found as Some).0: &Block); $_a = &$incoming; $_b = &$bid; $value = "
                           "Incoming::get::<BlockId>(move $_a, copy $_b)")
    p.call("$cloned = Option::<&Words>::cloned(move $value)")
    p.call("$_a = &$wordCount; $_b = Closure { word_count: move $_a }; $written = "
           "Option::<Words>::unwrap_or_else::<Closure>(move $cloned, move $_b)")
    p.call("$_a = &((*$block).2: Vec<Inst>); $instructions = <&Vec<Inst> as IntoIterator>::into_iter(move $_a)")
    p.block("$iter = move $instructions; goto -> @nextInst;")
    p.at("nextInst").call("$_a = &mut $iter; $maybeInst = <Iter<'_, Inst> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($maybeInst); switchInt(move $_a) -> [0: @terminator, 1: @classify, otherwise: "
            "@impossible];")
    p.at("impossible").block("unreachable;")
    p.at("classify").call("$inst = copy (($maybeInst as Some).0: &Inst); $mayFail = effects::<impl "
                          "Inst>::may_fail(copy $inst)")
    p.block("switchInt(move $mayFail) -> [0: @read, otherwise: @_next];")
    p.call("$faultTable = &$segments; $faultOut = &mut $hazards; $_a = &$written; $faultWords = <Words as "
           "Deref>::deref(copy $_a)")
    p.call("$_a = PendingSegments::record_pending(move $faultTable, copy $faultOut, copy $faultWords)")
    p.block("goto -> @read;")
    p.at("terminator").block("$_a = &mut $incoming; $_b = &$wordCount; $_c = &$written; $_d = &mut $queue; "
                             "$propagate = Closure { in_written: move $_a, word_count: move $_b, written: move "
                             "$_c, worklist: move $_d }; $term = &((*$block).3: SIRTerminator); $_e = "
                             "discriminant((*$term)); switchInt(move $_e) -> [0: @jump, 1: @branch, 2: @switch, "
                             "3: @finish, 4: @finish, otherwise: @impossible];")

    # Observe old stable values before processing writes.
    p.at("read").block("$_a = discriminant((*$inst)); switchInt(move $_a) -> [3: @load, 4: @trigger, 5: "
                       "@commit, otherwise: @write];")
    p.at("trigger").block("switchInt(copy (((*$inst) as Store).2: usize)) -> [0: @_next, otherwise: @write];")
    p.block("$triggerAddr = &(((*$inst) as Store).0: Addr); $_a = &$triggerAddr; $_b = no_retag copy (*$_a); "
            "$_c = copy ((*$_b).0: u32); $_d = Eq(move $_c, const STABLE_REGION); switchInt(move $_d) -> [0: "
            "@write, otherwise: @_next];")
    p.call("$reads = effects::<impl Inst>::state_reads(copy $inst)")
    p.call("$_a = &$reads; $absent = StateAccess::<'_, Addr>::is_none(move $_a)")
    p.block("switchInt(move $absent) -> [0: @_next, otherwise: @write];")
    p.call("$triggerTable = &$segments; $triggerOut = &mut $hazards; $_a = &$written; $triggerWords = <Words as "
           "Deref>::deref(copy $_a)")
    p.call("$triggerAbs = Addr::absolute_addr(copy $triggerAddr)")
    p.call("$_a = PendingSegments::record_observation(move $triggerTable, copy $triggerOut, copy $triggerWords, "
           "move $triggerAbs, const 0_usize, const core::num::<impl usize>::MAX)")
    p.block("goto -> @write;")
    p.at("commit").block("$commitSrc = &(((*$inst) as Commit).0: Addr); $_a = &$commitSrc; $commitOffset = "
                         "&(((*$inst) as Commit).2: SIROffset); $_b = &$commitOffset; $commitBits = &(((*$inst) "
                         "as Commit).3: usize); $_c = &$commitBits; $_d = no_retag copy (*$_a); $_e = copy "
                         "((*$_d).0: u32); $_f = Eq(move $_e, const STABLE_REGION); switchInt(move $_f) -> [0: "
                         "@write, otherwise: @_next];")
    p.call("$_a = &((*_1).2: HashMap<RegisterId, RegisterType, H>); $_b = copy (*$commitBits); $commitInterval "
           "= instruction_range(copy $_a, copy $commitOffset, move $_b)")
    p.call("$commitLo = copy ($commitInterval.0: usize); $commitHi = copy ($commitInterval.1: usize); "
           "$commitTable = &$segments; $commitOut = &mut $hazards; $_a = &$written; $commitWords = <Words as "
           "Deref>::deref(copy $_a)")
    p.call("$commitAbs = Addr::absolute_addr(copy $commitSrc)")
    p.call("$_a = PendingSegments::record_observation(move $commitTable, copy $commitOut, copy $commitWords, "
           "move $commitAbs, copy $commitLo, copy $commitHi)")
    p.block("goto -> @write;")
    p.at("load").block("$loadSrc = &(((*$inst) as Load).1: Addr); $_a = &$loadSrc; $loadOffset = &(((*$inst) as "
                       "Load).2: SIROffset); $_b = &$loadOffset; $loadBits = &(((*$inst) as Load).3: usize); "
                       "$_c = &$loadBits; $_d = no_retag copy (*$_a); $_e = copy ((*$_d).0: u32); $_f = Eq(move "
                       "$_e, const STABLE_REGION); switchInt(move $_f) -> [0: @write, otherwise: @_next];")
    p.call("$_a = &((*_1).2: HashMap<RegisterId, RegisterType, H>); $_b = copy (*$loadBits); $loadInterval = "
           "instruction_range(copy $_a, copy $loadOffset, move $_b)")
    p.call("$loadLo = copy ($loadInterval.0: usize); $loadHi = copy ($loadInterval.1: usize); $loadTable = "
           "&$segments; $loadOut = &mut $hazards; $_a = &$written; $loadWords = <Words as Deref>::deref(copy "
           "$_a)")
    p.call("$loadAbs = Addr::absolute_addr(copy $loadSrc)")
    p.call("$_a = PendingSegments::record_observation(move $loadTable, copy $loadOut, copy $loadWords, move "
           "$loadAbs, copy $loadLo, copy $loadHi)")
    p.block("goto -> @write;")

    # Generate pending writes and discharge publications.
    p.at("write").block("$_a = discriminant((*$inst)); switchInt(move $_a) -> [4: @store, 5: @publish, "
                        "otherwise: @opaqueAccess];")
    p.at("opaqueAccess").call("$opaque = effects::<impl Inst>::has_opaque_state_access(copy $inst)")
    p.block("switchInt(move $opaque) -> [0: @doneInst, otherwise: @_next];")
    p.call("$readsAll = effects::<impl Inst>::state_reads(copy $inst)")
    p.call("$writesAll = effects::<impl Inst>::state_writes(copy $inst)")
    p.block("$accessPair = (move $readsAll, move $writesAll); $_a = discriminant(($accessPair.0: "
            "StateAccess<'_, Addr>)); switchInt(move $_a) -> [2: @_next, otherwise: @unknown];")
    p.block("$_a = discriminant(($accessPair.1: StateAccess<'_, Addr>)); switchInt(move $_a) -> [2: @_next, "
            "otherwise: @unknown];")
    p.call("$_a = copy ((($accessPair.0: StateAccess<'_, Addr>) as Objects).0: &[Addr]); $writes = copy "
           "((($accessPair.1: StateAccess<'_, Addr>) as Objects).0: &[Addr]); $objects = core::slice::<impl "
           "[Addr]>::iter(copy $_a)")
    p.call("$chain = <Iter<'_, Addr> as Iterator>::chain::<&[Addr]>(move $objects, copy $writes)")
    p.call("$both = <Chain<Iter<'_, Addr>, Iter<'_, Addr>> as IntoIterator>::into_iter(move $chain)")
    p.block("$visit = move $both; goto -> @objectsPath;")
    p.at("publish").block("$src = &(((*$inst) as Commit).0: Addr); $srcRef = &$src; $_a = &(((*$inst) as "
                          "Commit).1: Addr); $dstRef = &$_a; $offset = &(((*$inst) as Commit).2: SIROffset); "
                          "$_b = &$offset; $bits = &(((*$inst) as Commit).3: usize); $_c = &$bits; $_d = "
                          "no_retag copy (*$dstRef); $_e = copy ((*$_d).0: u32); $_f = Eq(move $_e, const "
                          "STABLE_REGION); switchInt(move $_f) -> [0: @otherCommit, otherwise: @_next];")
    p.block("$_a = no_retag copy (*$srcRef); $_b = copy ((*$_a).0: u32); $_c = Eq(move $_b, const "
            "WORKING_REGION); switchInt(move $_c) -> [0: @_next, otherwise: @destinationTest];")
    p.block("$_a = no_retag copy (*$srcRef); $_b = copy ((*$_a).0: u32); $_c = Eq(move $_b, const "
            "SPARSE_WORKING_REGION); switchInt(move $_c) -> [0: @otherCommit, otherwise: @destinationTest];")
    p.at("store").block("$pendingAddr = &(((*$inst) as Store).0: Addr); $pendingRef = &$pendingAddr; "
                        "$pendingOffset = &(((*$inst) as Store).1: SIROffset); $_a = &$pendingOffset; "
                        "$pendingBits = &(((*$inst) as Store).2: usize); $_b = &$pendingBits; $_c = no_retag "
                        "copy (*$pendingRef); $_d = copy ((*$_c).0: u32); $_e = Eq(move $_d, const "
                        "WORKING_REGION); switchInt(move $_e) -> [0: @_next, otherwise: @mark];")
    p.block("$_a = no_retag copy (*$pendingRef); $_b = copy ((*$_a).0: u32); $_c = Eq(move $_b, const "
            "SPARSE_WORKING_REGION); switchInt(move $_c) -> [0: @_next, otherwise: @mark];")
    p.block("$stableAddr = &(((*$inst) as Store).0: Addr); $_a = &$stableAddr; $stableOffset = &(((*$inst) as "
            "Store).1: SIROffset); $_b = &$stableOffset; $stableBits = &(((*$inst) as Store).2: usize); $_c = "
            "&$stableBits; $_d = no_retag copy (*$_a); $_e = copy ((*$_d).0: u32); $_f = Eq(move $_e, const "
            "STABLE_REGION); switchInt(move $_f) -> [0: @opaqueAccess, otherwise: @_next];")
    p.call("$_a = &((*_1).2: HashMap<RegisterId, RegisterType, H>); $_b = copy (*$stableBits); $stableInterval "
           "= instruction_range(copy $_a, copy $stableOffset, move $_b)")
    p.call("$stableLo = copy ($stableInterval.0: usize); $stableHi = copy ($stableInterval.1: usize); "
           "$stableTable = &$segments; $stableOut = &mut $hazards; $_a = &$written; $stableWords = <Words as "
           "Deref>::deref(copy $_a)")
    p.call("$stableAbs = Addr::absolute_addr(copy $stableAddr)")
    p.call("$_a = PendingSegments::record_observation(move $stableTable, copy $stableOut, copy $stableWords, "
           "move $stableAbs, copy $stableLo, copy $stableHi)")
    p.block("goto -> @doneInst;")
    p.at("mark").call("$_a = &((*_1).2: HashMap<RegisterId, RegisterType, H>); $_b = copy (*$pendingBits); "
                      "$pendingInterval = instruction_range(copy $_a, copy $pendingOffset, move $_b)")
    p.call("$pendingLo = copy ($pendingInterval.0: usize); $pendingHi = copy ($pendingInterval.1: usize); "
           "$pendingTable = &$segments; $pendingAbs = Addr::absolute_addr(copy $pendingAddr)")
    p.call("$segmentRange = PendingSegments::segment_range(move $pendingTable, move $pendingAbs, copy "
           "$pendingLo, copy $pendingHi)")
    p.block("$_a = discriminant($segmentRange); switchInt(move $_a) -> [1: @setBit, 0: @doneInst, otherwise: "
            "@impossible];")
    p.at("setBit").call("$setRange = move (($segmentRange as Some).0: Range<usize>); $_a = &mut $written; "
                        "$setWords = <Words as DerefMut>::deref_mut(copy $_a)")
    p.call("$_a = update_segments(copy $setWords, copy $setRange, const %writeFlag)")
    p.block("goto -> @doneInst;")
    p.at("destinationTest").call("$_a = no_retag copy (*$srcRef); $sourceObj = Addr::absolute_addr(copy $_a)")
    p.call("$sourceRef = &$sourceObj; $_a = no_retag copy (*$dstRef); $destObj = Addr::absolute_addr(copy $_a)")
    p.call("$_a = &$destObj; $same = <Abs as PartialEq>::eq(move $sourceRef, move $_a)")
    p.block("switchInt(move $same) -> [0: @otherCommit, otherwise: @_next];")
    p.call("$address = Addr::absolute_addr(copy $src)")
    p.block("$_a = copy ((*$src).0: u32); $_b = Eq(move $_a, const SPARSE_WORKING_REGION); switchInt(move $_b) "
            "-> [0: @bounds, otherwise: @_next];")
    p.block("$_a = discriminant((*$offset)); switchInt(move $_a) -> [0: @_next, otherwise: @partial];")
    p.block("switchInt(copy (((*$offset) as Static).0: usize)) -> [0: @_next, otherwise: @partial];")
    p.block("$whole = const true; goto -> @fullTest;")
    p.at("otherCommit").block("$destination = &(((*$inst) as Commit).1: Addr); $_a = &$destination; $destOffset "
                              "= &(((*$inst) as Commit).2: SIROffset); $_b = &$destOffset; $destBits = "
                              "&(((*$inst) as Commit).3: usize); $_c = &$destBits; $_d = no_retag copy (*$_a); "
                              "$_e = copy ((*$_d).0: u32); $_f = Eq(move $_e, const STABLE_REGION); "
                              "switchInt(move $_f) -> [0: @opaqueAccess, otherwise: @_next];")
    p.call("$_a = &((*_1).2: HashMap<RegisterId, RegisterType, H>); $_b = copy (*$destBits); $destInterval = "
           "instruction_range(copy $_a, copy $destOffset, move $_b)")
    p.call("$destLo = copy ($destInterval.0: usize); $destHi = copy ($destInterval.1: usize); $destTable = "
           "&$segments; $destOut = &mut $hazards; $_a = &$written; $destWords = <Words as Deref>::deref(copy "
           "$_a)")
    p.call("$destAbs = Addr::absolute_addr(copy $destination)")
    p.call("$_a = PendingSegments::record_observation(move $destTable, copy $destOut, copy $destWords, move "
           "$destAbs, copy $destLo, copy $destHi)")
    p.block("goto -> @doneInst;")
    p.at("partial").block("$whole = const false; goto -> @fullTest;")
    p.at("fullTest").block("switchInt(move $whole) -> [0: @bounds, otherwise: @_next];")
    p.call("$_a = &($segments.0: HashMap<Abs, (usize, Vec<usize>), H>); $_b = &$address; $endpoints = "
           "HashMap::<Abs, (usize, Vec<usize>), H>::get::<Abs>(move $_a, copy $_b)")
    p.block("$_a = discriminant($endpoints); switchInt(move $_a) -> [1: @sparse, 0: @doneInst, otherwise: "
            "@impossible];")
    p.at("sparse").call("$_a = no_retag copy (($endpoints as Some).0: &(usize, Vec<usize>)); $base = "
                        "&((*$_a).0: usize); $_b = no_retag copy (($endpoints as Some).0: &(usize, "
                        "Vec<usize>)); $ends = &((*$_b).1: Vec<usize>); $_c = &mut $written; $sparseWords = "
                        "<Words as DerefMut>::deref_mut(copy $_c)")
    p.call("$sparseLo = copy (*$base); $start = copy (*$base); $endCount = Vec::<usize>::len(copy $ends)")
    p.block("$sum = AddWithOverflow(copy $start, copy $endCount); assert(!move ($sum.1: bool), \"attempt to "
            "compute `{} + {}`, which would overflow\", move $start, move $endCount) -> [success: @_next, "
            "unwind: @_cleanup];")
    p.block("$_a = move ($sum.0: usize); $limit = SubWithOverflow(copy $_a, const 1_usize); assert(!move "
            "($limit.1: bool), \"attempt to compute `{} - {}`, which would overflow\", move $_a, const 1_usize) "
            "-> [success: @_next, unwind: @_cleanup];")
    p.call("$_a = move ($limit.0: usize); $_b = Range::<usize> { start: move $sparseLo, end: move $_a }; $_c = "
           "update_segments(copy $sparseWords, move $_b, const %sparseFlag)")
    p.block("goto -> @doneInst;")
    p.at("bounds").call("$_a = &((*_1).2: HashMap<RegisterId, RegisterType, H>); $_b = copy (*$bits); $interval "
                        "= instruction_range(copy $_a, copy $offset, move $_b)")
    p.call("$_a = copy ($interval.0: usize); $_b = copy ($interval.1: usize); $_c = &$segments; $cleared = "
           "PendingSegments::segment_range(move $_c, copy $address, copy $_a, copy $_b)")
    p.block("$_a = discriminant($cleared); switchInt(move $_a) -> [1: @clear, 0: @doneInst, otherwise: "
            "@impossible];")
    p.at("clear").call("$clearRange = move (($cleared as Some).0: Range<usize>); $_a = &mut $written; "
                       "$clearWords = <Words as DerefMut>::deref_mut(copy $_a)")
    p.call("$_a = update_segments(copy $clearWords, copy $clearRange, const %commitFlag)")
    p.block("goto -> @doneInst;")

    # Record unbounded observations before marking all words.
    p.at("unknown").call("$unknownTable = &$segments; $unknownOut = &mut $hazards; $_a = &$written; "
                         "$unknownWords = <Words as Deref>::deref(copy $_a)")
    p.call("$_a = PendingSegments::record_pending(move $unknownTable, copy $unknownOut, copy $unknownWords)")
    p.call("$_a = &mut $written; $fill = <Words as DerefMut>::deref_mut(move $_a)")
    p.call("$_a = core::slice::<impl [u64]>::fill(copy $fill, const core::num::<impl u64>::%unknownFlag)")
    p.block("goto -> @doneInst;")
    p.at("objectsPath").call("$_a = &mut $visit; $nextObject = <Chain<Iter<'_, Addr>, Iter<'_, Addr>> as "
                             "Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($nextObject); switchInt(move $_a) -> [0: @doneReading, 1: @observeObject, "
            "otherwise: @impossible];")
    p.at("observeObject").block("$object = copy (($nextObject as Some).0: &Addr); $_a = copy ((*$object).0: "
                                "u32); $_b = Eq(move $_a, const STABLE_REGION); switchInt(move $_b) -> [0: "
                                "@skipObject, otherwise: @_next];")
    p.call("$objectTable = &$segments; $objectOut = &mut $hazards; $_a = &$written; $objectWords = <Words as "
           "Deref>::deref(copy $_a)")
    p.call("$objectAbs = Addr::absolute_addr(copy $object)")
    p.call("$_a = PendingSegments::record_observation(move $objectTable, copy $objectOut, copy $objectWords, "
           "move $objectAbs, const 0_usize, const core::num::<impl usize>::MAX)")
    p.block("goto -> @skipObject;")
    p.at("doneReading").call("$writeObjects = <&[Addr] as IntoIterator>::into_iter(copy $writes)")
    p.block("$nextWrite = move $writeObjects; goto -> @nextWritePath;")
    p.at("skipObject").block("$writeResult = const (); goto -> @objectsPath;")
    p.at("nextWritePath").call("$_a = &mut $nextWrite; $optionWrite = <Iter<'_, Addr> as Iterator>::next(copy "
                               "$_a)")
    p.block("$_a = discriminant($optionWrite); switchInt(move $_a) -> [0: @doneInst, 1: @writeObject, "
            "otherwise: @impossible];")
    p.at("writeObject").block("$target = copy (($optionWrite as Some).0: &Addr); switchInt(copy ((*$target).0: "
                              "u32)) -> [1: @acceptWrite, 2: @acceptWrite, otherwise: @skipWrite];")
    p.at("skipWrite").block("$staged = const false; goto -> @testWrite;")
    p.at("acceptWrite").block("$staged = const true; goto -> @testWrite;")
    p.at("testWrite").block("switchInt(move $staged) -> [0: @doneWriting, otherwise: @_next];")
    p.call("$stagedTable = &$segments; $_a = &mut $written; $stagedWords = <Words as DerefMut>::deref_mut(copy "
           "$_a)")
    p.call("$stagedAbs = Addr::absolute_addr(copy $target)")
    p.call("$_a = update_object_segments(copy $stagedTable, copy $stagedWords, move $stagedAbs, const %callFlag)")
    p.block("goto -> @doneWriting;")
    p.at("doneWriting").block("$writeResult = const (); goto -> @nextWritePath;")
    p.at("doneInst").block("$writeResult = const (); goto -> @nextInst;")

    # Report terminal states and propagate through every control edge.
    p.at("finish").call("$exitTable = &$segments; $exitOut = &mut $hazards; $_a = &$written; $exitWords = "
                        "<Words as Deref>::deref(copy $_a)")
    p.call("$_a = PendingSegments::record_pending(move $exitTable, copy $exitOut, copy $exitWords)")
    p.block("$writeResult = const (); goto -> @release;")
    p.at("switch").call("$_a = &(((*$term) as Switch).1: Vec<SIRSwitchCase>); $fallback = &(((*$term) as "
                        "Switch).2: BlockId); $cases = <&Vec<SIRSwitchCase> as IntoIterator>::into_iter(copy "
                        "$_a)")
    p.block("$scan = move $cases; goto -> @nextCasePath;")
    p.at("branch").call("$_a = &(((*$term) as Branch).1: (BlockId, Vec<RegisterId>)); $falseEdge = &(((*$term) "
                        "as Branch).2: (BlockId, Vec<RegisterId>)); $_b = &mut $propagate; $_c = copy "
                        "((*$_a).0: BlockId); $_d = (move $_c,); $_e = <Closure as "
                        "FnMut<(BlockId,)>>::call_mut(move $_b, move $_d)")
    p.call("$_a = &mut $propagate; $_b = copy ((*$falseEdge).0: BlockId); $_c = (move $_b,); $_d = <Closure as "
           "FnMut<(BlockId,)>>::call_mut(move $_a, move $_c)")
    p.block("$writeResult = const (); goto -> @release;")
    p.at("jump").call("$_a = &(((*$term) as Jump).0: BlockId); $_b = &mut $propagate; $_c = copy (*$_a); $_d = "
                      "(move $_c,); $writeResult = <Closure as FnMut<(BlockId,)>>::call_mut(move $_b, move $_d)")
    p.block("goto -> @release;")
    p.at("nextCasePath").call("$_a = &mut $scan; $nextCase = <Iter<'_, SIRSwitchCase> as Iterator>::next(copy "
                              "$_a)")
    p.block("$_a = discriminant($nextCase); switchInt(move $_a) -> [0: @fallbackPath, 1: @targetPath, "
            "otherwise: @impossible];")
    p.at("targetPath").call("$_a = copy (($nextCase as Some).0: &SIRSwitchCase); $_b = &mut $propagate; $_c = "
                            "copy ((*$_a).1: BlockId); $_d = (move $_c,); $_e = <Closure as "
                            "FnMut<(BlockId,)>>::call_mut(move $_b, move $_d)")
    p.block("$writeResult = const (); goto -> @nextCasePath;")
    p.at("fallbackPath").call("$_a = &mut $propagate; $_b = copy (*$fallback); $_c = (move $_b,); $_d = "
                              "<Closure as FnMut<(BlockId,)>>::call_mut(move $_a, move $_c)")
    p.block("$writeResult = const (); goto -> @release;")
    p.at("release").block("drop($written) -> [return: @pop, unwind: @_cleanup];")
    p.at("finishLoop").call("$dropFirst = const false; $dropSecond = const false; _0 = move $hazards; "
                            "drop($queue)")
    p.call("drop($incoming)")
    p.call("drop($segments)")
    p.block("$dropFirst = const false; $dropSecond = const false; goto -> @done;")
    p.at("done").block("return;")
    data = complete(p)
    if not re.fullmatch(r"\d+_usize", data["span"]) or not re.fullmatch(r"\d+_u64", data["entryValue"]):
        raise ValueError("unsupported word layout")
    return (data["span"].removesuffix("_usize"), data["entryValue"].removesuffix("_u64"),
            data["writeFlag"], data["sparseFlag"], data["commitFlag"], data["callFlag"],
            data["unknownFlag"], *propagation(text))


def emit(data):
    span, base, store, sparse, commit, call, all_bits, negate, union, combine, compare = data
    bits = {"MAX": "~~~0", "MIN": "0"}[all_bits]
    word = {"|": "|||", "&": "&&&", "^": "^^^"}[union]
    flag = {"|": "||", "&": "&&", "^": "^^"}[combine]
    return f"""
namespace Optimizer.Projected.Hazard

def span : Nat := {span}
def initial : BitVec 64 := {base}
def staged := {store}
def sparse := {sparse}
def published := {commit}
def called := {call}
def unknown : BitVec 64 := {bits}
def missing (seen : Bool) := {negate}seen
def union (a b : BitVec 64) := a {word} b
def accumulate (a b : Bool) := a {flag} b
def changed (now old : BitVec 64) := now {compare} old

theorem hazard_span : span = 64 := by rfl
theorem hazard_initial : initial = 0 := by rfl
theorem hazard_staged : staged = true := by rfl
theorem hazard_sparse : sparse = false := by rfl
theorem hazard_published : published = false := by rfl
theorem hazard_called : called = true := by rfl
theorem hazard_unknown : unknown = ~~~0 := by rfl
theorem hazard_missing (seen : Bool) : missing seen = !seen := by rfl
theorem hazard_union (a b : BitVec 64) : union a b = a ||| b := by rfl
theorem hazard_accumulate (a b : Bool) : accumulate a b = (a || b) := by rfl
theorem hazard_changed (a b : BitVec 64) : changed a b = (a != b) := by rfl
#print axioms hazard_span
#print axioms hazard_initial
#print axioms hazard_staged
#print axioms hazard_sparse
#print axioms hazard_published
#print axioms hazard_called
#print axioms hazard_unknown
#print axioms hazard_missing
#print axioms hazard_union
#print axioms hazard_accumulate
#print axioms hazard_changed
end Optimizer.Projected.Hazard
"""
