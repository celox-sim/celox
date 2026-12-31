"""Project the bounds, clipping, source offsets and order in partial forwarding."""

import re

from dce_rules import BRANCH, CALL, EDGE
from typed_rules import blocks, check_inputs, closure_type, find, headers, match, unique


def from_source(function, one, path):
    source = "".join(re.sub(r"//[^\n]*", "", path.read_text()).split())
    contains, left, right = one(
        re.escape(
            "implPiece{fnnew(src:RegisterId,start:usize,bits:usize)->Option<Self>{"
            "ifbits==0{returnNone;}letend=start.checked_add(bits)?;Some(Self{start,end,src,low:0,})}"
            "fncontains(self,other:Self)->bool{self.start<=other.start&&other.end"
        ) + "(<=|<)" + re.escape("self.end}fnleft(self,cut:usize)->Option<Self>{(self.start")
        + "(<=|<)" + re.escape("cut).then_some(Self{end:self.end.min(cut),..self})}"
                              "fnright(self,cut:usize)->Option<Self>{ifself.end")
        + "(<=|<)" + re.escape("cut{returnNone;}letskip=cut.saturating_sub(self.start);"
                              "Some(Self{start:self.start+skip,low:self.low+skip,..self})}}"),
        source,
    )
    one(re.escape(
        "letold=ifself.pieces.is_empty(){std::slice::from_ref(&self.base)}else{&self.pieces};"
        "letmutnext=Vec::with_capacity(old.len()+2);"
        "next.extend(old.iter().filter_map(|p|p.left(write.start)));next.push(write);"
        "next.extend(old.iter().filter_map(|p|p.right(write.end)));self.pieces=next;"
    ), source)
    whole = one(
        re.escape("{letmutargs=Vec::with_capacity(pieces.len());forpinpieces{letwidth=p.end-p.start;"
                  "letarg=ifp.low==0&&register_map[&p.src].width()") + "(==|!=)"
        + re.escape("width{p.src}else{lettmp=alloc_reg(register_map,reg_counter,width);"
                    "code.push(SIRInstruction::Slice(tmp,p.src,p.low,width));tmp};args.push(arg);}"
                    "ifargs.len()==1{code.push(SIRInstruction::Unary(dst,UnaryOp::Ident,args[0]));}"
                    "else{args.reverse();code.push(SIRInstruction::Concat(dst,args));}}") + "$",
        function(path, "synthesize_load"),
    )
    end = one(
        re.escape("ifletSome(previous)=var_states.insert(*addr,state)&&previous.base.start==base.start"
                  "&&previous.base.end") + "(==|!=)"
        + re.escape("base.end&&!previous.pieces.is_empty(){synthesize_load(*dst,&previous.pieces,"
                    "register_map,reg_counter,&mutcode,);continue;}"),
        function(path, "partial_forward_block"),
    )
    one(re.escape("&&state.base.contains(write)&&super::sir_analysis::can_forward_planes("
                  "four_state,state.base.end-state.base.start,*src,known,){state.overlay(write);}"
                  "else{var_states.remove(addr);}"), function(path, "partial_forward_block"))
    return contains, left, right, whole, end


def method(text, name):
    return unique(
        (s[3:-1] for s in headers(text)
         if s.startswith("fn pass_partial_forward::<impl at ") and s.endswith(f">::{name}(")),
        f"partial forwarding {name}",
    )


def contains(text):
    return method(text, "contains")


def left(text):
    return method(text, "left")


def right(text):
    return method(text, "right")


def constructor(text):
    g = blocks(text, method(text, "new"))
    test = match(g["bb0"], "$flag = Eq(copy _3, const 0_usize); " + BRANCH)
    zero = match(g[test["yes"]], "_0 = Option::<Piece>::None; goto -> @end;")
    match(g[zero["end"]], "return;")
    add = match(g[test["no"]], "$v = core::num::<impl usize>::checked_add(copy _2, copy _3)" + CALL)
    check = match(g[add["next"]], "$x = <Option<usize> as Try>::branch(move $v)" + CALL, v=add["v"])
    split = match(g[check["next"]], "$tag = discriminant($x); switchInt(move $tag) -> "
                  "[0: @ok, 1: @none, otherwise: @bad];", x=check["x"])
    match(g[split["none"]], "_0 = <Option<Piece> as FromResidual<Option<!>>>::from_residual("
          "const Option::<!>::None)" + CALL, next=zero["end"])
    match(g[split["ok"]], "$hi = copy (($x as Continue).0: usize); $p = Piece { start: copy _2, "
          "end: copy $hi, src: copy _1, low: const 0_usize }; "
          "_0 = Option::<Piece>::Some(move $p); goto -> @end;", x=check["x"], **zero)


