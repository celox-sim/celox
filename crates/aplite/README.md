# Aplite

A bounded, in-process constraint solver for quantifier-free Boolean, bit-vector
and finite-observation array expressions, providing bit blasting, CDCL search,
decomposition, model replay and memory-expression normalization.

```rust
use aplite::{Env, Limits, SearchHint, Sort, Verdict, bv, eq, solve_with_hint, var};

let x = var("x".into(), Sort::Bv(8));
let formula = eq(x.clone(), bv(8, 7));
let context = Env::from([("x".to_owned(), x)]);
let result = solve_with_hint(&formula, &context, Limits::default(), SearchHint::Sat);
assert_eq!(result.verdict, Verdict::Sat);
assert!(result.original_formula_validated);
assert_eq!(result.assignments["x"], aplite::Scalar::Bv { width: 8, value: 7 });
```

`SearchHint` chooses search order; it is not an assumption. Unsupported terms,
invalid inputs detected by the solver, and exhausted budgets yield `Unknown`,
which must not be treated as `Unsat`. SAT assignments are evaluated against the
original query and requested context. UNSAT trusts the Rust implementation;
there is no independently checked UNSAT certificate. The expression constructors
are a low-level IR, not a SystemVerilog parser or a complete typed input validator.
The scalar backend uses words up to 64 bits; callers may encode wider values in
chunks.

## Seeded hybrid search

`solve_seeded` searches for a scalar witness or decides feasibility. After
validating the entire input, Aplite tries to build a model directly from
signed and unsigned intervals, bit masks, packed selects, and exclusions.
It chooses alternatives for membership predicates and can derive values
from equalities, including wrapping sums, differences, XOR and multiplication
by an odd constant. It checks each candidate against the original formula
and evaluates every requested context expression.

If construction misses, the original query goes to bit blasting and CDCL
with the original seed. Only CDCL can return `Unsat`. Both stages share a
work and time budget. Variable limits cover the input bits and the reserved
true literal during construction. No other CNF space is needed for a direct
hit. Unsupported inputs and exhausted budgets yield `Unknown`. Arrays
remain available through `solve` and `solve_with_hint`.

`Outcome::search_strategy` reports `WordSearch` for a direct hit and
`SingleSearch` for CDCL. `stats.probe_work` is included in `stats.work`.
Use `solve_seeded_cdcl` to run the seeded CDCL search alone. The same input
and seed reproduce a search within a solver version given sufficient
budgets. Upgrading the solver can change the sequence of valid models.

