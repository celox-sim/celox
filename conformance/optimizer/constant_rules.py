"""AArch64 constant folding. Project binary arms with operand order and widths."""

import re

from dce_rules import CALL, EDGE
from typed_rules import blocks, closure_type, dispatch, find, match

MAP = "std::collections::BTreeMap::<mir::VReg, u64>"
GET = MAP + "::get::<mir::VReg>"
OPS = ("Add", "Sub", "Mul", "And", "Or", "Xor")
BINARY = tuple(op + suffix for op in OPS for suffix in ("", "32")) + ("Shl", "Shr")
UNARY = {"Mov": 0, "Mov32": 1, "BitNot": 10, "Neg": 11}
SYMBOL = {"&": "And", "|": "Or", "^": "Xor", "<<": "Shl", ">>": "Shr"}


def from_source(function, one, path):
    one(
        r"^fnconstants\(function:&MFunction\)->BTreeMap<VReg,u64>\{letmutconstants=BTreeMap::new\(\);"
        r"forblockin&function\.blocks\{forinstructionin&block\.insts\{ifletMInst::LoadImm\{dst,value\}"
        r"=instruction\{constants\.insert\(\*dst,\*value\);\}\}\}constants\}$",
        function(path, "constants"),
    )
    for width in (32, 64):
        name = "fold_binary32" if width == 32 else "fold_binary"
        arg = "*constants.get(&{})?" + ("asu32" if width == 32 else "")
        operands = f"operation({arg.format('lhs')},{arg.format('rhs')}"
        value = f"u64::from({operands},))," if width == 32 else operands + ")"
        expected = (
            f"fn{name}(constants:&BTreeMap<VReg,u64>,dst:VReg,lhs:VReg,rhs:VReg,"
            f"operation:implFn(u{width},u{width})->u{width},)->Option<(VReg,u64)>"
            f"{{Some((dst,{value}))}}"
        )
        one("^" + re.escape(expected) + "$", function(path, name))
    rows = one(
        r"^fnfold_constants\(function:&mutMFunction\)\{letmutknown=constants\(function\);letmutchanged=true;"
        r"whilechanged\{changed=false;forblockin&mutfunction\.blocks\{forinstructionin&mutblock\.insts\{"
        r"letfolded=match\*instruction\{MInst::Mov\{dst,src\}=>known\.get\(&src\)\.copied\(\)"
        r"\.map\(\|value\|\(dst,value\)\),MInst::Mov32\{dst,src\}=>known\.get\(&src\)\.copied\(\)"
        r"\.map\(\|value\|\(dst,u64::from\(valueasu32\)\)\),(.+)"
        r"MInst::BitNot\{dst,src\}=>\{known\.get\(&src\)\.copied\(\)\.map\(\|value\|\(dst,!value\)\)\}"
        r"MInst::Neg\{dst,src\}=>known\.get\(&src\)\.copied\(\)\.map\(\|value\|\(dst,value\.wrapping_neg\(\)\)\),"
        r"MInst::Cmp\{dst,lhs,rhs,kind,\}=>match\(known\.get\(&lhs\),known\.get\(&rhs\)\)\{"
        r"\(Some\(&left\),Some\(&right\)\)=>\{Some\(\(dst,u64::from\(compare\(kind,left,right\)\)\)\)\}"
        r"_=>None,\},_=>None,\};ifletSome\(\(dst,value\)\)=folded&&!matches!\(instruction,"
        r"MInst::LoadImm\{value:old,\.\.\}if\*old==value\)\{\*instruction=MInst::LoadImm\{dst,value\};"
        r"known\.insert\(dst,value\);changed=true;\}\}\}\}\}$",
        function(path, "fold_constants"),
    )
    ops = {}
    for row in rows.removeprefix("MInst::").split("MInst::"):
        tag, small, rhs = one(
            r"^(\w+)\{dst,lhs,rhs\}=>\{fold_binary(32)?\(&known,dst,lhs,rhs,(.+)\)\}$", row,
        )
        if tag in ops:
            raise ValueError(f"duplicate arithmetic operation {tag}")
        if rhs.startswith("u"):
            op = one("^u" + (small or "64") + r"::wrapping_(add|sub|mul)$", rhs).title()
        elif rhs.startswith("|left"):
            op = SYMBOL[one(r"^\|left,right\|left([&|^])right$", rhs)]
        else:
            op = SYMBOL[one(r"^\|value,count\|\{ifcount<64\{value(<<|>>)count\}else\{0\}\}$", rhs)]
        ops[tag] = op + small
    if set(ops) != set(BINARY):
        raise ValueError("missing binary constant-folding operation")
    return ops


