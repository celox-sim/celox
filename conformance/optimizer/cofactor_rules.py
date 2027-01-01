"""Project guard tests, substitutions and live-outs of same-predicate arms.

Plans supply liveness and register IDs. The Lean side checks freshness and
the private boundary separately. It places the one pure zero at the start of
the false arm and specializes a contiguous region following its common code.
"""

import re

from typed_rules import PathReader, blocks, check_inputs, closure_type, headers, match, unique

ROOT = "pass_guarded_region_sinking::"
GUARDS = "conditional_source_conditions"
CONDITIONAL = "conditional_source"
CLONE = "same_predicate::clone_pure_instruction"
BUILD = "build_same_predicate_arm"
BINARY = "SIRInstruction::Binary(dst,lhs,BinaryOp::And|BinaryOp::LogicAnd,rhs)"
LOOKUP = "eu.register_map.get(&{})"
WIDTH = LOOKUP + ".map(RegisterType::width)==Some(1)"
MESSAGES = ("pure region instruction must define a value", "planned region contains only pure instructions",
            "same-predicate source must remain conditional", "closed cofactor must define every live-out on both edges")


def require(ok, why):
    if not ok:
        raise ValueError("unsupported cofactor " + why)


def from_source(function, one, path, arms):
    selected = one(r"(?ms)^\x20{4}fn\s+selected\(.*?^\x20{4}\}", path.read_text())
    fields = one(r"fnselected\(self,true_arm:bool\)->ConditionalArm\{iftrue_arm\{self\.(true|false)_arm\}"
                 r"else\{self\.(true|false)_arm\}\}", re.sub(r"\s+", "", selected))

    def pairs(l, r):
        return "".join("&&" + LOOKUP.format("dst") + "==" + LOOKUP.format(key) for key in (l, r))

    guards = function(path, GUARDS).split("{", 1)[1]
    require(guards == "match*inst{SIRInstruction::Mux(dst,condition,yes,no)"
            "ifallowed_conditions.is_none_or(|allowed|allowed.contains(&condition))"
            + pairs("yes", "no") + "=>{vec![condition]}" + BINARY +
            "ifallowed_conditions.is_none_or(|clear|clear.contains(&lhs)&&clear.contains(&rhs))&&"
            + WIDTH.format("dst") + pairs("lhs", "rhs") +
            "=>{iflhs==rhs{vec![lhs]}else{vec![lhs,rhs]}}_=>Vec::new(),}}", "type or mask check")
    source = function(path, CONDITIONAL).split("{", 1)[1]
    mux = one(r"true_arm:ConditionalArm::Value\((true|false)_value\),"
              r"false_arm:ConditionalArm::Value\((true|false)_value\),", source)
    operands = one(r"letpayload=iflhs==condition\{(lhs|rhs)\}elseifrhs==condition\{(lhs|rhs)\}", source)
    require(source == "match*inst{SIRInstruction::Mux(dst,actual,true_value,false_value)ifactual==condition=>"
            "{Some(ConditionalSource{dst,condition,true_arm:ConditionalArm::Value(" + mux[0] + "_value),"
            "false_arm:ConditionalArm::Value(" + mux[1] + "_value),})}" + BINARY + "if"
            + "&&".join(WIDTH.format(x) for x in ("dst", "lhs", "rhs"))
            + "=>{letpayload=iflhs==condition{" + operands[0] + "}elseifrhs==condition{" + operands[1]
            + "}else{returnNone;};Some(ConditionalSource{dst,condition,true_arm:ConditionalArm::Value(payload),"
            "false_arm:ConditionalArm::Zero,})}_=>None,}}", "conditional shape")
    pure = function(arms, "clone_pure_instruction").split("{", 1)[1]
    require(pure == "ifinst.has_side_effects(){returnNone;}letmutclone=inst.clone();"
            "clone.for_each_use_mut(|value|{ifletSome(&replacement)=replacements.get(value){*value=replacement;}});"
            "*clone.defined_register_mut()?=dst;Some(clone)}", "pure copy")
    arm = function(arms, BUILD, messages=MESSAGES).split("{", 1)[1]
    value = one(r"SIRValue::new\((\d+)u8\)", arm)
    entry = one(r"replacements.insert\((old|new)_dst,(old|new)_dst\);", arm)
    want = "".join(f"let{var}=iftrue_arm{{&plan.true_{key}}}else{{&plan.false_{key}}};"
                   for var, key in (("owned", "owned"), ("arm_muxes", "muxes"), ("arm_cofactor", "cofactor")))
    require(arm == want +
            "letmutinstructions=Vec::new();letmutreplacements=HashMap::<RegisterId,RegisterId>::default();"
            "letmutzero=None;for(index,inst)inoriginal.instructions.iter().enumerate().take(plan.segment_end)"
            ".skip(plan.segment_start){ifowned.contains(&index)||arm_cofactor.contains(&index){"
            'letold_dst=def_reg(inst).expect("pureregioninstructionmustdefineavalue");'
            "*reg_counter+=1;letnew_dst=RegisterId(*reg_counter);"
            "eu.register_map.insert(new_dst,eu.register_map[&old_dst].clone());instructions.push("
            'clone_pure_instruction(inst,new_dst,&replacements).expect("plannedregioncontainsonlypureinstructions"),);'
            "replacements.insert(" + entry[0] + "_dst," + entry[1] + "_dst);}elseifarm_muxes.contains(&index){"
            'letsource=conditional_source(eu,inst,plan.condition).expect("same-predicatesourcemustremainconditional");'
            "letselected=matchsource.selected(true_arm){ConditionalArm::Value(value)=>"
            "replacements.get(&value).copied().unwrap_or(value),ConditionalArm::Zero=>*zero.get_or_insert_with(||{"
            "*reg_counter+=1;letvalue=RegisterId(*reg_counter);"
            "eu.register_map.insert(value,eu.register_map[&source.dst].clone());instructions.push("
            "SIRInstruction::Imm(value,SIRValue::new(" + value + "u8)));value}),};"
            "replacements.insert(source.dst,selected);}}letarguments=plan.live_outs.iter().map(|value|{"
            '*replacements.get(value).expect("closedcofactormustdefineeverylive-outonbothedges")}).collect();'
            "(instructions,arguments)}", "arm builder")
    return fields, mux, operands, entry, value


