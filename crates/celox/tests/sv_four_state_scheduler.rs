//! The compiled scheduler of a four-state design: event levels are 0, 1, x
//! or z, and a change between them is an edge as IEEE 1800-2023 Table 9-2
//! has it (9.4.2), for clocks, asynchronous resets, clocks derived from
//! them and waits. Every step is checked against the reference loop.
use std::path::Path;

use num_bigint::BigUint;

/// `compiled` when the backend runs the compiled scheduler; the
/// interpreter runs every slot in the reference loop.
macro_rules! four_state_scheduler {
    ($module:ident, $backend:ident, $compiled:expr) => {
        four_state_scheduler!($module, $backend, $compiled, false);
    };
    ($module:ident, $backend:ident, $compiled:expr, $partitioned:expr) => {
        mod $module {
            use super::*;

            fn simulation(body: &str) -> celox::Simulation<impl celox::SimBackend> {
                let source = format!("`timescale 1ns/1ns\nmodule Top{body}\nendmodule");
                let builder = celox::Simulation::from_sv_sources(
                    vec![(source.as_str(), Path::new("four_state.sv"))],
                    "Top",
                )
                .four_state(true)
                .scheduler_mode(celox::SchedulerMode::Differential);
                let builder = if $partitioned {
                    builder
                        .settle_partition(celox::SettlePartition::Always)
                        .settle_check(true)
                } else {
                    builder
                };
                builder.$backend().unwrap()
            }

            /// Run `sim` until `time`, every step checked, with every kernel
            /// but the declaration initializers, which run at time zero, in
            /// the compiled scheduler's slots.
            fn run<B: celox::SimBackend>(sim: &mut celox::Simulation<B>, time: u64) {
                sim.run_until(time).unwrap();
                let stats = sim.scheduler_stats();
                assert_eq!(stats.unchecked, None);
                assert!(stats.checked_steps > 0);
                assert_eq!(stats.compiled_slots > 0, $compiled, "{stats:?}");
                assert!(
                    stats.kernels.iter().all(|kernel| match kernel {
                        celox::KernelSchedule::Compiled => true,
                        celox::KernelSchedule::Reference(reason) => {
                            reason == "a declaration initializer"
                        }
                    }),
                    "kernels: {:?}",
                    stats.kernels
                );
            }

            fn value<B: celox::SimBackend>(
                sim: &mut celox::Simulation<B>,
                name: &str,
            ) -> (u64, u64) {
                let signal = sim.signal(name);
                let (value, mask) = sim.get_four_state(signal);
                let digit = |number: BigUint| number.iter_u64_digits().next().unwrap_or(0);
                (digit(value), digit(mask))
            }

            /// A clock that moves through 0, 1, x and z: rises leave 0 or
            /// reach 1, falls leave 1 or reach 0, and x to z is a change but
            /// neither (Table 9-2).
            #[test]
            fn clock_levels_follow_table_9_2() {
                let mut sim = simulation(
                    r#";
  logic clk;
  logic [7:0] rises = 0, falls = 0, changes = 0, waited = 0;
  initial begin
    #5 clk = 1'bx; #5 clk = 1; #5 clk = 1'bz; #5 clk = 0; #5 clk = 1'bx;
    #5 clk = 0; #5 clk = 1; #5 clk = 1'bz; #5 clk = 1'bx; #5 clk = 1;
  end
  always_ff @(posedge clk) rises <= rises + 1;
  always_ff @(negedge clk) falls <= falls + 1;
  always @(clk) changes = changes + 1;
  always @(posedge clk) waited <= waited + 1;"#,
                );
                run(&mut sim, 60);
                assert_eq!(value(&mut sim, "rises"), (4, 0));
                assert_eq!(value(&mut sim, "falls"), (4, 0));
                assert_eq!(value(&mut sim, "changes"), (9, 0));
                assert_eq!(value(&mut sim, "waited"), (4, 0));
            }

            /// Exercise both polarities and every Table 9-2 transition across
            /// word boundaries in the compiled scheduler's edge bitmaps.
            #[test]
            fn many_mixed_edges_follow_table_9_2() {
                const CLOCKS: usize = 70;
                let literals = ["1'b0", "1'b1", "1'bx", "1'bz"];
                let mut body = String::from(";\n");
                for i in 0..CLOCKS {
                    let edge = if i % 2 == 0 { "posedge" } else { "negedge" };
                    body += &format!(
                        "logic c{i} = 0; logic [7:0] n{i} = 0;\n\
                         always_ff @({edge} c{i}) n{i} <= n{i} + 1;\n"
                    );
                }
                let mut before = [0usize; CLOCKS];
                let mut expected = [0u64; CLOCKS];
                body += "initial begin\n";
                for old in 0..4 {
                    for new in 0..4 {
                        for state in [old, new] {
                            body += "#1 begin\n";
                            for i in 0..CLOCKS {
                                let after = (state + i) % 4;
                                let from = before[i];
                                let edge = if i % 2 == 0 {
                                    (from == 0 && after != 0) || (from >= 2 && after == 1)
                                } else {
                                    (from == 1 && after != 1) || (from >= 2 && after == 0)
                                };
                                expected[i] += u64::from(edge);
                                before[i] = after;
                                body += &format!("c{i} = {};\n", literals[after]);
                            }
                            body += "end\n";
                        }
                    }
                }
                body += "end\n";
                let mut sim = simulation(&body);
                run(&mut sim, 40);
                for (i, expected) in expected.into_iter().enumerate() {
                    assert_eq!(
                        value(&mut sim, &format!("n{i}")),
                        (expected, 0),
                        "clock {i}"
                    );
                }
            }

            /// Asynchronous resets that become x or z: a move to x is an
            /// edge of either polarity, and the flip-flop's condition is
            /// then unknown.
            #[test]
            fn asynchronous_resets_with_unknown_levels() {
                let mut sim = simulation(
                    r#";
  logic clk = 0;
  logic rst_n, rst;
  logic [7:0] low = 5, high = 5;
  always #5 clk = ~clk;
  initial begin
    #12 rst_n = 0; rst = 1; #10 rst_n = 1; rst = 0; #20 rst_n = 1'bx; rst = 1'bx;
    #10 rst_n = 1; rst = 0; #10 rst_n = 1'bz; rst = 1'bz; #10 rst_n = 0; rst = 1;
    #10 rst_n = 1; rst = 0;
  end
  always_ff @(posedge clk or negedge rst_n) if (!rst_n) low <= 0; else low <= low + 1;
  always_ff @(posedge clk or posedge rst) if (rst) high <= 0; else high <= high + 1;"#,
                );
                run(&mut sim, 120);
            }

            /// An X-to-zero transition on the derived reset coincides with a
            /// second domain clearing the data it samples. Check compiled slots
            /// with both full and selective settling against the pre-NBA value.
            #[test]
            fn coincident_reset_samples_before_the_first_nba_wave() {
                let mut sim = simulation(
                    r#";
  bit clk;
  logic reset_n = 1, pad_n = 1, enable, data, sampled;
  wire local_n = pad_n & enable;
  initial begin #1 clk = 1; #1 clk = 0; #1 reset_n = 0; end
  initial #3 pad_n = 0;
  always_ff @(posedge clk or negedge reset_n)
    if (!reset_n) begin enable <= 1; data <= 0; end
    else data <= 1;
  always_ff @(posedge clk or negedge local_n)
    if (!local_n) sampled <= data; else sampled <= 0;"#,
                );
                run(&mut sim, 2);
                assert_eq!(value(&mut sim, "local_n").1, 1);
                run(&mut sim, 3);
                assert_eq!(value(&mut sim, "data"), (0, 0));
                assert_eq!(value(&mut sim, "sampled"), (1, 0));
            }

            /// IEEE 1800-2023 9.4.2.1: any changed OR term wakes the
            /// process. Changes while its body is delayed do not carry into
            /// its next wait. Include late terms and mask-only transitions.
            #[test]
            fn large_change_wait_recaptures_after_delay() {
                let mut sim = simulation(
                    r#";
  logic [7:0] a = 0, b = 0, c = 0, d = 0, e = 0, f = 0, g = 0, h = 0;
  integer hits = 0;
  always @(a or b or c or d or e or f or g or h) begin
    hits = hits + 1;
    #3;
  end
  initial begin
    #2 a = 8'h80;
    #1 h = 'x;
    #1 h = 'z;
    #2 b = 1;
    #1 a = 0;
    #1 h = 0;
    #2 h = 'x;
    #4 h = 'z;
    #4 h = 0;
    #4 h = 0;
    #2 c = 1;
    #4 g = 1;
    #4 d = 1;
    #4 e = 1;
    #4 f = 1;
  end"#,
                );
                run(&mut sim, 45);
                assert_eq!(value(&mut sim, "hits"), (10, 0));
            }

            /// Wake bits in both ready words must survive the same scan. A
            /// change during the delay must not leak into the rearmed wait.
            #[test]
            fn short_change_waits_publish_across_ready_words() {
                let mut body = String::from("; logic [3:0] a = 0, b = 0;\n");
                for i in 0..65 {
                    let delay = if i % 2 == 0 { 3 } else { 7 };
                    body += &format!(
                        "int hits{i} = 0; always @(a or b) begin hits{i}++; #{delay}; end\n"
                    );
                }
                body += "initial begin #2 a = 1; #1 b = 'x; #4 b = 'z; #4 a = 2; end";
                let mut sim = simulation(&body);
                run(&mut sim, 16);
                for i in 0..65 {
                    let expected = if i % 2 == 0 { 3 } else { 2 };
                    assert_eq!(
                        value(&mut sim, &format!("hits{i}")),
                        (expected, 0),
                        "waiter {i}"
                    );
                }
            }

            /// Clocks computed from a clock and an enable that is x or z
            /// for a while, and a clock divided by a flip-flop that starts
            /// at x.
            #[test]
            fn derived_clocks_with_unknown_levels() {
                let mut sim = simulation(
                    r#";
  logic clk = 0;
  logic en, rst_n;
  logic div;
  logic [7:0] gated = 0, gated_falls = 0, inverted = 0, divided = 0;
  always #5 clk = ~clk;
  initial begin
    #12 en = 1; #20 en = 1'bx; #20 en = 0; #20 en = 1'bz; #20 en = 1;
  end
  initial begin #47 rst_n = 0; #10 rst_n = 1; end
  wire gclk = clk & en;
  wire nclk = ~clk;
  always_ff @(posedge gclk) gated <= gated + 1;
  always_ff @(negedge gclk) gated_falls <= gated_falls + 1;
  always_ff @(posedge nclk) inverted <= inverted + 1;
  always_ff @(posedge clk or negedge rst_n) if (!rst_n) div <= 0; else div <= ~div;
  always_ff @(posedge div) divided <= divided + 1;"#,
                );
                run(&mut sim, 140);
            }

            /// Waits on a signal a delay process moves through x and z.
            #[test]
            fn waits_on_unknown_levels() {
                let mut sim = simulation(
                    r#";
  logic s;
  logic [7:0] rises = 0, falls = 0, changes = 0;
  initial begin
    #3 s = 1'bz; #3 s = 1'bx; #3 s = 0; #3 s = 1'bz; #3 s = 1; #3 s = 1'bx;
    #3 s = 1; #3 s = 0; #3 s = 1'bx; #3 s = 1'bx; #3 s = 0;
  end
  always @(posedge s) rises = rises + 1;
  always @(negedge s) falls = falls + 1;
  always @(s) changes = changes + 1;"#,
                );
                run(&mut sim, 40);
                // z, x, 0, z, 1, x, 1, 0, x, x, 0 from x.
                assert_eq!(value(&mut sim, "rises"), (4, 0));
                assert_eq!(value(&mut sim, "falls"), (4, 0));
                assert_eq!(value(&mut sim, "changes"), (10, 0));
            }

            /// A host that writes x or z between runs, to a reset and to a
            /// clock enable, and a host clock that starts at x.
            #[test]
            fn host_writes_and_clocks_with_unknown_levels() {
                let mut sim = simulation(
                    r#"(input logic clk, input logic rst_n, input logic en);
  logic [7:0] count = 0, gated = 0;
  logic [7:0] ticks = 0;
  logic tick = 0;
  always #3 tick = ~tick;
  always_ff @(posedge tick) ticks <= ticks + 1;
  wire gclk = clk & en;
  always_ff @(posedge clk or negedge rst_n) if (!rst_n) count <= 0; else count <= count + 1;
  always_ff @(posedge gclk) gated <= gated + 1;"#,
                );
                sim.add_clock("clk", 10, 5);
                let rst_n = sim.signal("rst_n");
                let en = sim.signal("en");
                let writes: [(u64, u8, u8, u8, u8); 6] = [
                    (17, 0, 0, 1, 1),
                    (33, 1, 0, 1, 0),
                    (48, 1, 1, 0, 1),
                    (62, 1, 0, 1, 0),
                    (80, 0, 1, 0, 1),
                    (95, 1, 0, 1, 0),
                ];
                for (time, rst_value, rst_mask, en_value, en_mask) in writes {
                    run(&mut sim, time);
                    sim.modify(|io| {
                        io.set_four_state(rst_n, rst_value.into(), rst_mask.into());
                        io.set_four_state(en, en_value.into(), en_mask.into());
                    })
                    .unwrap();
                }
                run(&mut sim, 120);
            }

            /// Four-state `always @*` lowered behind a sticky `comb_fired`
            /// startup gate must obey IEEE 1800-2023 9.2.2.2:
            /// - Wait for its first sensitivity event at time 0 (staying X).
            /// - Wake at time 0 when a continuous assignment drives a wire Z->0.
            /// - Not wake at time 0 through a transparent copy of an X reg.
            /// - Stay fired even if an input later returns to its initial X.
            ///
            /// Also verifies Z preservation across four-state wire aliasing.
            #[test]
            fn symbolic_wildcard_preserves_ieee_time_zero_startup_and_sticky_latch() {
                let mut sim = simulation(
                    r#";
  logic a;
  logic [7:0] y;
  always @* begin
    y = 8'h00;
    if (a) y = 8'h5a;
  end

  wire w_const;
  assign w_const = 1'b0;
  logic [7:0] y_const;
  always @* begin
    y_const = 8'h33;
    if (w_const) y_const = 8'haa;
  end

  logic r_uninit;
  wire w_copy;
  assign w_copy = r_uninit;
  logic [7:0] y_copy;
  always @* begin
    y_copy = 8'h77;
    if (w_copy) y_copy = 8'h88;
  end

  wire [7:0] z_src;
  wire [7:0] z_alias;
  assign z_alias = z_src;

  initial begin
    #5 a = 1'b0;
    #5 a = 1'bx;
    #5 a = 1'b1;
    #5 r_uninit = 1'b0;
  end"#,
                );
                sim.run_until(1).unwrap();
                assert_eq!(value(&mut sim, "y"), (0xff, 0xff), "t=1 y stays X");
                assert_eq!(
                    value(&mut sim, "y_const"),
                    (0x33, 0x00),
                    "t=1 w_const Z->0 wakes @*"
                );
                assert_eq!(
                    value(&mut sim, "y_copy"),
                    (0xff, 0xff),
                    "t=1 transparent X copy stays unfired"
                );
                assert_eq!(
                    value(&mut sim, "z_alias"),
                    (0x00, 0xff),
                    "t=1 Z preserved across wire copy"
                );

                run(&mut sim, 6);
                assert_eq!(value(&mut sim, "y"), (0x00, 0x00), "t=6 a=0 fires @*");

                run(&mut sim, 11);
                assert_eq!(
                    value(&mut sim, "y"),
                    (0x00, 0x00),
                    "t=11 a=X keeps @* fired"
                );

                run(&mut sim, 16);
                assert_eq!(value(&mut sim, "y"), (0x5a, 0x00), "t=16 a=1 updates y");

                run(&mut sim, 21);
                assert_eq!(
                    value(&mut sim, "y_copy"),
                    (0x77, 0x00),
                    "t=21 r_uninit=0 wakes y_copy"
                );
            }

            #[test]
            fn parameterized_unpacked_array_bounds_and_x_z_index_semantics() {
                let mut sim = simulation(
                    r#";
  localparam ADDRWIDTH = 3;
  localparam MEMDEPTH = 1 << ADDRWIDTH;

  logic clk = 1'b0;
  always #5 clk = ~clk;

  logic [7:0] ram_desc [MEMDEPTH-1:0];
  logic [7:0] ram_asc  [0:MEMDEPTH-1];
  logic [7:0] ram_off  [5:2];

  logic [3:0] raddr, waddr;
  logic       we;
  logic [7:0] wdata;
  logic [7:0] q_desc, q_asc, q_off;

  // Non-byte-multiple 4-state scalars to exercise canonical zero-padding.
  logic [2:0] narrow3;
  logic [12:0] narrow13;
  logic [12:0] narrow_out;

  always @(posedge clk) begin
    if (we) begin
      ram_desc[waddr[2:0]] <= wdata;
      ram_asc[waddr[2:0]]  <= wdata ^ 8'hff;
      ram_off[waddr]       <= wdata + 8'd1;
    end
  end

  always_comb begin
    q_desc = ram_desc[raddr[2:0]];
    q_asc  = ram_asc[raddr[2:0]];
    q_off  = ram_off[raddr];
    narrow_out = narrow13 + {10'd0, narrow3};
  end

  initial begin
    we = 1'b0;
    waddr = 4'd0;
    raddr = 4'd0;
    wdata = 8'h00;
    // Write valid entries into all three arrays.
    #2  we = 1'b1; waddr = 4'd3; wdata = 8'ha5;
    #10 waddr = 4'd5; wdata = 8'h3c;
    // Attempt OOB, X, and Z writes to ram_off (valid range 2..5) and ram_desc/asc.
    #10 waddr = 4'd6; wdata = 8'hee;
    #10 waddr = 4'd1; wdata = 8'hdd;
    #10 waddr = 4'b00x1; wdata = 8'hcc;
    #10 waddr = 4'b00z1; wdata = 8'hbb;
    #10 we = 1'b0;
    // Read back valid entries, OOB, X, and Z indices.
    #2  raddr = 4'd3; narrow3 = 3'd5; narrow13 = 13'h1234;
    #10 raddr = 4'd5; narrow3 = 3'b1x0;
    #10 raddr = 4'd6; narrow3 = 3'd2;
    #10 raddr = 4'b001x;
    #10 raddr = 4'b001z;
    #10 raddr = 4'd3;
  end"#,
                );
                sim.run_until(1).unwrap();
                assert_eq!(value(&mut sim, "narrow_out"), (0x1fff, 0x1fff));

                run(&mut sim, 70);
                assert_eq!(value(&mut sim, "q_desc"), (0xa5, 0x00));
                assert_eq!(value(&mut sim, "q_asc"), (0x5a, 0x00));
                assert_eq!(value(&mut sim, "q_off"), (0xa6, 0x00));
                assert_eq!(value(&mut sim, "narrow_out"), (0x1239, 0x0000));

                run(&mut sim, 80);
                assert_eq!(value(&mut sim, "q_desc"), (0x3c, 0x00));
                assert_eq!(value(&mut sim, "q_asc"), (0xc3, 0x00));
                assert_eq!(value(&mut sim, "q_off"), (0x3d, 0x00));
                assert_eq!(value(&mut sim, "narrow_out"), (0x1fff, 0x1fff));

                run(&mut sim, 90);
                assert_eq!(value(&mut sim, "q_off"), (0xff, 0xff), "OOB read is X");
                assert_eq!(value(&mut sim, "narrow_out"), (0x1236, 0x0000));

                run(&mut sim, 100);
                assert_eq!(value(&mut sim, "q_desc"), (0xff, 0xff), "X idx read is X");
                assert_eq!(value(&mut sim, "q_asc"), (0xff, 0xff), "X idx read is X");
                assert_eq!(value(&mut sim, "q_off"), (0xff, 0xff), "X idx read is X");

                run(&mut sim, 110);
                assert_eq!(value(&mut sim, "q_desc"), (0xff, 0xff), "Z idx read is X");
                assert_eq!(value(&mut sim, "q_asc"), (0xff, 0xff), "Z idx read is X");
                assert_eq!(value(&mut sim, "q_off"), (0xff, 0xff), "Z idx read is X");

                run(&mut sim, 120);
                assert_eq!(
                    value(&mut sim, "q_desc"),
                    (0xa5, 0x00),
                    "X/Z writes must not corrupt ram_desc[3]"
                );
                assert_eq!(
                    value(&mut sim, "q_off"),
                    (0xa6, 0x00),
                    "OOB/X/Z writes must not corrupt ram_off[3]"
                );
            }

            #[test]
            fn symbolic_wildcard_startup_elimination_preserves_ieee_boundaries() {
                let mut sim = simulation(
                    r#";
  logic [7:0] a, b, r;

  // Rule 2 positive: Z-normalizing continuous driver wakes @* at t=0.
  wire [7:0] w_and = a & b;
  logic [7:0] y_and;
  always @* y_and = (w_and === 8'hxx) ? 8'h11 : w_and;

  // Rule 2 transitive: direct wire copy of a guaranteed non-Z wire wakes @* at t=0.
  wire [7:0] w_trans = w_and;
  logic [7:0] y_trans;
  always @* y_trans = (w_trans === 8'hxx) ? 8'h22 : w_trans;

  // Rule 2 negative: direct wire copy of uninit logic stays X without waking @* at t=0.
  wire [7:0] w_copy = r;
  logic [7:0] y_copy;
  always @* y_copy = (w_copy === 8'hxx) ? 8'h33 : w_copy;

  // Rule 1 positive: default-preserving body (X -> X) can drop gate.
  logic [7:0] y_def;
  always @* y_def = a & b;

  // Rule 1 negative: non-X initialized output must keep its init value until input changes.
  logic [7:0] y_init = 8'h42;
  always @* y_init = a & b;

  initial begin
    #5 a = 8'h0f; b = 8'h3c; r = 8'h55;
  end"#,
                );
                sim.run_until(1).unwrap();
                assert_eq!(
                    value(&mut sim, "y_and"),
                    (0x11, 0x00),
                    "w_and Z->X wakes @*"
                );
                assert_eq!(
                    value(&mut sim, "y_trans"),
                    (0x22, 0x00),
                    "w_trans Z->X wakes @*"
                );
                assert_eq!(
                    value(&mut sim, "y_copy"),
                    (0xff, 0xff),
                    "transparent copy of X logic must NOT wake @* at t=0"
                );
                assert_eq!(value(&mut sim, "y_def"), (0xff, 0xff));
                assert_eq!(
                    value(&mut sim, "y_init"),
                    (0x42, 0x00),
                    "initialized @* output must keep 0x42 until inputs change"
                );

                run(&mut sim, 6);
                assert_eq!(value(&mut sim, "y_and"), (0x0c, 0x00));
                assert_eq!(value(&mut sim, "y_trans"), (0x0c, 0x00));
                assert_eq!(value(&mut sim, "y_copy"), (0x55, 0x00));
                assert_eq!(value(&mut sim, "y_def"), (0x0c, 0x00));
                assert_eq!(value(&mut sim, "y_init"), (0x0c, 0x00));
            }

            #[test]
            fn four_state_dense_case_dispatches_unknown_selectors_to_default() {
                let mut sim = simulation(
                    r#";
  logic [1:0] sel2;
  logic [2:0] sel3;
  logic [7:0] out_full, out_partial, out_ladder, out_neq;

  always_comb begin
    case (sel2)
      2'd0: out_full = 8'h10;
      2'd1: out_full = 8'h11;
      2'd2: out_full = 8'h12;
      2'd3: out_full = 8'h13;
      default: out_full = 8'hee;
    endcase

    case (sel3)
      3'd0: out_partial = 8'h20;
      3'd1: out_partial = 8'h21;
      3'd2: out_partial = 8'h22;
      3'd3: out_partial = 8'h23;
      default: out_partial = 8'hdd;
    endcase

    if (sel2 == 2'd0) begin
      out_ladder = (sel2 == 2'd0) ? 8'h40 : 8'hff;
    end else if (sel2 == 2'd1) begin
      out_ladder = 8'h41;
    end else if (sel2 == 2'd2) begin
      out_ladder = 8'h42;
    end else if (sel2 == 2'd3) begin
      out_ladder = 8'h43;
    end else begin
      out_ladder = 8'hcc;
    end

    // False branch of `sel2 != 2'd0` includes X/Z: must NOT assume sel2 == 0!
    if (sel2 != 2'd0) begin
      out_neq = 8'h91;
    end else if (sel2 == 2'd0) begin
      out_neq = 8'h90;
    end else begin
      out_neq = 8'h9x;
    end
  end

  initial begin
    #5  sel2 = 2'd0;   sel3 = 3'd0;
    #5  sel2 = 2'd2;   sel3 = 3'd3;
    #5  sel2 = 2'b0x;  sel3 = 3'd5;
    #5  sel2 = 2'b1z;  sel3 = 3'b00x;
    #5  sel2 = 2'bzz;  sel3 = 3'b0z0;
    #5  sel2 = 2'd3;   sel3 = 3'd1;
  end"#,
                );
                // At t=1 sel2/sel3 are all-X -> all dense cases hit default, neq hits else.
                sim.run_until(1).unwrap();
                assert_eq!(value(&mut sim, "out_full"), (0xee, 0x00));
                assert_eq!(value(&mut sim, "out_partial"), (0xdd, 0x00));
                assert_eq!(value(&mut sim, "out_ladder"), (0xcc, 0x00));
                assert_eq!(value(&mut sim, "out_neq"), (0x9f, 0x0f));

                run(&mut sim, 6);
                assert_eq!(value(&mut sim, "out_full"), (0x10, 0x00));
                assert_eq!(value(&mut sim, "out_partial"), (0x20, 0x00));
                assert_eq!(value(&mut sim, "out_ladder"), (0x40, 0x00));
                assert_eq!(value(&mut sim, "out_neq"), (0x90, 0x00));

                run(&mut sim, 11);
                assert_eq!(value(&mut sim, "out_full"), (0x12, 0x00));
                assert_eq!(value(&mut sim, "out_partial"), (0x23, 0x00));
                assert_eq!(value(&mut sim, "out_ladder"), (0x42, 0x00));
                assert_eq!(value(&mut sim, "out_neq"), (0x91, 0x00));

                run(&mut sim, 16);
                assert_eq!(value(&mut sim, "out_full"), (0xee, 0x00));
                assert_eq!(value(&mut sim, "out_partial"), (0xdd, 0x00));
                assert_eq!(value(&mut sim, "out_ladder"), (0xcc, 0x00));
                assert_eq!(value(&mut sim, "out_neq"), (0x9f, 0x0f));

                run(&mut sim, 21);
                assert_eq!(value(&mut sim, "out_full"), (0xee, 0x00));
                assert_eq!(value(&mut sim, "out_partial"), (0xdd, 0x00));
                assert_eq!(value(&mut sim, "out_ladder"), (0xcc, 0x00));
                // Bit 1 of 2'b1z is known 1 != 0, so `2'b1z != 2'd0` is known true.
                assert_eq!(value(&mut sim, "out_neq"), (0x91, 0x00));

                run(&mut sim, 26);
                assert_eq!(value(&mut sim, "out_full"), (0xee, 0x00));
                assert_eq!(value(&mut sim, "out_partial"), (0xdd, 0x00));
                assert_eq!(value(&mut sim, "out_ladder"), (0xcc, 0x00));
                assert_eq!(value(&mut sim, "out_neq"), (0x9f, 0x0f));

                run(&mut sim, 31);
                assert_eq!(value(&mut sim, "out_full"), (0x13, 0x00));
                assert_eq!(value(&mut sim, "out_partial"), (0x21, 0x00));
                assert_eq!(value(&mut sim, "out_ladder"), (0x43, 0x00));
                assert_eq!(value(&mut sim, "out_neq"), (0x91, 0x00));
            }

            #[test]
            fn dual_path_transitions_known_x_z_casez_and_clears_destination_masks() {
                let mut sim = simulation(
                    r#";
  logic clk = 1'b0;
  logic [31:0] a, b, acc, y_comb, y_star;
  logic [7:0] tag;
  logic [3:0] dec;
  always #5 clk = ~clk;

  // Deep enough combinational cone to trigger native dual-path fast path.
  always_comb begin
    logic [31:0] t0, t1, t2, t3;
    t0 = (a ^ b) + (a & 32'h0f0f_0f0f);
    t1 = ((t0 << 3) | (t0 >> 5)) ^ 32'h1357_9bdf;
    t2 = (t1 + b) ^ (t0 * 32'd3);
    t3 = (t2 ^ (t1 >> 2)) + (a ^ 32'h2468_ace0);
    y_comb = t3 ^ acc;
    casez (tag)
      8'b10??_0001: dec = 4'h1;
      8'b10??_0010: dec = 4'h2;
      8'b01?1_????: dec = 4'h3;
      default:      dec = 4'h0;
    endcase
  end

  always @* begin
    logic [31:0] s0, s1;
    s0 = (a + b) ^ 32'ha5a5_5a5a;
    s1 = (s0 << 1) + (b ^ 32'h00ff_ff00);
    y_star = s1 + {28'd0, dec};
  end

  always @(posedge clk) begin
    acc <= (acc ^ y_comb) + 32'd1;
  end

  initial begin
    // Start with all-X inputs/acc, then transition to known steady state.
    #12 a = 32'h0000_0011; b = 32'h0000_0022; tag = 8'b1010_0001; acc = 32'd0;
    #20 a = 32'h0000_0033; b = 32'h0000_0044; tag = 8'b1001_0010;
    #20 tag = 8'b0111_1010;
    // Inject X into a bit of `a` and a non-wildcard bit of `tag`.
    #20 a = 32'h0000_003x; tag = 8'b1000_000x;
    // Inject Z into `b`.
    #20 b = 32'h0000_00z4;
    // Clear back to all-known: slow path clears destination masks, then fast path resumes.
    #20 a = 32'h1234_5678; b = 32'h9abc_def0; tag = 8'b1011_0001; acc = 32'd7;
    #30 a = 32'h0fed_cba9; b = 32'h8765_4321; tag = 8'b0101_0000;
  end"#,
                );
                sim.run_until(1).unwrap();
                assert_ne!(value(&mut sim, "y_star").1, 0, "t=1 y_star stays X");

                // Known steady-state cycles (fast path).
                run(&mut sim, 20);
                assert_eq!(value(&mut sim, "dec"), (0x1, 0x0));
                assert_eq!(value(&mut sim, "y_comb").1, 0);
                assert_eq!(value(&mut sim, "y_star").1, 0);
                assert_eq!(value(&mut sim, "acc").1, 0);

                run(&mut sim, 40);
                assert_eq!(value(&mut sim, "dec"), (0x2, 0x0));
                assert_eq!(value(&mut sim, "y_comb").1, 0);

                run(&mut sim, 60);
                assert_eq!(value(&mut sim, "dec"), (0x3, 0x0));

                // X injection -> slow path.
                run(&mut sim, 80);
                assert_ne!(value(&mut sim, "y_comb").1, 0, "X in a must propagate");
                assert_ne!(
                    value(&mut sim, "y_star").1,
                    0,
                    "X in a must propagate to @*"
                );

                // Z injection -> slow path.
                run(&mut sim, 100);
                assert_ne!(value(&mut sim, "y_comb").1, 0, "Z in b must produce X");

                // Recovery back to all-known -> destination masks must be cleared!
                run(&mut sim, 120);
                assert_eq!(value(&mut sim, "dec"), (0x1, 0x0));
                assert_eq!(value(&mut sim, "y_comb").1, 0);
                assert_eq!(value(&mut sim, "y_star").1, 0);
                assert_eq!(value(&mut sim, "acc").1, 0);

                run(&mut sim, 160);
                assert_eq!(value(&mut sim, "dec"), (0x3, 0x0));
                assert_eq!(value(&mut sim, "y_comb").1, 0);
                assert_eq!(value(&mut sim, "y_star").1, 0);
                assert_eq!(value(&mut sim, "acc").1, 0);
            }

            #[test]
            fn dual_path_div_by_zero_and_oob_array_preserve_x() {
                let mut sim = simulation(
                    r#";
  logic [31:0] num, den, q_out, r_out;
  logic [7:0] mem [0:3];
  logic [2:0] idx;
  logic [7:0] elem_out;

  always_comb begin
    logic [31:0] tmp;
    tmp = (num ^ 32'h0000_000f) + 32'd1;
    q_out = (tmp - 32'd1) / den;
    r_out = num % den;
    elem_out = mem[idx] ^ 8'h5a;
  end

  initial begin
    mem[0] = 8'h10; mem[1] = 8'h20; mem[2] = 8'h30; mem[3] = 8'h40;
    num = 32'd100; den = 32'd5; idx = 3'd1;
    #10 den = 32'd0;
    #10 den = 32'd4; idx = 3'd6;
    #10 idx = 3'd2;
  end"#,
                );
                sim.run_until(1).unwrap();
                assert_eq!(value(&mut sim, "q_out"), (21, 0));
                assert_eq!(value(&mut sim, "r_out"), (0, 0));
                assert_eq!(value(&mut sim, "elem_out"), (0x20 ^ 0x5a, 0));

                run(&mut sim, 11);
                assert_eq!(
                    value(&mut sim, "q_out").1,
                    0xffff_ffff,
                    "div by zero must produce all-X"
                );
                assert_eq!(
                    value(&mut sim, "r_out").1,
                    0xffff_ffff,
                    "rem by zero must produce all-X"
                );

                run(&mut sim, 21);
                assert_eq!(value(&mut sim, "q_out").1, 0, "valid divisor clears X");
                assert_eq!(
                    value(&mut sim, "elem_out").1,
                    0xff,
                    "OOB array read must produce all-X"
                );

                run(&mut sim, 31);
                assert_eq!(value(&mut sim, "elem_out"), (0x30 ^ 0x5a, 0));
            }

            #[test]
            fn mixed_two_state_and_four_state_objects_pack_single_plane_without_corruption() {
                let mut sim = simulation(
                    r#";
  bit clk = 0;
  bit [63:0] b0 = 64'h0123_4567_89ab_cdef;
  logic [63:0] l0 = 64'hxxxx_ffff_0000_zzzz;
  bit [31:0] b_arr [0:7];
  logic [31:0] l_arr [0:7];
  bit [2:0] idx = 0;
  bit [63:0] b_out;
  logic [63:0] l_out;
  bit [31:0] b_arr_out;
  logic [31:0] l_arr_out;

  always #5 clk = ~clk;
  always_ff @(posedge clk) begin
    b0 <= b0 + 64'h1111_2222_3333_4444;
    l0 <= {l0[31:0], b0[31:0]};
    b_arr[idx] <= b0[31:0];
    l_arr[idx] <= l0[31:0];
    idx <= idx + 3'd1;
  end
  assign b_out = b0 ^ {32'h0, b_arr[idx - 3'd1]};
  assign l_out = l0 ^ {32'h0, l_arr[idx - 3'd1]};
  assign b_arr_out = b_arr[3'd2];
  assign l_arr_out = l_arr[3'd2];
"#,
                );
                // Verify 2-state objects truly use a single plane in 4-state mode.
                let b0_slot = sim.signal_layout(sim.signal("b0"));
                let l0_slot = sim.signal_layout(sim.signal("l0"));
                assert!(!b0_slot.is_4state);
                assert!(l0_slot.is_4state);

                run(&mut sim, 65);
                // After 6 posedges (5, 15, 25, 35, 45, 55):
                // b0 is pure 2-state and must never acquire a mask from adjacent l0.
                assert_eq!(value(&mut sim, "b0").1, 0);
                assert_eq!(value(&mut sim, "b_out").1, 0);
                assert_eq!(value(&mut sim, "b_arr_out").1, 0);
                // l_arr[2] received l0[31:0] at edge 3 (t=25) when l0 had known lower 32 bits
                // (shifted in from b0 on edge 1).
                assert_eq!(value(&mut sim, "l_arr_out").1, 0);
                // l0 itself is completely known after 2 shifts of b0[31:0].
                assert_eq!(value(&mut sim, "l0").1, 0);
            }
        }
    };
}

four_state_scheduler!(interpreter, build_interpreter, false);
#[cfg(feature = "cranelift")]
four_state_scheduler!(cranelift, build, true);
#[cfg(target_arch = "x86_64")]
four_state_scheduler!(native, build_native, true);
#[cfg(feature = "wasm-runtime")]
four_state_scheduler!(wasm, build_wasm, true);

// Exercise the same event-order and X/Z contracts with selective settling.
four_state_scheduler!(partitioned_interpreter, build_interpreter, false, true);
#[cfg(feature = "cranelift")]
four_state_scheduler!(partitioned_cranelift, build, true, true);
#[cfg(target_arch = "x86_64")]
four_state_scheduler!(partitioned_native, build_native, true, true);
#[cfg(feature = "wasm-runtime")]
four_state_scheduler!(partitioned_wasm, build_wasm, true, true);
