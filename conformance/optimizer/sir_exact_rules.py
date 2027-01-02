"""Exact constant evaluator shared by indexed stores and packed scatter."""

import re

from typed_rules import PathReader, blocks

TRUNCATE = "truncate"
EVALUATE = "exact_value::evaluate"
CHILD = EVALUATE + "::{closure#0}"
COMPUTE = "compute"
READ = COMPUTE + "::{closure#0}"


def from_source(function, one, path):
    text = path.read_text().split("#[cfg(test)]")[0]
    source = re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", text))
    expected = """
pub(in crate::optimizer::passes) fn truncate(value: BigUint, width: usize) -> BigUint {
    if value.bits() FIT width as u64 {
        value
    } else {
        value BITWISE ((BigUint::one() << width) - DECREASEu8)
    }
}
pub(in crate::optimizer::passes) fn evaluate<'a>(
    types: &HashMap<RegisterId, RegisterType>,
    root: RegisterId,
    cache: &mut HashMap<RegisterId, Option<BigUint>>,
    definition: impl Fn(RegisterId) -> Option<&'a SIRInstruction<RegionedAbsoluteAddr>>,
) -> Option<BigUint> {
    if let Some(value) = cache.get(&root) {
        return value.clone();
    }
    let mut pending = vec![(root, ROOT)];
    while let Some((reg, ready)) = pending.pop() {
        if ready {
            let value = compute(types, cache, reg, definition(reg)?);
            cache.insert(reg, value);
        } else {
            if cache.contains_key(&reg) {
                continue;
            }
            cache.insert(reg, None);
            if let Some(inst) = definition(reg) {
                pending.push((reg, PARENT));
                inst.for_each_use(|operand| pending.push((operand, CHILD)));
            }
        }
    }
    cache.get(&root)?.clone()
}
fn compute(
    types: &HashMap<RegisterId, RegisterType>,
    cache: &HashMap<RegisterId, Option<BigUint>>,
    reg: RegisterId,
    inst: &SIRInstruction<RegionedAbsoluteAddr>,
) -> Option<BigUint> {
    let width = types.get(&reg)?.width();
    if width EMPTY 0 {
        return None;
    }
    let get = |r| cache.get(r)?.as_ref();
    let value = match inst {
        SIRInstruction::Imm(_, value) if value.INPUT.is_zero() => {
            return Some(truncate(value.LITERAL.clone(), width));
        }
        SIRInstruction::Unary(_, op @ (UnaryOp::Ident | UnaryOp::ToTwoState), src) => {
            let ty = types.get(src)?;
            alu_unary(
                op,
                &SIRValue::new(get(src)?.clone()),
                ty.width(),
                ty.is_signed(),
                width,
            )
            .ok()?
        }
        SIRInstruction::Binary(
            _,
            lhs,
            op @ (ALLOWED_OPS),
            rhs,
        ) => {
            let ty = types.get(lhs)?;
            alu_binary(
                op,
                &SIRValue::new(get(lhs)?.clone()),
                &SIRValue::new(get(rhs)?.clone()),
                ty.width(),
                types.get(rhs)?.width(),
                width,
                ty.is_signed(),
                FOUR,
            )
            .ok()?
        }
        SIRInstruction::Slice(_, src, offset, _) => {
            return Some(truncate(get(src)? SLICE offset, width));
        }
        SIRInstruction::Concat(_, args) => {
            let mut result = BigUint::zero();
            for arg in args {
                result = (result CONCAT types.get(arg)?.width()) APPEND get(arg)?;
            }
            return Some(truncate(result, width));
        }
        _ => return None,
    };
    value.OUTMASK.is_zero().then_some(value.OUTPUT)
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    pattern = pattern.replace("FIT", r"(<=|>)")
    pattern = pattern.replace("BITWISE", r"(&|\|)")
    pattern = pattern.replace("DECREASE", r"(\d+)")
    pattern = pattern.replace("ROOT", r"(true|false)")
    pattern = pattern.replace("PARENT", r"(true|false)")
    pattern = pattern.replace("CHILD", r"(true|false)")
    pattern = pattern.replace("EMPTY", r"(==|!=)")
    pattern = pattern.replace("INPUT", r"(mask|payload)")
    pattern = pattern.replace("LITERAL", r"(payload|mask)")
    ops = r"BinaryOp::(\w+)" + r"\|BinaryOp::(\w+)" * 7
    pattern = pattern.replace("ALLOWED_OPS", ops)
    pattern = pattern.replace("FOUR", r"(true|false)")
    pattern = pattern.replace("SLICE", r"(>>|<<)")
    pattern = pattern.replace("CONCAT", r"(<<|>>)")
    pattern = pattern.replace("APPEND", r"(\||&)")
    pattern = pattern.replace("OUTMASK", r"(mask|payload)")
    pattern = pattern.replace("OUTPUT", "(payload|mask)")
    return one(pattern + "$", source)


def normalized(text, name):
    p = PathReader(blocks(text, name))
    loc = r"\{closure@crates/celox-sir-opt/src/optimizer/passes/analysis/exact_value\.rs:\d+:\d+: \d+:\d+\}"
    p.graph = {k: re.sub(loc, "Closure", v) for k, v in p.graph.items()}
    for old, new in (
        ("core::num::<impl usize>", "U"),
        ("Option::<usize>", "Opt"),
        ("SIRInstruction<RegionedAbsoluteAddr>", "Inst"),
        ("std::ops::", ""),
        ("std::mem::", ""),
        ("std::boxed::", ""),
        ("num_traits::Zero", "Zero"),
        ("celox_sir::", ""),
        ("celox_design::", ""),
        ("std::option::", ""),
        ("std::vec::", ""),
        ("std::collections::", ""),
        ("std::hash::", ""),
        ("std::slice::", ""),
        ("fxhash::", ""),
        ("num_bigint::", ""),
        ("num_traits::identities::", ""),
        ("RegionedAbsoluteAddrBase<StateObjectId>", "Addr"),
        ("BuildHasherDefault<FxHasher>", "H"),
        ("SIRInstruction<Addr>", "Inst"),
        ("SIRInstruction::<Addr>", "Inst"),
        ("RegisterType", "Ty"),
        ("RegisterId", "Id"),
        ("HashMap<Id, Ty, H>", "Types"),
        ("HashMap::<Id, Ty, H>", "Types"),
        ("Option::<BigUint>", "Value"),
        ("Option<BigUint>", "Value"),
        ("HashMap<Id, Value, H>", "Cache"),
        ("HashMap::<Id, Value, H>", "Cache"),
        ("<Option<&Ty> as Try>", "GetType"),
        ("<Option<&BigUint> as Try>", "Lookup"),
        ("<Value as FromResidual<Option<!>>>", "Fail"),
        ("Vec::<(Id, bool)>", "Stack"),
        ("Vec<(Id, bool)>", "Stack"),
        ("<Closure as Fn<(Id,)>>", "Read"),
        ("<Option<SIRValue> as Try>", "TryValue"),
        ("<impl Fn(Id) -> Option<&'a Inst> as Fn<(Id,)>>", "Definition"),
        ("<Option<&Inst> as Try>", "TryInst"),
        ("<Option<&Value> as Try>", "TryCached"),
    ):
        p.graph = {k: v.replace(old, new) for k, v in p.graph.items()}
    return p


def complete(p):
    if p.seen != p.graph.keys():
        raise ValueError("unaccounted exact evaluation blocks")
    return p.bound


def from_mir(text):
    p = normalized(text, TRUNCATE)
    p.call("$dropValue = const false; $dropMask = const false; $dropValue = const true; $_a = &_1; $bits = "
           "BigUint::bits(move $_a)")
    p.block("$_a = copy _2 as u64 (IntToInt); $_b = %fits(move $bits, move $_a); switchInt(move $_b) -> [0: "
            "@truncate, otherwise: @reuse];")
    p.at("reuse").block("$dropValue = const false; _0 = move _1; goto -> @done;")
    p.at("truncate").call("$dropValue = const false; $dropMask = const true; $value = move _1; $one = <BigUint "
                          "as One>::one()")
    p.call("$power = <BigUint as Shl<usize>>::shl(move $one, copy _2)")
    p.call("$mask = <BigUint as Sub<u8>>::sub(move $power, const %decrease)")
    p.call("$dropMask = const false; _0 = <BigUint as %maskOp>::%maskMethod(move $value, move $mask)")
    p.block("$dropMask = const false; goto -> @done;")
    p.at("done").block("return;")
    t = complete(p)

    p = normalized(text, EVALUATE)
    p.call("$_a = &(*_3); $_b = &_2; $cached = Cache::get::<Id>(move $_a, copy $_b)")
    p.block("$_a = discriminant($cached); switchInt(move $_a) -> [1: @hit, 0: @start, otherwise: @invalid];")
    p.at("hit").call("$_a = copy (($cached as Some).0: &Value); _0 = <Value as Clone>::clone(copy $_a)")
    p.block("goto -> @dropSource;")
    p.at("start").call("$owned = Box::<[(Id, bool); 1]>::new_uninit()")
    p.block("$initial = (copy _2, const %root); $data = copy ($owned.0: BoxRaw<MaybeUninit<[(Id, bool); 1]>>) as "
            "*const MaybeUninit<[(Id, bool); 1]> (BoxDerefTransmute); $_a = copy $data as *const () (PtrToPtr); "
            "$_b = copy $_a as usize (Transmute); $_c = Sub(const <MaybeUninit<[(Id, bool); 1]> as "
            "SizedTypeProperties>::ALIGN, const 1_usize); $_d = BitAnd(copy $_b, copy $_c); $_e = Eq(copy $_d, "
            "const 0_usize); assert(copy $_e, \"misaligned pointer dereference: address must be a multiple of {} "
            "but is {}\", const <MaybeUninit<[(Id, bool); 1]> as SizedTypeProperties>::ALIGN, copy $_b) -> "
            "[success: @_next, unwind unreachable];")
    p.block("$_a = copy $data as *const () (PtrToPtr); $_b = copy $_a as usize (Transmute); $_c = Ne(const "
            "<MaybeUninit<[(Id, bool); 1]> as SizedTypeProperties>::SIZE, const 0_usize); $_d = Eq(copy $_b, "
            "const 0_usize); $_e = BitAnd(copy $_d, copy $_c); $_f = Not(copy $_e); assert(copy $_f, \"null "
            "pointer dereference occurred\") -> [success: @_next, unwind unreachable];")
    p.call("(((*$data).1: ManuallyDrop<[(Id, bool); 1]>).0: [(Id, bool); 1]) = [move $initial]; $pending = "
           "box_assume_init_into_vec_unsafe::<(Id, bool), 1>(copy $owned)")
    p.block("goto -> @next;")
    p.at("next").call("$_a = &mut $pending; $entry = Stack::pop(move $_a)")
    p.block("$_a = discriminant($entry); switchInt(move $_a) -> [1: @pop, 0: @stop, otherwise: @invalid];")
    p.at("pop").block("$register = copy ((($entry as Some).0: (Id, bool)).0: Id); $_a = copy ((($entry as "
                      "Some).0: (Id, bool)).1: bool); switchInt(copy $_a) -> [0: @visit, otherwise: @ready];")
    p.at("ready").call("$cacheRef = &(*_3); $_a = &_4; $_b = (copy $register,); $definition = "
                       "Definition::call(move $_a, move $_b)")
    p.call("$result = TryInst::branch(move $definition)")
    p.block("$_a = discriminant($result); switchInt(move $_a) -> [0: @finish, 1: @missing, otherwise: @invalid];")
    p.at("invalid").block("unreachable;")
    p.at("finish").call("$_a = copy (($result as Continue).0: &Inst); $computed = compute(copy _1, move "
                        "$cacheRef, copy $register, copy $_a)")
    p.call("$old = Cache::insert(copy _3, copy $register, copy $computed)")
    p.block("drop($old) -> [return: @next, unwind: @_cleanup];")
    p.at("missing").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @release;")
    p.at("visit").call("$_a = &(*_3); $_b = &$register; $contains = Cache::contains_key::<Id>(move $_a, copy $_b)")
    p.block("switchInt(move $contains) -> [0: @_next, otherwise: @next];")
    p.call("$_a = Value::None; $prev = Cache::insert(copy _3, copy $register, move $_a)")
    p.call("drop($prev)")
    p.call("$_a = &_4; $_b = (copy $register,); $instOption = Definition::call(move $_a, move $_b)")
    p.block("$_a = discriminant($instOption); switchInt(move $_a) -> [1: @descend, 0: @next, otherwise: "
            "@invalid];")
    p.at("descend").call("$instruction = copy (($instOption as Some).0: &Inst); $_a = &mut $pending; $_b = (copy "
                         "$register, const %parent); $_c = Stack::push(move $_a, move $_b)")
    p.call("$_a = &mut $pending; $_b = Closure { pending: move $_a }; $_c = effects::<impl "
           "Inst>::for_each_use::<Closure>(copy $instruction, move $_b)")
    p.block("goto -> @next;")
    p.at("stop").call("$_a = &(*_3); $_b = &_2; $answer = Cache::get::<Id>(move $_a, copy $_b)")
    p.call("$finalResult = TryCached::branch(move $answer)")
    p.block("$_a = discriminant($finalResult); switchInt(move $_a) -> [0: @resultHit, 1: @resultMissing, "
            "otherwise: @invalid];")
    p.at("resultHit").call("$_a = copy (($finalResult as Continue).0: &Value); _0 = <Value as Clone>::clone(copy "
                           "$_a)")
    p.call("drop($pending)")
    p.block("drop(_4) -> [return: @done, unwind continue];")
    p.at("resultMissing").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @release;")
    p.at("release").block("drop($pending) -> [return: @dropSource, unwind: @_cleanup];")
    p.at("dropSource").block("drop(_4) -> [return: @done, unwind continue];")
    p.at("done").block("return;")
    stack = complete(p)

    p = normalized(text, CHILD)
    p.normal("$_a = no_retag copy ((*_1).0: &mut Stack); $_b = (copy _2, const %child); _0 = Stack::push(copy "
             "$_a, move $_b)")
    p.block("return;")
    child = complete(p)

    p = normalized(text, COMPUTE)
    p.normal("$dropConcat = const false; $dropOr = const false; $dropShift = const false; $dropValue = const "
             "false; $_a = &_3; $ty = Types::get::<Id>(copy _1, copy $_a)")
    p.normal("$tyResult = GetType::branch(move $ty)")
    p.block("$_a = discriminant($tyResult); switchInt(move $_a) -> [0: @getWidth, 1: @missing, otherwise: "
            "@invalid];")
    p.at("invalid").block("unreachable;")
    p.at("getWidth").normal("$_a = copy (($tyResult as Continue).0: &Ty); $width = Ty::width(copy $_a)")
    p.block("$_a = %empty(copy $width, const 0_usize); switchInt(move $_a) -> [0: @dispatch, otherwise: @zero];")
    p.at("missing").block("_0 = Fail::from_residual(const Option::<!>::None) -> [return: @done, unwind continue];")
    p.at("zero").block("_0 = Value::None; goto -> @done;")
    p.at("dispatch").block("$lookup = Closure { cache: copy _2 }; $_a = discriminant((*_4)); switchInt(move $_a) "
                           "-> [0: @immediateCase, 1: @binaryCase, 2: @unaryCase, 6: @joinCase, 7: @sliceCase, "
                           "otherwise: @unsupported];")
    p.at("unsupported").block("_0 = Value::None; goto -> @release;")
    p.at("unaryCase").block("$_a = discriminant((((*_4) as Unary).1: UnaryOp)); switchInt(move $_a) -> [0: "
                            "@unaryArgs, 1: @unaryArgs, otherwise: @unsupported];")
    p.at("binaryCase").block("$_a = discriminant((((*_4) as Binary).2: BinaryOp)); switchInt(move $_a) -> "
                             "[%binary0: @binaryArgs, %binary1: @binaryArgs, %binary2: @binaryArgs, %binary3: "
                             "@binaryArgs, %binary4: @binaryArgs, %binary5: @binaryArgs, %binary6: @binaryArgs, "
                             "%binary7: @binaryArgs, otherwise: @unsupported];")
    p.at("joinCase").normal("$args = &(((*_4) as Concat).1: Vec<Id>); $dropConcat = const true; $acc = <BigUint "
                            "as Zero>::zero()")
    p.call("$inputs = <&Vec<Id> as IntoIterator>::into_iter(copy $args)")
    p.block("$iter = move $inputs; goto -> @nextItem;")
    p.at("sliceCase").normal("$_a = &(((*_4) as Slice).1: Id); $offset = &(((*_4) as Slice).2: usize); $_b = "
                             "&$lookup; $_c = (copy $_a,); $sliceQ = <Closure as Fn<(&Id,)>>::call(move $_b, "
                             "move $_c)")
    p.normal("$sliceR = Lookup::branch(move $sliceQ)")
    p.block("$_a = discriminant($sliceR); switchInt(move $_a) -> [0: @rightShift, 1: @unknownSlice, otherwise: "
            "@invalid];")
    p.at("binaryArgs").normal("$lhs = &(((*_4) as Binary).1: Id); $bin = &(((*_4) as Binary).2: BinaryOp); $rhs "
                              "= &(((*_4) as Binary).3: Id); $leftQ = Types::get::<Id>(copy _1, copy $lhs)")
    p.normal("$leftR = GetType::branch(move $leftQ)")
    p.block("$_a = discriminant($leftR); switchInt(move $_a) -> [0: @getLeft, 1: @noLeft, otherwise: @invalid];")
    p.at("unaryArgs").normal("$unary = &(((*_4) as Unary).1: UnaryOp); $src = &(((*_4) as Unary).2: Id); $typeQ "
                             "= Types::get::<Id>(copy _1, copy $src)")
    p.normal("$typeR = GetType::branch(move $typeQ)")
    p.block("$_a = discriminant($typeR); switchInt(move $_a) -> [0: @getUnary, 1: @noUnary, otherwise: @invalid];")
    p.at("immediateCase").normal("$literal = &(((*_4) as Imm).1: SIRValue); $_a = &$literal; $_b = no_retag copy "
                                 "(*$_a); $_c = &((*$_b).%maskPlane: BigUint); $isClear = <BigUint as "
                                 "Zero>::is_zero(move $_c)")
    p.block("switchInt(move $isClear) -> [0: @unsupported, otherwise: @_next];")
    p.normal("$_a = &((*$literal).%literalPlane: BigUint); $cloned = <BigUint as Clone>::clone(move $_a)")
    p.normal("$immediate = truncate(move $cloned, copy $width)")
    p.block("_0 = Value::Some(move $immediate); goto -> @release;")
    p.at("getUnary").normal("$inputType = copy (($typeR as Continue).0: &Ty); $_a = &$lookup; $_b = (copy "
                            "$src,); $valueQ = <Closure as Fn<(&Id,)>>::call(move $_a, move $_b)")
    p.normal("$valueR = Lookup::branch(move $valueQ)")
    p.block("$_a = discriminant($valueR); switchInt(move $_a) -> [0: @copyUnary, 1: @unknownUnary, otherwise: "
            "@invalid];")
    p.at("noUnary").block("_0 = Fail::from_residual(const Option::<!>::None) -> [return: @release, unwind "
                          "continue];")
    p.at("copyUnary").normal("$_a = copy (($valueR as Continue).0: &BigUint); $payload = <BigUint as "
                             "Clone>::clone(copy $_a)")
    p.normal("$input = SIRValue::new::<BigUint>(move $payload)")
    p.call("$argument = &$input; $srcWidth = Ty::width(copy $inputType)")
    p.call("$srcSigned = Ty::is_signed(copy $inputType)")
    p.call("$outputU = interp::alu_unary(copy $unary, copy $argument, move $srcWidth, move $srcSigned, copy "
           "$width)")
    p.call("$optionU = Result::<SIRValue, InterpError>::ok(move $outputU)")
    p.call("$unaryResult = TryValue::branch(move $optionU)")
    p.block("$_a = discriminant($unaryResult); switchInt(move $_a) -> [0: @unaryDone, 1: @badUnary, otherwise: "
            "@invalid];")
    p.at("unknownUnary").block("_0 = Fail::from_residual(const Option::<!>::None) -> [return: @release, unwind "
                               "continue];")
    p.at("unaryDone").block("$_a = move (($unaryResult as Continue).0: SIRValue); $dropValue = const true; "
                            "$output = move $_a; drop($input) -> [return: @checkMask, unwind continue];")
    p.at("badUnary").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("drop($input) -> [return: @release, unwind continue];")
    p.at("getLeft").normal("$leftType = copy (($leftR as Continue).0: &Ty); $_a = &$lookup; $_b = (copy $lhs,); "
                           "$lhsQ = <Closure as Fn<(&Id,)>>::call(move $_a, move $_b)")
    p.normal("$lhsR = Lookup::branch(move $lhsQ)")
    p.block("$_a = discriminant($lhsR); switchInt(move $_a) -> [0: @copyLeft, 1: @unknownLeft, otherwise: "
            "@invalid];")
    p.at("noLeft").block("_0 = Fail::from_residual(const Option::<!>::None) -> [return: @release, unwind "
                         "continue];")
    p.at("copyLeft").normal("$_a = copy (($lhsR as Continue).0: &BigUint); $leftValue = <BigUint as "
                            "Clone>::clone(copy $_a)")
    p.normal("$leftInput = SIRValue::new::<BigUint>(move $leftValue)")
    p.call("$x = &$leftInput; $_a = &$lookup; $_b = (copy $rhs,); $rhsQ = <Closure as Fn<(&Id,)>>::call(move "
           "$_a, move $_b)")
    p.call("$rhsR = Lookup::branch(move $rhsQ)")
    p.block("$_a = discriminant($rhsR); switchInt(move $_a) -> [0: @copyRight, 1: @unknownRight, otherwise: "
            "@invalid];")
    p.at("unknownLeft").block("_0 = Fail::from_residual(const Option::<!>::None) -> [return: @release, unwind "
                              "continue];")
    p.at("copyRight").call("$_a = copy (($rhsR as Continue).0: &BigUint); $rightValue = <BigUint as "
                           "Clone>::clone(copy $_a)")
    p.call("$rightInput = SIRValue::new::<BigUint>(move $rightValue)")
    p.call("$y = &$rightInput; $leftWidth = Ty::width(copy $leftType)")
    p.call("$rightQ = Types::get::<Id>(copy _1, copy $rhs)")
    p.call("$rightR = GetType::branch(move $rightQ)")
    p.block("$_a = discriminant($rightR); switchInt(move $_a) -> [0: @getRight, 1: @noRight, otherwise: "
            "@invalid];")
    p.at("unknownRight").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @tidyLeft;")
    p.at("getRight").call("$_a = copy (($rightR as Continue).0: &Ty); $rightWidth = Ty::width(copy $_a)")
    p.call("$leftSigned = Ty::is_signed(copy $leftType)")
    p.call("$outputB = interp::alu_binary(copy $bin, copy $x, copy $y, move $leftWidth, move $rightWidth, copy "
           "$width, move $leftSigned, const %four)")
    p.call("$optionB = Result::<SIRValue, InterpError>::ok(move $outputB)")
    p.call("$binaryResult = TryValue::branch(move $optionB)")
    p.block("$_a = discriminant($binaryResult); switchInt(move $_a) -> [0: @binaryDone, 1: @badBinary, "
            "otherwise: @invalid];")
    p.at("noRight").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @tidyRight;")
    p.at("binaryDone").call("$_a = move (($binaryResult as Continue).0: SIRValue); $dropValue = const true; "
                            "$output = move $_a; drop($rightInput)")
    p.block("drop($leftInput) -> [return: @checkMask, unwind continue];")
    p.at("badBinary").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.block("goto -> @tidyRight;")
    p.at("rightShift").normal("$_a = copy (($sliceR as Continue).0: &BigUint); $shr = <&BigUint as "
                              "%sliceOp<&usize>>::%sliceMethod(copy $_a, copy $offset)")
    p.normal("$slice = truncate(move $shr, copy $width)")
    p.block("_0 = Value::Some(move $slice); goto -> @release;")
    p.at("unknownSlice").block("_0 = Fail::from_residual(const Option::<!>::None) -> [return: @release, unwind "
                               "continue];")
    p.at("nextItem").call("$_a = &mut $iter; $item = <Iter<'_, Id> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($item); switchInt(move $_a) -> [0: @finishConcat, 1: @takeItem, otherwise: "
            "@invalid];")
    p.at("takeItem").call("$arg = copy (($item as Some).0: &Id); $dropConcat = const false; $dropShift = const "
                          "true; $prior = move $acc; $elementQ = Types::get::<Id>(copy _1, copy $arg)")
    p.call("$elementR = GetType::branch(move $elementQ)")
    p.block("$_a = discriminant($elementR); switchInt(move $_a) -> [0: @shift, 1: @noElement, otherwise: "
            "@invalid];")
    p.at("finishConcat").call("$dropConcat = const false; $_a = move $acc; $concat = truncate(move $_a, copy "
                              "$width)")
    p.block("_0 = Value::Some(move $concat); goto -> @tidyConcat;")
    p.at("shift").call("$_a = copy (($elementR as Continue).0: &Ty); $elementWidth = Ty::width(copy $_a)")
    p.call("$dropShift = const false; $shifted = <BigUint as %concatOp<usize>>::%concatMethod(move $prior, move "
           "$elementWidth)")
    p.call("$dropOr = const true; $dropShift = const false; $_a = &$lookup; $_b = (copy $arg,); $itemQ = "
           "<Closure as Fn<(&Id,)>>::call(move $_a, move $_b)")
    p.call("$itemR = Lookup::branch(move $itemQ)")
    p.block("$_a = discriminant($itemR); switchInt(move $_a) -> [0: @append, 1: @unknownElement, otherwise: "
            "@invalid];")
    p.at("noElement").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.call("drop($prior)")
    p.block("$dropShift = const false; $dropOr = const false; goto -> @tidyConcat;")
    p.at("append").call("$_a = copy (($itemR as Continue).0: &BigUint); $dropOr = const false; $appended = "
                        "<BigUint as %appendOp<&BigUint>>::%appendMethod(move $shifted, copy $_a)")
    p.block("$dropOr = const false; $dropConcat = const true; $acc = move $appended; goto -> @nextItem;")
    p.at("unknownElement").call("_0 = Fail::from_residual(const Option::<!>::None)")
    p.call("drop($shifted)")
    p.block("$dropOr = const false; goto -> @tidyConcat;")
    p.at("checkMask").call("$_a = &($output.%resultMask: BigUint); $clearResult = <BigUint as "
                           "Zero>::is_zero(move $_a)")
    p.call("$dropValue = const false; $_a = move ($output.%resultData: BigUint); _0 = core::bool::<impl "
           "bool>::then_some::<BigUint>(move $clearResult, move $_a)")
    p.normal("drop(($output.1: BigUint))")
    p.block("$dropValue = const false; goto -> @done;")
    p.at("tidyConcat").block("$dropConcat = const false; goto -> @release;")
    p.at("tidyRight").block("drop($rightInput) -> [return: @tidyLeft, unwind: @_cleanup];")
    p.at("tidyLeft").block("drop($leftInput) -> [return: @release, unwind continue];")
    p.at("release").block("$dropValue = const false; goto -> @done;")
    p.at("done").block("return;")
    c = complete(p)

    p = normalized(text, READ)
    p.normal("$_a = no_retag copy ((*_1).0: &Cache); $value = Cache::get::<Id>(copy $_a, copy _2)")
    p.normal("$result = TryCached::branch(move $value)")
    p.block("$_a = discriminant($result); switchInt(move $_a) -> [0: @hit, 1: @miss, otherwise: @invalid];")
    p.at("invalid").block("unreachable;")
    p.at("hit").block("$_a = copy (($result as Continue).0: &Value); _0 = Value::as_ref(copy $_a) -> [return: "
                      "@done, unwind continue];")
    p.at("miss").block("_0 = <Option<&BigUint> as FromResidual<Option<!>>>::from_residual(const "
                       "Option::<!>::None) -> [return: @done, unwind continue];")
    p.at("done").block("return;")
    complete(p)
    cmp = {"Eq": "==", "Ne": "!=", "Le": "<=", "Gt": ">"}
    fields = {"0": "payload", "1": "mask"}

    def operator(m, name):
        options = {"BitAnd": "&", "BitOr": "|", "Shl": "<<", "Shr": ">>"}
        op = m[name + "Op"]
        if m[name + "Method"] != op.lower():
            raise ValueError(f"mismatched BigUint operator {op}")
        return options[op]

    if not re.fullmatch(r"\d+_u8", t["decrease"]):
        raise ValueError("expected an unsigned byte in the truncate mask")
    # Discriminants follow the unit variants in celox_design::BinaryOp.
    names = "Add Sub Mul DivU DivS RemU RemS And Or Xor Shl Shr Sar".split()
    ops = tuple(names[int(c[f"binary{i}"])] for i in range(8))
    return (cmp[t["fits"]], operator(t, "mask"), t["decrease"].removesuffix("_u8"),
            stack["root"], stack["parent"], child["child"], cmp[c["empty"]], fields[c["maskPlane"]],
            fields[c["literalPlane"]], *ops, c["four"], operator(c, "slice"), operator(c, "concat"),
            operator(c, "append"), fields[c["resultMask"]], fields[c["resultData"]])


def emit(rules):
    (fits, mask, decrease, root, parent, child, empty, source, literal, *ops, four, right, left, append,
     result, payload) = rules
    operator = {"&": "&&&", "|": "|||", "<<": "<<<", ">>": ">>>"}
    plane = {"mask": "fun _ k => k", "payload": "fun p _ => p"}
    return f"""
