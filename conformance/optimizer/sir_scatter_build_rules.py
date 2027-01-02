"""Read the instruction and guard choices in packed scatter recovery."""

import re

from sir_scatter_rules import complete, nat, reader

BUILD = "build_rewrite"
ALLOCATE = BUILD + "::{closure#1}"
UPDATE = BUILD + "::{closure#6}"
COMBINE = "combine_condition"


def from_source(function, one, path):
    source = function(path, BUILD) + function(path, COMBINE)
    expected = """
fn build_rewrite(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    addresses: &[RegionedAbsoluteAddr],
    destination_start: usize,
    width: usize,
    lane_width: usize,
    base_root: RegisterId,
    base_start: usize,
    selector: RegisterId,
    first_key: u64,
    dynamic_last_key: u64,
    maximum_key: u64,
    value: RegisterId,
    gate: Option<RegisterId>,
    peeled_keys: &[u64],
    unpacked_element_widths: &HashMap<AbsoluteAddr, usize>,
) -> Option<Rewrite> {
    let mut next = eu
        .register_map
        .keys()
        .map(|register| register.0)
        .max()
        .unwrap_or(0);
    let mut registers = Vec::new();
    let mut head = Vec::new();
    let mut alloc = |ty: RegisterType| {
        next = next.checked_add(FRESH_STEP)?;
        let register = RegisterId(next);
        registers.push((register, ty));
        Some(register)
    };
    let base_root_width = eu.register_map.get(&base_root)?.width();
    let base = if base_start BASE_CMP 0 && width WIDTH_CMP base_root_width {
        base_root
    } else {
        let base_type = match eu.register_map.get(&base_root)? {
            RegisterType::Logic { .. } => RegisterType::Logic { width },
            RegisterType::Bit { .. } => RegisterType::Bit {
                width,
                signed: false,
            },
        };
        let base = alloc(base_type)?;
        head.push(SIRInstruction::Slice(base, base_root, base_start, width));
        base
    };
    let selector_width = eu.register_map.get(&selector)?.width();
    let selector64 = if selector_width == SELECTOR_BITS {
        selector
    } else {
        let widened = alloc(RegisterType::Bit {
            width: TEMP_BITS,
            signed: TEMP_SIGNED,
        })?;
        head.push(SIRInstruction::Unary(widened, UnaryOp::EXTENSION, selector));
        widened
    };
    let has_scalar_destination = addresses
        .iter()
        .HAS_SCALAR(|address| !unpacked_element_widths.contains_key(&address.absolute_addr()));
    let has_array_destination = addresses
        .iter()
        .HAS_ARRAY(|address| unpacked_element_widths.contains_key(&address.absolute_addr()));
    let scaled = if !has_scalar_destination {
        None
    } else if lane_width == UNIT_STRIDE {
        Some(selector64)
    } else {
        let scale = alloc(RegisterType::Bit {
            width: 64,
            signed: false,
        })?;
        head.push(SIRInstruction::Imm(
            scale,
            SIRValue::new(u64::try_from(lane_width).ok()?),
        ));
        let scaled = alloc(RegisterType::Bit {
            width: 64,
            signed: false,
        })?;
        head.push(SIRInstruction::Binary(
            scaled,
            selector64,
            BinaryOp::SCALE_OP,
            scale,
        ));
        Some(scaled)
    };
    let lane_width_u64 = u64::try_from(lane_width).ok()?;
    let key_origin = first_key.ORIGIN_OP(lane_width_u64)?;
    let destination_origin = u64::try_from(destination_start).ok()?;
    let (bias_op, bias) = if destination_origin SCALAR_ORDER key_origin {
        (BinaryOp::SCALAR_ADD, destination_origin - key_origin)
    } else {
        (BinaryOp::SCALAR_SUB, key_origin - destination_origin)
    };
    let offset = if !has_scalar_destination {
        None
    } else if bias == SCALAR_SKIP {
        scaled
    } else {
        let base_offset = alloc(RegisterType::Bit {
            width: 64,
            signed: false,
        })?;
        head.push(SIRInstruction::Imm(base_offset, SIRValue::new(bias)));
        let offset = alloc(RegisterType::Bit {
            width: 64,
            signed: false,
        })?;
        head.push(SIRInstruction::Binary(
            offset,
            scaled?,
            bias_op,
            base_offset,
        ));
        Some(offset)
    };
    let element_index = if !has_array_destination {
        None
    } else {
        let destination_element = destination_start.ELEMENT_OP(lane_width)?;
        let first_key = usize::try_from(first_key).ok()?;
        let (index_op, index_bias) = if destination_element INDEX_ORDER first_key {
            (BinaryOp::INDEX_ADD, destination_element - first_key)
        } else {
            (BinaryOp::INDEX_SUB, first_key - destination_element)
        };
        if index_bias == INDEX_SKIP {
            Some(selector64)
        } else {
            let bias = alloc(RegisterType::Bit {
                width: 64,
                signed: false,
            })?;
            head.push(SIRInstruction::Imm(
                bias,
                SIRValue::new(u64::try_from(index_bias).ok()?),
            ));
            let index = alloc(RegisterType::Bit {
                width: 64,
                signed: false,
            })?;
            head.push(SIRInstruction::Binary(index, selector64, index_op, bias));
            Some(index)
        }
    };
    let selector_constant_type = match eu.register_map.get(&selector)? {
        RegisterType::Logic { .. } => RegisterType::Logic {
            width: selector_width,
        },
        RegisterType::Bit { .. } => RegisterType::Bit {
            width: selector_width,
            signed: false,
        },
    };
    let mut condition = gate;
    if first_key LOWER_TEST 0 {
        let key = alloc(selector_constant_type.clone())?;
        head.push(SIRInstruction::Imm(key, SIRValue::new(first_key)));
        let lower = alloc(RegisterType::Bit {
            width: 1,
            signed: false,
        })?;
        head.push(SIRInstruction::Binary(lower, selector, BinaryOp::LOWER_OP, key));
        condition = combine_condition(&mut alloc, &mut head, condition, lower)?;
    }
    if dynamic_last_key UPPER_TEST maximum_key {
        let key = alloc(selector_constant_type.clone())?;
        head.push(SIRInstruction::Imm(key, SIRValue::new(dynamic_last_key)));
        let upper = alloc(RegisterType::Bit {
            width: 1,
            signed: false,
        })?;
        head.push(SIRInstruction::Binary(upper, selector, BinaryOp::UPPER_OP, key));
        condition = combine_condition(&mut alloc, &mut head, condition, upper)?;
    }
    let mut static_updates = Vec::with_capacity(peeled_keys.len());
    for &peeled_key in peeled_keys {
        let key = alloc(selector_constant_type.clone())?;
        head.push(SIRInstruction::Imm(key, SIRValue::new(peeled_key)));
        let equality = alloc(RegisterType::Bit {
            width: 1,
            signed: false,
        })?;
        head.push(SIRInstruction::Binary(
            equality,
            selector,
            BinaryOp::EQUALITY_OP,
            key,
        ));
        let peeled_condition = combine_condition(&mut alloc, &mut head, gate, equality)?;
        let peeled_condition = peeled_condition?;
        let lane = usize::try_from(peeled_key.LANE_OP(first_key)?).ok()?;
        let bit_offset = destination_start.BIAS_OP(lane_width.STRIDE_OP(lane)?)?;
        static_updates.push(StaticUpdate {
            condition: peeled_condition,
            stores: addresses
                .iter()
                .map(|address| {
                    SIRInstruction::Store(
                        *address,
                        SIROffset::Static(bit_offset),
                        lane_width,
                        value,
                        Vec::new(),
                        Vec::new(),
                    )
                })
                .collect(),
        });
    }
    head.extend(addresses.iter().map(|address| {
        SIRInstruction::Store(
            *address,
            SIROffset::Static(destination_start),
            width,
            base,
            Vec::new(),
            Vec::new(),
        )
    }));
    let dynamic = addresses
        .iter()
        .map(|address| {
            let offset = if let Some(&element_width) =
                unpacked_element_widths.get(&address.absolute_addr())
            {
                let index = element_index?;
                SIROffset::Element {
                    index,
                    element_width,
                    bit_offset: ELEMENT_BIT,
                    dynamic_bit_offset: None,
                }
            } else {
                SIROffset::Dynamic(offset?)
            };
            Some(SIRInstruction::Store(
                *address,
                offset,
                lane_width,
                value,
                Vec::new(),
                Vec::new(),
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    let update = if condition.BRANCH_TEST() {
        dynamic
    } else {
        head.extend(dynamic);
        Vec::new()
    };
    Some(Rewrite {
        registers,
        head,
        update,
        condition,
        static_updates,
    })
}
fn combine_condition(
    alloc: &mut impl FnMut(RegisterType) -> Option<RegisterId>,
    instructions: &mut Vec<SIRInstruction<RegionedAbsoluteAddr>>,
    lhs: Option<RegisterId>,
    rhs: RegisterId,
) -> Option<Option<RegisterId>> {
    let Some(lhs) = lhs else {
        return Some(Some(rhs));
    };
    let combined = alloc(RegisterType::Bit {
        width: 1,
        signed: false,
    })?;
    instructions.push(SIRInstruction::Binary(
        combined,
        lhs,
        BinaryOp::GATE_OP,
        rhs,
    ));
    Some(Some(combined))
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    pattern = pattern.replace("FRESH_STEP", r"(\d+)")
    pattern = pattern.replace("BASE_CMP", r"(==|!=)")
    pattern = pattern.replace("WIDTH_CMP", r"(==|!=)")
    pattern = pattern.replace("SELECTOR_BITS", r"(\d+)")
    pattern = pattern.replace("TEMP_BITS", r"(\d+)")
    pattern = pattern.replace("EXTENSION", r"(Ident|Minus)")
    pattern = pattern.replace("HAS_SCALAR", r"(any|all)")
    pattern = pattern.replace("HAS_ARRAY", r"(any|all)")
    pattern = pattern.replace("UNIT_STRIDE", r"(\d+)")
    pattern = pattern.replace("SCALE_OP", r"(Mul|Add)")
    pattern = pattern.replace("ORIGIN_OP", r"(checked_mul|checked_add)")
    pattern = pattern.replace("SCALAR_ORDER", r"(>=|<)")
    pattern = pattern.replace("SCALAR_ADD", r"(Add|Sub)")
    pattern = pattern.replace("SCALAR_SUB", r"(Add|Sub)")
    pattern = pattern.replace("SCALAR_SKIP", r"(\d+)")
    pattern = pattern.replace("ELEMENT_OP", r"(checked_div|checked_mul)")
    pattern = pattern.replace("INDEX_ORDER", r"(>=|<)")
    pattern = pattern.replace("INDEX_ADD", r"(Add|Sub)")
    pattern = pattern.replace("INDEX_SUB", r"(Add|Sub)")
    pattern = pattern.replace("INDEX_SKIP", r"(\d+)")
    pattern = pattern.replace("LOWER_TEST", r"(==|!=)")
    pattern = pattern.replace("LOWER_OP", r"(GeU|GtU)")
    pattern = pattern.replace("UPPER_TEST", r"(==|!=)")
    pattern = pattern.replace("UPPER_OP", r"(LeU|LtU)")
    pattern = pattern.replace("EQUALITY_OP", r"(Eq|Ne)")
    pattern = pattern.replace("LANE_OP", r"(checked_sub|checked_add)")
    pattern = pattern.replace("STRIDE_OP", r"(checked_mul|checked_add)")
    pattern = pattern.replace("BIAS_OP", r"(checked_add|checked_mul)")
    pattern = pattern.replace("ELEMENT_BIT", r"(\d+)")
    pattern = pattern.replace("BRANCH_TEST", r"(is_some|is_none)")
    pattern = pattern.replace("GATE_OP", r"(LogicAnd|LogicOr)")
    pattern = pattern.replace("TEMP_SIGNED", "(false|true)")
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
        ("fxhash::", ""),
        ("celox_sir::", ""),
        ("celox_design::", ""),
        ("optimizer::passes::dataflow::pass_packed_scatter_store::", ""),
        ("core::num::<impl u64>", "Key"),
        ("RegionedAbsoluteAddrBase::<StateObjectId>", "Addr"),
        ("RegionedAbsoluteAddrBase<StateObjectId>", "Addr"),
        ("AbsoluteAddrBase<StateObjectId>", "Abs"),
        ("BuildHasherDefault<FxHasher>", "H"),
        ("HashMap<RegisterId, RegisterType, H>", "Registers"),
        ("HashMap::<RegisterId, RegisterType, H>", "Registers"),
        ("HashMap<Abs, usize, H>", "Arrays"),
        ("HashMap::<Abs, usize, H>", "Arrays"),
        ("SIRInstruction::<Addr>", "Inst"),
        ("SIRInstruction<Addr>", "Inst"),
        ("Iter<'_, Addr>", "Addresses"),
        ("RegisterId", "Id"),
        ("RegisterType", "Ty"),
        ("BinaryOp", "Op"),
        ("Iter<'_, u64>", "Keys"),
        ("<Closure as FnMut<(Ty,)>>", "Alloc"),
        ("<Option<Rewrite> as FromResidual<Option<!>>>", "Fail"),
        ("<Option<Id> as Try>", "Fresh"),
        ("<Option<u64> as Try>", "MaybeKey"),
        ("<Option<usize> as Try>", "MaybeSize"),
        ("Option::<Id>", "Reg"),
        ("Option<Id>", "Reg"),
        ("Vec::<Inst>", "Insts"),
        ("Vec<Inst>", "Insts"),
        ("Vec::<StaticUpdate>", "StaticUpdates"),
        ("Vec<StaticUpdate>", "StaticUpdates"),
        ("core::slice::<impl [Addr]>", "Dests"),
    ):
        p.graph = {k: v.replace(old, new) for k, v in p.graph.items()}
    return p


def from_mir(text):
    p = normalized(text, BUILD)
    p.normal("$dropDynamic = const false; $_a = &((*_1).2: Registers); $keys = Registers::keys(move $_a)")
    p.normal("$keyMap = <hash_map::Keys<'_, Id, Ty> as Iterator>::map::<usize, Closure>(move $keys, const "
             "ZeroSized: Closure)")
    p.normal("$highest = <Map<hash_map::Keys<'_, Id, Ty>, Closure> as Iterator>::max(move $keyMap)")
    p.normal("$next = Opt::unwrap_or(move $highest, const 0_usize)")
    p.normal("$registers = Vec::<(Id, Ty)>::new()")
    p.call("$head = Insts::new()")

    # Compute the base slice and the unsigned selector.
    p.call("$_a = &mut $next; $_b = &mut $registers; $alloc = Closure { next: move $_a, registers: move $_b }; "
           "$_c = &((*_1).2: Registers); $_d = &_6; $baseTyQ = Registers::get::<Id>(move $_c, copy $_d)")
    p.call("$baseTyR = <Option<&Ty> as Try>::branch(move $baseTyQ)")
    p.block("$_a = discriminant($baseTyR); switchInt(move $_a) -> [0: @baseWidth, 1: @missingBase, otherwise: "
            "@impossible];")
    p.at("impossible").block("unreachable;")
    p.at("baseWidth").call("$_a = copy (($baseTyR as Continue).0: &Ty); $rootWidth = Ty::width(copy $_a)")
    p.block("$_a = %zero(copy _7, const 0_usize); switchInt(move $_a) -> [0: @cut, otherwise: @_next];")
    p.block("$_a = %full(copy _4, copy $rootWidth); switchInt(move $_a) -> [0: @cut, otherwise: @_next];")
    p.block("$base = copy _6; goto -> @getSelector;")
    p.at("missingBase").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("cut").call("$_a = &((*_1).2: Registers); $_b = &_6; $baseTypeQ = Registers::get::<Id>(move $_a, copy "
                     "$_b)")
    p.call("$baseTypeR = <Option<&Ty> as Try>::branch(move $baseTypeQ)")
    p.block("$_a = discriminant($baseTypeR); switchInt(move $_a) -> [0: @getSliceType, 1: @noSliceType, "
            "otherwise: @impossible];")
    p.at("getSliceType").block("$_a = copy (($baseTypeR as Continue).0: &Ty); $_b = discriminant((*$_a)); "
                               "switchInt(move $_b) -> [0: @sliceLogic, 1: @sliceBit, otherwise: @impossible];")
    p.at("noSliceType").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("sliceBit").block("$slicedType = Ty::Bit { width: copy _4, signed: const false }; goto -> @allocateBase;")
    p.at("sliceLogic").block("$slicedType = Ty::Logic { width: copy _4 }; goto -> @allocateBase;")
    p.at("allocateBase").call("$_a = &mut $alloc; $_b = move $slicedType; $_c = (move $_b,); $freshBase = "
                              "Alloc::call_mut(move $_a, move $_c)")
    p.call("$baseR = Fresh::branch(move $freshBase)")
    p.block("$_a = discriminant($baseR); switchInt(move $_a) -> [0: @putBase, 1: @noBase, otherwise: "
            "@impossible];")
    p.at("putBase").call("$slice = copy (($baseR as Continue).0: Id); $_a = &mut $head; $_b = Inst::Slice(copy "
                         "$slice, copy _6, copy _7, copy _4); $_c = Insts::push(move $_a, move $_b)")
    p.block("$base = copy $slice; goto -> @getSelector;")
    p.at("noBase").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("getSelector").call("$_a = &((*_1).2: Registers); $_b = &_8; $selectorTyQ = Registers::get::<Id>(move "
                             "$_a, copy $_b)")
    p.call("$selectorTyR = <Option<&Ty> as Try>::branch(move $selectorTyQ)")
    p.block("$_a = discriminant($selectorTyR); switchInt(move $_a) -> [0: @selWidth, 1: @missingSelector, "
            "otherwise: @impossible];")
    p.at("selWidth").call("$_a = copy (($selectorTyR as Continue).0: &Ty); $selectorWidth = Ty::width(copy $_a)")
    p.block("$_a = Eq(copy $selectorWidth, const %native); switchInt(move $_a) -> [0: @extendSelector, "
            "otherwise: @reuseSelector];")
    p.at("missingSelector").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("reuseSelector").block("$selector64 = copy _8; goto -> @classify;")
    p.at("extendSelector").call("$_a = &mut $alloc; $_b = Ty::Bit { width: const %wide, signed: const %signed }; "
                                "$_c = (move $_b,); $freshWide = Alloc::call_mut(move $_a, move $_c)")
    p.call("$wideResult = Fresh::branch(move $freshWide)")
    p.block("$_a = discriminant($wideResult); switchInt(move $_a) -> [0: @putSelector, 1: @noExtension, "
            "otherwise: @impossible];")
    p.at("putSelector").call("$widened = copy (($wideResult as Continue).0: Id); $_a = &mut $head; $_b = %unary; "
                             "$_c = Inst::Unary(copy $widened, move $_b, copy _8); $_d = Insts::push(move $_a, "
                             "move $_c)")
    p.block("$selector64 = copy $widened; goto -> @classify;")
    p.at("noExtension").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")

    # Compute the scalar bit offset from the scaled selector.
    p.at("classify").call("$scalarIt = Dests::iter(copy _2)")
    p.call("$_a = &mut $scalarIt; $_b = Closure { unpacked_element_widths: copy _15 }; $scalar = <Addresses as "
           "Iterator>::%scalarTest::<Closure>(move $_a, move $_b)")
    p.call("$arrayIt = Dests::iter(copy _2)")
    p.call("$_a = &mut $arrayIt; $_b = Closure { unpacked_element_widths: copy _15 }; $array = <Addresses as "
           "Iterator>::%arrayTest::<Closure>(move $_a, move $_b)")
    p.block("switchInt(copy $scalar) -> [0: @noScalar, otherwise: @scaleTest];")
    p.at("noScalar").block("$scaled = Reg::None; goto -> @stride;")
    p.at("scaleTest").block("$_a = Eq(copy _5, const %one); switchInt(move $_a) -> [0: @makeScale, otherwise: "
                            "@unitScale];")
    p.at("unitScale").block("$_a = copy $selector64; $scaled = Reg::Some(move $_a); goto -> @stride;")
    p.at("makeScale").call("$_a = &mut $alloc; $_b = Ty::Bit { width: const 64_usize, signed: const false }; $_c "
                           "= (move $_b,); $freshScale = Alloc::call_mut(move $_a, move $_c)")
    p.call("$scaleR = Fresh::branch(move $freshScale)")
    p.block("$_a = discriminant($scaleR); switchInt(move $_a) -> [0: @materialize, 1: @noScale, otherwise: "
            "@impossible];")
    p.at("materialize").call("$scale = copy (($scaleR as Continue).0: Id); $loadScale = &mut $head; "
                             "$convertScale = <u64 as TryFrom<usize>>::try_from(copy _5)")
    p.call("$scaleOpt = Result::<u64, TryFromIntError>::ok(move $convertScale)")
    p.call("$scaleKey = MaybeKey::branch(move $scaleOpt)")
    p.block("$_a = discriminant($scaleKey); switchInt(move $_a) -> [0: @putScale, 1: @badScale, otherwise: "
            "@impossible];")
    p.at("noScale").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("putScale").call("$_a = copy (($scaleKey as Continue).0: u64); $scaleVal = SIRValue::new::<u64>(copy "
                          "$_a)")
    p.call("$_a = Inst::Imm(copy $scale, move $scaleVal); $_b = Insts::push(move $loadScale, move $_a)")
    p.call("$_a = &mut $alloc; $_b = Ty::Bit { width: const 64_usize, signed: const false }; $_c = (move $_b,); "
           "$freshProduct = Alloc::call_mut(move $_a, move $_c)")
    p.call("$productR = Fresh::branch(move $freshProduct)")
    p.block("$_a = discriminant($productR); switchInt(move $_a) -> [0: @multiply, 1: @noProduct, otherwise: "
            "@impossible];")
    p.at("badScale").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("multiply").call("$product = copy (($productR as Continue).0: Id); $_a = &mut $head; $_b = copy "
                          "$selector64; $_c = Op::%scaleOp; $_d = Inst::Binary(copy $product, move $_b, move "
                          "$_c, copy $scale); $_e = Insts::push(move $_a, move $_d)")
    p.block("$scaled = Reg::Some(copy $product); goto -> @stride;")
    p.at("noProduct").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("stride").call("$convertStride = <u64 as TryFrom<usize>>::try_from(copy _5)")
    p.call("$strideOpt = Result::<u64, TryFromIntError>::ok(move $convertStride)")
    p.call("$strideR = MaybeKey::branch(move $strideOpt)")
    p.block("$_a = discriminant($strideR); switchInt(move $_a) -> [0: @computeOrigin, 1: @invalidWidth, "
            "otherwise: @impossible];")
    p.at("computeOrigin").call("$_a = copy (($strideR as Continue).0: u64); $keyQ = Key::%firstOp(copy _9, copy "
                               "$_a)")
    p.call("$keyR = MaybeKey::branch(move $keyQ)")
    p.block("$_a = discriminant($keyR); switchInt(move $_a) -> [0: @convertDestination, 1: @overflow, otherwise: "
            "@impossible];")
    p.at("invalidWidth").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("convertDestination").call("$origin = copy (($keyR as Continue).0: u64); $convertDest = <u64 as "
                                    "TryFrom<usize>>::try_from(copy _3)")
    p.call("$destOpt = Result::<u64, TryFromIntError>::ok(move $convertDest)")
    p.call("$destR = MaybeKey::branch(move $destOpt)")
    p.block("$_a = discriminant($destR); switchInt(move $_a) -> [0: @compareBias, 1: @invalidDestination, "
            "otherwise: @impossible];")
    p.at("overflow").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("compareBias").block("$dest = copy (($destR as Continue).0: u64); $_a = %order(copy $dest, copy "
                              "$origin); switchInt(move $_a) -> [0: @negBias, otherwise: @posBias];")
    p.at("invalidDestination").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("posBias").block("$addOp = Op::%positive; $addBias = SubWithOverflow(copy $dest, copy $origin); "
                          "assert(!move ($addBias.1: bool), \"attempt to compute `{} - {}`, which would "
                          "overflow\", copy $dest, copy $origin) -> [success: @_next, unwind: @_cleanup];")
    p.block("$_a = move ($addBias.0: u64); $offsetPair = (move $addOp, move $_a); goto -> @chooseOffset;")
    p.at("negBias").block("$subOp = Op::%negative; $subBias = SubWithOverflow(copy $origin, copy $dest); "
                          "assert(!move ($subBias.1: bool), \"attempt to compute `{} - {}`, which would "
                          "overflow\", copy $origin, copy $dest) -> [success: @_next, unwind: @_cleanup];")
    p.block("$_a = move ($subBias.0: u64); $offsetPair = (move $subOp, move $_a); goto -> @chooseOffset;")
    p.at("chooseOffset").block("$biasOp = copy ($offsetPair.0: Op); $bias = copy ($offsetPair.1: u64); "
                               "switchInt(copy $scalar) -> [0: @noOffset, otherwise: @offsetTest];")
    p.at("noOffset").block("$offset = Reg::None; goto -> @chooseIndex;")
    p.at("offsetTest").block("$_a = Eq(copy $bias, const %skipBias); switchInt(move $_a) -> [0: @allocateBias, "
                             "otherwise: @reuseScale];")
    p.at("reuseScale").block("$offset = copy $scaled; goto -> @chooseIndex;")
    p.at("allocateBias").call("$_a = &mut $alloc; $_b = Ty::Bit { width: const 64_usize, signed: const false }; "
                              "$_c = (move $_b,); $freshBias = Alloc::call_mut(move $_a, move $_c)")
    p.call("$biasR = Fresh::branch(move $freshBias)")
    p.block("$_a = discriminant($biasR); switchInt(move $_a) -> [0: @biasReady, 1: @biasFailed, otherwise: "
            "@impossible];")
    p.at("biasReady").call("$immBias = copy (($biasR as Continue).0: Id); $loadBias = &mut $head; $constBias = "
                           "SIRValue::new::<u64>(copy $bias)")
    p.call("$_a = Inst::Imm(copy $immBias, move $constBias); $_b = Insts::push(move $loadBias, move $_a)")
    p.call("$_a = &mut $alloc; $_b = Ty::Bit { width: const 64_usize, signed: const false }; $_c = (move $_b,); "
           "$freshOffset = Alloc::call_mut(move $_a, move $_c)")
    p.call("$offsetR = Fresh::branch(move $freshOffset)")
    p.block("$_a = discriminant($offsetR); switchInt(move $_a) -> [0: @allocateOffset, 1: @offsetFailed, "
            "otherwise: @impossible];")
    p.at("biasFailed").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("allocateOffset").call("$offsetReg = copy (($offsetR as Continue).0: Id); $binBias = &mut $head; $_a = "
                                "copy $scaled; $scaledR = Fresh::branch(move $_a)")
    p.block("$_a = discriminant($scaledR); switchInt(move $_a) -> [0: @applyBias, 1: @missingScale, otherwise: "
            "@impossible];")
    p.at("offsetFailed").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("applyBias").call("$_a = copy (($scaledR as Continue).0: Id); $_b = Inst::Binary(copy $offsetReg, copy "
                           "$_a, copy $biasOp, copy $immBias); $_c = Insts::push(move $binBias, move $_b)")
    p.block("$offset = Reg::Some(copy $offsetReg); goto -> @chooseIndex;")
    p.at("missingScale").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")

    # Unpacked destinations use an element index.
    p.at("chooseIndex").block("switchInt(copy $array) -> [0: @noArray, otherwise: @divide];")
    p.at("noArray").block("$elementIndex = Reg::None; goto -> @keyType;")
    p.at("divide").call("$quotient = U::%divisor(copy _3, copy _5)")
    p.call("$divR = MaybeSize::branch(move $quotient)")
    p.block("$_a = discriminant($divR); switchInt(move $_a) -> [0: @convertOrigin, 1: @zeroWidth, otherwise: "
            "@impossible];")
    p.at("convertOrigin").call("$element = copy (($divR as Continue).0: usize); $convertFirst = <usize as "
                               "TryFrom<u64>>::try_from(copy _9)")
    p.call("$firstOpt = Result::<usize, TryFromIntError>::ok(move $convertFirst)")
    p.call("$firstR = MaybeSize::branch(move $firstOpt)")
    p.block("$_a = discriminant($firstR); switchInt(move $_a) -> [0: @compareIndex, 1: @invalidFirst, otherwise: "
            "@impossible];")
    p.at("zeroWidth").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("compareIndex").block("$first = copy (($firstR as Continue).0: usize); $_a = %indexCmp(copy $element, "
                               "copy $first); switchInt(move $_a) -> [0: @negativeIndex, otherwise: "
                               "@positiveIndex];")
    p.at("invalidFirst").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("positiveIndex").block("$addIdxOp = Op::%positiveIndexOp; $plusIdx = SubWithOverflow(copy $element, "
                                "copy $first); assert(!move ($plusIdx.1: bool), \"attempt to compute `{} - {}`, "
                                "which would overflow\", copy $element, copy $first) -> [success: @_next, unwind: "
                                "@_cleanup];")
    p.block("$_a = move ($plusIdx.0: usize); $indexPair = (move $addIdxOp, move $_a); goto -> @indexTest;")
    p.at("negativeIndex").block("$subIdxOp = Op::%negativeIndexOp; $minusIdx = SubWithOverflow(copy $first, copy "
                                "$element); assert(!move ($minusIdx.1: bool), \"attempt to compute `{} - {}`, "
                                "which would overflow\", copy $first, copy $element) -> [success: @_next, unwind: "
                                "@_cleanup];")
    p.block("$_a = move ($minusIdx.0: usize); $indexPair = (move $subIdxOp, move $_a); goto -> @indexTest;")
    p.at("indexTest").block("$indexOp = copy ($indexPair.0: Op); $indexBias = copy ($indexPair.1: usize); $_a = "
                            "Eq(copy $indexBias, const %skipIndex); switchInt(move $_a) -> [0: "
                            "@allocateIndexBias, otherwise: @reuseIndex];")
    p.at("reuseIndex").block("$_a = copy $selector64; $elementIndex = Reg::Some(move $_a); goto -> @keyType;")
    p.at("allocateIndexBias").call("$_a = &mut $alloc; $_b = Ty::Bit { width: const 64_usize, signed: const "
                                   "false }; $_c = (move $_b,); $freshIdxBias = Alloc::call_mut(move $_a, move "
                                   "$_c)")
    p.call("$idxBiasR = Fresh::branch(move $freshIdxBias)")
    p.block("$_a = discriminant($idxBiasR); switchInt(move $_a) -> [0: @convertDelta, 1: @noIndexBias, "
            "otherwise: @impossible];")
    p.at("convertDelta").call("$idxImm = copy (($idxBiasR as Continue).0: Id); $loadIdx = &mut $head; "
                              "$convertIdx = <u64 as TryFrom<usize>>::try_from(copy $indexBias)")
    p.call("$idxOpt = Result::<u64, TryFromIntError>::ok(move $convertIdx)")
    p.call("$idxR = MaybeKey::branch(move $idxOpt)")
    p.block("$_a = discriminant($idxR); switchInt(move $_a) -> [0: @putDelta, 1: @badIndexBias, otherwise: "
            "@impossible];")
    p.at("noIndexBias").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("putDelta").call("$_a = copy (($idxR as Continue).0: u64); $idxValue = SIRValue::new::<u64>(copy $_a)")
    p.call("$_a = Inst::Imm(copy $idxImm, move $idxValue); $_b = Insts::push(move $loadIdx, move $_a)")
    p.call("$_a = &mut $alloc; $_b = Ty::Bit { width: const 64_usize, signed: const false }; $_c = (move $_b,); "
           "$freshIndex = Alloc::call_mut(move $_a, move $_c)")
    p.call("$indexR = Fresh::branch(move $freshIndex)")
    p.block("$_a = discriminant($indexR); switchInt(move $_a) -> [0: @applyDelta, 1: @noIndex, otherwise: "
            "@impossible];")
    p.at("badIndexBias").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("applyDelta").call("$indexReg = copy (($indexR as Continue).0: Id); $_a = &mut $head; $_b = copy "
                            "$selector64; $_c = Inst::Binary(copy $indexReg, move $_b, copy $indexOp, copy "
                            "$idxImm); $_d = Insts::push(move $_a, move $_c)")
    p.block("$elementIndex = Reg::Some(copy $indexReg); goto -> @keyType;")
    p.at("noIndex").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")

    # Apply the gate and the nontrivial bounds.
    p.at("keyType").call("$_a = &((*_1).2: Registers); $_b = &_8; $constType = Registers::get::<Id>(move $_a, "
                         "copy $_b)")
    p.call("$inputTyQ = <Option<&Ty> as Try>::branch(move $constType)")
    p.block("$_a = discriminant($inputTyQ); switchInt(move $_a) -> [0: @chooseType, 1: @noKeyType, otherwise: "
            "@impossible];")
    p.at("chooseType").block("$_a = copy (($inputTyQ as Continue).0: &Ty); $_b = discriminant((*$_a)); "
                             "switchInt(move $_b) -> [0: @keyLogic, 1: @keyBit, otherwise: @impossible];")
    p.at("noKeyType").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("keyBit").block("$inputTyR = Ty::Bit { width: copy $selectorWidth, signed: const false }; goto -> @seed;")
    p.at("keyLogic").block("$inputTyR = Ty::Logic { width: copy $selectorWidth }; goto -> @seed;")
    p.at("seed").block("$condition = copy _13; $_a = %minGuard(copy _9, const 0_u64); switchInt(move $_a) -> [0: "
                       "@testUpper, otherwise: @_next];")
    p.call("$lowAlloc = &mut $alloc; $_a = &$inputTyR; $lowClone = <Ty as Clone>::clone(move $_a)")
    p.call("$_a = (move $lowClone,); $freshLow = Alloc::call_mut(move $lowAlloc, move $_a)")
    p.call("$lowR = Fresh::branch(move $freshLow)")
    p.block("$_a = discriminant($lowR); switchInt(move $_a) -> [0: @loadLower, 1: @noLower, otherwise: "
            "@impossible];")
    p.at("loadLower").call("$lowImm = copy (($lowR as Continue).0: Id); $putLow = &mut $head; $lowValue = "
                           "SIRValue::new::<u64>(copy _9)")
    p.call("$_a = Inst::Imm(copy $lowImm, move $lowValue); $_b = Insts::push(move $putLow, move $_a)")
    p.call("$_a = &mut $alloc; $_b = Ty::Bit { width: const 1_usize, signed: const false }; $_c = (move $_b,); "
           "$freshGe = Alloc::call_mut(move $_a, move $_c)")
    p.call("$geR = Fresh::branch(move $freshGe)")
    p.block("$_a = discriminant($geR); switchInt(move $_a) -> [0: @makeGe, 1: @noGe, otherwise: @impossible];")
    p.at("noLower").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("makeGe").call("$lower = copy (($geR as Continue).0: Id); $_a = &mut $head; $_b = %lowerCmp; $_c = "
                        "Inst::Binary(copy $lower, copy _8, move $_b, copy $lowImm); $_d = Insts::push(move $_a, "
                        "move $_c)")
    p.call("$_a = &mut $alloc; $_b = &mut $head; $_c = copy $condition; $lowQ = "
           "combine_condition::<Closure>(copy $_a, copy $_b, move $_c, copy $lower)")
    p.call("$gateLow = <Option<Reg> as Try>::branch(move $lowQ)")
    p.block("$_a = discriminant($gateLow); switchInt(move $_a) -> [0: @setLower, 1: @missingLower, otherwise: "
            "@impossible];")
    p.at("noGe").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("setLower").block("$_a = copy (($gateLow as Continue).0: Reg); $condition = copy $_a; goto -> "
                           "@testUpper;")
    p.at("missingLower").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("testUpper").block("$_a = %maxGuard(copy _10, copy _11); switchInt(move $_a) -> [0: @peel, otherwise: "
                            "@_next];")
    p.call("$upAlloc = &mut $alloc; $_a = &$inputTyR; $upClone = <Ty as Clone>::clone(move $_a)")
    p.call("$_a = (move $upClone,); $freshUp = Alloc::call_mut(move $upAlloc, move $_a)")
    p.call("$upR = Fresh::branch(move $freshUp)")
    p.block("$_a = discriminant($upR); switchInt(move $_a) -> [0: @loadUpper, 1: @noUpper, otherwise: "
            "@impossible];")
    p.at("loadUpper").call("$upImm = copy (($upR as Continue).0: Id); $putUp = &mut $head; $upValue = "
                           "SIRValue::new::<u64>(copy _10)")
    p.call("$_a = Inst::Imm(copy $upImm, move $upValue); $_b = Insts::push(move $putUp, move $_a)")
    p.call("$_a = &mut $alloc; $_b = Ty::Bit { width: const 1_usize, signed: const false }; $_c = (move $_b,); "
           "$freshLe = Alloc::call_mut(move $_a, move $_c)")
    p.call("$leR = Fresh::branch(move $freshLe)")
    p.block("$_a = discriminant($leR); switchInt(move $_a) -> [0: @makeLe, 1: @noLe, otherwise: @impossible];")
    p.at("noUpper").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("makeLe").call("$upper = copy (($leR as Continue).0: Id); $_a = &mut $head; $_b = %upperCmp; $_c = "
                        "Inst::Binary(copy $upper, copy _8, move $_b, copy $upImm); $_d = Insts::push(move $_a, "
                        "move $_c)")
    p.call("$_a = &mut $alloc; $_b = &mut $head; $_c = copy $condition; $upQ = combine_condition::<Closure>(copy "
           "$_a, copy $_b, move $_c, copy $upper)")
    p.call("$gateUp = <Option<Reg> as Try>::branch(move $upQ)")
    p.block("$_a = discriminant($gateUp); switchInt(move $_a) -> [0: @setUpper, 1: @missingUpper, otherwise: "
            "@impossible];")
    p.at("noLe").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")
    p.at("setUpper").block("$_a = copy (($gateUp as Continue).0: Reg); $condition = copy $_a; goto -> @peel;")
    p.at("missingUpper").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardHead;")

    # Build one guarded decision for each peeled key.
    p.at("peel").call("$_a = PtrMetadata(copy _14); $updates = StaticUpdates::with_capacity(move $_a)")
    p.call("$peeledIter = <&[u64] as IntoIterator>::into_iter(copy _14)")
    p.block("$iter = move $peeledIter; goto -> @nextKey;")
    p.at("nextKey").call("$_a = &mut $iter; $loopIter = <Keys as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($loopIter); switchInt(move $_a) -> [0: @baseStores, 1: @processKey, otherwise: "
            "@impossible];")
    p.at("processKey").call("$_a = no_retag copy (($loopIter as Some).0: &u64); $key = copy (*$_a); $freshIt = "
                            "&mut $alloc; $_b = &$inputTyR; $copyIt = <Ty as Clone>::clone(move $_b)")
    p.call("$_a = (move $copyIt,); $freshKey = Alloc::call_mut(move $freshIt, move $_a)")
    p.call("$peelR = Fresh::branch(move $freshKey)")
    p.block("$_a = discriminant($peelR); switchInt(move $_a) -> [0: @exactKey, 1: @noKey, otherwise: "
            "@impossible];")

    # Append the base stores, then choose where to emit the dynamic update.
    p.at("baseStores").call("$destHead = &mut $head; $allDests = Dests::iter(copy _2)")
    p.call("$_a = &_3; $_b = &_4; $_c = &$base; $_d = Closure { destination_start: move $_a, width: move $_b, "
           "base: move $_c }; $headMap = <Addresses as Iterator>::map::<Inst, Closure>(move $allDests, move $_d)")
    p.call("$_a = <Insts as Extend<Inst>>::extend::<Map<Addresses, Closure>>(move $destHead, move $headMap)")
    p.call("$updateIter = Dests::iter(copy _2)")
    p.call("$_a = &$elementIndex; $_b = &$offset; $_c = &_5; $_d = &_12; $_e = Closure { "
           "unpacked_element_widths: copy _15, element_index: move $_a, offset: move $_b, lane_width: move $_c, "
           "value: move $_d }; $updateMap = <Addresses as Iterator>::map::<Option<Inst>, Closure>(move "
           "$updateIter, move $_e)")
    p.call("$collected = <Map<Addresses, Closure> as Iterator>::collect::<Option<Insts>>(move $updateMap)")
    p.call("$dynR = <Option<Insts> as Try>::branch(move $collected)")
    p.block("$_a = discriminant($dynR); switchInt(move $_a) -> [0: @finish, 1: @notFound, otherwise: "
            "@impossible];")
    p.at("exactKey").call("$peeledImm = copy (($peelR as Continue).0: Id); $emitKey = &mut $head; $keyValue = "
                          "SIRValue::new::<u64>(copy $key)")
    p.call("$_a = Inst::Imm(copy $peeledImm, move $keyValue); $_b = Insts::push(move $emitKey, move $_a)")
    p.call("$_a = &mut $alloc; $_b = Ty::Bit { width: const 1_usize, signed: const false }; $_c = (move $_b,); "
           "$freshEq = Alloc::call_mut(move $_a, move $_c)")
    p.call("$eqR = Fresh::branch(move $freshEq)")
    p.block("$_a = discriminant($eqR); switchInt(move $_a) -> [0: @compareKey, 1: @noEquality, otherwise: "
            "@impossible];")
    p.at("noKey").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardStatic;")
    p.at("compareKey").call("$equality = copy (($eqR as Continue).0: Id); $_a = &mut $head; $_b = Op::%exactCmp; "
                            "$_c = Inst::Binary(copy $equality, copy _8, move $_b, copy $peeledImm); $_d = "
                            "Insts::push(move $_a, move $_c)")
    p.call("$_a = &mut $alloc; $_b = &mut $head; $combinedQ = combine_condition::<Closure>(copy $_a, copy $_b, "
           "copy _13, copy $equality)")
    p.call("$combinedR = <Option<Reg> as Try>::branch(move $combinedQ)")
    p.block("$_a = discriminant($combinedR); switchInt(move $_a) -> [0: @getCondition, 1: @combineFailed, "
            "otherwise: @impossible];")
    p.at("noEquality").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardStatic;")
    p.at("getCondition").call("$_a = copy (($combinedR as Continue).0: Reg); $peeledOpt = Fresh::branch(copy $_a)")
    p.block("$_a = discriminant($peeledOpt); switchInt(move $_a) -> [0: @staticLane, 1: @absentGate, otherwise: "
            "@impossible];")
    p.at("combineFailed").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardStatic;")
    p.at("staticLane").call("$exact = copy (($peeledOpt as Continue).0: Id); $laneQ = Key::%laneOp(copy $key, "
                            "copy _9)")
    p.call("$laneR = MaybeKey::branch(move $laneQ)")
    p.block("$_a = discriminant($laneR); switchInt(move $_a) -> [0: @convertLane, 1: @negativeLane, otherwise: "
            "@impossible];")
    p.at("absentGate").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardStatic;")
    p.at("convertLane").call("$_a = copy (($laneR as Continue).0: u64); $asIndex = <usize as "
                             "TryFrom<u64>>::try_from(copy $_a)")
    p.call("$laneOptional = Result::<usize, TryFromIntError>::ok(move $asIndex)")
    p.call("$laneResult = MaybeSize::branch(move $laneOptional)")
    p.block("$_a = discriminant($laneResult); switchInt(move $_a) -> [0: @scaleLane, 1: @badLane, otherwise: "
            "@impossible];")
    p.at("negativeLane").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardStatic;")
    p.at("scaleLane").call("$_a = copy (($laneResult as Continue).0: usize); $distanceQ = U::%strideOp(copy _5, "
                           "copy $_a)")
    p.call("$distanceR = MaybeSize::branch(move $distanceQ)")
    p.block("$_a = discriminant($distanceR); switchInt(move $_a) -> [0: @addBase, 1: @laneOverflow, otherwise: "
            "@impossible];")
    p.at("badLane").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardStatic;")
    p.at("addBase").call("$_a = copy (($distanceR as Continue).0: usize); $bitQ = U::%bitOp(copy _3, copy $_a)")
    p.call("$bitR = MaybeSize::branch(move $bitQ)")
    p.block("$_a = discriminant($bitR); switchInt(move $_a) -> [0: @staticStores, 1: @bitOverflow, otherwise: "
            "@impossible];")
    p.at("laneOverflow").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardStatic;")
    p.at("staticStores").call("$_a = copy (($bitR as Continue).0: usize); $bit = copy $_a; $tailList = &mut "
                              "$updates; $staticDests = Dests::iter(copy _2)")
    p.call("$_a = &$bit; $_b = &_5; $_c = &_12; $_d = Closure { bit_offset: move $_a, lane_width: move $_b, "
           "value: move $_c }; $tailIt = <Addresses as Iterator>::map::<Inst, Closure>(move $staticDests, move "
           "$_d)")
    p.call("$tailMap = <Map<Addresses, Closure> as Iterator>::collect::<Insts>(move $tailIt)")
    p.call("$_a = StaticUpdate { condition: copy $exact, stores: move $tailMap }; $_b = StaticUpdates::push(move "
           "$tailList, move $_a)")
    p.block("goto -> @nextKey;")
    p.at("bitOverflow").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @discardStatic;")
    p.at("finish").call("$_a = move (($dynR as Continue).0: Insts); $dropDynamic = const true; $dynamic = move "
                        "$_a; $_b = &$condition; $hasGuard = Reg::%conditional(move $_b)")
    p.block("switchInt(move $hasGuard) -> [0: @placeInHead, otherwise: @placeInUpdate];")
    p.at("notFound").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("$dropDynamic = const false; goto -> @discardStatic;")
    p.at("placeInUpdate").block("$dropDynamic = const false; $update = move $dynamic; goto -> @success;")
    p.at("placeInHead").call("$_a = &mut $head; $dropDynamic = const false; $_b = move $dynamic; $_c = <Insts as "
                             "Extend<Inst>>::extend::<Insts>(move $_a, move $_b)")
    p.call("$update = Insts::new()")
    p.block("goto -> @success;")
    p.at("success").block("$_a = move $registers; $_b = move $head; $_c = move $update; $_d = copy $condition; "
                          "$_e = move $updates; $_f = Rewrite { registers: move $_a, head: move $_b, update: "
                          "move $_c, condition: move $_d, static_updates: move $_e }; _0 = "
                          "Option::<Rewrite>::Some(move $_f); $dropDynamic = const false; goto -> @done;")
    p.at("discardStatic").block("drop($updates) -> [return: @discardHead, unwind: @_cleanup];")
    p.at("discardHead").call("drop($head)")
    p.block("drop($registers) -> [return: @done, unwind continue];")
    p.at("done").block("return;")
    m = complete(p)

    p = normalized(text, COMBINE)
    p.block("$_a = discriminant(_3); switchInt(move $_a) -> [1: @pair, 0: @single, otherwise: @impossible];")
    p.at("single").block("$_a = Reg::Some(copy _4); _0 = Option::<Reg>::Some(move $_a); goto -> @done;")
    p.at("pair").normal("$lhs = copy ((_3 as Some).0: Id); $_a = Ty::Bit { width: const 1_usize, signed: const "
                        "false }; $_b = (move $_a,); $allocated = <impl FnMut(Ty) -> Reg as "
                        "FnMut<(Ty,)>>::call_mut(copy _1, move $_b)")
    p.normal("$result = Fresh::branch(move $allocated)")
    p.block("$_a = discriminant($result); switchInt(move $_a) -> [0: @emit, 1: @failed, otherwise: @impossible];")
    p.at("impossible").block("unreachable;")
    p.at("emit").normal("$dst = copy (($result as Continue).0: Id); $_a = Op::%combine; $_b = Inst::Binary(copy "
                        "$dst, copy $lhs, move $_a, copy _4); $_c = Insts::push(copy _2, move $_b)")
    p.block("$_a = Reg::Some(copy $dst); _0 = Option::<Reg>::Some(move $_a); goto -> @done;")
    p.at("failed").block("_0 = <Option<Reg> as FromResidual<Option<!>>>::from_residual(const Option::<!>::None) "
                         "-> [return: @done, unwind continue];")
    p.at("done").block("return;")
    combine = complete(p)

    p = normalized(text, BUILD + "::{closure#0}")
    p.block("_0 = copy ((*_2).0: usize); return;")
    complete(p)

    p = normalized(text, ALLOCATE)
    p.normal("$_a = no_retag copy ((*_1).0: &mut usize); $_b = copy (*$_a); $next = U::checked_add(move $_b, "
             "const %step)")
    p.normal("$result = MaybeSize::branch(move $next)")
    p.block("$_a = discriminant($result); switchInt(move $_a) -> [0: @push, 1: @overflow, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("push").normal("$_a = copy (($result as Continue).0: usize); $_b = no_retag copy ((*_1).0: &mut usize); "
                        "(*$_b) = copy $_a; $_c = no_retag copy ((*_1).0: &mut usize); $_d = copy (*$_c); $reg = "
                        "Id(move $_d); $_e = no_retag copy ((*_1).1: &mut Vec<(Id, Ty)>); $_f = (copy $reg, copy "
                        "_2); $_g = Vec::<(Id, Ty)>::push(copy $_e, move $_f)")
    p.block("_0 = Reg::Some(copy $reg); goto -> @done;")
    p.at("overflow").block("_0 = <Reg as FromResidual<Option<!>>>::from_residual(const Option::<!>::None) -> "
                           "[return: @done, unwind continue];")
    p.at("done").block("return;")
    allocate = complete(p)

    p = normalized(text, BUILD + "::{closure#2}")
    p.normal("$array = no_retag copy ((*_1).0: &Arrays); $abs = Addr::absolute_addr(copy _2)")
    p.normal("$_a = &$abs; $known = Arrays::contains_key::<Abs>(copy $array, copy $_a)")
    p.block("_0 = Not(move $known); return;")
    complete(p)

    p = normalized(text, BUILD + "::{closure#3}")
    p.normal("$array = no_retag copy ((*_1).0: &Arrays); $abs = Addr::absolute_addr(copy _2)")
    p.normal("$_a = &$abs; _0 = Arrays::contains_key::<Abs>(copy $array, copy $_a)")
    p.block("return;")
    complete(p)

    p = normalized(text, BUILD + "::{closure#4}")
    p.normal("$address = copy (*_2); $_a = no_retag copy ((*_1).0: &usize); $_b = copy (*$_a); $offset = "
             "SIROffset::Static(move $_b); $_c = no_retag copy ((*_1).1: &usize); $width = copy (*$_c); $_d = "
             "no_retag copy ((*_1).2: &Id); $reg = copy (*$_d); $triggers = Vec::<TriggerIdWithKind>::new()")
    p.call("$captures = Vec::<u32>::new()")
    p.block("_0 = Inst::Store(move $address, move $offset, move $width, move $reg, move $triggers, move "
            "$captures); return;")
    complete(p)

    p = normalized(text, BUILD + "::{closure#5}")
    p.normal("$address = copy (*_2); $_a = no_retag copy ((*_1).0: &usize); $_b = copy (*$_a); $offset = "
             "SIROffset::Static(move $_b); $_c = no_retag copy ((*_1).1: &usize); $width = copy (*$_c); $_d = "
             "no_retag copy ((*_1).2: &Id); $reg = copy (*$_d); $triggers = Vec::<TriggerIdWithKind>::new()")
    p.call("$captures = Vec::<u32>::new()")
    p.block("_0 = Inst::Store(move $address, move $offset, move $width, move $reg, move $triggers, move "
            "$captures); return;")
    complete(p)

    p = normalized(text, UPDATE)
    p.normal("$arrays = no_retag copy ((*_1).0: &Arrays); $abs = Addr::absolute_addr(copy _2)")
    p.normal("$_a = &$abs; $element = Arrays::get::<Abs>(copy $arrays, copy $_a)")
    p.block("$_a = discriminant($element); switchInt(move $_a) -> [1: @array, 0: @scalar, otherwise: "
            "@impossible];")
    p.at("array").normal("$_a = no_retag copy (($element as Some).0: &usize); $width = copy (*$_a); $_b = "
                         "no_retag copy ((*_1).1: &Reg); $_c = copy (*$_b); $indexResult = Fresh::branch(move "
                         "$_c)")
    p.block("$_a = discriminant($indexResult); switchInt(move $_a) -> [0: @index, 1: @noIndex, otherwise: "
            "@impossible];")
    p.at("impossible").block("unreachable;")
    p.at("index").block("$_a = copy (($indexResult as Continue).0: Id); $_b = Reg::None; $off = "
                        "SIROffset::Element { index: copy $_a, element_width: copy $width, bit_offset: const "
                        "%intra, dynamic_bit_offset: move $_b }; goto -> @emit;")
    p.at("noIndex").block("_0 = <Option<Inst> as FromResidual<Option<!>>>::from_residual(const "
                          "Option::<!>::None) -> [return: @done, unwind continue];")
    p.at("scalar").normal("$_a = no_retag copy ((*_1).2: &Reg); $_b = copy (*$_a); $offsetResult = "
                          "Fresh::branch(move $_b)")
    p.block("$_a = discriminant($offsetResult); switchInt(move $_a) -> [0: @unwrap, 1: @noOffset, otherwise: "
            "@impossible];")
    p.at("unwrap").block("$_a = copy (($offsetResult as Continue).0: Id); $off = Dynamic(copy $_a); goto -> "
                         "@emit;")
    p.at("noOffset").block("_0 = <Option<Inst> as FromResidual<Option<!>>>::from_residual(const "
                           "Option::<!>::None) -> [return: @done, unwind continue];")
    p.at("emit").normal("$address = copy (*_2); $update = move $off; $_a = no_retag copy ((*_1).3: &usize); "
                        "$lane = copy (*$_a); $_b = no_retag copy ((*_1).4: &Id); $value = copy (*$_b); "
                        "$triggers = Vec::<TriggerIdWithKind>::new()")
    p.call("$captures = Vec::<u32>::new()")
    p.block("$_a = Inst::Store(move $address, move $update, move $lane, move $value, move $triggers, move "
            "$captures); _0 = Option::<Inst>::Some(move $_a); goto -> @done;")
    p.at("done").block("return;")
    update = complete(p)
    cmp = {"Eq": "==", "Ne": "!=", "Ge": ">=", "Lt": "<"}
    if not re.fullmatch(r"\d+_u64", m["skipBias"]):
        raise ValueError("expected a u64 bias")
    return (
        nat(allocate["step"]), cmp[m["zero"]], cmp[m["full"]], nat(m["native"]), nat(m["wide"]), m["signed"],
        m["unary"], m["scalarTest"], m["arrayTest"], nat(m["one"]), m["scaleOp"], m["firstOp"], cmp[m["order"]],
        m["positive"], m["negative"], m["skipBias"].removesuffix("_u64"), m["divisor"], cmp[m["indexCmp"]],
        m["positiveIndexOp"], m["negativeIndexOp"], nat(m["skipIndex"]), cmp[m["minGuard"]], m["lowerCmp"],
        cmp[m["maxGuard"]], m["upperCmp"], m["exactCmp"], m["laneOp"], m["bitOp"], m["strideOp"],
        nat(update["intra"]), m["conditional"], combine["combine"],
    )


def emit(rules):
    (step, base, full, direct, bits, signed, unary, scalar, array, unit, mul, origin, order, plus, minus, skip,
     units, cmp_index, increase, decrease, skip_index, low, lower, high, upper, exact, delta, bias, stride, bit,
     branch, combine) = rules
    cmp = {"GeU": "≥", "GtU": ">", "LeU": "≤", "LtU": "<", "Eq": "==", "Ne": "!="}
    arithmetic = {"checked_mul": "*", "checked_add": "+", "checked_div": "/", "checked_sub": "-"}
    operation = {"Mul": ".mul", "Add": ".add", "Sub": ".sub"}
    return f"""
