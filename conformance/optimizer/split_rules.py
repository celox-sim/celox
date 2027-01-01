"""Read the checked parts of SplitCoalescedStoresPass.

Source matching retains the loop context. The independent compiler reader
follows the normal paths for the guard, accepted width vector, iterator
direction, chunk cut and emitted store. Register allocation and positions
are inputs to the Lean checks.
"""

from block_rules import ADDRESS, HASH_FULL, REG, at_call, integer, source_body
from typed_rules import PathReader, blocks, check_inputs, closure_type

MAIN = "split_coalesced_stores"
INST = f"celox_sir::SIRInstruction<{ADDRESS}>"
LONG = "celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>"
TRIGGER = "celox_design::TriggerIdWithKind"
PAIR = f"({REG}, usize)"
CMP = {"Gt": ">", "Ge": "≥", "Lt": "<", "Le": "≤", "Eq": "=", "Ne": "≠"}


def closure(i):
    return MAIN + "::{closure#" + str(i) + "}"


def from_source(_function, one, path):
    body = source_body(path, MAIN)
    effect, fail, cmp, target, tr, sites, cond, count = one(
        r"if(!?)inst\.is_observable\(\)\|\|(!?)inst\.may_fail\(\)\{last_observable=Some\(si\);\}"
        r"let\(addr,offset,width,src_reg,comb_capture_sites\)=matchinst\{"
        r"SIRInstruction::Store\(addr,SIROffset::Static\(off\),width,src,triggers,sites,\)"
        r"if\*width(>=?)(\d+)&&(!?)triggers\.is_empty\(\)&&(!?)sites\.is_empty\(\)"
        r"=>\{\(\*addr,\*off,\*width,\*src,sites.clone\(\)\)\}_=>continue,\};"
        r"letconcat=block\.instructions\[\.\.si\]\.iter\(\)\.enumerate\(\)\.rev\(\)"
        r"\.find_map\(\|\(ci,cinst\)\|\{ifletSIRInstruction::Concat\(dst,args\)=cinst"
        r"\{if\*dst==src_reg&&args\.len\(\)(>=?)(\d+)\{returnSome\(\(ci,args\.clone\(\)\)\);", body)
    floor, upper, limit, total, low, cap = one(
        r"ifoffset\.checked_add\(width\)\.is_none\(\)\{continue;\}"
        r"letSome\(arg_widths\)=args\.iter\(\)\.map\(\|source\|eu\.register_map\.get\(source\)"
        r"\.map\(RegisterType::width\)\)\.collect::<Option<Vec<_>>>\(\)else\{continue;\};"
        r"ifarg_widths\.iter\(\)\.any\(\|width\|\*width([!=]=)0\|\|\*width(>=?)(\d+)\)"
        r"\|\|arg_widths\.iter\(\)\.copied\(\)\.try_fold\(0usize,usize::checked_add\)([!=]=)Some\(width\)"
        r"\{continue;\}letargs_lsb=args\.into_iter\(\)\.zip\(arg_widths\)(\.rev\(\))?\.collect::<Vec<_>>\(\);"
        r"letmutchunks=Vec::<Vec<\(RegisterId,usize\)>>::new\(\);for\(source,source_width\)inargs_lsb"
        r"\{ifchunks\.last\(\)\.is_none_or\(\|chunk\|\{chunk\.iter\(\)\.map\(\|\(_,width\)\|\*width\)"
        r"\.sum::<usize>\(\)\+source_width(>=?)max_store_width\}\)\{chunks\.push\(Vec::new\(\)\);\}", body)
    high, advance = one(
        r"letconcat_args:Vec<RegisterId>=chunk_elems\.iter\(\)(\.rev\(\))?\.map\(\|\(source,_\)\|\*source\)"
        r"\.collect\(\);insts_to_insert\.push\(SIRInstruction::Concat\(chunk_reg,concat_args\)\);"
        r"\(chunk_reg,last_pos\)\};insts_to_insert\.push\(SIRInstruction::Store\(addr,SIROffset::Static"
        r"\(chunk_offset\),chunk_width,store_src,vec!\[\],comb_capture_sites\.clone\(\),\)\);"
        r"insertions\.push\(\(insert_after\.max\(memory_floor\.unwrap_or\(0\)\),insts_to_insert\)\);"
        r"chunk_offset([+-])=chunk_width;", body)
    op = {">": ">", ">=": "≥", "==": "=", "!=": "≠"}
    return (op[cmp], target, not tr, not sites, op[cond], count, op[upper], op[floor],
            "=" if total == "!=" else "≠", limit, op[cap], not effect, not fail, bool(low), bool(high), advance)