def clean(code):
    for part in ("std::collections::", "celox_sir::", "std::option::", "std::vec::", "std::hash::", "fxhash::", "celox_design::", "optimizer::passes::control_flow::pass_guarded_region_sinking::", "pass_guarded_region_sinking::"):
        code = code.replace(part, "")
    return (code.replace("RegisterId", "R").replace("RegisterType", "T")
            .replace("SIRInstruction<RegionedAbsoluteAddrBase<StateObjectId>>", "I")
            .replace("BuildHasherDefault<FxHasher>", "H").replace("HashMap<R, R, H>", "Map")
            .replace("HashMap<R, T, H>", "Types").replace("HashSet<usize, H>", "Set"))


def graph(text, name, closures=()):
    types = [(closure_type(text, f"{name}::{{closure#{i}}}"), ty) for i, ty in enumerate(closures)]

    def tidy(code):
        for key, val in types:
            code = code.replace(key, val)
        return clean(code)

    return PathReader({k: tidy(v) for k, v in blocks(text, name).items()})


def complete(p):
    require(p.seen == p.graph.keys(), "unmatched blocks " + str(p.graph.keys() - p.seen))


def method(text):
    return unique((h[3:-1] for h in headers(text)
                   if h.startswith("fn " + ROOT + "<impl at ") and h.endswith(">::selected(")), "selected")


def select(text):
    p = graph(text, method(text))
    p.block("switchInt(copy _2) -> [0: @no, otherwise: @yes];")
    for name in ("yes", "no"):
        p.at(name).block("_0 = copy (_1.%" + name + "Field: ConditionalArm); goto -> @end;")
    p.at("end").block("return;")
    complete(p)
    return tuple({"2": "true", "3": "false"}[p.bound[k]] for k in ("yesField", "noField"))


def dispatch(text, name, closures=()):
    p = graph(text, ROOT + name, closures)
    p.block("$_d = discriminant((*_2)); switchInt(move $_d) -> [1: @binary, 8: @mux, otherwise: @no];")
    p.at("binary").block("$_d = discriminant((((*_2) as Binary).2: BinaryOp)); "
                         "switchInt(move $_d) -> [7: @bit, 25: @logic, otherwise: @no];")
    return p


