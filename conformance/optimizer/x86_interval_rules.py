"""Translate the constant, conflict and boundary tests in KnownBits::compare."""

from arithmetic_rules import KINDS, LEAN, OPS
from dce_rules import BRANCH, CALL
from typed_rules import blocks, match
from x86_facts_rules import method, source

BOUNDS=("min_left","max_left","min_right","max_right")
LONG="native::mir_opt::known_bits::KnownBits"


def from_source(function,one,path):
    constants,conflict,eq,ne,sign,ranges,fallback=one(
        r"^fncompare\(self,other:Self,kind:CmpKind\)->Self\{"
        r"iflet\(Some\(lhs\),Some\(rhs\)\)=\(self\.value\(\),other\.value\(\)\)\{"
        r"letvalue=matchkind\{([^{}]*)\};returnSelf::constant\(u64::from\(value\)\);\}"
        r"if\(self\.zero&other\.one\)\|\(self\.one&other\.zero\)([!=]+)0\{matchkind\{"
        r"CmpKind::Eq=>returnSelf::constant\(([01])\),CmpKind::Ne=>returnSelf::constant\(([01])\),_=>\{\}\}\}"
        r"letsigned=matches!\(kind,CmpKind::LtS\|CmpKind::LeS\|CmpKind::GtS\|CmpKind::GeS\);"
        r"let\(left,right\)=ifsigned\{letsign=Self::constant\(1<<(\d+)\);"
        r"\(self\.xor\(sign\),other\.xor\(sign\)\)\}else\{\(self,other\)\};"
        r"let\(min_left,max_left\)=\(left\.one,!left\.zero\);let\(min_right,max_right\)=\(right\.one,!right\.zero\);"
        r"letvalue=matchkind\{([^{}]*)_=>None,\};ifletSome\(value\)=value\{"
        r"returnSelf::constant\(u64::from\(value\)\);\}Self::default\(\)\.truncate\((\d+)\)\}$",
        source(one,path,"compare"))
    table={}
    for row in constants.removesuffix(",").split(","):
        key,x,op,y=one(r"^CmpKind::(\w+)=>(lhs|\(lhsasi64\))([!=<>]+)(rhs|\(rhsasi64\))$",row)
        if key in table or (x=="lhs")!=(y=="rhs"):
            raise ValueError(f"invalid comparison {row}")
        table[key]=(x!="lhs",op)
    if set(table)!=set(KINDS):
        raise ValueError("expected all comparison cases")
    tests={k:[] for k in KINDS[2:]}
    for row in ranges.removesuffix(",").split(","):
        u,s,x,op,y,value=one(r"^CmpKind::(\w+)\|CmpKind::(\w+)if(\w+)([<>]=?)(\w+)=>Some\((\w+)\)$",row)
        for key in (u,s):
            tests[key].append((BOUNDS.index(x),op,BOUNDS.index(y),value))
    return table,conflict,eq,ne,sign,tests,fallback


def exact(g):
    first=match(g["bb0"],"$l = KnownBits::value(copy _1)"+CALL)
    second=match(g[first["next"]],"$r = KnownBits::value(copy _2)"+CALL)
    pair=match(g[second["next"]],"$p = (move $l, move $r); $d = discriminant(($p.0: std::option::Option<u64>)); "
        "switchInt(move $d) -> [1: @second, 0: @other, otherwise: @bad];",l=first["l"],r=second["r"])
    yes=match(g[pair["second"]],"$test = discriminant(($p.1: std::option::Option<u64>)); "
        "switchInt(move $test) -> [1: @start, 0: @other, otherwise: @bad];",**pair)
    match(g[pair["bad"]],"unreachable;")
    cases=", ".join(f"{pos}: @{kind}" for pos,kind in enumerate(KINDS))
    start=match(g[yes["start"]],"$x = copy ((($p.0: std::option::Option<u64>) as Some).0: u64); "
        "$y = copy ((($p.1: std::option::Option<u64>) as Some).0: u64); "
        "$d = discriminant(_3); switchInt(move $d) -> ["+cases+", otherwise: @bad];",p=pair["p"],bad=pair["bad"])
    table={}
    ends={}
    for kind in KINDS:
        block=g[start[kind]]
        signed="as i64" in block
        prefix="$a = copy $x as i64 (IntToInt); $b = copy $y as i64 (IntToInt); " if signed else ""
        args="move $a, move $b" if signed else "copy $x, copy $y"
        info=match(block,prefix+"$result = %op("+args+"); goto -> @end;",x=start["x"],y=start["y"],**ends)
        if not ends:
            ends={k:info[k] for k in ("result","end")}
        table[kind]=(signed,OPS[info["op"]])
    conv=match(g[ends["end"]],"$p = copy $result; $w = <u64 as From<bool>>::from(move $p)"+CALL,**ends)
    ret=match(g[conv["next"]],"_0 = KnownBits::constant(move $w)"+CALL,w=conv["w"])
    match(g[ret["next"]],"return;")
    return table,pair["other"],pair["bad"],ret["next"]



