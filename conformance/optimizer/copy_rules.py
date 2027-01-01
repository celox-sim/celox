"""Project exact-copy guards and the path update in the x86 copy table."""

import re

from dce_rules import BRANCH, CALL, EDGE
from typed_rules import blocks, check_inputs, closure_type, find, match

X86 = "mir_opt::copy_propagate"
ARM = "mir_opt::propagate_exact_copies"
SQUASH = "collapse_copy_chains"


def from_source(function, one, arm, x86):
    def guard(s, marker, pattern, text):
        left, right = s.split(marker)
        return one(re.escape(left) + pattern + re.escape(right), text)

    zeros = guard(
        "known_bits::known_zeros(function).into_iter().enumerate().filter_map(|(index,zero)|{"
        "(zero&!u64::from(u32::MAX)@!u64::from(u32::MAX)).then_some(VReg(indexasu32))}).collect()}",
        "@", "(==|!=)", function(arm, "known_u32_values"),
    )
    one(
        re.escape(
            "letknown_u32=known_u32_values(function);letmutaliases=BTreeMap::new();"
            "forblockin&function.blocks{forinstructionin&block.insts{match*instruction{"
            "MInst::Mov{dst,src}=>{aliases.insert(dst,src);}"
            "MInst::Mov32{dst,src}ifknown_u32.contains(&src)=>{aliases.insert(dst,src);}_=>{}}}}"
            "ifaliases.is_empty(){return;}letresolve=|mutvalue:VReg|{letmutvisited=BTreeSet::new();"
            "whilevisited.insert(value){letSome(&next)=aliases.get(&value)else{break;};value=next;}value};"
            "forblockin&mutfunction.blocks{forphiin&mutblock.phis{for(_,source)in&mutphi.sources{"
            "*source=resolve(*source);}}forinstructionin&mutblock.insts{letoperands=instruction.uses();"
            "foroperandinoperands{instruction.rewrite_use(operand,resolve(operand));}}"
            "block.insts.retain(|instruction|{instruction.has_side_effects()||"
            "instruction.def().is_some_and(|dst|!aliases.contains_key(&dst))});}}"
        ) + "$",
        function(arm, "propagate_exact_copies"),
    )
    bound = guard(
        "forblockin&func.blocks{forinstin&block.insts{letcopy=matchinst{"
        "MInst::Mov{dst,src}=>Some((*dst,*src)),MInst::Mov32{dst,src}ifunsigned_upper_bound("
        "*src,definitions.get_or_insert_with(index),&mutupper_bounds,)"
        ".is_some_and(|bound|bound@u32::MAXasu64)=>{Some((*dst,*src))}_=>None,};"
        "ifletSome((dst,src))=copy&&dst!=src{ifaliases.is_empty(){aliases.resize(count,None);}"
        "aliases[dst.0asusize]=Some(src);}}}ifaliases.is_empty(){return;}collapse_copy_chains(&mutaliases);"
        "letlookup=|v:VReg|aliases[v.0asusize];forblockin&mutfunc.blocks{block.insts.retain_mut(|inst|{"
        "ifletMInst::Mov{dst,src}|MInst::Mov32{dst,src}=inst&&(lookup(*dst).is_some()||dst==src)"
        "{returnfalse;}rewrite_uses_with(inst,lookup);true});forphiin&mutblock.phis{for(_,src)in&mutphi.sources{"
        "ifletSome(a)=lookup(*src){*src=a;}}}}}",
        "@", "(<=|>=)", function(x86, "copy_propagate"),
    )
    edge = guard(
        "fncollapse_copy_chains(aliases:&mut[Option<VReg>]){letmutpath=Vec::new();foriin0..aliases.len(){"
        "letSome(src)=aliases[i]else{continue};ifaliases[src.0asusize].is_none(){continue;}"
        "letmutroot=VReg(iasu32);whileletSome(next)=aliases[root.0asusize].take(){path.push(root);root=next;}"
        "forreginpath.drain(..){ifreg@root{aliases[reg.0asusize]=Some(root);}}}}",
        "@", "(!=|==)", function(x86, SQUASH),
    )
    return zeros, bound, edge


