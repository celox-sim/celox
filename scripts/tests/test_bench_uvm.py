import json
import runpy
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
uvm = runpy.run_path(str(ROOT / "scripts/bench-uvm.py"))
suite = json.loads((ROOT / "conformance/upstream-uvm/suite.json").read_text())


def report(time):
    return f"UVM_INFO server.svh(847) @ {time}: reporter [UVM/REPORT/SERVER] \n"


class BenchUvm(unittest.TestCase):
    def commands(self, case, engine, state, observe=False):
        return uvm["commands"](case, suite, Path("/source"), engine, engine, state, Path("/model"), 16, 256, observe)

    def test_required_inputs_across_engines(self):
        for name in [*uvm["SHORT"], *uvm["TRACKED"]]:
            with self.subTest(name):
                files = []
                for tool, state in (("celox", "two-state"), ("verilator", "two-state"),
                                    ("celox", "four-state"), ("xezim", "four-state")):
                    build, run = self.commands(name, tool, state)
                    self.assertEqual(bool(build), tool == "verilator")
                    self.assertNotIn("+progress", run)
                    self.assertNotIn("--report", run)
                    self.assertNotIn("--backend", run)
                    inputs = build or run
                    self.assertTrue(any(s.endswith("UVM_NO_DPI") for s in inputs))
                    files.append([s for s in inputs if s.endswith(".sv")])
                    self.assertTrue(files[-1][0].endswith("/uvm/src/uvm_pkg.sv"))
                self.assertTrue(all(group == files[0] for group in files))

    def test_build_and_run_are_separate(self):
        for case in ("gpio", "bidir-get-put", "mbus"):
            build, run = self.commands(case, "verilator", "two-state")
            self.assertNotIn("--top-module", build)
            self.assertIn("--assert", build)
            self.assertEqual(build[build.index("-j") + 1], "16")
            self.assertEqual(run[0], "/model/Vbench")
            for engine, state, option in [("celox", "two-state", "--top"), ("xezim", "four-state", "-s")]:
                _, cmd = self.commands(case, engine, state)
                self.assertEqual([cmd[i + 1] for i, s in enumerate(cmd) if s == option], ["top_tb", "top_hdl"])
        build, cmd = self.commands("gpio", "verilator", "two-state", True)
        self.assertEqual(cmd[1:], ["+UVM_TESTNAME=gpio_test", "+items=256", "+progress"])
        self.assertNotIn("+progress", build)
        with self.assertRaises(ValueError):
            self.commands("gpio", "xezim", "two-state")

    def test_counter_duration_and_readback(self):
        check = uvm["workload"]
        marker = "UVM_BENCH_DONE items=256 sum=619f5fc0\n"
        for tool, t in (("xezim", 51250), ("celox", 51250000), ("verilator", 51250)):
            text = marker + report(t)
            self.assertEqual(check("gpio", text, 256, tool)["items"], 256)
            for bad in (marker, marker + report(0), marker + report(t + 1), marker + text,
                        text.replace("256", "257"), text.replace("5fc0", "5fc1")):
                with self.assertRaises(ValueError):
                    check("gpio", bad, 256, tool)

    def test_monitor_checks_both_axi_channels(self):
        text = report(1) + "AXI_BEATS aw=60 ar=60 wlast=60 w=7712/7712 r=8345/8345 completed=120\n"
        good = uvm["workload"]("tvip-axi", text, 0, "celox")
        self.assertEqual((good["w_beats"], good["r_beats"]), (7712, 8345))
        for old, new in (("wlast=60", "wlast=59"), ("ar=60", "ar=0"), ("w=7712", "w=7711"),
                         ("r=8345", "r=8344"), ("7712", "0"), ("8345", "15361"), ("120", "119")):
            with self.assertRaises(ValueError):
                uvm["workload"]("tvip-axi", text.replace(old, new), 0, "celox")

    def test_fixed_bursts_require_verified_addresses_lengths_and_data(self):
        text = (report(100) + "AXI_BEATS aw=60 ar=60 wlast=60 w=7680/7680 r=7680/7680 completed=120\n"
                "AXI_FIXED errors=0 wsum=c5a7896001247100 rsum=c5a7896001247100\n")
        good = uvm["workload"]("tvip-fixed", text, 0, "celox")
        self.assertEqual(good["checksum"], "c5a7896001247100")
        for old, new in (("7680", "7679"), ("errors=0", "errors=1"), ("rsum=c", "rsum=d"),
                         ("wsum=c", "wsum=x"), ("AXI_FIXED", "AXI_MISSING")):
            with self.assertRaises(ValueError):
                uvm["workload"]("tvip-fixed", text.replace(old, new), 0, "xezim")
        _, cmd = self.commands("tvip-fixed", "celox", "four-state")
        self.assertEqual(cmd[cmd.index("--top") + 1], "tvip_fixed")
        self.assertIn("-I/tvip", cmd)
        self.assertIn("/tvip/tvip_axi_pkg.sv", cmd)
        self.assertFalse(any("/tvip-axi/src" in arg for arg in cmd))

    def test_virtual_and_bidirectional_activity(self):
        check = uvm["workload"]
        untimed = report(0) + "".join(f"UVM_INFO @ 0: test [{d}_DRIVER] Received transaction 1\n" * n
                                      for d, n in zip("ABC", [12, 20, 5]))
        self.assertEqual(check("virtual-sequences", untimed, 0, "xezim")["deliveries"], [12, 20, 5])
        bus = report(1) + " read_not_write:\t0\n read_not_write:\t1\nREAD WRITE MATCH\n" * 20
        self.assertEqual(check("bidir-get-put", bus, 0, "xezim")["reads"], 20)
        with self.assertRaises(ValueError):
            check("virtual-sequences", untimed.replace("C_DRIVER", "B_DRIVER"), 0, "xezim")
        with self.assertRaises(ValueError):
            check("bidir-get-put", bus.replace("MATCH", "ERROR", 1), 0, "xezim")

    def test_mbus_rejects_a_missing_response_even_with_a_success_marker(self):
        text = report(1) + "[** UVM TEST PASSED **] No errors occurred\n"
        for seq in range(1, 5):
            for op in ("write", "read"):
                for i in range(10):
                    text += f"@@t_seq_{seq} [] {op} (i = {i}) of 00 at 00\n"
        self.assertEqual(uvm["workload"]("mbus", text, 0, "celox")["reads"], 40)
        for bad in (text[:text.index("@@t_seq_4 [] read (i = 9)")], text.replace("(i = 9)", "(i = 0)")):
            with self.assertRaisesRegex(ValueError, "MBUS"):
                uvm["workload"]("mbus", bad, 0, "celox")

    def test_real_timer_and_report_gate(self):
        points = uvm["milestones"]("gpio", 256)
        self.assertEqual(points, [1, *range(16, 257, 16)])
        self.assertEqual(uvm["milestones"]("tvip-axi", 0), [1, *range(5, 121, 5)])
        lines = ["UVM-1.2", "UVM_INFO @ 0: reporter [RNTST] Running test gpio_test...",
                 *(f"UVM_BENCH_CHECKED {n}" for n in points),
                 "UVM_BENCH_DONE items=256 sum=619f5fc0",
                 "UVM_INFO @ 51250: top [** UVM TEST PASSED **] No Read Write mismatches",
                 report(51250), "--- UVM Report Summary ---",
                 "UVM_INFO : 3", "UVM_WARNING : 0", "UVM_ERROR : 0", "UVM_FATAL : 0"]
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            (folder / "tr_db.log").write_text("CREATE_STREAM @0 {NAME:test_seq T:Transactions}\n")
            _, seen, start, end, rss = uvm["CLOCK"]["capture"](
                folder, [], ["printf", "%s\n", *lines], {}, marker=uvm["MARK"])
            self.assertGreater(rss["run"], 0)

            def validate(markers, observed=True):
                return uvm["validate"](folder, "gpio", "xezim", 256, observed, markers, start, end)

            self.assertEqual(validate(seen)["counts"]["ERROR"], 0)
            for invalid in (seen[:-1], seen[::-1], seen + seen, [[n, 1] for n in points]):
                with self.assertRaises(ValueError):
                    validate(invalid)
            with self.assertRaises(ValueError):
                validate(seen, False)


if __name__ == "__main__":
    unittest.main()
