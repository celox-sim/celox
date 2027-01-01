"""Read x86-64 simplify_cfg and the mutable successor visitor it calls."""

import re

from dce_rules import BRANCH, CALL, EDGE
from typed_rules import blocks, check_inputs, closure_type, find, headers, match, unique

NAME = "mir_opt::simplify_cfg"
ID = "native::mir::BlockId"
INST = "native::mir::MInst"
PHI = "native::mir::PhiNode"
MAP = f"std::collections::HashMap::<{ID}, {ID}, BuildHasherDefault<FxHasher>>"
SET = f"std::collections::HashSet::<{ID}, BuildHasherDefault<FxHasher>>"
CAPTURE = f"std::collections::HashMap<{ID}, {ID}, std::hash::BuildHasherDefault<fxhash::FxHasher>>"
CMP = {"eq": "==", "ne": "!="}


def from_source(function, one, path, mir):
    visitor = one(
        r"(?ms)^[ ]{4}pub\sfn\srewrite_successors\(([^\n]+\n.*?^[ ]{4}\})", mir.read_text())
    if re.sub(r"\s+", "", visitor) != (
        "&mutself,mutrewrite:implFnMut(BlockId)->BlockId){matchself{"
        "MInst::Branch{true_bb,false_bb,..}|MInst::BranchPred{true_bb,false_bb,..}=>{"
        "*true_bb=rewrite(*true_bb);*false_bb=rewrite(*false_bb);}"
        "MInst::JumpTable{targets,..}=>{fortargetintargets{*target=rewrite(*target);}}"
        "MInst::Jump{target}=>*target=rewrite(*target),_=>{}}}"
    ):
        raise ValueError("unsupported mutable successor traversal")
    return one(
        r"^fnsimplify_cfg\(func:&mutMFunction\)\{letentry=func\.blocks\.first\(\)\.map\(\|block\|block\.id\);"
        r"letphi_predecessors=func\.blocks\.iter\(\)\.flat_map\(\|block\|&block\.phis\)"
        r"\.flat_map\(\|phi\|phi\.sources\.iter\(\)\.map\(\|\(pred,_\)\|\*pred\)\)\.collect::<HashSet<_>>\(\);"
        r"letmutredirect:HashMap<BlockId,BlockId>=HashMap::default\(\);forblockin&func\.blocks\{"
        r"ifSome\(block\.id\)(==|!=)entry&&(!?)phi_predecessors\.contains\(&block\.id\)"
        r"&&block\.phis\.is_empty\(\)&&block\.insts\.len\(\)==(\d+)\{ifletMInst::Jump\{target\}=&block\.insts\[0\]"
        r"\{redirect\.insert\(block\.id,\*target\);\}\}\}if!redirect\.is_empty\(\)\{"
        r"letmutresolved:HashMap<BlockId,BlockId>=HashMap::default\(\);for&srcinredirect\.keys\(\)\{"
        r"letmuttarget=src;letmutseen=HashSet::default\(\);whileletSome\(&next\)=redirect\.get\(&target\)\{"
        r"if(!?)seen\.insert\(next\)\{break;\}target=next;\}iftarget(==|!=)src\{resolved\.insert\(src,target\);\}\}"
        r"forblockin&mutfunc\.blocks\{forinstin&mutblock\.insts\{inst\.rewrite_successors\(\|target\|"
        r"resolved\.get\(&target\)\.copied\(\)\.unwrap_or\(target\)\);\}\}func\.blocks\.retain\(\|block\|"
        r"Some\(block\.id\)==entry\|\|(!?)resolved\.contains_key\(&block\.id\)\);\}"
        r"forblockin&mutfunc\.blocks\{letSome\(terminator\)=block\.insts\.last_mut\(\)else\{continue;\};"
        r"lettarget=matchterminator\{MInst::Branch\{true_bb,false_bb,\.\.\}\|MInst::BranchPred\{true_bb,false_bb,\.\.\}"
        r"iftrue_bb(==|!=)false_bb=>Some\(\*true_bb\),MInst::JumpTable\{targets,\.\.\}=>targets\.first\(\)"
        r"\.copied\(\)\.filter\(\|target\|targets\.iter\(\)\.all\(\|candidate\|candidate(==|!=)target\)\),"
        r"_=>None,\};ifletSome\(target\)=target\{\*terminator=MInst::Jump\{target\};\}\}\}$",
        function(path, "simplify_cfg"))