def selection(text):
    p = PathReader(blocks(text, closure(1)))
    p.block(f"$idx = copy (_2.0: usize); $row = copy (_2.1: &celox_sir::SIRInstruction<{LONG}>); "
            "$_d = discriminant((*$row)); switchInt(move $_d) -> [6: @_next, otherwise: @no];")
    p.normal(f"$_d = &(((*$row) as Concat).0: {REG}); $args = &(((*$row) as Concat).1: std::vec::Vec<{REG}>); "
             f"$_r = no_retag copy ((*_1).0: &{REG}); $same = <{REG} as PartialEq>::eq(copy $_d, copy $_r)")
    p.branch("no", flag="same")
    p.normal(f"$len = Vec::<{REG}>::len(copy $args)")
    p.branch("no", prefix="$_hit = %cond(move $len, const %count); ", flag="_hit")
    p.normal(f"$copy = <Vec<{REG}> as Clone>::clone(copy $args)")
    ty = f"Option::<(usize, Vec<{REG}>)>"
    p.block("$_v = (copy $idx, move $copy); _0 = " + ty + "::Some(move $_v); goto -> @done;")
    p.at("no").block("_0 = " + ty + "::None; goto -> @done;")
    p.at("done").block("return;")
    return CMP[p.bound["cond"]], integer(p.bound["count"])


def limits(text):
    p = PathReader(blocks(text, closure(3)))
    p.block("$_v = copy (*_2); $_d = %floor(move $_v, const 0_usize); "
            "switchInt(move $_d) -> [0: @_next, otherwise: @zero];")
    p.block("$_w = copy (*_2); _0 = %upper(move $_w, const %limit); goto -> @done;")
    p.at("zero").block("_0 = const true; goto -> @done;")
    p.at("done").block("return;")
    return CMP[p.bound["upper"]], CMP[p.bound["floor"]], integer(p.bound["limit"])


def reader(text, name):
    # PathReader uses @ for edge bindings.
    return PathReader({k: v.replace("closure@", "closure:") for k, v in blocks(text, name).items()})


def identity(text, name):
    return closure_type(text, name).replace("closure@", "closure:")


