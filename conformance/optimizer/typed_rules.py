"""Read selected decisions from the pinned rustc's --emit=mir output.

This is a trusted, deliberately narrow reader. Match complete basic blocks,
binding local and successor names on first use and checking them on reuse.
No block numbers or temporary numbers are fixed except rustc's entry, argument
and return conventions. Cleanup edges are outside the normal-return model.
"""

import re
import subprocess
from functools import lru_cache


def compile_mir(root, out):
    result = {}
    for crate in (
        "celox-backend-arm64", "celox-backend-x86", "celox-sir-opt",
        "celox-sir", "celox-design", "celox-state-layout",
    ):
        path = out / f"{crate}.mir"
        subprocess.run(
            ["cargo", "rustc", "--locked", "-p", crate, "--lib", "--", f"--emit=mir={path}"],
            cwd=root,
            check=True,
        )
        result[crate] = path.read_text()
    return result


def unique(items, description):
    items = list(items)
    if len(items) != 1:
        raise ValueError(f"expected one {description}, found {len(items)}")
    return items[0]


# Allow room for each original compiler dump and one mutation.
@lru_cache(maxsize=7)
def headers(text):
    # Index each compiler dump once. Keep every occurrence so ambiguity
    # still fails closed, including in a mutated copy of a crate.
    result = {}
    # A literal newline prefix lets the regexp engine skip entire bodies.
    header = r"(?:fn [^(\n]+\(|const [^ \n]+:)"
    if first := re.match(header, text):
        result[first[0]] = [0]
    for hit in re.finditer(r"\n" + header, text):
        result.setdefault(hit[0][1:], []).append(hit.start() + 1)
    return result


def declaration(text, pattern, description):
    """Capture one field from a top-level rustc function or constant.

    Try every indexed start independently. A malformed multiline constant
    can otherwise consume the next declaration and hide a second match.
    The index is keyed by the complete dump, including each mutation.
    """
    match_at = re.compile(pattern, re.MULTILINE).match
    return unique(
        (m[1] for starts in headers(text).values() for pos in starts if (m := match_at(text, pos))),
        description,
    )


def integer_constant(text, name, ty="usize"):
    pattern = rf"const {re.escape(name)}: {ty} = const (\d+)_{ty};$"
    match_at = re.compile(pattern, re.MULTILINE).match
    starts = headers(text).get(f"const {name}:", ())
    return unique((m[1] for pos in starts if (m := match_at(text, pos))), name)


def body(text, name, *, const=False):
    header = "const " + name + ":" if const else "fn " + name + "("
    start = unique(headers(text).get(header, ()), name)
    end = text.find("\n}", start)
    if end == -1:
        raise ValueError(f"unterminated MIR body for {name}")
    return _checked_body(text[start : end + 2], name)


# Cache complete function text, including the discriminants and constants
# a mutation could change. Leave room for the full native pass inventory.
@lru_cache(maxsize=4096)
def _checked_body(fn, name):
    if re.search(r"^(?:fn |const )", fn[1:], re.MULTILINE):
        raise ValueError(f"unterminated MIR body for {name}")
    return fn


def blocks(text, name, *, const=False):
    return _blocks(body(text, name, const=const), name).copy()


@lru_cache(maxsize=4096)
def _blocks(fn, name):
    labels = re.findall(r"^    (bb\d+):", fn, re.MULTILINE)
    pairs = re.findall(r"^    (bb\d+): \{\n(.*?)^    \}", fn, re.MULTILINE | re.DOTALL)
    if not labels or len(labels) != len(set(labels)) or labels != [label for label, _ in pairs]:
        raise ValueError(f"missing, malformed or duplicate basic block in {name}")
    return {label: " ".join(code.split()) for label, code in pairs}


def check_inputs(text, function, **bindings):
    # The parameters of the modeled guards are locals supplied by the
    # surrounding matcher. Check their names in the same function's debug map.
    _check_inputs(body(text, function), function, **bindings)


@lru_cache(maxsize=1024)
def _check_inputs(fn, function, **bindings):
    for name, local in bindings.items():
        if not re.search(rf"^ +debug {re.escape(name)} => {re.escape(local)};$", fn, re.MULTILINE):
            raise ValueError(f"expected {name} at {local} in {function}")


