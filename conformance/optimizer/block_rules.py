"""Read the two block memory scans and the OptimizeBlocks stage order.

The distinction between a load and a stored value is consumed twice.
Reusing a load preserves the Load conversion. A commit copies raw memory
and cannot get its mask from a narrow two-state Load.
"""

import re

from typed_rules import PathReader, blocks, check_inputs, closure_type, find, headers, match, unique, integer_constant

CACHE = "block_opt"
ORDER = "optimize_block"
SUBSUME = "subsume_static_loads"
ELIMINATE = "eliminate_redundant_loads"
ACCESS = {"Loaded": "true", "Stored": "false"}
GROUP = {"loads": "combine", "stores": "stores"}


def source_body(path, name):
    raw = unique(re.findall(
        r"(?ms)^( *)(?:pub[^\n]*)?fn " + name + r"\b[^{]*\{(.*?)^\1\}", path.read_text()), name)[1]
    result = re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", raw))
    if result.count("{") != result.count("}"):
        raise ValueError(f"unbalanced function {name}")
    return result


def outer_source(one, path):
    body = source_body(path, "run")
    inline, negate, limit = one(
        r"^letskip_final_schedule=self\.skip_final_schedule;letclear=proven_clear_registers\(eu,options\);"
        r"letplanes=LoadPlanes\{four_state:options\.four_state,clear:clear\.as_ref\(\),\};"
        r"letmutreplacement_map=HashMap::default\(\);.*?foridinblock_ids\{"
        r"letblock=eu\.blocks\.get_mut\(&id\)\.unwrap\(\);"
        r"optimize_block\(block,&muteu\.register_map,&mutreplacement_map,&mutreg_counter,"
        r"(true|false),&self\.element_widths,planes,\);\}"
        r"if!replacement_map\.is_empty\(\)\{.*?batch_replace_in_inst\(inst,&final_map\);\}"
        r"batch_replace_in_terminator\(&mutblock\.terminator,&final_map\);\}\}"
        r"if(!?)skip_final_schedule\{forblockineu\.blocks\.values_mut\(\)\{"
        r"schedule_instructions\(&mutblock\.instructions,(\d+)\);\}\}$", body)
    return inline, bool(negate), limit


def from_source(_function, one, path, outer):
    call = (r"coalesce_static_(loads|stores)\(&mutblock\.instructions,register_map,"
            r"reg_counter,element_widths,\);")
    limit, first, second, last, negate = one(
        r"^constMAX_INFLIGHT_LOADS:usize=(\d+);" + call * 2 +
        r"subsume_static_loads\(&mutblock\.instructions,register_map,planes\.four_state\);"
        r"letmutlocal_replacement_map=HashMap::default\(\);"
        r"eliminate_redundant_loads\(&mutblock\.instructions,&mutlocal_replacement_map,register_map,planes,\);"
        + call + r"for\(from,to\)inlocal_replacement_map\{unit_replacement_map\.insert\(from,to\);"
        r"replace_reg_in_terminator\(&mutblock\.terminator,from,to\);\}"
        r"if(!?)skip_final_schedule\{schedule_instructions\(block\.instructions\.as_mut_slice\(\),"
        r"MAX_INFLIGHT_LOADS\);\}$", source_body(path, ORDER))
    load = one(
        r"^matchself\{Self::Loaded\(reg,width\)=>Some\(\(reg,width\)\),"
        r"Self::Stored\(reg,width\)=>\{can_forward_planes\((!?)planes\.four_state,width,reg,planes\.clear,?\)"
        r"\.then_some\(\(reg,width\)\)\}\}$", source_body(path, "for_load"))
    cmp, cutoff = one(
        r"^matchself\{Self::Stored\(reg,width\)=>Some\(\(reg,width\)\),"
        r"Self::Loaded\(reg,width\)=>\(four_state\|\|width(>|>=)(\d+)\)"
        r"\.then_some\(\(reg,width\)\),\}$", source_body(path, "for_commit"))
    wider = one(
        r"\.containing\(offset,end\)\.filter\(\|load\|\{load\.load_width(>|>=)width"
        r"&&same_load_planes\(four_state,load\.load_width,width\)&&match",
        source_body(path, SUBSUME))
    body = source_body(path, ELIMINATE)
    one(r"known_values\.get\(addr\)\.and_then\(\|values\|values\.get\(offset\)\)"
        r"\.and_then\(\|entry\|entry\.for_load\(planes\)\)&&existing_width==\*width"
        r"&&register_map\.get\(&existing_reg\)\.zip\(register_map\.get\(dst\)\)"
        r"\.is_some_and\(\|\(existing,destination\)\|existing==destination\)"
        r"\{replacement_map\.insert\(\*dst,existing_reg\);continue;\}", body)
    one(r"known_values\.get\(src_addr\)\.and_then\(\|values\|values\.get\(offset\)\)"
        r"\.and_then\(\|entry\|entry\.for_commit\(planes\.four_state\)\)&&src_width==\*width"
        r"&&register_map\.get\(&src_reg\)==Some\(&RegisterType::Logic\{width:\*width\}\)", body)
    records = tuple(ACCESS[one(r"\.insert\(offset\.clone\(\),Cached::(\w+)\(" +
                               re.escape(name) + r",\*width\)\);", body)]
                    for name in ("*dst", "*src", "src_reg"))
    return ((limit, GROUP[first], GROUP[second], GROUP[last], bool(negate)),
            (bool(load), cmp == ">", cutoff, wider == ">"), records, outer_source(one, outer))


