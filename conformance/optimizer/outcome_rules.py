"""Read SIR phi eligibility, selector width and reconstruction operations."""

import re

from dce_rules import CALL, EDGE
from sccp_rules import REG
from typed_rules import blocks, check_inputs, closure_type, find, match, unique

PLAN = "find_compressions"
APPLY = "apply_compression"
SITE = "sir_analysis::UseSite"
ADDR = "RegionedAbsoluteAddrBase<StateObjectId>"
TY = "celox_sir::RegisterType"
OP = "celox_design::BinaryOp"
INST = f"celox_sir::SIRInstruction<{ADDR}>"
BINARY = f"celox_sir::SIRInstruction::<{ADDR}>::Binary"
PUSH = f"$v = Vec::<{INST}>::push(move $ref, move $inst)" + EDGE
HASH = "BuildHasherDefault<FxHasher>"
FRESH = "pass_phi_outcome_compression::fresh_register(copy _1, copy $last, move $ty)"


def from_source(function, one, path):
    plan = function(path, PLAN)
    one(re.escape("letknown=known_two_state_registers_for_options(eu,options)"
                  ".unwrap_or_else(||known_two_state_registers(eu));"), plan)
    quantifier = one(
        r"letcontrol_only=sites\.iter\(\)\.(all|any)\(\|site\|matches!\(site,UseSite::BranchCondition\{\.\.\}\)\);",
        plan)
    one(re.escape("letargument=edge.arguments[index];letvalue=ifletSome(&value)=constants.get(&argument)"
                  "{Some(value)}elseifcontrol_only||known.contains(&argument)"
                  "{facts.on_edge(edge.predecessor,edge.outcome,argument)}else{None};"), plan)
    apply = function(path, APPLY)
    minimum = one(
        r"letselector_width=usize::BITSasusize-\(incoming\.len\(\)-1\)\.leading_zeros\(\)asusize;"
        r"letselector_type=RegisterType::Bit\{width:selector_width\.max\((\d+)\),signed:false,\};"
        r"letselector=fresh_register\(eu,&mutnext_register,selector_type\.clone\(\)\);", apply)
    yes, no = one(
        r"letreplacement=ifcandidate\.true_edges\.len\(\)==1\|\|false_count==1\{"
        r"let\(tag,operation\)=ifcandidate\.true_edges\.len\(\)==1\{\(candidate\.true_edges\[0\],"
        r"BinaryOp::(Eq|Ne)\)\}else\{lettrue_edges=candidate\.true_edges\.iter\(\)\.copied\(\)"
        r"\.collect::<HashSet<_>>\(\);letfalse_edge=\(0\.\.incoming\.len\(\)\)\.find\(\|edge\|"
        r"!true_edges\.contains\(edge\)\)\.unwrap\(\);\(false_edge,BinaryOp::(Eq|Ne)\)\};", apply)
    one(re.escape("prefix.push(SIRInstruction::Imm(constant,SIRValue::new(tag)));"
                  "prefix.push(SIRInstruction::Binary(result,selector,operation,constant,));result}"), apply)
    member, combine = one(
        r"prefix\.push\(SIRInstruction::Imm\(constant,SIRValue::new\(tag\)\)\);"
        r"prefix\.push\(SIRInstruction::Binary\(equal,selector,BinaryOp::(Eq|Ne),constant,\)\);"
        r"result=Some\(ifletSome\(previous\)=result\{letcombined=fresh_register\(eu,&mutnext_register,bit\(\)\);"
        r"prefix\.push\(SIRInstruction::Binary\(combined,previous,BinaryOp::(Or|And),equal,\)\);"
        r"combined\}else\{equal\}\);", apply)
    return quantifier, int(minimum), yes, no, member, combine


