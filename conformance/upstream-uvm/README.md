# Upstream UVM testbenches

Full CI runs [the suite](suite.json) on the same four-state simulation driver
as the sv-tests shards. The release workflow requires this job to succeed on
the candidate commit. Daily full runs report failures in the Full CI issue.

A simulator can exit successfully after UVM reports data mismatches. Some
of these examples also run in sv-tests, where a case without an assertion
directive can pass on exit status alone. This gate additionally requires the
named test to start exactly once, a sample-specific success signal, one
complete UVM report with zero errors and fatals, and a normal simulation
end. Clocked tests must advance simulation time. The two bidirectional tests
can each emit one `UVM/RSRC/NOREGEX` warning about the dotted resource
name. The pipelined item-done test can emit one `UVM/CFG/SET/DPR` warning
about the legacy configuration API. Any other UVM warning fails the case.

| Case | What the gate checks |
| --- | --- |
| `tvip-axi` | The [TVIP-AXI](https://github.com/taichi-ishitani/tvip-axi) default sample randomizes its configuration and runs both master and slave sequences. Its own data comparisons must pass. A [passive monitor](tvip_axi_monitor.sv) counts 60 write responses and 60 final read beats accepted by the master across the three scenarios. |
| `tvip-axi-ready-delay`, `tvip-axi-out-of-order`, `tvip-axi-read-interleave` | Each run must also show that the configuration switch from the corresponding upstream `test.f` took effect. |
| `tvip-axi-request-delay`, `tvip-axi-response-delay` | Each test enables both upstream switches for its path. The configuration must show both maximum delays set to ten cycles. |
| `tvip-axi-wvalid-first` | With ready and write address delays enabled, the monitor must see write data valid before the first valid write address at the slave. |
| `bidir-get-put`, `bidir-item-done` | Each bidirectional bus sequence reports 40 transactions and no readback mismatches. |
| `adpcm` | The unidirectional driver sends all ten frames. |
| `pipelined-get-put`, `pipelined-item-done` | Both MBUS tests start all four sequences and report successful readback checks. |
| `virtual-sequences` | The virtual sequence checks delivery counts on all four sequencers. This test runs without a clock. |
| `overrides` | The driver checks that the expected overrides took effect. |
| `arbitration`, `grab-lock` | The drivers count the requests from each sequence under strict FIFO and user arbitration. |
| `sequencer-discovery` | The virtual sequence finds its sequencers by hierarchy. |
| `many-to-one` | The layered sequence reaches its terminating item and reports completion. |

The bus, sequence and arbitration examples come from
[uvm-examples](https://github.com/antmicro/uvm-examples).
The TVIP-AXI file order follows the upstream `sample/work/makefile` and its
`compile.f` lists. The spelling of `UVM_OBJECT_MUST_HAVE_CONSTRUCTO` comes
from `sample/work/vcs.mk`. All seven upstream make targets run separately.
The flags from one target's `test.f` go to the same simulation through
repeated `--plusarg` options. Each `--simvariant` starts a separate run in
the sv-tests driver. The monitor instantiates the upstream top without
modifying the checkout or driving any signals.

## Reproduce a run

From the repository root, use the same release profile as CI.

```sh
CARGO_PROFILE_RELEASE_LTO=off cargo build --locked --release -p celox --example sv_tests
mkdir -p work
node scripts/run-upstream-uvm.mjs target/release/examples/sv_tests \
  work/upstream-uvm-sources work/upstream-uvm-results
```

Append one or more case names to select a subset. Use a fresh results path
for each run. The runner fetches each pinned Git commit on first use and
checks the revision and working tree before reusing it. Cases run serially
to bound memory use. A failure leaves the remaining cases enabled.

The `upstream-uvm-results` artifact includes `results.json` with revisions,
timings, counts and failures, and a directory per case with `args.json`,
`simulation.log` and any files the testbench created. Full CI keeps it for
14 days, including on failure.

## Add a sample

Pin the project and any dependencies by full commit ID in [suite.json](suite.json).
Keep upstream files unchanged. Reproduce the upstream build order, defines,
include paths and selected test. Choose an observable result that proves
the workload ran, such as the expected number of transfers and a scoreboard
pass message. Run the case and check its saved output. Cover false successes
in [the runner tests](../../scripts/run-upstream-uvm.test.mjs) and run
`node --test scripts/run-upstream-uvm.test.mjs`. Every case in the manifest
is required in full CI.

## Reproducing the UBUS blocker

The pinned UVM library also ships the
[two-master UBUS example](https://github.com/chipsalliance/uvm-verilator/blob/c68f035f9c8e965807082495c5a667729afe3aa8/examples/integrated/ubus/sv/ubus_if.sv#L92-L116).
Its interface uses multi-cycle concurrent assertions inside an `always`
block, including `$rose(sig_reset) |=> sig_reset[*2]`. Celox currently
rejects these during analysis. Keep the assertions intact when adding the
case to the gate. After fetching the suite sources, reproduce it with

```sh
uvm=work/upstream-uvm-sources/uvm
ubus=$uvm/examples/integrated/ubus
target/release/examples/sv_tests --mode simulation --state-mode 4state --single-unit \
  --top ubus_tb_top --include "$uvm/src" --include "$ubus/sv" --include "$ubus/examples" \
  --define UVM_USE_RESOURCE_CONVERTER --simvariant +UVM_TESTNAME=test_2m_4s \
  -- "$uvm/src/uvm_pkg.sv" "$ubus/examples/ubus_tb_top.sv"
```
