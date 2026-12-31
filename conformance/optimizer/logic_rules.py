"""Short-circuit decisions in SIR and native lowering of four-state logical AND."""

import re

from dce_rules import BRANCH, CALL, EDGE
from typed_rules import blocks, check_inputs, closure_type, find, match, unique

SIMPLIFY = "algebraic_replacement"
ZERO = "num_traits::Zero"
REGISTER = "celox_sir::RegisterId"
INSTRUCTION = "celox_sir::SIRInstruction<RegionedAbsoluteAddrBase<StateObjectId>>"
# BinaryOp discriminants in the pinned compiler. A change in the enum that
# moves one of these arms must also agree with the named source pattern.
AND, OR = 25, 26


def and_arm(one, path):
    code = one(r"(?ms)^\s+BinaryOp::LogicAnd\s*=>\s*\{(.*?)^\s*\}\s*BinaryOp::LogicOr\s*=>",
               path.read_text())
    return re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", code))


def native_source(function, one, path):
    bounds = function(path, "truth_bounds")
    alloc = "=ctx.alloc_vreg(SpillDesc::transient());block.push(MInst::"
    prefix = ("ifctx.vreg_const_value(mask)==Some(0){lettruth=lower_bool_value(ctx,block,value);"
              "return(truth,truth);}") if "x86" in str(path) else ""
    one(re.escape("->(VReg,VReg){" + prefix +
                  "letpossible" + alloc + "Or{dst:possible,lhs:value,rhs:mask,});"
                  "letclear" + alloc + "BitNot{dst:clear,src:mask,});"
                  "letknown" + alloc + "And{dst:known,lhs:value,rhs:clear,});"
                  "(lower_bool_value(ctx,block,possible),lower_bool_value(ctx,block,known),)}")
        + "$", bounds)
    rule = re.escape("let(l_possible,l_known)=truth_bounds(ctx,block,lv,lm);"
                     "let(r_possible,r_known)=truth_bounds(ctx,block,rv,rm);")
    for d, l, r in [("possible", "l_possible", "r_possible"),
                    ("known", "l_known", "r_known"), ("mask", "possible", "known")]:
        rule += (re.escape("let" + d + alloc) + "(And|Or|Xor)" +
                 re.escape(f"{{dst:{d},lhs:{l},rhs:{r},}});"))
    return one("^" + rule + "mask$", and_arm(one, path))


def from_source(function, one, interp, simplify, arm, x86):
    # Inspect the branch, including the operand widths and both early returns.
    zero, bit = one(
        re.escape("iflogic_operand_definitely_false(lhs,lhs_width)||"
                  "logic_operand_definitely_false(rhs,rhs_width){SIRValue::new(") +
        "([01])" + re.escape("u8)}elseiflogic_operand_definitely_true(lhs,lhs_width)&&"
                             "logic_operand_definitely_true(rhs,rhs_width){SIRValue::new(") +
        "([01])" + re.escape("u8)}else{all_x(dst_width)}") + "$", and_arm(one, interp),
    )
    for name, expr in (
        ("logic_operand_definitely_false", "(&value.payload|&value.mask)&width_mask(width)==BigUint::zero()"),
        ("logic_operand_definitely_true", "!known_ones(value,width).is_zero()"),
        ("known_ones", "&value.payload&(&width_mask(width)^&value.mask)"),
    ):
        one(re.escape("{" + expr + "}") + "$", function(interp, name))

    code = function(simplify, SIMPLIFY)
    one(re.escape("letexact=|register:RegisterId|matchanalysis.values.get(&register){"
                  "Some(LatticeValue::Constant(value))ifvalue.mask.is_zero()=>Some(value),_=>None,};"
                  "letis_zero=|register|exact(register).is_some_and(|value|value.payload.is_zero());"
                  "letis_one=|register|exact(register).is_some_and(|value|value.payload.is_one());"), code)
    cases = []
    for kind in ("And", "Or"):
        for guard in ("lhs", "rhs"):
            cases.append(one("BinaryOp::Logic" + kind + "ifis_(one|zero)" +
                             re.escape(f"(*{guard})=>Some(SIRInstruction::Unary(*dst,UnaryOp::Or,*") +
                             r"(lhs|rhs)\)\),", code))
    return (zero, bit), cases, native_source(function, one, arm), native_source(function, one, x86)