def accept(flag, g, reject):
    arms = match(g[flag["next"]], BRANCH, flag=flag["flag"])
    if arms["no"] == reject:
        return "", arms["yes"]
    if arms["yes"] == reject:
        return "!", arms["no"]
    raise ValueError("guard does not skip the candidate")


def eligible(text, g):
    name = NAME + "::{closure#"
    match(blocks(text, name + "0}")["bb0"], f"_0 = copy ((*_2).0: {ID}); return;")
    match(blocks(text, name + "1}")["bb0"], f"_0 = &((*_2).1: std::vec::Vec<{PHI}>); return;")
    match(blocks(text, name + "2}::{closure#0}")["bb0"], f"$p = &((*_2).0: {ID}); _0 = copy (*$p); return;")
    pred = blocks(text, name + "2}")
    pair = f"({ID}, native::mir::VReg)"
    view = match(pred["bb0"], f"$p = &((*_2).1: std::vec::Vec<{pair}>); "
                 f"$s = <Vec<{pair}> as Deref>::deref(move $p)" + CALL)
    it = match(pred[view["next"]], f"$i = core::slice::<impl [{pair}]>::iter(copy $s)" + CALL, s=view["s"])
    c = closure_type(text, name + "2}::{closure#0}")
    match(pred[it["next"]].replace(c, "C"), f"_0 = <std::slice::Iter<'_, {pair}> as Iterator>::map::<{ID}, C>(move $i, "
          f"const ZeroSized: C)" + CALL, i=it["i"])
    start = match(find(g, f"<Option<{ID}> as PartialEq>"),
                  "$b = copy (($o as Some).0: &native::mir::MBlock); "
                  f"$id = copy ((*$b).0: {ID}); $v = Option::<{ID}>::Some(move $id); "
                  f"$p = &$v; $q = &$entry; $flag = <Option<{ID}> as PartialEq>::%op(move $p, move $q)" + EDGE)
    arms = match(g[start["next"]], BRANCH, flag=start["flag"])
    b, again = start["b"], arms["no"]
    match(g[again], "$p = &mut $it; $o = <std::slice::Iter<'_, native::mir::MBlock> as Iterator>::next(copy $p)"
          + EDGE, o=start["o"])
    test = match(g[arms["yes"]], f"$p = &$pred; $q = &((*$b).0: {ID}); "
                 f"$flag = {SET}::contains::<{ID}>(move $p, copy $q)" + EDGE, b=b)
    neg, label = accept(test, g, again)
    empty = match(g[label], f"$p = &((*$b).1: std::vec::Vec<{PHI}>); $flag = Vec::<{PHI}>::is_empty(move $p)"
                  + EDGE, b=b)
    count = match(g[match(g[empty["next"]], BRANCH, flag=empty["flag"], no=again)["yes"]],
                  f"$p = &((*$b).2: std::vec::Vec<{INST}>); $n = Vec::<{INST}>::len(move $p)" + EDGE, b=b)
    size = match(g[count["next"]], "$flag = Eq(move $n, const %len); " + BRANCH, n=count["n"], no=again)
    item = match(g[size["yes"]], f"$p = &((*$b).2: std::vec::Vec<{INST}>); "
                 f"$i = <Vec<{INST}> as Index<usize>>::index(move $p, const 0_usize)" + EDGE, b=b)
    arm = match(g[item["next"]], "$d = discriminant((*$i)); switchInt(move $d) -> [83: @yes, otherwise: @again];",
                i=item["i"], again=again)
    add = match(g[arm["yes"]], f"$t = &(((*$i) as Jump).0: {ID}); $p = &mut $table; $s = copy ((*$b).0: {ID}); "
                f"$x = copy (*$t); $v = {MAP}::insert(move $p, move $s, move $x)" + EDGE, b=b, i=item["i"])
    match(g[add["next"]], "goto -> @again;", again=again)
    check_inputs(text, NAME, entry=start["entry"], phi_predecessors=test["pred"], redirect=add["table"], block=b)
    return CMP[start["op"]], neg, size["len"].removesuffix("_usize")


