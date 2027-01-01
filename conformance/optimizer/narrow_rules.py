"""Project size selection, offset adjustment and the only-use gate of AArch64 loads."""

from arithmetic_rules import OPS, LEAN
from arm_memory_rules import checked
from dce_rules import BRANCH, CALL, EDGE
from typed_rules import blocks, closure_type, find, match

NAME = "narrow_masked_loads"


def from_source(function, one, path):
    return one(
        r"^fnnarrow_masked_loads\(function:&mutMFunction\)\{"
        r"letmutuses=HashMap::<VReg,usize>::default\(\);forblockin&function\.blocks\{"
        r"forphiin&block\.phis\{for&\(_,source\)in&phi\.sources\{"
        r"\*uses\.entry\(source\)\.or_default\(\)\+=1;\}\}"
        r"forinstin&block\.insts\{forsourceininst\.uses\(\)\{"
        r"\*uses\.entry\(source\)\.or_default\(\)\+=1;\}\}\}"
        r"forblockin&mutfunction\.blocks\{letmutloads=HashMap::default\(\);forindexin0\.\.block\.insts\.len\(\)\{"
        r"let\(source,lsb,width\)=matchblock\.insts\[index\]\{"
        r"MInst::Load\{dst,base:BaseReg::SimState,\.\.\}\|MInst::LoadIndexed\{dst,base:BaseReg::SimState,\.\.\}=>"
        r"\{loads\.insert\(dst,index\);continue;\}MInst::BitExtract\{src,lsb,width,\.\.\}=>\(src,lsb,width\),"
        r"MInst::AndImm\{src,imm,\.\.\}=>\(src,0,\(64-imm\.leading_zeros\(\)\)asu8\),"
        r"MInst::AndImm32\{src,imm,\.\.\}=>\(src,0,\(32-imm\.leading_zeros\(\)\)asu8\),_=>continue,\};"
        r"ifuses\.get\(&source\)!=Some\(&(\d+)\)\|\|width==(\d+)\{continue;\}"
        r"letSome\(&load_index\)=loads\.get\(&source\)else\{continue;\};"
        r"letbyte_delta=lsb/8;letremaining_lsb=lsb%8;"
        r"letSome\(new_size\)=\[OpSize::S8,OpSize::S16,OpSize::S32,OpSize::S64\]\.into_iter\(\)"
        r"\.find\(\|size\|remaining_lsb\+width([<>]=?)size\.bytes\(\)\*8\)else\{continue;\};"
        r"let\(offset,size\)=match&mutblock\.insts\[load_index\]\{MInst::Load\{offset,size,\.\.\}"
        r"\|MInst::LoadIndexed\{offset,size,\.\.\}=>\{\(offset,size\)\}_=>unreachable!\(\),\};"
        r"ifbyte_delta\+new_size\.bytes\(\)([<>]=?)size\.bytes\(\)\{continue;\}"
        r"letSome\(new_offset\)=offset\.checked_add\(i32::from\(byte_delta\)\)else\{continue;\};"
        r"\*offset=new_offset;\*size=new_size;"
        r"ifletMInst::BitExtract\{lsb,\.\.\}=&mutblock\.insts\[index\]\{\*lsb=(remaining_lsb|byte_delta);\}"
        r"\}\}\}$",
        function(path, NAME, numeric_division=True),
    )


def fitting(text):
    g = blocks(text, NAME + "::{closure#0}")
    arg = match(g["bb0"], "$p = no_retag copy ((*_1).0: &u8); $x = copy (*$p); "
                "$q = no_retag copy ((*_1).1: &u8); $y = copy (*$q); " +
                checked("Add", "+", "move $x", "copy $y", "continue", final="move $y"))
    size = match(g[arg["next"]], "$l = move ($pair.0: u8); $s = copy (*_2); "
                 "$x = mir::OpSize::bytes(move $s)" + CALL, pair=arg["pair"])
    mul = match(g[size["next"]], checked("Mul", "*", "move $x", "const 8_u8", "continue"), x=size["x"])
    return OPS[match(g[mul["next"]], "$r = move ($pair.0: u8); _0 = %op(move $l, move $r); return;",
                     pair=mul["pair"], l=size["l"])["op"]]