def branch(graph, op, reg):
    switch = unique((line for line in graph.values() if f"discriminant((*{reg}));" in line
                     and f", {AND}: " in line), "logical operators")
    return unique(re.findall(rf"\b{op}: (bb\d+)", switch), f"BinaryOp {op}")


def predicates(text):
    no = blocks(text, "logic_operand_definitely_false")
    bits = match(no["bb0"], "$init = const false; $p = &((*_1).0: num_bigint::BigUint); "
                 "$m = &((*_1).1: num_bigint::BigUint); $init = const true; "
                 "$both = <&num_bigint::BigUint as BitOr>::bitor(move $p, move $m)" + CALL)
    width = match(no[bits["next"]], "$mask = width_mask(copy _2)" + EDGE)
    sized = match(no[width["next"]], "$init = const false; $v = <num_bigint::BigUint as BitAnd>"
                  "::bitand(move $both, move $mask)" + EDGE, init=bits["init"], both=bits["both"],
                  mask=width["mask"])
    zero = match(no[sized["next"]], "$ptr = &$v; $init = const false; "
                 "$z = <num_bigint::BigUint as num_traits::Zero>::zero()" + EDGE,
                 v=sized["v"], init=bits["init"])
    match(no[zero["next"]], "$other = &$z; _0 = <num_bigint::BigUint as PartialEq>"
          "::eq(move $ptr, move $other)" + EDGE, z=zero["z"], ptr=zero["ptr"])

    known = blocks(text, "known_ones")
    p = match(known["bb0"], "$p = &((*_1).0: num_bigint::BigUint); $width = width_mask(copy _2)" + CALL)
    m = match(known[p["next"]], "$a = &$width; $b = &((*_1).1: num_bigint::BigUint); "
              "$m = <&num_bigint::BigUint as BitXor>::bitxor(move $a, move $b)" + EDGE,
              width=p["width"])
    match(known[m["next"]], "_0 = <&num_bigint::BigUint as BitAnd<num_bigint::BigUint>>"
          "::bitand(move $p, move $m)" + EDGE, p=p["p"], m=m["m"])
    yes = blocks(text, "logic_operand_definitely_true")
    v = match(yes["bb0"], "$v = known_ones(copy _1, copy _2)" + CALL)
    test = match(yes[v["next"]], "$p = &$v; $zero = <num_bigint::BigUint as num_traits::Zero>"
                 "::is_zero(move $p)" + EDGE, v=v["v"])
    match(yes[test["next"]], "_0 = Not(move $zero); drop($v)" + CALL, v=v["v"], zero=test["zero"])


def interpreter(text):
    predicates(text)
    check_inputs(text, "alu_binary", op="_1", lhs="_2", rhs="_3", lhs_width="_4", rhs_width="_5",
                 dst_width="_6")
    g = blocks(text, "alu_binary")

    def test(key, kind, x, n):
        call = match(g[key], "$flag = logic_operand_definitely_" + kind + "(copy $x, copy $n)" + CALL,
                     x=x, n=n)
        return match(g[call["next"]], BRANCH, flag=call["flag"])

    left = test(branch(g, AND, "_1"), "false", "_2", "_4")
    right = test(left["no"], "false", "_3", "_5")
    a = test(right["no"], "true", "_2", "_4")
    b = test(a["yes"], "true", "_3", "_5")
    if left["yes"] != right["yes"] or a["no"] != b["no"]:
        raise ValueError("unsupported short circuit in LogicAnd")
    fail = match(g[b["no"]], "$dst = all_x(copy _6)" + CALL)
    return tuple(match(g[key], "$dst = SIRValue::new::<u8>(const %bit)" + CALL,
                       dst=fail["dst"], next=fail["next"])["bit"].removesuffix("_u8")
                 for key in (left["yes"], b["yes"]))