REG = "celox_sir::RegisterId"
PAIR = f"({REG}, usize)"
HASH = "BuildHasherDefault<FxHasher>"
HASH_FULL = "std::hash::BuildHasherDefault<fxhash::FxHasher>"
MAP = f"std::collections::HashMap<{REG}, {REG}, {HASH}>"
REF = "$v = &mut ((*_1).2: std::vec::Vec<celox_sir::SIRInstruction<A>>); "
ADDRESS = "RegionedAbsoluteAddrBase<StateObjectId>"
CALL = " -> [return: @next, unwind: @cleanup];"


def cache_method(name):
    def resolve(text):
        return unique((h[3:-1] for h in headers(text)
                       if h.startswith("fn block_opt::<impl ") and h.endswith("::" + name + "(")), name)
    return resolve


def run_name(text):
    return unique((h[3:-1] for h in headers(text)
                   if h.startswith("fn pass_optimize_blocks::<impl ") and h.endswith("::run(")), "OptimizeBlocks")


def integer(value):
    if not re.fullmatch(r"\d+_usize", value):
        raise ValueError(f"expected a constant usize, found {value}")
    return value.removesuffix("_usize")


def check_order(text):
    p = PathReader(blocks(text, ORDER))
    group = "$_v = %group::<A>(copy $_ref, copy _2, copy _4, copy _6)"
    lhs = REF.replace("$v", "$_ref")

    def coalesce(key, flag="", unwind=False):
        (p.call if unwind else p.normal)(flag + lhs + group.replace("%group", "%" + key))
        selected = p.bound[key]
        return {"coalesce_static_loads": "combine", "coalesce_static_stores": "stores"}[selected]

    a = coalesce("first", "$drop = const false; ")
    b = coalesce("second")
    p.normal(lhs + "$slice = <Vec<celox_sir::SIRInstruction<A>> as DerefMut>::deref_mut(copy $_ref)")
    p.normal("$_r = &(*_2); $_f = copy (_7.0: bool); "
             "$_v = subsume_static_loads::<A>(copy $slice, move $_r, move $_f)")
    p.normal(f"$drop = const true; $local = <{MAP} as Default>::default()")
    p.call(lhs + "$_t = &mut $local; $_r = &(*_2); "
           "$_v = eliminate_redundant_loads::<A>(copy $_ref, copy $_t, move $_r, copy _7)")
    c = coalesce("last", unwind=True)
    p.call(f"$drop = const false; $_x = move $local; $it = <{MAP} as IntoIterator>::into_iter(move $_x)")
    p.block("$iter = move $it; goto -> @again;")
    p.at("again").call("$_t = &mut $iter; $item = <std::collections::hash_map::IntoIter<"
                       + REG + ", " + REG + "> as Iterator>::next(copy $_t)")
    p.block("$_d = discriminant($item); switchInt(move $_d) -> [0: @exit, 1: @write, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("write").call(f"$src = copy ((($item as Some).0: ({REG}, {REG})).0: {REG}); "
                       f"$dst = copy ((($item as Some).0: ({REG}, {REG})).1: {REG}); "
                       f"$_i = std::collections::HashMap::<{REG}, {REG}, {HASH}>::insert(copy _3, copy $src, copy $dst)")
    p.call("$_k = &mut ((*_1).3: celox_sir::SIRTerminator); "
           "$_v = replace_reg_in_terminator(copy $_k, copy $src, copy $dst)")
    p.block("goto -> @again;")
    p.at("exit").call("drop($iter)")
    p.block("switchInt(copy _5) -> [0: @no, otherwise: @yes];")
    skips = p.graph[p.bound["yes"]].startswith("_0 = const ();")
    p.at("no" if skips else "yes").call(lhs + "$rows = Vec::<celox_sir::SIRInstruction<A>>::as_mut_slice(move $_ref)")
    p.call("$_v = schedule_instructions::<A>(copy $rows, const optimizer::passes::memory::block_opt::"
           "optimize_block::MAX_INFLIGHT_LOADS)")
    p.block("_0 = const (); goto -> @done;")
    p.at("yes" if skips else "no").block("_0 = const (); goto -> @done;")
    p.at("done").block("$drop = const false; return;")
    check_inputs(text, ORDER, block="_1", register_map="_2", unit_replacement_map="_3", reg_counter="_4",
                 skip_final_schedule="_5", element_widths="_6", planes="_7", local_replacement_map=p.bound["local"])
    limit = integer_constant(text, "MAX_INFLIGHT_LOADS")
    return limit, a, b, c, skips

