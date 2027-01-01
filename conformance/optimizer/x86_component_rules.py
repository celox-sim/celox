"""Guards and reductions of sink_bitwise_and_masks on x86 scalar SSA.

The Lean pass groups nodes by climbing their unique same-block uses.
Check the corresponding Rust tests in both directions of the traversal.
"""
import re

from arithmetic_rules import OPS, LEAN
from dce_rules import EDGE, BRANCH
from operand_rules import enum
from typed_rules import blocks, match, find, closure_type, unique

NAME = "sink_bitwise_and_masks"
TAGS = ("And", "And32", "AndImm", "AndImm32")
JOIN = {"BitAnd":"&","BitOr":"|","BitXor":"^"}
MAX = "const core::num::<impl u64>::MAX"
LOW = "<u64 as From<u32>>::from(const core::num::<impl u32>::MAX)"
VREG = "native::mir::VReg"
TAG = "native::mir::MInst::"


def from_source(function, one, path):
    tags = tuple(k for k,_ in enum((path.parent.parent / "mir.rs").read_text(), "MInst"))
    kinds = "|".join(f"MInst::{k}{{..}}" for k in TAGS)
    one(re.escape(f"{{matches!(inst,{kinds})}}") + "$", function(path,"is_mask_and_instruction"))
    one(re.escape("{whileletSome(&source)=aliases.get(&value){value=source;}value}") + "$",
        function(path,"resolve_mask_alias"))
    code = function(path,NAME,messages=("mask/AND instruction must define a value",))
    phi = one(r"forphiin&block\.phis\{for&\(_,source\)in&phi\.sources\{letindex=source\.0asusize;"
              r"use_counts\[index\]\+=(\d+);consumers\[index\]=None;\}\}",code)
    count = one(r"forsourceininstruction\.uses\(\)\{letindex=source\.0asusize;"
                r"ifuse_counts\[index\]==0\{consumers\[index\]=Some\(site\);\}"
                r"else\{consumers\[index\]=None;\}use_counts\[index\]\+=(\d+);\}",code)
    parent = one(r"lethas_local_parent=use_counts\[root_value_index\]([!=<>]+)1"
                 r"&&consumers\[root_value_index\]\.is_some_and\(\|consumer\|\{consumer\.block==block_index"
                 r"&&is_mask_and_instruction\(&func\.blocks\[consumer\.block\]\.insts\[consumer\.instruction\],\)"
                 r"\}\);ifhas_local_parent\{continue;\}",code)
    skip = one(r"if!is_root&&use_counts\[value_index\]([!=<>]+)1\{continue;\}"
               r"letSome\(site\)=definitions\[value_index\]else\{continue;\};"
               r"ifsite\.block!=block_index\|\|!visited\.insert\(site\.instruction\)\{continue;\}",code)
    one(re.escape("letmutcombined_mask=u64::MAX;letmutimmediate_masks=0usize;"
                  "letmuthas_binary_and=false;"),code)
    ops = []
    for tag,value in zip(TAGS,("", "u64::from(u32::MAX)", "*imm", "u64::from(*imm)")):
        imm = "Imm" in tag
        fields = "src,imm,.." if imm else "lhs,rhs,.."
        flag = "immediate_masks+=1;" if imm else "has_binary_and=true;"
        args = ["src"] if imm else ["rhs","lhs"]
        prefix = f"MInst::{tag}{{{fields}}}=>{{{flag}"
        suffix = "nodes.push(site.instruction);" + "".join(f"stack.push((*{x},false));" for x in args) + "}"
        op = one(re.escape(prefix)+(r"combined_mask([&|^])="+re.escape(value+";") if value else "")+
                 re.escape(suffix),code)
        if value:
            ops.append(op)
    amount = one(r"ifhas_binary_and&&immediate_masks([!=<>]+)2\{nodes.sort_unstable\(\);"
                 r"plans\.push\(MaskAndPlan\{block:block_index,root:root_index,nodes,combined_mask,\}\);",code)
    short, alloc = one(r"letroot_is_mask=matches!\(root_instruction,MInst::AndImm\{\.\.\}\|"
        r"MInst::AndImm32\{\.\.\}\);letword32=plan\.combined_mask([!=<>]+)u64::from\(u32::MAX\);"
        r"letroot_raw_destination=if!root_is_mask&&plan\.combined_mask([!=<>]+)u64::MAX\{"
        r"letSome\(raw\)=try_alloc_helper\(&mutfunc\.vregs,&mutfunc\.spill_descs,SpillDesc::transient\(\),"
        r"\)else\{continue;\};Some\(raw\)\}else\{None\};",code)
    split = one(r"ifinstruction_index==plan\.root&&!root_is_mask&&plan\.combined_mask([!=<>]+)u64::MAX\{",code)
    mov = one(r"ifplan\.combined_mask([!=<>]+)u64::MAX\{vec!\[MInst::Mov\{dst:\*dst,src\}\]\}",code)
    for width in ("32",""):
        start = "ifword32{" if width else "else{"
        one(re.escape(start+f"MInst::And{width}{{dst:raw_dst,lhs,rhs,}}}}"),code)
        for src in ("raw_dst","src"):
            field = "src:raw_dst" if src=="raw_dst" else "src"
            cast = "asu32" if width else ""
            output = f"MInst::AndImm{width}{{dst:*dst,{field},imm:plan.combined_mask{cast},}}"
            one(re.escape(start+(output if src=="raw_dst" else "vec!["+output+"]")+"}"),code)
    return (tuple(tags.index(t) for t in TAGS), int(phi), int(count), parent,skip,tuple(ops),
            amount,short,alloc,split,mov)


