"""Seed and operand checks for the SIR known-two-state analysis."""

import re

from dce_rules import BRANCH, EDGE
from sccp_rules import REG, ZERO
from typed_rules import PathReader, blocks, check_inputs, closure_type, find, match, unique

NAME = "infer_two_state"
INSERT = "$p = &mut $set; $d = copy (*$dst); $u = RegisterSet::insert(move $p, move $d)" + EDGE
HAS = "$p = &$set; $x = copy (*$reg); $flag = RegisterSet::contains(move $p, move $x)" + EDGE


SHORTCUT = "proven_clear_registers"


def shortcut_source(function, one, path):
    return one(
        re.escape("{ifoptions.four_state{returnknown_two_state_registers_for_options(eu,options);}"
                  "ifeu.blocks.get(&eu.entry_block_id).is_none_or(|entry|entry.params.is_empty())"
                  "&&!eu.blocks.values().any(|block|{block.instructions.iter().any(|inst|{"
                  "matches!(inst,SIRInstruction::Load(_,_,_,") + r"([0-9]+)" +
        re.escape("..)|SIRInstruction::Call{dst:Some(_),..})})}){returnNone;}"
                  "Some(infer_two_state(eu,|dst,addr|{eu.register_map.get(&dst).is_some_and("
                  "|ty|ty.width()<=") + r"([0-9]+)" +
        re.escape(")||options.known_two_state_objects.as_deref().is_some_and("
                  "|objects|known_load(addr,objects))},") +
        r"\|_\|(false|true),\|_\|(false|true),\)\)\}$",
        function(path, SHORTCUT))


