# celox-test-suite

Reusable language tests for compiler and simulator implementations, in two
suites that share one adapter contract and one script language:

- [`veryl`](src/veryl): 737 Veryl cases (`src/veryl/cases/*.vtest`);
- [`sv`](src/sv): SystemVerilog cases (`src/sv/cases/*.vtest`).

Each case's sources, input sequence, and assertions live together in a script
file, independent of any host language. The default dependency graph contains
numeric support and Veryl standard library sources, with no Celox, parser, or
simulator dependency.

## Use from another project

Until this crate is published, use a path dependency on this directory, or a Git
dependency on the revision containing it:

```toml
[dev-dependencies]
celox-test-suite = { path = "../celox/crates/celox-test-suite" }
```

Implement `Backend` for a wrapper around your simulator. A compiler factory
receives `Design` (source files, top module, and two/four-state mode) and returns
a fresh `Box<dyn Backend>`. The four required operations are `write`, `read`,
`eval_comb`, and `tick`; the shared driver handles integer conversions, batched
writes, and stable signal handles.

Self-checking native testbenches use `Design::new(source, top)`
and `Simulator::run_testbench()`. Implement the optional `Backend::run_testbench`
operation to execute their HDL stimulus and assertions; its default returns an
unsupported-operation error. The `hierarchical_assignment` cases use this path,
including Celox's four-backend suite harness, so their hierarchical HDL writes
are exercised rather than replaced by host-side signal writes.

The Verilator and Icarus adapters emit the native test module after normal Veryl
analysis, translate single-condition `$assert` calls into fatal SV assertions,
and require an explicit `$finish` and a successful process exit. The harnesses
check completion through simulator state or a VPI callback; HDL stdout is only
logged and cannot report successful completion.
Missing completion, failed assertions, and the existing 30-second process timeout
all fail the case. Native-only `$tb` components are not translated by this path.
The normal catalogue commands discover and run these cases:

```sh
cargo run -p celox-test-suite --features verilator --bin verify-verilator -- --filter hierarchical_assignment::
cargo run -p celox-test-suite --features icarus --bin verify-icarus -- --filter hierarchical_assignment::
```

```rust
use celox_test_suite::Factory;
use celox_test_suite::veryl::{case, cases};
use celox_test_suite::Category;

fn check_operators(compile: &mut Factory<'_>) {
    for case in cases().filter(|case| case.category == Category::Operators) {
        case.run(compile);
    }
}

fn reproduce_one(compile: &mut Factory<'_>) {
    case("operators::test_bitwise_operations").unwrap().run(compile);
}
```

A factory can capture compiler configuration or connections to an external
process. Integrate each `TestCase` into your preferred test harness using its
stable `group::test_name` identifier. Failed assertions panic; compiler and
adapter errors also fail simulation tests. Eight cases instead specify
`Expectation::CompilationError`: their designs must be rejected by the compiler.
Factories return `Err(CompilationRejected(diagnostic).into())` for a language
rejection. The public marker is available without optional features. Ordinary
errors (including unavailable tools, I/O failures, timeouts, and unsupported
adapter operations) fail negative cases too; panics also fail them. The crate
never silently ignores cases.
`tests/external_adapter.rs` is an executable example using a small independent
behavioral model and verifies that incorrect results are rejected.

## Adapter contract

- All signal values are arbitrary-width unsigned bit patterns (`BigUint`).
  Signed scalar writes preserve the scalar's two's-complement representation.
- Four-state values use `(payload, mask)`: 0 = `(0,0)`, 1 = `(1,0)`,
  X = `(1,1)`, Z = `(0,1)` per bit. Translate your simulator's encoding at the
  adapter boundary. Two-state reads return a zero mask.
- Use the compiled signal's width to truncate/extend writes. Array element zero
  occupies the least-significant bits; successive elements occupy higher bits.
- `write` stages a value without settling. `eval_comb` settles all pending
  changes. `read` observes settled values, including after a direct write.
  `tick` executes the named event once and settles its consequences. Event names
  can refer to clocks or asynchronous resets; use the declaration's polarity.
