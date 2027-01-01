//! Check both the runtime reports and the observable notifier transitions
//! for IEEE 1800-2023 31.3 through 31.8.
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

    fn hold_includes_simultaneous_changes_but_excludes_the_limit(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Check(input wire d, clk, output bit note);
                    specify
                        specparam T = 4;
                        $hold(posedge clk, d, T, note);
                        $hold(posedge clk, d, 0);
                    endspecify
                endmodule
                module Top(output wire note);
                    bit d, clk;
                    Check dut(d, clk, note);
                    initial begin
                        #5 d = 1;
                        #5 {clk,d} = 2'b10;
                        #1 d = 1;
                        #3 d = 0;
                        #1 clk = 0;
                        #5 clk = 1;
                        #0 d = 1;
                        #1 clk = 0;
                        #1 clk = 1;
                        #3 d = 0;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("hold.sv"))], "Top").four_state(false);
        let note = sim.signal("note");
        // The first data event has no reference. Both transitions at
        // 10 and 11 violate the same window. At 20 the data arrives one
        // delta later. At 25 the latest reference (22) is the one to use.
        for (tick, expected, elapsed) in [
            (5, 0u8, None), (10, 1, Some(0)), (11, 0, Some(1)), (14, 0, None),
            (20, 1, Some(0)), (25, 0, Some(3)),
        ] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get(note), expected.into(), "tick {tick}");
            let messages = warnings(sim.drain_runtime_events());
            if let Some(delta) = elapsed {
                assert_eq!(messages.len(), 1, "tick {tick}: {messages:?}");
                assert!(messages[0].contains(&format!("$hold violation: {delta} ticks after reference, required 4")), "{messages:?}");
            } else {
                assert!(messages.is_empty(), "tick {tick}: {messages:?}");
            }
        }
    }

    fn setup_and_hold_use_opposite_ends_of_the_same_transition(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Check(input wire [2:0] d, input wire clk, en,
                             output bit setup_note, hold_note);
                    specify
                        $setup(d, posedge clk, 3, setup_note);
                        $hold(edge[0x,01] clk &&& en, edge[01] d[2:1] &&& en, 3, hold_note);
                    endspecify
                endmodule
                module Top(output wire setup_note, hold_note);
                    logic [2:0] d;
                    logic clk, en;
                    Check dut(d, clk, en, setup_note, hold_note);
                    initial begin
                        clk = 0; d = 0; en = 1;
                        #9 d = 1;
                        #1 {clk,d} = 4'bx111;
                        #5 clk = 0; d = 0; en = 0;
                        #5 clk = 1;
                        #1 en = 1; d = 6;
                        #4 clk = 0; d = 0;
                        #5 clk = 1;
                        #1 en = 0; d = 6;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("pair.sv"))], "Top").four_state(true);
        for tick in [10, 21, 31] {
            sim.run_until(tick).unwrap();
            for name in ["setup_note", "hold_note"] {
                assert_eq!(sim.get_four_state(sim.signal(name)), (1u8.into(), 0u8.into()), "{name} at {tick}");
            }
            let messages = warnings(sim.drain_runtime_events());
            if tick == 10 {
                assert_eq!(messages.len(), 2, "{messages:?}");
                assert!(messages.iter().any(|m| m.contains("$setup violation: 1 ticks")), "{messages:?}");
                assert!(messages.iter().any(|m| m.contains("$hold violation: 0 ticks")), "{messages:?}");
            } else {
                assert!(messages.is_empty(), "tick {tick}: {messages:?}");
            }
        }
    }

    fn recovery_and_removal_use_the_control_event_as_reference(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Check(input wire reset_n, clk, output bit recover, remove);
                    specify
                        $recovery(posedge reset_n, posedge clk, 3, recover);
                        $removal(posedge reset_n, posedge clk, 3, remove);
                    endspecify
                endmodule
                module Top(output wire recover, remove);
                    bit reset_n, clk;
                    Check dut(reset_n, clk, recover, remove);
                    initial begin
                        #10 {reset_n, clk} = 3;
                        #5 {reset_n, clk} = 0;
                        #5 clk = 1;
                        #2 reset_n = 1;
                        #3 {reset_n, clk} = 0;
                        #5 reset_n = 1;
                        #3 clk = 1;
                        #2 {reset_n, clk} = 0;
                        #5 clk = 1;
                        #3 reset_n = 1;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("async.sv"))], "Top").four_state(false);
        for (tick, removed, expected) in [
            (10, 0u8, Some("$recovery violation: 0 ticks after reference")),
            (22, 1, Some("$removal violation: 2 ticks before reference")),
            (33, 1, None), (43, 1, None),
        ] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get(sim.signal("recover")), 1u8.into(), "tick {tick}");
            assert_eq!(sim.get(sim.signal("remove")), removed.into(), "tick {tick}");
            let messages = warnings(sim.drain_runtime_events());
            assert_eq!(messages.len(), usize::from(expected.is_some()), "tick {tick}: {messages:?}");
            if let Some(text) = expected {
                assert!(messages[0].contains(text), "tick {tick}: {messages:?}");
            }
        }
    }

    fn declaration_initialized_terminals_observe_time_zero_edges_without_spurious_violations(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Check(input wire d, clk, output bit s_note, h_note);
                    specify
                        $setup(d, posedge clk, 5, s_note);
                        $hold(negedge clk, d, 5, h_note);
                    endspecify
                endmodule
                module Top(output wire s_note, h_note, output bit t0_note);
                    logic d = 0, clk = 0;
                    logic t0_clk = 0, t0_data = 0;
                    Check dut(d, clk, s_note, h_note);
                    specify
                        $hold(posedge t0_clk, posedge t0_data, 3, t0_note);
                    endspecify
                    initial begin
                        t0_clk = 1;
                        #1 t0_data = 1;
                        #1 clk = 1;
                        #1 d = 1;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("t0_init.sv"))], "Top").four_state(true);
        sim.run_until(4).unwrap();
        let messages = warnings(sim.drain_runtime_events());
        assert_eq!(messages.len(), 1, "{messages:?}");
        assert!(
            messages[0].contains("$hold violation: 1 ticks after reference, required 3"),
            "{messages:?}"
        );
        assert_eq!(sim.get_four_state(sim.signal("s_note")), (0u8.into(), 0u8.into()));
        assert_eq!(sim.get_four_state(sim.signal("h_note")), (0u8.into(), 0u8.into()));
        assert_eq!(sim.get_four_state(sim.signal("t0_note")), (1u8.into(), 0u8.into()));
    }

    fn combined_checks_use_limit_order_and_share_one_notifier_per_check(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Check(input wire d, clk, en, output bit sh, rr, off);
                    specify
                        specparam EARLY=3, LATE=2;
                        $setuphold(posedge clk &&& en, posedge d &&& en, EARLY, LATE, sh);
                        $recrem(posedge clk &&& en, posedge d &&& en, LATE, EARLY, rr);
                        $setuphold(posedge clk, posedge d, 0, 0, off);
                    endspecify
                endmodule
                module Top(output wire sh, rr, off);
                    bit d, clk, en;
                    Check dut(d, clk, en, sh, rr, off);
                    initial begin
                        en=1;
                        #8 d=1; #2 clk=1;
                        #2 {clk,d}=0;
                        #5 d=1; #3 clk=1;
                        #2 {clk,d}=0;
                        #8 clk=1; #2 d=1;
                        #2 {clk,d}=0;
                        #6 clk=1; #1 d=1;
                        #2 {clk,d}=0;
                        #7 {clk,d}=3;
                        #2 {clk,d}=0; en=0;
                        #8 {clk,d}=3;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("combined.sv"))], "Top");
        for (tick, state, expected) in [
            (10, 1u8, Some("2 ticks before reference, required 3")),
            (20, 1, None),
            (32, 1, None),
            (41, 0, Some("1 ticks after reference, required 2")),
            (50, 1, Some("0 ticks after reference, required 2")),
            (60, 1, None),
        ] {
            sim.run_until(tick).unwrap();
            for name in ["sh", "rr"] {
                assert_eq!(sim.get(sim.signal(name)), state.into(), "{name} at {tick}");
            }
            assert_eq!(sim.get(sim.signal("off")), 0u8.into());
            let messages = warnings(sim.drain_runtime_events());
            assert_eq!(messages.len(), 2 * usize::from(expected.is_some()), "tick {tick}: {messages:?}");
            if let Some(detail) = expected {
                for check in ["$setuphold", "$recrem"] {
                    let text = format!("{check} violation: {detail}");
                    assert!(messages.iter().any(|m| m.contains(&text)), "{messages:?}");
                }
            }
        }
    }

    fn skew_restarts_on_reference_and_reports_every_late_data_event(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Check(input wire clk, d, en, output bit late, zero);
                    specify
                        $skew(posedge clk, posedge d &&& en, 3, late);
                        $skew(posedge clk, posedge d &&& en, 0, zero);
                    endspecify
                endmodule
                module Top(output wire late, zero);
                    bit d, clk, en;
                    Check dut(clk, d, en, late, zero);
                    initial begin
                        en=1;
                        #1 d=1; #1 d=0;             // No reference yet.
                        #1 clk=1; #1 clk=0;
                        #6 clk=1; #1 clk=0;          // Replace the stamp at 3.
                        #2 d=1; #1 d=0;
                        #1 d=1; #1 d=0;
                        #1 d=1; #1 d=0;
                        #2 {clk,d}=3; #1 {clk,d}=0;  // Simultaneous.
                        #4 en=0; d=1;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("skew.sv"))], "Top");
        for (tick, late, zero, elapsed) in [
            (1, 0u8, 0u8, None),
            (9, 0, 0, None),
            (13, 0, 1, Some(3)),
            (15, 1, 0, Some(5)),
            (17, 0, 1, Some(7)),
            (20, 0, 1, None),
            (25, 0, 1, None),
        ] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get(sim.signal("late")), late.into(), "late at {tick}");
            assert_eq!(sim.get(sim.signal("zero")), zero.into(), "zero at {tick}");
            let messages = warnings(sim.drain_runtime_events());
            let count = match elapsed { None => 0, Some(3) => 1, _ => 2 };
            assert_eq!(messages.len(), count, "tick {tick}: {messages:?}");
            if let Some(delta) = elapsed {
                let text = format!("$skew violation: {delta} ticks after reference");
                assert!(messages.iter().all(|m| m.contains(&text)), "{messages:?}");
            }
        }
    }

    fn period_checks_the_preceding_qualified_edge_before_restarting(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Check(input wire [1:0] clk, input wire en, output bit note, off);
                    specify
                        specparam T = 5;
                        $period(posedge clk &&& en, T, note);
                        $period(posedge clk, 0, off);
                    endspecify
                endmodule
                module Top(output wire note, off);
                    bit [1:0] clk;
                    bit en;
                    Check dut(clk, en, note, off);
                    initial begin
                        en=1;
                        #1 clk=3; #1 clk=0;
                        #1 en=0; clk=1; #1 clk=0;
                        #2 en=1; clk=2; #1 clk=0;
                        #3 clk=3; #1 clk=0;
                        #2 clk=1; #1 clk=0;
                        #4 clk=3;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("period.sv"))], "Top");
        for (tick, state, elapsed) in [
            (1, 0u8, None),
            (3, 0, None),
            (6, 0, None),
            (10, 1, Some(4)),
            (13, 0, Some(3)),
            (18, 0, None),
        ] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get(sim.signal("note")), state.into(), "note at {tick}");
            assert_eq!(sim.get(sim.signal("off")), 0u8.into());
            let messages = warnings(sim.drain_runtime_events());
            assert_eq!(messages.len(), usize::from(elapsed.is_some()), "tick {tick}: {messages:?}");
            if let Some(delta) = elapsed {
                let text = format!("$period violation: {delta} ticks since previous edge, required 5");
                assert!(messages[0].contains(&text), "{messages:?}");
            }
        }
    }

    fn width_checks_only_pulses_strictly_between_threshold_and_limit(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Check(input wire clk, en, output bit high_note, low_note);
                    specify
                        specparam T = 5, IGNORE = 2;
                        $width(posedge clk &&& en, T, IGNORE, high_note);
                        $width(negedge clk &&& en, 3, 0, low_note);
                    endspecify
                endmodule
                module Top(output wire high_note, low_note);
                    bit clk, en;
                    Check dut(clk, en, high_note, low_note);
                    initial begin
                        en=1;
                        #2 clk=1; #1 clk=0;
                        #3 clk=1; #2 clk=0;
                        #2 clk=1; #3 clk=0;
                        #4 clk=1; #5 clk=0;
                        #1 clk=1; #4 clk=0;
                        #4 en=0; clk=1; #3 clk=0;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("width.sv"))], "Top");
        for (tick, high, low, expected) in [
            (3, 0u8, 0u8, None),
            (8, 0, 0, None),
            (10, 0, 1, Some((2, 3))),
            (13, 1, 1, Some((3, 5))),
            (22, 1, 1, None),
            (23, 1, 0, Some((1, 3))),
            (27, 0, 0, Some((4, 5))),
            (34, 0, 0, None),
        ] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get(sim.signal("high_note")), high.into(), "high at {tick}");
            assert_eq!(sim.get(sim.signal("low_note")), low.into(), "low at {tick}");
            let messages = warnings(sim.drain_runtime_events());
            assert_eq!(messages.len(), usize::from(expected.is_some()), "tick {tick}: {messages:?}");
            if let Some((delta, limit)) = expected {
                let text = format!("$width violation: {delta} ticks after reference, required {limit}");
                assert!(messages[0].contains(&text), "{messages:?}");
            }
        }
    }
}
