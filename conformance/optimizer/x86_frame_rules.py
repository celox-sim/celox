"""Recover frame selection independently in x86 MIR optimization and emission."""

import re

from typed_rules import PathReader, blocks, headers, match, unique

USES = "mir_opt::uses_frame"
SAME = "mir_opt::same_address_base"
EMIT = "frame_operand"
FRAME = "native::function_unit::FrameWindow"
REG = "iced_x86::code_asm::AsmRegister64"
BASE = "native::mir::BaseReg"


def from_source(function, one, opt, unit, operands):
    method = one(r"(?ms)^\s*pub\s+fn\s+frame_offset\(.*?^\s*\}", unit.read_text())
    start = one(r"^pubfnframe_offset\(self,offset:i32\)->Option<i32>\{"
                r"letrelative=offset\.checked_sub\(self\.base\)\?;"
                r"\((\d+)\.\.self\.size\)\.contains\(&relative\)\.then_some\(relative\)\}$",
                re.sub(r"\s+", "", method))
    state = one(r"^fnuses_frame\(window:Option<FrameWindow>,base:BaseReg,offset:i32\)->bool\{"
                r"letSome\(window\)=windowelse\{returnfalse;\};"
                r"base(==|!=)BaseReg::SimState&&window\.frame_offset\(offset\)\.is_some\(\)\}$",
                function(opt, "uses_frame"))
    same = one(r"^fnsame_address_base\(window:Option<FrameWindow>,base:BaseReg,old:i32,new:i32\)->bool\{"
               r"uses_frame\(window,base,old\)(==|!=)uses_frame\(window,base,new\)\}$",
               function(opt, "same_address_base"))
    skip = one(r"^fnframe_operand\(context:&EmissionContext,base:BaseReg,offset:i32,\)"
               r"->Option<\(AsmRegister64,i32\)>\{let\(window,register\)=context\.frame\?;"
               r"ifbase(==|!=)BaseReg::SimState\{returnNone;\}"
               r"Some\(\(register,window\.frame_offset\(offset\)\?\)\)\}$", function(operands, EMIT))
    return start, state, same, skip


def offset_name(text):
    return unique((h[3:-1] for h in headers(text)
                   if h.startswith("fn function_unit::<impl at ") and h.endswith(">::frame_offset(")),
                  "FrameWindow::frame_offset")


def compare(op):
    return {"eq": "==", "ne": "!="}[op.lower()]


def state_test(text, name):
    const = name + "::promoted[0]"
    match(blocks(text, const, const=True)["bb0"], f"$v = {BASE}::SimState; _0 = &$v; return;")
    path = "native::" + ("" if name == USES else "emit::operands::") + const
    return (f"$lhs = &_2; $rhs = const {path}; "
            f"$flag = <{BASE} as PartialEq>::%op(move $lhs, move $rhs)")


def finish(p):
    p.at("end").block("return;").at("bad").block("unreachable;")
    if set(p.graph) != p.seen:
        raise ValueError("unexpected branches in frame selection")


def unwrap(p, key, ty, result, start="", name=None):
    p.normal(start + f"$try_{key} = <Option<{name or ty}> as Try>::branch(move ${key})")
    p.block(f"$_d = discriminant($try_{key}); switchInt(move $_d) -> [0: @ok_{key}, 1: @_next, otherwise: @bad];")
    p.block(f"_0 = <Option<{result}> as FromResidual<Option<!>>>::from_residual(const Option::<!>::None)"
            " -> [return: @end, unwind continue];")
    p.at("ok_" + key)
    return f"${key}_val = copy (($try_{key} as Continue).0: {ty}); "


def offset(text):
    p = PathReader(blocks(text, offset_name(text)))
    p.normal("$base = copy (_1.0: i32); $sub = core::num::<impl i32>::checked_sub(copy _2, move $base)")
    step = unwrap(p, "sub", "i32", "i32")
    p.normal(step + "$rel = copy $sub_val; $size = copy (_1.1: i32); "
             "$range = std::ops::Range::<i32> { start: const %lo, end: move $size }; "
             "$a = &$range; $b = &$rel; $ok = std::ops::Range::<i32>::contains::<i32>(move $a, copy $b)")
    p.block("_0 = core::bool::<impl bool>::then_some::<i32>(move $ok, copy $rel) -> [return: @end, unwind continue];")
    finish(p)
    return p.bound["lo"].removesuffix("_i32")


