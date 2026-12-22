#!/usr/bin/env python3
"""Run checked UVM tests from source on Linux, alternating the order of a pair.

Use a clean source cache and a new output directory for each campaign.
Use gpio for identical requests and tvip-fixed for matched AXI burst lengths,
addresses and data. See benchmarks/uvm/README.md for examples.
"""

import argparse
import json
import os
import platform
import re
import runpy
import shutil
import signal
import subprocess
import tempfile
from pathlib import Path

SCRIPT = Path(__file__).resolve()
ROOT = SCRIPT.parents[1]
HELPER = SCRIPT.with_suffix(".mjs")
BENCH = ROOT / "benchmarks/uvm"
CLOCK = runpy.run_path(str(SCRIPT.with_name("bench-clock-progress.py")))
check, write, sha = CLOCK["check"], CLOCK["write"], CLOCK["RTL"]["sha"]
MARK = re.compile(rb"^UVM_BENCH_CHECKED (\d+)\r?\n$")
SHORT = ("virtual-sequences", "bidir-get-put", "mbus")
AXI = ("tvip-axi", "tvip-fixed")
TRACKED = ("gpio", *AXI)
TOPS = {
    "virtual-sequences": ["top_tb"],
    "bidir-get-put": ["top_tb", "top_hdl"],
    "pipelined-get-put": ["top_tb", "top_hdl"],
    "tvip-axi": ["tvip_bench"],
}


def upstream(*args):
    return json.loads(subprocess.check_output(["node", HELPER, *args]))


def mbus_copy(directory, dest):
    """Keep the upstream sequencer alive until its tenth read response."""
    shutil.copytree(directory, dest)
    seq = dest / "pipelined_get_put/mbus_pipelined_agent/mbus_pipelined_seq.svh"
    text = seq.read_text()
    old = "while (read_count < 0)"
    check(text.count(old) == 1, "unexpected MBUS wait")
    seq.write_text(text.replace(old, "while (read_count < 10)"))


def tvip_copy(directory, dest):
    """Constrain the sample's sequence and its item in a private library."""
    shutil.copytree(directory, dest)
    block = (BENCH / "tvip_fixed.svh").read_text()
    for name, anchor in (("tvip_axi_item.svh", "class tvip_axi_master_item extends tvip_axi_item;"),
                         ("tvip_axi_master_access_sequence.svh", "  constraint c_valid_id {")):
        path = dest / name
        text = path.read_text()
        check(text.count(anchor) == 1, ("unexpected AXI class", name))
        insert = text.index(anchor)
        if anchor.startswith("class"):
            insert += len(anchor) + 1
        path.write_text(text[:insert] + block + "\n" + text[insert:])


def commands(name, suite, sources, engine, binary, state, model, jobs, items, observe):
    check(engine in CLOCK["ENGINES"][state], (engine, state))
    case = {"gpio": "bidir-get-put", "mbus": "pipelined-get-put", "tvip-fixed": "tvip-axi"}.get(name, name)
    spec = next(entry for entry in suite["cases"] if entry["name"] == case)
    directory = model.parent / "mbus" if name == "mbus" else sources / spec.get("directory", "")
    tops = TOPS[case]
    includes = [sources / "uvm/src", *(directory / p for p in spec.get("includes", []))]
    defines = ["UVM_NO_DPI", *spec.get("defines", [])]
    files = [includes[0] / "uvm_pkg.sv", *(directory / p for p in spec["files"])]
    plus = list(spec.get("plusargs", []))
    if name == "gpio":
        files.append(BENCH / "gpio.sv")
        plus += ["+UVM_TESTNAME=gpio_test", f"+items={items}"]
    if name in AXI:
        files += [ROOT / "conformance/upstream-uvm" / spec["monitor"], BENCH / "tvip.sv"]
    if name == "tvip-fixed":
        library = sources / "tvip-axi/src"
        def private(path):
            return model.parent / "tvip" / path.relative_to(library) if path.is_relative_to(library) else path
        includes = list(map(private, includes))
        files = [*map(private, files), BENCH / "tvip_fixed.sv"]
        tops = ["tvip_fixed"]
    if observe:
        check(name in TRACKED, name)
        plus.append("+progress")

    build = []
    if engine == "celox":
        cmd = [binary, "run", "--single-unit", f"--{state}", "--unlimited", "--no-checkpoint-on-signal"]
        cmd += [arg for top in tops for arg in ("--top", top)]
        cmd += [f"-I{p}" for p in includes] + [f"-D{d}" for d in defines] + files + plus
    else:
        inputs = [f"+incdir+{p}" for p in includes] + [f"+define+{d}" for d in defines] + files
        if engine == "verilator":
            build = [binary, "--binary", "--timing", "--assert", "-Wno-fatal", "-j", jobs,
                     "-MAKEFLAGS", "OPT_FAST=-O3", "--prefix", "Vbench", "--Mdir", model]
            # Selecting just top_tb would drop the clock, BFM and DUT on dual-top tests.
            if len(tops) == 1:
                build += ["--top-module", tops[0]]
            build += inputs
            cmd = [model / "Vbench", *plus]
        else:
            cmd = [binary, "--error-exit", "--max-time", "0"]
            cmd += [arg for top in tops for arg in ("-s", top)] + inputs + plus
    return list(map(str, build)), list(map(str, cmd))


