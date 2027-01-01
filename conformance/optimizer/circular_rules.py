"""Circular-priority scan. Read the counter/index guards, masked age,
the actual doubling/shift/slice/CTZ operands, and both exit argument vectors.

The constructed graphs use canonical positions for the counter, index,
found and best. Recognition supplies the predicate, invariant head and sites.
"""

import re

from typed_rules import body, blocks, check_inputs, find, match, unique

LOOP = "recognize_loops::recognize_loop"
AGE = "match_circular_age"
EMIT = "apply::apply_plan"


def require(ok, what):
    if not ok:
        raise ValueError(f"unsupported circular scan {what}")


def field(code, pattern):
    return unique(re.findall(pattern, code), pattern)


def local(fn, name):
    return field(fn, rf"debug {name} => (_\d+);")


def from_source(function, one, loops, apply):
    rec = function(loops, "recognize_loop")
    require("ifloop_blocks.len()!=5{returnNone;}" in rec, "loop blocks")
    small, large = one(
        r"if!\((\d+)\.\.=(\d+)\).contains\(&lanes\)\|\|!lanes\.is_power_of_two\(\)"
        r"\{returnNone;\}", rec)
    count, index = one(
        r"letlane_bits=lanes\.trailing_zeros\(\)asusize;"
        r"ifeu\.register_map\[&header_block.params\[count_position\]\]\.width\(\)(<=?)lane_bits"
        r"\|\|eu\.register_map\[&header_block.params\[index_position\]\]\.width\(\)(<=?)lane_bits"
        r"\{returnNone;\}", rec)
    age = function(loops, AGE)
    mask = one(r"letmask=u64::try_from\(lanes-(\d+)\)\.ok\(\)\?;", age)
    require("Binary(_,difference,BinaryOp::And,age_mask)" in age
            and "ifimmediate(eu,definitions,*age_mask)!=Some(mask){returnNone;}" in age
            and "Binary(_,lane,BinaryOp::Sub,head)" in age
            and "if!holds_lane(eu,*difference,lanes){returnNone;}" in age
            and "matches_index_mod(eu,definitions,*lane,index,mask).then_some(*head)" in age,
            "age mask and difference")
    fn = function(apply, "apply_plan")
    require("letselected_block=fresh_block(next_block);letempty_block=fresh_block(next_block);"
            in fn and "letdoubled_width=plan.lanes*2;" in fn, "allocation")
    shift, start = one(
        r"Concat\(doubled,vec!\[mask,mask\]\)\);instructions.push\(SIRInstruction::"
        r"Binary\(shifted,doubled,BinaryOp::(\w+),plan.head,\)\);instructions.push\(SIRInstruction::"
        r"Slice\(rotated,shifted,(\d+),plan.lanes\)\);instructions.push\(SIRInstruction::"
        r"Unary\(nonempty,UnaryOp::Or,rotated\)\);", fn)
    require("SIRTerminator::Branch{cond:nonempty,true_block:(selected_block,Vec::new()),"
            "false_block:(empty_block,Vec::new()),}" in fn, "nonempty branch")
    scan, age_start = one(r"Unary\(count,UnaryOp::(\w+),rotated\),SIRInstruction::"
                          r"Slice\(selected_age,count,(\d+),plan.best_type.width\(\)\)", fn)
    outputs = []
    for branch, found, best in (("selected", "found", "selected_age"), ("empty", "not_found", "no_age")):
        args = branch + "_arguments"
        require(f"letmut{args}=vec![{best};2];{args}[plan.exit_found_position]={found};"
                f"{args}[plan.exit_best_position]={best};" in fn and
                f"terminator:SIRTerminator::Jump(plan.exit,{args})" in fn, branch)
    for r in ("found", "not_found", "no_age"):
        outputs.append(one(rf"Imm\({r},SIRValue::new\((\d+)u8\)\)", fn))
    return (small, large, count, index), mask, (shift, start, scan, age_start), tuple(outputs)


