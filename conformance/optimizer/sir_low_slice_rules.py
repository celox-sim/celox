"""Read slice provenance and the gated and direct lane matchers."""

import re

from sir_scatter_rules import complete, nat
from sir_selector_rules import normalized

LANE = "match_lane"
RESOLVE = "resolve_low_slice"
MASK = "low_mask"


def from_source(function, one, path):
    source = "".join(function(path, name) for name in (LANE, RESOLVE, MASK))
    expected = """
fn match_lane(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    defs: &HashMap<RegisterId, DefSite>,
    lane: RegisterId,
    lane_width: usize,
) -> Option<LaneMatch> {
    let SIRInstruction::Mux(outer_dst, outer_cond, outer_true, outer_false) =
        defining_instruction(eu, defs, lane)?
    else {
        return None;
    };
    if let Some(SIRInstruction::Mux(inner_dst, inner_cond, value, inner_base)) =
        defining_instruction(eu, defs, *outer_true)
        && let Some(equality) = match_exact_equality(eu, defs, *inner_cond)
        && let Some(inner_slice) = resolve_low_slice(eu, defs, *inner_base, lane_width)
        && let Some(outer_slice) = resolve_low_slice(eu, defs, *outer_false, lane_width)
        && inner_slice BASE outer_slice
        && eu.register_map.get(value).map(RegisterType::width) MATCH Some(lane_width)
    {
        return Some(LaneMatch {
            gate: Some(*outer_cond),
            selector: equality.selector,
            key: equality.key.to_u64()?,
            value: *value,
            base: inner_slice,
            outer_mux: *outer_dst,
            inner_mux: *inner_dst,
        });
    }
    let equality = match_exact_equality(eu, defs, *outer_cond)?;
    let base = resolve_low_slice(eu, defs, *outer_false, lane_width)?;
    if eu.register_map.get(outer_true).map(RegisterType::width) FAIL Some(lane_width) {
        return None;
    }
    Some(LaneMatch {
        gate: None,
        selector: equality.selector,
        key: equality.key.to_u64()?,
        value: *outer_true,
        base,
        outer_mux: *outer_dst,
        inner_mux: *outer_dst,
    })
}
fn resolve_low_slice(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    defs: &HashMap<RegisterId, DefSite>,
    register: RegisterId,
    width: usize,
) -> Option<BitSlice> {
    let mut cursor = register;
    let mut offset = INITIALusize;
    let mut seen = HashSet::default();
    while seen.insert(cursor) {
        if offset.checked_add(width)? PAST eu.register_map.get(&cursor)?.width() {
            return None;
        }
        let Some(instruction) = defining_instruction(eu, defs, cursor) else {
            break;
        };
        match instruction {
            SIRInstruction::Slice(_, source, slice_offset, slice_width)
                if *slice_width SIZE width =>
            {
                offset = offset.SLICE(*slice_offset)?;
                cursor = *source;
            }
            SIRInstruction::Unary(_, UnaryOp::Ident, source) => {
                cursor = *source;
            }
            SIRInstruction::Binary(_, source, BinaryOp::SHIFT, amount) => {
                let amount = exact_constant(eu, defs, *amount)?.to_usize()?;
                offset = offset.MOVE(amount)?;
                cursor = *source;
            }
            SIRInstruction::Binary(_, lhs, BinaryOp::BINARY, rhs) => {
                let lhs_constant = exact_constant(eu, defs, *lhs);
                let rhs_constant = exact_constant(eu, defs, *rhs);
                let (source, mask) = match (lhs_constant, rhs_constant) {
                    (None, Some(mask)) => (*lhs, mask),
                    (Some(mask), None) => (*rhs, mask),
                    _ => break,
                };
                let needed = low_mask(width) ALIGN offset;
                if (&mask MERGE &needed) TEST needed {
                    return None;
                }
                cursor = source;
            }
            _ => break,
        }
    }
    (offset.checked_add(width)? FINAL eu.register_map.get(&cursor)?.width()).then_some(BitSlice {
        root: cursor,
        offset,
    })
}
fn low_mask(width: usize) -> BigUint {
    (BigUint::one() << width) ARITH BigUint::one()
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    pattern = pattern.replace("BASE", r"(==|!=)")
    pattern = pattern.replace("MATCH", r"(==|!=)")
    pattern = pattern.replace("FAIL", r"(==|!=)")
    pattern = pattern.replace("INITIAL", r"(\d+)")
    pattern = pattern.replace("PAST", r"(>|>=)")
    pattern = pattern.replace("SIZE", r"(>=|<)")
    pattern = pattern.replace("SLICE", r"(checked_add|checked_mul)")
    pattern = pattern.replace("SHIFT", r"(Shr|Shl)")
    pattern = pattern.replace("MOVE", r"(checked_add|checked_mul)")
    pattern = pattern.replace("BINARY", r"(And|Or)")
    pattern = pattern.replace("ALIGN", r"(<<|>>)")
    pattern = pattern.replace("MERGE", r"(&|\|)")
    pattern = pattern.replace("FINAL", r"(<=|<)")
    pattern = pattern.replace("ARITH", r"(-|\+)")
    pattern = pattern.replace("TEST", r"(==|!=)")
    return one("^" + pattern + "$", source)


def from_mir(text):
    p = normalized(text, RESOLVE)
    p.block("$dropA = const false; $dropB = const false; $dropPair = const false; $cursor = copy _3; $offset = "
            "const %initial; $seen = <Visited as Default>::default() -> [return: @next, unwind continue];")
    p.at("next").call("$_a = &mut $seen; $_b = copy $cursor; $inserted = Visited::insert(move $_a, move $_b)")
    p.block("switchInt(move $inserted) -> [0: @stop, otherwise: @_next];")
    p.call("$_a = copy $offset; $endQ = U::checked_add(move $_a, copy _4)")
    p.call("$endR = Size::branch(move $endQ)")
    p.block("$_a = discriminant($endR); switchInt(move $_a) -> [0: @firstSum, 1: @overflow, otherwise: @invalid];")
    p.at("invalid").block("unreachable;")
    p.at("firstSum").call("$end = copy (($endR as Continue).0: usize); $_a = &((*_1).2: Registers); $_b = "
                          "&$cursor; $widthQ = Registers::get::<Id>(move $_a, copy $_b)")
    p.call("$widthR = TypeOf::branch(move $widthQ)")
    p.block("$_a = discriminant($widthR); switchInt(move $_a) -> [0: @getSize, 1: @noSize, otherwise: @invalid];")
    p.at("overflow").call("_0 = <Option<BitSlice> as FromResidual<Option<!>>>::from_residual(const "
                          "Option::<!>::None)")
    p.block("goto -> @finish;")
    p.at("getSize").call("$_a = copy (($widthR as Continue).0: &Ty); $width = Ty::width(copy $_a)")
    p.block("$_a = %pastEnd(copy $end, move $width); switchInt(move $_a) -> [0: @read, otherwise: @past];")
    p.at("noSize").call("_0 = <Option<BitSlice> as FromResidual<Option<!>>>::from_residual(const "
                        "Option::<!>::None)")
    p.block("goto -> @finish;")
    p.at("past").block("_0 = Option::<BitSlice>::None; goto -> @finish;")
    p.at("read").call("$_a = copy $cursor; $sourceQ = Scatter::defining_instruction(copy _1, copy _2, move $_a)")
    p.block("$_a = discriminant($sourceQ); switchInt(move $_a) -> [1: @dispatch, 0: @stop, otherwise: @invalid];")
    p.at("dispatch").block("$inst = copy (($sourceQ as Some).0: &Inst); $_a = discriminant((*$inst)); "
                           "switchInt(move $_a) -> [1: @binary, 2: @unary, 7: @slice, otherwise: @stop];")
    p.at("unary").block("$_a = discriminant((((*$inst) as Unary).1: Unary)); switchInt(move $_a) -> [0: @_next, "
                        "otherwise: @stop];")
    p.block("$_a = &(((*$inst) as Unary).2: Id); $_b = copy (*$_a); $cursor = move $_b; goto -> @next;")
    p.at("binary").block("$_a = discriminant((((*$inst) as Binary).2: Bin)); switchInt(move $_a) -> [%maskTag: "
                         "@andMask, %shiftTag: @rightShift, otherwise: @stop];")
    p.at("andMask").call("$left = &(((*$inst) as Binary).1: Id); $right = &(((*$inst) as Binary).3: Id); $_a = "
                         "copy (*$left); $leftConst = Scatter::exact_constant(copy _1, copy _2, move $_a)")
    p.call("$dropA = const true; $_a = copy (*$right); $rightConst = Scatter::exact_constant(copy _1, copy _2, "
           "move $_a)")
    p.block("$dropA = const false; $_a = move $leftConst; $dropPair = const true; $dropB = const true; $masks = "
            "(move $_a, copy $rightConst); $_b = discriminant(($masks.0: Const)); switchInt(move $_b) -> [0: "
            "@leftNone, 1: @leftSome, otherwise: @invalid];")
    p.at("rightShift").call("$source = &(((*$inst) as Binary).1: Id); $_a = &(((*$inst) as Binary).3: Id); $_b = "
                            "copy (*$_a); $amountQ = Scatter::exact_constant(copy _1, copy _2, move $_b)")
    p.call("$amountR = <Const as Try>::branch(move $amountQ)")
    p.block("$_a = discriminant($amountR); switchInt(move $_a) -> [0: @convert, 1: @noAmount, otherwise: "
            "@invalid];")
    p.at("slice").block("$sliced = &(((*$inst) as Slice).1: Id); $_a = &$sliced; $delta = &(((*$inst) as "
                        "Slice).2: usize); $_b = &$delta; $_c = &(((*$inst) as Slice).3: usize); $_d = &$_c; $_e "
                        "= no_retag copy (*$_d); $_f = copy (*$_e); $_g = %wide(move $_f, copy _4); "
                        "switchInt(move $_g) -> [0: @stop, otherwise: @_next];")
    p.call("$_a = copy $offset; $_b = copy (*$delta); $combined = U::%sliceOp(move $_a, move $_b)")
    p.call("$sliceR = Size::branch(move $combined)")
    p.block("$_a = discriminant($sliceR); switchInt(move $_a) -> [0: @afterSlice, 1: @failedSlice, otherwise: "
            "@invalid];")
    p.at("afterSlice").block("$_a = copy (($sliceR as Continue).0: usize); $offset = copy $_a; $_b = copy "
                             "(*$sliced); $cursor = move $_b; goto -> @next;")
    p.at("failedSlice").call("_0 = <Option<BitSlice> as FromResidual<Option<!>>>::from_residual(const "
                             "Option::<!>::None)")
    p.block("goto -> @finish;")
    p.at("convert").call("$_a = move (($amountR as Continue).0: BigUint); $amountVal = move $_a; $_b = "
                         "&$amountVal; $amountConvert = <BigUint as ToPrimitive>::to_usize(move $_b)")
    p.call("$amountOpt = Size::branch(move $amountConvert)")
    p.block("$_a = discriminant($amountOpt); switchInt(move $_a) -> [0: @checked, 1: @failedCast, otherwise: "
            "@invalid];")
    p.at("noAmount").call("_0 = <Option<BitSlice> as FromResidual<Option<!>>>::from_residual(const "
                          "Option::<!>::None)")
    p.block("goto -> @finish;")
    p.at("checked").call("$amount = copy (($amountOpt as Continue).0: usize); drop($amountVal)")
    p.call("$_a = copy $offset; $checkQ = U::%shiftOp(move $_a, copy $amount)")
    p.call("$checkR = Size::branch(move $checkQ)")
    p.block("$_a = discriminant($checkR); switchInt(move $_a) -> [0: @shifted, 1: @failedShift, otherwise: "
            "@invalid];")
    p.at("failedCast").call("_0 = <Option<BitSlice> as FromResidual<Option<!>>>::from_residual(const "
                            "Option::<!>::None)")
    p.block("drop($amountVal) -> [return: @finish, unwind: @_cleanup];")
    p.at("shifted").block("$_a = copy (($checkR as Continue).0: usize); $offset = copy $_a; $_b = copy "
                          "(*$source); $cursor = move $_b; goto -> @next;")
    p.at("failedShift").call("_0 = <Option<BitSlice> as FromResidual<Option<!>>>::from_residual(const "
                             "Option::<!>::None)")
    p.block("goto -> @finish;")
    p.at("leftNone").block("$_a = discriminant(($masks.1: Const)); switchInt(move $_a) -> [1: @rightMask, 0: "
                           "@ambiguous, otherwise: @invalid];")
    p.at("ambiguous").block("$_a = discriminant(($masks.0: Const)); switchInt(move $_a) -> [1: @discard, 0: "
                            "@dropLeft, otherwise: @invalid];")
    p.at("leftSome").block("$_a = discriminant(($masks.1: Const)); switchInt(move $_a) -> [0: @leftMask, 1: "
                           "@ambiguous, otherwise: @invalid];")
    p.at("leftMask").block("$dropB = const false; $_a = move ((($masks.0: Const) as Some).0: BigUint); $_b = "
                           "copy (*$right); $pair = (move $_b, copy $_a); goto -> @check;")
    p.at("rightMask").block("$dropPair = const false; $_a = move ((($masks.1: Const) as Some).0: BigUint); $_b = "
                            "copy (*$left); $pair = (move $_b, copy $_a); goto -> @check;")
    p.at("check").call("$base = copy ($pair.0: Id); $mask = move ($pair.1: BigUint); $dropPair = const false; "
                       "$dropB = const false; $low = low_mask(copy _4)")
    p.call("$_a = copy $offset; $needed = <BigUint as %alignOp<usize>>::%alignMethod(move $low, move $_a)")
    p.call("$_a = &$mask; $_b = &$needed; $selected = <&BigUint as %mergeOp>::%mergeMethod(move $_a, move $_b)")
    p.call("$_a = &$selected; $_b = &$needed; $rejects = <BigUint as PartialEq>::%require(move $_a, move $_b)")
    p.block("switchInt(move $rejects) -> [0: @advance, otherwise: @reject];")
    p.at("reject").call("drop($selected)")
    p.call("_0 = Option::<BitSlice>::None; drop($needed)")
    p.call("drop($mask)")
    p.block("$dropA = const false; goto -> @finish;")
    p.at("advance").call("drop($selected)")
    p.call("$cursor = copy $base; drop($needed)")
    p.call("drop($mask)")
    p.block("$dropA = const false; goto -> @next;")
    p.at("stop").call("$_a = copy $offset; $finishQ = U::checked_add(move $_a, copy _4)")
    p.call("$finishR = Size::branch(move $finishQ)")
    p.block("$_a = discriminant($finishR); switchInt(move $_a) -> [0: @bound, 1: @noBound, otherwise: @invalid];")
    p.at("bound").call("$total = copy (($finishR as Continue).0: usize); $_a = &((*_1).2: Registers); $_b = "
                       "&$cursor; $sizeQ = Registers::get::<Id>(move $_a, copy $_b)")
    p.call("$sizeR = TypeOf::branch(move $sizeQ)")
    p.block("$_a = discriminant($sizeR); switchInt(move $_a) -> [0: @widthFinal, 1: @noWidth, otherwise: "
            "@invalid];")
    p.at("noBound").call("_0 = <Option<BitSlice> as FromResidual<Option<!>>>::from_residual(const "
                         "Option::<!>::None)")
    p.block("goto -> @finish;")
    p.at("widthFinal").call("$_a = copy (($sizeR as Continue).0: &Ty); $size = Ty::width(copy $_a)")
    p.call("$_a = %endCmp(copy $total, move $size); $_b = copy $cursor; $_c = copy $offset; $_d = BitSlice { "
           "root: move $_b, offset: move $_c }; _0 = core::bool::<impl bool>::then_some::<BitSlice>(move $_a, "
           "move $_d)")
    p.block("drop($seen) -> [return: @done, unwind continue];")
    p.at("noWidth").call("_0 = <Option<BitSlice> as FromResidual<Option<!>>>::from_residual(const "
                         "Option::<!>::None)")
    p.block("goto -> @finish;")
    p.at("finish").block("drop($seen) -> [return: @done, unwind continue];")
    p.at("done").block("return;")
    p.at("dropLeft").block("$_a = discriminant(($masks.1: Const)); switchInt(move $_a) -> [1: @dropRight, 0: "
                           "@release, otherwise: @invalid];")
    p.at("release").block("$dropPair = const false; $dropB = const false; $dropA = const false; goto -> @stop;")
    p.at("dropRight").block("switchInt(copy $dropPair) -> [0: @release, otherwise: @_next];")
    p.block("drop(((($masks.1: Const) as Some).0: BigUint)) -> [return: @release, unwind: @_cleanup];")
    p.at("discard").block("switchInt(copy $dropB) -> [0: @dropLeft, otherwise: @_next];")
    p.block("drop(((($masks.0: Const) as Some).0: BigUint)) -> [return: @dropLeft, unwind: @_cleanup];")
    s = complete(p)

    p = normalized(text, LANE)
    p.normal("$startQ = Scatter::defining_instruction(copy _1, copy _2, copy _3)")
    p.normal("$startR = Fetch::branch(move $startQ)")
    p.block("$_a = discriminant($startR); switchInt(move $_a) -> [0: @read, 1: @noOuter, otherwise: @invalid];")
    p.at("invalid").block("unreachable;")
    p.at("read").block("$outer = copy (($startR as Continue).0: &Inst); $_a = discriminant((*$outer)); "
                       "switchInt(move $_a) -> [8: @simple, otherwise: @reject];")
    p.at("noOuter").block("_0 = <Option<LaneMatch> as FromResidual<Option<!>>>::from_residual(const "
                          "Option::<!>::None) -> [return: @done, unwind continue];")
    p.at("reject").block("_0 = Option::<LaneMatch>::None; goto -> @done;")
    p.at("simple").normal("$dst = &(((*$outer) as Mux).0: Id); $gate = &(((*$outer) as Mux).1: Id); $value = "
                          "&(((*$outer) as Mux).2: Id); $base = &(((*$outer) as Mux).3: Id); $_a = copy "
                          "(*$value); $inner = Scatter::defining_instruction(copy _1, copy _2, move $_a)")
    p.block("$_a = discriminant($inner); switchInt(move $_a) -> [1: @nested, 0: @regular, otherwise: @invalid];")
    p.at("nested").block("$_a = no_retag copy (($inner as Some).0: &Inst); $_b = discriminant((*$_a)); "
                         "switchInt(move $_b) -> [8: @_next, otherwise: @regular];")
    p.normal("$_a = no_retag copy (($inner as Some).0: &Inst); $arm = &(((*$_a) as Mux).0: Id); $_b = no_retag "
             "copy (($inner as Some).0: &Inst); $_c = &(((*$_b) as Mux).1: Id); $_d = no_retag copy (($inner as "
             "Some).0: &Inst); $innerValue = &(((*$_d) as Mux).2: Id); $_e = no_retag copy (($inner as Some).0: "
             "&Inst); $fallback = &(((*$_e) as Mux).3: Id); $_f = copy (*$_c); $exactQ = "
             "match_exact_equality(copy _1, copy _2, move $_f)")
    p.block("$_a = discriminant($exactQ); switchInt(move $_a) -> [1: @takeKey, 0: @regular, otherwise: @invalid];")
    p.at("takeKey").call("$known = move (($exactQ as Some).0: ExactEquality); $_a = copy (*$fallback); $insideQ "
                         "= resolve_low_slice(copy _1, copy _2, move $_a, copy _4)")
    p.block("$_a = discriminant($insideQ); switchInt(move $_a) -> [1: @matchBase, 0: @make, otherwise: @invalid];")
    p.at("matchBase").call("$inside = copy (($insideQ as Some).0: BitSlice); $_a = copy (*$base); $outsideQ = "
                           "resolve_low_slice(copy _1, copy _2, move $_a, copy _4)")
    p.block("$_a = discriminant($outsideQ); switchInt(move $_a) -> [1: @matchOuter, 0: @make, otherwise: "
            "@invalid];")
    p.at("matchOuter").call("$_a = copy (($outsideQ as Some).0: BitSlice); $_b = &$inside; $_c = &$_a; "
                            "$sameCheck = <BitSlice as PartialEq>::%sameBase(move $_b, move $_c)")
    p.block("switchInt(move $sameCheck) -> [0: @make, otherwise: @_next];")
    p.call("$_a = &((*_1).2: Registers); $widthQ = Registers::get::<Id>(move $_a, copy $innerValue)")
    p.call("$widthR = Type::map::<usize, for<'a> fn(&'a Ty) -> usize {Ty::width}>(move $widthQ, Ty::width)")
    p.call("$_a = &$widthR; $_b = Opt::Some(copy _4); $_c = &$_b; $sized = <Option<usize> as "
           "PartialEq>::%sameWidth(move $_a, move $_c)")
    p.block("switchInt(move $sized) -> [0: @make, otherwise: @_next];")
    p.call("$_a = copy (*$gate); $gateValue = Reg::Some(move $_a); $selector = copy ($known.0: Id); $_b = "
           "&($known.1: BigUint); $literalQ = <BigUint as ToPrimitive>::to_u64(move $_b)")
    p.call("$literalR = <Option<u64> as Try>::branch(move $literalQ)")
    p.block("$_a = discriminant($literalR); switchInt(move $_a) -> [0: @getKey, 1: @badKey, otherwise: @invalid];")
    p.at("getKey").block("$_a = copy (($literalR as Continue).0: u64); $_b = copy (*$innerValue); $_c = copy "
                         "(*$dst); $_d = copy (*$arm); $_e = LaneMatch { gate: move $gateValue, selector: move "
                         "$selector, key: copy $_a, value: move $_b, base: copy $inside, outer_mux: move $_c, "
                         "inner_mux: move $_d }; _0 = Option::<LaneMatch>::Some(move $_e); goto -> @rejected;")
    p.at("badKey").call("_0 = <Option<LaneMatch> as FromResidual<Option<!>>>::from_residual(const "
                        "Option::<!>::None)")
    p.block("goto -> @rejected;")
    p.at("make").block("drop($known) -> [return: @regular, unwind continue];")
    p.at("regular").normal("$_a = copy (*$gate); $outerQ = match_exact_equality(copy _1, copy _2, move $_a)")
    p.normal("$outerR = <Option<ExactEquality> as Try>::branch(move $outerQ)")
    p.block("$_a = discriminant($outerR); switchInt(move $_a) -> [0: @takeRegular, 1: @noRegular, otherwise: "
            "@invalid];")
    p.at("takeRegular").call("$_a = move (($outerR as Continue).0: ExactEquality); $test = move $_a; $_b = copy "
                             "(*$base); $lowQ = resolve_low_slice(copy _1, copy _2, move $_b, copy _4)")
    p.call("$lowR = <Option<BitSlice> as Try>::branch(move $lowQ)")
    p.block("$_a = discriminant($lowR); switchInt(move $_a) -> [0: @takeBase, 1: @noBase, otherwise: @invalid];")
    p.at("noRegular").block("_0 = <Option<LaneMatch> as FromResidual<Option<!>>>::from_residual(const "
                            "Option::<!>::None) -> [return: @done, unwind continue];")
    p.at("takeBase").call("$fallbackBase = copy (($lowR as Continue).0: BitSlice); $_a = &((*_1).2: Registers); "
                          "$trueQ = Registers::get::<Id>(move $_a, copy $value)")
    p.call("$trueR = Type::map::<usize, for<'a> fn(&'a Ty) -> usize {Ty::width}>(move $trueQ, Ty::width)")
    p.call("$_a = &$trueR; $_b = Opt::Some(copy _4); $_c = &$_b; $wrong = <Option<usize> as "
           "PartialEq>::%different(move $_a, move $_c)")
    p.block("switchInt(move $wrong) -> [0: @getValue, otherwise: @rejectTrue];")
    p.at("noBase").call("_0 = <Option<LaneMatch> as FromResidual<Option<!>>>::from_residual(const "
                        "Option::<!>::None)")
    p.block("goto -> @unguarded;")
    p.at("rejectTrue").block("_0 = Option::<LaneMatch>::None; goto -> @unguarded;")
    p.at("getValue").call("$none = Reg::None; $cond = copy ($test.0: Id); $_a = &($test.1: BigUint); $keyQ = "
                          "<BigUint as ToPrimitive>::to_u64(move $_a)")
    p.call("$keyR = <Option<u64> as Try>::branch(move $keyQ)")
    p.block("$_a = discriminant($keyR); switchInt(move $_a) -> [0: @makeKey, 1: @missingKey, otherwise: "
            "@invalid];")
    p.at("makeKey").block("$_a = copy (($keyR as Continue).0: u64); $_b = copy (*$value); $_c = copy (*$dst); "
                          "$_d = copy (*$dst); $_e = LaneMatch { gate: move $none, selector: move $cond, key: "
                          "copy $_a, value: move $_b, base: copy $fallbackBase, outer_mux: move $_c, inner_mux: "
                          "move $_d }; _0 = Option::<LaneMatch>::Some(move $_e); drop($test) -> [return: @done, "
                          "unwind continue];")
    p.at("missingKey").call("_0 = <Option<LaneMatch> as FromResidual<Option<!>>>::from_residual(const "
                            "Option::<!>::None)")
    p.block("goto -> @unguarded;")
    p.at("unguarded").block("drop($test) -> [return: @done, unwind continue];")
    p.at("rejected").block("drop($known) -> [return: @done, unwind continue];")
    p.at("done").block("return;")
    lane = complete(p)

    p = normalized(text, MASK)
    p.normal("$dropOne = const false; $one = <BigUint as One>::one()")
    p.normal("$power = <BigUint as Shl<usize>>::shl(move $one, copy _1)")
    p.call("$dropOne = const true; $unit = <BigUint as One>::one()")
    p.call("$dropOne = const false; _0 = <BigUint as %maskOp>::%maskMethod(move $power, move $unit)")
    p.block("$dropOne = const false; return;")
    mask = complete(p)

    cmp = {"eq": "==", "ne": "!=", "Gt": ">", "Ge": ">=", "Lt": "<", "Le": "<="}

    def method(m, field):
        op = m[field + "Op"]
        if m[field + "Method"] != op.lower():
            raise ValueError("inconsistent BigUint operation")
        return {"Shl": "<<", "Shr": ">>", "BitAnd": "&", "BitOr": "|", "Sub": "-", "Add": "+"}[op]

    return (cmp[lane["sameBase"]], cmp[lane["sameWidth"]], cmp[lane["different"]], nat(s["initial"]),
            cmp[s["pastEnd"]], cmp[s["wide"]], s["sliceOp"], {"11": "Shr", "10": "Shl"}[s["shiftTag"]],
            s["shiftOp"], {"7": "And", "8": "Or"}[s["maskTag"]], method(s, "align"), method(s, "merge"),
            cmp[s["require"]], cmp[s["endCmp"]], method(mask, "mask"))


def emit(rules):
    (same, accept, reject, initial, past, size, add, shr, shift, band, align, mask, test, final, low) = rules
    op = {"checked_add": "+", "checked_mul": "*", "<<": "<<<", ">>": ">>>", "&": "&&&", "|": "|||"}
    return f"""
