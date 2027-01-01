"""Read the second scan of fold_immediate_shifts.

The caches populated by the first scan are inputs. The Lean pass derives
their entries from SSA definitions and counts uses including phi inputs.
"""
import re

from operand_rules import enum
from typed_rules import PathReader, blocks, body, closure_type, dispatch, find, match, unique
from x86_constant_rules import MAP, REG

NAME = "fold_immediate_shifts"
INST = "native::mir::MInst"


def source_arm(right):
    op, table, other = ("Shr", "shr", "shl") if right else ("Shl", "shl", "shr")
    guard = "&&imm<64" if right else ""
    limits = "(@lo..@hi)" if right else "(@lo..=@hi)"
    unshift = ("AndImm32{dst,src:orig,imm:(u64::MAX>>imm)asu32,}" if right else
               "AndImm{dst,src:orig,imm:!((1u64<<imm)-1),}")
    inner = "" if right else "imm<64&&"
    shifted = "mask>>imm" if right else "mask.wrapping_shl(u32::from(imm))"
    return (
        "MInst::" + op + "Imm{dst,src,imm}ifimm>0" + guard + "=>{"
        "ifletSome(&(orig,prev))=" + table + "_immediates.get(&src){"
        "lettotal=u16::from(prev)+u16::from(imm);iftotal>=@limit{"
        "*inst=MInst::LoadImm{dst,value:@overflow};}else{"
        "*inst=MInst::" + op + "Imm{dst,src:orig,imm:totalasu8,};}}"
        "elseifletSome(&(orig,prev))=" + other + "_immediates.get(&src)"
        "&&prev==imm&&" + limits + ".contains(&imm){*inst=MInst::" + unshift + ";}"
        "elseif" + inner + "letSome(&(masked_src,mask))=and_immediates.get(&src)"
        "&&letSome(&(orig,prev))=" + other + "_immediates.get(&masked_src)&&prev==imm{"
        "letshifted=" + shifted + ";ifshifted==0{*inst=MInst::LoadImm{dst,value:@empty};}"
        "elseifshifted<=u64::from(u32::MAX){*inst=MInst::AndImm32{dst,src:orig,imm:shiftedasu32,};}"
        "elseifand_imm_ok(shifted){*inst=MInst::AndImm{dst,src:orig,imm:shifted,};}}"
    )


def from_source(function, one, path):
    code = function(path, NAME)
    names = [tag for tag, _ in enum((path.parent.parent / "mir.rs").read_text(), "MInst")]
    start = (
        "shr_immediates.retain(|_,(src,_)|!wide_ands.contains_key(src));"
        "letmutrewritten_ands:Vec<(usize,usize,MInst)>=Vec::new();"
        "forblockin&mutfunc.blocks{forinstin&mutblock.insts{match*inst{"
    )
    wide = (
        "elseifletSome(&(and_bi,and_ii,orig,wide_mask))=wide_ands.get(&src){"
        "letshifted=wide_mask>>imm;ifshifted==0{*inst=MInst::LoadImm{dst,value:@zero};}"
        "elseifuse_counts[src.0asusize]==@uses&&shifted<=u64::from(u32::MAX){"
        "rewritten_ands.push((and_bi,and_ii,MInst::ShrImm{dst:src,src:orig,imm,},));"
        "ifshifted==(u64::MAX>>imm){*inst=MInst::Mov{dst,src};}else{"
        "*inst=MInst::AndImm32{dst,src,imm:shiftedasu32,};}}}}"
    )
    end = "}_=>{}}}}for(bi,ii,replacement)inrewritten_ands{func.blocks[bi].insts[ii]=replacement;}}"
    pattern = re.escape(start + source_arm(True) + wide + source_arm(False) + end)
    result = one(re.sub(r"@\w+", "([0-9]+)", pattern) + "$", code)
    return (names.index("ShrImm"), names.index("ShlImm")), tuple(map(int, result))


