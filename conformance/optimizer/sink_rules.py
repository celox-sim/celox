"""Read the x86 load scheduling guards and array updates."""

from dce_rules import BRANCH, EDGE
from typed_rules import COMPARISONS, blocks, check_inputs, closure_type, find, match, unique

NAME = "mir_opt::sink_loads"
REG = "native::mir::VReg"
INST = "native::mir::MInst"
GET = "<Vec<usize> as Index<usize>>::index"
PUT = "<Vec<usize> as IndexMut<usize>>::index_mut"
INC = ('assert(!move ($sum.1: bool), "attempt to compute `{} + {}`, which would overflow", $args) -> [success: @next, unwind: @cleanup];')
SUB = INC.replace("+", "-")


def from_source(function, one, path):
    return one(
        r"^fnsink_loads\(func:&mutMFunction\)\{constWINDOW:usize=(\d+);"
        r"letmaterialization=\|inst:&MInst\|matchinst\{MInst::LoadImm\{dst,\.\.\}\|"
        r"MInst::LoadConstantTableAddr\{dst,\.\.\}=>Some\(\*dst\),_=>None,\};"
        r"letmutusers=Vec::new\(\);letmutprevious=Vec::new\(\);letmutbase=(\d+);"
        r"forblockin&mutfunc\.blocks\{letlen=block\.insts\.len\(\);"
        r"letSome\(first\)=block\.insts\[\.\.len\.saturating_sub\(WINDOW\+1\)\]\.iter\(\)"
        r"\.position\(\|i\|materialization\(i\)\.is_some\(\)\)else\{continue;\};"
        r"letinsts=&mutblock\.insts\[first\.\.\];letn=insts\.len\(\);"
        r"users\.resize\(func\.vregs\.count\(\)asusize,0\);previous\.resize\(n\+1,0\);"
        r"letmutnear=\[n;WINDOW\];letmutfront=n;letmutchanged=false;foriin\(0\.\.n\)\.rev\(\)\{"
        r"ifletSome\(dst\)=materialization\(&insts\[i\]\)\{letpos=users\[dst\.0asusize\];"
        r"ifpos(>=|>|<=|<)base&&(!?)near\.contains\(&\(pos-base\)\)\{lettarget=pos-base;"
        r"previous\[i\]=previous\[target\];previous\[target\]=i;changed=(true|false);continue;\}\}"
        r"else\{forsourceininsts\[i\]\.uses\(\)\{users\[source\.0asusize\]=base\+i;\}\}"
        r"previous\[front\]=i;front=i;near\.rotate_right\(1\);near\[0\]=i;\}base\+=n;"
        r"if!changed\{continue;\}letmutnode=previous\[n\];fordstin\(0\.\.n\)\.rev\(\)\{"
        r"node=std::mem::replace\(&mutprevious\[node\],dst\);\}foriin0\.\.n\{"
        r"whileprevious\[i\](==|!=)i\{letdst=previous\[i\];insts\.swap\(i,dst\);previous\.swap\(i,dst\);\}\}\}\}$",
        function(path, "sink_loads"))


def kind(text, g):
    name = NAME + "::{closure#0}"
    matchers = blocks(text, name)
    arms = match(matchers["bb0"], "$d = discriminant((*_2)); switchInt(move $d) -> "
                 "[5: @imm, 7: @addr, otherwise: @other];")
    end = match(matchers[arms["other"]], f"_0 = Option::<{REG}>::None; goto -> @done;")
    for k, op in (("imm", "LoadImm"), ("addr", "LoadConstantTableAddr")):
        item = match(matchers[arms[k]], f"$p = &(((*_2) as {op}).0: {REG}); goto -> @next;")
        match(matchers[item["next"]], f"$v = copy (*$p); _0 = Option::<{REG}>::Some(move $v); goto -> @done;",
              p=item["p"], **end)
    call = match(find(g, "as Fn<(").replace(closure_type(text, name), "C"),
                 f"$p = &(*$a)[$i]; $v = (copy $p,); $r = <C as Fn<(&{INST},)>>::call(move $f, move $v)" + EDGE)
    split = match(g[call["next"]], "$d = discriminant($r); switchInt(move $d) -> [1: @move, 0: @fixed, otherwise: @bad];",
                  r=call["r"])
    get = match(g[split["move"]], f"$d = copy (($v as Some).0: {REG}); $p = &$u; $k = copy ($d.0: u32); "
                f"$j = move $k as usize (IntToInt); $r = {GET}(move $p, move $j)" + EDGE, v=call["r"])
    check_inputs(text, NAME, i=call["i"], insts=call["a"], users=get["u"], dst=get["d"])
    return call["i"], get


