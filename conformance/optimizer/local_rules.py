"""Block construction, value routing and distributed stores for local mux splitting."""

import re

from logic_rules import INSTRUCTION
from motion_rules import FULL
from typed_rules import PathReader, blocks, check_inputs

APPLY = "apply_branchify_mux"
DISTRIBUTE = "find_distributed_store"
VAL = {"true_val": "y", "false_val": "n", "dst": "d"}
LABEL = {"true_id": "y", "false_id": "n", "merge_id": "m"}


def from_source(function, one, path):
    src = function(path, APPLY, messages=("branchify target block must exist",))
    one(r"lettrue_id=BlockId\(\*next_block_id\);letfalse_id=BlockId\(\*next_block_id\+1\);"
        r"letmerge_id=BlockId\(\*next_block_id\+2\);\*next_block_id\+=3;", src)
    one(r"letmuttrue_insts=plan\.true_defs\.iter\(\)\.filter\(\|idx\|remove_defs\.contains\(idx\)\)"
        r"\.map\(\|&idx\|original\.instructions\[idx\]\.clone\(\)\)\.collect::<Vec<_>>\(\);"
        r"letmutfalse_insts=plan\.false_defs\.iter\(\)\.filter\(\|idx\|remove_defs\.contains\(idx\)\)"
        r"\.map\(\|&idx\|original\.instructions\[idx\]\.clone\(\)\)\.collect::<Vec<_>>\(\);"
        r"ifletSome\(store\)=&plan\.distributed_store\{true_insts\.push\(store\.true_inst\.clone\(\)\);"
        r"false_insts\.push\(store\.false_inst\.clone\(\)\);\}", src)
    vec = r"=ifplan\.preserve_result\{vec!\[plan\.(\w+)\]\}else\{Vec::new\(\)\};"
    y, n, d, left, right, first, second = one(
        r"let\(muthead_insts,suffix\)=partition_instructions\(original\.instructions,plan\.mux_idx,&remove_defs\);"
        r"letbranch_cond=normalize_branch_condition\(&muteu\.register_map,&muthead_insts,plan\.cond,reg_counter,\);"
        r"lettrue_args" + vec + r"letfalse_args" + vec + r"letmerge_params" + vec +
        r"letmerge_terminator=original\.terminator;"
        r"lethead=BasicBlock\{id:plan\.block_id,params:original\.params,instructions:head_insts,"
        r"terminator:SIRTerminator::Branch\{cond:branch_cond,true_block:\((\w+),Vec::new\(\)\),"
        r"false_block:\((\w+),Vec::new\(\)\),\},\};"
        r"lettrue_block=BasicBlock\{id:true_id,params:Vec::new\(\),instructions:true_insts,"
        r"terminator:SIRTerminator::Jump\((\w+),true_args\),\};"
        r"letfalse_block=BasicBlock\{id:false_id,params:Vec::new\(\),instructions:false_insts,"
        r"terminator:SIRTerminator::Jump\((\w+),false_args\),\};"
        r"letmerge_block=BasicBlock\{id:merge_id,params:merge_params,instructions:suffix,terminator:merge_terminator,\};",
        src)
    one(r"eu\.blocks\.insert\(plan\.block_id,head\);eu\.blocks\.insert\(true_id,true_block\);"
        r"eu\.blocks\.insert\(false_id,false_block\);eu\.blocks\.insert\(merge_id,merge_block\);", src)
    store = function(path, DISTRIBUTE)
    new = r"SIRInstruction::Store\(\*addr,offset\.clone\(\),\*width,(\w+),triggers\.clone\(\),sites\.clone\(\),\),"
    a, b = one(
        r"letstore_idx=mux_idx\+1;letstore=block\.instructions\.get\(store_idx\)\?;matchstore\{"
        r"SIRInstruction::Store\(addr,offset,width,src,triggers,sites\)if\*src==dst=>\{"
        r"Some\(DistributedStore\{idx:store_idx,true_inst:" + new + r"false_inst:" + new +
        r"\}\)\}_=>None,\}\}$", store)
    return (VAL[y], VAL[n], VAL[d], LABEL[left], LABEL[right], LABEL[first], LABEL[second], VAL[a], VAL[b])


