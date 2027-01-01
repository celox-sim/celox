"""Read the speculation checks and operand selection of SIR if-conversion."""

import re

from dce_rules import CALL, EDGE
from sccp_rules import REG
from typed_rules import blocks, body, check_inputs, closure_type, find, match, unique

ROOT = "optimizer::passes::control_flow::pass_if_conversion::"
PLAN = "pass_if_conversion::plan"
TARGET = ROOT + "StoreTarget"
PAIR = f"({TARGET}, {REG})"
ADDR = "celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>"
SHORT = "RegionedAbsoluteAddrBase<StateObjectId>"
INST = "celox_sir::SIRInstruction"
OFFSET = "celox_sir::SIROffset"
MAP = f"std::collections::HashMap<{REG}, celox_sir::RegisterType, "
TRIGGER = "celox_design::TriggerIdWithKind"
CMP = {"eq": "==", "ne": "!="}


def from_source(function, one, path):
    eligible = one(
        r"ifletSome\(plan\)=planner\(eu,&predecessors,pred\)&&known\.(is_none_or|is_some_and)"
        r"\(\|clear\|clear\.contains\(&plan\.cond\)\)\{letnext=next_register\.get_or_insert_with"
        r"\(\|\|eu\.register_map\.keys\(\)\.map\(\|r\|r\.0\)\.max\(\)\.unwrap_or\(0\)\);"
        r"apply\(eu,plan,next\);converted\+=1;\}", function(path, "convert"),
    )
    one(re.escape("matchinst{SIRInstruction::Load(_,_,offset,_)=>!offset.is_dynamic(),"
                  "inst=>inst.is_pure(),}}") + "$", function(path, "speculable"))
    static, silent, unseen = one(
        r"matchinst\{SIRInstruction::Store\(addr,offset,width,src,triggers,comb_capture_sites\)"
        r"if(!?)offset\.is_dynamic\(\)&&(!?)triggers\.is_empty\(\)&&(!?)comb_capture_sites\.is_empty\(\)"
        r"=>\{Some\(\(StoreTarget\{addr:\*addr,offset:offset\.clone\(\),width:\*width,\},\*src,\)\)\}"
        r"_=>None,\}\}$", function(path, "plain_store"),
    )
    count, same, width, alias = one(
        r"ifthen_arm\.stores\.len\(\)(!=|==)else_arm\.stores\.len\(\)\|\|then_arm\.stores\.iter\(\)"
        r"\.zip\(&else_arm\.stores\)\.any\(\|\(\(then_target,then_value\),\(else_target,else_value\)\)\|"
        r"\{then_target(!=|==)else_target\|\|eu\.register_map\[then_value\]\.width\(\)(!=|==)"
        r"eu\.register_map\[else_value\]\.width\(\)\},\)\|\|(!?)loads_overlap_stores"
        r"\(eu,\[&then_arm,&else_arm\],&targets\)\{returnNone;\}", function(path, "plan"),
    )
    code = function(path, "apply", messages=(
        "arm block exists", "join block exists", "branching block exists",
    ))
    one(re.escape("forarmin[&then_arm,&else_arm]{") ,code)
    one(re.escape(".filter(|inst|!matches!(inst,SIRInstruction::Store(..)))"),code)
    one(re.escape("ifthen_value==else_value{ifmerge{instructions.push(SIRInstruction::Unary("
                  "param,UnaryOp::Ident,then_value));}join_args.push(then_value);}else{"
                  "letselected=ifmerge{param}else{letselected=next_register_id(&eu.register_map,"
                  "next_register);eu.register_map.insert(selected,eu.register_map[&param].clone());"
                  "selected};"),code)
    one(re.escape("letvalue=ifthen_value==else_value{then_value}else{"
                  "letvalue=next_register_id(&eu.register_map,next_register);"),code)
    one(re.escape("instructions.push(SIRInstruction::Store(target.addr,target.offset,target.width,"
                  "value,Vec::new(),Vec::new(),));"),code)
    def mux(dst):
        return one(r"instructions\.push\(SIRInstruction::Mux\(" + dst +
                   r",cond,(then_value|else_value),(then_value|else_value)\)\);",code)
    return (eligible == "is_none_or", static, silent, unseen, count, same, width, alias,
            mux("selected"), mux("value"))


