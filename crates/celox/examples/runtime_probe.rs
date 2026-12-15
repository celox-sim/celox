//! One fresh process per sample for scripts/bench-runtime.py.
//! Keep this driver source identical in both checkouts. Use the public
//! simulation API so the measured region excludes diagnostics and CLI I/O.

#[cfg(not(all(feature = "host-runtime", hotspot_jit)))]
fn main() {
    panic!("this benchmark requires a host with hotspot JIT support");
}

#[cfg(all(feature = "host-runtime", hotspot_jit))]
fn main() {
    probe::run();
}

#[cfg(all(feature = "host-runtime", hotspot_jit))]
mod probe {
    use celox::{SimBackend, Simulation};
    use serde_json::json;
    use std::{path::Path, time::Instant};

    #[global_allocator]
    static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

    const LCG: &str = r#"
        module Top (clk: input clock, q: output logic<64>) {
            var acc: logic<64>;
            always_ff (clk) {
                acc = acc * 64'd6364136223846793005 + 64'd1442695040888963407;
            }
            assign q = acc;
        }
    "#;

    fn timed(case: &str) -> String {
        if case == "fifo" {
            return concat!("`timescale 1fs/1fs\n", include_str!("../testdata/verilator/Fifo.sv"), r#"
                module Bench(output wire [4:0] used, output wire empty, full, output wire [7:0] data);
                    bit clk, rst;
                    bit [4:0] phase;
                    always #5 clk = ~clk;
                    always_ff @(posedge clk) begin
                        rst <= 1;
                        if (rst) phase <= phase + 5'd1;
                    end
                    Top dut(clk, rst, !phase[4], {4'h0,phase[3:0]}, phase[4], data, empty, full, used);
                endmodule
            "#).to_owned();
        }
        let mut body = String::from("`timescale 1fs/1fs\nmodule Top(");
        if case == "bank64" {
            for i in 0..64 {
                if i > 0 {
                    body.push(',');
                }
                body.push_str(&format!("output bit [31:0] q{i}"));
            }
        } else {
            body.push_str(if case == "counter" {
                "output bit [15:0] q"
            } else {
                "output bit [31:0] q"
            });
        }
        body.push_str("); bit clk; always #5 clk = ~clk;\n");
        match case {
            "counter" => body.push_str("always_ff @(posedge clk) q <= q + 16'd1;\n"),
            "bank64" => {
                for i in 0..64 {
                    body.push_str(&format!(
                        "always_ff @(posedge clk) q{i} <= q{i} + 32'd{};\n",
                        7 ^ i
                    ));
                }
            }
            "nba" => body.push_str(
                "bit [31:0] stim;
                initial forever @(posedge clk) stim <= stim + 32'd3;
                always_ff @(posedge clk) q <= q + stim;\n",
            ),
            _ => panic!("unknown design {case}"),
        }
        body.push_str("endmodule\n");
        body
    }

    // Exponentiate the affine recurrence modulo 2^64.
    fn lcg(mut n: u64) -> u64 {
        let (mut a, mut b, mut x) = (6364136223846793005u64, 1442695040888963407u64, 0u64);
        while n > 0 {
            if n & 1 == 1 {
                x = a.wrapping_mul(x).wrapping_add(b);
            }
            b = a.wrapping_mul(b).wrapping_add(b);
            a = a.wrapping_mul(a);
            n >>= 1;
        }
        x
    }

    fn check<B: SimBackend>(sim: &mut Simulation<B>, case: &str, n: u64) {
        let mut verify = |name: &str, expected: u64| {
            let signal = sim.signal(name);
            let (value, mask) = sim.get_four_state(signal);
            assert_eq!(
                (value, mask),
                (expected.into(), 0u8.into()),
                "{case} {name} after {n} cycles"
            );
        };
        match case {
            "counter" => verify("q", n & 0xffff),
            "bank64" => {
                for i in 0..64 {
                    verify(&format!("q{i}"), n.wrapping_mul(7 ^ i) & 0xffff_ffff);
                }
            }
            "nba" => verify(
                "q",
                (3 * u128::from(n) * u128::from(n - 1) / 2) as u64 & 0xffff_ffff,
            ),
            "fifo" => {
                // The first rising edge releases reset. Fill and drain all 16 words.
                let phase = (n - 1) % 32;
                let used = phase.min(32 - phase);
                verify("used", used);
                verify("empty", u64::from(used == 0));
                verify("full", u64::from(used == 16));
                if used > 0 {
                    verify("data", phase.saturating_sub(16));
                }
            }
            "lcg" => verify("q", lcg(n)),
            _ => unreachable!(),
        }
    }

    fn memory_kib(key: &str) -> u64 {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        status
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap()
    }

    fn measure<B: SimBackend>(
        mut sim: Simulation<B>,
        case: &str,
        start: Instant,
        window_ms: u64,
        stats: impl Fn(&Simulation<B>) -> (usize, usize, usize, usize, std::time::Duration),
    ) {
        if case == "lcg" {
            sim.add_clock("clk", 10, 5);
        }
        sim.run_until(10).unwrap();
        let first_ns = start.elapsed().as_nanos();
        check(&mut sim, case, 1);
        let first_kib = memory_kib("VmRSS:");
        let mut n = 1;
        let warm = Instant::now();
        let mut count: u64 = 256;
        // Adapt the batch to each engine. Even the fastest runs spend at
        // least 250 ms warming up before starting the fixed-size windows.
        let target_ns = u128::from(window_ms) * 1_000_000;
        loop {
            n += count;
            let t = Instant::now();
            sim.run_until(n * 10).unwrap();
            let elapsed = t.elapsed().as_nanos().max(1);
            count =
                (u128::from(count) * target_ns / elapsed).clamp(1, u128::from(count) * 8) as u64;
            if warm.elapsed().as_millis() >= 250 {
                break;
            }
        }
        let warm_ns = warm.elapsed().as_nanos();
        check(&mut sim, case, n);
        let warm_cycles = n;
        let warm_kib = memory_kib("VmRSS:");
        let before = sim.scheduler_stats();
        // Replacing an installed scheduler leaves the entry count
        // unchanged. Completion time advances for both kinds of work.
        let (entries_before, .., time_before) = stats(&sim);
        let mut elapsed_ns = Vec::new();
        for _ in 0..5 {
            n += count;
            let t = Instant::now();
            sim.run_until(n * 10).unwrap();
            elapsed_ns.push(t.elapsed().as_nanos());
            check(&mut sim, case, n);
        }
        let after = sim.scheduler_stats();
        let (entries, rejected, failed, code_bytes, compile_time) = stats(&sim);
        assert_eq!(failed, 0, "compilation failed");
        assert_eq!(
            (entries, compile_time),
            (entries_before, time_before),
            "tier changed inside a measured window"
        );
        println!(
            "{}",
            json!({
                "first_ns": first_ns, "first_kib": first_kib,
                "warm_cycles": warm_cycles, "warm_ns": warm_ns, "warm_kib": warm_kib,
                "end_kib": memory_kib("VmRSS:"), "peak_kib": memory_kib("VmHWM:"),
                "cycles": count, "window_ns": elapsed_ns,
                "compiled_slots": after.compiled_slots - before.compiled_slots,
                "reference_steps": after.reference_steps - before.reference_steps,
                "native_calls": after.native_service_calls - before.native_service_calls,
                "entries": entries, "rejected": rejected, "failed": failed, "code_bytes": code_bytes
            })
        );
    }

    pub fn run() {
        let args = std::env::args().collect::<Vec<_>>();
        let case = args[1].as_str();
        let window_ms = args[3].parse::<u64>().unwrap();
        assert!((1..=10000).contains(&window_ms));
        let sv = if case == "lcg" {
            None
        } else {
            Some(timed(case))
        };
        let start = Instant::now();
        let builder = match &sv {
            Some(source) => Simulation::from_sv_sources(
                vec![(source, Path::new("top.sv"))],
                if case == "fifo" { "Bench" } else { "Top" },
            ),
            None => Simulation::builder(LCG, "Top"),
        }
        .threads(1)
        .four_state(sv.is_some())
        .opt_level(celox::OptLevel::O2);
        match args[2].as_str() {
            "interpreter" => measure(
                builder.build_interpreter().unwrap(),
                case,
                start,
                window_ms,
                |_| (0, 0, 0, 0, std::time::Duration::ZERO),
            ),
            "tiered" => measure(
                builder.build_tiered().unwrap(),
                case,
                start,
                window_ms,
                |sim| {
                    let s = sim
                        .hotspot_stats()
                        .expect("tiered benchmark requires hotspot statistics");
                    (
                        s.compiled_entries,
                        s.rejected_entries,
                        s.failed_entries,
                        s.code_bytes,
                        s.compile_time,
                    )
                },
            ),
            other => panic!("unknown backend {other}"),
        }
    }
}
