"""Read the late pass sequence and call guards for parallel observers."""

import re

from typed_rules import PathReader, blocks, match, unique

RUN = "optimize_late_parallel_comb"
EMPTY, ON, SCATTER, INDEXED, SPARSE, ID = (RUN + f"::{{closure#{i}}}" for i in range(6))


def from_source(_function, one, path):
    source = one(rf"(?ms-x:^pub\(super\) fn {RUN}\(.*?^\}})", path.read_text())
    source = re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", source))
    expected = """
pub(super) fn optimize_late_parallel_comb(
    program: &mut OptimizationContext<'_>,
    opt: &crate::OptimizeOptions,
    options: &PassOptions,
) {
    if program
        .sir
        .parallel
        .as_ref()
        .SkipEmpty(|parallel| parallel.observe.is_empty())
    {
        return;
    }
    let on = |pass: SirPass| opt.is_enabled(pass);
    let packed_scatter_store =
        on(SirPass::Switch0).then(|| PackedScatterStorePass::for_program(program));
    let indexed_store_recovery =
        on(SirPass::Switch1).then(|| IndexedStoreRecoveryPass::for_program(program));
    let sparse_case_dispatch = on(SirPass::Switch2)
        .then(|| SparseCaseDispatchPass::new(program.layout_requirements.state_aliases()));
    let parallel = program
        .sir
        .parallel
        .as_mut()
        .expect("checked parallel program above");
    for LaneUnit { unit, .. } in &mut parallel.observe {
        let watermark = unit.blocks.keys().map(|block| block.0).max().unwrap_or(StartId);
        if on(SirPass::Switch3) {
            pass_manager::run_pass(&LoopIdiomPass, unit, options);
        }
        if let Some(pass) = &packed_scatter_store {
            pass_manager::run_pass(pass, unit, options);
        }
        if let Some(pass) = &indexed_store_recovery {
            pass_manager::run_pass(pass, unit, options);
        }
        if on(SirPass::Switch4) {
            pass_manager::run_pass(&GuardedRegionSinkingPass, unit, options);
        }
        if let Some(pass) = &sparse_case_dispatch {
            pass_manager::run_pass(pass, unit, options);
        }
        if on(SirPass::Switch5) {
            if pass_manager::ExecutionUnitPass::handles_calls(&BranchifyMuxPass)
                || CallGuard0 pass_manager::makes_calls(unit)
            {
                pass_branchify_mux::run_late_branchify_mux(unit, options, watermark);
            }
            if pass_manager::ExecutionUnitPass::handles_calls(&GuardedRegionSinkingPass)
                || CallGuard1 pass_manager::makes_calls(unit)
            {
                pass_guarded_region_sinking::sink_pure_values_with_predicate_repair(unit);
            }
            pass_manager::run_pass(&PhiOutcomeCompressionPass, unit, options);
        }
        if on(SirPass::Switch6) {
            pass_manager::run_pass(&GvnPass, unit, options);
        }
        if on(SirPass::Switch7) {
            pass_manager::run_pass(&ControlFlowSimplifyPass, unit, options);
        }
    }
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    pattern = pattern.replace("SkipEmpty", r"(is_none_or|is_some_and)")
    pattern = pattern.replace("Switch0", r"(\w+)")
    pattern = pattern.replace("Switch1", r"(\w+)")
    pattern = pattern.replace("Switch2", r"(\w+)")
    pattern = pattern.replace("Switch3", r"(\w+)")
    pattern = pattern.replace("Switch4", r"(\w+)")
    pattern = pattern.replace("Switch5", r"(\w+)")
    pattern = pattern.replace("Switch6", r"(\w+)")
    pattern = pattern.replace("Switch7", r"(\w+)")
    pattern = pattern.replace("StartId", r"(\d+)")
    pattern = pattern.replace("CallGuard0", r"(!?)")
    pattern = pattern.replace("CallGuard1", r"(!?)")
    return one("^" + pattern + "$", source)


def reader(text, name):
    def normalize(line):
        for old, new in (
            ("std::collections::", ""),
            ("celox_design::", ""),
            ("celox_sir::", ""),
            ("std::vec::", ""),
            ("std::option::", ""),
            ("std::hash::", ""),
            ("fxhash::", ""),
            ("pipeline::pass_manager::", ""),
            ("policy::", ""),
            ("std::sync::", ""),
            ("optimizer::pipeline::", ""),
            ("passes::", ""),
            ("::<'_>", ""),
            ("RegionedAbsoluteAddrBase<StateObjectId>", "Addr"),
            ("AbsoluteAddrBase<StateObjectId>", "Abs"),
            ("BuildHasherDefault<FxHasher>", "H"),
            ("ExecutionUnit<Addr>", "EU"),
            ("BasicBlock<Addr>", "Block"),
            ("SIRInstruction<Addr>", "Inst"),
            ("StateUpdates<Abs, Addr>", "Updates"),
            ("SirProgram<Abs, Addr>", "Sir"),
            ("ParallelProgram<Addr>", "Parallel"),
            ("LaneUnit<Addr>", "Lane"),
            ("optimizer::dataflow::pass_packed_scatter_store::PackedScatterStorePass", "Scatter"),
            ("optimizer::dataflow::pass_indexed_store_recovery::IndexedStoreRecoveryPass", "Indexed"),
            ("optimizer::control_flow::pass_sparse_case_dispatch::SparseCaseDispatchPass", "Dispatch"),
            ("pass_packed_scatter_store::PackedScatterStorePass", "Scatter"),
            ("pass_indexed_store_recovery::IndexedStoreRecoveryPass", "Indexed"),
            ("pass_sparse_case_dispatch::SparseCaseDispatchPass", "Dispatch"),
            ("core::bool::<impl bool>", "Bool"),
            ("parallel::optimize_late_parallel_comb::promoted", "&Parallel"),
            ("Option::<&ParallelSir>", "MaybeParallel"),
            ("optimizer::ExecutionUnitPass", "Pass"),
            ("(PointerCoercion(Unsize, Implicit))", "(unsize)"),
            ("std::slice::IterMut<'_, Lane>", "Lanes"),
            ("std::slice::IterMut<'_, EU>", "Units"),
            ("<&mut Vec<Lane> as IntoIterator>", "LaneRef"),
            ("hash_map::Keys<'_, BlockId, Block>", "Keys"),
            ("HashMap<BlockId, Block, H>", "Blocks"),
            ("celox_state_layout::LayoutRequirements<Abs>", "Layout"),
            ("pass_branchify_mux::BranchifyMuxPass", "Branchify"),
            ("pass_guarded_region_sinking::GuardedRegionSinkingPass", "Sinking"),
        ):
            line = line.replace(old, new)
        line = re.sub(r"\{closure@crates/celox-sir-opt/src/optimizer/pipeline/(late|parallel)\.rs:\d+:\d+: \d+:\d+\}",
                      "Closure", line)
        return line.replace("<Closure as Fn<(SirPass,)>>::call", "gate")

    return PathReader({k: normalize(v) for k, v in blocks(text, name).items()})


def complete(p):
    if p.seen != p.graph.keys():
        raise ValueError("unaccounted late SIR blocks")
    return p.bound


def from_mir(text):
    p = reader(text, RUN)

    # Skip absent or empty observe lanes.
    p.normal("$_a = no_retag copy ((*_1).0: &mut Sir); $_b = &((*$_a).1: Option<ParallelSir>); $shared = "
             "Option::<ParallelSir>::as_ref(move $_b)")
    p.normal("$empty = MaybeParallel::%skip::<Closure>(move $shared, const ZeroSized: Closure)")
    p.block("switchInt(move $empty) -> [0: @construct, otherwise: @bypass];")
    p.at("bypass").block("_0 = const (); goto -> @exit;")

    # Construct three policies once, before borrowing the lane sequence.
    p.at("construct").normal("$gates = Closure { opt: copy _2 }; $_a = &$gates; $_b = SirPass::%g0; $_c = (move "
                             "$_b,); $allowScatter = gate(move $_a, move $_c)")
    p.normal("$_a = &(*_1); $_b = Closure { program: move $_a }; $packed = Bool::then::<Scatter, Closure>(move "
             "$allowScatter, move $_b)")
    p.call("$_a = &$gates; $_b = SirPass::%g1; $_c = (move $_b,); $allowIndexed = gate(move $_a, move $_c)")
    p.call("$_a = &(*_1); $_b = Closure { program: move $_a }; $indexed = Bool::then::<Indexed, Closure>(move "
           "$allowIndexed, move $_b)")
    p.call("$_a = &$gates; $_b = SirPass::%g2; $_c = (move $_b,); $allowSparse = gate(move $_a, move $_c)")
    p.call("$_a = no_retag copy ((*_1).3: &mut Layout); $_b = &(*$_a); $_c = Closure { "
           "program__layout_requirements: move $_b }; $sparse = Bool::then::<Dispatch, Closure>(move "
           "$allowSparse, move $_c)")
    p.call("$_a = no_retag copy ((*_1).0: &mut Sir); $_b = &mut ((*$_a).1: Option<ParallelSir>); $opt = "
           "Option::<ParallelSir>::as_mut(move $_b)")
    p.call("$_a = const \"checked parallel program above\"; $parallel = Option::<&mut ParallelSir>::expect(move "
           "$opt, move $_a)")
    p.call("$_a = &mut ((*$parallel).1: Vec<Lane>); $lanes = LaneRef::into_iter(move $_a)")
    p.block("$iter = move $lanes; goto -> @visit;")

    # Read the original maximum block number before any rewrites.
    p.at("visit").call("$_a = &mut $iter; $item = <Lanes as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($item); switchInt(move $_a) -> [0: @finish, 1: @lane, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("lane").call("$_a = no_retag copy (($item as Some).0: &mut Lane); $unit = &mut ((*$_a).1: EU); $_b = "
                      "&((*$unit).1: Blocks); $keys = HashMap::<BlockId, Block, H>::keys(move $_b)")
    p.call("$nums = <Keys as Iterator>::map::<usize, Closure>(move $keys, const ZeroSized: Closure)")
    p.call("$largest = <Map<Keys, Closure> as Iterator>::max(move $nums)")
    p.call("$watermark = Option::<usize>::unwrap_or(move $largest, const %initial)")
    p.call("$_a = &$gates; $_b = SirPass::%g3; $_c = (move $_b,); $allowLoop = gate(move $_a, move $_c)")
    p.block("switchInt(move $allowLoop) -> [0: @scatter, otherwise: @_next];")
    p.call("$_a = const &Parallel[6]; $_b = copy $_a as &dyn Pass (unsize); $_c = run_pass(move $_b, copy $unit, "
           "copy _3)")
    p.block("goto -> @scatter;")
    p.at("finish").call("_0 = const (); drop($sparse)")
    p.call("drop($indexed)")
    p.block("drop($packed) -> [return: @exit, unwind continue];")

    # An Option from a disabled pass is None, even when the other passes are active.
    p.at("scatter").block("$checkPacked = &$packed; $_a = discriminant((*$checkPacked)); switchInt(move $_a) -> "
                          "[1: @hasScatter, 0: @recover, otherwise: @bad];")
    p.at("hasScatter").call("$_a = &(((*$checkPacked) as Some).0: Scatter); $_b = copy $_a as &dyn Pass "
                            "(unsize); $_c = run_pass(move $_b, copy $unit, copy _3)")
    p.block("goto -> @recover;")
    p.at("recover").block("$checkIndexed = &$indexed; $_a = discriminant((*$checkIndexed)); switchInt(move $_a) "
                          "-> [1: @hasIndexed, 0: @sink, otherwise: @bad];")
    p.at("hasIndexed").call("$_a = &(((*$checkIndexed) as Some).0: Indexed); $_b = copy $_a as &dyn Pass "
                            "(unsize); $_c = run_pass(move $_b, copy $unit, copy _3)")
    p.block("goto -> @sink;")
    p.at("sink").call("$_a = &$gates; $_b = SirPass::%g4; $_c = (move $_b,); $allowSink = gate(move $_a, move "
                      "$_c)")
    p.block("switchInt(move $allowSink) -> [0: @dispatch, otherwise: @_next];")
    p.call("$_a = const &Parallel[5]; $_b = copy $_a as &dyn Pass (unsize); $_c = run_pass(move $_b, copy $unit, "
           "copy _3)")
    p.block("goto -> @dispatch;")
    p.at("dispatch").block("$checkSparse = &$sparse; $_a = discriminant((*$checkSparse)); switchInt(move $_a) -> "
                           "[1: @hasSparse, 0: @branch, otherwise: @bad];")
    p.at("hasSparse").call("$_a = &(((*$checkSparse) as Some).0: Dispatch); $_b = copy $_a as &dyn Pass "
                           "(unsize); $_c = run_pass(move $_b, copy $unit, copy _3)")
    p.block("goto -> @branch;")

    # Recheck call support independently for conversion and predicate repair.
    p.at("branch").call("$_a = &$gates; $_b = SirPass::%g5; $_c = (move $_b,); $allowBranch = gate(move $_a, "
                        "move $_c)")
    p.block("switchInt(move $allowBranch) -> [0: @gvn, otherwise: @_next];")
    p.call("$_a = const &Parallel[4]; $handlesBranch = <Branchify as ExecutionUnitPass>::handles_calls(copy $_a)")
    p.block("switchInt(move $handlesBranch) -> [0: @_next, otherwise: @convert];")
    p.call("$_a = &(*$unit); $callsBranch = makes_calls(move $_a)")
    p.block("switchInt(move $callsBranch) -> [%allowBranchCall: @convert, otherwise: @repair];")
    p.at("convert").call("$_a = run_late_branchify_mux(copy $unit, copy _3, copy $watermark)")
    p.block("goto -> @repair;")
    p.at("repair").call("$_a = const &Parallel[3]; $handlesRepair = <Sinking as "
                        "ExecutionUnitPass>::handles_calls(copy $_a)")
    p.block("switchInt(move $handlesRepair) -> [0: @_next, otherwise: @sinkValues];")
    p.call("$_a = &(*$unit); $callsRepair = makes_calls(move $_a)")
    p.block("switchInt(move $callsRepair) -> [%allowRepairCall: @sinkValues, otherwise: @merge];")
    p.at("sinkValues").call("$_a = live_ranges::sink_pure_values_with_predicate_repair(copy $unit)")
    p.block("goto -> @merge;")
    p.at("merge").call("$_a = const &Parallel[2]; $_b = copy $_a as &dyn Pass (unsize); $_c = run_pass(move $_b, "
                       "copy $unit, copy _3)")
    p.block("goto -> @gvn;")

    # The last two passes have independent switches.
    p.at("gvn").call("$_a = &$gates; $_b = SirPass::%g6; $_c = (move $_b,); $allowGvn = gate(move $_a, move $_c)")
    p.block("switchInt(move $allowGvn) -> [0: @cfg, otherwise: @_next];")
    p.call("$_a = const &Parallel[1]; $_b = copy $_a as &dyn Pass (unsize); $_c = run_pass(move $_b, copy $unit, "
           "copy _3)")
    p.block("goto -> @cfg;")
    p.at("cfg").call("$_a = &$gates; $_b = SirPass::%g7; $_c = (move $_b,); $allowSimplify = gate(move $_a, move "
                     "$_c)")
    p.block("switchInt(move $allowSimplify) -> [0: @visit, otherwise: @_next];")
    p.call("$_a = const &Parallel[0]; $_b = copy $_a as &dyn Pass (unsize); $_c = run_pass(move $_b, copy $unit, "
           "copy _3)")
    p.block("goto -> @visit;")
    p.at("exit").block("return;")
    run = complete(p)

    p = reader(text, EMPTY)
    p.normal("$_a = &((*_2).1: Vec<Lane>); _0 = Vec::<Lane>::is_empty(move $_a)")
    p.block("return;")
    complete(p)

    p = reader(text, ON)
    p.normal("$_a = no_retag copy ((*_1).0: &OptimizeOptions); _0 = OptimizeOptions::is_enabled(copy $_a, copy "
             "_2)")
    p.block("return;")
    complete(p)

    p = reader(text, SCATTER)
    p.normal("$_a = no_retag copy (_1.0: &OptimizationContext<'_>); _0 = Scatter::for_program(copy $_a)")
    p.block("return;")
    complete(p)

    p = reader(text, INDEXED)
    p.normal("$_a = no_retag copy (_1.0: &OptimizationContext<'_>); _0 = Indexed::for_program(copy $_a)")
    p.block("return;")
    complete(p)

    p = reader(text, SPARSE)
    p.normal("$_a = no_retag copy (_1.0: &Layout); $aliases = LayoutRequirements::<Abs>::state_aliases(copy $_a)")
    p.normal("_0 = Dispatch::new(copy $aliases)")
    p.block("return;")
    complete(p)

    p = reader(text, ID)
    p.block("_0 = copy ((*_2).0: usize); return;")
    complete(p)

    # Resolve each promoted trait object, including the two call checks.
    names = ["control_flow_simplify::ControlFlowSimplify", "gvn::Gvn", "phi_outcome_compression::PhiOutcomeCompression",
             "guarded_region_sinking::GuardedRegionSinking", "branchify_mux::BranchifyMux",
             "guarded_region_sinking::GuardedRegionSinking", "loop_idiom::LoopIdiom"]
    for index, expected in enumerate(names):
        rows = blocks(text, RUN + f"::promoted[{index}]", const=True)
        match(unique(rows.values(), expected), f"$v = pass_{expected}Pass; _0 = &$v; return;")

    call = {"0": "!", "1": ""}
    g = [run[f"g{i}"] for i in range(8)]
    return (run["skip"], *g[:3], run["initial"].removesuffix("_usize"), *g[3:6],
            call[run["allowBranchCall"]], call[run["allowRepairCall"]], *g[6:])


def emit(data):
    key = {
        "PackedScatterStore": "scatter",
        "IndexedStoreRecovery": "indexed",
        "SparseCaseDispatch": "dispatch",
        "LoopIdiom": "loop",
        "GuardedRegionSinking": "sink",
        "BranchifyMux": "branch",
        "Gvn": "gvn",
        "ControlFlowSimplify": "simplify",
        "IdentityStoreBypass": "identity",
    }
    (absent, scatter, indexed, dispatch, start, loop, sink, branch, branch_call, repair_call, gvn, simplify) = data
    return f"""
