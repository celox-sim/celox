"""Read the domain, offset and writeback of IndexedStoreRecoveryPass.

The candidate graph, keys and already matched value are inputs. Check the
mask filter and the origin of the actual arguments to Store and Jump.
The no-helper case is used by the SIR ladder proof.
"""

import re

from typed_rules import blocks, body, check_inputs, find, headers, match, unique, integer_constant


def require(condition, description):
    if not condition:
        raise ValueError(f"unsupported indexed-store {description}")


def from_source(function, one, path):
    file = path.read_text()
    run = one(r"(?ms)^\x20{4}fn\s+run\([^\n]*\{(.*?)^\x20{4}\}", file)
    compact = re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", run))
    require(compact == (
        "ifoptions.four_state||eu.verify_result().is_err(){return;}"
        "letmutplans=find_plans(eu,&self.arrays);"
        "if!plans.is_empty()&&letSome(clear)=super::sir_analysis::proven_clear_registers(eu,options)"
        "{plans.retain(|plan|clear.contains(&plan.selector));}"
        "if!plans.is_empty(){apply_plans(eu,plans);}"), "mask gate")
    stage = function(path, "recognize_stage")
    minimum = one(r"const\s+MIN_PROFITABLE_ELEMENTS:\s+usize\s*=\s*(\d+);", file)
    require("||shape.element_count<MIN_PROFITABLE_ELEMENTS" in stage, "profitability")
    base, test = one(
        r"ifselector_width==0\|\|selector_width>=usize::BITSasusize\|\|selector_type\.is_signed\(\)"
        r"\|\|(\d+)usize\.checked_shl\(selector_widthasu32\)\?(!=|==)shape\.element_count"
        r"\{returnNone;\}", stage)
    bound, op = one(
        r"ifkey(>=|>)shape\.element_count\|\|key\.checked_(mul|add)\(shape\.element_width\)"
        r"\?!=\*static_offset\{returnNone;\}", stage)
    plan = function(path, "plan_complete_chain")
    require("ifchain.len()!=first.shape.element_count{returnNone;}" in plan and
            "stage.static_offset!=stage.key.checked_mul(stage.width)?" in plan and
            "seen.get(stage.key).copied()!=Some(false)" in plan and
            "seen[stage.key]=true;" in plan, "key coverage")
    end = one(
        r"Some\(IndexedStorePlan\{head:first\.decision,template_arm:first\.matched_arm,"
        r"continuation:last\.(next|decision),selector:first\.selector,"
        r"destination:first\.destination,element_width:first\.width,\}\)", plan)
    prepare = function(path, "prepare_plan")
    offset = one(
        r"letsource=mapping\.get\(template_source\)\.copied\(\)\.unwrap_or\(\*template_source\);"
        r"cloned\.push\(SIRInstruction::Store\(plan\.destination,"
        r"SIROffset::Element\{index:plan\.selector,element_width:plan\.element_width,"
        r"bit_offset:(\d+),dynamic_bit_offset:None,\},plan\.element_width,source,"
        r"Vec::new\(\),Vec::new\(\),\)\);Some\(PreparedRewrite\{head:plan\.head,"
        r"continuation:plan\.continuation,instructions:cloned,register_types:new_types,\}\)", prepare)
    apply = function(path, "apply_plans", messages=("a prepared indexed-store head must remain present",))
    require("head.instructions.extend(rewrite.instructions);head.terminator="
            "SIRTerminator::Jump(rewrite.continuation,Vec::new());}"
            "remove_unreachable_blocks(eu);super::pass_vectorize_concat::remove_dead_definitions(eu);"
            "trim_register_types(eu);" in apply, "jump and cleanup")
    return minimum, base, test, bound, op, end, offset


def local(fn, name):
    return unique(re.findall(rf"debug {name} => (_\d+);", fn), name)


def one(fn, pattern):
    return unique(re.findall(pattern, " ".join(fn.split())), pattern)


