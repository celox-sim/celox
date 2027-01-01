"""Read x86 instruction_bits and the closure bodies called by its match arms."""

import re

from dce_rules import BRANCH, CALL
from operand_rules import enum
from typed_rules import PathReader, blocks, closure_type, dispatch, match, unique
from x86_facts_rules import SYMBOLS, BINARY

NAME="instruction_bits"
ALU=("Add","Sub","Mul","And","Or","Xor")
DOUBLE=(*ALU,*(k+"32" for k in ALU))
SHIFT=("Shl","Shr")
SCALE=("MulImm","MulImm32")
IMM=("AndImm","AndImm32","OrImm","XorImm","XorImm32","AddImm","SubImm",*SCALE)
LOAD={"Load":3,"LoadIndexed":5,"LoadPtr":3,"LoadPtrIndexed":4}
CHOOSE=("CmpSelect","CmpImmSelect","GuardedCmpSelect")
DIV=("UDiv","URem")
VARIANT=(*DOUBLE,*SHIFT,*IMM,*LOAD,*CHOOSE,*DIV,"LoadImm","Mov","Mov32","BitNot",
         "Neg","Pext","Pdep","ShlImm","ShrImm","Cmp","CmpImm","Popcnt","BsrOr","Select")
DEFAULT="<KnownBits as std::default::Default>::default"


def arms(one,code):
    prefix="fninstruction_bits(inst:&MInst,facts:&[KnownBits],load_known_bits:&HashMap<VReg,(bool,BaseReg,i32,OpSize,u8)>,)->KnownBits{letbits=|value:VReg|facts[value.0asusize];letlow32=u64::from(u32::MAX);matchinst{"
    suffix="_=>KnownBits::default(),}}"
    body=one("^"+re.escape(prefix)+"(.+)"+re.escape(suffix)+"$",code)
    return cases(one,body,VARIANT,(("LoadPtr","LoadPtrIndexed"),CHOOSE))


def cases(one,body,variants,groups):
    rows={}
    bindings={}
    union=[]
    for raw in body.removeprefix("MInst::").split("MInst::"):
        tag,fields,expr=one(r"^(\w+)\{([^{}]*)\}(.*)$",raw)
        if tag in rows or tag in union:
            raise ValueError(f"overriding {tag}")
        bindings[tag]=fields
        union.append(tag)
        if expr=="|":
            continue
        for key in union:
            if not expr.startswith("=>"):
                raise ValueError("missing instruction arm")
            rows[key]=(bindings[key],expr[2:].removesuffix(","))
        if len(union)>1 and set(union) not in map(set,groups):
            raise ValueError("unexpected grouping of instructions")
        union=[]
    if union or set(rows)!=set(variants):
        raise ValueError("instruction coverage changed")
    return rows


