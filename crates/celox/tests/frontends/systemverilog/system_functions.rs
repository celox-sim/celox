use super::*;

#[test]
fn retained_calls_report_only_on_input_changes() {
    let source = r#"module Top(input bit en, d, spare, output bit q, copy);
        function static bit held(input bit enable, value);
            $display("called");
            if (enable) held = value;
        endfunction
        assign q = held(en,d);
        assign copy = spare;
    endmodule"#;
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("held.sv"))], "Top")
        .four_state(true)
        .build_interpreter()
        .unwrap();
    let en = sim.signal("en");
    let d = sim.signal("d");
    let spare = sim.signal("spare");
    let q = sim.signal("q");
    bare(sim.drain_runtime_events());
    for (enable, value, other, count) in
        [(1u8, 1u8, 0u8, 1), (1, 1, 1, 0), (0, 0, 1, 1), (0, 0, 0, 0)]
    {
        sim.modify(|io| {
            io.set(en, enable);
            io.set(d, value);
            io.set(spare, other);
        })
        .unwrap();
        assert_eq!(bare(sim.drain_runtime_events()).len(), count);
        assert_eq!(sim.get(q), BigUint::from(1u8));
    }
}

#[test]
fn clocked_deferred_reports_run_after_the_rest_of_the_procedure() {
    for region in ["#0", "final"] {
        let source = format!(
            r#"module Top(input bit clk, ok, output bit done);
            always_ff @(posedge clk) begin
                assert {region} (ok) else $fatal(1, "bad");
                done <= 1;
            end
        endmodule"#
        );
        let mut sim = Simulator::from_sv_sources(vec![(&source, Path::new("deferred.sv"))], "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
        let done = sim.signal("done");
        let clk = sim.event("clk");
        assert!(sim.tick(clk).is_err());
        assert_eq!(sim.get(done), BigUint::from(1u8), "{region}");
    }
}

#[test]
fn second_clock_edge_flushes_untaken_deferred_actions() {
    for region in ["#0", "final"] {
        let source = format!(
            r#"`timescale 1ns/1ns
            module Top;
                bit clk, skip;
                initial begin
                    #1 clk = 1;
                    #0 clk = 0;
                    skip = 1;
                    #0 clk = 1;
                end
                always_ff @(posedge clk) begin
                    if (!skip) assert {region} (0) else $fatal(1, "flushed");
                    $display("edge %0d",skip);
                end
            endmodule"#
        );
        let build = || {
            celox::Simulation::from_sv_sources(vec![(&source, Path::new("flush_ff.sv"))], "Top")
                .four_state(false)
        };
        fn check<B: celox::SimBackend>(mut sim: celox::Simulation<B>) {
            sim.run_until(2).unwrap();
            assert_eq!(
                bare(sim.drain_runtime_events()),
                vec![
                    celox::RuntimeEvent::Display {
                        message: b"edge 0".to_vec()
                    },
                    celox::RuntimeEvent::Display {
                        message: b"edge 1".to_vec()
                    },
                ]
            );
        }
        check(build().build_cranelift().unwrap());
        check(build().build_interpreter().unwrap());
        check(build().build_tiered().unwrap());
    }
}

#[test]
fn veryl_assert_unknown_conditions_are_eager_on_interpreter() {
    for process in ["always_comb", "always_ff @(posedge clk)"] {
        let source = format!(
            r#"
            module Top(input logic clk, enabled, input logic [1:0] condition);
              function automatic int message_value();
                $display("inside");
                return 7;
              endfunction
              {process} if (enabled)
                $assert_continue(condition, "value=%0d", message_value());
            endmodule
        "#
        );
        let mut sim = Simulator::from_sv_sources(
            vec![(&source, Path::new("veryl_assert_unknown.sv"))],
            "Top",
        )
        .four_state(true)
        .build_interpreter()
        .unwrap();
        bare(sim.drain_runtime_events());
        let enabled = sim.signal("enabled");
        let condition = sim.signal("condition");
        sim.modify(|io| {
            io.set(enabled, 1u8);
            io.set_four_state(condition, BigUint::from(2u8), BigUint::from(1u8));
        })
        .unwrap();
        if process.starts_with("always_ff") {
            sim.tick(sim.event("clk")).unwrap();
        }
        assert_eq!(
            bare(sim.drain_runtime_events()),
            vec![celox::RuntimeEvent::Display {
                message: b"inside".to_vec()
            },]
        );
        sim.modify(|io| {
            io.set_four_state(condition, BigUint::from(0u8), BigUint::from(1u8));
        })
        .unwrap();
        if process.starts_with("always_ff") {
            sim.tick(sim.event("clk")).unwrap();
        }
        assert_eq!(
            bare(sim.drain_runtime_events()),
            vec![
                celox::RuntimeEvent::Display {
                    message: b"inside".to_vec()
                },
                celox::RuntimeEvent::Report(celox::Report::new(
                    celox::Severity::Error,
                    b"value=7".to_vec()
                )),
            ]
        );
    }
}

const URANDOM_COMB_SOURCE: &str = r#"
    module Top(input int seed, output int unsigned value, reference);
      always_comb value = $urandom(seed);
      always_comb reference = $urandom(17);
    endmodule
"#;

#[test]
fn urandom_comb_runs_next_to_an_initial_process_on_interpreter_and_tiered() {
    const SOURCE: &str = r#"
        module Top(input int seed, output int unsigned value, reference);
          initial $display("initial");
          always_comb value = $urandom(seed);
          always_comb reference = $urandom(17);
        endmodule
    "#;
    fn check<B: celox::SimBackend>(mut sim: celox::Simulation<B>) {
        sim.run_until(0).unwrap();
        let value = sim.signal("value");
        assert_ne!(sim.get(value), 0u8.into());
        let seed = sim.signal("seed");
        sim.modify(|io| io.set(seed, 17u8)).unwrap();
        assert_eq!(sim.get(value), sim.get(sim.signal("reference")));
        assert_eq!(
            bare(sim.drain_runtime_events()),
            vec![celox::RuntimeEvent::Display {
                message: b"initial".to_vec()
            }]
        );
    }
    let builder = || {
        celox::Simulation::from_sv_sources(vec![(SOURCE, Path::new("random_initial.sv"))], "Top")
            .four_state(true)
    };
    check(builder().build_interpreter().unwrap());
    check(builder().build_tiered().unwrap());
}

#[test]
fn urandom_initial_extends_signed_seed_values() {
    let mut sim = initial_simulation(
        r#"
        module Top(output logic ok);
          byte narrow;
          int wide;
          int unsigned a, b;
          initial begin
            ok = 1;
            for (int i = -128; i < 128; i++) begin
              narrow = i; wide = i;
              a = $urandom(narrow); b = $urandom(wide);
              ok &= a == b;
            end
          end
        endmodule
    "#,
    );
    sim.step().unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

sv_backends! {
    fn urandom_sibling_default_streams_have_independent_state(sim) {
        @setup { let source = r#"
            module Child(input logic clk, output int unsigned value);
              always_ff @(posedge clk) value <= $urandom;
            endmodule
            module Top(input logic clk_a, clk_b, output int unsigned a, b);
              Child left(clk_a, a);
              Child right(clk_b, b);
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("random_siblings.sv"))], "Top").four_state(false);
        let a = sim.signal("a");
        let b = sim.signal("b");
        sim.tick(sim.event("clk_a")).unwrap();
        let first = sim.get(a);
        assert_eq!(sim.get(b), 0u8.into());
        sim.tick(sim.event("clk_b")).unwrap();
        assert_eq!(sim.get(b), first);
        sim.tick(sim.event("clk_a")).unwrap();
        let second = sim.get(a);
        assert_ne!(first, second);
        assert_eq!(sim.get(b), first);
        sim.tick(sim.event("clk_b")).unwrap();
        assert_eq!(sim.get(b), second);
    }

    fn urandom_comb_runs_untimed(sim) {
        @setup { let source = URANDOM_COMB_SOURCE; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("random_comb.sv"))], "Top").four_state(true);
        let value = sim.signal("value");
        let seed = sim.signal("seed");
        assert_ne!(sim.get(value), 0u8.into());
        sim.modify(|io| io.set(seed, 17u8)).unwrap();
        assert_eq!(sim.get(value), sim.get(sim.signal("reference")));
        let saved = sim.checkpoint().unwrap();
        let first = sim.get(value);
        sim.modify(|io| io.set(seed, 23u8)).unwrap();
        assert_ne!(sim.get(value), first);
        sim.restore(&saved).unwrap();
        sim.eval_comb().unwrap();
        assert_eq!(sim.get(value), first);
        assert!(bare(sim.drain_runtime_events()).is_empty());
    }

    fn scope_randomize_preserves_four_state_storage_and_checkpoint(sim) {
        @setup { let source = r#"
            module Top(input bit clk, output logic signed [2048:0] value);
                always @(posedge clk) void'(std::randomize(value));
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("randomize_checkpoint.sv"))], "Top").four_state(true);
        let clk = sim.event("clk");
        let value = sim.signal("value");
        let saved = sim.checkpoint().unwrap();
        sim.tick(clk).unwrap();
        let (first, mask) = sim.get_four_state(value);
        assert_eq!(mask, 0u8.into());
        assert!(first.bits() > 2000, "upper words must receive random bits");
        sim.tick(clk).unwrap();
        let second = sim.get(value);
        assert_ne!(first, second);
        sim.restore(&saved).unwrap();
        sim.tick(clk).unwrap();
        assert_eq!(sim.get(value), first);
        sim.tick(clk).unwrap();
        assert_eq!(sim.get(value), second);
    }

    fn urandom_comb_uses_only_process_activations(sim) {
        @setup { let source = r#"
            module Top(input logic trigger, unrelated, reseed, output int unsigned value, next_value, replay, expected);
              function automatic int unsigned draw(); return $urandom; endfunction
              always_comb begin
                if (trigger) begin
                  if (reseed) value = $urandom(17);
                  else value = draw();
                  next_value = draw();
                end else begin value = 0; next_value = 0; end
              end
              always_comb begin
                replay = $urandom(17);
                replay = draw();
                expected = draw();
              end
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("random_comb.sv"))], "Top").four_state(true);
        let value = sim.signal("value");
        let next_value = sim.signal("next_value");
        let trigger = sim.signal("trigger");
        let reseed = sim.signal("reseed");
        sim.modify(|io| { io.set(trigger, 1u8); io.set(reseed, 1u8); }).unwrap();
        let seeded = sim.get(value);
        let second = sim.get(next_value);
        assert_eq!(second, sim.get(sim.signal("replay")));
        for bit in [1u8, 0, 1] {
            sim.set(sim.signal("unrelated"), bit);
            sim.eval_comb().unwrap();
            assert_eq!(sim.get(value), seeded);
            assert_eq!(sim.get(next_value), second);
        }
        let checkpoint = sim.checkpoint().unwrap();
        let file = sim.save_state().unwrap();
        assert!(file.objects.iter().filter(|object| object.path.contains("urandom_state")).all(|object| object.role == celox_runtime::StateRole::State));
        sim.modify(|io| io.set(reseed, 0u8)).unwrap();
        let third = sim.get(value);
        assert_eq!(third, sim.get(sim.signal("expected")));
        let fourth = sim.get(next_value);
        sim.restore(&checkpoint).unwrap();
        assert_eq!(sim.get(value), seeded);
        assert_eq!(sim.get(next_value), second);
        sim.modify(|io| io.set(reseed, 0u8)).unwrap();
        assert_eq!(sim.get(value), third);
        assert_eq!(sim.get(next_value), fourth);
        sim.load_state(&file).unwrap();
        assert_eq!(sim.get(value), seeded);
        assert_eq!(sim.get(next_value), second);
        sim.modify(|io| io.set(reseed, 0u8)).unwrap();
        assert_eq!(sim.get(value), third);
        assert_eq!(sim.get(next_value), fourth);
        let mut incomplete = file.clone();
        incomplete.objects.retain(|object| !object.path.contains("urandom_state"));
        assert!(sim.load_state(&incomplete).is_err());
    }

    fn urandom_comb_distinguishes_time_zero_and_function_sensitivity(sim) {
        @setup { let source = r#"
            module Top(input logic trigger, global_input, output int unsigned a, b, initial_draw, star_draw);
              function automatic int unsigned draw(input logic unused);
                if (global_input) return $urandom;
                return $urandom;
              endfunction
              always_comb a = draw(trigger);
              always @* b = draw(trigger);
              always_comb initial_draw = $urandom;
              always @* star_draw = $urandom;
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("random_sensitivity.sv"))], "Top").four_state(false);
        let a = sim.signal("a");
        let b = sim.signal("b");
        // Two-state mode runs `always @*` once at time zero, like always_comb.
        let first = sim.get(a);
        assert_ne!(first, 0u8.into());
        let first_b = sim.get(b);
        assert_ne!(first_b, 0u8.into());
        let initial_draw = sim.get(sim.signal("initial_draw"));
        assert_ne!(initial_draw, 0u8.into());
        let star_draw = sim.get(sim.signal("star_draw"));
        assert_ne!(star_draw, 0u8.into());
        let global_input = sim.signal("global_input");
        sim.modify(|io| io.set(global_input, 1u8)).unwrap();
        assert_ne!(sim.get(a), first);
        assert_eq!(sim.get(b), first_b);
        let trigger = sim.signal("trigger");
        sim.modify(|io| io.set(trigger, 1u8)).unwrap();
        assert_ne!(sim.get(b), first_b);
        assert_eq!(sim.get(sim.signal("initial_draw")), initial_draw);
        assert_eq!(sim.get(sim.signal("star_draw")), star_draw);
    }

    fn urandom_comb_tracks_static_bits_dead_branches_and_unknown_changes(sim) {
        @setup { let source = r#"
            module Top(input logic [1:0] trigger, input logic dead_input, output logic echo, output int unsigned value);
              always_comb begin
                echo = trigger[0];
                value = $urandom;
                if (0) $display("%b", dead_input);
              end
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("random_bits.sv"))], "Top").four_state(true);
        let trigger = sim.signal("trigger");
        let value = sim.signal("value");
        let dead_input = sim.signal("dead_input");
        sim.modify(|io| { io.set(trigger, 0u8); io.set(dead_input, 0u8); }).unwrap();
        let first = sim.get(value);
        sim.modify(|io| io.set(trigger, 2u8)).unwrap();
        assert_eq!(sim.get(value), first);
        sim.modify(|io| io.set_four_state(trigger, 2u8.into(), 1u8.into())).unwrap();
        let second = sim.get(value);
        assert_ne!(second, first);
        sim.eval_comb().unwrap();
        assert_eq!(sim.get(value), second);
        sim.modify(|io| io.set(dead_input, 1u8)).unwrap();
        assert_ne!(sim.get(value), second);
        assert!(bare(sim.drain_runtime_events()).is_empty());
    }

    fn urandom_comb_propagates_all_outputs_and_hierarchical_events(sim) {
        @setup { let source = r#"
            module Child(input logic enabled, input int seed, output int unsigned a, b);
              function automatic int unsigned draw(); return $urandom; endfunction
              always_comb begin
                if (enabled) begin
                  a = $urandom(seed); b = draw(); b[0] = 0;
                  $display("inside=%0d", seed);
                end else begin a = 0; b = 0; end
              end
            endmodule
            module Top(input logic clk, enabled, unrelated, input int data, output int unsigned q, b);
              int unsigned a;
              wire [31:0] adjusted = data + 1;
              Child child(enabled, adjusted, a, b);
              assign q = a ^ b;
              always_comb if (enabled) $display("observed=%0h", b);
              always_ff @(posedge clk) $display("clock");
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("random_events.sv"))], "Top").four_state(true);
        bare(sim.drain_runtime_events());
        let enabled = sim.signal("enabled");
        let data = sim.signal("data");
        sim.modify(|io| { io.set(enabled, 1u8); io.set(data, 7u8); }).unwrap();
        let first = sim.get(sim.signal("q"));
        let messages = bare(sim.drain_runtime_events());
        assert_eq!(messages.len(), 2, "{messages:?}");
        assert!(messages.contains(&celox::RuntimeEvent::Display { message: b"inside=8".to_vec() }));
        sim.modify(|io| io.set(data, 8u8)).unwrap();
        assert_ne!(sim.get(sim.signal("q")), first);
        let messages = bare(sim.drain_runtime_events());
        assert_eq!(messages.len(), 2, "{messages:?}");
        assert!(messages.contains(&celox::RuntimeEvent::Display { message: b"inside=9".to_vec() }));
        sim.set(sim.signal("unrelated"), 1u8);
        sim.eval_comb().unwrap();
        assert!(bare(sim.drain_runtime_events()).is_empty());
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(bare(sim.drain_runtime_events()), vec![celox::RuntimeEvent::Display { message: b"clock".to_vec() }]);
    }

    fn urandom_comb_notifies_only_observed_bits(sim) {
        @setup { let source = r#"
            module Static(input logic low, input logic [6:0] high, output logic [7:0] q);
              always_comb begin q[0] = low; q[7:1] = high; void'($urandom); end
              always_comb $display("static=%b", q[0]);
            endmodule
            module Dynamic(input logic low, high, input logic [2:0] index, output logic [7:0] q);
              always_comb begin
                q[0] = low; q[7:1] = 0; q[index] = high; void'($urandom);
              end
              always_comb $display("dynamic=%b", q[0]);
            endmodule
            module Array(input logic low, input logic [6:0] high, input logic [2:0] index, output logic [7:0] q);
              logic [7:0] words[0:1];
              always_comb begin
                words[0] = {high, low}; words[1] = 0;
                words[(index == 0) ? 0 : 1] = {7'b0, high[0]}; void'($urandom);
              end
              assign q = words[0];
              always_comb $display("array=%b", words[0][0]);
            endmodule
            module Top(input logic low, input logic [6:0] high, input logic [2:0] index,
                       output logic [7:0] q_static, q_dynamic, q_array);
              Static s(low, high, q_static);
              Dynamic d(low, high[0], index, q_dynamic);
              Array a(low, high, index, q_array);
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("random_observed_bits.sv"))], "Top").four_state(true);
        let low = sim.signal("low");
        let high = sim.signal("high");
        let index = sim.signal("index");
        sim.modify(|io| { io.set(low, 0u8); io.set(high, 0u8); io.set(index, 4u8); }).unwrap();
        bare(sim.drain_runtime_events());
        sim.modify(|io| io.set(high, 1u8)).unwrap();
        let events = bare(sim.drain_runtime_events());
        let array_value = sim.get(sim.signal("q_array"));
        assert!(events.is_empty(), "{events:?}; array={array_value:?}");
        assert_eq!(array_value, 2u8.into());
        sim.modify(|io| io.set(low, 1u8)).unwrap();
        let mut messages: Vec<_> = bare(sim.drain_runtime_events()).into_iter().map(|event| match event {
            celox::RuntimeEvent::Display { message } => message,
            event => panic!("unexpected event: {event:?}"),
        }).collect();
        messages.sort();
        assert_eq!(messages, vec![b"array=1".to_vec(), b"dynamic=1".to_vec(), b"static=1".to_vec()]);
        sim.modify(|io| io.set_four_state(high, 1u8.into(), 64u8.into())).unwrap();
        let events = bare(sim.drain_runtime_events());
        assert!(events.is_empty(), "{events:?}");
        sim.modify(|io| { io.set(high, 0u8); io.set(index, 5u8); }).unwrap();
        let events = bare(sim.drain_runtime_events());
        assert!(events.is_empty(), "{events:?}");
        sim.modify(|io| io.set(index, 0u8)).unwrap();
        let mut messages: Vec<_> = bare(sim.drain_runtime_events()).into_iter().map(|event| match event {
            celox::RuntimeEvent::Display { message } => message,
            event => panic!("unexpected event: {event:?}"),
        }).collect();
        messages.sort();
        assert_eq!(messages, vec![b"array=0".to_vec(), b"dynamic=0".to_vec()]);
    }

    fn urandom_checkpoint_restores_the_stream(sim) {
        @setup { let source = r#"
            module Top(input logic clk, reseed, output int unsigned value);
                always_ff @(posedge clk) begin
                    if (reseed) value <= $urandom(17);
                    else value <= $urandom;
                end
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("random_state.sv"))], "Top").four_state(true);
        let clk = sim.event("clk");
        let reseed = sim.signal("reseed");
        let value = sim.signal("value");
        sim.set(reseed, 1u8);
        sim.tick(clk).unwrap();
        sim.set(reseed, 0u8);
        let checkpoint = sim.checkpoint().unwrap();
        let mut expected = Vec::new();
        for _ in 0..4 {
            sim.tick(clk).unwrap();
            let (value, mask) = sim.get_four_state(value);
            assert_eq!(mask, 0u8.into());
            expected.push(value);
        }
        sim.restore(&checkpoint).unwrap();
        for value_expected in expected {
            sim.tick(clk).unwrap();
            assert_eq!(sim.get(value), value_expected);
        }
    }

    // Veryl extension calls emitted unchanged into SV, not SV assert statements.
    fn veryl_assert_continue_ff_captures_arguments_before_reporting(sim) {
        @setup { let source = r#"
            module Top(input logic clk, enabled, ok, output logic effect, output logic reached);
              function automatic int message_value(input logic value, output logic written);
                $display("inside=%0d", value);
                written = !value;
                return -2;
              endfunction
              always_ff @(posedge clk) begin
                reached = 0;
                effect = ok;
                if (enabled) begin
                  $assert_continue(effect, "before=%0d value=%0d after=%0d",
                                   effect, message_value(effect, effect), effect);
                  reached = 1;
                end
              end
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("veryl_assert.sv"))], "Top")
            .four_state(true);
        let enabled = sim.signal("enabled");
        let ok = sim.signal("ok");
        let clk = sim.event("clk");
        sim.set(enabled, 0u8);
        sim.set(ok, 0u8);
        sim.tick(clk).unwrap();
        assert!(bare(sim.drain_runtime_events()).is_empty());
        assert_eq!(sim.get(sim.signal("reached")), 0u8.into());
        sim.set(enabled, 1u8);
        sim.set(ok, 1u8);
        sim.tick(clk).unwrap();
        assert_eq!(sim.get(sim.signal("effect")), 0u8.into());
        assert_eq!(sim.get(sim.signal("reached")), 1u8.into());
        assert_eq!(bare(sim.drain_runtime_events()), vec![
            celox::RuntimeEvent::Display { message: b"inside=1".to_vec() },
        ]);
        sim.set(ok, 0u8);
        sim.tick(clk).unwrap();
        assert_eq!(sim.get(sim.signal("effect")), 1u8.into());
        assert_eq!(sim.get(sim.signal("reached")), 1u8.into());
        assert_eq!(bare(sim.drain_runtime_events()), vec![
            celox::RuntimeEvent::Display { message: b"inside=0".to_vec() },
            celox::RuntimeEvent::Report(celox::Report::new(celox::Severity::Error, b"before=0 value=-2 after=1".to_vec())),
        ]);
    }

    fn veryl_assert_comb_evaluates_success_message_effects(sim) {
        @setup { let source = r#"
            module Top(input logic enabled, ok, output logic effect);
              function automatic int message_value(input logic value, output logic written);
                $display("inside=%0d", value);
                written = !value;
                return -2;
              endfunction
              always_comb begin
                effect = ok;
                if (enabled)
                  $assert_continue(effect, "before=%0d value=%0d after=%0d",
                                   effect, message_value(effect, effect), effect);
              end
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("veryl_assert_comb.sv"))], "Top")
            .four_state(true);
        bare(sim.drain_runtime_events());
        let enabled = sim.signal("enabled");
        let ok = sim.signal("ok");
        sim.modify(|io| { io.set(enabled, 1u8); io.set(ok, 1u8); }).unwrap();
        assert_eq!(sim.get(sim.signal("effect")), 0u8.into());
        assert_eq!(bare(sim.drain_runtime_events()), vec![
            celox::RuntimeEvent::Display { message: b"inside=1".to_vec() },
        ]);
        sim.modify(|io| io.set(ok, 0u8)).unwrap();
        assert_eq!(sim.get(sim.signal("effect")), 1u8.into());
        assert_eq!(bare(sim.drain_runtime_events()), vec![
            celox::RuntimeEvent::Display { message: b"inside=0".to_vec() },
            celox::RuntimeEvent::Report(celox::Report::new(celox::Severity::Error, b"before=0 value=-2 after=1".to_vec())),
        ]);
        sim.modify(|io| io.set(enabled, 0u8)).unwrap();
        assert_eq!(sim.get(sim.signal("effect")), 0u8.into());
        assert!(bare(sim.drain_runtime_events()).is_empty());
    }

    fn veryl_assert_fatal_ff_evaluates_messages_and_stops_only_on_failure(sim) {
        @setup { let source = r#"
            module Top(input logic clk, ok, output logic reached);
              function automatic int message_value();
                $display("inside");
                return -2;
              endfunction
              always_ff @(posedge clk) begin
                reached = 0;
                $assert(ok, "value=%0d", message_value());
                reached = 1;
              end
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("veryl_assert_fatal.sv"))], "Top");
        let ok = sim.signal("ok");
        let clk = sim.event("clk");
        sim.set(ok, 1u8);
        sim.tick(clk).unwrap();
        assert_eq!(sim.get(sim.signal("reached")), 1u8.into());
        assert_eq!(bare(sim.drain_runtime_events()), vec![
            celox::RuntimeEvent::Display { message: b"inside".to_vec() },
        ]);
        sim.set(ok, 0u8);
        assert!(sim.tick(clk).is_err());
        assert_eq!(bare(sim.drain_runtime_events()), vec![
            celox::RuntimeEvent::Display { message: b"inside".to_vec() },
            celox::RuntimeEvent::Report(celox::Report::new(celox::Severity::Fatal, b"value=-2".to_vec())),
        ]);
    }

    fn veryl_assert_comb_runtime_loop_keeps_eager_argument_effects(sim) {
        @setup { let source = r#"
            module Top(input logic ok, input logic [2:0] count, output int q);
              function automatic int message_value(input int index);
                $display("inside=%0d", index);
                return index + 1;
              endfunction
              always_comb begin
                q = 0;
                for (int i = 0; i < count; ++i) begin
                  $assert_continue(ok, "value=%0d", message_value(i));
                  q += 1;
                end
              end
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("veryl_assert_loop.sv"))], "Top");
        bare(sim.drain_runtime_events());
        let ok = sim.signal("ok");
        let count = sim.signal("count");
        sim.modify(|io| { io.set(ok, 1u8); io.set(count, 2u8); }).unwrap();
        assert_eq!(sim.get(sim.signal("q")), 2u32.into());
        assert_eq!(bare(sim.drain_runtime_events()), vec![
            celox::RuntimeEvent::Display { message: b"inside=0".to_vec() },
            celox::RuntimeEvent::Display { message: b"inside=1".to_vec() },
        ]);
        sim.modify(|io| io.set(ok, 0u8)).unwrap();
        assert_eq!(bare(sim.drain_runtime_events()), vec![
            celox::RuntimeEvent::Display { message: b"inside=0".to_vec() },
            celox::RuntimeEvent::Report(celox::Report::new(celox::Severity::Error, b"value=1".to_vec())),
            celox::RuntimeEvent::Display { message: b"inside=1".to_vec() },
            celox::RuntimeEvent::Report(celox::Report::new(celox::Severity::Error, b"value=2".to_vec())),
        ]);
    }

    fn veryl_assert_constant_conditions_preserve_message_effects(sim) {
        @setup { let source = r#"
            module Top(input logic clk);
              function automatic int message_value();
                $display("inside");
                return -2;
              endfunction
              always_ff @(posedge clk) begin
                $assert(1'b1, "value=%0d", message_value());
                $assert_continue(1'b0, message_value());
                $assert_continue(1'b0);
                assert (1'b1) else $error("value=%0d", message_value());
              end
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("veryl_assert_constant.sv"))], "Top");
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(bare(sim.drain_runtime_events()), vec![
            celox::RuntimeEvent::Display { message: b"inside".to_vec() },
            celox::RuntimeEvent::Display { message: b"inside".to_vec() },
            celox::RuntimeEvent::Report(celox::Report::new(celox::Severity::Error, b"assertion failed".to_vec())),
            celox::RuntimeEvent::Report(celox::Report::new(celox::Severity::Error, b"assertion failed".to_vec())),
        ]);
    }

    fn printtimescale_qualifies_current_and_relative_module_instances(sim) {
        @setup { let source = r#"
            module Child(input logic clk, input logic enabled);
              timeunit 100ns / 10ps;
              always_ff @(posedge clk) if (enabled) $printtimescale;
            endmodule
            module Top(input logic clk, input logic enabled);
              timeunit 1ns / 1ps;
              Child first(clk, enabled);
              Child second(clk, enabled);
              always_ff @(posedge clk) if (enabled) begin
                $printtimescale();
                $printtimescale(first);
                $printtimescale($root.Top.second);
              end
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("printtimescale.sv"))], "Top");
        sim.set(sim.signal("enabled"), 1u8);
        sim.tick(sim.event("clk")).unwrap();
        let mut messages = bare(sim.drain_runtime_events()).into_iter().map(|event| match event {
            celox::RuntimeEvent::Display { message } => String::from_utf8(message).unwrap(),
            event => panic!("unexpected event: {event:?}"),
        }).collect::<Vec<_>>();
        messages.sort();
        assert_eq!(messages, [
            "Time scale of (Top) is 1ns / 1ps",
            "Time scale of (Top.first) is 100ns / 10ps",
            "Time scale of (Top.first) is 100ns / 10ps",
            "Time scale of (Top.second) is 100ns / 10ps",
            "Time scale of (Top.second) is 100ns / 10ps",
        ]);
    }

    fn printtimescale_resolves_interfaces_before_flattening(sim) {
        @setup { let source = r#"
            interface I;
              timeunit 100ns / 10ps;
              function automatic int show(input int data); $printtimescale; return data; endfunction
            endinterface
            module Child; timeunit 1us / 1ns; I nested(); endmodule
            module Top(input logic clk, input int data, output int q);
              timeunit 1ns / 1ps;
              I info(); Child child();
              always_ff @(posedge clk) begin
                $printtimescale(info);
                $printtimescale(child.nested);
                q <= info.show(data);
              end
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("printtimescale.sv"))], "Top");
        sim.set(sim.signal("data"), 7u32);
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("q")), 7u32.into());
        assert_eq!(bare(sim.drain_runtime_events()), vec![
            celox::RuntimeEvent::Display { message: b"Time scale of (Top.info) is 100ns / 10ps".to_vec() },
            celox::RuntimeEvent::Display { message: b"Time scale of (Top.child.nested) is 100ns / 10ps".to_vec() },
            celox::RuntimeEvent::Display { message: b"Time scale of (Top.info) is 100ns / 10ps".to_vec() },
        ]);
    }

    fn printtimescale_keeps_generic_interface_bindings_separate(sim) {
        @setup { let source = r#"
            interface I;
              timeunit 1ns / 1ps;
              function automatic int show(input int v); $printtimescale; return v; endfunction
            endinterface
            interface J;
              timeunit 100ns / 10ps;
              function automatic int show(input int v); $printtimescale; return v; endfunction
            endinterface
            module Reader(interface info, input logic clk, input int data, output int q);
              timeunit 1us / 1ns;
              always_ff @(posedge clk) begin $printtimescale(info); q <= info.show(data); end
            endmodule
            module Top(input logic clk, input int data, output int i_q, j_q);
              timeunit 1us / 1ns;
              I i(); J j(); Reader r_i(i, clk, data, i_q); Reader r_j(j, clk, data, j_q);
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("interface_prints.sv"))], "Top");
        sim.set(sim.signal("data"), 7u32);
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("i_q")), 7u32.into());
        assert_eq!(sim.get(sim.signal("j_q")), 7u32.into());
        let mut messages = bare(sim.drain_runtime_events()).into_iter().map(|event| match event {
            celox::RuntimeEvent::Display { message } => String::from_utf8(message).unwrap(),
            event => panic!("unexpected event: {event:?}"),
        }).collect::<Vec<_>>();
        messages.sort();
        // `$printtimescale(info)` names the port as written; the call in
        // `show`, which the port imports, names the interface instance the
        // function belongs to (IEEE 1800-2023 20.4.1, 21.2.1.5).
        assert_eq!(messages, [
            "Time scale of (Top.i) is 1ns / 1ps",
            "Time scale of (Top.j) is 100ns / 10ps",
            "Time scale of (Top.r_i.info) is 1ns / 1ps",
            "Time scale of (Top.r_j.info) is 100ns / 10ps",
        ]);
    }

    fn timescale_queries_keep_selected_root_despite_unreachable_instantiations(sim) {
        @setup {
            let source = r#"
                package P;
                    timeunit 100ps / 10fs;
                    function automatic int root_precision(); return $timeprecision($root.Top); endfunction
                endpackage
                interface I;
                    timeunit 100ns / 10ps;
                    function automatic int root_unit(); return $timeunit($root.Top); endfunction
                endinterface
                module Child(output logic ok);
                    timeunit 1us / 1ns;
                    assign ok = ($timeunit($root.Top) == -9) && ($timeprecision($root.Top) == -12)
                        && ($timeunit(Top) == -9) && ($timeprecision(Top) == -12)
                        && (P::root_precision() == -12);
                endmodule
                module Top(output logic ok);
                    timeunit 1ns / 1ps;
                    logic child_ok;
                    I info();
                    Child child(.ok(child_ok));
                    assign ok = child_ok && (info.root_unit() == -9);
                endmodule
                module Harness(); timeunit 1ms / 1us; Top unused_top(); endmodule
            "#;
        }
        @build Simulator::from_sv_sources(vec![(source, Path::new("selected_root.sv"))], "Top");
        let ok = sim.signal("ok");
        assert_eq!(sim.get(ok), 1u32.into());
    }

    fn timescale_queries_resolve_cross_file_and_root_instance_paths(sim) {
        @setup {
            let source = r#"
                timeunit 10ns / 1ps;
                module Top(output logic ok);
                    timeunit 1ns / 1ps;
                    Child child();
                    assign ok = ($timeunit() == -9) && ($timeprecision() == -12)
                        && ($timeunit(child) == -6) && ($timeprecision(child) == -7)
                        && ($timeunit(Top.child) == -6) && ($timeprecision($root.Top.child) == -7)
                        && ($timeunit($unit) == -8) && ($timeprecision($root) == -15);
                endmodule
            "#;
            let child = "module Child(); timeunit 1us / 100ns; endmodule";
            let unused = "module Unused(); timeunit 1fs / 1fs; endmodule";
        }
        @build Simulator::from_sv_sources(vec![
            (source, Path::new("top.sv")),
            (child, Path::new("child.sv")),
            (unused, Path::new("unused.sv")),
        ], "Top");
        let ok = sim.signal("ok");
        assert_eq!(sim.get(ok), 1u32.into());
    }

    fn array_query_evaluates_dimension_function_once(sim) {
        @setup {
            let source = r#"
                module Top(input int d, output int y);
                    logic [7:4] mem [2:5];
                    function automatic int dimension();
                        $display("dimension");
                        return d;
                    endfunction
                    assign y = $left(mem, dimension());
                endmodule
            "#;
        }
        @build Simulator::from_sv_sources(vec![(source, Path::new("array_query.sv"))], "Top");
        let d = sim.signal("d");
        let y = sim.signal("y");
        for (dimension, expected) in [(1u32, 2u32), (2, 7), (3, 0), (0x0800_0001, 0)] {
            sim.set(d, dimension);
            assert_eq!(sim.get(y), expected.into());
            assert_eq!(bare(sim.drain_runtime_events()), vec![celox::RuntimeEvent::Display {
                message: b"dimension".to_vec(),
            }]);
        }
    }
    /// The file name is a `string` parameter passed down the hierarchy,
    /// which holds the characters of the name (IEEE 1800-2023 21.4).
    fn readmem_file_name_from_string_parameter(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let hex = dir.path().join("words.hex");
            std::fs::write(&hex, "12 34 56 78").unwrap();
            let source = format!(r#"
                module Memory #(parameter string PATH = "") (input logic [1:0] address, output logic [7:0] word);
                    logic [7:0] mem [4];
                    initial if (PATH != "") $readmemh(PATH, mem);
                    assign word = mem[address];
                endmodule
                module Top #(parameter string FILE = "") (input logic [1:0] address, output logic [7:0] word);
                    Memory #(.PATH(FILE)) memory (.address(address), .word(word));
                endmodule
                module Bench(input logic [1:0] address, output logic [7:0] word);
                    Top #(.FILE("{}")) top (.address(address), .word(word));
                endmodule
            "#, hex.display());
        }
        @build Simulator::from_sv_sources(vec![(&source, Path::new("readmem_parameter.sv"))], "Bench");
        let address = sim.signal("address");
        let word = sim.signal("word");
        for (index, expected) in [0x12u8, 0x34, 0x56, 0x78].into_iter().enumerate() {
            sim.set(address, index as u8);
            assert_eq!(sim.get(word), expected.into());
        }
    }

    fn readmem_descending_ranges_and_absolute_addresses(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let hex = dir.path().join("data.hex");
            let bin = dir.path().join("data.bin");
            std::fs::write(&hex, "aa @2 bb cc").unwrap();
            std::fs::write(&bin, "1010 1011 1100").unwrap();
            let source = format!(r#"
                module Top(input logic clk, output logic [31:0] initial_words, registered);
                    logic [7:0] a [3:0];
                    logic [7:0] b [1:4];
                    initial $readmemh("{}", a, 3, 1);
                    assign initial_words = {{a[3], a[2], a[1], 8'h00}};
                    always_ff @(posedge clk) begin
                        $readmemb("{}", b, 4, 2);
                        registered <= {{b[4], b[3], b[2], 8'h00}};
                    end
                endmodule
            "#, hex.display(), bin.display());
        }
        @build Simulator::from_sv_sources(vec![(&source, Path::new("readmem.sv"))], "Top");
        let initial_words = sim.signal("initial_words");
        let registered = sim.signal("registered");
        let clk = sim.event("clk");
        assert_eq!(sim.get(initial_words), 0xaabbcc00u32.into());
        sim.tick(clk).unwrap();
        assert_eq!(sim.get(registered), 0x0a0b0c00u32.into());
        // Address directives, or a word for each address, warn nothing.
        assert!(sim.warnings().is_empty(), "{:?}", sim.warnings());
    }

    fn readmem_packed_string_bounds_in_an_initial_load(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("words.bin");
            std::fs::write(&file, "01 11").unwrap();
            let source = format!(r#"module Top(output bit [7:0] packed_words);
                bit [1:0] words[64:67];
                initial $readmemb("{}", words, "\x42", "A");
                assign packed_words = {{words[64], words[65], words[66], words[67]}};
            endmodule"#, file.display());
        }
        @build Simulator::from_sv_sources(vec![(&source, Path::new("folded_bounds.sv"))], "Top");
        assert_eq!(sim.get(sim.signal("packed_words")), BigUint::from(0b00_11_01_00u8));
    }

    fn readmem_and_writemem_round_real_bounds_before_range_checks(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("words.hex");
            let source = format!(r#"`timescale 1ns/1ns
                module Top(output bit [31:0] loaded);
                    bit [7:0] words[-2:0], copy[0:7];
                    real first, last;
                    initial begin
                        words[-2] = 8'h12; words[-1] = 8'h34; words[0] = 8'h56;
                        first = -1.5; last = -0.4;
                        $writememh("{file}", words, first, last);
                        first = 7.0; last = 4.5;
                        #1 $readmemh("{file}", copy, first, last);
                        copy[0] = 8'hfe;
                        first = 18446744073709551616.0;
                        $readmemh("{file}", copy, first);
                        loaded = {{copy[7], copy[6], copy[5], copy[0]}};
                    end
                endmodule"#, file = file.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source, Path::new("real_bounds.sv"))], "Top");
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("loaded")), BigUint::from(0x123456feu32));
        let reports = readmem_reports(sim.drain_runtime_events());
        assert!(
            matches!(&reports[..], [(celox::Severity::Error, _, _, message)]
                if message.contains("outside the destination range")),
            "{reports:?}"
        );
    }

    fn readmem_count_mismatch_preserves_unwritten_words(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let short = dir.path().join("short.hex");
            let long = dir.path().join("long.hex");
            std::fs::write(&short, "aa").unwrap();
            std::fs::write(&long, "bb cc dd").unwrap();
            let source = format!(r#"
                module Top(output logic [31:0] y, short_y);
                    logic [7:0] mem [-1:2];
                    logic [7:0] short_mem [0:3];
                    always_comb begin
                        mem[-1] = 8'h11; mem[0] = 8'h22;
                        mem[1] = 8'h33; mem[2] = 8'h44;
                        short_mem[0] = 8'h11; short_mem[1] = 8'h22;
                        short_mem[2] = 8'h33; short_mem[3] = 8'h44;
                        $readmemh("{}", short_mem, 3, 2);
                        $readmemh("{}", mem, -1, 0);
                        y = {{mem[-1], mem[0], mem[1], mem[2]}};
                        short_y = {{short_mem[0], short_mem[1], short_mem[2], short_mem[3]}};
                    end
                endmodule
            "#, short.display(), long.display());
        }
        @build Simulator::from_sv_sources(vec![(&source, Path::new("readmem.sv"))], "Top");
        let y = sim.signal("y");
        let short_y = sim.signal("short_y");
        assert_eq!(sim.get(y), 0xbbcc3344u32.into());
        assert_eq!(sim.get(short_y), 0x112233aau32.into());
        // IEEE 1800-2023 21.4: a count mismatch without address directives
        // issues a warning, at each call as it executes.
        let warned: Vec<_> = readmem_reports(sim.drain_runtime_events())
            .into_iter()
            .map(|(severity, path, line, message)| {
                assert_eq!(severity, celox::Severity::Warning);
                (path, line, message)
            })
            .collect();
        assert_eq!(warned.len(), 2, "{warned:?}");
        for ((path, line, message), (call, file)) in warned.iter().zip([
            ("short_mem, 3, 2", &short),
            ("mem, -1, 0", &long),
        ]) {
            assert_eq!((path.as_str(), *line), ("readmem.sv", source_line(&source, call)));
            assert!(message.contains(&file.display().to_string()), "{message}");
        }
        assert!(sim.warnings().is_empty(), "{:?}", sim.warnings());
    }

    fn readmem_count_mismatch_warns_at_each_load(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("short.hex");
            std::fs::write(&file, "aa").unwrap();
            let source = format!(r#"
                module Child #(parameter int P = 0) (output logic [7:0] y);
                    logic [7:0] mem [0:1];
                    initial $readmemh("{file}", mem);
                    assign y = mem[0] + P;
                endmodule
                module Top(output logic [31:0] y);
                    logic [7:0] a [0:1];
                    logic [7:0] b [0:1];
                    initial $readmemh("{file}", a);
                    initial $readmemh("{file}", b);
                    Child #(.P(0)) c0(y[23:16]);
                    Child #(.P(1)) c1(y[31:24]);
                    assign y[15:0] = {{a[0], b[0]}};
                endmodule
            "#, file = file.display());
        }
        @build Simulator::from_sv_sources(vec![(&source, Path::new("calls.sv"))], "Top");
        assert_eq!(sim.get(sim.signal("y")), 0xabaaaaaau32.into());
        // IEEE 1800-2023 21.4: each load the file is short for warns when it
        // runs, as the instance starts: once per call and instance.
        let mut warned = readmem_reports(sim.drain_runtime_events());
        warned.sort();
        let file = file.display().to_string();
        let mut expected: Vec<_> = ["\", mem);", "\", mem);", "\", a);", "\", b);"]
            .into_iter()
            .map(|call| {
                (
                    celox::Severity::Warning,
                    "calls.sv".to_string(),
                    source_line(&source, call),
                    file.clone(),
                )
            })
            .collect();
        expected.sort();
        assert_eq!(
            warned.iter().map(|(severity, path, line, message)| {
                assert!(message.contains("requested range [0:1]"), "{message}");
                assert!(message.contains(&file), "{message}");
                (*severity, path.clone(), *line, file.clone())
            }).collect::<Vec<_>>(),
            expected
        );
        assert!(sim.warnings().is_empty(), "{:?}", sim.warnings());
    }

    fn drain_runtime_events_returns_always_comb_fatal(sim) {
        @setup {
            let source = r#"
                module Top(input logic fail, output logic y);
                    always_comb begin
                        y = fail;
                        $display("before");
                        if (fail) $fatal(1, "boom %0d", fail);
                        $display("after");
                    end
                endmodule
            "#;
        }
        @build Simulator::from_sv_sources(vec![(source, Path::new("fatal.sv"))], "Top");

        let fail = sim.signal("fail");
        bare(sim.drain_runtime_events());
        sim.set(fail, 1u8);
        assert_eq!(bare(sim.drain_runtime_events()), vec![
            celox::RuntimeEvent::Display { message: b"before".to_vec() },
            celox::RuntimeEvent::Report(celox::Report::new(celox::Severity::Fatal, b"boom 1".to_vec())),
        ]);
        assert!(bare(sim.drain_runtime_events()).is_empty());
    }

}

#[test]
fn rejects_bit_vector_functions_with_missing_or_extra_arguments() {
    for name in [
        "$countones",
        "$onehot",
        "$onehot0",
        "$isunknown",
        "$dimensions",
        "$unpacked_dimensions",
    ] {
        for args in ["", "a, a", ", a", "a,"] {
            let call = format!("{name}({args})");
            let source =
                format!("module Top(input logic a, output int y); assign y = {call}; endmodule");
            let result = Simulator::from_sv_sources(
                vec![(&source, Path::new("invalid_countones.sv"))],
                "Top",
            )
            .build_cranelift();
            assert!(result.is_err(), "invalid call should be rejected: {call}");
        }
    }
}

/// `$typename` rejects the types it cannot spell as IEEE 1800-2023 20.6.1
/// does, rather than returning another string for them.
#[test]
fn typename_rejects_types_without_an_exact_spelling() {
    for (declarations, operand, construct) in [
        (
            "enum {A, B} v;",
            "v",
            "`$typename` of an anonymous enumerated type",
        ),
        (
            "struct packed {bit x;} v;",
            "v",
            "`$typename` of an anonymous struct or union type",
        ),
        (
            "typedef logic signed [3:0] s4; s4 [1:0] v;",
            "v",
            "`$typename` of a packed array of a signed type",
        ),
        (
            "typedef enum bit {A, B} e_t; e_t [1:0] v;",
            "v",
            "`$typename` of a packed array of an enumerated type",
        ),
        (
            "int a;",
            "a + 1",
            "`$typename` of an expression other than a variable, property or data type",
        ),
        (
            "class K #(string S = \"x\"); endclass K k;",
            "k",
            "with a parameter value that is not integral",
        ),
        // The unadorned name of a parameterized class as a scope (8.25.1).
        (
            "class C #(int N = 3); typedef bit T; endclass",
            "C::T",
            "`C::` outside class `C`",
        ),
    ] {
        let source = format!(
            "module Top; {declarations} initial $display(\"%s\", $typename({operand})); endmodule"
        );
        let error = Simulator::from_sv_sources(vec![(&source, Path::new("typename.sv"))], "Top")
            .build_cranelift()
            .map(|_| ())
            .unwrap_err()
            .to_string();
        assert!(error.contains(construct), "{source}: {error}");
    }
}

/// The severity, file, line and message of each `$readmem` report among
/// `events`.
fn readmem_reports(
    events: Vec<celox::RuntimeEvent>,
) -> Vec<(celox::Severity, String, usize, String)> {
    events
        .into_iter()
        .filter_map(|event| match event {
            celox::RuntimeEvent::Report(report) => {
                let message = String::from_utf8_lossy(&report.message).into_owned();
                assert!(message.contains("$readmem"), "{message}");
                let location = report.location.expect("a located report");
                Some((report.severity, location.file, location.line, message))
            }
            _ => None,
        })
        .collect()
}

/// The 1-based line of the first line of `source` containing `needle`.
fn source_line(source: &str, needle: &str) -> usize {
    source
        .lines()
        .position(|line| line.contains(needle))
        .unwrap()
        + 1
}

/// A `$cast` to an enumerated type assigns only a member's value, also for a
/// type whose members are not resolved; it is not cast as a number (IEEE
/// 1800-2023 6.24.2).
#[test]
fn casts_to_wide_enumerated_types_are_not_numeric() {
    for declaration in [
        "typedef enum logic [129:0] {A = 130'd1, B = 130'd7} wide_e; wide_e w = A;",
        "enum logic [129:0] {A = 130'd1, B = 130'd7} w = A;",
    ] {
        let error = build_error(&format!(
            "module Top(output int ok); {declaration} initial ok = $cast(w, 130'd5); endmodule"
        ));
        assert!(error.contains("$cast"), "{declaration}: {error}");
    }
}

fn build_error(source: &str) -> String {
    match Simulator::from_sv_sources(vec![(source, Path::new("system_functions.sv"))], "Top")
        .build_cranelift()
    {
        Ok(_) => panic!("design unexpectedly compiled:\n{source}"),
        // The rendered diagnostic wraps long messages behind `│` gutters.
        Err(error) => error
            .to_string()
            .split_whitespace()
            .filter(|word| *word != "│")
            .collect::<Vec<_>>()
            .join(" "),
    }
}

#[test]
fn printtimescale_rejects_invalid_operands_and_value_contexts() {
    for item in [
        "$printtimescale(missing);",
        "$printtimescale($root.P);",
        "$printtimescale(1);",
        "$printtimescale(,);",
        "$printtimescale(Top, Top);",
        "void'($printtimescale());",
        "y = $bits($printtimescale());",
        "y = $printtimescale();",
    ] {
        let source = format!(
            "package P; timeunit 1ns / 1ps; endpackage module Top(output int y); timeunit 1ns / 1ps; always_comb begin y = 0; {item} end endmodule"
        );
        build_error(&source);
    }
    build_error(
        "module Top(output int y); localparam UNUSED=$bits($printtimescale()); assign y=0; endmodule",
    );
}

#[test]
fn printtimescale_in_interface_array_functions_keeps_each_instance_scope() {
    let mut sim = initial_simulation(
        "interface I; function automatic int show(); $printtimescale; return 0; endfunction initial $display(\"%0d\", show()); endinterface module Top(output logic y); I info[2](); assign y=0; endmodule",
    );
    sim.step().unwrap();
    let mut messages = bare(sim.drain_runtime_events())
        .into_iter()
        .map(|event| match event {
            celox::RuntimeEvent::Display { message } => String::from_utf8(message).unwrap(),
            event => panic!("unexpected event: {event:?}"),
        })
        .collect::<Vec<_>>();
    messages.sort();
    assert_eq!(
        messages,
        [
            "0",
            "0",
            "Time scale of (Top.info[0]) is 1ns / 1ps",
            "Time scale of (Top.info[1]) is 1ns / 1ps",
        ]
    );
}

#[test]
fn printtimescale_runs_in_initial_blocks_with_all_time_magnitudes() {
    for (declaration, expected) in [
        ("timeunit 100s / 10s;", "100s / 10s"),
        ("timeunit 1ms / 100us;", "1ms / 100us"),
        ("timeunit 10ns / 1ps;", "10ns / 1ps"),
        ("timeunit 100ps / 10fs;", "100ps / 10fs"),
        ("", "1ns / 1ps"),
    ] {
        let source = format!(
            "module Top(output logic y); {declaration} initial $printtimescale; assign y=0; endmodule"
        );
        let mut sim = initial_simulation(&source);
        sim.step().unwrap();
        assert_eq!(
            bare(sim.drain_runtime_events()),
            vec![celox::RuntimeEvent::Display {
                message: format!("Time scale of (Top) is {expected}").into_bytes()
            }]
        );
    }
}

#[test]
fn printtimescale_initial_instances_and_interface_arrays_keep_their_names() {
    let source = r#"
        interface I;
          timeunit 100ns / 10ps;
          initial begin $printtimescale; $printtimescale($root); end
        endinterface
        module Child; timeunit 1us / 1ns; initial $printtimescale(); endmodule
        module Top(output logic y);
          timeunit 1ns / 1ps;
          I info[2:1](); Child children[2:1]();
          assign y=0;
        endmodule
    "#;
    let mut sim = initial_simulation(source);
    sim.step().unwrap();
    let mut messages = bare(sim.drain_runtime_events())
        .into_iter()
        .map(|event| match event {
            celox::RuntimeEvent::Display { message } => String::from_utf8(message).unwrap(),
            event => panic!("unexpected event: {event:?}"),
        })
        .collect::<Vec<_>>();
    messages.sort();
    assert_eq!(
        messages,
        [
            "Time scale of ($root) is 1ps / 1ps",
            "Time scale of ($root) is 1ps / 1ps",
            "Time scale of (Top.children[1]) is 1us / 1ns",
            "Time scale of (Top.children[2]) is 1us / 1ns",
            "Time scale of (Top.info[1]) is 100ns / 10ps",
            "Time scale of (Top.info[2]) is 100ns / 10ps",
        ]
    );
}

#[test]
fn printtimescale_interface_arrays_preserve_integer_boundary_indices() {
    for (range, indices) in [
        ("-2147483647:-2147483648", vec![i32::MIN, i32::MIN + 1]),
        ("2147483646:2147483647", vec![i32::MAX - 1, i32::MAX]),
        ("-2147483648:-2147483648", vec![i32::MIN]),
        ("2147483647:2147483647", vec![i32::MAX]),
    ] {
        let source = format!(
            "interface I; timeunit 100ns / 10ps; initial $printtimescale; endinterface module Top(output logic y); timeunit 1ns / 1ps; I items[{range}](); assign y=0; endmodule"
        );
        let mut sim = initial_simulation(&source);
        sim.step().unwrap();
        let mut messages = bare(sim.drain_runtime_events())
            .into_iter()
            .map(|event| match event {
                celox::RuntimeEvent::Display { message } => String::from_utf8(message).unwrap(),
                event => panic!("unexpected event: {event:?}"),
            })
            .collect::<Vec<_>>();
        messages.sort();
        let mut expected = indices
            .into_iter()
            .map(|index| format!("Time scale of (Top.items[{index}]) is 100ns / 10ps"))
            .collect::<Vec<_>>();
        expected.sort();
        assert_eq!(messages, expected, "range [{range}]");
    }
}

/// An error in a memory file terminates the load when it runs, keeping the
/// words loaded before it, and the simulation goes on (IEEE 1800-2023 21.4).
#[test]
fn readmem_errors_terminate_the_load_at_run_time() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("invalid.mem");
    for name in ["$readmemh", "$readmemb"] {
        for (content, expected, loaded) in [
            ("@4", "requested range [3:2]", 0x11u8),
            ("1 @4", "requested range [3:2]", 0x01),
            ("g", "invalid data token g", 0x11),
            ("1 g", "invalid data token g", 0x01),
        ] {
            std::fs::write(&file, content).unwrap();
            let source = format!(
                r#"module Top(output logic [7:0] y, z);
                logic [7:0] mem [0:3] = '{{default: 8'h11}};
                initial {name}("{}", mem, 3, 2);
                assign y = mem[3]; assign z = mem[2]; endmodule"#,
                file.display()
            );
            let mut sim = Simulator::from_sv_sources(vec![(&source, Path::new("error.sv"))], "Top")
                .build()
                .unwrap();
            assert_eq!(sim.get(sim.signal("y")), loaded.into(), "{name} {content}");
            assert_eq!(sim.get(sim.signal("z")), 0x11u8.into(), "{name} {content}");
            let reports = readmem_reports(sim.drain_runtime_events());
            let [(severity, path, line, message)] = &reports[..] else {
                panic!("{reports:?}");
            };
            assert_eq!(*severity, celox::Severity::Error);
            assert_eq!((path.as_str(), *line), ("error.sv", 3));
            assert!(message.contains(name), "{message}");
            assert!(message.contains(expected), "{message}");
            assert!(!message.contains("destination depth"), "{message}");
        }
    }
    // A file that cannot be read loads nothing.
    let source = r#"module Top(output logic [7:0] y);
        logic [7:0] mem [0:1] = '{default: 8'h11};
        initial $readmemh("missing.hex", mem);
        assign y = mem[0]; endmodule"#;
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("missing.sv"))], "Top")
        .build()
        .unwrap();
    assert_eq!(sim.get(sim.signal("y")), 0x11u8.into());
    let reports = readmem_reports(sim.drain_runtime_events());
    assert!(
        matches!(&reports[..], [(celox::Severity::Error, _, _, message)]
            if message.contains("failed to read missing.hex")),
        "{reports:?}"
    );
}