def bounds(text):
    g = blocks(text, contains(text))
    test = match(g["bb0"], "$a = copy (_1.0: usize); $b = copy (_2.0: usize); "
                 "$flag = Le(move $a, move $b); " + BRANCH)
    upper = match(g[test["yes"]], "$a = copy (_2.1: usize); $b = copy (_1.1: usize); "
                  "_0 = %op(move $a, move $b); goto -> @end;")
    match(g[test["no"]], "_0 = const false; goto -> @end;", end=upper["end"])
    match(g[upper["end"]], "return;")
    return upper["op"]


def prefix(text):
    g = blocks(text, left(text))
    clip = match(g["bb0"], "$a = copy (_1.0: usize); $test = %op(move $a, copy _2); "
                 "$b = copy (_1.1: usize); $hi = <usize as Ord>::min(move $b, copy _2)" + CALL)
    option = match(g[clip["next"]], "$p = Piece { start: copy (_1.0: usize), end: move $hi, "
                   "src: copy (_1.2: celox_sir::RegisterId), low: copy (_1.3: usize) }; "
                   "_0 = core::bool::<impl bool>::then_some::<Piece>(move $test, move $p)" + CALL,
                   hi=clip["hi"], test=clip["test"])
    match(g[option["next"]], "return;")
    return clip["op"]


def suffix(text):
    g = blocks(text, right(text))
    test = match(g["bb0"], "$b = copy (_1.1: usize); $flag = %op(move $b, copy _2); " + BRANCH)
    dropped = match(g[test["yes"]], "_0 = Option::<Piece>::None; goto -> @end;")
    match(g[dropped["end"]], "return;")
    cut = match(g[test["no"]], "$a = copy (_1.0: usize); "
                "$skip = core::num::<impl usize>::saturating_sub(copy _2, move $a)" + CALL)
    add = ('$x = copy (_1.%field: usize); $sum = AddWithOverflow(copy $x, copy $skip); '
           'assert(!move ($sum.1: bool), "attempt to compute `{} + {}`, which would overflow", '
           'move $x, copy $skip) -> [success: @ok, unwind continue];')
    lo = match(g[cut["next"]], add, skip=cut["skip"], field="0")
    pos = match(g[lo["ok"]], "$start = move ($prev.0: usize); " + add,
                prev=lo["sum"], skip=cut["skip"], field="3")
    match(g[pos["ok"]], "$low = move ($sum.0: usize); $p = Piece { start: move $start, "
          "end: copy (_1.1: usize), src: copy (_1.2: celox_sir::RegisterId), low: move $low }; "
          "_0 = Option::<Piece>::Some(move $p); goto -> @end;", **pos, **dropped)
    return test["op"]


def overlay(text):
    name = method(text, "overlay")
    g = blocks(text, name)

    def extend(block, field, op, **bind):
        fn = name + f"::{{closure#{field}}}"
        closure = closure_type(text, fn)
        cg = blocks(text, fn)
        call = match(cg["bb0"], "$p = copy (*_2); $ptr = no_retag copy ((*_1).0: &usize); "
                     f"$cut = copy (*$ptr); _0 = Piece::{op}(move $p, move $cut)" + CALL)
        match(cg[call["next"]], "return;")
        it = match(block, "$out = &mut $v; $in = copy $old; "
                   "$iter = core::slice::<impl [Piece]>::iter(move $in)" + EDGE, **bind)
        filtered = match(g[it["next"]], "$ref = &(_2.%field: usize); $f = $closure" +
                         " { write__%cut: move $ref }; $items = <std::slice::Iter<'_, Piece> as Iterator>"
                         "::filter_map::<Piece, $closure" + ">(move $iter, move $f)" + EDGE,
                         closure=closure, field=str(field), cut=("start", "end")[field], iter=it["iter"], cleanup=it["cleanup"])
        end = match(g[filtered["next"]], "$unit = <Vec<Piece> as Extend<Piece>>::extend::<"
                    "FilterMap<std::slice::Iter<'_, Piece>, $closure" + ">>(move $out, move $items)" + EDGE,
                    closure=closure, out=it["out"], items=filtered["items"], cleanup=it["cleanup"])
        return it, end["next"]

    init = match(find(g, "Vec::<Piece>::with_capacity("),
                 "$size = move ($sum.0: usize); $drop = const true; "
                 "$v = Vec::<Piece>::with_capacity(move $size)" + CALL)
    before, push = extend(g[init["next"]], 0, "left", v=init["v"])
    middle = match(g[push], "$ptr = &mut $v; $unit = Vec::<Piece>::push(move $ptr, copy _2)" + EDGE,
                   v=init["v"], cleanup=before["cleanup"])
    _, write = extend(g[middle["next"]], 1, "right", v=init["v"], old=before["old"])
    vec = "std::vec::Vec<optimizer::passes::memory::pass_partial_forward::Piece>"
    replace = match(g[write], "$drop = const false; $res = move $v; drop(((*_1).1: " + vec + "))" + EDGE,
                    v=init["v"], drop=init["drop"])
    match(g[replace["next"]], "((*_1).1: " + vec + ") = move $res; _0 = const (); "
          "$drop = const false; return;", drop=init["drop"], res=replace["res"])


