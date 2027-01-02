"""Check SIR register relocation, including dynamic offsets and optional defs."""

import re

from typed_rules import PathReader, blocks, declaration

RENAME = "renumber_sir_inst"
SHIFT = RENAME + "::{closure#0}"


def from_source(function, one, transform, effects, lib):
    def method(path, name, ty):
        unit = one(rf"(?ms)^impl(?:<A>)?\s+{ty}\s*\{{.*?^\}}", path.read_text())
        raw = one(rf"(?ms)^\x20{{4}}pub\s+fn\s+{name}\(.*?^\x20{{4}}\}}", unit)
        return re.sub(r"\s+", "", raw)

    rule = function(transform, RENAME)
    pattern = ("pub(crate)fnrenumber_sir_inst<A:Clone>(inst:&SIRInstruction<A>,"
               "ro:usize,_bo:usize,)->SIRInstruction<A>{letmutinst=inst.clone();"
               "letrenumber=|register:&mutRegisterId|register.0+=ro;"
               "inst.for_each_use_mut(renumber);ifletSome(dst)=inst.defined_register_mut()"
               "{renumber(dst);}inst}")
    op, base = one("^" + re.escape(pattern).replace(r"\+=ro;", r"([+-])=(ro|_bo);") + "$", rule)

    visitor = method(effects, "for_each_register_mut", "SIROffset")
    if visitor != (
        "pubfnfor_each_register_mut(&mutself,mutvisit:implFnMut(&mutRegisterId)){matchself{"
        "SIROffset::Static(_)|SIROffset::PackedElements{..}=>{}"
        "SIROffset::Dynamic(register)|SIROffset::ElementRun{index:register,..}=>visit(register),"
        "SIROffset::Element{index,dynamic_bit_offset,..}=>{visit(index);"
        "ifletSome(register)=dynamic_bit_offset{visit(register);}}}}"
    ):
        raise ValueError("unsupported SIR offset traversal")

    uses = method(effects, "for_each_use_mut", "SIRInstruction<A>")
    defs = method(effects, "defined_register_mut", "SIRInstruction<A>")
    fields = (
        "pubfnfor_each_use_mut(&mutself,mutvisit:implFnMut(&mutRegisterId)){matchself{"
        "SIRInstruction::Imm(..)=>{}SIRInstruction::Binary(BINARY)=>{visit(lhs);visit(rhs);}"
        "SIRInstruction::Unary(UNARY)|SIRInstruction::Slice(SLICE)=>{visit(source);}"
        "SIRInstruction::Load(_,_,offset,_)|SIRInstruction::Commit(_,_,offset,_,_)"
        "=>{offset.for_each_register_mut(&mutvisit);}"
        "SIRInstruction::Store(_,offset,_,source,_,_)=>{offset.for_each_register_mut(&mutvisit);"
        "visit(source);}SIRInstruction::Concat(_,arguments)"
        "|SIRInstruction::RuntimeEvent{args:arguments,..}"
        "|SIRInstruction::CombCaptureEvent{args:arguments,..}"
        "|SIRInstruction::ExternCall{args:arguments,..}=>{forargumentinarguments{visit(argument);}}"
        "SIRInstruction::Call{frame,args,..}=>{visit(frame);for(_,argument)inargs{visit(argument);}}"
        "SIRInstruction::Mux(MUX)=>{visit(condition);visit(then_value);visit(else_value);}"
        "SIRInstruction::CombCaptureEnableIfChanged{BEFORE,AFTER,..}=>{visit(old);visit(new);}}}"
        "pubfndefined_register_mut(&mutself)->Option<&mutRegisterId>{matchself{"
        "SIRInstruction::Imm(dst,_)|SIRInstruction::Binary(DB)|SIRInstruction::Unary(DU)"
        "|SIRInstruction::Load(dst,_,_,_)|SIRInstruction::Concat(dst,_)"
        "|SIRInstruction::Slice(DS)|SIRInstruction::Mux(DM)=>Some(dst),"
        "SIRInstruction::ExternCall{dst,..}|SIRInstruction::Call{dst,..}=>{dst.as_mut()}"
        "SIRInstruction::Store(..)|SIRInstruction::Commit(..)|SIRInstruction::RuntimeEvent{..}"
        "|SIRInstruction::CombCaptureEvent{..}|SIRInstruction::CombCaptureEnableIfChanged{..}=>None,}}"
    )
    pattern = re.escape(fields)
    for key in ("BINARY", "UNARY", "SLICE", "MUX", "DB", "DU", "DS", "DM"):
        pattern = pattern.replace(key, r"([\w,]+)")
    pattern = pattern.replace("BEFORE,AFTER", "(old|new:old),(new|old:new)")
    binary, unary, slice_, mux, before, after, db, du, ds, dm = one("^" + pattern + "$", uses + defs)

    def indices(row, size, *keys):
        args = row.split(",")
        if sorted(args) != sorted([*keys, *(["_"] * (size - len(keys)))]):
            raise ValueError("unexpected field pattern in SIR register walk")
        return tuple(args.index(key) for key in keys)

    packed = one(
        r"^pubfnconstant_bit_offset\(&self\)->Option<usize>\{matchself\{SIROffset::Static\(bit_offset\)"
        r"\|SIROffset::PackedElements\{(bit_offset|element_width:bit_offset),\.\.\}=>"
        r"\{Some\(\*bit_offset\)\}SIROffset::Dynamic\(_\)\|SIROffset::Element\{\.\.\}"
        r"\|SIROffset::ElementRun\{\.\.\}=>\{None\}\}\}$",
        method(lib, "constant_bit_offset", "SIROffset"),
    )
    dynamic = one(
        r"^pubfnis_dynamic\(&self\)->bool\{matches!\(self,SIROffset::Dynamic\(_\)"
        r"\|SIROffset::Element\{\.\.\}\|SIROffset::(ElementRun|PackedElements)\{\.\.\}\)\}$",
        method(lib, "is_dynamic", "SIROffset"),
    )
    return (base, op, *indices(binary, 4, "lhs", "rhs"), *indices(unary, 3, "source"),
            *indices(slice_, 4, "source"), *indices(mux, 4, "condition", "then_value", "else_value"),
            int(before != "old"), int(after == "new"), *indices(db, 4, "dst"), *indices(du, 3, "dst"),
            *indices(ds, 4, "dst"), *indices(dm, 4, "dst"), int(packed != "bit_offset"),
            4 if dynamic == "ElementRun" else 3)


