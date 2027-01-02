"""Emit Lean obligations and cross-check the typed projection against Rust source.

The readers support selected, rustfmt-formatted patterns in the pinned
toolchain. Each module defines its own projection boundary. See README.md
for the assumptions that connect the resulting terms to execution.
"""

import re
from functools import lru_cache
from pathlib import Path

import algebraic_rules
import alias_rules
import arithmetic_rules
import arm_memory_rules
import array_search_rules
import block_rules
import branch_rules
import builder_rules
import bypass_rules
import case_rules
import circular_rules
import cofactor_rules
import commit_rules
import compact_rules
import compare_rules
import concat_merge_rules
import concat_rules
import constant_rules
import copy_rules
import count_rules
import cse_rules
import dce_rules
import fan_rules
import fold_rules
import forwarding_rules
import gvn_rules
import hoist_rules
import if_rules
import immediate_rules
import indexed_rules
import local_rules
import logic_rules
import memory_rules
import motion_rules
import narrow_rules
import operand_rules
import outcome_rules
import partial_rules
import path_rules
import plane_rules
import predicate_rules
import process_rules
import round_rules
import sccp_rules
import segment_rules
import sink_rules
import sir_cache_rules
import sir_call_rules
import sir_endpoint_rules
import sir_event_merge_rules
import sir_exact_rules
import sir_hazard_range_rules
import sir_hazard_rules
import sir_lane_rules
import sir_late_join_rules
import sir_late_lanes_rules
import sir_late_updates_rules
import sir_layout_alias_rules
import sir_low_slice_rules
import sir_parallel_edit_rules
import sir_parallel_rules
import sir_pass_calls_rules
import sir_peel_rules
import sir_pending_rules
import sir_register_rules
import sir_runner_rules
import sir_scatter_apply_rules
import sir_scatter_build_rules
import sir_scatter_driver_rules
import sir_scatter_plan_rules
import sir_scatter_prune_rules
import sir_scatter_rules
import sir_selector_rules
import sir_sparse_rules
import sir_undefined_rules
import sir_unified_rules
import sir_working_rules
import split_rules
import store_rules
import typed_rules
import working_rules
import x86_algebra_rules
import x86_bound_rules
import x86_cfg_rules
import x86_component_rules
import x86_constant_rules
import x86_dedup_rules
import x86_facts_rules
import x86_frame_rules
import x86_immediate_rules
import x86_index_rules
import x86_interval_rules
import x86_range_rules
import x86_selection_rules
import x86_shift_rules
import x86_store_rules
import x86_transfer_rules


@lru_cache(maxsize=2048)
def _one(pattern, text):
    matches = re.findall(pattern, text, re.VERBOSE)
    if len(matches) != 1:
        raise ValueError(f"expected one Rust fragment matching {pattern}, found {len(matches)}")
    return matches[0]


def _function(path, name, *, numeric_division=False, divisors=(), messages=()):
    text = _one(rf"(?ms)^(?:pub\((?:crate|super|in\s+crate::optimizer)\)\s+)?fn\s+{name}(?:<[^(){{}}]*>)?\(.*?^\}}", path.read_text())
    text = re.sub(r"//[^\n]*", "", text)
    check = re.sub(r"/\s*(?=\d)", "", text) if numeric_division else text
    for divisor in divisors:
        check = re.sub(r"/=?\s*(?=" + re.escape(divisor) + r"\b)", "", check)
    for message in messages:
        check = check.replace(f'"{message}"', "")
    if re.search(r"""["'/]""", check) or text.count("{") != text.count("}"):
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


def _equal_selects(path):
    body = _function(path, "simplify_equal_value_selects")
    patterns, left, cmp, right, dst, src = _one(
        r"^fn simplify_equal_value_selects\(func:&mutMFunction\)\{"
        r"for block in &mut func\.blocks \{ for inst in &mut block\.insts \{"
        r"let replacement=match inst\{(.+)if (\w+) (==|!=) (\w+) =>"
        r"Some\(MInst::Mov\{dst:\*(\w+),src:\*(\w+),\}\),_=>None,\};"
        r"ifletSome\(replacement\)=replacement\{\*inst=replacement;\}\}\}\}$",
        body,
    )
    for pattern in patterns.split("|"):
        tag = _one(r"^MInst::(\w+)\{dst,true_val,false_val,\.\.\}$", pattern)
        yield tag, left, cmp, right, dst, src


