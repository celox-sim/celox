"""Project call eligibility for the manager and the late one-pass path.

The value returned by makes_calls is an arbitrary input to the proofs.
Each implementation advertises its capability separately, including the
two distinct pass types declared by pass_control_flow_simplify.
"""

import re

from sir_late_lanes_rules import complete, reader
from typed_rules import blocks, body, headers, match, unique

SINGLE = "run_pass"
PASSES = (
    ("BranchifyMux", "control_flow/pass_branchify_mux.rs"),
    ("ControlFlowSimplify", "control_flow/pass_control_flow_simplify.rs"),
    ("PostGvnCfgCleanup", "control_flow/pass_control_flow_simplify.rs"),
    ("GuardedRegionSinking", "control_flow/pass_guarded_region_sinking.rs"),
    ("IfConversion", "control_flow/pass_if_conversion.rs"),
    ("OptimizeBlocks", "control_flow/pass_optimize_blocks.rs"),
    ("PhiOutcomeCompression", "control_flow/pass_phi_outcome_compression.rs"),
    ("SparseCaseDispatch", "control_flow/pass_sparse_case_dispatch.rs"),
    ("BitExtractPeephole", "dataflow/pass_bit_extract_peephole.rs"),
    ("CircularPriority", "dataflow/pass_circular_priority.rs"),
    ("ConcatFolding", "dataflow/pass_concat_folding.rs"),
    ("DeadCodeElimination", "dataflow/pass_dead_code_elimination.rs"),
    ("Gvn", "dataflow/pass_gvn.rs"),
    ("HoistCommonBranchLoads", "dataflow/pass_hoist_common_branch_loads.rs"),
    ("IndexedStoreRecovery", "dataflow/pass_indexed_store_recovery.rs"),
    ("LoopIdiom", "dataflow/pass_loop_idiom.rs"),
    ("MaskedArrayAny", "dataflow/pass_masked_array_any.rs"),
    ("PackedScatterStore", "dataflow/pass_packed_scatter_store.rs"),
    ("VectorizeConcat", "dataflow/pass_vectorize_concat.rs"),
    ("XorChainFolding", "dataflow/pass_xor_chain_folding.rs"),
    ("CoalesceStores", "memory/pass_coalesce_stores.rs"),
    ("CommitSinking", "memory/pass_commit_sinking.rs"),
    ("EliminateDeadWorkingStores", "memory/pass_eliminate_dead_working_stores.rs"),
    ("PartialForward", "memory/pass_partial_forward.rs"),
    ("Reschedule", "memory/pass_reschedule.rs"),
    ("SplitCoalescedStores", "memory/pass_split_coalesced_stores.rs"),
    ("SplitWideCommits", "memory/pass_split_wide_commits.rs"),
    ("StoreLoadForwarding", "memory/pass_store_load_forwarding.rs"),
)