- A design with `Design::timed` is driven by `run_until` and `run_to_finish`
  instead of `tick`: the simulator runs the design's own processes, delays
  and clocks. `run_until` advances to the given time in the design's time
  units and fails when the design has finished by then; `run_to_finish` rejects
  an already-finished design, runs until a process calls `$finish`, and fails
  when the events run out first. A
  `write` in a timed case takes effect at the current time, and `eval_comb`
  also resumes the processes it woke, as a simulator's settle step does. A
  time later than `RUN_UNTIL_LIMIT` (`i64::MAX / 1000`) is out of range in
  every adapter. The optional methods' defaults return an
  unsupported-operation error.
- Start each design with fresh storage: zero for two-state signals and X for
  four-state signals. Initial combinational outputs must be readable before an
  input is written. Generic clock/reset types use Veryl's defaults (positive
  edge / asynchronous active-low reset).
- `SignalPath` distinguishes top-level names from hierarchical instance paths.
  Each `Instance.index` is `None` for an ordinary instance or `Some(index)` for
  an array element, including zero. For example,
  `child_signal(&[("unit", Some(0)), ("leaf", None)], "data")` preserves
  `unit[0].leaf.data`. Internal signals are observable in
  some cases; do not optimize away required observations.

These are the stimulus conventions inherited from the original test suite.
Simulator agreement alone does not establish language conformance. A compiler
that deliberately uses different initialization or scheduling must account for
that in its runner, with explicit exclusions and reasons.

The `operators::test_ff_comb_constant_folding_consistency` case checks the
combinational constant expression before the clock and both outputs after it.
The separate `operators::test_ff_constant_two_state_initialization` case checks
that a constant-driven FF starts at zero in two-state mode and captures its
constant on the first clock. Runners with a different initialization policy can
explicitly exclude the latter with a reason while retaining the folding checks;
this separation does not relax the shared zero-initialization contract.

The two aliased function-output cases accept either copy-out order: IEEE
1800-2023 specifies blocking copy-out but does not order different output
formals. Each case also checks named binding using distinct destinations with
exact expected values. Their legacy case IDs mentioning argument/source order
are retained for compatibility; they no longer require that order.