CLEAR = f"std::option::Option<&std::collections::HashSet<{REG}, {HASH_FULL}>>"
PLANES = "optimizer::passes::memory::block_opt::LoadPlanes<'_>"
COMP = {"Gt": True, "Ge": False}


def read_guard(text, load):
    name = cache_method("for_load" if load else "for_commit")(text)
    check_inputs(text, name, **{"self": "_1", "planes" if load else "four_state": "_2"})
    p = PathReader(blocks(text, name))
    p.block("$_d = discriminant(_1); switchInt(move $_d) -> [0: @Loaded, 1: @Stored, otherwise: @bad];")
    p.at("bad").block("unreachable;")

    def unpack(tag):
        p.at(tag)
        return f"$_r = copy ((_1 as {tag}).0: {REG}); $_w = copy ((_1 as {tag}).1: usize); "

    p.block(unpack("Loaded" if load else "Stored") +
            f"$_t = (copy $_r, copy $_w); _0 = Option::<{PAIR}>::Some(move $_t); goto -> @done;")
    fields = unpack("Stored" if load else "Loaded").replace("$_r", "$reg").replace("$_w", "$width")
    if load:
        prefix = fields + "$_f = copy (_2.0: bool); "
        invert = " = Not(" in p.graph[p.label]
        if invert:
            prefix += "$_neg = Not(move $_f); "
        p.normal(prefix + f"$_c = copy (_2.1: {CLEAR}); "
                 "$test = can_forward_planes(move " + ("$_neg" if invert else "$_f") +
                 ", copy $width, copy $reg, move $_c)")
        data = (invert,)
    else:
        p.block(fields + "switchInt(copy _2) -> [0: @_next, otherwise: @four];")
        p.block("$test = %op(copy $width, const %limit); goto -> @join;")
        p.at("four").block("$test = const true; goto -> @join;")
        p.at("join")
        data = COMP[p.bound["op"]], integer(p.bound["limit"])
    p.block(f"$_v = (copy $reg, copy $width); _0 = core::bool::<impl bool>::then_some::<{PAIR}>"
            "(move $test, move $_v) -> [return: @done, unwind continue];")
    p.at("done").block("return;")
    if p.seen != set(p.graph):
        raise ValueError(f"unexpected basic blocks in {name}")
    return data


