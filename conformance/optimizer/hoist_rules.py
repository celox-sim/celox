"""Read common-load hoisting decisions and the pair of replacements."""

import re

from dce_rules import CALL, EDGE
from typed_rules import blocks, check_inputs, closure_type, find, match, unique

NAME = "hoist_common_branch_loads"
BID = "celox_sir::BlockId"
REG = "celox_sir::RegisterId"
TY = "celox_sir::RegisterType"
ADDR = "RegionedAbsoluteAddrBase<StateObjectId>"
FULL = "celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>"
HASH = "BuildHasherDefault<FxHasher>"
FULL_HASH = "std::hash::BuildHasherDefault<fxhash::FxHasher>"
INST = f"celox_sir::SIRInstruction<{ADDR}>"
BLOCK = f"celox_sir::BasicBlock<{FULL}>"
TYPES = f"std::collections::HashMap<{REG}, {TY}, {FULL_HASH}>"
GET = f"std::collections::HashMap::<{REG}, {TY}, {HASH}>::get::<{REG}>"
EQUAL = {"==": "eq", "!=": "ne"}


def from_source(function, one, path):
    s = function(path, NAME)
    targets = one(
        r"iftrue_block\.0(==|!=)false_block\.0\|\|true_block\.0(==|!=)bid\|\|false_block\.0(==|!=)bid"
        r"\|\|\[true_block\.0,false_block\.0\]\.iter\(\)\.any\(\|successor\|\{\*successor(==|!=)"
        r"eu\.entry_block_id\|\|cfg\.predecessors\[cfg\.index\[successor\]\]\.as_slice\(\)(!=|==)"
        r"\[cfg\.index\[&bid\]\]\}\)\{continue;\}", s)
    for arm, label in [("t", "true"), ("f", "false")]:
        one(re.escape(f"letSome({arm}_block)=eu.blocks.get(&{label}_block.0)else{{continue;}};"), s)
        one(re.escape(f"letSome(SIRInstruction::Load(dst_{arm},addr_{arm},SIROffset::Static(off_{arm}),bits_{arm}))"
                      f"={arm}_block.instructions.first()else{{continue;}};"), s)
    pair = one(
        r"ifaddr_t(==|!=)addr_f&&off_t(==|!=)off_f&&bits_t(==|!=)bits_f&&eu\.register_map\.get\(dst_t\)"
        r"(==|!=)eu\.register_map\.get\(dst_f\)\{candidates\.push\(Candidate\{pred:bid,true_block:true_block\.0,"
        r"false_block:false_block\.0,offset:\*off_t,bits:\*bits_t,dst_true:\*dst_t,dst_false:\*dst_f,"
        r"addr:\*addr_t,result_type:eu\.register_map\[dst_t\]\.clone\(\),\}\);", s)
    barriers = one(
        r"letexisting_reg=eu\.blocks\.get\(&c\.pred\)\.and_then\(\|pred_block\|\{forinstinpred_block\.instructions"
        r"\.iter\(\)\.rev\(\)\{if(!?)inst\.is_host_interaction\(\)\{returnNone;\}if(!?)inst\.state_writes\(\)"
        r"\.overlaps\(&c\.addr,c\.offset,c\.bits\)\{returnNone;\}", s)
    one(re.escape("ifletSIRInstruction::Load(dst,addr,SIROffset::Static(off),bits)=inst&&*addr==c.addr"
                  "&&*off==c.offset&&*bits==c.bits&&eu.register_map.get(dst)==Some(&c.result_type)"
                  "{returnSome(*dst);}}None});lethoisted_reg=existing_reg.unwrap_or_else(||{"
                  "letnew_reg=next_register_id(&eu.register_map,&mutreg_counter);"
                  "eu.register_map.insert(new_reg,c.result_type.clone());ifletSome(pred_block)=eu.blocks.get_mut(&c.pred)"
                  "{pred_block.instructions.push(SIRInstruction::Load(new_reg,c.addr,SIROffset::Static(c.offset),"
                  "c.bits,));}new_reg});"), s)
    remove = one(
        r"ifletSome\(t_block\)=eu\.blocks\.get_mut\(&c\.true_block\)\{t_block\.instructions\.remove\((\d+)\);\}"
        r"ifletSome\(f_block\)=eu\.blocks\.get_mut\(&c\.false_block\)\{f_block\.instructions\.remove\((\d+)\);\}"
        r"replacement_map\.insert\(c\.dst_true,hoisted_reg\);replacement_map\.insert\(c\.dst_false,hoisted_reg\);", s)
    return tuple(EQUAL[x] for x in targets + pair), barriers, remove


