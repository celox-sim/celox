"""Projection of implicit store reads, home lookup and dead-store retention."""

import re

from dce_rules import BRANCH, CALL, EDGE, graph
from typed_rules import COMPARISONS, blocks, check_inputs, closure_type, find, headers, match, unique

PASS = "eliminate_dead_stores"
RETAIN = PASS + "::{closure#10}"
HOME = PASS + "::{closure#0}"
ADDR = "AbsoluteAddrBase<StateObjectId>"
FULL = "celox_design::AbsoluteAddrBase<celox_design::StateObjectId>"
REGION = "Regioned" + ADDR
REGION_FULL = "celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>"
HASH = "std::hash::BuildHasherDefault<fxhash::FxHasher>"
SET = f"std::collections::HashSet<{FULL}, {HASH}>"
MAP = f"std::collections::HashMap<{FULL}, {FULL}, {HASH}>"


def from_source(function, one, path, effects):
    # Check how the read sets are populated, including aliases, all groups,
    # process and function bodies, parallel units and the opaque barrier.
    code = function(path, PASS)
    dynamic = "SIROffset::Dynamic(_)|SIROffset::Element{..}|SIROffset::ElementRun{..}"
    scan = (
        "lethome=|addr:AbsoluteAddr|shared_storage.get(&addr).copied().unwrap_or(addr);"
        "letexternally_live=externally_live.iter().map(|&addr|home(addr)).collect::<HashSet<_>>();"
        "letmutloaded_addrs:HashSet<AbsoluteAddr>=HashSet::default();"
        "letmutdynamic_addrs:HashSet<AbsoluteAddr>=HashSet::default();"
        "letall_eus=program.sir.updates.observe.iter()"
    )
    for group in ("Transition", "FromInputs", "Sample", "Publish"):
        scan += (f".chain(program.sir.updates.groups(celox_sir::UpdateEntry::{group})"
                 ".flat_map(|(_,units)|units),)")
    scan += (
        ".chain(program.sir.parallel.iter().flat_map(|parallel|parallel.units().map(|unit|&unit.unit)),)"
        ".chain(&program.sir.processes).chain(program.sir.functions.iter().map(|function|&function.unit));"
        "foreuinall_eus{forblockineu.blocks.values(){forinstin&block.instructions{matchinst{"
    )
    for arm, addr, tail in (("Load(_,addr", "addr", "_"), ("Commit(src,_", "src", "_,_")):
        scan += (
            f"SIRInstruction::{arm},offset,{tail})ifoffset.constant_bit_offset().is_some()=>"
            "{loaded_addrs.insert(home(" + addr + ".absolute_addr()));}"
            f"SIRInstruction::{arm},{dynamic},{tail},)=>"
            "{letkey=home(" + addr + ".absolute_addr());loaded_addrs.insert(key);dynamic_addrs.insert(key);}"
        )
    scan += (
        "other=>matchother.state_reads(){StateAccess::Objects(objects)=>{"
        "loaded_addrs.extend(objects.iter().map(|object|home(object.absolute_addr())));}"
        "StateAccess::Everything=>return,StateAccess::None|StateAccess::Access(_)=>{}},}}}}"
        "letparallel_comb=program.sir.parallel.iter_mut()"
        ".flat_map(|parallel|parallel.observe.iter_mut().map(|unit|&mutunit.unit));"
        "foreuinprogram.sir.updates.observe.iter_mut().chain(parallel_comb){"
        "forblockineu.blocks.values_mut(){block.instructions.retain(|inst|{matchinst{"
    )
    trigger = one(
        r"^pub\(crate\)fneliminate_dead_stores\(program:&mutOptimizationContext,"
        r"externally_live:&HashSet<AbsoluteAddr>,shared_storage:&HashMap<AbsoluteAddr,AbsoluteAddr>,\)\{"
        + re.escape(scan) +
        r"SIRInstruction::Store\(addr,offset,_,_,triggers,comb_capture_sites\)"
        r"ifoffset.constant_bit_offset\(\).is_some\(\)&&(!?)triggers\.is_empty\(\)"
        r"&&comb_capture_sites\.is_empty\(\)=>\{letabs=home\(addr.absolute_addr\(\)\);"
        r"externally_live\.contains\(&abs\)\|\|loaded_addrs\.contains\(&abs\)"
        r"\|\|dynamic_addrs\.contains\(&abs\)\}_=>true,\}\}\);\}\}\}$",
        code,
    )
    method = one(r"(?ms)^[ ]{4}pub[ ]fn[ ]state_reads\(.*?^[ ]{4}\}", effects.read_text())
    compact = re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", method))
    cmp = one(
        r"^pubfnstate_reads\(&self\)->StateAccess<'_,A>\{"
        r"ifself\.accesses_unknown_state\(\)\{returnStateAccess::Everything;\}"
        r"ifletSIRInstruction::Store\(addr,_,width,_,triggers,sites\)=self\{"
        r"letreads_old=if\*width(==|!=)0\{!triggers\.is_empty\(\)\}else\{!sites\.is_empty\(\)\};"
        r"ifreads_old\{returnStateAccess::Objects\(std::slice::from_ref\(addr\)\);\}\}"
        r"match\(self\.memory_read\(\),self\.call_effects\(\)\)\{"
        r"\(Some\(access\),_\)=>StateAccess::Access\(access\),"
        r"\(None,Some\(effects\)\)=>StateAccess::Objects\(&effects\.reads\),"
        r"\(None,None\)=>StateAccess::None,\}\}$",
        compact,
    )

    method = one(r"(?ms)^[ ]{4}pub[ ]fn[ ]overlaps\(.*?^[ ]{4}\}", effects.read_text())
    compact = re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", method))
    comparisons = one(
        r"^pubfnoverlaps\(&self,addr:&A,start:usize,width:usize\)->bool\{matchself\{"
        r"StateAccess::Access\(access\)=>\{access\.addr==addr&&access\.offset\.constant_bit_offset\(\)"
        r"\.is_none_or\(\|offset\|\{offset\.saturating_sub\(start\)(<|<=)width"
        r"&&start\.saturating_sub\(offset\)(<|<=)access\.width\}\)\}"
        r"_=>self\.touches\(addr\),\}\}$", compact,
    )
    return cmp, not trigger, comparisons


