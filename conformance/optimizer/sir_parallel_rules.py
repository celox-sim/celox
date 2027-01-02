"""Read the fallibility window, access counts, candidate filter and paired edit."""

import re

from typed_rules import PathReader, blocks

KERNEL = "publish_kernel_directly"
BLOCK = KERNEL + "::{closure#0}::{closure#0}"
INCLUDE = KERNEL + "::{closure#1}"
OPAQUE = KERNEL + "::{closure#2}::{closure#1}"
CANDIDATE = KERNEL + "::{closure#9}"
ACCESS = KERNEL + "::{closure#10}"
REQUIRED = ACCESS + "::promoted[1]"
STAGED = ACCESS + "::promoted[0]"
RETAINED = KERNEL + "::{closure#12}"


def from_source(function, one, path):
    source = function(path, KERNEL)
    expected = """
fn publish_kernel_directly(kernel: &mut celox_sir::ParallelEventKernel<RegionedAbsoluteAddr>) {
    use crate::optimizer::pass_eliminate_working_round_trip::eliminate_working_round_trip;

    if kernel.evaluations.len() LENGTH kernel.applications.len() {
        return;
    }
    let can_fail = |lane: &LaneUnit<RegionedAbsoluteAddr>| {
        lane.unit.blocks.values().any(|block| {
            matches!(block.terminator, SIRTerminator::ERROR)
                || block.instructions.iter().FALLIBLE(SIRInstruction::may_fail)
        })
    };
    let first = kernel.evaluations.iter().LOWER(can_fail).unwrap_or(START);
    let end = kernel
        .applications
        .iter()
        .UPPER(can_fail)
        .map_or(kernel.applications.len(), |index| index + INCLUSIVE);
    if first RANGE end {
        return;
    }
    if kernel.units().any(|unit| {
        unit.unit
            .blocks
            .values()
            .flat_map(|block| &block.instructions)
            .any(|instruction| instruction.opaque_accessed_objects().UNKNOWN())
    }) {
        return;
    }
    let accessed = |unit: &ExecutionUnit<RegionedAbsoluteAddr>| {
        let mut objects = crate::HashSet::<AbsoluteAddr>::default();
        for instruction in unit.blocks.values().flat_map(|block| &block.instructions) {
            match instruction {
                SIRInstruction::Load(_, address, ..) | SIRInstruction::Store(address, ..) => {
                    objects.insert(address.absolute_addr());
                }
                SIRInstruction::Commit(source, destination, ..) => {
                    objects.insert(source.absolute_addr());
                    objects.insert(destination.absolute_addr());
                }
                other => objects.extend(
                    other
                        .opaque_accessed_objects()
                        .into_iter()
                        .flatten()
                        .map(RegionedAbsoluteAddr::absolute_addr),
                ),
            }
        }
        objects
    };
    let evaluation_objects = kernel
        .evaluations
        .iter()
        .map(|unit| accessed(&unit.unit))
        .collect::<Vec<_>>();
    let application_objects = kernel
        .applications
        .iter()
        .map(|unit| accessed(&unit.unit))
        .collect::<Vec<_>>();
    let mut last_evaluation = crate::HashMap::<AbsoluteAddr, usize>::default();
    for (index, objects) in evaluation_objects.iter().enumerate() {
        for &object in objects {
            last_evaluation.insert(object, index);
        }
    }
    let mut application_count = crate::HashMap::<AbsoluteAddr, usize>::default();
    for objects in &application_objects {
        for &object in objects {
            *application_count.entry(object).or_default() += COUNT;
        }
    }
    let mut staged_pairs = crate::HashMap::<AbsoluteAddr, usize>::default();
    let mut called_staged = crate::HashSet::<AbsoluteAddr>::default();
    for (evaluation, application) in kernel.FIRST.iter().zip(&kernel.SECOND) {
        let mut staged = crate::HashSet::<AbsoluteAddr>::default();
        for instruction in evaluation
            .unit
            .blocks
            .values()
            .chain(application.unit.blocks.values())
            .flat_map(|block| &block.instructions)
        {
            let addresses = match instruction {
                SIRInstruction::Load(_, address, ..) | SIRInstruction::Store(address, ..) => {
                    [Some(address), None]
                }
                SIRInstruction::Commit(source, destination, ..) => {
                    [Some(source), Some(destination)]
                }
                other => {
                    called_staged.extend(
                        other
                            .opaque_accessed_objects()
                            .into_iter()
                            .flatten()
                            .filter(|address| {
                                matches!(address.region, WORKING_REGION | SPARSE_WORKING_REGION)
                            })
                            .map(RegionedAbsoluteAddr::absolute_addr),
                    );
                    [None, None]
                }
            };
            for address in addresses.into_iter().flatten() {
                if matches!(address.region, WORKING_REGION | SPARSE_WORKING_REGION) {
                    staged.insert(address.absolute_addr());
                }
            }
        }
        for object in staged {
            *staged_pairs.entry(object).or_default() += USES;
        }
    }

    for index in first..end {
        let evaluation = &kernel.LEFT[index].unit;
        let application = &kernel.RIGHT[index].unit;
        let candidates = application
            .blocks
            .values()
            .flat_map(|block| &block.instructions)
            .filter_map(|instruction| match instruction {
                SIRInstruction::Commit(source, destination, SIROffset::Static(OFFSET), _, triggers)
                    if matches!(source.region, WORKING_REGION | SPARSE_WORKING_REGION)
                        && destination.region DEST STABLE_REGION
                        && source.absolute_addr() SAME destination.absolute_addr()
                        && triggers.is_empty() =>
                {
                    Some(source.absolute_addr())
                }
                _ => None,
            })
            .filter(|object| {
                last_evaluation.get(object) LAST Some(&index)
                    && application_count.get(object) ONCE Some(&NUMBER)
                    && !called_staged.contains(object)
                    && staged_pairs.get(object) UNIQUE Some(&PAIRS)
            })
            .collect::<crate::HashSet<_>>();
        if candidates.is_empty() {
            continue;
        }
        let (mut merged, boundaries) = celox_sir::merge_sir_eu_refs(&[evaluation, application]);
        eliminate_working_round_trip(&mut merged, &boundaries);
        let still_published = merged
            .blocks
            .values()
            .flat_map(|block| &block.instructions)
            .filter_map(|instruction| match instruction {
                SIRInstruction::Commit(source, destination, ..)
                    if destination.region FINAL STABLE_REGION =>
                {
                    Some(source.absolute_addr())
                }
                _ => None,
            })
            .collect::<crate::HashSet<_>>();
        let direct = candidates
            .into_iter()
            .filter(|object| !still_published.contains(object))
            .collect::<crate::HashSet<_>>();
        if direct.is_empty() {
            continue;
        }
        rewrite_direct_publication(&mut kernel.EVAL[index].unit, &direct);
        rewrite_direct_publication(&mut kernel.APPLY[index].unit, &direct);
    }
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    for key in ("LENGTH", "DEST", "SAME", "LAST", "ONCE", "UNIQUE", "FINAL"):
        pattern = pattern.replace(key, "(==|!=)")
    for key in ("LOWER", "UPPER"):
        pattern = pattern.replace(key, "(rposition|position)")
    for key in ("FIRST", "SECOND", "LEFT", "RIGHT", "EVAL", "APPLY"):
        pattern = pattern.replace(key, "(evaluations|applications)")
    for key in ("START", "INCLUSIVE", "COUNT", "USES", "OFFSET", "NUMBER", "PAIRS"):
        pattern = pattern.replace(key, r"(\d+)")
    pattern = pattern.replace("ERROR", r"(Error\(_\)|Return)")
    pattern = pattern.replace("FALLIBLE", "(any|all)").replace("UNKNOWN", "(is_none|is_some)")
    pattern = pattern.replace("RANGE", "(>=|<)")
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
            ("HashMap<Abs, usize, H>", "Counts"),
            ("HashMap<usize, usize, H>", "Moves"),
            ("Iter<'_, EU>", "Units"),
            ("LaneUnit<Addr>", "Lane"),
            ("LaneUnit::<Addr>", "Lane"),
            ("ParallelEventKernel<Addr>", "Kernel"),
            ("ParallelSirProgram<Abs, Addr>", "Parallel"),
            ("SirProgram<Abs, Addr>", "Program"),
            ("HashMap<Abs, Kernel, H>", "Events"),
            ("HashMap::<Abs, Kernel, H>", "Events"),
            ("hash_map::ValuesMut<'_, Abs, Kernel>", "Kernels"),
            ("pipeline::pass_manager::ExecutionUnitPassManager", "Manager"),
            ("std::option::", ""),
            ("std::mem::", ""),
            ("HashSet::<Abs, H>", "Objects"),
            ("HashMap::<Abs, usize, H>", "Counts"),
            ("HashSet<Abs, H>", "Objects"),
            ("Vec<Objects>", "ObjectList"),
            ("Vec::<Objects>", "ObjectList"),
            ("Vec<Lane>", "Lanes"),
            ("Vec::<Lane>", "Lanes"),
            ("Iter<'_, Lane>", "LaneIter"),
            ("IntoIter<Abs>", "AbsIter"),
            ("Iter<'_, Objects>", "SetIter"),
            ("Iter<'_, Inst>", "Insts"),
            ("Option::<&usize>", "Count"),
            ("Option<&usize>", "Count"),
            ("Iter<'_, Abs>", "Addresses"),
            ("Iter<'_, Addr>", "Regions"),
            ("celox_sir::SIRInstruction::<Addr>", "Inst"),
            ("SIRInstruction::<Addr>", "Inst"),
            ("Option::<&Addr>", "Region"),
            ("Option<&Addr>", "Region"),
            ("std::ops::", ""),
            ("std::array::", ""),
            ("Option::<Abs>", "Target"),
            ("Option<Abs>", "Target"),
            ("Range::<usize>", "Offsets"),
            ("Range<usize>", "Offsets"),
            ("FlatMap<IntoIter<&CallEffects<Addr>>, Chain<Regions, Regions>, {closure@effects::<impl Inst>::opaque_accessed_objects::{closure#0}}>", "Accesses"),
            ("FlatMap<Blocks, &Vec<Inst>, Closure>", "Code"),
            ("HashMap<BlockId, Block, H>", "Graph"),
            ("HashMap::<BlockId, Block, H>", "Graph"),
            ("Chain<LaneIter, LaneIter>", "AllLanes"),
            ("FilterMap<Code, Closure>", "Targets"),
            ("Option::<usize>", "Position"),
            ("for<'a> fn(&'a Addr) -> Abs {Addr::absolute_addr}", "Absolute"),
            ("Flatten<IntoIter<Accesses>>", "Effects"),
        ):
            line = line.replace(old, new)
        return re.sub(r"\{closure@crates/celox-sir-opt/src/optimizer/pipeline/parallel\.rs:\d+:\d+: \d+:\d+\}",
                      "Closure", line)

    return PathReader({k: normalize(v) for k, v in blocks(text, name).items()})


def complete(p):
    if p.seen != p.graph.keys():
        raise ValueError("unaccounted direct publication blocks")
    return p.bound


def from_mir(text):
    p = reader(text, KERNEL)

    # Reject different lengths and exclude pairs crossing a failing lane.
    p.normal("$hasStaged = const false; $hasTargets = const false; $_a = &((*_1).0: Lanes); $evalSize = "
             "Lanes::len(move $_a)")
    p.normal("$_a = &((*_1).1: Lanes); $appSize = Lanes::len(move $_a)")
    p.block("$_a = %lengthCmp(move $evalSize, move $appSize); switchInt(move $_a) -> [0: @search, otherwise: "
            "@mismatch];")
    p.at("mismatch").block("_0 = const (); goto -> @done;")
    p.at("search").normal("$_a = &((*_1).0: Lanes); $evalSlice = <Lanes as Deref>::deref(move $_a)")
    p.normal("$evalIter = core::slice::<impl [Lane]>::iter(copy $evalSlice)")
    p.normal("$_a = &mut $evalIter; $lastFailure = <LaneIter as Iterator>::%lower::<Closure>(move $_a, const "
             "ZeroSized: Closure)")
    p.normal("$first = Position::unwrap_or(move $lastFailure, const %startDefault)")
    p.normal("$_a = &((*_1).1: Lanes); $appSlice = <Lanes as Deref>::deref(move $_a)")
    p.normal("$appIter = core::slice::<impl [Lane]>::iter(copy $appSlice)")
    p.normal("$_a = &mut $appIter; $firstFailure = <LaneIter as Iterator>::%upper::<Closure>(move $_a, const "
             "ZeroSized: Closure)")
    p.normal("$_a = &((*_1).1: Lanes); $appLen = Lanes::len(move $_a)")
    p.normal("$end = Position::map_or::<usize, Closure>(move $firstFailure, move $appLen, const ZeroSized: "
             "Closure)")
    p.block("$_a = %rangeCmp(copy $first, copy $end); switchInt(move $_a) -> [0: @checkOpaque, otherwise: "
            "@invalid];")
    p.at("invalid").block("_0 = const (); goto -> @done;")

    # Reject unknown accesses before indexing any objects.
    p.at("checkOpaque").normal("$_a = &(*_1); $units = ParallelEventKernel::<Addr>::units(move $_a)")
    p.normal("$_a = &mut $units; $unknown = <AllLanes as Iterator>::any::<Closure>(move $_a, const ZeroSized: "
             "Closure)")
    p.block("switchInt(move $unknown) -> [0: @collect, otherwise: @opaque];")
    p.at("opaque").block("_0 = const (); goto -> @done;")

    # Compute one set per unit, then last evaluation and application count.
    p.at("collect").normal("$accessed = Closure; $_a = &((*_1).0: Lanes); $evalInput = <Lanes as "
                           "Deref>::deref(move $_a)")
    p.normal("$evalItems = core::slice::<impl [Lane]>::iter(copy $evalInput)")
    p.normal("$_a = &$accessed; $_b = Closure { accessed: move $_a }; $evalMap = <LaneIter as "
             "Iterator>::map::<Objects, Closure>(move $evalItems, move $_b)")
    p.normal("$evalObjects = <Map<LaneIter, Closure> as Iterator>::collect::<ObjectList>(move $evalMap)")
    p.call("$_a = &((*_1).1: Lanes); $appInput = <Lanes as Deref>::deref(move $_a)")
    p.call("$appItems = core::slice::<impl [Lane]>::iter(copy $appInput)")
    p.call("$_a = &$accessed; $_b = Closure { accessed: move $_a }; $appMap = <LaneIter as "
           "Iterator>::map::<Objects, Closure>(move $appItems, move $_b)")
    p.call("$appObjects = <Map<LaneIter, Closure> as Iterator>::collect::<ObjectList>(move $appMap)")
    p.call("$lastEval = <Counts as Default>::default()")
    p.call("$_a = &$evalObjects; $es = <ObjectList as Deref>::deref(move $_a)")
    p.call("$eIter = core::slice::<impl [Objects]>::iter(copy $es)")
    p.call("$numbered = <SetIter as Iterator>::enumerate(move $eIter)")
    p.call("$indices = <Enumerate<SetIter> as IntoIterator>::into_iter(move $numbered)")
    p.block("$evals = move $indices; goto -> @indexLoop;")
    p.at("indexLoop").call("$_a = &mut $evals; $iterIndex = <Enumerate<SetIter> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($iterIndex); switchInt(move $_a) -> [0: @countApps, 1: @enumPair, otherwise: "
            "@impossible];")
    p.at("impossible").block("unreachable;")
    p.at("enumPair").call("$evalIndex = copy ((($iterIndex as Some).0: (usize, &Objects)).0: usize); $_a = copy "
                          "((($iterIndex as Some).0: (usize, &Objects)).1: &Objects); $esInto = <&Objects as "
                          "IntoIterator>::into_iter(copy $_a)")
    p.block("$evalCount = move $esInto; goto -> @evalLoop;")
    p.at("countApps").call("$appCount = <Counts as Default>::default()")
    p.call("$_a = &$appObjects; $aInto = <&ObjectList as IntoIterator>::into_iter(move $_a)")
    p.block("$apps = move $aInto; goto -> @appLoop;")
    p.at("evalLoop").call("$_a = &mut $evalCount; $eObject = <hash_set::Addresses as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($eObject); switchInt(move $_a) -> [0: @indexLoop, 1: @insertLast, otherwise: "
            "@impossible];")
    p.at("insertLast").call("$_a = no_retag copy (($eObject as Some).0: &Abs); $_b = copy (*$_a); $_c = &mut "
                            "$lastEval; $_d = Counts::insert(move $_c, copy $_b, copy $evalIndex)")
    p.block("goto -> @evalLoop;")
    p.at("appLoop").call("$_a = &mut $apps; $appSet = <SetIter as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($appSet); switchInt(move $_a) -> [0: @stagedData, 1: @oneSet, otherwise: "
            "@impossible];")
    p.at("oneSet").call("$_a = copy (($appSet as Some).0: &Objects); $aSetInto = <&Objects as "
                        "IntoIterator>::into_iter(copy $_a)")
    p.block("$appAddresses = move $aSetInto; goto -> @objectLoop;")

    # Count distinct evaluation/application pairs using staged storage, tracking calls separately.
    p.at("stagedData").call("$stagedPairs = <Counts as Default>::default()")
    p.call("$called = <Objects as Default>::default()")
    p.call("$_a = &((*_1).%scanEval: Lanes); $pairSlice = <Lanes as Deref>::deref(move $_a)")
    p.call("$pairItems = core::slice::<impl [Lane]>::iter(copy $pairSlice)")
    p.call("$_a = &((*_1).%scanApp: Lanes); $zipped = <LaneIter as Iterator>::zip::<&Lanes>(move $pairItems, "
           "move $_a)")
    p.call("$pairsInto = <Zip<LaneIter, LaneIter> as IntoIterator>::into_iter(move $zipped)")
    p.block("$allPairs = move $pairsInto; goto -> @laneLoop;")
    p.at("objectLoop").call("$_a = &mut $appAddresses; $aObject = <hash_set::Addresses as Iterator>::next(copy "
                            "$_a)")
    p.block("$_a = discriminant($aObject); switchInt(move $_a) -> [0: @appLoop, 1: @increment, otherwise: "
            "@impossible];")
    p.at("increment").call("$_a = no_retag copy (($aObject as Some).0: &Abs); $_b = copy (*$_a); $_c = &mut "
                           "$appCount; $entry = Counts::entry(move $_c, copy $_b)")
    p.call("$hit = hash_map::Entry::<'_, Abs, usize>::or_default(move $entry)")
    p.block("$nextCount = AddWithOverflow(copy (*$hit), const %countStep); assert(!move ($nextCount.1: bool), "
            "\"attempt to compute `{} + {}`, which would overflow\", copy (*$hit), const %countStep) -> [success: "
            "@_next, unwind: @_cleanup];")
    p.block("(*$hit) = move ($nextCount.0: usize); goto -> @objectLoop;")
    p.at("laneLoop").call("$_a = &mut $allPairs; $laneItem = <Zip<LaneIter, LaneIter> as Iterator>::next(copy "
                          "$_a)")
    p.block("$_a = discriminant($laneItem); switchInt(move $_a) -> [0: @pairRange, 1: @oneLane, otherwise: "
            "@impossible];")
    p.at("oneLane").call("$leftLane = copy ((($laneItem as Some).0: (&Lane, &Lane)).0: &Lane); $rightLane = "
                         "copy ((($laneItem as Some).0: (&Lane, &Lane)).1: &Lane); $staged = <Objects as "
                         "Default>::default()")
    p.call("$hasStaged = const true; $_a = &(((*$leftLane).1: EU).1: Graph); $leftBlocks = Graph::values(move "
           "$_a)")
    p.call("$_a = &(((*$rightLane).1: EU).1: Graph); $rightBlocks = Graph::values(move $_a)")
    p.call("$combinedBlocks = <Blocks as Iterator>::chain::<Blocks>(move $leftBlocks, move $rightBlocks)")
    p.call("$flat = <Chain<Blocks, Blocks> as Iterator>::flat_map::<&Vec<Inst>, Closure>(move $combinedBlocks, "
           "const ZeroSized: Closure)")
    p.call("$into = <FlatMap<Chain<Blocks, Blocks>, &Vec<Inst>, Closure> as IntoIterator>::into_iter(move $flat)")
    p.block("$instIter = move $into; goto -> @instLoop;")
    p.at("pairRange").call("$_a = Offsets { start: copy $first, end: copy $end }; $range = <Offsets as "
                           "IntoIterator>::into_iter(move $_a)")
    p.block("$indicesLeft = move $range; goto -> @pairs;")
    p.at("instLoop").call("$_a = &mut $instIter; $nextInst = <FlatMap<Chain<Blocks, Blocks>, &Vec<Inst>, "
                          "Closure> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($nextInst); switchInt(move $_a) -> [0: @countStaged, 1: @instruction, "
            "otherwise: @impossible];")
    p.at("instruction").block("$inst = copy (($nextInst as Some).0: &Inst); $_a = discriminant((*$inst)); "
                              "switchInt(move $_a) -> [3: @onLoad, 4: @onStore, 5: @onCommit, otherwise: "
                              "@callEffect];")
    p.at("countStaged").call("$hasStaged = const false; $_a = move $staged; $setInto = <Objects as "
                             "IntoIterator>::into_iter(move $_a)")
    p.block("$toCount = move $setInto; goto -> @usersLoop;")
    p.at("callEffect").call("$calls = &mut $called; $effects = effects::<impl "
                            "Inst>::opaque_accessed_objects(copy $inst)")
    p.call("$someEffects = <Option<Accesses> as IntoIterator>::into_iter(move $effects)")
    p.call("$flattenEffects = <IntoIter<Accesses> as Iterator>::flatten(move $someEffects)")
    p.call("$filtered = <Effects as Iterator>::filter::<Closure>(move $flattenEffects, const ZeroSized: Closure)")
    p.call("$mapped = <Filter<Effects, Closure> as Iterator>::map::<Abs, Absolute>(move $filtered, "
           "Addr::absolute_addr)")
    p.call("$_a = <Objects as Extend<Abs>>::extend::<Map<Filter<Effects, Closure>, Absolute>>(move $calls, move "
           "$mapped)")
    p.block("$_a = Region::None; $_b = Region::None; $addresses = [move $_a, move $_b]; goto -> @regionsOf;")
    p.at("onCommit").block("$_a = &(((*$inst) as Commit).0: Addr); $_b = &(((*$inst) as Commit).1: Addr); $_c = "
                           "Region::Some(copy $_a); $_d = Region::Some(copy $_b); $addresses = [move $_c, move "
                           "$_d]; goto -> @regionsOf;")
    p.at("onStore").block("$address = &(((*$inst) as Store).0: Addr); goto -> @single;")
    p.at("onLoad").block("$address = &(((*$inst) as Load).1: Addr); goto -> @single;")
    p.at("single").block("$_a = copy $address; $_b = Region::Some(move $_a); $_c = Region::None; $addresses = "
                         "[move $_b, move $_c]; goto -> @regionsOf;")
    p.at("regionsOf").call("$_a = copy $addresses; $asIter = <[Region; 2] as IntoIterator>::into_iter(move $_a)")
    p.call("$regions = <IntoIter<Region, 2> as Iterator>::flatten(move $asIter)")
    p.call("$addrIter = <Flatten<IntoIter<Region, 2>> as IntoIterator>::into_iter(move $regions)")
    p.block("$addrs = move $addrIter; goto -> @addressLoop;")
    p.at("addressLoop").call("$_a = &mut $addrs; $nextAddr = <Flatten<IntoIter<Region, 2>> as "
                             "Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($nextAddr); switchInt(move $_a) -> [0: @dropAddresses, 1: @someAddr, otherwise: "
            "@impossible];")
    p.at("someAddr").block("$addr = copy (($nextAddr as Some).0: &Addr); switchInt(copy ((*$addr).0: u32)) -> "
                           "[1: @isStaged, 2: @isStaged, otherwise: @notStaged];")
    p.at("dropAddresses").block("drop($addrs) -> [return: @instLoop, unwind: @_cleanup];")
    p.at("notStaged").block("$fromStaged = const false; goto -> @useAddress;")
    p.at("isStaged").block("$fromStaged = const true; goto -> @useAddress;")
    p.at("useAddress").block("switchInt(move $fromStaged) -> [0: @addressLoop, otherwise: @_next];")
    p.call("$collecting = &mut $staged; $absolute = Addr::absolute_addr(copy $addr)")
    p.call("$_a = Objects::insert(move $collecting, move $absolute)")
    p.block("goto -> @addressLoop;")
    p.at("usersLoop").call("$_a = &mut $toCount; $currStaged = <hash_set::AbsIter as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($currStaged); switchInt(move $_a) -> [0: @dropSet, 1: @stagedObj, otherwise: "
            "@impossible];")
    p.at("stagedObj").call("$_a = copy (($currStaged as Some).0: Abs); $_b = &mut $stagedPairs; $userEntry = "
                           "Counts::entry(move $_b, copy $_a)")
    p.call("$users = hash_map::Entry::<'_, Abs, usize>::or_default(move $userEntry)")
    p.block("$nextUser = AddWithOverflow(copy (*$users), const %stageStep); assert(!move ($nextUser.1: bool), "
            "\"attempt to compute `{} + {}`, which would overflow\", copy (*$users), const %stageStep) -> "
            "[success: @_next, unwind: @_cleanup];")
    p.block("(*$users) = move ($nextUser.0: usize); goto -> @usersLoop;")
    p.at("dropSet").call("drop($toCount)")
    p.block("$hasStaged = const false; goto -> @laneLoop;")

    # Process each surviving index. Reuse the sequential pass on the pair.
    p.at("pairs").call("$_a = &mut $indicesLeft; $indexItem = <Offsets as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($indexItem); switchInt(move $_a) -> [0: @finish, 1: @atIndex, otherwise: "
            "@impossible];")
    p.at("atIndex").call("$index = copy (($indexItem as Some).0: usize); $_a = &((*_1).%readEval: Lanes); "
                         "$evaluationUnit = <Lanes as Index<usize>>::index(move $_a, copy $index)")
    p.call("$evaluation = &((*$evaluationUnit).1: EU); $_a = &((*_1).%readApp: Lanes); $applicationUnit = "
           "<Lanes as Index<usize>>::index(move $_a, copy $index)")
    p.call("$application = &((*$applicationUnit).1: EU); $_a = &((*$application).1: Graph); $appBlocks = "
           "Graph::values(move $_a)")
    p.call("$appCode = <Blocks as Iterator>::flat_map::<&Vec<Inst>, Closure>(move $appBlocks, const ZeroSized: "
           "Closure)")
    p.call("$possible = <FlatMap<Blocks, &Vec<Inst>, Closure> as Iterator>::filter_map::<Abs, Closure>(move "
           "$appCode, const ZeroSized: Closure)")
    p.call("$_a = &$lastEval; $_b = &$index; $_c = &$appCount; $_d = &$called; $_e = &$stagedPairs; $_f = "
           "Closure { last_evaluation: move $_a, index: move $_b, application_count: move $_c, called_staged: "
           "move $_d, staged_pairs: move $_e }; $selected = <FilterMap<FlatMap<Blocks, &Vec<Inst>, Closure>, "
           "Closure> as Iterator>::filter::<Closure>(move $possible, move $_f)")
    p.call("$candidates = <Filter<FilterMap<FlatMap<Blocks, &Vec<Inst>, Closure>, Closure>, Closure> as "
           "Iterator>::collect::<Objects>(move $selected)")
    p.call("$hasTargets = const true; $_a = &$candidates; $skip = Objects::is_empty(move $_a)")
    p.block("switchInt(move $skip) -> [0: @_next, otherwise: @dropTargets];")
    p.call("$_a = [copy $evaluation, copy $application]; $_b = &$_a; $_c = copy $_b as &[&EU] "
           "(PointerCoercion(Unsize, Implicit)); $pair = merge_sir_eu_refs::<Addr>(move $_c)")
    p.call("$merged = move ($pair.0: EU); $boundaries = move ($pair.1: Vec<BlockId>); $combined = &mut $merged; "
           "$_a = &$boundaries; $splits = <Vec<BlockId> as Deref>::deref(copy $_a)")
    p.call("$_a = eliminate_working_round_trip(copy $combined, copy $splits)")
    p.call("$_a = &($merged.1: Graph); $mergedBlocks = Graph::values(move $_a)")
    p.call("$mergedCode = <Blocks as Iterator>::flat_map::<&Vec<Inst>, Closure>(move $mergedBlocks, const "
           "ZeroSized: Closure)")
    p.call("$commits = <FlatMap<Blocks, &Vec<Inst>, Closure> as Iterator>::filter_map::<Abs, Closure>(move "
           "$mergedCode, const ZeroSized: Closure)")
    p.call("$published = <FilterMap<FlatMap<Blocks, &Vec<Inst>, Closure>, Closure> as "
           "Iterator>::collect::<Objects>(move $commits)")

    # Rewrite both endpoints only for candidates without a surviving publication.
    p.call("$hasTargets = const false; $_a = move $candidates; $owned = <Objects as "
           "IntoIterator>::into_iter(move $_a)")
    p.call("$_a = &$published; $_b = Closure { still_published: move $_a }; $survivors = <hash_set::AbsIter as "
           "Iterator>::filter::<Closure>(move $owned, move $_b)")
    p.call("$direct = <Filter<hash_set::AbsIter, Closure> as Iterator>::collect::<Objects>(move $survivors)")
    p.call("$_a = &$direct; $empty = Objects::is_empty(move $_a)")
    p.block("switchInt(move $empty) -> [0: @rewrite, otherwise: @skipEmpty];")
    p.at("finish").call("_0 = const (); drop($called)")
    p.call("drop($stagedPairs)")
    p.call("drop($appCount)")
    p.call("drop($lastEval)")
    p.call("drop($appObjects)")
    p.block("drop($evalObjects) -> [return: @done, unwind continue];")
    p.at("skipEmpty").call("drop($direct)")
    p.call("drop($published)")
    p.call("drop($boundaries)")
    p.block("drop($merged) -> [return: @dropTargets, unwind: @_cleanup];")
    p.at("rewrite").call("$_a = &mut ((*_1).%writeEval: Lanes); $evalMut = <Lanes as "
                         "IndexMut<usize>>::index_mut(move $_a, copy $index)")
    p.call("$_a = &mut ((*$evalMut).1: EU); $_b = &$direct; $_c = rewrite_direct_publication(copy $_a, copy $_b)")
    p.call("$_a = &mut ((*_1).%writeApp: Lanes); $appMut = <Lanes as IndexMut<usize>>::index_mut(move $_a, copy "
           "$index)")
    p.call("$_a = &mut ((*$appMut).1: EU); $_b = &$direct; $_c = rewrite_direct_publication(copy $_a, copy $_b)")
    p.call("drop($direct)")
    p.call("drop($published)")
    p.call("drop($boundaries)")
    p.call("drop($merged)")
    p.block("$hasTargets = const false; goto -> @pairs;")
    p.at("done").block("return;")
    p.at("dropTargets").block("switchInt(copy $hasTargets) -> [0: @repeatPair, otherwise: @_next];")
    p.block("drop($candidates) -> [return: @repeatPair, unwind: @_cleanup];")
    p.at("repeatPair").block("$hasTargets = const false; goto -> @pairs;")
    k = complete(p)

    p = reader(text, KERNEL + "::{closure#0}")
    p.normal("$_a = &(((*_2).1: EU).1: Graph); $blocks = Graph::values(move $_a)")
    p.normal("$_a = &mut $blocks; _0 = <Blocks as Iterator>::any::<Closure>(move $_a, const ZeroSized: Closure)")
    p.block("return;")
    complete(p)

    p = reader(text, BLOCK)
    p.block("$_a = discriminant(((*_2).3: SIRTerminator)); switchInt(move $_a) -> [%errorTag: @error, "
            "otherwise: @other];")
    p.at("other").block("$err = const false; goto -> @test;")
    p.at("error").block("$err = const true; goto -> @test;")
    p.at("test").block("switchInt(move $err) -> [0: @scan, otherwise: @yes];")
    p.at("yes").block("_0 = const true; goto -> @done;")
    p.at("scan").normal("$_a = &((*_2).2: Vec<Inst>); $instructions = <Vec<Inst> as Deref>::deref(move $_a)")
    p.normal("$items = core::slice::<impl [Inst]>::iter(copy $instructions)")
    p.block("$_a = &mut $items; _0 = <Insts as Iterator>::%failure::<for<'a> fn(&'a Inst) -> bool "
            "{effects::<impl Inst>::may_fail}>(move $_a, effects::<impl Inst>::may_fail) -> [return: @done, "
            "unwind continue];")
    p.at("done").block("return;")
    block = complete(p)

    p = reader(text, INCLUDE)
    p.block("$sum = AddWithOverflow(copy _2, const %step); assert(!move ($sum.1: bool), \"attempt to compute `{} "
            "+ {}`, which would overflow\", copy _2, const %step) -> [success: @_next, unwind continue];")
    p.block("_0 = move ($sum.0: usize); return;")
    step = complete(p)

    p = reader(text, KERNEL + "::{closure#2}")
    p.normal("$_a = &(((*_2).1: EU).1: Graph); $allBlocks = Graph::values(move $_a)")
    p.normal("$allInsts = <Blocks as Iterator>::flat_map::<&Vec<Inst>, Closure>(move $allBlocks, const "
             "ZeroSized: Closure)")
    p.normal("$_a = &mut $allInsts; _0 = <FlatMap<Blocks, &Vec<Inst>, Closure> as "
             "Iterator>::any::<Closure>(move $_a, const ZeroSized: Closure)")
    p.block("return;")
    complete(p)

    p = reader(text, KERNEL + "::{closure#2}::{closure#0}")
    p.block("_0 = &((*_2).2: Vec<Inst>); return;")
    complete(p)

    p = reader(text, OPAQUE)
    p.normal("$objects = effects::<impl Inst>::opaque_accessed_objects(copy _2)")
    p.normal("$_a = &$objects; _0 = Option::<Accesses>::%opaqueCheck(move $_a)")
    p.block("return;")
    opaque = complete(p)

    p = reader(text, KERNEL + "::{closure#3}")
    p.normal("$objects = <Objects as Default>::default()")
    p.call("$_a = &((*_2).1: Graph); $blockIter = Graph::values(move $_a)")
    p.call("$flatIter = <Blocks as Iterator>::flat_map::<&Vec<Inst>, Closure>(move $blockIter, const ZeroSized: "
           "Closure)")
    p.call("$insts = <FlatMap<Blocks, &Vec<Inst>, Closure> as IntoIterator>::into_iter(move $flatIter)")
    p.block("$it = move $insts; goto -> @scan;")
    p.at("scan").call("$_a = &mut $it; $entry = <FlatMap<Blocks, &Vec<Inst>, Closure> as Iterator>::next(copy "
                      "$_a)")
    p.block("$_a = discriminant($entry); switchInt(move $_a) -> [0: @done, 1: @one, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("one").block("$inst = copy (($entry as Some).0: &Inst); $_a = discriminant((*$inst)); switchInt(move "
                      "$_a) -> [3: @load, 4: @store, 5: @commit, otherwise: @other];")
    p.at("done").block("_0 = move $objects; return;")
    p.at("other").call("$target = &mut $objects; $effects = effects::<impl Inst>::opaque_accessed_objects(copy "
                       "$inst)")
    p.call("$someEffects = <Option<Accesses> as IntoIterator>::into_iter(move $effects)")
    p.call("$accessList = <IntoIter<Accesses> as Iterator>::flatten(move $someEffects)")
    p.call("$mapped = <Effects as Iterator>::map::<Abs, Absolute>(move $accessList, Addr::absolute_addr)")
    p.call("$status = <Objects as Extend<Abs>>::extend::<Map<Effects, Absolute>>(move $target, move $mapped)")
    p.block("goto -> @scan;")
    p.at("commit").call("$_a = &(((*$inst) as Commit).0: Addr); $destination = &(((*$inst) as Commit).1: Addr); "
                        "$sourceSet = &mut $objects; $src = Addr::absolute_addr(copy $_a)")
    p.call("$_a = Objects::insert(move $sourceSet, move $src)")
    p.call("$destSet = &mut $objects; $dest = Addr::absolute_addr(copy $destination)")
    p.call("$_a = Objects::insert(move $destSet, move $dest)")
    p.block("$status = const (); goto -> @scan;")
    p.at("store").block("$addr = &(((*$inst) as Store).0: Addr); goto -> @basic;")
    p.at("load").block("$addr = &(((*$inst) as Load).1: Addr); goto -> @basic;")
    p.at("basic").call("$addrSet = &mut $objects; $_a = copy $addr; $addrKey = Addr::absolute_addr(move $_a)")
    p.call("$_a = Objects::insert(move $addrSet, move $addrKey)")
    p.block("$status = const (); goto -> @scan;")
    complete(p)

    p = reader(text, KERNEL + "::{closure#3}::{closure#0}")
    p.block("_0 = &((*_2).2: Vec<Inst>); return;")
    complete(p)

    p = reader(text, KERNEL + "::{closure#4}")
    p.normal("$_a = no_retag copy ((*_1).0: &Closure); $_b = &((*_2).1: EU); $_c = (copy $_b,); _0 = <Closure "
             "as Fn<(&EU,)>>::call(copy $_a, move $_c)")
    p.block("return;")
    complete(p)

    p = reader(text, KERNEL + "::{closure#5}")
    p.normal("$_a = no_retag copy ((*_1).0: &Closure); $_b = &((*_2).1: EU); $_c = (copy $_b,); _0 = <Closure "
             "as Fn<(&EU,)>>::call(copy $_a, move $_c)")
    p.block("return;")
    complete(p)

    p = reader(text, KERNEL + "::{closure#6}")
    p.block("_0 = &((*_2).2: Vec<Inst>); return;")
    complete(p)

    p = reader(text, KERNEL + "::{closure#7}")
    p.block("$_a = no_retag copy (*_2); switchInt(copy ((*$_a).0: u32)) -> [1: @yes, 2: @yes, otherwise: @no];")
    p.at("no").block("_0 = const false; goto -> @done;")
    p.at("yes").block("_0 = const true; goto -> @done;")
    p.at("done").block("return;")
    complete(p)

    p = reader(text, KERNEL + "::{closure#8}")
    p.block("_0 = &((*_2).2: Vec<Inst>); return;")
    complete(p)

    p = reader(text, CANDIDATE)
    p.block("$_a = discriminant((*_2)); switchInt(move $_a) -> [5: @_next, otherwise: @skip];")
    p.block("$_a = discriminant((((*_2) as Commit).2: SIROffset)); switchInt(move $_a) -> [0: @_next, "
            "otherwise: @skip];")
    p.block("switchInt(copy (((((*_2) as Commit).2: SIROffset) as Static).0: usize)) -> [%offset: @_next, "
            "otherwise: @skip];")
    p.block("$src = &(((*_2) as Commit).0: Addr); $fromAddr = &$src; $_a = &(((*_2) as Commit).1: Addr); $dest "
            "= &$_a; $_b = &(((*_2) as Commit).4: Vec<TriggerIdWithKind>); $triggers = &$_b; $_c = no_retag "
            "copy (*$fromAddr); switchInt(copy ((*$_c).0: u32)) -> [1: @yes, 2: @yes, otherwise: @no];")
    p.at("skip").block("_0 = Target::None; goto -> @done;")
    p.at("no").block("$staged = const false; goto -> @test;")
    p.at("yes").block("$staged = const true; goto -> @test;")
    p.at("test").block("switchInt(move $staged) -> [0: @skip, otherwise: @_next];")
    p.block("$_a = no_retag copy (*$dest); $_b = copy ((*$_a).0: u32); $_c = %destinationCmp(move $_b, const "
            "STABLE_REGION); switchInt(move $_c) -> [0: @skip, otherwise: @_next];")
    p.normal("$_a = no_retag copy (*$fromAddr); $source = Addr::absolute_addr(copy $_a)")
    p.normal("$left = &$source; $_a = no_retag copy (*$dest); $destination = Addr::absolute_addr(copy $_a)")
    p.normal("$_a = &$destination; $same = <Abs as PartialEq>::%addressCmp(move $left, move $_a)")
    p.block("switchInt(move $same) -> [0: @skip, otherwise: @_next];")
    p.normal("$_a = no_retag copy (*$triggers); $nothing = Vec::<TriggerIdWithKind>::is_empty(copy $_a)")
    p.block("switchInt(move $nothing) -> [0: @skip, otherwise: @_next];")
    p.normal("$key = Addr::absolute_addr(copy $src)")
    p.block("_0 = Target::Some(move $key); goto -> @done;")
    p.at("done").block("return;")
    commit = complete(p)

    p = reader(text, ACCESS)
    p.normal("$_a = no_retag copy ((*_1).0: &Counts); $last = Counts::get::<Abs>(copy $_a, copy _2)")
    p.normal("$_a = &$last; $_b = no_retag copy ((*_1).1: &usize); $_c = Count::Some(copy $_b); $_d = &$_c; $ok "
             "= <Count as PartialEq>::%isLast(move $_a, move $_d)")
    p.block("switchInt(move $ok) -> [0: @no, otherwise: @_next];")
    p.normal("$_a = no_retag copy ((*_1).2: &Counts); $count = Counts::get::<Abs>(copy $_a, copy _2)")
    p.normal("$_a = &$count; $_b = const "
             "optimizer::pipeline::parallel::publish_kernel_directly::{closure#10}::promoted[1]; $once = <Count "
             "as PartialEq>::%isUnique(move $_a, move $_b)")
    p.block("switchInt(move $once) -> [0: @no, otherwise: @_next];")
    p.normal("$_a = no_retag copy ((*_1).3: &Objects); $called = Objects::contains::<Abs>(copy $_a, copy _2)")
    p.block("switchInt(move $called) -> [0: @_next, otherwise: @no];")
    p.normal("$_a = no_retag copy ((*_1).4: &Counts); $users = Counts::get::<Abs>(copy $_a, copy _2)")
    p.block("$_a = &$users; $_b = const "
            "optimizer::pipeline::parallel::publish_kernel_directly::{closure#10}::promoted[0]; _0 = <Count as "
            "PartialEq>::%onePair(move $_a, move $_b) -> [return: @done, unwind continue];")
    p.at("no").block("_0 = const false; goto -> @done;")
    p.at("done").block("return;")
    access = complete(p)

    p = reader(text, KERNEL + "::{closure#11}")
    p.block("_0 = &((*_2).2: Vec<Inst>); return;")
    complete(p)

    p = reader(text, RETAINED)
    p.block("$_a = discriminant((*_2)); switchInt(move $_a) -> [5: @_next, otherwise: @skip];")
    p.block("$source = &(((*_2) as Commit).0: Addr); $_a = &$source; $_b = &(((*_2) as Commit).1: Addr); $_c = "
            "&$_b; $_d = no_retag copy (*$_c); $_e = copy ((*$_d).0: u32); $_f = %publishedCmp(move $_e, const "
            "STABLE_REGION); switchInt(move $_f) -> [0: @skip, otherwise: @_next];")
    p.normal("$key = Addr::absolute_addr(copy $source)")
    p.block("_0 = Target::Some(move $key); goto -> @done;")
    p.at("skip").block("_0 = Target::None; goto -> @done;")
    p.at("done").block("return;")
    final = complete(p)

    p = reader(text, KERNEL + "::{closure#13}")
    p.normal("$_a = no_retag copy ((*_1).0: &Objects); $published = Objects::contains::<Abs>(copy $_a, copy _2)")
    p.block("_0 = Not(move $published); return;")
    complete(p)
    def count(name):
        p = PathReader(blocks(text, name, const=True))
        p.block("$_a = const %number; $_b = &$_a; $_c = &(*$_b); $_d = Option::<&usize>::Some(move $_c); "
                "_0 = &$_d; return;")
        return nat(complete(p)["number"])

    def nat(literal):
        if not re.fullmatch(r"\d+_usize", literal):
            raise ValueError(f"expected a usize, found {literal}")
        return literal.removesuffix("_usize")

    cmp = {"Eq": "==", "Ne": "!=", "eq": "==", "ne": "!=", "Ge": ">=", "Lt": "<", "Le": "<="}
    side = {"0": "evaluations", "1": "applications"}
    return (
        cmp[k["lengthCmp"]], {"4": "Error(_)", "3": "Return"}[block["errorTag"]], block["failure"],
        k["lower"], nat(k["startDefault"]), k["upper"], nat(step["step"]), cmp[k["rangeCmp"]],
        opaque["opaqueCheck"], nat(k["countStep"]), side[k["scanEval"]], side[k["scanApp"]], nat(k["stageStep"]),
        side[k["readEval"]], side[k["readApp"]], commit["offset"], cmp[commit["destinationCmp"]],
        cmp[commit["addressCmp"]], cmp[access["isLast"]], cmp[access["isUnique"]], count(REQUIRED),
        cmp[access["onePair"]], count(STAGED), cmp[final["publishedCmp"]],
        side[k["writeEval"]], side[k["writeApp"]],
    )


def emit(rules):
    (length, error, any_fail, lower, start, upper, step, empty, unknown, count, scan_left, scan_right, users, left, right,
     offset, stable, same, last, once, number, limit, maximum, retained, eval_out, app_out) = rules
    position = {"rposition": "last?", "position": "first?"}
    return f"""
