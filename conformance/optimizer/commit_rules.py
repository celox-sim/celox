"""Projection of the SIR static publication and partition checks.

The choice of candidate ranges is immaterial to the proof. It quantifies
over *every* list presented to covers_commit, including empty, overlapping,
out-of-order and overflowing lists.
"""

import re

from typed_rules import COMPARISONS, blocks, check_inputs, closure_type, find, match

CALL = " -> [return: @next, unwind continue];"
EDGE = " -> [return: @next, unwind: @cleanup];"
BRANCH = "switchInt(move $test) -> [0: @no, otherwise: @yes];"
ADDR = "RegionedAbsoluteAddrBase<StateObjectId>"
FULL_ADDR = "celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>"
SIR = f"celox_sir::SIRInstruction<{ADDR}>"
CALLERS = ("inline_commit_forwarding_with_hazards", "split_wide_commits", "optimize_commit_sinking_with_hazards")


def from_source(function, one, path):
    for name in CALLERS:
        one(
            r"let Some\(\(src_addr,dst_addr,off,bits\)\) = plain_publication\(inst\)"
            r"else \{continue;\};",
            function(path, name),
        )
    trigger = one(
        r"^fn plain_publication\(inst:&SIRInstruction<RegionedAbsoluteAddr>,\)"
        r"->Option<\(RegionedAbsoluteAddr,RegionedAbsoluteAddr,usize,usize\)>\{"
        r"let SIRInstruction::Commit\(src,dst,SIROffset::Static\(off\),bits,triggers\)"
        r"=inst else\{return None;\};"
        r"if src\.region!=WORKING_REGION\|\|dst\.region!=STABLE_REGION\|\|"
        r"src\.absolute_addr\(\)!=dst\.absolute_addr\(\)\|\|(!?)triggers\.is_empty\(\)"
        r"\{return None;\}off\.checked_add\(\*bits\)\?;Some\(\(\*src,\*dst,\*off,\*bits\)\)\}$",
        function(path, "plain_publication"),
    )
    cmp = r"(<=|>=|==|!=|<|>)"
    guards = one(
        r"^fn covers_commit\(mut next:usize,mut remaining:usize,"
        r"parts:impl Iterator<Item=\(usize,usize\)>,\)->bool\{"
        r"for\(offset,width\)in parts\{if offset" + cmp + r"next\|\|width" + cmp + r"0\|\|width" + cmp +
        r"remaining\{return false;\}let Some\(end\)=next\.checked_add\(width\)else\{return false;\};"
        r"next=end;remaining-=width;\}remaining" + cmp + r"0\}$",
        function(path, "covers_commit"),
    )
    split = function(path, "split_wide_commits")
    one(r"if!covers_commit\(off,bits,sub_ranges\.iter\(\)\.copied\(\)\)\{continue;\}", split)
    fields = one(
        r"let new_commits:Vec<SIRInstruction<RegionedAbsoluteAddr>>=sub_ranges\.iter\(\)"
        r"\.map\(\|\(sub_off,sub_bits\)\|\{SIRInstruction::Commit\((\w+),(\w+),"
        r"SIROffset::Static\(\*(\w+)\),\*(\w+),Default::default\(\),\)\}\)\.collect\(\);"
        r"replacements\.push\(\(idx,new_commits\)\);",
        split,
    )
    one(
        r"for\(idx,new_insts\)inreplacements\.into_iter\(\)\.rev\(\)\{"
        r"merge_block\.instructions\.remove\(idx\);for\(j,inst\)innew_insts\.into_iter\(\)\.enumerate\(\)"
        r"\{merge_block\.instructions\.insert\(idx\+j,inst\);\}\}",
        split,
    )
    scan = one(
        r"ranges\.sort_unstable\(\);letmutprior_end=0;"
        r"for\(i,&\(start,end\)\)inranges\.iter\(\)\.enumerate\(\)\{"
        r"ifprior_end" + cmp + r"start&&ranges\.get\(i\+1\)\.is_none_or\(\|&\(next,_\)\|end" +
        cmp + r"next\)\{exclusive\.insert\(\(addr,start,end\)\);\}"
        r"prior_end=prior_end\.(max|min)\(end\);\}\}exclusive\}$",
        function(path, "exclusive_working_reads"),
    )
    one(
        r"ifhazards\.overlaps\(dst_addr\.absolute_addr\(\),off,bits\)\|\|"
        r"!hazards\.exclusive_reads\.contains\(&\(src_addr\.absolute_addr\(\),off,off\+bits\)\)"
        r"\{continue;\}",
        function(path, "inline_commit_forwarding_with_hazards"),
    )
    return bool(trigger), guards, fields, scan


