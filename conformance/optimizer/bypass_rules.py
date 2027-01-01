"""Parameter-only SIR block elimination and its terminator substitution."""

import re

from dce_rules import BRANCH, CALL, EDGE
from typed_rules import blocks, closure_type, find, match

LOOP = "inline_param_only_jump_blocks"
CANDIDATE = "param_only_replacement"
TYPES = "branch_type_preserved"
SUBST = "substitute_terminator"
B = "celox_sir::BlockId"
R = "celox_sir::RegisterId"
T = "celox_sir::SIRTerminator"
V = f"std::vec::Vec<{R}>"
CMP = {"ne": "!=", "eq": "=="}


def from_source(function, one, path):
    loop = function(path, LOOP)
    entry = one(r"\.filter\(\|&block_id\|block_id(==|!=)eu\.entry_block_id\)"
                r"\.filter\(\|block_id\|param_only_replacement\(eu,\*block_id,&use_blocks\)\.is_some\(\)\)", loop)
    count = one(r"jump_preds\.get\(block_id\)\.is_some_and\(\|preds\|\{!preds\.is_empty\(\)"
                r"&&pred_counts\.get\(block_id\)(==|!=)Some\(&preds\.len\(\)\)"
                r"&&branch_type_preserved\(eu,\*block_id,preds\)\}\)", loop)
    keep = one(r"ifadjacent_to_selected_predecessor\|\|adjacent_to_selected_successor\{false\}"
               r"else\{selected\.insert\(\*block_id\);(true|false)\}", loop)
    one(r"letmap=params\.iter\(\)\.copied\(\)\.zip\(pred_args\)\.collect::<HashMap<_,_>>\(\);"
        r"eu\.blocks\.get_mut\(&pred_id\)\.unwrap\(\)\.terminator=substitute_terminator\(&replacement,&map\);"
        r"\}eu\.blocks\.remove\(&block_id\);\}\}\}$", loop)
    other, target = one(
        r"letblock=eu\.blocks\.get\(&block_id\)\?;if!block\.instructions\.is_empty\(\)\|\|block\.params\.is_empty\(\)"
        r"\{returnNone;\}ifblock\.params\.iter\(\)\.any\(\|param\|\{use_blocks\.get\(param\)"
        r"\.is_some_and\(\|uses\|uses\.iter\(\)\.any\(\|use_block\|\*use_block(==|!=)block_id\)\)\}\)"
        r"\{returnNone;\}match&block\.terminator\{SIRTerminator::Jump\(target,_\)if\*target(==|!=)block_id=>None,"
        r"SIRTerminator::Jump\(_,_\)\|SIRTerminator::Branch\{\.\.\}\|SIRTerminator::Switch\{\.\.\}=>"
        r"\{Some\(block\.terminator\.clone\(\)\)\}SIRTerminator::Return\|SIRTerminator::Error\(_\)=>None,\}\}$",
        function(path, CANDIDATE))
    ty = one(r"letSIRTerminator::Branch\{cond,\.\.\}=&block\.terminatorelse\{returntrue;\};"
             r"letSome\(index\)=block\.params\.iter\(\)\.position\(\|param\|param==cond\)else\{returntrue;\};"
             r"preds\.iter\(\)\.all\(\|pred\|\{letSIRTerminator::Jump\(_,args\)=&eu\.blocks\[pred\]\.terminator"
             r"else\{returnfalse;\};eu\.register_map\.get\(&args\[index\]\)(==|!=)eu\.register_map\.get\(cond\)\}\)\}$",
             function(path, TYPES))
    code = function(path, SUBST)
    pair = lambda arm: f"{arm}_block:({arm}_block.0,{arm}_block.1.iter().copied().map(replace).collect(),),"
    one(re.escape("letreplace=|reg:RegisterId|map.get(&reg).copied().unwrap_or(reg);matchterm{"
                  "SIRTerminator::Jump(target,args)=>{SIRTerminator::Jump(*target,args.iter().copied().map(replace).collect())}"
                  "SIRTerminator::Branch{cond,true_block,false_block,}=>SIRTerminator::Branch{cond:replace(*cond),"
                  + pair("true") + pair("false") + "},SIRTerminator::Switch{selector,cases,default,}=>"
                  "SIRTerminator::Switch{selector:replace(*selector),cases:cases.clone(),default:*default,},"
                  "SIRTerminator::Return=>SIRTerminator::Return,SIRTerminator::Error(code)=>SIRTerminator::Error(*code),}}")
        + "$", code)
    return entry, count, keep, other, target, ty