def milestones(name, items):
    if name in AXI:
        return [1, *range(5, 121, 5)]
    check(name == "gpio" and items >= 16 and items % 16 == 0, (name, items))
    return sorted({n for n in (1, 64, 256, *range(items // 16, items + 1, items // 16)) if n <= items})


def gpio_checksum(items):
    # Independent expected result across all eight reads in each block.
    return sum((i * 0x9E3779B9) ^ 0xC001C0DE for i in range(items) if i % 16 < 8) & 0xFFFFFFFF


def axi_checksum():
    # Each channel covers all twenty addresses in all three scenarios.
    total = sum(3 * (0x1020304050000000 + address * 256 + i) for address in range(20) for i in range(128))
    return f"{total % 2**64:016x}"


def workload(name, text, items, engine):
    times = re.findall(r"^UVM_INFO .* @ (\d+): reporter \[UVM/REPORT/SERVER\]", text, re.M)
    check(len(times) == 1 and (int(times[0]) == 0) == (name == "virtual-sequences"), ("report time", times))
    result = {"report_time": int(times[0])}
    if name == "gpio":
        expected = f"UVM_BENCH_DONE items={items} sum={gpio_checksum(items):08x}"
        check([s for s in text.splitlines() if s.startswith("UVM_BENCH_DONE")] == [expected], "readback checksum")
        # The BFM takes 160 clocks per 16 items. The UVM report in this
        # design counts thousandths of a delay unit on Celox.
        scale = 1000 if engine == "celox" else 1
        check(int(times[0]) == (200 * items + 50) * scale, "wrong GPIO duration")
        result.update(items=items, checksum=expected.split("=")[-1])
    elif name in AXI:
        pattern = r"^AXI_BEATS aw=60 ar=60 wlast=60 w=(\d+)/(\d+) r=(\d+)/(\d+) completed=120$"
        beats = re.findall(pattern, text, re.M)
        check(len(beats) == 1 and text.count("AXI_BEATS") == 1, ("AXI totals", beats))
        w, expected_w, r, expected_r = map(int, beats[0])
        check(60 <= w == expected_w <= 60 * 256 and 60 <= r == expected_r <= 60 * 256, ("AXI lengths", beats))
        result.update(writes=60, reads=60, w_beats=w, r_beats=r)
        if name == "tvip-fixed":
            checksum = axi_checksum()
            expected = f"AXI_FIXED errors=0 wsum={checksum} rsum={checksum}"
            check(w == r == 60 * 128, "fixed burst lengths")
            check([s for s in text.splitlines() if s.startswith("AXI_FIXED")] == [expected], "fixed AXI payload")
            result.update(checksum=checksum)
    elif name == "virtual-sequences":
        deliveries = [len(re.findall(rf"^UVM_INFO .* \[{label}_DRIVER\] Received transaction ", text, re.M))
                      for label in "ABC"]
        check(deliveries == [12, 20, 5], ("deliveries", deliveries))
        result.update(deliveries=deliveries)
    elif name == "bidir-get-put":
        directions = re.findall(r"^ read_not_write:\s*([01])$", text, re.M)
        check(len(directions) == 40 and 0 < directions.count("1") < 40, "bus transaction count")
        check(directions.count("1") == text.count("READ WRITE MATCH"), "readback count")
        result.update(writes=directions.count("0"), reads=directions.count("1"))
    elif name == "mbus":
        pattern = r"@@t_seq_([1-4]) \[\] (write|read) \(i = (\d+)\)"
        events = re.findall(pattern, text)
        expected = [(str(seq), action, str(i)) for seq in range(1, 5) for action in ("read", "write") for i in range(10)]
        check(sorted(events) == expected, "expected 10 writes and 10 reads from each MBUS sequence")
        result.update(writes=40, reads=40)
    return result


def validate(folder, name, engine, items, observe, points, build, elapsed):
    text = (folder / "output.log").read_text()
    warnings = (folder / "warnings.log").read_text()
    check(not re.search(r"(?m)^(UVM_ERROR|UVM_FATAL|%Error|Simulation error:)", warnings), "simulator error")
    check("UVM-1.2" in text.splitlines(), "unexpected UVM version")
    case = {"mbus": "pipelined-get-put", "tvip-fixed": "tvip-axi"}.get(name, name)
    counts = upstream("verify", folder, case)
    expected = milestones(name, items) if observe else []
    check([p for p, t in points] == expected and text.count("UVM_BENCH_CHECKED") == len(expected), "progress")
    stamps = [build, *(t for p, t in points), elapsed]
    check(all(a < b for a, b in zip(stamps, stamps[1:])), "non-monotonic progress")
    return dict(counts=counts, **workload(name, text, items, engine))


def sample(folder, name, engine, binary, state, suite, sources, jobs, items, observe, env):
    folder.mkdir()
    if name == "mbus":
        spec = next(entry for entry in suite["cases"] if entry["name"] == "pipelined-get-put")
        mbus_copy(sources / spec["directory"], folder / "mbus")
    elif name == "tvip-fixed":
        tvip_copy(sources / "tvip-axi/src", folder / "tvip")
    with tempfile.TemporaryDirectory(dir=folder) as tmp:
        build, cmd = commands(name, suite, sources, engine, binary, state, Path(tmp), jobs, items, observe)
        write(folder / "commands.json", [build, cmd])
        _, points, build_ns, elapsed, peak = CLOCK["capture"](folder, build, cmd, env, marker=MARK)
    checked = validate(folder, name, engine, items, observe, points, build_ns, elapsed)
    return dict(case=name, engine=engine, observed=observe, points=points, build_ns=build_ns,
                elapsed_ns=elapsed, peak_rss_kib=peak, output_sha256=sha(folder / "output.log"), **checked)


def run(args):
    output = args.output.resolve()
    output.mkdir(parents=True)
    sources = args.sources.resolve()
    suite = upstream("prepare", sources)
    cpus, cores = CLOCK["cpu_topology"]()
    env = CLOCK["environment"]()
    binaries = {"celox": args.celox.resolve(strict=True)}
    if not args.celox_only:
        other = CLOCK["ENGINES"][args.state][1]
        path = shutil.which(other)
        check(path, f"{other} not found")
        binaries[other] = Path(path).resolve()
    engines = tuple(binaries)
    versions = {key: CLOCK["tool_info"](key, binary) for key, binary in binaries.items()}
    probes = {key: CLOCK["probe"](output, key, binary, args.state, len(cpus), env)
              for key, binary in binaries.items()}
    files = [SCRIPT, HELPER, SCRIPT.with_name("bench-clock-progress.py"), SCRIPT.with_name("run-upstream-uvm.mjs"),
             ROOT / "conformance/upstream-uvm/suite.json", ROOT / "conformance/upstream-uvm/tvip_axi_monitor.sv",
             BENCH / "gpio.sv", BENCH / "tvip.sv", BENCH / "tvip_fixed.sv", BENCH / "tvip_fixed.svh"]
    results = dict(versions=versions, host=platform.platform(), cpus=cpus, cores=cores, jobs=len(cpus),
                   sources=suite["sources"], sha256={str(p.relative_to(ROOT)): sha(p) for p in files},
                   state=args.state, celox_only=args.celox_only, probes=probes, cases=args.cases, trials=args.trials,
                   progress_trials=args.progress_trials, items=args.items, runs=[])
    for name in args.cases:
        for observe, count in [(False, args.trials), (True, args.progress_trials if name in TRACKED else 0)]:
            for trial, order in enumerate(CLOCK["orders"](engines, count), start=1):
                for engine in order:
                    tag = f"{name}-{engine}-{'progress' if observe else 'plain'}-{trial}"
                    print("Running", tag, flush=True)
                    row = sample(output / tag, name, engine, binaries[engine], args.state, suite, sources,
                                 len(cpus), args.items, observe, env)
                    row["trial"] = trial
                    results["runs"].append(row)
                    print("Validated", tag, f"{row['elapsed_ns'] / 1e9:.3f}s", flush=True)
                    write(output / "measurements.json", results)
    check(upstream("prepare", sources) == suite, "source revision changed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--celox", required=True, type=Path)
    parser.add_argument("--celox-only", action="store_true", help="Measure one Celox build without an external tool")
    parser.add_argument("--state", required=True, choices=CLOCK["ENGINES"])
    parser.add_argument("--sources", type=Path, required=True, help="Reusable pinned checkout directory")
    parser.add_argument("--output", type=Path, required=True, help="New results directory")
    parser.add_argument("--cases", nargs="+", choices=(*SHORT, *TRACKED), default=[*SHORT, "gpio"])
    parser.add_argument("--items", type=int, default=8192, help="GPIO request count, a multiple of 16")
    parser.add_argument("--trials", type=int, default=4)
    parser.add_argument("--progress-trials", type=int, default=4, help="Instrumented GPIO or TVIP runs per tool")
    args = parser.parse_args()
    if args.items < 16 or args.items % 16 or args.items > 2**31 - 1:
        parser.error("--items must be a positive multiple of 16 within a signed int")
    if len(set(args.cases)) != len(args.cases) or args.trials < 1 or args.progress_trials < 0:
        parser.error("choose distinct cases, positive trials and non-negative progress trials")
    signal.signal(signal.SIGALRM, CLOCK["deadline"])
    run(args)


if __name__ == "__main__":
    main()
