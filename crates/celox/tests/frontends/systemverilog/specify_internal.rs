//! Observe the undelayed logic and the path output on either side of
//! each deadline (IEEE 1800-2023 30.4.3, 30.5.3).
use celox::Simulation;
use std::path::Path;

sv_backends! {
    @direct
    fn gate_chain_uses_the_changing_input_delay_once(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                module Chain(input wire a, b, inhibit, output wire y);
                    wire n, t;
                    not (n, a);
                    or (t, n, b, inhibit);
                    not (y, t);
                    specify
                        (a => y) = 3;
                        (b => y) = 5;
                    endspecify
                endmodule
                module Top(output wire y);
                    bit a, b, inhibit;
                    Chain dut(a, b, inhibit, y);
                    initial begin
                        #10 a = 1;
                        #10 b = 1;
                        #10 b = 0;
                        #10 inhibit = 1;
                        #10 inhibit = 0;
                        #10 {a, b} = 2'b01;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("chain.sv"))], "Top").four_state(true);
        let y = sim.signal("y");
        // The inhibit port has no path. Simultaneous a and b changes use
        // the shorter active delay, regardless of internal gate depth.
        for (tick, value) in [
            (12, 0u8), (13, 1), (24, 1), (25, 0), (34, 0), (35, 1),
            (40, 0), (50, 1), (62, 1), (63, 0),
        ] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get_four_state(y), (value.into(), 0u8.into()), "tick {tick}");
        }
    }

    fn buffered_register_and_sequential_udp_propagate_the_sampled_value(sim) {
        @setup {
            let source = r#"
                `timescale 1ns/1ns
                primitive Dff(q, d, clk, reset_n);
                    output q;
                    reg q;
                    input d, clk, reset_n;
                    table
                        ? ? 0 : ? : 0;
                        ? n 1 : ? : -;
                        0 r 1 : ? : 0;
                        1 r 1 : ? : 1;
                        * ? 1 : ? : -;
                        ? ? p : ? : -;
                    endtable
                endprimitive
                module Pair(input wire d, clk, reset_n, output wire buffered, primitive_q);
                    reg stored;
                    always @(posedge clk or negedge reset_n)
                        if (!reset_n) stored <= 0; else stored <= d;
                    buf (buffered, stored);
                    Dff ff(primitive_q, d, clk, reset_n);
                    specify
                        if (reset_n) (posedge clk *> (buffered, primitive_q : d)) = (2, 4);
                        (negedge reset_n *> (buffered, primitive_q : 1'b0)) = 3;
                    endspecify
                endmodule
                module Top(output wire buffered, primitive_q);
                    bit d = 1;
                    bit clk;
                    bit reset_n = 1;
                    Pair dut(d, clk, reset_n, buffered, primitive_q);
                    initial begin
                        #5 reset_n = 0;
                        #5 reset_n = 1;
                        #5 clk = 1;
                        #1 d = 0;
                        #4 clk = 0;
                        #5 clk = 1;
                    end
                endmodule"#;
        }
        @build Simulation::from_sv_sources(vec![(source, Path::new("buffered.sv"))], "Top").four_state(true);
        let outputs = ["buffered", "primitive_q"].map(|name| sim.signal(name));
        sim.run_until(7).unwrap();
        for &signal in &outputs {
            assert_ne!(sim.get_four_state(signal).1, 0u8.into());
        }
        // d drops after the edge but before delivery. Both models still
        // deliver the sampled 1 at tick 17 and the next sample at tick 29.
        for (tick, value) in [(8, 0u8), (16, 0), (17, 1), (28, 1), (29, 0)] {
            sim.run_until(tick).unwrap();
            for &signal in &outputs {
                assert_eq!(sim.get_four_state(signal), (value.into(), 0u8.into()), "tick {tick}");
            }
        }
    }
}
