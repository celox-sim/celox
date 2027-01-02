"""Extract range coalescing and the direct stable-store overlap query."""

import re

from segment_rules import method
from typed_rules import PathReader, blocks


def insert(text):
    return method(text, "insert")


def key(text):
    return insert(text) + "::{closure#0}"


def query(text):
    return method(text, "overlaps")


def compare(text):
    return query(text) + "::{closure#0}::{closure#0}"


def from_source(_function, one, path):
    contents = path.read_text()
    source = "".join(one(rf"(?ms)^\x20{{4}}(?:pub\(crate\)\s+)?fn\s+{name}\(.*?^\x20{{4}}\}}", contents)
                     for name in ("insert", "overlaps", "contains_addr"))
    expected = """
    fn insert(&mut self, addr: AbsoluteAddr, start: usize, end: usize) {
        if start EMPTY end {
            return;
        }
        let ranges = self.ranges.entry(addr).or_default();
        ranges.push((start, end));
        ranges.sort_unstable_by_key(|range| range.KEY);
        let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
        for &(start, end) in ranges.iter() {
            if let Some(last) = merged.last_mut()
                && start JOIN last.1
            {
                last.1 = last.1.COMBINE(end);
            } else {
                merged.push((start, end));
            }
        }
        *ranges = merged;
    }

    pub(crate) fn overlaps(&self, addr: AbsoluteAddr, start: usize, bits: usize) -> bool {
        let end = start.ENDOP(bits);
        self.ranges.get(&addr).is_some_and(|ranges| {
            ranges
                .iter()
                .any(|&(hazard_start, hazard_end)| start LEFT hazard_end && hazard_start RIGHT end)
        })
    }

    pub(crate) fn contains_addr(&self, addr: AbsoluteAddr) -> bool {
        self.ranges
            .get(&addr)
            .is_some_and(|ranges| !ranges.is_empty())
    }
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    for name in ("EMPTY", "JOIN", "LEFT", "RIGHT"):
        pattern = pattern.replace(name, "([<>]=?)")
    pattern = pattern.replace("KEY", "([01])").replace("COMBINE", "(max|min)")
    pattern = pattern.replace("ENDOP", "(saturating_add|saturating_sub)")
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
            ("HashMap<Abs, Vec<(usize, usize)>, H>", "Ranges"),
            ("HashMap::<Abs, Vec<(usize, usize)>, H>", "Ranges"),
            ("Vec<(usize, usize)>", "List"),
            ("Vec::<(usize, usize)>", "List"),
            ("(usize, usize)", "Span"),
            ("hash_map::Entry::<'_, Abs, List>", "Entry"),
        ):
            line = line.replace(old, new)
        return re.sub(r"\{closure@crates/celox-sir-opt/src/optimizer/passes/memory/commit_ops\.rs:\d+:\d+: \d+:\d+\}",
                      "Closure", line)

    return PathReader({k: normalize(v) for k, v in blocks(text, name).items()})


def complete(p):
    if p.seen != p.graph.keys():
        raise ValueError("unaccounted coalescing blocks")
    return p.bound


def from_mir(text):
    p = reader(text, insert(text))
    p.block("$dropResult = const false; $_a = %dropTest(copy _3, copy _4); switchInt(move $_a) -> [0: @add, "
            "otherwise: @discard];")
    p.at("discard").block("_0 = const (); goto -> @done;")
    p.at("add").normal("$_a = &mut ((*_1).0: Ranges); $entry = Ranges::entry(move $_a, copy _2)")
    p.normal("$ranges = Entry::or_default(move $entry)")
    p.normal("$_a = (copy _3, copy _4); $_b = List::push(copy $ranges, move $_a)")
    p.normal("$buffer = <List as DerefMut>::deref_mut(copy $ranges)")
    p.normal("$_a = core::slice::<impl [Span]>::sort_unstable_by_key::<usize, Closure>(copy $buffer, const "
             "ZeroSized: Closure)")
    p.normal("$_a = &(*$ranges); $length = List::len(move $_a)")
    p.normal("$dropResult = const true; $merged = List::with_capacity(move $length)")
    p.call("$_a = &(*$ranges); $source = <List as Deref>::deref(move $_a)")
    p.call("$input = core::slice::<impl [Span]>::iter(copy $source)")
    p.call("$rows = <Iter<'_, Span> as IntoIterator>::into_iter(move $input)")
    p.block("$cursor = move $rows; goto -> @iterate;")
    p.at("iterate").call("$_a = &mut $cursor; $nextRow = <Iter<'_, Span> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($nextRow); switchInt(move $_a) -> [0: @finish, 1: @unpack, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("unpack").call("$_a = no_retag copy (($nextRow as Some).0: &Span); $start = copy ((*$_a).0: usize); "
                        "$_b = no_retag copy (($nextRow as Some).0: &Span); $end = copy ((*$_b).1: usize); $_c "
                        "= &mut $merged; $tail = <List as DerefMut>::deref_mut(move $_c)")
    p.call("$maybeLast = core::slice::<impl [Span]>::last_mut(copy $tail)")
    p.block("$_a = discriminant($maybeLast); switchInt(move $_a) -> [1: @extend, 0: @push, otherwise: @bad];")
    p.at("finish").call("$dropResult = const false; $result = move $merged; drop((*$ranges))")
    p.block("(*$ranges) = move $result; _0 = const (); $dropResult = const false; goto -> @done;")
    p.at("extend").block("$last = move (($maybeLast as Some).0: &mut Span); $_a = copy ((*$last).1: usize); $_b "
                         "= %touch(copy $start, move $_a); switchInt(move $_b) -> [0: @push, otherwise: @_next];")
    p.call("$_a = copy ((*$last).1: usize); $stop = <usize as Ord>::%combine(move $_a, copy $end)")
    p.block("((*$last).1: usize) = move $stop; goto -> @iterate;")
    p.at("push").call("$_a = &mut $merged; $_b = (copy $start, copy $end); $_c = List::push(move $_a, move $_b)")
    p.block("goto -> @iterate;")
    p.at("done").block("return;")
    add = complete(p)
    p = reader(text, key(text))
    p.block("_0 = copy ((*_2).%key: usize); return;")
    index = complete(p)["key"]
    p = reader(text, query(text))
    p.normal("$stop = core::num::<impl usize>::%endOp(copy _3, copy _4)")
    p.normal("$_a = &((*_1).0: Ranges); $_b = &_2; $rows = Ranges::get::<Abs>(move $_a, copy $_b)")
    p.normal("$_a = &_3; $_b = &$stop; $_c = Closure { start: move $_a, end: move $_b }; _0 = "
             "Option::<&List>::is_some_and::<Closure>(move $rows, move $_c)")
    p.block("return;")
    end = complete(p)["endOp"]
    p = reader(text, query(text) + "::{closure#0}")
    p.normal("$slice = <List as Deref>::deref(copy _2)")
    p.normal("$iter = core::slice::<impl [Span]>::iter(copy $slice)")
    p.normal("$_a = &mut $iter; $_b = no_retag copy (_1.0: &usize); $_c = no_retag copy (_1.1: &usize); $_d = "
             "Closure { start: copy $_b, end: copy $_c }; _0 = <Iter<'_, Span> as "
             "Iterator>::any::<Closure>(move $_a, move $_d)")
    p.block("return;")
    complete(p)
    p = reader(text, compare(text))
    p.block("$start = copy ((*_2).0: usize); $_a = copy ((*_2).1: usize); $_b = no_retag copy ((*_1).0: "
            "&usize); $_c = copy (*$_b); $_d = %left(move $_c, copy $_a); switchInt(move $_d) -> [0: @disjoint, "
            "otherwise: @second];")
    p.at("second").block("$_a = no_retag copy ((*_1).1: &usize); $_b = copy (*$_a); _0 = %right(copy $start, "
                         "move $_b); goto -> @done;")
    p.at("disjoint").block("_0 = const false; goto -> @done;")
    p.at("done").block("return;")
    overlap = complete(p)
    contains = method(text, "contains_addr")
    p = reader(text, contains)
    p.normal("$_a = &((*_1).0: Ranges); $_b = &_2; $entry = Ranges::get::<Abs>(move $_a, copy $_b)")
    p.normal("_0 = Option::<&List>::is_some_and::<Closure>(move $entry, const ZeroSized: Closure)")
    p.block("return;")
    complete(p)
    p = reader(text, contains + "::{closure#0}")
    p.normal("$empty = List::is_empty(copy _2)")
    p.block("_0 = Not(move $empty); return;")
    complete(p)
    cmp = {"Ge": ">=", "Gt": ">", "Le": "<=", "Lt": "<"}
    return (cmp[add["dropTest"]], index, cmp[add["touch"]], add["combine"], end,
            cmp[overlap["left"]], cmp[overlap["right"]])


def emit(data):
    empty, key, join, combine, end, left, right = data
    cmp = {"<": "<", ">": ">", "<=": "≤", ">=": "≥"}
    op = {"saturating_add": "min _limit (a + n)", "saturating_sub": "a - n"}[end]
    return f"""