def from_source(function,one,path):
    rows=arms(one,function(path,NAME))
    order=[k for k,_ in enum((path.parent.parent/"mir.rs").read_text(),"MInst")]
    result={}

    def case(tag,fields,pattern):
        actual,code=rows[tag]
        if actual!=fields+"..":
            raise ValueError(f"changed {tag} binding")
        return one("^"+pattern+"$",code)

    def exact(tag,fields,body):
        case(tag,fields,re.escape(body))

    for tag in DOUBLE:
        op,narrow=case(tag,"lhs,rhs,",r"bits\(\*lhs\)\.(\w+)\(bits\(\*rhs\)\)(\.truncate\(low32\))?")
        result[tag]=(op,bool(narrow))
    for tag in IMM:
        value={"AndImm":"*imm","OrImm":"*imm","XorImm":"*imm","XorImm32":"u64::from(*imm)","AndImm32":"u64::from(*imm)",
            "SubImm":"(*immasu64).wrapping_neg()"}.get(tag,"*immasu64")
        inner=r"bits\(\*src\)\.(\w+)\(KnownBits::constant\("+re.escape(value)+r"\)\)(\.truncate\(low32\))?"
        op,narrow=case(tag,"src,imm,",r"\{"+inner+r"\}" if tag=="SubImm" else inner)
        result[tag]=(op,bool(narrow))
    for tag in SHIFT:
        result[tag]=case(tag,"lhs,rhs,",r"\{ifbits\(\*lhs\)\.value\(\)==Some\(0\)\{returnKnownBits::constant\(0\);\}"
            r"bits\(\*rhs\)\.value\(\)\.map_or_else\(KnownBits::default,\|shift\|\{bits\(\*lhs\)\."
            r"(shl|shr)\(shift\.min\(64\)asu8\)\}\)\}")
        result[tag+"Imm"]=case(tag+"Imm","src,imm,",r"bits\(\*src\)\.(shl|shr)\(\*imm\)")
    exact("Mov","src,","bits(*src)")
    exact("Mov32","src,","bits(*src).truncate(low32)")
    exact("BitNot","src,","bits(*src).not()")
    exact("LoadImm","value,","KnownBits::constant(*value)")
    exact("Neg","src,","KnownBits::constant(0).sub(bits(*src))")
    exact("Pext","mask,","{letmax_bits=(!bits(*mask).zero).count_ones();letkeep=ifmax_bits==0{0}else"
          "{u64::MAX>>(64-max_bits)};KnownBits::default().truncate(keep)}")
    exact("Pdep","mask,","KnownBits::default().truncate(!bits(*mask).zero)")
    for tag in ("LoadPtr","LoadPtrIndexed"):
        exact(tag,"size,","{KnownBits::default().truncate(machine_width_mask(*size))}")
    for tag, key, sense in (("Load","","!"), ("LoadIndexed","..","")):
        fields="dst,base,offset,size,"+key
        rule=("{letmask=load_known_bits.get(dst).filter(|&&(indexed,b,off,sz,_)|{"+sense+
              "indexed&&b==*base&&off==*offset&&sz==*size}).map_or_else(||machine_width_mask(*size),"
              "|&(_,_,_,_,width)|{ifwidth==0{0}else{u64::MAX>>(64-u32::from(width))}},);"
              "KnownBits::default().truncate(mask)}")
        if rows[tag]!=(fields,rule):
            raise ValueError(f"changed load width guard {tag}")
    for tag,op in zip(DIV,("shr(d.trailing_zeros()asu8)","truncate(d-1)"),strict=True):
        exact(tag,"lhs,rhs,","bits(*rhs).power_of_two().map(|d|bits(*lhs)."+op+").unwrap_or_default()")
    exact("Cmp","lhs,rhs,kind,","bits(*lhs).compare(bits(*rhs),*kind)")
    exact("CmpImm","lhs,imm,kind,","{bits(*lhs).compare(KnownBits::constant(*immasu64),*kind)}")
    result["Popcnt"]=int(case("Popcnt","",r"KnownBits::default\(\)\.truncate\((0x\w+)\)"),0)
    mask,op=case("BsrOr","zero_value,",r"\{KnownBits::default\(\)\.truncate\((0x\w+)([|&^])u64::from\(\*zero_value\)\)\}")
    result["BsrOr"]=(int(mask,0),op)
    result["Select"]=case("Select","cond,true_val,false_val,",
        r"matchbits\(\*cond\)\.truth\(\)\{Some\(true\)=>bits\(\*true_val\),Some\(false\)=>bits\(\*false_val\),"
        r"None=>bits\(\*true_val\)\.(\w+)\(bits\(\*false_val\)\),\}")
    for tag in CHOOSE:
        exact(tag,"true_val,false_val,","comparison_selection(inst,bits).map_or_else(||bits(*true_val).join(bits(*false_val)),bits)")
    return {tag:order.index(tag) for tag in VARIANT},result



def closure(index):
    return NAME+"::{closure#"+str(index)+"}"


def normalize(text):
    # The two optional load-width lookups each contribute three closures.
    order=(0,7,8,9,10,11,1,2,3,4,5,6)
    aliases={closure_type(text,closure(i)):"C"+str(j) for j,i in enumerate(order)}

    def clean(name):
        return {k:re.sub(r"\{closure@[^}]+\}",lambda m:aliases[m[0]],v)
                .replace("native::mir::","").replace("native::mir_opt::known_bits::","")
                for k,v in blocks(text,name).items()}

    return clean(NAME),[clean(closure(i)) for i in order]


