"""Extract x86 constant folding, including the loop and checked bit scans."""

import re

from arithmetic_rules import KINDS, LEAN, OPS, source_table
from constant_rules import BINARY, SYMBOL, opcode
from dce_rules import CALL, EDGE
from typed_rules import blocks, closure_type, dispatch, find, match

NAME = "constants::constant_fold"
REG = "native::mir::VReg"
PAIR = f"({REG}, u64)"
MAP = f"std::collections::HashMap::<{REG}, u64, BuildHasherDefault<FxHasher>>"
GET = MAP + f"::get::<{REG}>"
BOTH = BINARY + ("Sar",)
IMM = {"MulImm": "i32", "MulImm32": "i32", "AndImm": "u64", "AndImm32": "u32",
       "OrImm": "u64", "XorImm": "u64", "XorImm32": "u32", "ShrImm": "u8", "ShlImm": "u8", "SarImm": "u8", "BsrOr": "u8"}
SINGLE = ("BitNot", "Neg", "Popcnt", "Bsf", "Bsr")
CLOSURES = ("MulImm", "MulImm32", "And", "And32", "Or", "Or32", "Xor", "Xor32",
            "Shr", "Shl", "Sar", "AndImm", "AndImm32", "OrImm", "XorImm", "XorImm32", "ShrImm", "ShlImm", "SarImm",
            *SINGLE, "BsrOr")


