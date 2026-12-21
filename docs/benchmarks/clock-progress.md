# From source to the last clock

A quick first clock matters when you edit a testbench and run it again.
For a longer test, the slope of the line shows how fast the simulator
runs once it gets going. These results cover Celox 0.17.0 on one
Ryzen 7 9800X3D host. [Download the measurements](https://github.com/celox-sim/celox/tree/master/benchmarks/clock-progress/v0.17.0) or
[reproduce the charts](#reproduce-the-charts).

## E906 running CoreMark

We ran 100 iterations of CoreMark on the XuanTie E906 RISC-V core in
two-state mode. Both tools started from the same SystemVerilog source.
Celox reached 30,773,579 cycles in **13.2% less total time** and processed
**10.6% more cycles per second in the second half**.

<picture>
  <source media="(max-width: 700px)" srcset="../benchmarks/images/coremark-v0.17.0/long/e906-stacked.svg" />
  <img src="../benchmarks/images/coremark-v0.17.0/long/e906.svg" alt="XuanTie E906 in two-state mode. Cumulative cycles from launch and from the first clock for Celox and Verilator" />
</picture>

The first plot starts at process launch. The second sets time to zero
at each run's first completed clock. A higher line means more completed
cycles at that time. Each point shows the median arrival time.
The graph ends at the last falling edge. Total time also includes shutdown.

| E906 · two-state | Celox 0.17.0 | Verilator 5.054 |
| --- | ---: | ---: |
| First clock | 0.54 s | 15.06 s |
| Total time | 155.74 s | 179.33 s |
| Range of total times | 153.25–165.11 s | 176.04–182.75 s |
| Second-half throughput | 205,867 cycles/s | 186,184 cycles/s |
| Peak RSS during simulation | 895 MiB | 24 MiB |
| Peak RSS during separate build | — | 396 MiB |

Each tool ran four times with progress logging and four times without it.
The table reports medians except for the range. We measured total time
and memory without progress logging. Celox compiles during simulation.
Verilator builds a new executable on each run. Its total time includes
a **15.24 s** median build. Peak RSS is the largest single-process peak
in each phase from Linux `wait4`. Concurrent builders can use more in total.

### What the timing measures

- We timestamped the falling edges at cycles 1, 500, 1,000, 2,000,
  5,000, every 100,000 cycles and the last edge with a monotonic clock.
  Timestamps include the time to print, flush and receive each marker.
- For each logged run we divided the 15,400,000 cycles between
  15,300,000 and 30,700,000 by the elapsed time in that interval.
  We then took the median of the four rates.
- We checked the firmware result, iteration count, cycles per iteration
  and five checksums on every run. The final rising edge and `$finish`
  occur in the same time slot. The RTLMeter counter can therefore end
  at 30,773,579 or 30,773,580. Every logged run had to match all falling-edge
  counts and finish at exactly 307,735,795 ns of simulation time.

## Short four-state tests

On five designs, we measured ten combinations of RTL and firmware.
Celox 0.17.0 took less time than xezim 0.11.8 on all ten, both for one
cycle and for the complete workload. Each entry is a median of eight
fresh processes, in milliseconds.

| Workload | Cycles | Celox 1 cycle | xezim 1 cycle | Celox full | xezim full |
| --- | ---: | ---: | ---: | ---: | ---: |
| E902 | 5,392 | 198.77 | 496.10 | 326.65 | 704.97 |
| E906 | 9,816 | 527.58 | 1,309.23 | 915.27 | 1,959.78 |
| Servant | 53,737 | 22.62 | 24.03 | 169.00 | 310.34 |
| C906 | 3,325 | 957.65 | 2,132.79 | 1,112.98 | 2,313.30 |
| E203 | 5,080 | 446.55 | 662.65 | 800.92 | 1,147.30 |
| E902 memcpy | 24,099 | 202.22 | 484.36 | 772.79 | 1,570.56 |
| E902 memcpy-32 | 52,340 | 200.28 | 482.62 | 1,501.29 | 2,977.06 |
| E906 memcpy | 32,169 | 524.59 | 1,333.40 | 1,900.00 | 3,859.49 |
| C906 memcpy | 19,221 | 890.36 | 2,031.90 | 1,917.79 | 3,336.05 |
| E203 dhry | 31,827 | 442.54 | 675.45 | 6,405.50 | 18,406.96 |

A one-cycle run uses `+max_cycles=1`. That time includes shutdown, so it
differs from the first-clock metric above. For the full runs we checked
the expected success output and cycle count. Both xezim caches were off.
Servant required `--relax-use-before-decl` on xezim.

The [640 individual results](https://github.com/celox-sim/celox/blob/master/benchmarks/clock-progress/v0.17.0/short-runs.json) include two controls, the 0.17.0
interpreter and Celox 0.16.1 with its default JIT. We rotated the four
configurations so each ran twice in every position. The earlier release
finished all ten short workloads faster than 0.17.0 and used less memory.
Its JIT policy differs from the current one. These short runs do not
measure sustained throughput.

The [workload definitions](https://github.com/celox-sim/celox/blob/master/scripts/bench-runtime.py) use the same RTLMeter revision
as CoreMark. We used the four-state commands from `rtl_command` without
`--report`. Each process received the design's normal `+max_cycles` for
the full run and a limit of one for the startup run. Use the
[xezim pin](https://github.com/celox-sim/celox/blob/master/benchmarks/clock-progress/v0.17.0/xezim-0.11.8.patch) in the tool worktree below to select version 0.11.8.

## Measurement conditions

We used Linux under WSL2 with all 8 cores and 16 logical CPUs available.
Each sample ran alone in a fresh process and directory. We alternated
the tool order for CoreMark. Host activity, CPU scheduling and the OS file
cache can affect timings.

- Celox used `--backend tiered --threads 1 -O O2` with the default JIT policy.
  The compiler chose the number of threads. In 0.17.0 native code generation
  uses up to four workers for independent units. Frontend analysis and
  optimization can use more threads.
- Verilator used `--binary --timing --assert -j 16 -O3` with GCC 15.3.0,
  `-CFLAGS -O3` and `OPT_FAST=-O3`. We disabled ccache.
- A probe checked state handling before timing. Both two-state tools
  returned zero for X and Z. The four-state pair preserved both values.

## Reproduce the charts

Use Python 3.11 or newer with PyYAML. Put the [Linux x86-64 CLI](https://github.com/celox-sim/celox/releases/tag/v0.17.0)
at `./celox` in this checkout. The separate worktree pins the development tools
used for the measurements. The [runner](https://github.com/celox-sim/celox/blob/master/scripts/bench-clock-progress.py) picks up all CPUs available
to the process. The [plotter](https://github.com/celox-sim/celox/blob/master/scripts/plot-clock-progress.py) also accepts the published
[two-state measurements](https://github.com/celox-sim/celox/blob/master/benchmarks/clock-progress/v0.17.0/two-state-long.json).

```sh
PYTHON=/usr/bin/python3
"$PYTHON" -c 'import yaml'
git clone https://github.com/verilator/rtlmeter.git
git -C rtlmeter checkout 4fdd6c3fd154e9b99d3a9d713cf3f4977e284f94
git worktree add --detach ../clock-tools 9f146012e6eabc618a009815e415c4344f61ce3e
git -C ../clock-tools apply "$PWD/benchmarks/clock-progress/v0.17.0/xezim-0.11.8.patch"
nix develop ../clock-tools --command "$PYTHON" scripts/bench-clock-progress.py \
  --rtlmeter rtlmeter --celox ./celox --iterations 100 --progress 4 --plain 4 \
  --designs e906 --state two-state --output work/clock-e906
"$PYTHON" scripts/plot-clock-progress.py work/clock-e906/measurements.json work/figures
```

[Daily RTLMeter results](./index.md?tab=rtlmeter) use a different set of
workloads and settings. Compare numbers within the same experiment.
