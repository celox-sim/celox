"""Project AArch64's compare/select use test and value operands."""

import re

from typed_rules import blocks, check_inputs, find, match

NAME = "fuse_compare_selects"
EDGE = " -> [return: @next, unwind: @cleanup];"
GET = "std::collections::BTreeMap::<mir::VReg, usize>::get::<mir::VReg>(move $map, copy $key)" + EDGE
SELECT = ("dst", "cond", "true_val", "false_val")


def from_source(function, one, arm):
    one(
        r"^fnuse_counts\(function:&MFunction\)->BTreeMap<VReg,usize>\{letmutuses=BTreeMap::new\(\);"
        r"forblockin&function\.blocks\{forphiin&block\.phis\{for&\(_,source\)in&phi\.sources\{"
        r"\*uses\.entry\(source\)\.or_default\(\)\+=1;\}\}forinstructionin&block\.insts\{"
        r"foroperandin instruction\.uses\(\)\{\*uses\.entry\(operand\)\.or_default\(\)\+=1;\}\}\}uses\}$",
        function(arm, "use_counts"),
    )
    one(
        r"^fnrewrite_block\(block:&mutcrate::mir::MBlock,remove:&BTreeSet<usize>,"
        r"mutreplacements:BTreeMap<usize,MInst>,\)\{letmutrewritten=Vec::with_capacity\(block\.insts\.len\(\)\);"
        r"for\(index,instruction\)instd::mem::take\(&mutblock\.insts\)\.into_iter\(\)\.enumerate\(\)\{"
        r"ifremove\.contains\(&index\)\{continue;\}rewritten\.push\(replacements\.remove\(&index\)"
        r"\.unwrap_or\(instruction\)\);\}block\.insts=rewritten;\}$",
        function(arm, "rewrite_block"),
    )
    fields = r"true_val(?::(true_val|false_val))?,false_val(?::(true_val|false_val))?,"
    limit, *values = one(
        r"^fnfuse_compare_selects\(function:&mutMFunction\)\{letuses=use_counts\(function\);"
        r"forblockin&mutfunction\.blocks\{letdefinitions=block\.insts\.iter\(\)\.enumerate\(\)"
        r"\.filter_map\(\|\(index,instruction\)\|instruction\.def\(\)\.map\(\|value\|\(value,index\)\)\)"
        r"\.collect::<BTreeMap<_,_>>\(\);letmutremove=BTreeSet::new\(\);letmutreplacements=BTreeMap::new\(\);"
        r"for\(index,instruction\)inblock\.insts\.iter\(\)\.enumerate\(\)\{"
        r"letMInst::Select\{dst,cond,true_val,false_val,\}=\*instructionelse\{continue;\};"
        r"ifuses\.get\(&cond\)\.copied\(\)!=Some\((\d+)\)\{continue;\}"
        r"letSome\(&comparison_index\)=definitions\.get\(&cond\)else\{continue;\};"
        r"letfused=matchblock\.insts\[comparison_index\]\{"
        r"MInst::Cmp\{lhs,rhs,kind,\.\.\}=>Some\(MInst::CmpSelect\{dst,lhs,rhs,kind,"
        + fields
        + r"\}\),MInst::CmpImm\{lhs,imm,kind,\.\.\}=>Some\(MInst::CmpImmSelect\{dst,lhs,imm,kind,"
        + fields
        + r"\}\),_=>None,\};ifletSome\(fused\)=fused\{remove\.insert\(comparison_index\);"
        r"replacements\.insert\(index,fused\);\}\}rewrite_block\(block,&remove,replacements\);\}\}$",
        function(arm, NAME),
    )
    return limit, tuple(v or key for v, key in zip(values, SELECT[2:] * 2, strict=True))


def comparison(graph, edge, select, imm, default):
    op, arg, ty = ("CmpImm", "imm", "i32") if imm else ("Cmp", "rhs", "mir::VReg")
    case = match(
        graph[edge],
        f"$lhs = copy (((*$inst) as {op}).1: mir::VReg); "
        f"$arg = copy (((*$inst) as {op}).2: {ty}); "
        f"$kind = copy (((*$inst) as {op}).3: mir::CmpKind); "
        f"$tmp = mir::MInst::{op}Select {{ dst: copy $dst, lhs: copy $lhs, {arg}: copy $arg, "
        "kind: copy $kind, true_val: copy $yes, false_val: copy $no }; "
        "$fused = Option::<mir::MInst>::Some(move $tmp); goto -> @join;",
        inst=select["inst"], dst=select["dst"], **default,
    )
    names = {select[k]: k for k in SELECT[2:]}
    return names[case["yes"]], names[case["no"]]