/// The action of a deferred cover, like that of a deferred assertion, is
/// one subroutine call (IEEE 1800-2023 16.4).
#[test]
fn rejects_deferred_cover_actions_other_than_a_task_call() {
    for timing in ["#0", "final"] {
        let source =
            format!("module Top(output logic y); initial cover {timing} (1) y = 1; endmodule");
        assert!(build_error(&source).contains("deferred assertion action"));
    }
}

/// IEEE 1800-2023 20.2: `$stop` suspends the simulation, and continuing it
/// resumes after the call, including inside loops and functions. The other
/// processes of the round wait for the simulation to continue.
#[test]
fn stop_suspends_the_simulation_until_it_continues() {
    let source = r#"
        module Top(input int rounds, output int count, other, sum);
          int acc;
          function automatic int bump(input int x);
            $stop;
            return x + 1;
          endfunction
          initial begin
            count = 1;
            $stop;
            count = 2;
            acc = 10;
            for (int i = 0; i < rounds; i++) begin
              if (i != 1) $stop(0);
              count = count + 1;
              acc = acc + i;
            end
            count = bump(count);
            $display("done %0d %0d", count, acc);
          end
          // Reading an input keeps this block a process instead of initial
          // state.
          initial other = rounds + 2;
          assign sum = count + other;
        endmodule
    "#;
    let mut sim = initial_simulation(source);
    let rounds = sim.signal("rounds");
    sim.modify(|io| io.set(rounds, 3u8)).unwrap();
    let (count, other, sum) = (sim.signal("count"), sim.signal("other"), sim.signal("sum"));
    for expected in [1u8, 2, 4, 5] {
        assert_eq!(sim.step().unwrap(), Some(0));
        assert!(sim.is_stopped());
        assert_eq!(sim.get(count), expected.into());
        assert_eq!(sim.get(other), 0u8.into());
        assert_eq!(sim.get(sum), expected.into());
        assert_eq!(bare(sim.drain_runtime_events()), Vec::new());
        // A suspended time step cannot be captured.
        assert!(matches!(
            sim.checkpoint(),
            Err(celox::CheckpointError::Stopped)
        ));
    }
    assert_eq!(sim.step().unwrap(), Some(0));
    assert!(!sim.is_stopped());
    assert!(!sim.is_finished());
    assert_eq!(sim.get(count), 6u8.into());
    assert_eq!(sim.get(other), 5u8.into());
    assert_eq!(sim.get(sum), 11u8.into());
    assert_eq!(
        bare(sim.drain_runtime_events()),
        vec![celox::RuntimeEvent::Display {
            message: b"done 6 13".to_vec(),
        }],
    );
    assert_eq!(sim.step().unwrap(), None);
    assert!(sim.checkpoint().is_ok());

    // `run_until` returns at the stop, before reaching its target time, and
    // continues when called again.
    let mut sim = initial_simulation(source);
    let rounds = sim.signal("rounds");
    sim.modify(|io| io.set(rounds, 3u8)).unwrap();
    for expected in [1u8, 2, 4, 5] {
        sim.run_until(10).unwrap();
        assert!(sim.is_stopped());
        assert_eq!(sim.time(), 0);
        assert_eq!(sim.get(count), expected.into());
    }
    sim.run_until(10).unwrap();
    assert!(!sim.is_stopped());
    assert_eq!(sim.time(), 10);
    assert_eq!(sim.get(count), 6u8.into());
    assert_eq!(sim.get(other), 5u8.into());

    // The bounded API returns false both at a new stop and when no step is
    // allowed to resume it. Bindings distinguish these using the stop state
    // and whether the budget allowed a step.
    let mut sim = initial_simulation(source);
    sim.modify(|io| io.set(rounds, 3u8)).unwrap();
    for expected in [1u8, 2, 4, 5] {
        assert!(!sim.run_until_bounded(10, 1).unwrap());
        assert!(sim.is_stopped());
        assert_eq!(sim.time(), 0);
        assert_eq!(sim.get(count), expected.into());
        assert!(!sim.run_until_bounded(10, 0).unwrap());
        assert!(sim.is_stopped());
        assert_eq!(sim.get(count), expected.into());
    }
    assert!(sim.run_until_bounded(10, 1).unwrap());
    assert!(!sim.is_stopped());
    assert_eq!(sim.time(), 10);
    assert_eq!(sim.get(count), 6u8.into());
    assert_eq!(sim.get(other), 5u8.into());
}

