# Development validation

Use the locked environment described in [docs/development.md](docs/development.md).
Cargo builds use the workspace's default `target/`, managed by mbx. Do not set an
ad-hoc `CARGO_TARGET_DIR` or `--target-dir`.

## Optional execution backends

Ordinary workspace commands select Celox, NAPI and the CLI. Their default native
and tiered runtimes do not compile Cranelift or Wasmtime. Use `--workspace`
explicitly to include backend development and comparison crates.

Enable only the backend needed for the task:

- `--features celox/veryl-reference`: upstream Veryl simulator comparisons (its WASM host also depends on Wasmtime).
- `--features celox/cranelift`: Cranelift JIT and its comparison tests.
- `--features celox/wasm-runtime`: execute generated WASM with Wasmtime.
- `--features celox/wasm-component`: load Veryl `.wasm` component libraries.

The CLI forwards all three features; NAPI forwards `cranelift` and
`wasm-component`. Native component libraries and browser WASM generation do
not require Wasmtime. Published native NAPI bindings explicitly enable
`wasm-component`; local debug builds leave it disabled. A disabled WASM component host reports the required
feature when a `.wasm` library is requested.

Common test matrices use the enabled backends. Binaries that directly compare
optional backends declare required features. To run the complete Celox suite,
use `cargo test -p celox --features cranelift,wasm-runtime,wasm-component,veryl-reference`.
CI enables the Celox backend features, but does not enable `veryl-reference`,
including in full, scheduled and release validation. The upstream Veryl
reference simulator comparisons remain available through the explicit local
command above; they are excluded from CI to keep test duration bounded.
Host cross-codegen features also enable Cranelift for their fallback runtime.

## Select checks from the change

Before running checks, identify the behavior that changed and the code that
consumes it. Run the affected regression first, then the applicable checks below.
For mixed changes, take the union of the required checks. A time limit alone is
not evidence that validation is complete.

| Change | Required local validation |
| --- | --- |
| Documentation | Check changed links and examples; build the affected documentation when its rendering, configuration, or generated API content changes. Compile documentation included in Rust sources and run affected doctests. |
| Repository scripts or CI | Run the relevant script tests; inspect job conditions, artifact dependencies, and required-check failure handling. Validate changed workflow syntax. |
| Rust implementation | Check formatting and lint the affected crates. Run affected unit and regression tests, plus integration tests in consumers of the changed behavior. |
| One backend | Run its unit tests and the common language suite through that backend; include relevant width, four-state, and parallel variants. Run other backends when shared code or contracts also change. |
| Shared frontend, IR, optimizer, layout, or runtime | Run affected unit tests and common behavioral regressions through every affected backend. Broaden to the full common suite when the impact spans language groups or cannot be bounded. Include NAPI/JS integration when the public simulator behavior changes. |
| Shared language cases | Run added or changed executable cases through Celox's backend harness and the available external simulator adapters. Script comments, formatting and source-location shifts alone do not require simulation. Retain existing backend exclusions and unchanged expected behavior. A case-only change does not require rebuilding NAPI. |
| JS or NAPI | Run affected package tests, lint, and type checks; build NAPI and run boundary integration tests when the change uses it. Include WASI/browser or other host targets when the changed behavior affects them. |
| lydite | Run affected Rust tests and the applicable proof/conformance gates from `lydite/`; include Celox replay when the bridge or shared design contract changes. Solver tests require `Z3_BIN`. |
| Dependencies, manifests, toolchain, or an uncertain impact | Use the broader workspace and integration checks. Verify relevant feature and target configurations rather than assuming host tests cover them. |

Tests of portable language behavior belong in `crates/celox-test-suite`; tests of
Celox APIs, diagnostics, optimization settings, or code generation belong in
their owning crate. Preserve a regression's purpose when consolidating tests.

For example, to check a changed shared counter case locally:

```sh
cargo fmt --all -- --check
python3 scripts/run-vtest.py veryl/counter::
cargo run --locked -p celox-test-suite --features verilator --bin verify-verilator -- --filter counter::
cargo run --locked -p celox-test-suite --features icarus --bin verify-icarus -- --filter counter::
```

Use the actual affected case or group as the filter. For SystemVerilog cases,
use the `verify-sv-verilator` and `verify-sv-icarus` binaries. Missing tools,
empty selections, compilation failures, and simulator errors are not passes.

`scripts/run-vtest.py` runs the shared cases on Celox's backends; no Rust test
registers them. It builds the `vtest-exec` example with the `vtest` Cargo
profile (`opt-level = 1`, development assertions and overflow checks enabled),
expands `crates/celox/vtest.toml` into case and backend pairs, and runs the
executor once per pair, in parallel, each in its own process with a timeout
(600 s unless `--timeout` says otherwise):

