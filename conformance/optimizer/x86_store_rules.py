"""x86-64 register-to-immediate stores and single-use load/update/store chains."""

from arithmetic_rules import OPS, LEAN
from dce_rules import BRANCH, CALL, EDGE
from typed_rules import PathReader, blocks, closure_type, find, match, unique
from x86_index_rules import MAP, REG

NAME = "fold_direct_immediate_stores"
SIZE = "native::mir::OpSize"
BASE = "native::mir::BaseReg"
COUNTS = "&std::collections::HashMap<native::mir::VReg, usize, std::hash::BuildHasherDefault<fxhash::FxHasher>>"


def from_source(function, one, path, immediates):
    one(r"enumOpSize\{S8,S16,S32,S64,\}", "".join(path.with_name("mir.rs").read_text().split()))
    check = one(
        r"^pub\(super\)fnsign_extended_i32\(value:u64\)->Option<i32>\{letimm=valueasi32;"
        r"\(\(immasi64asu64\)(==|!=)value\)\.then_some\(imm\)\}$", function(immediates,"sign_extended_i32"))
    body = function(path, NAME, messages=("counted store source",))
    a, b = body.split("letmutfolded=0usize;")
    stores = one(
        r"^pub\(crate\)fnfold_direct_immediate_stores\(func:&mutMFunction\)->usize\{"
        r"letmutuse_counts=HashMap::<VReg,usize>::default\(\);letmutconstants=HashMap::<VReg,u64>::default\(\);"
        r"forblockin&func\.blocks\{forphiin&block\.phis\{for\(_,source\)in&phi\.sources\{"
        r"\*use_counts\.entry\(\*source\)\.or_default\(\)\+=1;\}\}forinstin&block\.insts\{"
        r"forsourceininst\.uses\(\)\{\*use_counts\.entry\(source\)\.or_default\(\)\+=1;\}"
        r"ifletMInst::LoadImm\{dst,value\}=inst\{constants\.insert\(\*dst,\*value\);\}\}\}"
        r"letmutfolded_constants=0usize;forblockin&mutfunc\.blocks\{forinstin&mutblock\.insts\{"
        r"letMInst::Store\{base,offset,src,size,\}=\*instelse\{continue;\};"
        r"letSome\(&value\)=constants\.get\(&src\)else\{continue;\};letimm=matchsize\{"
        r"OpSize::S8=>value&u64::from\(u(\d+)::MAX\),OpSize::S16=>value&u64::from\(u(\d+)::MAX\),"
        r"OpSize::S32=>value&u64::from\(u(\d+)::MAX\),OpSize::S64=>\{"
        r"ifsign_extended_i32\(value\)\.is_none\(\)\{continue;\}value\}\};"
        r"\*inst=MInst::StoreImm\{base,offset,size,imm,\};"
        r'\*use_counts\.get_mut\(&src\)\.expect\("countedstoresource"\)-=(\d+);folded_constants\+=1;\}\}'
        r"iffolded_constants>0\{forblockin&mutfunc\.blocks\{block\.insts\.retain\(\|inst\|\{"
        r"!matches!\(inst,MInst::LoadImm\{dst,\.\.\}ifuse_counts\.get\(dst\)\.copied\(\)"
        r"\.unwrap_or\(0\)(==|!=)0\)\}\);\}\}$", a)
    # The immediate update may have non-adjacent definitions. Match the
    # direct-memory part separately from the register OR-chain matcher.
    stored, *rest = one(
        r"forstore_idxin0\.\.len\{letMInst::Store\{base:store_base,offset:store_offset,src:stored,size:store_size,\}"
        r"=block\.insts\[store_idx\]else\{continue;\};"
        r"ifuse_counts\.get\(&stored\)\.copied\(\)!=Some\((\d+)\)\{continue;\}"
        r"letSome\(&update_idx\)=def_idx\.get\(&stored\)else\{continue;\};"
        r"ifdeleted\[update_idx\]\|\|update_idx>=store_idx\{continue;\}"
        r"letimm_info=matchblock\.insts\[update_idx\]\{"
        r"MInst::AndImm\{dst,src,imm\}ifdst==stored=>Some\(\(src,imm,(\w+),(\w+)\)\),"
        r"MInst::AndImm32\{dst,src,imm\}ifdst==stored=>\{Some\(\(src,u64::from\(imm\),(\w+),(\w+)\)\)\}"
        r"MInst::OrImm\{dst,src,imm\}ifdst==stored=>Some\(\(src,imm,(\w+),(\w+)\)\),_=>None,\};"
        r"ifletSome\(\(loaded,immediate,is_or,word32\)\)=imm_info\{"
        r"ifuse_counts\.get\(&loaded\)\.copied\(\)==Some\((\d+)\)&&letSome\(&load_idx\)=def_idx\.get\(&loaded\)"
        r"&&!deleted\[load_idx\]&&load_idx<update_idx&&matches!\(block\.insts\[load_idx\],"
        r"MInst::Load\{dst,base,offset,size,\}ifdst==loaded&&base==store_base&&offset==store_offset"
        r"&&size==store_size\)&&!has_intervening_slot_write\(&block\.insts,&deleted,&write_indices,load_idx,"
        r"store_idx,store_base,store_offset,store_size,\)\{letwidth_mask=matchstore_size\{"
        r"OpSize::S8=>u64::from\(u(\d+)::MAX\),OpSize::S16=>u64::from\(u(\d+)::MAX\),"
        r"OpSize::S32=>u64::from\(u(\d+)::MAX\),OpSize::S64=>u64::MAX,\};"
        r"letimmediate=immediate&width_mask;letencodable=store_size!=OpSize::S(\d+)\|\|"
        r"ifword32\{immediate([<>]=?)i32::MAXasu64\}else\{sign_extended_i32\(immediate\)\.is_some\(\)\};"
        r"ifencodable\{deleted\[load_idx\]=true;deleted\[update_idx\]=true;block\.insts\[store_idx\]=ifis_or\{"
        r"MInst::(Or|And)StoreImm\{base:store_base,offset:store_offset,size:store_size,imm:immediate,\}\}"
        r"else\{MInst::(Or|And)StoreImm\{base:store_base,offset:store_offset,size:store_size,imm:immediate,\}\};"
        r"block_folded\+=1;\}\}continue;\}", b)
    return check, stores, (rest[6], stored, *rest[:6], *rest[7:])