The seeded search order can bias the returned witness. Use
[`UniformSampler`](#exact-uniform-sampling) to draw a legal combination.
SystemVerilog can use the seeded search for feasibility checks such as
deciding whether to keep a soft constraint. Timing this search alone
does not measure the cost of a SystemVerilog randomization call.

The crate has no dependency on Celox, Z3, or an external executable.

```rust
use aplite::{Env, Limits, Sort, Verdict, boolv, solve_seeded, var};
let context = Env::from([("data".into(), var("data".into(), Sort::Bv(32)))]);
let result = solve_seeded(&boolv(true), &context, Limits::default(), 42);
assert_eq!(result.verdict, Verdict::Sat);
assert!(result.original_formula_validated);
```

### Measuring constrained random generation

Run the paired benchmark from the workspace root. Use a substring to
select cases and `--samples=N` to change the number of seeds (default 64).

```sh
cargo bench --locked -p aplite --bench constrained_random
cargo bench --locked -p aplite --bench constrained_random -- packet --samples=128
```

The corpus in `benches/constrained_random.rs` contains scalar adaptations
of existing regressions and synthetic problems. It retains the heap's
one-bit truth conversion in the SV predicates. The benchmark builds terms
once, then times independent solves including validation, search and replay.
It excludes parsing, object traversal and writeback. Both solvers see the
same seeds starting at zero, with alternating execution order.

| Cases | Origin in the Celox workspace |
| --- | --- |
| `packet`, `packet_impossible`, `array_size`, `region` | `crates/celox-test-suite/src/sv/cases/class.vtest` cases `constrained_randomize_scalar`, `constrained_randomize_rand_arrays` and `constrained_randomize_foreach` |
| `foreach_32`, `packed_selects`, `shift_8` | Scaled or isolated constraints from `constraint_inside_array_sets`, `randomize_four_state_properties` and `constrained_randomize_shifts` in the same file |
| `enum_1024`, `randc_exclusions` | `large_domains_stay_within_the_solver_depth` and `wide_cycles_related_to_other_variables_take_every_value_once` in `crates/celox-heap/src/randomization.rs` |
| `free_32`, `permutation_16`, `aligned_64`, `checksum_32`, `product_32`, `inverse_32`, `conflicting_bits` | Synthetic unconstrained, distinct, bitwise and modular arithmetic workloads |

CSV output gives mean, median and p95 latency in nanoseconds, mean work,
word-level hits and distinct projected models. Each case checks its expected
verdict and requires validated SAT results. Unexpected `Unknown` fails the
run. Compare fallback costs on the impossible and shift cases alongside the
direct hits. Distinct counts help spot lost variation but do not measure
uniformity.

## Exact uniform sampling

Use `UniformSampler` when every legal tuple of the selected variables must
be equally likely. The projection contains distinct scalar variables.
Its keys label `Outcome::context_values`. Other variables are existentially
quantified. The full witness in `assignments` is replayed against the original
formula, but only the projected tuple has a uniform distribution.

For example, if a gate implies that 32-bit data must be zero, there are
2^32 + 1 legal pairs. Selecting both variables gives the gate value true
probability 1/(2^32 + 1). Selecting just the gate gives it probability 1/2.
This is the distinction illustrated by IEEE 1800-2023 §18.5.9, Variable
ordering. The sampler has no implicit variable ordering policy or weights.

```rust
use aplite::{Env, Limits, Sort, UniformSampler, Verdict, bv, eq, node, var};

let gate = var("gate".into(), Sort::Bool);
let data = var("data".into(), Sort::Bv(32));
let formula = node(Sort::Bool, "=>", vec![gate.clone(), eq(data.clone(), bv(32, 0))]);
let both = Env::from([("gate".into(), gate.clone()), ("data".into(), data)]);
let sampler = UniformSampler::new(&formula, &both, Limits::default()).unwrap();
assert_eq!(sampler.count(), &((1u64 << 32) + 1).into());

// Supply independent uniform u64 words in production. This fixed stream
// exercises rejection of a rank outside the legal range, then rank 7.
let mut words = [u64::MAX, 7].into_iter();
let result = sampler.sample_with(|| words.next().unwrap());
assert_eq!(result.verdict, Verdict::Sat);
assert_eq!(result.context_values, sampler.model_at(&7u64.into()).unwrap().context_values);

let projected = Env::from([("control".into(), gate)]);
let gate_only = UniformSampler::new(&formula, &projected, Limits::default()).unwrap();
assert_eq!(gate_only.count(), &2u8.into());
```

For a total equation such as `c == a * b` over projected words, each
pair of operands gives exactly one result. The sampler finds acyclic
definitions in mandatory conjuncts and ranks the remaining variables.
A predicate such as `c & 1 == 1` observes the necessary product bits.
An independent address constraint needs no product bits. Each draw
reconstructs dependent words in dependency order before source replay.
Cyclic equations, additional restrictions on an output and projected
outputs with hidden operands remain constraints on the ranked relation.

For Boolean circuits encoded as clauses, the sampler also recognizes
equivalences and two-input gates. For example, `a || b || c` together
with `!a || !b` and `!a || !c` implies `a == !(b || c)`. It retains the
clauses and can reconstruct hidden gate outputs from hidden inputs.
A projected output is eliminated only when projected operands uniquely
determine it.

A single linear equality or a linear expression compared with a constant
can use a decision diagram built directly from carries. For example,
`3 * a + 5 * b <= 1000` starts at the low bits of both inputs. At each
bit position the sampler keeps the carry and the comparison so far.
A more significant difference decides the order. Tuples with the same
state share the remaining decisions. The calculation preserves the
expression width, including wraparound, signed comparisons and direct
sign or zero extension of input words. The direct path handles up to
128 input bits and small integer coefficients. Other expressions can
use the general circuit path.

For a sum of distinct words with independent interval bounds, the sampler
accepts a fixed result or an interval of results. Each bound may be signed
or unsigned, using one ordering per expression. After subtracting each
slot's minimum, the accepted totals form a repeating interval modulo
the word width. The hidden slots cover a contiguous range of offsets.
Each visible tuple counts once if any hidden offset reaches the interval,
even across several wraps. A draw uses binary search in cumulative suffix
counts and assigns the smallest required hidden offset greedily.

The table uses one row per projected word. The sampler measures offsets
from the minima or from the maxima, whichever gives a smaller largest
feasible visible total. Table entries share the `max_terms` budget with
decision diagram nodes. Oversized tables and unsupported predicates can
use the general path.

For an isolated fixed-width equation `x * y == k` with distinct word
variables and a constant target, the sampler groups nonzero factors by
their number of trailing zero bits. Dividing out that power of two leaves
an odd factor with a modular inverse. The zero factor has its own block
when the target is zero. Projecting one factor counts each feasible
value once, even when it has many partners.

When a general formula contains a variable-by-variable `bvmul` and one
operand depends only on a projected bit-vector variable restricted to at
most 16 values, Aplite can cofactor that variable, fold constant
products and shifts in each branch, and sum the disjoint branch counts.

For pure partial-order constraints (`<` / `<=`, signed or unsigned) over
up to 64 projected words sharing an effective interval `[lo, hi]`, Aplite
decomposes valid assignments into ordered tie-class partitions over the
order-ideal lattice paired with strictly increasing `k`-subsets of
`[lo, hi]`, unranking wide chains and grids directly without building a
decision diagram.

Before building a bit-blasted arithmetic decision diagram, Aplite
propagates exact unsigned intervals through mandatory top-level
conjuncts (comparisons, non-wrapping sums/products, and shifts) to fix
guaranteed-constant high bits, and clusters bit-vector inputs by
word-level atomic predicates so coupled limbs stay adjacent regardless
of variable names.

The sampler partitions independent conjuncts using all source variables,
including hidden ones. For up to 256 components it can choose a different
representation for each and multiply their counts. Each global rank then
has one mixed-radix digit per component. For example, a permutation can
use ranking without replacement even when a separate arithmetic constraint
needs a decision diagram. Larger partitions use the joint plan to bound
the number of divisions per draw.

For pairwise distinct words, a shared unsigned upper bound (`<` or `<=`)
limits the pool of values. For example, eight distinct 32-bit page IDs
below 1024 have 1024 × 1023 × … × 1017 possible tuples. Each word can
also exclude individual constants. For nested domains, the sampler starts
with the smallest domain and releases newly allowed values at each step.
All prior choices remain in the larger domain, so the number of remaining
choices is independent of the values already selected.

When the domains overlap arbitrarily, Aplite can count matchings for
words of the same width up to four bits. Each word may have its own
restrictions, such as avoiding its own port number or selecting an even
port. The set of already used values determines how many assignments
remain. A table indexed by this set takes up to 65,536 entries.
Projected words are assigned first. Each prefix counts once if the
remaining hidden words can be assigned at all.

A projected one-bit selector can choose between two sets of constraints.
For example, the active branch may require a matching and the idle
branch may fix each word independently. The two rank ranges are disjoint
because the selector is visible. If the selector is hidden, the general
solver handles any overlap between the branches.

For unsigned addresses in a bounded window, Aplite can sample an offset
and reconstruct the absolute address before checking the original
constraints. For example, a 64-bit base at most `0xffff_ffff_0000_0000`
leaves room for any 32-bit offset. Aplite checks that the address is at
least the base and that their difference fits in the window. A fixed base
or a projected base makes the change reversible for a projected address.
With a hidden base, the same absolute address can have several offsets,
so Aplite keeps a projected address in its original form. Constraints
on low address bits carry over when the base is sufficiently aligned.

For a conjunction of slice equalities, bitwise XORs and complements
over at most 128 input bits, Aplite can eliminate binary equations
directly. A byte swap, for example, leaves one free bit for each pair
of corresponding input and output bits. An extra requirement that the
two words have different XOR parities contradicts those equations.
Hidden columns pivot first, so the remaining free projected bits
identify distinct tuples.

For a fixed total and pairwise upper bounds, each field must occur
in the same positive number of pairs. For example, 32 unsigned
16-bit queue credits in a ring with each adjacent sum at most 65,535
can total at most 1,048,560. At that total every pair is full, so
choosing the first credit fixes the other 31 and gives exactly 65,536
solutions. Aplite checks each connected group for consistency and
counts its allowed starting values. This method requires zero-extended
sums wide enough to rule out wraparound. If the total leaves slack,
Aplite falls back to its other solvers.

For binary matrices up to 8×8, each row and column can have its own
required sum. The sums must be wide enough to avoid overflow. Aplite
checks that the row and column totals agree, then counts possible next
rows using the remaining column quotas. Permuting columns preserves the
number of completions, so the count table can share entries. Decoding a
rank keeps the original column labels. The projection may contain whole
rows or whole columns. Other projections use the general path.

For large Boolean clause sets with unit clauses, Aplite can probe both
values of an input before partitioning. If one choice causes a conflict,
the other is mandatory. If both choices imply the same value for a second
bit, that bit is fixed. Opposite implications identify equal or inverted
bits. A projected representative takes priority over hidden variables.
The sampler restores removed bits before checking the original formula.

For general Boolean CNF components, Aplite runs an exact preprocessing,
decomposition and Decision-DNNF compilation pipeline before falling back
to legacy clause search or full decision diagrams:

- **Exact preprocessing and support minimization**: unit propagation,
  SCC equivalence reduction, subsumption and self-subsuming resolution,
  deterministic gate extraction, and sound hidden-variable elimination
  with deterministic undo reconstruction; independent support
  minimization drops projected variables uniquely determined by the
  remaining projection.
- **Total-circuit complement compilation**: for projected circuits where
  most or all visible inputs extend to a witness, Aplite checks
  gate-defined tautologies, swap-complement circuits and inclusion-exclusion
  within a bounded trial budget.
- **Treewidth decomposition and CDCL Decision-DNNF compilation**:
  min-degree / min-fill elimination orders guide bottom-up separator or
  local treewidth tables (including shared-OR factoring for wide clauses)
  and a component-caching CDCL Decision-DNNF compiler with VSADS,
  1-step lookahead, UNSAT-cached SAT probing, and exact rank decoding.
- **Specialized exact component solvers**: pure 2-SAT contraction and
  treewidth DP, monotone 2/3-CNF counting, clause-cut OR-convolution /
  antichain DP, twin-clause quotient DP, a `u128`-bitset solver for
  under-constrained and sparse projected small CNFs, and a high-treewidth
  all-decision `u128`-bitset DPLL + SWAR treewidth-DP engine with
  bijective top-down unranking.

For smaller components or when earlier passes are inconclusive, Aplite
also retains its legacy `#DPLL` counter (up to 1,024 inputs per
component). Unit propagation fixes forced values. If the remaining
clauses separate, their counts multiply. A cache indexed by the complete
residual clauses reuses the same subproblem across different decisions.
Each free projected bit doubles the count. A branch on a projected bit
adds the two counts. Once only hidden variables remain, one satisfying
completion suffices.

Before branching, bounded resolution can eliminate hidden bits and record
how to reconstruct a witness. For a projected bit, Aplite first tries to
prove that the other projected bits determine its value. If both values
were possible, deleting both signs of that bit from its incident clauses
on the projection would leave a satisfiable formula. A propagation
conflict proves uniqueness. Inconclusive checks retain the bit.
A literal with only one polarity can also be satisfied directly during
search when its variable is hidden.

A fully visible subproblem with up to 12 bits can use a truth table.
A 64-bit word tests all assignments to six bits. The remaining bits pick
the word. Counting set bits gives the number of tuples, and selecting the
set bit at a given rank recovers the assignment.

For a large projection, Aplite can prove that every visible pattern has a
witness by removing blocked clauses. A hidden literal blocks a clause when
resolving it with any clause containing the opposite literal always gives
a tautology. If all clauses disappear, the visible bits are free. A draw
restores clauses in reverse order, flipping the blocking bit whenever a
clause is false. The tautology check protects every clause already restored.
An incomplete elimination supplies no count.

These two Rust implementations adapt
[Ganak's word tables](https://github.com/meelgroup/ganak/blob/52dee44282b25a52a740639cab8c0f48c8acc5ca/src/frontier_tables.hpp)
and [blocked clause checks](https://github.com/meelgroup/ganak/blob/52dee44282b25a52a740639cab8c0f48c8acc5ca/src/bce.cpp).
The [MIT notices](LICENSE-GANAK) ship with the crate. Both paths run in
process without a C++ dependency.

When every block of clauses encodes a parity equation, Gaussian elimination
replaces branching. Each block must exclude every assignment of one parity
and no assignment of the other. Eliminating hidden columns first leaves
one rank bit per free projected column. Back substitution gives a complete
witness with every free hidden bit set to zero.

Aplite can tabulate counts on separators when all remaining variables
in a connected formula are projected and there are at most 127 of them.
Binary clauses are always eligible. If any clause is longer, the formula
must have at most twice as many clauses as variables and no clause may
exceed 26 literals. For example, resolving a hidden variable between two
three-literal clauses can leave a four-literal clause on visible variables.
Each clause connects all its variables to each other.

The initial order removes the variable that requires the fewest new edges
between its remaining neighbours. Those neighbours form its separator.
For expensive problems with longer clauses, a bounded search moves
variables in the order to reduce the number of table entries. This search is
deterministic and consumes no random bits from the sampler.

The first variable removed from a clause checks that clause. Each table
entry sums the two pivot choices, multiplying independent subtree counts
within a choice. Twice the product of the child maxima bounds every
entry, so the table can use the smallest sufficient unsigned type from
8 to 128 bits. After the parent scans a large child table, the compiler
can release it if all of its own children remain resident. A draw then
reconstructs only the required row with one level of lookups.

Decoding reverses the sums and products. Separators wider
than 25 bits or tables that exceed the storage budget fall back to ordinary
branching within the remaining limits.

For a fully projected CNF with more than 127 inputs or clauses with more
than three literals, Aplite can instead assign bit positions locally
within each table. A minimum-degree elimination order keeps at most
18 neighbours per pivot on this path. Subtree counts can exceed 128
bits even for narrow tables, so each entry uses an arbitrary-precision
integer. This method and the parity method support up to 2,048 inputs.
Recursive clause search supports up to 1,024.

For Boolean components with 256 to 2,048 inputs and at most 64 projected
bits, the clause compiler can enumerate up to 256 tuples. Each private SAT
blocker excludes a whole projected tuple. A rank selects its saved full
witness. If a further tuple exists or the search stops early, Aplite
discards the list and never samples a partial enumeration.

The compiler uses one, two, eight or sixteen 128-bit words per polarity. It bounds
the live and cached clause buffers separately, charges stored assignments
against the count-word budget and caps recursive decisions and splits at
depth 128. An attempt spends at most a quarter of the remaining work budget,
subject to the same deadline.
Larger components, other expressions and unsuccessful attempts can use
the decision diagram within the remaining limits.

For a Boolean CNF component with hidden and projected inputs (up to
2,048 bits total), Aplite first tries **bucket elimination**. It groups
clauses mentioning a hidden bit and existentially quantifies that bit
in their decision diagram. Each step picks the smallest union of current
variable sets. An index maps each hidden bit to the factors that use it,
so only bits affected by a changed factor need a new score. To keep
related projected bits close in the diagram, clauses with up to four
projected bits suggest neighbors. Wider clauses still participate in
elimination. The union of the low and high branches accepts an input
once even when both branches work. Only the final projected diagram
receives counts. Decoding visits the saved relations in reverse order
to choose one compatible value for each hidden bit.

When a large projection drives a circuit of hidden gates, Aplite can
also propagate values from the projected inputs. For each hidden bit
it computes which inputs allow false and which allow true. Disjoint
sets determine the bit, and their union excludes inputs with no legal
value. Between rounds, the solver can swap adjacent variables to reduce
the number of decision nodes. If any constraints remain unresolved,
it discards the partial result. Both methods share a trial budget of
half the remaining work and the common deadline.

The general path builds a reduced ordered binary decision diagram from the
bit-blasted circuit. It groups independent operands and reclaims
intermediate nodes after their last use. If the node or cache limit is reached
on a circuit with 16 to 256 input bits and a node budget of at least 8,192,
Aplite retries within the remaining work and time. As the live diagram
grows it moves bits through adjacent levels and keeps the smallest order
found during each sweep. For example, a mask applied to a reversed bus couples
bits at opposite ends of the two words. Keeping each group together
reduces the number of partial decisions the diagram must remember.

Eliminating a hidden decision takes the union of its
two branches, so overlapping witnesses count once. Each remaining decision
splits the projected tuples into disjoint low and high sets. Each skipped
free bit doubles their count. Arbitrary-precision counts assign exactly one
rank to each tuple. `model_at` exposes that bijection for testing.

Each draw with replacement uses enough random bits for a rank, rejecting
out-of-range ranks. Given independent uniform input words, every accepted
rank has exactly the same probability, including after retries. A short
seeded pseudorandom stream alone cannot guarantee those entropy assumptions.
Empty sets yield `Unsat`, singletons need no randomness, and 128 consecutive
rejections yield `Unknown` with no sample. There is no fallback to
`solve_seeded` or the approximate batch sampler.

Reuse the sampler while the formula and projection stay fixed. Decision
diagrams can require exponential space. Preparation charges the input and
circuit to `Limits`, bounds resident diagram nodes by `max_terms` and
caps the operation cache and count storage (in 64-bit words) individually
by `max_clauses`. On exhaustion, construction returns an error before any
draw. Draws are bounded by the prepared structures and the retry limit.
No wall-clock cutoff discards slower ranks. The caller supplies the random
words and controls the time spent producing them.

The exact benchmark checks known counts and reports setup cost separately
from per-draw latency. It covers the entire paired corpus plus both gate
projections, ranging from zero to 2^1024 legal tuples.

```sh
cargo bench --locked -p aplite --bench constrained_random -- --uniform --samples=256
```

### Coverage survey

Use `--survey` to run 64 counted cases offline, including 18
controls. The first command compares cold CDCL and hybrid searches.
The second measures exact sampling. A substring filters either mode.

```sh
cargo bench --locked -p aplite --bench constrained_random -- --survey --samples=8
cargo bench --locked -p aplite --bench constrained_random -- --survey --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --survey --uniform sv_tl
```

| Cases | Workload |
| --- | --- |
| `zen_` (13) | Nine DIMACS instances from [Heradio and Fernandez-Amoros](https://doi.org/10.5281/zenodo.4514919), including bit-blasted constraints, configurable systems and circuits. Four circuits also run with just the declared input support projected (`_inputs`). |
| `sv_tl_` (3) | [OpenTitan TL-UL](https://github.com/lowRISC/opentitan/blob/b40178a90b2d36a46e62ee21d3e4729b7ee06b67/hw/dv/sv/tl_agent/tl_seq_item.sv) request opcode, size, 32-bit address, alignment, active lanes, contiguous mask and full-write rule. Also the opcode/size projection and a separate valid length/delay case. |
| `sv_riscv_` (10) | [RISC-V DV](https://github.com/chipsalliance/riscv-dv/blob/f557b89ed6881a20515481a2585e9d004cd9642b/src/riscv_instr_gen_config.sv) register exclusions with free or fixed stack pointer, four distinct GPRs with x0 through x7 reserved, and instruction budgets for 4, 8 and 16 programs. The 16-program cases include an infeasible total and a projection onto two counts. |
| `budget_` (4) | Eight capped fields totaling 60, the projection onto six fields, a signed translation and a four-bit wrapping sum. |
| `mul_`, `permutation_except_`, `mixed_`, `pigeonhole_`, `skew_` (16) | Dense and sparse 8/16/32-bit products, permutations with one exclusion, independent arithmetic, permutation and alignment constraints, an impossible packing, and unequal numbers of hidden completions. |

The scaled program budgets keep the minimum of ten instructions per
program. Distributing the remaining instructions gives a binomial count.
For a partial projection the hidden programs share one slack slot. The
capped cases use inclusion-exclusion to count sums of values in 0..=15.
The wrapping case has a unique last field for every seven-field prefix.

The SV cases model selected hard predicates in Aplite terms. They omit
unrelated fields, class state, distribution directives and UVM execution.
The research selection spans 14 to 205 Boolean variables. It is a compact
subset for local comparisons. The CNF fixtures are licensed separately
under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). See
`benches/survey/data/README.md` for attribution and count derivations.

Survey CSV records one row per case and solver. `expected_models` is the
reference projected count. Exact runs check the computed count and replay
every rank for projections of at most 256 models to check uniqueness
outside the timed region. `first_ns` includes preparation and the first
draw, or the first cold solve. Mean and percentiles cover completed calls
and exclude preparation. For UNSAT, a completed call returns the verdict.

Only survey mode records resource exhaustion as `status=limit` and moves
on. The row retains the number of completed calls, elapsed time of the
failed operation and its reason. A failed preparation also appears in
`preparation_ns`. Incorrect verdicts, invalid witnesses, wrong counts and
unexpected errors fail the run. Standard error summarizes completed cases
over all selected cases, including how many completed cases returned the
first result within 10, 100, 1000 and 10000 ms. These thresholds classify
measured latencies under default limits.

### SV transactions and instruction streams

Use `--sv-transactions` to measure 34 cases built from public verification
code. For example, a legal AXI burst can have many possible start addresses.
Sampling the control fields alone gives each legal combination one rank.
Sampling the entire burst gives it one rank per legal address.

```sh
cargo bench --locked -p aplite --bench constrained_random -- --sv-transactions --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --sv-transactions --samples=1
```

The [models](benches/survey/transactions.rs) encode hard constraints with
fixed parameters. Reference counts come from permutations, sums over legal
field ranges and direct counts of distinct tuples. The tests include two
contradictions. They omit UVM execution, `dist` weights and `solve before`
ordering. Timings cover the solver only.

| Filter | Cases | Source and configuration |
| --- | ---: | --- |
| `sv_dma` | 10 | [OpenTitan DMA](https://github.com/lowRISC/opentitan/blob/b40178a90b2d36a46e62ee21d3e4729b7ee06b67/hw/ip/dma/dv/env/dma_seq_item.sv#L142-L331) multi-chunk copies across a 4 KiB window, between local addresses or between SoC windows with fixed or random bases |
| `sv_spi` | 4 | [OpenTitan SPI](https://github.com/lowRISC/opentitan/blob/b40178a90b2d36a46e62ee21d3e4729b7ee06b67/hw/dv/sv/spi_agent/spi_item.sv) ordinary, SCK-only and CSB-only transfers, dummy counters from 1 to 1000, lane counts 0, 1, 2 or 4 and single-lane writes |
| `sv_i2c` | 4 | [OpenTitan I²C](https://github.com/lowRISC/opentitan/blob/b40178a90b2d36a46e62ee21d3e4729b7ee06b67/hw/dv/sv/i2c_agent/i2c_item.sv) first byte in 0–127 and complementary stop and continue flags on reads |
| `sv_jtag` | 4 | [OpenTitan JTAG](https://github.com/lowRISC/opentitan/blob/b40178a90b2d36a46e62ee21d3e4729b7ee06b67/hw/dv/sv/jtag_agent/jtag_item.sv) IR and DR lengths capped at 5 and 32 with at least one nonzero, up to 40 DR pauses and a length-dependent pause position |
| `sv_riscv_pages` | 4 | [RISC-V DV load/store](https://github.com/chipsalliance/riscv-dv/blob/f557b89ed6881a20515481a2585e9d004cd9642b/src/riscv_load_store_instr_lib.sv) 2–8 streams with distinct or shared page IDs, 4–1024 pages and distinct base registers outside x0–x7 |
| `sv_riscv_jump` | 2 | [RISC-V DV jumps](https://github.com/chipsalliance/riscv-dv/blob/f557b89ed6881a20515481a2585e9d004cd9642b/src/riscv_directed_instr_lib.sv) signed offsets from −1023 to 1023 or zero for the compressed case, 5–10 mixed instructions and registers outside x0–x3 |
| `sv_axi` | 6 | [PULP AXI](https://github.com/pulp-platform/axi/blob/5210dd43453c63c596d5bad32c4e751dec1396e3/src/axi_test.sv) joint constraints on WRAP, LEN, SIZE and an unaligned start within a 64-byte or 4 KiB region on a 64-bit bus |

The [DMA queries](benches/survey/transactions/dma.rs) use 4-byte transfers,
a total length of at most 1,024 bytes and a smaller nonzero chunk length
divisible by four. A wrapping source needs room for one chunk. For
copies within the same address space the start positions must differ
by more than the total length plus 16 bytes. In the SoC cases the check
uses each address relative to its own 4 GiB window. The `_sizes` queries
count only (total, chunk) pairs. Each of the 130,560 pairs has at least
one legal placement.

### Adversarial SV constraints

Use `--sv-adversarial` to compare finding a single assignment, proving
infeasibility and sampling distinct tuples. These 33 synthetic cases have
[SystemVerilog classes](benches/survey/adversarial.sv) and equivalent
[solver inputs](benches/survey/adversarial.rs). The benchmark runs the
solver directly. The enable, first-row and masked-output projections are Aplite
queries. Calling SV `randomize()` on the whole object varies all fields.

```sh
cargo bench --locked -p aplite --bench constrained_random -- --sv-adversarial --samples=1
cargo bench --locked -p aplite --bench constrained_random -- --sv-adversarial --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --sv-adversarial --uniform --large-count --samples=32 sv_grants_over_8
```

| Filter | Sizes | What makes the constraint difficult |
| --- | --- | --- |
| `sv_crossbar` | 4, 8, 16 ports | An active route is a permutation with no fixed points. Idle permits only the identity. Compare active routes, the joint tuple and the enable bit alone. |
| `sv_banks` | 4, 8, 16 ports | All destinations must be distinct. Restricting half the ports to even destinations gives two independent permutations. Restricting one more port makes the assignment impossible. |
| `sv_grants` | 4×4, 6×6, 8×8 | Each row and column must be half full. Increasing only the last column quota by one contradicts the sum of the row quotas. |
| `sv_swap` | 64 bits | Eight slice equalities reverse byte order. Requiring different XOR parities is impossible. |
| `sv_ring` | 32 queues of 16 bits | Each adjacent pair shares 65,535 credits. At the maximum total, every pair is full. One more credit makes the system inconsistent. |
| `sv_masked` | 32 bits | Each result bit ANDs a reversed data bit with a mask bit. Every result is possible, but different results have different numbers of witnesses. |
| `sv_weighted` | 8 queues of 12 bits | Queue costs run from 1 to 8. Compare a total of 65,000, a ceiling of 65,000 and a contradictory residue after tripling every cost. |

To run the 26 whole-object cases in a SystemVerilog simulator, see
[Comparing SystemVerilog constraint solvers](benches/survey/simulators.md).
The harness checks returned assignments and measures both first calls
and repeated draws.

For eight ports, `sv_crossbar_joint_8` has 14,833 active routes and
one idle route. Sampling the joint tuple uniformly gives idle probability
1/14,834. Projecting onto `enable` gives it probability 1/2. This suite
checks every rank for up to 16,384 tuples outside the timed region, so
it checks the idle route even if no random draw hits it.

The grant model counts each bit as a 32-bit integer. In SV the
`with (int'(item[i]))` cast sets the width of the column sum
(IEEE 1800-2023 §18.5.7.2, Array reduction iterative constraints).
The reference counts labeled matrices by tracking the remaining column
quotas after each row. Every legal first row extends to a solution by
alternating it with its complement. For an 8×8 matrix this gives 70
first rows and 116,963,796,250 complete matrices.

### Verald SV constraint patterns

Use `--sv-verald` to measure 34 counted cases adapted from
[Verald](https://github.com/taichi-ishitani/verald)'s constrained-random
patterns, with companion [SystemVerilog classes](benches/survey/verald.sv)
and [solver models](benches/survey/verald.rs). The suite spans scalar ranges,
monotone chains (`array_8`, `array_16`), 3×3 strict grids (`grid_5b`,
`grid_16b`), chunked 512-bit words (`wide_tied_512`, `wide_mask_4x512`),
bus/AXI4 4 KiB boundary arithmetic (`axi4_4kb_mul` vs `axi4_4kb_casesplit`),
relational division/remainder, nested `foreach` equalities, and projections
used by `solve before` stages.

```sh
cargo bench --locked -p aplite --bench constrained_random -- --sv-verald --samples=4
cargo bench --locked -p aplite --bench constrained_random -- --sv-verald --uniform --samples=8
```

### Aggregate constraints

The optional `--ranges` suite covers 24 synthetic SV-style workloads.
It varies the number of slots (4, 8, 12 or 16), the aggregate (a 32-bit
credit ceiling, a signed sum between −6 and 6, or a wrapping six-bit sum
between 8 and 12), and the projection (every slot or all but the last
two). The reference uses direct convolution of 16 choices per visible
slot and tests all reachable hidden totals for existence. This suite
is separate from the 64 default offline cases.

```sh
cargo bench --locked -p aplite --bench constrained_random -- --ranges --uniform --samples=32
```

### Veryl combinational loop guards

The 13 optional `--guards` cases model two-state conditions on dependency
edges. Veryl's [path conditions](https://github.com/veryl-lang/veryl/blob/98c998d5aea1dbca8e3df760b3a00d1728dcc91b/crates/analyzer/src/comb_loop_detect/ssa.rs#L202-L208)
keep choices of one branch together. Its
[complementary conditionals test](https://github.com/veryl-lang/veryl/blob/98c998d5aea1dbca8e3df760b3a00d1728dcc91b/crates/analyzer/src/tests/comb_loop_conservative_tests.rs#L471-L487)
documents a conservative warning for two separate statements guarded by
`sel` and `!sel`. These benchmarks construct Aplite terms directly. They
exercise the solver independently of Veryl's analyzer and Celox's scheduler.

| Question | Query whose unsatisfiability proves the claim |
| --- | --- |
| Do two predicates always agree? | `P != Q` |
| Can the then arm of P never coincide with the else arm of Q? | `P && !Q` |
| Can a candidate cycle never activate? | Conjunction of **all** edge guards |

For example, `a == b`, `b == c` and `a != c` are pairwise feasible but
jointly impossible. Share inputs only for reads of the same SSA value.
A write between two tests can make opposite guards compatible. A sound
analyzer must retain the candidate on `Unknown` or unsupported semantics
such as unmodeled X/Z values. A satisfying assignment shows guard overlap,
which alone cannot establish oscillation.

```sh
cargo bench --locked -p aplite --bench constrained_random -- --guards --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --guards --uniform --samples=32
```

Use `--guard-batches` to compare preparing a fresh query for each cycle
with reusing one `PreparedQuery`. Each round tries all 16 polarities of
four guards on the same 8-bit input in Gray code order. An exhaustive
8-bit oracle checks every verdict and the benchmark checks each witness.
Both runs solve the same predicates with the same seeds. The fresh run
includes preparation in each latency. The reused run reports one-time
preparation separately. Compare `total_ns` for the full cost of both.
The benchmark measures feasibility only. After UNSAT the solver keeps
the encoding and resets its search state.

```sh
cargo bench --locked -p aplite --bench constrained_random -- --guard-batches --samples=128
```

### SATLIB random 3-SAT

For a separate test of unstructured clauses, extract the
[SATLIB](https://www.cs.ubc.ca/~hoos/SATLIB/benchm.html) archives
`uf20-91.tar.gz`, `uf50-218.tar.gz` and `uuf50-218.tar.gz` into the
same directory, preserving the `UUF50.218.1000` subdirectory. Pass that
directory to select instances 1 through 50 of each series. The benchmark
reads local files only. Reference counts were cross-checked with Ganak
and SPUR. Omit `--uniform` to compare seeded witness searches.

```sh
cargo bench --locked -p aplite --bench constrained_random -- --satlib="$PWD/work/satlib" --uniform --samples=32
```

### Model Counting Competition

The [competition survey](benches/survey/competitions.md) covers 185
problems from 2020 through 2026, including 88 projected counts. All 185
problems match their reference counts and pass 32 checked uniform draws
at default limits. Download the archives for the year of interest and
run the matching suite. This example uses the two 2026 public TAR files
in `work/mc`.

```sh
python3 crates/aplite/benches/survey/prepare_mc.py work/mc --year 2026
cargo bench --locked -p aplite --bench constrained_random -- --mc2026="$PWD/work/mc" --uniform --samples=32

# Or extract and run every problem in an archive (unfiltered directory mode):
python3 crates/aplite/benches/survey/prepare_mc.py work/mc --year 2026 --all --output work/mc2026-all
cargo bench --locked -p aplite --bench constrained_random -- --cnf-dir="$PWD/work/mc2026-all" --uniform --samples=32
```

Each year has a `--mcYEAR=DIR` suite. For MC 2024, also run
`--mc2024-extra=DIR` and `--mc2024-wide=DIR` to cover all 61 cases.
The survey explains how to compare completion rates and preparation
time with Ganak and d4.

## Development and releases

Aplite is a member of the Celox Cargo workspace, sharing the lockfile, build
cache and lint configuration. Its explicit package version, changelog and
`aplite-vX.Y.Z` tags are independent of Celox's versions.

Run `cargo test --locked -p aplite` after changes. See [RELEASING.md](RELEASING.md)
for its independent release process.

## Reusable constraints and temporary assumptions

`PreparedQuery` validates and bit-blasts a fixed scalar formula, context and list
of Boolean predicates once. Each solve can assert either polarity of any of those
predicates. Their definitions are compiled, but unused predicates do not constrain
the answer. Successful searches reuse their SAT database and learned clauses.
UNSAT or interrupted searches discard mutable search state and retain the compiled
encoding, so failed assumptions cannot contaminate the next call.

```rust
use aplite::{Assumption, Env, Limits, PreparedQuery, Sort, Verdict, boolv, bv, eq, var};
let x = var("x".into(), Sort::Bv(32));
let context = Env::from([("x".into(), x.clone())]);
let predicates = [eq(x, bv(32, 7))];
let mut query = PreparedQuery::new(&boolv(true), &context, &predicates, Limits::default()).unwrap();
for value in [true, false] {
    let result = query.solve(&[Assumption { predicate: 0, value }], Limits::default(), 42);
    assert_eq!(result.verdict, Verdict::Sat);
    assert!(result.original_formula_validated);
}
```

Preparation and each solve have separate budgets; `preparation_work()` reports
the setup work and each outcome reports its solve work. Reproducibility includes
the query history because learning and search activity are retained. Unknown
includes invalid predicate indexes and exhausted budgets, and is not Unsat.
This API supplies reusable solving for future distribution policies; it does not
implement uniform sampling, variable ordering, or SystemVerilog `randomize()`.

## Bounded hash cells

`HashCells` prepares seed-selected affine XOR predicates over chosen scalar
variables. A query chooses a prefix of those predicates and their target bits;
shorter prefixes leave larger cells. The original formula and all predicates are
compiled once. The cell query uses one temporary SAT database and retains local
learning while it blocks already-seen projected assignments. It does not recompile
the formula for each model or retain blockers between cells.

```rust
use aplite::{CellStatus, Env, HashCells, Limits, Sort, boolv, var};
let projection = Env::from([("value".into(), var("x".into(), Sort::Bv(3)))]);
let cells = HashCells::new(&boolv(true), &projection, 2, 42, Limits::default()).unwrap();
let cell = cells.cell(&[true, false], 8, Limits::default());
assert_eq!(cell.status, CellStatus::Complete);
assert!(cell.models.iter().all(|model| model.contains_key("x")));
```

`Complete` certifies all models in that cell, including an empty cell. `TooLarge`
means the cell has more models than the caller's bound, and `Unknown` covers
invalid input or exhausted budgets. Neither exposes a truncated model list.
All searches and replay in one cell share one work/time budget. Hidden variables
are existential: multiple witnesses cannot duplicate a projected assignment.
Call `PreparedQuery::enumerate_cell` directly for custom partition predicates.

These operations are building blocks, **not a uniform sampler**. Uniformly picking
a cell and then uniformly picking one of its models generally biases results
when cells have different sizes. A sampling policy must control cell sizing and
acceptance separately. The exhaustive reservoir sampler remains a test-only reference.
Rows may be dependent or constant; hash construction preserves those cases.

## Approximate sample batches

`Sampler` connects count estimation, cell acceptance and model selection using
the two-stage policy of [UniGen2, algorithms 1 and 2](https://people.eecs.berkeley.edu/~sseshia/pubdir/tacas15.pdf).
It uses fixed kappa=0.638 (pivot 27, accepted cell sizes 11..63), estimates the
number of XOR rows, then tries that count and its two predecessors with fresh
hash families. An accepted cell yields 11 distinct randomly selected models.
A bounded initial probe handles at most 64 total models directly, returning one
random model per call; a larger space is never fully enumerated.

```rust
use aplite::{Env, Limits, Sampler, Sort, Verdict, boolv, var};
let projection = Env::from([("data".into(), var("data".into(), Sort::Bv(8)))]);
let mut sampler = Sampler::new(&boolv(true), &projection, 7, Limits::default()).unwrap();
let batch = sampler.sample_batch(Limits::default());
match batch.verdict {
    Verdict::Sat => assert!(!batch.models.is_empty()),
    Verdict::Unsat => panic!("this unconstrained query is satisfiable"),
    Verdict::Unknown => assert!(batch.models.is_empty()),
}
```

Preparation caches the formula/projection snapshot and estimated count parameters.
Each fresh hash family currently builds its own encoding; searches within its cell
reuse that encoding and local learned clauses. Gaussian elimination simplifies
XOR rows and transforms target bits together, preserving every original cell and
prefix. This avoids sending a dense redundant linear system directly to CDCL.

This is **approximate sampling**, not a claim of exact uniformity or independent
samples. The paper's ideal-randomness guarantees are not a certification of this
seeded, resource-bounded implementation. Its fixed tolerance is broad (epsilon
approximately 16.09); empirical frequency tests do not establish a tighter bound.
A failed estimate or an unsuccessful three-cell attempt is reported as an error
or `Unknown`, never a heuristic sample or an UNSAT verdict. A complete empty
initial probe is the only source of UNSAT. There is no automatic fallback.

One budget covers preparation and a separate budget covers each complete batch
request. Unknown returns no partial batch. Work after an unreported preparation
failure is conservatively charged to the remaining work limit. Changing state
variables or constraints requires a new sampler. Weighted distributions,
`solve before`, `randc`, and SystemVerilog frontend/runtime integration are not
implemented by this API.