def branch(g, call, fail, reject_true=False):
    """Require the same continue edge for each rejected condition."""
    arms = "0: @ok, otherwise: @fail" if reject_true else "0: @fail, otherwise: @ok"
    return match(g[call["next"]], "switchInt(move $b) -> [" + arms + "];", b=call["b"], fail=fail)["ok"]


def shared(text):
    c = blocks(text, NAME + "::{closure#1}")
    types = f"std::collections::HashMap<{BID}, usize, {FULL_HASH}>"
    index = f"<std::collections::HashMap<{BID}, usize, {HASH}> as Index<&{BID}>>::index"
    entry = match(c["bb0"], f"$p = no_retag copy ((*_1).0: &{BID}); $b = <{BID} as PartialEq>::%entry"
                  "(copy _2, copy $p)" + CALL)
    br = match(c[entry["next"]], "switchInt(move $b) -> [0: @lookup, otherwise: @bad];", b=entry["b"])
    end = match(c[br["bad"]], "_0 = const true; goto -> @end;")
    dst = match(c[br["lookup"]], "$preds = no_retag copy ((*_1).2: &std::vec::Vec<std::vec::Vec<usize>>); "
                f"$map = no_retag copy ((*_1).1: &{types}); $dst = {index}(copy $map, copy _2)" + CALL)
    row = match(c[dst["next"]], "$n = copy (*$dst); $v = <Vec<Vec<usize>> as Index<usize>>::index"
                "(copy $preds, move $n)" + CALL, dst=dst["dst"], preds=dst["preds"])
    view = match(c[row["next"]], "$s = Vec::<usize>::as_slice(copy $v)" + CALL, v=row["v"])
    src = match(c[view["next"]], f"$a = &$s; $map = no_retag copy ((*_1).1: &{types}); "
                f"$p = no_retag copy ((*_1).3: &{BID}); $src = {index}(copy $map, copy $p)" + CALL, s=view["s"])
    check = match(c[src["next"]], "$n = copy (*$src); $v = [move $n]; $q = &$v; "
                  "_0 = <&[usize] as PartialEq<[usize; 1]>>::%others(move $a, move $q)" + CALL,
                  a=src["a"], src=src["src"], next=end["end"])
    match(c[end["end"]], "return;")
    return entry["entry"], check["others"]


