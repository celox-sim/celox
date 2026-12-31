"""Local store forwarding. Inspect both range probes and the Boolean OR alias."""

import re

from dce_rules import BRANCH, CALL, EDGE
from typed_rules import blocks, check_inputs, closure_type, find, match, unique

FUNCTION = "forward_and_simplify_with_known_two_state"
ENTRY = ("optimizer::passes::memory::pass_store_load_forwarding::"
         "forward_and_simplify_with_known_two_state::StoreEntry")
RANGE = "std::collections::BTreeMap::<usize, StoreEntry>"
BACK = ("<std::collections::btree_map::Range<'_, usize, StoreEntry> "
        "as DoubleEndedIterator>::next_back")
REGISTER = "celox_sir::RegisterId"
LOOKUP = ("std::collections::HashMap::<celox_sir::RegisterId, celox_sir::RegisterType, "
          "BuildHasherDefault<FxHasher>>::get::<celox_sir::RegisterId>")
INSERT = ("std::collections::HashMap::<celox_sir::RegisterId, celox_sir::RegisterId, "
          "BuildHasherDefault<FxHasher>>::insert")


def from_source(function, one, path, analysis):
    size, method = one(
        r"\{four_state\|\|load_width(>|>=)64\|\|known\.(is_none_or|is_some_and)"
        r"\(\|set\|set\.contains\(&source\)\)\}$", function(analysis, "can_forward_planes"))
    src = function(path, FUNCTION)
    overlap = one(
        re.escape("letSome(store_end)=off.checked_add(*width)else{known_stores.remove(addr);continue;};"
                  "if*width==0{continue;}letranges=known_stores.entry(*addr).or_default();"
                  "letmutoverlapping=Vec::new();ifletSome((&start,entry))=ranges.range(..=off)"
                  ".next_back()&&start+entry.width") + "(>|>=)" +
        re.escape("off{overlapping.push(start);}overlapping.extend(ranges.range(off..store_end)"
                  ".map(|(&start,_)|start));overlapping.sort_unstable();overlapping.dedup();"
                  "forstartinoverlapping{ranges.remove(&start);}ranges.insert(off,StoreEntry{"
                  "src:*src,width:*width,},);"), src,
    )
    within = one(
        re.escape("letSome(load_end)=off.checked_add(*width)else{continue;};"
                  "ifletSome((&store_offset,entry))=known_stores.get(addr).and_then("
                  "|ranges|ranges.range(..=off).next_back())&&load_end") + "(<|<=)" +
        re.escape("store_offset+entry.width&&super::sir_analysis::can_forward_planes("
                  "four_state,*width,entry.src,known_two_state,){ifstore_offset==off&&entry.width==*width"
                  "&&forwarding_types_are_compatible(register_map.get(dst),register_map.get(&entry.src),"
                  "*width,four_state,){aliases.insert(*dst,entry.src);}elseif"
                  "forwarding_slice_types_are_compatible(register_map.get(dst),register_map.get(&entry.src),"
                  "*width,entry.width,four_state,){*inst=SIRInstruction::Slice(*dst,entry.src,"
                  "off-store_offset,*width);}}"), src,
    )
    same = one(
        re.escape("BinaryOp::Or|BinaryOp::LogicOr=>{iflhs==rhs{ifregister_map.get(dst)") +
        "(==|!=)" + re.escape("register_map.get(lhs){aliases.insert(*dst,*lhs);}else{"
                             "boolean_definitions.insert(*dst,BooleanExpression::Same(*lhs));}}"), src,
    )
    return overlap, within, same, size, method == "is_none_or"


def checked_end(text, g, read):
    guards = [v for v in g.values() if "core::num::<impl usize>::checked_add(" in v]
    label = "load_end" if read else "store_end"
    hits = []
    for code in guards:
        add = match(code, "$n = copy (*$width); "
                    "$v = core::num::<impl usize>::checked_add(copy $off, move $n)" + EDGE)
        guard = match(g[add["next"]], "$tag = discriminant($v); switchInt(move $tag) -> "
                      "[1: @yes, 0: @no, otherwise: @bad];", v=add["v"])
        out = match(g[guard["yes"]].split("; ")[0], "$hi = copy (($v as Some).0: usize)", v=add["v"])
        if (label == "load_end") == ("::get::<" in g[guard["yes"]]):
            check_inputs(text, FUNCTION, off=add["off"], width=add["width"], **{label: out["hi"]})
            hits.append((add, guard, out["hi"]))
    return unique(hits, label)


