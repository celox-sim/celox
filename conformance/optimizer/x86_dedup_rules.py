"""Project x86 per-block LoadImm sharing and global use redirection."""

import re

from dce_rules import CALL, EDGE
from operand_rules import enum
from typed_rules import PathReader, blocks, closure_type, match
from x86_constant_rules import REG, vector

FN = "constants::constant_dedup"
INST = "native::mir::MInst"
PHI = "native::mir::PhiNode"
PAIR = f"(native::mir::BlockId, {REG})"
TABLE = "std::collections::HashMap::<{}, " + REG + ", BuildHasherDefault<FxHasher>>"
ALIASES = TABLE.format(REG)
SEEDS = TABLE.format("u64")
GET = f"{ALIASES}::get::<{REG}>"


def from_source(function, one, path):
    insts = [name for name, _ in enum((path.parent.parent / "mir.rs").read_text(), "MInst")]
    template = (
        "pub(super)fnconstant_dedup(func:&mutMFunction){"
        "letmutaliases:HashMap<VReg,VReg>=HashMap::default();"
        "letmutconst_map:HashMap<u64,VReg>=HashMap::default();"
        "forblockin&func.blocks{const_map.clear();forinstin&block.insts{"
        "ifletMInst::LoadImm{dst,value}=inst{ifletSome(&canonical)=const_map.get(value){"
        "aliases.insert(*dst,VALUE);}else{const_map.insert(*value,*dst);}}}}"
        "ifaliases.is_empty(){return;}"
        "forblockin&mutfunc.blocks{forinstin&mutblock.insts{letcurrent_uses=inst.uses();"
        "foruincurrent_uses{ifletSome(&target)=aliases.get(&u){inst.rewrite_use(u,USE);}}}"
        "forphiin&mutblock.phis{for(_,src)in&mutphi.sources{ifletSome(&a)=aliases.get(src){*src=a;}}}}"
        "forblockin&mutfunc.blocks{block.insts.retain(|inst|{ifletMInst::LoadImm{dst,..}=inst{"
        "NEGaliases.contains_key(dst)}else{true}});}}"
    )
    pattern = re.escape(template).replace("VALUE", r"(canonical|\*dst)")
    pattern = pattern.replace("USE", "(target|u)").replace("NEG", "(!?)")
    value, use, neg = one("^" + pattern + "$", function(path, "constant_dedup"))
    return insts.index("LoadImm"), value == "canonical", use == "target", bool(neg)


def table(g):
    """Follow both back edges. Only the first-value table is cleared."""
    init = match(g["bb0"], "$links = <" + ALIASES.replace("::<", "<")
                 + " as std::default::Default>::default()" + CALL)
    seed = match(g[init["next"]], "$seeds = <" + SEEDS.replace("::<", "<")
                 + " as std::default::Default>::default()" + EDGE)
    outer, end, start, unpack = vector(g, seed["next"], {}, False, True, "")
    p = PathReader(g)
    p.label = start
    p.bound = dict(links=init["links"], seeds=seed["seeds"])
    p.call(unpack + " $_p = &mut $seeds; $_u = " + SEEDS + "::clear(move $_p)")
    inner, back, site, item = vector(g, p.label, {"block": p.bound["block"]}, False, False, "")
    if back != outer:
        raise ValueError("LoadImm scan skips blocks")
    p.label = site
    p.bound.update(inner=inner, end=end)
    p.block(item + " $_d = discriminant((*$inst)); switchInt(move $_d) -> [%tag: @_next, otherwise: @inner];")
    p.call(f"$dst = &(((*$inst) as LoadImm).0: {REG}); $value = &(((*$inst) as LoadImm).1: u64); "
           f"$_p = &$seeds; $found = {SEEDS}::get::<u64>(move $_p, copy $value)")
    p.option("found", "miss")
    p.call(f"$_src = no_retag copy (($found as Some).0: &{REG}); $first = copy (*$_src); "
           f"$_p = &mut $links; $d = copy (*$dst); $_u = {ALIASES}::insert(move $_p, move $d, copy $alias)")
    p.block("goto -> @inner;")
    p.at("miss").call("$_p = &mut $seeds; $_v = copy (*$value); $_d = copy (*$dst); $_u = "
                      + SEEDS + "::insert(move $_p, move $_v, move $_d)")
    p.block("goto -> @inner;")
    p.at("end").call("$_p = &$links; $flag = " + ALIASES + "::is_empty(move $_p)")
    p.branch("rewrite", "early")
    return p


def iterate(p, iterator, key, end, kind, cursor):
    p.block(f"${key}Cursor = move ${cursor}; goto -> @{key}Loop;")
    p.at(key + "Loop").call(f"$_it = &mut ${key}Cursor; ${key} = <{iterator}<{kind}> as Iterator>::next(copy $_it)")
    p.block(f"$_d = discriminant(${key}); switchInt(move $_d) -> [0: @{end}, 1: @_next, otherwise: @bad];")