def overlap_predicate(text):
    return unique(
        (s[3:-1] for s in headers(text)
         if s.startswith("fn effects::<impl at ") and s.endswith(">::overlaps::{closure#0}(")),
        "StateAccess::overlaps predicate",
    )


def overlap(text):
    pred = overlap_predicate(text)
    name = pred.rsplit("::", 1)[0]
    g = blocks(text, name)
    access = "effects::MemoryAccess<'_, A>"
    tag = match(g["bb0"], "$d = discriminant((*_1)); switchInt(move $d) -> [1: @one, otherwise: @many];")
    end = match(g[tag["many"]], "_0 = StateAccess::<'_, A>::touches(copy _1, copy _2)" + CALL)
    match(g[end["next"]], "return;")
    eq = match(g[tag["one"]],
               f"$acc = &(((*_1) as Access).0: {access}); $a = &((*$acc).0: &A); $b = &_2; "
               "$v = <&A as PartialEq>::eq(move $a, move $b)" + CALL)
    test = match(g[eq["next"]], BRANCH, flag=eq["v"])
    match(g[test["no"]], "_0 = const false; goto -> @ret;", ret=end["next"])
    offset = match(g[test["yes"]], "$ptr = no_retag copy ((*$acc).1: &SIROffset); "
                   "$off = SIROffset::constant_bit_offset(copy $ptr)" + CALL, acc=eq["acc"])
    match(g[offset["next"]],
          "$x = &_3; $y = &_4; $f = $ty { start: move $x, width: move $y, access: copy $acc }; "
          "_0 = std::option::Option::<usize>::is_none_or::<$ty>(move $off, move $f)" + CALL,
          acc=eq["acc"], next=end["next"], off=offset["off"], ty=closure_type(text, pred))

    g = blocks(text, pred)
    start = "$p = no_retag copy (_1.0: &usize); $x = copy (*$p); "
    sub = "$d = core::num::<impl usize>::saturating_sub"
    lhs = match(g["bb0"], start + sub + "(copy _2, move $x)" + CALL)
    first = match(g[lhs["next"]], "$q = no_retag copy (_1.1: &usize); $n = copy (*$q); "
                  "$flag = %op(move $d, move $n); " + BRANCH, d=lhs["d"])
    done = match(g[first["no"]], "_0 = const false; goto -> @ret;")
    rhs = match(g[first["yes"]], start + sub + "(move $x, copy _2)" + CALL)
    second = match(g[rhs["next"]], f"$q = no_retag copy (_1.2: &{access}); "
                   "$n = copy ((*$q).2: usize); _0 = %op(move $d, move $n); goto -> @ret;",
                   d=rhs["d"], ret=done["ret"])
    match(g[done["ret"]], "return;")
    return COMPARISONS[first["op"]], COMPARISONS[second["op"]]


