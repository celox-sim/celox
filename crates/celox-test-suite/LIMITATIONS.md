# External verification limitations

These exclusions keep normal external verification usable while preserving the shared assertions and every observed failure. They are **exact tool/case allowlists**, not rules that turn new compiler errors, panics, timeouts, or mismatches into skips. Unlisted failures still fail the command.

The manifest is [`src/veryl/verification/limitations.json`](src/veryl/verification/limitations.json). The runner reports `ignored`, never `passed`, before compiling an excluded fixture. `--include-ignored` reruns the original checks and returns their actual result, including a nonzero exit on failure. Exclusions are not promises about later tool versions; recheck them when upgrading.

The retained pre-exclusion reports contain [73 Verilator-path failures](verification/limitations/verilator.json) and [186 Icarus-path failures](verification/limitations/icarus.json); a [focused modport-import recheck](verification/repros/modport_import_icarus.json) retains 3 more Icarus failures, and a [focused interface recheck](verification/repros/interface_coverage_icarus.json) 20 more. These include failures in Veryl before any simulator starts. The original [ten conformance exclusions](MISMATCH_REVIEW.md) remain separate. Verilator's 110 four-state cases, including the zero-divisor and missing-return cases, report `unsupported`.

## State modes

Two-state zero division retains the Verilator-compatible zero expectation. Icarus executes the emitted `logic` ports with four-state arithmetic and returns X; this is a model mismatch, not an Icarus specification violation. The adapter continues to reject unknown reads in a two-state fixture. The four-state companion explicitly checks that division and remainder by known zero return all X (IEEE 1800-2023 11.4.3), including positive/negative dividends and 0 / 0.

Celox now produces all X for known-zero divisors in four-state mode in the
native, Cranelift, Wasm, and interpreter backends. The four affected ignores
have been removed. The [original failure observations](verification/repros/four_state_zero_divisor.json)
are retained as pre-fix evidence. The shared case also checks signed/unsigned
8-, 64-, 65-, and 128-bit operations, constant zero divisors, nonzero high words,
and recovery from zero divisors. Celox's backend matrix additionally covers
clocked assignments and both state modes. [Post-fix observations](verification/repros/four_state_zero_divisor_fixed.json)
retain the commands, coverage, and the resolved code-generation failure below.

The expanded mixed-width circuit exposed an x86 SIMD lifetime error at the
register allocator's late block splits. SIMD selection and scheduling now
respect those boundaries; the original mixed-width circuit remains enabled
as regression coverage.

## Reviewed groups

Categories describe the observed blocker. A compilation rejection is not automatically proof that the source is legal or that the external simulator is wrong. Multiple blockers can exist in a fixture; a group records the first retained failure. Fixing Veryl emission may expose a different simulator limitation.

