"""Check the guards on store widening and scheduling across effects."""

import re

from dce_rules import BRANCH, CALL, EDGE
from typed_rules import blocks, check_inputs, closure_type, find, match

BARRIER = "block_opt::is_memory_barrier"
GUARD = "coalescible_store"
TABLE = "std::collections::HashMap<celox_sir::RegisterId, celox_sir::RegisterType, BuildHasherDefault<FxHasher>>"


def from_source(function, one, directory):
    block = directory / "block_opt.rs"
    width = one(
        r"^pub\(super\)fncoalescible_store\(width:usize,triggers:&\[TriggerIdWithKind\],sites:&\[u32\],\)"
        r"->bool\{width(==|!=)0&&triggers\.is_empty\(\)&&sites\.is_empty\(\)\}$",
        function(block, GUARD),
    )
    neg = one(
        r"^fnis_memory_barrier<A>\(inst:&SIRInstruction<A>\)->bool\{inst\.is_observable\(\)\|\|"
        r"(!?)inst\.may_fail\(\)\|\|matches!\(inst,SIRInstruction::Commit\(\.\.\)\)\}$",
        function(block, "is_memory_barrier"),
    )
    one(
        re.escape("ifis_memory_barrier(&instructions[i])||instructions[i].has_opaque_state_access(){"
                  "out.extend(schedule_block_interleaved(&instructions[begin..i],max_inflight_loads,));"
                  "out.push(instructions[i].clone());begin=i+1;}"),
        function(block, "schedule_instructions"),
    )
    static = function(block, "coalesce_static_stores")
    one(
        re.escape("ifletSIRInstruction::Store(addr,SIROffset::Static(off),width,_,triggers,sites)=inst"
                  "&&coalescible_store(*width,triggers,sites)&&off.checked_add(*width).is_some(){"
                  "letkey=addr.clone();groups.entry(key).or_default().push(idx);}"),
        static,
    )
    one(re.escape("ifis_memory_barrier(inst){barriers.push(idx);}"), static)
    other = function(directory / "pass_coalesce_stores.rs", "coalesce_block")
    stop = one(
        re.escape("ifinst.is_host_interaction()||") + r"(!?)" +
        re.escape("inst.may_fail(){for(_,group)ingroups.drain(){"
                  "ifgroup.candidates.len()>=2{sealed_groups.push(group.candidates);}}}"),
        other,
    )
    one(
        re.escape("matchinst{SIRInstruction::Store(addr,SIROffset::Static(off),width,src,triggers,sites)"
                  "ifcoalescible_store(*width,triggers,sites)=>{letSome(end)=off.checked_add(*width)"),
        other,
    )
    signs = one(
        r"^fnranges_alias\(off_a:Option<usize>,width_a:usize,off_b:Option<usize>,width_b:usize,\)->bool\{"
        r"match\(off_a,off_b\)\{\(Some\(a\),Some\(b\)\)=>a\.saturating_sub\(b\)(<|<=)width_b"
        r"&&b\.saturating_sub\(a\)(<|<=)width_a,_=>true,\}\}$",
        function(block, "ranges_alias"),
    )
    step, inverted = one(
        r"^pub\(incrate::optimizer\)fnnext_register_id\(register_map:&HashMap<RegisterId,RegisterType>,"
        r"counter:&mutusize,\)->RegisterId\{loop\{\*counter=counter\.wrapping_add\((\d+)\);"
        r"letcandidate=RegisterId\(\*counter\);if(!?)register_map\.contains_key\(&candidate\)"
        r"\{returncandidate;\}\}\}$",
        function(directory.parent / "analysis/shared.rs", "next_register_id"),
    )
    return (width, bool(neg), bool(stop), signs, source_lanes(function, one, block, static, other),
            (int(step), bool(inverted)))


