"""Recover call summary bits and the fatal-capture guard from SIR."""

import re

from typed_rules import PathReader, blocks


def from_source(_function, one, effects, lib):
    layout = one(r"(?ms)^pub\s+struct\s+CallEffects<A>\s*\{([^}]+)\}", lib.read_text())
    fields = re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", layout))
    if fields != ("pubreads:Vec<A>,pubwrites:Vec<A>,pubtriggers:Vec<A>,"
                  "pubhost:HostEffects,pubkernel:bool,pubmay_fail:bool,"):
        raise ValueError("unsupported CallEffects fields")

    text = re.sub(r"\s+", "", "".join(
        one(rf"(?ms)^\s*pub\s+fn\s+{name}\(.*?^\x20{{4}}\}}", effects.read_text())
        for name in ("call_effects", "may_fail")
    ))
    methods = ("pubfncall_effects(&self)->Option<&crate::CallEffects<A>>{matchself{"
               "SIRInstruction::Call{effects,..}=>Some(effects),_=>None,}}"
               "pubfnmay_fail(&self)->bool{matches!(self,SIRInstruction::CombCaptureEvent"
               "{fatal_error_code:CODE,..})||self.call_effects().is_some_and("
               "|effects|effects.LEFT||effects.RIGHT)}")
    pattern = (re.escape(methods).replace("CODE", r"(Some\(_\)|None)")
               .replace("LEFT", "(may_fail|kernel)").replace("RIGHT", "(may_fail|kernel)"))
    code, left, right = one("^" + pattern + "$", text)
    return code == "Some(_)", left, right


def method(text, name):
    matches = re.findall(r"^fn (effects::<impl at crates/celox-sir/src/effects\.rs:[^>]+>::"
                         + re.escape(name) + r")\(", text, re.MULTILINE)
    if len(matches) != 1:
        raise ValueError(f"expected one SIR method {name}")
    return matches[0]


def failure_bits(text):
    return method(text, "may_fail::{closure#0}")


def failure_site(text):
    return method(text, "may_fail")


def complete(p):
    if p.seen != p.graph.keys():
        raise ValueError("unaccounted SIR effect blocks")


def from_mir(text):
    option = "std::option::Option::<&CallEffects<A>>"
    p = PathReader(blocks(text, method(text, "call_effects")))
    p.block("$_d = discriminant((*_1)); switchInt(move $_d) -> [13: @call, otherwise: @missing];")
    p.at("missing").block("_0 = " + option + "::None; goto -> @done;")
    p.at("call").normal("$_a = &(((*_1) as Call).5: std::sync::Arc<CallEffects<A>>); "
                        "$effects = <Arc<CallEffects<A>> as Deref>::deref(copy $_a)")
    p.block("_0 = " + option + "::Some(copy $effects); goto -> @done;")
    p.at("done").block("return;")
    complete(p)

    fn = blocks(text, failure_site(text))
    p = PathReader({k: re.sub(r"\{closure@crates/celox-sir/src/effects\.rs:\d+:\d+: \d+:\d+\}",
                              "Predicate", v) for k, v in fn.items()})
    p.block("$_d = discriminant((*_1)); switchInt(move $_d) -> [10: @capture, otherwise: @miss];")
    p.at("capture").block("$_d = discriminant((((*_1) as CombCaptureEvent).2: std::option::Option<i64>)); "
                          "switchInt(move $_d) -> [%hit: @fatal, %other: @miss, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("miss").block("$stop = const false; goto -> @test;")
    p.at("fatal").block("$stop = const true; goto -> @test;")
    p.at("test").branch("call", "yes", flag="stop")
    p.at("yes").block("_0 = const true; goto -> @done;")
    p.at("call").normal("$effects = effects::<impl SIRInstruction<A>>::call_effects(copy _1)")
    p.block("_0 = " + option + "::is_some_and::<Predicate>(move $effects, const ZeroSized: Predicate)"
            " -> [return: @done, unwind continue];")
    p.at("done").block("return;")
    complete(p)
    if {p.bound["hit"], p.bound["other"]} != {"0", "1"}:
        raise ValueError("unsupported fatal capture discriminants")
    some = p.bound["hit"] == "1"

    p = PathReader(blocks(text, failure_bits(text)))
    p.block("$_b = copy ((*_2).%left: bool); switchInt(move $_b) -> [0: @test, otherwise: @yes];")
    p.at("yes").block("_0 = const true; goto -> @done;")
    p.at("test").block("_0 = copy ((*_2).%right: bool); goto -> @done;")
    p.at("done").block("return;")
    complete(p)
    fields = {"4": "kernel", "5": "may_fail"}
    return some, fields[p.bound["left"]], fields[p.bound["right"]]


def emit(rules):
    some, left, right = rules
    return f"""
namespace Optimizer.Projected.Lanes.Effects
structure Call where
  kernel : Bool
  may_fail : Bool

inductive Site where
  | call (effects : Call)
  | capture (code : Option Int)
  | other

def mayFail : Site → Bool
  | .capture code => code.{'isSome' if some else 'isNone'}
  | .call effects => effects.{left} || effects.{right}
  | .other => false

theorem lane_call : mayFail (.call ⟨false,true⟩) = true := by decide
theorem lane_kernel : mayFail (.call ⟨true,false⟩) = true := by decide
theorem lane_fatal : mayFail (.capture (some 0)) = true := by decide
#print axioms lane_call
#print axioms lane_kernel
#print axioms lane_fatal
end Optimizer.Projected.Lanes.Effects
"""
