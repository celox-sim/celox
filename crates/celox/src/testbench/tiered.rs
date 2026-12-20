//! Standalone runs own both the simulator and its bound testbench. This
//! lets us replace the two together without invalidating any caller handles.
use super::*;
use crate::backend::TieredBackend;

type Host = Simulator<TieredBackend>;

#[doc(hidden)]
pub struct TieredTestbench {
    sim: Host,
    tb: CompiledTestbench<TieredBackend>,
}

impl TieredTestbench {
    pub(crate) fn new(sim: Host) -> Option<Self> {
        let tb = compile_initial_testbench(&sim)?;
        Some(Self { sim, tb })
    }

    pub fn warnings(&self) -> &[crate::CompilationWarning] {
        self.sim.warnings()
    }

    pub fn run(self, limit: Option<u64>, report: bool) -> (Host, LimitedTestbenchResult) {
        self.execute(limit, report, None)
    }

    fn execute(
        mut self,
        limit: Option<u64>,
        report: bool,
        _switch_at: Option<u64>,
    ) -> (Host, LimitedTestbenchResult) {
        if report {
            self.sim.start_tiered_execution_timing();
        }
        let result = run_with(&mut self.sim, &self.tb, limit, false, |sim, tb, ctx| {
            #[cfg(hotspot_jit)]
            if sim.has_testbench_compiler() {
                let mut next = _switch_at.unwrap_or(128);
                return exec_with(sim, tb, ctx, |sim, ctx, slot| {
                    if ctx.current_time < next {
                        return None;
                    }
                    next = ctx.current_time.saturating_add(256);
                    match resume(sim, tb, ctx, slot, _switch_at.is_some()) {
                        Ok(result) => result,
                        Err(message) => Some(ExecResult::Fail(message)),
                    }
                });
            }
            exec_testbench(sim, tb, ctx)
        });
        (self.sim, result)
    }
}

#[cfg(hotspot_jit)]
fn resume(
    sim: &mut Host,
    old: &CompiledTestbench<TieredBackend>,
    ctx: &mut DetailedExecContext,
    slot: Slot<'_, <TieredBackend as SimBackend>::Event>,
    wait: bool,
) -> Result<Option<ExecResult>, String> {
    use celox_frontend_veryl::direct::ResumeId;
    use celox_testbench::{TB_NOW, TB_TICKS};
    let Some((mut native, transfer)) = sim.poll_testbench(wait).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let new = compile_initial_testbench(&native).ok_or("missing native testbench")?;
    let m = new
        .scheduler()
        .ok_or("missing native testbench scheduler")?;
    let backend = &mut native.backend;
    compiled::clear(backend, m);
    backend.set(m.control[TB_TICKS], ctx.current_time);
    backend.set(m.control[TB_NOW], slot.now);
    for clock in slot.clocks {
        let i = *transfer
            .clocks
            .get(&clock.event.addr())
            .ok_or("missing clock binding")?;
        let c = m.clocks[i];
        if let Some(free) = &clock.free {
            let generator = m
                .generators
                .iter()
                .find(|g| g.clock == i)
                .ok_or("missing started clock")?;
            backend.set(generator.enabled, 1u64);
            backend.set(generator.limit, free.limit.unwrap_or(u64::MAX));
            backend.set(generator.cycles, free.cycles);
            backend.set(c[3], 1u64);
        }
        backend.set(c[0], clock.next_edge);
        backend.set(c[1], clock.falling_edge.unwrap_or(0));
        backend.set(c[2], u64::from(clock.falling_edge.is_some()));
    }
    for (i, p) in m.processes.iter().enumerate() {
        let Some(pending) = &slot.waits[i] else {
            backend.set(p[0], 2u64);
            continue;
        };
        // Both kernels use the ID allocated at the original suspension.
        let id = ResumeId(sim.backend.get_as::<u16>(old.kernels()[i].resume));
        let stop = transfer.processes[i]
            .get(&id)
            .ok_or_else(|| format!("missing continuation {id:?} in process {i}"))?;
        backend.set(new.kernels()[i].resume, id.0);
        backend.set(
            p[0],
            if pending.resume_at.is_some() {
                3u64
            } else {
                1u64
            },
        );
        backend.set(p[1], pending.remaining);
        backend.set(p[2], stop.clock as u64);
        backend.set(p[3], pending.resume_at.unwrap_or(0));
        backend.set(p[4], stop.reset.map_or(0, |index| index as u64 + 1));
        if pending.remaining > 0 {
            let count = m.clocks[stop.clock][3];
            backend.set(count, backend.get_as::<u64>(count) + 1);
        }
        for frame in &stop.frames {
            for (from, to) in [frame.current, frame.limit] {
                let (value, mask) = sim.backend.get_four_state(from);
                backend.set_four_state(to, value, mask);
            }
            let singleton = frame
                .singleton
                .0
                .map_or(0, |s| sim.backend.get_as::<u64>(s));
            backend.set(frame.singleton.1, singleton);
            // The sole iteration of an inclusive maximum-bound range
            // is still live until its suspended body returns.
            backend.set(frame.remaining, 1u64);
        }
        for ((_, saved), &local) in m.locals[i].iter().zip(&transfer.private) {
            let (value, mask) = &slot.locals[i][local];
            backend.set_four_state(*saved, value.clone(), mask.clone());
        }
    }
    sim.install_testbench(native, transfer)
        .map_err(|e| e.to_string())?;
    let result = compiled::run(
        sim,
        &new,
        ctx,
        ctx.scheduler_time.is_none(),
        compiled::Entry::Resume,
    )
    .ok_or("missing native scheduler entry")?;
    sim.heap_safepoint();
    Ok(Some(result))
}

