"""Extract guard decisions and instruction operands of the adjacent-field scan."""

import re

from concat_rules import ADD, CMP, MIR, REGS
from local_rules import reader
from typed_rules import check_inputs, headers, unique


def method(text):
    return unique((h[3:-1] for h in headers(text)
                   if h.startswith("fn pass_concat_folding::<impl at ") and h.endswith(">::run(")),
                  "concat folding run")


def from_source(function, one, path):
    src = re.sub(r"//[^\n]*|\s+", "", path.read_text())
    before = one(r"ifoff\.checked_add\(\*width\)\.is_none\(\)\|\|"
                 r"!same_load_planes\(options\.four_state,\*width,(\d+)\)\|\|"
                 r"self\.unpacked_element_widths\.get\(&addr\.absolute_addr\(\)\)==Some\(&0\)\{continue;\}",src)
    written = one(r"letavailable=\|info:&&BitSource\|match\(info\.base,info\.load_site\)\{"
                  r"\(BitSourceBase::Load\(address\),Some\(\(load_block,load_index\)\)\)=>\{"
                  r"load_block==block_id&&(!?)writes\.written_between\(address,load_index,inst_idx\)\}"
                  r"\(BitSourceBase::Register\(_\),None\)=>true,_=>false,\};", src)
    adjacent, total, limit, after = one(
        r"whilei>0\{i-=1;letarg=args\[i\];"
        r"ifletSome\(&info\)=extract_defs\.get\(&arg\)\.filter\(available\)\{"
        r"letrun_base=info\.base;letrun_start=info\.bit_offset;"
        r"letmutrun_width=info\.width;letmutrun_count=1usize;whilei>0\{"
        r"letprev=args\[i-1\];ifletSome\(&prev_info\)=extract_defs\.get\(&prev\)\.filter\(available\)\{"
        r"ifprev_info\.base==run_base&&prev_info\.bit_offset([!=]+)run_start\+run_width\{"
        r"letSome\(combined_width\)=run_width\.checked_add\(prev_info\.(\w+)\)else\{break;\};"
        r"ifcombined_width([>=]+)self\.max_load_width\|\|\(matches!\(run_base,BitSourceBase::Load\(_\)\)"
        r"&&!same_load_planes\(options\.four_state,(\d+),combined_width,\)\)\{break;\}", src)
    crossing, align, whole, count, max_width = one(
        r"ifletBitSourceBase::Load\(address\)=run_base&&letSome\(&element_width\)="
        r"self\.unpacked_element_widths\.get\(&address\.absolute_addr\(\)\)\{"
        r"letcombined_end=run_start\+combined_width;"
        r"letcrosses_element=run_start/element_width([!=]+)combined_end\.saturating_sub\(1\)/element_width;"
        r"ifcrosses_element&&\(run_start%element_width([!=]+)0\|\|combined_width%element_width([!=]+)0\)"
        r"\{break;\}\}run_width=combined_width;run_count\+=1;i-=1;\}else\{break;\}\}else\{break;\}\}"
        r"ifrun_count([>=]+)2&&run_width([<=]+)self\.max_load_width\{",src)
    offset, width, packed, load_width = one(
        r"letnew_reg=next_register_id\(&eu\.register_map,&mutmax_reg\);"
        r"eu\.register_map\.insert\(new_reg,RegisterType::Bit\{width:run_width,signed:false,\},\);"
        r"letfolded_inst=matchrun_base\{BitSourceBase::Register\(src\)=>\{"
        r"SIRInstruction::Slice\(new_reg,src,(\w+),(\w+)\)\}BitSourceBase::Load\(addr\)=>\{"
        r"letoffset=self\.unpacked_element_widths\.get\(&addr\.absolute_addr\(\)\)\.copied\(\)"
        r"\.filter\(\|element_width\|\{run_start/\*element_width([!=]+)\(run_start\+run_width-1\)/\*element_width\}\)"
        r"\.map_or\(SIROffset::Static\(run_start\),\|element_width\|\{SIROffset::PackedElements\{"
        r"bit_offset:run_start,element_width,\}\}\);SIRInstruction::Load\(new_reg,addr,offset,(\w+)\)\}\};"
        r"new_insts_to_insert\.push\(\(inst_idx,folded_inst\)\);new_args\.push\(new_reg\);any_merged=true;"
        r"\}else\{new_args\.push\(arg\);\}\}else\{new_args\.push\(arg\);\}\}"
        r"ifany_merged\{new_args\.reverse\(\);\*args=new_args;changed=true;\}",src)
    name = {"run_start":"k", "run_width":"n"}
    return (before,written,CMP[adjacent],{"width":"m","bit_offset":"off"}[total],CMP[limit],after,
            CMP[crossing],CMP[align],CMP[whole],CMP[count],CMP[max_width],
            name[offset],name[width],CMP[packed],name[load_width])


