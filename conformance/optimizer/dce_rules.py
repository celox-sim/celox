"""Two readers of SIR and MIR deletion decisions.

Read the bodies of the retention closures, including the lookup of the
destination in the captured set. A bool in Option Bool means the membership
of the scalar definition, with None for an instruction without a
removable definition. Lean defines the worklist, vector operations and
interpreter separately.
"""

import re
from dataclasses import dataclass

from typed_rules import PathReader, blocks, check_inputs, closure_type, find, match


@dataclass(frozen=True)
class Rules:
    arm_or: bool
    arm_none: bool
    x86_none: bool
    x86_publish: bool
    before: bool
    after: bool
    phi_seed: bool
    phi_filter: bool
    mark_value: bool
    push_seen: bool
    sir_none: bool
    sir_or: bool
    entry: bool
    unreachable: bool


def boolean(value):
    return {"true": True, "false": False}[value]


def none_case(method):
    return {"is_some_and": False, "is_none_or": True}[method]


def from_source(function, one, arm, x86, sir):
    arm_body = function(arm, "dead_code_eliminate")
    arm_op, arm_test = one(
        r"block\.insts\.retain\(\|instruction\|\{instruction\.has_side_effects\(\)"
        r"(&&|\|\|)instruction\.def\(\)\.(\w+)\(\|definition\|used\.contains\(&definition\)\)\}\);"
        r"removed\|=before!=block\.insts\.len\(\);letbefore=block\.phis\.len\(\);"
        r"block\.phis\.retain\(\|phi\|used\.contains\(&phi\.dst\)\);",
        arm_body,
    )
    mode_file = x86.parent.with_suffix(".rs")

    def mode(name):
        return boolean(one(
            rf"^fn{name}\(func:&mutMFunction\)\{{dead_code::eliminate\(func,(\w+)\);\}}$",
            function(mode_file, name),
        ))

    dead_code = x86.parent / "dead_code.rs"
    publish = one(
        r"^pub\(crate\)fnremovable_definition\(inst:&MInst\)->Option<VReg>\{"
        r"if(!?)matches!\(inst,MInst::BranchlessFlagPublish\{\.\.\}\)"
        r"\{None\}else\{inst\.def\(\)\}\}$",
        function(dead_code, "removable_definition"),
    )
    # Check the instruction tag independently of the rustc visitor.
    mir = x86.parent.parent / "mir.rs"
    body = one(r"(?ms)^pub\s+enum\s+MInst\s*\{(.*?)^\}", mir.read_text())
    body = re.sub(r"//[^\n]*|\s+", "", body)
    fields = re.sub(r"\{[^{}]*\}|\(\w+\)", "", body)
    if not re.fullmatch(r"(?:\w+,)+", fields) or fields.split(",").index("BranchlessFlagPublish") != 79:
        raise ValueError("unexpected instruction tags in x86 DCE")
    x86_body = function(dead_code, "eliminate")
    one(r"ifletSome\(dst\)=removable_definition\(inst\)\{definitions\[dst\.0asusize\]="
        r"Some\(ValueDefinition::Instruction\{block:block_index,instruction,\}\);\}"
        r"else\{forsourceininst\.uses\(\)\{mark\(source,&mutlive,&mutwork\);\}\}", x86_body)
    push, value = one(
        r"if(!?)std::mem::replace\(&mutlive\[value\.0asusize\],(true|false)\)\{work\.push\(value\);\}",
        x86_body,
    )
    seed = one(r"if(!?)remove_unused_phis\{mark\(phi\.dst,&mutlive,&mutwork\);\}", x86_body)
    x86_test, filt = one(
        r"block\.insts\.retain\(\|inst\|removable_definition\(inst\)\.(\w+)\(\|dst\|live\[dst\.0asusize\]\)\);"
        r"if(!?)remove_unused_phis\{block\.phis\.retain\(\|phi\|live\[phi\.dst\.0asusize\]\);\}",
        x86_body,
    )

    path = sir.parent.parent / "dataflow/pass_vectorize_concat.rs"
    body = function(path, "remove_dead_definitions")
    entry = one(
        r"letmutworklist=Vec::new\(\);for\(&block_id,block\)in&eu\.blocks\{"
        r"ifblock_id(==|!=)eu\.entry_block_id\{worklist\.extend\(block\.params\.iter\(\)\.copied\(\)\);\}"
        r"for\(instruction_index,inst\)inblock\.instructions\.iter\(\)\.enumerate\(\)\{",
        body,
    )
    no_def, op = one(
        r"block\.instructions\.retain\(\|inst\|\{letSome\(definition\)=def_reg\(inst\)else\{"
        r"return(true|false);\};letretain=inst\.has_side_effects\(\)(&&|\|\|)live\.contains\(&definition\);"
        r"if!retain\{removed_registers\.insert\(definition\);\}retain\}\);",
        body,
    )
    one(
        r"^fnpush_terminator_control_uses\(terminator:&SIRTerminator,worklist:&mutVec<RegisterId>\)"
        r"\{matchterminator\{SIRTerminator::Jump\(\.\.\)=>\{\}"
        r"SIRTerminator::Branch\{cond,true_block:_,false_block:_,\}=>\{worklist\.push\(\*cond\);\}"
        r"SIRTerminator::Switch\{selector,\.\.\}=>worklist\.push\(\*selector\),"
        r"SIRTerminator::Return\|SIRTerminator::Error\(_\)=>\{\}\}\}$",
        function(path, "push_terminator_control_uses"),
    )
    unreachable = one(
        r"\.filter\(\|block\|(!?)reachable\.contains\(block\)\)\.collect::<Vec<_>>\(\)",
        function(sir, "remove_unreachable_blocks"),
    )
    return Rules(
        arm_op == "||", none_case(arm_test), none_case(x86_test), not publish,
        mode("dead_code_eliminate"), mode("dead_code_eliminate_preserving_phis"),
        not seed, not filt, boolean(value), not push, boolean(no_def), op == "||", entry == "==", not unreachable,
    )