def bounds(g,label):
    kinds=match(g[label],"$d = discriminant(_3); switchInt(move $d) -> [3: @pos, 5: @pos, 7: @pos, 9: @pos, otherwise: @neg];")
    flag=match(g[kinds["pos"]],"$s = const true; goto -> @join;")
    match(g[kinds["neg"]],"$s = const false; goto -> @join;",**flag)
    cond=match(g[flag["join"]],"$flag = copy $s; "+BRANCH,s=flag["s"])
    shift=match(g[cond["yes"]],'$v = const %sign as u32 (IntToInt); $c = Lt(move $v, const 64_u32); '
        'assert(move $c, "attempt to shift left by `{}`, which would overflow", const %sign) -> [success: @next, unwind continue];')
    constant=match(g[shift["next"]],"$w = Shl(const 1_u64, const %sign); $a = KnownBits::constant(move $w)"+CALL,sign=shift["sign"])
    left=match(g[constant["next"]],"$x = KnownBits::xor(copy _1, copy $a)"+CALL,a=constant["a"])
    right=match(g[left["next"]],"$y = KnownBits::xor(copy _2, copy $a)"+CALL,a=constant["a"])
    pair=match(g[right["next"]],"$p = (move $x, move $y); goto -> @join;",x=left["x"],y=right["y"])
    match(g[cond["no"]],"$p = (copy _1, copy _2); goto -> @join;",**pair)
    cases=", ".join(f"{pos}: @{kind}" for pos,kind in enumerate(KINDS[2:],2))
    head=match(g[pair["join"]],f"$a = copy ($p.0: {LONG}); $b = copy ($p.1: {LONG}); "
        "$la = copy ($a.1: u64); $za = copy ($a.0: u64); $ua = Not(move $za); "
        "$l = (move $la, move $ua); $lo = copy ($l.0: u64); $hi = copy ($l.1: u64); "
        "$lb = copy ($b.1: u64); $zb = copy ($b.0: u64); $ub = Not(move $zb); "
        "$r = (move $lb, move $ub); $min = copy ($r.0: u64); $max = copy ($r.1: u64); "
        "$d = discriminant(_3); switchInt(move $d) -> ["+cases+", otherwise: @default];",p=pair["p"])
    return shift["sign"].removesuffix("_i32"),head


def arms(g,head,bad,end):
    fallback=match(g[head["default"]],"$v = Option::<bool>::None; goto -> @join;")
    lookup=[head[k] for k in ("lo","hi","min","max")]
    tests={}
    for kind in KINDS[2:]:
        tests[kind]=[]
        label=head[kind]
        while label!=head["default"]:
            if len(tests[kind])==2:
                raise ValueError("unexpected range test")
            row=match(g[label],"$flag = %op(copy $x, copy $y); "+BRANCH)
            result=match(g[row["yes"]],"$v = Option::<bool>::Some(const %value); goto -> @join;",**fallback)
            tests[kind].append((lookup.index(row["x"]),OPS[row["op"]],lookup.index(row["y"]),result["value"]))
            label=row["no"]
    out=match(g[fallback["join"]],"$d = discriminant($v); switchInt(move $d) -> [1: @ok, 0: @no, otherwise: @bad];",
        v=fallback["v"],bad=bad)
    true=match(g[out["ok"]],"$b = copy (($v as Some).0: bool); $w = <u64 as From<bool>>::from(copy $b)"+CALL,v=fallback["v"])
    match(g[true["next"]],"_0 = KnownBits::constant(move $w)"+CALL,w=true["w"],next=end)
    empty=match(g[out["no"]],"$e = <KnownBits as std::default::Default>::default()"+CALL)
    trunc=match(g[empty["next"]],"_0 = KnownBits::truncate(move $e, const %mask)"+CALL,e=empty["e"],next=end)
    return tests,trunc["mask"].removesuffix("_u64")