def classify(text, g):
    check = blocks(text,"is_mask_and_instruction")
    tests = match(check["bb0"], "$d = discriminant((*_1)); switchInt(move $d) -> "
        "[%a: @yes, %b: @yes, %c: @yes, %d0: @yes, otherwise: @no];")
    tags = tuple(int(tests[k]) for k in ("a","b","c","d0"))
    ok = match(check[tests["yes"]],"_0 = const true; goto -> @end;")
    match(check[tests["no"]],"_0 = const false; goto -> @end;",**ok)
    match(check[ok["end"]],"return;")
    name = NAME+"::{closure#0}"
    find(g,"Option::<MaskAndSite>::is_some_and::<"+closure_type(text,name)+">")
    h = blocks(text,name)
    s = match(h["bb0"],"$b = copy (_2.0: usize); $r = no_retag copy (_1.0: &usize); "
              "$x = copy (*$r); $flag = Eq(move $b, move $x); "+BRANCH)
    match(h[s["no"]],"_0 = const false; goto -> @end;")
    find(h,"_0 = is_mask_and_instruction(")
    return tags


def increments(g):
    # Identify the two increments by the provenance of their indices.
    source = match(find(g,"as Some).0: &(native::mir::BlockId, native::mir::VReg)"),
        "$p = no_retag copy (($v as Some).0: &(native::mir::BlockId, native::mir::VReg)); "
        "$src = copy ((*$p).1: native::mir::VReg); $id = copy ($src.0: u32); "
        "$idx = move $id as usize (IntToInt); $r = &mut $counts; "
        "$x = <Vec<usize> as IndexMut<usize>>::index_mut(move $r, copy $idx)"+EDGE)
    use = match(unique((c for c in g.values() if "as Some).0: native::mir::VReg); " in c and
        "<Vec<usize> as Index<usize>>" in c),"use count"),
        "$src = copy (($v as Some).0: native::mir::VReg); $id = copy ($src.0: u32); "
        "$idx = move $id as usize (IntToInt); $r = &$counts; "
        "$tmp = <Vec<usize> as Index<usize>>::index(move $r, copy $idx)"+EDGE,counts=source["counts"])
    match(g[use["next"]], "$n = copy (*$tmp); $flag = Eq(move $n, const 0_usize); "+BRANCH,tmp=use["tmp"])
    access = match(unique((v for v in g.values() if "as IndexMut<usize>>::index_mut(" in v
        and v.startswith("_") and " = &mut "+source["counts"]+";" in v
        and "copy "+use["idx"]+")" in v),"ordinary increment"),
        "$r = &mut $counts; $x = <Vec<usize> as IndexMut<usize>>::index_mut(move $r, copy $idx)"+EDGE,
        idx=use["idx"],counts=source["counts"])
    results = []
    for item in (source,access):
        added=match(g[item["next"]],"$n = AddWithOverflow(copy (*$x), const %k); "
             'assert(!move ($n.1: bool), "attempt to compute `{} + {}`, which would overflow", copy (*$x), const %k) '
             "-> [success: @write, unwind: @fail];", x=item["x"])
        match(g[added["write"]].partition(";")[0],"(*$x) = move ($n.0: usize)",x=item["x"],n=added["n"])
        results.append(int(added["k"].removesuffix("_usize")))
    return (*results,source["counts"])