BASE = "optimizer::passes::dataflow::pass_concat_folding::BitSourceBase"
SOURCE = BASE.removesuffix("Base")
LOC = "std::option::Option<(BlockId, usize)>"
LOCATION = "((($pair.1: " + LOC + ") as Some).0: (BlockId, usize))"
INDEX = REGS.replace("RegisterType","pass_concat_folding::BitSource")
CHECK = " -> [success: @_next, unwind: @_cleanup];"
CHECK_NORMAL = " -> [success: @_next, unwind continue];"
PLUS = '"attempt to compute `{} + {}`, which would overflow"'
MINUS = PLUS.replace("+","-")
DIV = '"attempt to divide `{}` by zero"'
REM = '"attempt to calculate the remainder of `{}` with a divisor of zero"'


def available(text,name):
    p = reader(text, name+"::{closure#1}",drop_flags=False)
    p.block("$_x = no_retag copy (*_2); $_base = copy ((*$_x).0: " + BASE + "); "
            "$_y = no_retag copy (*_2); $_where = copy ((*$_y).3: " + LOC + "); "
            "$pair = (move $_base, move $_where); $_d = discriminant(($pair.0: " + BASE + ")); "
            "switchInt(move $_d) -> [0: @register, 1: @load, otherwise: @bad];")
    match = "$_d = discriminant(($pair.1: " + LOC + ")); switchInt(move $_d) -> "
    p.at("register").block(match+"[0: @safe, 1: @reject, otherwise: @bad];")
    p.at("load").block(match+"[1: @_next, 0: @reject, otherwise: @bad];")
    p.normal("$addr = copy ((($pair.0: " + BASE + ") as Load).0: A); "
             "$pc = copy (" + LOCATION + ".0: BlockId); $index = copy (" + LOCATION + ".1: usize); "
             "$_x = &$pc; $_y = no_retag copy ((*_1).0: &BlockId); $same = <BlockId as PartialEq>::eq(move $_x, copy $_y)")
    p.branch("away",flag="same")
    p.normal("$_table = no_retag copy ((*_1).1: &optimizer::passes::analysis::shared::StateWritePositions); "
             "$_p = no_retag copy ((*_1).2: &usize); $_i = copy (*$_p); "
             "$written = StateWritePositions::written_between(copy $_table, copy $addr, copy $index, move $_i)")
    negate = p.graph[p.label].startswith("_0 = Not(")
    p.block("_0 = "+("Not(move $written)" if negate else "move $written")+"; goto -> @done;")
    for label, result in (("safe","true"),("away","false"),("reject","false")):
        p.at(label).block("_0 = const "+result+"; goto -> @done;")
    p.at("done").block("return;")
    p.at("bad").block("unreachable;")
    return "!" if negate else ""



ADDR = "AbsoluteAddrBase<StateObjectId>"
MAP = "std::collections::HashMap<" + ADDR + ", usize, BuildHasherDefault<FxHasher>>"
ARC = ("$_a = &((*_1).0: std::sync::Arc<"+MAP.replace("BuildHasherDefault<FxHasher>",
       "std::hash::BuildHasherDefault<fxhash::FxHasher>")+">); ")
DEREF = "<std::sync::Arc<"+MAP+"> as Deref>::deref(move $_a)"
ABS = "RegionedAbsoluteAddrBase::<StateObjectId>::absolute_addr"
GET = MAP.replace("HashMap<","HashMap::<")+"::get::<"+ADDR+">"


