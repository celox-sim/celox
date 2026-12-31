# Optimizer rule proofs and translation validation

## Proofs over arbitrary programs

Run `python3 -B conformance/optimizer/check.py` from the repository root
with the repository's Rust toolchain, Lean 4.30.0 and Std. Use
`--lean /path/to/lean` to select a binary.
This checks the following theorems once for **all programs in the models**.
There is no per-compilation solver or fallback.

| Theorem | Domain and guarantee |
| --- | --- |
| [Sir.Execution.optimizer_correct](SirEquivalence.lean) | For the three projected rules, sequential observation and update roots preserve event prefixes, completed traces, requested state snapshots, errors and divergence. |
| [Sir.pipeline_sound](SirPipeline.lean) | Any finite sequence of the three modeled passes, any choice of sites, any initial state. Events and final state agree after every number of region steps. |
| [Mir.pipeline_sound](MirPipeline.lean) | Immediate identities followed by target-specific scalar dead code elimination. All block prefixes have the same control and external state. Dead virtual registers may differ. |

[Program.lean](Program.lean) lifts local equality to programs by induction
on the number of steps. A PC can revisit any instruction. The proof has
no unrolling limit. The state can include an entire input stream, scheduler
choices and an absorbing stopped state with exit status. Instructions outside
the transformation have an arbitrary shared transition.

The SIR model covers these rules.

* [Equal-arm Mux](SirMux.lean) preserves both value planes at any width,
  including unknown control bits and Z data. Both arms have the result width.
* [Shift and mask](SirExtract.lean) captures a two-state load, intervening
  actions and its use in one region. The proof derives stability of the
  original object from each action's write summary. It allows arbitrary
  extension bits above the intermediate width.
* [XOR chains](SirParity.lean) covers arbitrary binary trees of one-bit
  slices from a shared source. [SirXorScan.lean](SirXorScan.lean) follows
  register definitions through casts and shared XOR nodes. It proves that
  the bounded stack traversal preserves the value for every input word
  and budget. The graph supplies the reaching definitions and the bit-zero
  semantics of each node. Unmatched input words can contain X or Z.
  Canceling a repeated position requires a clear mask on the source,
  even in a two-state unit with masked caller arguments. The local pass
  has no such facts and always applies the population-count guard.

[MirIdentity.lean](MirIdentity.lean) handles eight AArch64 immediate
identities and six shared by x86-64. [MirDce.lean](MirDce.lean) models
AArch64's repeated use scans and a batched version of x86-64's dependency
marking before allocation. The former terminates at a fixed point and the
latter computes the least closed set of demanded registers. Both preserve
traces on arbitrary finite CFGs, including loops and parallel phi reads.
Effects can record memory changes, calls, events and status. Pure operations
must be total, and all register reads must be listed.

### x86 predicate materialization

[X86Predicate.lean](X86Predicate.lean) models a SETcc overwriting the low
byte of an arbitrary 64-bit destination. It proves that the byte store and
byte test observe the intended Boolean, that MOVZX produces its canonical
full-width value, and that a full-width test of a byte-only result can fail.
It also proves that a mask or zero-extension to a byte bounds the old
destination by 255, which suffices to elide MOVZX even for full-width uses.
The choice of consumers and propagation of bounds are separate obligations
of the emitter.

[X86Zero.lean](X86Zero.lean) checks the ZF conditions for full-width
self-tests and zero-extended results. It also proves preservation through
an independent conditional write and gives a counterexample for a narrow
test. The decoded Z3 cases cover consecutive distinct selects with a shared
condition and check that a narrow test alone would be insufficient.

### SystemVerilog reference semantics

