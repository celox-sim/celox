"""Read packed scatter store grouping and placement, including all closure bodies."""

import re

from sir_peel_rules import PLAN, partition, source_partition
from sir_scatter_rules import complete, nat, reader

PART = PLAN + "::{closure#0}"
MASK = PLAN + "::{closure#1}"
GATE = MASK + "::{closure#0}"
FIRST = PLAN + "::{closure#2}"
OTHER = PLAN + "::{closure#3}"
ARRAY = OTHER + "::{closure#0}"
PROTECT = PLAN + "::{closure#8}"
NUMBER = PLAN + "::{closure#9}"
LABEL = PLAN + "::{closure#10}"
STORE = PLAN + "::{closure#11}"
DEAD = PLAN + "::{closure#12}"
ROWS = PLAN + "::{closure#13}"
COST = PLAN + "::{closure#14}"


def from_source(function, one, path):
    source, count = re.subn(source_partition(), "ACCESS", function(path, PLAN))
    if count != 1:
        raise ValueError("expected one scatter partition")
    expected = """
fn plan_store(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    block: &BasicBlock<RegionedAbsoluteAddr>,
    store_index: usize,
    defs: &HashMap<RegisterId, DefSite>,
    uses: &HashMap<RegisterId, usize>,
    unpacked_element_widths: &HashMap<AbsoluteAddr, usize>,
    clear: Option<&HashSet<RegisterId>>,
) -> Option<ScatterPlan> {
    let SIRInstruction::Store(
        _,
        SIROffset::Static(destination_start),
        width,
        packed,
        triggers,
        capture_sites,
    ) = block.instructions.get(store_index)?
    else {
        return None;
    };
    if RULE_EFFECTS_triggers.is_empty() || RULE_CAPTURE_capture_sites.is_empty() || *width RULE_ZERO_ 0 {
        return None;
    }
    destination_start.checked_add(*width)?;
    let store_count = uses.get(packed).copied()?;
    let store_end = store_index.RULE_INDEX_(store_count)?;
    let store_group = block.instructions.get(store_index..store_end)?;
    let mut addresses = Vec::with_capacity(store_count);
    for instruction in store_group {
        let SIRInstruction::Store(
            address,
            SIROffset::Static(candidate_start),
            candidate_width,
            candidate_packed,
            candidate_triggers,
            candidate_capture_sites,
        ) = instruction
        else {
            return None;
        };
        if candidate_start RULE_START_ destination_start
            || candidate_width RULE_WIDTH_ width
            || candidate_packed RULE_PACKED_ packed
            || RULE_TRIGGER_candidate_triggers.is_empty()
            || RULE_OBSERVER_candidate_capture_sites.is_empty()
        {
            return None;
        }
        addresses.push(*address);
    }
    let concat_site = *defs.get(packed)?;
    if concat_site.block RULE_SAMEBLOCK_ block.id || concat_site.index RULE_ORDER_ store_index {
        return None;
    }
    let SIRInstruction::Concat(_, lanes) = instruction_at(eu, concat_site)? else {
        return None;
    };
    if lanes.len() < RULE_MINPARTS_ {
        return None;
    }
    let lane_width = eu.register_map.get(lanes.first()?)?.width();
    if lane_width RULE_NONZERO_ 0
        || lanes
            .iter()
            .any(|lane| eu.register_map.get(lane).map(RegisterType::width) RULE_EQUAL_ Some(lane_width))
        || lane_width.RULE_PRODUCT_(lanes.len())? RULE_TOTAL_ *width
    {
        return None;
    }
    let mut matches = Vec::with_capacity(lanes.len());
    for lane in lanes.iter().rev().copied() {
        matches.push(match_lane(eu, defs, lane, lane_width)?);
    }
    let first = *matches.first()?;
    if clear.RULE_CLEAR_(|known| {
        !known.contains(&first.selector)
            || !known.contains(&first.base.root)
            || first.gate.RULE_GATEMASK_(|gate| !known.contains(&gate))
    }) {
        return None;
    }
    let selector_type = eu.register_map.get(&first.selector)?;
    let selector_width = selector_type.width();
    if selector_width RULE_SELECTOR_ 0 || selector_width RULE_BITS_ 64 || selector_type.is_signed() {
        return None;
    }
    let maximum_key = if selector_width == 64 {
        u64::MAX
    } else {
        (1u64 << selector_width) - 1
    };
    let last_key = first
        .key
        .checked_add(u64::try_from(matches.len().checked_sub(RULE_RANGE_)?).ok()?)?;
    if last_key RULE_LAST_ maximum_key {
        return None;
    }
    let base_start = first.base.offset;
    let base_root = first.base.root;
    let gate = first.gate;
    let value = first.value;
    for (lane, matched) in matches.iter().enumerate() {
        let lane_offset = lane_width.RULE_STRIDE_(lane)?;
        if matched.gate RULE_GATE_ gate
            || matched.selector RULE_KEYREG_ first.selector
            || matched.value RULE_REPLACEMENT_ value
            || matched.key RULE_LITERAL_ first.key.checked_add(u64::try_from(lane).ok()?)?
            || matched.base.root RULE_ROOT_ base_root
            || matched.base.offset RULE_INTERVAL_ base_start.RULE_BASE_(lane_offset)?
        {
            return None;
        }
    }
    if eu.register_map.get(&value)?.width() RULE_SIZE_ lane_width
        || base_start.checked_add(*width)? RULE_PAST_ eu.register_map.get(&base_root)?.width()
    {
        return None;
    }
    let array_element_width = addresses
        .iter()
        .filter_map(|address| {
            unpacked_element_widths
                .get(&address.absolute_addr())
                .copied()
        })
        .next();
    if let Some(element_width) = array_element_width
        && (element_width RULE_ELEMENT_ lane_width
            || destination_start % element_width RULE_ALIGN_ 0
            || addresses.iter().any(|address| {
                unpacked_element_widths
                    .get(&address.absolute_addr())
                    .is_some_and(|&candidate| candidate RULE_CONSISTENT_ element_width)
            }))
    {
        return None;
    }
    if let Some(gate) = gate
        && !matches!(
            eu.register_map.get(&gate),
            Some(RegisterType::Bit {
                width: RULE_GATEWIDTH_,
                signed: RULE_GATESIGNED_
            })
        )
    {
        return None;
    }
    ACCESS
    let protected = matches
        .iter()
        .flat_map(|lane| {
            [
                lane.selector,
                lane.value,
                lane.base.root,
                lane.gate.unwrap_or(lane.selector),
            ]
        })
        .collect::<HashSet<_>>();
    let dead = dead_after_removing_store_sources(eu, defs, uses, *packed, store_count, &protected)?;
    if !dead.contains(&concat_site) {
        return None;
    }
    for lane in &matches {
        let outer = *defs.get(&lane.outer_mux)?;
        let inner = *defs.get(&lane.inner_mux)?;
        if !dead.contains(&outer) || !dead.contains(&inner) {
            return None;
        }
    }
    let rewrite = build_rewrite(
        eu,
        &addresses,
        *destination_start,
        *width,
        lane_width,
        base_root,
        base_start,
        first.selector,
        first.key,
        dynamic_last_key,
        maximum_key,
        value,
        gate,
        &peeled_keys,
        unpacked_element_widths,
    )?;
    let new_blocks = if rewrite.condition.is_some() {
        let max_block = eu.blocks.keys().map(|block| block.0).max().unwrap_or(0);
        let dynamic_update = max_block.checked_add(RULE_DYNAMIC_)?;
        let suffix = max_block.checked_add(RULE_SUFFIX_)?;
        let generated = 2usize.checked_add(rewrite.static_updates.len().checked_mul(RULE_SLOTS_)?)?;
        let last = max_block.checked_add(generated)?;
        if last RULE_LIMIT_ u32::MAX as usize {
            return None;
        }
        let static_updates = (0..rewrite.static_updates.len())
            .map(|index| {
                let decision = max_block.checked_add(RULE_TESTID_ + index * 2)?;
                let update = max_block.checked_add(RULE_WRITEID_ + index * 2)?;
                Some((BlockId(decision), BlockId(update)))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(GeneratedBlocks {
            dynamic_update: BlockId(dynamic_update),
            suffix: BlockId(suffix),
            static_updates,
        })
    } else {
        None
    };
    let mut cost_registers = eu.register_map.clone();
    cost_registers.extend(rewrite.registers.iter().cloned());
    let removed_store_cost = store_group
        .iter()
        .map(|instruction| estimate_clif_cost(instruction, &eu.register_map, false) as u128)
        .fold(0u128, u128::saturating_add);
    let removed_cost = dead
        .iter()
        .map(|site| {
            estimate_clif_cost(instruction_at(eu, *site).unwrap(), &eu.register_map, false) as u128
        })
        .fold(removed_store_cost, u128::saturating_add);
    let instruction_cost = rewrite
        .head
        .iter()
        .chain(rewrite.update.iter())
        .chain(
            rewrite
                .static_updates
                .iter()
                .flat_map(|update| update.stores.iter()),
        )
        .map(|instruction| estimate_clif_cost(instruction, &cost_registers, false) as u128)
        .fold(0u128, u128::saturating_add);
    let control_cost = if rewrite.condition.is_some() {
        (3u128 + 16u128).saturating_mul(1 + rewrite.static_updates.len() as u128)
    } else {
        0
    };
    let introduced_cost = instruction_cost.saturating_add(control_cost);
    if removed_cost RULE_BENEFIT_ introduced_cost {
        return None;
    }
    Some(ScatterPlan {
        block: block.id,
        store_index,
        store_count,
        dead,
        rewrite,
        new_blocks,
        benefit: removed_cost - introduced_cost,
    })
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    pattern = pattern.replace("RULE_EFFECTS_", r"(!?)")
    pattern = pattern.replace("RULE_CAPTURE_", r"(!?)")
    pattern = pattern.replace("RULE_ZERO_", r"(==|!=)")
    pattern = pattern.replace("RULE_INDEX_", r"(checked_add|checked_mul)")
    pattern = pattern.replace("RULE_START_", r"(!=|==)")
    pattern = pattern.replace("RULE_WIDTH_", r"(!=|==)")
    pattern = pattern.replace("RULE_PACKED_", r"(!=|==)")
    pattern = pattern.replace("RULE_TRIGGER_", r"(!?)")
    pattern = pattern.replace("RULE_OBSERVER_", r"(!?)")
    pattern = pattern.replace("RULE_SAMEBLOCK_", r"(!=|==)")
    pattern = pattern.replace("RULE_ORDER_", r"(>=|>)")
    pattern = pattern.replace("RULE_MINPARTS_", r"(\d+)")
    pattern = pattern.replace("RULE_NONZERO_", r"(==|!=)")
    pattern = pattern.replace("RULE_EQUAL_", r"(!=|==)")
    pattern = pattern.replace("RULE_PRODUCT_", r"(checked_mul|checked_add)")
    pattern = pattern.replace("RULE_TOTAL_", r"(!=|==)")
    pattern = pattern.replace("RULE_CLEAR_", r"(is_some_and|is_none_or)")
    pattern = pattern.replace("RULE_GATEMASK_", r"(is_some_and|is_none_or)")
    pattern = pattern.replace("RULE_SELECTOR_", r"(==|!=)")
    pattern = pattern.replace("RULE_BITS_", r"(>|>=)")
    pattern = pattern.replace("RULE_RANGE_", r"(\d+)")
    pattern = pattern.replace("RULE_LAST_", r"(>|>=)")
    pattern = pattern.replace("RULE_STRIDE_", r"(checked_mul|checked_add)")
    pattern = pattern.replace("RULE_GATE_", r"(!=|==)")
    pattern = pattern.replace("RULE_KEYREG_", r"(!=|==)")
    pattern = pattern.replace("RULE_REPLACEMENT_", r"(!=|==)")
    pattern = pattern.replace("RULE_LITERAL_", r"(!=|==)")
    pattern = pattern.replace("RULE_ROOT_", r"(!=|==)")
    pattern = pattern.replace("RULE_INTERVAL_", r"(!=|==)")
    pattern = pattern.replace("RULE_BASE_", r"(checked_add|checked_mul)")
    pattern = pattern.replace("RULE_SIZE_", r"(!=|==)")
    pattern = pattern.replace("RULE_PAST_", r"(>|>=)")
    pattern = pattern.replace("RULE_ELEMENT_", r"(!=|==)")
    pattern = pattern.replace("RULE_ALIGN_", r"(!=|==)")
    pattern = pattern.replace("RULE_CONSISTENT_", r"(!=|==)")
    pattern = pattern.replace("RULE_GATEWIDTH_", r"(\d+)")
    pattern = pattern.replace("RULE_GATESIGNED_", r"(false|true)")
    pattern = pattern.replace("RULE_DYNAMIC_", r"(\d+)")
    pattern = pattern.replace("RULE_SUFFIX_", r"(\d+)")
    pattern = pattern.replace("RULE_SLOTS_", r"(\d+)")
    pattern = pattern.replace("RULE_LIMIT_", r"(>|>=)")
    pattern = pattern.replace("RULE_TESTID_", r"(\d+)")
    pattern = pattern.replace("RULE_WRITEID_", r"(\d+)")
    pattern = pattern.replace("RULE_BENEFIT_", r"(<=|<)")
    return one("^" + pattern + "$", source)


def normalized(text, name):
    p = partition(text) if name == PLAN else reader(text, name)
    for old, new in (
        ("std::ops::", ""),
        ("std::slice::", ""),
        ("core::num::<impl u64>", "Key"),
        ("core::slice::<impl [LaneMatch]>", "Lanes"),
        ("Iter<'_, LaneMatch>", "LaneIter"),
        ("Iter<'_, u64>", "KeyIter"),
        ("Vec<LaneMatch>", "Matches"),
        ("Vec::<LaneMatch>", "Matches"),
        ("<Option<ScatterPlan> as FromResidual<Option<!>>>", "Plan"),
        ("<Option<usize> as Try>", "Size"),
        ("<Option<u64> as Try>", "MaybeKey"),
        ("Range::<usize>", "Span"),
        ("Range<usize>", "Span"),
        ("std::collections::", ""),
        ("std::hash::", ""),
        ("std::option::", ""),
        ("std::vec::", ""),
        ("std::iter::", ""),
        ("fxhash::", ""),
        ("celox_sir::", ""),
        ("celox_design::", ""),
        ("optimizer::passes::dataflow::pass_packed_scatter_store::", ""),
        ("num_bigint::", ""),
        ("RegionedAbsoluteAddrBase<StateObjectId>", "Addr"),
        ("BuildHasherDefault<FxHasher>", "H"),
        ("SIRInstruction::<Addr>", "Inst"),
        ("SIRInstruction<Addr>", "Inst"),
        ("RegisterId", "Id"),
        ("RegisterType", "Ty"),
        ("BinaryOp", "Bin"),
        ("UnaryOp", "Unary"),
        ("HashMap<Id, Ty, H>", "Registers"),
        ("HashMap::<Id, Ty, H>", "Registers"),
        ("HashMap<Id, DefSite, H>", "Defs"),
        ("HashMap::<Id, DefSite, H>", "Defs"),
        ("HashSet::<Id, H>", "Visited"),
        ("HashSet<Id, H>", "Visited"),
        ("ExecutionUnit<Addr>", "EU"),
        ("Iter<'_, Id>", "Parts"),
        ("Option::<Id>", "Reg"),
        ("Option<Id>", "Reg"),
        ("<Option<&Inst> as Try>", "Fetch"),
        ("<Option<&Ty> as Try>", "TypeOf"),
        ("<Option<ExactEquality> as FromResidual<Option<!>>>", "Fail"),
        ("Option::<BigUint>", "Const"),
        ("Option<BigUint>", "Const"),
        ("Option::<&Ty>", "Type"),
        ("Option<&Ty>", "Type"),
        ("Option::<ExactEquality>", "Equality"),
        ("core::slice::<impl [Id]>", "Ids"),
        ("pass_packed_scatter_store::", "Scatter::"),
        ("num_traits::Zero", "Zero"),
        ("std::result::", ""),
        ("std::mem::", ""),
        ("std::convert::", ""),
        ("std::cmp::", ""),
        ("std::fmt::", ""),
        ("Option::<ScatterPlan>", "Out"),
        ("Option<ScatterPlan>", "Out"),
        ("Vec::<Addr>", "Addrs"),
        ("Vec<Addr>", "Addrs"),
        ("Vec::<Inst>", "Ops"),
        ("Vec<Inst>", "Ops"),
        ("core::slice::<impl [Inst]>", "Code"),
        ("core::slice::<impl [Addr]>", "Dests"),
        ("core::slice::<impl [u64]>", "Keys"),
        ("BasicBlock<Addr>", "Block"),
        ("Iter<'_, Inst>", "Rows"),
        ("Iter<'_, Addr>", "DestIter"),
        ("HashMap::<Id, usize, H>", "Counts"),
        ("HashMap<Id, usize, H>", "Counts"),
        ("Scatter::DefSite", "DefSite"),
        ("HashSet::<DefSite, H>", "Sites"),
        ("HashSet<DefSite, H>", "Sites"),
        ("HashMap::<AbsoluteAddrBase<StateObjectId>, usize, H>", "Elements"),
        ("HashMap<AbsoluteAddrBase<StateObjectId>, usize, H>", "Elements"),
        ("<Option<&Id> as Try>", "GetId"),
        ("<Option<&usize> as Try>", "GetSize"),
        ("<Option<&DefSite> as Try>", "GetSite"),
        ("<Option<&LaneMatch> as Try>", "GetMatch"),
        ("<Option<LaneMatch> as Try>", "Match"),
        ("<Option<&[Inst]> as Try>", "GetGroup"),
        ("<Option<Sites> as Try>", "Dead"),
        ("Option::<LaneMatch>", "MaybeLane"),
        ("<usize as TryFrom<u64>>", "Index"),
        ("Result::<usize, TryFromIntError>", "IndexResult"),
        ("<u64 as TryFrom<usize>>", "ToKey"),
        ("Result::<u64, TryFromIntError>", "KeyResult"),
    ):
        p.graph = {k: v.replace(old, new) for k, v in p.graph.items()}
    p.label = "bb0"
    return p


def from_mir(text):
    # The partition reader already followed the cap, prefix, and tail.
    # Reuse those bindings on the incoming and outgoing edges.
    p = normalized(text, PLAN)
    p.normal("$deadLive = const false; $labelsLive = const false; $rewriteLive = const false; $_a = &((*_2).2: "
             "Ops); $ops = <Ops as Deref>::deref(move $_a)")
    p.normal("$current = Code::get::<usize>(copy $ops, copy _3)")
    p.normal("$currentResult = Fetch::branch(move $current)")
    p.block("$_a = discriminant($currentResult); switchInt(move $_a) -> [0: @foundStore, 1: @noStore, otherwise: "
            "@impossible];")
    p.at("impossible").block("unreachable;")
    p.at("foundStore").block("$store = copy (($currentResult as Continue).0: &Inst); $_a = "
                             "discriminant((*$store)); switchInt(move $_a) -> [4: @_next, otherwise: @notStatic];")
    p.block("$_a = discriminant((((*$store) as Store).1: SIROffset)); switchInt(move $_a) -> [0: @_next, "
            "otherwise: @notStatic];")
    p.normal("$start = &(((((*$store) as Store).1: SIROffset) as Static).0: usize); $storeWidth = &(((*$store) "
             "as Store).2: usize); $packed = &(((*$store) as Store).3: Id); $_a = &(((*$store) as Store).4: "
             "Vec<TriggerIdWithKind>); $captures = &(((*$store) as Store).5: Vec<u32>); $noTriggers = "
             "Vec::<TriggerIdWithKind>::is_empty(copy $_a)")
    p.block("switchInt(move $noTriggers) -> [%guardEffects: @observed, otherwise: @_next];")
    p.normal("$noCaptures = Vec::<u32>::is_empty(copy $captures)")
    p.block("switchInt(move $noCaptures) -> [%guardCapture: @observed, otherwise: @_next];")
    p.block("$_a = copy (*$storeWidth); $_b = %guardZero(move $_a, const 0_usize); switchInt(move $_b) -> [0: "
            "@_next, otherwise: @observed];")
    p.normal("$_a = copy (*$start); $_b = copy (*$storeWidth); $extent = U::checked_add(move $_a, move $_b)")
    p.normal("$extentResult = Size::branch(move $extent)")
    p.block("$_a = discriminant($extentResult); switchInt(move $_a) -> [0: @bounded, 1: @pastEnd, otherwise: "
            "@impossible];")
    p.at("noStore").block("_0 = Plan::from_residual(const Option::<!>::None) -> [return: @finish, unwind "
                          "continue];")
    p.at("notStatic").block("_0 = Out::None; goto -> @finish;")
    p.at("observed").block("_0 = Out::None; goto -> @finish;")
    p.at("bounded").normal("$_a = copy (($extentResult as Continue).0: usize); $useCount = "
                           "Counts::get::<Id>(copy _5, copy $packed)")
    p.normal("$uses = Option::<&usize>::copied(move $useCount)")
    p.normal("$usesResult = Size::branch(move $uses)")
    p.block("$_a = discriminant($usesResult); switchInt(move $_a) -> [0: @sizeGroup, 1: @noUses, otherwise: "
            "@impossible];")
    p.at("pastEnd").block("_0 = Plan::from_residual(const Option::<!>::None) -> [return: @finish, unwind "
                          "continue];")
    p.at("sizeGroup").normal("$count = copy (($usesResult as Continue).0: usize); $storeEnd = "
                             "U::%guardIndex(copy _3, copy $count)")
    p.normal("$storeEndResult = Size::branch(move $storeEnd)")
    p.block("$_a = discriminant($storeEndResult); switchInt(move $_a) -> [0: @loadGroup, 1: @groupOverflow, "
            "otherwise: @impossible];")
    p.at("noUses").block("_0 = Plan::from_residual(const Option::<!>::None) -> [return: @finish, unwind "
                         "continue];")
    p.at("loadGroup").normal("$exclusiveEnd = copy (($storeEndResult as Continue).0: usize); $_a = &((*_2).2: "
                             "Ops); $opsRef = <Ops as Deref>::deref(move $_a)")
    p.normal("$_a = Span { start: copy _3, end: copy $exclusiveEnd }; $stores = Code::get::<Span>(copy $opsRef, "
             "move $_a)")
    p.normal("$groupResult = GetGroup::branch(move $stores)")
    p.block("$_a = discriminant($groupResult); switchInt(move $_a) -> [0: @startGroup, 1: @noGroup, otherwise: "
            "@impossible];")
    p.at("groupOverflow").block("_0 = Plan::from_residual(const Option::<!>::None) -> [return: @finish, unwind "
                                "continue];")
    p.at("startGroup").normal("$group = copy (($groupResult as Continue).0: &[Inst]); $addresses = "
                              "Addrs::with_capacity(copy $count)")
    p.call("$storeCursor = <&[Inst] as IntoIterator>::into_iter(copy $group)")
    p.block("$storeLoop = move $storeCursor; goto -> @scanStores;")
    p.at("noGroup").block("_0 = Plan::from_residual(const Option::<!>::None) -> [return: @finish, unwind "
                          "continue];")
    p.at("scanStores").call("$_a = &mut $storeLoop; $item = <Rows as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($item); switchInt(move $_a) -> [0: @getDef, 1: @candidateStore, otherwise: "
            "@impossible];")

    # Require a group of identical plain stores.
    p.at("candidateStore").block("$candidate = copy (($item as Some).0: &Inst); $_a = "
                                 "discriminant((*$candidate)); switchInt(move $_a) -> [4: @_next, otherwise: "
                                 "@notStore];")
    p.block("$_a = discriminant((((*$candidate) as Store).1: SIROffset)); switchInt(move $_a) -> [0: @_next, "
            "otherwise: @notStore];")
    p.call("$address = &(((*$candidate) as Store).0: Addr); $_a = &(((((*$candidate) as Store).1: SIROffset) as "
           "Static).0: usize); $candidateWidth = &(((*$candidate) as Store).2: usize); $candidatePacked = "
           "&(((*$candidate) as Store).3: Id); $candidateTriggers = &(((*$candidate) as Store).4: "
           "Vec<TriggerIdWithKind>); $candidateCaptures = &(((*$candidate) as Store).5: Vec<u32>); $_b = &$_a; "
           "$_c = &$start; $differentStart = <&usize as PartialEq>::%guardStart(move $_b, move $_c)")
    p.block("switchInt(move $differentStart) -> [0: @_next, otherwise: @notIdentical];")
    p.call("$_a = &$candidateWidth; $_b = &$storeWidth; $differentWidth = <&usize as "
           "PartialEq>::%guardWidth(move $_a, move $_b)")
    p.block("switchInt(move $differentWidth) -> [0: @_next, otherwise: @notIdentical];")
    p.call("$_a = &$candidatePacked; $_b = &$packed; $differentPacked = <&Id as PartialEq>::%guardPacked(move "
           "$_a, move $_b)")
    p.block("switchInt(move $differentPacked) -> [0: @_next, otherwise: @notIdentical];")
    p.call("$plain = Vec::<TriggerIdWithKind>::is_empty(copy $candidateTriggers)")
    p.block("switchInt(move $plain) -> [%guardTrigger: @notIdentical, otherwise: @_next];")
    p.call("$passive = Vec::<u32>::is_empty(copy $candidateCaptures)")
    p.block("switchInt(move $passive) -> [%guardObserver: @notIdentical, otherwise: @_next];")
    p.call("$_a = &mut $addresses; $_b = copy (*$address); $_c = Addrs::push(move $_a, move $_b)")
    p.block("goto -> @scanStores;")
    p.at("getDef").call("$concatDef = HashMap::<Id, DefSite, H>::get::<Id>(copy _4, copy $packed)")
    p.call("$concatResult = GetSite::branch(move $concatDef)")
    p.block("$_a = discriminant($concatResult); switchInt(move $_a) -> [0: @checkSite, 1: @noDef, otherwise: "
            "@impossible];")
    p.at("notStore").block("_0 = Out::None; goto -> @dropAddresses;")
    p.at("notIdentical").block("_0 = Out::None; goto -> @dropAddresses;")

    # Recover the defining concat and common lane width.
    p.at("checkSite").call("$_a = copy (($concatResult as Continue).0: &DefSite); $concatSite = copy (*$_a); $_b "
                           "= &($concatSite.0: BlockId); $_c = &((*_2).0: BlockId); $before = <BlockId as "
                           "PartialEq>::%guardSameBlock(move $_b, move $_c)")
    p.block("switchInt(move $before) -> [0: @_next, otherwise: @wrongBlock];")
    p.block("$_a = copy ($concatSite.1: usize); $_b = %guardOrder(move $_a, copy _3); switchInt(move $_b) -> [0: "
            "@_next, otherwise: @wrongBlock];")
    p.call("$getConcat = instruction_at(copy _1, copy $concatSite)")
    p.call("$fetchConcat = Fetch::branch(move $getConcat)")
    p.block("$_a = discriminant($fetchConcat); switchInt(move $_a) -> [0: @getParts, 1: @noSource, otherwise: "
            "@impossible];")
    p.at("noDef").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropAddresses;")
    p.at("wrongBlock").block("_0 = Out::None; goto -> @dropAddresses;")
    p.at("getParts").block("$concat = copy (($fetchConcat as Continue).0: &Inst); $_a = "
                           "discriminant((*$concat)); switchInt(move $_a) -> [6: @lengthCheck, otherwise: "
                           "@notConcat];")
    p.at("noSource").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropAddresses;")
    p.at("notConcat").block("_0 = Out::None; goto -> @dropAddresses;")
    p.at("lengthCheck").call("$parts = &(((*$concat) as Concat).1: Vec<Id>); $partCount = Vec::<Id>::len(copy "
                             "$parts)")
    p.block("$_a = Lt(move $partCount, const %guardMinParts); switchInt(move $_a) -> [0: @typeLookup, otherwise: "
            "@shortGroup];")
    p.at("shortGroup").block("_0 = Out::None; goto -> @dropAddresses;")
    p.at("typeLookup").call("$types = &((*_1).2: Registers); $partList = <Vec<Id> as Deref>::deref(copy $parts)")
    p.call("$firstPart = Ids::first(copy $partList)")
    p.call("$partResult = GetId::branch(move $firstPart)")
    p.block("$_a = discriminant($partResult); switchInt(move $_a) -> [0: @firstType, 1: @emptyParts, otherwise: "
            "@impossible];")
    p.at("firstType").call("$_a = copy (($partResult as Continue).0: &Id); $getType = Registers::get::<Id>(move "
                           "$types, copy $_a)")
    p.call("$typeResult = TypeOf::branch(move $getType)")
    p.block("$_a = discriminant($typeResult); switchInt(move $_a) -> [0: @partWidth, 1: @noType, otherwise: "
            "@impossible];")
    p.at("emptyParts").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropAddresses;")
    p.at("partWidth").call("$_a = copy (($typeResult as Continue).0: &Ty); $width = Ty::width(copy $_a)")
    p.block("$_a = %guardNonzero(copy $width, const 0_usize); switchInt(move $_a) -> [0: @_next, otherwise: "
            "@wrongLength];")
    p.call("$checkParts = <Vec<Id> as Deref>::deref(copy $parts)")
    p.call("$checkIter = Ids::iter(copy $checkParts)")
    p.call("$_a = &mut $checkIter; $_b = &$width; $_c = Closure { eu: copy _1, lane_width: move $_b }; $uneven = "
           "<Parts as Iterator>::any::<Closure>(move $_a, move $_c)")
    p.block("switchInt(move $uneven) -> [0: @_next, otherwise: @wrongLength];")
    p.call("$factor = Vec::<Id>::len(copy $parts)")
    p.call("$coveredBits = U::%guardProduct(copy $width, move $factor)")
    p.call("$coveredResult = Size::branch(move $coveredBits)")
    p.block("$_a = discriminant($coveredResult); switchInt(move $_a) -> [0: @checkLength, 1: @tooLong, "
            "otherwise: @impossible];")
    p.at("noType").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropAddresses;")
    p.at("checkLength").block("$_a = copy (($coveredResult as Continue).0: usize); $_b = copy (*$storeWidth); "
                              "$_c = %guardTotal(copy $_a, move $_b); switchInt(move $_c) -> [0: @_next, "
                              "otherwise: @wrongLength];")
    p.call("$partCapacity = Vec::<Id>::len(copy $parts)")
    p.call("$matches = Matches::with_capacity(move $partCapacity)")
    p.call("$laneList = <Vec<Id> as Deref>::deref(copy $parts)")
    p.call("$partIter = Ids::iter(copy $laneList)")
    p.call("$reverseParts = <Parts as Iterator>::rev(move $partIter)")
    p.call("$copied = <Rev<Parts> as Iterator>::copied::<'_, Id>(move $reverseParts)")
    p.call("$allParts = <Copied<Rev<Parts>> as IntoIterator>::into_iter(move $copied)")
    p.block("$partLoop = move $allParts; goto -> @matchLoop;")
    p.at("tooLong").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropAddresses;")
    p.at("wrongLength").block("_0 = Out::None; goto -> @dropAddresses;")

    # Collect matches in reverse concat order.
    p.at("matchLoop").call("$_a = &mut $partLoop; $nextPart = <Copied<Rev<Parts>> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($nextPart); switchInt(move $_a) -> [0: @clearCheck, 1: @matchOne, otherwise: "
            "@impossible];")
    p.at("matchOne").call("$_a = copy (($nextPart as Some).0: Id); $out = &mut $matches; $matchLane = "
                          "match_lane(copy _1, copy _4, copy $_a, copy $width)")
    p.call("$matchResult = Match::branch(move $matchLane)")
    p.block("$_a = discriminant($matchResult); switchInt(move $_a) -> [0: @saveMatch, 1: @noMatch, otherwise: "
            "@impossible];")
    p.at("clearCheck").call("$_a = &$matches; $matchList = <Matches as Deref>::deref(move $_a)")
    p.call("$firstMatch = Lanes::first(copy $matchList)")
    p.call("$firstResult = GetMatch::branch(move $firstMatch)")
    p.block("$_a = discriminant($firstResult); switchInt(move $_a) -> [0: @selectFirst, 1: @noFirst, otherwise: "
            "@impossible];")
    p.at("saveMatch").call("$_a = copy (($matchResult as Continue).0: LaneMatch); $_b = Matches::push(move $out, "
                           "copy $_a)")
    p.block("goto -> @matchLoop;")
    p.at("noMatch").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")
    p.at("selectFirst").call("$_a = copy (($firstResult as Continue).0: &LaneMatch); $first = copy (*$_a); $_b = "
                             "&($first.0: Reg); $_c = &($first.1: Id); $_d = &(($first.4: BitSlice).0: Id); $_e "
                             "= Closure { first__gate: move $_b, first__selector: move $_c, first__base__root: "
                             "move $_d }; $unsafe = Option::<&Visited>::%guardClear::<Closure>(copy _7, move $_e)")
    p.block("switchInt(move $unsafe) -> [0: @typeSelector, otherwise: @rejectClear];")
    p.at("noFirst").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")
    p.at("rejectClear").block("_0 = Out::None; goto -> @reject;")

    # Reject signed selectors and unrepresentable keys.
    p.at("typeSelector").call("$_a = &((*_1).2: Registers); $_b = &($first.1: Id); $getSelector = "
                              "Registers::get::<Id>(move $_a, copy $_b)")
    p.call("$selectorResult = TypeOf::branch(move $getSelector)")
    p.block("$_a = discriminant($selectorResult); switchInt(move $_a) -> [0: @selectorBits, 1: @noSelector, "
            "otherwise: @impossible];")
    p.at("selectorBits").call("$ty = copy (($selectorResult as Continue).0: &Ty); $keyWidth = Ty::width(copy $ty)")
    p.block("$_a = %guardSelector(copy $keyWidth, const 0_usize); switchInt(move $_a) -> [0: @_next, otherwise: "
            "@rejectType];")
    p.block("$_a = %guardBits(copy $keyWidth, const 64_usize); switchInt(move $_a) -> [0: @_next, otherwise: "
            "@rejectType];")
    p.call("$signed = Ty::is_signed(copy $ty)")
    p.block("switchInt(move $signed) -> [0: @_next, otherwise: @rejectType];")
    p.block("$_a = Eq(copy $keyWidth, const 64_usize); switchInt(move $_a) -> [0: @makeMax, otherwise: "
            "@fullSelector];")
    p.at("noSelector").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")
    p.at("rejectType").block("_0 = Out::None; goto -> @reject;")
    p.at("fullSelector").block("$maxKey = const Key::MAX; goto -> @checkLast;")
    p.at("makeMax").block("$_a = Lt(copy $keyWidth, const 64_usize); assert(move $_a, \"attempt to shift left by "
                          "`{}`, which would overflow\", copy $keyWidth) -> [success: @_next, unwind: @_cleanup];")
    p.block("$_a = Shl(const 1_u64, copy $keyWidth); $subtract = SubWithOverflow(copy $_a, const 1_u64); "
            "assert(!move ($subtract.1: bool), \"attempt to compute `{} - {}`, which would overflow\", move $_a, "
            "const 1_u64) -> [success: @_next, unwind: @_cleanup];")
    p.block("$maxKey = move ($subtract.0: u64); goto -> @checkLast;")
    p.at("checkLast").call("$firstLiteral = copy ($first.2: u64); $_a = &$matches; $matchLength = "
                           "Matches::len(move $_a)")
    p.call("$distance = U::checked_sub(move $matchLength, const %guardRange)")
    p.call("$distanceResult = Size::branch(move $distance)")
    p.block("$_a = discriminant($distanceResult); switchInt(move $_a) -> [0: @convertDistance, 1: @noDistance, "
            "otherwise: @impossible];")
    p.at("convertDistance").call("$_a = copy (($distanceResult as Continue).0: usize); $convertSpan = "
                                 "ToKey::try_from(copy $_a)")
    p.call("$spanKey = KeyResult::ok(move $convertSpan)")
    p.call("$spanKeyResult = MaybeKey::branch(move $spanKey)")
    p.block("$_a = discriminant($spanKeyResult); switchInt(move $_a) -> [0: @addDistance, 1: @noSpan, otherwise: "
            "@impossible];")
    p.at("noDistance").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")
    p.at("addDistance").call("$_a = copy (($spanKeyResult as Continue).0: u64); $addSpan = Key::checked_add(move "
                             "$firstLiteral, copy $_a)")
    p.call("$lastResult = MaybeKey::branch(move $addSpan)")
    p.block("$_a = discriminant($lastResult); switchInt(move $_a) -> [0: @verifyRange, 1: @outOfRange, "
            "otherwise: @impossible];")
    p.at("noSpan").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")
    p.at("verifyRange").block("$_a = copy (($lastResult as Continue).0: u64); $_b = copy $maxKey; $_c = "
                              "%guardLast(copy $_a, move $_b); switchInt(move $_c) -> [0: @beginUniform, "
                              "otherwise: @tooLarge];")
    p.at("outOfRange").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")
    p.at("tooLarge").block("_0 = Out::None; goto -> @reject;")
    p.at("beginUniform").call("$baseStart = copy (($first.4: BitSlice).1: usize); $root = copy (($first.4: "
                              "BitSlice).0: Id); $gate = copy ($first.0: Reg); $value = copy ($first.3: Id); $_a "
                              "= &$matches; $uniformList = <Matches as Deref>::deref(move $_a)")
    p.call("$uniformIter = Lanes::iter(copy $uniformList)")
    p.call("$enumerated = <LaneIter as Iterator>::enumerate(move $uniformIter)")
    p.call("$uniformCursor = <Enumerate<LaneIter> as IntoIterator>::into_iter(move $enumerated)")
    p.block("$uniformLoop = move $uniformCursor; goto -> @compareEach;")

    # Require uniform gates, replacements and adjacent slices.
    p.at("compareEach").call("$_a = &mut $uniformLoop; $nextMatch = <Enumerate<LaneIter> as Iterator>::next(copy "
                             "$_a)")
    p.block("$_a = discriminant($nextMatch); switchInt(move $_a) -> [0: @checkReplacement, 1: @uniformOne, "
            "otherwise: @impossible];")
    p.at("uniformOne").call("$index = copy ((($nextMatch as Some).0: (usize, &LaneMatch)).0: usize); $matched = "
                            "copy ((($nextMatch as Some).0: (usize, &LaneMatch)).1: &LaneMatch); $relative = "
                            "U::%guardStride(copy $width, copy $index)")
    p.call("$relativeResult = Size::branch(move $relative)")
    p.block("$_a = discriminant($relativeResult); switchInt(move $_a) -> [0: @compareHeader, 1: @multiplyFail, "
            "otherwise: @impossible];")
    p.at("checkReplacement").call("$_a = &((*_1).2: Registers); $_b = &$value; $getValue = "
                                  "Registers::get::<Id>(move $_a, copy $_b)")
    p.call("$valueResult = TypeOf::branch(move $getValue)")
    p.block("$_a = discriminant($valueResult); switchInt(move $_a) -> [0: @verifyValue, 1: @noValue, otherwise: "
            "@impossible];")
    p.at("compareHeader").call("$delta = copy (($relativeResult as Continue).0: usize); $_a = &((*$matched).0: "
                               "Reg); $_b = &$gate; $otherGate = <Reg as PartialEq>::%guardGate(move $_a, move "
                               "$_b)")
    p.block("switchInt(move $otherGate) -> [0: @_next, otherwise: @mismatch];")
    p.call("$_a = &((*$matched).1: Id); $_b = &($first.1: Id); $otherSelector = <Id as "
           "PartialEq>::%guardKeyReg(move $_a, move $_b)")
    p.block("switchInt(move $otherSelector) -> [0: @_next, otherwise: @mismatch];")
    p.call("$_a = &((*$matched).3: Id); $_b = &$value; $otherValue = <Id as PartialEq>::%guardReplacement(move "
           "$_a, move $_b)")
    p.block("switchInt(move $otherValue) -> [0: @_next, otherwise: @mismatch];")
    p.call("$matchedKey = copy ((*$matched).2: u64); $initialKey = copy ($first.2: u64); $convertIndex = "
           "ToKey::try_from(copy $index)")
    p.call("$indexKey = KeyResult::ok(move $convertIndex)")
    p.call("$indexKeyResult = MaybeKey::branch(move $indexKey)")
    p.block("$_a = discriminant($indexKeyResult); switchInt(move $_a) -> [0: @expectedKey, 1: @keyTooLarge, "
            "otherwise: @impossible];")
    p.at("multiplyFail").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")
    p.at("expectedKey").call("$_a = copy (($indexKeyResult as Continue).0: u64); $absolute = "
                             "Key::checked_add(move $initialKey, copy $_a)")
    p.call("$absoluteResult = MaybeKey::branch(move $absolute)")
    p.block("$_a = discriminant($absoluteResult); switchInt(move $_a) -> [0: @checkKey, 1: @overflowKey, "
            "otherwise: @impossible];")
    p.at("keyTooLarge").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")
    p.at("checkKey").block("$_a = copy (($absoluteResult as Continue).0: u64); $_b = %guardLiteral(move "
                           "$matchedKey, copy $_a); switchInt(move $_b) -> [0: @_next, otherwise: @mismatch];")
    p.call("$_a = &(((*$matched).4: BitSlice).0: Id); $_b = &$root; $otherRoot = <Id as "
           "PartialEq>::%guardRoot(move $_a, move $_b)")
    p.block("switchInt(move $otherRoot) -> [0: @_next, otherwise: @mismatch];")
    p.call("$otherOffset = copy (((*$matched).4: BitSlice).1: usize); $expected = U::%guardBase(copy $baseStart, "
           "copy $delta)")
    p.call("$expectedResult = Size::branch(move $expected)")
    p.block("$_a = discriminant($expectedResult); switchInt(move $_a) -> [0: @checkOffset, 1: @offsetFail, "
            "otherwise: @impossible];")
    p.at("overflowKey").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")
    p.at("checkOffset").block("$_a = copy (($expectedResult as Continue).0: usize); $_b = %guardInterval(move "
                              "$otherOffset, copy $_a); switchInt(move $_b) -> [0: @compareEach, otherwise: "
                              "@mismatch];")
    p.at("offsetFail").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")
    p.at("mismatch").block("_0 = Out::None; goto -> @reject;")
    p.at("verifyValue").call("$_a = copy (($valueResult as Continue).0: &Ty); $valueWidth = Ty::width(copy $_a)")
    p.block("$_a = %guardSize(move $valueWidth, copy $width); switchInt(move $_a) -> [0: @_next, otherwise: "
            "@tooShort];")
    p.call("$_a = copy (*$storeWidth); $rootEnd = U::checked_add(copy $baseStart, move $_a)")
    p.call("$rootEndResult = Size::branch(move $rootEnd)")
    p.block("$_a = discriminant($rootEndResult); switchInt(move $_a) -> [0: @lookupRoot, 1: @endFail, otherwise: "
            "@impossible];")
    p.at("noValue").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")
    p.at("lookupRoot").call("$needed = copy (($rootEndResult as Continue).0: usize); $_a = &((*_1).2: "
                            "Registers); $_b = &$root; $getRoot = Registers::get::<Id>(move $_a, copy $_b)")
    p.call("$rootResult = TypeOf::branch(move $getRoot)")
    p.block("$_a = discriminant($rootResult); switchInt(move $_a) -> [0: @checkRoot, 1: @noRoot, otherwise: "
            "@impossible];")
    p.at("endFail").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")
    p.at("checkRoot").call("$_a = copy (($rootResult as Continue).0: &Ty); $rootWidth = Ty::width(copy $_a)")
    p.block("$_a = %guardPast(copy $needed, move $rootWidth); switchInt(move $_a) -> [0: @_next, otherwise: "
            "@tooShort];")
    p.call("$_a = &$addresses; $dsts = <Addrs as Deref>::deref(move $_a)")
    p.call("$destIter = Dests::iter(copy $dsts)")
    p.call("$_a = Closure { unpacked_element_widths: copy _6 }; $elementIter = <DestIter as "
           "Iterator>::filter_map::<usize, Closure>(move $destIter, move $_a)")
    p.call("$_a = &mut $elementIter; $elementOpt = <FilterMap<DestIter, Closure> as Iterator>::next(move $_a)")
    p.block("$_a = discriminant($elementOpt); switchInt(move $_a) -> [1: @arrayType, 0: @gateTest, otherwise: "
            "@impossible];")
    p.at("noRoot").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")
    p.at("tooShort").block("_0 = Out::None; goto -> @reject;")

    # Enforce the element and gate types before the access checks.
    p.at("arrayType").block("$element = copy (($elementOpt as Some).0: usize); $_a = %guardElement(copy "
                            "$element, copy $width); switchInt(move $_a) -> [0: @_next, otherwise: @rejectArray];")
    p.call("$rest = <&usize as Rem<usize>>::rem(copy $start, copy $element)")
    p.block("$_a = %guardAlign(move $rest, const 0_usize); switchInt(move $_a) -> [0: @_next, otherwise: "
            "@rejectArray];")
    p.call("$_a = &$addresses; $alignedDests = <Addrs as Deref>::deref(move $_a)")
    p.call("$alignedIter = Dests::iter(copy $alignedDests)")
    p.call("$_a = &mut $alignedIter; $_b = &$element; $_c = Closure { unpacked_element_widths: copy _6, "
           "element_width: move $_b }; $inconsistent = <DestIter as Iterator>::any::<Closure>(move $_a, move $_c)")
    p.block("switchInt(move $inconsistent) -> [0: @gateTest, otherwise: @rejectArray];")
    p.at("rejectArray").block("_0 = Out::None; goto -> @reject;")
    p.at("gateTest").block("$_a = discriminant($gate); switchInt(move $_a) -> [1: @checkGate, 0: @cap, "
                           "otherwise: @impossible];")
    p.at("checkGate").call("$_a = copy (($gate as Some).0: Id); $_b = &((*_1).2: Registers); $_c = &$_a; "
                           "$getGate = Registers::get::<Id>(move $_b, copy $_c)")
    p.block("$_a = discriminant($getGate); switchInt(move $_a) -> [1: @gateShape, 0: @invalidGate, otherwise: "
            "@impossible];")
    p.at("invalidGate").block("$validGate = const false; goto -> @checkBoolean;")
    p.at("gateShape").block("$_a = no_retag copy (($getGate as Some).0: &Ty); $_b = discriminant((*$_a)); "
                            "switchInt(move $_b) -> [1: @gateWidth, 0: @invalidGate, otherwise: @impossible];")
    p.at("gateWidth").block("$_a = no_retag copy (($getGate as Some).0: &Ty); switchInt(copy (((*$_a) as Bit).0: "
                            "usize)) -> [%guardGateWidth: @_next, otherwise: @invalidGate];")
    p.block("$_a = no_retag copy (($getGate as Some).0: &Ty); switchInt(copy (((*$_a) as Bit).1: bool)) -> "
            "[%guardGateSigned: @_next, otherwise: @invalidGate];")
    p.block("$validGate = const true; goto -> @checkBoolean;")
    p.at("checkBoolean").block("switchInt(move $validGate) -> [0: @_next, otherwise: @cap];")
    p.block("_0 = Out::None; goto -> @reject;")

    # Check the cost inputs and protected operands.
    p.at("protected").call("$protectIter = Lanes::iter(copy $forProtect)")
    p.call("$flat = <LaneIter as Iterator>::flat_map::<[Id; 4], Closure>(move $protectIter, const ZeroSized: "
           "Closure)")
    p.call("$protectedRegs = <FlatMap<LaneIter, [Id; 4], Closure> as Iterator>::collect::<Visited>(move $flat)")
    p.call("$_a = copy (*$packed); $_b = &$protectedRegs; $removable = dead_after_removing_store_sources(copy "
           "_1, copy _4, copy _5, move $_a, copy $count, copy $_b)")
    p.call("$deadResult = Dead::branch(move $removable)")
    p.block("$_a = discriminant($deadResult); switchInt(move $_a) -> [0: @concatDead, 1: @cantRemove, otherwise: "
            "@impossible];")
    p.at("concatDead").call("$_a = move (($deadResult as Continue).0: Sites); $deadLive = const true; $dead = "
                            "move $_a; $_b = &$dead; $_c = &$concatSite; $hasConcat = "
                            "Sites::contains::<DefSite>(move $_b, copy $_c)")
    p.block("switchInt(move $hasConcat) -> [0: @liveConcat, otherwise: @checkMuxes];")
    p.at("cantRemove").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropProtected;")
    p.at("checkMuxes").call("$_a = &$matches; $muxes = <&Matches as IntoIterator>::into_iter(move $_a)")
    p.block("$muxLoop = move $muxes; goto -> @eachMux;")
    p.at("liveConcat").block("_0 = Out::None; goto -> @dropDead;")
    p.at("eachMux").call("$_a = &mut $muxLoop; $pullLane = <LaneIter as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($pullLane); switchInt(move $_a) -> [0: @requestRewrite, 1: @checkOuter, "
            "otherwise: @impossible];")
    p.at("checkOuter").call("$checkLane = copy (($pullLane as Some).0: &LaneMatch); $_a = &((*$checkLane).5: "
                            "Id); $outerDef = HashMap::<Id, DefSite, H>::get::<Id>(copy _4, copy $_a)")
    p.call("$outerResult = GetSite::branch(move $outerDef)")
    p.block("$_a = discriminant($outerResult); switchInt(move $_a) -> [0: @checkInner, 1: @noOuter, otherwise: "
            "@impossible];")
    p.at("requestRewrite").call("$_a = &$addresses; $destinationList = <Addrs as Deref>::deref(copy $_a)")
    p.call("$destinationStart = copy (*$start); $bitsWritten = copy (*$storeWidth); $selector = copy ($first.1: "
           "Id); $minKey = copy ($first.2: u64); $highest = copy $maxKey; $_a = &$peeled; $keyList = <Vec<u64> "
           "as Deref>::deref(copy $_a)")
    p.call("$rewriteOpt = build_rewrite(copy _1, copy $destinationList, move $destinationStart, move "
           "$bitsWritten, copy $width, copy $root, copy $baseStart, move $selector, move $minKey, copy $lastKey, "
           "move $highest, copy $value, copy $gate, copy $keyList, copy _6)")
    p.call("$rewriteResult = <Option<Rewrite> as Try>::branch(move $rewriteOpt)")
    p.block("$_a = discriminant($rewriteResult); switchInt(move $_a) -> [0: @checkGuard, 1: @failedRewrite, "
            "otherwise: @impossible];")
    p.at("checkInner").call("$_a = copy (($outerResult as Continue).0: &DefSite); $outerSite = copy (*$_a); $_b "
                            "= &((*$checkLane).6: Id); $innerDef = HashMap::<Id, DefSite, H>::get::<Id>(copy _4, "
                            "copy $_b)")
    p.call("$innerResult = GetSite::branch(move $innerDef)")
    p.block("$_a = discriminant($innerResult); switchInt(move $_a) -> [0: @mustBeDead, 1: @noInner, otherwise: "
            "@impossible];")
    p.at("noOuter").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropDead;")
    p.at("mustBeDead").call("$_a = copy (($innerResult as Continue).0: &DefSite); $innerSite = copy (*$_a); $_b "
                            "= &$dead; $_c = &$outerSite; $hasOuter = Sites::contains::<DefSite>(move $_b, copy "
                            "$_c)")
    p.block("switchInt(move $hasOuter) -> [0: @liveMux, otherwise: @_next];")
    p.call("$_a = &$dead; $_b = &$innerSite; $hasInner = Sites::contains::<DefSite>(move $_a, copy $_b)")
    p.block("switchInt(move $hasInner) -> [0: @liveMux, otherwise: @eachMux];")
    p.at("noInner").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropDead;")
    p.at("liveMux").block("_0 = Out::None; goto -> @dropDead;")

    # Allocate the conditional update blocks and compare costs.
    p.at("checkGuard").call("$_a = move (($rewriteResult as Continue).0: Rewrite); $labelsLive = const true; "
                            "$rewrite = move $_a; $_b = &($rewrite.3: Reg); $hasCondition = Reg::is_some(move "
                            "$_b)")
    p.block("switchInt(move $hasCondition) -> [0: @noBranches, otherwise: @getMax];")
    p.at("failedRewrite").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @forgetLabels;")
    p.at("getMax").call("$_a = &((*_1).1: HashMap<BlockId, Block, H>); $blockIds = HashMap::<BlockId, Block, "
                        "H>::keys(move $_a)")
    p.call("$numbers = <hash_map::Keys<'_, BlockId, Block> as Iterator>::map::<usize, Closure>(move $blockIds, "
           "const ZeroSized: Closure)")
    p.call("$maxId = <Map<hash_map::Keys<'_, BlockId, Block>, Closure> as Iterator>::max(move $numbers)")
    p.call("$maxBlock = Opt::unwrap_or(move $maxId, const 0_usize)")
    p.call("$dynamicId = U::checked_add(copy $maxBlock, const %guardDynamic)")
    p.call("$dynamicResult = Size::branch(move $dynamicId)")
    p.block("$_a = discriminant($dynamicResult); switchInt(move $_a) -> [0: @setUpdate, 1: @noUpdate, otherwise: "
            "@impossible];")
    p.at("setUpdate").call("$updateBlock = copy (($dynamicResult as Continue).0: usize); $suffixId = "
                           "U::checked_add(copy $maxBlock, const %guardSuffix)")
    p.call("$suffixResult = Size::branch(move $suffixId)")
    p.block("$_a = discriminant($suffixResult); switchInt(move $_a) -> [0: @setSuffix, 1: @noSuffix, otherwise: "
            "@impossible];")
    p.at("noUpdate").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropRewrite;")
    p.at("setSuffix").call("$suffixBlock = copy (($suffixResult as Continue).0: usize); $_a = &($rewrite.4: "
                           "Vec<StaticUpdate>); $tailCount = Vec::<StaticUpdate>::len(move $_a)")
    p.call("$twice = U::checked_mul(move $tailCount, const %guardSlots)")
    p.call("$twiceResult = Size::branch(move $twice)")
    p.block("$_a = discriminant($twiceResult); switchInt(move $_a) -> [0: @setCount, 1: @tooMany, otherwise: "
            "@impossible];")
    p.at("noSuffix").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropRewrite;")
    p.at("setCount").call("$_a = copy (($twiceResult as Continue).0: usize); $generated = U::checked_add(const "
                          "2_usize, copy $_a)")
    p.call("$generatedResult = Size::branch(move $generated)")
    p.block("$_a = discriminant($generatedResult); switchInt(move $_a) -> [0: @computeLast, 1: @countOverflow, "
            "otherwise: @impossible];")
    p.at("tooMany").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropRewrite;")
    p.at("computeLast").call("$_a = copy (($generatedResult as Continue).0: usize); $lastId = "
                             "U::checked_add(copy $maxBlock, copy $_a)")
    p.call("$lastIdResult = Size::branch(move $lastId)")
    p.block("$_a = discriminant($lastIdResult); switchInt(move $_a) -> [0: @blockLimit, 1: @lastOverflowId, "
            "otherwise: @impossible];")
    p.at("countOverflow").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropRewrite;")
    p.at("blockLimit").block("$_a = copy (($lastIdResult as Continue).0: usize); $_b = const core::num::<impl "
                             "u32>::MAX as usize (IntToInt); $_c = %guardLimit(copy $_a, move $_b); "
                             "switchInt(move $_c) -> [0: @makeLabels, otherwise: @labelOverflow];")
    p.at("lastOverflowId").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropRewrite;")
    p.at("labelOverflow").block("_0 = Out::None; goto -> @dropRewrite;")
    p.at("makeLabels").call("$_a = &($rewrite.4: Vec<StaticUpdate>); $staticCount = "
                            "Vec::<StaticUpdate>::len(move $_a)")
    p.call("$_a = Span { start: const 0_usize, end: move $staticCount }; $_b = &$maxBlock; $_c = Closure { "
           "max_block: move $_b }; $labelMap = <Span as Iterator>::map::<Option<(BlockId, BlockId)>, "
           "Closure>(move $_a, move $_c)")
    p.call("$collectLabels = <Map<Span, Closure> as Iterator>::collect::<Option<Vec<(BlockId, BlockId)>>>(move "
           "$labelMap)")
    p.call("$labelsResult = <Option<Vec<(BlockId, BlockId)>> as Try>::branch(move $collectLabels)")
    p.block("$_a = discriminant($labelsResult); switchInt(move $_a) -> [0: @setLabels, 1: @labelFail, otherwise: "
            "@impossible];")
    p.at("setLabels").block("$_a = move (($labelsResult as Continue).0: Vec<(BlockId, BlockId)>); $_b = "
                            "BlockId(copy $updateBlock); $_c = BlockId(copy $suffixBlock); $_d = GeneratedBlocks "
                            "{ dynamic_update: move $_b, suffix: move $_c, static_updates: copy $_a }; "
                            "$rewriteLive = const true; $generatedBlocks = Option::<GeneratedBlocks>::Some(move "
                            "$_d); goto -> @price;")
    p.at("labelFail").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropRewrite;")
    p.at("noBranches").block("$rewriteLive = const true; $generatedBlocks = Option::<GeneratedBlocks>::None; "
                             "goto -> @price;")
    p.at("price").call("$_a = &((*_1).2: Registers); $costTypes = <Registers as Clone>::clone(move $_a)")
    p.call("$costMap = &mut $costTypes; $_a = &($rewrite.0: Vec<(Id, Ty)>); $addedTypes = <Vec<(Id, Ty)> as "
           "Deref>::deref(move $_a)")
    p.call("$typeIter = core::slice::<impl [(Id, Ty)]>::iter(copy $addedTypes)")
    p.call("$cloned = <Iter<'_, (Id, Ty)> as Iterator>::cloned::<'_, (Id, Ty)>(move $typeIter)")
    p.call("$_a = <Registers as Extend<(Id, Ty)>>::extend::<Cloned<Iter<'_, (Id, Ty)>>>(move $costMap, move "
           "$cloned)")
    p.call("$storesIter = Code::iter(copy $group)")
    p.call("$_a = Closure { eu: copy _1 }; $removedStoreMap = <Rows as Iterator>::map::<u128, Closure>(move "
           "$storesIter, move $_a)")
    p.call("$removedStores = <Map<Rows, Closure> as Iterator>::fold::<u128, fn(u128, u128) -> u128 "
           "{core::num::<impl u128>::saturating_add}>(move $removedStoreMap, const 0_u128, core::num::<impl "
           "u128>::saturating_add)")
    p.call("$_a = &$dead; $deadIter = Sites::iter(move $_a)")
    p.call("$_a = Closure { eu: copy _1 }; $removedDeadMap = <hash_set::Iter<'_, DefSite> as "
           "Iterator>::map::<u128, Closure>(move $deadIter, move $_a)")
    p.call("$removedCost = <Map<hash_set::Iter<'_, DefSite>, Closure> as Iterator>::fold::<u128, fn(u128, u128) "
           "-> u128 {core::num::<impl u128>::saturating_add}>(move $removedDeadMap, copy $removedStores, "
           "core::num::<impl u128>::saturating_add)")
    p.call("$_a = &($rewrite.1: Ops); $headRows = <Ops as Deref>::deref(move $_a)")
    p.call("$headIter = Code::iter(copy $headRows)")
    p.call("$_a = &($rewrite.2: Ops); $updateRows = <Ops as Deref>::deref(move $_a)")
    p.call("$updateIter = Code::iter(copy $updateRows)")
    p.call("$prefixRows = <Rows as Iterator>::chain::<Rows>(move $headIter, move $updateIter)")
    p.call("$_a = &($rewrite.4: Vec<StaticUpdate>); $staticUpdates = <Vec<StaticUpdate> as Deref>::deref(move "
           "$_a)")
    p.call("$staticIter = core::slice::<impl [StaticUpdate]>::iter(copy $staticUpdates)")
    p.call("$staticRows = <Iter<'_, StaticUpdate> as Iterator>::flat_map::<Rows, Closure>(move $staticIter, "
           "const ZeroSized: Closure)")
    p.call("$allRows = <Chain<Rows, Rows> as Iterator>::chain::<FlatMap<Iter<'_, StaticUpdate>, Rows, "
           "Closure>>(move $prefixRows, move $staticRows)")
    p.call("$_a = &$costTypes; $_b = Closure { cost_registers: move $_a }; $costRows = <Chain<Chain<Rows, Rows>, "
           "FlatMap<Iter<'_, StaticUpdate>, Rows, Closure>> as Iterator>::map::<u128, Closure>(move $allRows, "
           "move $_b)")
    p.call("$instructionCost = <Map<Chain<Chain<Rows, Rows>, FlatMap<Iter<'_, StaticUpdate>, Rows, Closure>>, "
           "Closure> as Iterator>::fold::<u128, fn(u128, u128) -> u128 {core::num::<impl "
           "u128>::saturating_add}>(move $costRows, const 0_u128, core::num::<impl u128>::saturating_add)")
    p.call("$_a = &($rewrite.3: Reg); $guarded = Reg::is_some(move $_a)")
    p.block("switchInt(move $guarded) -> [0: @freeControl, otherwise: @priceBranches];")
    p.at("priceBranches").block("$branchCost = AddWithOverflow(const 3_u128, const 16_u128); assert(!move "
                                "($branchCost.1: bool), \"attempt to compute `{} + {}`, which would overflow\", "
                                "const 3_u128, const 16_u128) -> [success: @_next, unwind: @_cleanup];")
    p.call("$controlCost = move ($branchCost.0: u128); $_a = &($rewrite.4: Vec<StaticUpdate>); $updateCount = "
           "Vec::<StaticUpdate>::len(move $_a)")
    p.block("$_a = move $updateCount as u128 (IntToInt); $branches = AddWithOverflow(const 1_u128, copy $_a); "
            "assert(!move ($branches.1: bool), \"attempt to compute `{} + {}`, which would overflow\", const "
            "1_u128, move $_a) -> [success: @_next, unwind: @_cleanup];")
    p.call("$_a = move ($branches.0: u128); $introducedCost = core::num::<impl u128>::saturating_mul(move "
           "$controlCost, move $_a)")
    p.block("goto -> @totalCost;")
    p.at("freeControl").block("$introducedCost = const 0_u128; goto -> @totalCost;")
    p.at("totalCost").call("$_a = copy $introducedCost; $profitable = core::num::<impl "
                           "u128>::saturating_add(copy $instructionCost, move $_a)")
    p.block("$_a = %guardBenefit(copy $removedCost, copy $profitable); switchInt(move $_a) -> [0: @completePlan, "
            "otherwise: @skipCost];")
    p.at("skipCost").call("_0 = Out::None; drop($costTypes)")
    p.block("drop($generatedBlocks) -> [return: @dropRewrite, unwind: @_cleanup];")
    p.at("completePlan").block("$planBlock = copy ((*_2).0: BlockId); $deadLive = const false; $removedRows = "
                               "move $dead; $labelsLive = const false; $edits = move $rewrite; $rewriteLive = "
                               "const false; $labels = move $generatedBlocks; $benefit = SubWithOverflow(copy "
                               "$removedCost, copy $profitable); assert(!move ($benefit.1: bool), \"attempt to "
                               "compute `{} - {}`, which would overflow\", copy $removedCost, copy $profitable) "
                               "-> [success: @_next, unwind: @_cleanup];")
    p.call("$_a = move ($benefit.0: u128); $_b = ScatterPlan { block: move $planBlock, store_index: copy _3, "
           "store_count: copy $count, dead: move $removedRows, rewrite: move $edits, new_blocks: move $labels, "
           "benefit: move $_a }; _0 = Out::Some(move $_b); drop($costTypes)")
    p.call("$rewriteLive = const false; $labelsLive = const false; $deadLive = const false; drop($protectedRegs)")
    p.call("drop($peeled)")
    p.call("drop($matches)")
    p.block("drop($addresses) -> [return: @finish, unwind continue];")
    p.at("dropRewrite").block("$rewriteLive = const false; drop($rewrite) -> [return: @forgetLabels, unwind: "
                              "@_cleanup];")
    p.at("forgetLabels").block("$labelsLive = const false; goto -> @dropDead;")
    p.at("dropDead").block("drop($dead) -> [return: @dropProtected, unwind: @_cleanup];")
    p.at("dropProtected").block("$deadLive = const false; drop($protectedRegs) -> [return: @dropKeys, unwind: "
                                "@_cleanup];")
    p.at("dropKeys").block("drop($peeled) -> [return: @reject, unwind: @_cleanup];")
    p.at("reject").block("drop($matches) -> [return: @dropAddresses, unwind: @_cleanup];")
    p.at("dropAddresses").block("drop($addresses) -> [return: @finish, unwind continue];")
    p.at("finish").block("return;")
    m = complete(p)

    p = normalized(text, PART)
    p.normal("$_a = no_retag copy ((*_1).0: &EU); $_b = &((*$_a).2: Registers); $entry = "
             "Registers::get::<Id>(move $_b, copy _2)")
    p.normal("$typeOf = Type::map::<usize, for<'a> fn(&'a Ty) -> usize {Ty::width}>(move $entry, Ty::width)")
    p.normal("$_a = &$typeOf; $_b = no_retag copy ((*_1).1: &usize); $_c = copy (*$_b); $_d = Opt::Some(move "
             "$_c); $_e = &$_d; _0 = <Option<usize> as PartialEq>::%guardEqual(move $_a, move $_e)")
    p.block("return;")
    part = complete(p)

    p = normalized(text, MASK)
    p.normal("$_a = no_retag copy (_1.1: &Id); $selector = Visited::contains::<Id>(copy _2, copy $_a)")
    p.block("switchInt(move $selector) -> [0: @bad, otherwise: @_next];")
    p.normal("$_a = no_retag copy (_1.2: &Id); $root = Visited::contains::<Id>(copy _2, copy $_a)")
    p.block("switchInt(move $root) -> [0: @bad, otherwise: @_next];")
    p.block("$_a = no_retag copy (_1.0: &Reg); $_b = copy (*$_a); $_c = Closure { known: copy _2 }; _0 = "
            "Reg::%guardGateMask::<Closure>(move $_b, move $_c) -> [return: @done, unwind continue];")
    p.at("bad").block("_0 = const true; goto -> @done;")
    p.at("done").block("return;")
    mask = complete(p)

    p = normalized(text, GATE)
    p.normal("$_a = no_retag copy (_1.0: &Visited); $_b = &_2; $accepted = Visited::contains::<Id>(copy $_a, "
             "copy $_b)")
    p.block("_0 = Not(move $accepted); return;")
    complete(p)

    p = normalized(text, FIRST)
    p.normal("$map = no_retag copy ((*_1).0: &Elements); $absolute = "
             "RegionedAbsoluteAddrBase::<StateObjectId>::absolute_addr(copy _2)")
    p.normal("$_a = &$absolute; $width = Elements::get::<AbsoluteAddrBase<StateObjectId>>(copy $map, copy $_a)")
    p.normal("_0 = Option::<&usize>::copied(move $width)")
    p.block("return;")
    complete(p)

    p = normalized(text, OTHER)
    p.normal("$map = no_retag copy ((*_1).0: &Elements); $absolute = "
             "RegionedAbsoluteAddrBase::<StateObjectId>::absolute_addr(copy _2)")
    p.normal("$_a = &$absolute; $width = Elements::get::<AbsoluteAddrBase<StateObjectId>>(copy $map, copy $_a)")
    p.normal("$_a = no_retag copy ((*_1).1: &usize); $_b = Closure { element_width: copy $_a }; _0 = "
             "Option::<&usize>::is_some_and::<Closure>(move $width, move $_b)")
    p.block("return;")
    complete(p)

    p = normalized(text, ARRAY)
    p.block("$_a = copy (*_2); $_b = no_retag copy (_1.0: &usize); $_c = copy (*$_b); _0 = %guardConsistent(copy "
            "$_a, move $_c); return;")
    array = complete(p)

    p = normalized(text, PROTECT)
    p.normal("$selector = copy ((*_2).1: Id); $value = copy ((*_2).3: Id); $root = copy (((*_2).4: BitSlice).0: "
             "Id); $_a = copy ((*_2).0: Reg); $_b = copy ((*_2).1: Id); $gate = Reg::unwrap_or(move $_a, move "
             "$_b)")
    p.block("_0 = [move $selector, move $value, move $root, move $gate]; return;")
    complete(p)

    p = normalized(text, NUMBER)
    p.block("_0 = copy ((*_2).0: usize); return;")
    complete(p)

    p = normalized(text, LABEL)
    p.block("$_a = no_retag copy ((*_1).0: &usize); $base = copy (*$_a); $pair = MulWithOverflow(copy _2, const "
            "2_usize); assert(!move ($pair.1: bool), \"attempt to compute `{} * {}`, which would overflow\", copy "
            "_2, const 2_usize) -> [success: @_next, unwind continue];")
    p.block("$_a = move ($pair.0: usize); $offsetSum = AddWithOverflow(const %guardTestId, copy $_a); "
            "assert(!move ($offsetSum.1: bool), \"attempt to compute `{} + {}`, which would overflow\", const "
            "3_usize, move $_a) -> [success: @_next, unwind continue];")
    p.normal("$_a = move ($offsetSum.0: usize); $result = U::checked_add(move $base, move $_a)")
    p.normal("$branch = Size::branch(move $result)")
    p.block("$_a = discriminant($branch); switchInt(move $_a) -> [0: @failed, 1: @impossible, otherwise: "
            "@haveDecision];")
    p.at("haveDecision").block("unreachable;")
    p.at("failed").block("$decision = copy (($branch as Continue).0: usize); $_a = no_retag copy ((*_1).0: "
                         "&usize); $again = copy (*$_a); $twice = MulWithOverflow(copy _2, const 2_usize); "
                         "assert(!move ($twice.1: bool), \"attempt to compute `{} * {}`, which would overflow\", "
                         "copy _2, const 2_usize) -> [success: @_next, unwind continue];")
    p.block("$_a = move ($twice.0: usize); $nextOffset = AddWithOverflow(const %guardWriteId, copy $_a); "
            "assert(!move ($nextOffset.1: bool), \"attempt to compute `{} + {}`, which would overflow\", const "
            "4_usize, move $_a) -> [success: @_next, unwind continue];")
    p.normal("$_a = move ($nextOffset.0: usize); $checkedUpdate = U::checked_add(move $again, move $_a)")
    p.normal("$state = Size::branch(move $checkedUpdate)")
    p.block("$_a = discriminant($state); switchInt(move $_a) -> [0: @wrap, 1: @failedUpdate, otherwise: "
            "@haveDecision];")
    p.at("impossible").block("_0 = <Option<(BlockId, BlockId)> as FromResidual<Option<!>>>::from_residual(const "
                             "Option::<!>::None) -> [return: @done, unwind continue];")
    p.at("wrap").block("$_a = copy (($state as Continue).0: usize); $_b = BlockId(copy $decision); $_c = "
                       "BlockId(copy $_a); $_d = (move $_b, move $_c); _0 = Option::<(BlockId, "
                       "BlockId)>::Some(move $_d); goto -> @done;")
    p.at("failedUpdate").block("_0 = <Option<(BlockId, BlockId)> as "
                               "FromResidual<Option<!>>>::from_residual(const Option::<!>::None) -> [return: "
                               "@done, unwind continue];")
    p.at("done").block("return;")
    label = complete(p)

    p = normalized(text, STORE)
    p.normal("$_a = no_retag copy ((*_1).0: &EU); $_b = &((*$_a).2: Registers); $amount = "
             "estimate_clif_cost(copy _2, copy $_b, const false)")
    p.block("_0 = move $amount as u128 (IntToInt); return;")
    complete(p)

    p = normalized(text, DEAD)
    p.normal("$_a = no_retag copy ((*_1).0: &EU); $_b = copy (*_2); $unit = instruction_at(copy $_a, move $_b)")
    p.normal("$row = Option::<&Inst>::unwrap(move $unit)")
    p.normal("$_a = no_retag copy ((*_1).0: &EU); $_b = &((*$_a).2: Registers); $instruction = "
             "estimate_clif_cost(copy $row, copy $_b, const false)")
    p.block("_0 = move $instruction as u128 (IntToInt); return;")
    complete(p)

    p = normalized(text, ROWS)
    p.normal("$_a = &((*_2).1: Ops); $source = <Ops as Deref>::deref(move $_a)")
    p.normal("_0 = Code::iter(copy $source)")
    p.block("return;")
    complete(p)

    p = normalized(text, COST)
    p.normal("$_a = no_retag copy ((*_1).0: &Registers); $amount = estimate_clif_cost(copy _2, copy $_a, const "
             "false)")
    p.block("_0 = move $amount as u128 (IntToInt); return;")
    complete(p)

    cmp = {"eq": "==", "ne": "!=", "Eq": "==", "Ne": "!=", "Gt": ">", "Ge": ">=", "Le": "<=", "Lt": "<"}
    invert = {"0": "!", "1": ""}
    signed = {"0": "false", "1": "true"}
    return (invert[m["guardEffects"]], invert[m["guardCapture"]], cmp[m["guardZero"]], m["guardIndex"],
            cmp[m["guardStart"]], cmp[m["guardWidth"]], cmp[m["guardPacked"]], invert[m["guardTrigger"]],
            invert[m["guardObserver"]], cmp[m["guardSameBlock"]], cmp[m["guardOrder"]],
            nat(m["guardMinParts"]), cmp[m["guardNonzero"]], cmp[part["guardEqual"]], m["guardProduct"],
            cmp[m["guardTotal"]], m["guardClear"], mask["guardGateMask"], cmp[m["guardSelector"]],
            cmp[m["guardBits"]], nat(m["guardRange"]), cmp[m["guardLast"]], m["guardStride"],
            cmp[m["guardGate"]], cmp[m["guardKeyReg"]], cmp[m["guardReplacement"]], cmp[m["guardLiteral"]],
            cmp[m["guardRoot"]], cmp[m["guardInterval"]], m["guardBase"], cmp[m["guardSize"]],
            cmp[m["guardPast"]], cmp[m["guardElement"]], cmp[m["guardAlign"]], cmp[array["guardConsistent"]],
            m["guardGateWidth"], signed[m["guardGateSigned"]], nat(m["guardDynamic"]), nat(m["guardSuffix"]),
            nat(m["guardSlots"]), cmp[m["guardLimit"]], nat(label["guardTestId"]), nat(label["guardWriteId"]),
            cmp[m["guardBenefit"]])


def emit(rules):
    (effects, capture, zero, index, start, width, packed, trigger, observer, sameBlock, order, minParts,
     nonzero, equal, product, total, clear, gateMask, selector, bits, range, last, stride, gate, keyReg,
     replacement, literal, root, interval, base, size, past, element, align, consistent, gateWidth,
     gateSigned, dynamic, suffix, slots, limit, testId, writeId, benefit) = rules
    arithmetic = {"checked_add": "+", "checked_mul": "*"}
    absent = {"is_some_and": "false", "is_none_or": "true"}
    return f"""
