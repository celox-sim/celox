//! Check both the runtime reports and the observable notifier transitions
//! for IEEE 1800-2023 31.3.1 and 31.5 through 31.8.
use celox::{RuntimeEvent, Severity, Simulation};
use std::path::Path;

fn warnings(events: Vec<RuntimeEvent>) -> Vec<String> {
    events
        .into_iter()
        .filter_map(|event| match event {
            RuntimeEvent::Report(report) if report.severity == Severity::Warning => {
                Some(String::from_utf8_lossy(&report.message).into_owned())
            }
            _ => None,
        })
        .collect()
}

sv_backends! {
    @direct
    fn open_window_uses_rounded_module_time_and_excludes_its_endpoints(sim) {
        @setup {
            let source = r#"
                module Check(input wire d, clk, output bit note);
                    timeunit 1ns / 100ps;
                    reg never;
                    specify
                        specparam T = 0.21, Zero = 0.0;
                        $setup(posedge d, edge[01,0x,x1,1x] clk, T, note);
                        $setup(posedge d, edge[01,0x,x1,1x] clk, Zero, never);
                    endspecify
                endmodule
                module Top(output wire note);
                    timeunit 1ps / 1ps;
                    bit d, clk;
                    Check dut(d, clk, note);
                    initial begin
                        #1000 d = 1;
                        #200 clk = 1;
                        #300 {d, clk} = 0;
                        #500 {d, clk} = 3;
                        #500 {d, clk} = 0;
                        #500 d = 1;
                        #100 clk = 1;
                        #400 d = 0;
                        #500 d = 1;
                        #100 clk = 0;
                        #400 d = 0;
                        #500 d = 1;
                        #100 clk = 1;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("window.sv"))], "Top").four_state(false);
        let note = sim.signal("note");
        // The falling clock at 4100 ps does not match the edge list.
        for (tick, expected) in [(1200, 0u8), (2000, 0), (3099, 0), (3100, 1), (4100, 1), (5100, 0)] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get(note), expected.into(), "tick {tick}");
        }
        let messages = warnings(sim.drain_runtime_events());
        assert_eq!(messages.len(), 2, "{messages:?}");
        assert!(messages.iter().all(|m| m.contains("$setup violation") && m.contains("100 ticks") && m.contains("200")), "{messages:?}");
    }

    fn same_tick_data_cannot_hide_an_earlier_setup_violation(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Check(input wire d, clk, output bit note);
                    specify
                        $setup(d, posedge clk, 4, note);
                    endspecify
                endmodule
                module Top(output wire note);
                    bit d, clk;
                    Check dut(d, clk, note);
                    initial begin
                        #9 d = 1;
                        #1 d = 0;
                        #0 clk = 1;
                        #1 clk = 0;
                        #2 clk = 1;
                        #1 clk = 0;
                        #0 clk = 1;
                        #1 clk = 0;
                        #5 d = 1;
                        #0 clk = 1;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("delta.sv"))], "Top").four_state(false);
        let note = sim.signal("note");
        // The reference at 10 sees the data at 9. The one at 13 sees
        // the data at 10. Both endpoints of the setup interval are open.
        for (tick, expected, elapsed) in [(10, 1u8, Some(1)), (13, 0, Some(3)), (14, 0, None), (20, 0, None)] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get(note), expected.into(), "tick {tick}");
            let messages = warnings(sim.drain_runtime_events());
            if let Some(delta) = elapsed {
                assert_eq!(messages.len(), 1, "tick {tick}: {messages:?}");
                assert!(messages[0].contains(&format!("$setup violation: {delta} ticks")), "{messages:?}");
            } else {
                assert!(messages.is_empty(), "tick {tick}: {messages:?}");
            }
        }
    }

    fn qualified_vector_transitions_count_once_and_match_unknown_edges(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Check(input wire [3:0] d, input wire clk, gate, output reg note);
                    specify
                        $setup(edge[01] d[3:1] &&& (gate == 1'b1), edge[0x, Z1] clk, 4, note);
                        $setup(posedge d[0] &&& gate, edge[0z, X1] clk, 4);
                    endspecify
                endmodule
                module Top(output wire note);
                    reg [3:0] d;
                    reg clk, gate;
                    Check dut(d, clk, gate, note);
                    initial begin
                        d = 0; clk = 0;
                        #10 d = 4'hf;
                        #1 clk = 1'bz;
                        #1 clk = 1'bx;
                        #1 clk = 1;
                        #7 d = 0; clk = 0; gate = 1;
                        #10 d = 1;
                        #1 clk = 1'bx;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("edge.sv"))], "Top").four_state(true);
        let note = sim.signal("note");
        // X enables == but not a bare guard. Matching several data bits
        // gives just one timestamp. Z -> X is not a qualified transition.
        for (tick, expected, reports) in [(11, 0u8, 1), (12, 0, 0), (13, 1, 1), (31, 1, 1)] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get_four_state(note), (expected.into(), 0u8.into()), "tick {tick}");
            let messages = warnings(sim.drain_runtime_events());
            assert_eq!(messages.len(), reports, "tick {tick}: {messages:?}");
            assert!(messages.iter().all(|m| m.contains("$setup violation")), "{messages:?}");
        }
    }
}