/// The time step a `$stop` suspends continues where it stopped: an edge a
/// process made before the stop triggers its domain after the rest of the
/// process has run.
#[test]
fn stop_keeps_the_edges_of_its_time_step() {
    let source = r#"
        module Top(input int start, output logic clk, output int q);
          always_ff @(posedge clk) q <= q + 1;
          initial begin
            clk = start[0];
            clk = 1;
            $stop;
            $display("q=%0d", q);
          end
        endmodule
    "#;
    let mut sim = initial_simulation(source);
    let q = sim.signal("q");
    assert_eq!(sim.step().unwrap(), Some(0));
    assert!(sim.is_stopped());
    assert_eq!(sim.get(q), 0u8.into());
    assert_eq!(sim.step().unwrap(), Some(0));
    assert!(!sim.is_stopped());
    assert_eq!(
        bare(sim.drain_runtime_events()),
        vec![celox::RuntimeEvent::Display {
            message: b"q=0".to_vec(),
        }],
    );
    assert_eq!(sim.get(q), 1u8.into());
}

/// Outside a process kernel, `$stop` is reported to the host like `$finish`.
#[test]
fn stop_in_a_clocked_or_combinational_process_is_an_event() {
    let source = r#"
        module Top(input logic clk, enabled, output logic y);
          always_ff @(posedge clk) if (enabled) $stop;
          always_comb begin
            if (enabled) $stop(2);
            y = enabled;
          end
        endmodule
    "#;
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("stop.sv"))], "Top")
        .build_cranelift()
        .unwrap();
    bare(sim.drain_runtime_events());
    sim.tick(sim.event("clk")).unwrap();
    assert_eq!(bare(sim.drain_runtime_events()), Vec::new());
    let enabled = sim.signal("enabled");
    sim.modify(|io| io.set(enabled, 1u8)).unwrap();
    assert_eq!(
        bare(sim.drain_runtime_events()),
        vec![celox::RuntimeEvent::Stop]
    );
    sim.tick(sim.event("clk")).unwrap();
    assert_eq!(
        bare(sim.drain_runtime_events()),
        vec![celox::RuntimeEvent::Stop]
    );
}