def partition(text):
    g = blocks(text, "covers_commit")
    ty = "impl Iterator<Item = (usize, usize)>"
    setup = match(g["bb0"], f"$iter = <{ty} as IntoIterator>::into_iter(copy _3)" + CALL)
    init = match(g[setup["next"]], "$it = move $iter; goto -> @head;", iter=setup["iter"])
    fetch = match(
        g[init["head"]], f"$ptr = &mut $it; $item = <{ty} as Iterator>::next(copy $ptr)" + EDGE,
        it=init["it"],
    )
    arm = match(
        g[fetch["next"]],
        "$d = discriminant($item); switchInt(move $d) -> [0: @end, 1: @part, otherwise: @bad];",
        item=fetch["item"],
    )
    match(g[arm["bad"]], "unreachable;")
    pos = match(
        g[arm["part"]],
        "$offset = copy ((($item as Some).0: (usize, usize)).0: usize); "
        "$width = copy ((($item as Some).0: (usize, usize)).1: usize); "
        "$n = copy _1; $test = %cmp(copy $offset, move $n); " + BRANCH,
        item=fetch["item"],
    )
    empty = match(
        g[pos["no"]], "$flag = %cmp(copy $width, const 0_usize); " + BRANCH,
        width=pos["width"], yes=pos["yes"],
    )
    size = match(
        g[empty["no"]],
        "$left = copy _2; $test = %cmp(copy $width, move $left); " + BRANCH,
        width=pos["width"], yes=pos["yes"],
    )
    fail = match(g[pos["yes"]], "_0 = const false; goto -> @drop;")
    add = match(
        g[size["no"]],
        "$n = copy _1; $sum = core::num::<impl usize>::checked_add(move $n, copy $width)" + EDGE,
        width=pos["width"],
    )
    result = match(
        g[add["next"]],
        "$d = discriminant($sum); switchInt(move $d) -> [1: @ok, 0: @overflow, otherwise: @bad];",
        sum=add["sum"], bad=arm["bad"],
    )
    match(g[result["overflow"]], "_0 = const false; goto -> @drop;", drop=fail["drop"])
    step = match(
        g[result["ok"]],
        "$end = copy (($sum as Some).0: usize); _1 = copy $end; "
        "$diff = SubWithOverflow(copy _2, copy $width); "
        'assert(!move ($diff.1: bool), "attempt to compute `{} - {}`, which would overflow", '
        "copy _2, copy $width) -> [success: @ok, unwind: @cleanup];",
        sum=add["sum"], width=pos["width"],
    )
    match(g[step["ok"]], "_2 = move ($diff.0: usize); goto -> @head;", diff=step["diff"], head=init["head"])
    done = match(g[arm["end"]], "drop($it)" + CALL, it=init["it"])
    final = match(g[done["next"]], "$left = copy _2; _0 = %cmp(move $left, const 0_usize); goto -> @end;")
    match(g[fail["drop"]], "drop($it)" + CALL, it=init["it"], next=final["end"])
    match(g[final["end"]], "return;")
    return tuple(COMPARISONS[test["cmp"]] for test in (pos, empty, size, final))


