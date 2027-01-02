"""Extract the event-wide working-slot inventory, filters and retain_mut loop."""

import re

from typed_rules import PathReader, blocks

FULL = "eliminate_working_round_trip"
RUN = FULL + "_impl"
SCAN = RUN + "::{closure#0}"
OPAQUE = RUN + "::{closure#1}"
CALL = OPAQUE + "::{closure#0}"
ADDRESS = CALL + "::{closure#0}"
ITEMS = RUN + "::{closure#2}"
KEY = RUN + "::{closure#3}"
DENSE = RUN + "::{closure#4}"
SPARSE = RUN + "::{closure#5}"
OLD = RUN + "::{closure#6}"
SPARSE_OLD = RUN + "::{closure#7}"
UNDEFINED = RUN + "::{closure#8}"
EDIT = RUN + "::{closure#9}"


def from_source(function, one, path):
    wrapper = one(r"(?ms)^pub\s+fn\s+eliminate_working_round_trip\(.*?^\}", path.read_text())
    source = re.sub(r"\s+", "", wrapper) + function(path, RUN)
    expected = """
pub fn eliminate_working_round_trip(
    eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    _eu_boundary_blocks: &[BlockId],
) {
    eliminate_working_round_trip_impl(eu, PARTIAL);
}
fn eliminate_working_round_trip_impl(eu: &mut ExecutionUnit<RegionedAbsoluteAddr>, partial: bool) {
    use crate::HashMap;
    if eu
        .blocks
        .values()
        .flat_map(|block| &block.instructions)
        .any(|instruction| {
            instruction.accesses_unknown_state()
                || instruction.call_effects().is_some_and(|effects| {
                    effects
                        .reads
                        .iter()
                        .chain(&effects.writes)
                        .any(|addr| addr.region CMP celox_design::ALLOWED)
                })
        })
    {
        return;
    }

    let mut blocked = crate::HashSet::default();
    let mut dense = crate::HashSet::default();
    let mut sparse_stores = crate::HashSet::default();
    let mut stable_addrs = HashMap::default();
    let mut sparse_stable_addrs = HashMap::default();

    for inst in eu.blocks.values().flat_map(|b| &b.instructions) {
        if let Some(access) = inst.memory_read().or(inst.memory_write())
            && let Some(start) = access.offset.constant_bit_offset()
            && start.checked_add(access.width).is_none()
        {
            blocked.insert(access.addr.absolute_addr());
        }
        match inst {
            SIRInstruction::Commit(src, dst, offset, _, triggers) => {
                let abs = src.absolute_addr();
                if abs COMPARE dst.absolute_addr() || !triggers.is_empty() || offset.is_dynamic() {
                    blocked.insert(abs);
                    blocked.insert(dst.absolute_addr());
                    continue;
                }
                match (src.region, dst.region) {
                    (STABLE_REGION, SEEDKIND) => {
                        dense.insert(abs);
                    }
                    (WORKING_REGION, APPLYKIND) => {
                        dense.insert(abs);
                        stable_addrs.insert(abs, *dst);
                    }
                    (SPARSE_WORKING_REGION, FLUSHKIND)
                        if !partial && matches!(offset, SIROffset::Static(FLUSHOFFSET)) =>
                    {
                        sparse_stable_addrs.insert(abs, *dst);
                    }
                    _ => {
                        blocked.insert(abs);
                    }
                }
            }
            SIRInstruction::Load(_, addr, ..) if addr.region == READKIND => {
                dense.insert(addr.absolute_addr());
            }
            SIRInstruction::Load(_, addr, ..) if addr.region == SPARSEREADKIND => {
                blocked.insert(addr.absolute_addr());
            }
            SIRInstruction::Store(addr, _, _, _, triggers, sites) => {
                let abs = addr.absolute_addr();
                if addr.region == STABLESTOREKIND || !triggers.is_empty() || !sites.is_empty() {
                    blocked.insert(abs);
                } else if addr.region == DENSESTOREKIND {
                    dense.insert(abs);
                } else if addr.region == SPARSESTOREKIND {
                    sparse_stores.insert(abs);
                }
            }
            _ => {
                if let Some(effects) = inst.call_effects() {
                    blocked.extend(effects.writes.iter().map(|addr| addr.absolute_addr()));
                }
            }
        }
    }

    stable_addrs.retain(|addr, _| {
        !blocked.contains(addr)
            && !sparse_stores.contains(addr)
            && !sparse_stable_addrs.contains_key(addr)
    });
    sparse_stable_addrs.retain(|addr, _| {
        !blocked.contains(addr) && !dense.contains(addr) && sparse_stores.contains(addr)
    });
    if stable_addrs.is_empty() && sparse_stable_addrs.is_empty() {
        return;
    }

    let unsafe_after_store = super::commit_ops::direct_stable_store_hazards(eu);
    stable_addrs.retain(|addr, _| !unsafe_after_store.contains_addr(*addr));
    sparse_stable_addrs.retain(|addr, _| !unsafe_after_store.contains_addr(*addr));
    if !stable_addrs.is_empty() {
        let undefined = super::commit_ops::uninitialized_working_observations(eu);
        stable_addrs.retain(|addr, _| DEFINED undefined.contains_addr(*addr));
    }
    if stable_addrs.is_empty() && sparse_stable_addrs.is_empty() {
        return;
    }

    for block in eu.blocks.values_mut() {
        block.instructions.retain_mut(|inst| {
            match inst {
                SIRInstruction::Commit(src, dst, _, _, _) => {
                    if src.region == STABLE_REGION && dst.region == WORKING_REGION {
                        let abs = src.absolute_addr();
                        if stable_addrs.contains_key(&abs) {
                            return KEEPSEED;
                        }
                    }
                    if src.region == WORKING_REGION && dst.region == STABLE_REGION {
                        let abs = src.absolute_addr();
                        if stable_addrs.contains_key(&abs) {
                            return KEEPAPPLY;
                        }
                    }
                    if src.region == SPARSE_WORKING_REGION && dst.region == STABLE_REGION {
                        let abs = src.absolute_addr();
                        if sparse_stable_addrs.contains_key(&abs) {
                            return KEEPFLUSH;
                        }
                    }
                    true
                }
                SIRInstruction::Load(_, addr, _, _) if addr.region == WORKING_REGION => {
                    let abs = addr.absolute_addr();
                    if let Some(stable) = stable_addrs.get(&abs) {
                        *addr = *stable;
                    }
                    true
                }
                SIRInstruction::Store(addr, _, _, _, _, _) if addr.region == WORKING_REGION => {
                    let abs = addr.absolute_addr();
                    if let Some(stable) = stable_addrs.get(&abs) {
                        *addr = *stable;
                    }
                    true
                }
                SIRInstruction::Store(addr, _, _, _, _, _)
                    if addr.region == REDIRECTKIND =>
                {
                    let abs = addr.absolute_addr();
                    if let Some(stable) = sparse_stable_addrs.get(&abs) {
                        *addr = *stable;
                    }
                    RETAINSTORE
                }
                _ => true,
            }
        });
    }
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    for field in ("PARTIAL", "KEEPSEED", "KEEPAPPLY", "KEEPFLUSH", "RETAINSTORE"):
        pattern = pattern.replace(field, "(true|false)")
    for field in ("CMP", "COMPARE"):
        pattern = pattern.replace(field, "([!=]=)")
    for field in ("ALLOWED", "SEEDKIND", "APPLYKIND", "FLUSHKIND", "SPARSEREADKIND", "READKIND",
                  "STABLESTOREKIND", "DENSESTOREKIND", "SPARSESTOREKIND", "REDIRECTKIND"):
        pattern = pattern.replace(field, "((?:STABLE|WORKING|SPARSE_WORKING)_REGION)")
    pattern = pattern.replace("FLUSHOFFSET", r"(\d+)").replace("DEFINED", "(!?)")
    return one("^" + pattern + "$", source)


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
            ("HashSet<Abs, H>", "Objects"),
            ("std::ops::", ""),
            ("std::option::", ""),
            ("std::cmp::", ""),
            ("optimizer::passes::memory::commit_ops::DirectStableStoreHazards", "Hazards"),
            ("HashMap<Abs, Addr, H>", "Targets"),
            ("HashMap::<Abs, Addr, H>", "Targets"),
            ("HashMap<BlockId, Block, H>", "Graph"),
            ("HashMap::<BlockId, Block, H>", "Graph"),
            ("HashSet::<Abs, H>", "Objects"),
            ("std::result::", ""),
            ("std::mem::", ""),
        ):
            line = line.replace(old, new)
        return re.sub(r"\{closure@crates/celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip\.rs:\d+:\d+: \d+:\d+\}",
                      "Closure", line)

    return PathReader({k: normalize(v) for k, v in blocks(text, name).items()})


def complete(p):
    if p.seen != p.graph.keys():
        raise ValueError("unaccounted WORKING selection blocks")
    return p.bound


def from_mir(text):
    p = reader(text, FULL)
    p.normal("$_a = eliminate_working_round_trip_impl(copy _1, const %partial)")
    p.block("_0 = const (); return;")
    entry = complete(p)

    p = reader(text, RUN)

    # Reject unknown state and calls that access private storage.
    p.normal("$_a = &((*_1).1: Graph); $values = Graph::values(move $_a)")
    p.normal("$all = <Blocks as Iterator>::flat_map::<&Vec<Inst>, Closure>(move $values, const ZeroSized: "
             "Closure)")
    p.normal("$_a = &mut $all; $opaque = <FlatMap<Blocks, &Vec<Inst>, Closure> as "
             "Iterator>::any::<Closure>(move $_a, const ZeroSized: Closure)")
    p.block("switchInt(move $opaque) -> [0: @initialize, otherwise: @bail];")
    p.at("bail").block("_0 = const (); goto -> @exit;")

    # Collect the object inventory across all allocated instructions.
    p.at("initialize").normal("$blocked = <Objects as Default>::default()")
    p.call("$dense = <Objects as Default>::default()")
    p.call("$sparseStores = <Objects as Default>::default()")
    p.call("$stable = <Targets as Default>::default()")
    p.call("$sparse = <Targets as Default>::default()")
    p.call("$_a = &((*_1).1: Graph); $blocks = Graph::values(move $_a)")
    p.call("$scan = <Blocks as Iterator>::flat_map::<&Vec<Inst>, Closure>(move $blocks, const ZeroSized: "
           "Closure)")
    p.call("$seq = <FlatMap<Blocks, &Vec<Inst>, Closure> as IntoIterator>::into_iter(move $scan)")
    p.block("$it = move $seq; goto -> @nextInst;")
    p.at("nextInst").call("$_a = &mut $it; $next = <FlatMap<Blocks, &Vec<Inst>, Closure> as "
                          "Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($next); switchInt(move $_a) -> [0: @filter, 1: @inspect, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("inspect").call("$inst = copy (($next as Some).0: &Inst); $read = effects::<impl "
                         "Inst>::memory_read(copy $inst)")
    p.call("$write = effects::<impl Inst>::memory_write(copy $inst)")
    p.call("$access = Option::<MemoryAccess<'_, Addr>>::or(move $read, move $write)")
    p.block("$_a = discriminant($access); switchInt(move $_a) -> [1: @hasAccess, 0: @classify, otherwise: @bad];")
    p.at("filter").call("$_a = &mut $stable; $_b = &$blocked; $_c = &$sparseStores; $_d = &$sparse; $_e = "
                        "Closure { blocked: move $_b, sparse_stores: move $_c, sparse_stable_addrs: move $_d }; "
                        "$_f = Targets::retain::<Closure>(move $_a, move $_e)")

    # Filter the two maps and reject hazards before changing any address.
    p.call("$_a = &mut $sparse; $_b = &$blocked; $_c = &$dense; $_d = &$sparseStores; $_e = Closure { blocked: "
           "move $_b, dense: move $_c, sparse_stores: move $_d }; $_f = Targets::retain::<Closure>(move $_a, "
           "move $_e)")
    p.call("$_a = &$stable; $noDense = Targets::is_empty(move $_a)")
    p.block("switchInt(move $noDense) -> [0: @analyze, otherwise: @_next];")
    p.call("$_a = &$sparse; $noSparse = Targets::is_empty(move $_a)")
    p.block("switchInt(move $noSparse) -> [0: @analyze, otherwise: @_next];")
    p.block("_0 = const (); goto -> @cleanup;")
    p.at("hasAccess").call("$memory = copy (($access as Some).0: MemoryAccess<'_, Addr>); $_a = no_retag copy "
                           "($memory.1: &SIROffset); $staticOffset = SIROffset::constant_bit_offset(copy $_a)")
    p.block("$_a = discriminant($staticOffset); switchInt(move $_a) -> [1: @constant, 0: @classify, otherwise: "
            "@bad];")
    p.at("constant").call("$_a = copy (($staticOffset as Some).0: usize); $_b = copy ($memory.2: usize); "
                          "$checked = core::num::<impl usize>::checked_add(copy $_a, move $_b)")
    p.call("$_a = &$checked; $overflow = Option::<usize>::is_none(move $_a)")
    p.block("switchInt(move $overflow) -> [0: @classify, otherwise: @_next];")
    p.call("$overflowMap = &mut $blocked; $_a = no_retag copy ($memory.0: &Addr); $overflowKey = "
           "Addr::absolute_addr(copy $_a)")
    p.call("$_a = Objects::insert(move $overflowMap, move $overflowKey)")
    p.block("goto -> @classify;")

    # Read both addresses, offsets and trigger metadata before classification.
    p.at("classify").block("$_a = discriminant((*$inst)); switchInt(move $_a) -> [3: @load, 4: @store, 5: "
                           "@commit, otherwise: @call];")
    p.at("call").call("$callEffects = effects::<impl Inst>::call_effects(copy $inst)")
    p.block("$_a = discriminant($callEffects); switchInt(move $_a) -> [1: @blockWrites, 0: @nextInst, "
            "otherwise: @bad];")
    p.at("store").call("$dstAddr = &(((*$inst) as Store).0: Addr); $tr = &(((*$inst) as Store).4: "
                       "Vec<TriggerIdWithKind>); $sites = &(((*$inst) as Store).5: Vec<u32>); $storeKey = "
                       "Addr::absolute_addr(copy $dstAddr)")
    p.block("$_a = copy ((*$dstAddr).0: u32); $_b = Eq(move $_a, const %stableStoreKind); switchInt(move $_b) "
            "-> [0: @_next, otherwise: @blockStore];")
    p.call("$triggersEmpty = Vec::<TriggerIdWithKind>::is_empty(copy $tr)")
    p.block("switchInt(move $triggersEmpty) -> [0: @blockStore, otherwise: @_next];")
    p.call("$sitesEmpty = Vec::<u32>::is_empty(copy $sites)")
    p.block("switchInt(move $sitesEmpty) -> [0: @blockStore, otherwise: @_next];")
    p.block("$_a = copy ((*$dstAddr).0: u32); $_b = Eq(move $_a, const %denseStoreKind); switchInt(move $_b) -> "
            "[0: @storeSparse, otherwise: @storeDense];")
    p.at("load").block("$denseLoad = &(((*$inst) as Load).1: Addr); $_a = &$denseLoad; $_b = no_retag copy "
                       "(*$_a); $_c = copy ((*$_b).0: u32); $_d = Eq(move $_c, const %readKind); switchInt(move "
                       "$_d) -> [0: @readSparse, otherwise: @addDense];")
    p.at("commit").call("$src = &(((*$inst) as Commit).0: Addr); $dst = &(((*$inst) as Commit).1: Addr); "
                        "$offset = &(((*$inst) as Commit).2: SIROffset); $triggers = &(((*$inst) as Commit).4: "
                        "Vec<TriggerIdWithKind>); $key = Addr::absolute_addr(copy $src)")
    p.call("$keyRef = &$key; $otherKey = Addr::absolute_addr(copy $dst)")
    p.call("$_a = &$otherKey; $different = <Abs as PartialEq>::%compare(move $keyRef, move $_a)")
    p.block("switchInt(move $different) -> [0: @_next, otherwise: @blockBoth];")
    p.call("$empty = Vec::<TriggerIdWithKind>::is_empty(copy $triggers)")
    p.block("switchInt(move $empty) -> [0: @blockBoth, otherwise: @_next];")
    p.call("$dynamic = SIROffset::is_dynamic(copy $offset)")
    p.block("switchInt(move $dynamic) -> [0: @_next, otherwise: @blockBoth];")

    # Keep the dense and sparse protocols separate.
    p.block("$_a = copy ((*$src).0: u32); $_b = copy ((*$dst).0: u32); $tags = (move $_a, move $_b); "
            "switchInt(copy ($tags.0: u32)) -> [0: @seed, 1: @destination, 2: @sparseTarget, otherwise: "
            "@reject];")
    p.at("blockBoth").call("$_a = &mut $blocked; $_b = Objects::insert(move $_a, copy $key)")
    p.call("$badMap = &mut $blocked; $badKey = Addr::absolute_addr(copy $dst)")
    p.call("$_a = Objects::insert(move $badMap, move $badKey)")
    p.block("goto -> @nextInst;")
    p.at("reject").call("$_a = &mut $blocked; $_b = Objects::insert(move $_a, copy $key)")
    p.block("goto -> @nextInst;")
    p.at("seed").block("switchInt(copy ($tags.1: u32)) -> [%seedKind: @_next, otherwise: @reject];")
    p.call("$_a = &mut $dense; $_b = Objects::insert(move $_a, copy $key)")
    p.block("goto -> @nextInst;")
    p.at("destination").block("switchInt(copy ($tags.1: u32)) -> [%publishKind: @_next, otherwise: @reject];")
    p.call("$_a = &mut $dense; $_b = Objects::insert(move $_a, copy $key)")
    p.call("$_a = &mut $stable; $_b = copy (*$dst); $_c = Targets::insert(move $_a, copy $key, move $_b)")
    p.block("goto -> @nextInst;")
    p.at("sparseTarget").block("switchInt(copy ($tags.1: u32)) -> [%flushKind: @_next, otherwise: @reject];")
    p.block("switchInt(copy _2) -> [0: @_next, otherwise: @reject];")
    p.block("$_a = discriminant((*$offset)); switchInt(move $_a) -> [0: @_next, otherwise: @nonzero];")
    p.block("switchInt(copy (((*$offset) as Static).0: usize)) -> [%flushOffset: @_next, otherwise: @nonzero];")
    p.block("$flush = const true; goto -> @testFlush;")
    p.at("nonzero").block("$flush = const false; goto -> @testFlush;")
    p.at("testFlush").block("switchInt(move $flush) -> [0: @reject, otherwise: @_next];")
    p.call("$_a = &mut $sparse; $_b = copy (*$dst); $_c = Targets::insert(move $_a, copy $key, move $_b)")
    p.block("goto -> @nextInst;")
    p.at("addDense").call("$markDense = &mut $dense; $loadKey = Addr::absolute_addr(copy $denseLoad)")
    p.call("$_a = Objects::insert(move $markDense, move $loadKey)")
    p.block("goto -> @nextInst;")
    p.at("readSparse").block("$sparseLoad = &(((*$inst) as Load).1: Addr); $_a = &$sparseLoad; $_b = no_retag "
                             "copy (*$_a); $_c = copy ((*$_b).0: u32); $_d = Eq(move $_c, const "
                             "%sparseReadKind); switchInt(move $_d) -> [0: @call, otherwise: @_next];")
    p.call("$loadMap = &mut $blocked; $blockedKey = Addr::absolute_addr(copy $sparseLoad)")
    p.call("$_a = Objects::insert(move $loadMap, move $blockedKey)")
    p.block("goto -> @nextInst;")
    p.at("blockStore").call("$_a = &mut $blocked; $_b = Objects::insert(move $_a, copy $storeKey)")
    p.block("goto -> @nextInst;")
    p.at("storeDense").call("$_a = &mut $dense; $_b = Objects::insert(move $_a, copy $storeKey)")
    p.block("goto -> @nextInst;")
    p.at("storeSparse").block("$_a = copy ((*$dstAddr).0: u32); $_b = Eq(move $_a, const %sparseStoreKind); "
                              "switchInt(move $_b) -> [0: @nextInst, otherwise: @_next];")
    p.call("$_a = &mut $sparseStores; $_b = Objects::insert(move $_a, copy $storeKey)")
    p.block("goto -> @nextInst;")
    p.at("blockWrites").call("$_a = copy (($callEffects as Some).0: &CallEffects<Addr>); $writesMap = &mut "
                             "$blocked; $_b = &((*$_a).1: Vec<Addr>); $writes = <Vec<Addr> as "
                             "Deref>::deref(move $_b)")
    p.call("$slice = core::slice::<impl [Addr]>::iter(copy $writes)")
    p.call("$keys = <Iter<'_, Addr> as Iterator>::map::<Abs, Closure>(move $slice, const ZeroSized: Closure)")
    p.call("$_a = <Objects as Extend<Abs>>::extend::<Map<Iter<'_, Addr>, Closure>>(move $writesMap, move $keys)")
    p.block("goto -> @nextInst;")
    p.at("analyze").call("$_a = &(*_1); $hazards = direct_stable_store_hazards(move $_a)")
    p.call("$_a = &mut $stable; $_b = &$hazards; $_c = Closure { unsafe_after_store: move $_b }; $_d = "
           "Targets::retain::<Closure>(move $_a, move $_c)")
    p.call("$_a = &mut $sparse; $_b = &$hazards; $_c = Closure { unsafe_after_store: move $_b }; $_d = "
           "Targets::retain::<Closure>(move $_a, move $_c)")
    p.call("$_a = &$stable; $denseEmpty = Targets::is_empty(move $_a)")
    p.block("switchInt(move $denseEmpty) -> [0: @_next, otherwise: @remaining];")
    p.call("$_a = &(*_1); $undefined = uninitialized_working_observations(move $_a)")
    p.call("$_a = &mut $stable; $_b = &$undefined; $_c = Closure { undefined: move $_b }; $_d = "
           "Targets::retain::<Closure>(move $_a, move $_c)")
    p.block("drop($undefined) -> [return: @remaining, unwind: @_cleanup];")
    p.at("remaining").call("$_a = &$stable; $denseDone = Targets::is_empty(move $_a)")
    p.block("switchInt(move $denseDone) -> [0: @rewrite, otherwise: @_next];")
    p.call("$_a = &$sparse; $sparseDone = Targets::is_empty(move $_a)")
    p.block("switchInt(move $sparseDone) -> [0: @rewrite, otherwise: @_next];")
    p.block("_0 = const (); drop($hazards) -> [return: @cleanup, unwind: @_cleanup];")

    # Visit every block a second time with the final target maps.
    p.at("rewrite").call("$_a = &mut ((*_1).1: Graph); $mutable = Graph::values_mut(move $_a)")
    p.call("$targets = <WriteBlocks as IntoIterator>::into_iter(move $mutable)")
    p.block("$cursor = move $targets; goto -> @nextBlock;")
    p.at("nextBlock").call("$_a = &mut $cursor; $item = <WriteBlocks as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($item); switchInt(move $_a) -> [0: @done, 1: @retain, otherwise: @bad];")
    p.at("retain").call("$_a = move (($item as Some).0: &mut Block); $_b = &mut ((*$_a).2: Vec<Inst>); $_c = "
                        "&$stable; $_d = &$sparse; $_e = Closure { stable_addrs: move $_c, sparse_stable_addrs: "
                        "move $_d }; $_f = Vec::<Inst>::retain_mut::<Closure>(move $_b, move $_e)")
    p.block("goto -> @nextBlock;")
    p.at("done").call("_0 = const (); drop($hazards)")
    p.call("drop($sparse)")
    p.call("drop($stable)")
    p.call("drop($sparseStores)")
    p.call("drop($dense)")
    p.block("drop($blocked) -> [return: @exit, unwind continue];")
    p.at("cleanup").call("drop($sparse)")
    p.call("drop($stable)")
    p.call("drop($sparseStores)")
    p.call("drop($dense)")
    p.block("drop($blocked) -> [return: @exit, unwind continue];")
    p.at("exit").block("return;")
    inventory = complete(p)

    p = reader(text, SCAN)
    p.block("_0 = &((*_2).2: Vec<Inst>); return;")
    complete(p)

    p = reader(text, OPAQUE)
    p.normal("$unknown = effects::<impl Inst>::accesses_unknown_state(copy _2)")
    p.block("switchInt(move $unknown) -> [0: @test, otherwise: @stop];")
    p.at("stop").block("_0 = const true; goto -> @done;")
    p.at("test").normal("$call = effects::<impl Inst>::call_effects(copy _2)")
    p.block("_0 = Option::<&CallEffects<Addr>>::is_some_and::<Closure>(move $call, const ZeroSized: Closure) -> "
            "[return: @done, unwind continue];")
    p.at("done").block("return;")
    complete(p)

    p = reader(text, CALL)
    p.normal("$_a = &((*_2).0: Vec<Addr>); $reads = <Vec<Addr> as Deref>::deref(move $_a)")
    p.normal("$targets = core::slice::<impl [Addr]>::iter(copy $reads)")
    p.normal("$_a = &((*_2).1: Vec<Addr>); $both = <Iter<'_, Addr> as Iterator>::chain::<&Vec<Addr>>(move "
             "$targets, move $_a)")
    p.normal("$_a = &mut $both; _0 = <Chain<Iter<'_, Addr>, Iter<'_, Addr>> as Iterator>::any::<Closure>(move "
             "$_a, const ZeroSized: Closure)")
    p.block("return;")
    complete(p)

    p = reader(text, ADDRESS)
    p.block("$_a = copy ((*_2).0: u32); _0 = %cmp(move $_a, const %allowed); return;")
    address = complete(p)

    p = reader(text, ITEMS)
    p.block("_0 = &((*_2).2: Vec<Inst>); return;")
    complete(p)

    p = reader(text, KEY)
    p.normal("_0 = Addr::absolute_addr(copy _2)")
    p.block("return;")
    complete(p)

    p = reader(text, DENSE)
    p.normal("$_a = no_retag copy ((*_1).0: &Objects); $blocked = Objects::contains::<Abs>(copy $_a, copy _2)")
    p.block("switchInt(move $blocked) -> [0: @_next, otherwise: @no];")
    p.normal("$_a = no_retag copy ((*_1).1: &Objects); $mixed = Objects::contains::<Abs>(copy $_a, copy _2)")
    p.block("switchInt(move $mixed) -> [0: @_next, otherwise: @no];")
    p.normal("$_a = no_retag copy ((*_1).2: &Targets); $sparse = Targets::contains_key::<Abs>(copy $_a, copy _2)")
    p.block("_0 = Not(move $sparse); goto -> @done;")
    p.at("no").block("_0 = const false; goto -> @done;")
    p.at("done").block("return;")
    complete(p)

    p = reader(text, SPARSE)
    p.normal("$_a = no_retag copy ((*_1).0: &Objects); $blocked = Objects::contains::<Abs>(copy $_a, copy _2)")
    p.block("switchInt(move $blocked) -> [0: @_next, otherwise: @no];")
    p.normal("$_a = no_retag copy ((*_1).1: &Objects); $dense = Objects::contains::<Abs>(copy $_a, copy _2)")
    p.block("switchInt(move $dense) -> [0: @_next, otherwise: @no];")
    p.block("$_a = no_retag copy ((*_1).2: &Objects); _0 = Objects::contains::<Abs>(copy $_a, copy _2) -> "
            "[return: @done, unwind continue];")
    p.at("no").block("_0 = const false; goto -> @done;")
    p.at("done").block("return;")
    complete(p)

    p = reader(text, OLD)
    p.normal("$_a = no_retag copy ((*_1).0: &Hazards); $_b = copy (*_2); $old = "
             "DirectStableStoreHazards::contains_addr(copy $_a, move $_b)")
    p.block("_0 = Not(move $old); return;")
    complete(p)

    p = reader(text, SPARSE_OLD)
    p.normal("$_a = no_retag copy ((*_1).0: &Hazards); $_b = copy (*_2); $old = "
             "DirectStableStoreHazards::contains_addr(copy $_a, move $_b)")
    p.block("_0 = Not(move $old); return;")
    complete(p)

    p = reader(text, UNDEFINED)
    p.normal("$_a = no_retag copy ((*_1).0: &Hazards); $_b = copy (*_2); $undefined = "
             "DirectStableStoreHazards::contains_addr(copy $_a, move $_b)")
    defined = "!" if "Not(" in p.graph[p.label] else ""
    value = "Not(move $undefined)" if defined else "move $undefined"
    p.block("_0 = " + value + "; return;")
    complete(p)

    p = reader(text, EDIT)
    p.block("$_a = discriminant((*_2)); switchInt(move $_a) -> [3: @load, 4: @store, 5: @commit, otherwise: "
            "@keep];")
    p.at("keep").block("_0 = const true; goto -> @done;")
    p.at("store").block("$storeAddr = &mut (((*_2) as Store).0: Addr); $_a = &$storeAddr; $_b = no_retag copy "
                        "(*$_a); $_c = copy ((*$_b).0: u32); $_d = Eq(move $_c, const WORKING_REGION); "
                        "switchInt(move $_d) -> [0: @testSparse, otherwise: @redirectStore];")
    p.at("load").block("$loadAddr = &mut (((*_2) as Load).1: Addr); $_a = &$loadAddr; $_b = no_retag copy "
                       "(*$_a); $_c = copy ((*$_b).0: u32); $_d = Eq(move $_c, const WORKING_REGION); "
                       "switchInt(move $_d) -> [0: @keep, otherwise: @_next];")
    p.normal("$_a = &(*$loadAddr); $loadKey = Addr::absolute_addr(move $_a)")
    p.normal("$_a = no_retag copy ((*_1).0: &Targets); $_b = &$loadKey; $readTo = Targets::get::<Abs>(copy $_a, "
             "copy $_b)")
    p.block("$_a = discriminant($readTo); switchInt(move $_a) -> [1: @redirectLoad, 0: @keepLoad, otherwise: "
            "@bad];")
    p.at("commit").block("$src = &mut (((*_2) as Commit).0: Addr); $dst = &mut (((*_2) as Commit).1: Addr); $_a "
                         "= copy ((*$src).0: u32); $_b = Eq(move $_a, const STABLE_REGION); switchInt(move $_b) "
                         "-> [0: @tryPublish, otherwise: @_next];")
    p.block("$_a = copy ((*$dst).0: u32); $_b = Eq(move $_a, const WORKING_REGION); switchInt(move $_b) -> [0: "
            "@tryPublish, otherwise: @_next];")
    p.normal("$_a = &(*$src); $seedKey = Addr::absolute_addr(move $_a)")
    p.normal("$_a = no_retag copy ((*_1).0: &Targets); $_b = &$seedKey; $seed = "
             "Targets::contains_key::<Abs>(copy $_a, copy $_b)")
    p.block("switchInt(move $seed) -> [0: @tryPublish, otherwise: @_next];")
    p.block("_0 = const %keepSeed; goto -> @done;")
    p.at("tryPublish").block("$_a = copy ((*$src).0: u32); $_b = Eq(move $_a, const WORKING_REGION); "
                             "switchInt(move $_b) -> [0: @tryFlush, otherwise: @_next];")
    p.block("$_a = copy ((*$dst).0: u32); $_b = Eq(move $_a, const STABLE_REGION); switchInt(move $_b) -> [0: "
            "@tryFlush, otherwise: @_next];")
    p.normal("$_a = &(*$src); $publishKey = Addr::absolute_addr(move $_a)")
    p.normal("$_a = no_retag copy ((*_1).0: &Targets); $_b = &$publishKey; $publish = "
             "Targets::contains_key::<Abs>(copy $_a, copy $_b)")
    p.block("switchInt(move $publish) -> [0: @tryFlush, otherwise: @_next];")
    p.block("_0 = const %keepPublish; goto -> @done;")
    p.at("tryFlush").block("$_a = copy ((*$src).0: u32); $_b = Eq(move $_a, const SPARSE_WORKING_REGION); "
                           "switchInt(move $_b) -> [0: @keepCommit, otherwise: @_next];")
    p.block("$_a = copy ((*$dst).0: u32); $_b = Eq(move $_a, const STABLE_REGION); switchInt(move $_b) -> [0: "
            "@keepCommit, otherwise: @_next];")
    p.normal("$_a = &(*$src); $flushKey = Addr::absolute_addr(move $_a)")
    p.normal("$_a = no_retag copy ((*_1).1: &Targets); $_b = &$flushKey; $flush = "
             "Targets::contains_key::<Abs>(copy $_a, copy $_b)")
    p.block("switchInt(move $flush) -> [0: @keepCommit, otherwise: @_next];")
    p.block("_0 = const %keepFlush; goto -> @done;")
    p.at("keepCommit").block("_0 = const true; goto -> @done;")
    p.at("redirectLoad").block("$_a = copy (($readTo as Some).0: &Addr); $_b = copy (*$_a); (*$loadAddr) = move "
                               "$_b; goto -> @keepLoad;")
    p.at("keepLoad").block("_0 = const true; goto -> @done;")
    p.at("redirectStore").normal("$_a = &(*$storeAddr); $destKey = Addr::absolute_addr(move $_a)")
    p.normal("$_a = no_retag copy ((*_1).0: &Targets); $_b = &$destKey; $writeTo = Targets::get::<Abs>(copy "
             "$_a, copy $_b)")
    p.block("$_a = discriminant($writeTo); switchInt(move $_a) -> [1: @changeStore, 0: @keepStore, otherwise: "
            "@bad];")
    p.at("testSparse").block("$sparseAddress = &mut (((*_2) as Store).0: Addr); $_a = &$sparseAddress; $_b = "
                             "no_retag copy (*$_a); $_c = copy ((*$_b).0: u32); $_d = Eq(move $_c, const "
                             "%redirectKind); switchInt(move $_d) -> [0: @keep, otherwise: @_next];")
    p.normal("$_a = &(*$sparseAddress); $sparseKey = Addr::absolute_addr(move $_a)")
    p.normal("$_a = no_retag copy ((*_1).1: &Targets); $_b = &$sparseKey; $sparseTarget = "
             "Targets::get::<Abs>(copy $_a, copy $_b)")
    p.block("$_a = discriminant($sparseTarget); switchInt(move $_a) -> [1: @changeSparse, 0: @keepSparse, "
            "otherwise: @bad];")
    p.at("changeStore").block("$_a = copy (($writeTo as Some).0: &Addr); $_b = copy (*$_a); (*$storeAddr) = "
                              "move $_b; goto -> @keepStore;")
    p.at("keepStore").block("_0 = const true; goto -> @done;")
    p.at("changeSparse").block("$_a = copy (($sparseTarget as Some).0: &Addr); $_b = copy (*$_a); "
                               "(*$sparseAddress) = move $_b; goto -> @keepSparse;")
    p.at("keepSparse").block("_0 = const %keepSparseStore; goto -> @done;")
    p.at("done").block("return;")
    p.at("bad").block("unreachable;")
    edit = complete(p)

    regions = {"0": "STABLE_REGION", "1": "WORKING_REGION", "2": "SPARSE_WORKING_REGION"}
    if not inventory["flushOffset"].isdigit():
        raise ValueError("non-numeric sparse publication offset")
    return (entry["partial"], {"Ne": "!=", "Eq": "=="}[address["cmp"]], address["allowed"],
            {"ne": "!=", "eq": "=="}[inventory["compare"]], regions[inventory["seedKind"]],
            regions[inventory["publishKind"]], regions[inventory["flushKind"]], inventory["flushOffset"],
            inventory["readKind"], inventory["sparseReadKind"], inventory["stableStoreKind"],
            inventory["denseStoreKind"], inventory["sparseStoreKind"], defined, edit["keepSeed"],
            edit["keepPublish"], edit["keepFlush"], edit["redirectKind"], edit["keepSparseStore"])


def emit(data):
    (partial, cmp, allowed, compare, seed, publish, flush, offset, load, read, stable,
     working, sparse, defined, keep_seed, keep_publish, keep_flush, redirected, retain) = data
    region = {"STABLE_REGION": "stable", "WORKING_REGION": "working", "SPARSE_WORKING_REGION": "sparse"}
    return f"""