def from_source(function, one, path):
    for size in ("", "32"):
        name = "fold_bin" + size
        t = "u" + (size or "64")
        value = "u64::from(op(lasu32,rasu32))" if size else "op(l,r)"
        expected = (
            f"fn{name}(consts:&HashMap<VReg,u64>,dst:VReg,lhs:VReg,rhs:VReg,op:implFn({t},{t})->{t},)"
            "->Option<(VReg,u64)>{iflet(Some(&l),Some(&r))=(consts.get(&lhs),consts.get(&rhs))"
            "{Some((dst," + value + "))}else{None}}"
        )
        one("^" + re.escape(expected) + "$", function(path, name))
    head = (
        "pub(super)fnconstant_fold(func:&mutMFunction){letmutconsts:HashMap<VReg,u64>=HashMap::default();"
        "forblockin&func.blocks{forinstin&block.insts{ifletMInst::LoadImm{dst,value}=inst{"
        "consts.insert(*dst,*value);}}}ifconsts.is_empty(){return;}letmutchanged=true;"
        "whilechanged{changed=false;forblockin&mutfunc.blocks{forinstin&mutblock.insts{letfolded=matchinst{"
    )
    end = ("_=>None,};ifletSome((dst,value))=folded{*inst=MInst::LoadImm{dst,value};"
           "consts.insert(dst,value);changed=true;}}}}}")
    arms = one("^" + re.escape(head) + "MInst::(.+)" + re.escape(end) + "$", function(path, "constant_fold"))
    rows = {}
    for arm in arms.split("MInst::"):
        tag, rest = arm.split("{", 1)
        if tag in rows:
            raise ValueError("duplicate constant arm")
        rows[tag] = rest
    if set(rows) != set(BOTH) | set(IMM) | set(SINGLE) | {"Cmp"}:
        raise ValueError("unsupported constant arm")
    operations = {}
    for tag in BOTH:
        code = rows[tag]
        if tag == "Sar":
            one("^" + re.escape("dst,lhs,rhs}=>fold_bin(&consts,*dst,*lhs,*rhs,|a,b|"
                "{ifb>=64{((aasi64)>>63)asu64}else{((aasi64)>>b)asu64}}),") + "$", code)
            operations[tag] = tag
            continue
        size, op = one(r"^dst,lhs,rhs\}=>\{fold_bin(32)?\(&consts,\*dst,\*lhs,\*rhs,(.+)\)\}$", code)
        if op.startswith("u"):
            operation = one("^u" + (size or "64") + r"::wrapping_(add|sub|mul)$", op).title()
        elif "ifb" in op:
            operation = SYMBOL[one(r"^\|a,b\|\{ifb>=64\{0\}else\{a(<<|>>)b\}\},$", op)]
        else:
            operation = SYMBOL[one(r"^\|a,b\|a([&|^])b$", op)]
        operations[tag] = operation + size
    for tag, value in {
        "MulImm": "|value|(*dst,value.wrapping_mul(*immasu64))",
        "MulImm32": "|value|(*dst,u64::from((*valueasu32).wrapping_mul(*immasu32)))",
        "AndImm": "|&v|(*dst,v&*imm)",
        "AndImm32": "|&v|(*dst,u64::from((vasu32)&*imm))",
        "OrImm": "|&v|(*dst,v|*imm)",
        "XorImm": "|&v|(*dst,v^*imm)",
        "XorImm32": "|&v|(*dst,u64::from((vasu32)^*imm))",
        "ShlImm": "|&v|(*dst,if*imm>=64{0}else{v<<*imm})",
        "ShrImm": "|&v|(*dst,if*imm>=64{0}else{v>>*imm})",
        "SarImm": "|&v|{(*dst,if*imm>=64{((vasi64)>>63)asu64}else{((vasi64)>>*imm)asu64},)}",
        "BitNot": "|&v|(*dst,!v)",
        "Neg": "|&v|(*dst,v.wrapping_neg())",
        "Popcnt": "|&v|(*dst,v.count_ones()asu64)",
        "Bsr": "|v|v.checked_ilog2().map(|bit|(*dst,u64::from(bit)))",
        "BsrOr": "|&v|{(*dst,u64::from(v.checked_ilog2().unwrap_or(u32::from(*zero_value))),)}",
    }.items():
        field = ",zero_value," if tag == "BsrOr" else ",imm" if tag in IMM else ""
        action = "and_then" if tag == "Bsr" else "map"
        rhs = f"consts.get(src).{action}({value})"
        expected = "dst,src" + field + "}=>" + ("{" + rhs + "}" if tag == "Popcnt" else rhs + ",")
        one("^" + re.escape(expected) + "$", rows[tag])
    guard = one(r"^dst,src\}=>consts\.get\(src\)\.and_then\(\|&v\|\(v(==|!=)0\)"
                r"\.then_some\(\(\*dst,v\.trailing_zeros\(\)asu64\)\)\),$", rows["Bsf"])
    compare = one(r"^dst,lhs,rhs,kind,\}=>\{iflet\(Some\(&l\),Some\(&r\)\)="
                  r"\(consts\.get\(lhs\),consts\.get\(rhs\)\)\{letresult=(matchkind\{[^{}]+\});"
                  r"Some\(\(\*dst,resultasu64\)\)\}else\{None\}\}$", rows["Cmp"])
    entries = source_table(one, "{" + compare + "}", r"(l|\(lasi64\))([!=<>]+)(r|\(rasi64\))")
    table = {}
    for k, (x, op, y) in entries.items():
        if (x == "l") != (y == "r"):
            raise ValueError("mixed comparison types")
        table[k] = x != "l", op
    return operations, table, guard


def step(g, label, pattern, bound, suffix=EDGE):
    """Follow an edge and retain shared local bindings across the path."""
    result = match(g[label], pattern + suffix, **bound)
    target = result.pop("next")
    bound.update(result)
    return target


def vector(g, start, bound, mutable, block, prefix):
    name = "MBlock" if block else "MInst"
    field = "1" if block else "2"
    base = "_1" if block else "$block"
    kind = "native::mir::" + name
    ref = "&mut " if mutable else "&"
    iterator = "IterMut" if mutable else "Iter"
    label = step(g, start, prefix + f"$ref = {ref}((*{base}).{field}: std::vec::Vec<{kind}>); "
                 f"$it = <{ref}Vec<{kind}> as IntoIterator>::into_iter(move $ref)", bound)
    loop = step(g, label, "$cursor = move $it;", bound, " goto -> @next;")
    label = step(g, loop, f"$ptr = &mut $cursor; $item = <std::slice::{iterator}<'_, {kind}> "
                 "as Iterator>::next(copy $ptr)", bound)
    branch = match(g[label], "$disc = discriminant($item); switchInt(move $disc) -> "
                   "[0: @done, 1: @some, otherwise: @bad];", **bound)
    match(g[branch["bad"]], "unreachable;")
    action = "move" if mutable else "copy"
    item = "block" if block else "inst"
    unpack = f"${item} = {action} (({bound['item']} as Some).0: {ref}{kind});"
    return loop, branch["done"], branch["some"], unpack


