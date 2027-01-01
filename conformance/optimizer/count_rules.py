"""Extract the ordered bit/constant tests for count recovery.

The recurrence, layout and register assignment are witness data. The
same table supplies the accepted stage order and the resulting operator.
Rust visits a Mux chain backwards from its last definition.
"""

import re

from typed_rules import blocks, body, check_inputs, find, match, unique, integer_constant

PRIORITY = "match_priority_count"
PREFIX = "optimizer::passes::dataflow::pass_loop_idiom::"
TUPLE = "(usize, celox_sir::RegisterId, usize)"


def require(ok, what):
    if not ok:
        raise ValueError(f"unsupported count recovery {what}")


def from_source(function, one, path):
    minimum = one(r"const\s+MIN_CHAIN_LEN:\s+usize\s*=\s*(\d+);", path.read_text())
    budget = function(path, "width_can_represent")
    rel, base = one(r"\{width>=usize::BITSasusize\|\|maximum(<|<=)\((\d+)usize<<width\)\}$",
                    budget)
    code = function(path, PRIORITY)
    require("ifitems.len()<MIN_CHAIN_LEN||items.len()!=width||Some(cursor)!=default_reg||"
            "!width_can_represent(register_map.get(&root)?.width(),width){returnNone;}" in code,
            "sentinel and width")
    arms = one(r"letop=(.+)else\{returnNone;\};Some\(CountReplacement\{root_idx,dst:root,"
               r"op,input:CountInput::Register\(source\),\}\)\}$", code)
    rules = []
    for arm in arms.split("else"):
        hit = re.fullmatch(
            r"ifguarded==Some\((true|false)\)&&items\.iter\(\)\.enumerate\(\)\."
            r"all\(\|\(j,&\(value,_,bit\)\)\|value==(j|width-1-j)&&bit==(j|width-1-j)\)"
            r"\{UnaryOp::(CountLeadingZeros|CountTrailingZeros)\}", arm)
        require(hit, "priority row")
        guard, value, bit, op = hit.groups()
        rules.append((guard == "true", value != "j", bit != "j", op == "CountLeadingZeros"))
    require(len(rules) == 4, "priority table size")
    pop = function(path, "match_popcount")
    require("ifterms.len()<MIN_CHAIN_LEN||!width_can_represent(root_width,terms.len())"
            "{returnNone;}" in pop and pop.endswith(
                "Some(CountReplacement{root_idx,dst:root,op:UnaryOp::PopCount,input,})}"),
            "population")
    run = function(path, "recover_block")
    require("ifletSome(clear)=clear{replacements.retain(|replacement|match&replacement.input{"
            "CountInput::Register(r)=>clear.contains(r),CountInput::Predicates(bits)=>"
            "bits.iter().all(|r|clear.contains(r)),});}" in run and
            "instructions[root_idx]=SIRInstruction::Unary(replacement.dst,replacement.op,source);"
            in run, "mask gate and writeback")
    return minimum, rel, base, rules


def local(fn, name):
    return unique(re.findall(rf"debug {name} => (_\d+);", fn), name)


def check_index(g, code, j):
    # Each side is either j or exactly the checked subtraction (width-1)-j.
    if "SubWithOverflow" not in code:
        return False, code, "copy " + j
    step = match(code,
        '$ref = no_retag copy ((*_1).0: &usize); $w = copy (*$ref); '
        '$x = SubWithOverflow(copy $w, const 1_usize); assert(!move ($x.1: bool), '
        '"attempt to compute `{} - {}`, which would overflow", move $w, const 1_usize) '
        '-> [success: @next, unwind continue];')
    step = match(g[step["next"]],
        '$k = move ($x.0: usize); $a = SubWithOverflow(copy $k, copy $j); '
        'assert(!move ($a.1: bool), "attempt to compute `{} - {}`, which would overflow", '
        'move $k, copy $j) -> [success: @next, unwind continue];', x=step["x"], j=j)
    init, rest = g[step["next"]].split("; ", 1)
    value = match(init, "$v = move ($a.0: usize)", a=step["a"])
    return True, rest, "move " + value["v"]


