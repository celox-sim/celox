"""SIR copy sources, transitive lookup and rewriting instruction and edge operands."""

import re

from dce_rules import BRANCH, CALL, EDGE
from forwarding_rules import FUNCTION, INSERT, LOOKUP, REGISTER
from typed_rules import blocks, check_inputs, closure_type, find, headers, match, unique

RESOLVE = "resolve_transitive_aliases"
APPLY = "apply_aliases_to_inst"
DICT = "std::collections::HashMap<" + REGISTER + ", " + REGISTER + ", BuildHasherDefault<FxHasher>>"
GET = DICT.replace("Map<", "Map::<") + "::get::<" + REGISTER + ">"


def from_source(function, one, shared, path):
    stop = one(
        re.escape("letmutresolved=HashMap::default();for(&from,&to)inaliases{letmuttarget=to;"
                  "whileletSome(&next)=aliases.get(&target){ifnext") + "(==|!=)" +
        re.escape("target{break;}target=next;}resolved.insert(from,target);}resolved}") + "$",
        function(shared, RESOLVE),
    )
    src = function(path, FUNCTION)
    ident = one(re.escape("SIRInstruction::Unary(dst,UnaryOp::Ident,src)ifregister_map.get(dst)") +
                "(==|!=)" + re.escape("register_map.get(src)=>{aliases.insert(*dst,*src);}"), src)
    mux = one(re.escape("SIRInstruction::Mux(dst,_,then_value,else_value)ifthen_value") +
              "(==|!=)" + re.escape("else_value&&register_map.get(dst)") +
              "(==|!=)" + re.escape("register_map.get(then_value)=>{aliases.insert(*dst,*then_value);}"), src)
    rewrite = "for_each_use_mut(|register|{ifletSome(&alias)=aliases.get(register){*register=alias;}});"
    one(re.escape("{inst." + rewrite + "}") + "$", function(path, APPLY))
    run = re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", path.read_text()))
    one(re.escape("letaliases=resolve_transitive_aliases(&aliases);forblockineu.blocks.values_mut(){"
                  "forinstructionin&mutblock.instructions{apply_aliases_to_inst(instruction,&aliases);}"
                  "block.terminator." + rewrite +
                  "}super::super::dataflow::pass_vectorize_concat::remove_dead_definitions(eu);"), run)
    return stop, ident, *mux


def walk(text):
    g = blocks(text, RESOLVE)
    init = match(g["bb0"], "$out = <" + DICT + " as Default>::default()" + CALL)
    it = match(g[init["next"]], "$it = <&" + DICT + " as IntoIterator>::into_iter(copy _1)" + EDGE)
    start = match(g[it["next"]], "$items = move $it; goto -> @head;", it=it["it"])
    nxt = match(g[start["head"]], "$ptr = &mut $items; $pair = <std::collections::hash_map::Iter<'_, "
                + REGISTER + ", " + REGISTER + "> as Iterator>::next(copy $ptr)" + EDGE,
                items=start["items"])
    test = match(g[nxt["next"]], "$tag = discriminant($pair); switchInt(move $tag) -> "
                 "[0: @ret, 1: @body, otherwise: @bad];", pair=nxt["pair"])
    match(g[test["ret"]], "_0 = move $out; return;", out=init["out"])
    pair = "(&$reg, &$reg)"
    key = match(g[test["body"]], "$p = no_retag copy ((($pair as Some).0: " + pair +
                ").0: &$reg); $from = copy (*$p); $q = no_retag copy ((($pair as Some).0: " + pair +
                ").1: &$reg); $to = copy (*$q); $target = copy $to; goto -> @loop;",
                pair=nxt["pair"], reg=REGISTER)
    call = match(g[key["loop"]], "$ptr = &$target; $opt = " + GET + "(copy _1, copy $ptr)" + EDGE,
                 target=key["target"])
    present = match(g[call["next"]], "$tag = discriminant($opt); switchInt(move $tag) -> "
                    "[1: @more, 0: @write, otherwise: @bad];", opt=call["opt"])
    cmp = match(g[present["more"]], "$p = no_retag copy (($opt as Some).0: &$reg); "
                "$v = copy (*$p); $l = &$v; $r = &$target; $flag = <$reg as PartialEq>"
                "::%op(move $l, move $r)" + EDGE, opt=call["opt"], reg=REGISTER, target=key["target"])
    sel = match(g[cmp["next"]], BRANCH, flag=cmp["flag"], yes=present["write"])
    match(g[sel["no"]], "$target = copy $v; goto -> @loop;",
          target=key["target"], v=cmp["v"], loop=key["loop"])
    out = match(g[present["write"]], "$ptr = &mut $out; $x = copy $target; $u = " + INSERT +
                "(move $ptr, copy $orig, move $x)" + EDGE,
                out=init["out"], target=key["target"], orig=key["from"])
    match(g[out["next"]], "goto -> @head;", head=start["head"])
    return cmp["op"]


def rewrite_use(text, name):
    g = blocks(text, name)
    d = DICT.replace("BuildHasherDefault<FxHasher>", "std::hash::BuildHasherDefault<fxhash::FxHasher>")
    read = match(g["bb0"], "$map = no_retag copy ((*_1).0: &" + d + "); "
                 "$r = &(*_2); $opt = " + GET + "(copy $map, move $r)" + CALL)
    test = match(g[read["next"]], "$tag = discriminant($opt); switchInt(move $tag) -> "
                 "[1: @some, 0: @none, otherwise: @bad];", opt=read["opt"])
    done = match(g[test["some"]], "$ptr = no_retag copy (($opt as Some).0: &" + REGISTER +
                 "); $r = copy (*$ptr); (*_2) = copy $r; _0 = const (); goto -> @end;", opt=read["opt"])
    match(g[test["none"]], "_0 = const (); goto -> @end;", end=done["end"])
    match(g[done["end"]], "return;")
    return closure_type(text, name)


