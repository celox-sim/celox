"""SCCP short circuits before the ordinary two-constant transfer."""

import re

from dce_rules import BRANCH, CALL
from sccp_rules import EVAL, FACT, PATH, REG, ZERO
from typed_rules import blocks, check_inputs, closure_type, find, match, unique


def from_source(function, one, path):
    code = function(path, EVAL)
    same, eq, ne = one(
        r"SIRInstruction::Binary\(dst,lhs,op,rhs\)=>\{letreg_two_state=\|reg:RegisterId\|"
        r"known_two_state\.is_none_or\(\|k\|k\.contains\(&reg\)\);ifreg_two_state\(\*lhs\)&&lhs(==|!=)rhs\{"
        r"matchop\{BinaryOp::Eq=>returnLatticeValue::Constant\(SIRValue::new\(([01])u8\)\),"
        r"BinaryOp::Ne=>returnLatticeValue::Constant\(SIRValue::new\(([01])u8\)\),"
        r"BinaryOp::Sub\|BinaryOp::Xorifself_cancels\(types,\*dst,\*lhs\)=>"
        r"\{returnLatticeValue::Constant\(SIRValue::new\(0u8\)\);\}_=>\{\}\}\}", code)
    zero = one(
        r"letleft=values\.get\(lhs\);letright=values\.get\(rhs\);"
        r"letzero=\|operand\|exact_truth\(operand\)==Some\((true|false)\);"
        r"letunmasked=\|reg:RegisterId,operand:Option<&LatticeValue>\|\{reg_two_state\(reg\)"
        r"\|\|matches!\(operand,Some\(LatticeValue::Constant\(v\)\)ifv\.mask\.is_zero\(\)\)\};"
        r"matchop\{BinaryOp::Float\{\.\.\}\|BinaryOp::DivU\|BinaryOp::DivS\|BinaryOp::RemU"
        r"\|BinaryOp::RemS\|BinaryOp::Sar=>\{returnLatticeValue::Overdefined;\}", code)
    one(re.escape("BinaryOp::LogicAnd|BinaryOp::Andifzero(left)||zero(right)=>{"
                  "returnLatticeValue::Constant(SIRValue::new(0u8));}"), code)
    left, right, other = one(
        r"BinaryOp::LogicOrifexact_truth\(left\)==Some\((true|false)\)"
        r"\|\|exact_truth\(right\)==Some\((true|false)\)=>"
        r"\{returnLatticeValue::Constant\(SIRValue::new\(1u8\)\);\}"
        r"BinaryOp::Mulif\(zero\(left\)&&unmasked\((\*rhs,right|\*lhs,left)\)\)"
        r"\|\|\(zero\(right\)&&unmasked\(\*lhs,left\)\)=>\{returnLatticeValue::Constant\("
        r"SIRValue::new\(0u8\)\);\}_=>\{\}\}let\(Some\(left\),Some\(right\)\)=\(left,right\)else"
        r"\{returnLatticeValue::Unknown;\};let\(LatticeValue::Constant\(l\),LatticeValue::Constant\(r\)\)"
        r"=\(left,right\)else\{returnLatticeValue::Overdefined;\};", code)
    return same == "==", eq, ne, zero, left, right, other == "*rhs,right"


def closure(n):
    return EVAL + f"::{{closure#{n}}}"


def literal(text, g, key, operand, dest, name):
    read = match(g[key], "$truth = exact_truth(copy $x)" + CALL, x=operand)
    test = match(g[read["next"]], "$p = &$truth; $q = const " + PATH + "::" + name +
                 "::promoted[%k]; $d = <Option<bool> as PartialEq>::eq(move $p, move $q)" + CALL,
                 truth=read["truth"], **({"d": dest} if dest else {}))
    code = blocks(text, name + "::promoted[" + test["k"] + "]", const=True)
    bit = match(code["bb0"], "$v = Option::<bool>::Some(const %bit); _0 = &$v; return;")
    return bit["bit"], test