def path(text):
    p = reader(text, MAIN)
    prefix = f"effects::<impl {INST}>::"
    at_call(p, prefix + "is_observable(").call("$obs = " + prefix + "is_observable(copy $i)")
    p.block("switchInt(move $obs) -> [0: @skip, otherwise: @observe];")
    positive = "Option::<usize>::Some" in p.graph[p.bound["observe"]]
    p.at("skip" if positive else "observe").call("$fails = " + prefix + "may_fail(copy $i)")
    p.block("switchInt(move $fails) -> [0: @normal, otherwise: @throw];")
    fails = "Option::<usize>::Some" in p.graph[p.bound["throw"]]
    if p.bound["observe" if positive else "skip"] != p.bound["throw" if fails else "normal"]:
        raise ValueError("expected shared observation barrier")
    p.at("throw" if fails else "normal").block(
        "$_k = Option::<usize>::Some(copy $si); $floor = move $_k; goto -> @_next;")
    if p.label != p.bound["normal" if fails else "throw"]:
        raise ValueError("missing join after call barrier")
    p.block("$_t = discriminant((*$i)); switchInt(move $_t) -> [4: @_next, otherwise: @reject];")
    p.block("$_t = discriminant((((*$i) as Store).1: celox_sir::SIROffset)); "
            "switchInt(move $_t) -> [0: @_next, otherwise: @reject];")
    p.branch("reject", prefix=(
        f"$addr = &(((*$i) as Store).0: {LONG}); $_a = &$addr; "
        "$off = &(((((*$i) as Store).1: celox_sir::SIROffset) as Static).0: usize); $_o = &$off; "
        "$bits = &(((*$i) as Store).2: usize); $_b = &$bits; "
        f"$reg = &(((*$i) as Store).3: {REG}); $_r = &$reg; "
        f"$tr = &(((*$i) as Store).4: std::vec::Vec<{TRIGGER}>); $trref = &$tr; "
        "$sites = &(((*$i) as Store).5: std::vec::Vec<u32>); $sref = &$sites; "
        "$_p = no_retag copy (*$_b); $_n = copy (*$_p); $_g = %guard(move $_n, const %target); "), flag="_g")
    flags = []
    for ref, ty in (("trref", TRIGGER), ("sref", "u32")):
        p.call(f"$_ptr = no_retag copy (*${ref}); ${ref}ok = Vec::<{ty}>::is_empty(copy $_ptr)")
        skip = p.bound["reject"]
        table = p.graph[p.label]
        yes = f"0: {skip}," in table
        p.branch(*(("reject", "_next") if yes else ("_next", "reject")), flag=ref + "ok")
        flags.append(yes)
    p.call("$a = copy (*$addr); $k = copy (*$off); $n = copy (*$bits); $d = copy (*$reg); "
           "$captures = <Vec<u32> as Clone>::clone(copy $sites)")
    p.call("$_t = (move $a, move $k, move $n, move $d, move $captures); "
           f"$object = copy ($_t.0: {LONG}); $offset = copy ($_t.1: usize); $width = copy ($_t.2: usize); "
           f"$source = copy ($_t.3: {REG}); $comb = move ($_t.4: std::vec::Vec<u32>); "
           f"$_b = &((*$block).2: std::vec::Vec<celox_sir::SIRInstruction<{LONG}>>); "
           "$_end = RangeTo::<usize> { end: copy $si }; "
           f"$slice = <Vec<{INST}> as Index<RangeTo<usize>>>::index(move $_b, move $_end)")
    p.call(f"$iter = core::slice::<impl [{INST}]>::iter(copy $slice)")
    it = f"std::slice::Iter<'_, {INST}>"
    p.call(f"$enum = <{it} as Iterator>::enumerate(move $iter)")
    p.call(f"$rev = <Enumerate<{it}> as Iterator>::rev(move $enum)")
    ty = identity(text, closure(1))
    p.call(f"$_i = &mut $rev; $_r = &$source; $_c = {ty} {{ src_reg: move $_r }}; "
           f"$pair = <Rev<Enumerate<{it}>> as Iterator>::find_map::<(usize, Vec<{REG}>), {ty}>"
           "(move $_i, move $_c)")
    p.option("pair", "miss")
    check_inputs(text, MAIN, inst=p.bound["i"], si=p.bound["si"], last_observable=p.bound["floor"],
                 offset=p.bound["offset"], width=p.bound["width"], src_reg=p.bound["source"])
    return p, (CMP[p.bound["guard"]], integer(p.bound["target"]), *flags), (positive, fails)