def use_tests(g, counts):
    results = []
    for index in ("root","child"):
        prefix = (r"_\d+ = copy \(_\d+\.0: u32\); (_\d+) = move _\d+ as usize \(IntToInt\); "
                  if index=="root" else "^")
        src = unique((v for v in g.values() if re.match(prefix+r"_\d+ = &"+counts+";",v)),index)
        label = match(src.split("; ")[-1],
          "$p = <Vec<usize> as Index<usize>>::index(move $v, copy $idx)"+EDGE)
        op = match(g[label["next"]],"$n = copy (*$p); $flag = %op(move $n, const 1_usize); "+BRANCH,p=label["p"])
        if index=="child":
            match(g[op["yes"]],"$r = &mut $stack; $x = Vec::<(native::mir::VReg, bool)>::pop(move $r)"+EDGE)
        else:
            match(g[op["no"]],"$x = const false; goto -> @next;")
        results.append(OPS[op["op"]])
    return results


def contributions(g, tags):
    variables = match(unique((b for b in g.values() if f" = {MAX}; " in b
        and " = const 0_usize;" in b),"initial mask"),
        "$mask = "+MAX+"; $n = const 0_usize; $has = const false; goto -> @top;")
    table = ", ".join(f"{t}: @b{i}" for i,t in enumerate(tags))
    switch = match(unique((b for b in g.values() if b.endswith("otherwise: "+variables["top"]+"];")
        and all(f"{t}: bb" in b for t in tags)),"mask traversal"),
        "$d = discriminant((*$inst)); switchInt(move $d) -> ["+table+", otherwise: @top];",**variables)
    operations = []
    child = ("$sp = &mut $stack; $operand = copy (*$src); $item = (move $operand, const false); "
             "$ret = Vec::<(native::mir::VReg, bool)>::push(move $sp, move $item)"+EDGE)
    push = "$items = &mut $nodes; $idx = copy ($site.1: usize); $ret = Vec::<usize>::push(move $items, move $idx)"+EDGE
    field = "$a = &(((*$inst) as %tag).1: native::mir::VReg); $b = &(((*$inst) as %tag).2: "
    for i,tag in enumerate(TAGS):
        arm = g[switch[f"b{i}"]]
        common=dict(inst=switch["inst"],tag=tag,**variables)
        reduce = "$mask = %op(copy $mask, move $value); "
        if i < 2:
            prefix = field+VREG+"); $has = const true; "
            if i==0:
                operands=step=match(arm,prefix+push,**common)
            else:
                operands=match(arm,prefix+"$value = "+LOW+EDGE,**common)
                step=match(g[operands["next"]],reduce+push,value=operands["value"],**common)
            link=match(g[step["next"]],child,src=operands["b"])
            next_label=link["next"]
        else:
            ty = "u64" if i==2 else "u32"
            operands=match(arm,field+ty+"); $sum = AddWithOverflow(copy $n, const 1_usize); "
                'assert(!move ($sum.1: bool), "attempt to compute `{} + {}`, which would overflow", '
                "copy $n, const 1_usize) -> [success: @incr, unwind: @fail];",**common)
            prefix = "$n = move ($sum.0: usize); "
            if i==2:
                step=match(g[operands["incr"]],prefix+"$value = copy (*$b); "+reduce+push,**operands,**common)
            else:
                wide=match(g[operands["incr"]],prefix+"$low = copy (*$b); $value = <u64 as From<u32>>::from(move $low)"+EDGE,**operands,**common)
                step=match(g[wide["next"]],reduce+push,value=wide["value"],**common)
            next_label=step["next"]
        match(g[next_label],child,src=operands["a"])
        if i:
            operations.append(JOIN[step["op"]])
    test=match(find(g," = copy "+variables["has"]+"; switchInt("),"$flag = copy $has; "+BRANCH,**variables)
    count=match(g[test["yes"]],"$v = copy $n; $flag = %op(move $v, const 2_usize); "+BRANCH,no=test["no"],**variables)
    return tuple(operations),OPS[count["op"]]


