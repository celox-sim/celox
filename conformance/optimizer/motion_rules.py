"""Read join-local dependency and load motion guards from Rust and typed MIR."""

import re

from arithmetic_rules import LEAN, OPS
from bypass_rules import B, R, CMP
from dce_rules import BRANCH, CALL, EDGE
from logic_rules import INSTRUCTION
from typed_rules import blocks, check_inputs, find, match

COLLECT = "collect_controlled_edge_defs"
AVAILABLE = "controlled_value_availability"
TAGS = ("Imm Binary Unary Load Store Commit Concat Slice Mux RuntimeEvent CombCaptureEvent "
        "CombCaptureEnableIfChanged ExternCall Call").split()
FULL = "celox_sir::SIRInstruction<celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>>"
TABLE = "std::collections::HashMap::<"
HASH = "BuildHasherDefault<FxHasher>"
SET = f"std::collections::HashSet::<usize, {HASH}>"
INDEX = (f"$v = &((*$block).2: std::vec::Vec<{FULL}>); "
         f"$inst = <Vec<{INSTRUCTION}> as Index<usize>>::index(move $v, copy $idx)")


def from_source(function, one, path, sir):
    enum = one(r"(?ms)^pub\ enum\ SIRInstruction<Addr>\ \{(.*?)^\}", sir.read_text())
    if re.findall(r"(?m)^    (\w+)(?:\(| \{)", enum) != TAGS:
        raise ValueError("unsupported SIR instruction discriminants")
    body = function(path, COLLECT)
    cmp, count, local, pos, arms = one(
        r"ifuse_counts\.get\(&value\)\.copied\(\)\.unwrap_or\(0\)(==|!=)(\d+)\{return;\}"
        r"letSome\(&\(definition_block,index\)\)=def_locations\.get\(&value\)else\{return;\};"
        r"ifdefinition_block(==|!=)block_id\|\|index(>=|>|<|<=)user_index\|\|definitions\.contains\(&index\)"
        r"\{return;\}letinstruction=&block\.instructions\[index\];if!matches!\(instruction,([^{}]+)\)"
        r"\{return;\}definitions\.insert\(index\);foroperandininst_uses\(instruction\)\{"
        r"collect_controlled_edge_defs\(block,block_id,def_locations,use_counts,index,operand,definitions,\);\}\}$",
        body)
    kinds = sorted(TAGS.index(one(r"^SIRInstruction::(\w+)\(\.\.\)$", arm)) for arm in arms.split("|"))
    body = function(path, AVAILABLE)
    limit = one(
        r"ifmatches!\(instruction,SIRInstruction::Load\(\.\.\)\)&&index(>=|>|<=|<)first_effect\.get\(&join\)"
        r"\.copied\(\)\.unwrap_or\(0\)\{returnNone;\}foroperandininst_uses\(instruction\)\{"
        r"ifmoved_values\.contains\(&operand\)\{continue;\}let&operand_block=def_blocks\.get\(&operand\)\?;"
        r"if!cfg\.graph\.dominates\(operand_block,predecessor\)\{returnNone;\}\}\}"
        r"letmutdefinitions=definitions\.into_iter\(\)\.collect::<Vec<_>>\(\);definitions\.sort_unstable\(\);", body)
    return cmp, count, local, pos, kinds, limit


def lookup(key, value, table, arg):
    return f"$p = &{arg}; $out = {TABLE}{key}, {value}, {HASH}>::get::<{key}>(copy {table}, copy $p)"


def number(g, lookup, edge):
    get = match(g[lookup["next"]], "$v = Option::<&usize>::copied(move $out)" + edge, out=lookup["out"])
    return match(g[get["next"]], "$n = Option::<usize>::unwrap_or(move $v, const 0_usize)" + edge, v=get["v"])