def lookup(g):
    row=match(g["bb0"],"$x = copy (_2.0: u32); $n = move $x as usize (IntToInt); "
        "$s = no_retag copy ((*_1).0: &[KnownBits]); $p = &raw const (fake) (*$s); "
        '$l = PtrMetadata(move $p); $ok = Lt(copy $n, copy $l); assert(move $ok, '
        '"index out of bounds: the length is {} but the index is {}", move $l, copy $n) -> [success: @yes, unwind continue];')
    match(g[row["yes"]],"$a = no_retag copy ((*_1).0: &[KnownBits]); _0 = copy (*$a)[$n]; return;",n=row["n"])


def captured(slot=1):
    return f"$fun = no_retag copy (_1.0: &C0); $arg = no_retag copy (_1.{slot}: &VReg); "+\
        "$x = copy (*$arg); $pair = (move $x,); $out = <C0 as Fn<(VReg,)>>::call(copy $fun, move $pair)"+CALL


def closure_ops(gs):
    lookup(gs[0])
    result={}
    for i,key in enumerate((*DIV,*SHIFT),1):
        g=gs[i]
        src=match(g["bb0"],captured())
        if key=="URem":
            test=match(g[src["next"]], '$v = SubWithOverflow(copy _2, const 1_u64); '
                'assert(!move ($v.1: bool), "attempt to compute `{} - {}`, which would overflow", copy _2, const 1_u64) '
                '-> [success: @next, unwind continue];')
            info=match(g[test["next"]],"$k = move ($v.0: u64); _0 = KnownBits::truncate(move $bits, move $k)"+CALL,
                v=test["v"],bits=src["out"])
        else:
            op="core::num::<impl u64>::trailing_zeros(copy _2)" if key=="UDiv" else "<u64 as Ord>::min(copy _2, const 64_u64)"
            count=match(g[src["next"]],"$v = "+op+CALL)
            info=match(g[count["next"]],"$k = move $v as u8 (IntToInt); _0 = KnownBits::%op(move $bits, move $k)"+CALL,
                v=count["v"],bits=src["out"])
            if key=="UDiv":
                if info["op"]!="shr":
                    raise ValueError("changed division transfer")
            else:
                result[key]=info["op"]
        match(g[info["next"]],"return;")
    g=gs[5]
    a=match(g["bb0"],captured())
    b=match(g[a["next"]],captured(2))
    j=match(g[b["next"]],"_0 = KnownBits::join(move $a, move $b)"+CALL,a=a["out"],b=b["out"])
    match(g[j["next"]],"return;")
    return result


def fields(tag,*types,offset=1):
    return "".join(f"$f{i} = &(((*_1) as {tag}).{i}: {ty}); " for i,ty in enumerate(types,offset))


def call(index,out="$out"):
    return f"$fun = &$get; $arg = copy (*$f{index}); $t = (move $arg,); {out} = <C0 as Fn<(VReg,)>>::call(move $fun, move $t)"+CALL


def binary(g,start,end,a,b,low):
    row=match(g[start],"$dst = KnownBits::%op(move $a, move $b)"+CALL,a=a,b=b)
    if row["dst"]!="_0":
        match(g[row["next"]],"_0 = KnownBits::truncate(move $value, copy $low)"+CALL,value=row["dst"],low=low,next=end)
        return row["op"],True
    if row["next"]!=end:
        raise ValueError("changed instruction result")
    return row["op"],False


def constant(g,start,tag,imm):
    if tag in ("AndImm","OrImm","XorImm"):
        return match(g[start],"$x = copy (*$imm); $out = KnownBits::constant(move $x)"+CALL,imm=imm)
    if tag in ("SubImm","AndImm32","XorImm32"):
        expr=("$i = copy (*$imm); $v = move $i as u64 (IntToInt); $x = core::num::<impl u64>::wrapping_neg(move $v)"
            if tag=="SubImm" else "$i = copy (*$imm); $x = <u64 as From<u32>>::from(move $i)")
        word=match(g[start],expr+CALL,imm=imm)
        return match(g[word["next"]],"$out = KnownBits::constant(move $x)"+CALL,x=word["x"])
    return match(g[start],"$i = copy (*$imm); $v = move $i as u64 (IntToInt); "
        "$out = KnownBits::constant(move $v)"+CALL,imm=imm)



