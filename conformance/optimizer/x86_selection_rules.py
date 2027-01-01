"""Read scalar compare/select decisions, including the guard's three cases."""

import re

from dce_rules import CALL,EDGE
from typed_rules import blocks,closure_type,match

NAME="comparison_selection"
MAP=NAME+"::{closure#0}"
VALUES=("none","true","false")
TAG=("CmpSelect","CmpImmSelect","GuardedCmpSelect")


def from_source(function,one,path):
    prefix=("fncomparison_selection(inst:&MInst,bits:implFn(VReg)->KnownBits)->Option<VReg>{"
        "let(condition,true_val,false_val)=match*inst{"
        "MInst::CmpSelect{lhs,rhs,kind,true_val,false_val,..}=>(bits(lhs).compare(bits(rhs),kind).truth(),true_val,false_val,),"
        "MInst::CmpImmSelect{lhs,imm,kind,true_val,false_val,..}=>(bits(lhs).compare(KnownBits::constant(immasu64),kind).truth(),true_val,false_val,),"
        "MInst::GuardedCmpSelect{guard,lhs,rhs,kind,true_val,false_val,..}=>{letcondition=match(bits(guard).truth(),"
        "bits(lhs).compare(bits(rhs),kind).truth(),){")
    tail="_=>None,};(condition,true_val,false_val)}_=>returnNone,};condition.map(|condition|ifcondition"
    no,yes,t,f=one("^"+re.escape(prefix)+r"\(Some\(false\),_\)\|\(_,Some\(false\)\)=>Some\((\w+)\),"
        r"\(Some\(true\),Some\(true\)\)=>Some\((\w+)\),"+re.escape(tail)+r"\{(\w+)\}else\{(\w+)\}\)\}$",
        function(path,NAME))
    table={(a,b): no if "false" in (a,b) else yes if a==b=="true" else "none" for a in VALUES for b in VALUES}
    fields=("true_val","false_val")
    return table,fields.index(t),fields.index(f)


def decision(g,cursor,pair,a,b):
    """Execute only option-discriminant and boolean branches."""
    seen=set()
    while cursor not in seen:
        seen.add(cursor)
        block=g[cursor]
        if block.startswith("switchInt"):
            row=match(block,"switchInt(copy ((($pair.%slot: std::option::Option<bool>) as Some).0: bool)) -> [0: @no, otherwise: @yes];",pair=pair)
            value=(a,b)[int(row["slot"])]
            if value=="none":
                raise ValueError("invalid option unwrap")
            cursor=row["yes" if value=="true" else "no"]
        elif "discriminant(" in block:
            row=match(block,"$d = discriminant(($pair.%slot: std::option::Option<bool>)); switchInt(move $d) -> [1: @yes, 0: @no, otherwise: @bad];",pair=pair)
            match(g[row["bad"]],"unreachable;")
            cursor=row["no" if (a,b)[int(row["slot"])]=="none" else "yes"]
        else:
            if "Some(" in block:
                out=match(block,"$d = Option::<bool>::Some(const %value); goto -> @next;")
            else:
                out=match(block,"$d = Option::<bool>::None; goto -> @next;")
            return out["d"],out["next"],out.get("value","none")
    raise ValueError("cycle in guarded select")


def guarded(g,start,guard,cond):
    first=match(g[start],"$pair = (move $guard, move $cond); $d = discriminant(($pair.0: std::option::Option<bool>)); "
        "switchInt(move $d) -> [1: @yes, 0: @no, otherwise: @bad];",guard=guard,cond=cond)
    match(g[first["bad"]],"unreachable;")
    table={}
    output=None
    for a in VALUES:
        for b in VALUES:
            d,join,value=decision(g,first["no" if a=="none" else "yes"],first["pair"],a,b)
            if output is not None and output!=(d,join):
                raise ValueError("different result bindings")
            output=(d,join)
            table[a,b]=value
    return table,d,join


def read(reg,result):
    return f"$fn = &_2; $p = (copy $v{reg},); {result} = <impl Fn(VReg) -> KnownBits as Fn<(VReg,)>>::call(move $fn, move $p)"+EDGE