CALL = " -> [return: @next, unwind continue];"
EDGE = " -> [return: @next, unwind: @cleanup];"
BRANCH = "switchInt(move $flag) -> [0: @no, otherwise: @yes];"


def graph(text, name, **roles):
    # Associate closures by their exact type in this dump. A different
    # closure at a modeled call site must fail even if its signature fits.
    result = blocks(text, name)
    for role, index in roles.items():
        ty = closure_type(text, name + f"::{{closure#{index}}}")
        result = {key: code.replace(ty, role) for key, code in result.items()}
    return result


def short_circuit(g, test):
    """An OR returns true on the true edge. An AND returns false on the false edge."""
    edges = match(g[test["next"]], BRANCH, flag=test["flag"])
    is_or = " = const " in g[edges["yes"]]
    short, rest = ("yes", "no") if is_or else ("no", "yes")
    value = match(g[edges[short]], "$out = const %value; goto -> @join;")
    if boolean(value["value"]) != is_or:
        raise ValueError("unsupported short-circuit result")
    return is_or, g[edges[rest]], value["out"], value["join"]


def arm_rules(text):
    name = "mir_opt::dead_code_eliminate"
    caller = graph(text, name, Keep=0, Phi=1)
    for field, ty, role in ((2, "MInst", "Keep"), (1, "PhiNode", "Phi")):
        vec = f"Vec<mir::{ty}>"
        call = match(
            find(caller, f"Vec::<mir::{ty}>::retain"),
            f"$items = &mut ((*$block).{field}: std::vec::{vec}); $set = &$used; "
            f"$pred = {role} {{ used: move $set }}; "
            f"$tmp = Vec::<mir::{ty}>::retain::<{role}>(move $items, move $pred)" + EDGE,
        )
        check_inputs(text, name, block=call["block"], used=call["used"])
    closure = name + "::{closure#0}"
    g = graph(text, closure, Closure=0)
    test = match(g["bb0"], "$flag = mir::MInst::has_side_effects(copy _2)" + CALL)
    is_or, rest, out, join = short_circuit(g, test)
    dst = match(rest, "$d = mir::MInst::def(copy _2)" + CALL)
    method = match(
        g[dst["next"]],
        "$set = no_retag copy ((*_1).0: &std::collections::BTreeSet<mir::VReg>); "
        "$pred = Closure { used: copy $set }; _0 = Option::<mir::VReg>::%method::<Closure>"
        "(move $d, move $pred)" + CALL,
        next=join, d=dst["d"],
    )
    if out != "_0":
        raise ValueError("short-circuit no longer returns directly")
    match(g[join], "return;")
    for fn, env, reg in (
        (closure + "::{closure#0}", "_1", "_2"),
        (name + "::{closure#1}", "(*_1)", "((*_2).0: mir::VReg)"),
    ):
        lookup = graph(text, fn)
        hit = match(
            lookup["bb0"],
            f"$set = no_retag copy ({env}.0: &std::collections::BTreeSet<mir::VReg>); "
            f"$key = &{reg}; _0 = std::collections::BTreeSet::<mir::VReg>::contains::<mir::VReg>"
            "(copy $set, copy $key)" + CALL,
        )
        match(lookup[hit["next"]], "return;")
    return is_or, none_case(method["method"])


