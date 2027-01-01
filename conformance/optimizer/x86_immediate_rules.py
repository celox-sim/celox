"""Read the first applicable immediate replacement in x86 scalar MIR."""

import re

from arithmetic_rules import LEAN, OPS
from dce_rules import CALL, EDGE, BRANCH
from typed_rules import blocks, closure_type, dispatch, match
from x86_constant_rules import GET, REG, seed_table, step, traversal

NAME = "immediates::fold_imm_use"
ALU = ("Add", "Sub", "And", "And32", "Or", "Xor", "Xor32", "Shr", "Shl", "Sar")
SHIFT = ("Shr","Shl","Sar")
BOTH = ("Add","And","And32","Or","Xor","Xor32")
MEMORY = ("LoadIndexed","StoreIndexed","LoadPtrIndexed","StorePtrIndexed","ReleaseStorePtrIndexed")
TAGS = (*ALU,*MEMORY,"Mul","Mul32","Cmp")
FIRST = {"Mul":0,"Cmp":1,"Add":2,"Sub":4,"Or":5,"Xor":7,"LoadIndexed":9,"StoreIndexed":13,
         "LoadPtrIndexed":16, "StorePtrIndexed":18, "ReleaseStorePtrIndexed":20}
WINDOW = "std::option::Option<native::function_unit::FrameWindow>"
INST = "native::mir::MInst"
FIELD = {"base":"native::mir::BaseReg", "offset":"i32", "scale":"u8",
         "size":"native::mir::OpSize", "kind":"native::mir::CmpKind"}


def fields(tag):
    if tag in MEMORY:
        location = ["ptr" if "Ptr" in tag else "base","offset","index"]
        if tag.startswith("Load"):
            return ["dst",*location,*(["scale"] if tag == "LoadIndexed" else []),"size"]
        return [*location,"src","size"]
    return ["dst","lhs","rhs"] + (["kind"] if tag == "Cmp" else [])


def from_source(function, one, path):
    limit = one(r"^pub\(super\)fnand_imm_ok\(value:u64\)->bool\{sign_extended_i32\(value\)"
                r"\.is_some\(\)\|\|value([<>]=?)u32::MAXasu64\}$",function(path,"and_imm_ok"))
    driver = (
        "pub(super)fnlower_to_imm_forms(func:&mutMFunction){letmutconsts:HashMap<VReg,u64>=HashMap::default();"
        "forblockin&func.blocks{forinstin&block.insts{ifletMInst::LoadImm{dst,value}=inst{consts.insert(*dst,*value);}}}"
        "forblockin&mutfunc.blocks{forinstin&mutblock.insts{foruse_vregininst.uses(){"
        "letSome(&value)=consts.get(&use_vreg)else{continue;};"
        "letSome(folded)=fold_imm_use(inst,use_vreg,value,func.frame_window)else{continue;};*inst=folded;break;}}}}")
    one("^"+re.escape(driver)+"$",function(path,"lower_to_imm_forms"))
    body = function(path,"fold_imm_use")
    start = one(r"^pub\(super\)fnfold_imm_use\(inst:&MInst,imm_vreg:VReg,value:u64,window:Option<FrameWindow>,\)->Option<MInst>"
                r"\{matchinst\{(.+)_=>None,\}\}$",body)
    rules = re.split(r"(?=MInst::\w+\{[^{}]*\}if\*)", start)[1:]
    if not rules or "".join(rules) != start:
        raise ValueError("unexpected immediate dispatch")
    seen = {}
    shifts, additions = {}, {}
    for rule in rules:
        tag = one(r"^MInst::(\w+)\{",rule)
        if tag not in TAGS:
            raise ValueError(f"unexpected immediate opcode {tag}")
        left = seen.get(tag,0)
        seen[tag] = left+1
        name = "lhs" if left else "rhs"
        other = "rhs" if left else "lhs"
        fs = ",".join(fields(tag)) + (",.." if tag in MEMORY[:2] else "")
        fs += "," if tag in MEMORY[2:] or tag == "Cmp" else ""
        pattern = f"MInst::{tag}{{{fs}}}if*"
        if tag in MEMORY:
            shape = ",".join(f"{x}:*{x}" if x!="offset" else x for x in fields(tag) if x not in ("index","scale"))
            extra = ".and_then(|index|index.checked_mul(i32::from(*scale)))" if tag == "LoadIndexed" else ""
            a = pattern + "index==imm_vreg=>sign_extended_i32(value)" + extra + ".and_then(|index|offset.checked_"
            guard = ".filter(|&adjusted|same_address_base(window,*base,*offset,adjusted))" if tag in MEMORY[:2] else ""
            b = "(index))" + guard + ".map(|offset|MInst::"+tag.removesuffix("Indexed")+"{"+shape+",}),"
            additions[tag] = one("^"+re.escape(a)+"(add|sub)"+re.escape(b)+"$",rule)
        elif tag in SHIFT:
            a = pattern + "rhs==imm_vreg&&value"
            b = "64=>Some(MInst::"+tag+"Imm{dst:*dst,src:*lhs,imm:valueasu8,}),"
            shifts[tag] = one("^"+re.escape(a)+"([<>]=?)"+re.escape(b)+"$",rule)
        else:
            guard = name + "==imm_vreg"
            if tag.startswith("Mul"):
                guard += "||*lhs==imm_vreg"
            rhs = source_scalar(tag,other)
            one("^"+re.escape(pattern+guard+"=>"+rhs)+"$",rule)
    if seen != {k: 1+int(k in BOTH) for k in TAGS}:
        raise ValueError("incomplete immediate dispatch")
    return limit,shifts,additions