def synthesis(text):
    g = blocks(text, "synthesize_load")
    reg = "celox_sir::RegisterId"
    vec = "Vec::<celox_sir::RegisterId>"
    inst = "celox_sir::SIRInstruction::<RegionedAbsoluteAddrBase<StateObjectId>>::"
    emit = ("; $u = Vec::<celox_sir::SIRInstruction<RegionedAbsoluteAddrBase<StateObjectId>>>"
            "::push(copy _5, move $i)" + EDGE)
    width = match(find(g, "SubWithOverflow"), "$p = copy (($some as Some).0: "
                  "&optimizer::passes::memory::pass_partial_forward::Piece); "
                  "$hi = copy ((*$p).1: usize); $lo = copy ((*$p).0: usize); "
                  '$sub = SubWithOverflow(copy $hi, copy $lo); assert(!move ($sub.1: bool), '
                  '"attempt to compute `{} - {}`, which would overflow", move $hi, move $lo) '
                  '-> [success: @ok, unwind: @cleanup];')
    whole = match(g[width["ok"]], "$bits = move ($sub.0: usize); $low = copy ((*$p).3: usize); "
                  "$flag = Eq(move $low, const 0_usize); " + BRANCH, **width)
    lookup = match(g[whole["yes"]], "$m = &(*_3); $r = &((*$p).2: celox_sir::RegisterId); "
                   "$ty = <std::collections::HashMap<celox_sir::RegisterId, celox_sir::RegisterType, "
                   "BuildHasherDefault<FxHasher>> as Index<&celox_sir::RegisterId>>::index(move $m, copy $r)"
                   + EDGE, **width)
    size = match(g[lookup["next"]], "$n = celox_sir::RegisterType::width(copy $ty)" + EDGE,
                 ty=lookup["ty"], **width)
    test = match(g[size["next"]], "$flag = %op(move $n, copy $bits); " + BRANCH, n=size["n"],
                 bits=whole["bits"], no=whole["no"])
    full = match(g[test["yes"]], "$arg = copy ((*$p).2: celox_sir::RegisterId); goto -> @push;", **width)
    part = match(g[whole["no"]], "$tmp = alloc_reg(copy _3, copy _4, copy $bits)" + EDGE,
                 bits=whole["bits"], **width)
    clip = match(g[part["next"]], "$src = copy ((*$p).2: celox_sir::RegisterId); "
                 "$low = copy ((*$p).3: usize); $i = " + inst + "Slice(copy $tmp, move $src, move $low, "
                 "copy $bits)" + emit, tmp=part["tmp"], bits=whole["bits"], **width)
    match(g[clip["next"]], "$arg = copy $tmp; goto -> @push;", tmp=part["tmp"], **full)
    args = match(g[full["push"]], "$v = &mut $args; $item = copy $arg; $u = "
                 + vec + "::push(move $v, move $item)" + EDGE, **full, **width)["args"]
    length = match(find(g, vec + "::len("), "$v = &$args; $n = " + vec + "::len(move $v)" + EDGE,
                   args=args, **width)
    one = match(g[length["next"]], "$flag = Eq(move $n, const 1_usize); " + BRANCH, n=length["n"])
    single = match(g[one["yes"]], "$op = Ident; $v = &$args; $ptr = <Vec<" + reg +
                   "> as Index<usize>>::index(move $v, const 0_usize)" + EDGE, args=args, **width)
    match(g[single["next"]], "$x = copy (*$ptr); $i = " + inst + "Unary(copy _1, move $op, move $x)"
          + emit, ptr=single["ptr"], op=single["op"], **width)
    many = match(g[one["no"]], "$v = &mut $args; $slice = <Vec<" + reg +
                 "> as DerefMut>::deref_mut(move $v)" + EDGE, args=args, **width)
    order = match(g[many["next"]], "$u = core::slice::<impl [" + reg + "]>::reverse(copy $slice)" + EDGE,
                  slice=many["slice"], **width)
    match(g[order["next"]], "$drop = const false; $v = move $args; $i = " + inst +
          "Concat(copy _1, move $v)" + emit, args=args)
    return test["op"]