def shifts(text,g,label,tag,get,end):
    lhs=match(g[label],fields(tag,"VReg","VReg")+call(1),get=get)
    zero=match(g[lhs["next"]],"$v = KnownBits::value(move $x)"+CALL,x=lhs["out"])
    test=match(g[zero["next"]],"$x = &$v; $p = const instruction_bits::promoted[%idx]; "
        "$flag = <Option<u64> as PartialEq>::eq(move $x, move $p)"+CALL,v=zero["v"])
    p=blocks(text,NAME+"::promoted["+test["idx"]+"]",const=True)
    match(p["bb0"],"$v = Option::<u64>::Some(const 0_u64); _0 = &$v; return;")
    guard=match(g[test["next"]],BRANCH,flag=test["flag"])
    match(g[guard["yes"]],"_0 = KnownBits::constant(const 0_u64)"+CALL,next=end)
    rhs=match(g[guard["no"]],call(2),get=get,f2=lhs["f2"])
    amount=match(g[rhs["next"]],"$v = KnownBits::value(move $x)"+CALL,x=rhs["out"])
    c="C3" if tag=="Shl" else "C4"
    match(g[amount["next"]],"$a = &$get; $k = "+c+" { bits: move $a, lhs: copy $f1 }; "
        "_0 = Option::<u64>::map_or_else::<KnownBits, fn() -> KnownBits {"+DEFAULT+"}, "+c+">(move $v, "+DEFAULT+", move $k)"+CALL,
        get=get,f1=lhs["f1"],v=amount["v"],next=end)


def divide(g,label,tag,get,end):
    rhs=match(g[label],fields(tag,"VReg","VReg")+call(2),get=get)
    div=match(g[rhs["next"]],"$v = KnownBits::power_of_two(move $x)"+CALL,x=rhs["out"])
    c="C1" if tag=="UDiv" else "C2"
    app=match(g[div["next"]],"$a = &$get; $k = "+c+" { bits: move $a, lhs: copy $f1 }; "
        "$r = Option::<u64>::map::<KnownBits, "+c+">(move $v, move $k)"+CALL,
        get=get,f1=rhs["f1"],v=div["v"])
    match(g[app["next"]],"_0 = Option::<KnownBits>::unwrap_or_default(move $r)"+CALL,r=app["r"],next=end)


def choice(g,label,tag,get,end):
    i=5 if tag=="GuardedCmpSelect" else 4
    arm=match(g[label],fields(tag,"VReg","VReg",offset=i)+"goto -> @target;")
    comp=match(g[arm["target"]],"$v = comparison_selection::<C0>(copy _1, copy $get)"+CALL,get=get)
    match(g[comp["next"]],"$a = &$get; $x = copy $yes; $y = copy $no; "
        "$k = C5 { bits: move $a, true_val: move $x, false_val: move $y }; "
        "_0 = Option::<VReg>::map_or_else::<KnownBits, C5, C0>(move $v, move $k, copy $get)"+CALL,
        yes=arm[f"f{i}"],no=arm[f"f{i+1}"],get=get,v=comp["v"],next=end)


def select(g,label,get,end):
    cond=match(g[label],fields("Select","VReg","VReg","VReg")+call(1),get=get)
    value=match(g[cond["next"]],"$v = KnownBits::truth(move $x)"+CALL,x=cond["out"])
    opts=match(g[value["next"]],"$d = discriminant($v); switchInt(move $d) -> [0: @none, 1: @yes, otherwise: @bad];",v=value["v"])
    match(g[opts["bad"]],"unreachable;")
    arms=match(g[opts["yes"]],"switchInt(copy (($v as Some).0: bool)) -> [0: @no, otherwise: @yes];",v=value["v"])
    match(g[arms["yes"]],call(2,"_0"),get=get,f2=cond["f2"],next=end)
    match(g[arms["no"]],call(3,"_0"),get=get,f3=cond["f3"],next=end)
    a=match(g[opts["none"]],call(2),get=get,f2=cond["f2"])
    b=match(g[a["next"]],call(3),get=get,f3=cond["f3"])
    return match(g[b["next"]],"_0 = KnownBits::%op(move $a, move $b)"+CALL,a=a["out"],b=b["out"],next=end)["op"]