def unpack(block, opt):
    pair = "(&usize, &" + ENTRY + ")"
    return match(block, "$ptr = no_retag copy ((($opt as Some).0: " + pair + ").0: &usize); "
                 "$start = copy (*$ptr); $e = copy ((($opt as Some).0: " + pair + ").1: &" + ENTRY +
                 "); $n = copy ((*$e).1: usize); $sum = AddWithOverflow(copy $start, copy $n); "
                 'assert(!move ($sum.1: bool), "attempt to compute `{} + {}`, which would overflow", '
                 'copy $start, move $n) -> [success: @ok, unwind: @cleanup];', opt=opt)


def invalidate(text, g):
    add, guard, hi = checked_end(text, g, False)
    step = match(g[guard["yes"]], "$hi = copy (($v as Some).0: usize); $n = copy (*$width); "
                 "$flag = Eq(move $n, const 0_usize); " + BRANCH, hi=hi, v=add["v"], width=add["width"])
    table = ("std::collections::HashMap::<RegionedAbsoluteAddrBase<StateObjectId>, "
             "std::collections::BTreeMap<usize, StoreEntry>, BuildHasherDefault<FxHasher>>")
    drop = match(g[guard["no"]], "$map = &mut $stores; $ptr = &(*$addr); $old = " + table +
                 "::remove::<RegionedAbsoluteAddrBase<StateObjectId>>(move $map, move $ptr)" + EDGE)
    check_inputs(text, FUNCTION, known_stores=drop["stores"], addr=drop["addr"])
    match(g[drop["next"]], "drop($old)" + EDGE, old=drop["old"], next=step["yes"])
    scan = match(find(g, "RangeToInclusive::<usize>"),
                 "$init = const true; $t = &(*$ranges); $r = std::ops::RangeToInclusive::<usize> "
                 "{ end: copy $off }; $iter = " + RANGE + "::range::<usize, std::ops::RangeToInclusive"
                 "<usize>>(move $t, move $r)" + EDGE, off=add["off"])
    prev = match(g[scan["next"]], "$ptr = &mut $iter; $opt = " + BACK + "(move $ptr)" + EDGE,
                 iter=scan["iter"])
    test = match(g[prev["next"]], "$tag = discriminant($opt); switchInt(move $tag) -> "
                 "[1: @yes, 0: @no, otherwise: @bad];", opt=prev["opt"])
    e = unpack(g[test["yes"]], prev["opt"])
    comp = match(g[e["ok"]], "$stop = move ($sum.0: usize); $flag = %op(move $stop, copy $off); "
                 + BRANCH, sum=e["sum"], off=add["off"], no=test["no"])
    push = match(g[comp["yes"]], "$v = &mut $items; $u = Vec::<usize>::push(move $v, copy $start)"
                 + EDGE, start=e["start"])
    match(g[test["no"]], "$v = &mut $items; $t = &(*$ranges); $r = std::ops::Range::<usize> "
          "{ start: copy $off, end: copy $hi }; $iter = " + RANGE +
          "::range::<usize, std::ops::Range<usize>>(move $t, move $r)" + EDGE,
          items=push["items"], ranges=scan["ranges"], off=add["off"], hi=hi)
    insert = match(find(g, "StoreEntry { src:"), "$x = copy (*$src); $n = copy (*$width); "
                   "$value = StoreEntry { src: move $x, width: move $n }; $u = " + RANGE +
                   "::insert(copy $ranges, copy $off, move $value)" + EDGE,
                   ranges=scan["ranges"], off=add["off"], width=add["width"])
    check_inputs(text, FUNCTION, start=e["start"], entry=e["e"], ranges=scan["ranges"],
                 src=insert["src"], overlapping=push["items"])
    return comp["op"]


