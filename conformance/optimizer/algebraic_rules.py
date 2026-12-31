"""SIR algebraic identities, including the order of the two candidate sources."""

import re

from dce_rules import BRANCH, CALL, EDGE
from logic_rules import INSTRUCTION, SIMPLIFY, constant_guard, exact_guard
from sccp_rules import GET, REG
from typed_rules import blocks, check_inputs, closure_type, match, unique

TY = "celox_sir::RegisterType"
TYPES = (f"std::collections::HashMap<{REG}, {TY}, "
         "std::hash::BuildHasherDefault<fxhash::FxHasher>>")
INST = "celox_sir::SIRInstruction::<RegionedAbsoluteAddrBase<StateObjectId>>"
OPT = f"Option::<{INSTRUCTION}>"
PAIR = f"({REG}, {REG})"
END = (f"$dst = no_retag copy ((*_1).1: &{REG}); $d = copy (*$dst); $op = Ident; "
       f"$inst = {INST}::Unary(move $d, move $op, copy $src); "
       f"_0 = core::bool::<impl bool>::then_some::<{INSTRUCTION}>(move $flag, move $inst)" + CALL)
RESULT = r"identity\(\*(lhs|rhs)\)"


def from_source(function, one, path):
    code = function(path, SIMPLIFY)
    one(re.escape("letSIRInstruction::Binary(dst,lhs,op,rhs)=instructionelse{returnNone;};"), code)
    eq = one(
        r"letsame_type=\|a,b\|\{types\.get\(&a\)\.zip\(types\.get\(&b\)\)\.is_some_and\(\|\(a,b\)\|"
        r"a(==|!=)b\)\};letidentity=\|source\|\{same_type\(\*dst,source\)\.then_some\("
        r"SIRInstruction::Unary\(\*dst,UnaryOp::Ident,source\)\)\};", code)
    one(re.escape("lettwo_state=|source|known_two_state.is_none_or("
                  "|known|known.contains(&source));"), code)
    idem = one(r"iflhs==rhs\{matchop\{BinaryOp::And\|BinaryOp::Oriftwo_state\(\*lhs\)=>return" +
               RESULT + r",BinaryOp::Sub\|BinaryOp::Xoriftwo_state\(\*lhs\)&&self_cancels\("
               r"types,\*dst,\*lhs\)=>\{returnSome\(SIRInstruction::Imm\(\*dst,SIRValue::new\(0u8\)\)\);"
               r"\}_=>\{\}\}\}matchop\{BinaryOp::LogicAnd", code)
    neutral = []
    for op in ("BinaryOp::Add|BinaryOp::Or|BinaryOp::Xor", "BinaryOp::Mul"):
        mul = op == "BinaryOp::Mul"
        for arg, other in (("lhs", "rhs"), ("rhs", "lhs")):
            guard = (op + "ifis_" + ("one" if mul else "zero") + f"(*{arg})&&two_state(*{other})")
            if mul and arg == "lhs":
                guard += "&&types.get(lhs).is_some_and(|t|positive_one(t.is_signed(),t.width()))"
            body = RESULT + "," if mul and arg == "rhs" else r"\{" + RESULT + r"\}"
            neutral.append(one(re.escape(guard + "=>") + body, code))
    shift = one(r"BinaryOp::Shl\|BinaryOp::Shr\|BinaryOp::Sarifis_zero\(\*rhs\)=>"
                + RESULT + r",BinaryOp::And=>", code)
    ones = one(r"BinaryOp::And=>\{letall_ones=\|constant:RegisterId,value:RegisterId\|\{"
               r"letwidth=types.get\(dst\)\?\.width\(\);"
               r"\(two_state\(value\)&&same_type\(\*dst,constant\)&&same_type\(\*dst,value\)"
               r"&&exact\(constant\)\?\.payload(==|!=)width_mask\(width\)\)"
               r"\.then_some\(SIRInstruction::Unary\(\*dst,UnaryOp::Ident,value\)\)\};"
               r"all_ones\(\*lhs,\*rhs\).or_else\(\|\|all_ones\(\*rhs,\*lhs\)\)\}_=>None,\}\}$", code)
    return eq == "==", idem, neutral, shift, ones == "=="


