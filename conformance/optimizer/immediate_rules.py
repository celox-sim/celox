"""Read AArch64 fold_immediate_use and the first-success writeback."""

import re

from constant_rules import GET
from dce_rules import BRANCH, CALL, EDGE
from typed_rules import blocks, closure_type, dispatch, find, match

NAME = "fold_immediate_use"
TAGS = ("Cmp", "Add", "Sub", "And", "And32", "Or", "Shl", "Shr", "Sar", "Mul", "CmpSelect")
BOTH = {"Add", "And", "And32", "Or", "Mul"}
SHIFTS = {"Shl", "Shr", "Sar"}
SIGNED = {"Cmp": 0, "Add": 1, "Sub": 3, "CmpSelect": 4}


def sides(tag):
    return ("rhs", "lhs") if tag in BOTH else ("rhs",)


def fields(tag):
    names = ["dst", "lhs", "rhs"]
    if tag.startswith("Cmp"):
        names += ["kind"]
        if tag == "CmpSelect":
            names += ["true_val", "false_val"]
    return names


def from_source(function, one, path):
    one(
        r"^fnlower_immediate_uses\(function:&mutMFunction\)\{letknown=constants\(function\);"
        r"forblockin&mutfunction\.blocks\{forinstructionin&mutblock\.insts\{foroperandininstruction\.uses\(\)\{"
        r"letSome\(&value\)=known\.get\(&operand\)else\{continue;\};"
        r"letSome\(replacement\)=fold_immediate_use\(instruction,operand,value\)else\{continue;\};"
        r"\*instruction=replacement;break;\}\}\}\}$", function(path, "lower_immediate_uses"),
    )
    rows = one(
        r"^fnfold_immediate_use\(instruction:&MInst,constant:VReg,value:u64\)->Option<MInst>"
        r"\{match\*instruction\{(.+)_=>None,\}\}$", function(path, NAME),
    )
    result = {}
    for tag in TAGS:
        extra = "," if tag.startswith("Cmp") else ""
        start = "MInst::" + tag + "{" + ",".join(fields(tag)) + extra + "}if"
        for side in sides(tag):
            other = "lhs" if side == "rhs" else "rhs"
            pattern = re.escape(start + side + "==constant")
            if tag.startswith("Cmp"):
                rest = "kind,true_val,false_val," if tag == "CmpSelect" else "kind,"
                out = "CmpImmSelect" if tag == "CmpSelect" else "CmpImm"
                pattern += re.escape("=>signed_i32(value).map(|imm|MInst::" + out + "{dst,lhs,imm," + rest + "}),")
            elif tag in SIGNED:
                pattern += (r"=>\{signed_i32\(value\)\.map\(\|imm\|MInst::(AddImm|SubImm)"
                            r"\{dst,src:" + other + r",imm\}\)\}")
            elif tag == "Mul":
                pattern += re.escape("=>multiply_by_constant(dst," + other + ",value),")
            else:
                if tag in SHIFTS:
                    pattern += r"&&value<64"
                value = "valueasu8" if tag in SHIFTS else "valueasu32" if tag == "And32" else "value"
                pattern += r"=>Some\(MInst::(\w+)" + re.escape("{dst,src:" + other + ",imm:" + value + ",}),")
            hit = re.match(pattern, rows)
            if hit is None:
                raise ValueError(f"unsupported immediate rewrite of {tag} with {side}")
            if hit.groups():
                result[tag, side] = hit[1]
            rows = rows[hit.end():]
    if rows:
        raise ValueError("extra immediate match arm")
    return result