def slice_guard(text):
    name = SUBSUME + "::{closure#1}::{closure#0}"
    p = PathReader(blocks(text, name))
    p.block("$_l = no_retag copy (*_2); $_w = copy ((*$_l).2: usize); "
            "$_r = no_retag copy ((*_1).0: &usize); $_n = copy (*$_r); "
            "$_d = %op(move $_w, move $_n); switchInt(move $_d) -> [0: @no, otherwise: @_next];")
    p.normal("$_p = no_retag copy ((*_1).1: &bool); $_f = copy (*$_p); "
             "$_l = no_retag copy (*_2); $_w = copy ((*$_l).2: usize); "
             "$_r = no_retag copy ((*_1).0: &usize); $_n = copy (*$_r); "
             "$check = same_load_planes(move $_f, move $_w, move $_n)")
    p.branch("no", "types", flag="check")
    p.at("no").block("_0 = const false; goto -> @done;")
    p.at("done").block("return;")
    return COMP[p.bound["op"]]


def access_closure(text, graph, load):
    method, index, field, ty, arg = (
        ("for_load", 1, "planes", PLANES, "_4") if load else
        ("for_commit", 4, "planes__four_state", "bool", "(_4.0: bool)"))
    name = ELIMINATE + "::{closure#" + str(index) + "}"
    closure = closure_type(text, name)
    caller = match(find(graph, closure).replace(closure, "Closure"),
                   f"$ref = &{arg}; $c = Closure {{ {field}: move $ref }}; "
                   f"$value = Option::<Cached>::and_then::<{PAIR}, Closure>"
                   "(move $entry, move $c)" + CALL)
    p = PathReader(blocks(text, name))
    p.normal(f"$_p = no_retag copy (_1.0: &{ty}); $_x = copy (*$_p); "
             f"_0 = Cached::{method}(copy _2, move $_x)")
    p.block("return;")
    pos = PathReader(graph)
    pos.bound.update(caller)
    pos.at("next").option("value", "no")
    pos.block(f"$reg = copy ((($value as Some).0: {PAIR}).0: {REG}); "
              f"$_w = copy ((($value as Some).0: {PAIR}).1: usize); "
              "$_n = copy (*$width); $_same = Eq(copy $_w, move $_n); "
              "switchInt(move $_same) -> [0: @no, otherwise: @_next];")
    pos.call("$_r = &$reg; $_t = std::collections::HashMap::<" + REG +
             ", celox_sir::RegisterType, " + HASH + ">::get::<" + REG + ">(copy _3, copy $_r)")
    return pos.bound["reg"], pos.bound["width"]


def check_records(text):
    graph = blocks(text, ELIMINATE)
    existing, loaded = access_closure(text, graph, True)
    replay, copied = access_closure(text, graph, False)
    check_inputs(text, ELIMINATE, planes="_4", existing_reg=existing, src_reg=replay)
    rows = [row for row in graph.values() if "Cached::" in row]
    if len(rows) != 3:
        raise ValueError("expected a cache update for each kind of memory write and load")
    tags = {}
    for row in rows:
        direct = "Cached::" in row and "(copy " + replay + ", move " in row
        prefix = "" if direct else "$tmp = copy (*$reg); "
        args = "copy " + replay if direct else "move $tmp"
        m = match(row, prefix + "$w = copy (*$width); $record = Cached::%tag(" + args +
                  ", move $w); $write = KnownAddressValues::insert(copy $cache, move $offset, move $record)" + CALL)
        key = "src_reg" if direct else ("dst" if m["width"] == loaded else "src")
        if direct and copied != m["width"]:
            raise ValueError("commit replay width is not the checked width")
        check_inputs(text, ELIMINATE, **{key: replay if direct else m["reg"], "width": m["width"]})
        tags[key] = ACCESS[m["tag"]]
    return tuple(tags[k] for k in ("dst", "src", "src_reg"))


