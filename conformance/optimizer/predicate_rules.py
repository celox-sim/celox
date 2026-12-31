"""Extract the arithmetic, equality and dominance guards used by CFG cleanup."""

import re

from dce_rules import CALL
from sccp_rules import type_pair
from typed_rules import blocks, check_inputs, closure_type, find, match

DOM = "branch_edge_dominates_block"
CFG = "celox_sir::cfg::SirCfg"


def from_source(function, one, path, shared):
    positive = one(r"^fnpositive_one\(signed:bool,width:usize\)->bool\{!signed\|\|width(>=|>)1\}$",
                   function(path, "positive_one"))
    one(re.escape("BinaryOp::Mulifis_one(*lhs)&&two_state(*rhs)&&types.get(lhs)"
                  ".is_some_and(|t|positive_one(t.is_signed(),t.width()))"),
        function(path, "algebraic_replacement"))
    equality = one(
        r"^fnproves_equality\(known:bool,case_eq:bool,wildcard_rhs:bool,unknown_edge:bool,"
        r"equal_edge:bool,\)->bool\{known\|\|case_eq\|\|\(!wildcard_rhs&&unknown_edge(==|!=)equal_edge\)\}$",
        function(path, "proves_equality"),
    )
    widths = one(
        r"^pub\(incrate::optimizer\)fnsame_width\(types:&HashMap<RegisterId,RegisterType>,x:RegisterId,y:RegisterId,?\)->bool\{"
        r"types\.get\(&x\)\.zip\(types\.get\(&y\)\)\.is_some_and\(\|\(a,b\)\|a\.width\(\)(==|!=)b\.width\(\)\)\}$",
        function(shared, "same_width"),
    )
    for name in ("exact_case_constant", "canonical_case_register", "resolve_thread_condition"):
        code = function(path, name)
        one(re.escape("SIRInstruction::Unary(_,UnaryOp::Ident,source)"
                      "ifsame_width(&eu.register_map,register,*source)=>{register=*source;}"), code)
        one(re.escape("SIRInstruction::Unary(_,UnaryOp::ToTwoState,source)"
                      "ifsame_width(&eu.register_map,register,*source)"
                      "&&known_two_state.is_none_or(|known|known.contains(source))=>{register=*source;}"), code)
    cond = function(path, "simplify_dominated_muxes")
    one(re.escape("&&known_two_state.is_none_or(|known|known.contains(cond)){branch_facts.entry(*cond)"), cond)
    one(re.escape("ifsource!=block_id&&branch_edge_dominates_block(&cfg,source,successor,block_id)"), cond)
    args = function(path, "collect_edge_parameter_facts")
    one(re.escape("iftarget==eu.entry_block_id{continue;}"), args)
    one(re.escape("ifarguments.get(index)!=Some(condition)||known_two_state.is_some_and("
                  "|known|!known.contains(condition)){valid=false;break;}"), args)
    dom = one(
        r"^fnbranch_edge_dominates_block\(cfg:&SirCfg,source:BlockId,successor:BlockId,block:BlockId,\)"
        r"->bool\{ifsource==successor\|\|cfg\.dominates\(successor,source\)\|\|"
        r"!cfg\.dominates\(successor,block\)\{returnfalse;\}"
        r"let\(Some\(source\),Some\(successor\)\)=\(cfg\.block_index\(source\),cfg\.block_index\(successor\)\)"
        r"else\{returnfalse;\};cfg\.predecessors\[successor\]\.iter\(\)\.all\(\|&predecessor\|"
        r"\{predecessor(==|!=)source\|\|cfg\.dominates\(cfg\.block_ids\[successor\],"
        r"cfg\.block_ids\[predecessor\]\)\}\)\}$", function(path, DOM),
    )
    return positive, equality, widths, dom


