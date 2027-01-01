"""x86 algebraic_simplify after mask sinking. Decode both definition scans,
operand tests, strength reduction and updates to the running constant table.
"""
import re

from arithmetic_rules import LEAN, OPS
from constant_rules import opcode
from dce_rules import EDGE, CALL, BRANCH
from operand_rules import enum
from typed_rules import PathReader, blocks, match, closure_type, dispatch, declaration
from x86_constant_rules import BOTH, MAP, REG, GET, step, traversal

NAME = "algebraic::algebraic_simplify"
SIM = "mir_opt::Simplification"
SHIFT = ("Shr", "Shl", "Sar")
TAGS = (*BOTH, "Store", "StoreIndexed", "AndImm", "AndImm32", "OrImm",
        "ShrImm", "ShlImm", "SarImm", "BitNot", "Neg", "Mov", "Select")
TABLES = {"known":"u64", "wide":f"({REG}, u64)", "small":f"({REG}, u32)", "pair":f"({REG}, {REG})", "nots":REG}
RESULTS = {"Mov":"Mov", "Mov32":"Mov32", "Const":"LoadImm", "Shl":"ShlImm",
           "OrImm":"OrImm", "AndImm":"AndImm", "AndImm32":"AndImm32"}
WIDTH = {"AndImm":"u64", "AndImm32":"u32", "OrImm":"u64", "Shl":"u8"}
END = "$out = Option::<mir_opt::Simplification>::Some(move $simp); goto -> @join;"
NONE = "$out = Option::<mir_opt::Simplification>::None; goto -> @join;"


def source_tests(one, text):
    tests = []
    while text != "{None}":
        cond,action,text = one(r"^if([^{}]+)\{Some\(Simplification::(\w+\([^{}]+\))\)\}else(.+)$",text)
        if action == "Const(*dst,0)":
            result = "zero"
        else:
            move,src = one(r"^(Mov(?:32)?)\(\*dst,\*(lhs|rhs)\)$",action)
            result = (move,src)
        for guard in cond.split("||"):
            if guard=="lhs==rhs":
                key = ("same",)
            elif guard.startswith("subset_of"):
                key = ("subset", *one(r"^subset_of\((lhs|rhs),(lhs|rhs)\)$", guard))
            else:
                if guard.startswith("const32"):
                    src, v = one(r"^const32\(&consts,\*(lhs|rhs)\)==Some\((0|1|u32::MAX)\)$",guard)
                    width = 32
                else:
                    src, v = one(r"^consts\.get\((lhs|rhs)\)==Some\(&(0|1|u64::MAX)\)$",guard)
                    width = 64
                key = (width,src,2**width-1 if v.endswith("MAX") else int(v))
            tests.append((key,result))
    return tests


def source_merge(one, body, small):
    def lookup(src):
        first,other,cast=("32","","masu32") if small else ("","32","u64::from(m)")
        alt=f"and_immediates{other}.get({src}).map(|&(x,m)|(x,{cast}))"
        if not small:
            alt="{"+alt+"}"
        return f"and_immediates{first}.get({src}).copied().or_else(||{alt})"

    guard="iflet(Some((lx,lm)),Some((rx,rm)))=("+lookup("lhs")+","+lookup("rhs")+",)&&lx==rx{letcombined=lm"
    end=("rm;ifcombined==u32::MAX{Some(Simplification::Mov32(*dst,lx))}"
         "else{Some(Simplification::AndImm32(*dst,lx,combined))}}" if small else
         "rm;ifcombined==u64::MAX{Some(Simplification::Mov(*dst,lx))}"
         "elseifcombined<=u64::from(u32::MAX){Some(Simplification::AndImm32(*dst,lx,combinedasu32))}"
         "elseifand_imm_ok(combined){Some(Simplification::AndImm(*dst,lx,combined))}else{None}}")
    tests,op=one("^(.*else)"+re.escape(guard)+r"([|&])"+re.escape(end+"else{None}")+"$",body)
    return tests+"{None}",op


def source_mask(one, body, tag):
    top = "32" if tag=="AndImm32" else ""
    # project_rules._x86 emits this guard's literal. Its value is proved
    # by x86_eq. Check the rest of the arm even for an incorrect literal.
    ty = WIDTH[tag]
    literal = one(r"^\{if\*imm==(" + ty + r"::MAX|[0-9]+)\{", body)
    expected = ("{if*imm=="+literal+"{Some(Simplification::Mov"+top+
        "(*dst,*src))}elseif*imm==0{Some(Simplification::Const(*dst,0))}")
    for prev in (top,"" if top else "32"):
        size = top or prev
        left = "(previousasu32)" if top and not prev else "previous"
        right = "(*immasu32)" if prev and not top else "*imm"
        expected += ("elseifletSome(&(original,previous))=and_immediates"+prev+".get(src){letcombined="+
            left+"&"+right+";ifcombined==0{Some(Simplification::Const(*dst,0))}"
            "elseifcombined==u"+(size or "64")+"::MAX{Some(Simplification::Mov"+size+"(*dst,original))}"
            "else{Some(Simplification::AndImm"+size+"(*dst,original,combined))}}")
    one("^"+re.escape(expected+"else{None}}")+"$",body)


