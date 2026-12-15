#!/usr/bin/env python3
"""Measure fresh-process four-state startup through a checked, short simulation.

cargo build --release -p celox --bin celox
nix develop .#xezim --command python3 scripts/bench-interpreter-startup.py
"""
import argparse
import json
import os
from pathlib import Path
import resource
import runpy
import shutil
import statistics
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
BENCH = runpy.run_path(str(ROOT / 'scripts/run-rtlmeter-bench.py'))


def designs(n):
    yield 'probe', BENCH['probe_source']('four-state')
    chain = '\n'.join(f"wire [31:0] y{i} = y{i-1} + 32'd1;" for i in range(1, n + 1))
    yield 'comb', f"""`timescale 1ns/1ns
module tb;
    logic [31:0] y0;
    {chain}
    initial begin
        y0 = 35; #1;
        if (y{n} !== {n + 35}) $fatal(1, "wrong sum");
        $display("STATE PROBE PASSED");
        $finish;
    end
endmodule
"""
    flops = '\n'.join(f"logic [31:0] q{i}; always_ff @(posedge clk) q{i} <= data + 32'd{i};"
                      for i in range(1, n + 1))
    total = ' + '.join(f'q{i}' for i in range(1, n + 1))
    yield 'ff', f"""`timescale 1ns/1ns
module tb;
    logic clk;
    logic [31:0] data;
    {flops}
    initial begin
        clk = 0; data = 35; #1; clk = 1; #1;
        if (({total}) !== {35*n + n*(n+1)//2}) $fatal(1, "wrong sum");
        $display("STATE PROBE PASSED");
        $finish;
    end
endmodule
"""


def cpu_ms():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return (usage.ru_utime + usage.ru_stime) * 1000


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--celox', type=Path, default=ROOT / 'target/release/celox')
    parser.add_argument('--baseline', type=Path, help='optional prior Celox executable')
    parser.add_argument('--samples', type=int, default=15)
    parser.add_argument('--size', type=int, default=256)
    args = parser.parse_args()
    if min(args.samples, args.size) < 1:
        parser.error('size and samples must be positive')
    if hasattr(os, 'sched_getaffinity'):
        os.sched_setaffinity(0, {min(os.sched_getaffinity(0))})
    env = BENCH['environment']()
    xezim = shutil.which('xezim')
    if not xezim:
        parser.error('run with nix develop .#xezim to use the pinned xezim version')
    version = subprocess.check_output([xezim, '-V'], stderr=subprocess.STDOUT, text=True)
    pin = json.loads((ROOT / 'flake.lock').read_text())['nodes']['xezim']['original']['ref']
    if version.splitlines()[0] != 'xezim version ' + pin.lstrip('v'):
        parser.error('run with nix develop .#xezim to use the pinned xezim version')
    print(version.splitlines()[0], f'({args.samples} samples per case, size {args.size})')
    for name, source in designs(args.size):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = root / 'tb.sv'
            path.write_text(source)
            celox = [args.celox.resolve(), 'run', '--top', 'tb', '--backend', 'interpreter',
                     '--threads', '1', '-O', 'O2', '--four-state', '--unlimited',
                     '--no-checkpoint-on-signal', path]
            tiered = ['tiered' if arg == 'interpreter' else arg for arg in celox]
            # Confirm the selected path independently of timing. Never count
            # diagnostic logging or the phase probe as a timed sample.
            for cmd in (celox, tiered):
                check = subprocess.run(cmd, cwd=root,
                                       env=dict(env, CELOX_PHASE_TIMING='1', RUST_LOG='debug'),
                                       stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=60)
                if check.returncode or b'[phase-timing] direct_interpreter' not in check.stdout:
                    raise RuntimeError(f'{name} did not run directly: {check.stdout.decode()}')
            commands = [
                ('interpreter', celox, env),
                ('tiered', tiered, env),
                ('hotspot', [*tiered, '--jit', 'hotspot'], env),
                ('xezim', [xezim, '--error-exit', '-s', 'tb', path], env),
            ]
            if args.baseline:
                commands.insert(0, ('baseline', [args.baseline.resolve(), *celox[1:]], env))
            timings = {label: [] for label, _, _ in commands}
            cpu = {label: [] for label in timings}
            for iteration in range(args.samples):
                for label, cmd, settings in commands:
                    cwd = root / f'{label}-{iteration}'
                    cwd.mkdir()
                    cpu_start = cpu_ms()
                    start = time.monotonic_ns()
                    result = subprocess.run(cmd, env=settings, cwd=cwd, stdout=subprocess.PIPE,
                                            stderr=subprocess.STDOUT, timeout=60)
                    elapsed = time.monotonic_ns() - start
                    if result.returncode or b'STATE PROBE PASSED' not in result.stdout:
                        raise RuntimeError(f'{label} failed on {name}: {result.stdout.decode()}')
                    cpu[label].append(cpu_ms() - cpu_start)
                    timings[label].append(elapsed / 1e6)
                commands.append(commands.pop(0))
            for label, values in timings.items():
                print(f'{name:<8s} {label:<12s} {statistics.median(values):8.3f} ms median, '
                      f'{statistics.median(cpu[label]):8.3f} ms CPU')


if __name__ == '__main__':
    main()