def state_reads_name(text):
    return unique(
        (s[3:-1] for s in headers(text)
         if s.startswith("fn effects::<impl at ") and s.endswith(">::state_reads(")),
        "SIRInstruction::state_reads",
    )


def prior_read(text):
    name = state_reads_name(text)
    g = blocks(text, name)
    opaque = match(g["bb0"], "$flag = effects::<impl SIRInstruction<A>>::accesses_unknown_state(copy _1)" + CALL)
    branch = match(g[opaque["next"]], BRANCH, flag=opaque["flag"])
    ret = match(g[branch["yes"]], "_0 = StateAccess::<'_, A>::Everything; goto -> @ret;")
    match(g[ret["ret"]], "return;")
    store = match(g[branch["no"]], "$d = discriminant((*_1)); switchInt(move $d) -> [4: @store, otherwise: @other];")
    fields = match(
        g[store["store"]],
        "$a = &(((*_1) as Store).0: A); $w = &(((*_1) as Store).2: usize); "
        "$tr = &(((*_1) as Store).4: std::vec::Vec<celox_design::TriggerIdWithKind>); "
        "$sites = &(((*_1) as Store).5: std::vec::Vec<u32>); $z = copy (*$w); "
        "$flag = %op(move $z, const 0_usize); switchInt(move $flag) -> [0: @sitesTest, otherwise: @trTest];",
    )
    check_inputs(text, name, addr=fields["a"], width=fields["w"], triggers=fields["tr"], sites=fields["sites"])
    decision = {}
    for key, element in (("tr", "TriggerIdWithKind"), ("sites", "u32")):
        empty = match(g[fields[key + "Test"]], "$empty = Vec::<%ty>::is_empty(copy $v)" + CALL,
                      ty=element, v=fields[key])
        decision.update(match(g[empty["next"]], "$old = Not(move $flag); goto -> @test;",
                              flag=empty["empty"], **decision))
    yes = match(g[decision["test"]], "$v = copy $old; switchInt(move $v) -> [0: @other, otherwise: @yes];",
                old=decision["old"], other=store["other"])
    obj = match(g[yes["yes"]], "$obj = std::slice::from_ref::<A>(copy $a)" + CALL, a=fields["a"])
    match(g[obj["next"]], "_0 = StateAccess::<'_, A>::Objects(copy $obj); goto -> @ret;",
          obj=obj["obj"], **ret)
    match(g[store["other"]], "$access = effects::<impl SIRInstruction<A>>::memory_read(copy _1)" + CALL)
    return COMPARISONS[fields["op"]]


def home_lookup(text):
    g = blocks(text, HOME)
    lookup = match(
        g["bb0"],
        "$table = no_retag copy ((*_1).0: &" + MAP + "); $p = &_2; $x = std::collections::HashMap::<"
        + ADDR + ", " + ADDR + ", BuildHasherDefault<FxHasher>>::get::<" + ADDR + ">(copy $table, copy $p)" + CALL,
    )
    copy = match(g[lookup["next"]], "$v = Option::<&" + ADDR + ">::copied(move $x)" + CALL, x=lookup["x"])
    done = match(g[copy["next"]], "_0 = Option::<" + ADDR + ">::unwrap_or(move $v, copy _2)" + CALL, v=copy["v"])
    match(g[done["next"]], "return;")
    check_inputs(text, HOME, addr="_2", shared_storage="(*((*_1).0: &" + MAP + "))")