def traversal(g, start, prefix, mutable):
    outer, done, inside, unpack = vector(g, start, {}, mutable, True, prefix)
    inner, end, site, row = vector(g, inside, {}, mutable, False, unpack + " ")
    if outer != end:
        raise ValueError("instruction traversal exits before next block")
    return inner, done, site, row


def seed_table(g,prefix=""):
    state = match(g["bb0"], prefix + f"$known = <{MAP.replace('::<','<')} as std::default::Default>::default()" + CALL)
    inner, done, seed, row = traversal(g, state["next"], "", False)
    data = match(g[seed], row + " $disc = discriminant((*$inst)); switchInt(move $disc) -> "
                 "[%lit: @insert, otherwise: @inner];", inner=inner)
    known = state["known"]
    insert = match(g[data["insert"]], "$a = &(((*$inst) as LoadImm).0: native::mir::VReg); "
                   "$b = &(((*$inst) as LoadImm).1: u64); $p = &mut $known; "
                   f"$d = copy (*$a); $v = copy (*$b); $old = {MAP}::insert(move $p, move $d, move $v)" + EDGE,
                   inst=data["inst"], known=known)
    match(g[insert["next"]], "goto -> @inner;", inner=inner)
    return state, done


def loop(g):
    state, done = seed_table(g)
    known = state["known"]
    bound = {"known":known}
    test = step(g, done, f"$m = &$known; $flag = {MAP}::is_empty(move $m)", bound)
    test = step(g, test, "switchInt(move $flag)", bound, " -> [0: @next, otherwise: @early];")
    header = step(g, test, "$changed = const true;", bound, " goto -> @next;")
    head = step(g, header, "$cond = copy $changed; switchInt(move $cond)", bound,
                " -> [0: @end, otherwise: @next];")
    for stop in ("early", "end"):
        finish = match(g[bound[stop]], "_0 = const (); drop($known)" + CALL, known=known)
        match(g[finish["next"]], "return;")
    inner, exit_loop, site, item = traversal(g, head, bound["changed"] + " = const false; ", True)
    if exit_loop != header:
        raise ValueError("expected a fixed point loop")
    pick, targets = dispatch(g[site], item + " $disc = discriminant((*$inst));")
    args = match(g[targets[-1]], f"$pair = Option::<{PAIR}>::None; goto -> @join;")
    args.update(known=known, inst=pick["inst"])
    write = dict(args, changed=bound["changed"], again=inner)
    some = step(g, args["join"], "$disc = discriminant($pair); switchInt(move $disc)", write,
                " -> [1: @next, 0: @again, otherwise: @bad];")
    pair = "(($pair as Some).0: " + PAIR + ")"
    apply = step(g, some, f"$dst = copy ({pair}.0: {REG}); $value = copy ({pair}.1: u64); "
                 "$new = native::mir::MInst::LoadImm { dst: copy $dst, value: copy $value }; drop((*$inst))",
                 write)
    write.pop("cleanup")
    mark = step(g, apply, "(*$inst) = move $new; $p = &mut $known; "
                f"$old = {MAP}::insert(move $p, copy $dst, copy $value)", write)
    match(g[mark], "$changed = const true; goto -> @again;", **write)
    arms = {}
    for label in targets[:-1]:
        tag = re.search(r" as (\w+)\)\.0: native::mir::VReg", g[label])[1]
        if tag in arms:
            raise ValueError(f"duplicate {tag} fold")
        arms[tag] = label
    if set(arms) != set(BOTH) | set(IMM) | set(SINGLE) | {"Cmp"}:
        raise ValueError("unexpected folded arm")
    return arms, args


def fields(tag):
    names = [("dst", REG), ("x", REG)]
    if tag in BOTH or tag == "Cmp":
        names.append(("y",REG))
    if tag == "Cmp":
        names.append(("kind","native::mir::CmpKind"))
    if tag in IMM:
        names.append(("imm",IMM[tag]))
    return "".join(f"${key} = &mut (((*$inst) as {tag}).{i}: {ty}); " for i, (key, ty) in enumerate(names))


