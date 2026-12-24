---
layout: home

hero:
  name: Celox
  text: RTL simulation for Veryl and SystemVerilog
  tagline: From source to the first clock in 0.54 seconds on our E906 benchmark. Native code takes over as the test runs.
  actions:
    - theme: brand
      text: Get started
      link: /guide/getting-started
    - theme: alt
      text: Compare clock progress
      link: /benchmarks/clock-progress
    - theme: alt
      text: Try the Playground
      link: https://celox-sim.github.io/celox/playground/

features:
  - title: Run RTL from the command line
    details: Run Veryl or SystemVerilog, choose two-state or four-state values and inspect waveforms.
    link: /guide/cocotb
    linkText: Use the CLI
  - title: Test with TypeScript
    details: Import a Veryl module into Vitest. Generated types check port names, values and hierarchy as you write.
    link: /guide/introduction
    linkText: Write a test
  - title: Follow the native handoff
    details: See how the direct interpreter transfers register values and suspended processes to native code on x86-64 and AArch64.
    link: /internals/architecture
    linkText: Explore the architecture
---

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

[Compare throughput, memory and four-state runs against xezim](./benchmarks/clock-progress.md) · [Parallel execution benchmarks](./benchmarks/parallel.md)