namespace Optimizer.Projected.Scatter.Build

def fresh (next : Nat) := next + {step}
def fromRoot (start : Nat) : Bool := start {base} 0
def entire (width root : Nat) : Bool := width {full} root
def direct (width : Nat) : Bool := width == {direct}
def tempBits : Nat := {bits}
def tempSigned : Bool := {signed}
def extendValue (x : BitVec tempBits) := {"x" if unary == "Ident" else "-x"}

def needsScalar (arrays : List Bool) := arrays.{scalar} (!·)
def needsArray (arrays : List Bool) := arrays.{array} id

inductive Op where
  | add | sub | mul
  deriving DecidableEq, Repr

def unitWidth (w : Nat) := w == {unit}
def scaleOp : Op := {operation[mul]}
def origin (first w : Nat) := first {arithmetic[origin]} w
def up (start initial : Nat) : Bool := start {order} initial
def positive : Op := {operation[plus]}
def negative : Op := {operation[minus]}
def skipBias (n : Nat) := n == {skip}

def units (start w : Nat) := start {arithmetic[units]} w
def indexUp (start initial : Nat) : Bool := start {cmp_index} initial
def indexPositive : Op := {operation[increase]}
def indexNegative : Op := {operation[decrease]}
def skipIndex (n : Nat) := n == {skip_index}