namespace Optimizer.Projected.Late.Lanes

inductive Switch where
  | scatter | indexed | dispatch | loop | sink | branch | gvn | simplify | identity
  deriving DecidableEq

def scatterKey := Switch.{key[scatter]}
def indexedKey := Switch.{key[indexed]}
def dispatchKey := Switch.{key[dispatch]}
def loopKey := Switch.{key[loop]}
def sinkKey := Switch.{key[sink]}
def branchKey := Switch.{key[branch]}
def gvnKey := Switch.{key[gvn]}
def simplifyKey := Switch.{key[simplify]}
def bypass (empty : Option Bool) := empty.getD {str(absent == "is_none_or").lower()}
def watermark : Nat := {start}
def branchAllowed (handles calls : Bool) := handles || {branch_call}calls
def repairAllowed (handles calls : Bool) := handles || {repair_call}calls

theorem lateLane_scatter : scatterKey = .scatter := by decide
theorem lateLane_indexed : indexedKey = .indexed := by decide
theorem lateLane_dispatch : dispatchKey = .dispatch := by decide
theorem lateLane_loop : loopKey = .loop := by decide
theorem lateLane_sink : sinkKey = .sink := by decide
theorem lateLane_branch : branchKey = .branch := by decide
theorem lateLane_gvn : gvnKey = .gvn := by decide
theorem lateLane_simplify : simplifyKey = .simplify := by decide
theorem lateLane_missing : bypass none = true := by decide
theorem lateLane_start : watermark = 0 := by decide
theorem lateLane_calls : branchAllowed false true = false := by decide
theorem lateLane_repair : repairAllowed false true = false := by decide

#print axioms lateLane_scatter
#print axioms lateLane_indexed
#print axioms lateLane_dispatch
#print axioms lateLane_loop
#print axioms lateLane_sink
#print axioms lateLane_branch
#print axioms lateLane_gvn
#print axioms lateLane_simplify
#print axioms lateLane_missing
#print axioms lateLane_start
#print axioms lateLane_calls
#print axioms lateLane_repair
end Optimizer.Projected.Late.Lanes
"""
