"""Project target comparison tables, immediate encoding and mask guards."""

import re

from dce_rules import BRANCH, CALL, EDGE
from typed_rules import blocks, closure_type, find, match

# Check this order against both source enums before using MIR discriminants.
KINDS = ("Eq", "Ne", "LtU", "LtS", "LeU", "LeS", "GtU", "GtS", "GeU", "GeS")
OPS = {"Eq": "==", "Ne": "!=", "Lt": "<", "Le": "<=", "Gt": ">", "Ge": ">="}
LEAN = {"==": "=", "!=": "≠", "<": "<", "<=": "≤", ">": ">", ">=": "≥"}


def source_table(one, text, pattern):
    arms = one(r"^.*\{matchkind\{([^{}]*)\}\}$", text)
    entries = [one("^CmpKind::(\\w+)=>" + pattern + "$", a) for a in arms.removesuffix(",").split(",")]
    if sorted(e[0] for e in entries) != sorted(KINDS):
        raise ValueError("expected the complete comparison table")
    return {k: v for k, *v in entries}


def from_source(function, one, arm, x86):
    for path in (arm, x86):
        text = "".join(path.with_name("mir.rs").read_text().split())
        one(re.escape("enumCmpKind{" + ",".join(KINDS) + ",}"), text)
    table = source_table(
        one, function(arm, "compare"), r"(lhs|\(lhsasi64\))([!=<>]+)(rhs|\(rhsasi64\))"
    )
    comparisons = {}
    for key, (left, op, right) in table.items():
        if (left == "lhs") != (right == "rhs"):
            raise ValueError("inconsistent comparison casts")
        comparisons[key] = (left != "lhs", op)
    inv = source_table(one, function(x86, "invert_compare_kind"), r"CmpKind::(\w+)")
    signed = one(
        r"^fnsigned_i32\(value:u64\)->Option<i32>\{letimmediate=valueasi32;"
        r"\(\(immediateasi64asu64\)(==|!=)value\)\.then_some\(immediate\)\}$",
        function(arm, "signed_i32"),
    )
    shift = one(
        r"^fnmultiply_by_constant\(dst:VReg,src:VReg,value:u64\)->Option<MInst>\{matchvalue\{"
        r"0=>Some\(MInst::LoadImm\{dst,value:0\}\),1=>Some\(MInst::Mov\{dst,src\}\),"
        r"valueifvalue\.is_power_of_two\(\)=>Some\(MInst::(ShlImm|ShrImm)\{dst,src,"
        r"imm:value\.trailing_zeros\(\)asu8,\}\),_=>None,\}\}$",
        function(arm, "multiply_by_constant"),
    )
    nonzero = one(
        r"^fnis_low_mask\(value:u64\)->bool\{value(!=|==)0&&value\.checked_add\(1\)"
        r"\.is_none_or\(u64::is_power_of_two\)\}$",
        function(arm, "is_low_mask"),
    )
    masks = one(
        r"^fnremove_redundant_low_masks\(function:&mutMFunction\)\{letbounds="
        r"crate::mir_legalize::value_upper_bounds\(function\);forblockin&mutfunction\.blocks\{"
        r"forinstructionin&mutblock\.insts\{letcopy=match\*instruction\{"
        r"MInst::AndImm\{dst,src,imm\}ifis_low_mask\(imm\)&&bounds\.get\(&src\)"
        r"\.is_some_and\(\|&bound\|bound([<>]=?)imm\)=>\{Some\(\(dst,src\)\)\}"
        r"MInst::AndImm32\{dst,src,imm\}ifis_low_mask\(u64::from\(imm\)\)&&bounds\.get\(&src\)"
        r"\.is_some_and\(\|&bound\|bound([<>]=?)u64::from\(imm\)\)=>\{Some\(\(dst,src\)\)\}"
        r"_=>None,\};ifletSome\(\(dst,src\)\)=copy\{\*instruction=MInst::Mov\{dst,src\};\}\}\}\}$",
        function(arm, "remove_redundant_low_masks"),
    )
    return comparisons, {k: v for k, (v,) in inv.items()}, signed, shift, nonzero, masks


def mir_table(text, name, invert=False):
    g = blocks(text, name)
    switch = ", ".join(f"{pos}: @{key}" for pos, key in enumerate(KINDS))
    arms = match(
        g["bb0"], "$d = discriminant(_1); switchInt(move $d) -> [" + switch + ", otherwise: @bad];"
    )
    match(g[arms["bad"]], "unreachable;")
    table = {}
    for key in KINDS:
        code = g[arms[key]]
        if invert:
            row = match(code, "_0 = native::mir::CmpKind::%result; goto -> @end;")
            table[key] = row["result"]
        else:
            signed = "as i64" in code
            pattern = (
                "$x = copy _2 as i64 (IntToInt); $y = copy _3 as i64 (IntToInt); "
                "_0 = %op(move $x, move $y); goto -> @end;"
                if signed else "_0 = %op(copy _2, copy _3); goto -> @end;"
            )
            row = match(code, pattern)
            table[key] = (signed, OPS[row["op"]])
        match(g[row["end"]], "return;")
    return table