def find(graph, marker):
    return unique((b for b in graph.values() if marker in b), f"block containing {marker}")


# Most local and edge bindings remain identical across mutants. Cache by
# pattern and bindings, including all bound locals and successors. Match
# against the actual block every time, even for a previously seen pattern.
@lru_cache(maxsize=8192)
def _compile(pattern, **bound):
    pieces = re.split(r"([$@%]\w+)", pattern)
    seen = set()
    regex = re.escape(pieces[0])
    for token, suffix in zip(pieces[1::2], pieces[2::2]):
        key = token[1:]
        if key in bound:
            regex += re.escape(bound[key])
        elif key in seen:
            regex += rf"(?P={key})"
        else:
            kind = {"$": r"_\d+", "@": r"bb\d+", "%": r"\w+"}[token[0]]
            regex += rf"(?P<{key}>{kind})"
            seen.add(key)
        regex += re.escape(suffix)
    return re.compile(regex)


def match(code, pattern, **bound):
    """$ binds a local, @ a successor and % a word (opcode, literal or type)."""
    if result := _compile(pattern, **bound).fullmatch(code):
        return result.groupdict()
    raise ValueError(f"unsupported rustc MIR, expected {pattern}\nfound {code}")


def dispatch(code, prefix, **bound):
    start, _, table = code.partition(" -> [")
    variables = match(start, prefix + " switchInt(move $disc)", **bound)
    if not re.fullmatch(r"(?:\d+: bb\d+, )+otherwise: bb\d+\];", table):
        raise ValueError(f"unsupported switch {code}")
    return variables, re.findall(r": (bb\d+)", table)


def moves(graph, option, inst, join, x86):
    """Follow Some to the write back to the same instruction."""
    edge = match(
        graph[join],
        "$disc = discriminant($opt); switchInt(move $disc) -> [1: @some, 0: @next, otherwise: @bad];",
        opt=option,
    )
    unpack = "$value = move (($opt as Some).0: "
    store = "(*$inst) = %kind $value; goto -> @next;"
    if not x86:
        arm = match(
            graph[edge["some"]],
            unpack + "mir::MInst); drop((*$inst)) -> [return: @write, unwind: @cleanup];",
            opt=option,
            inst=inst,
        )
        match(graph[arm["write"]], store, inst=inst, value=arm["value"], next=edge["next"], kind="copy")
        return {"Mov": "Mov", "Mov32": "Mov32"}

    union, variants = dispatch(
        graph[edge["some"]],
        unpack + "native::mir_opt::Simplification); $disc = discriminant($value);",
        opt=option,
    )
    result = {}
    for tag in ("Mov", "Mov32"):
        arm = match(
            unique((graph[b] for b in variants if f" as {tag}).0:" in graph[b]), tag),
            "$dst = copy (($union as %tag).0: native::mir::VReg); "
            "$src = copy (($union as %tag).1: native::mir::VReg); "
            "$value = native::mir::MInst::%op { dst: copy $dst, src: copy $src }; "
            "drop((*$inst)) -> [return: @write, unwind: @cleanup];",
            union=union["value"],
            tag=tag,
            inst=inst,
        )
        match(graph[arm["write"]], store, inst=inst, value=arm["value"], next=edge["next"], kind="move")
        result[tag] = arm["op"]
    return result


IMMEDIATES = {
    "AndImm": "u64",
    "AndImm32": "u32",
    "OrImm": "u64",
    "ShlImm": "u8",
    "ShrImm": "u8",
    "SarImm": "u8",
    "AddImm": "i32",
    "SubImm": "i32",
}


