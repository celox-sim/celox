# Aplite

A bounded, in-process constraint solver for quantifier-free Boolean, bit-vector
and finite-observation array expressions. Aplite is extracted from lydite's
finite solver, including its existing bit blasting, CDCL search, decomposition,
model replay and memory-expression normalization.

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

Celox uses `solve_seeded` for scalar constraints during randomization. After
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

Seeded search is not uniform model sampling: it must not be used to claim the
legal-combination distribution required by SystemVerilog randomization. Weighted
sampling, `solve before`, and cyclic randomization require a separate policy.

The crate has no dependency on Celox, lydite, Z3, or an external executable.
Lydite retains its proof-obligation generation, proof orchestration, structural
kernel, external-Z3 route and frontend integration. Existing RV32I proof campaigns
exercise that complete pipeline; extracting its finite backend does not turn
those proofs into a standalone Aplite frontend feature.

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

## Development and releases

Aplite is a member of the Celox Cargo workspace, sharing the lockfile, build
cache and lint configuration. Its explicit package version, changelog and
`aplite-vX.Y.Z` tags are independent of Celox's versions.

Run `cargo test --locked -p aplite` and the lydite consumer tests after changes.
The Lydite CI lane also tests Aplite directly. See [RELEASING.md](RELEASING.md)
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