def from_source(function,one,path):
    base = path.parent.with_suffix(".rs")
    one(r"^fnconst32\(consts:&HashMap<VReg,u64>,value:VReg\)->Option<u32>"
        r"\{consts\.get\(&value\)\.map\(\|&value\|valueasu32\)\}$", function(base,"const32"))
    mul = ("fntry_simplify_mul(dst:VReg,lhs:VReg,rhs:VReg,consts:&HashMap<VReg,u64>,)"
           "->Option<Simplification>{for&(val_vreg,const_vreg)in&[(lhs,rhs),(rhs,lhs)]{"
           "ifletSome(&c)=consts.get(&const_vreg){ifc==0{returnSome(Simplification::Const(dst,0));}"
           "ifc==1{returnSome(Simplification::Mov(dst,val_vreg));}ifc.is_power_of_two(){"
           "letshift=c.trailing_zeros()asu8;returnSome(Simplification::Shl(dst,val_vreg,shift));}}}None}")
    one("^"+re.escape(mul)+"$",function(base,"try_simplify_mul"))
    pre = ("pub(super)fnalgebraic_simplify(func:&mutMFunction){sink_bitwise_and_masks(func);fold_immediate_shifts(func);"
           "letmutconsts:HashMap<VReg,u64>=HashMap::default();"
           "letmutand_immediates:HashMap<VReg,(VReg,u64)>=HashMap::default();"
           "letmutand_immediates32:HashMap<VReg,(VReg,u32)>=HashMap::default();"
           "letmutand_operands:HashMap<VReg,(VReg,VReg)>=HashMap::default();"
           "letmutbit_nots:HashMap<VReg,VReg>=HashMap::default();"
           "forblockin&func.blocks{forinstin&block.insts{matchinst{"
           "MInst::LoadImm{dst,value}=>{consts.insert(*dst,*value);}"
           "MInst::AndImm{dst,src,imm}=>{and_immediates.insert(*dst,(*src,*imm));}"
           "MInst::AndImm32{dst,src,imm}=>{and_immediates32.insert(*dst,(*src,*imm));}"
           "MInst::And{dst,lhs,rhs}|MInst::And32{dst,lhs,rhs}=>{and_operands.insert(*dst,(*lhs,*rhs));}"
           "MInst::BitNot{dst,src}=>{bit_nots.insert(*dst,*src);}"
           "_=>{}}}}letsubset_of=|subset:&VReg,value:&VReg|{"
           "and_operands.get(subset).is_some_and(|(a,b)|a==value||b==value)"
           "||and_immediates.get(subset).is_some_and(|(src,_)|src==value)"
           "||and_immediates32.get(subset).is_some_and(|(src,_)|src==value)};"
           "forblockin&mutfunc.blocks{forinstin&mutblock.insts{letreplacement=matchinst{")
    end = "_=>None,};ifletSome(simp)=replacement{matchsimp{"
    for key,result in RESULTS.items():
        fields = "dst,value" if key=="Const" else "dst,src"+(",imm" if key in WIDTH else "")
        end += "Simplification::"+key+"("+fields+")=>{*inst=MInst::"+result+"{"+fields+"};"
        end += ("consts.insert(dst,value);" if key=="Const" else "")+"}"
    code = one("^"+re.escape(pre)+"(.+)"+re.escape(end+"}}}}}")+"$",function(path,"algebraic_simplify"))
    seen = {}
    for row in re.split(r"(?<!\|)(?=MInst::)",code):
        if not row:
            continue
        name,value = row.split("=>",1)
        for pat in name.split("|"):
            tag,fields = one(r"^MInst::(\w+)\{([^{}]*)\}$",pat)
            if tag in seen:
                raise ValueError("duplicate simplification")
            seen[tag] = (fields,value)
    if set(seen)!=set(TAGS):
        raise ValueError("incomplete simplification")
    result,merges = {},{}
    for tag in BOTH:
        args,body=seen[tag]
        if args!="dst,lhs,rhs":
            raise ValueError("unexpected binary operands")
        if tag=="Mul":
            one("^"+re.escape("try_simplify_mul(*dst,*lhs,*rhs,&consts),")+"$",body)
        else:
            tests=one(r"^\{(.*)\}$",body)
            if tag in ("Or","Or32"):
                tests,merges[tag]=source_merge(one,tests,tag=="Or32")
            result[tag]=source_tests(one,tests)
    for tag in SHIFT:
        if seen[tag+"Imm"]!=("dst,src,imm:0","Some(Simplification::Mov(*dst,*src)),"):
            raise ValueError("unexpected shift identity")
    if seen["Store"]!=seen["StoreIndexed"] or seen["Store"][0]!="src,size,..":
        raise ValueError("unexpected store")
    store = one(r"^\{letstored=u64::MAX>>\(64-size\.bytes\(\)\*8\);"
                r"letmasked=and_immediates\.get\(src\)\.copied\(\)\.or_else\(\|\|\{and_immediates32\.get\(src\)"
                r"\.map\(\|&\(value,mask\)\|\(value,u64::from\(mask\)\)\)\}\);"
                r"ifletSome\(\(value,mask\)\)=masked&&mask&stored(==|!=)stored\{\*src=value;\}None\}$",seen["Store"][1])
    or_op = one(r"^\{if\*imm==0\{Some\(Simplification::Mov\(\*dst,\*src\)\)\}elseifand_immediates"
                 r"\.get\(src\)\.is_some_and\(\|\(_,keep_mask\)\|\*keep_mask\|\*imm(==|!=)u64::MAX\)"
                 r"\{let\(original,_\)=and_immediates\[src\];Some\(Simplification::OrImm\(\*dst,original,\*imm\)\)\}"
                 r"else\{None\}\}$",seen["OrImm"][1])
    for tag in ("AndImm","AndImm32","OrImm"):
        if seen[tag][0]!="dst,src,imm":
            raise ValueError("unexpected immediate")
        if tag!="OrImm":
            source_mask(one,seen[tag][1],tag)
    for tag,v in (("Mov","c"),("BitNot","!c"),("Neg","c.wrapping_neg()")):
        fallback="ifletSome(&orig)=bit_nots.get(src){Some(Simplification::Mov(*dst,orig))}else" if tag=="BitNot" else ""
        if seen[tag]!=("dst,src","{ifletSome(&c)=consts.get(src){Some(Simplification::Const(*dst,"+v+"))}else"+fallback+"{None}}"):
            raise ValueError("unexpected unary simplification")
    if seen["Select"][0]!="dst,cond,true_val,false_val,":
        raise ValueError("unexpected select")
    pick=one(r"^\{ifletSome\(&c\)=consts\.get\(cond\)\{ifc(==|!=)0\{Some\(Simplification::Mov\(\*dst,\*true_val\)\)\}"
             r"else\{Some\(Simplification::Mov\(\*dst,\*false_val\)\)\}\}else\{None\}\}$",seen["Select"][1])
    mir=(path.parent.parent/"mir.rs").read_text()
    one(re.escape("implOpSize{pubfnbytes(self)->u32{matchself{OpSize::S8=>1,OpSize::S16=>2,OpSize::S32=>4,OpSize::S64=>8,}}"),"".join(mir.split()))
    names=[tag for tag,_ in enum(mir,"MInst")]
    return {tag:names.index(tag) for tag in (*TAGS,"LoadImm")}, result,store,or_op,pick,merges


def map_type(key):
    return MAP.replace(", u64,",", "+TABLES[key]+",")


def full_table(key):
    return map_type(key).replace("::<","<").replace("BuildHasherDefault<FxHasher>","std::hash::BuildHasherDefault<fxhash::FxHasher>")


def get(key):
    return map_type(key)+f"::get::<{REG}>"