def widths(p, text):
    sizes = f"(usize, std::vec::Vec<{REG}>)"
    p.call(f"$index = copy ((($pair as Some).0: {sizes}).0: usize); $drop_args = const true; "
           f"$args = move ((($pair as Some).0: {sizes}).1: std::vec::Vec<{REG}>); "
           "$end = core::num::<impl usize>::checked_add(copy $offset, copy $width)")
    p.call("$_e = &$end; $bad_range = Option::<usize>::is_none(move $_e)")
    p.branch("_next", "overflow", flag="bad_range")
    p.call(f"$_args = &$args; $refs = <Vec<{REG}> as Deref>::deref(move $_args)")
    p.call(f"$values = core::slice::<impl [{REG}]>::iter(copy $refs)")
    ty = identity(text, closure(2))
    map_type = f"std::collections::HashMap<{REG}, celox_sir::RegisterType, {HASH_FULL}>"
    p.call(f"$_r = &((*_1).2: {map_type}); $_m = {ty} {{ eu__register_map: move $_r }}; "
           f"$mapped = <std::slice::Iter<'_, {REG}> as Iterator>::map::<Option<usize>, {ty}>"
           "(move $values, move $_m)")
    p.call(f"$known = <Map<std::slice::Iter<'_, {REG}>, {ty}> as Iterator>::collect::<Option<Vec<usize>>>"
           "(move $mapped)")
    q = reader(text, closure(2))
    q.normal(f"$_m = no_retag copy ((*_1).0: &{map_type}); "
             f"$opt = std::collections::HashMap::<{REG}, celox_sir::RegisterType, BuildHasherDefault<FxHasher>>"
             f"::get::<{REG}>(copy $_m, copy _2)")
    q.normal("_0 = Option::<&celox_sir::RegisterType>::map::<usize, for<'a> fn(&'a celox_sir::RegisterType)"
             " -> usize {celox_sir::RegisterType::width}>(move $opt, celox_sir::RegisterType::width)")
    q.block("return;")
    p.option("known", "overflow")
    p.call("$drop_widths = const true; $widths = move (($known as Some).0: std::vec::Vec<usize>); "
           "$_r = &$widths; $xs = <Vec<usize> as Deref>::deref(move $_r)")
    p.call("$iter1 = core::slice::<impl [usize]>::iter(copy $xs)")
    test = identity(text, closure(3))
    p.call("$_r = &mut $iter1; $bad_width = <std::slice::Iter<'_, usize> as Iterator>::any::"
           f"<{test}>(move $_r, const ZeroSized: {test})")
    p.branch("_next", "invalid", flag="bad_width")
    p.call("$_r = &$widths; $params = <Vec<usize> as Deref>::deref(move $_r)")
    p.call("$iter2 = core::slice::<impl [usize]>::iter(copy $params)")
    p.call("$copied = <std::slice::Iter<'_, usize> as Iterator>::copied::<'_, usize>(move $iter2)")
    p.call("$_r = &mut $copied; $sum = <Copied<std::slice::Iter<'_, usize>> as Iterator>::try_fold::"
           "<usize, fn(usize, usize) -> Option<usize> {core::num::<impl usize>::checked_add}, Option<usize>>"
           "(move $_r, const 0_usize, core::num::<impl usize>::checked_add)")
    p.call("$_s = &$sum; $_v = Option::<usize>::Some(copy $width); $_w = &$_v; "
           "$wrong = <Option<usize> as PartialEq>::%compare(move $_s, move $_w)")
    p.branch("_next", "invalid", flag="wrong")
    p.call(f"$drop_args = const false; $_s = move $args; $rs = <Vec<{REG}> as IntoIterator>::into_iter(move $_s)")
    p.call("$drop_widths = const false; $_v = move $widths; "
           f"$zipped = <std::vec::IntoIter<{REG}> as Iterator>::zip::<Vec<usize>>(move $rs, move $_v)")
    it = f"Zip<std::vec::IntoIter<{REG}>, std::vec::IntoIter<usize>>"
    reverse = "::rev(" in p.graph[p.label]
    if reverse:
        p.call(f"$lsb = <{it} as Iterator>::rev(move $zipped)")
        it = f"Rev<{it}>"
    p.call(f"$pairs = <{it} as Iterator>::collect::<Vec<{PAIR}>>(move " +
           ("$lsb" if reverse else "$zipped") + ")")
    check_inputs(text, MAIN, args=p.bound["args"], arg_widths=p.bound["widths"], args_lsb=p.bound["pairs"])
    return {"ne": "=", "eq": "≠"}[p.bound["compare"]], reverse


ITER = f"std::slice::Iter<'_, {PAIR}>"
TYPES = f"std::collections::HashMap<{REG}, celox_sir::RegisterType, {HASH_FULL}>"
HASH = "BuildHasherDefault<FxHasher>"


def select_item(text, name, index, ty):
    p = reader(text, name)
    p.block(f"$_x = &((*_2).{index}: {ty}); _0 = copy (*$_x); return;")
    return identity(text, name)


def chunk_test(text):
    name = closure(4)
    p = reader(text, name)
    ty = select_item(text, name + "::{closure#0}", 1, "usize")
    p.normal(f"$slice = <Vec<{PAIR}> as Deref>::deref(copy _2)")
    p.normal(f"$it = core::slice::<impl [{PAIR}]>::iter(copy $slice)")
    p.normal(f"$map = <{ITER} as Iterator>::map::<usize, {ty}>(move $it, const ZeroSized: {ty})")
    p.normal(f"$sum = <Map<{ITER}, {ty}> as Iterator>::sum::<usize>(move $map)")
    p.block("$_r = no_retag copy (_1.0: &usize); $_w = copy (*$_r); $add = AddWithOverflow(copy $sum, copy $_w); "
            'assert(!move ($add.1: bool), "attempt to compute `{} + {}`, which would overflow", move $sum, move $_w) '
            "-> [success: @_next, unwind continue];")
    p.block("$_n = move ($add.0: usize); $_r = no_retag copy (_1.1: &usize); $_limit = copy (*$_r); "
            "_0 = %op(move $_n, move $_limit); return;")
    return CMP[p.bound["op"]]


