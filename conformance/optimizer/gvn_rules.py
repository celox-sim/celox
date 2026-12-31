"""Read BinaryOp eligibility and the pure expression keys in SIR GVN."""

import re

from algebraic_rules import TY
from arithmetic_rules import LEAN, OPS
from dce_rules import BRANCH, CALL, EDGE
from logic_rules import INSTRUCTION
from sccp_rules import GET, REG
from typed_rules import blocks, check_inputs, headers, match, unique

OPS_IN_ORDER = (
    "Add Sub Mul DivU DivS RemU RemS And Or Xor Shl Shr Sar Eq Ne EqCase NeCase LtU LtS "
    "LeU LeS GtU GtS GeU GeS LogicAnd LogicOr EqWildcard NeWildcard Float"
).split()
PROVED = "Add Mul And Or Xor Eq Ne EqCase NeCase LogicAnd LogicOr".split()
ORDER = "order_independent"
KEY = "pure_expression_key"


def from_source(function, one, gvn, design):
    code = "".join(re.sub("//[^\n]*", "", design.read_text()).split())
    one(re.escape("pubenumBinaryOp{" + ",".join(OPS_IN_ORDER) +
                  "{op:FloatBinaryOp,precision:FloatPrecision,},}"), code)
    table = one(r"implBinaryOp\{pubfnis_commutative\(&self\)->bool\{matches!\(self,([\w:|]+)\)\}\}", code)
    ops = [one(r"^BinaryOp::(\w+)$", op) for op in table.split("|")]
    guards = one(
        r"^fnorder_independent\(dst:&RegisterType,lhs:&RegisterType,rhs:&RegisterType\)->bool\{"
        r"\(!lhs\.is_signed\(\)\|\|dst\.width\(\)(<=|>=)lhs\.width\(\)\)&&"
        r"\(!rhs\.is_signed\(\)\|\|dst\.width\(\)(<=|>=)rhs\.width\(\)\)\}$", function(gvn, ORDER))
    binary, mux = one(
        r"^fnpure_expression_key\(inst:&SIRInstruction<RegionedAbsoluteAddr>,"
        r"register_types:&HashMap<RegisterId,RegisterType>,\)->Option<PureExprKey>\{"
        r"if!inst\.is_pure\(\)\{returnNone;\}matchinst\{"
        r"SIRInstruction::Imm\(_,value\)=>Some\(PureExprKey::Imm\{payload:value\.payload\.to_u64_digits\(\),"
        r"mask:value\.mask\.to_u64_digits\(\),\}\),"
        r"SIRInstruction::Binary\(dst,lhs,op,rhs\)=>\{let\(lhs,rhs\)=ifop\.is_commutative\(\)&&lhs>rhs&&"
        r"matches!\(\(register_types\.get\(dst\),register_types\.get\(lhs\),register_types\.get\(rhs\)\),"
        r"\(Some\(d\),Some\(l\),Some\(r\)\)iforder_independent\(d,l,r\)\)"
        r"\{\(\*rhs,\*lhs\)\}else\{\(\*lhs,\*rhs\)\};Some\(PureExprKey::Binary\(\*op,lhs,(lhs|rhs)\)\)\}"
        r"SIRInstruction::Unary\(_,op,src\)=>Some\(PureExprKey::Unary\(\*op,\*src\)\),"
        r"SIRInstruction::Concat\(_,args\)=>Some\(PureExprKey::Concat\(args\.clone\(\)\)\),"
        r"SIRInstruction::Slice\(_,src,offset,width\)=>\{Some\(PureExprKey::Slice\(\*src,\*offset,\*width\)\)\}"
        r"SIRInstruction::Mux\(_,cond,then_value,else_value\)=>\{"
        r"Some\(PureExprKey::Mux\(\*cond,\*then_value,\*(then_value|else_value)\)\)\}_=>None,\}\}$",
        function(gvn, KEY))
    return ops, guards, binary == "rhs", mux == "else_value"


def commutative(text):
    return unique((name[3:-1] for name in headers(text) if name.endswith("::is_commutative(")),
                  "BinaryOp::is_commutative")


def op_table(text):
    g = blocks(text, commutative(text))
    prefix, table = g["bb0"].split(" -> [")
    match(prefix, "$d = discriminant((*_1)); switchInt(move $d)")
    arms = table.removesuffix("];").split(", ")
    no = match(arms.pop(), "otherwise: @no")
    end = match(g[no["no"]], "_0 = const false; goto -> @end;")
    match(g[end["end"]], "return;")
    result = []
    for arm in arms:
        yes = match(arm, "%n: @yes")
        match(g[yes["yes"]], "_0 = const true; goto -> @end;", end=end["end"])
        result.append(OPS_IN_ORDER[int(yes["n"])])
    return result


