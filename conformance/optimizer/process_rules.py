"""Read the complete pass list built for resumable SIR processes."""

import re

from typed_rules import PathReader, blocks, body, check_inputs, headers, unique, declaration

CONSTRUCTORS = {
    "ControlFlowSimplifyPass": ("pass_control_flow_simplify", "control"),
    "DeadCodeEliminationPass": ("pass_dead_code_elimination", "dead"),
}
SWITCH = {"ControlFlowSimplify": "simplify", "Gvn": "gvn"}


def builder_source(_function, one, path):
    method = one(r"(?ms)^\s*pub\(super\)\s+fn\s+process\(&self\)\s*->\s*ExecutionUnitPassManager"
                 r"\s*\{(.*?)^\x20{4}\}", path.read_text())
    method = re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", method))
    pattern = r"ifself\.on\(SirPass::(\w+)\)\{passes\.add_pass\((\w+)\);\}"
    a, x, b, y = one(r"^letmutpasses=self\.manager\(\);" + 2 * pattern + "passes$", method)
    return [(SWITCH[a], CONSTRUCTORS[x][1]), (SWITCH[b], CONSTRUCTORS[y][1])]


def process_name(text):
    name = unique((h[3:-1] for h in headers(text) if re.fullmatch(
        r"fn pipeline::builder::<impl at crates/celox-sir-opt/src/optimizer/pipeline/builder\.rs:"
        r"[0-9: ]+>::process\(", h)), "process pass manager")
    expected = f"fn {name}(_1: &PipelineBuilder<'_>) -> pipeline::pass_manager::ExecutionUnitPassManager {{"
    if body(text, name).splitlines()[0] != expected:
        raise ValueError("unexpected process pass manager signature")
    return name


def builder_mir(text):
    name = process_name(text)
    check_inputs(text, name, self="_1")
    p = PathReader(blocks(text, name))
    p.normal("$passes = PipelineBuilder::<'_>::manager(copy _1)")
    check_inputs(text, name, passes=p.bound["passes"])
    stages = []
    for n in (0, 1):
        cond, branch = f"cond{n}", f"join{n}"
        p.block(f"$_opt = policy::SirPass::%{cond}; "
                f"$flag{n} = PipelineBuilder::<'_>::on(copy _1, move $_opt)"
                " -> [return: @_next, unwind: @cleanup];")
        p.branch(branch, flag=f"flag{n}")
        p.block("$_p = &mut $passes; $_u = pipeline::pass_manager::ExecutionUnitPassManager::add_pass::"
                f"<%module{n}::%pass{n}>(move $_p, const %module{n}::%pass{n})"
                " -> [return: @_next, unwind: @cleanup];")
        p.block(f"goto -> @{branch};")
        module, stage = CONSTRUCTORS[p.bound[f"pass{n}"]]
        if p.bound[f"module{n}"] != module:
            raise ValueError("unexpected process pass constructor")
        stages.append((SWITCH[p.bound[cond]], stage))
        p.at(branch)
    p.block("_0 = move $passes; return;")
    return stages


def builder_code(stages):
    used = {key for key, _ in stages}
    args = " ".join(k if k in used else "_" + k for k in ("simplify", "gvn"))
    code = " ++\n    ".join(f"(if {key} then [.{op}] else [])" for key, op in stages)
    return f"""
namespace Optimizer.Projected

inductive ProcessPass where
  | control
  | dead
  deriving DecidableEq

def processPasses ({args} : Bool) : List ProcessPass :=
  {code}

theorem process_order (simplify gvn : Bool) :
    processPasses simplify gvn =
      (if simplify then [.control] else []) ++ (if gvn then [.dead] else []) := by
  cases simplify <;> cases gvn <;> rfl

#print axioms process_order
end Optimizer.Projected
"""


# Both CFG loops use the same predicate stages. They need the set of
# mask-free registers computed on the unit *after* constant propagation.
STEPS = {
    "simplify_dominated_muxes": "dominated",
    "thread_correlated_case_edges": "thread",
}
FACTS = "letknown_two_state=super::sir_analysis::proven_clear_registers(eu,options);"
CONTROL = "ControlFlowSimplifyPass"
CLEANUP = "PostGvnCfgCleanupPass"


