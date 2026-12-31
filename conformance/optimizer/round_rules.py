"""Dense round-trip hazard filters and final retain_mut actions.

The packed guard operations are projected separately in segment_rules.
The conversion between the Rust maps and the logical layout is trusted.
"""

import re

from dce_rules import BRANCH, CALL, EDGE, boolean, graph
from store_rules import ADDR, FULL, HASH, REGION, REGION_FULL
from typed_rules import blocks, check_inputs, find, match

PASS = "eliminate_working_round_trip_impl"
MAP = f"std::collections::HashMap<{FULL}, {REGION_FULL}, {HASH}>"
MAP_IMPL = f"std::collections::HashMap::<{ADDR}, {REGION}, BuildHasherDefault<FxHasher>>"
HAZARDS = "optimizer::passes::memory::commit_ops::DirectStableStoreHazards"


def from_source(function, one, path):
    s = function(path, PASS)
    flags = one(
        r"letunsafe_after_store=super::commit_ops::direct_stable_store_hazards\(eu\);"
        r"stable_addrs\.retain\(\|addr,_\|(!?)unsafe_after_store\.contains_addr\(\*addr\)\);"
        r"sparse_stable_addrs\.retain\(\|addr,_\|!unsafe_after_store\.contains_addr\(\*addr\)\);"
        r"if!stable_addrs\.is_empty\(\)\{letundefined=super::commit_ops::uninitialized_working_observations\(eu\);"
        r"stable_addrs\.retain\(\|addr,_\|(!?)undefined\.contains_addr\(\*addr\)\);\}",
        s,
    )
    keep = []
    for src, dst in (("STABLE", "WORKING"), ("WORKING", "STABLE")):
        keep.append(boolean(one(
            rf"ifsrc\.region=={src}_REGION&&dst\.region=={dst}_REGION\{{letabs=src\.absolute_addr\(\);"
            r"ifstable_addrs\.contains_key\(&abs\)\{return(true|false);\}\}",
            s,
        )))
    for op in ("Load(_,addr,_,_)", "Store(addr,_,_,_,_,_)"):
        one(
            re.escape("SIRInstruction::" + op + "ifaddr.region==WORKING_REGION=>{"
                      "letabs=addr.absolute_addr();ifletSome(stable)=stable_addrs.get(&abs){"
                      "*addr=*stable;}true}"),
            s,
        )
    return tuple(map(bool, flags)), tuple(keep)


def filter_rule(text, g, index, method, field, rule):
    hazards = match(find(g, "= " + method + "("), "$a = &(*_1); $h = " + method + "(move $a)" + EDGE)
    binding = match(
        g[hazards["next"]], "$map = &mut $table; $p = &$h; $f = " + rule + " { " + field +
        ": move $p }; $ok = " + MAP_IMPL + "::retain::<" + rule + ">(move $map, move $f)" + EDGE,
        h=hazards["h"],
    )
    check_inputs(text, PASS, stable_addrs=binding["table"], **{field: hazards["h"]})
    name = PASS + f"::{{closure#{index}}}"
    check_inputs(text, name, addr="_2", **{field: "(*((*_1).0: &" + HAZARDS + "))"})
    closure = blocks(text, name)
    lookup = match(
        closure["bb0"], "$obj = no_retag copy ((*_1).0: &" + HAZARDS + "); $a = copy (*_2); "
        "$found = DirectStableStoreHazards::contains_addr(copy $obj, move $a)" + CALL,
    )
    end = closure[lookup["next"]]
    negate = end.startswith("_0 = Not(")
    expr = "Not(move $found)" if negate else "move $found"
    match(end, "_0 = " + expr + "; return;", found=lookup["found"])
    return negate


def lookup(g, block, addr, method):
    absolute = match(g[block], "$r = &(*$addr); $k = RegionedAbsoluteAddrBase::<StateObjectId>::"
                     "absolute_addr(move $r)" + CALL, addr=addr)
    return match(
        g[absolute["next"]], "$map = no_retag copy ((*_1).0: &" + MAP + "); $p = &$k; $hit = "
        + MAP_IMPL + "::" + method + "::<" + ADDR + ">(copy $map, copy $p)" + CALL, k=absolute["k"],
    )