def extends(text):
    g = blocks(text, "immediates::sign_extended_i32")
    v = match(g["bb0"], "$d = copy _1 as i32 (IntToInt); $x = copy $d as i64 (IntToInt); "
              "$w = move $x as u64 (IntToInt); $flag = %op(move $w, copy _1); "
              "_0 = core::bool::<impl bool>::then_some::<i32>(move $flag, copy $d)" + CALL)
    match(g[v["next"]], "return;")
    return OPS[v["op"]]


def masks(g, labels, value=None):
    join = {}
    sizes = []
    for i in (8, 16, 32):
        cast = match(g[labels["s"+str(i)]], "$w = <u64 as From<%ty>>::from(const core::num::<impl %ty>::MAX)" +
                     (EDGE if value else CALL), **({} if value else join))
        sizes.append(cast["ty"].removeprefix("u"))
        if value:
            join.update(match(g[cast["next"]], "$mask = BitAnd(copy $val, move $w); goto -> @next;",
                              val=value,w=cast["w"],**join))
        else:
            join.update({k: cast[k] for k in ("w","next") if k in cast})
    return tuple(sizes), join


def keep(text):
    g = blocks(text, NAME + "::{closure#0}")
    arm = match(g["bb0"], "$d = discriminant((*_2)); switchInt(move $d) -> [5: @load, otherwise: @keep];")
    use = match(g[arm["load"]], f"$d = &(((*_2) as LoadImm).0: {REG}); $p = &$d; "
                f"$t = no_retag copy ((*_1).0: {COUNTS}); $q = no_retag copy (*$p); "
                "$v = " + MAP % "usize" + f"get::<{REG}>(copy $t, copy $q)" + CALL)
    pair = match(g[use["next"]], "$q = Option::<&usize>::copied(move $v)" + CALL, v=use["v"])
    n = match(g[pair["next"]], "$n = Option::<usize>::unwrap_or(move $q, const 0_usize)" + CALL,q=pair["q"])
    reject = match(g[n["next"]], "$flag = %op(move $n, const 0_usize); " + BRANCH, no=arm["keep"], n=n["n"])
    end = match(g[arm["keep"]], "$x = const false; goto -> @end;")
    match(g[reject["yes"]], "$x = const true; goto -> @end;", **end)
    match(g[end["end"]], "_0 = Not(move $x); return;", **end)
    return OPS[reject["op"]]


