# Parallel Execution Benchmarks

Celox integrates multi-threaded simulation (`--threads N`) directly with its
tiered JIT, compiled scheduler, and activity-aware settle:

- **Direct JIT startup**: `--backend tiered --threads N` (the default `--jit auto`)
  starts on the direct interpreter while compiling native code in the background
  rather than blocking on a whole-image parallel build.
- **Tier 3 online-PGO parallel JIT**: Hot kernels are timed on the simulation
  thread. Fast kernels below ~1.5 µs per call cold-skip parallel compilation
  completely; heavy kernels compile asynchronously on a background worker using
  an effective lane count `L <= N` and live settle profile weights.
- **Compiled scheduler & multi-cycle batching**: SystemVerilog timed testbenches
  dispatch parallel kernels through extern trampolines in the compiled scheduler,
  and Veryl `clk.next(n)` / `tick_deferred_comb_many` run persistent multi-cycle
  batches in `LanePool::run_many` without per-cycle thread wake-ups.

## Environment and methodology

All measurements below were collected on one **AMD Ryzen 7 9800X3D** host
(8 physical cores / 16 logical threads, Linux):

- **Celox**: `--release` build (LTO, `codegen-units = 1`), `-O O2 --two-state`.
- **Verilator 5.054**: `--binary --timing --assert -O3 -CFLAGS -O3 --no-fourstate --x-initial 0 --x-assign 0 -Wno-fatal`
  with GCC 15.3.0 (`-j 4` for synthetic designs, `-j 2` for large RTLMeter SoCs).
- **`+vpgo`**: Verilator MTask PGO (`--prof-pgo` -> profile run -> rebuild with `profile.vlt`).
- **`+vpgo+cpgo`**: Verilator `--prof-pgo` followed by GCC C++ PGO
  (`-fprofile-generate -fprofile-update=atomic` -> profile run -> identical `--Mdir`
  rebuild with `-fprofile-use -fprofile-correction`). Total build time includes
  the profile build, profile run, and optimized rebuild; **Sim** reports steady-state
  median execution time of the final binary alone.
- Every synthetic workload verifies bit-exact `FINAL_CHECKSUM` parity across all
  Celox and Verilator configurations. Synthetic and Verilator simulation numbers
  are medians of 3 runs; large RTLMeter Celox compilations are medians of 2 runs.

## Multi-core and data-parallel designs

### Veryl 16-Core Datapath (`clk.next(500,000)`, Fused + `LanePool::run_many`)

| Configuration | Compile (ms) | Sim (ms) | Total wall (ms) | Sim speedup vs `t=1` |
| --- | ---: | ---: | ---: | ---: |
| Celox `native t=1` | 1,464 | 2,647 | 4,205 | 1.00x |
| Celox `native t=2` | 1,908 | 1,215 | 3,142 | 2.18x |
| Celox `native t=4` | 1,816 | 705 | 2,556 | 3.76x |
| Celox `native t=8` | 1,776 | **595** | 2,388 | **4.45x** |
| Celox `tiered t=1` (`direct`) | 306 | 3,149 | 3,491 | — |
| Celox `tiered t=4` (`direct`) | 298 | 1,934 | 2,282 | — |
| Celox `tiered t=8` (`direct`) | **299** | 1,819 | **2,166** | — |

At 8 threads, persistent multi-cycle batching reaches **595 ms** (`1.19 µs/cycle`,
**4.45x** faster than single-threaded `native`), while `tiered t=8` starts in
**299 ms** and finishes in **2.17 s** total wall time.

### SystemVerilog multi-architecture comparison vs Verilator 5.054

