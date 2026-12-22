#!/usr/bin/env python3
"""Validate one or more bench-uvm.py campaigns, summarize and draw progress charts."""
import argparse
import json
import runpy
from pathlib import Path

BENCH = runpy.run_path(str(Path(__file__).with_name("bench-uvm.py")))
PLOT = runpy.run_path(str(Path(__file__).with_name("plot-clock-progress.py")))
check = BENCH["check"]


def validate_row(row, items):
    name, engine = row["case"], row["engine"]
    counts = row["counts"]
    check(counts["ERROR"] == counts["FATAL"] == 0 and counts["INFO"] > 0, "UVM report")
    check(counts["WARNING"] in ((0, 1) if name in ("gpio", "bidir-get-put") else (0,)), "UVM warnings")
    check((row["report_time"] == 0) == (name == "virtual-sequences"), "UVM time")
    if name == "gpio":
        check(row["items"] == items and row["checksum"] == f'{BENCH["gpio_checksum"](items):08x}', "readback")
        check(row["report_time"] == (200 * items + 50) * (1000 if engine == "celox" else 1), "GPIO duration")
    elif name in BENCH["AXI"]:
        check(row["writes"] == row["reads"] == 60, "AXI responses")
        check(all(60 <= row[k] <= 60 * 256 for k in ("w_beats", "r_beats")), "AXI beats")
        if name == "tvip-fixed":
            check(row["w_beats"] == row["r_beats"] == 60 * 128, "fixed burst lengths")
            check(row["checksum"] == BENCH["axi_checksum"](), "fixed AXI payload")
    elif name == "bidir-get-put":
        check(row["reads"] + row["writes"] == 40 and 0 < row["reads"] < 40, "bus operations")
    elif name == "virtual-sequences":
        check(row["deliveries"] == [12, 20, 5], "deliveries")
    else:
        check(name == "mbus" and row["reads"] == row["writes"] == 40, "MBUS requests")
    build = row["build_ns"]
    check(build > 0 if engine == "verilator" else build == 0, "fresh build")
    rss = row["peak_rss_kib"]
    check(set(rss) == ({"run", "build"} if build else {"run"}) and min(rss.values()) > 0, "peak RSS")
    expected = BENCH["milestones"](name, items) if row["observed"] else []
    check([n for n, t in row["points"]] == expected, "progress markers")
    times = [build, *(t for n, t in row["points"]), row["elapsed_ns"]]
    check(all(a < b for a, b in zip(times, times[1:])), "elapsed time")


def summarize(doc):
    state = doc["state"]
    engines = ("celox",) if doc.get("celox_only") else BENCH["CLOCK"]["ENGINES"][state]
    probe = "a=x z=z" if state == "four-state" else "a=0 z=0"
    check(doc["probes"] == dict.fromkeys(engines, probe), "state probes")
    check(set(doc["versions"]) == set(engines), "tool versions")
    check(doc["trials"] > 0 and doc["progress_trials"] >= 0, "trial counts")
    check(doc["cases"] and len(doc["cases"]) == len(set(doc["cases"])), "cases")
    index = {}
    for row in doc["runs"]:
        validate_row(row, doc["items"])
        key = row["case"], row["engine"], row["observed"], row["trial"]
        check(key not in index, ("duplicate sample", key))
        index[key] = row

    tables = {}
    for case in doc["cases"]:
        label = f"gpio-{doc['items']}" if case == "gpio" else case
        tables[label] = {}
        for engine in engines:
            table = tables[label][engine] = {}
            for mode in ("plain", "progress"):
                progress = mode == "progress"
                count = doc["progress_trials"] if progress else doc["trials"]
                if not count or (progress and case not in BENCH["TRACKED"]):
                    continue
                runs = []
                for trial in range(1, count + 1):
                    key = case, engine, progress, trial
                    check(key in index, ("missing sample", key))
                    runs.append(index.pop(key))
                table[mode] = PLOT["summarize"](runs)
                if case in BENCH["AXI"]:
                    for channel in ("w_beats", "r_beats"):
                        table[mode][channel] = PLOT["distribution"]([r[channel] for r in runs])
    check(not index, "unexpected sample")
    return tables


def chart(label, states, versions, count, stacked):
    axi = label in BENCH["AXI"]
    noun = "burst" if axi else "item"
    end = 120 if axi else int(label.removeprefix("gpio-"))
    unit = 1000 if end >= 1000 else 1
    axis = "AXI bursts" if axi else "GPIO transactions"
    panels = []
    tools = {}
    for title, other in PLOT["PANELS"]:
        state = title.lower()
        if state not in states:
            continue
        for engine in ("celox", other):
            tools[engine] = versions[engine]["version"].split()[2 if engine == "xezim" else 1]
        panels.append((title, other, states[state], False))
    notes = "Includes a fresh Verilator build each time."
    mode = "Time from launch"
    if len(panels) == 1:
        title, other, table, _ = panels[0]
        panels = [("From launch", other, table, False), (f"From first {noun}", other, table, True)]
        mode = f"{title}, both time origins"
        if other == "xezim":
            notes = {"tvip-axi": "Burst lengths vary by simulator.",
                     "tvip-fixed": "128 beats per burst. Same addresses and data."}.get(
                         label, "Identical requests on both tools.")
    return PLOT["render_panels"](
        panels, tools, stacked, title="UVM 1.2 · " + ("TVIP-AXI" if axi else "GPIO readback"),
        subtitle=(f"{title}  /  " if len(states) == 1 else "") + f"{end:,} {axis}",
        mode=mode, caption=f"{count} run{'s' if count != 1 else ''} per tool  ·  {notes}",
        end=end, unit=unit, axis=axis + (" (thousands)" if unit == 1000 else ""),
        noun=noun, rate=f"{noun}s/s", description=f"Cumulative {axis}", plural=noun + "s",
    )


def collect(docs):
    tables, versions, campaign = {}, {}, {}
    for doc in docs:
        single = doc.get("celox_only", False)
        check(campaign.setdefault("celox_only", single) == single, "mixed solo and paired measurements")
        for field in ("host", "cpus", "cores", "jobs", "sources"):
            check(campaign.setdefault(field, doc[field]) == doc[field], ("different setup", field))
        for engine, tool in doc["versions"].items():
            check(versions.setdefault(engine, tool) == tool, ("changed binary", engine))
        for label, table in summarize(doc).items():
            meta = doc["sha256"], doc["trials"], doc["progress_trials"]
            check(campaign.setdefault(label, meta) == meta, ("different inputs or sample sizes", label))
            states = tables.setdefault(label, {})
            check(doc["state"] not in states, ("repeated campaign", label))
            states[doc["state"]] = table
    plots = {}
    for label, states in tables.items():
        count = campaign[label][2]
        if count and not campaign["celox_only"] and (label in BENCH["AXI"] or label.startswith("gpio-")):
            for suffix in ("", "-stacked"):
                plots[label + suffix + ".svg"] = chart(label, states, versions, count, bool(suffix))
    return tables, plots


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("measurements", nargs="+", type=Path)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    summary, charts = collect(json.loads(path.read_bytes()) for path in args.measurements)
    args.output.mkdir(parents=True)
    BENCH["write"](args.output / "summary.json", summary)
    for filename, svg in charts.items():
        (args.output / filename).write_text(svg)