def closures(text, c):
    pred = closure(2) + "::{closure#0}"
    g = blocks(text, pred)
    read = match(g["bb0"], f"$p = no_retag copy (_1.0: &{REG}); _0 = std::collections::HashSet::<"
                 f"{REG}, BuildHasherDefault<FxHasher>>::contains::<{REG}>(copy _2, copy $p)" + CALL)
    match(g[read["next"]], "return;")
    g = blocks(text, closure(2))
    read = match(g["bb0"], "$p = no_retag copy ((*_1).0: &std::option::Option<&std::collections::HashSet<"
                 f"{REG}, std::hash::BuildHasherDefault<fxhash::FxHasher>>>); $v = copy (*$p); "
                 "$r = &_2; $f = $pred { reg: move $r }; _0 = Option::<&std::collections::HashSet<"
                 f"{REG}, BuildHasherDefault<FxHasher>>>::is_none_or::<$pred>(move $v, move $f)" + CALL,
                 pred=closure_type(text, pred))
    match(g[read["next"]], "return;")
    g = blocks(text, closure(4))
    call = match(g["bb0"], "$f = no_retag copy ((*_1).0: &$pred); $arg = (copy _2,); "
                 f"$flag = <$pred as Fn<({REG},)>>::call(copy $f, move $arg)" + CALL, pred=c[2])
    clear = match(g[call["next"]], BRANCH, flag=call["flag"])
    end = match(g[clear["yes"]], "_0 = const true; goto -> @end;")["end"]
    opt = match(g[clear["no"]], "$d = discriminant(_3); switchInt(move $d) -> "
                "[1: @some, 0: @no, otherwise: @bad];")
    match(g[opt["no"]], "_0 = const false; goto -> @end;", end=end)
    unpack = f"$v = no_retag copy ((_3 as Some).0: &{FACT}); "
    const = match(g[opt["some"]], unpack + "$d = discriminant((*$v)); switchInt(move $d) -> "
                  "[1: @yes, otherwise: @no];", no=opt["no"])
    mask = match(g[const["yes"]], unpack + "$k = &(((*$v) as Constant).0: celox_sir::SIRValue); "
                 f"$p = &$k; $q = no_retag copy (*$p); $m = &((*$q).1: num_bigint::BigUint); "
                 f"$flag = {ZERO}(move $m)" + CALL)
    yes = match(g[mask["next"]], BRANCH, flag=mask["flag"], no=opt["no"])
    match(g[yes["yes"]], "_0 = const true; goto -> @end;", end=end)
    match(g[end], "return;")
    g = blocks(text, closure(3))
    bit, test = literal(text, g, "bb0", "_2", "_0", closure(3))
    match(g[test["next"]], "return;")
    return bit