def targets(text, g):
    arm = f"({BID}, std::vec::Vec<{REG}>)"
    eq = f"<{BID} as PartialEq>::%op(move $x, move $y)" + EDGE
    both = match(find(g, "as Branch).1"), f"$yes = &(((*$term) as Branch).1: {arm}); "
                 f"$no = &(((*$term) as Branch).2: {arm}); $x = &((*$yes).0: {BID}); "
                 f"$y = &((*$no).0: {BID}); $b = " + eq)
    edge = match(g[both["next"]], "switchInt(move $b) -> [0: @ok, otherwise: @skip];", b=both["b"])
    pc, skip = edge["ok"], edge["skip"]
    match(g[skip], f"$p = &mut $it; $v = <std::vec::IntoIter<{BID}> as Iterator>::next(copy $p)" + EDGE)
    ops = [both["op"]]
    for arm in ("yes", "no"):
        guard = match(g[pc], f"$x = &((*$arm).0: {BID}); $y = &$bid; $b = " + eq, arm=both[arm])
        check_inputs(text, NAME, bid=guard["bid"])
        pc = branch(g, guard, skip, True)
        ops.append(guard["op"])
    it = match(g[pc], f"$x = copy ((*$yes).0: {BID}); $y = copy ((*$no).0: {BID}); "
               f"$v = [move $x, move $y]; $p = &$v; $s = move $p as &[{BID}] (PointerCoercion(Unsize, Implicit)); "
               f"$it = core::slice::<impl [{BID}]>::iter(move $s)" + EDGE, yes=both["yes"], no=both["no"])
    check = match(g[it["next"]], f"$r = &mut $it; $e = &((*_1).0: {BID}); "
                  f"$i = &($cfg.1: std::collections::HashMap<{BID}, usize, {FULL_HASH}>); "
                  "$p = &($cfg.2: std::vec::Vec<std::vec::Vec<usize>>); $b0 = &$bid; "
                  "$f = %ty { eu__entry_block_id: move $e, cfg__index: move $i, cfg__predecessors: move $p, "
                  f"bid: move $b0 }}; $b = <std::slice::Iter<'_, {BID}> as Iterator>::any::<%ty>(move $r, move $f)"
                  + EDGE, ty=closure_type(text, NAME + "::{closure#1}"), it=it["it"])
    check_inputs(text, NAME, true_block=both["yes"], false_block=both["no"], cfg=check["cfg"], bid=check["bid"])
    return tuple(ops) + shared(text), skip, branch(g, check, skip, True)


def leading(text, g, pc, skip, arm):
    read = match(pc, f"$m = &((*_1).1: std::collections::HashMap<{BID}, {BLOCK}, {FULL_HASH}>); "
                 f"$key = &((*$arm).0: {BID}); $v = std::collections::HashMap::<{BID}, "
                 f"celox_sir::BasicBlock<{ADDR}>, {HASH}>::get::<{BID}>(move $m, copy $key)" + EDGE)
    check_inputs(text, NAME, **{arm + "_block": read["arm"]})
    some = "$d = discriminant($v); switchInt(move $d) -> [1: @yes, 0: @skip, otherwise: @bad];"
    hit = match(g[read["next"]], some, v=read["v"], skip=skip)
    field, rest = g[hit["yes"]].split("; ", 1)
    block = match(field, f"$block = copy (($v as Some).0: &{BLOCK})", v=read["v"])
    check_inputs(text, NAME, **{arm[0] + "_block": block["block"]})
    return rest


def first(text, g, pc, skip, label):
    view = match(pc, f"$r = &((*$block).2: std::vec::Vec<celox_sir::SIRInstruction<{FULL}>>); "
                 f"$s = <Vec<{INST}> as Deref>::deref(move $r)" + EDGE)
    check_inputs(text, NAME, **{label + "_block": view["block"]})
    head = match(g[view["next"]], f"$v = core::slice::<impl [{INST}]>::first(copy $s)" + EDGE, s=view["s"])
    opt = match(g[head["next"]], "$d = discriminant($v); switchInt(move $d) -> [1: @yes, 0: @skip, otherwise: @bad];",
                v=head["v"], skip=skip)
    fetch = "$i = no_retag copy (($v as Some).0: &celox_sir::SIRInstruction<" + FULL + ">); "
    load = match(g[opt["yes"]], fetch + "$d = discriminant((*$i)); switchInt(move $d) -> [3: @next, otherwise: @skip];",
                 v=head["v"], skip=skip)
    static = match(g[load["next"]], fetch + "$d = discriminant((((*$i) as Load).2: celox_sir::SIROffset)); "
                   "switchInt(move $d) -> [0: @next, otherwise: @skip];", v=head["v"], skip=skip)
    parts = g[static["next"]].split("; ")
    fields = {}
    for i, (key, ty) in enumerate([("dst", REG), ("addr", FULL), ("off", None), ("bits", "usize")]):
        value = f"(((*$i) as Load).{i}: {ty})" if ty else "(((((*$i) as Load).2: celox_sir::SIROffset) as Static).0: usize)"
        field = match("; ".join(parts[2*i:2*i+2]), fetch + "$r = &" + value, v=head["v"])
        fields[key + "_" + label] = field["r"]
    check_inputs(text, NAME, **fields)
    return "; ".join(parts[8:]), fields


