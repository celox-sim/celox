"""Read SCCP joins, constant representation, operand types and branch edges."""

import re

from dce_rules import CALL, EDGE
from typed_rules import blocks, check_inputs, closure_type, find, match, unique

PATH = "optimizer::passes::control_flow::pass_control_flow_simplify"
FACT = PATH + "::LatticeValue"
EVAL = "evaluate_instruction"
APPLY = "apply_sccp_rewrites"
GET = ("std::collections::HashMap::<celox_sir::RegisterId, celox_sir::RegisterType, "
       "BuildHasherDefault<FxHasher>>::get::<celox_sir::RegisterId>")
ZERO = "<num_bigint::BigUint as num_traits::Zero>::is_zero"
REG = "celox_sir::RegisterId"
TARGET = f"(celox_sir::BlockId, std::vec::Vec<{REG}>)"


def from_source(function, one, path):
    compare = one(
        r"^fnmerge_value\(values:&mutLatticeValues,register:RegisterId,incoming:LatticeValue\)->bool\{"
        r"ifmatches!\(incoming,LatticeValue::Unknown\)\{returnfalse;\}"
        r"letcurrent=values\.get\(&register\)\.unwrap_or\(&LatticeValue::Unknown\);"
        r"letnext=match\(current,incoming\)\{\(LatticeValue::Unknown,value\)=>value,"
        r"\(_,LatticeValue::Unknown\)=>returnfalse,\(LatticeValue::Overdefined,_\)=>LatticeValue::Overdefined,"
        r"\(LatticeValue::Constant\(old\),LatticeValue::Constant\(new\)\)ifold(==|!=)&new=>returnfalse,"
        r"\(LatticeValue::Constant\(_\),LatticeValue::Constant\(_\)\)\|"
        r"\(LatticeValue::Constant\(_\),LatticeValue::Overdefined\)=>LatticeValue::Overdefined,\};"
        r"if\*current==next\{false\}else\{values\.insert\(register,next\);true\}\}$",
        function(path, "merge_value"),
    )
    fields = one(
        r"^fnexact_truth\(value:Option<&LatticeValue>\)->Option<bool>\{"
        r"letLatticeValue::Constant\(value\)=value\?else\{returnNone;\};"
        r"if!value\.(mask|payload)\.is_zero\(\)\{returnNone;\}"
        r"Some\(!value\.(mask|payload)\.is_zero\(\)\)\}$",
        function(path, "exact_truth"),
    )
    cancel = one(
        r"^fnself_cancels\(types:&HashMap<RegisterId,RegisterType>,dst:RegisterId,src:RegisterId,\)->bool\{"
        r"types\.get\(&dst\)\.zip\(types\.get\(&src\)\)\.is_some_and\(\|\(out,arg\)\|"
        r"!arg\.is_signed\(\)\|\|out\.width\(\)(<=|>=)arg\.width\(\)\)\}$",
        function(path, "self_cancels"),
    )
    analyze = function(path, "analyze")
    seed = one(
        r"letmutvalues=LatticeValues::default\(\);ifletSome\(entry\)=eu\.blocks\.get\(&eu\.entry_block_id\)"
        r"\{for&parameterin&entry\.params\{values\.insert\(parameter,LatticeValue::(Unknown|Overdefined)\);\}\}",
        analyze,
    )
    one(re.escape("SIRTerminator::Branch{cond,..}=>matchexact_truth(values.get(cond)){"
                  "Some(true)=>vec![0],Some(false)=>vec![1],None=>vec![0,1],}"), analyze)
    one(r"letresult=evaluate_instruction\(instruction,&values,&eu\.register_map,known_two_state,four_state,?\);"
        r"ifmerge_value\(&mutvalues,dst,result\)", analyze)
    one(re.escape("for(&parameter,&argument)intarget_block.params.iter().zip(edge.arguments.iter()){"
                  "letargument_value=values.get(&argument).cloned().unwrap_or(LatticeValue::Unknown);"
                  "ifmerge_value(&mutvalues,parameter,argument_value)"), analyze)
    code = function(path, EVAL)
    field = one(
        r"SIRInstruction::Imm\(_,value\)=>\{letvalue=iffour_state\{value\.clone\(\)\}"
        r"else\{SIRValue::new\(value\.(payload|mask)\.clone\(\)\)\};LatticeValue::Constant\(value\)\}", code,
    )
    sign = one(
        r"let\(Some\(src\),Some\(out\)\)=\(types\.get\(source\),types\.get\(dst\)\)else"
        r"\{returnLatticeValue::Overdefined;\};constant\(celox_sir::interp::alu_unary\("
        r"op,value,src\.width\(\),(src|out)\.is_signed\(\),out\.width\(\)\)\.ok\(\),\)", code,
    )
    signed = one(
        r"let\(Some\(lt\),Some\(rt\),Some\(out\)\)=\(types\.get\(lhs\),types\.get\(rhs\),types\.get\(dst\)\)"
        r"else\{returnLatticeValue::Overdefined;\};constant\(celox_sir::interp::alu_binary\("
        r"op,l,r,lt\.width\(\),rt\.width\(\),out\.width\(\),(lt|rt|out)\.is_signed\(\),four_state,\)\.ok\(\),\)",
        code,
    )
    one(re.escape("BinaryOp::Sub|BinaryOp::Xorifself_cancels(types,*dst,*lhs)=>{"
                  "returnLatticeValue::Constant(SIRValue::new(0u8));}"), code)
    one(re.escape("BinaryOp::Sub|BinaryOp::Xoriftwo_state(*lhs)&&self_cancels(types,*dst,*lhs)=>{"
                  "returnSome(SIRInstruction::Imm(*dst,SIRValue::new(0u8)));}"),
        function(path, "algebraic_replacement"))
    branch = one(
        r"SIRTerminator::Branch\{cond,true_block,false_block,\}=>exact_truth\(analysis\.values\.get\(cond\)\)"
        r"\.map\(\|truth\|\{iftruth\{SIRTerminator::Jump\((\w+)\.0,\1\.1\.clone\(\)\)\}"
        r"else\{SIRTerminator::Jump\((\w+)\.0,\2\.1\.clone\(\)\)\}\}\)", function(path, APPLY),
    )
    return compare, fields, cancel, seed, field, sign, signed, branch