def source_scalar(tag,other):
    if tag in ("Mul","Mul32"):
        src = "dst:*dst,src:if*rhs==imm_vreg{*lhs}else{*rhs},imm"
        if tag == "Mul":
            return "{sign_extended_i32(value).map(|imm|MInst::MulImm{"+src+",})}"
        return "{Some(MInst::MulImm32{"+src+":valueasi32,})}"
    if tag == "Cmp":
        return "sign_extended_i32(value).map(|imm|MInst::CmpImm{dst:*dst,lhs:*lhs,imm,kind:*kind,}),"
    args = "{dst:*dst,src:*"+other+",imm"
    if tag == "And":
        return "{and_imm_ok(value).then_some(MInst::AndImm"+args+":value,})}"
    if tag in ("And32", "Xor32"):
        return "Some(MInst::"+tag[:-2]+"Imm32"+args+":valueasu32,}),"
    imm = ":immasu64" if tag in ("Or", "Xor") else ""
    return "{sign_extended_i32(value).map(|imm|MInst::"+tag+"Imm"+args+imm+",})}"


def driver(text):
    g = blocks(text,"immediates::lower_to_imm_forms")
    seed, start = seed_table(g,"$moved = const false; ")
    inner, done, site, item = traversal(g,start,"",True)
    state = {"known":seed["known"],"moved":seed["moved"]}
    ret = match(g[done],"_0 = const (); drop($known)" + CALL, **state)
    match(g[ret["next"]],"return;")
    label = step(g,site,item + f" $p = &(*$inst); $uses = {INST}::uses(move $p)",state)
    label = step(g,label,"$it = <Uses as IntoIterator>::into_iter(move $uses)",state)
    loop = step(g,label,"$cursor = move $it;",state," goto -> @next;")
    state.pop("cleanup")
    label = step(g,loop,"$ptr = &mut $cursor; $arg = <std::iter::Take<std::array::IntoIter<"
                 + REG + ", 5>> as Iterator>::next(copy $ptr)",state)
    label = step(g,label,"$d = discriminant($arg); switchInt(move $d)",state,
                 " -> [0: @stop, 1: @next, otherwise: @bad];")
    label = step(g,label,f"$x = copy (($arg as Some).0: {REG}); $m = &$known; $k = &$x; "
                 f"$found = {GET}(move $m, copy $k)",state)
    state["loop"] = loop
    branch = " -> [1: @next, 0: @loop, otherwise: @bad];"
    label = step(g,label,"$a = discriminant($found); switchInt(move $a)",state,branch)
    label = step(g,label,"$ref = no_retag copy (($found as Some).0: &u64); $v = copy (*$ref); "
                 f"$i = &(*$inst); $w = copy ((*_1).8: {WINDOW}); "
                 f"$result = {NAME}(move $i, copy $x, copy $v, move $w)",state)
    label = step(g,label,"$b = discriminant($result); switchInt(move $b)",state,branch)
    state.pop("cleanup")
    label = step(g,label,f"$moved = const true; $ops = move (($result as Some).0: {INST}); "
                 "$moved = const false; $nextInst = move $ops; drop((*$inst))",state)
    match(g[label],"(*$inst) = move $nextInst; $moved = const false; goto -> @stop;",**state)
    match(g[state["stop"]],"drop($cursor)" + EDGE,cursor=state["cursor"],next=inner)


