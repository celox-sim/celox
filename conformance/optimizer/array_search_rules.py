"""Extract masked-unpacked-array recovery from SIR source and typed MIR.

The source expression and the memory version are supplied by the plan.
Cover the width checks, key/lane order and the operations and targets of
the emitted loop. Register and block numbers are local to each compilation.
"""

import re

from typed_rules import body, blocks, check_inputs, find, headers, match, unique

APPLY = "pass_masked_array_any::apply_plan"


def require(ok, what):
    if not ok:
        raise ValueError(f"unsupported masked array search {what}")


def field(code, pattern):
    return unique(re.findall(pattern, code), pattern)


def method(text, name):
    return unique((h[3:-1] for h in headers(text)
                   if h.startswith("fn pass_masked_array_any::<impl ")
                   and h.endswith(f">::{name}(")), name)


def local(fn, name):
    return field(fn, rf"debug {name} => (_\d+);")


def from_source(function, one, path):
    def rust(name):
        fn = one(rf"(?ms)^\x20{{4}}fn\s+{name}\(.*?^\x20{{4}}\}}", path.read_text())
        return re.sub(r"//[^\n]*|\s+", "", fn)

    run = rust("run")
    require("ifoptions.four_state||self.unpacked_arrays.is_empty(){return;}" in run
            and "if!plans.is_empty()&&letSome(clear)=proven_clear_registers(eu,options)"
            "{plans.retain(|plan|clear.contains(&plan.result));}" in run, "mask gate")
    rec = rust("recognize_orientation")
    minimum = one(
        r"letwidth=unsigned_bit_width\(self.eu,outer\)\?;ifwidth<(\d+)"
        r"\|\|unsigned_bit_width\(self.eu,body\)\?!=width\|\|register_width\(self.eu,source\)\?!=width"
        r"\{returnNone;\}", rec)
    overhead = one(
        r"letold_value_ops=width.saturating_mul\(key_count.saturating_add\(1\)\);"
        r"letnew_value_ops=key_count.saturating_add\((\d+)\);"
        r"ifold_value_ops<=new_value_ops\{returnNone;\}", rec)
    delta = one(
        r"letlane=width-(\d+)-part_index;ifoffset!=lane.checked_mul\(bits\)\?"
        r"\{returnNone;\}", rust("match_compare_pack"))
    text = function(path, "apply_plan", messages=("masked-any source block exists",))
    require("".join(f"let{v}_id=fresh_block(next_block);" for v in
                    ("continuation", "true", "false", "setup", "loop", "clear")) in text,
            "successor allocation")
    require(re.findall(r"SIRInstruction::Binary\((\w+),([\w.]+),BinaryOp::(\w+),([\w.]+),?\)",
                       text) == [
        ("combined", "flags", "Or", "next"), ("active_flags", "plan.outer", "And", "flags"),
        ("initial_mask", "plan.outer", "And", "plan.gate"),
        ("equality", "lane_value", "Eq", "constant"),
        ("decremented", "remaining", "Sub", "mask_one"),
        ("cleared", "remaining", "And", "decremented")], "binary instructions")
    require("ifindex==0{instructions.push(SIRInstruction::Unary(lane_index," in text
            and "SIRInstruction::Load(lane_value,plan.address,SIROffset::Element{index:lane_index,"
            "element_width:plan.element_width,bit_offset:0,dynamic_bit_offset:None,},plan.element_width,)"
            in text, "element load")
    scan = one(r"SIRInstruction::Unary\(lane_index,UnaryOp::(\w+),remaining,?\)", text)
    for d, x in (("has_active_flag", "active_flags"), ("remaining_nonzero", "remaining")):
        one(rf"SIRInstruction::Unary\({d},UnaryOp::Or,{x},?\)", text)
    require(re.findall(
        r"SIRTerminator::Branch\{cond:(\w+),true_block:\(([\w\[\]]+),Vec::new\(\)\),"
        r"false_block:\((\w+),Vec::new\(\)\),\}", text) == [
            ("has_active_flag", "true_id", "setup_id"),
            ("remaining_nonzero", "compare_ids[0]", "false_id"),
            ("equality", "true_id", "false_target")], "branch successors")
    skip = one(r"letfalse_target=compare_ids.get\(index\+(\d+)\).copied\(\).unwrap_or\(clear_id\);",
               text)
    require(re.findall(r"SIRTerminator::Jump\((\w+),vec!\[(\w+)\]\)", text) == [
        ("loop_id", "initial_mask"), ("loop_id", "cleared"),
        ("continuation_id", "true_value"), ("continuation_id", "false_value")], "jumps")
    require("id:loop_id,params:vec![remaining]" in text
            and "id:continuation_id,params:vec![plan.result]" in text, "parameters")
    values = tuple(one(rf"SIRInstruction::Imm\({d},SIRValue::new\((\d+)u8\)\)", text)
                   for d in ("mask_one", "true_value", "false_value"))
    return minimum, overhead, delta, scan, skip, values