def at_call(path, callee):
    path.label = unique((key for key, row in path.graph.items() if " = " + callee in row), callee)
    return path


def check_outer(text):
    name = run_name(text)
    p = PathReader(blocks(text, name))
    addr = "celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>"
    inst = f"celox_sir::SIRInstruction<{addr}>"
    blocks_ty = (f"std::collections::HashMap<celox_sir::BlockId, celox_sir::BasicBlock<{addr}>, "
                 f"{HASH_FULL}>")
    pair = f"celox_sir::BlockId, celox_sir::BasicBlock<{ADDRESS}>"
    values = f"std::collections::hash_map::ValuesMut<'_, {pair}>"
    p.normal("$drop = const false; $skip = copy ((*_1).0: bool); $_eu = &(*_2); "
             "$clear = proven_clear_registers(move $_eu, copy _3)")
    p.call("$four = copy ((*_3).1: bool); $_c = &$clear; "
           f"$known = Option::<std::collections::HashSet<{REG}, {HASH}>>::as_ref(move $_c)")
    p.call("$planes = LoadPlanes::<'_> { four_state: move $four, clear: move $known }; "
           f"$map = <{MAP} as Default>::default()")
    at_call(p, f"Option::<&mut celox_sir::BasicBlock<{ADDRESS}>>::unwrap").call(
        f"$block = Option::<&mut celox_sir::BasicBlock<{ADDRESS}>>::unwrap(move $_value)")
    p.call(f"$types = &mut ((*_2).2: std::collections::HashMap<{REG}, celox_sir::RegisterType, {HASH_FULL}>); "
           "$replacements = &mut $map; $counter = &mut $nextReg; "
           f"$_elem = &((*_1).1: std::sync::Arc<std::collections::HashMap<{addr}, usize, {HASH_FULL}>>); "
           f"$widths = <std::sync::Arc<std::collections::HashMap<{ADDRESS}, usize, {HASH}>> as Deref>"
           "::deref(copy $_elem)")
    p.call(f"$_v = optimize_block::<{ADDRESS}>(copy $block, copy $types, copy $replacements, "
           "copy $counter, const %inline, copy $widths, copy $planes)")
    if p.bound["inline"] not in {"true", "false"}:
        raise ValueError("invalid scheduling argument")
    at_call(p, MAP.replace("Map<", "Map::<") + "::is_empty").call(
        "$_r = &$map; $empty = " + MAP.replace("Map<", "Map::<") + "::is_empty(move $_r)")
    p.block("switchInt(move $empty) -> [0: @_next, otherwise: @schedule];")
    p.call(f"$final = <{MAP} as Default>::default()")
    at_call(p, "batch_replace_in_inst(").call(
        f"$_i = move (($_x as Some).0: &mut {inst}); $_m = &$final; "
        "$_v = batch_replace_in_inst(copy $_i, copy $_m)")
    at_call(p, "batch_replace_in_terminator(").call(
        "$_t = &mut ((*$_b).3: celox_sir::SIRTerminator); $_m = &$final; "
        "$_v = batch_replace_in_terminator(copy $_t, copy $_m)")
    p.label = unique((key for key, row in p.graph.items()
                      if row.startswith("drop(" + p.bound["final"] + ")")), "drop final map")
    p.block("drop($final) -> [return: @schedule, unwind: @_cleanup];")
    p.at("schedule").block("switchInt(copy $skip) -> [0: @no, otherwise: @yes];")
    skips = p.graph[p.bound["yes"]].startswith("_0 = const ();")
    p.at("no" if skips else "yes").call(
        f"$_b = &mut ((*_2).1: {blocks_ty}); "
        f"$vs = std::collections::HashMap::<{pair}, {HASH}>::values_mut(move $_b)")
    p.call(f"$it = <{values} as IntoIterator>::into_iter(move $vs)")
    p.block("$rows = move $it; goto -> @again;")
    p.at("again").call(f"$_i = &mut $rows; $item = <{values} as Iterator>::next(copy $_i)")
    p.block("$_d = discriminant($item); switchInt(move $_d) -> [0: @stop, 1: @_next, otherwise: @bad];")
    p.call(f"$_b = move (($item as Some).0: &mut celox_sir::BasicBlock<{addr}>); "
           f"$_r = &mut ((*$_b).2: std::vec::Vec<{inst}>); "
           f"$slice = <Vec<celox_sir::SIRInstruction<{ADDRESS}>> as DerefMut>::deref_mut(copy $_r)")
    p.call(f"$_v = schedule_instructions::<{ADDRESS}>(copy $slice, const %limit)")
    p.block("goto -> @again;")
    p.at("stop").block("_0 = const (); goto -> @done;")
    p.at("yes" if skips else "no").block("_0 = const (); goto -> @done;")
    p.at("done").call("$drop = const false; drop($map)")
    check_inputs(text, name, self="_1", eu="_2", options="_3", skip_final_schedule=p.bound["skip"],
                 clear=p.bound["clear"], planes=p.bound["planes"], block=p.bound["block"],
                 replacement_map=p.bound["map"], final_map=p.bound["final"], reg_counter=p.bound["nextReg"])
    return p.bound["inline"], skips, integer(p.bound["limit"])


