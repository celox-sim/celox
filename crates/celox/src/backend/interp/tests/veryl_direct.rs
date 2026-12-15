//! Compare the direct interpreter with the existing interpreter's treatment
//! of selected words, partially out-of-bounds parts and clock generators.

use super::*;

#[test]
fn direct_veryl_loop_break_precedes_the_progress_check() {
    let source = "module Top (
        start: input logic<32>, count: input logic<32>,
        stop: input logic, hits: output logic<32>,
    ) {
        always_comb {
            hits = 0;
            for i in start..count step *= 2 {
                hits += 1;
                if stop { break; }
                hits += 2;
            }
        }
    }";
    let mut sim = crate::Simulator::builder(source, "Top")
        .build_interpreter()
        .unwrap();
    assert!(sim.backend.direct.is_some());
    sim.set(sim.signal("start"), 0u32);
    sim.set(sim.signal("count"), 4u32);
    sim.set(sim.signal("stop"), 1u8);
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("hits")), 1u32.into());
    sim.set(sim.signal("stop"), 0u8);
    assert_eq!(
        sim.eval_comb().unwrap_err(),
        SimulatorErrorCode::DetectedTrueLoop
    );
}

#[test]
fn direct_veryl_signed_counter_uses_the_full_continuation_bound() {
    let source = "module Top (
        start: input signed logic<32>, bound: input signed logic<128>,
        hits: output logic<32>, last: output signed logic<32>,
    ) {
        always_comb {
            hits = 0;
            last = 0;
            for i in start..=bound step ^= 2147483648 {
                hits += 1;
                last = i;
                if i == 2147483640 { break; }
            }
        }
    }";
    let mut sim = crate::Simulator::builder(source, "Top")
        .build_interpreter()
        .unwrap();
    assert!(sim.backend.direct.is_some());
    sim.set(sim.signal("start"), (-8i32) as u32);
    sim.set_wide(sim.signal("bound"), BigUint::from(1u8) << 96usize);
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("hits")), 2u32.into());
    assert_eq!(sim.get(sim.signal("last")), 0x7fff_fff8u32.into());
}

#[test]
fn direct_veryl_array_accesses_match_scheduled_interpretation() {
    let source = "module Top (
        clk: input clock, i: input logic<2>, j: input logic<7>,
        d: input logic<70>, q: output logic<70>, y: output logic<4>
    ) {
        var mem: logic<70>[3];
        always_ff (clk) { mem[i] = d; }
        assign q = mem[i];
        assign y = mem[i][j-:4];
    }";
    for four_state in [false, true] {
        let build = || crate::Simulator::builder(source, "Top").four_state(four_state);
        let mut direct = build().build_interpreter().unwrap();
        // Registering a transform requests the scheduled representation.
        let mut reference = build().transform_sir(|_| {}).build_interpreter().unwrap();
        assert!(direct.backend.direct.is_some());
        assert!(reference.backend.direct.is_none());
        for (row, bit) in [(1u8, 0u8), (0, 69), (2, 23), (3, 2), (0, 71)] {
            let sample = |sim: &mut crate::Simulator<InterpBackend>| {
                let i = sim.signal("i");
                let j = sim.signal("j");
                let d = sim.signal("d");
                let value = (BigUint::from(1u8) << 69usize) | BigUint::from(bit + 1);
                sim.modify(|io| {
                    io.set(i, row);
                    io.set(j, bit);
                    io.set_four_state(d, value, BigUint::default());
                })
                .unwrap();
                sim.tick(sim.event("clk")).unwrap();
                (
                    sim.get_four_state(sim.signal("q")),
                    sim.get_four_state(sim.signal("y")),
                )
            };
            assert_eq!(
                sample(&mut direct),
                sample(&mut reference),
                "row={row}, bit={bit}, four_state={four_state}"
            );
        }
    }
}