def x86_candidate(text):
    """Check both edges of the classification and how elimination seeds live uses."""
    g = graph(text, "dead_code::removable_definition")
    tag = match(g["bb0"], "$d = discriminant((*_1)); switchInt(move $d) -> [79: @publish, otherwise: @other];")
    test = match(g[tag["publish"]], "$flag = const true; goto -> @join;")
    match(g[tag["other"]], "$flag = const false; goto -> @join;", **test)
    branch = match(g[test["join"]], BRANCH, flag=test["flag"])
    publish = "::None" in g[branch["yes"]]
    keep, dst = ("yes", "no") if publish else ("no", "yes")
    end = match(g[branch[keep]], "_0 = Option::<native::mir::VReg>::None; goto -> @next;")
    match(g[branch[dst]], "_0 = native::mir::MInst::def(copy _1)" + CALL, **end)
    match(g[end["next"]], "return;")

    g = graph(text, "eliminate", Mark=0)
    r = PathReader(g)
    (r.label,) = (key for key, code in g.items() if "removable_definition(" in code)
    r.call(
        "$instruction = copy ((($item as Some).0: (usize, &native::mir::MInst)).0: usize); "
        "$inst = copy ((($item as Some).0: (usize, &native::mir::MInst)).1: &native::mir::MInst); "
        "$candidate = dead_code::removable_definition(copy $inst)"
    )
    r.option("candidate", "effect")
    r.call(
        "$dst = copy (($candidate as Some).0: native::mir::VReg); "
        "$site = masks::ValueDefinition::Instruction { block: copy $block_index, instruction: copy $instruction }; "
        "$def = Option::<masks::ValueDefinition>::Some(move $site); $vec = &mut $definitions; "
        "$reg = copy ($dst.0: u32); $idx = move $reg as usize (IntToInt); "
        "$slot = <Vec<Option<masks::ValueDefinition>> as IndexMut<usize>>::index_mut(move $vec, move $idx)"
    )
    r.block("(*$slot) = move $def; goto -> @outer;")
    r.at("effect").call("$uses = native::mir::MInst::uses(copy $inst)")
    r.call("$values = <Uses as IntoIterator>::into_iter(move $uses)")
    r.block("$iter = move $values; goto -> @loop;")
    r.at("loop").call(
        "$it = &mut $iter; $value = <std::iter::Take<std::array::IntoIter<native::mir::VReg, 5>> "
        "as Iterator>::next(copy $it)"
    )
    r.block("$_d = discriminant($value); switchInt(move $_d) -> [0: @done, 1: @_next, otherwise: @bad];")
    r.call(
        "$source = copy (($value as Some).0: native::mir::VReg); $mark = &$closure; $bitmap = &mut $live; "
        "$slice = <Vec<bool> as DerefMut>::deref_mut(copy $bitmap)"
    )
    r.call(
        "$stack = &mut $work; $args = (copy $source, copy $slice, copy $stack); "
        "$tmp = <Mark as Fn<(native::mir::VReg, &mut [bool], &mut Vec<native::mir::VReg>)>>"
        "::call(move $mark, move $args)"
    )
    r.block("goto -> @loop;")
    r.at("done").block("drop($iter) -> [return: @outer, unwind: @_cleanup];")
    r.at("bad").block("unreachable;")
    names = "instruction inst dst block_index definitions source live work".split()
    check_inputs(text, "eliminate", **{name: r.bound[name] for name in names})
    return publish