def identities(text, x86):
    graph = blocks(text, "algebraic::algebraic_simplify" if x86 else "canonicalize_identity_operations")
    ty = "native::mir::MInst" if x86 else "mir::MInst"
    switch, branches = dispatch(
        unique((b for b in graph.values() if f".0: &mut {ty});" in b and "discriminant((*" in b), ty),
        f"$inst = move (($item as Some).0: &mut {ty}); $disc = discriminant((*$inst));",
    )
    inst = switch["inst"]
    target = "mir_opt::Simplification" if x86 else "mir::MInst"
    fallback = branches.pop()
    default = match(graph[fallback], f"$opt = Option::<{target}>::None; goto -> @join;")
    write = moves(graph, default["opt"], inst, default["join"], x86)
    field = "(((*$inst) as %op)."
    read = "&mut " if x86 else "copy "
    reg = "native::mir::VReg" if x86 else "mir::VReg"
    operands = f"$dst = {read}{field}0: {reg}); $src = {read}{field}1: {reg}); "
    finish = f"$opt = Option::<{target}>::Some(move $value); goto -> @join;"
    for branch in branches:
        code = graph[branch]
        if x86 and not re.search(r" as \w+Imm(?:32)?\)", code):
            continue
        if code.startswith("switchInt"):
            guard = match(
                code,
                "switchInt(copy " + field + "2: %ty)) -> [%literal: @yes, otherwise: @no];",
                inst=inst,
                no=fallback,
            )
            literal = guard["literal"]
            code = graph[guard["yes"]]
            if not x86 and "MInst::" in code:
                arm = match(
                    code,
                    operands + "$value = mir::MInst::%tag { dst: copy $dst, src: copy $src }; " + finish,
                    inst=inst,
                    op=guard["op"],
                    **default,
                )
                tag = arm["tag"]
            else:
                args = match(code, operands + "goto -> @emit;", inst=inst, op=guard["op"])
                code = graph[args.pop("emit")]
                tag = None
        else:
            guard = match(
                re.sub(r"const core::num::<impl (u32|u64)>::MAX", r"const MAX_\1", code),
                operands + "$ptr = &mut " + field + "2: %ty); $imm = copy (*$ptr); "
                "$test = Eq(move $imm, const %literal); switchInt(move $test) -> [0: @no, otherwise: @yes];",
                inst=inst,
            )
            args = {k: guard[k] for k in ("dst", "src")}
            literal, ty = guard["literal"].split("_")
            if ty != guard["ty"]:
                raise ValueError("mismatched constant type")
            if literal == "MAX":
                literal = str((1 << int(ty[1:])) - 1)
            code = graph[guard["yes"]]
            tag = None
        if IMMEDIATES[guard["op"]] != guard["ty"] or not literal.isdecimal():
            raise ValueError(f"unexpected immediate {guard}")
        if tag is None:
            emit = (
                "$d = copy (*$dst); $s = copy (*$src); $value = mir_opt::Simplification::%tag(move $d, move $s); "
                if x86
                else "$d = copy $dst; $s = copy $src; $value = mir::MInst::%tag { dst: move $d, src: move $s }; "
            )
            tag = match(code, emit + finish, **args, **default)["tag"]
        yield guard["op"], literal, write[tag]


COMPARISONS = {"Lt": "<", "Gt": ">", "Le": "<=", "Ge": ">=", "Eq": "==", "Ne": "!="}


def closure_type(text, name):
    # Use the actual type identity printed on both the call and the closure
    # definition. A new closure must not silently shift the selected callee.
    return unique(re.findall(r"\{closure@[^}]+\}", body(text, name).splitlines()[0]), name)


