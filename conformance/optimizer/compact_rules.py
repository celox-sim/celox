"""x86 VReg compaction, in-place operand order and state-insert metadata."""

from dce_rules import BRANCH, CALL, EDGE
from typed_rules import COMPARISONS, blocks, check_inputs, closure_type, find, headers, match, unique

NAME = "compact_vregs"
REG = "native::mir::VReg"
INST = "native::mir::MInst"
META = "native::mir::StateInsertDesc"
MESSAGES = (
    "MIR VReg compaction requires one spill descriptor per VReg",
    "MIR VReg reference must be inside the allocated namespace",
    "dense VReg count overflow",
    "executable MIR reference must survive VReg compaction",
)


def from_source(function, one, path, mir):
    code = function(path, NAME, messages=MESSAGES)
    mark, init, add, skip, drop = one(
        r'^pub\(crate\)fncompact_vregs\(func:&mutMFunction\)->VRegCompaction\{letbefore=func\.vregs\.count\(\);'
        r'letold_count=beforeasusize;assert_eq!\(func\.spill_descs\.len\(\),old_count,'
        r'"MIRVRegcompactionrequiresonespilldescriptorperVReg"\);letmutreferenced=vec!\[false;old_count\];'
        r'letmark=\|referenced:&mut\[bool\],value:VReg\|\{letslot=referenced\.get_mut\(value\.0asusize\)'
        r'\.expect\("MIRVRegreferencemustbeinsidetheallocatednamespace"\);\*slot=(true|false);\};'
        r'forblockin&func\.blocks\{forphiin&block\.phis\{mark\(&mutreferenced,phi\.dst\);'
        r'for&\(_,source\)in&phi\.sources\{mark\(&mutreferenced,source\);\}\}forinstin&block\.insts\{'
        r'ifletSome\(destination\)=inst\.def\(\)\{mark\(&mutreferenced,destination\);\}'
        r'forsourceininst\.uses\(\)\{mark\(&mutreferenced,source\);\}\}\}'
        r'letmutold_to_new=vec!\[u32::MAX;old_count\];letmutafter=(\d+)u32;'
        r'for\(old,is_referenced\)inreferenced\.iter\(\)\.copied\(\)\.enumerate\(\)\{ifis_referenced\{'
        r'old_to_new\[old\]=after;after=after\.checked_add\((\d+)\)\.expect\("denseVRegcountoverflow"\);\}\}'
        r'ifafter(==|!=)before\{returnVRegCompaction\{before,after\};\}'
        r'letremap=\|value:VReg\|\{letmapped=old_to_new\[value\.0asusize\];'
        r'assert_ne!\(mapped,u32::MAX,"executableMIRreferencemustsurviveVRegcompaction"\);VReg\(mapped\)\};'
        r'forblockin&mutfunc\.blocks\{forphiin&mutblock\.phis\{phi\.dst=remap\(phi\.dst\);'
        r'for\(_,source\)in&mutphi\.sources\{\*source=remap\(\*source\);\}\}forinstin&mutblock\.insts\{'
        r'forsourceininst\.uses\(\)\.sorted_unique\(\)\{inst\.rewrite_use\(source,remap\(source\)\);\}'
        r'ifletSome\(destination\)=inst\.def_mut\(\)\{\*destination=remap\(\*destination\);\}\}\}'
        r'letmutspill_descs=Vec::with_capacity\(afterasusize\);for\(old,is_referenced\)inreferenced'
        r'\.into_iter\(\)\.enumerate\(\)\{if!is_referenced\{continue;\}letmutdescriptor=func\.spill_descs\[old\]\.clone\(\);'
        r'ifletSome\(mutinsert\)=descriptor\.state_insert\{letmapped=old_to_new\[insert\.value\.0asusize\];'
        r'ifmapped(==|!=)u32::MAX\{descriptor\.state_insert=None;\}else\{insert\.value=VReg\(mapped\);'
        r'descriptor\.state_insert=Some\(insert\);\}\}spill_descs\.push\(descriptor\);\}'
        r'letmutallocator=VRegAllocator::new\(\);for_in0\.\.after\{allocator\.alloc\(\);\}'
        r'func\.vregs=allocator;func\.spill_descs=spill_descs;VRegCompaction\{before,after\}\}$', code)
    keep = one(
        r"pub\(crate\)fn sorted_unique\(mut self\)->Self\{self\.buf\[\.\.usize::from\(self\.len\)\]\.sort_unstable\(\);"
        r"letmutlen=0;forindexin0\.\.usize::from\(self\.len\)\{iflen==0\|\|self\.buf\[index\](==|!=)"
        r"self\.buf\[len-1\]\{self\.buf\[len\]=self\.buf\[index\];len\+=1;\}\}"
        r"self\.len=lenasu8;self\}", "".join(mir.read_text().split()))
    return mark, init, add, skip, drop, keep