def reader(text, name, *, drop_flags=True):
    # Ignore compiler-generated drop flags. All data operands, edge labels,
    # opcodes and field numbers are checked after shortening type paths.
    def short(row):
        if drop_flags:
            row = re.sub(r"_\d+ = const (?:true|false); ", "", row)
        row = re.sub(r"\{closure@[^}]+\}", "C", row)
        for ty in (INSTRUCTION, FULL):
            row = row.replace(ty, "I")
        return (row.replace("celox_sir::", "").replace("celox_design::", "")
                .replace("RegionedAbsoluteAddrBase<StateObjectId>", "A")
                .replace("std::vec::", "")
                .replace("optimizer::passes::control_flow::pass_branchify_mux::", ""))
    return PathReader({k: short(v) for k, v in blocks(text, name).items()})

ADD = ('AddWithOverflow(%mode $x, const %num); assert(!move ($sum.1: bool), '
       '"attempt to compute `{} + {}`, which would overflow", %mode $x, const %num) -> ')
SUM = ADD.replace("%mode", "copy", 1).replace("%mode", "move") + "[success: @_next, unwind: @_cleanup];"


def stores(text):
    check_inputs(text, DISTRIBUTE, block="_1", mux_idx="_2", dst="_3", true_val="_4", false_val="_5")
    p = reader(text, DISTRIBUTE)
    p.block("$sum = " + ADD.replace("%mode", "copy") + "[success: @_next, unwind continue];", x="_2", num="1_usize")
    p.normal("$index = move ($sum.0: usize); $_v = &((*_1).2: Vec<I>); "
             "$xs = <Vec<I> as Deref>::deref(move $_v)")
    p.normal("$slot = core::slice::<impl [I]>::get::<usize>(copy $xs, copy $index)")
    p.normal("$opt = <Option<&I> as Try>::branch(move $slot)")
    p.block("$_d = discriminant($opt); switchInt(move $_d) -> [0: @_next, 1: @missing, otherwise: @bad];")
    p.block("$i = copy (($opt as Continue).0: &I); $_op = discriminant((*$i)); "
            "switchInt(move $_op) -> [4: @_next, otherwise: @reject];")
    fields = ("A", "SIROffset", "usize", "RegisterId", "Vec<TriggerIdWithKind>", "Vec<u32>")
    p.normal("".join(f"$f{n} = &(((*$i) as Store).{n}: {ty}); $r{n} = &$f{n}; " for n, ty in enumerate(fields)) +
             "$_reg = no_retag copy (*$r3); $_d = &_3; $eq = <RegisterId as PartialEq>::eq(copy $_reg, move $_d)")
    p.branch("reject", flag="eq")
    prefix = ""
    for which in ("a", "b"):
        call = p.normal if which == "a" else p.call
        call(prefix + f"${which}Addr = copy (*$f0); ${which}Off = <SIROffset as Clone>::clone(copy $f1)")
        call(f"${which}Width = copy (*$f2); ${which}Tr = <Vec<TriggerIdWithKind> as Clone>::clone(copy $f4)")
        p.call(f"${which}Sites = <Vec<u32> as Clone>::clone(copy $f5)")
        prefix = (f"${which}Inst = SIRInstruction::<A>::Store(move ${which}Addr, move ${which}Off, move ${which}Width, "
                  f"copy ${which}Src, move ${which}Tr, move ${which}Sites); ")
    shape = "pass_branchify_mux::DistributedStore"
    p.block(prefix + "$store = " + shape + " { idx: copy $index, true_inst: move $aInst, false_inst: move $bInst }; "
            "_0 = Option::<" + shape + ">::Some(move $store); goto -> @done;")
    p.at("reject").block("_0 = Option::<" + shape + ">::None; goto -> @done;")
    p.at("missing").block("_0 = <Option<" + shape + "> as FromResidual<Option<!>>>::from_residual("
                          "const Option::<!>::None) -> [return: @done, unwind continue];")
    p.at("done").block("return;")
    p.at("bad").block("unreachable;")
    sources = {"_3": "d", "_4": "y", "_5": "n"}
    return sources[p.bound["aSrc"]], sources[p.bound["bSrc"]]

