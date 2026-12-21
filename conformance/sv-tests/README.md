# sv-tests conformance

CI runs the unmodified [sv-tests `tools/runner`](https://github.com/chipsalliance/sv-tests/blob/master/tools/runner)
at the commit in [`revision`](revision), using the Celox
[`BaseRunner` adapter](runners/celox.py). [`run.py`](run.py) launches that official
runner in a subprocess for every `.sv` file, as the upstream Makefile does.
It compares the official verdicts with [`expected.tsv`](expected.tsv).
Each test has separate `2state` and `4state` rows (`test`, `state_mode`, `result`).

The corpus matches the public dashboard's **main tests**. [`corpus.json`](corpus.json)
records the corresponding upstream build, its date and the case counts.
[`prepare.py`](prepare.py) runs upstream's unmodified `template_generator`,
`easyUVM`, and `uvm-examples` generators. It verifies the pinned checkout and
library submodules, generates into a fresh temporary tree, checks the reviewed
counts in [`corpus.json`](corpus.json), and rejects stale or foreign generated
cases. CI prepares this corpus before collecting results. The dashboard's
`cores` and `imported` groups are separate corpora and are not included in the
PR corpus. Imported tests run in the daily extended workflow described below.

## Daily extended verification and website

`sv-tests-daily.yml` runs daily and on manual dispatch, outside PR gates. It
measures the **imported** and **cores** groups separately
at the pinned revision, in both state modes. A shared release driver is built once;
the two matrix jobs fetch only their own dependencies. Case failures are
measurements, while infrastructure failures fail collection. Neither group
changes the PR expectation contract. Pin updates regenerate both groups and record their counts in
`corpus.json` for review. Daily runs check those counts before collecting results.

The Verification page also reads the main group's current `expected.tsv` at docs
build time. That is a reviewed baseline assembled from multiple runs, not a fresh
full-corpus measurement. `docs/verification/main-tags.json` captures tag metadata
from the matching pinned corpus; regenerate it when the corpus revision changes:

```sh
python conformance/sv-tests/snapshot_metadata.py ../sv-tests docs/verification/main-tags.json
```

For imported tests, initialize the main dependencies above and:

```sh
git -C ../sv-tests submodule update --init --depth 1 \
  third_party/tests/hdlconvertor third_party/tests/utd-sv \
  third_party/tests/projf-explore third_party/cores/basejump_stl \
  third_party/tools/yosys third_party/tools/icarus
git -C ../sv-tests/third_party/tools/icarus submodule update --init --depth 1 ivtest
python conformance/sv-tests/prepare.py ../sv-tests
python conformance/sv-tests/prepare_imported.py ../sv-tests
python conformance/sv-tests/run.py ../sv-tests \
  --driver target/debug/examples/sv_tests --jobs 4 --group imported \
  --out-dir work/sv-tests-imported --report work/sv-tests-imported.tsv
```

Use a clean checkout and prepare main before adding imported cases. For cores,
install `requirements-cores.txt` into the same Python environment and initialize
`third_party/cores/{ariane,black-parrot,fx68k,ibex,rggen-sample,rggen-sv-rtl,rsd,scr1,tnoc,veer-eh1,veer-el2}`
at the pinned submodule commits. Then run:

```sh
python conformance/sv-tests/prepare_cores.py ../sv-tests
python conformance/sv-tests/run.py ../sv-tests \
  --driver target/debug/examples/sv_tests --jobs 4 --group cores \
  --out-dir work/sv-tests-cores --report work/sv-tests-cores.tsv
```

Imported ivtest simulations receive private copies of their runtime data under
`ivltests/` and `contrib/`, and private `work/` and `log/` output directories,
as expected by ivtest’s own runner.

The unmodified upstream generators produce the core wrappers and file lists.
The preparer initializes required nested RTL/testbench dependencies and rejects
missing sources or unreviewed missing includes. The adapter opts into elaboration for Ibex sim, VeeR EH1 sim/synth and
VeeR EL2 sim/synth, whose generated runner lists omit Celox. The official
runner judges each invocation with its original files, defines and top module.

Complete imported summaries publish to `verification-data/latest.json`; cores
publish to `verification-data/cores.json`. The page keeps independent provenance
for each group, retains snapshots offline, and loads newer complete results.
Raw reports/logs are retained as workflow artifacts for 14 days. An incomplete
collection cannot replace public results. Tag rows overlap, and the UI keeps
2state/4state totals separate. See the page's methodology notes for parsing,
elaboration, negative tests and imported output-validation limitations.

### Reproducing imported and core failures

At sv-tests revision `f0c58e94b3ff0091b16d5941c4c6c06f295e136b`, the following
cases need changes to the generated inputs or the expected outcome to test the
intended behavior. Keep the originals for official runs. Use separate copies
to check a proposed change. Clause numbers refer to IEEE 1800-2023.

| Cases | Observation and proposed fixture change |
| --- | --- |
| `br_gh1178b`, `inout` | The same implicit port name occurs twice. Connect two distinct external names to one internal wire as in 23.2.2.1, example 4. |
| `pr707` | The UDP instance omits its final input expression (29.8). Connect an explicit high-impedance value. |
| `pr3306516`, `pr3309391` | The module reads a parameter local to a `specify` block (3.13). Declare the `specparam` in the module before its use (6.20.5). |
| `pr2994193`, `vcddup` | Calls to `$dumpvars` execute at different times (21.7.1.2). Make them in one time slot. |
| `fdisplay_fail_fd`, `fdisplay_fail_mcd`, `readmemerror` | Celox reports runtime errors for unopened descriptors, invalid files and invalid ranges. Check the diagnostic and exit status for each error separately from successful operations. |
| `module_nonansi_{atom2,enum,integer,time}_fail` | The second declaration matches the implicit range (7.4.1, 23.2.2.1). Use conflicting vector ranges to test rejection. |
| `spar_in_gen_if` | The generate condition does not assign a parameter or declare a range (6.20.5). Use a `localparam` initializer to test a prohibited use. |
| Four CVA6 configurations | The generated targets have no corresponding `config/target/<name>/rtl_cfg_pkg.sv`. Select existing targets by ISA, MMU and cache configuration and check for the package at generation time. |
| VeeR EL2 sim and synth | Include `design/lib` for `el2_assert.sv`. Select `el2_veer_wrapper` for synthesis. For the default RTL simulation omit the alternate `tb_top_tmr.sv` and `el2_veer_wrapper_gate_level.sv`. |
| RgGen | The wrapper expects `_unmasked` ports. Connect the unmasked outputs to the unsuffixed ports and the masked outputs to `_masked` on the pinned sample. |

Also inspect the simulation log for checks that only print a failure message.
For `br_gh307`, declare a net output to leave the unassigned bit floating
(23.3.3.2). For `program3` and `nb_ec_concat`, advance to a later time slot
before ending the program or checking queued assignments (24.3, 10.4.2).
For `timeliteral`, distinguish the precision of a real time literal from the
rounding of a scheduled delay (5.8).

## Main corpus reporting

The TSV report has a companion `.summary.json` containing the tested revision,
per-group/per-state pass totals, per-tag results, fully passing tag totals, and execution-mode
counts. As in the upstream dashboard, skipped cases are excluded from the
executed-case denominator, and a tag passes only when all its executed cases
pass. Aggregate tags (including `uvm-req`) are expanded using upstream
`conf/meta-tags.conf`, in the same order as `tools/sv-report`. Each case counts once in the overall total even when it has multiple tags.
States and groups are never combined into one percentage. A tool that only
parses a case is not demonstrating the same behavior as one that simulates it;
compare the corpus revision, selected cases, and execution modes alongside
percentages. This measures test outcomes, not a percentage of the language spec.

The official runner owns metadata parsing, default compatible-runner filtering, mode
priority, library injection, timeouts, expected failures and simulation
`:assert:` evaluation. The adapter declares only the driver’s supported
`preprocessing`, `parsing`, `elaboration` and `simulation` modes. It forwards
source files, include directories, defines, an optional explicit top and the
selected state mode to
the Rust driver. Preprocessing mode expands macros and includes, emits the
resulting text, and stops before syntax parsing or root selection. Parsing mode
stops after preprocessing and syntax parsing; it does not build semantic module
metadata, select a root, elaborate or simulate.
The official mode priority still chooses elaboration for default cases and for
cases that permit both parsing and elaboration. Without an explicit top,
the driver infers roots from parsed declarations and instantiations.
Elaboration checks all selected roots, including their connections, shared
variables and drivers. It stops before scheduling, DPI linking and static
initialization. A combinational feedback path can therefore pass elaboration
even if the simulator cannot schedule it.

If the sources declare no modules and no top is specified, elaboration
checks package and compilation-unit declarations. Simulation requires at
least one module root and runs all selected roots together. The official
runner decides the verdict, including expected failures. The driver does
not skip rootless inputs or report a separate `no_top` verdict.

The adapter passes ordered file lists from the imported and cores generators
as one compilation unit. As in the Celox CLI, the driver reads each explicit
source path once at its first position in the unit. Repeated `` `include ``
directives still expand in place. Earlier files can supply macros and
compilation-unit declarations to later files.
Main cases use a separate compilation unit for each input file. Command-line
defines apply to both.

Source files and included headers accept non-UTF-8 bytes inside comments by
default. Invalid comment bytes are replaced with spaces, preserving valid UTF-8
and byte offsets; code and string bytes are not silently replaced. The driver
option `--source-encoding utf8` requires UTF-8 throughout both sources and
headers; `--source-encoding non-utf8-comments` explicitly selects the default.

| Result | Meaning |
| --- | --- |
| `pass` | the official runner emitted `PASS` |
| `fail` | the official runner emitted `FAIL` |
| `skip` | the official runner skipped an incompatible test or unsupported mode |

All 90 preprocessing cases at the pinned revision now execute in both state
modes, leaving no skipped expectation rows. Each mode reports 90 passes,
including `chapter-22/22.11--pragma-invalid.sv`: a bare `` `pragma `` is rejected
because its name is required by IEEE 1800-2023 22.11. Upstream preprocessing
verdicts check process success and expected failure; they do not compare the
emitted text against a golden file.

Built-in process handles update eight expectations: both state modes of
`9.7--process_cls_await`, `9.7--process_cls_kill`, `9.7--process_cls_self`,
and `9.7--process_cls_suspend_resume` now pass. CI reports only these four
fail-to-pass transitions per mode; the same sources also pass the local
simulation driver in both modes. No failure expectation is broadened.

Static task locals that keep their value update two expectations: both state
modes of `13.3.1--task-static` now pass. Its `int a = 0;` in a static task is
initialized once and shared by the four calls, which print 1, 2, 3 and 4 in
the local simulation driver; the full run reports no other change.

The `chandle` type updates two expectations: both state modes of
`6.14--chandle`, which declares a chandle variable, now pass. It is the only
fail-to-pass transition in the full local run; no failure expectation is broadened.

Recursive subroutines going out of line by default update two expectations:
both state modes of `13.4.2--function-recursive` now pass. Its `factorial`
calls itself with constant arguments, which no longer keep the call inlined;
the local simulation driver prints 1, 1, 2, 120 and 39916800 in both modes.
CI reports no other change; no failure expectation is broadened.

Coverpoints of covergroups (IEEE 1800-2023 19.5) update two expectations:
both state modes of `generated/uvm-examples/uvm_id_register` now pass. The
`new` of its covergroup, which has a coverpoint, ended the build before; in a
focused official invocation with a 480-second case timeout the case now ends
with exit status 0 after about 240 to 265 seconds. The verdict is the
official runner's, which reads the exit status of a case without `:assert:`.
The UVM test of the case itself reports 26 `UVM_ERROR`: every read of the
ID register through the register model returns 0 (`[ID_IDX_WR] Index 0
returned 0 expected 160`). That is what the sources give with the UVM
library of the pinned revision (2020-3.x). The register map of the test is
`UVM_BIG_ENDIAN` and four bytes wide, and `uvm_reg_map::perform_accesses` of
that library reverses the bytes of the whole 64-bit `uvm_reg_data_t` for
such a map: the `'ha0` of the bus becomes `'ha000_0000_0000_0000`, of which
the mask of the bus width leaves 0, and a written index reaches the bus as 0
the same way. Probes in a copy of the sources show the right values on the
bus, in the DUT and in the mirror the predictor keeps, and the reversed ones
at the adapter. The agent of the test constructs no coverage monitor, so its
covergroup is compiled and never constructed.

The pinned runner passes `uvm_register_spi_bl_tb` and `uvm_tb_build_bl_tb` in
both state modes. Each SPI scoreboard reports ten transfers with no errors.

For `uvm_c_stimulus_bl_example`, the adapter forwards the C files listed by
sv-tests. The driver compiles them against a generated `sv_dpi.h`. The
interrupt and polling variants each get fresh C globals and call the exported
`c_reg_read`, `c_reg_write`, and `wait_1ns` tasks in their package scopes. In both state
modes, each variant checks ten SPI transfers with zero UVM errors or fatals.

The official runner’s process exit code is separate from the case verdict.
The wrapper reads its `PASS`/`FAIL` log messages; it does not reconstruct their
rules from tool exit codes or `should_fail` metadata. A negative test may pass
because of an unsupported language construct rather than its intended error.
Crashes and timeouts retain the official runner’s verdict and tool return code.

A runner infrastructure error, missing driver or unreviewed missing
source/library/include directory aborts collection with exit code 2 and cannot
update expectations. One upstream input defect is retained explicitly in
[`input-issues.json`](input-issues.json): `uvm_alu_config_analysis` has a string
instead of a source-file list and a combined include-directory entry. For that
case, exact missing include path, and pinned revision only, the adapter forwards
the original input to the driver, which reports the missing include and fails.
It remains in the dashboard-compatible denominator, with an `input_issue` report
column and `upstream_input_issues` summary count; this is not a language-support
failure. No generated source or metadata is repaired, and negative tests cannot
use this exception to gain a false pass.
`biquad_example` lists only the example's agent interfaces and packages, not its
testbench top, so its files declare no module; its entry is marked `no_module`,
and its run is classified as an input issue only when the driver fails with its
missing-module message.

### Reproducing upstream input and verdict failures

These cases use the unmodified fixtures and verdicts from sv-tests revision
`675d15ea69c931be9fdcd7220b44ce92715c8108`. The last column describes
a change to the upstream test that would exercise its stated intent.

| Test | Observed outcome | Proposed fixture change |
| --- | --- | --- |
| `11.10.1--string_concat` | Each word occupies 14 bytes. Printing the 28-byte concatenation with `%s` emits ten interior NUL bytes. The official Python log evaluator cannot parse a source expression containing a NUL. | Declare the two packed operands as four bytes each for these four-character words. Test embedded NUL output separately by comparing bytes. |
| `16.10--sequence-local-var-fail` | The DUT adds four and the sequence expects three. The intended `$fatal` exits with status 1. The runner accepts that status, then evaluates the diagnostic's literal `:assert: (False)` and reports FAIL. | Retain `should_fail_because` and the fatal exit. Remove the embedded false verdict from the fatal message. |
| `16.7--sequence-and-uvm` | The test asserts the entire request/grant sequence on every edge. Its own source notes that the assertion fails on all tested simulators. The failure action prints a false verdict. | Trigger the grant check on a rising request, align its offsets with the sampled registered outputs, and exercise an accepted and a rejected grant trace. |
| `apb_protocol_monitor` | The generator requests simulation and supplies only the monitor interface. There is no testbench root, clock or bus stimulus. | Supply a testbench that instantiates the interface, drives APB transfers and checks its protocol assertions. |
| `biquad_example` | The generator supplies four agent files. Both requested UVM variants lack the RTL and the testbench. | Use the example's `sim/Makefile` compile list, including the RTL, register, environment, sequence and test packages and `tb/tb/biquad_tb.sv`. |
| `uvm_alu_config_analysis` | The generator iterates characters of a string as source paths and emits a combined include-directory entry. | In `generators/uvm-examples`, make `files` a list of individual paths and set `incdirs` to `["agent", "uvm_tb"]`. |

The UVM submodules named by upstream `conf/runners/libs.json` must be available
before any test runs. For simulation cases, each `simvariants` entry is forwarded
as one plusarg
to a fresh simulation, in upstream order. A failed run stops the driver; logs
from successful runs still reach the official assertion evaluator. The official
runner timeout covers the complete invocation, including all variants.
Elaboration/parsing cases do not execute variants.

Parameterized classes update fourteen more rows: both state modes for
`8.5--parameters`, `8.8--typed_constructor_param`,
`8.25--parametrized_class_extend`, `8.25.1--parametrized_class_scope_resolution`
and `8.26.3--type_access_implements` change from fail to pass. Each was
simulated and its displayed values checked, including the parameter that
`par_cls#()::b` reads and the base constructor argument passed by name in
`8.8--typed_constructor_param`. The negative
`8.26.6.2--parameter_type_conflict_unresolved` and
`8.26.6.3--diamond_relationship_parametrized` probes now fail for the reason
they test: an interface class inherits `T` from two different interface
classes or specializations without declaring its own. Full official runs at the
pinned revision report 1080 passing cases in 2state and 1091 in 4state, with no
passing case regressing; `8.25.1--parametrized_class_invalid_scope_resolution`
stays a passing negative case because `par_cls::b` outside the class is
rejected. `8.5--properties_enum` keeps failing because enumeration constants
declared in a class are not supported.

Shallow copies update two more rows: both state modes for `8.12--shallow_copy`
change from fail to pass. The case was simulated and its displayed values
checked: the property of the copy keeps the value it was copied with after the
method call changes the original. Full official runs at the pinned revision
report 1081 passing cases in 2state and 1092 in 4state, with no passing case
regressing.

Classes of packages and of the compilation unit update 62 more rows: both
state modes of 31 chapter 18 cases that declare classes outside any module
change from fail to pass, as such sources now elaborate their compilation unit.
Seven declare no constraints: `18.4.1--rand-modifier`,
`18.12--randomization-of-scope-variables_0`, `18.13.1--urandom_0`,
`18.13.1--urandom_2`, `18.13.2--urandom_range_0` and
`18.15--manually-seeding-randomize_0` were each simulated with a module that
constructs the class and calls its methods or `randomize()`, and printed the
expected results; `18.4.2--randc-modifier` elaborates while `randomize()` of
its `randc` property is rejected. The other 24 pass by elaboration alone:
their constraint blocks are parsed but not checked, and `randomize()` of a
class with constraints is rejected. `18.5.8.1--foreach-iterative-constraints_0`,
`18.5.8.2--array-reduction-iterative-constraints_0` and
`18.6.3--behavior-of-randomization-methods_0` keep failing on their array and
static random properties. Full official runs at the pinned revision report 1112
passing cases in 2state and 1123 in 4state, with no passing case regressing.

Dynamic container support updates 22 rows: both state modes of eleven chapter 7
cases change from fail to pass. Eight cases execute simulations and their
`:assert:` output passes: associative assignment, `exists`, `first`, `last`,
`next`, `prev`, traversal with a byte key, and dynamic-array `new[]`. The traversal
case declares both its key and output as `byte`; the stored key is already
truncated before traversal, so returning 1 is correct. The integral-key and
string-key associative declaration cases and `queues/basic` pass elaboration
only; they do not establish runtime behavior. Queue mutations and other container
behavior are exercised by the shared container simulation cases.
The [reviewed CI run](https://github.com/celox-sim/celox/actions/runs/40323383639)
contains 3,300 case/mode verdicts at the pinned revision. These are its only
changed rows, with no passing case regressing: 1,201 cases pass in 2state and
1,212 in 4state. Only these reviewed expectations are updated.

Zero-argument dynamic-container methods accept omitted parentheses, including
`size`, associative `num`, `delete`, and queue `pop_front` / `pop_back`
(7.5.2–7.5.3, 7.9, 7.10.2). Sixteen unmodified upstream simulation cases pass
the official runner in both state modes at the pinned revision: dynamic
`op-delete` / `op-size`, associative `alloc`, `nonexistent`, `delete`, `num`,
and `size`, and queue
`bounded`, `delete`, `insert`, `max-size`, `pop_back`, `pop_front`, `push_back`,
`push_front` and `size`. Only these 32 expectations change from `fail` to `pass`.
The focused runner checked 36 pinned case files containing these bare
method names (72 case/mode verdicts), with no passing candidate regressing.
This does not establish full dynamic-container conformance.
Shared regressions additionally cover discarded pop results, string/class
handles, four-state values and empty-pop defaults, and unevaluated type queries
that preserve packed result dimensions and authored bounds. The packed-result
query regression failed on all five Celox backend configurations even after
the initial 28 upstream checks passed. Arity and void-result rejection remain checked.
Queue slices, queue operands in concatenations, element-reference persistence,
warning diagnostics, and queries on nonintegral pop results remain outside
this change's support contract.
Logical equivalence (`<->`) now passes six generated cases in both state modes.
The binary-operator case passes elaboration; the five logical-operator cases
execute simulations and pass their assertions. A full run before the container
method changes above changed only these twelve verdicts, with no passing case
regressing: 1,208 cases pass in 2state and 1,219 in 4state. Shared tests cover unknown operands and
evaluate both operands exactly once (IEEE 1800-2023 11.4.7).

Logical implication (`->`) now passes six generated cases in both state modes.
The binary-operator case passes elaboration; the five logical-operator cases
execute simulations and pass their assertions. A full run before the container
method changes above changed only these twelve verdicts, with no passing case
regressing: 1,208 cases pass in 2state and 1,219 in 4state. Shared tests also cover short-circuiting and
unknown operands (IEEE 1800-2023 11.4.7).

Integral array reductions (7.12.3) support `sum`, `product`, `and`, `or` and
`xor`, with or without empty parentheses. The five unmodified
`chapter-7/arrays/unpacked/reduction-methods` simulation cases pass the
official runner in both state modes at the pinned revision. Only those ten
reviewed expectations change from `fail` to `pass`; this is a focused run,
not a new full-corpus measurement. Shared regressions also exercise fixed
arrays, queues, integral- and string-indexed associative arrays, element-width
overflow, signed results, packed type queries and four-state propagation.
Empty reductions use the operation identity (`product`: one, `and`: all ones,
`sum` / `or` / `xor`: zero). An explicit `legacy_empty_reductions` build option
selects zero for all empty reductions. These empty-input cases are covered by
shared and simulator API regressions; the five upstream cases use nonempty
arrays and do not distinguish these modes.
`with` expressions, iterator arguments and
multidimensional unpacked receivers remain unsupported.

Dynamic arrays and queues support `reverse`, `sort` and `rsort` (7.12.2),
including the bare method form. The three unmodified upstream
`chapter-7/arrays/unpacked/ordering-methods` cases pass the official simulation
runner in both state modes. Exactly these six expectations change from `fail`
to `pass`; the neighboring `shuffle` case remains a failure in both modes.
This is a focused eight-verdict run, not a full-corpus measurement.
Shared cases additionally check negative and unsigned integral values through
64 bits, string ordering, bounded queues, empty/singleton arrays, local
shadowing, value copies, class identity, X/Z preservation and scalar element
change events. Native-image/checkpoint tests cover the new runtime operations.
Associative ordering is prohibited by 7.12.2; fixed-array ordering, `shuffle`,
`with` expressions and iterator arguments remain unsupported.

Array locator methods (7.12.1) update 22 more rows: both state modes of the
ten `chapter-7/arrays/associative/locator-methods` cases and of
`chapter-7/arrays/unpacked/index.sv` (`item.index`, 7.12.4) change from fail
to pass. Each was simulated in both modes and its displayed values checked
against 7.12.1, including the first occurrence that `unique_index` keeps.
Full official runs at the pinned revision report 1277 passing cases in 2state
and 1288 in 4state, and change only these 22 verdicts.

Increment and decrement operators in expressions (11.4.2) update 4 more rows:
both state modes of `chapter-11/11.3.6--assign_in_expression.sv` and
`11.3.6--assign_in_expression-sim.sv`, which assign `(++a)`, change from fail
to pass. Each was simulated in both modes and leaves `a` and `b` at 1. Full
official runs at the pinned revision report 1283 passing cases in 2state and
1294 in 4state, and change only these 4 verdicts.

Streaming concatenations of fixed-size data (11.4.14) update 22 more rows:
both state modes of the `chapter-11/11.4.14.1` to `11.4.14.3` pack, re-order,
unpack and padding cases and of `simple/11.4.14.3--simple_unpack_stream-sim.sv`
change from fail to pass. Each was simulated in both modes: the `-sim` cases
assert their values, and the bit-reversed `{<<{a, b, c}}` of the other
`unpack_stream` cases was checked against 11.4.14.2 in 96 and, left-aligned,
128 bits. `11.4.14.3--unpack_stream_inv.sv` still fails to compile, as it must:
its 96-bit stream is wider than the 32-bit target. The `11.4.14.4` cases stream
dynamic arrays and queues, which remain unsupported. Full official runs at the
pinned revision report 1294 passing cases in 2state and 1305 in 4state, and
change only these 22 verdicts.

Streaming concatenations of dynamically sized data (11.4.14.4) update 6 more
rows: both state modes of `11.4.14.4--dynamic_array_stream.sv`,
`dynamic_array_stream-sim.sv` and `dynamic_array_stream_with.sv` change from
fail to pass. Each was simulated in both modes and unpacks the packet's header,
length, payload and checksum as they were packed, greedily and with
`with [0 +: o_len]`. Full official runs at the pinned revision report 1297
passing cases in 2state and 1308 in 4state, and change only these 6 verdicts.

Repeated identical literal drivers on resolved nets (6.6.1, 10.3.1) update
46 rows in `generated/equality_operators_sim`: all 26 cases now pass in 4state
and 20 pass in 2state. These cases declare a wire with an initializer and drive
it again with the same literal in an `assign`; their comparisons were previously
blocked by the multiple-driver diagnostic. A focused official simulation run
checked all 52 case/mode combinations. Six 2state cases remain failures because
their expected comparisons depend on retaining X/Z values in the nets. This
change does not implement general resolution of differing or dynamic drivers,
and does not coalesce `uwire` or variable drivers.

Queue slices (7.10.1, 7.10.4) update 10 rows: both modes of
`chapter-7/queues/delete_assign.sv`, `insert_assign.sv`, `pop_back_assing.sv`,
`pop_front_assign.sv`, and `slice.sv` change from fail to pass. A focused official
run of all 18 queue cases in both modes reports 17 passes and the existing
`persistence.sv` failure per mode; only these 10 verdicts change. Shared cases
check runtime clipping, empty queues, `$` bounds, copies, string elements,
argument side effects, wide signed/unsigned bounds, and unknown bounds and elements.
With queue element references (7.10.3), `persistence.sv` also passes in both modes.

Sampled-value functions in Boolean concurrent assertions (16.9.3) update
10 rows: both state modes of the generated `20.13--past`, `rose`, `fell`,
`stable` and `changed` cases change from fail to pass. The 16 generated sampled-function tests now pass in both state modes.
The five future-value cases run on the global clock; the clocked regression
checks that the previous attempt's action runs at the following tick. Shared regressions
cover sampled/history nesting, gated histories, X/Z transitions, history while
assertions are disabled, and sampling before NBA and Reactive actions.

Assignment expressions (11.3.6) update 16 rows: both modes of the eight
`chapter-11/11.3.6` previously unsupported assignment-expression cases change from fail
to pass. A focused official run checks all 11 cases in both modes; all 22
verdicts pass, including the existing negative case, which remains rejected.
Shared cases cover destination sizing, signedness, two-state conversion,
concatenated targets, saved results, nested assignments, short-circuit guards,
loop conditions, and indices with extracted increments. Targets selected through
other side-effecting expressions, selected targets with effectful right-hand
sides, unpacked aggregate results, and selected nominal target types remain
explicitly unsupported.

The named sequence event in `chapter-9/9.4.2.4--event_sequence.sv` passes in
both state modes. The shared regression also checks a waiter that registers
after the first clock of an overlapping sequence match.

Blocking intra-assignment controls (9.4.5, 10.4.1) update 12 rows: six of the
seven `chapter-9/9.4.5--event_*` cases now pass in both state modes. The focused
official run checked all 14 combinations. Several upstream filenames say
`nonblocking`, but their source uses blocking `=` assignments; the actual
`<= #10` case remains unsupported in both modes. Shared regressions check
RHS sampling and destination conversion before suspension, LHS evaluation
after suspension, delay/event/repeat controls, nonpositive and X/Z repeat
counts, and concurrent automatic tasks. Nonblocking controls, implicit
intra-assignment events, cycle controls, nonintegral targets, concatenations,
and indirect writes such as object properties or dynamic-container elements
remain explicitly unsupported.
Repeat counts must be integral and at most 64 bits; wider counts are rejected
rather than truncated. This is not a full-corpus measurement.

Procedural net-write rejection (10.3 Table 10-1) restores the existing pass for
`chapter-10/10.3--proc-assignment--bad.sv` in both modes and improves both modes
of `chapter-14/14.3--clocking-block-signals-error.sv` from fail to pass. These
are negative tests: assigning procedurally to their nets now causes the
required rejection. The broader review recheck covered 1,478 pinned files in
both modes (2,956 verdicts), excluding 172 source/path UVM-related cases.
After the two reviewed expectation updates, all selected verdicts match.

Assignments to enum variables (6.19.3, 6.19.4) update four rows: both
modes of `6.19.3--enum_type_checking_inv.sv` and
`6.19.4--enum_numerical_expr_no_cast.sv` now pass by rejecting the
invalid assignments. A value assigned, passed, returned or given as a
pattern item to an enumerated place must be of the enumeration's type,
and compound assignments, increments and decrements of an enum variable
need a cast. Explicit casts, enum methods, members of unions and packed
selects keep their behavior.

## Running locally

Use the locked development shell and install the pinned [`requirements.txt`](requirements.txt) in a Python environment.

```bash
python3 -m venv work/sv-tests-venv
work/sv-tests-venv/bin/pip install -r conformance/sv-tests/requirements.txt
git clone https://github.com/chipsalliance/sv-tests.git ../sv-tests
git -C ../sv-tests checkout "$(cat conformance/sv-tests/revision)"
git -C ../sv-tests submodule update --init --depth 1 \
    third_party/tests/uvm third_party/tests/uvm-1.2 \
    third_party/tests/easyUVM third_party/tests/uvm-examples
work/sv-tests-venv/bin/python conformance/sv-tests/prepare.py ../sv-tests
CARGO_PROFILE_RELEASE_LTO=off cargo build --locked --release -p celox --example sv_tests
# The cases other than the UVM ones, four at a time.
PYTHONDONTWRITEBYTECODE=1 work/sv-tests-venv/bin/python conformance/sv-tests/run.py ../sv-tests \
    --driver target/release/examples/sv_tests --out-dir work/sv-tests --jobs 4 \
    --case-timeout 78 --exclude-library-cases \
    --expected conformance/sv-tests/expected.tsv --report work/sv-tests-report.tsv
# The UVM cases one at a time: each may take 9 GB or more (see below).
PYTHONDONTWRITEBYTECODE=1 work/sv-tests-venv/bin/python conformance/sv-tests/run.py ../sv-tests \
    --driver target/release/examples/sv_tests --out-dir work/sv-tests-uvm --jobs 1 \
    --case-timeout 600 --only-library-cases \
    --expected conformance/sv-tests/expected.tsv --report work/sv-tests-uvm-report.tsv
```

The pinned `uvm_tb_build_ss_tb` subsystem simulation passes in both state
modes. In each run its SPI scoreboard reports 100 transfers with no errors,
and the UVM report counts zero errors and zero fatals.

Use the release driver with LTO disabled to reproduce CI. LTO is unnecessary
for this conformance runner and adds link time. Keep release optimization enabled:
upstream time limits also cover compiler execution, so slower build profiles can
change timeout outcomes.

`--jobs` is a positive integer controlling independent official runner processes
(default: 1). CI uses 4 jobs to match the public Ubuntu runner’s
[four CPUs](https://docs.github.com/en/actions/reference/runners/github-hosted-runners). Each case
and state mode has separate logs, and upstream `BaseRunner` creates unique
work directories. Reports and expectations are sorted regardless of completion
order. A runner infrastructure error cancels pending work and cannot update
expectations.

`--case-timeout SECONDS` replaces each case's own `:timeout:` with one
limit, through upstream `BaseRunner`'s `OVERRIDE_TEST_TIMEOUTS`; a case that
reaches it fails with the runner's timeout diagnostic (`runner_timeout`). CI
uses 78 seconds, three times what the longest passing case of the main corpus
took with the CI driver when the limit was set (25.8 seconds), so that a
change which lets a UVM testbench elaborate further cannot run each one to its
own 300 or 900 seconds. The longest passing cases are now UVM cases:
`uvm/uvm_files.sv` takes about 17 seconds, and the negative tests that are
rejected once `uvm_pkg` is analyzed about 35. The daily
workflow keeps the upstream limits.

`--shard INDEX/COUNT` runs and compares only one of COUNT disjoint shards
(1-based). Tests are dealt round-robin from their sorted names, so that
neighbouring tests, such as the UVM testbenches, spread over the shards; a test
that `expected.tsv` lists but the corpus lost belongs to one shard, which
reports it missing. With `--update`, a shard replaces only its own rows. CI
builds the driver once; full runs (daily, release qualification and `ci:full`)
run five shards of the cases other than the UVM ones (`sv-tests conformance
(N/5)`), each with 4 jobs, and twelve shards of the UVM cases (`sv-tests
conformance UVM (N/12)`), each with 1 job, and retain one report per shard.

`--exclude-library-cases` leaves out the tests that the official runner
compiles with a `conf/runners/libs.json` library, which it attaches when the
library's name (`uvm`, `uvm-1.2`) is one of the case's tags: the 172 UVM
cases. Their `expected.tsv` rows are neither compared nor replaced by
`--update`. `--only-library-cases` runs only those cases, leaving the rows
of the others alone. The UVM cases take nearly all of the corpus' CI time,
while no other case takes more than a few seconds: each one that analyzes
`uvm_pkg` takes 40-175 seconds with the release driver and typically peaks at
5.5-9 GB, `uvm-examples/uvm_test_init` at 12.8 GB, so four at once do not fit
a 16 GB runner or a local run of that size. Pull requests therefore run the
other 1,478 cases in a single job (`sv-tests conformance (1/1)`), and the full
runs above run the UVM cases one at a time with a 600-second case timeout and a
90-minute job timeout. Main shards use a 78-second case timeout and a 60-minute
job timeout. In one daily run the four-state `uvm_register_mem_example` exceeded
480 seconds, and its shard hit the 60-minute job limit before the final run
finished. [Full CI issue #4519](https://github.com/celox-sim/celox/issues/4519)

Both state modes run by default. Use `--state-mode 2state` or
`--state-mode 4state` to run and compare only one; `--state-mode both` explicitly
selects the default. After reviewing changed verdicts, add `--update` to rewrite
expectations. A single-mode update preserves the other mode’s rows. Missing
cases and changed results are checked independently for each selected mode.
The **Update sv-tests** GitHub Actions workflow checks for a newer successful
upstream scheduled dashboard build every Monday at 04:23 UTC and on manual
dispatch. It opens or refreshes one PR with the pin, dashboard provenance,
case counts, input-issue revision and documentation tags. It measures new
cases in both state modes and removes rows for deleted cases. Existing verdicts
stay in place so the PR checks surface any change that needs review. The
workflow adds `merge-ready` so successful updates land through the merge queue.

## Historical baseline reviews

The notes below describe earlier changes to the 1,027-case, checked-in-only
corpus at `c4229f3bd5220e6d3ba8f390e5d09c87e462e9c7`. Counts and support
boundaries are snapshots from those changes, not the current generated-corpus
totals. Use `expected.tsv` and the current run summary for present results.

The native-parser transition reviews twenty expectation rows separately from grammar
repairs. The six module-level deferred `assert`, `assume`, and `cover` probes
(`16.2--*0` and `16.2--*-final`) now fail elaboration explicitly: they are legal
syntax (IEEE 1800-2023 16.4), but their module execution is unsupported. The old
analyzer dropped these items, producing misleading passes. Parsing these forms
still succeeds, with a separate analyzer regression checking the support boundary.
The three anonymous-enum declaration probes now pass because the analyzer creates
the declared storage. The negative `6.20.5--specparam_inv` probe now passes because
assigning a specparam to a value parameter is rejected, as required by 6.20.5;
an unreferenced specparam declaration remains accepted. No other expectation rows
are changed for these repairs.

The scalar floating-point implementation updates twenty reviewed expectation
rows: both state modes for `5.7.2-real-constants`, `5.7.2-real-token`,
`6.12--real`, `6.12--realtime`, `6.12--shortreal`, `6.24.1--cast_op`,
`20.5--itor`, `20.5--rtoi`, `20.5--real-bits-conv`, and
`20.5--shortreal-bits-conv` change from fail to pass. Full official runs at the
pinned revision report 472 passing cases in 2state and 474 in 4state, ten more
in each mode. No passing case regresses. The negative real-select and real-edge
cases retain their verdicts. The pinned `real_bit_select_idx` input is rejected
earlier for its undriven net, so a separate analyzer regression uses a driven
input to check that real-valued indices themselves are rejected.

Static function storage support updates the two rows for
`13.4.2--function-static` from fail to pass in both state modes. The official
runner selects elaboration for this probe: its local accumulator now has
persistent storage rather than being rejected. Runtime retention is exercised
by the shared static-function simulation cases. The full pinned run matches
the reviewed expectations in both state modes.

Blocking latch support changes ten expectation rows: `12.4--if`,
`12.4.1--if_else_if`, and the three `12.4.2` priority/unique conditional probes
now pass elaboration in both state modes. These sources use ordinary
`always @*`, whose retained assignments are accepted by default. The unmodified
runner and default driver require no inference option; `always_comb` remains
strict by default. The `9.2.2.3--always_latch` probe still fails because it uses
an unsupported nonblocking latch assignment (`<=`). The full pinned run reviewed
all 2054 case/mode rows; no other expectation rows changed.

The integral file-input extension updates six expectation rows: `21.3--feof`,
`21.3--fflush` and `21.3--fpos` now pass simulation in both state modes. The
remaining file-input probes retain their measured verdicts; several still use
unsupported `final` constructs.

The six Annex N distribution probes (`20.15--dist_normal`, `dist_exponential`,
`dist_poisson`, `dist_chi_square`, `dist_t` and `dist_erlang`) now pass simulation
in both state modes, updating twelve more expectation rows. The scanner probes
retain failures caused by unsupported `final` constructs or internal data types;
no scanner expectation is changed.

The `string` implementation updates forty-two reviewed expectation rows: both
state modes for `5.13-builtin-methods-strings`, `6.16--string`, the sixteen
`6.16.*` method cases, `6.20.4--localparam_string`,
`11.4.12.2--string_concat_op` and `11.4.12.2--string_repl_op` change from fail
to pass. Each was simulated and its values checked, not only elaborated. Full
official runs at the pinned revision report 507 passing cases in 2state and 509
in 4state. No passing case regresses.

Fixed unpacked string arrays additionally update six reviewed expectation rows:
`12.7.3--foreach`, `12.7.4--while` and `12.7.5--dowhile` pass simulation in both
state modes. This is a focused official-runner result, not a new full-corpus
measurement. Shared cases cover assignment patterns, copies and slices,
multidimensional and invalid indices, character reads, read-only methods,
module ports, automatic locals across suspension and heap collections. State
file round trips are also checked. Array-element mutating methods, character
writes and array-valued string subroutine interfaces remain unsupported.

The real system-function extension updates twenty expectation rows: `$realtime`
passes elaboration and the nine `20.8` probes for `atan2`, `ceil`, `exp`, `floor`,
`hypot`, `ln`, `log10`, `pow` and `sqrt` pass simulation in both state modes.
The full pinned run reviewed all 2,054 rows, with 496 passing cases in 2state
and 498 in 4state; no passing case regresses. The existing scanf probes retain
their verdicts because their other unsupported constructs remain unchanged.

Classes update fourteen reviewed expectation rows: both state modes for
`8.4--instantiation`, `8.5--properties`, `8.6--methods`, `8.12--assignment`,
`8.24--out_of_block_methods`, `8.26.5--implemented_class_handle` and
`6.20.6--const` change from fail to pass. The simulated cases were run and their
values checked, including the shared object behind two handles in
`8.12--assignment`. Full official runs at the pinned revision report 524 passing
cases in 2state and 526 in 4state. No passing case regresses: classes that are
declared but never constructed, interface classes and pure virtual methods are
not lowered. `8.7--constructor` keeps failing because it initializes an
implicitly static procedural variable without the `static` keyword, which IEEE
1800-2023 6.21 requires; `8.7--constructor_param` fails for the same reason.

Base constructors, `super`, static members and `C::` scope resolution update
eighteen more rows: both state modes for `8.7--constructor_super`,
`8.8--typed_constructor`, `8.9--static_properties`, `8.10--static_methods`,
`8.13--inheritance`, `8.14--override_member`, `8.15--super`,
`8.17--constructor_const_arg` and `8.23--scope_resolution` change from fail to
pass. Each was simulated and its displayed values checked, including the base
method that a base-class handle calls in `8.14--override_member`. Full official
runs at the pinned revision report 534 passing cases in 2state and 536 in
4state, with no passing case regressing. Virtual dispatch, abstract and
interface classes, classes in packages, parameterized classes and shallow copies
stay unsupported.

Virtual methods, abstract classes and classes implementing interface classes
update eighteen more rows: both state modes for `8.15--super-default-new`,
`8.20--virtual_method`, `8.21--abstract_class`, `8.22--dynamic_method_lookup`,
`8.26.2--implements`, `8.26.2--implements_extends`,
`8.26.2--implements_multiple`, `8.26.6.1--name_conflict_resolved` and
`8.26.7--partial_implementation` change from fail to pass. Each was simulated
and its displayed values checked: the override of the object's class runs
through base-class handles and an array of them, and the shadowed property of
`8.20--virtual_method` reads the derived class's value. Full official runs at
the pinned revision report 543 passing cases in 2state and 545 in 4state, with
no passing case regressing. `8.26.6.1--name_conflict_unresolved` stays a
passing negative case: its return types conflict, which is rejected. Calls
through interface class handles, `$cast`, parameterized classes and shallow
copies stay unsupported.

Interface class handles and `$cast` of class handles update two more rows: both
state modes for `8.26.5--cast_between_interface_classes` change from fail to
pass. The case was simulated with calls added after the cast, which reached the
object through both interface class handles. Full official runs at the pinned
revision report 544 passing cases in 2state and 546 in 4state, with no passing
case regressing: an interface class whose methods use its own typedefs or type
parameters, as in `8.26.3--type_access_extends` and
`8.26.6.2--parameter_type_conflict`, is still elaborated without being lowered.
`6.24.2--cast_fn`, `6.24.2--cast_task` and `8.16--cast_func` keep failing
because they cast to integral and enum variables.

Tagged packed union support changes `chapter-7/unions/tagged/packed.sv` from
fail to pass in both state modes. The official runner selects simulation: the
probe switches the active member with two tagged constructors and checks the
packed value with its `:assert:` output. Both executions return zero and pass
the assertion. The [reviewed full CI run](https://github.com/celox-sim/celox/actions/runs/40084353934)
contains 2054 case/mode verdicts; these are the only two changed rows, and all
verdicts match the updated expectations.

Accepting undriven nets updates both rows for
`5.6.4--compiler-directives-pragma` from fail to pass. Its `protected_wire`
has no driver and now elaborates with the standard net default (IEEE 1800-2023
6.6 and 6.7.1). The official runner selects elaboration for this probe; runtime
high-impedance values are checked by the shared undriven-net simulation cases.
The [reviewed CI run](https://github.com/celox-sim/celox/actions/runs/40112270471)
changes only these two verdicts across 2,054 mode runs.

## Reports and contract tests

The report contains each case’s state mode, verdict, selected execution mode,
tags, tool return code and path to the official log. The output directory retains
both the official log and runner diagnostics for each case and state mode.

Run the adapter contract fixtures against the same upstream checkout:

```bash
SV_TESTS_ROOT=../sv-tests PYTHONDONTWRITEBYTECODE=1 \
    work/sv-tests-venv/bin/python -m unittest discover -s conformance/sv-tests -p 'test_*.py' -v
```

These fixtures exercise the actual upstream runner with a controlled driver,
including mode priority, skips, negative tests, assertions, timeouts, library
injection and missing-environment failures. The Rust example is a single-case
compiler/simulator driver; it does not parse sv-tests metadata or judge verdicts.

## Failure triage

`run.py` now writes four companion artifacts:

- `report.tsv`: official verdicts plus `failure_category`, `diagnostic`, a bounded
  diagnostic excerpt (`evidence`), and `negative_test` (`1`, `0`, or empty when unknown).
- `report.summary.json`: schema version 2, collection completeness, requested and
  collected row counts, per-group/per-state totals, failure counts and frequent
  diagnostics. `classification_version` identifies the diagnostic rules.
- `report.summary.md`: a readable overview, also attached to the CI job summary.
- `report.failures.json`: every failing case with its classification and log path,
  plus collection errors. No case is removed from the TSV or denominator.

Categories describe **observed diagnostics**, not proven compiler root causes:

| Category | Evidence |
| --- | --- |
| `unsupported` | explicit unsupported-construct or single-module-root diagnostic |
| `compile_error` | parse-error or illegal-context diagnostic, even if the selected mode was simulation |
| `runtime_error` | `$fatal` or lost-runtime-event diagnostic |
| `assertion_failure` | official simulation output validation failed after a successful positive invocation |
| `unexpected_success` | a negative test's driver succeeded |
| `timeout` | upstream timeout return code **and** timeout diagnostic |
| `crash` | Rust panic diagnostic or abnormal/signal return code |
| `input_issue` | the reviewed upstream input defect described above |
| `environment` | missing include directory without the reviewed input exception |
| `unclassified` | unknown diagnostic, missing log, or TSV/log metadata disagreement |

For example, a parser error on a valid but unimplemented grammar construct is
still `compile_error`; the classifier does not guess whether the source or the
parser is wrong. A nonzero return code in simulation mode alone does not establish
a runtime bug because compilation may have failed first. Frequent diagnostic
counts normalize source paths and line numbers; `.failures.json` retains the
individual evidence and log locations. Tag counts still overlap as described above.

Negative-test passes accompanied by unsupported, root-requirement, timeout or
crash diagnostics appear in `negative_pass_diagnostics` for review. They remain
**official passes**, not new failures. No assertion expression is evaluated by
this classification code.

Missing drivers, missing libraries, runner exceptions and other collection
errors still return exit code 2 and prohibit `--update`. A failed collection now
retains already completed rows and separate `collection_errors`, with
`complete: false`; cancelled/unrun cases do not become invented failure rows.
An incomplete report must not be used as a full conformance score. Successful
collection has `complete: true` even when comparison with expectations returns 1.

Reclassify a downloaded or older **run report**, without rerunning simulations or
changing `expected.tsv`:

```bash
python conformance/sv-tests/reporting.py work/sv-tests-report.tsv \
  --log-root work/sv-tests-results \
  --meta-tags ../sv-tests/conf/meta-tags.conf \
  --output work/triage/report.tsv
```

`--log-root` relocates logs using `STATE/TEST/official.log`. Otherwise the paths
in the TSV are used (relative paths resolve against the TSV directory).
`--meta-tags` should reference the matching pinned checkout; omit it to count
only literal tags, reported as `meta_tags_expanded: false`. The existing summary
supplies the corpus revision and incomplete-collection provenance. Without a
completeness marker in that summary, offline reports use `complete: null`
(unknown), not a claim that every case ran. Missing logs stay unclassified.

Integral unpacked-structure member initial values update two reviewed expectation
rows: `chapter-7/structures/unpacked/default-value.sv` passes simulation in both
state modes. This is a focused official-runner result, not a new full-corpus
measurement. Shared cases additionally check nested types, explicit-initializer
suppression, declaration scopes, parameter specializations, constant functions,
assignment sizing, four-state values, local lifetimes and class properties.
The supported boundaries are documented in the language reference.

Fixed-size unpacked-structure arrays update two reviewed expectation rows:
`chapter-5/5.10-structure-arrays.sv` passes in both state modes. The focused
four-verdict official run also confirms `5.10-structure-arrays-illegal.sv`
continues to reject C-style flattened initialization in both modes. This is
not a new full-corpus measurement. The shared suite exercises element and
member writes, whole-array and subarray copies, nested members, local lifetime,
wide NBA destinations, and invalid-index defaults. Arrays with non-integral,
mixed-state or defaulted members remain unsupported.

Fixed integral array members of unpacked structures update two reviewed
expectation rows: `chapter-5/5.10-structure-replication.sv` passes in both state
modes. A focused six-verdict official run also confirms the existing structure
array pass and illegal flattened initializer rejection in both modes. This is
not a new full-corpus measurement. Shared cases additionally exercise nested
members, declaration-scope dimensions, dynamic indices, X/Z preservation,
member-array and subarray copies, wide elements and local lifetime. Variable-size
and non-integral array members and array-member structure interfaces remain
unsupported; see the language reference for the exact boundaries.

Default-only associative array literals update two reviewed expectation rows:
`chapter-7/arrays/associative/literals.sv` passes in both state modes in a
focused official-runner invocation. This is not a new full-corpus measurement.
Shared cases check assignment-time string defaults, replacing defaults on
copies, entry deletion and clearing, unknown-index reads with X/Z defaults,
wide elements and heap lifetime. Explicit index entries in associative array
literals remain unsupported.

Dynamic-array and queue `shuffle` updates two reviewed expectations:
`chapter-7/arrays/unpacked/ordering-methods/shuffle.sv` passes in both state
modes in a focused official-runner invocation. This is not a full-corpus
measurement. The official case prints the arrays without checking the result;
shared regressions additionally check element multiplicities, X/Z preservation,
wide values, string and class-handle lifetime, bounded queues, empty and singleton
sequences, copies and selected nested receivers. Celox-specific tests check
process RNG seeding and serialized checkpoint replay without imposing one
simulator's permutation on the external tools. Fixed-array ordering remains
unsupported.

Single constant delays on continuous assignment statements update two reviewed
expectations: `chapter-10/10.3.3--cont-assignment-delay.sv` passes in both state
modes in a focused official-runner invocation. This is not a full-corpus
measurement; the official case checks elaboration without checking waveforms.
Shared regressions additionally exercise inertial pulse rejection, unchanged
RHS deadlines, destination sizing, independent selected drivers, X/Z,
generate-local constants and zero delays. Celox API tests check scope precision,
checkpoint replay and removal of cancelled timers. Delay lists, dynamic amounts,
complex targets and net-declaration delays remain outside the supported subset.

Net-declaration continuous initializers now honor a single constant delay, as
in `wire #5 w = a;`. No official expectation rows change: the pinned net-delay
case uses an uninitialized net declaration instead. Three shared cases check
continuous updates, inertial cancellation, independent declarators,
generate-local constants, destination sizing and X/Z. Icarus and xezim pass
all three; Verilator passes the two two-state cases and skips the four-state
case as unsupported. Independent net delays remain a separate implementation.

Independent constant net delays now delay scalar and packed-net bits after
continuous or supported gate drivers. Seven shared cases check per-bit pending
updates, composed assignment/net delays, mixed declarators, scoped constants,
selected drivers, nonzero/ascending bounds and wholly/partially undriven Z. Checkpoints retain
independent pending bits. Instance connections to delayed nets and delayed
input/inout ports remain unsupported. The existing official net-delay case
keeps its two pass expectations; its verdict does not test waveforms, so no
new official pass count is claimed. Focused external disagreements are recorded
in the shared suite's limitations with standalone evidence.

String `$fgets` support updates two reviewed expectations:
`chapter-21/21.3--fgets.sv` passes in both state modes in a focused official
runner invocation. This is not a new full-corpus measurement. That case reads
from a write-only file without checking the return value or contents; the
shared invalid-descriptor case and Celox's temporary-file regressions provide
additional status, line-boundary, EOF, pushback, long-line and byte-content
checks. Destinations include scalar strings, fixed string-array elements and
automatic reference arguments. Packed buffers remain unsupported. Native image
and interpreter/tiered/Cranelift/Wasm tests replay file-handler and core snapshots.
EOF destination policy and NUL-input tool differences are documented in the
shared suite's limitations, without changing retained failure exclusions.

File error queries update two reviewed expectations: `chapter-21/21.3--ferror.sv`
passes in 2-state and 4-state modes in a focused official invocation. The
upstream case only queries a newly opened file and prints the result; Celox's
regressions additionally check error recording, per-FD independence, successful
reset, EOF, packed/string outputs, selected destination side effects and replay.
The shared success-description case enforces 21.3.7's explicit empty-output rule;
Icarus passes, while the observed Verilator/xezim wording disagreements have
focused retained evidence and exclusions. This is not a full-corpus measurement.

Strobed output updates four reviewed expectations: `21.2--strobe.sv` and
`21.3--fstrobe.sv` pass in both state modes in a focused official invocation.
Those cases have no driven clock, so their strobe statements do not execute;
the shared regressions separately verify output after NBA/Reactive activity,
stdout file output and radix variants. Celox API cases check zero-delay work,
sampled values, repeated calls, descriptor capture, close cancellation and
checkpoint/native-image replay. Verilator's configured program-output mismatch
is recorded with narrow retained evidence. This is not a full-corpus measurement.

String `atoreal` / `realtoa` (6.16.10, 6.16.15), assignment-pattern type keys
(10.9), and explicit and implicit external constraints (18.5.1) update ten
reviewed expectations. Five cases pass in both state modes in focused
official invocations: `5.10-structures`, `6.16.10--string_atoreal`,
`6.16.15--string_realtoa`, `18.5.1--explicit-external-constraint_0`, and
`18.5.1--implicit-external-constraint_0`. Shared regressions cover real round
trips (plus heap unit tests of the `%g` form), last-value-wins and
member-over-type pattern key priority (including `int` matching
`bit signed [31:0]`), and external constraint randomization within bounds.
Boundaries: pattern type keys do not descend into subarrays or nested
structures and integer patterns reject them. `20.6--isunbounded` passes in
both state modes with the default `isunbounded_literal` diagnostic.
Strict mode enforces the parameter-name requirement of IEEE 1800-2023 §20.6.3.

Wildcard associative indices (7.8.1) and pull/supply nets (6.6.5–6.6.6, with
`vectored` / `scalared` declarations) update fourteen reviewed expectations.
Seven cases pass in both state modes in focused official invocations:
`6.9.2--vector_scalared`, `6.9.2--vector_vectored`,
`arrays/associative/wildcard`, and the generated `tri0`, `tri1`, `supply0`
and `supply1` net cases (verified against the prepared corpus; the
generated files differ from a template materialization only by a trailing
newline). Shared regressions cover minimal-length wildcard key identity
across index widths, and undriven pull/supply values. Boundaries: wildcard
keys are held at 64 bits (wider indices truncate, and index-returning
traversal restrictions are not enforced); a pull net with an authored or
instance driver gets no implicit pull driver, so released bits read Z
instead of the pulled value, and general strength resolution remains
unimplemented; `trireg` charge storage stays rejected.

Wildcard port connections (`.*`, 23.3.2.2) expand to implicit same-name
connections for ports without an explicit (including empty) connection. No
official expectation rows change: the only pinned case using `.*`,
`chapter-10/10.6.2--force-release.sv`, still fails on procedural `force`,
which remains unsupported. A focused official run over 281 instance-heavy
cases (chapters 6, 10, 23, generic and BlackParrot) reports no changed
verdicts. The shared regression covers expansion, an explicit override and
an explicitly empty connection.

Type operands of size queries (20.6.2) update two rows: both modes of
`uvm/uvm_files.sv` now pass. The case elaborates `uvm_pkg` alone, which
finishes within the PR case timeout now that `$bits` of a built-in type or
of a type name the scope already binds no longer discovers every declaration
of the package (about 53 seconds with the CI driver, 78 before). The other
UVM cases still reach the timeout or fail after analysis as before.

`randcase` (18.16) updates four reviewed expectations: both `18.16`
randcase cases pass in both state modes in a focused official invocation.
The shared regression covers zero-weight and zero-total randcase items.
Boundary: randcase weights are limited to 64 bits. A full official run
over the 1,028 checked-in cases for the string, pattern, constraint,
container, net and randcase changes changed only the corresponding
checked-in verdicts, with no passing case regressing; this is not a new
full-corpus measurement of the prepared 1,650 cases.

`disable` of a named block (9.6.2) is supported in two forms: leaving an
enclosing named block in the same process (including from loops, functions
and `always_comb` bodies), and killing a sibling fork branch whose body is a
named block. Six reviewed expectations update: `9.6.2--disable`,
`9.6.2--disable_other` and `12.7.6--forever` pass in both state modes in a
focused official invocation, with no other verdict changed among 88 cases of
chapters 9, 12 and 13. The upstream cases only elaborate; the shared
regression additionally checks that statements after the `disable` do not
run, that a killed branch stops mid-schedule, and that a loop inside the
block is left. Boundaries: hierarchical and task-name targets stay
unsupported, a named block containing a fork is not a disable target, a
block outside the executing process (such as a fork parent's block) is not
lowered, and a sibling kill uses the branch's latest activation. A sibling
`disable` that runs before the branch it names has started finds a block that
is not executing and has no effect, so the branch then runs. A fork branch
that a sibling `disable` names takes a process handle, so its process record
is kept for the rest of the simulation as one a `process::self()` call
exposes is; a branch that is only labelled takes none and its record is
reused.

The Clause 40 coverage system functions (`$coverage_control`,
`$coverage_get_max`, `$coverage_get`, `$coverage_merge`, `$coverage_save`)
and `$get_coverage` are bound for a simulator that collects no code
coverage: they fold to their no-coverage results (`SV_COV_NOCOV,
`SV_COV_OK for operations with nothing to do, `SV_COV_ERROR for invalid
selector constants or a merge database that was never saved, and 100.0
overall functional coverage on a design without covergroup instances per
19.11; with covergroups, `$get_coverage` is their coverage). `$set_coverage_db_name` and `$load_coverage_db` are accepted and
dropped. Two reviewed expectations update: `20.14--coverage` passes in both
state modes in a focused official invocation, with no other verdict changed
among 47 cases of chapter 20. Boundaries: selector arguments must be
constant expressions; the scope and database name arguments of the functions
are not resolved, validated or evaluated, so they must be a literal or a
name, while the database tasks evaluate their name; no database is kept, so
`$coverage_save` saves nothing (`SV_COV_NOCOV) and `$coverage_merge` finds
none; and the database tasks report a compilation warning, as nothing is
saved or loaded. A coverage function is no constant system
function (11.2.1): its call in a constant expression or in a constant
function is rejected, and a constant function ignores the database tasks
(13.4.3).

Elaborating every module root when no `--top` is given changed four reviewed
expectations.
`5.12-attributes-module` and `5.6.4--compiler-directives-celldefine` pass in
both state modes in a focused official invocation, with no other verdict
changed among 172 cases of chapters 5, 20 and 22.

The `chapter-7/unions/unpacked/basic.sv` simulation passes in both state modes
with integral members of an unpacked union (IEEE 1800-2023 §7.3). The case
writes a wide member and reads the low bits through a narrow member.