namespace Optimizer.Projected.Scatter.Plan

def notify (isEmpty : Bool) := {effects}isEmpty
def capture (isEmpty : Bool) := {capture}isEmpty
def empty (width : Nat) := width {zero} 0
def afterGroup (start count : Nat) := start {arithmetic[index]} count
def differentStart (a b : Nat) := a {start} b
def differentWidth (a b : Nat) := a {width} b
def differentPacked (a b : Nat) := a {packed} b
def notifyNext (isEmpty : Bool) := {trigger}isEmpty
def captureNext (isEmpty : Bool) := {observer}isEmpty
def wrongBlock (a b : Nat) := a {sameBlock} b
def notBefore (a b : Nat) : Bool := a {order} b
def few (count : Nat) : Bool := count < {minParts}
def zeroLane (n : Nat) := n {nonzero} 0
def wrongSize (x : Option Nat) (n : Nat) := x {equal} some n
def groupWidth (n count : Nat) := n {arithmetic[product]} count
def widthMismatch (a b : Nat) := a {total} b
def rejectUnclear (facts : Option (Nat → Bool)) (bad : Bool) :=
  if facts.isSome then bad else {absent[clear]}
def missingGate (gate : Option Nat) (bad : Bool) :=
  if gate.isSome then bad else {absent[gateMask]}
