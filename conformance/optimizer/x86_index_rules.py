"""Read x86-64 indexed loads. Both lookups use the current index local."""

from dce_rules import BRANCH, CALL, EDGE
from typed_rules import blocks, find, match, unique

NAME = "mir_opt::fold_indexed_load_addresses"
REG = "native::mir::VReg"
MAP = "std::collections::HashMap::<" + REG + ", %s, BuildHasherDefault<FxHasher>>::"


def from_source(function, one, path):
    return one(
        r"^fnfold_indexed_load_addresses\(func:&mutMFunction\)\{letmutuse_counts=HashMap::<VReg,usize>::default\(\);"
        r"forblockin&func\.blocks\{forphiin&block\.phis\{for\(_,source\)in&phi\.sources\{"
        r"\*use_counts\.entry\(\*source\)\.or_default\(\)\+=1;\}\}"
        r"forinstin&block\.insts\{forsourceininst\.uses\(\)\{\*use_counts\.entry\(source\)"
        r"\.or_default\(\)\+=1;\}\}\}"
        r"forblockin&mutfunc\.blocks\{letmutshifts=HashMap::<VReg,\(VReg,u8\)>::default\(\);"
        r"letmutdisplacements=HashMap::<VReg,\(VReg,i32\)>::default\(\);forinstin&mutblock\.insts\{"
        r"ifletMInst::AddImm\{dst,src,imm\}=inst\{displacements\.insert\(\*dst,\(\*src,\*imm\)\);continue;\}"
        r"ifletMInst::ShlImm\{dst,src,imm\}=inst\{if\((\d+)\.\.=(\d+)\)\.contains\(imm\)\{"
        r"shifts\.insert\(\*dst,\(\*src,\*imm\)\);\}continue;\}"
        r"letMInst::LoadIndexed\{base,offset,index,scale,\.\.\}=instelse\{continue;\};"
        r"ifuse_counts\.get\(index\)\.copied\(\)==Some\((\d+)\)"
        r"&&letSome\(&\(source,displacement\)\)=displacements\.get\(index\)"
        r"&&letSome\(displacement\)=displacement\.checked_(mul|add)\(i32::from\(\*scale\)\)"
        r"&&letSome\(adjusted\)=offset\.checked_(add|sub)\(displacement\)"
        r"&&same_address_base\(func\.frame_window,\*base,\*offset,adjusted\)\{\*index=source;\*offset=adjusted;\}"
        r"if\*scale!=(\d+)\|\|use_counts\.get\(index\)\.copied\(\)!=Some\((\d+)\)\{continue;\}"
        r"letSome\(\(unscaled,shift\)\)=shifts\.get\(index\)\.copied\(\)else\{continue;\};"
        r"\*index=unscaled;\*scale=(\d+)<<shift;\}\}\}$",
        function(path, "fold_indexed_load_addresses"))


def register(g, op, ty, label, inst, again):
    read = (f"$d = &mut (((*$i) as {op}).0: {REG}); $s = &mut (((*$i) as {op}).1: {REG}); "
            f"$k = &mut (((*$i) as {op}).2: {ty}); ")
    if op == "ShlImm":
        guard = match(g[label], read + "$p = const native::" + NAME + "::promoted[2]; $q = &(*$k); "
                      "$flag = std::ops::RangeInclusive::<u8>::contains::<u8>(move $p, move $q)" + EDGE, i=inst)
        label = match(g[guard["next"]], BRANCH, flag=guard["flag"], no=again)["yes"]
        read, bound = "", {k: guard[k] for k in ("d", "s", "k")}
    else:
        bound = {"i": inst}
    call = match(g[label], read + "$p = &mut $table; $a = copy (*$d); $b = copy (*$s); $n = copy (*$k); "
                 "$v = (move $b, move $n); $unit = " + MAP % f"({REG}, {ty})" +
                 "insert(move $p, move $a, move $v)" + EDGE, **bound)
    match(g[call["next"]], "goto -> @again;", again=again)
    return call["table"]


