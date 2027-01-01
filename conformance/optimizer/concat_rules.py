"""Project static slice traversal and private reductions from ConcatFoldingPass."""

import re

from local_rules import reader
from typed_rules import PathReader, blocks, check_inputs

INNER = "fold_slices_of_concat"
OUTER = "selected_fields"
PAIR = "fold_private_concat_consumers"
PLANES = "same_load_planes"


CMP = {"==": "==", "!=": "!=", "<=": "≤", ">=": "≥", "<": "<", ">": ">"}
MIR = dict(zip(("Eq", "Ne", "Le", "Ge", "Lt", "Gt"), CMP.values(), strict=True))


def from_source(function, one, path, private, shared):
    a, b = one(r"four_state\|\|\(before([<>=]+)64\)==\(after([<>=]+)64\)\}$", function(shared, PLANES))
    lo, hi, off, full = one(
        r"letSome\(slice_end\)=offset\.checked_add\(\*width\)else\{continue;\};"
        r"letmutargument_start=0usize;forargumentinargs\.iter\(\)\.rev\(\)\.copied\(\)\{"
        r"letSome\(argument_type\)=register_map\.get\(&argument\)else\{break;\};"
        r"letargument_width=argument_type\.width\(\);"
        r"letSome\(argument_end\)=argument_start\.checked_add\(argument_width\)else\{break;\};"
        r"if\*offset([<>=]+)argument_start&&slice_end([<>=]+)argument_end\{"
        r"letinner_offset=\*offset-argument_start;"
        r"ifinner_offset([!=]+)0&&\*width([!=]+)argument_width&&register_map\.get\(dst\)==Some\(argument_type\)\{"
        r"\*instruction=SIRInstruction::Unary\(\*dst,UnaryOp::Ident,argument\);\}else\{"
        r"\*instruction=SIRInstruction::Slice\(\*dst,argument,inner_offset,\*width\);\}"
        r"changed=true;break;\}argument_start=argument_end;\}",
        function(path, INNER))
    # Match the whole function including its borrowed result.
    src = re.sub(r"//[^\n]*|\s+", "", private.read_text())
    start, stop, end, count, short = one(
        r"fnselected_fields<'a>\(args:&'a\[RegisterId\],register_map:&HashMap<RegisterId,RegisterType>,"
        r"offset:usize,width:usize,\)->Option<&'a\[RegisterId\]>\{"
        r"letend=offset\.checked_add\(width\)\?;letmutstart=0usize;letmutlow=None;"
        r"for\(i,arg\)inargs\.iter\(\)\.enumerate\(\)\.rev\(\)\{"
        r"ifstart([!=]+)offset\{low=Some\(i\);\}"
        r"start=start\.checked_add\(register_map\.get\(arg\)\?\.width\(\)\)\?;"
        r"ifstart([<>=]+)end\{letlow=low\?;letselected=&args\[i\.\.=low\];"
        r"return\(start([!=]+)end&&selected\.len\(\)([<>=]+)1&&selected\.len\(\)([<>=]+)args\.len\(\)\)"
        r"\.then_some\(selected\);\}\}None\}", src)
    use = r"letSome\(\(args,1\)\)=packs\.get\(&packed\)else\{continue;\};"
    left, right, bit_and, bit_or, bit_xor = one(
        r"\*inst=match\*inst\{SIRInstruction::Slice\(dst,packed,offset,width\)=>\{" + use +
        r"letSome\(fields\)=selected_fields\(args,&eu\.register_map,offset,width\)else\{continue;\};"
        r"SIRInstruction::Concat\(dst,fields\.to_vec\(\)\)\}"
        r"SIRInstruction::Unary\(dst,reduction,packed\)=>\{" + use +
        r"let\[a,b\]=args\[\.\.\]else\{continue\};"
        r"ifeu\.register_map\[&a\]\.width\(\)([!=]+)1\|\|eu\.register_map\[&b\]\.width\(\)([!=]+)1\{continue;\}"
        r"letop=matchreduction\{UnaryOp::And=>BinaryOp::(\w+),UnaryOp::Or=>BinaryOp::(\w+),"
        r"UnaryOp::Xor=>BinaryOp::(\w+),_=>continue,\};SIRInstruction::Binary\(dst,a,op,b\)\}_=>continue,\};",
        function(private, PAIR))
    return tuple(CMP[x] for x in (a,b,lo,hi,off,full,start,stop,end,count,short,left,right)) + (bit_and,bit_or,bit_xor)


ADD = "core::num::<impl usize>::checked_add"
REGS = "std::collections::HashMap::<RegisterId, RegisterType, BuildHasherDefault<FxHasher>>"
IT = "std::slice::Iter<'_, RegisterId>"