def zeroKey (n : Nat) := n {selector} 0
def wideKey (n : Nat) : Bool := n {bits} 64
def maximum (n : Nat) := if n == 64 then 2^64 - 1 else (1 <<< n) - 1
def lastIndex (count : Nat) := count - {range}
def outside (last maxKey : Nat) : Bool := last {last} maxKey
def laneOffset (width i : Nat) := width {arithmetic[stride]} i
def mismatchGate (a b : Option Nat) := a {gate} b
def mismatchSelector (a b : Nat) := a {keyReg} b
def mismatchValue (a b : Nat) := a {replacement} b
def mismatchKey (a b : Nat) := a {literal} b
def mismatchRoot (a b : Nat) := a {root} b
def mismatchOffset (a b : Nat) := a {interval} b
def baseBit (start delta : Nat) := start {arithmetic[base]} delta
def wrongValue (a b : Nat) := a {size} b
def pastRoot (stop n : Nat) : Bool := stop {past} n
def wrongElement (a b : Nat) := a {element} b
def misaligned (start size : Nat) := start % size {align} 0
def wrongArray (a b : Nat) := a {consistent} b
def gateBits : Nat := {gateWidth}
def gateSigned : Bool := {gateSigned}
def dynamicId (m : Nat) := m + {dynamic}
def suffixId (m : Nat) := m + {suffix}
def slots (n : Nat) := 2 + n * {slots}
def pastLimit (last limit : Nat) : Bool := last {limit} limit
def decisionId (m i : Nat) := m + ({testId} + i * 2)
def updateId (m i : Nat) := m + ({writeId} + i * 2)
def unprofitable (removed introduced : Nat) : Bool := removed {benefit} introduced