def ranking(text, g):
    c = blocks(text, NAME + "::{closure#0}")
    ptr = match(c["bb0"], "$v = copy (_3.0: u32); $i = move $v as usize (IntToInt); "
                "$p = core::slice::<impl [bool]>::get_mut::<usize>(copy _2, move $i)" + CALL)
    mark = match(c[ptr["next"]], '$m = const "MIR VReg reference must be inside the allocated namespace"; '
                 "$t = Option::<&mut bool>::expect(move $p, move $m)" + CALL, p=ptr["p"])
    write = match(c[mark["next"]], "(*$t) = const %flag; _0 = const (); return;", t=mark["t"])
    empty = match(find(g, "from_elem_global::<u32>"), "$a = std::vec::from_elem_global::<u32>("
                  "const core::num::<impl u32>::MAX, copy $count)" + EDGE)
    start = match(g[empty["next"]], "$after = const %init; $p = &$refs; $s = <Vec<bool> as Deref>::deref(move $p)" + EDGE)
    items = match(find(g, "<Enumerate<Copied<std::slice::Iter<'_, bool>>> as Iterator>::next"),
                  "$p = &mut $i; $v = <Enumerate<Copied<std::slice::Iter<'_, bool>>> as Iterator>::next(copy $p)" + EDGE)
    arm = match(g[items["next"]], "$d = discriminant($v); switchInt(move $d) -> [0: @done, 1: @yes, otherwise: @bad];",
                v=items["v"])
    test = match(g[arm["yes"]],
                 "$old = copy ((($v as Some).0: (usize, bool)).0: usize); "
                 "$flag = copy ((($v as Some).0: (usize, bool)).1: bool); switchInt(copy $flag) -> [0: @loop, otherwise: @yes];")
    ref = match(g[test["yes"]], "$v = copy $after; $p = &mut $a; "
                "$r = <Vec<u32> as IndexMut<usize>>::index_mut(move $p, copy $old)" + EDGE,
                after=start["after"], a=empty["a"], old=test["old"])
    add = match(g[ref["next"]], "(*$r) = move $v; $t = copy $after; "
                "$sum = core::num::<impl u32>::checked_add(move $t, const %k)" + EDGE,
                r=ref["r"], v=ref["v"], after=start["after"])
    save = match(g[add["next"]], '$m = const "dense VReg count overflow"; $t = Option::<u32>::expect(move $sum, move $m)'
                 + EDGE, sum=add["sum"])
    match(g[save["next"]], "$after = move $t; goto -> @loop;", after=start["after"], t=save["t"], loop=test["loop"])
    skip = match(g[arm["done"]],
                 "$v = copy $after; $flag = %op(move $v, copy $before); " + BRANCH, after=start["after"])
    match(g[skip["yes"]], "$v = copy $after; _0 = VRegCompaction { before: copy $before, after: move $v }; drop($a)" + EDGE,
          after=start["after"], before=skip["before"], a=empty["a"])
    check_inputs(text, NAME, before=skip["before"], old_to_new=empty["a"], old_count=empty["count"],
                 after=start["after"], referenced=start["refs"], old=test["old"])
    return write["flag"], start["init"].removesuffix("_u32"), add["k"].removesuffix("_u32"), COMPARISONS[skip["op"]]