def fields(tag,slots,mutable=True):
    borrow="&mut " if mutable else "&"
    return "".join(f"${key} = {borrow}(((*$inst) as {tag}).{pos}: {ty}); " for key,pos,ty in slots)


def output(g,head,inner):
    label=step(g,head["join"],"$disc = discriminant($out); switchInt(move $disc)",dict(head,again=inner),
               " -> [1: @next, 0: @again, otherwise: @bad];")
    case,rows=dispatch(g[label],"$simp = move (($out as Some).0: native::mir_opt::Simplification); "
                       "$disc = discriminant($simp);",out=head["out"])
    if len(rows)!=len(RESULTS)+1 or rows[-1]!=head["bad"]:
        raise ValueError("unexpected Simplification dispatch")
    for (form,new),label in zip(RESULTS.items(),rows):
        args=[("dst",REG),("value","u64") if form=="Const" else ("src",REG)]
        if form in WIDTH:
            args.append(("imm",WIDTH[form]))
        bind="".join(f"${name} = copy (($simp as {form}).{pos}: {ty}); " for pos,(name,ty) in enumerate(args))
        init=", ".join(f"{name}: copy ${name}" for name,_ in args)
        data=match(g[label],bind+f"$i = native::mir::MInst::{new} {{ {init} }}; drop((*$inst))"+EDGE,
                   simp=case["simp"],inst=head["inst"])
        code="(*$inst) = move $i;"
        if form=="Const":
            row=match(g[data["next"]],code+" $m = &mut $known; $prev = "+MAP+"::insert(move $m, copy $dst, copy $value)"+EDGE,
                      known=head["known"],value=data["value"],dst=data["dst"],i=data["i"],inst=head["inst"])
            match(g[row["next"]],"goto -> @inner;",inner=inner)
        else:
            match(g[data["next"]],code+" goto -> @inner;",i=data["i"],inst=head["inst"],inner=inner)


def branches(g,site,item):
    first,rows=dispatch(g[site],item+" $disc = discriminant((*$inst));")
    numbers=[int(s) for s in re.findall(r"(\d+): bb\d+",g[site])]
    if sorted(set(numbers))!=numbers:
        raise ValueError("duplicate or unsorted discriminants")
    table={}
    for num,label in zip(numbers,rows):
        tag=re.search(r" as (\w+)\)\.\d+:",g[label])[1]
        if tag in table:
            raise ValueError("duplicate arm")
        table[tag]=(num,label)
    return first["inst"],table,rows[-1]


def driver(text,g):
    start=match(g["bb0"],"$s = sink_bitwise_and_masks(copy _1)"+CALL)["next"]
    start=match(g[start],"$shift = fold_immediate_shifts(copy _1)"+CALL)["next"]
    head={}
    for key in TABLES:
        data=match(g[start],f"${key} = <"+map_type(key).replace("::<","<")+" as std::default::Default>::default()"+
                   (CALL if key=="known" else EDGE))
        start=data["next"]
        head[key]=data[key]
    inner,done,site,row=traversal(g,start,"",False)
    inst,tags,miss=branches(g,site,row)
    if miss!=inner or set(tags)!={"LoadImm","AndImm","AndImm32","And","And32","BitNot"}:
        raise ValueError("unexpected algebraic definition scan")
    for tag,key in [("And","pair"),("And32","pair"),("AndImm","wide"),("AndImm32","small"),("LoadImm","known"),("BitNot","nots")]:
        last={"pair":REG,"wide":"u64","small":"u32","known":"u64","nots":REG}[key]
        cols=[("dst",0,REG)]+([("src",1,REG)] if key not in ("known","nots") else [])+[("v",1 if key in ("known","nots") else 2,last)]
        prefix=fields(tag,cols,False)
        label=tags[tag][1]
        info={"inst":inst}
        if key=="pair":
            label=step(g,label,prefix+"goto",info," -> @next;")
            prefix=""
        value="$y = copy (*$v); " if key in ("known","nots") else "$a = copy (*$src); $b = copy (*$v); $y = (move $a, move $b); "
        label=step(g,label,prefix+"$m = &mut $tab; $d = copy (*$dst); "+value+
                   "$old = "+map_type(key)+"::insert(move $m, move $d, move $y)",dict(info,tab=head[key]))
        match(g[label],"goto -> @inner;",inner=inner)
    clo=closure_type(text,NAME+"::{closure#0}")
    pre="$a = &$pair; $b = &$wide; $c = &$small; $subset = "+clo+" { and_operands: move $a, and_immediates: move $b, and_immediates32: move $c }; "
    prefix=g[done].split(" }; ",1)[0]+" }; "
    capture=match(prefix,pre,crates="@crates",**head)
    g=dict(g)
    g[done]=g[done].removeprefix(prefix)
    inner,stop,site,row=traversal(g,done,"",True)
    for key in reversed(TABLES):
        stop=step(g,stop,("_0 = const (); " if key=="nots" else "")+"drop($t)",{"t":head[key]},CALL if key=="known" else EDGE)
    match(g[stop],"return;")
    inst,arms,miss=branches(g,site,row)
    if set(arms)!=set(TAGS) or any(arms[k][0]!=v[0] for k,v in tags.items() if k!="LoadImm"):
        raise ValueError("unexpected algebraic arms")
    head.update(match(g[miss],NONE),inst=inst,subset=capture["subset"],miss=miss)
    branch=match(g[head["join"]],"$disc = discriminant($out); switchInt(move $disc) -> [1: @some, 0: @again, otherwise: @bad];",
                 out=head["out"],again=inner)
    match(g[branch["bad"]],"unreachable;")
    head["bad"]=branch["bad"]
    output(g,head,inner)
    return head,{k:v[1] for k,v in arms.items()}, {k:v[0] for k,v in (arms|tags).items()}


