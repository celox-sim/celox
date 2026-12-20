//! Observe the delays on both sides of a collapsed inout (IEEE 1800-2023
//! 23.3.3 and 30.4). Only the local driver incurs the outgoing path delay.
use celox::Simulation;
use std::path::Path;

sv_backends! {
    @direct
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