/// IEEE 1800-2023 24.7: `$exit` outside a program block is ignored.
#[test]
fn exit_outside_a_program_block_is_ignored() {
    let source = r#"
        module Top(input logic clk, output int a, b);
          initial begin
            a = 1;
            $exit;
            a = 2;
            $exit();
            a = 3;
          end
          always_ff @(posedge clk) begin
            $exit;
            b <= b + 1;
          end
        endmodule
    "#;
    let mut sim = initial_simulation(source);
    sim.run_until(0).unwrap();
    assert!(!sim.is_finished());
    assert!(!sim.is_stopped());
    assert_eq!(sim.get(sim.signal("a")), 3u8.into());
    assert_eq!(bare(sim.drain_runtime_events()), Vec::new());
    // Each call warns once, at its line.
    let warned: Vec<_> = sim
        .warnings()
        .iter()
        .map(|warning| match warning {
            celox::CompilationWarning::SystemVerilog(celox::SvFrontendWarning {
                kind: celox::SvFrontendWarningKind::ExitOutsideProgram,
                location: Some(location),
            }) => location.line,
            warning => panic!("unexpected warning: {warning}"),
        })
        .collect();
    assert_eq!(
        warned,
        source
            .lines()
            .enumerate()
            .filter(|(_, line)| line.contains("$exit"))
            .map(|(index, _)| index + 1)
            .collect::<Vec<_>>()
    );
    let error =
        build_error("module Top(output logic y); initial $exit(1); assign y = 0; endmodule");
    assert!(
        error.contains("$exit") && error.contains("expected 0 arguments"),
        "{error}"
    );
}

/// The location of each `$exit` warning, which must be all of them.
fn exit_warning_locations(warnings: &[celox::CompilationWarning]) -> Vec<(usize, usize)> {
    warnings
        .iter()
        .map(|warning| match warning {
            celox::CompilationWarning::SystemVerilog(celox::SvFrontendWarning {
                kind: celox::SvFrontendWarningKind::ExitOutsideProgram,
                location: Some(location),
            }) => (location.line, location.column),
            warning => panic!("unexpected warning: {warning}"),
        })
        .collect()
}

/// The 1-based line and column of the first `needle` in `source`.
fn source_position(source: &str, needle: &str) -> (usize, usize) {
    let line = source_line(source, needle);
    let column = source.lines().nth(line - 1).unwrap().find(needle).unwrap() + 1;
    (line, column)
}

#[test]
fn exit_in_a_timed_process_warns_at_the_call() {
    let source = r#"
        module Top(input logic clk, output int a);
          timeunit 1ps;
          timeprecision 1ps;
          initial begin
            #1 $exit;
            a = 1;
          end
          always @(posedge clk) begin
            #1;
            $exit();
          end
        endmodule
    "#;
    let mut sim = initial_simulation(source);
    sim.run_until(2).unwrap();
    assert_eq!(sim.get(sim.signal("a")), 1u8.into());
    assert_eq!(
        exit_warning_locations(sim.warnings()),
        vec![
            source_position(source, "$exit;"),
            source_position(source, "$exit();")
        ]
    );
}

#[test]
fn exit_in_a_constant_function_warns_at_the_call() {
    let source = r#"
        package P;
          function automatic int g();
            $exit;
            return 2;
          endfunction
          localparam int Q = g();
        endpackage
        module Top(output int y);
          function automatic int f();
            $exit();
            return 4;
          endfunction
          localparam int N = f();
          assign y = N + P::Q;
        endmodule
    "#;
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("constant.sv"))], "Top")
        .build_cranelift()
        .unwrap();
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("y")), 6u8.into());
    assert_eq!(
        exit_warning_locations(sim.warnings()),
        vec![
            source_position(source, "$exit;"),
            source_position(source, "$exit();")
        ]
    );
}

#[test]
fn package_warnings_survive_a_failing_module() {
    // Analyzing the top fails the build before the package states lower.
    let source = r#"
        package P;
          function automatic int g();
            $exit;
            return 2;
          endfunction
          localparam int Q = g();
        endpackage
        module Top(output int y);
          always_comb #1 y = P::Q;
        endmodule
    "#;
    let Err(error) = Simulator::from_sv_sources(vec![(source, Path::new("package.sv"))], "Top")
        .build_cranelift()
    else {
        panic!("design unexpectedly compiled");
    };
    assert_eq!(
        exit_warning_locations(error.warnings()),
        vec![source_position(source, "$exit;")]
    );
}

/// Type and assignment-pattern parameters are bound by rewriting the module
/// source; the warnings still point at the call in the file.
#[test]
fn warnings_of_rewritten_specializations_point_at_their_call() {
    let source = r#"
        module Child #(parameter type T = logic, parameter int P [2] = '{1, 2})
            (output int y);
          T v;
          initial begin
            $exit;
          end
          assign y = P[0];
        endmodule
        module Top(output int a, b, c);
          Child #(.T(logic [63:0])) c0(.y(a));
          Child #(.P('{100000, 200000})) c1(.y(b));
          Child c2(.y(c));
        endmodule
    "#;
    let sim = Simulator::from_sv_sources(vec![(source, Path::new("rewritten.sv"))], "Top")
        .build_cranelift()
        .unwrap();
    // The three specializations share the call.
    assert_eq!(
        exit_warning_locations(sim.warnings()),
        vec![source_position(source, "$exit;")]
    );
    let rendered = celox::render_diagnostic(&sim.warnings()[0]);
    assert!(
        rendered.contains("$exit;") && !rendered.contains("logic [63:0]"),
        "{rendered}"
    );
}

#[test]
fn rejects_unknown_system_functions_in_every_context() {
    let cases = [
        (
            "always_comb statement",
            "module Top(input logic a, output logic y);
                always_comb begin $foo_bar(a); y = a; end
            endmodule",
        ),
        (
            "always_ff statement",
            "module Top(input logic clk, a, output logic q);
                always_ff @(posedge clk) begin $foo_bar(a); q <= a; end
            endmodule",
        ),
        (
            "initial statement",
            "module Top(output logic y);
                initial $foo_bar(1);
                assign y = 1'b0;
            endmodule",
        ),
        (
            "continuous assignment",
            "module Top(input logic a, output logic y); assign y = $foo_bar(a); endmodule",
        ),
        (
            "unused localparam",
            "module Top(output logic y);
                localparam int P = $foo_bar(5);
                assign y = 1'b0;
            endmodule",
        ),
        (
            "constant function",
            "module Top(output int y);
                function automatic int f(input int x);
                    $foo_bar(x);
                    return x + 1;
                endfunction
                localparam int P = f(5);
                assign y = P;
            endmodule",
        ),
        (
            "generate condition",
            "module Top(output logic y);
                if ($foo_bar(1)) begin : g assign y = 1'b1; end
                else begin : h assign y = 1'b0; end
            endmodule",
        ),
        (
            "packed range",
            "module Top(output logic [$foo_bar(3):0] y); assign y = '0; endmodule",
        ),
    ];
    for (context, source) in cases {
        let error = build_error(source);
        assert!(
            error.contains("unknown system task or function `$foo_bar`"),
            "{context}: {error}"
        );
    }
}

/// A coverage function is no constant system function (IEEE 1800-2023
/// 11.2.1), although Celox folds its calls to their no-coverage results.
#[test]
fn rejects_coverage_functions_in_constant_expressions() {
    for declaration in [
        "localparam int P = $coverage_get_max(`SV_COV_TOGGLE, `SV_COV_HIER, $root);",
        "localparam real P = $get_coverage();",
        "logic [$coverage_save(`SV_COV_TOGGLE, \"db\"):0] v;",
        "function automatic int f(); return $coverage_get(`SV_COV_TOGGLE, `SV_COV_HIER, $root); endfunction
         localparam int P = f();",
    ] {
        let source = format!(
            "module Top(output logic y);
                {declaration}
                assign y = 1'b0;
            endmodule"
        );
        let error = build_error(&source);
        assert!(
            error.contains("a coverage function is not a constant system function"),
            "{declaration}: {error}"
        );
    }
}

/// The scope and database name arguments of a coverage function are not
/// evaluated, so an argument that calls is not dropped.
#[test]
fn rejects_coverage_calls_whose_result_is_not_known() {
    for (body, want) in [
        (
            "function automatic string next_name(); return \"db\"; endfunction
             int r; initial r = $coverage_save(`SV_COV_TOGGLE, next_name());",
            "argument `next_name()` of `$coverage_save`",
        ),
        (
            "function automatic string next_name(); return \"db\"; endfunction
             int r; initial r = $coverage_merge(`SV_COV_TOGGLE, next_name());",
            "argument `next_name()` of `$coverage_merge`",
        ),
    ] {
        let source = format!("module Top(output logic y); {body} assign y = 1'b0; endmodule");
        let error = build_error(&source);
        assert!(error.contains(want), "{body}: {error}");
    }
}

#[test]
fn pla_memory_dimensions_must_ascend() {
    let source = "module Top(output logic y);
        reg [1:0] memory[1:2]; reg [1:2] a, b;
        initial $async$and$array(memory, a, b);
        assign y = 1'b0;
    endmodule";
    let error = build_error(source);
    assert!(
        error.contains("$async$and$array") && error.contains("ascending"),
        "{error}"
    );
}

sv_backends! {
    fn sync_pla_evaluates_an_update_once(sim) {
        @setup {
            let source = r#"module Top(output logic [1:2] a, y);
    logic [1:2] m[1:2];
    initial begin
        m[1] = 2'b10;
        m[2] = 2'b01;
        a = 1;
        $sync$and$array(m, a++, y);
    end
endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("pla.sv"))], "Top").four_state(true);
        sim.run_until(1).unwrap();
        let a = sim.signal("a");
        let y = sim.signal("y");
        assert_eq!(sim.get(a), BigUint::from(2u8));
        assert_eq!(sim.get(y), BigUint::from(1u8));
    }
}

/// A constant function ignores its system task calls (IEEE 1800-2023
/// 13.4.3), so a coverage database task in one does not evaluate its name.
#[test]
fn constant_functions_ignore_coverage_database_tasks() {
    let source = "module Top(output logic [7:0] y);
        function automatic string name(); return \"db\"; endfunction
        function automatic int three();
            $load_coverage_db(name());
            $set_coverage_db_name(name());
            return 3;
        endfunction
        localparam int P = three();
        assign y = P;
    endmodule";
    let mut sim =
        Simulator::from_sv_sources(vec![(source, Path::new("system_functions.sv"))], "Top")
            .build_cranelift()
            .unwrap();
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("y")), 3u8.into());
}