def resolve(text, g):
    key = match(find(g, f"<{SET.replace('::<', '<')} as std::default::Default>"),
                f"$p = no_retag copy (($k as Some).0: &{ID}); $s = copy (*$p); $t = copy $s; "
                f"$seen = <{SET.replace('::<', '<')} as std::default::Default>::default()" + EDGE)
    lookup = match(g[key["next"]], "goto -> @label;")["label"]
    get = match(g[lookup], f"$p = &$a; $q = &$t; $v = {MAP}::get::<{ID}>(move $p, copy $q)" + EDGE, t=key["t"])
    test = match(g[get["next"]], "$d = discriminant($v); switchInt(move $d) -> [1: @yes, 0: @no, otherwise: @bad];",
                 v=get["v"])
    add = match(g[test["yes"]], f"$p = no_retag copy (($v as Some).0: &{ID}); $x = copy (*$p); "
                f"$q = &mut $seen; $flag = {SET}::insert(move $q, copy $x)" + EDGE, v=get["v"], seen=key["seen"])
    inverted, label = accept(add, g, test["no"])
    match(g[label], "$t = copy $x; goto -> @lookup;", t=key["t"], x=add["x"], lookup=lookup)
    end = match(g[test["no"]], f"$p = &$t; $q = &$s; $flag = <{ID} as PartialEq>::%op(move $p, move $q)"
                + EDGE, t=key["t"], s=key["s"])
    arms = match(g[end["next"]], BRANCH, flag=end["flag"])
    save = match(g[arms["yes"]], f"$p = &mut $r; $v = copy $t; $u = {MAP}::insert(move $p, copy $s, move $v)"
                 + EDGE, s=key["s"], t=key["t"])
    match(g[save["next"]], "goto -> @join;", join=arms["no"])
    check_inputs(text, NAME, src=key["s"], seen=key["seen"], target=key["t"], next=add["x"],
                 redirect=get["a"], resolved=save["r"])
    return "" if inverted else "!", CMP[end["op"]]


def retain(text):
    lookup = blocks(text, NAME + "::{closure#3}")
    get = match(lookup["bb0"], f"$p = no_retag copy ((*_1).0: &{CAPTURE}); $q = &_2; "
                f"$v = {MAP}::get::<{ID}>(copy $p, copy $q)" + CALL)
    read = match(lookup[get["next"]], f"$r = Option::<&{ID}>::copied(move $v)" + CALL, v=get["v"])
    match(lookup[read["next"]], f"_0 = Option::<{ID}>::unwrap_or(move $r, copy _2)" + CALL, r=read["r"])
    g = blocks(text, NAME + "::{closure#4}")
    entry = match(g["bb0"], f"$v = copy ((*_2).0: {ID}); $x = Option::<{ID}>::Some(move $v); "
                  f"$p = &$x; $q = no_retag copy ((*_1).0: &std::option::Option<{ID}>); "
                  f"$flag = <Option<{ID}> as PartialEq>::eq(move $p, copy $q)" + CALL)
    arm = match(g[entry["next"]], BRANCH, flag=entry["flag"])
    done = match(g[arm["yes"]], "_0 = const true; goto -> @join;")
    test = match(g[arm["no"]], f"$p = no_retag copy ((*_1).1: &{CAPTURE}); $q = &((*_2).0: {ID}); "
                 f"$k = {MAP}::contains_key::<{ID}>(copy $p, copy $q)" + CALL)
    result = g[test["next"]]
    if "Not(" in result:
        match(result, "_0 = Not(move $k); goto -> @join;", k=test["k"], join=done["join"])
        return "!"
    match(result, "_0 = move $k; goto -> @join;", k=test["k"], join=done["join"])
    return ""


