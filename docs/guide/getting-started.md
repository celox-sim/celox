# Getting Started

Choose the workflow that fits your project:

- **CLI (SystemVerilog & Veryl)** — run HDL testbenches directly from source, record waveforms, or drive cocotb (no Node.js required).
- **TypeScript & Vitest (Veryl)** — import `.veryl` modules as strongly typed objects in Vitest.

::: tip Try without installing
The [Celox Playground](https://celox-sim.github.io/celox/playground/) runs both **Veryl** and **SystemVerilog** in the browser with a built-in VCD waveform viewer and shareable links — try [SV: Counter (Waveform)](https://celox-sim.github.io/celox/playground/?example=sv_counter_vcd).
:::

## Option 1: CLI Quick Start (SystemVerilog & Veryl)

### Install `celox`

Install prebuilt binaries on Linux or macOS (x86-64 / AArch64):

```sh
curl -fsSL https://raw.githubusercontent.com/celox-sim/celox/master/scripts/install.sh | sh
```

Alternative installation methods:

- **Prebuilt via Cargo**: `cargo binstall celox`
- **From source**: `cargo install celox --locked`
- **Windows / manual download**: archives on [GitHub Releases](https://github.com/celox-sim/celox/releases/latest)
- **GitHub Actions**: [`celox-sim/install-celox@v1`](https://github.com/celox-sim/install-celox)

Both `celox` and `veryl-celox` are installed, so Veryl 0.20.3+ also supports `veryl celox run ...`.

### Run your first SystemVerilog testbench

Save the following as `counter.sv`:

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

Run it directly from source — when there is a single uninstantiated top-level module, `--top` is inferred automatically:

```sh
celox run counter.sv --unlimited --report
```

Useful next flags:

```sh
celox run counter.sv --four-state                  # preserve X and Z values
celox run counter.sv --fst waves.fst               # record FST waveforms
celox run counter.sv --cdsp 12345                  # stream live waveforms to Surfer
celox run dut.sv tb.sv                             # multi-file design (infers Tb as sole top)
celox run test/Top.veryl                           # run a Veryl #[test] module
```

For multi-file `celox.toml` manifests, `-f` file lists, DPI-C, checkpoints, and cocotb VPI builds, see the [Celox CLI and cocotb guide](./cocotb.md).

---

## Option 2: TypeScript & Vitest (Veryl)

### Prerequisites

- [Node.js](https://nodejs.org/) (v18+)
- A package manager ([npm](https://docs.npmjs.com/), [pnpm](https://pnpm.io/), [yarn](https://yarnpkg.com/), etc.)
- [Rust](https://www.rust-lang.org/tools/install) toolchain -- only required when a prebuilt native addon is not available for your platform

### Project Setup

Create a new project directory and initialize it:

```bash
mkdir my-celox-project && cd my-celox-project
npm init -y
npm pkg set type=module
```

Install Celox and Vitest:

```bash
npm add -D @celox-sim/celox @celox-sim/vite-plugin vitest
```

It is also worth ignoring the generated sidecar directory up front:

```bash
printf ".celox/\n" >> .gitignore
```

After following the steps below, your project will look like this:

```
my-celox-project/
├── .celox/               # generated type sidecars (do not commit)
├── Veryl.toml            # Veryl project config
├── vitest.config.ts      # Vitest + Celox plugin
├── tsconfig.json
├── package.json
├── src/
│   └── Adder.veryl       # Veryl design files
└── test/
    └── adder.test.ts     # TypeScript testbenches
```

#### Veryl.toml

Create a `Veryl.toml` at the project root:

```toml
[project]
name    = "my_project"
version = "0.1.0"

[build]
clock_type = "posedge"
reset_type = "async_low"
sources    = ["src"]
```

#### vitest.config.ts

```typescript
import { defineConfig } from "vitest/config";
import celox from "@celox-sim/vite-plugin";

export default defineConfig({
  plugins: [celox()],
});
```

#### tsconfig.json

```json
{
  "compilerOptions": {
    "target": "ES2022",
    "module": "ES2022",
    "moduleResolution": "bundler",
    "strict": true,
    "esModuleInterop": true,
    "skipLibCheck": true,
    "allowArbitraryExtensions": true,
    "rootDirs": ["src", ".celox/src"]
  },
  "include": ["test", "src", ".celox/src"]
}
```

### Write a Veryl Module

Create `src/Adder.veryl`:

```veryl
module Adder (
    clk: input clock,
    rst: input reset,
    a: input logic<16>,
    b: input logic<16>,
    sum: output logic<17>,
) {
    always_comb {
        sum = a + b;
    }
}
```

### Write a Test

Create `test/adder.test.ts`:

```typescript
import { describe, test, expect } from "vitest";
import { Simulator } from "@celox-sim/celox";
import { Adder } from "../src/Adder.veryl";

describe("Adder", () => {
  test("adds two numbers", () => {
    const sim = Simulator.create(Adder);
    try {
      sim.dut.a = 100n;
      sim.dut.b = 200n;
      sim.tick();
      expect(sim.dut.sum).toBe(300n);
    } finally {
      sim.dispose();
    }
  });
});
```

The Vite plugin automatically analyzes your `.veryl` files and generates TypeScript sidecars in `.celox/`, so imports like `import { Adder } from "../src/Adder.veryl"` are fully typed. Signal values are generally handled as `bigint`.

### Run Tests

Add a test script to `package.json`:

```json
{
  "scripts": {
    "test": "vitest run",
    "test:watch": "vitest"
  }
}
```

Then run:

```bash
npm test
```

## Next Steps

- [Celox CLI and cocotb](./cocotb.md) -- CLI execution, `celox.toml`, DPI-C, checkpoints, and VPI cocotb builds.
- [SystemVerilog Support](./systemverilog.md) -- IEEE 1800-2023 conformance, Rust API, and mixed Veryl/SV hierarchies.
- [Writing Tests](./writing-tests.md) -- Event-based and time-based TypeScript simulation patterns.
- [Waveform Output (VCD and FST)](./vcd.md) -- Recording waveforms and live Surfer streaming (`--cdsp`).
- [Playground](https://celox-sim.github.io/celox/playground/) -- Try Veryl and SystemVerilog in the browser.
