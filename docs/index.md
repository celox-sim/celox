---
layout: home

hero:
  name: Celox
  text: Fast RTL simulation for SystemVerilog and Veryl
  tagline: From source to the first clock in 0.54 seconds on XuanTie E906. Native code takes over mid-run — with 2-state, 4-state, UVM, cocotb, and Surfer live waveforms.
  actions:
    - theme: brand
      text: Get started
      link: /guide/getting-started
    - theme: alt
      text: Try the Playground
      link: https://celox-sim.github.io/celox/playground/
    - theme: alt
      text: Benchmarks
      link: /benchmarks/clock-progress
    - theme: alt
      text: Verification
      link: /verification/

features:
  - title: Zero-wait CLI for SystemVerilog & Veryl
    details: Run single-file or multi-file testbenches directly from source in two-state or four-state mode, with automatic top-module inference and native tiered JIT promotion.
    link: /guide/cocotb
    linkText: Use the CLI
  - title: UVM, cocotb & live debugging
    details: Verified on upstream UVM testbenches (TVIP-AXI, uvm-examples) and cocotb 2.0/2.1. Stream live waveforms to Surfer (--cdsp), write FST/VCD, export covergroup JSON, and save SIGUSR1 checkpoints.
    link: /guide/vcd
    linkText: Waveforms & debugging
  - title: Typed TypeScript & Vitest workflows
    details: Import Veryl modules directly into Vitest with generated port and hierarchy types, or test SystemVerilog and Veryl in the shareable WebAssembly Playground.
    link: /guide/writing-tests
    linkText: Write TypeScript tests
  - title: Custom x86-64, AArch64 & parallel JIT
    details: Start on the direct interpreter and hand off registers and suspended processes to native code mid-run, or scale multi-core workloads with --threads N.
    link: /internals/architecture
    linkText: Explore the architecture
---

## Install in one command

Download prebuilt `celox` and `veryl-celox` binaries for Linux or macOS (x86-64 / AArch64):

```sh
curl -fsSL https://raw.githubusercontent.com/celox-sim/celox/master/scripts/install.sh | sh
```

Or install with `cargo binstall celox`, `cargo install celox --locked`, download archives from [GitHub Releases](https://github.com/celox-sim/celox/releases/latest) (including Windows), or use [`celox-sim/install-celox@v1`](https://github.com/celox-sim/install-celox) in GitHub Actions.

## How quickly can you run a RISC-V core?

Celox 0.17.0 reached the first clock of the XuanTie E906 in **0.54 seconds**.
It finished 100 CoreMark iterations in **155.74 seconds**. Verilator 5.054
took 15.06 seconds and 179.33 seconds, respectively. Both started from
SystemVerilog source, including a fresh Verilator build every time.

<picture>
  <source media="(max-width: 700px)" srcset="./benchmarks/images/coremark-v0.17.0/long/e906-stacked.svg" />
  <img src="./benchmarks/images/coremark-v0.17.0/long/e906.svg" alt="XuanTie E906 in two-state mode. Cumulative cycles from launch and from the first clock for Celox and Verilator" />
</picture>

The charts show medians of four two-state runs per tool on a Ryzen 7 9800X3D.
The first panel includes startup. The second starts at the first clock of each run.
We measured total time separately without progress logging.

[Compare throughput, memory and four-state runs against xezim](./benchmarks/clock-progress.md) · [Parallel execution benchmarks](./benchmarks/parallel.md) · [Verification dashboard](./verification/index.md)
