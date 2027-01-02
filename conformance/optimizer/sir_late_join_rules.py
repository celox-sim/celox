"""Project the late branchification entry and its controlled-join cutoff."""

import re

from sir_late_lanes_rules import complete, reader
from typed_rules import unique

LATE = "run_late_branchify_mux"
RUN = "run_branchify_mux"
SCAN = "eliminate_controlled_join_muxes_with_filter"
BEFORE = SCAN + "::{closure#2}"


def from_source(function, one, branchify, joins):
    entry = function(branchify, LATE)
    enable, whole = one(
        r"^pub\(incrate::optimizer\)fnrun_late_branchify_mux\(eu:&mutExecutionUnit<RegionedAbsoluteAddr>,"
        r"options:&PassOptions,previous_max_block:usize,\)\{run_branchify_mux\(eu,options,"
        r"Some\(previous_max_block\),(true|false),(true|false)\);\}$", entry)
    common = one(r"(?ms)^fn\s+run_branchify_mux\(.*?^\}", branchify.read_text())
    common = re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", common))
    branch = one(
        r"letknown_two_state=proven_clear_registers\(eu,options\);letallowed=known_two_state\.as_ref\(\);"
        r"if(!?)recover_controlled_joins\{eliminate_controlled_join_muxes_with_filter"
        r"\(eu,controlled_join_after,allowed\);\}", common)
    scan = function(joins, SCAN)
    skip, mode, op = one(
        r"forblock_idinblock_ids\{if(!?)controlled_join_after\.(is_some_and|is_none_or)"
        r"\(\|watermark\|block_id\.0(<=|<|>=|>)watermark\)\{continue;\}"
        r"letblock=&eu\.blocks\[&block_id\];for\(mux_idx,inst\)inblock\.instructions\.iter\(\)\.enumerate\(\)",
        scan)
    return enable, whole, branch, skip, mode, op


def from_mir(text):
    p = reader(text, LATE)
    p.normal("$mark = Option::<usize>::Some(copy _3); $_r = run_branchify_mux(copy _1, copy _2, move $mark, "
             "const %recover, const %whole)")
    p.block("_0 = const (); return;")
    entry = complete(p)

    # Keep the facts for the join scan tied to the actual unit and options.
    p = reader(text, RUN)
    p.label = unique((k for k, v in p.graph.items() if " { previous_stage: " in v), "initial branch facts")
    p.graph[p.label] = re.sub(r"\{closure@crates/celox-sir-opt/src/optimizer/passes/control_flow/"
                              r"pass_branchify_mux\.rs:\d+:\d+: \d+:\d+\}", "Closure", p.graph[p.label])
    p.normal("$_a = &mut $_b; $_c = Closure { previous_stage: move $_a }; $verify = Closure { diagnostics: copy "
             "$_d }; $_e = &(*_1); $facts = proven_clear_registers(move $_e, copy _2)")
    p.call("$_r = &$facts; $allowed = Option::<HashSet<RegisterId, H>>::as_ref(move $_r)")
    p.block("switchInt(copy _4) -> [%guard: @join, otherwise: @_next];")
    p.call("$_r = eliminate_controlled_join_muxes_with_filter(copy _1, copy _3, copy $allowed)")
    p.block("goto -> @join;")
    gate = p.bound["guard"]

    p = reader(text, SCAN)
    p.label = head = unique((k for k, v in p.graph.items() if "<IntoIter<BlockId> as Iterator>::next(" in v),
                            "controlled join block walk")
    p.call("$_r = &mut $iter; $item = <IntoIter<BlockId> as Iterator>::next(copy $_r)")
    p.block("$_v = discriminant($item); switchInt(move $_v) -> [0: @done, 1: @_next, otherwise: @bad];")
    p.graph[p.label] = re.sub(r"\{closure@crates/celox-sir-opt/src/optimizer/passes/control_flow/"
                              r"pass_branchify_mux/controlled_joins\.rs:\d+:\d+: \d+:\d+\}", "Closure", p.graph[p.label])
    p.call("$pc = copy (($item as Some).0: BlockId); $_k = &($pc.0: usize); $_c = Closure { block_id__0: "
           "move $_k }; $skip = Option::<usize>::%mode::<Closure>(copy _2, move $_c)")
    p.block("switchInt(move $skip) -> [%test: @_next, otherwise: @head];", head=head)
    p.call("$_m = &((*_1).1: Blocks); $_i = &$pc; $block = <Blocks as Index<&BlockId>>::index(move $_m, copy $_i)")
    p.call("$_r = &((*$block).2: Vec<Inst>); $rows = <Vec<Inst> as Deref>::deref(move $_r)")
    p.call("$items = core::slice::<impl [Inst]>::iter(copy $rows)")
    p.call("$_e = <std::slice::Iter<'_, Inst> as Iterator>::enumerate(move $items)")
    scan = p.bound

    p = reader(text, BEFORE)
    p.block("$_r = no_retag copy (_1.0: &usize); $_v = copy (*$_r); _0 = %op(move $_v, copy _2); return;")
    op = {"Le": "<=", "Lt": "<", "Gt": ">", "Ge": ">="}[complete(p)["op"]]
    negate = {"0": "", "1": "!"}
    return entry["recover"], entry["whole"], negate[gate], negate[scan["test"]], scan["mode"], op


def emit(data):
    recover, whole, guard, test, mode, op = data
    return f"""
namespace Optimizer.Projected.Late.Join

def recover := {recover}
def wholeFn := {whole}
def enabled (recoverJoins : Bool) := {guard}recoverJoins
def older (pc mark : Nat) : Bool := pc {op.replace("<=", "≤").replace(">=", "≥")} mark
def earlier (pc : Nat) (mark : Option Nat) :=
  (mark.map (older pc)).getD {str(mode == "is_none_or").lower()}
def skip (olderBlock : Bool) := {test}olderBlock

theorem lateJoin_recover : recover = true := by decide
theorem lateJoin_global : wholeFn = true := by decide
theorem lateJoin_enable : enabled true = true := by decide
theorem lateJoin_equal : older 4 4 = true := by decide
theorem lateJoin_absent : earlier 4 none = false := by decide
theorem lateJoin_skip : skip true = true := by decide

#print axioms lateJoin_recover
#print axioms lateJoin_global
#print axioms lateJoin_enable
#print axioms lateJoin_equal
#print axioms lateJoin_absent
#print axioms lateJoin_skip
end Optimizer.Projected.Late.Join
"""