def fields(tag, borrow):
    mode = "&" if borrow else "copy "
    keys = ("_d", "_s", "count") if borrow else ("dst", "src", "amount")
    return "".join(f"${key} = {mode}(((*$inst) as {tag}).{i}: {ty}); "
                   for i, (key, ty) in enumerate(zip(keys, (REG, REG, "u8"))))


def lookup(table, result, ty, key="src"):
    method = MAP.replace(", u64,", ", " + ty + ",") + f"::get::<{REG}>"
    return (f"$_map = &${table}; $_key = &${key}; "
            f"${result} = {method}(move $_map, copy $_key)")


def unpack(option, names, types):
    ty = "(" + ", ".join(types) + ")"
    return "".join(f"$_ref{i} = no_retag copy ((${option} as Some).0: &{ty}); "
                   f"${name} = copy ((*$_ref{i}).{i}: {t}); "
                   for i, (name, t) in enumerate(zip(names, types)))


def replace(p, op, args, prefix=""):
    p.call(prefix + "$out = " + INST + "::" + op + " { dst: copy $dst, " + args + " }; drop((*$inst))")
    # The output temporary lives across the drop edge.
    p.block("(*$inst) = move $out; goto -> @again;")
    del p.bound["out"]


def checked_shift(p, prefix=""):
    p.block(prefix + '$_valid = Lt(copy $amount, const 64_u8); assert(move $_valid, '
            '"attempt to shift right by `{}`, which would overflow", '
            'copy $amount) -> [success: @_next, unwind: @_cleanup];')


def add_counts(p):
    p.block('$pair = AddWithOverflow(copy $a, copy $b); assert(!move ($pair.1: bool), '
            '"attempt to compute `{} + {}`, which would overflow", '
            'move $a, move $b) -> [success: @_next, unwind: @_cleanup];')


def small(p, value, no):
    p.call("$high = <u64 as From<u32>>::from(const core::num::<impl u32>::MAX)")
    p.branch(no, prefix=f"$_flag = Le(copy ${value}, move $high); ", flag="_flag")
    del p.bound["high"]


def limits(text, right):
    g = blocks(text, NAME + "::promoted[" + ("1" if right else "0") + "]", const=True)
    if right:
        data = match(g["bb0"], "$r = std::ops::Range::<u8> { start: const %lo, end: const %hi }; "
                     "_0 = &$r; return;")
    else:
        data = match(g["bb0"], "$r = std::ops::RangeInclusive::<u8>::new(const %lo, const %hi) "
                     "-> [return: @next, unwind continue];")
        match(g[data["next"]], "_0 = &$r; return;", r=data["r"])
    return number(data, "lo", "u8"), number(data, "hi", "u8")


def number(data, name, ty="u64"):
    if not (value := re.fullmatch("([0-9]+)_" + ty, data[name])):
        raise ValueError("expected " + ty)
    return int(value[1])


def chain(p, tag):
    p.call(unpack("prev", ("origin", "n"), (REG, "u8")) + "$a = <u16 as From<u8>>::from(copy $n)")
    p.call("$b = <u16 as From<u8>>::from(copy $amount)")
    add_counts(p)
    p.branch("combined", prefix="$total = move ($pair.0: u16); $test = Ge(copy $total, const %limit); ",
             flag="test")
    replace(p, "LoadImm", "value: const %overflow")
    replace(p.at("combined"), tag, "src: copy $origin, imm: move $_n",
            "$_n = copy $total as u8 (IntToInt); ")