def truth(text):
    g = blocks(text, "exact_truth")
    read = match(g["bb0"], "$out = <Option<&LatticeValue> as Try>::branch(copy _1)" + CALL)
    some = match(g[read["next"]], "$d = discriminant($out); switchInt(move $d) -> "
                 "[0: @some, 1: @none, otherwise: @bad];", out=read["out"])
    done = match(g[some["none"]], "_0 = <Option<bool> as FromResidual<Option<!>>>::"
                 "from_residual(const Option::<!>::None)" + CALL)["next"]
    const = match(g[some["some"]], f"$r = copy (($out as Continue).0: &{FACT}); "
                  "$d = discriminant((*$r)); switchInt(move $d) -> [1: @const, otherwise: @other];", out=read["out"])
    check = match(g[const["const"]], "$v = &(((*$r) as Constant).0: celox_sir::SIRValue); "
                  f"$m = &((*$v).%plane: num_bigint::BigUint); $ok = {ZERO}(move $m)" + CALL, r=const["r"])
    edge = match(g[check["next"]], "switchInt(move $ok) -> [0: @unknown, otherwise: @known];", ok=check["ok"])
    for label in (const["other"], edge["unknown"]):
        match(g[label], "_0 = Option::<bool>::None; goto -> @done;", done=done)
    bit = match(g[edge["known"]], f"$p = &((*$v).%plane: num_bigint::BigUint); $z = {ZERO}(move $p)" +
                CALL, v=check["v"])
    match(g[bit["next"]], "$b = Not(move $z); _0 = Option::<bool>::Some(move $b); goto -> @done;",
          z=bit["z"], done=done)
    match(g[done], "return;")
    return tuple(("payload", "mask")[int(x["plane"])] for x in (check, bit))


def type_pair(text, name):
    g = blocks(text, name)
    ty = closure_type(text, name + "::{closure#0}")
    dst = match(g["bb0"], f"$p = &_2; $x = {GET}(copy _1, copy $p)" + CALL)
    src = match(g[dst["next"]], f"$p = &_3; $y = {GET}(copy _1, copy $p)" + CALL)
    reg = "&celox_sir::RegisterType"
    zip_ = match(g[src["next"]], f"$pair = Option::<{reg}>::zip::<{reg}>(move $x, move $y)" + CALL,
                 x=dst["x"], y=src["y"])
    match(g[zip_["next"]], f"_0 = Option::<({reg}, {reg})>::is_some_and::<%ty>"
          "(move $pair, const ZeroSized: %ty)" + CALL, ty=ty, pair=zip_["pair"])
    return blocks(text, name + "::{closure#0}"), reg


