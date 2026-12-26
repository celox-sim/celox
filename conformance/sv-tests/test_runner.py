"""Contract checks against the actual pinned tools/runner (SV_TESTS_ROOT)."""

import csv
import importlib.util
import json
import shutil
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import update_revision

SPEC = importlib.util.spec_from_file_location("sv_tests_run", Path(__file__).with_name("run.py"))
runner = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(runner)


class AggregateTests(unittest.TestCase):
    def test_reads_official_verdict_instead_of_driver_exit_code(self):
        self.assertEqual(runner.official_verdict("INFO    | PASS: celox/a.sv\n", "rc: 1\n", "a.sv"), "pass")
        self.assertEqual(runner.official_verdict("WARNING | FAIL: celox/a.sv\n", "rc: 0\n", "a.sv"), "fail")
        self.assertEqual(runner.official_verdict("INFO     | Skipping celox/a.sv\n", "", "a.sv"), "skip")
        for stderr, log in [("", "rc: 0\n"), ("INFO | PASS: celox/a.sv\n", ""),
                            ("INFO | PASS: celox/a.sv\nINFO | PASS: celox/a.sv\n", "rc: 0\n")]:
            with self.assertRaises(ValueError):
                runner.official_verdict(stderr, log, "a.sv")

    def test_dashboard_summary_excludes_skips_and_counts_tags_without_double_counting_cases(self):
        rows = [
            {"group": "main", "state_mode": "2state", "mode": "simulation", "result": "pass", "tags": "a b a"},
            {"group": "main", "state_mode": "2state", "mode": "elaboration", "result": "fail", "tags": "b"},
            {"group": "main", "state_mode": "2state", "mode": "", "result": "skip", "tags": "c"},
            {"group": "main", "state_mode": "4state", "mode": "simulation", "result": "pass", "tags": "a"},
            {"group": "cores", "state_mode": "2state", "mode": "elaboration", "result": "fail", "tags": "core"},
        ]
        summary = runner.summarize(rows)
        main = summary["main"]["2state"]
        self.assertEqual((main["passed"], main["executed"], main["skipped"]), (1, 2, 1))
        self.assertEqual(main["pass_percent"], 50)
        self.assertEqual(main["skipped_by_tag"], {"c": 1})
        self.assertEqual((main["tags_passed"], main["tags_tested"]), (1, 2))
        self.assertEqual(main["by_tag"], {"a": {"passed": 1, "executed": 1},
                                         "b": {"passed": 1, "executed": 2}})
        self.assertEqual(summary["main"]["4state"]["pass_percent"], 100)
        self.assertEqual(summary["cores"]["2state"]["pass_percent"], 0)
        expanded = runner.summarize(rows, {"meta": {"a", "b"}, "chained": {"meta"}})["main"]["2state"]
        self.assertEqual(expanded["tags_tested"], 4)
        self.assertEqual(expanded["by_tag"]["meta"], {"passed": 1, "executed": 2})
        self.assertEqual(expanded["by_tag"]["chained"], {"passed": 1, "executed": 2})

    def test_reads_upstream_meta_tags_and_rejects_malformed_entries(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "meta-tags.conf"
            path.write_text("# comment\nmeta\ta b\nchained\tmeta\thttps://example.com\n")
            self.assertEqual(runner.read_meta_tags(path), {"meta": {"a", "b"}, "chained": {"meta"}})
            path.write_text("meta without a tab\n")
            with self.assertRaises(ValueError):
                runner.read_meta_tags(path)


    def test_group_selection_uses_upstream_reporting_annotation(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "case.sv"
            path.write_text("/*\n:results_group: imported\n*/\nmodule t; endmodule")
            self.assertEqual(runner.case_group(path), "imported")
            path.write_text("module t; endmodule")
            self.assertEqual(runner.case_group(path), "main")

    def test_jobs_require_a_positive_integer(self):
        self.assertEqual(runner.positive_int("4"), 4)
        for value in ("0", "-1", "invalid"):
            with self.assertRaises((ValueError, runner.argparse.ArgumentTypeError)):
                runner.positive_int(value)

    def test_expected_schema_and_duplicates(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "expected.tsv"
            results = {("a.sv", "2state"): "pass", ("a.sv", "4state"): "skip"}
            runner.write_expected(path, results)
            self.assertEqual(runner.read_expected(path), results)
            path.write_text(path.read_text() + "a.sv\t2state\tpass\n")
            with self.assertRaises(ValueError):
                runner.read_expected(path)
            path.write_text("test\tstate_mode\tresult\na.sv\t2state\tno_top\n")
            with self.assertRaises(ValueError):
                runner.read_expected(path)


@unittest.skipUnless(os.environ.get("SV_TESTS_ROOT"), "set SV_TESTS_ROOT to the pinned checkout")
class OfficialRunnerTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name) / "sv-tests"
        self.root.mkdir()
        self.tests = self.root / "tests"
        self.tests.mkdir()
        (self.root / "conf/runners").mkdir(parents=True)
        (self.root / "conf/runners/libs.json").write_text("{}")
        (self.root / "conf/meta-tags.conf").write_text("# no meta-tags in fixtures\n")
        (self.root / "tools").symlink_to(Path(os.environ["SV_TESTS_ROOT"]).resolve() / "tools", target_is_directory=True)
        self.driver = self.root / "driver"
        self.driver.write_text('''#!/usr/bin/env python3
import json, pathlib, sys, time
print("ARGS: " + json.dumps(sys.argv[1:]))
print("CWD: " + str(pathlib.Path.cwd()))
source = pathlib.Path(sys.argv[-1]).read_text()
code = 0
for line in source.splitlines():
    if line.startswith("// OUTPUT: "): print(line[len("// OUTPUT: "):])
    if line.startswith("// EXIT: "): code = int(line[len("// EXIT: "):])
    if line.startswith("// SLEEP"): time.sleep(3)
sys.exit(code)
''')
        self.driver.chmod(0o755)
        self.out = Path(self.temp.name) / "out"

    def case(self, metadata="", body="", mode="2state", path="fixture.sv"):
        (self.tests / path).parent.mkdir(parents=True, exist_ok=True)
        (self.tests / path).write_text(f"/*\n:tags: fixture\n:description: fixture\n{metadata}*/\n{body}\n")
        return runner.run_case(self.root, self.driver, self.out, path, mode)

    def test_revision_update_measures_only_new_rows_and_drops_deleted_cases(self):
        path = self.root / "expected.tsv"
        runner.write_expected(path, {("kept.sv", "2state"): "fail", ("kept.sv", "4state"): "skip",
                                     ("removed.sv", "2state"): "pass"})
        (self.tests / "kept.sv").write_text("/*\n:tags: fixture\n:description: kept\n*/\n")
        (self.tests / "new.sv").write_text("/*\n:tags: fixture\n:description: new\n*/\n")
        with patch.object(update_revision, "HERE", self.root):
            update_revision.update_expectations(self.root, self.driver, self.out)
            before = path.read_bytes()
            update_revision.update_expectations(self.root, None, self.out)
        self.assertEqual(path.read_bytes(), before)
        self.assertEqual(runner.read_expected(path), {
            ("kept.sv", "2state"): "fail", ("kept.sv", "4state"): "skip",
            ("new.sv", "2state"): "pass", ("new.sv", "4state"): "pass",
        })
        self.assertFalse((self.out / "2state" / "kept.sv").exists())

    def test_official_metadata_defaults_priority_negative_and_assertions(self):
        self.assertEqual(self.case()["mode"], "elaboration")
        self.assertEqual(self.case(":type: parsing elaboration\n")["mode"], "elaboration")
        self.assertEqual(self.case(":type: elaboration simulation\n", "// OUTPUT: :assert: 1 == 1")["result"], "pass")
        row = self.case(":type: simulation\n", "// OUTPUT: :assert: 1 == 2")
        self.assertEqual((row["result"], row["failure_category"]), ("fail", "assertion_failure"))
        row = self.case(":should_fail_because: invalid\n")
        self.assertEqual((row["result"], row["failure_category"]), ("fail", "unexpected_success"))
        row = self.case(":should_fail_because: invalid\n", "// OUTPUT: unsupported_simulator_parser\n// EXIT: 1")
        self.assertEqual((row["result"], row["diagnostic"]), ("pass", "unsupported_construct"))
        row = self.case(":type: simulation\n:should_fail_because: invalid\n", "// EXIT: 1")
        self.assertEqual((row["result"], row["rc"]), ("pass", "1"))
        self.assertEqual(self.case(":type: simulation\n:should_fail_because: invalid\n", "// EXIT: 1\n// OUTPUT: :assert: False")["result"], "fail")
        self.assertEqual(self.case(":should_fail_because: invalid\n", "// EXIT: 126")["result"], "fail")

    def test_official_skips_and_no_module_is_not_preemptively_skipped(self):
        row = self.case(":type: parsing\n")
        self.assertEqual((row["mode"], row["result"]), ("parsing", "pass"))
        self.assertEqual(self.case(":type: parsing\n:should_fail_because: syntax\n", "// EXIT: 1")["result"], "pass")
        row = self.case(":type: preprocessing\n")
        self.assertEqual((row["mode"], row["result"]), ("preprocessing", "pass"))
        self.assertEqual(self.case(":type: preprocessing\n", "// EXIT: 1")["result"], "fail")
        self.assertEqual(self.case(":type: preprocessing\n:should_fail_because: invalid\n", "// EXIT: 1")["result"], "pass")
        self.assertEqual(self.case(":compatible-runners: other\n")["result"], "skip")
        row = self.case(":compatible-runners: other\n:results_group: imported\n")
        self.assertEqual((row["result"], row["group"]), ("skip", "imported"))
        row = self.case(":compatible-runners: other\n:defines: \n:tags: core-fixture\n:results_group: cores\n")
        self.assertEqual((row["result"], row["tags"], row["group"]), ("skip", "core-fixture", "cores"))
        # The source has no module. Its diagnostic still reaches official judgement.
        row = self.case(body="// OUTPUT: no module diagnostic\n// EXIT: 1")
        self.assertEqual((row["result"], row["rc"]), ("fail", "1"))
        self.assertIn("no module diagnostic", Path(row["log"]).read_text())

    def test_restricted_core_elaboration(self):
        path = "generated/fusesoc/ibex-sim.sv"
        metadata = ":compatible-runners: verilator slang\n:results_group: cores\n"
        modes = ":type: parsing elaboration simulation_without_run\n"
        row = self.case(metadata + modes, path=path)
        self.assertEqual((row["mode"], row["result"], row["rc"]), ("elaboration", "pass", "0"))
        row = self.case(metadata + modes, "// EXIT: 1", "4state", path)
        self.assertEqual((row["mode"], row["result"], row["rc"]), ("elaboration", "fail", "1"))
        self.assertEqual(self.case(metadata + ":type: parsing\n", path=path)["result"], "skip")
        self.assertEqual(self.case(metadata.replace("cores", "imported") + modes, path=path)["result"], "skip")
        # If upstream registers Celox, its normal mode priority applies.
        row = self.case(metadata.replace("slang", "celox") + ":type: elaboration simulation\n", path=path)
        self.assertEqual(row["mode"], "simulation")

    def test_files_defines_includes_top_state_and_library_injection(self):
        (self.tests / "headers").mkdir()
        (self.tests / "extra.sv").write_text("module extra; endmodule")
        (self.root / "third_party/lib").mkdir(parents=True)
        (self.root / "third_party/lib/pkg.sv").write_text("package pkg; endpackage")
        (self.root / "conf/runners/libs.json").write_text(json.dumps({
            "fixture": {"files": ["lib/pkg.sv"], "incdirs": ["lib"]},
        }))
        row = self.case(":files: tests/extra.sv\n:incdirs: headers\n:defines: FLAG VALUE=42\n:top_module: extra\n", mode="4state")
        log = Path(row["log"]).read_text()
        args = json.loads(next(line[len("ARGS: "):] for line in log.splitlines() if line.startswith("ARGS: ")))
        self.assertEqual(args[:6], ["--mode", "elaboration", "--state-mode", "4state", "--top", "extra"])
        self.assertIn("VALUE=42", args)
        self.assertIn(str(self.tests / "headers"), args)
        self.assertIn(str(self.root / "third_party/lib"), args)
        self.assertEqual(args[-3:], ["--", str(self.root / "third_party/lib/pkg.sv"), str(self.tests / "extra.sv")])

    def test_ivtest_simulations_get_private_runtime_files(self):
        ivtest = self.root / "third_party/tools/icarus/ivtest"
        (ivtest / "ivltests").mkdir(parents=True)
        (ivtest / "contrib").mkdir()
        source = ivtest / "ivltests/memory.hex"
        source.write_text("a5")
        (ivtest / "contrib/program.ROM").write_bytes(b"program")
        self.driver.write_text("""#!/usr/bin/env python3
from pathlib import Path
data = Path('ivltests/memory.hex')
assert data.read_text() == 'a5'
assert Path('contrib/program.ROM').read_bytes() == b'program'
data.write_text('changed during simulation')
Path('work/wave.vcd').touch()
Path('log/results').touch()
""")
        for mode in ("2state", "4state"):
            row = self.case(":tags: ivtest\n:results_group: imported\n:type: simulation\n", mode=mode)
            self.assertEqual(row["result"], "pass", Path(row["log"]).read_text())
        self.assertEqual(source.read_text(), "a5")

    def test_ivtest_sdf_corner_comes_only_from_matching_list_options(self):
        ivtest = self.root / "third_party/tools/icarus/ivtest"
        (ivtest / "ivltests").mkdir(parents=True)
        (ivtest / "contrib").mkdir()
        source = ivtest / "ivltests/test.max-case.v"
        source.write_text("module test; endmodule")
        name = "example_list_testmaxcase_iv"
        metadata = (f":name: {name}\n:files: {source}\n:tags: ivtest\n"
                    ":results_group: imported\n:type: simulation\n")
        listing = ivtest / "example_list.list"
        (ivtest / "other.list").write_text("test.max-case normal,-Tmax ivltests\n")
        for corner in ("min", "typ", "max", None):
            with self.subTest(corner=corner):
                option = f",-T{corner}" if corner else ""
                listing.write_text(
                    "test.max-case NI,-Tmax ivltests\n"
                    "test.max-case normal,-Tmax contrib\n"
                    "testmaxcase normal,-Tmax ivltests\n"
                    "test.max-case normal,-Tmax ivltests \\\n continued\n"
                    f"test.max-case normal,-gspecify{option} ivltests # -Tmin\n"
                    f"test.max-case normal{option} ivltests gold=golden\n")
                row = self.case(metadata, path=f"generated/ivtest/{name}.sv")
                log = Path(row["log"]).read_text()
                args = json.loads(next(line[6:] for line in log.splitlines() if line.startswith("ARGS: ")))
                corners = [args[i + 1] for i, arg in enumerate(args) if arg == "--sdf-corner"]
                self.assertEqual(corners, [corner] if corner else [])
                self.assertEqual(args[-2:], ["--", str(source)])

    def test_ivtest_missing_or_conflicting_records_are_infrastructure_errors(self):
        ivtest = self.root / "third_party/tools/icarus/ivtest"
        (ivtest / "ivltests").mkdir(parents=True)
        (ivtest / "contrib").mkdir()
        source = ivtest / "ivltests/sample.v"
        source.write_text("// EXIT: 1")
        metadata = (f":name: cases_sample_iv\n:files: {source}\n:tags: ivtest\n"
                    ":results_group: imported\n:type: simulation\n:should_fail_because: negative\n")
        for rows in [
            "sample normal,-Tmax contrib\n",
            "sample normal,-Tmax,-Tmin ivltests\n",
            "sample normal,-Ttyp ivltests\nsample normal ivltests\n",
        ]:
            with self.subTest(rows=rows):
                (ivtest / "cases.list").write_text(rows)
                with self.assertRaisesRegex(ValueError, "infrastructure"):
                    self.case(metadata, path="generated/ivtest/cases_sample_iv.sv")

    def test_extended_file_lists_use_one_ordered_compilation_unit(self):
        first = self.tests / "first.sv"
        first.write_text("`define FEATURE\n")
        for group in ("imported", "cores", "main"):
            with self.subTest(group=group):
                row = self.case(f":files: tests/first.sv tests/fixture.sv\n:results_group: {group}\n")
                log = Path(row["log"]).read_text()
                args = json.loads(next(line[6:] for line in log.splitlines() if line.startswith("ARGS: ")))
                self.assertEqual("--single-unit" in args, group != "main")
                self.assertEqual(args[-3:], ["--", str(first), str(self.tests / "fixture.sv")])

    def test_native_sources_only_reach_simulation_and_each_has_its_own_option(self):
        names = ["stimulus.c", "model.cc", "task.cpp", "driver.cxx", "scope.C"]
        for name in names:
            (self.tests / name).write_text("")
        files = " ".join("tests/" + name for name in names)
        for mode in ("simulation", "elaboration"):
            with self.subTest(mode=mode):
                row = self.case(f":type: {mode}\n:files: {files} tests/fixture.sv\n")
                log = Path(row["log"]).read_text()
                args = json.loads(next(line[6:] for line in log.splitlines() if line.startswith("ARGS: ")))
                self.assertEqual(args[args.index("--"):], ["--", str(self.tests / "fixture.sv")])
                native = [args[i + 1] for i, arg in enumerate(args) if arg == "--dpi-source"]
                expected = [str(self.tests / name) for name in names] if mode == "simulation" else []
                self.assertEqual(native, expected)

    def test_missing_environment_is_not_a_negative_pass(self):
        with self.assertRaisesRegex(ValueError, "infrastructure"):
            self.case(":files: tests/missing.sv\n:should_fail_because: invalid\n")
        (self.root / "conf/runners/libs.json").write_text(json.dumps({
            "uvm": {"files": ["missing.sv"], "incdirs": []},
        }))
        with self.assertRaisesRegex(ValueError, "missing sv-tests library"):
            runner.preflight(self.root, self.driver)

    def test_variants_are_forwarded_separately_only_for_simulation(self):
        for mode in ("simulation", "elaboration"):
            row = self.case(f":type: {mode}\n:simvariants: case=1 case=2\n")
            log = Path(row["log"]).read_text()
            args = json.loads(next(line[6:] for line in log.splitlines() if line.startswith("ARGS: ")))
            if mode == "simulation":
                indices = [i for i, arg in enumerate(args) if arg == "--simvariant"]
                self.assertEqual([args[i + 1] for i in indices], ["case=1", "case=2"])
            else:
                self.assertNotIn("--simvariant", args)

    def test_official_timeout(self):
        row = self.case(":type: simulation\n:timeout: 1\n", "// SLEEP")
        self.assertEqual((row["result"], row["rc"]), ("fail", "71"))
        self.assertEqual(row["failure_category"], "timeout")

    def test_case_timeout_caps_every_case(self):
        (self.tests / "fixture.sv").write_text(
            "/*\n:tags: fixture\n:description: fixture\n:type: simulation\n:timeout: 30\n*/\n// SLEEP\n")
        row = runner.run_case(self.root, self.driver, self.out, "fixture.sv", "2state", case_timeout=1)
        self.assertEqual((row["result"], row["rc"]), ("fail", "71"))
        self.assertEqual((row["failure_category"], row["diagnostic"]), ("timeout", "runner_timeout"))
        # Without a cap the case's own timeout applies.
        row = runner.run_case(self.root, self.driver, self.out, "fixture.sv", "2state")
        self.assertEqual(row["rc"], "0")

    def test_partial_update_and_comparison(self):
        self.case()
        expected = self.root / "expected.tsv"
        runner.write_expected(expected, {("fixture.sv", "4state"): "fail"})
        args = [str(self.root), "--driver", str(self.driver), "--out-dir", str(self.out),
                "--expected", str(expected), "--state-mode", "2state"]
        self.assertEqual(runner.main(args + ["--update"]), 0)
        self.assertEqual(runner.read_expected(expected), {
            ("fixture.sv", "2state"): "pass", ("fixture.sv", "4state"): "fail",
        })
        self.assertEqual(runner.main(args), 0)
        self.assertEqual(runner.main(args[:-1] + ["both"]), 1)
        (self.tests / "fixture.sv").unlink()
        (self.tests / "replacement.sv").write_text("/*\n:tags: fixture\n:description: fixture\n*/")
        self.assertEqual(runner.main(args), 1)


    def test_shards_partition_the_tests_and_their_expectations(self):
        names = [f"case{index}.sv" for index in range(5)]
        for name in names:
            (self.tests / name).write_text("/*\n:tags: fixture\n:description: fixture\n*/")
        expected = self.root / "expected.tsv"
        # A test the corpus lost is reported missing by exactly one shard.
        runner.write_expected(expected, {
            **{(name, mode): "pass" for name in names for mode in runner.MODES},
            ("lost.sv", "2state"): "pass",
        })
        args = [str(self.root), "--driver", str(self.driver), "--out-dir", str(self.out),
                "--expected", str(expected), "--jobs", "2"]
        members = [runner.shard_members(names + ["lost.sv"], (index, 2)) for index in (1, 2)]
        self.assertFalse(members[0] & members[1])
        self.assertEqual(members[0] | members[1], set(names) | {"lost.sv"})
        verdicts = [runner.main(args + ["--shard", f"{index}/2"]) for index in (1, 2)]
        self.assertEqual(sorted(verdicts), [0, 1])
        self.assertEqual(verdicts[0 if "lost.sv" in members[0] else 1], 1)
        # An update replaces only the rows of its shard.
        runner.write_expected(expected, {(name, mode): "fail" for name in names for mode in runner.MODES})
        self.assertEqual(runner.main(args + ["--shard", "1/2", "--update"]), 0)
        self.assertEqual(runner.read_expected(expected), {
            (name, mode): "pass" if name in members[0] else "fail"
            for name in names for mode in runner.MODES
        })
        for value in ("0/2", "3/2", "1/0", "1", "a/b"):
            with self.assertRaises(runner.argparse.ArgumentTypeError):
                runner.shard(value)

    def test_library_cases_are_excluded_from_running_comparison_and_update(self):
        (self.root / "third_party/lib").mkdir(parents=True)
        (self.root / "third_party/lib/pkg.sv").write_text("package pkg; endpackage")
        (self.root / "conf/runners/libs.json").write_text(json.dumps({
            "lib": {"files": ["lib/pkg.sv"], "incdirs": ["lib"]},
        }))
        (self.tests / "plain.sv").write_text("/*\n:tags: fixture\n:description: fixture\n*/")
        # The runner attaches a library only for a tag equal to its name.
        (self.tests / "library.sv").write_text("/*\n:tags: fixture lib\n:description: fixture\n*/")
        (self.tests / "prefix.sv").write_text("/*\n:tags: fixture lib-x\n:description: fixture\n*/")
        self.assertEqual(runner.library_cases(self.root, ["plain.sv", "library.sv", "prefix.sv"]),
                         {"library.sv"})
        expected = self.root / "expected.tsv"
        stale = {("library.sv", mode): "fail" for mode in runner.MODES}
        runner.write_expected(expected, {
            **stale, **{(name, mode): "pass" for name in ("plain.sv", "prefix.sv") for mode in runner.MODES},
        })
        args = [str(self.root), "--driver", str(self.driver), "--out-dir", str(self.out),
                "--expected", str(expected), "--report", str(self.root / "report.tsv")]
        self.assertEqual(runner.main(args + ["--exclude-library-cases"]), 0)
        self.assertFalse((self.out / "2state/library.sv").exists())
        self.assertEqual(runner.main(args), 1)
        runner.write_expected(expected, stale)
        self.assertEqual(runner.main(args + ["--exclude-library-cases", "--update"]), 0)
        self.assertEqual(runner.read_expected(expected), {
            **stale, **{(name, mode): "pass" for name in ("plain.sv", "prefix.sv") for mode in runner.MODES},
        })
        # Only the library cases: the others are neither run, compared nor
        # replaced, the library case's stale row is compared and replaced.
        shutil.rmtree(self.out)
        others = {(name, mode): "fail" for name in ("plain.sv", "prefix.sv") for mode in runner.MODES}
        runner.write_expected(expected, {**stale, **others})
        self.assertEqual(runner.main(args + ["--only-library-cases"]), 1)
        self.assertFalse((self.out / "2state/plain.sv").exists())
        self.assertTrue((self.out / "2state/library.sv").exists())
        self.assertEqual(runner.main(args + ["--only-library-cases", "--update"]), 0)
        self.assertEqual(runner.read_expected(expected), {
            **others, **{("library.sv", mode): "pass" for mode in runner.MODES},
        })
        with self.assertRaises(SystemExit):
            runner.main(args + ["--only-library-cases", "--exclude-library-cases"])

    def test_parallel_collection_is_deterministic_and_isolated(self):
        self.case(":type: simulation\n", "// OUTPUT: :assert: True")
        for name, mode, body in [
            ("a.sv", "elaboration", ""),
            ("b.sv", "simulation", "// OUTPUT: :assert: False"),
            ("c.sv", "parsing", ""),
        ]:
            (self.tests / name).write_text(f"/*\n:tags: fixture\n:description: fixture\n:type: {mode}\n*/\n{body}\n")
        tests = sorted(path.name for path in self.tests.glob("*.sv"))
        sequential = runner.collect_cases(self.root, self.driver, self.out / "sequential", tests, runner.MODES, 1)
        parallel = runner.collect_cases(self.root, self.driver, self.out / "parallel", tests, runner.MODES, 4)
        canonical = lambda rows: [{key: value for key, value in row.items() if key != "log"} for row in rows]
        self.assertEqual(canonical(parallel), canonical(sequential))
        self.assertEqual([(r["test"], r["state_mode"]) for r in parallel],
                         sorted((r["test"], r["state_mode"]) for r in parallel))
        directories = []
        logs = []
        for row in parallel:
            logs.append(row["log"])
            if row["result"] == "skip":
                continue
            lines = Path(row["log"]).read_text().splitlines()
            args = json.loads(next(line[6:] for line in lines if line.startswith("ARGS: ")))
            self.assertEqual(args[args.index("--mode") + 1], row["mode"])
            self.assertEqual(args[args.index("--state-mode") + 1], row["state_mode"])
            directories.append(next(line[5:] for line in lines if line.startswith("CWD: ")))
        self.assertEqual(len(logs), len(set(logs)))
        self.assertEqual(len(directories), len(set(directories)))
        self.assertFalse(any((self.out / "parallel/tmp").iterdir()))

    def test_parallel_infrastructure_error_preserves_expectations(self):
        (self.tests / "broken.sv").write_text("/*\n:tags: fixture\n:description: fixture\n:files: tests/missing.sv\n:should_fail_because: invalid\n*/")
        (self.tests / "valid.sv").write_text("/*\n:tags: fixture\n:description: fixture\n*/")
        expected = self.root / "expected.tsv"
        runner.write_expected(expected, {("valid.sv", "2state"): "fail"})
        original = expected.read_bytes()
        code = runner.main([str(self.root), "--driver", str(self.driver), "--out-dir", str(self.out),
                            "--jobs", "4", "--expected", str(expected), "--update"])
        self.assertEqual(code, 2)
        self.assertEqual(expected.read_bytes(), original)
        summary = json.loads((self.out / "report.summary.json").read_text())
        self.assertFalse(summary["complete"])
        self.assertEqual(summary["requested"], 4)
        self.assertTrue(summary["collection_errors"])
        self.assertTrue(all(error["test"] == "broken.sv" for error in summary["collection_errors"]))
        with (self.out / "report.tsv").open() as stream:
            rows = list(csv.DictReader(stream, delimiter="\t"))
        self.assertTrue(all(row["result"] == "pass" for row in rows))
        self.assertIn("INCOMPLETE", (self.out / "report.summary.md").read_text())

    def test_preflight_failure_replaces_stale_reports(self):
        self.case()
        args = [str(self.root), "--driver", str(self.driver), "--out-dir", str(self.out)]
        self.assertEqual(runner.main(args), 0)
        self.driver.unlink()
        self.assertEqual(runner.main(args), 2)
        summary = json.loads((self.out / "report.summary.json").read_text())
        self.assertFalse(summary["complete"])
        self.assertEqual(summary["collected"], 0)
        self.assertEqual(summary["collection_errors"][0]["stage"], "preflight")