def element(p, key, prefix="", mode="move"):
    p.call(prefix + ARC + f"${key}Map = " + DEREF)
    ref = f"${key}Addr"
    p.call(("" if mode=="copy" else "$_a = &" + ref + "; ")+f"${key}Id = "+ABS+
           ("(copy "+ref+")" if mode=="copy" else "(move $_a)"))
    p.call(f"$_key = &${key}Id; ${key}Opt = " + GET + f"(copy ${key}Map, copy $_key)")


def guard(p):
    p.label, = [k for k,v in p.graph.items() if "as Load).3: usize" in v]
    p.call("$loadReg = &(((*$load) as Load).0: RegisterId); $loadAddr = &(((*$load) as Load).1: A); "
           "$offset = &(((((*$load) as Load).2: SIROffset) as Static).0: usize); $width = &(((*$load) as Load).3: usize); "
           "$_k = copy (*$offset); $_n = copy (*$width); $sum = " + ADD + "(move $_k, move $_n)")
    p.call("$_s = &$sum; $overflow = Option::<usize>::is_none(move $_s)")
    p.branch("_next","skip",flag="overflow")
    p.call("$_four = copy ((*_3).1: bool); $_w = copy (*$width); $use = "
           "same_load_planes(move $_four, move $_w, const %before)")
    p.branch("skip",flag="use")
    element(p,"load",mode="copy")
    p.call("$_a = &$loadOpt; $_b = const <optimizer::passes::dataflow::pass_concat_folding::ConcatFoldingPass "
           "as optimizer::pipeline::pass_manager::ExecutionUnitPass>::run::promoted[0]; "
           "$zero = <Option<&usize> as PartialEq>::eq(move $_a, move $_b)")
    p.branch("_next","skip",flag="zero")
    p.call("$_t = &mut $table; $_r = copy (*$loadReg); $_addr = copy (*$loadAddr); $_b = BitSourceBase::Load(move $_addr); "
           "$_off = copy (*$offset); $_n = copy (*$width); $_pc = copy ((*$_block).0: BlockId); $_site = (move $_pc, copy $_index); "
           "$_loc = Option::<(BlockId, usize)>::Some(move $_site); $_val = pass_concat_folding::BitSource { base: move $_b, "
           "bit_offset: move $_off, width: move $_n, load_site: move $_loc }; $_ret = " + INDEX + "::insert(move $_t, move $_r, move $_val)")


def decrement(p, rhs, dest, prefix=""):
    p.block(prefix+dest+" = SubWithOverflow(copy "+rhs+", const 1_usize); assert(!move ("+dest+
            ".1: bool), "+MINUS+", "+("copy " if rhs=="$i" else "move ")+rhs+", const 1_usize)"+CHECK)


def item(p, reg, idx, opt, prefix):
    ref = "$_v" if reg == "arg" else "$v"
    p.call(prefix + f"${reg}At = <Vec<RegisterId> as Index<usize>>::index(move {ref}, move ${idx})")
    p.call(f"${reg} = copy (*${reg}At); $_t = &$table; $_x = &${reg}; ${reg}Def = " +
           INDEX + "::get::<RegisterId>(move $_t, copy $_x)")
    p.call(f"${opt} = Option::<&pass_concat_folding::BitSource>::filter::<C>(move ${reg}Def, copy $available)")