def cancellation(text):
    g, reg = type_pair(text, "self_cancels")
    use = match(g["bb0"], f"$out = copy (_2.0: {reg}); $arg = copy (_2.1: {reg}); "
                "$s = celox_sir::RegisterType::is_signed(copy $arg)" + CALL)
    branch = match(g[use["next"]], "switchInt(move $s) -> [0: @no, otherwise: @yes];", s=use["s"])
    done = match(g[branch["no"]], "_0 = const true; goto -> @done;")
    a = match(g[branch["yes"]], "$a = celox_sir::RegisterType::width(copy $out)" + CALL, out=use["out"])
    b = match(g[a["next"]], "$b = celox_sir::RegisterType::width(copy $arg)" + CALL, arg=use["arg"])
    cmp = match(g[b["next"]], "_0 = %op(move $a, move $b); goto -> @done;", a=a["a"], b=b["b"], **done)
    return {"Le": "<=", "Ge": ">="}[cmp["op"]]


def join(text):
    g = blocks(text, "merge_value")
    match(blocks(text, "merge_value::promoted[0]", const=True)["bb0"],
          "$v = LatticeValue::Unknown; _0 = &$v; return;")
    start = match(g["bb0"], "$live = const false; $a = const false; $b = const false; "
                  "$c = const false; $live = const true; $d = discriminant(_3); "
                  "switchInt(move $d) -> [0: @unk, otherwise: @more];")
    guard = match(g[start["unk"]], "$flag = const true; goto -> @check;")
    match(g[start["more"]], "$flag = const false; goto -> @check;", **guard)
    entry = match(g[guard["check"]], "switchInt(move $flag) -> [0: @read, otherwise: @skip];", **guard)
    match(g[entry["skip"]], "_0 = const false; goto -> @end;")
    get = match(g[entry["read"]], "$p = &(*_1); $r = &_2; $get = LatticeValues::get(move $p, copy $r)" + EDGE)
    cur = match(g[get["next"]], f"$bottom = const {PATH}::merge_value::promoted[0]; "
                "$cur = Option::<&LatticeValue>::unwrap_or(move $get, copy $bottom)" + EDGE, get=get["get"])
    old = f" = no_retag copy ($pair.0: &{FACT}); "
    pair = match(g[cur["next"]], "$live = const false; $v = move _3; $b = const true; $c = const true; "
                 "$pair = (copy $cur, move $v); $p" + old + "$d = discriminant((*$p)); "
                 "switchInt(move $d) -> [0: @unk, otherwise: @known];",
                 cur=cur["cur"], live=start["live"], b=start["b"], c=start["c"])
    take = match(g[pair["unk"]], f"$b = const false; $c = const false; $v = move ($pair.1: {FACT}); "
                 "$a = const true; $next = move $v; goto -> @join;",
                 pair=pair["pair"], a=start["a"], b=start["b"], c=start["c"])
    incoming = f"$d = discriminant(($pair.1: {FACT})); switchInt(move $d) -> "
    test = match(g[pair["known"]], incoming + "[0: @skip, otherwise: @go];", pair=pair["pair"])
    match(g[test["skip"]], "_0 = const false; goto -> @end;")
    form = match(g[test["go"]], "$r" + old + "$d = discriminant((*$r)); switchInt(move $d) -> "
                 "[1: @const, 2: @top, otherwise: @bad];", pair=pair["pair"])
    branch = match(g[form["const"]], incoming + "[1: @test, 2: @top, otherwise: @bad];",
                   pair=pair["pair"], bad=form["bad"])
    for bb in (form["top"], branch["top"]):
        match(g[bb], "$a = const true; $next = LatticeValue::Overdefined; goto -> @join;", a=start["a"], **take)
    compare = match(
        g[branch["test"]], "$r" + old + "$l = &(((*$r) as Constant).0: celox_sir::SIRValue); "
        f"$x = &$l; $v = &((($pair.1: {FACT}) as Constant).0: celox_sir::SIRValue); "
        "$a = copy $v; $y = &$a; $same = <&celox_sir::SIRValue as PartialEq>::%op(copy $x, move $y)" + EDGE,
        pair=pair["pair"],
    )
    skip = match(g[compare["next"]], "switchInt(move $same) -> [0: @top, otherwise: @sameCase];",
                 same=compare["same"], top=branch["top"])
    match(g[skip["sameCase"]], "$c = const false; $v = move ((($pair.1: " + FACT +
          ") as Constant).0: celox_sir::SIRValue); _0 = const false; drop($v)" + EDGE,
          c=start["c"], pair=pair["pair"])
    diff = match(find(g, "<LatticeValue as PartialEq>::eq"),
                 "$b = const false; $b = const false; $c = const false; $p = &$v; "
                 "$eq = <LatticeValue as PartialEq>::eq(copy $cur, move $p)" + EDGE,
                 cur=cur["cur"], v=take["next"], b=start["b"], c=start["c"])
    write = match(g[diff["next"]], "switchInt(move $eq) -> [0: @update, otherwise: @same];", eq=diff["eq"])
    done = match(g[write["same"]], "_0 = const false; goto -> @end;")
    ins = match(g[write["update"]], "$a = const false; $new = move $value; "
                "$u = LatticeValues::insert(copy _1, copy _2, move $new)" + EDGE, a=start["a"], value=take["next"])
    match(g[ins["next"]], "_0 = const true; goto -> @end;", **done)
    return {"eq": "==", "ne": "!="}[compare["op"]]