def uses(text, g, label, prefix, bound, skip, first):
    get = match(g[label], prefix + "$p = &$uses; $q = &(*$index); $v = " +
                MAP % "usize" + f"get::<{REG}>(move $p, move $q)" + EDGE, **bound)
    copy = match(g[get["next"]], "$u = Option::<&usize>::copied(move $v)" + EDGE, v=get["v"])
    ref = NAME + f"::promoted[{int(first)}]"
    test = match(g[copy["next"]], f"$p = &$u; $k = const native::{ref}; "
                 f"$flag = <Option<usize> as PartialEq>::{'eq' if first else 'ne'}(move $p, move $k)" + EDGE,
                 u=copy["u"])
    arm = match(g[test["next"]], BRANCH, flag=test["flag"])
    if arm["no" if first else "yes"] != skip:
        raise ValueError("incorrect handling of a nonunique index")
    count = match(blocks(text,ref,const=True)["bb0"], "$p = Option::<usize>::Some(const %n); _0 = &$p; return;")
    return get, arm["yes" if first else "no"], count["n"].removesuffix("_usize")


def some(g, opt, skip):
    return match(g[opt["next"]], "$d = discriminant($v); switchInt(move $d) -> [1: @ok, 0: @skip, otherwise: @bad];",
                 v=opt["v"], skip=skip)["ok"]


def lookup(g, label, table, index, ty):
    return match(g[label], "$p = &$table; $q = &(*$i); $v = " + MAP % f"({REG}, {ty})" +
                 f"get::<{REG}>(move $p, move $q)" + EDGE, table=table, i=index)


def adjust(g, label, table, v, skip):
    value = lookup(g, label, table, v["index"], "i32")
    pair = f"(($v as Some).0: &({REG}, i32))"
    cast = match(g[some(g, value, skip)], f"$p = no_retag copy {pair}; $src = copy ((*$p).0: {REG}); "
                 f"$q = no_retag copy {pair}; $k = copy ((*$q).1: i32); $s = copy (*$scale); "
                 "$a = <i32 as From<u8>>::from(move $s)" + EDGE, v=value["v"], scale=v["scale"])
    mul = match(g[cast["next"]], "$v = core::num::<impl i32>::%op(copy $k, move $a)" + EDGE, k=cast["k"], a=cast["a"])
    add = match(g[some(g, mul, skip)], "$b = copy (($val as Some).0: i32); $a = copy (*$off); "
                "$v = core::num::<impl i32>::%op(move $a, copy $b)" + EDGE, val=mul["v"], off=v["off"])
    guard = match(g[some(g, add, skip)], "$off2 = copy (($v as Some).0: i32); "
                  "$w = copy ((*_1).8: std::option::Option<native::function_unit::FrameWindow>); "
                  "$b = copy (*$base); $a = copy (*$off); "
                  "$flag = mir_opt::same_address_base(move $w, move $b, move $a, copy $off2)" + EDGE,
                  v=add["v"], base=v["base"], off=v["off"])
    arm = match(g[guard["next"]], BRANCH, flag=guard["flag"], no=skip)
    match(g[arm["yes"]], "(*$i) = copy $src; (*$off) = copy $off2; goto -> @skip;",
          i=v["index"], src=cast["src"], off=v["off"], off2=guard["off2"], skip=skip)
    return mul["op"].removeprefix("checked_"), add["op"].removeprefix("checked_")


