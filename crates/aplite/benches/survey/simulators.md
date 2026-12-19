# Comparing SystemVerilog constraint solvers

Run [the same seven SV classes](adversarial.sv) in different simulators
to measure whether they find valid assignments, reject contradictory
constraints and vary the assignments they return. The
[probe](sv_probe.sv) calls `randomize()` on the whole object. Its 26 cases
correspond to the 17 satisfiable and nine infeasible whole-object queries
in Aplite's [adversarial suite](../../README.md#adversarial-sv-constraints).
The seven Aplite queries that project onto `enable`, one matrix row or
the masked output have no whole-object counterpart.

## Running the probe

From the repository root, use Python 3.11+ and a POSIX host. This example
uses Verilator 5.054 and Z3. The simulator and SMT backend are external
benchmark tools.

```sh
src=crates/aplite/benches/survey
out=work/aplite-simulators
mkdir -p "$out"
verilator --binary --top-module sv_probe --Mdir "$out/obj" \
  "$src/adversarial.sv" "$src/sv_probe.sv"

VERILATOR_SOLVER="z3 -in" python3 "$src/compare_sv.py" \
  --logs "$out/z3" --timeout 10 -- "$out/obj/Vsv_probe" \
  +verilator+seed+{seed} +verilator+solver+file+"$out/z3/{case}-{seed}.smt" \
  > "$out/z3.csv"
```

With cvc5 1.5.0 on your PATH, use the following command. Verilator 5.054
expects hexadecimal array indices in model replies. The
[adapter](cvc5_verilator.py) changes the spelling of 32-bit binary indices
in those replies. It passes requests directly to cvc5.

```sh
VERILATOR_SOLVER="python3 $PWD/$src/cvc5_verilator.py" \
  python3 "$src/compare_sv.py" --logs "$out/cvc5" --timeout 10 -- \
  "$out/obj/Vsv_probe" +verilator+seed+{seed} \
  +verilator+solver+file+"$out/cvc5/{case}-{seed}.smt" > "$out/cvc5.csv"
```

For another simulator, compile both files in that order with `sv_probe`
as the top. Replace everything after `--` with its noninteractive run
command. The runner appends `+CASE=<name>` and `+DRAWS=<n>` and substitutes
`{seed}` in the simulator's seed option. A wrapper can forward these
arguments if the tool requires a particular order. Record the simulator
version, solver engine and options with each CSV. Set a new log directory
per configuration. Use `--filter sv_grants_over_8 --timeout 120` to retry
the inconsistent grant matrix alone. Use `--filter sv_ring --timeout 90`
to allow for solver diagnostics on the overcommitted ring.

## Reading the results

The runner starts a fresh process per case and seed. `process_seconds`
includes process startup, solving, logging and shutdown. The Rust
benchmark measures the solver in process, so compare completion counts
across these two harnesses and compare wall times within one harness.

- `ok` means every requested draw succeeded and passed independent checks
  on the returned fields, including both row and column sums for matrices.
- `rejected` means the single call on a known contradiction returned zero.
  Check solver logs for an actual `unsat` reply. Tool failures can also
  cause a zero return. Verilator begins with an empty solver health check.
- `timeout` means the process group reached the per-run wall time limit.
  The runner continues to the next case. Unexpected successes, invalid
  models, failed draws, missing records and process errors fail the run.
- `distinct` counts complete tuples. `idle` counts disabled crossbars in
  joint queries. `adjacent_repeats` counts successive identical tuples.

### Checking the distribution

Run both experiments. One reuses a single object for 1,000 calls per
seed. The other collects the first call from each of 2,000 processes.

```sh
python3 "$src/compare_sv.py" --filter sv_crossbar_joint_4 --draws 1000 \
  --seeds 3 --logs "$out/batch" -- "$out/obj/Vsv_probe" +verilator+seed+{seed}
python3 "$src/compare_sv.py" --filter sv_crossbar_joint_4 --seeds 2000 \
  --logs "$out/first" -- "$out/obj/Vsv_probe" +verilator+seed+{seed} > "$out/first.csv"
grep -h '^SV_DRAW ' "$out/first/"*.log | sort | uniq -c
```

There are nine derangements and one idle identity mapping. Under uniform
joint sampling, idle has probability 1/10 (IEEE 1800-2023 §18.5.9,
Variable ordering). Under independent draws with replacement, the
expected number of adjacent repeats in 1,000 calls is 999/10. Marginal
frequency and dependence between calls are separate measurements.

## Observations on Verilator 5.054

For the 18 crossbar, bank and grant cases with the default sampler and
seed 1, both Z3 4.16.0 and cvc5 1.5.0
returned valid assignments for all 12 satisfiable queries. Each rejected
five contradictions with confirmed SMT `unsat` replies. The remaining
case, `sv_grants_over_8`, timed out at 10 seconds and again at 120 seconds
with both backends. The matrix requires 32 grants by rows and 33 by columns.
Aplite's hybrid and exact solvers completed all 18 equivalent queries at
default limits using the Rust models.

| Backend | Idle on first call, seeds 1–2,000 | Idle per 1,000 calls, seeds 1, 2, 3 | Adjacent repeats per 1,000 calls |
| --- | ---: | ---: | ---: |
| Z3 | 249 | 100, 100, 100 | 9, 12, 12 |
| cvc5 | 161 | 100, 100, 100 | 10, 12, 12 |

For each of those six long sequences, calls 2–991 split into 99 consecutive
blocks of ten. Each block contained every legal tuple once. The
[Verilator implementation](https://github.com/verilator/verilator/blob/v5.054/include/verilated_random.cpp)
defers UniGen2 on the first encounter with a constraint set and can reuse
a batch on later calls. These observations describe the tested seed range
and versions. They cannot establish a distribution guarantee or determine
how another simulator behaves.