def source_lanes(function, one, block, static, other):
    s = function(block, "store_concat_source")
    one(
        re.escape("ifregister_map[&source].width()==width{returnsource;}"
                  "letnarrowed=next_register_id(register_map,counter);"
                  "register_map.insert(narrowed,RegisterType::Logic{width});"),
        s,
    )
    offset = one(
        r"instructions\.push\(SIRInstruction::Slice\(narrowed,source,(\d+),width\)\);narrowed\}$", s,
    )
    for code, read, write in (
        (static,
         "segment.iter().rev().map(|s|{store_concat_source(s.src,s.width,register_map,next_id,&mutnew_ops)}).collect();",
         "new_ops.extend([SIRInstruction::Concat(new_reg_id,args),SIRInstruction::Store("
         "addr.clone(),offset,total_width,new_reg_id,Vec::new(),Vec::new(),),]);"),
        (other,
         "sub_run.iter().rev().map(|c|{store_concat_source(c.src_reg,c.width,register_map,reg_counter,"
         "&mutnew_instructions,)}).collect();",
         "new_instructions.extend([SIRInstruction::Concat(concat_reg,concat_args),SIRInstruction::Store("
         "addr,offset,total_width,concat_reg,Vec::new(),Vec::new(),),]);"),
    ):
        one(re.escape(read), code)
        one(re.escape(write), code)
    return int(offset)


def fresh(text):
    name = "shared::next_register_id"
    check_inputs(text, name, register_map="_1", counter="_2", candidate="_0")
    g = blocks(text, name)
    head = match(g["bb0"], "goto -> @again;")["again"]
    step = match(g[head], "$last = copy (*_2); $id = core::num::<impl usize>::wrapping_add("
                          "move $last, const %amount)" + CALL)
    test = match(
        g[step["next"]],
        "(*_2) = move $id; $v = copy (*_2); _0 = celox_sir::RegisterId(move $v); $p = &_0; $flag = "
        + TABLE.replace("HashMap<", "HashMap::<") +
        "::contains_key::<celox_sir::RegisterId>(copy _1, copy $p)" + CALL,
        id=step["id"],
    )
    choice = match(g[test["next"]], BRANCH, flag=test["flag"])
    if list(choice.values()).count(head) != 1:
        raise ValueError("expected a unique back edge when searching for a new register")
    match(g[choice["no"] if choice["yes"] == head else choice["yes"]], "return;")
    number, kind = step["amount"].split("_")
    if kind != "usize":
        raise ValueError("expected a usize register number")
    return int(number), choice["yes"] == head


def slice_offset(text):
    name = "store_concat_source"
    g = blocks(text, name)
    table = TABLE
    index = match(
        g["bb0"], "$map = &(*_3); $key = &_1; $v = <" + table +
        " as Index<&celox_sir::RegisterId>>::index(move $map, copy $key)" + CALL,
    )
    query = match(g[index["next"]], "$w = celox_sir::RegisterType::width(copy $v)" + CALL, v=index["v"])
    test = match(g[query["next"]], "$flag = Eq(move $w, copy _2); " + BRANCH, w=query["w"])
    same = match(g[test["yes"]], "_0 = copy _1; goto -> @done;")
    match(g[same["done"]], "return;")
    new = match(g[test["no"]], "$m = &(*_3); $dst = shared::next_register_id(move $m, copy _4)" + CALL)
    create = match(
        g[new["next"]],
        "$ty = celox_sir::RegisterType::Logic { width: copy _2 }; $old = " +
        table.replace("HashMap<", "HashMap::<") + "::insert(copy _3, copy $dst, move $ty)" + CALL,
        dst=new["dst"],
    )
    push = match(
        g[create["next"]], "$slice = celox_sir::SIRInstruction::<A>::Slice(copy $dst, copy _1, const %n, copy _2); "
        "$ok = Vec::<celox_sir::SIRInstruction<A>>::push(copy _5, move $slice)" + CALL,
        dst=new["dst"],
    )
    match(g[push["next"]], "_0 = copy $dst; goto -> @done;", dst=new["dst"], **same)
    check_inputs(text, name, source="_1", width="_2", counter="_4", instructions="_5", narrowed=new["dst"])
    number, kind = push["n"].split("_")
    if kind != "usize":
        raise ValueError("unexpected store slice offset type")
    return int(number)