MAP = "std::collections::HashMap::<BlockId, BasicBlock<A>, BuildHasherDefault<FxHasher>>"
ACCESS = ("$_map = &mut ((*_1).1: std::collections::HashMap<BlockId, BasicBlock<A>, "
          "std::hash::BuildHasherDefault<fxhash::FxHasher>>); ")


def head(p):
    p.bound["trace"] = "_7"
    p.block("$_id = copy (*_5); $yes = BlockId(move $_id); $x = copy (*_5); $sum = " +
            SUM, num="1_usize")
    p.block("$_id = move ($sum.0: usize); $no = BlockId(move $_id); $z = copy (*_5); $last = " +
            SUM.replace("$sum", "$last").replace("$x", "$z").replace("%num", "2_usize"))
    p.block("$_id = move ($last.0: usize); $merge = BlockId(move $_id); $inc = " +
            SUM.replace("$sum", "$inc").replace("move $x", "copy (*_5)").replace("copy $x", "copy (*_5)").replace("%num", "3_usize"))
    p.call("(*_5) = move ($inc.0: usize); " + ACCESS +
           "$_pc = &(_2.0: BlockId); $old = " + MAP + "::remove::<BlockId>(move $_map, copy $_pc)")
    p.call('$_msg = const "branchify target block must exist"; '
           '$orig = Option::<BasicBlock<A>>::expect(move $old, move $_msg)')
    p.option("trace", "remove")
    p.call("$_reg = copy ((_7 as Some).0: RegisterId); $_b = &$orig; $_p = &_2; "
           "$_r = pass_branchify_mux::diagnostics::trace_reg_in_original(copy $_b, copy $_p, copy $_reg)")
    p.block("goto -> @remove;")
    p.at("remove").call("$_b = &$orig; $_r = pass_branchify_mux::remove_block_uses(copy _3, copy $_b)")
    p.call("$_b = &$orig; $_p = &_2; $_d = &(*_4); "
           "$removeDefs = local_mux::removable_defs_after_head_restore(copy $_b, copy $_p, move $_d)")
    p.option("trace", "arms")
    p.call("$_reg = copy ((_7 as Some).0: RegisterId); $_b = &$orig; $_p = &_2; $_d = &$removeDefs; "
           "$_r = pass_branchify_mux::diagnostics::trace_reg_branchify_plan(copy $_b, copy $_p, copy $_d, copy $_reg)")
    p.block("goto -> @arms;")
    p.at("arms")