def publication(text):
    g = blocks(text, "plain_publication")
    result = f"Option::<({ADDR}, {ADDR}, usize, usize)>"
    arm = match(g["bb0"], "$d = discriminant((*_1)); switchInt(move $d) -> [%tag: @commit, otherwise: @skip];")
    miss = match(g[arm["skip"]], f"_0 = {result}::None; goto -> @end;")
    match(g[miss["end"]], "return;")
    static = match(
        g[arm["commit"]],
        "$d = discriminant((((*_1) as Commit).2: celox_sir::SIROffset)); "
        "switchInt(move $d) -> [%tag: @static, otherwise: @skip];",
        skip=arm["skip"],
    )
    source = match(
        g[static["static"]],
        f"$src = &(((*_1) as Commit).0: {FULL_ADDR}); $dst = &(((*_1) as Commit).1: {FULL_ADDR}); "
        "$off = &(((((*_1) as Commit).2: celox_sir::SIROffset) as Static).0: usize); "
        "$bits = &(((*_1) as Commit).3: usize); "
        "$triggers = &(((*_1) as Commit).4: std::vec::Vec<celox_design::TriggerIdWithKind>); "
        "$region = copy ((*$src).0: u32); $test = Ne(move $region, const celox_design::WORKING_REGION); " + BRANCH,
    )
    reject = source["yes"]
    match(g[reject], f"_0 = {result}::None; goto -> @end;", end=miss["end"])
    dest = match(
        g[source["no"]],
        "$region = copy ((*$dst).0: u32); $test = Ne(move $region, const celox_design::STABLE_REGION); " + BRANCH,
        dst=source["dst"], yes=reject,
    )
    address = "RegionedAbsoluteAddrBase::<StateObjectId>::absolute_addr"
    lhs = match(g[dest["no"]], f"$a = {address}(copy $src)" + CALL, src=source["src"])
    rhs = match(
        g[lhs["next"]], f"$l = &$a; $b = {address}(copy $dst)" + CALL, a=lhs["a"], dst=source["dst"]
    )
    eq = match(
        g[rhs["next"]],
        "$r = &$b; $test = <AbsoluteAddrBase<StateObjectId> as PartialEq>::ne(move $l, move $r)" + CALL,
        b=rhs["b"], l=rhs["l"],
    )
    cmp = match(g[eq["next"]], BRANCH, test=eq["test"], yes=reject)
    query = match(
        g[cmp["no"]], "$test = Vec::<celox_design::TriggerIdWithKind>::is_empty(copy $triggers)" + CALL,
        triggers=source["triggers"],
    )
    cond = match(g[query["next"]], BRANCH, test=query["test"])
    empty = cond["no"] == reject
    if not empty and cond["yes"] != reject:
        raise ValueError("unhandled publication guard")
    checked = match(
        g[cond["yes" if empty else "no"]],
        "$a = copy (*$off); $b = copy (*$bits); "
        "$sum = core::num::<impl usize>::checked_add(move $a, move $b)" + CALL,
        off=source["off"], bits=source["bits"],
    )
    branch = match(
        g[checked["next"]], "$v = <Option<usize> as Try>::branch(move $sum)" + CALL, sum=checked["sum"]
    )
    ok = match(
        g[branch["next"]],
        "$d = discriminant($v); switchInt(move $d) -> [0: @ok, 1: @error, otherwise: @bad];",
        v=branch["v"],
    )
    match(g[ok["bad"]], "unreachable;")
    match(
        g[ok["error"]],
        f"_0 = <Option<({ADDR}, {ADDR}, usize, usize)> as FromResidual<Option<!>>>::from_residual"
        "(const Option::<!>::None)" + CALL, next=miss["end"],
    )
    match(
        g[ok["ok"]],
        "$end_off = copy (($v as Continue).0: usize); $s = copy (*$src); $d = copy (*$dst); "
        "$o = copy (*$off); $n = copy (*$bits); $tuple = (move $s, move $d, move $o, move $n); "
        f"_0 = {result}::Some(move $tuple); goto -> @end;",
        v=branch["v"], end=miss["end"], **{k: source[k] for k in ("src", "dst", "off", "bits")},
    )
    return empty


