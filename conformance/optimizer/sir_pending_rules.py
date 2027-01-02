"""Extract the event-wide observation scan and stable pending-store sort."""

import re

from typed_rules import PathReader, blocks, match

RUN = "schedule_pending_writes"
OBSERVE = RUN + "::{closure#2}"
KEY = RUN + "::{closure#5}"


def from_source(_function, one, path):
    body = one(r"(?ms)^pub\(crate\)\s+fn\s+schedule_pending_writes\(.*?^\}", path.read_text())
    expected = """
pub(crate) fn schedule_pending_writes(units: &mut [ExecutionUnit<RegionedAbsoluteAddr>]) {
    let mut observed = crate::HashSet::default();
    for inst in units
        .iter()
        .flat_map(|u| u.blocks.values())
        .flat_map(|b| &b.instructions)
    {
        if plain_publication(inst).is_some() {
            continue;
        }
        let Some(reads) = inst.state_reads().objects() else {
            return;
        };
        observed.extend(
            reads
                .filter(|a| a.region TRACK WORKING_REGION)
                .map(|a| a.absolute_addr()),
        );
    }
    for block in units.iter_mut().flat_map(|u| u.blocks.values_mut()) {
        let mut publications = crate::HashSet::default();
        let mut last_read = HashMap::default();
        let mut moved = HashMap::default();
        for (index, inst) in block.instructions.iter().enumerate().rev() {
            if let Some((_, dst, _, _)) = plain_publication(inst) {
                let target = dst.absolute_addr();
                if IGNORE observed.contains(&target) {
                    publications.insert(target);
                }
                last_read.remove(&target);
                continue;
            }
            match inst {
                SIRInstruction::Load(_, addr, SIROffset::Static(_), _)
                    if addr.region READ STABLE_REGION =>
                {
                    let target = addr.absolute_addr();
                    if ACTIVE publications.contains(&target) {
                        last_read.entry(target).or_insert(index);
                    }
                }
                SIRInstruction::Store(addr, SIROffset::Static(_), _, _, triggers, sites)
                    if addr.region WRITE WORKING_REGION && TRIGGERS triggers.is_empty() && SITES sites.is_empty() =>
                {
                    if let Some(&last) = last_read.get(&addr.absolute_addr()) {
                        moved.insert(index, last);
                    }
                }
                _ if PURE inst.is_pure() => {}
                _ => {
                    last_read.clear();
                    publications.clear();
                }
            }
        }
        if !moved.is_empty() {
            let mut ordered: Vec<_> = std::mem::take(&mut block.instructions)
                .into_iter()
                .enumerate()
                .collect();
            ordered.sort_by_key(|(index, _)| match moved.get(index) {
                Some(&last) => (last, MOVED),
                None => (*index, STILL),
            });
            block.instructions = ordered.into_iter().map(|(_, inst)| inst).collect();
        }
    }
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    for name in ("TRACK", "READ", "WRITE"):
        pattern = pattern.replace(name, "([!=]=)")
    for name in ("IGNORE", "ACTIVE", "TRIGGERS", "SITES", "PURE"):
        pattern = pattern.replace(name, "(!?)")
    for name in ("MOVED", "STILL"):
        pattern = pattern.replace(name, "(true|false)")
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
        ):
            line = line.replace(old, new)
        return re.sub(r"\{closure@crates/celox-sir-opt/src/optimizer/passes/memory/commit_ops\.rs:\d+:\d+: \d+:\d+\}",
                      "Closure", line)

    return PathReader({k: normalize(v) for k, v in blocks(text, name).items()})


def complete(p):
    if p.seen != p.graph.keys():
        raise ValueError("unaccounted pending-write blocks")
    return p.bound


def gate(p, flag, alternative, marker, *, inverse=False):
    pattern = f"switchInt(move ${flag}) -> [0: @_no, otherwise: @_yes];"
    branch = match(p.graph[p.label], pattern, **p.bound)
    negative = marker in p.graph[branch["_no"]]
    no, yes = ("_next", alternative) if negative else (alternative, "_next")
    p.block(f"switchInt(move ${flag}) -> [0: @{no}, otherwise: @{yes}];")
    return "!" if negative != inverse else ""


def scan(text):
    p = reader(text, RUN)

    # Collect WORKING observations over the entire event
    p.normal("$dropOrder = const false; $observed = <Objects as Default>::default()")
    p.call("$_a = &(*_1); $units = core::slice::<impl [EU]>::iter(move $_a)")
    p.call("$blocks = <Units as Iterator>::flat_map::<Blocks, Closure>(move $units, const ZeroSized: Closure)")
    p.call("$instructions = <FlatMap<Units, Blocks, Closure> as Iterator>::flat_map::<&Vec<Inst>, Closure>(move "
           "$blocks, const ZeroSized: Closure)")
    p.call("$allInst = <FlatMap<FlatMap<Units, Blocks, Closure>, &Vec<Inst>, Closure> as "
           "IntoIterator>::into_iter(move $instructions)")
    p.block("$scan = move $allInst; goto -> @nextInst;")
    p.at("nextInst").call("$_a = &mut $scan; $current = <FlatMap<FlatMap<Units, Blocks, Closure>, &Vec<Inst>, "
                          "Closure> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($current); switchInt(move $_a) -> [0: @transform, 1: @readInst, otherwise: "
            "@impossible];")
    p.at("impossible").block("unreachable;")
    p.at("readInst").call("$src = copy (($current as Some).0: &Inst); $plain = plain_publication(copy $src)")
    p.call("$_a = &$plain; $isPlain = Option::<(Addr, Addr, usize, usize)>::is_some(move $_a)")
    p.block("switchInt(move $isPlain) -> [0: @_next, otherwise: @nextInst];")
    p.call("$access = effects::<impl Inst>::state_reads(copy $src)")
    p.call("$objects = StateAccess::<'_, Addr>::objects(move $access)")
    p.block("$_a = discriminant($objects); switchInt(move $_a) -> [1: @inspect, 0: @abandon, otherwise: "
            "@impossible];")

    # Traverse the mutable blocks only after the read scan
    p.at("transform").call("$mutable = core::slice::<impl [EU]>::iter_mut(copy _1)")
    p.call("$rows = <WriteUnits as Iterator>::flat_map::<WriteBlocks, Closure>(move $mutable, const ZeroSized: "
           "Closure)")
    p.call("$items = <FlatMap<WriteUnits, WriteBlocks, Closure> as IntoIterator>::into_iter(move $rows)")
    p.block("$blockLoop = move $items; goto -> @nextBlock;")
    p.at("inspect").call("$_a = move (($objects as Some).0: Chain<std::option::IntoIter<&Addr>, Iter<'_, "
                         "Addr>>); $destination = &mut $observed; $filtered = "
                         "<Chain<std::option::IntoIter<&Addr>, Iter<'_, Addr>> as "
                         "Iterator>::filter::<Closure>(copy $_a, const ZeroSized: Closure)")
    p.call("$addresses = <Filter<Chain<std::option::IntoIter<&Addr>, Iter<'_, Addr>>, Closure> as "
           "Iterator>::map::<Abs, Closure>(move $filtered, const ZeroSized: Closure)")
    p.call("$_a = <Objects as Extend<Abs>>::extend::<Map<Filter<Chain<std::option::IntoIter<&Addr>, Iter<'_, "
           "Addr>>, Closure>, Closure>>(move $destination, move $addresses)")
    p.block("goto -> @nextInst;")
    p.at("abandon").block("_0 = const (); drop($observed) -> [return: @finish, unwind continue];")
    p.at("nextBlock").call("$_a = &mut $blockLoop; $entry = <FlatMap<WriteUnits, WriteBlocks, Closure> as "
                           "Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($entry); switchInt(move $_a) -> [0: @done, 1: @oneBlock, otherwise: "
            "@impossible];")

    # Each block gets its own reverse scan and three initially empty tables
    p.at("oneBlock").call("$block = move (($entry as Some).0: &mut Block); $publications = <Objects as "
                          "Default>::default()")
    p.call("$lastRead = <Reads as Default>::default()")
    p.call("$moved = <Moves as Default>::default()")
    p.call("$_a = &((*$block).2: Vec<Inst>); $slice = <Vec<Inst> as Deref>::deref(move $_a)")
    p.call("$iter = core::slice::<impl [Inst]>::iter(copy $slice)")
    p.call("$enumerated = <Iter<'_, Inst> as Iterator>::enumerate(move $iter)")
    p.call("$reversed = <Enumerate<Iter<'_, Inst>> as Iterator>::rev(move $enumerated)")
    p.call("$backwards = <Rev<Enumerate<Iter<'_, Inst>>> as IntoIterator>::into_iter(move $reversed)")
    p.block("$cursor = move $backwards; goto -> @scanBack;")
    p.at("done").block("_0 = const (); drop($observed) -> [return: @finish, unwind continue];")
    p.at("scanBack").call("$_a = &mut $cursor; $pair = <Rev<Enumerate<Iter<'_, Inst>>> as Iterator>::next(copy "
                          "$_a)")
    p.block("$_a = discriminant($pair); switchInt(move $_a) -> [0: @sort, 1: @readNext, otherwise: @impossible];")
    p.at("readNext").call("$index = copy ((($pair as Some).0: (usize, &Inst)).0: usize); $inst = copy ((($pair "
                          "as Some).0: (usize, &Inst)).1: &Inst); $pub = plain_publication(copy $inst)")
    p.block("$_a = discriminant($pub); switchInt(move $_a) -> [1: @publication, 0: @dispatch, otherwise: "
            "@impossible];")

    # Use stable sort and replace only the instruction vector
    p.at("sort").call("$_a = &$moved; $empty = HashMap::<usize, usize, H>::is_empty(move $_a)")
    p.block("switchInt(move $empty) -> [0: @_next, otherwise: @endBlock];")
    p.call("$_a = &mut ((*$block).2: Vec<Inst>); $taken = std::mem::take::<Vec<Inst>>(copy $_a)")
    p.call("$original = <Vec<Inst> as IntoIterator>::into_iter(move $taken)")
    p.call("$pairs = <IntoIter<Inst> as Iterator>::enumerate(move $original)")
    p.call("$ordered = <Enumerate<IntoIter<Inst>> as Iterator>::collect::<Vec<(usize, Inst)>>(move $pairs)")
    p.call("$dropOrder = const true; $_a = &mut $ordered; $sortable = <Vec<(usize, Inst)> as "
           "DerefMut>::deref_mut(move $_a)")
    p.call("$_a = &$moved; $_b = Closure { moved: move $_a }; $_c = <impl [(usize, "
           "Inst)]>::sort_by_key::<(usize, bool), Closure>(copy $sortable, move $_b)")
    p.call("$dropOrder = const false; $_a = move $ordered; $sorted = <Vec<(usize, Inst)> as "
           "IntoIterator>::into_iter(move $_a)")
    p.call("$intoInst = <IntoIter<(usize, Inst)> as Iterator>::map::<Inst, Closure>(move $sorted, const "
           "ZeroSized: Closure)")
    p.call("$result = <Map<IntoIter<(usize, Inst)>, Closure> as Iterator>::collect::<Vec<Inst>>(move $intoInst)")
    p.call("drop(((*$block).2: Vec<Inst>))")
    p.block("((*$block).2: Vec<Inst>) = move $result; $dropOrder = const false; goto -> @endBlock;")

    # Only unobserved plain publications enable motion
    p.at("publication").call("$_a = copy ((($pub as Some).0: (Addr, Addr, usize, usize)).1: Addr); $_b = &$_a; "
                             "$target = Addr::absolute_addr(move $_b)")
    p.call("$_a = &$observed; $_b = &$target; $seen = HashSet::<Abs, H>::contains::<Abs>(move $_a, copy $_b)")
    seen = gate(p, "seen", "remove", "::insert(")
    p.call("$_a = &mut $publications; $_b = HashSet::<Abs, H>::insert(move $_a, copy $target)")
    p.block("goto -> @remove;")
    p.at("remove").call("$_a = &mut $lastRead; $_b = &$target; $_c = HashMap::<Abs, usize, "
                        "H>::remove::<Abs>(move $_a, copy $_b)")
    p.block("goto -> @scanBack;")

    # Static load or working store, otherwise purity is the barrier
    p.at("dispatch").block("$_a = discriminant((*$inst)); switchInt(move $_a) -> [3: @load, 4: @store, "
                           "otherwise: @other];")
    p.at("load").block("$_a = discriminant((((*$inst) as Load).2: SIROffset)); switchInt(move $_a) -> [0: "
                       "@_next, otherwise: @other];")
    p.block("$stable = &(((*$inst) as Load).1: Addr); $_a = &$stable; $_b = no_retag copy (*$_a); $_c = copy "
            "((*$_b).0: u32); $_d = %readable(move $_c, const STABLE_REGION); switchInt(move $_d) -> [0: "
            "@other, otherwise: @_next];")
    p.call("$loadAddress = Addr::absolute_addr(copy $stable)")
    p.call("$_a = &$publications; $_b = &$loadAddress; $published = HashSet::<Abs, H>::contains::<Abs>(move "
           "$_a, copy $_b)")
    published = gate(p, "published", "scanBack", "::entry(")
    p.call("$_a = &mut $lastRead; $slot = HashMap::<Abs, usize, H>::entry(move $_a, copy $loadAddress)")
    p.call("$_a = hash_map::Entry::<'_, Abs, usize>::or_insert(move $slot, copy $index)")
    p.block("goto -> @scanBack;")
    p.at("store").block("$_a = discriminant((((*$inst) as Store).1: SIROffset)); switchInt(move $_a) -> [0: "
                        "@_next, otherwise: @other];")
    p.block("$working = &(((*$inst) as Store).0: Addr); $_a = &$working; $_b = &(((*$inst) as Store).4: "
            "Vec<TriggerIdWithKind>); $triggers = &$_b; $_c = &(((*$inst) as Store).5: Vec<u32>); $sites = "
            "&$_c; $_d = no_retag copy (*$_a); $_e = copy ((*$_d).0: u32); $_f = %writable(move $_e, const "
            "WORKING_REGION); switchInt(move $_f) -> [0: @other, otherwise: @_next];")
    p.call("$_a = no_retag copy (*$triggers); $noTriggers = Vec::<TriggerIdWithKind>::is_empty(copy $_a)")
    noTriggers = gate(p, "noTriggers", "other", "Vec::<u32>::is_empty(")
    p.call("$_a = no_retag copy (*$sites); $noSites = Vec::<u32>::is_empty(copy $_a)")
    noSites = gate(p, "noSites", "other", "::absolute_addr(")
    p.call("$reads = &$lastRead; $storeAddress = Addr::absolute_addr(copy $working)")
    p.call("$_a = &$storeAddress; $found = HashMap::<Abs, usize, H>::get::<Abs>(move $reads, copy $_a)")
    p.block("$_a = discriminant($found); switchInt(move $_a) -> [1: @remember, 0: @scanBack, otherwise: "
            "@impossible];")
    p.at("other").call("$pure = effects::<impl Inst>::is_pure(copy $inst)")
    pure = gate(p, "pure", "scanBack", "::clear(", inverse=True)
    p.call("$_a = &mut $lastRead; $_b = HashMap::<Abs, usize, H>::clear(move $_a)")
    p.call("$_a = &mut $publications; $_b = HashSet::<Abs, H>::clear(move $_a)")
    p.block("goto -> @scanBack;")
    p.at("remember").call("$_a = no_retag copy (($found as Some).0: &usize); $_b = copy (*$_a); $_c = &mut "
                          "$moved; $_d = HashMap::<usize, usize, H>::insert(move $_c, copy $index, copy $_b)")
    p.block("goto -> @scanBack;")
    p.at("endBlock").call("drop($moved)")
    p.call("drop($lastRead)")
    p.block("drop($publications) -> [return: @nextBlock, unwind: @_cleanup];")
    p.at("finish").block("return;")
    data = complete(p)
    eq = {"Eq": "==", "Ne": "!="}
    return (seen, eq[data["readable"]], published, eq[data["writable"]], noTriggers, noSites, pure)


def from_mir(text):
    p = reader(text, RUN + "::{closure#0}")
    p.normal("$_a = &((*_2).1: HashMap<BlockId, Block, H>); _0 = HashMap::<BlockId, Block, H>::values(move $_a)")
    p.block("return;")
    complete(p)
    p = reader(text, RUN + "::{closure#1}")
    p.block("_0 = &((*_2).2: Vec<Inst>); return;")
    complete(p)
    p = reader(text, OBSERVE)
    p.block("$_a = no_retag copy (*_2); $_b = copy ((*$_a).0: u32); _0 = %working(move $_b, const "
            "WORKING_REGION); return;")
    observed = complete(p)
    p = reader(text, RUN + "::{closure#3}")
    p.normal("_0 = Addr::absolute_addr(copy _2)")
    p.block("return;")
    complete(p)
    p = reader(text, RUN + "::{closure#4}")
    p.normal("$_a = &mut ((*_2).1: HashMap<BlockId, Block, H>); _0 = HashMap::<BlockId, Block, "
             "H>::values_mut(move $_a)")
    p.block("return;")
    complete(p)
    p = reader(text, KEY)
    p.normal("$index = &((*_2).0: usize); $_a = no_retag copy ((*_1).0: &Moves); $lookup = HashMap::<usize, "
             "usize, H>::get::<usize>(copy $_a, copy $index)")
    p.block("$_a = discriminant($lookup); switchInt(move $_a) -> [0: @unchanged, 1: @changed, otherwise: @dead];")
    p.at("dead").block("unreachable;")
    p.at("unchanged").block("$_a = copy (*$index); _0 = (move $_a, const %old); goto -> @exit;")
    p.at("changed").block("$_a = no_retag copy (($lookup as Some).0: &usize); $_b = copy (*$_a); _0 = (copy "
                          "$_b, const %new); goto -> @exit;")
    p.at("exit").block("return;")
    key = complete(p)
    p = reader(text, RUN + "::{closure#6}")
    p.block("_0 = move (_2.1: Inst); return;")
    complete(p)
    track = {"Eq": "==", "Ne": "!="}[observed["working"]]
    return track, *scan(text), key["new"], key["old"]


def emit(data):
    names = ("track", "unseen", "stable", "published", "working", "triggers", "sites", "pure")
    code = """
namespace Optimizer.Projected.Pending

"""
    for key, test in zip(names, data[:8], strict=True):
        expr = "!b" if test in ("!=", "!") else "b"
        expected = "!b" if key == "unseen" else "b"
        code += f"""def {key} (b : Bool) := {expr}
theorem pending_{key} (b : Bool) : {key} b = {expected} := by rfl
#print axioms pending_{key}

"""
    return code + f"""def key (index : Nat) (last : Option Nat) : Nat × Bool :=
  match last with
  | some i => (i,{data[8]})
  | none => (index,{data[9]})

theorem pending_moved (i j : Nat) : key i (some j) = (j,true) := by rfl
theorem pending_still (i : Nat) : key i none = (i,false) := by rfl
#print axioms pending_moved
#print axioms pending_still
end Optimizer.Projected.Pending
"""
