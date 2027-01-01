import unittest
from pathlib import Path

from check import HERE, ROOT, MODULES, MUTATIONS, check_axioms, check_negative, negative_source, imports, mutations, proofs
from project_rules import PROJECTED_IMPORTS
from tempfile import TemporaryDirectory
from unittest.mock import patch


class AxiomReportTests(unittest.TestCase):
    source = Path("MirIdentity.lean")
    listed = "'Optimizer.Mir.identities_sound' depends on axioms: [propext, Quot.sound]\n"
    empty = "'Optimizer.Mir.mov32_required' does not depend on any axioms\n"

    def test_mixed_reports(self):
        check_axioms(self.source, self.listed + self.empty)

    def test_missing_report(self):
        with self.assertRaisesRegex(SystemExit, "Missing or unexpected"):
            check_axioms(self.source, self.listed)

    def test_unapproved_axiom(self):
        with self.assertRaisesRegex(SystemExit, "sorryAx"):
            check_axioms(self.source, self.listed.replace("propext", "sorryAx") + self.empty)

    def test_duplicate_report(self):
        with self.assertRaisesRegex(SystemExit, "Missing or unexpected"):
            check_axioms(self.source, self.listed * 2 + self.empty)


class MutationTests(unittest.TestCase):
    failure = "Mutant.lean:10:11: error: unsolved goals\n"
    report = "'Optimizer.Projected.fuse_values' depends on axioms: [propext, sorryAx]\n"

    def test_changed_sections_and_dependencies(self):
        def part(name, body):
            return f"namespace Optimizer.Projected\ndef {name} := {body}\nend Optimizer.Projected\n"
        header = "import Std\n"
        prior = part("bits", "1") + part("value", "bits")
        target = part("rule", "value + 1")
        changed = part("rule", "value + 2")
        original = header + prior + part("other", "bits") + target + part("tail", "rule")
        self.assertEqual(negative_source(original, original.replace(target, changed)), header + prior + changed)
        with self.assertRaisesRegex(SystemExit, "no effect"):
            negative_source(original, original)
        with self.assertRaisesRegex(SystemExit, "structure"):
            negative_source(original, original + part("added", "value"))

    def test_scope_of_projection_dependencies(self):
        def part(ns, name, body):
            return f"namespace Optimizer.{ns}\ndef {name} := {body}\nend Optimizer.{ns}\n"

        header = "import Std\n"
        parent = part("Projected", "source", "1")
        nested = part("Projected.Decision", "arg", "source")
        sibling = part("Projected.Elsewhere", "read", "0")
        other = part("Projected.Other", "arg", "read")
        target = part("Projected.Decision.Case", "value", "arg + Elsewhere.read + 1")
        changed = target.replace("+ 1", "+ 2")
        original = header + parent + nested + sibling + other + target
        self.assertEqual(
            negative_source(original, original.replace(target, changed)),
            header + parent + nested + sibling + changed,
        )
        opened = "open Elsewhere (read)\n"
        target = target.replace("def value", opened + "def value").replace("Elsewhere.read", "read")
        changed = target.replace("+ 1", "+ 2")
        original = header + parent + nested + sibling + other + target
        self.assertEqual(
            negative_source(original, original.replace(target, changed)),
            header + parent + nested + sibling + changed,
        )

    def test_exact_failure(self):
        check_negative("fuse_values", 1, self.failure + self.report)

    def test_wrong_reason_is_not_evidence(self):
        wrong = self.report.replace("fuse_values", "branch_uses")
        syntax = "Mutant.lean:5:2: error: unexpected token\n"
        for code, output in [
            (0, self.failure + self.report),
            (1, self.failure),
            (1, self.failure + wrong),
            (1, self.failure + self.report + wrong),
            (1, syntax + self.report),
            (1, syntax + self.failure + self.report),
        ]:
            with self.subTest(output=output), self.assertRaisesRegex(SystemExit, "fuse_values"):
                check_negative("fuse_values", code, output)

    def test_imports_precede_consumers(self):
        loaded = set()
        for module in MODULES:
            if module == "Projected":
                required = set(PROJECTED_IMPORTS)
            else:
                required = imports((HERE / f"{module}.lean").read_text())
            with self.subTest(module=module):
                self.assertFalse(required - loaded)
            loaded.add(module)

    def test_jobs_wait_for_checked_imports(self):
        sources = {"Left": "", "Right": "", "Projected": "import Left\nimport Right\n",
                   "Root": "import Projected\n"}
        done = set()

        def checked(lean, out, source):
            self.assertFalse(imports(source.read_text()) - done)
            done.add(source.stem)

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name, body in sources.items():
                (root / f"{name}.lean").write_text(body)
            with patch("check.HERE", root), patch("check.MODULES", sources), patch("check.check", checked):
                proofs(None, root, root / "Projected.lean", 2)
                self.assertEqual(done, set(sources))
                (root / "Projected.lean").write_text("import Missing\n")
                with self.assertRaisesRegex(SystemExit, "Unregistered"):
                    proofs(None, root, root / "Projected.lean", 2)

    def test_failed_worker_rejects_the_run(self):
        edits = [(Path(f"Mutant{i}.lean"), f"guard{i}", "input.rs") for i in range(3)]
        with patch("check.mutants", return_value=edits), patch("check.check", side_effect=SystemExit("bad guard")):
            with self.assertRaisesRegex(SystemExit, "bad guard"):
                mutations(None, None, None, 2)

    def test_source_mutations_have_one_site(self):
        # A second occurrence in another pass must not change the
        # mutation under test. Catch it before compiling any Lean files.
        files = {file for _, file, *_ in MUTATIONS}
        sources = {file: (ROOT / "crates" / file).read_text() for file in files}
        for theorem, file, before, after, *_ in MUTATIONS:
            with self.subTest(theorem=theorem, file=file, site=before):
                self.assertNotEqual(before, after)
                self.assertEqual(sources[file].count(before), 1)

    def test_all_proofs_are_checked(self):
        self.assertEqual(set(MODULES), {"Projected", *(path.stem for path in HERE.glob("*.lean"))})
        for name, *_ in MUTATIONS:
            self.assertIn(name, MODULES["Projected"])


if __name__ == "__main__":
    unittest.main()
