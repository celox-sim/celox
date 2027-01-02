# Optimizer rule proofs and translation validation

## Proofs over arbitrary programs

Run `python3 -B conformance/optimizer/check.py` from the repository root
with the repository's Rust toolchain, Lean 4.30.0 and Std. Use
`--lean /path/to/lean` to select a binary. `--jobs N` bounds the number
of parallel Lean processes (default up to four).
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

[SvLogic.lean](SvLogic.lean) and [SvNumeric.lean](SvNumeric.lean) extend
the reference calculations to more operators from §11.4. In particular,
logical AND resolves each operand before combining the truth values.
`2'b1x && 1'b1` evaluates to one. Propagating the first mask without
checking its known bits would produce X.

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
including caller arguments, the two programs must have the same observations. Choose a memory projection
to expose the output objects, or use the identity to compare all storage.
Inputs write fixed bit ranges before each request.

* Runtime events expose the site and the ordered argument values, including
  both payload and mask. Each completed request exposes its kind and the
  projected memory. An error reports its code and projected memory.
* Each unit starts with fresh registers. Its positional arguments supply
  payload and mask, truncated to the formal widths. A missing argument list
  defaults to the empty list. A wrong arity stops with `invalid`. A loop
  back to the entry uses the edge arguments. Blocks run in instruction order.
  Jump arguments read a common predecessor snapshot. Branch and Switch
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

The machine also models contiguous commits, trigger notifications, captures
and effectful instructions that can return a value, emit events, update
memory or stop execution. A call can use a shared response function with
explicit arguments. Its implementation and the runtime scheduler remain
outside the proof. Structural validity covers entries, successors, argument
counts and widths. A proof that uses SSA states its extra assumptions.

[SirSimulation.lean](SirSimulation.lean) lifts per-unit simulations to every
root and input sequence. `equivalent_aligned` permits different control
paths. A nonempty segment on each side produces the same events and
related endpoints. This progress requirement prevents a transformation
from silently losing divergence. Memory views may hide private objects
only when the relation is preserved by every permitted input and step.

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

For passes that change block boundaries, `equivalent_of_simulations`
reduces equivalence to two simulations starting from the same memory and
inputs. `bypass_empty_jump` shows that skipping a parameter-free empty jump
at the current cursor preserves observations for arbitrary continuations.
It does not verify the Rust CFG simplifier.

### Pass proofs

Each row links to a proof or its composition theorem. The input
types and hypotheses on that theorem delimit the allowed programs.
Some modules also contain executable examples checked by the kernel.