def helper(text, small):
    ty = "u32" if small else "u64"
    g = blocks(text, "fold_binary32" if small else "fold_binary")

    def unwrap(lookup):
        opt = match(g[lookup["next"]], "$opt = <Option<&u64> as Try>::branch(move $get)" + EDGE, get=lookup["get"])
        use = match(
            g[opt["next"]], "$disc = discriminant($opt); switchInt(move $disc) -> "
            "[0: @hit, 1: @miss, otherwise: @bad];", opt=opt["opt"],
        )
        match(
            g[use["miss"]], "_0 = <Option<(mir::VReg, u64)> as FromResidual<Option<!>>>::"
            "from_residual(const Option::<!>::None)" + EDGE,
        )
        return opt["opt"], g[use["hit"]]

    def extract(operand):
        unpack = "$ref = copy (($opt as Continue).0: &u64); "
        value = "$v = copy (*$ref); " if small else ""
        cast = "move $v as u32 (IntToInt); " if small else "copy (*$ref); "
        return unpack + value + f"${operand} = " + cast

    lhs = match(g["bb0"], f"$fn = &_5; $x = &_3; $get = {GET}(copy _1, copy $x)" + EDGE)
    opt, left = unwrap(lhs)
    rhs = match(left, extract("left") + f"$y = &_4; $get = {GET}(copy _1, copy $y)" + EDGE, opt=opt)
    opt, right = unwrap(rhs)
    call = match(
        right, extract("right") + "$args = (move $left, move $right); "
        f"$res = <impl Fn({ty}, {ty}) -> {ty} as Fn<({ty}, {ty})>>::call(move $fn, move $args)" + EDGE,
        opt=opt, left=rhs["left"], fn=lhs["fn"],
    )
    if small:
        call = match(g[call["next"]], "$res = <u64 as From<u32>>::from(move $n)" + EDGE, n=call["res"])
    done = match(g[call["next"]], "$pair = (copy _2, move $res); "
                 "_0 = Option::<(mir::VReg, u64)>::Some(move $pair); drop(_5)" + CALL, res=call["res"])
    match(g[done["next"]], "return;")


def fields(tag, names):
    return "".join(
        f"${name} = copy (((*$inst) as {tag}).{index}: mir::{'CmpKind' if name == 'kind' else 'VReg'}); "
        for index, name in enumerate(names)
    )


def unary(text, g, code, tag, bound):
    lookup = match(code, fields(tag, ("dst", "src")) + "$m = &$known; $k = &$src; "
                   f"$v = {GET}(move $m, copy $k)" + EDGE, **bound)
    call = match(g[lookup["next"]], "$opt = Option::<&u64>::copied(move $v)" + EDGE, v=lookup["v"])
    name = f"fold_constants::{{closure#{UNARY[tag]}}}"
    store = match(
        g[call["next"]].replace(closure_type(text, name), "C"),
        "$d = &$dst; $c = C { dst: move $d }; "
        "$pair = Option::<u64>::map::<(mir::VReg, u64), C>(move $opt, move $c)" + EDGE,
        dst=lookup["dst"], opt=call["opt"], **bound,
    )
    match(g[store["next"]], "goto -> @join;", **bound)
    fn = blocks(text, name)
    head = "$p = no_retag copy (_1.0: &mir::VReg); $d = copy (*$p); "
    if tag == "Mov":
        match(fn["bb0"], head + "_0 = (move $d, copy _2); return;")
    elif tag == "BitNot":
        match(fn["bb0"], head + "$v = Not(copy _2); _0 = (move $d, move $v); return;")
    else:
        action = ("$n = copy _2 as u32 (IntToInt); $v = <u64 as From<u32>>::from(move $n)"
                  if tag == "Mov32" else "$v = core::num::<impl u64>::wrapping_neg(copy _2)")
        val = match(fn["bb0"], head + action + CALL)
        match(fn[val["next"]], "_0 = (move $d, move $v); return;", **val)


