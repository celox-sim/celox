"""Read use counts, predicate operands and destinations at MIR branch folds."""

from dataclasses import dataclass
import re

from typed_rules import blocks, check_inputs, find, match

NAME = "fold_branch_predicates"
EDGE = " -> [return: @next, unwind: @cleanup];"
BRANCH = "switchInt(move $test) -> [0: @no, otherwise: @yes];"
PREDICATES = (
    ("Cmp", "Compare", ("lhs", "rhs", "kind"), ("VReg", "VReg", "CmpKind")),
    ("CmpImm", "CompareImm", ("lhs", "imm", "kind"), ("VReg", "i32", "CmpKind")),
    ("Load", "MemoryNonZero", ("base", "offset", "size"), ("BaseReg", "i32", "OpSize")),
)


@dataclass(frozen=True)
class Decisions:
    arm_uses: str
    x86_uses: str
    zero_uses: str
    comparison: str
    targets: tuple


def from_source(function, one, arm, x86):
    a, x = function(arm, NAME), function(x86, NAME)
    for text, arg, increment in (
        (a, "function", "*use_counts.entry(source).or_default()+=1;"),
        (x, "func", "letcount=&mutuse_counts[source.0asusize];*count=count.saturating_add(1);"),
    ):
        one(
            r"forblockin&" + arg + r"\.blocks\{forphiin&block\.phis\{for&\(_,source\)in&phi\.sources\{"
            + re.escape(increment) + r"\}\}forinstructionin&block\.insts\{forsourceininstruction\.uses\(\)\{"
            + re.escape(increment) + r"\}\}\}" + ("letmutfolded=0" if arg == "function" else "letmutconsts:"),
            text,
        )
        for op, pred, fields, _ in PREDICATES:
            args = ",".join(fields)
            guard = ""
            if text == x:
                cls = "Memory" if op == "Load" else "Register"
                guard = f"matches!(class,BranchPredicateClass::{cls})&&"
                if op == "Cmp":
                    guard += "definition==adjacent&&"
            rhs = f"BranchPredicate::{pred}{{{args}}}"
            if text == x:
                rhs = "{Some(" + rhs + ")}"
            one(re.escape(f"MInst::{op}{{dst,{args},}}if{guard}dst==cond=>{rhs}"), text)
    one(r"block\.insts\.push\(MInst::BranchPred\{predicate,true_bb,false_bb,\}\);folded\+=1;\}folded\}$", a)
    one(re.escape("ifletSome(predicate)=predicate{block.insts.pop();block.insts.remove(definition);"
                  "block.insts.push(MInst::BranchPred{predicate,true_bb,false_bb,});block_folded=true;}"), x)
    arm_uses = one(
        r"ifuse_counts\.get\(&cond\)\.copied\(\)!=Some\((\d+)\)\{continue;\}"
        r"letpredicate=matchblock\.insts\[block\.insts\.len\(\)-2\]\.clone\(\)", a,
    )
    x86_uses = one(
        r"ifletMInst::Branch\{cond,true_bb,false_bb,\}=block\.insts\[block\.insts\.len\(\)-1\]\.clone\(\)"
        r"&&use_counts\[cond\.0asusize\]==(\d+)\{"
        r"letdefinition=ifmatches!\(class,BranchPredicateClass::Register\)\{"
        r"block\.insts\[\.\.=adjacent\]\.iter\(\)\.rposition\(\|inst\|"
        r"inst\.def\(\)==Some\(cond\)\)\}else\{Some\(adjacent\)\};"
        r"ifletSome\(definition\)=definition\{letpredicate=matchblock\.insts\[definition\]\.clone\(\)", x,
    )
    zero, cmp, *targets = one(
        r"ifletBranchPredicateClass::Memory=class&&letMInst::BranchPred\{"
        r"predicate:BranchPredicate::CompareImm\{lhs,imm:0,kind:kind@\(CmpKind::Eq\|CmpKind::Ne\),\},"
        r"true_bb,false_bb,\}=block\.insts\[block\.insts\.len\(\)-1\]\.clone\(\)"
        r"&&use_counts\[lhs\.0asusize\]==(\d+)&&letMInst::Load\{dst,base,offset,size,\}"
        r"=block\.insts\[adjacent\]\.clone\(\)&&dst==lhs\{let\(true_bb,false_bb\)=ifkind==CmpKind::(Eq|Ne)"
        r"\{\((\w+),(\w+)\)\}else\{\((\w+),(\w+)\)\};block\.insts\.pop\(\);block\.insts\.remove\(adjacent\);"
        r"block\.insts\.push\(MInst::BranchPred\{predicate:BranchPredicate::MemoryNonZero\{base,offset,size\},"
        r"true_bb,false_bb,\}\);folded\+=1;continue;\}", x,
    )
    return Decisions(arm_uses, x86_uses, zero, cmp, tuple(targets))


