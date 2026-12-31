"""Read the packed pending/undefined segment operations from commit_ops."""

import re

from dce_rules import BRANCH, CALL
from typed_rules import COMPARISONS, blocks, body, check_inputs, find, headers, match, unique

RANGE = "std::ops::Range<usize>"
INDEX = "<Vec<usize> as Index<usize>>::index"
DIV = ('$zero = Eq(const 64_usize, const 0_usize); assert(!move $zero, '
       '"attempt to divide `{}` by zero", copy $bit) -> [success: @div, unwind continue];')
REM = ('$zero = Eq(const 64_usize, const 0_usize); assert(!move $zero, '
       '"attempt to calculate the remainder of `{}` with a divisor of zero", copy $bit) '
       '-> [success: @rem, unwind continue];')
SHIFT = ('$n = Rem(copy $bit, const 64_usize); $ok = Lt(copy $n, const 64_usize); '
         'assert(move $ok, "attempt to shift left by `{}`, which would overflow", '
         'copy $n) -> [success: @mask, unwind continue];')
CHECK = ('$ok = Lt(copy $i, copy $size); assert(move $ok, "index out of bounds: the length is {} '
         'but the index is {}", move $size, copy $i) -> [success: @access, unwind continue];')
INC = ('$sum = AddWithOverflow(copy $j, const 1_usize); assert(!move ($sum.1: bool), '
       '"attempt to compute `{} + {}`, which would overflow", copy $j, const 1_usize) '
       '-> [success: @inc, unwind continue];')


def method(text, name):
    return unique((s[3:-1] for s in headers(text) if s.startswith("fn passes::memory::commit_ops::<impl at ")
                   and s.endswith(f">::{name}(")), name)


def from_source(function, one, path):
    put, clear = one(
        r"\{forbitinrange\{letmask=1u64<<\(bit%64\);ifset\{bits\[bit/64\]([|&^])=mask;\}"
        r"else\{bits\[bit/64\]([|&^])=!mask;\}\}\}$", function(path, "update_segments", numeric_division=True))
    def read(name):
        code = one(rf"(?ms)^\x20{{4}}fn\s+{name}\(.*?^\x20{{4}}\}}", path.read_text())
        return "".join(re.sub(r"//[^\n]*", "", code).split())
    present = r"ifwritten\[bit/64\]&\(1u64<<\(bit%64\)\)(!=|==)0\{hazards\.insert\(address,"
    left, right, test, lo, hi = one(
        r"forindexin0\.\.endpoints\.len\(\)-1\{letsegment_start=endpoints\[index\];"
        r"letsegment_end=endpoints\[index\+1\];ifstart(>=|>)segment_end\|\|end(<=|<)segment_start"
        r"\{continue;\}letbit=base\+index;" + present +
        r"start\.(max|min)\(segment_start\),end\.(min|max)\(segment_end\)\);\}\}\}$",
        read("record_observation"))
    pending = one(
        r"forindexin0\.\.endpoints\.len\(\)-1\{letbit=base\+index;" + present +
        r"endpoints\[index\],endpoints\[index\+1\]\);\}\}\}\}$", read("record_pending"))
    return put, clear, left, right, test, lo, hi, pending


