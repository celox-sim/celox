"""Read the access checks and prefix/tail partition in plan_store."""

import re

from sir_scatter_rules import complete, nat, reader
from typed_rules import body, check_inputs, unique

PLAN = "plan_store"
PREDICATE = PLAN + "::{closure#4}"
TAKE = PLAN + "::{closure#5}"
KEY = PLAN + "::{closure#6}"
END = PLAN + "::{closure#7}"


def source_partition():
    expected = """
    if lane_width CMP LIMIT {
        return None;
    }
    let destination_end = destination_start.checked_add(*width)?.div_ceil(ROUND);
    let dynamic_bytes = native_access_bytes(lane_width.checked_add(SHIFT)?)?;
    let dynamic_lane_is_contained = |lane: usize| {
        dynamic_lane_access_is_contained(
            *destination_start,
            lane_width,
            lane,
            dynamic_bytes,
            destination_end,
        )
    };
    let dynamic_lanes = (FROM..matches.len())
        .PREFIX(|&lane| dynamic_lane_is_contained(lane))
        .count();
    if dynamic_lanes ZERO 0 || (dynamic_lanes..matches.len()).REMAINS(dynamic_lane_is_contained) {
        return None;
    }
    let dynamic_last_key = first
        .key
        .checked_add(u64::try_from(dynamic_lanes.checked_sub(INCL)?).ok()?)?;
    let peeled_keys = matches[dynamic_lanes..]
        .iter()
        .map(|lane| lane.key)
        .collect::<Vec<_>>();
    for &key in &peeled_keys {
        let lane = usize::try_from(key.REMOVE(first.key)?).ok()?;
        let bit_offset = destination_start.BIAS(lane_width.SCALE(lane)?)?;
        let intra = bit_offset % BITS;
        let bytes = native_access_bytes(lane_width.checked_add(intra)?)?;
        if bit_offset
            .div_euclid(BYTE)
            .STEP(bytes)
            .REJECT(|end| end END destination_end)
        {
            return None;
        }
    }
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    pattern = pattern.replace("CMP", r"(>|>=)")
    pattern = pattern.replace("ROUND", r"(\d+)")
    pattern = pattern.replace("SHIFT", r"(\d+)")
    pattern = pattern.replace("FROM", r"(\d+)")
    pattern = pattern.replace("PREFIX", r"(take_while|skip_while)")
    pattern = pattern.replace("ZERO", r"(==|!=)")
    pattern = pattern.replace("REMAINS", r"(any|all)")
    pattern = pattern.replace("INCL", r"(\d+)")
    pattern = pattern.replace("REMOVE", r"(checked_sub|checked_add)")
    pattern = pattern.replace("SCALE", r"(checked_mul|checked_add)")
    pattern = pattern.replace("BIAS", r"(checked_add|checked_mul)")
    pattern = pattern.replace("BITS", r"(\d+)")
    pattern = pattern.replace("BYTE", r"(\d+)")
    pattern = pattern.replace("STEP", r"(checked_add|checked_mul)")
    pattern = pattern.replace("REJECT", r"(is_none_or|is_some_and)")
    pattern = pattern.replace("END", r"(>|>=)")
    pattern = pattern.replace("LIMIT", r"(\d+)")
    return pattern


def from_source(function, one, path):
    return one(source_partition(), function(path, PLAN))


def normalized(text, name):
    p = reader(text, name)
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
    ):
        p.graph = {k: v.replace(old, new) for k, v in p.graph.items()}
    return p


def partition(text):
    p = normalized(text, PLAN)
    width = unique(re.findall(r"^ +debug lane_width => (_\d+);$", body(text, PLAN), re.MULTILINE), "lane width")
    p.label = unique((k for k, v in p.graph.items() if re.match(
        rf"_\d+ = (?:Gt|Ge)\(copy {width}, const \d+_usize\); switchInt", v
    )), "scatter lane cap")
    p.bound["cap"] = p.label
    p.block("$_a = %bound(copy $width, const %maxLane); switchInt(move $_a) -> [0: @allowed, otherwise: @wide];")
    p.at("wide").block("_0 = Option::<ScatterPlan>::None; goto -> @reject;")
    p.at("allowed").call("$_a = copy (*$start); $_b = copy (*$storeWidth); $total = U::checked_add(move $_a, "
                         "move $_b)")
    p.call("$totalResult = Size::branch(move $total)")
    p.block("$_a = discriminant($totalResult); switchInt(move $_a) -> [0: @ceil, 1: @endOverflow, otherwise: "
            "@impossible];")
    p.at("ceil").call("$_a = copy (($totalResult as Continue).0: usize); $stop = U::div_ceil(copy $_a, const "
                      "%round)")
    p.call("$worst = U::checked_add(copy $width, const %maxShift)")
    p.call("$worstResult = Size::branch(move $worst)")
    p.block("$_a = discriminant($worstResult); switchInt(move $_a) -> [0: @getSize, 1: @worstOverflow, "
            "otherwise: @impossible];")
    p.at("endOverflow").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")
    p.at("getSize").call("$_a = copy (($worstResult as Continue).0: usize); $native = native_access_bytes(copy "
                         "$_a)")
    p.call("$nativeResult = Size::branch(move $native)")
    p.block("$_a = discriminant($nativeResult); switchInt(move $_a) -> [0: @bytes, 1: @noSize, otherwise: "
            "@impossible];")
    p.at("worstOverflow").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")

    # Range::take_while over native accesses
    p.at("bytes").call("$_a = copy (($nativeResult as Continue).0: usize); $byteCount = copy $_a; $_b = &$width; "
                       "$_c = &$byteCount; $_d = &$stop; $test = Closure { destination_start: copy $start, "
                       "lane_width: move $_b, dynamic_bytes: move $_c, destination_end: move $_d }; $_e = "
                       "&$matches; $length = Matches::len(move $_e)")
    p.call("$_a = Span { start: const %firstLane, end: move $length }; $_b = &$test; $_c = Closure { "
           "dynamic_lane_is_contained: move $_b }; $iter = <Span as Iterator>::%prefix::<Closure>(move $_a, move "
           "$_c)")
    p.call("$dynamic = <TakeWhile<Span, Closure> as Iterator>::count(move $iter)")
    p.block("$_a = %zero(copy $dynamic, const 0_usize); switchInt(move $_a) -> [0: @_next, otherwise: @empty];")
    p.call("$_a = &$matches; $totalLanes = Matches::len(move $_a)")
    p.call("$_a = Span { start: copy $dynamic, end: move $totalLanes }; $_b = &mut $_a; $extra = <Span as "
           "Iterator>::%remaining::<Closure>(move $_b, copy $test)")
    p.block("switchInt(move $extra) -> [0: @_next, otherwise: @empty];")

    # Last dynamic key and slice of remaining lanes
    p.call("$firstKey = copy ($first.2: u64); $span = U::checked_sub(copy $dynamic, const %inclusive)")
    p.call("$spanResult = Size::branch(move $span)")
    p.block("$_a = discriminant($spanResult); switchInt(move $_a) -> [0: @convert, 1: @lastOverflow, otherwise: "
            "@impossible];")
    p.at("noSize").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")
    p.at("empty").block("_0 = Option::<ScatterPlan>::None; goto -> @reject;")
    p.at("convert").call("$_a = copy (($spanResult as Continue).0: usize); $u64span = <u64 as "
                         "TryFrom<usize>>::try_from(copy $_a)")
    p.call("$asKey = Result::<u64, TryFromIntError>::ok(move $u64span)")
    p.call("$keyResult = MaybeKey::branch(move $asKey)")
    p.block("$_a = discriminant($keyResult); switchInt(move $_a) -> [0: @adjust, 1: @badKey, otherwise: "
            "@impossible];")
    p.at("lastOverflow").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")
    p.at("adjust").call("$_a = copy (($keyResult as Continue).0: u64); $final = Key::checked_add(move $firstKey, "
                        "copy $_a)")
    p.call("$finalResult = MaybeKey::branch(move $final)")
    p.block("$_a = discriminant($finalResult); switchInt(move $_a) -> [0: @peel, 1: @wrap, otherwise: "
            "@impossible];")
    p.at("badKey").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")
    p.at("peel").call("$lastKey = copy (($finalResult as Continue).0: u64); $_a = &$matches; $_b = "
                      "RangeFrom::<usize> { start: copy $dynamic }; $tail = <Matches as "
                      "Index<RangeFrom<usize>>>::index(move $_a, move $_b)")
    p.call("$lanes = Lanes::iter(copy $tail)")
    p.call("$keys = <LaneIter as Iterator>::map::<u64, Closure>(move $lanes, const ZeroSized: Closure)")
    p.call("$peeled = <Map<LaneIter, Closure> as Iterator>::collect::<Vec<u64>>(move $keys)")
    p.call("$_a = &$peeled; $cursor = <&Vec<u64> as IntoIterator>::into_iter(move $_a)")
    p.block("$loopIter = move $cursor; goto -> @scan;")
    p.at("wrap").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @reject;")

    # Walk peeled keys, checking the smaller static access
    p.at("scan").call("$_a = &mut $loopIter; $next = <KeyIter as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($next); switchInt(move $_a) -> [0: @done, 1: @peelOne, otherwise: @impossible];")
    p.at("peelOne").call("$_a = no_retag copy (($next as Some).0: &u64); $_b = copy (*$_a); $_c = copy "
                         "($first.2: u64); $difference = Key::%remove(copy $_b, move $_c)")
    p.call("$deltaResult = MaybeKey::branch(move $difference)")
    p.block("$_a = discriminant($deltaResult); switchInt(move $_a) -> [0: @convertLane, 1: @reversed, otherwise: "
            "@impossible];")
    p.at("done").block("$_a = &$matches; $forProtect = <Matches as Deref>::deref(move $_a) -> [return: @protected, "
                       "unwind: @_cleanup];")
    p.at("convertLane").call("$_a = copy (($deltaResult as Continue).0: u64); $wideIndex = <usize as "
                             "TryFrom<u64>>::try_from(copy $_a)")
    p.call("$indexOption = Result::<usize, TryFromIntError>::ok(move $wideIndex)")
    p.call("$indexResult = Size::branch(move $indexOption)")
    p.block("$_a = discriminant($indexResult); switchInt(move $_a) -> [0: @scale, 1: @outside, otherwise: "
            "@impossible];")
    p.at("reversed").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropKeys;")
    p.at("scale").call("$lane = copy (($indexResult as Continue).0: usize); $destination = copy (*$start); "
                       "$scaled = U::%stride(copy $width, copy $lane)")
    p.call("$scaleResult = Size::branch(move $scaled)")
    p.block("$_a = discriminant($scaleResult); switchInt(move $_a) -> [0: @add, 1: @product, otherwise: "
            "@impossible];")
    p.at("outside").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropKeys;")
    p.at("add").call("$_a = copy (($scaleResult as Continue).0: usize); $position = U::%bias(move $destination, "
                     "copy $_a)")
    p.call("$positionResult = Size::branch(move $position)")
    p.block("$_a = discriminant($positionResult); switchInt(move $_a) -> [0: @aligned, 1: @offset, otherwise: "
            "@impossible];")
    p.at("product").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropKeys;")
    p.at("aligned").block("$bit = copy (($positionResult as Continue).0: usize); $_a = Eq(const %bits, const "
                          "0_usize); assert(!move $_a, \"attempt to calculate the remainder of `{}` with a "
                          "divisor of zero\", copy $bit) -> [success: @_next, unwind: @_cleanup];")
    p.call("$_a = Rem(copy $bit, const %bits); $shifted = U::checked_add(copy $width, copy $_a)")
    p.call("$shiftResult = Size::branch(move $shifted)")
    p.block("$_a = discriminant($shiftResult); switchInt(move $_a) -> [0: @read, 1: @shiftOverflow, otherwise: "
            "@impossible];")
    p.at("offset").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropKeys;")
    p.at("read").call("$_a = copy (($shiftResult as Continue).0: usize); $static = native_access_bytes(copy $_a)")
    p.call("$sizeResult = Size::branch(move $static)")
    p.block("$_a = discriminant($sizeResult); switchInt(move $_a) -> [0: @offsetEnd, 1: @unsupported, otherwise: "
            "@impossible];")
    p.at("shiftOverflow").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropKeys;")
    p.at("offsetEnd").call("$size = copy (($sizeResult as Continue).0: usize); $byte = U::div_euclid(copy $bit, "
                           "const %byteSize)")
    p.call("$after = U::%increment(move $byte, copy $size)")
    p.call("$_a = &$stop; $_b = Closure { destination_end: move $_a }; $rejectLane = "
           "Opt::%rejectIf::<Closure>(move $after, move $_b)")
    p.block("switchInt(move $rejectLane) -> [0: @scan, otherwise: @_next];")
    p.block("_0 = Option::<ScatterPlan>::None; goto -> @dropKeys;")
    p.at("unsupported").call("_0 = Plan::from_residual(const Option::<!>::None)")
    p.block("goto -> @dropKeys;")
    m = p.bound
    check_inputs(text, PLAN, destination_start=m["start"], width=m["storeWidth"], lane_width=m["width"],
                 matches=m["matches"], first=m["first"], destination_end=m["stop"], dynamic_bytes=m["byteCount"],
                 dynamic_lanes=m["dynamic"], dynamic_last_key=m["lastKey"], peeled_keys=m["peeled"],
                 lane=m["lane"], bit_offset=m["bit"])

    return p


def from_mir(text):
    m = partition(text).bound
    p = normalized(text, PREDICATE)
    p.normal("$_a = no_retag copy ((*_1).0: &usize); $_b = copy (*$_a); $_c = no_retag copy ((*_1).1: &usize); "
             "$_d = copy (*$_c); $_e = no_retag copy ((*_1).2: &usize); $_f = copy (*$_e); $_g = no_retag copy "
             "((*_1).3: &usize); $_h = copy (*$_g); _0 = dynamic_lane_access_is_contained(move $_b, move $_d, "
             "copy _2, move $_f, move $_h)")
    p.block("return;")
    complete(p)

    p = normalized(text, TAKE)
    p.normal("$_a = copy (*_2); $_b = no_retag copy ((*_1).0: &Closure); $_c = (copy $_a,); _0 = <Closure as "
             "Fn<(usize,)>>::call(copy $_b, move $_c)")
    p.block("return;")
    complete(p)

    p = normalized(text, KEY)
    p.block("_0 = copy ((*_2).2: u64); return;")
    complete(p)

    p = normalized(text, END)
    p.block("$_a = no_retag copy (_1.0: &usize); $_b = copy (*$_a); _0 = %test(copy _2, move $_b); return;")
    end = complete(p)["test"]

    cmp = {"Eq": "==", "Ne": "!=", "Gt": ">", "Ge": ">="}
    return (cmp[m["bound"]], nat(m["maxLane"]), nat(m["round"]), nat(m["maxShift"]), nat(m["firstLane"]),
            m["prefix"], cmp[m["zero"]], m["remaining"], nat(m["inclusive"]), m["remove"], m["bias"], m["stride"],
            nat(m["bits"]), nat(m["byteSize"]), m["increment"], m["rejectIf"], cmp[end])


def emit(rules):
    (bound, cap, rounding, shift, begin, take, zero, any_lane, adjust, remove, bias, stride, intra, div, step,
     reject, cmp) = rules
    op = {"checked_add": "+", "checked_mul": "*", "checked_sub": "-"}
    take = {"take_while": "takeWhile", "skip_while": "dropWhile"}[take]
    fail = {"is_none_or": "true", "is_some_and": "false"}[reject]
    return f"""