namespace Optimizer.Projected.Coalesce

def discard (a b : Nat) := decide (a {cmp[empty]} b)
def key (r : Nat × Nat) := r.{int(key) + 1}
def touch (a b : Nat) := decide (a {cmp[join]} b)
def combine (a b : Nat) := {combine} a b
def stop (_limit a n : Nat) := {op}
def left (a b : Nat) := decide (a {cmp[left]} b)
def right (a b : Nat) := decide (a {cmp[right]} b)

theorem coalesce_discard (a b : Nat) : discard a b = decide (a ≥ b) := by rfl
theorem coalesce_key (r : Nat × Nat) : key r = r.1 := by rfl
theorem coalesce_touch (a b : Nat) : touch a b = decide (a ≤ b) := by rfl
theorem coalesce_combine (a b : Nat) : combine a b = max a b := by rfl
theorem coalesce_stop (limit a n : Nat) : stop limit a n = min limit (a + n) := by rfl
theorem coalesce_left (a b : Nat) : left a b = decide (a < b) := by rfl
theorem coalesce_right (a b : Nat) : right a b = decide (a < b) := by rfl
#print axioms coalesce_discard
#print axioms coalesce_key
#print axioms coalesce_touch
#print axioms coalesce_combine
#print axioms coalesce_stop
#print axioms coalesce_left
#print axioms coalesce_right
end Optimizer.Projected.Coalesce
"""