def splice(text, g, i, get):
    cond = match(g[get["next"]], "$pos = copy (*$r); $k = copy $base; $flag = %cmp(copy $pos, move $k); " + BRANCH,
                 r=get["r"])
    skip = cond["no"]
    delta = "$k = copy $base; $sum = SubWithOverflow(copy $pos, copy $k); " + SUB.replace("$args", "copy $pos, move $k")
    guard = match(g[cond["yes"]], "$p = &$near; $s = move $p as &[usize] (PointerCoercion(Unsize, Implicit)); "
                  + delta, base=cond["base"], pos=cond["pos"])
    test = match(g[guard["next"]], "$v = move ($sum.0: usize); $p = &$v; "
                 "$flag = core::slice::<impl [usize]>::contains(move $s, copy $p)" + EDGE, s=guard["s"], sum=guard["sum"])
    arms = match(g[test["next"]], BRANCH, flag=test["flag"])
    neg = "!" if arms["yes"] == skip else ""
    if not neg and arms["no"] != skip:
        raise ValueError("near test does not share the append path")
    target = match(g[arms["no" if neg else "yes"]], delta, base=cond["base"], pos=cond["pos"])
    old = match(g[target["next"]], f"$t = move ($sum.0: usize); $p = &$a; $r = {GET}(move $p, copy $t)"
                + EDGE, sum=target["sum"])
    one = match(g[old["next"]], f"$v = copy (*$r); $p = &mut $a; $w = {PUT}(move $p, copy $i)" + EDGE,
                r=old["r"], a=old["a"], i=i)
    two = match(g[one["next"]], f"(*$w) = move $v; $p = &mut $a; $q = {PUT}(move $p, copy $t)" + EDGE,
                w=one["w"], v=one["v"], a=old["a"], t=old["t"])
    saved = match(g[two["next"]], "(*$q) = copy $i; $changed = const %flag; goto -> @again;", q=two["q"], i=i)
    check_inputs(text, NAME, pos=cond["pos"], base=cond["base"], near=guard["near"],
                 previous=old["a"], target=old["t"], changed=saved["changed"])
    return COMPARISONS[cond["cmp"]], neg, saved["flag"]


def offsets(text, g, i, users):
    start = match(find(g, "MBlock> as IntoIterator>::into_iter"),
                  "$base = const %k; $p = &mut ((*_1).1: std::vec::Vec<native::mir::MBlock>); "
                  "$r = <&mut Vec<native::mir::MBlock> as IntoIterator>::into_iter(move $p)" + EDGE)
    reverse = ("$range = std::ops::Range::<usize> { start: const 0_usize, end: copy $n }; "
               "$iter = <std::ops::Range<usize> as Iterator>::rev(move $range)" + EDGE)
    init = match(find(g, " = [copy "), "$near = [copy $n; %count]; $front = copy $n; $changed = const false; " + reverse)
    update = match(unique((x for x in g.values() if "as Some).0: " + REG in x and "AddWithOverflow" in x),
                                        "base plus user position"),
                   f"$src = copy (($v as Some).0: {REG}); $b = copy $base; $sum = AddWithOverflow(copy $b, copy $i); "
                   + INC.replace("$args", "move $b, copy $i"), base=start["base"], i=i)
    ref = match(g[update["next"]], "$p = &mut $users; $x = copy ($src.0: u32); $k = move $x as usize (IntToInt); "
                f"$w = {PUT}(move $p, move $k)" + EDGE, users=users, src=update["src"])
    match(g[ref["next"]], "(*$w) = move ($sum.0: usize); goto -> @again;", w=ref["w"], sum=update["sum"])
    inc = match(find(g, "AddWithOverflow(copy " + start["base"] + ", copy " + init["n"] + ")"),
                "$sum = AddWithOverflow(copy $base, copy $n); " + INC.replace("$args", "copy $base, copy $n"),
                base=start["base"], n=init["n"])
    apply = match(g[inc["next"]], "$base = move ($sum.0: usize); $flag = copy $changed; " + BRANCH,
                  base=start["base"], sum=inc["sum"], changed=init["changed"])
    first = match(g[apply["yes"]], f"$p = &$a; $ref = {GET}(move $p, copy $n)" + EDGE, n=init["n"])
    pos = match(g[first["next"]], "$node = copy (*$ref); " + reverse, ref=first["ref"], n=init["n"])
    check_inputs(text, NAME, base=start["base"], n=init["n"], front=init["front"], near=init["near"],
                 changed=init["changed"], node=pos["node"], previous=first["a"])
    return init["count"], start["k"].removesuffix("_usize"), first["a"], pos["node"]