def repeated_load(text):
    g = blocks(text, "partial_forward_block")
    piece = "optimizer::passes::memory::pass_partial_forward::Piece"
    state = "optimizer::passes::memory::pass_partial_forward::VarState"
    addr = "celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>"
    table = ("std::collections::HashMap::<RegionedAbsoluteAddrBase<StateObjectId>, VarState, "
             "BuildHasherDefault<FxHasher>>")
    some = "$tag = discriminant($opt); switchInt(move $tag) -> [1: @yes, 0: @no, otherwise: @bad];"
    new = match(find(g, f"as Some).0: &mut {state}"), f"$slot = move (($o as Some).0: &mut {state}); "
                "$x = copy (*$src); $k = copy (*$off); $n = copy (*$width); "
                "$opt = Piece::new(move $x, move $k, move $n)" + EDGE)
    part = match(g[new["next"]], some, opt=new["opt"])
    inside = match(g[part["yes"]], f"$w = copy (($opt as Some).0: {piece}); $base = copy ((*$slot).0: {piece}); "
                   "$flag = Piece::contains(move $base, copy $w)" + EDGE, opt=new["opt"], slot=new["slot"])
    ok = match(g[inside["next"]], BRANCH, flag=inside["flag"], no=part["no"])
    size = match(g[ok["yes"]], f"$end = copy (((*$slot).0: {piece}).1: usize); "
                 f"$start = copy (((*$slot).0: {piece}).0: usize); $sub = SubWithOverflow(copy $end, copy $start); "
                 'assert(!move ($sub.1: bool), "attempt to compute `{} - {}`, which would overflow", move $end, move $start) '
                 '-> [success: @next, unwind: @cleanup];', slot=new["slot"])
    call = match(g[size["next"]], "$n = move ($sub.0: usize); $x = copy (*$src); "
                 "$flag = can_forward_planes(copy _4, move $n, move $x, copy _5)" + EDGE,
                 sub=size["sub"], src=new["src"])
    check_inputs(text, "partial_forward_block", four_state="_4", known="_5", src=new["src"],
                 off=new["off"], width=new["width"])
    gate = match(g[call["next"]], BRANCH, flag=call["flag"], no=part["no"])
    match(g[gate["yes"]], "$u = VarState::overlay(copy $slot, copy $w)" + EDGE,
          slot=new["slot"], w=inside["w"])
    match(g[part["no"]], "$t = &mut $states; $r = " + table +
          "::remove::<RegionedAbsoluteAddrBase<StateObjectId>>(move $t, copy $a)" + EDGE)
    load = match(find(g, "as Load).0: celox_sir::RegisterId"),
                 "$dst = &(((*$i) as Load).0: celox_sir::RegisterId); $a = &(((*$i) as Load).1: "
                 + addr + "); $k = &(((((*$i) as Load).2: celox_sir::SIROffset) as Static).0: usize); "
                 "$n = &(((*$i) as Load).3: usize); $r = copy (*$dst); $lo = copy (*$k); "
                 "$width = copy (*$n); $opt = Piece::new(move $r, move $lo, move $width)" + EDGE)
    test = match(g[load["next"]], some, opt=load["opt"])
    base = match(g[test["yes"]], "$base = copy (($opt as Some).0: " + piece + "); "
                 "$vec = Vec::<Piece>::new()" + EDGE, opt=load["opt"])
    put = match(g[base["next"]], "$slot = VarState { base: copy $base, pieces: move $vec }; "
                "$tbl = &mut $states; $addr = copy (*$a); $opt = " + table +
                "::insert(move $tbl, move $addr, copy $slot)" + EDGE,
                base=base["base"], vec=base["vec"], a=load["a"])
    match(g[test["no"]], "$tbl = &mut $states; $out = " + table +
          "::remove::<RegionedAbsoluteAddrBase<StateObjectId>>(move $tbl, copy $a)" + EDGE,
          states=put["states"], a=load["a"])
    old = match(g[put["next"]], some, opt=put["opt"])
    compare = ("$x = copy (($previous.0: " + piece + ").%field: usize); $y = copy ($base.%field: usize); "
               "$flag = %op(move $x, move $y); " + BRANCH)
    lo = match(g[old["yes"]], "$previous = move (($opt as Some).0: " + state + "); " + compare,
               opt=put["opt"], base=base["base"], field="0", op="Eq")
    hi = match(g[lo["yes"]], compare, previous=lo["previous"], base=base["base"], field="1", no=lo["no"])
    parts = "&($previous.1: std::vec::Vec<" + piece + ">)"
    empty = match(g[hi["yes"]], "$pieces = " + parts + "; $flag = Vec::<Piece>::is_empty(move $pieces)"
                  + EDGE, previous=lo["previous"])
    branch = match(g[empty["next"]], BRANCH, flag=empty["flag"], yes=lo["no"])
    args = match(g[branch["no"]], "$r = copy (*$dst); $v = " + parts +
                 "; $args = <Vec<Piece> as Deref>::deref(copy $v)" + EDGE,
                 previous=lo["previous"], dst=load["dst"])
    call = match(g[args["next"]], "$ptr = &mut $code; $unit = synthesize_load(move $r, copy $args, "
                 "copy _2, copy _3, copy $ptr)" + EDGE, r=args["r"], args=args["args"])
    done = match(g[call["next"]], "drop($previous)" + EDGE, previous=lo["previous"])
    match(g[done["next"]], "drop($inst)" + EDGE)
    match(g[lo["no"]], "drop($previous)" + EDGE, previous=lo["previous"], next=old["no"])
    return hi["op"]