namespace Optimizer.Projected.Scatter.Slices

def sameBase (inner outer : Nat × Nat) := inner {same} outer
def acceptGuard (value lane : Nat) := value {accept} lane
def rejectDirect (value lane : Nat) := value {reject} lane
def initial : Nat := {initial}
def past (stop width : Nat) : Bool := stop {past} width
def enough (slice lane : Nat) : Bool := slice {size} lane
def advance (offset n : Nat) := offset {op[add]} n
def shiftTag := {"true" if shr == "Shr" else "false"}
def moved (offset n : Nat) := offset {op[shift]} n
def andTag := {"true" if band == "And" else "false"}
def alignMask (p n : Nat) := p {op[align]} n
def masked (p q : Nat) := p {op[mask]} q
def missing (intersection needed : Nat) := intersection {test} needed
def fits (stop width : Nat) : Bool := stop {final} width
def lowMask (width : Nat) := (1 <<< width) {low} 1

theorem sliceMatch_base : sameBase (0,1) (0,2) = false := by decide
theorem sliceMatch_match : acceptGuard 2 3 = false := by decide
theorem sliceMatch_direct : rejectDirect 2 3 = true := by decide
theorem sliceMatch_initial : initial = 0 := by decide
theorem sliceMatch_range : past 7 7 = false := by decide
theorem sliceMatch_size : enough 3 2 = true := by decide
theorem sliceMatch_slice : advance 3 4 = 7 := by decide
theorem sliceMatch_shift : shiftTag = true := by decide
theorem sliceMatch_distance : moved 2 7 = 9 := by decide
theorem sliceMatch_mask : andTag = true := by decide
theorem sliceMatch_align : alignMask 3 1 = 6 := by decide
theorem sliceMatch_merge : masked 6 3 = 2 := by decide
theorem sliceMatch_test : missing 1 3 = true := by decide
theorem sliceMatch_finish : fits 8 8 = true := by decide
theorem sliceMatch_ones : lowMask 5 = 31 := by decide

#print axioms sliceMatch_base
#print axioms sliceMatch_match
#print axioms sliceMatch_direct
#print axioms sliceMatch_initial
#print axioms sliceMatch_range
#print axioms sliceMatch_size
#print axioms sliceMatch_slice
#print axioms sliceMatch_shift
#print axioms sliceMatch_distance
#print axioms sliceMatch_mask
#print axioms sliceMatch_align
#print axioms sliceMatch_merge
#print axioms sliceMatch_test
#print axioms sliceMatch_finish
#print axioms sliceMatch_ones
end Optimizer.Projected.Scatter.Slices
"""