def pair(text, g, code, tag, bound):
    small = "32" if "fold_binary32::" in code else ""
    ty = "u32" if small else "u64"
    start = fields(tag, ("dst", "x", "y")) + f"$p = &$known; $pair = fold_binary{small}::<"
    args = "(copy $p, copy $dst, copy $x, copy $y, "
    if "wrapping_" in code:
        method = f"core::num::<impl {ty}>::wrapping_%operation"
        call = match(
            code, start + f"fn({ty}, {ty}) -> {ty} {{" + method + "}>" + args + method + ")" + EDGE, **bound,
        )
        op = call["operation"].title()
    else:
        name = f"fold_constants::{{closure#{BINARY.index(tag) - 4}}}"
        call = match(
            code.replace(closure_type(text, name), "C"),
            start + "C>" + args + "const ZeroSized: C)" + EDGE, **bound,
        )
        fn = blocks(text, name)
        if tag in ("Shl", "Shr"):
            jump = match(fn["bb0"], "$b = Lt(copy _3, const 64_u64); "
                         "switchInt(move $b) -> [0: @zero, otherwise: @check];")
            end = match(fn[jump["zero"]], "_0 = const 0_u64; goto -> @end;")
            side = "left" if tag == "Shl" else "right"
            check = match(
                fn[jump["check"]], "$b = Lt(copy _3, const 64_u64); "
                'assert(move $b, "attempt to shift ' + side + ' by \x60{}\x60, which would overflow", copy _3) '
                "-> [success: @ok, unwind continue];",
            )
            op = match(fn[check["ok"]], "_0 = %op(copy _2, copy _3); goto -> @end;", **end)["op"]
            match(fn[end["end"]], "return;")
        else:
            op = match(fn["bb0"], "_0 = Bit%op(copy _2, copy _3); return;")["op"]
    match(g[call["next"]], "goto -> @join;", **bound)
    return op + small


def comparison(g, code, bound):
    left = match(
        code, fields("Cmp", ("dst", "x", "y", "kind")) + "$m = &$known; $k = &$x; "
        f"$left = {GET}(move $m, copy $k)" + EDGE, **bound,
    )
    right = match(
        g[left["next"]], f"$m = &$known; $k = &$y; $right = {GET}(move $m, copy $k)" + EDGE,
        known=bound["known"], y=left["y"],
    )
    start = match(
        g[right["next"]], "$args = (move $left, move $right); "
        "$d = discriminant(($args.0: std::option::Option<&u64>)); "
        "switchInt(move $d) -> [1: @use, 0: @miss, otherwise: @bad];",
        left=left["left"], right=right["right"],
    )
    check = match(g[start["use"]], "$tag = discriminant(($args.1: std::option::Option<&u64>)); "
                  "switchInt(move $tag) -> [1: @both, 0: @miss, otherwise: @bad];", **start)
    match(g[start["miss"]], "$pair = Option::<(mir::VReg, u64)>::None; goto -> @join;", **bound)
    call = match(
        g[check["both"]],
        "$a = no_retag copy ((($args.0: std::option::Option<&u64>) as Some).0: &u64); $x = copy (*$a); "
        "$b = no_retag copy ((($args.1: std::option::Option<&u64>) as Some).0: &u64); $y = copy (*$b); "
        "$flag = compare(copy $kind, copy $x, copy $y)" + EDGE, args=start["args"], kind=left["kind"],
    )
    val = match(g[call["next"]], "$v = <u64 as From<bool>>::from(move $flag)" + EDGE, flag=call["flag"])
    match(g[val["next"]], "$p = (copy $dst, move $v); "
          "$pair = Option::<(mir::VReg, u64)>::Some(move $p); goto -> @join;",
          dst=left["dst"], v=val["v"], **bound)


def writeback(g, bound):
    end = match(
        g[bound["join"]], "$d = discriminant($pair); "
        "switchInt(move $d) -> [1: @some, 0: @next, otherwise: @bad];", **bound,
    )
    pair = "(($pair as Some).0: (mir::VReg, u64))"
    extract = match(
        g[end["some"]], f"$dst = copy ({pair}.0: mir::VReg); $v = copy ({pair}.1: u64); "
        "$tag = discriminant((*$inst)); switchInt(move $tag) -> [%lit: @old, otherwise: @fresh];", **bound,
    )
    check = match(g[extract["fresh"]], "$flag = const false; goto -> @check;")
    guard = match(g[check["check"]], "switchInt(move $flag) -> [0: @write, otherwise: @next];", **end, **check)
    build = match(
        g[guard["write"]], "$new = mir::MInst::LoadImm { dst: copy $dst, value: copy $v }; "
        "drop((*$inst))" + EDGE, **extract, **bound,
    )
    insert = match(
        g[build["next"]], "(*$inst) = move $new; $m = &mut $known; "
        f"$prev = {MAP}::insert(move $m, copy $dst, copy $v)" + EDGE,
        **bound, **extract, new=build["new"],
    )
    match(g[insert["next"]], "$changed = const true; goto -> @next;", **end)