SIZES = "[0: @s8, 1: @s16, 2: @s32, 3: @s64, otherwise: @bad];"


def constant_store(text, g):
    table = match(find(g, " as LoadImm).1:"), f"$d = &(((*$i) as LoadImm).0: {REG}); "
                  "$v = &(((*$i) as LoadImm).1: u64); $p = &mut $t; $x = copy (*$d); $k = copy (*$v); "
                  "$opt = " + MAP % "u64" + "insert(move $p, move $x, move $k)" + EDGE)
    get = match(find({k: v for k,v in g.items() if MAP % "u64" in v}, " as Store).2:"), f"$b = copy (((*$i) as Store).0: {BASE}); "
                f"$off = copy (((*$i) as Store).1: i32); $src = copy (((*$i) as Store).2: {REG}); "
                f"$size = copy (((*$i) as Store).3: {SIZE}); $p = &$t; $q = &$src; $opt = " +
                MAP % "u64" + f"get::<{REG}>(move $p, copy $q)" + EDGE, t=table["t"])
    arm = match(g[get["next"]], "$d = discriminant($opt); switchInt(move $d) -> "
                "[1: @ok, 0: @skip, otherwise: @bad];", opt=get["opt"])
    tag = match(g[arm["ok"]], "$p = no_retag copy (($opt as Some).0: &u64); $v = copy (*$p); "
                "$d = discriminant($size); switchInt(move $d) -> " + SIZES, size=get["size"],opt=get["opt"])
    sizes, join = masks(g, tag, tag["v"])
    narrow = match(g[tag["s64"]], "$cast = immediates::sign_extended_i32(copy $v)" + EDGE,v=tag["v"])
    none = match(g[narrow["next"]], "$p = &$cast; $flag = Option::<i32>::is_none(move $p)" + EDGE,cast=narrow["cast"])
    accept = match(g[none["next"]], BRANCH,flag=none["flag"],yes=arm["skip"])
    match(g[accept["no"]], "$mask = copy $v; goto -> @next;",v=tag["v"],**join)
    emit = match(g[join["next"]], "$k = copy $mask; $new = native::mir::MInst::StoreImm { base: copy $b, "
                 "offset: copy $off, size: copy $size, imm: move $k }; drop((*$i))" + EDGE,
                 mask=join["mask"], **{k:get[k] for k in ("b","off","size","i")})
    count = match(g[emit["next"]], "(*$i) = move $new; $p = &mut $counts; $q = &$src; $opt = " +
                  MAP % "usize" + f"get_mut::<{REG}>(move $p, copy $q)" + EDGE,
                  i=get["i"],new=emit["new"],src=get["src"])
    expect = match(g[count["next"]], '$msg = const "counted store source"; '
                   "$n = Option::<&mut usize>::expect(move $opt, move $msg)" + EDGE,opt=count["opt"])
    minus = match(g[expect["next"]], "$res = SubWithOverflow(copy (*$n), const %k); "
                  'assert(!move ($res.1: bool), "attempt to compute `{} - {}`, which would overflow", '
                  'copy (*$n), const %k) -> [success: @next, unwind: @cleanup];', n=expect["n"])
    plus = match(g[minus["next"]], "(*$n) = move ($res.0: usize); $t = AddWithOverflow(copy $seen, const 1_usize); "
                 'assert(!move ($t.1: bool), "attempt to compute `{} + {}`, which would overflow", '
                 'copy $seen, const 1_usize) -> [success: @next, unwind: @cleanup];', n=expect["n"],res=minus["res"])
    match(g[plus["next"]], "$seen = move ($t.0: usize); goto -> @skip;",seen=plus["seen"],t=plus["t"],skip=arm["skip"])
    return (*sizes, minus["k"].removesuffix("_usize"), keep(text)), count["counts"]