| Sequential SIR | Obligation |
| --- | --- |
| [Reachability and dead definitions](SirDce.lean) | A finite worklist follows successors and definition uses. Keep the entry signature, observable roots, terminator operands and live edge arguments, even across a backedge. |
| [Four-state Boolean expressions](SirLogic.lean) | Relate interpreter and native truth bounds to IEEE 1800-2023 §11.4.7. A known one decides a vector operand, including when the remaining chunks contain X or Z. |
| [Constant evaluation](SirArithmetic.lean) | Track operand widths and signed extension before arithmetic. The SCCP lattice distinguishes an unseen register, a constant with both planes and a varying register. |
| [Scheduling and store grouping](SirSchedule.lean) | Commute independent operations without crossing an observation, failure or alias. Store coalescing requires contiguous unobserved ranges and a safe insertion point. |
| [Store forwarding and aliases](SirStoreForward.lean) | Prove the lookup invariant while partially overwriting a cached range. Check readiness of the representative of each copy before using it. |
| [Partial forwarding](SirPartial.lean) | Maintain a disjoint partition of stored pieces. Reconstruct a covered load in bit order and preserve its mask, including when a contributing register is wider than the store. |
| [Unit pipeline](SirPasses.lean) | Compose local rules, unreachable code and dead definition removal, forwarding, scheduling, coalescing, commit splitting and sinking. The unit proof permits every projection of the final memory. |
| [Dead stores and round trips](SirSegments.lean) | Check visible objects and intervening reads. Packed segment checks certify pending writes, undefined reads, joins, and exits on every path before private storage is redirected. |
| [Program phases](SirOptimization.lean) | Compose unit passes with elimination of working stores, dead stores, round trips and publication forwarding. The observation function reads only the exposed objects. |
| [Sparse conditional constant propagation](SirSccp.lean) | Propagate masks and constants only through active edges, including backedges. Entry values come from the caller. A finite progress argument bounds the queue and the rewrite preserves SSA. |
| [Global value numbering](SirGvn.lean) | Require dominance and a matching expression key. Commutative opcodes still need identical semantics under the operand extensions selected by the current widths and signedness. |
| [Predicates and case threading](SirCaseThread.lean) | Track facts established on the selected edge, distinguish the unknown edge, and check later occurrences of the same case constant. A case comparison can narrow an operand. |
| [Jump bypass](SirBypass.lean) | Substitute block arguments in parallel, preserve their types and keep control-flow cycles observable. Prove a decreasing measure for repeated bypass. |
| [Facts at joins](SirJoin.lean) | Solve edge polarity and predicate agreement to a fixed point before replacing a choice. The result covers different worklist orders and masked inputs. |
| [Motion across predecessors](SirMotion.lean) | Move eligible computations only with valid operands at the new site. For loads, show the same object and bit range are read without an intervening write. |
| [If conversion](SirDiamond.lean) | Check the two arms, speculation, paired stores and target arguments before collapsing a diamond. The proof includes the construction and naming of the replacement instructions. |
| [Concatenation](SirPack.lean) | Combine adjacent slices and loads, check element and machine-width bounds and preserve payload and mask. The proof includes replaying uses of each fresh temporary. |
| [Local Mux expansion](SirLatePass.lean) | Split a selected Mux into blocks, route the chosen arm and resume at the suffix. Prove a decreasing measure for the pending sites and preserve the original SSA uses. |
| [Boolean phi compression](SirOutcomeSSA.lean) | Encode incoming edges as one tag. Derive each predicate from a literal or a branch fact. Require a clear mask for data uses and distinguish two ports with the same target. The selector width, comparisons, and disjunction reconstruct the predicates while preserving SSA. |
| [Common loads](SirHoist.lean) | Check incoming edges and matching static loads. A cached predecessor load must survive later writes. Prove transitive renaming agrees with each edit, and that each successful batch strictly decreases the instruction count. |
| [Whole SIR schedule](SirTypedPipeline.lean) | For any finite schedule of the modeled stages, preserve every unit signature, SSA validity and the observations of any finite sequence of requests. The inputs need no execution bound. |

`Optimization.Context.correct` relates the input program to the computed
result of a finite schedule. A stage that needs typed expressions or
predicate information must provide a layout for the **current** unit. Its
soundness proof supplies the SSA invariant used by the following stage.
The equalities cover the caller interface, ordered events, snapshots of the
exposed objects, errors and divergence for arbitrary initial memory. Other
objects are private to the model. Including every object in the view rules
out transformations that require an unobservable object.

For resumable process units, `Process.all_inputs` uses the sequence
selected by `PipelineBuilder::process`. Its GVN switch selects removal
of dead definitions. The projection of `ControlFlowSimplifyPass` and
`PostGvnCfgCleanupPass` checks which analyses feed which stages, how
the change flags control the back edge and when the final sweep runs.
`Process.control_all_inputs` permits arbitrary observations of shared
memory after every request, including for any finite prefix of a loop.
`Process.optimize_stable` shows that once every unit has reported an
unchanged round, a longer log cannot change the output.

The proof quantifies over the flags returned by the individual stages.
It does not show that Rust always reaches a fixed point. The model
maintains SSA by taking the reachable subgraph immediately after graph
edits. Register-type table trimming is outside its state.

[SvNBAInput.lean](SvNBAInput.lean) derives the input invariant from the
single-batch SystemVerilog lowering. `source_to_schedule` gives the
completed request and returned bits on every exposed object for that
batch, after the entire schedule. This result retains the restrictions
on source expressions and scheduling described above.

