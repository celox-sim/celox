"""Read the block edits and conditional edge choices in apply_plan."""

import re

from sir_scatter_rules import complete, nat, reader

APPLY = "pass_packed_scatter_store::apply_plan"
CHECK = APPLY + "::{closure#0}"
FIRST = APPLY + "::{closure#1}"
NEXT = APPLY + "::{closure#2}"


def from_source(function, one, path):
    source = function(path, "apply_plan", messages=("[packed-scatter-store] block={} dead={} benefit={}",))
    expected = """
fn apply_plan(eu: &mut ExecutionUnit<RegionedAbsoluteAddr>, plan: ScatterPlan) {
    let conditional = match (plan.rewrite.condition, plan.new_blocks) {
        (Some(condition), Some(blocks)) => Some((condition, blocks)),
        (None, None) => None,
        _ => return,
    };
    if conditional
        .as_ref()
        .is_some_and(|(_, blocks)| blocks.static_updates.len() SIZE plan.rewrite.static_updates.len())
        || conditional.BRANCH() && TAIL plan.rewrite.static_updates.is_empty()
    {
        return;
    }
    let original = eu.blocks[&plan.block].clone();
    let suffix_start = plan.store_index PLUS plan.store_count;
    eu.register_map.extend(plan.rewrite.registers);
    if let Some((condition, blocks)) = conditional {
        let first_fallback = blocks
            .static_updates
            .first()
            .map_or(blocks.FIRST, |(LEFT)| *decision);
        let mut head = original.instructions[..plan.store_index].to_vec();
        head.extend(plan.rewrite.head);
        eu.blocks.insert(
            plan.block,
            BasicBlock {
                id: plan.block,
                params: original.params,
                instructions: head,
                terminator: SIRTerminator::Branch {
                    cond: condition,
                    true_block: (blocks.HIT, Vec::new()),
                    false_block: (first_fallback, Vec::new()),
                },
            },
        );
        eu.blocks.insert(
            blocks.dynamic_update,
            BasicBlock {
                id: blocks.dynamic_update,
                params: Vec::new(),
                instructions: plan.rewrite.update,
                terminator: SIRTerminator::Jump(blocks.FINISH, Vec::new()),
            },
        );
        for (index, (static_update, (decision_id, update_id))) in plan
            .rewrite
            .static_updates
            .into_iter()
            .zip(blocks.static_updates.iter().copied())
            .enumerate()
        {
            let false_block = blocks
                .static_updates
                .get(index + STEP)
                .map_or(blocks.LAST, |(RIGHT)| *decision);
            eu.blocks.insert(
                decision_id,
                BasicBlock {
                    id: decision_id,
                    params: Vec::new(),
                    instructions: Vec::new(),
                    terminator: SIRTerminator::Branch {
                        cond: static_update.condition,
                        true_block: (update_id, Vec::new()),
                        false_block: (false_block, Vec::new()),
                    },
                },
            );
            eu.blocks.insert(
                update_id,
                BasicBlock {
                    id: update_id,
                    params: Vec::new(),
                    instructions: static_update.stores,
                    terminator: SIRTerminator::Jump(blocks.RETURN, Vec::new()),
                },
            );
        }
        eu.blocks.insert(
            blocks.suffix,
            BasicBlock {
                id: blocks.suffix,
                params: Vec::new(),
                instructions: original.instructions[suffix_start..].to_vec(),
                terminator: original.terminator,
            },
        );
    } else {
        let block = eu.blocks.get_mut(&plan.block).unwrap();
        let mut instructions = original.instructions[..plan.store_index].to_vec();
        instructions.extend(plan.rewrite.head);
        instructions.extend_from_slice(&original.instructions[suffix_start..]);
        block.instructions = instructions;
    }
    if tracing::enabled!(tracing::Level::DEBUG) {
        tracing::debug!(
            "[packed-scatter-store] block={} dead={} benefit={}",
            plan.block.0,
            plan.dead.len(),
            plan.benefit
        );
    }
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    pattern = pattern.replace("SIZE", r"(!=|==)")
    pattern = pattern.replace("BRANCH", r"(is_none|is_some)")
    pattern = pattern.replace("PLUS", r"(\+|-)")
    pattern = pattern.replace("FIRST", r"(suffix|dynamic_update)")
    pattern = pattern.replace("HIT", r"(dynamic_update|suffix)")
    pattern = pattern.replace("FINISH", r"(suffix|dynamic_update)")
    pattern = pattern.replace("STEP", r"(\d+)")
    pattern = pattern.replace("LAST", r"(suffix|dynamic_update)")
    pattern = pattern.replace("RETURN", r"(suffix|dynamic_update)")
    pattern = pattern.replace("TAIL", r"(!?)")
    pattern = pattern.replace("LEFT", r"(decision,_|_,decision)")
    pattern = pattern.replace("RIGHT", r"(decision,_|_,decision)")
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
    ):
        p.graph = {k: v.replace(old, new) for k, v in p.graph.items()}
    # Ignore the Cargo registry path and compiler-assigned allocation ids.
    for k, line in p.graph.items():
        line = re.sub(r"\{closure@[^{}]*?/tracing-[\d.]+/src/macros\.rs:\d+:\d+: \d+:\d+\}", "TraceClosure", line)
        p.graph[k] = re.sub(r"\{alloc\d+: &DefaultCallsite\}", "Site", line)
    return p


def from_mir(text):
    p = normalized(text, APPLY)
    p.block("$dropBlocks = const false; $dropStores = const false; $dropInline = const false; $dropMaybe = const "
            "false; $dropRegs = const false; $dropInfo = const false; $dropHead = const false; $dropParams = "
            "const false; $dropDynamic = const false; $dropStatic = const false; $dropTail = const false; "
            "$dropTerm = const false; $dropStatic = const true; $dropDynamic = const true; $dropHead = const "
            "true; $dropRegs = const true; $_a = copy ((_2.4: Rewrite).3: Reg); $_b = move (_2.5: "
            "Option<GeneratedBlocks>); $dropMaybe = const true; $pair = (move $_a, move $_b); $_c = "
            "discriminant(($pair.0: Reg)); switchInt(move $_c) -> [0: @checkNone, 1: @checkSome, otherwise: "
            "@impossible];")
    p.at("checkSome").block("$_a = discriminant(($pair.1: Option<GeneratedBlocks>)); switchInt(move $_a) -> [1: "
                            "@guarded, 0: @bail, otherwise: @impossible];")
    p.at("bail").block("_0 = const (); $_a = discriminant(($pair.1: Option<GeneratedBlocks>)); switchInt(move "
                       "$_a) -> [1: @early, 0: @forget, otherwise: @impossible];")
    p.at("checkNone").block("$_a = discriminant(($pair.1: Option<GeneratedBlocks>)); switchInt(move $_a) -> [0: "
                            "@direct, 1: @bail, otherwise: @impossible];")
    p.at("direct").block("$dropInfo = const true; $info = BranchInfo::None; goto -> @lengths;")
    p.at("guarded").block("$_a = copy ((($pair.0: Reg) as Some).0: Id); $dropMaybe = const false; $_b = move "
                          "((($pair.1: Option<GeneratedBlocks>) as Some).0: GeneratedBlocks); $_c = (copy $_a, "
                          "copy $_b); $dropInfo = const true; $info = BranchInfo::Some(move $_c); goto -> "
                          "@lengths;")
    p.at("lengths").call("$dropMaybe = const false; $_a = &$info; $guard = BranchInfo::as_ref(move $_a)")
    p.call("$_a = &((_2.4: Rewrite).4: Updates); $_b = Closure { plan__rewrite__static_updates: move $_a }; "
           "$mismatch = Option::<&(Id, GeneratedBlocks)>::is_some_and::<Closure>(move $guard, move $_b)")
    p.block("switchInt(move $mismatch) -> [0: @_next, otherwise: @reject];")
    p.call("$_a = &$info; $noBranch = BranchInfo::%branchMode(move $_a)")
    p.block("switchInt(move $noBranch) -> [0: @clone, otherwise: @_next];")
    p.call("$_a = &((_2.4: Rewrite).4: Updates); $empty = Updates::is_empty(move $_a)")
    p.block("switchInt(move $empty) -> [%requireEmpty: @reject, otherwise: @clone];")
    p.at("reject").block("_0 = const (); drop($info) -> [return: @dispose, unwind: @_cleanup];")

    # Copy the source block before extending the register map.
    p.at("clone").call("$_a = &((*_1).1: Blocks); $_b = &(_2.0: BlockId); $old = <Blocks as "
                       "Index<&BlockId>>::index(move $_a, copy $_b)")
    p.call("$original = <Block as Clone>::clone(copy $old)")
    p.block("$dropTerm = const true; $dropParams = const true; $_a = copy (_2.1: usize); $_b = copy (_2.2: "
            "usize); $total = %sumOp(copy $_a, copy $_b); assert(!move ($total.1: bool), \"attempt to compute `{} "
            "+ {}`, which would overflow\", move $_a, move $_b) -> [success: @_next, unwind: @_cleanup];")
    p.call("$suffixStart = move ($total.0: usize); $_a = &mut ((*_1).2: Registers); $dropRegs = const false; $_b "
           "= move ((_2.4: Rewrite).0: Types); $_c = <Registers as Extend<(Id, Ty)>>::extend::<Types>(move $_a, "
           "move $_b)")
    p.block("$_a = discriminant($info); switchInt(move $_a) -> [1: @conditional, 0: @inline, otherwise: "
            "@impossible];")

    # Install the prefix and primary update.
    p.at("conditional").call("$condition = copy ((($info as Some).0: (Id, GeneratedBlocks)).0: Id); $dropInfo = "
                             "const false; $blocks = move ((($info as Some).0: (Id, GeneratedBlocks)).1: "
                             "GeneratedBlocks); $_a = &($blocks.2: Pairs); $labels = <Pairs as "
                             "Deref>::deref(move $_a)")
    p.call("$first = Labels::first(copy $labels)")
    p.call("$_a = copy ($blocks.%defaultId: BlockId); $fallback = PairRef::map_or::<BlockId, Closure>(move "
           "$first, move $_a, const ZeroSized: Closure)")
    p.call("$_a = &($original.2: Ops); $_b = copy (_2.1: usize); $_c = Prefix { end: move $_b }; $prefixRows = "
           "<Ops as Index<Prefix>>::index(move $_a, move $_c)")
    p.call("$head = <impl [Inst]>::to_vec(copy $prefixRows)")
    p.call("$dropBlocks = const true; $_a = &mut $head; $dropHead = const false; $_b = move ((_2.4: Rewrite).1: "
           "Ops); $_c = <Ops as Extend<Inst>>::extend::<Ops>(move $_a, move $_b)")
    p.call("$table = &mut ((*_1).1: Blocks); $key = copy (_2.0: BlockId); $id = copy (_2.0: BlockId); "
           "$dropParams = const false; $params = move ($original.1: Ids); $dropBlocks = const false; $rows = "
           "move $head; $dynamic = copy ($blocks.%dynamicId: BlockId); $trueArgs = Ids::new()")
    p.call("$yes = (move $dynamic, move $trueArgs); $falseArgs = Ids::new()")
    p.call("$_a = (copy $fallback, move $falseArgs); $_b = Branch { cond: copy $condition, true_block: move "
           "$yes, false_block: move $_a }; $_c = Block { id: move $id, params: move $params, instructions: move "
           "$rows, terminator: move $_b }; $entry = Blocks::insert(move $table, move $key, move $_c)")
    p.call("drop($entry)")
    p.call("$dynamicTable = &mut ((*_1).1: Blocks); $dynamicKey = copy ($blocks.0: BlockId); $dynamicBlock = "
           "copy ($blocks.0: BlockId); $dynamicParams = Ids::new()")
    p.call("$dropDynamic = const false; $body = move ((_2.4: Rewrite).2: Ops); $suffix = copy ($blocks.%joinId: "
           "BlockId); $args = Ids::new()")
    p.call("$_a = Jump(move $suffix, move $args); $_b = Block { id: move $dynamicBlock, params: move "
           "$dynamicParams, instructions: move $body, terminator: move $_a }; $updated = Blocks::insert(move "
           "$dynamicTable, move $dynamicKey, move $_b)")
    p.call("drop($updated)")
    p.call("$dropStatic = const false; $_a = move ((_2.4: Rewrite).4: Updates); $updates = <Updates as "
           "IntoIterator>::into_iter(move $_a)")
    p.call("$dropStores = const true; $_a = &($blocks.2: Pairs); $pairs = <Pairs as Deref>::deref(move $_a)")
    p.call("$pairIter = Labels::iter(copy $pairs)")
    p.call("$copied = <PairIter as Iterator>::copied::<'_, (BlockId, BlockId)>(move $pairIter)")
    p.call("$dropStores = const false; $zipped = <IntoIter<StaticUpdate> as "
           "Iterator>::zip::<Copied<PairIter>>(move $updates, move $copied)")
    p.call("$dropStores = const false; $indexed = <Zip<IntoIter<StaticUpdate>, Copied<PairIter>> as "
           "Iterator>::enumerate(move $zipped)")
    p.call("$iterator = <Enumerate<Zip<IntoIter<StaticUpdate>, Copied<PairIter>>> as "
           "IntoIterator>::into_iter(move $indexed)")
    p.block("$cursor = move $iterator; goto -> @step;")

    # One decision and one store block per peeled key.
    p.at("step").call("$_a = &mut $cursor; $next = <Enumerate<Zip<IntoIter<StaticUpdate>, Copied<PairIter>>> as "
                      "Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($next); switchInt(move $_a) -> [0: @finish, 1: @update, otherwise: @impossible];")
    p.at("impossible").block("unreachable;")
    p.at("update").call("$index = copy ((($next as Some).0: (usize, (StaticUpdate, (BlockId, BlockId)))).0: "
                        "usize); $dropTail = const true; $item = move (((($next as Some).0: (usize, "
                        "(StaticUpdate, (BlockId, BlockId)))).1: (StaticUpdate, (BlockId, BlockId))).0: "
                        "StaticUpdate); $test = copy ((((($next as Some).0: (usize, (StaticUpdate, (BlockId, "
                        "BlockId)))).1: (StaticUpdate, (BlockId, BlockId))).1: (BlockId, BlockId)).0: BlockId); "
                        "$write = copy ((((($next as Some).0: (usize, (StaticUpdate, (BlockId, BlockId)))).1: "
                        "(StaticUpdate, (BlockId, BlockId))).1: (BlockId, BlockId)).1: BlockId); $_a = "
                        "&($blocks.2: Pairs); $places = <Pairs as Deref>::deref(move $_a)")
    p.block("$successor = AddWithOverflow(copy $index, const %stepSize); assert(!move ($successor.1: bool), "
            "\"attempt to compute `{} + {}`, which would overflow\", copy $index, const 1_usize) -> [success: "
            "@_next, unwind: @_cleanup];")
    p.call("$_a = move ($successor.0: usize); $target = Labels::get::<usize>(copy $places, move $_a)")
    p.call("$_a = copy ($blocks.%fallbackId: BlockId); $fail = PairRef::map_or::<BlockId, Closure>(move $target, "
           "move $_a, const ZeroSized: Closure)")
    p.call("$testMap = &mut ((*_1).1: Blocks); $noArgs = Ids::new()")
    p.call("$blank = Ops::new()")
    p.call("$cond = copy ($item.0: Id); $takeArgs = Ids::new()")
    p.call("$selected = (copy $write, move $takeArgs); $skipArgs = Ids::new()")
    p.call("$_a = (copy $fail, move $skipArgs); $_b = Branch { cond: move $cond, true_block: move $selected, "
           "false_block: move $_a }; $_c = Block { id: copy $test, params: move $noArgs, instructions: move "
           "$blank, terminator: move $_b }; $decision = Blocks::insert(move $testMap, copy $test, move $_c)")
    p.call("drop($decision)")
    p.call("$writeMap = &mut ((*_1).1: Blocks); $unused = Ids::new()")
    p.call("$dropTail = const false; $stores = move ($item.1: Ops); $done = copy ($blocks.%returnId: BlockId); "
           "$jumpArgs = Ids::new()")
    p.call("$_a = Jump(move $done, move $jumpArgs); $_b = Block { id: copy $write, params: move $unused, "
           "instructions: move $stores, terminator: move $_a }; $patched = Blocks::insert(move $writeMap, copy "
           "$write, move $_b)")
    p.call("drop($patched)")
    p.block("$dropTail = const false; goto -> @step;")
    p.at("finish").call("drop($cursor)")
    p.call("$suffixMap = &mut ((*_1).1: Blocks); $suffixKey = copy ($blocks.1: BlockId); $suffixId = copy "
           "($blocks.1: BlockId); $suffixParams = Ids::new()")
    p.call("$_a = &($original.2: Ops); $_b = Suffix { start: copy $suffixStart }; $tail = <Ops as "
           "Index<Suffix>>::index(move $_a, move $_b)")
    p.call("$rest = <impl [Inst]>::to_vec(copy $tail)")
    p.call("$dropTerm = const false; $_a = move ($original.3: SIRTerminator); $_b = Block { id: move $suffixId, "
           "params: move $suffixParams, instructions: move $rest, terminator: move $_a }; $last = "
           "Blocks::insert(move $suffixMap, move $suffixKey, move $_b)")
    p.call("drop($last)")
    p.block("$dropBlocks = const false; drop($blocks) -> [return: @trace, unwind: @_cleanup];")

    # No branch, splice in place.
    p.at("inline").call("$_a = &mut ((*_1).1: Blocks); $_b = &(_2.0: BlockId); $hit = "
                        "Blocks::get_mut::<BlockId>(move $_a, copy $_b)")
    p.call("$block = Option::<&mut Block>::unwrap(move $hit)")
    p.call("$_a = &($original.2: Ops); $_b = copy (_2.1: usize); $_c = Prefix { end: move $_b }; $before = <Ops "
           "as Index<Prefix>>::index(move $_a, move $_c)")
    p.call("$extended = <impl [Inst]>::to_vec(copy $before)")
    p.call("$dropInline = const true; $_a = &mut $extended; $dropHead = const false; $_b = move ((_2.4: "
           "Rewrite).1: Ops); $_c = <Ops as Extend<Inst>>::extend::<Ops>(move $_a, move $_b)")
    p.call("$reference = &mut $extended; $_a = &($original.2: Ops); $_b = Suffix { start: copy $suffixStart }; "
           "$after = <Ops as Index<Suffix>>::index(move $_a, move $_b)")
    p.call("$_a = Ops::extend_from_slice(move $reference, copy $after)")
    p.call("$dropInline = const false; $instructions = move $extended; drop(((*$block).2: Ops))")
    p.block("((*$block).2: Ops) = move $instructions; $dropInline = const false; goto -> @trace;")

    # Post-rewrite diagnostics and cleanup.
    p.at("trace").call("$_a = const apply_plan::promoted[6]; $_b = const apply_plan::promoted[5]; $off = <Level "
                       "as PartialOrd<LevelFilter>>::le(move $_a, move $_b)")
    p.block("switchInt(move $off) -> [0: @disabled, otherwise: @_next];")
    p.call("$debug = const apply_plan::promoted[4]; $filter = LevelFilter::current()")
    p.call("$_a = &$filter; $traceOK = <Level as PartialOrd<LevelFilter>>::le(move $debug, move $_a)")
    p.block("switchInt(move $traceOK) -> [0: @disabled, otherwise: @_next];")
    p.call("$_a = const Site; $meta = <DefaultCallsite as Callsite>::metadata(move $_a)")
    p.call("$_a = const Site; $interest = DefaultCallsite::interest(move $_a)")
    p.call("$enabled = tracing::__macro_support::__is_enabled(copy $meta, move $interest)")
    p.block("switchInt(move $enabled) -> [0: @inactive, otherwise: @checkTrace];")
    p.at("checkTrace").call("$_a = &$meta; $_b = TraceClosure { meta: move $_a }; $tracing = get_default::<bool, "
                            "TraceClosure>(move $_b)")
    p.block("goto -> @output;")
    p.at("inactive").block("$tracing = const false; goto -> @output;")
    p.at("disabled").block("$tracing = const false; goto -> @output;")
    p.at("output").block("switchInt(move $tracing) -> [0: @noMsg, otherwise: @showMessage];")
    p.at("showMessage").call("$_a = const apply_plan::promoted[3]; $_b = const apply_plan::promoted[2]; $silent "
                             "= <Level as PartialOrd<LevelFilter>>::le(move $_a, move $_b)")
    p.block("switchInt(move $silent) -> [0: @quiet, otherwise: @_next];")
    p.call("$verbose = const apply_plan::promoted[1]; $current = LevelFilter::current()")
    p.call("$_a = &$current; $record = <Level as PartialOrd<LevelFilter>>::le(move $verbose, move $_a)")
    p.block("switchInt(move $record) -> [0: @quiet, otherwise: @_next];")
    p.call("$_a = const Site; $site = <DefaultCallsite as Callsite>::metadata(move $_a)")
    p.call("$_a = const Site; $field = DefaultCallsite::interest(move $_a)")
    p.call("$traceActive = tracing::__macro_support::__is_enabled(copy $site, move $field)")
    p.block("goto -> @ask;")
    p.at("quiet").block("$traceActive = const false; goto -> @ask;")
    p.at("ask").block("$_a = copy $traceActive; switchInt(move $_a) -> [0: @writeMsg, otherwise: @_next];")
    p.call("$callsite = const apply_plan::promoted[0]; $_a = const Site; $event = <DefaultCallsite as "
           "Callsite>::metadata(move $_a)")
    p.call("$fields = tracing::Metadata::<'_>::fields(copy $event)")
    p.call("$number = &((_2.0: BlockId).0: usize); $_a = &(_2.3: Sites); $removed = Sites::len(move $_a)")
    p.call("$_a = &$removed; $_b = &(_2.6: u128); $values = (move $number, move $_a, move $_b); $_c = no_retag "
           "copy ($values.0: &usize); $blockArg = core::fmt::rt::Argument::<'_>::new_display::<usize>(copy $_c)")
    p.call("$_a = no_retag copy ($values.1: &usize); $deadArg = "
           "core::fmt::rt::Argument::<'_>::new_display::<usize>(copy $_a)")
    p.call("$_a = no_retag copy ($values.2: &u128); $gainArg = "
           "core::fmt::rt::Argument::<'_>::new_display::<u128>(copy $_a)")
    p.call("$_a = [move $blockArg, move $deadArg, move $gainArg]; $_b = const b\"\\x1d[packed-scatter-store] "
           "block=\\xc0\\x06 dead=\\xc0\\t benefit=\\xc0\\x00\"; $_c = &$_a; $msg = Arguments::<'_>::new::<51, 3>(move "
           "$_b, copy $_c)")
    p.call("$_a = &$msg; $_b = copy $_a as &dyn tracing::Value (PointerCoercion(Unsize, AsCast)); $_c = "
           "Option::<&dyn Value>::Some(copy $_b); $_d = [move $_c]; $_e = &$_d; $_f = copy $_e as &[Option<&dyn "
           "tracing::Value>] (PointerCoercion(Unsize, Implicit)); $data = FieldSet::value_set_all(copy $fields, "
           "move $_f)")
    p.call("$_a = (move $data,); $_b = <TraceClosure as Fn<(ValueSet<'_>,)>>::call(move $callsite, move $_a)")
    p.block("goto -> @writeMsg;")
    p.at("writeMsg").block("_0 = const (); goto -> @clean;")
    p.at("noMsg").block("_0 = const (); goto -> @clean;")
    p.at("clean").block("switchInt(copy $dropParams) -> [0: @freeRows, otherwise: @_next];")
    p.block("drop(($original.1: Ids)) -> [return: @freeRows, unwind: @_cleanup];")
    p.at("forget").block("$dropMaybe = const false; goto -> @dispose;")
    p.at("dispose").call("$dropInfo = const false; drop((_2.3: Sites))")
    p.block("drop((_2.4: Rewrite)) -> [return: @end, unwind continue];")
    p.at("end").block("return;")
    p.at("early").block("switchInt(copy $dropMaybe) -> [0: @forget, otherwise: @_next];")
    p.block("drop(((($pair.1: Option<GeneratedBlocks>) as Some).0: GeneratedBlocks)) -> [return: @forget, "
            "unwind: @_cleanup];")
    p.at("freeRows").call("drop(($original.2: Ops))")
    p.block("switchInt(copy $dropTerm) -> [0: @dropResult, otherwise: @_next];")
    p.block("drop(($original.3: SIRTerminator)) -> [return: @dropResult, unwind: @_cleanup];")
    p.at("dropResult").block("$dropTerm = const false; $dropParams = const false; $_a = discriminant($info); "
                             "switchInt(move $_a) -> [1: @release, 0: @release, otherwise: @impossible];")
    p.at("release").call("$dropInfo = const false; drop((_2.3: Sites))")
    p.block("switchInt(copy $dropDynamic) -> [0: @freeHead, otherwise: @_next];")
    p.block("drop(((_2.4: Rewrite).2: Ops)) -> [return: @freeHead, unwind: @_cleanup];")
    p.at("freeHead").block("switchInt(copy $dropStatic) -> [0: @end, otherwise: @_next];")
    p.block("drop(((_2.4: Rewrite).4: Updates)) -> [return: @end, unwind continue];")
    m = complete(p)

    p = normalized(text, CHECK)
    p.normal("$_a = &((*_2).1: GeneratedBlocks); $_b = &((*$_a).2: Pairs); $pairs = Pairs::len(move $_b)")
    p.normal("$_a = no_retag copy (_1.0: &Updates); $updates = Updates::len(copy $_a)")
    p.block("_0 = %size(move $pairs, move $updates); return;")
    check = complete(p)

    p = normalized(text, FIRST)
    p.block("$_a = &((*_2).%edge: BlockId); _0 = copy (*$_a); return;")
    first = complete(p)

    p = normalized(text, NEXT)
    p.block("$_a = &((*_2).%edge: BlockId); _0 = copy (*$_a); return;")
    next = complete(p)

    pair = {"0": "decision,_", "1": "_,decision"}
    block = {"0": "dynamic_update", "1": "suffix"}
    end = {"AddWithOverflow": "+", "SubWithOverflow": "-"}
    return ({"Ne": "!=", "Eq": "=="}[check["size"]], m["branchMode"],
            {"0": "!", "1": ""}[m["requireEmpty"]], end[m["sumOp"]], block[m["defaultId"]],
            pair[first["edge"]], block[m["dynamicId"]], block[m["joinId"]], nat(m["stepSize"]),
            block[m["fallbackId"]], pair[next["edge"]], block[m["returnId"]])


def emit(rules):
    (size, branch, empty, add, miss, first, update, join, step, last, fallback, done) = rules
    choose = {"dynamic_update": "dynamic", "suffix": "suffix"}
    projection = {"decision,_": "fst", "_,decision": "snd"}
    return f"""
