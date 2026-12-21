#!/usr/bin/env python3
"""Linux process and warmed simulation benchmarks for two Celox checkouts.

Build the same crates/celox/examples/runtime_probe.rs in both worktrees with
cargo build --release --locked -p celox --bin celox --example runtime_probe
Then use scripts/bench-runtime.py --baseline OLD --candidate NEW --output result.json
Use nix develop .#xezim --command for the optional --xezim comparisons.
Use --rtl-state four-state for xezim on RTLMeter and --rtl-interpreter
to time the candidate's direct interpreter separately from tiered execution.
Use --suites fanout for 96 counters driven through private clock copies.
Use --suites rtlmeter-first rtlmeter to measure startup through one clock
cycle and the complete, checked workload in separate processes.
For longer CPU runs use --rtl-cases e902-memcpy e906-memcpy c906-memcpy
e203-dhry. These run one firmware iteration through the upstream testbench.
Pair e902-memcpy with e902-memcpy-32 to measure the additional 31 copies.
Use --rtl-cases e902-cmark e906-cmark c906-cmark for longer CoreMark firmware runs.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import resource
import runpy
import shutil
import signal
import statistics
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
START = runpy.run_path(str(ROOT / "scripts/bench-interpreter-startup.py"))
RTL = START["BENCH"]
RTL_SUITES = ("rtlmeter-first", "rtlmeter")
# Keep these independent of the published cold-start and steady-state
# campaigns. Use the same source revision, configuration and clock as hello.
RTL_PROGRAMS = {
    "e902-memcpy": (24099, "Memory copy for 1024 bytes cost 902 CPU cycles!"),
    "e902-memcpy-32": (52340, "Memory copy for 1024 bytes cost 902 CPU cycles!"),
    "e906-memcpy": (32169, "Memory copy for 1024 bytes cost 1023 CPU cycles!"),
    "c906-memcpy": (19221, "Memory copy for 1024 bytes cost 3512 CPU cycles!"),
    "e203-dhry": (31827, "Run time = 708 clocks for 1 Dhrystones"),
    "e902-cmark": (511995, "CoreMark has been run 1 times, one times cost 461974 cycles !"),
    "e906-cmark": (356423, "CoreMark has been run 1 times, one times cost 309849 cycles !"),
    "c906-cmark": (357913, "CoreMark has been run 1 times, one times cost 295294 cycles !"),
}
MODES = ("tiered", "interpreter")
VERSIONS = ("baseline", "candidate")
STEADY = ("counter", "bank64", "nba", "fifo", "lcg")


def startup_designs(size):
    yield from START["designs"](size)
    fifo = (ROOT / "crates/celox/testdata/verilator/Fifo.sv").read_text()
    yield "fifo", "`timescale 1ns/1ns\n" + fifo + """