def chunks(p, text):
    p.call(f"$drop_pairs = const true; $chunks = Vec::<Vec<{PAIR}>>::new()")
    p.call(f"$drop_chunks = const true; $drop_pairs = const false; $_v = move $pairs; "
           f"$pairs_it = <Vec<{PAIR}> as IntoIterator>::into_iter(move $_v)")
    p.block("$iterator = move $pairs_it; goto -> @again;")
    p.at("again").call(f"$_r = &mut $iterator; $elem = <std::vec::IntoIter<{PAIR}> as Iterator>::next(copy $_r)")
    p.block("$_t = discriminant($elem); switchInt(move $_t) -> [0: @finish, 1: @_next, otherwise: @bad];")
    p.call(f"$item_reg = copy ((($elem as Some).0: {PAIR}).0: {REG}); "
           f"$item_width = copy ((($elem as Some).0: {PAIR}).1: usize); $_c = &$chunks; "
           f"$all = <Vec<Vec<{PAIR}>> as Deref>::deref(move $_c)")
    p.call(f"$last = core::slice::<impl [Vec<{PAIR}>]>::last(copy $all)")
    ty = identity(text, closure(4))
    p.call("$_w = &$item_width; $_max = &_2; "
           f"$_t = {ty} {{ source_width: move $_w, max_store_width: move $_max }}; "
           f"$cut = Option::<&Vec<{PAIR}>>::is_none_or::<{ty}>(move $last, move $_t)")
    p.branch("keep", flag="cut")
    p.call(f"$new = &mut $chunks; $empty = Vec::<{PAIR}>::new()")
    p.call(f"$_v = Vec::<Vec<{PAIR}>>::push(move $new, move $empty)")
    p.block("goto -> @keep;")
    p.at("keep").call(f"$_r = &mut $chunks; $rows = <Vec<Vec<{PAIR}>> as DerefMut>::deref_mut(move $_r)")
    p.call(f"$tail = core::slice::<impl [Vec<{PAIR}>]>::last_mut(copy $rows)")
    p.call('$_msg = const "a chunk was created for the operand"; '
           f"$row = Option::<&mut Vec<{PAIR}>>::expect(move $tail, move $_msg)")
    p.call(f"$_p = (copy $item_reg, copy $item_width); $_v = Vec::<{PAIR}>::push(copy $row, move $_p)")
    p.block("goto -> @again;")
    p.at("finish").call("drop($iterator)")
    p.call(f"$insertions = Vec::<(usize, Vec<{INST}>)>::new()")
    p.call("$drop_insertions = const true; $k_now = copy $offset; $drop_chunks = const false; "
           f"$_v = move $chunks; $groups = <Vec<Vec<{PAIR}>> as IntoIterator>::into_iter(move $_v)")
    p.block("$group_it = move $groups; goto -> @visit;")
    p.at("visit").call(
        f"$_r = &mut $group_it; $group = <std::vec::IntoIter<Vec<{PAIR}>> as Iterator>::next(copy $_r)")
    p.block("$_t = discriminant($group); switchInt(move $_t) -> [0: @end_loop, 1: @_next, otherwise: @bad];")
    p.call(f"$fields = move (($group as Some).0: std::vec::Vec<{PAIR}>); $_r = &$fields; "
           f"$values_slice = <Vec<{PAIR}> as Deref>::deref(move $_r)")
    p.call(f"$field_iter = core::slice::<impl [{PAIR}]>::iter(copy $values_slice)")
    ty = select_item(text, closure(5), 1, "usize")
    p.call(f"$field_map = <{ITER} as Iterator>::map::<usize, {ty}>(move $field_iter, const ZeroSized: {ty})")
    p.call(f"$size = <Map<{ITER}, {ty}> as Iterator>::sum::<usize>(move $field_map)")
    p.call(f"$extra = Vec::<{INST}>::new()")
    p.call(f"$drop_extra = const true; $_r = &$fields; $len = Vec::<{PAIR}>::len(move $_r)")
    p.branch("many", prefix="$_one = Eq(move $len, const 1_usize); ", flag="_one")
    return chunk_test(text)