def load(text, g):
    add, guard, hi = checked_end(text, g, True)
    name = FUNCTION + "::{closure#1}"
    closure = closure_type(text, name)
    cg = blocks(text, name)
    scan = match(cg["bb0"], "$ptr = no_retag copy (_1.0: &usize); $end = copy (*$ptr); "
                 "$r = std::ops::RangeToInclusive::<usize> { end: move $end }; $iter = " + RANGE +
                 "::range::<usize, std::ops::RangeToInclusive<usize>>(copy _2, move $r)" + CALL)
    last = match(cg[scan["next"]], "$ptr = &mut $iter; _0 = " + BACK + "(move $ptr)" + CALL,
                 iter=scan["iter"])
    match(cg[last["next"]], "return;")
    call = match(find(g, "::and_then::<(&usize, &StoreEntry)"),
                 "$ptr = &$off; $f = $closure { off: move $ptr }; "
                 "$opt = Option::<&std::collections::BTreeMap<usize, StoreEntry>>::and_then::<"
                 "(&usize, &StoreEntry), $closure>(move $map, move $f)" + EDGE,
                 off=add["off"], closure=closure)
    test = match(g[call["next"]], "$tag = discriminant($opt); switchInt(move $tag) -> "
                 "[1: @yes, 0: @no, otherwise: @bad];", opt=call["opt"], no=guard["no"])
    e = unpack(g[test["yes"]], call["opt"])
    comp = match(g[e["ok"]], "$stop = move ($sum.0: usize); $flag = %op(copy $hi, move $stop); "
                 + BRANCH, sum=e["sum"], hi=hi, no=guard["no"])
    can = match(g[comp["yes"]], "$n = copy (*$width); $s = copy ((*$e).0: " + REGISTER +
                "); $flag = can_forward_planes(copy _3, move $n, move $s, copy _4)" + EDGE,
                width=add["width"], e=e["e"])
    check_inputs(text, FUNCTION, four_state="_3", known_two_state="_4")
    mode = match(g[can["next"]], BRANCH, flag=can["flag"], no=guard["no"])
    exact = match(g[mode["yes"]], "$flag = Eq(copy $start, copy $off); " + BRANCH,
                  start=e["start"], off=add["off"])
    match(g[exact["yes"]], "$size = copy ((*$e).1: usize); $n = copy (*$width); "
          "$flag = Eq(move $size, move $n); " + BRANCH, e=e["e"], width=add["width"], no=exact["no"])
    alias = match(
                  unique((b for b in g.values() if INSERT in b and "((*" + e["e"] + ").0:" in b),
                         "exact store forwarding"),
                  "$map = &mut $aliases; $d = copy (*$dst); $src = copy ((*$e).0: " + REGISTER +
                  "); $u = " + INSERT + "(move $map, move $d, move $src)" + EDGE, e=e["e"])
    start = match(find(g, "SubWithOverflow("),
                  "$d = copy (*$dst); $src = copy ((*$e).0: " + REGISTER +
                  "); $sub = SubWithOverflow(copy $off, copy $start); "
                  'assert(!move ($sub.1: bool), "attempt to compute `{} - {}`, which would overflow", '
                  'copy $off, copy $start) -> [success: @ok, unwind: @cleanup];',
                  e=e["e"], off=add["off"], start=e["start"], dst=alias["dst"])
    match(g[start["ok"]], "$low = move ($sub.0: usize); $n = copy (*$width); "
          "$out = celox_sir::SIRInstruction::<RegionedAbsoluteAddrBase<StateObjectId>>::Slice("
          "move $d, move $src, move $low, move $n); drop((*$inst))" + EDGE,
          width=add["width"], d=start["d"], src=start["src"], sub=start["sub"])
    check_inputs(text, FUNCTION, store_offset=e["start"], entry=e["e"],
                 aliases=alias["aliases"], dst=alias["dst"])
    return comp["op"]