def from_source(_function, one, manager, passes):
    guards = []
    for name, filename in PASSES:
        instance = one(rf"(?ms-x:^impl ExecutionUnitPass for {name}Pass \{{(.*?)^\}})", (passes / filename).read_text())
        guards.append(one(r"(?ms-x:^    fn handles_calls\(&self\) -> bool \{\s*(true|false)\s*^    \})", instance))

    source = manager.read_text()
    single = one(r"(?ms-x:^pub\(in crate::optimizer\) fn run_pass\(.*?^\})", source)
    methods = one(r"(?ms-x:^    pub\(in crate::optimizer\) fn run\(.*?^    fn run_passes\(.*?^    \})", source)
    source = re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", single + methods))
    expected = """
pub(in crate::optimizer) fn run_pass(
    pass: &dyn ExecutionUnitPass,
    eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    options: &PassOptions,
) {
    if DirectNeg pass.handles_calls() || CallNeg makes_calls(eu) {
        pass.run(eu, options);
    }
}
    pub(in crate::optimizer) fn run(
        &self,
        eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
        options: &PassOptions,
    ) {
        let calls = makes_calls(eu);
        self.run_passes(eu, options, calls);
    }
    pub(in crate::optimizer) fn run_function(
        &self,
        eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
        options: &PassOptions,
    ) {
        self.run_passes(eu, options, ForceCalls);
    }
    fn run_passes(
        &self,
        eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
        options: &PassOptions,
        calls: bool,
    ) {
        let diagnostics = &options.optimize_options.diagnostics;
        let timing = diagnostics.pass_timing;
        let verify_boundaries = cfg!(debug_assertions) || diagnostics.verify_boundaries;
        let verify_passes = diagnostics.verify_passes;
        if verify_boundaries {
            if let Err(error) = eu.verify_result() {
                panic!("before SIR pass pipeline: {error}");
            }
        }
        if verify_passes
            && let Err(error) =
                verify_unpacked_element_boundaries(eu, &self.unpacked_element_widths)
        {
            panic!("before SIR pass pipeline: {error}");
        }
        for pass in &self.passes {
            if EnterNeg calls && SupportedNeg pass.handles_calls() {
                continue;
            }
            let start = timing.then(crate::timing::now);
            pass.run(eu, options);
            if verify_passes {
                if let Err(error) = eu.verify_result() {
                    panic!("after SIR pass {}: {error}", pass.name());
                }
                if let Err(error) =
                    verify_unpacked_element_boundaries(eu, &self.unpacked_element_widths)
                {
                    panic!("after SIR pass {}: {error}", pass.name());
                }
            }
            if let Some(start) = start {
                let elapsed = start.elapsed();
                if elapsed.as_millis() > 0 {
                    tracing::debug!("[pass-timing] {:>40}: {:?}", pass.name(), elapsed);
                }
            }
        }
        if verify_boundaries {
            if let Err(error) = eu.verify_result() {
                panic!("after SIR pass pipeline: {error}");
            }
        }
    }
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    pattern = pattern.replace("DirectNeg", r"(!?)")
    pattern = pattern.replace("CallNeg", r"(!?)")
    pattern = pattern.replace("ForceCalls", r"(true|false)")
    pattern = pattern.replace("EnterNeg", r"(!?)")
    pattern = pattern.replace("SupportedNeg", r"(!?)")
    return (*guards, *one("^" + pattern + "$", source))


def implementation(name):
    """Find the impl by receiver, independently of source line numbers."""
    def locate(text):
        path = dict(PASSES)[name]
        module = path.split("/")[1][:-3]
        prefix = f"fn {module}::<impl at crates/celox-sir-opt/src/optimizer/passes/{path}:"
        receiver = f"(_1: &{module}::{name}Pass) -> bool {{"
        return unique((h[3:-1] for h in headers(text) if h.startswith(prefix)
                       and h.endswith(">::handles_calls(")
                       and body(text, h[3:-1]).splitlines()[0].endswith(receiver)), name)
    return locate


def method(name):
    prefix = "fn pipeline::pass_manager::<impl at crates/celox-sir-opt/src/optimizer/pipeline/pass_manager.rs:"
    return lambda text: unique((h[3:-1] for h in headers(text)
                                if h.startswith(prefix) and h.endswith(">::" + name + "(")), name)


FUNCTION = method("run_function")
PIPELINE = method("run_passes")


def diagnostics(p, start, end):
    """All normal exits must rejoin at end. Exclude updates, second
    invocations, and changes to the iterator between passes.
    """
    visiting = set()
    seen = set()

    def walk(label):
        if label == end or label in seen or label == p.bound["bad"]:
            return
        if label in visiting or label in p.seen:
            raise ValueError(f"unexpected pass-manager edge into {label}")
        visiting.add(label)
        row = p.graph[label]
        if re.search(r"&mut |::run\(|::next\(|(?:move|copy) _2\b|\b_2 = |(?:^|; )\(\*_2\) = ", row):
            raise ValueError(f"mutation within pass diagnostics: {row}")
        if "panic_fmt(" not in row:
            edges = re.findall(r"(?<!unwind: )\bbb\d+\b", row)
            if not edges:
                raise ValueError(f"unexpected pass-manager exit: {row}")
            for edge in edges:
                walk(edge)
        visiting.remove(label)
        seen.add(label)

    walk(start)
    p.seen.update(seen)


def manager(text):
    p = reader(text, PIPELINE(text))
    entry = unique((k for k, v in p.graph.items() if " as IntoIterator>::into_iter(" in v), "pass iterator")
    exit_ = unique((k for k, v in p.graph.items() if v == "return;"), "pass-manager return")
    p.label = entry
    p.normal("$_v = &((*_1).0: Vec<std::boxed::Box<dyn Pass>>); $passes = "
             "<&Vec<Box<dyn ExecutionUnitPass>> as IntoIterator>::into_iter(move $_v)")
    p.block("$it = move $passes; goto -> @head;")
    p.at("head").normal("$_p = &mut $it; $item = <std::slice::Iter<'_, Box<dyn ExecutionUnitPass>> as "
                        "Iterator>::next(copy $_p)")
    p.block("$_d = discriminant($item); switchInt(move $_d) -> [0: @end, 1: @_next, otherwise: @bad];")
    p.block("$pass = copy (($item as Some).0: &std::boxed::Box<dyn Pass>); "
            "switchInt(copy _4) -> [%enter: @run, otherwise: @_next];")
    deref = ("$_b = no_retag copy (*$pass); $_a = copy ($_b.0: std::boxed::BoxRaw<dyn Pass>) as "
             "*const dyn Pass (BoxDerefTransmute); $_v = &(*$_a); ")
    dispatch = "<dyn ExecutionUnitPass as ExecutionUnitPass>::"
    p.normal(deref + "$handles = " + dispatch + "handles_calls(move $_v)")
    p.block("switchInt(move $handles) -> [%supported: @head, otherwise: @run];")
    p.at("run").normal("$time = Bool::then::<imp::Instant, fn() -> imp::Instant {now}>(copy $_t, now)")
    p.normal(deref + "$_r = " + dispatch + "run(move $_v, copy _2, copy _3)")
    after = p.label
    p.at("bad").block("unreachable;")
    diagnostics(p, "bb0", entry)
    diagnostics(p, after, p.bound["head"])
    diagnostics(p, p.bound["end"], exit_)
    p.label = exit_
    p.block("return;")
    return complete(p)


def from_mir(text):
    guards = []
    for name, _ in PASSES:
        graph = blocks(text, implementation(name)(text))
        guards.append(match(unique(graph.values(), name), "_0 = const %value; return;")["value"])

    p = reader(text, SINGLE)
    dispatch = "<dyn ExecutionUnitPass as ExecutionUnitPass>::"
    p.normal("$handles = " + dispatch + "handles_calls(copy _1)")
    p.block("switchInt(move $handles) -> [%direct: @_next, otherwise: @run];")
    p.normal("$_r = &(*_2); $calls = makes_calls(move $_r)")
    p.block("switchInt(move $calls) -> [%callsGate: @run, otherwise: @_next];")
    p.block("_0 = const (); goto -> @done;")
    p.at("run").normal("$_r = " + dispatch + "run(copy _1, copy _2, copy _3)")
    p.block("_0 = const (); goto -> @done;")
    p.at("done").block("return;")
    one = complete(p)

    p = reader(text, method("run")(text))
    p.normal("$_r = &(*_2); $calls = makes_calls(move $_r)")
    p.normal("$_v = ExecutionUnitPassManager::run_passes(copy _1, copy _2, copy _3, copy $calls)")
    p.block("_0 = const (); return;")
    complete(p)
    p = reader(text, FUNCTION(text))
    p.normal("$_v = ExecutionUnitPassManager::run_passes(copy _1, copy _2, copy _3, const %force)")
    p.block("_0 = const (); return;")
    function = complete(p)
    loop = manager(text)
    pos, neg = {"0": "", "1": "!"}, {"0": "!", "1": ""}
    return (*guards, pos[one["direct"]], neg[one["callsGate"]], function["force"],
            pos[loop["enter"]], neg[loop["supported"]])


def emit(data):
    *values, direct, call, force, enter, supports = data
    flags = dict(zip((name for name, _ in PASSES), values, strict=True))
    kinds = "\n".join(f"  | {name}" for name in flags)
    handles = "\n".join(f"  | .{name} => {value}" for name, value in flags.items())
    tests = {name: f"handles .{name} = true" for name in flags}
    tests.update(single="single true true = true", ordinary="single false false = true",
                 body="function = true", noCall="manager false false = true", support="manager true true = true")
    checks = "\n".join(f"theorem callGate_{name} : {goal} := by decide" for name, goal in tests.items())
    reports = "\n".join(f"#print axioms callGate_{name}" for name in tests)
    return f"""
namespace Optimizer.Projected.CallGate

inductive Pass where
{kinds}
  deriving DecidableEq

def handles : Pass → Bool
{handles}

def single (supported calls : Bool) := {direct}supported || {call}calls
def manager (supported calls : Bool) := !({enter}calls && {supports}supported)
def function := {force}

{checks}

{reports}
end Optimizer.Projected.CallGate
"""