def provenance(text, g):
    load = match(find(g, ".3: std::option::Option<" + META + ">) as Some"),
                 f"$x = copy ((($desc.3: std::option::Option<{META}>) as Some).0: {META}); "
                 f"$p = &$a; $v = copy (($x.0: {REG}).0: u32); $i = move $v as usize (IntToInt); "
                 "$r = <Vec<u32> as Index<usize>>::index(move $p, move $i)" + EDGE)
    flag = match(g[load["next"]], "$id = copy (*$r); $flag = %op(copy $id, const core::num::<impl u32>::MAX); "
                 + BRANCH, r=load["r"])
    write = f"($desc.3: std::option::Option<{META}>) = move $v; goto -> @join;"
    lost = match(g[flag["yes"]], f"$v = Option::<{META}>::None; " + write, desc=load["desc"])
    match(g[flag["no"]], f"$reg = {REG}(copy $id); ($x.0: {REG}) = move $reg; "
          f"$y = copy $x; $v = Option::<{META}>::Some(move $y); " + write, id=flag["id"],
          x=load["x"], desc=load["desc"], join=lost["join"])
    match(g[lost["join"]], "$a = &mut $spill; $d = move $desc; "
          "$u = Vec::<native::mir::SpillDesc>::push(move $a, move $d)" + EDGE, desc=load["desc"])
    check_inputs(text, NAME, descriptor=load["desc"], insert=load["x"], old_to_new=load["a"], mapped=flag["id"])
    return COMPARISONS[flag["op"]]


def rewrites(text, g):
    c = closure_type(text, NAME + "::{closure#1}")
    remap = f"$y = <C as Fn<({REG},)>>::call(move $p, move $args)" + EDGE
    start = match(find(g, "::MInst::uses(move"), f"$i = move (($o as Some).0: &mut {INST}); "
                  f"$p = &(*$i); $src = {INST}::uses(move $p)" + EDGE)
    order = match(g[start["next"]], "$xs = Uses::sorted_unique(move $src)" + EDGE, src=start["src"])
    loop = match(g[order["next"]], "$it = <Uses as IntoIterator>::into_iter(move $xs)" + EDGE, xs=order["xs"])
    init = match(g[loop["next"]], "$i = move $it; goto -> @next;", it=loop["it"])
    read = match(g[init["next"]], f"$p = &mut $i; $v = <std::iter::Take<std::array::IntoIter<{REG}, 5>> "
                 "as Iterator>::next(copy $p)" + EDGE, i=init["i"])
    branch = "$disc = discriminant($v); switchInt(move $disc) -> "
    arm = match(g[read["next"]], branch + "[0: @stop, 1: @get, otherwise: @bad];", v=read["v"])
    value = match(g[arm["get"]].replace(c, "C"), f"$x = copy (($v as Some).0: {REG}); $p = &$f; "
                  "$args = (copy $x,); " + remap, v=read["v"])
    change = match(g[value["next"]], f"$u = {INST}::rewrite_use(copy $inst, copy $x, move $y)" + EDGE,
                   inst=start["i"], x=value["x"], y=value["y"])
    match(g[change["next"]], "goto -> @loop;", loop=init["next"])
    end = match(g[arm["stop"]], "drop($i)" + EDGE, i=init["i"])
    target = match(g[end["next"]], f"$v = {INST}::def_mut(copy $inst)" + EDGE, inst=start["i"])
    dst = match(g[target["next"]], branch + "[1: @replace, 0: @next, otherwise: @bad];", v=target["v"])
    apply = "$p = &$f; $x = copy (*$ptr); $args = (move $x,); " + remap
    rewrite = match(g[dst["replace"]].replace(c, "C"), f"$ptr = move (($v as Some).0: &mut {REG}); "
                    + apply, v=target["v"], f=value["f"])
    match(g[rewrite["next"]], "(*$ptr) = move $y; goto -> @next;", ptr=rewrite["ptr"], y=rewrite["y"], next=dst["next"])
    pair = f"(native::mir::BlockId, {REG})"
    phi = match(find(g, "as Some).0: &mut native::mir::PhiNode").replace(c, "C"),
                "$phi = move (($v as Some).0: &mut native::mir::PhiNode); "
                f"$p = &$f; $x = copy ((*$phi).0: {REG}); $args = (move $x,); " + remap, f=value["f"])
    match(g[phi["next"]], f"((*$phi).0: {REG}) = move $y; $p = &mut ((*$phi).1: std::vec::Vec<{pair}>); "
          f"$i = <&mut Vec<{pair}> as IntoIterator>::into_iter(move $p)" + EDGE, phi=phi["phi"], y=phi["y"])
    src = match(find(g, "as Some).0: &mut " + pair).replace(c, "C"),
                f"$r = no_retag copy (($v as Some).0: &mut {pair}); $ptr = &mut ((*$r).1: {REG}); "
                + apply, f=value["f"])
    match(g[src["next"]], "(*$ptr) = move $y; goto -> @next;", ptr=src["ptr"], y=src["y"])
    check_inputs(text, NAME, remap=value["f"], inst=start["i"])