def cancel(p, right):
    p.branch("through", prefix=unpack("opposite", ("raw", "count2"), (REG, "u8")) +
             "$_test = Eq(copy $count2, copy $amount); ", flag="_test")
    p.call("$_range = const native::mir_opt::algebraic::fold_immediate_shifts::promoted["
           + ("1" if right else "0") + "]; $_amt = &$amount; $hit = std::ops::Range"
           + ("" if right else "Inclusive") + "::<u8>::contains::<u8>(move $_range, copy $_amt)")
    p.branch("through", flag="hit")
    if right:
        checked_shift(p)
        replace(p, "AndImm32", "src: copy $raw, imm: move $_lo",
                "$_m = Shr(const core::num::<impl u64>::MAX, copy $amount); $_lo = move $_m as u32 (IntToInt); ")
    else:
        p.block('$_ok = Lt(copy $amount, const 64_u8); assert(move $_ok, '
                '"attempt to shift left by `{}`, which would overflow", copy $amount) '
                '-> [success: @_next, unwind: @_cleanup];')
        p.block('$_pow = Shl(const 1_u64, copy $amount); $sub = SubWithOverflow(copy $_pow, const 1_u64); '
                'assert(!move ($sub.1: bool), "attempt to compute `{} - {}`, which would overflow", '
                'move $_pow, const 1_u64) -> [success: @_next, unwind: @_cleanup];')
        replace(p, "AndImm", "src: copy $raw, imm: move $_mask",
                "$_v = move ($sub.0: u64); $_mask = Not(move $_v); ")


def masked(p, right, other):
    no = "large" if right else "again"
    if not right:
        p.branch(no, prefix="$_valid = Lt(copy $amount, const 64_u8); ", flag="_valid")
    p.call(lookup("and_immediates", "masked", f"({REG}, u64)")).option("masked", no)
    p.call(unpack("masked", ("middle", "mask"), (REG, "u64")) +
           lookup(other, "second", f"({REG}, u8)", "middle")).option("second", no)
    p.branch(no, prefix=unpack("second", ("base", "k"), (REG, "u8")) +
             "$_eq = Eq(copy $k, copy $amount); ", flag="_eq")
    if right:
        checked_shift(p)
        prefix = "$shift = Shr(copy $mask, copy $amount); "
    else:
        p.call("$count32 = <u32 as From<u8>>::from(copy $amount)")
        p.call("$shift = core::num::<impl u64>::wrapping_shl(copy $mask, move $count32)")
        prefix = ""
    p.branch("check32", prefix=prefix + "$_eq = Eq(copy $shift, const 0_u64); ", flag="_eq")
    replace(p, "LoadImm", "value: const %empty")
    small(p.at("check32"), "shift", "signed")
    replace(p, "AndImm32", "src: copy $base, imm: move $_low", "$_low = copy $shift as u32 (IntToInt); ")
    p.at("signed").call("$fits = immediates::and_imm_ok(copy $shift)").branch("again", flag="fits")
    replace(p, "AndImm", "src: copy $base, imm: copy $shift")


def commute(p):
    types = ("usize", "usize", REG, "u64")
    p.call(lookup("wide_ands", "wide", "(" + ", ".join(types) + ")")).option("wide", "again")
    checked_shift(p, unpack("wide", ("bi", "ii", "input", "bits"), types))
    p.branch("single", prefix="$keep = Shr(copy $bits, copy $amount); $_test = Eq(copy $keep, const 0_u64); ",
             flag="_test")
    replace(p, "LoadImm", "value: const %zero")
    p.at("single").call("$_counts = &$use_counts; $_id = copy ($src.0: u32); $_idx = move $_id as usize (IntToInt); "
                        "$slot = <Vec<usize> as Index<usize>>::index(move $_counts, move $_idx)")
    p.branch("again", prefix="$_n = copy (*$slot); $_eq = Eq(move $_n, const %uses); ", flag="_eq")
    small(p, "keep", "again")
    p.call("$_vec = &mut $rewritten_ands; $_shift = " + INST + "::ShrImm { dst: copy $src, "
           "src: copy $input, imm: copy $amount }; $_triple = (copy $bi, copy $ii, move $_shift); "
           "$_push = Vec::<(usize, usize, " + INST + ")>::push(move $_vec, move $_triple)")
    checked_shift(p)
    p.branch("trim", prefix="$_mask = Shr(const core::num::<impl u64>::MAX, copy $amount); "
             "$_eq = Eq(copy $keep, move $_mask); ", flag="_eq")
    replace(p, "Mov", "src: copy $src")
    replace(p.at("trim"), "AndImm32", "src: copy $src, imm: move $_lo", "$_lo = copy $keep as u32 (IntToInt); ")


