"""Project whole-event scheduling, hazard scope and both mutation loops."""

import re

from typed_rules import PathReader, blocks

RUN = "optimize_unified_commit_groups"
SINK = "pass_commit_sinking::run_complete_event"
INLINE = "pass_inline_commit_forwarding::run_complete_event"
NAMES = ("optimize_commit_sinking_with_hazards", "inline_commit_forwarding_with_hazards")


def from_source(function, one, runner, sink, inline):
    body = one(r"(?ms)^fn\s+optimize_unified_commit_groups<'a>\(.*?^\}", runner.read_text())
    expected = """
fn optimize_unified_commit_groups<'a>(
    groups: impl IntoIterator<
        Item = (
            &'a AbsoluteAddr,
            &'a mut Vec<ExecutionUnit<RegionedAbsoluteAddr>>,
        ),
    >,
    sink: bool,
    forward: bool,
) {
    if !sink && !forward {
        return;
    }
    for (_, units) in groups {
        if units.is_empty() {
            continue;
        }
        if SCHEDULE {
            commit_ops::schedule_pending_writes(units);
        }
        let hazards = if units.len() == COUNT {
            commit_ops::direct_stable_store_hazards(&units[0])
        } else {
            let (merged, _) = crate::ir::merge_sir_eus(units);
            commit_ops::direct_stable_store_hazards(&merged)
        };
        if SINK {
            pass_commit_sinking::run_complete_event(units, &hazards);
        }
        if INLINE {
            pass_inline_commit_forwarding::run_complete_event(units, &hazards);
        }
    }
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected)).replace("COUNT", r"(\d+)")
    for name in ("SCHEDULE", "SINK", "INLINE"):
        pattern = pattern.replace(name, "(sink|forward)")
    flags = one("^" + pattern + "$", re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", body)))
    driver = """