def update(text):
    name = "update_segments"
    check_inputs(text, name, bits="_1", range="_2", set="_3")
    g = blocks(text, name)
    start = match(g["bb0"], f"$iter = <{RANGE} as IntoIterator>::into_iter(copy _2)" + CALL)
    loop = match(g[start["next"]], "$it = move $iter; goto -> @loop;", iter=start["iter"])
    step = match(g[loop["loop"]], f"$p = &mut $it; $v = <{RANGE} as Iterator>::next(copy $p)" + CALL,
                 it=loop["it"])
    tag = match(g[step["next"]], "$d = discriminant($v); switchInt(move $d) -> "
                "[0: @done, 1: @write, otherwise: @bad];", v=step["v"])
    match(g[tag["done"]], "_0 = const (); return;")
    rem = match(g[tag["write"]], "$bit = copy (($v as Some).0: usize); " + REM, v=step["v"])
    offset = match(g[rem["rem"]], SHIFT, bit=rem["bit"])
    split = match(g[offset["mask"]], "$m = Shl(const 1_u64, move $n); switchInt(copy _3) -> "
                  "[0: @clear, otherwise: @put];", n=offset["n"])
    check_inputs(text, name, bit=rem["bit"], mask=split["m"])

    def write(key, prefix, operand):
        div = match(g[split[key]], prefix + DIV, bit=rem["bit"], m=split["m"])
        idx = match(g[div["div"]], "$i = Div(copy $bit, const 64_usize); $p = &raw const (fake) (*_1); "
                    "$size = PtrMetadata(move $p); " + CHECK, bit=rem["bit"])
        rule = match(g[idx["access"]], "(*_1)[$i] = %op(copy (*_1)[$i], " + operand + "); goto -> @loop;",
                     i=idx["i"], loop=loop["loop"], m=split["m"], **div)
        return {"BitOr": "|", "BitAnd": "&", "BitXor": "^"}[rule["op"]]
    return write("put", "", "copy $m"), write("clear", "$other = Not(copy $m); ", "move $other")


def present(g, div, bit, skip):
    idx = match(g[div], "$i = Div(copy $bit, const 64_usize); $size = PtrMetadata(copy _3); " + CHECK, bit=bit)
    rem = match(g[idx["access"]], "$w = copy (*_3)[$i]; " + REM, i=idx["i"], bit=bit)
    offset = match(g[rem["rem"]], SHIFT, bit=bit)
    test = match(g[offset["mask"]], "$m = Shl(const 1_u64, move $n); $v = BitAnd(move $w, move $m); "
                 "$flag = %op(move $v, const 0_u64); " + BRANCH, n=offset["n"], w=rem["w"], no=skip)
    return COMPARISONS[test["op"]], test["yes"]


def observation(text):
    name = method(text, "record_observation")
    g = blocks(text, name)
    loop = unique((k for k, v in g.items() if f"<{RANGE} as Iterator>::next(" in v), "observation loop")
    step = match(g[loop], f"$p = &mut $it; $v = <{RANGE} as Iterator>::next(copy $p)" + CALL)
    tag = match(g[step["next"]], "$d = discriminant($v); switchInt(move $d) -> "
                "[0: @done, 1: @write, otherwise: @bad];", v=step["v"])
    start = match(g[tag["write"]],
                  f"$j = copy (($v as Some).0: usize); $a = {INDEX}(copy $xs, copy $j)" + CALL, v=step["v"])
    inc = match(g[start["next"]], "$lo = copy (*$a); " + INC, a=start["a"], j=start["j"])
    stop = match(g[inc["inc"]], f"$k = move ($sum.0: usize); $b = {INDEX}(copy $xs, move $k)" + CALL,
                 sum=inc["sum"], xs=start["xs"])
    left = match(g[stop["next"]], "$hi = copy (*$b); $flag = %op(copy _5, copy $hi); " + BRANCH, b=stop["b"], yes=loop)
    right = match(g[left["no"]], "$flag = %op(copy _6, copy $lo); " + BRANCH, lo=inc["lo"], yes=loop)
    pos = match(g[right["no"]], "$bit = <&usize as std::ops::Add<usize>>::add(copy $base, copy $j)" + CALL,
                j=start["j"])
    check_inputs(text, name, hazards="_2", written="_3", address="_4", start="_5", end="_6",
                 index=start["j"], endpoints=start["xs"], base=pos["base"], bit=pos["bit"])
    div = match(g[pos["next"]], DIV, bit=pos["bit"])
    op, hit = present(g, div["div"], pos["bit"], loop)
    low = match(g[hit], "$a = <usize as Ord>::%op(copy _5, copy $lo)" + CALL, lo=inc["lo"])
    high = match(g[low["next"]], "$b = <usize as Ord>::%op(copy _6, copy $hi)" + CALL, hi=left["hi"])
    match(g[high["next"]], "$u = DirectStableStoreHazards::insert(copy _2, copy _4, move $a, move $b)" + CALL,
          a=low["a"], b=high["b"], next=loop)
    return COMPARISONS[left["op"]], COMPARISONS[right["op"]], op, low["op"], high["op"]


