# @celox-sim/celox

TypeScript runtime for the [Celox](https://github.com/celox-sim/celox) RTL simulator.
Simulate Veryl and SystemVerilog modules from Vitest or Node.js using a custom native JIT backend on x86-64 and AArch64.

[Documentation](https://celox-sim.github.io/celox/) ·
[Getting Started](https://celox-sim.github.io/celox/guide/getting-started) ·
[TypeScript API](https://celox-sim.github.io/celox/api/) ·
[Playground](https://celox-sim.github.io/celox/playground/)

## Install

```bash
npm add -D @celox-sim/celox @celox-sim/vite-plugin vitest
```

## Example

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

Use `Simulator` for explicit event stepping and `Simulation` for multi-clock, time-based simulation, four-state (`X`/`Z`) inspection, and VCD/FST waveforms.