def widths(text):
    fn, g = body(text, LOOP), blocks(text, LOOP)
    check_inputs(text, LOOP, eu="_1", loop_blocks="_4")
    n, head, size = (local(fn, key) for key in ("lanes", "header_block", "lane_bits"))
    length, nxt = field(g["bb0"], r"(_\d+) = [^;]+::len\(copy _4\) -> \[return: (bb\d+),")
    match(g[nxt], "$d = Ne(move $length, const 5_usize); "
          "switchInt(move $d) -> [0: @go, otherwise: @no];", length=length)
    lo, hi = field(body(text, LOOP + "::promoted[0]", const=True),
                   r"RangeInclusive::<usize>::new\(const (\d+)_usize, const (\d+)_usize\)")
    check = find(g, "RangeInclusive::<usize>::contains")
    require(LOOP + "::promoted[0]" in check and f" = &{n};" in check, "bounds")
    flag, dest = field(check, r"(_\d+) = std::ops::RangeInclusive::<usize>::contains::<usize>"
                        r"\(move _\d+, copy _\d+\) -> \[return: (bb\d+),")
    test = match(g[dest], "switchInt(move $flag) -> [0: @reject, otherwise: @power];", flag=flag)
    power = match(g[test["power"]], "$ok = core::num::<impl usize>::is_power_of_two(copy $n) "
                  "-> [return: @cond, unwind: @drop];", n=n)
    match(g[power["cond"]], "switchInt(move $ok) -> [0: @reject, otherwise: @continue];",
          reject=test["reject"], **power)
    require("::None;" in g[test["reject"]], "power-of-two guard")
    bits = field(fn, rf"(_\d+) = core::num::<impl usize>::trailing_zeros\(copy {n}\)")
    require(f"{size} = move {bits} as usize (IntToInt);" in fn, "lane bits")
    checks = []
    for position in ("count_position", "index_position"):
        pos = local(fn, position)
        block = unique((b for b in g.values() if f", copy {pos}) -> [return:" in b
                        and "as Index<usize>>::index" in b), position)
        reg, source, succ = field(block,
            rf"(_\d+) = <Vec<celox_sir::RegisterId> as Index<usize>>::index"
            rf"\(move (_\d+), copy {pos}\) -> \[return: (bb\d+),")
        require(f"{source} = &((*{head}).1: std::vec::Vec<celox_sir::RegisterId>);" in block,
                "header parameter")
        ty, follow = field(g[succ], rf"(_\d+) = <[^;]+>::index\(move _\d+, copy {reg}\)"
                           r" -> \[return: (bb\d+),")
        width = match(g[follow], "$value = celox_sir::RegisterType::width(copy $ty) "
                      "-> [return: @cmp, unwind: @drop];", ty=ty)
        checks.append(match(g[width["cmp"]], "$d = %op(move $value, copy $size); "
                      "switchInt(move $d) -> [0: @go, otherwise: @no];", size=size, **width))
    c, i = checks
    require(c["no"] == i["no"] and "::None;" in g[i["no"]]
            and "Index<usize>" in g[c["go"]], "register width exits")
    cmp = {"Le": "<=", "Lt": "<"}
    return lo, hi, cmp[c["op"]], cmp[i["op"]]


def age_mask(text):
    fn, g = body(text, AGE), blocks(text, AGE)
    check_inputs(text, AGE, age="_3", index="_4", lanes="_5")
    value = field(g["bb0"], r" = SubWithOverflow\(copy _5, const (\d+)_usize\);")
    ops = re.findall(r"discriminant\(\(\(\(\*_\d+\) as Binary\)\.2: celox_design::BinaryOp\)\);"
                     r"\s+switchInt\(move _\d+\) -> \[(\d+):", fn)
    require(ops == ["7", "1"], "age opcodes")
    diff, operand, lane, top = (local(fn, n) for n in ("difference", "age_mask", "lane", "head"))
    for x, y in ((diff, operand), (lane, top)):
        field(" ".join(fn.split()), rf"{x} = &\(\(\(\*(_\d+)\) as Binary\)\.1: celox_sir::RegisterId\); "
              rf"{y} = &\(\(\(\*\1\) as Binary\)\.3: celox_sir::RegisterId\);")
    mask = local(fn, "mask")
    require(f"Option::<u64>::Some(copy {mask})" in fn and f" = copy (*{diff});" in
            find(g, " = recognize_loops::holds_lane(") and f", copy _4, copy {mask})" in
            find(g, " = matches_index_mod("), "age mask")
    return value