def check_binding(text):
    g = graph(text, PASS, retainRule=10, mapObject=8)
    bind = match(
        find(g, "::retain::<retainRule>"),
        "$b = move (($item as Some).0: &mut celox_sir::BasicBlock<" + REGION_FULL + ">); "
        "$vec = &mut ((*$b).2: std::vec::Vec<celox_sir::SIRInstruction<" + REGION_FULL + ">>); "
        "$h = &$home; $ext = &$exposed; $l = &$loaded; $d = &$dynamic; "
        "$f = retainRule { home: move $h, externally_live: move $ext, loaded_addrs: move $l, "
        "dynamic_addrs: move $d }; $ok = Vec::<celox_sir::SIRInstruction<" + REGION +
        ">>::retain::<retainRule>(move $vec, move $f)" + EDGE,
    )
    check_inputs(text, PASS, block=bind["b"], home=bind["home"], externally_live=bind["exposed"],
                 loaded_addrs=bind["loaded"], dynamic_addrs=bind["dynamic"])
    read = match(find(g, ">::state_reads("), "$r = effects::<impl celox_sir::SIRInstruction<" + REGION +
                 ">>::state_reads(copy $inst)" + EDGE)
    check_inputs(text, PASS, inst=read["inst"], other=read["inst"])
    test = match(g[read["next"]], "$d = discriminant($r); switchInt(move $d) -> "
                 "[0: @skip, 1: @skip, 2: @objects, 3: @all, otherwise: @bad];", r=read["r"])
    match(g[test["all"]], "_0 = const (); drop($dynamic) -> [return: @exit, unwind: @cleanup];", dynamic=bind["dynamic"])
    obj = match(
        g[test["objects"]], "$objs = copy (($r as Objects).0: &[" + REGION_FULL + "]); "
        "$out = &mut $loaded; $it = core::slice::<impl [" + REGION + "]>::iter(copy $objs)" + EDGE,
        r=read["r"], loaded=bind["loaded"],
    )
    mapped = match(
        g[obj["next"]], "$h = &$home; $f = mapObject { home: move $h }; $iter = <std::slice::Iter<'_, "
        + REGION + "> as Iterator>::map::<" + ADDR + ", mapObject>(move $it, move $f)" + EDGE,
        home=bind["home"], it=obj["it"],
    )
    match(
        g[mapped["next"]], "$ok = <std::collections::HashSet<" + ADDR + ", BuildHasherDefault<FxHasher>> "
        "as Extend<" + ADDR + ">>::extend::<Map<std::slice::Iter<'_, " + REGION +
        ">, mapObject>>(move $out, move $iter)" + EDGE, out=obj["out"], iter=mapped["iter"],
    )
    mapped = with_home(text, PASS + "::{closure#8}")
    next_ = absolute(mapped, "bb0", "_2", "_0")
    match(mapped[next_], "return;")


def with_home(text, name):
    home = closure_type(text, HOME)
    return {k: v.replace(home, "home") for k, v in blocks(text, name).items()}


def absolute(g, start, addr, output):
    arg = match(g[start], "$h = no_retag copy ((*_1).0: &home); "
                "$a = RegionedAbsoluteAddrBase::<StateObjectId>::absolute_addr(copy $addr)" + CALL, addr=addr)
    end = match(g[arg["next"]], "$args = (move $a,); $out = <home as Fn<(" + ADDR + ",)>>::call(copy $h, move $args)" + CALL,
                a=arg["a"], h=arg["h"], out=output)
    return end["next"]


