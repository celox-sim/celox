"""Project the iterative bounds shared by x86 copies and comparisons."""

import re

from operand_rules import enum
from typed_rules import PathReader, blocks, closure_type, headers, unique

NARROW = ("Mov32", "Add32", "Sub32", "Mul32", "MulImm32", "And32", "Or32", "Xor32")
PICKS = ("Select", "CmpSelect", "CmpImmSelect", "GuardedCmpSelect")
TAGS = ("Known", "Copy", "Mask", "Shift", "And", "Boolean", "Select")
TABLE = "HashMap<VReg, std::option::Option<u64>, std::hash::BuildHasherDefault<fxhash::FxHasher>>"
GET = "HashMap::<VReg, Option<u64>, BuildHasherDefault<FxHasher>>"
INDEX = "<HashMap<VReg, Option<u64>, BuildHasherDefault<FxHasher>> as Index<&VReg>>::index"
CALL = "<C as Fn<(VReg,)>>::call"
DISCR = ("$_disc = discriminant({}); switchInt(move $_disc) -> ["
         + ", ".join(f"{i}: @{tag}" for i, tag in enumerate(TAGS)) + ", otherwise: @bad];")


def arms(names, args=""):
    return "|".join("MInst::" + name + "{" + args + "..}" for name in names)


def from_source(function, one, path):
    mir = path.with_name("mir.rs").read_text()
    tags = list(enum(mir, "MInst"))
    if [kind for kind, _ in enum(mir, "OpSize")] != ["S8", "S16", "S32", "S64"]:
        raise ValueError("unexpected x86 load sizes")
    src = path.read_text()
    expr = "".join(one(r"(?ms)^impl\s+Bound\s*\{(.*?)^\}", src).split())
    code = (
        "fnexpression(inst:&MInst)->Option<Self>{Some(match*inst{"
        "MInst::LoadImm{value,..}=>Self::Known(value),"
        + arms(["Load", "LoadIndexed"], "size,") + "=>Self::Known(matchsize{"
        + "".join(f"OpSize::S{n}=>u64::from(u{n}::MAX)," for n in (8, 16, 32))
        + "OpSize::S64=>u64::MAX,}),MInst::Mov{src,..}=>Self::Copy(src),"
        + arms(NARROW) + "=>Self::Known(u64::from(u32::MAX)),"
        "MInst::AndImm32{imm,..}=>Self::Known(u64::from(imm)),"
        "MInst::AndImm{src,imm,..}=>Self::Mask(src,imm),MInst::And{lhs,rhs,..}=>Self::And(lhs,rhs),"
        + arms(["Or", "Xor"], "lhs,rhs,") + "=>Self::Boolean(lhs,rhs),"
        "MInst::ShrImm{src,imm,..}=>Self::Shift(src,imm),"
        + arms(["Cmp", "CmpImm"]) + "=>Self::Known(@),"
        + arms(PICKS, "true_val,false_val,") + "=>Self::Select(true_val,false_val),_=>returnNone,})}"
        "fnevaluate(self,values:&HashMap<VReg,Option<u64>>)->Option<u64>{letget=|r|values[&r];matchself{"
        "Self::Known(value)=>Some(value),Self::Copy(src)=>get(src),"
        "Self::Mask(src,imm)=>Some(get(src).unwrap_or(u64::MAX).@(imm)),"
        "Self::Shift(src,imm)=>get(src)?.@(u32::from(imm)),"
        "Self::And(lhs,rhs)=>match(get(lhs),get(rhs)){(Some(a),Some(b))=>Some(a.@(b)),"
        "(Some(bound),None)|(None,Some(bound))=>Some(bound),(None,None)=>None,},"
        "Self::Boolean(lhs,rhs)=>(get(lhs)?<=@&&get(rhs)?<=@).then_some(@),"
        "Self::Select(x,y)=>Some(get(x)?.@(get(y)?)),}}"
    )
    values = one("^" + r"(\w+)".join(map(re.escape, code.split("@"))) + "$", expr)
    walk = (
        "fnunsigned_upper_bound<L:DefLookup>(reg:VReg,defs:&L,bounds:&mutUpperBounds,)->Option<u64>{"
        "usestd::collections::hash_map::Entry;letUpperBounds{values,work}=bounds;"
        "ifletSome(&value)=values.get(&reg){returnvalue;}work.push(Visit::Read(reg));"
        "whileletSome(visit)=work.pop(){matchvisit{Visit::Read(dst)=>{"
        "letEntry::Vacant(slot)=values.entry(dst)else{continue;};letresult=slot.insert(None);"
        "letSome(expr)=defs.def_inst(dst).and_then(Bound::expression)else{continue;};"
        "matchexpr{Bound::Known(value)=>{*result=Some(value);}"
        "Bound::Copy(x)|Bound::Mask(x,_)|Bound::Shift(x,_)=>{"
        "work.push(Visit::Finish(dst,expr));work.push(Visit::Read(x));}"
        "Bound::And(x,y)|Bound::Boolean(x,y)|Bound::Select(x,y)=>{"
        "work.push(Visit::Finish(dst,expr));work.push(Visit::Read(@));work.push(Visit::Read(@));}}}"
        "Visit::Finish(dst,expr)=>{values.insert(dst,expr.evaluate(values));}}}values[&reg]}"
    )
    y, x = one("^" + r"([xy])".join(map(re.escape, walk.split("@"))) + "$",
               function(path, "unsigned_upper_bound"))
    order = {"x": 0, "y": 1}
    return values, (order[x], order[y]), tags_of(tags)