def mask_gate(text):
    name = method(text, "run")
    check_inputs(text, name, eu="_2", options="_3")
    fn, g = body(text, name), blocks(text, name)
    skip = field(g["bb0"], r"(_\d+) = copy \(\(\*_3\).1: bool\); switchInt\(move \1\) "
                            r"-> \[0: bb\d+, otherwise: (bb\d+)\];")[1]
    exit_block = match(g[skip], "_0 = const (); goto -> @exit;")
    require(g[exit_block["exit"]] == "return;", "four-state guard")
    r = match(find(g, " = proven_clear_registers("),
              "$eu = &(*_2); $set = proven_clear_registers(move $eu, copy _3) "
              "-> [return: @test, unwind: @cleanup];")
    use = match(g[r["test"]], "$d = discriminant($set); switchInt(move $d) "
                "-> [1: @ok, 0: @miss, otherwise: @bad];", set=r["set"])["ok"]
    require(f'{local(fn, "clear")} = move (({r["set"]} as Some)' in g[use]
            and f'= &mut {local(fn, "plans")};' in g[use]
            and "Vec::<RewritePlan>::retain::" in g[use], "retain")
    pred = body(text, name + "::{closure#1}")
    check_inputs(text, name + "::{closure#1}", plan="_2")
    require(re.search(r"(_\d+) = &\(\(\*_2\).2: celox_sir::RegisterId\);.*"
                      r" _0 = [^;]+::contains::<celox_sir::RegisterId>\(copy _\d+, copy \1\)",
                      " ".join(pred.split())), "clear result")


def dimensions(text):
    name = method(text, "recognize_orientation")
    check_inputs(text, name, source="_3", outer="_4", body="_5")
    fn, g = body(text, name), blocks(text, name)
    w, keys, old, new = (local(fn, n) for n in
                         ("width", "key_count", "old_value_ops", "new_value_ops"))
    checks = []
    for op, src in (("unsigned_bit_width", "_5"), ("register_width", "_3")):
        value = field(fn, rf"(_\d+) = {op}\(copy _\d+, copy {src}\)")
        branch = field(fn, rf"(_\d+) = <Option<usize> as Try>::branch\(move {value}\)")
        checks.append(match(find(g, f" = copy (({branch} as Continue).0: usize);"),
            "$size = copy (($branch as Continue).0: usize); $d = Ne(copy $size, copy $width); "
            "switchInt(move $d) -> [0: @next, otherwise: @reject];", branch=branch, width=w))
    reject = checks[0]["reject"]
    require(reject == checks[1]["reject"] and "_0 = Option::<RewritePlan>::None" in g[reject]
            and "register_width(" in g[checks[0]["next"]]
            and "flatten_or(" in g[checks[1]["next"]], "width exits")
    minimum = field(" ".join(fn.split()), rf"(_\d+) = Lt\(copy {w}, const (\d+)_usize\); "
                    rf"switchInt\(move \1\) -> \[0: bb\d+, otherwise: {reject}\];")[1]
    factor = match(find(g, f"saturating_add(copy {keys}, const 1_usize)"),
        "$size = core::num::<impl usize>::saturating_add(copy $keys, const 1_usize) "
        "-> [return: @mul, unwind: @drop];", keys=keys)
    old_cost = match(g[factor["mul"]],
        "$old = core::num::<impl usize>::saturating_mul(copy $w, move $size) "
        "-> [return: @cost, unwind: @drop];", old=old, w=w, **factor)
    new_cost = match(g[old_cost["cost"]],
        "$new = core::num::<impl usize>::saturating_add(copy $keys, const %ops) "
        "-> [return: @cmp, unwind: @drop];", new=new, keys=keys, **factor)
    test = match(g[new_cost["cmp"]],
        "$d = Le(copy $old, copy $new); switchInt(move $d) -> [0: @ok, otherwise: @no];",
        old=old, new=new)
    require("RewritePlan { " in g[test["ok"]] and "Option::<RewritePlan>::None" in g[test["no"]],
            "size exits")
    return minimum, new_cost["ops"].removesuffix("_usize")