def gate(text):
    name = "convert::{closure#2}"
    code = blocks(text, name)
    refs = match(code["bb0"], f"$p = no_retag copy (_1.0: &{REG}); _0 = std::collections::HashSet::<"
                 f"{REG}, BuildHasherDefault<FxHasher>>::contains::<{REG}>(copy _2, copy $p)" + CALL)
    match(code[refs["next"]],"return;")
    fun = blocks(text, "convert")
    check_inputs(text,"convert",eu="_1",known="_2")
    cond = match(find(fun, "plan__cond:"), "$drop = const true; $p = move (($o as Some).0: "
                 f"{ROOT}Plan); $c = &($p.1: {REG}); $f = %ty {{ plan__cond: move $c }}; "
                 f"$ok = Option::<&std::collections::HashSet<{REG}, BuildHasherDefault<FxHasher>>>"
                 "::%op::<%ty>(copy _2, move $f)" + EDGE, ty=closure_type(text,name))
    br = match(fun[cond["next"]],"switchInt(move $ok) -> [0: @skip, otherwise: @hit];",ok=cond["ok"])
    match(fun[br["skip"]],"drop($p)" + EDGE,p=cond["p"])
    take = match(fun[br["hit"]],"$slot = &mut $last; $regs = &((*_1).2: " + MAP +
                 "std::hash::BuildHasherDefault<fxhash::FxHasher>>); $f = %ty { eu__register_map: move $regs }; "
                 "$n = Option::<usize>::get_or_insert_with::<%ty>(move $slot, move $f)" + EDGE,
                 ty=closure_type(text,"convert::{closure#3}"))
    match(fun[take["next"]],"$drop = const false; $a = move $p; $r = apply(copy _1, move $a, copy $n)" + EDGE,
          drop=cond["drop"],p=cond["p"],n=take["n"])
    return {"is_none_or":True,"is_some_and":False}[cond["op"]]


def speculate(text):
    load = blocks(text,"speculable")
    start = match(load["bb0"], "$d = discriminant((*_1)); switchInt(move $d) -> [3: @load, otherwise: @other];")
    test = match(load[start["load"]],f"$o = &(((*_1) as Load).2: {OFFSET}); "
                 f"$d = {OFFSET}::is_dynamic(copy $o)" + CALL)
    end = match(load[test["next"]],"_0 = Not(move $d); goto -> @done;",d=test["d"])
    match(load[start["other"]],f"_0 = effects::<impl {INST}<{SHORT}>>::is_pure(copy _1)" + CALL,next=end["done"])
    match(load[end["done"]],"return;")

    g = blocks(text,"plain_store")
    dispatch = match(g["bb0"],"$d = discriminant((*_1)); switchInt(move $d) -> [4: @store, otherwise: @fail];")
    none = match(g[dispatch["fail"]],f"_0 = Option::<(StoreTarget, {REG})>::None; goto -> @end;")
    fields = [ADDR,OFFSET,"usize",REG,f"std::vec::Vec<{TRIGGER}>","std::vec::Vec<u32>"]
    record = "".join(f"$v{i} = &(((*_1) as Store).{i}: {ty}); $p{i} = &$v{i}; " for i,ty in enumerate(fields))
    tests = [f"{OFFSET}::is_dynamic",f"Vec::<{TRIGGER}>::is_empty","Vec::<u32>::is_empty"]
    result = []
    pos = dispatch["store"]
    bindings = {}
    for i,method in zip((1,4,5),tests):
        step = match(g[pos], record + f"$ref = no_retag copy (*$p{i}); $ok = {method}(copy $ref)" + CALL,**bindings)
        if record:
            fields = step
            bindings = {k:v for k,v in step.items() if k.startswith("p")}
            record = ""
        br = match(g[step["next"]],"switchInt(move $ok) -> [0: @no, otherwise: @yes];",ok=step["ok"])
        reject = unique((k for k,v in br.items() if v == dispatch["fail"]), "reject store")
        result.append("!" if reject=="yes" else "")
        pos = br["yes" if reject=="no" else "no"]
    clone = match(g[pos],f"$a = copy (*$v0); $o = <{OFFSET} as Clone>::clone(copy $v1)" + CALL,
                  v0=fields["v0"],v1=fields["v1"])
    match(g[clone["next"]],"$n = copy (*$v2); $t = StoreTarget { addr: move $a, offset: move $o, width: move $n }; "
          f"$s = copy (*$v3); $p = (move $t, move $s); _0 = Option::<(StoreTarget, {REG})>::Some(move $p); goto -> @end;",
          v2=fields["v2"],v3=fields["v3"],a=clone["a"],o=clone["o"],**none)
    match(g[none["end"]],"return;")
    return result