def unwrap(g, label, data):
    first = step(g, label, "$opts = (move $left, move $right); "
                 "$ld = discriminant(($opts.0: std::option::Option<&u64>)); switchInt(move $ld)",
                 data, " -> [1: @next, 0: @empty, otherwise: @bad];")
    both = step(g, first, "$rd = discriminant(($opts.1: std::option::Option<&u64>)); switchInt(move $rd)",
                data, " -> [1: @next, 0: @empty, otherwise: @bad];")
    match(g[data["bad"]], "unreachable;")
    data.update(match(g[data["empty"]], f"$pair = Option::<{PAIR}>::None; goto -> @join;", **data))
    args = ("$ra = no_retag copy ((($opts.0: std::option::Option<&u64>) as Some).0: &u64); $a = copy (*$ra); "
            "$rb = no_retag copy ((($opts.1: std::option::Option<&u64>) as Some).0: &u64); $b = copy (*$rb); ")
    return both, args


def helper(text, small):
    g = blocks(text,"fold_bin32" if small else "fold_bin")
    data = {"pair":"_0"}
    right = step(g,"bb0", f"$l = &_3; $left = {GET}(copy _1, copy $l)", data)
    check = step(g,right, f"$r = &_4; $right = {GET}(copy _1, copy $r)", data)
    both, args = unwrap(g, check, data)
    kind = "u32" if small else "u64"
    values = ("$p = copy $a as u32 (IntToInt); $q = copy $b as u32 (IntToInt); $args = (move $p, move $q); "
              if small else "$args = (copy $a, copy $b); ")
    out = "$short" if small else "$value"
    result = step(g, both, args + "$fn = &_5; " + values +
                  f"{out} = <impl Fn({kind}, {kind}) -> {kind} as Fn<({kind}, {kind})>>::call(move $fn, move $args)", data)
    if small:
        result = step(g, result, "$value = <u64 as From<u32>>::from(move $short)", data)
    match(g[result], f"$out = (copy _2, move $value); _0 = Option::<{PAIR}>::Some(move $out); goto -> @join;",**data)
    ret = match(g[data["join"]], "drop(_5)" + CALL)
    match(g[ret["next"]],"return;")


def comparison(g, label, data):
    r = step(g, label, fields("Cmp") + "$m = &$known; $l = &(*$x); "
             f"$left = {GET}(move $m, move $l)", data)
    check = step(g,r, f"$n = &$known; $r = &(*$y); $right = {GET}(move $n, move $r)", data)
    both, args = unwrap(g,check,data)
    switch = ", ".join(f"{pos}: @{key}" for pos,key in enumerate(KINDS))
    labels = match(g[both], args + "$disc = discriminant((*$kind)); switchInt(move $disc) -> [" +
                   switch + ", otherwise: @bad];", **data)
    table = {}
    for kind in KINDS:
        code = g[labels[kind]]
        signed = "as i64" in code
        pattern = ("$x64 = copy $a as i64 (IntToInt); $y64 = copy $b as i64 (IntToInt); "
                   "$cmp = %op(move $x64, move $y64);" if signed else "$cmp = %op(copy $a, copy $b);")
        row = match(code,pattern + " goto -> @done;", **data)
        table[kind] = signed, OPS[row.pop("op")]
        data.update({k:v for k,v in row.items() if k in ("done","cmp")})
    match(g[data["done"]], "$d = copy (*$dst); $flag = copy $cmp; $val = move $flag as u64 (IntToInt); "
          f"$out = (move $d, move $val); $pair = Option::<{PAIR}>::Some(move $out); goto -> @join;", **data)
    return table


SRC = "$x = copy (*_2); "
DST = "$ref = no_retag copy (_1.0: &native::mir::VReg); $d = copy (*$ref); "
END = "_0 = (move $d, move $z); return;"


def cap(name, kind):
    return (
        "$ref_" + name + f" = no_retag copy (_1.1: &{kind}); " +
        "$" + name + " = copy (*$ref_" + name + "); "
    )


