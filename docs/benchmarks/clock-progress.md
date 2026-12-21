# From source to the last clock

A quick first clock matters when you edit a testbench and run it again.
For a longer test, the slope of the line shows how fast the simulator
runs once it gets going. These results cover Celox 0.17.0 on one
Ryzen 7 9800X3D host. [Download the measurements](https://github.com/celox-sim/celox/tree/master/benchmarks/clock-progress/v0.17.0) or
[reproduce the charts](#reproduce-the-charts).

## CoreMark on three RISC-V cores

For each core, both tools ran the same
[RTLMeter firmware](https://github.com/verilator/rtlmeter/tree/4fdd6c3fd154e9b99d3a9d713cf3f4977e284f94) for ten iterations of CoreMark.
The solid line shows [Celox 0.17.0](https://github.com/celox-sim/celox/releases/tag/v0.17.0). Read the two-state
comparison against Verilator 5.054 in the first panel and the four-state comparison
against xezim 0.11.8 in the second. The time scales differ.

A higher line means more completed cycles. A steeper line means faster
execution at that point. Expand the second chart under each core to align
the first clocks and see the effect of compilation while the design runs.

Celox finished first on all three cores. Time from source to exit was
**26.2% to 36.2% shorter** than Verilator in two-state mode and
**41.5% to 75.3% shorter** than xezim in four-state mode. Celox used
3.0 to 3.7 times as much peak resident memory as xezim.

The tables give medians. **First clock** and **2nd half** use the six
progress traces. **Total** runs from process launch to exit in four
separate runs with progress logging off. It includes a fresh Verilator
build each time. **Run** and **Build** show peak resident memory in those
four runs. Celox and xezim compile in the run process.

## XuanTie C906

<picture>
  <source media="(max-width: 700px)" srcset="../benchmarks/images/coremark-v0.17.0/c906-stacked.svg" />
  <img src="../benchmarks/images/coremark-v0.17.0/c906.svg" alt="XuanTie C906 cycles since launch. Celox vs Verilator in two-state mode and Celox vs xezim in four-state mode." />
</picture>

| Mode | Simulator | First clock | 2nd half (cy/s) | Total | Run (MiB) | Build (MiB) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Two-state | Celox | 0.918 s | 101,239 | 40.0 s | 1,229 | — |
| Two-state | Verilator | 25.9 s | 100,430 | 54.3 s | 38 | 762 |
| Four-state | Celox | 0.867 s | 12,955 | 223.2 s | 1,865 | — |
| Four-state | xezim | 2.196 s | 7,486 | 381.3 s | 507 | — |

::: details Compare progress from the first clock

<picture>
  <source media="(max-width: 700px)" srcset="../benchmarks/images/coremark-v0.17.0/c906-active-stacked.svg" />
  <img src="../benchmarks/images/coremark-v0.17.0/c906-active.svg" alt="XuanTie C906 cycles since first clock. Celox vs Verilator in two-state mode and Celox vs xezim in four-state mode." />
</picture>

:::

## XuanTie E906

<picture>
  <source media="(max-width: 700px)" srcset="../benchmarks/images/coremark-v0.17.0/e906-stacked.svg" />
  <img src="../benchmarks/images/coremark-v0.17.0/e906.svg" alt="XuanTie E906 cycles since launch. Celox vs Verilator in two-state mode and Celox vs xezim in four-state mode." />
</picture>

| Mode | Simulator | First clock | 2nd half (cy/s) | Total | Run (MiB) | Build (MiB) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Two-state | Celox | 0.511 s | 210,617 | 22.0 s | 920 | — |
| Two-state | Verilator | 14.4 s | 192,839 | 30.5 s | 25 | 396 |
| Four-state | Celox | 0.502 s | 22,981 | 138.3 s | 1,272 | — |
| Four-state | xezim | 1.439 s | 11,087 | 280.8 s | 350 | — |

::: details Compare progress from the first clock

<picture>
  <source media="(max-width: 700px)" srcset="../benchmarks/images/coremark-v0.17.0/e906-active-stacked.svg" />
  <img src="../benchmarks/images/coremark-v0.17.0/e906-active.svg" alt="XuanTie E906 cycles since first clock. Celox vs Verilator in two-state mode and Celox vs xezim in four-state mode." />
</picture>

:::

## XuanTie E902

<picture>
  <source media="(max-width: 700px)" srcset="../benchmarks/images/coremark-v0.17.0/e902-stacked.svg" />
  <img src="../benchmarks/images/coremark-v0.17.0/e902.svg" alt="XuanTie E902 cycles since launch. Celox vs Verilator in two-state mode and Celox vs xezim in four-state mode." />
</picture>

| Mode | Simulator | First clock | 2nd half (cy/s) | Total | Run (MiB) | Build (MiB) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Two-state | Celox | 0.223 s | 525,896 | 10.8 s | 458 | — |
| Two-state | Verilator | 6.459 s | 452,002 | 16.9 s | 29 | 373 |
| Four-state | Celox | 0.183 s | 106,797 | 46.3 s | 629 | — |
| Four-state | xezim | 0.553 s | 24,875 | 187.1 s | 208 | — |

::: details Compare progress from the first clock

<picture>
  <source media="(max-width: 700px)" srcset="../benchmarks/images/coremark-v0.17.0/e902-active-stacked.svg" />
  <img src="../benchmarks/images/coremark-v0.17.0/e902-active.svg" alt="XuanTie E902 cycles since first clock. Celox vs Verilator in two-state mode and Celox vs xezim in four-state mode." />
</picture>

:::

## Longer runs in two-state mode

We increased CoreMark from 10 to 100 iterations on each core. This reduces
the share of time spent on startup. The table separates total wall time
from the rate during the second half of the run. We measured four runs
without progress logging and four with progress logging per tool and core.

The first panel starts when the tool launches. The second panel aligns the
first clock from each run at zero. Both show the same samples. We rebuilt
the Verilator model for every trial.

Celox finished 18.5% sooner than Verilator on E902, 13.2% sooner on E906 and
6.1% sooner on C906. Its second-half throughput was 15.8% higher on E902,
10.6% higher on E906 and 1.9% lower on C906.

| Core | Cycles | Celox total | Verilator total | Celox 2nd half (cy/s) | Verilator 2nd half (cy/s) | Celox run (MiB) | Verilator run (MiB) | Verilator build (MiB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| C906 | 27,837,345 | 304.6 s | 324.3 s | 96,136 | 98,031 | 1,239 | 38 | 762 |
| E906 | 30,773,579 | 155.7 s | 179.3 s | 205,867 | 186,184 | 895 | 24 | 396 |
| E902 | 46,252,428 | 89.4 s | 109.7 s | 525,588 | 453,875 | 469 | 27 | 382 |

::: details XuanTie C906 · 27,837,345 cycles

<picture>
  <source media="(max-width: 700px)" srcset="../benchmarks/images/coremark-v0.17.0/long/c906-stacked.svg" />
  <img src="../benchmarks/images/coremark-v0.17.0/long/c906.svg" alt="XuanTie C906 in two-state mode, measured from launch and from the first clock." />
</picture>

:::

::: details Inspect the E906 timings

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

:::

::: details XuanTie E902 · 46,252,428 cycles

<picture>
  <source media="(max-width: 700px)" srcset="../benchmarks/images/coremark-v0.17.0/long/e902-stacked.svg" />
  <img src="../benchmarks/images/coremark-v0.17.0/long/e902.svg" alt="XuanTie E902 in two-state mode, measured from launch and from the first clock." />
</picture>

:::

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

## How we measured

- We ran one sample at a time on a Ryzen 7 9800X3D with Linux under WSL2.
  Each tool had access to all eight cores (16 logical CPUs). We alternated
  which tool ran first. OS file caches and host activity can affect the results.
- Celox used `--backend tiered` with the default JIT policy, one simulation
  thread and `-O O2`. Celox chose the compiler thread count automatically.
  Version 0.17.0 limits concurrent native code generation to four workers.
  Frontend analysis and optimization can use more threads.
  Verilator used `--binary --timing --assert -j 16 -O3`
  with GCC 15.3.0, `-CFLAGS -O3` and `OPT_FAST=-O3`. We disabled ccache
  and both xezim caches. Each sample started a fresh process in a new directory.
- A probe checked X and Z before timing. The two-state pair returned 0 and 0.
  The four-state pair preserved X and Z. xezim has no global two-state mode.
  Verilator 5.054 did not preserve both values with `--fourstate` in our setup.
- The testbench printed and flushed the cycle count at falling edges
  1, 500, 1,000, 2,000, 5,000, the periodic markers and the final edge.
  We used 10,000-cycle intervals for ten iterations and 100,000-cycle
  intervals for 100 iterations.
  We timestamped receipt with a monotonic clock. Lines connect the median
  times at each marker. Progress logging adds work and pipe latency.
- We computed each late rate over complete marker intervals, rounding
  the midpoint and end down to the preceding markers. The tables report
  the median of those rates.
- The first clock includes process startup, parsing and any compilation
  before execution. Peak RSS is the largest single-process high-water mark
  reported by Linux `wait4` per stage. It does not sum concurrent compiler workers.
- Every CoreMark run had to pass the testbench and match the iteration count,
  cycles per iteration and all five checksums. For an expected last falling
  edge of N cycles, we accepted N or N + 1 in the final RTLMeter counter.
  The final rising edge increments that counter in the same time slot as
  `$finish`. The charts use the falling edges. Progress runs had to match
  every scheduled marker and the exact simulation time of `$finish`.

## Reproduce the charts

[Raw measurements and tool pin](https://github.com/celox-sim/celox/tree/master/benchmarks/clock-progress/v0.17.0) · [Runner](https://github.com/celox-sim/celox/blob/master/scripts/bench-clock-progress.py) · [Plotter](https://github.com/celox-sim/celox/blob/master/scripts/plot-clock-progress.py)

From a Celox checkout, place the [Linux x86-64 CLI](https://github.com/celox-sim/celox/releases/tag/v0.17.0) at `./celox`.
Use a Python 3.11+ interpreter with PyYAML. The separate worktree reproduces the Nix shell used for this campaign
without changing the project's test-suite pin. Each tool inherits the CPU affinity of the
calling process. The script sets one Verilator build job per available logical
CPU. Use fresh output paths for a new measurement.

```sh
PYTHON=/usr/bin/python3
"$PYTHON" -c 'import yaml'
git clone https://github.com/verilator/rtlmeter.git
git -C rtlmeter checkout 4fdd6c3fd154e9b99d3a9d713cf3f4977e284f94
git worktree add --detach ../clock-tools 9f146012e6eabc618a009815e415c4344f61ce3e
git -C ../clock-tools apply "$PWD/benchmarks/clock-progress/v0.17.0/xezim-0.11.8.patch"

nix develop ../clock-tools#xezim --command "$PYTHON" scripts/bench-clock-progress.py \
  --rtlmeter rtlmeter --celox ./celox --iterations 10 \
  --designs e906 c906 e902 --state four-state --output work/clock-four
nix develop ../clock-tools --command "$PYTHON" scripts/bench-clock-progress.py \
  --rtlmeter rtlmeter --celox ./celox --iterations 10 \
  --designs e906 c906 e902 --state two-state --output work/clock-two
"$PYTHON" scripts/plot-clock-progress.py work/clock-two/measurements.json \
  work/clock-four/measurements.json work/figures
nix develop ../clock-tools --command "$PYTHON" scripts/bench-clock-progress.py \
  --rtlmeter rtlmeter --celox ./celox --iterations 100 \
  --progress 4 --plain 4 --designs e906 c906 e902 --state two-state --output work/clock-long
"$PYTHON" scripts/plot-clock-progress.py work/clock-long/measurements.json work/long-figures
```

For the short tests, also put the [Celox 0.16.1 CLI](https://github.com/celox-sim/celox/releases/tag/v0.16.1) at `./celox-0.16.1`.
The [short test runner](https://github.com/celox-sim/celox/blob/master/scripts/bench-rtl-short.py) uses the same tools and records time from launch to exit,
peak RSS, cycle counts and medians in `work/clock-short/short-runs.json`.
To try one workload first, add `--cases e902 --trials 4`.

```sh
nix develop ../clock-tools#xezim --command "$PYTHON" scripts/bench-rtl-short.py \
  --rtlmeter rtlmeter --previous ./celox-0.16.1 --celox ./celox --output work/clock-short
```

To regenerate the figures directly, pass `benchmarks/clock-progress/v0.17.0/two-state.json` and
`benchmarks/clock-progress/v0.17.0/four-state.json` to the plotter with an unused output directory.
To plot the longer two-state runs, pass `benchmarks/clock-progress/v0.17.0/two-state-long.json`
and an unused output directory.

Compare these release results separately from the
[daily RTLMeter dashboard](./index.md?tab=rtlmeter), which has a different workload mix.