LOOKUP = ("std::collections::HashMap::<mir::VReg, usize, BuildHasherDefault<FxHasher>>::"
          "get::<mir::VReg>(move $p, copy $q)")


def adjustment(g, arg, find_size):
    opt = match(g[find_size["next"]], "$d = discriminant($opt); switchInt(move $d) -> "
                "[1: @ok, 0: @miss, otherwise: @bad];", opt=find_size["opt"])
    value = match(g[opt["ok"]], "$sz = copy (($opt as Some).0: mir::OpSize); drop($it)" + EDGE,
                  opt=find_size["opt"], it=find_size["it"])
    match(g[opt["miss"]], "drop($it) -> [return: @again, unwind: @cleanup];", **arg, it=find_size["it"])
    edit = ("$v = &mut ((*$b).2: std::vec::Vec<mir::MInst>); $w = "
            "<Vec<mir::MInst> as IndexMut<usize>>::index_mut(move $v, copy $idx)")
    load = match(g[value["next"]], edit + EDGE, idx=arg["load"], b=arg["b"])
    kind = match(g[load["next"]], "$d = discriminant((*$w)); switchInt(move $d) -> "
                 "[10: @fixed, 15: @indexed, otherwise: @panic];", w=load["w"])
    dest = {}
    for name, key, field in [("Load", "fixed", 3), ("LoadIndexed", "indexed", 5)]:
        dest.update(match(g[kind[key]], f"$x = &mut (((*$w) as {name}).2: i32); "
                          f"$y = &mut (((*$w) as {name}).{field}: mir::OpSize); goto -> @next;",
                          w=load["w"], **dest))
    amount = match(g[dest["next"]], "$a = move $x; $b = move $y; $p = (move $a, move $b); "
                   "$off = move ($p.0: &mut i32); $size = move ($p.1: &mut mir::OpSize); "
                   "$bytes = mir::OpSize::bytes(copy $sz)" + EDGE, x=dest["x"], y=dest["y"], sz=value["sz"])
    plus = match(g[amount["next"]], checked("Add", "+", "copy $x", "copy $y", final="move $y"),
                 x=arg["delta"], y=amount["bytes"])
    size = match(g[plus["next"]], "$n = move ($pair.0: u8); $s = copy (*$size); "
                 "$bytes = mir::OpSize::bytes(move $s)" + EDGE, pair=plus["pair"], size=amount["size"])
    check = match(g[size["next"]], "$flag = %op(move $n, move $bytes); " + BRANCH,
                  n=size["n"], bytes=size["bytes"], yes=arg["again"])
    cast = match(g[check["no"]], "$x = copy (*$off); $y = <i32 as From<u8>>::from(copy $delta)" + EDGE,
                 off=amount["off"], delta=arg["delta"])
    addr = match(g[cast["next"]], "$opt = core::num::<impl i32>::checked_add(move $x, move $y)" + EDGE,
                 x=cast["x"], y=cast["y"])
    guard = match(g[addr["next"]], "$d = discriminant($opt); switchInt(move $d) -> "
                  "[1: @ok, 0: @again, otherwise: @bad];", opt=addr["opt"], again=arg["again"])
    done = match(g[guard["ok"]], "$v2 = copy (($opt as Some).0: i32); (*$off) = copy $v2; (*$size) = copy $sz; "
                 + edit + EDGE, opt=addr["opt"], off=amount["off"], size=amount["size"], sz=value["sz"],
                 idx=arg["idx"], b=arg["b"])
    cond = match(g[done["next"]], "$d = discriminant((*$w)); switchInt(move $d) -> [5: @adjust, otherwise: @again];",
                 w=done["w"], again=arg["again"])
    adjusted = match(g[cond["adjust"]], "$lsb = &mut (((*$w) as BitExtract).2: u8); (*$lsb) = copy $src; goto -> @again;",
                     w=done["w"], again=arg["again"])
    return OPS[check["op"]], {arg["rem"]: "remaining_lsb", arg["delta"]: "byte_delta"}[adjusted["src"]]


