"""Match selector aliases and both constant positions in packed scatter."""

import re

from sir_scatter_rules import complete, nat, reader

MATCH = "match_exact_equality"
IDENT = "identity_preserves_low_bits"
MODULE = "pass_packed_scatter_store::"
SELECTOR = MODULE + "canonical_selector"
SUM = SELECTOR + "::{closure#0}"
NONZERO = SELECTOR + "::{closure#1}"
EXACT = MODULE + "exact_constant"
FITS = MODULE + "fits_width"


def from_source(function, one, path):
    source = "".join(function(path, name) for name in
                     (MATCH, "canonical_selector", IDENT, "exact_constant", "fits_width"))
    expected = """
fn match_exact_equality(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    defs: &HashMap<RegisterId, DefSite>,
    condition: RegisterId,
) -> Option<ExactEquality> {
    let mut cursor = condition;
    let mut seen = HashSet::default();
    while seen.insert(cursor) {
        match defining_instruction(eu, defs, cursor)? {
            SIRInstruction::Unary(dst, UnaryOp::ToTwoState | UnaryOp::Ident, inner)
                if eu.register_map.get(dst)?.width() == ALIAS_OUT
                    && eu.register_map.get(inner)?.width() == ALIAS_IN =>
            {
                cursor = *inner;
            }
            SIRInstruction::Unary(dst, UnaryOp::Or, inner)
                if eu.register_map.get(dst)?.width() == REDUCE_OUT
                    && eu.register_map.get(inner)?.width() == REDUCE_IN =>
            {
                cursor = *inner;
            }
            _ => break,
        }
    }
    let SIRInstruction::Binary(result, lhs, BinaryOp::OPCODE, rhs) =
        defining_instruction(eu, defs, cursor)?
    else {
        return None;
    };
    if eu.register_map.get(result)?.width() != ONE {
        return None;
    }
    let lhs_constant = exact_constant(eu, defs, *lhs);
    let rhs_constant = exact_constant(eu, defs, *rhs);
    let (selector, key_reg, key) = match (lhs_constant, rhs_constant) {
        (None, Some(key)) => (*lhs, *rhs, key),
        (Some(key), None) => (*rhs, *lhs, key),
        _ => return None,
    };
    let compare_width = eu.register_map.get(&selector)?.width();
    if compare_width EMPTY 0 || eu.register_map.get(&key_reg)?.width() COMPARE compare_width {
        return None;
    }
    let selector = canonical_selector(eu, defs, selector);
    let selector_width = eu.register_map.get(&selector)?.width();
    let key = truncate(key, compare_width);
    if selector_width ROOT 0 || !fits_width(&key, selector_width) {
        return None;
    }
    Some(ExactEquality { selector, key })
}
fn canonical_selector(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    defs: &HashMap<RegisterId, DefSite>,
    mut register: RegisterId,
) -> RegisterId {
    let mut seen = HashSet::default();
    while seen.insert(register) {
        match defining_instruction(eu, defs, register) {
            Some(SIRInstruction::Unary(dst, UnaryOp::Ident, inner))
                if identity_preserves_low_bits(eu, *dst, *inner) =>
            {
                register = *inner;
            }
            Some(SIRInstruction::Concat(dst, parts)) if !parts.is_empty() => {
                let Some((&low, high)) = parts.split_last() else {
                    break;
                };
                let Some(low_width) = eu.register_map.get(&low).map(RegisterType::width) else {
                    break;
                };
                let Some(total) = high.iter().try_fold(low_width, |sum, part| {
                    sum.ACCUM(eu.register_map.get(part)?.width())
                }) else {
                    break;
                };
                if eu.register_map.get(dst).map(RegisterType::width) LENGTH Some(total)
                    || high.iter().TEST(|part| {
                        exact_constant(eu, defs, *part).HIGH(|value| !value.is_zero())
                    })
                {
                    break;
                }
                register = low;
            }
            Some(SIRInstruction::Slice(dst, source, OFFSET, width))
                if *width
                    SOURCE_WIDTH eu
                        .register_map
                        .get(source)
                        .map(RegisterType::width)
                        .unwrap_or(0)
                    && identity_preserves_low_bits(eu, *dst, *source) =>
            {
                register = *source;
            }
            _ => break,
        }
    }
    register
}
fn identity_preserves_low_bits(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    destination: RegisterId,
    source: RegisterId,
) -> bool {
    let Some(destination) = eu.register_map.get(&destination) else {
        return false;
    };
    let Some(source) = eu.register_map.get(&source) else {
        return false;
    };
    source.width() NONZERO 0 && destination.width() EXTENT source.width() && !source.is_signed()
}
fn exact_constant(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    defs: &HashMap<RegisterId, DefSite>,
    register: RegisterId,
) -> Option<BigUint> {
    evaluate(&eu.register_map, register, &mut HashMap::default(), |reg| {
        defining_instruction(eu, defs, reg)
    })
}
fn fits_width(value: &BigUint, width: usize) -> bool {
    value.is_zero() || value.bits() LIMIT width as u64
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    pattern = pattern.replace("ALIAS_OUT", r"(\d+)")
    pattern = pattern.replace("REDUCE_OUT", r"(\d+)")
    pattern = pattern.replace("OPCODE", r"(Eq|Ne)")
    pattern = pattern.replace("ONE", r"(\d+)")
    pattern = pattern.replace("EMPTY", r"(==|!=)")
    pattern = pattern.replace("COMPARE", r"(==|!=)")
    pattern = pattern.replace("ROOT", r"(==|!=)")
    pattern = pattern.replace("ACCUM", r"(checked_add|checked_mul)")
    pattern = pattern.replace("LENGTH", r"(==|!=)")
    pattern = pattern.replace("TEST", r"(any|all)")
    pattern = pattern.replace("HIGH", r"(is_none_or|is_some_and)")
    pattern = pattern.replace("OFFSET", r"(\d+)")
    pattern = pattern.replace("SOURCE_WIDTH", r"(==|!=)")
    pattern = pattern.replace("NONZERO", r"(==|!=)")
    pattern = pattern.replace("EXTENT", r"(>=|<)")
    pattern = pattern.replace("LIMIT", r"(<=|>)")
    pattern = pattern.replace("ALIAS_IN", r"(\d+)")
    pattern = pattern.replace("REDUCE_IN", r"(\d+)")
    return one("^" + pattern + "$", source)


def normalized(text, name):
    p = reader(text, name)
    for old, new in (
        ("std::collections::", ""),
        ("std::slice::", ""),
        ("std::hash::", ""),
        ("std::option::", ""),
        ("std::vec::", ""),
        ("std::iter::", ""),
        ("std::ops::", ""),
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
        ("<Option<usize> as Try>", "Size"),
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
    ):
        p.graph = {k: v.replace(old, new) for k, v in p.graph.items()}
    return p


def from_mir(text):
    p = normalized(text, IDENT)
    p.normal("$_a = &((*_1).2: Registers); $_b = &_2; $destTy = Registers::get::<Id>(move $_a, copy $_b)")
    p.block("$_a = discriminant($destTy); switchInt(move $_a) -> [1: @getSource, 0: @noDest, otherwise: @bad];")
    p.at("getSource").normal("$dest = copy (($destTy as Some).0: &Ty); $_a = &((*_1).2: Registers); $_b = &_3; "
                             "$srcTy = Registers::get::<Id>(move $_a, copy $_b)")
    p.block("$_a = discriminant($srcTy); switchInt(move $_a) -> [1: @width, 0: @noSource, otherwise: @bad];")
    p.at("noDest").block("_0 = const false; goto -> @done;")
    p.at("width").normal("$src = copy (($srcTy as Some).0: &Ty); $bits = Ty::width(copy $src)")
    p.block("$_a = %nonzero(move $bits, const 0_usize); switchInt(move $_a) -> [0: @reject, otherwise: @_next];")
    p.normal("$dstWidth = Ty::width(copy $dest)")
    p.normal("$sourceWidth = Ty::width(copy $src)")
    p.block("$_a = %extent(move $dstWidth, move $sourceWidth); switchInt(move $_a) -> [0: @reject, otherwise: "
            "@_next];")
    p.normal("$signed = Ty::is_signed(copy $src)")
    p.block("_0 = Not(move $signed); goto -> @done;")
    p.at("noSource").block("_0 = const false; goto -> @done;")
    p.at("reject").block("_0 = const false; goto -> @done;")
    p.at("done").block("return;")
    p.at("bad").block("unreachable;")
    ident = complete(p)

    p = normalized(text, MATCH)
    p.block("$dropLeft = const false; $hasKey = const false; $rightLive = const false; $leftLive = const false; "
            "$cursor = copy _3; $seen = <Visited as Default>::default() -> [return: @next, unwind continue];")
    p.at("next").call("$_a = &mut $seen; $_b = copy $cursor; $fresh = Visited::insert(move $_a, move $_b)")
    p.block("switchInt(move $fresh) -> [0: @findCompare, otherwise: @_next];")
    p.call("$_a = copy $cursor; $foundInst = Scatter::defining_instruction(copy _1, copy _2, move $_a)")
    p.call("$gotInst = Fetch::branch(move $foundInst)")
    p.block("$_a = discriminant($gotInst); switchInt(move $_a) -> [0: @inspect, 1: @unavailable, otherwise: "
            "@bad];")
    p.at("bad").block("unreachable;")
    p.at("inspect").block("$inst = copy (($gotInst as Continue).0: &Inst); $_a = discriminant((*$inst)); "
                          "switchInt(move $_a) -> [2: @_next, otherwise: @findCompare];")
    p.block("$_a = discriminant((((*$inst) as Unary).1: Unary)); switchInt(move $_a) -> [0: @identity, 1: "
            "@convert, 8: @reduce, otherwise: @findCompare];")
    p.at("unavailable").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @fail;")
    p.at("reduce").call("$_a = &(((*$inst) as Unary).0: Id); $_b = &$_a; $redSrc = &(((*$inst) as Unary).2: Id); "
                        "$redSrcRef = &$redSrc; $_c = &((*_1).2: Registers); $_d = no_retag copy (*$_b); $redTyQ "
                        "= Registers::get::<Id>(move $_c, copy $_d)")
    p.call("$redTyR = TypeOf::branch(move $redTyQ)")
    p.block("$_a = discriminant($redTyR); switchInt(move $_a) -> [0: @orDst, 1: @missingOr, otherwise: @bad];")
    p.at("identity").call("$dst = &(((*$inst) as Unary).0: Id); $dstRef = &$dst; $src = &(((*$inst) as Unary).2: "
                          "Id); $srcRef = &$src; $_a = &((*_1).2: Registers); $_b = no_retag copy (*$dstRef); "
                          "$castTyQ = Registers::get::<Id>(move $_a, copy $_b)")
    p.call("$castTyR = TypeOf::branch(move $castTyQ)")
    p.block("$_a = discriminant($castTyR); switchInt(move $_a) -> [0: @identDst, 1: @missingId, otherwise: @bad];")
    p.at("convert").call("$dst = &(((*$inst) as Unary).0: Id); $dstRef = &$dst; $src = &(((*$inst) as Unary).2: "
                         "Id); $srcRef = &$src; $_a = &((*_1).2: Registers); $_b = no_retag copy (*$dstRef); "
                         "$twoTyQ = Registers::get::<Id>(move $_a, copy $_b)")
    p.call("$twoTyR = TypeOf::branch(move $twoTyQ)")
    p.block("$_a = discriminant($twoTyR); switchInt(move $_a) -> [0: @twoDst, 1: @missingTwo, otherwise: @bad];")
    p.at("identDst").call("$_a = copy (($castTyR as Continue).0: &Ty); $dstWidth = Ty::width(copy $_a)")
    p.block("$_a = Eq(move $dstWidth, const %aliasOut); switchInt(move $_a) -> [0: @findCompare, otherwise: "
            "@_next];")
    p.call("$_a = &((*_1).2: Registers); $_b = no_retag copy (*$srcRef); $srcTyQ = Registers::get::<Id>(move "
           "$_a, copy $_b)")
    p.call("$srcTyR = TypeOf::branch(move $srcTyQ)")
    p.block("$_a = discriminant($srcTyR); switchInt(move $_a) -> [0: @idSrc, 1: @missingIdSrc, otherwise: @bad];")
    p.at("missingId").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @fail;")
    p.at("idSrc").call("$_a = copy (($srcTyR as Continue).0: &Ty); $sourceWidth = Ty::width(copy $_a)")
    p.block("$_a = Eq(move $sourceWidth, const %srcBits); switchInt(move $_a) -> [0: @findCompare, otherwise: "
            "@advance];")
    p.at("advance").block("$_a = copy (*$src); $cursor = move $_a; goto -> @next;")
    p.at("missingIdSrc").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @fail;")
    p.at("twoDst").call("$_a = copy (($twoTyR as Continue).0: &Ty); $twoWidth = Ty::width(copy $_a)")
    p.block("$_a = Eq(move $twoWidth, const %aliasOut); switchInt(move $_a) -> [0: @findCompare, otherwise: "
            "@_next];")
    p.call("$_a = &((*_1).2: Registers); $_b = no_retag copy (*$srcRef); $innerQ = Registers::get::<Id>(move "
           "$_a, copy $_b)")
    p.call("$innerR = TypeOf::branch(move $innerQ)")
    p.block("$_a = discriminant($innerR); switchInt(move $_a) -> [0: @twoSrc, 1: @missingTwoSrc, otherwise: "
            "@bad];")
    p.at("missingTwo").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @fail;")
    p.at("twoSrc").call("$_a = copy (($innerR as Continue).0: &Ty); $innerBits = Ty::width(copy $_a)")
    p.block("$_a = Eq(move $innerBits, const %srcBits); switchInt(move $_a) -> [0: @findCompare, otherwise: "
            "@advance];")
    p.at("missingTwoSrc").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @fail;")
    p.at("orDst").call("$_a = copy (($redTyR as Continue).0: &Ty); $redWidth = Ty::width(copy $_a)")
    p.block("$_a = Eq(move $redWidth, const %redDst); switchInt(move $_a) -> [0: @findCompare, otherwise: "
            "@_next];")
    p.call("$_a = &((*_1).2: Registers); $_b = no_retag copy (*$redSrcRef); $argQ = Registers::get::<Id>(move "
           "$_a, copy $_b)")
    p.call("$argR = TypeOf::branch(move $argQ)")
    p.block("$_a = discriminant($argR); switchInt(move $_a) -> [0: @orSrc, 1: @missingOrSrc, otherwise: @bad];")
    p.at("missingOr").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @fail;")
    p.at("orSrc").call("$_a = copy (($argR as Continue).0: &Ty); $argWidth = Ty::width(copy $_a)")
    p.block("$_a = Eq(move $argWidth, const %redIn); switchInt(move $_a) -> [0: @findCompare, otherwise: @_next];")
    p.block("$_a = copy (*$redSrc); $cursor = move $_a; goto -> @next;")
    p.at("missingOrSrc").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @fail;")
    p.at("findCompare").call("$_a = copy $cursor; $found = Scatter::defining_instruction(copy _1, copy _2, move "
                             "$_a)")
    p.call("$ins = Fetch::branch(move $found)")
    p.block("$_a = discriminant($ins); switchInt(move $_a) -> [0: @checkOpcode, 1: @missingCompare, otherwise: "
            "@bad];")
    p.at("checkOpcode").block("$cmp = copy (($ins as Continue).0: &Inst); $_a = discriminant((*$cmp)); "
                              "switchInt(move $_a) -> [1: @_next, otherwise: @noEquality];")
    p.block("$_a = discriminant((((*$cmp) as Binary).2: Bin)); switchInt(move $_a) -> [%opcode: @_next, "
            "otherwise: @noEquality];")
    p.call("$_a = &(((*$cmp) as Binary).0: Id); $lhs = &(((*$cmp) as Binary).1: Id); $rhs = &(((*$cmp) as "
           "Binary).3: Id); $_b = &((*_1).2: Registers); $typeQ = Registers::get::<Id>(move $_b, copy $_a)")
    p.call("$typeR = TypeOf::branch(move $typeQ)")
    p.block("$_a = discriminant($typeR); switchInt(move $_a) -> [0: @readResult, 1: @missingResult, otherwise: "
            "@bad];")
    p.at("missingCompare").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @fail;")
    p.at("noEquality").block("_0 = Equality::None; goto -> @fail;")
    p.at("readResult").call("$_a = copy (($typeR as Continue).0: &Ty); $resultWidth = Ty::width(copy $_a)")
    p.block("$_a = Ne(move $resultWidth, const %one); switchInt(move $_a) -> [0: @constants, otherwise: "
            "@noWidth];")
    p.at("missingResult").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @fail;")
    p.at("noWidth").block("_0 = Equality::None; goto -> @fail;")
    p.at("constants").call("$_a = copy (*$lhs); $leftValue = Scatter::exact_constant(copy _1, copy _2, move $_a)")
    p.call("$dropLeft = const true; $_a = copy (*$rhs); $rightValue = Scatter::exact_constant(copy _1, copy _2, "
           "move $_a)")
    p.block("$dropLeft = const false; $_a = move $leftValue; $leftLive = const true; $rightLive = const true; "
            "$choices = (move $_a, copy $rightValue); $_b = discriminant(($choices.0: Const)); switchInt(move "
            "$_b) -> [0: @rightOnly, 1: @leftOnly, otherwise: @bad];")
    p.at("rightOnly").block("$_a = discriminant(($choices.1: Const)); switchInt(move $_a) -> [1: @rightKey, 0: "
                            "@ambiguous, otherwise: @bad];")
    p.at("ambiguous").block("_0 = Equality::None; $_a = discriminant(($choices.0: Const)); switchInt(move $_a) "
                            "-> [1: @dropFirst, 0: @cleanup, otherwise: @bad];")
    p.at("leftOnly").block("$_a = discriminant(($choices.1: Const)); switchInt(move $_a) -> [0: @leftKey, 1: "
                           "@ambiguous, otherwise: @bad];")
    p.at("leftKey").block("$rightLive = const false; $_a = move ((($choices.0: Const) as Some).0: BigUint); $_b "
                          "= copy (*$rhs); $_c = copy (*$lhs); $pair = (move $_b, move $_c, copy $_a); goto -> "
                          "@chosen;")
    p.at("rightKey").block("$leftLive = const false; $_a = move ((($choices.1: Const) as Some).0: BigUint); $_b "
                           "= copy (*$lhs); $_c = copy (*$rhs); $pair = (move $_b, move $_c, copy $_a); goto -> "
                           "@chosen;")
    p.at("chosen").call("$argSelector = copy ($pair.0: Id); $keyRegister = copy ($pair.1: Id); $hasKey = const "
                        "true; $key = move ($pair.2: BigUint); $leftLive = const false; $rightLive = const "
                        "false; $_a = &((*_1).2: Registers); $_b = &$argSelector; $widthQ = "
                        "Registers::get::<Id>(move $_a, copy $_b)")
    p.call("$widthR = TypeOf::branch(move $widthQ)")
    p.block("$_a = discriminant($widthR); switchInt(move $_a) -> [0: @compareWidth, 1: @missingWidth, otherwise: "
            "@bad];")
    p.at("compareWidth").call("$_a = copy (($widthR as Continue).0: &Ty); $width = Ty::width(copy $_a)")
    p.block("$_a = %zero(copy $width, const 0_usize); switchInt(move $_a) -> [0: @_next, otherwise: @mismatch];")
    p.call("$_a = &((*_1).2: Registers); $_b = &$keyRegister; $keyTypeQ = Registers::get::<Id>(move $_a, copy "
           "$_b)")
    p.call("$keyTypeR = TypeOf::branch(move $keyTypeQ)")
    p.block("$_a = discriminant($keyTypeR); switchInt(move $_a) -> [0: @getKeyType, 1: @missingKeyType, "
            "otherwise: @bad];")
    p.at("missingWidth").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropKey;")
    p.at("getKeyType").call("$_a = copy (($keyTypeR as Continue).0: &Ty); $keyWidth = Ty::width(copy $_a)")
    p.block("$_a = %matchWidth(move $keyWidth, copy $width); switchInt(move $_a) -> [0: @_next, otherwise: "
            "@mismatch];")
    p.call("$canonical = Scatter::canonical_selector(copy _1, copy _2, copy $argSelector)")
    p.call("$_a = &((*_1).2: Registers); $_b = &$canonical; $selectorTypeQ = Registers::get::<Id>(move $_a, copy "
           "$_b)")
    p.call("$selectorTypeR = TypeOf::branch(move $selectorTypeQ)")
    p.block("$_a = discriminant($selectorTypeR); switchInt(move $_a) -> [0: @rootWidth, 1: @noRoot, otherwise: "
            "@bad];")
    p.at("missingKeyType").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropKey;")
    p.at("mismatch").block("_0 = Equality::None; goto -> @dropKey;")
    p.at("rootWidth").call("$_a = copy (($selectorTypeR as Continue).0: &Ty); $selectorWidth = Ty::width(copy "
                           "$_a)")
    p.call("$hasKey = const false; $_a = move $key; $truncated = truncate(move $_a, copy $width)")
    p.block("$_a = %empty(copy $selectorWidth, const 0_usize); switchInt(move $_a) -> [0: @_next, otherwise: "
            "@rejectWidth];")
    p.call("$_a = &$truncated; $fits = Scatter::fits_width(copy $_a, copy $selectorWidth)")
    p.block("switchInt(move $fits) -> [0: @rejectWidth, otherwise: @_next];")
    p.block("$_a = move $truncated; $_b = ExactEquality { selector: copy $canonical, key: move $_a }; _0 = "
            "Equality::Some(move $_b); $hasKey = const false; $dropLeft = const false; drop($seen) -> [return: "
            "@reject, unwind continue];")
    p.at("noRoot").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropKey;")
    p.at("rejectWidth").block("_0 = Equality::None; drop($truncated) -> [return: @dropKey, unwind: @_cleanup];")
    p.at("dropKey").block("switchInt(copy $hasKey) -> [0: @discardLeft, otherwise: @_next];")
    p.block("drop($key) -> [return: @discardLeft, unwind: @_cleanup];")
    p.at("discardLeft").block("$hasKey = const false; goto -> @returnKey;")
    p.at("returnKey").block("$dropLeft = const false; goto -> @fail;")
    p.at("fail").block("drop($seen) -> [return: @reject, unwind continue];")
    p.at("reject").block("return;")
    p.at("cleanup").block("$_a = discriminant(($choices.1: Const)); switchInt(move $_a) -> [1: @done, 0: "
                          "@discardRight, otherwise: @bad];")
    p.at("discardRight").block("$leftLive = const false; $rightLive = const false; goto -> @returnKey;")
    p.at("done").block("switchInt(copy $leftLive) -> [0: @discardRight, otherwise: @_next];")
    p.block("drop(((($choices.1: Const) as Some).0: BigUint)) -> [return: @discardRight, unwind: @_cleanup];")
    p.at("dropFirst").block("switchInt(copy $rightLive) -> [0: @cleanup, otherwise: @_next];")
    p.block("drop(((($choices.0: Const) as Some).0: BigUint)) -> [return: @cleanup, unwind: @_cleanup];")
    eq = complete(p)

    p = normalized(text, SELECTOR)
    p.block("$seen = <Visited as Default>::default() -> [return: @loop, unwind continue];")
    p.at("loop").call("$_a = &mut $seen; $_b = copy _3; $fresh = Visited::insert(move $_a, move $_b)")
    p.block("switchInt(move $fresh) -> [0: @stop, otherwise: @_next];")
    p.call("$_a = copy _3; $item = Scatter::defining_instruction(copy _1, copy _2, move $_a)")
    p.block("$_a = discriminant($item); switchInt(move $_a) -> [1: @dispatch, 0: @stop, otherwise: @invalid];")
    p.at("dispatch").block("$_a = no_retag copy (($item as Some).0: &Inst); $_b = discriminant((*$_a)); "
                           "switchInt(move $_b) -> [2: @ident, 6: @concat, 7: @slice, otherwise: @stop];")
    p.at("ident").block("$_a = no_retag copy (($item as Some).0: &Inst); $_b = discriminant((((*$_a) as "
                        "Unary).1: Unary)); switchInt(move $_b) -> [0: @_next, otherwise: @stop];")
    p.call("$_a = no_retag copy (($item as Some).0: &Inst); $_b = &(((*$_a) as Unary).0: Id); $_c = &$_b; $_d = "
           "no_retag copy (($item as Some).0: &Inst); $identValue = &(((*$_d) as Unary).2: Id); $_e = "
           "&$identValue; $_f = no_retag copy (*$_c); $_g = copy (*$_f); $_h = no_retag copy (*$_e); $_i = copy "
           "(*$_h); $identOk = identity_preserves_low_bits(copy _1, move $_g, move $_i)")
    p.block("switchInt(move $identOk) -> [0: @stop, otherwise: @_next];")
    p.block("$_a = copy (*$identValue); _3 = move $_a; goto -> @loop;")
    p.at("slice").block("$_a = no_retag copy (($item as Some).0: &Inst); switchInt(copy (((*$_a) as Slice).2: "
                        "usize)) -> [%offset: @_next, otherwise: @stop];")
    p.call("$_a = no_retag copy (($item as Some).0: &Inst); $_b = &(((*$_a) as Slice).0: Id); $sliceDst = &$_b; "
           "$_c = no_retag copy (($item as Some).0: &Inst); $source = &(((*$_c) as Slice).1: Id); $size = "
           "&$source; $_d = no_retag copy (($item as Some).0: &Inst); $_e = &(((*$_d) as Slice).3: usize); $_f = "
           "&$_e; $_g = no_retag copy (*$_f); $cutSize = copy (*$_g); $_h = &((*_1).2: Registers); $_i = "
           "no_retag copy (*$size); $inputTy = Registers::get::<Id>(move $_h, copy $_i)")
    p.call("$sourceSize = Type::map::<usize, for<'a> fn(&'a Ty) -> usize {Ty::width}>(move $inputTy, Ty::width)")
    p.call("$sourceWidth = Opt::unwrap_or(move $sourceSize, const 0_usize)")
    p.block("$_a = %testSlice(move $cutSize, move $sourceWidth); switchInt(move $_a) -> [0: @stop, otherwise: "
            "@_next];")
    p.call("$_a = no_retag copy (*$sliceDst); $_b = copy (*$_a); $_c = no_retag copy (*$size); $_d = copy "
           "(*$_c); $sliceOk = identity_preserves_low_bits(copy _1, move $_b, move $_d)")
    p.block("switchInt(move $sliceOk) -> [0: @stop, otherwise: @_next];")
    p.block("$_a = copy (*$source); _3 = move $_a; goto -> @loop;")
    p.at("concat").call("$_a = no_retag copy (($item as Some).0: &Inst); $concatDst = &(((*$_a) as Concat).0: "
                        "Id); $_b = &$concatDst; $_c = no_retag copy (($item as Some).0: &Inst); $parts = "
                        "&(((*$_c) as Concat).1: Vec<Id>); $_d = &$parts; $_e = no_retag copy (*$_d); $empty = "
                        "Vec::<Id>::is_empty(copy $_e)")
    p.block("switchInt(move $empty) -> [0: @_next, otherwise: @stop];")
    p.call("$lastQ = <Vec<Id> as Deref>::deref(copy $parts)")
    p.call("$last = Ids::split_last(copy $lastQ)")
    p.block("$_a = discriminant($last); switchInt(move $_a) -> [1: @split, 0: @stop, otherwise: @invalid];")
    p.at("split").call("$_a = no_retag copy ((($last as Some).0: (&Id, &[Id])).0: &Id); $low = copy (*$_a); "
                       "$high = copy ((($last as Some).0: (&Id, &[Id])).1: &[Id]); $_b = &((*_1).2: Registers); "
                       "$_c = &$low; $lowTy = Registers::get::<Id>(move $_b, copy $_c)")
    p.call("$lowQ = Type::map::<usize, for<'a> fn(&'a Ty) -> usize {Ty::width}>(move $lowTy, Ty::width)")
    p.block("$_a = discriminant($lowQ); switchInt(move $_a) -> [1: @tail, 0: @stop, otherwise: @invalid];")
    p.at("tail").call("$lowWidth = copy (($lowQ as Some).0: usize); $allParts = Ids::iter(copy $high)")
    p.call("$_a = &mut $allParts; $_b = Closure { eu: copy _1 }; $totalQ = <Parts as "
           "Iterator>::try_fold::<usize, Closure, Option<usize>>(move $_a, copy $lowWidth, move $_b)")
    p.block("$_a = discriminant($totalQ); switchInt(move $_a) -> [1: @nonEmpty, 0: @stop, otherwise: @invalid];")
    p.at("nonEmpty").call("$total = copy (($totalQ as Some).0: usize); $_a = &((*_1).2: Registers); $dstType = "
                          "Registers::get::<Id>(move $_a, copy $concatDst)")
    p.call("$dstWidth = Type::map::<usize, for<'a> fn(&'a Ty) -> usize {Ty::width}>(move $dstType, Ty::width)")
    p.call("$_a = &$dstWidth; $_b = Opt::Some(copy $total); $_c = &$_b; $different = <Option<usize> as "
           "PartialEq>::%testWidth(move $_a, move $_c)")
    p.block("switchInt(move $different) -> [0: @_next, otherwise: @stop];")
    p.call("$highs = Ids::iter(copy $high)")
    p.call("$_a = &mut $highs; $_b = Closure { eu: copy _1, defs: copy _2 }; $nonzero = <Parts as "
           "Iterator>::%aggregate::<Closure>(move $_a, move $_b)")
    p.block("switchInt(move $nonzero) -> [0: @_next, otherwise: @stop];")
    p.block("_3 = copy $low; goto -> @loop;")
    p.at("stop").normal("_0 = copy _3; drop($seen)")
    p.block("return;")
    p.at("invalid").block("unreachable;")
    base = complete(p)

    p = normalized(text, SELECTOR + "::{closure#0}")
    p.normal("$_a = no_retag copy ((*_1).0: &EU); $_b = &((*$_a).2: Registers); $input = "
             "Registers::get::<Id>(move $_b, copy _3)")
    p.normal("$result = TypeOf::branch(move $input)")
    p.block("$_a = discriminant($result); switchInt(move $_a) -> [0: @add, 1: @overflow, otherwise: @invalid];")
    p.at("invalid").block("unreachable;")
    p.at("add").normal("$_a = copy (($result as Continue).0: &Ty); $width = Ty::width(copy $_a)")
    p.block("_0 = U::%sum(copy _2, move $width) -> [return: @done, unwind continue];")
    p.at("overflow").block("_0 = <Option<usize> as FromResidual<Option<!>>>::from_residual(const "
                           "Option::<!>::None) -> [return: @done, unwind continue];")
    p.at("done").block("return;")
    fold = complete(p)

    p = normalized(text, SELECTOR + "::{closure#1}")
    p.normal("$_a = no_retag copy ((*_1).0: &EU); $_b = no_retag copy ((*_1).1: &Defs); $_c = copy (*_2); $value "
             "= Scatter::exact_constant(copy $_a, copy $_b, move $_c)")
    p.normal("_0 = Const::%known::<Closure>(move $value, const ZeroSized: Closure)")
    p.block("return;")
    high = complete(p)

    p = normalized(text, SELECTOR + "::{closure#1}::{closure#0}")
    p.call("$_a = &_2; $zero = <BigUint as Zero>::is_zero(move $_a)")
    p.normal("_0 = Not(move $zero); drop(_2)")
    p.block("return;")
    complete(p)

    p = normalized(text, FITS)
    p.normal("$zero = <BigUint as Zero>::is_zero(copy _1)")
    p.block("switchInt(move $zero) -> [0: @limit, otherwise: @accept];")
    p.at("accept").block("_0 = const true; goto -> @done;")
    p.at("limit").normal("$bits = BigUint::bits(copy _1)")
    p.block("$_a = copy _2 as u64 (IntToInt); _0 = %cap(move $bits, move $_a); goto -> @done;")
    p.at("done").block("return;")
    fit = complete(p)

    p = normalized(text, EXACT)
    p.normal("$types = &((*_1).2: Registers); $cache = <HashMap<Id, Const, H> as Default>::default()")
    p.call("$_a = &mut $cache; $_b = Closure { eu: copy _1, defs: copy _2 }; _0 = exact_value::evaluate::<'_, "
           "Closure>(copy $types, copy _3, copy $_a, move $_b)")
    p.normal("drop($cache)")
    p.block("return;")
    complete(p)

    p = normalized(text, EXACT + "::{closure#0}")
    p.normal("$_a = no_retag copy ((*_1).0: &EU); $_b = no_retag copy ((*_1).1: &Defs); _0 = "
             "Scatter::defining_instruction(copy $_a, copy $_b, copy _2)")
    p.block("return;")
    complete(p)

    cmp = {"Eq": "==", "Ne": "!=", "eq": "==", "ne": "!=", "Ge": ">=", "Lt": "<", "Le": "<=", "Gt": ">"}
    return (
        nat(eq["aliasOut"]), nat(eq["srcBits"]), nat(eq["redDst"]), nat(eq["redIn"]),
        {"13": "Eq", "14": "Ne"}[eq["opcode"]], nat(eq["one"]), cmp[eq["zero"]], cmp[eq["matchWidth"]],
        cmp[eq["empty"]], fold["sum"], cmp[base["testWidth"]], base["aggregate"], high["known"],
        base["offset"], cmp[base["testSlice"]], cmp[ident["nonzero"]], cmp[ident["extent"]], cmp[fit["cap"]],
    )


def emit(rules):
    (dst, src, red, arg, op, result, empty, different, root, step, length, aggregate, unknown, offset,
     whole, nonzero, extent, fits) = rules
    return f"""