#[test]
fn reports_where_a_known_system_function_is_not_supported() {
    let cases = [
        (
            "system function `$getpattern` in an expression",
            "module Top(output logic y);
                localparam int P = $getpattern(0);
                assign y = 1'b0;
            endmodule",
        ),
        (
            "system function `$fgetc`",
            r#"module Top(input logic a, output logic y);
                always_comb begin $fgetc(0); y = a; end
            endmodule"#,
        ),
        (
            "system task `$assert` inside an initial block",
            "module Top(output logic y);
                initial $assert(1'b1);
                assign y = 1'b0;
            endmodule",
        ),
        (
            "system task `$stacktrace`",
            "module Top(output logic y); initial $stacktrace; assign y = 0; endmodule",
        ),
        (
            "system function `$countdrivers` in an expression",
            "module Top(input logic a, output logic y); assign y = $countdrivers(a); endmodule",
        ),
    ];
    for (expected, source) in cases {
        let error = build_error(source);
        assert!(error.contains(expected), "{expected}: {error}");
    }
}

#[test]
fn timescale_queries_reject_packages_beneath_root() {
    for function in ["$timeunit", "$timeprecision"] {
        for item in [
            format!("assign y = {function}($root.P);"),
            format!("always_comb begin {function}($root.P); y = 0; end"),
            format!("always_comb begin void'({function}($root.P)); y = 0; end"),
            format!("assign y = $bits({function}($root.P));"),
            format!("localparam UNUSED = {function}($root.P); assign y = 0;"),
        ] {
            let source = format!(
                "package P; timeunit 100ns / 10ps; endpackage module Top(output int y); timeunit 1ns / 1ps; {item} endmodule"
            );
            let error = build_error(&source);
            assert!(
                error.contains("unknown timescale query design element `P`"),
                "{item}: {error}"
            );
        }
    }
}

#[test]
fn rejects_system_function_calls_with_invalid_arguments() {
    let cases = [
        (
            "invalid call of `$countones`: expected 1 argument, found 2",
            "module Top(input logic a, output logic y);
                always_comb begin $countones(a, a); y = a; end
            endmodule",
        ),
        (
            "invalid call of `$clog2`: expected 1 argument, found 0",
            "module Top(output int y); assign y = $clog2(); endmodule",
        ),
        (
            "invalid call of `$readmemh`: expected 2 to 4 arguments, found 5",
            r#"module Top(output logic [7:0] y);
                logic [7:0] mem [0:3];
                initial $readmemh("m.hex", mem, 0, 3, 99);
                assign y = mem[0];
            endmodule"#,
        ),
        (
            "invalid call of `$display`: a system task has no value",
            r#"module Top(output logic y); assign y = $display("x"); endmodule"#,
        ),
    ];
    for (expected, source) in cases {
        let error = build_error(source);
        assert!(error.contains(expected), "{expected}: {error}");
    }
}

#[test]
fn value_functions_called_as_statements_check_their_operands() {
    for source in [
        "module Top(input logic a, output logic y);
            always_comb begin $countones(zzz); y = a; end
        endmodule",
        "module Top(input logic a, output logic y);
            always_comb begin $bits(no_such_signal); y = a; end
        endmodule",
        "module Top(input logic a, output logic y);
            always_comb begin $dimensions(no_such_signal); y = a; end
        endmodule",
    ] {
        build_error(source);
    }
}

#[test]
fn value_functions_called_as_statements_evaluate_their_operands_once() {
    let source = r#"
        module Top(input logic [3:0] a, output logic y);
            function automatic logic [3:0] g(input logic [3:0] v);
                $display("g %0d", v);
                return v;
            endfunction
            always_comb begin
                $countones(g(a));
                y = a[0];
            end
        endmodule
    "#;
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("eval.sv"))], "Top")
        .build_cranelift()
        .unwrap();
    let a = sim.signal("a");
    bare(sim.drain_runtime_events());
    sim.modify(|io| io.set(a, 5u8)).unwrap();
    assert_eq!(
        bare(sim.drain_runtime_events()),
        vec![celox::RuntimeEvent::Display {
            message: b"g 5".to_vec(),
        }],
    );
}

fn initial_simulation(source: &str) -> celox::Simulation {
    celox::Simulation::from_sv_sources(vec![(source, Path::new("initial.sv"))], "Top")
        .build()
        .unwrap()
}

