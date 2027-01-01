"""Project arm selection for guarded joins and direct sparse switches.

The input is an already matched group of outputs or an ordered list of
single-key Mux stages. Block and register numbers are alpha-renamed in
the proof. Selection of a region and sinking or cloning its producers
are outside this reader.
"""

import re

from typed_rules import blocks, body, check_inputs, find, match, unique


def require(ok, reason):
    if not ok:
        raise ValueError(f"unsupported dispatch {reason}")


def from_source(function, one, guarded, sparse):
    apply = function(guarded, "apply_same_predicate_plan",
                     messages=("planned same-predicate block must remain present",))
    arms = one(
        r"let\(true_instructions,true_arguments\)="
        r"build_same_predicate_arm\(eu,&original,&plan,(true|false),reg_counter\);"
        r"let\(false_instructions,false_arguments\)="
        r"build_same_predicate_arm\(eu,&original,&plan,(true|false),reg_counter\);"
        r"letbranch_condition=normalize_branch_condition\(&muteu\.register_map,"
        r"&muthead_instructions,plan\.condition,reg_counter,\);", apply)
    branch = one(
        r"terminator:SIRTerminator::Branch\{cond:branch_condition,"
        r"true_block:\((true|false)_id,Vec::new\(\)\),"
        r"false_block:\((true|false)_id,Vec::new\(\)\),\},", apply)
    for side in ("true", "false"):
        require(f"eu.blocks.insert({side}_id,BasicBlock{{id:{side}_id,params:Vec::new(),"
                f"instructions:{side}_instructions,terminator:SIRTerminator::Jump(merge_id,"
                f"{side}_arguments),}},);" in apply, "join edge")
    require("eu.blocks.insert(merge_id,BasicBlock{id:merge_id,params:plan.live_outs,"
            "instructions:merge_instructions,terminator:original.terminator,},);" in apply,
            "live outputs")
    chain = function(sparse, "recognize_sparse_case_chain")
    stage = one(
        r"stages\.push\(CaseStage\{mux_index,keys:condition\.keys,value:\*(true|false)_value,\}\);"
        r"cursor=\*(true|false)_value;", chain)
    require("forstagein&stages{forkeyin&stage.keys{effective.entry(key.clone()).or_insert(stage.value);}}"
            in chain, "priority")
    require("arm_by_value.insert(cursor,0usize);" in chain, "fallback arm")
    omit = one(r"ifarm(!=|==)0\{cases\.push\(\(key\.clone\(\),arm\)\);\}", chain)
    limit, factor, full = one(
        r"letdirect_switch=selector_width<=(\d+);letmutreachable=HashSet::default\(\);"
        r"ifdirect_switch\{letdomain_size=(\d+)usize\.checked_shl\(selector_widthasu32\)\?;"
        r"ifcases\.len\(\)(<=|<)domain_size\{reachable\.insert\(0\);\}", chain)
    apply = function(sparse, "apply_sparse_case_plan", messages=(
        "sparse case plan must reference an existing block",
        "a direct sparse dispatch has at least two cases",
        "non-empty boundary tree must have a decision root"))
    require("ifplan.direct_switch{letdefault_arm=ifarm_blocks.contains_key(&0){0}else{"
            "plan.cases.first().map(|(_,arm)|*arm)" in apply and
            "SIRTerminator::Switch{selector:plan.selector,cases:plan.cases.iter().map(|(value,arm)|"
            "SIRSwitchCase{value:value.clone(),target:arm_blocks[arm],}).collect(),"
            "default:arm_blocks[&default_arm],}" in apply, "switch")
    return *arms, *branch, *stage, omit, limit, factor, full


def local(fn, name):
    return unique(re.findall(rf"debug {name} => (_\d+);", fn), name)


def field(code, pattern):
    return unique(re.findall(pattern, code), pattern)