def writeback(text):
    g = blocks(text, "lower_immediate_uses")
    seed = match(g["bb0"], "$drop = const false; $p = &(*_1); $known = constants(move $p)" + CALL)
    uses = match(find(g, "MInst::uses("), "$inst = move (($entry as Some).0: &mut mir::MInst); "
                 "$ptr = &(*$inst); $regs = mir::MInst::uses(move $ptr)" + EDGE)
    start = match(g[uses["next"]], "$i = <Vec<mir::VReg> as IntoIterator>::into_iter(move $regs)" + EDGE,
                  regs=uses["regs"])
    it = match(g[start["next"]], "$iter = move $i; goto -> @head;", i=start["i"])
    read = match(g[it["head"]], "$q = &mut $iter; $arg = <std::vec::IntoIter<mir::VReg> as Iterator>"
                 "::next(copy $q)" + EDGE, **it)
    elem = match(g[read["next"]], "$d = discriminant($arg); switchInt(move $d) -> "
                 "[0: @end, 1: @hit, otherwise: @bad];", arg=read["arg"])
    lookup = match(g[elem["hit"]], "$x = copy (($arg as Some).0: mir::VReg); $map = &$known; "
                   "$key = &$x; $val = " + GET + "(move $map, copy $key)" + EDGE,
                   arg=read["arg"], known=seed["known"])
    check = "$d = discriminant($val); switchInt(move $d) -> [1: @hit, 0: @head, otherwise: @bad];"
    ok = match(g[lookup["next"]], check, **it, val=lookup["val"])
    fold = match(g[ok["hit"]], "$p = no_retag copy (($val as Some).0: &u64); $k = copy (*$p); "
                 "$i = &(*$inst); $new = fold_immediate_use(move $i, copy $x, copy $k)" + EDGE,
                 inst=uses["inst"], val=lookup["val"], x=lookup["x"])
    hit = match(g[fold["next"]], check, **it, val=fold["new"])
    write = match(g[hit["hit"]], "$flag = const true; $v = move (($new as Some).0: mir::MInst); "
                  "$flag = const false; $val = move $v; drop((*$inst))" + EDGE,
                  new=fold["new"], inst=uses["inst"])
    match(g[write["next"]], "(*$inst) = move $val; $flag = const false; goto -> @end;",
          inst=uses["inst"], end=elem["end"], **write)
    match(g[elem["end"]], "drop($iter)" + EDGE, **it)


def extract(tag, borrow):
    access = "&" if borrow else "copy "
    prefix = "ref_" if borrow else ""
    return "".join(
        f"$" + prefix + f"{f} = {access}(((*_1) as {tag}).{n}: mir::"
        + ("CmpKind" if f == "kind" else "VReg") + "); "
        for n, f in enumerate(fields(tag))
    )


def signed(text, g, code, tag, side, end):
    data = match(code, extract(tag, False) + "$val = signed_i32(copy _3)" + CALL)
    name = NAME + f"::{{closure#{SIGNED[tag] + (side == 'lhs')}}}"
    args = [f for f in fields(tag) if f != side]
    capture = "".join("$p_" + f + " = &$" + f + "; " for f in args)
    capture += "$c = C { " + ", ".join(f"{f}: move $p_{f}" for f in args) + " }; "
    match(g[data["next"]].replace(closure_type(text, name), "C"), capture +
          "_0 = Option::<i32>::map::<mir::MInst, C>(move $val, move $c) -> [return: @end, unwind continue];",
          end=end, **data)
    unpack = "".join(
        f"$p_{f} = no_retag copy (_1.{n}: &mir::{'CmpKind' if f == 'kind' else 'VReg'}); "
        f"$v_{f} = copy (*$p_{f}); " for n, f in enumerate(args)
    )
    if tag.startswith("Cmp"):
        dst = "CmpImm" if tag == "Cmp" else "CmpImmSelect"
        tail = "" if tag == "Cmp" else ", true_val: move $v_true_val, false_val: move $v_false_val"
        match(blocks(text, name)["bb0"], unpack + "_0 = mir::MInst::" + dst +
              " { dst: move $v_dst, lhs: move $v_lhs, imm: copy _2, kind: move $v_kind" + tail + " }; return;")
        return None
    return match(blocks(text, name)["bb0"], unpack + "_0 = mir::MInst::%op { dst: move $v_dst, src: move $v_"
                 + args[1] + ", imm: copy _2 }; return;")["op"]