def entry(text):
    g = blocks(text, "analyze")
    init = match(find(g, "<LatticeValues as Default>"), "$values = <LatticeValues as Default>::default()" + EDGE)
    block = "celox_sir::BasicBlock<celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>>"
    table = f"std::collections::HashMap<celox_sir::BlockId, {block}, std::hash::BuildHasherDefault<fxhash::FxHasher>>"
    read = match(g[init["next"]], "$active = const true; $map = &((*_1).1: " + table +
                 "); $id = &((*_1).0: celox_sir::BlockId); $out = std::collections::HashMap::<celox_sir::BlockId, "
                 "celox_sir::BasicBlock<RegionedAbsoluteAddrBase<StateObjectId>>, BuildHasherDefault<FxHasher>>::"
                 "get::<celox_sir::BlockId>(move $map, copy $id)" + EDGE)
    found = match(g[read["next"]], "$d = discriminant($out); switchInt(move $d) -> "
                  "[1: @entry, 0: @end, otherwise: @bad];", out=read["out"])
    params = match(g[found["entry"]], f"$b = copy (($out as Some).0: &{block}); $p = &((*$b).1: std::vec::Vec<{REG}>); "
                   f"$init = <&Vec<{REG}> as IntoIterator>::into_iter(move $p)" + EDGE, out=read["out"])
    loop = match(g[params["next"]], "$it = move $init; goto -> @loop;", init=params["init"])
    nxt = match(g[loop["loop"]], f"$p = &mut $it; $arg = <std::slice::Iter<'_, {REG}> as Iterator>::next(copy $p)" +
                EDGE, it=loop["it"])
    add = match(g[nxt["next"]], "$d = discriminant($arg); switchInt(move $d) -> "
                "[0: @end, 1: @add, otherwise: @bad];", arg=nxt["arg"], end=found["end"], bad=found["bad"])
    set_ = match(g[add["add"]], f"$x = no_retag copy (($arg as Some).0: &{REG}); $param = copy (*$x); "
                 "$map = &mut $values; $top = LatticeValue::%seed; "
                 "$u = LatticeValues::insert(move $map, copy $param, move $top)" + EDGE,
                 arg=nxt["arg"], values=init["values"])
    match(g[set_["next"]], "goto -> @loop;", loop=loop["loop"])
    # Mask facts and execution mode are independent even for Bit inputs.
    types = (f"std::collections::HashMap<{REG}, celox_sir::RegisterType, "
             "std::hash::BuildHasherDefault<fxhash::FxHasher>>")
    ev = match(find(g, " = evaluate_instruction("),
               f"$dst = copy (($out as Some).0: {REG}); $ptr = &$values; $tys = &((*_1).2: {types}); "
               "$result = evaluate_instruction(copy $inst, copy $ptr, copy $tys, copy _2, copy _3)" + EDGE,
               values=init["values"])
    match(g[ev["next"]], "$p = &mut $values; $flag = merge_value(copy $p, copy $dst, copy $result)" + EDGE,
          values=init["values"], dst=ev["dst"], result=ev["result"])
    check_inputs(text, "analyze", entry=params["b"], parameter=set_["param"], values=init["values"],
                 known_two_state="_2", four_state="_3", instruction=ev["inst"], dst=ev["dst"], result=ev["result"])
    return set_["seed"]


