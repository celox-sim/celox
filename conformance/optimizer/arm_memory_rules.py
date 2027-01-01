"""Project AArch64 scalar forwarding and store removal in mir_opt/memory.rs.

Check which vector each closure uses, the actual ranges it closes over,
the cache payload and the emitted instruction at the original load site.
"""

import re

from arithmetic_rules import LEAN, OPS
from dce_rules import BRANCH, EDGE
from typed_rules import blocks, closure_type, find, match, unique, integer_constant

RUN = "mir_opt::memory::run"
DSE = "eliminate_overwritten_stores"
PENDING = "(i64, i64, usize)"


def from_source(function, one, path):
    memory = "".join((path.parent.parent / "mir.rs").read_text().split())
    one(r"enumBaseReg\{SimState,StackFrame,\}", memory)
    one(r"enumOpSize\{S8,S16,S32,S64,\}", memory)
    span = r"letstart=i64::from\(offset\);letend=start\+i64::from\(size\.bytes\(\)\);"
    fwd = one(
        r"^pub\(super\)fnrun\(function:&mutMFunction\)\{narrow_masked_loads\(function\);"
        r"constMAX_REUSE_DISTANCE:usize=(\d+);forblockin&mutfunction\.blocks\{"
        r"letmutavailable=Vec::<AvailableValue>::new\(\);"
        r"for\(position,inst\)inblock\.insts\.iter_mut\(\)\.enumerate\(\)\{"
        r"available\.retain\(\|value\|position-value\.position<=MAX_REUSE_DISTANCE\);match\*inst\{"
        r"MInst::Load\{dst,base:BaseReg::SimState,offset,size,\}=>\{" + span +
        r"ifletSome\(value\)=available\.iter\(\)\.rev\(\)\.find\(\|value\|"
        r"value\.start([<>]=?)start&&end([<>]=?)value\.end\)\{"
        r"\*inst=ifstart([!=]=)value\.start&&\(size==OpSize::S(\d+)\|\|"
        r"\(value\.zero_extended&&end([!=]=)value\.end\)\)\{"
        r"MInst::Mov\{dst,src:value\.source,\}\}else\{MInst::BitExtract\{dst,src:value\.source,"
        r"lsb:\(\(start-value\.start\)\*(\d+)\)asu8,width:size\.bytes\(\)\*(\d+),\}\};\}"
        r"else\{available\.push\(AvailableValue\{start,end,source:dst,position,"
        r"zero_extended:(true|false),\}\);\}\}"
        r"MInst::Store\{base:BaseReg::SimState,offset,src,size,\}=>\{" + span +
        r"available\.retain\(\|value\|value\.end([<>]=?)start\|\|end([<>]=?)value\.start\);"
        r"available\.push\(AvailableValue\{start,end,source:src,position,"
        r"zero_extended:(true|false),\}\);\}MInst::KeepAlive\{\.\.\}=>\{\}"
        r"_ifinst\.has_side_effects\(\)=>available\.clear\(\),_=>\{\}\}\}\}\}$",
        function(path, "run"))
    dead = one(
        r"^pub\(super\)fneliminate_overwritten_stores\(function:&mutMFunction\)\{"
        r"forblockin&mutfunction\.blocks\{letmutpending=Vec::<\(i64,i64,usize\)>::new\(\);"
        r"letmutdead=vec!\[false;block\.insts\.len\(\)\];"
        r"for\(position,inst\)inblock\.insts\.iter\(\)\.enumerate\(\)\{"
        r"pending\.retain\(\|&\(_,_,store\)\|position-store<=(\d+)\);match\*inst\{"
        r"MInst::Store\{base:BaseReg::SimState,offset,size,\.\.\}=>\{" + span +
        r"pending\.retain\(\|&\(old_start,old_end,store\)\|\{"
        r"letcovered=start([<>]=?)old_start&&old_end([<>]=?)end;"
        r"dead\[store\]\|=covered;!covered\}\);pending\.push\(\(start,end,position\)\);\}"
        r"MInst::Load\{base:BaseReg::SimState,offset,size,\.\.\}=>\{" + span +
        r"pending\.retain\(\|&\(old_start,old_end,_\)\|"
        r"old_end([<>]=?)start\|\|end([<>]=?)old_start\);\}"
        r"MInst::Load\{\.\.\}\|MInst::LoadIndexed\{\.\.\}\|MInst::LoadPtr\{\.\.\}\|"
        r"MInst::LoadPtrIndexed\{\.\.\}\|MInst::PackedLaneCompare\{\.\.\}=>pending\.clear\(\),"
        r"MInst::KeepAlive\{\.\.\}=>\{\}_ifinst\.has_side_effects\(\)=>pending\.clear\(\),_=>\{\}"
        r"\}\}letmutindex=0;block\.insts\.retain\(\|_\|\{letretain=!dead\[index\];"
        r"index\+=1;retain\}\);\}\}$", function(path, DSE))
    return fwd, dead


