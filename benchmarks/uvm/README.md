# UVM performance measurements

The unit of work is a completed transaction. A UVM sequence can deliver
many items at simulation time zero, so clock cycles alone would miss
work done by the testbench. The [runner](../../scripts/bench-uvm.py)
starts a fresh process from source for each sample on Linux. It uses the
[upstream UVM suite](../../conformance/upstream-uvm/README.md) for
source pins, file order and verdicts.

## What runs

| Case | Work and checks |
| --- | --- |
| `virtual-sequences` | Four sequencers run without a clock. The A drivers must receive 12 items in total, B must receive 20 and C must receive 5. The upstream test checks each sequencer separately. |
| `bidir-get-put` | The upstream bidirectional bus test randomizes 40 requests. Require both reads and writes, one positive comparison per read and the test's success message. |
| `mbus` | Four pipeline sequences must each report ten writes and ten reads. The runner makes the one-line adjustment below in a private copy for every simulator. |
| `gpio` | [A fixed sequence](gpio.sv) uses the same upstream sequencer, driver, bus functional model and GPIO slave as `bidir-get-put`. It writes eight registers and reads them in reverse order. Every response must match. A separate Python calculation checks the sum of the read data modulo 2³² and the final simulated time. |
| `tvip-axi` | Three upstream AXI scenarios use both a master and a slave. Check the upstream data comparisons and streams, 60 write responses, 60 last read beats, and [the number of data beats](tvip.sv) on each channel against the sum of the burst lengths. The tools can generate different requests. |
| `tvip-fixed` | Run those same scenarios with [fixed burst constraints and payloads](tvip_fixed.svh). A [second monitor](tvip_fixed.sv) checks lengths, sizes, addresses, IDs, strobes and the data sums. Require 7,680 beats per direction. |

For `tvip-fixed` the runner inserts the constraints and data generator into
the master sequence and item in a private copy of the pinned library.
Each scenario writes and reads 20 addresses, with 128 eight-byte beats per
burst. Python calculates the expected sum independently. Response timing
and the simulated end time can still differ between tools.

The [original MBUS response handler](https://github.com/antmicro/uvm-examples/blob/e36f4006f058f12376c8fdd822bbcbd7faf47ef4/uvm_use_models_pipelined_get_put/pipelined_get_put/mbus_pipelined_agent/mbus_pipelined_seq.svh#L237-L268)
counts up from zero. Its loop waits while `read_count < 0`, which lets
the sequence end before the final response. The benchmark waits while
`read_count < 10` and checks every sequence number, direction and item
index. The upstream checkout and the CI conformance cases stay unchanged.

## Check the peak memory of a Celox build

Run this once per revision, using new output directories each time.
The default tiered run includes the live simulation, the interpreter and
the background compiler in the same process. Linux records its peak RSS
even when the peak occurs between progress markers.

```sh
cargo build --release --locked -p celox --bin celox
/usr/bin/python3 scripts/bench-uvm.py --celox-only --celox target/release/celox \
  --state four-state --sources work/uvm-sources --cases tvip-axi \
  --output work/uvm-memory --trials 4 --progress-trials 0
/usr/bin/python3 scripts/plot-uvm.py work/uvm-memory/measurements.json --output work/uvm-memory-summary
```

Compare `plain.peak_mib` and `plain.wall` in each summary. Confirm the
beat counts and final simulation time in every sample and keep the CPU
set, UVM revisions, Rust profile and state mode fixed. Single-tool runs
produce a summary without a comparison plot.

## Reproduce the measurements

Start at the repository root with the [Celox 0.17.0 Linux x86-64 CLI](https://github.com/celox-sim/celox/releases/tag/v0.17.0)
at `./celox`, Nix, and Python 3.11+ with PyYAML. The tool checkout selects
the same xezim release as the [RTL comparison](../clock-progress/v0.17.0).
The UVM library is [Accellera 1.2](https://github.com/chipsalliance/uvm-verilator/tree/c68f035f9c8e965807082495c5a667729afe3aa8).
The runner checks out all five upstream repositories on first use and
verifies their revisions and cleanliness on reuse. Keep the source cache
separate from the output. Use a new output directory for each invocation.

```sh
git worktree add --detach ../uvm-tools 9f146012e6eabc618a009815e415c4344f61ce3e
git -C ../uvm-tools apply "$PWD/benchmarks/clock-progress/v0.17.0/xezim-0.11.8.patch"
PYTHON=/usr/bin/python3
"$PYTHON" -c 'import yaml'
measure_uvm_pair() {
  nix develop ../uvm-tools#xezim --command "$PYTHON" scripts/bench-uvm.py \
    --celox ./celox --sources work/uvm-sources "$@"
}
for state in two-state four-state
do
  measure_uvm_pair --state "$state" --cases virtual-sequences bidir-get-put mbus \
    --output "work/uvm-runs/short-$state"
  for items in 8192 65536
  do
    measure_uvm_pair --state "$state" --cases gpio --items "$items" \
      --output "work/uvm-runs/gpio-$items-$state"
  done
done
measure_uvm_pair --state four-state --cases tvip-axi --output work/uvm-runs/axi
measure_uvm_pair --state four-state --cases tvip-fixed --output work/uvm-runs/axi-fixed
"$PYTHON" scripts/plot-uvm.py work/uvm-runs/*/measurements.json --output work/uvm-charts
```

To try the harness on one short test, run
`measure_uvm_pair --state four-state --cases virtual-sequences --trials 1 --output work/uvm-smoke`.
For the full campaign, the defaults give each tool four plain runs per test
and four more runs with progress markers on GPIO and AXI. The runner swaps
the order of the two tools on each repetition. It checks X and Z behavior
before timing each pair. All tools see the same CPU set. Neither the
persistent compilation caches nor a previously generated Verilator model
supply the next run.

## Read the output

- `measurements.json` contains versions, hashes, CPU sets, checks, timings
  in nanoseconds and peak RSS in KiB. Each trial also saves the commands,
  diagnostics, transcript and transaction database in its own directory.
- All tools define `UVM_NO_DPI`. That keeps the UVM sources and configuration
  comparable with Verilator. The release conformance suite also exercises
  the DPI-enabled configuration separately. A passing sample requires one
  run of the selected test, its expected outputs, a complete UVM summary,
  zero errors and fatals, and the case's warning policy. Clocked tests must
  advance simulation time.
- The Celox CLI uses its default tiered backend. In two-state comparisons,
  Verilator runs with timing and assertions enabled, one build job per
  available logical CPU and `OPT_FAST=-O3`. The four-state comparison uses
  xezim. Timing starts before launching the first process and stops at exit.
  For Verilator, `elapsed_ns` includes both the build and the run.
  Subtracting `build_ns` gives the execution phase of that same sample.
- The plotter uses plain trials for wall time and memory. Linux `wait4`
  reports the highest resident set of a single process in the waited tree.
  A parallel compiler build can use more memory in total. Celox compiles
  and executes within one process.
- Progress trials flush a marker after the first response and at fixed
  counts. A point shows the median arrival time at that count. A rate
  uses the second half of each run, then takes the median of those rates.
  The final marker precedes the UVM report and process exit. The charts
  and the wall-time tables therefore have different endpoints.
- The plotter rejects incomplete campaigns, changed tool binaries,
  mismatched input pairs, incorrect work counts and broken timelines.
  It writes `summary.json` with medians and sample ranges, plus SVGs for
  desktop and narrow layouts.