def immediate(text):
    g = blocks(text, "signed_i32")
    result = match(
        g["bb0"],
        "$imm = copy _1 as i32 (IntToInt); $i = copy $imm as i64 (IntToInt); "
        "$u = move $i as u64 (IntToInt); $valid = %op(move $u, copy _1); "
        "_0 = core::bool::<impl bool>::then_some::<i32>(move $valid, copy $imm)" + CALL,
    )
    match(g[result["next"]], "return;")
    return OPS[result["op"]]


def multiply(text):
    g = blocks(text, "multiply_by_constant")
    cases = match(g["bb0"], "switchInt(copy _3) -> [0: @zero, 1: @one, otherwise: @more];")
    done = match(g[cases["zero"]], "$lit = mir::MInst::LoadImm { dst: copy _1, value: const 0_u64 }; "
                 "_0 = Option::<mir::MInst>::Some(move $lit); goto -> @end;")
    match(g[done["end"]], "return;")
    match(g[cases["one"]], "$i = mir::MInst::Mov { dst: copy _1, src: copy _2 }; "
          "_0 = Option::<mir::MInst>::Some(move $i); goto -> @end;", **done)
    flag = match(
        g[cases["more"]], "$p = &_3; $v = copy (*$p); "
        "$flag = core::num::<impl u64>::is_power_of_two(move $v)" + CALL,
    )
    branch = match(g[flag["next"]], BRANCH, flag=flag["flag"])
    match(g[branch["no"]], "_0 = Option::<mir::MInst>::None; goto -> @end;", **done)
    count = match(g[branch["yes"]], "$n = core::num::<impl u64>::trailing_zeros(copy _3)" + CALL)
    shift = match(
        g[count["next"]], "$k = move $n as u8 (IntToInt); $inst = mir::MInst::%shift "
        "{ dst: copy _1, src: copy _2, imm: move $k }; "
        "_0 = Option::<mir::MInst>::Some(move $inst); goto -> @end;", n=count["n"], **done,
    )
    return shift["shift"]


def low_mask(text):
    g = blocks(text, "is_low_mask")
    flag = match(g["bb0"], "$flag = %op(copy _1, const 0_u64); " + BRANCH)
    done = match(g[flag["no"]], "_0 = const false; goto -> @end;")
    match(g[done["end"]], "return;")
    add = match(g[flag["yes"]], "$v = core::num::<impl u64>::checked_add(copy _1, const 1_u64)" + CALL)
    match(
        g[add["next"]], "_0 = Option::<u64>::is_none_or::<fn(u64) -> bool "
        "{core::num::<impl u64>::is_power_of_two}>(move $v, core::num::<impl u64>::is_power_of_two)"
        + CALL, v=add["v"], next=done["end"],
    )
    return OPS[flag["op"]]


