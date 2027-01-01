"""Project the EU builder's ordered guard and constructor sequences.

The two readers work before inlining the common helpers. Keep the two
after-GVN continuations and the option that suppresses a final schedule
in the emitted program. Width tables and the underlying state layout are
parameters of the modeled passes.
"""

import re

from process_rules import process_name
from typed_rules import blocks, check_inputs, match, unique

INITIAL = "add_initial_simplification"
IF_CONV = "add_if_conversion"
MEMORY = "add_memory_lowering"
PACKED = "add_packed_recovery"
HELPERS = (INITIAL, IF_CONV, MEMORY, PACKED)
ENTRIES = ("fused_ff", "fused_comb_ff", "fused_comb_ff_late", "fused_ff_post",
           "eval_only", "apply_only", "function", "combinational")
WITH_CONTEXT = (INITIAL, PACKED, "fused_ff", "fused_comb_ff", "fused_comb_ff_late", "eval_only", "combinational")
NAMES = HELPERS + ENTRIES
PLAIN = {
    "StoreLoadForwarding": "forward",
    "PartialForward": "partialForward",
    "ControlFlowSimplify": "control",
    "Gvn": "gvn",
    "XorChainFolding": "parity",
    "HoistCommonBranchLoads": "hoist",
    "BitExtractPeephole": "extract",
    "SplitWideCommits": "splitCommits",
    "GuardedRegionSinking": "sinkRegion",
    "BranchifyMux": "branchify",
    "LoopIdiom": "loopIdiom",
    "EliminateDeadWorkingStores": "deadWorking",
    "Reschedule": "schedule",
    "CommitSinking": "sinkCommit",
}
CONTEXTUAL = {
    "IndexedStoreRecovery": "indexed",
    "MaskedArrayAny": "arrayAny",
    "CircularPriority": "circular",
}
SPECIAL = {
    "ConcatFolding": "concat",
    "OptimizeBlocks": "blocks",
    "CoalesceStores": "coalesce",
    "VectorizeConcat": "vectorize",
    "SparseCaseDispatch": "dispatch",
    "SplitCoalescedStores": "splitStores",
    "IfConversion": "diamond",
}
FLAGS = {**PLAIN, **CONTEXTUAL, **SPECIAL}
SIMPLE = {**PLAIN, "PostGvnCfgCleanup": "cleanup", "DeadCodeElimination": "dead"}
AFTER = {"PostCleanup": "true", "Simplify": "false"}
IF_KIND = {"GuardedSelect": "guarded", "General": "diamond"}


def constructor(name):
    module = "ControlFlowSimplify" if name == "PostGvnCfgCleanup" else name
    snake = re.sub(r"(?<!^)([A-Z])", r"_\1", module).lower()
    return "pass_" + snake + "::" + name + "Pass"


def source_body(path, name):
    text = unique(re.findall(
        r"(?ms)^    (?:pub\(super\) )?fn " + name + r"\([^{}]*\{(.*?)^    \}", path.read_text()), name)
    code = re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", text))
    if name in ENTRIES:
        code = unique(re.findall(r"^letmutpasses=self\.manager\(\);(.*)passes$", code), name)
    return code