namespace Optimizer.Projected.Scatter.Selector

def aliasSize (d x : Nat) := d == {dst} && x == {src}
def reduceSize (d x : Nat) := d == {red} && x == {arg}
def eqTag := {"true" if op == "Eq" else "false"}
def resultSize (d : Nat) := d == {result}
def rejectWidth (n : Nat) := n {empty} 0
def rejectSize (key selector : Nat) := key {different} selector
def rejectRoot (n : Nat) := n {root} 0
def accumulate (n width : Nat) := n {"+" if step == "checked_add" else "*"} width
def rejectTotal (width total : Nat) := width {length} total
def rejectHigh (xs : List Bool) := xs.{aggregate} id
def highNonzero : Option Nat → Bool
  | none => {"true" if unknown == "is_none_or" else "false"}
  | some p => p != 0
def lowSlice (offset : Nat) := offset == {offset}
def whole (width bits : Nat) := width {whole} bits
def nonempty (n : Nat) := n {nonzero} 0
def preserves (d x : Nat) : Bool := d {extent} x
def enough (bits n : Nat) : Bool := bits {fits} n
def fitsWidth (value n : Nat) := value == 0 || enough (value.log2+1) n

theorem selector_op : eqTag = true := by decide
theorem selector_result : resultSize 1 = true := by decide
theorem selector_compare : rejectWidth 1 = false := by decide
theorem selector_same : rejectSize 2 3 = true := by decide
theorem selector_root : rejectRoot 0 = true := by decide
theorem selector_high : rejectHigh [true,false] = true := by decide
theorem selector_total : accumulate 3 2 = 5 := by decide
theorem selector_length : rejectTotal 1 1 = false := by decide
theorem selector_unknown : highNonzero none = true := by decide
theorem selector_slice : lowSlice 0 = true := by decide
theorem selector_source : whole 1 2 = false := by decide
theorem selector_nonzero : nonempty 0 = false := by decide
theorem selector_extent : preserves 4 8 = false := by decide
theorem selector_fit : enough 4 4 = true := by decide

#print axioms selector_op
#print axioms selector_result
#print axioms selector_compare
#print axioms selector_same
#print axioms selector_root
#print axioms selector_high
#print axioms selector_total
#print axioms selector_length
#print axioms selector_unknown
#print axioms selector_slice
#print axioms selector_source
#print axioms selector_nonzero
#print axioms selector_extent
#print axioms selector_fit
end Optimizer.Projected.Scatter.Selector
"""
