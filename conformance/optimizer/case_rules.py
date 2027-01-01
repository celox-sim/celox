"""Read how CFG cleanup follows predicate aliases and indexes repeated cases."""

import re

from dce_rules import CALL, EDGE
from sccp_rules import PATH, REG
from typed_rules import blocks, body, check_inputs, closure_type, find, match, unique

PRED = "pass_control_flow_simplify::exact_equality_predicate"
INDEX = "constant_occurs_at_or_after"
CONST = PATH + "::ExactCaseConstant"
CMP = {"Lt": "<", "Le": "<="}


def from_source(function, one, path):
    code = function(path, "exact_equality_predicate")
    init = one(r"letmutinverted=false;letmutunknown_edge=(true|false);", code)
    one(re.escape("SIRInstruction::Unary(_,UnaryOp::LogicNot,source)=>{condition=*source;"
                  "inverted=!inverted;}"), code)
    one(re.escape("SIRInstruction::Unary(_,UnaryOp::Ident,source)=>{condition=*source;}"), code)
    one(re.escape("SIRInstruction::Unary(_,UnaryOp::ToTwoState,source)=>{unknown_edge=inverted;"
                  "condition=*source;}"), code)
    xor = one(r"letraw_equal_when_true=matches!\(op,BinaryOp::Eq\|BinaryOp::EqCase\|BinaryOp::EqWildcard\);"
              r"letequal_edge=raw_equal_when_true(\^|&)inverted;", code)
    side = one(r"letwildcard_rhs=matches!\(op,BinaryOp::EqWildcard\|BinaryOp::NeWildcard\)&&input(==|!=)rhs;", code)
    one(re.escape("proves_equality(known_two_state.is_none_or(|known|known.contains(&selector)),"
                  "op==BinaryOp::EqCase,wildcard_rhs,unknown_edge,equal_edge,)"
                  ".then_some((selector,constant,equal_edge))"), code)
    pos = one(
        r"^fnconstant_occurs_at_or_after\(chain:&CaseChain,constant:&ExactCaseConstant,position:usize,\)"
        r"->bool\{letSome\(positions\)=chain\.constant_positions\.get\(constant\)else\{returnfalse;\};"
        r"letfirst_possible=positions\.partition_point\(\|candidate\|\*candidate(<|<=)position\);"
        r"first_possible(<|<=)positions\.len\(\)\}$", function(path, INDEX),
    )
    one(re.escape("ifconstant_occurs_at_or_after(chain_info,known,position){continue;}"),
        function(path, "thread_correlated_case_edges"))
    return init, xor, side, pos


def index(text):
    check_inputs(text, INDEX, chain="_1", constant="_2", position="_3")
    g = blocks(text, INDEX)
    src = match(g["bb0"], f"$map = &((*_1).2: std::collections::HashMap<{CONST}, std::vec::Vec<usize>, "
                "std::hash::BuildHasherDefault<fxhash::FxHasher>>); $o = std::collections::HashMap::<"
                "ExactCaseConstant, Vec<usize>, BuildHasherDefault<FxHasher>>::get::<ExactCaseConstant>"
                "(move $map, copy _2)" + CALL)
    test = match(g[src["next"]], "$d = discriminant($o); switchInt(move $d) -> "
                 "[1: @yes, 0: @no, otherwise: @bad];", o=src["o"])
    done = match(g[test["no"]], "_0 = const false; goto -> @done;")
    get = match(g[test["yes"]], "$p = copy (($o as Some).0: &std::vec::Vec<usize>); "
                "$v = <Vec<usize> as Deref>::deref(copy $p)" + CALL, o=src["o"])
    name = INDEX + "::{closure#0}"
    pred = match(blocks(text, name)["bb0"], "$x = copy (*_2); $c = no_retag copy ((*_1).0: &usize); "
                 "$y = copy (*$c); _0 = %op(move $x, move $y); return;")
    split = match(g[get["next"]], "$ref = &_3; $f = %ty { position: move $ref }; "
                  "$pos = core::slice::<impl [usize]>::partition_point::<%ty>(copy $v, move $f)" + CALL,
                  ty=closure_type(text, name), v=get["v"])
    size = match(g[split["next"]], "$n = Vec::<usize>::len(copy $p)" + CALL, p=get["p"])
    result = match(g[size["next"]], "_0 = %cmp(copy $pos, move $n); goto -> @done;",
                   pos=split["pos"], n=size["n"], **done)
    match(g[done["done"]], "return;")
    return CMP[pred["op"]], CMP[result["cmp"]]