def region(obj, tag):
    return ("$r = copy ((*" + obj + ").0: u32); $cmp = Eq(move $r, const celox_design::" + tag +
            "_REGION); switchInt(move $cmp) -> [0: @miss, otherwise: @next];")


def commit(g, block, ret):
    fields = (
        "$src = &mut (((*_2) as Commit).0: " + REGION_FULL + "); "
        "$dst = &mut (((*_2) as Commit).1: " + REGION_FULL + "); "
    )
    first = match(g[block], fields + region("$src", "STABLE"))
    second = match(g[first["miss"]], region(first["src"], "WORKING"))
    for test, dst in ((first, "WORKING"), (second, "STABLE")):
        check = match(g[test["next"]], region(first["dst"], dst), miss=test["miss"])
        held = lookup(g, check["next"], first["src"], "contains_key")
        arm = match(g[held["next"]], BRANCH, flag=held["hit"], no=test["miss"])
        yield boolean(match(g[arm["yes"]], "_0 = const %value; goto -> @ret;", ret=ret)["value"])


def redirect(g, op, index, block, ret):
    arg = match(
        g[block], "$a = &mut (((*_2) as " + op + f").{index}: " + REGION_FULL + "); "
        "$p = &$a; $ptr = no_retag copy (*$p); " + region("$ptr", "WORKING"),
    )
    result = lookup(g, arg["next"], arg["a"], "get")
    case = match(
        g[result["next"]], "$d = discriminant($hit); "
        "switchInt(move $d) -> [1: @some, 0: @keep, otherwise: @bad];", hit=result["hit"],
    )
    match(
        g[case["some"]], "$p = copy (($hit as Some).0: &" + REGION_FULL + "); "
        "$stable = copy (*$p); (*$a) = move $stable; goto -> @keep;",
        hit=result["hit"], a=arg["a"], keep=case["keep"],
    )
    match(g[case["keep"]], "_0 = const true; goto -> @ret;", ret=ret)


def from_mir(text):
    g = graph(text, PASS, old=6, uninit=8, applyRule=9)
    flags = (
        filter_rule(text, g, 6, "direct_stable_store_hazards", "unsafe_after_store", "old"),
        filter_rule(text, g, 8, "uninitialized_working_observations", "undefined", "uninit"),
    )
    binding = match(
        find(g, "::retain_mut::<applyRule>"), "$b = move (($item as Some).0: &mut celox_sir::BasicBlock<"
        + REGION_FULL + ">); $vec = &mut ((*$b).2: std::vec::Vec<celox_sir::SIRInstruction<"
        + REGION_FULL + ">>); $s = &$table; $sp = &$sparse; $f = applyRule { stable_addrs: move $s, "
        "sparse_stable_addrs: move $sp }; $ok = Vec::<celox_sir::SIRInstruction<" + REGION +
        ">>::retain_mut::<applyRule>(move $vec, move $f)" + EDGE,
    )
    check_inputs(text, PASS, stable_addrs=binding["table"], sparse_stable_addrs=binding["sparse"])
    g = blocks(text, PASS + "::{closure#9}")
    tag = match(g["bb0"], "$d = discriminant((*_2)); switchInt(move $d) -> "
                "[3: @load, 4: @store, 5: @commit, otherwise: @keep];")
    ret = match(g[tag["keep"]], "_0 = const true; goto -> @ret;")["ret"]
    match(g[ret], "return;")
    redirect(g, "Load", 1, tag["load"], ret)
    redirect(g, "Store", 0, tag["store"], ret)
    return flags, tuple(commit(g, tag["commit"], ret))


def emit(data):
    (old, uninit), (seed, publish) = data
    return f"""
namespace Optimizer.Projected

def canRedirect (old uninitialized : Bool) : Bool :=
  {"!" if old else ""}old && {"!" if uninit else ""}uninitialized

def keepCopy (seed eligible : Bool) : Bool :=
  if eligible then (if seed then {str(seed).lower()} else {str(publish).lower()}) else true

def redirect (a : Nat) (toStable : Option Nat) : Nat := toStable.getD a

theorem can_redirect (old uninit : Bool) :
    canRedirect old uninit = (!old && !uninit) := by rfl

theorem copy_removed (seed eligible : Bool) :
    keepCopy seed eligible = !eligible := by cases eligible <;> cases seed <;> rfl

#print axioms can_redirect
#print axioms copy_removed

end Optimizer.Projected
"""