def choose(g, tags):
    form = f"[{tags[2]}: @imm, {tags[3]}: @imm, otherwise: @pair];"
    root = match(unique((b for b in g.values() if re.match(
        r"_\d+ = discriminant\(_\d+\); switchInt\(move _\d+\) -> \["+str(tags[2])+": ",b)),"root mask test"),
        "$d = discriminant($inst); switchInt(move $d) -> "+form)
    a=match(g[root["imm"]],"$mask = const true; goto -> @join;")
    match(g[root["pair"]],"$mask = const false; goto -> @join;",**a)
    b=match(g[a["join"]],"$m = copy ($plan.3: u64); $low = "+LOW+EDGE)
    width=match(g[b["next"]],"$short = %op(move $m, move $low); $flag = copy $mask; "+BRANCH,**a,**b)
    compare="$m = copy ($plan.3: u64); $flag = %op(move $m, "+MAX+"); "+BRANCH
    alloc=match(g[width["no"]],compare,plan=b["plan"],no=width["yes"])
    borrow=match(g[alloc["yes"]],"$a = &mut ((*_1).3: native::mir::VRegAllocator); "
        "$b = &mut ((*_1).2: std::vec::Vec<native::mir::SpillDesc>); $c = native::mir::SpillDesc::transient()"+EDGE)
    created=match(g[borrow["next"]],"$out = mir_opt::try_alloc_helper(copy $a, copy $b, move $c)"+EDGE,
        a=borrow["a"],b=borrow["b"],c=borrow["c"])
    case=match(g[created["next"]],"$d = discriminant($out); switchInt(move $d) -> [1: @ok, 0: @skip, otherwise: @bad];",out=created["out"])
    match(g[case["skip"]],"drop($root)"+EDGE,root=root["inst"])
    word = "switchInt(copy $short) -> [0: @no, otherwise: @yes];"
    raw = match(find(g,TAG+"And32 {"),"$d = copy $v; $live = const true; "
        "$result = "+TAG+"And32 { dst: move $d, lhs: copy $lhs, rhs: copy $rhs }; goto -> @join;")
    groups=[match(c,word,short=width["short"]) for c in g.values() if c.startswith("switchInt(copy "+width["short"]+")")]
    group=unique((choice for choice in groups if TAG+"And32 {" in g[choice["yes"]]),"binary width")
    match(g[group["no"]],"$d = copy $v; $live = const true; "
        "$result = "+TAG+"And { dst: move $d, lhs: copy $lhs, rhs: copy $rhs }; goto -> @join;",
        **{k:v for k,v in raw.items() if k!="d"})
    post=match(g[raw["join"]],"$n = copy ($plan.1: usize); $flag = Eq(copy $index, move $n); "+BRANCH,plan=b["plan"])
    not_mask=match(g[post["yes"]],"$flag = copy $mask; "+BRANCH,mask=a["mask"],yes=post["no"])
    split=match(g[not_mask["no"]],compare,plan=b["plan"],no=post["no"])
    emitted=match(g[split["yes"]],word,short=width["short"])
    for path,suffix in (("yes","32"),("no","")):
        prefix="$d = copy (*$dst); $src = copy $v; "
        cast="$wide = copy ($plan.3: u64); $k = move $wide as u32 (IntToInt); " if suffix else "$k = copy ($plan.3: u64); "
        match(g[emitted[path]],prefix+cast+"$ok = const true; $inst = "+TAG+"AndImm"+suffix+
              " { dst: move $d, src: move $src, imm: move $k }; goto -> @end;",v=raw["v"],plan=b["plan"])
    full=match(unique((v for v in g.values() if MAX in v and v.startswith("_") and
        f"copy ({b['plan']}.3: u64)" in v and v not in (g[width["no"]],g[not_mask["no"]])),"root move"),compare,plan=b["plan"])
    mask=match(g[full["no"]],word,short=width["short"])
    for branch,suffix in ((full["yes"],None),(mask["yes"],"32"),(mask["no"],"")):
        path=match(g[branch],"$box = Box::<[native::mir::MInst; 1]>::new_uninit()"+EDGE)
        tag="Mov" if suffix is None else "AndImm"+suffix
        find_instr=g[path["next"]].split(" };",1)[0]+" }"
        cast="" if suffix is None else ("$wide = copy ($plan.3: u64); $k = move $wide as u32 (IntToInt); "
            if suffix else "$k = copy ($plan.3: u64); ")
        field="" if suffix is None else ", imm: move $k"
        match(find_instr,"$d = copy (*$dst); "+cast+"$out = "+TAG+tag+" { dst: move $d, src: copy $src"+field+" }",plan=b["plan"])
    return [OPS[decision["op"]] for decision in (width,alloc,split,full)]