def width_mask(p, count, dest, by_copy):
    """A zero count must not evaluate a shift by 64."""
    arg = "copy" if by_copy else "move"
    p.block(f'$sub = SubWithOverflow(const 64_u32, copy ${count}); '
            'assert(!move ($sub.1: bool), "attempt to compute `{} - {}`, which would overflow", '
            f'const 64_u32, {arg} ${count}) -> [success: @_next, unwind continue];')
    p.block('$shift = move ($sub.0: u32); $_ok = Lt(copy $shift, const 64_u32); '
            'assert(move $_ok, "attempt to shift right by `{}`, which would overflow", '
            'copy $shift) -> [success: @_next, unwind continue];')
    p.block(dest + " = Shr(const core::num::<impl u64>::MAX, move $shift); goto -> @done;")


def check_load_mask(gs, index, indexed):
    p = PathReader(gs[index])
    read = "".join(f"$_r{i} = no_retag copy (*_2); $key{i} = copy ((*$_r{i}).{i}: {ty}); "
                   for i, ty in enumerate(("bool", "BaseReg", "i32", "OpSize")))
    targets = ("miss", "_next") if indexed else ("_next", "miss")
    p.block(read + f"switchInt(copy $key0) -> [0: @{targets[0]}, otherwise: @{targets[1]}];")
    p.normal("$_b = &$key1; $_ref = no_retag copy (_1.0: &BaseReg); "
             "$base = <BaseReg as PartialEq>::eq(move $_b, copy $_ref)")
    p.branch("miss", flag="base")
    p.branch("miss", prefix="$_p = no_retag copy (_1.1: &i32); $_v = copy (*$_p); $_ok = Eq(copy $key2, move $_v); ",
             flag="_ok")
    p.block("$_s = &$key3; $_ref = no_retag copy (_1.2: &OpSize); "
            "_0 = <OpSize as PartialEq>::eq(move $_s, copy $_ref) -> [return: @end, unwind continue];")
    p.at("miss").block("_0 = const false; goto -> @end;")
    p.at("end").block("return;")
    p = PathReader(gs[index+1])
    p.normal("$_ref = no_retag copy (_1.0: &OpSize); $_size = copy (*$_ref); _0 = masks::machine_width_mask(move $_size)")
    p.block("return;")
    p = PathReader(gs[index+2])
    p.branch("_next", "zero", "$n = copy ((*_2).4: u8); $_empty = Eq(copy $n, const 0_u8); ", "_empty")
    p.normal("$count = <u32 as From<u8>>::from(copy $n)")
    width_mask(p, "count", "_0", False)
    p.at("zero").block("_0 = const 0_u64; goto -> @done;")
    p.at("done").block("return;")