theorem scatterPlan_effects : notify true = false := by decide
theorem scatterPlan_capture : capture true = false := by decide
theorem scatterPlan_zero : empty 0 = true := by decide
theorem scatterPlan_index : afterGroup 3 2 = 5 := by decide
theorem scatterPlan_start : differentStart 2 2 = false := by decide
theorem scatterPlan_width : differentWidth 2 6 = true := by decide
theorem scatterPlan_packed : differentPacked 2 2 = false := by decide
theorem scatterPlan_trigger : notifyNext true = false := by decide
theorem scatterPlan_observer : captureNext true = false := by decide
theorem scatterPlan_sameBlock : wrongBlock 3 2 = true := by decide
theorem scatterPlan_order : notBefore 2 2 = true := by decide
theorem scatterPlan_minParts : few 2 = false := by decide
theorem scatterPlan_nonzero : zeroLane 0 = true := by decide
theorem scatterPlan_equal : wrongSize (some 1) 2 = true := by decide
theorem scatterPlan_product : groupWidth 5 3 = 15 := by decide
theorem scatterPlan_total : widthMismatch 1 1 = false := by decide
theorem scatterPlan_clear : rejectUnclear none true = false := by decide
theorem scatterPlan_gateMask : missingGate none true = false := by decide
theorem scatterPlan_selector : zeroKey 0 = true := by decide
theorem scatterPlan_bits : wideKey 64 = false := by decide
theorem scatterPlan_range : lastIndex 3 = 2 := by decide
theorem scatterPlan_last : outside 7 7 = false := by decide
theorem scatterPlan_stride : laneOffset 4 3 = 12 := by decide
theorem scatterPlan_gate : mismatchGate none none = false := by decide
theorem scatterPlan_keyReg : mismatchSelector 3 4 = true := by decide
theorem scatterPlan_replacement : mismatchValue 2 2 = false := by decide
theorem scatterPlan_literal : mismatchKey 3 4 = true := by decide
theorem scatterPlan_root : mismatchRoot 1 2 = true := by decide
theorem scatterPlan_interval : mismatchOffset 2 2 = false := by decide
theorem scatterPlan_base : baseBit 1 4 = 5 := by decide
theorem scatterPlan_size : wrongValue 2 2 = false := by decide
theorem scatterPlan_past : pastRoot 1 1 = false := by decide
theorem scatterPlan_element : wrongElement 2 3 = true := by decide
theorem scatterPlan_align : misaligned 4 2 = false := by decide
theorem scatterPlan_consistent : wrongArray 4 4 = false := by decide
theorem scatterPlan_gateWidth : gateBits = 1 := by decide
theorem scatterPlan_gateSigned : gateSigned = false := by decide
theorem scatterPlan_dynamic : dynamicId 5 = 6 := by decide
theorem scatterPlan_suffix : suffixId 5 = 7 := by decide
theorem scatterPlan_slots : slots 3 = 8 := by decide
theorem scatterPlan_limit : pastLimit 4 4 = false := by decide
theorem scatterPlan_testId : decisionId 5 1 = 10 := by decide
theorem scatterPlan_writeId : updateId 5 1 = 11 := by decide
theorem scatterPlan_benefit : unprofitable 3 3 = true := by decide