def arm_guard(text):
    g = blocks(text, "known_u32_values::{closure#0}")
    conv = "<u64 as From<u32>>::from(const core::num::<impl u32>::MAX)"
    left = match(g["bb0"], "$i = copy (_2.0: usize); $v = copy (_2.1: u64); $x = " + conv + CALL)
    right = match(
        g[left["next"]], "$mask = Not(move $x); $hi = BitAnd(copy $v, move $mask); $y = " + conv + CALL,
        x=left["x"], v=left["v"],
    )
    result = match(
        g[right["next"]], "$mask = Not(move $y); $ok = %op(move $hi, move $mask); "
        "$id = copy $i as u32 (IntToInt); $reg = mir::VReg(move $id); "
        "_0 = core::bool::<impl bool>::then_some::<mir::VReg>(move $ok, move $reg)" + CALL,
        y=right["y"], hi=right["hi"], i=left["i"],
    )
    match(g[result["next"]], "return;")
    g = blocks(text, ARM)
    load = match(g["bb0"], "$p = &(*_1); $set = known_u32_values(move $p)" + CALL)
    test = match(
        find(g, "::contains::<mir::VReg>"),
        "$d = &(((*$op) as Mov32).0: mir::VReg); $x = &(((*$op) as Mov32).1: mir::VReg); $s = &$set; "
        "$flag = std::collections::BTreeSet::<mir::VReg>::contains::<mir::VReg>(move $s, copy $x)" + EDGE,
        set=load["set"],
    )
    branch = match(g[test["next"]], BRANCH, flag=test["flag"])
    for tag in ("Mov32", "Mov"):
        add = match(
            g[branch["yes"]] if tag == "Mov32" else find(g, "as Mov).0:"),
            f"$d = copy (((*$op) as {tag}).0: mir::VReg); $x = copy (((*$op) as {tag}).1: mir::VReg); "
            "$p = &mut $table; $old = std::collections::BTreeMap::<mir::VReg, mir::VReg>::insert("
            "move $p, copy $d, copy $x)" + EDGE,
            op=test["op"],
        )
        check_inputs(text, ARM, aliases=add["table"])
    return {"Eq": "==", "Ne": "!="}[result["op"]]


def x86_guard(text):
    g = blocks(text, X86)
    f = X86 + "::{closure#1}"
    uses = match(
        find(g, ">::get_or_insert_with::<"),
        "$dst = &(((*$i) as Mov32).0: native::mir::VReg); $dr = &$dst; "
        "$src = &(((*$i) as Mov32).1: native::mir::VReg); $sr = &$src; $arg = no_retag copy (*$sr); "
        "$reg = copy (*$arg); $p = &mut $defs; "
        "$table = Option::<Vec<Option<&native::mir::MInst>>>::get_or_insert_with::<%fn>"
        "(move $p, copy $index)" + EDGE, fn=closure_type(text, X86 + "::{closure#0}"),
    )
    bound = match(
        g[uses["next"]], "$input = &(*$table); $m = &mut $memo; "
        "$res = unsigned_upper_bound::<Vec<Option<&native::mir::MInst>>>("
        "move $reg, move $input, copy $m)" + EDGE, reg=uses["reg"], table=uses["table"],
    )
    check_inputs(text, X86, definitions=uses["defs"], upper_bounds=bound["memo"])
    apply = match(
        g[bound["next"]], "$flag = Option::<u64>::is_some_and::<%fn>(move $res, const ZeroSized: %fn)" + EDGE,
        res=bound["res"], fn=closure_type(text, f),
    )
    test = match(g[apply["next"]], BRANCH, flag=apply["flag"])
    match(g[test["yes"]], "$d = copy (*$dst); $x = copy (*$src); $p = (move $d, move $x); "
          "$pair = Option::<(native::mir::VReg, native::mir::VReg)>::Some(move $p); goto -> @end;",
          dst=uses["dst"], src=uses["src"])
    call = match(
        find(g, " as DerefMut>::deref_mut("),
        "$p = &mut $a; $s = <Vec<Option<native::mir::VReg>> as DerefMut>::deref_mut(copy $p)" + EDGE,
    )
    check_inputs(text, X86, aliases=call["a"])
    match(g[call["next"]], "$out = collapse_copy_chains(copy $s)" + EDGE, s=call["s"])
    check = match(
        blocks(text, f)["bb0"], "$max = const core::num::<impl u32>::MAX as u64 (IntToInt); "
        "_0 = %cmp(copy _2, move $max); return;",
    )
    return {"Le": "<=", "Ge": ">="}[check["cmp"]]