def candidates(text):
    g = blocks(text, LOOP + "::{closure#0}")
    entry = match(g["bb0"], f"$i = copy (*_2); $p = &$i; $e = no_retag copy ((*_1).0: &{B}); "
                  f"_0 = <{B} as PartialEq>::%op(move $p, copy $e)" + CALL)
    g = blocks(text, LOOP + "::{closure#2}::{closure#0}")
    empty = match(g["bb0"], f"$flag = Vec::<{B}>::is_empty(copy _2)" + CALL)
    guard = match(g[empty["next"]], BRANCH, flag=empty["flag"])
    cmp = match(find(g, "PartialEq>"), "$p = &$n; $s = Option::<&usize>::Some(copy $p); $q = &$s; "
                "$flag = <Option<&usize> as PartialEq>::%op(move $a, move $q)" + CALL)
    branch = match(g[cmp["next"]], BRANCH, flag=cmp["flag"], no=guard["yes"])
    end = match(g[guard["yes"]], "_0 = const false; goto -> @end;")
    link = match(g[branch["yes"]].split("; ")[-1], f"$v = <Vec<{B}> as Deref>::deref(copy _2)" + CALL)
    match(g[link["next"]], "_0 = branch_type_preserved(copy $eu, move $id, copy $v)" + CALL,
          next=end["end"], v=link["v"])
    g = blocks(text, LOOP + "::{closure#3}")
    accept = match(find(g, ">::insert(").split("; ")[-1],
                   f"$x = std::collections::HashSet::<{B}, BuildHasherDefault<FxHasher>>::insert(copy $p, move $i)" + CALL)
    keep = match(g[accept["next"]], "_0 = const %value; goto -> @end;")
    g = blocks(text, CANDIDATE + "::{closure#0}" * 3)
    other = match(g["bb0"], f"$id = no_retag copy ((*_1).0: &{B}); "
                  f"_0 = <{B} as PartialEq>::%op(copy _2, copy $id)" + CALL)
    g = blocks(text, CANDIDATE)
    target = match(find(g, "PartialEq>"), f"$t = &(((*$k) as Jump).0: {B}); $p = &$t; $a = no_retag copy (*$p); "
                   f"$q = &_2; $flag = <{B} as PartialEq>::%op(copy $a, move $q)" + CALL)
    arm = match(g[target["next"]], BRANCH, flag=target["flag"])
    reject = match(g[arm["yes"]], f"_0 = Option::<{T}>::None; goto -> @end;")
    copy = match(g[arm["no"]], f"$v = &((*$b).3: {T}); $c = <{T} as Clone>::clone(move $v)" + CALL)
    match(g[copy["next"]], f"_0 = Option::<{T}>::Some(move $c); goto -> @end;", c=copy["c"], end=reject["end"])
    g = blocks(text, TYPES + "::{closure#1}")
    ty = match(find(g, "PartialEq>"), "$ref = &$cond; _0 = <Option<&celox_sir::RegisterType> as PartialEq>"
               "::%op(move $arg, move $ref)" + CALL)
    return (CMP[entry["op"]], CMP[cmp["op"]], keep["value"], CMP[other["op"]], CMP[target["op"]], CMP[ty["op"]])