def concat_inputs(text, name):
    static = name == "coalesce_static_stores"
    item = "StoreInfo" if static else "pass_coalesce_stores::StoreCandidate"
    ty = "A" if static else "RegionedAbsoluteAddrBase<StateObjectId>"
    addr = "A" if static else "celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>"
    arg, bits = ("3", "1") if static else ("4", "3")
    closure = name + ("::{closure#11}" if static else "::{closure#6}")
    inner = blocks(text, closure)
    f = closure_type(text, closure)
    out = match(
        inner["bb0"],
        f"$src = copy ((*_2).{arg}: celox_sir::RegisterId); $n = copy ((*_2).{bits}: usize); "
        "$m = no_retag copy ((*_1).0: &mut std::collections::HashMap<celox_sir::RegisterId, "
        "celox_sir::RegisterType, std::hash::BuildHasherDefault<fxhash::FxHasher>>); "
        "$counter = no_retag copy ((*_1).1: &mut usize); "
        f"$block = no_retag copy ((*_1).2: &mut std::vec::Vec<celox_sir::SIRInstruction<{addr}>>); "
        f"_0 = store_concat_source::<{ty}>(move $src, move $n, copy $m, copy $counter, copy $block)" + CALL,
    )
    match(inner[out["next"]], "return;")

    g = blocks(text, name)
    it = f"std::slice::Iter<'_, {item}>"
    rev = match(find(g, f"<{it} as Iterator>::rev("), f"$r = <{it} as Iterator>::rev(move $iter)" + EDGE)
    counter, code = ("next_id", "new_ops") if static else ("reg_counter", "new_instructions")
    each = match(
        g[rev["next"]],
        f"$ptr = &mut $out; $fn = %closure {{ register_map: copy _2, {counter}: copy _3, {code}: move $ptr }}; "
        f"$map = <Rev<{it}> as Iterator>::map::<celox_sir::RegisterId, %closure>(move $r, move $fn)" + EDGE,
        r=rev["r"], closure=f,
    )
    collect = match(
        g[each["next"]],
        f"$args = <Map<Rev<{it}>, %closure> as Iterator>::collect::<Vec<celox_sir::RegisterId>>(move $map)" + EDGE,
        map=each["map"], closure=f,
    )
    instr = f"celox_sir::SIRInstruction::<{ty}>"
    concat = find(g, instr + "::Concat(").split("; ")
    joined = match(
        "; ".join(concat[:5]), "$offset = move (($some as Some).0: celox_sir::SIROffset); $v = &mut $out; "
        "$drop = const false; $a = move $args; $op = " + instr + "::Concat(copy $tmp, move $a)",
        args=collect["args"], out=each["out"],
    )
    op = instr + "::Store("
    store = find(g, op).split("; ")
    write = match(
        "; ".join(store[:2]), "$store = " + op + ("move" if static else "copy") +
        " $addr, copy $offset, copy $width, copy $tmp, move $triggers, move $sites); "
        "$pair = [move $op, move $store]", offset=joined["offset"], tmp=joined["tmp"], op=joined["op"],
    )
    check_inputs(text, name, total_width=write["width"], offset=joined["offset"], **{
        code: each["out"],
        "args" if static else "concat_args": collect["args"],
        "new_reg_id" if static else "concat_reg": joined["tmp"],
    })


def width_test(text):
    g = blocks(text, GUARD)
    width = match(g["bb0"], "$flag = %op(copy _1, const 0_usize); " + BRANCH)
    trigger = match(
        g[width["yes"]], "$flag = core::slice::<impl [celox_design::TriggerIdWithKind]>::is_empty(copy _2)" + CALL,
    )
    branch = match(g[trigger["next"]], BRANCH, flag=trigger["flag"], no=width["no"])
    done = match(g[branch["yes"]], "_0 = core::slice::<impl [u32]>::is_empty(copy _3)" + CALL)
    match(g[width["no"]], "_0 = const false; goto -> @next;", next=done["next"])
    match(g[done["next"]], "return;")
    return {"Ne": "!=", "Eq": "=="}[width["op"]]