#[test]
fn initial_blocks_run_their_system_tasks_at_time_zero() {
    let source = r#"
        module Top(output logic [7:0] y);
            logic [15:0] a = 16'h1234;
            logic [7:0] b;
            initial begin
                b = a[0+:8];
                $display("b=%h", b);
                for (int i = 0; i < 2; i++) $write("%0d,", i);
                if (b == 8'h35) $display("unreachable");
                $error("e%0d", b - 8'h30);
            end
            assign y = b;
        endmodule
    "#;
    let mut sim = initial_simulation(source);
    let y = sim.signal("y");
    // The block runs as a process at time zero, not before it.
    assert_eq!(sim.get(y), 0u8.into());
    assert_eq!(bare(sim.drain_runtime_events()), Vec::new());
    assert_eq!(sim.step().unwrap(), Some(0));
    assert_eq!(sim.get(y), 0x34u8.into());
    assert_eq!(
        bare(sim.drain_runtime_events()),
        vec![
            celox::RuntimeEvent::Display {
                message: b"b=34".to_vec(),
            },
            celox::RuntimeEvent::Write {
                message: b"0,".to_vec(),
            },
            celox::RuntimeEvent::Write {
                message: b"1,".to_vec(),
            },
            celox::RuntimeEvent::Report(celox::Report::new(celox::Severity::Error, b"e4".to_vec())),
        ],
    );
    assert!(!sim.is_finished());
    assert_eq!(sim.step().unwrap(), None);
}

/// A severity task's message has the syntax of `$display` (IEEE 1800-2023
/// 20.10): a message that does not start with a string literal, and
/// arguments after the template's conversions, are displayed in decimal,
/// or as text when they are strings.
#[test]
fn severity_messages_convert_arguments_like_display() {
    let source = r#"
        module Top(output logic y);
            logic [7:0] v = 8'd10;
            string s = "str";
            initial begin
                $error($sformatf("e%0d :assert:", 3));
                $warning("w=", v);
                $info(s, v);
                $fatal(1, v);
            end
            assign y = 1'b0;
        endmodule
    "#;
    let mut sim = initial_simulation(source);
    sim.step().unwrap_err();
    let report = |severity, message: &[u8]| {
        celox::RuntimeEvent::Report(celox::Report::new(severity, message.to_vec()))
    };
    assert_eq!(
        bare(sim.drain_runtime_events()),
        vec![
            report(celox::Severity::Error, b"e3 :assert:"),
            report(celox::Severity::Warning, b"w= 10"),
            report(celox::Severity::Info, b"str 10"),
            report(celox::Severity::Fatal, b" 10"),
        ],
    );
}

#[test]
fn finish_in_an_initial_block_ends_the_simulation() {
    let source = r#"
        module Top(output logic y);
            initial begin
                $display("before");
                $finish;
                $display("after");
            end
            assign y = 1'b0;
        endmodule
    "#;
    let mut sim = initial_simulation(source);
    sim.step().unwrap();
    assert!(sim.is_finished());
    assert_eq!(
        bare(sim.drain_runtime_events()),
        vec![celox::RuntimeEvent::Display {
            message: b"before".to_vec(),
        }],
    );
}

/// A units number of `$timeformat` computed outside 2 to -15, or a negative
/// precision or field width, ends the simulation with an error, as a
/// constant one fails the analysis, before the format changes (IEEE
/// 1800-2023 20.4.3); so does a precision or field width above the most
/// Celox prints, which it does not bound silently.
#[test]
fn time_format_arguments_computed_out_of_range_fail_the_simulation() {
    const UNITS: &str = "units number is outside -15..2";
    const PRECISION: &str = "precision number is outside 0..";
    const WIDTH: &str = "minimum field width is outside 0..";
    const MOST_PRECISION: &str = "precision number above 4096 is not supported";
    const MOST_WIDTH: &str = "minimum field width above 4096 is not supported";
    let units = "n, 0, \"\", 0";
    let precision = "-9, n, \"\", 0";
    let width = "-9, 0, \"\", n";
    for (args, n, error) in [
        (units, -15, None),
        (units, 2, None),
        (units, -16, Some(UNITS)),
        (units, 3, Some(UNITS)),
        (units, 1_000_000, Some(UNITS)),
        (precision, 0, None),
        (precision, 4096, None),
        (precision, -1, Some(PRECISION)),
        (precision, 4097, Some(MOST_PRECISION)),
        (precision, i32::MAX, Some(MOST_PRECISION)),
        (width, 0, None),
        (width, 4096, None),
        (width, -1, Some(WIDTH)),
        (width, 4097, Some(MOST_WIDTH)),
        (width, i32::MAX, Some(MOST_WIDTH)),
    ] {
        let source = format!(
            r#"
            module Top(output logic y);
                int n = {n};
                initial begin
                    $timeformat(-9, 0, " ns", 0);
                    $timeformat({args});
                    $write("%t", 32'd7);
                end
                assign y = 1'b0;
            endmodule
            "#
        );
        let mut sim = initial_simulation(&source);
        let result = sim.step();
        let events = bare(sim.drain_runtime_events());
        match error {
            Some(error) => {
                let message = result.unwrap_err().to_string();
                assert!(message.contains(error), "{source}: {message}");
                assert_eq!(events, Vec::new(), "{source}");
            }
            None => {
                result.unwrap();
                assert_eq!(events.len(), 1, "{source}");
            }
        }
    }
}

/// The suffix of `$timeformat` keeps every byte it is written with, NUL
/// bytes too: IEEE 1800-2023 20.4.3 does not make it a `string`, whose
/// assignment would drop them (6.16).
#[test]
fn time_format_suffix_keeps_its_nul_bytes() {
    let source = r#"
        module Top(output logic y);
            initial begin
                $timeformat(-9, 0, "ns\000x", 0);
                $write("%t|", 32'd7);
                $timeformat(-9, 0, "\0ns", 0);
                $write("%t|", 32'd7);
                $timeformat(-9, 0, "", 0);
                $write("%t|", 32'd7);
            end
            assign y = 1'b0;
        endmodule
    "#;
    let mut sim = initial_simulation(source);
    sim.step().unwrap();
    let written: Vec<u8> = bare(sim.drain_runtime_events())
        .into_iter()
        .flat_map(|event| match event {
            celox::RuntimeEvent::Write { message } => message,
            event => panic!("{event:?}"),
        })
        .collect();
    assert_eq!(written, b"7ns\x00x|7\x00ns|7|".to_vec());
}

#[test]
fn time_format_runtime_suffix_limits_and_capture_order() {
    let source = r#"
        module Top(output logic y);
            string suffix;
            bit [279:0] raw_suffix;
            int calls;
            function automatic int change_suffix();
                suffix = "later";
                calls++;
                return 0;
            endfunction
            initial begin
                suffix = "0123456789abcdefghijklmnopqrstuv";
                $timeformat(-9, 0, suffix, change_suffix());
                $write("%t|", 32'd7);
                raw_suffix = 24'h410042;
                $timeformat(-9, 0, raw_suffix, 0);
                $write("%t|", 32'd7);
                raw_suffix = 24'h410000;
                $timeformat(-9, 0, raw_suffix, 0);
                $write("%t|%0d", 32'd7, calls);
            end
            assign y = 1'b0;
        endmodule
    "#;
    let mut sim = initial_simulation(source);
    sim.step().unwrap();
    let bytes: Vec<_> = bare(sim.drain_runtime_events())
        .into_iter()
        .flat_map(|event| match event {
            celox::RuntimeEvent::Write { message } => message,
            event => panic!("{event:?}"),
        })
        .collect();
    assert_eq!(bytes, b"70123456789abcdefghijklmnopqrstuv|7A\0B|7A\0\0|1");
    for decl in ["string", "bit [279:0]"] {
        let source = format!(
            r#"module Top(output bit y);
            {decl} suffix;
            initial begin
                suffix = "0123456789abcdefghijklmnopqrstuvw";
                $timeformat(-9, 0, suffix, 0);
            end
        endmodule"#
        );
        let mut sim = initial_simulation(&source);
        assert!(
            sim.step()
                .unwrap_err()
                .to_string()
                .contains("suffix longer than 32")
        );
    }
}

#[test]
fn time_format_captures_precision_in_its_numeric_context() {
    let source = r#"module Top;
        bit [2:0] p = 4;
        string suffix = "ns";
        initial begin
            $timeformat(-9, p + p, suffix, 0);
            $write("%0t", 7);
        end
    endmodule"#;
    let mut sim = initial_simulation(source);
    sim.step().unwrap();
    assert_eq!(
        bare(sim.drain_runtime_events()),
        vec![celox::RuntimeEvent::Write {
            message: b"7.00000000ns".to_vec(),
        }]
    );
}

#[test]
fn time_format_rejects_non_string_and_non_integral_suffixes() {
    for declaration in [
        "class C; endclass C suffix;",
        "real suffix;",
        "byte suffix[$];",
    ] {
        let source =
            format!("module Top; {declaration} initial $timeformat(-9, 0, suffix, 0); endmodule");
        let error =
            Simulator::from_sv_sources(vec![(source.as_str(), Path::new("suffix.sv"))], "Top")
                .build_cranelift()
                .unwrap_err()
                .to_string();
        assert!(error.contains("suffix must be a string"), "{error}");
    }
}

/// The escape sequences of a string literal (IEEE 1800-2023 5.9.1) are
/// decoded in the format and the string arguments of a display, in a file
/// output and in a `$timeformat` suffix, also those writing a byte that is
/// not UTF-8 text.
#[test]
fn string_literal_escapes_decode_in_system_tasks() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("escapes.txt");
    let source = format!(
        r#"
        module Top(output logic y);
            int fd;
            initial begin
                $write("<\101\x42\v\f\a\\\">");
                $write("%0d\377%0d|", 1, 2);
                $write("%s", "\x43\104\n");
                $timeformat(-9, 0, "ns\123", 0);
                $write("%t\n", 32'd7);
                fd = $fopen("{}", "w");
                $fwrite(fd, "\x41\377%0d\102", 3);
                $fclose(fd);
            end
            assign y = 1'b0;
        endmodule
        "#,
        path.display()
    );
    let mut sim = initial_simulation(&source);
    sim.step().unwrap();
    let written: Vec<u8> = bare(sim.drain_runtime_events())
        .into_iter()
        .flat_map(|event| match event {
            celox::RuntimeEvent::Write { message } => message,
            event => panic!("{event:?}"),
        })
        .collect();
    assert_eq!(
        written,
        b"<AB\x0b\x0c\x07\\\">1\xff2|CD\n7nsS\n".to_vec(),
        "{}",
        String::from_utf8_lossy(&written)
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"A\xff3B".to_vec());
}

#[test]
fn fatal_in_an_initial_block_fails_the_simulation() {
    let source = r#"
        module Top(output logic y);
            initial begin
                $display("before");
                $fatal(1, "boom %0d", 7);
                $display("after");
            end
            assign y = 1'b0;
        endmodule
    "#;
    let mut sim = initial_simulation(source);
    let error = sim.step().unwrap_err();
    assert!(error.to_string().contains("boom"), "{error}");
    assert_eq!(
        bare(sim.drain_runtime_events()),
        vec![
            celox::RuntimeEvent::Display {
                message: b"before".to_vec(),
            },
            celox::RuntimeEvent::Report(celox::Report::new(
                celox::Severity::Fatal,
                b"boom 7".to_vec()
            )),
        ],
    );
}

#[test]
fn initial_blocks_skip_the_operands_short_circuits_skip() {
    let source = r#"
        module Top(input logic a, output logic y);
            logic d;
            function automatic logic f(input logic v);
                $display("called");
                return v;
            endfunction
            initial begin
                d = 1'b1 || f(a);
                $display("%0d", d);
            end
            assign y = d;
        endmodule
    "#;
    let mut sim = initial_simulation(source);
    sim.step().unwrap();
    assert_eq!(
        bare(sim.drain_runtime_events()),
        vec![celox::RuntimeEvent::Display {
            message: b"1".to_vec(),
        }],
    );
}

#[test]
fn initial_blocks_that_read_design_state_run_at_time_zero() {
    let source = r#"
        module Top(input logic [3:0] a, output logic [3:0] y);
            logic [3:0] value = a + 4'd1;
            initial begin
                $display("value=%0d", value);
                if (a == 4'd0) $display("zero");
            end
            assign y = value;
        endmodule
    "#;
    let mut sim = initial_simulation(source);
    let y = sim.signal("y");
    sim.step().unwrap();
    // The initializer runs before the initial block.
    assert_eq!(
        bare(sim.drain_runtime_events()),
        vec![
            celox::RuntimeEvent::Display {
                message: b"value=1".to_vec(),
            },
            celox::RuntimeEvent::Display {
                message: b"zero".to_vec(),
            },
        ],
    );
    assert_eq!(sim.get(y), 1u8.into());
}

/// A nonblocking assignment in an `initial` process updates its target in
/// the NBA region: a `$display` in the same time slot sees the old value.
#[test]
fn nonblocking_assignments_in_initial_processes_update_after_the_display() {
    let source = r#"module Top(output logic y);
            logic v = 1'b0;
            initial begin v <= 1'b1; $display("%0d", v); end
            assign y = v;
        endmodule"#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("system_functions.sv"))], "Top")
            .build()
            .unwrap();
    sim.run_until(0).unwrap();
    let y = sim.signal("y");
    assert_eq!(sim.get(y), 1u8.into());
    assert_eq!(
        bare(sim.drain_runtime_events()),
        vec![celox::RuntimeEvent::Display {
            message: b"0".to_vec()
        }]
    );
}

#[test]
fn rejects_countbits_with_missing_or_omitted_arguments() {
    for args in ["", "a", "a,", ", a", "a, '1,", "a,, '1"] {
        let source = format!(
            "module Top(input logic a, output int y); assign y = $countbits({args}); endmodule"
        );
        let error = build_error(&source);
        assert!(error.contains("$countbits"), "{args}: {error}");
    }
}

#[test]
fn countbits_called_as_a_statement_evaluates_all_arguments_once() {
    let source = r#"
        module Top(input logic [3:0] a, output logic y);
            function automatic logic [3:0] value(input logic [3:0] v);
                $display("value %0d", v);
                return v;
            endfunction
            function automatic logic control(input logic v);
                $display("control %0d", v);
                return v;
            endfunction
            always_comb begin
                $countbits(value(a), control(a[0]), control(a[1]));
                y = a[0];
            end
        endmodule
    "#;
    let mut sim =
        Simulator::from_sv_sources(vec![(source, Path::new("countbits_statement.sv"))], "Top")
            .build_cranelift()
            .unwrap();
    let a = sim.signal("a");
    bare(sim.drain_runtime_events());
    sim.modify(|io| io.set(a, 5u8)).unwrap();
    assert_eq!(
        bare(sim.drain_runtime_events()),
        vec![
            celox::RuntimeEvent::Display {
                message: b"value 5".to_vec()
            },
            celox::RuntimeEvent::Display {
                message: b"control 1".to_vec()
            },
            celox::RuntimeEvent::Display {
                message: b"control 0".to_vec()
            },
        ]
    );
}

#[test]
fn dimensions_rejects_undefined_constant_operands() {
    for source in [
        "module Top(output int y); localparam N = $dimensions(missing); assign y = 0; endmodule",
        "module Top(output int y); if ($dimensions(missing) == 1) assign y = 1; else assign y = 0; endmodule",
    ] {
        build_error(source);
    }
}

#[test]
fn dimensions_rejects_zero_size_casts() {
    for statement in [
        "assign y = $dimensions(logic)'(1'b1);",
        "localparam P = $dimensions(logic)'(1'b1); assign y = P;",
        "localparam N = $dimensions(logic); assign y = N'(1'b1);",
        "localparam N = $dimensions(real); assign y = N'(1'b1);",
    ] {
        build_error(&format!("module Top(output int y); {statement} endmodule"));
    }
}

#[test]
fn dimensions_rejects_malformed_pattern_arguments() {
    for statement in [
        "assign y = $dimensions(f('{8'h1, 8'h2, 8'h3}));",
        "localparam N = $dimensions(f('{8'h1, 8'h2, 8'h3})); assign y = 0;",
    ] {
        build_error(&format!(
            "module Top(output int y); function automatic logic [7:0] f(input logic [7:0] a [0:1]); return a[0]; endfunction {statement} endmodule"
        ));
    }
}

#[test]
fn unpacked_dimensions_rejects_undefined_operands() {
    for source in [
        "module Top(output int y); assign y = $unpacked_dimensions(missing); endmodule",
        "module Top(output int y); localparam N = $unpacked_dimensions(missing); assign y = 0; endmodule",
        "module Top(output int y); if ($unpacked_dimensions(missing) == 1) assign y = 1; else assign y = 0; endmodule",
        "module Top(input logic a, output logic y); always_comb begin $unpacked_dimensions(missing); y = a; end endmodule",
    ] {
        build_error(source);
    }
}

#[test]
fn unpacked_dimensions_rejects_excess_indices() {
    for operand in ["a[0][3][0]", "a[0][3][0:0]", "a[0][3][0 +: 1]"] {
        for use_site in [
            format!("assign y = $unpacked_dimensions({operand});"),
            format!("localparam N = $unpacked_dimensions({operand}); assign y = 0;"),
            format!("always_comb begin $unpacked_dimensions({operand}); y = 0; end"),
        ] {
            build_error(&format!(
                "module Top(output int y); logic [7:0] a [0:1]; {use_site} endmodule"
            ));
        }
    }
}

#[test]
fn unpacked_dimensions_rejects_zero_size_casts() {
    for statement in [
        "assign y = $unpacked_dimensions(logic)'(1'b1);",
        "localparam P = $unpacked_dimensions(logic)'(1'b1); assign y = P;",
        "localparam N = $unpacked_dimensions(logic); assign y = N'(1'b1);",
    ] {
        build_error(&format!("module Top(output int y); {statement} endmodule"));
    }
}

#[test]
fn unpacked_dimensions_rejects_malformed_pattern_arguments() {
    for statement in [
        "assign y = $unpacked_dimensions(f('{8'h1, 8'h2, 8'h3}));",
        "localparam N = $unpacked_dimensions(f('{8'h1, 8'h2, 8'h3})); assign y = 0;",
    ] {
        build_error(&format!(
            "module Top(output int y); function automatic logic [7:0] f(input logic [7:0] a [0:1]); return a[0]; endfunction {statement} endmodule"
        ));
    }
}

#[test]
fn unpacked_dimensions_rejects_invalid_range_bounds() {
    for operand in [
        "a[0][MISSING:0]",
        "a[0][0:MISSING]",
        "a[0][MISSING +: 1]",
        "a[0][(MISSING == 0) +: 1]",
        "a[0][(0 << MISSING) +: 1]",
        "a[0][0 +: MISSING]",
        "a[0][0 +: 0]",
    ] {
        for use_site in [
            format!("assign y = $unpacked_dimensions({operand});"),
            format!("localparam N = $unpacked_dimensions({operand}); assign y = 0;"),
        ] {
            build_error(&format!(
                "module Top(output int y); logic [7:0] a [0:1][0:2]; {use_site} endmodule"
            ));
        }
    }
}

#[test]
fn unpacked_dimensions_rejects_function_argument_count() {
    for declaration in [
        "function int f(input int a); return a; endfunction",
        "function int f; input int a; begin f = a; end endfunction",
        "function int f(input int a, input int b = 2); return a + b; endfunction",
    ] {
        for arguments in ["", "1, 2, 3"] {
            for use_site in [
                format!("assign y = $unpacked_dimensions(f({arguments}));"),
                format!("localparam N = $unpacked_dimensions(f({arguments})); assign y = 0;"),
            ] {
                build_error(&format!(
                    "module Top(output int y); {declaration} {use_site} endmodule"
                ));
            }
        }
    }
    build_error(
        "module Top(output int y); function int f(input int a); return a; endfunction assign y = $unpacked_dimensions(f(1, 2)); endmodule",
    );
}

#[test]
fn unpacked_dimensions_rejects_nonwritable_function_arguments() {
    for direction in ["output", "inout"] {
        for operand in ["1 + 2", "1", "int'(a)", "{a, 1'b0}", "P", "P[0]"] {
            for use_site in [
                format!("assign y = $unpacked_dimensions(f({operand}));"),
                format!("localparam N = $unpacked_dimensions(f({operand})); assign y = 0;"),
            ] {
                build_error(&format!(
                    "module Top(output int y); int a; localparam int P = 1; function int f({direction} int x); x = 4; return x; endfunction {use_site} endmodule"
                ));
            }
        }
    }
}

#[test]
fn dimension_queries_reject_four_state_parameter_output_actuals() {
    for query in ["$unpacked_dimensions", "$dimensions"] {
        for direction in ["output", "inout"] {
            for value in ["4'bxxxx", "4'bzzzz", "4'b10xz"] {
                for operand in ["P", "P[0]", "{a, P}", "{P, a}"] {
                    for use_site in [
                        format!("assign y = {query}(f({operand}));"),
                        format!("localparam N = {query}(f({operand})); assign y = N;"),
                    ] {
                        let diagnostic = build_error(&format!(
                            "module Top(output int y); logic [3:0] a; localparam logic [3:0] P = {value}; function int f({direction} logic [7:0] x); x = 0; f = 1; endfunction {use_site} endmodule"
                        ));
                        assert!(
                            diagnostic.contains("non-writable argument")
                                || diagnostic.contains("operand of"),
                            "{query}({operand}), {direction}, {value}, {use_site}: {diagnostic}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn unpacked_dimensions_rejects_omitted_required_arguments() {
    for arguments in [",", "1,", ", 2, ,", ", , 3"] {
        for use_site in [
            format!("assign y = $unpacked_dimensions(f({arguments}));"),
            format!("localparam N = $unpacked_dimensions(f({arguments})); assign y = 0;"),
        ] {
            build_error(&format!(
                "module Top(output int y); function int f(input int a = 1, input int b, input int c = 3); return a + b + c; endfunction {use_site} endmodule"
            ));
        }
    }
}

#[test]
fn queue_index_queries_still_check_the_remaining_terms() {
    for (array, index) in [
        ("q[$]", "$-missing"),
        ("q[$]", "$-(missing == 1)"),
        ("q[$]", "$-f(1)"),
        ("q[4]", "$-1"),
        ("q[]", "$-1"),
        ("q[int]", "$-1"),
    ] {
        for query in ["$bits", "$dimensions"] {
            build_error(&format!(
                "module Top(output int n); int {array}; function int f(); return 1; endfunction
                 initial n = {query}(q[{index}]); endmodule"
            ));
        }
    }
}

#[test]
fn dimension_queries_reject_invalid_indices() {
    for query in ["$unpacked_dimensions", "$dimensions"] {
        for index in [
            "MISSING",
            "(MISSING == 0)",
            "(0 << MISSING)",
            "f()",
            "f(1, 2)",
        ] {
            for statement in [
                format!("assign y = {query}(a[{index}]);"),
                format!("localparam N = {query}(a[{index}]); assign y = N;"),
            ] {
                build_error(&format!(
                    "module Top(output int y); logic [7:0] a [0:1][0:2]; function int f(input int x); return x; endfunction {statement} endmodule"
                ));
            }
        }
    }
}

#[test]
fn urandom_initial_processes_have_separate_default_streams() {
    let source = r#"
        module Top(output int unsigned a, b, replay_a, replay_b);
            function automatic int unsigned draw(); return $urandom(); endfunction
            initial begin a = draw(); a = draw(); end
            initial begin b = draw(); b = draw(); end
            initial begin
                replay_a = $urandom(123); replay_a = draw();
                replay_b = $urandom(123); replay_b = draw();
            end
        endmodule
    "#;
    let mut sim = initial_simulation(source);
    sim.step().unwrap();
    assert_ne!(sim.get(sim.signal("a")), sim.get(sim.signal("b")));
    assert_eq!(
        sim.get(sim.signal("replay_a")),
        sim.get(sim.signal("replay_b"))
    );
}

#[test]
fn urandom_rejects_invalid_seeds_and_constant_value_contexts() {
    for item in [
        "always_ff @(posedge clk) y <= $urandom(1, 2);",
        "always_ff @(posedge clk) y <= $urandom(,);",
        "always_ff @(posedge clk) y <= $urandom(.seed(1));",
        "always_ff @(posedge clk) y <= $urandom(int);",
        "always_ff @(posedge clk) y <= $urandom(1.5);",
        "int seeds[2]; always_ff @(posedge clk) y <= $urandom(seeds);",
        "localparam UNUSED = $urandom; assign y=0;",
        "localparam UNUSED = 0 && $urandom; assign y=0;",
    ] {
        let source = format!("module Top(input logic clk, output int y); {item} endmodule");
        let error = build_error(&source);
        assert!(error.contains("urandom"), "{item}: {error}");
    }
    // A query inspects the return type without executing the RNG; an
    // element of an unpacked array is still a valid integral seed.
    let source = "module Top(input logic clk, output int width, value); int seeds[2]; localparam W=$bits($urandom()); assign width=W; always_ff @(posedge clk) value <= $urandom(seeds[0]); endmodule";
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("random_query.sv"))], "Top")
        .build_cranelift()
        .unwrap();
    assert_eq!(sim.get(sim.signal("width")), 32u32.into());
}

#[test]
fn initial_random_seed_query_reproduces_the_first_process_stream() {
    let mut sim = initial_simulation(
        r#"
        module Top(output int unsigned seed, queried, draw, replay, process_seed);
            initial begin
                seed = $get_initial_random_seed;
                draw = $urandom;
                process_seed = $urandom(seed);
                queried = $get_initial_random_seed();
                replay = $urandom;
            end
        endmodule
        "#,
    );
    sim.step().unwrap();
    let mut read = |name| sim.get(sim.signal(name));
    // The initialization RNG's first draw seeds the first static process
    // (18.14.1). Querying the seed does not advance either stream.
    assert_eq!(read("seed"), read("queried"));
    assert_ne!(read("seed"), read("process_seed"));
    assert_eq!(read("draw"), read("replay"));

    let error = build_error(
        "module Top(output int value); initial value = $get_initial_random_seed(1); endmodule",
    );
    assert!(error.contains("$get_initial_random_seed"), "{error}");
}

#[test]
fn urandom_default_seeds_follow_mixed_static_process_order() {
    fn draws(extra: &str) -> Vec<BigUint> {
        let source = format!(
            r#"
            module Top(input logic clk, output int unsigned early, comb, clocked, late, extra);
              initial early = $urandom;
              always_comb comb = $urandom;
              always_ff @(posedge clk) clocked <= $urandom;
              initial late = $urandom;
              {extra}
            endmodule
        "#
        );
        let mut sim = initial_simulation(&source);
        sim.add_clock("clk", 2, 1);
        sim.step().unwrap();
        sim.step().unwrap();
        ["early", "comb", "clocked", "late"]
            .into_iter()
            .map(|name| sim.get(sim.signal(name)))
            .collect()
    }
    let baseline = draws("");
    for extra in [
        "always_ff @(posedge clk) extra <= $urandom;",
        "initial extra = $urandom;",
        "always_comb extra = $urandom;",
        "always @* extra = $urandom;",
    ] {
        assert_eq!(draws(extra), baseline, "appended process: {extra}");
    }
    for (i, value) in baseline.iter().enumerate() {
        for other in &baseline[i + 1..] {
            assert_ne!(value, other);
        }
    }
}

#[test]
fn urandom_comb_starts_after_initial_procedures() {
    let source = r#"
        module Child(input int seed, output int unsigned value);
          always_comb begin value = $urandom(seed); $display("comb=%0d", seed); end
        endmodule
        module Top(output int unsigned value);
          int seed;
          Child child(seed, value);
          initial begin seed = 17; $display("initial"); end
        endmodule
    "#;
    let mut sim = initial_simulation(source);
    assert!(bare(sim.drain_runtime_events()).is_empty());
    sim.step().unwrap();
    assert_eq!(
        bare(sim.drain_runtime_events()),
        vec![
            celox::RuntimeEvent::Display {
                message: b"initial".to_vec()
            },
            celox::RuntimeEvent::Display {
                message: b"comb=17".to_vec()
            },
        ]
    );
    let value = sim.get(sim.signal("value"));
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("value")), value);
    assert!(bare(sim.drain_runtime_events()).is_empty());
}

#[test]
fn urandom_comb_interpreter_preserves_activation_and_unknown_masks() {
    let source = r#"
        module Top(input logic trigger, output logic echo, output int unsigned value);
          function automatic int unsigned draw(); return $urandom; endfunction
          always_comb begin echo = trigger; value = draw(); end
        endmodule
    "#;
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("random_interp.sv"))], "Top")
        .four_state(true)
        .build_interpreter()
        .unwrap();
    let trigger = sim.signal("trigger");
    let value = sim.signal("value");
    sim.modify(|io| io.set(trigger, 0u8)).unwrap();
    let first = sim.get(value);
    sim.modify(|io| io.set_four_state(trigger, 0u8.into(), 1u8.into()))
        .unwrap();
    let second = sim.get(value);
    assert_ne!(first, second);
    assert_eq!(sim.get_four_state(value).1, 0u8.into());
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(value), second);
}

#[test]
fn urandom_declaration_initializers_have_distinct_stable_streams() {
    fn run(extra: &str) -> Vec<BigUint> {
        let source = format!(
            r#"
            module Top(output int unsigned first, second, observed_first, observed_second);
              int unsigned a = $urandom;
              int unsigned b = $urandom;
              assign first = a;
              assign second = b;
              initial begin observed_first = a; observed_second = b; end
              {extra}
            endmodule
        "#
        );
        let mut sim = initial_simulation(&source);
        sim.step().unwrap();
        ["first", "second", "observed_first", "observed_second"]
            .map(|name| sim.get(sim.signal(name)))
            .to_vec()
    }
    let baseline = run("");
    assert_ne!(baseline[0], 0u8.into());
    assert_ne!(baseline[1], 0u8.into());
    assert_ne!(baseline[0], baseline[1]);
    assert_eq!(baseline[0], baseline[2]);
    assert_eq!(baseline[1], baseline[3]);
    assert_eq!(baseline, run("int unsigned later = $urandom;"));
}

#[test]
fn urandom_parameter_storage_does_not_consume_default_seeds() {
    fn run(parameter: &str) -> BigUint {
        let source = format!(
            r#"
            module Top(output int unsigned value);
              {parameter}
              initial value = $urandom;
            endmodule
        "#
        );
        let mut sim = initial_simulation(&source);
        sim.step().unwrap();
        sim.get(sim.signal("value"))
    }
    let baseline = run("");
    for parameter in [
        "parameter logic [7:0] A[0:0] = '{0};",
        "localparam logic [7:0] A[0:0] = '{0};",
    ] {
        assert_eq!(run(parameter), baseline, "{parameter}");
    }
}

/// Drive a rising edge of `clk` at `time`, then drain the runtime events.
fn rising_edge_at(sim: &mut celox::Simulation, time: u64) -> Vec<celox::RuntimeEvent> {
    let clk = sim.signal("clk");
    sim.run_until(time).unwrap();
    sim.modify(|io| io.set(clk, 1u8)).unwrap();
    sim.run_until(time).unwrap();
    sim.modify(|io| io.set(clk, 0u8)).unwrap();
    sim.run_until(time).unwrap();
    bare(sim.drain_runtime_events())
}

fn displays(lines: &[&str]) -> Vec<celox::RuntimeEvent> {
    lines
        .iter()
        .map(|line| celox::RuntimeEvent::Display {
            message: line.as_bytes().to_vec(),
        })
        .collect()
}

#[test]
fn time_counts_the_global_precision_in_the_unit_of_the_caller() {
    // IEEE 1800-2023 20.3: a Simulation counts the global precision, 1 ps;
    // `$time` rounds to the caller's unit and `$stime` keeps 32 bits.
    let source = r#"
        package P;
            timeunit 100ps / 1ps;
            function automatic longint now();
                return $time;
            endfunction
        endpackage
        module Top(input logic clk, input logic [7:0] a, output logic [31:0] y);
            timeunit 1ns; timeprecision 1ps;
            Child child(.clk(clk));
            initial $display("initial %0d", $time);
            always_ff @(posedge clk) $display("top %0d %0d %0d", $time, $stime, P::now());
            always_comb y = a + $stime;
        endmodule
        module Child(input logic clk);
            timeunit 10ps / 1ps;
            always_ff @(posedge clk) $display("child %0d", $time);
        endmodule
    "#;
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("time.sv"))], "Top")
        .build()
        .unwrap();
    let (a, y) = (sim.signal("a"), sim.signal("y"));
    sim.run_until(0).unwrap();
    assert_eq!(bare(sim.drain_runtime_events()), displays(&["initial 0"]));
    // 1.499 ns rounds down, 149.9 x 10 ps up; 1.5 ns, a half, rounds up.
    // The package function counts the unit of its package.
    assert_eq!(
        rising_edge_at(&mut sim, 1_499),
        displays(&["top 1 1 15", "child 150"]),
    );
    assert_eq!(
        rising_edge_at(&mut sim, 1_500),
        displays(&["top 2 2 15", "child 150"]),
    );
    assert_eq!(
        rising_edge_at(&mut sim, 2_494),
        displays(&["top 2 2 25", "child 249"]),
    );
    // Past 32 bits of the caller's unit, `$stime` wraps.
    let late = ((1u64 << 32) + 3) * 1_000;
    assert_eq!(
        rising_edge_at(&mut sim, late),
        displays(&["top 4294967299 3 42949672990", "child 429496729900"]),
    );
    // A combinational process reads the time when its inputs change, not
    // when the time does.
    assert_eq!(sim.get(y), 0u32.into());
    sim.modify(|io| io.set(a, 5u8)).unwrap();
    sim.run_until(late).unwrap();
    assert_eq!(sim.get(y), 8u32.into());
}

#[test]
fn time_reaches_a_module_that_reads_it_only_combinationally() {
    let source = r#"
        module Top(input logic [7:0] a, output logic [63:0] y);
            assign y = a + $time;
        endmodule
    "#;
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("time.sv"))], "Top")
        .build()
        .unwrap();
    let (a, y) = (sim.signal("a"), sim.signal("y"));
    // No work is due at 7 ns: the run moves the time without a round.
    sim.run_until(7_000).unwrap();
    sim.modify(|io| io.set(a, 5u8)).unwrap();
    sim.run_until(7_000).unwrap();
    assert_eq!(sim.get(y), 12u64.into());
}

#[test]
fn delays_count_the_time_unit_of_their_scope() {
    // IEEE 1800-2023 3.14.1: `#3` waits three time units of its module, here
    // 3 ns and 30 ps, which a Simulation counts in 1 ps.
    let source = r#"
        module Top;
            timeunit 1ns / 1ps;
            Child child();
            initial begin
                #3 $display("top %0d", $time);
            end
        endmodule
        module Child;
            timeunit 10ps / 1ps;
            initial begin
                #3 $display("child %0d", $time);
            end
        endmodule
    "#;
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("delay.sv"))], "Top")
        .build()
        .unwrap();
    assert_eq!(sim.step().unwrap(), Some(0));
    assert_eq!(sim.step().unwrap(), Some(30));
    assert_eq!(bare(sim.drain_runtime_events()), displays(&["child 3"]));
    assert_eq!(sim.step().unwrap(), Some(3_000));
    assert_eq!(bare(sim.drain_runtime_events()), displays(&["top 3"]));
}