namespace Optimizer.Projected.Scatter.Apply

def badCount (labels keys : Nat) := labels {size} keys
def noBranch (conditional : Bool) := {"!" if branch == "is_none" else ""}conditional
def present (isEmpty : Bool) := {empty}isEmpty
def endOf (index count : Nat) := index {add} count
def initialMiss (_dynamic _suffix : Nat) := _{choose[miss]}
def initialPair (p : Nat × Nat) := p.{projection[first]}
def takeDynamic (_dynamic _suffix : Nat) := _{choose[update]}
def dynamicEnd (_dynamic _suffix : Nat) := _{choose[join]}
def following (index : Nat) := index + {step}
def nextMiss (_dynamic _suffix : Nat) := _{choose[last]}
def nextPair (p : Nat × Nat) := p.{projection[fallback]}
def staticEnd (_dynamic _suffix : Nat) := _{choose[done]}

theorem applyScatter_counts : badCount 2 1 = true := by decide
theorem applyScatter_mode : noBranch false = true := by decide
theorem applyScatter_tail : present false = true := by decide
theorem applyScatter_suffix : endOf 4 1 = 5 := by decide
theorem applyScatter_first : initialMiss 2 3 = 3 := by decide
theorem applyScatter_entry : initialPair (1,2) = 1 := by decide
theorem applyScatter_dynamic : takeDynamic 3 6 = 3 := by decide
theorem applyScatter_join : dynamicEnd 2 6 = 6 := by decide
theorem applyScatter_step : following 5 = 6 := by decide
theorem applyScatter_last : nextMiss 1 2 = 2 := by decide
theorem applyScatter_next : nextPair (1,2) = 1 := by decide
theorem applyScatter_done : staticEnd 1 2 = 2 := by decide

#print axioms applyScatter_counts
#print axioms applyScatter_mode
#print axioms applyScatter_tail
#print axioms applyScatter_suffix
#print axioms applyScatter_first
#print axioms applyScatter_entry
#print axioms applyScatter_dynamic
#print axioms applyScatter_join
#print axioms applyScatter_step
#print axioms applyScatter_last
#print axioms applyScatter_next
#print axioms applyScatter_done
end Optimizer.Projected.Scatter.Apply
"""