def indices(text, name, location):
    fn, g = body(text, name), blocks(text, name)
    require(location in fn.splitlines()[0], "iterator closure")
    pieces = g["bb0"].split("; ", 5)
    pair = match("; ".join(pieces[:5]),
        "$j = copy (_2.0: usize); $a = no_retag copy (_2.1: &" + TUPLE + "); "
        "$value = copy ((*$a).0: usize); $b = no_retag copy (_2.1: &" + TUPLE + "); "
        "$bit = copy ((*$b).2: usize)")
    v, code, index = check_index(g, pieces[5], pair["j"])
    test = match(code, "$eq = Eq(copy $v, " + index + "); "
                 "switchInt(move $eq) -> [0: @no, otherwise: @yes];", v=pair["value"])
    end = match(g[test["no"]], "_0 = const false; goto -> @end;")["end"]
    b, code, index = check_index(g, g[test["yes"]], pair["j"])
    match(code, "_0 = Eq(copy $bit, " + index + "); goto -> @end;", bit=pair["bit"], end=end)
    require(g[end] == "return;", "comparison return")
    return v, b


def priority(text):
    fn, g = body(text, PRIORITY), blocks(text, PRIORITY)
    items, guarded, op, width = (local(fn, n) for n in ("items", "guarded", "op", "width"))
    result = []
    succ, finish = None, None
    path = PREFIX + PRIORITY + "::promoted["
    for i in range(4):
        flag = PRIORITY + f"::promoted[{3-i}]"
        promoted = blocks(text, flag, const=True)
        value = match(promoted["bb0"], "$b = Option::<bool>::Some(const %lit); _0 = &$b; return;")
        require(value["lit"] in ("false", "true"), "guard flag")
        key = path + str(3-i) + "]"
        start = find(g, key) if succ is None else g[succ]
        check = match(start, "$g = &$guard; $flag = const " + key + "; "
                      "$eq = <Option<bool> as PartialEq>::eq(move $g, move $flag) "
                      "-> [return: @test, unwind: @_drop];", guard=guarded)
        entry = match(g[check["test"]],
                      "switchInt(move $eq) -> [0: @skip, otherwise: @enter];", eq=check["eq"])
        succ = entry["skip"]
        vec = match(g[entry["enter"]], "$v = &$items; $d = <Vec<" + TUPLE +
                    "> as Deref>::deref(move $v) -> [return: @next, unwind: @_drop];", items=items)
        it = match(g[vec["next"]], "$i = core::slice::<impl [" + TUPLE +
                   "]>::iter(copy $v) -> [return: @next, unwind: @_drop];", v=vec["d"])
        enum = match(g[it["next"]], "$e = <std::slice::Iter<'_, " + TUPLE +
                     "> as Iterator>::enumerate(move $i) -> [return: @next, unwind: @_drop];", i=it["i"])
        call = g[enum["next"]]
        loc = unique(re.findall(r"::all::<(\{closure@[^}]+\})>", call), "all predicate")
        call = call.replace(loc, "PREDICATE")
        begin = "$a = &mut $e; "
        if "{ width:" in call:
            begin += f"$r = &{width}; $cl = PREDICATE {{ width: move $r }}; "
            closure = "move $cl"
        else:
            closure = "const ZeroSized: PREDICATE"
        test = match(call, begin + "$all = <Enumerate<std::slice::Iter<'_, " + TUPLE +
                     ">> as Iterator>::all::<PREDICATE>(move $a, " + closure +
                     ") -> [return: @test, unwind: @_drop];", e=enum["e"])
        passed = match(g[test["test"]], "switchInt(move $all) -> [0: @skip, otherwise: @hit];",
                       all=test["all"], skip=succ)
        pick = match(g[passed["hit"]], "$op = %choice; goto -> @finish;", op=op)
        require(pick["choice"] in ("CountLeadingZeros", "CountTrailingZeros"), "count op")
        require(finish is None or finish == pick["finish"], "common return")
        finish = pick["finish"]
        value_order, bit_order = indices(text, PRIORITY + f"::{{closure#{i+1}}}", loc)
        result.append((value["lit"] == "true", value_order, bit_order, pick["choice"] == "CountLeadingZeros"))
    require(g[succ].startswith("_0 = Option::<CountReplacement>::None;"), "failed match")
    match(g[finish], "$v = copy $op; $reg = CountInput::Register(copy $src); "
          "$r = CountReplacement { root_idx: copy _4, dst: copy _5, op: move $v, input: move $reg }; "
          "_0 = Option::<CountReplacement>::Some(move $r); drop($items) "
          "-> [return: @done, unwind continue];", items=items, op=op)
    return result