def args(tag, ref):
    names = ["dst", "lhs", None, "rhs"] if tag == "Binary" else ["out", "cond", "yes", "alt"]
    return "".join(f"${name}{'Ref' if ref else ''} = {'&' if ref else 'copy '}(((*_2) as {tag}).{i}: R); "
                   for i, name in enumerate(names) if name)


def width(text, p, name, label, first="", prefix=""):
    p.normal(prefix + "$_map = &((*_1).2: Types); $_val = copy $" + label + "Ref; $lookup" + first
             + " = HashMap::<R, T, H>::get::<R>(move $_map, copy $_val)")
    p.normal("$bits" + first + " = Option::<&T>::map::<usize, for<'a> fn(&'a T) -> usize {T::width}>"
             "(move $lookup" + first + ", T::width)")
    p.normal("$_value = &$bits" + first + "; $_one = const " + name + "::promoted[%prom" + first + "]; "
             "$one" + first + " = <Option<usize> as PartialEq>::eq(move $_value, move $_one)")
    p.branch("no", flag="one" + first)
    key = ROOT + name + "::promoted[" + p.bound["prom" + first] + "]"
    match(blocks(text, key, const=True)["bb0"], "$x = Option::<usize>::Some(const 1_usize); _0 = &$x; return;")


def choose(text):
    p = dispatch(text, CONDITIONAL)
    p.at("no").block("_0 = Option::<ConditionalSource>::None; goto -> @end;")
    p.at("mux").normal(args("Mux", True) + "$_cond = &_3; $hit = <R as PartialEq>::eq(copy $condRef, move $_cond)")
    p.branch("no", flag="hit")
    p.block(args("Mux", False) +
            "$_y = ConditionalArm::Value(copy $trueArm); $_n = ConditionalArm::Value(copy $falseArm); "
            "$_src = ConditionalSource { dst: copy $out, condition: copy _3, true_arm: move $_y, false_arm: move $_n }; "
            "_0 = Option::<ConditionalSource>::Some(move $_src); goto -> @end;")
    for tag in ("bit", "logic"):
        p.at(tag)
        for label in ("dst", "lhs", "rhs"):
            width(text, p, CONDITIONAL, label, tag + label, args("Binary", True) if label == "dst" else "")
        p.block(args("Binary", False) + "goto -> @gate;")
    for label, start, fail in [("lhs", "gate", "other"), ("rhs", "other", "reject")]:
        p.at(start).normal("$_x = &$" + label + "; $_c = &_3; $" + label
                           + "Hit = <R as PartialEq>::eq(move $_x, move $_c)")
        p.branch(fail, flag=label + "Hit")
        p.block("$payload = copy $" + label + "Payload; goto -> @make;")
    p.at("reject").block("_0 = Option::<ConditionalSource>::None; goto -> @end;")
    p.at("make").block("$_d = copy $dst; $_x = copy $payload; $_a = ConditionalArm::Value(move $_x); "
                       "$_z = ConditionalArm::Zero; $_src = ConditionalSource { dst: move $_d, condition: copy _3, "
                       "true_arm: move $_a, false_arm: move $_z }; _0 = Option::<ConditionalSource>::Some(move $_src); "
                       "goto -> @end;")
    p.at("end").block("return;")
    complete(p)
    side = {p.bound["yes"]: "true", p.bound["alt"]: "false"}
    values = {p.bound[k]: k for k in ("lhs", "rhs")}
    return (side[p.bound["trueArm"]], side[p.bound["falseArm"]]), tuple(
        values[p.bound[k + "Payload"]] for k in ("lhs", "rhs"))