def pair(text, g, skip, pc):
    code = g[pc]
    for arm in ("true", "false"):
        code = leading(text, g, code, skip, arm)
    code, left = first(text, g, code, skip, "t")
    code, right = first(text, g, code, skip, "f")
    ops = []
    for key, ty in [("addr", ADDR), ("off", "usize"), ("bits", "usize")]:
        cmp = match(code, f"$x = &$a; $y = &$z; $b = <&{ty} as PartialEq>::%op(move $x, move $y)" + EDGE,
                    a=left[key + "_t"], z=right[key + "_f"])
        ops.append(cmp["op"])
        code = g[branch(g, cmp, skip)]
    get = f"$m = &((*_1).2: {TYPES}); $v = {GET}(move $m, copy $d)" + EDGE
    t = match(code, get, d=left["dst_t"])
    f = match(g[t["next"]], "$x = &$w; " + get, w=t["v"], d=right["dst_f"])
    ty = match(g[f["next"]], f"$y = &$v; $b = <Option<&{TY}> as PartialEq>::%op(move $x, move $y)" + EDGE,
               x=f["x"], v=f["v"])
    field = match(g[branch(g, ty, skip)], f"$p = &mut $candidates; $y = copy ((*$true_block).0: {BID}); "
                  f"$n = copy ((*$false_block).0: {BID}); $k = copy (*$off_t); $w = copy (*$bits_t); "
                  f"$l = copy (*$dst_t); $r = copy (*$dst_f); $a = copy (*$addr_t); $m = &((*_1).2: {TYPES}); "
                  f"$x = <std::collections::HashMap<{REG}, {TY}, {HASH}> as Index<&{REG}>>::index"
                  "(move $m, copy $dst_t)" + EDGE, **left, **right)
    check_inputs(text, NAME, **{key: field[key] for key in ("true_block", "false_block", "candidates")})
    copy = match(g[field["next"]], f"$t = <{TY} as Clone>::clone(copy $x)" + EDGE, x=field["x"])
    emit = match(g[copy["next"]], "$v = hoist_common_branch_loads::Candidate { pred: copy $bid, true_block: move $y, "
                 "false_block: move $n, offset: move $k, bits: move $w, dst_true: move $l, dst_false: move $r, "
                 "addr: move $a, result_type: move $t }; $s = Vec::<hoist_common_branch_loads::Candidate>::push"
                 "(move $p, move $v)" + EDGE, t=copy["t"], **{key: field[key] for key in "ynkwlrap"})
    check_inputs(text, NAME, bid=emit["bid"])
    return tuple(ops) + (ty["op"],)