def x86_keep(text):
    name = "eliminate::{closure#1}"
    g = graph(text, name, Closure=0)
    start = match(g["bb0"], "$d = dead_code::removable_definition(copy _2)" + CALL)
    call = match(
        g[start["next"]],
        "$set = no_retag copy ((*_1).0: &std::vec::Vec<bool>); $pred = Closure { live: copy $set }; "
        "_0 = Option::<native::mir::VReg>::%method::<Closure>(move $d, move $pred)" + CALL,
        d=start["d"],
    )
    match(g[call["next"]], "return;")
    for fn, env, dst in (
        (name + "::{closure#0}", "_1", "_2"),
        ("eliminate::{closure#2}", "(*_1)", "((*_2).0: native::mir::VReg)"),
    ):
        lookup = graph(text, fn)
        hit = match(
            lookup["bb0"],
            f"$set = no_retag copy ({env}.0: &std::vec::Vec<bool>); $reg = copy ({dst}.0: u32); "
            "$idx = move $reg as usize (IntToInt); "
            "$ptr = <Vec<bool> as Index<usize>>::index(copy $set, move $idx)" + CALL,
        )
        match(lookup[hit["next"]], "_0 = copy (*$ptr); return;", ptr=hit["ptr"])
    return none_case(call["method"])


def x86_mode(text, name):
    g = graph(text, "mir_opt::" + name)
    call = match(g["bb0"], "$tmp = eliminate(copy _1, const %mode)" + CALL)
    match(g[call["next"]], "_0 = const (); return;")
    return boolean(call["mode"])


def x86_mark(text):
    g = graph(text, "eliminate::{closure#0}")
    check = match(
        g["bb0"],
        "$reg = copy (_2.0: u32); $idx = move $reg as usize (IntToInt); "
        "$ptr = &raw const (fake) (*_3); $len = PtrMetadata(move $ptr); $test = Lt(copy $idx, copy $len); "
        'assert(move $test, "index out of bounds: the length is {} but the index is {}", '
        "move $len, copy $idx) -> [success: @ok, unwind continue];",
    )
    swap = match(
        g[check["ok"]],
        "$slot = &mut (*_3)[$idx]; $flag = std::mem::replace::<bool>(copy $slot, const %set)" + CALL,
        idx=check["idx"],
    )
    edges = match(g[swap["next"]], BRANCH, flag=swap["flag"])
    seen = "::push" in g[edges["yes"]]
    push, skip = ("yes", "no") if seen else ("no", "yes")
    call = match(g[edges[push]], "$tmp = Vec::<native::mir::VReg>::push(copy _4, copy _2)" + CALL)
    done = match(g[call["next"]], "_0 = const (); goto -> @join;")
    match(g[edges[skip]], "_0 = const (); goto -> @join;", join=done["join"])
    match(g[done["join"]], "return;")
    return boolean(swap["set"]), seen


def x86_phi(text):
    g = graph(text, "eliminate", Mark=0, Keep=1, Phi=2)
    if sum("<Mark as Fn<" in code for code in g.values()) != 4:
        raise ValueError("expected all four x86 mark calls")
    seed = match(
        find(g, "; switchInt(copy _2)"),
        "(*$slot) = move $def; switchInt(copy _2) -> [0: @no, otherwise: @yes];",
    )
    seed_when = "deref_mut" in g[seed["yes"]]
    yes, no = ("yes", "no") if seed_when else ("no", "yes")
    start = match(
        g[seed[yes]],
        "$mark = &$closure; $dst = copy ((*$phi).0: native::mir::VReg); $bitmap = &mut $live; "
        "$slice = <Vec<bool> as DerefMut>::deref_mut(copy $bitmap)" + EDGE,
    )
    call = match(
        g[start["next"]],
        "$stack = &mut $work; $args = (move $dst, copy $slice, copy $stack); "
        "$tmp = <Mark as Fn<(native::mir::VReg, &mut [bool], &mut Vec<native::mir::VReg>)>>"
        "::call(move $mark, move $args)" + EDGE,
        dst=start["dst"], slice=start["slice"], mark=start["mark"],
    )
    match(g[call["next"]], "goto -> @loop;", loop=seed[no])
    check_inputs(text, "eliminate", phi=start["phi"], live=start["live"], work=call["work"],
                 remove_unused_phis="_2")
    inst = match(
        find(g, "Vec::<native::mir::MInst>::retain"),
        "$block = move (($next_block as Some).0: &mut native::mir::MBlock); "
        "$insts = &mut ((*$block).2: std::vec::Vec<native::mir::MInst>); "
        "$set = &$live; $pred = Keep { live: move $set }; "
        "$tmp = Vec::<native::mir::MInst>::retain::<Keep>(move $insts, move $pred)" + EDGE,
        live=start["live"],
    )
    cond = match(g[inst["next"]], "switchInt(copy _2) -> [0: @no, otherwise: @yes];")
    filter_when = "::retain" in g[cond["yes"]]
    yes, no = ("yes", "no") if filter_when else ("no", "yes")
    filt = match(
        g[cond[yes]],
        "$phis = &mut ((*$block).1: std::vec::Vec<native::mir::PhiNode>); $set = &$live; "
        "$pred = Phi { live: move $set }; "
        "$tmp = Vec::<native::mir::PhiNode>::retain::<Phi>(move $phis, move $pred)" + EDGE,
        block=inst["block"], live=start["live"],
    )
    match(g[filt["next"]], "goto -> @loop;", loop=cond[no])
    return seed_when, filter_when