def closure(i):
    return SIMPLIFY + f"::{{closure#{i}}}"


def comparison(op):
    return {"eq": True, "ne": False}[op]


def identity(text, ty):
    g = blocks(text, closure(3))
    lookup = (f"$map = no_retag copy ((*_1).0: &{TYPES}); $x = &$reg; "
              f"$opt = {GET}(copy $map, copy $x)" + CALL)
    a = match(g["bb0"], lookup, reg="_2")
    b = match(g[a["next"]], lookup, reg="_3")
    z = match(g[b["next"]], f"$z = Option::<&{TY}>::zip::<&{TY}>(move $a, move $b)" + CALL,
              a=a["opt"], b=b["opt"])
    pred = closure(3) + "::{closure#0}"
    test = match(g[z["next"]], f"_0 = Option::<(&{TY}, &{TY})>::is_some_and::<$pred>"
                 "(move $z, const ZeroSized: $pred)" + CALL, pred=closure_type(text, pred), z=z["z"])
    match(g[test["next"]], "return;")
    g = blocks(text, pred)
    op = match(g["bb0"], f"$x = copy (_2.0: &{TY}); $y = copy (_2.1: &{TY}); "
               f"$a = &$x; $b = &$y; _0 = <&{TY} as PartialEq>::%op(move $a, move $b)" + CALL)
    match(g[op["next"]], "return;")
    g = blocks(text, closure(4))
    check = match(g["bb0"], "$f = no_retag copy ((*_1).0: &$same); "
                  f"$dst = no_retag copy ((*_1).1: &{REG}); $d = copy (*$dst); $args = (move $d, copy _2); "
                  f"$flag = <$same as Fn<{PAIR}>>::call(copy $f, move $args)" + CALL, same=ty[3])
    ret = match(g[check["next"]], END, src="_2", flag=check["flag"])
    match(g[ret["next"]], "return;")
    return comparison(op["op"])


def states(text):
    g = blocks(text, closure(5))
    pred = closure(5) + "::{closure#0}"
    state = match(g["bb0"], "$p = no_retag copy ((*_1).0: &std::option::Option<&std::collections::HashSet<"
          f"{REG}, std::hash::BuildHasherDefault<fxhash::FxHasher>>>); $set = copy (*$p); "
          "$x = &_2; $f = $pred { source: move $x }; "
          f"_0 = Option::<&std::collections::HashSet<{REG}, BuildHasherDefault<FxHasher>>>::"
          "is_none_or::<$pred>(move $set, move $f)" + CALL, pred=closure_type(text, pred))
    match(g[state["next"]], "return;")
    g = blocks(text, pred)
    get = match(g["bb0"], f"$x = no_retag copy (_1.0: &{REG}); _0 = std::collections::HashSet::<"
                f"{REG}, BuildHasherDefault<FxHasher>>::contains::<{REG}>(copy _2, copy $x)" + CALL)
    match(g[get["next"]], "return;")
    g = blocks(text, closure(6))
    signed = match(g["bb0"], f"$sg = {TY}::is_signed(copy _2)" + CALL)
    width = match(g[signed["next"]], f"$w = {TY}::width(copy _2)" + CALL)
    ret = match(g[width["next"]], "_0 = positive_one(move $sg, move $w)" + CALL,
                sg=signed["sg"], w=width["w"])
    match(g[ret["next"]], "return;")


def unwrap(g, call, name, ty):
    br = match(g[call["next"]], f"$v = <Option<&{ty}> as Try>::branch(move $opt)" + CALL, opt=call[name])
    tag = match(g[br["next"]], "$d = discriminant($v); switchInt(move $d) -> "
                "[0: @yes, 1: @no, otherwise: @bad];", v=br["v"])
    match(g[tag["bad"]], "unreachable;")
    end = match(g[tag["no"]], f"_0 = <Option<{INSTRUCTION}> as FromResidual<Option<!>>>::"
                "from_residual(const Option::<!>::None)" + CALL)
    match(g[end["next"]], "return;")
    return g[tag["yes"]], br["v"]


