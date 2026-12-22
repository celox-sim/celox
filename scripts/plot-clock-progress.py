#!/usr/bin/env python3
"""Plot clock progress from measurements.json files.

Pass both state models to compare them side by side. With only two-state
measurements, compare elapsed time from launch and from the first clock.
"""

import argparse
import html
import itertools
import json
import math
import runpy
import statistics
from pathlib import Path

BLUE = "#2646bb"
ORANGE = "#ae4606"
INK = "#132439"
MUTED = "#475970"
ENGINES = {"celox": "Celox", "verilator": "Verilator", "xezim": "xezim"}
PANELS = [("Two-state", "verilator"), ("Four-state", "xezim")]

BENCH = runpy.run_path(str(Path(__file__).with_name("bench-clock-progress.py")))
check = BENCH["check"]


def distribution(values):
    return {"median": statistics.median(values), "lo": min(values), "hi": max(values)}


def metrics(row, iterations=None):
    data = {
        "wall": row["elapsed_ns"] / 1e9,
        "peak_mib": max(row["peak_rss_kib"].values()) / 1024,
        "run_mib": row["peak_rss_kib"]["run"] / 1024,
        "build_mib": row["peak_rss_kib"].get("build", 0) / 1024,
        "build": row["build_ns"] / 1e9,
        "execute": (row["elapsed_ns"] - row["build_ns"]) / 1e9,
    }
    # Use complete marker intervals so both ends of the rate measurement
    # land on periodic markers, independent of the final partial interval.
    if row["observed"]:
        pts = dict(row["points"])
        last = max(pts)
        # UVM progress probes include both the halfway point and the end.
        step = BENCH["marker_interval"](iterations) if iterations is not None else 1
        start = last // (2 * step) * step
        stop = last // step * step
        data.update(
            first=pts[1] / 1e9,
            final=pts[last] / 1e9,
            active=(pts[last] - pts[1]) / 1e9,
            active_hz=(last - 1) * 1e9 / (pts[last] - pts[1]),
            late_hz=(stop - start) * 1e9 / (pts[stop] - pts[start]),
        )
    return data


def summarize(items, iterations=None):
    values = [metrics(r, iterations) for r in items]
    result = {k: distribution([v[k] for v in values]) for k in values[0]}
    if items[0]["observed"]:
        marks = [r["points"] for r in items]
        med = statistics.median
        result["points"] = [
            [
                m[0][0],
                med([p[1] for p in m]) / 1e9,
                med([p[1] - stamps[0][1] for p, stamps in zip(m, marks, strict=True)]) / 1e9,
            ]
            for m in zip(*marks, strict=True)
        ]
    return result


def validate_run(row, data, origins):
    cpu = row["cpu"]
    observed = row["observed"]
    key = (cpu, row["engine"], observed, row["sample"])
    end, cost = BENCH["reference_counts"](cpu, data["iterations"])
    check(row["mode"] == data["state"], key)
    check(row["firmware_cycles"] == cost and row["final_counter"] in (end, end + 1), key)
    check(row["crc"] == BENCH["reference_checksums"](data["iterations"]), key)
    rss = row["peak_rss_kib"]
    phases = {"build", "run"} if row["engine"] == "verilator" else {"run"}
    check(set(rss) == phases and all(size > 0 for size in rss.values()), key)
    check(row["finish_ns"] == (10 * end + 5 if observed else None), key)
    for field in ("source_sha256", "monitor_sha256"):
        identity = (cpu, field, observed if field == "monitor_sha256" else None)
        check(row[field] == origins.setdefault(identity, row[field]), f"Inconsistent {field} for {key}")
    clocks = BENCH["milestones"](end, data["iterations"]) if observed else []
    check([n for n, t in row["points"]] == clocks, key)
    check(bool(row["monitor_sha256"]) == observed, key)
    check((row["build_ns"] > 0) if row["engine"] == "verilator" else row["build_ns"] == 0, key)
    times = [row["build_ns"], *[t for n, t in row["points"]], row["elapsed_ns"]]
    check(all(a < b for a, b in itertools.pairwise(times)), key)
    return key


def aggregate(data, engines, origins):
    pending = {}
    for row in data["runs"]:
        check(row["cpu"] in data["designs"] and row["engine"] in engines, "Unexpected sample")
        key = validate_run(row, data, origins)
        check(key not in pending, f"Duplicate sample {key}")
        pending[key] = row

    def samples(cpu, engine, monitor):
        count = data["observed_samples" if monitor else "plain_samples"]
        check(count > 0, "Missing samples")
        rows = []
        for i in range(1, count + 1):
            key = (cpu, engine, monitor, i)
            check(key in pending, f"Missing sample {key}")
            rows.append(pending.pop(key))
        return summarize(rows, data["iterations"])

    table = {}
    for cpu in data["designs"]:
        table[cpu] = {
            engine: {"progress": samples(cpu, engine, True), "plain": samples(cpu, engine, False)}
            for engine in engines
        }
    check(not pending, "Extra samples")
    return table