def from_mir(text):
    guards = read_guard(text, True) + read_guard(text, False) + (slice_guard(text),)
    return check_order(text), guards, check_records(text), check_outer(text)
def emit(data):
    (limit, a, b, c, skip), (invert, raw, cutoff, wider), (read, store, replay), outer = data
    inline, omit, final_limit = outer
    end_condition = "skip" if omit else "!skip"
    mode = "(!four)" if invert else "four"
    commit_op = ">" if raw else "≥"
    slice_op = ">" if wider else "≥"
    condition = "skip" if skip else "!skip"
    return f"""
namespace Optimizer.Projected

def cacheOrigin (load commit : Bool) : Bool :=
  if load then {read} else if commit then {replay} else {store}

def cacheLoad (fromLoad four : Bool) (n : Nat) (clear : Option Bool) : Bool :=
  if fromLoad then true else forwardPlanes {mode} n clear

def cacheCommit (fromLoad four : Bool) (n : Nat) : Bool :=
  if fromLoad then four || decide (n {commit_op} {cutoff}) else true

def cacheSlice (four : Bool) (src dst : Nat) : Bool :=
  decide (src {slice_op} dst) && sameLoadPlanes four src dst

theorem cache_origin (l c) : cacheOrigin l c = l := by cases l <;> cases c <;> rfl
theorem cache_load (l f n c) :
    cacheLoad l f n c = (if l then true else forwardPlanes f n c) := by rfl
theorem cache_commit (l f n) :
    cacheCommit l f n = (if l then f || decide (n > 64) else true) := by rfl
theorem cache_slice (f s d) :
    cacheSlice f s d = (decide (s > d) && sameLoadPlanes f s d) := by rfl

inductive BlockStep where
  | combine
  | stores
  | subsume
  | eliminate
  | aliases
  | schedule (limit : Nat)
  deriving DecidableEq

def blockLocal (skip : Bool) : List BlockStep :=
  [.{a}, .{b}, .subsume, .eliminate, .{c}] ++
    if {condition} then [] else [.schedule {limit}]

theorem block_local_order (skip : Bool) :
    blockLocal skip = [.combine, .stores, .subsume, .eliminate, .stores] ++
      if skip then [] else [.schedule 8] := by rfl

def blockOrder (skip : Bool) : List BlockStep :=
  blockLocal {inline} ++ [.aliases] ++ if {end_condition} then [] else [.schedule {final_limit}]

theorem block_order (skip : Bool) :
    blockOrder skip = blockLocal true ++ [.aliases] ++
      if skip then [] else [.schedule 8] := by rfl

#print axioms block_local_order
#print axioms cache_origin
#print axioms cache_load
#print axioms cache_commit
#print axioms cache_slice
#print axioms block_order
end Optimizer.Projected
"""