def start(p):
    p.label, = [k for k,v in p.graph.items() if "writes: move" in v and "inst_idx:" in v]
    p.block("$index = copy ((($_row as Some).0: (usize, &mut I)).0: usize); $inst = move ((($_row as Some).0: (usize, &mut I)).1: &mut I); "
            "$_b = &$block; $_w = &$writes; $_i = &$index; $available = C { block_id: move $_b, writes: move $_w, inst_idx: move $_i }; "
            "$_d = discriminant((*$inst)); switchInt(move $_d) -> [6: @_next, otherwise: @again];")
    p.call("$_dst = &mut (((*$inst) as Concat).0: RegisterId); $args = &mut (((*$inst) as Concat).1: Vec<RegisterId>); "
           "$_v = &(*$args); $length = Vec::<RegisterId>::len(move $_v)")
    p.branch("_next","again",prefix="$_short = Lt(move $length, const 3_usize); ",flag="_short")
    p.call("$new = Vec::<RegisterId>::new()")
    p.call("$live = const true; $_a = &(*$args); $i = Vec::<RegisterId>::len(move $_a)")
    p.block("$changed = const false; goto -> @outer;")
    test = "$_n = copy $i; $_ok = Gt(move $_n, const 0_usize); "
    p.at("outer").branch("finish",prefix=test,flag="_ok")
    decrement(p,"$i","$dec")
    item(p,"arg","_i","orig","$i = move ($dec.0: usize); $_v = &(*$args); $_i = copy $i; ")
    p.option("orig","missing")
    p.block("$_x = no_retag copy (($orig as Some).0: &"+SOURCE+"); $info = copy (*$_x); "
            "$base = copy ($info.0: "+BASE+"); $k = copy ($info.1: usize); $n = copy ($info.2: usize); "
            "$count = const 1_usize; goto -> @inner;")
    p.at("inner").branch("stop",prefix=test,flag="_ok")
    decrement(p,"$pos","$idx","$v = &(*$args); $pos = copy $i; ")
    item(p,"prev","_at","tryPrev","$_at = move ($idx.0: usize); ")
    p.option("tryPrev","stop")
    p.call("$_x = no_retag copy (($tryPrev as Some).0: &"+SOURCE+"); $other = copy (*$_x); "
           "$_l = &($other.0: "+BASE+"); $_r = &$base; $eq = <BitSourceBase as PartialEq>::eq(move $_l, move $_r)")
    p.branch("stop",flag="eq")
    p.block("$prevOff = copy ($other.1: usize); $size = copy $n; $top = AddWithOverflow(copy $k, copy $size); "
            "assert(!move ($top.1: bool), "+PLUS+", copy $k, move $size)"+CHECK)
    p.branch("stop",prefix="$_t = move ($top.0: usize); $_ok = %adjacent(move $prevOff, move $_t); ",flag="_ok")
    p.call("$_w = copy $n; $_m = copy ($other.%field: usize); $combined = "+ADD+"(move $_w, move $_m)")
    p.option("combined","stop")
    p.branch("_next","stop",prefix="$total = copy (($combined as Some).0: usize); $_l = copy ((*_1).1: usize); "
             "$_ok = %limit(copy $total, move $_l); ",flag="_ok")
    p.block("$_d = discriminant($base); switchInt(move $_d) -> [1: @mem, 0: @reg, otherwise: @bad];")
    p.at("mem").block("$read = const true; goto -> @test;")
    p.at("reg").block("$read = const false; goto -> @test;")
    p.at("test").branch("element",flag="read")
    p.call("$_f = copy ((*_3).1: bool); $safe = same_load_planes(move $_f, const %after, copy $total)")
    p.branch("stop","element",flag="safe")



def bounds(p):
    p.at("element").block("$_d = discriminant($base); switchInt(move $_d) -> [1: @_next, 0: @grow, otherwise: @bad];")
    element(p,"arr","$arrAddr = copy (($base as Load).0: A); ")
    p.option("arrOpt","grow")
    p.block("$_e = no_retag copy (($arrOpt as Some).0: &usize); $e = copy (*$_e); "
            "$end = AddWithOverflow(copy $k, copy $total); assert(!move ($end.1: bool), "+
            PLUS+", copy $k, copy $total)"+CHECK)

    def nonzero(error, x, prefix=""):
        p.block(prefix+"$_zero = Eq(copy $e, const 0_usize); assert(!move $_zero, "+error+", copy $"+x+")"+CHECK)

    nonzero(DIV,"k","$topEnd = move ($end.0: usize); ")
    p.call("$left = Div(copy $k, copy $e); $last = core::num::<impl usize>::saturating_sub(copy $topEnd, const 1_usize)")
    nonzero(DIV,"last")
    p.block("$_right = Div(move $last, copy $e); $_cross = %crossing(move $left, move $_right); "
            "switchInt(copy $_cross) -> [0: @grow, otherwise: @_next];")
    nonzero(REM,"k")
    p.branch("_next","stop",prefix="$_pos = Rem(copy $k, copy $e); $_ok = %align(move $_pos, const 0_usize); ",flag="_ok")
    nonzero(REM,"total")
    p.branch("grow","stop",prefix="$_rem = Rem(copy $total, copy $e); $_ok = %whole(move $_rem, const 0_usize); ",flag="_ok")
    p.at("grow").block("$n = copy $total; $inc = AddWithOverflow(copy $count, const 1_usize); "
                       "assert(!move ($inc.1: bool), "+PLUS+", copy $count, const 1_usize)"+CHECK)
    decrement(p,"$i","$down","$count = move ($inc.0: usize); ")
    p.block("$i = move ($down.0: usize); goto -> @inner;")
    p.at("stop").branch("short",prefix="$_c = copy $count; $_ok = %enough(move $_c, const 2_usize); ",flag="_ok")
    p.branch("short",prefix="$_n = copy $n; $_lim = copy ((*_1).1: usize); $_ok = %fits(move $_n, move $_lim); ",flag="_ok")