def source_pass(code):
    variants = {
        "ConcatFoldingPass::new(Arc::clone(&self.unpacked_element_widths),self.max_native_memory_width,)": "concat",
        "VectorizeConcatPass::new(Arc::clone(&self.unpacked_element_widths,))": "vectorize",
        "SparseCaseDispatchPass::new(program.layout_requirements.state_aliases(),)": "dispatch",
        "CoalesceStoresPass{element_widths:Arc::clone(&self.element_widths),"
        "max_store_width:self.max_native_memory_width,}": "coalesce",
        "SplitCoalescedStoresPass{max_store_width:self.max_native_memory_width,}": "splitStores",
    }
    variants.update({key + "Pass": value for key, value in SIMPLE.items()})
    variants.update({key + "Pass::for_program(program)": value for key, value in CONTEXTUAL.items()})
    variants.update({"IfConversionPass::" + key: value for key, value in IF_KIND.items()})
    if code in variants:
        return variants[code]
    prefix, end = "OptimizeBlocksPass{skip_final_schedule", ",element_widths:Arc::clone(&self.element_widths),}"
    if code.startswith(prefix) and code.endswith(end):
        flag = code[len(prefix):-len(end)]
        if flag in ("", ":false", ":true"):
            return "blocks " + (flag[1:] or "skip")
        option = unique(re.findall(r"^:self\.on\(SirPass::(\w+)\)$", flag), "block schedule flag")
        return "blocks (on ." + FLAGS[option] + ")"
    raise ValueError(f"unknown pass {code}")


def source_actions(path, name):
    code = source_body(path, name)

    def read(pc, cond):
        steps = []
        while pc < len(code):
            if code[pc] == "}":
                if not cond:
                    raise ValueError("unexpected end of builder")
                return steps, pc + 1
            if gate := re.compile(r"if(?:(partial_forwarding|indexed_store_recovery)&&)?"
                                  r"self\.on\(SirPass::(\w+)\)\{").match(code, pc):
                extra = {"partial_forwarding": ["allowPartial"], "indexed_store_recovery": ["recover"], None: []}
                branch, pc = read(gate.end(), cond + extra[gate[1]] + ["on ." + FLAGS[gate[2]]])
                steps.extend(branch)
                continue
            tail = code[pc:]
            if arm := re.match(r"matchafter_gvn\{AfterGvn::PostCleanup=>passes\.add_pass\((\w+)\),"
                               r"AfterGvn::Simplify=>passes\.add_pass\((\w+)\),\}", tail):
                action = "after " + source_pass(arm[1]) + " " + source_pass(arm[2])
                pc += arm.end()
            else:
                action, _, _rest = tail.partition(";")
                pc += len(action) + 1
                if action.startswith("passes.add_pass(") and action.endswith(")"):
                    action = source_pass(action[16:-1])
                elif action == "self.add_if_conversion(&mutpasses)":
                    action = "ifConversion on"
                elif action == "self.add_packed_recovery(&mutpasses,program)":
                    action = "packedRecovery on"
                elif call := re.fullmatch(r"self\.add_initial_simplification\(&mutpasses,program,"
                                          r"(true|false),(true|false),AfterGvn::(\w+)\)", action):
                    action = f"initial on {call[1]} {call[2]} {AFTER[call[3]]}"
                elif call := re.fullmatch(r"self\.add_memory_lowering\(&mutpasses,self\.on\(SirPass::(\w+)\)\)", action):
                    action = f"memoryLowering on (on .{FLAGS[call[1]]})"
                else:
                    raise ValueError(f"unrecognized builder statement {action}")
            steps.append((cond, action))
        if cond or pc != len(code):
            raise ValueError(f"incomplete builder {name}")
        return steps, pc

    return read(0, [])[0]


def from_source(_function, one, path):
    one(r"enum\s+AfterGvn\s*\{\s*PostCleanup,\s*Simplify,\s*\}", path.read_text())
    return {name: source_actions(path, name) for name in NAMES}


BUILDER = "PipelineBuilder::<'_>::"
ADD = "pipeline::pass_manager::ExecutionUnitPassManager::add_pass::<"
RETURN = " -> [return: @next, unwind continue];"
CLEANUP = " -> [return: @next, unwind: @unwind];"
OPTION = "$flag = policy::SirPass::%kind; $test = " + BUILDER + "on(copy _1, move $flag)"


def clone_widths(index, address):
    full = f"celox_design::{address}Base<celox_design::StateObjectId>"
    short = f"{address}Base<StateObjectId>"
    arc = "std::sync::Arc<std::collections::HashMap<"
    return (f"$in = &((*_1).{index}: {arc}{full}, usize, std::hash::BuildHasherDefault<fxhash::FxHasher>>>); "
            f"$widths = <{arc}{short}, usize, BuildHasherDefault<FxHasher>>> as Clone>::clone(copy $in)")


