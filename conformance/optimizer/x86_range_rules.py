"""x86 scalar comparisons. Guards are projected independently of range inference."""

import re

from arithmetic_rules import LEAN, OPS
from dce_rules import BRANCH, EDGE
from typed_rules import blocks, closure_type, find, match

SELECT = "mir_opt::fold_proven_comparisons"
NORMALIZE = "mir_opt::fold_boolean_normalizations"


def from_source(function, one, path):
    query = r"unsigned_upper_bound\(\*lhs,&defs,&mutupper_bounds,?\)"
    move = r"=>\{Some\(MInst::Mov\{dst:\*dst,src:\*true_val,\}\)\}"
    end = (
        r"_=>None,\};ifletSome\(replacement\)=replacement\{replacements\.push\(\(block_index,inst_index,"
        r"replacement\)\);\}\}\}drop\(defs\);for\(block,inst,replacement\)inreplacements\{"
        r"func\.blocks\[block\]\.insts\[inst\]=replacement;\}\}$"
    )
    bound = one(
        r"letreplacement=matchinst\{MInst::CmpSelect\{dst,lhs,rhs,kind:CmpKind::LtU,true_val,\.\.\}"
        r"ifmatches!\(defs\.get\(rhs\),Some\(MInst::LoadImm\{value,\.\.\}\)if\*value>0&&"
        + query + r"\.is_some_and\(\|bound\|bound([<>]=?)\*value\)\)" + move
        + r"MInst::CmpImmSelect\{dst,lhs,imm,kind:CmpKind::LtU,true_val,\.\.\}if\*imm>0&&"
        + query + r"\.is_some_and\(\|bound\|bound([<>]=?)\*immasu64\)" + move + end,
        function(path, "fold_proven_comparisons"),
    )
    flag = query + r"\.is_some_and\(\|bound\|bound([<>]=?)1\)" + move.replace("true_val", "lhs")
    normal = one(
        r"letreplacement=matchinst\{MInst::CmpImm\{dst,lhs,imm:0,kind:CmpKind::Ne,\}if" + flag
        + r"MInst::Cmp\{dst,lhs,rhs,kind:CmpKind::Ne,\}if" + query.replace("lhs", "rhs")
        + r"==Some\(0\)&&" + flag
        + r"MInst::CmpImm\{dst,lhs,imm:0,kind:CmpKind::Eq,\}ifuse_counts\.get\(lhs\)\.copied\(\)"
        r"==Some\((\d+)\)=>matchdefs\.get\(lhs\)\{"
        r"Some\(MInst::Cmp\{lhs,rhs,kind,\.\.\}\)=>Some\(MInst::Cmp\{dst:\*dst,lhs:\*lhs,rhs:\*rhs,"
        r"kind:invert_compare_kind\(\*kind\),\}\),Some\(MInst::CmpImm\{lhs,imm,kind,\.\.\}\)=>"
        r"Some\(MInst::CmpImm\{dst:\*dst,lhs:\*lhs,imm:\*imm,kind:invert_compare_kind\(\*kind\),\}\),"
        r"_=>None,\}," + end,
        function(path, "fold_boolean_normalizations"),
    )
    return bound + normal


def graph(text, name):
    # Keep the closure identity but strip long path prefixes from the operand types.
    def shorten(code):
        for prefix in ("std::collections::", "native::mir::", "std::default::", ", BuildHasherDefault<FxHasher>"):
            code = code.replace(prefix, "")
        return code

    return {key: shorten(code) for key, code in blocks(text, name).items()}


def args(tag, fields):
    return "".join(
        f"$a{n} = &(((*$i) as {tag}).{n}: {ty}); $r{n} = &$a{n}; " for n, ty in fields
    )


def compute(code, ref, prefix="", **bound):
    return match(
        code, prefix + "$p = no_retag copy (*" + ref + "); $x = copy (*$p); $d = &$defs; $m = &mut $memo; "
        "$bound = unsigned_upper_bound::<HashMap<VReg, &MInst>>(move $x, copy $d, copy $m)" + EDGE, **bound,
    )