def operands(p, text):
    positions = f"std::collections::HashMap::<{REG}, usize, {HASH}>::get::<{REG}>"
    p.call(f"$_r = &$fields; $first = <Vec<{PAIR}> as Index<usize>>::index(move $_r, const 0_usize)")
    p.call(f"$single = copy ((*$first).0: {REG}); $_m = &$pos; $_r = &$single; "
           f"$at = {positions}(move $_m, copy $_r)")
    p.call("$value = Option::<&usize>::copied(move $at)")
    p.call("$where = Option::<usize>::unwrap_or(move $value, const 0_usize)")
    p.block("$selected = (copy $single, copy $where); goto -> @emit;")
    p.at("many").call(f"$_r = &((*_1).2: {TYPES}); $_c = &mut $counter; "
                      "$temp = shared::next_register_id(copy $_r, copy $_c)")
    p.call(f"$_m = &mut ((*_1).2: {TYPES}); $_t = celox_sir::RegisterType::Logic {{ width: copy $size }}; "
           f"$_i = std::collections::HashMap::<{REG}, celox_sir::RegisterType, {HASH}>::insert"
           "(move $_m, copy $temp, move $_t)")
    p.call(f"$_g = &$fields; $more = <Vec<{PAIR}> as Deref>::deref(move $_g)")
    p.call(f"$indices = core::slice::<impl [{PAIR}]>::iter(copy $more)")
    ty = identity(text, closure(6))
    q = reader(text, closure(6))
    q.normal(f"$_r = &((*_2).0: {REG}); "
             f"$_m = no_retag copy ((*_1).0: &std::collections::HashMap<{REG}, usize, {HASH_FULL}>); "
             f"$i = {positions}(copy $_m, copy $_r)")
    q.normal("_0 = Option::<&usize>::copied(move $i)")
    q.block("return;")
    p.call(f"$_p = &$pos; $_c = {ty} {{ def_pos: move $_p }}; "
           f"$defined = <{ITER} as Iterator>::filter_map::<usize, {ty}>(move $indices, move $_c)")
    p.call(f"$max = <FilterMap<{ITER}, {ty}> as Iterator>::max(move $defined)")
    p.call("$last_pos = Option::<usize>::unwrap_or(move $max, const 0_usize)")
    p.call(f"$_g = &$fields; $values_ref = <Vec<{PAIR}> as Deref>::deref(move $_g)")
    p.call(f"$regs = core::slice::<impl [{PAIR}]>::iter(copy $values_ref)")
    reverse = "::rev(" in p.graph[p.label]
    if reverse:
        p.call(f"$msb = <{ITER} as Iterator>::rev(move $regs)")
    source = "msb" if reverse else "regs"
    it = f"Rev<{ITER}>" if reverse else ITER
    ty = select_item(text, closure(7), 0, REG)
    p.call(f"$sorted = <{it} as Iterator>::map::<{REG}, {ty}>(move ${source}, const ZeroSized: {ty})")
    p.call(f"$concat_args = <Map<{it}, {ty}> as Iterator>::collect::<Vec<{REG}>>(move $sorted)")
    p.call(f"$_v = &mut $extra; $_i = celox_sir::SIRInstruction::<{ADDRESS}>::Concat(copy $temp, copy $concat_args); "
           f"$_r = Vec::<{INST}>::push(move $_v, move $_i)")
    p.block("$selected = (copy $temp, copy $last_pos); goto -> @emit;")
    return reverse