def store_pair(text):
    g = blocks(text,PLAN+"::{closure#1}")
    fields = "".join(
        f"$p{i} = no_retag copy (_2.{i//2}: &{PAIR}); $f{i} = &((*$p{i}).{i%2}: {ty}); "
        for i,ty in enumerate((TARGET, REG, TARGET, REG)))
    init = match(g["bb0"],fields+"$a = &$f0; $b = &$f2; $x = <&StoreTarget as PartialEq>::%rel(move $a, move $b)" + CALL)
    br = match(g[init["next"]],"switchInt(move $x) -> [0: @size, otherwise: @bad];",x=init["x"])
    done = match(g[br["bad"]],"_0 = const true; goto -> @end;")
    widths = []
    pos = br["size"]
    for src in (init["f1"],init["f3"]):
        item = match(g[pos],f"$e = no_retag copy ((*_1).0: &celox_sir::ExecutionUnit<{ADDR}>); "
                     f"$m = &((*$e).2: {MAP}std::hash::BuildHasherDefault<fxhash::FxHasher>>); "
                     f"$t = <{MAP}BuildHasherDefault<FxHasher>> as Index<&{REG}>>::index(move $m, copy $r)" + CALL,r=src)
        width = match(g[item["next"]],"$w = celox_sir::RegisterType::width(copy $t)" + CALL,t=item["t"])
        widths.append(width["w"])
        pos = width["next"]
    cmp = match(g[pos],"_0 = %cmp(move $left, move $right); goto -> @end;",left=widths[0],right=widths[1],**done)
    match(g[done["end"]],"return;")
    return CMP[init["rel"]], CMP[cmp["cmp"].lower()]


def guard_stores(text):
    g = blocks(text,PLAN)
    ty = f"(StoreTarget, {REG})"
    iterator = f"std::slice::Iter<'_, {ty}>"
    length = f"$v = &($arm.3: std::vec::Vec<{PAIR}>); $n = Vec::<{ty}>::len(move $v)" + EDGE
    names = {}
    for arm in ("then_arm","else_arm","targets"):
        names[arm] = unique(re.findall(rf"debug {arm} => (_\d+);", body(text,PLAN)),arm)
    row = unique((b for b in g.values() if f"&({names['then_arm']}.3:" in b and
                  f"Vec::<{ty}>::len" in b), "then-arm store count")
    left = match(row,length,arm=names["then_arm"])
    right = match(g[left["next"]],length,arm=names["else_arm"])
    compare = match(g[right["next"]],"$b = %op(move $l, move $r); switchInt(move $b) -> [0: @iter, otherwise: @fail];",
                    l=left["n"],r=right["n"])
    first = match(g[compare["iter"]],f"$a = &($left.3: std::vec::Vec<{PAIR}>); "
                  f"$s = <Vec<{ty}> as Deref>::deref(move $a)" + EDGE,left=names["then_arm"])
    start = match(g[first["next"]],f"$i = core::slice::<impl [{ty}]>::iter(copy $s)" + EDGE,s=first["s"])
    both = match(g[start["next"]],f"$b = &($right.3: std::vec::Vec<{PAIR}>); $z = <{iterator} as Iterator>"
                 f"::zip::<&Vec<{ty}>>(move $i, move $b)" + EDGE,right=names["else_arm"],i=start["i"])
    test = match(g[both["next"]],"$r = &mut $z; $f = %ty { eu: copy _1 }; "
                 f"$x = <Zip<{iterator}, {iterator}> as Iterator>::any::<%ty>(move $r, move $f)" + EDGE,
                 z=both["z"], ty=closure_type(text,PLAN+"::{closure#1}"))
    branch = match(g[test["next"]],"switchInt(move $x) -> [0: @test, otherwise: @fail];", x=test["x"],fail=compare["fail"])
    arms = match(g[branch["test"]],"$y = &$then_arm; $n = &$else_arm; $a = [copy $y, copy $n]; $v = &$targets; "
                 "$s = <Vec<StoreTarget> as Deref>::deref(copy $v)" + EDGE,**names)
    alias = match(g[arms["next"]],"$d = loads_overlap_stores(copy _1, move $a, copy $s)" + EDGE,
                  a=arms["a"],s=arms["s"])
    mask = match(g[alias["next"]],"switchInt(move $d) -> [0: @no, otherwise: @yes];", d=alias["d"])
    reject = unique((k for k,v in mask.items() if v == compare["fail"]), "reject on overlap")
    match(g[compare["fail"]],"_0 = Option::<pass_if_conversion::Plan>::None; goto -> @end;")
    return (CMP[compare["op"].lower()], *store_pair(text), "!" if reject=="no" else "")