def from_mir(text):
    writeback(text)
    g = blocks(text, NAME)
    _, targets = dispatch(g["bb0"], "$disc = discriminant((*_1));")
    miss = targets[-1]
    end = match(g[miss], "_0 = Option::<mir::MInst>::None; goto -> @end;")["end"]
    match(g[end], "return;")
    result = {}
    tags = []
    for start in targets[:-1]:
        tag = re.search(r" as (\w+)\)\.0: mir::VReg", g[start])[1]
        tags.append(tag)
        for side in sides(tag):
            arg = "lhs" if side == "rhs" else "rhs"
            test = match(g[start], extract(tag, True) + "$p = &_2; "
                         "$flag = <mir::VReg as PartialEq>::eq(copy $ref_" + side + ", move $p)" + CALL)
            branch = match(g[test["next"]], BRANCH, flag=test["flag"])
            start = branch["no"]
            code = g[branch["yes"]]
            if tag in SIGNED:
                op = signed(text, g, code, tag, side, end)
                if op:
                    result[tag, side] = op
                continue
            if tag == "Mul":
                match(code, extract(tag, False) + "_0 = multiply_by_constant(copy $dst, copy $" + arg +
                      ", copy _3) -> [return: @end, unwind continue];", end=end)
                continue
            if tag in SHIFTS:
                guard = match(code, "$flag = Lt(copy _3, const 64_u64); " + BRANCH, no=miss)
                code = g[guard["yes"]]
            cast = "u32" if tag == "And32" else "u8" if tag in SHIFTS else None
            prefix = extract(tag, False) + (f"$v = copy _3 as {cast} (IntToInt); " if cast else "")
            imm = "move $v" if cast else "copy _3"
            op = match(code, prefix + "$i = mir::MInst::%op { dst: copy $dst, src: copy $" + arg +
                       ", imm: " + imm + " }; _0 = Option::<mir::MInst>::Some(move $i); goto -> @end;", end=end)
            result[tag, side] = op["op"]
        if start != miss:
            raise ValueError(f"unexpected alternative in {tag}")
    if sorted(tags) != sorted(TAGS):
        raise ValueError("wrong immediate rewrite set")
    return result


def emit(table):
    def arm(tag, side):
        if tag == "Mul":
            return "  | .wide .mul => multiply src v"
        op = table[tag, side]
        name = "." + op[0].lower() + op[1:]
        if tag in SHIFTS:
            input_op = "." + tag.lower()
            replacement = f"if v.toNat < 64 then some (.immediate .arm64 src ({name} (v.setWidth 8))) else none"
        else:
            input_op = ".narrow .and" if tag == "And32" else ".wide ." + tag.lower()
            if tag in SIGNED:
                replacement = f"(signed32 v).map fun k => .immediate .arm64 src ({name} k)"
            else:
                value = "(v.setWidth 32)" if tag == "And32" else "v"
                replacement = f"some (.immediate .arm64 src ({name} {value}))"
        return f"  | {input_op} => {replacement}"

    rows = "\n".join(arm(t, "rhs") for t in TAGS if not t.startswith("Cmp"))
    swapped = "\n".join(arm(t, "lhs") for t in TAGS if t in BOTH)
    return f"""
namespace Optimizer.Projected
open Mir Mir.Arithmetic MirDce

def rhsImmediate (src : Mir.Reg) (v : Word) : Binary → Option Expr
{rows}
  | _ => none

def lhsImmediate (src : Mir.Reg) (v : Word) : Binary → Option Expr
{swapped}
  | _ => none

def foldImmediate (constant : Mir.Reg) (v : Word) : Expr → Option Expr
  | .cmp k x y =>
    if y = constant then (signed32 v).map fun a => .cmpImm k x a else none
  | .binary op x y =>
    if y = constant then rhsImmediate x v op
    else if x = constant then lhsImmediate y v op else none
  | .cmpSelect k x z y n =>
    if z = constant then (signed32 v).map fun a => .cmpImmSelect k x a y n else none
  | _ => none

def swappable : Binary → Bool
  | .wide .add | .wide .and | .narrow .and | .wide .or | .wide .mul => true
  | _ => false

theorem rhs_immediate (src : Mir.Reg) (v : Word) (op : Binary) :
    rhsImmediate src v op = match op with
      | .wide .add => (signed32 v).map fun k => .immediate .arm64 src (.addImm k)
      | .wide .sub => (signed32 v).map fun k => .immediate .arm64 src (.subImm k)
      | .wide .and => some (.immediate .arm64 src (.andImm v))
      | .narrow .and => some (.immediate .arm64 src (.andImm32 (v.setWidth 32)))
      | .wide .or => some (.immediate .arm64 src (.orImm v))
      | .wide .mul => multiply src v
      | .shl => if v.toNat < 64 then some (.immediate .arm64 src (.shlImm (v.setWidth 8))) else none
      | .shr => if v.toNat < 64 then some (.immediate .arm64 src (.shrImm (v.setWidth 8))) else none
      | .sar => if v.toNat < 64 then some (.immediate .arm64 src (.sarImm (v.setWidth 8))) else none
      | _ => none := by
  cases op with
  | wide op | narrow op => cases op <;> rfl
  | _ => rfl

theorem lhs_immediate (src : Mir.Reg) (v : Word) (op : Binary) :
    lhsImmediate src v op = if swappable op then rhsImmediate src v op else none := by
  cases op with
  | wide op | narrow op => cases op <;> rfl
  | _ => rfl

#print axioms rhs_immediate
#print axioms lhs_immediate
end Optimizer.Projected
"""