def method(name):
    return lambda text: process_name(text).removesuffix("process") + name


class Builder:
    """Read well-nested normal edges. Every guarded arm must rejoin the skip edge."""

    def __init__(self, text, name):
        qualified = method(name)(text)
        self.graph = blocks(text, qualified)
        self.name = name
        self.used = set()
        self.helper = name in HELPERS
        self.edge = RETURN if self.helper else CLEANUP
        debug = {"self": "_1"}
        if name in WITH_CONTEXT:
            debug["program"] = "_3" if self.helper else "_2"
        if name == INITIAL:
            debug.update(partial_forwarding="_4", indexed_store_recovery="_5", after_gvn="_6")
        if name == MEMORY:
            debug.update(skip_final_schedule="_3")
        self.program = debug.get("program")
        if self.helper:
            self.start, self.manager = "bb0", "_2"
        else:
            begin = match(self.graph["bb0"], "$m = " + BUILDER + "manager(copy _1)" + RETURN)
            self.start, self.manager = begin["next"], begin["m"]
        check_inputs(text, qualified, passes=self.manager, **debug)

    def follow(self, pc):
        """Only skip empty edges and assignments to unit temporaries."""
        seen = set()
        while pc not in seen:
            seen.add(pc)
            jump = re.fullmatch(r"(?:_\d+ = const \(\); )?goto -> (bb\d+);", self.graph[pc])
            if not jump:
                return pc
            pc = jump[1]
        raise ValueError("unexpected cycle in builder")

    def match_pass(self, code, kind, arg, manager, **bounds):
        return match(code, f"$added = {ADD}{constructor(kind)}>({manager}, {arg})" + self.edge, **bounds)

    def simple(self, code, manager):
        kind = unique(re.findall(r"::add_pass::<\w+::(\w+)Pass>", code), "pass type")
        self_call = self.match_pass(code, kind, "const " + constructor(kind), manager)
        return SIMPLE[kind], self_call["next"]

    def helper_call(self, code, ref):
        if self.helper:
            raise ValueError("recursive builder helper")
        if "::add_if_conversion(" in code:
            call = match(code, "$x = " + BUILDER + IF_CONV + "(copy _1, copy $ptr)" + self.edge, ptr=ref)
            return "ifConversion on", call["next"]
        if "::add_packed_recovery(" in code:
            call = match(code, "$x = " + BUILDER + PACKED + "(copy _1, copy $ptr, copy $p)" + self.edge,
                         ptr=ref, p=self.program)
            return "packedRecovery on", call["next"]
        call = match(code, "$v = AfterGvn::%kind; $x = " + BUILDER + INITIAL +
                     "(copy _1, copy $ptr, copy $p, const %a, const %b, move $v)" + self.edge,
                     ptr=ref, p=self.program)
        return f'initial on {call["a"]} {call["b"]} {AFTER[call["kind"]]}', call["next"]

    def packed(self, code, manager):
        alias = match(code, "$r = no_retag copy ((*_2).3: &mut celox_state_layout::LayoutRequirements<"
                      "celox_design::AbsoluteAddrBase<celox_design::StateObjectId>>); $p = &(*$r); "
                      "$a = LayoutRequirements::<AbsoluteAddrBase<StateObjectId>>::state_aliases(move $p)" + self.edge)
        ctor = constructor("SparseCaseDispatch")
        new = match(self.graph[alias["next"]], f"$v = {ctor}::new(copy $a)" + self.edge, a=alias["a"])
        add = self.match_pass(self.graph[new["next"]], "SparseCaseDispatch", "move $v", manager, v=new["v"])
        return "dispatch", add["next"]

    def with_widths(self, code, manager):
        start = match(code, clone_widths(1, "AbsoluteAddr") + self.edge)
        code = self.graph[start["next"]]
        if "::ConcatFoldingPass::new(" in code:
            kind = "ConcatFolding"
            fields = "$n = copy ((*_1).3: usize); $v = " + constructor(kind) + "::new(move $w, move $n)"
        else:
            kind = "VectorizeConcat"
            fields = "$v = " + constructor(kind) + "::new(move $w)"
        new = match(code, fields + self.edge, w=start["widths"])
        added = self.match_pass(self.graph[new["next"]], kind, "move $v", manager, v=new["v"])
        return SPECIAL[kind], added["next"]

    def memory(self, code, manager, skip):
        widths = {}
        if "::SplitCoalescedStoresPass" in code:
            kind = "SplitCoalescedStores"
            fields = "$n = copy ((*_1).3: usize); $v = " + constructor(kind) + " { max_store_width: move $n }; "
            step = "splitStores"
        else:
            view = match(code, clone_widths(2, "RegionedAbsoluteAddr") + self.edge)
            code = self.graph[view["next"]]
            widths["w"] = view["widths"]
            if "::CoalesceStoresPass" in code:
                kind = "CoalesceStores"
                fields = ("$n = copy ((*_1).3: usize); $v = " + constructor(kind) +
                          " { element_widths: move $w, max_store_width: move $n }; ")
                step = "coalesce"
            else:
                kind = "OptimizeBlocks"
                if skip is None:
                    if self.name == MEMORY:
                        flag, arg = "copy _3", "skip"
                    else:
                        arg = unique(re.findall(r"skip_final_schedule: const (true|false)", code), "schedule option")
                        flag = "const " + arg
                else:
                    flag, arg = "move " + skip["test"], "(on ." + FLAGS[skip["kind"]] + ")"
                fields = ("$v = " + constructor(kind) + " { skip_final_schedule: " + flag + ", element_widths: move $w }; ")
                step = "blocks " + arg
        if kind != "OptimizeBlocks" and skip is not None:
            raise ValueError("unused schedule option")
        call = match(code, fields + f"$x = {ADD}{constructor(kind)}>({manager}, move $v)" + self.edge, **widths)
        return step, call["next"]


    def add(self, code):
        if self.helper:
            manager = "copy _2"
        else:
            ptr, code = code.split("; ", 1)
            ref = match(ptr, "$p = &mut $m", m=self.manager)["p"]
            manager = "move " + ref
            if any("::" + name + "(" in code for name in (INITIAL, IF_CONV, PACKED)):
                return self.helper_call(code, ref)
            if "policy::SirPass::" in code:
                skip = match(code, OPTION + self.edge)
                code = self.graph[skip["next"]]
                if "::add_memory_lowering(" in code:
                    call = match(code, "$v = " + BUILDER + MEMORY + "(copy _1, copy $p, move $flag)" + self.edge,
                                 p=ref, flag=skip["test"])
                    return "memoryLowering on (on ." + FLAGS[skip["kind"]] + ")", call["next"]
                return self.memory(code, manager, skip)
        if "::for_program(" in code:
            kind = unique(re.findall(r"::(\w+)Pass::for_program\(", code), "context constructor")
            new = match(code, "$v = " + constructor(kind) + "::for_program(copy $p)" + self.edge, p=self.program)
            add = self.match_pass(self.graph[new["next"]], kind, "move $v", manager, v=new["v"])
            return CONTEXTUAL[kind], add["next"]
        if "::state_aliases(" in code:
            return self.packed(code, manager)
        if "::IfConversionPass::" in code:
            ctor = constructor("IfConversion")
            call = match(code, f"$v = {ctor}::%which; $x = {ADD}{ctor}>({manager}, move $v)" + self.edge)
            return IF_KIND[call["which"]], call["next"]
        if "((*_1).1:" in code:
            return self.with_widths(code, manager)
        if "((*_1).2:" in code or "::SplitCoalescedStoresPass" in code:
            return self.memory(code, manager, None)
        return self.simple(code, manager)

    def after(self, code):
        choice = match(code, "$x = discriminant(_6); switchInt(move $x) -> [0: @post, 1: @full, otherwise: @bad];")
        match(self.graph[choice["bad"]], "unreachable;")
        post, a = self.simple(self.graph[choice["post"]], "copy _2")
        full, b = self.simple(self.graph[choice["full"]], "copy _2")
        if self.follow(a) != self.follow(b):
            raise ValueError("after-GVN arms do not rejoin")
        return f"after {post} {full}", a

    def sequence(self, pc, stop=None, cond=None):
        steps = []
        cond = [] if cond is None else cond
        pc = self.follow(pc)
        while pc != stop:
            if pc in self.used:
                raise ValueError("unexpected builder cycle or shared arm")
            self.used.add(pc)
            code = self.graph[pc]
            if code.endswith("return;"):
                if stop is not None:
                    raise ValueError("early exit in guarded pass list")
                match(code, "return;" if self.helper else "_0 = move $m; return;", m=self.manager)
                break
            if "discriminant(_6)" in code and self.name == INITIAL:
                action, pc = self.after(code)
                steps.append((cond, action))
            elif code.startswith("switchInt(copy ") and self.name == INITIAL:
                edge = match(code, "switchInt(copy $src) -> [0: @skip, otherwise: @yes];")
                pc = self.follow(edge["skip"])
                test = {"_4": "allowPartial", "_5": "recover"}[edge["src"]]
                steps.extend(self.sequence(edge["yes"], pc, cond + [test]))
            elif re.match(r"_\d+ = policy::SirPass::", code):
                gate = match(code, OPTION + self.edge)
                edge = match(self.graph[gate["next"]], "switchInt(move $b) -> [0: @skip, otherwise: @yes];",
                             b=gate["test"])
                pc = self.follow(edge["skip"])
                test = "on ." + FLAGS[gate["kind"]]
                steps.extend(self.sequence(edge["yes"], pc, cond + [test]))
            else:
                action, pc = self.add(code)
                steps.append((cond, action))
            pc = self.follow(pc)
        return steps


