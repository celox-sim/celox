"""Check the optimizer theorems and their correspondence with Rust rewrite arms."""

import argparse
import os
import re
import subprocess
import tempfile
from pathlib import Path

from project_rules import from_source, project
from typed_rules import body, compile_mir

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
MODULES = {
    "X86Zero": ["self_test", "dword_result", "preserve_zero", "narrow_counterexample"],
    "Program": ["program_sound"],
    "SirMux": ["foldMux_sound"],
    "SirParity": ["xor_chain_sound"],
    "SirExtract": ["extract_sound"],
    "SirPipeline": ["pipeline_sound"],
    "SirTrace": [
        "eval_complete",
        "eval_sound",
        "finished_unique",
        "simulation_sound",
        "divergence_iff",
        "silent",
    ],
    "SirExecution": ["load_store"],
    "SirExamples": ["two_state_imm", "loaded_word", "loop_diverges", "rejects_bad_mux"],
    "SvSpec": ["two_idempotent"],
    "SvValues": ["decode_encode", "encode_decode", "canonical_sound", "immediate_sound", "resize_sound"],
    "SvOperators": [
        "truth_sound",
        "conditional_sound",
        "direct_mux_iff",
        "shared_z_counterexample",
        "xor_sound",
        "parity_sound",
        "field_sound",
    ],
    "X86Predicate": [
        "low_byte_sound", "movzx_sound", "full_test_counterexample",
        "clean_setcc", "masked_byte", "extended_byte",
    ],
    "MirIdentity": ["identities_sound", "mov32_required"],
    "MirDce": ["mark_least", "mark_sound", "dce_sound", "dce_fixed"],
    "MirPipeline": ["pipeline_sound"],
    "Projected": ["arm64_eq", "x86_eq", "mux_eq", "extract_guard", "parity_guard"],
    # Imports the generated rules, so this follows Projected.
    "SirEquivalence": [
        "projected_parity",
        "valid_optimize",
        "bypass_empty_jump",
        "optimizer_correct",
        "divergence",
        "equivalent_of_simulations",
    ],
    "SvNBA": ["swap", "last_write"],
    "SirXorScan": [
        "traced", "tree", "sound", "replays", "all_inputs", "with_facts",
        "repeated", "mixed_sources", "budget",
    ],
    "SvLowerNBA": [
        "view_memory",
        "source_to_optimized",
        "shared_z_observable",
        "normalize_sound",
        "capture_sound",
        "publish_sound",
        "slot_sound",
        "valid_program",
        "optimized_slot",
    ],
}
ALLOWED = {"propext", "Classical.choice", "Quot.sound"}

# These edits must reach Lean successfully and fail a correspondence proof.
MUTATIONS = [
    (
        "celox-backend-arm64/src/mir_opt.rs",
        "Some(MInst::Mov32 { dst, src })",
        "Some(MInst::Mov { dst, src })",
        "canonicalize_identity_operations",
        r"mir::MInst::Mov32 ",
        "mir::MInst::Mov ",
    ),
    (
        "celox-backend-x86/src/backend/native/mir_opt/algebraic.rs",
        "if *imm == u64::MAX {",
        "if *imm == 1 {",
        "algebraic::algebraic_simplify",
        r"Eq\(move (_\d+), const core::num::<impl u64>::MAX\)",
        r"Eq(move \1, const 1_u64)",
    ),
    (
        "celox-sir-opt/src/optimizer/passes/dataflow/pass_bit_extract_peephole.rs",
        "ty.width() < w.min(result_width)",
        "ty.width() > w.min(result_width)",
        "optimize_bit_extracts::{closure#1}",
        "_0 = Lt",
        "_0 = Gt",
    ),
    (
        "celox-sir-opt/src/optimizer/passes/dataflow/pass_xor_chain_folding.rs",
        "mask.count_ones() != bits.len() as u64",
        "mask.count_ones() == bits.len() as u64",
        "fold_xor_chains",
        r"(as u64 \(IntToInt\);\s+_\d+ = )Ne",
        r"\1Eq",
    ),
    (
        "celox-sir-opt/src/optimizer/passes/control_flow/pass_control_flow_simplify.rs",
        "if then_value == else_value {",
        "if then_value != else_value {",
        "apply_sccp_rewrites::{closure#3}",
        "PartialEq>::eq",
        "PartialEq>::ne",
    ),
]


def check(lean, out, source, negative=False):
    result = subprocess.run(
        [
            lean,
            "-DwarningAsError=true",
            "-R",
            source.parent,
            "-o",
            out / source.with_suffix(".olean").name,
            source,
        ],
        env={**os.environ, "LEAN_PATH": str(out)},
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        timeout=120,
        check=False,
    )
    if negative:
        if result.returncode != 1 or not re.search(
            r"error: (unsolved goals|Tactic .rfl. failed|omega could not prove the goal)",
            result.stdout,
        ):
            raise SystemExit(f"Expected an equality proof failure in {source}\n{result.stdout}")
        return

    print(result.stdout, end="", flush=True)
    result.check_returncode()
    check_axioms(source, result.stdout)


def check_axioms(source, output):
    reports = re.findall(
        r"^'([^'\n]+)' (?:does not depend on any axioms|depends on axioms: \[([^\]]*)\])$",
        output,
        re.MULTILINE,
    )
    if {name.split(".")[-1] for name, _ in reports} != set(MODULES[source.stem]):
        raise SystemExit(f"Missing or unexpected axiom report for {source}")
    for name, axioms in reports:
        dependencies = {a.strip() for a in axioms.split(",")} if axioms else set()
        if extra := dependencies - ALLOWED:
            raise SystemExit(f"{name} uses unapproved axioms {extra}")


def mutations(lean, out, mir):
    for file, *_ in MUTATIONS:
        path = out / "crates" / file
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text((ROOT / "crates" / file).read_text())

    for file, old, new, function, pattern, replacement in MUTATIONS:
        path = out / "crates" / file
        text = path.read_text()
        if text.count(old) != 1:
            raise SystemExit(f"Expected one mutation site in {file}")
        path.write_text(text.replace(old, new))
        # Make the equivalent edit in the compiler output, scoped to one
        # function. The two readers must agree even on the incorrect rule.
        crate = file.split("/")[0]
        original = body(mir[crate], function)
        changed, count = re.subn(pattern, replacement, original)
        if count != 1:
            raise SystemExit(f"Expected one MIR mutation site in {function}, got {count}")
        mutant = project({**mir, crate: mir[crate].replace(original, changed)})
        if mutant != from_source(out):
            raise SystemExit(f"Rust source and rustc MIR mutations disagree in {file}")
        source = out / "Mutant.lean"
        source.write_text(mutant)
        check(lean, out, source, negative=True)
        print(f"Rejected mutation in {file}")
        path.write_text(text)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lean", default="lean")
    args = parser.parse_args()
    work = ROOT / "work"
    work.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=work) as directory:
        out = Path(directory)
        projected = out / "Projected.lean"
        mir = compile_mir(ROOT, out)
        generated = project(mir)
        projected.write_text(generated)
        for module in MODULES:
            source = projected if module == "Projected" else HERE / f"{module}.lean"
            check(args.lean, out, source)
        if generated != from_source(ROOT):
            raise SystemExit("Rust source and rustc MIR projections disagree")
        mutations(args.lean, out, mir)


if __name__ == "__main__":
    main()