def replacement(p):
    table = "((*_2).2: "+REGS.replace("::<","<").replace("BuildHasherDefault<FxHasher>","std::hash::BuildHasherDefault<fxhash::FxHasher>")+")"
    p.call("$_t = &"+table+"; $_m = &mut $max; $fresh = shared::next_register_id(copy $_t, copy $_m)")
    p.call("$_t = &mut "+table+"; $_n = copy $n; $_ty = RegisterType::Bit { width: move $_n, signed: const false }; "
           "$_r = "+REGS+"::insert(move $_t, copy $fresh, move $_ty)")
    p.block("$_d = discriminant($base); switchInt(move $_d) -> [0: @slice, 1: @memory, otherwise: @bad];")
    p.at("slice").block("$_r = copy (($base as Register).0: RegisterId); $_n = copy $sliceWidth; "
                         "$row = SIRInstruction::<A>::Slice(copy $fresh, copy $_r, copy $slicePos, move $_n); goto -> @push;")
    element(p.at("memory"),"newLoad","$newLoadAddr = copy (($base as Load).0: A); ")
    p.call("$elemWidth = Option::<&usize>::copied(move $newLoadOpt)")
    p.call("$_k = &$k; $_n = &$n; $_check = C { run_start: move $_k, run_width: move $_n }; "
           "$cross = Option::<usize>::filter::<C>(move $elemWidth, move $_check)")
    p.call("$_s = SIROffset::Static(copy $k); $_k = &$k; $_f = C { run_start: move $_k }; "
           "$newOff = Option::<usize>::map_or::<SIROffset, C>(move $cross, move $_s, move $_f)")
    p.block("$_n = copy $readWidth; $row = SIRInstruction::<A>::Load(copy $fresh, copy $newLoadAddr, copy $newOff, move $_n); goto -> @push;")
    p.at("push").call("$_v = &mut $pending; $_r = move $row; $_p = (copy $index, move $_r); "
                      "$_q = Vec::<(usize, I)>::push(move $_v, move $_p)")
    push = "$_v = &mut $new; $_a = Vec::<RegisterId>::push(move $_v, copy "
    p.call(push+"$fresh)")
    p.block("$changed = const true; goto -> @outer;")
    for label in ("short","missing"):
        p.at(label).call(push+"$arg)")
        p.block("goto -> @outer;")
    p.at("finish").branch("next",prefix="$_ok = copy $changed; ",flag="_ok")
    p.call("$_v = &mut $new; $list = <Vec<RegisterId> as DerefMut>::deref_mut(move $_v)")
    p.call("$_r = core::slice::<impl [RegisterId]>::reverse(copy $list)")
    p.call("$live = const false; $value = move $new; drop((*$args))")
    p.block("(*$args) = move $value; $folded = const true; goto -> @next;")



def packed(text, name):
    p = reader(text,name+"::{closure#2}")
    p.block("$_p = no_retag copy (_1.0: &usize); $k = copy (*$_p); $m = copy (*_2); "
            "$_z = Eq(copy $m, const 0_usize); assert(!move $_z, "+DIV+", copy $k)"+CHECK_NORMAL)
    p.block("$a = Div(move $k, move $m); $_l = no_retag copy (_1.0: &usize); $x = copy (*$_l); "
            "$_r = no_retag copy (_1.1: &usize); $y = copy (*$_r); $end = AddWithOverflow(copy $x, copy $y); "
            "assert(!move ($end.1: bool), "+PLUS+", move $x, move $y)"+CHECK_NORMAL)
    p.block("$_v = move ($end.0: usize); $last = SubWithOverflow(copy $_v, const 1_usize); "
            "assert(!move ($last.1: bool), "+MINUS+", move $_v, const 1_usize)"+CHECK_NORMAL)
    p.block("$pos = move ($last.0: usize); $w = copy (*_2); $_z = Eq(copy $w, const 0_usize); "
            "assert(!move $_z, "+DIV+", copy $pos)"+CHECK_NORMAL)
    p.block("$_b = Div(move $pos, move $w); _0 = %kind(move $a, move $_b); return;")
    reader(text,name+"::{closure#3}").block(
        "$_k = no_retag copy (_1.0: &usize); $_v = copy (*$_k); "
        "_0 = PackedElements { bit_offset: move $_v, element_width: copy _2 }; return;")
    return MIR[p.bound["kind"]]