#[cfg(all(test, hotspot_jit))]
mod tests {
    use super::*;
    fn check(design: &celox_test_suite::Design, at: u64, limit: Option<u64>) -> u64 {
        execute(design, at, limit).0
    }

    fn execute(design: &celox_test_suite::Design, at: u64, limit: Option<u64>) -> (u64, Host) {
        let sources = design
            .sources
            .iter()
            .map(|s| (s.text.as_str(), s.path.as_path()))
            .collect();
        let builder = Simulator::from_sources(sources, &design.top)
            .four_state(design.four_state)
            .hotspot_jit(true)
            .direct_jit(true);
        let run = builder.build_tiered_testbench(true).unwrap().unwrap();
        assert!(run.sim.backend.is_direct());
        assert!(run.sim.has_testbench_compiler());
        let (mut sim, result) = run.execute(limit, true, Some(at));
        assert_eq!(result.result, TestResult::Pass);
        assert_eq!(result.tick_limit_reached, limit.is_some());
        assert!(sim.is_compiled());
        assert!(sim.tiered_execution_stats().compiled_evaluations > 0);
        let timing = sim.finish_tiered_execution_timing().unwrap();
        assert_eq!(timing.promotion().unwrap().tick, Some(at));
        assert_eq!(timing.finish_tick(), Some(result.ticks));
        (result.ticks, sim)
    }

    #[test]
    fn shared_clock() {
        case("concurrent_initial::shared_clock");
    }
    #[test]
    fn control_flow() {
        case("concurrent_initial::control_flow");
    }
    #[test]
    fn clock_periods() {
        case("concurrent_initial::clock_periods");
    }
    #[test]
    fn reset_only_clock() {
        case("concurrent_initial::reset_only_clock");
    }
    #[test]
    fn simultaneous_edges() {
        case("concurrent_initial::simultaneous_edges");
    }
    #[test]
    fn reset() {
        case("concurrent_initial::reset");
    }
    #[test]
    fn reset_between_edges() {
        case("concurrent_initial::reset_between_edges");
    }
    #[test]
    fn hierarchy() {
        case("concurrent_initial::hierarchy");
    }
    #[test]
    fn mixed_edges() {
        case("concurrent_initial::mixed_edges");
    }
    #[test]
    fn gated_drive() {
        case("concurrent_initial::gated_drive");
    }
    #[test]
    fn queue() {
        case("tb_queue::shared_processes");
    }

