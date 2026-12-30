# celox

Fast RTL simulator for **SystemVerilog (IEEE 1800-2023)** and **Veryl**, written in Rust.
Celox starts eligible tests immediately on a direct interpreter and promotes hot simulation loops to native x86-64/AArch64 machine code in the background without restarting.

- **Two-state and four-state (`X`/`Z`)** simulation in one tool
- **CLI, Rust API, TypeScript/Vitest, cocotb (VPI), and WebAssembly Playground**
- **UVM, DPI-C, covergroup JSON reports, VCD/FST waveforms, Surfer live streaming (`--cdsp`), and `SIGUSR1` checkpoints**

[Documentation](https://celox-sim.github.io/celox/) ·
[Getting Started](https://celox-sim.github.io/celox/guide/getting-started) ·
[Playground](https://celox-sim.github.io/celox/playground/) ·
[Benchmarks](https://celox-sim.github.io/celox/benchmarks/clock-progress) ·
[GitHub](https://github.com/celox-sim/celox)

## Install the CLI

Download a prebuilt binary (Linux and macOS, x86-64 and AArch64):

```sh
curl -fsSL https://raw.githubusercontent.com/celox-sim/celox/master/scripts/install.sh | sh
```

Or install with Cargo:

```sh
cargo binstall celox       # prebuilt binary from GitHub Releases
cargo install celox --locked  # build from source
```

In GitHub Actions, use [`celox-sim/install-celox@v1`](https://github.com/celox-sim/install-celox).

Installation provides both `celox` and `veryl-celox` (so Veryl 0.20.3+ runs `veryl celox`).

## Quick start (CLI)

```sh
celox run tb.sv                    # auto-detects the single top module
celox run tb.sv --four-state       # preserve X and Z values
celox run tb.sv --fst waves.fst    # record FST waveforms
celox run tb.sv --cdsp 12345       # stream live waveforms to Surfer
celox run tb.sv --coverage-report coverage.json
```

See the [CLI and cocotb guide](https://celox-sim.github.io/celox/guide/cocotb) for `celox.toml`, `-f` file lists, DPI-C, checkpoints, and VPI builds.

## Quick start (Rust API)

```toml
[dependencies]
celox = { version = "0.19", default-features = false, features = ["host-runtime"] }
```

```rust,ignore
use celox::Simulator;
use std::path::Path;

let source = r#"
    module Counter(input logic clk, input logic rst, output logic [7:0] q);
        always_ff @(posedge clk) q <= rst ? 8'd0 : q + 8'd1;
    endmodule
"#;
let mut sim = Simulator::from_sv_sources(
    vec![(source, Path::new("counter.sv"))],
    "Counter",
)
.build()?;

let clk = sim.event("clk");
let rst = sim.signal("rst");
let q = sim.signal("q");
sim.modify(|io| io.set(rst, 1u8))?;
sim.tick(clk)?;
sim.modify(|io| io.set(rst, 0u8))?;
sim.tick(clk)?;
assert_eq!(sim.get(q), 1u8.into());
```

## Crate features

The default `host-runtime` feature provides native, interpreter, and tiered execution, and the default `cli` feature builds the `celox` and `veryl-celox` binaries. A library that does not need the CLI can disable default features and enable only `host-runtime`.

| Feature | Enables |
| --- | --- |
| `cranelift` | `build_cranelift()` and the Cranelift JIT backend |
| `wasm-runtime` | `build_wasm()` using Wasmtime |
| `wasm-component` | Hosting Veryl `.wasm` component libraries |
| `veryl-reference` | Development comparisons against upstream Veryl's simulator |

Native component libraries and WASM byte generation do not need Wasmtime.
Cross-codegen features enable Cranelift for their host execution fallback.

## External frontends

External frontend crates can target Celox's shared backend and runtime via `Simulator::from_frontend` after lowering their own artifact through `celox-frontend-sdk`:

```rust,ignore
pub use celox::Simulator;

pub trait MyFrontendSimulatorExt: Sized {
    fn from_my_artifact(artifact: MyArtifact) -> Result<Self, MyError>;
}

impl MyFrontendSimulatorExt for Simulator {
    fn from_my_artifact(artifact: MyArtifact) -> Result<Self, MyError> {
        let celox_artifact = lower_to_celox(&artifact)?;
        Ok(Simulator::from_frontend(celox_artifact).build()?)
    }
}
```

See the [external frontend guide](https://celox-sim.github.io/celox/guide/external-frontends) for the complete adapter pattern and artifact format limits.

Celox is under active development and its Rust API is not yet covered by a 1.0 stability guarantee.
