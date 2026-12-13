# Solver competitions and exact sampling

## Running the MC 2024 subset

Download `mc2024-track1-mc_competition.tar` and
`mc2024-track3-pmc_competition.tar` from
[Instances for the Model Counting Competition 2024](https://doi.org/10.5281/zenodo.14249068)
into `work/mc2024`. The dataset is by Johannes Fichte, Markus Hecher and
Arijit Shaw, licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
The Python 3.11+ helper checks the SHA-256 of each archive and decompresses
the selected CNFs without changing them. The benchmark runs offline.

```sh
python3 crates/aplite/benches/survey/prepare_mc2024.py work/mc2024
cargo bench --locked -p aplite --bench constrained_random -- --mc2024="$PWD/work/mc2024" --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --mc2024="$PWD/work/mc2024" --samples=1
```

The first run counts and samples. The second measures seeded witness search
and CDCL. Keep the number of completed cases alongside timing statistics.
A `limit` row means the solver did not finish within the default limits.

[The manifest](mc2024.csv) selects ten cases per track for development.
Selection used the size of the formula, availability of an independent
reference count and the structures below. It includes both public and
formerly private instances. This is a targeted regression set drawn from
400 inputs, unsuitable for inferring contest standings.

| Track | IDs | What to check |
| --- | --- | --- |
| 1 | 028–031 | Sparse three-literal clauses with very large solution sets |
| 1 | 079–083 | Five-variable parity equations encoded as ordinary clauses |
| 1 | 183 | The 256-variable boundary and unit propagation |
| 3 | 091, 183, 193 | 32 projected bits with different counts near powers of two |
| 3 | 131, 153 | Exhaustive rank checks for 34 and 77 distinct tuples |
| 3 | 039, 050, 054, 115, 138 | Large hidden supports and arbitrary-precision counts |

Reference integers were computed separately with
[Ganak](https://github.com/meelgroup/ganak) via `pyganak` 2.10.1.
Declare all variables with `new_vars(n)`, add the clauses without their
trailing zeros and call `count()`. For track 3 call `set_sampling_set`
first with exactly the IDs on the `c p show` line. A zero in the manifest's
`projected` column denotes track 1, which counts all declared variables.
Treat these numbers as regression references. Ganak supports
[probabilistic counting](https://www.msoos.org/tools/ganak/), so agreement
alone cannot prove correctness. The benchmark compares every completed
count, checks witnesses and visits every rank when the count is at most 256.

## Additional development cases

The same preparation command extracts the [second manifest](mc2024_extra.csv)
from the two verified archives. Rerun it if your directory contains only
the original twenty files. The sets have no common instances.

```sh
cargo bench --locked -p aplite --bench constrained_random -- --mc2024-extra="$PWD/work/mc2024" --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --mc2024-extra="$PWD/work/mc2024" --samples=1
```

We selected ten more problems per track using input size and availability
of Ganak references before timing Aplite. These cases include ordinary
counts over 1,040–1,254 declared variables, clauses of six literals on
39 variables (118), and projections with only 10, 50 and 108 distinct
tuples (093, 096, 165). Check each of those small projections exhaustively
when preparation succeeds. Report each set independently so the historical
comparison stays reproducible. The same reference procedure and sampling
checks apply to both sets.

## Sparse three-literal problems with larger tables

At the default limits, exact sampling finishes six ordinary and nine
projected cases. To repeat the four remaining **ordinary** problems with
more space for conditional counts, run the following after preparing the data.

```sh
for id in 028 029 030 031; do
  cargo bench --locked -p aplite --bench constrained_random -- \
    --mc2024="$PWD/work/mc2024" --uniform --large-count --samples=32 "track1_$id"
done
```

The optional profile sets `max_clauses` to 2²⁷, `max_work` to 8 billion
and the deadline to 120 seconds. The count-word budget corresponds to
1 GiB of 64-bit words. The process can use additional memory. The CSV
labels these rows `uniform_large` to keep the two budgets separate.

For each of 028–031, the enlarged run matched the reference integer
and validated all 32 samples. The solver connects the three variables
of each clause and searches for an elimination order that reduces the
total table size. Measure `preparation_ns` separately from `p50_ns`.
The former includes finding the order and filling the tables, while
each subsequent draw reuses those counts.

### Memory and preparation time

To measure peak resident memory separately from compilation, build with
`cargo bench --locked -p aplite --bench constrained_random --no-run`.
Pass the reported executable path as `BENCH` and time one process per
case with GNU time.

```sh
/usr/bin/time -f 'peak KiB %M' "$BENCH" --mc2024="$PWD/work/mc2024" \
  --uniform --large-count --samples=32 track1_029
```

A local comparison on Linux measured the following process peaks,
including loading the corpus. The original tables stored 32-bit entries
and placed large values in a side array. The new tables choose an integer
width per table and release some intermediate tables. Reconstructing
a row on demand trades work for storage.

| Track 1 | Original peak MiB | New peak MiB | Original preparation s | New preparation s |
| --- | ---: | ---: | ---: | ---: |
| 028 | 49.8 | 40.3 | 0.36 | 0.53 |
| 029 | 723.5 | 339.1 | 1.68 | 2.76 |
| 030 | 54.8 | 35.8 | 0.33 | 0.42 |
| 031 | 543.4 | 256.9 | 1.43 | 1.66 |

These are single runs with other builds active. The timings include
machine load and are unsuitable for estimating a stable slowdown.

## What can tensor methods contribute?

A clause is a Boolean table indexed by its variables. In ordinary counting
we multiply the tables and sum over assignments. An intermediate table
over `k` shared bits can need 2ᵏ entries. With a projection we first take
the Boolean union over hidden assignments. Adding those assignments would
give extra probability to tuples with multiple witnesses.

[Arithmetic tensor geometry](https://github.com/openai/math/tree/main/preprints/Arithmetic-tensor-geometry-December-11-2026)
studies an asymptotic lower bound for reproducing shared indices in a
geometric network under specified error conditions. Its wire cost depends
on a placement in the plane. We have no such placement in a CNF, and a
wire lower bound alone supplies neither an elimination order nor exact
branch counts. Aplite uses discrete support sizes and measures actual
table storage. It does not assume this preprint or approximate counts.

### Testing the geometry on a line

Place clauses one unit apart on a line. A Boolean variable shared by
several clauses now has a half-perimeter equal to the distance between
its first and last occurrences. Summing these spans counts each bit
once at each cut it crosses. With `w` shared bits at a cut, an explicit
dense table has 2ʷ entries. The two costs therefore weight wide cuts
differently. This elementary identity needs no tensor lower bound.

```sh
python3 crates/aplite/benches/survey/compare_layouts.py work/mc2024
```

Compare a linear scan of the clauses with two local searches. Each
gets the same eight shuffled starts and 2,048 swap proposals per start.
The table shows the **peak shared bits** of the best order found for
each objective. These are structural measurements, independent of
literal signs. They do not measure Aplite's tree-shaped elimination
order, memory consumption or runtime.

| Track 1 | Input order | Minimize total span | Minimize total dense entries |
| --- | ---: | ---: | ---: |
| 028 | 63 | 23 | 23 |
| 029 | 75 | 29 | 29 |
| 030 | 66 | 21 | 22 |
| 031 | 78 | 30 | 26 |

On 030 the span search found a smaller peak. On 031 it left four
extra bits, a factor of 16 in the largest dense table. This suggests
trying span to generate candidate orders and checking their actual
table costs before allocation. Neither search certifies an optimum.

### Projected counting

A closer algorithmic reference is
[ProCount and its graded project-join trees](https://github.com/vardigroup/DPMC).
In track 3 cases 039 and 054, joining only the factors that mention the
next hidden bit lets Aplite finish at default limits. Case 050 still
exhausts the diagram budget. Matching an expected power of two requires
proving coverage of the full projection and reconstructing witnesses.

## Which techniques transfer?

* [Model Counting Competition](https://mccompetition.org/2026/mc_description)
  track 3 matches the sampler's requirement to count each visible tuple once.
  [Arjun](https://www.msoos.org/tools/arjun/) finds independent supports.
  To drop a projected bit, prove the retained bits determine it and recover
  it in the witness. [d4](https://ijcai.org/proceedings/2017/93) partitions
  a hypergraph selectively. Try separator decisions on 028–031 and measure
  component sizes and cache reuse against the short-clause heuristic.
* [SAT Competition](https://satcompetition.github.io/2025/downloads.html)
  provides CNFs for feasibility and conflict learning.
  [CryptoMiniSat](https://github.com/msoos/cryptominisat#gauss-jordan-elimination)
  uses Gaussian elimination on XORs. For 079–083 a complete parity encoding
  can yield an exact count and a rank decoder by solving over GF(2).
* [SMT-COMP QF_BV](https://smt-comp.github.io/2025/results/qf_bv-single-query/)
  targets fixed-width arithmetic. [Bitwuzla](https://bitwuzla.github.io/data/smtcomp2021/paper.pdf)
  combines bit-blasting and local search. Test word-level simplification on
  modular multiplication and shifts. A local search hit supplies a witness
  but gives no probability for that tuple.
* [MiniZinc Challenge](https://github.com/MiniZinc/mzn-challenge) provides
  finite-domain workloads. [Chuffed](https://github.com/chuffed/chuffed)
  combines propagators with clause learning. For SV-style allocations,
  test propagation of distinct values and cumulative capacity before
  counting. Every pruning step must preserve all feasible projected tuples.