def from_mir(text):
    g=blocks(text,NAME)
    tags=classify(text,g)
    phi,count,counts=increments(g)
    return (tags,phi,count,*use_tests(g,counts),*contributions(g,tags),*choose(g,tags))



def emit(data):
    _, phi, body, parent, skip, joins, amount, short, alloc, split, move = data
    op, wide, small = (x*3 for x in joins)
    return f"""
namespace Optimizer.Projected
open MirDce

def componentCount (phi : Bool) : Nat := if phi then {phi} else {body}

def componentParent (n : Nat) := decide (n {LEAN[parent]} 1)

def componentSkip (n : Nat) := decide (n {LEAN[skip]} 1)

def componentTree (binary : Bool) (n : Nat) := binary && decide (n {LEAN[amount]} 2)

def componentMeet (a b : Word) (mask narrow : Bool) :=
  if mask then (if narrow then a {small} b else a {wide} b) else a {op} b

abbrev componentShort (m : Word) := m {LEAN[short]} (BitVec.allOnes 32).setWidth 64

def componentAlloc (mask : Bool) (m : Word) :=
  !mask && decide (m {LEAN[alloc]} BitVec.allOnes 64)

def componentSplit (mask : Bool) (m : Word) :=
  !mask && decide (m {LEAN[split]} BitVec.allOnes 64)

abbrev componentMove (m : Word) := m {LEAN[move]} BitVec.allOnes 64

theorem component_count (phi : Bool) : componentCount phi = 1 := by cases phi <;> rfl
theorem component_parent (n : Nat) : componentParent n = decide (n = 1) := by rfl
theorem component_skip (n : Nat) : componentSkip n = decide (n ≠ 1) := by rfl
theorem component_tree (b : Bool) (n : Nat) :
    componentTree b n = (b && decide (2 ≤ n)) := by rfl
theorem component_meet (a b : Word) (mask narrow : Bool) :
    componentMeet a b mask narrow = a &&& b := by cases mask <;> cases narrow <;> rfl
theorem component_short (m : Word) :
    componentShort m = (m ≤ (BitVec.allOnes 32).setWidth 64) := by rfl
theorem component_alloc (b : Bool) (m : Word) :
    componentAlloc b m = (!b && decide (m ≠ BitVec.allOnes 64)) := by rfl
theorem component_split (b : Bool) (m : Word) :
    componentSplit b m = (!b && decide (m ≠ BitVec.allOnes 64)) := by rfl
theorem component_move (m : Word) : componentMove m = (m = BitVec.allOnes 64) := by rfl

#print axioms component_count
#print axioms component_parent
#print axioms component_skip
#print axioms component_tree
#print axioms component_meet
#print axioms component_short
#print axioms component_alloc
#print axioms component_split
#print axioms component_move
end Optimizer.Projected
"""