def boolean(text, g):
    same = match(unique((b for b in g.values() if "<&mut celox_sir::RegisterId as PartialEq>::eq" in b
                         and "as Mux" not in b), "OR operands"),
                 "$l = &$lhs; $r = &$rhs; $flag = <&mut celox_sir::RegisterId as PartialEq>"
                 "::eq(move $l, move $r)" + EDGE)
    branch = match(g[same["next"]], BRANCH, flag=same["flag"])
    dst = match(g[branch["yes"]], "$ptr = &(*$dst); $value = " + LOOKUP +
                "(copy _2, move $ptr)" + EDGE)
    lhs = match(g[dst["next"]], "$to = &$value; $ptr = &(*$lhs); $from = " + LOOKUP +
                "(copy _2, move $ptr)" + EDGE, value=dst["value"], lhs=same["lhs"])
    eq = match(g[lhs["next"]], "$src = &$from; $flag = <Option<&celox_sir::RegisterType> as "
               "PartialEq>::%op(move $to, move $src)" + EDGE, to=lhs["to"], **{"from": lhs["from"]})
    selected = match(g[eq["next"]], BRANCH, flag=eq["flag"])
    alias = match(g[selected["yes"]], "$map = &mut $aliases; $d = copy (*$dst); $x = copy (*$lhs); "
                  "$u = " + INSERT + "(move $map, move $d, move $x)" + EDGE,
                  dst=dst["dst"], lhs=same["lhs"])
    check_inputs(text, FUNCTION, lhs=same["lhs"], rhs=same["rhs"], dst=dst["dst"], aliases=alias["aliases"])
    return eq["op"]


def planes(text):
    name = "can_forward_planes"
    check_inputs(text, name, four_state="_1", load_width="_2", source="_3", known="_4")
    g = blocks(text, name)
    mode = match(g["bb0"], "switchInt(copy _1) -> [0: @test, otherwise: @safe];")
    size = match(g[mode["test"]], "$flag = %op(copy _2, const 64_usize); " + BRANCH, yes=mode["safe"])
    ret = match(g[mode["safe"]], "_0 = const true; goto -> @end;")
    match(g[ret["end"]], "return;")
    closure = name + "::{closure#0}"
    table = f"std::collections::HashSet<{REGISTER}, BuildHasherDefault<FxHasher>>"
    allow = match(g[size["no"]], "$p = &_3; $f = %ty { source: move $p }; "
                  f"_0 = Option::<&{table}>::%method::<%ty>(copy _4, move $f)" + CALL,
                  ty=closure_type(text, closure), next=ret["end"])
    c = blocks(text, closure)
    has = match(c["bb0"], f"$r = no_retag copy (_1.0: &{REGISTER}); "
                f"_0 = std::collections::HashSet::<{REGISTER}, BuildHasherDefault<FxHasher>>::"
                f"contains::<{REGISTER}>(copy _2, copy $r)" + CALL)
    match(c[has["next"]], "return;")
    return {"Gt": ">", "Ge": ">="}[size["op"]], {"is_none_or": True, "is_some_and": False}[allow["method"]]


def from_mir(text):
    g = blocks(text, FUNCTION)
    ops = {"Gt": ">", "Ge": ">=", "Le": "<=", "Lt": "<", "eq": "==", "ne": "!="}
    return tuple(ops[f(text, g)] for f in (invalidate, load, boolean)) + planes(text)


def emit(rules):
    operators = {">": ">", ">=": "≥", "<=": "≤", "<": "<", "==": "=", "!=": "≠"}
    *comparisons, absent = rules
    overlap, within, same, width = (operators[x] for x in comparisons)
    return f"""
namespace Optimizer.Projected

def forwardPlanes (four : Bool) (width : Nat) (known : Option Bool) :=
  four || decide (width {width} 64) || known.getD {str(absent).lower()}

def previousStore (start bits k : Nat) := decide (start + bits {overlap} k)
def coversLoad (start bits stop : Nat) := decide (stop {within} start + bits)
def sliceStart (k start : Nat) := k - start
def sameOr (equalOperands sameType : Bool) := equalOperands && decide (sameType {same} true)

theorem forward_planes (four : Bool) (width : Nat) (known : Option Bool) :
    forwardPlanes four width known = (four || decide (64 < width) || known.getD true) := by rfl

theorem previous_store (start bits k : Nat) :
    previousStore start bits k = true ↔ k < start + bits := by
  simp [previousStore]

theorem covers_load (start bits stop : Nat) :
    coversLoad start bits stop = true ↔ stop ≤ start + bits := by
  simp [coversLoad]

theorem or_alias (operands types : Bool) :
    sameOr operands types = true ↔ operands = true ∧ types = true := by
  simp [sameOr]

#print axioms forward_planes
#print axioms previous_store
#print axioms covers_load
#print axioms or_alias
end Optimizer.Projected
"""
