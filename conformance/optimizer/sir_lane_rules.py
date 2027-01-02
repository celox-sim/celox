"""Project the parallel lane passes, their arguments and reassembly."""

import re

from typed_rules import PathReader, blocks

UNITS = "run_lane_units"
RUN = "optimize_parallel_units"
PUBLISH = "publish_parallel_ff_directly"


def from_source(_function, one, path):
    contents = path.read_text()
    source = "".join(one(rf"(?ms)^(?:pub\(super\)\s+)?fn\s+{name}\(.*?^\}}", contents)
                     for name in (UNITS, RUN, PUBLISH))
    expected = """
fn run_lane_units(
    units: &mut Vec<LaneUnit<RegionedAbsoluteAddr>>,
    passes: &ExecutionUnitPassManager,
    options: &PassOptions,
) {
    if units.is_empty() {
        return;
    }
    let lanes = units.iter().map(|unit| unit.lane).collect::<Vec<_>>();
    let mut plain = std::mem::take(units)
        .into_iter()
        .map(|unit| unit.unit)
        .collect::<Vec<_>>();
    passes.run_parallel(&mut plain, options);
    *units = lanes
        .into_iter()
        .zip(plain)
        .map(|(lane, unit)| LaneUnit::new(lane, unit))
        .collect();
}

pub(super) fn optimize_parallel_units(
    program: &mut OptimizationContext<'_>,
    comb_passes: &ExecutionUnitPassManager,
    eval_only_passes: &ExecutionUnitPassManager,
    apply_passes: &ExecutionUnitPassManager,
    options: &PassOptions,
) {
    let Some(parallel) = program.sir.parallel.as_mut() else {
        return;
    };
    run_lane_units(&mut parallel.observe, COMB, options);
    for kernel in parallel.events.values_mut() {
        run_lane_units(&mut kernel.FIRST, INITIAL, options);
        run_lane_units(&mut kernel.SECOND, LATER, options);
    }
}

pub(super) fn publish_parallel_ff_directly(program: &mut OptimizationContext<'_>) {
    let Some(parallel) = program.sir.parallel.as_mut() else {
        return;
    };
    for kernel in parallel.events.values_mut() {
        publish_kernel_directly(kernel);
    }
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    for key in ("COMB", "INITIAL", "LATER"):
        pattern = pattern.replace(key, "(comb_passes|eval_only_passes|apply_passes)")
    for key in ("FIRST", "SECOND"):
        pattern = pattern.replace(key, "(evaluations|applications)")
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
        ):
            line = line.replace(old, new)
        return re.sub(r"\{closure@crates/celox-sir-opt/src/optimizer/pipeline/parallel\.rs:\d+:\d+: \d+:\d+\}",
                      "Closure", line)

    return PathReader({k: normalize(v) for k, v in blocks(text, name).items()})


def complete(p):
    if p.seen != p.graph.keys():
        raise ValueError("unaccounted lane dispatch blocks")
    return p.bound


def from_mir(text):
    p = reader(text, UNITS)
    p.normal("$hasLanes = const false; $hasPlain = const false; $_a = &(*_1); $empty = "
             "Vec::<Lane>::is_empty(move $_a)")
    p.block("switchInt(move $empty) -> [0: @collect, otherwise: @skip];")
    p.at("skip").block("_0 = const (); goto -> @done;")
    p.at("collect").normal("$_a = &(*_1); $slice = <Vec<Lane> as Deref>::deref(move $_a)")
    p.normal("$iter = core::slice::<impl [Lane]>::iter(copy $slice)")
    p.normal("$indices = <Iter<'_, Lane> as Iterator>::map::<u32, Closure>(move $iter, const ZeroSized: Closure)")
    p.normal("$hasLanes = const true; $lanes = <Map<Iter<'_, Lane>, Closure> as "
             "Iterator>::collect::<Vec<u32>>(move $indices)")
    p.call("$taken = take::<Vec<Lane>>(copy _1)")
    p.call("$plainIter = <Vec<Lane> as IntoIterator>::into_iter(move $taken)")
    p.call("$plainMap = <IntoIter<Lane> as Iterator>::map::<EU, Closure>(move $plainIter, const ZeroSized: "
           "Closure)")
    p.call("$plain = <Map<IntoIter<Lane>, Closure> as Iterator>::collect::<Vec<EU>>(move $plainMap)")
    p.call("$hasPlain = const true; $_a = &mut $plain; $plainSlice = <Vec<EU> as DerefMut>::deref_mut(copy $_a)")
    p.call("$_a = Manager::run_parallel(copy _2, copy $plainSlice, copy _3)")
    p.call("$hasLanes = const false; $_a = move $lanes; $ids = <Vec<u32> as IntoIterator>::into_iter(move $_a)")
    p.call("$hasPlain = const false; $_a = move $plain; $paired = <IntoIter<u32> as "
           "Iterator>::zip::<Vec<EU>>(move $ids, move $_a)")
    p.call("$mapped = <Zip<IntoIter<u32>, IntoIter<EU>> as Iterator>::map::<Lane, Closure>(move $paired, const "
           "ZeroSized: Closure)")
    p.call("$packed = <Map<Zip<IntoIter<u32>, IntoIter<EU>>, Closure> as Iterator>::collect::<Vec<Lane>>(move "
           "$mapped)")
    p.call("drop((*_1))")
    p.block("(*_1) = move $packed; _0 = const (); $hasPlain = const false; $hasLanes = const false; goto -> "
            "@done;")
    p.at("done").block("return;")
    complete(p)
    p = reader(text, UNITS + "::{closure#0}")
    p.block("_0 = copy ((*_2).0: u32); return;")
    complete(p)
    p = reader(text, UNITS + "::{closure#1}")
    p.block("_0 = move (_2.1: EU); return;")
    complete(p)
    p = reader(text, UNITS + "::{closure#2}")
    p.normal("$_a = copy (_2.0: u32); $_b = move (_2.1: EU); _0 = Lane::new(copy $_a, copy $_b)")
    p.block("return;")
    complete(p)
    p = reader(text, RUN)
    p.normal("$_a = no_retag copy ((*_1).0: &mut Program); $_b = &mut ((*$_a).1: Option<Parallel>); $parallel = "
             "Option::<Parallel>::as_mut(move $_b)")
    p.block("$_a = discriminant($parallel); switchInt(move $_a) -> [1: @some, 0: @none, otherwise: @invalid];")
    p.at("some").normal("$program = move (($parallel as Some).0: &mut Parallel); $_a = &mut ((*$program).1: "
                        "Vec<Lane>); $_b = run_lane_units(copy $_a, copy %comb, copy _5)")
    p.normal("$_a = &mut ((*$program).2: Events); $events = Events::values_mut(move $_a)")
    p.normal("$eventIter = <Kernels as IntoIterator>::into_iter(move $events)")
    p.block("$iter = move $eventIter; goto -> @next;")
    p.at("none").block("_0 = const (); goto -> @done;")
    p.at("next").normal("$_a = &mut $iter; $item = <Kernels as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($item); switchInt(move $_a) -> [0: @stop, 1: @event, otherwise: @invalid];")
    p.at("invalid").block("unreachable;")
    p.at("event").normal("$kernel = move (($item as Some).0: &mut Kernel); $_a = &mut ((*$kernel).%first: "
                         "Vec<Lane>); $_b = run_lane_units(copy $_a, copy %initial, copy _5)")
    p.block("$_a = &mut ((*$kernel).%second: Vec<Lane>); $_b = run_lane_units(copy $_a, copy %later, copy _5) "
            "-> [return: @next, unwind continue];")
    p.at("stop").block("_0 = const (); goto -> @done;")
    p.at("done").block("return;")
    run = complete(p)
    p = reader(text, PUBLISH)
    p.normal("$_a = no_retag copy ((*_1).0: &mut Program); $_b = &mut ((*$_a).1: Option<Parallel>); $parallel = "
             "Option::<Parallel>::as_mut(move $_b)")
    p.block("$_a = discriminant($parallel); switchInt(move $_a) -> [1: @some, 0: @none, otherwise: @invalid];")
    p.at("some").normal("$_a = move (($parallel as Some).0: &mut Parallel); $_b = &mut ((*$_a).2: Events); "
                        "$events = Events::values_mut(move $_b)")
    p.normal("$eventIter = <Kernels as IntoIterator>::into_iter(move $events)")
    p.block("$iter = move $eventIter; goto -> @next;")
    p.at("none").block("_0 = const (); goto -> @done;")
    p.at("next").normal("$_a = &mut $iter; $item = <Kernels as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($item); switchInt(move $_a) -> [0: @stop, 1: @event, otherwise: @invalid];")
    p.at("invalid").block("unreachable;")
    p.at("event").block("$_a = move (($item as Some).0: &mut Kernel); $_b = publish_kernel_directly(copy $_a) "
                        "-> [return: @next, unwind continue];")
    p.at("stop").block("_0 = const (); goto -> @done;")
    p.at("done").block("return;")
    complete(p)
    manager = {"_2": "comb_passes", "_3": "eval_only_passes", "_4": "apply_passes"}
    slot = {"0": "evaluations", "1": "applications"}
    return (manager[run["comb"]], slot[run["first"]], manager[run["initial"]],
            slot[run["second"]], manager[run["later"]])


def emit(rules):
    observe, first, evaluate, second, apply = rules
    mode = {"comb_passes": "combinational", "eval_only_passes": "evalOnly",
            "apply_passes": "applyOnly"}
    return f"""
namespace Optimizer.Projected.Lanes
open Runner

inductive Part where
  | observe | evaluations | applications
  deriving DecidableEq

def comb : Runner.Builder := .{mode[observe]}
def initial : Part := .{first}
def evaluation : Runner.Builder := .{mode[evaluate]}
def later : Part := .{second}
def publication : Runner.Builder := .{mode[apply]}

theorem lanes_observe : comb = .combinational := by rfl
theorem lanes_initial : initial = .evaluations := by rfl
theorem lanes_evaluate : evaluation = .evalOnly := by rfl
theorem lanes_later : later = .applications := by rfl
theorem lanes_publish : publication = .applyOnly := by rfl
#print axioms lanes_observe
#print axioms lanes_initial
#print axioms lanes_evaluate
#print axioms lanes_later
#print axioms lanes_publish
end Optimizer.Projected.Lanes
"""
