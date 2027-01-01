"""Read the AArch64 expression keys, local reuse test and writeback."""

import re

from constant_rules import BINARY, opcode
from dce_rules import CALL, EDGE
from typed_rules import blocks, check_inputs, closure_type, dispatch, find, match, unique, integer_constant

PASS = "eliminate_nearby_common_expressions"
BINS = (*BINARY, "Sar")
UNARY = ("BitNot", "Neg", "Popcnt", "Bsf", "Bsr")
IMMS = {
    "AndImm": "u64", "AndImm32": "u32", "OrImm": "u64",
    "ShrImm": "u8", "ShlImm": "u8", "SarImm": "u8",
    "AddImm": "i32", "SubImm": "i32",
}
STRUCTS = {
    "Cmp": ("Compare", "lhs,rhs,kind"),
    "CmpImm": ("CompareImmediate", "lhs,imm,kind"),
    "Select": ("Select", "cond,true_val,false_val"),
    "CmpSelect": ("CompareSelect", "lhs,rhs,kind,true_val,false_val"),
    "CmpImmSelect": ("CompareImmediateSelect", "lhs,imm,kind,true_val,false_val"),
}
KEYS = set(BINS) | set(IMMS) | set(UNARY) | set(STRUCTS)
MAP = "std::collections::HashMap::<CseKey, (mir::VReg, usize), BuildHasherDefault<FxHasher>>"
ALIASES = "std::collections::BTreeMap::<mir::VReg, mir::VReg>"


def arms(rows):
    result = {}
    for name, row in rows:
        if name in result:
            raise ValueError(f"repeated common expression {name}")
        result[name] = row
    if set(result) != KEYS:
        raise ValueError(f"unsupported common expressions {set(result) ^ KEYS}")
    return result


def from_source(function, one, path):
    rows = one(
        r"^fncse_key\(instruction:&MInst\)->Option<CseKey>\{letcommutative=\|opcode,lhs,rhs\|\{"
        r"let\(lhs,rhs\)=iflhs<=rhs\{\(lhs,rhs\)\}else\{\(rhs,lhs\)\};"
        r"CseKey::Binary\(opcode,lhs,rhs\)\};Some\(match\*instruction\{(.+)_=>returnNone,\}\)\}$",
        function(path, "cse_key"),
    )
    found = arms(one(r"^(\w+)(\{.+)$", row) for row in rows.removeprefix("MInst::").split("MInst::"))
    bins = {}
    for tag in BINS:
        kind, op = one(
            r"^\{lhs,rhs,\.\.\}=>(commutative|CseKey::Binary)\(CseOpcode::(\w+),lhs,rhs\),$",
            found[tag],
        )
        bins[tag] = op, kind == "commutative"
    for tag, ty in IMMS.items():
        k = {"u64": "imm", "i32": "immasi64asu64"}.get(ty, "u64::from(imm)")
        rhs = f"CseKey::Immediate(CseOpcode::{tag},src,{k})"
        one(r"^\{src,imm,\.\.\}=>\{?" + re.escape(rhs) + r"(\}|,)$", found[tag])
    for tag in UNARY:
        one(r"^\{src,\.\.\}=>CseKey::Immediate\(CseOpcode::" + tag + r",src,0\),$", found[tag])
    for tag, (key, args) in STRUCTS.items():
        one(r"^\{" + args + r",\.\.\}=>CseKey::" + key + r"\(" + args + r"\),$", found[tag])
    one(
        r"^fnresolve_alias\(aliases:&BTreeMap<VReg,VReg>,mutvalue:VReg\)->VReg\{"
        r"letmutvisited=BTreeSet::new\(\);whilevisited\.insert\(value\)\{"
        r"letSome\(&next\)=aliases\.get\(&value\)else\{break;\};value=next;\}value\}$",
        function(path, "resolve_alias"),
    )
    body = one(rf"(?ms)^fn\s+{PASS}\(.*?^\}}", path.read_text())
    limit, rel, mov = one(
        rf"^fn{PASS}\(function:&mutMFunction\)\{{constMAX_REUSE_DISTANCE:usize=(\d+);"
        r"forblockin&mutfunction\.blocks\{letmutavailable=HashMap::<CseKey,\(VReg,usize\)>::default\(\);"
        r"letmutaliases=BTreeMap::<VReg,VReg>::new\(\);"
        r"for\(index,instruction\)inblock\.insts\.iter_mut\(\)\.enumerate\(\)\{"
        r"foroperandininstruction\.uses\(\)\{letresolved=resolve_alias\(&aliases,operand\);"
        r"instruction\.rewrite_use\(operand,resolved\);\}letSome\(key\)=cse_key\(instruction\)else\{continue;\};"
        r'letdestination=instruction\.def\(\)\.expect\("eachcommonexpressionmustdefineonevalue"\);'
        r"ifletSome\(&\(source,definition_index\)\)=available\.get\(&key\)"
        r"&&index-definition_index(<=|<)MAX_REUSE_DISTANCE\{aliases\.insert\(destination,source\);"
        r"\*instruction=MInst::(Mov32|Mov)\{dst:destination,src:source,\};"
        r"\}else\{available\.insert\(key,\(destination,index\)\);\}\}\}\}$",
        re.sub(r"\s+", "", body),
    )
    return bins, limit, rel, mov