```sh
python3 scripts/run-vtest.py counter::
python3 scripts/run-vtest.py 'sv/timing::*' --backend native
python3 scripts/run-vtest.py --features cranelift,wasm-runtime --language sv
python3 scripts/run-vtest.py --list 'veryl/operators::*'
```

A pattern selects `language/group::case`, optionally with `@backend`; one
without `*`, `?` or `[` matches as a substring. `vtest.toml` gives each language
its backends and each group or case its exceptions: `add` (such as
`native-image`, `native-baseline` or `interpreter`), `omit` for backends a case
does not apply to, and `ignore` with an optional `reason` for backends that
cannot run it yet. Ignored pairs run only with `--ignored include` or
`--ignored only`. A case without an entry runs on its group's backends, so a
new case needs no registration; the runner rejects an entry for a case, group
or backend that does not exist. Optional backends run only when the executor
includes them: `--features cranelift,wasm-runtime` (or `CELOX_TEST_FEATURES`)
adds Cranelift and WebAssembly, and the summary counts the pairs of backends
the build leaves out.

With `celox-test-suite/runtime-cases`, which the executor always enables, case
scripts are read from disk instead of being embedded in the binary, so editing
or adding a case does not rebuild anything. `--executor` reuses a built
executor without running Cargo. CI builds the executor with the same packages,
features and profile as the Rust test build it runs next to (the whole
workspace, or the scoped build that tests Celox), so the workspace crates are
compiled once for both. A pull request runs the cases its changes can affect
(`scripts/ci-rust-scope.mjs`): a changed case script runs its group, a backend
crate the backends it implements, and any other Celox change every case. The
merge queue runs the `counter` and `hierarchy` cases. The runner writes a JUnit
report beside nextest's under `work/ci-reports/rust/`.

Cocotb runs through nextest with the exact packages, features and targets of
its original build, selecting only the ignored `cocotb_` cases; an empty
selection fails. Its reports are kept separately and uploaded with the regular
test results.

Default-feature library and documentation tests run in a separate parallel job
with no extra features. The required Rust gate still requires this job whenever
Celox libraries or the full workspace are selected, and on detection failure.
The cache warmer also primes this job and Windows NAPI dependencies on master
using their CI job IDs, environments and build commands. Windows builds still
need a first cache fill after a toolchain or dependency change.

The CI nextest profile also emits JUnit results. The Rust Tests job preserves
each scoped invocation separately under `work/ci-reports/rust/`, retains the XML
as the `rust-test-results` artifact for 14 days, and uploads it to Mergify CI
Insights when the repository's `MERGIFY_TOKEN` secret is available. The secret
must be a Mergify application key with `ci` scope, and CI Insights must be enabled
for the repository. Tests keep their normal failure status; reporting does not
enable retries or quarantine. Forks without the secret still run tests and retain
the artifact. `cargo test`/doctest invocations are not part of this nextest report.

To debug one pair, run the executor directly; `--build-only` prints its path:

```sh
"$(python3 scripts/run-vtest.py --build-only)" run veryl counter::test_counter_n4_basic native
```

Its `cases` and `backends` subcommands list a language's cases and the backends
the build includes. A direct run does not apply `vtest.toml`.
`CELOX_VTEST_ROOT` can point to an alternative corpus root containing
`veryl/cases` and `sv/cases`; otherwise the executor uses the suite's source
directory from its build checkout.