def shift(g, tag):
    immediate = tag.endswith("Imm")
    arithmetic = tag.startswith("Sar")
    data = {} if immediate else {"x":"_2","y":"_3","z":"_0"}
    head = SRC + DST + cap("imm","u8") if immediate else ""
    kind = "u8" if immediate else "u64"
    y = "move $imm" if immediate else "copy $y"
    calc = step(g, "bb0", head + f"$flag = Ge({y}, const 64_{kind}); switchInt(move $flag)",
                data, " -> [0: @next, otherwise: @full];")
    assertion = ('assert(move $test, "attempt to shift %side by `{}`, which would overflow", ')
    success = ") -> [success: @next, unwind continue];"
    full = data["full"]
    if arithmetic:
        full = step(g, full, "$sign = copy $x as i64 (IntToInt); $n = const 63_i32 as u32 (IntToInt); "
                    "$test = Lt(move $n, const 64_u32); " + assertion + "const 63_i32", data, success)
        data.pop("test")
        z = "$all = Shr(move $sign, const 63_i32); $z = move $all as u64 (IntToInt);"
    else:
        z = "$z = const 0_u64;"
    data.update(match(g[full], z + " goto -> @end;", **data))
    arg = "$sx = copy $x as i64 (IntToInt); " if arithmetic else ""
    reload = cap("y","u8") if immediate else ""
    body = step(g,calc, arg + reload + f"$test = Lt(copy $y, const 64_{kind}); " +
                assertion + "copy $y", data, success)
    y = "move $y" if immediate else "copy $y"
    if arithmetic:
        match(g[body], f"$out = Shr(move $sx, {y}); $z = move $out as u64 (IntToInt); goto -> @end;", **data)
        op = "Sar"
    else:
        op = match(g[body], f"$z = %op(copy $x, {y}); goto -> @end;", **data)["op"]
    match(g[data["end"]], END if immediate else "return;",**data)
    if op not in ("Shl","Shr","Sar") or (data["side"] == "left") != (op == "Shl"):
        raise ValueError("unexpected shift instruction")
    return op


def closure(tag):
    return f"{NAME}::{{closure#{CLOSURES.index(tag)}}}"


def pair(text, g, tag, label, data):
    code = g[label]
    suffix = "32" if "fold_bin32::" in code else ""
    t = "u" + (suffix or "64")
    start = (fields(tag) + "$m = &$known; $d = copy (*$dst); $l = copy (*$x); $r = copy (*$y); "
             f"$pair = fold_bin{suffix}::<")
    args = "(copy $m, move $d, move $l, move $r, "
    if "wrapping_" in code:
        f = f"core::num::<impl {t}>::wrapping_%op"
        row = match(code,start + f"fn({t}, {t}) -> {t} {{" + f + "}>" + args + f + ")" + EDGE,**data)
        op = row["op"].title()
    else:
        name = closure(tag)
        row = match(code.replace(closure_type(text,name),"C"),
                    start + "C>" + args + "const ZeroSized: C)" + EDGE, **data)
        fn = blocks(text,name)
        if tag in ("Shr","Shl","Sar"):
            op = shift(fn, tag)
        else:
            action = match(fn["bb0"],"_0 = %action(copy _2, copy _3); return;")["action"]
            op = {"BitAnd":"And","BitOr":"Or","BitXor":"Xor"}[action]
    match(g[row["next"]],"goto -> @join;",**data)
    return op + suffix


def query(text, name, g, tag):
    data = {}
    if tag == "Bsr":
        label = step(g, "bb0", SRC + "$log = core::num::<impl u64>::checked_ilog2(move $x)",data,CALL)
        nested = name + "::{closure#0}"
        row = match(g[label].replace(closure_type(text,nested),"C"),
                    "$v = no_retag copy (_1.0: &native::mir::VReg); $f = C { dst: copy $v }; "
                    f"_0 = Option::<u32>::map::<{PAIR}, C>(move $log, move $f)" + CALL,**data)
        match(g[row["next"]],"return;")
        child = blocks(text,nested)
        out = step(child,"bb0",DST + "$z = <u64 as From<u32>>::from(copy _2)", data,CALL)
        match(child[out],END,**data)
    elif tag == "BsrOr":
        label = step(g,"bb0",SRC+DST+"$log = core::num::<impl u64>::checked_ilog2(copy $x)",data,CALL)
        label = step(g,label,cap("k","u8")+"$zero = <u32 as From<u8>>::from(move $k)",data,CALL)
        label = step(g,label,"$value = Option::<u32>::unwrap_or(move $log, move $zero)",data,CALL)
        label = step(g,label,"$z = <u64 as From<u32>>::from(move $value)",data,CALL)
        match(g[label],END,**data)
    elif tag == "Bsf":
        label = step(g,"bb0",SRC + "$guard = %op(copy $x, const 0_u64); " + DST +
                     "$value = core::num::<impl u64>::trailing_zeros(copy $x)",data,CALL)
        label = step(g,label,"$z = move $value as u64 (IntToInt); $pair = (move $d, move $z); "
                     f"_0 = core::bool::<impl bool>::then_some::<{PAIR}>(move $guard, move $pair)",data,CALL)
        match(g[label],"return;")
        return OPS[data["op"]]
    else:
        label = step(g,"bb0",SRC+DST+"$n = core::num::<impl u64>::count_ones(copy $x)",data,CALL)
        match(g[label],"$z = move $n as u64 (IntToInt); " + END,**data)