def mask_gate(text):
    run = unique((h[3:-1] for h in headers(text)
                  if h.startswith("fn pass_indexed_store_recovery::<impl ") and h.endswith(">::run(")),
                 "indexed-store pass")
    check_inputs(text, run, eu="_2", options="_3")
    graph = blocks(text, run)
    start = match(graph["bb0"], "$flag = const false; $four = copy ((*_3).1: bool); "
                  "switchInt(move $four) -> [0: @check, otherwise: @skip];")
    require("verify_result" in graph[start["check"]], "input validation")
    plan = local(body(text, run), "plans")
    require(f"{plan} = find_plans(" in find(graph, "find_plans("), "candidate list")
    gate = match(find(graph, "proven_clear_registers("),
                 "$input = &(*_2); $opt = proven_clear_registers(move $input, copy _3) "
                 "-> [return: @test, unwind: @cleanup];")
    yes = match(graph[gate["test"]], "$tag = discriminant($opt); switchInt(move $tag) "
                "-> [1: @filter, 0: @skip, otherwise: @bad];", opt=gate["opt"])
    arm = graph[yes["filter"]]
    require(f"(({gate['opt']} as Some).0:" in arm and f"= &mut {plan};" in arm and
            "Vec::<IndexedStorePlan>::retain::" in arm and "{ clear: move " in arm,
            "mask filter")
    closure = body(text, run + "::{closure#0}")
    one(closure, r"(_\d+) = &\(\(\*_2\)\.3: celox_sir::RegisterId\); "
        r"_0 = std::collections::HashSet::<celox_sir::RegisterId, [^;]+>"
        r"::contains::<celox_sir::RegisterId>\(copy _\d+, copy \1\) ->")
    require(f"= move {plan};" in find(graph, "apply_plans("), "filtered candidates")


def domain(text):
    fn = body(text, "recognize_stage")
    width, shape, key, original = (local(fn, name) for name in
                                  ("selector_width", "shape", "key", "static_offset"))
    minimum = integer_constant(text, "MIN_PROFITABLE_ELEMENTS")
    one(fn, rf"(_\d+) = copy \({shape}\.1: usize\); _\d+ = Lt\(move \1, const "
        r"optimizer::passes::dataflow::pass_indexed_store_recovery::MIN_PROFITABLE_ELEMENTS\)")
    base = one(fn, rf"(_\d+) = copy {width} as u32 \(IntToInt\); _\d+ = core::num::<impl usize>"
               r"::checked_shl\(const (\d+)_usize, move \1\)")[1]
    test = one(fn, rf"(_\d+) = copy \({shape}\.1: usize\); _\d+ = (Ne|Eq)\(copy _\d+, move \1\)")[1]
    bound = one(fn, rf"(_\d+) = copy \({shape}\.1: usize\); _\d+ = (Ge|Gt)\(copy {key}, move \1\)")[1]
    op = one(fn, rf"(_\d+) = copy \({shape}\.0: usize\); _\d+ = core::num::<impl usize>"
             rf"::checked_(mul|add)\(copy {key}, move \1\)")[1]
    one(fn, rf"(_\d+) = copy \(\*{original}\); _\d+ = Ne\(copy _\d+, move \1\)")
    return minimum, base, {"Ne": "!=", "Eq": "=="}[test], {"Ge": ">=", "Gt": ">"}[bound], op