def order(text):
    g = blocks(text, ORDER)
    check_inputs(text, ORDER, dst="_1", lhs="_2", rhs="_3")

    def arg(key, src):
        sg = match(g[key], f"$flag = {TY}::is_signed(copy $src)" + CALL, src=src)
        test = match(g[sg["next"]], BRANCH, flag=sg["flag"])
        d = match(g[test["yes"]], f"$d = {TY}::width(copy _1)" + CALL)
        s = match(g[d["next"]], f"$s = {TY}::width(copy $src)" + CALL, src=src)
        return test["no"], g[s["next"]], {"d": d["d"], "s": s["s"]}

    right, code, args = arg("bb0", "_2")
    l = match(code, "$flag = %op(move $d, move $s); " + BRANCH, yes=right, **args)
    done = match(g[l["no"]], "_0 = const false; goto -> @end;")
    success, code, args = arg(right, "_3")
    match(g[success], "_0 = const true; goto -> @end;", end=done["end"])
    r = match(code, "_0 = %op(move $d, move $s); goto -> @end;", end=done["end"], **args)
    match(g[done["end"]], "return;")
    return OPS[l["op"]], OPS[r["op"]]


def read_operands(op, types, start=1):
    return "".join(f"$p{i} = &(((*_1) as {op}).{i}: {t}); " for i, t in enumerate(types, start))


SOME = "_0 = Option::<PureExprKey>::Some(move $key); goto -> @end;"


def other_keys(g, switch, end):
    imm = match(g[switch["imm"]], read_operands("Imm", ["celox_sir::SIRValue"]) +
                "$p = &((*$p1).0: num_bigint::BigUint); $a = num_bigint::BigUint::to_u64_digits(move $p)" + CALL)
    mask = match(g[imm["next"]], "$p = &((*$p1).1: num_bigint::BigUint); "
                 "$b = num_bigint::BigUint::to_u64_digits(move $p)" + EDGE, p1=imm["p1"])
    match(g[mask["next"]], "$key = PureExprKey::Imm { payload: move $a, mask: move $b }; " + SOME,
          a=imm["a"], b=mask["b"], end=end)
    concat = match(g[switch["concat"]], read_operands("Concat", [f"std::vec::Vec<{REG}>"]) +
                   f"$v = <Vec<{REG}> as Clone>::clone(copy $p1)" + CALL)
    match(g[concat["next"]], "$key = PureExprKey::Concat(move $v); " + SOME, v=concat["v"], end=end)
    for op, types in (("Unary", ["celox_design::UnaryOp", REG]), ("Slice", [REG, "usize", "usize"]),
                      ("Mux", [REG, REG, REG])):
        ns = range(1, len(types)+1)
        reads = read_operands(op, types) + "".join(f"$v{i} = copy (*$p{i}); " for i in ns)
        args = ", ".join("move $last" if op == "Mux" and i == 3 else f"move $v{i}" for i in ns)
        v = match(g[switch[op.lower()]], reads + f"$key = PureExprKey::{op}({args}); " + SOME, end=end)
        if op == "Mux":
            return unique((v["last"] == v["v3"] for k in ("v2", "v3") if v[k] == v["last"]), "mux input")