def unary(text,g,tag,label,data):
    name = closure(tag)
    call = step(g, label, fields(tag) + "$m = &$known; $k = &(*$x); "
                f"$val = {GET}(move $m, move $k)",data)
    extra = ""
    capture = ""
    if tag in IMM:
        extra = "$kref = &(*$imm); "
        capture = ", " + ("zero_value" if tag == "BsrOr" else "imm") + ": move $kref"
    method = "and_then" if tag in ("Bsr","Bsf") else "map"
    row = match(g[call].replace(closure_type(text,name),"C"),
                "$dref = &(*$dst); " + extra + "$f = C { dst: move $dref" + capture + " }; "
                f"$pair = Option::<&u64>::{method}::<{PAIR}, C>(move $val, move $f)" + EDGE,**data)
    match(g[row["next"]],"goto -> @join;",**data)
    fn = blocks(text,name)
    data = {}
    if tag in ("Bsf","Bsr","BsrOr","Popcnt"):
        return query(text,name,fn,tag)
    if tag in ("ShlImm","ShrImm","SarImm"):
        if shift(fn,tag) != tag[:-3]:
            raise ValueError("immediate shift mismatch")
    elif tag == "BitNot":
        match(fn["bb0"],SRC+DST+"$z = Not(copy $x); "+END)
    elif tag == "Neg":
        label = step(fn,"bb0",SRC+DST+"$z = core::num::<impl u64>::wrapping_neg(copy $x)",data,CALL)
        match(fn[label],END,**data)
    elif tag in ("AndImm","OrImm","XorImm"):
        op = {"AndImm": "BitAnd", "OrImm": "BitOr", "XorImm": "BitXor"}[tag]
        match(fn["bb0"],SRC+DST+cap("k","u64")+f"$z = {op}(copy $x, move $k); "+END)
    elif tag in ("AndImm32", "XorImm32"):
        op = "BitAnd" if tag == "AndImm32" else "BitXor"
        label = step(fn,"bb0",SRC+DST+"$n = copy $x as u32 (IntToInt); " + cap("k","u32") +
                     f"$a = {op}(move $n, move $k); $z = <u64 as From<u32>>::from(move $a)",data,CALL)
        match(fn[label],END,**data)
    elif tag == "MulImm":
        label = step(fn,"bb0",DST+SRC+cap("k","i32")+"$n = move $k as u64 (IntToInt); "
                     "$z = core::num::<impl u64>::wrapping_mul(move $x, move $n)",data,CALL)
        match(fn[label],END,**data)
    elif tag == "MulImm32":
        label = step(fn,"bb0",DST+SRC+"$v = move $x as u32 (IntToInt); " + cap("k","i32")+
                     "$n = move $k as u32 (IntToInt); $a = core::num::<impl u32>::wrapping_mul(move $v, move $n)",data,CALL)
        label = step(fn,label,"$z = <u64 as From<u32>>::from(move $a)",data,CALL)
        match(fn[label],END,**data)
    else:
        raise ValueError(f"unsupported x86 fold {tag}")