def positive(text):
    name = "positive_one"
    check_inputs(text, name, signed="_1", width="_2")
    g = blocks(text, name)
    flag = match(g["bb0"], "switchInt(copy _1) -> [0: @no, otherwise: @yes];")
    done = match(g[flag["no"]], "_0 = const true; goto -> @done;")
    cmp = match(g[flag["yes"]], "_0 = %op(copy _2, const 1_usize); goto -> @done;", **done)
    match(g[done["done"]], "return;")
    g = blocks(text, "algebraic_replacement::{closure#6}")
    sign = match(g["bb0"], "$s = celox_sir::RegisterType::is_signed(copy _2)" + CALL)
    width = match(g[sign["next"]], "$w = celox_sir::RegisterType::width(copy _2)" + CALL)
    match(g[width["next"]], "_0 = positive_one(move $s, move $w)" + CALL, s=sign["s"], w=width["w"])
    return {"Gt": ">", "Ge": ">="}[cmp["op"]]


EQ = {"Eq": "==", "Ne": "!="}


def equality(text):
    name = "proves_equality"
    check_inputs(text, name, known="_1", case_eq="_2", wildcard_rhs="_3", unknown_edge="_4", equal_edge="_5")
    g = blocks(text, name)
    known = match(g["bb0"], "switchInt(copy _1) -> [0: @unknown, otherwise: @yes];")
    case = match(g[known["unknown"]], "switchInt(copy _2) -> [0: @other, otherwise: @yes];", yes=known["yes"])
    wild = match(g[case["other"]], "switchInt(copy _3) -> [0: @plain, otherwise: @no];")
    done = match(g[known["yes"]], "_0 = const true; goto -> @done;")
    match(g[wild["no"]], "_0 = const false; goto -> @done;", **done)
    cmp = match(g[wild["plain"]], "_0 = %op(copy _4, copy _5); goto -> @done;", **done)
    match(g[done["done"]], "return;")
    find(blocks(text, "pass_control_flow_simplify::exact_equality_predicate"), " = proves_equality(")
    return EQ[cmp["op"]]


def width(text):
    g, reg = type_pair(text, "shared::same_width")
    x = match(g["bb0"], f"$a = copy (_2.0: {reg}); $b = copy (_2.1: {reg}); "
              "$x = celox_sir::RegisterType::width(copy $a)" + CALL)
    y = match(g[x["next"]], "$y = celox_sir::RegisterType::width(copy $b)" + CALL, b=x["b"])
    cmp = match(g[y["next"]], "_0 = %op(move $x, move $y); return;", x=x["x"], y=y["y"])
    return EQ[cmp["op"]]


def predecessor(text):
    g = blocks(text, DOM + "::{closure#0}")
    start = match(g["bb0"], "$p = copy (*_2); $ref = no_retag copy ((*_1).0: &usize); $src = copy (*$ref); "
                  "$test = %op(copy $p, move $src); switchInt(move $test) -> [0: @other, otherwise: @yes];")
    end = match(g[start["yes"]], "_0 = const true; goto -> @end;")
    field = f"no_retag copy ((*_1).1: &{CFG}); "
    at = "<Vec<celox_sir::BlockId> as Index<usize>>::index"
    suc = match(g[start["other"]], f"$cfg = {field}$x = {field}$ids = &((*$x).0: std::vec::Vec<celox_sir::BlockId>); "
                f"$ref = no_retag copy ((*_1).2: &usize); $i = copy (*$ref); $s = {at}(move $ids, move $i)" + CALL)
    pred = match(g[suc["next"]], f"$suc = copy (*$s); $z = {field}$ids = &((*$z).0: std::vec::Vec<celox_sir::BlockId>); "
                 f"$q = {at}(move $ids, copy $p)" + CALL, s=suc["s"], p=start["p"])
    match(g[pred["next"]], f"$prev = copy (*$q); _0 = {CFG}::dominates(copy $cfg, move $suc, move $prev)"
          + CALL, q=pred["q"], cfg=suc["cfg"], suc=pred["suc"], next=end["end"])
    match(g[end["end"]], "return;")
    return EQ[start["op"]]