| Pipeline | Obligation |
| --- | --- |
| [Block memory scans](SirBlockCache.lean) | Preserve both planes across prefetch, subsumption, local reuse, commit replay and scheduling. Check all new temporary registers. |
| [Split stores](SirSplitStores.lean) | Check the [MSB-first inputs and LSB-first ranges](SirSplitChunks.lean), insertion of complete chunks, allocation, early exits and a final unused-definition sweep. Positions are proposals. The model checks dependencies at each crossing and validates SSA before accepting an edit. |
| [Indexed stores](SirIndexed.lean) | Contract a complete ladder of equality tests to one element store. Each key writes the same register without triggers or captures. The proof checks domain coverage, argument transfers and both memory planes. |
| [Mux recovery](SirDispatch.lean) | Expand a priority chain to a switch with a fallback. Preserve the first matching key, even with duplicates. [Guarded regions](SirGuardedTransfer.lean) branch on a known predicate and transfer a group of choices in parallel. |
| [Count idioms](SirCount.lean) | Replace the last accumulator in a population count or a leading or trailing zero count. Check all four orders of the mux tests, the no-match sentinel and the counter width. Dead definition removal preserves other uses. |
| [Masked array reduction](SirArrayScan.lean) | Compare an eager reduction with an actual search loop over the set bits of the active mask. [Clearing a bit](SirArraySearch.lean) strictly advances the search. Every key uses the same narrow element and memory version. |
| [Circular priority](SirCircularRun.lean) | Compare the five-block loop with the [selected and empty arms](SirCircularTarget.lean) via the same minimum-age specification. [Rotation and CTZ](SirCircularAge.lean) return the smallest modular distance from the head or the empty result. |
| [Pass builders](SirBuilder.lean) | Expand every task in projected order and compose arbitrary invocations of all nine entry points. The options can enable every pass at once. |

[Cofactor.Plan.refines](SirCofactorPlan.lean) handles a group of
Mux, one-bit AND and logical AND instructions controlled by the same
known predicate. In both execution modes the guard needs evidence of
a clear mask. AND also needs a clear payload. Each edge may skip private
definitions, substitute the selected source, or copy a load, immediate,
Ident or declared pure operation. The proof preserves signedness and
both value planes through the parallel transfer at the join.

[cofactor_rules.py](cofactor_rules.py) follows selection, copy and
argument construction in the Rust source and typed MIR. The projection
uses a contiguous group after its common code, with the private zero
at the start of the false arm. Planning the segment and proving that
arbitrary common instructions can move ahead of it are separate
obligations. The liveness check in the proof covers code outside the
segment, including the original terminator and loop re-entry.


`Builder.all_inputs` applies to each SSA program, mode and option
combination. It also covers the combinational and fused entry points
with all passes enabled. `Builder.arbitrary` composes finite sequences
of these schedules. Each invocation may select new options.

A recovery action receives a structurally typed site. The site supplies
the source instructions, operands and freshness constraints. The action
proves equivalence, checks the replacement graph and can decline the edit.
[SirSubgraph.lean](SirSubgraph.lean) accounts for the prefix, the continuation
and the new local registers. The premise about the old graph is checkable
in the examples. It does not assume equality of observations.

The masked search models its eager expression as a pure operation with
explicit two-state inputs and array elements up to 64 bits. The circular
scan takes a normalized packed predicate and head. It covers the counted
minimum-age loop. The alternate bitmap and payload recognizers require
their own arguments. Guarded regions include parallel groups of choices
and the edge-local copies described above. Alternate value recipes for
indexed writes remain outside those sites.

These theorems use the modeled actions for each task. The readers check
builder order, constructor choices, cache guards and selected data flow.
Candidate selection, the representation of helper instructions, the
pass manager's skip decisions and how the Rust analysis populates every
layout remain separate correspondence obligations. A block scan models
load aliases with identity instructions followed by copy propagation.
The extra SSA check during load grouping rejects invalid temporary plans.

| Scheduled source | Obligation |
| --- | --- |
| [Activations](SvActivations.lean) | Apply input writes and sample every right-hand side before publishing. Compare all observations and the final result. |
| [Operators](SvIntegral.lean) | Decode the four-state word operations at the common operand width. |
| [Expression lowering](SvIntegralEmit.lean) | Allocate disjoint SSA ranges and preserve values across evaluation of later operands. |
| [Integral expressions](SvIntegralProgram.lean) | Compile each ordered batch to typed SSA. Prove the source observations after constant propagation or value numbering followed by any builder schedule. |

`SV.NBA.Integral.source_to_builder` starts from lists of assignments
indexed by transition. For each finite input sequence, the optimized
program gives the same snapshots and completion status as `simulate`.
This includes repeated writes to an address within a batch and arbitrary
four-state inputs. The compiler derives SSA validity and constructs the
typed layout for the optional first pass from the source expressions.