def direct_and_special(g, gs, labels, end, get):
    for tag, index in (("Load",6), ("LoadIndexed",9)):
        check_load_mask(gs,index,tag=="LoadIndexed")
        key = "(bool, BaseReg, i32, OpSize, u8)"
        mask = f"Option::<&{key}>"
        p=PathReader(g)
        p.label=labels[tag]
        offset=LOAD[tag]
        p.normal(fields(tag,"VReg","BaseReg","i32",offset=0)+fields(tag,"OpSize",offset=offset)+
                 f"$mask = std::collections::HashMap::<VReg, {key}, BuildHasherDefault<FxHasher>>::get::<VReg>(copy _3, copy $f0)")
        p.normal(f"$_c = C{index} " + "{ base: copy $f1, offset: copy $f2, size: copy $f"+str(offset)+" }; "
                 f"$filtered = {mask}::filter::<C{index}>(move $mask, move $_c)")
        p.normal(f"$_c = C{index+1} {{ size: copy $f{offset} }}; "
                 f"$keep = {mask}::map_or_else::<u64, C{index+1}, C{index+2}>(move $filtered, move $_c, const ZeroSized: C{index+2})")
        p.normal("$bits = "+DEFAULT+"()")
        p.block("_0 = KnownBits::truncate(move $bits, copy $keep)"+CALL,next=end)

    zero=match(g[labels["Neg"]], fields("Neg","VReg")+"$zero = KnownBits::constant(const 0_u64)"+CALL)
    x=match(g[zero["next"]],call(1),get=get,f1=zero["f1"])
    match(g[x["next"]],"_0 = KnownBits::sub(move $z, move $x)"+CALL,z=zero["zero"],x=x["out"],next=end)
    a=match(g[labels["Pdep"]],fields("Pdep","VReg",offset=2)+"$bits = "+DEFAULT+"()"+CALL)
    b=match(g[a["next"]],call(2),get=get,f2=a["f2"])
    match(g[b["next"]],"$z = copy ($mask.0: u64); $k = Not(move $z); "
          "_0 = KnownBits::truncate(move $bits, move $k)"+CALL,bits=a["bits"],mask=b["out"],next=end)
    p=PathReader(g)
    p.label=labels["Pext"]
    start=match(g[p.label],fields("Pext","VReg",offset=2)+call(2),get=get)
    p.label=start["next"]
    p.normal("$_z = copy ($mask.0: u64); $_k = Not(move $_z); $n = core::num::<impl u64>::count_ones(move $_k)",
             mask=start["out"])
    p.branch("_next","zero","$_test = Eq(copy $n, const 0_u32); ","_test")
    width_mask(p, "n", "$keep", True)
    p.at("zero").block("$keep = const 0_u64; goto -> @done;")
    p.at("done").normal("$bits = "+DEFAULT+"()")
    p.block("$_v = copy $keep; _0 = KnownBits::truncate(move $bits, move $_v)"+CALL,next=end)


def load(g,label,tag,end):
    i=LOAD[tag]
    entry=match(g[label],fields(tag,"OpSize",offset=i)+"goto -> @join;")
    start=match(g[entry["join"]],"$a = "+DEFAULT+"()"+CALL)
    mask=match(g[start["next"]],"$n = copy (*$v); $m = masks::machine_width_mask(move $n)"+CALL,v=entry[f"f{i}"])
    match(g[mask["next"]],"_0 = KnownBits::truncate(move $a, move $m)"+CALL,a=start["a"],m=mask["m"],next=end)


def queries(g,labels,end):
    a=match(g[labels["Popcnt"]],"$a = "+DEFAULT+"()"+CALL)
    pop=match(g[a["next"]],"_0 = KnownBits::truncate(move $a, const %mask)"+CALL,a=a["a"],next=end)
    b=match(g[labels["BsrOr"]],fields("BsrOr","u8",offset=2)+"$a = "+DEFAULT+"()"+CALL)
    widen=match(g[b["next"]],"$v = copy (*$f2); $w = <u64 as From<u8>>::from(move $v)"+CALL,f2=b["f2"])
    scan=match(g[widen["next"]],"$m = %op(const %mask, move $w); _0 = KnownBits::truncate(move $a, move $m)"+CALL,
        w=widen["w"],a=b["a"],next=end)
    return int(pop["mask"].removesuffix("_u64")),(int(scan["mask"].removesuffix("_u64")),BINARY[scan["op"]])



