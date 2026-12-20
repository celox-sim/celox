//! Runtime SDF annotation, including the external files read and written by
//! the simulation host (IEEE 1800-2023 32.3, 32.4.1, 32.9).
use celox::{RuntimeEvent, Severity, Simulation};
use std::{fs, path::Path};

sv_backends! {
    @direct
    fn runtime_annotations_preserve_pending_events_and_update_each_instance(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().join("base.sdf");
            let patch = dir.path().join("patch.sdf");
            let source = format!(r#"
                module Delay(input wire a, output wire y);
                    timeunit 1ns / 100ps;
                    assign y = a;
                    specify (a => y) = (2, 4); endspecify
                endmodule
                module Top(output wire left, right);
                    timeunit 1ns / 1ps;
                    bit a;
                    string file_name;
                    Delay u1(a, left);
                    Delay u2(a, right);
                    initial begin
                        #10 a = 1;
                        #1 file_name = {base:?};
                        $sdf_annotate(file_name, , , , "MAXIMUM", "1:1:2", "FROM_MTM");
                        $sdf_annotate({patch:?}, $root.Top.u1);
                        #9 a = 0;
                        #10 a = 1;
                    end
                endmodule"#);
        }
        @build Simulation::from_sv_sources(vec![(&source, Path::new("annotate.sv"))], "Top").four_state(false);
        let [left, right] = ["left", "right"].map(|name| sim.signal(name));
        sim.run_until(10_000).unwrap();
        // The files do not exist until just before the calls at 11 ns.
        fs::write(&base, r#"(DELAYFILE (SDFVERSION "3.0") (TIMESCALE 1ps)
            (CELL (CELLTYPE "Delay") (INSTANCE *)
                (DELAY (ABSOLUTE (IOPATH a y (500:700:825) (300:400:525))))))"#).unwrap();
        fs::write(&patch, r#"(DELAYFILE (SDFVERSION "3.0") (TIMESCALE 1ns)
            (CELL (CELLTYPE "Delay") (INSTANCE)
                (DELAY (INCREMENT (IOPATH a y () (0.4))))))"#).unwrap();

        // The pending edge keeps its 2 ns delay. Subsequent edges use twice
        // the maximum rounded to 100 ps, with 400 ps added only to u1's fall.
        for (tick, l, r) in [
            (11_999, 0u8, 0u8), (12_000, 1, 1),
            (21_099, 1, 1), (21_100, 1, 0),
            (21_499, 1, 0), (21_500, 0, 0),
            (31_699, 0, 0), (31_700, 1, 1),
        ] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get(left), l.into(), "left at {tick} ps");
            assert_eq!(sim.get(right), r.into(), "right at {tick} ps");
        }
    }

    fn selected_iopath_changes_only_the_named_bit(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("selected.sdf");
            fs::write(&file, r#"(DELAYFILE (TIMESCALE 1ns)
                (CELL (CELLTYPE "Buffer") (INSTANCE dut)
                    (DELAY (ABSOLUTE (IOPATH a[0] y[0] (7))))))"#).unwrap();
            let source = format!(r#"
                `timescale 1ns/1ns
                module Buffer(input wire [1:0] a, output wire [1:0] y);
                    assign y = a;
                    specify
                        (a[0] => y[0]) = 3;
                        (a[1] => y[1]) = 3;
                    endspecify
                endmodule
                module Top(output wire [1:0] y);
                    bit [1:0] a;
                    Buffer dut(a, y);
                    initial begin
                        $sdf_annotate({file:?});
                        #10 a = 3;
                    end
                endmodule"#);
        }
        @build Simulation::from_sv_sources(vec![(&source, Path::new("selected.sv"))], "Top").four_state(true);
        let y = sim.signal("y");
        for (tick, bus) in [(12, 0u8), (13, 2), (16, 2), (17, 3)] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get_four_state(y), (bus.into(), 0u8.into()), "tick {tick}");
        }
        assert!(!sim.drain_runtime_events().into_iter().any(|event|
            matches!(event, RuntimeEvent::Report(report) if report.severity == Severity::Warning)
        ));
    }

    fn part_select_annotates_only_the_vector_paths_in_range(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("range.sdf");
            fs::write(&file, r#"(DELAYFILE (TIMESCALE 1ns)
                (CELL (CELLTYPE "Buffer") (INSTANCE dut)
                    (DELAY (ABSOLUTE (IOPATH a[1:0] y[1:0] (7))))))"#).unwrap();
            let source = format!(r#"
                `timescale 1ns/1ns
                module Buffer(input wire [2:0] a, output wire [2:0] y);
                    assign y = a;
                    specify (a[2:0] => y[2:0]) = 3; endspecify
                endmodule
                module Top(output wire [2:0] y);
                    bit [2:0] a;
                    Buffer dut(a, y);
                    initial begin
                        $sdf_annotate({file:?});
                        #10 a = 7;
                    end
                endmodule"#);
        }
        @build Simulation::from_sv_sources(vec![(&source, Path::new("range.sv"))], "Top").four_state(true);
        let y = sim.signal("y");
        for (tick, bus) in [(12, 0u8), (13, 4), (16, 4), (17, 7)] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get_four_state(y), (bus.into(), 0u8.into()), "tick {tick}");
        }
        assert!(!sim.drain_runtime_events().into_iter().any(|event|
            matches!(event, RuntimeEvent::Report(report) if report.severity == Severity::Warning)
        ));
    }

    fn full_path_annotation_is_specific_to_both_bit_indices(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("full.sdf");
            fs::write(&file, r#"(DELAYFILE (TIMESCALE 1ns)
                (CELL (CELLTYPE "Gate") (INSTANCE dut)
                    (DELAY (ABSOLUTE (IOPATH a[0] y[0] (7))))))"#).unwrap();
            let source = format!(r#"
                `timescale 1ns/1ns
                module Gate(input wire [1:0] a, output wire [1:0] y);
                    assign y = {{^a, ^a}};
                    specify (a *> y) = 3; endspecify
                endmodule
                module Top(output wire [1:0] y);
                    bit [1:0] a;
                    Gate dut(a, y);
                    initial begin
                        $sdf_annotate({file:?});
                        #10 a = 1;
                        #10 a = 3;
                    end
                endmodule"#);
        }
        @build Simulation::from_sv_sources(vec![(&source, Path::new("full.sv"))], "Top").four_state(true);
        let y = sim.signal("y");
        // Both bits respond to a[0], but only y[0] is delayed by seven.
        // When a[1] changes, both bits retain the original delay of three.
        for (tick, bus) in [(12, 0u8), (13, 2), (16, 2), (17, 3), (22, 3), (23, 0)] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get_four_state(y), (bus.into(), 0u8.into()), "tick {tick}");
        }
        assert!(!sim.drain_runtime_events().into_iter().any(|event|
            matches!(event, RuntimeEvent::Report(report) if report.severity == Severity::Warning)
        ));
    }

    fn literal_brackets_do_not_select_an_instance_array_element(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("brackets.sdf");
            fs::write(&file, r#"(DELAYFILE (TIMESCALE 1ns)
                (CELL (CELLTYPE "Buffer") (INSTANCE u\[0\])
                    (DELAY (ABSOLUTE (IOPATH a y (5))))))"#).unwrap();
            let source = format!(r#"
                `timescale 1ns/1ns
                module Buffer(input wire a, output wire y);
                    assign y = a;
                    specify (a => y) = 1; endspecify
                endmodule
                module Top(output wire ordinary, escaped);
                    bit a;
                    Buffer u[0:0](a, ordinary);
                    Buffer \u[0] (a, escaped);
                    initial begin
                        $sdf_annotate({file:?});
                        #10 a = 1;
                    end
                endmodule"#);
        }
        @build Simulation::from_sv_sources(vec![(&source, Path::new("names.sv"))], "Top").four_state(true);
        let ordinary = sim.signal("ordinary");
        let escaped = sim.signal("escaped");
        sim.run_until(11).unwrap();
        assert_eq!(sim.get_four_state(ordinary), (1u8.into(), 0u8.into()));
        assert_eq!(sim.get_four_state(escaped), (0u8.into(), 0u8.into()));
        sim.run_until(15).unwrap();
        assert_eq!(sim.get_four_state(escaped), (1u8.into(), 0u8.into()));
    }

    fn selected_ports_preserve_literal_brackets_and_unannotated_lanes(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("ports.sdf");
            fs::write(&file, r#"(DELAYFILE (TIMESCALE 1ns)
                (CELL (CELLTYPE "Cell") (INSTANCE dut)
                    (DELAY (ABSOLUTE
                        (IOPATH a y (2))
                        (IOPATH a\[4\] y\[9\] (4))
                        (IOPATH a[4] y[9] (7))
                        (IOPATH a[4:5] z (3))
                        (IOPATH a[4] z (6))))))"#).unwrap();
            let source = format!(r#"
                `timescale 1ns/1ns
                module Cell(input wire [4:5] a, input wire \a[4] ,
                            output wire [9:8] y, output wire \y[9] , output wire z);
                    assign y = a;
                    assign \y[9] = \a[4] ;
                    assign z = |a;
                    specify
                        (a[4] => y[9]) = 1;
                        (a[5] => y[8]) = 1;
                        (\a[4] => \y[9] ) = 1;
                        (a *> z) = 1;
                    endspecify
                endmodule
                module Top(output wire [1:0] y, output wire literal_name, z);
                    bit [1:0] a;
                    bit escaped;
                    Cell dut(a, escaped, y, literal_name, z);
                    initial begin
                        $sdf_annotate({file:?});
                        #10 a = 3;
                        escaped = 1;
                        #10 a = 0;
                        #10 a = 2;
                    end
                endmodule"#);
        }
        @build Simulation::from_sv_sources(vec![(&source, Path::new("ports.sv"))], "Top").four_state(true);
        let [y, literal, z] = ["y", "literal_name", "z"].map(|name| sim.signal(name));
        // A later selected annotation overrides only y[9]. The scalar
        // whose name includes brackets keeps its independent delay.
        // For z, simultaneous changes use the shorter delay of three.
        // When only a[4] changes at tick 30 its delay of six applies.
        for (tick, bus, named, full) in [
            (11, 0u8, 0u8, 0u8), (12, 1, 0, 0), (13, 1, 0, 1),
            (14, 1, 1, 1), (16, 1, 1, 1), (17, 3, 1, 1),
            (23, 2, 1, 0), (27, 0, 1, 0), (35, 0, 1, 0),
            (36, 0, 1, 1), (37, 2, 1, 1),
        ] {
            sim.run_until(tick).unwrap();
            for (signal, value) in [(y, bus), (literal, named), (z, full)] {
                assert_eq!(sim.get_four_state(signal), (value.into(), 0u8.into()), "tick {tick}");
            }
        }
        assert!(!sim.drain_runtime_events().into_iter().any(|event|
            matches!(event, RuntimeEvent::Report(report) if report.severity == Severity::Warning)
        ));
    }

    fn simultaneous_inputs_choose_the_shortest_active_annotated_path(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("paths.sdf");
            let log = dir.path().join("annotation.log");
            fs::write(&file, r#"(DELAYFILE (SDFVERSION "3.0") (TIMESCALE 1ns)
                (CELL (CELLTYPE "Gate") (INSTANCE dut)
                    (DELAY (ABSOLUTE (IOPATH a y (2) (7))
                                     (IOPATH missing y (1))
                                     (IOPATH b y (6) (3))))))"#).unwrap();
            let source = format!(r#"
                module Gate(input wire a, b, en, output wire y);
                    timeunit 1ns / 1ns;
                    assign y = a | b;
                    specify
                        if (en) (a => y) = 1;
                        (b => y) = 1;
                    endspecify
                endmodule
                module Top(output wire y);
                    timeunit 1ns / 1ns;
                    bit a, b, en;
                    Gate dut(a, b, en, y);
                    initial begin
                        $sdf_annotate({file:?}, Top, , {log:?});
                        en = 1;
                        #10 {{a, b}} = 2'b11;
                        #10 {{a, b}} = 2'b00;
                        #5 en = 0;
                        #5 {{a, b}} = 2'b11;
                        #10 {{a, b}} = 2'b00;
                        #5 en = 1;
                        #5 b = 1;
                    end
                endmodule"#);
        }
        @build Simulation::from_sv_sources(vec![(&source, Path::new("paths.sv"))], "Top").four_state(true);
        let y = sim.signal("y");
        // Both inputs change together. A wins the rise, B the fall. A
        // cannot win when its guard is false or only B changes (30.5.3).
        for (tick, value) in [
            (11, 0u8), (12, 1), (22, 1), (23, 0),
            (35, 0), (36, 1), (42, 1), (43, 0),
            (55, 0), (56, 1),
        ] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get_four_state(y), (value.into(), 0u8.into()), "tick {tick}");
        }
        let warnings: Vec<_> = sim.drain_runtime_events().into_iter().filter_map(|event| match event {
            RuntimeEvent::Report(report) if report.severity == Severity::Warning => {
                Some(String::from_utf8_lossy(&report.message).into_owned())
            }
            _ => None,
        }).collect();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("missing"), "{warnings:?}");
        let log = fs::read_to_string(log).unwrap();
        assert!(log.contains("IOPATH a y") && log.contains("IOPATH b y"), "{log}");
    }

    fn edge_qualified_paths_delay_only_the_actual_driver_transition(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("edges.sdf");
            fs::write(&file, r#"(DELAYFILE (TIMESCALE 1ns)
                (CELL (CELLTYPE "Flop") (INSTANCE ff)
                  (DELAY (ABSOLUTE (IOPATH (posedge clk) q (1:2:4) (1:2:5))
                                   (IOPATH clear_n q (2) (3)))))
                (CELL (CELLTYPE "Buffer") (INSTANCE buf1)
                  (DELAY (ABSOLUTE (IOPATH (posedge a) y (6))
                                   (IOPATH (negedge a) y (7))))))"#).unwrap();
            let source = format!(r#"
                `timescale 1ns/1ns
                module Flop(input wire clk, clear_n, d, output reg q);
                    always @(posedge clk or negedge clear_n)
                        if (!clear_n) q <= 0; else q <= d;
                    specify
                        if (clear_n) (posedge clk => (q +: d)) = 1;
                        ifnone (clk => q) = 1;
                        (negedge clear_n => (q +: 1'b0)) = 1;
                    endspecify
                endmodule
                module Buffer(input wire a, output wire y);
                    assign y = a;
                    specify
                        (posedge a => (y : a)) = 1;
                        (negedge a => (y : a)) = 1;
                    endspecify
                endmodule
                module Top(output wire q, y);
                    logic clk = 0;
                    bit d;
                    bit clear_n = 1;
                    Flop ff(clk, clear_n, d, q);
                    Buffer buf1(clk, y);
                    initial begin
                        $sdf_annotate({file:?}, , , , "TOOL_CONTROL");
                        #5 d = 1;
                        #5 clk = 1;
                        #1 d = 0;
                        #9 clk = 0;
                        #10 clear_n = 0;
                        #10 clk = 1;
                        #0 clk = 1'bx;
                    end
                endmodule"#);
        }
        @build Simulation::from_sv_sources(vec![(&source, Path::new("edges.sv"))], "Top").four_state(true);
        sim.set_sdf_corner(celox::SdfCorner::Maximum);
        let [q, y] = ["q", "y"].map(|name| sim.signal(name));
        sim.run_until(13).unwrap();
        assert_ne!(sim.get_four_state(q).1, 0u8.into());
        // The NBA sampled d=1 at the clock edge. Later changes to d do
        // not supply data to the path while it is awaiting delivery.
        for (tick, signal, value) in [
            (14, q, 1u8), (15, y, 0), (16, y, 1), (26, y, 1), (27, y, 0),
            (32, q, 1), (33, q, 0)
        ] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get_four_state(signal), (value.into(), 0u8.into()), "tick {tick}");
        }
        // The last transition at 40 ns is a negedge. The earlier
        // posedge in the same time slot must not shorten its delay.
        sim.run_until(46).unwrap();
        assert_eq!(sim.get_four_state(y), (0u8.into(), 0u8.into()));
        sim.run_until(47).unwrap();
        assert_ne!(sim.get_four_state(y).1, 0u8.into());
    }
}