def promoted(text):
    return blocks(text, NAME + "::promoted[0]", const=True)["bb0"]


def normal(text, x86):
    g = blocks(text, NAME)
    ns = "native::mir" if x86 else "mir"
    ty = f"{ns}::MInst"
    operands = (f"$cond = copy (($inst as Branch).0: {ns}::VReg); "
                f"$yes = copy (($inst as Branch).1: {ns}::BlockId); "
                f"$no = copy (($inst as Branch).2: {ns}::BlockId); ")
    if x86:
        # Follow the initial compare/load fold. A subsequent pass over
        # the same block may match zero tests of bit operations.
        branch = match(
            find({k: c for k, c in g.items() if "Index<usize>" in c}, "as Branch).0: "),
            operands + "$vec = &$counts; $r = copy ($cond.0: u32); $i = move $r as usize (IntToInt); "
            "$v = <Vec<u8> as Index<usize>>::index(move $vec, move $i)" + EDGE,
        )
        check_inputs(text, NAME, use_counts=branch["counts"])
        compare = match(
            g[branch["next"]], "$n = copy (*$v); $test = Eq(move $n, const %nuses); " + BRANCH, v=branch["v"],
        )
    else:
        branch = match(find(g, "as Branch).0: "), operands + "drop($inst)" + EDGE)
        push = match(
            find({k: c for k, c in g.items() if " = copy _" in c}, f"= {ty}::BranchPred {{ predicate:"),
            f"$vec = &mut ((*$block).2: std::vec::Vec<{ty}>); $p = copy $pred; "
            f"$term = {ty}::BranchPred {{ predicate: move $p, true_bb: copy $yes, false_bb: copy $no }}; "
            f"$tmp = Vec::<{ty}>::push(move $vec, move $term)" + EDGE,
            yes=branch["yes"], no=branch["no"],
        )
        check_inputs(text, NAME, block=push["block"], predicate=push["pred"])
    check_inputs(text, NAME, cond=branch["cond"], true_bb=branch["yes"], false_bb=branch["no"])
    common = {}
    for op, pred, fields, types in PREDICATES:
        arm = f"$dst = copy (($inst as {op}).0: {ns}::VReg); "
        for i, (key, kind) in enumerate(zip(fields, types), start=1):
            ty_name = kind if kind == "i32" else f"{ns}::{kind}"
            arm += f"$v{key} = copy (($inst as {op}).{i}: {ty_name}); "
        fields_out = ", ".join(f"{key}: copy $v{key}" for key in fields)
        arm += f"$pred = {ns}::BranchPredicate::{pred} {{ {fields_out} }}; "
        if x86:
            arm += f"$option = Option::<{ns}::BranchPredicate>::Some(move $pred); "
            graph = {k: c for k, c in g.items() if "::Some(move" in c}
            row = match(find(graph, f"= {ns}::BranchPredicate::{pred} "), arm + "goto -> @join;", **common)
        else:
            row = match(find(g, f'{push["pred"]} = {ns}::BranchPredicate::{pred} '),
                        arm + "goto -> @join;", pred=push["pred"], **common)
        if not common:
            keys = ("inst", "join", "option") if x86 else ("inst", "join")
            common = {k: row[k] for k in keys}
    join = match(g[common["join"]], "drop($inst)" + EDGE, inst=common["inst"])
    if x86:
        case = match(g[join["next"]], "$d = discriminant($option); "
                     "switchInt(move $d) -> [1: @yes, 0: @no, otherwise: @bad];", option=common["option"])
        pop = match(
            g[case["yes"]], f"$pred = copy (($option as Some).0: {ns}::BranchPredicate); "
            f"$v = &mut ((*$block).2: std::vec::Vec<{ty}>); $term = Vec::<{ty}>::pop(move $v)" + EDGE,
            option=common["option"],
        )
        drop = match(g[pop["next"]], "drop($term)" + EDGE, term=pop["term"])
        remove = match(g[drop["next"]], f"$v = &mut ((*$block).2: std::vec::Vec<{ty}>); "
                       f"$old = Vec::<{ty}>::remove(move $v, copy $index)" + EDGE, block=pop["block"])
        gone = match(g[remove["next"]], "drop($old)" + EDGE, old=remove["old"])
        match(g[gone["next"]], f"$vec = &mut ((*$block).2: std::vec::Vec<{ty}>); "
              f"$term = {ty}::BranchPred {{ predicate: copy $pred, true_bb: copy $yes, false_bb: copy $no }}; "
              f"$tmp = Vec::<{ty}>::push(move $vec, move $term)" + EDGE,
              yes=branch["yes"], no=branch["no"], block=pop["block"], pred=pop["pred"])
        check_inputs(text, NAME, block=pop["block"], predicate=pop["pred"], definition=remove["index"])
        return literal(compare["nuses"], "u8")
    use = match(
        g[branch["next"]],
        "$map = &$counts; $key = &$cond; $v = std::collections::HashMap::<mir::VReg, usize, "
        "BuildHasherDefault<FxHasher>>::get::<mir::VReg>(move $map, copy $key)" + EDGE, cond=branch["cond"],
    )
    check_inputs(text, NAME, use_counts=use["counts"])
    get = match(g[use["next"]], "$o = Option::<&usize>::copied(move $v)" + EDGE, v=use["v"])
    match(
        g[get["next"]], "$ptr = &$o; $rhs = const mir_opt::fold_branch_predicates::promoted[0]; "
        "$test = <Option<usize> as PartialEq>::ne(move $ptr, move $rhs)" + EDGE, o=get["o"],
    )
    n = match(promoted(text), "$n = Option::<usize>::Some(const %value); _0 = &$n; return;")
    return literal(n["value"], "usize")