def ones(text, ty):
    g = blocks(text, closure(8))
    call = match(g["bb0"], "$f = no_retag copy (_1.0: &$all); "
                 f"$rhs = no_retag copy (_1.1: &{REG}); $r = copy (*$rhs); "
                 f"$lhs = no_retag copy (_1.2: &{REG}); $l = copy (*$lhs); "
                 f"$args = (move $r, move $l); _0 = <$all as Fn<{PAIR}>>::call(copy $f, move $args)"
                 + CALL, all=ty[7])
    match(g[call["next"]], "return;")
    g = blocks(text, closure(7))
    dst = match(g["bb0"], f"$map = no_retag copy ((*_1).0: &{TYPES}); "
                f"$dst = no_retag copy ((*_1).1: &{REG}); $opt = {GET}(copy $map, copy $dst)" + CALL)
    code, opt = unwrap(g, dst, "opt", TY)
    width = match(code, f"$t = copy (($v as Continue).0: &{TY}); $w = {TY}::width(copy $t)" + CALL, v=opt)
    single = ("$f = no_retag copy ((*_1).%field: &$ty); $v = (copy $src,); "
              f"$flag = <$ty as Fn<({REG},)>>::call(copy $f, move $v)" + CALL)
    clear = match(g[width["next"]], single, field="2", ty=ty[5], src="_3")
    cond = match(g[clear["next"]], BRANCH, flag=clear["flag"])
    key = cond["yes"]
    for src in ("_2", "_3"):
        test = match(g[key], "$f = no_retag copy ((*_1).3: &$same); "
                     f"$dst = no_retag copy ((*_1).1: &{REG}); $d = copy (*$dst); "
                     f"$v = (move $d, copy $src); $flag = <$same as Fn<{PAIR}>>::call(copy $f, move $v)"
                     + CALL, same=ty[3], src=src)
        key = match(g[test["next"]], BRANCH, flag=test["flag"], no=cond["no"])["yes"]
    val = match(g[key], single, field="4", ty=ty[0], src="_2")
    code, opt = unwrap(g, val, "flag", "celox_sir::SIRValue")
    mask = match(code, "$k = copy (($v as Continue).0: &celox_sir::SIRValue); "
                 "$p = &((*$k).0: num_bigint::BigUint); $m = width_mask(copy $w)" + CALL,
                 v=opt, w=width["w"])
    fail = match(g[cond["no"]], "$result = const false; goto -> @done;")
    op = match(g[mask["next"]], "$q = &$m; $result = <num_bigint::BigUint as PartialEq>::"
               "%op(move $p, move $q)" + EDGE, m=mask["m"], p=mask["p"], result=fail["result"])
    match(g[op["next"]], "drop($m)" + CALL, m=mask["m"], next=fail["done"])
    ret = match(g[fail["done"]], END, flag=fail["result"], src="_3")
    match(g[ret["next"]], "return;")
    return comparison(op["op"])