| Group | Stage | Verilator | Icarus |
| --- | --- | ---: | ---: |
| [icarus_array_codegen](#icarus-array-codegen) | compile | 0 | 2 |
| [icarus_array_input](#icarus-array-input) | compile | 0 | 1 |
| [icarus_array_slices](#icarus-array-slices) | compile | 0 | 2 |
| [icarus_array_types](#icarus-array-types) | compile | 0 | 1 |
| [icarus_assignment_patterns](#icarus-assignment-patterns) | compile | 0 | 27 |
| [icarus_case_break_crash](#icarus-case-break-crash) | execute | 0 | 1 |
| [icarus_function_outputs](#icarus-function-outputs) | compile | 0 | 48 |
| [icarus_interfaces](#icarus-interfaces) | compile | 0 | 25 |
| [icarus_modport_functions](#icarus-modport-functions) | compile | 0 | 3 |
| [icarus_instance_array_unpacked_port](#icarus-instance-array-unpacked-port) | compile | 0 | 1 |
| [icarus_package_types](#icarus-package-types) | compile | 0 | 6 |
| [icarus_sparse_memory_timeout](#icarus-sparse-memory-timeout) | compile | 0 | 1 |
| [icarus_type_queries](#icarus-type-queries) | compile | 0 | 2 |
| [icarus_unpacked_subroutines](#icarus-unpacked-subroutines) | compile | 0 | 20 |
| [sv_array_argument_conversion](#sv-array-argument-conversion) | compile | 6 | 0 |
| [sv_enum_conversion](#sv-enum-conversion) | compile | 1 | 1 |
| [sv_mixed_assignment_patterns](#sv-mixed-assignment-patterns) | compile | 6 | 6 |
| [sv_mux_port_shape](#sv-mux-port-shape) | compile | 2 | 0 |
| [sv_type_cast_syntax](#sv-type-cast-syntax) | compile | 1 | 0 |
| [verilator_variable_wildcard](#verilator-variable-wildcard) | compile | 1 | 0 |
| [veryl_ff_effects](#veryl-ff-effects) | emission | 47 | 52 |
| [verilator_inout_dfg_crash](#verilator-inout-dfg-crash) | compile | 2 | 0 |
| [icarus_function_inout](#icarus-function-inout) | compile | 0 | 2 |
| [veryl_negative_for_bounds](#veryl-negative-for-bounds) | emission | 2 | 2 |
| [veryl_runtime_system_calls](#veryl-runtime-system-calls) | emission | 4 | 4 |
| [veryl_native_clock_components](#veryl-native-clock-components) | emission | 10 | 10 |
| [icarus_two_state_zero_division](#icarus-two-state-zero-division) | execute | 0 | 1 |

## Maintenance

Keep the manifest limited to reviewed case IDs with a reason and retained evidence. Do not generate a new allowlist from every failing result. For an excluded case, run a focused check, inspect the full compiler/runtime log and emitted SV, then remove only the exclusion that has been resolved. The shared case does not acquire an ignore.

```sh
cargo run -p celox-test-suite --features verilator --bin verify-verilator -- \
  --include-ignored --filter array_literal::test_array_literal_default_comb_assignment --jobs 1
cargo run -p celox-test-suite --features icarus --bin verify-icarus -- \
  --include-ignored --filter case_switch::test_case_break_inside_comb_function_for --jobs 1
```

The known sparse-memory compilation timeout is excluded only for that Icarus case. Missing executables, timeouts on other cases, and new diagnostics on enabled cases remain failures. Default ignored rows have no simulation verdict; the before-exclusion reports preserve their actual emission/compile/runtime statuses.

## icarus-array-codegen

Icarus 13.0 fails code generation with cannot evaluate VEC4 expression (26) for these one-element array literal assignments.

Category: `simulator_internal_error`. Observed stage: `compile`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: icarus 2. See the manifest for exact IDs.

## icarus-array-input

Icarus 13.0 requires an array index on data_arr and fails elaboration of the mux input port. Verilator also reports a port-shape problem on this fixture; no conformance verdict is assigned.

Category: `simulator_compile_limitation`. Observed stage: `compile`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: icarus 1. See the manifest for exact IDs.

## icarus-array-slices

Icarus 13.0 explicitly reports that array slices are not supported for continuous assignment at these instance ports.

Category: `simulator_unsupported`. Observed stage: `compile`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: icarus 2. See the manifest for exact IDs.

## icarus-array-types

Icarus 13.0 rejects the emitted unpacked-array context types for rob_addr/rob_data/rob_f3/rob_fwd. The corresponding Verilator run passes.

Category: `simulator_compile_limitation`. Observed stage: `compile`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: icarus 1. See the manifest for exact IDs.

## icarus-assignment-patterns

Icarus 13.0 rejects the emitted keyed default/struct assignment-pattern syntax. These same fixtures pass Verilator; that agreement is evidence of a tool limitation, not by itself a conformance verdict.

Category: `simulator_compile_limitation`. Observed stage: `compile`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: icarus 27. See the manifest for exact IDs.

## icarus-case-break-crash

Icarus 13.0 vvp aborts in vthread_s::cleanup with stack_vec4_.empty() while running a function for-loop/case-break fixture.

Category: `simulator_internal_error`. Observed stage: `execute`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: icarus 1. See the manifest for exact IDs.

## icarus-function-outputs

Icarus 13.0 rejects output arguments on these functions (function port is not an input port). These fixtures cannot reach simulation.

Category: `simulator_unsupported`. Observed stage: `compile`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: icarus 48. See the manifest for exact IDs.

## icarus-interfaces

Icarus 13.0 rejects the interface/modport port declaration syntax in these designs. Some fixtures may have additional emission issues; this records the first observed blocker.

Category: `simulator_compile_limitation`. Observed stage: `compile`. Versions: Veryl 0.21.0 and 0.22.0; Verilator 5.052 / Icarus 13.0.

Affected cases: icarus 25. See the manifest for exact IDs. The 20 added `interface` cases were observed in a [focused recheck](verification/repros/interface_coverage_icarus.json); the corresponding Verilator runs pass, except the four-state case, which Verilator reports as unsupported. The two added interface cases without modport ports (`test_interface_member_access_in_comb_and_ff`, `test_proto_interface_generic_module`) pass on Icarus.

## icarus-modport-functions

Icarus 13.0 reports `sorry: modport task/function ports are not yet supported` for the emitted modport `import` declarations; the interface/modport port declarations are also rejected. The corresponding Verilator runs pass.

Category: `simulator_unsupported`. Observed stage: `compile`. Versions: Veryl 0.22.0; Verilator 5.052 / Icarus 13.0.

Affected cases: icarus 3. See the manifest and the [focused recheck](verification/repros/modport_import_icarus.json).

## icarus-instance-array-unpacked-port

Icarus 13.0 does not distribute an unpacked array connection over the elements of an instance array (IEEE 1800-2023 23.3.3.5) and reports that uwire y has two drivers. The corresponding Verilator run passes.

Category: `simulator_compile_limitation`. Observed stage: `compile`. Versions: Veryl 0.22.0; Verilator 5.052 / Icarus 13.0.

Affected cases: icarus 1. See the manifest for exact IDs.

## icarus-package-types

Icarus 13.0 rejects package-qualified types in these emitted module port declarations. The corresponding Verilator runs pass.

Category: `simulator_compile_limitation`. Observed stage: `compile`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: icarus 6. See the manifest for exact IDs.

## icarus-sparse-memory-timeout

The million-element sparse-memory fixture exceeds the retained 120-second Icarus compilation budget (exit 124). This is a case-specific resource exclusion, not a blanket allowance for timeouts.

Category: `resource_limit`. Observed stage: `compile`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: icarus 1. See the manifest for exact IDs.

## icarus-type-queries

Icarus 13.0 rejects type-name operands of $size and reports an elaboration internal error. The corresponding Verilator runs pass.

Category: `simulator_compile_limitation`. Observed stage: `compile`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: icarus 2. See the manifest for exact IDs.

## icarus-unpacked-subroutines

Icarus 13.0 explicitly reports that subroutine ports with unpacked dimensions are not supported.

Category: `simulator_unsupported`. Observed stage: `compile`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: icarus 20. See the manifest for exact IDs.

## sv-array-argument-conversion

Veryl forwards unpacked arrays with different element widths to function formals without elementwise conversion. Verilator rejects EXTEND/EXTENDS on these unpacked-array arguments.

Category: `sv_emission_issue`. Observed stage: `compile`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: verilator 6. See the manifest for exact IDs.

## sv-enum-conversion

Veryl emits assignment of a logic vector to an enum without an explicit enum cast. Both SV compilers reject this connection; their rejection is not treated as a simulator conformance bug.

Category: `sv_emission_issue`. Observed stage: `compile`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: verilator 1, icarus 1. See the manifest for exact IDs.

## sv-mixed-assignment-patterns

The emitted assignment pattern mixes positional/replicated entries with keyed default entries, or leaves an unkeyed entry after default. Both parsers reject this emitted syntax; the fixture expectations have not been validated.

Category: `sv_emission_issue`. Observed stage: `compile`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: verilator 6, icarus 6. See the manifest for exact IDs.

## sv-mux-port-shape

Verilator rejects the emitted standard-library mux/demux connection because its port and actual disagree on packed versus unpacked array shape. The smoke fixture remains unvalidated.

Category: `sv_emission_issue`. Observed stage: `compile`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: verilator 2. See the manifest for exact IDs.

## sv-type-cast-syntax

Veryl emits shortint unsigned'(1) for the generic u16 cast; Verilator rejects the emitted type-cast syntax. This is not a numerical mismatch.

Category: `sv_emission_issue`. Observed stage: `compile`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: verilator 1. See the manifest for exact IDs.

## verilator-variable-wildcard

Verilator 5.052 explicitly reports Unsupported for a nonconstant four-state RHS of ==? or !=?. The two-state suite mode does not change the emitted logic port declarations.

Category: `simulator_unsupported`. Observed stage: `compile`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: verilator 1. See the manifest for exact IDs.

## veryl-ff-effects

Veryl 0.21.0 rejects function output or non-local effects in always_ff. These fixtures use the Celox extension; strict SV emission stops before either simulator runs.

Category: `veryl_extension`. Observed stage: `emission`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: verilator 47, icarus 52. See the manifest for exact IDs.

## Function inout recheck on develop

Veryl `d1f7025898b90dc5a8200e0b619b4b8f7bda357a` supports function
`inout logic` arguments. The old `inout tri logic` fixtures now receive
`InvalidModifier::NetInFunction`, rather than the historical unreachable-code
panic. The old observations remain in `verification/limitations/*.json` as
historical evidence; `veryl_inout_panic` is no longer an active exclusion.

Both shared fixtures now omit `tri`. The clocked fixture computes its next
state with the inout function in `always_comb`, then explicitly commits that
state in `always_ff`. This retains pre-clock state and sampled/returned-value
assertions without requiring an effectful function call inside `always_ff`.
The case ID is retained for report continuity. A separate Celox test requires
`SideEffectFunctionCallInAlwaysFf` for direct register copyout in `always_ff`.

IEEE 1800-2023 13.5.2 distinguishes inout copy-in/copy-out from reference
arguments: the actual is copied in on entry and updated on return. The comb
fixture checks aliased input sampling before that copyout.

The two positive cases run on Celox's native, Cranelift, Wasm, and interpreter
backends, and on the Veryl reference simulator, which passes both on Veryl
0.22.0; the clocked case's earlier failure there (`state=0`, expected `7`) no
longer reproduces. Celox's SV frontend still rejects function inout arguments.
[Backend observations](verification/repros/inout_backends.json) record the
earlier observations separately from the resolved analyzer panic.

### verilator-inout-dfg-crash

Verilator 5.052 fails compiling both emitted functions with an internal
`V3DfgSynthesize.cpp: Non-ReadOnly reference` error. Veryl analysis and SV
emission succeed. Category: `simulator_crash`; stage: `compile`; affected cases:
Verilator 2, Icarus 0. [Forced recheck](verification/repros/inout_verilator.json).

### icarus-function-inout

Icarus 13.0 rejects both emitted functions because their arguments include
inout ports (`Function arguments must be input ports`). Veryl analysis and SV
emission succeed. Category: `simulator_unsupported`; stage: `compile`; affected
cases: Verilator 0, Icarus 2. [Forced recheck](verification/repros/inout_icarus.json).

## veryl-negative-for-bounds

Veryl 0.21.0 rejects negative bounds in elaborated for loops (InvalidForRange::NegativeBound). This is a frontend restriction, not an external simulator mismatch.

Category: `veryl_restriction`. Observed stage: `emission`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: verilator 2, icarus 2. See the manifest for exact IDs.

## veryl-runtime-system-calls

Veryl 0.21.0 requires an evaluable argument for these direct $clog2/$onehot calls (UnevaluableValue). Runtime operands prevent emission.

Category: `veryl_restriction`. Observed stage: `emission`. Versions: Veryl 0.21.0; Verilator 5.052 / Icarus 13.0.

Affected cases: verilator 4, icarus 4. See the manifest for exact IDs.

## icarus-two-state-zero-division

This two-state fixture follows Verilator and expects zero on division by zero. Icarus evaluates the emitted logic ports in four-state SV and correctly produces X, which the two-state adapter refuses to discard. This is a state-model mismatch, not an Icarus SV conformance bug. The four-state companion requires X.

Category: `state_model_difference`. Observed stage: `execute`. Versions: Veryl 0.21.0; Icarus 13.0.

Affected cases: icarus 1. See the manifest for exact IDs.

## veryl-native-clock-components

The ten `concurrent_initial` cases exercise native `$tb::clock_gen` and
`$tb::reset_gen` methods. The shared SV adapter does not translate those
components. Both external verification commands stop in Veryl 0.22.0 emission
with `internal error: entered unreachable code`, before producing SV or running
Verilator/Icarus. This is an adapter/emitter limitation, not a simulation verdict.
The [Verilator-path report](verification/repros/concurrent_initial_verilator.json)
and [Icarus-path report](verification/repros/concurrent_initial_icarus.json)
retain all nine observations each. Reproduce with `--include-ignored --filter
concurrent_initial` on either verification binary. The added `gated_drive` case
was separately attempted through [Verilator](verification/repros/concurrent_initial_gated_drive_verilator.json)
and [Icarus](verification/repros/concurrent_initial_gated_drive_icarus.json), with the same emission failure.

Six of the Veryl fixtures are also run by
`cargo test -p celox-bench --test veryl_heliodor
shared_concurrent_initial_fixtures_match_veryl`, using Veryl 0.22.0's
AOT-C runner with synchronous and asynchronous compilation. Celox's four execution
backends run all ten fixtures without exclusions. The legacy Veryl/SV differential harness exclusions remain
because those adapters do not expose native testbench execution.

The `mixed_edges`, `reset_between_edges`, and `reset_only_clock` cases are not included in the
six-fixture native-runner parity test. Their assertions remain enabled on all
four Celox backends. The [timing audit](verification/repros/concurrent_initial_timing.md)
records the Veryl 0.22.0 scheduler's intended concurrency model, the conflicting
published multi-clock description, and the two observed timing discrepancies.
In particular, an observation before the inverted clock's falling edge rules
out simultaneous-edge ordering as the explanation for `mixed_edges`.

Both [minimal SV timing fixtures](verification/repros/concurrent_initial_timing.json)
pass Icarus and Verilator. They are hand-written corroboration, not a successful
translation of the full Veryl fixtures. IEEE NBA rules alone do not establish
the Veryl native testbench's contract.

The `reset_only_clock` regression covers a configured period with no `next()`
call for that generator, including differently parameterized child instances.
Veryl 0.22.0 also derives reset periods from `ClockNext` statements and falls back
to period 2 for this case. The [focused observation](verification/repros/reset_only_clock.json)
records the native-runner result; the case stays enabled on all Celox backends.

## SystemVerilog suite

The scalar class-constraint cases are rejected by Icarus 13.0 because constraint
blocks are unsupported. Verilator 5.052 passes the scalar modes and mixed-width
inheritance cases, but calls `post_randomize` even when ordinary `randomize`
returns failure. IEEE 1800-2023 18.6.3 requires skipping that hook. The focused
`class::constrained_randomize_hooks` assertion stays enabled in Celox and is
excluded only for Verilator. [Recorded diagnostics](verification/repros/sv_scalar_constraints.json)
retain both tool limitations; reproduce with `--include-ignored --filter
class::constrained_randomize`.


Verilator 5.052 rejects a string variable or string method expression as the
`$sscanf` format, requiring a literal instead. IEEE 1800-2023 21.3.4.3 permits
string expressions here. Only `scan::sscanf_string_format_expression` is
excluded for Verilator; string sources with literal formats remain enabled.
The [direct lint observation](verification/sv/limitations/scan-string-format-verilator.json)
retains the diagnostic against the unchanged shared source. Icarus 13.0
compiles the dynamic-format case but crashes in `vvp`; a reduced source using
only a format variable also crashes. This same case is excluded for Icarus,
with the [runtime observation and reduced source](verification/sv/limitations/scan-string-format-icarus.json)
retained separately. The literal-format case remains enabled for both tools.

Named unpacked array parameter forwarding is checked against IEEE 1800-2023
6.20.2 and 7.6. Verilator 5.052 passes the whole-array forwarding case, but
reverses elements across opposite declaration directions and rejects a constant
subarray argument. Slang 12.0 accepts all four cases and confirms their parameter
values. Icarus 13.0 explicitly reports unpacked array parameters as unsupported.
Only these exact tool/case combinations are excluded; Celox runs every assertion.
The focused [Verilator](verification/repros/named_array_parameters_verilator.json),
[Icarus](verification/repros/named_array_parameters_icarus.json), and
[Slang](verification/repros/named_array_parameters_slang.json) observations retain
the failures and independent elaborated values.

Static function lifetime cases expose resets of the implicit result in Verilator
5.052 and Icarus 13.0, and of an output-only formal in Verilator. The expected
retention follows IEEE 1800-2023 6.21, 13.4.1, 13.4.2 and 13.5. The
[adapter-free source](verification/repros/sv_static_function_lifetimes.sv) and
[focused observations](verification/repros/sv_static_function_lifetimes.json)
record these differences. Icarus also rejects explicit static locals in automatic
functions and output function arguments. Only the affected tool/case pairs are
excluded; their original assertions remain available through `--include-ignored`.

Static task locals are shared by every call, also calls that overlap in time
(IEEE 1800-2023 6.21, 13.3.1). Icarus 13.0 rejects the explicit static locals
of automatic tasks, as it does in functions, together with the class and the
package-scoped call of the same case (`sv_icarus_explicit_static_task_local`, see
the [observations](verification/repros/sv_static_task_declared_locals_icarus.json)).
xezim 0.11.3 gives each call its own copy of an implicitly static local of a
static task while an explicit `static` one is shared
(`sv_static_task_implicit_local` in the xezim review, see the
[probe](verification/repros/sv_static_task_implicit_local_xezim.json)).

Handles declared with a class-scoped typedef of a registry specialization
(`typedef Registry #(C, "c") type_id;`, as `uvm_object_utils` declares it) and
string class parameters passed on by name are checked against IEEE 1800-2023
8.25. Icarus 13.0 does not parse parameterized classes or pure virtual methods
and rejects those cases at compile time. xezim 0.11.3 gives specializations that
typedefs of different classes name the value parameters of one of them
(`sv_class_typedef_specialization_values`, see the
[probe](verification/repros/sv_class_typedef_specialization_values_xezim.json)),
and gives `Name #(S)` inside a class the default of `S` instead of its value
(`sv_class_parameter_passed_by_name`, see the
[probe](verification/repros/sv_class_parameter_passed_by_name_xezim.json)).
Class scopes that are themselves specialized or qualified, `C #(byte)::type_id`
and `p::C::type_id`, are checked against 8.23 and 8.25.1; xezim 0.11.3 reads
static properties through such a typedef with unknown bits
(`sv_class_scoped_typedef_static_properties`, see the
[probe](verification/repros/sv_class_scoped_typedef_static_properties_xezim.json)).

`$cast` to an enumerated type as a task, as a function in an expression, under
`void'`, into a local of a class method and into a class property, and its
rejection of a source with unknown bits, are checked against IEEE 1800-2023
6.24.2. Verilator 5.052 rejects a `$cast` to an enumeration of `int` base at
compile time (ENUMVALUE, "Implicit conversion to enum"), although 6.24.2 uses
that cast as its example, and does not run the four-state case. Icarus 13.0 does
not implement `$cast`. xezim 0.11.3, in a module instantiated below the top,
accepts a value that is no member of the type in a `$cast` inside a function
(`sv_enum_casts_in_instance_functions`, see the
[probe](verification/repros/sv_enum_casts_in_instance_functions_xezim.json)).
The source's whole value at its self-determined width is checked, not the value
narrowed or widened to the base type, and a class handle source is not cast
compatible (6.22.4); an unbased unsized `'1` is one bit (5.7.1), and a cast
`int'(1)` has its target type. Verilator 5.052 rejects `$cast` of a class
handle to an enumerated type as unsupported, and of a context-determined source
such as `a + b` with ENUMVALUE. xezim 0.11.3 assigns 255 for `'1` to an 8-bit
enumeration (`sv_enum_casts_of_fill_literals`, see the
[probe](verification/repros/sv_enum_casts_of_fill_literals_xezim.json)).
Constant sources (enum members, package and class-scoped constants,
parameters, genvars and a class parameter typed by a type parameter) have their
declared types; Verilator 5.052 passes that case, Icarus 13.0 does not parse
it, and xezim 0.11.3 does not parse the class parameter
(`sv_class_value_parameters_of_type_parameters`, see the
[probe](verification/repros/sv_class_value_parameters_of_type_parameters_xezim.json)).
An equality of arrays with unknown element bits is x and so no member;
xezim 0.11.3 gives 0 (`sv_container_equality_unknown_elements`, see the
[probe](verification/repros/sv_container_equality_unknown_elements_xezim.json)). xezim
0.11.3 rejects a negative member's value given in a wider signed type
(`sv_enum_casts_of_wider_signed_values`, see the
[probe](verification/repros/sv_enum_casts_of_wider_signed_values_xezim.json))
and assigns the representation of a class handle, `null` or a virtual interface
(`sv_enum_casts_of_class_handles`, see the
[probe](verification/repros/sv_enum_casts_of_class_handles_xezim.json)).
A `$cast` evaluates its destination once whether or not it assigns it, a
receiver called without parentheses and an index included (6.24.2, 8.16).
Verilator 5.052 skips the destination of a failing cast; xezim 0.11.3 assigns a
non-member and evaluates such a destination the wrong number of times
(`sv_casts_through_method_results`, see the
[probe](verification/repros/sv_casts_through_method_results_xezim.json)).
An enumerated type may have a base wider than 64 bits (6.19); its members up
to 128 bits keep their whole values through `$cast`, the enumeration methods
and randomization. Verilator 5.052 rejects the methods of such a type as
unsupported, Icarus 13.0 does not parse the case, and xezim 0.11.3 loses the
member bits above bit 63 (`sv_wide_enum_domains`, see the
[probe](verification/repros/sv_wide_enum_domains_xezim.json)).
A return statement's value is received by the result as an assignment to it
would be (13.4.1), so its assignment patterns take their shape from the
declared result type (10.9), and a virtual interface it returns must be of the
result's interface (25.9). Icarus 13.0 does not parse the unpacked structures
of the pattern case or virtual interface results. xezim 0.11.3 drops pattern
elements of a fixed array and of a queue of structures
(`sv_return_pattern_shapes`, see the
[probe](verification/repros/sv_return_pattern_shapes_xezim.json)), and accepts
a result of another interface (`sv_vif-X1`).
The operands of a conditional received by a container take the container as
their target (10.8), so either may be an assignment pattern, and the condition
selects the one evaluated, whatever the type of the condition (11.4.11). A
container receives any value of a compatible container type, whatever kind of
expression gives it (7.6): a cast, a call, a popped element or a slice.
Verilator 5.052 rejects the static cast of a dynamic array to a queue as
unsupported, Icarus 13.0 does not parse the cases, and xezim 0.11.3 gives the
container a single element (`sv_container_expression_values`, see the
[probe](verification/repros/sv_container_expression_values_xezim.json)).
A container assigned to one whose elements are bounded queues assigns each
element to its queue, which keeps the elements up to its bound (7.6, 7.10.5),
at every level of nesting, on every path that makes a container value from
another: assignments, returns, input arguments, `new[]` sources, concatenation
items, associative defaults and pattern elements. An output argument is copied
out as it is, so Celox requires the actual's queues to have the formal's
bounds at every level. Verilator 5.052 generates C++ for it that does not
compile, so the case is excluded for it; Icarus 13.0 does not support queues
of queues, and xezim 0.11.3 drops elements below the bound
(`sv_nested_bounded_queues`; the source and the observed failures are in
[`sv_nested_bounded_queues.json`](verification/repros/sv_nested_bounded_queues.json)).
An associative array pattern gives each key its value, a later key replacing
an earlier one, and the other keys the default (10.9.1); a key with X or Z
bits names no entry (7.8.6). A conditional whose condition is ambiguous
evaluates both container operands and gives equal ones, the element-wise
combination of arrays of as many elements other than associative ones, or an
empty container (11.4.11, Table 7-1); each operand is first converted to the
receiving container, a queue bound included, and a container formal receives
a conditional actual the same way. A conditional without a receiver, such as
an operand of a comparison, has the type of its operands, and inner
containers compare and merge by their elements (7.6, 11.4.5). The four cases
are four-state, which Verilator 5.052 does not run. Icarus 13.0 does not parse
the first three and rejects the queues of queues of the fourth. xezim 0.11.3
(0.11.4 for the fourth case)
keeps the target's entries when it assigns a function's associative array
result (`sv_associative_function_results`, see the
[probe](verification/repros/sv_associative_function_results_xezim.json)), and
gives its conditionals of queues one element, or none when they are
ambiguous or passed to a container formal, and compares untargeted
conditionals and queues of queues wrongly (`sv_container_expression_values`).

The new `$dist_uniform` seed-width case is excluded for Verilator 5.052 and
Icarus 13.0. Verilator generates an invalid C++ reference binding for converted
seed arguments; Icarus rejects the `shortint` seed at startup. IEEE 1800-2023
20.14.2 permits an integral seed variable. The unchanged case passes Celox's
backends; the source and observed failures are retained in
[`sv_dist_uniform_seed_width.json`](verification/repros/sv_dist_uniform_seed_width.json).

`class::static_initializers_run_once_before_time_zero` initializes static
locals of class methods and tasks, a static property and a package variable
with constructor and function calls, which run once before any procedure
starts (IEEE 1800-2023 6.8, 6.21). Celox, Verilator 5.052 and xezim 0.11.3 pass
it. Icarus 13.0 does not compile it: it reports "Overriding the default
variable lifetime is not yet supported" for the `static` locals of the methods
and the `automatic` locals of the `initial` block. This is an executed compile
failure.

Verilator 5.052 executes `always @*` once at time zero in
`latch::classic_star_declaration_startup`, before any sensitivity input changes.
Static declarations initialize before procedures start (IEEE 1800-2023 6.8),
while `always @*` waits for an input change (9.2.2.2.2).
The [adapter-free reproduction](verification/repros/wildcard_declaration_startup.sv)
fails the same assertion in Verilator and passes in Icarus 13.0.
The [retained observation](verification/repros/wildcard_declaration_startup_verilator.json)
records this failure; `--include-ignored` retains its assertions.
The same startup disagreement affects the complete body in
`latch::star_complete_declaration_startup`; its [exact source](verification/repros/star_complete_declaration_startup.sv)
and [standalone comparison](verification/repros/wildcard_task_sensitivity_verilator.json)
show Verilator failing the startup assertion and Icarus completing it.

Verilator 5.052 also executes an `always` with an edgeless variable event list
at time zero, in `timing::explicit_list_of_every_read_waits_for_a_change` and
`timing::list_with_an_extra_signal_wakes_on_it`. Its event control waits for a
value change (IEEE 1800-2023 9.4.2), and declaration initializers precede it
(6.8). The [adapter-free reproduction](verification/repros/event_list_declaration_startup.sv)
fails its startup assertion in Verilator and passes in Icarus 13.0, which also
passes the unchanged shared assertions. The [retained observation](verification/repros/event_list_declaration_startup_verilator.json)
records both failures; `--include-ignored` retains their assertions.

Verilator 5.052 keeps only the last of the nonblocking updates that an inner
loop issues to overlapping part-selects at run-time positions when an outer loop
delays between iterations, in
`timing::process_nonblocking_assignments_at_run_time_positions`, and writes a
nonblocking update of `q[8]` of `logic [7:0] q` into bit 0, in
`timing::process_nonblocking_assignments_outside_their_target`. Each
nonblocking assignment is its own update in issue order (IEEE 1800-2023 10.4.2),
and bits outside the target are not written (11.5.1, 7.4.6). The
[adapter-free reproduction](verification/repros/process_nba_positions.sv) fails
both checks in Verilator and passes in Icarus 13.0, which also passes the
unchanged shared assertions. The [retained observation](verification/repros/process_nba_positions_verilator.json)
records both failures; `--include-ignored` retains their assertions.

Verilator 5.052 schedules an `always @*` that calls a timed task differently
from its event control in `timing::always_star_timed_task_calls_run_as_processes`:
the call for `a = 5` at 3 ns writes `y` at 6 ns instead of 5 ns, and in
`timing::always_star_timed_task_calls_assign_nonblocking` a nonblocking update
after the task's 1 ns delay lands at 2 ns instead of 3 ns. A standalone
probe also shows it rerunning the call for a change made while the task was
suspended and for variables only the task body reads. IEEE 1800-2023 9.4.2.2
makes the implicit event list the variables the statement reads, and 9.4.2
waits only for changes after the event control is reached. Icarus 13.0 passes
the unchanged shared assertions.

IEEE 1800-2023 9.4.2.2 defines the event list of an `always @*` by the
identifiers that appear in its statement, so a branch that constant folding
removes still contributes, and Celox's combinational and process `always @*`
count it, with the reads of the defaults of omitted arguments. Icarus 13.0
leaves the folded branch out in
`timing::always_star_timed_task_calls_wait_on_folded_branch_reads`. Verilator
5.052 leaves out both the folded branch and the default of a nested call in
`timing::always_star_timed_task_calls_wait_on_nested_call_defaults`, and runs
the process at time zero; Icarus passes the nested-default case.

Icarus 13.0 reports a syntax error for an unparenthesized package-scoped delay
value (`#delays::D;`) in `timing::package_scoped_delay_values_wait_their_value`;
IEEE 1800-2023 A.6.5 permits a `ps_identifier` as a `delay_value`. Verilator
passes the case.

Verilator 5.052 repeats activation of the self-reading latch in
`latch::guarded_activation`, producing 3 where one `seed`/`en` change should
produce 1. The [adapter-free reproduction](verification/repros/latch_activation.sv)
produces 2 in Verilator and 1 in Icarus 13.0; Icarus also passes the unchanged
shared assertions. IEEE 1800-2023 9.2.2.2.1 excludes written expressions from
implicit sensitivity. The [retained observation](verification/repros/latch_activation_verilator.json)
records both executions. This exact Verilator case is excluded, with its
original assertions available through `--include-ignored`.

The two pulse regressions `latch::same_activation_change_return` and
`latch::hierarchy_same_activation_change_return` also fail to settle in
Verilator 5.052, before reaching their timed assertions. Their unchanged
[standalone sources](verification/repros/latch_change_return.sv) and
[hierarchical variant](verification/repros/latch_hierarchy_change_return.sv)
complete in Icarus 13.0. An `always_latch` excludes its written expressions
from sensitivity (IEEE 1800-2023 9.2.2.3, 9.2.2.2.1); an `@*` procedure does
not wait on events while executing its body (9.2.2.1, 9.4.2.2). Their own
blocking writes therefore cannot cause endless reactivation. The
[focused retained failures](verification/repros/latch_change_return_verilator.json)
record both adapter and standalone nonconvergence. Only these two additional
Verilator cases are excluded; their original assertions remain available with
`--include-ignored`.

Verilator 5.052 also wakes the task-calling `always_comb`/`always_latch`
procedures in `latch::task_call_sensitivity` when only task-body globals change.
IEEE 1800-2023 9.2.2.2.1 adds task argument expressions, but excludes task
contents, from implicit sensitivity; 9.2.2.3 applies the same rule to
`always_latch`. Icarus 13.0 passes the [unchanged shared source](verification/repros/task_call_sensitivity.sv),
including its positive check that changing the argument does wake the procedures.
The [standalone comparison](verification/repros/wildcard_task_sensitivity_verilator.json)
records both executions. Only this Verilator case is excluded for this reason.

The nonblocking latch cases `latch::nonblocking_latch_partial_sensitivity` and
`latch::nonblocking_latch_function_writes` fail to converge in Verilator 5.052
before their timed assertions. Icarus 13.0 rejects the first because it cannot
form the partial-select sensitivity, and the second because it rejects NBA
assignments in functions. The [standalone observations](verification/repros/nonblocking_latch_sensitivity.json)
retain both tools' diagnostics and the original sources. IEEE 1800-2023
9.2.2.3 applies the written-expression exclusions of 9.2.2.2.1 to these latches;
10.4.2 defines the delayed updates, and 13.4 permits these function statements
that update module variables. Only these two cases are excluded for each tool;
their assertions remain unchanged and available with `--include-ignored`.

The packed-structure array case `packed_structs::packed_struct_array_dynamic_members`
passes its valid-index checks but Verilator 5.052 writes element 0 when the NBA
destination index is 4 for an array declared `[3:0]`. Icarus 13.0 rejects that
case and `packed_structs::packed_struct_array_unknown_indices` during compilation,
requiring a constant index and aborting in `collapse_array_indices`. The
[standalone observations](verification/repros/packed_struct_array_selection.json)
retain these failures. IEEE 1800-2023 7.4.6 permits variable element indices and
gives the out-of-range write no storage; 10.4.2 preserves the NBA destination.
Only the listed tool/case pairs are excluded. The constant-index ascending case
passes both tools, and Celox passes all original assertions.

The SystemVerilog suite's exclusions are listed in [`verification/sv/limitations.json`](verification/sv/limitations.json), with the failures observed before them in [`verification/sv/limitations/`](verification/sv/limitations). A case is excluded for a tool only when the expected value follows IEEE 1800 and the tool either cannot run the design or disagrees with the standard; where the two tools disagree with each other, the entry says so. A case tagged with an expectation stronger than SV (see the [tag table](README.md)) may also be excluded for a tool whose state model cannot produce it.

The interface-array connection cases cover packed distribution, unpacked
connections and array ports, and multidimensional instance arrays (IEEE
1800-2023 23.3.3.5). Verilator 5.052 passes the three one-dimensional cases,
but counts only the inner instance dimension when validating the packed
connection width of a 2x2 array. Icarus 13.0 passes the packed case; it rejects
unpacked actuals, aborts on interface array ports, and explicitly rejects
multidimensional instance arrays. The exact case exclusions retain the
[Verilator diagnostics](verification/repros/sv_interface_array_connections_verilator.json)
and [Icarus diagnostics](verification/repros/sv_interface_array_connections_icarus.json).
Celox runs all four unchanged cases on every backend.

The `indexed_select::constant_part_select_indices_of_concatenations` case also
uses these standard concatenation and replication selections as array indices
(IEEE 1800-2023 11.4.12). Icarus 13.0 rejects them with syntax errors before
simulation; its exact diagnostic is retained in
[`verification/sv/limitations/icarus.json`](verification/sv/limitations/icarus.json).
Verilator 5.052 passes the case on its unchanged stimulus and assertions.

The four-state `indexed_select::constant_parameter_initializers_preserve_unknown_indices`
case is also covered by the existing Icarus packed-array-parameter limitation.
Its [focused pre-exclusion diagnostic](verification/repros/sv_parameter_unknown_indices_icarus.json)
records both rejected packed declarations. Verilator cannot validate the case's
four-state expectations; the assertions remain enabled on all Celox variants.

| Group | Stage | Tool | Cases | Reason |
| --- | --- | --- | ---: | --- |
| `sv_icarus_pattern_matching` | compile | icarus | 11 | Icarus 13.0 rejects the typedef of a tagged union with unpacked structure members and does not parse pattern matching (IEEE 1800-2023 7.3.2, 12.6). The [pre-exclusion result](verification/repros/sv_pattern_matching_icarus.json) is retained. |
| `sv_verilator_pattern_matching` | compile | verilator | 11 | Verilator 5.054 reports tagged unions, void tagged members, pattern variables and `&&&` expressions as unsupported (IEEE 1800-2023 7.3.2, 12.6). The [pre-exclusion result](verification/repros/sv_pattern_matching_verilator.json) is retained. |
| `sv_icarus_automatic_task_arrays` | execute | icarus | 1 | Icarus 13.0 shares an automatic task's unpacked local array across overlapping calls. IEEE 1800-2023 13.3.1–13.3.2 require separate storage for each activation. The [pre-exclusion result](verification/repros/sv_timed_task_arrays_icarus.json) retains the first call returning 31 instead of 11. The scalar activation case remains enabled for Icarus. |
| `sv_icarus_expression_event_sample` | execute | icarus | 1 | Icarus 13.0 wakes a process that writes an operand of an event expression and then waits on it (`a = 1; @(a ^ b);`). IEEE 1800-2023 9.4.2 synchronizes the statement with a value change of the expression, and the write came before the event control. Verilator 5.052 agrees with the expected value. The [pre-exclusion result](verification/repros/sv_expression_event_sample_icarus.json) is retained. |
| `sv_verilator_implicit_event_in_process` | compile | verilator | 1 | Verilator 5.052 rejects `@*` in an `initial forever` ("Unsupported: Event control with implicit sensitivity (@*) in this context"); IEEE 1800-2023 9.4.2.2 permits it in any procedural timing control. Icarus 13.0 passes the case. The [pre-exclusion diagnostic](verification/repros/sv_implicit_event_in_process_verilator.json) is retained. |
| `sv_icarus_genvar_dimensions` | execute | icarus | 1 | Icarus 13.0 returns 0 for `$dimensions` of a generated loop index's implicit integer localparam; IEEE 1800-2023 27.4 and 20.7 require one packed dimension. Celox and Verilator pass the unchanged assertions. The [standalone reproducer and pre-exclusion result](verification/repros/sv_genvar_dimensions.json) retain the observed disagreement. |
| `sv_icarus_constant_array_queries` | compile | icarus | 1 | Icarus 13.0 rejects array queries of variables in constant expressions and typedef operands; IEEE 1800-2023 20.7 permits them. Verilator passes. |
| `sv_icarus_runtime_array_queries` | execute | icarus | 1 | Icarus 13.0 aborts on a runtime dimension argument. A standalone reproducer also rejects an integer variable as the dimension. IEEE 1800-2023 20.7 permits querying fixed-size dimensions with runtime expressions. |
| `sv_icarus_immediate_cover_actions` | execute | icarus | 1 | Icarus 13.0 drops immediate cover pass statements even with `-gassertions`. IEEE 1800-2023 16.3 requires the action for a true condition. Verilator passes with the adapter's `--coverage-user` flag. |
| `sv_icarus_generate_binding` | compile | icarus | 4 | Icarus 13.0 cannot bind generate-scope parameters and signals that the block declares after their use ("Unable to bind"). Verilator passes these cases. |
| `sv_icarus_generate_forward_reference` | execute | icarus | 1 | Icarus 13.0 resolves a name used before its declaration in the same generate block to the enclosing scope. Verilator (which warns VARHIDDEN) and Celox resolve it to the block's own declaration. |
| `sv_icarus_generate_case_context` | execute | icarus | 1 | Icarus 13.0 compares a case-generate selector without the common width and signedness of the selector and all labels; IEEE 1800-2023 12.5 makes the comparison unsigned when any operand is unsigned. Verilator agrees with the expected value. |
| `sv_icarus_input_port_width` | execute | icarus | 1 | Icarus 13.0 evaluates an input port connection at its self-determined width before padding, losing the carry; IEEE 1800-2023 10.8 and 11.8.2 widen the operands to the port first. Verilator agrees with the expected value. |
| `sv_icarus_syntax` | compile | icarus | 12 | Icarus 13.0 rejects syntax used by these designs: selects of concatenations and replications (IEEE 1800-2023 A.8.4, primary), keyed and typed assignment patterns, packed-structure parameter declarations, and parameter type declarations in generate blocks. |
| `sv_icarus_packed_array_parameters` | compile | icarus | 5 | Icarus 13.0 reports that packed array parameters are not supported, or fails a cast size that depends on a type alias dimension. Verilator passes or reports these four-state cases as unsupported. |
| `sv_icarus_packed_parameter_unknown_indices` | compile | icarus | 1 | Icarus 13.0 rejects both packed parameter declarations before the X/Z-index regression executes (IEEE 1800-2023 11.5.1). The focused diagnostic is retained; Verilator cannot validate its four-state expectations. |
| `sv_icarus_unpacked_array_parameters` | compile | icarus | 13 | Icarus 13.0 reports that unpacked array parameters are not supported (IEEE 1800-2023 6.20.2) and rejects the typed assignment pattern of a struct parameter. Verilator passes the struct-parameter case; its internal error on the $isunbounded array query is recorded separately. |
| `sv_verilator_default_argument_scope` | execute | verilator | 1 | Verilator 5.052 binds the default b=a to the earlier formal a and returns 22 for f(.a(2)) when the enclosing module a is 5. IEEE 1800-2023 13.5.3 evaluates defaults in the scope containing the subroutine declaration, requiring 25. Celox passes all five backend variants. |
| `sv_verilator_typed_pattern_sign_extension` | execute | verilator | 1 | Verilator 5.052 zero-extends int'{default: 1} to a 64-bit parameter (0x00000000ffffffff). IEEE 1800-2023 10.9 gives the expression the self-determined int type, signed under 6.11.3; 6.20.2 requires assignment conversion to the parameter, giving 0xffffffffffffffff. The same Verilator probe sign-extends through an int variable or explicit int cast. |
| `sv_icarus_dynamic_argument_defaults` | compile | icarus | 1 | Icarus 13.0 requires function port defaults to be constant expressions and rejects a reference to a net or variable. IEEE 1800-2023 13.5.3 evaluates a used default in the enclosing declaration scope on each call; the shared case retains its dynamic module-signal default. |
| `sv_icarus_internal_error` | compile | icarus | 3 | Icarus 13.0 crashes on these designs: a segmentation fault while compiling, or a vvp assertion (vthread.cc of_DISABLE_FLOW) while running. Verilator passes these cases. |
| `sv_icarus_generate_function_scope` | execute | icarus | 1 | Icarus 13.0 evaluates a size query in a generate block with a function from another scope and reaches a $fatal in an active branch. Verilator agrees with the expected value. |
| `sv_icarus_unknown_generate_condition` | compile | icarus | 1 | Icarus 13.0 rejects a loop-generate condition with unknown bits; Verilator accepts it, and Celox treats an unknown condition as false, as for if-generate (IEEE 1800-2023 12.4, 27.5). |
| `sv_icarus_function_outputs` | compile | icarus | 10 | Icarus 13.0 rejects output, inout and ref function arguments (function port is not an input port). |
| `sv_icarus_instance_array_unpacked_port` | compile | icarus | 4 | Icarus 13.0 does not distribute an unpacked array connection over the elements of an instance array (IEEE 1800-2023 23.3.3.5) and reports multiple drivers. Verilator passes these cases. |
| `sv_icarus_instance_array_fill_literal` | compile | icarus | 1 | Icarus 13.0 accepts a one-bit '0 connected to a wider port of an instance array, which IEEE 1800-2023 23.3.3.5 makes an error. Verilator rejects it. |
| `sv_icarus_inside` | compile | icarus | 1 | Icarus 13.0 does not support inside expressions ("sorry: inside expressions not supported yet"). Verilator passes the case. |
| `sv_icarus_packed_element_size` | execute | icarus | 1 | Icarus 13.0 returns 2 for $size of an element of a multidimensional packed struct member (value.m[0] of logic [1:0][3:0]); IEEE 1800-2023 20.7 makes it the element's size, 4. Verilator agrees with the expected value. |
| `sv_icarus_type_size_queries` | compile | icarus | 1 | Icarus 13.0 rejects a data type as the argument of $size ("Type names are not valid expressions here"), which IEEE 1800-2023 20.7 permits. Verilator passes the case. |
| `sv_icarus_mixed_state_struct_members` | execute | icarus | 1 | Icarus 13.0 does not convert a 2-state member of a packed struct with 4-state members from four state when reading it, so a compound assignment to the member keeps X; IEEE 1800-2023 7.2.1 converts it. Verilator cannot check four-state values. |
| `sv_icarus_unary_plus_unknown` | execute | icarus | 1 | Icarus 13.0 returns the operand of a unary plus unchanged when it has X or Z bits; IEEE 1800-2023 11.4.3 makes the result of an arithmetic operator all X. Verilator cannot check four-state values. |
| `sv_icarus_runtime_packed_subselect` | compile | icarus | 3 | Icarus 13.0 rejects a further select after a runtime index into a multidimensional packed array, or after runtime indices into an unpacked array of them (t[k][j], t[k][2:1], u[j][k][i]: "Array index expressions must be constant here"). Verilator passes the two-state case; the four-state one is outside what it checks. |
| `sv_verilator_multidimensional_interface_connections` | compile | verilator | 1 | Verilator 5.052 validates a 2x2 scalar interface array against a two-bit connection instead of four bits. See the focused interface-array evidence above. |
| `sv_icarus_interface_array_connections` | compile | icarus | 3 | Icarus 13.0 rejects distributed unpacked actuals and multidimensional instances, and aborts on interface array ports. See the focused interface-array evidence above. |
| `sv_icarus_interfaces` | compile | icarus | 17 | Icarus 13.0 rejects interface port declarations (syntax error in port declarations), modport function imports ("sorry: modport task/function ports are not yet supported") and multidimensional interface instance arrays ("sorry: Multi-dimensional arrays of instances are not yet supported"). Verilator passes these cases. The implicit named interface cases have [focused pre-exclusion evidence](verification/sv/limitations/implicit-interface-ports-icarus.json). The mixed module-contract/local-interface case retains its [port-declaration diagnostics](verification/repros/sv_mixed_interface_connections_icarus.json). |
| `sv_icarus_interface_array_member_function` | execute | icarus | 1 | Icarus 13.0 does not re-evaluate a continuous assignment in an element of an interface instance array that calls a function reading a member when the member changes after time zero; the scalar interface form is re-evaluated. Verilator passes the case. |
| `sv_icarus_packed_inner_index_range` | execute | icarus | 1 | Icarus 13.0 flattens an out-of-range inner index of a multidimensional packed array into the neighbouring element: a read gives a known value instead of X, and a write lands in that element; IEEE 1800-2023 7.4.6 and 11.5.1 make the select out of range. Verilator cannot check four-state values, and it truncates out-of-range packed indices. |
| `sv_icarus_string_methods` | compile | icarus | 4 | Icarus 13.0 does not implement the string methods getc, putc, compare, icompare, toupper, tolower, substr, atoi/atohex/atooct/atobin and itoa/hextoa/octtoa/bintoa ("Method getc is not a string method"), and requires a constant replication count for a string ("A reference to a net or variable is not allowed in a constant expression"). IEEE 1800-2023 6.16 defines the methods and 11.4.12.2 permits a non-constant count for a string replication. Verilator passes the cases. |
| `sv_icarus_string_array_row_patterns` | compile | icarus | 1 | Icarus 13.0 rejects the array-valued default and replicated row items in this multidimensional string-array assignment pattern with syntax errors. IEEE 1800-2023 10.9.1 permits array-valued subarray items, defaults and whole-dimension replication. Verilator passes the case. |
| `sv_icarus_continuous_string_array_elements` | compile | icarus | 1 | Icarus 13.0 aborts in eval_vec4.c:1359 (draw_eval_vec4: ivl_expr_value must be BOOL or VECTOR) while compiling these continuous assignments to string-array elements. IEEE 1800-2023 10.3.2 permits continuous assignments to variables; Celox, Verilator and Xezim pass the case. |
| `sv_xezim_string_array_row_patterns` | execute | xezim | 1 | Xezim 0.11.4 returns 0 instead of 1 for the checks after copying existing rows into multidimensional string-array assignment patterns. The case exercises row-valued items, an array-valued default, row replication and singleton rows. IEEE 1800-2023 10.9.1 evaluates each item as an assignment to its corresponding element or subarray type. Celox and Verilator pass the case. |
| `sv_icarus_fixed_string_arrays` | compile | icarus | 5 | Icarus 13.0 rejects whole-array and subarray string copies as string/array type mismatches, rejects the default assignment pattern, does not implement automatic block-variable lifetime overrides, and aborts after returning X for an out-of-bounds string element. IEEE 1800-2023 7.4.5 requires the empty string for an invalid string-array index. The retained evidence lists the five affected cases; unknown-index handling and heap-lifetime cases pass. |
| `sv_xezim_fixed_string_array_selects` | execute | xezim | 2 | Xezim 0.11.4 evaluates words[1][0][1] of a multidimensional string array containing "BC" as 1 instead of character "C" (67), and returns unknown bits when comparing an out-of-bounds string-array element to the empty string. IEEE 1800-2023 6.16 defines string character indexing and 7.4.5 specifies the empty string for an invalid array index. Array copies and slices satisfy their assertions before the character check fails. |
| `sv_verilator_fixed_string_array_invalid_indices` | execute | verilator | 1 | Verilator 5.052 reads words[0][0] as the existing words[1][0] element of string words[2:1][0:0], so its comparison to the empty string is false. IEEE 1800-2023 7.4.5 requires an invalid string-array read to return the empty string. Only the invalid-index case is excluded; normal multidimensional copies, slices and character reads pass. |
| `sv_icarus_unpacked_subroutine_ports` | compile | icarus | 2 | Icarus 13.0 reports that subroutine ports with unpacked dimensions are not yet supported. Verilator passes the valid case. |
| `sv_icarus_classes` | compile | icarus | 5 | Icarus 13.0 does not support extern methods ("sorry: External methods are not yet supported") or string methods called on a class property ("Can't find task itoa in class Named") or comparisons of class handles ("SORRY: Compare class handles not implemented"), aborts on a failed assertion in dup_expr.cc while compiling objects_referring_to_objects, and crashes with a segmentation fault while compiling implicit_constructors_and_this. IEEE 1800-2023 8.4, 8.7, 8.8 and 8.24 define these constructs. Verilator passes all but the string-method case, see sv_verilator_class_property_string_methods. |
| `sv_icarus_nested_class_members` | execute | icarus | 1 | Icarus 13.0 reads an empty string through a nested property path (kept.inner.text) after reporting "sorry: Nested member path not yet supported for class properties" for its assignment. IEEE 1800-2023 8.5 permits accessing a property of an object referred to by a property. Verilator passes the case. |
| `sv_icarus_class_scope_resolution` | compile | icarus | 4 | Icarus 13.0 rejects class scope resolution with a syntax error: reading a static property (Counter::created), calling a static method (Counter::next()) and assigning a static property (Counter::last = "set"). IEEE 1800-2023 8.9, 8.10 and 8.23 define these accesses. Verilator passes both cases. |
| `sv_icarus_virtual_dispatch` | execute | icarus | 1 | Icarus 13.0 binds a virtual function called through a base-class handle to the handle's class instead of the object's: the shared case prints area=0 for every shape, and the adapter-free source prints 1 1 1 3 where IEEE 1800-2023 8.20 requires 2 3 4 4. Verilator and Celox print 2 3 4 4 and pass the case. |
| `sv_icarus_abstract_and_interface_classes` | compile | icarus | 8 | Icarus 13.0 rejects pure virtual method declarations and interface classes with syntax errors ("Invalid class item", "Invalid module item") and fails code generation without a diagnostic ("Code generation had 2 error(s)") for a method called on an element of an array of class handles. IEEE 1800-2023 8.21 and 8.26 define pure virtual methods and interface classes, and 7.4 and 8.4 permit arrays of class handles. Verilator passes all but two cases; see sv_verilator_interface_class_casts and sv_verilator_extended_interface_class_methods. |
| `sv_verilator_interface_class_casts` | execute | verilator | 1 | Verilator 5.052 returns 0 from $cast of a handle of one interface class to a variable of another interface class that the object's class also implements, so the case dereferences the unassigned null handle; the adapter-free source prints 0 1 where IEEE 1800-2023 8.16 and 8.26.5 require 1 1. Celox prints 1 1. Icarus rejects interface classes, see sv_icarus_abstract_and_interface_classes. |
| `sv_verilator_extended_interface_class_methods` | compile | verilator | 1 | Verilator 5.052 does not find a method that an interface class inherits from an interface class it extends when the method is called through a handle of the extending class ("Class method 'sides' not found in class 'NamedShape'"). IEEE 1800-2023 8.26.3 makes the methods of the extended interface classes members of the extending one. Icarus rejects interface classes, see sv_icarus_abstract_and_interface_classes. |
| `sv_icarus_cast` | execute | icarus | 1 | Icarus 13.0 does not implement $cast ("System task/function $cast() is not defined by any module"), which IEEE 1800-2023 6.24.2 and 8.16 define. Verilator passes the case. |
| `sv_verilator_class_specialization_identity` | execute | verilator | 1 | Verilator 5.052 makes a separate specialization of a parameterized class for each way a parameter value assignment is written, so Box#(2, int)::made and Box#(.N(2), .T(int))::made read 0 after an object of Box#(.T(int), .N(2)) was constructed; the adapter-free source prints 0 1 0 where IEEE 1800-2023 8.25 requires 1 1 1, as the three assignments give the same values. Celox prints 1 1 1. Icarus rejects parameterized classes, see sv_icarus_parameterized_classes. |
| `sv_verilator_untyped_class_parameters` | execute | verilator | 1 | Verilator 5.052 gives a class parameter declared without a type the 32-bit type of its default even when a specialization assigns it a sized value, so $bits(V) of Sized#(8'h1) is 32; the adapter-free source prints 32 32 where IEEE 1800-2023 6.20.2 requires 8 32, as the parameter takes the type of its final value after overrides. Celox prints 8 32. Icarus rejects parameterized classes, see sv_icarus_parameterized_classes. |
| `sv_icarus_parameterized_classes` | compile | icarus | 16 | Icarus 13.0 does not parse a parameter port list of a class (class Box #(int N = 4); is a syntax error), which IEEE 1800-2023 8.25 defines; each case declares a parameterized class. Verilator passes all but two cases, see sv_verilator_class_specialization_identity and sv_verilator_untyped_class_parameters. |
| `sv_icarus_shallow_copies` | compile | icarus | 2 | Icarus 13.0 does not parse a shallow copy (second = new first; is a syntax error, "Malformed statement"), which IEEE 1800-2023 8.12 defines; the case also compares class handles, which Icarus does not implement, see sv_icarus_classes. Verilator passes the case. |
| `sv_verilator_class_property_string_methods` | compile | verilator | 1 | Verilator 5.052 stops with an internal error ("AstNode is not of expected type, but instead has type 'MEMBERSEL'") on a string method called on a class property, n.name.itoa(42), which IEEE 1800-2023 6.16 and 8.5 permit. Icarus rejects the case too, see sv_icarus_classes. |
| `sv_icarus_unpacked_array_patterns` | compile | icarus | 1 | Icarus 13.0 reports that an assignment pattern with unpacked array items assigned to a multidimensional unpacked array is not yet supported ("Procedural assignment of array or array slice"), so the run cannot count it as a language rejection. The design is invalid (IEEE 1800-2023 7.6, 10.8). |
| `sv_icarus_display_field_width` | execute | icarus | 1 | Icarus 13.0 zero-pads a value wider than an explicit field width of %h or %o to the argument's full width (%3h of 32'h1234 prints 00001234); IEEE 1800-2023 21.2.1.2 expands the field to the value without leading zeros (1234). Verilator agrees with the expected value. |
| `sv_verilator_constant_unknown_bits` | execute | verilator | 1 | Verilator 5.052 is two-state: unknown bits in constant system function arguments ($onehot(2'bx1)) are not kept unknown, so a generate condition differs from IEEE 1800-2023 20.9. Icarus agrees with the expected values. |
| `sv_icarus_two_state_time_zero_settle` | execute | icarus | 2 | Icarus 13.0 simulates the emitted design in four-state SV, where `always @*` and a sensitivity-list process wait for a change (IEEE 1800-2023 9.2.2.2, 9.4.2), so an output whose inputs never change stays X. The case's two-state oracle follows Verilator 5.052, which runs these processes once at time zero after the initial blocks, as Celox's two-state mode does; a [standalone probe](verification/repros/sv_two_state_time_zero_settle.json) prints `1 ffff 1` in Verilator and `x xxxx x` in Icarus. |
| `sv_verilator_generate_case_unknown_label` | compile | verilator | 1 | Verilator 5.052 rejects an x or ? digit in a case-generate label ("no such thing as generate casez"). Icarus passes the case. |
| `sv_verilator_self_determined_index` | execute | verilator | 1 | Verilator 5.052 does not wrap a self-determined index expression (2'd3 + 2'd1) to its width before selecting; IEEE 1800-2023 11.5.1 and 11.6.1 make the index 0. Icarus agrees with the expected value. |
| `sv_verilator_short_circuit_calls` | execute | verilator | 1 | Verilator 5.052 runs a function call in the right operand of && in a select index when the left operand is false, so its output argument is written; IEEE 1800-2023 11.4.7 does not evaluate that operand. Icarus cannot compile the design (sv_icarus_function_outputs). |
| `sv_verilator_function_outputs` | compile | verilator | 1 | Verilator 5.052 fails with an internal error (V3DfgSynthesize: Non-ReadOnly reference) on output and inout function arguments. |
| `sv_verilator_generate_name_collision` | compile | verilator | 1 | Verilator 5.052 rejects a generate block named like a port with an "Unsupported" diagnostic instead of a duplicate-name error, so the run cannot count it as a language rejection. The design is invalid (IEEE 1800-2023 5.6.1, 23.9) and Icarus rejects it as a duplicate declaration. |
| `sv_verilator_part_select_write_overhang` | execute | verilator | 5 | Verilator 5.052 writes bits that IEEE 1800-2023 11.5.1 discards: the out-of-range bit of a partially out-of-range indexed part-select (minus_write[i -: 2] with i = 0) lands in bit 7, a constant part-select wholly outside the vector (comb_out[11:8]) writes its low bits, a partly outside one of an ascending vector (comb_up[6:9]) takes the wrong end of the value, and run-time selects within one array element whose positions are known at compile time reach past it. Icarus agrees with the expected values. |
| `sv_verilator_unpacked_array_extension` | compile | verilator | 2 | Verilator 5.052 rejects an unpacked array argument or assignment pattern item with a narrower element type through "EXTEND unexpected in assignment to unpacked array" (EXTENDS for a signed element), a diagnostic about its own width extension rather than the element types, so the run cannot count it as a language rejection. The designs are invalid (IEEE 1800-2023 7.6, 10.8). |
| `sv_icarus_dimensions_type_queries` | compile | icarus | 2 | Icarus 13.0 rejects data type arguments to `$dimensions`, with syntax/type-name errors and an assertion for a multidimensional cast. IEEE 1800-2023 20.7 permits these queries. Verilator passes the integral/string/real type case. |
| `sv_verilator_chandle_dimensions` | execute | verilator | 1 | Verilator 5.052 returns 1 for `$dimensions(chandle)`; IEEE 1800-2023 6.14 and 20.7 require 0 for this nonarray pointer type. |
| `sv_icarus_subroutine_unpacked_ports` | compile | icarus | 4 | Icarus 13.0 rejects subroutine arguments with unpacked dimensions and passing an array to those arguments. IEEE 1800-2023 13.5 permits unpacked subroutine arguments. Verilator passes the case. |
| `sv_icarus_function_return_dimensions` | execute | icarus | 2 | Icarus 13.0 returns 0 for $dimensions of package functions returning multidimensional packed values and named/defaulted integral function calls. IEEE 1800-2023 20.7 requires the declared return rank. Verilator passes these cases. |
| `sv_icarus_one_bit_expression_dimensions` | execute | icarus | 3 | Icarus 13.0 reports 0 for one-bit vector operands of $dimensions, including sized literals, one-bit vector parameters and signing conversions. IEEE 1800-2023 6.20.2, 6.24.1 and 20.7 require vector rank 1; Slang 12.0.0 corroborates these type shapes. |
| `sv_verilator_one_bit_expression_dimensions` | execute | verilator | 2 | Verilator 5.052 reports 0 for one-bit vector operands of $dimensions, including sized literals and signing conversions. IEEE 1800-2023 6.20.2, 6.24.1 and 20.7 require vector rank 1; Slang 12.0.0 corroborates these type shapes. |
| `sv_verilator_timescale_constant` | compile | verilator | 1 | Verilator 5.052 cannot evaluate $timeprecision in a parameter initializer. IEEE 1800-2023 11.2.1 lists the timescale system functions in 20.4 among constant system function calls with constant arguments; this case uses no arguments. Slang 12.0.0 also rejects both timescale functions in constant expressions. |
| `sv_verilator_timescale_unit_argument` | compile | verilator | 3 | Verilator 5.052 parses $unit only as the start of a qualified name and rejects $timeunit($unit). IEEE 1800-2023 20.4.1 explicitly accepts $unit and $root as standalone query arguments; Slang in SV 2023 mode accepts this source. |
| `sv_verilator_timescale_scope` | execute | verilator | 5 | Verilator 5.052 ignores the design-element argument of $timeunit and returns the caller module unit, while $timeprecision returns the design-wide minimum even in a package function. IEEE 1800-2023 20.4.1 requires the selected/current design element scale. A standalone probe with own, child, leaf and package scales reproduces the disagreement without the suite testbench; Slang accepts the sources in SV 2023 mode. |
| `sv_icarus_timescale_queries_compile` | compile | icarus | 8 | Icarus 13.0 does not implement the SV 2023 $timeunit/$timeprecision functions: it rejects their syntax, cannot synthesize calls, or cannot evaluate parameter initializers. IEEE 1800-2023 20.4.1 defines the queries and 11.2.1 permits constant timescale calls with constant arguments. |
| `sv_icarus_timescale_queries_runtime` | execute | icarus | 1 | Icarus 13.0 compiles procedural and package calls of the SV 2023 timescale functions but vvp exits with errors that $timeunit/$timeprecision are not defined. IEEE 1800-2023 20.4.1 defines both functions; Slang accepts this source in SV 2023 mode. |
| `sv_icarus_isunbounded` | compile | icarus | 9 | Icarus 13.0 rejects parameters initialized to the symbolic value $ and cannot evaluate $isunbounded on bounded parameters in constant expressions. IEEE 1800-2023 6.20.7 permits $ parameter values and 20.6.3 defines the one-bit query result. Slang accepts the cases; Verilator passes integer-parameter declarations, aliases and bounded queries, while scalar unbounded declarations have a separate recorded limitation. |
| `sv_verilator_unbounded_parameter_overrides` | compile | verilator | 1 | Verilator 5.052 rejects $ and a parameter whose value is $ as an instance parameter override (UNSUPPORTED / cannot convert defparam value to constant). IEEE 1800-2023 6.20.7 permits assigning the symbolic value to another parameter. Slang accepts all four instances and preserves the unbounded value. |
| `sv_verilator_isunbounded_array_parameter` | compile | verilator | 1 | Verilator 5.052 raises an internal error in V3EmitCConstInit.h for $isunbounded on an unpacked array parameter. IEEE 1800-2023 6.20.2 permits aggregate value parameters, and 20.6.3 returns false when the parameter is not $. Slang accepts the case and evaluates QUERY to 1'b0. |
| `sv_verilator_unbounded_scalar_parameter` | compile | verilator | 2 | Verilator 5.052 rejects $ assigned to scalar logic parameters in procedural blocks (UNSUPPORTED: Unbounded outside of queue or string operations). IEEE 1800-2023 6.20.7 permits $ for simple bit vector parameter types, including logic (6.11.1). Slang accepts both cases. |
| `sv_icarus_unpacked_dimensions_partial_array` | compile | icarus | 2 | Icarus 13.0 rejects queries on partially selected multidimensional arrays and unpacked slices. IEEE 1800-2023 20.7 permits querying their remaining type; Verilator passes the case. |
| `sv_icarus_unpacked_dimensions_element` | execute | icarus | 1 | Icarus 13.0 returns 1 for `$unpacked_dimensions(a[0])` of `logic [7:0] a [0:1]`; the selected element has no unpacked dimensions, so IEEE 1800-2023 20.7 requires 0. Verilator cannot check this four-state case. |
| `sv_icarus_wildcard_typedef_shadowing` | compile | icarus | 1 | Icarus 13.0 reports a syntax error when a local variable declared after a wildcard import has the same name as an unpacked typedef in the package. IEEE 1800-2023 26.3 gives local declarations precedence over potentially visible wildcard imports. Verilator passes the case. |
| `sv_definition_package_namespaces` | compile | verilator, icarus | 3 | Verilator 5.052 merges module and package identifiers, warns MODDUP and then cannot find P for a P:: reference. Icarus 13.0 rejects a module declaration that follows a same-named package. IEEE 1800-2023 3.13 gives definitions and packages separate global namespaces; Slang 12.0.0 accepts both declaration orders in this fixture. |
| `sv_icarus_separate_time_declarations` | compile | icarus | 1 | Icarus 13.0 rejects repeated initial timeunit/timeprecision declarations before the other precision/unit is first declared, reporting a missing precision or missing initial declaration. IEEE 1800-2023 3.14.2.2 permits matching repeats and separate unit/precision declarations before non-time items. Slang 12.0.0 accepts the time declarations (it separately rejects the constant timescale queries). |
| `sv_icarus_interface_timescale_queries` | compile | icarus | 1 | Icarus 13.0 rejects standalone $unit arguments of the SV 2023 timescale queries, interface ports and modport function imports. IEEE 1800-2023 20.4.1 requires the interface declaration scope for unqualified calls and accepts $unit/$root arguments; this case also checks cross-file interface copies and unused-interface precision. Slang 12.0.0 in SV 2023 mode accepts the source. |
| `sv_verilator_timescale_package_argument` | execute | verilator | 1 | Verilator 5.052 ignores bare package arguments of $timeunit/$timeprecision and returns the caller unit/global precision. IEEE 1800-2023 20.4.1 requires the selected design element scale; 3.13 gives packages and definitions separate namespaces. A standalone probe reproduces the wrong package and instance results. Slang 12.0.0 also rejects bare package query arguments, including a package without a same-named module. |
| `sv_icarus_leading_zero_time_magnitudes` | compile | icarus | 1 | Icarus 13.0 checks the first digit of timeunit/timeprecision literals and rejects leading-zero integer or fixed-point spellings whose numeric magnitudes are 1, 10 or 100. IEEE 1800-2023 5.8 permits integer/fixed-point time literals, and 3.14.2.2 permits their use in time declarations. A standalone declaration without queries reproduces the failure; Verilator and Slang 12.0.0 accept these declarations. |
| `sv_verilator_timescale_root_argument` | compile | verilator | 1 | Verilator 5.052 rejects the standalone $root argument of $timeprecision, expecting a dotted hierarchical name. IEEE 1800-2023 20.4.1 explicitly accepts $root and returns the global simulation time unit. Slang 12.0.0 accepts the argument syntax but separately rejects the constant timescale initializers in this type-specialization case. |
| `sv_icarus_interface_timescale_handles` | compile | icarus | 1 | Icarus 13.0 rejects the typed and generic interface port declarations in this timescale-query case with syntax errors in port declarations. IEEE 1800-2023 25.3 permits these interface ports; 20.4.1 selects the queried design element time scope. The case retains its assertions for direct instances, typed/modport ports, differently bound generic ports and local generate handles. |
| `sv_verilator_timescale_interface_argument` | execute | verilator | 1 | Verilator 5.052 ignores an interface-instance operand of $timeunit: the Top caller has unit 1ms and returns -3 for i, whose interface declares 100ns and requires -7. IEEE 1800-2023 20.4.1 queries the selected design element; 25.3 defines hierarchical interface instances and interface ports. Slang 12.0.0 also reports ExpectedModuleName for interface-instance query arguments. |
| `sv_verilator_printtimescale_special_scopes` | compile | verilator | 1 | Verilator 5.052 rejects standalone $unit and $root operands of $printtimescale, expecting :: and a dotted hierarchy respectively. IEEE 1800-2023 20.4.2 explicitly accepts both special scope operands. |
| `sv_verilator_printtimescale_scope` | execute | verilator | 1 | Verilator 5.052 prints the Top caller scale for a package operand of $printtimescale, reports 1ps instead of the declared 10ps precision inside the package procedure, and omits the required parentheses around the design element name. IEEE 1800-2023 20.4.2 selects the queried/current design element and specifies the display format; 3.14.2.3 preserves its declared precision. |
| `sv_icarus_printtimescale_operands` | compile | icarus | 2 | Icarus 13.0 rejects standalone $unit and bare package operands of $printtimescale with syntax errors. IEEE 1800-2023 20.4.2 accepts a design element argument and explicitly includes $unit and $root. The shared assertions retain their standard output and precision. |
| `sv_verilator_urandom_zero_seed` | execute | verilator | 2 | Verilator 5.052 treats a zero $urandom seed as an entropy request, so reseeding with zero does not reproduce the sequence. IEEE 1800-2023 18.13.1 permits any integral seed and requires the same sequence for the same seed. A standalone run reports zero_seed_repeat=0 in Verilator and 1 in Icarus; nonzero seeding repeats in both. |
| `sv_verilator_urandom_process_state` | execute | verilator | 1 | Verilator 5.052 uses the host thread/context RNG for $urandom, so separately seeded design processes interfere when clocked independently. IEEE 1800-2023 18.14.1-2 requires a separate stream per SystemVerilog process, independent of thread execution order. The shared case seeds two module-instance processes identically and compares their streams after alternating activations. |
| `sv_verilator_urandom_statement_order` | execute | verilator | 2 | Verilator 5.052 moves an unseeded $urandom draw before the preceding seeded call when optimizing the clocked body, breaking the reseeded reference sequence. Its generated C++ assigns second from VL_RANDOM_I before the preceding VL_URANDOM_SEEDED_II call. IEEE 1800-2023 18.13.1 requires the seed to determine the following stream; 18.14.2 localizes its state to the calling process. The original sequential assertions, short circuits and indexed draw are preserved. |
| `sv_icarus_urandom_seed_expression` | execute | icarus | 3 | Icarus 13.0 requires the $urandom seed to be a writable integer/time variable or register and terminates simulation for a constant or input-net operand. IEEE 1800-2023 18.13.1 accepts any integral expression and gives a literal seed as an example. A standalone literal-seed probe compiles but vvp exits with the seed-must-be-a-variable error; variable seeds reproduce their streams. |
| `sv_icarus_urandom_narrow_seed` | execute | icarus | 1 | Icarus 13.0 terminates for an 8-bit $urandom seed variable with 'seed variable is less than 32 bits (8)'. IEEE 1800-2023 18.13.1 accepts any integral expression, converted to the int seed formal. A standalone signed/unsigned 8-bit seed probe compiles, then vvp exits with this width error; Verilator passes the same nonzero-seed extension checks. |
| `sv_verilator_random_algorithm` | execute | verilator | 2 | Verilator 5.052 does not compute $random with the Annex N algorithm: seeding with 0 returns 1631467331 instead of 303379748, and an unseeded $random draws from its own RNG. IEEE 1800-2023 20.14.1 and Annex N define $random as rtl_dist_uniform(seed, LONG_MIN, LONG_MAX) so that implementations repeat the same values. A standalone probe prints the Annex N sequence in Icarus 13.0 and different values in Verilator. |
| `sv_verilator_time_in_combinational_logic` | execute | verilator | 1 | Verilator 5.052 evaluates an always_comb that reads $time again when the clocking event of the suite testbench fires, although no variable it reads has changed: at 3 ns y is 3 instead of 0. IEEE 1800-2023 9.2.2.2.1 makes always_comb sensitive to the variables it reads, and $time (20.3.1) is none. A standalone probe prints y=0 in Icarus 13.0 and Verilator without a clocking block, and y=3 in Verilator with one. |
| `sv_verilator_intermediate_writes` | execute | verilator | 8 | Verilator 5.052 wakes a process waiting on a variable only for the value an evaluation leaves: an always_comb or edge-triggered body that rewrites a variable 1 -> 0 -> 1, and nonblocking updates `y <= 0; y <= 1;` from 1, wake no waiter, nor does a pulse that one always_ff writes to some bits of a variable while other processes write its other bits, or a nonblocking update that rises from the final blocking value. IEEE 1800-2023 4.3 and 9.4.2 make every store an update event that triggers the waiter, and 10.4.2 applies nonblocking updates in issue order, each its own update. [Standalone probes](verification/repros/sv_intermediate_writes_verilator.json) print the spec counts in Icarus 13.0 and 1 or 0 in Verilator. |
| `sv_icarus_port_pulses` | execute | icarus | 1 | Icarus 13.0 collapses a child's output port with the parent's net, so a waiter in the parent sees each value the child's always_comb writes inside one evaluation and counts 3 instead of 1. Both are conforming: the port is a continuous assignment (IEEE 1800-2023 23.3.3), evaluated after the child's process yields, and 4.7 leaves that order open. The case asserts the settled count, which Verilator 5.052 and Celox give. The [standalone probe](verification/repros/sv_port_pulses_icarus.json) retains both outputs. |
| `sv_verilator_active_region_waiters` | execute | verilator | 2 | Verilator 5.052 resumes a process woken by a blocking write of an edge-triggered process only after the same edge's nonblocking updates: with `y = ~y; q <= q + 1;` a waiter on `@(y)` reads the updated q, and with `y = 1; y <= 0; y <= 1;` from 0 it does not wait again before the nonblocking updates and counts 1 instead of 3. IEEE 1800-2023 4.5 makes the blocking write an update event of the active region and enters the NBA region only when the active and inactive regions are empty, so the waiter runs first (9.4.2). [Standalone probes](verification/repros/sv_active_region_waiters_verilator.json) print the spec values in Icarus 13.0 and the post-NBA values in Verilator. |
| `sv_program_reactive_region` | execute | icarus, verilator | 10 | Verilator 5.052 and Icarus 13.0 run program procedures in the active region set: a program reads design values before the design's nonblocking updates of the time slot, its `#0` resumes before the design's, and a flip-flop clocked by a program write runs before the program's `#0` and its nonblocking update of the flip-flop's input. IEEE 1800-2023 24.3.1 schedules program procedures in the Reactive region, `#0` in the Re-Inactive region and their nonblocking updates in the Re-NBA region, and 4.5 empties the reactive region set before the active region set runs again. xezim 0.11.3 agrees with every case except the flip-flop one, where it also runs the flip-flop first. The pre-exclusion results are [Icarus](verification/sv/limitations/programs-icarus.json) and [Verilator](verification/sv/limitations/programs-verilator.json). |
| `sv_program_completion` | execute | icarus, verilator | 2 | Neither tool ends the simulation when every program `initial` procedure has ended; IEEE 1800-2023 24.3 calls `$finish` then. xezim 0.11.3 does not either. |
| `sv_icarus_program_exit` | execute | icarus | 1 | Icarus 13.0 does not define `$exit`; IEEE 1800-2023 24.7 ends the calling program's `initial` procedures. |
| `sv_verilator_program_exit` | execute | verilator | 1 | Verilator 5.052 continues after `$exit` and keeps the program's other `initial` procedures (24.7). Icarus does not run the case; xezim 0.11.3 agrees with the expected output. |
| `sv_verilator_program_items` | compile | verilator | 2 | Verilator 5.052 rejects an `always` procedure and a module instance in a program with syntax errors, which the run cannot count as language rejections. Both are illegal (IEEE 1800-2023 24.3); Icarus 13.0 rejects them with diagnostics that name the rule. |
| `sv_icarus_iff_event_controls` | compile | icarus | 15 | Icarus 13.0 rejects `iff` in an event control with "syntax error" and "Malformed event control expression." IEEE 1800-2023 9.4.2.3 and A.6.5 permit `@(posedge clk iff en)`; [Standalone probe](verification/repros/sv_iff_event_controls_icarus.json); Verilator 5.052 runs the cases and gives the asserted counts. |
| `sv_icarus_static_property_wait` | execute | icarus | 1 | Icarus 13.0 compiles a `wait` on a static class property in a class task but vvp cannot load the result ("unresolved vvp_net reference", "Program not runnable"); IEEE 1800-2023 8.9 and 9.4.3 make the property one variable that the wait watches. [Standalone probe](verification/repros/sv_static_property_wait_icarus.json); Verilator 5.052 and xezim 0.11.3 pass the case. |
| `sv_icarus_virtual_interfaces` | compile | icarus | 32 | Icarus 13.0 does not parse virtual interface declarations ("syntax error" at `virtual bus_if v;`), which IEEE 1800-2023 25.9 defines. [Standalone probe](verification/repros/sv_virtual_interfaces_icarus.json); Verilator 5.052 and xezim 0.11.3 run the simulation cases. |
| `sv_verilator_virtual_interface_wait` | execute | verilator | 6 | Verilator 5.052 aborts with "Null pointer dereferenced" at an event control or a `wait` on a member through a static virtual interface variable, even one assigned before the wait; IEEE 1800-2023 9.4.2, 9.4.3 and 25.9 wait on the member of the instance the variable denotes. Standalone probes for an [event control](verification/repros/sv_virtual_interface_event_verilator.json) and a [`wait`](verification/repros/sv_virtual_interface_wait_verilator.json); Celox passes the cases. |
| `sv_verilator_iff_late_conditions` | execute | verilator | 4 | Verilator 5.052 judges an `iff` condition after the process that writes the event signal suspends, not at the write: with `clk = 1; en = 0;` from en = 1 it counts no event, with nonblocking updates `clk <= 1; en <= 0;` from en = 1 it counts none either, and an always_comb that writes `en = a; clk = a; en = 0;` gives no event of its `clk` write while `en` is 1. IEEE 1800-2023 9.4.2.3 judges the condition when the event occurs, and 10.4.2 applies nonblocking updates in issue order, so all three are events. [Standalone probes](verification/repros/sv_iff_late_conditions_verilator.json) print n=0, n=1 and n=0 in Verilator where the spec gives 1, 2 and 1; Icarus 13.0 rejects `iff` in event controls. |
| `sv_verilator_string_character_signedness` | execute | verilator | 1 | Verilator 5.052 reads a string character (`s[i]`, `s.getc(i)`) as unsigned, so code 255 converts to `int` 255. IEEE 1800-2023 6.16 makes a character a `byte`, which 6.11 makes signed (-1); xezim 0.11.3 agrees, Icarus 13.0 also reads 255. [Standalone probe](verification/repros/sv_string_character_signedness.json). |
| `sv_icarus_string_conditional` | compile | icarus | 1 | Icarus 13.0 aborts with an assertion in `eval_vec4.c` (`draw_eval_vec4`) on a conditional operator whose operands are strings, also with two `string` variables. IEEE 1800-2023 11.4.11 permits operands of equivalent nonintegral types; Verilator 5.052 and xezim 0.11.3 give the expected output. |
| `sv_icarus_sformat_property_output` | execute | icarus | 1 | Icarus 13.0 compiles `$sformat` with a `string` class property as the output, then `vvp` stops: "$sformat's first argument must be a register or SV string." IEEE 1800-2023 21.3.3 permits a string variable as the output; Verilator 5.052 and xezim 0.11.3 give the expected output. |
| `sv_icarus_integral_format_string` | execute | icarus | 1 | Icarus 13.0 compiles `$sformatf` with a `bit` vector variable as the format, then `vvp` stops: "$sformatf's first argument must be a string or a register." IEEE 1800-2023 21.3.3 reads the content of an integral format expression as the format; Verilator 5.052 gives the expected output, xezim 0.11.3 prints the format as a value (`sv_integral_format_string` in the xezim review). |
| `sv_icarus_string_associative_arrays_and_property_queue_methods` | compile | icarus | 2 | Icarus 13.0 rejects associative arrays with `string` and `bit [63:0]` indices and queue methods called on a class property ("Can't find task push_back in class Log"), which IEEE 1800-2023 7.8 and 7.10 define; Verilator 5.052 and xezim 0.11.3 compile the cases. |
| `sv_verilator_associative_index_cast` | execute | verilator | 1 | Verilator 5.052 evaluates an associative index `x + 32'd1` at 32 bits and stores key 0; IEEE 1800-2023 7.8.4 evaluates it as a cast to the `bit [63:0]` index type (6.24.1), giving `64'h100000000`. xezim 0.11.3 also stores key 0 (`sv_associative_index_cast` in its review). [Evidence](verification/repros/sv_associative_index_cast.json). |
| `sv_verilator_struct_member_constant_function` | compile | verilator | 1 | Verilator 5.052 aborts with an internal Unlinked task error when a constant function is used for an unpacked-structure member initial value in a parameterized module. IEEE 1800-2023 7.2.2 permits constant expressions as member initial values. |
| `sv_verilator_struct_member_initial_sizing` | execute | verilator | 1 | Verilator 5.052 evaluates a 32-bit shift before converting it to the 64-bit member type, yielding 0 for 32'd1 << 40, and zero-extends -32'sd1 to 0x00000000ffffffff. IEEE 1800-2023 7.2.2 and 11.8.2 require assignment-context sizing; the expected values are 0x10000000000 and 0xffffffffffffffff. |
| `sv_xezim_struct_member_initial_values` | execute | xezim | 6 | Xezim 0.11.4 does not apply the declared member initial values to these module-scope unpacked-structure variables (the package-scoped value reads 0 instead of 11), and reinitializes a static structure local on each call (two calls sum to 8 instead of 9). IEEE 1800-2023 7.2.2 defines member initial values and 6.21 gives static locals their simulation-long lifetime. The class-property case passes. |
| `sv_icarus_struct_member_initial_values` | compile | icarus | 7 | Icarus 13.0 rejects these unpacked-structure member-initializer cases with "sorry: Unpacked structs not supported." IEEE 1800-2023 7.2 and 7.2.2 define unpacked structures and constant member initial values. Additional diagnostics cover automatic local lifetime overrides. |
| `sv_verilator_fixed_struct_array_bounds` | execute | verilator | 1 | Verilator 5.052 returns an existing struct element for invalid indices in a multidimensional unpacked array: rows[0][0] of rows[2:1][0:0] reads {3,4}, and rows[2][1].a reads 1. IEEE 1800-2023 7.4.5 requires the element type's default values, which are zero for these bit members. The standalone reproduction also confirms the valid subarray copy succeeds. |
| `sv_verilator_fixed_struct_array_nba_index` | execute | verilator | 1 | Verilator 5.052 evaluates the index of a nonblocking assignment to a 129-bit member of an unpacked-structure array when applying the NBA update. After rows[index].data[67:60] <= 8'hab; index = 1; it updates row 1 rather than row 0. IEEE 1800-2023 10.4.2 requires the destination index to be evaluated when the assignment is scheduled; xezim agrees with the expected row-0 update. |
| `sv_verilator_struct_array_pattern_rows` | compile | verilator | 1 | Verilator 5.052 rejects compatible unpacked-structure subarrays used as list or default assignment-pattern items with "Item is incompatible with the array type" and "Array initialization has too many elements". IEEE 1800-2023 10.9.1 assigns each item to its corresponding element or subarray type; 6.22.2 and 7.6 permit equivalent arrays with different index bounds. |
| `sv_icarus_struct_array_pattern_rows` | compile | icarus | 2 | Icarus 13.0 rejects the unpacked-structure declarations in both array-valued assignment-pattern cases with "Unpacked structs not supported." IEEE 1800-2023 7.2 and 10.9.1 permit the structures and patterns. |
| `sv_xezim_struct_array_pattern_rows` | execute | xezim | 2 | Xezim 0.11.4 does not copy array-valued struct rows in list and default assignment patterns: the two-state probe prints zero for all rows instead of {1,-2} and {3,-4}, and the four-state probe prints 000x for each member instead of preserving the source X/Z values. IEEE 1800-2023 7.6 and 10.9.1 require assignment-compatible row values to be copied by element position. |
| `sv_icarus_fixed_struct_arrays` | compile | icarus | 6 | Icarus 13.0 rejects all six fixed-size unpacked-structure array cases with "Unpacked structs not supported." IEEE 1800-2023 7.2 and 7.4 permit these structures and arrays. |
| `sv_xezim_fixed_struct_arrays` | execute | xezim | 2 | Xezim 0.11.4 treats an X index of an unpacked-structure array as element 0 for both reads and writes, and copies a selected subarray to a differently bounded destination as zero. IEEE 1800-2023 7.4.5 requires type-default reads and ignored writes for invalid indices; 7.6 copies compatible arrays by left-to-right element position regardless of their index bounds. |
| `sv_icarus_unpacked_structs` | compile | icarus | 26 | Icarus 13.0 does not support unpacked structures ("sorry: Unpacked structs not supported."), which IEEE 1800-2023 7.2 defines; the standalone source reproduces the diagnostic. Verilator passes all but the nested default pattern, see sv_verilator_nested_struct_default. |
| `sv_icarus_nested_containers` | compile | icarus | 4 | Icarus 13.0 rejects an associative array whose index type is a type name ("Type names are not valid expressions here."), as for the class-handle and string indices of these nested containers, does not support a dynamic array of dynamic arrays ("Sorry: Dynamic array of type `dynamic array of ...` is not yet supported."), and does not support unpacked structures (see sv_icarus_unpacked_structs). IEEE 1800-2023 7.4.5, 7.8 and 7.8.5 define these. Verilator passes these cases. |
| `sv_icarus_container_formals` | compile | icarus | 10 | Icarus 13.0 cannot pass a queue, dynamic array or associative array to a subroutine formal that holds a copy: an input aborts compilation ("draw_eval_function_argument: Assertion `0' failed."), a function's output or inout gives "Function arguments must be input ports", and a task's "elaborate.cc:4342: failed assertion 0"; the cases also use associative indices of type names, queues of class handles and queues in classes, which it rejects (see sv_icarus_nested_containers). IEEE 1800-2023 13.5.1 defines these copies; the standalone source reproduces the input abort. Verilator passes all but the empty concatenation argument, see sv_verilator_empty_concatenation_argument. |
| `sv_icarus_property_selects` | compile | icarus | 6 | Icarus 13.0 rejects bit-selects and part-selects of class properties that are written, or read through `this` in a method ("error: Index expressions don't apply to this type of property."). IEEE 1800-2023 11.5.1 defines selects of vectors, which class properties of packed types are (8.4); the standalone source reproduces the diagnostic. xezim 0.11.3 passes all but a write through an element of an array of handles in an instantiated module (sv_handle_array_property_writes in xezim-review.json); Verilator 5.052 passes all but an out-of-range write, see sv_verilator_part_select_write_overhang. |
| `sv_verilator_compound_part_select_index` | execute | verilator | 1 | Verilator 5.052 evaluates the index of an indexed part-select target of an assignment operator twice: v[next_bit() +: 2] += 2'd1 calls next_bit() once for the read and again for the write, so the sum lands in other bits. IEEE 1800-2023 11.4.1 evaluates a left-hand index expression of an assignment operator only once; Verilator does so for a bit-select target, and the standalone source reproduces the difference. xezim 0.11.3 calls it once. |
| `sv_verilator_queue_argument_extension` | execute | verilator | 1 | Verilator 5.052 zero-extends a signed value passed to push_back or insert of a queue whose elements are wider than the value: push_back of an int of -1 into a bit [199:0] or bit [47:0] queue stores 'hffff_ffff zero-extended instead of all ones. IEEE 1800-2023 7.10.2 and 13.5.1 copy the item argument as by assignment, which extends a signed value by its sign (10.7); Verilator sign-extends the same value assigned to an element or a variable, and the standalone source reproduces the difference. xezim 0.11.3 passes the case. |
| `sv_icarus_container_dimensions` | execute | icarus | 1 | Icarus 13.0 returns 0 for $dimensions of a queue or a dynamic array. IEEE 1800-2023 20.7 counts the unpacked dimension of the container and the packed dimensions of its element type, so int q[$] and logic [7:0] d[] both have 2; the standalone source reproduces the 0. Verilator 5.052 and xezim 0.11.3 return 2. |
| `sv_verilator_empty_concatenation_argument` | compile | verilator | 1 | Verilator 5.052 rejects {} passed to an input queue formal ("%Error-UNSUPPORTED: ... Unsupported/Illegal: empty queue ('{}') in this context"). Passing a value to an input argument is an assignment-like context (IEEE 1800-2023 10.8), where {} is an empty queue (10.10); xezim 0.11.3 passes the case. |
| `sv_verilator_nested_struct_default` | execute | verilator | 2 | Verilator 5.052 applies '{default: 5, ...} to the int member of a nested unpacked structure but leaves its bit [3:0] member 0 ("5 0000 1" in the standalone source; a top-level '{default: 5} sets both). IEEE 1800-2023 10.9.2 applies the default recursively to each member of an unmatched substructure and evaluates it in the context of an assignment to a simple bit vector member, giving 4'b0101. |
| `sv_verilator_pattern_format` | execute | verilator | 4 | Verilator 5.052 prints `%p` of integral container elements, integral associative keys and the integral members of unpacked structures in hexadecimal (`'h1`, and `'hfffffffe` for the `int` key -2), enum members, elements and keys too instead of their names, and a string literal as its packed value. IEEE 1800-2023 21.2.1.6 prints singular values as unformatted `$display` prints them, in decimal, and a string literal in quotes; xezim 0.11.3 prints the queue and dynamic array case as expected. |
| `sv_icarus_pattern_format` | execute | icarus | 1 | Icarus 13.0 compiles `%p` of queues and dynamic arrays, then `vvp` stops: "$display does not support argument type (116)." IEEE 1800-2023 21.2.1.6 prints them as assignment patterns. |
| `sv_icarus_associative_arrays_and_class_queues` | compile | icarus | 3 | Icarus 13.0 rejects associative arrays with `int` and `string` indices ("Type names are not valid expressions here") and queues of class handles, which IEEE 1800-2023 7.8 and 7.10 define. |
| `sv_icarus_array_locators` | compile | icarus | 10 | Icarus 13.0 does not parse an array method call with a `with` clause ("syntax error", "Malformed statement"), so every locator method of IEEE 1800-2023 7.12.1 is rejected, and it does not support the unpacked structure elements of one case; Verilator 5.052 and xezim 0.11.3 compile the cases. The [pre-exclusion diagnostics](verification/sv/limitations/array-locators-icarus.json) retain a reduced source. |
| `sv_verilator_array_locator_index_argument` | compile | verilator | 1 | Verilator 5.052 rejects the index argument of `q.find(e, pos) with (...)` and an omitted iterator argument before it; IEEE 1800-2023 7.12 (Syntax 7-5) permits both and 7.12.4 renames the index method. xezim 0.11.3 compiles the case but finds no element. [Standalone probe](verification/repros/sv_array_locator_index_argument.json). |
| `sv_verilator_array_locator_associative_order` | execute | verilator | 1 | Verilator 5.052 orders `int` associative indices as unsigned (its `foreach` visits 3, 10, -5), so `find_index` returns 3 before -5 and `max with (item.index)` selects the element at -5. IEEE 1800-2023 7.8.4 orders a signed index type numerically as signed. xezim 0.11.3 returns empty queues for associative arrays. [Standalone probe](verification/repros/sv_array_locator_associative_order.json). |
| `sv_verilator_wide_signed_associative_order` | execute | verilator | 1 | Verilator 5.052 orders the indices of an associative array with a signed `bit [127:0]` index as unsigned (its `foreach` visits 0, 5, -1). IEEE 1800-2023 7.8.4 orders an integral index of any width numerically by the signedness of the index type; Verilator orders unsigned `bit [64:0]` and packed structure indices as expected. xezim 0.11.3 orders neither (`wide_associative_keys` in its review). [Standalone probe](verification/repros/sv_wide_associative_keys.json). |
| `sv_verilator_array_locator_fixed_indices` | execute | verilator | 1 | Verilator 5.052 gives locator methods of `int down[3:0]` and `byte bytes[2:5]` element positions from the right bound instead of indices, so `find_first_index` searches from the right and `item.index` never equals 4, and `min` of `byte` elements `{1, -2, 3, -4}` returns 1. IEEE 1800-2023 7.12.1 and 7.12.4 use the declared indices from the leftmost one, and 6.11 makes `byte` signed. xezim 0.11.3 shares the index errors. [Standalone probe](verification/repros/sv_array_locator_fixed_indices.json). |
| `sv_verilator_typename_spelling` | execute | verilator | 4 | Verilator 5.052 spells `$typename` differently from IEEE 1800-2023 20.6.1: it drops a signing other than the default (`logic signed [0:7]` gives `logic[0:7]`, `int unsigned` gives `int`), writes `shortreal` as `real` and `bit [3:0][1:0]` as `bit[1:0][3:0]`, writes enumeration values in hex separated by semicolons without the base type (`enum{R=2'h0;G=2'h2;}`), drops `packed` and `signed` from structs, and writes a variable of a class type parameter as `PARAMTYPEDTYPE 'T'`. xezim 0.11.3 deviates too (`sv_typename` in its review). Reduced sources: [vectors](verification/repros/sv_typename_vectors.json), [aggregates](verification/repros/sv_typename_aggregates.json), [classes](verification/repros/sv_typename_classes.json), [constants](verification/repros/sv_typename_constant.json). |
| `sv_icarus_typename_operands` | compile | icarus | 5 | Icarus 13.0 rejects a data type operand of `$typename` ("Type names are not valid expressions here."), a class-scoped type operand such as `$typename(Holder::T)` and the class parameter port lists `#(type T = int)` and `#(typename_scope_pkg::count_t N = 3)` (syntax errors), and an unpacked structure ("sorry: Unpacked structs not supported."), which IEEE 1800-2023 20.6.1, 8.23, 8.25 and 7.2 define; the same reduced sources and the [scoped-operand source](verification/repros/sv_typename_scopes.json) record them. |
| `sv_verilator_typename_method_call` | compile | verilator | 1 | Verilator 5.052 rejects a string method on the result of `$typename` (`$typename(int).len()`: "Not expecting BASICDTYPE under a ATTROF in dotted expression"). IEEE 1800-2023 20.6.1 returns a string, 6.16.1 defines `len()` and A.8.2 permits a system function call as a method call root; xezim 0.11.3 compiles the case but deviates (`sv_typename` in its review). [Reduced source](verification/repros/sv_typename_scopes.json). |
| `sv_verilator_increment_in_conditional_operand` | compile | verilator | 2 | Verilator 5.052 rejects `++` and `--` in an arm of `?:` and in the right operand of `->` ("Unsupported: Pre/post increment/decrement operator within a logical expression"). IEEE 1800-2023 11.4.2 allows them in any expression; Icarus 13.0 and xezim 0.11.3 compile both cases. [Standalone probe](verification/repros/sv_increment_decrement_conditional_operands.json). |
| `sv_icarus_increment_operands` | compile | icarus | 2 | Icarus 13.0 rejects `++` used as a value of a vector narrower than `int`, an array element or a packed structure member ("sorry: ++ operation is not yet supported on vector slice."), lacks queues and associative arrays in classes, and aborts on `++` of a class property in an expression. IEEE 1800-2023 11.4.2 allows the operators on any integral or real variable. The [pre-exclusion diagnostics](verification/sv/limitations/increment-decrement-icarus.json) retain a reduced source. |
| `sv_icarus_implication_short_circuit` | execute | icarus | 1 | Icarus 13.0 evaluates the right operand of `->` when the left one is false, so `(i == 0) -> (j++ > 0)` increments `j`; IEEE 1800-2023 11.4.7 skips it. xezim 0.11.3 shares the error. [Standalone probe](verification/repros/sv_increment_decrement_conditional_operands.json). |
| `sv_icarus_streaming_concatenation` | compile | icarus | 11 | Icarus 13.0 does not support streaming concatenation: it reports "sorry: Streaming concatenation not supported." for `{>>{...}}` and `{<<{...}}`, also as an assignment target, and rejects a stream with a slice size or a `with` range with syntax errors. IEEE 1800-2023 11.4.14 defines the streaming operators as expressions and assignment targets; Verilator 5.052 and xezim 0.11.3 compile the cases. The [pre-exclusion diagnostics](verification/sv/limitations/streaming-icarus.json) retain a reduced source. |
| `sv_verilator_streaming_with_range` | compile | verilator | 2 | Verilator 5.052 rejects `{>>{up with [1 +: 2]}}`, `{>>{down with [4:2]}}` and the dynamic array ranges `i_data with [1 +: 3]` and `o_data with [0 +: o_len]` ("Unsupported: with[] stream expression"). IEEE 1800-2023 11.4.14.4 (Syntax 11-5) permits a `with` range after a one-dimensional unpacked array and packs only the specified items, giving `32'h22330000`, and the nonexistent-entry value of Table 7-1 for an index outside `byte down [3:0]`, giving `32'h00112200`; an unpack resizes a dynamic array to the range. xezim 0.11.3 compiles the cases but ignores the ranges. Standalone probes: [fixed-size](verification/repros/sv_streaming_with_range.json), [dynamic](verification/repros/sv_streaming_dynamic_with.json). |
| `sv_verilator_streaming_partial_block_unpack` | execute | verilator | 1 | Verilator 5.052 unpacks `{<< 3 {x, z}} = 8'b1101_0011` (`logic [3:0] x, z`) into x = `4'b0110`, z = `4'b1011` by applying the pack's re-ordering to the source, so packing x and z again gives `8'b0111_0101`. IEEE 1800-2023 11.4.14.3 makes the unpack the reverse of the pack of 11.4.14.2, giving x = `4'b1110`, z = `4'b0110`, which pack back to the source; the orders differ only when the last block is partial. xezim 0.11.3 gives Verilator's values. [Standalone probe](verification/repros/sv_streaming_partial_block_unpack.json). |
| `sv_verilator_streaming_dynamic_target` | compile | verilator | 1 | Verilator 5.052 generates C++ that g++ rejects for `d = {<< byte {32'h11223344}}` with `byte d[]`: it assigns the packed constant to the dynamic array ("no match for 'operator='"). IEEE 1800-2023 11.4.14 resizes a dynamically sized target to hold the stream. Its probes also right-align the stream of a queue in a wider fixed-size target, which 11.4.14 fills with zero bits on the right. [Standalone probes](verification/repros/sv_streaming_dynamic_verilator.json). |
| `sv_verilator_streaming_empty_queue_operand` | compile | verilator | 1 | Verilator 5.052 generates C++ that g++ rejects for `i = {>>{q, 16'h1234}}` with an empty `byte q[$]` ("invalid cast from type 'VlQueue<unsigned char>' to type 'IData'"). IEEE 1800-2023 11.4.14.1 streams every element of a queue operand, none of an empty one, giving `32'h12340000`; xezim 0.11.3 passes the case. [Standalone probes](verification/repros/sv_streaming_dynamic_verilator.json). |
| `sv_verilator_streaming_dynamic_unpack` | compile | verilator | 1 | Verilator 5.052 stops with an internal error ("V3Expand.cpp:574: Width mismatch") at `{<< 8 {o_header, o_len, o_data, o_crc}} = pkt` with `byte o_data[]`, and generates a `VL_STREAML_RII` call that g++ rejects for `{>> {o_data}} = {<< byte {o_data}}`. IEEE 1800-2023 11.4.14.4 and 6.24.3 make the unpack greedy: the dynamic array takes the bytes left after the fixed-size items. [Standalone probes](verification/repros/sv_streaming_dynamic_verilator.json). |

The `string_format` cases compare `$sformatf`, `$sformat` and `$swrite` with
`$display` / `$write` of the same format and arguments. The [Icarus observations](verification/sv/limitations/string-format-icarus.json)
retain the three failing runs with reduced adapter-free sources; the remaining
cases pass in all three tools, except that Verilator 5.052 does not run the
four-state case. `%m` is checked only in Celox, as each adapter wraps the
design in its own testbench hierarchy. The `pattern_format` cases print `%p`
of containers, strings, enum values and class handles; the [observations](verification/sv/limitations/pattern-format.json)
retain the standalone Verilator, Icarus and xezim outputs.

The `array_locators` cases check the locator methods of IEEE 1800-2023 7.12.1
on queues, dynamic, associative and fixed-size arrays. Icarus 13.0 does not
parse them; Verilator 5.052 passes the remaining cases, except that it does
not run the four-state case. xezim 0.11.3 fails on locator results used as
operands, string `min`, associative arrays, enum methods of the iterator,
whole-structure comparisons of the iterator, `unique` of X and Z values and
the index argument (`sv_array_locator_*` in the xezim review), as the
[standalone probe](verification/repros/sv_array_locator_operands_xezim.json)
shows.

The `increment_decrement` cases use `++` and `--` as statements and inside
expressions (IEEE 1800-2023 11.4.2). xezim 0.11.3 evaluates the right operand
of `->` when the left one is false and runs the side effects of a `repeat`
count twice (`sv_implication_short_circuit` and
`sv_repeat_count_evaluated_twice` in the xezim review, see the
[repeat probe](verification/repros/sv_increment_decrement_repeat_count.json)).

The `streaming` cases pack and unpack streaming concatenations (IEEE 1800-2023
11.4.14). Icarus 13.0 does not support them; Verilator 5.052 passes the other
fixed-size cases and fails to build every dynamically sized one. xezim 0.11.3
ignores `with` ranges, unpacks an unpacked array source from its right index,
shares Verilator's partial-block unpack, leaves an unpacked subarray target
such as `sub[0]` unwritten, pads a string target with NUL characters, makes a
one-element queue of a cast to a module's queue typedef in an instantiated
module, sizes the dynamic array of a greedy unpack one element short and
never writes a nonblocking streaming target such as
`{<< 4 {hi, lo}} <= a` (`sv_streaming_*` in the xezim review, see the
[array order](verification/repros/sv_streaming_unpack_array_order_xezim.json),
[subarray](verification/repros/sv_streaming_subarray_target_xezim.json),
[string](verification/repros/sv_streaming_string_target_xezim.json),
[typedef](verification/repros/sv_streaming_module_queue_typedef_xezim.json),
[greedy unpack](verification/repros/sv_streaming_dynamic_unpack_xezim.json)
and [nonblocking target](verification/repros/sv_streaming_nonblocking_target_xezim.json)
probes).

The [system-function edge-case evidence](verification/repros/system_function_edge_cases.json)
retains the failed Icarus runs and minimal sources. Cover comparisons enable
Verilator user coverage so pass actions execute; this adds no coverage-report
contract to Celox. The readmem corroboration passes Icarus, which warns for
both short and long files. Verilator 5.052 aborts on the negative-index memory
in that reproducer; it is not counted as a successful comparison.

### Icarus nested interfaces

Icarus 13.0 reports `Module instantiations are not allowed in interfaces` for
`interface::test_nested_interface_instance`, whose instantiated target is an
interface. Verilator 5.052 executes the same emitted Veryl design successfully.
The [retained diagnostic](verification/repros/interface_nested_icarus.json)
records this compile limitation.

Class randomization (`sv_icarus_class_randomize`) excludes the three cases
`class::unconstrained_randomize`, `class::randomize_without_rand_members` and
`wide_class_properties::wide_random_properties_fill_every_word` from Icarus
13.0. It rejects the built-in `randomize` and `srandom` methods during
elaboration; [the original diagnostics](verification/repros/sv_class_randomize_icarus.json)
remain available. The cases pass Verilator and Celox.

## Veryl analyzer floating-point constant expressions

Veryl analyzer 0.22 can fold negative `f32` casts and dependent floating-point
constants or parameters incorrectly before Celox lowering. The Veryl consumers
of `floating_point::integral_constants_from_float` are ignored with their
assertions preserved; the emitted SystemVerilog consumer, Icarus, and Verilator
pass. Celox's display tests retain additional ignored reproductions for inline
negative constants, named constants, and hierarchical parameter overrides.
Runtime floating-point display and assertion tests remain enabled.

These upstream errors are deferred under
[#1657](https://github.com/celox-sim/celox/issues/1657). The analyzer's default
constant folding remains enabled: globally disabling it also breaks integer
constant selects used in generate conditions, including existing linear SEC
and LFSR regressions.

## Veryl reference simulator floating-point values

The Celox backend harness excludes Veryl 0.22.0's in-process reference simulator
for six `floating_point` cases while preserving their assertions. A focused
run on 2026-10-21 observed these mismatches:

| Case | Expected | Veryl reference result |
| --- | --- | --- |
| `arithmetic_and_rounding` | integer conversion of 7.0 / 2.0 = 4 | 3 |
| `f32_precision_and_conversion` | numeric integer result | IEEE f32 payload `0x40800000` |
| `scalar_port_and_function_conversions` | implicit port conversion of 3.5 = 4 | 3 |
| `sequential_float` | clocked integer conversion of 1.5 = 2 | 0 |
| `unknown_integer_conversion` | unknown integer bits become zero, giving `0xa0` | unknown bits retained (`0xax`) |
| `formatted_display_and_write` | numeric `%0.2f` output bytes | literal `%0.2f` text; in-process adapter has no output capture API |

These exclusions concern the in-process Veryl simulator only. The Verilator and
Icarus adapters have their own case-specific verification and tool limitations.

### External floating-point observations

Focused runs on 2026-10-21 with Verilator 5.052 and Icarus 13.0 observed:

- Both tools return `16777217` where FP32 storage must round to `16777216`
  in Veryl `floating_point::f32_precision_and_conversion` and SV
  `floating_point::shortreal_storage_precision`. The FP64 comparisons pass.
- Verilator rejects the real-output-to-integer-port connection in Veryl
  `floating_point::scalar_port_and_function_conversions` and SV
  `floating_point::real_ports_and_subroutines`. Icarus passes these cases.
- Verilator reports the Veryl `unknown_integer_conversion` case unsupported
  because its adapter does not execute four-state expectations; Icarus passes.

The assertions remain enabled and the external runners continue reporting these
failures/unsupported cases; no retained JSON baseline or exclusion manifest was
changed. Other FP64 arithmetic, rounding, bit conversion, comparison and
sequential cases passed both external tools in these focused runs.

The additional SV conversion-function and zero-divisor cases pass Icarus.
Verilator 5.052 instead interprets unsigned `32'hffffffff` passed to `$itor`
as positive `4294967295.0` rather than the signed 32-bit integer `-1.0`, and
returns false for the self-inequality check on `0.0 / 0.0`. Its positive and
negative infinity checks pass. These differences remain visible in the
external results for `real_conversion_functions` and `real_zero_divisor`.

The SV `real_display_formats`, `real_display_negative_zero`, and
`real_file_display_formats` cases pass Icarus 13.0, including real/shortreal
arguments, numeric integer conversion, expressions, field width, precision,
scientific/general output, negative zero, and file display/write formatting.
Verilator 5.052 rejects the `+` formatting flag in `real_display_formats` as
an unknown display format code. It prints a lowercase `e` for the uppercase
`%E` conversion in `real_display_negative_zero`; the negative-zero value is
otherwise correct. Its `real_file_display_formats` case passes. The shared
assertions remain enabled, and these external differences are not exclusions.

Randomization control (`sv_icarus_randomization_control`) excludes four new
`class::randomization_*` cases from Icarus 13.0: it rejects `randomize`, `srandom`
and property/object `rand_mode` calls. [Retained diagnostics](verification/repros/sv_randomization_control_icarus.json)
record the failures; they are not passing simulation results.

Verilator 5.052 has two narrower exclusions, recorded in the
[randomization control evidence](verification/repros/sv_randomization_control_verilator.json):

- `sv_verilator_inherited_srandom`: `class::randomization_inheritance` fails
  compilation with duplicate `srandom` declarations when the same derived
  object is seeded through derived and base handles (IEEE 1800-2023 18.6.2,
  18.13.3). Assertions for hidden inherited members and hook dispatch remain.
- `sv_verilator_rand_mode_bit_argument`: `class::randomization_mode_bit_argument`
  reports two errors because both forms of `rand_mode(2)` enable the variable.
  The setter's formal is `bit` (18.8), so the required conversion truncates 2 to
  0. Generated C++ confirms that Verilator uses 1. The normal 0/1 mode control,
  inline member selection and pre-hook control cases pass Verilator.

Enum class randomization (`sv_icarus_enum_randomization`) excludes the four
`class::randomization_enum_*` cases from Icarus 13.0 because it cannot elaborate
class randomization methods. [Original diagnostics](verification/repros/sv_enum_randomization_icarus.json)
retain the failures without changing the shared assertions.

Verilator 5.052 passes the direct enum and inherited enum cases, but treats a
typedef alias of an enum as the underlying integer during randomization
(`sv_verilator_enum_alias_randomization`). The generated randomizer assigns raw
8-bit random values rather than selecting declared enum values, contrary to
IEEE 1800-2023 18.3. Only `class::randomization_enum_alias` is excluded;
[the mismatch evidence](verification/repros/sv_enum_randomization_verilator.json)
retains its unchanged domain assertion.

Scope enum randomization has two narrow tool exclusions for
`system_functions::scope_randomize_enum_values` and
`system_functions::scope_randomize_enum_order`. Icarus 13.0 rejects scope
randomization calls (`sv_icarus_scope_enum_randomize`;
[compile diagnostics](verification/repros/sv_scope_enum_randomize_icarus.json)).
Verilator 5.052 generates `basicStdRandomization` calls using only integer widths,
without the enum domain, and draws undeclared values (`sv_verilator_scope_enum_randomize`;
[mismatch evidence](verification/repros/sv_scope_enum_randomize_verilator.json)).
IEEE 1800-2023 18.3 and 18.12 require the declared enum domain. The shared
assertions remain unchanged, including the direct-enum case without an alias.

Cyclic randomization (IEEE 1800-2023 18.4.2) retains narrow external
exclusions: Icarus 13.0 cannot elaborate the three `randomization_cyclic_*`
cases ([diagnostics](verification/repros/sv_randc_icarus.json)). Verilator
5.052 passes the integer and direct-enum domain case, but emits duplicate
`srandom` declarations for the inheritance/control case and draws undeclared
values for an enum typedef alias ([evidence](verification/repros/sv_randc_verilator.json)).
The original cycle, mode and domain assertions remain unchanged.

Generic interconnect nets (IEEE 1800-2023 6.6.8) have no external
corroboration: Verilator 5.054 reports `%Error-UNSUPPORTED: interconnect`
for every declaration and Icarus 13.0 rejects the syntax, so all
`interconnect::*` cases are excluded for both tools
(`sv_interconnect_external_simulator_support`). xezim 0.11.4 accepts the
syntax and passes the scalar chains, but does not resolve each element
of an interconnect array to its own net type (6.6.8) and does not merge
the dominating net type of connected ports (23.3.3.7.1), so the array
and `wand` cases are excluded for xezim only
(`sv_xezim_interconnect_arrays_and_resolution`). Celox implements the
merged-net semantics and runs every assertion.

## SystemVerilog packed unions

The `unions` shared group covers hard and soft packed untagged unions. With
Verilator 5.052, `packed_overlay`, `soft_overlay`, and `soft_signed_ports` pass;
the two four-state cases report `unsupported` through the existing state-mode
check.

Icarus 13.0 rejects `union soft` declarations in `soft_overlay`,
`soft_signed_ports`, and `soft_wide_four_state` during compilation.
`packed_overlay` passes. `packed_mixed_state` fails when reading a `bit` member
from mixed `logic`/`bit` union storage: for `8'b1010xxxx`, it returns
`8'b1010xxxx` instead of `8'b10100000`. A direct procedural probe reproduces
this independently of the shared harness; writing through the `bit` member
converts X to zero correctly. IEEE 1800-2023 7.3.1 requires conversion from
four-state to two-state when reading a two-state member.

These cases remain enabled with their original assertions and no exclusions.
The [retained Icarus evidence](verification/sv/icarus/unions.json) records the
three compilation failures and the read mismatch with their exact diagnostics;
the full-suite gate accepts only those unchanged failures, never a passing
result in their place. Reproduce with `verify-sv-verilator` or
`verify-sv-icarus` and `--filter unions::`. Normal reports are written under
`target/sv-verilator/` and `target/sv-icarus/`.

## SystemVerilog tagged packed unions

The `tagged_unions` shared group covers constructors (including `void`),
nested tags, checked member reads and writes, conditional/short-circuit access,
typed casts and ports, clocked copies, signed payloads and wide four-state values.
Task/function output and inout arguments retain writable members (including
concatenations and nested members), with live tag checks before the call and
before copy-out. System-function destinations and seeds use the same checks.
Whole-union output/inout actuals require the same declared union type as the
formal; integral formals and system outputs cannot fabricate a union tag.
Function returns and argument defaults accept context-typed `tagged` constructors;
default expressions retain the enclosing declaration scope. Checked
member arguments retain their runtime checks even when expression inlining
would otherwise discard an unused formal.
Layout and access rules follow IEEE 1800-2023 7.3.2 and 11.9. Invalid active-tag
access is tested separately in Celox's runtime-event harness.

Verilator 5.052 rejects `void` and `tagged` expressions in the seven two-state
cases; its adapter reports the two four-state cases as unsupported. Icarus 13.0
rejects all nine cases during parsing. The cases remain executable with their
original assertions and no exclusions. Reviewed compilation diagnostics are
retained in [Verilator evidence](verification/sv/verilator/tagged_unions.json)
and [Icarus evidence](verification/sv/icarus/tagged_unions.json), with exact
failure matching in the full-suite gate. Reproduce with `verify-sv-verilator`
or `verify-sv-icarus` and `--filter tagged_unions::`.

This implementation supports scalar packed tagged unions, and unpacked
tagged unions whose members have a packed form (such as unpacked structures
of integral members), which are laid out the same way. Pattern matching in
`case`/`if` conditional predicates and conditional expressions
(IEEE 1800-2023 12.6) is supported for values of integral, structure and
tagged union type whose scrutinee has a declared type. Continuous or
concatenation drivers of tagged members remain unsupported. Whole-union copies through ports and
continuous assignments are supported. Port connections currently require a
signal of the same declared tagged union type; constructor expressions at
instance connections require an intermediate typed signal. Use four-state simulation to preserve
undefined initial tags and unused payload bits.


Whole-value equality currently compares the packed representation, including
undefined payload padding. The review request for active-payload-only equality
needs a specification ruling and is tracked in
[issue #1889](https://github.com/celox-sim/celox/issues/1889); it is not yet a
confirmed conformance defect. Equality behavior is unchanged pending that
investigation.


### Detached children of functions in Icarus

IEEE 1800-2023 13.4.4 permits `fork ... join_none` inside a function,
including delays and task calls in its detached children. The six
`fork_control::function_join_none_*` cases exercise these exceptions while
keeping the function itself nonblocking. Icarus 13.0 rejects all six with
`functions cannot have delay statements`; the timed-task child also reports
`Functions cannot enable/call tasks`. The exact compile failures remain
executed evidence in [the Icarus report](verification/sv/icarus/fork_control.json),
not exclusions or passing assertions. Pinned xezim 0.11.3 passes all six;
Verilator 5.052 passes the five two-state cases and its adapter does not support
the four-state case. Reproduce with `verify-sv-icarus --filter
fork_control::function_join_none_`.

### Deferred assertions in fork processes

`fork_deferred::` checks the process-local report queues of IEEE 1800-2023
16.4.1, their event/wait flush points (16.4.2), and cancellation (16.4.4).
Natural completion retains queued reports; a zero-delay resumption does not
flush them. Observed reports mature before Reactive program activity and
cannot subsequently be flushed, while Final reports remain flushable until
Postponed. These cases remain executable with their original assertions.

The reviewed [xezim observations](verification/sv/xezim/fork_deferred.json)
include missing sibling/parent reports, a cancelled child report surviving,
and missing reports after `#0`. The [standalone zero-delay source](verification/repros/fork_deferred_zero_delay.sv)
and [observed output](verification/repros/fork_deferred_zero_delay.json)
reproduce the latter without the suite emitter. The
[Verilator observations](verification/sv/verilator/fork_deferred.json) retain
incorrect sibling reports and internal compiler faults as mismatches and
compile errors respectively. The [Icarus observations](verification/sv/icarus/fork_deferred.json)
retain its explicit unsupported-deferred-assertion diagnostics as compile
errors; disabling assertions would not validate these cases.

The daily gate matches these exact reviewed classifications and diagnostics;
none becomes an exclusion or a pass. Reproduce with `verify-sv-xezim`,
`verify-sv-verilator`, or `verify-sv-icarus` and `--filter fork_deferred::`.

For these nine cases, xezim 0.11.3 records 2 passes and 7 mismatches;
Verilator 5.052 records 2 passes, 3 mismatches, 3 compiler faults, and
1 unsupported four-state case; Icarus 13.0 records 9 compile errors.
In the Reactive-wakeup case, xezim loses the matured Observed report,
while Verilator also emits the Final report that the wait resumption must flush.

### Z expressions inside exact comparisons in Verilator

The `operators::two_state_case_equality_*` regressions keep runtime storage
two-state while testing literal X/Z in expressions (IEEE 1800-2023 11.4.5
and 12.5; issue #2136). Icarus 13.0 passes all five cases. Verilator 5.052
passes `keeps_call_effects_and_loaded_bytes`, but rejects the other four
with `Unsupported tristate construct` or `Unsupported: tristate in top-level IO`.
Their actual compile diagnostics are retained in
[the Verilator operators report](verification/sv/verilator/operators.json);
they remain executed cases rather than exclusions. Reproduce with
`verify-sv-verilator --filter two_state_case_equality --jobs 1`.

### Constraint modes

The `class::constraint_mode_*` cases keep the assertions required by IEEE
1800-2023 18.9 and 18.5.2. Icarus 13.0 rejects constraint declarations.
Verilator 5.052 passes the pre-hook mode case, but treats integer `2` as enabled
instead of converting the setter argument to `bit` zero, and does not apply
base-handle mode changes to an overridden constraint. See
[the retained observations](verification/repros/sv_constraint_modes.json).
Celox runs these assertions on all registered backends.

### Class type-parameter qualifiers

The two `class::type_parameter_*` cases keep `TYPE::value` bound to the
class selected by the type parameter, including an out-of-block method; a
real package named `TYPE` remains visible outside that class (IEEE 1800-2023
6.20.3, 8.23, 8.24 and 8.25.1). Icarus 13.0 rejects both during compilation.
Their exact diagnostics remain executed failures in
[the Icarus class report](verification/sv/icarus/class.json), with individual
case checks in `retained_reports.rs`. No assertion or exclusion changes.

The xezim 0.11.3 source pinned at `5eab5f2` still loses the class static
member lookup. Its exact mismatch remains an executed failure in
[the xezim class report](verification/sv/xezim/class.json), reviewed against
IEEE 1800-2023 6.20.3, 8.23, 8.24, 8.25.1 in
[the xezim review](verification/xezim-review.json). The
[adapter-free source](verification/repros/sv_class_type_parameter_xezim.sv) and
[observations](verification/repros/sv_class_type_parameter_xezim.json)
retain the separate top and wrapped runs. The validation build regenerated
the dependency lock in an isolated Nix package because the repository lock
names a different xezim-core revision. No simulator source changes were used.

### Class typedef qualifiers

The two `class::type_alias_*` cases keep class aliases usable before `::`,
including alias chains, static state identity and a class-local alias visible
in an out-of-block method (IEEE 1800-2023 6.18, 8.23 and 8.24). Icarus 13.0
rejects the generic-class case with a syntax error and the lexical-scope case
with typedef/external-method diagnostics. Both remain executed failures in
[the Icarus class report](verification/sv/icarus/class.json), with individual
case checks in `retained_reports.rs`. No assertion or exclusion changes.

The xezim 0.11.3 source pinned at `5eab5f2` passes `type_alias_members`,
but still loses the class static member lookup in `type_alias_lexical_scopes`. Its exact mismatch remains an executed failure in
[the xezim class report](verification/sv/xezim/class.json), reviewed against
IEEE 1800-2023 6.18, 8.23, 8.24 in
[the xezim review](verification/xezim-review.json). The
[adapter-free source](verification/repros/sv_class_type_alias_xezim.sv) and
[observations](verification/repros/sv_class_type_alias_xezim.json)
retain the separate top and wrapped runs. The validation build regenerated
the dependency lock in an isolated Nix package because the repository lock
names a different xezim-core revision. No simulator source changes were used.

### Imported class member types

The `class::imported_member_type_*` cases check typedefs and type parameters
of concrete package-class specializations, inherited types, re-exports and
local typedef overrides (IEEE 1800-2023 6.18, 8.13, 8.23, 8.25).
The declaring specialization fixes each type; a caller's same-named
parameter does not resize it. Verilator 5.052 passes both cases.

Icarus 13.0 rejects both generic class declarations during parsing. The
xezim 0.11.3 sources pinned at `5eab5f2` lose the default Box specialization's
member width and, in a non-top module, both value-dependent member widths.
They also resolve the inherited/type-parameter members to 32-bit types instead
of 3 and 7 bits. The exact failures remain executed evidence in the
[Icarus class report](verification/sv/icarus/class.json) and
[xezim class report](verification/sv/xezim/class.json), with specification
review in [the xezim review](verification/xezim-review.json).

Adapter-free [dimension source](verification/repros/sv_imported_member_types_dimensions_xezim.sv)
and [observations](verification/repros/sv_imported_member_types_dimensions_xezim.json),
and [inheritance source](verification/repros/sv_imported_member_types_inheritance_xezim.sv)
and [observations](verification/repros/sv_imported_member_types_inheritance_xezim.json)
retain Top and Wrapped runs. The xezim validation build used the existing Nix
recipe with a regenerated dependency lock, with no simulator source changes.
Assertions and exclusions are unchanged.

### Conditional events across hierarchy and automatic fork scopes

The four additional `timing::iff_*` regressions preserve strict event-time
conditions (IEEE 1800-2023 9.4.2.3) and shared automatic lifetimes (6.21).
[Standalone Top and Wrapped probes](verification/repros/sv_iff_hierarchy_automatic.json)
reproduce Verilator 5.052's late hierarchical gate and shared-local LIFETIME rejection,
and Icarus 13.0's unsupported event syntax. The installed xezim 0.11.3 build
misorders gates and does not reflect the shared automatic gate update. Its six
failures remain executed evidence, not exclusions. The current flake pin could
not be built because the dependency lock references a different xezim-core revision;
the evidence identifies the installed binary and does not claim current-pin coverage.

### Fine-grain process control

The six `fork_control::process_*` cases exercise the built-in `process` class
(IEEE 1800-2023 9.7, and 18.13.3–18.13.5 for RNG state). Output variables are
explicitly initialized. They retain identity after completion, preserve finished
states, cancel descendants through completed parents, wait for completion,
suspend/rearm delay/event/level waits, and preserve process RNG state through
class properties and queues. Icarus 13.0 rejects all six process declarations;
the exact compile diagnostics remain executed failures in
[the Icarus report](verification/sv/icarus/fork_control.json).

Verilator 5.052 passes identity/status and RNG/handle storage. Its built-in
`verilated_std.sv` explicitly reports `std::process::suspend() not supported`,
causing the two suspend cases to fail at runtime. It also fails the finished
parent/descendant and status-wait cases. These four executed failures remain in
[the Verilator report](verification/sv/verilator/fork_control.json).

Pinned xezim 0.11.3 (`5eab5f2`, core `1947ac68`) passes three cases. The other
three show a finished parent changed to KILLED while its descendants continue,
self-suspend returning without blocking and finished-state changes, and a resumed
event waiter consuming an edge from its suspended interval. These are recorded
as `sv_process-X1`, `sv_process-X2` and `sv_process-X3` in
[the review](verification/xezim-review.json) and remain executed mismatches in
[the report](verification/sv/xezim/fork_control.json).

Adapter-free Top/Wrapped sources and observations accompany each discrepancy:
[finished parent](verification/repros/sv_process_finished_parent_kills_descendants.sv),
[self suspend](verification/repros/sv_process_self_suspend_and_await.sv),
[status wait](verification/repros/sv_process_status_wait_and_disable.sv), and
[resumed waits](verification/repros/sv_process_suspend_and_resume_waits.sv),
each with a neighboring JSON file. The probes observe after the shared case's
deadline to avoid races. xezim was built from the pinned sources with the existing
Nix recipe and a regenerated dependency lock in an isolated validation package;
no simulator source changes were used. No assertions or exclusions are weakened.

The review regressions also cover a user package named `process`, implicit
program completion after self/external `kill()`, and output from `final`
procedures. Explicit-finish final output passes all three external tools.
Verilator and Icarus resolve the user package correctly; xezim replaces the
package's `self()` call with the built-in method (`sv_process-X4`). Icarus
rejects the two process-kill cases during compilation. Verilator and xezim
continue the design clock after cancellation of the last program initial;
all three tools also miss normal program completion in the added final case
(24.3). The generated testbench introduces no auxiliary program when a script
starts with `run_to_finish`. Adapter-free Top/Wrapped observations confirm the
namespace and completion discrepancies:
[package scope](verification/repros/sv_process_package_scope.sv),
[self kill](verification/repros/sv_process_program_self_kill.sv),
[external kill](verification/repros/sv_process_program_external_kill.sv), and
[normal completion](verification/repros/sv_process_program_normal_completion.sv).
The ten exact new failures remain executed, retained results, with no change
to existing rows or assertions; the four xezim mismatches are reviewed as
`sv_process-X4` and `sv_process-X5`.

`fork_control::process_program_exit_wakes_sibling_observers` checks that `$exit`
notifies await/status observers in another program (24.7). Verilator and xezim
instead end the entire simulation at the Producer's `$exit`, although Consumer
is still live; Icarus rejects the process handle declaration. The three exact
failures remain executed results. The adapter-free
[program-exit observer source](verification/repros/sv_process_program_exit_observers.sv)
and its adjacent JSON reproduce premature completion as Top and Wrapped;
xezim is reviewed as `sv_process-X6`.

`fork_control::process_handles_index_associative_arrays` indexes associative
arrays with process handles (IEEE 1800-2023 7.8, 9.7), as UVM's `uvm_tlm_fifo`
tracks its blocked getters. Verilator 5.052 and xezim 0.11.3 pass it; Icarus
13.0 rejects its `mailbox` property and process declarations, and that exact
compile failure remains an executed result in
[the Icarus report](verification/sv/icarus/fork_control.json).

The mutual status-wait regression must advance to the cancellation at 3 and
report `checks=2`, `observed_at=3`. xezim passes; Verilator reports zero for both
outputs, also in the adapter-free
[mutual-wait source](verification/repros/sv_process_mutual_status_waits.sv).
Cleanup after a final procedure kills the last program passes Verilator and
xezim. Icarus rejects both new process declarations. Only these three exact
failures are appended; existing rows, assertions and exclusions are unchanged.

The qualified-type regression preserves a user package's 64-bit `state` and
128-bit `payload` typedefs and passes all three external tools. The shared-final
identity/RNG regression passes Verilator; xezim exposes different handles and
RNG continuations on its second and third final visits (`sv_process-X8`). The
saved handle/state are explicitly initialized before finish. The ancestor-kill
case checks the caller's RNG through a surviving process; Verilator and xezim
continue the child past its ancestor's kill (`sv_process-X7` in xezim).
Adapter-free Top/Wrapped observations are retained for
[final identity](verification/repros/sv_process_final_identity.sv) and
[ancestor cancellation](verification/repros/sv_process_ancestor_kill_rng.sv).
Icarus rejects the two process-handle cases. Only these five exact failures
are appended, with the original assertions and existing rows preserved.

Three further resume regressions cover process calls nested after a level wait,
an automatic compound event changed during suspension, and a finished program
process whose handle is resumed after `$exit` (9.7, 24.7). The nested level-wait
case passes pinned xezim. Verilator reports unsupported `suspend()` in the level
and program-exit cases, and rejects the shared automatic event operands with
`LIFETIME`, despite the enclosing scope lasting through its fork children (6.21).
Icarus rejects all three process-handle declarations. Their six exact failures
remain executed results.

xezim already wakes the automatic-expression waiter at time 0, before either
operand changes: `hits=1, event_at=0` at times 1, 3 and 5 instead of `0, 0`
(`sv_process-X9`, 9.4.2). This fails before the intended resume check. It also exits
the whole simulation at the Producer's `$exit` at 2 (`sv_process-X6`). The
adapter-free [automatic-event source](verification/repros/sv_process_resume_automatic_event.sv)
and [program-exit source](verification/repros/sv_process_resume_after_program_exit.sv),
with adjacent JSON observations, reproduce both as Top and Wrapped. Celox
passes both tops in both state modes, including the expected event at 6 and
finished-handle no-op at the original delay deadline. Only the eight new exact
external failures are appended; prior rows, assertions and exclusions remain.
### Package constants in class defaults

`class::package_constant_class_defaults` binds class parameter defaults and
method references to the declaring package's `WIDTH=5`, despite a caller module
with its own `WIDTH=29` (IEEE 1800-2023 8.25 and 23.9). The two default
specializations and one explicit specialization return a sum of 230.
Verilator 5.052 passes. Icarus 13.0 rejects the generic class declaration;
its exact compile diagnostic remains an executed failure in
[the Icarus class report](verification/sv/icarus/class.json).

The pinned xezim 0.11.3 (`5eab5f2`, core `1947ac68`) instead returns 830,
consistent with capturing the caller's constant. This is the existing
`sv_class-X5` default-scope discrepancy in [the review](verification/xezim-review.json).
The [adapter-free source](verification/repros/sv_class_constant_defaults_xezim.sv)
and [observations](verification/repros/sv_class_constant_defaults_xezim.json)
reproduce it as both Top and Wrapped. The validation build uses the pinned
sources and a regenerated dependency lock, without simulator source changes.
Its exact mismatch remains an executed failure in
[the xezim class report](verification/sv/xezim/class.json).
No assertions or exclusions are weakened.

### Property writes through handle-array elements in xezim

`property_selects::property_selects_evaluate_the_object_and_value_once` writes
`hs[next()].p[7:4]`, where `hs[0]` holds the handle `a`: the write calls
`next()` once and changes `a.p` (IEEE 1800-2023 8.4 and 11.5.1). Verilator
5.052 passes. Icarus 13.0 rejects the selects (`sv_icarus_property_selects`).

xezim 0.11.3 leaves `a.p` unchanged under the suite's testbench. The
[adapter-free source](verification/repros/sv_handle_array_property_writes_xezim.sv)
and [observations](verification/repros/sv_handle_array_property_writes_xezim.json)
show that every property write through an element of a handle array, whole or
selected, is lost when the module is instantiated (top `Wrapped`) and works as
the top module. The review records it as `sv_handle_array_property_writes` in
[the xezim review](verification/xezim-review.json); the exact mismatch remains
an executed failure in
[the xezim property-select report](verification/sv/xezim/property_selects.json).

### Assignment-operator indices in xezim

`property_selects::property_selects_compound_indices_evaluate_once` evaluates
`a.p[i] += move_index()`, where `move_index()` sets `i = 1`. IEEE 1800-2023
11.4.1 evaluates a left-hand index expression of an assignment operator only
once, so bit 0 is read and written and `a.p` stays `8'h01`. Verilator 5.052
passes. Icarus 13.0 rejects the selects (`sv_icarus_property_selects`).

xezim 0.11.3 writes the sum into bit 1. The
[adapter-free source](verification/repros/sv_compound_assignment_index_xezim.sv)
and [observations](verification/repros/sv_compound_assignment_index_xezim.json)
show the same for a module variable, as Top and as Wrapped. The review records
it as `sv_compound_assignment_index` in
[the xezim review](verification/xezim-review.json); the exact mismatch remains
an executed failure in
[the xezim property-select report](verification/sv/xezim/property_selects.json).

### Package-class specializations requested by other scopes

The nine `class::foreign_generic_*` cases exercise package classes specialized
by modules and compilation-unit classes, including UVM-style factories. IEEE
1800-2023 8.25 requires matching specializations to share static state; 8.23
preserves the identity of class type arguments. The cases also check inherited
class declarations (8.13 and 8.18) and constructor defaults evaluated in the
subroutine's declaration scope (13.5.3). Static counters are explicitly
initialized to zero. A separate Celox API test checks equal class spellings in
distinct per-file compilation units; the portable shared cases use distinct
class names to accommodate both compilation-unit models allowed by 3.12.1.

| Tool | Passed | Compile errors | Mismatches |
| --- | ---: | ---: | ---: |
| Verilator 5.052 | 5 | 2 | 2 |
| Icarus 13.0 | 0 | 9 | 0 |
| xezim 0.11.3 | 3 | 0 | 6 |

These 19 exact failures remain executed evidence in the respective
[Verilator](verification/sv/verilator/class.json),
[Icarus](verification/sv/icarus/class.json), and
[xezim](verification/sv/xezim/class.json) class reports. Verilator separates an
equivalent default specialization, misbinds inherited declarations, rejects a
nested qualified member type, and encounters an internal error on a constructor
default function call. Icarus rejects these parameterized-class programs.
xezim differs on member types, nominal aliases, constructor identity, inherited
field widths, constructor default scope, and construction through a package
class type argument. The [xezim review](verification/xezim-review.json) links
each mismatch to its requirement and observed result.

[Six standalone probes and their observations](verification/repros/sv_foreign_generic.json)
retain direct output from Celox in both state modes, Verilator, and xezim. The
xezim build uses the exact pinned source `d491f948` and core `a25655a4` with the
existing Nix recipe and a regenerated dependency lock in an isolated validation
package. The repository's Nix package lock references a different core revision and
does not build. No simulator source, repository lock, assertions, or exclusions
were changed for these runs.

### Package constants in class type arguments

`class::package_constant_type_arguments` specializes a class in package
typedefs with `word_t = bit signed [W-1:0]` and with the inline type
`bit [W:0]`, both bounded by the package's `W=6`, despite a caller module with
its own `W=29` (IEEE 1800-2023 8.25 and 26.3). The widths and signedness of
the two specializations give a sum of 672. Verilator 5.052 passes. Icarus 13.0
rejects the generic class declaration; its exact compile diagnostic remains an
executed failure in [the Icarus class report](verification/sv/icarus/class.json).

The pinned xezim 0.11.3 returns 923: the inline packed type argument becomes
the 32-bit signed default `int`, the existing `sv_class-X2` discrepancy in
[the review](verification/xezim-review.json). The
[adapter-free source](verification/repros/sv_class_type_arguments_xezim.sv)
and [observations](verification/repros/sv_class_type_arguments_xezim.json)
reproduce it as both Top and Wrapped. Its exact mismatch remains an executed
failure in [the xezim class report](verification/sv/xezim/class.json).
No assertions or exclusions are weakened.

### Named enumeration and struct type arguments

`class::named_aggregate_type_arguments` specializes a class with two enums
and two packed structs of the same structure and a typedef of one enum
(IEEE 1800-2023 6.18, 6.19, 6.22.1 and 8.25). Each declaration gives its own
specialization and the typedef shares one, so the static counts and width read
21124. Verilator 5.052 passes. Icarus 13.0 rejects the generic class
declaration; its exact compile diagnostic remains an executed failure in
[the Icarus class report](verification/sv/icarus/class.json).

The pinned xezim 0.11.3 returns 11124: the typedef `alias_e` of `first_e`
makes a separate specialization, the existing `sv_class-X6` discrepancy in
[the review](verification/xezim-review.json). The
[adapter-free source](verification/repros/sv_class_named_aggregate_arguments_xezim.sv)
and [observations](verification/repros/sv_class_named_aggregate_arguments_xezim.json)
reproduce it as both Top and Wrapped. Its exact mismatch remains an executed
failure in [the xezim class report](verification/sv/xezim/class.json).
No assertions or exclusions are weakened.

### Enumeration typedefs of generate iterations

`class::generate_scope_enum_type_arguments` specializes a module class with an
enum typedef that each iteration of a loop generate block declares, and with
an iteration typedef of a module-scope enum. A generate block is a separate
scope (IEEE 1800-2023 27.4), and a typedef that is not in a package matches
itself only within the scope of its identifier (6.22.1), so each iteration's
`e_t` gives its own specialization while the alias gives one shared
specialization (8.25): the sum is 1212.

Verilator 5.052 and the pinned xezim 0.11.3 both return 2222: they give the
per-iteration enums one specialization. Icarus 13.0 rejects the generic class
declaration. The [adapter-free source](verification/repros/sv_class_generate_enum_arguments.sv)
and [observations](verification/repros/sv_class_generate_enum_arguments.json)
retain the Top and Wrapped runs of both simulators; the xezim discrepancy is
`sv_class-X15` in [the review](verification/xezim-review.json). The three
exact failures remain executed evidence in the
[Verilator](verification/sv/verilator/class.json),
[Icarus](verification/sv/icarus/class.json) and
[xezim](verification/sv/xezim/class.json) class reports.
No assertions or exclusions are weakened.

### Boolean concurrent assertion scheduling

The five `concurrent_assertions::*` cases retain their strict sampling and
region-order assertions (IEEE 1800-2023 16.5, 16.5.1, 16.12 and 16.14.1).
Icarus 13.0 rejects these property constructs. Verilator 5.052 reads the action
value before NBA and checks a newly asserted disable condition too early.
The installed xezim 0.11.3 instead executes one Reactive action before another
Observed predicate, suppressing the latter. Its mismatch remains executed
evidence, not an exclusion. [Top/Wrapped reproductions](verification/repros/sv_concurrent_regions.json)
identify the actual installed xezim binary; the current flake pin's stale dependency
lock prevented building that pin. No current-pin conformance is claimed.

`concurrent_assertions::subroutine_calls_in_actions` calls functions, tasks,
package subroutines and class methods from pass and fail actions (16.14.1).
Verilator 5.052 reads `data` in the pass action before its NBA (0 instead of 1),
and Icarus 13.0 rejects the action blocks. Pinned xezim 0.11.4 passes the case.

`concurrent_assertions::named_sequences_and_properties` instantiates named
properties and sequences, one declared after its assertion, with their own
clock and `disable iff` or the assertion's clock (16.8, 16.12). Pinned xezim
0.11.4 passes it; Verilator 5.052 aborts on a named sequence as an
antecedent and faults on a named property as a consequent, and Icarus 13.0
does not support the assertions. `named_sequence_leading_clock` checks the
semantic leading clock of 16.16.1: the explicit clock of an instantiated
sequence overrides the assertion's, and a clocked antecedent clocks the
implication. xezim 0.11.4 keeps the assertion's posedge (low_passed=2 instead
of 1) and does not evaluate the implication; Verilator 5.052 reports a
multiclocked property and Icarus 13.0 rejects the declarations.

### Sampled history in assertions

The five `concurrent_assertions::sampled_history_*` cases check IEEE 1800-2023
16.9.3, including nested sampling, gated history, selected history operands,
X/Z transitions and histories advancing while assertions are disabled.
[Focused observations and standalone probes](verification/repros/sv_sampled_history.json)
retain the external results without weakening assertions:

- Verilator 5.052 passes the basic predicates and explicit nesting. It rejects
  the gate argument of `$past`, reports the four-state case as unsupported, and
  evaluates `disable iff` before NBA: the disabled-history case passes once
  instead of twice. The latter extends the existing scheduling exclusion.
- Icarus 13.0 rejects all four concurrent-property cases. Its standalone clocked
  procedure compiles, but vvp reports undefined `$past` and `$sampled` functions.
- Pinned xezim 0.11.4 passes all four concurrent-property cases, including gates
  and disabled histories. It returns 1 instead of 0 for the first
  `$sampled(bits_value[$past(index)])` with `index=1` and `bits_value=4'b1010`:
  the default previous `bit` index is 0. Verilator and Celox return 0. The
  adapter-free probe reproduces this difference, which remains an executed
  mismatch rather than an exclusion.

### Class method ranges of module declarations

`class::method_ranges_of_scope_declarations` declares a module variable whose
class method return range uses `$bits` of it, and a module variable sized by
`$bits` of that method's result (IEEE 1800-2023 8.10 and 20.6.2): both read 8.
Verilator 5.052 passes. Icarus 13.0 rejects the class method call in the
declaration range. The pinned xezim 0.11.3 gives 1 for both, `sv_class-X16` in
[the review](verification/xezim-review.json); the
[adapter-free source](verification/repros/sv_class_method_scope_ranges_xezim.sv)
and [observations](verification/repros/sv_class_method_scope_ranges_xezim.json)
reproduce it as both Top and Wrapped. The two exact failures remain executed
evidence in the [Icarus](verification/sv/icarus/class.json) and
[xezim](verification/sv/xezim/class.json) class reports.
No assertions or exclusions are weakened.
### Reference arguments

The 18 `references::*` cases check that `ref` and `const ref` formals are the
actual itself (IEEE 1800-2023 13.5.2): variables, queues, strings, class handles,
class and static properties (also passed on to `output` and `inout` arguments) and
fixed-size array elements, with selects past the element writing nothing, across
task suspensions and concurrent activations. Celox passes all of them on every backend.

Verilator 5.052 passes 15. It rejects an `int` formal bound to a `bit signed [31:0]`
actual with "Ref argument requires matching types", although 6.22.2 makes the
types equivalent, and rejects two functions that also write a module variable with
`%Error-IMPURE` "External variable referenced by non-inlined function/task".
Icarus 13.0 compiles none: it reports "Reference ports not supported yet", a syntax
error for `const ref` or a `C::p` task argument, or "Overriding the default variable lifetime is not yet
supported" for the `automatic` locals. These are executed compile failures.

The installed xezim 0.11.3 build gives copy-in/copy-out results in nine cases: a
write through the formal is not seen through another name of the actual before the
return, two formals of one actual do not alias, suspended tasks miss concurrent
writes, and an element's index is evaluated again. A formal bound to a subarray
element neither reads nor writes it in a tenth. They are recorded as
`sv_ref_copy_semantics` and `sv_ref_subarray_element` in
[the review](verification/xezim-review.json) and remain
executed mismatches in [the report](verification/sv/xezim/references.json). The
[adapter-free Top/Wrapped probe](verification/repros/ref_arguments.sv) and
[its observations](verification/repros/ref_arguments.json) reproduce the same
values without the suite adapters; the observations are from the installed build,
not a current-pin validation.

The five `unpacked_structs::reference_*` cases pass `ref` and `const ref` formals
of unpacked structure type (13.5.2): variables, nested members, class properties
and their members, through virtual methods, across task suspensions, and with
handle and string members across heap collections. Celox passes all of them on
every backend. Verilator 5.052 rejects the two that bind a class property in a
function that also constructs an object with `%Error-IMPURE` "External variable
referenced by non-inlined function/task", also for a `ref` class-handle formal;
the [standalone source](verification/repros/sv_verilator_property_reference_constructor.sv)
reproduces it. These are executed compile failures. xezim 0.11.3 gives copy
semantics in the suspended-task case (`sv_ref_copy_semantics`) and the padded
string members of class properties (`sv_rest-X84`) in the heap case.

### Enumeration constants of classes

`class::enumeration_constants_of_classes` uses the members of enumerations
that classes declare: by name in a method, a property initializer and a
`localparam`, as `C::NAME` from a module, with values that depend on a
class parameter, and in an enumeration of a derived class; a typedef of a
package enumeration in a class leaves a class constant of the same name in
place (IEEE 1800-2023 6.19, 8.13, 8.23 and 8.25); the sum is 172622212.
Verilator 5.052 passes. Icarus 13.0 rejects the class scope references; its
exact compile diagnostic remains an executed failure in
[the Icarus class report](verification/sv/icarus/class.json). The pinned
xezim 0.11.3 numbers the parameterized enumeration from 0 (171122212), recorded
in [the review](verification/xezim-review.json) with an
[adapter-free source](verification/repros/sv_class_enum_constants_xezim.sv)
and [observations](verification/repros/sv_class_enum_constants_xezim.json)
for Top and Wrapped; its exact mismatch remains an executed failure in
[the xezim class report](verification/sv/xezim/class.json).
No assertions or exclusions are weakened.

### Container type aliases of classes

`class::container_type_aliases_of_classes` declares queue, associative and
dynamic array typedefs in a class and uses them for properties, a `ref`
formal, a local variable and, as `C::queue_t`, a module variable (IEEE
1800-2023 7.5, 7.8, 7.10 and 8.23); the sum is 703282. Verilator 5.052 and
the pinned xezim 0.11.3 pass. Icarus 13.0 does not support `automatic` on a
variable of an `initial` block and rejects the module's `C::queue_t`
declaration; its exact compile diagnostic remains an
executed failure in [the Icarus class report](verification/sv/icarus/class.json).

### Named events

The 4 `events::*` cases check named events (IEEE 1800-2023 15.5): a trigger
unblocks only the processes already waiting (15.5.2), the `triggered` state lasts
until time advances (15.5.3), an event control lists several events with `or`, and
each object has its own event for each event property. Celox, Verilator 5.052 and
xezim pass all of them on every backend.

Icarus 13.0 compiles 2. It rejects `blast.triggered` with "Event name blast can't
have member names (triggered)" and an `event` class property with "Invalid class
item". The two failures remain executed evidence in the
[Icarus report](verification/sv/icarus/events.json).

Aliasing by assignment (15.5.5.1), `null` events (15.5.5.2), events passed as
task arguments and `->>` are tested on Celox only. Verilator rejects assigning an
event outside a class, and neither Verilator nor xezim wakes a process waiting
for an event passed as a task argument. They also disagree about `->>`: in
Verilator a `->>` waiter misses a nonblocking assignment issued before the
trigger, and in xezim a `->` waiter sees it. 15.5.1 orders both the other way.
No assertions or exclusions are weakened.

### Container formals

The `container_formals` cases pass dynamic arrays, queues and associative arrays
to formals that hold copies (13.5.1): inputs from variables, properties,
elements of containers, patterns, `{}` and defaults; outputs and inouts copied
back, also after a task waits; class handle and string elements; virtual
methods, static subroutines and typedef formals. Celox passes all of them on
every backend. Verilator 5.052 passes all but the `{}` argument
(`sv_verilator_empty_concatenation_argument`), and Icarus 13.0 cannot pass these
containers by copy at all (`sv_icarus_container_formals`). xezim 0.11.3 does not
copy back an output of a container typedef declared in an instantiated module
(`sv_container_typedef_output`) and gives a one-element queue for an element of
an associative array of queues passed to an input (`sv_container_element_input`);
the [typedef](verification/repros/sv_xezim_container_typedef_output.sv) and
[element](verification/repros/sv_xezim_container_element_input.sv) sources
reproduce them, and they remain executed mismatches in
[the report](verification/sv/xezim/container_formals.json).

### DPI-C exports

`procedural::dpi_exports_leave_subroutines_unchanged` exports a package
function, a module function under a C name and a module task, and calls them
from SystemVerilog; an export does not change a subroutine (IEEE 1800-2023
35.7), so the sum is 110. Verilator 5.052 and the pinned xezim 0.11.3 pass.
Icarus 13.0 does not parse the `export "DPI-C"` declaration; its exact compile
diagnostic remains an executed failure in
[the Icarus procedural report](verification/sv/icarus/procedural.json).
No assertions or exclusions are weakened.

### Members of call results

`class::members_of_call_results` selects methods and properties of class
handles that calls return: of a package function, of a static method, and of
an unqualified virtual method inside a class, also chained
(`report_object().report_object().n`), as UVM's `uvm_report_begin` macro
does with its default `uvm_get_report_object()` (IEEE 1800-2023 8.4); the sum
is 55522. Verilator 5.052 and the pinned xezim 0.11.3 pass. Icarus 13.0 does
not parse a method call on a call result; its exact compile diagnostic remains
an executed failure in [the Icarus class report](verification/sv/icarus/class.json).
No assertions or exclusions are weakened.

### Compound element assignments

`containers::compound_element_assignments` applies compound assignment
operators to elements of associative arrays (string and class keys, including
a class property), a dynamic array, queues (also the `$` element) and a queue
property, as UVM's objection counters do with `m_total_count[obj] += count`
(IEEE 1800-2023 11.4.1); the sum is 1102042774, with the byte element wrapping
modulo 256. Verilator 5.052 and the pinned xezim 0.11.3 pass. Icarus 13.0
rejects the class-keyed associative array declaration (`int unsigned m[C]`)
and stops with an internal error; its exact compile diagnostic remains an
executed failure in [the Icarus containers report](verification/sv/icarus/containers.json).

### String indices from calls

`containers::string_indices_from_calls` indexes a string-keyed associative
array with the results of a virtual method, a static method and a package
function that return `string`, as UVM's factory does with
`obj.get_type_name()` (IEEE 1800-2023 7.8.2); the sum is 3724. Verilator 5.052
and the pinned xezim 0.11.3 pass. Icarus 13.0 does not support `automatic` on
a variable of an `initial` block and rejects the indexed assignment that
follows; its exact compile diagnostic remains an executed failure in
[the Icarus containers report](verification/sv/icarus/containers.json).
No assertions or exclusions are weakened.

### Four-state container equality

`containers::four_state_container_equality` compares dynamic arrays holding
unknown bits: their equality is x (IEEE 1800-2023 11.4.5, 7.6), their case
equality 1, and equalities of differing and empty arrays 0 and 1. xezim 0.11.3
evaluates the equality as 0 (`sv_container_equality_unknown_elements`, see the
[probe](verification/repros/sv_container_equality_unknown_elements_xezim.json)).
Icarus 13.0 aborts on an internal assertion compiling the case; Verilator 5.052
does not run four-state cases. No assertions or exclusions are weakened.

### Array items in concatenations

`containers::array_items_in_concatenations` assigns unpacked array
concatenations whose items are queues, mixed with elements, to a queue of
class handles in a method, a dynamic array, an `int` queue and a string queue,
as UVM's factory does with `{m_type_overrides, m_inst_overrides}` (IEEE
1800-2023 10.10); the sum is 14394313. Verilator 5.052 and the pinned xezim
0.11.3 pass. Icarus 13.0 does not support `automatic` on a variable of an
`initial` block; its exact compile diagnostic remains an executed failure in
[the Icarus containers report](verification/sv/icarus/containers.json).
No assertions or exclusions are weakened.

### Functions returning containers

`containers::functions_returning_containers` assigns the results of functions
that return a typedef of a queue, a dynamic array and an associative array,
and of a virtual method returning a queue of class handles, called with and
without parentheses, as UVM's `get_elements()` does (IEEE 1800-2023 13.4.1,
7.5, 7.8, 7.10). Verilator 5.052 passes. Icarus 13.0 rejects the queue
typedef ("Type names are not valid expressions here"). xezim 0.11.3, in a
module instantiated below the top, returns containers built in an automatic
local with elements missing (`sv_container_returns_in_instance_functions`, see
the [probe](verification/repros/sv_container_returns_in_instance_functions_xezim.json)).
No assertions or exclusions are weakened.

### Covergroups

The 58 `covergroup::*` cases check what IEEE 1800-2023 fixes of covergroups.
Five are of a covergroup without items: a variable of a covergroup type holds
a handle or `null` (19.3), `new` and `sample` take the arguments of the
covergroup and of its sample method, by position, by name and by default
(19.3, 19.8.1), each element of an array holds its own instance, an embedded
covergroup is constructed by the `new` method of its class (19.4), and a
shallow copy has none (8.12). No coverage value is compared in these: the
coverage of a covergroup without items is a zero-denominator case the tools
need not agree on. The others are of coverpoints, and display
`get_inst_coverage()` with two decimals, expecting the value 19.11 gives, so
that a result that differs shows the coverage the tool computed. Seven are of
coverpoints and their plain bins: bins of values and ranges count the samples
in them (19.5.1), a coverpoint without bins has a bin for each value,
`option.auto_bin_max` bins that share the values, or a bin for each
enumerator (19.5.3), a guard that is false skips the sample (19.5), the
arguments of the sample method are what the coverpoints read (19.8.1), the
arguments of `new` set the bins of an instance (19.3, 19.5), `option.weight`
and `option.at_least` weigh a coverpoint and cover a bin (19.7, 19.11), and
the coverpoints of an embedded covergroup read the members of its class
(19.4). Nine are of the other bins of values, with the examples of the
standard where it has one: `b[]` is a bin for each value, also for a value
listed twice, and `b[N]` distributes the values (19.5.1: 70 bins, <1,2,3>
<4,5,6> <7,8,9> <10,1,4,7>, and <1> <4> <7>), a `default` bin is no bin of
the coverage (19.5), an ignored value is a value of no bin and a bin left
without one does not count (19.5.5, 19.11.1), an illegal value is a value of
no other bin (19.5.6, with no sample of one: the error is not shared),
`wildcard` bins stand for both values of a bit (19.5.4), a guard of a bin
gates its count (19.5.1), a `with` expression keeps the values of a bin
(19.5.1.1), the elements of an array are the values of a bin (19.5.1.2), and
ranges with a tolerance (11.4.13). Six are of crosses, with the examples of
the standard where it has one: a cross of two variables gives each a
coverpoint and has a bin for each pair of their bins (19.6: 2 of 16, 2 of 16
and 2 of 256), the bins of the cross `c` of 19.6.1.1 take their 4, 7 and 1
cross products and leave 6 automatic bins (9 bins), the cross products of
`ignore_bins` and `illegal_bins` are no bins (`yy` of 19.6.2 keeps 192 of
256, `zz` of 19.6.3 12 of 16, with no sample of an illegal one), the guard
of a cross and of a cross bin and that of a crossed coverpoint (19.6),
`option.cross_retain_auto_bins` 0 of the covergroup as the default of its
crosses (Tables 19-1 and 19-2, 19.11.2), and `!binsof`, `&&`, `||`,
parentheses, an `intersect` list of arguments and of a function call and the
identifier of the cross (19.6.1, 19.6.1.2). Seven are of the options and
the predefined methods, with the examples of the standard: options of a
coverpoint assigned after construction change the coverage
(`g1.a.option.weight = 3` of 19.7, and `at_least`), a procedure reads back
the members of `option` of the covergroup and of a coverpoint, `type_option`
weights assigned through `gc::a::` before any instance weigh the merged
coverpoints (the example of 19.7.1: 59.38), `merge_instances` unites the bins
of the instances by name (the `gt` example of 19.11.3: 66.67, 100.00 and
50.00 with `option.get_inst_coverage`), `get_coverage` and
`get_inst_coverage` with two `ref int` arguments count the bins (the example
of 19.8, with the values as arguments of `sample`: totals 2, 5, 6 and 16), the
methods of a coverpoint and of a cross (Table 19-5), and `stop()` and
`start()` of the covergroup and of a coverpoint (19.8). Six are of the
clocking event of a covergroup (19.3), each sampling the instances that
declarations construct: rising and falling edges, with the value a
nonblocking assignment of the edge updates sampled before the update, also
at a clock that a flip-flop divides and at one that a nonblocking assignment
toggles, a
change, `edge`, an `or` list and an edge with an `iff` condition (9.4.2),
named events and an `or` of two (15.5.2), the instances of a generate loop
with the arguments of their iteration (27.4), and `stop()`, `start()` and
`sample()` of a clocked instance (19.8). None of them makes an event occur
twice without suspending, writes after the triggering write in the same
process, makes an event occur at time zero or samples a clock updated in the
NBA region with anything but one edge, where Celox differs from 19.3, and
none is of a program. Five more are of instances that other `new`s
construct: in an `initial` procedure, an array element in a `foreach`, a
task and from 12 on (`covergroup::procedural_constructions_sample_at_their_clocking_events`);
a covergroup embedded in a class at a change and an edge of a property, a
named event of the object and a signal of the module
(`covergroup::embedded_covergroups_sample_at_events_of_their_class`); one
embedded in a monitor class of a package at the clock of the interface its
virtual interface property denotes
(`covergroup::embedded_covergroup_samples_through_a_virtual_interface`);
`stop()`, `start()` and `sample()` of a constructed instance; and the `new`
of a class and an array pattern of `new`s as declaration initializers of a
module (`covergroup::constructions_of_declaration_initializers_sample`). They
avoid the same differences and an event of a clock updated in the NBA region.
One more samples six instances that a procedure constructs at a clock that a
flip-flop divides, before the nonblocking assignments of the edge
(`covergroup::constructed_instances_of_a_divided_clock_sample_before_the_updates`).
Two are of `ref` arguments (19.3): two declarations of one covergroup read
at each rising edge the variables their actuals name, which continuous
assignments drive, beside an input argument
(`covergroup::reference_arguments_track_their_actuals`), and a covergroup
without a clocking event reads at each `sample()` through its declarations,
also from a task, an `int` and an element of an unpacked array it takes as a
whole (`covergroup::reference_arguments_are_read_at_each_sample`).
Six are of transition bins (19.5.2): the example `cg` of the clause with its
trace (`covergroup::transition_bins_of_the_example_of_19_5_2`) and its
example `sg`, whose hits the clause states sample by sample
(`covergroup::overlapping_transitions_of_the_example_of_19_5_2`), each
repetition on one trace (`covergroup::repetitions_of_transitions`), bin
arrays, a wildcard transition and the ignored transitions of 19.5.5
(`covergroup::transition_arrays_and_ignored_transitions`), values and counts
that are arguments of the covergroup
(`covergroup::transition_operands_of_arguments`), and an array of 120 bins
of a bus state through a `ref` argument
(`covergroup::bus_transitions_through_a_reference`); each shows the hits as
the coverage of instances or coverpoints with different `at_least`.
Two are of covergroups declared in an interface (19.3): two instances of the
monitor interface of the UVM examples construct an array of handles in an
`initial foreach` and sample it in the action of a `cover property`, each
with the ports of its own instance
(`covergroup::interface_covergroups_sample_their_instance`), and two
instances of an interface sample at the clocking event of its covergroup the
instance a procedure constructs from 12 on and that of a declaration with an
initializer (`covergroup::interface_covergroups_sample_at_their_clocking_events`);
a task of the interface, called through each instance, displays the
coverage. One binds an interface with covergroups into each instance of a
module (23.11): each instance of it samples the ports it binds there, a
signal of the module through the module's name (23.8) and a `ref` argument
of a variable port (`covergroup::interface_covergroups_bound_into_each_instance`).
One samples at a clocking block event, `@(cb)`, which follows the Observed
region of the block's clocking event, a variable and a clockvar `cb.x`, also
in a covergroup a process waiting for `@(cb)` samples (14.10, 14.13;
`covergroup::covergroups_at_clocking_block_events`).
Celox passes all of them on every backend.

Verilator 5.054 passes 21 cases, the bound interface and the clocking
block events among them. It keeps the embedded covergroup in a
shallow copy (`covergroup::shallow_copy_has_no_embedded_covergroup` reads the
handle of the copy as not `null`), where 8.12 gives the new object a `null`
handle, and it rejects the bins of
`covergroup::constructor_arguments_set_the_bins` ("Non-constant expression in
bin range; range bounds must be constants"), where 19.5 lets a bin name the
non-`ref` arguments of its covergroup. Of the bins of this group it gives
`bins b[] = { [127:150],[148:191] }` a bin for each listed value, 68, where
19.5.1 says the declaration "creates a set of 65 bins b[127] . . . b[191]"
(`covergroup::bin_arrays_have_a_bin_for_each_value_or_share_the_values`
displays 9.59, seven of 73 bins, where the case expects 7.14, five of 70; its
lines of `fixed [4]` and `fixed [5]` are as expected), and it has neither
bins of a set expression ("syntax error, unexpected ';', expecting
with-then-(", `covergroup::set_expression_is_the_values_of_a_bin`) nor ranges
with a tolerance ("Unsupported: +/- range",
`covergroup::tolerance_ranges_of_a_bin`). Of the crosses it passes the bins
of 19.6.1.1 and the guards; it does not cross a variable that is no
coverpoint ("Unsupported: cross of 'a' which is not a coverpoint (implicit
coverpoint)"), so `covergroup::cross_of_variables_has_a_bin_for_each_pair_of_bins`
and `covergroup::ignored_and_illegal_cross_products_are_no_bins` display
0.00, it ignores `option.cross_retain_auto_bins` ("Ignoring unsupported
coverage cross option": `covergroup::cross_retain_auto_bins_removes_the_automatic_bins`
displays 76.67 for 91.67), and it ignores an `intersect` value that is no
constant ("Unsupported: non-constant or non-integral 'intersect' value":
`covergroup::cross_select_expressions_combine_binsof_conditions` displays
72.55 for 75.76). Of the options and methods it passes none: it rejects
`option` and `stop()` of a coverpoint ("Unsupported: 'option' of coverpoint
or cross", "Unsupported: 'stop' of coverpoint or cross"), does not resolve a
coverpoint or cross after `::` (`cg::x::get_coverage(...)`: "Package/class
for ':: reference' not found"), and rejects the bins of the arguments of the
`gt` example as before. Of the clocking events it passes the divided and the
NBA-toggled clock (`covergroup::clocking_events_of_nba_updated_clocks_sample_before_the_updates`)
and no other: it rejects the
two `ref int` arguments of `get_inst_coverage` of a coverpoint ("Unsupported:
arguments of 'get_inst_coverage' of coverpoint or cross") and the bins of an
argument as before (`covergroup::instances_of_a_generate_loop_sample_their_own`),
and displays `0 0` for the covered bins and the bins of a covergroup it
samples at its event (`covergroup::clocking_event_forms_sample_their_occurrences`,
`covergroup::named_events_sample_their_triggers`,
`covergroup::clocked_instances_take_stop_start_and_sample`, which also
displays 50.00 for 37.50); the coverage it displays of the `iff` case,
25.00, is the expected one. It fails all six cases of constructed
instances: it displays `0 0` for the covered bins of the procedural
constructions of the stop and start case and of the virtual interface case,
stops with "Null pointer dereferenced" at the covergroup of
`covergroup::procedural_constructions_sample_at_their_clocking_events`, does
not compile the C++ it generates for the covergroups embedded in a class of
the module, and does not parse `'{new, new}`; of the divided clock it
displays `0` for the bins counted by reference and the expected 37.50. Of
the two cases of `ref` arguments it displays `0 0` for the bins counted by
reference and the expected coverage of each coverpoint. It fails the six
cases of transition bins: it rejects the repetitions of four ("Unsupported:
'[*]' in cover transition", "Unsupported: '[->' in cover transition") and
displays `0 0` for the bins counted by reference of the other two. Of the
two cases of covergroups of interfaces it does not compile the C++ it
generates for the monitor ("'class Vdut_mon__03a__03acg_t' has no member
named '__PVT____Vint'") and stops with "Null pointer dereferenced" at the
variable of the instance the procedure constructs at 12, which it samples
before it holds one.
xezim 0.11.4 passes 31, all six cases of clocking events of declarations and
four of the six of constructed instances among them: it takes no sample of
the instances a procedure constructs at the divided clock, and it never samples a covergroup embedded in a class at an
event on a property of the class (`@m_z`, `@(posedge clk_bit)`, `@ev`), which
19.4's own example writes (`covergroup cov1 @m_z`), and displays 0.00 for
those three of `covergroup::embedded_covergroups_sample_at_events_of_their_class`
and the expected 18.75 for the one at a signal of the module. It passes the
`ref` arguments at a clocking event, and counts no sample of a coverpoint of
an element of an unpacked array that a covergroup takes as a `ref` argument
(`covergroup::reference_arguments_are_read_at_each_sample` displays `3 24`,
`2 24` and 0.00 for `6 24`, `4 24` and 12.50, and stops before `$finish`).
It fails the six cases of transition bins. Of the example `cg` of 19.5.2 it
displays the expected `4 11 1 11 0 11` and stops before `$finish`, as it
does in four more of them; it counts more hits of the example `sg` than the
clause states (`100.00 80.00 60.00 40.00 20.00` for `100.00 60.00 40.00
20.00 0.00`), makes no bin of the coverpoint of the repetitions (`0 0 0 0 0 0
of 0`), counts nothing where the values and counts are arguments (`0 0 0`
for `1 0 1`), makes no bin for each length of a repetition range in a bin
array (`2 4` for `2 120`) and neither removes the matches that contain an
ignored transition nor leaves the bin that only such matches have out of the
coverage (`4 5 2 4` for `6 6 1 3`).
It passes the clocking events of a covergroup of an interface, and counts no
sample of the instances the action of a `cover property` of the interface
samples (`covergroup::interface_covergroups_sample_their_instance` displays
`0 0 0.00` four times). It instantiates an interface that `bind` attaches to
a module once, with its parameter default, and samples nothing there
(`covergroup::interface_covergroups_bound_into_each_instance` displays
`u0 0.00 0.00 0.00` for one line of each instance), and its covergroup of a
clocking block event counts other bins than 14.10 gives
(`covergroup::covergroups_at_clocking_block_events` displays 75.00 and 50.00
for 100.00 and 75.00; the covergroup a process waiting for `@(cb)` samples
gives the expected 75.00).
It keeps
the embedded covergroup in a shallow copy too, compares a covergroup variable
that nothing assigned with `null` as `x`
(`covergroup::handles_are_null_until_constructed`,
`covergroup::embedded_covergroup_is_constructed_by_new`), and gives the
coverpoint of an enumeration of three enumerators in two bits four automatic
bins (`covergroup::automatic_bins_of_a_coverpoint` displays 50.00 after a
sample of two of the enumerators and 75.00 after one of each, where the case
expects 66.67 and 100.00), where 19.5.3 makes their number the cardinality of
the enumeration. Of the bins of this group it counts an automatic bin whose
values are all ignored (`covergroup::ignored_values_are_values_of_no_bin`
displays 25.00, 50.00 and 75.00 for the example of 19.11.1, where three bins
are left and the case expects 33.33, 66.67 and 100.00), makes one bin of a
wildcard bin array
(`covergroup::wildcard_bins_stand_for_both_values_of_a_bit` stays at 50.00),
gives `bins func[] = b with (myfunc(item))` and `bins s[] = S` no value
(`covergroup::with_expression_keeps_the_values_of_a_bin` and
`covergroup::set_expression_is_the_values_of_a_bin` display 0.00), and does
not parse a range with a tolerance. Of the crosses it fails one: it keeps
the automatic bins of a cross where `option.cross_retain_auto_bins` is 0,
of the covergroup and of the cross alike (`covergroup::cross_retain_auto_bins_removes_the_automatic_bins`
displays 76.67; a probe that displays each cross gives the coverage with
the automatic bins). Of the options and methods it passes the counts by
reference and the methods of coverpoints and crosses; it ignores the options
of a coverpoint assigned in a procedure
(`covergroup::options_assigned_after_construction_change_the_coverage` stays
at 58.33), reads the options a definition assigns as x
(`covergroup::option_members_read_back_what_is_assigned`), does not weigh
the merged coverpoints by `type_option.weight`
(`covergroup::type_options_weigh_the_merged_items` displays 62.50 for
59.38), gives 100.00 for each of the three values of the `gt` example
(`covergroup::merged_instances_unite_bins_by_name`), and does not count in a
coverpoint the sample taken while another coverpoint is stopped
(`covergroup::stop_and_start_control_collection` displays `2 4` for `3 4`).
The two tools disagree with each other
where each fails: xezim passes the bin arrays with 70 bins and the crosses of
variables and of `intersect` lists of arguments, and Verilator passes the
ignored values, the wildcard bins and the `with` expressions.
Icarus 13.0 compiles none of the cases: it has no covergroups
("Invalid module item", "Invalid class item"). All of these remain executed
evidence in the [Verilator report](verification/sv/verilator/covergroup.json),
the [xezim report](verification/sv/xezim/covergroup.json) and the
[Icarus report](verification/sv/icarus/covergroup.json).

The designs that the standard makes illegal (a sample argument named as a
covergroup argument, 19.8.1; an `output` argument, 19.3; an embedded
covergroup assigned outside `new`, 19.4) are tested on Celox only. Verilator
5.054 rejects all three with diagnostics that the adapter has not reviewed as
language rejections, Icarus cannot parse them and xezim 0.11.4 accepts all
three, so each would need a reviewed exclusion before it can be shared.

### Semaphores

The 3 `semaphores::*` cases check semaphores (IEEE 1800-2023 15.3): a semaphore
of one key admits one process at a time, `try_get` takes keys only when enough
are available, and `get` takes available keys at once and otherwise blocks until
enough are put. Celox, Verilator 5.052 and xezim pass all of them on every
backend. Icarus 13.0 compiles none: it does not know the `semaphore` type
("semaphore doesn't name a type", "Invalid module instantiation"). The failures
remain executed evidence in the [Icarus report](verification/sv/icarus/semaphores.json).

That the waiting processes obtain keys in arrival order (15.3.3), so a later
small request waits behind an earlier large one, is tested on Celox only:
Verilator and xezim unblock any waiting process whose request the keys meet.

### Mailboxes

The 4 `mailboxes::*` cases check parameterized mailboxes (IEEE 1800-2023 15.4):
messages come out in put order, `get` and a `put` into a full bounded mailbox
block, the `try_*` methods return 0 instead of blocking, and mailboxes of strings
and of class handles inside a parameterized class, as `uvm_tlm_fifo` uses them.
Celox, Verilator 5.052 and xezim pass all of them on every backend. Icarus 13.0
compiles none: it does not know the `mailbox` type ("Invalid module
instantiation", "Invalid module item"). The failures remain executed evidence in
the [Icarus report](verification/sv/icarus/mailboxes.json).

That peeks and gets are woken in arrival order, that four-state messages keep
their unknown bits, and that a message keeps its object alive across heap
collections are tested on Celox only.

### Formatted strings into integral outputs

`string_format::formatted_strings_into_integral_outputs` writes `$swrite` and
`$sformat` results into integral variables of several widths and signedness,
into a class property and into the 1024-bit result of a function, as UVM's
`uvm_string_to_bits` does (IEEE 1800-2023 21.3.3): each is assigned as a string
literal is (5.9), right-justified with zeros on the left, and a string longer
than the variable keeps its rightmost characters (`"XYZ"` into 8 bits is
`8'h5a`). The pinned xezim 0.11.3 passes. Verilator 5.052 keeps the leftmost
character instead (`8'h58`) for `$swrite`, although it assigns the same literal
directly as `8'h5a`; the
[adapter-free source](verification/repros/sv_verilator_swrite_integral_truncation.sv)
prints `swrite=58 literal=5a` with Verilator and `swrite=5a literal=5a` with
Celox and xezim. Its exact mismatch remains an executed failure in
[the Verilator string_format report](verification/sv/verilator/string_format.json).
Icarus 13.0 does not accept a `bit` vector as the `$swrite` output and exits
before `$finish`; that runtime failure is retained in
[the Icarus string_format report](verification/sv/icarus/string_format.json).
No assertions or exclusions are weakened.

### Unpacked array assignments through selects and calls

`types::unpacked_array_assignments_through_selects_and_calls` assigns unpacked
arrays of equivalent element types through slices on both sides, a conditional
operator, a function result, a formal default, an enumeration array and a
hierarchical name (IEEE 1800-2023 6.22.2, 7.6); the sum is 18324313.
Verilator 5.052 passes. The pinned xezim 0.11.3 yields an array of zeros for
`h = s ? c : d` (18330343), recorded in [the review](verification/xezim-review.json)
with an [adapter-free source](verification/repros/sv_conditional_unpacked_arrays_xezim.sv);
its exact mismatch remains an executed failure in
[the xezim types report](verification/sv/xezim/types.json). Icarus 13.0 does
not support unpacked array formals; its exact compile diagnostic remains an
executed failure in [the Icarus types report](verification/sv/icarus/types.json).
No assertions or exclusions are weakened.

### Chandles

`types::chandles_hold_null_and_copies` checks the uses IEEE 1800-2023 6.14 allows
for a `chandle`: it starts as `null`, compares with another chandle or `null`,
tests as a Boolean, and is copied through a class property, an associative array
and subroutine arguments and results. Verilator 5.052 and the installed xezim
0.11.3 build pass it. Icarus 13.0 rejects the `chandle` class property with
"Invalid class item"; that compile failure remains executed evidence in
[the Icarus report](verification/sv/icarus/types.json).


### Queue slices

IEEE 1800-2023 7.10.1 defines an inclusive queue slice, clipped to the source
queue; negative singleton bounds, reversed ranges and unknown bounds can yield
an empty queue. A slice of an empty queue is empty.

The standalone [queue slice reproduction](verification/repros/sv_queue_slices.sv)
prints a size of 6 for `q[-2:-2]` on both Verilator 5.052 and Icarus 13.0,
where 0 is required. Icarus also returns all six elements for `q[1:1]`, where
one is required. With `EMPTY_QUEUE` defined, Verilator segfaults on `q[0:$]`
and Icarus rejects the slice syntax. Verilator's shared update case instead
aborts in the checked `std::deque::operator[]` access. `VlQueue::slice` compares
signed indices against an unsigned size, and can access index -1 of an empty
queue.

The exclusions cover only `queue_slice_runtime_bounds`,
`queue_slice_updates_and_copies`, and (for Icarus) `queue_slice_wide_and_unknown_bounds`
in the `containers` group. The four-state case remains unsupported by Verilator.
The Celox cases retain their bounds, copy, side-effect and X/Z assertions.

### Assignment expressions

IEEE 1800-2023 11.3.6 permits blocking assignments inside procedural expressions.
The right-hand value is converted to the destination type and saved before the
destination is updated; the saved value is the expression's result. Concatenated
targets return an unsigned integral value with their combined width.

The standalone [assignment expression reproduction](verification/repros/sv_assignment_expressions.sv)
prints 14 for `(a=5)+(a=7)` with Verilator 5.052, where 12 is required regardless
of operand order. With `CONCAT` defined, Verilator rejects a concatenated target;
with `SELECTED`, it stops in `V3Width.cpp:10272` on an incremented array index.
The exclusions cover only the corresponding `assignment_expression_stacked_results`,
`assignment_expression_concat_value`, and `assignment_expression_selected_index_once`
cases. The ordinary typed-value, compound-operator and guard/loop cases pass
Verilator; its four-state case is unsupported.

Icarus 13.0 rejects both simple and compound assignment expressions in the default
standalone source. Its exclusions cover all seven `operators::assignment_expression_*`
cases. Celox retains the value, type, index-evaluation and short-circuit assertions.

### Blocking intra-assignment controls

The seven `timing::blocking_intra_assignment_*` cases preserve RHS values and
assignment conversion before suspension, while evaluating the destination after
the timing control (IEEE 1800-2023 9.4.5, 10.4.1, 11.8.2 and 6.11.2). The
[standalone source](verification/repros/sv_blocking_intra_assignment.sv) and
[focused observations](verification/repros/sv_blocking_intra_assignment.json)
retain these external results:

- Verilator 5.052 passes the ordinary delays, events and automatic task case.
  It rejects repeated event controls, and evaluates the destination index
  increment before the delay: the standalone probe prints `early index=1`
  and `selected=0029` instead of `early index=0` and `selected=2900`.
  The two four-state cases report unsupported.
- Icarus 13.0 passes five cases, including late destination evaluation and
  four-state values. It rejects the automatic task's reference port. With
  X, Z or mixed unknown repeat counts, it waits for an event instead of
  assigning immediately; the isolated probes retain `result=0 done=0`
  where 9.4.5 requires `result=9 done=1`.
- Pinned xezim 0.11.4 passes four cases. It loses the carry of the 8-bit
  addition saved for a 16-bit delayed assignment (`0000` instead of `0100`),
  retains X in a `bit` output (`X9` instead of `89`), and times out on the
  shared negative repeat count. Adapter-free probes reproduce each difference:
  the signed count -3 does not complete within a bounded wall-clock run,
  while isolated X/Z counts complete correctly. These failures remain
  executed focused evidence, without changing the historical xezim baseline.

The four new Verilator/Icarus exclusions name only the observed cases and have
matching retained rows. Celox's assertions and all existing retained results
remain unchanged. Nonblocking intra-assignment controls, implicit event and
cycle controls, nonintegral targets, concatenations, indirect writes such as
object properties or dynamic-container elements, and repeat counts that are
nonintegral or wider than 64 bits remain explicitly unsupported.


The [intra-assignment review regressions](verification/repros/sv_intra_assignment_review.json)
check late destination tag validation, early source tag validation, procedural
net-write rejection and local variables shadowing nets. Verilator 5.052 accepts
the invalid selected output-net write; only that negative case is excluded.
Icarus 13.0 rejects the tagged-union syntax; only the new tagged timing case
extends its exclusions. The remaining negative net cases retain actual
source rejections: the adapters recognize only the observed attributed
PROCASSWIRE diagnostic or a matching Icarus net-declaration note, including
task elaboration context. Unattributed or mixed tool errors still fail closed.

Pinned xezim 0.11.4 rejects the new tagged constructors, rejects the legal local
shadow of a net, and accepts the illegal task net write. Its direct net-write
rejections have no source location, so they remain compile errors in focused
evidence rather than being promoted to attributed language rejections. These
observations remain executed evidence; no xezim exclusions or historical
baseline rows are changed.

### Primitive outputs to two-state struct members

`logic_gates::scalar_two_state_member` retains the implicit conversion when a
logic gate drives a `bit` member of a packed structure variable. IEEE
1800-2023 6.5 includes primitive outputs driving independent structure elements
and requires automatic assignment type conversion. The case runs on all Celox
backends, including the interpreter.

Icarus 13.0 rejects the standalone
[`sv_gate_two_state_member.sv`](verification/repros/sv_gate_two_state_member.sv)
with a non-default-strength driver diagnostic even though no explicit strength
is specified. Its exact case ID is excluded only on Icarus. The
[retained observation](verification/repros/sv_gate_two_state_member.json) also
records Verilator 5.052 accepting the source in lint mode; this does not claim
four-state execution agreement. `--include-ignored` reruns the Icarus failure.

### Integral array members of unpacked structures

The eleven `unpacked_structs::integral_array_member*` cases exercise fixed integral
array members, including nested structures and fixed arrays of structures,
member-array copies, replication, arbitrary bounds, wide values, dynamic indices
and four-state defaults, including array-valued member defaults. Every case
runs through all five Celox backends.

| Tool | Focused result before exclusions | Reviewed limitations |
| --- | --- | --- |
| Verilator 5.052 | 5 passed, 1 mismatch, 2 compile errors, 3 four-state cases unsupported | Invalid outer index aliases a valid element; generated C++ for a 129-bit array member does not compile; array-valued default triggers an internal error. |
| Icarus 13.0 | 11 compile errors | Unpacked structure declarations are unsupported. |
| xezim 0.11.4 | 5 passed, 6 mismatches | Member-array copy order and subarray copies; X-indexed outer writes and reads; structure and nested array replication; array-valued defaults leave destinations unchanged. |

The focused evidence is retained in
[Verilator](verification/sv/limitations/struct-array-members-verilator.json),
[Icarus](verification/sv/limitations/struct-array-members-icarus.json) and
[xezim](verification/sv/limitations/struct-array-members-xezim.json) reports.
Adapter-free probes isolate [copy ordering](verification/repros/sv_struct_array_members_basic.sv),
[bounds and subarray copies](verification/repros/sv_struct_array_members_bounds.sv),
[four-state invalid indices](verification/repros/sv_struct_array_members_four_state.sv),
[replication](verification/repros/sv_struct_array_members_replication.sv) and
[wide member code generation](verification/repros/sv_struct_array_members_wide.sv).
IEEE 1800-2023 7.4.5 specifies ignored invalid writes and per-element default
reads; 7.6 preserves left-to-right element correspondence in array copies;
10.9.2 defines structure pattern replication. Exclusions name only the observed
failures. Four-state capability skips remain capability skips, and passing
cases do not add historical baseline rows.

The array-default review regressions preserve whole array-valued defaults from
members and selected subarrays, recursive defaults through nested structures,
scalar broadcasts and four-state value copies. Standalone
[two-state](verification/repros/sv_struct_array_member_defaults.sv) and
[four-state](verification/repros/sv_struct_array_member_defaults_four_state.sv)
probes reproduce the exact Verilator and xezim failures above. Incompatible
member-array lengths and element widths remain rejected by Celox.

### Associative array defaults

Four `containers::associative_default_*` cases exercise default-only literals:
string values captured at assignment, copies that replace prior defaults,
entry deletion and clearing, X/Z and unknown indices, 129-bit elements and
heap lifetime. Defaults do not create entries or affect traversal.

Verilator 5.052 passes the three two-state cases; the four-state case is a
capability skip. Icarus 13.0 rejects all four; the exact cases are recorded in
[focused evidence](verification/sv/limitations/associative-defaults-icarus.json).
Xezim 0.11.4 passes the wide case and disagrees on the other three, retained in
[focused evidence](verification/sv/limitations/associative-defaults-xezim.json).
Standalone probes show [a changing source changes the captured default](verification/repros/sv_associative_default_strings.sv),
[copying an array without a user default retains an old default](verification/repros/sv_associative_default_copy.sv),
and [an unknown index fails to read the user default](verification/repros/sv_associative_default_four_state.sv).
IEEE 1800-2023 7.9.9 and 7.9.11 govern the assignment and default value;
7.8.6 explicitly applies user defaults to unknown-index reads. Only the exact
observed failures are excluded. Keyed entries and mixed keyed/default literals
remain unsupported by Celox in this change.

### Mutating fixed string-array elements

Four `string::fixed_array_mutat*` cases check blocking character assignments,
`putc`, integer conversion methods, multidimensional coordinates, copy
independence, invalid indices and receiver indices with calls or increments.
IEEE 1800-2023 6.16.2 defines `putc` as equivalent to a character assignment;
6.16.11-14 define integer conversion methods. Each authored receiver index is
evaluated once, before bounds guards and string read/write lowering reuse it.
Nonblocking character assignments remain explicitly rejected: lowering them
as whole-string nonblocking assignments would lose independent character updates.

Verilator 5.052 reports an internal ARRAYSEL type error in all three two-state
cases; the four-state case is a capability skip. The
[conversion probe](verification/repros/sv_string_array_mutations_methods.sv)
reproduces the error without an adapter. Icarus 13.0 fails to elaborate all
four cases, rejecting variable receiver indices, selected `putc` tasks and
multidimensional string copies. Xezim 0.11.4 passes three cases but evaluates
receiver calls and a postfix index twice in the fourth: the
[index probe](verification/repros/sv_string_array_mutations_indices.sv) prints
`calls=4 index=2 words=ZXQ,12` instead of `calls=2 index=1 words=12,def`.
Focused raw failures are retained for
[Verilator](verification/sv/limitations/string-array-mutations-verilator.json),
[Icarus](verification/sv/limitations/string-array-mutations-icarus.json) and
[xezim](verification/sv/limitations/string-array-mutations-xezim.json).
Only the exact observed failures are excluded; passing cases add no historical
baseline rows.

### Hierarchical string method receivers

`hierarchy::hierarchical_string_mutating_methods` checks `putc` on module and
generate-instance string variables while preserving copies and other instances.
IEEE 1800-2023 23.6 permits these hierarchical names, and 6.16.2 makes `putc`
equivalent to a character assignment. Verilator 5.052 raises an internal VARXREF
type error; Icarus 13.0 reports an unknown task. Both failures reproduce in the
[standalone source](verification/repros/hierarchical_string_mutating_methods.sv),
with [diagnostics retained here](verification/repros/hierarchical_string_mutating_methods.json).
Only this case is excluded for those two tools. The separate
`hierarchy::hierarchical_string_variables` case keeps reads, assignments, copies,
array elements and nonmutating methods executable.

`hierarchy::generated_string_array_element_methods` separately checks `len()`
on string-array elements beneath an indexed generate instance. Verilator 5.052
passes. Icarus 13.0 returns `2` for both the six-character string and its empty
neighbor, where 6.16.1 requires `6` and `0`. The
[standalone source](verification/repros/generated_string_array_element_methods.sv)
and [captured output](verification/repros/generated_string_array_element_methods.json)
reproduce this disagreement without an adapter. Only this additional case is
excluded for Icarus; the existing read/write case remains executable.

### Dynamic-array and queue shuffle

Five `containers::shuffle_*` cases check element multiplicities and preservation
of X/Z, 129-bit values, strings, class handles, prior copies and queue bounds.
Empty and singleton sequences and side effects in nested receiver indices are
covered. IEEE 1800-2023 7.12.2 specifies randomized reordering; these portable
cases do not require the same permutation from different simulators.
Celox-specific tests check seeded process-stream use and serialized checkpoint
replay. `with` clauses and associative receivers are rejected. Fixed-array
ordering and iterator arguments remain unsupported.

Verilator 5.052 passes all four two-state cases; the four-state case is a
capability skip. Xezim 0.11.4 passes four cases, including the four-state one,
but aborts on `rows[next_row()].shuffle()` with a null-class-handle diagnostic.
The [standalone probe](verification/repros/sv_shuffle_nested_receiver.sv)
reproduces the diagnostic; the receiver is a queue, which Verilator and Celox
accept. Icarus 13.0 rejects all five cases, reporting unsupported `shuffle`
methods and additional class/nested-container limitations. The exact failures
are retained for [Icarus](verification/sv/limitations/shuffle-icarus.json) and
[xezim](verification/sv/limitations/shuffle-xezim.json), with exclusions limited
to those observed cases. Passing cases do not add historical baseline rows.


### Continuous assignment delays

Eight `timing::continuous_delay_*` cases exercise IEEE 1800-2023 10.3.3:
inertial cancellation, unchanged RHS deadlines, destination-width conversion,
129-bit and signed values, independent selected drivers, generate-local delay
constants, X/Z transitions and zero delay. Overlapping net drivers remain
unsupported in Celox; this change retains independent assignments to disjoint
selects. API-specific cases additionally check scope precision, checkpoint replay
and that a cancelled timer leaves no future simulation event.

Icarus 13.0 passes all eight cases. Verilator 5.052 passes seven, with the
four-state case a capability skip. Xezim 0.11.4 passes six but applies the
shorter delay to both selected destinations in the two independent-driver
cases. The [standalone probe](verification/repros/sv_continuous_delay_selects.sv)
prints `y=1111 g=11` at 6.5 ns instead of `y=0011 g=01`; Icarus prints the
expected values, and Verilator passes the shared cases. Only
`continuous_delay_selected_drivers` and `continuous_delay_generate_parameters`
are excluded for xezim. Their [focused failure report](verification/sv/limitations/continuous-delays-xezim.json)
is retained; passing cases add no historical baseline rows.

### Independent net delays

Seven new `timing::continuous_delay_net_*` cases distinguish `wire #5 w;`
from `wire #5 w = expr;` (IEEE 1800-2023 10.3.3, 28.16). They check adding
net delay after an assignment delay, per-bit deadlines, ascending and nonzero
packed bounds, selected drivers, mixed initialized/uninitialized generate
variables, primitive gate drivers, X/Z cancellation and undriven Z defaults.
Celox API cases check independent pending bits across checkpoint restore and
explicit rejection of unsupported port/instance-connection boundaries.

Xezim 0.11.4 passes six cases. Icarus 13.0 rejects all seven independent
net-delay declarations with `Net delays not supported`; the three initialized
net-declaration cases continue to pass. Verilator 5.052 passes three, skips the
two four-state cases and fails the two per-bit deadline cases. It postpones the first
bit's update when the second bit changes, for both whole-vector and selected
sources. The [standalone probe](verification/repros/sv_independent_net_delay.sv)
prints `w=00 selected=00` at 10.1 ns with Verilator, while xezim prints the
required `w=01 selected=01`. The declaration initializer correctly retains
whole-vector inertial semantics and is still 00 in both tools at that time.

Xezim initializes the undriven upper bits of a partially driven delayed vector
to X until the delay elapses. Its [partial-driver probe](verification/repros/sv_independent_net_delay_partial.sv)
prints `xxxx` at 1 ns instead of `zzxx`, then correctly prints `zz00` at 4 ns.
Only this [four-state disagreement](verification/sv/limitations/independent-net-delays-xezim.json)
is excluded for xezim; Celox preserves Z from time zero on the undriven bits.

The exact [Icarus](verification/sv/limitations/independent-net-delays-icarus.json)
and [Verilator](verification/sv/limitations/independent-net-delays-verilator.json)
failures are retained with exclusions limited to the observed cases. No
passing case adds a historical baseline row.

### String line input

The shared `file_io::fgets_invalid_descriptor_status_and_type` case passes
Icarus 13.0, Verilator 5.052 and xezim 0.11.4. Temporary-file tests in Celox
cover successful reads, blank lines, an unterminated final line, byte counts,
pushback, descriptor conversion, long lines and single evaluation of selected
string-array destinations. Host-supplied filesystem tests cover replay with
core/handler snapshots across interpreter, native, tiered, Cranelift, Wasm
and native-image loading. The shared scripts have no file-fixture facility;
the temporary-file and host-embedding tests therefore live in the Celox crate.

The [standalone probe](verification/repros/sv_fgets_string_buffers.sv) checks
ordinary line contents, counts and EOF's zero result on all three external
tools, then prints their destination policies. The shared case checks error
counts and return width; destination preservation on errors is checked only
in Celox API tests, since Verilator also clears it for invalid descriptors.
After a no-data EOF, Icarus and
xezim retain the seven-byte previous string; Verilator clears it. IEEE
1800-2023 21.3.4.2 does not explicitly specify that destination value. Celox's
API tests require preserving it on no-data/error returns.

For input bytes `A NUL B LF`, Icarus reports count/length 1/1; Verilator and
xezim report 4/4 and retain the NUL. Celox counts the four bytes consumed but
stores the three-byte string `AB LF`: 6.16 prohibits NUL characters in string
variables. The probe records these differences separately from its portable
assertions. No new shared-case exclusion or historical passing row is added.

### File error descriptions

`file_io::ferror_success_clears_description` requires `$ferror` to return zero
and clear both string and 640-bit packed descriptions after successful I/O
(IEEE 1800-2023 21.3.7). Icarus 13.0 and Celox pass. Verilator 5.052 writes
`Success`, and xezim 0.11.4 writes `No error`, into both output forms instead.
The [standalone probe](verification/repros/sv_ferror_clears_description.sv)
reproduces these values on a newly opened file, outside the suite adapters.
The exact [Verilator](verification/sv/limitations/ferror-verilator.json) and
[xezim](verification/sv/limitations/ferror-xezim.json) failures are retained;
only this case is excluded for those tools. Passing cases add no baseline rows.

Celox-specific temporary-file and injected-filesystem tests additionally cover
per-descriptor errors, successful-operation reset, repeated queries, EOF,
closed descriptors, output selection order, reference arguments and replay
of core plus file-handler snapshots. Error codes and descriptions depend on
the host; tests require zero/nonzero status and text presence rather than a
particular operating-system errno or wording.

### Strobed output

Shared cases check `$strobe` after NBA publication and Reactive program writes,
`$fstrobe` to stdout, and binary/octal/hexadecimal variants. Icarus 13.0 and
xezim 0.11.4 pass all four. Verilator 5.052 passes three, but its suite build
with VPI/public-signal options prints `reactive=0` for a program output that
settles to 9. The [standalone probe](verification/repros/sv_strobe_program_output.sv)
prints `reactive=0` then `settled=9` with the configuration recorded in its
header; without those options Verilator prints 9 for both. IEEE 1800-2023
21.2.2 requires the slot's final value, after Reactive writes (24.3.1).
Only that case is excluded for Verilator, with its
[exact failure](verification/sv/limitations/strobe-program-verilator.json).
Passing cases add no historical baseline rows.

Celox API regressions also check zero-delay work, `$sampled`, repeated calls,
multiple timestamps, captured file descriptors, partial MCD cancellation,
close/reopen cancellation, native-image execution, differential scheduling,
core checkpoint bytes and portable state files at quiescent boundaries.
User subroutine calls, side-effecting arguments and procedural local references
remain outside the current strobed-output subset and are rejected explicitly.

### Continuous monitoring

Five shared cases cover slot coalescing, transient writes, replacement and
on/off control, independent file monitoring, and time-query arguments.
Icarus 13.0 passes all five. Verilator 5.052 misses transient changes and forced
`$monitoron` redisplays, and suppresses `$fmonitor` after `$monitoroff`.
xezim 0.11.4 also misses transient changes and suppresses file monitoring;
its configured suite run additionally prints `$time` as 2000 instead of 2 at
2ns in the 1ns source scope. The standalone time-query probe passes, so that
exclusion is specific to the suite configuration.
IEEE 1800-2023 21.2.3, 21.3.2 and 20.3.1 define the retained expectations.
The [standalone probes](verification/repros/sv_monitor_slot.sv) and their
[outputs](verification/repros/sv_monitor_slot.json) reproduce the monitoring differences and distinguish the time-query configuration.
Only the three failing cases per tool are excluded, with exact evidence for
[Verilator](verification/sv/limitations/monitor-verilator.json) and
[xezim](verification/sv/limitations/monitor-xezim.json).

Celox API tests additionally cover host writes during idle slots, X/Z mask
changes, captured descriptors, multiple file lists, partial MCD closure,
close/reopen cancellation, string handles and core checkpoint replay across
execution backends, native images and differential scheduling. The current
monitor subset accepts whole static scalar variables, constants and direct
time queries. General expressions, selected values, file-monitor string variables
and unsupported strobe call contexts are rejected explicitly. Portable state
files capture values but cannot resume designs containing monitor tasks.

### Implicit integral enum writes

IEEE 1800-2023 6.19.3 and 6.19.4 require an explicit cast when a value of
another type is assigned to an enum variable. Celox checks every place of an
enumerated type through the type system: assignments to variables, elements,
members and properties, initializers, continuous assignments, arguments,
return values and assignment pattern items, as well as compound
assignments, increments and decrements. A member of a union is exempt
(6.19.3).

The shared `types::enum_explicit_integral_assignments` and
`types::enum_wide_parameters_preserve_declared_types` cases preserve
explicit casts, aliases, conditional enum values, function results and enum
parameters wider than 64 bits through packages, generated scopes and
overrides.

### Disabling a block of concurrent task activations

`procedural::disable_block_in_concurrent_task` calls an automatic task from
two fork branches; one activation disables the task's named block while the
other is suspended in it. Disabling a block inside an automatic task proceeds
for all concurrent executions of the task (IEEE 1800-2023 9.6.2), so neither
activation reaches the statement after the delay: Celox and Icarus 13.0 count
no write.

Verilator 5.052 ends only the activation that executes the `disable`; the
other one resumes after its delay and performs the write. The executed
mismatch is retained in
[the Verilator procedural report](verification/sv/verilator/procedural.json).
No assertion is weakened.

### `randcase` statements

`procedural::randcase_weights` and `procedural::randcase_in_always_comb` use
the `randcase` statement (IEEE 1800-2023 18.16). Celox and Verilator 5.052
execute both unchanged cases.

Icarus 13.0 does not parse `randcase` and reports a syntax error at the
statement. The executed compile errors are retained in
[the Icarus procedural report](verification/sv/icarus/procedural.json). No
assertion is weakened.

### Coverage system functions

`system_functions::coverage_without_instrumentation` and
`system_functions::coverage_selectors_and_database_names` call the coverage
system functions and tasks of IEEE 1800-2023 40.3.2 and 19.9 with the
`` `SV_COV_* `` macros of Clause 40. Celox collects no coverage and gives
their results without coverage.

Neither reference simulator implements them: Verilator 5.052 reports each
function as a reserved word that is not implemented, and Icarus 13.0 does not
define the macros. The executed compile errors are retained in the
[Verilator](verification/sv/verilator/system_functions.json) and
[Icarus](verification/sv/icarus/system_functions.json) system function
reports. No assertion is weakened.

### Unpacked unions

`unions::unpacked_overlay`, `unions::unpacked_four_state`,
`unions::unpacked_whole_values` and `unions::unpacked_four_state_equality`
declare plain unpacked unions of integral members (IEEE 1800-2023 7.3).

Icarus 13.0 does not compile them ("Unpacked structs not supported"). The
executed compile errors are retained in
[the Icarus union report](verification/sv/icarus/unions.json).

Verilator 5.054 fails to compile the generated C++ for the 257-bit union copy in
`unions::unpacked_whole_values`. In
`unions::unpacked_overlay` it reads a member other than the one last written:
after a write of the 4-bit member it reads the 8-bit member as `8'h05`, where
Celox keeps the bits the write did not cover and reads `8'h85`. 7.3 leaves the
representation of an unpacked union to the tool, so the case records the
overlay Celox documents and the executed mismatch is retained in
[the Verilator union report](verification/sv/verilator/unions.json).
Xezim 0.11.7 also differs on reads through another member. Its same-member
array-copy and logical equality results in `always_comb` are recorded separately in the
[Xezim review](verification/xezim-review.json).