def exact_guard(text):
    name = SIMPLIFY + "::{closure#0}"
    g = blocks(text, name)
    module = "optimizer::passes::control_flow::pass_control_flow_simplify::"
    val = module + "LatticeValue"
    lookup = match(g["bb0"], "$a = no_retag copy ((*_1).0: &" + module + "Analysis); "
                   "$values = &((*$a).1: " + val + "s); $r = &_2; "
                   "$opt = LatticeValues::get(move $values, copy $r)" + CALL)
    opt = match(g[lookup["next"]], "$tag = discriminant($opt); switchInt(move $tag) -> "
                "[1: @some, 0: @no, otherwise: @bad];", opt=lookup["opt"])
    unpack = "$p = no_retag copy (($opt as Some).0: &" + val + "); "
    const = match(g[opt["some"]], unpack + "$tag = discriminant((*$p)); switchInt(move $tag) -> "
                  "[1: @constant, otherwise: @no];", opt=lookup["opt"], no=opt["no"])
    mask = match(g[const["constant"]], unpack +
                 "$v = &(((*$p) as Constant).0: celox_sir::SIRValue); $p1 = &$v; "
                 "$ref = no_retag copy (*$p1); $m = &((*$ref).1: num_bigint::BigUint); "
                 "$flag = <num_bigint::BigUint as num_traits::Zero>::is_zero(move $m)" + CALL,
                 opt=lookup["opt"])
    cond = match(g[mask["next"]], BRANCH, flag=mask["flag"], no=opt["no"])
    ret = match(g[cond["yes"]], "_0 = Option::<&celox_sir::SIRValue>::Some(copy $v); goto -> @end;",
                v=mask["v"])
    match(g[opt["no"]], "_0 = Option::<&celox_sir::SIRValue>::None; goto -> @end;", end=ret["end"])
    match(g[ret["end"]], "return;")
    return closure_type(text, name)


def constant_guard(text, index, kind, exact):
    name = SIMPLIFY + f"::{{closure#{index}}}"
    nested = name + "::{closure#0}"
    pred = closure_type(text, nested)
    g = blocks(text, nested)
    trait = ZERO if kind == "zero" else "One"
    z = match(g["bb0"], "$p = &((*_2).0: num_bigint::BigUint); "
              "_0 = <num_bigint::BigUint as " + trait + ">::is_" + kind + "(move $p)" + CALL)
    match(g[z["next"]], "return;")
    g = blocks(text, name)
    call = match(g["bb0"], "$f = no_retag copy ((*_1).0: &$exact); $r = (copy _2,); "
                 "$opt = <$exact as Fn<(celox_sir::RegisterId,)>>::call(copy $f, move $r)" + CALL,
                 exact=exact)
    test = match(g[call["next"]], "_0 = Option::<&celox_sir::SIRValue>::is_some_and::<$pred>"
                 "(move $opt, const ZeroSized: $pred)" + CALL, pred=pred, opt=call["opt"])
    match(g[test["next"]], "return;")
    return closure_type(text, name)


