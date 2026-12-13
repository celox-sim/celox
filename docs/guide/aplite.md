---
description: Use Aplite to solve finite constraints in Rust and sample legal SystemVerilog values uniformly.
---

<script setup>
import ApliteProjection from '../.vitepress/components/ApliteProjection.vue'
</script>

# Aplite

Aplite is the Rust constraint solver behind Celox's constrained class
`randomize()`. It runs in the simulator process. You can also use the
[standalone crate](https://github.com/celox-sim/celox/tree/master/crates/aplite)
to find a satisfying assignment, count legal tuples or sample them repeatedly.

## What gets equal probability?

Suppose a packet has a one-bit `gate` and three data bits. A single
constraint requires `data` to be zero when `gate` is set.

```system-verilog
class Packet;
  rand bit gate;
  rand bit [2:0] data;
  constraint valid { gate -> (data == 0); }
endclass
```

There are nine legal pairs. Eight have `gate = 0`. Only one has
`gate = 1`. Select **gate only** below to see what changes when the
sampler counts distinct values of just that field.

<ApliteProjection />

The selected variables are called the **projection**. A hidden variable
must still satisfy the constraints. Its possible values do not give a
projected tuple more chances to be picked. In SystemVerilog, `solve before`,
`dist` and `randc` can change the distribution. See the
[randomization rules](./systemverilog-reference#random-numbers).

## Try it in Rust

From a Rust project next to a Celox checkout, run
`cargo add aplite --path ../celox/crates/aplite`. This example uses the
same packet constraint. It checks both counts and draws only the gate.

```rust
use aplite::{Env, Limits, Sort, UniformSampler, Verdict, bv, eq, node, var};

fn main() {
    let gate = var("gate".into(), Sort::Bool);
    let data = var("data".into(), Sort::Bv(3));
    let valid = node(Sort::Bool, "=>", vec![gate.clone(), eq(data.clone(), bv(3, 0))]);
    let both = Env::from([("gate".into(), gate.clone()), ("data".into(), data)]);
    let gate_only = Env::from([("gate".into(), gate)]);

    let pairs = UniformSampler::new(&valid, &both, Limits::default()).unwrap();
    let flags = UniformSampler::new(&valid, &gate_only, Limits::default()).unwrap();
    assert_eq!(pairs.count(), &9u8.into());
    assert_eq!(flags.count(), &2u8.into());

    // Fixed input for this example. Use independent uniform u64 words in production.
    let draw = flags.sample_with(|| 0);
    assert_eq!(draw.verdict, Verdict::Sat);
    assert!(draw.original_formula_validated);
    println!("{:?}", draw.context_values);
}
```

Reuse the sampler while the formula and projection stay fixed. Each
distinct tuple has one integer rank. Aplite rejects out-of-range random
ranks and checks each reconstructed assignment against the original
formula. Given independent uniform words, each successful draw is uniform
over the projection. A fixed seed gives a reproducible pseudorandom stream.

## Choosing a solver

| Goal | Rust API | Result |
| --- | --- | --- |
| Check feasibility | `solve_seeded` | A validated witness, `Unsat` or `Unknown`. Search order can bias the witness. |
| Count projected tuples | `UniformSampler::new`, then `count()` | An exact integer count. Zero means there is no solution. |
| Generate test inputs | `sample_with` | A draw with replacement. Hidden values supply a witness. |
| Inspect a particular solution | `model_at` | The tuple at a zero-based rank. Rank order can change between versions. |

Aplite uses specialized algorithms for bounded sums, modular products
and distinct words. For Boolean clauses, **#DPLL** propagates forced values,
splits independent subproblems and caches their counts. It can use this
path for up to 1,024 Boolean inputs per component. The general path uses
binary decision diagrams.

Counting can take exponential time or space. The scalar sampler supports
Booleans and bit vectors up to 64 bits. Preparation can return an error
when limits are reached. A draw can return `Unknown` after 128 rejected
ranks. Neither outcome proves infeasibility. Celox reports a runtime
error if constrained class randomization exhausts its solver budget.

## Benchmarks {#benchmarks}

The offline survey contains 64 cases, including constraints adapted from
OpenTitan and RISC-V DV and [research CNFs](https://zenodo.org/records/4514919).
A separate [SATLIB](https://www.cs.ubc.ca/~hoos/SATLIB/benchm.html) survey
uses the first ten instances of each of three random 3-SAT series.
Aplite completed all 64 offline cases and all 30 SATLIB cases at default
limits. Before #DPLL, the decision diagram reached its node limit on
all 20 of the 50-variable instances.

| SATLIB series | Task | Aplite | [SPUR](https://github.com/ZaydH/spur) |
| --- | --- | ---: | ---: |
| UF20-91 | Prepare and draw 32 samples | 0.25 ms | 1.63 ms |
| UF50-218 | Prepare and draw 32 samples | 0.93 ms | 1.95 ms |
| UUF50-218 | Establish infeasibility | 0.66 ms | 1.63 ms |

These are local measurements on a Ryzen 7 9800X3D running Linux under
WSL. Each cell is the median across ten instances of the median of seven
runs after one warmup. The runs used separate sessions on the same host.
Aplite used a release build with prebuilt terms and replayed complete
assignments. [SPUR](https://github.com/ZaydH/spur/tree/58bebca5f4a2c074843d2988fa4707f836c13669)
reported internal execution time and can leave unconstrained bits
unspecified. These times exclude simulator overhead. Counts agreed with
SPUR and [Ganak](https://github.com/meelgroup/ganak) on all 30 instances.

Run the following from the Celox workspace. For the second command,
extract `uf20-91.tar.gz`, `uf50-218.tar.gz` and `uuf50-218.tar.gz` from
SATLIB under `work/satlib`, keeping the original directory structure.

```sh
cargo bench --locked -p aplite --bench constrained_random -- --survey --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --satlib="$PWD/work/satlib" --uniform --samples=32
```

The CSV separates preparation from individual draws. `first_ns` includes
preparation. A row marked `limit` records an unfinished case. Omit
`--uniform` to compare seeded search with CDCL for a single witness.

### Model Counting Competition

We selected ten ordinary and ten projected problems from
[MC 2024](https://doi.org/10.5281/zenodo.14249068) for solver development.
For example, track 3 problem 131 has 48 full solutions but only 34
distinct tuples on the six requested bits. Each tuple gets one rank.

| Task at default limits | Ordinary | Projected |
| --- | ---: | ---: |
| Find one witness | 10/10 | 10/10 |
| Count and draw 32 samples | 6/10 | 9/10 |

For problems 079–083 in track 1, Aplite detects complete XOR encodings
and solves the resulting equations by Gaussian elimination over GF(2).
In track 1 problem 183, it splits the remaining binary clauses into
subproblems and reuses counts when the variables connecting them have
the same values. In track 3 problems 115 and 138, it eliminates hidden
bits and restores them after the draw. A projected bit can be removed
only after proving that the remaining projection fixes its value.

For projected problems 039 and 054, Aplite combines only the constraints
that mention a particular hidden bit, then eliminates it. After drawing
a tuple it uses the saved constraints to recover the hidden bits in
reverse order. Problem 050 still exceeds the diagram budget.

Five problems reached the decision diagram node limit at default settings.
We reran the four ordinary problems (028–031) with `--large-count`, which
allows up to 1 GiB of count words and increases the work and time limits.
All four matched the reference counts and passed 32 draws each. Aplite
searches for a variable order that keeps the tables small enough to fit.

These figures describe a
[development subset](https://github.com/celox-sim/celox/blob/master/crates/aplite/benches/survey/competitions.md)
with independently computed counts. The competition measures counting,
while the Aplite benchmark also generates and checks witnesses.