def checked(op, symbol, lhs, rhs, unwind="@cleanup", *, final=None):
    display = rhs if final is None else final
    return (f'$pair = {op}WithOverflow(copy $x, {rhs}); assert(!move ($pair.1: bool), '
            f'"attempt to compute `{{}} {symbol} {{}}`, which would overflow", '
            f'{lhs}, {display}) -> [success: @next, unwind{"" if unwind == "continue" else ":"} {unwind}];')


def horizon(text, name):
    g = blocks(text, name + "::{closure#0}")
    delta = match(g["bb0"], (
        "$p = no_retag copy ((*_1).0: &usize); $x = copy (*$p); $old = copy ((*_2).3: usize); " +
        checked("Sub", "-", "move $x", "copy $old", "continue", final="move $old")
        if name == RUN else
        "$old = copy ((*_2).2: usize); $p = no_retag copy ((*_1).0: &usize); $x = copy (*$p); " +
        checked("Sub", "-", "move $x", "copy $old", "continue")))
    code = g[delta["next"]]
    limit = (RUN + "::MAX_REUSE_DISTANCE") if name == RUN else "%n_usize"
    bound = match(code, f"$d = move ($pair.0: usize); _0 = Le(move $d, const {limit}); return;",
                  pair=delta["pair"])
    if name == RUN:
        return integer_constant(text, limit)
    return bound["n_usize"].removesuffix("_usize")


def overlap(text, name, covers):
    g = blocks(text, name + f"::{{closure#{1 if covers else 2}}}")
    low = "$p = no_retag copy ((*_1).0: &i64); $a = copy (*$p); "
    high = "$q = no_retag copy ((*_1).1: &i64); $b = copy (*$q); "
    old = "$l = copy ((*_2).0: i64); $r = copy ((*_2).1: i64); "
    if name == RUN and covers:
        left = "$z = no_retag copy (*_2); $l = copy ((*$z).0: i64); " + low
        right = high + "$y = no_retag copy (*_2); $r = copy ((*$y).1: i64); "
        first, second = "move $l, move $a", "move $b, move $r"
    elif name == RUN:
        left = "$r = copy ((*_2).1: i64); " + low
        right = high + "$l = copy ((*_2).0: i64); "
        first, second = "move $r, move $a", "move $b, move $l"
    elif covers:
        left = old + "$store = copy ((*_2).2: usize); " + low
        right = high
        first, second = "move $a, copy $l", "copy $r, move $b"
    else:
        left, right = old + low, high
        first, second = "copy $r, move $a", "move $b, copy $l"
    v = match(g["bb0"], left + f"$flag = %left({first}); " + BRANCH)
    result = "$hit" if name == DSE and covers else "_0"
    w = match(g[v["yes" if covers else "no"]], right + f"{result} = %right({second}); goto -> @end;",
              **{k: v[k] for k in ("l", "r") if name == DSE})
    match(g[v["no" if covers else "yes"]], result + " = const " + ("false" if covers else "true") +
          "; goto -> @end;", **w)
    if name == DSE and covers:
        idx = match(g[w["end"]], "$bit = copy $hit; $vec = no_retag copy ((*_1).2: &mut std::vec::Vec<bool>); "
                    "$p = <Vec<bool> as IndexMut<usize>>::index_mut(copy $vec, copy $store)"
                    " -> [return: @next, unwind continue];", hit=w["hit"], store=v["store"])
        match(g[idx["next"]], "(*$p) = BitOr(copy (*$p), move $bit); $x = copy $hit; _0 = Not(move $x); return;",
              hit=w["hit"], **idx)
    else:
        match(g[w["end"]], "return;")
    return OPS[v["left"]], OPS[w["right"]]