namespace Optimizer.Projected.Exact

def fits (bits width : Nat) : Bool := bits {fits} width
def trimBits (value mask : Nat) := value {operator[mask]} mask
def makeMask (n : Nat) := (1 <<< n) - {decrease}
def truncate (value width : Nat) :=
  let bits := if value == 0 then 0 else value.log2 + 1
  if fits bits width then value else trimBits value (makeMask width)

def readyRoot := {root}
def readyParent := {parent}
def readyChild := {child}
def empty (width : Nat) := width {empty} 0
def literalClear : Nat → Nat → Bool := {plane[source]} == 0
def literalValue : Nat → Nat → Nat := {plane[literal]}
def allows : Optimizer.Projected.Opcode → Bool
  | {" | ".join("." + op for op in ops)} => true
  | _ => false

def four := {four}
def slice (p k : Nat) := p {operator[right]} k
def raiseBits (p width : Nat) := p {operator[left]} width
def appendBits (p x : Nat) := p {operator[append]} x
def resultClear : Nat → Nat → Bool := {plane[result]} == 0
def outputValue : Nat → Nat → Nat := {plane[payload]}

theorem exactEval_shr : allows .Shr = true := by decide
theorem exactEval_fits : fits 4 4 = true := by decide
theorem exactEval_mask : trimBits 5 3 = 1 := by decide
theorem exactEval_minus : makeMask 3 = 7 := by decide
theorem exactEval_root : readyRoot = false := by decide
theorem exactEval_parent : readyParent = true := by decide
theorem exactEval_child : readyChild = false := by decide
theorem exactEval_width : empty 2 = false := by decide
theorem exactEval_clear : literalClear 1 0 = true := by decide
theorem exactEval_literal : literalValue 7 0 = 7 := by decide
theorem exactEval_mode : four = false := by decide
theorem exactEval_slice : slice 6 1 = 3 := by decide
theorem exactEval_shift : raiseBits 2 3 = 16 := by decide
theorem exactEval_join : appendBits 8 3 = 11 := by decide
theorem exactEval_output : resultClear 9 0 = true := by decide
theorem exactEval_payload : outputValue 9 0 = 9 := by decide

#print axioms exactEval_shr
#print axioms exactEval_fits
#print axioms exactEval_mask
#print axioms exactEval_minus
#print axioms exactEval_root
#print axioms exactEval_parent
#print axioms exactEval_child
#print axioms exactEval_width
#print axioms exactEval_clear
#print axioms exactEval_literal
#print axioms exactEval_mode
#print axioms exactEval_slice
#print axioms exactEval_shift
#print axioms exactEval_join
#print axioms exactEval_output
#print axioms exactEval_payload
end Optimizer.Projected.Exact
"""