def helpers(text):
    g=blocks(text,"mir_opt::const32")
    clo=closure_type(text,"mir_opt::const32::{closure#0}")
    data={"crates":"@crates"}
    nxt=step(g,"bb0","$p = &_2; $v = "+GET+"(copy _1, copy $p)",data,CALL)
    nxt=step(g,nxt,f"_0 = Option::<&u64>::map::<u32, {clo}>(move $v, const ZeroSized: {clo})",data,CALL)
    match(g[nxt],"return;")
    match(blocks(text,"mir_opt::const32::{closure#0}")["bb0"],"$v = copy (*_2); _0 = copy $v as u32 (IntToInt); return;")
    g=blocks(text,"mir_opt::try_simplify_mul")
    pair=TABLES["pair"]
    data={"out":"_0"}
    nxt=step(g,"bb0","$a = (copy _2, copy _3); $b = (copy _3, copy _2); $arr = [move $a, move $b]; "
             f"$r = &$arr; $it = <&[{pair}; 2] as IntoIterator>::into_iter(move $r)",data,CALL)
    loop=step(g,nxt,"$cur = move $it;",data," goto -> @next;")
    nxt=step(g,loop,f"$p = &mut $cur; $item = <std::slice::Iter<'_, {pair}> as Iterator>::next(copy $p)",data,CALL)
    nxt=step(g,nxt,"$disc = discriminant($item); switchInt(move $disc)",data," -> [0: @none, 1: @next, otherwise: @bad];")
    data.update(match(g[data["none"]],NONE,out="_0"),loop=loop)
    match(g[data["bad"]],"unreachable;")
    match(g[data["join"]],"return;")
    nxt=step(g,nxt,pair_bind("item",REG,"x","y")+"$ptr = &$y; $opt = "+GET+"(copy _4, copy $ptr)",data,CALL)
    nxt=step(g,nxt,"$d = discriminant($opt); switchInt(move $d)",data," -> [1: @next, 0: @loop, otherwise: @bad];")
    nxt=step(g,nxt,UNPACK+"$z = Eq(copy $v, const 0_u64); switchInt(move $z)",data," -> [0: @next, otherwise: @zero];")
    nxt=step(g,nxt,"$one = Eq(copy $v, const 1_u64); switchInt(move $one)",data," -> [0: @next, otherwise: @mov];")
    nxt=step(g,nxt,"$pow = core::num::<impl u64>::is_power_of_two(copy $v)",data,CALL)
    nxt=step(g,nxt,"switchInt(move $pow)",data," -> [0: @loop, otherwise: @next];")
    nxt=step(g,nxt,"$count = core::num::<impl u64>::trailing_zeros(copy $v)",data,CALL)
    for label,pre,action in [(data["zero"],"","Const(copy _1, const 0_u64)"),(data["mov"],"","Mov(copy _1, copy $x)"),
                              (nxt,"$k = move $count as u8 (IntToInt); ","Shl(copy _1, copy $x, copy $k)")]:
        match(g[label],pre+"$simp = "+SIM+"::"+action+"; "+END,**data)


UNPACK="$raw = no_retag copy (($opt as Some).0: &u64); $v = copy (*$raw); "


def pair_bind(field,last,x,y):
    return "".join(f"$q{pos} = no_retag copy ((${field} as Some).0: &({REG}, {last})); "
                   f"${key} = copy ((*$q{pos}).{pos}: {ty}); " for pos,(key,ty) in enumerate(((x,REG),(y,last))))



def subset(text):
    name=NAME+"::{closure#0}"
    g=blocks(text,name)
    label="bb0"
    for idx,key in enumerate(("pair","wide","small")):
        sub=name+"::{closure#"+str(idx)+"}"
        clo=closure_type(text,sub)
        b={"crates":"@crates"}
        label=step(g,label,f"$tab = no_retag copy ((*_1).{idx}: &{full_table(key)}); $v = {get(key)}(copy $tab, copy _2)",b,CALL)
        dst="_0" if idx==2 else "$flag"
        label=step(g,label,"$p = &_3; $cmp = "+clo+" { value: move $p }; "+dst+
                   f" = Option::<&{TABLES[key]}>::is_some_and::<{clo}>(move $v, move $cmp)",b,CALL)
        if idx<2:
            branch=match(g[label],BRANCH,**b)
            label=branch["no"]
            ret=match(g[branch["yes"]],"_0 = const true; goto -> @end;")
            match(g[ret["end"]],"return;")
        arm=blocks(text,sub)
        cols=f"$x = &((*_2).0: {REG}); "+(f"$y = &((*_2).1: {REG}); " if idx==0 else "")
        test=f"$p = &$x; $v = no_retag copy (_1.0: &&{REG}); $flag = <&{REG} as PartialEq>::eq(move $p, copy $v)"
        if idx==0:
            b={}
            nxt=step(arm,"bb0",cols+test,b,CALL)
            cases=match(arm[nxt],BRANCH,**b)
            hit=match(arm[cases["yes"]],"_0 = const true; goto -> @end;")
            match(arm[hit["end"]],"return;")
            nxt=step(arm,cases["no"],test.replace("$x","$y").replace("$flag","_0"),{"y":b["y"]},CALL)
        else:
            nxt=step(arm,"bb0",cols+test.replace("$flag","_0"),{},CALL)
        match(arm[nxt],"return;")
    match(g[label],"return;")


def literal(text,index,width):
    body=blocks(text,NAME+f"::promoted[{index}]",const=True)["bb0"]
    high=f"core::num::<impl u{width}>::MAX"
    token=high if high in body else "%k"
    expected=(f"$v = const {token}; $r = &$v; $p = &(*$r); $s = Option::<&u64>::Some(move $p); "
              if width==64 else f"$s = Option::<u32>::Some(const {token}); ")
    value=match(body,expected+"_0 = &$s; return;")
    if token==high:
        return 2**width-1
    return int(re.fullmatch(rf"(\d+)_u{width}",value["k"])[1])


COPY="$d = copy (*$dst); $x = copy (*$src); $simp = "+SIM+"::%mode(move $d, move $x); "+END
ZERO="$d = copy (*$dst); $simp = "+SIM+"::Const(move $d, const 0_u64); "+END
GOT="$m = &$known; $key = &(*$src); $opt = "+GET+"(move $m, move $key)"
NARROW="$m = &$known; $key = copy (*$src); $opt = mir_opt::const32(copy $m, move $key)"