def inner(text):
    p = reader(text, INNER)
    p.label, = [k for k, v in p.graph.items() if "as Slice).0:" in v]
    p.call("$dst = &mut (((*$inst) as Slice).0: RegisterId); $packed = &mut (((*$inst) as Slice).1: RegisterId); "
           "$offset = &mut (((*$inst) as Slice).2: usize); $width = &mut (((*$inst) as Slice).3: usize); "
           "$_map = &$defs; $_id = &(*$packed); $found = " + REGS.replace("RegisterType", "Vec<RegisterId>") +
           "::get::<RegisterId>(move $_map, move $_id)")
    p.option("found", "skip")
    p.call("$args = copy (($found as Some).0: &Vec<RegisterId>); $_o = copy (*$offset); $_w = copy (*$width); "
           "$sum = " + ADD + "(move $_o, move $_w)")
    p.option("sum", "skip")
    p.call("$end = copy (($sum as Some).0: usize); $base = const 0_usize; "
           "$xs = <Vec<RegisterId> as Deref>::deref(copy $args)")
    p.call("$it = core::slice::<impl [RegisterId]>::iter(copy $xs)")
    p.call("$rev = <"+IT+" as Iterator>::rev(move $it)")
    p.call("$copy = <Rev<"+IT+"> as Iterator>::copied::<'_, RegisterId>(move $rev)")
    p.call("$all = <Copied<Rev<"+IT+">> as IntoIterator>::into_iter(move $copy)")
    p.block("$loop = move $all; goto -> @head;")
    p.at("head").call("$_it = &mut $loop; $next = <Copied<Rev<"+IT+">> as Iterator>::next(copy $_it)")
    p.block("$_d = discriminant($next); switchInt(move $_d) -> [0: @skip, 1: @_next, otherwise: @bad];")
    p.call("$x = copy (($next as Some).0: RegisterId); $_r = &$x; $ty = " + REGS +
           "::get::<RegisterId>(copy $regs, copy $_r)")
    p.option("ty", "skip")
    p.call("$t = copy (($ty as Some).0: &RegisterType); $w = RegisterType::width(copy $t)")
    p.call("$_b = copy $base; $add = " + ADD + "(move $_b, copy $w)")
    p.option("add", "skip")
    p.branch("advance", prefix="$top = copy (($add as Some).0: usize); $_o = copy (*$offset); "
             "$_b = copy $base; $_ok = %lo(move $_o, move $_b); ",flag="_ok")
    p.branch("advance", prefix="$_ok = %hi(copy $end, copy $top); ", flag="_ok")
    p.block('$o = copy (*$offset); $b = copy $base; $sub = SubWithOverflow(copy $o, copy $b); '
            'assert(!move ($sub.1: bool), "attempt to compute `{} - {}`, which would overflow", '
            'move $o, move $b) -> [success: @_next, unwind: @_cleanup];')
    p.branch("slice", prefix="$k = move ($sub.0: usize); $_ok = %off(copy $k, const 0_usize); ", flag="_ok")
    p.branch("slice", prefix="$_w = copy (*$width); $_ok = %full(move $_w, copy $w); ", flag="_ok")
    p.call("$_d = &(*$dst); $type = " + REGS + "::get::<RegisterId>(copy $regs, move $_d)")
    p.call("$_l = &$type; $_r = Option::<&RegisterType>::Some(copy $t); $_y = &$_r; "
           "$eq = <Option<&RegisterType> as PartialEq>::eq(move $_l, move $_y)")
    p.branch("slice",flag="eq")
    for rule, op in (("$_op = Ident; ", "Unary(move $_d, move $_op, copy $x)"),
                     ("$_w = copy (*$width); ", "Slice(move $_d, copy $x, copy $k, move $_w)")):
        if op.startswith("Slice"):
            p.at("slice")
        new = "$" + op[:4]
        p.call("$_d = copy (*$dst); " + rule + new + " = SIRInstruction::<A>::" + op + "; drop((*$inst))")
        p.block("(*$inst) = move " + new + "; goto -> @join;")
    p.at("join").block("goto -> @skip;")
    p.at("advance").block("$base = copy $top; goto -> @head;")
    check_inputs(text, INNER, concat_defs=p.bound["defs"], register_map=p.bound["regs"])
    return [p.bound[k] for k in ("lo","hi","off","full")]