def branches(g, flag):
    outcomes = match(g[flag["next"]], BRANCH, flag=flag["flag"])
    return outcomes["no"], outcomes["yes"]


def mov(g, label, data, src, end):
    match(g[label], "$d = copy (*$dst); $x = copy (*$src); $i = MInst::Mov { dst: move $d, src: move $x }; "
          "$result = Option::<MInst>::Some(move $i); goto -> @join;",
          dst=data["a0"], src=data[src], **end)


def select(text):
    g = graph(text, SELECT)
    entry = match(
        find(g, "0: (usize, &MInst)).1: &MInst)"),
        "$n = copy ((($row as Some).0: (usize, &MInst)).0: usize); "
        "$i = copy ((($row as Some).0: (usize, &MInst)).1: &MInst); "
        "$d = discriminant((*$i)); switchInt(move $d) -> [%a: @reg, %b: @imm, otherwise: @miss];",
    )
    end = match(g[entry["miss"]], "$result = Option::<MInst>::None; goto -> @join;")
    result = []
    for key, tag, field, ty, idx in [("reg", "CmpSelect", "value", "u64", 1),
                                     ("imm", "CmpImmSelect", "imm", "i32", 0)]:
        kind = match(g[entry[key]], f"$d = discriminant((((*$i) as {tag}).3: CmpKind)); "
                     "switchInt(move $d) -> [2: @hit, otherwise: @miss];", i=entry["i"], miss=entry["miss"])
        prefix = args(tag, [(0, "VReg"), (1, "VReg"), (2, "i32" if key == "imm" else "VReg"), (4, "VReg")])
        positive = f"$p = no_retag copy (*$ref); $v = copy (*$p); $flag = Gt(move $v, const 0_{ty}); " + BRANCH
        if key == "reg":
            data = match(g[kind["hit"]], prefix + "$map = &$defs; $p = no_retag copy (*$r2); "
                         "$rhs = HashMap::<VReg, &MInst>::get::<VReg>(move $map, copy $p)" + EDGE, i=entry["i"])
            hit = match(g[data["next"]], "$d = discriminant($rhs); switchInt(move $d) -> "
                        "[1: @ok, 0: @miss, otherwise: @bad];", rhs=data["rhs"])
            load = "$a = no_retag copy (($rhs as Some).0: &&MInst); $def = no_retag copy (*$a); "
            guard = match(g[hit["ok"]], load + "$d = discriminant((*$def)); switchInt(move $d) -> "
                          "[5: @load, otherwise: @miss];", rhs=data["rhs"], miss=hit["miss"])
            checked = match(
                g[guard["load"]], load + "$arg = &(((*$def) as LoadImm).1: u64); $ref = &$arg; " + positive,
                rhs=data["rhs"], no=hit["miss"],
            )
            ref = checked["ref"]
            bounds = compute(g[checked["yes"]], data["r1"], defs=data["defs"])
        else:
            data = match(g[kind["hit"]], prefix + positive.replace("$ref", "$r2"),
                         i=entry["i"], no=entry["miss"])
            ref = data["r2"]
            bounds = compute(g[data["yes"]], data["r1"])
        closure = SELECT + f"::{{closure#{idx}}}"
        use = match(
            g[bounds["next"]].replace(closure_type(text, closure), "C"),
            "$p = no_retag copy (*$ref); $c = C { " + field + ": copy $p }; "
            "$flag = Option::<u64>::is_some_and::<C>(move $bound, move $c)" + EDGE, ref=ref, bound=bounds["bound"],
        )
        miss, yes = branches(g, use)
        if key == "reg":
            if miss != hit["miss"]:
                raise ValueError("wrong unsigned comparison fallback")
            skip = match(g[miss], "$f = const false; goto -> @next;")
            match(g[yes], "$f = const true; goto -> @next;", **skip)
            yes = match(g[skip["next"]], BRANCH, flag=skip["f"], no=entry["miss"])["yes"]
        elif miss != entry["miss"]:
            raise ValueError("wrong immediate comparison fallback")
        mov(g, yes, data, "a4", end)
        cast = "$z = copy (*$p); $v = move $z as u64 (IntToInt); " if key == "imm" else "$v = copy (*$p); "
        op = match(blocks(text, closure)["bb0"], f"$p = no_retag copy (_1.0: &{ty}); " + cast
                   + "_0 = %op(copy _2, move $v); return;")
        result.append(OPS[op["op"]])
    return tuple(result)