def arm(text, graph, entry, context, right):
    tag, table, other = (("ShrImm", "shr_immediates", "shl_immediates") if right else
                         ("ShlImm", "shl_immediates", "shr_immediates"))
    p = PathReader(graph)
    p.label = entry
    p.bound.update(context)
    p.branch("again", prefix=fields(tag, True) + "$_k = copy (*$count); $_test = Gt(move $_k, const 0_u8); ",
             flag="_test")
    if right:
        p.branch("again", prefix="$_k = copy (*$count); $_test = Lt(move $_k, const 64_u8); ", flag="_test")
    p.call(fields(tag, False) + lookup(table, "prev", f"({REG}, u8)")).option("prev", "pair_case")
    chain(p, tag)
    p.at("pair_case").call(lookup(other, "opposite", f"({REG}, u8)")).option("opposite", "through")
    cancel(p, right)
    masked(p.at("through"), right, other)
    data = (number(p.bound, "limit", "u16"), number(p.bound, "overflow"),
            *limits(text, right), number(p.bound, "empty"))
    if right:
        commute(p.at("large"))
        data += number(p.bound, "zero"), number(p.bound, "uses", "usize")
    return data


def retained(text, g, inputs):
    name = NAME + "::{closure#0}"
    closure = closure_type(text, name)
    shifts = MAP.replace(", u64,", f", ({REG}, u8),")
    wide = MAP.replace(", u64,", f", (usize, usize, {REG}, u64),")
    captured = wide.replace("::<", "<").replace("BuildHasherDefault<FxHasher>",
                                               "std::hash::BuildHasherDefault<fxhash::FxHasher>")
    retain = "::retain::<$ty>"
    match(find(g, "::retain::<" + closure + ">"),
          "$shifts = &mut $shr_immediates; $wide = &$wide_ands; $closure = $ty { wide_ands: move $wide }; $drop = " + shifts + retain +
          "(move $shifts, move $closure) -> [return: @next, unwind: @cleanup];", ty=closure, **inputs)
    p = PathReader(blocks(text, name))
    p.normal("$src = &mut ((*_3).0: " + REG + "); $map = no_retag copy ((*_1).0: &" + captured + "); "
             "$ref = &(*$src); $found = " + wide + "::contains_key::<" + REG + ">(copy $map, move $ref)")
    p.block("_0 = Not(move $found); return;")


def from_mir(text):
    g = blocks(text, NAME)
    names = ("shr_immediates", "shl_immediates", "and_immediates", "wide_ands", "use_counts", "rewritten_ands")
    inputs = {k: unique(re.findall(rf"debug {k} => (_\d+);", body(text, NAME)), k) for k in names}
    retained(text, g, inputs)
    dispatch_row = find(g, "as Some).0: &mut " + INST + ");")
    roles, targets = dispatch(dispatch_row, "$inst = move (($arg as Some).0: &mut " + INST +
                              "); $disc = discriminant((*$inst));")
    right, left, again = targets
    context = dict(inputs, inst=roles["inst"], again=again)
    tags = tuple(map(int, re.findall(r"(\d+): bb\d+", dispatch_row)))
    return tags, arm(text, g, right, context, True) + arm(text, g, left, context, False)