def outer(text):
    check_inputs(text, OUTER, args="_1", register_map="_2", offset="_3", width="_4")
    p = reader(text, OUTER)

    def attempt(name, ty="usize"):
        p.normal(f"${name}Try = <Option<{ty}> as Try>::branch(move ${name})")
        p.block(f"$_d = discriminant(${name}Try); switchInt(move $_d) -> [0: @_next, 1: @{name}None, otherwise: @bad];")
        return f"${name}Some = copy ((${name}Try as Continue).0: {ty}); "

    p.normal("$end = " + ADD + "(copy _3, copy _4)")
    p.normal(attempt("end") + "$start = const 0_usize; $low = Option::<usize>::None; "
             "$it = core::slice::<impl [RegisterId]>::iter(copy _1)")
    p.normal("$enum = <"+IT+" as Iterator>::enumerate(move $it)")
    p.normal("$rev = <Enumerate<"+IT+"> as Iterator>::rev(move $enum)")
    p.normal("$all = <Rev<Enumerate<"+IT+">> as IntoIterator>::into_iter(move $rev)")
    p.block("$loop = move $all; goto -> @head;")
    p.at("head").normal("$_it = &mut $loop; $next = <Rev<Enumerate<"+IT+">> as Iterator>::next(copy $_it)")
    p.block("$_d = discriminant($next); switchInt(move $_d) -> [0: @empty, 1: @_next, otherwise: @bad];")
    p.branch("add", flag="_ok", prefix="$i = copy ((($next as Some).0: (usize, &RegisterId)).0: usize); "
             "$arg = copy ((($next as Some).0: (usize, &RegisterId)).1: &RegisterId); "
             "$_s = copy $start; $_ok = %first(move $_s, copy _3); ")
    p.block("$_low = Option::<usize>::Some(copy $i); $low = move $_low; goto -> @add;")
    p.at("add").normal("$base = copy $start; $type = " + REGS + "::get::<RegisterId>(copy _2, copy $arg)")
    p.normal(attempt("type","&RegisterType") + "$w = RegisterType::width(copy $typeSome)")
    p.normal("$top = " + ADD + "(move $base, move $w)")
    p.branch("head", flag="_ok", prefix=attempt("top") + "$start = copy $topSome; "
             "$_s = copy $start; $_ok = %stop(move $_s, copy $endSome); ")
    p.normal("$from = copy $low; $fromTry = <Option<usize> as Try>::branch(move $from)")
    p.block("$_d = discriminant($fromTry); switchInt(move $_d) -> [0: @_next, 1: @fromNone, otherwise: @bad];")
    p.normal("$j = copy (($fromTry as Continue).0: usize); $range = std::ops::RangeInclusive::<usize>::new(copy $i, copy $j)")
    p.normal("$xs = <[RegisterId] as Index<std::ops::RangeInclusive<usize>>>::index(copy _1, move $range)")
    p.branch("no",flag="_ok",prefix="$_s = copy $start; $_ok = %last(move $_s, copy $endSome); ")
    p.branch("no",flag="_ok",prefix="$_n = PtrMetadata(copy $xs); $_ok = %count(move $_n, const 1_usize); ")
    p.block("$_n = PtrMetadata(copy $xs); $_m = PtrMetadata(copy _1); $keep = %short(move $_n, move $_m); goto -> @done;")
    p.at("no").block("goto -> @done;")
    p.at("done").normal("_0 = core::bool::<impl bool>::then_some::<&[RegisterId]>(move $keep, copy $xs)")
    p.block("return;")
    for label in ("endNone","typeNone","topNone","fromNone"):
        p.at(label).normal("_0 = <Option<&[RegisterId]> as FromResidual<Option<!>>>::from_residual(const Option::<!>::None)")
        p.block("return;")
    p.at("empty").block("_0 = Option::<&[RegisterId]>::None; goto -> @finish;")
    p.at("finish").block("return;")
    return [p.bound[k] for k in ("first","stop","last","count","short")]


TABLE = ("&((*_1).2: std::collections::HashMap<RegisterId, RegisterType, "
         "std::hash::BuildHasherDefault<fxhash::FxHasher>>)")