def shortcut_mir(text):
    addr = "RegionedAbsoluteAddrBase<StateObjectId>"
    full = "celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>"
    block = f"celox_sir::BasicBlock<{addr}>"
    inst = f"celox_sir::SIRInstruction<{addr}>"
    index = "celox_sir::BlockId"
    hasher = "BuildHasherDefault<FxHasher>"
    hash_type = "std::hash::BuildHasherDefault<fxhash::FxHasher>"
    blocks_ty = f"std::collections::HashMap<{index}, celox_sir::BasicBlock<{full}>, {hash_type}>"
    table = f"std::collections::HashMap::<{index}, {block}, {hasher}>"
    result = f"Option::<std::collections::HashSet<{REG}, {hasher}>>"

    def reader(name):
        return PathReader(blocks(text, name))

    def child(i, parent=SHORTCUT):
        return parent + f"::{{closure#{i}}}"

    def ty(i, parent=SHORTCUT):
        return closure_type(text, child(i, parent))

    check_inputs(text, SHORTCUT, eu="_1", options="_2")
    p = reader(SHORTCUT)
    p.bound.update({f"closure{i}": ty(i) for i in range(5)})
    p.branch("_next", "four", "$mode = copy ((*_2).1: bool); ", "mode")
    p.normal(f"$map = &((*_1).1: {blocks_ty}); $key = &((*_1).0: {index}); "
             f"$entry = {table}::get::<{index}>(move $map, copy $key)")
    p.normal(f"$empty = Option::<&{block}>::is_none_or::<%closure0>(move $entry, const ZeroSized: %closure0)")
    p.branch("infer", flag="empty")
    p.normal(f"$all = &((*_1).1: {blocks_ty}); $values = {table}::values(move $all)")
    p.normal(f"$it = &mut $values; $raw = <std::collections::hash_map::Values<'_, {index}, {block}> "
             f"as Iterator>::any::<%closure1>(move $it, const ZeroSized: %closure1)")
    p.branch("_next", "infer", flag="raw")
    p.block(f"_0 = {result}::None; goto -> @done;")
    p.at("done").block("return;")
    p.at("four").block("_0 = known_two_state_registers_for_options(copy _1, copy _2)"
                       " -> [return: @done, unwind continue];")
    p.at("infer").normal(f"$load = %closure2 {{ eu: copy _1, options: copy _2 }}; "
                         f"$known = infer_two_state::<{addr}, %closure2, %closure3, %closure4>"
                         f"(copy _1, move $load, const ZeroSized: %closure3, const ZeroSized: %closure4)")
    p.block(f"_0 = {result}::Some(move $known); goto -> @done;")

    reader(child(0)).normal(f"$a = &((*_2).1: std::vec::Vec<{REG}>); "
                            f"_0 = Vec::<{REG}>::is_empty(move $a)").block("return;")
    p = reader(child(1))
    p.bound["test"] = ty(0, child(1))
    p.normal(f"$v = &((*_2).2: std::vec::Vec<celox_sir::SIRInstruction<{full}>>); "
             f"$a = <Vec<{inst}> as Deref>::deref(move $v)")
    p.normal(f"$iter = core::slice::<impl [{inst}]>::iter(copy $a)")
    p.normal(f"$p = &mut $iter; _0 = <std::slice::Iter<'_, {inst}> as Iterator>::any::<%test>"
             f"(move $p, const ZeroSized: %test)").block("return;")
    p = reader(child(0, child(1)))
    p.block("$d = discriminant((*_2)); switchInt(move $d) -> [3: @load, 13: @call, otherwise: @no];")
    p.at("load").branch("no", "yes", "$wide = Le(const %limit, copy (((*_2) as Load).3: usize)); ", "wide")
    p.at("call").block(f"$tag = discriminant((((*_2) as Call).4: std::option::Option<{REG}>)); "
                       "switchInt(move $tag) -> [1: @yes, 0: @no, otherwise: @bad];")
    p.at("yes").block("_0 = const true; goto -> @done;")
    p.at("no").block("_0 = const false; goto -> @done;")
    p.at("bad").block("unreachable;")
    p.at("done").block("return;")
    limit = p.bound["limit"]

    p = reader(child(2))
    reg_ty = "celox_sir::RegisterType"
    p.normal(f"$eu = no_retag copy ((*_1).0: &celox_sir::ExecutionUnit<{full}>); "
             f"$map = &((*$eu).2: std::collections::HashMap<{REG}, {reg_ty}, {hash_type}>); "
             f"$reg = &_2; $ty = std::collections::HashMap::<{REG}, {reg_ty}, {hasher}>::get::<{REG}>"
             "(move $map, copy $reg)")
    p.bound["narrow"] = ty(0, child(2))
    p.normal(f"$flag = Option::<&{reg_ty}>::is_some_and::<%narrow>(move $ty, const ZeroSized: %narrow)")
    p.branch("fallback").block("_0 = const true; goto -> @done;")
    p.at("done").block("return;")
    absolute = "AbsoluteAddrBase<StateObjectId>"
    obj_set = f"std::collections::HashSet<{absolute}, {hasher}>"
    p.at("fallback").normal(
        "$options = no_retag copy ((*_1).1: &policy::PassOptions); "
        "$obj = &((*$options).4: std::option::Option<std::sync::Arc<std::collections::HashSet<"
        f"celox_design::AbsoluteAddrBase<celox_design::StateObjectId>, {hash_type}>>>); "
        f"$objects = Option::<std::sync::Arc<{obj_set}>>::as_deref(move $obj)")
    p.bound["trust"] = ty(1, child(2))
    p.block(f"$check = %trust {{ addr: copy _3 }}; _0 = Option::<&{obj_set}>::is_some_and::<%trust>"
            "(move $objects, move $check) -> [return: @done, unwind continue];")
    reader(child(1, child(2))).normal(f"$ptr = no_retag copy (_1.0: &{full}); "
                                      "_0 = known_load(copy $ptr, copy _2)").block("return;")
    p = reader(child(0, child(2)))
    p.normal("$width = celox_sir::RegisterType::width(copy _2)")
    p.block("_0 = Le(move $width, const %width_limit); return;")
    maximum = p.bound["width_limit"]
    if any(not re.fullmatch(r"[0-9]+_usize", n) for n in (limit, maximum)):
        raise ValueError("non-literal load boundary")
    call, guard = (reader(child(i)).block("_0 = const %result; return;").bound["result"] for i in (3, 4))
    return limit[:-6], maximum[:-6], call, guard