def lane_offset(text):
    name = method(text, "match_compare_pack")
    check_inputs(text, name, width="_3")
    fn, g = body(text, name), blocks(text, name)
    idx, lane, bits, off = (local(fn, x) for x in ("part_index", "lane", "bits", "offset"))
    sub, delta, mid = field(fn, r"(_\d+) = SubWithOverflow\(copy _3, const (\d+)_usize\);"
                           r"\s+assert\([^\n]+ -> \[success: (bb\d+),")
    last = match(g[mid].split(" assert")[0],
                 "$a = move ($base.0: usize); $pair = SubWithOverflow(copy $a, copy $part);",
                 base=sub, part=idx)
    mul = match(find(g, f" = move ({last['pair']}.0: usize);"),
                "$lane = move ($pair.0: usize); $n = core::num::<impl usize>::checked_mul("
                "copy $lane, copy $bits) -> [return: @next, unwind: @drop];",
                lane=lane, bits=bits, **last)
    attempt = match(g[mul["next"]], "$opt = <Option<usize> as Try>::branch(move $n) "
                    "-> [return: @test, unwind: @drop];", **mul)
    comp = match(find(g, f" = copy (({attempt['opt']} as Continue).0: usize);"),
                 "$v = copy (($opt as Continue).0: usize); $d = Ne(copy $off, copy $v); "
                 "switchInt(move $d) -> [0: @ok, otherwise: @no];", off=off, **attempt)
    require("Option::<ComparePack>::None" in g[comp["no"]]
            and re.search(rf"index_mut\(move _\d+, copy {lane}\)", fn), "static offset")
    return delta


def instructions(fn):
    def reg(x):
        if x in ("outer", "gate"):
            return rf"copy \(_2\.{3 if x == 'outer' else 4}: celox_sir::RegisterId\)"
        return "copy " + local(fn, x)

    def operand(arg, src):
        require(re.fullmatch(reg(src), arg) or
                arg.startswith("move ") and re.search(rf"{arg[5:]} = {reg(src)};", fn),
                f"operand {src}")

    binary = re.findall(
        r"::Binary\(copy (_\d+), ((?:copy|move) _\d+), move (_\d+), ((?:copy|move) _\d+)\);", fn)
    require(len(binary) == 6, "binary count")
    for dst, lhs, op, rhs in (
            ("combined", "flags", "Or", "next"), ("active_flags", "outer", "And", "flags"),
            ("initial_mask", "outer", "And", "gate"), ("equality", "lane_value", "Eq", "constant"),
            ("decremented", "remaining", "Sub", "mask_one"),
            ("cleared", "remaining", "And", "decremented")):
        _, a, kind, b = unique((x for x in binary if x[0] == local(fn, dst)), dst)
        require(f"{kind} = celox_design::BinaryOp::{op};" in fn, dst)
        operand(a, lhs)
        operand(b, rhs)
    for dst, src in (("has_active_flag", "active_flags"), ("remaining_nonzero", "remaining"),
                     ("lane_index", "remaining")):
        kind = field(fn, rf"::Unary\({reg(dst)}, move (_\d+), {reg(src)}\);")
        if dst != "lane_index":
            require(f"{kind} = celox_design::UnaryOp::Or;" in fn, dst)
    scan = field(fn, rf"{kind} = (\w+);")
    addr, elem, width = field(fn, rf"::Load\({reg('lane_value')}, move (_\d+), move (_\d+), "
                                  r"move (_\d+)\);")
    size, dyn = field(fn, rf"{elem} = celox_sir::SIROffset::Element \{{ index: {reg('lane_index')}, "
                           r"element_width: move (_\d+), bit_offset: const 0_usize, "
                           r"dynamic_bit_offset: move (_\d+) \};")
    require(f"{addr} = copy (_2.6:" in fn and f"{dyn} = Option::<celox_sir::RegisterId>::None;" in fn
            and all(f"{v} = copy (_2.7: usize);" in fn for v in (size, width))
            and f" = Eq({reg('index')}, const 0_usize);" in fn, "load")
    values = []
    for d in ("mask_one", "true_value", "false_value"):
        val = field(fn, rf"::Imm\({reg(d)}, move (_\d+)\);")
        values.append(field(fn, rf"{val} = celox_sir::SIRValue::new::<u8>\(const (\d+)_u8\)"))
    return scan, tuple(values)


