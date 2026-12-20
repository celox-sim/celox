//! Verify the time at which each delayed output bit is visible to the host.
use celox::Simulation;
use std::path::Path;

sv_backends! {
    @direct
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