def commutative(text, name):
    g = blocks(text, name)
    le = match(g["bb0"], "$a = &_3; $b = &_4; $le = <mir::VReg as PartialOrd>::le(move $a, move $b)" + CALL)
    pair = match(g[le["next"]], "switchInt(move $le) -> [0: @swap, otherwise: @same];", le=le["le"])
    ordered = match(g[pair["same"]], "$p = (copy _3, copy _4); goto -> @join;")
    match(g[pair["swap"]], "$p = (copy _4, copy _3); goto -> @join;", **ordered)
    match(g[ordered["join"]], "$x = copy ($p.0: mir::VReg); $y = copy ($p.1: mir::VReg); "
          "_0 = CseKey::Binary(copy _2, copy $x, copy $y); return;", **ordered)


def fields(tag, names, ty="i32"):
    types = {"kind": "mir::CmpKind", "imm": ty}
    return "".join(
        "$" + f"{name} = copy (((*_1) as {tag}).{i}: {types.get(name, 'mir::VReg')}); "
        for i, name in enumerate(names.split(","), 1)
    )


def read_keys(text):
    name = "cse_key::{closure#0}"
    commutative(text, name)
    closure = closure_type(text, name)
    g = blocks(text, "cse_key")
    entry, targets = dispatch(g["bb0"], "$fn = %closure; $disc = discriminant((*_1));", closure=closure)
    miss = match(g[targets[-1]], "_0 = Option::<CseKey>::None; goto -> @done;")
    match(g[miss["done"]], "return;")
    some = find(g, "Option::<CseKey>::Some")
    data = match(some, "_0 = Option::<CseKey>::Some(move $key); goto -> @done;", **miss)
    join = unique((bb for bb in g if g[bb] == some), "CSE return")
    bound = dict(data, join=join)
    found = arms((re.search(r" as (\w+)\)\.1: mir::VReg", g[bb])[1], g[bb]) for bb in targets[:-1])
    bins = {}
    for tag in BINS:
        code = found[tag]
        ordered = " as Fn<" in code
        if ordered:
            call = (
                "$ref = &$fn; $op = CseOpcode::%tag; $args = (move $op, copy $lhs, copy $rhs); "
                "$key = <%closure as Fn<(CseOpcode, mir::VReg, mir::VReg)>>::call"
                "(move $ref, move $args) -> [return: @join, unwind continue];"
            )
        else:
            call = "$op = CseOpcode::%tag; $key = CseKey::Binary(move $op, copy $lhs, copy $rhs); goto -> @join;"
        op = match(code, fields(tag, "lhs,rhs") + call, fn=entry["fn"], closure=closure, **bound)
        bins[tag] = op["tag"], ordered
    for tag, ty in IMMS.items():
        start = fields(tag, "src,imm", ty) + f"$op = CseOpcode::{tag}; "
        done = "$key = CseKey::Immediate(move $op, copy $src, move $value); goto -> @join;"
        if ty == "u64":
            match(found[tag], start + done.replace("move $value", "copy $imm"), **bound)
        elif ty == "i32":
            cast = "$i = copy $imm as i64 (IntToInt); $value = move $i as u64 (IntToInt); "
            match(found[tag], start + cast + done, **bound)
        else:
            z = match(found[tag], start + f"$value = <u64 as From<{ty}>>::from(copy $imm)" + CALL)
            match(g[z["next"]], done, **z, **bound)
    for tag in UNARY:
        match(found[tag], fields(tag, "src") + f"$op = CseOpcode::{tag}; "
              "$key = CseKey::Immediate(move $op, copy $src, const 0_u64); goto -> @join;", **bound)
    for tag, (key, names) in STRUCTS.items():
        args = ", ".join("copy $" + name for name in names.split(","))
        match(found[tag], fields(tag, names) + f"$key = CseKey::{key}({args}); goto -> @join;", **bound)
    return bins