def application(text):
    fn = unique((s[3:-1] for s in headers(text) if s.startswith("fn pass_store_load_forwarding::<impl at ")
                 and s.endswith(">::run(")), "StoreLoadForwardingPass::run")
    g = blocks(text, fn)
    f = rewrite_use(text, APPLY + "::{closure#0}")
    match(blocks(text, APPLY)["bb0"], "$f = $closure { aliases: copy _2 }; $u = effects::<impl "
          "celox_sir::SIRInstruction<RegionedAbsoluteAddrBase<StateObjectId>>>::for_each_use_mut"
          "::<$closure>(copy _1, move $f)" + CALL, closure=f)
    done = match(find(g, "resolve_transitive_aliases("), "$ptr = &$map; "
                 "$out = resolve_transitive_aliases(copy $ptr)" + EDGE)
    match(find(g, "apply_aliases_to_inst("), "$i = move (($item as Some).0: &mut celox_sir::"
          "SIRInstruction<celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>>); "
          "$ptr = &$out; $u = apply_aliases_to_inst(copy $i, copy $ptr)" + EDGE, out=done["out"])
    match(find(g, "for_each_use_mut"), "$t = &mut ((*$b).3: celox_sir::SIRTerminator); $ptr = &$out; "
          "$f = $closure { aliases: move $ptr }; $u = effects::<impl celox_sir::SIRTerminator>"
          "::for_each_use_mut::<$closure>(move $t, move $f)" + EDGE, out=done["out"],
          closure=rewrite_use(text, fn + "::{closure#0}"))
    match(find(g, "remove_dead_definitions("), "$u = remove_dead_definitions(copy _2)" + EDGE)



def candidates(text):
    g = blocks(text, FUNCTION)
    # Read the two fields, compare the complete register types, then follow
    # the yes edge to the insertion. Ident is UnaryOp discriminant zero.
    unary = find(g, " as Unary).1: celox_design::UnaryOp")
    ident = unique(re.findall(r"\[0: (bb\d+)", unary), "UnaryOp::Ident")
    pair = "$d = &mut (((*$i) as %kind).0: $reg); $dp = &$d; " \
           "$x = &mut (((*$i) as %kind).2: $reg); $xp = &$x; "
    dst = "$a = no_retag copy (*$dp); $ptr = &(*$a); $ty = " + LOOKUP + "(copy _2, move $ptr)" + EDGE

    def guard(start, d, x, xp, ty):
        b = match(g[start], "$l = &$ty; $a = no_retag copy (*$xp); $ptr = &(*$a); $src = " +
                  LOOKUP + "(copy _2, move $ptr)" + EDGE, ty=ty, xp=xp)
        test = match(g[b["next"]], "$r = &$src; $flag = <Option<&celox_sir::RegisterType> as PartialEq>"
                     "::%op(move $l, move $r)" + EDGE, src=b["src"], l=b["l"])
        branch = match(g[test["next"]], BRANCH, flag=test["flag"])
        ins = match(g[branch["yes"]], "$map = &mut $aliases; $to = copy (*$d); $from = copy (*$x); "
                    "$u = " + INSERT + "(move $map, move $to, move $from)" + EDGE, d=d, x=x)
        check_inputs(text, FUNCTION, aliases=ins["aliases"])
        return test["op"]

    v = match(g[ident], pair + dst, kind="Unary", reg=REGISTER)
    check_inputs(text, FUNCTION, inst=v["i"])
    one = guard(v["next"], v["d"], v["x"], v["xp"], v["ty"])
    mux = unique((b for b in g.values() if " as Mux).0: " in b and " as PartialEq>::" in b),
                 "equal arms")
    w = match(mux, pair + "$y = &mut (((*$i) as Mux).3: $reg); $yp = &$y; "
              "$flag = <&mut $reg as PartialEq>::%op(copy $xp, copy $yp)" + EDGE,
              kind="Mux", reg=REGISTER, i=v["i"])
    sel = match(g[w["next"]], BRANCH, flag=w["flag"])
    a = match(g[sel["yes"]], dst, dp=w["dp"])
    return one, w["op"], guard(a["next"], w["d"], w["x"], w["xp"], a["ty"])


def from_mir(text):
    application(text)
    operators = {"eq": "==", "ne": "!="}
    return tuple(operators[x] for x in (walk(text), *candidates(text)))


def emit(rules):
    stop, ident, same, mux = ({"==": "=", "!=": "≠"}[x] for x in rules)
    return f"""
namespace Optimizer.Projected

def copyIdent (typesEqual : Bool) := decide (typesEqual {ident} true)
def copyMux (yes no : Nat) (typesEqual : Bool) :=
  decide (yes {same} no) && decide (typesEqual {mux} true)
def stopAlias (target next : Nat) := decide (next {stop} target)

/-- The fuel bound is proved from SSA in SirAliasFlow. -/
def aliasWalk (a : Nat → Option Nat) : Nat → Nat → Nat
  | 0, x => x
  | n+1, x =>
    match a x with
    | none => x
    | some y => if stopAlias x y then x else aliasWalk a n y

theorem copy_ident (ok : Bool) : copyIdent ok = ok := by cases ok <;> rfl
theorem copy_mux (y n : Nat) (ok : Bool) : copyMux y n ok = ((y == n) && ok) := by
  apply Bool.eq_iff_iff.mpr
  simp [copyMux]

theorem stop_alias (x y : Nat) : stopAlias x y = true ↔ y = x := by
  simp [stopAlias]

#print axioms copy_ident
#print axioms copy_mux
#print axioms stop_alias
end Optimizer.Projected
"""