def instruction(text, name):
    return declaration(text, r"fn (effects::<impl at crates/celox-sir/src/effects\.rs:[^>]+>::"
                       + name + r")\(_1: &mut SIRInstruction<A>,?", name)


def uses(text):
    return instruction(text, "for_each_use_mut")


def defs(text):
    return instruction(text, "defined_register_mut")


def offset(text, name):
    return declaration(text, r"fn (<impl at crates/celox-sir/src/lib\.rs:[^>]+>::"
                       + name + r")\(_1: &SIROffset\)", name)


def constant(text):
    return offset(text, "constant_bit_offset")


def dynamic(text):
    return offset(text, "is_dynamic")


def visitor(text):
    return declaration(text, r"fn (effects::<impl at crates/celox-sir/src/effects\.rs:[^>]+>::"
                       r"for_each_register_mut)\(_1: &mut SIROffset,", "offset visitor")


def reader(text, name):
    def normalize(line):
        for old, new in (
            ("std::option::", ""),
            ("std::vec::", ""),
            ("std::slice::", ""),
            ("effects::<impl SIRInstruction<A>>::", "Inst::"),
            ("effects::<impl SIROffset>::", "Offset::"),
            ("<impl FnMut(&mut RegisterId) as FnMut<(&mut RegisterId,)>>::call_mut", "Visit"),
            ("<&mut Vec<RegisterId> as IntoIterator>", "Args"),
            ("<&mut Vec<(usize, RegisterId)> as IntoIterator>", "Bindings"),
            ("&mut impl FnMut(&mut RegisterId)", "Visitor"),
        ):
            line = line.replace(old, new)
        return re.sub(r"\{closure@crates/celox-sir/src/transform\.rs:\d+:\d+: \d+:\d+\}",
                      "Closure", line)

    return PathReader({k: normalize(v) for k, v in blocks(text, name).items()})