def span(g, label, op, inst, fwd):
    code = {
        "Load": [(0, "reg", "mir::VReg"), (2, "off", "i32")],
        "Store": [(1, "off", "i32"), (2, "reg", "mir::VReg")],
    }[op] + [(3, "size", "mir::OpSize")]
    decl = "".join("$" + var + f" = copy (((*$inst) as {op}).{i}: {ty}); "
                   for i, var, ty in code if var != "reg" or fwd)
    a = match(g[label], decl + "$x = <i64 as From<i32>>::from(copy $off)" + EDGE, inst=inst)
    b = match(g[a["next"]], "$bytes = mir::OpSize::bytes(copy $size)" + EDGE, size=a["size"])
    c = match(g[b["next"]], "$len = <i64 as From<u8>>::from(move $bytes)" + EDGE, bytes=b["bytes"])
    d = match(g[c["next"]], checked("Add", "+", "copy $x", "copy $len", final="move $len"), x=a["x"], len=c["len"])
    return a, d, g[d["next"]]


def dispatch(text, name):
    g = blocks(text, name)
    fwd = name == RUN
    elem = "AvailableValue" if fwd else PENDING
    ty = "&mut mir::MInst" if fwd else "&mir::MInst"
    expr = f"(($v as Some).0: (usize, {ty}))"
    load = "$inst = " + ("move" if fwd else "copy") + f" ({expr}.1: {ty}); "
    captures = [closure_type(text, name + f"::{{closure#{i}}}") for i in range(3 if fwd else 4)]
    for i, capture in enumerate(captures):
        tag = f"C{i}"
        g = {label: stmt.replace(capture, tag) for label, stmt in g.items()}
        captures[i] = tag
    visit = match(find(g, "{ position: move "), f"$pos = copy ({expr}.0: usize); " + load +
                  f"$ptr = &mut $vec; $i = &$pos; $f = {captures[0]} {{ position: move $i }}; "
                  f"$u = Vec::<{elem}>::retain::<{captures[0]}>(move $ptr, move $f)" + EDGE)
    inst, table = visit["inst"], visit["vec"]
    alias = "" if fwd else "12: @clear, 15: @clear, 16: @clear, 20: @clear, "
    arms = match(g[visit["next"]], "$d = discriminant((*$inst)); switchInt(move $d) -> "
                 "[8: @keep, 10: @load, 11: @store, " + alias + "otherwise: @other];", inst=inst)
    common = match(g[arms["keep"]], "$u = const (); goto -> @again;")
    it = "IterMut" if fwd else "Iter"
    head = match(g[common["again"]], f"$p = &mut $it; $v = <Enumerate<std::slice::{it}"
                 "<'_, mir::MInst>> as Iterator>::next(copy $p)" + EDGE, v=visit["v"])
    branch = match(g[head["next"]], "$d = discriminant($v); switchInt(move $d) -> "
                   "[0: @done, 1: @visit, otherwise: @bad];", v=visit["v"])
    if g[branch["visit"]] != find(g, "{ position: move "):
        raise ValueError("expected the pending queue at the start of each iteration")
    default = ("$p = &(*$inst); $flag = mir::MInst::has_side_effects(move $p)" if fwd
               else "$flag = mir::MInst::has_side_effects(copy $inst)")
    called = match(g[arms["other"]], default + EDGE, inst=inst)
    side = match(g[called["next"]], BRANCH, flag=called["flag"])
    match(g[side["no"]], "$u = const (); goto -> @again;", **common)
    for key in [side["yes"]] + ([] if fwd else [arms["clear"]]):
        empty = match(g[key], f"$p = &mut $vec; $u = Vec::<{elem}>::clear(move $p)" + EDGE, vec=table, **common)
        match(g[empty["next"]], "goto -> @again;", **common)
    spans = {}
    for op, field in (("Load", 1), ("Store", 0)):
        arm = match(g[arms[op.lower()]], f"$d = discriminant((((*$inst) as {op}).{field}: mir::BaseReg)); "
                    "switchInt(move $d) -> [0: @state, 1: @skip, otherwise: @bad];", inst=inst,
                    skip=arms["clear" if op == "Load" and not fwd else "other"])
        spans[op] = span(g, arm["state"], op, inst, fwd)
    visit["done"] = branch["done"]
    return g, visit, common, captures, spans