def eligibility(text):
    check_inputs(text, PLAN, eu="_1", options="_2")
    g = blocks(text, PLAN)
    default = PLAN + "::{closure#0}"
    c = blocks(text, default)
    call = match(c["bb0"], "$eu = no_retag copy (_1.0: &celox_sir::ExecutionUnit<celox_design::"
                 f"RegionedAbsoluteAddrBase<celox_design::StateObjectId>>); _0 = known_two_state_registers::<{ADDR}>"
                 "(copy $eu)" + CALL)
    match(c[call["next"]], "return;")
    marks = match(find(g, "known_two_state_registers_for_options("),
                  "$known = known_two_state_registers_for_options(copy _1, copy _2)" + EDGE)
    known = match(g[marks["next"]], "$f = %ty { eu: copy _1 }; "
                  f"$set = Option::<std::collections::HashSet<{REG}, {HASH}>>::unwrap_or_else::<%ty>"
                  "(move $known, move $f)" + EDGE, ty=closure_type(text, default), known=marks["known"])

    name = PLAN + "::{closure#2}"
    c = blocks(text, name)
    branch = match(c["bb0"], "$d = discriminant((*_2)); switchInt(move $d) -> [1: @hit, otherwise: @miss];")
    ret = match(c[branch["hit"]], "_0 = const true; goto -> @end;")
    match(c[branch["miss"]], "_0 = const false; goto -> @end;", **ret)
    match(c[ret["end"]], "return;")
    arg = match(find(g, f" as Some).0: &std::vec::Vec<optimizer::passes::analysis::{SITE}>"),
                f"$sites = copy (($o as Some).0: &std::vec::Vec<optimizer::passes::analysis::{SITE}>); "
                f"$s = <Vec<{SITE}> as Deref>::deref(copy $sites)" + EDGE)
    it = match(g[arg["next"]], f"$it = core::slice::<impl [{SITE}]>::iter(copy $s)" + EDGE, s=arg["s"])
    test = match(g[it["next"]], f"$r = &mut $it; $raw = <std::slice::Iter<'_, {SITE}> as Iterator>"
                 "::%op::<%ty>(move $r, const ZeroSized: %ty)" + EDGE, it=it["it"], ty=closure_type(text, name))
    get = match(find(g, f"HashMap::<{REG}, bool, {HASH}>::get"), "$a = copy (*$p); $x = &$constants; $y = &$a; "
                f"$v = std::collections::HashMap::<{REG}, bool, {HASH}>::get::<{REG}>(move $x, copy $y)" + EDGE)
    tag = match(g[get["next"]], "$d = discriminant($v); switchInt(move $d) -> [1: @yes, 0: @no, otherwise: @bad];",
                v=get["v"])
    some = match(g[tag["yes"]], "$i = no_retag copy (($v as Some).0: &bool); $b = copy (*$i); "
                 "$out = Option::<bool>::Some(copy $b); goto -> @join;", v=get["v"])
    gate = match(g[tag["no"]], "switchInt(copy $raw) -> [0: @test, otherwise: @fact];", raw=test["raw"])
    found = match(g[gate["test"]], "$x = &$set; $y = &$a; "
                  f"$b = std::collections::HashSet::<{REG}, {HASH}>::contains::<{REG}>(move $x, copy $y)" + EDGE,
                  set=known["set"], a=get["a"])
    br = match(g[found["next"]], "switchInt(move $b) -> [0: @skip, otherwise: @fact];", b=found["b"], fact=gate["fact"])
    match(g[br["skip"]], "$out = Option::<bool>::None; goto -> @join;", **some)
    fact = match(g[gate["fact"]], "$x = &$facts; $p = copy ((*$e).0: celox_sir::BlockId); "
                 f"$o = copy ((*$e).3: std::option::Option<({REG}, bool)>); "
                 "$out = PredicateFacts::<'_>::on_edge(move $x, move $p, move $o, copy $a)" + EDGE,
                 out=some["out"], a=get["a"])
    match(g[fact["next"]], "goto -> @join;", **some)
    check_inputs(text, PLAN, sites=arg["sites"], control_only=test["raw"], constants=get["constants"],
                 argument=get["a"], known=known["set"], facts=fact["facts"], edge=fact["e"])
    return test["op"]


def selector(text, g):
    check_inputs(text, APPLY, eu="_1", incoming="_3")
    bits = "core::num::<impl usize>"
    error = 'assert(!move ($sub.1: bool), "attempt to compute `{} - {}`, which would overflow", '
    length = match(find(g, f"{bits}::BITS"), f"$bits = const {bits}::BITS as usize (IntToInt); "
                   "$n = PtrMetadata(copy _3); $sub = SubWithOverflow(copy $n, const 1_usize); " +
                   error + "move $n, const 1_usize) -> [success: @next, unwind continue];")
    clz = match(g[length["next"]], f"$m = move ($sub.0: usize); $z = {bits}::leading_zeros(move $m)" + CALL,
                sub=length["sub"])
    count = match(g[clz["next"]], "$k = move $z as usize (IntToInt); $sub = SubWithOverflow(copy $bits, copy $k); " +
                  error + "move $bits, move $k) -> [success: @next, unwind continue];",
                  bits=length["bits"], z=clz["z"])
    lower = match(g[count["next"]], "$w = move ($sub.0: usize); "
                  "$n = <usize as Ord>::max(copy $w, const %min)" + CALL, sub=count["sub"])
    reg = match(g[lower["next"]], f"$ty = {TY}::Bit {{ width: move $n, signed: const false }}; "
                f"$ptr = &mut $last; $r = &$ty; $owned = <{TY} as Clone>::clone(move $r)" + CALL, n=lower["n"])
    fresh = match(g[reg["next"]], "$sel = " + FRESH + CALL, last=reg["ptr"], ty=reg["owned"])
    check_inputs(text, APPLY, selector_width=lower["w"], selector_type=reg["ty"], selector=fresh["sel"])
    return int(unique(re.findall(r"^(\d+)_usize$", lower["min"]), "selector floor")), fresh["sel"]