def dominance(text):
    check_inputs(text, DOM, cfg="_1", source="_2", successor="_3", block="_4")
    g = blocks(text, DOM)
    s = match(g["bb0"], "$a = &_2; $b = &_3; $eq = <celox_sir::BlockId as PartialEq>::eq(move $a, move $b)" + CALL)
    skip = match(g[s["next"]], "switchInt(move $eq) -> [0: @back, otherwise: @no];", eq=s["eq"])
    done = match(g[skip["no"]], "_0 = const false; goto -> @done;")
    back = match(g[skip["back"]], f"$b = {CFG}::dominates(copy _1, copy _3, copy _2)" + CALL)
    want = match(g[back["next"]], "switchInt(move $b) -> [0: @block, otherwise: @no];", b=back["b"], no=skip["no"])
    hit = match(g[want["block"]], f"$h = {CFG}::dominates(copy _1, copy _3, copy _4)" + CALL)
    get = match(g[hit["next"]], "switchInt(move $h) -> [0: @no, otherwise: @index];", h=hit["h"], no=skip["no"])
    x = match(g[get["index"]], f"$x = {CFG}::block_index(copy _1, copy _2)" + CALL)
    y = match(g[x["next"]], f"$y = {CFG}::block_index(copy _1, copy _3)" + CALL)
    pair = match(g[y["next"]], "$z = (move $x, move $y); $d = discriminant(($z.0: std::option::Option<usize>)); "
                 "switchInt(move $d) -> [1: @yes, 0: @absent, otherwise: @bad];", x=x["x"], y=y["y"])
    take = match(g[pair["yes"]], "$flag = discriminant(($z.1: std::option::Option<usize>)); switchInt(move $flag) -> "
                 "[1: @both, 0: @absent, otherwise: @bad];", **pair)
    match(g[pair["absent"]], "_0 = const false; goto -> @done;", **done)
    match(g[pair["bad"]], "unreachable;")
    src = match(g[take["both"]], "$s = copy ((($z.0: std::option::Option<usize>) as Some).0: usize); "
                "$t = copy ((($z.1: std::option::Option<usize>) as Some).0: usize); "
                "$pred = &((*_1).2: std::vec::Vec<std::vec::Vec<usize>>); "
                "$vec = <Vec<Vec<usize>> as Index<usize>>::index(move $pred, copy $t)" + CALL, z=pair["z"])
    ps = match(g[src["next"]], "$xs = <Vec<usize> as Deref>::deref(copy $vec)" + CALL, vec=src["vec"])
    it = match(g[ps["next"]], "$it = core::slice::<impl [usize]>::iter(copy $xs)" + CALL, xs=ps["xs"])
    ty = closure_type(text, DOM + "::{closure#0}")
    match(g[it["next"]], "$a = &mut $it; $b = &$s; $c = &$t; "
          "$f = %ty { source: move $b, cfg: copy _1, successor: move $c }; "
          "_0 = <std::slice::Iter<'_, usize> as Iterator>::all::<%ty>(move $a, move $f)" + CALL,
          ty=ty, it=it["it"], s=src["s"], t=src["t"], next=done["done"])
    match(g[done["done"]], "return;")
    find(blocks(text, "simplify_dominated_muxes"), " = branch_edge_dominates_block(")
    return predecessor(text)


def from_mir(text):
    return positive(text), equality(text), width(text), dominance(text)


def emit(rules):
    one, eq, widths, dom = rules
    test = {"==": "id", "!=": "Bool.not"}[dom]
    return f"""
namespace Optimizer.Projected

def positiveOne (signed : Bool) (width : Nat) := !signed || decide (width {one} 1)

def provesEquality (known caseEq wildcardRhs unknownEdge equalEdge : Bool) :=
  known || caseEq || (!wildcardRhs && unknownEdge {eq} equalEdge)

def sameWidth (x y : Nat) := x {widths} y

def edgeDominates (same back inside : Bool) (predecessors : List (Bool × Bool)) :=
  if same || back || !inside then false
  else predecessors.all (fun p => {test} p.1 || p.2)

theorem positive_one (s : Bool) (n : Nat) :
    positiveOne s n = (!s || decide (n > 1)) := by rfl

theorem proves_equality (a b c d e : Bool) :
    provesEquality a b c d e = (a || b || (!c && d != e)) := by rfl

theorem same_width (a b : Nat) : sameWidth a b = (a == b) := by rfl

theorem edge_dominates (s b i : Bool) (ps : List (Bool × Bool)) :
    edgeDominates s b i ps = (!s && !b && i && ps.all (fun p => p.1 || p.2)) := by
  cases s <;> cases b <;> cases i <;> rfl

#print axioms positive_one
#print axioms proves_equality
#print axioms same_width
#print axioms edge_dominates
end Optimizer.Projected
"""