def retain(text):
    g = with_home(text, RETAIN)
    tag = match(g["bb0"], "$d = discriminant((*_2)); switchInt(move $d) -> [4: @store, otherwise: @keep];")
    keep = match(g[tag["keep"]], "_0 = const true; goto -> @end;")
    match(g[keep["end"]], "return;")
    unpack = match(
        g[tag["store"]],
        "$a = &(((*_2) as Store).0: " + REGION_FULL + "); $pa = &$a; "
        "$k = &(((*_2) as Store).1: celox_sir::SIROffset); $pk = &$k; "
        "$t = &(((*_2) as Store).4: std::vec::Vec<celox_design::TriggerIdWithKind>); $pt = &$t; "
        "$s = &(((*_2) as Store).5: std::vec::Vec<u32>); $ps = &$s; $v = no_retag copy (*$pk); "
        "$o = celox_sir::SIROffset::constant_bit_offset(copy $v)" + CALL,
    )
    known = match(g[unpack["next"]], "$ptr = &$o; $flag = Option::<usize>::is_some(move $ptr)" + CALL,
                  o=unpack["o"])
    tr = match(g[known["next"]], BRANCH, flag=known["flag"], no=tag["keep"])
    test = match(g[tr["yes"]], "$v = no_retag copy (*$p); $flag = Vec::<celox_design::TriggerIdWithKind>::is_empty(copy $v)" + CALL,
                 p=unpack["pt"])
    gate = match(g[test["next"]], BRANCH, flag=test["flag"])
    empty = gate["no"] == tag["keep"]
    if not empty and gate["yes"] != tag["keep"]:
        raise ValueError("expected one trigger edge to retain the Store")
    sites = match(g[gate["yes" if empty else "no"]], "$v = no_retag copy (*$p); $flag = Vec::<u32>::is_empty(copy $v)" + CALL,
                  p=unpack["ps"])
    guard = match(g[sites["next"]], BRANCH, flag=sites["flag"], no=tag["keep"])
    first = find(g, ".1: &" + SET)
    key = {"key": match(first.split("; ")[1], "$p = &$key")["key"]}
    check_inputs(text, RETAIN, inst="_2", addr=unpack["a"], offset=unpack["k"], triggers=unpack["t"],
                 comb_capture_sites=unpack["s"], abs=key["key"])
    block = absolute(g, guard["yes"], unpack["a"], key["key"])
    short = {}
    for n in (1, 2, 3):
        member = match(
            g[block],
            f"$set = no_retag copy ((*_1).{n}: &" + SET + "); $p = &$key; $flag = "
            "std::collections::HashSet::<" + ADDR + ", BuildHasherDefault<FxHasher>>::contains::<" + ADDR +
            ">(copy $set, copy $p)" + CALL, **key,
        )
        if n == 3:
            if member["flag"] != "_0" or member["next"] != keep["end"]:
                raise ValueError("wrong final store decision")
        else:
            arm = match(g[member["next"]], BRANCH, flag=member["flag"], **short)
            block = arm.pop("no")
            short.update(arm)
    match(g[short["yes"]], "_0 = const true; goto -> @end;", **keep)
    return empty


def from_mir(mir):
    text = mir["celox-sir-opt"]
    home_lookup(text)
    check_binding(text)
    return prior_read(mir["celox-sir"]), retain(text), overlap(mir["celox-sir"])


def emit(data):
    cmp, empty, comparisons = data
    left, right = ({"<": "<", "<=": "≤"}[x] for x in comparisons)
    op = {"==": "=", "!=": "≠"}[cmp]
    return f"""
namespace Optimizer.Projected

/-- One StateAccess::Access arm. Unknown offsets may read any bit. -/
def accessOverlaps (same : Bool) (offset : Option Nat) (bits start width : Nat) : Bool :=
  same && offset.all (fun k => decide (k - start {left} width) && decide (start - k {right} bits))

theorem access_overlaps (same : Bool) (k bits start width : Nat) :
    accessOverlaps same (some k) bits start width = true ↔
      same = true ∧ ∃ i, k ≤ i ∧ i < k + bits ∧ start ≤ i ∧ i < start + width := by
  simp only [accessOverlaps, Option.all_some, Bool.and_eq_true, decide_eq_true_eq]
  constructor
  · rintro ⟨h,l,r⟩
    exact ⟨h, max k start, by omega⟩
  · rintro ⟨h,i,l,r,p,q⟩
    exact ⟨h, by omega, by omega⟩

#print axioms access_overlaps

def storeReads (width : Nat) (triggersEmpty sitesEmpty : Bool) : Bool :=
  if width {op} 0 then !triggersEmpty else !sitesEmpty

def homeOf (shared : Nat → Option Nat) (addr : Nat) := (shared addr).getD addr

def storeKeep (known triggersEmpty sitesEmpty exposed loaded dynamic : Bool) :=
  if known && {"" if empty else "!"}triggersEmpty && sitesEmpty then exposed || loaded || dynamic
  else true

theorem store_reads (n : Nat) (tr cap : Bool) :
    storeReads n tr cap = (if n = 0 then !tr else !cap) := by rfl

theorem store_keep (known tr cap ext rd dyn : Bool) :
    storeKeep known tr cap ext rd dyn =
      (if known && tr && cap then ext || rd || dyn else true) := by rfl

#print axioms store_reads
#print axioms store_keep

end Optimizer.Projected
"""