def encoding(text):
    g = blocks(text,"immediates::and_imm_ok")
    d = {}
    call = step(g,"bb0","$n = immediates::sign_extended_i32(copy _1)",d,CALL)
    branch = step(g,call,"$p = &$n; $flag = Option::<i32>::is_some(move $p)",d,CALL)
    targets = match(g[branch],BRANCH,**d)
    end = match(g[targets["yes"]],"_0 = const true; goto -> @end;")
    test = match(g[targets["no"]],"$v = const core::num::<impl u32>::MAX as u64 (IntToInt); "
                 "_0 = %op(copy _1, move $v); goto -> @end;",**end)
    match(g[end["end"]],"return;")
    return OPS[test["op"]]


def operands(g,label,tag,field):
    pattern = ""
    for i,k in enumerate(fields(tag)):
        pattern += f"${k} = &(((*_1) as {tag}).{i}: {FIELD.get(k,REG)}); ${k}ref = &${k}; "
    data = {}
    branch = step(g,label,pattern + "$p = no_retag copy (*$"+field+"ref); $k = &_2; "
                  f"$flag = <{REG} as PartialEq>::eq(copy $p, move $k)",data,CALL)
    return data,match(g[branch],BRANCH,**data)


def capture(key,i,ty=REG):
    return (f"$ptr_{key} = no_retag copy (_1.{i}: &{ty}); "
            + "$" + key + f" = copy (*$ptr_{key}); ")


def closure(text,g,label,n,args,data,source,op=None,extra=""):
    name = f"{NAME}::{{closure#{n}}}"
    captures = ", ".join(k + ": copy $" + k if k!="imm_vreg" else "imm_vreg: move $v" for k in args)
    call = extra + "$fn = C { " + captures + " }; "
    if op is None:
        call += f"_0 = Option::<i32>::map::<{INST}, C>(move ${source}, move $fn)"
    else:
        call += f"${op} = Option::<i32>::and_then::<i32, C>(move ${source}, move $fn)"
    row = match(g[label].replace(closure_type(text,name),"C"),call + CALL,**data)
    if op is not None:
        data[op] = row[op]
    return row["next"], blocks(text,name)