def targets(g):
    table = match(g["bb0"], "$uses = <std::collections::HashMap<mir::VReg, usize, BuildHasherDefault<FxHasher>> "
                  "as Default>::default()" + CALL)
    arm = match(find(g, "46: bb"),
                "$d = discriminant((*$inst)); switchInt(move $d) -> "
                "[5: @slice, 10: @fixed, 15: @indexed, 45: @mask, 46: @mask32, otherwise: @again];")
    pos = match(find(g, " as Index<usize>>::index("), "$idx = copy (($v as Some).0: usize); "
                "$p = &((*$b).2: std::vec::Vec<mir::MInst>); $inst = <Vec<mir::MInst> as Index<usize>>::"
                "index(move $p, copy $idx)" + EDGE, inst=arm["inst"])
    load = {}
    for key, op in (("fixed", "Load"), ("indexed", "LoadIndexed")):
        branch = match(g[arm[key]], f"$d = discriminant((((*$inst) as {op}).1: mir::BaseReg)); "
                       "switchInt(move $d) -> [0: @ok, 1: @again, otherwise: @bad];", inst=arm["inst"], again=arm["again"])
        load.update(match(g[branch["ok"]], f"$x = copy (((*$inst) as {op}).0: mir::VReg); goto -> @insert;",
                          inst=arm["inst"], **load))
    save = match(g[load["insert"]], "$p = &mut $loads; $y = copy $x; $ret = "
                 "std::collections::HashMap::<mir::VReg, usize, BuildHasherDefault<FxHasher>>::"
                 "insert(move $p, move $y, copy $idx)" + EDGE, x=load["x"], idx=pos["idx"])
    match(g[save["next"]], "goto -> @again;", again=arm["again"])
    field = match(g[arm["slice"]], "$s = copy (((*$inst) as BitExtract).1: mir::VReg); "
                  "$l = copy (((*$inst) as BitExtract).2: u8); $w = copy (((*$inst) as BitExtract).3: u8); "
                  "$t = (copy $s, copy $l, copy $w); goto -> @use;", inst=arm["inst"])
    for tag, key, bits in (("AndImm", "mask", 64), ("AndImm32", "mask32", 32)):
        mask = match(g[arm[key]], f"$s = copy (((*$inst) as {tag}).1: mir::VReg); "
                     f"$k = copy (((*$inst) as {tag}).2: u{bits}); "
                     f"$z = core::num::<impl u{bits}>::leading_zeros(copy $k)" + EDGE, inst=arm["inst"])
        sub = match(g[mask["next"]], f"$pair = SubWithOverflow(const {bits}_u32, copy $z); "
                    'assert(!move ($pair.1: bool), "attempt to compute `{} - {}`, which would overflow", '
                    f"const {bits}_u32, move $z) -> [success: @next, unwind: @cleanup];", z=mask["z"])
        match(g[sub["next"]], "$n = move ($pair.0: u32); $w = move $n as u8 (IntToInt); "
              "$t = (copy $s, const 0_u8, move $w); goto -> @use;", pair=sub["pair"], s=mask["s"],
              t=field["t"], use=field["use"])
    read = match(g[field["use"]], "$src = copy ($t.0: mir::VReg); $lsb = copy ($t.1: u8); "
                 "$width = copy ($t.2: u8); $p = &$uses; $q = &$src; $hits = " + LOOKUP + EDGE,
                 uses=table["uses"], t=field["t"])
    cmp = match(g[read["next"]], "$p = &$hits; $k = const mir_opt::memory::narrow_masked_loads::promoted[0]; "
                "$flag = <Option<&usize> as PartialEq>::ne(move $p, move $k)" + EDGE, hits=read["hits"])
    reject = match(g[cmp["next"]], BRANCH, flag=cmp["flag"], yes=arm["again"])
    test = match(g[reject["no"]], "$flag = Eq(copy $width, const %zero); " + BRANCH,
                 width=read["width"], yes=arm["again"])
    get = match(g[test["no"]], "$p = &$loads; $q = &$src; $opt = " + LOOKUP + EDGE,
                loads=save["loads"], src=read["src"])
    some = match(g[get["next"]], "$tag = discriminant($opt); switchInt(move $tag) -> [1: @ok, 0: @again, otherwise: @bad];",
                 opt=get["opt"], again=arm["again"])
    return dict(b=pos["b"], idx=pos["idx"], again=arm["again"], lsb=read["lsb"], width=read["width"],
                opt=get["opt"], ok=some["ok"], zero=test["zero"].removesuffix("_u8"))


