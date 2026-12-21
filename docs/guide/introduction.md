# Introduction

Celox runs [Veryl](https://veryl-lang.org/) and
[SystemVerilog](./systemverilog.md) designs. Use the [command line](./cocotb.md)
for an existing HDL testbench, or import a `.veryl` module into Vitest to
drive its inputs and check its outputs from TypeScript.

::: tip Try it in your browser
The [Celox Playground](https://celox-sim.github.io/celox/playground/) runs Veryl
designs without installing a local toolchain.
:::

## What you can do

- Import Veryl modules directly from TypeScript with generated port types.
- Test combinational and sequential designs with manual or scheduled clocks.
- Access child-instance ports when a test needs hierarchy visibility.
- Simulate `X` and `Z` values with optional four-state mode.
- Write VCD and FST waveforms for GTKWave, Surfer, and other viewers.
- Override value parameters and include test-only Veryl sources.

## Run a testbench from source

```sh
celox run test/Top.sv --top Top --report
```

On x86-64 and AArch64, eligible single-threaded tests start on the direct
interpreter. When a longer test switches to native code, the report
shows when it took over. See [clock progress](../benchmarks/clock-progress.md)
to compare time to the first clock, sustained throughput and memory use.

The TypeScript API compiles the design when it creates a simulator.
It selects the native backend on x86-64 and AArch64, or Cranelift on other
supported native targets. The Playground runs WebAssembly.

## Choose a simulation style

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

Start with [Getting Started](./getting-started.md) to set up a project, then use
[Writing Tests](./writing-tests.md) for the complete testbench workflow. The
[API Reference](/api/) lists the available TypeScript classes and options.

Compiler and runtime design details are kept separately in
[Simulator Architecture](/internals/architecture).