pub(in crate::optimizer) fn run_complete_event(
    units: &mut [ExecutionUnit<RegionedAbsoluteAddr>],
    hazards: &DirectStableStoreHazards,
) {
    for unit in units {
        ACTION(unit, hazards);
    }
}
    """
    loop = re.escape(re.sub(r"\s+", "", driver)).replace("ACTION", "(" + "|".join(NAMES) + ")")
    return flags + tuple(one("^" + loop + "$", function(path, "run_complete_event")) for path in (sink, inline))


def reader(text, name):
    def normalize(line):
        for old, new in (
            ("celox_design::", ""),
            ("celox_sir::", ""),
            ("std::vec::", ""),
            ("RegionedAbsoluteAddrBase<StateObjectId>", "Addr"),
            ("AbsoluteAddrBase<StateObjectId>", "Abs"),
            ("ExecutionUnit<Addr>", "EU"),
        ):
            line = line.replace(old, new)
        return line

    return PathReader({k: normalize(v) for k, v in blocks(text, name).items()})


def complete(p):
    if p.seen != p.graph.keys():
        raise ValueError("unaccounted event dispatch blocks")
    return p.bound


def driver(text, name):
    p = reader(text, name)
    p.normal("$units = <&mut [EU] as IntoIterator>::into_iter(copy _1)")
    p.block("$it = move $units; goto -> @next;")
    p.at("next").normal("$_a = &mut $it; $opt = <std::slice::IterMut<'_, EU> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($opt); switchInt(move $_a) -> [0: @end, 1: @apply, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("apply").block("$_a = move (($opt as Some).0: &mut EU); $_b = %applyUnit(copy $_a, copy _2) "
                        "-> [return: @next, unwind continue];")
    p.at("end").block("_0 = const (); return;")
    return complete(p)["applyUnit"]


def from_mir(text):
    p = reader(text, RUN)
    p.block("switchInt(copy _2) -> [0: @_next, otherwise: @start];")
    p.block("switchInt(copy _3) -> [0: @_next, otherwise: @start];")
    p.block("_0 = const (); drop(_1) -> [return: @done, unwind continue];")
    p.at("start").normal("$_a = move _1; $groups = <impl IntoIterator<Item = (&'a AbsoluteAddr, &'a mut "
                         "Vec<ExecutionUnit<RegionedAbsoluteAddr>>)> as IntoIterator>::into_iter(move $_a)")
    p.block("$iter = move $groups; goto -> @next;")
    p.at("next").call("$_a = &mut $iter; $item = <<impl IntoIterator<Item = (&'a AbsoluteAddr, &'a mut "
                      "Vec<ExecutionUnit<RegionedAbsoluteAddr>>)> as IntoIterator>::IntoIter as "
                      "Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($item); switchInt(move $_a) -> [0: @close, 1: @address, otherwise: @impossible];")
    p.at("impossible").block("unreachable;")
    p.at("address").call("$units = move ((($item as Some).0: (&Abs, &mut Vec<EU>)).1: &mut Vec<EU>); $_a = "
                         "&(*$units); $empty = Vec::<EU>::is_empty(move $_a)")
    p.block("switchInt(move $empty) -> [0: @_next, otherwise: @next];")
    p.block("switchInt(copy $pending) -> [0: @analyze, otherwise: @_next];")
    p.call("$scheduleUnits = <Vec<EU> as DerefMut>::deref_mut(copy $units)")
    p.call("$_a = schedule_pending_writes(copy $scheduleUnits)")
    p.block("goto -> @analyze;")
    p.at("close").block("_0 = const (); drop($iter) -> [return: @done, unwind continue];")
    p.at("analyze").call("$_a = &(*$units); $length = Vec::<EU>::len(move $_a)")
    p.block("$_a = Eq(move $length, const %count); switchInt(move $_a) -> [0: @multiple, otherwise: @single];")
    p.at("single").call("$_a = &(*$units); $first = <Vec<EU> as Index<usize>>::index(move $_a, const 0_usize)")
    p.call("$hazards = direct_stable_store_hazards(copy $first)")
    p.block("goto -> @sinkCheck;")
    p.at("multiple").call("$_a = &(*$units); $row = <Vec<EU> as Deref>::deref(move $_a)")
    p.call("$merged = merge_sir_eus::<Addr>(copy $row)")
    p.call("$event = move ($merged.0: EU); drop(($merged.1: Vec<BlockId>))")
    p.call("$_a = &$event; $hazards = direct_stable_store_hazards(copy $_a)")
    p.block("drop($event) -> [return: @sinkCheck, unwind: @_cleanup];")
    p.at("sinkCheck").block("switchInt(copy $sink) -> [0: @forwardCheck, otherwise: @_next];")
    p.call("$sinkUnits = <Vec<EU> as DerefMut>::deref_mut(copy $units)")
    p.call("$_a = &$hazards; $_b = pass_commit_sinking::run_complete_event(copy $sinkUnits, copy $_a)")
    p.block("goto -> @forwardCheck;")
    p.at("forwardCheck").block("switchInt(copy $forward) -> [0: @release, otherwise: @_next];")
    p.call("$forwardUnits = <Vec<EU> as DerefMut>::deref_mut(copy $units)")
    p.call("$_a = &$hazards; $_b = pass_inline_commit_forwarding::run_complete_event(copy $forwardUnits, copy "
           "$_a)")
    p.block("goto -> @release;")
    p.at("release").block("drop($hazards) -> [return: @next, unwind: @_cleanup];")
    p.at("done").block("return;")
    data = complete(p)
    flags = {"_2": "sink", "_3": "forward"}
    count = data["count"]
    if not re.fullmatch(r"\d+_usize", count):
        raise ValueError("unexpected event length test")
    return (flags[data["pending"]], count.removesuffix("_usize"), flags[data["sink"]],
            flags[data["forward"]], driver(text, SINK), driver(text, INLINE))


def emit(data):
    pending, count, sink, forward, one, two = data
    tag = dict(zip(NAMES, ("sink", "forward"), strict=True))
    return f"""
namespace Optimizer.Projected.Unified

inductive Op where
  | sink
  | forward

inductive Scope where
  | single
  | merged

def schedule (_sink _forward : Bool) := _{pending}
def analyze (n : Nat) := if n = {count} then Scope.single else Scope.merged
def first (_sink _forward : Bool) := _{sink}
def second (_sink _forward : Bool) := _{forward}
def before := Op.{tag[one]}
def afterPass := Op.{tag[two]}

theorem unified_pending (s f : Bool) : schedule s f = f := by rfl
theorem unified_count (n : Nat) :
    analyze n = (if n = 1 then Scope.single else Scope.merged) := by rfl
theorem unified_sink (s f : Bool) : first s f = s := by rfl
theorem unified_inline (s f : Bool) : second s f = f := by rfl
theorem unified_first : before = Op.sink := by rfl
theorem unified_last : afterPass = Op.forward := by rfl

#print axioms unified_pending
#print axioms unified_count
#print axioms unified_sink
#print axioms unified_inline
#print axioms unified_first
#print axioms unified_last
end Optimizer.Projected.Unified
"""