def compress_guard(text):
    g = blocks(text, SQUASH)
    reg = "native::mir::VReg"
    take = match(
        find(g, "::take("), "$p = &mut (*_1)[$i]; $item = Option::<" + reg + ">::take(move $p)" + EDGE,
    )
    step = match(
        g[take["next"]], "$tag = discriminant($item); switchInt(move $tag) -> [1: @yes, 0: @no, otherwise: @bad];",
        item=take["item"],
    )
    push = match(
        g[step["yes"]], f"$v = copy (($item as Some).0: {reg}); $p = &mut $path; $r = copy $root; "
        f"$ok = Vec::<{reg}>::push(move $p, move $r)" + EDGE, item=take["item"],
    )
    match(g[push["next"]], "$root = copy $v; goto -> @loop;", root=push["root"], v=push["v"])
    match(g[step["no"]], f"$p = &mut $path; $iter = Vec::<{reg}>::drain::<RangeFull>(move $p, const RangeFull)" +
          EDGE, path=push["path"])
    choice = match(
        find(g, " as PartialEq>::"), f"$key = copy (($item as Some).0: {reg}); $x = &$key; $y = &$root; "
        f"$flag = <{reg} as PartialEq>::%cmp(move $x, move $y)" + EDGE, root=push["root"],
    )
    test = match(g[choice["next"]], BRANCH, flag=choice["flag"])
    value = match(
        g[test["yes"]],
        f'$r = copy $root; $v = Option::<{reg}>::Some(move $r); $id = copy ($key.0: u32); '
        '$i = move $id as usize (IntToInt); $ptr = &raw const (fake) (*_1); $n = PtrMetadata(move $ptr); '
        '$ok = Lt(copy $i, copy $n); assert(move $ok, "index out of bounds: the length is {} but the index is {}", '
        'move $n, copy $i) -> [success: @next, unwind: @cleanup];',
        root=push["root"], key=choice["key"],
    )
    match(g[value["next"]], "(*_1)[$i] = move $v; goto -> @repeat;", i=value["i"], v=value["v"], repeat=test["no"])
    return {"ne": "!=", "eq": "=="}[choice["cmp"]]


def from_mir(mir):
    x86 = mir["celox-backend-x86"]
    return arm_guard(mir["celox-backend-arm64"]), x86_guard(x86), compress_guard(x86)


def emit(data):
    ops = {"==": "=", "!=": "≠", "<=": "≤", ">=": "≥"}
    zeros, bound, update = (ops[k] for k in data)
    return f"""
namespace Optimizer.Projected
open Mir

def copy32 : Target → BitVec 64 → Bool
  | .arm64, z => decide (z &&& 0xffffffff00000000 {zeros} 0xffffffff00000000)
  | .x86, u => decide (u {bound} 0xffffffff)

def compressKey (key root : BitVec 32) := decide (key {update} root)

theorem copy_zero (z : BitVec 64) :
    copy32 .arm64 z = decide (z &&& 0xffffffff00000000 = 0xffffffff00000000) := by rfl

theorem copy_bound (u : BitVec 64) :
    copy32 .x86 u = decide (u ≤ 0xffffffff) := by rfl

theorem compress_key (k v : BitVec 32) :
    compressKey k v = decide (k ≠ v) := by rfl

#print axioms copy_zero
#print axioms copy_bound
#print axioms compress_key
end Optimizer.Projected
"""
