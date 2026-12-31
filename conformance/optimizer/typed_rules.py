"""Read selected decisions from the pinned rustc's --emit=mir output.

This is a trusted, deliberately narrow reader. Match complete basic blocks,
binding local and successor names on first use and checking them on reuse.
No block numbers or temporary numbers are fixed except rustc's entry, argument
and return conventions. Cleanup edges are outside the normal-return model.
"""

import re
import subprocess


def compile_mir(root, out):
    result = {}
    for crate in ("celox-backend-arm64", "celox-backend-x86", "celox-sir-opt"):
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


def body(text, name, *, const=False):
    header = "const " + re.escape(name) + ":" if const else "fn " + re.escape(name) + r"\("
    return unique(re.findall(rf"^{header}.*?^}}", text, re.MULTILINE | re.DOTALL), name)


def blocks(text, name, *, const=False):
    fn = body(text, name, const=const)
    return {
        label: " ".join(code.split())
        for label, code in re.findall(r"^    (bb\d+): \{\n(.*?)^    \}", fn, re.MULTILINE | re.DOTALL)
    }


def check_inputs(text, function, **bindings):
    # The parameters of the modeled guards are locals supplied by the
    # surrounding matcher. Check their names in the same function's debug map.
    fn = body(text, function)
    for name, local in bindings.items():
        if f"debug {name} => {local};" not in fn:
            raise ValueError(f"expected {name} at {local} in {function}")


def find(graph, marker):
    return unique((b for b in graph.values() if marker in b), f"block containing {marker}")


def match(code, pattern, **bound):
    """$ binds a local, @ a successor and % a word (opcode, literal or type)."""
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
    if result := re.fullmatch(regex, code):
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
    option = "std::option::Option" if x86 else "Option"
    target = "mir_opt::Simplification" if x86 else "mir::MInst"
    fallback = branches.pop()
    default = match(graph[fallback], f"$opt = {option}::<{target}>::None; goto -> @join;")
    write = moves(graph, default["opt"], inst, default["join"], x86)
    field = "(((*$inst) as %op)."
    read = "&mut " if x86 else "copy "
    reg = "native::mir::VReg" if x86 else "mir::VReg"
    operands = f"$dst = {read}{field}0: {reg}); $src = {read}{field}1: {reg}); "
    finish = f"$opt = {option}::<{target}>::Some(move $value); goto -> @join;"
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
