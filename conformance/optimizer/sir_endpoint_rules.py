"""Read the event-segment construction and the two binary searches."""

import re

from segment_rules import method
from typed_rules import PathReader, blocks

BUILD = "build_with_working_inputs"


def default(text):
    return method(text, "build")


def collect(text):
    return method(text, BUILD)


def locate(text):
    return method(text, "segment_range")


def from_source(_function, one, path):
    contents = path.read_text()
    source = "".join(one(rf"(?ms)^\x20{{4}}fn\s+{name}\(.*?^\x20{{4}}\}}", contents)
                     for name in ("build", BUILD, "segment_range"))
    expected = """
    fn build(eu: &ExecutionUnit<RegionedAbsoluteAddr>) -> Self {
        Self::build_with_working_inputs(eu, INPUTS)
    }

    fn build_with_working_inputs(eu: &ExecutionUnit<RegionedAbsoluteAddr>, inputs: bool) -> Self {
        let mut endpoints: HashMap<AbsoluteAddr, Vec<usize>> = HashMap::default();
        for block in eu.blocks.values() {
            for instruction in &block.instructions {
                match instruction {
                    SIRInstruction::Load(_, addr, offset, bits)
                        if inputs && addr.region == WORKING_REGION =>
                    {
                        let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                        endpoints
                            .entry(addr.absolute_addr())
                            .or_default()
                            .extend([start, end]);
                    }
                    SIRInstruction::Commit(src, dst, offset, bits, _)
                        if inputs
                            && src.region == STABLE_REGION
                            && dst.region == WORKING_REGION
                            && src.absolute_addr() == dst.absolute_addr() =>
                    {
                        let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                        endpoints
                            .entry(dst.absolute_addr())
                            .or_default()
                            .extend([start, end]);
                    }
                    SIRInstruction::Store(addr, offset, bits, _, _, _)
                        if addr.region == WORKING_REGION
                            || addr.region == SPARSE_WORKING_REGION =>
                    {
                        let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                        if start WRITE end {
                            endpoints
                                .entry(addr.absolute_addr())
                                .or_default()
                                .extend([start, end]);
                        }
                    }
                    SIRInstruction::Commit(src, dst, offset, bits, _)
                        if dst.region == STABLE_REGION
                            && (src.region == WORKING_REGION
                                || src.region == SPARSE_WORKING_REGION)
                            && src.absolute_addr() == dst.absolute_addr() =>
                    {
                        let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                        if start PUBLISH end {
                            endpoints
                                .entry(src.absolute_addr())
                                .or_default()
                                .extend([start, end]);
                        }
                    }
                    _ => {}
                }
            }
        }

        let mut addresses = endpoints.into_iter().collect::<Vec<_>>();
        addresses.sort_unstable_by_key(|(address, _)| *address);
        let mut by_addr = HashMap::default();
        let mut count = 0usize;
        for (address, mut points) in addresses {
            points.sort_unstable();
            points.dedup();
            if points.len() < MINIMUM {
                continue;
            }
            let base = count;
            count += points.len() - DELTA;
            by_addr.insert(address, (base, points));
        }
        Self { by_addr, count }
    }

    fn segment_range(
        &self,
        address: AbsoluteAddr,
        start: usize,
        end: usize,
    ) -> Option<std::ops::Range<usize>> {
        if start EMPTY end {
            return None;
        }
        let (base, endpoints) = self.by_addr.get(&address)?;
        let first = endpoints.binary_search(&FIRST).ok()?;
        let limit = endpoints.binary_search(&LAST).ok()?;
        Some((base + first)..(base + limit))
    }
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    pattern = pattern.replace("INPUTS", "(false|true)")
    for name in ("WRITE", "PUBLISH", "EMPTY"):
        pattern = pattern.replace(name, "([<>]=?)")
    for name in ("MINIMUM", "DELTA"):
        pattern = pattern.replace(name, r"(\d+)")
    for name in ("FIRST", "LAST"):
        pattern = pattern.replace(name, "(start|end)")
    return one("^" + pattern + "$", re.sub(r"\s+", "", source))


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
            ("std::result::", ""),
            ("std::convert::", ""),
            ("HashMap<Abs, Vec<usize>, H>", "Points"),
            ("HashMap::<Abs, Vec<usize>, H>", "Points"),
            ("HashMap<Abs, (usize, Vec<usize>), H>", "Layout"),
            ("HashMap::<Abs, (usize, Vec<usize>), H>", "Layout"),
            ("(Abs, Vec<usize>)", "Row"),
            ("(usize, Vec<usize>)", "Slice"),
            ("Vec<usize>", "Offsets"),
            ("Vec::<usize>", "Offsets"),
            ("std::option::Option", "Option"),
            ("std::mem::", ""),
            ("std::array::", ""),
        ):
            line = line.replace(old, new)
        return re.sub(r"\{closure@crates/celox-sir-opt/src/optimizer/passes/memory/commit_ops\.rs:\d+:\d+: \d+:\d+\}",
                      "Closure", line)

    return PathReader({k: normalize(v) for k, v in blocks(text, name).items()})


def complete(p):
    if p.seen != p.graph.keys():
        raise ValueError("unaccounted endpoint blocks")
    return p.bound


def from_mir(text):
    p = reader(text, default(text))
    p.normal("_0 = PendingSegments::build_with_working_inputs(copy _1, const %includeInputs)")
    p.block("return;")
    inputs = complete(p)["includeInputs"]
    p = reader(text, collect(text) + "::{closure#0}")
    p.block("$_a = &((*_2).0: Abs); _0 = copy (*$_a); return;")
    complete(p)
    p = reader(text, collect(text))

    # Collect endpoints, beginning with the optional working-input cases.
    p.normal("$dropPoints = const false; $dropRows = const false; $dropReturn = const false; $dropPoints = "
             "const true; $points = <Points as Default>::default()")
    p.call("$_a = &((*_1).1: HashMap<BlockId, Block, H>); $blockList = HashMap::<BlockId, Block, "
           "H>::values(move $_a)")
    p.call("$blocks = <Blocks as IntoIterator>::into_iter(move $blockList)")
    p.block("$cursor = move $blocks; goto -> @nextBlock;")
    p.at("nextBlock").call("$_a = &mut $cursor; $current = <Blocks as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($current); switchInt(move $_a) -> [0: @collect, 1: @enter, otherwise: "
            "@impossible];")
    p.at("impossible").block("unreachable;")
    p.at("enter").call("$_a = copy (($current as Some).0: &Block); $_b = &((*$_a).2: Vec<Inst>); $list = "
                       "<&Vec<Inst> as IntoIterator>::into_iter(move $_b)")
    p.block("$statements = move $list; goto -> @nextInst;")
    p.at("collect").call("$dropPoints = const false; $_a = move $points; $entries = <Points as "
                         "IntoIterator>::into_iter(move $_a)")
    p.call("$addresses = <hash_map::IntoIter<Abs, Offsets> as Iterator>::collect::<Vec<Row>>(move $entries)")
    p.call("$dropRows = const true; $_a = &mut $addresses; $mutable = <Vec<Row> as DerefMut>::deref_mut(move "
           "$_a)")
    p.call("$_a = core::slice::<impl [Row]>::sort_unstable_by_key::<Abs, Closure>(copy $mutable, const "
           "ZeroSized: Closure)")
    p.call("$byAddr = <Layout as Default>::default()")
    p.call("$count = const 0_usize; $dropRows = const false; $_a = move $addresses; $rows = <Vec<Row> as "
           "IntoIterator>::into_iter(move $_a)")
    p.block("$rowIter = move $rows; goto -> @nextAddress;")
    p.at("nextInst").call("$_a = &mut $statements; $item = <Iter<'_, Inst> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($item); switchInt(move $_a) -> [0: @nextBlock, 1: @classify, otherwise: "
            "@impossible];")
    p.at("classify").block("$inst = copy (($item as Some).0: &Inst); $_a = discriminant((*$inst)); "
                           "switchInt(move $_a) -> [3: @working, 4: @staged, 5: @initialize, otherwise: "
                           "@nextInst];")
    p.at("staged").block("$store = &(((*$inst) as Store).0: Addr); $storeRef = &$store; $storeOffset = "
                         "&(((*$inst) as Store).1: SIROffset); $_a = &$storeOffset; $storeBits = &(((*$inst) as "
                         "Store).2: usize); $_b = &$storeBits; $_c = no_retag copy (*$storeRef); $_d = copy "
                         "((*$_c).0: u32); $_e = Eq(move $_d, const WORKING_REGION); switchInt(move $_e) -> [0: "
                         "@_next, otherwise: @write];")
    p.block("$_a = no_retag copy (*$storeRef); $_b = copy ((*$_a).0: u32); $_c = Eq(move $_b, const "
            "SPARSE_WORKING_REGION); switchInt(move $_c) -> [0: @nextInst, otherwise: @write];")
    p.at("initialize").block("$_a = &(((*$inst) as Commit).0: Addr); $seedRef = &$_a; $seedDst = &(((*$inst) as "
                             "Commit).1: Addr); $destRef = &$seedDst; $seedOffset = &(((*$inst) as Commit).2: "
                             "SIROffset); $_b = &$seedOffset; $seedBits = &(((*$inst) as Commit).3: usize); $_c "
                             "= &$seedBits; switchInt(copy _2) -> [0: @publish, otherwise: @_next];")
    p.block("$_a = no_retag copy (*$seedRef); $_b = copy ((*$_a).0: u32); $_c = Eq(move $_b, const "
            "STABLE_REGION); switchInt(move $_c) -> [0: @publish, otherwise: @_next];")
    p.block("$_a = no_retag copy (*$destRef); $_b = copy ((*$_a).0: u32); $_c = Eq(move $_b, const "
            "WORKING_REGION); switchInt(move $_c) -> [0: @publish, otherwise: @_next];")
    p.call("$_a = no_retag copy (*$seedRef); $sourceKey = Addr::absolute_addr(copy $_a)")
    p.call("$sourceRef = &$sourceKey; $_a = no_retag copy (*$destRef); $destKey = Addr::absolute_addr(copy $_a)")
    p.call("$_a = &$destKey; $seedSame = <Abs as PartialEq>::eq(move $sourceRef, move $_a)")
    p.block("switchInt(move $seedSame) -> [0: @publish, otherwise: @_next];")
    p.call("$_a = &((*_1).2: HashMap<RegisterId, RegisterType, H>); $_b = copy (*$seedBits); $seedRange = "
           "instruction_range(copy $_a, copy $seedOffset, move $_b)")
    p.call("$seedStart = copy ($seedRange.0: usize); $seedEnd = copy ($seedRange.1: usize); $seedTable = &mut "
           "$points; $seedTarget = Addr::absolute_addr(copy $seedDst)")
    p.call("$seedRow = Points::entry(move $seedTable, move $seedTarget)")
    p.call("$seedValues = hash_map::Entry::<'_, Abs, Offsets>::or_default(move $seedRow)")
    p.call("$_a = [copy $seedStart, copy $seedEnd]; $_b = <Offsets as Extend<usize>>::extend::<[usize; 2]>(copy "
           "$seedValues, move $_a)")
    p.block("goto -> @nextInst;")
    p.at("working").block("$load = &(((*$inst) as Load).1: Addr); $loadRef = &$load; $loadOffset = &(((*$inst) "
                          "as Load).2: SIROffset); $_a = &$loadOffset; $loadBits = &(((*$inst) as Load).3: "
                          "usize); $_b = &$loadBits; switchInt(copy _2) -> [0: @nextInst, otherwise: @_next];")
    p.block("$_a = no_retag copy (*$loadRef); $_b = copy ((*$_a).0: u32); $_c = Eq(move $_b, const "
            "WORKING_REGION); switchInt(move $_c) -> [0: @nextInst, otherwise: @_next];")
    p.call("$_a = &((*_1).2: HashMap<RegisterId, RegisterType, H>); $_b = copy (*$loadBits); $loadRange = "
           "instruction_range(copy $_a, copy $loadOffset, move $_b)")
    p.call("$loadStart = copy ($loadRange.0: usize); $loadEnd = copy ($loadRange.1: usize); $loadTable = &mut "
           "$points; $loadKey = Addr::absolute_addr(copy $load)")
    p.call("$loadRow = Points::entry(move $loadTable, move $loadKey)")
    p.call("$loadValues = hash_map::Entry::<'_, Abs, Offsets>::or_default(move $loadRow)")
    p.call("$_a = [copy $loadStart, copy $loadEnd]; $_b = <Offsets as Extend<usize>>::extend::<[usize; 2]>(copy "
           "$loadValues, move $_a)")
    p.block("goto -> @nextInst;")

    # Check both publication regions and object identity.
    p.at("publish").block("$commit = &(((*$inst) as Commit).0: Addr); $commitRef = &$commit; $_a = &(((*$inst) "
                          "as Commit).1: Addr); $stableRef = &$_a; $commitOffset = &(((*$inst) as Commit).2: "
                          "SIROffset); $_b = &$commitOffset; $commitBits = &(((*$inst) as Commit).3: usize); "
                          "$_c = &$commitBits; $_d = no_retag copy (*$stableRef); $_e = copy ((*$_d).0: u32); "
                          "$_f = Eq(move $_e, const STABLE_REGION); switchInt(move $_f) -> [0: @nextInst, "
                          "otherwise: @_next];")
    p.block("$_a = no_retag copy (*$commitRef); $_b = copy ((*$_a).0: u32); $_c = Eq(move $_b, const "
            "WORKING_REGION); switchInt(move $_c) -> [0: @_next, otherwise: @guard];")
    p.block("$_a = no_retag copy (*$commitRef); $_b = copy ((*$_a).0: u32); $_c = Eq(move $_b, const "
            "SPARSE_WORKING_REGION); switchInt(move $_c) -> [0: @nextInst, otherwise: @guard];")

    # Add nonempty working stores.
    p.at("write").call("$_a = &((*_1).2: HashMap<RegisterId, RegisterType, H>); $_b = copy (*$storeBits); "
                       "$storeRange = instruction_range(copy $_a, copy $storeOffset, move $_b)")
    p.block("$storeStart = copy ($storeRange.0: usize); $storeEnd = copy ($storeRange.1: usize); $_a = "
            "%storeTest(copy $storeStart, copy $storeEnd); switchInt(move $_a) -> [0: @nextInst, otherwise: "
            "@_next];")
    p.call("$storeTable = &mut $points; $storeKey = Addr::absolute_addr(copy $store)")
    p.call("$storeRow = Points::entry(move $storeTable, move $storeKey)")
    p.call("$storeValues = hash_map::Entry::<'_, Abs, Offsets>::or_default(move $storeRow)")
    p.call("$_a = [copy $storeStart, copy $storeEnd]; $_b = <Offsets as Extend<usize>>::extend::<[usize; "
           "2]>(copy $storeValues, move $_a)")
    p.block("goto -> @nextInst;")
    p.at("guard").call("$_a = no_retag copy (*$commitRef); $commitKey = Addr::absolute_addr(copy $_a)")
    p.call("$commitAddr = &$commitKey; $_a = no_retag copy (*$stableRef); $stableKey = Addr::absolute_addr(copy "
           "$_a)")
    p.call("$_a = &$stableKey; $same = <Abs as PartialEq>::eq(move $commitAddr, move $_a)")
    p.block("switchInt(move $same) -> [0: @nextInst, otherwise: @_next];")
    p.call("$_a = &((*_1).2: HashMap<RegisterId, RegisterType, H>); $_b = copy (*$commitBits); $commitRange = "
           "instruction_range(copy $_a, copy $commitOffset, move $_b)")
    p.block("$commitStart = copy ($commitRange.0: usize); $commitEnd = copy ($commitRange.1: usize); $_a = "
            "%commitTest(copy $commitStart, copy $commitEnd); switchInt(move $_a) -> [0: @nextInst, otherwise: "
            "@_next];")
    p.call("$commitTable = &mut $points; $commitTarget = Addr::absolute_addr(copy $commit)")
    p.call("$commitRow = Points::entry(move $commitTable, move $commitTarget)")
    p.call("$commitValues = hash_map::Entry::<'_, Abs, Offsets>::or_default(move $commitRow)")
    p.call("$_a = [copy $commitStart, copy $commitEnd]; $_b = <Offsets as Extend<usize>>::extend::<[usize; "
           "2]>(copy $commitValues, move $_a)")
    p.block("goto -> @nextInst;")

    # Process addresses in sorted order with sorted unique endpoints.
    p.at("nextAddress").call("$_a = &mut $rowIter; $nextRow = <IntoIter<Row> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($nextRow); switchInt(move $_a) -> [0: @finish, 1: @extract, otherwise: "
            "@impossible];")
    p.at("extract").call("$address = copy ((($nextRow as Some).0: Row).0: Abs); $dropReturn = const true; $cuts "
                         "= move ((($nextRow as Some).0: Row).1: Offsets); $_a = &mut $cuts; $slice = <Offsets "
                         "as DerefMut>::deref_mut(move $_a)")
    p.call("$_a = core::slice::<impl [usize]>::sort_unstable(copy $slice)")
    p.call("$_a = &mut $cuts; $_b = Offsets::dedup(move $_a)")
    p.call("$_a = &$cuts; $length = Offsets::len(move $_a)")
    p.block("$_a = Lt(move $length, const %minimum); switchInt(move $_a) -> [0: @append, otherwise: @discard];")
    p.at("finish").call("drop($rowIter)")
    p.block("$_a = move $byAddr; $_b = copy $count; _0 = PendingSegments { by_addr: move $_a, count: move $_b "
            "}; $dropRows = const false; $dropPoints = const false; return;")
    p.at("discard").call("drop($cuts)")
    p.block("$dropReturn = const false; goto -> @nextAddress;")
    p.at("append").call("$base = copy $count; $_a = &$cuts; $size = Offsets::len(move $_a)")
    p.block("$segments = SubWithOverflow(copy $size, const %delta); assert(!move ($segments.1: bool), \"attempt "
            "to compute `{} - {}`, which would overflow\", move $size, const %delta) -> [success: @_next, "
            "unwind: @_cleanup];")
    p.block("$_a = move ($segments.0: usize); $sum = AddWithOverflow(copy $count, copy $_a); assert(!move "
            "($sum.1: bool), \"attempt to compute `{} + {}`, which would overflow\", copy $count, move $_a) -> "
            "[success: @_next, unwind: @_cleanup];")
    p.call("$count = move ($sum.0: usize); $_a = &mut $byAddr; $dropReturn = const false; $_b = move $cuts; $_c "
           "= (copy $base, move $_b); $old = Layout::insert(move $_a, copy $address, move $_c)")
    p.call("drop($old)")
    p.block("$dropReturn = const false; goto -> @nextAddress;")
    data = complete(p)
    p = reader(text, locate(text))
    p.block("$_a = %emptyTest(copy _3, copy _4); switchInt(move $_a) -> [0: @lookup, otherwise: @empty];")
    p.at("empty").block("_0 = Option::<Range<usize>>::None; goto -> @done;")
    p.at("lookup").normal("$_a = &((*_1).0: Layout); $_b = &_2; $row = Layout::get::<Abs>(move $_a, copy $_b)")
    p.normal("$result = <Option<&Slice> as Try>::branch(move $row)")
    p.block("$_a = discriminant($result); switchInt(move $_a) -> [0: @exists, 1: @missing, otherwise: @invalid];")
    p.at("invalid").block("unreachable;")
    p.at("exists").normal("$_a = copy (($result as Continue).0: &Slice); $base = &((*$_a).0: usize); $points = "
                          "&((*$_a).1: Offsets); $startSlice = <Offsets as Deref>::deref(copy $points)")
    p.normal("$_a = &$firstKey; $startResult = core::slice::<impl [usize]>::binary_search(copy $startSlice, "
             "copy $_a)")
    p.normal("$startOption = Result::<usize, usize>::ok(move $startResult)")
    p.normal("$startBranch = <Option<usize> as Try>::branch(move $startOption)")
    p.block("$_a = discriminant($startBranch); switchInt(move $_a) -> [0: @foundStart, 1: @noStart, otherwise: "
            "@invalid];")
    p.at("missing").block("_0 = <Option<Range<usize>> as FromResidual<Option<!>>>::from_residual(const "
                          "Option::<!>::None) -> [return: @done, unwind continue];")
    p.at("foundStart").normal("$first = copy (($startBranch as Continue).0: usize); $endSlice = <Offsets as "
                              "Deref>::deref(copy $points)")
    p.normal("$_a = &$lastKey; $endResult = core::slice::<impl [usize]>::binary_search(copy $endSlice, copy $_a)")
    p.normal("$endOption = Result::<usize, usize>::ok(move $endResult)")
    p.normal("$endBranch = <Option<usize> as Try>::branch(move $endOption)")
    p.block("$_a = discriminant($endBranch); switchInt(move $_a) -> [0: @foundEnd, 1: @noEnd, otherwise: "
            "@invalid];")
    p.at("noStart").block("_0 = <Option<Range<usize>> as FromResidual<Option<!>>>::from_residual(const "
                          "Option::<!>::None) -> [return: @done, unwind continue];")
    p.at("foundEnd").normal("$limit = copy (($endBranch as Continue).0: usize); $lo = <&usize as "
                            "Add<usize>>::add(copy $base, copy $first)")
    p.normal("$hi = <&usize as Add<usize>>::add(copy $base, copy $limit)")
    p.block("$_a = Range::<usize> { start: move $lo, end: move $hi }; _0 = Option::<Range<usize>>::Some(move "
            "$_a); goto -> @done;")
    p.at("noEnd").block("_0 = <Option<Range<usize>> as FromResidual<Option<!>>>::from_residual(const "
                        "Option::<!>::None) -> [return: @done, unwind continue];")
    p.at("done").block("return;")
    search = complete(p)
    cmp = {"Ge": ">=", "Gt": ">", "Le": "<=", "Lt": "<"}
    key = {"_3": "start", "_4": "end"}
    for name in ("minimum", "delta"):
        if not re.fullmatch(r"\d+_usize", data[name]):
            raise ValueError("unexpected point count")
    return (inputs, cmp[data["storeTest"]], cmp[data["commitTest"]],
            data["minimum"].removesuffix("_usize"), data["delta"].removesuffix("_usize"),
            cmp[search["emptyTest"]], key[search["firstKey"]], key[search["lastKey"]])


def emit(data):
    inputs, write, publish, minimum, delta, empty, first, last = data
    cmp = {"<": "<", ">": ">", "<=": "≤", ">=": "≥"}
    return f"""
