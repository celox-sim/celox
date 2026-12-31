"""Emit Lean obligations and cross-check the typed projection against Rust source.

Assume valid, rustfmt-formatted Rust and the opcode and field types modeled in
Lean. Check the entire AArch64 identity loop. On x86 project only the immediate
identities and their move materialization. For SIR project the first Mux case
when SCCP reaches it and the final guards on matched extraction and XOR
expressions. Other alternatives and analysis are outside the proof.
"""

import re
from pathlib import Path

import typed_rules


def _one(pattern, text):
    matches = re.findall(pattern, text, re.VERBOSE)
    if len(matches) != 1:
        raise ValueError(f"expected one Rust fragment matching {pattern}, found {len(matches)}")
    return matches[0]


def _function(path, name):
    text = _one(rf"(?ms)^(?:pub\(super\)\s+)?fn\s+{name}\(.*?^\}}", path.read_text())
    text = re.sub(r"//[^\n]*", "", text)
    if re.search(r"""["'/]""", text) or text.count("{") != text.count("}"):
        raise ValueError(f"unsupported Rust syntax in {name}")
    return re.sub(r"\s+", "", text)


def _patterns(patterns):
    for pat in patterns.split("|"):
        yield _one(r"^MInst::(\w+) \{ dst, src, imm: ([\w:]+),? \}$", pat)


def _arm64(path):
    text = _function(path, "canonicalize_identity_operations")
    arms = _one(
        r"^fn canonicalize_identity_operations\(function: &mut MFunction\) \{"
        r"for block in &mut function\.blocks \{ for instruction in &mut block\.insts \{"
        r"let replacement = match \*instruction \{ (.+) \), _ => None, \};"
        r"if let Some\(replacement\) = replacement \{ \*instruction = replacement; \} \} \} \}$",
        text,
    )
    for arm in arms.split("),"):
        patterns, move = _one(r"^(.+) => Some\(MInst::(Mov(?:32)?) \{ dst, src \}$", arm)
        for op, value in _patterns(patterns):
            yield op, value, move


def _x86(path):
    text = _function(path, "algebraic_simplify")
    arms, apply = _one(
        r"for block in &mut func\.blocks \{ for inst in &mut block\.insts \{"
        r"let replacement = match inst \{ (.+) _ => None, \};"
        r"if let Some\(simp\) = replacement \{ match simp \{ (.+) \} \} \} \} \}$",
        text,
    )
    # Refuse extra or shadowing immediate arms instead of silently skipping them.
    if len(re.findall(r"MInst::\w+Imm(?:32)?\b", arms)) != 6 or "_=>" in arms:
        raise ValueError("expected six x86 immediate arms and a single default")
    moves = {}
    for tag in ("Mov", "Mov32"):
        moves[tag] = _one(
            rf"Simplification::{tag}\(dst, src\) => \{{ \*inst = MInst::(Mov(?:32)?) \{{ dst, src \}}; \}}",
            apply,
        )

    # Shift guards are literal patterns. The bitwise arms use an initial
    # equality guard before handling cases that consult the definition maps.
    emit = r"Some\(Simplification::(Mov(?:32)?)\(\*dst, \*src\)\)"
    patterns, tag = _one(r"(MInst::ShrImm\{[^=]+)=>" + emit + ",", arms)
    for op, value in _patterns(patterns):
        yield op, value, moves[tag]
    for op in ("AndImm", "AndImm32", "OrImm"):
        value, tag = _one(
            rf"MInst::{op} \{{ dst, src, imm \}} => \{{ if \*imm == ([\w:]+) \{{" + emit + r"\} else",
            arms,
        )
        yield op, value, moves[tag]


def _mir(target, rules):
    cases = []
    for op, value, move in sorted(rules):
        if maximum := re.fullmatch(r"u(32|64)::MAX", value):
            value = str((1 << int(maximum[1])) - 1)
        elif not re.fullmatch(r"[0-9]+", value):
            raise ValueError(f"unsupported literal {value}")
        if move not in ("Mov", "Mov32"):
            raise ValueError(f"unsupported replacement {move}")
        name = op[0].lower() + op[1:]
        cases.append(f"  | .{name} k => if k = {value} then .{move.lower()} else .{name} k")
    body = "\n".join(cases)
    return f"""
def {target}Rules : Rhs → Rhs
{body}
  | e => e

theorem {target}_eq : {target}Rules = fold .{target} := by
  funext e
  cases e <;> simp [{target}Rules, fold]

#print axioms {target}_eq
"""


def _sir(path):
    text = _function(path, "apply_sccp_rewrites")
    left, cmp, right, dst, src = _one(
        r"\.or_else\(\|\| match instruction \{"
        r"SIRInstruction::Mux\(dst, condition, then_value, else_value\) => \{"
        r"if (\w+) (==|!=) (\w+) \{"
        r"Some\(SIRInstruction::Unary\(\*(\w+), UnaryOp::Ident, \*(\w+)\)\) \}"
        r"else \{ exact_truth\(.+? \} \} _ => None, \}\);"
        r"if let Some\(replacement\) = replacement \{ \*instruction = replacement; changed = true; \}",
        text,
    )
    return left, cmp, right, dst, src


