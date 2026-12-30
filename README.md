# Celox

[![npm version](https://img.shields.io/npm/v/%40celox-sim%2Fcelox.svg)](https://www.npmjs.com/package/@celox-sim/celox)
[![crates.io](https://img.shields.io/crates/v/celox.svg)](https://crates.io/crates/celox)

**Run Veryl and SystemVerilog testbenches straight from source.**
Celox starts eligible tests on an interpreter while it compiles native code
in the background. A long test can switch to the native scheduler without
restarting the simulation.

[Download Celox](https://github.com/celox-sim/celox/releases/latest) ·
[Try the Playground](https://celox-sim.github.io/celox/playground/) ·
[Get started](https://celox-sim.github.io/celox/guide/getting-started) ·
[TypeScript API](https://celox-sim.github.io/celox/api/)

## From RTL to 30.8 million cycles

**Celox reached the first clock in 0.54 seconds and finished in 155.74 seconds**
on the XuanTie E906 RISC-V core running 100 iterations of CoreMark.
We started both tools from the same SystemVerilog sources and rebuilt the
Verilator model for every run.

<picture>
  <source media="(max-width: 700px)" srcset="docs/benchmarks/images/coremark-v0.17.0/long/e906-stacked.svg" />
  <img src="docs/benchmarks/images/coremark-v0.17.0/long/e906.svg" alt="XuanTie E906 in two-state mode. Cumulative cycles from launch and from the first clock for Celox and Verilator" />
</picture>

*The plots time progress markers. We measured total time in separate
runs with logging off.*

| E906 · two-state | Celox 0.17.0 | Verilator 5.054 |
| --- | ---: | ---: |
| Time to first clock | 0.54 s | 15.06 s |
| Total time from source | 155.74 s | 179.33 s |
| Second-half throughput | 205,867 cycles/s | 186,184 cycles/s |
| Peak RSS during simulation | 895 MiB | 24 MiB |

Celox finished **13.2% sooner** and ran **10.6% more cycles per second**
in the second half. Celox's process includes its compiler. Verilator's
separate build peaked at 396 MiB for a single process.

In a separate **four-state** comparison, Celox finished all 10 short
workloads across five RTLMeter designs sooner than xezim 0.11.8.
For example, E906 ran in 0.92 s with Celox and 1.96 s with xezim.

### Three RISC-V cores, two state models

For ten CoreMark iterations, Celox took **26.2% to 36.2% less time**
than Verilator in two-state mode and **41.5% to 75.3% less time**
than xezim in four-state mode. Celox's peak RSS was 3.0 to 3.7 times
that of xezim.

The C906 charts start at launch. A higher line means more cycles
completed at the same time.

<picture>
  <source media="(max-width: 700px)" srcset="docs/benchmarks/images/coremark-v0.17.0/c906-stacked.svg" />
  <img src="docs/benchmarks/images/coremark-v0.17.0/c906.svg" alt="XuanTie C906 cycles since launch. Celox vs Verilator in two-state mode and Celox vs xezim in four-state mode." />
</picture>

Celox finished first in all six comparisons on this machine.
The table shows median time from source to exit. Compare Celox with
Verilator 5.054 in two-state mode and xezim 0.11.8 in four-state mode.

| Core | Cycles | Celox (2-state) | Verilator | Celox (4-state) | xezim |
| --- | ---: | ---: | ---: | ---: | ---: |
| C906 | 2,855,917 | 40.0 s | 54.3 s | 223.2 s | 381.3 s |
| E906 | 3,120,774 | 22.0 s | 30.5 s | 138.3 s | 280.8 s |
| E902 | 4,670,122 | 10.8 s | 16.9 s | 46.3 s | 187.1 s |

At 100 iterations, Celox finished sooner than Verilator on all three
cores. Second-half throughput was 15.8% higher on E902, 10.6% higher
on E906 and 1.9% lower on C906.

<details>
<summary>100 iterations in two-state mode on all three cores</summary>

| Core | Cycles | Celox total | Verilator total | Celox 2nd half (cy/s) | Verilator 2nd half (cy/s) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C906 | 27,837,345 | 304.6 s | 324.3 s | 96,136 | 98,031 |
| E906 | 30,773,579 | 155.7 s | 179.3 s | 205,867 | 186,184 |
| E902 | 46,252,428 | 89.4 s | 109.7 s | 525,588 | 453,875 |

Each total includes a fresh launch from source. The rates measure cycles
per second during the second half of each run.

</details>

All 16 logical CPUs of a Ryzen 7 9800X3D were available.
For each tool and core, we timed four runs without logging and collected
progress in six runs at ten iterations and four runs at 100 iterations.
Each short workload ran eight times. Results depend on the design and host.

[Explore the measurements](https://celox-sim.github.io/celox/benchmarks/clock-progress) ·
[Raw data](benchmarks/clock-progress/v0.17.0) ·
[Run the benchmark](scripts/bench-clock-progress.py)

### Parallel execution (`--threads`)

With `--threads N`, Celox starts in direct JIT mode (`--jit auto`), compiles hot
heavy kernels asynchronously via online-PGO Tier 3 parallel JIT, dispatches them
from the compiled scheduler or persistent multi-cycle `LanePool::run_many` batches,
and cold-skips fast single-core workloads automatically.

Measured on the same Ryzen 7 9800X3D host (`--release` LTO vs Verilator 5.054
with `--threads`, `--prof-pgo`, and GCC C++ PGO):

| Workload | Celox (`native`) | Celox (`tiered`) | Verilator 5.054 |
| --- | --- | --- | --- |
| Veryl 16-Core (`clk.next(500k)`) | `t=8`: **595 ms** sim (**4.45x** vs `t=1`), 2.39 s wall | `t=8`: 299 ms start, **2.17 s** wall | — |
| SV 16-Core Independent (500k cyc) | `t=4`: **636 ms** sim (**3.36x** vs `t=1`), **1.27 s** wall | `t=4`: 96 ms start, 1.46 s wall | `t=4`: 508 ms sim, 6.10 s wall (`+vpgo+cpgo`: 506 ms / 19.5 s) |
| SV 16-Core Shared + Ring (300k cyc) | `t=4`: **476 ms** sim, **0.91 s** wall (`t=8`: **483 ms**) | `t=4`: 77 ms start, 0.98 s wall | `t=4 +vpgo+cpgo`: 494 ms / 18.6 s (`t=8`: 928 ms / 6.40 s) |
| SV 8-Channel AES-like (200k cyc) | `t=8`: **408 ms** sim, **1.04 s** wall | `t=4`: 11 ms start, 1.24 s wall | `t=4`: 305 ms / 8.84 s (`t=8`: 721 ms / 10.2 s) |
| XuanTie E902 CoreMark (`t=4`) | `t=4`: **1.06 s** sim, **3.27 s** wall (`t=1`: 0.97 s) | `t=4`: 161 ms start, 3.41 s wall | `t=4 +vpgo+cpgo`: 1.16 s sim, 47.1 s wall |
| XuanTie E906 CoreMark (`t=4`) | `t=4`: 1.93 s sim, **10.0 s** wall (`t=1`: **1.72 s**) | `t=4`: 469 ms start, **9.72 s** wall | `t=4`: 1.31 s / 26.9 s (`+vpgo+cpgo`: 1.24 s / 84.7 s) |

[Parallel execution benchmarks](https://celox-sim.github.io/celox/benchmarks/parallel) ·
[Parallel simulation guide](https://celox-sim.github.io/celox/guide/parallel-simulation)

## Run a million clock cycles

Install a prebuilt binary on Linux or macOS (x86-64 / AArch64):

```sh
curl -fsSL https://raw.githubusercontent.com/celox-sim/celox/master/scripts/install.sh | sh
```

Or install via Cargo (`cargo binstall celox` for prebuilt binaries, `cargo install celox --locked` from source), download an archive from [GitHub Releases](https://github.com/celox-sim/celox/releases/latest) (including Windows), or use [`celox-sim/install-celox@v1`](https://github.com/celox-sim/install-celox) in GitHub Actions.

Save this SystemVerilog testbench as `counter.sv`:

```systemverilog
module Counter;
  bit clk;
  int unsigned cycles;
  always #1 clk = !clk;
  always @(posedge clk) begin
    cycles++;
    if (cycles == 1_000_000) begin
      $display("Completed %0d cycles", cycles);
      $finish;
    end
  end
endmodule
```

```sh
celox run counter.sv --unlimited --report
```

When a design has a single uninstantiated top-level module, `--top` is inferred
automatically. Look for `Completed 1000000 cycles` in the output. On x86-64 and
AArch64, `CELOX_SCHEDULER_JIT` reports `status=Promoted` when the native
scheduler takes over. The counter keeps its value across the switch. Short tests
can finish on the direct interpreter.

Common flags:

```sh
celox run counter.sv --unlimited --four-state      # preserve X and Z values
celox run counter.sv --unlimited --fst waves.fst   # record compressed FST waveforms
celox run counter.sv --unlimited --cdsp 12345      # stream live waveforms to Surfer
celox run tb.sv --coverage-report coverage.json    # export covergroup coverage as JSON
```

See the [CLI guide](https://celox-sim.github.io/celox/guide/cocotb)
for `celox.toml`, `-f` file lists, DPI-C, Veryl testbenches, checkpoints and cocotb.

## Verified real-world workloads

Celox runs unmodified upstream RTL, UVM and cocotb suites continuously in CI:

| Workload | Scope | Reference |
| --- | --- | --- |
| **XuanTie E902 / E906 / C906** | CoreMark 10-iter & 100-iter (2-state vs Verilator, 4-state vs xezim) | [Clock progress](https://celox-sim.github.io/celox/benchmarks/clock-progress) |
| **Heliodor RISC-V SoC** | Linux 5.15 / 6.6 / 7.1 boot (1–8 harts, Veryl) | [Heliodor benchmarks](https://celox-sim.github.io/celox/benchmarks/heliodor) |
| **Upstream UVM** | `tvip-axi` (all 7 targets) and `antmicro/uvm-examples` in 4-state mode | [upstream-uvm](conformance/upstream-uvm/README.md) |
| **cocotb 2.0 / 2.1 (VPI)** | 534 passing upstream tests (23 configs) + 472 `fpganinja/taxi` tests | [CLI & cocotb](https://celox-sim.github.io/celox/guide/cocotb) · [Taxi](https://celox-sim.github.io/celox/benchmarks/taxi) |
| **IEEE 1800-2023 (`sv-tests`)** | Main, Imported and Cores suites tracked daily | [Verification dashboard](https://celox-sim.github.io/celox/verification/) |

## What you can do today

- Run SystemVerilog (IEEE 1800-2023) and Veryl testbenches directly from source
  with `celox run` or as a Veryl subcommand (`veryl celox`).
- Enable four-state simulation (`--four-state`) to drive, propagate and inspect
  `X` and `Z` values, or run fast two-state simulation by default.
- Run UVM testbenches with built-in Rust constraint solving
  ([Aplite](https://celox-sim.github.io/celox/guide/aplite)), DPI-C
  (`--dpi-source` / `--dpi-lib`) and covergroup JSON reports (`--coverage-report`).
- Stream live interactive waveforms to [Surfer](https://surfer-project.org/) via
  `--cdsp`, or write VCD and FST waveform files.
- Capture `SIGUSR1` live checkpoints (`--restore-checkpoint`) and compare
  snapshots across runs with `celox state diff`.
- Compile Veryl or SystemVerilog designs into native executables for cocotb tests
  through VPI.
- Import `.veryl` modules directly into TypeScript with generated port and
  hierarchy types and test them in Vitest (event-based `Simulator` or time-based
  `Simulation`), or mix Veryl and SystemVerilog modules in one hierarchy.
- Try Veryl and SystemVerilog in the browser
  [Playground](https://celox-sim.github.io/celox/playground/) with VCD waveforms
  and shareable URLs — no installation required.
- Build an external netlist frontend with the Rust SDK and ship its simulator as
  a native application binary or a frontend-specific N-API/WASI addon.
- Run through the custom native backend on x86-64 and AArch64 (including
  parallel `--threads N`), the Cranelift fallback on other native targets, or
  WebAssembly in the browser.

## Quick start (TypeScript & Vitest)

For a Veryl + TypeScript project, install Celox, its Vite plugin, and Vitest:

```bash
npm add -D @celox-sim/celox @celox-sim/vite-plugin vitest
```

Enable the plugin in `vitest.config.ts`:

```typescript
import { defineConfig } from "vitest/config";
import celox from "@celox-sim/vite-plugin";

export default defineConfig({
  plugins: [celox()],
});
```

Given a Veryl module such as `src/Adder.veryl`:

```veryl
module Adder (
    a: input  logic<16>,
    b: input  logic<16>,
    sum: output logic<17>,
) {
    always_comb {
        sum = a + b;
    }
}
```

you can import the design and test it as a typed object:

```typescript
import { describe, expect, test } from "vitest";
import { Simulator } from "@celox-sim/celox";
import { Adder } from "../src/Adder.veryl";

describe("Adder", () => {
  test("adds two values", () => {
    const sim = Simulator.create(Adder);

    try {
      sim.dut.a = 100n;
      sim.dut.b = 200n;
      expect(sim.dut.sum).toBe(300n);
    } finally {
      sim.dispose();
    }
  });
});
```

The Vite plugin analyzes the project and generates TypeScript sidecars, so port
names, signal values, and visible hierarchy are checked by TypeScript. See the
[Getting Started guide](https://celox-sim.github.io/celox/guide/getting-started)
for the required `Veryl.toml` and `tsconfig.json` setup.

## Two simulation styles

`Simulator` gives a test direct control over events. It is a good fit for
combinational blocks and cycle-oriented unit tests:

```typescript
const sim = Simulator.create(Counter);
sim.dut.enable = 1n;
sim.tick();
expect(sim.dut.count).toBe(1n);
sim.dispose();
```

`Simulation` manages clocks and simulation time. It is intended for multi-clock
and time-oriented scenarios:

```typescript
const sim = Simulation.create(Counter);
sim.addClock("clk", { period: 10 });
sim.reset("rst");
sim.runUntil(100);
expect(sim.time()).toBe(100);
sim.dispose();
```

## Architecture

The direct interpreter and the native compiler start from the same
elaboration. The interpreter can execute typed expressions and processes
immediately. The compiler uses symbolic logic, dependency scheduling and
Simulator IR (SIR) to generate code for the design and the scheduler.

```text
Veryl or SystemVerilog
  └─ Analysis and instance binding
       ├─ Direct plan → interpreter → running testbench
       └─ Symbolic logic → SIR → native code ↗
```

The two layouts can pack registers and arrays differently. Celox uses the
same instance and declaration IDs to find live state in both. The compiler
also tracks which register owns a storage location shared by several wires.
This lets the scheduler resume without replaying initialization.

For details, see the
[architecture overview](https://celox-sim.github.io/celox/internals/architecture),
[compiler components](https://celox-sim.github.io/celox/internals/compiler-crate-architecture),
and [SIR reference](https://celox-sim.github.io/celox/internals/ir-reference).

## Project scope

Celox focuses on design-level RTL tests. For SystemVerilog, the
[IEEE 1800-2023 conformance and deviations page](https://celox-sim.github.io/celox/guide/systemverilog-reference)
lists supported subsets, known limits and implementation-defined choices.
Report a discrepancy with a small reproducer and the output of `celox run --report`.

**Upgrading to 0.17.0** · Rebuild native images from source and create new
checkpoints. The saved layout now includes suspended task calls and pending
event controls. To resume an existing checkpoint, keep the Celox build
and sources that created it.

## Documentation

- [Getting Started](https://celox-sim.github.io/celox/guide/getting-started)
- [SystemVerilog Support](https://celox-sim.github.io/celox/guide/systemverilog)
- [IEEE 1800-2023 Verification Dashboard](https://celox-sim.github.io/celox/verification/)
- [Celox CLI and cocotb](https://celox-sim.github.io/celox/guide/cocotb)
- [Writing Tests (TypeScript & Vitest)](https://celox-sim.github.io/celox/guide/writing-tests)
- [Four-State Simulation](https://celox-sim.github.io/celox/guide/four-state)
- [VCD, FST & Surfer Live Waveforms](https://celox-sim.github.io/celox/guide/vcd)
- [Checkpoints & State Diff](https://celox-sim.github.io/celox/guide/checkpoints)
- [Aplite Constraint Solver](https://celox-sim.github.io/celox/guide/aplite)
- [Parallel Simulation](https://celox-sim.github.io/celox/guide/parallel-simulation)
- [Parallel Execution Benchmarks](https://celox-sim.github.io/celox/benchmarks/parallel)
- [External Frontends and Rust Binaries](https://celox-sim.github.io/celox/guide/external-frontends)
- [TypeScript API](https://celox-sim.github.io/celox/api/)
- [Simulator Internals](https://celox-sim.github.io/celox/internals/architecture)
- [GitHub Actions Installer (`install-celox`)](https://github.com/celox-sim/install-celox)
- [Release Policy](.github/RELEASING.md)

## Development

Celox is a Rust and pnpm workspace. On Linux, run `nix develop` to enter the
locked development environment (also used by both devcontainer variants).
See [Development environment](docs/development.md) for nix-direnv setup, mbx
cache placement on Btrfs, and devcontainer host-directory configuration.

Choose local checks using the [change-based validation matrix](CONTRIBUTING.md).
Run the affected regression and integration tests before pushing. Full CI runs
daily on the default branch and on `develop`, including external simulator
comparisons, so broader coverage continues even when no files change.

Architecture discussions, bug reports, and focused experiments are welcome in
[GitHub Issues](https://github.com/celox-sim/celox/issues).

The development environment includes cocotb and Verilator for native VPI
integration tests and SystemVerilog benchmarks. Cargo runs through mbx to share
compiler outputs and manage target directories.

### Reusable language tests

[`celox-test-suite`](crates/celox-test-suite/README.md) provides Veryl and
SystemVerilog cases with reusable stimulus and assertions. Other simulators
can use the same cases to check their results.

## License

Licensed under either [Apache License 2.0](LICENSE-APACHE) or
[MIT](LICENSE-MIT), at your option.