def from_source(function, one, path):
    code = function(path, NAME)
    mask, nonzero = one(
        r"SIRInstruction::Imm\(dst,val\)ifval\.(mask|payload)\.is_zero\(\)=>\{known_bits\.insert\(\*dst\);"
        r"if!val\.(mask|payload)\.is_zero\(\)\{nonzero_imm\.insert\(\*dst\);\}\}"
        r"SIRInstruction::Unary\(dst,UnaryOp::ToTwoState,_\)\|SIRInstruction::Binary\(dst,_,BinaryOp::EqCase"
        r"\|BinaryOp::NeCase,_\)=>\{known_bits\.insert\(\*dst\);\}", code)
    wildcard, divisor = one(
        r"SIRInstruction::Binary\(dst,lhs,op,rhs\)if!known_bits\.contains\(\*dst\)=>"
        r"\{letproduces_two_state=matchop\{BinaryOp::EqWildcard\|BinaryOp::NeWildcard=>"
        r"\{known_bits\.contains\(\*(lhs|rhs)\)\}BinaryOp::DivU\|BinaryOp::DivS\|BinaryOp::RemU\|BinaryOp::RemS"
        r"=>\{known_bits\.contains\(\*lhs\)&&known_bits\.contains\(\*rhs\)&&"
        r"\(nonzero_imm\.contains\(\*(lhs|rhs)\)\|\|guarded\(\*dst\)\)\}"
        r"BinaryOp::Float\{\.\.\}=>false,_=>known_bits\.contains\(\*lhs\)&&known_bits\.contains\(\*rhs\),\};"
        r"ifproduces_two_state\{known_bits\.insert\(\*dst\);changed=true;\}\}", code)
    one(re.escape("ifhas_phi_blocks&&bid!=eu.entry_block_id&&!block.params.is_empty()"
                  "&&letSome(&preds)=pred_count.get(&bid)&&preds>0{"
                  "for(idx,&param)inblock.params.iter().enumerate(){ifknown_bits.contains(param){continue;}"
                  "ifletSome(args)=incoming.get(&(bid,idx))&&args.len()==preds"
                  "&&args.iter().all(|&arg|known_bits.contains(arg)){known_bits.insert(param);changed=true;}"),
        code)
    return mask, nonzero, wildcard, divisor, shortcut_source(function, one, path)


def seed(g):
    entry = match(unique(
        (code for code in g.values() if "12: " in code and "13: " in code and "SIRInstruction<A>" in code),
        "mask seeds"), "$i = copy (($v as Some).0: &celox_sir::SIRInstruction<A>); "
        "$d = discriminant((*$i)); switchInt(move $d) -> "
        "[0: @imm, 1: @bin, 2: @un, 3: @load, 12: @ext, 13: @call, otherwise: @none];")
    test = match(g[entry["imm"]], f"$dst = &(((*$i) as Imm).0: {REG}); $a = &$dst; "
                 "$v = &(((*$i) as Imm).1: celox_sir::SIRValue); $b = &$v; $c = no_retag copy (*$b); "
                 f"$p = &((*$c).%slot: num_bigint::BigUint); $flag = {ZERO}(move $p)" + EDGE, i=entry["i"])
    yes = match(g[test["next"]], BRANCH, flag=test["flag"], no=entry["none"])["yes"]
    mark = match(g[yes], INSERT, dst=test["dst"])
    payload = match(g[mark["next"]], "$p = &((*$v).%slot: num_bigint::BigUint); "
                    f"$flag = {ZERO}(move $p)" + EDGE, v=test["v"])
    nz = match(g[payload["next"]], BRANCH, flag=payload["flag"], yes=entry["none"])
    add = match(g[nz["no"]], INSERT, dst=test["dst"])
    match(g[add["next"]], "goto -> @end;", end=entry["none"])
    for key, tag, i, cases in [("bin", "Binary", 2, "15: @yes, 16: @yes"), ("un", "Unary", 1, "1: @yes")]:
        switch = match(g[entry[key]], f"$d = discriminant((((*$i) as {tag}).{i}: celox_design::{tag}Op)); "
                       "switchInt(move $d) -> [" + cases + ", otherwise: @none];", i=entry["i"], none=entry["none"])
        hit = match(g[switch["yes"]], f"$dst = &(((*$i) as {tag}).0: {REG}); goto -> @next;", i=entry["i"])
        ins = match(g[hit["next"]], INSERT, set=mark["set"], dst=hit["dst"])
        match(g[ins["next"]], "goto -> @end;", end=entry["none"])
    fields = ("payload", "mask")
    return mark["set"], add["set"], fields[int(test["slot"])], fields[int(payload["slot"])]