def _emit_mux(left, cmp, right, dst, src):
    relation = {"==": "=", "!=": "≠"}[cmp]
    regs = {"dst": "dst", "condition": "cond", "then_value": "yes", "else_value": "no"}
    if not {left, right, dst, src} <= regs.keys():
        raise ValueError("unsupported SIR operand")
    return f"""
namespace Optimizer.Sir

variable {{width : Nat → Nat}} {{Other : Type}}

def muxRule : Op width Other → Op width Other
  | .mux dst cond yes no hy hn =>
      if {regs[left]} {relation} {regs[right]} then .ident {regs[dst]} {regs[src]}
      else .mux dst cond yes no hy hn
  | op => op

theorem mux_eq : (muxRule : Op width Other → _) = foldMux := by
  funext op
  cases op <;> rfl

#print axioms mux_eq
end Optimizer.Sir
"""


def _guards(dataflow):
    # At a matched expression, the operands, widths and summaries are given.
    # Extract the comparisons which decide if the rewrite may proceed.
    extract = _function(dataflow / "pass_bit_extract_peephole.rs", "optimize_bit_extracts")
    comparison = r"(<=|>=|==|!=|<|>)"
    bounds, width = _one(
        r"if four_state \{ return; \} .*?"
        r"if writes\.written_between\(\*addr, src_def_idx, idx\) \{ continue; \}"
        r"if k\.checked_add\(w\)\.is_none_or\(\|end\| end " + comparison + r" n\) \{ continue; \}"
        r"let Some\(result_width\) = register_map\.get\(r_result\)\.map\(RegisterType::width\)"
        r"else \{ continue; \};"
        r"if register_map\.get\(r_shifted\)\.is_none_or\(\|ty\| ty\.width\(\)"
        + comparison
        + r" w\.min\(result_width\)\) \{ continue; \}",
        extract,
    )

    xor = _function(dataflow / "pass_xor_chain_folding.rs", "fold_xor_chains")
    size, minimum, collision, nonempty = _one(
        r"if register_map\.get\(dst\)\.is_none_or\(\|ty\| ty\.width\(\) != 1 \|\| ty\.is_signed\(\)\)"
        r"\{ continue; \} .*? && bits\.len\(\) " + comparison + r" (\d+) && let Some\(src\) = source"
        r".*? mask \^= bit; \} let may_have_mask = known_two_state\.is_some_and\("
        r"\|known\| !known\.contains\(&src\)\); if may_have_mask && mask\.count_ones\(\) "
        + comparison
        + r" bits\.len\(\) as u64 \{ continue; \} if mask "
        + comparison
        + r" BigUint::ZERO \{ replacements\.push\(",
        xor,
    )

    return bounds, width, size, minimum, collision, nonempty


def _emit_guards(bounds, width, size, minimum, collision, nonempty):
    def op(symbol):
        return {"<=": "≤", ">=": "≥", "==": "=", "!=": "≠"}.get(symbol, symbol)

    return f"""
namespace Optimizer

-- A successful checked_add has its natural value. An overflow exceeds
-- every representable load width and is explicitly rejected by Rust.
def extractRule (a : Extract.Shape) (limit : Nat) (four written : Bool) : Bool :=
  decide (four = false ∧ written = false ∧ a.k + a.w ≤ limit ∧
     ¬(a.k + a.w {op(bounds)} a.n) ∧ ¬(a.t {op(width)} min a.w a.r))

theorem extract_guard (a : Extract.Shape) (limit : Nat) (fits : a.n ≤ limit)
    (four written : Bool) :
    extractRule a limit four written = true ↔
    (four = false ∧ Extract.canExtract a written = true) := by
  simp only [extractRule, Extract.canExtract, decide_eq_true_eq]
  cases four <;> cases written <;> simp <;> omega

def parityRule (mayMask : Bool) (count weight : Nat) : Bool :=
  decide (count {op(size)} {minimum} ∧ ¬(mayMask = true ∧ weight {op(collision)} count) ∧
      weight {op(nonempty)} 0)

theorem parity_guard (mayMask : Bool) (count weight : Nat) :
    parityRule mayMask count weight = Sir.canFold mayMask count weight := by
  apply Bool.eq_iff_iff.mpr
  cases mayMask <;> simp [parityRule, Sir.canFold] <;> omega

#print axioms extract_guard
#print axioms parity_guard
end Optimizer
"""


def from_source(root: Path) -> str:
    crates = root / "crates"
    arm = crates / "celox-backend-arm64/src/mir_opt.rs"
    x86 = crates / "celox-backend-x86/src/backend/native/mir_opt/algebraic.rs"
    sir = crates / "celox-sir-opt/src/optimizer/passes/control_flow/pass_control_flow_simplify.rs"
    return emit(_arm64(arm), _x86(x86), _sir(sir), _guards(sir.parent.parent / "dataflow"))


def project(mir):
    sir = mir["celox-sir-opt"]
    return emit(
        typed_rules.identities(mir["celox-backend-arm64"], x86=False),
        typed_rules.identities(mir["celox-backend-x86"], x86=True),
        typed_rules.mux(sir),
        typed_rules.extract(sir) + typed_rules.parity(sir),
    )


def emit(arm, x86, mux, guards):
    return (
        "import MirIdentity\nimport SirPipeline\n\nnamespace Optimizer.Mir\n"
        + _mir("arm64", arm)
        + _mir("x86", x86)
        + "end Optimizer.Mir\n"
        + _emit_mux(*mux)
        + _emit_guards(*guards)
    )