def literal(value, ty):
    result = re.fullmatch(rf"(\d+)_{ty}", value)
    if not result:
        raise ValueError(f"expected {ty} use count")
    return result[1]


def zero_test(text):
    """Follow a memory zero test through the target swap and the emitted branch."""
    g = blocks(text, NAME)
    p = "native::mir::BranchPredicate"
    t = "native::mir::MInst"
    b = "native::mir::BlockId"
    m = "native::mir::VReg"
    k = "native::mir::CmpKind"
    uses = match(
        find({k: c for k, c in g.items() if "Index<usize>" in c}, "as CompareImm).0:"),
        f"$lhs = copy (((($inst as BranchPred).0: {p}) as CompareImm).0: {m}); "
        f"$kind = copy (((($inst as BranchPred).0: {p}) as CompareImm).2: {k}); "
        f"$yes = copy (($inst as BranchPred).1: {b}); $no = copy (($inst as BranchPred).2: {b}); "
        "$vec = &$counts; $r = copy ($lhs.0: u32); $i = move $r as usize (IntToInt); "
        "$v = <Vec<u8> as Index<usize>>::index(move $vec, move $i)" + EDGE,
    )
    check_inputs(text, NAME, use_counts=uses["counts"], lhs=uses["lhs"], kind=uses["kind"],
                 true_bb=uses["yes"], false_bb=uses["no"])
    test = match(
        g[uses["next"]], "$n = copy (*$v); $test = Eq(move $n, const %nuses); " + BRANCH, v=uses["v"],
    )
    index = match(
        g[test["yes"]],
        f"$body = &((*$block).2: std::vec::Vec<{t}>); "
        f"$inst = <Vec<{t}> as Index<usize>>::index(move $body, copy $i)" + EDGE,
    )
    check_inputs(text, NAME, adjacent=index["i"])
    load = match(
        find({a: code for a, code in g.items() if "as PartialEq>::eq" in code},
                           f"as Load).0: {m});"),
        f"$dst = copy (($load as Load).0: {m}); $base = copy (($load as Load).1: native::mir::BaseReg); "
        "$off = copy (($load as Load).2: i32); $size = copy (($load as Load).3: native::mir::OpSize); "
        f"$l = &$dst; $r = &$lhs; $test = <{m} as PartialEq>::eq(move $l, move $r)" + EDGE, lhs=uses["lhs"],
    )
    same = match(g[load["next"]], BRANCH, test=load["test"])
    cmp = match(
        g[same["yes"]],
        "$l = &$kind; $r = const native::mir_opt::fold_branch_predicates::promoted[1]; "
        f"$test = <{k} as PartialEq>::eq(move $l, move $r)" + EDGE, kind=uses["kind"],
    )
    constant = match(blocks(text, NAME + "::promoted[1]", const=True)["bb0"], f"$value = {k}::%kind; _0 = &$value; return;")
    edge = match(g[cmp["next"]], BRANCH, test=cmp["test"])
    pair = "$pair = (copy $first, copy $second); goto -> @join;"
    then = match(g[edge["yes"]], pair)
    otherwise = match(g[edge["no"]], pair, pair=then["pair"], join=then["join"])
    unpack = match(
        g[then["join"]],
        f"$first = copy ($pair.0: {b}); $second = copy ($pair.1: {b}); "
        f"$body = &mut ((*$block).2: std::vec::Vec<{t}>); $inst = Vec::<{t}>::pop(move $body)" + EDGE,
        block=index["block"], pair=then["pair"],
    )
    drop = match(g[unpack["next"]], "drop($inst)" + EDGE, inst=unpack["inst"])
    remove = match(
        g[drop["next"]],
        f"$body = &mut ((*$block).2: std::vec::Vec<{t}>); "
        f"$old = Vec::<{t}>::remove(move $body, copy $i)" + EDGE, block=index["block"], i=index["i"],
    )
    gone = match(g[remove["next"]], "drop($old)" + EDGE, old=remove["old"])
    match(
        g[gone["next"]],
        f"$vec = &mut ((*$block).2: std::vec::Vec<{t}>); "
        f"$p = {p}::MemoryNonZero {{ base: copy $base, offset: copy $off, size: copy $size }}; "
        f"$term = {t}::BranchPred {{ predicate: move $p, true_bb: copy $first, false_bb: copy $second }}; "
        f"$tmp = Vec::<{t}>::push(move $vec, move $term)" + EDGE,
        block=index["block"], first=unpack["first"], second=unpack["second"],
        base=load["base"], off=load["off"], size=load["size"],
    )
    values = {uses["yes"]: "true_bb", uses["no"]: "false_bb"}
    targets = tuple(values[arm[key]] for arm in (then, otherwise) for key in ("first", "second"))
    return literal(test["nuses"], "u8"), constant["kind"], targets