def split_part(text):
    name = "split_wide_commits"
    for caller in CALLERS:
        call = find(blocks(text, caller), " = plain_publication(copy ")
        inst = re.search(r"plain_publication\(copy (_\d+)\)", call)
        if not inst:
            raise ValueError(f"missing plain publication at {caller}")
        check_inputs(text, caller, inst=inst.group(1))
    g = blocks(text, name)
    part = "(usize, usize)"
    it = f"std::slice::Iter<'_, {part}>"
    test = match(
        find(g, " = covers_commit::"),
        f"$test = covers_commit::<Copied<{it}>>(copy $off, copy $bits, move $parts)" + EDGE,
    )
    edge = match(g[test["next"]], BRANCH, test=test["test"])
    failure = match(g[edge["no"]], "drop($ranges)" + EDGE)
    check_inputs(text, name, off=test["off"], bits=test["bits"], sub_ranges=failure["ranges"])
    fn = name + "::{closure#4}"
    ty = closure_type(text, fn)
    make = match(
        find(g, ty + " { src_addr:").replace(ty, "Closure"),
        "$s = &$src; $d = &$dst; $f = Closure { src_addr: move $s, dst_addr: move $d }; "
        f"$map = <{it} as Iterator>::map::<{SIR}, Closure>(move $iter, move $f)" + EDGE,
    )
    check_inputs(text, name, src_addr=make["src"], dst_addr=make["dst"])
    collected = match(
        g[make["next"]].replace(ty, "Closure"),
        f"$vec = <Map<{it}, Closure> as Iterator>::collect::<Vec<{SIR}>>(move $map)" + EDGE,
        map=make["map"],
    )
    push = match(
        g[collected["next"]],
        "$ptr = &mut $edits; $pair = (copy $idx, copy $vec); "
        f"$tmp = Vec::<(usize, Vec<{SIR}>)>::push(move $ptr, move $pair)" + EDGE,
        vec=collected["vec"],
    )
    check_inputs(text, name, replacements=push["edits"], idx=push["idx"], new_commits=collected["vec"])
    # Both the checked iterator and the emitting iterator must borrow
    # the same vector of (start, width) pairs.
    for local, copied in ((test["parts"], True), (make["iter"], False)):
        start = find(g, f"{local} = ")
        if copied:
            row = match(
                start, f"$parts = <{it} as Iterator>::copied::<'_, {part}>(move $iter)" + EDGE,
                parts=local,
            )
            if g[row["next"]] != find(g, " = covers_commit::"):
                raise ValueError("checked ranges must go to covers_commit")
            local = row["iter"]
        it_call = match(
            find(g, f"{local} = "),
            f"$iter = core::slice::<impl [{part}]>::iter(copy $slice)" + EDGE, iter=local,
        )
        if g[it_call["next"]] != start and copied:
            raise ValueError("unexpected range iterator consumer")
        if not copied and g[it_call["next"]] != find(g, ty + " { src_addr:"):
            raise ValueError("expected the part constructor")
        borrow = match(
            find(g, f'{it_call["slice"]} = '),
            f"$vec = &$ranges; $slice = <Vec<{part}> as Deref>::deref(move $vec)" + EDGE,
            slice=it_call["slice"], ranges=failure["ranges"],
        )
        if g[borrow["next"]] != find(g, f"{local} = "):
            raise ValueError("unexpected consumer of sub_ranges")

    closure = blocks(text, fn)
    fields = match(
        closure["bb0"],
        "$off = &((*_2).0: usize); $bits = &((*_2).1: usize); "
        f"$left = no_retag copy ((*_1).0: &{FULL_ADDR}); $src = copy (*$left); "
        f"$right = no_retag copy ((*_1).1: &{FULL_ADDR}); $dst = copy (*$right); "
        "$k = copy (*$start); $static = celox_sir::SIROffset::Static(move $k); $n = copy (*$width); "
        "$triggers = <Vec<celox_design::TriggerIdWithKind> as Default>::default()" + CALL,
    )
    result = match(
        closure[fields["next"]],
        f"_0 = celox_sir::SIRInstruction::<{ADDR}>::Commit(move $src, move $dst, "
        "move $static, move $n, move $triggers); return;",
        static=fields["static"], n=fields["n"], triggers=fields["triggers"],
    )
    addresses = {fields["src"]: "src_addr", fields["dst"]: "dst_addr"}
    operands = {fields["off"]: "sub_off", fields["bits"]: "sub_bits"}
    return (addresses[result["src"]], addresses[result["dst"]],
            operands[fields["start"]], operands[fields["width"]])


def exclusive(text):
    """Extract both comparisons and the running endpoint from the sorted scan."""
    name = "exclusive_working_reads"
    g = blocks(text, name)
    ty = "(usize, usize)"
    pos = match(
        find(g, "as Some).0: (usize, &(usize, usize))"),
        "$i = copy ((($item as Some).0: (usize, &(usize, usize))).0: usize); "
        "$l = no_retag copy ((($item as Some).0: (usize, &(usize, usize))).1: &(usize, usize)); "
        "$start = copy ((*$l).0: usize); "
        "$r = no_retag copy ((($item as Some).0: (usize, &(usize, usize))).1: &(usize, usize)); "
        "$end = copy ((*$r).1: usize); $p = copy $prior; $test = %cmp(move $p, copy $start); " + BRANCH,
    )
    borrow = match(
        g[pos["yes"]], f"$ptr = &$ranges; $slice = <Vec<{ty}> as Deref>::deref(move $ptr)" + EDGE,
    )
    index = match(
        g[borrow["next"]],
        "$inc = AddWithOverflow(copy $i, const 1_usize); "
        'assert(!move ($inc.1: bool), "attempt to compute `{} + {}`, which would overflow", '
        "copy $i, const 1_usize) -> [success: @next, unwind: @cleanup];",
        i=pos["i"],
    )
    get = match(
        g[index["next"]],
        f"$j = move ($inc.0: usize); $opt = core::slice::<impl [{ty}]>::get::<usize>(copy $slice, move $j)" + EDGE,
        inc=index["inc"], slice=borrow["slice"],
    )
    pred = name + "::{closure#2}"
    test = match(
        g[get["next"]].replace(closure_type(text, pred), "Test"),
        "$ptr = &$end; $f = Test { end: move $ptr }; "
        f"$test = Option::<&{ty}>::is_none_or::<Test>(move $opt, move $f)" + EDGE,
        end=pos["end"], opt=get["opt"],
    )
    after = match(
        blocks(text, pred)["bb0"],
        "$start = copy ((*_2).0: usize); $ref = no_retag copy (_1.0: &usize); "
        "$end = copy (*$ref); _0 = %cmp(move $end, copy $start); return;",
    )
    edge = match(g[test["next"]], BRANCH, test=test["test"], no=pos["no"])
    insert = match(
        g[edge["yes"]],
        "$ptr = &mut $set; $key = (copy $addr, copy $start, copy $end); "
        "$tmp = std::collections::HashSet::<(AbsoluteAddrBase<StateObjectId>, usize, usize), "
        "BuildHasherDefault<FxHasher>>::insert(move $ptr, move $key)" + EDGE,
        start=pos["start"], end=pos["end"],
    )
    check_inputs(text, name, start=pos["start"], end=pos["end"], prior_end=pos["prior"],
                 i=pos["i"], ranges=borrow["ranges"], addr=insert["addr"], exclusive=insert["set"])
    match(g[insert["next"]], "goto -> @step;", step=pos["no"])
    step = match(
        g[pos["no"]], "$p = copy $prior; $v = <usize as Ord>::%op(move $p, copy $end)" + EDGE,
        prior=pos["prior"], end=pos["end"],
    )
    match(g[step["next"]], "$prior = move $v; goto -> @loop;", prior=pos["prior"], v=step["v"])
    if step["op"] not in ("min", "max"):
        raise ValueError("unsupported endpoint update")
    return COMPARISONS[pos["cmp"]], COMPARISONS[after["cmp"]], step["op"]