def reductions(text):
    g = blocks(text, SIMPLIFY)
    exact = exact_guard(text)
    guards = {constant_guard(text, i, kind, exact): kind
              for i, kind in enumerate(("zero", "one"), start=1)}
    decl = find(g, " as Binary).0: ").split("; ")
    ty = [REGISTER, REGISTER, "celox_design::BinaryOp", REGISTER]
    names = ("dst", "lhs", "op", "rhs")
    fields = {name: match(decl[i], f"$x = &(((*_1) as Binary).{i}: {ty[i]})")["x"]
              for i, name in enumerate(names)}
    check_inputs(text, SIMPLIFY, **fields)
    base = match(decl[4], "$base = $exact { analysis: copy _2 }", exact=exact)["base"]
    for i, closure in enumerate(guards):
        init = match("; ".join(decl[5+2*i:7+2*i]), "$ptr = &$base; $f = $closure { exact: move $ptr }",
                     base=base, closure=closure)
        check_inputs(text, SIMPLIFY, **{"is_" + guards[closure]: init["f"]})

    result = []
    option = "Option::<" + INSTRUCTION + ">::"
    for kind in (AND, OR):
        entry = branch(g, kind, fields["op"])
        for side in ("lhs", "rhs"):
            code = g[entry]
            guard = unique((t for t in guards if t in code), "logical constant predicate")
            call = match(code, "$ptr = &$f; $r = copy (*$side); $arg = (move $r,); "
                         "$flag = <$guard as Fn<(celox_sir::RegisterId,)>>::call(move $ptr, move $arg)"
                         + CALL, guard=guard, side=fields[side])
            check_inputs(text, SIMPLIFY, **{"is_" + guards[guard]: call["f"]})
            cond = match(g[call["next"]], BRANCH, flag=call["flag"])
            ret = match(g[cond["yes"]], "$d = copy (*$dst); $op = celox_design::UnaryOp::Or; "
                        "$x = copy (*$src); $inst = celox_sir::SIRInstruction::<"
                        "RegionedAbsoluteAddrBase<StateObjectId>>::Unary(move $d, move $op, move $x); "
                        "_0 = " + option + "Some(move $inst); goto -> @end;", dst=fields["dst"])
            result.append((guards[guard], unique(
                (s for s in ("lhs", "rhs") if fields[s] == ret["src"]), "reduction source")))
            match(g[ret["end"]], "return;")
            entry = cond["no"]
        match(g[entry], "_0 = " + option + "None; goto -> @end;", end=ret["end"])
    return result


def push(g, key, lhs, rhs=None):
    desc = match(g[key], "$desc = mir::SpillDesc::transient()" + CALL)
    reg = match(g[desc["next"]], "$dst = isel::ISelContext::<'_>::alloc_vreg(copy _1, move $desc)" + CALL,
                desc=desc["desc"])
    fields = ("BitNot { dst: copy $dst, src: copy $lhs }" if rhs is None else
              "%op { dst: copy $dst, lhs: copy $lhs, rhs: copy $rhs }")
    out = match(g[reg["next"]], "$inst = mir::MInst::" + fields +
                "; $u = mir::MBlock::push(copy _2, move $inst)" + CALL,
                lhs=lhs, rhs=rhs, dst=reg["dst"])
    return out["next"], reg["dst"], out.get("op")


def graph(text, name):
    return {k: v.replace("native::mir::", "mir::") for k, v in blocks(text, name).items()}