def from_mir(text):
    g = blocks(text, NAME)
    known, nz, mask, payload = seed(g)
    fields = "".join(f"${name} = &(((*$i) as Binary).{i}: {ty}); $ref{i} = &${name}; "
                     for i, (name, ty) in enumerate(zip(("dst", "lhs", "op", "rhs"),
                                                       (REG, REG, "celox_design::BinaryOp", REG))))
    get = match(find(g, " as Binary).1:"), fields +
                "$p = &$set; $src = no_retag copy (*$ref0); $x = copy (*$src); "
                "$flag = RegisterSet::contains(move $p, move $x)" + EDGE, set=known)
    skip = match(g[get["next"]], BRANCH, flag=get["flag"])
    arms = match(g[skip["no"]], "$d = discriminant((*$op)); switchInt(move $d) -> "
                 "[3: @div, 4: @div, 5: @div, 6: @div, 27: @wild, 28: @wild, 29: @float, otherwise: @both];",
                 op=get["op"])
    out = match(g[arms["float"]], "$result = const false; goto -> @join;")
    check_inputs(text, NAME, known_bits=known, nonzero_imm=nz, produces_two_state=out["result"])

    def arg(v):
        return unique((name for name in ("lhs", "rhs") if v["reg"] == get[name]), "two-state argument")

    def both(key, last):
        l = match(g[key], HAS, set=known, reg=get["lhs"])
        c = match(g[l["next"]], BRANCH, flag=l["flag"])
        match(g[c["no"]], "$result = const false; goto -> @join;", **out)
        r = match(g[c["yes"]], HAS, set=known, reg=get["rhs"], **({"flag": out["result"]} if last else {}))
        if last:
            match(g[r["next"]], "goto -> @join;", join=out["join"])
            return None
        return match(g[r["next"]], BRANCH, flag=r["flag"], no=c["no"])["yes"]

    both(arms["both"], True)
    wild = match(g[arms["wild"]], HAS, set=known, flag=out["result"])
    match(g[wild["next"]], "goto -> @join;", join=out["join"])
    div = match(g[both(arms["div"], False)], HAS, set=nz)
    nztest = match(g[div["next"]], BRANCH, flag=div["flag"])
    match(g[nztest["yes"]], "$result = const true; goto -> @join;", **out)
    check = match(g[nztest["no"]], "$p = &_4; $d = copy (*$dst); $args = (move $d,); "
                  f"$out = <impl Fn(RegisterId) -> bool as Fn<({REG},)>>::call(move $p, move $args)" + EDGE,
                  dst=get["dst"], out=out["result"])
    match(g[check["next"]], "goto -> @join;", join=out["join"])
    put = match(g[out["join"]], "$flag = copy $result; " + BRANCH, result=out["result"], no=skip["yes"])
    ins = match(g[put["yes"]], INSERT, dst=get["dst"], set=known)
    match(g[ins["next"]], "$changed = const true; goto -> @end;", end=skip["yes"])
    return mask, payload, arg(wild), arg(div), shortcut_mir(text)

def emit(rules):
    mask, payload, wildcard, divisor, (limit, maximum, call, guard) = rules
    return f"""
namespace Optimizer.Projected

def skipMaskAnalysis (four entryEmpty hasSource : Bool) :=
  !four && entryEmpty && !hasSource

def wideLoad (n : Nat) := decide ({limit} ≤ n)
def twoStateLoad (n : Nat) (object : Bool) := decide (n ≤ {maximum}) || object
def twoStateCall := {call}
def twoStateDivision := {guard}

theorem skip_mask_analysis (four empty raw : Bool) :
    skipMaskAnalysis four empty raw = (!four && empty && !raw) := by rfl

theorem wide_load (n : Nat) : wideLoad n = decide (64 < n) := by rfl

theorem two_state_load (n : Nat) (object : Bool) :
    twoStateLoad n object = (decide (n ≤ 64) || object) := by rfl

theorem two_state_call : twoStateCall = false := by rfl

theorem two_state_division : twoStateDivision = true := by rfl

#print axioms skip_mask_analysis
#print axioms wide_load
#print axioms two_state_load
#print axioms two_state_call
#print axioms two_state_division

def planeSeed {{w : Nat}} (v : Sir.Word w) := v.{mask} == 0
def divisorSeed {{w : Nat}} (v : Sir.Word w) := planeSeed v && v.{payload} != 0

def planeNeed (op : Opcode) (lhs rhs : Nat) (nonzero : Nat → Bool) (guarded : Bool) :
    Option (List Nat) :=
  match op with
  | .EqCase | .NeCase => some []
  | .EqWildcard | .NeWildcard => some [{wildcard}]
  | .DivU | .DivS | .RemU | .RemS =>
    if nonzero {divisor} || guarded then some [lhs,rhs] else none
  | .Float => none
  | _ => some [lhs,rhs]

theorem plane_seed {{w : Nat}} (v : Sir.Word w) :
    planeSeed v = (v.mask == 0) := by rfl

theorem divisor_seed {{w : Nat}} (v : Sir.Word w) :
    divisorSeed v = (planeSeed v && v.payload != 0) := by rfl

theorem plane_need (op : Opcode) (l r : Nat) (nz : Nat → Bool) (guarded : Bool) :
    planeNeed op l r nz guarded =
      match op with
      | .EqCase | .NeCase => some []
      | .EqWildcard | .NeWildcard => some [l]
      | .DivU | .DivS | .RemU | .RemS => if nz r || guarded then some [l,r] else none
      | .Float => none
      | _ => some [l,r] := by cases op <;> rfl

#print axioms plane_seed
#print axioms divisor_seed
#print axioms plane_need
end Optimizer.Projected
"""