def from_mir(text):
    g = blocks(text, NAME)
    add = match(find(g, "59: bb"), "$i = move (($v as Some).0: &mut native::mir::MInst); $d = discriminant((*$i)); "
                "switchInt(move $d) -> [59: @save, otherwise: @next];")
    shift = match(g[add["next"]], "$d = discriminant((*$i)); switchInt(move $d) -> [57: @save, otherwise: @next];",
                  i=add["i"])
    load = match(g[shift["next"]], "$d = discriminant((*$i)); switchInt(move $d) -> [17: @edit, otherwise: @again];",
                 i=add["i"])
    offsets = register(g, "AddImm", "i32", add["save"], add["i"], load["again"])
    powers = register(g, "ShlImm", "u8", shift["save"], add["i"], load["again"])
    window = blocks(text, NAME + "::promoted[2]", const=True)
    bounds = match(window["bb0"], "$r = std::ops::RangeInclusive::<u8>::new(const %lo, const %hi)" + CALL)
    match(window[bounds["next"]], "_0 = &$r; return;", r=bounds["r"])
    scale_key = unique((k for k, s in g.items() if "Ne(move" in s and "_u8)" in s), "scale test")
    decl = ("$base = &mut (((*$i) as LoadIndexed).1: native::mir::BaseReg); "
            "$off = &mut (((*$i) as LoadIndexed).2: i32); $index = &mut (((*$i) as LoadIndexed).3: "
            + REG + "); $scale = &mut (((*$i) as LoadIndexed).4: u8); ")
    v, label, uses1 = uses(text, g, load["edit"], decl, {"i": add["i"]}, scale_key, True)
    ops = adjust(g, label, offsets, v, scale_key)
    flag = match(g[scale_key], "$s = copy (*$scale); $flag = Ne(move $s, const %k); " + BRANCH,
                 scale=v["scale"], yes=load["again"])
    _, label, uses2 = uses(text, g, flag["no"], "", {"uses": v["uses"], "index": v["index"]}, load["again"], False)
    value = lookup(g, label, powers, v["index"], "u8")
    copy = match(g[value["next"]], f"$v = Option::<&({REG}, u8)>::copied(move $old)" + EDGE, old=value["v"])
    pair = f"(($v as Some).0: ({REG}, u8))"
    save = match(g[some(g, copy, load["again"])], f"$src = copy ({pair}.0: {REG}); $n = copy ({pair}.1: u8); "
                 '(*$i) = copy $src; $ok = Lt(copy $n, const 8_u8); '
                 'assert(move $ok, "attempt to shift left by `{}`, which would overflow", copy $n) -> '
                 '[success: @next, unwind: @cleanup];', v=copy["v"], i=v["index"])
    shl = match(g[save["next"]], "(*$scale) = Shl(const %k, copy $n); goto -> @again;",
                scale=v["scale"], n=save["n"], again=load["again"])
    return (bounds["lo"].removesuffix("_u8"), bounds["hi"].removesuffix("_u8"), uses1,
            *ops, flag["k"].removesuffix("_u8"), uses2, shl["k"].removesuffix("_u8"))


def emit(rules):
    lo, hi, uses1, mul, add, scale, uses2, base = rules
    factor = {"mul": "*", "add": "+"}[mul]
    combine = {"add": "+", "sub": "-"}[add]
    return f"""
namespace Optimizer.Projected

def recordShift (k : Nat) := decide ({lo} ≤ k ∧ k ≤ {hi})
def xScale (k : Nat) := ({base} * 2 ^ k) % 256
def xCanScale (s n : Nat) := decide (s = {scale} ∧ n = {uses2})
def signedOffset (v : Int) := decide (-2147483648 ≤ v ∧ v ≤ 2147483647)
def xDisp (n : Nat) (off d s : Int) : Option Int :=
  let p := d {factor} s
  let q := off {combine} p
  if n = {uses1} ∧ signedOffset p ∧ signedOffset q then some q else none

theorem record_shift (k : Nat) : recordShift k = decide (1 ≤ k ∧ k ≤ 3) := by rfl
theorem x_scale (k : Nat) : xScale k = (1 * 2 ^ k) % 256 := by rfl
theorem x_can_scale (s n : Nat) : xCanScale s n = decide (s = 1 ∧ n = 1) := by rfl
theorem x_disp (n : Nat) (off d s : Int) : xDisp n off d s =
    if n = 1 ∧ signedOffset (d * s) ∧ signedOffset (off + d * s) then some (off + d * s)
    else none := by rfl

#print axioms record_shift
#print axioms x_scale
#print axioms x_can_scale
#print axioms x_disp
end Optimizer.Projected
"""