def barriers(text, g):
    name = NAME + "::{closure#2}"
    find(g, closure_type(text, name))
    c = blocks(text, name)
    match(find(c, ">::rev("), f"$it = <std::slice::Iter<'_, {INST}> as Iterator>::rev(move $s)" + CALL)
    effects = f"effects::<impl {INST}>"
    host = match(find(c, "::is_host_interaction("), f"$i = copy (($o as Some).0: &celox_sir::SIRInstruction<{FULL}>); "
                 f"$b = {effects}::is_host_interaction(copy $i)" + CALL)
    check_inputs(text, name, inst=host["i"])

    def stop(call):
        br = match(c[call["next"]], "switchInt(move $b) -> [0: @zero, otherwise: @one];", b=call["b"])
        for bad, good, op in [("one", "zero", ""), ("zero", "one", "!")]:
            if "::None;" in c[br[bad]]:
                target = match(c[br[bad]], f"_0 = Option::<{REG}>::None; goto -> @end;")
                match(c[target["end"]], "return;")
                return op, c[br[good]]
        raise ValueError("predecessor barrier no longer stops the scan")

    on_host, code = stop(host)
    write = match(code, f"$w = {effects}::state_writes(copy $i)" + CALL, i=host["i"])
    test = match(c[write["next"]], f"$p = &$w; $a = no_retag copy (_1.2: &{FULL}); "
                 "$q = no_retag copy (_1.0: &usize); $k = copy (*$q); $r = no_retag copy (_1.1: &usize); "
                 f"$n = copy (*$r); $b = celox_sir::StateAccess::<'_, {ADDR}>::overlaps"
                 "(move $p, copy $a, move $k, move $n)" + CALL, w=write["w"])
    on_write, code = stop(test)
    load = match(code, "$d = discriminant((*$i)); switchInt(move $d) -> [3: @next, otherwise: @skip];", i=host["i"])
    static = match(c[load["next"]], "$d = discriminant((((*$i) as Load).2: celox_sir::SIROffset)); "
                   "switchInt(move $d) -> [0: @next, otherwise: @skip];", i=host["i"], skip=load["skip"])
    found = match(c[static["next"]], f"$dst = &(((*$i) as Load).0: {REG}); $a = &(((*$i) as Load).1: {FULL}); "
                  "$off = &(((((*$i) as Load).2: celox_sir::SIROffset) as Static).0: usize); "
                  f"$bits = &(((*$i) as Load).3: usize); $p = no_retag copy (_1.2: &{FULL}); "
                  f"$b = <{ADDR} as PartialEq>::eq(copy $a, copy $p)" + CALL, i=host["i"])
    pc = branch(c, found, load["skip"])
    for i, field in enumerate(("off", "bits")):
        pc = match(c[pc], f"$x = copy (*$val); $p = no_retag copy (_1.{i}: &usize); "
                   "$y = copy (*$p); $b = Eq(move $x, move $y); switchInt(move $b) -> [0: @skip, otherwise: @next];",
                   skip=load["skip"], val=found[field])["next"]
    ty = match(c[pc], f"$r = no_retag copy (_1.4: &{TYPES}); $v = {GET}(copy $r, copy $dst)" + CALL, dst=found["dst"])
    same = match(c[ty["next"]], f"$x = &$v; $ty = no_retag copy (_1.3: &{TY}); $t = Option::<&{TY}>::Some(copy $ty); "
                 f"$y = &$t; $b = <Option<&{TY}> as PartialEq>::eq(move $x, move $y)" + CALL, v=ty["v"])
    match(c[branch(c, same, load["skip"])], f"$r = copy (*$dst); _0 = Option::<{REG}>::Some(move $r); goto -> @end;",
          dst=found["dst"])
    return on_host, on_write