def predicate(text):
    g = blocks(text, PRED)
    check_inputs(text, PRED, condition="_3", known_two_state="_4")
    fn = body(text, PRED)
    names = ("inverted", "unknown_edge", "seen", "input", "selector",
             "raw_equal_when_true", "equal_edge", "wildcard_rhs")
    defs = {name: unique(re.findall(rf"debug {name} => (_\d+);", fn), name) for name in names}
    # The match arms have their own op, rhs and constant bindings. Select
    # the two tuple destructurings by their siblings in the enclosing scope.
    defs["op"], defs["rhs"] = unique(
        re.findall(r"debug lhs => _\d+;\s+debug op => (_\d+);\s+debug rhs => (_\d+);", fn),
        "binary predicate operands",
    )
    defs["constant"] = unique(
        re.findall(rf"debug input => {defs['input']};\s+debug constant => (_\d+);", fn),
        "case constant paired with input",
    )
    start = match(g["bb0"], "$a = const false; $b = const false; $c = const false; $d = const false; "
                  "$inverted = const false; $unknown_edge = const %init; $seen = "
                  f"<std::collections::HashSet<{REG}, BuildHasherDefault<FxHasher>> as Default>::default()"
                  + CALL, **defs)
    dispatch = match(find(g, "as Unary).1: celox_design::UnaryOp"),
                     "$d = discriminant((((*$i) as Unary).1: celox_design::UnaryOp)); "
                     "switchInt(move $d) -> [0: @copy, 1: @convert, 6: @invert, otherwise: @other];")
    operand = f"$src = &(((*$i) as Unary).2: {REG}); "
    read = "$arg = copy (*$src); _3 = move $arg; "
    params = dict(i=dispatch["i"], loop=start["next"], **defs)
    match(g[dispatch["copy"]], operand + read + "goto -> @loop;", **params)
    match(g[dispatch["convert"]], operand + "$v = copy $inverted; $unknown_edge = move $v; " + read
          + "goto -> @loop;", **params)
    match(g[dispatch["invert"]], operand + read + "$v = copy $inverted; $inverted = Not(move $v); "
          "goto -> @loop;", **params)
    table = match(unique(
        (b for b in g.values() if re.search(r"\[13: bb\d+, 15:", b)), "case equality table"),
        "$d = discriminant($op); switchInt(move $d) -> "
        "[13: @yes, 15: @yes, 27: @yes, otherwise: @no];", **defs)
    flag = match(g[table["no"]], "$raw_equal_when_true = const false; goto -> @next;", **defs)
    match(g[table["yes"]], "$raw_equal_when_true = const true; goto -> @next;", **flag, **defs)
    wild = match(g[flag["next"]], "$a = copy $raw_equal_when_true; $b = copy $inverted; "
                 "$equal_edge = %xor(move $a, move $b); $c = discriminant($op); "
                 "switchInt(move $c) -> [27: @yes, 28: @yes, otherwise: @no];", **defs)
    merge = match(g[wild["no"]], "$w = const false; goto -> @test;")
    match(g[wild["yes"]], "$w = const true; goto -> @test;", **merge)
    split = match(g[merge["test"]], "switchInt(move $w) -> [0: @no, otherwise: @yes];", w=merge["w"])
    left = match(g[split["no"]], "$wildcard_rhs = const false; goto -> @join;", **defs)
    side = match(g[split["yes"]], f"$x = &$input; $y = &$rhs; $wildcard_rhs = <{REG} as PartialEq>"
                 "::%opposite(move $x, move $y)" + EDGE, **defs)
    match(g[side["next"]], "goto -> @join;", **left)
    ty = closure_type(text, PRED + "::{closure#0}")
    known = match(g[left["join"]], "$ref = &$selector; $f = %ty { selector: move $ref }; "
                  f"$known = Option::<&std::collections::HashSet<{REG}, BuildHasherDefault<FxHasher>>>"
                  "::is_none_or::<%ty>(copy _4, move $f)" + EDGE, ty=ty, **defs)
    match(blocks(text, PRED + "::promoted[0]", const=True)["bb0"], "$op = EqCase; _0 = &$op; return;")
    case = match(g[known["next"]], "$p = &$op; $c = const " + PATH + "::exact_equality_predicate::promoted[0]; "
                 "$case = <celox_design::BinaryOp as PartialEq>::eq(move $p, move $c)" + EDGE, **defs)
    result = match(g[case["next"]], "$w = copy $wildcard_rhs; $u = copy $unknown_edge; $r = proves_equality("
                   "move $known, move $case, move $w, move $u, copy $equal_edge)" + EDGE, **defs,
                   known=known["known"], case=case["case"])
    match(g[result["next"]], "$drop = const false; $k = move $constant; $v = (copy $selector, move $k, "
          "copy $equal_edge); _0 = core::bool::<impl bool>::then_some::<(celox_sir::RegisterId, "
          "ExactCaseConstant, bool)>(move $r, move $v)" + EDGE, **defs, r=result["r"])
    return start["init"], {"BitXor": "^", "BitAnd": "&"}[wild["xor"]], {"eq": "==", "ne": "!="}[side["opposite"]]


def from_mir(text):
    return (*predicate(text), index(text))


def emit(rules):
    init, op, side, (before, present) = rules
    xor = {"^": "^^", "&": "&&"}[op]
    test = {"==": "id", "!=": "Bool.not"}[side]
    return f"""
namespace Optimizer.Projected

def initialUnknown := {init}
def equalEdge (positive inverted : Bool) := positive {xor} inverted
def wildcardRight (wild right : Bool) := wild && {test} right

def casePresent (positions : List Nat) (pos : Nat) :=
  decide ((positions.takeWhile fun i => decide (i {before} pos)).length {present} positions.length)

theorem initial_unknown : initialUnknown = true := by rfl
theorem equal_edge (a b : Bool) : equalEdge a b = (a ^^ b) := by rfl
theorem wildcard_right (a b : Bool) : wildcardRight a b = (a && b) := by rfl
theorem case_present (xs : List Nat) (i : Nat) :
    casePresent xs i = decide ((xs.takeWhile fun k => decide (k < i)).length < xs.length) := by rfl

#print axioms initial_unknown
#print axioms equal_edge
#print axioms wildcard_right
#print axioms case_present
end Optimizer.Projected
"""