def emission(text):
    check_inputs(text, EMIT, eu="_1", plan="_2", next_register="_3", next_block="_4")
    fn = " ".join(body(text, EMIT).split())
    l = {n: local(fn, n) for n in (
        "selected_block", "empty_block", "mask", "doubled", "shifted", "rotated",
        "nonempty", "count", "selected_age", "found", "not_found", "no_age")}
    require(re.findall(r"(_\d+) = packed::fresh_block\(copy _4\)", fn)
            == [l["selected_block"], l["empty_block"]], "selected blocks")
    require(f"[copy {l['mask']}, copy {l['mask']}];" in fn and
            f"::Concat(copy {l['doubled']}, move " in fn, "mask duplication")
    field(fn, r"(_\d+) = copy \(_2\.7: usize\); _\d+ = MulWithOverflow\(copy \1, const 2_usize\)")
    kind, head = field(fn, rf"::Binary\(copy {l['shifted']}, copy {l['doubled']}, "
                       r"move (_\d+), move (_\d+)\);")
    shift = field(fn, rf"{kind} = celox_design::BinaryOp::(\w+);")
    require(f"{head} = copy (_2.6: celox_sir::RegisterId);" in fn, "invariant head")
    start, lanes = field(fn, rf"::Slice\(copy {l['rotated']}, copy {l['shifted']}, "
                         r"const (\d+)_usize, move (_\d+)\);")
    require(f"{lanes} = copy (_2.7: usize);" in fn, "rotation width")
    reduction, count_op = (field(fn, rf"::Unary\(copy {l[d]}, move (_\d+), copy {l['rotated']}\);")
                           for d in ("nonempty", "count"))
    require(f"{reduction} = celox_design::UnaryOp::Or;" in fn, "nonempty")
    a, b = field(fn, rf"Branch \{{ cond: copy {l['nonempty']}, true_block: move (_\d+), "
                 r"false_block: move (_\d+) \};")
    require(f"{a} = (copy {l['selected_block']}," in fn and f"{b} = (copy {l['empty_block']}," in fn,
            "branch targets")
    scan = field(fn, rf"{count_op} = (\w+);")
    age_start, width = field(fn, rf"::Slice\(copy {l['selected_age']}, copy {l['count']}, "
                             r"const (\d+)_usize, move (_\d+)\);")
    field(fn, rf"(_\d+) = &\(_2\.9: celox_sir::RegisterType\); {width} = "
          r"celox_sir::RegisterType::width\(move \1\)")
    outputs = []
    for reg in ("found", "not_found", "no_age"):
        x = field(fn, rf"::Imm\(copy {l[reg]}, move (_\d+)\);")
        outputs.append(field(fn, rf"{x} = celox_sir::SIRValue::new::<u8>\(const (\d+)_u8\)"))
    for branch, found, best in (("selected", "found", "selected_age"), ("empty", "not_found", "no_age")):
        args = local(fn, branch + "_arguments")
        for slot, key in ((4, found), (5, best)):
            _, _, at, dst = field(fn, rf"(_\d+) = &mut {args}; (_\d+) = copy \(_2\.{slot}: usize\); "
                r"(_\d+) = <Vec<celox_sir::RegisterId> as IndexMut<usize>>::index_mut\(move \1, "
                r"move \2\) -> \[return: (bb\d+),")
            require(blocks(text, EMIT)[dst].startswith(f"(*{at}) = copy {l[key]};"), key)
        field(fn, rf"(_\d+) = copy \(_2\.3: celox_sir::BlockId\); _\d+ = const false; "
              rf"(_\d+) = move {args}; (_\d+) = Jump\(move \1, move \2\); _\d+ = const true; "
              rf"{local(fn, branch)} = [^;]+id: copy {l[branch + '_block']}, [^;]+terminator: move \3 \}};")
    return (shift, start, scan, age_start), tuple(outputs)


def from_mir(text):
    return (widths(text), age_mask(text), *emission(text))


def emit(rules):
    (lo, hi, count, index), delta, (op, start, scan, age), (yes, no, miss) = rules
    valid = {"<": "≥", "<=": ">"}
    shift = {"Shr": ">>>", "Shl": "<<<"}[op]
    ctz = {"CountTrailingZeros": "ctz", "CountLeadingZeros": "clz"}[scan]
    return f"""
namespace Optimizer.Projected.Circular

-- n = 2^k by construction. The scalar counter must also represent n.
def allowed (n k count index : Nat) :=
  decide ({lo} ≤ n ∧ n ≤ {hi} ∧ count {valid[count]} k ∧ index {valid[index]} k)
def mask (n : Nat) := n - {delta}
def shift {{n : Nat}} (x : BitVec n) (h : Nat) := x {shift} h
def extract {{n : Nat}} (x : BitVec n) (w : Nat) := (x >>> {start}).setWidth w
def first {{n : Nat}} (x : BitVec n) := x.{ctz}.toNat
def narrow {{n : Nat}} (x : BitVec n) (w : Nat) := (x >>> {age}).setWidth w
def found (b : Bool) := if b then {yes} else {no}
def noAge := {miss}

theorem circular_allowed (n k c i : Nat) :
    allowed n k c i = decide (4 ≤ n ∧ n ≤ 32 ∧ c > k ∧ i ≥ k) := by rfl
theorem circular_mask (n : Nat) : mask n = n - 1 := by rfl
theorem circular_shift {{n : Nat}} (x : BitVec n) (h : Nat) : shift x h = x >>> h := by rfl
theorem circular_extract {{n : Nat}} (x : BitVec n) (w : Nat) :
    extract x w = x.setWidth w := by simp [extract]
theorem circular_first {{n : Nat}} (x : BitVec n) : first x = x.ctz.toNat := by rfl
theorem circular_narrow {{n : Nat}} (x : BitVec n) (w : Nat) :
    narrow x w = x.setWidth w := by simp [narrow]
theorem circular_found (b : Bool) : found b = b.toNat := by cases b <;> rfl
theorem circular_empty : noAge = 0 := by rfl

#print axioms circular_allowed
#print axioms circular_mask
#print axioms circular_shift
#print axioms circular_extract
#print axioms circular_first
#print axioms circular_narrow
#print axioms circular_found
#print axioms circular_empty
end Optimizer.Projected.Circular
"""
