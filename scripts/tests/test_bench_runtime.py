import importlib.util
import json
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("runtime", Path(__file__).parents[1] / "bench-runtime.py")
bench = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bench)


class RuntimeBenchTests(unittest.TestCase):
    def test_xezim_length_checks_outputs_without_celox_reports(self):
        self.assertIn(("xezim", "vm"), bench.engines("length", True))
        self.assertNotIn(("xezim", "vm"), bench.engines("steady", True))
        args = SimpleNamespace(xezim="xezim", timeout=30)

        def sample():
            return bench.sample(args, "length", "65536", bench.counter(65536),
                                "xezim", "vm", False, {})

        with patch.object(bench, "execute", return_value=("RESULT 0 23130\n", {"wall_ms": 9})):
            self.assertEqual(sample(), {"wall_ms": 9})
        with patch.object(bench, "execute", return_value=("RESULT 0 0\n", {})):
            with self.assertRaises(ValueError):
                sample()

    def test_steady_per_cycle_and_compiled_fraction(self):
        row = dict(cycles=10, window_ns=[99, 98, 101, 12000, 100],
                   reference_steps=15, compiled_slots=85, failed=0)
        sample = bench.parse_steady(json.dumps(row))
        self.assertEqual(sample["ns_per_cycle"], 10)
        self.assertEqual(sample["compiled_pct"], 85)
        for change in [dict(compiled_slots=86), dict(failed=1), dict(window_ns=[100]), dict(cycles=0)]:
            with self.assertRaises(ValueError):
                bench.parse_steady(json.dumps(row | change))

    def test_counter_checks_both_outputs_after_wraparound(self):
        bench.checked_counter("RESULT 0 23130\n", 65536)
        for output in ("", "RESULT 0 0", "RESULT 0 23130\nRESULT 0 23130"):
            with self.assertRaises(ValueError):
                bench.checked_counter(output, 65536)

    def test_clock_fanout_checks_every_counter_and_reports_jit_slots(self):
        args = SimpleNamespace(suites=["fanout"], samples=3, xezim="xezim",
                               candidate=Path("new"), profile="release", timeout=30)
        cases = list(bench.cases(args))
        self.assertEqual([case for _, case, _, _ in cases], ["1000", "50000"])
        self.assertIn(("xezim", "vm"), bench.engines("fanout", True))
        suite, case, data, count = cases[1]
        self.assertEqual(count, 3)
        self.assertEqual(data.count("$fatal"), 96)
        self.assertIn("if (r95 !== 4800000)", data)
        self.assertIn("#200001;", data)

        def run(command, cwd, env, timeout, memory):
            self.assertIn("--report", command)
            self.assertEqual((cwd / "tb.sv").read_text(), data)
            return ("FANOUT PASS\nCELOX_TEST_TIMING compile_ns=12 execute_ns=22\n"
                    "CELOX_SCHEDULER phase=finished compiled_slots=90123 total_slots=100002\n", {})

        with patch.object(bench, "execute", run):
            row = bench.sample(args, suite, case, data, "candidate", "tiered", False, {})
            self.assertEqual(row["compiled_slots"], 90123)
        for invalid in ("", "FANOUT PASS\nFANOUT PASS\n"):
            with patch.object(bench, "execute", return_value=(invalid, {})):
                with self.assertRaisesRegex(ValueError, "fanout"):
                    bench.sample(args, suite, case, data, "xezim", "vm", False, {})

    def test_build_time_is_distinct_from_worker_time(self):
        output = """CELOX_JIT_CONFIG mode=direct reason_json=null
CELOX_SCHEDULER phase=initial total_slots=0 compiled_slots=0
CELOX_SCHEDULER phase=finished total_slots=124 compiled_slots=100
CELOX_TEST_TIMING test=tb compile_ns=20 execute_ns=83
CELOX_HOTSPOT_STATS test=tb failed_entries=0 code_bytes=405 compile_ns=61
"""
        report = bench.report(output)
        self.assertEqual(report["jit"], "direct")
        self.assertEqual(report["compile_ns"], 20)
        self.assertEqual(report["compiled_slots"], 100)
        for text in ["", output.replace("failed_entries=0", "failed_entries=1")]:
            with self.assertRaises(ValueError):
                bench.report(text)

    def test_invalid_samples_do_not_receive_a_median(self):
        sequence = []

        def run(args, suite, case, data, version, mode, memory, env):
            sequence.append((version, memory))
            if version == "candidate" and memory:
                raise ValueError("failed")
            return {"peak_kib": 2048} if memory else {"wall_ms": 4}

        with patch.object(bench, "sample", run), patch("builtins.print"):
            rows = bench.measure(SimpleNamespace(memory_samples=1, xezim=False,
                                                rtl_state="two-state", rtl_interpreter=False),
                                 "length", "1000", None, 2, {})
        self.assertEqual(sequence[:4], [("baseline", False), ("candidate", False),
                                        ("candidate", False), ("baseline", False)])
        self.assertEqual(rows["baseline/tiered"]["median"], {"wall_ms": 4, "peak_kib": 2048})
        self.assertNotIn("median", rows["candidate/tiered"])
        self.assertIn("error", rows["candidate/tiered"])

    def test_rtlmeter_compares_default_and_explicit_hotspot(self):
        from tempfile import TemporaryDirectory
        spec = {"args": [], "maxCycles": 100, "includes": [], "defines": {},
                "top": "tb", "sources": [], "files": []}
        with TemporaryDirectory() as tmp:
            args = ("test", spec, Path(tmp), "celox", "two-state")
            default = bench.rtl_command(*args, "tiered")
            control = bench.rtl_command(*args, "hotspot")
            direct = bench.rtl_command(*args, "interpreter")
            with self.assertRaisesRegex(ValueError, "unexpected Celox benchmark mode"):
                bench.rtl_command(*args, "unknown")
        self.assertNotIn("--jit", direct)
        self.assertEqual(direct[direct.index("--backend") + 1], "interpreter")
        self.assertNotIn("--jit", default)
        self.assertEqual(default[default.index("--backend") + 1], "tiered")
        i = control.index("--jit")
        self.assertEqual(control[i + 1], "hotspot")
        self.assertEqual(control[:i] + control[i + 2:], default)
        self.assertIn("--two-state", default)

    def test_rtlmeter_interpreter_is_optional_and_xezim_requires_four_state(self):
        engines = bench.engines("rtlmeter", True, "two-state")
        self.assertNotIn(("xezim", "vm"), engines)
        self.assertNotIn(("candidate", "interpreter"), engines)
        engines = bench.engines("rtlmeter", True, "four-state", rtl_interpreter=True)
        self.assertIn(("xezim", "vm"), engines)
        self.assertIn(("candidate", "interpreter"), engines)

    def test_rtlmeter_xezim_checks_cycles_and_payload(self):
        args = SimpleNamespace(xezim="xezim", timeout=30, rtl_state="four-state")
        design = dict(args=["+verbose"], maxCycles=100, includes=[], defines={"CLK": "tb.clk"},
                      top="board", sources=[Path("a file.sv")], files=[], payload="Hello",
                      expectedCycles={"four-state": 54})
        output = "Hello\nTEST PASSED\n"

        def run(command, cwd, env, timeout, memory):
            self.assertEqual(command[command.index("-s") + 1], "board")
            self.assertIn("--relax-use-before-decl", command)
            self.assertIn(Path("a file.sv"), command)
            self.assertIn("-DCLK=tb.clk", command)
            self.assertEqual(command[-2:], ["+verbose", "+max_cycles=100"])
            (cwd / "_rtlmeter_cycles.txt").write_text("54")
            return output, {"wall_ms": 8}

        def sample():
            return bench.sample(args, "rtlmeter", "servant", design, "xezim", "vm", False, {})

        with patch.object(bench, "execute", run):
            self.assertEqual(sample(), {"wall_ms": 8, "cycles": 54})
            design["expectedCycles"]["four-state"] = 55
            with self.assertRaisesRegex(ValueError, "expected 55 cycles"):
                sample()
            design["expectedCycles"]["four-state"] = 54
            design["iterations"] = 32
            output = "Iterations: 1\nHello\nTEST PASSED\n"
            with self.assertRaisesRegex(ValueError, "Iterations: 32"):
                sample()
            output = "Iterations: 32\nHello\nTEST PASSED\n"
            self.assertEqual(sample(), {"wall_ms": 8, "cycles": 54})
            del design["iterations"]
            output = "TEST PASSED\n"
            with self.assertRaisesRegex(ValueError, "payload|output"):
                sample()

    def test_rtlmeter_cpu_programs_use_their_own_images_and_completion_checks(self):
        args = SimpleNamespace(rtlmeter=Path("rtl"), rtl_cases=list(bench.RTL_PROGRAMS),
                               rtl_samples=3, suites=["rtlmeter-first", "rtlmeter"])

        def spec(name, source, manifest):
            self.assertEqual(source, args.rtlmeter)
            return manifest["cases"][name]

        with patch.dict(bench.RTL, verify_source=lambda _: None, specification=spec):
            rows = list(bench.cases(args))
        self.assertEqual(len(rows), 2 * len(bench.RTL_PROGRAMS))
        self.assertTrue({"e902-cmark", "e906-cmark", "c906-cmark"} <= set(bench.RTL_PROGRAMS))
        for first, complete in zip(rows[::2], rows[1::2]):
            _, name, program, count = complete
            cpu, test = name.removesuffix("-32").split("-")
            self.assertEqual(count, 3)
            self.assertEqual(program["test"], test)
            self.assertEqual(program["design"], bench.RTL["MANIFEST"]["cases"][cpu]["design"])
            self.assertNotIn("inputFiles", program)
            iterations = 32 if name == "e902-memcpy-32" else 1
            self.assertEqual(program["iterations"], iterations)
            self.assertEqual(program["args"], [f"+iterations={iterations}"])
            self.assertEqual(first[2], dict(program, maxCycles=1))
            self.assertGreater(program["maxCycles"], program["expectedCycles"])
            self.assertGreater(program["expectedCycles"], 19000)
            self.assertNotIn("Hello", program["payload"])
            if test == "cmark":
                self.assertGreater(program["expectedCycles"], 65536)
                self.assertIn("CoreMark has been run 1 times", program["payload"])
            else:
                self.assertEqual(program["maxCycles"], 65536)
        program = next(row[2] for row in rows if row[1] == "e203-dhry")
        self.assertEqual(program["configuration"], "default")
        self.assertEqual(program["successMarker"], "TEST_PASSED")

    def test_coremark_failure_is_not_a_completed_sample(self):
        args = SimpleNamespace(xezim="xezim", timeout=30, rtl_state="four-state")
        cycles, payload = bench.RTL_PROGRAMS["e906-cmark"]
        design = dict(test="cmark", maxCycles=600000, args=["+iterations=1"], includes=[],
                      defines={}, top="tb", sources=[Path("a.sv")], files=[], payload=payload,
                      expectedCycles=cycles, iterations=1)

        def run(command, cwd, env, timeout, memory):
            self.assertIn("+iterations=1", command)
            (cwd / "_rtlmeter_cycles.txt").write_text(str(cycles))
            return output, {"wall_ms": 8}

        def sample():
            return bench.sample(args, "rtlmeter", "e906-cmark", design, "xezim", "vm", False, {})

        with patch.object(bench, "execute", run):
            valid = (f"Iterations: 1\n{payload}\nseedcrc    : 0xe9f5\n"
                     "[0]crclist  : 0xe714\n[0]crcmatrix : 0x1fd7\n[0]crcstate : 0x8e3a\n"
                     "[0]crcfinal : 0xe714\nCorrect operation validated. See readme.txt\nTEST PASSED\n")
            output = valid
            self.assertEqual(sample()["cycles"], cycles)
            for output in ("[0]ERROR! matrix crc 0x1111 - should be 0x2222\n" + valid,
                           valid.replace("0x1fd7", "0x1111"), valid.replace("crcfinal", "missing"),
                           valid.replace("crcstate", "crcmatrix"), valid + "[1]crcfinal : 0xe714\n",
                           valid.replace("Correct operation", "Not Correct operation"),
                           valid.replace("Correct operation validated.", ""), valid + "Errors detected\n"):
                with self.subTest(output=output), self.assertRaisesRegex(ValueError, "CoreMark"):
                    sample()
            output = valid
            design["expectedCycles"] = cycles + 1
            with self.assertRaisesRegex(ValueError, "cycle"):
                sample()
            design["expectedCycles"] = cycles
            output = "Iterations: 1\nCoreMark 1.0\nTEST PASSED\n"
            with self.assertRaisesRegex(ValueError, "output"):
                sample()

    def test_rtlmeter_first_cycle_is_separate_from_completion(self):
        args = SimpleNamespace(xezim="xezim", timeout=30, rtl_state="four-state",
                               rtlmeter=Path("rtl"), rtl_cases=["core"], rtl_samples=3,
                               suites=["rtlmeter-first", "rtlmeter"])
        spec = dict(args=[], maxCycles=100, includes=[], defines={}, top="top",
                    sources=[Path("dut.sv")], files=[], successMarker="DONE")
        with patch.dict(bench.RTL, verify_source=lambda _: None, specification=lambda *_: spec):
            first, complete = bench.cases(args)
        self.assertEqual((first[0], first[2]["maxCycles"]), ("rtlmeter-first", 1))
        self.assertEqual((complete[0], complete[2]["maxCycles"]), ("rtlmeter", 100))
        self.assertEqual(bench.engines(first[0], True, "four-state", True),
                         bench.engines(complete[0], True, "four-state", True))
        stop = "RTLMeter: +max_cycles reached, exiting\n"

        def run(command, cwd, env, timeout, memory):
            self.assertEqual(command[-1], "+max_cycles=1")
            (cwd / "_rtlmeter_cycles.txt").write_text(count)
            return text, {"wall_ms": 7}

        def sample():
            return bench.sample(args, *first[:3], "xezim", "vm", False, {})

        with patch.object(bench, "execute", run):
            text, count = stop, "1\n"
            self.assertEqual(sample(), {"wall_ms": 7, "cycles": 1})
            for text, count in [(stop, "2"), ("", "1"), (stop + "DONE", "1"),
                                (stop + "TEST FAILED", "1")]:
                with self.assertRaises(ValueError):
                    sample()

    def test_cpu_counters_do_not_overwrite_rtl_cycles(self):
        row = bench.report("CELOX_TEST_COUNTERS test=tb instructions=455 cycles=102\n"
                           "CELOX_TEST_TIMING test=tb compile_ns=4 execute_ns=83\n"
                           "CELOX_SCHEDULER phase=finished compiled_slots=9 total_slots=10")
        self.assertEqual(row["cpu_cycles"], 102)
        self.assertEqual(row["cpu_instructions"], 455)
        self.assertNotIn("cycles", row)