def visit(text):
    name = unique((n[3:-1] for n in headers(text) if n.startswith("fn native::mir::<impl ")
                   and n.endswith(">::rewrite_successors(")), "x86 successor visitor")
    g = blocks(text, name)
    arms = match(g["bb0"], "$d = discriminant((*_1)); switchInt(move $d) -> "
                 "[80: @branch, 81: @pred, 82: @table, 83: @jump, otherwise: @skip];")
    call = ("$f = &mut _2; $x = copy (*$p); $v = (move $x,); "
            f"$r = <impl FnMut(BlockId) -> BlockId as FnMut<({ID},)>>::call_mut(move $f, move $v)" + EDGE)
    save = "(*$p) = move $r; "
    done = "_0 = const (); goto -> @end;"
    end = match(g[arms["skip"]], done)["end"]
    jump = match(g[arms["jump"]], f"$p = &mut (((*_1) as Jump).0: {ID}); " + call)
    match(g[jump["next"]], save + done, p=jump["p"], r=jump["r"], end=end)
    for kind, arm in (("Branch", "branch"), ("BranchPred", "pred")):
        refs = match(g[arms[arm]], f"$a = &mut (((*_1) as {kind}).1: {ID}); "
                     f"$b = &mut (((*_1) as {kind}).2: {ID}); goto -> @next;")
        first = match(g[refs["next"]], call, p=refs["a"])
        second = match(g[first["next"]], "(*$a) = move $y; " + call, a=refs["a"], y=first["r"], p=refs["b"])
        match(g[second["next"]], save + done, p=refs["b"], r=second["r"], end=end)
    start = match(g[arms["table"]], f"$p = &mut (((*_1) as JumpTable).3: std::boxed::Box<[{ID}]>); "
                  f"$it = <&mut Box<[{ID}]> as IntoIterator>::into_iter(copy $p)" + EDGE)
    it = match(g[start["next"]], "$i = move $it; goto -> @next;", it=start["it"])
    get = match(g[it["next"]], f"$p = &mut $i; $opt = <std::slice::IterMut<'_, {ID}> as Iterator>::next(copy $p)"
                + EDGE, i=it["i"])
    opt = match(g[get["next"]], "$d = discriminant($opt); switchInt(move $d) -> [0: @stop, 1: @get, otherwise: @bad];",
                opt=get["opt"])
    item = match(g[opt["get"]], f"$p = move (($opt as Some).0: &mut {ID}); " + call, opt=get["opt"])
    match(g[item["next"]], save + "goto -> @again;", p=item["p"], r=item["r"], again=it["next"])
    match(g[opt["stop"]], done, end=end)