def sir_entry(text):
    """Read the seeding branch from the entry to the instruction scan."""
    name = "remove_dead_definitions"
    p = PathReader(blocks(text, name))
    key, reg = "celox_sir::BlockId", "celox_sir::RegisterId"
    addr = "RegionedAbsoluteAddrBase<StateObjectId>"
    full = "celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>"
    block = f"celox_sir::BasicBlock<{full}>"
    short = f"celox_sir::BasicBlock<{addr}>"
    pair = f"(&{key}, &{block})"
    table = "std::collections::HashMap"
    hasher = "BuildHasherDefault<FxHasher>"
    p.normal(f"$_flag = const false; $defs = <{table}<{reg}, ({key}, usize), {hasher}> as Default>::default()")
    p.call(f"$inputs = <{table}<{reg}, Vec<{reg}>, {hasher}> as Default>::default()")
    p.call(f"$work = Vec::<{reg}>::new()")
    p.call(
        f"$blocks = &((*_1).1: {table}<{key}, {block}, std::hash::BuildHasherDefault<fxhash::FxHasher>>); "
        f"$all = <&{table}<{key}, {short}, {hasher}> as IntoIterator>::into_iter(move $blocks)"
    )
    p.block("$iter = move $all; goto -> @_next;")
    p.call(f"$_i = &mut $iter; $some = <std::collections::hash_map::Iter<'_, {key}, {short}> as Iterator>::next(copy $_i)")
    p.block("$_d = discriminant($some); switchInt(move $_d) -> [0: @done, 1: @_next, otherwise: @bad];")
    p.call(
        f"$_pair = no_retag copy ((($some as Some).0: {pair}).0: &{key}); $id = copy (*$_pair); "
        f"$block = copy ((($some as Some).0: {pair}).1: &{block}); "
        f"$_a = &$id; $_b = &((*_1).0: {key}); $flag = <{key} as PartialEq>::%test(move $_a, move $_b)"
    )
    p.branch("scan")
    p.call(f"$dst = &mut $work; $_v = &((*$block).1: std::vec::Vec<{reg}>); $slice = <Vec<{reg}> as Deref>::deref(move $_v)")
    p.call(f"$params = core::slice::<impl [{reg}]>::iter(copy $slice)")
    p.call(f"$args = <std::slice::Iter<'_, {reg}> as Iterator>::copied::<'_, {reg}>(move $params)")
    p.call(f"$_e = <Vec<{reg}> as Extend<{reg}>>::extend::<Copied<std::slice::Iter<'_, {reg}>>>(move $dst, move $args)")
    p.block("goto -> @scan;")
    p.at("scan").call(
        f"$_v = &((*$block).2: std::vec::Vec<celox_sir::SIRInstruction<{full}>>); "
        f"$_s = <Vec<celox_sir::SIRInstruction<{addr}>> as Deref>::deref(move $_v)"
    )
    p.at("bad").block("unreachable;")
    check_inputs(text, name, eu="_1", block=p.bound["block"], block_id=p.bound["id"], worklist=p.bound["work"])
    return {"eq": True, "ne": False}[p.bound["test"]]


