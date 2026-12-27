# SIR-to-C benchmark reference

Use this opt-in example to compare Celox native code with Clang's output
for the same single-clock workload. The example lives in the unpublished
`celox-bench` crate. It adds no simulator backend selection or runtime
dependency. See [the discussion in #4457](https://github.com/celox-sim/celox/issues/4457#issuecomment-8125352168).

## Run from the workspace root

Use the workspace Rust toolchain, Python 3.10+ (standard library) and Clang
with C23 `_BitInt` support (tested with Clang 18 on Linux). Keep the checkout
available when running the generator. The compiled model runs independently.

```sh
cargo build --locked --profile vtest -p celox-bench --example sir-to-c
cargo build --locked --profile vtest -p celox --bin celox

src=crates/celox-bench/examples/sir-to-c
gen=target/vtest/examples/sir-to-c
native=target/vtest/celox
mkdir -p target/sir-to-c
"$gen" --top test "$src/counter.sv" > target/sir-to-c/model.c
clang -std=c2x -O3 -march=native target/sir-to-c/model.c -o target/sir-to-c/model
target/sir-to-c/model
"$native" run "$src/counter.sv" --top test --two-state --backend native \
    -O O2 --threads 1 --no-build-cache --unlimited
```

Both runs should print `signature 47226b0f`. This counter checks the toolchain.
For measurements, use a representative preprocessed design and a fixed input.
Run both executables in the same directory for relative memory file paths.
Verify signatures, cycle counts and output on every variant before timing.

* Keep generation, C compilation and any profile training separate from
  simulation. Report tool versions, flags and host CPU. Compare steady-state
  simulation time separately from CLI startup and native compilation.
* Pass `--scalar` to the generator to disable the optional word packing pass.
  Hold Clang flags constant and compare the resulting generated code.
  Diagnostics about merged lanes go to stderr.
* For optional Clang PGO, first compile with `-fprofile-instr-generate`, run
  a training input with `LLVM_PROFILE_FILE=train.profraw`, merge it with
  `llvm-profdata merge train.profraw -o train.profdata`, then rebuild the
  same C source with `-fprofile-instr-use=train.profdata`. Use a separate
  measurement input and report PGO results separately.

## How it works

`main.rs` compiles SystemVerilog at O2 with top ports preserved, lays out
two-state SIR and passes the needed state, scheduled units and event metadata
to `emit.py` over a private pipe. The serialization is local to this checkout.
`clock.py` evaluates the delay process through startup and a full period,
checking that the clock and process state repeat. The emitted loop evaluates
observation units, then rising and falling transitions in schedule order.
It can skip the second settle only when the falling edge needs no
combinational results. Static scalar, working and sparse array stores retain
their distinct commit behavior.

`packing.py` recognizes straight-line groups of one-bit working stores that
cover a whole word of 4 to 64 bits. It can fold contiguous loads, bitwise
logic and one-hot comparisons, including single-writer combinational
producers. Unmatched groups use scalar lowering. Inspect the resulting
assembly to identify candidates for native optimizations.

## Scope

Use only trusted, self-terminating benchmarks. Check results against a
reference simulator. The checks reject many unsupported patterns but cannot
prove arbitrary SystemVerilog equivalent. Use a timeout for new workloads.

* Supply one preprocessed SystemVerilog file with one low-starting clock
  toggled by a constant positive delay. Use synchronous stimulus and an
  explicit `$finish`. The model advances by whole cycles. It has no general
  scheduler, tracing, timing observations, derived clocks, DPI or X/Z state.
* Transition and observation control flow must be acyclic. Supported
  operations include integer arithmetic, comparisons, shifts, muxes,
  slices, concatenation and selected single-element array accesses.
  Accesses must stay within bounds. Use only supported static initializers
  or a zero-based ascending `$readmemh` array with whitespace-separated
  hex words up to 64 bits. Comments and address directives are unsupported.
* Use simple ASCII `$display` and `$write` templates with integer arguments
  up to 64 bits (`%d`, `%h`, `%c`, `%%`). The model exits immediately on
  `$finish` or `$fatal`. Avoid same-slot ordering dependencies at termination.
  Check for a nonzero exit on both generation and execution.

## Regression checks

```sh
cargo test --locked --profile vtest -p celox-bench --example sir-to-c
python3 "$src/check.py" "$gen" "$native"
```

The Rust tests cover admission without requiring Clang or Python. The
explicit differential check compiles both variants in a temporary directory,
compares stdout with Celox native, checks memory input failures and verifies
that unsupported inputs fail without emitting a partial C program.