#print axioms scatterPlan_effects
#print axioms scatterPlan_capture
#print axioms scatterPlan_zero
#print axioms scatterPlan_index
#print axioms scatterPlan_start
#print axioms scatterPlan_width
#print axioms scatterPlan_packed
#print axioms scatterPlan_trigger
#print axioms scatterPlan_observer
#print axioms scatterPlan_sameBlock
#print axioms scatterPlan_order
#print axioms scatterPlan_minParts
#print axioms scatterPlan_nonzero
#print axioms scatterPlan_equal
#print axioms scatterPlan_product
#print axioms scatterPlan_total
#print axioms scatterPlan_clear
#print axioms scatterPlan_gateMask
#print axioms scatterPlan_selector
#print axioms scatterPlan_bits
#print axioms scatterPlan_range
#print axioms scatterPlan_last
#print axioms scatterPlan_stride
#print axioms scatterPlan_gate
#print axioms scatterPlan_keyReg
#print axioms scatterPlan_replacement
#print axioms scatterPlan_literal
#print axioms scatterPlan_root
#print axioms scatterPlan_interval
#print axioms scatterPlan_base
#print axioms scatterPlan_size
#print axioms scatterPlan_past
#print axioms scatterPlan_element
#print axioms scatterPlan_align
#print axioms scatterPlan_consistent
#print axioms scatterPlan_gateWidth
#print axioms scatterPlan_gateSigned
#print axioms scatterPlan_dynamic
#print axioms scatterPlan_suffix
#print axioms scatterPlan_slots
#print axioms scatterPlan_limit
#print axioms scatterPlan_testId
#print axioms scatterPlan_writeId
#print axioms scatterPlan_benefit
end Optimizer.Projected.Scatter.Plan
"""