def pair(text):
    p = reader(text, PAIR)
    p.label, = [k for k,v in p.graph.items() if "as Unary).0:" in v]
    h = REGS.replace("RegisterType","(Vec<RegisterId>, usize)")
    p.call("$dst = copy (((*$inst) as Unary).0: RegisterId); $red = copy (((*$inst) as Unary).1: UnaryOp); "
           "$packed = copy (((*$inst) as Unary).2: RegisterId); $_map = &$packs; $_r = &$packed; "
           "$entry = " + h + "::get::<RegisterId>(move $_map, copy $_r)")
    p.option("entry","skip")
    p.block("$_e = no_retag copy (($entry as Some).0: &(Vec<RegisterId>, usize)); "
            "switchInt(copy ((*$_e).1: usize)) -> [1: @_next, otherwise: @skip];")
    p.call("$_e = no_retag copy (($entry as Some).0: &(Vec<RegisterId>, usize)); "
           "$_v = &((*$_e).0: Vec<RegisterId>); $xs = <Vec<RegisterId> as Index<RangeFull>>::index(copy $_v, const RangeFull)")
    p.branch("skip",flag="_ok",prefix="$_n = PtrMetadata(copy $xs); $_ok = Eq(copy $_n, const 2_usize); ")
    prefix = "$x = copy (*$xs)[0 of 2]; $y = copy (*$xs)[1 of 2]; "
    for r in ("x", "y"):
        p.call(prefix + "$_t = " + TABLE + f"; $_r = &${r}; ${r}Ty = <" + REGS.replace("::<","<") +
               " as Index<&RegisterId>>::index(move $_t, copy $_r)")
        p.call(f"${r}Width = RegisterType::width(copy ${r}Ty)")
        p.branch("_next","skip",flag="_bad",prefix=f"$_bad = %{r}Test(move ${r}Width, const 1_usize); ")
        prefix = ""
    p.block("$_d = discriminant($red); switchInt(move $_d) -> [7: @and, 8: @or, 9: @xor, otherwise: @skip];")
    for op in ("and","or","xor"):
        p.at(op).block(f"$op = BinaryOp::%{op}Op; goto -> @new;")
    p.at("new").block("$_op = copy $op; $write = SIRInstruction::<A>::Binary(copy $dst, copy $x, move $_op, copy $y); goto -> @update;")
    p.at("update").call("drop((*$inst))")
    p.block("(*$inst) = move $write; goto -> @skip;")
    check_inputs(text,PAIR,packs=p.bound["packs"])
    return [p.bound[k] for k in ("xTest","yTest","andOp","orOp","xorOp")]


def from_mir(text):
    check_inputs(text, PLANES, four_state="_1", before="_2", after="_3")
    p = PathReader(blocks(text, PLANES))
    p.block("switchInt(copy _1) -> [0: @two, otherwise: @four];")
    p.at("four").block("_0 = const true; goto -> @done;")
    p.at("two").block("$_a = %a(copy _2, const 64_usize); $_b = %b(copy _3, const 64_usize); "
                      "_0 = Eq(move $_a, move $_b); goto -> @done;")
    p.at("done").block("return;")
    x,y,*ops = pair(text)
    return tuple(MIR[k] for k in (p.bound["a"],p.bound["b"],*inner(text),*outer(text),x,y)) + tuple(ops)



def emit(rules):
    a,b,lo,hi,off,full,start,stop,end,count,short,left,right,bit_and,bit_or,bit_xor = rules
    return f"""
namespace Optimizer.Projected

def sameLoadPlanes (four : Bool) (n m : Nat) :=
  four || (decide (n {a} 64) == decide (m {b} 64))

def insideField (offset base finish top : Nat) :=
  decide (offset {lo} base) && decide (finish {hi} top)

def fieldIdent (k n w : Nat) (same : Bool) := k {off} 0 && n {full} w && same
def fieldsBegin (pos offset : Nat) := pos {start} offset
def fieldsEnd (pos finish : Nat) := decide (pos {stop} finish)
def fieldsKeep (pos finish k n : Nat) :=
  pos {end} finish && decide (k {count} 1) && decide (k {short} n)
def rejectPair (x y : Nat) := x {left} 1 || y {right} 1

inductive PairReduction where
  | all | any | parity
  deriving DecidableEq

def pairOp : PairReduction → Opcode
  | .all => .{bit_and}
  | .any => .{bit_or}
  | .parity => .{bit_xor}

theorem load_planes (four n m) :
    sameLoadPlanes four n m = (four || (decide (n ≤ 64) == decide (m ≤ 64))) := by rfl
theorem field_inside (k b e t) : insideField k b e t = (decide (k ≥ b) && decide (e ≤ t)) := by rfl
theorem field_ident (k n w s) : fieldIdent k n w s = (k == 0 && n == w && s) := by rfl
theorem fields_begin (k n) : fieldsBegin k n = (k == n) := by rfl
theorem fields_end (k n) : fieldsEnd k n = decide (k ≥ n) := by rfl
theorem fields_keep (p e k n) :
    fieldsKeep p e k n = (p == e && decide (k > 1) && decide (k < n)) := by rfl
theorem reject_pair (x y) : rejectPair x y = (x != 1 || y != 1) := by rfl
theorem pair_op (op) : pairOp op = match op with
    | .all => .And | .any => .Or | .parity => .Xor := by cases op <;> rfl

#print axioms load_planes
#print axioms field_inside
#print axioms field_ident
#print axioms fields_begin
#print axioms fields_end
#print axioms fields_keep
#print axioms reject_pair
#print axioms pair_op
end Optimizer.Projected
"""