def pair(two, four):
    """Reject mixed machines, state models, binaries or incomplete sample sets."""
    for key in (
        "designs",
        "iterations",
        "rtlmeter",
        "cpu",
        "arch",
        "system",
        "kernel",
        "cpus",
        "cores",
        "jobs",
        "observed_samples",
        "plain_samples",
    ):
        check(two[key] == four[key], f"Incompatible {key}")
    check(two["versions"]["celox"] == four["versions"]["celox"], "Different Celox builds")
    origins = {}
    return [series(two, "two-state", origins), series(four, "four-state", origins)]


def series(data, state, origins):
    designs = data["designs"]
    check(designs and len(set(designs)) == len(designs), "Missing or duplicate design")
    check(set(designs) <= set(BENCH["CLOCKS"]), "Unexpected design")
    check(data["state"] == state, state)
    engines = BENCH["ENGINES"][state]
    check(set(data["versions"]) == set(engines), "Unexpected engine versions")
    probe = "a=x z=z" if state == "four-state" else "a=0 z=0"
    check(data["probes"] == dict.fromkeys(engines, probe), "State probe mismatch")
    return aggregate(data, engines, origins)


def ticks(high, target=5):
    base = 10 ** math.floor(math.log10(high / target))
    step = next(i * base for i in (1, 2, 2.5, 4, 5, 10) if i * base >= high / target)
    return [i * step for i in range(math.ceil(high / step) + 1)]


def duration(dt):
    return f"{dt * 1000:.0f} ms" if dt < 1 else f"{dt:.2f} s" if dt < 10 else f"{dt:.1f} s"


def scale(start, end, maximum):
    def project(value):
        return start + (end - start) * value / maximum

    return project


def plot(cpu, tables, iterations, samples, versions, running=False, *, stacked=False):
    panels = [(label, other, table, running) for (label, other), table in zip(PANELS, tables, strict=True)]
    return render(cpu, panels, iterations, samples, versions, stacked)


def plot_two_state(cpu, table, iterations, samples, versions, *, stacked=False):
    panels = [
        ("From launch", "verilator", table, False),
        ("From first clock", "verilator", table, True),
    ]
    return render(cpu, panels, iterations, samples, versions, stacked)


def render(cpu, panels, iterations, samples, versions, stacked):
    last = {v["progress"]["points"][-1][0] for _, _, table, _ in panels for v in table.values()}
    (clocks,) = last
    title = f"XuanTie {cpu.upper()} · CoreMark"
    origins = {running for _, _, _, running in panels}
    if len(origins) > 1:
        mode = "Two-state, both time origins"
    else:
        mode = "Time since first clock" if origins == {True} else "Time from launch"
    notes = (
        "Each trace starts at its first completed clock."
        if origins == {True}
        else "Includes a fresh Verilator build each time."
    )
    caption = f"{samples} run{'s' if samples != 1 else ''} per tool  ·  {notes}"
    subtitle = f"{iterations} iteration{'s' if iterations != 1 else ''}  /  {clocks:,} cycles"
    if len(origins) > 1:
        subtitle = f"Two-state  /  {subtitle}"
    unit = 1e6 if clocks >= 1e6 else 1e3
    return render_panels(panels, versions, stacked, title=title, subtitle=subtitle, mode=mode,
                         caption=caption, end=clocks, unit=unit, noun="clock", rate="cy/s",
                         axis="Cycles (millions)" if unit == 1e6 else "Cycles (thousands)",
                         description="Cumulative clock cycles", plural="cycles")