PAIR = f"({REG}, u64, bool, bool)"
LOOKUP = MAP % "usize" + f"get::<{REG}>(move $_table, copy $_key)"
INST = "native::mir::MInst"
VEC = f"std::vec::Vec<{INST}>"
PREFIX = "native::mir_opt::" + NAME + "::promoted"


def single(p, text, source, number, op, yes, no):
    p.call(f"$count{number} = Option::<&usize>::copied(move ${source})")
    p.call(f"$_a = &$count{number}; $_b = const {PREFIX}[{number}]; "
           f"$test{number} = <Option<usize> as PartialEq>::{op}(move $_a, move $_b)")
    p.branch(no, yes, flag=f"test{number}")
    value = blocks(text, NAME + f"::promoted[{number}]", const=True)["bb0"]
    return match(value, "$v = Option::<usize>::Some(const %n); _0 = &$v; return;")["n"].removesuffix("_usize")


def definition(p, reg, index, other, comparison, yes, no):
    p.call(f"$_table = &$defs; $_key = &${reg}; ${index}_lookup = " + LOOKUP)
    p.option(index + "_lookup", "skip")
    p.call(f"$_ref = no_retag copy ((${index}_lookup as Some).0: &usize); ${index} = copy (*$_ref); "
           f"$_v = &$deleted; ${index}_gone = <Vec<bool> as Index<usize>>::index(move $_v, copy ${index})")
    p.branch("_next", "skip", f"$_flag = copy (*${index}_gone); ", "_flag")
    p.branch(no, yes, f"$_cmp = {comparison}(copy ${index}, copy ${other}); ", "_cmp")
    p.call(f"$_v = &((*$block).2: {VEC}); ${index}_ptr = <Vec<{INST}> as Index<usize>>::index(move $_v, copy ${index})")


def variants(p):
    p.block("$_d = discriminant((*$update_ptr)); switchInt(move $_d) -> "
            "[51: @AndImm, 52: @AndImm32, 53: @OrImm, otherwise: @none];")
    flags = []
    for tag in ("AndImm", "AndImm32", "OrImm"):
        ty = "u32" if tag == "AndImm32" else "u64"
        def fields(borrow):
            action = "&" if borrow else "copy "
            return "".join(f"$_{key} = {action}(((*$update_ptr) as {tag}).{i}: {kind}); "
                           for i,(key,kind) in enumerate((("dst",REG),("src",REG),("imm",ty))))
        p.at(tag).call(fields(True) + f"$_s = &$stored; ${tag}_eq = <{REG} as PartialEq>::eq(copy $_dst, move $_s)")
        p.branch("none", flag=tag+"_eq")
        row = f"$_pair = (copy $_src, copy $_imm, const %{tag}_or, const %{tag}_short); $info = Option::<{PAIR}>::Some(move $_pair); goto -> @choice;"
        if ty == "u32":
            p.call(fields(False).replace("$_src", "$src32").replace("$_imm", "$imm32")
                   + "$wide = <u64 as From<u32>>::from(copy $imm32)")
            p.block(row.replace("copy $_src, copy $_imm", "copy $src32, move $wide"))
        else:
            p.block(fields(False) + row)
        flags.extend([p.bound[tag + "_or"], p.bound[tag + "_short"]])
    p.at("none").block(f"$info = Option::<{PAIR}>::None; goto -> @choice;")
    p.at("choice").option("info", "chain")
    return flags