def redirect(p):
    g = p.graph
    outer, end, start, unpack = vector(g, p.bound["rewrite"], {}, True, True, "")
    state = {}
    inner, phis, site, item = vector(g, start, state, True, False, unpack + " ")
    p.label = site
    p.bound.update(nextBlock=outer, retain=end, b=state["block"], nextInst=inner)
    p.call(item.replace("$inst ", "$mutable ") + f" $_p = &(*$mutable); $uses = {INST}::uses(move $_p)")
    p.call("$items = <Uses as IntoIterator>::into_iter(copy $uses)")
    iterate(p, "std::iter::Take", "item", "finish", f"std::array::IntoIter<{REG}, 5>", "items")
    p.call(f"$old = copy (($item as Some).0: {REG}); $_a = &$links; $_r = &$old; $target = "
           + GET + "(move $_a, copy $_r)")
    p.option("target", "itemLoop")
    p.call(f"$_ptr = no_retag copy (($target as Some).0: &{REG}); $new = copy (*$_ptr); "
           f"$_u = {INST}::rewrite_use(copy $mutable, copy $old, copy $replace)")
    p.block("goto -> @itemLoop;")
    p.at("finish").block("drop($itemCursor) -> [return: @nextInst, unwind: @_cleanup];")
    p.label = phis
    p.call(f"$_p = &mut ((*$b).1: std::vec::Vec<{PHI}>); "
           f"$phis = <&mut Vec<{PHI}> as IntoIterator>::into_iter(move $_p)")
    iterate(p, "std::slice::IterMut", "phi", "nextBlock", f"'_, {PHI}", "phis")
    p.call(f"$_node = move (($phi as Some).0: &mut {PHI}); $_p = &mut ((*$_node).1: std::vec::Vec<{PAIR}>); "
           f"$sources = <&mut Vec<{PAIR}> as IntoIterator>::into_iter(move $_p)")
    iterate(p, "std::slice::IterMut", "source", "phiLoop", f"'_, {PAIR}", "sources")
    p.call(f"$_pair = no_retag copy (($source as Some).0: &mut {PAIR}); $slot = &mut ((*$_pair).1: {REG}); "
           f"$_a = &$links; $_r = &(*$slot); $phiTarget = {GET}(move $_a, move $_r)")
    p.option("phiTarget", "sourceLoop")
    p.block(f"$_ptr = no_retag copy (($phiTarget as Some).0: &{REG}); $_src = copy (*$_ptr); "
            "(*$slot) = copy $_src; goto -> @sourceLoop;")


def erase(text, p):
    cname = FN + "::{closure#0}"
    closure = closure_type(text, cname)
    loop, end, start, unpack = vector(p.graph, p.bound["retain"], {}, True, True, "")
    p.label = start
    p.call(unpack.replace("$block ", "$last ") + f" $_body = &mut ((*$last).2: std::vec::Vec<{INST}>); "
           f"$_p = &$links; $_pred = %closure {{ aliases: move $_p }}; "
           f"$_u = Vec::<{INST}>::retain::<%closure>(move $_body, move $_pred)", closure=closure)
    p.block("goto -> @_loop;", _loop=loop)
    for label in [end, p.bound["early"]]:
        p.label = label
        p.call("_0 = const (); drop($seeds)").normal("drop($links)").block("return;")
    q = PathReader(blocks(text, cname))
    q.block("$_d = discriminant((*_2)); switchInt(move $_d) -> [%tag: @_next, otherwise: @keep];",
            tag=p.bound["tag"])
    ty = ALIASES.replace("::<", "<").replace("BuildHasherDefault<FxHasher>",
                                            "std::hash::BuildHasherDefault<fxhash::FxHasher>")
    q.normal(f"$_d = &(((*_2) as LoadImm).0: {REG}); $_a = no_retag copy ((*_1).0: &{ty}); "
             f"$has = {ALIASES}::contains_key::<{REG}>(copy $_a, copy $_d)")
    neg = "Not(" in q.graph[q.label]
    q.block(("_0 = Not(move $has);" if neg else "_0 = move $has;") + " goto -> @done;")
    q.at("keep").block("_0 = const true; goto -> @done;")
    q.at("done").block("return;")
    return neg


def from_mir(text):
    p = table(blocks(text, FN))
    redirect(p)
    neg = erase(text, p)
    b = p.bound
    if b["alias"] not in (b["first"], b["d"]) or b["replace"] not in (b["new"], b["old"]):
        raise ValueError("unexpected alias operand")
    return int(b["tag"]), b["alias"] == b["first"], b["replace"] == b["new"], neg


def emit(data):
    tag, canonical, target, absent = data
    return f"""
namespace Optimizer.Projected.Dedup
open MirDce

-- LoadImm discriminant {tag}
def pair (d _first : Reg) := (d,{"_first" if canonical else "d"})

def operand (lookup : Reg → Option Reg) (x : Reg) : Reg :=
  match lookup x with
  | none => x
  | some _target => {"_target" if target else "x"}

def keep (lookup : Reg → Option Reg) (d : Reg) := (lookup d).{"isNone" if absent else "isSome"}

theorem dedup_pair (d first : Reg) : pair d first = (d,first) := by rfl

theorem dedup_operand (lookup : Reg → Option Reg) (x : Reg) :
    operand lookup x = (lookup x).getD x := by
  unfold operand
  cases lookup x <;> rfl

theorem dedup_keep (lookup : Reg → Option Reg) (d : Reg) :
    keep lookup d = (lookup d).isNone := by rfl

#print axioms dedup_pair
#print axioms dedup_operand
#print axioms dedup_keep
end Optimizer.Projected.Dedup
"""
