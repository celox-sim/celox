"""Read the program-wide late combinational optimizer on normal returns."""

import re

from sir_late_lanes_rules import complete, reader
from typed_rules import blocks, match, unique

RUN = "optimize_late_comb"
ON, VERIFY, MARK, REPAIR = (RUN + f"::{{closure#{i}}}" for i in range(4))
ID = MARK + "::{closure#0}"
UNITS = "optimize_units"
APPLY = UNITS + "::{closure#0}"


def from_source(_function, one, path):
    text = path.read_text()
    source = "".join(one(rf"(?ms-x:^(?:pub\(super\) )?fn {name}\(.*?^\}})", text) for name in (RUN, UNITS))
    source = re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", source))
    expected = """
pub(super) fn optimize_late_comb(
    program: &mut OptimizationContext,
    opt: &crate::OptimizeOptions,
    options: &PassOptions,
    unpacked_element_widths: &crate::HashMap<AbsoluteAddr, usize>,
) {
    let on = |pass: SirPass| opt.is_enabled(pass);
    let trace = opt.diagnostics.branchify_stats;
    let timing = opt.diagnostics.pass_timing;
    let mut checkpoint = crate::timing::now();
    let verify_stage = |program: &OptimizationContext, stage: &'static str| {
        if !opt.diagnostics.verify_passes {
            return;
        }
        for (unit, eu) in program.sir.updates.observe.iter().enumerate() {
            if let Err(error) = crate::verify_memory_offset_contract(program.design, eu) {
                panic!("after late comb stage {stage} in unit {unit}: {error}");
            }
            if let Err(error) =
                pass_manager::verify_unpacked_element_boundaries(eu, unpacked_element_widths)
            {
                panic!("after late comb stage {stage} in unit {unit}: {error}");
            }
        }
    };
    macro_rules! checkpoint {
        ($name:literal) => {
            if timing {
                tracing::debug!("[late-comb-timing] {}: {:?}", $name, checkpoint.elapsed());
                checkpoint = crate::timing::now();
            }
        };
    }
    let branchify_watermarks = program
        .sir
        .updates
        .observe
        .iter()
        .map(|eu| eu.blocks.keys().map(|block| block.0).max().unwrap_or(StartId))
        .collect::<Vec<_>>();
    if on(SirPass::Switch0) {
        let identity_aliases = pass_identity_store_bypass::optimize_program_identity_stores(
            program,
            options.FourState,
        );
        if AliasNeg identity_aliases.is_empty() {
            program
                .layout_requirements
                .state_aliases_mut()
                .extend(identity_aliases);
        }
    }
    verify_stage(program, "identity-store bypass");
    checkpoint!("identity-store bypass");
    if trace {
        tracing::debug!("[branchify-stats] late identity");
    }
    if on(SirPass::Switch1) {
        optimize_units(&mut program.sir.updates.observe, &LoopIdiomPass, options);
    }
    verify_stage(program, "loop idiom");
    checkpoint!("loop idiom");
    if trace {
        tracing::debug!("[branchify-stats] late loop");
    }
    if on(SirPass::Switch2) {
        let packed_scatter_store = PackedScatterStorePass::for_program(program);
        optimize_units(
            &mut program.sir.updates.observe,
            &packed_scatter_store,
            options,
        );
    }
    verify_stage(program, "packed scatter");
    checkpoint!("packed scatter");
    if trace {
        tracing::debug!("[branchify-stats] late scatter");
    }
    if on(SirPass::Switch3) {
        let indexed_store_recovery = IndexedStoreRecoveryPass::for_program(program);
        optimize_units(
            &mut program.sir.updates.observe,
            &indexed_store_recovery,
            options,
        );
    }
    verify_stage(program, "indexed-store recovery");
    checkpoint!("indexed-store recovery");
    if trace {
        tracing::debug!("[branchify-stats] late indexed");
    }
    if on(SirPass::Switch4) {
        optimize_units(
            &mut program.sir.updates.observe,
            &GuardedRegionSinkingPass,
            options,
        );
    }
    verify_stage(program, "guarded-region sinking");
    checkpoint!("guarded-region sinking");
    if trace {
        tracing::debug!("[branchify-stats] late guarded");
    }
    if on(SirPass::Switch5) {
        let sparse_case_pass =
            SparseCaseDispatchPass::new(program.layout_requirements.state_aliases());
        if trace {
            tracing::debug!("[branchify-stats] late sparse constructed");
        }
        optimize_units(&mut program.sir.updates.observe, &sparse_case_pass, options);
    }
    verify_stage(program, "sparse-case dispatch");
    checkpoint!("sparse-case dispatch");
    if trace {
        tracing::debug!("[branchify-stats] late sparse");
    }
    if on(SirPass::Switch6) {
        pass_manager::for_each_unit(
            program.sir.updates.observe.iter_mut(),
            options,
            |index, eu| {
                let watermark = branchify_watermarks[index];
                if pass_manager::ExecutionUnitPass::handles_calls(&BranchifyMuxPass)
                    || CallGuard0 pass_manager::makes_calls(eu)
                {
                    pass_branchify_mux::run_late_branchify_mux(eu, options, watermark);
                }
                if pass_manager::ExecutionUnitPass::handles_calls(&GuardedRegionSinkingPass)
                    || CallGuard1 pass_manager::makes_calls(eu)
                {
                    pass_guarded_region_sinking::sink_pure_values_with_predicate_repair(eu);
                }
                pass_manager::run_pass(&PhiOutcomeCompressionPass, eu, options);
            },
        );
    }
    verify_stage(program, "branchify and placement repair");
    checkpoint!("branchify and placement repair");
    if on(SirPass::Switch7) {
        optimize_units(&mut program.sir.updates.observe, &GvnPass, options);
    }
    verify_stage(program, "final GVN");
    checkpoint!("final GVN");
    if on(SirPass::Switch8) {
        optimize_units(
            &mut program.sir.updates.observe,
            &ControlFlowSimplifyPass,
            options,
        );
    }
    verify_stage(program, "final CFG simplify");
    checkpoint!("final CFG simplify");
    let _ = checkpoint;
}
fn optimize_units(
    units: &mut [ExecutionUnit<RegionedAbsoluteAddr>],
    pass: &dyn pass_manager::ExecutionUnitPass,
    options: &PassOptions,
) {
    pass_manager::for_each_unit(units.iter_mut(), options, |_, eu| {
        pass_manager::run_pass(pass, eu, options)
    });
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    pattern = pattern.replace("StartId", r"(\d+)")
    pattern = pattern.replace("Switch0", r"(\w+)")
    pattern = pattern.replace("Switch1", r"(\w+)")
    pattern = pattern.replace("Switch2", r"(\w+)")
    pattern = pattern.replace("Switch3", r"(\w+)")
    pattern = pattern.replace("Switch4", r"(\w+)")
    pattern = pattern.replace("Switch5", r"(\w+)")
    pattern = pattern.replace("Switch6", r"(\w+)")
    pattern = pattern.replace("Switch7", r"(\w+)")
    pattern = pattern.replace("Switch8", r"(\w+)")
    pattern = pattern.replace("FourState", r"(four_state|preserve_element_storage_layout)")
    pattern = pattern.replace("AliasNeg", r"(!?)")
    pattern = pattern.replace("CallGuard0", r"(!?)")
    pattern = pattern.replace("CallGuard1", r"(!?)")
    return one("^" + pattern + "$", source)


def collapse(p):
    """Follow every branch of tracing and elapsed-time code to a common
    continuation. Keep the per-stage verification calls. Pass-specific
    operations and accesses to the program are never profiling.
    """
    graph = p.graph
    skipped = set()
    for parent, code in graph.items():
        if "Dispatch::new(" in code:
            stop = "&mut ((("
        elif "Closure as Fn<(&OptimizationContext" in code:
            stop = "drop(" if 'const "final CFG simplify"' in code else " = gate("
        else:
            continue
        visiting = set()
        seen = set()
        joins = set()

        def walk(k):
            if k in visiting:
                raise ValueError("cycle in late SIR profiling")
            if k in seen:
                return
            row = graph[k]
            if stop in row:
                joins.add(k)
                return
            # The log call sites also contain the enclosing function name.
            clean = row.replace("late::optimize_late_comb::", "")
            if re.search(r"\b_[1-5]\b|&mut |SirPass|PassOptions|::run\(|optimize_|run_pass\(|for_each_unit", clean):
                raise ValueError(f"unexpected operation in late SIR profiling: {row}")
            visiting.add(k)
            successors = re.findall(r"(?<!unwind: )\bbb\d+\b", row)
            if not successors:
                raise ValueError(f"unexpected termination in SIR profiling: {row}")
            for key in successors:
                walk(key)
            visiting.remove(k)
            seen.add(k)

        start = unique(re.findall(r"return: (bb\d+)", code), "profiling entry")
        walk(start)
        graph[parent] = code.replace(f"return: {start},", "return: " + unique(joins, "profiling join") + ",")
        skipped.update(seen)
    p.graph = {k: v for k, v in graph.items() if k not in skipped}
    return p


def from_mir(text):
    p = collapse(reader(text, RUN))

    # Save a watermark for every original unit.
    p.normal("$alive = const false; $gates = Closure { opt: copy _2 }; $_a = copy (((*_2).11: SirDiagnostics).1: "
             "bool); $_b = copy (((*_2).11: SirDiagnostics).0: bool); $_c = now()")
    p.normal("$verify = Closure { opt: copy _2, unpacked_element_widths: copy _4 }; $_a = no_retag copy "
             "((*_1).0: &mut Sir); $_b = &(((*$_a).0: Updates).0: Vec<EU>); $units = <Vec<EU> as "
             "Deref>::deref(move $_b)")
    p.normal("$entries = core::slice::<impl [EU]>::iter(copy $units)")
    p.normal("$maxima = <std::slice::Iter<'_, EU> as Iterator>::map::<usize, Closure>(move $entries, const "
             "ZeroSized: Closure)")
    p.normal("$marks = <Map<std::slice::Iter<'_, EU>, Closure> as Iterator>::collect::<Vec<usize>>(move $maxima)")

    # Install aliases in the program layout before constructing any recovery pass.
    p.call("$_a = &$gates; $_b = SirPass::%g0; $_c = (move $_b,); $allowIdentity = gate(move $_a, move $_c)")
    p.block("switchInt(move $allowIdentity) -> [0: @afterIdentity, otherwise: @_next];")
    p.call("$_a = copy ((*_3).%mode: bool); $aliases = optimize_program_identity_stores(copy _1, move $_a)")
    p.call("$alive = const true; $_a = &$aliases; $empty = HashMap::<Abs, Abs, H>::is_empty(move $_a)")
    p.block("switchInt(move $empty) -> [%emptyNeg: @_next, otherwise: @dropMap];")
    p.call("$_a = no_retag copy ((*_1).3: &mut Layout); $target = "
           "LayoutRequirements::<Abs>::state_aliases_mut(copy $_a)")
    p.call("$alive = const false; $_a = move $aliases; $_b = <HashMap<Abs, Abs, H> as Extend<(Abs, "
           "Abs)>>::extend::<HashMap<Abs, Abs, H>>(copy $target, move $_a)")
    p.block("goto -> @dropMap;")
    p.at("dropMap").block("switchInt(copy $alive) -> [0: @released, otherwise: @_next];")
    p.block("drop($aliases) -> [return: @released, unwind: @_cleanup];")
    p.at("released").block("$alive = const false; goto -> @afterIdentity;")
    p.at("afterIdentity").call("$_a = &$verify; $_b = &(*_1); $_c = (move $_b, const \"identity-store bypass\"); "
                               "$_d = <Closure as Fn<(&OptimizationContext<'_>, &str)>>::call(move $_a, move $_c)")

    # Run the elementary loops on complete observe slices.
    p.call("$_a = &$gates; $_b = SirPass::%g1; $_c = (move $_b,); $allowLoop = gate(move $_a, move $_c)")
    p.block("switchInt(move $allowLoop) -> [0: @afterLoop, otherwise: @_next];")
    p.call("$_a = no_retag copy ((*_1).0: &mut Sir); $_b = &mut (((*$_a).0: Updates).0: Vec<EU>); $first = "
           "<Vec<EU> as DerefMut>::deref_mut(copy $_b)")
    p.call("$_a = const late::optimize_late_comb::promoted[59]; $_b = copy $_a as &dyn Pass (unsize); $_c = "
           "optimize_units(copy $first, move $_b, copy _3)")
    p.block("goto -> @afterLoop;")
    p.at("afterLoop").call("$_a = &$verify; $_b = &(*_1); $_c = (move $_b, const \"loop idiom\"); $_d = <Closure "
                           "as Fn<(&OptimizationContext<'_>, &str)>>::call(move $_a, move $_c)")
    p.call("$_a = &$gates; $_b = SirPass::%g2; $_c = (move $_b,); $allowPacked = gate(move $_a, move $_c)")
    p.block("switchInt(move $allowPacked) -> [0: @afterScatter, otherwise: @_next];")
    p.call("$_a = &(*_1); $scatter = Scatter::for_program(move $_a)")
    p.call("$_a = no_retag copy ((*_1).0: &mut Sir); $_b = &mut (((*$_a).0: Updates).0: Vec<EU>); $second = "
           "<Vec<EU> as DerefMut>::deref_mut(copy $_b)")
    p.call("$_a = &$scatter; $_b = copy $_a as &dyn Pass (unsize); $_c = optimize_units(copy $second, move $_b, "
           "copy _3)")
    p.block("drop($scatter) -> [return: @afterScatter, unwind: @_cleanup];")
    p.at("afterScatter").call("$_a = &$verify; $_b = &(*_1); $_c = (move $_b, const \"packed scatter\"); $_d = "
                              "<Closure as Fn<(&OptimizationContext<'_>, &str)>>::call(move $_a, move $_c)")
    p.call("$_a = &$gates; $_b = SirPass::%g3; $_c = (move $_b,); $allowIndexed = gate(move $_a, move $_c)")
    p.block("switchInt(move $allowIndexed) -> [0: @afterIndexed, otherwise: @_next];")
    p.call("$_a = &(*_1); $indexed = Indexed::for_program(move $_a)")
    p.call("$_a = no_retag copy ((*_1).0: &mut Sir); $_b = &mut (((*$_a).0: Updates).0: Vec<EU>); $third = "
           "<Vec<EU> as DerefMut>::deref_mut(copy $_b)")
    p.call("$_a = &$indexed; $_b = copy $_a as &dyn Pass (unsize); $_c = optimize_units(copy $third, move $_b, "
           "copy _3)")
    p.block("drop($indexed) -> [return: @afterIndexed, unwind: @_cleanup];")
    p.at("afterIndexed").call("$_a = &$verify; $_b = &(*_1); $_c = (move $_b, const \"indexed-store recovery\"); "
                              "$_d = <Closure as Fn<(&OptimizationContext<'_>, &str)>>::call(move $_a, move $_c)")
    p.call("$_a = &$gates; $_b = SirPass::%g4; $_c = (move $_b,); $allowSink = gate(move $_a, move $_c)")
    p.block("switchInt(move $allowSink) -> [0: @afterSink, otherwise: @_next];")
    p.call("$_a = no_retag copy ((*_1).0: &mut Sir); $_b = &mut (((*$_a).0: Updates).0: Vec<EU>); $fourth = "
           "<Vec<EU> as DerefMut>::deref_mut(copy $_b)")
    p.call("$_a = const late::optimize_late_comb::promoted[34]; $_b = copy $_a as &dyn Pass (unsize); $_c = "
           "optimize_units(copy $fourth, move $_b, copy _3)")
    p.block("goto -> @afterSink;")
    p.at("afterSink").call("$_a = &$verify; $_b = &(*_1); $_c = (move $_b, const \"guarded-region sinking\"); $_d "
                           "= <Closure as Fn<(&OptimizationContext<'_>, &str)>>::call(move $_a, move $_c)")

    # Pass current aliases into sparse dispatch.
    p.call("$_a = &$gates; $_b = SirPass::%g5; $_c = (move $_b,); $allowDispatch = gate(move $_a, move $_c)")
    p.block("switchInt(move $allowDispatch) -> [0: @afterDispatch, otherwise: @_next];")
    p.call("$_a = no_retag copy ((*_1).3: &mut Layout); $_b = &(*$_a); $state = "
           "LayoutRequirements::<Abs>::state_aliases(move $_b)")
    p.call("$dispatch = Dispatch::new(copy $state)")
    p.call("$_a = no_retag copy ((*_1).0: &mut Sir); $_b = &mut (((*$_a).0: Updates).0: Vec<EU>); $fifth = "
           "<Vec<EU> as DerefMut>::deref_mut(copy $_b)")
    p.call("$_a = &$dispatch; $_b = copy $_a as &dyn Pass (unsize); $_c = optimize_units(copy $fifth, move $_b, "
           "copy _3)")
    p.block("drop($dispatch) -> [return: @afterDispatch, unwind: @_cleanup];")
    p.at("afterDispatch").call("$_a = &$verify; $_b = &(*_1); $_c = (move $_b, const \"sparse-case dispatch\"); "
                               "$_d = <Closure as Fn<(&OptimizationContext<'_>, &str)>>::call(move $_a, move $_c)")

    # The branch conversion and its repairs run in a single per-unit callback.
    p.call("$_a = &$gates; $_b = SirPass::%g6; $_c = (move $_b,); $allowBranch = gate(move $_a, move $_c)")
    p.block("switchInt(move $allowBranch) -> [0: @afterBranch, otherwise: @_next];")
    p.call("$_a = no_retag copy ((*_1).0: &mut Sir); $_b = &mut (((*$_a).0: Updates).0: Vec<EU>); $observing = "
           "<Vec<EU> as DerefMut>::deref_mut(move $_b)")
    p.call("$iter = core::slice::<impl [EU]>::iter_mut(copy $observing)")
    p.call("$_a = &$marks; $_b = Closure { branchify_watermarks: move $_a, options: copy _3 }; $_c = "
           "for_each_unit::<'_, Units, Closure>(move $iter, copy _3, move $_b)")
    p.block("goto -> @afterBranch;")
    p.at("afterBranch").call("$_a = &$verify; $_b = &(*_1); $_c = (move $_b, const \"branchify and placement "
                             "repair\"); $_d = <Closure as Fn<(&OptimizationContext<'_>, &str)>>::call(move $_a, "
                             "move $_c)")

    # GVN and control simplification come after the callbacks.
    p.call("$_a = &$gates; $_b = SirPass::%g7; $_c = (move $_b,); $allowGvn = gate(move $_a, move $_c)")
    p.block("switchInt(move $allowGvn) -> [0: @afterGvn, otherwise: @_next];")
    p.call("$_a = no_retag copy ((*_1).0: &mut Sir); $_b = &mut (((*$_a).0: Updates).0: Vec<EU>); $sixth = "
           "<Vec<EU> as DerefMut>::deref_mut(copy $_b)")
    p.call("$_a = const late::optimize_late_comb::promoted[9]; $_b = copy $_a as &dyn Pass (unsize); $_c = "
           "optimize_units(copy $sixth, move $_b, copy _3)")
    p.block("goto -> @afterGvn;")
    p.at("afterGvn").call("$_a = &$verify; $_b = &(*_1); $_c = (move $_b, const \"final GVN\"); $_d = <Closure as "
                          "Fn<(&OptimizationContext<'_>, &str)>>::call(move $_a, move $_c)")
    p.call("$_a = &$gates; $_b = SirPass::%g8; $_c = (move $_b,); $allowControl = gate(move $_a, move $_c)")
    p.block("switchInt(move $allowControl) -> [0: @afterControl, otherwise: @_next];")
    p.call("$_a = no_retag copy ((*_1).0: &mut Sir); $_b = &mut (((*$_a).0: Updates).0: Vec<EU>); $seventh = "
           "<Vec<EU> as DerefMut>::deref_mut(copy $_b)")
    p.call("$_a = const late::optimize_late_comb::promoted[4]; $_b = copy $_a as &dyn Pass (unsize); $_c = "
           "optimize_units(copy $seventh, move $_b, copy _3)")
    p.block("goto -> @afterControl;")
    p.at("afterControl").call("$_a = &$verify; $_b = &(*_1); $_c = (move $_b, const \"final CFG simplify\"); $_d = "
                              "<Closure as Fn<(&OptimizationContext<'_>, &str)>>::call(move $_a, move $_c)")
    p.normal("_0 = const (); drop($marks)")
    p.block("return;")
    run = complete(p)

    p = reader(text, ON)
    p.normal("$_a = no_retag copy ((*_1).0: &OptimizeOptions); _0 = OptimizeOptions::is_enabled(copy $_a, copy "
             "_2)")
    p.block("return;")
    complete(p)

    p = reader(text, MARK)
    p.normal("$_a = &((*_2).1: Blocks); $keys = HashMap::<BlockId, Block, H>::keys(move $_a)")
    p.normal("$values = <Keys as Iterator>::map::<usize, Closure>(move $keys, const ZeroSized: Closure)")
    p.normal("$largest = <Map<Keys, Closure> as Iterator>::max(move $values)")
    p.normal("_0 = Option::<usize>::unwrap_or(move $largest, const %initial)")
    p.block("return;")
    mark = complete(p)

    p = reader(text, ID)
    p.block("_0 = copy ((*_2).0: usize); return;")
    complete(p)

    p = reader(text, REPAIR)
    p.normal("$_a = no_retag copy ((*_1).0: &Vec<usize>); $source = <Vec<usize> as Index<usize>>::index(copy "
             "$_a, copy _2)")
    p.normal("$watermark = copy (*$source); $_a = const late::optimize_late_comb::{closure#3}::promoted[2]; "
             "$resolve = <Branchify as ExecutionUnitPass>::handles_calls(copy $_a)")
    p.block("switchInt(move $resolve) -> [0: @_next, otherwise: @convert];")
    p.normal("$_a = &(*_3); $calls = makes_calls(move $_a)")
    p.block("switchInt(move $calls) -> [%branch: @convert, otherwise: @repair];")
    p.at("convert").block("$_a = no_retag copy ((*_1).1: &PassOptions); $_b = run_late_branchify_mux(copy _3, "
                          "copy $_a, copy $watermark) -> [return: @repair, unwind continue];")
    p.at("repair").normal("$_a = const late::optimize_late_comb::{closure#3}::promoted[1]; $handles = <Sinking "
                          "as ExecutionUnitPass>::handles_calls(copy $_a)")
    p.block("switchInt(move $handles) -> [0: @_next, otherwise: @sinkValues];")
    p.normal("$_a = &(*_3); $blocked = makes_calls(move $_a)")
    p.block("switchInt(move $blocked) -> [%sink: @sinkValues, otherwise: @compress];")
    p.at("sinkValues").block("$_a = live_ranges::sink_pure_values_with_predicate_repair(copy _3) -> [return: "
                             "@compress, unwind continue];")
    p.at("compress").normal("$_a = const late::optimize_late_comb::{closure#3}::promoted[0]; $_b = copy $_a as "
                            "&dyn Pass (unsize); $_c = no_retag copy ((*_1).1: &PassOptions); $_d = "
                            "run_pass(move $_b, copy _3, copy $_c)")
    p.block("_0 = const (); return;")
    repair = complete(p)

    p = reader(text, UNITS)
    p.normal("$units = core::slice::<impl [EU]>::iter_mut(copy _1)")
    p.normal("$_a = Closure { pass: copy _2, options: copy _3 }; $_b = for_each_unit::<'_, Units, Closure>(move "
             "$units, copy _3, move $_a)")
    p.block("_0 = const (); return;")
    complete(p)

    p = reader(text, APPLY)
    p.normal("$_a = no_retag copy ((*_1).0: &dyn Pass); $_b = no_retag copy ((*_1).1: &PassOptions); _0 = "
             "run_pass(copy $_a, copy _3, copy $_b)")
    p.block("return;")
    complete(p)

    # Resolve the promoted trait objects selected by both the outer loop
    # and the branchification callback.
    for fn, index, expected in (
        (RUN, 59, "loop_idiom::LoopIdiom"),
        (RUN, 34, "guarded_region_sinking::GuardedRegionSinking"),
        (RUN, 9, "gvn::Gvn"),
        (RUN, 4, "control_flow_simplify::ControlFlowSimplify"),
        (REPAIR, 2, "branchify_mux::BranchifyMux"),
        (REPAIR, 1, "guarded_region_sinking::GuardedRegionSinking"),
        (REPAIR, 0, "phi_outcome_compression::PhiOutcomeCompression"),
    ):
        rows = blocks(text, fn + f"::promoted[{index}]", const=True)
        match(unique(rows.values(), expected), f"$v = pass_{expected}Pass; _0 = &$v; return;")

    g = [run[f"g{i}"] for i in range(9)]
    options = {"1": "four_state", "3": "preserve_element_storage_layout"}
    negative = {"0": "!", "1": ""}
    return (mark["initial"].removesuffix("_usize"), g[0], options[run["mode"]], negative[run["emptyNeg"]],
            *g[1:7], negative[repair["branch"]], negative[repair["sink"]], *g[7:])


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
    (start, identity, mode, register, loop, scatter, indexed, sink, dispatch,
     branch, branch_call, repair_call, gvn, simplify) = data
    return f"""