def load(p):
    p.block("$_d = discriminant((*$load_ptr)); switchInt(move $_d) -> [8: @_next, otherwise: @miss];")
    fields = "".join(f"$ld{i} = &(((*$load_ptr) as Load).{i}: {kind}); "
                     for i, kind in enumerate((REG, BASE, "i32", SIZE)))
    p.call(fields + f"$_r = &$loaded; $dst_ok = <{REG} as PartialEq>::eq(copy $ld0, move $_r)")
    p.branch("miss", flag="dst_ok")
    p.call(f"$_b = &$base; $base_ok = <{BASE} as PartialEq>::eq(copy $ld1, move $_b)")
    p.branch("miss", flag="base_ok")
    p.branch("miss", prefix="$_o = copy (*$ld2); $_flag = Eq(move $_o, copy $offset); ", flag="_flag")
    p.call(f"$_s = &$size; $size_ok = <{SIZE} as PartialEq>::eq(copy $ld3, move $_s)")
    p.branch("miss", flag="size_ok")
    p.block(fields.replace("= &", "= copy ").replace("$ld", "$_v") + "$matches = const true; goto -> @hit;")
    p.at("miss").block("$matches = const false; goto -> @hit;")
    p.at("hit").branch("skip", flag="matches")
    p.call(f"$_v = &((*$block).2: {VEC}); $insts = <Vec<{INST}> as Deref>::deref(copy $_v)")
    p.call("$_v = &$deleted; $gone = <Vec<bool> as Deref>::deref(copy $_v)")
    p.call("$_v = &$indices; $writes = <Vec<usize> as Deref>::deref(copy $_v)")
    p.call("$alias = has_intervening_slot_write(copy $insts, copy $gone, copy $writes, copy $load, "
           "copy $store, copy $base, copy $offset, copy $size)")
    p.branch("_next", "skip", flag="alias")


def update(p, text):
    p.block("$_d = discriminant($size); switchInt(move $_d) -> " + SIZES)
    masks = []
    for n in (8, 16, 32):
        p.at(f"s{n}").call(f"$mask = <u64 as From<%u{n}>>::from(const core::num::<impl %u{n}>::MAX)")
        masks.append(p.bound[f"u{n}"].removeprefix("u"))
        p.block("goto -> @masked;")
    p.at("s64").block("$mask = const core::num::<impl u64>::MAX; goto -> @masked;")
    p.at("masked").call("$_m = copy $mask; $imm = BitAnd(copy $value, move $_m); $_s = &$size; "
                        f"$_c = const {PREFIX}[0]; $short = <{SIZE} as PartialEq>::ne(move $_s, move $_c)")
    check = blocks(text, NAME + "::promoted[0]", const=True)["bb0"]
    width = match(check, f"$v = {SIZE}::%size; _0 = &$v; return;")["size"].removeprefix("S")
    p.branch("word", flag="short")
    p.block("$fits = const true; goto -> @guard;")
    p.at("word").block("switchInt(copy $word32) -> [0: @word64, otherwise: @_next];")
    p.block("$_limit = const core::num::<impl i32>::MAX as u64 (IntToInt); "
            "$fits = %op(copy $imm, move $_limit); goto -> @guard;")
    p.at("word64").call("$cast = immediates::sign_extended_i32(copy $imm)")
    p.call("$_x = &$cast; $fits = Option::<i32>::is_some(move $_x)")
    p.block("goto -> @guard;")
    p.at("guard").branch("skip", prefix="$_test = copy $fits; ", flag="_test")
    delete = "$_v = &mut $deleted; $ptr = <Vec<bool> as IndexMut<usize>>::index_mut(move $_v, copy $load)"
    p.call(delete)
    p.call("(*$ptr) = const true; " + delete.replace("$ptr","$other").replace("$load","$update"))
    p.block("(*$other) = const true; switchInt(copy $is_or) -> [0: @and, otherwise: @or];")
    kinds = []
    for arm in ("or","and"):
        p.at(arm).block(f"$drop = const true; $replacement = {INST}::%{arm}_store "
                        "{ base: copy $base, offset: copy $offset, size: copy $size, imm: copy $imm }; goto -> @install;")
        kinds.append(p.bound[arm + "_store"].removesuffix("StoreImm"))
    p.at("install").call(f"$_v = &mut ((*$block).2: {VEC}); $target = <Vec<{INST}> as IndexMut<usize>>::index_mut(move $_v, copy $store)")
    p.call("drop((*$target))")
    p.block('$drop = const false; (*$target) = move $replacement; $drop = const false; '
            '$_t = AddWithOverflow(copy $folded, const 1_usize); assert(!move ($_t.1: bool), '
            '"attempt to compute `{} + {}`, which would overflow", copy $folded, const 1_usize) '
            '-> [success: @_next, unwind: @_cleanup];')
    return *masks, width, OPS[p.bound["op"]], *kinds