def single(text, g):
    index = match(find(g, "<Vec<usize> as Index<usize>>::index"), "$p = &((*$candidate).2: std::vec::Vec<usize>); "
                  "$i = <Vec<usize> as Index<usize>>::index(move $p, const 0_usize)" + EDGE)
    yes = match(g[index["next"]], f"$k = copy (*$i); $op = {OP}::%yes; "
                "$pair = (move $k, move $op); goto -> @join;", i=index["i"])
    name = APPLY + "::{closure#1}"
    code = blocks(text, name)
    at = match(code["bb0"], "$p = no_retag copy ((*_1).0: &std::collections::HashSet<usize, "
               f"std::hash::BuildHasherDefault<fxhash::FxHasher>>); $b = std::collections::HashSet::<usize, {HASH}>"
               "::contains::<usize>(copy $p, copy _2)" + CALL)
    match(code[at["next"]], "_0 = Not(move $b); return;", b=at["b"])
    seek = match(find(g, "Range<usize> as Iterator>::find"), "$n = PtrMetadata(copy _3); "
                 "$r = std::ops::Range::<usize> { start: const 0_usize, end: move $n }; $p = &mut $r; "
                 "$q = &$s; $f = %ty { true_edges: move $q }; $o = <std::ops::Range<usize> as Iterator>"
                 "::find::<%ty>(move $p, move $f)" + EDGE, ty=closure_type(text, name))
    missed = match(g[seek["next"]], "$k = Option::<usize>::unwrap(move $o)" + EDGE, o=seek["o"])
    no = match(g[missed["next"]], f"$op = {OP}::%no; $pair = (copy $k, move $op); drop($s)" + EDGE,
               s=seek["s"], k=missed["k"], pair=yes["pair"], next=yes["join"])
    operands = match(g[yes["join"]], f"$tag = copy ($pair.0: usize); $op = copy ($pair.1: {OP}); "
                     f"$p = &mut $n; $a = &$ty; $t = <{TY} as Clone>::clone(move $a)" + EDGE,
                     pair=yes["pair"])
    return yes["yes"], no["no"], operands["op"], missed["k"]


def from_mir(text):
    g = blocks(text, APPLY)
    minimum, sel = selector(text, g)
    yes, no, op, missing = single(text, g)
    check_inputs(text, APPLY, operation=op, false_edge=missing)
    rows = [b for b in g.values() if BINARY + "(" in b]
    if len(rows) != 3:
        raise ValueError("expected a single comparison, a membership test and a reduction")
    head = "$ref = &mut $prefix; "
    rhs = "(copy $dst, copy $left, move $op, copy $right); " + PUSH
    cmp = match(unique((b for b in rows if f"copy {op}," in b), "single comparison"),
                head + "$inst = " + BINARY + "(copy $dst, copy $left, copy $op, copy $right); " + PUSH,
                left=sel, op=op)
    check_inputs(text, APPLY, result=cmp["dst"], prefix=cmp["prefix"], constant=cmp["right"])
    pattern = head + f"$op = {OP}::%code; $inst = {BINARY}" + rhs
    test = match(unique((b for b in rows if f"copy {sel}, move" in b), "membership test"), pattern,
                 prefix=cmp["prefix"], left=sel)
    check_inputs(text, APPLY, equal=test["dst"], constant=test["right"])
    join = match(unique((b for b in rows if f", copy {test['dst']});" in b), "reduction"), pattern,
                 prefix=cmp["prefix"], right=test["dst"])
    check_inputs(text, APPLY, previous=join["left"], combined=join["dst"])
    return eligibility(text), minimum, yes, no, test["code"], join["code"]


def emit(data):
    quantifier, minimum, yes, no, member, combine = data
    sense = {"Eq": "true", "Ne": "false"}
    op = {"Or": "||", "And": "&&"}[combine]
    return f"""
namespace Optimizer.Projected

def phiControl {{α : Type}} (sites : List α) (check : α → Bool) :=
  sites.{quantifier} check

def phiEligible (control clear : Bool) := control || clear

def phiWidth (bits n : Nat) :=
  max (bits - (BitVec.ofNat bits (n - 1)).clz.toNat) {minimum}

def phiSense (one : Bool) := if one then {sense[yes]} else {sense[no]}
def phiMember := {sense[member]}
def phiCombine (left right : Bool) := left {op} right

theorem phi_control {{α : Type}} (sites : List α) (check : α → Bool) :
    phiControl sites check = sites.all check := by rfl
theorem phi_eligible (control clear : Bool) :
    phiEligible control clear = (control || clear) := by rfl
theorem phi_width (bits n : Nat) :
    phiWidth bits n = max (bits - (BitVec.ofNat bits (n - 1)).clz.toNat) 1 := by rfl
theorem phi_sense (one : Bool) : phiSense one = one := by cases one <;> rfl
theorem phi_member : phiMember = true := by rfl
theorem phi_combine (a b : Bool) : phiCombine a b = (a || b) := by rfl

#print axioms phi_control
#print axioms phi_eligible
#print axioms phi_width
#print axioms phi_sense
#print axioms phi_member
#print axioms phi_combine
end Optimizer.Projected
"""