def mux(text):
    name = "apply_sccp_rewrites::{closure#3}"
    graph = blocks(text, name)
    sir = "celox_sir::SIRInstruction"
    addr = "RegionedAbsoluteAddrBase<StateObjectId>"
    caller = blocks(text, "apply_sccp_rewrites")
    ty = closure_type(text, name)
    call = match(
        find(caller, ty).replace(ty, "Closure"),
        "$f = Closure { instruction: copy $inst, analysis: copy $analysis }; "
        f"$opt = Option::<{sir}<{addr}>>::or_else::<Closure>(move $prev, move $f) "
        "-> [return: @join, unwind: @cleanup];",
    )
    some = match(
        caller[call["join"]],
        "$disc = discriminant($opt); switchInt(move $disc) -> [1: @some, 0: @next, otherwise: @bad];",
        opt=call["opt"],
    )
    value = match(
        caller[some["some"]],
        "$value = move (($opt as Some).0: celox_sir::SIRInstruction<celox_design::RegionedAbsoluteAddrBase<"
        "celox_design::StateObjectId>>); drop((*$inst)) -> [return: @write, unwind: @cleanup];",
        opt=call["opt"],
        inst=call["inst"],
    )
    match(
        caller[value["write"]],
        "(*$inst) = copy $value; $changed = const true; goto -> @next;",
        inst=call["inst"],
        value=value["value"],
        next=some["next"],
    )
    capture = (
        "no_retag copy (_1.0: &mut "
        + sir
        + "<celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>>); "
    )
    edge = match(
        graph["bb0"],
        "$inst = " + capture + "$disc = discriminant((*$inst)); "
        "switchInt(move $disc) -> [%variant: @mux, otherwise: @skip];",
    )
    fields = "".join(
        f"$base{i} = {capture}$arg{i} = &mut (((*$base{i}) as Mux).{i}: celox_sir::RegisterId); "
        for i in range(4)
    )
    args = match(
        graph[edge["mux"]],
        fields + "$l = &$left; $r = &$right; $test = <&mut celox_sir::RegisterId as PartialEq>"
        "::%cmp(move $l, move $r) -> [return: @branch, unwind continue];",
    )
    edge = match(
        graph[args["branch"]],
        "switchInt(move $test) -> [0: @no, otherwise: @yes];",
        test=args["test"],
    )
    output = match(
        graph[edge["yes"]],
        "$d = copy (*$dst); $op = Ident; $s = copy (*$src); "
        f"$value = {sir}::<{addr}>::Unary(move $d, move $op, move $s); "
        f"_0 = Option::<{sir}<{addr}>>::Some(move $value); goto -> @end;",
    )
    match(graph[output["end"]], "return;")
    names = ("dst", "condition", "then_value", "else_value")
    regs = {args[f"arg{i}"]: name for i, name in enumerate(names)}
    return (
        regs[args["left"]],
        COMPARISONS[args["cmp"].capitalize()],
        regs[args["right"]],
        regs[output["dst"]],
        regs[output["src"]],
    )


def extract(text):
    name = "optimize_bit_extracts"
    graph = blocks(text, name)
    state = match(find(graph, "switchInt(copy _4)"), "switchInt(copy _4) -> [0: @ok, otherwise: @stop];")
    if graph[state["stop"]] != "return;":
        end = match(graph[state["stop"]], "_0 = const (); goto -> @end;")
        match(graph[end["end"]], "return;")
    call = " -> [return: @next, unwind: @cleanup];"
    branch = "switchInt(move $test) -> [0: @next, otherwise: @skip];"
    writes = match(
        find(graph, "StateWritePositions::written_between"),
        "$addr = &(((*$load) as Load).1: celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>); "
        "$offset = copy (((((*$load) as Load).2: celox_sir::SIROffset) as Static).0: usize); "
        "$n = copy (((*$load) as Load).3: usize); $ref = &$writes; $address = copy (*$addr); "
        "$test = StateWritePositions::written_between(move $ref, move $address, copy $def, copy $idx)"
        + call,
    )
    edge = match(graph[writes["next"]], branch, test=writes["test"])
    add = match(
        graph[edge["next"]],
        "$sum = core::num::<impl usize>::checked_add(copy $k, copy $w)" + call,
    )

    # The two is_none_or calls use closures with captures n and (w, result_width).
    # Their source spans in rustc's type names are incidental.
    def closure(index, code, pattern, **args):
        code = code.replace(closure_type(text, name + f"::{{closure#{index}}}"), "Closure")
        test = match(code, pattern + call, **args)
        return match(graph[test["next"]], branch, test=test["test"], skip=edge["skip"])

    checked = closure(
        0,
        graph[add["next"]],
        "$ref = &$n; $predicate = Closure { n: move $ref }; "
        "$test = Option::<usize>::is_none_or::<Closure>(move $sum, move $predicate)",
        sum=add["sum"],
        n=writes["n"],
    )
    get = (
        "$map = &(*_2); $ty = std::collections::HashMap::<celox_sir::RegisterId, "
        "celox_sir::RegisterType, BuildHasherDefault<FxHasher>>::get::<celox_sir::RegisterId>"
        "(move $map, copy $reg)" + call
    )
    result = match(graph[checked["next"]], get)
    width = match(
        graph[result["next"]],
        "$width = Option::<&celox_sir::RegisterType>::map::<usize, for<'a> fn(&'a celox_sir::RegisterType) "
        "-> usize {celox_sir::RegisterType::width}>(move $ty, celox_sir::RegisterType::width)" + call,
        ty=result["ty"],
    )
    some = match(
        graph[width["next"]],
        "$disc = discriminant($width); switchInt(move $disc) -> [1: @next, 0: @skip, otherwise: @bad];",
        width=width["width"],
        skip=edge["skip"],
    )
    shifted = match(
        graph[some["next"]],
        "$r = copy (($width as Some).0: usize); " + get,
        width=width["width"],
    )
    closure(
        1,
        graph[shifted["next"]],
        "$a = &$w; $b = &$r; $predicate = Closure { w: move $a, result_width: move $b }; "
        "$test = Option::<&celox_sir::RegisterType>::is_none_or::<Closure>(move $ty, move $predicate)",
        w=add["w"],
        r=shifted["r"],
        ty=shifted["ty"],
    )
    check_inputs(
        text,
        name,
        four_state="_4",
        register_map="_2",
        k=add["k"],
        w=add["w"],
        writes=writes["writes"],
        addr=writes["addr"],
        n=writes["n"],
        src_def_idx=writes["def"],
        idx=writes["idx"],
        result_width=shifted["r"],
        r_result=result["reg"],
        r_shifted=shifted["reg"],
    )
    bounds = match(
        blocks(text, name + "::{closure#0}")["bb0"],
        "$ref = no_retag copy (_1.0: &usize); $n = copy (*$ref); _0 = %cmp(copy _2, move $n); return;",
    )
    graph = blocks(text, name + "::{closure#1}")
    load = match(
        graph["bb0"],
        "$t = celox_sir::RegisterType::width(copy _2) -> [return: @next, unwind continue];",
    )
    minimum = match(
        graph[load["next"]],
        "$a = no_retag copy (_1.0: &usize); $w = copy (*$a); "
        "$b = no_retag copy (_1.1: &usize); $r = copy (*$b); "
        "$min = <usize as Ord>::min(move $w, move $r) -> [return: @next, unwind continue];",
    )
    check = match(
        graph[minimum["next"]],
        "_0 = %cmp(move $t, move $min); return;",
        t=load["t"],
        min=minimum["min"],
    )
    return COMPARISONS[bounds["cmp"]], COMPARISONS[check["cmp"]]