def from_mir(text):
    g = blocks(text, NAME)
    stores, counts = constant_store(text, g)
    closure = find(g, closure_type(text, NAME + "::{closure#0}"))
    if " { use_counts: move " not in closure or f"= &{counts};" not in closure:
        raise ValueError("expected the adjusted use table")
    p = PathReader(g)
    p.bound["counts"] = counts
    p.label = unique((k for k,v in g.items() if " as Store).2:" in v and MAP % "usize" in v), "update store")
    p.call(f"$base = copy (((*$i) as Store).0: {BASE}); $offset = copy (((*$i) as Store).1: i32); "
           f"$stored = copy (((*$i) as Store).2: {REG}); $size = copy (((*$i) as Store).3: {SIZE}); "
           "$_table = &$counts; $_key = &$stored; $src_count = " + LOOKUP)
    stored = single(p, text, "src_count", 2, "ne", "skip", "_next")
    definition(p, "stored", "update", "store", "Ge", "skip", "_next")
    flags = variants(p)
    unpack = "".join(f"${key} = copy ((($info as Some).0: {PAIR}).{i}: {kind}); "
                     for i, (key, kind) in enumerate((("loaded",REG), ("value","u64"), ("is_or","bool"), ("word32","bool"))))
    p.call(unpack + "$_table = &$counts; $_key = &$loaded; $load_count = " + LOOKUP)
    loaded = single(p, text, "load_count", 1, "eq", "_next", "skip")
    definition(p, "loaded", "load", "update", "Lt", "_next", "skip")
    load(p)
    return extends(text), stores, (loaded, stored, *flags, *update(p, text))


def emit(rules):
    check, (b,h,w,sub,dead), window = rules
    x,y,a0,a1,b0,b1,c0,c1,m0,m1,m2,full,guard,yes,no = window
    op = {"Or": "true", "And":"false"}

    def mask(bs,hs,ws):
        return (f"if width = 8 then {2**int(bs)-1} else if width = 16 then {2**int(hs)-1} "
                f"else if width = 32 then {2**int(ws)-1} else 18446744073709551615")

    return f"""
namespace Optimizer.Projected
open MirDce

def xSign32 (k : Word) := decide ((k.setWidth 32).signExtend 64 {LEAN[check]} k)
def xStoreMask (width : Nat) : Word := {mask(b,h,w)}
def xUpdateMask (width : Nat) : Word := {mask(m0,m1,m2)}
def xDecrement (n : Nat) := n - {sub}
def xPrune (n : Nat) := decide (n {LEAN[dead]} 0)
def xUnique (u v : Nat) := decide (u = {x} ∧ v = {y})
def xFlags : Nat → Bool × Bool
  | 0 => ({a0}, {a1})
  | 1 => ({b0}, {b1})
  | _ => ({c0}, {c1})
def xStoreOr (isOr : Bool) := if isOr then {op[yes]} else {op[no]}
def xReject (width : Nat) (narrow : Bool) (k : Word) :=
  width == {full} && (if narrow then !decide (k.toNat {LEAN[guard]} 2147483647) else !xSign32 k)

theorem x_sign32 (k : Word) : xSign32 k = decide ((k.setWidth 32).signExtend 64 = k) := by rfl
theorem x_store_mask (width : Nat) : xStoreMask width = ({mask(8,16,32)}) := by rfl
theorem x_update_mask (width : Nat) : xUpdateMask width = ({mask(8,16,32)}) := by rfl
theorem x_decrement (n : Nat) : xDecrement n = n - 1 := by rfl
theorem x_prune (n : Nat) : xPrune n = decide (n = 0) := by rfl
theorem x_unique (u v : Nat) : xUnique u v = decide (u = 1 ∧ v = 1) := by rfl
theorem x_flags :
    (xFlags 0, xFlags 1, xFlags 2) = ((false,false),(false,true),(true,false)) := by rfl
theorem x_store_or (b : Bool) : xStoreOr b = b := by cases b <;> rfl
theorem x_reject (width : Nat) (narrow : Bool) (k : Word) : xReject width narrow k =
    (width == 64 && (if narrow then decide (k.toNat > 2147483647) else !xSign32 k)) := by
  simp [xReject, ← decide_not]

#print axioms x_sign32
#print axioms x_store_mask
#print axioms x_update_mask
#print axioms x_decrement
#print axioms x_prune
#print axioms x_unique
#print axioms x_flags
#print axioms x_store_or
#print axioms x_reject
end Optimizer.Projected
"""