def tags_of(tags):
    names = [name for name, _ in tags]
    kinds = (*NARROW, *PICKS, "LoadImm", "Load", "LoadIndexed", "Mov", "AndImm32", "AndImm",
             "And", "Or", "Xor", "ShrImm", "Cmp", "CmpImm")
    slots = {
        "LoadImm": (1, "value"), "Load": (3, "size"), "LoadIndexed": (5, "size"),
        "Mov": (1, "src"), "AndImm32": (2, "imm"),
        **{k: (1, "src imm") for k in ("AndImm", "ShrImm")},
        **{k: (1, "lhs rhs") for k in ("And", "Or", "Xor")},
        **{k: (i, "true_val false_val") for k, i in zip(PICKS, [2, 4, 4, 5], strict=True)},
    }
    for k, (i, fields) in slots.items():
        actual = [field for field, _ in tags[names.index(k)][1]]
        if actual[i:i + len(fields.split())] != fields.split():
            raise ValueError(f"unexpected {k} operand order {actual}")
    return {name: names.index(name) for name in kinds}


def graph(text, name, closure=None):
    def clean(code):
        for prefix in ("std::collections::", "native::mir::", "native::mir_opt::", "mir_opt::"):
            code = code.replace(prefix, "")
        return code.replace(closure, "C") if closure else code

    return PathReader({k: clean(v) for k, v in blocks(text, name).items()})


def complete(p):
    if p.seen != p.graph.keys():
        raise ValueError(f"unmatched x86 bound blocks: {p.graph.keys() - p.seen}")