def from_mir(text):
    g,gs=normalize(text)
    result=closure_ops(gs)
    start=match(g["bb0"],"$get = C0 { facts: copy _2 }; $low = <u64 as From<u32>>::from(const core::num::<impl u32>::MAX)"+CALL)
    get,low=start["get"],start["low"]
    head=g[start["next"]]
    _,targets=dispatch(head,"$disc = discriminant((*_1));")
    end=match(g[targets[-1]],"_0 = "+DEFAULT+"()"+CALL)["next"]
    match(g[end],"return;")
    keys=[int(s) for s in re.findall(r"(\d+): bb\d+",head)]
    order={}
    labels={}
    for num,label in zip(keys,targets[:-1],strict=True):
        names=set(re.findall(r"\(\*_1\) as (\w+)\)",g[label]))
        # Popcnt reads no field. Its default and truncate blocks are checked below.
        tag=unique(names,label) if names else "Popcnt"
        if tag in order or num in order.values():
            raise ValueError("duplicate instruction_bits label")
        order[tag]=num
        labels[tag]=label
    if set(order)!=set(VARIANT):
        raise ValueError(f"unknown dispatch {set(order)^set(VARIANT)}")
    for tag in DOUBLE:
        a=match(g[labels[tag]],fields(tag,"VReg","VReg")+call(1),get=get)
        b=match(g[a["next"]],call(2),get=get,f2=a["f2"])
        result[tag]=binary(g,b["next"],end,a["out"],b["out"],low)
    for tag in IMM:
        ty={"AndImm":"u64","AndImm32":"u32","OrImm":"u64","XorImm":"u64","XorImm32":"u32"}.get(tag,"i32")
        a=match(g[labels[tag]],fields(tag,"VReg",ty)+call(1),get=get)
        b=constant(g,a["next"],tag,a["f2"])
        result[tag]=binary(g,b["next"],end,a["out"],b["out"],low)
    for tag in SHIFT:
        shifts(text,g,labels[tag],tag,get,end)
        a=match(g[labels[tag+"Imm"]],fields(tag+"Imm","VReg","u8")+call(1),get=get)
        result[tag+"Imm"]=match(g[a["next"]],"$k = copy (*$f2); _0 = KnownBits::%op(move $x, move $k)"+CALL,
            f2=a["f2"],x=a["out"],next=end)["op"]
    match(g[labels["Mov"]],fields("Mov","VReg")+call(1,"_0"),get=get,next=end)
    for tag,op in (("Mov32","truncate(move $x, copy $low)"),("BitNot","not(move $x)")):
        a=match(g[labels[tag]],fields(tag,"VReg")+call(1),get=get)
        match(g[a["next"]],"_0 = KnownBits::"+op+CALL,x=a["out"],low=low,next=end)
    match(g[labels["LoadImm"]],fields("LoadImm","u64")+"$v = copy (*$f1); _0 = KnownBits::constant(move $v)"+CALL,next=end)
    for tag in ("LoadPtr","LoadPtrIndexed"):
        load(g,labels[tag],tag,end)
    direct_and_special(g,gs,labels,end,get)
    for tag in DIV:
        divide(g,labels[tag],tag,get,end)
    for tag in CHOOSE:
        choice(g,labels[tag],tag,get,end)
    for tag,ty in (("Cmp","VReg"),("CmpImm","i32")):
        a=match(g[labels[tag]],fields(tag,"VReg",ty,"CmpKind")+call(1),get=get)
        b=(match(g[a["next"]],call(2),get=get,f2=a["f2"]) if tag=="Cmp" else constant(g,a["next"],tag,a["f2"]))
        match(g[b["next"]],"$k = copy (*$f3); _0 = KnownBits::compare(move $x, move $y, move $k)"+CALL,
            f3=a["f3"],x=a["out"],y=b["out"],next=end)
    result["Popcnt"],result["BsrOr"]=queries(g,labels,end)
    result["Select"]=select(g,labels["Select"],get,end)
    return order,result