def push(g, visit, common, label, a, stop):
    entry = match(g[label], "$p = &mut $vec; $value = AvailableValue { start: copy $x, end: copy $end, "
                  "source: copy $reg, position: copy $pos, zero_extended: const %zero }; "
                  "$unit = Vec::<AvailableValue>::push(move $p, move $value)" + EDGE,
                  vec=visit["vec"], x=a["x"], end=stop, reg=a["reg"], pos=visit["pos"])
    match(g[entry["next"]], "$u = const (); goto -> @again;", **common)
    return entry["zero"]


def retain(stmt, visit, capture, a, d, *, fwd=False, store=False):
    elem = "AvailableValue" if fwd else PENDING
    return match(stmt, "$end = move ($pair.0: i64); $p = &mut $vec; $l = &$x; $r = &$end; " +
                 ("$w = &mut $dead; " if store else "") +
                 f"$pred = {capture} {{ start: move $l, end: move $r" + (", dead: move $w" if store else "") +
                 f" }}; $unit = Vec::<{elem}>::retain::<{capture}>(move $p, move $pred)" + EDGE,
                 vec=visit["vec"], x=a["x"], pair=d["pair"])


def replacement(g, visit, common, a, end, hit):
    size = match(g[hit["yes"]], "$a = &$size; $p = const " + RUN + "::promoted[0]; "
                 "$flag = <mir::OpSize as PartialEq>::eq(move $a, move $p)" + EDGE, size=a["size"])
    full = match(g[size["next"]], BRANCH, flag=size["flag"])
    zero = match(g[full["no"]], "$flag = copy ((*$value).4: bool); " + BRANCH,
                 value=hit["value"], no=hit["no"])
    cmp = match(g[zero["yes"]], "$r = copy ((*$value).1: i64); $flag = %op(copy $end, move $r); " + BRANCH,
                value=hit["value"], end=end, yes=full["yes"], no=hit["no"])
    source = "$src = copy ((*$value).2: mir::VReg); "
    mov = match(g[full["yes"]], source + "$out = mir::MInst::Mov { dst: copy $reg, src: move $src }; goto -> @join;",
                reg=a["reg"], value=hit["value"])
    sub = match(g[hit["no"]], source + "$old = copy ((*$value).0: i64); " +
                checked("Sub", "-", "copy $x", "copy $old", final="move $old"), x=a["x"], value=hit["value"])
    lsb = match(g[sub["next"]], "$x = move ($diff.0: i64); " +
                checked("Mul", "*", "move $x", "const %factor"), diff=sub["pair"])
    cast = match(g[lsb["next"]], "$y = move ($pair.0: i64); $lsb = move $y as u8 (IntToInt); "
                 "$n = mir::OpSize::bytes(copy $size)" + EDGE, pair=lsb["pair"], size=a["size"])
    width = match(g[cast["next"]], checked("Mul", "*", "move $x", "const %factor"), x=cast["n"])
    match(g[width["next"]], "$width = move ($pair.0: u8); "
          "$out = mir::MInst::BitExtract { dst: copy $reg, src: move $src, lsb: move $lsb, width: move $width }; "
          "goto -> @join;", reg=a["reg"], src=sub["src"], lsb=cast["lsb"], pair=width["pair"],
          out=mov["out"], join=mov["join"])
    drop = match(g[mov["join"]], "drop((*$inst))" + EDGE, inst=visit["inst"])
    match(g[drop["next"]], "(*$inst) = move $out; $u = const (); goto -> @again;",
          inst=visit["inst"], out=mov["out"], **common)
    return OPS[cmp["op"]], lsb["factor"].removesuffix("_i64"), width["factor"].removesuffix("_u8")