def candidates(p, tag, names, prefix=""):
    """Follow the selected registers through the Box allocation in vec![...]."""
    n = len(names)
    array = f"[R; {n}]"
    ty = f"std::mem::MaybeUninit<{array}>"
    layout = f"const <{ty} as std::mem::SizedTypeProperties>::"
    box = "$box" + tag
    raw = "$raw" + tag
    p.normal(prefix + box + f" = Box::<{array}>::new_uninit()")
    if names == ["cond"]:
        code = ""
        items = "copy $cond"
    else:
        code = "".join("$" + tag + k + " = copy $" + k + "; " for k in names)
        items = ", ".join("move $" + tag + k for k in names)
    checks = ("$_ptr = copy " + raw + " as *const () (PtrToPtr); $_n = copy $_ptr as usize (Transmute); ")
    p.block(code + raw + " = copy (" + box + ".0: std::boxed::BoxRaw<" + ty + ">) as *const " + ty
            + " (BoxDerefTransmute); " + checks
            + "$_mask = Sub(" + layout + "ALIGN, const 1_usize); $_low = BitAnd(copy $_n, copy $_mask); "
            '$_ok = Eq(copy $_low, const 0_usize); assert(copy $_ok, "misaligned pointer dereference: '
            'address must be a multiple of {} but is {}", ' + layout
            + "ALIGN, copy $_n) -> [success: @_next, unwind unreachable];")
    p.block(checks + "$_big = Ne(" + layout + "SIZE, const 0_usize); $_null = Eq(copy $_n, const 0_usize); "
            "$_bad = BitAnd(copy $_null, copy $_big); $_ok = Not(copy $_bad); "
            'assert(copy $_ok, "null pointer dereference occurred") -> [success: @_next, unwind unreachable];')
    p.block("(((*" + raw + f").1: std::mem::ManuallyDrop<{array}>).0: {array}) = [{items}]; "
            f"_0 = std::boxed::box_assume_init_into_vec_unsafe::<R, {n}>(copy " + box
            + ") -> [return: @end, unwind continue];")


def same_type(p, label, x, y):
    def read(key, dest):
        arg = "copy $" + key + "Ref" if x == "out" else "copy $_id"
        copy = "" if x == "out" else "$_id = copy $" + key + "Ref; "
        return ("$_types = &((*_1).2: Types); " + copy + "$" + label + dest
                + " = HashMap::<R, T, H>::get::<R>(move $_types, " + arg + ")")

    p.normal(read(x, "X"))
    p.normal("$" + label + "Ref = &$" + label + "X; " + read(y, "Y"))
    p.normal("$_ref = &$" + label + "Y; $" + label + "Eq = <Option<&T> as PartialEq>::eq(move $"
             + label + "Ref, move $_ref)")
    p.branch("no", flag=label + "Eq")


def check_masks(text):
    op = "HashSet::<R, H>::contains::<R>(copy _2, copy $_r)"
    for i in range(2):
        p = graph(text, ROOT + GUARDS + f"::{{closure#{i}}}")
        first = "$_r = no_retag copy (_1.0: &R); "
        if i == 0:
            p.normal(first + "_0 = " + op)
        else:
            p.normal(first + "$hit = " + op)
            p.branch("miss", flag="hit")
            p.block("$_r = no_retag copy (_1.1: &R); _0 = " + op + " -> [return: @end, unwind continue];")
            p.at("miss").block("_0 = const false; goto -> @end;")
            p.at("end")
        p.block("return;")
        complete(p)


def conditions(text):
    check_masks(text)
    p = dispatch(text, GUARDS, ("MuxTest", "Both"))
    p.at("no").block("_0 = Vec::<R>::new() -> [return: @end, unwind continue];")
    p.at("mux").normal(args("Mux", True) + "$_test = MuxTest { condition: copy $condRef }; "
                       "$ok = Option::<&HashSet<R, H>>::is_none_or::<MuxTest>(copy _3, move $_test)")
    p.branch("no", flag="ok")
    for key in ("yes", "alt"):
        same_type(p, "mux" + key, "out", key)
    candidates(p, "cond", ["cond"], args("Mux", False))
    for tag in ("logic", "bit"):
        p.at(tag).normal(args("Binary", True) + "$_l = copy $lhsRef; $_r = copy $rhsRef; "
                         "$_t = Both { lhs: move $_l, rhs: move $_r }; $" + tag + "Test = "
                         "Option::<&HashSet<R, H>>::is_none_or::<Both>(copy _3, move $_t)")
        p.branch("no", flag=tag + "Test")
        width(text, p, GUARDS, "dst", tag)
        for key in ("lhs", "rhs"):
            same_type(p, tag + key, "dst", key)
        p.block(args("Binary", False) + "goto -> @gate;")
    p.at("gate").normal("$_l = &$lhs; $_r = &$rhs; $eq = <R as PartialEq>::eq(move $_l, move $_r)")
    p.branch("pair", flag="eq")
    candidates(p, "single", ["lhs"])
    candidates(p.at("pair"), "pair", ["lhs", "rhs"])
    p.at("end").block("return;")
    complete(p)