namespace Optimizer.Projected.Scatter

def tooWide (width : Nat) : Bool := width {bound} {cap}

def stopByte (total : Nat) := (total + ({rounding} - 1)) / {rounding}

def worstWidth (width : Nat) := width + {shift}

def dynamicCount (n : Nat) (ok : Nat → Bool) :=
  ((List.range' {begin} (n - {begin})).{take} ok).length

def invalidSplit (d n : Nat) (ok : Nat → Bool) : Bool :=
  d {zero} 0 || (List.range' d (n - d)).{any_lane} ok

def spanFor (d : Nat) := d - {adjust}

def peeledIndex (first key : Nat) := key {op[remove]} first

def peeledBit (start width lane : Nat) := start {op[bias]} width {op[stride]} lane

def staticWidth (bit width : Nat) := width + bit % {intra}

def staticEnd (limit bit bytes : Nat) := checked limit (bit / {div} {op[step]} bytes)

def rejectStatic (stop : Nat) : Option Nat → Bool
  | none => {fail}
  | some n => n {cmp} stop

theorem peel_width : tooWide 57 = false := by decide
theorem peel_limit : tooWide 58 = true := by decide
theorem peel_stop : stopByte 8 = 1 := by decide
theorem peel_shift : worstWidth 1 = 8 := by decide
theorem peel_from : dynamicCount 4 (· < 2) = 2 := by decide
theorem peel_count : dynamicCount 2 (· == 2) = 0 := by decide
theorem peel_zero : invalidSplit 1 2 (fun _ => false) = false := by decide
theorem peel_rest : invalidSplit 1 3 (· == 2) = true := by decide
theorem peel_upper : spanFor 2 = 1 := by decide
theorem peel_lane : peeledIndex 3 4 = 1 := by decide
theorem peel_base : peeledBit 2 2 2 = 6 := by decide
theorem peel_stride : peeledBit 0 1 0 = 0 := by decide
theorem peel_intra : staticWidth 8 1 = 1 := by decide
theorem peel_start : staticEnd 100 21 2 = some 4 := by decide
theorem peel_extend : staticEnd 100 8 2 = some 3 := by decide
theorem peel_overflow : rejectStatic 0 none = true := by decide
theorem peel_boundary : rejectStatic 1 (some 1) = false := by decide

#print axioms peel_width
#print axioms peel_limit
#print axioms peel_stop
#print axioms peel_shift
#print axioms peel_from
#print axioms peel_count
#print axioms peel_zero
#print axioms peel_rest
#print axioms peel_upper
#print axioms peel_lane
#print axioms peel_base
#print axioms peel_stride
#print axioms peel_intra
#print axioms peel_start
#print axioms peel_extend
#print axioms peel_overflow
#print axioms peel_boundary
end Optimizer.Projected.Scatter
"""