def instructions(p):
    it = "std::slice::Iter<'_, usize>"
    for field, name in ((6, "left"), (7, "right")):
        p.call(f"$_v = &(_2.{field}: Vec<usize>); ${name}Rows = <Vec<usize> as Deref>::deref(move $_v)")
        p.call(f"${name}Iter = core::slice::<impl [usize]>::iter(copy ${name}Rows)")
        p.call("$_d = &$removeDefs; $_f = C { remove_defs: move $_d }; " +
               f"${name}Chosen = <{it} as Iterator>::filter::<C>(move ${name}Iter, move $_f)")
        p.call("$_v = &($orig.2: Vec<I>); $_f = C { original__instructions: move $_v }; " +
               f"${name}Mapped = <Filter<{it}, C> as Iterator>::map::<I, C>(move ${name}Chosen, move $_f)")
        p.call(f"${name} = <Map<Filter<{it}, C>, C> as Iterator>::collect::<Vec<I>>(move ${name}Mapped)")
    p.block("$o = &(_2.8: std::option::Option<DistributedStore>); $_d = discriminant((*$o)); "
            "switchInt(move $_d) -> [1: @_next, 0: @split, otherwise: @bad];")
    p.call("$store = &(((*$o) as Some).0: DistributedStore); $l = &mut $left; "
           "$_i = &((*$store).1: I); $lstore = <I as Clone>::clone(move $_i)")
    p.call("$_r = Vec::<I>::push(move $l, move $lstore)")
    p.call("$r = &mut $right; $_i = &((*$store).2: I); $rstore = <I as Clone>::clone(move $_i)")
    p.call("$_r = Vec::<I>::push(move $r, move $rstore)")
    p.block("goto -> @split;")
    p.at("split").call("$_xs = move ($orig.2: Vec<I>); $_at = copy (_2.1: usize); $_d = &$removeDefs; "
                       "$pieces = partition_instructions(move $_xs, move $_at, copy $_d)")
    p.call("$pre = move ($pieces.0: Vec<I>); $tail = move ($pieces.1: Vec<I>); "
           "$_types = &mut ((*_1).2: std::collections::HashMap<RegisterId, RegisterType, "
           "std::hash::BuildHasherDefault<fxhash::FxHasher>>); $_h = &mut $pre; "
           "$_cond = copy (_2.3: RegisterId); $normalized = shared::normalize_branch_condition::<A>("
           "copy $_types, copy $_h, move $_cond, copy _6)")

def argument(p, name):
    # One vec![plan.<field>] or an empty vector. Track the register through
    # Box's alignment and null checks into the array and the outgoing Vec.
    p.branch(name + "Empty", flag="_save", prefix="$_save = copy (_2.9: bool); ")
    p.call(f"${name}Box = Box::<[RegisterId; 1]>::new_uninit()")
    ty = "std::mem::MaybeUninit<[RegisterId; 1]>"
    prop = f"<{ty} as std::mem::SizedTypeProperties>"
    p.block(f"${name}Val = copy (_2.%{name}Field: RegisterId); ${name}Ptr = copy (${name}Box.0: "
            f"std::boxed::BoxRaw<{ty}>) as *const {ty} (BoxDerefTransmute); "
            f"$_p = copy ${name}Ptr as *const () (PtrToPtr); $_n = copy $_p as usize (Transmute); "
            f"$_mask = Sub(const {prop}::ALIGN, const 1_usize); $_off = BitAnd(copy $_n, copy $_mask); "
            '$_aligned = Eq(copy $_off, const 0_usize); assert(copy $_aligned, '
            '"misaligned pointer dereference: address must be a multiple of {} but is {}", '
            f"const {prop}::ALIGN, copy $_n) -> [success: @_next, unwind unreachable];")
    p.block(f"$_p = copy ${name}Ptr as *const () (PtrToPtr); $_n = copy $_p as usize (Transmute); "
            f"$_has = Ne(const {prop}::SIZE, const 0_usize); $_zero = Eq(copy $_n, const 0_usize); "
            '$_null = BitAnd(copy $_zero, copy $_has); $_ok = Not(copy $_null); '
            'assert(copy $_ok, "null pointer dereference occurred") -> [success: @_next, unwind unreachable];')
    p.call(f"(((*${name}Ptr).1: std::mem::ManuallyDrop<[RegisterId; 1]>).0: [RegisterId; 1]) = [move ${name}Val]; "
           f"${name} = std::boxed::box_assume_init_into_vec_unsafe::<RegisterId, 1>(copy ${name}Box)")
    p.block(f"goto -> @{name}Join;")
    p.at(name + "Empty").call(f"${name} = Vec::<RegisterId>::new()")
    p.block(f"goto -> @{name}Join;")
    p.at(name + "Join")
    return {"4": "y", "5": "n", "2": "d"}[p.bound[name + "Field"]]