namespace Optimizer.Projected.Working
open Lanes.Edit (Region)

def partialEvent := {partial}
def forbidden (r : Region) := r {cmp} .{region[allowed]}
def foreign (a b : Nat) := a {compare} b
def seed (d : Region) := d == .{region[seed]}
def publish (d : Region) := d == .{region[publish]}
def flush (d : Region) := d == .{region[flush]}
def atStart (k : Nat) := k == {offset}
def denseRead (a : Region) := a == .{region[load]}
def sparseRead (a : Region) := a == .{region[read]}
def publicWrite (a : Region) := a == .{region[stable]}
def denseWrite (a : Region) := a == .{region[working]}
def sparseWrite (a : Region) := a == .{region[sparse]}
def denseTarget (blocked sparseStore sparseTarget : Bool) :=
  !blocked && !sparseStore && !sparseTarget
def sparseTarget (blocked dense sparseStore : Bool) :=
  !blocked && !dense && sparseStore
def eligible (old uninitialized : Bool) := !old && {defined}uninitialized
def keepSeed := {keep_seed}
def keepPublish := {keep_publish}
def keepFlush := {keep_flush}
def redirectSparse (a : Region) := a == .{region[redirected]}
def keepStore := {retain}

theorem working_full : partialEvent = false := by decide
theorem working_call : forbidden .rest := by decide
theorem working_allowed : forbidden .stable != forbidden .rest := by decide
theorem working_foreign : foreign 17 18 := by decide
theorem working_seed : seed .working := by decide
theorem working_publish : publish .stable := by decide
theorem working_flush : flush .stable := by decide
theorem working_start : atStart 0 := by decide
theorem working_read : denseRead .working := by decide
theorem working_sparse_read : sparseRead .sparse := by decide
theorem working_public : publicWrite .stable := by decide
theorem working_write : denseWrite .working := by decide
theorem working_sparse_write : sparseWrite .sparse := by decide
theorem working_eligible (old undef : Bool) : eligible old undef = canRedirect old undef := by rfl
theorem working_keep_seed : keepSeed = keepCopy true true := by rfl
theorem working_keep_publish : keepPublish = keepCopy false true := by rfl
theorem working_remove : keepFlush = false := by decide
theorem working_redirect : redirectSparse .sparse := by decide
theorem working_retain : keepStore := by decide
#print axioms working_full
#print axioms working_call
#print axioms working_allowed
#print axioms working_foreign
#print axioms working_seed
#print axioms working_publish
#print axioms working_flush
#print axioms working_start
#print axioms working_read
#print axioms working_sparse_read
#print axioms working_public
#print axioms working_write
#print axioms working_sparse_write
#print axioms working_eligible
#print axioms working_keep_seed
#print axioms working_keep_publish
#print axioms working_remove
#print axioms working_redirect
#print axioms working_retain
end Optimizer.Projected.Working
"""