    #[test]
    fn clock_start_does_not_restart_the_limit_or_need_a_waiter() {
        let source = r#"
            #[test(Top)] module Top {
                inst clk: $tb::clock_gen;
                var n: u32;
                always_ff (clk) {
                    n += 1;
                    // Both reads see the value before this edge.
                    if n == 4 { $finish(); }
                }
                initial { clk.start(5); }
            }"#;
        let design = celox_test_suite::Design::new(source, "Top");
        for at in [1, 3, 4] {
            assert_eq!(check(&design, at, None), 5);
        }
        assert_eq!(check(&design, 2, Some(4)), 4);
        let short = source.replace("start(5)", "start(3)");
        let run = Simulator::builder(&short, "Top")
            .hotspot_jit(true)
            .direct_jit(true)
            .build_tiered_testbench(true)
            .unwrap()
            .unwrap();
        let (sim, result) = run.execute(None, true, Some(2));
        assert!(sim.is_compiled());
        assert_eq!(result.ticks, 3);
        assert!(
            matches!(result.result,TestResult::Fail(ref m) if m.contains("cycle limit of 3")),
            "{result:?}"
        );
    }

    #[test]
    fn switching_preserves_the_open_trace_across_clock_edges() {
        let source = r#"
            #[test(Top)] module Top {
                inst clk: $tb::clock_gen;
                var count: u32;
                var done: logic;
                always_ff (clk) { count += 1; }
                initial {
                    done = 0;
                    clk.next(8);
                    $assert(count == 8);
                    done = 1;
                    $finish();
                }
            }"#;
        let dir = tempfile::tempdir().unwrap();
        for four in [false, true] {
            let trace = |switch| {
                let path = dir.path().join("clock.vcd");
                let run = Simulator::builder(source, "Top")
                    .four_state(four)
                    .hotspot_jit(true)
                    .direct_jit(true)
                    .vcd(&path)
                    .build_tiered_testbench(true)
                    .unwrap()
                    .unwrap();
                let (mut sim, result) = run.execute(None, true, switch);
                assert_eq!(result.result, TestResult::Pass);
                assert_eq!(sim.is_compiled(), switch.is_some());
                sim.flush_vcd().unwrap();
                drop(sim);
                let text = std::fs::read_to_string(&path).unwrap();
                std::fs::remove_file(path).unwrap();
                assert!(text.contains(" count $end"), "{text}");
                let end = text
                    .split_once("#16\n")
                    .unwrap_or_else(|| panic!("missing final step {four} {switch:?}: {text}"))
                    .1;
                assert!(end.starts_with('1'), "{text}");
                assert!(
                    text.lines().filter(|line| line.starts_with('#')).count() >= 8,
                    "{text}"
                );
                text[text.find("$version").unwrap()..].to_owned()
            };
            let expected = trace(None);
            for at in [1, 3, 7] {
                assert_eq!(trace(Some(at)), expected, "four={four} at={at}");
            }
        }
    }

    #[test]
    fn later_start_and_shared_wait_advance_each_clock_once() {
        let source = r#"
            #[test(Top)] module Top {
                inst clk: $tb::clock_gen;
                inst other: $tb::clock_gen;
                var n: u32;
                always_ff (clk) { n += 1; }
                initial {
                    other.next(2);
                    clk.start(5);
                    clk.next(2);
                    other.next(2);
                    $assert(n == 4);
                    $finish();
                }
            }"#;
        let design = celox_test_suite::Design::new(source, "Top");
        for at in [1, 2, 3, 4, 5, 6] {
            assert_eq!(check(&design, at, None), 6);
        }
    }

    #[test]
    fn suspended_function_calls_keep_their_arguments() {
        let source = r#"
            #[test(Top)] module Top {
                inst clk: $tb::clock_gen;
                inst rst: $tb::reset_gen(clk);
                var ticks: u32;
                always_ff (clk) { ticks += 1; }
                function reset_for(n: input logic<32>) {
                    rst.assert(n);
                    clk.next(n);
                }
                initial {
                    reset_for(2);
                    reset_for(3);
                    $assert(ticks == 10);
                    $finish();
                }
            }"#;
        let design = celox_test_suite::Design::new(source, "Top");
        for at in [1, 3, 4, 6, 8, 10] {
            assert_eq!(check(&design, at, None), 10);
        }
    }

    #[test]
    fn suspended_calls_of_the_same_function_have_private_values() {
        let source = r#"
            #[test(Top)] module Top {
                inst clk: $tb::clock_gen;
                var ticks: u32;
                always_ff (clk) { ticks += 1; }
                function check_tick(n: input logic<32>) {
                    clk.next(n);
                    $assert(ticks == n);
                }
                initial { check_tick(2); }
                initial { check_tick(5); $finish(); }
            }"#;
        for four in [false, true] {
            let design = celox_test_suite::Design::new(source, "Top").four_state(four);
            for at in [1, 2, 4] {
                assert_eq!(check(&design, at, None), 5);
            }
        }
    }

    #[test]
    fn empty_blocks_do_not_renumber_later_kernels() {
        let source = r#"
            #[test(Idle)] module Idle { initial {} }
            #[test(Active)] module Active {
                inst clk: $tb::clock_gen;
                initial { clk.next(3); $finish(); }
            }
            #[test(Top)] module Top {
                inst z: Idle;
                inst a: Active;
                initial {}
            }"#;
        assert_eq!(
            check(&celox_test_suite::Design::new(source, "Top"), 2, None),
            3
        );
    }

    #[test]
    fn specialized_siblings_keep_distinct_values_and_waits() {
        let source = r#"
            #[test(Leaf)] module Leaf #(param N: u32 = 1,) {
                inst clk: $tb::clock_gen;
                var seen: logic<32>;
                initial {
                    seen = N;
                    for _j in 0..3 {
                        clk.next(1);
                        seen += N;
                    }
                    $assert(seen == 4 * N);
                }
            }
            #[test(Branch)] module Branch {
                inst z: Leaf #(N: 7);
                inst a: Leaf #(N: 2);
            }
            #[test(Top)] module Top {
                inst clk: $tb::clock_gen;
                inst z: Branch;
                inst a: Branch;
                initial {
                    clk.next(5);
                    $assert(a.z.seen == 28);
                    $assert(z.a.seen == 8);
                    $finish();
                }
            }"#;
        for four in [false, true] {
            let design = celox_test_suite::Design::new(source, "Top").four_state(four);
            for at in [1, 2, 3, 4] {
                assert_eq!(check(&design, at, None), 5);
            }
        }
    }

    #[test]
    fn interleaved_generate_instances_keep_their_own_state() {
        // A traversal by port group would assign left[1] the ID of
        // right[0]. Equal widths make this a silent state swap.
        let source = r#"
            #[test(Leaf)] module Leaf #(param N: u32 = 1,) {
                inst clk: $tb::clock_gen;
                var seen: logic<16>;
                initial {
                    seen = N;
                    clk.next(2);
                    $assert(seen == N);
                    seen += 1;
                    clk.next(2);
                    $assert(seen == N + 1);
                }
            }
            #[test(Group)] module Group {
                for i in 0..3: copies {
                    inst left: Leaf #(N: i + 1);
                    inst right: Leaf #(N: i + 8);
                }
            }
            #[test(Top)] module Top {
                inst clk: $tb::clock_gen;
                inst first: Group;
                inst second: Group;
                initial { clk.next(5); $finish(); }
            }"#;
        for source in [
            source.to_owned(),
            source.replace("logic<16>", "logic<N + 4>"),
        ] {
            for four in [false, true] {
                let design = celox_test_suite::Design::new(&source, "Top").four_state(four);
                let sources = design
                    .sources
                    .iter()
                    .map(|s| (s.text.as_str(), s.path.as_path()))
                    .collect();
                let native = Simulator::from_sources(sources, &design.top)
                    .four_state(four)
                    .compile_native()
                    .unwrap();
                // Assignment notifications and settles can be elided by the
                // native compiler. Neither wait may depend on those calls.
                for at in [1, 2, 3, 4] {
                    let (ticks, sim) = execute(&design, at, None);
                    assert_eq!(ticks, 5);
                    sim.backend
                        .assert_native_image(native.program_image().code_image());
                }
            }
        }
    }

    #[test]
    fn nested_loops_preserve_live_frame_state_and_unknowns() {
        let source = r#"
            #[test(Top)] module Top {
                inst clk: $tb::clock_gen;
                var sum: i32;
                var wide: logic<129>;
                initial {
                    wide = 'x;
                    sum = 0;
                    for i in 1..=2 {
                        for j in 0..3 {
                            clk.next(1);
                            sum += i * 10 + j;
                        }
                    }
                    $assert(sum == 96);
                    $assert($isunknown(wide));
                    $finish();
                }
            }"#;
        let design = celox_test_suite::Design::new(source, "Top").four_state(true);
        for at in [1, 3, 5, 6] {
            assert_eq!(check(&design, at, None), 6);
        }
    }

    fn case(name: &str) {
        let design = celox_test_suite::veryl::case(name).unwrap().design();
        let ticks = check(&design, 1, None);
        for at in 2..=ticks {
            assert_eq!(check(&design, at, None), ticks);
        }
    }
}