def masks(text):
    name = "remove_redundant_low_masks"
    g = blocks(text, name)
    top = match(g["bb0"], "$p = &(*_1); $bounds = value_upper_bounds(move $p)" + CALL)
    dispatch = match(
        find(g, "discriminant((*"), "$i = move (($some as Some).0: &mut mir::MInst); "
        "$d = discriminant((*$i)); switchInt(move $d) -> [%a: @wide, %b: @narrow, otherwise: @miss];",
    )
    end = match(g[dispatch["miss"]], "$pair = Option::<(mir::VReg, mir::VReg)>::None; goto -> @join;")
    result = []
    for index, (width, tag, ty) in enumerate([("wide", "AndImm", "u64"), ("narrow", "AndImm32", "u32")]):
        field = f"(((*$i) as {tag})"
        arg = (
            f"$dst = &{field}.0: mir::VReg); $src = &{field}.1: mir::VReg); "
            f"$imm = &{field}.2: {ty}); $raw = copy (*$imm); "
        )
        inputs = match(
            g[dispatch[width]], arg + (
                "$flag = is_low_mask(move $raw)" if not index else "$v = <u64 as From<u32>>::from(move $raw)"
            ) + EDGE, i=dispatch["i"],
        )
        flag = inputs if not index else match(
            g[inputs["next"]], "$flag = is_low_mask(move $v)" + EDGE, v=inputs["v"]
        )
        active = match(g[flag["next"]], BRANCH, flag=flag["flag"], no=dispatch["miss"])
        bound = match(
            g[active["yes"]], "$map = &$bounds; $get = std::collections::BTreeMap::<mir::VReg, u64>"
            "::get::<mir::VReg>(move $map, copy $src)" + EDGE, bounds=top["bounds"], src=inputs["src"],
        )
        closure = name + f"::{{closure#{index}}}"
        c = closure_type(text, closure)
        test = match(
            g[bound["next"]].replace(c, "Closure"), "$c = Closure { imm: copy $imm }; $flag = Option::<&u64>::is_some_and::<Closure>"
            "(move $get, move $c)" + EDGE, imm=inputs["imm"], get=bound["get"],
        )
        use = match(g[test["next"]], BRANCH, flag=test["flag"], no=dispatch["miss"])
        match(
            g[use["yes"]], f"$d = copy {field}.0: mir::VReg); $x = copy {field}.1: mir::VReg); "
            f"$n = copy {field}.2: {ty}); $value = (copy $d, copy $x); "
            "$pair = Option::<(mir::VReg, mir::VReg)>::Some(move $value); goto -> @join;",
            i=dispatch["i"], **end,
        )
        guard = blocks(text, closure)
        prefix = f"$b = copy (*_2); $p = no_retag copy (_1.0: &{ty}); "
        cmp = "_0 = %op(copy $b, move $imm); return;"
        if index:
            load = match(guard["bb0"], prefix + "$raw = copy (*$p); $imm = <u64 as From<u32>>::from(move $raw)" + CALL)
            row = match(guard[load["next"]], cmp, **load)
        else:
            row = match(guard["bb0"], prefix + "$imm = copy (*$p); " + cmp)
        result.append(OPS[row["op"]])
    store = match(g[end["join"]], "$d = discriminant($pair); switchInt(move $d) -> "
                  "[1: @yes, 0: @next, otherwise: @bad];", **end)
    value = "(($pair as Some).0: (mir::VReg, mir::VReg))"
    dst = match(
        g[store["yes"]], f"$d = copy ({value}.0: mir::VReg); $x = copy ({value}.1: mir::VReg); "
        "$mov = mir::MInst::Mov { dst: copy $d, src: copy $x }; drop((*$i))" + EDGE,
        i=dispatch["i"], **end,
    )
    match(g[dst["next"]], "(*$i) = move $mov; goto -> @next;", i=dispatch["i"], mov=dst["mov"], **store)
    return tuple(result)


def from_mir(mir):
    arm = mir["celox-backend-arm64"]
    x86 = mir["celox-backend-x86"]
    return (
        mir_table(arm, "compare"), mir_table(x86, "mir_opt::invert_compare_kind", True),
        immediate(arm), multiply(arm), low_mask(arm), masks(arm),
    )


def emit(values):
    table, inv, signed, shift, nonzero, (wide, narrow) = values

    def small(word):
        return word[0].lower() + word[1:]

    def comparison(key):
        cast, op = table[key]
        view = ".toInt" if cast else "" if op in ("==", "!=") else ".toNat"
        return f"  | .{small(key)} => decide (x{view} {LEAN[op]} y{view})"

    compare_rows = "\n".join(map(comparison, KINDS))
    swapped = "\n".join(f"  | .{small(key)} => .{small(inv[key])}" for key in KINDS)
    return f"""
namespace Optimizer.Projected
open Mir Mir.Arithmetic MirDce

def compares (x y : Word) : Cmp → Bool
{compare_rows}

def inverted : Cmp → Cmp
{swapped}

def signed32 (v : Word) : Option (BitVec 32) :=
  if (v.setWidth 32).signExtend 64 {LEAN[signed]} v then some (v.setWidth 32) else none

def multiply (x : Mir.Reg) (v : Word) : Option Expr :=
  if v = 0 then some (.literal 0)
  else if v = 1 then some (.immediate .arm64 x .mov)
  else if power v.toNat then some (.immediate .arm64 x (.{small(shift)} (v.ctz.setWidth 8)))
  else none

def low (x : Word) := x {nonzero} 0 && (x == 0xffffffffffffffff || power (x.toNat + 1))

def removeMask (small : Bool) (bound imm : Word) :=
  low imm && if small then decide (bound {LEAN[narrow]} imm) else decide (bound {LEAN[wide]} imm)

theorem compare_eq (x y : Word) (k : Cmp) : compares x y k = test k x y := by cases k <;> rfl

theorem inverted_eq (x y : Word) (k : Cmp) : test (inverted k) x y = !test k x y := by
  apply Bool.eq_iff_iff.mpr
  cases k <;> simp [test, inverted] <;> omega

theorem signed32_eq : signed32 = encoded := by rfl
theorem multiply_eq : multiply = strength := by rfl
theorem low_eq : low = lowMask := by rfl
theorem remove_mask (small : Bool) (bound imm : Word) :
    removeMask small bound imm = (low imm && decide (bound ≤ imm)) := by cases small <;> rfl

#print axioms compare_eq
#print axioms inverted_eq
#print axioms signed32_eq
#print axioms multiply_eq
#print axioms low_eq
#print axioms remove_mask
end Optimizer.Projected
"""