The `$bits` signedness and function-input width cases use the checked SV
requirements as their oracle, even where current Veryl or Celox produces a
different result. Those implementations fail the shared assertions; the suite
does not substitute their current values. Celox's test harness ignores only
the affected backend variants until their implementations are fixed, with the
reasons and observed failures retained in [the review](MISMATCH_REVIEW.md#2-bits-and-function-argument-sizing-require-the-sv-results).
The passing SV frontend variant and both external simulators remain enabled.

## Corpus organization

| Category | Coverage |
| --- | --- |
| `Combinational` | assignments, dependencies, procedural observations |
| `Operators` | arithmetic, comparisons, shifts, concatenation, wide values |
| `Types` | signedness, casts, context widths, enums, structs, parameters |
| `Arrays` | literals, indexing, writes, nonblocking array assignments |
| `Hierarchy` | instances, generics, packages, interfaces |
| `Sequential` | clocks, resets, flip-flops, counters, nonblocking assignments |
| `FourState` | X/Z propagation, comparisons, arithmetic and storage |
| `Functions` | function arguments and system functions |
| `ControlFlow` | branches, loops, dynamic bounds |
| `StandardLibrary` | RAM, FIFO, codecs, delays, edge detection, muxes, LFSR |
| `Regression` | complete reproductions of previously failing designs |

A case's category is its main topic, not a complete capability list. For
example, a sequential case may request four-state mode through `Design`.
The corpus was extracted against Veryl 0.21.0; the optional emitter and the
standard library dependency follow this workspace's Veryl version.

### Expectations beyond SV

`TestCase::tags` exposes reviewed expectations that require additional or
different behavior from portable SystemVerilog. `TestTag::as_str()` supplies
stable machine-readable names and `TestTag::reason()` supplies the rationale
with IEEE 1800-2023 clauses where applicable. These are properties of the shared assertions,
independent of backend ignores, emission failures, and simulator bugs. A tagged
case still runs its original assertions by default.

| Tag | Additional expectation |
| --- | --- |
| `optional_annex_d_task` | Requires a system task described in informative Annex D of IEEE 1800-2023 |
| `evaluation_order` | A specific order for effectful input arguments or expression operands (13.5, 11.4.2) |
| `assignment_pattern_evaluation` | Source order or evaluation count for effectful array-pattern items (10.9.1, 11.4.2) |
| `deferred_function_effects` | Celox FF function effects are deferred so later statements read old state, whereas SV copy-out is blocking (4.9.7) |
| `eager_assertion_messages` | Veryl `$assert` / `$assert_continue` message argument effects occur even on success; these calls have no standard SV counterpart |
| `two_state_zero_division` | The suite's two-state model returns zero for division/remainder by zero, including four-state `logic` destinations in emitted SV (11.3.4, 11.4.3) |
| `two_state_initialization` | An explicit check of zero-initialized storage even for emitted four-state `logic` (6.8, Table 6-7) |
| `two_state_time_zero_settle` | Two-state `always @*` and sensitivity-list processes run once at time zero, after the initial blocks, as Verilator settles them, whereas SV has them wait for a change (9.2.2.2, 9.4.2) |

The initial review tags 21 cases; cases may carry multiple tags. Matching a
word such as `source_order` in a case name is insufficient: the two output
alias cases already accept either copy-out order and are untagged. Ordinary
sequential statement order, eager pass-by-value inputs before a callee starts,
and short-circuiting inside that callee are SV requirements. Those cases are
not tagged merely because their names mention order or eager effects.

Consumers can select the extra expectations explicitly:

```rust
use celox_test_suite::TestTag;
use celox_test_suite::veryl::cases;

let ordered: Vec<_> = cases()
    .filter(|case| case.tags.contains(&TestTag::EvaluationOrder))
    .collect();
let without_extra_sv_expectations: Vec<_> = cases()
    .filter(|case| !case.has_stronger_than_sv_expectations())
    .collect();
```

This is a review of known extra expectations, not certification of every
untagged case. The general adapter contract still applies, including initial
two-state zero storage even when Veryl emits `logic`. Unsupported Veryl syntax
and emitter limitations remain separately documented in [LIMITATIONS.md](LIMITATIONS.md).

Both external runners provide `--list` to emit a JSON catalogue without
invoking the emitter or any simulator, and `--exclude-stronger-than-sv` to
select only untagged cases for listing or execution. Empty selections fail.

```sh
cargo run -q -p celox-test-suite --features icarus --bin verify-icarus -- \
  --list > /tmp/veryl-catalogue.json
jq '.cases[] | select(.stronger_than_sv) | {name, tags, tag_reasons}' \
  /tmp/veryl-catalogue.json
cargo run -p celox-test-suite --features verilator --bin verify-verilator -- \
  --exclude-stronger-than-sv --jobs 8
```

## Writing cases

`src/veryl/cases/` and `src/sv/cases/` contain the canonical cases, one script
file per group. The language is documented in the `script` module; in short:

```text
(group operators (category operators))

(case test_pow_operator_constant_exponent
  (source "test.veryl" #"
module Top (a: input logic<8>, o: output logic<8>) {
    assign o = a ** 3;
}
"#)
  (top Top)
  (for (value expected) (list (2 8) (3 27))
    (modify (set a value))
    (assert_eq o expected)))
```

Clauses come first: one or more `(source PATH PART...)` (a part is text or a
Veryl standard library file, `(std "fifo/fifo.veryl")`), `(top NAME)`, and
optionally `(four_state)`, `(expect reject)`, `(tags TAG...)` and
`(parameter NAME VALUE)`, which sets a parameter of the top module. Statements
then drive the design: `set`, `eval`, `modify`, `tick`, `assert_eq`, `assert`,
`let`, `set!`, `for`, `if`, `do`, and `expand` (a template that repeats
statements with signal names substituted, so that every signal reference stays
static). Script values are integers of unbounded width, so an expectation never
depends on the simulator's width or X rules; arithmetic on unknown bits is an
error.

A case whose design has processes with delays or event controls, or a clock
it generates itself, advances time with `run_until` and `run_to_finish` and
checks the design's output with `expect_output`. Design delays count time
units with the injected 1 ns / 1 ps scale. Explicit `timescale`, `timeunit`
and `timeprecision` declarations, and `resetall`, are rejected consistently by
the Celox and external adapters, with each simulator's predefined macros
applied. Timed designs may contain `final` procedures. External adapters reject
signal reads after `run_to_finish` unless every design final only prints
literals or simulation time with `$display`/`$write` (empty blocks are also safe).
This conservative restriction covers indirect writes through functions and
hierarchy: final procedures execute in an unspecified order (IEEE 1800-2023
9.2.3). Values captured by the script before finish remain safe to check.
An `expect_output` after `run_to_finish` includes the output of all final
procedures; external adapters check it after the simulator exits. `tick`
cannot be mixed with timed operations.

A timed script begins with `run_until` or `run_to_finish`; the parser rejects
any other first statement. Time zero starts the design's `initial` and
`always` processes, `always_ff` listeners and variable initializers in an order
the standard leaves open relative to the testbench, so a timed case never
depends on host inputs written before them: every input keeps its fresh value
(zero, or X with four-state) until time zero has been drained. Drive stimulus
after the first `run_until`, or generate it in the design. For the same
reason the design does not call `$finish` at time zero, and the target of the
first `run_until` does not read the design.

Within a time slot the standard orders regions, not processes (IEEE 1800-2023
4.5): a process woken by `@(posedge clk)` runs in the active region of that
edge, before the edge's nonblocking assignments publish, so it reads flip-flop
outputs from before the edge. Its blocking writes, however, race with the
flip-flops that the same edge triggers. A shared case must not depend on that
race: a process that drives a flip-flop input at the edge uses a nonblocking
assignment or a delay, and a check of the race's outcome belongs to no
shared case.

After that, reads, output collection and `eval` settle processes due at the
current timestamp without advancing time. External scripted adapters use an
Icarus read/write synchronization callback or a Verilator clocking event
sampled in the observed region; they compile the design sources unchanged.
`run_until` drains its target timestamp before subsequent writes. Only checks
may follow `run_to_finish`; they run in a `final` block that sees the script's
top-level bindings. They run only when the script reached the operation and
the design called `$finish`; a design that idles or is still running at
`RUN_UNTIL_LIMIT` fails the case.

For an invalid design, write `(expect reject)` and no statements.
`TestCase::expectation` lets consumers select these separately. For additional
SV expectations, add `(tags evaluation_order)` (or other `TestTag` names).
Review the actual assertions and specification basis rather than inferring a
tag from a failure or test name. For a new group, add it to `GROUPS` in the
suite's `cases/mod.rs`. Keep implementation
specific optimization, diagnostics, tracing, runtime-event, and API tests in
the implementing project. Celox retains its original test names, backend matrix,
and known exclusions in `crates/celox/tests`; those tests now call this corpus.

The `ff_narrow_arrays` and `packed_scatter_store` groups copy the portable
source, stimulus, and assertions from Celox's storage regressions. Their
original tests remain in Celox to exercise explicit optimization settings;
`portable_storage.rs` also runs the shared cases through the backend adapters.

The `veryl_regressions` and `veryl_language` groups reconstruct upstream Veryl
simulator regressions and compiler fixtures as behavioral cases. See
[the source mapping and observed Celox failures](UPSTREAM_CASES.md) for the
pinned revision, oracle rationale, adaptations, and license attribution.

## The SystemVerilog suite

`celox_test_suite::sv::cases()` returns cases whose designs are SystemVerilog
source; build them with your SystemVerilog frontend through the same
`Backend` contract. The cases cover the synthesizable subset: operators,
generate constructs, hierarchy, interfaces, indexed selects, packed structs,
system functions and more. Rejection cases (`(expect reject)`) are designs that IEEE
1800 makes illegal; a factory returns `CompilationRejected` only for a
language error, never for an unsupported construct.

## Independent verification

The optional `verilator` and `icarus` features provide reusable process adapters
and CLI runners. Both compile Veryl to SystemVerilog and run the **shared
assertions against the external simulator**, or verify compilation rejection.
Each script becomes a self-checking SystemVerilog testbench
(`script::sv::testbench`) that drives the design, ticks its clocks and checks
every assertion inside the simulator; a failed assertion prints an
`@suite assert` line and ends the run with `$fatal`. HDL cannot read its own
output, so for `(expect_output TEXT)` the testbench prints a marker carrying
TEXT, and the runner checks that the design's output since the previous marker
equals it (`script::sv::check_output`). Cases that run the design's
own native testbench use the process adapters. No expected outputs are recorded
from Celox. The SystemVerilog suite runs the same way with `verify-sv-verilator`
and `verify-sv-icarus`: its sources are compiled as written, and port shapes and
clock polarity for the testbench come from the Celox SystemVerilog analyzer,
which only reads declarations (after expanding interfaces) for this purpose. Its reviewed tool exclusions are
in [`verification/sv/limitations.json`](verification/sv/limitations.json). Compiler diagnostics are not suppressed and emitted SV is not
rewritten to fit a simulator.

The optional `xezim` feature adds [xezim](https://github.com/aionhw/xezim), a
four-state event-driven simulator, through its command line only
(`verify-xezim`, `verify-sv-xezim`). It has no signal access: it runs the
generated testbenches and native testbenches, which report through their stdout
markers and their completion. Each design is first checked with
`xezim --compile`, which tells source rejections apart from a run that ends in
`$fatal`, and then simulated by a second xezim process, which parses it again;
a run passes only when xezim reports that `$finish` ended it. The xezim branch of a timed testbench
(``CELOX_SUITE_XEZIM``) settles through a `program`: program code runs in the
reactive region set, which the scheduler reaches only once the active region
set is empty, NBA updates and the events they cause included (IEEE 1800-2023
4.5, 24.3.1). The testbench increments a request count, which is a design event,
and waits for the program's acknowledgement; a bare `#0` would resume before the
design reacts. Two-state cases start xezim's flip-flops and memories at zero
(`XEZIM_INIT_REG=0`, `XEZIM_INIT_MEM=0`) and the generated testbench inputs at
zero. Other variables start at X, whereas the Icarus harness zeroes all
storage, so a two-state testbench fails when it reads unknown bits from the
design. Run both verifiers in `nix develop .#xezim` to use the release pinned
in `flake.lock`, including when rechecking a failure recorded with an older version.
For a release update, regenerate the two xezim reports with `--fresh` and review
each new or changed failure. Run the daily comparison for both suites against a
second fresh run before queuing the update. The comparison checks the exact
tool version, case, status, phase and diagnostic. The case classifications and
references are in [the xezim review](verification/xezim-review.json).

Local verification reuses unchanged successful results by default. Select the
cases affected by executable source, stimulus or assertion changes:

```sh
cargo run --locked -p celox-test-suite --features verilator --bin verify-verilator -- \
  --filter operators::test_bitwise_operations
cargo run --locked -p celox-test-suite --features icarus --bin verify-icarus -- \
  --filter operators::test_bitwise_operations

# Intentionally execute a case again:
cargo run --locked -p celox-test-suite --features verilator --bin verify-verilator -- \
  --fresh --filter operators::test_bitwise_operations

# Recheck an ignored discrepancy against its unchanged assertions:
cargo run --locked -p celox-test-suite --features verilator --bin verify-verilator -- \
  --include-ignored --filter signed_divrem::signed_divrem_i64 --jobs 1

# Verify the adapters themselves (requires both tools):
cargo test --locked -p celox-test-suite --all-features --test oracles -- --ignored
```

All four Veryl/SystemVerilog runners write their complete per-run results to
`<output>/results.json` (`target/<suite>-<tool>` by default). They also store
successful per-case JSON in `$XDG_CACHE_HOME/celox/external-verification`, or
`~/.cache/celox/external-verification` when XDG_CACHE_HOME is unset. This cache
is shared across worktrees; build artifacts remain under each workspace's
`target/`. `--cache PATH` selects a different result cache. It contains only
small result records and can be deleted to discard prior evidence.

Only unchanged `passed` and `rejected` results are reused; previous failures
are retried, and ignored/unsupported cases are classified again. Deleted cases
disappear from the next report. Reuse does not require old simulator build
directories. `--incremental` remains accepted for compatibility; `--fresh`
disables reuse. Daily CI explicitly uses `--fresh`.

Each fingerprint covers HDL sources (including resolved standard library
parts), stimulus, assertions, parameters, state mode, and the reviewed tool
exclusion. Script comments, whitespace and diagnostic positions do not change
its identity; embedded HDL source strings remain verbatim. Changes to the
compiled verifier, resolved dependency versions/features, local dependency
sources, workspace manifests/lockfile, tools, compiler flags, or
`--include-ignored` invalidate reuse. If tool identification or both verifier
identities are unavailable, the runner verifies the selection afresh. A malformed
worktree report is an error; a damaged shared cache record is ignored and reverified.

If a cold scoped build cannot resolve the full offline Cargo dependency graph,
the verifier hashes its complete executable instead. This conservatively
invalidates cached results when the binary changes, including after embedded
case edits. If neither identity can be read, result reuse remains disabled.

`results.json` retains the original status and `verified_at_unix` for reused
cases, marks them with `reused: true`, and counts fresh/reused results
separately in `run_counts`. This distinguishes previous evidence from assertions
executed in this invocation. A filtered run replaces only its local report;
it does not erase other cases from the shared cache.

Routine validation should omit `--report` and leave checked-in evidence alone.
Adding a passing case does not require regenerating retained reports: the daily
gate checks the live catalogue. When deliberately updating reviewed failure
evidence, run the full selection with `--fresh --report PATH`, inspect the
changed failures, then update summaries with `scripts/summarize.py`. The retained
copy omits timestamps, fingerprints, reuse markers and aggregate counts.
`PATH` is a schema-4 index containing tool/suite metadata and `case_files`;
case results live next to it in `<path-stem>/<group>.json`. For example,
`--report verification/icarus.json` writes `verification/icarus/counter.json`
for the `counter` test group. Groups match the `.vtest` definitions, so updating
one group leaves other groups untouched. Report filenames remain unrestricted:
names without `.json` or with characters outside ASCII letters, digits, `_`,
and `-` in their stem use a sibling `.report-<filename-hash>/` directory instead.
This keeps extensionless indexes separate from their group files. Readers use
the relative paths in `case_files`, so renaming the index leaves it readable.
The index lists the exact selection;
a filtered update replaces that selection and removes previously referenced
group files that are no longer selected. Missing files, duplicate cases, and
cases stored under the wrong group are errors. Historical baseline and focused
reproduction reports retain their original single-file format.
`--filter` and `--exclude-stronger-than-sv` produce partial reports; omit them
when updating complete retained evidence.

Normal verification excludes the reviewed limitations. The retained Veryl
reports contain eleven Icarus compilation failures and one Verilator compilation
failure, including upstream `inside` expressions and unpacked array parameters.
Fresh runs still exit nonzero when these failures persist.
See [the verification results](verification/README.md) and
[upstream case notes](UPSTREAM_CASES.md) for details. New failures still
produce a nonzero exit. Run the two
commands independently so a failure in one does not prevent the other running.

Daily CI still executes these cases. Its report gate compares failures against
the checked-in reports: only an identical retained failure (case, expectation,
status, phase, diagnostic and tool version) is accepted.
Diagnostic comparison ignores outer line whitespace and line endings to allow
checkout-dependent alignment; wording and source locations must match.
The raw runner exit status and complete fresh catalogue are checked as well.
New/changed failures remain blocking, and accepted failures remain visible in the report rather
than becoming passes or additional exclusions.

Both require a C++ compiler and GNU `timeout` on `PATH`. Verilator additionally
needs GNU make; Icarus needs `iverilog`, `iverilog-vpi`, and `vvp`. The Nix dev
shell includes both simulators. Verilator honors `OBJCACHE=ccache` when ccache
is installed, which speeds up repeated model builds. The `emit` feature alone
exposes the shared Veryl-to-SystemVerilog helper. No optional feature adds a
Celox dependency.

The runner distinguishes `passed`, `mismatch`, `emission_error`,
`compile_error`, `runtime_error`, `unsupported`, and `ignored`, plus `rejected` and
`unexpected_accept` for negative cases. `passed` means every simulation assertion
succeeded; `rejected` means the HDL compiler rejected a negative case. An emitter
panic, missing tool, timeout, or C++ harness failure is not successful rejection.
Only assertion disagreements are mismatches. Every status other than
`passed`/`rejected`/`unsupported`/`ignored` makes the command exit nonzero. Verilator
reports four-state designs as unsupported; Icarus runs their X/Z assertions.

Neither adapter treats an exit code or generic error prefix alone as compilation
rejection. Both require recognized source diagnostics naming an emitted file
and line, and check the remaining log for unrecognized or mixed failures. Empty
logs, error summaries alone, internal errors, I/O failures, unsupported tool
features, and timeout/tool-launch statuses remain build failures. Recognition
covers the retained negative-fixture diagnostics; new diagnostic formats must
be reviewed before they can satisfy an expected rejection. The full build log
remains available for investigation. Verilator's retained rejection is an
assignment type error; the seven accepted dynamic output connections still
have explicit exclusions.

The external runners default to ignoring ten reviewed conformance discrepancies:
Verilator's read-before-write scheduling and signed 64-bit division overflow,
its acceptance of seven invalid dynamic output connections, and Icarus's
input-port expression width. These are exclusions for the affected tool only;
`TestCase::run` and the excluded cases' expectations remain unchanged. An `ignored`
case is not compiled or executed, and is never counted as a pass. Its console
message and JSON record explain the reason; `known_issue` metadata retains the
checked SV clauses, observed tool version, and upstream links or retained local
observations. No direct upstream decision was found for the seven dynamic
output connections; their pre-exclusion failures are retained. Icarus's source
comment is recorded separately from a direct developer response, which was not
found. See the [upstream findings](MISMATCH_REVIEW.md).

An additional [reviewed limitation manifest](LIMITATIONS.md) lists exact case
IDs blocked by Veryl emission, simulator support, a known compiler timeout, or
a runtime crash. Those rows also report `ignored`, with their original stage,
category, reason, and retained diagnostic evidence. This is not a blanket
exception for compilation or runtime errors. No new case is excluded merely
because it fails, and these limitations do not assert a standards violation.

Two-state zero division follows Verilator's zero result. Icarus's four-state
execution of the emitted `logic` ports produces X and cannot validate that
two-state contract, so that case is excluded on Icarus only. The separate
four-state zero-divisor case requires all X in accordance with SV 11.4.3.

`--include-ignored` executes these cases normally and retains that metadata.
Any resulting mismatch or other failure makes the command fail; a corrected
tool can pass. Use this option when checking a new tool version, then remove
resolved exclusions from `src/veryl/verification/known_issues.rs`. These exclusions
are not version-gated promises about future releases.

Builds have a 120-second timeout and each simulator has a 30-second timeout.
The adapters stage the first input batch before evaluation, settle pending
writes before reads, use declared event polarity, restore the driven event
level after a tick, and flatten array element zero into the least-significant
bits. Icarus runs in four-state mode. For two-state designs it initializes
storage to zero, but rejects a read if execution subsequently produces X/Z;
silently converting such a result to zero would hide an unverified expectation.
Icarus uses `-g2012 -gstrict-expr-width` (see its
[official flag documentation](https://steveicarus.github.io/iverilog/usage/command_line_flags.html)).

Each output folder retains Veryl sources, emitted `.sv`, build/runtime logs,
protocol transcripts, full panic diagnostics, and per-case results. The runner
also writes `results.json`. `--report` writes a portable index and group files
with tool versions, every selected case, and bounded diagnostics, independently
of disposable build caches. Report schema 2 adds `ignored`, optional per-case
`known_issue`, and the
top-level `include_ignored` setting. Per-run reports use schema 3, adding per-case
`tags`, `tag_reasons`, and `stronger_than_sv`, and the top-level
`exclude_stronger_than_sv` setting. Retained reports use the schema-4 group index
described above. All statuses retain the case metadata, including ignored cases.
Historical retained reports remain at their original
schema and do not gain retroactive tags. Ignored cases write their result and reason
only; any other files already in their artifact directory are from an earlier
execution. Multiple designs in one case receive separate artifact folders.

The retained [result matrix](verification/README.md) and
[investigation notes](VERIFICATION_REPORT.md), and
[detailed mismatch review](MISMATCH_REVIEW.md) describe what has been validated
and what remains unresolved. These extracted regressions include behavior
specific to Celox; the entire catalogue is not yet a verified Veryl conformance
suite. Keep the distinctions when reusing it with another compiler.

`(expect_output "text")` compares UTF-8 bytes. For arbitrary output use
`(expect_output (bytes 128 255 0))`; each decimal value must be in `0..255`.
The Celox and external simulator adapters compare bytes without UTF-8 replacement.
