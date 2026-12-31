# SystemVerilog Support

Celox can simulate SystemVerilog through its **Rust API**.
Supply your source files and choose a top module. The Vite plugin currently
loads Veryl only; the TypeScript package compiles the sources of a module
definition whose paths end in `.sv` or `.svh` as SystemVerilog.

Celox follows IEEE Std 1800™-2023.
Instead of restating the standard, the
[conformance and deviations page](./systemverilog-reference) separates
**unsupported features**, **partially supported features**, **narrow limitations**, and **intentional deviations**.
Valid IEEE 1800-2023 code not listed there behaves as the standard specifies
(an unlisted difference is a bug). Default mode accepts several
warn-by-default compatibility relaxations; in strict mode (`strict = true` /
`--strict`), accepting unlisted non-IEEE 1800-2023 code is also a bug.

## Start with a module

Add Celox to your Rust project:

```toml
[dependencies]
celox = "*"
```

Pass the source text and its path to `Simulator::from_sv_sources`, followed by
the name of the top module:

```rust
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
sim.tick(clk)?; // Reset the counter.
sim.modify(|io| io.set(rst, 0u8))?;
sim.tick(clk)?; // Count one rising edge.
assert_eq!(sim.get(q), 1u8.into());
```

Supply additional files in the same source list. Each file is a separate
compilation unit; choose the top by its SystemVerilog module name.

## Choose how to drive the design

| What your test needs | API |
| --- | --- |
| Set inputs, evaluate logic and advance clock events from Rust | `Simulator::from_sv_sources` |
| Advance simulation time, run timed processes and execute `final` procedures | `Simulation::from_sv_sources` |
| Include both Veryl and SystemVerilog sources | `Simulator::from_mixed_sources` |