[SvSpec.lean](SvSpec.lean) imports only Lean Std. It defines a subset of
[IEEE 1800-2023](https://standards.ieee.org/ieee/1800/7743/) using four
distinct logic values and vectors indexed from the least significant bit.
Expressions are pure and already elaborated. The caller supplies the
operand widths and propagated signedness.

| Language rule | Correspondence with the SIR model |
| --- | --- |
| §§6.3.1, 6.11.2, 11.8.2, logic values and integer conversion | [SvValues.lean](SvValues.lean) proves both encoding round trips and the ordinary two-state immediate path. Signed widening by SIR Ident is covered up to 64 output bits. Unsigned extension and truncation have no such limit. |
| §§11.4.8, 11.4.10, bitwise operators and shifts | [SvOperators.lean](SvOperators.lean) relates four-state XOR trees to guarded parity folding, and unsigned two-state logical right shifts with known counts and low masks to field extraction. |
| §§11.4.5, 11.4.11, conditional expressions | `direct_mux_iff` gives the exact condition for using a plain SIR Mux. `conditional_sound` proves a reference translation for every pair of equally sized integral arms. |

The two-state conversion is a language operation. The modeled path for an
ordinary immediate first clears unknown bits in the payload, as in
[canonicalize_unit](../../crates/celox-sir/src/two_state.rs), then drops
the mask when executing the immediate. Dropping the mask alone would
turn X into one. Wildcard patterns and the choice to simulate a whole
design in two-state mode are outside this conversion theorem.

There is a concrete gap at the conditional operator. With an ambiguous
selector, Table 11-20 merges two Z bits to X. SIR Mux preserves a shared Z.
For `1'bx ? 2'bz0 : 2'bz1`, the SV model returns `xx` and a direct Mux
returns `zx`. A direct Mux agrees exactly when the selector is unambiguous
or the arms have no shared Z position. The [shared lowering](../../crates/celox-frontend-core/src/symbolic/conditional.rs)
tests the reduced condition for ambiguity. On that path, XOR with zero
converts remaining Z bits to X. A known condition preserves the selected
arm. The frontend can skip normalization when a two-state guard or a
comparison of two-state operands decides the result. A Z-free constant
or a logical result in either arm also rules out shared Z bits.

### One nonblocking assignment batch through optimization

[SvNBA.lean](SvNBA.lean) specifies one batch of delay-free nonblocking
assignments using IEEE 1800-2023 §§4.4.2.2, 4.4.2.4, 4.5, 4.6, 4.9.4 and
10.4.2. Assignments arrive in execution order. No particular order between
concurrent processes is assumed. Each right-hand side reads the old state.
The captured updates are applied in order, so a swap works and the final
write to a repeated destination wins.

[SvLowerNBA.lean](SvLowerNBA.lean) gives a reference lowering to one SIR
Transition unit. It loads the operands, saves each result in a fresh
register, then emits stores in queue order. Identical conditional arms use
the same operand register. The theorem `source_to_optimized` compares the
SV result with the completed request and final state after any sequence
of the three modeled optimization stages. It quantifies over every source
state, batch length and common variable width. The evaluator takes five
machine steps to execute this single-block unit regardless of batch length.

The source syntax covers whole, statically addressed four-state variables
and pure reads or integral conditionals. All four-state operands are
allowed. `normalize_sound` proves the correspondence of the operations
following a plain Mux, modeled as one straight-line region with private
temporaries. `shared_z_observable` checks that the completed request exposes
X at the shared Z bit after every modeled optimization sequence.

No other process writes during sampling or observes intermediate stores.
Delays, event feedback, races and region iteration remain outside this
theorem. The reference lowering is handwritten. The proof does not verify
the Rust frontend's construction or scheduling of the instruction list.

### Observational equivalence for sequential SIR

[SirExecution.lean](SirExecution.lean) defines `Execution.Equivalent`. For
every initial memory and every finite sequence of input patches and requests,
the two programs must have the same observations. Choose a memory projection
to expose the output objects, or use the identity to compare all storage.
Inputs write fixed bit ranges before each request.

* Runtime events expose the site and the ordered argument values, including
  both payload and mask. Each completed request exposes its kind and the
  projected memory. An error reports its code and projected memory.
* Each unit starts with fresh registers. Blocks run their instructions in
  order. Jump arguments read a common predecessor snapshot. Branch and Switch
  use raw payload bits as in the [interpreter](../../crates/celox-sir/src/interp.rs).
  Missing blocks, bad transfers and missing roots have a distinct invalid status.
* Input patches and memory retain both planes. A two-state Load of at
  most 64 bits takes only the payload, matching `load_u64` and `set_small`.
  Wider loads and all four-state loads take both planes. The model uses
  the destination register width as the access width.
* Requests select the observation units or a Transition, FromInputs, Sample
  or Publish group. The [FromInputs fallback](../../crates/celox-sir/src/update.rs)
  runs the observation units before Transition when the direct entry is absent.

[SirTrace.lean](SirTrace.lean) compares all finite event prefixes and
completed traces with their results. A deterministic execution that never
finishes has no completed trace. Its events still matter. The proof of
`simulation_sound` uses a simulation in each direction, so a step may
match zero or more steps and silent divergence cannot be replaced by a
return. The evaluator's fuel is only for examples. Its successful runs
are sound and every terminating trace can be evaluated with enough fuel.

[SirExamples.lean](SirExamples.lean) proves that an unguarded Mux rewrite
changes an observable X to Z and that a silent loop diverges. It also
checks parallel argument swaps, event order before a fatal error and a
FromInputs update that publishes a driven Z.

The model covers sequential update roots, the local rules above, immediates,
ordinary contiguous loads, stores and copies between storage regions, and
runtime events. It assumes valid memory ranges and initialized register
uses. It omits dynamic layouts, sparse commit scheduling, trigger delivery,
function calls, process suspension and parallel execution. The structural
CFG condition covers entries, successors, argument counts and widths.
The full Rust verifier has additional obligations.

### Lifting the Rust decisions to sequential programs

[SirEquivalence.lean](SirEquivalence.lean) imports the generated `Projected`
module. Run the proof runner to build it. The modeled optimizer calls the
projected Mux rule and the projected extraction and XOR guard functions.
Extraction uses a 64-bit `usize` limit and leaves unrepresentable widths
alone. The Rust matcher, mask construction and region replacement are still
modeled by hand.

For any finite list of stages, the selector at each stage may inspect the
current unit, block ID and instruction. `optimizer_correct` lifts the local
proofs through instruction lists, control flow, execution units and request
dispatch. It quantifies over memory projections, including the identity.
`valid_optimize` separately proves preservation of the structural CFG
condition. Both results apply only to the three listed transformations.

For future passes that change block boundaries, `equivalent_of_simulations`
reduces equivalence to two simulations starting from the same memory and
inputs. `bypass_empty_jump` shows that skipping a parameter-free empty jump
at the current cursor preserves observations for arbitrary continuations.
It does not verify the Rust CFG simplifier.

### Connection to the Rust implementation

[check.py](check.py) invokes `cargo rustc --locked --lib` for the SIR optimizer
and both native backends with their default features in the dev profile.
It asks rustc to emit its type-checked mid-level IR. This compiler IR
describes the Rust functions that transform Celox SIR and MIR.

[typed_rules.py](typed_rules.py) reads selected basic blocks and follows
their operands and successors. It extracts the following decisions.

* AArch64 and x86-64 immediate identities, including immediate types,
  register operands, move construction and writeback.
* The equal-arm Mux comparison and replacement when SCCP reaches that case.
* The final bounds and width comparisons for bit extraction. For XOR
  folding, check that the guard consults the replacement source in the
  two-state set, plus the leaf count, collisions and nonempty mask.

[project_rules.py](project_rules.py) emits Lean definitions and equivalence
proofs against the modeled rules. A second reader checks the surrounding
Rust source patterns and must produce the same obligations. The runner
checks the reported axioms against `propext`, `Classical.choice` and
`Quot.sound`. For each of five negative tests it independently edits a
temporary source copy and the corresponding rustc output in memory. The
projections must agree and Lean must reject the resulting proof. Temporary
MIR and Lean files stay in a fresh directory under `work/`.

The CI lint job runs these checks for full Rust coverage and for changes
whose test scope includes any of the three crates. Run the reader tests with
`python3 -B -m unittest discover -s conformance/optimizer`.

Both readers and rustc are trusted. The printed MIR format, closure names
and debug bindings depend on the pinned compiler. An unsupported block
shape in the selected fragments can require a reader update even if a
refactor preserves behavior. Review such changes against fresh compiler
output. The translation covers normal returns and assumes the surrounding
control flow reaches the matched regions with the indicated inputs.
The proof assumes correct IR semantics, types, valid addresses, representable
offsets, sound effect summaries and correct identification of expression
regions with private temporaries. SSA matching, construction of fresh
registers, the Rust dependency graph and its worklist implementation are
outside the correspondence check. The x86-64 marking model assumes unique
scalar definitions and observable roots without scalar destinations.

These results leave open the other optimizer passes, the full Rust pass
dispatch and the correspondence of the models with the executable IR.
Transformations that change scheduling, block boundaries or loop structure
still need pass-specific simulations or another proof of equivalence.
The Z3 tests below exercise the Rust implementation on selected programs.

## Z3 checks

Run the solver tests from the repository root in the development shell with
`z3` on `PATH`.

```sh
(
  for proof in conformance/optimizer/*.smt2; do
    echo "$proof"
    result=$(z3 -T:30 -model "$proof") || exit 1
    echo "$result"
    test "$result" = unsat || exit 1
  done
) &&
cargo test --locked --lib -p celox-sir-opt -p celox-backend-x86 -p celox-backend-arm64 \
  --no-fail-fast formal_ -- --ignored --nocapture
```

### Rule proofs

The standalone formulas check mathematical rules independently of the Rust
implementation. They assume the matcher established the stated preconditions.

* [Bit extraction](extract.smt2) considers an arbitrary output bit for
  arbitrary positive widths, an arbitrary shift and a shared memory function.
  The extension bit is unconstrained, so the proof covers either extension.
* [XOR folding](parity.smt2) proves the bit identities used in the induction
  below, including preservation of unknowns under the disjointness guard.
* [Known bits](known_bits.smt2) checks the common x86-64 and AArch64
  transfer rules for every pair of 64-bit operands and every pair of sound
  fact sets. It covers bitwise operations, truncation, joins, wrapping
  addition, logical shifts and bounds used by signed and unsigned comparisons.
  Multiplication and propagation through the CFG are outside this proof.

### Translation validation

The Rust tests are compiled into the owning crates so they can invoke private
passes. Ordinary unit tests exercise regression guards without requiring Z3.
The solver tests are opt-in.

[The x86 predicate checker](x86_predicates.rs) decodes the emitter's bytes
for unsigned less-than followed by a register select. It compares the
required result bits and selection against their specification for symbolic
inputs, including dirty upper bits and a flag clobber. A negative control
uses a full-width test on a byte result. This small checker trusts the
decoder and its own instruction semantics. It does not validate the
allocator, the selection of byte-only uses or the rest of the function.

For each concrete pair of programs, the checker asks whether **any** initial
memory makes the exit status or final memory differ. Each input word is a free
64-bit vector shared by the two executions. Each run has fresh registers.
Partial writes retain untouched bits, including across a word boundary.
A word written on only one side is compared with its initial value on the other.

The symbolic executors enumerate paths separately. Each branch partitions the
incoming path condition, and each jump binds its successor's parameters or
phi sources. The query is the disjunction over pairs of exits of

```text
before_guard AND after_guard AND
  (before_status != after_status OR some final word differs)
```

Only `unsat` proves equivalence. A satisfiable query reports a model.
For SIR, `state_I_V_W` denotes word W of variable V in instance I.
`mask_state_I_V_W` holds its unknown bits. For MIR, `mem_W` covers bytes
`8*W` through `8*W+7`. A timeout, solver error, unsupported reachable
instruction or cycle fails the test. Negative controls require satisfiable
queries for deliberately different programs.

#### Scope of the Rust tests

* [SIR](sir.rs) checks changed passes in the combinational and fused FF
  execution-unit pipelines, plus individual rewrites. Cases cover two-state
  and four-state payloads, signed widening, narrow and multiword values,
  branches, block arguments and static stable-state accesses. Unknown masks
  are independent of payload bits so the solver can distinguish X and Z.
  A shift preserves Z. A bitwise AND with one converts it to X. Likewise
  two occurrences of an unknown bit cannot cancel in a four-state XOR.
* [MIR](mir.rs) compares each target's complete optimizing pipeline before
  register allocation and also checks known-bit folding separately. Both
  targets run on the host without executing generated instructions.
  The [x86-64](x86.rs) input is legalized first. The [AArch64](arm64.rs)
  optimizer runs before shift legalization. MIR requires zero or sign fill
  for counts of 64 or more. On x86-64 the checker models the raw shift
  modulo 64 and checks that removing the overshift guard is detectable.
* The [solver interface](smt.rs), symbolic instruction semantics and Z3
  are trusted. Static memory is assumed valid and independent across SIR
  objects. MIR uses one little-endian simulation memory. The SIR and MIR checks concern
  declared IR effects. They do not validate register allocation, spill
  metadata, machine code or the IR interpreters themselves.

The universal quantifier covers data for the supplied IR shapes, widths,
constants and pass configurations. Other programs require their own checks.
The suite does not prove optimizer correctness for arbitrary IR, loops,
dynamic addressing, calls, event effects, floating point, SIMD or whole-program
scheduling. To cover a new rewrite, add a unit to the SIR pipeline cases or
construct a MIR function for `prove`. Keep the output observable and assert
that the intended transformation fired. Add missing semantics explicitly.

## Why the guarded rules work

The following arguments explain the guards independently of the finite set
of solver fixtures. They assume well-typed SIR and a source load whose value
is unchanged where the replacement is issued.

For the two-state shift-and-mask rewrite, let the source have width N, the
logical right shift count be K, the intermediate width be T, the low-ones
mask have width W and the result have width R. Put L = min(W, R). The
matcher requires K + W ≤ N and L ≤ T. For each output bit j < L, the shift
reads source bit K + j in bounds, truncation keeps it and the mask passes it.
For each L ≤ j < R the mask clears bit j, including any extension bits.
Loading L bits at offset K and zero-padding to R thus gives the same result
for every source. Keeping the destination type preserves how future users
extend that result.

For a one-bit XOR result, follow bit zero through each operand. Every
positive-width identity cast keeps bit zero and binary XOR combines precisely
those two bits. A leaf selects one source bit. At a binary node, use
associativity and commutativity to group the two child reductions by source
position. The last identity in `parity.smt2` combines each pair of selectors
by XOR. Normalizing a Z leaf to X before a binary XOR preserves the result.
By induction a known bit contributes to parity exactly when it occurs an
odd number of times. An unknown leaf makes the result X even when it occurs
an even number of times. A caller argument or a wide load can carry a mask
in two-state mode as well. When the source may carry a mask, the guard
requires the parity mask to have as many set bits as there are leaves.
This implies that all the selected positions are distinct.
Masking then retains all the selected unknowns and clears all unselected
ones. Reduction XOR therefore agrees in both the known and unknown cases.