def emit(data):
    (shr, shl), values = data
    rlimit, rover, rlo, rhi, rempty, zero, uses, llimit, lover, llo, lhi, lempty = values
    return f"""
namespace Optimizer.Projected.Shifts
open Mir Mir.Arithmetic MirDce

-- Second scan discriminants checked against MInst. ShrImm={shr}, ShlImm={shl}.
def op (right : Bool) (x : Mir.Reg) (k : BitVec 8) : Expr :=
  .immediate .x86 x (if right then .shrImm k else .shlImm k)

def chain (right : Bool) (x : Mir.Reg) (prev k : BitVec 8) : Expr :=
  let total := prev.toNat + k.toNat
  if total ≥ (if right then {rlimit} else {llimit}) then
    .literal (if right then {rover} else {lover})
  else op right x (BitVec.ofNat 8 total)

def cancel (right : Bool) (x : Mir.Reg) (prev k : BitVec 8) : Option Expr :=
  if prev ≠ k then none
  else if right then
    if {rlo} ≤ k.toNat ∧ k.toNat < {rhi} then
      some (.immediate .x86 x (.andImm32 ((BitVec.allOnes 64 >>> k.toNat).setWidth 32)))
    else none
  else if {llo} ≤ k.toNat ∧ k.toNat ≤ {lhi} then
    some (.immediate .x86 x (.andImm (~~~(((1 : Word) <<< k.toNat) - 1))))
  else none

def masked (fits : Word → Bool) (right : Bool) (x : Mir.Reg) (k : BitVec 8)
    (mask : Word) : Option Expr :=
  let shifted := if right then mask >>> k.toNat else mask <<< (k.toNat % 64)
  if shifted = 0 then some (.literal (if right then {rempty} else {lempty}))
  else if shifted.toNat ≤ 4294967295 then some (.immediate .x86 x (.andImm32 (shifted.setWidth 32)))
  else if fits shifted then some (.immediate .x86 x (.andImm shifted))
  else none

def wide (orig src : Mir.Reg) (imm : BitVec 8) (mask : Word) (uses : Nat) :
    Option (Option Expr × Expr) :=
  let shifted := mask >>> imm.toNat
  if shifted = 0 then some (none, .literal {zero})
  else if uses = {uses} ∧ shifted.toNat ≤ 4294967295 then
    let consumer := if shifted = BitVec.allOnes 64 >>> imm.toNat then .mov
                    else Rhs.andImm32 (shifted.setWidth 32)
    some (some (op true orig imm), .immediate .x86 src consumer)
  else none

theorem shift_chain (right : Bool) (x : Mir.Reg) (prev k : BitVec 8) :
    chain right x prev k =
      if prev.toNat + k.toNat ≥ 64 then .literal 0
      else op right x (BitVec.ofNat 8 (prev.toNat + k.toNat)) := by cases right <;> rfl

theorem shift_cancel_right (x : Mir.Reg) (prev k : BitVec 8) :
    cancel true x prev k =
      if prev ≠ k then none else if 32 ≤ k.toNat ∧ k.toNat < 64 then
        some (.immediate .x86 x (.andImm32 ((BitVec.allOnes 64 >>> k.toNat).setWidth 32)))
      else none := by rfl

theorem shift_cancel_left (x : Mir.Reg) (prev k : BitVec 8) :
    cancel false x prev k =
      if prev ≠ k then none else if 1 ≤ k.toNat ∧ k.toNat ≤ 31 then
        some (.immediate .x86 x (.andImm (~~~(((1 : Word) <<< k.toNat) - 1))))
      else none := by rfl

theorem shift_exclusive (orig src : Mir.Reg) (imm : BitVec 8) (mask : Word) (uses : Nat) :
    wide orig src imm mask uses =
      let shifted := mask >>> imm.toNat
      if shifted = 0 then some (none, .literal 0)
      else if uses = 1 ∧ shifted.toNat ≤ 4294967295 then
        some (some (op true orig imm), .immediate .x86 src
          (if shifted = BitVec.allOnes 64 >>> imm.toNat then .mov else .andImm32 (shifted.setWidth 32)))
      else none := by rfl

#print axioms shift_chain
#print axioms shift_cancel_right
#print axioms shift_cancel_left
#print axioms shift_exclusive
end Optimizer.Projected.Shifts
"""