def successors(fn):
    ids = [local(fn, n + "_id") for n in ("continuation", "true", "false", "setup", "loop", "clear")]
    require(re.findall(r"(_\d+) = pass_masked_array_any::fresh_block\(copy _3\)", fn) == ids,
            "block assignment")
    join, yes, no, setup, loop, clear = ids
    require(re.findall(r" = Jump\(copy (_\d+),", fn) == [setup, loop, loop, join, join], "jumps")
    param = field(fn, r"(_\d+) = copy \(_2\.2: celox_sir::RegisterId\);")
    args = re.findall(r"RegisterId; 1\]\) = \[(?:move|copy) (_\d+)\];", fn)
    require(args == [local(fn, n) for n in ("initial_mask", "remaining", "cleared",
                                             "true_value", "false_value")] + [param],
            "jump arguments")
    start = field(fn, rf"(_\d+) = &{local(fn, 'compare_ids')}; (_\d+) = "
                      r"<Vec<celox_sir::BlockId> as Index<usize>>::index\(move \1, const 0_usize\)")[1]
    first = field(fn, rf"(_\d+) = copy \(\*{start}\);")
    for cond, left, right in (("has_active_flag", yes, setup), ("remaining_nonzero", first, no),
                              ("equality", yes, local(fn, "false_target"))):
        a, b = field(fn, rf"Branch \{{ cond: copy {local(fn, cond)}, true_block: move (_\d+), "
                         r"false_block: move (_\d+) \};")
        require(f"{a} = ({'move' if left == first else 'copy'} {left}," in fn
                and f"{b} = (copy {right}," in fn, "branch")
    skip = field(fn, rf"(_\d+) = AddWithOverflow\(copy {local(fn, 'index')}, const (\d+)_usize\)")
    next_index = field(fn, rf"(_\d+) = move \({skip[0]}\.0: usize\);")
    get = field(fn, r"(_\d+) = core::slice::<impl \[celox_sir::BlockId\]>::get::<usize>"
                    rf"\(copy _\d+, move {next_index}\)")
    copied = field(fn, rf"(_\d+) = Option::<&celox_sir::BlockId>::copied\(move {get}\)")
    require(f"{local(fn, 'false_target')} = Option::<celox_sir::BlockId>::unwrap_or("
            f"move {copied}, copy {clear})" in fn, "last comparison")
    return skip[1]


def from_mir(text):
    mask_gate(text)
    check_inputs(text, APPLY, eu="_1", plan="_2", next_block="_3", next_register="_4")
    fn = " ".join(body(text, APPLY).split())
    scan, values = instructions(fn)
    return (*dimensions(text), lane_offset(text), scan, successors(fn), values)


def emit(rules):
    minimum, overhead, delta, op, step, (one, yes, no) = rules
    scan = {"CountTrailingZeros": "ctz", "CountLeadingZeros": "clz"}[op]
    return f"""
namespace Optimizer.Projected.ArraySearch

def sat (x : Nat) := min x (2^64 - 1)
def saves (n k : Nat) :=
  decide (n ≥ {minimum}) && decide (sat (k+{overhead}) < sat (n * sat (k+1)))

def lane (n j : Nat) := n - {delta} - j
def scan {{n : Nat}} (x : BitVec n) := x.{scan}.toNat
def next (i join : Nat) (last : Bool) := if last then join+5 else i+{step}
def maskOne := {one}
def answer (b : Bool) := if b then {yes} else {no}

theorem array_size (n k : Nat) :
    saves n k = (decide (n ≥ 2) && decide (sat (k+8) < sat (n * sat (k+1)))) := by rfl
theorem array_lane (n j : Nat) : lane n j = n - 1 - j := by rfl
theorem array_scan {{n : Nat}} (x : BitVec n) : scan x = x.ctz.toNat := by rfl
theorem array_next (i j : Nat) (last : Bool) :
    next i j last = if last then j+5 else i+1 := by rfl
theorem array_decrement : maskOne = 1 := by rfl
theorem array_answer (b : Bool) : answer b = b.toNat := by cases b <;> rfl

#print axioms array_size
#print axioms array_lane
#print axioms array_scan
#print axioms array_next
#print axioms array_decrement
#print axioms array_answer
end Optimizer.Projected.ArraySearch
"""