#[test]
fn interface_functions_read_the_time_in_their_own_unit() {
    let source = r#"
        interface Clock;
            timeunit 10ps / 1ps;
            function automatic longint now();
                return $time;
            endfunction
        endinterface
        module Top(input logic clk);
            timeunit 1ns / 1ps;
            Clock bus();
            always_ff @(posedge clk) $display("top %0d %0d", $time, bus.now());
        endmodule
    "#;
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("time.sv"))], "Top")
        .build()
        .unwrap();
    assert_eq!(rising_edge_at(&mut sim, 2_000), displays(&["top 2 200"]));
}

#[test]
fn time_is_not_a_constant_expression() {
    let error = build_error(
        "module Top(output logic [63:0] y);
            localparam logic [63:0] T = $time;
            assign y = T;
        endmodule",
    );
    assert!(
        error.contains("$time") && error.contains("constant-value expression"),
        "{error}"
    );
}

#[test]
fn functions_that_read_the_simulation_state_are_no_constant_functions() {
    // IEEE 1800-2023 13.4.3: whether or not the call is reached, and in the
    // functions that call such a function.
    for (function, call) in [
        (
            "function automatic int f(input int x);
                if (x > 0) return x; else return int'($time);
            endfunction",
            "f(1)",
        ),
        (
            "function automatic int f(input int x);
                if (x > 0) return x; else return int'($stime);
            endfunction
            function automatic int g(input int x);
                return x > 0 ? x : f(x);
            endfunction",
            "g(1)",
        ),
        (
            "function automatic int state_reader(); return int'($time); endfunction
            function automatic int f(); if (0) state_reader(); return 1; endfunction",
            "f()",
        ),
        (
            "function automatic int state_reader(); return int'($stime); endfunction
            function automatic int f(); if (0) state_reader(); return 1; endfunction
            function automatic int g(); if (0) f(); return 2; endfunction",
            "g()",
        ),
        (
            "function automatic int state_reader(); return $urandom; endfunction
            function automatic int f(); if (0) state_reader(); return 1; endfunction",
            "f()",
        ),
        (
            "function automatic void state_reader(); int x; x = int'($time); endfunction
            function automatic int f(); if (0) state_reader(); return 1; endfunction",
            "f()",
        ),
        (
            "function automatic int f(); if (0) return int'($time); return 1; endfunction",
            "f()",
        ),
        (
            "function automatic int f(input int x, input int seed = $urandom);
                return x;
            endfunction",
            "f(1, 2)",
        ),
    ] {
        let error = build_error(&format!(
            "module Top(output logic [7:0] y);
                {function}
                localparam int P = {call};
                assign y = P;
            endmodule"
        ));
        assert!(
            error.contains("not permitted in constant function"),
            "{call}: {error}"
        );
    }
}

#[test]
fn constant_functions_reject_state_reads_in_selectors() {
    for statement in [
        "x[$time] = 1;",
        "x[$stime +: 1] = 1;",
        "x[31 - $time -: 1] = 1;",
        "{x[0], x[$time]} = 2'b01;",
        "x[now()] = 1;",
        "x[0] = x[now()];",
        "x[x[now()]] = 1;",
        "x[0] = x[x[now()]];",
        "x[$time ? 1 : 0] = 1;",
        "x[int'($stime)] = 1;",
        "x[$urandom] = 1;",
        "x[0] = {x[now()], x[0]};",
    ] {
        let source = format!(
            r#"
            module Top(output logic [7:0] y);
              function automatic int now(); return int'($time); endfunction
              function automatic int f();
                int x;
                if (0) begin {statement} end
                return 7;
              endfunction
              localparam int P = f();
              assign y = P;
            endmodule
        "#
        );
        let error = build_error(&source);
        assert!(
            error.contains("not permitted in constant function"),
            "{statement}: {error}"
        );
    }
}

#[test]
fn constant_functions_accept_pure_selector_calls_and_ignore_task_selectors() {
    let source = r#"
        module Top(output logic [7:0] y);
          function automatic int index(input int n); return n; endfunction
          function automatic int now(); return int'($time); endfunction
          function automatic int f();
            int x = 0;
            x[index(1)] = 1;
            $display("%0d", x[now()]);
            return x[index(1)] + 1;
          endfunction
          localparam int P = f();
          assign y = P;
        endmodule
    "#;
    let mut sim =
        Simulator::from_sv_sources(vec![(source, Path::new("constant_selectors.sv"))], "Top")
            .build()
            .unwrap();
    assert_eq!(sim.get(sim.signal("y")), 2u8.into());
}

#[test]
fn state_files_keep_the_time_in_their_schedule() {
    let source = r#"
        module Top(input logic clk);
            timeunit 1ns / 1ps;
            always_ff @(posedge clk) $display("%0d", $time);
        endmodule
    "#;
    let build = || {
        celox::Simulation::from_sv_sources(vec![(source, Path::new("time.sv"))], "Top")
            .build()
            .unwrap()
    };
    let mut sim = build();
    sim.run_until(5_000).unwrap();
    let file = sim.save_state().unwrap();
    // A Simulator has no time, also after loading a timed simulation's state.
    let mut untimed = Simulator::from_sv_sources(vec![(source, Path::new("time.sv"))], "Top")
        .build()
        .unwrap();
    untimed.load_state(&file).unwrap();
    let clk = untimed.event("clk");
    untimed.tick(clk).unwrap();
    assert_eq!(bare(untimed.drain_runtime_events()), displays(&["0"]));
    // A Simulation continues at the saved time.
    let mut timed = build();
    timed.load_state(&file).unwrap();
    assert_eq!(rising_edge_at(&mut timed, 5_000), displays(&["5"]));
}

#[test]
fn constant_functions_ignore_the_arguments_of_their_system_tasks() {
    // IEEE 1800-2023 13.4.3: a constant function ignores its system task
    // calls, so the `$time` of a message does not make it nonconstant.
    let source = r#"
        module Top(output logic [7:0] y);
            function automatic int f(input int x);
                $display("%0d", $time);
                return x + 1;
            endfunction
            localparam int P = f(4);
            assign y = P;
        endmodule
    "#;
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("constant.sv"))], "Top")
        .build()
        .unwrap();
    let y = sim.signal("y");
    assert_eq!(sim.get(y), 5u8.into());
}

#[test]
fn time_is_zero_in_a_simulator_without_time() {
    let source = r#"
        module Top(input logic clk);
            always_ff @(posedge clk) $display("%0d %0d", $time, $stime);
        endmodule
    "#;
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("time.sv"))], "Top")
        .build()
        .unwrap();
    let clk = sim.event("clk");
    sim.tick(clk).unwrap();
    assert_eq!(bare(sim.drain_runtime_events()), displays(&["0 0"]));
}

#[test]
fn exit_warnings_survive_analyzer_errors() {
    for source in [
        r#"module Top(output int y);
            function automatic int f(); $exit; return 2; endfunction
            localparam int N = f();
            always_comb #1 y = N;
        endmodule"#,
        r#"package P;
            function automatic int f(); $exit; return 2; endfunction
            localparam int N = f();
            localparam int BAD = missing();
        endpackage
        module Top(output int y); assign y = P::N; endmodule"#,
    ] {
        let error = Simulator::from_sv_sources(vec![(source, Path::new("error.sv"))], "Top")
            .build_cranelift()
            .unwrap_err();
        assert_eq!(
            exit_warning_locations(error.warnings()),
            vec![source_position(source, "$exit;")],
            "{error}"
        );
    }
}

#[test]
fn exit_warnings_survive_simulator_initialization_errors() {
    let source = "module Top(output int y); initial $exit; assign y = 1; endmodule";
    let dir = tempfile::tempdir().unwrap();
    // A directory cannot be opened as a VCD file, after compilation succeeded.
    let builder =
        || Simulator::from_sv_sources(vec![(source, Path::new("init.sv"))], "Top").vcd(dir.path());
    let mut errors = vec![
        builder().build_cranelift().unwrap_err(),
        builder().build_interpreter().unwrap_err(),
        builder().build_tiered().unwrap_err(),
        builder().build_wasm().unwrap_err(),
        celox::Simulation::from_sv_sources(vec![(source, Path::new("init.sv"))], "Top")
            .vcd(dir.path())
            .build_cranelift()
            .unwrap_err(),
    ];
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    errors.push(builder().build_native().unwrap_err());
    for error in errors {
        assert_eq!(
            exit_warning_locations(error.warnings()),
            vec![source_position(source, "$exit;")]
        );
    }
}

#[test]
fn review_warnings_survive_test_runner_errors() {
    let source = r#"module Top(output int y);
        function automatic int value(); $exit; return 1; endfunction
        localparam int N = value();
        assign y = N;
    endmodule"#;
    let builder = || Simulator::from_sv_sources(vec![(source, Path::new("testbench.sv"))], "Top");
    let mut errors = vec![
        builder().run_test().unwrap_err(),
        builder().run_test_cranelift().unwrap_err(),
        builder().run_test_detailed().unwrap_err(),
    ];
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    errors.push(builder().run_test_native().unwrap_err());
    for error in errors {
        assert!(
            error.to_string().contains("no initial block found"),
            "{error}"
        );
        assert_eq!(
            exit_warning_locations(error.warnings()),
            vec![source_position(source, "$exit;")]
        );
    }
}

#[test]
fn scope_randomize_survives_all_optimization_levels() {
    let source = r#"
        module Top(input bit clk, output logic [980:0] value);
            always @(posedge clk) void'(std::randomize(value));
        endmodule
    "#;
    for level in [
        celox::OptLevel::O0,
        celox::OptLevel::O1,
        celox::OptLevel::O2,
    ] {
        for four_state in [false, true] {
            let mut sim = Simulator::from_sv_sources(
                vec![(source, Path::new("randomize_optimization.sv"))],
                "Top",
            )
            .opt_level(level)
            .four_state(four_state)
            .build_native()
            .unwrap();
            let value = sim.signal("value");
            let clk = sim.event("clk");
            let checkpoint = sim.checkpoint().unwrap();
            sim.tick(clk).unwrap();
            let first = sim.get(value);
            assert!(first.bits() > 64, "{level:?} four_state={four_state}");
            if four_state {
                assert_eq!(sim.get_four_state(value).1, 0u8.into());
            }
            sim.restore(&checkpoint).unwrap();
            sim.tick(clk).unwrap();
            assert_eq!(sim.get(value), first, "{level:?} four_state={four_state}");
        }
    }
}

/// A signed value that %t converts keeps its sign when it is scaled to the
/// smallest time precision, as Icarus 13.0 prints it. Verilator 5.052 prints
/// the 32-bit pattern of an `int` as unsigned (4294967294000 for -2), so
/// this is no suite case.
#[test]
fn time_format_keeps_the_sign_of_signed_values() {
    let source = r#"
        `timescale 1ns/1ps
        module Top(input logic go);
            int n;
            logic signed [7:0] s;
            always_comb begin
                n = -2;
                s = -8'sd3;
                if (go) $display("[%0t] [%0t]", n, s);
            end
        endmodule
    "#;
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("signed_time.sv"))], "Top")
        .build_cranelift()
        .unwrap();
    let go = sim.signal("go");
    sim.modify(|io| io.set(go, 0u8)).unwrap();
    sim.drain_runtime_events();
    sim.modify(|io| io.set(go, 1u8)).unwrap();
    let messages: Vec<_> = sim
        .drain_runtime_events()
        .into_iter()
        .map(|event| match event {
            celox::RuntimeEvent::Display { message } => message,
            event => panic!("unexpected event: {event:?}"),
        })
        .collect();
    assert_eq!(messages, vec![b"[-2000] [-3000]".to_vec()]);
}

/// A triple-quoted string literal that %t converts is its packed bytes too
/// (IEEE 1800-2023 5.9), scaled like any other value. Verilator 5.052 prints
/// 65000; Icarus 13.0 cannot parse triple-quoted literals, so this is no
/// suite case.
#[test]
fn time_format_scales_triple_quoted_literals() {
    let source = r#"
        `timescale 1ns/1ps
        module Top(input logic go);
            always_comb if (go) $display("[%0t]", """A""");
        endmodule
    "#;
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("triple_time.sv"))], "Top")
        .build_cranelift()
        .unwrap();
    let go = sim.signal("go");
    sim.modify(|io| io.set(go, 0u8)).unwrap();
    sim.drain_runtime_events();
    sim.modify(|io| io.set(go, 1u8)).unwrap();
    let messages: Vec<_> = sim
        .drain_runtime_events()
        .into_iter()
        .map(|event| match event {
            celox::RuntimeEvent::Display { message } => message,
            event => panic!("unexpected event: {event:?}"),
        })
        .collect();
    assert_eq!(messages, vec![b"[65000]".to_vec()]);
}

/// A `string` value has no time to report: %t of one is rejected rather than
/// printing its storage handle. Verilator 5.052 rejects it too ("format of
/// '%t' illegal with non-numeric argument"); Icarus 13.0 prints the
/// conversion unformatted.
#[test]
fn time_format_rejects_string_operands() {
    for timescale in ["`timescale 1ns/1ps", "`timescale 1ns/1ns"] {
        let source = format!(
            "{timescale}\nmodule Top(input logic go); string s = \"A\"; always_comb if (go) $display(\"[%0t]\", s); endmodule"
        );
        let error =
            Simulator::from_sv_sources(vec![(source.as_str(), Path::new("string_time.sv"))], "Top")
                .build_cranelift()
                .expect_err("a string %t operand must be rejected")
                .to_string();
        assert!(
            error.contains("string operand of a %t conversion"),
            "{timescale}: {error}"
        );
    }
}

sv_backends! {
    fn scope_randomize_enum_checkpoint(sim) {
        @setup { let source = r#"
            module Top(input bit clk, output logic [63:0] value);
                typedef enum logic signed [63:0] {NEG=-7, POS=2, ALL='1} E;
                E e;
                always @(posedge clk) begin
                    void'(std::randomize(e));
                    value = e;
                end
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("enum_checkpoint.sv"))], "Top").four_state(true);
        let clk = sim.event("clk");
        let value = sim.signal("value");
        let saved = sim.checkpoint().unwrap();
        let mut expected = Vec::new();
        for _ in 0..16 {
            sim.tick(clk).unwrap();
            let (bits, mask) = sim.get_four_state(value);
            assert_eq!(mask, 0u8.into());
            expected.push(bits);
        }
        assert!(expected.windows(2).any(|pair| pair[0] != pair[1]));
        sim.restore(&saved).unwrap();
        for bits in expected {
            sim.tick(clk).unwrap();
            assert_eq!(sim.get_four_state(value), (bits, 0u8.into()));
        }
    }
}