namespace Optimizer.Projected.Lanes.Window

def wrongLength (m n : Nat) := m {length} n

def errorExit (failed returned : Bool) : Bool :=
  if {"true" if error == "Error(_)" else "false"} then failed else returned
def failedCall (xs : List Bool) : Bool := xs.{any_fail} id

def first? : List Bool → Option Nat
  | [] => none
  | true :: _ => some 0
  | false :: xs => (first? xs).map Nat.succ

def last? : List Bool → Option Nat
  | [] => none
  | x :: xs =>
    match last? xs with
    | some i => some (i+1)
    | none => if x then some 0 else none

def beginAt (xs : List Bool) := ({position[lower]} xs).getD {start}
def firstIndex := {position[upper]}
def includeIndex (i : Nat) := i + {step}
def endAt (xs : List Bool) := ((firstIndex xs).map includeIndex).getD xs.length
def emptyRange (m n : Nat) : Bool := decide (m {empty.replace('>=', '≥')} n)

def opaqueLane (missing : Bool) := {"" if unknown == "is_none" else "!"}missing
def addApplication (n : Nat) := n + {count}
def scanLeft : Part := .{scan_left}
def scanRight : Part := .{scan_right}
def addStaged (n : Nat) := n + {users}
def left : Part := .{left}
def right : Part := .{right}
def staticOffset (k : Nat) := k == {offset}
def stableTarget (stable : Bool) := stable {stable} true
def sameObject (a b : Nat) := a {same} b
def atIndex (value : Option Nat) (i : Nat) := value {last} some i
def countRequired : Nat := {number}
def uniqueCount (value : Option Nat) := value {once} some countRequired
def pairCount : Nat := {maximum}
def solePair (n : Option Nat) : Bool := n {limit} some pairCount
def isPublished (stable : Bool) := stable {retained} true
def writeEvaluation : Part := .{eval_out}
def writeApplication : Part := .{app_out}