def parity(text):
    graph = blocks(text, "fold_xor_chains")
    call = " -> [return: @next, unwind: @cleanup];"
    length = "$ref = &$bits; $len = Vec::<usize>::len(move $ref)" + call
    test = "switchInt(move $test) -> [0: @no, otherwise: @yes];"
    weight_block = find(graph, "BigUint::count_ones")
    weight = match(
        weight_block, "$ref = &$mask; $count = num_bigint::BigUint::count_ones(move $ref)" + call
    )
    name = "fold_xor_chains::{closure#1}"
    ty = closure_type(text, name)
    known = "std::collections::HashSet<celox_sir::RegisterId, BuildHasherDefault<FxHasher>>"
    gate = match(
        find(graph, ty).replace(ty, "Closure"),
        "$arg = &$src; $closure = Closure { src: move $arg }; "
        f"$flag = Option::<&{known}>::is_some_and::<Closure>(copy _4, move $closure)" + call,
    )
    predicate = blocks(text, name)
    test_src = match(
        predicate["bb0"],
        "$arg = no_retag copy (_1.0: &celox_sir::RegisterId); "
        "$hit = std::collections::HashSet::<celox_sir::RegisterId, BuildHasherDefault<FxHasher>>"
        "::contains::<celox_sir::RegisterId>(copy _2, copy $arg) -> [return: @next, unwind continue];",
    )
    match(predicate[test_src["next"]], "_0 = Not(move $hit); return;", hit=test_src["hit"])
    check_inputs(text, name, known="_2", src="(*(_1.0: &celox_sir::RegisterId))")
    state = match(
        graph[gate["next"]], "switchInt(copy $flag) -> [0: @zero, otherwise: @count];", flag=gate["flag"]
    )
    if graph[state["count"]] != weight_block:
        raise ValueError("expected population count when the source may have a mask")
    count = match(graph[weight["next"]], length)
    compare = match(
        graph[count["next"]],
        "$n = move $len as u64 (IntToInt); $test = %cmp(move $weight, move $n); " + test,
        len=count["len"],
        weight=weight["count"],
        no=state["zero"],
    )
    match(graph[compare["yes"]], "drop($mask)" + call, mask=weight["mask"])
    size_block = unique(
        (
            code
            for label, code in graph.items()
            if label != weight["next"] and "Vec::<usize>::len" in code
        ),
        "leaf count",
    )
    size = match(size_block, length, bits=count["bits"])
    limit = match(
        graph[size["next"]], "$test = %cmp(move $len, const %min_usize); " + test, len=size["len"]
    )
    match(graph[limit["no"]], "drop($bits)" + call, bits=count["bits"])
    zero = match(
        graph[state["zero"]],
        "$ref = &$mask; $zero = const optimizer::passes::dataflow::pass_xor_chain_folding::"
        "fold_xor_chains::promoted[0]; $test = <num_bigint::BigUint as PartialEq>::%cmp(move $ref, move $zero)"
        + call,
        mask=weight["mask"],
    )
    match(
        blocks(text, "fold_xor_chains::promoted[0]", const=True)["bb0"],
        "$v = const num_bigint::BigUint::ZERO; _0 = &$v; return;",
    )
    edge = match(graph[zero["next"]], test, test=zero["test"])
    push = match(
        graph[edge["yes"]],
        "$out = &mut $replacements; $dst = copy (*$reg); $flag = const false; $m = move $mask; "
        "$tuple = (copy $idx, move $dst, copy $src, move $m, copy $width); "
        "$push = Vec::<(usize, celox_sir::RegisterId, celox_sir::RegisterId, num_bigint::BigUint, usize)>"
        "::push(move $out, move $tuple)" + call,
        mask=weight["mask"],
    )
    check_inputs(
        text,
        "fold_xor_chains",
        known_two_state="_4",
        may_have_mask=gate["flag"],
        bits=count["bits"],
        mask=weight["mask"],
        replacements=push["replacements"],
        dst=push["reg"],
        idx=push["idx"],
        src=push["src"],
        src_width=push["width"],
    )
    if gate["src"] != push["src"]:
        raise ValueError("mask test must refer to the source of the replacement")
    minimum = limit["min_usize"].removesuffix("_usize")
    if not re.fullmatch(r"\d+_usize", limit["min_usize"]):
        raise ValueError("expected usize threshold")
    return (
        COMPARISONS[limit["cmp"]],
        minimum,
        COMPARISONS[compare["cmp"]],
        COMPARISONS[zero["cmp"].capitalize()],
    )