namespace Optimizer.Projected.Late.Sequential
open Optimizer.Projected.Late.Lanes

def identityKey := Switch.{key[identity]}
def loopKey := Switch.{key[loop]}
def scatterKey := Switch.{key[scatter]}
def indexedKey := Switch.{key[indexed]}
def sinkKey := Switch.{key[sink]}
def dispatchKey := Switch.{key[dispatch]}
def branchKey := Switch.{key[branch]}
def gvnKey := Switch.{key[gvn]}
def simplifyKey := Switch.{key[simplify]}
def watermark : Nat := {start}
def aliasMode (_four _layout : Bool) := {"_four" if mode == "four_state" else "_layout"}
def registerMap (empty : Bool) := {register}empty
def branchAllowed (handles calls : Bool) := handles || {branch_call}calls
def repairAllowed (handles calls : Bool) := handles || {repair_call}calls

theorem lateUpdates_identity : identityKey = .identity := by decide
theorem lateUpdates_loop : loopKey = .loop := by decide
theorem lateUpdates_scatter : scatterKey = .scatter := by decide
theorem lateUpdates_indexed : indexedKey = .indexed := by decide
theorem lateUpdates_sink : sinkKey = .sink := by decide
theorem lateUpdates_dispatch : dispatchKey = .dispatch := by decide
theorem lateUpdates_branch : branchKey = .branch := by decide
theorem lateUpdates_gvn : gvnKey = .gvn := by decide
theorem lateUpdates_simplify : simplifyKey = .simplify := by decide
theorem lateUpdates_start : watermark = 0 := by decide
theorem lateUpdates_mode : aliasMode true false = true := by decide
theorem lateUpdates_aliases : registerMap false = true := by decide
theorem lateUpdates_calls : branchAllowed false true = false := by decide
theorem lateUpdates_repair : repairAllowed false true = false := by decide

#print axioms lateUpdates_identity
#print axioms lateUpdates_loop
#print axioms lateUpdates_scatter
#print axioms lateUpdates_indexed
#print axioms lateUpdates_sink
#print axioms lateUpdates_dispatch
#print axioms lateUpdates_branch
#print axioms lateUpdates_gvn
#print axioms lateUpdates_simplify
#print axioms lateUpdates_start
#print axioms lateUpdates_mode
#print axioms lateUpdates_aliases
#print axioms lateUpdates_calls
#print axioms lateUpdates_repair
end Optimizer.Projected.Late.Sequential
"""