def sorted_name(text):
    return unique((s[3:-1] for s in headers(text) if s.endswith(">::sorted_unique(")
                   and s.startswith("fn native::mir::<impl ")), "Uses::sorted_unique")


def sorted_unique(text):
    g = blocks(text, sorted_name(text))
    sort = match(find(g, "sort_unstable"), f"$v = core::slice::<impl [{REG}]>::sort_unstable(copy $s)" + CALL)
    init = match(g[sort["next"]], "$len = const 0_usize; $raw = copy (_1.1: u8); "
                 "$n = <usize as From<u8>>::from(move $raw)" + CALL)
    arr = f"(_1.0: [{REG}; 5])"
    guard = match(find(g, "as Some).0: usize"), "$i = copy (($o as Some).0: usize); $k = copy $len; "
                  "$flag = Eq(move $k, const 0_usize); " + BRANCH, len=init["len"])
    read = find(g, f"&{arr}[" + guard["i"] + "];")
    head = match(read.split(" assert(")[0], f"$p = &{arr}[$i]; $k = copy $len; $x = SubWithOverflow(copy $k, const 1_usize);",
                 i=guard["i"], len=init["len"])
    prev = match(find(g, "move (" + head["x"] + ".0: usize);").split(" assert(")[0],
                 "$k = move ($x.0: usize); $lt = Lt(copy $k, const 5_usize);", x=head["x"])
    cmp = match(find(g, "PartialEq>"), f"$q = &{arr}[$k]; $flag = <{REG} as PartialEq>::%op(move $p, move $q)"
                + CALL, k=prev["k"], p=head["p"])
    arms = match(g[cmp["next"]], BRANCH, flag=cmp["flag"], yes=guard["yes"])
    current = match(find(g, f"copy {arr}[").split(" assert(")[0],
                    f"$v = copy {arr}[$i]; $n = copy $len; $lt = Lt(copy $n, const 5_usize);",
                    i=guard["i"], len=init["len"])
    save = match(find(g, f"{arr}[" + current["n"] + "] = ").split(" assert(")[0],
                 f"{arr}[$n] = move $v; $sum = AddWithOverflow(copy $len, const 1_usize);",
                 n=current["n"], v=current["v"], len=init["len"])
    match(find(g, "move (" + save["sum"] + ".0: usize);"), "$len = move ($sum.0: usize); goto -> @next;",
          len=init["len"], sum=save["sum"], next=arms["no"])
    match(find(g, "as u8 (IntToInt)"),
          "$s = copy $len; (_1.1: u8) = move $s as u8 (IntToInt); _0 = copy _1; return;", len=init["len"])
    return {"ne": "!=", "eq": "=="}[cmp["op"]]


def from_mir(text):
    g = blocks(text, NAME)
    rewrites(text, g)
    return (*ranking(text, g), provenance(text, g), sorted_unique(text))


def emit(rules):
    mark, init, add, skip, drop, keep = rules
    return f"""
namespace Optimizer.Projected

def compactMark := {mark}
def compactZero : Nat := {init}
def compactNext (after : Nat) := after + {add}
def compactSkip (after before : Nat) := after {skip} before
def compactDrop (v : BitVec 32) := v {drop} 4294967295
def compactKeep (v last : BitVec 32) := v {keep} last

theorem compact_mark : compactMark = true := by rfl
theorem compact_zero : compactZero = 0 := by rfl
theorem compact_next (n : Nat) : compactNext n = n + 1 := by rfl
theorem compact_skip (a b) : compactSkip a b = (a == b) := by rfl
theorem compact_drop (x) : compactDrop x = (x == 4294967295) := by rfl
theorem compact_keep (x y) : compactKeep x y = (x != y) := by rfl

#print axioms compact_mark
#print axioms compact_zero
#print axioms compact_next
#print axioms compact_skip
#print axioms compact_drop
#print axioms compact_keep
end Optimizer.Projected
"""