def from_mir(text):
    g = blocks(text, NAME)
    entry = match(
        g["bb0"],
        "$a = const false; $b = const false; $arg = &(*_1); "
        "$uses = use_counts(move $arg) -> [return: @next, unwind continue];",
    )
    loop = match(
        find(g, ".1: &mir::MInst);"),
        "$index = copy ((($pair as Some).0: (usize, &mir::MInst)).0: usize); "
        "$instruction = copy ((($pair as Some).0: (usize, &mir::MInst)).1: &mir::MInst); "
        "$tag = discriminant((*$instruction)); switchInt(move $tag) -> [%select: @arm, otherwise: @skip];",
    )
    select = match(
        g[loop["arm"]],
        "".join(f"${key} = copy (((*$instruction) as Select).{i}: mir::VReg); " for i, key in enumerate(SELECT))
        + "$map = &$uses; $key = &$cond; $ptr = " + GET,
        instruction=loop["instruction"], uses=entry["uses"],
    )
    copy = match(g[select["next"]], "$n = Option::<&usize>::copied(move $ptr)" + EDGE, ptr=select["ptr"])
    test = match(
        g[copy["next"]],
        "$left = &$n; $right = const mir_opt::fuse_compare_selects::promoted[0]; "
        "$test = <Option<usize> as PartialEq>::ne(move $left, move $right)" + EDGE,
        n=copy["n"],
    )
    limit = match(
        blocks(text, NAME + "::promoted[0]", const=True)["bb0"],
        "$v = Option::<usize>::Some(const %limit); _0 = &$v; return;",
    )["limit"]
    if not re.fullmatch(r"\d+_usize", limit):
        raise ValueError(f"invalid comparison use count {limit}")
    test = match(
        g[test["next"]], "switchInt(move $test) -> [0: @next, otherwise: @skip];",
        test=test["test"], skip=loop["skip"],
    )
    lookup = match(
        g[test["next"]], "$map = &$definitions; $key = &$cond; $ptr = " + GET, cond=select["cond"],
    )
    found = match(
        g[lookup["next"]],
        "$tag = discriminant($ptr); switchInt(move $tag) -> [1: @present, 0: @skip, otherwise: @bad];",
        ptr=lookup["ptr"], skip=loop["skip"],
    )
    at = match(
        g[found["present"]],
        "$src = no_retag copy (($ptr as Some).0: &usize); $index = copy (*$src); "
        "$xs = &((*$block).2: std::vec::Vec<mir::MInst>); "
        "$inst = <Vec<mir::MInst> as Index<usize>>::index(move $xs, copy $index)" + EDGE,
        ptr=lookup["ptr"],
    )
    switch = match(
        g[at["next"]],
        "$tag = discriminant((*$inst)); switchInt(move $tag) -> [%a: @cmp, %b: @imm, otherwise: @other];",
        inst=at["inst"],
    )
    default = match(g[switch["other"]], "$fused = Option::<mir::MInst>::None; goto -> @join;")
    select["inst"] = at["inst"]
    values = comparison(g, switch["cmp"], select, False, default) + comparison(g, switch["imm"], select, True, default)
    join = match(
        g[default["join"]],
        "$tag = discriminant($fused); switchInt(move $tag) -> [1: @edit, 0: @skip, otherwise: @bad];",
        fused=default["fused"], skip=loop["skip"], bad=found["bad"],
    )
    remove = match(
        g[join["edit"]],
        "$flag = const true; $new = move (($fused as Some).0: mir::MInst); $set = &mut $remove; "
        "$ok = std::collections::BTreeSet::<usize>::insert(move $set, copy $producer)" + EDGE,
        fused=default["fused"], producer=at["index"],
    )
    replace = match(
        g[remove["next"]],
        "$map = &mut $replacements; $flag = const false; $arg = move $new; "
        "$old = std::collections::BTreeMap::<usize, mir::MInst>::insert(move $map, copy $index, move $arg)" + EDGE,
        flag=remove["flag"], new=remove["new"], index=loop["index"],
    )
    match(
        find(g, " = rewrite_block("),
        "$set = &$remove; $flag = const false; $map = move $replacements; "
        "$unit = rewrite_block(copy $block, copy $set, move $map)" + EDGE,
        remove=remove["remove"], replacements=replace["replacements"], block=at["block"],
    )
    check_inputs(
        text, NAME, uses=entry["uses"], block=at["block"], definitions=lookup["definitions"],
        index=loop["index"], instruction=loop["instruction"], comparison_index=at["index"],
        remove=remove["remove"], replacements=replace["replacements"], **{k: select[k] for k in SELECT},
    )
    return limit.removesuffix("_usize"), values


def emit(data):
    limit, values = data
    a, b, c, d = ({"true_val": "y", "false_val": "n"}[v] for v in values)
    return f"""
namespace Optimizer.Projected

def fuseUses (uses : Nat) : Bool := decide (uses = {limit})

def fuseValues (imm : Bool) (y n : Mir.Reg) : Mir.Reg × Mir.Reg :=
  if imm then ({c}, {d}) else ({a}, {b})

theorem fuse_uses (uses : Nat) : fuseUses uses = decide (uses = 1) := by rfl

theorem fuse_values (imm : Bool) (y n : Mir.Reg) :
    fuseValues imm y n = (y, n) := by cases imm <;> rfl

#print axioms fuse_uses
#print axioms fuse_values
end Optimizer.Projected
"""