def from_mir(text):
    g=blocks(text,method(text,"compare"))
    table,other,bad,end=exact(g)
    diff=match(g[other],"$a = copy (_1.0: u64); $b = copy (_2.1: u64); $x = BitAnd(move $a, move $b); "
        "$c = copy (_1.1: u64); $d = copy (_2.0: u64); $y = BitAnd(move $c, move $d); "
        "$z = BitOr(move $x, move $y); $flag = %op(move $z, const 0_u64); "+BRANCH)
    arms_=match(g[diff["yes"]],"$d = discriminant(_3); switchInt(move $d) -> [0: @eq, 1: @ne, otherwise: @no];",no=diff["no"])
    eq,ne=(match(g[arms_[k]],"_0 = KnownBits::constant(const %n)"+CALL,next=end)["n"].removesuffix("_u64")
        for k in ("eq","ne"))
    sign,head=bounds(g,diff["no"])
    return table,OPS[diff["op"]],eq,ne,sign,*arms(g,head,bad,end)



def emit(data):
    table,conflict,eq,ne,sign,ranges,fallback=data
    exacts=[]
    order=[]
    for key in KINDS:
        tag="."+key[0].lower()+key[1:]
        signed,op=table[key]
        view=".toInt" if signed else "" if op in ("==","!=") else ".toNat"
        exacts.append(f"  | {tag} => decide (x{view} {LEAN[op]} y{view})")
        if key in ranges:
            yes,no=ranges[key]
            def cond(row):
                x,op,y,value=row
                return f"if {'lurv'[x]} {LEAN[op]} {'lurv'[y]} then some {value} else "
            order.append(f"  | {tag} => {cond(yes)}{cond(no)}none")
    return f"""
namespace Optimizer.Projected
open Mir Mir.Arithmetic MirDce

def kbTest (x y : Word) : Cmp → Bool
{chr(10).join(exacts)}

def kbConflict (a b : KnownBits) (op : Cmp) : Option Bool :=
  if a.zero &&& b.one ||| a.one &&& b.zero {LEAN[conflict]} 0 then
    match op with
    | .eq => some {("false","true")[int(eq)]}
    | .ne => some {("false","true")[int(ne)]}
    | _ => none
  else none

def kbOrder (op : Cmp) (a : KnownBits) : KnownBits :=
  match op with
  | .ltS | .leS | .gtS | .geS => kbXor a (kbConstant (1 <<< {sign}))
  | _ => a

def kbInterval (l u r v : Nat) : Cmp → Option Bool
{chr(10).join(order)}
  | _ => none

def kbCompare (a b : KnownBits) (op : Cmp) :=
  match kbValue a,kbValue b with
  | some x,some y => kbConstant (flag (kbTest x y op))
  | _,_ =>
    let left := kbOrder op a
    let right := kbOrder op b
    let ranges := kbInterval left.one.toNat (~~~left.zero).toNat right.one.toNat (~~~right.zero).toNat op
    match (kbConflict a b op).or ranges with
    | some v => kbConstant (flag v)
    | none => kbTruncate KnownBits.unknown {fallback}

theorem kb_exact (k : Cmp) (x y : Word) : kbTest x y k = test k x y := by
  cases k <;> rfl

theorem kb_conflict (a b : KnownBits) (k : Cmp) :
    kbConflict a b k = KnownBits.conflict a b k := by rfl

theorem kb_order (k : Cmp) (a : KnownBits) : kbOrder k a = KnownBits.order k a := by
  cases k <;> rfl

theorem kb_interval (l u r v : Nat) (k : Cmp) :
    kbInterval l u r v k = KnownBits.interval k l u r v := by cases k <;> rfl

#print axioms kb_exact
#print axioms kb_conflict
#print axioms kb_order
#print axioms kb_interval
end Optimizer.Projected

namespace Optimizer.Projected
open Mir Mir.Arithmetic MirDce

theorem kb_compare (a b : KnownBits) (k : Cmp) : kbCompare a b k = KnownBits.compare a b k := by
  unfold kbCompare
  simp only [kb_exact,kb_conflict,kb_order,kb_interval]
  rfl

#print axioms kb_compare
end Optimizer.Projected
"""