def memory(text,g,tag,label,end,data):
    n = FIRST[tag]
    label = step(g,label,"$indexVal = immediates::sign_extended_i32(copy _3)",data,CALL)
    src = "indexVal"
    if tag == "LoadIndexed":
        label,fn = closure(text,g,label,n,["scale"],data,src,"scaled")
        d = {}
        ret = step(fn,"bb0",capture("size",0,"u8")+"$mult = <i32 as From<u8>>::from(move $size)",d,CALL)
        ret = step(fn,ret,"_0 = core::num::<impl i32>::checked_mul(copy _2, move $mult)",d,CALL)
        match(fn[ret],"return;")
        n+=1
        src = "scaled"
    label,fn = closure(text,g,label,n,["offset"],data,src,"address")
    diff = match(fn["bb0"],capture("base",0,"i32") +
                 "_0 = core::num::<impl i32>::checked_%op(move $base, copy _2)" + CALL)
    match(fn[diff["next"]],"return;")
    args = [k for k in fields(tag) if k not in ("index","scale","offset")]
    src = "address"
    if tag in MEMORY[:2]:
        n += 1
        name = f"{NAME}::{{closure#{n}}}"
        filt = match(g[label].replace(closure_type(text,name),"C"),
                     "$w = &_4; $fn = C { window: move $w, base: copy $base, offset: copy $offset }; "
                     "$filtered = Option::<i32>::filter::<C>(move $address, move $fn)" + CALL, **data)
        fn = blocks(text,name)
        check = match(fn["bb0"], "$new = copy (*_2); " + capture("w",0,WINDOW) +
                      capture("b",1,FIELD["base"]) + capture("off",2,"i32") +
                      "_0 = mir_opt::same_address_base(move $w, move $b, move $off, copy $new)" + CALL)
        match(fn[check["next"]],"return;")
        label,src = filt["next"],"filtered"
        data[src] = filt[src]
    ret,fn = closure(text,g,label,n+1,args,data,src)
    if ret != end:
        raise ValueError("missing indexed return")
    pattern = "".join(capture(k,i,FIELD.get(k,REG)) for i,k in enumerate(args))
    result = ", ".join(f"{k}: move ${k}" if k!="offset" else "offset: copy _2"
                       for k in fields(tag) if k not in ("index","scale"))
    match(fn["bb0"],pattern+f"_0 = {INST}::"+tag.removesuffix("Indexed")+" { "+result+" }; return;")
    return diff["op"]


def multiplication(text,g,tag,arms,end,miss,data):
    test = step(g,arms["no"],"$a = no_retag copy (*$lhsref); $b = &_2; "
                f"$matches = <{REG} as PartialEq>::eq(copy $a, move $b)",data,CALL)
    match(g[test],BRANCH,flag=data["matches"],yes=arms["yes"],no=miss)
    d = {}
    if tag == "Mul":
        label = step(g,arms["yes"],"$val = immediates::sign_extended_i32(copy _3)",data,CALL)
        ret,fn = closure(text,g,label,0,["dst","rhs","imm_vreg","lhs"],data,"val",extra="$v = &_2; ")
        if ret != end:
            raise ValueError("missing multiply return")
        branch = step(fn,"bb0",capture("d",0) + f"$r = no_retag copy (_1.1: &{REG}); "
                      f"$v = no_retag copy (_1.2: &{REG}); $flag = <{REG} as PartialEq>::eq(copy $r, copy $v)",d,CALL)
        yes,no = capture("src",3),capture("src",1)
        output = f"_0 = {INST}::MulImm "+"{ dst: move $d, src: move $src, imm: copy _2 }; return;"
    else:
        fn = g
        d = {"rhs":data["rhs"],"lhs":data["lhs"],"dst":data["dst"],"end":end}
        branch = step(g,arms["yes"],"$d = copy (*$dst); $ref = &_2; "
                      f"$flag = <{REG} as PartialEq>::eq(copy $rhs, move $ref)",d,CALL)
        yes,no = "$src = copy (*$lhs); ","$src = copy (*$rhs); "
        output = ("$imm = copy _3 as i32 (IntToInt); " + f"$out = {INST}::MulImm32 " +
                  "{ dst: move $d, src: move $src, imm: move $imm }; " +
                  f"_0 = Option::<{INST}>::Some(move $out); goto -> @end;")
    choose = match(fn[branch],BRANCH,**d)
    source = match(fn[choose["yes"]],yes+"goto -> @join;",**d)
    d.update(src=source["src"],join=source["join"])
    match(fn[choose["no"]],no+"goto -> @join;",**d)
    match(fn[d["join"]],output,**d)


