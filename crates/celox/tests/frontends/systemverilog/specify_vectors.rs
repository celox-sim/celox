//! Verify the time at which each delayed output bit is visible to the host.
use celox::Simulation;
use std::path::Path;

sv_backends! {
    fn pulse_limit_for_first_pair_overrides_the_module_default(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Cell(input wire a, b, output wire y, z, w);
                    assign y = a ^ b;
                    assign z = a | b;
                    assign w = a;
                    specify
                        (b, a *> z, y) = 6;
                        (a => w) = 6;
                    endspecify
                    specify
                        specparam SHORT = 1;
                        specparam PATHPULSE$b$z = (SHORT);
                        specparam PATHPULSE$a$y = (5);
                        specparam PATHPULSE$ = (4);
                    endspecify
                endmodule
                module Top(output wire y, z, w);
                    bit a, b;
                    Cell dut(a, b, y, z, w);
                    initial begin
                        #10 a = 1;
                        #2 a = 0;
                        #8 a = 1;
                        #4 a = 0;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("paths.sv"))], "Top").four_state(false);
        // The first pair, b and z, sets the limit for all four
        // connections. Only w uses the module default (30.7.1).
        for (time, yz, w) in [(15, 0u8, 0u8), (16, 1, 0), (18, 0, 0), (26, 1, 1), (30, 0, 0)] {
            sim.run_until(time).unwrap();
            for (name, expected) in [("y", yz), ("z", yz), ("w", w)] {
                assert_eq!(sim.get(sim.signal(name)), expected.into(), "{name} at {time}");
            }
        }
    }

    fn uniform_path_shows_a_coincident_pulse_only_on_detect(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Cell(input wire a, output wire d, e, n);
                    assign d = a;
                    assign e = a;
                    assign n = a;
                    specify
                        showcancelled d, e;
                        noshowcancelled n;
                        pulsestyle_ondetect d, n;
                        pulsestyle_onevent e;
                        (a => d) = 6;
                        (a => e) = 6;
                        (a => n) = 6;
                    endspecify
                endmodule
                module Top(output wire [2:0] unknown, nonzero);
                    bit a;
                    wire d, e, n;
                    Cell dut(a,d,e,n);
                    assign unknown = {d === 1'bx, e === 1'bx, n === 1'bx};
                    assign nonzero = {d !== 1'b0, e !== 1'b0, n !== 1'b0};
                    initial begin
                        #10 a = 1;
                        #0 a = 0;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("coincident.sv"))], "Top").four_state(true);
        // Both edges are due at 16. Only d shows X from detection at 10.
        for (time, expected) in [(9,0u8),(10,4),(15,4),(16,0),(17,0)] {
            sim.run_until(time).unwrap();
            for name in ["unknown", "nonzero"] {
                let signal=sim.signal(name);
                assert_eq!(sim.get(signal), expected.into(), "{name} at {time}");
            }
        }
    }

    fn negative_pulse_restores_both_deadlines(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Cell(input wire a, output wire q);
                    assign q = a;
                    specify
                        showcancelled q;
                        (a => q) = (4,6);
                    endspecify
                endmodule
                module Top(output wire [1:0] observed);
                    bit a;
                    wire q;
                    Cell dut(a, q);
                    assign observed = (q === 1'bx) ? 2 : (q === 1'bz) ? 3 : q;
                    initial begin
                        a = 1;
                        #10 a = 0;
                        #1 a = 1;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("negative.sv"))], "Top").four_state(true);
        let observed = sim.signal("observed");
        // The fall was due at 16, but the new rise would arrive at 15.
        sim.run_until(12).unwrap();
        let saved = sim.checkpoint().unwrap();
        for pass in 0..2 {
            if pass == 1 {
                sim.restore(&saved).unwrap();
            }
            for (time, value) in [(14, 1u8), (15, 2), (16, 1)] {
                sim.run_until(time).unwrap();
                assert_eq!(sim.get(observed), value.into(), "pass {pass}, tick {time}");
            }
        }
    }

    fn pulse_error_and_recovery_survive_restore(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Cell(input wire a, output wire q);
                    assign q = a;
                    specify
                        specparam ERROR = 4, PATHPULSE$ = (1), PATHPULSE$a$q = (2, ERROR);
                        (a => q) = 8;
                    endspecify
                endmodule
                module Top(output wire [1:0] observed);
                    bit a;
                    wire q;
                    Cell dut(a, q);
                    assign observed = (q === 1'bx) ? 2 : (q === 1'bz) ? 3 : q;
                    initial begin
                        #10 a = 1;
                        #2 a = 0;
                        #5 a = 1;
                        #4 a = 0;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("restore.sv"))], "Top").four_state(true);
        let observed = sim.signal("observed");
        // At 13 the X and the return to 0 are both pending. At 15
        // the X has entered the propagation delay (30.7, 30.7.4.1).
        for checkpoint in [13, 15] {
            sim.run_until(checkpoint).unwrap();
            let saved = sim.checkpoint().unwrap();
            sim.run_until(30).unwrap();
            sim.restore(&saved).unwrap();
            for (time, value) in [(17, 0u8), (18, 2), (19, 2), (20, 0), (25, 1), (29, 0)] {
                sim.run_until(time).unwrap();
                assert_eq!(sim.get(observed), value.into(), "from {checkpoint} at {time}");
            }
            sim.restore(&saved).unwrap();
        }
    }

    fn zero_pulse_limit_preserves_in_flight_transitions_across_restore(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Cell(input wire a, output wire q);
                    assign q = a;
                    specify
                        specparam PATHPULSE$ = (0);
                        (a => q) = 6;
                    endspecify
                endmodule
                module Top(output wire [1:0] observed);
                    logic a;
                    wire q;
                    Cell dut(a, q);
                    assign observed = (q === 1'bz) ? 3 : (q === 1'bx) ? 2 : q;
                    initial begin
                        a = 0;
                        #10 a = 1;
                        #1 a = 1'bz;
                        #1 a = 1'bx;
                        #1 a = 0;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("edges.sv"))], "Top").four_state(true);
        let observed = sim.signal("observed");
        sim.run_until(14).unwrap();
        let saved = sim.checkpoint().unwrap();
        for pass in 0..2 {
            if pass == 1 {
                sim.restore(&saved).unwrap();
            }
            for (time, value) in [(15, 0u8), (16, 1), (17, 3), (18, 2), (19, 0)] {
                sim.run_until(time).unwrap();
                assert_eq!(sim.get(observed), value.into(), "pass {pass}, tick {time}");
            }
        }
    }

    fn parallel_paths_preserve_bit_order_and_independent_pending_changes(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Cell(input wire [0:3] a, output wire [5:2] y);
                    assign y = a;
                    specify
                        specparam H = 5;
                        (a[0:1] => y[H:4]) = 3;
                        (a[2] => y[3]) = 5;
                    endspecify
                endmodule
                module Top(output wire [3:0] y);
                    bit [3:0] a;
                    Cell dut(a, y);
                    initial begin
                        #10 a = 4'b1001;
                        #1 a = 4'b1101;
                        #1 a = 4'b1111;
                        #8 a = 4'b0111;
                        #1 a = 4'b1111;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("parallel.sv"))], "Top").four_state(true);
        let y = sim.signal("y");
        // y[2] has no path. A pulse on a[0] shorter than its delay cancels.
        for (tick, value) in [
            (9, 0u8), (10, 1), (12, 1), (13, 9), (14, 13),
            (16, 13), (17, 15), (23, 15), (24, 15),
        ] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get_four_state(y), (value.into(), 0u8.into()), "tick {tick}");
        }
    }

    fn full_edge_path_detects_only_the_least_significant_input_bit(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Cell(input wire [0:1] a, output wire y);
                    assign y = ^a;
                    specify (posedge a *> (y : ^a)) = 4; endspecify
                endmodule
                module Top(output wire y);
                    bit [1:0] a;
                    Cell dut(a, y);
                    initial begin
                        #10 a = 2'b10;
                        #10 a = 2'b11;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("edge.sv"))], "Top").four_state(false);
        let y = sim.signal("y");
        for (tick, value) in [(10, 1u8), (20, 1), (23, 1), (24, 0)] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get(y), value.into(), "tick {tick}");
        }
    }

    fn full_paths_and_overlapping_selects_compete_only_on_matching_bits(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Cell(input wire [1:0] a, output wire [4:5] y);
                    assign y[5] = ^a;
                    assign y[4] = ^a;
                    specify
                        (a *> y) = 5;
                        (a[0] => y[5]) = 2;
                    endspecify
                endmodule
                module Top(output wire [1:0] y);
                    bit [1:0] a;
                    Cell dut(a, y);
                    initial begin
                        #10 a = 2'b10;
                        #10 a = 2'b11;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("full.sv"))], "Top").four_state(false);
        let y = sim.signal("y");
        for (tick, value) in [(14, 0u8), (15, 3), (21, 3), (22, 2), (24, 2), (25, 0)] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get(y), value.into(), "tick {tick}");
        }
    }
}
