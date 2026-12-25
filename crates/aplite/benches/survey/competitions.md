# Solver competitions and exact sampling

## What the benchmark measures

Choose from 185 problems across seven editions of the
[Model Counting Competition](https://mccompetition.org/past_iterations).
Aplite found a witness for every selected problem with both CDCL and the
hybrid solver. For exact sampling it matched the reference count and
returned 32 checked samples on all 185 problems at default limits.

Track 1 counts assignments to all declared variables. Track 3 counts
distinct tuples of the requested variables. For example, MC 2024 track 3
problem 131 has 48 full solutions and 34 projected tuples. Each tuple
gets the same probability regardless of how many full solutions it has.

| Suite | Track 1 completed | Track 3 completed | Total completed | Download |
| --- | ---: | ---: | ---: | --- |
| [MC 2020](mc2020.csv) | 12/12 | — | 12/12 | [Zenodo](https://zenodo.org/records/10031810) |
| [MC 2021](mc2021.csv) | 6/6 | — | 6/6 | [Zenodo](https://zenodo.org/records/10012857) |
| [MC 2022](mc2022.csv) | 12/12 | 11/11 | 23/23 | [Zenodo](https://zenodo.org/records/10012860) |
| [MC 2023](mc2023.csv) | 15/15 | 15/15 | 30/30 | [Zenodo](https://zenodo.org/records/10012864) |
| [MC 2024](#running-the-mc-2024-subset) | 28/28 | 33/33 | 61/61 | [Zenodo](https://zenodo.org/records/14249068) |
| [MC 2025](mc2025.csv) | 11/11 | 16/16 | 27/27 | [Draft](https://nextcloud.liu.se/s/6t5t2r3CRJZzMCX) |
| [MC 2026](mc2026.csv) | 13/13 | 13/13 | 26/26 | [Public instances](https://nextcloud.liu.se/s/STzdpXNgZDZaPRo) |
| Total | 97/97 | 88/88 | 185/185 | |

The selection favors compact CNFs with an independent reference count.
It includes easy checks such as the tautology in MC 2020 track 1 problem
000 and difficult cases such as MC 2023 track 1 problem 007 with 3,727
variables. The six suites outside MC 2024 exclude repeats by comparing
the declared variable count, projection and clauses after sorting literals
and clauses. Renaming variables can still produce equivalent problems.
Coverage describes this selection only. The 2025 draft and the
[2026 public set](https://mccompetition.org/2026/mc_description) may change.

## Running a yearly suite

Download the TAR files for one year into a directory such as `work/mc`.
The [Python 3.11+ helper](prepare_mc.py) checks the SHA-256 of each TAR
and writes only the CNFs listed in that year's manifests. All solver runs
work offline. Archive names use the following patterns.

| Year | Files |
| --- | --- |
| 2020–2021 | `mcYEAR-track1-mc_competition.tar` |
| 2022–2024 | `mcYEAR-track1-mc_competition.tar` and `mcYEAR-track3-pmc_competition.tar` |
| 2025 | `mc2025_track1_all.tar` and `mc2025_track3_all.tar` |
| 2026 | `mc2026_track1_public.tar` and `mc2026_track3_public.tar` |

```sh
year=2026
dir="$PWD/work/mc"
python3 crates/aplite/benches/survey/prepare_mc.py "$dir" --year "$year"
cargo bench --locked -p aplite --bench constrained_random -- \
  "--mc$year=$dir" --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- \
  "--mc$year=$dir" --samples=1
```

### Running every problem in an archive

To benchmark every `.cnf.xz` problem in one or more verified competition
archives rather than only the 185-case manifest subset, pass `--all` to
`prepare_mc.py` (optionally with `--all-years`, `--track 1`/`--track 3`,
or `--output DIR`) and point `constrained_random` at the directory with
`--cnf-dir=DIR`:

```sh
all_dir="$PWD/work/mc2026-all"
python3 crates/aplite/benches/survey/prepare_mc.py "$PWD/work/mc" \
  --year 2026 --all --output "$all_dir"
cargo bench --locked -p aplite --bench constrained_random -- \
  --cnf-dir="$all_dir" --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- \
  --cnf-dir="$all_dir" --samples=1
```

`--cnf-dir=DIR` streams one `.cnf` file at a time (recursively, sorted by
name, filtered by any positional substring such as `track3_`), respects
`c p show` / `c ind` projections when present (falling back to all
declared variables otherwise), validates every returned SAT sample
against the original formula, exhaustively checks all ranks when the
count is at most 256, and automatically cross-checks any instance whose
name matches the built-in MC 2020–2026 manifests. Cases that exceed
`Limits` are recorded as `status=limit` rather than aborting the run.
Add `--large-count` with `--uniform` for the larger budget profile.

Use `--large-count` with `--uniform` when benchmarking larger custom
workloads that need more time or memory. All 185 problems across MC
2020–2026 now finish at default limits (10-second deadline per case;
the slowest case, MC 2023 `track1_145`, completed in 5.01 seconds on a
release build). To isolate a single case such as MC 2025 `track1_160`,
append its substring to the sampling command.

The MC 2020–2023 datasets are by Johannes Fichte and Markus Hecher,
with Florim Hamiti for MC 2020, under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
Only the manifests and reference counts are distributed here.

### Projected counting after resolution

MC 2022 track 3 problems 012 and 037 test whether the counter can
handle longer clauses after it eliminates hidden variables. Both now
complete at default limits. With the MC 2022 files in `work/mc`, run

```sh
for id in 012 037; do
  cargo bench --locked -p aplite --bench constrained_random -- \
    --mc2022="$PWD/work/mc" --uniform --samples=32 "track3_$id"
done
```

The expected projected counts are 20,651,069,910,020 and 36,306,376,231,336.
A hidden variable can have two legal values for one visible tuple.
Both completions contribute a single rank together.

## Running the MC 2024 subset

MC 2024 has three suites. The yearly command runs the first one.
Each problem appears once across the three manifests.

| Suite | Ordinary | Projected | Default |
| --- | ---: | ---: | ---: |
| [`--mc2024`](mc2024.csv) | 10 | 10 | 20/20 |
| [`--mc2024-extra`](mc2024_extra.csv) | 10 | 10 | 20/20 |
| [`--mc2024-wide`](mc2024_wide.csv) | 8 | 13 | 21/21 |

The wide suite includes dense clauses
on as few as 101 variables and circuits with up to 3,637 variables.
The sample covers public and formerly private instances from a corpus
of 400. Its completion rates describe these workloads only.

Download `mc2024-track1-mc_competition.tar` and
`mc2024-track3-pmc_competition.tar` from
[Instances for the Model Counting Competition 2024](https://doi.org/10.5281/zenodo.14249068)
into `work/mc2024`. The dataset is by Johannes Fichte, Markus Hecher and
Arijit Shaw, licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
The Python 3.11+ helper checks the SHA-256 of each archive and decompresses
the selected CNFs without changing them. The benchmark runs offline.

```sh
python3 crates/aplite/benches/survey/prepare_mc2024.py work/mc2024
for suite in mc2024 mc2024-extra mc2024-wide; do
  cargo bench --locked -p aplite --bench constrained_random -- \
    "--$suite=$PWD/work/mc2024" --uniform --samples=32
  cargo bench --locked -p aplite --bench constrained_random -- \
    "--$suite=$PWD/work/mc2024" --samples=1
done
```

The first command in the loop counts and samples. The second measures
seeded witness search and CDCL. A `limit` row means the solver ran out
of resources. Include the completion rate when reporting timing results.

## Choosing an MC 2024 test case

| Track | IDs | What to check |
| --- | --- | --- |
| 1 | 010, 013, 055, 057 | Include free variables missing from the clauses in the full count |
| 1 | 028–031 | Sparse three-literal clauses with very large solution sets |
| 1 | 079–083 | Five-variable parity equations encoded as ordinary clauses |
| 1 | 118 | Six-literal clauses on 39 variables |
| 1 | 183 | The 256-variable boundary and unit propagation |
| 1 | 185, 190 | Dense clauses with fixed variables |
| 3 | 039, 050, 054, 115, 138 | Large hidden supports and arbitrary-precision counts |
| 3 | 047 | Propagate hidden circuit values from projected inputs |
| 3 | 084, 090, 100, 104, 106 | Recover 10 or 45 tuples from more than 2,048 variables |
| 3 | 091, 183, 193 | 32 projected bits with different counts near powers of two |
| 3 | 093, 096, 165 | Exhaustively check 10, 50 and 108 projected tuples |
| 3 | 114, 120, 191 | Prove that every projected assignment has a completion |
| 3 | 131, 153 | Exhaustive rank checks for 34 and 77 distinct tuples |
| 3 | 172 | Count 2,170 tuples on 31 projected variables |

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

## Comparing Aplite with Ganak and d4

Use [compare_counters.py](compare_counters.py) with either
`pyganak==2.10.1` in your Python environment or the
[d4v2 competition executable](https://github.com/crillab/d4v2/tree/main/demo/competition).
The script reads the same prepared CNFs as Aplite. Select a suite with
`--suite mc2026` or `--suite mc2024-wide`, for example. Omitting `--suite`
selects the three MC 2024 manifests.
To try one MC 2024 case, append `--filter track3_131` to either MC 2024 command.

```sh
script=crates/aplite/benches/survey/compare_counters.py
python3 "$script" work/mc --suite mc2026 --ganak > work/ganak-2026.csv
python3 "$script" work/mc2026-all --cnf-dir --ganak > work/ganak-2026-all.csv
python3 "$script" work/mc2024 --ganak > work/ganak.csv
python3 "$script" work/mc2024 --d4 /path/to/d4 > work/d4.csv
```

By default each case runs in three fresh processes with a ten-second
timeout per process. Set `--runs` and `--timeout` to change these limits.
The script checks each integer against the manifest and stops on a
mismatch. A timeout leaves the median empty. Report completed cases
out of 61 for each solver when running all three suites. Compare medians
only on common successes.

| Solver | Time to compare | Included work |
| --- | --- | --- |
| Aplite | Median of `preparation_ns` across runs | Compile the parsed formula, count tuples and prepare rank decoding |
| pyganak | `median_ns` | Construct the counter, register variables, clauses and projection, then count |
| d4 | `median_ns` | Competition executable's internal elapsed timer, including CNF parsing |

Only Aplite prepares a sampler. Its subsequent draws are measured
separately. Record solver versions, machine load and resource limits.
These local measurements use different input interfaces and cannot
establish a competition ranking.

## Counting with a larger budget

Start with the default limits. If a harder custom instance hits `limit`,
retry it with `--large-count`. A larger budget can slow down an otherwise
easy case by allowing an expensive strategy to run longer before
switching. Run each case in a separate process to measure peak memory.

The optional `--large-count` profile sets `max_terms` to 2²², `max_clauses`
to 2²⁷, `max_work` to 8 billion and the deadline to 120 seconds per case.
The count-word budget alone allows 1 GiB of 64-bit words. Decision
nodes, caches and other structures can take additional memory.
The CSV labels these rows `uniform_large` to keep the two budgets separate.

All 61 cases across `--mc2024`, `--mc2024-extra` and `--mc2024-wide`
now match their reference integers and validate 32 samples each at
default limits (including ordinary cases 028–031, 055 and 190, and
projected cases 026, 037 and 191). To run a single case such as
`track1_190` alone, pass its substring filter:

```sh
cargo bench --locked -p aplite --bench constrained_random -- \
  --mc2024-wide="$PWD/work/mc2024" --uniform --samples=32 track1_190
```

On ordinary cases 028–031, the solver connects the three variables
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
  --uniform --samples=32 track1_029
```

In a release run at default limits on Linux, preparation took 0.22 s for
028, 1.31 s for 029, 0.28 s for 030 and 2.32 s for 031 (with 0.10 s for
projected 026, 0.97 s for projected 037 and 1.14 s for ordinary 055).
Aplite selects an integer width per table and releases some intermediate
tables to save memory. It reconstructs the rows needed for each draw.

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
next hidden bit lets Aplite finish at default limits. Case 047 works
in the opposite direction. The solver represents hidden bits as functions
of projected inputs, reordering the decision diagram as it grows.

Case 050 has 494 projected bits. Aplite verifies that every local gate
has exactly one output for each input pattern, then asks SAT whether the
asserted circuit output can be false. A contradiction proves that all
2⁴⁹⁴ input patterns have a witness. Each rank selects one pattern and the
gate tables reconstruct its hidden values. If the circuit has a
counterexample or the proof runs out of work, the solver must still
determine which projected inputs are valid.

Cases 114 and 120 have 432 and 512 visible bits respectively. Every
pattern has a witness. Aplite checks that hidden literals block every
clause in a deletion sequence, then reconstructs witnesses in reverse
order. It can therefore sample from 2⁴³² and 2⁵¹² tuples directly.

In 026 and 037 a small fraction of input patterns have no witness.
Both now finish at default limits via exact complement / swap-complement
compilation and active-layer diagram sifting. In 037 some hidden bits
constrain each other. For example, if a clause requires `x OR y` and `y`
cannot be true for an input, then `x` must be true for that input. The
solver propagates such implications and keeps the original clauses to
check the resulting assignments.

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