def simplify(text, g):
    cases = match(find(g, "[80: "), f"$i = move (($v as Some).0: &mut {INST}); "
                  "$d = discriminant((*$i)); switchInt(move $d) -> [80: @branch, 81: @pred, 82: @table, otherwise: @no];")
    no = match(g[cases["no"]], f"$r = Option::<{ID}>::None; goto -> @join;")
    tests = set()
    for kind, arm in (("Branch", "branch"), ("BranchPred", "pred")):
        eq = match(g[cases[arm]], f"$a = &mut (((*$i) as {kind}).1: {ID}); $p = &$a; "
                   f"$b = &mut (((*$i) as {kind}).2: {ID}); $q = &$b; $x = copy $p; $y = copy $q; "
                   f"$flag = <&mut {ID} as PartialEq>::%op(move $x, move $y)" + EDGE, i=cases["i"])
        yes = match(g[eq["next"]], BRANCH, flag=eq["flag"], no=cases["no"])["yes"]
        match(g[yes], f"$v = copy (*$a); $r = Option::<{ID}>::Some(move $v); goto -> @join;", a=eq["a"], **no)
        tests.add(CMP[eq["op"]])
    read = (f"$x = no_retag copy (*$a); $y = copy ($x.0: std::boxed::BoxRaw<[{ID}]>) as *const [{ID}] "
            "(BoxDerefTransmute); $p = &(*$y); ")
    head = match(g[cases["table"]], f"$a = &mut (((*$i) as JumpTable).3: std::boxed::Box<[{ID}]>); " + read
                 + f"$v = core::slice::<impl [{ID}]>::first(move $p)" + EDGE, i=cases["i"])
    copy = match(g[head["next"]], f"$k = Option::<&{ID}>::copied(move $v)" + EDGE, v=head["v"])
    name = NAME + "::{closure#5}"
    filt = match(g[copy["next"]].replace(closure_type(text, name), "C"), read + "$f = C { targets: move $p }; "
                 f"$r = Option::<{ID}>::filter::<C>(move $k, move $f)" + EDGE, a=head["a"], r=no["r"], k=copy["k"])
    match(g[filt["next"]], "goto -> @join;", join=no["join"])
    found = match(g[no["join"]], "$d = discriminant($r); switchInt(move $d) -> [1: @yes, 0: @again, otherwise: @bad];",
                  r=no["r"])
    store = match(g[found["yes"]], f"$v = copy (($r as Some).0: {ID}); $j = {INST}::Jump {{ target: copy $v }}; "
                  "drop((*$i))" + EDGE, r=no["r"], i=cases["i"])
    match(g[store["next"]], "(*$i) = move $j; goto -> @again;", i=cases["i"], j=store["j"], again=found["again"])
    table = blocks(text, name)
    it = match(table["bb0"], f"$p = no_retag copy (_1.0: &[{ID}]); $i = core::slice::<impl [{ID}]>::iter(copy $p)"
               + CALL)
    test = name + "::{closure#0}"
    match(table[it["next"]].replace(closure_type(text, test), "C"),
          "$s = &mut $i; $p = &_2; $f = C { target: move $p }; "
          f"_0 = <std::slice::Iter<'_, {ID}> as Iterator>::all::<C>(move $s, move $f)" + CALL, i=it["i"])
    eq = match(blocks(text, test)["bb0"], f"$p = &_2; $q = no_retag copy ((*_1).0: &&{ID}); "
               f"_0 = <&{ID} as PartialEq>::%op(move $p, copy $q)" + CALL)
    return unique(tests, "shared branch comparison"), CMP[eq["op"]]


def from_mir(text):
    g = blocks(text, NAME)
    visit(text)
    return (*eligible(text, g), *resolve(text, g), retain(text), *simplify(text, g))


def emit(rules):
    entry, pred, size, stop, save, keep, pair, table = rules
    return f"""
namespace Optimizer.Projected

def cfgEligible (i : Nat) (entry : Option Nat) (used empty : Bool) (n : Nat) :=
  some i {entry} entry && {pred}used && empty && n == {size}
def cfgBreak (fresh : Bool) := {stop}fresh
def cfgInsert (src dst : Nat) := if dst {save} src then some dst else none
def cfgRetain (i : Nat) (entry resolved : Option Nat) := some i == entry || {keep}resolved.isSome
def cfgPair (a b : Nat) := if a {pair} b then some a else none
def cfgTable (xs : List Nat) := xs.head?.filter (fun t => xs.all (fun x => x {table} t))

theorem cfg_eligible (i entry used empty n) : cfgEligible i entry used empty n =
    (some i != entry && !used && empty && n == 1) := by rfl
theorem cfg_break (fresh) : cfgBreak fresh = !fresh := by rfl
theorem cfg_insert (s t) : cfgInsert s t = (if t != s then some t else none) := by rfl
theorem cfg_retain (i entry resolved) : cfgRetain i entry resolved =
    (some i == entry || !resolved.isSome) := by rfl
theorem cfg_pair (a b) : cfgPair a b = (if a == b then some a else none) := by rfl
theorem cfg_table (xs) : cfgTable xs =
    xs.head?.filter (fun t => xs.all (fun x => x == t)) := by rfl

#print axioms cfg_eligible
#print axioms cfg_break
#print axioms cfg_insert
#print axioms cfg_retain
#print axioms cfg_pair
#print axioms cfg_table
end Optimizer.Projected
"""
