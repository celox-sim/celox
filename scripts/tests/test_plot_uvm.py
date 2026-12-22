import copy
import runpy
import unittest
from pathlib import Path
from xml.etree import ElementTree

PLOT = runpy.run_path(str(Path(__file__).parents[1] / "plot-uvm.py"))
BENCH = PLOT["BENCH"]


def campaign(state, name):
    engines = BENCH["CLOCK"]["ENGINES"][state]
    items = 256
    doc = dict(
        cases=[name], items=items, trials=2, progress_trials=2, state=state, host="Linux",
        cpus=[0, 1], cores=[[0, 0], [0, 1]], jobs=2, sources={}, sha256={"runner": "sha"},
        probes=dict.fromkeys(engines, "a=x z=z" if state == "four-state" else "a=0 z=0"),
        versions={eng: {"version": eng + (" version" if eng == "xezim" else "") + " 1"} for eng in engines},
        runs=[],
    )
    for eng in engines:
        build = 10**9 if eng == "verilator" else 0
        for trial in (1, 2):
            for observed in (False, True):
                if name == "gpio":
                    result = dict(items=items, checksum="619f5fc0", report_time=51250 * (1000 if eng == "celox" else 1))
                else:
                    result = dict(writes=60, reads=60, w_beats=10000, r_beats=12000, report_time=9900)
                    if name == "tvip-fixed":
                        result.update(w_beats=7680, r_beats=7680, checksum="c5a7896001247100")
                marks = BENCH["milestones"](name, items) if observed else []
                points = [[n, build + n * trial * 1_000_000] for n in marks]
                doc["runs"].append(dict(
                    case=name, engine=eng, observed=observed, trial=trial, points=points,
                    build_ns=build, elapsed_ns=build + trial * 10**9 + int(observed) * 10**9,
                    peak_rss_kib={"run": 2048, **({"build": 4096} if build else {})},
                    counts=dict(ERROR=0, FATAL=0, WARNING=0, INFO=4), **result,
                ))
    return doc


class UvmPlot(unittest.TestCase):
    def test_celox_memory_measurement_requires_explicit_solo_mode(self):
        doc = campaign("four-state", "tvip-axi")
        doc["runs"] = [row for row in doc["runs"] if row["engine"] == "celox"]
        for key in ("probes", "versions"):
            del doc[key]["xezim"]
        with self.assertRaises(ValueError):
            PLOT["collect"]([doc])
        doc["celox_only"] = True
        tables, plots = PLOT["collect"]([doc])
        self.assertFalse(plots)
        self.assertEqual(tables["tvip-axi"]["four-state"]["celox"]["plain"]["run_mib"]["median"], 2)
        with self.assertRaises(ValueError):
            PLOT["collect"]([doc, campaign("two-state", "gpio")])

    def test_fixed_axi_rechecks_the_stimulus(self):
        doc = campaign("four-state", "tvip-fixed")
        _, plots = PLOT["collect"]([doc])
        self.assertIn("128 beats per burst", plots["tvip-fixed.svg"])
        for key, value in (("r_beats", 7681), ("checksum", "0")):
            changed = copy.deepcopy(doc)
            changed["runs"][-1][key] = value
            with self.assertRaises(ValueError):
                PLOT["collect"]([changed])

    def test_paired_views_keep_progress_out_of_wall_time(self):
        docs = [campaign(state, "gpio") for state in ("two-state", "four-state")]
        tables, svgs = PLOT["collect"](docs)
        self.assertEqual(set(svgs), {"gpio-256.svg", "gpio-256-stacked.svg"})
        for svg in svgs.values():
            doc = ElementTree.fromstring(svg)
            self.assertEqual(len(list(doc.iterfind(".//{*}polyline"))), 4)
            labels = "".join(doc.itertext())
            self.assertIn("Verilator", labels)
            self.assertIn("xezim", labels)
            self.assertNotIn("clock", labels)
        table = tables["gpio-256"]["two-state"]["verilator"]
        self.assertEqual(table["plain"]["wall"]["median"], 2.5)
        self.assertEqual(table["plain"]["execute"]["median"], 1.5)
        self.assertEqual(table["plain"]["build_mib"]["median"], 4)
        self.assertEqual(table["progress"]["wall"]["median"], 3.5)
        self.assertEqual(table["progress"]["late_hz"]["median"], 750)

    def test_single_state_uses_both_time_origins(self):
        doc = campaign("four-state", "tvip-axi")
        tables, svgs = PLOT["collect"]([doc])
        self.assertEqual(tables["tvip-axi"]["four-state"]["celox"]["plain"]["w_beats"]["median"], 10000)
        root = ElementTree.fromstring(svgs["tvip-axi.svg"])
        labels = "".join(root.itertext())
        self.assertIn("From first burst", labels)
        self.assertIn("From launch", labels)
        self.assertNotIn("Verilator", labels)
        paths = [line.get("points").split() for line in root.iterfind(".//{*}polyline")]
        self.assertNotEqual(paths[0][0].split(",")[0], paths[0][1].split(",")[0])
        self.assertEqual(paths[2][0].split(",")[0], paths[2][1].split(",")[0])

    def test_bad_or_unpaired_trials(self):
        original = campaign("two-state", "gpio")
        for alter in [
            lambda d: d["runs"].pop(),
            lambda d: d["runs"].append(d["runs"][-1]),
            lambda d: d["runs"][-1]["points"].pop(),
            lambda d: d["runs"][-1].update(checksum="00000000"),
            lambda d: d["runs"][-1].update(build_ns=0),
            lambda d: d["runs"][-1].update(peak_rss_kib={"run": 0}),
            lambda d: d["runs"][-1].update(elapsed_ns=10),
            lambda d: d["runs"][0]["counts"].update(ERROR=1),
            lambda d: d["probes"].update(celox="a=x z=z"),
        ]:
            doc = copy.deepcopy(original)
            alter(doc)
            with self.assertRaises(ValueError):
                PLOT["collect"]([doc])
        other = campaign("four-state", "gpio")
        for field in ("host", "sources", "jobs", "sha256"):
            with self.assertRaises(ValueError):
                PLOT["collect"]([original, other | {field: "different"}])
        with self.assertRaises(ValueError):
            PLOT["collect"]([original, original])


if __name__ == "__main__":
    unittest.main()
