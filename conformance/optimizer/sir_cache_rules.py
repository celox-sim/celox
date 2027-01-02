"""Check the group cache, including the comparison after the hash filter."""

import re

from sir_runner_rules import diagnostics
from typed_rules import PathReader, blocks

RUN = "optimize_unit_groups_cached"
MATCH = RUN + "::{closure#1}"


def from_source(_function, one, cache):
    source = one(r"(?ms)^pub\(super\)\s+fn\s+optimize_unit_groups_cached<.*?^\}", cache.read_text())
    source = re.sub(r"//[^\n]*", "", source)
    source = re.sub(r"tracing::debug!\(.*?\);", "", source, flags=re.S)
    expected = """
pub(super) fn optimize_unit_groups_cached<'a>(
    groups: impl IntoIterator<
        Item = (
            &'a AbsoluteAddr,
            &'a mut Vec<ExecutionUnit<RegionedAbsoluteAddr>>,
        ),
    >,
    options: &PassOptions,
    optimize: impl FnOnce(&mut [ExecutionUnit<RegionedAbsoluteAddr>]),
) {
    let mut groups: crate::HashMap<_, _> = groups
        .into_iter()
        .map(|(&addr, units)| (addr, units))
        .collect();
    let timing = options.optimize_options.diagnostics.pass_timing;
    let total_start = timing.then(crate::timing::now);
    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct UnitShape {
        entry: BlockId,
        blocks: usize,
        registers: usize,
        instructions: usize,
    }
    fn shape(units: &[ExecutionUnit<RegionedAbsoluteAddr>]) -> Vec<UnitShape> {
        units
            .iter()
            .map(|unit| UnitShape {
                entry: unit.entry_block_id,
                blocks: unit.blocks.len(),
                registers: unit.register_map.len(),
                instructions: unit
                    .blocks
                    .values()
                    .map(|block| block.instructions.len())
                    .sum(),
            })
            .collect()
    }
    struct EquivalenceClass {
        representative: AbsoluteAddr,
        aliases: Vec<AbsoluteAddr>,
        shape: Vec<UnitShape>,
        fingerprint: u64,
    }
    let mut addresses = groups.keys().copied().collect::<Vec<_>>();
    addresses.sort_unstable();
    let mut classes: Vec<EquivalenceClass> = Vec::new();
    for address in addresses {
        let candidate_shape = shape(groups[&address]);
        let candidate_fingerprint = fingerprint(groups[&address]);
        if let Some(class) = classes.iter_mut().find(|class| {
            class.shape SHAPE candidate_shape
                && class.fingerprint HASH candidate_fingerprint
                && groups[&class.representative] BODY groups[&address]
        }) {
            class.aliases.push(address);
        } else {
            classes.push(EquivalenceClass {
                representative: address,
                aliases: Vec::new(),
                shape: candidate_shape,
                fingerprint: candidate_fingerprint,
            });
        }
    }
    let aliases = classes
        .iter()
        .map(|class| class.aliases.len())
        .sum::<usize>();
    if let Some(start) = total_start {}
    for class in &classes {
        for alias in &class.aliases {
            **groups
                .get_mut(alias)
                .expect("equivalence-class alias must exist") = Vec::new();
        }
    }
    let mut units = Vec::new();
    let mut counts = Vec::with_capacity(classes.len());
    for class in &classes {
        let group = std::mem::take(
            *groups
                .get_mut(&class.representative)
                .expect("equivalence-class representative must exist"),
        );
        counts.push(group.len());
        units.extend(group);
    }
    optimize(&mut units);
    let mut optimized = units.into_iter();
    for (class, count) in classes.iter().zip(counts) {
        **groups
            .get_mut(&class.representative)
            .expect("equivalence-class representative must exist") =
            optimized.by_ref().SLICE(count).collect();
    }
    for class in classes {
        if NEGATE class.aliases.is_empty() {
            continue;
        }
        for alias in class.aliases {
            let optimized = groups[&class.representative].clone();
            **groups
                .get_mut(&alias)
                .expect("equivalence-class alias must exist") = optimized;
        }
    }
    if let Some(start) = total_start {}
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    for name in ("SHAPE", "HASH", "BODY"):
        pattern = pattern.replace(name, "([!=]=)")
    pattern = pattern.replace("SLICE", "(take|skip)").replace("NEGATE", "(!?)")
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
            ("optimizer::pipeline::cache::optimize_unit_groups_cached::", ""),
            ("std::slice::", ""),
            ("AbsoluteAddr, &'a mut Vec<ExecutionUnit<RegionedAbsoluteAddr>>", "Abs, &'a mut Vec<EU>"),
            ("HashMap<Abs, &mut Vec<EU>, H>", "Groups"),
            ("std::iter::", ""),
            ("ExecutionUnit<RegionedAbsoluteAddr>", "EU"),
            ("EquivalenceClass", "Class"),
            ("policy::", ""),
        ):
            line = line.replace(old, new)
        return re.sub(r"\{closure@crates/celox-sir-opt/src/optimizer/pipeline/cache\.rs:\d+:\d+: \d+:\d+\}",
                      "Closure", line)

    return PathReader({k: normalize(v) for k, v in blocks(text, name).items()})


def complete(p):
    if p.seen != p.graph.keys():
        raise ValueError("unaccounted SIR cache blocks")
    return p.bound


def grouping(text):
    p = reader(text, RUN)

    # Index the mutable groups by address before collecting their keys
    p.call("$dropOptimize = const false; $dropAddresses = const false; $dropClasses = const false; $dropShape = "
           "const false; $dropEmpty = const false; $dropUnits = const false; $dropCounts = const false; "
           "$dropTaken = const false; $dropRun = const false; $dropChunk = const false; $dropCopy = const "
           "false; $dropAlias = const false; $dropOptimize = const true; $inputs = <impl IntoIterator<Item = "
           "(&'a Abs, &'a mut Vec<EU>)> as IntoIterator>::into_iter(copy _1)")
    p.call("$map = <<impl IntoIterator<Item = (&'a Abs, &'a mut Vec<EU>)> as IntoIterator>::IntoIter as "
           "Iterator>::map::<(Abs, &mut Vec<EU>), Closure>(move $inputs, const ZeroSized: Closure)")
    p.call("$groups = <Map<<impl IntoIterator<Item = (&'a Abs, &'a mut Vec<EU>)> as IntoIterator>::IntoIter, "
           "Closure> as Iterator>::collect::<Groups>(move $map)")
    p.call("$_a = copy ((((*_2).2: OptimizeOptions).11: SirDiagnostics).0: bool); $_b = core::bool::<impl "
           "bool>::then::<imp::Instant, fn() -> imp::Instant {now}>(copy $_a, now)")
    p.call("$_a = &$groups; $keys = HashMap::<Abs, &mut Vec<EU>, H>::keys(move $_a)")
    p.call("$copied = <hash_map::Keys<'_, Abs, &mut Vec<EU>> as Iterator>::copied::<'_, Abs>(move $keys)")
    p.call("$addresses = <Copied<hash_map::Keys<'_, Abs, &mut Vec<EU>>> as Iterator>::collect::<Vec<Abs>>(move "
           "$copied)")
    p.call("$dropAddresses = const true; $_a = &mut $addresses; $sorted = <Vec<Abs> as "
           "DerefMut>::deref_mut(move $_a)")
    p.call("$_a = core::slice::<impl [Abs]>::sort_unstable(copy $sorted)")
    p.call("$classes = Vec::<Class>::new()")
    p.call("$dropClasses = const true; $dropAddresses = const false; $_a = move $addresses; $addressIter = "
           "<Vec<Abs> as IntoIterator>::into_iter(move $_a)")
    p.block("$loopAddr = move $addressIter; goto -> @nextAddress;")
    p.at("nextAddress").call("$_a = &mut $loopAddr; $item = <IntoIter<Abs> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($item); switchInt(move $_a) -> [0: @ready, 1: @classify, otherwise: "
            "@unreachable];")
    p.at("unreachable").block("unreachable;")

    # Read both prefilters before searching the existing classes
    p.at("classify").call("$addr = copy (($item as Some).0: Abs); $_a = &$groups; $_b = &$addr; $shapeRef = "
                          "<Groups as Index<&Abs>>::index(move $_a, copy $_b)")
    p.call("$_a = no_retag copy (*$shapeRef); $_b = &(*$_a); $shapeUnits = <Vec<EU> as Deref>::deref(move $_b)")
    p.call("$shape = shape(copy $shapeUnits)")
    p.call("$dropShape = const true; $_a = &$groups; $_b = &$addr; $hashRef = <Groups as "
           "Index<&Abs>>::index(move $_a, copy $_b)")
    p.call("$_a = no_retag copy (*$hashRef); $_b = &(*$_a); $hashUnits = <Vec<EU> as Deref>::deref(move $_b)")
    p.call("$fingerprint = fingerprint(copy $hashUnits)")
    p.call("$_a = &mut $classes; $slice = <Vec<Class> as DerefMut>::deref_mut(move $_a)")
    p.call("$scan = core::slice::<impl [Class]>::iter_mut(copy $slice)")
    p.call("$_a = &mut $scan; $_b = &$shape; $_c = &$fingerprint; $_d = &$groups; $_e = &$addr; $_f = Closure { "
           "candidate_shape: move $_b, candidate_fingerprint: move $_c, groups: move $_d, address: move $_e }; "
           "$found = <IterMut<'_, Class> as Iterator>::find::<Closure>(move $_a, move $_f)")
    p.block("$_a = discriminant($found); switchInt(move $_a) -> [1: @reuse, 0: @fresh, otherwise: @unreachable];")
    p.at("ready").call("drop($loopAddr)")
    diagnostics(p, "<&Vec<Class> as IntoIterator>::into_iter(")

    # Discard all aliases before the first representative moves
    p.call("$_a = &$classes; $allClasses = <&Vec<Class> as IntoIterator>::into_iter(move $_a)")
    p.block("$inspect = move $allClasses; goto -> @clearLoop;")

    # Append to the matching class or create a new representative
    p.at("reuse").call("$_a = move (($found as Some).0: &mut Class); $_b = &mut ((*$_a).1: Vec<Abs>); $_c = "
                       "Vec::<Abs>::push(move $_b, copy $addr)")
    p.block("goto -> @release;")
    p.at("fresh").call("$appendClass = &mut $classes; $emptyAliases = Vec::<Abs>::new()")
    p.call("$dropShape = const false; $_a = move $shape; $_b = Class { representative: copy $addr, aliases: "
           "move $emptyAliases, shape: move $_a, fingerprint: copy $fingerprint }; $_c = "
           "Vec::<Class>::push(move $appendClass, move $_b)")
    p.block("goto -> @release;")
    p.at("release").block("switchInt(copy $dropShape) -> [0: @advance, otherwise: @_next];")
    p.block("drop($shape) -> [return: @advance, unwind: @_cleanup];")
    p.at("advance").block("$dropShape = const false; goto -> @nextAddress;")
    p.at("clearLoop").call("$_a = &mut $inspect; $current = <Iter<'_, Class> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($current); switchInt(move $_a) -> [0: @allocate, 1: @hasAliases, otherwise: "
            "@unreachable];")
    p.at("hasAliases").call("$_a = copy (($current as Some).0: &Class); $_b = &((*$_a).1: Vec<Abs>); $aliases = "
                            "<&Vec<Abs> as IntoIterator>::into_iter(move $_b)")
    p.block("$aliasCursor = move $aliases; goto -> @clearAlias;")
    p.at("allocate").call("$units = Vec::<EU>::new()")
    p.call("$dropUnits = const true; $_a = &$classes; $classCount = Vec::<Class>::len(move $_a)")
    p.call("$counts = Vec::<usize>::with_capacity(move $classCount)")
    p.call("$dropCounts = const true; $_a = &$classes; $classList = <&Vec<Class> as "
           "IntoIterator>::into_iter(move $_a)")
    p.block("$gather = move $classList; goto -> @gatherLoop;")
    p.at("clearAlias").call("$_a = &mut $aliasCursor; $alias = <Iter<'_, Abs> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($alias); switchInt(move $_a) -> [0: @clearLoop, 1: @removeAlias, otherwise: "
            "@unreachable];")
    p.at("removeAlias").call("$remove = copy (($alias as Some).0: &Abs); $empty = Vec::<EU>::new()")
    p.call("$dropEmpty = const true; $_a = &mut $groups; $target = HashMap::<Abs, &mut Vec<EU>, "
           "H>::get_mut::<Abs>(move $_a, copy $remove)")
    p.call("$_a = const \"equivalence-class alias must exist\"; $dest = Option::<&mut &mut Vec<EU>>::expect(move "
           "$target, move $_a)")
    p.call("$_a = no_retag copy (*$dest); drop((*$_a))")
    p.block("$_a = no_retag copy (*$dest); $dropEmpty = const false; (*$_a) = move $empty; $dropEmpty = const "
            "false; goto -> @clearAlias;")
    p.at("gatherLoop").call("$_a = &mut $gather; $head = <Iter<'_, Class> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($head); switchInt(move $_a) -> [0: @optimizeNow, 1: @takeGroup, otherwise: "
            "@unreachable];")

    # Record the length of every representative, including empty slices
    p.at("takeGroup").call("$_a = copy (($head as Some).0: &Class); $_b = &mut $groups; $_c = &((*$_a).0: Abs); "
                           "$next = HashMap::<Abs, &mut Vec<EU>, H>::get_mut::<Abs>(move $_b, copy $_c)")
    p.call("$_a = const \"equivalence-class representative must exist\"; $taken = Option::<&mut &mut "
           "Vec<EU>>::expect(move $next, move $_a)")
    p.call("$_a = no_retag copy (*$taken); $group = std::mem::take::<Vec<EU>>(copy $_a)")
    p.call("$dropTaken = const true; $sizes = &mut $counts; $_a = &$group; $length = Vec::<EU>::len(move $_a)")
    p.call("$_a = Vec::<usize>::push(move $sizes, move $length)")
    p.call("$_a = &mut $units; $dropTaken = const false; $_b = move $group; $_c = <Vec<EU> as "
           "Extend<EU>>::extend::<Vec<EU>>(move $_a, move $_b)")
    p.block("$dropTaken = const false; goto -> @gatherLoop;")

    # The callback receives a slice, so it cannot resize the vector
    p.at("optimizeNow").call("$dropOptimize = const false; $dropRun = const true; $optimize = move _3; $_a = "
                             "&mut $units; $batch = <Vec<EU> as DerefMut>::deref_mut(copy $_a)")
    p.call("$_a = (copy $batch,); $dropRun = const false; $_b = <impl FnOnce(&mut [EU]) as FnOnce<(&mut "
           "[EU],)>>::call_once(move $optimize, move $_a)")
    p.call("$dropRun = const false; $dropUnits = const false; $_a = move $units; $result = <Vec<EU> as "
           "IntoIterator>::into_iter(move $_a)")
    p.call("$_a = &$classes; $view = <Vec<Class> as Deref>::deref(move $_a)")
    p.call("$reps = core::slice::<impl [Class]>::iter(copy $view)")
    p.call("$dropCounts = const false; $_a = move $counts; $zipPairs = <Iter<'_, Class> as "
           "Iterator>::zip::<Vec<usize>>(move $reps, move $_a)")
    p.call("$pairs = <Zip<Iter<'_, Class>, IntoIter<usize>> as IntoIterator>::into_iter(move $zipPairs)")
    p.block("$chunks = move $pairs; goto -> @chunkLoop;")

    # Split by the recorded lengths, in the original class order
    p.at("chunkLoop").call("$_a = &mut $chunks; $pair = <Zip<Iter<'_, Class>, IntoIter<usize>> as "
                           "Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($pair); switchInt(move $_a) -> [0: @cloned, 1: @chunkFound, otherwise: "
            "@unreachable];")
    p.at("chunkFound").call("$representative = copy ((($pair as Some).0: (&Class, usize)).0: &Class); $count = "
                            "copy ((($pair as Some).0: (&Class, usize)).1: usize); $_a = &mut $result; "
                            "$remaining = <IntoIter<EU> as Iterator>::by_ref(move $_a)")
    p.call("$chunk = <&mut IntoIter<EU> as Iterator>::%method(copy $remaining, copy $count)")
    p.call("$rebuilt = <%iterator<&mut IntoIter<EU>> as Iterator>::collect::<Vec<EU>>(move $chunk)")
    p.call("$dropChunk = const true; $_a = &mut $groups; $_b = &((*$representative).0: Abs); $original = "
           "HashMap::<Abs, &mut Vec<EU>, H>::get_mut::<Abs>(move $_a, copy $_b)")
    p.call("$_a = const \"equivalence-class representative must exist\"; $write = Option::<&mut &mut "
           "Vec<EU>>::expect(move $original, move $_a)")
    p.call("$_a = no_retag copy (*$write); drop((*$_a))")
    p.block("$_a = no_retag copy (*$write); $dropChunk = const false; (*$_a) = move $rebuilt; $dropChunk = "
            "const false; goto -> @chunkLoop;")
    p.at("cloned").call("drop($chunks)")
    p.call("$dropClasses = const false; $_a = move $classes; $classesIter = <Vec<Class> as "
           "IntoIterator>::into_iter(move $_a)")
    p.block("$distribute = move $classesIter; goto -> @copyLoop;")
    p.at("copyLoop").call("$_a = &mut $distribute; $originalClass = <IntoIter<Class> as Iterator>::next(copy "
                          "$_a)")
    p.block("$_a = discriminant($originalClass); switchInt(move $_a) -> [0: @finish, 1: @copyClass, otherwise: "
            "@unreachable];")

    # Restore aliases by cloning the corresponding optimized group
    p.at("copyClass").call("$dropAlias = const true; $classValue = move (($originalClass as Some).0: Class); "
                           "$_a = &($classValue.1: Vec<Abs>); $none = Vec::<Abs>::is_empty(move $_a)")
    p.block("switchInt(move $none) -> [0: @nonempty, otherwise: @skipCopy];")
    p.at("finish").call("drop($distribute)")
    diagnostics(p, "drop(")
    p.call("drop($result)")
    p.call("$dropCounts = const false; $dropUnits = const false; $dropClasses = const false; $dropAddresses = "
           "const false; drop($groups)")
    p.block("return;")
    flipped = "drop(" in p.graph[p.bound["nonempty"]]
    p.at("nonempty" if flipped else "skipCopy").call("drop($classValue)")
    p.block("$dropAlias = const false; goto -> @copyLoop;")
    p.at("skipCopy" if flipped else "nonempty").call("$dropAlias = const false; $_a = move ($classValue.1: Vec<Abs>); $members = "
                           "<Vec<Abs> as IntoIterator>::into_iter(move $_a)")
    p.block("$targets = move $members; goto -> @aliasLoop;")
    p.at("aliasLoop").call("$_a = &mut $targets; $data = <IntoIter<Abs> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($data); switchInt(move $_a) -> [0: @classDone, 1: @copyAlias, otherwise: "
            "@unreachable];")
    p.at("copyAlias").call("$recipient = copy (($data as Some).0: Abs); $_a = &$groups; $_b = &($classValue.0: "
                           "Abs); $ref = <Groups as Index<&Abs>>::index(move $_a, copy $_b)")
    p.call("$_a = no_retag copy (*$ref); $_b = &(*$_a); $output = <Vec<EU> as Clone>::clone(move $_b)")
    p.call("$dropCopy = const true; $copy = move $output; $_a = &mut $groups; $_b = &$recipient; $slot = "
           "HashMap::<Abs, &mut Vec<EU>, H>::get_mut::<Abs>(move $_a, copy $_b)")
    p.call("$_a = const \"equivalence-class alias must exist\"; $replace = Option::<&mut &mut "
           "Vec<EU>>::expect(move $slot, move $_a)")
    p.call("$_a = no_retag copy (*$replace); drop((*$_a))")
    p.block("$_a = no_retag copy (*$replace); $dropCopy = const false; (*$_a) = move $copy; $dropCopy = const "
            "false; goto -> @aliasLoop;")
    p.at("classDone").call("drop($targets)")
    p.call("drop(($classValue.2: Vec<UnitShape>))")
    p.block("$dropAlias = const false; goto -> @copyLoop;")
    graph = complete(p)
    if graph["iterator"] != graph["method"].capitalize():
        raise ValueError("inconsistent group iterator type")
    return graph["method"], "!" if flipped else ""


def from_mir(text):
    p = reader(text, RUN + "::{closure#0}")
    p.block("$_a = no_retag copy (_2.0: &Abs); $_b = copy (*$_a); $_c = move (_2.1: &mut Vec<EU>); _0 = (copy "
            "$_b, copy $_c); return;")
    complete(p)
    p = reader(text, MATCH)
    p.normal("$_a = no_retag copy (*_2); $_b = &((*$_a).2: Vec<UnitShape>); $_c = no_retag copy ((*_1).0: "
             "&Vec<UnitShape>); $sameShape = <Vec<UnitShape> as PartialEq>::%shapeOp(move $_b, copy $_c)")
    p.block("switchInt(move $sameShape) -> [0: @different, otherwise: @_next];")
    p.block("$_a = no_retag copy (*_2); $_b = copy ((*$_a).3: u64); $_c = no_retag copy ((*_1).1: &u64); $_d = "
            "copy (*$_c); $_e = %hashOp(move $_b, move $_d); switchInt(move $_e) -> [0: @different, otherwise: "
            "@_next];")
    p.normal("$_a = no_retag copy ((*_1).2: &Groups); $_b = no_retag copy (*_2); $_c = &((*$_b).0: Abs); "
             "$source = <Groups as Index<&Abs>>::index(copy $_a, copy $_c)")
    p.normal("$_a = no_retag copy ((*_1).2: &Groups); $_b = no_retag copy ((*_1).3: &Abs); $candidate = <Groups "
             "as Index<&Abs>>::index(copy $_a, copy $_b)")
    p.block("_0 = <&mut Vec<EU> as PartialEq>::%bodyOp(copy $source, copy $candidate) -> [return: @done, unwind "
            "continue];")
    p.at("different").block("_0 = const %reject; goto -> @done;")
    p.at("done").block("return;")
    test = complete(p)
    if test["reject"] != "false":
        raise ValueError("pre-filter mismatch should not reuse a group")
    eq = {"eq": "==", "ne": "!="}
    return (eq[test["shapeOp"]], eq[test["hashOp"].lower()], eq[test["bodyOp"]], *grouping(text))


def emit(data):
    shape, fingerprint, body, method, negate = data
    eq = {"==": "same", "!=": "!same"}
    return f"""
namespace Optimizer.Projected.Grouping

def shape (same : Bool) := {eq[shape]}
def fingerprint (same : Bool) := {eq[fingerprint]}
def bodies (same : Bool) := {eq[body]}
def reuse (s f b : Bool) := shape s && fingerprint f && bodies b
def chunk {{α : Type}} (count : Nat) (units : List α) := units.{ "take" if method == "take" else "drop" } count
def skip (empty : Bool) := {negate}empty

theorem grouping_shape (b : Bool) : shape b = b := by rfl
theorem grouping_hash (b : Bool) : fingerprint b = b := by rfl
theorem grouping_body (b : Bool) : bodies b = b := by rfl
theorem grouping_chunk {{α : Type}} (n : Nat) (xs : List α) : chunk n xs = xs.take n := by rfl
theorem grouping_skip (b : Bool) : skip b = b := by rfl

#print axioms grouping_shape
#print axioms grouping_hash
#print axioms grouping_body
#print axioms grouping_chunk
#print axioms grouping_skip
end Optimizer.Projected.Grouping
"""
