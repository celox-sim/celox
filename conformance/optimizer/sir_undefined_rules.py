"""Check the undefined WORKING analysis from entry through every successor."""

import re

from sir_hazard_rules import complete, reader

RUN = "uninitialized_working_observations"
FILTER = RUN + "::{closure#0}"
ZERO = RUN + "::{closure#1}"


def from_source(_function, one, path):
    body = one(r"(?ms)^pub\(crate\)\s+fn\s+uninitialized_working_observations\(.*?^\}", path.read_text())
    expected = """
pub(crate) fn uninitialized_working_observations(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
) -> DirectStableStoreHazards {
    use std::collections::VecDeque;
    let segments = PendingSegments::build_with_working_inputs(eu, INPUTS);
    let mut hazards = DirectStableStoreHazards::default();
    if segments.count == 0 {
        return hazards;
    }
    let words = segments.count.div_ceil(SPAN);
    let mut incoming = HashMap::default();
    incoming.insert(eu.entry_block_id, vec![u64::INITIAL; words]);
    let mut queue = VecDeque::from([eu.entry_block_id]);
    while let Some(id) = queue.pop_front() {
        let block = &eu.blocks[&id];
        let mut undefined = incoming[&id].clone();
        for instruction in &block.instructions {
            match instruction.state_reads() {
                StateAccess::Access(access) if access.addr.region == READ => {
                    let (start, end) =
                        instruction_range(&eu.register_map, access.offset, access.width);
                    segments.record_observation(
                        &mut hazards,
                        &undefined,
                        access.addr.absolute_addr(),
                        start,
                        end,
                    );
                }
                StateAccess::Objects(objects) => {
                    for object in objects.iter().filter(|a| a.region == FILTERED) {
                        segments.record_observation(
                            &mut hazards,
                            &undefined,
                            object.absolute_addr(),
                            0,
                            usize::ALL,
                        );
                    }
                }
                StateAccess::Everything => segments.record_pending(&mut hazards, &undefined),
                _ => {}
            }
            let defined = match instruction {
                SIRInstruction::Store(address, offset, width, ..)
                    if address.region == STORE =>
                {
                    Some((*address, offset, *width))
                }
                SIRInstruction::Commit(source, destination, offset, width, _)
                    if source.region == SEEDSRC
                        && destination.region == SEEDDST
                        && source.absolute_addr() SAME destination.absolute_addr() =>
                {
                    Some((*destination, offset, *width))
                }
                _ => None,
            };
            if let Some((address, offset, width)) = defined
                && let Some(start) = offset.constant_bit_offset()
                && let Some(end) = start.checked_add(width)
                && let Some(range) = segments.segment_range(address.absolute_addr(), start, end)
            {
                update_segments(&mut undefined, range, CLEAR);
            }
        }
        for successor in crate::ir::cfg::terminator_successors(&block.terminator) {
            let is_new = MISSING incoming.contains_key(&successor);
            let entry = incoming.entry(successor).or_insert_with(|| vec![EMPTY; words]);
            let mut changed = is_new;
            for (destination, source) in entry.iter_mut().zip(&undefined) {
                let merged = *destination UNION *source;
                changed COMBINE= merged COMPARE *destination;
                *destination = merged;
            }
            if changed {
                queue.push_back(successor);
            }
        }
    }
    hazards
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    for key in ("INPUTS", "CLEAR"):
        pattern = pattern.replace(key, "(true|false)")
    for key in ("SPAN", "EMPTY"):
        pattern = pattern.replace(key, r"(\d+)")
    for key in ("READ", "FILTERED", "STORE", "SEEDSRC", "SEEDDST"):
        pattern = pattern.replace(key, "((?:STABLE|WORKING|SPARSE_WORKING)_REGION)")
    for key in ("INITIAL", "ALL"):
        pattern = pattern.replace(key, "(MAX|MIN)")
    for key in ("SAME", "COMPARE"):
        pattern = pattern.replace(key, "([!=]=)")
    for key in ("UNION", "COMBINE"):
        pattern = pattern.replace(key, "([|&^])")
    pattern = pattern.replace("MISSING", "(!?)")
    return one("^" + pattern + "$", re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", body)))


def from_mir(text):
    p = reader(text, FILTER)
    p.block("$_a = no_retag copy (*_2); $_b = copy ((*$_a).0: u32); _0 = Eq(move $_b, const %region); return;")
    filtered = complete(p)["region"]

    p = reader(text, ZERO)
    p.normal("$_a = no_retag copy (_1.0: &usize); $_b = copy (*$_a); _0 = "
             "from_elem_global::<u64>(const %empty, move $_b)")
    p.block("return;")
    empty = complete(p)["empty"]

    p = reader(text, RUN)

    # Track possible undefined values from entry.
    p.normal("$dropResult = const false; $segments = PendingSegments::build_with_working_inputs(copy _1, const "
             "%inputs)")
    p.call("$hazards = <DirectStableStoreHazards as Default>::default()")
    p.block("$dropResult = const true; $_a = copy ($segments.1: usize); $_b = Eq(move $_a, const 0_usize); "
            "switchInt(move $_b) -> [0: @init, otherwise: @early];")
    p.at("early").block("$dropResult = const false; _0 = move $hazards; $dropResult = const false; "
                        "drop($segments) -> [return: @release, unwind continue];")
    p.at("init").call("$_a = copy ($segments.1: usize); $wordCount = core::num::<impl usize>::div_ceil(move "
                      "$_a, const %bits)")
    p.call("$incoming = <Incoming as Default>::default()")
    p.call("$newTable = &mut $incoming; $entry = copy ((*_1).0: BlockId); $initial = "
           "from_elem_global::<u64>(const core::num::<impl u64>::%initialValue, copy $wordCount)")
    p.call("$oldEntry = Incoming::insert(move $newTable, move $entry, move $initial)")
    p.call("drop($oldEntry)")
    p.call("$_a = copy ((*_1).0: BlockId); $_b = [move $_a]; $queue = <Queue as From<[BlockId; 1]>>::from(move "
           "$_b)")
    p.block("goto -> @pop;")

    # Read each block using the current incoming vector.
    p.at("pop").call("$_a = &mut $queue; $next = Queue::pop_front(move $_a)")
    p.block("$_a = discriminant($next); switchInt(move $_a) -> [1: @blockPath, 0: @done, otherwise: "
            "@impossible];")
    p.at("blockPath").call("$id = copy (($next as Some).0: BlockId); $_a = &((*_1).1: HashMap<BlockId, Block, "
                           "H>); $_b = &$id; $block = <HashMap<BlockId, Block, H> as "
                           "Index<&BlockId>>::index(move $_a, copy $_b)")
    p.call("$_a = &$incoming; $_b = &$id; $inWords = <Incoming as Index<&BlockId>>::index(move $_a, copy $_b)")
    p.call("$undefined = <Words as Clone>::clone(copy $inWords)")
    p.call("$_a = &((*$block).2: Vec<Inst>); $instructions = <&Vec<Inst> as IntoIterator>::into_iter(move $_a)")
    p.block("$items = move $instructions; goto -> @nextInst;")
    p.at("nextInst").call("$_a = &mut $items; $item = <Iter<'_, Inst> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($item); switchInt(move $_a) -> [0: @propagate, 1: @inspect, otherwise: "
            "@impossible];")
    p.at("impossible").block("unreachable;")
    p.at("inspect").call("$inst = copy (($item as Some).0: &Inst); $reads = effects::<impl "
                         "Inst>::state_reads(copy $inst)")
    p.block("$_a = discriminant($reads); switchInt(move $_a) -> [1: @accessPath, 2: @objectsPath, 3: @unknown, "
            "0: @noRead, otherwise: @impossible];")
    p.at("propagate").call("$_a = &((*$block).3: SIRTerminator); $successors = cfg::terminator_successors(copy "
                           "$_a)")
    p.call("$edges = <Vec<BlockId> as IntoIterator>::into_iter(move $successors)")
    p.block("$edgeIter = move $edges; goto -> @nextEdge;")
    p.at("noRead").block("$result = const (); goto -> @definitions;")

    # Record all, whole-object and bounded observations before any definition.
    p.at("unknown").call("$allTable = &$segments; $allOut = &mut $hazards; $_a = &$undefined; $allWords = "
                         "<Words as Deref>::deref(copy $_a)")
    p.call("$result = PendingSegments::record_pending(move $allTable, copy $allOut, copy $allWords)")
    p.block("goto -> @definitions;")
    p.at("objectsPath").call("$_a = copy (($reads as Objects).0: &[Addr]); $objects = core::slice::<impl "
                             "[Addr]>::iter(copy $_a)")
    p.call("$filter = <Iter<'_, Addr> as Iterator>::filter::<Closure>(move $objects, const ZeroSized: Closure)")
    p.call("$allObjects = <Filter<Iter<'_, Addr>, Closure> as IntoIterator>::into_iter(move $filter)")
    p.block("$objectIter = move $allObjects; goto -> @nextObject;")
    p.at("accessPath").block("$_a = &(($reads as Access).0: MemoryAccess<'_, Addr>); $_b = no_retag copy "
                             "((*$_a).0: &Addr); $_c = copy ((*$_b).0: u32); $_d = Eq(move $_c, const "
                             "%readRegion); switchInt(move $_d) -> [0: @noRead, otherwise: @_next];")
    p.call("$access = copy (($reads as Access).0: MemoryAccess<'_, Addr>); $_a = &((*_1).2: HashMap<RegisterId, "
           "RegisterType, H>); $_b = no_retag copy ($access.1: &SIROffset); $_c = copy ($access.2: usize); "
           "$span = instruction_range(copy $_a, copy $_b, move $_c)")
    p.call("$lo = copy ($span.0: usize); $hi = copy ($span.1: usize); $readTable = &$segments; $readOut = &mut "
           "$hazards; $_a = &$undefined; $readWords = <Words as Deref>::deref(copy $_a)")
    p.call("$_a = no_retag copy ($access.0: &Addr); $readAbs = Addr::absolute_addr(copy $_a)")
    p.call("$_a = PendingSegments::record_observation(move $readTable, copy $readOut, copy $readWords, move "
           "$readAbs, copy $lo, copy $hi)")
    p.block("$result = const (); goto -> @definitions;")
    p.at("nextObject").call("$_a = &mut $objectIter; $maybeObject = <Filter<Iter<'_, Addr>, Closure> as "
                            "Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($maybeObject); switchInt(move $_a) -> [0: @doneObjects, 1: @readObject, "
            "otherwise: @impossible];")
    p.at("readObject").call("$object = copy (($maybeObject as Some).0: &Addr); $objectTable = &$segments; "
                            "$objectOut = &mut $hazards; $_a = &$undefined; $objectWords = <Words as "
                            "Deref>::deref(copy $_a)")
    p.call("$objectAbs = Addr::absolute_addr(copy $object)")
    p.call("$_a = PendingSegments::record_observation(move $objectTable, copy $objectOut, copy $objectWords, "
           "move $objectAbs, const 0_usize, const core::num::<impl usize>::%limit)")
    p.block("goto -> @nextObject;")
    p.at("doneObjects").block("$result = const (); goto -> @definitions;")

    # Only an exact store or a same-object seed defines a range.
    p.at("definitions").block("$_a = discriminant((*$inst)); switchInt(move $_a) -> [4: @store, 5: @commit, "
                              "otherwise: @other];")
    p.at("other").block("$defined = Option::<(Addr, &SIROffset, usize)>::None; goto -> @update;")
    p.at("commit").block("$_a = &(((*$inst) as Commit).0: Addr); $srcRef = &$_a; $dst = &(((*$inst) as "
                         "Commit).1: Addr); $dstRef = &$dst; $offset = &(((*$inst) as Commit).2: SIROffset); "
                         "$_b = &$offset; $width = &(((*$inst) as Commit).3: usize); $_c = &$width; $_d = "
                         "no_retag copy (*$srcRef); $_e = copy ((*$_d).0: u32); $_f = Eq(move $_e, const "
                         "%seedSrc); switchInt(move $_f) -> [0: @other, otherwise: @_next];")
    p.block("$_a = no_retag copy (*$dstRef); $_b = copy ((*$_a).0: u32); $_c = Eq(move $_b, const %seedDst); "
            "switchInt(move $_c) -> [0: @other, otherwise: @_next];")
    p.call("$_a = no_retag copy (*$srcRef); $sourceAbs = Addr::absolute_addr(copy $_a)")
    p.call("$source = &$sourceAbs; $_a = no_retag copy (*$dstRef); $destinationAbs = Addr::absolute_addr(copy "
           "$_a)")
    p.call("$_a = &$destinationAbs; $equal = <Abs as PartialEq>::%same(move $source, move $_a)")
    p.block("switchInt(move $equal) -> [0: @other, otherwise: @_next];")
    p.block("$_a = copy (*$dst); $_b = copy (*$width); $_c = (move $_a, copy $offset, move $_b); $defined = "
            "Option::<(Addr, &SIROffset, usize)>::Some(move $_c); goto -> @update;")
    p.at("store").block("$storeAddr = &(((*$inst) as Store).0: Addr); $_a = &$storeAddr; $storeOffset = "
                        "&(((*$inst) as Store).1: SIROffset); $_b = &$storeOffset; $storeBits = &(((*$inst) as "
                        "Store).2: usize); $_c = &$storeBits; $_d = no_retag copy (*$_a); $_e = copy ((*$_d).0: "
                        "u32); $_f = Eq(move $_e, const %storeRegion); switchInt(move $_f) -> [0: @other, "
                        "otherwise: @_next];")
    p.block("$_a = copy (*$storeAddr); $_b = copy (*$storeBits); $_c = (move $_a, copy $storeOffset, move $_b); "
            "$defined = Option::<(Addr, &SIROffset, usize)>::Some(move $_c); goto -> @update;")
    p.at("update").block("$_a = discriminant($defined); switchInt(move $_a) -> [1: @constant, 0: @nextInst, "
                         "otherwise: @impossible];")
    p.at("constant").call("$addr = copy ((($defined as Some).0: (Addr, &SIROffset, usize)).0: Addr); $_a = copy "
                          "((($defined as Some).0: (Addr, &SIROffset, usize)).1: &SIROffset); $size = copy "
                          "((($defined as Some).0: (Addr, &SIROffset, usize)).2: usize); $start = "
                          "SIROffset::constant_bit_offset(copy $_a)")
    p.block("$_a = discriminant($start); switchInt(move $_a) -> [1: @add, 0: @nextInst, otherwise: @impossible];")
    p.at("add").call("$lower = copy (($start as Some).0: usize); $end = core::num::<impl "
                     "usize>::checked_add(copy $lower, copy $size)")
    p.block("$_a = discriminant($end); switchInt(move $_a) -> [1: @lookup, 0: @nextInst, otherwise: "
            "@impossible];")
    p.at("lookup").call("$upper = copy (($end as Some).0: usize); $defTable = &$segments; $_a = &$addr; $defAbs "
                        "= Addr::absolute_addr(move $_a)")
    p.call("$range = PendingSegments::segment_range(move $defTable, move $defAbs, copy $lower, copy $upper)")
    p.block("$_a = discriminant($range); switchInt(move $_a) -> [1: @clear, 0: @nextInst, otherwise: "
            "@impossible];")
    p.at("clear").call("$cells = move (($range as Some).0: Range<usize>); $_a = &mut $undefined; $slice = "
                       "<Words as DerefMut>::deref_mut(copy $_a)")
    p.call("$_a = update_segments(copy $slice, copy $cells, const %cleared)")
    p.block("goto -> @nextInst;")

    # Propagate through each successor and requeue on first visit or change.
    p.at("nextEdge").call("$_a = &mut $edgeIter; $target = <IntoIter<BlockId> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($target); switchInt(move $_a) -> [0: @close, 1: @forward, otherwise: "
            "@impossible];")
    p.at("forward").call("$succ = copy (($target as Some).0: BlockId); $_a = &$incoming; $_b = &$succ; $known = "
                         "Incoming::contains_key::<BlockId>(move $_a, copy $_b)")
    negate = "!" if "Not(" in p.graph[p.label] else ""
    seen = "Not(move $known)" if negate else "move $known"
    p.call("$first = " + seen + "; $_a = &mut $incoming; $row = Incoming::entry(move $_a, copy $succ)")
    p.call("$_a = &$wordCount; $_b = Closure { words: move $_a }; $dest = "
           "Destination::or_insert_with::<Closure>(move $row, move $_b)")
    p.call("$changed = copy $first; $destWords = <Words as DerefMut>::deref_mut(copy $dest)")
    p.call("$destIter = core::slice::<impl [u64]>::iter_mut(copy $destWords)")
    p.call("$_a = &$undefined; $zip = <IterMut<'_, u64> as Iterator>::zip::<&Words>(move $destIter, move $_a)")
    p.call("$pairs = <Zip<IterMut<'_, u64>, Iter<'_, u64>> as IntoIterator>::into_iter(move $zip)")
    p.block("$cursor = move $pairs; goto -> @nextWord;")
    p.at("close").call("drop($edgeIter)")
    p.block("drop($undefined) -> [return: @pop, unwind: @_cleanup];")
    p.at("nextWord").call("$_a = &mut $cursor; $pair = <Zip<IterMut<'_, u64>, Iter<'_, u64>> as "
                          "Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($pair); switchInt(move $_a) -> [0: @enqueue, 1: @merge, otherwise: @impossible];")
    p.at("merge").block("$_a = move ((($pair as Some).0: (&mut u64, &u64)).0: &mut u64); $_b = copy ((($pair as "
                        "Some).0: (&mut u64, &u64)).1: &u64); $_c = copy (*$_a); $_d = copy (*$_b); $_e = "
                        "%mergeOp(move $_c, move $_d); $_f = copy (*$_a); $_g = %testOp(copy $_e, move $_f); "
                        "$changed = %accumOp(copy $changed, move $_g); (*$_a) = copy $_e; goto -> @nextWord;")
    p.at("enqueue").block("$_a = copy $changed; switchInt(move $_a) -> [0: @nextEdge, otherwise: @_next];")
    p.call("$_a = &mut $queue; $_b = Queue::push_back(move $_a, copy $succ)")
    p.block("goto -> @nextEdge;")
    p.at("done").call("$dropResult = const false; _0 = move $hazards; drop($queue)")
    p.call("drop($incoming)")
    p.block("$dropResult = const false; drop($segments) -> [return: @release, unwind continue];")
    p.at("release").block("return;")
    data = complete(p)
    if not re.fullmatch(r"\d+_usize", data["bits"]) or not re.fullmatch(r"\d+_u64", empty):
        raise ValueError("unsupported WORKING bit vector")
    op = {"BitOr": "|", "BitAnd": "&", "BitXor": "^"}
    return (data["inputs"], data["bits"].removesuffix("_usize"), data["initialValue"],
            data["readRegion"], filtered, data["limit"], data["storeRegion"],
            data["seedSrc"], data["seedDst"], {"eq": "==", "ne": "!="}[data["same"]],
            data["cleared"], negate, empty.removesuffix("_u64"), op[data["mergeOp"]],
            op[data["accumOp"]], {"Eq": "==", "Ne": "!="}[data["testOp"]])


def emit(data):
    (inputs, span, initial, read, objects, limit, store, src, dst, same, clear,
     negate, empty, merge, combine, changed) = data
    first = {"MAX": "~~~0", "MIN": "0"}[initial]
    end = {"MAX": "last", "MIN": "0 * last"}[limit]
    op = {"|": "|||", "&": "&&&", "^": "^^^"}[merge]
    acc = {"|": "||", "&": "&&", "^": "^^"}[combine]
    region = {"STABLE_REGION": "stable", "WORKING_REGION": "working", "SPARSE_WORKING_REGION": "sparse"}
    return f"""
