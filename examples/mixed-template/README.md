# Mixed Veryl + SystemVerilog/UVM Template

A starter project showing how to simulate a [Veryl](https://veryl-lang.org/) DUT with a SystemVerilog **UVM 1.2** testbench using the `celox` CLI (`celox run` + `celox.toml`).

## Structure

```text
examples/mixed-template/
├── Veryl.toml              # Veryl project metadata (project prefix, clock/reset polarity)
├── celox.toml              # Mixed Veryl + SV/UVM build & run manifest
├── scripts/
│   ├── fetch-uvm.mjs       # Fetches pinned UVM 1.2 into third_party/uvm
│   └── verify.mjs          # End-to-end fetch + run + UVM report check
├── src/
│   └── Alu.veryl           # 16-bit clocked Veryl ALU DUT
└── tb/
    ├── alu_if.sv           # SystemVerilog interface
    ├── alu_uvm_pkg.sv      # UVM 1.2 sequence, driver, monitor, scoreboard, env, test
    └── tb_top.sv           # Top-level testbench instantiating mixed_template_Alu
```

## Quick Start

```bash
# 1. Fetch pinned UVM 1.2 sources into third_party/uvm
node scripts/fetch-uvm.mjs

# 2. Run with default tiered Direct JIT
celox run +UVM_TESTNAME=alu_test

# 3. Or run the full fetch + verification check
node scripts/verify.mjs
```

## Notes

- `Veryl.toml` sets `[project] name = "mixed_template"`, so `pub module Alu` is instantiated from SystemVerilog as `mixed_template_Alu`.
- `celox.toml` combines Veryl sources (`src/Alu.veryl`) and SystemVerilog/UVM sources (`third_party/uvm/src/uvm_pkg.sv`, `tb/*.sv`) in one manifest.
- Celox provides built-in UVM DPI helpers (`uvm_dpi_*`, `uvm_re_*`, `uvm_hdl_read`), so no external C compiler or shared library is required to run the UVM testbench.