def binary_key(g, key, end):
    decl = read_operands("Binary", [REG, REG, "celox_design::BinaryOp", REG], 0)
    v = match(g[key], decl + "$flag = celox_design::BinaryOp::is_commutative(copy $p2)" + CALL)
    comm = match(g[v["next"]], BRANCH, flag=v["flag"])
    order = match(g[comm["yes"]], "$l = &$p1; $b = copy $p3; $r = &$b; "
                  f"$flag = <&{REG} as PartialOrd>::gt(move $l, move $r)" + CALL,
                  p1=v["p1"], p3=v["p3"])
    key = match(g[order["next"]], BRANCH, flag=order["flag"], no=comm["no"])["yes"]
    lookups = {}
    for i, p in enumerate(["p0", "p1", "p3"]):
        get = match(g[key], "$out = " + GET + "(copy _2, copy $r)" + CALL, r=v[p])
        lookups[f"v{i}"] = get["out"]
        key = get["next"]
    tag = "$d = discriminant(($t.%i: std::option::Option<&" + TY + ">)); switchInt(move $d) -> " + \
          "[1: @some, 0: @no, otherwise: @bad];"
    first = match(g[key], "$t = (move $v0, move $v1, move $v2); " + tag, i="0", **lookups)
    key = first["some"]
    for i in ("1", "2"):
        key = match(g[key], tag, i=i, t=first["t"], no=first["no"], bad=first["bad"])["some"]
    arg = f"((($t.%i: std::option::Option<&{TY}>) as Some).0: &{TY})"
    take = "".join(f"$ptr{i} = &" + arg.replace("%i", str(i)) + "; " for i in range(3))
    unpack = "".join(f"$v{i} = no_retag copy (*$ptr{i}); " for i in range(3))
    call = match(g[key], take + unpack + "$flag = order_independent(copy $v0, copy $v1, copy $v2)" + CALL,
                 t=first["t"])
    success = match(g[call["next"]], BRANCH, flag=call["flag"], no=first["no"])["yes"]
    fail = match(g[first["no"]], "$flag = const false; goto -> @join;")
    args = "".join(f"$v{i} = copy " + arg.replace("%i", str(i)) + "; " for i in range(3))
    match(g[success], args + "$flag = const true; goto -> @join;", t=first["t"], **fail)
    swap = match(g[fail["join"]], BRANCH, flag=fail["flag"], no=comm["no"])["yes"]
    pair = "$l = copy (*$x); $r = copy (*$y); $t = (move $l, move $r); goto -> @done;"
    ok = match(g[swap], pair, x=v["p3"], y=v["p1"])
    match(g[comm["no"]], pair, x=v["p1"], y=v["p3"], t=ok["t"], done=ok["done"])
    put = match(g[ok["done"]], f"$x = copy ($t.0: {REG}); $y = copy ($t.1: {REG}); "
                "$op = copy (*$p2); $key = PureExprKey::Binary(move $op, copy $x, copy $last); " + SOME,
                t=ok["t"], p2=v["p2"], end=end)
    return unique((k == "y" for k in ("x", "y") if put[k] == put["last"]), "binary source")


def from_mir(mir):
    text = mir["celox-sir-opt"]
    g = blocks(text, KEY)
    check_inputs(text, KEY, inst="_1", register_types="_2")
    pure = match(g["bb0"], "$flag = effects::<impl " + INSTRUCTION + ">::is_pure(copy _1)" + CALL)
    test = match(g[pure["next"]], BRANCH, flag=pure["flag"])
    none = "_0 = Option::<PureExprKey>::None; goto -> @end;"
    end = match(g[test["no"]], none)["end"]
    switch = match(g[test["yes"]], "$d = discriminant((*_1)); switchInt(move $d) -> "
                   "[0: @imm, 1: @binary, 2: @unary, 6: @concat, 7: @slice, 8: @mux, otherwise: @no];")
    match(g[switch["no"]], none, end=end)
    match(g[end], "return;")
    return (op_table(mir["celox-design"]), order(text), binary_key(g, switch["binary"], end),
            other_keys(g, switch, end))

def emit(rules):
    ops, (l, r), binary, mux = rules

    def choices(variants):
        return " | ".join("." + op for op in variants)

    return f"""
namespace Optimizer.Projected

inductive Opcode where
  | {" | ".join(OPS_IN_ORDER)}
  deriving DecidableEq

def commutative : Opcode → Bool
  | {choices(ops)} => true
  | _ => false

def orderIndependent (dst u v : Nat) (sg t : Bool) :=
  (!sg || decide (dst {LEAN[l]} u)) && (!t || decide (dst {LEAN[r]} v))

def gvnBinary (op : Opcode) (a b dst u v : Nat) (sg t : Bool) :=
  let p := if commutative op && a > b && orderIndependent dst u v sg t
    then (b,a) else (a,b)
  (op, p.1, {"p.2" if binary else "p.1"})

def gvnMux (c x _y : Nat) := (c, x, {"_y" if mux else "x"})

theorem commutative_table (op : Opcode) :
    commutative op = (match op with
      | {choices(PROVED)} => true
      | _ => false) := by cases op <;> rfl

theorem order_independent (dst u v : Nat) (sg t : Bool) :
    orderIndependent dst u v sg t =
      ((!sg || decide (dst ≤ u)) && (!t || decide (dst ≤ v))) := by
  rfl

theorem gvn_binary (op : Opcode) (a b dst u v : Nat) (sg t : Bool) :
    gvnBinary op a b dst u v sg t =
    if commutative op && a > b && orderIndependent dst u v sg t
    then (op,b,a) else (op,a,b) := by
  unfold gvnBinary
  split <;> rfl

theorem gvn_mux (c x y : Nat) : gvnMux c x y = (c,x,y) := by rfl

#print axioms commutative_table
#print axioms order_independent
#print axioms gvn_binary
#print axioms gvn_mux
end Optimizer.Projected
"""