namespace Optimizer.Projected.Undefined
open Lanes.Edit (Region)

def inputs := {inputs}
def span : Nat := {span}
def initial : BitVec 64 := {first}
def reads (r : Region) := r == .{region[read]}
def whole (r : Region) := r == .{region[objects]}
def limit (last : Nat) : Nat := {end}
def store (r : Region) := r == .{region[store]}
def source (r : Region) := r == .{region[src]}
def destination (r : Region) := r == .{region[dst]}
def same (a b : Nat) := a {same} b
def defined := {clear}
def firstVisit (seen : Bool) := {negate}seen
def empty : BitVec 64 := {empty}
def merge (a b : BitVec 64) := a {op} b
def combine (a b : Bool) := a {acc} b
def changed (a b : BitVec 64) := a {changed} b

theorem undef_inputs : inputs := by decide
theorem undef_span : span = Hazard.span := by decide
theorem undef_initial : initial = ~~~0 := by decide
theorem undef_reads : reads .working := by decide
theorem undef_whole : whole .working := by decide
theorem undef_limit : limit 1 = 1 := by decide
theorem undef_store : store .working := by decide
theorem undef_source : source .stable := by decide
theorem undef_destination : destination .working := by decide
theorem undef_same : same 7 7 := by decide
theorem undef_defined : defined = false := by decide
theorem undef_visit (b : Bool) : firstVisit b = Hazard.missing b := by rfl
theorem undef_empty : empty = Hazard.initial := by decide
theorem undef_merge (x y : BitVec 64) : merge x y = Hazard.union x y := by rfl
theorem undef_combine (x y : Bool) : combine x y = Hazard.accumulate x y := by rfl
theorem undef_changed (x y : BitVec 64) : changed x y = Hazard.changed x y := by rfl
#print axioms undef_inputs
#print axioms undef_span
#print axioms undef_initial
#print axioms undef_reads
#print axioms undef_whole
#print axioms undef_limit
#print axioms undef_store
#print axioms undef_source
#print axioms undef_destination
#print axioms undef_same
#print axioms undef_defined
#print axioms undef_visit
#print axioms undef_empty
#print axioms undef_merge
#print axioms undef_combine
#print axioms undef_changed
end Optimizer.Projected.Undefined
"""