#[test]
fn direct_veryl_initial_processes_share_clock_edges() {
    let source = "module Counter (clk: input clock, rst: input reset, count: output logic<8>) {
        always_ff {
            if_reset { count = 0; }
            else { count += 1; }
        }
    }
    #[test(Top)]
    module Top {
        inst clk: $tb::clock_gen;
        inst rst: $tb::reset_gen(clk);
        var count: logic<8>;
        inst dut: Counter (clk, rst, count);
        initial {
            clk.next(4);
            $assert(count == 8'd2);
            $finish();
        }
        initial { rst.assert(2); }
    }";
    let mut reference = crate::Simulator::builder(source, "Top")
        .four_state(true)
        .transform_sir(|_| {})
        .build_interpreter()
        .unwrap();
    let tb = crate::testbench::compile_initial_testbench(&reference).unwrap();
    assert!(matches!(
        crate::testbench::run_compiled_testbench_to_finish(&mut reference, &tb),
        crate::testbench::TestResult::Pass
    ));
    let expected = reference.get(reference.signal("count"));
    // The CLI and cycle-based host API use this testbench binding.
    let mut host = crate::Simulator::builder(source, "Top")
        .four_state(true)
        .build_interpreter()
        .unwrap();
    assert!(host.backend.direct.is_some());
    let tb = crate::testbench::compile_initial_testbench(&host).unwrap();
    assert_eq!(
        crate::testbench::run_compiled_testbench_to_finish(&mut host, &tb),
        crate::testbench::TestResult::Pass
    );
    assert_eq!(host.get(host.signal("count")), expected);
    let mut direct = crate::Simulation::builder(source, "Top")
        .four_state(true)
        .build_interpreter()
        .unwrap();
    assert!(direct.simulator.backend.direct.is_some());
    direct.run_until(20).unwrap();
    assert!(direct.is_finished());
    assert_eq!(direct.time(), 8);
    assert_eq!(direct.get(direct.signal("count")), expected);
}

#[test]
fn direct_veryl_cycle_host_checks_assertions_after_settling() {
    let source = "#[test(Top)]
        module Top {
            var x: bit<8>;
            var y: bit<8>;
            assign y = x + 1;
            initial { x = 4; $assert(y == 8'd6); $finish(); }
        }";
    for expected in [5, 6] {
        let code = source.replace("8'd6", &format!("8'd{expected}"));
        let mut sim = crate::Simulator::builder(&code, "Top")
            .build_interpreter()
            .unwrap();
        assert!(sim.backend.direct.is_some());
        let tb = crate::testbench::compile_initial_testbench(&sim).unwrap();
        let result = crate::testbench::run_compiled_testbench_to_finish(&mut sim, &tb);
        assert_eq!(matches!(result, crate::TestResult::Pass), expected == 5);
        assert_eq!(sim.get(sim.signal("y")), 5u8.into());
    }
}

#[test]
fn direct_veryl_waiter_joins_an_active_clock() {
    for cycles in [1, 2] {
        let source = format!(
            "module Counter (clk: input clock, count: output bit<8>) {{
            always_ff (clk) {{ count += 1; }}
        }}
        #[test(Top)]
        module Top {{
            inst slow: $tb::clock_gen #(period: 5);
            inst fast: $tb::clock_gen #(period: 2);
            var count: bit<8>;
            inst dut: Counter (clk: slow, count);
            initial {{ slow.next(3); }}
            initial {{ fast.next({cycles}); slow.next(3); $assert(count == 8'd4); $finish(); }}
        }}"
        );
        let mut reference = crate::Simulator::builder(&source, "Top")
            .four_state(true)
            .transform_sir(|_| {})
            .build_interpreter()
            .unwrap();
        let tb = crate::testbench::compile_initial_testbench(&reference).unwrap();
        assert!(matches!(
            crate::testbench::run_compiled_testbench_to_finish(&mut reference, &tb),
            crate::testbench::TestResult::Pass
        ));
        let mut direct = crate::Simulation::builder(&source, "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
        assert!(direct.simulator.backend.direct.is_some());
        direct.run_until(25).unwrap();
        assert!(direct.is_finished());
        assert_eq!(direct.time(), 20);
        assert_eq!(
            direct.get(direct.signal("count")),
            reference.get(reference.signal("count"))
        );
    }
}

#[test]
fn direct_veryl_function_snapshots_its_argument_before_the_body() {
    let source = "module Top (a: input logic<8>, y: output logic<8>) {
        function add (x: input logic<8>) -> logic<8> {
            if x == 8'd255 { return 0; }
            return x + 1;
        }
        always_comb { y = add(a); }
    }";
    let mut sim = crate::Simulator::builder(source, "Top")
        .build_interpreter()
        .unwrap();
    assert!(sim.backend.direct.is_some());
    for (a, y) in [(7u8, 8u8), (255, 0), (10, 11)] {
        sim.set(sim.signal("a"), a);
        assert_eq!(sim.get(sim.signal("y")), y.into());
    }
}

#[test]
fn direct_veryl_assert_continue_reports_failure_and_finishes_the_body() {
    let source = "#[test(Top)]
        module Top {
            var x: bit<8>;
            initial { x = 1; $assert_continue(x == 2); x = 3; $finish(); }
        }";
    let mut sim = crate::Simulator::builder(source, "Top")
        .build_interpreter()
        .unwrap();
    assert!(sim.backend.direct.is_some());
    let tb = crate::testbench::compile_initial_testbench(&sim).unwrap();
    let result = crate::testbench::run_compiled_testbench_to_finish(&mut sim, &tb);
    assert!(matches!(result, crate::TestResult::Fail(_)));
    assert_eq!(sim.get(sim.signal("x")), 3u8.into());
}

#[test]
fn direct_ff_call_uses_updated_index_for_copy_out_and_samples_other_blocks_once() {
    let source = "module Top (
        clk: input clock,
        index: output logic,
        sampled: output logic,
        words: output logic<8>[2],
    ) {
        function put (written: output logic<8>) {
            index = 1'b1;
            written = 8'ha5;
        }
        always_ff (clk) { put(words[index]); }
        always_ff (clk) { sampled = index; }
    }";
    let mut sim = crate::Simulator::builder(source, "Top")
        .allow_always_ff_function_effects(true)
        .build_interpreter()
        .unwrap();
    assert!(sim.backend.direct.is_some());
    let clk = sim.event("clk");
    sim.tick(clk).unwrap();
    assert_eq!(sim.get(sim.signal("sampled")), 0u8.into());
    assert_eq!(sim.get(sim.signal("words")), 0xa500u16.into());
    sim.tick(clk).unwrap();
    assert_eq!(sim.get(sim.signal("sampled")), 1u8.into());
}

#[test]
fn direct_float_ports_round_after_arithmetic_and_preserve_precision() {
    let source = "module Child(a: input f64, q: output f64) {
        assign q = a + 0.5;
    }
    module Top(a: input i32, q: output i32, narrow: output i32) {
        inst child: Child(a: a, q: q);
        assign narrow = (a as f32) as i32;
    }";
    let mut sim = crate::Simulator::builder(source, "Top")
        .build_interpreter()
        .unwrap();
    assert!(sim.backend.is_direct());
    sim.set(sim.signal("a"), 16_777_217u32);
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("q")), 16_777_218u32.into());
    assert_eq!(sim.get(sim.signal("narrow")), 16_777_216u32.into());
}