The source has delay-free, ordered nonblocking assignments to static
whole variables. Operands have a common elaborated integral width. The
source makes any conversions to two states and extensions of one-bit
results explicit in the semantics. Its expressions can nest reads,
literals, unary and binary operations, and conditionals. The driver
receives the ordering of activations. Elaboration, event-region
scheduling and the Rust frontend are outside this theorem.

| Scalar MIR | Obligation |
| --- | --- |
| [Uses and branches](MirBranchPipeline.lean) | Check the 103 x86 scalar operand layouts, demand propagation, equal-arm selects and fused control. [Flag publication](MirPublication.lean) keeps the scratch definition and condition uses under both phi policies. The observable state projects away dead scalar destinations. |
| [Scalar copies](MirOptimization.lean) | Follow complete definition chains independent of block order. Keep a 32-bit move when the upper bits can be nonzero. Carry the argument through phi uses and comparison consumers. |
| [Word operations and immediates](MirImmediate.lean) | Check signed and unsigned comparisons, wrapping word operations, guarded scans and immediate encodings. Relate constant tables to surviving definitions. Read frame selection in the optimizer and emitter independently. |
| [Unsigned bounds](MirUpper.lean) | Relate each projected x86 transfer to the value stored by its defining instruction. |
| [Dependency walk](MirUpperWalk.lean) | Prove termination and table safety for the postorder walk. Use the computed bounds for flag normalization, comparison folding and 32-bit copy elimination. |
| [Common subexpressions](MirCse.lean) | Reuse available values and preserve reads, snapshots and branch decisions when combining the arithmetic passes. |
| [AArch64 memory](MirMemoryPipeline.lean) | Forward and narrow ordinary memory accesses and eliminate overwritten stores under the modeled lifetime and alias conditions. Preserve live inputs at phi edges. |
| [x86 addressing and stores](MirDirectStore.lean) | Track indexed addressing, direct stores, truncation and sign-extension of immediate fields. Check all uses before removing a definition. Prove the [frame register](MirConstantStore.lean) and wrapping address are preserved when folding a displacement. |
| [Named control flow](MirNamedTyped.lean) | Relate named successors to the indexed graph. Thread jumps and simplify branches while checking predecessor and phi maps. |
| [Literal motion](MirSink.lean) | Move eligible literal definitions to the consuming block. Reestablish dominance and preserve all snapshots while permuting the instruction stream. |
| [Register compaction](MirCompaction.lean) | Renumber scalar sources and destinations with an order-preserving map and carry spill metadata to the corresponding slot. |
| [x86 scalar pipeline](MirNativePass.lean) | Embed the scalar passes in the named graph and prove validity after address changes, copy rewriting and removal of unused instructions. Constant index folding checks the original and proposed static offsets, with pointer operands exempt from frame selection. Constant deduplication uses a new table per block, redirects uses including phi inputs across the graph, and erases duplicate definitions. |
| [x86 arithmetic and masks](MirNativeMask.lean) | Prove mask-chain and component rewrites with fresh helper definitions. Combine and cancel [immediate shifts](MirShiftLaws.lean). For a [wide AND](MirShiftExchange.lean), count phi operands and relate the modified register to its sole consumer across loop iterations. The proofs account for shared sources, 32-bit zero extension and allocator limits. |
| [Known bits](MirKnownExpr.lean) | Prove soundness of the projected bit and interval transfer functions. Precision may be lost without losing any reachable word. |
| [Known bits on cycles](MirKnownAnalysis.lean) | Derive inductive facts from the computed worklist solution across repeated visits. Check assertions about a value at its definition and use sites. |