def promoted(text, g, value, idx, ty):
    name = NORMALIZE + f"::promoted[{idx}]"
    match(g[value["next"]], "$p = &$bound; $limit = const native::" + name +
          f"; $flag = <Option<{ty}> as PartialEq>::eq(move $p, move $limit)" + EDGE, bound=value["bound"])
    return match(blocks(text, name, const=True)["bb0"], f"$v = Option::<{ty}>::Some(const %n); "
                 "_0 = &$v; return;")["n"].removesuffix("_" + ty)


def invert(text, g, label, end, info):
    read = match(g[label], args("CmpImm", [(0, "VReg"), (1, "VReg")]) +
                 "$counts = &$uses; $k = no_retag copy (*$r1); "
                 "$c = HashMap::<VReg, usize>::get::<VReg>(move $counts, copy $k)" + EDGE, i=info["i"])
    count = match(g[read["next"]], "$bound = Option::<&usize>::copied(move $c)" + EDGE, c=read["c"])
    n = promoted(text, g, count, 0, "usize")
    guard = match(g[count["next"]], "$p = &$bound; $limit = const native::" + NORMALIZE +
                  "::promoted[0]; $flag = <Option<usize> as PartialEq>::eq(move $p, move $limit)" + EDGE,
                  bound=count["bound"])
    keep = match(g[guard["next"]], BRANCH, flag=guard["flag"], no=info["miss"])
    get = match(g[keep["yes"]], "$table = &$defs; $v = HashMap::<VReg, &MInst>::get::<VReg>"
                "(move $table, copy $a1)" + EDGE, a1=read["a1"])
    hit = match(g[get["next"]], "$d = discriminant($v); switchInt(move $d) -> "
                "[1: @ok, 0: @miss, otherwise: @bad];", v=get["v"])
    match(g[hit["miss"]], "$result = Option::<MInst>::None; goto -> @join;", **end)
    pick = match(g[hit["ok"]], "$r = no_retag copy (($v as Some).0: &&MInst); $i = no_retag copy (*$r); "
                 "$d = discriminant((*$i)); switchInt(move $d) -> [%a: @reg, %b: @imm, otherwise: @miss];",
                 v=get["v"], miss=hit["miss"], a=info["a"], b=info["b"])
    for tag, key, field in [("Cmp", "reg", "rhs"), ("CmpImm", "imm", "imm")]:
        prefix = ""
        for pos, ty in enumerate(["VReg", "VReg" if key == "reg" else "i32", "CmpKind"], 1):
            prefix += (f"$r{pos} = no_retag copy (($v as Some).0: &&MInst); "
                       f"$i{pos} = no_retag copy (*$r{pos}); $a{pos} = &(((*$i{pos}) as {tag}).{pos}: {ty}); ")
        inv = match(
            g[pick[key]], prefix + "$d = copy (*$dst); $x = copy (*$a1); $y = copy (*$a2); "
            "$kind = copy (*$a3); $op = mir_opt::invert_compare_kind(move $kind)" + EDGE, dst=read["a0"], v=get["v"],
        )
        match(g[inv["next"]], "$i = MInst::" + tag + " { dst: move $d, lhs: move $x, " + field +
              ": move $y, kind: move $op }; $result = Option::<MInst>::Some(move $i); goto -> @join;", **inv, **end)
    return n