def instruction_loop(graph, ty):
    """Follow the complete mutable blocks/insts iterator nest. Return the
    instruction discriminant, the continuation and the impossible edge."""
    block = ty.removesuffix("MInst") + "MBlock"

    def loop(start, prefix, kind, vector):
        enter = match(
            graph[start],
            prefix + f"$vec = &mut {vector}; "
            f"$iter = <&mut Vec<{kind}> as IntoIterator>::into_iter(move $vec)"
            " -> [return: @setup, unwind continue];",
        )
        setup = match(graph[enter["setup"]], "$it = move $iter; goto -> @head;", iter=enter["iter"])
        fetch = match(
            graph[setup["head"]],
            f"$ptr = &mut $it; $item = <std::slice::IterMut<'_, {kind}> as Iterator>::next(copy $ptr)"
            " -> [return: @test, unwind continue];",
            it=setup["it"],
        )
        branch = match(
            graph[fetch["test"]],
            "$disc = discriminant($item); switchInt(move $disc) -> [0: @end, 1: @each, otherwise: @bad];",
            item=fetch["item"],
        )
        match(graph[branch["bad"]], "unreachable;")
        return {**branch, "item": fetch["item"], "head": setup["head"]}

    outer = loop("bb0", "", block, f"((*_1).1: std::vec::Vec<{block}>)")
    match(graph[outer["end"]], "_0 = const (); return;")
    inner = loop(
        outer["each"],
        f"$block = move (({outer['item']} as Some).0: &mut {block}); ",
        ty,
        f"((*$block).2: std::vec::Vec<{ty}>)",
    )
    if inner["end"] != outer["head"]:
        raise ValueError("unsupported control flow after MIR instruction loop")
    return inner