def barrier_test(text):
    g = blocks(text, BARRIER)
    impl = "$flag = effects::<impl celox_sir::SIRInstruction<A>>::"
    observed = match(g["bb0"], impl + "is_observable(copy _1)" + CALL)
    check = match(g[observed["next"]], BRANCH, flag=observed["flag"])
    failed = match(g[check["no"]], impl + "may_fail(copy _1)" + CALL)
    branch = match(g[failed["next"]], BRANCH, flag=failed["flag"])
    neg = branch["no"] == check["yes"]
    if branch["yes" if not neg else "no"] != check["yes"]:
        raise ValueError("unrecognized may_fail edge")
    # The alternative reads the enum discriminant. The source reader
    # independently checks the Commit pattern.
    test = match(
        g[branch["yes" if neg else "no"]],
        "$tag = discriminant((*_1)); switchInt(move $tag) -> [%commit: @hit, otherwise: @miss];",
    )
    done = match(g[check["yes"]], "_0 = const true; goto -> @next;")
    match(g[test["hit"]], "_0 = const true; goto -> @next;", **done)
    match(g[test["miss"]], "_0 = const false; goto -> @next;", **done)
    match(g[done["next"]], "return;")
    return neg


def seal_test(text):
    g = blocks(text, "coalesce_block")
    impl = "$flag = effects::<impl celox_sir::SIRInstruction<RegionedAbsoluteAddrBase<StateObjectId>>>::"
    host = match(find(g, "is_host_interaction(").split("; ")[-1], impl + "is_host_interaction(copy $i)" + EDGE)
    check = match(g[host["next"]], BRANCH, flag=host["flag"])
    failed = match(g[check["no"]], impl + "may_fail(copy $i)" + EDGE, i=host["i"])
    branch = match(g[failed["next"]], BRANCH, flag=failed["flag"])
    if check["yes"] not in branch.values() or "::drain(" not in g[check["yes"]]:
        raise ValueError("store group continues across a host interaction")
    return check["yes"] == branch["no"]


def aliases(text):
    g = blocks(text, "ranges_alias")
    a = match(
        g["bb0"],
        "$pair = (copy _1, copy _3); $tag = discriminant(($pair.0: std::option::Option<usize>)); "
        "switchInt(move $tag) -> [1: @second, 0: @dynamic, otherwise: @bad];",
    )
    b = match(
        g[a["second"]],
        "$tag = discriminant(($pair.1: std::option::Option<usize>)); "
        "switchInt(move $tag) -> [1: @both, 0: @dynamic, otherwise: @bad];",
        pair=a["pair"], dynamic=a["dynamic"], bad=a["bad"],
    )
    done = match(g[a["dynamic"]], "_0 = const true; goto -> @end;")
    match(g[done["end"]], "return;")
    match(g[a["bad"]], "unreachable;")
    left = match(
        g[b["both"]],
        "$x = copy ((($pair.0: std::option::Option<usize>) as Some).0: usize); "
        "$y = copy ((($pair.1: std::option::Option<usize>) as Some).0: usize); "
        "$diff = core::num::<impl usize>::saturating_sub(copy $x, copy $y)" + CALL,
        pair=a["pair"],
    )
    first = match(g[left["next"]], "$flag = %cmp(move $diff, copy _4); " + BRANCH, diff=left["diff"])
    match(g[first["no"]], "_0 = const false; goto -> @end;", **done)
    right = match(
        g[first["yes"]], "$diff = core::num::<impl usize>::saturating_sub(copy $y, copy $x)" + CALL,
        y=left["y"], x=left["x"],
    )
    second = match(g[right["next"]], "_0 = %cmp(move $diff, copy _2); goto -> @end;", diff=right["diff"], **done)
    return tuple({"Lt": "<", "Le": "<="}[x["cmp"]] for x in (first, second))