def sir_keep(text):
    name = "remove_dead_definitions"
    caller = graph(text, name, Keep=2)
    g = blocks(text, name + "::{closure#2}")
    reg = "celox_sir::RegisterId"
    addr = "RegionedAbsoluteAddrBase<StateObjectId>"
    inst = f"celox_sir::SIRInstruction<{addr}>"
    full = "celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>"
    keep = match(
        find(caller, f"Vec::<{inst}>::retain"),
        f"$block = move (($some as Some).0: &mut celox_sir::BasicBlock<{full}>); "
        f"$vec = &mut ((*$block).2: std::vec::Vec<celox_sir::SIRInstruction<{full}>>); "
        "$set = &$live; $out = &mut $removed; "
        "$pred = Keep { live: move $set, removed_registers: move $out }; "
        f"$tmp = Vec::<{inst}>::retain::<Keep>(move $vec, move $pred)" + EDGE,
    )
    check_inputs(text, name, block=keep["block"], live=keep["live"], removed_registers=keep["removed"])
    captured = f"std::collections::HashSet<{reg}, std::hash::BuildHasherDefault<fxhash::FxHasher>>"
    set_type = f"std::collections::HashSet::<{reg}, BuildHasherDefault<FxHasher>>"
    definition = match(g["bb0"], f"$opt = shared::def_reg::<{addr}>(copy _2)" + CALL)
    edges = match(
        g[definition["next"]],
        "$disc = discriminant($opt); switchInt(move $disc) -> [1: @some, 0: @none, otherwise: @bad];",
        opt=definition["opt"],
    )
    match(g[edges["bad"]], "unreachable;")
    default = match(g[edges["none"]], "_0 = const %keep; goto -> @end;")
    test = match(
        g[edges["some"]],
        f"$dst = copy (($opt as Some).0: {reg}); "
        f"$flag = effects::<impl celox_sir::SIRInstruction<{addr}>>::has_side_effects(copy _2)" + CALL,
        opt=definition["opt"],
    )
    is_or, rest, out, join = short_circuit(g, test)
    match(
        rest,
        f"$set = no_retag copy ((*_1).0: &{captured}); $key = &$dst; "
        f"$result = {set_type}::contains::<{reg}>(copy $set, copy $key)" + CALL,
        dst=test["dst"], result=out, next=join,
    )
    remove = match(g[join], "$flag = copy $result; " + BRANCH, result=out)
    match(
        g[remove["no"]],
        f"$set = no_retag copy ((*_1).1: &mut {captured}); "
        f"$tmp = {set_type}::insert(copy $set, copy $dst)" + CALL,
        dst=test["dst"], next=remove["yes"],
    )
    match(g[remove["yes"]], "_0 = copy $result; goto -> @end;", result=out, end=default["end"])
    match(g[default["end"]], "return;")
    return boolean(default["keep"]), is_or


def sir_control(text):
    g = graph(text, "push_terminator_control_uses")
    arms = match(
        g["bb0"],
        "$tag = discriminant((*_1)); switchInt(move $tag) -> "
        "[0: @jump, 1: @branch, 2: @switch, 3: @exit, 4: @exit, otherwise: @bad];",
    )
    match(g[arms["bad"]], "unreachable;")
    end = match(g[arms["exit"]], "_0 = const (); goto -> @done;")["done"]
    match(g[end], "return;")
    match(g[arms["jump"]], "_0 = const (); goto -> @done;", done=end)
    for tag in ("Branch", "Switch"):
        push = match(
            g[arms[tag.lower()]],
            f"$src = &(((*_1) as {tag}).0: celox_sir::RegisterId); $reg = copy (*$src); "
            "$result = Vec::<celox_sir::RegisterId>::push(copy _2, move $reg)" + CALL,
        )
        if push["result"] == "_0":
            match(g[push["next"]], "return;")
        else:
            match(g[push["next"]], "_0 = const (); goto -> @done;", done=end)


def sir_unreachable(text):
    name = "pass_control_flow_simplify::remove_unreachable_blocks"
    caller = graph(text, name, Drop=1)
    keys = ("Copied<std::collections::hash_map::Keys<'_, celox_sir::BlockId, "
            "celox_sir::BasicBlock<RegionedAbsoluteAddrBase<StateObjectId>>>>")
    test = match(
        find(caller, "::filter::<Drop>"),
        "$set = &$reachable; $pred = Drop { reachable: move $set }; "
        f"$iter = <{keys} as Iterator>::filter::<Drop>(move $keys, move $pred)" + EDGE,
    )
    check_inputs(text, name, reachable=test["reachable"])
    match(
        caller[test["next"]],
        f"$items = <Filter<{keys}, Drop> as Iterator>::collect::<Vec<celox_sir::BlockId>>(move $iter)" + EDGE,
        iter=test["iter"],
    )
    g = blocks(text, name + "::{closure#1}")
    lookup = match(
        g["bb0"],
        "$set = no_retag copy ((*_1).0: &std::collections::HashSet<celox_sir::BlockId, "
        "std::hash::BuildHasherDefault<fxhash::FxHasher>>); "
        "$out = std::collections::HashSet::<celox_sir::BlockId, BuildHasherDefault<FxHasher>>"
        "::contains::<celox_sir::BlockId>(copy $set, copy _2)" + CALL,
    )
    if lookup["out"] == "_0":
        match(g[lookup["next"]], "return;")
        return True
    match(g[lookup["next"]], "_0 = Not(move $out); return;", out=lookup["out"])
    return False