def pending(text):
    name = method(text, "record_pending")
    g = blocks(text, name)
    start = match(find(g, " = AddWithOverflow(copy " + unique(re.findall(r"debug base => (_\d+);",
                  body(text, name)), "segment base") + ", copy "),
                  '$j = copy (($v as Some).0: usize); $sum = AddWithOverflow(copy $base, copy $j); '
                  'assert(!move ($sum.1: bool), "attempt to compute `{} + {}`, which would overflow", '
                  'copy $base, copy $j) -> [success: @inc, unwind continue];')
    div = match(g[start["inc"]], "$bit = move ($sum.0: usize); " + DIV, sum=start["sum"])
    loop = unique((k for k,v in g.items() if f"<{RANGE} as Iterator>::next(" in v), "segment loop")
    op, hit = present(g, div["div"], div["bit"], loop)
    load = match(g[hit], f"$a = {INDEX}(copy $xs, copy $j)" + CALL, j=start["j"])
    inc = match(g[load["next"]], "$lo = copy (*$a); " + INC, j=start["j"], a=load["a"])
    last = match(g[inc["inc"]], f"$k = move ($sum.0: usize); $b = {INDEX}(copy $xs, move $k)" + CALL,
                 sum=inc["sum"], xs=load["xs"])
    add = match(g[last["next"]], "$hi = copy (*$b); $u = DirectStableStoreHazards::insert("
                "copy _2, copy $addr, move $lo, move $hi)" + CALL, next=loop, b=last["b"], lo=inc["lo"])
    check_inputs(text, name, hazards="_2", written="_3", address=add["addr"], base=start["base"],
                 endpoints=load["xs"], bit=div["bit"], index=start["j"])
    return op


def from_mir(text):
    return *update(text), *observation(text), pending(text)


def emit(rules):
    put, clear, left, right, test, lo, hi, pending_test = rules
    bv = {"|": "|||", "&": "&&&", "^": "^^^"}
    rel = {"<": "<", "<=": "≤", ">=": "≥", ">": ">"}
    return f"""
namespace Optimizer.Projected

def segmentWrite (word : BitVec 64) (bit : Nat) (set : Bool) :=
  let mask := (1 : BitVec 64) <<< (bit % 64)
  if set then word {bv[put]} mask else word {bv[clear]} ~~~mask

def segmentRead (pending : Bool) (word : BitVec 64) (bit : Nat) :=
  let masked := word &&& ((1 : BitVec 64) <<< (bit % 64))
  if pending then masked {pending_test} 0 else masked {test} 0

def segmentClip (start stop a b : Nat) : Option (Nat × Nat) :=
  if start {rel[left]} b ∨ stop {rel[right]} a then none else some ({lo} start a, {hi} stop b)

theorem segment_write (word : BitVec 64) (i : Nat) (x : Bool) :
    segmentWrite word i x =
      if x then word ||| ((1 : BitVec 64) <<< (i % 64)) else word &&& ~~~((1 : BitVec 64) <<< (i % 64)) := by rfl
theorem segment_read (pending : Bool) (word : BitVec 64) (i : Nat) :
    segmentRead pending word i = ((word &&& ((1 : BitVec 64) <<< (i % 64))) != 0) := by cases pending <;> rfl
theorem segment_clip (start stop a b : Nat) :
    segmentClip start stop a b =
      if start ≥ b ∨ stop ≤ a then none else some (max start a, min stop b) := by rfl

#print axioms segment_write
#print axioms segment_read
#print axioms segment_clip
end Optimizer.Projected
"""