def collect(text):
    g = blocks(text, COLLECT)
    get = match(g["bb0"], lookup(R, "usize", "_4", "_6") + CALL)
    n = number(g, get, CALL)
    count = match(g[n["next"]], "$flag = %op(move $n, const %literal); " + BRANCH, n=n["n"])
    end = match(g[count["yes"]], "_0 = const (); goto -> @end;")
    match(g[end["end"]], "return;")
    at = match(g[count["no"]], lookup(R, f"({B}, usize)", "_3", "_6") + CALL)
    found = match(g[at["next"]], "$d = discriminant($x); switchInt(move $d) -> "
                  "[1: @some, 0: @miss, otherwise: @other];", x=at["out"])
    match(g[found["miss"]], "_0 = const (); goto -> @end;", **end)
    loc = f"no_retag copy (($x as Some).0: &({B}, usize)); "
    block = match(g[found["some"]], f"$p = {loc}$i = copy ((*$p).0: {B}); "
                  f"$q = {loc}$idx = copy ((*$q).1: usize); $a = &$i; $b = &_2; "
                  f"$flag = <{B} as PartialEq>::%op(move $a, move $b)" + CALL, x=at["out"])
    check_inputs(text, COLLECT, definition_block=block["i"], index=block["idx"], user_index="_5")
    local = match(g[block["next"]], BRANCH, flag=block["flag"])
    match(g[local["yes"]], "_0 = const (); goto -> @end;", **end)
    earlier = match(g[local["no"]], "$flag = %op(copy $idx, copy _5); " + BRANCH,
                    idx=block["idx"], yes=local["yes"])
    seen = match(g[earlier["no"]], f"$p = &(*_7); $q = &$idx; $flag = {SET}::contains::<usize>(move $p, copy $q)"
                 + CALL, idx=block["idx"])
    add = match(g[seen["next"]], BRANCH, flag=seen["flag"], yes=local["yes"])
    inst = match(g[add["no"]], INDEX + CALL, block="_1", idx=block["idx"])
    head, arms = g[inst["next"]].split(" -> [")
    match(head, "$d = discriminant((*$i)); switchInt(move $d)", i=inst["inst"])
    parts = arms.removesuffix("];").split(", ")
    other = match(parts.pop(), "otherwise: @reject")
    test = match(g[other["reject"]], "$flag = const false; goto -> @test;")
    branch = match(g[test["test"]], BRANCH, flag=test["flag"])
    match(g[branch["no"]], "_0 = const (); goto -> @end;", **end)
    tags = []
    for arm in parts:
        x = match(arm, "%tag: @accept")
        match(g[x["accept"]], "$flag = const true; goto -> @test;", **test)
        tags.append(int(x["tag"]))
    insert = match(g[branch["yes"]], f"$u = {SET}::insert(copy _7, copy $idx)" + CALL, idx=block["idx"])
    match(g[insert["next"]], "$v = pass_branchify_mux::inst_uses(copy $inst)" + CALL, inst=inst["inst"])
    match(find(g, "= " + COLLECT + "("), f"$x = copy (($item as Some).0: {R}); "
          "$u = " + COLLECT + "(copy _1, copy _2, copy _3, copy _4, copy $idx, copy $x, copy _7)"
          + EDGE, idx=block["idx"])
    literal = re.fullmatch(r"(\d+)_usize", count["literal"])
    if not literal:
        raise ValueError("expected usize use count")
    return OPS[count["op"]], literal[1], CMP[block["op"]], OPS[earlier["op"]], tags


def load_limit(text):
    g = blocks(text, AVAILABLE)
    read = match(find(g, "as Some).0: &usize);"),
                 "$q = no_retag copy (($ptr as Some).0: &usize); $idx = copy (*$q); " + INDEX + EDGE)
    check_inputs(text, AVAILABLE, instruction=read["inst"], index=read["idx"])
    tag = match(g[read["next"]], "$d = discriminant((*$inst)); switchInt(move $d) -> "
                f"[{TAGS.index('Load')}: @yes, otherwise: @no];", inst=read["inst"])
    test = match(g[tag["yes"]], "$flag = const true; goto -> @test;")
    match(g[tag["no"]], "$flag = const false; goto -> @test;", **test)
    use = match(g[test["test"]], BRANCH, flag=test["flag"])
    get = match(g[use["yes"]], lookup(B, "usize", "_6", "_7") + EDGE)
    n = number(g, get, EDGE)
    guard = match(g[n["next"]], "$flag = %op(copy $idx, move $n); " + BRANCH, idx=read["idx"],
                  n=n["n"], no=use["no"])
    match(g[guard["yes"]], "_0 = Option::<Vec<pass_branchify_mux::ControlledMovedInstruction>>::None; goto -> @end;")
    match(g[use["no"]], "$x = pass_branchify_mux::inst_uses(copy $inst)" + EDGE, inst=read["inst"])
    match(find(g, ">::sort_unstable("), "$sorted = core::slice::<impl [usize]>::sort_unstable(copy $v)" + EDGE)
    return OPS[guard["op"]]


def from_mir(text):
    return (*collect(text), load_limit(text))


def emit(rules):
    cmp, count, local, pos, kinds, limit = rules
    return f"""
namespace Optimizer.Projected

def joinUse (count : Nat) := decide (count {LEAN[cmp]} {count})
def joinForeign (defBlock join : Nat) := defBlock {local} join
def joinLate (index user : Nat) := decide (index {LEAN[pos]} user)
def joinKind (kind : Nat) := {kinds}.contains kind
def joinLoadBarrier (index first : Nat) := decide (index {LEAN[limit]} first)

theorem join_use (n) : joinUse n = decide (n ≠ 1) := by rfl
theorem join_foreign (a b) : joinForeign a b = (a != b) := by rfl
theorem join_late (i j) : joinLate i j = decide (i ≥ j) := by rfl
theorem join_kind (n) : joinKind n = [0,1,2,3,6,7].contains n := by rfl
theorem join_load_barrier (i j) : joinLoadBarrier i j = decide (i ≥ j) := by rfl

#print axioms join_use
#print axioms join_foreign
#print axioms join_late
#print axioms join_kind
#print axioms join_load_barrier
end Optimizer.Projected
"""
