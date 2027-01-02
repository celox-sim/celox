"""Recover access sizes and the checked dynamic lane containment test."""

import re

from typed_rules import PathReader, blocks

NATIVE = "native_access_bytes"
CONTAINED = "dynamic_lane_access_is_contained"
START = CONTAINED + "::{closure#0}"
END = CONTAINED + "::{closure#1}"
CHECK = CONTAINED + "::{closure#2}"


def from_source(function, one, path):
    rows = one(
        r"^fnnative_access_bytes\(bits:usize\)->Option<usize>\{matchbits\{"
        + r"(\d+)\.\.=(\d+)=>Some\((\d+)\)," * 4
        + r"_=>None,\}\}$",
        function(path, NATIVE),
    )
    bounds = one(
        r"^fndynamic_lane_access_is_contained\(destination_start:usize,lane_width:usize,"
        r"lane:usize,dynamic_bytes:usize,destination_end:usize,\)->bool\{lane_width"
        r"\.(checked_mul|checked_add)\(lane\)"
        r"\.and_then\(\|offset\|destination_start\.(checked_add|checked_mul)\(offset\)\)"
        r"\.and_then\(\|bit_offset\|bit_offset\.div_euclid\((\d+)\)\.(checked_add|checked_mul)\(dynamic_bytes\)\)"
        r"\.is_some_and\(\|end\|end(<=|<)destination_end\)\}$",
        function(path, CONTAINED),
    )
    return rows + bounds


def reader(text, name):
    def normalize(line):
        line = re.sub(r"\{closure@crates/celox-sir-opt/src/optimizer/passes/dataflow/"
                      r"pass_packed_scatter_store\.rs:\d+:\d+: \d+:\d+\}", "Closure", line)
        return line.replace("core::num::<impl usize>", "U").replace("Option::<usize>", "Opt")

    return PathReader({k: normalize(v) for k, v in blocks(text, name).items()})


def complete(p):
    if p.seen != p.graph.keys():
        raise ValueError("unaccounted scatter access blocks")
    return p.bound


def nat(literal):
    if not re.fullmatch(r"\d+_usize", literal):
        raise ValueError(f"expected a usize, found {literal}")
    return literal.removesuffix("_usize")


def from_mir(text):
    p = reader(text, NATIVE)
    for i in range(4):
        if i:
            p.at(f"miss{i-1}")
        p.block(f"$_a = Le(const %lower{i}, copy _1); switchInt(move $_a) -> [0: @miss{i}, otherwise: @_next];")
        p.block(f"$_a = Le(copy _1, const %upper{i}); switchInt(move $_a) -> [0: @miss{i}, otherwise: @_next];")
        p.block(f"_0 = Opt::Some(const %size{i}); goto -> @done;")
    p.at("miss3").block("_0 = Opt::None; goto -> @done;")
    p.at("done").block("return;")
    table = complete(p)
    rows = tuple(nat(table[f"{name}{i}"]) for i in range(4) for name in ("lower", "upper", "size"))

    p = reader(text, CONTAINED)
    p.normal("$offset = U::%scale(copy _2, copy _3)")
    p.normal("$_a = &_1; $_f = Closure { destination_start: move $_a }; "
             "$bit = Opt::and_then::<usize, Closure>(move $offset, move $_f)")
    p.normal("$_a = &_4; $_f = Closure { dynamic_bytes: move $_a }; "
             "$end = Opt::and_then::<usize, Closure>(move $bit, move $_f)")
    p.normal("$_a = &_5; $_f = Closure { destination_end: move $_a }; "
             "_0 = Opt::is_some_and::<Closure>(move $end, move $_f)")
    p.block("return;")
    scale = complete(p)["scale"]

    capture = "$_a = no_retag copy (_1.0: &usize); $_v = copy (*$_a); "
    p = reader(text, START)
    p.normal(capture + "_0 = U::%start(move $_v, copy _2)")
    p.block("return;")
    start = complete(p)["start"]
    p = reader(text, END)
    p.normal("$first = U::div_euclid(copy _2, const %divisor)")
    p.normal(capture + "_0 = U::%step(move $first, move $_v)")
    p.block("return;")
    end = complete(p)
    p = reader(text, CHECK)
    p.block(capture + "_0 = %test(copy _2, move $_v); return;")
    test = {"Le": "<=", "Lt": "<"}[complete(p)["test"]]
    return rows + (scale, start, nat(end["divisor"]), end["step"], test)


def emit(rules):
    scale, start, divisor, step, test = rules[12:]
    op = {"checked_add": "+", "checked_mul": "*"}
    rows = "\n".join(
        f"  if {lo} ≤ bits ∧ bits ≤ {hi} then some {size} else"
        for lo, hi, size in zip(rules[0:12:3], rules[1:12:3], rules[2:12:3])
    )
    return f"""
namespace Optimizer.Projected.Scatter

def nativeBytes (bits : Nat) : Option Nat :=
{rows}
  none

def checked (limit n : Nat) : Option Nat :=
  if n ≤ limit then some n else none

def accessEnd (limit start width lane bytes : Nat) : Option Nat := do
  let offset ← checked limit (width {op[scale]} lane)
  let bit ← checked limit (start {op[start]} offset)
  checked limit (bit / {divisor} {op[step]} bytes)

def contained (limit start width lane bytes stop : Nat) : Bool :=
  (accessEnd limit start width lane bytes).any fun finish => finish {test} stop

theorem scatter_byte_min : (nativeBytes 1).isSome = true := by decide
theorem scatter_byte_max : (nativeBytes 8).isSome = true := by decide
theorem scatter_byte_size : nativeBytes 2 = some 1 := by decide
theorem scatter_half_min : (nativeBytes 9).isSome = true := by decide
theorem scatter_half_max : (nativeBytes 16).isSome = true := by decide
theorem scatter_half_size : nativeBytes 10 = some 2 := by decide
theorem scatter_word_min : (nativeBytes 17).isSome = true := by decide
theorem scatter_word_max : (nativeBytes 32).isSome = true := by decide
theorem scatter_word_size : nativeBytes 18 = some 4 := by decide
theorem scatter_wide_min : (nativeBytes 33).isSome = true := by decide
theorem scatter_wide_max : (nativeBytes 64).isSome = true := by decide
theorem scatter_wide_size : nativeBytes 34 = some 8 := by decide
theorem scatter_scale : contained 1000 7 9 0 2 3 = true := by decide
theorem scatter_origin : contained 1000 12 1 2 1 3 = true := by decide
theorem scatter_divisor : contained 1000 0 1 112 1 16 = true := by decide
theorem scatter_extent : contained 1000 0 3 11 2 7 = true := by decide
theorem scatter_inclusive : contained 1000 0 1 0 1 1 = true := by decide

#print axioms scatter_byte_min
#print axioms scatter_byte_max
#print axioms scatter_byte_size
#print axioms scatter_half_min
#print axioms scatter_half_max
#print axioms scatter_half_size
#print axioms scatter_word_min
#print axioms scatter_word_max
#print axioms scatter_word_size
#print axioms scatter_wide_min
#print axioms scatter_wide_max
#print axioms scatter_wide_size
#print axioms scatter_scale
#print axioms scatter_origin
#print axioms scatter_divisor
#print axioms scatter_extent
#print axioms scatter_inclusive
end Optimizer.Projected.Scatter
"""