def store(p, text):
    p.at("emit").call(f"$src = copy ($selected.0: {REG}); $after = copy ($selected.1: usize); "
                      "$buf = &mut $extra; $_k = copy $k_now; $static = celox_sir::SIROffset::Static(move $_k); "
                      f"$triggers = Vec::<{TRIGGER}>::new()")
    p.call("$_r = &$comb; $capture = <Vec<u32> as Clone>::clone(move $_r)")
    p.call(f"$_s = celox_sir::SIRInstruction::<{ADDRESS}>::Store(copy $object, move $static, copy $size, "
           f"copy $src, move $triggers, move $capture); $_r = Vec::<{INST}>::push(move $buf, move $_s)")
    p.call("$dest = &mut $insertions; $bound = Option::<usize>::unwrap_or(copy $memory, const 0_usize)")
    p.call("$slot = <usize as Ord>::max(copy $after, move $bound)")
    p.call("$drop_extra = const false; $_v = move $extra; $_t = (move $slot, move $_v); "
           f"$_r = Vec::<(usize, Vec<{INST}>)>::push(move $dest, move $_t)")
    op = "+" if "AddWithOverflow" in p.graph[p.label] else "-"
    p.block("$step = %arithmetic(copy $k_now, copy $size); assert(!move ($step.1: bool), "
            '"attempt to compute `{} ' + op + ' {}`, which would overflow", copy $k_now, copy $size) '
            "-> [success: @_next, unwind: @_cleanup];")
    p.block("$k_now = move ($step.0: usize); $drop_extra = const false; "
            "drop($fields) -> [return: @visit, unwind: @_cleanup];")
    check_inputs(text, MAIN, max_store_width="_2", memory_floor=p.bound["memory"], chunk_width=p.bound["size"],
                 chunk_offset=p.bound["k_now"], def_pos=p.bound["pos"], store_src=p.bound["src"],
                 insert_after=p.bound["after"], chunk_elems=p.bound["fields"], chunk_reg=p.bound["temp"])
    return {"AddWithOverflow": "+", "SubWithOverflow": "-"}[p.bound["arithmetic"]]


def from_mir(text):
    p, target, barriers = path(text)
    total, low = widths(p, text)
    cap = chunks(p, text)
    high = operands(p, text)
    advance = store(p, text)
    upper, floor, limit = limits(text)
    return (*target, *selection(text), upper, floor, total, limit, cap, *barriers, low, high, advance)


def emit(data):
    (guard, threshold, trigger, capture, enough, sources, upper, floor,
     total, limit, cap, effect, fail, lsb, msb, advance) = data
    def cond(use, name):
        return name if use else "!" + name
    return f"""
namespace Optimizer.Projected

def splitTarget (n count : Nat) (quiet empty : Bool) :=
  decide (n {guard} {threshold}) && {cond(trigger,'quiet')} && {cond(capture,'empty')} &&
    decide (count {enough} {sources})

def splitSource (n : Nat) :=
  !(decide (n {floor} 0) || decide (n {upper} {limit}))

def splitSize (sum width : Nat) := decide (sum {total} width)

def splitNewChunk (size source cap : Nat) := decide (size + source {cap} cap)

def splitBarrier (observable fails : Bool) := {cond(effect,'observable')} || {cond(fail,'fails')}

def splitToLow {{α : Type}} (xs : List α) := xs{'.reverse' if lsb else ''}

def splitToHigh {{α : Type}} (xs : List α) := xs{'.reverse' if msb else ''}

def splitNext (offset width : Nat) := offset {advance} width

theorem split_target (n c : Nat) (t s : Bool) :
    splitTarget n c t s = (decide (n > 64) && t && s && decide (c ≥ 4)) := by rfl
theorem split_source (n : Nat) :
    splitSource n = (!(decide (n = 0) || decide (n > 64))) := by rfl
theorem split_size (s w : Nat) : splitSize s w = decide (s = w) := by rfl
theorem split_new (s n m : Nat) : splitNewChunk s n m = decide (s + n > m) := by rfl
theorem split_barrier (o f) : splitBarrier o f = (o || f) := by rfl
theorem split_lo {{α : Type}} (xs : List α) : splitToLow xs = xs.reverse := by rfl
theorem split_hi {{α : Type}} (xs : List α) : splitToHigh xs = xs.reverse := by rfl
theorem split_next (k w : Nat) : splitNext k w = k + w := by rfl

#print axioms split_target
#print axioms split_source
#print axioms split_size
#print axioms split_new
#print axioms split_barrier
#print axioms split_lo
#print axioms split_hi
#print axioms split_next
end Optimizer.Projected
"""