def muxes(text):
    g = blocks(text, "apply")
    marker = f"{INST}::<{SHORT}>::Mux("
    ins = f"$op = {marker}"
    push = f"$u = Vec::<{INST}<{SHORT}>>::push(move $v, move $op)" + EDGE
    def fields(store):
        ty = f"({PAIR}, {PAIR})" if store else f"({REG}, ({REG}, {REG}))"
        some = f"(($o as Some).0: {ty})"
        suffix = f"$a = &$y; $b = &$n; $cmp = <{REG} as PartialEq>::eq(move $a, move $b)" + EDGE
        if store:
            vars = (f"$t = move (({some}.0: {PAIR}).0: {TARGET}); $y = copy (({some}.0: {PAIR}).1: {REG}); "
                    f"$n = copy (({some}.1: {PAIR}).1: {REG}); ")
        else:
            vars = (f"$t = copy ({some}.0: {REG}); $y = copy (({some}.1: ({REG}, {REG})).0: {REG}); "
                    f"$n = copy (({some}.1: ({REG}, {REG})).1: {REG}); ")
        return match(find(g, f"as Some).0: {ty})"),vars+suffix)
    def read(store):
        ids = fields(store)
        first = "$v = &mut $vec; "
        if store:
            first += ins + "copy $d"
        else:
            first += "$d = copy $sel; " + ins + "move $d"
        args = match(find(g, marker + ("copy" if store else "move")),
                     first + ", copy $c, copy $x, copy $z); " + push)
        check_inputs(text,"apply",cond=args["c"],instructions=args["vec"],then_value=ids["y"],else_value=ids["n"])
        if store:
            check_inputs(text,"apply",value=args["d"],target=ids["t"])
            forward = match(g[args["next"]],"$r = copy $d; goto -> @store;",d=args["d"])
            address = match(g[forward["store"]],f"$v = &mut $vec; $p = copy ($t.0: {ADDR}); "
                            f"$o = move ($t.1: {OFFSET}); $b = copy ($t.2: usize); $s = copy $r; "
                            f"$tr = Vec::<{TRIGGER}>::new()" + EDGE,r=forward["r"],vec=args["vec"],t=ids["t"])
            capture = match(g[address.pop("next")],"$cap = Vec::<u32>::new()" + EDGE)
            address.pop("cleanup")
            match(g[capture["next"]],f"$op = {INST}::<{SHORT}>::Store(move $p, move $o, move $b, "
                  "move $s, move $tr, move $cap); " + push,cap=capture["cap"],**address)
        else:
            check_inputs(text,"apply",selected=args["sel"],param=ids["t"])
            move = match(g[args["next"]],f"$p = &mut $list; $d = copy $sel; $r = Vec::<{REG}>::push(move $p, move $d)" + EDGE,sel=args["sel"])
            check_inputs(text,"apply",join_args=move["list"])
        names = {ids["y"]:"then_value",ids["n"]:"else_value"}
        return names[args["x"]],names[args["z"]]
    return read(False),read(True)


def from_mir(text):
    return (gate(text), *speculate(text), *guard_stores(text), *muxes(text))


def emit(rules):
    none, dynamic, triggered, observed, length, destination, width, overlap, param, store = rules
    def operands(values):
        return "(" + ", ".join({"then_value":"y","else_value":"n"}[x] for x in values) + ")"
    return f"""
namespace Optimizer.Projected

def ifEligible (clear : Option Bool) := clear.getD {str(none).lower()}
def ifPlain (dynamic quiet unseen : Bool) := {dynamic}dynamic && {triggered}quiet && {observed}unseen
def ifConflict (a b : Nat × Nat × Nat) (x y : Nat) := a {destination} b || x {width} y
def ifReject (l r : Nat) (conflict overlap : Bool) := l {length} r || conflict || {overlap}overlap
def ifOperands {{α : Type}} (store : Bool) (y n : α) :=
  if store then {operands(store)} else {operands(param)}

theorem if_eligible (known : Option Bool) : ifEligible known = known.getD true := by rfl
theorem if_plain (dyn quiet unseen : Bool) :
    ifPlain dyn quiet unseen = (!dyn && quiet && unseen) := by rfl
theorem if_conflict (a b : Nat × Nat × Nat) (x y : Nat) :
    ifConflict a b x y = (a != b || x != y) := by rfl
theorem if_reject (l r : Nat) (diff alias : Bool) :
    ifReject l r diff alias = (l != r || diff || alias) := by rfl
theorem if_arguments {{α : Type}} (y n : α) : ifOperands false y n = (y,n) := by rfl
theorem if_values {{α : Type}} (y n : α) : ifOperands true y n = (y,n) := by rfl

#print axioms if_eligible
#print axioms if_plain
#print axioms if_conflict
#print axioms if_reject
#print axioms if_arguments
#print axioms if_values
end Optimizer.Projected
"""
