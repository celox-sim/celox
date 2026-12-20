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

Use `solve_seeded` to **find one legal assignment**. Use `UniformSampler`
to **give each legal tuple equal probability**. Start by deciding which
variables make two tuples distinct.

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
`gate = 1`. Sampling pairs uniformly gives `gate = 1` a probability of **1/9**.
Select **gate only** below and the probability becomes **1/2**.

<ApliteProjection />

The selected variables are called the **projection**. A hidden variable
must still satisfy the constraints. Its possible values do not give a
projected tuple more chances to be picked. In SystemVerilog, `solve before`,
`dist` and `randc` can change the distribution. See the
[randomization rules](./systemverilog-reference#random-numbers).

## Generate packets in Rust

Run these commands in a Rust project next to a Celox checkout.

```sh
cargo add aplite --path ../celox/crates/aplite
cargo add rand@0.10
```

Save the following as `src/main.rs` and run `cargo run`. The example
checks the two counts and draws ten gate values. To sample whole
packets uniformly, change `flags` to `pairs` inside the loop.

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

    for _ in 0..10 {
        let draw = flags.sample_with(rand::random);
        assert_eq!(draw.verdict, Verdict::Sat);
        assert!(draw.original_formula_validated);
        println!("{:?}", draw.context_values);
    }
}
```

Read the selected values from `context_values` and the full assignment
from `assignments`. Keep the sampler outside the loop to reuse the counts
while the constraints and the projection stay the same.

## Choosing a solver

| Goal | Rust API | Result |
| --- | --- | --- |
| Check feasibility | `solve_seeded` | A validated witness, `Unsat` or `Unknown`. Search order can bias the witness. |
| Count projected tuples | `UniformSampler::new`, then `count()` | An exact integer count. Zero means there is no solution. |
| Generate test inputs | `sample_with` | A draw with replacement. Hidden values supply a witness. |
| Inspect a particular solution | `model_at` | The tuple at a zero-based rank. Rank order can change between versions. |

Each distinct tuple has one integer rank. Aplite rejects out-of-range
random ranks and checks each reconstructed assignment against the original
formula. Given independent uniform `u64` words, each successful draw is
uniform over the projection.

### When there is no result

- A count of zero or `Unsat` means no assignment satisfies the constraints.
- If `UniformSampler::new` fails, check the returned reason. Select distinct
  Boolean or bit-vector variables up to 64 bits wide. Counting can also
  exhaust the time or memory budget in `Limits`.
- `Unknown` leaves feasibility undecided. One possible cause is drawing
  128 out-of-range ranks in a row. Celox reports a runtime error if
  constrained class randomization exhausts its solver budget.

## Benchmarks {#benchmarks}

Finding one solution can cost much less than counting all solutions for
uniform sampling. Aplite found a witness for all 185 selected problems
from the [2020–2026 Model Counting Competitions](https://mccompetition.org/past_iterations).
At default limits it completed exact sampling on 128 of them. These
figures describe the selected cases, which favor smaller inputs.

| Workload | What it tests | Completed |
| --- | --- | ---: |
| Bundled constraints | OpenTitan, RISC-V DV and [research CNFs](https://zenodo.org/records/4514919) | 64/64 |
| SV transactions and instructions | SPI, I²C, JTAG, AXI bursts, DMA copies and RISC-V instruction streams | 34/34 |
| Adversarial SV constraints | Routing, row and column quotas, masked bit reversal and weighted totals | 33/33 |
| Aggregate constraints | Credit limits, signed ranges and wrapping sums over 4–16 fields | 24/24 |
| Veryl combinational loop examples | Whether branch conditions along a path can hold together | 13/13 |
| [SATLIB](https://www.cs.ubc.ca/~hoos/SATLIB/benchm.html) | Random 3-SAT and infeasible formulas | 150/150 |
| MC 2020–2026 ordinary | Count assignments to all variables | 65/97 |
| MC 2022–2026 projected | Count distinct values of selected variables | 63/88 |

The DMA cases model [OpenTitan buffer placement](https://github.com/lowRISC/opentitan/blob/b40178a90b2d36a46e62ee21d3e4729b7ee06b67/hw/ip/dma/dv/env/dma_seq_item.sv#L142-L331).
In `sv_dma_soc`, each 64-bit address lies in a 4 GiB window. The two
windows have separate random bases. The buffers must stay apart after
subtracting those bases. Aplite can sample each base and its 32-bit
offset together, then reconstruct the absolute addresses. Use
`sv_dma_soc_sizes` to give each of the 130,560 legal length pairs one
rank regardless of how many addresses work. These queries model the
hard constraints and omit the sequence's `solve before` ordering.

Some adversarial SV cases vary which fields are sampled. For example,
reversing 32 data bits and applying a 32-bit mask gives 2⁶⁴ distinct
(data, mask, output) tuples. Sampling the output alone gives 2³² choices.
Each output counts once, even when many input pairs produce it.

Completion requires a matching reference count and, for satisfiable
inputs, 32 draws checked against the original formula. Start with the
default limits and retry cases marked `limit` with `--large-count`.
The larger profile completed 26/27 problems from MC 2025 and all 26
from the [MC 2026 public set](https://mccompetition.org/2026/mc_description).
For MC 2024 it completed **55 of 61** problems, including
all 40 in `--mc2024` and `--mc2024-extra`. On the 21 problems in
`--mc2024-wide`, it completed 15 compared with 11 at default limits.
The wide suite peaked at 4.2 GiB with a 120-second deadline per problem.
See the [selection criteria and commands](https://github.com/celox-sim/celox/blob/master/crates/aplite/benches/survey/competitions.md).
These measurements exclude simulator overhead.

### Cost of repeated sampling

Across the 24 aggregate cases, median preparation took **98 µs** and
the median draw took **15 µs**. We ran each case once on a Ryzen 7 9800X3D
under WSL Linux and took the median across cases for preparation time
and for each case's median of 32 draws.

### SATLIB comparison

We used the first ten instances of each series.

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

### Run the benchmarks

From the Celox workspace, run the first five commands offline. For the
last command, extract `uf20-91.tar.gz`, `uf50-218.tar.gz` and `uuf50-218.tar.gz`
from SATLIB under `work/satlib`, keeping the original directory structure.

```sh
cargo bench --locked -p aplite --bench constrained_random -- --survey --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --sv-transactions --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --sv-adversarial --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --ranges --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --guards --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --satlib="$PWD/work/satlib" --uniform --samples=32
```

In the CSV, read `first_ns` for time to first result, `preparation_ns`
for setup alone and `p50_ns` for median draw time after setup. A row
marked `limit` records an unfinished case. Omit `--uniform` to measure
search for one witness.