def from_mir(text):
    mask_gate(text)
    fn = body(text, "plan_complete_chain")
    first, last = local(fn, "first"), local(fn, "last")
    fields = one(fn, rf"(_\d+) = copy \({first}\.0: celox_sir::BlockId\); "
                 rf"(_\d+) = copy \({first}\.1: celox_sir::BlockId\); "
                 rf"(_\d+) = copy \({last}\.([03]): celox_sir::BlockId\); "
                 rf"(_\d+) = copy \({first}\.4: celox_sir::RegisterId\); "
                 rf"(_\d+) = copy \({first}\.6: [^;]+\); (_\d+) = copy \({first}\.8: usize\); "
                 r"_\d+ = IndexedStorePlan \{ head: move \1, template_arm: move \2, "
                 r"continuation: move \3, selector: move \5, destination: move \6, element_width: move \7 \}")
    end = {"3": "next", "0": "decision"}[fields[3]]
    fn = body(text, "prepare_plan")
    check_inputs(text, "prepare_plan", plan="_2")
    source, cloned, original = (local(fn, name) for name in ("source", "cloned", "template_source"))
    one(fn, rf"(_\d+) = copy \(\*{original}\); {source} = Option::<celox_sir::RegisterId>"
        r"::unwrap_or\(move _\d+, move \1\)")
    g = blocks(text, "prepare_plan")
    element = match(find(g, "SIROffset::Element {"),
        "$out = &mut $cloned; $addr = copy (_2.4: celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>); "
        "$index = copy (_2.3: celox_sir::RegisterId); $stride = copy (_2.5: usize); "
        "$dyn = Option::<celox_sir::RegisterId>::None; $offset = celox_sir::SIROffset::Element { "
        "index: move $index, element_width: move $stride, bit_offset: const %bit, dynamic_bit_offset: move $dyn }; "
        "$width = copy (_2.5: usize); $triggers = Vec::<celox_design::TriggerIdWithKind>::new() "
        "-> [return: @sites, unwind: @drop];", cloned=cloned)
    sites = match(g[element["sites"]], "$sites = Vec::<u32>::new() -> [return: @store, unwind: @drop];")
    inst = "celox_sir::SIRInstruction"
    addr = "RegionedAbsoluteAddrBase<StateObjectId>"
    store = match(g[sites["store"]], f"$inst = {inst}::<{addr}>::Store(move $addr, move $offset, "
                  "move $width, copy $source, move $triggers, move $sites); "
                  f"$unused = Vec::<{inst}<{addr}>>::push(move $out, move $inst) "
                  "-> [return: @finish, unwind: @drop];", source=source, sites=sites["sites"],
                  **{k: element[k] for k in ("addr", "offset", "width", "triggers", "out")})
    one(g[store["finish"]], rf"(_\d+) = copy \(_2\.0: celox_sir::BlockId\); "
        rf"(_\d+) = copy \(_2\.2: celox_sir::BlockId\); (_\d+) = move {cloned}; "
        r"_\d+ = move _\d+; _\d+ = PreparedRewrite \{ head: move \1, continuation: move \2, instructions: move \3,")
    g = blocks(text, "apply_plans")
    jump = match(find(g, "Vec::<celox_sir::RegisterId>::new()"),
                 "$cont = copy ($rewrite.1: celox_sir::BlockId); "
                 "$args = Vec::<celox_sir::RegisterId>::new() -> [return: @write, unwind: @drop];")
    one(g[jump["write"]], rf"(_\d+) = Jump\(move {jump['cont']}, move {jump['args']}\)")
    require(all(any(f"{name}(" in line for line in g.values()) for name in
                ("remove_unreachable_blocks", "remove_dead_definitions", "trim_register_types")),
            "cleanup")
    return (*domain(text), end, element["bit"].removesuffix("_usize"))


def emit(rules):
    minimum, base, test, bound, op, end, bit = rules
    rel = "==" if test == "!=" else "!="
    lt = "<" if bound == ">=" else "≤"
    calc = "*" if op == "mul" else "+"
    return f"""
namespace Optimizer.Projected.Indexed

def domain (bits count : Nat) :=
  decide ({minimum} ≤ count) && (({base} <<< bits) {rel} count)

def within (key count : Nat) := decide (key {lt} count)

def lane (key width : Nat) := key {calc} width

def element (key width : Nat) := key * width + {bit}

def continuation (edges : Nat × Nat) := edges.{2 if end == "next" else 1}

theorem indexed_domain (bits count : Nat) :
    domain bits count = (decide (8 ≤ count) && ((1 <<< bits) == count)) := by rfl
theorem indexed_bound (k n : Nat) : within k n = decide (k < n) := by rfl
theorem indexed_lane (k w : Nat) : lane k w = k * w := by rfl
theorem indexed_element (k w : Nat) : element k w = k * w := by rfl
theorem indexed_exit (head next : Nat) : continuation (head,next) = next := by rfl

#print axioms indexed_domain
#print axioms indexed_bound
#print axioms indexed_lane
#print axioms indexed_element
#print axioms indexed_exit
end Optimizer.Projected.Indexed
"""
