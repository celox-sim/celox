"""Extract the local packed-scatter mark and sweep, including branch arguments."""

import re

from sir_scatter_rules import complete, reader

PREFIX = "pass_packed_scatter_store::"
PRUNE = PREFIX + "prune_dead_pure_instructions"
KEEP = PRUNE + "::{closure#0}"
DEAD = KEEP + "::{closure#0}"
REGISTER = PRUNE + "::{closure#1}"
PURE = PREFIX + "is_removable_pure"
DEFS = PREFIX + "definition_sites"
ROWS = DEFS + "::{closure#0}"
PAIR = ROWS + "::{closure#0}"
SITE = PAIR + "::{closure#0}"
AT = "instruction_at"
LOOKUP = PREFIX + "defining_instruction"
USES = PREFIX + "instruction_uses"
VISIT = USES + "::{closure#0}"
TERM = PREFIX + "terminator_uses"


def from_source(function, one, path):
    # Include the lifetime on defining_instruction in the exact match.
    source = one(r"(?ms)^fn\s+prune_dead_pure_instructions\(.*?^fn\s+terminator_uses\(.*?^\}", path.read_text())
    source = re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", source))
    expected = """
fn prune_dead_pure_instructions(eu: &mut ExecutionUnit<RegionedAbsoluteAddr>) {
    let defs = definition_sites(eu);
    let mut work = Vec::new();
    for block in eu.blocks.values() {
        work.extend(terminator_uses(&block.terminator));
        for instruction in &block.instructions {
            if SEED is_removable_pure(instruction) {
                work.extend(instruction_uses(instruction));
            }
        }
    }
    let mut live = HashSet::default();
    while let Some(register) = work.pop() {
        if SEEN live.insert(register) {
            continue;
        }
        if let Some(instruction) = defining_instruction(eu, &defs, register) {
            work.extend(instruction_uses(instruction));
        }
    }
    let mut removed_registers = HashSet::default();
    for block in eu.blocks.values_mut() {
        block.instructions.retain(|instruction| {
            let remove = is_removable_pure(instruction)
                && def_reg(instruction).OPTION(|register| COLD live.contains(&register));
            if LOST remove && let Some(register) = def_reg(instruction) {
                removed_registers.insert(register);
            }
            KEEP remove
        });
    }
    eu.register_map
        .retain(|register, _| REGISTER removed_registers.contains(register));
}
fn is_removable_pure(instruction: &SIRInstruction<RegionedAbsoluteAddr>) -> bool {
    PURE instruction.has_side_effects()
}
fn definition_sites(eu: &ExecutionUnit<RegionedAbsoluteAddr>) -> HashMap<RegisterId, DefSite> {
    eu.blocks
        .values()
        .flat_map(|block| {
            block
                .instructions
                .iter()
                .enumerate()
                .filter_map(move |(index, instruction)| {
                    def_reg(instruction).map(|register| {
                        (
                            register,
                            DefSite {
                                block: block.id,
                                index,
                            },
                        )
                    })
                })
        })
        .collect()
}
fn use_counts(eu: &ExecutionUnit<RegionedAbsoluteAddr>) -> HashMap<RegisterId, usize> {
    let mut counts = HashMap::default();
    for block in eu.blocks.values() {
        for instruction in &block.instructions {
            for register in instruction_uses(instruction) {
                *counts.entry(register).or_default() += 1;
            }
        }
        for register in terminator_uses(&block.terminator) {
            *counts.entry(register).or_default() += 1;
        }
    }
    counts
}
fn instruction_at(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    site: DefSite,
) -> Option<&SIRInstruction<RegionedAbsoluteAddr>> {
    eu.blocks.get(&site.block)?.instructions.get(site.index)
}
fn defining_instruction<'a>(
    eu: &'a ExecutionUnit<RegionedAbsoluteAddr>,
    defs: &HashMap<RegisterId, DefSite>,
    register: RegisterId,
) -> Option<&'a SIRInstruction<RegionedAbsoluteAddr>> {
    instruction_at(eu, *defs.get(&register)?)
}
fn instruction_uses(instruction: &SIRInstruction<RegionedAbsoluteAddr>) -> Vec<RegisterId> {
    let mut uses = Vec::new();
    instruction.for_each_use(|register| uses.push(register));
    uses
}
fn terminator_uses(terminator: &SIRTerminator) -> Vec<RegisterId> {
    match terminator {
        SIRTerminator::Jump(_, args) => args.clone(),
        SIRTerminator::Branch {
            cond,
            true_block,
            false_block,
        } => {
            let mut result = vec![*cond];
            result.extend(FIRST.1.iter().copied());
            result.extend(SECOND.1.iter().copied());
            result
        }
        SIRTerminator::Switch { selector, .. } => vec![*selector],
        SIRTerminator::Return | SIRTerminator::Error(_) => Vec::new(),
    }
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    pattern = pattern.replace("SEED", r"(!?)")
    pattern = pattern.replace("SEEN", r"(!?)")
    pattern = pattern.replace("OPTION", r"(is_none_or|is_some_and)")
    pattern = pattern.replace("COLD", r"(!?)")
    pattern = pattern.replace("LOST", r"(!?)")
    pattern = pattern.replace("KEEP", r"(!?)")
    pattern = pattern.replace("REGISTER", r"(!?)")
    pattern = pattern.replace("PURE", r"(!?)")
    pattern = pattern.replace("FIRST", r"(true_block|false_block)")
    pattern = pattern.replace("SECOND", r"(true_block|false_block)")
    return one("^" + pattern + "$", source)


def normalized(text, name):
    p = reader(text, name)
    for old, new in (
        ("std::ops::", ""),
        ("std::slice::", ""),
        ("Range::<usize>", "Span"),
        ("Range<usize>", "Span"),
        ("std::collections::", ""),
        ("std::hash::", ""),
        ("std::option::", ""),
        ("std::vec::", ""),
        ("fxhash::", ""),
        ("celox_sir::", ""),
        ("celox_design::", ""),
        ("optimizer::passes::dataflow::pass_packed_scatter_store::", ""),
        ("RegionedAbsoluteAddrBase<StateObjectId>", "Addr"),
        ("BuildHasherDefault<FxHasher>", "H"),
        ("SIRInstruction<Addr>", "Inst"),
        ("RegisterId", "Id"),
        ("RegisterType", "Ty"),
        ("HashMap<Id, Ty, H>", "Registers"),
        ("HashMap::<Id, Ty, H>", "Registers"),
        ("HashSet::<Id, H>", "Visited"),
        ("HashSet<Id, H>", "Visited"),
        ("Option::<Id>", "Reg"),
        ("Option<Id>", "Reg"),
        ("pass_packed_scatter_store::", "Scatter::"),
        ("Option::<ScatterPlan>", "Out"),
        ("Vec::<Inst>", "Ops"),
        ("Vec<Inst>", "Ops"),
        ("BasicBlock<Addr>", "Block"),
        ("Iter<'_, Inst>", "Rows"),
        ("Scatter::DefSite", "DefSite"),
        ("HashSet::<DefSite, H>", "Sites"),
        ("HashSet<DefSite, H>", "Sites"),
        ("HashMap::<BlockId, Block, H>", "Blocks"),
        ("HashMap<BlockId, Block, H>", "Blocks"),
        ("Vec<(BlockId, BlockId)>", "Pairs"),
        ("Vec::<(BlockId, BlockId)>", "Pairs"),
        ("core::slice::<impl [(BlockId, BlockId)]>", "Labels"),
        ("Iter<'_, (BlockId, BlockId)>", "PairIter"),
        ("Vec::<StaticUpdate>", "Updates"),
        ("Vec<StaticUpdate>", "Updates"),
        ("Option::<(Id, GeneratedBlocks)>", "BranchInfo"),
        ("BasicBlock::<Addr>", "Block"),
        ("Vec::<Id>", "Ids"),
        ("Vec<Id>", "Ids"),
        ("RangeTo::<usize>", "Prefix"),
        ("RangeTo<usize>", "Prefix"),
        ("RangeFrom::<usize>", "Suffix"),
        ("RangeFrom<usize>", "Suffix"),
        ("Option::<&(BlockId, BlockId)>", "PairRef"),
        ("Vec<(Id, Ty)>", "Types"),
        ("HashMap::<Id, DefSite, H>", "Defs"),
        ("HashMap<Id, DefSite, H>", "Defs"),
        ("Values<'_, BlockId, Block>", "Bodies"),
        ("ValuesMut<'_, BlockId, Block>", "BodyRefs"),
        ("Option::<&Inst>", "Row"),
        ("Option<&Inst>", "Row"),
        ("SIRInstruction::<Addr>", "Inst"),
        ("Option<&DefSite>", "Def"),
        ("std::iter::", ""),
        ("Enumerate<Rows>", "Numbered"),
        ("Option<&mut Block>", "Target"),
        ("std::result::", ""),
        ("IntoIter<Id>", "Args"),
        ("Option<&Block>", "Body"),
        ("Option<&mut usize>", "Counter"),
        ("Option::<&usize>", "Borrow"),
        ("Option<DefSite>", "Site"),
        ("HashMap::<Id, usize, H>", "UseCounts"),
        ("HashMap<Id, usize, H>", "UseCounts"),
        ("hash_map::Entry::<'_, Id, usize>", "Entry"),
        ("Scatter::PackedScatterStorePass", "Pass"),
        ("HashMap<AbsoluteAddrBase<StateObjectId>, usize, H>", "Widths"),
    ):
        p.graph = {k: v.replace(old, new) for k, v in p.graph.items()}
    if name in (KEEP, DEAD, REGISTER, PURE):
        p.graph = {k: re.sub(r"_0 = move (_\d+);", r"_0 = Identity(move \1);", v)
                   for k, v in p.graph.items()}
    return p


def from_mir(text):
    p = normalized(text, PRUNE)
    p.normal("$_a = &(*_1); $defs = Scatter::definition_sites(move $_a)")
    p.call("$work = Ids::new()")
    p.call("$_a = &((*_1).1: Blocks); $blocks = Blocks::values(move $_a)")
    p.call("$bodies = <hash_map::Bodies as IntoIterator>::into_iter(move $blocks)")
    p.block("$outer = move $bodies; goto -> @seed;")
    p.at("seed").call("$_a = &mut $outer; $blockOption = <hash_map::Bodies as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($blockOption); switchInt(move $_a) -> [0: @start, 1: @enter, otherwise: "
            "@invalid];")
    p.at("invalid").block("unreachable;")
    p.at("enter").call("$block = copy (($blockOption as Some).0: &Block); $ref = &mut $work; $_a = "
                       "&((*$block).3: SIRTerminator); $inputs = Scatter::terminator_uses(copy $_a)")
    p.call("$_a = <Ids as Extend<Id>>::extend::<Ids>(move $ref, move $inputs)")
    p.call("$_a = &((*$block).2: Ops); $ops = <&Ops as IntoIterator>::into_iter(move $_a)")
    p.block("$rows = move $ops; goto -> @next;")
    p.at("start").call("$live = <Visited as Default>::default()")
    p.block("goto -> @pop;")
    p.at("next").call("$_a = &mut $rows; $row = <Rows as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($row); switchInt(move $_a) -> [0: @seed, 1: @inspect, otherwise: @invalid];")
    p.at("inspect").call("$inst = copy (($row as Some).0: &Inst); $pure = Scatter::is_removable_pure(copy $inst)")
    p.block("switchInt(move $pure) -> [%root: @_next, otherwise: @next];")
    p.call("$regRef = &mut $work; $args = Scatter::instruction_uses(copy $inst)")
    p.call("$_a = <Ids as Extend<Id>>::extend::<Ids>(move $regRef, move $args)")
    p.block("goto -> @next;")

    # Expand each register once, using the block and instruction recorded at its definition.
    p.at("pop").call("$_a = &mut $work; $item = Ids::pop(move $_a)")
    p.block("$_a = discriminant($item); switchInt(move $_a) -> [1: @test, 0: @drop, otherwise: @invalid];")
    p.at("test").call("$id = copy (($item as Some).0: Id); $_a = &mut $live; $fresh = Visited::insert(move $_a, "
                      "copy $id)")
    p.block("switchInt(move $fresh) -> [%skip: @pop, otherwise: @_next];")
    p.call("$_a = &(*_1); $_b = &$defs; $entry = Scatter::defining_instruction(move $_a, copy $_b, copy $id)")
    p.block("$_a = discriminant($entry); switchInt(move $_a) -> [1: @expand, 0: @pop, otherwise: @invalid];")
    p.at("expand").call("$_a = copy (($entry as Some).0: &Inst); $queue = &mut $work; $deps = "
                        "Scatter::instruction_uses(copy $_a)")
    p.call("$_a = <Ids as Extend<Id>>::extend::<Ids>(move $queue, move $deps)")
    p.block("goto -> @pop;")

    # Sweep instructions first, then the register map.
    p.at("drop").call("$removed = <Visited as Default>::default()")
    p.call("$_a = &mut ((*_1).1: Blocks); $targets = Blocks::values_mut(move $_a)")
    p.call("$mutable = <hash_map::BodyRefs as IntoIterator>::into_iter(move $targets)")
    p.block("$sweep = move $mutable; goto -> @scan;")
    p.at("scan").call("$_a = &mut $sweep; $target = <hash_map::BodyRefs as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($target); switchInt(move $_a) -> [0: @trim, 1: @filter, otherwise: @invalid];")
    p.at("filter").call("$_a = move (($target as Some).0: &mut Block); $_b = &mut ((*$_a).2: Ops); $_c = &$live; "
                        "$_d = &mut $removed; $_e = Closure { live: move $_c, removed_registers: move $_d }; $_f "
                        "= Ops::retain::<Closure>(move $_b, move $_e)")
    p.block("goto -> @scan;")
    p.at("trim").call("$_a = &mut ((*_1).2: Registers); $_b = &$removed; $_c = Closure { removed_registers: move "
                      "$_b }; $_d = Registers::retain::<Closure>(move $_a, move $_c)")
    p.call("_0 = const (); drop($removed)")
    p.call("drop($live)")
    p.call("drop($work)")
    p.normal("drop($defs)")
    p.block("return;")
    prune = complete(p)

    p = normalized(text, KEEP)
    p.normal("$pure = Scatter::is_removable_pure(copy _2)")
    p.block("switchInt(move $pure) -> [0: @effect, otherwise: @lookup];")
    p.at("lookup").normal("$result = shared::def_reg::<Addr>(copy _2)")
    p.block("$_a = no_retag copy ((*_1).0: &Visited); $_b = Closure { live: copy $_a }; $remove = "
            "Reg::%missing::<Closure>(move $result, move $_b) -> [return: @mark, unwind continue];")
    p.at("effect").block("$remove = const false; goto -> @mark;")
    p.at("mark").block("$_a = copy $remove; switchInt(move $_a) -> [%insert: @keep, otherwise: @_next];")
    p.normal("$id = shared::def_reg::<Addr>(copy _2)")
    p.block("$_a = discriminant($id); switchInt(move $_a) -> [1: @record, 0: @keep, otherwise: @bad];")
    p.at("record").block("$_a = copy (($id as Some).0: Id); $_b = no_retag copy ((*_1).1: &mut Visited); $_c = "
                         "Visited::insert(copy $_b, copy $_a) -> [return: @keep, unwind continue];")
    p.at("keep").block("$_a = copy $remove; _0 = %retain(move $_a); return;")
    p.at("bad").block("unreachable;")
    keep = complete(p)

    p = normalized(text, DEAD)
    p.normal("$_a = no_retag copy (_1.0: &Visited); $_b = &_2; $seen = Visited::contains::<Id>(copy $_a, copy "
             "$_b)")
    p.block("_0 = %neg(move $seen); return;")
    dead = complete(p)

    p = normalized(text, REGISTER)
    p.normal("$_a = no_retag copy ((*_1).0: &Visited); $removed = Visited::contains::<Id>(copy $_a, copy _2)")
    p.block("_0 = %neg(move $removed); return;")
    reg = complete(p)

    p = normalized(text, PURE)
    p.normal("$effect = effects::<impl Inst>::has_side_effects(copy _1)")
    p.block("_0 = %neg(move $effect); return;")
    pure = complete(p)

    p = normalized(text, DEFS)
    p.normal("$_a = &((*_1).1: Blocks); $bodies = Blocks::values(move $_a)")
    p.normal("$defs = <hash_map::Bodies as Iterator>::flat_map::<FilterMap<Numbered, Closure>, Closure>(move "
             "$bodies, const ZeroSized: Closure)")
    p.normal("_0 = <FlatMap<hash_map::Bodies, FilterMap<Numbered, Closure>, Closure> as "
             "Iterator>::collect::<Defs>(move $defs)")
    p.block("return;")
    complete(p)

    p = normalized(text, ROWS)
    p.normal("$_a = &((*_2).2: Ops); $slice = <Ops as Deref>::deref(move $_a)")
    p.normal("$rows = core::slice::<impl [Inst]>::iter(copy $slice)")
    p.normal("$numbered = <Rows as Iterator>::enumerate(move $rows)")
    p.normal("$_a = Closure { block: copy _2 }; _0 = <Numbered as Iterator>::filter_map::<(Id, DefSite), "
             "Closure>(move $numbered, move $_a)")
    p.block("return;")
    complete(p)

    p = normalized(text, PAIR)
    p.normal("$index = copy (_2.0: usize); $_a = copy (_2.1: &Inst); $def = shared::def_reg::<Addr>(copy $_a)")
    p.normal("$_a = no_retag copy ((*_1).0: &Block); $_b = &$index; $_c = Closure { block: copy $_a, index: move "
             "$_b }; _0 = Reg::map::<(Id, DefSite), Closure>(move $def, move $_c)")
    p.block("return;")
    complete(p)

    p = normalized(text, SITE)
    p.block("$_a = no_retag copy (_1.0: &Block); $_b = copy ((*$_a).0: BlockId); $_c = no_retag copy (_1.1: "
            "&usize); $_d = copy (*$_c); $_e = DefSite { block: move $_b, index: move $_d }; _0 = (copy _2, move "
            "$_e); return;")
    complete(p)

    p = normalized(text, AT)
    p.normal("$_a = &((*_1).1: Blocks); $_b = &(_2.0: BlockId); $found = Blocks::get::<BlockId>(move $_a, copy "
             "$_b)")
    p.normal("$option = <Body as Try>::branch(move $found)")
    p.block("$_a = discriminant($option); switchInt(move $_a) -> [0: @hit, 1: @miss, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("hit").normal("$_a = copy (($option as Continue).0: &Block); $_b = &((*$_a).2: Ops); $ops = <Ops as "
                       "Deref>::deref(move $_b)")
    p.block("$_a = copy (_2.1: usize); _0 = core::slice::<impl [Inst]>::get::<usize>(copy $ops, move $_a) -> "
            "[return: @done, unwind continue];")
    p.at("miss").block("_0 = <Row as FromResidual<Option<!>>>::from_residual(const Option::<!>::None) -> "
                       "[return: @done, unwind continue];")
    p.at("done").block("return;")
    complete(p)

    p = normalized(text, LOOKUP)
    p.normal("$_a = &_3; $found = Defs::get::<Id>(copy _2, copy $_a)")
    p.normal("$site = <Def as Try>::branch(move $found)")
    p.block("$_a = discriminant($site); switchInt(move $_a) -> [0: @hit, 1: @miss, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("hit").block("$_a = copy (($site as Continue).0: &DefSite); $_b = copy (*$_a); _0 = instruction_at(copy "
                      "_1, move $_b) -> [return: @done, unwind continue];")
    p.at("miss").block("_0 = <Row as FromResidual<Option<!>>>::from_residual(const Option::<!>::None) -> "
                       "[return: @done, unwind continue];")
    p.at("done").block("return;")
    complete(p)

    p = normalized(text, USES)
    p.normal("$args = Ids::new()")
    p.call("$_a = &mut $args; $_b = Closure { uses: move $_a }; $_c = effects::<impl "
           "Inst>::for_each_use::<Closure>(copy _1, move $_b)")
    p.block("_0 = move $args; return;")
    complete(p)

    p = normalized(text, VISIT)
    p.normal("$_a = no_retag copy ((*_1).0: &mut Ids); _0 = Ids::push(copy $_a, copy _2)")
    p.block("return;")
    complete(p)

    p = normalized(text, TERM)
    p.block("$_a = discriminant((*_1)); switchInt(move $_a) -> [0: @jump, 1: @branch, 2: @choose, 3: @exit, 4: "
            "@exit, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("exit").block("_0 = Ids::new() -> [return: @done, unwind continue];")
    p.at("choose").normal("$selector = &(((*_1) as Switch).0: Id); $heap = Box::<[Id; 1]>::new_uninit()")
    p.block("$value = copy (*$selector); $pointer = copy ($heap.0: std::boxed::BoxRaw<std::mem::MaybeUninit<[Id; "
            "1]>>) as *const std::mem::MaybeUninit<[Id; 1]> (BoxDerefTransmute); $_a = copy $pointer as *const "
            "() (PtrToPtr); $_b = copy $_a as usize (Transmute); $_c = Sub(const <std::mem::MaybeUninit<[Id; 1]> "
            "as std::mem::SizedTypeProperties>::ALIGN, const 1_usize); $_d = BitAnd(copy $_b, copy $_c); $_e = "
            "Eq(copy $_d, const 0_usize); assert(copy $_e, \"misaligned pointer dereference: address must be a "
            "multiple of {} but is {}\", const <std::mem::MaybeUninit<[Id; 1]> as "
            "std::mem::SizedTypeProperties>::ALIGN, copy $_b) -> [success: @_next, unwind unreachable];")
    p.block("$_a = copy $pointer as *const () (PtrToPtr); $_b = copy $_a as usize (Transmute); $_c = Ne(const "
            "<std::mem::MaybeUninit<[Id; 1]> as std::mem::SizedTypeProperties>::SIZE, const 0_usize); $_d = "
            "Eq(copy $_b, const 0_usize); $_e = BitAnd(copy $_d, copy $_c); $_f = Not(copy $_e); assert(copy "
            "$_f, \"null pointer dereference occurred\") -> [success: @_next, unwind unreachable];")
    p.block("(((*$pointer).1: std::mem::ManuallyDrop<[Id; 1]>).0: [Id; 1]) = [move $value]; _0 = "
            "std::boxed::box_assume_init_into_vec_unsafe::<Id, 1>(copy $heap) -> [return: @done, unwind "
            "continue];")
    p.at("branch").normal("$test = &(((*_1) as Branch).0: Id); $yes = &(((*_1) as Branch).1: (BlockId, Ids)); "
                          "$no = &(((*_1) as Branch).2: (BlockId, Ids)); $allocation = Box::<[Id; "
                          "1]>::new_uninit()")
    p.block("$v = copy (*$test); $ptr = copy ($allocation.0: std::boxed::BoxRaw<std::mem::MaybeUninit<[Id; 1]>>) "
            "as *const std::mem::MaybeUninit<[Id; 1]> (BoxDerefTransmute); $_a = copy $ptr as *const () "
            "(PtrToPtr); $_b = copy $_a as usize (Transmute); $_c = Sub(const <std::mem::MaybeUninit<[Id; 1]> as "
            "std::mem::SizedTypeProperties>::ALIGN, const 1_usize); $_d = BitAnd(copy $_b, copy $_c); $_e = "
            "Eq(copy $_d, const 0_usize); assert(copy $_e, \"misaligned pointer dereference: address must be a "
            "multiple of {} but is {}\", const <std::mem::MaybeUninit<[Id; 1]> as "
            "std::mem::SizedTypeProperties>::ALIGN, copy $_b) -> [success: @_next, unwind unreachable];")
    p.block("$_a = copy $ptr as *const () (PtrToPtr); $_b = copy $_a as usize (Transmute); $_c = Ne(const "
            "<std::mem::MaybeUninit<[Id; 1]> as std::mem::SizedTypeProperties>::SIZE, const 0_usize); $_d = "
            "Eq(copy $_b, const 0_usize); $_e = BitAnd(copy $_d, copy $_c); $_f = Not(copy $_e); assert(copy "
            "$_f, \"null pointer dereference occurred\") -> [success: @_next, unwind unreachable];")
    p.normal("(((*$ptr).1: std::mem::ManuallyDrop<[Id; 1]>).0: [Id; 1]) = [move $v]; $args = "
             "std::boxed::box_assume_init_into_vec_unsafe::<Id, 1>(copy $allocation)")
    p.call("$first = &mut $args; $_a = &((*%arg1).1: Ids); $slice = <Ids as Deref>::deref(move $_a)")
    p.call("$inputs = core::slice::<impl [Id]>::iter(copy $slice)")
    p.call("$copied = <Iter<'_, Id> as Iterator>::copied::<'_, Id>(move $inputs)")
    p.call("$_a = <Ids as Extend<Id>>::extend::<Copied<Iter<'_, Id>>>(move $first, move $copied)")
    p.call("$second = &mut $args; $_a = &((*%arg2).1: Ids); $tail = <Ids as Deref>::deref(move $_a)")
    p.call("$entries = core::slice::<impl [Id]>::iter(copy $tail)")
    p.call("$more = <Iter<'_, Id> as Iterator>::copied::<'_, Id>(move $entries)")
    p.call("$_a = <Ids as Extend<Id>>::extend::<Copied<Iter<'_, Id>>>(move $second, move $more)")
    p.block("_0 = move $args; goto -> @done;")
    p.at("jump").block("$_a = &(((*_1) as Jump).1: Ids); _0 = <Ids as Clone>::clone(copy $_a) -> [return: @done, "
                       "unwind continue];")
    p.at("done").block("return;")
    term = complete(p)

    p = normalized(text, "use_counts")
    p.normal("$counts = <UseCounts as Default>::default()")
    p.call("$_a = &((*_1).1: Blocks); $blocks = Blocks::values(move $_a)")
    p.call("$bodies = <hash_map::Bodies as IntoIterator>::into_iter(move $blocks)")
    p.block("$outer = move $bodies; goto -> @advance;")
    p.at("advance").call("$_a = &mut $outer; $row = <hash_map::Bodies as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($row); switchInt(move $_a) -> [0: @done, 1: @body, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("body").call("$block = copy (($row as Some).0: &Block); $_a = &((*$block).2: Ops); $ops = <&Ops as "
                      "IntoIterator>::into_iter(move $_a)")
    p.block("$rows = move $ops; goto -> @read;")
    p.at("done").block("_0 = move $counts; return;")
    p.at("read").call("$_a = &mut $rows; $inst = <Rows as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($inst); switchInt(move $_a) -> [0: @finish, 1: @inspect, otherwise: @bad];")
    p.at("inspect").call("$_a = copy (($inst as Some).0: &Inst); $ids = Scatter::instruction_uses(copy $_a)")
    p.call("$inputs = <Ids as IntoIterator>::into_iter(move $ids)")
    p.block("$uses = move $inputs; goto -> @operand;")
    p.at("finish").call("$_a = &((*$block).3: SIRTerminator); $args = Scatter::terminator_uses(copy $_a)")
    p.call("$edges = <Ids as IntoIterator>::into_iter(move $args)")
    p.block("$tail = move $edges; goto -> @term;")
    p.at("operand").call("$_a = &mut $uses; $next = <Args as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($next); switchInt(move $_a) -> [0: @dropArgs, 1: @countOp, otherwise: @bad];")
    p.at("countOp").call("$_a = copy (($next as Some).0: Id); $_b = &mut $counts; $entry = UseCounts::entry(move "
                         "$_b, copy $_a)")
    p.call("$count = Entry::or_default(move $entry)")
    p.block("$plus = AddWithOverflow(copy (*$count), const 1_usize); assert(!move ($plus.1: bool), \"attempt to "
            "compute `{} + {}`, which would overflow\", copy (*$count), const 1_usize) -> [success: @_next, "
            "unwind: @_cleanup];")
    p.block("(*$count) = move ($plus.0: usize); goto -> @operand;")
    p.at("dropArgs").block("drop($uses) -> [return: @read, unwind: @_cleanup];")
    p.at("term").call("$_a = &mut $tail; $arg = <Args as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($arg); switchInt(move $_a) -> [0: @dropTerm, 1: @countTerm, otherwise: @bad];")
    p.at("countTerm").call("$_a = copy (($arg as Some).0: Id); $_b = &mut $counts; $target = "
                           "UseCounts::entry(move $_b, copy $_a)")
    p.call("$usesOf = Entry::or_default(move $target)")
    p.block("$sum = AddWithOverflow(copy (*$usesOf), const 1_usize); assert(!move ($sum.1: bool), \"attempt to "
            "compute `{} + {}`, which would overflow\", copy (*$usesOf), const 1_usize) -> [success: @_next, "
            "unwind: @_cleanup];")
    p.block("(*$usesOf) = move ($sum.0: usize); goto -> @term;")
    p.at("dropTerm").block("drop($tail) -> [return: @advance, unwind: @_cleanup];")
    complete(p)

    inverse = {"Not": "!", "Identity": ""}
    zero = {"0": "!", "1": ""}
    edge = {term["yes"]: "true_block", term["no"]: "false_block"}
    return (zero[prune["root"]], zero[prune["skip"]], keep["missing"], inverse[dead["neg"]],
            {"0": "", "1": "!"}[keep["insert"]], inverse[keep["retain"]], inverse[reg["neg"]],
            inverse[pure["neg"]], edge[term["arg1"]], edge[term["arg2"]])


def emit(rules):
    (root, seen, none, live, erase, keep, register, effect, first, last) = rules
    edge = {"true_block": "_yes", "false_block": "_no"}
    return f"""