def scalar(text,g,tag,label,end,miss,data,left):
    other = "rhs" if left else "lhs"
    get = f"$d = copy (*$dst); $v = copy (*${other}); "
    if tag == "And":
        arm = step(g,label,"$ok = immediates::and_imm_ok(copy _3)",data,CALL)
        match(g[arm],get+f"$out = {INST}::AndImm "+"{ dst: move $d, src: move $v, imm: copy _3 }; "
              f"_0 = core::bool::<impl bool>::then_some::<{INST}>(move $ok, move $out)" + CALL,next=end,**data)
    elif tag in SHIFT or tag in ("And32", "Xor32"):
        if tag in SHIFT:
            label = step(g,label,"$cond = %op(copy _3, const 64_u64); switchInt(move $cond)",data,
                         f" -> [0: {miss}, otherwise: @next];")
        ty = "u8" if tag in SHIFT else "u32"
        dest = tag+"Imm" if tag in SHIFT else tag[:-2]+"Imm32"
        match(g[label],get + f"$imm = copy _3 as {ty} (IntToInt); $out = {INST}::{dest} " +
              "{ dst: move $d, src: move $v, imm: move $imm }; " +
              f"_0 = Option::<{INST}>::Some(move $out); goto -> @end;",end=end,**data)
        if tag in SHIFT:
            return OPS[data["op"]]
    else:
        call = step(g,label,"$val = immediates::sign_extended_i32(copy _3)",data,CALL)
        args = ["dst",other]+(["kind"] if tag=="Cmp" else [])
        ret,fn = closure(text,g,call,FIRST[tag]+int(left),args,data,"val")
        if end != ret:
            raise ValueError("missing scalar return")
        code = capture("d",0) + capture("v",1)
        imm = "copy _2"
        if tag in ("Or", "Xor"):
            code += "$k = copy _2 as u64 (IntToInt); "
            imm = "move $k"
        if tag == "Cmp":
            code += capture("kind",2,FIELD["kind"])
            rest = "lhs: move $v, imm: copy _2, kind: move $kind"
        else:
            rest = f"src: move $v, imm: {imm}"
        match(fn["bb0"],code + f"_0 = {INST}::{tag}Imm " + "{ dst: move $d, "+rest+" }; return;")


def from_mir(text):
    driver(text)
    g = blocks(text,NAME)
    _,labels = dispatch(g["bb0"],"$disc = discriminant((*_1));")
    miss = labels[-1]
    end = match(g[miss],f"_0 = Option::<{INST}>::None; goto -> @end;")["end"]
    match(g[end],"return;")
    seen = set()
    shifts,additions = {},{}
    for label in labels[:-1]:
        tag = re.search(r" as (\w+)\)\.0:",g[label])[1]
        if tag in seen or tag not in TAGS:
            raise ValueError("unsupported immediate dispatch")
        seen.add(tag)
        data,arms = operands(g,label,tag,"index" if tag in MEMORY else "rhs")
        if tag in ("Mul","Mul32"):
            multiplication(text,g,tag,arms,end,miss,data)
            continue
        if tag in MEMORY:
            additions[tag] = memory(text,g,tag,arms["yes"],end,data)
        else:
            pred = scalar(text,g,tag,arms["yes"],end,miss,data,False)
            if tag in SHIFT:
                shifts[tag] = pred
            if tag in BOTH:
                data,arms = operands(g,arms["no"],tag,"lhs")
                scalar(text,g,tag,arms["yes"],end,miss,data,True)
        if arms["no"] != miss:
            raise ValueError("immediate guard falls through")
    if seen != set(TAGS):
        raise ValueError("missing immediate guard")
    return encoding(text),shifts,additions