def merge_masks(text,g,head,label,small):
    first,other,ty,suffix,offset=(("small","wide","u32","32",4) if small else ("wide","small","u64","",2))
    pair=TABLES[first]
    p=PathReader(g)
    p.bound.update(head,crates="@crates")
    p.label=label
    for i,src in enumerate(("lhs","rhs")):
        name=NAME+"::{closure#"+str(offset+i)+"}"
        clo=closure_type(text,name)
        fallback(text,name,other,first)
        field="and_immediates" if small else "and_immediates32"
        p.call(f"$_a = &${first}; $_b = &(*${src}); $raw{i} = "+get(first)+"(move $_a, move $_b)")
        p.call(f"$old{i} = Option::<&{pair}>::copied(move $raw{i})")
        p.call(f"$_c = &${other}; $_d = &(*${src}); $_f = {clo} {{ {field}: move $_c, {src}: move $_d }}; "
               f"$opt{i} = Option::<{pair}>::or_else::<{clo}>(move $old{i}, move $_f)")
    test="$both = (move $opt0, move $opt1); "
    unpack=""
    for i in range(2):
        slot=f"($both.{i}: std::option::Option<{pair}>)"
        p.block(test+f"$_d = discriminant({slot}); switchInt(move $_d) -> [1: @_next, 0: @skip, otherwise: @bad];")
        test=""
        unpack+=f"$x{i} = copy ((({slot} as Some).0: {pair}).0: {REG}); $k{i} = copy ((({slot} as Some).0: {pair}).1: {ty}); "
    p.call(unpack+f"$_a = &$x0; $_b = &$x1; $same = <{REG} as PartialEq>::eq(move $_a, move $_b)")
    p.branch("skip",flag="same")
    p.branch("masked",prefix=f"$v = %combine(copy $k0, copy $k1); $full = Eq(copy $v, const core::num::<impl {ty}>::MAX); ",flag="full")
    end=END.replace("$simp","$_simp")
    dst="$_d = copy (*$dst); "
    p.block(dst+f"$_simp = {SIM}::Mov{suffix}(move $_d, copy $x0); "+end)
    p.at("skip").block(NONE)
    p.at("masked")
    if small:
        p.block(dst+"$_simp = "+SIM+"::AndImm32(move $_d, copy $x0, copy $v); "+end)
    else:
        p.call("$lim = <u64 as From<u32>>::from(const core::num::<impl u32>::MAX)")
        p.branch("large",prefix="$le = Le(copy $v, move $lim); ",flag="le")
        p.block(dst+"$_lo = copy $v as u32 (IntToInt); $_simp = "+SIM+"::AndImm32(move $_d, copy $x0, move $_lo); "+end)
        p.at("large").call("$fits = immediates::and_imm_ok(copy $v)").branch("reject",flag="fits")
        p.block(dst+"$_simp = "+SIM+"::AndImm(move $_d, copy $x0, copy $v); "+end)
        p.at("reject").block(NONE)
    return {"BitOr":"|","BitAnd":"&"}[p.bound["combine"]]


def binary(text,g,head,label,tag,merges):
    prefix=fields(tag,[("dst",0,REG),("lhs",1,REG),("rhs",2,REG)])
    if tag=="Mul":
        data=match(g[label],prefix+"$d = copy (*$dst); $x = copy (*$lhs); $y = copy (*$rhs); $m = &$known; "
                   "$out = mir_opt::try_simplify_mul(move $d, move $x, move $y, copy $m)"+EDGE,**head)
        match(g[data["next"]],"goto -> @join;",**head)
        return
    if tag in SHIFT:
        data=match(g[label],prefix+"goto -> @next;",**head)
        label=data.pop("next")
        head={**head,**data}
        prefix=""
    clo=closure_type(text,NAME+"::{closure#0}")
    tests=[]
    seen=set()
    while "::None;" not in g[label]:
        if label in seen:
            raise ValueError("cycle in algebraic guard")
        seen.add(label)
        if tag in ("Or","Or32") and tests and tests[-1][0]==("same",):
            merges[tag]=merge_masks(text,g,head,label,tag=="Or32")
            return tests
        data=dict(head,crates="@crates")
        if " as PartialEq>::eq" in g[label]:
            label=step(g,label,f"$l = &$lhs; $r = &$rhs; $flag = <&mut {REG} as PartialEq>::eq(move $l, move $r)",data)
            key=("same",)
        elif " as Fn<" in g[label]:
            label=step(g,label,"$s = &$subset; $l = &(*$a); $r = &(*$b); $pairArg = (move $l, move $r); "
                       f"$flag = <{clo} as Fn<(&{REG}, &{REG})>>::call(move $s, move $pairArg)",data)
            key=("subset",data["a"],data["b"])
        else:
            small="mir_opt::const32" in g[label]
            label=step(g,label,prefix+(NARROW if small else GOT),data)
            head=dict(head,**{k:data[k] for k in ("dst","lhs","rhs")})
            ty="u32" if small else "&u64"
            label=step(g,label,"$p = &$opt; $lim = const native::mir_opt::"+NAME+
                       "::promoted[%idx]; $flag = <Option<"+ty+"> as PartialEq>::eq(move $p, move $lim)",data)
            width=32 if small else 64
            key=(width,data["src"],literal(text,data["idx"],width))
        names={head[k]:k for k in ("lhs","rhs")}
        prefix=""
        branch=match(g[label],BRANCH,**data)
        label=branch["no"]
        case=g[branch["yes"]]
        if "::Const(" in case:
            match(case,ZERO,**head)
            action="zero"
        else:
            target=match(case,COPY,**head)
            if target["mode"] not in ("Mov","Mov32"):
                raise ValueError("unexpected copy")
            action=(target["mode"],names[target["src"]])
        tests.append((tuple(names.get(x,x) for x in key),action))
    match(g[label],NONE,**head)
    return tests


def imm_fields(tag):
    return fields(tag,[("dst",0,REG),("src",1,REG),("imm",2,WIDTH[tag])])


def branch_zero(g,label,data,mode):
    # typed_rules.identities checks the first equality and carries its
    # literal to Lean. Follow both successors with the same operands.
    tag = "AndImm" + mode
    ty = WIDTH[tag]
    maximum = f"core::num::<impl {ty}>::MAX"
    test = g[label].replace("const " + maximum, "const MAX_" + ty)
    branch = match(test, imm_fields(tag) + "$v = copy (*$imm); "
                   "$flag = Eq(move $v, const %literal); " + BRANCH, **data)
    if not re.fullmatch(r"(?:MAX|[0-9]+)_" + ty, branch["literal"]):
        raise ValueError(f"unexpected {tag} guard")
    data.update({k:branch[k] for k in ("dst","src","imm")})
    match(g[branch["yes"]],COPY,mode="Mov"+mode,**data)
    branch = match(g[branch["no"]], "$v = copy (*$imm); $flag = Eq(move $v, const 0_"
                   + ty + "); " + BRANCH, **data)
    match(g[branch["yes"]],ZERO,**data)
    return branch["no"]