def forwarding(text):
    g, visit, common, f, spans = dispatch(text, RUN)
    a, d, start = spans["Store"]
    retain_store = retain(start, visit, f[2], a, d, fwd=True)
    stored = push(g, visit, common, retain_store["next"], a, retain_store["end"])
    a, d, start = spans["Load"]
    p = match(start, "$end = move ($pair.0: i64); $p = &$vec; $slice = <Vec<AvailableValue> as Deref>::deref(move $p)"
              + EDGE, pair=d["pair"], vec=visit["vec"])
    it = match(g[p["next"]], "$it = core::slice::<impl [AvailableValue]>::iter(copy $slice)" + EDGE, slice=p["slice"])
    rev = match(g[it["next"]], "$rev = <std::slice::Iter<'_, AvailableValue> as Iterator>::rev(move $it)"
                + EDGE, it=it["it"])
    found = match(g[rev["next"]], "$p = &mut $rev; $l = &$x; $r = &$end; "
                  f"$pred = {f[1]} {{ start: move $l, end: move $r }}; "
                  f"$opt = <Rev<std::slice::Iter<'_, AvailableValue>> as Iterator>::find::<{f[1]}>(move $p, move $pred)"
                  + EDGE, rev=rev["rev"], x=a["x"], end=p["end"])
    branch = match(g[found["next"]], "$d = discriminant($opt); switchInt(move $d) -> [1: @ok, 0: @miss, otherwise: @bad];",
                   opt=found["opt"])
    loaded = push(g, visit, common, branch["miss"], a, p["end"])
    hit = match(g[branch["ok"]], "$value = copy (($opt as Some).0: &mir_opt::memory::AvailableValue); "
                "$start = copy ((*$value).0: i64); $flag = %op(copy $x, move $start); " + BRANCH,
                opt=found["opt"], x=a["x"])
    size = match(blocks(text, RUN + "::promoted[0]", const=True)["bb0"], "$s = mir::OpSize::%tag; _0 = &$s; return;")
    return (horizon(text, RUN), *overlap(text, RUN, True), OPS[hit["op"]], size["tag"].removeprefix("S"),
            *replacement(g, visit, common, a, p["end"], hit), loaded, *overlap(text, RUN, False), stored)


