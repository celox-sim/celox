"""Check the optimizer theorems and their correspondence with Rust rewrite arms."""

import argparse
import os
import re
import subprocess
import tempfile
from pathlib import Path

from project_rules import project

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
MODULES = {
    "Program": ["program_sound"],
    "SirMux": ["foldMux_sound"],
    "SirParity": ["xor_chain_sound"],
    "SirExtract": ["extract_sound"],
    "SirPipeline": ["pipeline_sound"],
    "MirIdentity": ["identities_sound", "mov32_required"],
    "MirDce": ["mark_least", "mark_sound", "dce_sound", "dce_fixed"],
    "MirPipeline": ["pipeline_sound"],
    "Projected": ["arm64_eq", "x86_eq", "mux_eq", "extract_guard", "parity_guard"],
}
ALLOWED = {"propext", "Classical.choice", "Quot.sound"}

# These edits must reach Lean successfully and fail a correspondence proof.
MUTATIONS = [
    (
        "celox-backend-arm64/src/mir_opt.rs",
        "Some(MInst::Mov32 { dst, src })",
        "Some(MInst::Mov { dst, src })",
    ),
    (
        "celox-backend-x86/src/backend/native/mir_opt/algebraic.rs",
        "if *imm == u64::MAX {",
        "if *imm == 1 {",
    ),
    (
        "celox-sir-opt/src/optimizer/passes/dataflow/pass_bit_extract_peephole.rs",
        "ty.width() < w.min(result_width)",
        "ty.width() > w.min(result_width)",
    ),
    (
        "celox-sir-opt/src/optimizer/passes/dataflow/pass_xor_chain_folding.rs",
        "mask.count_ones() != bits.len() as u64",
        "mask.count_ones() == bits.len() as u64",
    ),
    (
        "celox-sir-opt/src/optimizer/passes/control_flow/pass_control_flow_simplify.rs",
        "if then_value == else_value {",
        "if then_value != else_value {",
    ),
]


def check(lean, out, source, negative=False):
    result = subprocess.run(
        [
            lean, "-DwarningAsError=true", "-R", source.parent,
            "-o", out / source.with_suffix(".olean").name, source,
        ],
        env={**os.environ, "LEAN_PATH": str(out)},
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        timeout=120,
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


def mutations(lean, out):
    for file, _, _ in MUTATIONS:
        path = out / "crates" / file
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text((ROOT / "crates" / file).read_text())

    for file, old, new in MUTATIONS:
        path = out / "crates" / file
        text = path.read_text()
        if text.count(old) != 1:
            raise SystemExit(f"Expected one mutation site in {file}")
        path.write_text(text.replace(old, new))
        source = out / "Mutant.lean"
        source.write_text(project(out))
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
        projected.write_text(project(ROOT))
        for module in MODULES:
            source = projected if module == "Projected" else HERE / f"{module}.lean"
            check(args.lean, out, source)
        mutations(args.lean, out)


if __name__ == "__main__":
    main()