def clone(text):
    check_inputs(text, CLONE, inst="_1", dst="_2", replacements="_3")
    p = graph(text, CLONE, ("Update",))
    p.normal("$effect = effects::<impl I>::has_side_effects(copy _1)")
    p.branch("pure", "reject", flag="effect")
    p.at("reject").block("_0 = Option::<I>::None; goto -> @end;")
    p.at("pure").normal("$copy = <I as Clone>::clone(copy _1)")
    p.call("$_dst = &mut $copy; $_r = Update { replacements: copy _3 }; "
           "$_out = effects::<impl I>::for_each_use_mut::<Update>(move $_dst, move $_r)")
    p.call("$_dst = &mut $copy; $r = effects::<impl I>::defined_register_mut(move $_dst)")
    p.call("$o = <Option<&mut R> as Try>::branch(move $r)")
    p.block("$_d = discriminant($o); switchInt(move $_d) -> [0: @ok, 1: @none, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("ok").block("$_out = move (($o as Continue).0: &mut R); (*$_out) = copy _2; "
                     "$_new = move $copy; _0 = Option::<I>::Some(move $_new); goto -> @end;")
    p.at("none").call("_0 = <Option<I> as FromResidual<Option<!>>>::from_residual(const Option::<!>::None)")
    p.block("drop($copy) -> [return: @end, unwind continue];")
    p.at("end").block("return;")
    complete(p)
    p = graph(text, CLONE + "::{closure#0}")
    p.normal("$_map = no_retag copy ((*_1).0: &Map); $_reg = &(*_2); "
             "$v = HashMap::<R, R, H>::get::<R>(copy $_map, move $_reg)")
    p.option("v", "no")
    p.block("$_r = no_retag copy (($v as Some).0: &R); $_id = copy (*$_r); (*_2) = copy $_id; "
            "_0 = const (); goto -> @end;")
    p.at("no").block("_0 = const (); goto -> @end;")
    p.at("bad").block("unreachable;")
    p.at("end").block("return;")
    complete(p)


OVERFLOW = '"attempt to compute `{} + {}`, which would overflow"'


def zero(text):
    p = graph(text, BUILD + "::{closure#0}")
    counter = "no_retag copy (_1.0: &mut usize); "
    p.block("$_n = " + counter + "$next = AddWithOverflow(copy (*$_n), const 1_usize); $_k = " + counter +
            "assert(!move ($next.1: bool), " + OVERFLOW +
            ", copy (*$_k), const 1_usize) -> [success: @_next, unwind continue];")
    p.normal("$_n = " + counter + "(*$_n) = move ($next.0: usize); $_k = " + counter +
             "$_id = copy (*$_k); _0 = R(move $_id); $types = no_retag copy (_1.1: &mut Types); "
             "$_a = no_retag copy (_1.1: &mut Types); $_m = &(*$_a); $_r = no_retag copy (_1.2: &R); "
             "$ty = <Types as Index<&R>>::index(move $_m, copy $_r)")
    p.normal("$new = <T as Clone>::clone(copy $ty)")
    p.normal("$_old = HashMap::<R, T, H>::insert(copy $types, copy _0, move $new)")
    p.normal("$output = no_retag copy (_1.3: &mut Vec<I>); $v = SIRValue::new::<u8>(const %literal)")
    p.normal("$_i = SIRInstruction::<RegionedAbsoluteAddrBase<StateObjectId>>::Imm(copy _0, move $v); "
             "$_r = Vec::<I>::push(copy $output, move $_i)")
    p.block("return;")
    complete(p)
    return p.bound["literal"].removesuffix("_u8")


def arguments(text):
    p = graph(text, BUILD + "::{closure#1}")
    p.normal("$_m = no_retag copy ((*_1).0: &Map); $v = HashMap::<R, R, H>::get::<R>(copy $_m, copy _2)")
    p.normal('$_msg = const "' + MESSAGES[3] + '"; $x = Option::<&R>::expect(move $v, move $_msg)')
    p.block("_0 = copy (*$x); return;")
    complete(p)