def from_mir(mir):
    arm, x86 = mir["celox-backend-arm64"], mir["celox-backend-x86"]
    sir = mir["celox-sir-opt"]
    sir_control(sir)
    return Rules(
        *arm_rules(arm), x86_keep(x86), x86_candidate(x86),
        x86_mode(x86, "dead_code_eliminate"), x86_mode(x86, "dead_code_eliminate_preserving_phis"),
        *x86_phi(x86), *x86_mark(x86), *sir_keep(sir), sir_entry(sir), sir_unreachable(sir),
    )


def emit(rules):
    def lit(b):
        return str(b).lower()

    def when(b, x):
        return x if b else f"!{x}"

    def op(b):
        return "||" if b else "&&"

    return f"""
namespace Optimizer.Projected

def armKeep (effects : Bool) (used : Option Bool) :=
  effects {op(rules.arm_or)} used.getD {lit(rules.arm_none)}

def x86Candidate {{α : Type}} (publish : Bool) (dst : Option α) :=
  if {when(rules.x86_publish, "publish")} then none else dst
def x86Keep (live : Option Bool) := live.getD {lit(rules.x86_none)}
def removePhis (allocated : Bool) := if allocated then {lit(rules.after)} else {lit(rules.before)}
def seedPhi (remove : Bool) := {when(rules.phi_seed, "remove")}
def keepPhi (remove live : Bool) := if {when(rules.phi_filter, "remove")} then live else true
def x86Mark (seen : Bool) := ({lit(rules.mark_value)}, {when(rules.push_seen, "seen")})

def sirKeep (effects : Bool) : Option Bool → Bool
  | none => {lit(rules.sir_none)}
  | some live => effects {op(rules.sir_or)} live

def seedParams (pc entry : Nat) (params : List Nat) : List Nat :=
  if pc {"=" if rules.entry else "≠"} entry then params else []

theorem seedParams_eq (pc entry : Nat) (params : List Nat) :
    seedParams pc entry params = if pc = entry then params else [] := by
  rfl

def dropBlock (reachable : Bool) := {when(rules.unreachable, "reachable")}

-- Both readers require this complete dispatch, including the two exits.
def controlUses : Sir.Execution.Terminator → List Nat
  | .branch c .. | .switch c .. => [c]
  | .jump .. | .ret | .error .. => []

theorem armKeep_eq (effects : Bool) (used : Option Bool) :
    armKeep effects used = (effects || used.getD false) := by
  cases effects <;> cases used <;> rfl

theorem x86Candidate_eq {{α : Type}} (publish : Bool) (d : Option α) :
    x86Candidate publish d = if publish then none else d := by
  cases publish <;> rfl

theorem x86Keep_eq (live : Option Bool) : x86Keep live = live.getD true := by
  cases live <;> rfl

theorem phi_policy (b l : Bool) :
    removePhis b = !b ∧ seedPhi b = !b ∧ keepPhi b l = (!b || l) := by
  cases b <;> cases l <;> decide

theorem mark_policy (seen : Bool) : x86Mark seen = (true, !seen) := by
  cases seen <;> rfl

theorem sirKeep_eq (effects : Bool) (live : Option Bool) :
    sirKeep effects live = (match live with | none => true | some b => effects || b) := by
  cases effects <;> cases live <;> rfl

theorem dropBlock_eq (b : Bool) : dropBlock b = !b := by
  cases b <;> rfl

#print axioms armKeep_eq
#print axioms x86Candidate_eq
#print axioms x86Keep_eq
#print axioms phi_policy
#print axioms mark_policy
#print axioms sirKeep_eq
#print axioms seedParams_eq
#print axioms dropBlock_eq
end Optimizer.Projected
"""
