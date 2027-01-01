import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from check import HERE, ROOT, MODULES, MUTATIONS, check_axioms, check_negative, negative_source, imports, mutants, mutations, proofs
from project_rules import PROJECTED_IMPORTS, OriginalRules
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


class ProjectionTests(unittest.TestCase):
    def test_changed_crates_are_always_reread(self):
        calls = []

        class Reader:
            @staticmethod
            def from_mir(text):
                if isinstance(text, dict):
                    text = text["a"] + text["b"]
                calls.append(text)
                return text.upper()

            @staticmethod
            def emit(rule):
                return f"[{rule}]"

        dumps = {"a": "first", "b": "second"}
        rules = OriginalRules(dumps)
        pristine = dict(dumps)
        dumps["a"] = "mutated"
        for _ in range(2):
            self.assertEqual(rules.read(Reader, "a", pristine), "[FIRST]")
            self.assertEqual(rules.read(Reader, "b", dumps), "[SECOND]")
            self.assertEqual(rules.read(Reader, "a", dumps), "[MUTATED]")
            self.assertEqual(rules.read(Reader, None, dumps), "[MUTATEDSECOND]")
        self.assertEqual(calls, ["first", "second", "mutated", "mutatedsecond", "mutated", "mutatedsecond"])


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

    @patch("check.ProcessPoolExecutor", ThreadPoolExecutor)
    def test_failed_worker_rejects_the_run(self):
        def edits(out, mir, start, step):
            if start == 1:
                yield Path("Mutant1.lean"), "guard1", "input.rs"

        with patch("check.mutants", edits), patch("check.check", side_effect=SystemExit("bad guard")):
            with self.assertRaisesRegex(SystemExit, "bad guard"):
                mutations(None, None, None, 2)

    def test_workers_cover_every_mutation_once(self):
        path = "celox-sir/src/lib.rs"
        record = ("thm", path, "old", "new", "rule", "old", "new")
        with (
            TemporaryDirectory() as directory,
            patch("check.MUTATIONS", [record] * 5),
            patch("check.ROOT", Path(directory)),
            patch("check.body", return_value="old"),
            patch("check.project", side_effect=lambda mir, *, originals: mir["celox-sir"]),
            patch("check.from_source", side_effect=lambda p: (p / "crates" / path).read_text()),
            patch("check.negative_source", side_effect=lambda original, mutated: mutated),
        ):
            out = Path(directory)
            (out / "Projected.lean").write_text("old")
            for file in (path, "celox-backend-arm64/src/mir.rs", "celox-backend-x86/src/backend/native/mir.rs"):
                source = out / "crates" / file
                source.parent.mkdir(parents=True, exist_ok=True)
                source.write_text("old")
            workers = [mutants(out, {"celox-sir": "old"}, i, 2) for i in range(2)]
            first = next(workers[0])
            second = next(workers[1])
            names = []
            for source, _, _ in [first, second, *workers[0], *workers[1]]:
                self.assertEqual(source.read_text(), "new")
                names.append(source.name)
            self.assertCountEqual(names, [f"Mutant{i}.lean" for i in range(5)])
            for worker in ("worker0", "worker1"):
                self.assertEqual((out / worker / "crates" / path).read_text(), "old")

    @patch("check.ProcessPoolExecutor", ThreadPoolExecutor)
    def test_incomplete_worker_rejects_the_run(self):
        with patch("check.check_shard", return_value=0):
            with self.assertRaisesRegex(SystemExit, "Checked 0 of"):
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