def arm_loop(p):
    for field, dest, first in [("owned", "own", 7), ("muxes", "choose", 5), ("clones", "start", 10)]:
        pre = "$drop = const false; " if field == "owned" else ""
        p.block(pre + "switchInt(copy _4) -> [0: @" + field + "No, otherwise: @_next];")
        p.block("$" + field + f" = &((*_3).{first}: Set); goto -> @" + dest + ";")
        p.at(field + "No").block(f"$_s = &((*_3).{first + 1}: Set); $" + field + " = copy $_s; goto -> @" + dest + ";")
        p.at(dest)
    p.normal("$drop = const true; $out = Vec::<I>::new()")
    p.call("$table = <Map as Default>::default()")
    p.call("$zero = Option::<R>::None; $_xs = &((*_2).2: Vec<I>); $slice = <Vec<I> as Deref>::deref(move $_xs)")
    p.call("$iter = core::slice::<impl [I]>::iter(copy $slice)")
    it = "std::slice::Iter<'_, I>"
    enum = f"Enumerate<{it}>"
    take = f"std::iter::Take<{enum}>"
    skip = f"Skip<{take}>"
    p.call(f"$enum = <{it} as Iterator>::enumerate(move $iter)")
    p.call(f"$_end = copy ((*_3).2: usize); $take = <{enum} as Iterator>::take(move $enum, move $_end)")
    p.call(f"$_start = copy ((*_3).1: usize); $skip = <{take} as Iterator>::skip(move $take, move $_start)")
    p.call(f"$it = <{skip} as IntoIterator>::into_iter(move $skip)")
    p.block("$walk = move $it; goto -> @loop;")
    p.at("loop").call(f"$_it = &mut $walk; $item = <{skip} as Iterator>::next(copy $_it)")
    p.block("$_d = discriminant($item); switchInt(move $_d) -> [0: @done, 1: @_next, otherwise: @bad];")
    unpack = ("$index = copy ((($item as Some).0: (usize, &I)).0: usize); "
              "$inst = copy ((($item as Some).0: (usize, &I)).1: &I); ")
    for name, no, yes in [("owned", "_next", "copy"), ("clones", "maybe", "copy"), ("muxes", "loop", "mux")]:
        if name == "muxes":
            p.at("maybe")
        p.call(unpack + "$_set = copy $" + name + "; $_i = &$index; $" + name +
               "Hit = HashSet::<usize, H>::contains::<usize>(move $_set, copy $_i)")
        p.branch(no, yes, flag=name + "Hit")
        unpack = ""


def copy_entry(p):
    p.at("copy").call("$def = shared::def_reg::<RegionedAbsoluteAddrBase<StateObjectId>>(copy $inst)")
    p.call('$_msg = const "' + MESSAGES[0] + '"; $old = Option::<R>::expect(move $def, move $_msg)')
    p.block("$sum = AddWithOverflow(copy (*_5), const 1_usize); assert(!move ($sum.1: bool), "
            + OVERFLOW + ", copy (*_5), const 1_usize) -> [success: @_next, unwind: @_cleanup];")
    p.call("(*_5) = move ($sum.0: usize); $_v = copy (*_5); $new = R(move $_v); $types = &mut ((*_1).2: Types); "
           "$_t = &((*_1).2: Types); $_r = &$old; $oldType = <Types as Index<&R>>::index(move $_t, copy $_r)")
    p.call("$ty = <T as Clone>::clone(copy $oldType)")
    p.call("$_prev = HashMap::<R, T, H>::insert(move $types, copy $new, move $ty)")
    p.call("$instructions = &mut $out; $_map = &$table; "
           "$copyInst = same_predicate::clone_pure_instruction(copy $inst, copy $new, copy $_map)")
    p.call('$_msg = const "' + MESSAGES[1] + '"; $pure = Option::<I>::expect(move $copyInst, move $_msg)')
    p.call("$_r = Vec::<I>::push(move $instructions, move $pure)")
    p.call("$_t = &mut $table; $_prev = HashMap::<R, R, H>::insert(move $_t, copy $key, copy $value)")
    p.block("goto -> @loop;")
    ids = {p.bound[k]: k for k in ("old", "new")}
    return ids[p.bound["key"]], ids[p.bound["value"]]