def rewrite(text, g):
    """Both removals and both inserts must use the same candidate."""
    fresh = NAME + "::{closure#3}"
    alloc = blocks(text, fresh)
    match(find(alloc, ">::push("), f"$block = move (($v as Some).0: &mut {BLOCK}); "
          f"$ptr = &mut ((*$block).2: std::vec::Vec<celox_sir::SIRInstruction<{FULL}>>); "
          f"$p = no_retag copy (_1.6: &{FULL}); $a = copy (*$p); "
          "$q = no_retag copy (_1.4: &usize); $k = copy (*$q); $o = celox_sir::SIROffset::Static(move $k); "
          "$r = no_retag copy (_1.5: &usize); $w = copy (*$r); "
          f"$i = celox_sir::SIRInstruction::<{ADDR}>::Load(copy _0, move $a, move $o, move $w); "
          f"$x = Vec::<{INST}>::push(move $ptr, move $i)" + CALL)
    create = find(g, closure_type(text, fresh)).split("; ")[-1]
    gain = match(create, f"$new = Option::<{REG}>::unwrap_or_else::<%ty>(copy $prev, move $f)" + EDGE,
                 ty=closure_type(text, fresh))
    check_inputs(text, NAME, hoisted_reg=gain["new"], existing_reg=gain["prev"])
    pc = gain["next"]
    indices = []
    for pos, label in enumerate(("t_block", "f_block"), 1):
        target = match(g[pc], f"$m = &mut ((*_1).1: std::collections::HashMap<{BID}, {BLOCK}, {FULL_HASH}>); "
                       f"$p = &($c.{pos}: {BID}); $v = std::collections::HashMap::<{BID}, "
                       f"celox_sir::BasicBlock<{ADDR}>, {HASH}>::get_mut::<{BID}>(move $m, copy $p)" + EDGE)
        check_inputs(text, NAME, c=target["c"])
        hit = match(g[target["next"]], "$d = discriminant($v); switchInt(move $d) -> "
                    "[1: @yes, 0: @no, otherwise: @bad];", v=target["v"])
        removed = match(g[hit["yes"]], f"$block = move (($v as Some).0: &mut {BLOCK}); "
                        f"$r = &mut ((*$block).2: std::vec::Vec<celox_sir::SIRInstruction<{FULL}>>); "
                        f"$x = Vec::<{INST}>::remove(move $r, const %idx)" + EDGE, v=target["v"])
        check_inputs(text, NAME, **{label: removed["block"]})
        match(g[removed["next"]], "drop($x)" + EDGE, x=removed["x"], next=hit["no"])
        indices.append(unique(re.findall(r"^(\d+)_usize$", removed["idx"]), "load removal index"))
        pc = hit["no"]
    for pos in (5, 6):
        bind = match(g[pc], f"$p = &mut $map; $a = copy ($c.{pos}: {REG}); "
                     f"$x = std::collections::HashMap::<{REG}, {REG}, {HASH}>::insert(move $p, move $a, copy $new)"
                     + EDGE, c=target["c"], new=gain["new"])
        check_inputs(text, NAME, replacement_map=bind["map"])
        pc = bind["next"]
    return tuple(indices)


def from_mir(text):
    check_inputs(text, NAME, eu="_1")
    g = blocks(text, NAME)
    ops, skip, pc = targets(text, g)
    return ops + pair(text, g, skip, pc), barriers(text, g), rewrite(text, g)


def emit(data):
    ops, (host, write), (yes, no) = data
    inputs = ("same", "selfYes", "selfNo", "entry", "other", "addr", "offset", "bits", "ty")
    expected = ("eq", "eq", "eq", "eq", "ne", "eq", "eq", "eq", "eq")
    a, b, d, e, o, x, k, n, ty = (
        field if op == want else f"!{field}"
        for field, op, want in zip(inputs, ops, expected, strict=True)
    )
    return f"""
namespace Optimizer.Projected

def hoistTargets (same selfYes selfNo shared : Bool) :=
  !({a} || {b} || {d} || shared)

def hoistShared (entry other : Bool) := {e} || {o}
def hoistPair (addr offset bits ty : Bool) := {x} && {k} && {n} && {ty}
def hoistBarrier (host write : Bool) := {host}host || {write}write
def hoistRemove : Nat × Nat := ({yes},{no})

theorem hoist_targets (a b c d : Bool) :
    hoistTargets a b c d = !(a || b || c || d) := by rfl
theorem hoist_shared (a b : Bool) : hoistShared a b = (a || b) := by rfl
theorem hoist_pair (a b c d : Bool) :
    hoistPair a b c d = (a && b && c && d) := by rfl
theorem hoist_barrier (a b : Bool) : hoistBarrier a b = (a || b) := by rfl
theorem hoist_remove : hoistRemove = (0,0) := by rfl

#print axioms hoist_targets
#print axioms hoist_shared
#print axioms hoist_pair
#print axioms hoist_barrier
#print axioms hoist_remove
end Optimizer.Projected
"""
