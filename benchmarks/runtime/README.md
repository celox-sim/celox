# Celox runtime comparisons

[bench-runtime.py](../../scripts/bench-runtime.py) compares two Celox builds
using fresh processes, checked simulation results and interleaved runs.
It requires Linux, GNU time at `/usr/bin/time`, Python 3.11 or newer and a
native host with hotspot JIT support.

## Build

Use two clean worktrees at the revisions to compare. Copy the same
[runtime probe](../../crates/celox/examples/runtime_probe.rs) into each
checkout if that revision predates the driver. Build with the same compiler,
profile and feature set. For example, with two existing checkouts, run the
following from the repository containing the driver.

```sh
old=../baseline
new=../candidate
for tree in "$old" "$new"; do
    file=crates/celox/examples/runtime_probe.rs
    if ! test -e "$tree/$file"; then
        cp "$file" "$tree/$file"
    fi
    cmp "$file" "$tree/$file" || exit 1
    (cd "$tree" && cargo build --locked --release -p celox --bin celox --example runtime_probe) || exit 1
done
```

## Measure

Choose two logical CPUs on **different physical cores** from the allowed
affinity set. This leaves room for the background JIT while using one
simulation thread. The example assumes CPUs 2 and 4. Run without other heavy
workloads. Page caches may be warm. Each sample has a new working directory
and no persistent simulator cache. Engine order rotates after each round.

```sh
nix develop .#xezim --command python3 scripts/bench-runtime.py \
    --baseline "$old" --candidate "$new" --cpus 2 4 --xezim \
    --suites startup length steady --output work/runtime.json
```

Omit `--xezim` to run without Nix. To run complete processor programs,
install PyYAML and provide a clean checkout at the
[RTLMeter manifest](../rtlmeter/manifest.json) revision.

```sh
python3 scripts/bench-runtime.py --baseline "$old" --candidate "$new" \
    --cpus 2 4 --suites rtlmeter --rtlmeter ../rtlmeter \
    --rtl-cases servant e902 e203 --output work/runtime-rtl.json
```

To compare CPU firmware with the pinned xezim VM, run the following with
PyYAML available in the development shell.

```sh
nix develop .#xezim --command python3 -B scripts/bench-runtime.py \
    --baseline "$old" --candidate "$new" --cpus 2 4 --xezim \
    --suites rtlmeter --rtlmeter ../rtlmeter --rtl-state four-state \
    --rtl-cases e902-memcpy e902-memcpy-32 e906-memcpy c906-memcpy e203-dhry \
    --rtl-interpreter --timeout 350 --output work/firmware.json
```

These cases use one firmware iteration except for `e902-memcpy-32`, which
runs 32. Both E902 cases use the same image. Subtract the one-copy time
from the 32-copy time for each round and divide by 28,241 extra clock
cycles to estimate incremental cost. This estimate includes changes in
JIT activity. The runner checks the iteration count, program output,
success marker and exact cycle count. Use `--suites rtlmeter-first` to
measure startup through a single cycle in a separate process.

For longer runs use `--rtl-cases e902-cmark e906-cmark c906-cmark`
with `--suites rtlmeter` and `--timeout 1200`. Each case runs one iteration
of the upstream CoreMark firmware. The runner checks the firmware's
cycle report, validation message and five checksums. It rejects CRC
errors even when the testbench exits successfully.

The required RTLMeter counts are the counts observed with Celox and
xezim. Each testbench delays `$finish` by one period after detecting
success. On the final rising edge Verilator 5.054 counts one more edge.
Separate runs observed the same finish time and count of completed
falling edges on all three simulators. The firmware cycle counts and
checksums also matched. These short runs measure simulator performance
and do not qualify as processor scores.

For script tests run `python3 -B -m unittest scripts.tests.test_bench_runtime scripts.tests.test_rtlmeter_bench`.

## Read the measurements

- **Startup** measures process launch through successful exit of a short,
  self-checking four-state SV testbench. The cases are an X/Z probe, a
  256-stage combinational chain, 256 registers with a reduction, and a
  16-word FIFO hierarchy with a push and pop. The size is configurable.
  This includes program loading, parsing, initialization, execution, output
  and teardown. Wall time and child CPU time exclude source generation.
- **Length** runs the same SV counter for 1,000, 100,000 and 1,000,000 cycles
  to expose the cost of promotion. The final count and its XOR are checked.
  With `--xezim`, the same inputs and output checks run on the pinned VM.
  Compare wall time and peak RSS across simulators. Celox also reports
  `compile_ns` for initial compilation. Background compilation can overlap
  execution.
- **Steady** drives the public `Simulation::run_until` API with the probe
  built in each checkout. `first_ns` includes building from in-memory source
  and the first cycle. Warm-up runs for at least 250 ms. Each process then
  measures five windows with the same cycle count, calibrated during warm-up
  towards `--window-ms`. Each window is checked outside the timed region.
  Use the median nanoseconds per cycle within each process and then the
  median across processes. Keep comparisons within the same workload.
  The counter, 64-register bank, event-triggered NBA accumulator and FIFO
  use four-state SV mode. The 64-bit Veryl linear congruential generator
  uses a host clock and two-state initialization. Only the latter uses
  host-generated edges. Each cycle must account for two scheduler slots.
  `compiled_pct` counts slots run by the compiled scheduler. At zero, a JIT
  may still have compiled individual entries. A failed entry or a change
  in the number of compiled entries during measurement invalidates the run.
- **RTLMeter** uses the upstream program, success marker and exact clock
  count in two-state mode by default. Each revision runs its own tiered
  default. An independent candidate run explicitly selects `--jit hotspot`
  as a control for changes in strategy. This control runs regardless of the
  default result. It never substitutes for a missing measurement.
- **Memory** is per-process resident memory, including shared mappings.
  CLI peak RSS is measured by GNU time in separate trials. The steady probe
  reads Linux `VmRSS` after the first cycle, after warm-up and after the last
  window, plus `VmHWM` near exit. All JSON memory fields ending in `_kib` are
  KiB. Compare like measurements across builds. Peak RSS and live RSS answer
  different questions.

The JSON includes binary hashes, source revisions, affinity, raw samples
and per-engine medians. A failed engine gets an error and no median.
The runner continues the other comparisons, saves partial results after
each case and exits nonzero if any case failed.
