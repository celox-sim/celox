import copy
import importlib.util
import unittest
from pathlib import Path
from xml.etree import ElementTree

script = Path(__file__).parents[1] / "plot-clock-progress.py"
spec = importlib.util.spec_from_file_location("plots", script)
plots = importlib.util.module_from_spec(spec)
spec.loader.exec_module(plots)


def trials(state, other):
    engines = ("celox", other)
    doc = {
        "designs": ["e906"],
        "iterations": 1,
        "rtlmeter": "ref",
        "cpu": "cpu",
        "arch": "x86_64",
        "kernel": "kernel",
        "system": "Linux",
        "cpus": [2, 4],
        "cores": [[0, 1], [0, 2]],
        "jobs": 2,
        "observed_samples": 3,
        "plain_samples": 1,
        "state": state,
        "probes": dict.fromkeys(engines, "a=x z=z" if state == "four-state" else "a=0 z=0"),
        "versions": {engine: {"binary_sha256": engine} for engine in engines},
        "runs": [],
    }
    end, cost = plots.BENCH["reference_counts"]("e906", 1)
    for engine in engines:
        build = 10**9 if engine == "verilator" else 0
        for sample, (startup, step) in enumerate([(1, 3000), (2, 1000), (5, 2000), (3, 9000)], start=1):
            observed = sample <= 3
            first = build + startup * 10**9
            clocks = [1, 500, 1000, 2000, 5000, *range(10000, end, 10000), end] if observed else []
            doc["runs"].append(
                {
                    "cpu": "e906",
                    "mode": state,
                    "engine": engine,
                    "observed": observed,
                    "sample": sample if observed else 1,
                    "build_ns": build,
                    "elapsed_ns": first + end * step,
                    "peak_rss_kib": {"run": 2048, "build": 3072} if build else {"run": 2048},
                    "crc": plots.BENCH["reference_checksums"](1),
                    "source_sha256": "source",
                    "monitor_sha256": {"tb.v": "tb"} if observed else {},
                    "points": [[c, first + (c - 1) * step] for c in clocks],
                    "finish_ns": 10 * end + 5 if observed else None,
                    "firmware_cycles": cost,
                    "final_counter": end,
                }
            )
    return doc


class PlotTests(unittest.TestCase):
    def setUp(self):
        self.two = trials("two-state", "verilator")
        self.four = trials("four-state", "xezim")

    def test_subtract_each_startup_before_taking_the_median(self):
        tables = [data["e906"] for data in plots.pair(self.two, self.four)]
        progress = tables[0]["verilator"]["progress"]
        self.assertEqual(progress["first"]["median"], 3)
        self.assertEqual(progress["late_hz"]["median"], 500_000)
        self.assertAlmostEqual(progress["points"][-1][2], (356423 - 1) * 2e-6)
        self.assertEqual(tables[0]["verilator"]["plain"]["peak_mib"]["median"], 3)
        self.assertEqual(tables[1]["celox"]["plain"]["peak_mib"]["median"], 2)
        for running in (True, False):
            args = ("e906", tables, 1, 3, {"celox": "a&b"}, running)
            wide = ElementTree.fromstring(plots.plot(*args))
            stacked = ElementTree.fromstring(plots.plot(*args, stacked=True))
            for root in (wide, stacked):
                self.assertEqual(len(root.findall(".//{*}polyline")), 4)
                self.assertIn("Celox a&b", "".join(root.itertext()))
            self.assertNotEqual(wide.get("viewBox"), stacked.get("viewBox"))
            self.assertEqual(
                [p.get("points") for p in wide.iterfind(".//{*}polyline")],
                [p.get("points") for p in stacked.iterfind(".//{*}polyline")],
            )

    def test_reject_consistently_wrong_firmware_output(self):
        for data in (self.two, self.four):
            for row in data["runs"]:
                row["crc"]["crcstate"] = "0x1111"
        with self.assertRaises(ValueError):
            plots.pair(self.two, self.four)

    def test_reject_incompatible_or_incomplete_trials(self):
        for change in (
            lambda d: d.update(cpus=[4, 8]),
            lambda d: d["versions"]["celox"].update(binary_sha256="other"),
            lambda d: d["runs"].pop(),
            lambda d: d["runs"].append(d["runs"][1]),
            lambda d: d["runs"][0]["points"].pop(1),
            lambda d: d["runs"][0]["points"].reverse(),
            lambda d: d["runs"][0].update(source_sha256="other"),
            lambda d: d["runs"][0].update(final_counter=99),
            lambda d: d["runs"][0]["crc"].update(crcfinal="0x1234"),
            lambda d: d["runs"][0]["peak_rss_kib"].update(run=0),
            lambda d: d["runs"][0]["peak_rss_kib"].update(build=1024),
            lambda d: d["probes"].update(xezim="a=0 z=0"),
        ):
            data = copy.deepcopy(self.four)
            change(data)
            with self.assertRaises(ValueError):
                plots.pair(self.two, data)


if __name__ == "__main__":
    unittest.main()