module tb;
    bit clk, rst, push, pop;
    wire [7:0] data;
    wire empty, full;
    wire [4:0] used;
    Top dut(clk, rst, push, 8'h5a, pop, data, empty, full, used);
    always #5 clk = ~clk;
    initial begin
        #10;
        if (empty !== 1 || used !== 0) $fatal(1, "reset");
        rst = 1; push = 1;
        #10;
        if (empty !== 0 || used !== 1) $fatal(1, "push");
        push = 0; pop = 1;
        #10;
        if (empty !== 1 || used !== 0) $fatal(1, "pop");
        $display("STATE PROBE PASSED");
        $finish;
    end
endmodule
"""


def counter(cycles):
    # Same clock and datapath at all lengths. The final read is one tick
    # past the falling edge, when all writes for that cycle have settled.
    return f"""`timescale 1ns/1ns
module tb;
    bit clk;
    bit [15:0] q;
    always #5 clk = ~clk;
    always_ff @(posedge clk) q <= q + 16'd1;
    wire [15:0] y = q ^ 16'h5a5a;
    initial begin
        #(64'd{10 * cycles + 1});
        $display("RESULT %0d %0d", q, y);
        $finish;
    end
endmodule
"""


def clock_fanout(cycles):
    """One private copy of the same clock per counter, across module ports."""
    source = ["""`timescale 1ns/1ns
module clkbuf(input wire c, output wire d);
    assign d = c;
endmodule
module leaf(input wire clk, input wire [31:0] step, output wire [31:0] result);
    wire gated;
    clkbuf bufclk(clk, gated);
    int r = 0;
    always @(posedge gated) r <= r + step;
    assign result = r;
endmodule
module tb;
    logic clk = 0;
    always #2 clk = ~clk;
"""]
    checks = []
    for i in range(96):
        source.append(f"    wire [31:0] r{i}; leaf u{i}(clk, 32'd{i + 1}, r{i});")
        checks.append(f'        if (r{i} !== {cycles * (i + 1)}) $fatal(1, "counter {i}");')
    # Inspect every output one tick after the last falling edge.
    source.extend(["    initial begin", f"        #{4 * cycles + 1};", *checks,
                   '        $display("FANOUT PASS");', "        $finish;", "    end", "endmodule"])
    return "\n".join(source) + "\n"


def checked_counter(stdout, cycles):
    q = cycles & 65535
    if stdout.splitlines().count(f"RESULT {q} {q ^ 0x5a5a}") != 1:
        raise ValueError("wrong counter result")


def parse_steady(stdout):
    data = json.loads(stdout)
    windows = data["window_ns"]
    n = data["cycles"]
    if n < 1 or len(windows) != 5 or min(windows) <= 0 or data["failed"]:
        raise ValueError("invalid steady-state measurement")
    slots = data["compiled_slots"] + data["reference_steps"]
    if slots != 2 * n * len(windows):
        raise ValueError(f"expected two slots per cycle, got {slots} slots for {n} x 5 cycles")
    return dict(data, ns_per_cycle=statistics.median(windows) / n,
                compiled_pct=100 * data["compiled_slots"] / slots)


def report(text):
    fields = {}
    match = re.search(r"^CELOX_JIT_CONFIG mode=(\w+)", text, re.M)
    if match:
        fields["jit"] = match[1]
    for line in text.splitlines():
        if line.startswith(("CELOX_TEST_TIMING ", "CELOX_SCHEDULER phase=finished ")):
            fields.update({k: int(v) for k, v in re.findall(
                r"\b(compile_ns|execute_ns|compiled_slots|total_slots|reference_steps)=(\d+)", line)})
        if line.startswith("CELOX_TEST_COUNTERS "):
            # Hardware counters for the executing thread, distinct from RTL clocks.
            for name, value in re.findall(r"\b(instructions|cycles)=(\d+)", line):
                fields["cpu_" + name] = int(value)
        if line.startswith("CELOX_HOTSPOT_STATS "):
            fields.update({k: int(v) for k, v in re.findall(
                r"\b(compiled_entries|failed_entries|rejected_entries|code_bytes)=(\d+)", line)})
    if fields.get("failed_entries"):
        raise ValueError("JIT compilation failed")
    if not {"compile_ns", "execute_ns", "compiled_slots", "total_slots"} <= fields.keys():
        raise ValueError("incomplete Celox timing report")
    return fields


def execute(command, cwd, env, timeout, memory=False):
    # Python's pre-exec footprint can raise wait4().ru_maxrss of tiny commands.
    # Use GNU time as a small parent only in separate, untimed memory trials.
    if memory:
        command = ["/usr/bin/time", "-o", "rss", "-f", "%M", *command]
    before = START["cpu_ms"]()
    start = time.perf_counter_ns()
    child = subprocess.Popen(command, cwd=cwd, env=env, stdout=subprocess.PIPE,
                             stderr=subprocess.STDOUT, start_new_session=True)
    try:
        output = child.communicate(timeout=timeout)[0]
    except subprocess.TimeoutExpired:
        os.killpg(child.pid, signal.SIGKILL)
        child.communicate()
        raise ValueError(f"timeout after {timeout}s") from None
    elapsed = time.perf_counter_ns() - start
    cpu_ms = START["cpu_ms"]() - before
    text = output.decode(errors="replace")
    if child.returncode:
        excerpt = text if len(text) <= 1600 else text[:1000] + "\n...\n" + text[-600:]
        raise ValueError(f"exit {child.returncode}: {excerpt}")
    measurements = ({"peak_kib": int((cwd / "rss").read_text())} if memory
                    else {"wall_ms": elapsed / 1e6, "cpu_ms": cpu_ms})
    return text, measurements


def rtl_command(name, spec, cwd, binary, state, mode):
    files = cwd / "sources.f"
    files.write_text("".join(json.dumps(str(p)) + "\n" for p in spec["sources"]))
    for path in spec["files"]:
        shutil.copyfile(path, cwd / path.name)
    plusargs = [*spec["args"], f'+max_cycles={spec["maxCycles"]}']
    if mode == "vm":
        command = RTL["commands"]("xezim", state, spec, files, cwd, {"xezim": binary}, plusargs)[0]
        # Pass the original source paths directly. Celox's response file
        # uses JSON quoting. Keep paths with spaces as individual arguments.
        i = command.index("-f")
        command[i:i + 2] = spec["sources"]
        if name == "servant":
            command.insert(1, "--relax-use-before-decl")
        return command
    command = RTL["commands"]("celox", state, spec, files, cwd, {"celox": binary}, plusargs)[0]
    # Only the hotspot control overrides the default JIT policy.
    backend = command.index("--backend") + 1
    if mode == "hotspot":
        command[backend + 1:backend + 1] = ["--jit", "hotspot"]
    elif mode == "interpreter":
        command[backend] = mode
    elif mode != "tiered":
        raise ValueError(f"unexpected Celox benchmark mode for {name}: {mode}")
    return command


def sample(args, suite, case, data, version, mode, memory, env):
    with tempfile.TemporaryDirectory(prefix="celox-profile-") as tmp:
        cwd = Path(tmp)
        if version == "xezim":
            if suite in RTL_SUITES:
                command = rtl_command(case, data, cwd, args.xezim, args.rtl_state, mode)
            else:
                command = [args.xezim, "--error-exit", "-s", "tb", "tb.sv"]
        else:
            binaries = getattr(args, version) / "target" / args.profile
            binary = binaries / "celox"
            if suite == "steady":
                command = [binaries / "examples/runtime_probe", case, mode, str(args.window_ms)]
            elif suite in RTL_SUITES:
                command = rtl_command(case, data, cwd, binary, args.rtl_state, mode)
            else:
                command = [binary, "run", "--top", "tb", "--backend", mode, "--threads", "1",
                           "-O", "O2", "--four-state", "--unlimited", "--no-checkpoint-on-signal"]
                if suite in ("length", "fanout"):
                    command.append("--report")
                command.append("tb.sv")
        if suite in ("startup", "length", "fanout"):
            (cwd / "tb.sv").write_text(data)
        text, row = execute(command, cwd, env, args.timeout, memory)
        if suite == "startup":
            if text.splitlines().count("STATE PROBE PASSED") != 1:
                raise ValueError(f"startup check failed: {text[-500:]}")
        elif suite == "steady":
            row.update(parse_steady(text))
        elif suite in ("length", "fanout"):
            if suite == "length":
                checked_counter(text, int(case))
            elif text.splitlines().count("FANOUT PASS") != 1:
                raise ValueError("clock fanout check failed")
            if version != "xezim":
                row.update(report(text))
        elif suite in RTL_SUITES:
            count = (cwd / "_rtlmeter_cycles.txt").read_text()
            marker = data.get("successMarker", "TEST PASSED")
            if suite == "rtlmeter-first":
                RTL["check_testbench"](text)
                if (count.strip() != "1" or marker in text
                        or "RTLMeter: +max_cycles reached, exiting" not in text):
                    raise ValueError("expected RTLMeter to stop after one cycle")
                row["cycles"] = 1
            else:
                cycles = RTL["accept"](text, count, {"exitCode": 0, "timedOut": False},
                                       data["payload"], marker)
                if "iterations" in data:
                    banner = f"Iterations: {data['iterations']}"
                    if text.splitlines().count(banner) != 1:
                        raise ValueError(f"expected firmware output {banner}")
                if data.get("test") == "cmark":
                    check_coremark(text)
                expected = data["expectedCycles"]
                if isinstance(expected, dict):
                    expected = expected[args.rtl_state]
                if cycles != expected:
                    raise ValueError(f"expected {expected} cycles, got {cycles}")
                row["cycles"] = cycles
            if version != "xezim":
                row.update(report(text))
        return row


def coremark_checksums(final_crc):
    # The pinned images share the same seeds. The final CRC depends on
    # the number of iterations. Historical cases use a single iteration.
    return [("seedcrc", "0xe9f5"), ("[0]crclist", "0xe714"), ("[0]crcmatrix", "0x1fd7"),
            ("[0]crcstate", "0x8e3a"), ("[0]crcfinal", final_crc)]


def check_coremark(text, *, final_crc="0xe714"):
    lines = text.splitlines()
    checksums = [tuple(part.strip() for part in line.split(":", 1)) for line in lines
                 if re.match(r"^\s*(seedcrc|\[\d+\]crc)", line)]
    expected = coremark_checksums(final_crc)
    if (checksums != expected
            or sum(line.startswith("Correct operation validated.") for line in lines) != 1
            or re.search(r"ERROR!|Errors detected", text, re.I)):
        raise ValueError("CoreMark firmware failed validation")


def rtl_specification(name, source):
    if name not in RTL_PROGRAMS:
        return RTL["specification"](name, source)
    cpu, test, *repeat = name.split("-")
    iterations = int(repeat[0]) if repeat else 1
    original = RTL["MANIFEST"]["cases"][cpu]
    cycles, output = RTL_PROGRAMS[name]
    # Let specification() resolve the program's own memory images from
    # descriptor.yaml and fingerprint them along with the RTL.
    spec = {key: original[key] for key in ("design", "configuration", "successMarker")
            if key in original}
    spec.update(test=test, iterations=iterations, args=[f"+iterations={iterations}"], expectedCycles=cycles,
                maxCycles=600000 if test == "cmark" else 65536, payload=output)
    return RTL["specification"](name, source, {"cases": {name: spec}})


def cases(args):
    if "startup" in args.suites:
        for case, source in startup_designs(args.size):
            yield "startup", case, source, args.startup_samples
    if "length" in args.suites:
        for cycles in (1000, 100000, 1000000):
            yield "length", str(cycles), counter(cycles), args.samples
    if "fanout" in args.suites:
        for cycles in (1000, 50000):
            yield "fanout", str(cycles), clock_fanout(cycles), args.samples
    if "steady" in args.suites:
        for case in STEADY:
            yield "steady", case, None, args.samples
    if set(args.suites).intersection(RTL_SUITES):
        RTL["verify_source"](args.rtlmeter)
        for name in args.rtl_cases:
            spec = rtl_specification(name, args.rtlmeter)
            if "rtlmeter-first" in args.suites:
                yield "rtlmeter-first", name, dict(spec, maxCycles=1), args.rtl_samples
            if "rtlmeter" in args.suites:
                yield "rtlmeter", name, spec, args.rtl_samples


def engines(suite, xezim, rtl_state=None, rtl_interpreter=False):
    modes = MODES if suite in ("startup", "steady") else ("tiered",)
    pairs = [(version, mode) for mode in modes for version in VERSIONS]
    if suite in ("startup", "length", "fanout") and xezim:
        pairs.append(("xezim", "vm"))
    if suite in RTL_SUITES:
        pairs.append(("candidate", "hotspot"))
        if rtl_interpreter:
            pairs.append(("candidate", "interpreter"))
        if xezim and rtl_state == "four-state":
            pairs.append(("xezim", "vm"))
    return pairs


def summarize(rows):
    # Do not mix per-window observations with independent process samples.
    return {key: statistics.median(row[key] for row in rows if key in row)
            for key in sorted({k for row in rows for k, value in row.items()
                               if isinstance(value, (int, float))})}


def measure(args, suite, case, data, count, env):
    pairs = engines(suite, args.xezim, args.rtl_state, args.rtl_interpreter)
    results = {f"{version}/{mode}": {"samples": [], "memory_trials": []}
               for version, mode in pairs}
    for memory in (False, True):
        if memory and suite == "steady":
            continue
        key = "memory_trials" if memory else "samples"
        for i in range(args.memory_samples if memory else count):
            offset = i % len(pairs)
            for version, mode in pairs[offset:] + pairs[:offset]:
                item = results[f"{version}/{mode}"]
                if "error" in item:
                    continue
                try:
                    item[key].append(sample(args, suite, case, data, version, mode, memory, env))
                except (OSError, ValueError) as err:
                    item["error"] = str(err)
    for engine, item in results.items():
        if "error" in item:
            print(suite, case, engine, "FAILED", item["error"][:130], flush=True)
            continue
        med = summarize(item["samples"])
        if item["memory_trials"]:
            med["peak_kib"] = summarize(item["memory_trials"])["peak_kib"]
        item["median"] = med
        main = "ns_per_cycle" if suite == "steady" else "wall_ms"
        print(f"{suite} {case} {engine} {med[main]:.3f} {main} "
              f"{med['peak_kib']/1024:.2f} MiB", flush=True)
    return results


def metadata(args):
    host = {
        "kernel": platform.release(), "cpus": sorted(os.sched_getaffinity(0)),
        "cpu": next((line.split(":", 1)[1].strip()
                     for line in Path("/proc/cpuinfo").read_text().splitlines()
                     if line.startswith("model name")), platform.machine()),
        "profile": args.profile, "size": args.size, "window_ms": args.window_ms,
        "utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "load": os.getloadavg(), "rtlmeter_state": args.rtl_state,
        "timeout_s": args.timeout, "threads": 1, "runner": RTL["sha"](Path(__file__)),
    }
    if args.xezim:
        version = subprocess.check_output([args.xezim, "-V"], text=True,
                                          stderr=subprocess.STDOUT).splitlines()[0]
        pin = json.loads((ROOT / "flake.lock").read_text())["nodes"]["xezim"]["original"]["ref"]
        if version != "xezim version " + pin.lstrip("v"):
            raise ValueError("use nix develop .#xezim --command for the pinned xezim release")
        host["xezim"] = version
    for version in VERSIONS:
        path = getattr(args, version)
        entry = {"revision": RTL["git"](path, "rev-parse", "HEAD")}
        for file, required in (("celox", set(args.suites) - {"steady"}),
                               ("examples/runtime_probe", "steady" in args.suites)):
            if required:
                entry[file] = RTL["sha"](path / "target" / args.profile / file)
        if "steady" in args.suites:
            entry["driver"] = RTL["sha"](path / "crates/celox/examples/runtime_probe.rs")
        host[version] = entry
    if host["baseline"].get("driver") != host["candidate"].get("driver"):
        raise ValueError("the benchmark driver must be identical in both checkouts")
    if set(args.suites).intersection(RTL_SUITES):
        host["rtlmeter"] = RTL["MANIFEST"]["revision"]
    return host


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, default=ROOT)
    parser.add_argument("--profile", default="release")
    parser.add_argument("--suites", nargs="+",
                        choices=("startup", "length", "fanout", "steady", *RTL_SUITES),
                        default=["startup", "length", "steady"])
    parser.add_argument("--rtlmeter", type=Path)
    parser.add_argument("--rtl-cases", nargs="+", choices=(*RTL["MANIFEST"]["cases"], *RTL_PROGRAMS),
                        default=["servant", "e902", "e203"])
    parser.add_argument("--rtl-state", choices=RTL["STATES"], default="two-state")
    parser.add_argument("--rtl-interpreter", action="store_true",
                        help="include the candidate interpreter in RTLMeter runs")
    parser.add_argument("--xezim", action="store_true",
                        help="include xezim for startup, length, fanout and four-state RTLMeter")
    parser.add_argument("--cpus", type=int, nargs="+")
    parser.add_argument("--startup-samples", type=int, default=31)
    parser.add_argument("--samples", type=int, default=7)
    parser.add_argument("--memory-samples", type=int, default=3)
    parser.add_argument("--rtl-samples", type=int, default=3)
    parser.add_argument("--size", type=int, default=256)
    parser.add_argument("--window-ms", type=int, default=75)
    parser.add_argument("--timeout", type=int, default=120)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if min(args.startup_samples, args.samples, args.rtl_samples, args.memory_samples,
           args.size, args.window_ms, args.timeout) < 1 or args.window_ms > 10000:
        parser.error("positive counts and sizes required, window must be at most 10000 ms")
    if args.xezim:
        args.xezim = shutil.which("xezim")
        if not args.xezim:
            parser.error("run with nix develop .#xezim --command")
    if set(args.suites).intersection(RTL_SUITES):
        if not args.rtlmeter:
            parser.error("--rtlmeter must specify the pinned RTLMeter repository")
        args.rtlmeter = args.rtlmeter.resolve()
    args.candidate = args.candidate.resolve()
    args.baseline = args.baseline.resolve()
    allowed = os.sched_getaffinity(0)
    if args.cpus and not set(args.cpus) <= allowed:
        parser.error(f"choose CPUs from {allowed}")
    if args.cpus:
        os.sched_setaffinity(0, set(args.cpus))
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    result = {"metadata": metadata(args), "results": {}}
    args.output.parent.mkdir(parents=True, exist_ok=True)
    env = RTL["environment"]()
    failed = False
    for suite, case, data, count in cases(args):
        rows = measure(args, suite, case, data, count, env)
        failed |= any("error" in row for row in rows.values())
        result["results"].setdefault(suite, {})[case] = rows
        result["metadata"]["end_load"] = os.getloadavg()
        tmp = args.output.with_suffix(args.output.suffix + ".tmp")
        tmp.write_text(json.dumps(result, indent=2) + "\n")
        tmp.replace(args.output)
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main())