def chain(g,head,label,tag):
    data=dict(head)
    mode=tag.removeprefix("AndImm")
    label=branch_zero(g,label,data,mode)
    for prior in (mode,"" if mode else "32"):
        key="small" if prior else "wide"
        t="u"+(prior or "64")
        result=mode or prior
        ty="u"+(result or "64")
        info=dict(data,table=head[key])
        label=step(g,label,"$m = &$table; $key = &(*$src); $opt = "+get(key)+"(move $m, move $key)",info)
        label=step(g,label,"$d = discriminant($opt); switchInt(move $d)",info," -> [1: @some, 0: @next, otherwise: @bad];")
        both=pair_bind("opt",t,"original","prev")
        if mode and not prior:
            both+="$l = copy $prev as u32 (IntToInt); "
        if prior and not mode:
            both+="$wideImm = copy (*$imm); $r = move $wideImm as u32 (IntToInt); "
        else:
            both+="$r = copy (*$imm); "
        left="move $l" if mode and not prior else "copy $prev"
        branch=match(g[info["some"]],both+f"$joined = BitAnd({left}, move $r); $flag = Eq(copy $joined, const 0_{ty}); "+BRANCH,**info)
        match(g[branch["yes"]],ZERO,**head,dst=data["dst"])
        data2=dict(data,original=branch["original"],joined=branch["joined"])
        top=match(g[branch["no"]],f"$flag = Eq(copy $joined, const core::num::<impl {ty}>::MAX); "+BRANCH,**data2)
        common="$d = copy (*$dst); $simp = "+SIM+"::"
        match(g[top["yes"]],common+"Mov"+result+"(move $d, copy $original); "+END,**data2)
        match(g[top["no"]],common+"AndImm"+result+"(move $d, copy $original, copy $joined); "+END,**data2)
    match(g[label],NONE,**data)


def or_imm(text,g,head,label):
    name=NAME+"::{closure#6}"
    clo=closure_type(text,name)
    test=match(blocks(text,name)["bb0"],"$p = &((*_2).1: u64); $l = copy (*$p); $q = no_retag copy (_1.0: &u64); "
               "$r = copy (*$q); $v = BitOr(move $l, move $r); _0 = %cmp(move $v, const core::num::<impl u64>::MAX); return;")
    branch=match(g[label],imm_fields("OrImm")+"$v = copy (*$imm); $flag = Eq(move $v, const 0_u64); "+BRANCH,**head)
    info=dict(head,**{k:branch[k] for k in ("dst","src","imm")},crates="@crates")
    match(g[branch["yes"]],COPY,**info,mode="Mov")
    label=step(g,branch["no"],"$m = &$wide; $k = &(*$src); $v = "+get("wide")+"(move $m, move $k)",info)
    label=step(g,label,"$i = &(*$imm); $c = "+clo+" { imm: move $i }; "
               f"$flag = Option::<&{TABLES['wide']}>::is_some_and::<{clo}>(move $v, move $c)",info)
    arm=match(g[label],BRANCH,**info)
    match(g[arm["no"]],NONE,**info)
    table=map_type("wide").replace("::<","<")
    yes=step(g,arm["yes"],f"$a = &$wide; $b = &(*$src); $tuple = <{table} as Index<&{REG}>>::index(move $a, move $b)",info)
    match(g[yes],f"$orig = copy ((*$tuple).0: {REG}); $d = copy (*$dst); $mask = copy (*$imm); "
          "$simp = "+SIM+"::OrImm(move $d, copy $orig, move $mask); "+END,**info)
    return OPS[test["cmp"]]


def unary(g,head,label,tag):
    positions=["dst","src"]+(["y","n"] if tag=="Select" else [])
    pre=fields(tag,[(k,i,REG) for i,k in enumerate(positions)])
    info=dict(head)
    if tag.endswith("Imm"):
        label=step(g,label,f"switchInt(copy (((*$inst) as {tag}).2: u8))",info," -> [0: @next, otherwise: @miss];")
        label=step(g,label,pre+"goto",info," -> @next;")
        match(g[label],COPY,**info,mode="Mov")
        return
    label=step(g,label,pre+GOT,info)
    yes=step(g,label,"$disc = discriminant($opt); switchInt(move $disc)",info," -> [1: @next, 0: @none, otherwise: @bad];")
    if tag=="BitNot":
        miss=step(g,info["none"],"$m2 = &$nots; $key2 = &(*$src); $n = "+get("nots")+"(move $m2, move $key2)",info)
        orig=step(g,miss,"$disc2 = discriminant($n); switchInt(move $disc2)",info," -> [1: @next, 0: @miss2, otherwise: @bad];")
        match(g[orig],f"$ref2 = no_retag copy (($n as Some).0: &{REG}); $a2 = copy (*$ref2); "
              "$d2 = copy (*$dst); $simp = "+SIM+"::Mov(move $d2, copy $a2); "+END,**info)
        match(g[info["miss2"]],NONE,**info)
    else:
        match(g[info["none"]],NONE,**info)
    if tag=="Select":
        hit=match(g[yes],UNPACK+"$flag = %cmp(copy $v, const 0_u64); "+BRANCH,**info)
        for k,role in (("yes","y"),("no","n")):
            match(g[hit[k]],COPY,**dict(info,src=info[role],mode="Mov"))
        return OPS[hit["cmp"]]
    pre=UNPACK+"$d = copy (*$dst); "
    if tag=="Neg":
        yes=step(g,yes,pre+"$value = core::num::<impl u64>::wrapping_neg(copy $v)",info)
        pre=""
    if tag=="BitNot":
        pre+="$value = Not(copy $v); "
    val="copy $v" if tag=="Mov" else "move $value"
    match(g[yes],pre+"$simp = "+SIM+"::Const(move $d, "+val+"); "+END,**info)


def check_bytes(text):
    name = declaration(text, r"fn (native::mir::<impl at [^>]+>::bytes)\(_1: native::mir::OpSize\) -> u32 \{",
                       "OpSize::bytes")
    g=blocks(text,name)
    arms=match(g["bb0"],"$d = discriminant(_1); switchInt(move $d) -> [0: @a, 1: @b, 2: @c, 3: @d64, otherwise: @bad];")
    match(g[arms["bad"]],"unreachable;")
    for key,n in zip(("a","b","c","d64"),(1,2,4,8)):
        end=match(g[arms[key]],f"_0 = const {n}_u32; goto -> @ret;")
        match(g[end["ret"]],"return;")