def equal_selects(text):
    g = blocks(text, "mir_opt::simplify_equal_value_selects")
    ty = "native::mir::MInst"
    reg = "native::mir::VReg"
    loop = instruction_loop(g, ty)
    switch, arms = dispatch(
        g[loop["each"]],
        f"$inst = move (($item as Some).0: &mut {ty}); $disc = discriminant((*$inst));",
        item=loop["item"],
    )
    fallback = arms.pop()
    default = match(g[fallback], f"$opt = Option::<{ty}>::None; goto -> @join;")
    join = match(
        g[default["join"]],
        "$disc = discriminant($opt); switchInt(move $disc) -> [1: @some, 0: @next, otherwise: @bad];",
        opt=default["opt"], next=loop["head"], bad=loop["bad"],
    )
    value = match(
        g[join["some"]],
        f"$val = move (($opt as Some).0: {ty}); drop((*$inst)) -> [return: @write, unwind: @cleanup];",
        inst=switch["inst"], opt=default["opt"],
    )
    match(g[value["write"]], "(*$inst) = copy $val; goto -> @next;",
          inst=switch["inst"], val=value["val"], next=loop["head"])

    fields = {"Select": 2, "CmpSelect": 4, "CmpImmSelect": 4, "GuardedCmpSelect": 5}
    for label in arms:
        arm = match(
            g[label],
            "".join(
                f"$r{i} = &mut (((*$inst) as %tag).%field{i}: {reg}); $p{i} = &$r{i}; "
                for i in range(3)
            )
            + f"$a = copy $left; $b = copy $right; $test = <&mut {reg} as PartialEq>::%cmp"
            "(move $a, move $b) -> [return: @test_bb, unwind continue];",
            inst=switch["inst"],
        )
        tag = arm["tag"]
        first = fields[tag]
        if [int(arm[f"field{i}"]) for i in range(3)] != [0, first, first + 1]:
            raise ValueError(f"unexpected {tag} field order")
        branch = match(
            g[arm["test_bb"]],
            "switchInt(move $test) -> [0: @no, otherwise: @yes];",
            test=arm["test"], no=fallback,
        )
        replace = match(
            g[branch["yes"]],
            f"$d = copy (*$dst); $s = copy (*$src); $v = {ty}::Mov {{ dst: move $d, src: move $s }}; "
            f"$opt = Option::<{ty}>::Some(move $v); goto -> @join;",
            **default,
        )
        names = ("dst", "true_val", "false_val")
        inputs = {arm[f"p{i}"]: name for i, name in enumerate(names)}
        outputs = {arm[f"r{i}"]: name for i, name in enumerate(names)}
        yield (tag, inputs[arm["left"]], COMPARISONS[arm["cmp"].capitalize()], inputs[arm["right"]],
               outputs[replace["dst"]], outputs[replace["src"]])


class PathReader:
    """Follow complete basic blocks and keep named bindings across edges.

    A local or edge whose name starts with '_' is local to one block.
    @_next selects the following label. Other edge names can be revisited
    with at(), which checks all shared bindings on both sides of a join.
    """

    def __init__(self, graph):
        self.graph = graph
        self.bound = {}
        self.label = "bb0"
        self.seen = set()

    def at(self, name):
        self.label = self.bound[name]
        return self

    def block(self, pattern, **values):
        self.seen.add(self.label)
        if self.bound.keys() & values.keys():
            raise ValueError("attempt to shadow a MIR binding")
        row = match(self.graph[self.label], pattern, **self.bound, **values)
        self.bound.update((k, v) for k, v in row.items() if not k.startswith("_"))
        self.label = row.get("_next")
        return self

    def call(self, pattern, **values):
        return self.block(pattern + " -> [return: @_next, unwind: @_cleanup];", **values)

    def normal(self, pattern, **values):
        return self.block(pattern + " -> [return: @_next, unwind continue];", **values)

    def branch(self, no, yes="_next", prefix="", flag="flag"):
        return self.block(prefix + f"switchInt(move ${flag}) -> [0: @{no}, otherwise: @{yes}];")

    def option(self, key, no, yes="_next", bad="bad"):
        return self.block(f"$_d = discriminant(${key}); switchInt(move $_d) -> [1: @{yes}, 0: @{no}, otherwise: @{bad}];")