def from_mir(text):
    result = {}
    for name in NAMES:
        b = Builder(text, name)
        result[name] = b.sequence(b.start)
    return result


# Independent specifications of the order, option dependencies and mode
# arguments. In particular, disabling branchification drops the second
# region pass, and the GVN cleanups are never unconditional.
EXPECTED = {
    INITIAL: """choose (on .forward) .forward ++
    choose (on .forward && allowPartial && on .partialForward) .partialForward ++
    choose (on .control) .control ++ choose (on .gvn) .gvn ++
    choose (on .gvn && on .control) (if post then .cleanup else .control) ++
    choose (recover && on .indexed) .indexed ++ choose (on .concat) .concat ++
    choose (on .parity) .parity ++ choose (on .hoist) .hoist""",
    IF_CONV: "choose (on .diamond) .diamond",
    MEMORY: """choose (on .extract) .extract ++ choose (on .blocks) (.blocks skip) ++
    choose (on .coalesce) .coalesce""",
    PACKED: """choose (on .vectorize) .vectorize ++ choose (on .loopIdiom) .loopIdiom ++
    choose (on .arrayAny) .arrayAny ++ choose (on .circular) .circular""",
    "fused_ff": """initial on false true true ++ ifConversion on ++
    memoryLowering on (on .schedule) ++ choose (on .splitCommits) .splitCommits""",
    "fused_comb_ff": """initial on true true true ++ choose (on .sinkRegion) .sinkRegion ++
    choose (on .branchify) .branchify ++ choose (on .branchify && on .sinkRegion) .sinkRegion ++
    choose (on .indexed) .indexed ++ choose (on .extract) .extract ++
    choose (on .loopIdiom) .loopIdiom ++ choose (on .blocks) (.blocks (on .schedule)) ++
    choose (on .coalesce) .coalesce ++ packedRecovery on""",
    "fused_comb_ff_late": """choose (on .sinkRegion) .sinkRegion ++ choose (on .dispatch) .dispatch ++
    choose (on .gvn) .dead ++ choose (on .splitCommits) .splitCommits""",
    "fused_ff_post": """choose (on .deadWorking) .deadWorking ++ choose (on .schedule) .schedule ++
    choose (on .splitStores) .splitStores""",
    "eval_only": """initial on false true true ++ ifConversion on ++
    memoryLowering on (on .schedule) ++ choose (on .schedule) .schedule""",
    "apply_only": """choose (on .forward) .forward ++ choose (on .control) .control ++
    choose (on .hoist) .hoist ++ ifConversion on ++ memoryLowering on (on .schedule) ++
    choose (on .splitCommits) .splitCommits ++ choose (on .sinkCommit) .sinkCommit ++
    choose (on .schedule) .schedule""",
    "function": """choose (on .forward) .forward ++ choose (on .control) .control ++
    choose (on .gvn) .gvn ++ choose (on .gvn && on .control) .cleanup ++
    choose (on .parity) .parity ++ choose (on .hoist) .hoist ++
    choose (on .blocks) (.blocks (on .schedule)) ++ choose (on .coalesce) .coalesce ++
    choose (on .schedule) .schedule""",
    "combinational": """initial on true false false ++ choose (on .sinkRegion) .sinkRegion ++
    choose (on .branchify) .branchify ++ choose (on .branchify && on .sinkRegion) .sinkRegion ++
    choose (on .extract) .extract ++ choose (on .loopIdiom) .loopIdiom ++
    choose (on .blocks) (.blocks false) ++ choose (on .coalesce) .coalesce ++ packedRecovery on ++
    choose (on .diamond) .guarded ++ choose (on .gvn) .gvn ++
    choose (on .gvn && on .control) .cleanup ++ choose (on .gvn) .dead""",
}
LEAN_NAME = {INITIAL: "initial", MEMORY: "memoryLowering", IF_CONV: "ifConversion", PACKED: "packedRecovery"}
PARAMS = {INITIAL: "allowPartial recover post", MEMORY: "skip"}