| SIR event execution | Obligation |
| --- | --- |
| [Sparse event-tail canonicalization](SirSparse.lean) | Extract both required event families, the sparse commit predicate, the retention bits, the tail block and the disabled-optimizer route. Relate sequential publication to a simultaneous update of both planes. |
| [Removing deferred markers](SirDeferred.lean) | Derive the tail buffer from every block, prove that removing each declaration preserves SSA, and compare the rewritten executable to a reference evaluator on arbitrary block visits. |
| [Event execution for O0 and optimized SIR](SirEvents.lean) | Connect the extracted entry selection to execution for every request sequence. Preserve observation fallback, absent and empty groups, runtime events and divergence, and prove SSA on the resulting groups. |
| [From event storage to builder inputs](SirEventInput.lean) | Enumerate a finite program including new publication units. Derive validity and compose required scheduling with typed SIR builder invocations over the full input trace. |
| [SIR unit selection and shared storage](SirFocus.lean) | Select any subset of units per pass, including stages that hide private working memory. Derive validity, parameter preservation and trace equivalence for the resulting mixed schedules. |
| [SIR entry kinds and unit occurrences](SirOccurrences.lean) | Distinguish equal units by entry, event and ordinal. Derive validity for standalone function and process bodies, including calls to the optimizer with arbitrary execution roots. |
| [SIR runner dispatch](SirRunner.lean) | Recover per-entry pass managers, combined observation and fused batches, late work, and the split, process and function schedules from the Rust source and typed control flow. Connect their unit stages to indexed SIR semantics. |
| [SIR group classification](SirGrouping.lean) | Check all three Rust reuse tests, including exact equality after both prefilters. Track representative slices through flattening, splitting and alias restoration. |
| [SIR representative substitution](SirCached.lean) | Compose representative optimization with the dispatcher. Reconstruct output by position under every original execution root, including aliases sharing mutable memory. |
| [Pending SIR stores](SirPending.lean) | Read the reverse scan, barriers and stable sort keys. Prove the reorderings permitted by store and publication independence, including zero-width writes and two-plane state. |
| [Stable ordering of pending writes](SirPendingOrder.lean) | The reverse scan proves a crossing invariant for every recorded last read. The stable sort uses it to preserve memory, register availability, and events across the complete block. |
| [Pending writes across an event](SirPendingEvent.lean) | Compute working-slot observers from every block of each event group. Lift the selected rewrites to arbitrary requests and check overlapping pending stores and remote observers. |
| [Complete SIR event pipeline](SirUnified.lean) | Project both complete-event loops, flags and hazard scope. Use one observer inventory per event address. Run typed sinking and forwarding candidates in the extracted order. |
| [SIR pending-bit propagation](SirHazards.lean) | Read the event CFG scan, updates, allocation and successor queue. Establish termination, including first visits with no marks, duplicate successors and arbitrary backedges. |
| [Whole-event hazard coverage](SirHazardFlow.lean) | Run the extracted worklist over packed segment updates, failure exits, opaque writes and clipped observations. Cover every report along every finite CFG path, including repeated edges. |
| [SIR event segment boundaries](SirEndpoints.lean) | Extract endpoint inclusion, layout size and both exact searches. Check absolute object separation and per-segment membership for every bit of a nonempty interval. |
| [Event-wide observation coverage](SirObservations.lean) | Relate individual object bits to the actual packed worklist. Include object writes, sparse flushes, opaque calls, control-flow exits and cross-block paths. |
| [SIR hazard range coalescing](SirHazardRanges.lean) | Read insertion and overlap queries. Prove the coverage of the sorted, merged list for any input order, including adjacent ranges and a saturating upper endpoint. |
| [SIR blocks and complete events](SirEventGraph.lean) | Compile finite SIR units to memory events and CFG edges, retaining sparse block keys, nonzero entries, branches, switch arms and error exits. |
| [Combining SIR control flow](SirEventMerge.lean) | Check the rustc control graph of merge_sir_eus through merge_sir_eu_refs_with_provenance. Derive the merged hazard CFG and prove the equations for every constituent block, preserving errors and linking only normal exits. |
| [Complete-event publication sites](SirEventSites.lean) | Compute WORKING readers, the packed hazard fixed point, and both site lists from the current SIR. Prove the tests for observations, exits and reader uniqueness, then instantiate the complete-event pipeline. |
| [SystemVerilog batches through SIR dispatch](SirDriverTrace.lean) | Realize a finite transition design as SIR groups. Connect the four-state reference sequence to the main optimization runner, including typed constants and common expressions, scheduling and event-wide publication guards. |
| [Lane-specific SIR pipelines](SirLaneRunner.lean) | Read parallel dispatch and reassembly. Prove that each optimized unit retains its lane, and that evaluations followed by applications preserve all observations for any event sequence. |
| [Fallible parallel lanes](SirLaneGuard.lean) | The selected indices are precisely the aligned pairs that cross no error terminator, fallible call or potentially fatal capture. In particular, early failure cannot be crossed by moving publication. |
| [Parallel access sets](SirLaneAccess.lean) | Count staged users once per evaluation/application pair, even when both access the same object. Prove all other pairs avoid the staged slot and account for intervening reads, writes and calls. |
| [Parallel instruction rewrite](SirLaneRewrite.lean) | The paired Rust edit changes only selected staged addresses and removes only same-object transfers. Filtering cannot invent candidates or alter the lane and CFG skeleton. |
| [Execution between publication endpoints](SirLaneSequence.lean) | Use a different memory relation after evaluation and at publication. Only normal returns can carry pending values across a lane boundary. All other exits have the public relation. |
| [Facts across the evaluation and application](SirLaneFacts.lean) | Run the per-segment worklist over both components using the extracted merge edges. Every reachable block checks for unseeded staged reads, pending old reads, and unpublished writes at exits. |
| [Dense paired publication](SirLaneDense.lean) | At the joined evaluation exit, live bit facts yield a memory relation which is local to the candidate object. The application consumes it, restoring public equality on every normal or failing exit. |
| [Untouched SIR lanes](SirLaneContext.lean) | Derive isolation of the staged slot from the pair count and call effects, including when its evaluation only reads STABLE. Prove preservation of the scheduled observations when the selected object is published directly. |
| [WORKING definition analysis](SirUndefined.lean) | Start the WORKING bit vector at all ones, clear only definite writes, and use the extracted read and merge rules to detect every potentially undefined observation on a finite path. |
| [Definitions and reads on the merged graph](SirDefinitionSites.lean) | Map each typed SIR load, seed, store and publication to the undefined-bit worklist. Relate the event order on both sides of a merge to the actual instruction order, including partial and overlapping bit ranges. |
| [Link both safety checks](SirLaneChecks.lean) | Use packed old-value and undefined-bit reports to derive the ready and exit conditions for every reachable state in the merged dense analysis. |
| [Dense and sparse publication inventory](SirWorkingTargets.lean) | Extract the event-wide collector, dense and sparse filters and retain_mut actions. Prove how the two maps classify each object and when the contents of the merged pair still include a publication. |
| [SIR register relocation](SirRegisterShift.lean) | Check definition and use fields, indexed offsets and argument lists through the SIR merge. Derive unchanged publication addresses, widths, capture sites and trigger lists for every register shift that fits. |
| [SIR publication decision](SirLaneTrial.lean) | Run the merged-pair analysis, collect the surviving publications and discharge the two worklist checks from an actual dense choice. Compare typed request traces with lane and call contracts. |
| [SIR publication operand checks](SirLaneDiscipline.lean) | Infer the action and address checks for a dense slot from the working-slot collector. Preserve unrelated operations including local arithmetic and trigger notifications. |
| [Multiple SIR publication targets](SirLaneComposition.lean) | Factor simultaneous kernel edits by object, even when a pair has several targets. Prove order independence, absence of duplicate edits and preservation of request arities. |
| [Independent SIR publication sites](SirLanePreservation.lean) | Prove stability of the instruction checks, the reachable flags and their transfer through a pair when other publication targets have already been rewritten. |
| [Parallel SIR access stability](SirLaneEffects.lean) | Preserve candidate windows, access counts, publication sites and private exclusions for an object outside a simultaneous edit on ordinary lanes. |
| [Parallel SIR batch publication](SirLaneBatch.lean) | Simulate any number of simultaneously selected dense objects and lane pairs under the original ordinary kernel's layout, private-storage and argument discipline. |
| [Parallel SIR target discovery](SirLaneSelection.lean) | Recover all chosen objects from the source kernels and prove equality of the observable traces, exposing all addresses except private selected WORKING slots. |
| [SIR private storage across unedited lanes](SirScratch.lean) | Track each overwritten bit on CFG paths, including loop back edges. Carry the bits defined on every returning path across lanes and stop on the first failure. |
| [SIR scratch initialization under independent edits](SirScratchRewrite.lean) | Show that redirecting and removing operations on other objects preserves the path analysis and its inter-lane return sets. |
| [SIR publication with reused private storage](SirScratchPublish.lean) | Derive parallel event and observation trace equality from definite initialization of private reads. Other events may stage and commit the same object in different units. |
| [Sparse lane entry](SirSparseEntry.lean) | Take the stable snapshot on entry, keep the overlaid writes on every back edge and relate the logical slot to an arbitrary clean backing store. |
| [Sparse publication hazards](SirSparseMarks.lean) | Relate arbitrary sparse stores and whole-object flushes with the pending-write report on the unmodified, merged control flow. |
| [Sparse pair publication](SirSparseEdit.lean) | Prove direct publication against lazy entry and complete dirty flushes through the entire kernel, including intervening and failing lanes. |
| [Sparse instruction inventory](SirSparseSites.lean) | Derive slot isolation and valid logical actions from the source inventory and the bounds of its loads and stores. |
| [Transport across other selections](SirSparseLift.lean) | Preserve safety for one sparse or dense slot when unrelated stores are redirected and short sparse markers are expanded to logical copies. |
| [Sparse kernel expansion](SirSparsePlan.lean) | Expand sparse markers before executing a kernel. Prove the access counts and eligibility of independent edits are unchanged and the expansion commutes with the pass. |
| [Sparse ownership across optimization](SirSparseOwner.lean) | Derive the exact change in the source interpreter's sparse initialization when editing one object, using only staged addresses and the original pair guards. |
| [Mixed lane scheduling](SirSparseSchedule.lean) | Compare both kernels with the same entry semantics. Include the intervening evaluation and application lanes, arbitrary branches and early termination. |
| [Mixed sparse and dense publication](SirSparseMixed.lean) | Compare complete traces on an arbitrary list of requests using identical sparse entry and full-flush semantics on both sides of the parallel publication pass. |
| [Working and sparse storage](SirSparseKinds.lean) | Determine both publication modes by whether each staged address occurs, instead of asking the caller to reproduce the trial flags. |
| [Reused sparse scratch storage](SirSparseReuse.lean) | Relate the two invocations of an unmodified sparse object after other edits, including writes from more than one evaluation. |
| [Complete parallel publication traces](SirSparseProgram.lean) | Derive the chosen addresses and compare all stable state, failure and observation traces with scratch reused across events. |
| [Packed scatter access bounds](SirScatterBounds.lean) | Relate the checked dynamic and static lane accesses to their byte footprints, including unaligned tails and overflow. |
| [Scatter rewrite decisions and arithmetic](SirScatterIndex.lean) | Derive each selector test and the scalar or element index from the recovered keys. Account for modular arithmetic and both directions of the bias. |
| [Packed scatter store effects](SirScatterStore.lean) | Compare the MSB-first concat of per-lane muxes to a base copy followed by the selected update, with arbitrary payload and mask bits and repeated destinations. |
| [Exact keys and shift amounts](SirExactValue.lean) | Check the iterative cache evaluator over typed SIR. Prove that a known payload denotes the complete, mask-free register value, including shared dependencies. |
| [Scatter equality and selector matching](SirScatterSelector.lean) | Follow one-bit aliases, exact constants, zero-padded selectors, whole slices and unsigned widening. Derive the source equality on the canonical key. |
| [Scatter base slices and gated lanes](SirScatterSlice.lean) | Track the source bit interval through casts, slices, shifts and masks. Recover each lane mux under the pass's clear selector, gate and base conditions. |
| [Packed scatter plan recognition](SirScatterPlan.lean) | Derive the destination group and the order of every source lane from the static stores, matched concat and selector checks. |
| [Packed scatter branch and suffix blocks](SirScatterBlocks.lean) | Check the fresh block numbers, dynamic and peeled branches, jumps, and fall-through splice, including the empty and singleton key domains. |
| [Observable behavior of scatter replacement](SirScatterPass.lean) | Lift a successful replacement through the original prefix, continuation, arbitrary CFG visits and the complete request trace. Private operands in the generated head are inlined. |
| [Scatter cleanup](SirScatterPrune.lean) | Trace both branch argument lists and every effect operand through the local mark and sweep. Check the register map, SSA validity and all request traces. |
| [Scatter operations](SirScatterOperations.lean) | Reify the base, element and scalar stores and selector tests as SIR with explicit operands. Relate their execution to the recovered update on every frame. |
| [Scatter block graph](SirScatterCfg.lean) | Connect the generated branch chain and the straight-line alternative to ordinary finite SIR blocks, including the private flag registers, original transfers, and suffix failures. |
| [Scatter dependencies](SirScatterInputs.lean) | Follow all recovered operands back through the typed expression graph. Show they are existing data dependencies of the original packed value, including alias and mask chains. |
| [Scatter termination](SirScatterMeasure.lean) | Count every source occurrence, including edge arguments. Each successful rewrite removes a distinct wide source, while the only additional visible operands are private one-bit tests. |
| [Scatter SSA](SirScatterSSA.lean) | Prove reachability, unique definitions and use dominance after introducing the decision chain or splicing an unconditional store. Account for definitions moved to the suffix. |
| [Packed scatter pass](SirScatterDriver.lean) | Scan all block and instruction locations, pick maximal benefit with the recovered tie break and iterate with cleanup to a fixed point. Prove totality and equality of all input traces given a faithful typed layout, clear-plane facts and the private register allocation. |
| [Packed scatter exercises](SirScatterExamples.lean) | Run discovery from typed SIR through the CFG rewrite and cleanup and check which store groups remain. Exercise the four-state and unprofitable bypasses on the same program. |
| [Parallel observe pass selection](SirLateLanes.lean) | Read the late observe loop and the two independent call checks from Rust. Verify the sequence for every option set and preserve parallel invocation order, block watermarks and empty input behavior. |
| [SIR pass call eligibility](SirPassCalls.lean) | Resolve the call capabilities of all 28 Rust pass types and the two execution guards. Prove selection for normal, function and late pipelines even with arbitrary call detection. |
| [Sequential observe pass selection](SirLateUpdates.lean) | Capture the initial watermark before identity-store bypass. Verify the stage order and the branch/repair/compression group against the parallel loop for every option set. Keep alias decisions separate. |
| [Late SIR pipeline](SirLatePipeline.lean) | Connect scatter discovery and cleanup, typed phi compression, control, GVN and structured local edits to both schedules. Cover arbitrary requests from the post-alias program. The analysis policies still choose branchification and placement edits. |
| [Physical alias resolution](SirStateAlias.lean) | An alias walk terminates and yields the original offset of the final key independent of enumeration order. Cyclic paths retain their own homes. |