def native(text, x86):
    g = graph(text, "truth_bounds")
    start = "bb0"
    if x86:
        c = match(g[start], "$a = &(*_1); $opt = isel::ISelContext::<'_>::vreg_const_value("
                  "move $a, copy _4)" + CALL)
        lit = "native::isel::four_state::truth_bounds::promoted[0]"
        promoted = blocks(text, "truth_bounds::promoted[0]", const=True)
        match(promoted["bb0"], "$v = Option::<u64>::Some(const 0_u64); _0 = &$v; return;")
        zero = match(g[c["next"]], "$ptr = &$opt; $k = const " + lit +
                     "; $flag = <Option<u64> as PartialEq>::eq(move $ptr, move $k)" + CALL, opt=c["opt"])
        cond = match(g[zero["next"]], BRANCH, flag=zero["flag"])
        raw = match(g[cond["yes"]], "$r = isel::lower_bool_value(copy _1, copy _2, copy _3)" + CALL)
        end = match(g[raw["next"]], "_0 = (copy $r, copy $r); goto -> @end;", r=raw["r"])
        match(g[end["end"]], "return;")
        start = cond["no"]
    key, possible, op = push(g, start, "_3", "_4")
    key, clear, _ = push(g, key, "_4")
    key, known, op2 = push(g, key, "_3", clear)
    if (op, op2) != ("Or", "And"):
        raise ValueError("unexpected possible or definite bits")
    test = "$v = isel::lower_bool_value(copy _1, copy _2, copy $src)" + CALL
    p = match(g[key], test, src=possible)
    k = match(g[p["next"]], test, src=known)
    ret = "goto -> @end;" if x86 else "return;"
    r = match(g[k["next"]], "_0 = (move $p, move $k); " + ret, p=p["v"], k=k["v"])
    if x86:
        match(g[r["end"]], "return;")

    name = ("isel::" if x86 else "") + "four_state::lower_binary_mask"
    check_inputs(text, name, op="_3", lv="_4", rv="_5", lm="_6", rm="_7")
    g = graph(text, name)
    a = match(g[branch(g, AND, "_3")], "$a = truth_bounds(copy _1, copy _2, copy _4, copy _6)" + CALL)
    pair = "$p = copy ($t.0: mir::VReg); $k = copy ($t.1: mir::VReg); "
    l = match(g[a["next"]], pair + "$b = truth_bounds(copy _1, copy _2, copy _5, copy _7)" + CALL, t=a["a"])
    start = l["next"]
    chunk = g[start].split("; ", 2)
    rhs = match("; ".join(chunk[:2]) + "; ", pair, t=l["b"])
    g[start] = chunk[2]
    key, p, possible = push(g, start, l["p"], rhs["p"])
    key, k, known = push(g, key, l["k"], rhs["k"])
    key, mask, final = push(g, key, p, k)
    match(g[key], "_0 = copy $mask; goto -> @end;", mask=mask)
    return possible, known, final


def from_mir(mir):
    return (interpreter(mir["celox-sir"]), reductions(mir["celox-sir-opt"]),
            native(mir["celox-backend-arm64"], False), native(mir["celox-backend-x86"], True))



def emit(rules):
    (zero, bit), cases, arm, x86 = rules

    def pair(left, right):
        def case(side, rewrite):
            guard, src = rewrite
            return ("if " + side + ("1" if guard == "one" else "0") +
                    " then some " + ("true" if src == "rhs" else "false"))
        return case("l", left) + " else " + case("r", right) + " else none"

    def mask(ops):
        a, b, c = ({"And": "&&", "Or": "||", "Xor": "^^"}[x] for x in ops)
        return f"(lp {a} rp) {c} (lk {b} rk)"

    return f"""
namespace Optimizer.Projected

def interpAnd (l0 l1 r0 r1 : Bool) : Sir.Word 1 :=
  if l0 || r0 then ⟨{zero},0⟩ else if l1 && r1 then ⟨{bit},0⟩ else ⟨1,1⟩

/-- A successful rewrite returns true for reduction of the right operand. -/
def reduceLogic (isOr l0 l1 r0 r1 : Bool) : Option Bool :=
  if isOr then {pair(*cases[2:])}
  else {pair(*cases[:2])}

def armAndMask (lp lk rp rk : Bool) := {mask(arm)}
def x86AndMask (lp lk rp rk : Bool) := {mask(x86)}

theorem interp_and (l0 l1 r0 r1 : Bool) :
    interpAnd l0 l1 r0 r1 =
      if l0 || r0 then ⟨0,0⟩ else if l1 && r1 then ⟨1,0⟩ else ⟨1,1⟩ := by rfl

theorem reduce_logic (isOr l0 l1 r0 r1 : Bool) :
    reduceLogic isOr l0 l1 r0 r1 =
      if (if isOr then l0 else l1) then some true
      else if (if isOr then r0 else r1) then some false else none := by
  cases isOr <;> rfl

theorem arm_and_mask (lp lk rp rk : Bool) :
    armAndMask lp lk rp rk = ((lp && rp) ^^ (lk && rk)) := by rfl

theorem x86_and_mask (lp lk rp rk : Bool) :
    x86AndMask lp lk rp rk = ((lp && rp) ^^ (lk && rk)) := by rfl

#print axioms interp_and
#print axioms reduce_logic
#print axioms arm_and_mask
#print axioms x86_and_mask
end Optimizer.Projected
"""