def stage(cond, action):
    if not cond:
        return action
    if action.startswith("after "):
        _, a, b = action.split()
        term = f"(if post then .{a} else .{b})"
    elif " " in action:
        term = f"(.{action})"
    else:
        term = "." + action
    return "choose (" + " && ".join(cond) + ") " + term


def emit(data):
    tags = list(FLAGS.values())
    steps = [key if key != "blocks" else "blocks (skipSchedule : Bool)" for key in tags]
    steps += ["cleanup", "guarded", "dead"]
    code = "\nnamespace Optimizer.Projected.SirBuilder\n\ninductive Flag where\n"
    code += "".join(f"  | {tag}\n" for tag in tags)
    code += "  deriving DecidableEq\n\ninductive Task where\n"
    code += "".join(f"  | {step}\n" for step in steps)
    code += """  deriving DecidableEq

abbrev Enabled := Flag → Bool

def choose (flag : Bool) (task : Task) : List Task := if flag then [task] else []

"""
    for name in NAMES:
        method = LEAN_NAME.get(name, name)
        body = " ++\n    ".join(stage(*row) for row in data[name])
        args = PARAMS.get(name, "")
        params = " (on : Enabled)" + (f" ({args} : Bool)" if args else "")
        call = f"{method} on {args}".rstrip()
        code += (f"def {method}{params} : List Task :=\n    {body}\n\n"
                 f"theorem {name}_order{params} :\n    {call} =\n    {EXPECTED[name]} := by\n"
                 f"  unfold {method}\n  with_reducible rfl\n"
                 f"#print axioms {name}_order\n\n")
    return code + "end Optimizer.Projected.SirBuilder\n"