def alu(text, g, binary, four):
    names = ("lt", "rt", "out") if binary else ("src", "out")
    get_types = "".join(
        "$" + name + f" = copy ((($tuple.{index}: std::option::Option<&celox_sir::RegisterType>) as Some).0: "
        "&celox_sir::RegisterType); " for index, name in enumerate(names)
    )
    order = ("lt", "rt", "out", "sign") if binary else ("src", "sign", "out")
    block = unique(
        (code for code in g.values() if "celox_sir::RegisterType::width(" in code and
         code.count("as Some).0: &celox_sir::RegisterType") == len(names)), "SCCP type tuple",
    )
    prefix = get_types + "$factory = &$constant; "
    bound, args = {}, {}
    for name in order:
        if name == "sign":
            pattern = "$value = celox_sir::RegisterType::is_signed(copy $signed)"
        else:
            pattern = "$value = celox_sir::RegisterType::width(copy $" + name + ")"
        result = match(block, prefix + pattern + CALL, **bound)
        args[name] = result.pop("value")
        block = g[result.pop("next")]
        bound.update(result)
        prefix = ""
    common = "$value = celox_sir::interp::alu_"
    if binary:
        call = "binary(copy $op, copy $l, copy $r, move $lt, move $rt, move $out, move $sign, copy $mode)"
    else:
        call = "unary(copy $op, copy $arg, move $src, move $sign, move $out)"
    use = match(block, common + call + CALL, mode=four, **args)
    check_inputs(text, EVAL, op=use["op"], **{k: bound[k] for k in names})
    if binary:
        check_inputs(text, EVAL, l=use["l"], r=use["r"])
    else:
        check_inputs(text, EVAL, value=use["arg"])
    convert = match(g[use["next"]], "$opt = Result::<celox_sir::SIRValue, InterpError>::ok(move $v)" +
                    CALL, v=use["value"])
    match(g[convert["next"]], "$args = (move $opt,); _0 = <%ty as Fn<(Option<celox_sir::SIRValue>,)>>::call"
          "(move $factory, move $args)" + CALL, opt=convert["opt"], factory=bound["factory"],
          ty=closure_type(text, EVAL + "::{closure#1}"))
    return unique((k for k in names if bound[k] == bound["signed"]), "SCCP signed operand")


def operands(text):
    g = blocks(text, EVAL)
    check_inputs(text, EVAL, four_state="_5", known_two_state="_4")
    test = match(find(g, " as Imm).1: celox_sir::SIRValue"),
                 "$v = &(((*_1) as Imm).1: celox_sir::SIRValue); "
                 "switchInt(copy $mode) -> [0: @two, otherwise: @four];", mode="_5")
    keep = match(g[test["four"]], "$out = <celox_sir::SIRValue as Clone>::clone(copy $v)" + CALL, v=test["v"])
    part = match(g[test["two"]], "$p = &((*$v).%plane: num_bigint::BigUint); "
                 "$x = <num_bigint::BigUint as Clone>::clone(move $p)" + CALL, v=test["v"])
    match(g[part["next"]], "$out = celox_sir::SIRValue::new::<num_bigint::BigUint>(move $x)" + CALL,
          x=part["x"], **keep)
    match(g[keep["next"]], "$v = move $out; _0 = LatticeValue::Constant(move $v); goto -> @end;", out=keep["out"])
    return (("payload", "mask")[int(part["plane"])],
            alu(text, g, False, "_5"), alu(text, g, True, "_5"))