def emit(data):
    order,ops=data
    tags=" ".join(f"{order[k]}={k}" for k in sorted(order,key=order.get))

    def function(name):
        if name not in ("join","shl","shr",*(k.lower() for k in ALU)):
            raise ValueError(f"unknown transfer function {name}")
        return "kb"+name.title()

    def arithmetic(tag,rhs):
        name,narrow=ops[tag]
        body=f"{function(name)} a {rhs}"
        return f"kbTruncate ({body}) kbLow32" if narrow else body

    def direction(tag):
        return {"shl":"true","shr":"false"}[ops[tag]]

    pairs=[]
    for tag in DOUBLE:
        size="narrow" if tag.endswith("32") else "wide"
        op=tag.removesuffix("32").lower()
        pairs.append(f"  | .{size} .{op} => {arithmetic(tag,'b')}")
    scan,op=ops["BsrOr"]
    mul="(kbConstant (k.signExtend 64))"
    return f"""
namespace Optimizer.Projected
open Mir Mir.Arithmetic MirDce

-- MInst discriminants for instruction_bits. Both readers derive this table.
-- {tags}
abbrev kbLow32 := (BitVec.allOnes 32).setWidth 64

def kbPair (a b : KnownBits) : Binary → KnownBits
{chr(10).join(pairs)}
  | .shl => KnownBits.shift a b {direction("Shl")}
  | .shr => KnownBits.shift a b {direction("Shr")}
  | .sar => KnownBits.unknown

def kbImmediate (a : KnownBits) (t : Target) : Rhs → KnownBits
  | .mov => a
  | .mov32 => kbTruncate a kbLow32
  | .orImm v => {arithmetic("OrImm","(kbConstant v)")}
  | .xorImm v => {arithmetic("XorImm","(kbConstant v)")}
  | .xorImm32 v => {arithmetic("XorImm32","(kbConstant (v.setWidth 64))")}
  | .andImm v => {arithmetic("AndImm","(kbConstant v)")}
  | .andImm32 v => {arithmetic("AndImm32","(kbConstant (v.setWidth 64))")}
  | .addImm v => {arithmetic("AddImm","(kbConstant (v.signExtend 64))")}
  | .subImm v => {arithmetic("SubImm","(kbConstant (-(v.signExtend 64)))")}
  | .shrImm v => {function(ops["ShrImm"])} a (count t v)
  | .shlImm v => {function(ops["ShlImm"])} a (count t v)
  | .sarImm _ => KnownBits.unknown

def kbScale (a : KnownBits) (small : Bool) (k : BitVec 32) :=
  if small then {arithmetic("MulImm32",mul)} else {arithmetic("MulImm",mul)}

def kbQuery : BitQuery → KnownBits
  | .popcnt => kbTruncate KnownBits.unknown {ops["Popcnt"]}
  | _ => KnownBits.unknown

def kbScan (v : BitVec 8) :=
  kbTruncate KnownBits.unknown ({scan} {SYMBOLS[op]} v.setWidth 64)

def kbPick (decision : Option Bool) (t f : KnownBits) :=
  match decision with
  | some true => t
  | some false => f
  | none => {function(ops["Select"])} t f

theorem kb_binary (a b : KnownBits) (op : Binary) :
    kbPair a b op =
      let apply := fun kind => match kind with
        | Alu.add => kbAdd a b
        | .sub => kbSub a b
        | .mul => kbMul a b
        | .and => kbAnd a b
        | .or => kbOr a b
        | .xor => kbXor a b
      match op with
      | .wide k => apply k
      | .narrow k => kbTruncate (apply k) kbLow32
      | .shl => a.shift b true
      | .shr => a.shift b false
      | .sar => KnownBits.unknown := by
  cases op with
  | wide k | narrow k => cases k <;> rfl
  | _ => rfl

theorem kb_imm (a : KnownBits) (t : Target) (op : Rhs) :
    kbImmediate a t op = match op with
      | .mov => a
      | .mov32 => a.truncate kbLow32
      | .orImm v => a.bor (KnownBits.constant v)
      | .xorImm v => a.bxor (KnownBits.constant v)
      | .xorImm32 v => (a.bxor (KnownBits.constant (v.setWidth 64))).truncate kbLow32
      | .andImm v => a.band (KnownBits.constant v)
      | .andImm32 v => a.band (KnownBits.constant (v.setWidth 64))
      | .addImm v => a.add (KnownBits.constant (v.signExtend 64))
      | .subImm v => a.add (KnownBits.constant (-(v.signExtend 64)))
      | .shrImm v => a.shr (count t v)
      | .shlImm v => a.shl (count t v)
      | .sarImm _ => KnownBits.unknown := by cases op <;> rfl

theorem kb_scale (a : KnownBits) (s : Bool) (k : BitVec 32) :
    kbScale a s k = let r := kbMul a (kbConstant (k.signExtend 64))
                    if s then kbTruncate r kbLow32 else r := by rfl

theorem kb_query : kbQuery .popcnt = KnownBits.unknown.truncate 127 := by rfl

theorem kb_scan (v : BitVec 8) :
    kbScan v = KnownBits.unknown.truncate (63 ||| v.setWidth 64) := by rfl

theorem kb_unknown_condition (a b : KnownBits) :
    kbPick none a b = a.join b := by rfl

#print axioms kb_binary
#print axioms kb_imm
#print axioms kb_scale
#print axioms kb_query
#print axioms kb_scan
#print axioms kb_unknown_condition
end Optimizer.Projected
"""