#[test]
fn direct_latch_keeps_the_previous_value_until_an_input_change() {
    let mut sim = crate::Simulator::builder(
        "module Top(d: input logic<8>, q: output logic<8>) {
            var prior: logic<8>;
            always_comb { q = prior; prior = d; }
        }",
        "Top",
    )
    .allow_inferred_latches(true)
    .build_interpreter()
    .unwrap();
    assert!(sim.backend.is_direct());
    sim.set(sim.signal("d"), 5u8);
    sim.eval_comb().unwrap();
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("q")), 0u8.into());
    sim.set(sim.signal("d"), 9u8);
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("q")), 5u8.into());
}

#[test]
fn direct_veryl_power_uses_the_exponents_cast_sign() {
    let source = "module Top(x: input logic<8>, n: input u32, q: output logic<8>) {
        assign q = x ** (n as i32);
    }";
    let mut sim = crate::Simulator::builder(source, "Top")
        .build_interpreter()
        .unwrap();
    assert!(sim.backend.is_direct());
    sim.set(sim.signal("x"), 3u8);
    sim.set(sim.signal("n"), u32::MAX);
    sim.eval_comb().unwrap();
    assert_eq!(sim.get_as::<u8>(sim.signal("q")), 0);
}

#[test]
fn direct_static_wiring_follows_only_the_selected_field() {
    let sources = [
        "module Top(i: input logic, o: output logic) {
            var a: logic<2>;
            assign a[0] = a[1];
            assign a[1] = i;
            assign o = a[0];
        }",
        "module Child(a: input logic<2>, lo: output logic) { assign lo = a[1]; }
        module Top(i: input logic, o: output logic) {
            var v: logic<2>;
            var lo: logic;
            inst c: Child(a: v, lo);
            assign v = {i, lo};
            assign o = v[0];
        }",
    ];
    for source in sources {
        let mut sim = crate::Simulator::builder(source, "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
        assert!(sim.backend.is_direct(), "{source}");
        for (bits, mask) in [(1u8, 0u8), (0, 1), (1, 1), (0, 0)] {
            sim.set_four_state(sim.signal("i"), bits.into(), mask.into());
            sim.eval_comb().unwrap();
            assert_eq!(
                sim.get_four_state(sim.signal("o")),
                (bits.into(), mask.into())
            );
        }
    }
}

#[test]
fn direct_function_inout_copies_inputs_before_the_body() {
    let source = "module Top(i: input logic<8>, o: output logic<8>) {
        function update(value: inout logic<8>, snapshot: input logic<8>) {
            value += 1;
            value += snapshot;
        }
        always_comb {
            o = i;
            update(o, o);
        }
    }";
    let mut sim = crate::Simulator::builder(source, "Top")
        .build_interpreter()
        .unwrap();
    assert!(sim.backend.is_direct());
    sim.set(sim.signal("i"), 3u8);
    sim.eval_comb().unwrap();
    assert_eq!(sim.get_as::<u8>(sim.signal("o")), 7);
}