def from_mir(text):
    g = blocks(text, NAME)
    arg = targets(g)
    number = match(blocks(text, NAME + "::promoted[0]", const=True)["bb0"], "$a = const %n; "
                   "$b = &$a; $c = &(*$b); $d = Option::<&usize>::Some(move $c); _0 = &$d; return;")
    take = match(g[arg["ok"]], "$p = no_retag copy (($opt as Some).0: &usize); $load = copy (*$p); "
                 '$test = Eq(const 8_u8, const 0_u8); assert(!move $test, "attempt to divide `{}` by zero", '
                 'copy $lsb) -> [success: @next, unwind: @cleanup];', **arg)
    div = match(g[take["next"]], "$delta = Div(copy $lsb, const 8_u8); $test = Eq(const 8_u8, const 0_u8); "
                'assert(!move $test, "attempt to calculate the remainder of `{}` with a divisor of zero", '
                'copy $lsb) -> [success: @next, unwind: @cleanup];', lsb=arg["lsb"])
    sizes = match(g[div["next"]], "$rem = Rem(copy $lsb, const 8_u8); $a = mir::OpSize::S8; $b = mir::OpSize::S16; "
                  "$c = mir::OpSize::S32; $d = mir::OpSize::S64; $list = [move $a, move $b, move $c, move $d]; "
                  "$it = <[mir::OpSize; 4] as IntoIterator>::into_iter(move $list)" + EDGE, lsb=arg["lsb"])
    name = closure_type(text, NAME + "::{closure#0}")
    found = match(g[sizes["next"]].replace(name, "C"), "$ptr = &mut $it; $p = &$rem; $q = &$width; "
                  "$f = C { remaining_lsb: move $p, width: move $q }; "
                  "$opt = <std::array::IntoIter<mir::OpSize, 4> as Iterator>::find::<C>(move $ptr, move $f)"
                  + EDGE, width=arg["width"], it=sizes["it"], rem=sizes["rem"])
    arg.update(rem=sizes["rem"], delta=div["delta"], load=take["load"])
    found["it"] = sizes["it"]
    return number["n"].removesuffix("_usize"), arg["zero"], fitting(text), *adjustment(g, arg, found)


def emit(rules):
    count, zero, fit, beyond, adjusted = rules
    rem = "lsb % 8" if adjusted == "remaining_lsb" else "lsb / 8"
    return f"""
namespace Optimizer.Projected

def armUnique (uses width : Nat) := decide (uses = {count} ∧ width ≠ {zero})
def armFits (lsb width bytes : Nat) := decide (lsb % 8 + width {LEAN[fit]} bytes * 8)
def armWithin (lsb fresh old : Nat) := decide (¬lsb / 8 + fresh {LEAN[beyond]} old)
def armAdjust (lsb : Nat) := {rem}

theorem arm_unique (uses width : Nat) :
    armUnique uses width = decide (uses = 1 ∧ width ≠ 0) := by rfl
theorem arm_fits (lsb width bytes : Nat) :
    armFits lsb width bytes = decide (lsb % 8 + width ≤ bytes * 8) := by rfl
theorem arm_within (lsb fresh old : Nat) :
    armWithin lsb fresh old = decide (¬lsb / 8 + fresh > old) := by rfl
theorem arm_adjust (lsb : Nat) : armAdjust lsb = lsb % 8 := by rfl

#print axioms arm_unique
#print axioms arm_fits
#print axioms arm_within
#print axioms arm_adjust
end Optimizer.Projected
"""