def emit(values):
    limit, shifts, additions = values
    ops = {"add":"+","sub":"-"}
    names = [tag[0].lower()+tag[1:] for tag in MEMORY]
    lines = "\n".join(f"  | .{name} => off {ops[additions[tag]]} prod" for name,tag in zip(names,MEMORY))
    return f"""
namespace Optimizer.Projected
open Mir Mir.Arithmetic MirDce

def xAndFits (v : Word) := xSign32 v || decide (v.toNat {LEAN[limit]} 4294967295)

def xShort (v : Word) := if xSign32 v then some (v.setWidth 32) else none

def xShiftFits (n : Nat) : Binary → Bool
  | .shl => decide (n {LEAN[shifts["Shl"]]} 64)
  | .shr => decide (n {LEAN[shifts["Shr"]]} 64)
  | .sar => decide (n {LEAN[shifts["Sar"]]} 64)
  | _ => false

def xRight (x : Mir.Reg) (v : Word) : Binary → Option Expr
  | .wide .mul => (xShort v).map fun k => .mulImm false x k
  | .narrow .mul => some (.mulImm true x (v.setWidth 32))
  | .wide .add => (xShort v).map fun k => .immediate .x86 x (.addImm k)
  | .wide .sub => (xShort v).map fun k => .immediate .x86 x (.subImm k)
  | .wide .and => if xAndFits v then some (.immediate .x86 x (.andImm v)) else none
  | .narrow .and => some (.immediate .x86 x (.andImm32 (v.setWidth 32)))
  | .wide .or => (xShort v).map fun k => .immediate .x86 x (.orImm (k.signExtend 64))
  | .wide .xor => (xShort v).map fun k => .immediate .x86 x (.xorImm (k.signExtend 64))
  | .narrow .xor => some (.immediate .x86 x (.xorImm32 (v.setWidth 32)))
  | .shr => if xShiftFits v.toNat .shr then some (.immediate .x86 x (.shrImm (v.setWidth 8))) else none
  | .shl => if xShiftFits v.toNat .shl then some (.immediate .x86 x (.shlImm (v.setWidth 8))) else none
  | .sar => if xShiftFits v.toNat .sar then some (.immediate .x86 x (.sarImm (v.setWidth 8))) else none
  | _ => none

def xSwap : Binary → Bool
  | .wide .mul | .narrow .mul | .wide .add | .wide .and | .narrow .and | .wide .or | .wide .xor | .narrow .xor => true
  | _ => false

def xImmediate (d : Mir.Reg) (v : Word) : Expr → Option Expr
  | .binary op x y =>
    if y = d then xRight x v op else if x = d ∧ xSwap op then xRight y v op else none
  | .cmp k x y => if y = d then (xShort v).map (Expr.cmpImm k x) else none
  | _ => none

inductive IndexedOp where
  | {" | ".join(names)}
  deriving DecidableEq

def xAdjusted (off prod : Int) : IndexedOp → Int
{lines}

def xOffset (op : IndexedOp) (off : Int) (scale : Nat) (v : Word) : Option Int :=
  (xShort v).bind fun k =>
    let prod := k.toInt * (if op = .loadIndexed then (scale : Int) else 1)
    let q := xAdjusted off prod op
    if (op ≠ .loadIndexed ∨ signedOffset prod) ∧ signedOffset q then some q else none

theorem x_and_fits (v : Word) :
    xAndFits v = (xSign32 v || decide (v.toNat ≤ 4294967295)) := by rfl

theorem x_shift_fits (n : Nat) :
    (xShiftFits n .shl, xShiftFits n .shr, xShiftFits n .sar) =
      (decide (n < 64),decide (n < 64),decide (n < 64)) := by rfl

theorem x_adjusted (kind : IndexedOp) (off prod : Int) :
    xAdjusted off prod kind = off + prod := by cases kind <;> rfl

#print axioms x_and_fits
#print axioms x_shift_fits
#print axioms x_adjusted
end Optimizer.Projected
"""