namespace Optimizer.Projected.Endpoint

def inputs := {inputs}
def staged (a b : Nat) := decide (a {cmp[write]} b)
def committed (a b : Nat) := decide (a {cmp[publish]} b)
def skip (count : Nat) := decide (count < {minimum})
def intervals (count : Nat) := count - {delta}
def empty (a b : Nat) := decide (a {cmp[empty]} b)
def first (_start _end : Nat) := _{first}
def last (_start _end : Nat) := _{last}

theorem endpoint_inputs : inputs = false := by rfl
theorem endpoint_staged (a b : Nat) : staged a b = decide (a < b) := by rfl
theorem endpoint_committed (a b : Nat) : committed a b = decide (a < b) := by rfl
theorem endpoint_omit (n : Nat) : skip n = decide (n < 2) := by rfl
theorem endpoint_count (n : Nat) : intervals n = n - 1 := by rfl
theorem endpoint_empty (a b : Nat) : empty a b = decide (a ≥ b) := by rfl
theorem endpoint_first (a b : Nat) : first a b = a := by rfl
theorem endpoint_last (a b : Nat) : last a b = b := by rfl
#print axioms endpoint_inputs
#print axioms endpoint_staged
#print axioms endpoint_committed
#print axioms endpoint_omit
#print axioms endpoint_count
#print axioms endpoint_empty
#print axioms endpoint_first
#print axioms endpoint_last
end Optimizer.Projected.Endpoint
"""