def normalize(text):
    g = graph(text, NORMALIZE)
    info = match(
        find(g, "0: (usize, &MInst)).1: &MInst)"),
        "$n = copy ((($row as Some).0: (usize, &MInst)).0: usize); "
        "$i = copy ((($row as Some).0: (usize, &MInst)).1: &MInst); "
        "$d = discriminant((*$i)); switchInt(move $d) -> [%a: @reg, %b: @imm, otherwise: @miss];",
    )
    end = match(g[info["miss"]], "$result = Option::<MInst>::None; goto -> @join;")
    zero = match(g[info["imm"]], "switchInt(copy (((*$i) as CmpImm).2: i32)) -> [0: @hit, otherwise: @miss];",
                 i=info["i"], miss=info["miss"])
    imm = match(g[zero["hit"]], "$k = discriminant((((*$i) as CmpImm).3: CmpKind)); "
                "switchInt(move $k) -> [0: @invert, 1: @use, otherwise: @miss];", i=info["i"], miss=info["miss"])
    reg = match(g[info["reg"]], "$k = discriminant((((*$i) as Cmp).3: CmpKind)); "
                "switchInt(move $k) -> [1: @use, otherwise: @miss];", i=info["i"], miss=info["miss"])
    result = []
    for index, (kind, site) in enumerate([("CmpImm", imm), ("Cmp", reg)]):
        fields = [(0, "VReg"), (1, "VReg")] + ([(2, "VReg")] if index else [])
        prefix = args(kind, fields)
        ref = "$r2" if index else "$r1"
        data = compute(g[site["use"]], ref, prefix, i=info["i"])
        query = data
        if index:
            if promoted(text, g, data, 1, "u64") != "0":
                raise ValueError("expected a proven zero RHS")
            chk = match(g[data["next"]], "$p = &$bound; $limit = const native::" + NORMALIZE +
                        "::promoted[1]; $flag = <Option<u64> as PartialEq>::eq(move $p, move $limit)" + EDGE,
                        bound=data["bound"])
            miss, yes = branches(g, chk)
            if miss != info["miss"]:
                raise ValueError("unexpected nonzero fallback")
            query = compute(g[yes], data["r1"], defs=data["defs"], memo=data["memo"])
        name = NORMALIZE + f"::{{closure#{index}}}"
        chk = match(
            g[query["next"]].replace(closure_type(text, name), "C"),
            "$flag = Option::<u64>::is_some_and::<C>(move $bound, const ZeroSized: C)" + EDGE, bound=query["bound"],
        )
        miss, yes = branches(g, chk)
        if miss != info["miss"]:
            raise ValueError("unexpected non-boolean fallback")
        mov(g, yes, data, "a1", end)
        result.append(OPS[match(blocks(text, name)["bb0"], "_0 = %op(copy _2, const 1_u64); return;")["op"]])
    return (*result, invert(text, g, imm["invert"], end, info))


def from_mir(text):
    return select(text) + normalize(text)


def emit(values):
    reg, imm, flag_imm, flag_reg, count = values
    return f"""
namespace Optimizer.Projected
open Mir.Arithmetic MirDce

def below (immediate : Bool) (bound value : Nat) :=
  if immediate then decide (bound {LEAN[imm]} value) else decide (bound {LEAN[reg]} value)

def normalize (immediate : Bool) (bound : Nat) :=
  if immediate then decide (bound {LEAN[flag_imm]} 1) else decide (bound {LEAN[flag_reg]} 1)

def invertUse (uses : Nat) := decide (uses = {count})

def invert : Expr → Option Expr
  | .cmp k x y => some (.cmp (inverted k) x y)
  | .cmpImm k x imm => some (.cmpImm (inverted k) x imm)
  | _ => none

theorem below_eq (i : Bool) (b v : Nat) : below i b v = decide (b < v) := by cases i <;> rfl

theorem normalize_eq (i : Bool) (b : Nat) : normalize i b = decide (b ≤ 1) := by cases i <;> rfl

theorem invert_use (n : Nat) : invertUse n = decide (n = 1) := by rfl

#print axioms below_eq
#print axioms normalize_eq
#print axioms invert_use
end Optimizer.Projected
"""