def resolver(text):
    g = blocks(text, "resolve_alias")
    visited = match(g["bb0"], "$set = std::collections::BTreeSet::<mir::VReg>::new()" + CALL)
    loop = visited["next"]
    test = match(g[loop], "$s = &mut $set; $v = copy _2; $ok = std::collections::BTreeSet::<mir::VReg>"
                 "::insert(move $s, move $v)" + EDGE, set=visited["set"])
    guard = match(g[test["next"]], "switchInt(move $ok) -> [0: @end, otherwise: @lookup];", ok=test["ok"])
    read = match(g[guard["lookup"]], f"$r = &_2; $opt = {ALIASES}::get::<mir::VReg>(copy _1, copy $r)" + EDGE)
    hit = match(g[read["next"]], "$d = discriminant($opt); switchInt(move $d) -> [1: @hit, 0: @end, otherwise: @bad];",
                opt=read["opt"], **guard)
    match(g[hit["hit"]], "$x = no_retag copy (($opt as Some).0: &mir::VReg); $v = copy (*$x); "
          "_2 = copy $v; goto -> @loop;", opt=read["opt"], loop=loop)
    match(g[guard["end"]], "_0 = copy _2; drop($set)" + CALL, set=visited["set"])


def uses(text, g):
    table = match(find(g, "as Default>::default"),
                  "$block = move (($opt as Some).0: &mut mir::MBlock); "
                  f"$available = <{MAP.replace('::<', '<', 1)} as Default>::default()" + CALL)
    aliases = match(g[table["next"]], f"$aliases = {ALIASES}::new()" + EDGE)["aliases"]
    start = match(find(g, "mir::MInst::uses("),
                  "$index = copy ((($it as Some).0: (usize, &mut mir::MInst)).0: usize); "
                  "$instruction = move ((($it as Some).0: (usize, &mut mir::MInst)).1: &mut mir::MInst); "
                  "$i = &(*$instruction); $args = mir::MInst::uses(move $i)" + EDGE)
    arg = match(find(g, "resolve_alias("),
                "$operand = copy (($arg as Some).0: mir::VReg); $a = &$aliases; "
                "$resolved = resolve_alias(copy $a, copy $operand)" + EDGE, aliases=aliases)
    match(g[arg["next"]], "$u = mir::MInst::rewrite_use(copy $instruction, copy $operand, copy $resolved)" + EDGE,
          instruction=start["instruction"], operand=arg["operand"], resolved=arg["resolved"])
    check_inputs(text, PASS, aliases=aliases, available=table["available"], index=start["index"],
                 instruction=start["instruction"], operand=arg["operand"], resolved=arg["resolved"])
    return table["available"], aliases, start["index"], start["instruction"]