External results are reused locally by default, including between worktrees,
when the case, verifier and tool fingerprints match. New/changed cases and
prior failures run again; `--fresh` forces execution. A Celox implementation
change against an unchanged shared case does not require external revalidation
unless it also changes the external adapter/emitter or its dependencies.
Normal validation writes only under `target/`: omit `--report` and do not
regenerate checked-in JSON or summary tables just because a case was added or
passed. The daily gate checks the live catalogue and accepts new passing cases
without a baseline refresh. Retained failure evidence changes only after review
of a changed failure; proof contracts change when executable coverage changes.
See the [runner documentation](crates/celox-test-suite/README.md#independent-verification).
Daily CI uses `--fresh` and runs the complete corpus afresh.

Extended sv-tests measurement (`sv-tests-daily.yml`) runs daily at 04:23 UTC and
on manual dispatch, outside PR gates. It measures the imported and cores groups in both
state modes and publishes complete results to the website Verification page.
Changes to its preparation/reporting scripts require the Python contract suite;
website changes require `pnpm docs:build` and the baseline reader tests
(`node --test scripts/read-sv-tests-baseline.test.mjs`). The existing PR main-corpus expectation
check remains independent; extended measurements do not refresh that baseline.

## Compilation scaling in CodSpeed

Affected PR and full CI retain small nested-write semantic regressions on
interpreter, native and Cranelift backends in both two-state and four-state modes,
wide-value latch checks, and a small sorter compilation smoke test.
The 257/512-bit per-bit graph cases and sorter sizes 4/8/16/32 are measured by
`benches/compilation.rs` in the CodSpeed workflow.
Compilation benchmarks use CodSpeed walltime measurement on its ARM64 Graviton
Macro Runner: CPU simulation made
a single 512-bit case take tens of minutes. The same job runs `benches/scaling.rs`
and `benches/rtlmeter.rs`; its benchmark step has a 120-minute timeout and the
complete job a 210-minute limit; a timeout is reported as failure. The
benchmarks build with thin LTO: fat LTO of all of them at once starved the
32 GB runner.
The organization runner group must allow this public repository to use CodSpeed
Macro Runners. Simulation and walltime measurements have separate baselines.
Nested-write benchmarks reuse the same semantic assertions as the small tests.
Scaling cases run twice (the fewest samples the walltime analysis accepts),
without per-case warmups or adaptive sampling;
a small counter warms process-global analyzer state before measurement.
Sorter sizes are separate CodSpeed measurements; performance comparisons replace
process-time ratio assertions in ordinary tests. Failures use the existing
CodSpeed reporting workflow.

Build and run them with the same CodSpeed harness as CI:

```sh
cargo codspeed build --locked --measurement-mode walltime -p celox --features cranelift --bench compilation
cargo codspeed run --measurement-mode walltime -p celox --bench compilation
```

## Finish validation

Validation is complete when the selected required checks pass and relevant
failures are resolved. Record the commands, their scope, and any required checks
that could not run in the handoff or PR. If a check fails, investigate it and fix
failures caused by the change. Report unrelated failures explicitly.

Reuse successful results for unchanged source, dependencies, configuration, and
tools. Further edits invalidate checks whose inputs or behavior they affect.
Repeat or broaden checks when those edits, failures, or concrete unresolved
concerns justify it; otherwise finish the task. The pre-push hook remains a
minimum safety net, not the definition of validation completeness.

## CI coverage and cadence

### Code scanning

`.github/workflows/codeql.yml` does not gate merges, so pull requests and
Mergify queue drafts do not run it. Every Sunday at 04:17 UTC, and on manual
dispatch, it scans Actions, C/C++, JavaScript/TypeScript, Python, and Rust, with
at most two analyses running concurrently. Compiled languages use CodeQL's
`none` build mode. There is no push-triggered scan.

The workflow is inactive until the repository variable
`CODEQL_ADVANCED_ENABLED` is set to `true`. To replace the existing automatic
scans after this workflow merges:

1. In repository Settings, switch CodeQL analysis from default to advanced
   setup, disabling default setup. Keep the existing alerts and their history.
2. Disable the separate automatic GitHub Code Quality scans in Settings;
   these are independent of CodeQL default setup and would otherwise continue
   using runners on PRs and pushes.
3. Set the repository Actions variable `CODEQL_ADVANCED_ENABLED` to `true`,
   then manually dispatch `codeql.yml` on `master`.
4. Confirm that all five analyses upload results and that PRs no longer start
   CodeQL or Code Quality scans.

For rollback, unset `CODEQL_ADVANCED_ENABLED` and re-enable default setup.
This variable allows the replacement to be reviewed without running both
setups at once. Until cutover, GitHub's existing automatic scans remain active.
See GitHub's [advanced setup migration instructions](https://docs.github.com/en/code-security/how-tos/find-and-fix-code-vulnerabilities/configure-code-scanning/configuring-advanced-setup-for-code-scanning).

### Product checks

Validation workflows disable LTO for development, test, and release-profile
builds, including dependency cache warming. Benchmark and publication workflows
retain the workspace LTO settings.

Rust caches in `ci.yml` are restored on every branch but saved only on the
default branch. A PR's merge-ref cache cannot be restored by another PR, so
saving one copy per PR consumes the shared cache quota without warming other
queues. `rust-cache.yml` builds the Rust Tests targets on master after toolchain,
manifest, or CI-cache setup changes, or on manual dispatch. It uses the same job
ID, toolchain, environment and CI features as Rust Tests, skips the build on an
exact cache hit, and does not execute tests. The normal daily master CI warms
the other job caches. Caches remain dependency-only; workspace binaries are not
added to the quota. Toolchain changes and cold caches still require compilation.
Mergify-only configuration edits run script validation, not product compilation;
mixed Rust changes and unknown paths retain their existing coverage.


Pull requests use `scripts/ci-changes.mjs` to select jobs and scope Rust tests
by affected crates. Windows and ARM64 checks run during release/daily/manual full validation. Queue drafts and legacy merge groups
use the bounded integration checks described below. Mergify checks up to five batches concurrently
across three queue rules. Parallel mode separates independent file scopes while
retaining combined-tree validation for overlapping scopes:

| Queue | PR heads | Batch size | Maximum collection wait |
| --- | --- | --- | --- |
| `dependencies` | `renovate/*`, except Veryl updates | 5 | 1 minute |
| `changes` | Other heads: features, fixes, CI, and manual dependency updates | 3 | 1 minute |
| `integration` | `integration/*`, `renovate/veryl-crates`, `upgrade/veryl-*`, the Release Please branch, and legacy `master` sync PRs | 1 | None |

The head conditions are mutually exclusive, including for explicit queue
commands. The existing `merge-ready` rule selects the matching queue without
changing which PRs may auto-merge; manual-review dependency groups still require
an explicit merge request. All three queues retain the same GitHub protections,
queue validation, title checks, release hold, and release authorization gate.
Queue categories control batch sizes; file scopes control independence. The
`pr-policy` scope contains only the title workflow and its standalone title,
release-impact, and batch validators. Everything else (including unknown paths,
Rust dependencies, Veryl, NAPI, and feature changes) shares `core`. This lets a
PR-title repair advance without inheriting a speculative Veryl update, while
compiler and dependency changes still validate together. Mixed PRs share both
scopes. Core is capped at two concurrent batches and PR policy at one, within
the global five-batch ceiling; these are batch limits, not runner counts.
Changes to `.mergify.yml`, `release-please-config.json`, or `VERSION` are barriers, requiring
ordering across both scopes. Extend the narrow policy allowlist only after
checking its runtime dependencies. Scopes do not change CI job selection.
PRs whose source CI passed lint and skipped both the Rust/NAPI aggregate and
Ubuntu JS tests receive high queue priority. This prioritizes lightweight work
using the actual CI classification, including docs and standalone scripts,
rather than a `ci:` title or bot identity. Other PRs retain medium priority.
Running checks are not interrupted: independent scopes can progress separately,
but overlapping work already being tested and barriers still impose ordering.
This does not prioritize jobs inside GitHub Actions or preempt occupied runners.
See [Mergify priorities](https://docs.mergify.com/merge-queue/priority/) and
[Mergify queue modes](https://docs.mergify.com/merge-queue/queue-modes/).

[Mergify stacks](https://docs.mergify.com/merge-queue/stacks/) (`stack/*`
heads pushed by `mergify stack push --no-github-native`) use the `changes`
queue. A member above the bottom targets the branch below it and carries a
`Depends-On: #N` or same-repository `Depends-On: https://github.com/OWNER/REPO/pull/N`
marker; the queue accepts it on that basis and lands the whole
chain on the stack root, bottom-up. Queueing the top member queues every member
below it. The batch validator resolves each member's root through the same
marker chain, so a stack branch without it is still refused.

Lydite tests use the independent change-selected and daily cadence described
below, including on Mergify queue draft PRs.
The `Queue validation` merge condition requires the selected checks in `ci.yml` to pass;
ordinary PR checks cannot satisfy it. The queue checks the combined tree with
format/script checks, default workspace compilation, a bounded native/SV test
set, and affected Linux NAPI/JS integration. It does not rerun the complete
backend matrix, sv-tests, default-feature/doctests, WASI/browser, Windows,
ARM64 or external simulator comparisons. The `ci:full` label opts a PR into
full coverage on its next push. Unrelated paths may still skip queue jobs.

- Enable both Merge Queue and Workflow Automation in Mergify; the latter runs
  the label-based queue rule.
- Version-only Release Please PRs use the same lightweight queue. Their merged SHA advances `release`; full product
  qualification there gates all release publication instead.
- Add `merge-ready` to request automatic queueing, or comment `@mergifyio queue`
  for an ordinary PR. A failed queue entry receives `dequeued`; investigate it,
  remove that label, and request queueing again. There is no automatic retry loop.
- A PR that conflicts with its base branch does not enter the queue. Once a
  rebase resolves the conflict, `merge-ready` queues it without manual
  label changes. A PR that conflicts only with a PR ahead of it in the queue is
  held without running checks; it is dequeued, with `dequeued`, only if that
  PR merges.
- To cancel an automatic merge request, remove `merge-ready`, then comment
  `@mergifyio dequeue`. Removing the label alone does not remove a queued PR.
- Start a release manually with `gh workflow run release.yml --ref master`
  (or Actions → Release Management → Run workflow on `master`). This creates
  or updates the release PR and requests merge queue admission; successful
  queue checks and release qualification then gate publication. There is no
  scheduled release. Master pushes keep the release tracker issue up to date.
- The release PR requires `merge-ready` from the manually dispatched release
  workflow and must not carry `release:hold`. Dependency rolls and lane
  synchronization use the same queue request label.
- Queue draft title checks validate the original PRs and their release impact,
  using the release policy from the exact batch tree.
- GitHub's strict up-to-date setting must be off for draft-PR queues: Mergify
  validates the combined tree instead of updating every original PR. Required
  status checks remain enabled. Keep the `Queue validation` merge condition.
- `merge_group` remains supported for rollback to GitHub's native queue.
- Ordinary master pushes do not launch another full matrix. Heavy validation
  runs on `release` candidates and at the daily/manual cadence, so ordinary
  development does not continuously compete with the queue for those runners.
- `sync-develop.yml` opens or updates the master-to-develop synchronization pull
  request once a day (22:07 UTC) rather than on every master push. Dispatch it
  to sync sooner.

Job selection:

- Rust tests, benches, the common test suite, benchmark crates, VPI, the separate
  wasm binding crate, and lydite retain Rust checks without triggering NAPI and
  JavaScript builds. Crate exclusions are checked against NAPI's transitive
  runtime/build dependencies, including optional and target-specific edges.
- Runtime source changes keep binding and JS coverage. Changes under `src/`,
  including unit tests mixed with implementation, remain conservative.
- Cargo manifests and lockfiles retain broad coverage. Mixed changes combine
  their requirements; unknown paths and failed change detection run all jobs.
- Workflow, `scripts/` and `.updatecli/` changes run the repository script
  tests in `Lint & Format`, including the Heliodor fixture and Updatecli
  selector tests. A test that runs on pull requests must be a required check
  or feed one; otherwise it belongs to a scheduled workflow.
- Rust-only changes still pass through the existing `Rust Test & NAPI Build`
  required check. Only explicitly unneeded producers may be skipped; failures
  and cancellations fail the check.

Lydite has its own test cadence (`scripts/ci-lydite-changes.mjs`):

- Lydite core sources and fixtures select proof-engine Rust tests, editor and
  standalone Veryl conformance. Celox bridge/replay/proof-corpus CI is disabled
  for PRs, merge queues, scheduled runs and manual workflow dispatches.
  `lydite-celox` remains available for explicit local development, but normal
  CI does not build, lint, document or test it. The routine pre-push Cargo
  check also excludes it.
- Daily and manual core runs on `master` and `develop` report failures in the
  issue "Lydite validation is failing on <branch>". Celox and bridge-crate
  changes do not select core gates.
- Version-only Release Please diffs, including their queue drafts, skip Lydite.
- PR workflows come from the PR's merge ref, so branches based on an older base
  still carry the earlier `lydite.yml`, which selected every lane. That
  workflow file stays disabled in repository settings; `lydite-checks.yml`
  replaces it. Re-enable nothing under the old path.
- Shared dependency/toolchain configuration runs the core lane; an unreadable
  diff or dependency graph runs the core lane. The graph includes optional, build
  and dev edges. A `Cargo.lock` diff selects a lane only when a changed lock
  entry is in that lane's lockfile dependency closure, so adding a dependency
  to a Celox crate does not run Lydite. The Nix flake and `ci.yml` do not
  select Lydite; its jobs use neither. Celox's `conformance/sv-tests/` corpus
  also skips Lydite; Lydite's fixtures live under `lydite/conformance/`.
- Ordinary `ci.yml` tests exclude `lydite*`, including daily and release runs;
  lint and API documentation also exclude `lydite-celox`. The dedicated
  workflow tests only core Lydite packages, including doctests, and installs
  its solver. Cache warming excludes `lydite*`.
- `Lydite checks` accepts skipped lanes only when change detection explicitly
  excludes them, and fails on selected-job failures or cancellations. Repository
  branch protection must require this check to make it a merge gate.

Ordinary PRs normally execute native serial Rust tests. Cranelift, Wasm and
parallel variants, their dedicated test binaries and backend-crate tests are
excluded from execution unless the diff directly names the relevant backend
or parallel/scheduler implementation or tests. Cargo manifests/lockfiles,
Cargo configuration, toolchain changes and unknown diffs retain every lane.
Use `ci:full` for a change that needs the complete backend matrix. Daily,
manual full and release qualification runs retain all variants. The same
execution policy applies to scoped PR tests, workspace fallback and bounded
merge-queue tests. Test compilation and lint features remain unchanged because
shared integration binaries currently require the optional backend features.
This policy concerns Rust tests; NAPI/WASI and browser integration retain their
separate existing selection rules.

Ordinary PRs also scope Rust compilation and execution:

- Library changes select the crate and its transitive consumers. Backend and
  SV frontend changes narrow Celox integration tests to the affected variants;
  shared implementation changes retain all affected variants.
- Integration test or recognized Insta snapshot changes select only the
  corresponding test binaries, using Cargo `--test` as well as a nextest
  filter. Packages needing whole-package coverage and packages needing specific
  binaries get separate Cargo invocations, so mixed changes do not discard
  their compilation scope. Shared helpers and unknown fixtures retain the
  package's tests; runtime changes retain their transitive consumers.
- A shared `.vtest` case file selects the Celox test binaries that reference
  its group, along with the suite's catalogue/parser checks and other direct
  catalogue consumers. Unknown groups retain dependency-based coverage.
  Case data does not select library API documentation or doctests. Shared
  harness and emitter changes still reach all consumers.
- Changes confined to a known SV test module select that module within the
  `systemverilog` binary, including for shared SV case groups. Changes to the
  adapter, crate root or an unknown helper retain the whole binary. Celox-only
  tests do not enable external-simulator features on their suite dependency;
  tests of the suite itself retain those features.
- VPI integration test edits select their binaries. The ignored cocotb test
  and Python setup run only when that binary or VPI's whole-package coverage
  is selected. Its Celox features match the preceding nextest build.
- Clippy selects affected crates and test targets, including Lydite. Rust API
  documentation and doctests select libraries reached through runtime/build
  dependencies; dev-only consumers still run tests but do not rebuild their
  API documentation. Test-only changes skip API documentation and doctests.
- sv-tests conformance runs when the Celox library or its runtime/build
  dependencies change, or its runner/expectations change. Test infrastructure
  and downstream consumers do not select this separate release-mode build.
  Pull requests run the main corpus without its UVM cases in one job; full
  runs check every case across five shards.
- Python/cocotb setup runs only when VPI tests are selected.

Release qualification, `ci:full` and daily/manual full runs
retain workspace tests, lint, documentation, sv-tests and platform coverage.
On ordinary PRs, Cargo manifest, lockfile, toolchain, unknown-path and failed
scope analysis changes fall back to broad validation. Queue drafts keep their
bounded integration set even for these changes. Required checks permit skips
only when explicitly unneeded and still reject failures and cancellations.
Local validation uses the behavior-based matrix above.

| Cadence | Coverage |
| --- | --- |
| On a candidate push to `release` | Full CI and five CLI builds on the fixed candidate SHA. Promotion verifies all draft assets before publishing the immutable release and dispatching npm and Rust packages. Stable publishers verify this successful branch run, including manual retries and recovery tags. |
| Daily at 01:17 UTC (10:17 JST) | Full `ci.yml` on the default branch, with every change-classifier output enabled. Includes native/WASI NAPI, JS/browser tests, ARM64, script tests, and all ordinary Celox workspace tests. |
| Daily from `nightly.yml` at 02:43 UTC (11:43 JST) | Dispatch the same full CI on `develop`, with detection of its Veryl dependency lane. Queue nightly packages. External simulator comparisons and Heliodor are not dispatched on `develop`. |
| Daily at 01:47 UTC (10:47 JST) | `bench.yml` measures Rust, Verilator, and TypeScript on one host and publishes master history. Manual dispatch supports branch measurements. |
| Every push to `master`, daily at 02:17 UTC (11:17 JST), and pull requests labelled `bench` | `codspeed.yml` measures compile time, scheduler scaling, whole-design fallbacks and RTLMeter designs on CodSpeed's ARM64 Macro Runner (walltime); see [Benchmarks](docs/benchmarks/index.md). Execution failures and CodSpeed performance-check failures on `master` and `develop` open or update a branch issue; the next healthy run closes it. Manual dispatch supports branch measurements; BlackParrot runs nightly, on dispatch with `blackparrot`, or with the `bench-blackparrot` label. Other PRs and merge groups do not run CodSpeed. |
| Daily at 02:37 UTC (11:37 JST) | `heliodor-bench.yml` runs the complete master Linux suite on x86-64 and AArch64. Explicit manual selections retain focused suite runs and ARM64 profiling. PRs do not run this workflow; its tooling tests run in `Lint & Format` with the other script tests. |
| Every full CI run | Run the pinned upstream `common_cells` Gray code SV TB through `celox run --project`, plus an assertion negative control. Logs are retained for 14 days and failures feed the Full CI issue. See [the reproduction instructions](conformance/common-cells/README.md). |
| Every full CI run | Run [upstream UVM testbenches](conformance/upstream-uvm/README.md) with the sv-tests release driver. Check actual transfers, sample verdicts and UVM error counts before qualifying a release. |
| Daily at 03:47 UTC (12:47 JST) on the default branch, and on demand | Independent `external-comparisons.yml` runs every shared Veryl and SystemVerilog case against Verilator, Icarus, and xezim, with locked Nix tools. Run the live adapter tests normally marked ignored because they need external tools. Preserve reports and per-case diagnostics as artifacts for 14 days, including on failure; matrix failures do not cancel the other comparisons. |
| Affected pull requests and merge groups; daily at 03:41 UTC (12:41 JST); on demand | `lydite-checks.yml` owns Lydite Rust tests, proof, conformance, editor, and mutation gates. Unrelated changes skip these jobs. Bridge gates are disabled; daily and manual runs enable only core lanes and report failures in an issue. |
| On demand | Dispatch `ci.yml` on the desired branch to run full product CI, regardless of its diff. Dispatch `external-comparisons.yml` separately for external comparisons. |

Full runs have a separate concurrency group so ordinary pushes cannot cancel
them. Scheduled and dispatched full runs on `master` and `develop` end with
`Report full validation`: a failed or cancelled job opens the issue
"Full CI is failing on <branch>", or comments on it while it stays open, and
the next passing full run closes it. They report failures normally; they are not advisory jobs with
`continue-on-error`. External comparisons report failures in their own issue and do not gate release publication or product CI. Their gate accepts an existing retained
failure only when its case ID, expectation, status, phase, retained diagnostic,
and tool version match the checked-in baseline. These cases still run every
day and remain failures in the report. New or changed failures, abnormal runner
exits, cached results, inconsistent counts, and missing catalogue cases fail
the gate. Diagnostic comparison ignores only outer line whitespace and line
endings, including checkout-dependent Verilator padding; wording and source
locations must match. Improvements may pass without updating the baseline.
Baseline changes require review rather than automatic acceptance of a new run.

Release Please on `master` only updates the version PR; it cannot create tags
or GitHub releases. A dedicated `stage-release-candidate.yml` handles each
merged version PR without a concurrency group, so master pushes and other PR
closures cannot replace a pending staging event. The release App advances the `release`
branch to its exact merge commit without force-pushing. The App-authenticated
push starts `release-candidate.yml` on that branch, independently of the master
queue. The branch is a sequence of master release candidates, not a development
branch. A normal master merge never advances it.

The candidate workflow passes its fixed SHA to full CI and the CLI build
matrix. All checkouts use that SHA, and all required jobs must succeed. Only
then may promotion stage the five CLI archives and their checksum manifest in
a draft. It verifies every uploaded asset before publishing the immutable
GitHub Release and dispatching package publication. See the
[CLI recovery procedure](.github/RELEASING.md#cli-binaries) for interrupted uploads.
Promotion rejects superseded candidates, candidates that are not merged release
PRs, and tags pointing at a different SHA. Retrying an existing release is
allowed only for the same qualified SHA. Release notes come from GitHub's
release-note generator; the version PR still updates the checked-in changelog.

Both stable publishers verify that `release-candidate.yml` succeeded on the
`release` branch at their exact build SHA. They wait briefly for the dispatching
candidate workflow to finish, rather than rerunning the full suite. A failed,
cancelled, skipped, unrelated-branch or different-SHA run cannot authorize
publication. npm downloads only `bindings-*` release artifacts. Nightly and
independent Aplite publication retain their existing policies.

For a numbered crate recovery tag, advance `release` to the recovery commit
(which must be on master), then dispatch Release Candidate on `release` with
`validation_only=true`. This runs full qualification without creating or moving
a stable tag. Publish the numbered recovery tag only after that run succeeds.

After this workflow change lands on `master`, migrate its GitHub ruleset:

```sh
node scripts/configure-merge-checks.mjs          # inspect the proposed ruleset
node scripts/configure-merge-checks.mjs --apply  # requires repository administration access
```

The migration removes the Windows NAPI, Windows JS and ARM64 NAPI required
checks and adds `Queue validation`. It preserves the other checks, enforcement,
branch conditions and bypass policy. It refuses to apply before the queue and
publisher changes exist on `master`. Mergify still requires a genuinely
successful `Queue validation`; it does not receive a bypass. Before this
migration, the old platform requirements can still impede queue admission.

Scheduled workflows begin using this configuration after
it reaches the default branch; the develop dispatch also requires the updated
`ci.yml` on `develop`.

Known unsupported backend cases and reviewed external-tool discrepancies remain
excluded, with their original assertions and reasons. The external reports
identify excluded cases rather than counting them as passes; see the suite's
[verification evidence](crates/celox-test-suite/verification/README.md) and
[tool limitations](crates/celox-test-suite/LIMITATIONS.md). Expected-to-fail
regressions and manual scaling measurements are not made passing by blindly
running every `#[ignore]` test. New exclusions need a concrete reason and
evidence; an unexpected failure must not become a skip.

## Merge priority labels

Both labels add `merge-ready` and request normal queue admission:

| Label | Priority | Running lower-priority checks |
| --- | --- | --- |
| `merge-priority` | 9000 | Finish first; this PR goes ahead of waiting ordinary PRs |
| `merge-urgent` | 10000 | May be interrupted to test this PR first |

Both outrank normal and lightweight priorities. If both labels are present,
`merge-urgent` wins. Reserve it for emergencies that justify restarting checks.
Existing queue categories, batching, stack dependency ordering, and all required
checks still apply. These labels do not permit merging failing CI.

Drafts, conflicts, `release:hold`, and `dequeued` still block automatic admission.
After addressing a dequeue's cause, remove `dequeued` to retry. Remove both
priority labels to restore normal priority; remove `merge-ready` and explicitly
dequeue as usual to withdraw the merge request entirely. The generated
`merge-ready` label also activates the existing release-PR freeze mechanism.

Each label's behavior works after its configuration reaches the PR's base
branch. Creating or applying a label alone does not install the queue policy.

## GitHub Actions dependencies

All workflows use the generated `.github/workflows/actions.lock` to pin direct
and transitive action dependencies. Install the official CLI extension and
regenerate the lockfile after adding workflows or changing action references:

```sh
gh extension install github/gh-actions-lock --pin v0.4.0
gh actions-lock --no-narrow
gh actions-lock --verify
```

Keep readable version references in workflows; review the generated commit and
repository identity changes in `actions.lock`. Do not edit the lockfile by hand.
Use `gh actions-lock --verify-local` for an offline coverage check. To advance
moving tags or branches deliberately, review upstream changes and run
`gh actions-lock --no-narrow --relock`.

Repository actions use `$/` references so their transitive dependencies are
included. These actions run from the workflow commit, even when checkout uses a
different validation revision. When adding a local action, use `$/` or run
`gh actions-lock --no-narrow --migrate-local-actions` and review that migration.

The Verify workflow lockfile check verifies coverage and upstream provenance on
pull requests, merge groups, and pushes to master/develop. Dependabot manages
GitHub Actions updates, including matching lockfile entries; Renovate continues
to manage other dependencies. See the
[GitHub lockfile documentation](https://docs.github.com/en/actions/concepts/security/workflow-dependency-lockfiles).

Lockfile verification is required even for documentation-only queue batches.
The CI `Queue validation` job requires its reusable lockfile verification job
to succeed; failures, cancellations, and skips block merging. All Mergify queues
also require the standalone `Verify workflow lockfile` check. Keep that check
required in the master/develop rulesets so older PR check results cannot bypass
a newly introduced lockfile requirement.

## Dependency security updates

Dependabot security updates open PRs when GitHub reports a vulnerable dependency
with an available compatible fix. The root Cargo configuration in
`.github/dependabot.yml` sets `open-pull-requests-limit: 0`: this disables
Dependabot version-update PRs while allowing security-update PRs. The required
`schedule` field does not turn these into routine lockfile refreshes.

Enable Dependabot alerts and security updates in the repository's security
settings; the YAML file alone does not enable security updates. Security PRs
carry `dependencies` and require review before queueing.

The daily `cargo-deny` workflow remains the RustSec advisory gate. GitHub's
advisory database and RustSec can differ, so a cargo-deny failure does not
guarantee an immediate Dependabot PR. An incompatible requirement in an
upstream dependency can also prevent an automatic fix; those cases need an
upstream release or an explicitly maintained patch.

See [Dependabot security updates](https://docs.github.com/en/code-security/concepts/supply-chain-security/dependabot-security-updates)
and [security-only configuration](https://docs.github.com/en/code-security/how-tos/secure-your-supply-chain/secure-your-dependencies/configure-security-updates).