IEEE 1800-2023 §§4.6, 4.9.4 and 10.4.2 require sampling the right-hand side and the target before performing a nonblocking update. A sparse next-state object represents the previously stable contents with each staged write applied in execution order. Publication is untriggered and covers the whole object. This model assumes an event batch with no intervening writer of its stable objects.


### Physical homes for SIR aliases

[SirStateAlias.lean](SirStateAlias.lean) proves the result of
`apply_state_aliases` on any finite map of accepted edges. The reference
follows edges to an original home. A path with no such home keeps its own
offset. Every walk terminates, including paths into cycles. The result is
independent of key order. If original homes are distinct, two different
objects can share an offset only at a common terminal object.

The proof starts after the representation and FF checks. It covers the
stable offsets before sensed signals are inserted. It assumes the usual
map and vector operations and successful allocation.

### Connection to the Rust implementation

[check.py](check.py) runs `cargo rustc --locked --lib` on the SIR, design,
SIR optimizer, state layout and native backend crates with the dev profile
and default features. The emitted rustc MIR describes the **Rust optimizer**. Celox MIR
is the target-specific program that this optimizer transforms.

[typed_rules.py](typed_rules.py) matches selected basic blocks, operands,
successors and return values in this compiler output. The initial rules
cover immediate identities on both architectures, x86 selects with equal
inputs, the equal-arm SIR Mux rule and the final guards in the field and
XOR rewrites. The path reader checks shared bindings across branches.
[project_rules.py](project_rules.py) emits Lean definitions and proof
obligations. A separate reader starts from the Rust source and must produce
byte-for-byte identical Lean. `Projected.lean` is generated in a fresh
directory under `work/` with all other temporary proof inputs and outputs.

The runner checks imports before their users. It compares every requested
axiom report with the registry in `check.py` and permits only `propext`,
`Classical.choice` and `Quot.sound`. Each negative test changes an isolated
source copy and the corresponding typed dump in memory. Both readers must
still agree. Lean must reject the named theorem with a proof failure.
A parse error, timeout, unchanged output or failure of another theorem
fails the test. Run the reader tests with
`python3 -B -m unittest discover -s conformance/optimizer`.

### Trusted boundary

Both readers and rustc are trusted. The printed MIR format, closure names
and debug bindings depend on the pinned compiler. Review matching changes
against fresh compiler output. The correspondence checks the selected
fragments on normal returns. It assumes control reaches them with the
indicated operands. A pass proof in Lean also needs its modeled traversal,
state, layout and effects to agree with the actual caller. The executable
Rust optimizer as a whole has no end-to-end refinement proof here.

Each theorem applies only to its stated input language.
In particular, valid addresses, representable widths and matching effect
summaries are required where assumed in the model. The Z3 tests below
exercise the Rust implementation on selected programs.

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