def loop_source(one, path, kind):
    body = one(
        rf"(?ms)^impl\s+ExecutionUnitPass\s+for\s+{kind}\s*\{{(?:(?!^\}}).)*?"
        r"^\x20{4}fn\s+run\(&self,\s+eu:\s+&mut\s+ExecutionUnit<RegionedAbsoluteAddr>,"
        r"\s+options:\s+&PassOptions\)\s*\{(.*?)^\x20{4}\}", path.read_text(),
    )
    code = re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", body))
    start = ("ifeu.blocks.is_empty()||(cfg!(debug_assertions)&&eu.verify_result().is_err()){return;}"
             "letmutchanged=false;loop{")
    main = ("letanalysis=analyze(eu,known_two_state.as_ref(),options.four_state);"
            "letsccp_changed=apply_sccp_rewrites(eu,&analysis,known_two_state.as_ref());"
            "drop(analysis);drop(known_two_state);")
    ops, flags = [], []
    if kind == CONTROL:
        start += FACTS + main
        ops.append("propagate")
        flags.append("sccp_changed")
    tail = ("dominated_mux_changed", "correlated_thread_changed")
    flags.extend(tail)
    pattern = re.escape(start + FACTS)
    for name in tail:
        pattern += rf"let{name}=(\w+)\(eu,known_two_state\.as_ref\(\)\);"
    pattern += "if" + "&&".join("(!?)" + name for name in flags)
    pattern += re.escape("{break;}changed=true;}finish_cfg_rewrites(eu,changed);")
    x, y, *negations = one("^" + pattern + "$", code)
    return ops + [STEPS[x], STEPS[y]], list(map(bool, negations))


def from_source(function, one, builder, sir):
    finish = one(
        r"^fnfinish_cfg_rewrites\(eu:&mutExecutionUnit<RegionedAbsoluteAddr>,changed:bool\)\{"
        r"if(!?)changed\{return;\}remove_unreachable_blocks\(eu\);"
        r"super::pass_vectorize_concat::remove_dead_definitions\(eu\);trim_dead_register_types\(eu\);"
        r"debug_assert_eq!\(eu\.verify_result\(\),Ok\(\(\)\)\);\}$",
        function(sir, "finish_cfg_rewrites"),
    )
    return (builder_source(function, one, builder), loop_source(one, sir, CONTROL),
            loop_source(one, sir, CLEANUP), bool(finish))


def run_name(text, kind):
    return declaration(
        text, r"fn (pass_control_flow_simplify::<impl at crates/celox-sir-opt/src/optimizer/passes/"
        r"control_flow/pass_control_flow_simplify\.rs:[0-9: ]+>::run)"
        rf"\(_1: &pass_control_flow_simplify::{kind}, _2: &mut celox_sir::ExecutionUnit"
        r"<RegionedAbsoluteAddrBase<StateObjectId>>, _3: &policy::PassOptions\) -> \(\) \{",
        kind,
    )


def control_name(text):
    return run_name(text, CONTROL)


def cleanup_name(text):
    return run_name(text, CLEANUP)


SET = "Option<std::collections::HashSet<celox_sir::RegisterId, BuildHasherDefault<FxHasher>>>"
BORROW = SET.replace("Option<", "Option::<") + "::as_ref(move $_ref)"
VERIFY = "celox_sir::verify::<impl celox_sir::ExecutionUnit<RegionedAbsoluteAddrBase<StateObjectId>>>::verify_result"


def run_entry(p, main):
    init = "$drop1 = const false; $drop2 = const false; " if main else ""
    p.normal(init + "$_t = &((*_2).1: std::collections::HashMap<celox_sir::BlockId, "
             "celox_sir::BasicBlock<celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>>, "
             "std::hash::BuildHasherDefault<fxhash::FxHasher>>); "
             "$empty = std::collections::HashMap::<celox_sir::BlockId, celox_sir::BasicBlock<"
             "RegionedAbsoluteAddrBase<StateObjectId>>, BuildHasherDefault<FxHasher>>::is_empty(move $_t)")
    p.branch("_next", "skip", flag="empty")
    p.normal("$_u = &(*_2); $verified = " + VERIFY + "(move $_u)")
    p.call("$_v = &$verified; $invalid = Result::<(), celox_sir::verify::SirVerifyError>::is_err(move $_v)")
    p.branch("valid", flag="invalid")
    p.block("drop($verified) -> [return: @skip, unwind continue];")
    p.at("skip").block("_0 = const (); goto -> @done;")
    p.at("done").block("return;")
    p.at("valid").normal("drop($verified)")
    p.block("$changed = const false; goto -> @again;")
    p.at("again")


def sccp(p):
    p.normal("$_u = &(*_2); $drop1 = const true; $initial = proven_clear_registers(move $_u, copy _3)")
    p.call("$unit = &(*_2); $_ref = &$initial; $known = " + BORROW)
    p.call("$mode = copy ((*_3).1: bool); $analysis = analyze(move $unit, move $known, move $mode)")
    p.call("$drop2 = const true; $a = &$analysis; $_ref = &$initial; $facts = " + BORROW)
    p.call("$sccp = apply_sccp_rewrites(copy _2, copy $a, move $facts)")
    p.call("$drop2 = const false; $_x = move $analysis; $_d = std::mem::drop::<Analysis>(move $_x)")
    p.call("$drop1 = const false; $_x = move $initial; $_d = std::mem::drop::<" + SET + ">(move $_x)")
    p.call("$_u = &(*_2); $recomputed = proven_clear_registers(move $_u, copy _3)")