def from_mir(text):
    helper(text, False)
    helper(text, True)
    g = blocks(text,NAME)
    labels, base = loop(g)
    operations = {tag:pair(text,g,tag,labels[tag],base) for tag in BOTH}
    table = comparison(g,labels["Cmp"],dict(base))
    guards = {tag:unary(text,g,tag,labels[tag],dict(base)) for tag in (*SINGLE,*IMM)}
    return operations, table, guards["Bsf"]


def emit(values):
    operations, table, guard = values
    def formula(op):
        if op == "Sar":
            return "x.sshiftRight (if 64 ≤ y.toNat then 63 else y.toNat)"
        if op in ("Shr","Shl"):
            action = ">>>" if op == "Shr" else "<<<"
            return f"if 64 ≤ y.toNat then 0 else x {action} y.toNat"
        if op.endswith("32"):
            return f"(operate .{op[:-2].lower()} (x.setWidth 32) (y.setWidth 32)).setWidth 64"
        return f"operate .{op.lower()} x y"

    def compare(key):
        signed, op = table[key]
        cast = ".toInt" if signed else "" if op in ("==","!=") else ".toNat"
        name = key[0].lower() + key[1:]
        return f"  | .{name} => decide (x{cast} {LEAN[op]} y{cast})"

    rows = "\n".join(f"  | {opcode(tag)} => {formula(operations[tag])}" for tag in BOTH)
    comparisons = "\n".join(map(compare,KINDS))
    return f"""
namespace Optimizer.Projected
open Mir Mir.Arithmetic MirDce

def x86Pair (x y : Word) : Binary → Word
{rows}

def x86Test (x y : Word) : Cmp → Bool
{comparisons}

def x86Query (x : Word) : BitQuery → Option Word
  | .popcnt => some x.cpop
  | .bsf => if x {LEAN[guard]} 0 then some x.ctz else none
  | .bsr => checkedLog x

-- The verifier rejects immediate counts outside the machine range.
def x86Imm (v : Word) : Mir.Rhs → Option Word
  | .andImm k => some (v &&& k)
  | .andImm32 k => some ((v.setWidth 32 &&& k).setWidth 64)
  | .orImm k => some (v ||| k)
  | .xorImm k => some (v ^^^ k)
  | .xorImm32 k => some ((v.setWidth 32 ^^^ k).setWidth 64)
  | .shlImm k => if k.toNat < 64 then some (v <<< k.toNat) else none
  | .shrImm k => if k.toNat < 64 then some (v >>> k.toNat) else none
  | .sarImm k => if k.toNat < 64 then some (v.sshiftRight k.toNat) else none
  | _ => none

def x86Fold (known : Mir.Reg → Option Word) : Expr → Option Word
  | .binary op x y => (known x).bind fun l => (known y).map fun r => x86Pair l r op
  | .cmp k x y => (known x).bind fun l => (known y).map fun r => flag (x86Test l r k)
  | .immediate .x86 x op => (known x).bind fun v => x86Imm v op
  | .unary inv x => (known x).map fun v => if inv then ~~~v else -v
  | .query op x => (known x).bind fun v => x86Query v op
  | .bsrOr x z => (known x).map fun v => (checkedLog v).getD (z.setWidth 64)
  | .mulImm small x k => (known x).map fun v =>
    if small then (v.setWidth 32 * k).setWidth 64 else v * k.signExtend 64
  | _ => none

theorem x86_pair (x y : Word) (op : Binary) : x86Pair x y op = binary op x y := by
  cases op with
  | wide op | narrow op => cases op <;> rfl
  | shl =>
    rw [x86Pair,binary]
    split
    · exact (BitVec.shiftLeft_eq_zero (by assumption)).symm
    · rfl
  | shr =>
    rw [x86Pair,binary]
    split
    · exact (BitVec.ushiftRight_eq_zero (by assumption)).symm
    · rfl
  | sar =>
    rw [x86Pair,binary]
    split
    · exact Arithmetic.fill x (by assumption)
    · rfl

theorem x86_test (x y : Word) (k : Cmp) : x86Test x y k = test k x y := by cases k <;> rfl

theorem x86_scan (x : Word) :
    x86Query x .bsf = if x ≠ 0 then some x.ctz else none := by rfl

#print axioms x86_pair
#print axioms x86_test
#print axioms x86_scan
end Optimizer.Projected
"""