def guarded_edges(text):
    name = "apply_same_predicate_plan"
    check_inputs(text, name, eu="_1", plan="_2", true_id="_3", false_id="_4",
                 merge_id="_5", reg_counter="_6")
    fn, g = body(text, name), blocks(text, name)
    orig = local(fn, "original")
    a = unique(
        (b for b in g.values() if " = build_same_predicate_arm(" in b
         and "RegisterId>" not in b), "first cofactor")
    call = (rf"(_\d+) = &{orig}; (_\d+) = &_2; (_\d+) = build_same_predicate_arm\(copy _1, "
            r"copy \1, copy \2, const (true|false), copy _6\) -> \[return: (bb\d+),")
    arms = []
    for side in ("true", "false"):
        _, _, pair, polarity, succ = field(a, call)
        arms.append(polarity)
        a = g[succ]
        inst, args = (local(fn, side + "_" + part) for part in ("instructions", "arguments"))
        field(a, rf"{inst} = move \({pair}\.0: [^;]+\); _\d+ = const true; "
                 rf"{args} = move \({pair}\.1: std::vec::Vec<celox_sir::RegisterId>\);")
        bid = {"true": "_3", "false": "_4"}[side]
        jump = find(g, " = move " + args + ";")
        field(jump, rf"(_\d+) = move {inst}; _\d+ = const false; (_\d+) = move {args}; "
                    rf"(_\d+) = Jump\(copy _5, move \2\); _\d+ = celox_sir::BasicBlock::<[^;]+ "
                    rf"\{{ id: copy {bid}, params: move _\d+, instructions: move \1, terminator: move \3 \}};")
    cond = local(fn, "branch_condition")
    first = field(a, rf"(_\d+) = copy \(_2\.3: celox_sir::RegisterId\); {cond} = "
                     rf"shared::normalize_branch_condition::<[^;]+>\(copy _\d+, copy _\d+, move \1, copy _6\)"
                     r" -> \[return: (bb\d+),")[1]
    vec = r"Vec::<celox_sir::RegisterId>::new\(\) -> \[return: (bb\d+),"
    v, second = field(g[first], r"(_\d+) = " + vec)
    yes, left, v, third = field(g[second], rf"(_\d+) = \(copy (_[34]), move {v}\); (_\d+) = " + vec)
    right = field(g[third], rf"(_\d+) = \(copy (_[34]), move {v}\); _\d+ = Branch \{{ cond: copy {cond}, "
                            rf"true_block: move {yes}, false_block: move \1 \}};")[1]
    return *arms, *("true" if a == "_3" else "false" for a in (left, right))