def from_mir(text):
    budget = blocks(text, "width_can_represent")
    check_inputs(text, "width_can_represent", width="_1", maximum="_2")
    branch = match(budget["bb0"], "$n = const core::num::<impl usize>::BITS as usize (IntToInt); "
                   "$wide = Ge(copy _1, move $n); switchInt(move $wide) -> [0: @small, otherwise: @ok];")
    end = match(budget[branch["ok"]], "_0 = const true; goto -> @done;")["done"]
    small = match(budget[branch["small"]],
                  '$ok = Lt(copy _1, const 64_usize); assert(move $ok, '
                  '"attempt to shift left by `{}`, which would overflow", copy _1) '
                  '-> [success: @test, unwind continue];')
    final = match(budget[small["test"]], "$max = Shl(const %base, copy _1); "
                  "_0 = %op(copy _2, move $max); goto -> @done;", done=end)
    require(budget[end] == "return;", "width return")
    min_len = integer_constant(text, "MIN_CHAIN_LEN")
    for fn in ("match_popcount", PRIORITY):
        check_inputs(text, fn, root_idx="_4", root="_5")
        g = blocks(text, fn)
        match(find(g, PREFIX + "MIN_CHAIN_LEN"), "$short = Lt(move $len, const " + PREFIX +
              "MIN_CHAIN_LEN); switchInt(move $short) -> [0: @next, otherwise: @reject];")
        find(g, " = width_can_represent(")
    pop = find(blocks(text, "match_popcount"), " = PopCount;")
    require(re.search(r"(_\d+) = PopCount; _\d+ = CountReplacement \{ root_idx: copy _4, "
                      r"dst: copy _5, op: move \1, input: copy _\d+ \}", pop), "popcount")
    reg = find(blocks(text, "recover_block::{closure#0}"), "as Register)")
    require(re.search(r"(_\d+) = &\(\(\(\*_\d+\) as Register\)\.0: celox_sir::RegisterId\); "
                      r"(_\d+) = no_retag copy [^;]+; _0 = [^;]+::contains::<celox_sir::RegisterId>"
                      r"\(copy \2, copy \1\)", reg), "mask filter")
    recover = blocks(text, "recover_block")
    find(recover, "Vec::<CountReplacement>::retain")
    out = find(recover, ">::Unary(")
    require(re.search(r"(_\d+) = copy \((_\d+)\.1: celox_sir::RegisterId\); "
                      r"(_\d+) = copy \(\2\.2: celox_design::UnaryOp\); (_\d+) = copy _\d+; "
                      r"(_\d+) = const true; _\d+ = [^;]+>::Unary\(move \1, move \3, move \4\)", out),
            "unary fields")
    return min_len, {"Lt": "<", "Le": "<="}[final["op"]], final["base"].removesuffix("_usize"), priority(text)


def emit(rules):
    minimum, rel, base, arms = rules
    cmp = "≤" if rel == "<=" else "<"
    rows = ",\n    ".join("(" + ",".join(str(v).lower() for v in arm) + ")" for arm in arms)
    return f"""
namespace Optimizer.Projected.Counts

def enough (n : Nat) := decide (n ≥ {minimum})

def fits (k n : Nat) :=
  decide (k ≥ 64) || decide (n {cmp} ({base} <<< k))

-- Tests run in order from the outermost Mux toward the sentinel.
-- Fields indicate an accumulator guard, reversed value index,
-- reversed source bit index, and whether the count starts at the most significant bit.
def rows : List (Bool × Bool × Bool × Bool) :=
  [{rows}]

theorem count_minimum (n : Nat) : enough n = decide (n ≥ 4) := by rfl
theorem count_width (k n : Nat) :
    fits k n = (decide (k ≥ 64) || decide (n < (1 <<< k))) := by rfl
theorem count_rows : rows =
    [(true,true,false,true),(true,true,true,false),
     (false,false,true,true),(false,false,false,false)] := by rfl

#print axioms count_minimum
#print axioms count_width
#print axioms count_rows
end Optimizer.Projected.Counts
"""