def store(text,g,head,label,tag):
    pos=2+int(tag=="StoreIndexed")
    b=dict(head,crates="@crates")
    label=step(g,label,fields(tag,[("src",pos,REG),("size",pos+1,"native::mir::OpSize")])+"goto",b," -> @next;")
    label=step(g,label,"$w = copy (*$size); $bytes = native::mir::OpSize::bytes(move $w)",b)
    suffix=" -> [success: @next, unwind: @cleanup];"
    for dst,op,l,r,symbol,pre in (("p","Mul","copy $bytes","const 8_u32","*",""),
                               ("s","Sub","const 64_u32","copy $bits","-","$bits = move ($p.0: u32); ")):
        expr=f"{l}, {r}"
        label=step(g,label,pre+f"${dst} = {op}WithOverflow({expr}); assert(!move (${dst}.1: bool), "+
                   '"attempt to compute `{} '+symbol+' {}`, which would overflow", '+expr.replace("copy","move")+")",b,suffix)
    label=step(g,label,'$shift = move ($s.0: u32); $in = Lt(copy $shift, const 64_u32); assert(move $in, '
               '"attempt to shift right by `{}`, which would overflow", copy $shift)',b,suffix)
    label=step(g,label,"$stored = Shr(const core::num::<impl u64>::MAX, move $shift); "
               "$m = &$wide; $pSrc = &(*$src); $v = "+get("wide")+"(move $m, move $pSrc)",b)
    label=step(g,label,f"$old = Option::<&{TABLES['wide']}>::copied(move $v)",b)
    name=NAME+"::{closure#1}"
    clo=closure_type(text,name)
    label=step(g,label,"$n = &$small; $sSrc = &(*$src); $c = "+clo+" { and_immediates32: move $n, src: move $sSrc }; "
               f"$opt = Option::<{TABLES['wide']}>::or_else::<{clo}>(move $old, move $c)",b)
    label=step(g,label,"$d = discriminant($opt); switchInt(move $d)",b," -> [1: @next, 0: @none, otherwise: @bad];")
    tup="(($opt as Some).0: "+TABLES["wide"]+")"
    hit=match(g[label],f"$x = copy ({tup}.0: {REG}); $mask = copy ({tup}.1: u64); "
              "$low = BitAnd(copy $mask, copy $stored); $flag = %cmp(move $low, copy $stored); "+BRANCH,**b,no=b["none"])
    match(g[hit["yes"]],"(*$src) = copy $x; goto -> @none;",x=hit["x"],**b)
    match(g[b["none"]],NONE,**b)
    fallback(text,name,"small","wide")
    return OPS[hit["cmp"]]


def fallback(text,name,other,first):
    alt=blocks(text,name)
    inner=name+"::{closure#0}"
    clo=closure_type(text,inner)
    data={"crates":"@crates"}
    nxt=step(alt,"bb0",f"$tab = no_retag copy (_1.0: &{full_table(other)}); $src = no_retag copy (_1.1: &{REG}); "
             "$v = "+get(other)+"(copy $tab, copy $src)",data,CALL)
    nxt=step(alt,nxt,f"_0 = Option::<&{TABLES[other]}>::map::<{TABLES[first]}, {clo}>(move $v, const ZeroSized: {clo})",data,CALL)
    match(alt[nxt],"return;")
    inner=blocks(text,inner)
    data={}
    start=f"$v = copy ((*_2).0: {REG}); $k = copy ((*_2).1: "
    end="_0 = (copy $v, move $w); return;"
    if first=="wide":
        nxt=step(inner,"bb0",start+"u32); $w = <u64 as From<u32>>::from(copy $k)",data,CALL)
        match(inner[nxt],end,**data)
    else:
        match(inner["bb0"],start+"u64); $w = copy $k as u32 (IntToInt); "+end)


def from_mir(text):
    helpers(text)
    subset(text)
    check_bytes(text)
    g=blocks(text,NAME)
    head,arms,tags=driver(text,g)
    ops,merges={},{}
    for tag,label in arms.items():
        if tag in BOTH:
            tests=binary(text,g,head,label,tag,merges)
            if tests is not None:
                ops[tag]=tests
        elif tag in ("AndImm","AndImm32"):
            chain(g,head,label,tag)
        elif tag=="OrImm":
            or_op=or_imm(text,g,head,label)
        elif tag in ("Store","StoreIndexed"):
            continue
        else:
            result=unary(g,head,label,tag)
            if tag=="Select":
                pick=result
    cmp,={store(text,g,head,arms[tag],tag) for tag in ("Store","StoreIndexed")}
    return tags,ops,cmp,or_op,pick,merges