def from_mir(text):
    helper(text, False)
    helper(text, True)
    init = blocks(text, "constants")
    seed = match(init["bb0"], f"$map = {MAP}::new()" + CALL)
    match(find(init, "as LoadImm).0"), "$a = &(((*$inst) as LoadImm).0: mir::VReg); "
          "$b = &(((*$inst) as LoadImm).1: u64); $m = &mut $map; $d = copy (*$a); $v = copy (*$b); "
          f"$old = {MAP}::insert(move $m, move $d, move $v)" + EDGE, map=seed["map"])
    g = blocks(text, "fold_constants")
    start = match(g["bb0"], "$p = &(*_1); $known = constants(move $p)" + CALL)
    sites = [v for v in g.values() if "&mut mir::MInst); " in v and "discriminant((*" in v]
    (site,) = sites
    picker, targets = dispatch(
        site, "$inst = move (($it as Some).0: &mut mir::MInst); $disc = discriminant((*$inst));"
    )
    miss = match(g[targets[-1]], "$pair = Option::<(mir::VReg, u64)>::None; goto -> @join;")
    bound = dict(miss, known=start["known"], inst=picker["inst"])
    arms = {}
    for label in targets[:-1]:
        code = g[label]
        tag = re.search(r" as (\w+)\)\.0: mir::VReg", code)[1]
        if tag in arms:
            raise ValueError(f"repeated MIR arm for {tag}")
        arms[tag] = code
    if set(arms) != set(BINARY) | set(UNARY) | {"Cmp"}:
        raise ValueError("unsupported constant fold")
    for tag in UNARY:
        unary(text, g, arms[tag], tag, bound)
    comparison(g, arms["Cmp"], bound)
    writeback(g, bound)
    return {tag: pair(text, g, arms[tag], tag, bound) for tag in BINARY}


def opcode(tag):
    if tag in ("Shl", "Shr", "Sar"):
        return "." + tag.lower()
    if tag.endswith("32"):
        return ".narrow ." + tag[:-2].lower()
    return ".wide ." + tag.lower()


def emit(ops):
    def rhs(tag):
        if tag in ("Shl", "Shr"):
            op = {"Shl": "<<<", "Shr": ">>>"}[tag]
            return f"if y.toNat < 64 then x {op} y.toNat else 0"
        if tag.endswith("32"):
            return f"(operate .{tag[:-2].lower()} (x.setWidth 32) (y.setWidth 32)).setWidth 64"
        return f"operate .{tag.lower()} x y"

    rows = "\n".join(f"  | {opcode(tag)} => some ({rhs(ops[tag])})" for tag in BINARY)
    return f"""
namespace Optimizer.Projected
open Mir Mir.Arithmetic MirDce

def foldPair (x y : Word) : Binary → Option Word
{rows}
  | .sar => none

def foldConstant (known : Mir.Reg → Option Word) : Expr → Option Word
  | .immediate _ x .mov => known x
  | .immediate _ x .mov32 => (known x).map fun v => (v.setWidth 32).setWidth 64
  | .unary true x => (known x).map (fun v => ~~~v)
  | .unary false x => (known x).map (fun v => -v)
  | .binary op x y => (known x).bind fun l => (known y).bind fun r => foldPair l r op
  | .cmp k x y => (known x).bind fun l => (known y).map fun r => flag (compares l r k)
  | _ => none

theorem fold_pair (x y : Word) (op : Binary) :
    foldPair x y op = if op = .sar then none else some (binary op x y) := by
  cases op with
  | wide op | narrow op => cases op <;> rfl
  | shl =>
    simp only [foldPair, binary, reduceCtorEq, ↓reduceIte]
    split
    · rfl
    · rw [BitVec.shiftLeft_eq_zero (by omega : 64 ≤ y.toNat)]; rfl
  | shr =>
    simp only [foldPair, binary, reduceCtorEq, ↓reduceIte]
    split
    · rfl
    · rw [BitVec.ushiftRight_eq_zero (by omega : 64 ≤ y.toNat)]; rfl
  | sar => rfl

#print axioms fold_pair
end Optimizer.Projected
"""