def from_mir(text):
    name = method(text)
    p = reader(text,name,drop_flags=False)
    guard(p)
    start(p)
    bounds(p)
    replacement(p)
    b = p.bound
    check_inputs(text,name,eu="_2",options="_3",run_base=b["base"],run_start=b["k"],run_width=b["n"],
                 run_count=b["count"],prev_info=b["other"],extract_defs=b["table"],inst_idx=b["index"],
                 args=b["args"],new_args=b["new"],new_insts_to_insert=b["pending"],new_reg=b["fresh"],
                 combined_width=b["total"],available=b["available"],writes=b["writes"],block_id=b["block"])
    op = {b["k"]:"k",b["n"]:"n"}
    def number(k):
        return re.fullmatch(r"(\d+)_usize",b[k])[1]
    return (number("before"),available(text,name),MIR[b["adjacent"]],{"2":"m","1":"off"}[b["field"]],
            MIR[b["limit"]],number("after"),*(MIR[b[k]] for k in ("crossing","align","whole","enough","fits")),
            op[b["slicePos"]],op[b["sliceWidth"]],packed(text,name),op[b["readWidth"]])



def emit(rules):
    before,written,adjacent,field,limit,after,cross,align,whole,count,fits,offset,width,kind,read = rules
    return f"""
namespace Optimizer.Projected

def originalPlanes (four : Bool) (n : Nat) := sameLoadPlanes four n {before}
def canRead (here written : Bool) := here && {written}written
def adjacentFields (off k n : Nat) := off {adjacent} k+n
def combined (_off _n _m : Nat) := _n + _{field}
def beyondWidth (n limit : Nat) := decide (n {limit} limit)
def mergedPlanes (four : Bool) (n : Nat) := sameLoadPlanes four {after} n
def splitsElement (k n e : Nat) :=
  (k/e {cross} (k+n-1)/e) && (k%e {align} 0 || n%e {whole} 0)
def emitRun (count n limit : Nat) := decide (count {count} 2) && decide (n {fits} limit)
def mergedSlice (_k _n : Nat) := (_{offset},_{width})
def usePacked (k n e : Nat) := k/e {kind} (k+n-1)/e
def mergedWidth (_k _n : Nat) := _{read}

theorem original_planes (f n) : originalPlanes f n = sameLoadPlanes f n 64 := by rfl
theorem can_read (a b) : canRead a b = (a && !b) := by rfl
theorem adjacent_fields (a k n) : adjacentFields a k n = (a == k+n) := by rfl
theorem combined_width (o n m) : combined o n m = n+m := by rfl
theorem beyond_width (n m) : beyondWidth n m = decide (n > m) := by rfl
theorem merged_planes (f n) : mergedPlanes f n = sameLoadPlanes f 64 n := by rfl
theorem splits_element (k n e) :
    splitsElement k n e = ((k/e != (k+n-1)/e) && (k%e != 0 || n%e != 0)) := by rfl
theorem emit_run (k n m) : emitRun k n m = (decide (k ≥ 2) && decide (n ≤ m)) := by rfl
theorem merged_slice (k n) : mergedSlice k n = (k,n) := by rfl
theorem use_packed (k n e) : usePacked k n e = (k/e != (k+n-1)/e) := by rfl
theorem merged_width (k n) : mergedWidth k n = n := by rfl

#print axioms original_planes
#print axioms can_read
#print axioms adjacent_fields
#print axioms combined_width
#print axioms beyond_width
#print axioms merged_planes
#print axioms splits_element
#print axioms emit_run
#print axioms merged_slice
#print axioms use_packed
#print axioms merged_width
end Optimizer.Projected
"""