def mux_entry(p):
    p.at("mux").call("$_eu = &(*_1); $_cond = copy ((*_3).3: R); "
                      "$conditional = conditional_source(move $_eu, copy $inst, move $_cond)")
    p.call('$_msg = const "' + MESSAGES[2] + '"; '
           "$src = Option::<ConditionalSource>::expect(move $conditional, move $_msg)")
    p.call("$selected = ConditionalSource::selected(copy $src, copy _4)")
    p.block("$_d = discriminant($selected); switchInt(move $_d) -> [0: @valueArm, 1: @zeroArm, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("valueArm").call("$v = copy (($selected as Value).0: R); $_t = &$table; $_r = &$v; "
                          "$opt = HashMap::<R, R, H>::get::<R>(move $_t, copy $_r)")
    p.call("$reg = Option::<&R>::copied(move $opt)")
    p.call("$use = Option::<R>::unwrap_or(move $reg, copy $v)")
    p.block("goto -> @record;")
    p.at("zeroArm").call("$_z = &mut $zero; $_m = &mut ((*_1).2: Types); $_d = &($src.0: R); $_v = &mut $out; "
                         "$_init = Init { reg_counter: copy _5, eu__register_map: move $_m, source__dst: move $_d, "
                         "instructions: move $_v }; $slot = Option::<R>::get_or_insert_with::<Init>(move $_z, move $_init)")
    p.block("$use = copy (*$slot); goto -> @record;")
    p.at("record").call("$_m = &mut $table; $_d = copy ($src.0: R); $_r = copy $use; "
                         "$_prev = HashMap::<R, R, H>::insert(move $_m, move $_d, move $_r)")
    p.block("goto -> @loop;")


def from_mir(text):
    conditions(text)
    clone(text)
    arguments(text)
    check_inputs(text, BUILD, eu="_1", original="_2", plan="_3", true_arm="_4", reg_counter="_5")
    p = graph(text, BUILD, ("Init", "Argument"))
    arm_loop(p)
    entry = copy_entry(p)
    mux_entry(p)
    p.at("done").call("$_v = &((*_3).12: Vec<R>); $vregs = <Vec<R> as Deref>::deref(move $_v)")
    p.call("$live = core::slice::<impl [R]>::iter(copy $vregs)")
    p.call("$_t = &$table; $_arg = Argument { replacements: move $_t }; "
           "$mapping = <std::slice::Iter<'_, R> as Iterator>::map::<R, Argument>(move $live, move $_arg)")
    p.call("$args = <Map<std::slice::Iter<'_, R>, Argument> as Iterator>::collect::<Vec<R>>(move $mapping)")
    p.call("$drop = const false; $_v = move $out; _0 = (move $_v, copy $args); drop($table)")
    p.block("$drop = const false; return;")
    complete(p)
    return select(text), *choose(text), entry, zero(text)


def emit(rules):
    fields, mux, payload, entry, value = rules
    side = {"true": "arms.1", "false": "arms.2"}
    other = {"lhs": "inputs.1", "rhs": "inputs.2"}
    slot = {"old": "names.1", "new": "names.2"}
    return f"""
namespace Optimizer.Projected.Specialize

def arm (edge : Bool) := if edge then {fields[0]} else {fields[1]}
def source (edge : Bool) (arms : Nat × Nat) := if edge then {side[mux[0]]} else {side[mux[1]]}
def other (right : Bool) (inputs : Nat × Nat) := if right then {other[payload[1]]} else {other[payload[0]]}
def insert (names : Nat × Nat) := ({slot[entry[0]]},{slot[entry[1]]})
def literal := {value}

theorem selected_arm (b : Bool) : arm b = b := by cases b <;> rfl
theorem selected_value (b : Bool) (x y : Nat) : source b (x,y) = if b then x else y := by rfl
theorem selected_input (b : Bool) (x y : Nat) : other b (x,y) = if b then x else y := by rfl
theorem clone_binding (x y : Nat) : insert (x,y) = (x,y) := by rfl
theorem shared_zero : literal = 0 := by rfl

#print axioms selected_arm
#print axioms selected_value
#print axioms selected_input
#print axioms clone_binding
#print axioms shared_zero
end Optimizer.Projected.Specialize
"""
