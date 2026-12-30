# Introduction

Celox runs [SystemVerilog](./systemverilog.md) (IEEE 1800-2023) and
[Veryl](https://veryl-lang.org/) designs. Use the [command line](./cocotb.md)
for HDL testbenches, UVM, or cocotb, use the Rust API for embedded simulation,
or import a `.veryl` module into Vitest to drive its inputs and check its
outputs from TypeScript.

::: tip Try it in your browser
The [Celox Playground](https://celox-sim.github.io/celox/playground/) runs both
**Veryl** and **SystemVerilog** designs in WebAssembly with a VCD waveform viewer
and shareable URLs — no local toolchain required.
:::

## What you can do

- Run SystemVerilog and Veryl testbenches directly from source via `celox run`
  (or `veryl celox`) with automatic top-module inference.
- Simulate `X` and `Z` values with `--four-state`, or run fast two-state
  simulation by default.
- Run UVM testbenches with built-in Rust constraint solving ([Aplite](./aplite.md)),
  DPI-C, and covergroup JSON reports (`--coverage-report`).
- Write VCD and FST waveforms for GTKWave and [Surfer](https://surfer-project.org/),
  or stream live interactive waveforms to Surfer with `--cdsp`.
- Capture `SIGUSR1` checkpoints (`--restore-checkpoint`) and compare simulation
  states with `celox state diff`.
- Build native VPI executables to run [cocotb](./cocotb.md) test suites.
- Import Veryl modules directly from TypeScript with generated port and hierarchy
  types, override parameters, and test with manual (`Simulator`) or scheduled
  (`Simulation`) clocks.

## Run a testbench from source

```sh
celox run test/Top.sv --report
```

On x86-64 and AArch64, eligible single-threaded tests start on the direct
interpreter. When a longer test switches to native code, the report
shows when it took over. See [clock progress](../benchmarks/clock-progress.md)
to compare time to the first clock, sustained throughput and memory use.

The TypeScript API compiles the design when it creates a simulator.
It selects the native backend on x86-64 and AArch64, or Cranelift on other
supported native targets. The Playground runs WebAssembly.

## Choose a TypeScript simulation style

Use `Simulator` when a test should control events explicitly. It is a good fit
for cycle-oriented unit tests:

```typescript
const sim = Simulator.create(Counter);
sim.dut.enable = 1n;
sim.tick();
expect(sim.dut.count).toBe(1n);
sim.dispose();
```

Use `Simulation` when a test needs scheduled clocks and simulation time. It is a
better fit for multi-clock or time-oriented scenarios.

## Next steps

Start with [Getting Started](./getting-started.md) to install the CLI or set up
a TypeScript project, then explore [Celox CLI and cocotb](./cocotb.md),
[SystemVerilog Support](./systemverilog.md), or [Writing Tests](./writing-tests.md).
The [API Reference](/api/) lists the available TypeScript classes and options.

Compiler and runtime design details are kept separately in
[Simulator Architecture](/internals/architecture).
