"""Read the packed-scatter search order, replacement policy and DCE loop."""

import re

from sir_scatter_prune_rules import normalized
from sir_scatter_rules import complete, nat
from typed_rules import headers, unique

FIND = "find_best_plan"
BLOCK = FIND + "::{closure#0}"
BETTER = FIND + "::{closure#1}"


def run(text):
    prefix = "fn pass_packed_scatter_store::<impl at crates/celox-sir-opt/src/optimizer/passes/dataflow/"
    return unique((h[3:-1] for h in headers(text)
                   if h.startswith(prefix + "pass_packed_scatter_store.rs:") and h.endswith(">::run(")),
                  "packed-scatter driver")


def from_source(function, one, path):
    driver = one(r"(?ms-x:^impl ExecutionUnitPass for PackedScatterStorePass \{(.*?)^\})", path.read_text())
    body = one(r"(?ms-x:^    fn run\(.*?^    \})", driver)
    source = re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", body)) + function(path, FIND)
    expected = """
    fn run(&self, eu: &mut ExecutionUnit<RegionedAbsoluteAddr>, options: &PassOptions) {
        if MODE options.four_state || eu.verify_result().STATUS() {
            return;
        }
        let mut pending_dce = START;
        loop {
            if let Some(plan) = find_best_plan(eu, &self.unpacked_element_widths, options) {
                apply_plan(eu, plan);
                pending_dce = DIRTY;
                continue;
            }
            if SHOULD pending_dce {
                prune_dead_pure_instructions(eu);
                pending_dce = CLEAR;
                continue;
            }
            break;
        }
    }
fn find_best_plan(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    unpacked_element_widths: &HashMap<AbsoluteAddr, usize>,
    options: &PassOptions,
) -> Option<ScatterPlan> {
    let clear = super::sir_analysis::proven_clear_registers(eu, options);
    let defs = definition_sites(eu);
    let uses = use_counts(eu);
    let mut blocks = eu.blocks.keys().copied().collect::<Vec<_>>();
    blocks.sort_unstable_by_key(|block| block.0);
    let mut best = None;
    for block_id in blocks {
        let block = &eu.blocks[&block_id];
        for store_index in BEGIN..block.instructions.len() {
            let Some(plan) = plan_store(
                eu,
                block,
                store_index,
                &defs,
                &uses,
                unpacked_element_widths,
                clear.as_ref(),
            ) else {
                continue;
            };
            let replace = best.as_ref().FIRST(|current: &ScatterPlan| {
                plan.benefit MORE current.benefit
                    || (plan.benefit TIE current.benefit
                        && (plan.block.0, plan.store_index)
                            ORDER (current.block.0, current.store_index))
            });
            if CHOOSE replace {
                best = Some(plan);
            }
        }
    }
    best
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    pattern = pattern.replace("MODE", r"(!?)")
    pattern = pattern.replace("STATUS", r"(is_err|is_ok)")
    pattern = pattern.replace("START", r"(false|true)")
    pattern = pattern.replace("DIRTY", r"(false|true)")
    pattern = pattern.replace("SHOULD", r"(!?)")
    pattern = pattern.replace("CLEAR", r"(false|true)")
    pattern = pattern.replace("BEGIN", r"(\d+)")
    pattern = pattern.replace("FIRST", r"(is_none_or|is_some_and)")
    pattern = pattern.replace("MORE", r"(>|<)")
    pattern = pattern.replace("TIE", r"(==|!=)")
    pattern = pattern.replace("ORDER", r"(<|>)")
    pattern = pattern.replace("CHOOSE", r"(!?)")
    return one("^" + pattern + "$", source)


def from_mir(text):
    p = normalized(text, run(text))
    p.block("$_a = copy ((*_3).1: bool); switchInt(move $_a) -> [%mode: @_next, otherwise: @exit];")
    p.normal("$_a = &(*_2); $result = verify::<impl ExecutionUnit<Addr>>::verify_result(move $_a)")
    p.call("$_a = &$result; $invalid = Result::<(), verify::SirVerifyError>::%status(move $_a)")
    p.block("switchInt(move $invalid) -> [0: @begin, otherwise: @skip];")
    p.at("skip").block("drop($result) -> [return: @exit, unwind continue];")
    p.at("exit").block("_0 = const (); goto -> @done;")
    p.at("begin").normal("drop($result)")
    p.block("$pending = const %initial; goto -> @loop;")
    p.at("loop").normal("$_a = &(*_2); $_b = &((*_1).0: Widths); $candidate = find_best_plan(move $_a, copy $_b, "
                        "copy _3)")
    p.block("$_a = discriminant($candidate); switchInt(move $_a) -> [1: @some, 0: @miss, otherwise: "
            "@invalidVariant];")
    p.at("some").normal("$_a = move (($candidate as Some).0: ScatterPlan); $_b = Scatter::apply_plan(copy _2, "
                        "copy $_a)")
    p.block("$pending = const %applied; goto -> @loop;")
    p.at("miss").block("$_a = copy $pending; switchInt(move $_a) -> [%should: @stop, otherwise: @prune];")
    p.at("prune").normal("$_a = Scatter::prune_dead_pure_instructions(copy _2)")
    p.block("$pending = const %cleared; goto -> @loop;")
    p.at("stop").block("_0 = const (); goto -> @done;")
    p.at("done").block("return;")
    p.at("invalidVariant").block("unreachable;")
    mode = complete(p)

    p = normalized(text, FIND)
    p.normal("$ownsIds = const false; $ownsPlan = const false; $facts = proven_clear_registers(copy _1, copy _3)")
    p.call("$defs = Scatter::definition_sites(copy _1)")
    p.call("$counts = use_counts(copy _1)")
    p.call("$_a = &((*_1).1: Blocks); $keys = Blocks::keys(move $_a)")
    p.call("$copied = <hash_map::Keys<'_, BlockId, Block> as Iterator>::copied::<'_, BlockId>(move $keys)")
    p.call("$ids = <Copied<hash_map::Keys<'_, BlockId, Block>> as Iterator>::collect::<Vec<BlockId>>(move "
           "$copied)")
    p.call("$ownsIds = const true; $_a = &mut $ids; $rows = <Vec<BlockId> as DerefMut>::deref_mut(move $_a)")
    p.call("$_a = core::slice::<impl [BlockId]>::sort_unstable_by_key::<usize, Closure>(copy $rows, const "
           "ZeroSized: Closure)")
    p.call("$best = Out::None; $ownsIds = const false; $_a = move $ids; $iterator = <Vec<BlockId> as "
           "IntoIterator>::into_iter(move $_a)")
    p.block("$stack = move $iterator; goto -> @scan;")
    p.at("scan").call("$_a = &mut $stack; $next = <IntoIter<BlockId> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($next); switchInt(move $_a) -> [0: @done, 1: @body, otherwise: @unreachable];")
    p.at("unreachable").block("unreachable;")
    p.at("body").call("$_a = copy (($next as Some).0: BlockId); $_b = &((*_1).1: Blocks); $_c = &$_a; $block = "
                      "<Blocks as Index<&BlockId>>::index(move $_b, copy $_c)")
    p.call("$_a = &((*$block).2: Ops); $length = Ops::len(move $_a)")
    p.call("$_a = Span { start: const %firstIndex, end: move $length }; $range = <Span as "
           "IntoIterator>::into_iter(move $_a)")
    p.block("$indexes = move $range; goto -> @nextIndex;")
    p.at("done").call("drop($stack)")
    p.call("_0 = move $best; $ownsIds = const false; drop($counts)")
    p.call("drop($defs)")
    p.normal("drop($facts)")
    p.block("return;")
    p.at("nextIndex").call("$_a = &mut $indexes; $index = <Span as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($index); switchInt(move $_a) -> [0: @scan, 1: @visit, otherwise: @unreachable];")
    p.at("visit").call("$position = copy (($index as Some).0: usize); $sites = &$defs; $uses = &$counts; $_a = "
                       "&$facts; $planes = Option::<Visited>::as_ref(move $_a)")
    p.call("$attempt = plan_store(copy _1, copy $block, copy $position, copy $sites, copy $uses, copy _2, move "
           "$planes)")
    p.block("$_a = discriminant($attempt); switchInt(move $_a) -> [1: @choose, 0: @nextIndex, otherwise: "
            "@unreachable];")
    p.at("choose").call("$ownsPlan = const true; $plan = move (($attempt as Some).0: ScatterPlan); $_a = &$best; "
                        "$incumbent = Out::as_ref(move $_a)")
    p.call("$_a = &(($plan.0: BlockId).0: usize); $_b = &($plan.1: usize); $_c = &($plan.6: u128); $_d = Closure "
           "{ plan__block__0: move $_a, plan__store_index: move $_b, plan__benefit: move $_c }; $better = "
           "Option::<&ScatterPlan>::%missing::<Closure>(move $incumbent, move $_d)")
    p.block("switchInt(copy $better) -> [%replace: @discard, otherwise: @_next];")
    p.call("$ownsPlan = const false; $_a = move $plan; $value = Out::Some(move $_a); drop($best)")
    p.block("$best = move $value; goto -> @discard;")
    p.at("discard").block("switchInt(copy $ownsPlan) -> [0: @continueSearch, otherwise: @_next];")
    p.block("drop($plan) -> [return: @continueSearch, unwind: @_cleanup];")
    p.at("continueSearch").block("$ownsPlan = const false; goto -> @nextIndex;")
    scan = complete(p)

    p = normalized(text, BLOCK)
    p.block("_0 = copy ((*_2).0: usize); return;")
    complete(p)

    p = normalized(text, BETTER)
    p.block("$_a = no_retag copy (_1.2: &u128); $_b = copy (*$_a); $_c = copy ((*_2).6: u128); $_d = "
            "%better(move $_b, move $_c); switchInt(move $_d) -> [0: @tie, otherwise: @prefer];")
    p.at("prefer").block("_0 = const true; goto -> @done;")
    p.at("tie").block("$_a = no_retag copy (_1.2: &u128); $_b = copy (*$_a); $_c = copy ((*_2).6: u128); $_d = "
                      "%eq(move $_b, move $_c); switchInt(move $_d) -> [0: @lose, otherwise: @compare];")
    p.at("compare").block("$_a = no_retag copy (_1.0: &usize); $_b = copy (*$_a); $_c = no_retag copy (_1.1: "
                          "&usize); $_d = copy (*$_c); $_e = (move $_b, move $_d); $_f = &$_e; $_g = copy "
                          "(((*_2).0: BlockId).0: usize); $_h = copy ((*_2).1: usize); $_i = (move $_g, move "
                          "$_h); $_j = &$_i; _0 = <(usize, usize) as PartialOrd>::%order(move $_f, move $_j) -> "
                          "[return: @done, unwind continue];")
    p.at("lose").block("_0 = const false; goto -> @done;")
    p.at("done").block("return;")
    cost = complete(p)

    negative = {"0": "", "1": "!"}
    return (negative[mode["mode"]], mode["status"], mode["initial"], mode["applied"],
            negative[mode["should"]], mode["cleared"], nat(scan["firstIndex"]), scan["missing"],
            {"Gt": ">", "Lt": "<"}[cost["better"]], {"Eq": "==", "Ne": "!="}[cost["eq"]],
            {"lt": "<", "gt": ">"}[cost["order"]], negative[scan["replace"]])


def emit(rules):
    (mode, status, initial, applied, sweep, cleared, index, missing, more, tie, order, replace) = rules
    return f"""