theorem window_length : wrongLength 0 1 = true := by decide
theorem window_error : errorExit true false = true := by decide
theorem window_call : failedCall [false,true] = true := by decide
theorem window_lower : beginAt [true,true] = 1 := by decide
theorem window_default : beginAt [false] = 0 := by decide
theorem window_upper : firstIndex [true,true] = some 0 := by decide
theorem window_end : includeIndex 0 = 1 := by decide
theorem window_empty : emptyRange 0 1 = false := by decide
theorem window_opaque : opaqueLane true = true := by decide
theorem window_count : addApplication 1 = 2 := by decide
theorem window_scan_left : scanLeft = .evaluations := by decide
theorem window_scan_right : scanRight = .applications := by decide
theorem window_uses : addStaged 1 = 2 := by decide
theorem window_left : left = Part.evaluations := by decide
theorem window_right : right = Part.applications := by decide
theorem window_offset : staticOffset 0 = true := by decide
theorem window_dest : stableTarget true = true := by decide
theorem window_same : sameObject 2 2 = true := by decide
theorem window_last : atIndex (some 0) 0 = true := by decide
theorem window_once : uniqueCount (some 2) = false := by decide
theorem window_number : countRequired = 1 := by decide
theorem window_unique (n : Option Nat) : solePair n = (n == some pairCount) := by rfl
theorem window_pairs : pairCount = 1 := by decide
theorem window_remaining : isPublished true = true := by decide
theorem window_evaluation : writeEvaluation = Part.evaluations := by decide
theorem window_application : writeApplication = Part.applications := by decide
#print axioms window_length
#print axioms window_error
#print axioms window_call
#print axioms window_lower
#print axioms window_default
#print axioms window_upper
#print axioms window_end
#print axioms window_empty
#print axioms window_opaque
#print axioms window_count
#print axioms window_scan_left
#print axioms window_scan_right
#print axioms window_uses
#print axioms window_left
#print axioms window_right
#print axioms window_offset
#print axioms window_dest
#print axioms window_same
#print axioms window_last
#print axioms window_once
#print axioms window_number
#print axioms window_unique
#print axioms window_pairs
#print axioms window_remaining
#print axioms window_evaluation
#print axioms window_application
end Optimizer.Projected.Lanes.Window
"""