def from_mir(text):
    g = blocks(text, EVAL)
    c = {i: closure_type(text, closure(i)) for i in range(2, 5)}
    zero = closures(text, c)
    fields = ("dst", "lhs", "op", "rhs")
    captures = "".join(f"${n} = &(((*_1) as Binary).{i}: {t}); " for i, (n, t) in
                       enumerate(zip(fields, [REG, REG, "celox_design::BinaryOp", REG])))
    v = match(find(g, " as Binary).0:"), captures +
              "$p = &_4; $reg = $c2 { known_two_state: move $p }; $f = &$reg; $x = copy (*$lhs); "
              f"$arg = (move $x,); $flag = <$c2 as Fn<({REG},)>>::call(move $f, move $arg)" + CALL, c2=c[2])
    check_inputs(text, EVAL, **{k: v[k] for k in fields})
    clear = match(g[v["next"]], BRANCH, flag=v["flag"])
    compare = match(g[clear["yes"]], f"$x = &$lhs; $y = &$rhs; $flag = <&{REG} as PartialEq>::"
                    "%op(move $x, move $y)" + CALL, lhs=v["lhs"], rhs=v["rhs"])
    same = match(g[compare["next"]], BRANCH, flag=compare["flag"], no=clear["no"])
    switch = "$d = discriminant((*$op)); switchInt(move $d) -> ["
    first = match(g[same["yes"]], switch + "1: @sub, 9: @xor, 13: @eq, 14: @ne, otherwise: @no];",
                  op=v["op"], no=clear["no"])
    end = unique((k for k, code in g.items() if code == "return;"), "SCCP return")

    def result(key, expected=None):
        val = match(g[key], "$v = celox_sir::SIRValue::new::<u8>(const %bit)" + CALL)
        match(g[val["next"]], "_0 = LatticeValue::Constant(move $v); goto -> @end;", v=val["v"], end=end)
        bit = val["bit"].removesuffix("_u8")
        if expected is not None and bit != expected:
            raise ValueError("unexpected short circuit result")
        return bit

    for op in ("sub", "xor"):
        cancel = match(g[first[op]], "$d = copy (*$dst); $x = copy (*$lhs); "
                       "$flag = self_cancels(copy _3, move $d, move $x)" + CALL, dst=v["dst"], lhs=v["lhs"])
        ok = match(g[cancel["next"]], BRANCH, flag=cancel["flag"], no=clear["no"])
        result(ok["yes"], "0")
    read = "$val = LatticeValues::get(copy _2, copy $reg)" + CALL
    l = match(g[clear["no"]], read, reg=v["lhs"])
    r = match(g[l["next"]], read, reg=v["rhs"])
    arms = match(g[r["next"]], "$zero = $c3; $p = &$reg; $guard = $c4 { reg_two_state: move $p }; "
                 + switch + "2: @mul, 3: @over, 4: @over, 5: @over, 6: @over, 7: @band, 12: @over, "
                 "25: @land, 26: @lor, 29: @over, otherwise: @other];",
                 c3=c[3], c4=c[4], reg=v["reg"], op=v["op"])
    match(g[arms["over"]], "_0 = LatticeValue::Overdefined; goto -> @end;", end=end)

    def is_zero(key, fact):
        z = match(g[key], "$f = &$zero; $a = (copy $val,); "
                  "$flag = <$c3 as Fn<(Option<&LatticeValue>,)>>::call(move $f, move $a)" + CALL,
                  zero=arms["zero"], val=fact["val"], c3=c[3])
        return match(g[z["next"]], BRANCH, flag=z["flag"])

    for op in ("land", "band"):
        a = is_zero(arms[op], l)
        b = is_zero(a["no"], r)
        if a["yes"] != b["yes"] or b["no"] != arms["other"]:
            raise ValueError("unsupported And short circuit")
        result(a["yes"], "0")

    left, test = literal(text, g, arms["lor"], l["val"], None, EVAL)
    a = match(g[test["next"]], BRANCH, flag=test["d"])
    right, test = literal(text, g, a["no"], r["val"], None, EVAL)
    match(g[test["next"]], BRANCH, flag=test["d"], no=arms["other"], yes=a["yes"])
    result(a["yes"], "1")

    def unmasked(test):
        z = match(g[test["yes"]], "$f = &$guard; $x = copy (*$reg); $a = (move $x, copy $val); "
                  f"$flag = <$c4 as Fn<({REG}, Option<&LatticeValue>)>>::call(move $f, move $a)" + CALL,
                  guard=arms["guard"], c4=c[4])
        hit = match(g[z["next"]], BRANCH, flag=z["flag"], no=test["no"])
        result(hit["yes"], "0")
        return unique((side for side, arg in (("lhs", l), ("rhs", r))
                       if z["reg"] == v[side] and z["val"] == arg["val"]), "unmasked register")

    a = is_zero(arms["mul"], l)
    b = is_zero(a["no"], r)
    if b["no"] != arms["other"] or unmasked(b) != "lhs":
        raise ValueError("unsupported Mul short circuit")
    pair = match(g[arms["other"]], "$t = (copy $l, copy $r); $d = discriminant(($t.0: std::option::Option<&" + FACT +
                 ">)); switchInt(move $d) -> [1: @ok, 0: @miss, otherwise: @bad];", l=l["val"], r=r["val"])
    match(g[pair["ok"]], "$d = discriminant(($t.1: std::option::Option<&" + FACT + ">)); switchInt(move $d) -> "
          "[1: @ok, 0: @miss, otherwise: @bad];", t=pair["t"], miss=pair["miss"], bad=pair["bad"])
    match(g[pair["miss"]], "_0 = LatticeValue::Unknown; goto -> @end;", end=end)
    return ({"eq": True, "ne": False}[compare["op"]], result(first["eq"]), result(first["ne"]),
            zero, left, right, unmasked(a) == "rhs")

def emit(rules):
    same, eq, ne, zero, left, right, other = rules
    return f"""
namespace Optimizer.Projected

def knownSelf (clear same : Bool) := clear && {"" if same else "!"}same
def selfCmp (neg : Bool) : Sir.Word 1 := if neg then ⟨{ne},0⟩ else ⟨{eq},0⟩
def controls (isOr : Bool) (l r : Option Bool) : Bool :=
  if isOr then l == some {left} || r == some {right}
  else l == some {zero} || r == some {zero}

def zeroProduct (l _r : Algebraic) (lz rz : Bool) :=
  (lz && ({"_r.clear || _r.exact" if other else "l.clear || l.exact"})) ||
  (rz && (l.clear || l.exact))

theorem known_self (clear same : Bool) : knownSelf clear same = (clear && same) := by rfl
theorem self_cmp (neg : Bool) :
    selfCmp neg = if neg then ⟨0,0⟩ else ⟨1,0⟩ := by rfl
theorem controls_iff (isOr : Bool) (l r : Option Bool) :
    controls isOr l r = (l == some isOr || r == some isOr) := by cases isOr <;> rfl
theorem zero_product (l r : Algebraic) (lz rz : Bool) :
    zeroProduct l r lz rz =
      ((lz && (r.clear || r.exact)) || (rz && (l.clear || l.exact))) := by rfl

#print axioms known_self
#print axioms self_cmp
#print axioms controls_iff
#print axioms zero_product
end Optimizer.Projected
"""
