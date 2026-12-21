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

These are medians from one Ryzen 7 9800X3D machine with all 16 logical
CPUs available. Each tool ran four times per CoreMark measurement and
eight times per short workload. Results depend on the design and host.

[Explore the measurements](https://celox-sim.github.io/celox/benchmarks/clock-progress) ·
[Raw data](benchmarks/clock-progress/v0.17.0) ·
[Run the benchmark](scripts/bench-clock-progress.py)

## Run a million clock cycles

Save this SystemVerilog testbench as `counter.sv`.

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
cargo install celox --locked
celox run counter.sv --top Counter --unlimited --report
```

Look for `Completed 1000000 cycles` in the output. On x86-64 and AArch64,
`CELOX_SCHEDULER_JIT` reports `status=Promoted` when the native scheduler
takes over. The counter keeps its value across the switch. Short tests
can finish on the direct interpreter.

See the [CLI guide](https://celox-sim.github.io/celox/guide/cocotb)
for Veryl testbenches, waveforms and execution options.

## What you can do today

- Import `.veryl` modules directly into TypeScript with generated port and
  hierarchy types.
- Write assertions, fixtures, and parameterized tests with Vitest.
- Choose explicit event-based stepping or scheduled, time-based simulation.
- Exercise multiple clock domains and combinational clock cascades.
- Enable four-state simulation and drive or inspect `X` and `Z` values.
- Override top-level parameters and include test-only Veryl sources.
- Inspect child instances and emit VCD and FST waveforms.
- Compile a Veryl design into a native executable and run cocotb tests through VPI.
- Simulate SystemVerilog designs and timed testbenches from Rust, including
  DPI-C imports and hierarchies that mix Veryl and SystemVerilog modules.
- Build an external netlist frontend with the Rust SDK and ship its simulator as
  a native application binary or a frontend-specific N-API/WASI addon.
- Run through the custom native backend on x86-64 and AArch64, the Cranelift
  fallback on other native targets, or WebAssembly in the browser.

## Quick start

The fastest way to start is the
[`celox-template`](https://github.com/celox-sim/celox-template). For an existing
Veryl project, install Celox, its Vite plugin, and Vitest:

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
- [Writing Tests](https://celox-sim.github.io/celox/guide/writing-tests)
- [Celox CLI and cocotb](https://celox-sim.github.io/celox/guide/cocotb)
- [External Frontends and Rust Binaries](https://celox-sim.github.io/celox/guide/external-frontends)
- [Four-State Simulation](https://celox-sim.github.io/celox/guide/four-state)
- [VCD and FST Waveforms](https://celox-sim.github.io/celox/guide/vcd)
- [TypeScript API](https://celox-sim.github.io/celox/api/)
- [Simulator Internals](https://celox-sim.github.io/celox/internals/architecture)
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