def complete(p):
    if p.seen != p.graph.keys():
        raise ValueError("unaccounted SIR register blocks")
    return p.bound


def from_mir(text):
    p = reader(text, RENAME)
    p.normal("$inst = <SIRInstruction<A> as Clone>::clone(copy _1)")
    p.call("$_a = &$base; $renumber = Closure { %name: move $_a }; $_b = &mut $inst; $_c = "
           "Inst::for_each_use_mut::<Closure>(move $_b, copy $renumber)")
    p.call("$_a = &mut $inst; $dst = Inst::defined_register_mut(move $_a)")
    p.block("$_a = discriminant($dst); switchInt(move $_a) -> [1: @found, 0: @done, otherwise: @invalid];")
    p.at("found").call("$_a = move (($dst as Some).0: &mut RegisterId); $_b = &$renumber; $_c = (copy $_a,); "
                       "$_d = <Closure as Fn<(&mut RegisterId,)>>::call(move $_b, move $_c)")
    p.block("goto -> @done;")
    p.at("done").block("_0 = move $inst; return;")
    p.at("invalid").block("unreachable;")
    closure = complete(p)

    p = reader(text, SHIFT)
    sign = "-" if "SubWithOverflow" in p.graph["bb0"] else "+"
    p.block("$_a = no_retag copy ((*_1).0: &usize); $_b = copy (*$_a); $result = %arith(copy ((*_2).0: usize), "
            "copy $_b); assert(!move ($result.1: bool), \"attempt to compute `{} " + sign + " {}`, which would overflow\", "
            "copy ((*_2).0: usize), move $_b) -> [success: @_next, unwind continue];")
    p.block("((*_2).0: usize) = move ($result.0: usize); _0 = const (); return;")
    addition = complete(p)

    p = reader(text, visitor(text))
    p.block("$_a = discriminant((*_1)); switchInt(move $_a) -> [0: @constant, 1: @dynamic, 2: @element, 3: "
            "@constant, 4: @run, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("element").call("$_a = &mut (((*_1) as Element).0: RegisterId); $within = &mut (((*_1) as Element).3: "
                         "Option<RegisterId>); $_b = &mut _2; $_c = (copy $_a,); $_d = Visit(move $_b, move $_c)")
    p.block("$_a = discriminant((*$within)); switchInt(move $_a) -> [1: @some, 0: @none, otherwise: @bad];")
    p.at("run").block("$reg = &mut (((*_1) as ElementRun).0: RegisterId); goto -> @single;")
    p.at("dynamic").block("$reg = &mut (((*_1) as Dynamic).0: RegisterId); goto -> @single;")
    p.at("constant").block("_0 = const (); goto -> @done;")
    p.at("single").call("$_a = &mut _2; $_b = no_retag copy $reg; $_c = (move $_b,); _0 = Visit(move $_a, move "
                        "$_c)")
    p.block("goto -> @done;")
    p.at("some").call("$_a = &mut (((*$within) as Some).0: RegisterId); $_b = &mut _2; $_c = (copy $_a,); $_d = "
                      "Visit(move $_b, move $_c)")
    p.block("_0 = const (); goto -> @done;")
    p.at("none").block("_0 = const (); goto -> @done;")
    p.at("done").normal("drop(_2)")
    p.block("return;")
    complete(p)

    p = reader(text, uses(text))
    p.block("$_a = discriminant((*_1)); switchInt(move $_a) -> [0: @imm, 1: @binary, 2: @unary, 3: @load, 4: "
            "@store, 5: @commit, 6: @concat, 7: @slice, 8: @mux, 9: @runtime, 10: @captureEvent, 11: @capture, "
            "12: @ext, 13: @call, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("capture").call("$_a = &mut (((*_1) as CombCaptureEnableIfChanged).%old: RegisterId); $after = &mut "
                         "(((*_1) as CombCaptureEnableIfChanged).%new: RegisterId); $_b = &mut _2; $_c = (copy "
                         "$_a,); $_d = Visit(move $_b, move $_c)")
    p.call("$_a = &mut _2; $_b = (copy $after,); $_c = Visit(move $_a, move $_b)")
    p.block("_0 = const (); goto -> @done;")
    p.at("mux").call("$_a = &mut (((*_1) as Mux).%flag: RegisterId); $yes = &mut (((*_1) as Mux).%thenReg: "
                     "RegisterId); $no = &mut (((*_1) as Mux).%elseReg: RegisterId); $_b = &mut _2; $_c = (copy "
                     "$_a,); $_d = Visit(move $_b, move $_c)")
    p.call("$_a = &mut _2; $_b = (copy $yes,); $_c = Visit(move $_a, move $_b)")
    p.call("$_a = &mut _2; $_b = (copy $no,); $_c = Visit(move $_a, move $_b)")
    p.block("_0 = const (); goto -> @done;")
    p.at("call").call("$_a = &mut (((*_1) as Call).1: RegisterId); $args = &mut (((*_1) as Call).2: Vec<(usize, "
                      "RegisterId)>); $_b = &mut _2; $_c = (copy $_a,); $_d = Visit(move $_b, move $_c)")
    p.call("$tuples = Bindings::into_iter(copy $args)")
    p.block("$bindings = move $tuples; goto -> @nextPair;")
    p.at("ext").block("$items = &mut (((*_1) as ExternCall).2: Vec<RegisterId>); goto -> @vector;")
    p.at("captureEvent").block("$items = &mut (((*_1) as CombCaptureEvent).1: Vec<RegisterId>); goto -> @vector;")
    p.at("runtime").block("$items = &mut (((*_1) as RuntimeEvent).1: Vec<RegisterId>); goto -> @vector;")
    p.at("concat").block("$items = &mut (((*_1) as Concat).1: Vec<RegisterId>); goto -> @vector;")
    p.at("store").call("$_a = &mut (((*_1) as Store).1: SIROffset); $source = &mut (((*_1) as Store).3: "
                       "RegisterId); $_b = &mut _2; $_c = Offset::for_each_register_mut::<Visitor>(copy $_a, "
                       "move $_b)")
    p.call("$_a = &mut _2; $_b = (copy $source,); $_c = Visit(move $_a, move $_b)")
    p.block("_0 = const (); goto -> @done;")
    p.at("commit").block("$off = &mut (((*_1) as Commit).2: SIROffset); goto -> @offset;")
    p.at("load").block("$off = &mut (((*_1) as Load).2: SIROffset); goto -> @offset;")
    p.at("slice").block("$operand = &mut (((*_1) as Slice).%sliceUse: RegisterId); goto -> @useOne;")
    p.at("unary").block("$operand = &mut (((*_1) as Unary).%unaryUse: RegisterId); goto -> @useOne;")
    p.at("binary").call("$_a = &mut (((*_1) as Binary).%lhs: RegisterId); $right = &mut (((*_1) as "
                        "Binary).%rhs: RegisterId); $_b = &mut _2; $_c = (copy $_a,); $_d = Visit(move $_b, "
                        "move $_c)")
    p.call("$_a = &mut _2; $_b = (copy $right,); $_c = Visit(move $_a, move $_b)")
    p.block("_0 = const (); goto -> @done;")
    p.at("imm").block("_0 = const (); goto -> @done;")
    p.at("useOne").call("$_a = &mut _2; $_b = no_retag copy $operand; $_c = (move $_b,); $_d = Visit(move $_a, "
                        "move $_c)")
    p.block("_0 = const (); goto -> @done;")
    p.at("offset").call("$_a = no_retag copy $off; $_b = &mut _2; $_c = "
                        "Offset::for_each_register_mut::<Visitor>(move $_a, move $_b)")
    p.block("_0 = const (); goto -> @done;")
    p.at("vector").call("$_a = move $items; $regs = Args::into_iter(move $_a)")
    p.block("$values = move $regs; goto -> @nextReg;")
    p.at("nextReg").call("$_a = &mut $values; $argument = <IterMut<'_, RegisterId> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($argument); switchInt(move $_a) -> [0: @lastReg, 1: @oneReg, otherwise: @bad];")
    p.at("oneReg").call("$_a = move (($argument as Some).0: &mut RegisterId); $_b = &mut _2; $_c = (copy $_a,); "
                        "$_d = Visit(move $_b, move $_c)")
    p.block("goto -> @nextReg;")
    p.at("lastReg").block("_0 = const (); goto -> @done;")
    p.at("nextPair").call("$_a = &mut $bindings; $binding = <IterMut<'_, (usize, RegisterId)> as "
                          "Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($binding); switchInt(move $_a) -> [0: @lastPair, 1: @onePair, otherwise: @bad];")
    p.at("onePair").call("$_a = no_retag copy (($binding as Some).0: &mut (usize, RegisterId)); $_b = &mut "
                         "((*$_a).1: RegisterId); $_c = &mut _2; $_d = (copy $_b,); $_e = Visit(move $_c, move "
                         "$_d)")
    p.block("goto -> @nextPair;")
    p.at("lastPair").block("_0 = const (); goto -> @done;")
    p.at("done").normal("drop(_2)")
    p.block("return;")
    read = complete(p)

    p = reader(text, defs(text))
    p.block("$_a = discriminant((*_1)); switchInt(move $_a) -> [0: @imm, 1: @binary, 2: @unary, 3: @load, 4: "
            "@none, 5: @none, 6: @concat, 7: @slice, 8: @mux, 9: @none, 10: @none, 11: @none, 12: @ext, 13: "
            "@call, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("none").block("_0 = Option::<&mut RegisterId>::None; goto -> @done;")
    p.at("call").block("$maybe = &mut (((*_1) as Call).4: Option<RegisterId>); goto -> @optional;")
    p.at("ext").block("$maybe = &mut (((*_1) as ExternCall).0: Option<RegisterId>); goto -> @optional;")
    p.at("mux").block("$reg = &mut (((*_1) as Mux).%muxDef: RegisterId); goto -> @some;")
    p.at("slice").block("$reg = &mut (((*_1) as Slice).%sliceDef: RegisterId); goto -> @some;")
    p.at("concat").block("$reg = &mut (((*_1) as Concat).0: RegisterId); goto -> @some;")
    p.at("load").block("$reg = &mut (((*_1) as Load).0: RegisterId); goto -> @some;")
    p.at("unary").block("$reg = &mut (((*_1) as Unary).%unaryDef: RegisterId); goto -> @some;")
    p.at("binary").block("$reg = &mut (((*_1) as Binary).%binaryDef: RegisterId); goto -> @some;")
    p.at("imm").block("$reg = &mut (((*_1) as Imm).0: RegisterId); goto -> @some;")
    p.at("some").block("$_a = no_retag copy $reg; _0 = Option::<&mut RegisterId>::Some(move $_a); goto -> @done;")
    p.at("optional").block("$_a = no_retag copy $maybe; _0 = Option::<RegisterId>::as_mut(move $_a) -> [return: "
                           "@done, unwind continue];")
    p.at("done").block("return;")
    write = complete(p)

    p = reader(text, constant(text))
    p.block("$_a = discriminant((*_1)); switchInt(move $_a) -> [0: @fixed, 1: @none, 2: @none, 3: @packed, 4: "
            "@none, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("none").block("_0 = Option::<usize>::None; goto -> @done;")
    p.at("packed").block("$bits = &(((*_1) as PackedElements).%packedField: usize); goto -> @some;")
    p.at("fixed").block("$bits = &(((*_1) as Static).0: usize); goto -> @some;")
    p.at("some").block("$_a = copy (*$bits); _0 = Option::<usize>::Some(move $_a); goto -> @done;")
    p.at("done").block("return;")
    offsets = complete(p)

    p = reader(text, dynamic(text))
    p.block("$_a = discriminant((*_1)); switchInt(move $_a) -> [1: @dynamic, 2: @dynamic, %last: @dynamic, "
            "otherwise: @fixed];")
    p.at("fixed").block("_0 = const false; goto -> @done;")
    p.at("dynamic").block("_0 = const true; goto -> @done;")
    p.at("done").block("return;")
    test = complete(p)
    if {"_2": "ro", "_3": "_bo"}[closure["base"]] != closure["name"]:
        raise ValueError("inconsistent capture in SIR renumbering")
    op = {"AddWithOverflow": "+", "SubWithOverflow": "-"}[addition["arith"]]
    return (closure["name"], op, *(int(read[k]) for k in
            ("lhs", "rhs", "unaryUse", "sliceUse", "flag", "thenReg", "elseReg", "old", "new")),
            *(int(write[k]) for k in ("binaryDef", "unaryDef", "sliceDef", "muxDef")),
            int(offsets["packedField"]), int(test["last"]))


def emit(data):
    (base, op, lhs, rhs, source, slice_, flag, yes, no, old, new,
     binary_def, unary_def, slice_def, mux_def, packed, last) = data
    binary = {0: "_d", 1: "_x", 3: "_y"}
    unary = {0: "_d", 2: "_x"}
    cut = {0: "_d", 1: "_x"}
    mux = {0: "_d", 1: "_c", 2: "_x", 3: "_y"}
    capture = {0: "_old", 1: "_new"}
    return f"""
namespace Optimizer.Projected.RegisterShift

def base (_ro _bo : Nat) := {"_ro" if base == "ro" else "_bo"}
def advance (r off : Nat) := r {op} off
def binary (_d _x _y : Nat) := [{binary[lhs]}, {binary[rhs]}]
def unary (_d _x : Nat) := {unary[source]}
def cut (_d _x : Nat) := {cut[slice_]}
def mux (_d _c _x _y : Nat) := [{mux[flag]}, {mux[yes]}, {mux[no]}]
def capture (_old _new : Nat) := [{capture[old]}, {capture[new]}]
def binaryDst (_d _x _y : Nat) := {binary[binary_def]}
def unaryDst (_d _x : Nat) := {unary[unary_def]}
def sliceDst (_d _x : Nat) := {cut[slice_def]}
def muxDst (_d _c _x _y : Nat) := {mux[mux_def]}
def packed (_offset _stride : Nat) := {("_offset", "_stride")[packed]}
def dynamic (tag : Nat) := tag == 1 || tag == 2 || tag == {last}

theorem relocate_base (r b : Nat) : base r b = r := by rfl
theorem relocate_op (r n : Nat) : advance r n = r + n := by rfl
theorem relocate_binary (d x y : Nat) : binary d x y = [x,y] := by rfl
theorem relocate_unary (d x : Nat) : unary d x = x := by rfl
theorem relocate_slice (d x : Nat) : cut d x = x := by rfl
theorem relocate_mux (d c x y : Nat) : mux d c x y = [c,x,y] := by rfl
theorem relocate_capture (x y : Nat) : capture x y = [x,y] := by rfl
theorem relocate_binary_def (d x y : Nat) : binaryDst d x y = d := by rfl
theorem relocate_unary_def (d x : Nat) : unaryDst d x = d := by rfl
theorem relocate_slice_def (d x : Nat) : sliceDst d x = d := by rfl
theorem relocate_mux_def (d c x y : Nat) : muxDst d c x y = d := by rfl
theorem relocate_packed (k w : Nat) : packed k w = k := by rfl
theorem relocate_dynamic (tag : Nat) : dynamic tag = (tag == 1 || tag == 2 || tag == 4) := by rfl
#print axioms relocate_base
#print axioms relocate_op
#print axioms relocate_binary
#print axioms relocate_unary
#print axioms relocate_slice
#print axioms relocate_mux
#print axioms relocate_binary_def
#print axioms relocate_unary_def
#print axioms relocate_slice_def
#print axioms relocate_mux_def
#print axioms relocate_capture
#print axioms relocate_packed
#print axioms relocate_dynamic
end Optimizer.Projected.RegisterShift
"""