def from_mir(text):
    resolver(text)
    g = blocks(text, PASS)
    table, aliases, index, inst = uses(text, g)
    key = match(find(g, "cse_key("), "$p = &(*$i); $k = cse_key(move $p)" + EDGE, i=inst)
    ok = match(g[key["next"]], "$d = discriminant($k); switchInt(move $d) -> [1: @has, 0: @loop, otherwise: @bad];",
               k=key["k"])
    dst = match(g[ok["has"]], "$key = copy (($k as Some).0: mir_opt::CseKey); $p = &(*$i); "
                "$dst = mir::MInst::def(move $p)" + EDGE, i=inst, k=key["k"])
    take = match(g[dst["next"]], '$msg = const "each common expression must define one value"; '
                 "$d = Option::<mir::VReg>::expect(move $dst, move $msg)" + EDGE, dst=dst["dst"])
    read = match(g[take["next"]], "$m = &$tbl; $k = &$key; "
                 f"$old = {MAP}::get::<CseKey>(move $m, copy $k)" + EDGE, tbl=table, key=dst["key"])
    hit = match(g[read["next"]], "$d = discriminant($old); switchInt(move $d) -> [1: @hit, 0: @miss, otherwise: @bad];",
                old=read["old"], bad=ok["bad"])
    pair = " = no_retag copy (($old as Some).0: &(mir::VReg, usize)); "
    dist = match(
        g[hit["hit"]], "$x" + pair + "$src = copy ((*$x).0: mir::VReg); $y" + pair +
        "$pos = copy ((*$y).1: usize); $n = SubWithOverflow(copy $idx, copy $pos); "
        'assert(!move ($n.1: bool), "attempt to compute `{} - {}`, which would overflow", '
        "copy $idx, copy $pos) -> [success: @go, unwind: @cleanup];",
        old=read["old"], idx=index,
    )
    check_inputs(text, PASS, key=dst["key"], destination=take["d"], source=dist["src"], definition_index=dist["pos"])
    limit = integer_constant(text, f"{PASS}::MAX_REUSE_DISTANCE")
    branch = match(
        g[dist["go"]], f"$d = move ($n.0: usize); $ok = %rel(move $d, const mir_opt::{PASS}::MAX_REUSE_DISTANCE); "
        "switchInt(move $ok) -> [0: @miss, otherwise: @reuse];", n=dist["n"], miss=hit["miss"],
    )
    bind = dict(src=dist["src"], dst=take["d"])
    update = match(g[branch["reuse"]], "$a = &mut $aliases; "
                   f"$old = {ALIASES}::insert(move $a, copy $dst, copy $src)" + EDGE, aliases=aliases, **bind)
    mov = match(g[update["next"]], "$new = mir::MInst::%mov { dst: copy $dst, src: copy $src }; "
                "drop((*$i))" + EDGE, i=inst, **bind)
    match(g[mov["next"]], "(*$i) = move $new; goto -> @loop;", i=inst, new=mov["new"], loop=ok["loop"])
    fresh = match(g[hit["miss"]], "$t = &mut $table; $pair = (copy $dst, copy $idx); "
                  f"$old = {MAP}::insert(move $t, copy $key, move $pair)" + EDGE,
                  table=table, key=dst["key"], dst=take["d"], idx=index)
    match(g[fresh["next"]], "goto -> @loop;", loop=ok["loop"])
    return read_keys(text), limit, {"Le": "<=", "Lt": "<"}[branch["rel"]], mov["mov"]


def emit(rules):
    bins, limit, rel, mov = rules

    def entry(tag):
        op, commute = bins[tag]
        if op not in BINS:
            raise ValueError(f"nonbinary key for {tag}")
        rhs = f".binary ({opcode(op)}) x y"
        if commute:
            rhs = f"if x ≤ y then {rhs} else .binary ({opcode(op)}) y x"
        return f"  | {opcode(tag)} => {rhs}"

    rows = "\n".join(map(entry, BINS))
    if mov not in ("Mov", "Mov32"):
        raise ValueError(f"unexpected CSE replacement {mov}")
    return f"""
namespace Optimizer.Projected
open Mir Mir.Arithmetic MirDce

def cseBinary (x y : Mir.Reg) : Binary → Expr
{rows}

def cseKey : Expr → Option Expr
  | .binary op x y => some (cseBinary x y op)
  | .literal _ | .immediate .x86 .. | .immediate _ _ .mov | .immediate _ _ .mov32 => none
  | other => some other

def cseNearby (index prev : Nat) : Bool := decide (index - prev {rel} {limit})
def cseMove (src : Mir.Reg) : Expr := .immediate .arm64 src .{mov.lower()}

def commutes : Binary → Bool
  | .wide .sub | .narrow .sub | .shl | .shr | .sar => false
  | _ => true

theorem cse_key (x y : Mir.Reg) (op : Binary) :
    cseBinary x y op =
      if commutes op then (if x ≤ y then .binary op x y else .binary op y x)
      else .binary op x y := by
  cases op with
  | wide op | narrow op => cases op <;> rfl
  | _ => rfl

theorem cse_distance (i j : Nat) : cseNearby i j = decide (i - j ≤ 32) := by rfl

theorem cse_move (src : Mir.Reg) (r : File) : (cseMove src).value r = r src := by rfl

#print axioms cse_key
#print axioms cse_distance
#print axioms cse_move
end Optimizer.Projected
"""