def _emit_selects(rules):
    names = {"true_val": "yes", "false_val": "no", "dst": "d"}
    cases = []
    tags = []
    for tag, left, cmp, right, dst, src in sorted(rules):
        tags.append(tag)
        op = {"==": "=", "!=": "≠"}[cmp]
        cases.append(
            f"  | .{tag} => if {names[left]} {op} {names[right]} "
            f"then some ({names[dst]}, {names[src]}) else none"
        )
    if tags != ["CmpImmSelect", "CmpSelect", "GuardedCmpSelect", "Select"]:
        raise ValueError("expected all four select variants exactly once")
    arms = "\n".join(cases)
    return f"""
inductive SelectKind where
  | Select | CmpSelect | CmpImmSelect | GuardedCmpSelect

def selectRule (d yes no : Reg) : SelectKind → Option (Reg × Reg)
{arms}

theorem select_eq (k : SelectKind) (d yes no : Reg) :
    selectRule d yes no k = if yes = no then some (d, yes) else none := by
  cases k <;> rfl

#print axioms select_eq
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


ARM = "celox-backend-arm64"
X86 = "celox-backend-x86"
SIR = "celox-sir-opt"


PROJECTED_IMPORTS = ("MirVisitor", "MirArithmetic", "MirNativeFoldModel", "SirLattice", "SirPieces")


class OriginalRules:
    """Memoize single-crate projections for one worker's original MIR.

    A worker visits many mutations of each dump. Retain only results for
    the original immutable text. Multi-crate readers always run in full.
    """

    def __init__(self, mir):
        self.original = dict(mir)
        self.parts = {}

    def read(self, module, crate, mir):
        if crate is None:
            return module.emit(module.from_mir(mir))
        text = mir[crate]
        if text != self.original[crate]:
            return module.emit(module.from_mir(text))
        key = module, crate
        if key not in self.parts:
            self.parts[key] = module.emit(module.from_mir(text))
        return self.parts[key]


def _parts(root, mir=None, originals=None):
    """Each projection has a source reader, a MIR reader and one Lean emitter.

    A reader with inputs from more than one crate receives the full set of
    dumps. Keep the rule order the same for the two independent readers.
    """
    crates = root / "crates"
    arm = crates / ARM / "src/mir_opt.rs"
    x86 = crates / X86 / "src/backend/native/mir_opt.rs"
    passes = crates / SIR / "src/optimizer/passes"
    sir = passes / "control_flow/pass_control_flow_simplify.rs"
    memory = passes / "memory"

    def read(module, crate, *paths):
        if mir is None:
            rules = module.from_source(_function, _one, *paths)
        elif originals is not None:
            return originals.read(module, crate, mir)
        else:
            rules = module.from_mir(mir if crate is None else mir[crate])
        return module.emit(rules)

    yield "".join(f"import {m}\n" for m in PROJECTED_IMPORTS) + "\nnamespace Optimizer.Mir\n"
    if mir is None:
        yield _mir("arm64", _arm64(arm))
        yield _mir("x86", _x86(x86.with_suffix("") / "algebraic.rs"))
        yield _emit_selects(_equal_selects(x86))
        yield "end Optimizer.Mir\n"
        yield _emit_mux(*_sir(sir))
        yield _emit_guards(*_guards(passes / "dataflow"))
    else:
        yield _mir("arm64", typed_rules.identities(mir[ARM], x86=False))
        yield _mir("x86", typed_rules.identities(mir[X86], x86=True))
        yield _emit_selects(typed_rules.equal_selects(mir[X86]))
        yield "end Optimizer.Mir\n"
        yield _emit_mux(*typed_rules.mux(mir[SIR]))
        yield _emit_guards(*typed_rules.extract(mir[SIR]), *typed_rules.parity(mir[SIR]))
    yield read(arithmetic_rules, None, arm, x86)
    yield read(constant_rules, ARM, arm)
    yield read(x86_constant_rules, X86, x86.with_suffix("") / "constants.rs")
    yield read(x86_algebra_rules, X86, x86.with_suffix("") / "algebraic.rs")
    yield read(x86_facts_rules, X86, x86.with_suffix("") / "known_bits.rs")
    yield read(x86_interval_rules, X86, x86.with_suffix("") / "known_bits.rs")
    yield read(x86_transfer_rules, X86, x86.with_suffix("") / "known_bits.rs")
    yield read(x86_selection_rules, X86, x86.with_suffix("") / "known_bits.rs")


    yield read(x86_component_rules, X86, x86.with_suffix("") / "algebraic.rs")
    yield read(cse_rules, ARM, arm)
    yield read(arm_memory_rules, ARM, arm.with_suffix("") / "memory.rs")
    yield read(narrow_rules, ARM, arm.with_suffix("") / "memory.rs")
    yield read(sccp_rules, SIR, sir)
    yield read(predicate_rules, SIR, sir, passes / "analysis/shared.rs")
    yield read(algebraic_rules, SIR, sir)
    yield read(fold_rules, SIR, sir)
    yield read(gvn_rules, None, passes / "dataflow/pass_gvn.rs", crates / "celox-design/src/lib.rs")
    yield read(plane_rules, SIR, passes / "analysis/sir_analysis.rs")
    yield read(case_rules, SIR, sir)
    yield read(concat_rules, SIR, passes / "dataflow/pass_concat_folding.rs",
               passes / "dataflow/pass_concat_folding/private.rs", passes / "analysis/shared.rs")
    yield read(concat_merge_rules, SIR, passes / "dataflow/pass_concat_folding.rs")
    yield read(local_rules, SIR, passes / "control_flow/pass_branchify_mux/local_mux.rs")
    yield read(motion_rules, SIR, passes / "control_flow/pass_branchify_mux/controlled_joins.rs",
               crates / "celox-sir/src/lib.rs")
    yield read(path_rules, SIR, passes / "control_flow/pass_branchify_mux/path_facts.rs",
               passes / "control_flow/pass_branchify_mux/controlled_joins.rs")
    yield read(bypass_rules, SIR, passes / "control_flow/pass_branchify_mux/cleanup.rs")
    yield read(if_rules, SIR, passes / "control_flow/pass_if_conversion.rs")
    yield read(immediate_rules, ARM, arm)
    yield read(x86_range_rules, X86, x86)
    yield read(x86_index_rules, X86, x86)
    yield read(sink_rules, X86, x86)
    yield read(compact_rules, X86, x86, x86.with_name("mir.rs"))
    yield operand_rules.emit(x86.with_name("mir.rs"), None if mir is None else mir[X86])
    yield read(x86_cfg_rules, X86, x86, x86.with_name("mir.rs"))
    yield read(x86_store_rules, X86, x86, x86.with_suffix("") / "immediates.rs")
    yield read(x86_immediate_rules, X86, x86.with_suffix("") / "immediates.rs")
    yield read(dce_rules, None, arm, x86.with_suffix("") / "algebraic.rs", sir)
    yield read(branch_rules, None, arm, x86)
    yield read(compare_rules, ARM, arm)
    yield read(copy_rules, None, arm, x86)
    yield read(commit_rules, SIR, memory / "commit_ops.rs")
    yield read(partial_rules, SIR, memory / "pass_partial_forward.rs")
    yield read(forwarding_rules, SIR, memory / "pass_store_load_forwarding.rs", passes / "analysis/sir_analysis.rs")
    yield read(alias_rules, SIR, passes / "analysis/shared.rs", memory / "pass_store_load_forwarding.rs")
    yield read(logic_rules, None, crates / "celox-sir/src/interp.rs", sir,
               arm.parent / "isel/four_state.rs", x86.parent / "isel/four_state.rs")
    yield read(working_rules, SIR, passes / "analysis/dead_working_stores.rs")
    yield read(memory_rules, SIR, memory)
    yield read(store_rules, None, memory / "pass_dead_store_elimination.rs", crates / "celox-sir/src/effects.rs")
    yield read(round_rules, SIR, memory / "pass_eliminate_working_round_trip.rs")
    yield read(outcome_rules, SIR, passes / "control_flow/pass_phi_outcome_compression.rs")
    yield read(segment_rules, SIR, memory / "commit_ops.rs")
    yield read(process_rules, SIR, passes.parent / "pipeline/builder.rs", sir)
    yield read(hoist_rules, SIR, passes / "analysis/shared.rs")
    yield read(builder_rules, SIR, passes.parent / "pipeline/builder.rs")
    yield read(block_rules, SIR, memory / "block_opt.rs", passes / "control_flow/pass_optimize_blocks.rs")
    yield read(split_rules, SIR, memory / "pass_split_coalesced_stores.rs")
    yield read(x86_shift_rules, X86, x86.with_suffix("") / "algebraic.rs")
    yield read(indexed_rules, SIR, passes / "dataflow/pass_indexed_store_recovery.rs")
    yield read(fan_rules, SIR, passes / "control_flow/pass_guarded_region_sinking/same_predicate.rs", passes / "control_flow/pass_sparse_case_dispatch.rs")
    yield read(count_rules, SIR, passes / "dataflow/pass_loop_idiom.rs")
    yield read(array_search_rules, SIR, passes / "dataflow/pass_masked_array_any.rs")
    yield read(circular_rules, SIR, passes / "dataflow/pass_circular_priority/recognize_loops.rs",
               passes / "dataflow/pass_circular_priority/apply.rs")
    yield read(x86_dedup_rules, X86, x86.with_suffix("") / "constants.rs")


    yield read(x86_bound_rules, X86, x86)
    yield read(cofactor_rules, SIR, passes / "control_flow/pass_guarded_region_sinking.rs", passes / "control_flow/pass_guarded_region_sinking/same_predicate.rs")


    yield read(x86_frame_rules, X86, x86, x86.with_name("function_unit.rs"), x86.with_name("emit") / "operands.rs")


    yield read(sir_sparse_rules, SIR, passes.parent / "pipeline/runner.rs", passes.parent / "pipeline.rs")
    yield read(sir_runner_rules, SIR, passes.parent / "pipeline/runner.rs")
    yield read(sir_cache_rules, SIR, passes.parent / "pipeline/cache.rs")
    yield read(sir_pending_rules, SIR, passes / "memory/commit_ops.rs")
    yield read(sir_unified_rules, SIR, passes.parent / "pipeline/runner.rs", passes / "memory/pass_commit_sinking.rs", passes / "memory/pass_inline_commit_forwarding.rs")
    yield read(sir_hazard_rules, SIR, passes / "memory/commit_ops.rs")
    yield read(sir_endpoint_rules, SIR, passes / "memory/commit_ops.rs")
    yield read(sir_hazard_range_rules, SIR, passes / "memory/commit_ops.rs")
    yield read(sir_event_merge_rules, "celox-sir", crates / "celox-sir/src/transform.rs")
    yield read(sir_lane_rules, SIR, passes.parent / "pipeline/parallel.rs")
    yield read(sir_parallel_rules, SIR, passes.parent / "pipeline/parallel.rs")
    yield read(sir_call_rules, "celox-sir", crates / "celox-sir/src/effects.rs", crates / "celox-sir/src/lib.rs")
    yield read(sir_parallel_edit_rules, SIR, passes.parent / "pipeline/parallel.rs")
    yield read(sir_undefined_rules, SIR, passes / "memory/commit_ops.rs")
    yield read(sir_working_rules, SIR, passes / "memory/pass_eliminate_working_round_trip.rs")
    yield read(sir_register_rules, "celox-sir", crates / "celox-sir/src/transform.rs", crates / "celox-sir/src/effects.rs", crates / "celox-sir/src/lib.rs")

    yield read(sir_scatter_rules, SIR, passes / "dataflow/pass_packed_scatter_store.rs")
    yield read(sir_peel_rules, SIR, passes / "dataflow/pass_packed_scatter_store.rs")
    yield read(sir_scatter_build_rules, SIR, passes / "dataflow/pass_packed_scatter_store.rs")
    yield read(sir_exact_rules, SIR, passes / "analysis/exact_value.rs")
    yield read(sir_selector_rules, SIR, passes / "dataflow/pass_packed_scatter_store.rs")
    yield read(sir_low_slice_rules, SIR, passes / "dataflow/pass_packed_scatter_store.rs")
    yield read(sir_scatter_plan_rules, SIR, passes / "dataflow/pass_packed_scatter_store.rs")
    yield read(sir_scatter_apply_rules, SIR, passes / "dataflow/pass_packed_scatter_store.rs")
    yield read(sir_scatter_prune_rules, SIR, passes / "dataflow/pass_packed_scatter_store.rs")
    yield read(sir_scatter_driver_rules, SIR, passes / "dataflow/pass_packed_scatter_store.rs")
    yield read(sir_late_lanes_rules, SIR, passes.parent / "pipeline/parallel.rs")
    yield read(sir_pass_calls_rules, SIR, passes.parent / "pipeline/pass_manager.rs", passes)
    yield read(sir_late_updates_rules, SIR, passes.parent / "pipeline/late.rs")
    yield read(sir_late_join_rules, SIR, passes / "control_flow/pass_branchify_mux.rs", passes / "control_flow/pass_branchify_mux/controlled_joins.rs")


    yield read(sir_layout_alias_rules, "celox-state-layout", crates / "celox-state-layout/src/lib.rs")


def from_source(root: Path) -> str:
    return "".join(_parts(root))


def project(mir, *, originals=None):
    return "".join(_parts(Path(), mir, originals))