def from_mir(text):
    for name in ("coalesce_static_stores", "coalesce_block"):
        concat_inputs(text, name)
        g = blocks(text, name)
        call = match(find(g, "= coalescible_store("), "$flag = coalescible_store(move $w, copy $t, copy $s)" + EDGE)
        result = match(g[call["next"]], BRANCH, flag=call["flag"])
        if name == "coalesce_block":
            if "seal_group(" not in g[result["no"]] or "::checked_add(" not in g[result["yes"]]:
                raise ValueError("unrecognized coalescing decision")
        else:
            add = match(
                g[result["yes"]],
                "$a = copy (*$off); $b = copy (*$size); $sum = core::num::<impl usize>::checked_add(move $a, move $b)"
                + EDGE,
            )
            valid = match(
                g[add["next"]], "$p = &$sum; $flag = Option::<usize>::is_some(move $p)" + EDGE, sum=add["sum"],
            )
            accept = match(g[valid["next"]], BRANCH, flag=valid["flag"], no=result["no"])
            match(g[accept["yes"]], "$key = <A as Clone>::clone(copy $addr)" + EDGE)
    for name in ("schedule_instructions", "coalesce_static_stores"):
        g = blocks(text, name)
        marker = " = block_opt::is_memory_barrier::<A>("
        call = match(find(g, marker).split("; ")[-1], "$flag" + marker + "copy $inst)" + EDGE)
        result = match(g[call["next"]], BRANCH, flag=call["flag"])
        expected = "std::ops::Range::<usize>" if name == "schedule_instructions" else "Vec::<usize>::push("
        if expected not in g[result["yes"]]:
            raise ValueError(f"barrier ignored by {name}")
    return width_test(text), barrier_test(text), seal_test(text), aliases(text), slice_offset(text), fresh(text)


def emit(data):
    width, neg, stop, signs, offset, (step, retry) = data
    left, right = ("≤" if sign == "<=" else "<" for sign in signs)
    eq = {"!=": "≠", "==": "="}[width]
    return f"""
namespace Optimizer.Projected

def nextId (limit last : Nat) := (last + {step}) % limit

def retryId (used : Bool) := {"used" if retry else "!used"}

theorem next_id (limit last : Nat) : nextId limit last = (last + 1) % limit := by rfl
theorem retry_id (used : Bool) : retryId used = used := by rfl

#print axioms next_id
#print axioms retry_id

open Sir.Execution in
def concatSource (n : Nat) (v : Value) : Value :=
  if v.width = n then v
  else ⟨n, (v.word.payload >>> {offset}).setWidth n, (v.word.mask >>> {offset}).setWidth n⟩

open Sir.Execution in
theorem concat_source (n : Nat) (v : Value) :
    concatSource n v = ⟨n, v.word.payload.setWidth n, v.word.mask.setWidth n⟩ := by
  unfold concatSource
  split
  · rename_i h; subst n; simp
  · simp

def concatOrder {{α : Type}} (xs : List α) := xs.reverse

#print axioms concat_source

def rangesAlias (offA : Option Nat) (w : Nat) (offB : Option Nat) (n : Nat) : Bool :=
  match offA, offB with
  | some a, some b => decide (a - b {left} n) && decide (b - a {right} w)
  | _, _ => true

theorem alias_eq (a w b n : Nat) :
    rangesAlias (some a) w (some b) n = decide (w > 0 ∧ n > 0 ∧ a < b+n ∧ b < a+w) := by
  apply Bool.eq_iff_iff.mpr
  simp [rangesAlias]
  omega

def coalescible (width : Nat) (noTriggers noSites : Bool) : Bool :=
  decide (width {eq} 0) && noTriggers && noSites

def barrier (observable mayFail commit : Bool) :=
  observable || {"!" if neg else ""}mayFail || commit

def sealGroup (host mayFail : Bool) := host || {"!" if stop else ""}mayFail

theorem seal_eq (h f : Bool) : sealGroup h f = (h || f) := by rfl

theorem coalescible_eq (w : Nat) (t s : Bool) :
    coalescible w t s = (decide (w ≠ 0) && t && s) := by rfl

theorem barrier_eq (o f c : Bool) : barrier o f c = (o || f || c) := by rfl

#print axioms alias_eq
#print axioms seal_eq
#print axioms coalescible_eq
#print axioms barrier_eq
end Optimizer.Projected
"""