def substitution(text):
    name = SUBST + "::{closure#0}"
    c = closure_type(text, name)
    g = blocks(text, name)
    get = match(g["bb0"].split("; ")[-1],
                f"$v = std::collections::HashMap::<{R}, {R}, BuildHasherDefault<FxHasher>>::get::<{R}>(copy $a, copy $p)" + CALL)
    copy = match(g[get["next"]], f"$s = Option::<&{R}>::copied(move $v)" + CALL, v=get["v"])
    match(g[copy["next"]], f"_0 = Option::<{R}>::unwrap_or(move $s, copy _2)" + CALL, s=copy["s"])
    g = {k: v.replace(c, "C") for k, v in blocks(text, SUBST).items()}
    arms = match(g["bb0"], "$f = C { map: copy _2 }; $d = discriminant((*_1)); "
                 "switchInt(move $d) -> [0: @jump, 1: @branch, 2: @switch, 3: @ret, 4: @error, otherwise: @bad];")
    convert = f"$p = &$f; $a = copy (*$r); $args = (move $a,); $out = <C as Fn<({R},)>>::call(move $p, move $args)" + CALL
    switch = match(g[arms["switch"]], f"$r = &(((*_1) as Switch).0: {R}); "
                   "$c = &(((*_1) as Switch).1: std::vec::Vec<celox_sir::SIRSwitchCase>); "
                   f"$d = &(((*_1) as Switch).2: {B}); " + convert, f=arms["f"])
    clone = match(g[switch["next"]], "$v = <Vec<celox_sir::SIRSwitchCase> as Clone>::clone(copy $c)" + CALL, c=switch["c"])
    done = match(g[clone["next"]], "$k = copy (*$d); _0 = Switch { selector: move $s, cases: move $v, default: move $k }; "
                 "goto -> @done;", s=switch["out"], v=clone["v"], d=switch["d"])
    start = match(g[arms["branch"]], f"$r = &(((*_1) as Branch).0: {R}); $y = &(((*_1) as Branch).1: ({B}, {V})); "
                  f"$n = &(((*_1) as Branch).2: ({B}, {V})); " + convert, f=arms["f"])

    def collect(ref, edge=CALL):
        it = match(g[ref["next"]], f"$v = core::slice::<impl [{R}]>::iter(copy $s)" + edge, s=ref["s"])
        copy = match(g[it["next"]], f"$v = <std::slice::Iter<'_, {R}> as Iterator>::copied::<'_, {R}>(move $x)"
                     + edge, x=it["v"])
        apply = match(g[copy["next"]], f"$v = <Copied<std::slice::Iter<'_, {R}>> as Iterator>::map::<{R}, C>"
                      "(move $x, copy $f)" + edge, x=copy["v"], f=arms["f"])
        return match(g[apply["next"]], f"$v = <Map<Copied<std::slice::Iter<'_, {R}>>, C> as Iterator>::collect::<Vec<{R}>>"
                     "(move $x)" + edge, x=apply["v"])

    deref = f"$s = <Vec<{R}> as Deref>::deref(move $ptr)"
    pair = f"$id = copy ((*$q).0: {B}); $ptr = &((*$q).1: {V}); " + deref
    left = match(g[start["next"]], pair + CALL, q=start["y"])
    yes = collect(left)
    right = match(g[yes["next"]], "$a = (move $i, move $args); " + pair + EDGE, q=start["n"], i=left["id"], args=yes["v"])
    no = collect(right, EDGE)
    match(g[no["next"]], "$b = (move $i, move $args); _0 = Branch { cond: move $out, true_block: move $a, "
          "false_block: move $b }; goto -> @done;", i=right["id"], args=no["v"], out=start["out"],
          a=right["a"], done=done["done"])
    jump = match(g[arms["jump"]], f"$t = &(((*_1) as Jump).0: {B}); $p = &(((*_1) as Jump).1: {V}); "
                 f"$i = copy (*$t); $s = <Vec<{R}> as Deref>::deref(copy $p)" + CALL)
    args = collect(jump)
    match(g[args["next"]], "_0 = Jump(move $id, move $args); goto -> @done;", id=jump["i"], args=args["v"],
          done=done["done"])


def from_mir(text):
    substitution(text)
    return candidates(text)


def emit(rules):
    entry, count, keep, other, target, ty = rules
    return f"""
namespace Optimizer.Projected

def bypassEntry (pc start : Nat) := pc {entry} start
def bypassIncoming (jumps preds : Nat) := jumps != 0 && preds {count} jumps
def bypassTake (neighbor : Bool) := if neighbor then false else {keep}
def bypassOutside (pc user : Nat) := user {other} pc
def bypassCycle (pc dest : Nat) := dest {target} pc
def bypassType (x y : Nat) := x {ty} y

theorem bypass_entry (pc start) : bypassEntry pc start = (pc != start) := by rfl
theorem bypass_incoming (j n) : bypassIncoming j n = (j != 0 && n == j) := by rfl
theorem bypass_take (b) : bypassTake b = !b := by cases b <;> rfl
theorem bypass_outside (i j) : bypassOutside i j = (j != i) := by rfl
theorem bypass_cycle (i j) : bypassCycle i j = (j == i) := by rfl
theorem bypass_type (x y) : bypassType x y = (x == y) := by rfl

#print axioms bypass_entry
#print axioms bypass_incoming
#print axioms bypass_take
#print axioms bypass_outside
#print axioms bypass_cycle
#print axioms bypass_type
end Optimizer.Projected
"""