namespace Optimizer.Projected.Scatter.Prune

def pureRow (effects : Bool) := {effect}effects
def seed (removable : Bool) := {root}removable
def skip (fresh : Bool) := {seen}fresh
def dead (used : Option Bool) := (used.map fun b => {live}b).getD {str(none == "is_none_or").lower()}
def erase (removed : Bool) := {erase}removed
def retain (removed : Bool) := {keep}removed
def keepReg (removed : Bool) := {register}removed
def arguments (_yes _no : List Nat) := {edge[first]} ++ {edge[last]}

theorem pruneScatter_seed : seed false = true := by decide
theorem pruneScatter_seen : skip true = false := by decide
theorem pruneScatter_none : dead none = true := by decide
theorem pruneScatter_live : dead (some true) = false := by decide
theorem pruneScatter_erase : erase true = true := by decide
theorem pruneScatter_keep : retain false = true := by decide
theorem pruneScatter_register : keepReg true = false := by decide
theorem pruneScatter_effect : pureRow true = false := by decide
theorem pruneScatter_true : (arguments [3] [4])[0]? = some 3 := by decide
theorem pruneScatter_false : (arguments [3] [4])[1]? = some 4 := by decide

#print axioms pruneScatter_seed
#print axioms pruneScatter_seen
#print axioms pruneScatter_none
#print axioms pruneScatter_live
#print axioms pruneScatter_erase
#print axioms pruneScatter_keep
#print axioms pruneScatter_register
#print axioms pruneScatter_effect
#print axioms pruneScatter_true
#print axioms pruneScatter_false
end Optimizer.Projected.Scatter.Prune
"""