def testLower (first : Nat) : Bool := first {low} 0
def lower (selector first : Nat) : Bool := selector {cmp[lower]} first
def testUpper (last maximum : Nat) : Bool := last {high} maximum
def upper (selector last : Nat) : Bool := selector {cmp[upper]} last
def exactKey (selector key : Nat) : Bool := selector {cmp[exact]} key
def laneIndex (first key : Nat) := key {arithmetic[delta]} first
def relative (w lane : Nat) := w {arithmetic[stride]} lane
def staticOffset (start distance : Nat) := start {arithmetic[bias]} distance
def elementBit : Nat := {bit}
def branch (test : Option Bool) := test.{"isSome" if branch == "is_some" else "isNone"}
def andGate (a b : Bool) := a {"&&" if combine == "LogicAnd" else "||"} b

theorem build_fresh : fresh 9 = 10 := by decide
theorem build_base : fromRoot 0 = true := by decide
theorem build_width : entire 3 3 = true := by decide
theorem build_direct : direct 64 = true := by decide
theorem build_size : tempBits = 64 := by decide
theorem build_sign : tempSigned = false := by decide
theorem build_extend : extendValue 3 = 3 := by decide
theorem build_scalar : needsScalar [true,false] = true := by decide
theorem build_array : needsArray [true,false] = true := by decide
theorem build_unit : unitWidth 1 = true := by decide
theorem build_multiply : scaleOp = .mul := by decide
theorem build_origin : origin 4 5 = 20 := by decide
theorem build_direction : up 5 3 = true := by decide
theorem build_plus : positive = .add := by decide
theorem build_minus : negative = .sub := by decide
theorem build_skip : skipBias 0 = true := by decide
theorem build_units : units 16 4 = 4 := by decide
theorem build_order : indexUp 1 5 = false := by decide
theorem build_increase : indexPositive = .add := by decide
theorem build_decrease : indexNegative = .sub := by decide
theorem build_zero : skipIndex 0 = true := by decide
theorem build_low : testLower 0 = false := by decide
theorem build_lower : lower 4 4 = true := by decide
theorem build_high : testUpper 1 2 = true := by decide
theorem build_upper : upper 4 4 = true := by decide
theorem build_exact : exactKey 1 0 = false := by decide
theorem build_lane : laneIndex 3 7 = 4 := by decide
theorem build_bias : staticOffset 2 4 = 6 := by decide
theorem build_stride : relative 2 4 = 8 := by decide
theorem build_intra : elementBit = 0 := by decide
theorem build_conditional : branch (some true) = true := by decide
theorem build_gate : andGate true false = false := by decide

#print axioms build_fresh
#print axioms build_base
#print axioms build_width
#print axioms build_direct
#print axioms build_size
#print axioms build_sign
#print axioms build_extend
#print axioms build_scalar
#print axioms build_array
#print axioms build_unit
#print axioms build_multiply
#print axioms build_origin
#print axioms build_direction
#print axioms build_plus
#print axioms build_minus
#print axioms build_skip
#print axioms build_units
#print axioms build_order
#print axioms build_increase
#print axioms build_decrease
#print axioms build_zero
#print axioms build_low
#print axioms build_lower
#print axioms build_high
#print axioms build_upper
#print axioms build_exact
#print axioms build_lane
#print axioms build_bias
#print axioms build_stride
#print axioms build_intra
#print axioms build_conditional
#print axioms build_gate
end Optimizer.Projected.Scatter.Build
"""