def apply_order(text, g, table, node):
    dst = match(find(g, "copy " + node + ";"),
                "$d = copy (($o as Some).0: usize); $p = &mut $a; $k = copy $node; "
                f"$w = {PUT}(move $p, move $k)" + EDGE, a=table, node=node)
    replace = match(g[dst["next"]], "$v = std::mem::replace::<usize>(copy $w, copy $d)" + EDGE,
                    w=dst["w"], d=dst["d"])
    match(g[replace["next"]], "$node = move $v; goto -> @again;", node=node, v=replace["v"])
    arm = match(unique((code for code in g.values() if " Ne(move " in code or " Eq(move " in code), "swap condition"),
                "$d = copy (*$p); $flag = %cmp(move $d, copy $i); " + BRANCH)
    it = arm["i"]
    read = f"$p = &$a; $r = {GET}(move $p, copy $i)" + EDGE
    get = match(g[arm["yes"]], read, a=table, i=it)
    first = match(g[get["next"]], f"$k = copy (*$p); $unit = core::slice::<impl [{INST}]>::swap(copy $xs, copy $i, copy $k)"
                  + EDGE, p=get["r"], i=it)
    vec = match(g[first["next"]], "$p = &mut $a; $s = <Vec<usize> as DerefMut>::deref_mut(move $p)" + EDGE, a=table)
    second = match(g[vec["next"]], "$unit = core::slice::<impl [usize]>::swap(copy $s, copy $i, copy $d)" + EDGE,
                   s=vec["s"], i=it, d=first["k"])
    again = match(g[second["next"]], "goto -> @loop;")["loop"]
    lookup = match(g[again], read, a=table, i=it, r=arm["p"])
    match(g[lookup["next"]], "$d = copy (*$p); $flag = %cmp(move $d, copy $i); " + BRANCH, **arm)
    check_inputs(text, NAME, insts=first["xs"], i=it, dst=first["k"])
    return COMPARISONS[arm["cmp"]]


def from_mir(text):
    g = blocks(text, NAME)
    i, get = kind(text, g)
    count, base, table, node = offsets(text, g, i, get["u"])
    return (count, base, *splice(text, g, i, get), apply_order(text, g, table, node))


def emit(rules):
    width, base, cmp, neg, changed, swap = rules
    return f"""
namespace Optimizer.Projected

def sinkWindow : Nat := {width}
def sinkBase : Nat := {base}
def sinkMove (pos base : Nat) (near : List Nat) :=
  (pos {cmp} base) && {neg}near.contains (pos - base)
def sinkChanged := {changed}
def sinkSwap (dst i : Nat) := dst {swap} i

theorem sink_window : sinkWindow = 4 := by rfl
theorem sink_base : sinkBase = 1 := by rfl
theorem sink_move (pos base : Nat) (near : List Nat) : sinkMove pos base near =
    ((pos >= base) && !near.contains (pos - base)) := by rfl
theorem sink_changed : sinkChanged = true := by rfl
theorem sink_swap (dst i) : sinkSwap dst i = (dst != i) := by rfl

#print axioms sink_window
#print axioms sink_base
#print axioms sink_move
#print axioms sink_changed
#print axioms sink_swap
end Optimizer.Projected
"""