def from_mir(mir):
    arm = mir["celox-backend-arm64"]
    x86 = mir["celox-backend-x86"]
    g = blocks(x86, NAME)
    increments = [c for c in g.values() if "::saturating_add(" in c]
    if len(increments) != 2:
        raise ValueError("expected saturating increments for phi and instruction uses")
    for code in increments:
        inc = match(
            code, "$value = copy (*$slot); $n = core::num::<impl u8>::saturating_add(move $value, const 1_u8)" + EDGE,
        )
        match(g[inc["next"]], "(*$slot) = move $n; goto -> @loop;", slot=inc["slot"], n=inc["n"])
    return Decisions(normal(arm, False), normal(x86, True), *zero_test(x86))


def emit(data):
    kind = {"Ne": "ne", "Eq": "!ne"}[data.comparison]
    a, b, c, d = ({"true_bb": "yes", "false_bb": "no"}[key] for key in data.targets)
    return f"""
namespace Optimizer.Projected
open Mir

def branchUses (t : Target) (zeroTest : Bool) (n : Nat) : Bool :=
  match t with
  | .arm64 => decide (n = {data.arm_uses})
  | .x86 => if zeroTest then decide (n = {data.zero_uses}) else decide (n = {data.x86_uses})

def memoryTargets (ne : Bool) (yes no : Nat) : Nat × Nat :=
  if {kind} then ({a}, {b}) else ({c}, {d})

theorem branch_uses (t : Target) (z : Bool) (n : Nat) :
    branchUses t z n = decide (n = 1) := by cases t <;> cases z <;> rfl

theorem memory_targets (ne : Bool) (yes no : Nat) :
    memoryTargets ne yes no = (if ne then (yes, no) else (no, yes)) := by rfl

#print axioms branch_uses
#print axioms memory_targets
end Optimizer.Projected
"""