`Simulator::tick` drives the rising edge of the selected event.
`Simulation` tracks time and runs scheduled edges.
A `Simulator` runs no process, so a design with timed processes,
non-constant `initial` blocks, or `final` procedures needs `Simulation`;
building a `Simulator` for one fails with
`SimulatorErrorKind::ProcessRequiresSimulation`.
See the [execution model](./systemverilog-reference#celox-execution-model)
for exactly which processes need `Simulation`.

Use `.four_state(true)` on the builder when your test needs X/Z values.
The [4-state guide](./four-state) explains the state model.
For a mixed hierarchy, build the `Simulation` with
`Simulation::from_sources(veryl).with_sv_sources(sv)`.

## Support overview and deviations

An `Unsupported` diagnostic names the construct and its tracking issue.
For a partially supported feature, check the specific form and data type you use.

| Category | Summary | Reference |
| --- | --- | --- |
| **Not supported** | Negative pulse display declarations in `specify` blocks and PLA modeling tasks (20.16) | [Unsupported features](./systemverilog-reference#what-is-not-supported) |
| **Partially supported** | Examples include checkers, timing checks, module path pulse limits and styles, `disable`, `fork`, `inside`, `case … inside`, interfaces, classes, assertions, coverage and system tasks | [Partially supported features](./systemverilog-reference#partial-support) |
| **Narrow limitations** | Specific restrictions such as non-ANSI port expressions, and loop unrolling bounds | [Narrow limitations](./systemverilog-reference#narrow-limitations) |
| **Deviations (standard code)** | Deliberate differences on valid IEEE 1800-2023 code: program continuous assignment region, cross-module interface static storage, procedural `assign` override timing, run-time `%p`, and `$exit` warnings | [Deviations affecting standard code](./systemverilog-reference#deviations-standard-code) |
| **Permissive non-standard acceptance** | Optional/warn-by-default relaxations (`strict = true` / `--strict` promotes warnings to errors) plus non-standard extensions such as variable `force` selects and `$psprintf` | [Permissive non-standard acceptance](./systemverilog-reference#deviations-nonstandard-code) |

## Mix SystemVerilog and Veryl

Either language may be the top, and a hierarchy may cross the boundary in
both directions. Use `Simulator::from_mixed_sources` to supply both source
lists. Veryl refers to an SV module as `$sv::Module`; SV uses a Veryl
module's emitted name, such as `prj_Module`. Interfaces and `input` /
`output` modports can also cross the boundary.
See [mixed-language designs](./systemverilog-reference#mixed-language).

## DPI-C imports

SystemVerilog code can call C functions. Register
functions or shared libraries with `dpi_function` or `dpi_library`; these
are `unsafe` APIs because the C signatures must match the SV imports. The
`celox run` command links shared libraries with `--dpi-lib PATH` and compiles C
and C++ sources on POSIX hosts with `--dpi-source FILE`. See
[DPI-C imports](./systemverilog-dpi#signatures) for the supported
types, call sites and callbacks into SV.

## Read covergroup coverage and databases {#coverage}

`Simulation::coverage()` and `Simulator::coverage()` return the coverage of
the design's covergroups, and both TypeScript `Simulation` and `Simulator`
expose `coverage()` and `coverageDatabase()` (along with `saveCoverageDb`,
`loadCoverageDb`, and `loadCoverageDatabase`). In SystemVerilog,
`$set_coverage_db_name` and `$load_coverage_db` (IEEE 1800-2023 19.9) persist
and merge coverage databases across runs.

`celox run --coverage-report FILE` writes the report to `FILE` as JSON when
the run ends, also when the run fails. `--coverage-db FILE` writes a portable,
mergeable JSON coverage database, and `--load-coverage-db FILE` (repeatable)
preloads existing databases before running. A run that does not start, such as
one that fails to compile, writes no report or database and leaves any existing
file as it was. Use `celox coverage merge`, `celox coverage report`, and
`celox coverage diff` to combine, inspect, gate, and compare saved databases:

```sh
celox run tb.sv --top tb --coverage-report coverage.json --coverage-db run1.ccdb
celox run tb.sv --top tb --load-coverage-db run1.ccdb --coverage-db run2.ccdb
celox coverage merge run1.ccdb run2.ccdb -o merged.ccdb
celox coverage report merged.ccdb --details --min-coverage 90
celox coverage diff run1.ccdb merged.ccdb
```

In Rust, `coverage_database()` returns a `CoverageDatabase`. Use
`save_coverage_db` and `load_coverage_db` for files and `merge`,
`diff` and `to_report` to work with saved results.

Reports number instances from zero in construction order within each
type and keep results after the last reference is gone. A cross lists
up to `option.cross_num_print_missing` unhit automatic bins. The count
it leaves out is `omittedBins` in JSON and `omitted_bins` in Rust.

See [TypeScript examples](./writing-tests#coverage),
[CLI options](./cocotb#run-an-hdl-testbench-directly) and
[Celox limits](./systemverilog-reference#coverage).

## Find a specific behavior {#semantics-worth-knowing}

- [Unsupported features](./systemverilog-reference#what-is-not-supported)
- [Partially supported features](./systemverilog-reference#partial-support)
- [Narrow limitations](./systemverilog-reference#narrow-limitations)
- [Deviations affecting standard-conforming code](./systemverilog-reference#deviations-standard-code)
- [Permissive acceptance of non-standard code](./systemverilog-reference#deviations-nonstandard-code)
- [Event scheduling choices](./systemverilog-reference#timing-semantics)
- [Time units and precision defaults](./systemverilog-reference#time-and-precision)
- [Random seeds and reproducibility](./systemverilog-reference#random-numbers)
- [Termination and `final` procedures](./systemverilog-reference#celox-execution-model)
- [Memory files (`$readmemh` / `$readmemb`)](./systemverilog-reference#memory-files)

## SystemVerilog emitted by Veryl

The Veryl conformance suite also checks the SystemVerilog emitted by Veryl.
Some cases cannot be emitted or have different language semantics; see the
[remaining exclusions](./systemverilog-reference#systemverilog-emitted-by-veryl).