def from_mir(text):
    constructor(text)
    overlay(text)
    ops = {"Le": "<=", "Lt": "<", "Eq": "==", "Ne": "!="}
    return tuple(ops[x(text)] for x in (bounds, prefix, suffix, synthesis, repeated_load))


def emit(rules):
    ops = {"<=": "≤", "<": "<", "==": "=", "!=": "≠"}
    inside, before, after, whole, end = (ops[x] for x in rules)
    return f"""
namespace Optimizer.Projected
open Sir.Execution.Partial

def piece (max src start bits : Nat) : Option Piece :=
  if bits = 0 then none
  else if start + bits ≤ max then some ⟨start, start + bits, src, 0⟩ else none

def coversPiece (p q : Piece) := decide (p.start ≤ q.start) && decide (q.stop {inside} p.stop)

def prefixPiece (p : Piece) (cut : Nat) : Option Piece :=
  if p.start {before} cut then some {{ p with stop := min p.stop cut }} else none

def suffixPiece (p : Piece) (cut : Nat) : Option Piece :=
  if p.stop {after} cut then none
  else
    let skip := cut - p.start
    some {{ p with start := p.start + skip, low := p.low + skip }}

def overlay (old : List Piece) (w : Piece) :=
  old.filterMap (prefixPiece · w.start) ++ w :: old.filterMap (suffixPiece · w.stop)

def wholePiece (p : Piece) (n : Nat) := decide (p.low = 0) && decide (n {whole} p.bits)

def rebuild (base : Piece) (k n : Nat) (dirty : Bool) :=
  decide (base.start = k) && decide (base.stop {end} k + n) && dirty

theorem piece_read (base : Piece) (k n : Nat) (dirty : Bool) :
    rebuild base k n dirty = true ↔ base.start = k ∧ base.stop = k + n ∧ dirty = true := by
  simp [rebuild, and_assoc]

def packPieces (args : List α) := if args.length = 1 then args else args.reverse

theorem piece_eq (n src k size : Nat) : piece n src k size = Piece.make n src k size := by
  by_cases h : size = 0 <;> simp [piece, Piece.make, h]

theorem piece_contains (p q : Piece) : coversPiece p q = p.contains q := by
  simp [coversPiece, Piece.contains]

theorem piece_left (p : Piece) (k : Nat) : prefixPiece p k = p.left k := by
  unfold prefixPiece Piece.left
  rfl

theorem piece_right (p : Piece) (k : Nat) : suffixPiece p k = p.right k := by
  simp [suffixPiece, Piece.right, show p.start + (k - p.start) = max p.start k by omega]

theorem piece_whole (p : Piece) (n : Nat) : wholePiece p n = p.whole n := by
  simp [wholePiece, Piece.whole]

theorem piece_order (args : List α) : packPieces args = args.reverse := by
  unfold packPieces
  split
  · rename_i h
    obtain ⟨a, rfl⟩ := List.length_eq_one_iff.mp h
    rfl
  · rfl

#print axioms piece_read
#print axioms piece_eq
#print axioms piece_contains
#print axioms piece_left
#print axioms piece_right
#print axioms piece_whole
#print axioms piece_order
end Optimizer.Projected
"""