def expression(text, name):
    p = graph(text, name)
    cases = ["Mov", "Mov32", "LoadImm", "Load", "LoadIndexed", "Add32", "Sub32", "Mul32",
             "And", "And32", "Or", "Or32", "Xor", "Xor32", "MulImm32", "AndImm", "AndImm32", "ShrImm",
             "Cmp", "CmpImm", *PICKS]
    p.block("$_d = discriminant((*_1)); switchInt(move $_d) -> ["
            + ", ".join(f"%tag{k}: @{k}" for k in cases) + ", otherwise: @none];")
    p.at("none").block("_0 = Option::<Bound>::None; goto -> @end;")
    done = "; goto -> @some;"

    def arg(kind, pos, ty):
        return f"copy (((*_1) as {kind}).{pos}: {ty})"

    for tag, pos in [("Load", 3), ("LoadIndexed", 5)]:
        p.at(tag).block(f"$size = {arg(tag, pos, 'OpSize')}; goto -> @width;")
    p.at("width").block("$_d = discriminant($size); switchInt(move $_d) -> "
                        "[0: @w8, 1: @w16, 2: @w32, 3: @w64, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    for w in [8, 16, 32]:
        p.at(f"w{w}").block(f"$max = <u64 as From<u{w}>>::from(const core::num::<impl u{w}>::MAX)"
                           " -> [return: @limit, unwind continue];")
    p.at("w64").block("$max = const core::num::<impl u64>::MAX; goto -> @limit;")
    p.at("limit").block("$v = Bound::Known(move $max)" + done)
    for tag in NARROW:
        p.at(tag).normal("$width32 = <u64 as From<u32>>::from(const core::num::<impl u32>::MAX)")
        p.block("$v = Bound::Known(move $width32)" + done)
    p.at("AndImm32").normal(f"$_i = {arg('AndImm32', 2, 'u32')}; $mask = <u64 as From<u32>>::from(copy $_i)")
    p.block("$v = Bound::Known(move $mask)" + done)
    for k, ty, op in [("Mov", "VReg", "Copy"), ("LoadImm", "u64", "Known")]:
        p.at(k).block(f"$_a = {arg(k, 1, ty)}; $v = Bound::{op}(copy $_a)" + done)
    for tag in ("Cmp", "CmpImm"):
        p.at(tag).block("$v = Bound::Known(const %flag)" + done)
    for tag, ty, op in [("AndImm", "u64", "Mask"), ("ShrImm", "u8", "Shift"), ("And", "VReg", "And")]:
        p.at(tag).block(f"$_a = {arg(tag, 1, 'VReg')}; $_b = {arg(tag, 2, ty)}; "
                        f"$v = Bound::{op}(copy $_a, copy $_b)" + done)
    for tags, positions, op in [(PICKS, [2, 4, 4, 5], "Select"), (("Or", "Xor"), [1, 1], "Boolean")]:
        for tag, n in zip(tags, positions, strict=True):
            p.at(tag).block(f"$x{op} = {arg(tag,n,'VReg')}; $y{op} = {arg(tag,n+1,'VReg')}; goto -> @make{op};")
        p.at("make" + op).block(f"$_x = copy $x{op}; $_y = copy $y{op}; $v = Bound::{op}(move $_x, move $_y)" + done)
    p.at("some").block("_0 = Option::<Bound>::Some(move $v); goto -> @end;")
    p.at("end").block("return;")
    complete(p)
    return number(p.bound["flag"]), {tag: int(p.bound["tag" + tag]) for tag in cases}


def number(word):
    if not re.fullmatch(r"\d+_u64", word):
        raise ValueError(f"expected a u64 constant, found {word}")
    return word.removesuffix("_u64")


def evaluate(text, name):
    f = name + "::{closure#0}"
    get = graph(text, f)
    get.normal(f"$_m = no_retag copy ((*_1).0: &{TABLE}); $_r = &_2; $out = {INDEX}(copy $_m, copy $_r)")
    get.block("_0 = copy (*$out); return;")
    complete(get)
    p = graph(text, name, closure_type(text, f))
    p.block("$fn = C { values: copy _2 }; " + DISCR.format("_1"))
    p.at("bad").block("unreachable;")
    p.at("Known").block("$_k = copy ((_1 as Known).0: u64); _0 = Option::<u64>::Some(copy $_k); goto -> @end;")
    p.at("end").block("return;")

    def lookup(tag, second, dest, prefix="", index="x"):
        if index == "x":
            p.at(tag)
            prefix = f"$x{tag} = copy ((_1 as {tag}).0: VReg); "
            if second:
                prefix += f"$y{tag} = copy ((_1 as {tag}).1: {second}); "
        code = prefix + f"$_f = &$fn; $_r = (copy ${index}{tag},); {dest} = {CALL}(move $_f, move $_r)"
        if dest == "_0":
            p.block(code + " -> [return: @end, unwind continue];")
        else:
            p.normal(code)

    def unwrap(key):
        p.normal(f"$try{key} = <Option<u64> as Try>::branch(move $arg{key})")
        p.block(f"$_d = discriminant($try{key}); switchInt(move $_d) -> [0: @ok{key}, 1: @skip{key}, otherwise: @bad];")
        p.at("skip" + key).block("_0 = <Option<u64> as FromResidual<Option<!>>>::from_residual("
                                 "const Option::<!>::None) -> [return: @end, unwind continue];")
        p.at("ok" + key)
        return f"$v{key} = copy (($try{key} as Continue).0: u64); "

    done = " -> [return: @end, unwind continue];"
    lookup("Copy", None, "_0")
    lookup("Mask", "u64", "$src")
    p.normal("$default = Option::<u64>::unwrap_or(move $src, const core::num::<impl u64>::MAX)")
    p.normal("$matchMask = <u64 as Ord>::%mask(move $default, copy $yMask)")
    p.block("_0 = Option::<u64>::Some(move $matchMask); goto -> @end;")
    lookup("Shift", "u8", "$argS")
    p.normal(unwrap("S") + "$shift = <u32 as From<u8>>::from(copy $yShift)")
    p.block("_0 = core::num::<impl u64>::%shiftOp(copy $vS, move $shift)" + done)
    lookup("And", "VReg", "$left")
    lookup("And", None, "$right", index="y")
    split = "$_d = discriminant(($pair.%s: std::option::Option<u64>)); switchInt(move $_d) -> "
    p.block("$pair = (move $left, move $right); " + split % 0 + "[0: @none, 1: @some, otherwise: @bad];")
    p.at("some").block(split % 1 + "[0: @justL, 1: @both, otherwise: @bad];")
    p.at("none").block(split % 1 + "[0: @neither, 1: @justR, otherwise: @bad];")
    p.at("neither").block("_0 = Option::<u64>::None; goto -> @end;")
    operand = "copy ((($pair.%s: std::option::Option<u64>) as Some).0: u64); "
    for k, side in enumerate("LR"):
        p.at("just" + side).block("$bound = " + operand % k + "goto -> @one;")
    p.at("one").block("$_v = copy $bound; _0 = Option::<u64>::Some(move $_v); goto -> @end;")
    p.at("both").normal("$_a = " + operand % 0 + "$_b = " + operand % 1 +
                        "$and = <u64 as Ord>::%andOp(copy $_a, copy $_b)")
    p.block("_0 = Option::<u64>::Some(move $and); goto -> @end;")
    lookup("Boolean", "VReg", "$argA")
    p.branch("short", prefix=unwrap("A") + "$flag = Le(copy $vA, const %a); ")
    lookup("Boolean", None, "$argB", index="y")
    p.block(unwrap("B") + "$ok = Le(copy $vB, const %b); goto -> @make;")
    p.at("short").block("$ok = const false; goto -> @make;")
    p.at("make").block("_0 = core::bool::<impl bool>::then_some::<u64>(move $ok, const %out)" + done)
    lookup("Select", "VReg", "$argY")
    lookup("Select", None, "$argN", unwrap("Y"), "y")
    p.normal(unwrap("N") + "$res = <u64 as Ord>::%pick(copy $vY, copy $vN)")
    p.block("_0 = Option::<u64>::Some(move $res); goto -> @end;")
    complete(p)
    r = p.bound
    return r["mask"], r["shiftOp"], r["andOp"], number(r["a"]), number(r["b"]), number(r["out"]), r["pick"]


def queue(text):
    p = graph(text, "unsigned_upper_bound")
    push = "Vec::<Visit>::push(copy $work, move $_job)"
    normal = " -> [return: @loop, unwind continue];"
    p.normal(f"$memo = &mut ((*_3).0: {TABLE}); $work = &mut ((*_3).1: std::vec::Vec<Visit>); "
             f"$_m = &(*$memo); $_r = &_1; $hit = {GET}::get::<VReg>(move $_m, copy $_r)")
    p.option("hit", "start", "found")
    p.at("found").block("$_a = no_retag copy (($hit as Some).0: &std::option::Option<u64>); "
                        "$_v = copy (*$_a); _0 = copy $_v; goto -> @end;")
    p.at("start").block("$_job = Visit::Read(copy _1); $_u = " + push + normal)
    p.at("loop").normal("$task = Vec::<Visit>::pop(copy $work)")
    p.option("task", "stop")
    p.block("$item = move (($task as Some).0: Visit); $_d = discriminant($item); "
            "switchInt(move $_d) -> [0: @lookup, 1: @write, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("write").normal("$out = copy (($item as Finish).0: VReg); $_op = copy (($item as Finish).1: Bound); "
                         "$_m = &(*$memo); $val = Bound::evaluate(copy $_op, move $_m)")
    p.block("$_old = " + GET + "::insert(copy $memo, copy $out, move $val)" + normal)
    p.at("lookup").normal("$dst = copy (($item as Read).0: VReg); "
                          "$slot = " + GET + "::entry(copy $memo, copy $dst)")
    p.option("slot", "loop")
    p.normal("$_s = move (($slot as Vacant).0: hash_map::VacantEntry<'_, VReg, std::option::Option<u64>>); "
             "$_x = Option::<u64>::None; $target = hash_map::VacantEntry::<'_, VReg, Option<u64>>::insert("
             "copy $_s, move $_x)")
    p.normal("$def = <L as DefLookup>::def_inst(copy _2, copy $dst)")
    p.normal("$row = Option::<&MInst>::and_then::<Bound, for<'a> fn(&'a MInst) -> Option<Bound> "
             "{Bound::expression}>(move $def, Bound::expression)")
    p.option("row", "loop")
    p.block("$expr = copy (($row as Some).0: Bound); " + DISCR.format("$expr"))
    p.at("Known").block("$_k = copy (($expr as Known).0: u64); $_v = Option::<u64>::Some(copy $_k); "
                        "(*$target) = move $_v; goto -> @loop;")
    for name in TAGS[1:4]:
        p.at(name).block(f"$src = copy (($expr as {name}).0: VReg); goto -> @one;")
    for name in TAGS[4:]:
        p.at(name).block(f"$lhs = copy (($expr as {name}).0: VReg); "
                         f"$rhs = copy (($expr as {name}).1: VReg); goto -> @two;")
    finish = "$_job = Visit::Finish(copy $dst, copy $expr); $_u = " + push
    visit = "$_r = copy $%s; $_job = Visit::Read(move $_r); $_u = " + push
    p.at("one").normal(finish)
    p.block(visit % "src" + normal)
    p.at("two").normal(finish)
    p.normal(visit % "second")
    p.block(visit % "first" + normal)
    p.at("stop").normal("$_m = &(*$memo); $_r = &_1; $res = " + INDEX + "(move $_m, copy $_r)")
    p.block("_0 = copy (*$res); goto -> @end;")
    p.at("end").block("return;")
    complete(p)
    order = {p.bound["lhs"]: 0, p.bound["rhs"]: 1}
    return order[p.bound["first"]], order[p.bound["second"]]


def method(text, name):
    return unique((s[3:-1] for s in headers(text)
                   if s.startswith("fn mir_opt::<impl at crates/celox-backend-x86/src/backend/native/mir_opt.rs:")
                   and s.endswith(">::" + name + "(")), name)


def from_mir(text):
    flag, tags = expression(text, method(text, "expression"))
    return (flag, *evaluate(text, method(text, "evaluate"))), queue(text), tags


def emit(data):
    (flag, mask, shift, both, a, b, one, select), (x, y), tags = data
    if any(op not in ("min", "max") for op in (mask, both, select)):
        raise ValueError("unsupported upper bound operator")
    lhs = "x" if 0 in (x, y) else "_"
    rhs = "y" if 1 in (x, y) else "_"
    direction = {"checked_shr": ">>>", "checked_shl": "<<<"}[shift]
    if not all(v.isdecimal() for v in (flag, a, b, one)):
        raise ValueError("expected numeric upper bound constants")
    # Include the independently obtained discriminants in the comparison.
    codes = " ".join(f"{k}={tags[k]}" for k in sorted(tags))
    return f"""
namespace Optimizer.Projected.Upper
open MirDce Mir.Arithmetic

-- MInst {codes}
inductive Term where
  | known (n : Nat)
  | copy (x : Reg)
  | mask (x : Reg) (m : Nat)
  | shift (x : Reg) (n : Nat)
  | both (x y : Reg)
  | boolean (x y : Reg)
  | select (x y : Reg)

def expression : Expr → Option Term
  | .literal w => some (.known w.toNat)
  | .immediate .x86 x .mov => some (.copy x)
  | .immediate .x86 _ (.andImm32 n) => some (.known n.toNat)
  | .immediate .x86 x (.andImm n) => some (.mask x n.toNat)
  | .immediate .x86 x (.shrImm n) => some (.shift x n.toNat)
  | .immediate .x86 _ .mov32 | .binary (.narrow _) .. | .mulImm true .. => some (.known (2^32-1))
  | .binary (.wide .and) x y => some (.both x y)
  | .binary (.wide .or) x y | .binary (.wide .xor) x y => some (.boolean x y)
  | .cmp .. | .cmpImm .. => some (.known {flag})
  | .select _ x y | .cmpSelect _ _ _ x y | .cmpImmSelect _ _ _ x y => some (.select x y)
  | _ => none

def load (size : Nat) : Option Term :=
  if size ∈ [8,16,32,64] then some (.known (2^size-1)) else none

def Term.evaluate (u : Reg → Option Nat) : Term → Option Nat
  | .known n => some n
  | .copy x => u x
  | .mask x n => some ({mask} ((u x).getD (2^64-1)) n)
  | .shift x n => if n < 64 then (u x).map (· {direction} n) else none
  | .both x y => match u x, u y with
    | some a, some b => some ({both} a b)
    | v, none | none, v => v
  | .boolean x y => (u x).bind fun a => (u y).bind fun b =>
      if a ≤ {a} ∧ b ≤ {b} then some {one} else none
  | .select x y => (u x).bind fun a => (u y).map fun b => {select} a b

def Term.reads : Term → List Reg
  | .known _ => []
  | .copy x | .mask x _ | .shift x _ => [x]
  | .both {lhs} {rhs} | .boolean {lhs} {rhs} | .select {lhs} {rhs} => [{("x","y")[x]}, {("x","y")[y]}]

theorem bound_flag (k : Cmp) (x y : Reg) : expression (.cmp k x y) = some (.known 1) := by rfl

theorem bound_mask (u : Reg → Option Nat) (x : Reg) (n : Nat) :
    Term.evaluate u (.mask x n) = some (min ((u x).getD (2^64-1)) n) := by rfl

theorem bound_and (u : Reg → Option Nat) (x y : Reg) (a b : Nat)
    (l : u x = some a) (r : u y = some b) :
    Term.evaluate u (.both x y) = some (min a b) := by rw [Term.evaluate,l,r]

theorem bound_select (u : Reg → Option Nat) (x y : Reg) (a b : Nat)
    (l : u x = some a) (r : u y = some b) :
    Term.evaluate u (.select x y) = some (max a b) := by
  rw [Term.evaluate,l,r]
  rfl

theorem bound_boolean (u : Reg → Option Nat) (x y : Reg) (a b : Nat)
    (l : u x = some a) (r : u y = some b) :
    Term.evaluate u (.boolean x y) = (if a ≤ 1 ∧ b ≤ 1 then some 1 else none) := by
  rw [Term.evaluate,l,r]
  rfl

theorem bound_shift (u : Reg → Option Nat) (x : Reg) (n : Nat) :
    Term.evaluate u (.shift x n) = if n < 64 then (u x).map (· >>> n) else none := by rfl

theorem bound_reads (x y : Reg) : Term.reads (.both x y) = [x,y] := by rfl

#print axioms bound_flag
#print axioms bound_mask
#print axioms bound_and
#print axioms bound_select
#print axioms bound_boolean
#print axioms bound_shift
#print axioms bound_reads
end Optimizer.Projected.Upper
"""