def from_mir(text):
    cl=closure_type(text,MAP)
    def clean(fn):
        return {k:v.replace(cl,"C").replace("native::mir::","") for k,v in blocks(text,fn).items()}
    g=clean(NAME)
    start=match(g["bb0"],"$d = discriminant((*_1)); switchInt(move $d) -> [76: @CmpSelect, 77: @CmpImmSelect, 78: @GuardedCmpSelect, otherwise: @no];")
    ret=match(g[start["no"]],"_0 = Option::<VReg>::None; drop(_2)"+CALL)
    match(g[ret["next"]],"return;")
    joined={}
    for tag in TAG:
        left=2 if tag=="GuardedCmpSelect" else 1
        types=["VReg"]*left+["i32" if tag=="CmpImmSelect" else "VReg","CmpKind","VReg","VReg"]
        fields="".join(f"$v{i} = copy (((*_1) as {tag}).{i}: {ty}); " for i,ty in enumerate(types,1))
        first=match(g[start[tag]],fields+read(1,"$a"))
        if left==2:
            guard=match(g[first["next"]],"$b = KnownBits::truth(move $a)"+EDGE,a=first["a"])
            a=match(g[guard["next"]],read(2,"$a"),v2=first["v2"])
        else:
            a=first
        if tag=="CmpImmSelect":
            b=match(g[a["next"]],"$v = copy $v2 as u64 (IntToInt); $b = KnownBits::constant(move $v)"+EDGE,v2=first["v2"])
        else:
            slot=f"v{left+1}"
            b=match(g[a["next"]],read(left+1,"$b"),**{slot:first[slot]})
        cmp=match(g[b["next"]],"$v = KnownBits::compare(move $a, move $b, copy $kind)"+EDGE,
            a=a["a"],b=b["b"],kind=first[f"v{left+2}"])
        value=match(g[cmp["next"]],"$x = KnownBits::truth(move $v)"+EDGE,v=cmp["v"])
        prefix=""
        info={"x":value["x"]}
        label=value["next"]
        if left==2:
            table,src,label=guarded(g,label,guard["b"],value["x"])
            prefix="$x = copy $src; "
            info={"src":src}
        line=match(g[label],prefix+"$out = (move $x, copy $yes, copy $no); goto -> @join;",
            yes=first[f"v{left+3}"],no=first[f"v{left+4}"],**info,**joined)
        if not joined:
            joined={k:line[k] for k in ("out","join")}
    choice=match(g[joined["join"]],"$c = copy ($out.0: std::option::Option<bool>); $t = copy ($out.1: VReg); "
        "$f = copy ($out.2: VReg); $x = &$t; $y = &$f; $fn = C { true_val: move $x, false_val: move $y }; "
        "_0 = Option::<bool>::map::<VReg, C>(copy $c, move $fn)"+EDGE,**joined)
    match(g[choice["next"]],"drop(_2)"+CALL,next=ret["next"])
    g=clean(MAP)
    edge=match(g["bb0"],"switchInt(copy _2) -> [0: @no, otherwise: @yes];")
    def slot(arm):
        end=match(g[edge[arm]],"$p = no_retag copy (_1.%slot: &VReg); _0 = copy (*$p); goto -> @done;")
        match(g[end["done"]],"return;")
        return int(end["slot"])
    return table,slot("yes"),slot("no")



def emit(data):
    table,t,f=data
    def option(v):
        return "none" if v=="none" else "some "+v
    rows="\n".join(f"  | {option(a)}, {option(b)} => {option(table[a,b])}" for a in VALUES for b in VALUES)
    return f"""
namespace Optimizer.Projected
open MirDce

def kbGuard : Option Bool → Option Bool → Option Bool
{rows}

def kbArm (b : Bool) (t f : Reg) := if b then {"tf"[t]} else {"tf"[f]}

theorem kb_guard (g c : Option Bool) :
    kbGuard g c = match g,c with
      | some false,_ | _,some false => some false
      | some true,some true => some true
      | _,_ => none := by
  rcases g with _ | (_ | _) <;> rcases c with _ | (_ | _) <;> rfl

theorem kb_arm (b : Bool) (t f : Reg) : kbArm b t f = if b then t else f := by rfl

#print axioms kb_guard
#print axioms kb_arm
end Optimizer.Projected
"""