def from_mir(text):
    return publication(text), partition(text), split_part(text), exclusive(text)


def emit(data):
    trigger_empty, guards, fields, scan = data
    ops = {"==": "=", "!=": "≠", "<": "<", ">": ">", "<=": "≤", ">=": "≥"}
    pos, empty, size, done = (ops[c] for c in guards)
    left, right = (ops[c] for c in scan[:2])
    args = {"src_addr": "src", "dst_addr": "dst", "sub_off": "p.1", "sub_bits": "p.2"}
    call = " ".join(args[f] for f in fields)
    return f"""
namespace Optimizer.Projected
open Sir.Execution

def plainPublication (working stable same empty : Bool) (off bits limit : Nat) : Bool :=
  working && stable && same && {"empty" if trigger_empty else "!empty"} && decide (off + bits ≤ limit)

def coversCommit (limit : Nat) : Nat → Nat → List (Nat × Nat) → Bool
  | _, left, [] => decide (left {done} 0)
  | next, left, (off, n) :: rest =>
    if off {pos} next ∨ n {empty} 0 ∨ n {size} left then false
    else if next + n ≤ limit then coversCommit limit (next+n) (left-n) rest else false

def commitPart {{w : Nat → Nat}} (src dst : Nat) (p : Nat × Nat) : Instruction w :=
  .commit {call} []

def exclusiveStep (prior start stop : Nat) (next : Option Nat) : Bool × Nat :=
  (decide (prior {left} start) && next.all (fun n => decide (stop {right} n)), {scan[2]} prior stop)

theorem exclusive_step (prior start stop : Nat) (next : Option Nat) :
    exclusiveStep prior start stop next =
      (decide (prior ≤ start) && next.all (fun n => decide (stop ≤ n)), max prior stop) := by rfl

theorem publication_guard (working stable same empty : Bool) (off bits limit : Nat) :
    plainPublication working stable same empty off bits limit =
    (working && stable && same && empty && decide (off + bits ≤ limit)) := by rfl

theorem covers_nil (limit next left : Nat) :
    coversCommit limit next left [] = true ↔ left = 0 := by simp [coversCommit]

theorem covers_step (limit next left off n : Nat) (rest : List (Nat × Nat)) :
    coversCommit limit next left ((off, n) :: rest) = true ↔
      off = next ∧ 0 < n ∧ n ≤ left ∧ next + n ≤ limit ∧
        coversCommit limit (next+n) (left-n) rest = true := by
  rw [coversCommit]
  grind only

theorem commit_part {{w : Nat → Nat}} (src dst : Nat) (p : Nat × Nat) :
    commitPart (w := w) src dst p = .commit src dst p.1 p.2 [] := by rfl

#print axioms publication_guard
#print axioms covers_nil
#print axioms covers_step
#print axioms commit_part
#print axioms exclusive_step
end Optimizer.Projected
"""