| Design | Configuration | Build (ms) | Sim (ms) | Total wall (ms) |
| --- | --- | ---: | ---: | ---: |
| **16-Core Independent**<br>(256 stages/core, 500k cycles) | Celox `native t=1` | 944 | 2,135 | 3,107 |
| | Celox `native t=4` | 632 | **636** | **1,272** |
| | Celox `native t=8` | 633 | 694 | 1,360 |
| | Celox `tiered t=4` (`direct`) | **96** | 1,334 | 1,456 |
| | Verilator `t=1` / `t=1 +cpgo` | 5,538 / 13,481 | 953 / 935 | 6,491 / 14,416 |
| | Verilator `t=4` / `+vpgo+cpgo` | 5,588 / 19,014 | **508 / 506** | 6,096 / 19,520 |
| | Verilator `t=8` / `+vpgo+cpgo` | 5,535 / 20,172 | 629 / 697 | 6,163 / 20,869 |
| **16-Core Shared Predecode + Ring**<br>(192 stages/core, 300k cycles) | Celox `native t=1` | 351 | 890 | 1,248 |
| | Celox `native t=4` | 431 | **476** | **914** |
| | Celox `native t=8` | 429 | 483 | 927 |
| | Celox `tiered t=4` (`direct`) | **77** | 880 | 983 |
| | Verilator `t=1` / `t=1 +cpgo` | 5,332 / 12,245 | 716 / 514 | 6,048 / 12,759 |
| | Verilator `t=2` | 5,371 | **381** | 5,752 |
| | Verilator `t=4` / `+vpgo+cpgo` | 5,321 / 18,080 | 505 / 494 | 5,826 / 18,574 |
| | Verilator `t=8` / `+vpgo+cpgo` | 5,473 / 18,857 | 928 / 946 | 6,402 / 19,802 |
| **8-Channel AES-like Crypto**<br>(S-Box / MixColumns, 10 rounds, 200k cycles) | Celox `native t=1` | 569 | 669 | 1,253 |
| | Celox `native t=4` | 627 | 435 | 1,071 |
| | Celox `native t=8` | 616 | **408** | **1,038** |
| | Celox `tiered t=4` (`direct`) | **11** | 1,208 | 1,238 |
| | Verilator `t=1` / `t=1 +cpgo` | 8,687 / 20,393 | 738 / 1,208 | 9,425 / 21,601 |
| | Verilator `t=4` / `+vpgo+cpgo` | 8,534 / 28,478 | **305** / 464 | 8,840 / 28,942 |
| | Verilator `t=8` / `+vpgo+cpgo` | 9,469 / 36,076 | 721 / 863 | 10,190 / 36,939 |
| **64-Lane SIMD Vector ALU**<br>(64 stages/lane + shuffle, 300k cycles) | Celox `native t=1` / `t=4` | 380 / 452 | 911 / **553** | 1,297 / **1,033** |
| | Celox `tiered t=4` (`direct`) | **91** | 1,020 | 1,137 |
| | Verilator `t=1` / `t=4` / `+vpgo+cpgo` | 5,548 / 5,669 / 18,591 | 535 / **267** / 270 | 6,084 / 5,936 / 18,861 |
| **Small Counter / FSM**<br>(200k cycles) | Celox `native t=1` / `t=4` | 13 / **12** | **3.9 / 4.0** | 20.4 / **19.7** |
| | Celox `tiered t=4` (`direct`) | **1.6** | 14.6 | 20.7 |
| | Verilator `t=1` / `+cpgo` / `t=4` | 4,919 / 10,822 / 5,041 | 24.3 / 18.7 / 30.2 | 4,943 / 10,841 / 5,071 |

Notes:

- On **16-Core Independent**, Celox `native t=4` achieves **3.36x** simulation speedup
  over `t=1` (including asynchronous Tier 3 compilation) and finishes **4.8x sooner**
  wall-clock than Verilator `t=4` (**15.3x** sooner than `+vpgo+cpgo`).
- On **16-Core Shared Predecode + Ring** at `t=4` and `t=8`, Celox beats Verilator
  `t=4 +vpgo+cpgo` and is **1.96x faster** in simulation time than Verilator `t=8`,
  where Verilator's static MTask partition degrades below `t=1`.
- On **8-Channel AES**, Celox beats Verilator at both `t=1` and `t=8` (`408 ms` vs
  `721 ms`), while offline GCC C++ PGO regresses Verilator by 1.5–1.6x on unrolled
  straight-line evaluation functions.
- On **64-Lane SIMD**, Verilator's GCC `-O3` backend remains ~2.1x faster in pure
  32-bit scalar throughput while Celox is **5.7x–18.3x faster** source-to-finish.

## Real-world single-core RISC-V SoCs (RTLMeter)

Tightly coupled single-core CPUs benefit from **activity-aware partitioned settle**
rather than multi-threaded barriers. Because Celox rejects wait-heavy comb
schedules before lowering and cold-skips fast kernels in Tier 3, enabling
`--threads 4` preserves single-threaded compilation and execution parity:

| Workload | Configuration | Build (ms) | Sim (ms) | Total wall (ms) |
| --- | --- | ---: | ---: | ---: |
| **XuanTie-E902 CoreMark**<br>(steady-state) | Celox `native t=1` / `t=4` | 1,982 / 2,139 | **968 / 1,064** | **3,006 / 3,270** |
| | Celox `tiered t=4` (`direct`) | **161** | 3,167 | 3,412 |
| | Verilator `t=1` / `t=1 +cpgo` | 13,222 / 31,208 | 1,179 / 1,093 | 14,401 / 32,301 |
| | Verilator `t=4` / `+vpgo+cpgo` | 12,418 / 45,972 | 1,188 / 1,162 | 13,606 / 47,133 |
| **XuanTie-E906 CoreMark**<br>(steady-state) | Celox `native t=1` / `t=4` | 7,703 / 7,960 | **1,716** / 1,927 | **9,514** / 9,997 |
| | Celox `tiered t=4` (`direct`) | **469** | 9,122 | 9,724 |
| | Verilator `t=1` / `t=1 +cpgo` | 30,409 / 105,191 | 2,194 / 1,719 | 32,603 / 106,909 |
| | Verilator `t=4` / `+vpgo+cpgo` | 25,611 / 83,483 | 1,307 / **1,235** | 26,917 / 84,718 |
| **XuanTie-E902 hello** (5,392 cyc) | Celox `tiered t=1` / `t=4` | **158 / 157** | 675 / 697 | **919 / 939** |
| | Verilator `t=1` / `t=4` | 9,180 / 8,897 | 20.4 / 22.2 | 9,201 / 8,919 |
| **XuanTie-E906 hello** (9,816 cyc) | Celox `tiered t=1` / `t=4` | **451 / 454** | 3,352 / 3,351 | **3,959 / 3,961** |
| | Verilator `t=1` / `t=4` | 30,747 / 25,082 | 61.7 / 40.9 | 30,809 / 25,123 |
| **HummingbirdV2-E203 hello** (5,080 cyc) | Celox `tiered t=1` / `t=4` | **356 / 364** | 368 / 355 | 863 / **840** |
| | Celox `native t=1` / `t=4` | 16,610 / 16,739 | 13.4 / **13.0** | 16,748 / 16,856 |
| | Verilator `t=1` / `t=4 +vpgo+cpgo` | 33,839 / 114,788 | 28.4 / 31.6 | 33,867 / 114,819 |
| **Servant hello** (53,737 cyc) | Celox `native t=1` / `t=4` | **107 / 123** | **11.9 / 20.3** | **127 / 162** |
| | Verilator `t=1` / `t=4 +vpgo+cpgo` | 5,024 / 16,157 | 14.1 / 25.3 | 5,038 / 16,182 |
| **XuanTie-C906 hello** (3,325 cyc) | Celox `tiered t=1` / `t=4` | **795 / 804** | 5,342 / 5,327 | 6,372 / **6,353** |
| | Celox `native t=1` / `t=4` | 12,945 / 15,592 | 61.8 / **28.2** | 13,249 / 15,813 |
| | Verilator `t=1` / `t=4` | 63,021 / 40,668 | 47.1 / 33.9 | 63,068 / 40,702 |

On E902 CoreMark, Celox `native t=1` (`968 ms`) and `native t=4` (`1,064 ms`) both
finish faster than every Verilator configuration including `+vpgo+cpgo` (`1,162 ms`).
On E906 CoreMark, Celox `native t=1` (`1,716 ms`) matches Verilator `t=1 +cpgo`
(`1,719 ms`, which required 105 s of offline PGO rebuilds) and runs **2.7x–8.5x
sooner** wall-clock than Verilator `t=4` / `+vpgo+cpgo`.

## Inspecting your own design

Use `celox run --report --threads N` to measure compile and execution timings, or
generate an interactive timeline with `parallel-report`:

```sh
cargo run --locked --release -p celox-bench --bin parallel-report -- \
  --source design.veryl --top Top --clock clk --threads 4 --output work/parallel-report
```

See the [Parallel Simulation guide](../guide/parallel-simulation.md) and
[Parallel Execution internals](../internals/parallel-simulation.md) for details.