def from_mir(text):
    ty = [closure_type(text, closure(i)) for i in range(9)]
    exact = exact_guard(text)
    for i, kind in enumerate(("zero", "one"), 1):
        constant_guard(text, i, kind, exact)
    states(text)
    fits = identity(text, ty)
    all_ones = ones(text, ty)
    check_inputs(text, SIMPLIFY, instruction="_1", analysis="_2", types="_3",
                 known_two_state="_4")
    g = blocks(text, SIMPLIFY)
    entry = match(g["bb0"], "$tag = discriminant((*_1)); switchInt(move $tag) -> "
                  "[1: @binary, otherwise: @no];")
    none = "_0 = " + OPT + "::None; goto -> @end;"
    end = match(g[entry["no"]], none)["end"]
    match(g[end], "return;")
    fields = ("dst", "lhs", "op", "rhs")
    captures = "".join(f"${name} = &(((*_1) as Binary).{i}: {t}); " for i, (name, t) in
                       enumerate(zip(fields, [REG, REG, "celox_design::BinaryOp", REG])))
    v = match(g[entry["binary"]], captures +
              "$exact = $t0 { analysis: copy _2 }; "
              "$p = &$exact; $zero = $t1 { exact: move $p }; $q = &$exact; $one = $t2 { exact: move $q }; "
              "$same = $t3 { types: copy _3 }; $a = &$same; $id = $t4 { same_type: move $a, dst: copy $dst }; "
              "$b = &_4; $clear = $t5 { known_two_state: move $b }; "
              f"$x = &$lhs; $y = &$rhs; $flag = <&{REG} as PartialEq>::eq(move $x, move $y)"
              + CALL, **{f"t{i}": t for i, t in enumerate(ty)})
    check_inputs(text, SIMPLIFY, **{x: v[x] for x in fields})
    eq = match(g[v["next"]], BRANCH, flag=v["flag"])
    switch = "$d = discriminant((*$op)); switchInt(move $d) -> ["
    first = match(g[eq["yes"]], switch + "1: @sub, 7: @band, 8: @bor, 9: @xor, otherwise: @other];",
                  op=v["op"], other=eq["no"])
    rest = match(g[eq["no"]], switch + "0: @add, 2: @mul, 7: @band, 8: @bor, 9: @xor, "
                 "10: @shl, 11: @shr, 12: @sar, 25: @and, 26: @or, otherwise: @other];", op=v["op"])
    match(g[rest["other"]], none, end=end)

    invoke = ("$p = &$guard; $x = copy (*$src); $arg = (move $x,); "
              f"$out = <$t as Fn<({REG},)>>::call(move $p, move $arg)" + CALL)

    def test(key, side, guard):
        i = {"zero": 1, "one": 2, "clear": 5}[guard]
        call = match(g[key], invoke, guard=v[guard], src=v[side], t=ty[i])
        return match(g[call["next"]], BRANCH, flag=call["out"])

    def destination(key):
        call = match(g[key], invoke, guard=v["id"], t=ty[4], out="_0", next=end)
        return unique((s for s in ("lhs", "rhs") if v[s] == call["src"]), "identity source")

    for op in ("sub", "xor", "bor", "band"):
        check = test(first[op], "lhs", "clear")
        if check["no"] != eq["no"]:
            raise ValueError("unexpected fallback for a masked operand")
        if op in ("bor", "band"):
            continue
        cancel = match(g[check["yes"]], "$d = copy (*$dst); $x = copy (*$lhs); "
                       "$ok = self_cancels(copy _3, move $d, move $x)" + CALL, dst=v["dst"], lhs=v["lhs"])
        yes = match(g[cancel["next"]], BRANCH, flag=cancel["ok"], no=eq["no"])["yes"]
        zero = match(g[yes], "$d = copy (*$dst); $z = celox_sir::SIRValue::new::<u8>(const 0_u8)"
                     + CALL, dst=v["dst"])
        match(g[zero["next"]], f"$i = {INST}::Imm(move $d, move $z); _0 = {OPT}::Some(move $i); "
              "goto -> @end;", d=zero["d"], z=zero["z"], end=end)

    def agree(values):
        return unique(set(values), "consistent result across shared opcode arm")

    idem = agree(destination(test(first[k], "lhs", "clear")["yes"]) for k in ("band", "bor"))

    def neutral(op):
        result = []
        key = rest[op]
        for arg, other in (("lhs", "rhs"), ("rhs", "lhs")):
            guard = test(key, arg, "one" if op == "mul" else "zero")
            clear = test(guard["yes"], other, "clear")
            key = guard["no"]
            if clear["no"] != key:
                raise ValueError("unexpected fallback for the other operand")
            selected = clear["yes"]
            if op == "mul" and arg == "lhs":
                get = match(g[selected], f"$val = {GET}(copy _3, copy $lhs)" + CALL, lhs=v["lhs"])
                ok = match(g[get["next"]], f"$flag = Option::<&{TY}>::is_some_and::<$t>"
                           "(move $val, const ZeroSized: $t)" + CALL, t=ty[6], val=get["val"])
                selected = match(g[ok["next"]], BRANCH, flag=ok["flag"], no=key)["yes"]
            result.append(destination(selected))
        match(g[key], none, end=end)
        return tuple(result)

    add = agree(neutral(k) for k in ("add", "bor", "xor"))

    def shifted(op):
        zero = test(rest[op], "rhs", "zero")
        match(g[zero["no"]], none, end=end)
        return destination(zero["yes"])

    shift = agree(shifted(k) for k in ("shl", "shr", "sar"))
    first = match(g[rest["band"]], "$a = &$clear; $b = &$same; $c = &$exact; "
                  "$f = $all { types: copy _3, dst: copy $dst, two_state: move $a, "
                  "same_type: move $b, exact: move $c }; $p = &$f; "
                  "$l = copy (*$lhs); $r = copy (*$rhs); $args = (move $l, move $r); "
                  f"$out = <$all as Fn<{PAIR}>>::call(move $p, move $args)" + CALL,
                  all=ty[7], **{k: v[k] for k in ("clear", "same", "exact", "dst", "lhs", "rhs")})
    match(g[first["next"]], "$p = &$f; $alt = $swap { all_ones: move $p, rhs: copy $rhs, "
          f"lhs: copy $lhs }}; _0 = {OPT}::or_else::<$swap>(move $out, move $alt)" + CALL,
          f=first["f"], out=first["out"], swap=ty[8], lhs=v["lhs"], rhs=v["rhs"], next=end)
    return fits, idem, [*add, *neutral("mul")], shift, all_ones