def make_blocks(p):
    p.call("$term = move ($orig.3: SIRTerminator); $id = copy (_2.0: BlockId); "
           "$ps = move ($orig.1: Vec<RegisterId>); $headCode = move $pre; $le = Vec::<RegisterId>::new()")
    p.call("$true = (copy $leftDest, move $le); $re = Vec::<RegisterId>::new()")
    p.call("$false = (copy $rightDest, move $re); $branch = Branch { cond: copy $normalized, "
           "true_block: move $true, false_block: move $false }; $head = BasicBlock::<A> { id: move $id, "
           "params: move $ps, instructions: move $headCode, terminator: move $branch }; "
           "$lp = Vec::<RegisterId>::new()")
    p.call("$_code = move $left; $_args = move $yesArgs; $_k = Jump(copy $trueJoin, move $_args); "
           "$t = BasicBlock::<A> { id: copy $yes, params: move $lp, instructions: move $_code, "
           "terminator: move $_k }; $rp = Vec::<RegisterId>::new()")
    prefix = ("$_code = move $right; $_args = move $noArgs; $_k = Jump(copy $falseJoin, move $_args); "
              "$f = BasicBlock::<A> { id: copy $no, params: move $rp, instructions: move $_code, "
              "terminator: move $_k }; $_params = move $params; $_tail = move $tail; $_last = move $term; "
              "$j = BasicBlock::<A> { id: copy $merge, params: move $_params, instructions: move $_tail, "
              "terminator: move $_last }; ")
    names = {"head": "id", "t": "yes", "f": "no", "j": "merge"}
    for block in names:
        p.call(prefix + f"$_block = &${block}; $_r = pass_branchify_mux::add_block_uses(copy _3, copy $_block)")
        prefix = ""
    for block, key in names.items():
        prior = "move $_pc" if block == "head" else "copy $" + key
        pc = "$_pc = copy (_2.0: BlockId); " if block == "head" else ""
        p.call(ACCESS + pc + f"$_new = move ${block}; ${block}Old = " +
               MAP + f"::insert(move $_map, {prior}, move $_new)")
        p.call(f"drop(${block}Old)")
    labels = {p.bound["yes"]: "y", p.bound["no"]: "n", p.bound["merge"]: "m"}
    return tuple(labels[p.bound[k]] for k in ("leftDest", "rightDest", "trueJoin", "falseJoin"))


def from_mir(text):
    check_inputs(text, APPLY, eu="_1", plan="_2", use_counts="_3", def_blocks="_4",
                 next_block_id="_5", reg_counter="_6", trace_reg="_7")
    p = reader(text, APPLY)
    head(p)
    instructions(p)
    args = tuple(argument(p, name) for name in ("yesArgs", "noArgs", "params"))
    return args + make_blocks(p) + stores(text)

def emit(rules):
    arg_y, arg_n, param, left, right, t, f, store_y, store_n = rules
    return f"""
namespace Optimizer.Projected

def localArg (_d _y _n : Nat) (b : Bool) : Nat := if b then _{arg_y} else _{arg_n}
def localParam (_d _y _n : Nat) : Nat := _{param}
def localDest (_y _n _m : Nat) (b : Bool) : Nat := if b then _{left} else _{right}
def localMerge (_y _n _m : Nat) (b : Bool) : Nat := if b then _{t} else _{f}
def localStore (_d _y _n : Nat) (b : Bool) : Nat := if b then _{store_y} else _{store_n}

theorem local_arg (d y n b) : localArg d y n b = if b then y else n := by rfl
theorem local_param (d y n) : localParam d y n = d := by rfl
theorem local_dest (y n m b) : localDest y n m b = if b then y else n := by rfl
theorem local_merge (y n m b) : localMerge y n m b = m := by cases b <;> rfl
theorem local_store (d y n b) : localStore d y n b = if b then y else n := by rfl

#print axioms local_arg
#print axioms local_param
#print axioms local_dest
#print axioms local_merge
#print axioms local_store
end Optimizer.Projected
"""
