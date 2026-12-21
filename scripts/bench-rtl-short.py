#!/usr/bin/env python3
"""Compare short four-state RTLMeter tests from released Linux binaries.

Each executable starts from source in a fresh directory. Time process
launch through exit, including teardown for the one-cycle samples. Run
in the xezim development shell with PyYAML available to the interpreter.
Use --cases to limit the input set. The default reproduces the short
workloads in benchmarks/clock-progress/v0.17.0/short-runs.json.
"""

import argparse
import os
import platform
import runpy
import shutil
import signal
import statistics
import tempfile
from pathlib import Path

CLOCK = runpy.run_path(str(Path(__file__).with_name("bench-clock-progress.py")))
BENCH, RTL = CLOCK["BENCH"], CLOCK["RTL"]
check, write = CLOCK["check"], CLOCK["write"]
CASES = [*RTL["MANIFEST"]["cases"], *(k for k in BENCH["RTL_PROGRAMS"] if not k.endswith("-cmark"))]
MODES = {"previous": "tiered", "tiered": "tiered", "interpreter": "interpreter", "xezim": "vm"}
STATE = "four-state"


def order(trial):
    # A balanced Latin square. In four trials every engine runs once
    # in every position and follows every other engine once.
    names = tuple(MODES)
    return [names[(trial + offset) % 4] for offset in (0, 1, 3, 2)]


def command(name, spec, folder, binary, engine):
    cmd = BENCH["rtl_command"](name, spec, folder, binary, STATE, MODES[engine])
    if engine != "xezim":
        cmd.remove("--report")
    return list(map(str, cmd))


def validate(spec, phase, text, counter):
    marker = spec.get("successMarker", "TEST PASSED")
    if phase == "first":
        RTL["check_testbench"](text)
        check(counter.strip() == "1" and marker not in text, "expected exactly one cycle")
        check(text.splitlines().count("RTLMeter: +max_cycles reached, exiting") == 1, "missing cycle limit")
        return 1
    check(phase == "full", phase)
    cycles = RTL["accept"](text, counter, {"exitCode": 0, "timedOut": False}, spec["payload"], marker)
    if "iterations" in spec:
        check(text.splitlines().count(f"Iterations: {spec['iterations']}") == 1, "wrong iteration count")
    expected = spec["expectedCycles"]
    if isinstance(expected, dict):
        expected = expected[STATE]
    check(cycles == expected, f"expected {expected} cycles, got {cycles}")
    return cycles


def measure(dest, name, spec, phase, engine, binary, env):
    dest.mkdir()
    with tempfile.TemporaryDirectory(dir=dest) as tmp:
        folder = Path(tmp)
        cmd = command(name, spec, folder, binary, engine)
        write(dest / "cmd.json", cmd)
        try:
            raw, points, build, elapsed, peak = CLOCK["capture"](folder, [], cmd, env)
        finally:
            for leaf in ("output.log", "warnings.log", "_rtlmeter_cycles.txt"):
                if (folder / leaf).is_file():
                    shutil.copyfile(folder / leaf, dest / leaf)
    check(not points and not build and elapsed > 0 and peak["run"] > 0, "invalid sample")
    cycles = validate(spec, phase, raw.decode(errors="replace"), (dest / "_rtlmeter_cycles.txt").read_text())
    return dict(ns=elapsed, rss=peak["run"], cycles=cycles, output=RTL["sha"](dest / "output.log"))


def summarize(rows):
    samples = {}
    for row in rows:
        key = row["case"], row["engine"], row["phase"]
        samples.setdefault(key, []).append(row)
    summary = {}
    for (case, engine, phase), records in samples.items():
        (cycles,) = {r["cycles"] for r in records}
        values = summary.setdefault(case, {}).setdefault(engine, {})
        values[phase + "_cycles"] = cycles
        values[phase + "_mib"] = statistics.median(r["rss"] / 1024 for r in records)
        values[phase + "_ms"] = statistics.median(r["ns"] / 1e6 for r in records)
    return summary


def run(root, source, binaries, cases, trials):
    root.mkdir(parents=True)
    RTL["verify_source"](source)
    cpus = sorted(os.sched_getaffinity(0))
    env = {k: v for k, v in CLOCK["environment"]().items() if not k.startswith(("EVAL_", "CELOX_"))}
    tools = {}
    for name, binary in binaries.items():
        tool = "xezim" if name == "xezim" else "celox"
        tools[name] = CLOCK["tool_info"](tool, binary)
        if name != "interpreter":
            folder = root / name
            folder.mkdir()
            CLOCK["probe"](folder, tool, binary, STATE, len(cpus), env)
    script = Path(__file__)
    meta = dict(
        rtlmeter=RTL["MANIFEST"]["revision"], host=platform.platform(), cpus=cpus,
        timing_sha256=RTL["sha"](script.with_name("bench-clock-progress.py")),
        input_sha256=RTL["sha"](script.with_name("bench-runtime.py")), script=RTL["sha"](script),
        state=STATE, binaries=tools, runs=trials, cases=cases,
    )
    rows = []
    for name in cases:
        original = BENCH["rtl_specification"](name, source)
        for phase in ("first", "full"):
            spec = dict(original, maxCycles=1) if phase == "first" else original
            print(name, phase, flush=True)
            for trial in range(trials):
                for position, engine in enumerate(order(trial)):
                    dest = root / f"{name}-{phase}-{trial}-{engine}"
                    data = measure(dest, name, spec, phase, engine, binaries[engine], env)
                    rows.append(dict(
                        case=name, trial=trial, position=position, phase=phase,
                        engine=engine, source=spec["sourceSha256"], **data,
                    ))
                    write(dest / "result.json", rows[-1])
    RTL["verify_source"](source)
    summary = summarize(rows)
    write(root / "short-runs.json", {"meta": meta, "runs": rows, "summary": summary})
    for name, engines in summary.items():
        for phase in ("first", "full"):
            times = {engine: round(data[phase + "_ms"], 2) for engine, data in engines.items()}
            print(name, phase, times, "ms")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rtlmeter", type=Path, required=True)
    parser.add_argument("--previous", type=Path, required=True, help="Previous Celox CLI")
    parser.add_argument("--celox", type=Path, required=True, help="Current Celox CLI")
    parser.add_argument("--output", type=Path, required=True, help="New directory")
    parser.add_argument("--cases", nargs="+", choices=CASES, default=CASES)
    parser.add_argument("--trials", type=int, default=8, help="Repetitions per engine, a multiple of four")
    args = parser.parse_args()
    if args.trials < 4 or args.trials % 4:
        parser.error("--trials must be a positive multiple of four")
    if len(set(args.cases)) != len(args.cases):
        parser.error("duplicate cases")
    xe = shutil.which("xezim")
    if not xe:
        parser.error("xezim not found, run in the xezim shell")
    celox = args.celox.resolve(strict=True)
    binaries = dict(
        previous=args.previous.resolve(strict=True), tiered=celox, interpreter=celox, xezim=Path(xe).resolve()
    )
    signal.signal(signal.SIGALRM, CLOCK["deadline"])
    run(args.output.resolve(), args.rtlmeter.resolve(strict=True), binaries, args.cases, args.trials)


if __name__ == "__main__":
    main()