def emit(rules):
    eq, idem, neutral, shift, ones = rules

    def source(arg):
        return "true" if arg == "rhs" else "false"

    a, b, c, d = map(source, neutral)
    return f"""
namespace Optimizer.Projected

structure Algebraic where
  fits : Bool
  clear : Bool
  zero : Bool
  one : Bool
  exact : Bool
  ones : Bool

def algebraicId (l r : Algebraic) (right : Bool) : Option Bool :=
  if {"" if eq else "!"}(if right then r else l).fits then some right else none

def selfId (l r : Algebraic) (same : Bool) :=
  if same && l.clear then algebraicId l r {source(idem)} else none

def neutralId (l r : Algebraic) (mul positive : Bool) :=
  if mul then
    if l.one && r.clear && positive then algebraicId l r {c}
    else if r.one && l.clear then algebraicId l r {d} else none
  else
    if l.zero && r.clear then algebraicId l r {a}
    else if r.zero && l.clear then algebraicId l r {b} else none

def unshift (l r : Algebraic) :=
  if r.zero then algebraicId l r {source(shift)} else none

def keepAnd (k x : Algebraic) :=
  x.clear && k.fits && x.fits && k.exact && {"" if ones else "!"}k.ones

def andId (l r : Algebraic) : Option Bool :=
  if keepAnd l r then some true else if keepAnd r l then some false else none

theorem algebraic_id (l r : Algebraic) (side : Bool) :
    algebraicId l r side = if (if side then r else l).fits then some side else none := by rfl

theorem self_id (l r : Algebraic) (same : Bool) :
    selfId l r same = if same && l.clear then algebraicId l r false else none := by rfl

theorem neutral_id (l r : Algebraic) (mul positive : Bool) :
    neutralId l r mul positive =
    if (if mul then l.one && r.clear && positive else l.zero && r.clear) then algebraicId l r true
    else if (if mul then r.one else r.zero) && l.clear then algebraicId l r false else none := by
  cases mul <;> rfl

theorem unshift_id (l r : Algebraic) :
    unshift l r = if r.zero then algebraicId l r false else none := by rfl

theorem keep_and (k x : Algebraic) :
    keepAnd k x = (x.clear && k.fits && x.fits && k.exact && k.ones) := by rfl

#print axioms algebraic_id
#print axioms self_id
#print axioms neutral_id
#print axioms unshift_id
#print axioms keep_and
end Optimizer.Projected
"""