def branch(text):
    g = blocks(text, APPLY)
    name = APPLY + "::{closure#4}"
    src = match(
        find(g, " as Branch).0: "),
        f"$cond = &(((*$t) as Branch).0: {REG}); $yes = &(((*$t) as Branch).1: {TARGET}); "
        f"$no = &(((*$t) as Branch).2: {TARGET}); $map = &((*_2).1: {PATH}::LatticeValues); "
        "$v = LatticeValues::get(move $map, copy $cond)" + EDGE,
    )
    lookup = match(g[src["next"]], "$b = exact_truth(move $v)" + EDGE, v=src["v"])
    use = match(g[lookup["next"]], "$f = %ty { true_block: copy $yes, false_block: copy $no }; "
                "$out = Option::<bool>::map::<celox_sir::SIRTerminator, %ty>(move $b, move $f)" + EDGE,
                ty=closure_type(text, name), yes=src["yes"], no=src["no"], b=lookup["b"])
    some = match(find(g, f"discriminant({use['out']});"), "$d = discriminant($out); "
                 "switchInt(move $d) -> [1: @rewrite, 0: @next, otherwise: @bad];", out=use["out"])
    put = match(g[some["rewrite"]], "$value = move (($out as Some).0: celox_sir::SIRTerminator); "
                "drop(((*$block).3: celox_sir::SIRTerminator)) -> [return: @store, unwind: @bad];", out=use["out"])
    match(g[put["store"]],  "((*$block).3: celox_sir::SIRTerminator) = copy $value; "
          "$changed = const true; goto -> @next;",
          value=put["value"], block=put["block"], next=some["next"])
    g = blocks(text, name)
    arms_ = match(g["bb0"], "switchInt(copy _2) -> [0: @no, otherwise: @yes];")
    edges = []
    for flag in ("yes", "no"):
        read = match(
            g[arms_[flag]], f"$x = no_retag copy (_1.%field: &{TARGET}); $dst = copy ((*$x).0: celox_sir::BlockId); "
            f"$y = no_retag copy (_1.%field: &{TARGET}); $args = &((*$y).1: std::vec::Vec<{REG}>); "
            f"$copy = <Vec<{REG}> as Clone>::clone(move $args)" + CALL,
        )
        done = match(g[read["next"]], "_0 = Jump(move $dst, move $copy); goto -> @end;", **read)
        match(g[done["end"]], "return;")
        edges.append(("true_block", "false_block")[int(read["field"])])
    return tuple(edges)


def from_mir(text):
    return join(text), truth(text), cancellation(text), entry(text), *operands(text), branch(text)


def emit(rules):
    compare, (mask, payload), rel, seed, plane, sign, signed, (yes, no) = rules
    eq = {"==": "=", "!=": "≠"}[compare]
    op = {"<=": "≤", ">=": "≥"}[rel]
    start = {"Unknown": "unknown", "Overdefined": "over"}[seed]
    unary = {"src": "_source", "out": "_dest"}[sign]
    binary = {"lt": "_left", "rt": "_right", "out": "_dest"}[signed]
    edge = {"true_block": "_yes", "false_block": "_no"}
    return f"""
namespace Optimizer.Projected
open Sir Sir.Execution Sir.Execution.Sccp

def sccpJoin {{α : Type}} [DecidableEq α] (before input : Fact α) : Fact α :=
  match before, input with
  | _, .unknown => before
  | .unknown, _ => input
  | .over, _ => .over
  | .constant a, .constant b => if a {eq} b then before else .over
  | .constant _, .over => .over

def sccpTruth {{n : Nat}} : Fact (Sir.Word n) → Option Bool
  | .constant x => if x.{mask} = 0 then some (decide (x.{payload} ≠ 0)) else none
  | _ => none

def sccpCancel (signed : Bool) (out arg : Nat) := !signed || decide (out {op} arg)

def sccpEntry (α : Type) : Fact α := .{start}

def sccpImm {{n : Nat}} (four : Bool) (x : Sir.Word n) : Sir.Word n :=
  if four then x else ⟨x.{plane}, 0⟩

def sccpUnary (_source _dest : Bool) := {unary}
def sccpBinary (_left _right _dest : Bool) := {binary}

def sccpJump (b : Bool) (_yes _no : Edge) : Terminator :=
  if b then .jump {edge[yes]} else .jump {edge[no]}

theorem sccp_join {{α : Type}} [DecidableEq α] (a b : Fact α) :
    sccpJoin a b = Fact.join a b := by cases a <;> cases b <;> rfl

theorem sccp_truth {{n : Nat}} (x : Fact (Sir.Word n)) : sccpTruth x = Sccp.truth x := by
  cases x <;> rfl

theorem sccp_cancel (signed : Bool) (out arg : Nat) :
    sccpCancel signed out arg = (!signed || decide (out ≤ arg)) := by rfl

theorem sccp_entry (α : Type) : sccpEntry α = .over := by rfl

theorem sccp_imm {{n : Nat}} (four : Bool) (x : Sir.Word n) :
    sccpImm four x = effective four x := by rfl

theorem sccp_unary (a b : Bool) : sccpUnary a b = a := by rfl
theorem sccp_binary (a b c : Bool) : sccpBinary a b c = a := by rfl

theorem sccp_jump (b : Bool) (yes no : Edge) :
    sccpJump b yes no = .jump (if b then yes else no) := by cases b <;> rfl

#print axioms sccp_join
#print axioms sccp_truth
#print axioms sccp_cancel
#print axioms sccp_entry
#print axioms sccp_imm
#print axioms sccp_unary
#print axioms sccp_binary
#print axioms sccp_jump
end Optimizer.Projected
"""