namespace Optimizer.Projected.Scatter.Driver

def rejectMode (four : Bool) := {mode}four
def rejectUnit (valid : Bool) := {"!" if status == "is_err" else ""}valid
def initial := {initial}
def afterStore := {applied}
def shouldSweep (dirty : Bool) := {sweep}dirty
def afterSweep := {cleared}
def firstIndex : Nat := {index}
def noBest := {str(missing == "is_none_or").lower()}
def better (a b : Nat) : Bool := a {more} b
def tie (a b : Nat) : Bool := a {tie} b
def earlier (a b : Nat × Nat) : Bool :=
  a.1 {order} b.1 || (a.1 == b.1 && a.2 {order} b.2)
def takePlan (selected : Bool) := {replace}selected

theorem scatterLoop_mode : rejectMode false = false := by decide
theorem scatterLoop_error : rejectUnit true = false := by decide
theorem scatterLoop_begin : initial = false := by decide
theorem scatterLoop_dirty : afterStore = true := by decide
theorem scatterLoop_sweep : shouldSweep true = true := by decide
theorem scatterLoop_clear : afterSweep = false := by decide
theorem scatterLoop_first : firstIndex = 0 := by decide
theorem scatterLoop_empty : noBest = true := by decide
theorem scatterLoop_gain : better 9 2 = true := by decide
theorem scatterLoop_tie : tie 9 9 = true := by decide
theorem scatterLoop_order : earlier (1,3) (2,1) = true := by decide
theorem scatterLoop_choose : takePlan true = true := by decide

#print axioms scatterLoop_mode
#print axioms scatterLoop_error
#print axioms scatterLoop_begin
#print axioms scatterLoop_dirty
#print axioms scatterLoop_sweep
#print axioms scatterLoop_clear
#print axioms scatterLoop_first
#print axioms scatterLoop_empty
#print axioms scatterLoop_gain
#print axioms scatterLoop_tie
#print axioms scatterLoop_order
#print axioms scatterLoop_choose
end Optimizer.Projected.Scatter.Driver
"""