def eliminate(text):
    g, visit, common, f, spans = dispatch(text, DSE)
    a, d, start = spans["Load"]
    read = retain(start, visit, f[2], a, d)
    match(g[read["next"]], "$u = const (); goto -> @again;", **common)
    a, d, start = spans["Store"]
    kept = retain(start, visit, f[1], a, d, store=True)
    add = match(g[kept["next"]], "$p = &mut $vec; $row = (copy $x, copy $end, copy $pos); "
                f"$v = Vec::<{PENDING}>::push(move $p, move $row)" + EDGE,
                vec=visit["vec"], x=a["x"], end=kept["end"], pos=visit["pos"])
    match(g[add["next"]], "$u = const (); goto -> @again;", **common)
    match(g[visit["done"]], "$i = const 0_usize; $p = &mut ((*$b).2: std::vec::Vec<mir::MInst>); "
          f"$w = &$dead; $n = &mut $i; $pred = {f[3]} {{ dead: move $w, index: move $n }}; "
          f"$u = Vec::<mir::MInst>::retain::<{f[3]}>(move $p, move $pred)" + EDGE, dead=kept["dead"])
    final = blocks(text, DSE + "::{closure#3}")
    bit = match(final["bb0"], "$vec = no_retag copy ((*_1).0: &std::vec::Vec<bool>); "
                "$n = no_retag copy ((*_1).1: &mut usize); $i = copy (*$n); "
                "$v = <Vec<bool> as Index<usize>>::index(copy $vec, move $i) -> [return: @next, unwind continue];")
    nxt = match(final[bit["next"]], "$flag = copy (*$v); _0 = Not(move $flag); "
                "$n = no_retag copy ((*_1).1: &mut usize); "
                "$p = AddWithOverflow(copy (*$n), const 1_usize); "
                "$m = no_retag copy ((*_1).1: &mut usize); "
                'assert(!move ($p.1: bool), "attempt to compute `{} + {}`, which would overflow", '
                'copy (*$m), const 1_usize) -> [success: @next, unwind continue];', v=bit["v"])
    match(final[nxt["next"]], "$n = no_retag copy ((*_1).1: &mut usize); (*$n) = move ($p.0: usize); return;", p=nxt["p"])
    return horizon(text, DSE), *overlap(text, DSE, True), *overlap(text, DSE, False)


def from_mir(text):
    return forwarding(text), eliminate(text)


def emit(rules):
    fwd, dead = rules
    distance, left, right, same, bits, end, stride, width, loaded, lo, hi, stored = fwd
    limit, l, r, x, y = dead
    return f"""
namespace Optimizer.Projected

def armFind (a b start stop : Int) := decide (a {LEAN[left]} start ∧ stop {LEAN[right]} b)
def armClear (a b start stop : Int) := decide (b {LEAN[lo]} start ∨ stop {LEAN[hi]} a)
def armCover (start stop a b : Int) := decide (start {LEAN[l]} a ∧ b {LEAN[r]} stop)
def armRead (a b start stop : Int) := decide (b {LEAN[x]} start ∨ stop {LEAN[y]} a)
def armReuse (i j : Nat) := decide (i - j ≤ {distance})
def armPending (i j : Nat) := decide (i - j ≤ {limit})

def armMove (start stop a b : Int) (w : Nat) (zero : Bool) :=
  decide (start {LEAN[same]} a ∧ (w = {bits} ∨ (zero = true ∧ stop {LEAN[end]} b)))
def armField (start a : Int) (bytes : Nat) :=
  (((start - a) * {stride}).toNat % 256, (bytes * {width}) % 256)
def armLoaded := {loaded}
def armStored := {stored}

theorem arm_find (a b start stop : Int) :
    armFind a b start stop = decide (a ≤ start ∧ stop ≤ b) := by rfl
theorem arm_clear (a b start stop : Int) :
    armClear a b start stop = decide (b ≤ start ∨ stop ≤ a) := by rfl
theorem arm_cover (start stop a b : Int) :
    armCover start stop a b = decide (start ≤ a ∧ b ≤ stop) := by rfl
theorem arm_read (a b start stop : Int) :
    armRead a b start stop = decide (b ≤ start ∨ stop ≤ a) := by rfl
theorem arm_window (i j : Nat) :
    (armReuse i j, armPending i j) = (decide (i - j ≤ 16), decide (i - j ≤ 16)) := by rfl
theorem arm_move (start stop a b : Int) (w : Nat) (zero : Bool) :
    armMove start stop a b w zero =
    decide (start = a ∧ (w = 64 ∨ (zero = true ∧ stop = b))) := by rfl
theorem arm_field (start a : Int) (bytes : Nat) :
    armField start a bytes = (((start - a) * 8).toNat % 256, (bytes * 8) % 256) := by rfl
theorem arm_zero : (armLoaded, armStored) = (true, false) := by rfl

#print axioms arm_find
#print axioms arm_clear
#print axioms arm_cover
#print axioms arm_read
#print axioms arm_window
#print axioms arm_move
#print axioms arm_field
#print axioms arm_zero
end Optimizer.Projected
"""