def emit(data):
    tags,ops,stored,restore,pick,merges=data
    def test(cond):
        k,*args=cond
        if k=="same":
            return "lhs = rhs"
        if k=="subset":
            return "subset "+" ".join(args)
        src,n=args
        arg=f"u {src}" if k==64 else f"(u {src}).map (BitVec.setWidth 32)"
        return f"{arg} = some {n}"

    def action(result):
        if result=="zero":
            return ".literal 0"
        mode,src=result
        return ".immediate .x86 "+src+" ."+mode.lower()

    def branch(tag):
        op=opcode(tag)
        if tag=="Mul":
            return "  | .wide .mul => algProduct (u rhs) lhs (algProduct (u lhs) rhs (.binary (.wide .mul) lhs rhs))"
        lines=[f"  | {op} =>"]
        for cond,result in ops[tag]:
            lines.append(f"    if {test(cond)} then {action(result)} else")
        lines.append(f"    .binary ({op}) lhs rhs")
        return "\n".join(lines)

    order=", ".join(f"{k}={tags[k]}" for k in sorted(tags))
    rows="\n".join(map(branch,BOTH))
    return f"""
namespace Optimizer.Projected
open Mir Mir.Arithmetic MirDce

-- MInst discriminants checked against the enum: {order}
def algProduct (k : Option Word) (x : Mir.Reg) (fallback : Expr) : Expr :=
  match k with
  | some v =>
    if v = 0 then .literal 0 else if v = 1 then .immediate .x86 x .mov
    else if power v.toNat then .immediate .x86 x (.shlImm (v.ctz.setWidth 8)) else fallback
  | none => fallback

def algBinary (u : Mir.Reg → Option Word) (subset : Mir.Reg → Mir.Reg → Bool)
    (lhs rhs : Mir.Reg) : Binary → Expr
{rows}

inductive AndMask where
  | wide (k : Word)
  | small (k : BitVec 32)
  deriving DecidableEq

def AndMask.value : AndMask → Word
  | .wide k => k
  | .small k => k.setWidth 64

def algOrMask (fits : Word → Bool) (small : Bool) (x : Mir.Reg)
    (k l : Word) (fallback : Expr) : Expr :=
  if small then
    let joined := k.setWidth 32 {merges["Or32"]*3} l.setWidth 32
    if joined = 0xffffffff then .immediate .x86 x .mov32
    else .immediate .x86 x (.andImm32 joined)
  else
    let joined := k {merges["Or"]*3} l
    if joined = 0xffffffffffffffff then .immediate .x86 x .mov
    else if joined.toNat ≤ 4294967295 then .immediate .x86 x (.andImm32 (joined.setWidth 32))
    else if fits joined then .immediate .x86 x (.andImm joined)
    else fallback

def algMerge (fits : Word → Bool) (op : Binary) (x y : Mir.Reg)
    (a b : Option (Mir.Reg × AndMask)) (e : Expr) : Expr :=
  if e = .binary op x y then
    match a, b with
    | some (u,k), some (v,l) =>
      if u = v then
        match op with
        | .wide .or => algOrMask fits false u k.value l.value e
        | .narrow .or => algOrMask fits true u k.value l.value e
        | _ => e
      else e
    | _, _ => e
  else e

def AndMask.combine : AndMask → AndMask → AndMask
  | .wide a, .wide b => .wide (a &&& b)
  | .wide a, .small b => .small (a.setWidth 32 &&& b)
  | .small a, .wide b => .small (a &&& b.setWidth 32)
  | .small a, .small b => .small (a &&& b)

def algJoined (x : Mir.Reg) : AndMask → Expr
  | .wide k =>
    if k = 0 then .literal 0 else if k = 0xffffffffffffffff then .immediate .x86 x .mov
    else .immediate .x86 x (.andImm k)
  | .small k =>
    if k = 0 then .literal 0 else if k = 0xffffffff then .immediate .x86 x .mov32
    else .immediate .x86 x (.andImm32 k)

def algAnd (x : Mir.Reg) (old : Option (Mir.Reg × AndMask)) : AndMask → Expr
  | .wide k =>
    if k = 0xffffffffffffffff then .immediate .x86 x .mov else if k = 0 then .literal 0
    else match old with
      | some (a,v) => algJoined a (v.combine (.wide k))
      | none => .immediate .x86 x (.andImm k)
  | .small k =>
    if k = 0xffffffff then .immediate .x86 x .mov32 else if k = 0 then .literal 0
    else match old with
      | some (a,v) => algJoined a (v.combine (.small k))
      | none => .immediate .x86 x (.andImm32 k)

def algOr (x : Mir.Reg) (old : Option (Mir.Reg × AndMask)) (k : Word) : Expr :=
  if k = 0 then .immediate .x86 x .mov
  else match old with
    | some (a,.wide v) =>
      if v ||| k {LEAN[restore]} 0xffffffffffffffff then .immediate .x86 a (.orImm k)
      else .immediate .x86 x (.orImm k)
    | _ => .immediate .x86 x (.orImm k)

def algStore (x : Mir.Reg) (old : Option (Mir.Reg × AndMask)) (bits : Nat) : Mir.Reg :=
  let stored := (BitVec.allOnes 64) >>> (64 - bits)
  match old with
  | some (a,k) => if k.value &&& stored {LEAN[stored]} stored then a else x
  | none => x

def algSelect (c y n : Mir.Reg) (v : Option Word) : Expr :=
  match v with
  | none => .select c y n
  | some k => if k {LEAN[pick]} 0 then .immediate .x86 y .mov else .immediate .x86 n .mov

def algUnary (inv : Bool) (x : Mir.Reg) (v : Option Word) (prev : Option Expr) : Expr :=
  match v with
  | none =>
    match inv, prev with
    | true, some (.unary true a) => .immediate .x86 a .mov
    | _, _ => .unary inv x
  | some k => .literal (if inv then ~~~k else -k)

def algMove (x : Mir.Reg) (v : Option Word) : Expr :=
  match v with
  | none => .immediate .x86 x .mov
  | some k => .literal k

theorem alg_add32 (u : Mir.Reg → Option Word) (sub : Mir.Reg → Mir.Reg → Bool) (x y : Mir.Reg) :
    algBinary u sub x y (.narrow .add) =
      if (u y).map (BitVec.setWidth 32) = some 0 then .immediate .x86 x .mov32 else
      if (u x).map (BitVec.setWidth 32) = some 0 then .immediate .x86 y .mov32 else
      .binary (.narrow .add) x y := by rfl

theorem alg_store (x a : Mir.Reg) (k : AndMask) (n : Nat) :
    algStore x (some (a,k)) n =
      let low := (BitVec.allOnes 64) >>> (64-n)
      if k.value &&& low = low then a else x := by rfl

theorem alg_restore (x a : Mir.Reg) (v k : Word) :
    algOr x (some (a,.wide v)) k =
      if k = 0 then .immediate .x86 x .mov
      else if v ||| k = 0xffffffffffffffff then .immediate .x86 a (.orImm k)
      else .immediate .x86 x (.orImm k) := by rfl

theorem alg_select (c y n : Mir.Reg) (k : Word) :
    algSelect c y n (some k) =
      if k ≠ 0 then .immediate .x86 y .mov else .immediate .x86 n .mov := by rfl

theorem alg_masks (fits : Word → Bool) (x : Mir.Reg) (k l : Word) (e : Expr) :
    algOrMask fits false x k l e =
      let joined := k ||| l
      if joined = 0xffffffffffffffff then .immediate .x86 x .mov
      else if joined.toNat ≤ 4294967295 then .immediate .x86 x (.andImm32 (joined.setWidth 32))
      else if fits joined then .immediate .x86 x (.andImm joined)
      else e := by rfl

theorem alg_masks32 (fits : Word → Bool) (x : Mir.Reg) (k l : Word) (e : Expr) :
    algOrMask fits true x k l e =
      let joined := k.setWidth 32 ||| l.setWidth 32
      if joined = 0xffffffff then .immediate .x86 x .mov32
      else .immediate .x86 x (.andImm32 joined) := by rfl

#print axioms alg_masks
#print axioms alg_masks32
#print axioms alg_add32
#print axioms alg_store
#print axioms alg_restore
#print axioms alg_select
end Optimizer.Projected
"""