def optimizer(text):
    p = PathReader(blocks(text, USES))
    p.block("$_d = discriminant(_1); switchInt(move $_d) -> [1: @_next, 0: @empty, otherwise: @bad];")
    p.normal(f"$win = copy ((_1 as Some).0: {FRAME}); " + state_test(text, USES))
    p.branch("other")
    p.normal("$v = function_unit::FrameWindow::frame_offset(copy $win, copy _3)")
    p.block("$q = &$v; _0 = Option::<i32>::is_some(move $q) -> [return: @end, unwind continue];")
    for k in ("empty", "other"):
        p.at(k).block("_0 = const false; goto -> @end;")
    finish(p)
    same = PathReader(blocks(text, SAME))
    same.normal("$old = mir_opt::uses_frame(copy _1, copy _2, copy _3)")
    same.normal("$new = mir_opt::uses_frame(copy _1, copy _2, copy _4)")
    same.block("_0 = %op(move $old, move $new); return;")
    return compare(p.bound["op"]), compare(same.bound["op"])


def emitter(text):
    p = PathReader(blocks(text, EMIT))
    ty, result = f"({FRAME}, {REG})", f"({REG}, i32)"
    step = unwrap(p, "pair", ty, result, f"$pair = copy ((*_1).7: std::option::Option<{ty}>); ",
                  ty.replace("native::", ""))
    p.normal(step + f"$win = copy ($pair_val.0: {FRAME}); $reg = copy ($pair_val.1: {REG}); " + state_test(text, EMIT))
    p.branch("state")
    p.block(f"_0 = Option::<{result}>::None; goto -> @end;")
    p.at("state").normal("$off = function_unit::FrameWindow::frame_offset(copy $win, copy _3)")
    step = unwrap(p, "off", "i32", result)
    p.block(step + f"$out = (copy $reg, copy $off_val); _0 = Option::<{result}>::Some(move $out); goto -> @end;")
    finish(p)
    return compare(p.bound["op"])


def from_mir(text):
    return offset(text), *optimizer(text), emitter(text)


def emit(values):
    start, state, same, skip = values
    return f"""
namespace Optimizer.Projected

abbrev XWindow := Option (Int × Int)

def xRelative (base size off : Int) : Option Int :=
  let r := off - base
  if signedOffset r ∧ {start} ≤ r ∧ r < size then some r else none

def xUsesFrame (w : XWindow) (sim : Bool) (off : Int) : Bool :=
  match w with
  | none => false
  | some (base, size) => (sim {state} true) && (xRelative base size off).isSome

def xSameBase (w : XWindow) (sim : Bool) (a b : Int) :=
  xUsesFrame w sim a {same} xUsesFrame w sim b

def xFrameOperand (w : XWindow) (sim : Bool) (off : Int) : Option Int :=
  w.bind fun (base, size) =>
    if sim {skip} true then none else xRelative base size off

theorem frame_relative (base size off : Int) :
    xRelative base size off =
      if signedOffset (off - base) ∧ 0 ≤ off - base ∧ off - base < size
      then some (off - base) else none := by rfl

theorem frame_uses (w : XWindow) (sim : Bool) (off : Int) :
    xUsesFrame w sim off = (sim && (w.bind fun (b,n) => xRelative b n off).isSome) := by
  cases w <;> cases sim <;> rfl

theorem frame_base (w : XWindow) (sim : Bool) (a b : Int) :
    xSameBase w sim a b = (xUsesFrame w sim a == xUsesFrame w sim b) := by rfl

theorem frame_operand (w : XWindow) (sim : Bool) (off : Int) :
    xFrameOperand w sim off = if sim then w.bind fun (b,n) => xRelative b n off else none := by
  cases w <;> cases sim <;> rfl

#print axioms frame_relative
#print axioms frame_uses
#print axioms frame_base
#print axioms frame_operand
end Optimizer.Projected
"""