def render_panels(panels, versions, stacked, *, title, subtitle, mode, caption, end, unit,
                  noun, rate, axis, description, plural):
    width, height = (552, 1116) if stacked else (1088, 578)
    result = [
        (
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" '
            'role="img" aria-labelledby="title desc">'
        ),
        f'<title id="title">{html.escape(title)} — {mode}</title>',
        (
            f'<desc id="desc">{description} by elapsed time in seconds. {caption} '
            f"A higher line means more {plural} completed.</desc>"
        ),
        '<style>text {font-family: Inter,Arial,"Liberation Sans",sans-serif;font-variant-numeric: tabular-nums}</style>',
        f'<rect width="{width}" height="{height}" rx="16" fill="#f5f8fc"/>',
    ]
    add = result.append

    def text(x, y, s, size=16, anchor="start", color=INK, weight=400):
        add(
            f'<text x="{x:g}" y="{y:g}" font-size="{size}" font-weight="{weight}" fill="{color}" '
            f'text-anchor="{anchor}">{html.escape(str(s))}</text>'
        )

    def rule(x1, y1, x2, y2, color="#dde4ed", width=1):
        add(f'<path d="M{x1:g} {y1:g}L{x2:g} {y2:g}" stroke="{color}" stroke-width="{width}"/>')

    text(28, 41, title, 27, weight=700)
    tools = "   /   ".join(f"{ENGINES[k]} {v}" for k, v in versions.items())
    if stacked:
        text(28, 73, subtitle, 19, color=MUTED, weight=500)
        text(28, height - 49, caption, 15, color=MUTED)
        text(28, height - 23, tools, 15, color=MUTED)
    else:
        text(width - 28, 40, subtitle, 19, "end", MUTED, 500)
        text(28, height - 23, caption, 15, color=MUTED)
        text(width - 28, height - 23, tools, 15, "end", MUTED)
    ys = ticks(end / unit)
    for panel, (label, other, table, running) in enumerate(panels):
        stamp = 2 if running else 1
        mode = f"Time since first {noun}" if running else "Time from launch"
        # Move the complete panel so both layouts share scales and point coordinates.
        x, y = (0, 32 + panel * 479) if stacked else (panel * 536, 0)
        add(f'<g transform="translate({x} {y})">')
        ox = 17
        add(f'<rect x="{ox}" y="64" width="518" height="463" rx="12" fill="#fff" stroke="#dce5ef"/>')
        text(ox + 24, 99, label, 22, weight=700)
        text(ox + 492, 98, axis, 16, "end", MUTED)
        xmax = max(r["progress"]["points"][-1][stamp] for r in table.values())
        xs = ticks(xmax)
        left, right, top, bottom = ox + 61, ox + 488, 127, 321

        x_at = scale(left, right, xs[-1])
        y_at = scale(bottom, top, unit * ys[-1])
        for y in ys:
            rule(left, y_at(y * unit), right, y_at(y * unit), "#cad5e2" if y == 0 else "#e4eaf1")
            text(left - 11, y_at(y * unit) + 5, f"{y:g}", 15, "end", MUTED)
        for x in xs:
            rule(x_at(x), bottom, x_at(x), bottom + 5, "#aab9cb")
            text(x_at(x), bottom + 23, f"{x:g}", 15, "middle", MUTED)
        text((left + right) / 2, 371, mode + " (seconds)", 16, "middle", MUTED)

        rule(ox + 22, 390, ox + 496, 390)
        text(ox + 24, 416, "Simulator", 15, color=MUTED)
        for pos, heading in (
            (235, f"First {noun}"),
            (356, "Run time" if running else f"Last {noun}"),
            (493, f"2nd half ({rate})"),
        ):
            text(ox + pos, 416, heading, 15, "end", MUTED)
        for i, (name, color) in enumerate([("celox", BLUE), (other, ORANGE)]):
            pg = table[name]["progress"]
            pts = [(x_at(p[stamp]), y_at(p[0])) for p in pg["points"]]
            points = " ".join(f"{x:.2f},{y:.2f}" for x, y in [(left, bottom), *pts])
            y = 454 + i * 42
            dash = ' stroke-dasharray="9 6"' if i else ""
            add(
                f'<polyline points="{points}" fill="none" stroke="{color}" stroke-width="3.5" '
                f'stroke-linejoin="round"{dash}/>'
            )
            x0, y0 = pts[-1]
            add(
                f'<circle cx="{x0:.2f}" cy="{y0:.2f}" r="5.5" fill="{color}" stroke="#fff" stroke-width="1.5"/>'
            )
            add(f'<path d="M{ox + 24} {y - 6}h31" stroke="{color}" stroke-width="3.5"{dash}/>')
            text(ox + 65, y, ENGINES[name], 18, color=color, weight=700)
            text(ox + 235, y, duration(pg["first"]["median"]), 18, "end", INK, 500)
            text(ox + 356, y, duration(pg["active" if running else "final"]["median"]), 18, "end", INK, 500)
            per_second = pg["late_hz"]["median"]
            speed = f"{per_second:,.0f}" if per_second >= 10 else f"{per_second:.2f}"
            text(ox + 493, y, speed, 18, "end", INK, 500)
        add("</g>")
    add("</svg>")
    return "\n".join(result) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("two", type=Path)
    parser.add_argument("four", type=Path, nargs="?", help="Optional four-state measurements")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    two = json.loads(args.two.read_text())
    if args.four:
        four = json.loads(args.four.read_text())
        inputs = [two, four]
        data = pair(two, four)
    else:
        inputs = [two]
        data = [series(two, "two-state", {})]
    versions = {}
    for doc in inputs:
        for name, tool in doc["versions"].items():
            versions[name] = tool["version"].split()[2 if name == "xezim" else 1]
    args.output.mkdir()
    for doc, result in zip(inputs, data, strict=True):
        (args.output / (doc["state"] + "-summary.json")).write_text(
            json.dumps(result, indent=2, sort_keys=True) + "\n"
        )
    for cpu in two["designs"]:
        tables = [t[cpu] for t in data]
        settings = (two["iterations"], two["observed_samples"], versions)
        for stacked in (False, True):
            suffix = "-stacked" if stacked else ""
            if not args.four:
                svg = plot_two_state(cpu, tables[0], *settings, stacked=stacked)
                (args.output / f"{cpu}{suffix}.svg").write_text(svg)
                continue
            for running in (False, True):
                svg = plot(cpu, tables, *settings, running=running, stacked=stacked)
                origin = "-active" if running else ""
                (args.output / f"{cpu}{origin}{suffix}.svg").write_text(svg)
