//! Observe the delays on both sides of a collapsed inout (IEEE 1800-2023
//! 23.3.3 and 30.4). Only the local driver incurs the outgoing path delay.
use celox::Simulation;
use std::path::Path;

sv_backends! {
    fn inout_instance_array_reads_the_corresponding_actual_slice(sim) {
        @setup {
            let source = r#"
                module Leaf(inout wire io, output wire q);
                    assign q = io;
                endmodule
                module Top(input bit [1:0] d, output wire [1:0] q);
                    wire [1:0] a = d;
                    Leaf u[1:0](a, q);
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("array.sv"))], "Top").four_state(true);
        let (d, q) = (sim.signal("d"), sim.signal("q"));
        for data in [2u8, 1] {
            sim.modify(|io| io.set(d, data)).unwrap();
            sim.eval_comb().unwrap();
            assert_eq!(sim.get_four_state(q), (data.into(), 0u8.into()));
        }
    }

    fn narrower_inout_contributes_only_its_driven_bits(sim) {
        @setup {
            let source = r#"
                module Leaf(inout wire io, input bit enable);
                    assign io = enable ? 1'b1 : 1'bz;
                endmodule
                module Top(input bit enable, output wire [1:0] bus);
                    assign bus = 2'b10;
                    Leaf u(bus, enable);
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("competing.sv"))], "Top").four_state(true);
        let (en, bus) = (sim.signal("enable"), sim.signal("bus"));
        for (enable, value, mask) in [(0u8, 2u8, 0u8), (1, 3, 1), (0, 2, 0)] {
            sim.modify(|io| io.set(en, enable)).unwrap();
            sim.eval_comb().unwrap();
            assert_eq!(sim.get_four_state(bus), (value.into(), mask.into()));
        }
    }

    fn wider_inout_releases_the_overlapping_bit_in_two_state(sim) {
        @setup {
            let source = r#"
                module Leaf(inout wire [1:0] io, input bit release_bus);
                    assign io = release_bus ? 2'bzz : 2'b00;
                endmodule
                module Top(input bit release_bus, output wire bus);
                    assign bus = 1'b1;
                    Leaf u(bus, release_bus);
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("release_bus.sv"))], "Top").four_state(false);
        let (release_bus, bus) = (sim.signal("release_bus"), sim.signal("bus"));
        for value in [1u8, 0, 1] {
            sim.modify(|io| io.set(release_bus, value)).unwrap();
            sim.eval_comb().unwrap();
            assert_eq!(sim.get(bus), value.into());
        }
    }

    fn unequal_inout_resolves_released_actual_and_selected_formal(sim) {
        @setup {
            let source = r#"
                module Leaf(inout wire [1:0] io, inout wire [1:0] other, input bit release_bus);
                    assign io = 2'b11;
                    assign other[0] = release_bus ? 1'bz : 1'b0;
                endmodule
                module Reverse(input wire [1:0] io);
                    assign io = 2'b11;
                endmodule
                module Top(input bit release_bus, output wire bus, selected, reversed);
                    assign bus = release_bus ? 1'bz : 1'b0;
                    assign selected = 1'b1;
                    assign reversed = release_bus ? 1'bz : 1'b0;
                    Leaf u(bus, selected, release_bus);
                    Reverse v(reversed);
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("release_actual.sv"))], "Top").four_state(false);
        let release_bus = sim.signal("release_bus");
        let (bus, selected) = (sim.signal("bus"), sim.signal("selected"));
        let reversed = sim.signal("reversed");
        for value in [1u8, 0, 1] {
            sim.modify(|io| io.set(release_bus, value)).unwrap();
            sim.eval_comb().unwrap();
            assert_eq!((sim.get(bus), sim.get(selected)), (value.into(), value.into()));
            assert_eq!(sim.get(reversed), value.into());
        }
    }

    fn wider_inout_samples_resolved_low_bits_and_local_high_bits(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
                module Leaf(inout wire [1:0] io, input bit clk, output logic [1:0] q);
                    assign io = 2'b10;
                    always @(posedge clk) q <= io;
                endmodule
                module Top(output wire bus, output wire [1:0] q);
                    bit clk, drive;
                    assign bus = drive ? 1'b1 : 1'bz;
                    Leaf u(bus, clk, q);
                    initial begin
                        #1 drive = 1; #1 clk = 1;
                        #2 clk = 0; drive = 0; #1 clk = 1;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("readback.sv"))], "Top").four_state(true);
        let (bus, q) = (sim.signal("bus"), sim.signal("q"));
        for (time, bit) in [(3, 1u8), (6, 0)] {
            sim.run_until(time).unwrap();
            assert_eq!(sim.get_four_state(bus), (bit.into(), bit.into()));
            assert_eq!(sim.get_four_state(q), ((2u8 | bit).into(), bit.into()));
        }
    }

    fn resized_inouts_preserve_selected_driver_strength_on_both_sides(sim) {
        @setup {
            let source = r#"
                module Leaf(inout wire [1:0] io, inout wire pin);
                    assign (weak0, weak1) io[0] = 1'b0;
                    assign (pull0, pull1) pin = 1'b1;
                endmodule
                module Top(output wire bus, output wire [1:0] pair);
                    assign (pull0, pull1) bus = 1'b1;
                    assign (weak0, weak1) pair[0] = 1'b0;
                    Leaf u(bus, pair);
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("selected.sv"))], "Top").four_state(true);
        sim.eval_comb().unwrap();
        assert_eq!(sim.get_four_state(sim.signal("bus")), (1u8.into(), 0u8.into()));
        assert_eq!(sim.get_four_state(sim.signal("pair")), (1u8.into(), 2u8.into()));
    }

    fn unequal_inout_preserves_weak_strength_against_parent_pull(sim) {
        @setup {
            let source = r#"
                module Leaf(inout wire io);
                    assign (weak0, weak1) io = 1'b0;
                endmodule
                module Wide(inout wire [1:0] io);
                    assign (weak0, weak1) io = 2'b10;
                endmodule
                module Top(output wire [1:0] bus, output wire pin);
                    assign (pull0, pull1) bus = 2'b11;
                    assign (pull0, pull1) pin = 1'b1;
                    Leaf u(bus);
                    Wide v(pin);
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("weak.sv"))], "Top").four_state(true);
        sim.eval_comb().unwrap();
        assert_eq!(sim.get_four_state(sim.signal("bus")), (3u8.into(), 0u8.into()));
        assert_eq!(sim.get_four_state(sim.signal("pin")), (1u8.into(), 0u8.into()));
    }

    fn coerced_net_ports_leave_unconnected_bits_floating(sim) {
        @setup {
            let source = r#"
                module Copy(input signed [1:0] dst, output signed [1:0] src);
                    assign dst = src;
                endmodule
                module Top(input bit d, output wire [2:0] wide, output wire [1:0] narrow);
                    wire signed [0:0] a = d;
                    wire signed [1:0] b = {d, ~d};
                    Copy first(narrow, a);
                    Copy second(wide, b);
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("coerced.sv"))], "Top").four_state(true);
        for d in [0u8, 1] {
            let input = sim.signal("d");
            sim.modify(|io| io.set(input, d)).unwrap();
            sim.eval_comb().unwrap();
            assert_eq!(sim.get_four_state(sim.signal("narrow")), (d.into(), 2u8.into()));
            assert_eq!(sim.get_four_state(sim.signal("wide")), ((d + 1).into(), 4u8.into()));
        }
    }

    fn parent_force_reaches_a_driven_inout_and_its_delayed_readback(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Cell(input wire d, inout wire pin, output wire sense);
                    assign pin = d;
                    assign sense = pin;
                    specify
                        (d => pin) = 2;
                        (pin => sense) = 3;
                    endspecify
                endmodule
                module Top(output wire bus, sense);
                    bit d;
                    wire w;
                    assign bus = w;
                    Cell pad(d, w, sense);
                    initial begin
                        #10 force w = 1;
                        #10 d = 1;
                        #5 force w = 0;
                        #5 release w;
                        #10 d = 0;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("forced.sv"))], "Top").four_state(true);
        let [bus, sense] = ["bus", "sense"].map(|name| sim.signal(name));
        for (time, pin, readback) in [
            (9, 0u8, 0u8), (10, 1, 0), (12, 1, 0), (13, 1, 1),
            (25, 0, 1), (28, 0, 0),
            // The local drive changed under the force. Its pending delay
            // expired at 22, so release exposes its new value immediately.
            (30, 1, 0), (33, 1, 1),
            (41, 1, 1), (42, 0, 1), (45, 0, 0),
        ] {
            sim.run_until(time).unwrap();
            for (signal, value) in [(bus, pin), (sense, readback)] {
                assert_eq!(sim.get_four_state(signal), (value.into(), 0u8.into()), "at {time}");
            }
        }
    }

    fn resolved_inout_is_both_a_path_source_and_a_destination(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Pad(input wire en, d, inout wire io, output wire sense);
                    assign io = en ? d : 1'bz;
                    assign sense = io;
                    specify
                        (en *> io) = 4;
                        (d => io) = 2;
                        (io => sense) = 3;
                    endspecify
                endmodule
                module Top(output wire bus, sense);
                    bit en, d = 1;
                    tri0 w;
                    logic ext = 1'bz;
                    assign w = ext;
                    assign bus = w;
                    Pad pad(en, d, w, sense);
                    initial begin
                        #10 en = 1;
                        #10 ext = 0;
                        #5 ext = 1'bz;
                        #5 d = 0;
                        #10 d = 1;
                        #10 en = 0;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("pad.sv"))], "Top").four_state(true);
        let [bus, sense] = ["bus", "sense"].map(|name| sim.signal(name));
        let low = (0u8, 0u8);
        let high = (1, 0);
        let x = (1, 1);
        for (time, pin, readback) in [
            (13, low, low), (14, high, low), (17, high, high),
            // An external drive is immediate. Contention and its release
            // reach the readback only after the io-to-sense delay.
            (20, x, high), (22, x, high), (23, x, x),
            (25, high, x), (28, high, high),
            (31, high, high), (32, low, high), (35, low, low),
            (42, high, low), (45, high, high),
            // Releasing the delayed driver reveals the implicit pull.
            (53, high, high), (54, low, high), (57, low, low),
        ] {
            sim.run_until(time).unwrap();
            for (signal, (value, mask)) in [(bus, pin), (sense, readback)] {
                assert_eq!(sim.get_four_state(signal), (value.into(), mask.into()), "at {time}");
            }
        }
    }
}