def from_mir(text):
    arms = guarded_edges(text)
    name = "recognize_sparse_case_chain"
    fn, g = body(text, name), blocks(text, name)
    cursor, stages, cases, direct, bits = (local(fn, n) for n in
        ("cursor", "stages", "cases", "direct_switch", "selector_width"))
    choices = {local(fn, n + "_value"): n for n in ("true", "false")}
    b = find(g, " = CaseStage {")
    value, succ = field(b,
        rf"_\d+ = &mut {stages}; _\d+ = const false; (_\d+) = move \(_\d+\.1: [^;]+\); "
        r"(_\d+) = copy \(\*(_\d+)\); (_\d+) = CaseStage \{ mux_index: copy _\d+, "
        r"keys: move \1, value: move \2 \}; _\d+ = Vec::<CaseStage>::push"
        r"\(move _\d+, move \4\) -> \[return: (bb\d+),")[2::2]
    carry = field(g[succ], rf"(_\d+) = copy \(\*(_\d+)\); {cursor} = move \1;")[1]
    stage = local(fn, "stage")
    entry = find(g, "celox_sir::RegisterId>::entry(")
    pair = match(entry, "$e = std::collections::BTreeMap::<num_bigint::BigUint, celox_sir::RegisterId>"
                 "::entry(move $map, move $key) -> [return: @insert, unwind: @_drop];")
    field(g[pair["insert"]], rf"(_\d+) = copy \(\(\*{stage}\)\.2: celox_sir::RegisterId\); "
          rf"_\d+ = [^;]+::or_insert\(move {pair['e']}, move \1\)")
    arm = local(fn, "arm")
    op, _, pushed = field(find(g, f"{arm} = copy (*"),
        rf"(_\d+) = (Ne|Eq)\(copy {arm}, const 0_usize\); switchInt\(move \1\) -> "
        r"\[0: (bb\d+), otherwise: (bb\d+)\];")[1:]
    nxt = field(g[pushed], rf"_\d+ = &mut {cases}; (_\d+) = [^;]+::clone\(copy _\d+\) -> \[return: (bb\d+),")
    field(g[nxt[1]], rf"(_\d+) = \(move {nxt[0]}, copy {arm}\); _\d+ = [^;]+::push\(move _\d+, move \1\)")
    limit, test = field(find(g, f"{direct} = Le("),
                        rf"{direct} = Le\(copy {bits}, const (\d+)_usize\); [^;]+ -> \[return: (bb\d+),")
    domain = field(g[test], rf"switchInt\(copy {direct}\) -> \[0: bb\d+, otherwise: (bb\d+)\];")
    factor = field(g[domain], rf"(_\d+) = copy {bits} as u32 \(IntToInt\); _\d+ = "
                   r"core::num::<impl usize>::checked_shl\(const (\d+)_usize, move \1\)")[1]
    size = local(fn, "domain_size")
    count, cmp = field(find(g, f"{size} = copy (("),
        rf"(_\d+) = &{cases}; (_\d+) = [^;]+::len\(move \1\) -> \[return: (bb\d+),")[1:]
    full, insert = field(g[cmp], rf"(_\d+) = (Lt|Le)\(move {count}, copy {size}\); "
                         r"switchInt\(move \1\) -> \[0: bb\d+, otherwise: (bb\d+)\];")[1:]
    field(g[insert], r"::insert\(move _\d+, const 0_usize\)")
    field(find(g, " = SparseCasePlan {"), rf"direct_switch: copy {direct},")
    verify_switch(text)
    return (*arms, choices[value], choices[carry], {"Eq": "==", "Ne": "!="}[op],
            limit, factor, {"Lt": "<", "Le": "<="}[full])


def verify_switch(text):
    g = blocks(text, "apply_sparse_case_plan")
    selected = field(" ".join(g.values()),
        r"(_\d+) = copy \(_2\.3: celox_sir::RegisterId\); _\d+ = &\(_2\.6: ")
    row = find(g, " = Switch {")
    field(row, rf"(_\d+) = copy \(\*(_\d+)\); _\d+ = Switch \{{ selector: move {selected}, "
               r"cases: move _\d+, default: move \1 \};")


def emit(rules):
    left, right, yes, no, take, rest, omit, limit, base, full = rules
    arm = {"true": "v.1", "false": "v.2"}
    cmp = "≤" if full == "<=" else "<"
    return f"""
namespace Optimizer.Projected.Routes

def cofactor (edge : Bool) := if edge then {left} else {right}
def branch (edge : Bool) := if edge then {yes} else {no}
def stage (v : Nat × Nat) := ({arm[take]}, {arm[rest]})
def emitCase (arm base : Nat) := arm {omit} base
def direct (bits : Nat) := decide (bits ≤ {limit})
def domainSize (bits : Nat) := {base} <<< bits
def keepDefault (cases size : Nat) := decide (cases {cmp} size)

theorem region_arms (edge : Bool) : cofactor edge = edge := by cases edge <;> rfl
theorem region_targets (edge : Bool) : branch edge = edge := by cases edge <;> rfl
theorem case_stage (a b : Nat) : stage (a,b) = (a,b) := by rfl
theorem case_omit (a b : Nat) : emitCase a b = (a != b) := by rfl
theorem case_limit (n : Nat) : direct n = decide (n ≤ 8) := by rfl
theorem case_domain (n : Nat) : domainSize n = (1 <<< n) := by rfl
theorem case_default (n m : Nat) : keepDefault n m = decide (n < m) := by rfl

#print axioms region_arms
#print axioms region_targets
#print axioms case_stage
#print axioms case_omit
#print axioms case_limit
#print axioms case_domain
#print axioms case_default
end Optimizer.Projected.Routes
"""