def loop_mir(text, kind):
    name = run_name(text, kind)
    main = kind == CONTROL
    p = PathReader(blocks(text, name))
    run_entry(p, main)
    ops, flags = [], []
    if main:
        sccp(p)
        ops.append("propagate")
        flags.append("sccp")
    else:
        p.normal("$_u = &(*_2); $recomputed = proven_clear_registers(move $_u, copy _3)")
    for flag in ("dominated", "correlated"):
        p.call("$_ref = &$recomputed; $" + flag + "_facts = " + BORROW)
        p.call("$" + flag + f" = %{flag}_op(copy _2, move $" + flag + "_facts)")
        ops.append(STEPS[p.bound[flag + "_op"]])
        flags.append(flag)
    names = ["dominated_mux_changed", "correlated_thread_changed"]
    if main:
        names.insert(0, "sccp_changed")
    check_inputs(text, name, eu="_2", options="_3", changed=p.bound["changed"],
                 **{key: p.bound[flag] for key, flag in zip(names, flags)})

    # Determine which value of each change flag jumps to the back edge.
    changed = p.bound["changed"]
    p.bound["repeat"] = unique((k for k, v in p.graph.items()
                                if v.startswith(f"{changed} = const true; drop(")), "repeat")
    tests = []
    for flag in flags:
        negative = p.graph[p.label].endswith("otherwise: " + p.bound["repeat"] + "];")
        tests.append(negative)
        targets = "0: @_next, otherwise: @repeat" if negative else "0: @repeat, otherwise: @_next"
        p.block("switchInt(copy $" + flag + f") -> [{targets}];")
    drop = "drop($recomputed)"
    if main:
        p.call(drop)
    else:
        p.normal(drop)
    clear = "$drop2 = const false; $drop1 = const false; " if main else ""
    p.normal(clear + "$_v = copy $changed; $_r = finish_cfg_rewrites(copy _2, move $_v)")
    p.block("_0 = const (); goto -> @done;")
    p.at("repeat")
    back = "$changed = const true; " + drop
    if main:
        p.call(back)
        p.block(clear + "goto -> @again;")
    else:
        p.block(back + " -> [return: @again, unwind continue];")
    return ops, tests


def finish_mir(text):
    name = "finish_cfg_rewrites"
    check_inputs(text, name, eu="_1", changed="_2")
    p = PathReader(blocks(text, name))
    p.block("switchInt(copy _2) -> [0: @zero, otherwise: @one];")
    positive = p.graph[p.bound["zero"]].startswith("_0 = const ();")
    p.at("zero" if positive else "one").block("_0 = const (); goto -> @done;")
    p.at("done").block("return;")
    p.at("one" if positive else "zero").normal("$_v = pass_control_flow_simplify::remove_unreachable_blocks(copy _1)")
    p.normal("$_v = remove_dead_definitions(copy _1)")
    p.normal("$_v = trim_dead_register_types(copy _1)")
    p.normal("$_u = &(*_1); $_v = " + VERIFY + "(move $_u)")
    return positive


def from_mir(text):
    return builder_mir(text), loop_mir(text, CONTROL), loop_mir(text, CLEANUP), finish_mir(text)


def emit(data):
    passes, main, post, finish = data

    def steps(loop):
        return "[" + ", ".join("." + name for name in loop[0]) + "]"

    def changed(loop, flags):
        return " || ".join(("" if positive else "!") + flag for flag, positive in zip(flags, loop[1]))

    return builder_code(passes) + f"""
namespace Optimizer.Projected

inductive CfgAction where
  | propagate
  | dominated
  | thread
  deriving DecidableEq

def cfgOrder (post : Bool) : List CfgAction :=
  if post then {steps(post)} else {steps(main)}

def cfgAgain (post sccp mux thread : Bool) :=
  if post then {changed(post, ["mux", "thread"])} else {changed(main, ["sccp", "mux", "thread"])}

def cfgFinish (changed : Bool) := {"" if finish else "!"}changed

theorem cfg_order (post : Bool) :
    cfgOrder post = (if post then [] else [.propagate]) ++ [.dominated, .thread] := by
  cases post <;> rfl

theorem cfg_again (post sccp mux thread : Bool) :
    cfgAgain post sccp mux thread = ((!post && sccp) || mux || thread) := by
  cases post <;> cases sccp <;> rfl

theorem cfg_finish (changed : Bool) : cfgFinish changed = changed := by rfl

#print axioms cfg_order
#print axioms cfg_again
#print axioms cfg_finish
end Optimizer.Projected
"""