sv_backends! {
    fn scope_randomize_enum_retries_rejected_draw(sim) {
        @setup { let source = r#"
            module Top(output bit done, output int unsigned next);
                typedef enum bit [7:0] {A=3, B=19, C=97} E;
                E e;
                int ignored;
                initial begin
                    // The process LCG reaches zero on the next draw. Its
                    // bijective mixer preserves zero, rejected for 3 choices.
                    ignored = $urandom(32'd4150723358);
                    ignored = std::randomize(e);
                    next = $urandom();
                    done = 1;
                end
            endmodule
        "#; }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("enum_rejection.sv"))], "Top");
        sim.run_until(0).unwrap();
        assert_eq!(sim.get(sim.signal("done")), 1u8.into());
        // Rejection consumes zero, then 1013904223, leaving the following
        // LCG value for the explicit $urandom call.
        assert_eq!(sim.get(sim.signal("next")), 1196435762u32.into());
    }
}

// A signing cast or `$signed`/`$unsigned` of a call in a constant function
// keeps the width of the callee's result (IEEE 1800-2023 6.24.1, 11.7,
// 13.4.3), whether the callee is of the same package or module or of another
// package, a static function of a class or a function of a generate block
// whose result is sized by the block's parameter, as fpnew's format widths
// take `unsigned'(maximum(...))`: a four-bit all-ones result is -1 signed,
// not 15.
#[test]
fn constant_functions_cast_call_results_by_their_width() {
    let source = r#"
        `timescale 1ns/1ns
        package p;
            function automatic int unsigned maximum(int unsigned a, int unsigned b);
                return a > b ? a : b;
            endfunction
            function automatic logic [3:0] ones();
                return 4'hf;
            endfunction
            function automatic int unsigned widest();
                int unsigned res = 0;
                for (int i = 0; i < 4; i++) res = unsigned'(maximum(res, i * 3));
                return res;
            endfunction
            function automatic int negative();
                return signed'(ones());
            endfunction
        endpackage
        module Top;
            class C;
                static function logic [3:0] ones();
                    return 4'hf;
                endfunction
            endclass
            function automatic int from_class();
                return signed'(C::ones());
            endfunction
            if (1) begin : block
                localparam int W = 4;
                function automatic logic [W-1:0] ones();
                    return '1;
                endfunction
                function automatic int block_negative();
                    return signed'(ones());
                endfunction
                localparam int B = block_negative();
                initial $display("block %0d", B);
            end
            localparam int K = from_class();
            function automatic int unsigned twice(int unsigned x);
                return $unsigned(p::maximum(x, 1)) * 2;
            endfunction
            function automatic int negative();
                return $signed(p::ones()) + signed'(p::ones());
            endfunction
            localparam int unsigned W = p::widest();
            localparam int N = p::negative();
            localparam int unsigned T = twice(3);
            localparam int M = negative();
            logic [W-1:0] wide;
            logic [T-1:0] doubled;
            initial #1 $display("%0d %0d %0d %0d %0d", $bits(wide), N, $bits(doubled), M, K);
        endmodule
    "#;
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("casts.sv"))], "Top")
        .build_cranelift()
        .unwrap();
    sim.run_until(2).unwrap();
    let displayed: Vec<_> = sim
        .drain_runtime_events()
        .into_iter()
        .filter_map(|event| match event {
            celox::RuntimeEvent::Display { message } => Some(String::from_utf8(message).unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(displayed, ["block -1", "9 -1 6 -2 -1"]);
}

/// The drained events without the time, scope, location and assertion of
/// their reports, which these tests do not check.
fn bare(events: Vec<celox::RuntimeEvent>) -> Vec<celox::RuntimeEvent> {
    events
        .into_iter()
        .map(|event| match event {
            celox::RuntimeEvent::Report(report) => {
                celox::RuntimeEvent::Report(celox::Report::new(report.severity, report.message))
            }
            event => event,
        })
        .collect()
}

/// A file whose name is a `string` variable is read when the task executes
/// (IEEE 1800-2023 21.4): the words it does not give keep their values, a
/// shorter file is a warning, and a file that cannot be read is an error.
#[test]
fn sreadmem_folds_constant_ranges_for_untimed_simulators() {
    let source = r#"module Top(output logic [7:0] value, output bit kept);
        logic [7:0] words[65:66];
        initial begin
            words[65] = 8'h99;
            $sreadmemh(words, "B", "B", "5x");
            value = words[66];
            kept = words[65] == 8'h99;
        end
    endmodule"#;
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("fold.sv"))], "Top")
        .four_state(true)
        .build_interpreter()
        .unwrap();
    assert_eq!(
        sim.get_four_state(sim.signal("value")),
        (BigUint::from(0x5fu8), BigUint::from(0x0fu8))
    );
    assert_eq!(sim.get(sim.signal("kept")), BigUint::from(1u8));
}

#[test]
fn sreadmem_reports_partial_loads_and_keeps_four_state_words() {
    let source = r#"module top;
        timeunit 1ps; timeprecision 1ps;
        logic [7:0] words[3], by_key[int];
        logic [31:0] addr;
        initial begin
            words[1] = 8'h55;
            #1;
            $sreadmemh(words, 0, 2, "ax /* string data */ invalid 99");
            $sreadmemb(words, addr, 2, "101");
            $sreadmemh(by_key, 0, 4, "@4 3z");
            $display("%h %h %h", words[0], words[1], by_key[4]);
        end
    endmodule"#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("sreadmem.sv"))], "top")
            .four_state(true)
            .build()
            .unwrap();
    sim.run_until(10).unwrap();
    let mut lines = Vec::new();
    let mut errors = Vec::new();
    for event in sim.drain_runtime_events() {
        match event {
            celox::RuntimeEvent::Display { message } => {
                lines.push(String::from_utf8_lossy(&message).into_owned())
            }
            celox::RuntimeEvent::Report(report) if report.severity == celox::Severity::Error => {
                errors.push(String::from_utf8_lossy(&report.message).into_owned());
            }
            _ => {}
        }
    }
    assert_eq!(lines, ["ax 55 3z"]);
    assert!(
        matches!(&errors[..], [bad_word, bad_range] if bad_word.contains("$sreadmemh") && bad_word.contains("invalid data token") && bad_range.contains("$sreadmemb: address contains X or Z")),
        "{errors:?}"
    );
}

#[test]
fn sreadmem_checks_source_arguments_and_writable_memory() {
    for (body, expected) in [
        ("initial $sreadmemh(mem, 0, 1, text);", "memory data must"),
        (
            "initial $sreadmemb(mem, , 1, \"0 1\");",
            "argument 2 is omitted",
        ),
        (
            "task automatic load(const ref int data[2]); $sreadmemh(data, 0, 1, \"0 1\"); endtask initial load(mem);",
            "const ref",
        ),
    ] {
        let source = format!("module top; int mem[2]; string text; {body} endmodule");
        let error =
            celox::Simulation::from_sv_sources(vec![(&source, Path::new("arguments.sv"))], "top")
                .build()
                .expect_err("invalid string memory load");
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn readmem_reads_a_file_named_at_run_time() {
    let dir = tempfile::tempdir().unwrap();
    let hex = dir.path().join("words.hex");
    std::fs::write(&hex, "12 34 5x").unwrap();
    let bin = dir.path().join("words.bin");
    std::fs::write(&bin, "1010_0101\n0000_1111").unwrap();
    let source = format!(
        r#"`timescale 1ns/1ns
        module top;
            logic [7:0] up [0:3];
            logic [7:0] down [3:0];
            string path;
            initial begin
                up[3] = 8'hee;
                down[3] = 8'h11; down[0] = 8'h22;
                if (!$value$plusargs("words=%s", path)) path = "{}";
                $readmemh(path, up);
                path = "{}";
                $readmemb(path, down, 2, 1);
                #1 $display("%h %h %h %h", up[0], up[1], up[2], up[3]);
                $display("%h %h %h %h", down[3], down[2], down[1], down[0]);
                $finish;
            end
        endmodule"#,
        hex.display(),
        bin.display()
    );
    for (four_state, third) in [(false, "50"), (true, "5x")] {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(&source, Path::new("readmem_run.sv"))], "top")
                .four_state(four_state)
                .build()
                .unwrap();
        sim.run_until(10).unwrap();
        let mut lines = Vec::new();
        let mut warnings = Vec::new();
        for event in sim.drain_runtime_events() {
            match event {
                celox::RuntimeEvent::Display { message } => {
                    lines.push(String::from_utf8_lossy(&message).into_owned())
                }
                celox::RuntimeEvent::Report(report) => {
                    assert_eq!(report.severity, celox::Severity::Warning);
                    warnings.push(String::from_utf8_lossy(&report.message).into_owned());
                }
                _ => {}
            }
        }
        assert_eq!(
            lines,
            [format!("12 34 {third} ee"), "11 a5 0f 22".to_string()],
            "four_state={four_state}"
        );
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings[0].contains("$readmemh reading") && warnings[0].contains("words.hex"),
            "{warnings:?}"
        );
    }
    // A file that cannot be read terminates the load, which reports an
    // error; the simulation goes on.
    let missing = source.replace("words.bin", "missing.bin");
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(&missing, Path::new("readmem_run.sv"))], "top")
            .build()
            .unwrap();
    sim.run_until(10).unwrap();
    let mut errors = Vec::new();
    let mut lines = Vec::new();
    for event in sim.drain_runtime_events() {
        match event {
            celox::RuntimeEvent::Display { message } => {
                lines.push(String::from_utf8_lossy(&message).into_owned())
            }
            celox::RuntimeEvent::Report(report) if report.severity == celox::Severity::Error => {
                errors.push(String::from_utf8_lossy(&report.message).into_owned())
            }
            _ => {}
        }
    }
    assert!(
        matches!(&errors[..], [error] if error.contains("$readmemb: failed to read")
            && error.contains("missing.bin")),
        "{errors:?}"
    );
    assert_eq!(lines, ["12 34 50 ee", "11 00 00 22"]);
}

/// An `initial` load folded into initial state keeps its place among the
/// block's writes: the words the file gives replace the values written
/// before it, those it does not give keep them, and a later write replaces
/// a loaded word. The file is read as the instance starts, with the
/// warning of a short file then (IEEE 1800-2023 21.4).
#[test]
fn readmem_keeps_its_order_among_the_writes_of_an_initial_block() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("short.hex");
    std::fs::write(&file, "aa bb").unwrap();
    let source = format!(
        r#"module Top(output logic [31:0] y);
            logic [7:0] mem [0:3];
            initial begin
                mem[1] = 8'h22;
                mem[3] = 8'h44;
                $readmemh("{}", mem);
                mem[0] = 8'h11;
            end
            assign y = {{mem[0], mem[1], mem[2], mem[3]}};
        endmodule"#,
        file.display()
    );
    for four_state in [false, true] {
        let mut sim = Simulator::from_sv_sources(vec![(&source, Path::new("order.sv"))], "Top")
            .four_state(four_state)
            .build()
            .unwrap();
        let (y, unknown) = sim.get_four_state(sim.signal("y"));
        if four_state {
            assert_eq!(unknown, 0xff00u32.into());
        }
        assert_eq!(y & BigUint::from(0xffff_00ffu32), 0x11bb0044u32.into());
        let reports = readmem_reports(sim.drain_runtime_events());
        assert!(
            matches!(&reports[..], [(celox::Severity::Warning, path, line, _)]
                if path == "order.sv" && *line == source_line(&source, "$readmemh")),
            "{reports:?}"
        );
    }
}

/// `$readmemh` reads its file each time it executes (IEEE 1800-2023 21.4):
/// an `always_ff` sees the file as it is at each edge, and an
/// `always_comb` whenever a change of what it reads runs it.
#[test]
fn readmem_reads_the_file_each_time_it_executes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("words.hex");
    std::fs::write(&file, "11 22").unwrap();
    let source = format!(
        r#"module Top(input logic clk, input logic [7:0] x, output logic [7:0] q, y, z);
            logic [7:0] ff_mem [0:1];
            logic [7:0] comb_mem [0:1];
            always_ff @(posedge clk) begin
                $readmemh("{file}", ff_mem);
                q <= ff_mem[1];
            end
            always_comb begin
                comb_mem[0] = x;
                $readmemh("{file}", comb_mem, 1, 1);
                y = comb_mem[1];
                z = comb_mem[0];
            end
        endmodule"#,
        file = file.display()
    );
    for four_state in [false, true] {
        std::fs::write(&file, "22").unwrap();
        let mut sim = Simulator::from_sv_sources(vec![(&source, Path::new("rerun.sv"))], "Top")
            .four_state(four_state)
            .build()
            .unwrap();
        let (clk, x) = (sim.event("clk"), sim.signal("x"));
        let (q, y, z) = (sim.signal("q"), sim.signal("y"), sim.signal("z"));
        assert_eq!(sim.get(y), 0x22u8.into());
        std::fs::write(&file, "33 44").unwrap();
        sim.tick(clk).unwrap();
        assert_eq!(sim.get(q), 0x44u8.into());
        // The block does not run while nothing it reads changes.
        assert_eq!(sim.get(y), 0x22u8.into());
        sim.modify(|io| io.set(x, 5u8)).unwrap();
        assert_eq!((sim.get(y), sim.get(z)), (0x33u8.into(), 5u8.into()));
        std::fs::write(&file, "55 66").unwrap();
        sim.tick(clk).unwrap();
        assert_eq!(sim.get(q), 0x66u8.into());
        // The `always_comb` load read a file of two words for its one
        // address once; the `always_ff` files had a word per address.
        let reports = readmem_reports(sim.drain_runtime_events());
        assert!(
            matches!(&reports[..], [(celox::Severity::Warning, path, line, message)]
                if path == "rerun.sv"
                    && *line == source_line(&source, "comb_mem, 1, 1")
                    && message.contains("requested range [1:1]")),
            "{reports:?}"
        );
    }
}

/// A process reads the file a `$writememh` before it wrote (IEEE 1800-2023
/// 21.4, 21.5).
#[test]
fn readmem_reads_the_file_a_writemem_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("round_trip.hex");
    let source = format!(
        r#"`timescale 1ns/1ns
        module top;
            logic [11:0] a [0:2];
            logic [11:0] b [0:2];
            initial begin
                a[0] = 12'h123; a[1] = 12'h456; a[2] = 12'h789;
                $writememh("{file}", a);
                $readmemh("{file}", b);
                $display("%h %h %h", b[0], b[1], b[2]);
                a[1] = 12'habc;
                #1 $writememh("{file}", a);
                $readmemh("{file}", b);
                $display("%h %h %h", b[0], b[1], b[2]);
                $finish;
            end
        endmodule"#,
        file = file.display()
    );
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(&source, Path::new("round_trip.sv"))], "top")
            .build()
            .unwrap();
    sim.run_until(10).unwrap();
    let mut lines = Vec::new();
    let mut reports = Vec::new();
    for event in sim.drain_runtime_events() {
        match event {
            celox::RuntimeEvent::Display { message } => {
                lines.push(String::from_utf8_lossy(&message).into_owned())
            }
            celox::RuntimeEvent::Report(report) => reports.push(report),
            _ => {}
        }
    }
    assert_eq!(lines, ["123 456 789", "123 abc 789"]);
    assert!(reports.is_empty(), "{reports:?}");
}

/// An address with an unknown bit names no word: the load reports an
/// error and loads nothing (IEEE 1800-2023 21.4).
#[test]
fn readmem_reports_an_unknown_address() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("words.hex");
    std::fs::write(&file, "12 34").unwrap();
    let source = format!(
        r#"`timescale 1ns/1ns
        module top;
            logic [7:0] mem [0:1];
            logic [3:0] start;
            initial begin
                mem[0] = 8'h55; mem[1] = 8'h66;
                start = 4'bx;
                #1 $readmemh("{}", mem, start);
                $display("%h %h", mem[0], mem[1]);
                $finish;
            end
        endmodule"#,
        file.display()
    );
    let mut sim = celox::Simulation::from_sv_sources(vec![(&source, Path::new("x.sv"))], "top")
        .four_state(true)
        .build()
        .unwrap();
    sim.run_until(10).unwrap();
    let mut lines = Vec::new();
    let mut errors = Vec::new();
    for event in sim.drain_runtime_events() {
        match event {
            celox::RuntimeEvent::Display { message } => {
                lines.push(String::from_utf8_lossy(&message).into_owned())
            }
            celox::RuntimeEvent::Report(report) if report.severity == celox::Severity::Error => {
                errors.push(String::from_utf8_lossy(&report.message).into_owned())
            }
            _ => {}
        }
    }
    assert_eq!(lines, ["55 66"]);
    assert!(
        matches!(&errors[..], [error] if error.contains("$readmemh: address contains X or Z")),
        "{errors:?}"
    );
}

/// Each call of a load reports, also equal calls of an unrolled loop in
/// an `initial` block that the instance runs as it starts.
#[test]
fn readmem_reports_each_call_of_an_unrolled_loop() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("short.hex");
    std::fs::write(&file, "aa").unwrap();
    let source = format!(
        r#"module Top(output logic [7:0] y);
            logic [7:0] mem [0:1];
            initial for (int i = 0; i < 2; i++) $readmemh("{}", mem);
            assign y = mem[0];
        endmodule"#,
        file.display()
    );
    let mut sim = Simulator::from_sv_sources(vec![(&source, Path::new("loop.sv"))], "Top")
        .build()
        .unwrap();
    assert_eq!(sim.get(sim.signal("y")), 0xaau8.into());
    let reports = readmem_reports(sim.drain_runtime_events());
    assert_eq!(reports.len(), 2, "{reports:?}");
    assert!(
        reports
            .iter()
            .all(|(severity, _, _, _)| *severity == celox::Severity::Warning),
        "{reports:?}"
    );
}

/// An address that a signed 64-bit integer cannot hold names no word: the
/// load reports it and loads nothing, rather than taking its low bits.
#[test]
fn readmem_reports_an_address_beyond_64_bits() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("words.hex");
    std::fs::write(&file, "12 34").unwrap();
    let source = format!(
        r#"`timescale 1ns/1ns
        module top;
            logic [7:0] mem [0:1];
            logic [64:0] start;
            initial begin
                mem[0] = 8'h55; mem[1] = 8'h66;
                start = 65'h1_0000_0000_0000_0001;
                #1 $readmemh("{}", mem, start);
                $display("%h %h", mem[0], mem[1]);
                $finish;
            end
        endmodule"#,
        file.display()
    );
    let mut sim = celox::Simulation::from_sv_sources(vec![(&source, Path::new("wide.sv"))], "top")
        .build()
        .unwrap();
    sim.run_until(10).unwrap();
    let mut lines = Vec::new();
    let mut errors = Vec::new();
    for event in sim.drain_runtime_events() {
        match event {
            celox::RuntimeEvent::Display { message } => {
                lines.push(String::from_utf8_lossy(&message).into_owned())
            }
            celox::RuntimeEvent::Report(report) if report.severity == celox::Severity::Error => {
                errors.push(String::from_utf8_lossy(&report.message).into_owned())
            }
            _ => {}
        }
    }
    assert_eq!(lines, ["55 66"]);
    assert!(
        matches!(&errors[..], [error] if error.contains("address is outside the destination range")),
        "{errors:?}"
    );
}

#[test]
fn stochastic_queue_checkpoint_and_examining_time_unit() {
    let source = r#"
        module Producer;
            timeunit 1ps / 1ps;
            integer status;
            initial begin
                $q_initialize(73, 1, 1, status);
                #250; $q_add(73, 32'habcd, 14, status);
            end
        endmodule
        module Top(output bit ok);
            timeunit 1ns / 1ps;
            Producer producer();
            integer status, job, info;
            time age;
            initial begin
                #1.75; $q_exam(73, 5, age, status);
                ok = status == 0 && age == 2;
                $q_remove(73, job, info, status);
                ok &= status == 0 && job == 32'habcd && info == 14;
            end
        endmodule"#;
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("queues.sv"))], "Top")
        .build_interpreter()
        .unwrap();
    sim.run_until(500).unwrap();
    assert!(matches!(
        sim.save_state(),
        Err(celox::StateError::StochasticQueues)
    ));
    let checkpoint = sim.checkpoint().unwrap();
    let bytes = checkpoint.to_bytes().unwrap();
    // SAFETY: this simulation produced the bytes above.
    let decoded = unsafe { sim.checkpoint_from_bytes(&bytes) }.unwrap();
    for saved in [&checkpoint, &decoded] {
        sim.restore(saved).unwrap();
        sim.run_until(1750).unwrap();
        assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
    }
}

#[test]
fn stochastic_queue_rejects_nonvariable_outputs() {
    for statement in ["$q_add(1, 2, 3, 4);", "s = $q_full(1, 1 + 2);"] {
        let source = format!("module Top; integer s; initial {statement} endmodule");
        let error = build_error(&source);
        assert!(error.contains("argument must be"), "{error}");
    }
}

#[test]
fn stochastic_queue_rejects_nonintegral_arguments() {
    for statement in [
        "$q_add(1, r, 3, s);",
        "$q_remove(1, s, r, s);",
        "s = $q_full(1, r);",
    ] {
        let source = format!("module Top; integer s; real r; initial {statement} endmodule");
        let error = build_error(&source);
        assert!(error.contains("must be integral"), "{error}");
    }
}

#[test]
fn stochastic_queue_writes_class_and_container_destinations() {
    let source = r#"module Top(output bit ok);
        class Result;
            integer job, status;
        endclass
        Result r;
        integer info[$];
        int full;
        initial begin
            r = new; info.push_back(0);
            $q_initialize(1, 1, 1, r.status);
            $q_add(1, 5, 12, r.status);
            full = $q_full(1, r.status);
            ok = full == 1 && r.status == 0;
            $q_remove(1, r.job, info[0], r.status);
            ok &= r.status == 0 && r.job == 5 && info[0] == 12;
        end endmodule"#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("queue_outputs.sv"))], "Top")
            .build_interpreter()
            .unwrap();
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn stochastic_queue_undefined_statistics_and_pending_waits() {
    let source = r#"module Top(output bit ok);
        timeunit 1ps / 1ps;
        integer s, value, job, info;
        initial begin
            $q_initialize(1, 1, 2, s);
            $q_exam(1, 2, value, s); ok = s == 10 && value === 32'bx;
            $q_exam(1, 7, value, s); ok &= s == 8 && value === 32'bx;
            value = $q_full(2, s); ok &= s == 2 && value === 32'bx;
            $q_remove(1, job, info, s); ok &= s == 3 && job === 32'bx && info === 32'bx;
            $q_add(1, 11, 0, s);
            #4; $q_add(1, 12, 0, s);
            #1; $q_remove(1, job, info, s);
            $q_exam(1, 6, value, s); ok &= s == 0 && value == 3;
        end
    endmodule"#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("queue_errors.sv"))], "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
    sim.run_until(5).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}
