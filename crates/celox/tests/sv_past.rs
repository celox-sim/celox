//! `$past(e, k, gate)` is the sampled value of `e` at the `k`-th previous
//! tick of its clock at which `gate` held, and `$rose`, `$fell`, `$stable`
//! and `$changed` compare the sampled value with the one at the previous
//! tick. Before enough ticks, the past value is the default sampled value
//! (IEEE 1800-2023 16.9.3). The clock is inferred from an edge-triggered
//! process with one event (16.14.6).
use std::path::Path;

/// A clock rising at 1, 3, 5, 7, ... and the declarations of the tests.
const HEADER: &str = "`timescale 1ns/1ns\nmodule Top;\n  bit clk, en;\n  bit [7:0] a, p1, p2, g;\n  \
                      bit b; logic l; int rn, fn_, sn, cn, lr, ls;\n  always #1 clk = ~clk;\n";

macro_rules! past {
    ($module:ident, $backend:ident) => {
        mod $module {
            use super::*;

            fn simulation(body: &str) -> celox::Simulation<impl celox::SimBackend> {
                let source = format!("{HEADER}{body}\nendmodule");
                celox::Simulation::from_sv_sources(
                    vec![(source.as_str(), Path::new("past.sv"))],
                    "Top",
                )
                .$backend()
                .unwrap()
            }

            fn value(sim: &mut celox::Simulation<impl celox::SimBackend>, name: &str) -> u64 {
                let signal = sim.signal(name);
                sim.get(signal).try_into().unwrap()
            }

            /// `a` is 0, 1, 2, 3 at the ticks 1, 3, 5, 7.
            #[test]
            fn past_values_are_sampled_at_earlier_ticks() {
                let mut sim = simulation(
                    "  always @(posedge clk) begin p1 <= $past(a); p2 <= $past(a, 2); end\n  \
                     initial begin #2 a = 1; #2 a = 2; #2 a = 3; end",
                );
                sim.run_until(5).unwrap();
                assert_eq!((value(&mut sim, "p1"), value(&mut sim, "p2")), (1, 0));
                sim.run_until(7).unwrap();
                assert_eq!((value(&mut sim, "p1"), value(&mut sim, "p2")), (2, 1));
            }

            #[test]
            fn sampled_history_in_selects_uses_previous_ticks() {
                let mut sim = simulation(r#"
  bit i;
  bit [1:0] data = 2'b10;
  bit p, r, f, s, c;
  always @(posedge clk) begin
    p <= data[$past($sampled(i))];
    r <= data[$rose($sampled(i))];
    f <= data[$fell($sampled(i))];
    s <= data[$stable($sampled(i))];
    c <= data[$changed($sampled(i))];
  end
  initial begin #2 i = 1; #4 i = 0; end
"#);
                for (time, expected) in [
                    (1, [0, 0, 0, 1, 0]),
                    (3, [0, 1, 0, 0, 1]),
                    (5, [1, 0, 0, 1, 0]),
                    (7, [1, 0, 1, 0, 1]),
                ] {
                    sim.run_until(time).unwrap();
                    assert_eq!(["p", "r", "f", "s", "c"].map(|n| value(&mut sim, n)), expected, "time={time}");
                }
            }

            #[test]
            fn real_stability_uses_numeric_equality() {
                let mut sim = simulation(r#"
  real d;
  shortreal e;
  bit ds, dc, es, ec, nested;
  always @(posedge clk) begin
    ds <= $stable(d); dc <= $changed(d);
    es <= $stable(e); ec <= $changed(e);
    nested <= $stable($sampled(d + 0.0));
  end
  initial begin
    #2 d = 1.5; e = 1.5;
    #4 d = 0.0; e = 0.0;
    #2 d = -0.0; e = -0.0;
  end
"#);
                for (time, expected) in [(1, [1, 0]), (3, [0, 1]), (5, [1, 0]), (7, [0, 1]), (9, [1, 0])] {
                    sim.run_until(time).unwrap();
                    assert_eq!(["ds", "dc"].map(|n| value(&mut sim, n)), expected, "real time={time}");
                    assert_eq!(["es", "ec"].map(|n| value(&mut sim, n)), expected, "shortreal time={time}");
                    assert_eq!(value(&mut sim, "nested"), expected[0]);
                }
            }

            /// The gate's ticks: with `en` low at the tick of 5, `$past(a, 1,
            /// en)` at 7 is the value at 3.
            #[test]
            fn a_gate_skips_ticks() {
                let mut sim = simulation(
                    "  always @(posedge clk) g <= $past(a, 1, en);\n  \
                     initial begin en = 1; #2 a = 1; #2 a = 2; en = 0; #2 a = 3; en = 1; end",
                );
                sim.run_until(7).unwrap();
                assert_eq!(value(&mut sim, "g"), 1);
            }

            /// An omitted number of ticks is one.
            #[test]
            fn an_omitted_number_of_ticks_is_one() {
                let mut sim = simulation(
                    "  always @(posedge clk) g <= $past(a, , en);\n  \
                     initial begin en = 1; #2 a = 1; #2 a = 2; en = 0; #2 a = 3; en = 1; end",
                );
                sim.run_until(7).unwrap();
                assert_eq!(value(&mut sim, "g"), 1);
            }

            /// The gate is evaluated at the tick, before the body clears it:
            /// the tick of 3 takes `a` = 1 into the history.
            #[test]
            fn a_gate_is_evaluated_before_the_body() {
                let mut sim = simulation(
                    "  always @(posedge clk) begin g <= $past(a, 1, en); en = 0; end\n  \
                     initial begin #2 en = 1; a = 1; #2 en = 1; a = 2; end",
                );
                sim.run_until(5).unwrap();
                assert_eq!(value(&mut sim, "g"), 1);
            }

            /// The number of ticks is a constant expression.
            #[test]
            fn the_number_of_ticks_is_a_constant_expression() {
                let mut sim = simulation(
                    "  localparam int K = 1;\n  \
                     always @(posedge clk) begin p1 <= $past(a, K); p2 <= $past(a, K + 1); end\n  \
                     initial begin #2 a = 1; #2 a = 2; #2 a = 3; end",
                );
                sim.run_until(7).unwrap();
                assert_eq!((value(&mut sim, "p1"), value(&mut sim, "p2")), (2, 1));
            }

            /// The fractional sample at time 3 reaches the property two ticks later.
            #[test]
            fn real_past_folds_tick_expression_without_rounding() {
                let mut sim = simulation(r#"
  localparam int N = 3;
  real d;
  int hits;
  initial begin #2 d = 1.25; #2 d = -2.5; end
  assert property (@(posedge clk) $past(d, N - 1) == 1.25) hits++; else;
"#);
                sim.run_until(5).unwrap();
                assert_eq!(value(&mut sim, "hits"), 0);
                sim.run_until(7).unwrap();
                assert_eq!(value(&mut sim, "hits"), 1);
            }

            /// `b` is 0, 1, 1, 0 at the ticks 1, 3, 5, 7; its value before
            /// the first tick is 0.
            #[test]
            fn value_changes_compare_with_the_previous_tick() {
                let mut sim = simulation(
                    "  always @(posedge clk) begin\n    \
                     if ($rose(b)) rn <= rn + 1;\n    \
                     if ($fell(b)) fn_ <= fn_ + 1;\n    \
                     if ($stable(b)) sn <= sn + 1;\n    \
                     if ($changed(b)) cn <= cn + 1;\n  \
                     end\n  \
                     initial begin #2 b = 1; #4 b = 0; end",
                );
                sim.run_until(7).unwrap();
                assert_eq!(
                    ["rn", "fn_", "sn", "cn"].map(|name| value(&mut sim, name)),
                    [1, 1, 2, 2]
                );
            }

            /// Case equality: in four-state simulation `l` is X before the
            /// first tick and at it, which is stable, and X to 1 is a rise.
            #[test]
            fn unknown_values_compare_with_case_equality() {
                let body = "  always @(posedge clk) begin\n    \
                            if ($stable(l)) ls <= ls + 1;\n    \
                            if ($rose(l)) lr <= lr + 1;\n  \
                            end\n  \
                            initial #2 l = 1;";
                let source = format!("{HEADER}{body}\nendmodule");
                let mut sim = celox::Simulation::from_sv_sources(
                    vec![(source.as_str(), Path::new("past.sv"))],
                    "Top",
                )
                .four_state(true)
                .$backend()
                .unwrap();
                sim.run_until(1).unwrap();
                assert_eq!((value(&mut sim, "ls"), value(&mut sim, "lr")), (1, 0));
                sim.run_until(3).unwrap();
                assert_eq!((value(&mut sim, "ls"), value(&mut sim, "lr")), (1, 1));
            }

            /// Before the first tick the past value is the declared value.
            #[test]
            fn the_first_tick_sees_the_declared_value() {
                let mut sim = simulation(
                    "  bit [7:0] d = 5;\n  \
                     always @(posedge clk) p1 <= $past(d);\n  \
                     initial #0 d = 6;",
                );
                sim.run_until(1).unwrap();
                assert_eq!(value(&mut sim, "p1"), 5);
            }

            /// With an asynchronous reset the body reads the reset, so the
            /// clock is inferred (IEEE 1800-2023 16.14.6); a run for the
            /// reset is no tick. `a` is 0, 1, 2 at the ticks 1, 3, 5, and the
            /// reset pulses low at 4: had that run shifted the history,
            /// `$past(a, 2)` would be 1 at 5.
            #[test]
            fn an_asynchronous_reset_is_no_tick() {
                let mut sim = simulation(
                    "  bit rst = 1;\n  \
                     always_ff @(posedge clk or negedge rst)\n    \
                     if (!rst) p2 <= p2 + 1; else p1 <= $past(a, 2);\n  \
                     initial begin #2 a = 1; #2 a = 2; rst = 0; #0 rst = 1; end",
                );
                sim.run_until(5).unwrap();
                assert_eq!((value(&mut sim, "p1"), value(&mut sim, "p2")), (0, 1));
                sim.run_until(7).unwrap();
                assert_eq!(value(&mut sim, "p1"), 1);
            }

            /// Multi-event processes count all four-state clock edges
            /// (IEEE 1800-2023 Table 9-2), including transitions into X/Z.
            #[test]
            fn four_state_clock_edges_advance_history() {
                for (edge, old, new) in [
                    ("posedge", "0", "1"),
                    ("posedge", "0", "x"),
                    ("posedge", "0", "z"),
                    ("posedge", "x", "1"),
                    ("posedge", "z", "1"),
                    ("negedge", "1", "0"),
                    ("negedge", "1", "x"),
                    ("negedge", "1", "z"),
                    ("negedge", "x", "0"),
                    ("negedge", "z", "0"),
                ] {
                    let source = format!(r#"`timescale 1ns/1ns
module Top;
  logic clk = 1'b{old};
  bit rst = 1;
  bit [7:0] a, p;
  always_ff @({edge} clk or negedge rst)
    if (!rst) p <= 0; else p <= $past(a);
  initial begin
    a = 11;
    #1 clk = 1'b{new};
    #1 a = 22; clk = 1'b{old};
    #1 clk = 1'b{new};
  end
endmodule"#);
                    let mut sim = celox::Simulation::from_sv_sources(
                        vec![(source.as_str(), Path::new("past.sv"))], "Top",
                    ).four_state(true).$backend().unwrap();
                    sim.run_until(3).unwrap();
                    assert_eq!(value(&mut sim, "p"), 11, "{edge} {old}->{new}");
                }
            }

            /// A function called by a clocked process infers its clock.
            #[test]
            fn subroutines_infer_the_clock_of_their_caller() {
                let mut sim = simulation(
                    "  function bit [7:0] previous();\n    \
                     return $past(a);\n  \
                     endfunction\n  \
                     always @(posedge clk) p1 <= previous();\n  \
                     initial begin #2 a = 1; #2 a = 2; #2 a = 3; end",
                );
                sim.run_until(7).unwrap();
                assert_eq!(value(&mut sim, "p1"), 2);
            }

            /// So does the default of an omitted argument.
            #[test]
            fn argument_defaults_infer_the_clock_of_their_caller() {
                let mut sim = simulation(
                    "  function bit [7:0] pass(bit [7:0] v = $past(a));\n    \
                     return v;\n  \
                     endfunction\n  \
                     always @(posedge clk) p1 <= pass();\n  \
                     initial begin #2 a = 1; #2 a = 2; #2 a = 3; end",
                );
                sim.run_until(7).unwrap();
                assert_eq!(value(&mut sim, "p1"), 2);
            }

            /// A subroutine's history is as deep as its own calls need, also
            /// beyond the caller's.
            #[test]
            fn subroutines_declare_their_own_history() {
                let mut sim = simulation(
                    "  function bit [7:0] deeper();\n    \
                     return $past(a, 2);\n  \
                     endfunction\n  \
                     always @(posedge clk) begin p1 <= $past(a); p2 <= deeper(); end\n  \
                     initial begin #2 a = 1; #2 a = 2; #2 a = 3; end",
                );
                sim.run_until(7).unwrap();
                assert_eq!((value(&mut sim, "p1"), value(&mut sim, "p2")), (2, 1));
            }

            #[test]
            fn continuous_value_changes_read_strictly_prior_edges() {
                let mut sim = simulation(r#"
  bit [1:0] d = 2'b01;
  wire [3:0] changes;
  localparam int HIGH = 1;
  wire falling;
  wire high_rise = $rose(d[HIGH], @(posedge clk));
  assign changes = {$rose(d, @(posedge clk)), $fell(d, @(posedge clk)),
                    $stable(d, @(posedge clk)), $changed(d, @(posedge clk))};
  assign falling = $changed(d, @(negedge clk));
  initial begin #2 d = 3; #1 d <= 2; #2 d = 1; end
"#);
                // The NBA at tick 3 first affects the sample at time 4.
                // Changing only the high bit at time 2 is not a rise.
                for (time, positive, negative) in [
                    (1, 0b0010, 0),
                    (2, 0b0010, 0),
                    (3, 0b0001, 1),
                    (4, 0b0101, 1),
                    (5, 0b0101, 0),
                    (6, 0b1001, 1),
                    (7, 0b1001, 0),
                    (8, 0b0010, 0),
                ] {
                    sim.run_until(time).unwrap();
                    assert_eq!(value(&mut sim, "changes"), positive, "time {time}");
                    assert_eq!(value(&mut sim, "falling"), negative, "time {time}");
                    assert_eq!(value(&mut sim, "high_rise"), u64::from(time == 3), "time {time}");
                }
            }

            #[test]
            fn continuous_value_changes_in_select_positions() {
                let mut sim = simulation(r#"
  bit d;
  bit [1:0] data = 2'b10;
  wire q, other;
  assign q = data[$rose(d, @(posedge clk))];
  assign other = data[!$rose(d, @(posedge clk))];
  initial #2 d = 1;
"#);
                // At time 3 the current sample is 1 and the previous
                // positive edge saw 0. At time 4 both samples are 1.
                for time in 1..=5 {
                    sim.run_until(time).unwrap();
                    assert_eq!(value(&mut sim, "q"), u64::from(time == 3), "time {time}");
                    assert_eq!(value(&mut sim, "other"), u64::from(time != 3), "time {time}");
                }
            }

            /// Only the call inside the assertion evaluates the default
            /// argument that reads the clock (16.14.6 c.2).
            #[test]
            fn assertion_only_calls_do_not_disqualify_a_clock() {
                // The default assertion action can require an explicit wait.
                for action in ["else p2 <= 1", ""] {
                    let body = format!(r#"
  function automatic bit pin(input bit v = clk); return v; endfunction
  always_ff @(posedge clk or posedge en) begin
    if (en) p1 <= 0;
    else p1 <= $past(a) ^ pin(0);
    assert (pin()) {action};
  end
  initial begin #2 a = 7; #2 a = 11; end
"#);
                    let mut sim = simulation(&body);
                    sim.run_until(5).unwrap();
                    assert_eq!(value(&mut sim, "p1"), 7);
                    assert_eq!(value(&mut sim, "p2"), 0);
                }
            }

            #[test]
            fn different_bits_of_a_packed_union_are_distinct_clock_terms() {
                let mut sim = simulation(r#"
  typedef struct packed { bit hi, lo; } Pair;
  union packed { Pair left; Pair right; } u;
  always @(posedge u.left.lo) begin
    assert (u.left.lo);
    if (!u.right.hi) p1 = $past(a);
  end
  initial begin
    a = 11; #1 u.left.lo = 1;
    #1 u.left.lo = 0; a = 23; #1 u.left.lo = 1;
  end
"#);
                sim.run_until(4).unwrap();
                assert_eq!(value(&mut sim, "p1"), 11);
            }

            #[test]
            fn sibling_instances_of_the_same_module_have_distinct_clocks() {
                let source = r#"`timescale 1ns/1ns
module Child(input bit clk, output int q);
    int a;
    always @(posedge $root.Top.u.clk) begin
        assert ($root.Top.u.clk);
        if (!Top.v.clk) q = $past(a);
    end
    initial begin a = 11; #2 a = 23; end
endmodule
module Top(output int q);
    bit clk;
    int alt;
    Child u(clk, q);
    Child v(1'b0, alt);
    always #1 clk = !clk;
endmodule
"#;
                let mut sim = celox::Simulation::from_sv_sources(
                    vec![(source, Path::new("past.sv"))], "Top",
                )
                .$backend()
                .unwrap();
                sim.run_until(4).unwrap();
                assert_eq!(value(&mut sim, "q"), 11);
            }

            #[test]
            fn child_instance_references_to_the_clock_prevent_inference() {
                for (event, read, extra) in [
                    ("clk", "$root.Top.u.clk", ""),
                    ("Top.u.clk", "clk", ""),
                    ("clk", "u.clk", ""),
                    ("clk", "$root.Top.u.clk", "int alt; Child v(alt);"),
                    ("Top.u.clk", "clk", "int alt; Child v(alt);"),
                    ("$root.Top.u.clk", "Top.u.clk", "int alt; Child v(alt);"),
                ] {
                    let source = format!(r#"
module Child(output int q);
    bit clk;
    int a;
    always @(posedge {event}) begin
        assert (clk);
        if ({read}) q = $past(a);
    end
endmodule
module Top(output int q);
    Child u(q);
    {extra}
endmodule
"#);
                    let error = celox::Simulation::from_sv_sources(
                        vec![(source.as_str(), Path::new("past.sv"))], "Top",
                    )
                    .$backend()
                    .err()
                    .expect("ordinary use of the instance's own clock");
                    assert!(error.to_string().contains("whose clock it infers"), "{event} {read}: {error}");
                }
            }

            #[test]
            fn a_module_signal_shadowed_by_a_generate_clock_is_a_different_signal() {
                let mut sim = simulation(r#"
  bit tick;
  if (1) begin : gen
    bit tick;
    always @(posedge tick) begin
      assert (tick);
      if (!Top.tick) p1 = $past(a);
    end
    initial begin
      a = 11;
      #1 tick = 1;
      #1 tick = 0; a = 23;
      #1 tick = 1;
    end
  end
"#);
                sim.run_until(4).unwrap();
                assert_eq!(value(&mut sim, "p1"), 11);
            }

            #[test]
            fn ordinary_read_of_the_clock_through_a_modport_prevents_inference() {
                for (range, element, read) in [
                    ("", "", "p . clk"),
                    ("", "", "read_clk()"),
                    ("[1:0]", "[1]", "p[0+1].clk"),
                    ("[1:0]", "[1]", "read_clk()"),
                ] {
                    let source = format!(r#"
interface Bus;
    bit clk;
    int data;
    modport reader(input clk, data);
endinterface
module Read(Bus.reader p{range}, output int q);
    function automatic bit read_clk(); return p{element}.clk; endfunction
    always @(posedge p{element}.clk) begin
        assert (p{element}.clk);
        if ({read}) q = $past(p{element}.data);
    end
endmodule
module Top(output int q);
    Bus b{range}();
    Read reader(b, q);
endmodule
"#);
                    let error = celox::Simulation::from_sv_sources(
                        vec![(source.as_str(), Path::new("past.sv"))],
                        "Top",
                    )
                    .$backend()
                    .err()
                    .expect("ordinary use of p.clk");
                    assert!(error.to_string().contains("whose clock it infers"), "{error}");
                }
            }

            #[test]
            fn a_call_can_use_the_reset_without_using_the_clock() {
                let mut sim = simulation(r#"
  struct packed { bit clk, reset; } flags;
  function automatic bit read_clock(); return flags.clk; endfunction
  function automatic bit in_reset(); return flags.reset; endfunction
  always @(posedge flags.clk or posedge flags.reset) begin
    if (in_reset()) p1 = 0;
    else begin
      assert (read_clock());
      p1 = $past(a);
    end
  end
  initial begin
    a = 2;
    #1 flags.clk = 1;
    #1 flags.clk = 0; a = 4;
    #1 flags.reset = 1;
    #1 flags.reset = 0; a = 7;
    #1 flags.clk = 1;
  end
"#);
                sim.run_until(5).unwrap();
                assert_eq!(value(&mut sim, "p1"), 2);
            }

            #[test]
            fn a_clock_selected_from_a_packed_record_still_must_be_unique() {
                for (procedure, condition) in [
                    ("always", "flags.clk && !flags.reset"),
                    ("always", "enable"),
                    ("always", "read_clock() && !flags.reset"),
                    ("initial", "read_clock() && !flags.reset"),
                    ("always", "through_default() && !flags.reset"),
                    ("always", "update_clock() && !flags.reset"),
                ] {
                    let source = format!(
                        "module Top;
                            struct packed {{ bit clk, reset; }} flags;
                            bit enable;
                            int value, data;
                            function automatic bit read_clock(); return flags.clk; endfunction
                            function automatic bit through_default(input bit v = flags.clk);
                                return v;
                            endfunction
                            function automatic bit update_clock();
                                flags.clk = 0;
                                return 1;
                            endfunction
                            {procedure} @(posedge flags.clk or posedge flags.reset) begin
                                assert (read_clock() || flags.reset);
                                if ({condition}) value = $past(data);
                            end
                         endmodule"
                    );
                    let error = celox::Simulation::from_sv_sources(
                        vec![(source.as_str(), Path::new("packed.sv"))],
                        "Top",
                    )
                    .$backend()
                    .err()
                    .expect("neither or both event terms satisfy 16.14.6");
                    assert!(error.to_string().contains("whose clock it infers"), "{error}");
                }
            }

            #[test]
            fn a_pure_index_function_selects_the_history_clock() {
                let mut sim = simulation(r#"
  bit [1:0] clocks;
  bit index;
  function automatic bit pick(bit i); return i; endfunction
  always @(posedge clocks[pick(index)] or posedge en)
    if (en) p1 <= 0; else p1 <= $past(a);
  initial begin
    clocks = 2'b10; a = 11;
    #1 index = 1;
    #1 index = 0; a = 17;
    #1 en = 1;
    #1 en = 0; a = 23;
    #1 index = 1;
  end
"#);
                sim.run_until(6).unwrap();
                assert_eq!(value(&mut sim, "p1"), 11);
            }

            #[test]
            fn an_index_uses_the_declarations_visible_in_its_block() {
                for body in [
                    "int I; I = 1; if (clocks[I]) p1 <= $past(a);",
                    "begin : nested int I; I = 1; if (clocks[I]) p1 <= $past(a); end",
                    "for (int I = 1; I <= 1; I++) if (clocks[I]) p1 <= $past(a);",
                ] {
                    let source = format!(r#"{HEADER}
  localparam int I = 0;
  bit [1:0] clocks;
  always @(posedge clocks[1]) begin
    {body}
    assert (clocks[1]);
  end
endmodule
"#);
                    let error = celox::Simulation::from_sv_sources(
                        vec![(source.as_str(), Path::new("index.sv"))],
                        "Top",
                    )
                    .$backend()
                    .err()
                    .expect("a local index can select the clock");
                    assert!(error.to_string().contains("whose clock it infers"), "{body}: {error}");
                }
                let mut sim = simulation(r#"
  localparam int I = 0;
  bit [1:0] clocks;
  always @(posedge clocks[1]) begin
    begin : nested int I; I = 1; rn = I; end
    assert (clocks[1]);
    if (clocks[I]) p1 <= $past(a);
  end
  initial begin
    clocks = 1; a = 11;
    #1 clocks[1] = 1;
    #1 clocks[1] = 0; a = 17;
    #1 clocks[1] = 1;
  end
"#);
                sim.run_until(4).unwrap();
                assert_eq!(value(&mut sim, "p1"), 11);
            }

            #[test]
            fn a_dynamic_bit_select_still_uses_the_selected_interface() {
                for lane in [0, 1] {
                    let source = format!(r#"
`timescale 1ns/1ns
interface Bus;
    bit [1:0] clocks;
    modport monitor(input clocks);
endinterface
module Reader(Bus.monitor p[1:0], input int a, output int q);
    int i = 1;
    always @(posedge p[0].clocks[1]) begin
        assert (p[0].clocks[1]);
        if (p[{lane}].clocks[i]) q <= $past(a);
    end
endmodule
module Top(output int q);
    Bus bus[1:0]();
    int a = 11;
    Reader r(bus, a, q);
    initial begin
        bus[1].clocks[1] = 1;
        #1 bus[0].clocks[1] = 1;
        #1 bus[0].clocks[1] = 0; a = 17;
        #1 bus[0].clocks[1] = 1;
    end
endmodule
"#);
                    let sim = celox::Simulation::from_sv_sources(
                        vec![(source.as_str(), Path::new("port.sv"))],
                        "Top",
                    )
                    .$backend();
                    if lane == 0 {
                        let error = sim.err().expect("the read can overlap the clock");
                        assert!(error.to_string().contains("whose clock it infers"), "{error}");
                    } else {
                        let mut sim = sim.unwrap();
                        sim.run_until(4).unwrap();
                        assert_eq!(value(&mut sim, "q"), 11);
                    }
                }
            }

            #[test]
            fn a_folded_index_still_reads_its_arguments() {
                for (event, edge, condition, overlaps) in [
                    ("clk", "clk", "v[pick(clk)]", true),
                    ("clk", "clk", "v[pick(w[pick(clk)])]", true),
                    ("clocks[1]", "clocks[1]", "v[pick(clocks[1])]", true),
                    ("clocks[1]", "clocks[1]", "v[pick(clocks[0])]", false),
                    ("z[pick(clk)]", "z[0]", "clk", true),
                    ("z[pick(clocks[1])]", "z[0]", "v[pick(clocks[0])]", false),
                ] {
                    let source = format!(r#"
`timescale 1ns/1ns
module Top;
  bit clk;
  bit [1:0] clocks, w, z, v = 1;
  int a = 11, q;
  function automatic int pick(bit x); return 0; endfunction
  always @(posedge {event}) begin
    assert ({edge});
    if ({condition}) q <= $past(a);
  end
  initial begin
    #1 {edge} = 1;
    #1 {edge} = 0; a = 17;
    #1 {edge} = 1;
  end
endmodule
"#);
                    let sim = celox::Simulation::from_sv_sources(
                        vec![(source.as_str(), Path::new("folded.sv"))],
                        "Top",
                    )
                    .$backend();
                    if overlaps {
                        let error = sim.err().expect("a term of the event also occurs in the body");
                        assert!(error.to_string().contains("whose clock it infers"), "{event}, {condition}: {error}");
                    } else {
                        let mut sim = sim.unwrap();
                        sim.run_until(4).unwrap();
                        assert_eq!(value(&mut sim, "q"), 11);
                    }
                }
            }

            #[test]
            fn history_does_not_allow_effectful_event_indices() {
                for index in ["next_index()", "pick(next_index()) +: 2"] {
                    let source = format!(r#"{HEADER}
  bit [3:0] clocks;
  int calls;
  function automatic bit next_index(); calls++; return calls[0]; endfunction
  function automatic bit pick(bit i); return i; endfunction
  always @(posedge clocks[{index}] or posedge en)
    if (en) p1 <= 0; else p1 <= $past(a);
endmodule
"#);
                    let error = celox::Simulation::from_sv_sources(
                        vec![(source.as_str(), Path::new("past.sv"))],
                        "Top",
                    )
                    .$backend()
                    .err()
                    .expect("an impure event expression");
                    assert!(
                        error.to_string().contains("impure call `next_index` in an event expression"),
                        "{index}: {error}"
                    );
                }
            }

            /// Without one clock to infer, the functions are rejected.
            #[test]
            fn a_clock_must_be_inferable() {
                for item in [
                    "union packed { bit clk; bit data; } u;
                     always @(posedge u.clk) begin
                       assert (u.clk);
                       if (u.data) p1 = $past(a);
                     end",
                    "initial #1 p1 = $past(a);",
                    "always_comb p1 = $past(a);",
                    "always @(posedge $root.Top.clk) begin
                       assert (clk);
                       if (clk) p1 = $past(a);
                     end",
                    "always_ff @(posedge clk) begin
                       assert (clk) else p2 <= 1;
                       if ($root.Top.clk) p1 <= $past(a);
                     end",
                    "if (1) begin : gen
                       bit clk;
                       always_ff @(posedge clk) begin
                         assert (clk) else p2 <= 1;
                         if (Top.gen.clk) p1 <= $past(a);
                       end
                     end",
                    "if (1) begin : gen
                       bit clk;
                       always @(posedge $root.Top.gen.clk) begin
                         assert (clk);
                         if (clk) p1 = $past(a);
                       end
                     end",
                    "for (genvar i = 1; i < 2; i++) begin : lane
                       bit clk;
                       always @(posedge clk) begin
                         assert (clk);
                         if (Top.lane[i].clk) p1 = $past(a);
                       end
                     end",
                    "always @(posedge clk or posedge en) p1 <= $past(a);",
                    "always @(posedge clk or posedge en) begin assert(clk) else p2 <= 1; p1 <= $past(a); end",
                    "always_ff @(posedge clk or posedge en) begin if (en || clk) p1 <= $past(a); assert(clk) else p2 <= 1; end",
                    "function automatic bit read_clk(); return clk; endfunction
                     always_ff @(posedge clk or posedge en) begin
                       if (en) p1 <= 0; else p1 <= $past(a) ^ read_clk();
                       assert (1);
                     end",
                    "function automatic bit read_clk(); return clk; endfunction
                     function automatic bit nested(); return read_clk(); endfunction
                     always @(posedge clk or posedge en) begin
                       if (en) p1 <= 0; else p1 <= $past(a) ^ nested();
                       assert (nested());
                     end",
                    "function automatic bit clear_b(); b = 0; return 0; endfunction
                     always @(posedge b or posedge en) begin
                       if (en) p1 <= 0; else p1 <= $past(a) ^ clear_b();
                       assert (b) else p2 <= 1;
                     end",
                    "function automatic bit pin(input bit v = clk); return v; endfunction
                     always_ff @(posedge clk or posedge en) begin
                       if (en) p1 <= 0; else p1 <= $past(a) ^ pin();
                       assert (pin(1));
                     end",
                    "union packed { bit [0:1] flags; bit [2:1] data; } u;
                     always @(posedge u.flags[1]) begin
                       assert (u.flags[1]);
                       if (u.data[1]) p1 = $past(a);
                     end",
                    "bit [7:0] v;
                     always @(posedge v[3]) begin
                       assert (v[3]);
                       if (v[4:2] != 0) p1 = $past(a);
                     end",
                    "bit [3:0] clocks; int index;
                     always @(posedge clocks[index] or posedge en)
                       if (en) p1 = 0; else if (index == 0) p1 = $past(a);",
                    "always @(posedge clk) begin #1; p1 = $past(a); end",
                    "always @(posedge en) begin en <= 0; p1 <= $past(a); end",
                    "always @(posedge clk) begin assert(clk); if (clk) p1 = $past(a); end",
                    "always @(posedge (clk & en)) begin if (en) p1 = $past(a); end",
                ] {
                    let source = format!("{HEADER}  {item}\nendmodule");
                    let error = celox::Simulation::from_sv_sources(
                        vec![(source.as_str(), Path::new("past.sv"))],
                        "Top",
                    )
                    .$backend()
                    .err()
                    .expect("rejected");
                    let text = error.to_string();
                    assert!(
                        text.contains("whose clock it infers")
                            || text.contains("$sampled in combinational logic"),
                        "{item}: {text}"
                    );
                }
            }
        }
    };
}

past!(interpreter, build_interpreter);
#[cfg(feature = "cranelift")]
past!(cranelift, build_cranelift);
#[cfg(target_arch = "x86_64")]
past!(native, build_native);
#[cfg(feature = "wasm-runtime")]
past!(wasm, build_wasm);

/// The sampled copies a `$past` design makes at every timestamp must not
/// disable the partitioned settle: before this was fixed, copying a sampled
/// value took a raw mutable view of the state, which forced every settle
/// partition to run on every settle for the rest of the run.
#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn sampled_copies_do_not_disable_partitioned_settle() {
    let mut chain = String::from("  logic [7:0] c1;\n  assign c1 = a + 8'd1;\n");
    for index in 2..=32 {
        chain.push_str(&format!(
            "  logic [7:0] c{index};\n  assign c{index} = c{} + 8'd1;\n",
            index - 1
        ));
    }
    let source = format!(
        "`timescale 1ns/1ns\nmodule Top;\n  bit clk; bit [7:0] a, p;\n{chain}  \
         always #1 clk = ~clk;\n  \
         always @(posedge clk) p <= $past(a);\n  \
         initial begin #2 a = 1; #2 a = 2; #2 a = 3; #2 a = 4; end\nendmodule"
    );
    let mut sim = celox::Simulation::from_sv_sources(
        vec![(source.as_str(), Path::new("past_settle.sv"))],
        "Top",
    )
    .settle_partition(celox::SettlePartition::Always)
    .settle_profile(true)
    .build_native()
    .unwrap();
    sim.run_until(9).unwrap();
    let p = sim.signal("p");
    assert_eq!(sim.get(p), 3u32.into());
    let profile = sim.settle_profile().expect("built with a settle profile");
    assert!(profile.settles > 0, "{profile:?}");
    assert!(profile.runs.len() > 1, "{profile:?}");
    assert!(
        profile.runs.iter().any(|&runs| runs < profile.settles),
        "every partition ran on every settle: {profile:?}"
    );
}

#[test]
fn continuous_value_changes_compare_four_state_samples() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        bit clk;
        logic d;
        logic [2:0] data = 3'b10x;
        wire [3:0] flags;
        assign flags = {$rose(d, @(posedge clk)), $fell(d, @(posedge clk)),
                        $stable(data, @(posedge clk)), $changed(data, @(posedge clk))};
        always #1 clk = ~clk;
        initial begin #2 d = 1; data = 3'b10z; #2 d = 'x; #2 d = 0; end
      endmodule"#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("changes.sv"))], "Top")
            .four_state(true)
            .build()
            .unwrap();
    let flags = sim.signal("flags");
    for (time, value) in [(1, 0b0010u8), (3, 0b1001), (5, 0b0010), (7, 0b0110)] {
        sim.run_until(time).unwrap();
        assert_eq!(sim.get(flags), value.into(), "time {time}");
    }
}

#[test]
fn invalid_explicit_sample_clocks_stay_rejected() {
    for body in [
        "wire x = $rose(d, clk);",
        "wire x = $rose(d, @(posedge clk), d);",
        "wire x = $fell(d, @(*));",
        "wire x = $stable(d, @(posedge missing));",
        "always @(posedge clk) q <= $changed(d, @(negedge clk));",
    ] {
        let source = format!("module Top(input bit clk, d, output bit q); {body} endmodule");
        assert!(
            celox::Simulation::from_sv_sources(
                vec![(source.as_str(), Path::new("changes.sv"))],
                "Top"
            )
            .build()
            .is_err(),
            "{source}"
        );
    }
}

/// A `Simulator` tick is a tick of the clock.
#[test]
fn simulator_ticks_are_clock_ticks() {
    let source = "module Top(input bit clk, input bit [7:0] a, output bit [7:0] p);\n  \
                  always_ff @(posedge clk) p <= $past(a);\n\
                  endmodule";
    let mut sim = celox::Simulator::from_sv_sources(vec![(source, Path::new("past.sv"))], "Top")
        .build()
        .unwrap();
    let (a, p, clk) = (sim.signal("a"), sim.signal("p"), sim.event("clk"));
    for value in 1..=3u8 {
        sim.modify(|io| io.set(a, value)).unwrap();
        sim.tick(clk).unwrap();
    }
    assert_eq!(sim.get_as::<u8>(p), 2);
}

/// Before the first tick, a past value is the declared value.
#[test]
fn a_first_simulator_tick_sees_the_declared_value() {
    let source = "module Top(input bit clk, output bit r);\n  \
                  bit d = 1;\n  \
                  always_ff @(posedge clk) begin r <= $past(d); d <= 0; end\n\
                  endmodule";
    let mut sim = celox::Simulator::from_sv_sources(vec![(source, Path::new("past.sv"))], "Top")
        .build()
        .unwrap();
    let (r, clk) = (sim.signal("r"), sim.event("clk"));
    sim.tick(clk).unwrap();
    assert_eq!(sim.get_as::<u8>(r), 1);
    sim.tick(clk).unwrap();
    assert_eq!(sim.get_as::<u8>(r), 1);
    sim.tick(clk).unwrap();
    assert_eq!(sim.get_as::<u8>(r), 0);
}

/// A nested `$past` would need a history of its own.
#[test]
fn nested_past_calls_are_rejected() {
    let source = "module Top(input bit clk, input bit a, output bit r);\n  \
                  always_ff @(posedge clk) r <= $past($past(a));\n\
                  endmodule";
    let error = celox::Simulator::from_sv_sources(vec![(source, Path::new("past.sv"))], "Top")
        .build()
        .unwrap_err();
    assert!(
        error.to_string().contains("calls a sampled value function"),
        "{error}"
    );
}

/// Operands whose value a history of their variables cannot hold are
/// rejected; so is a call in
/// a subroutine that needs more history than its caller declared.
#[test]
fn operands_histories_cannot_hold_are_rejected() {
    for (body, message) in [
        (
            "always_ff @(posedge clk) t <= $past($time);",
            "calls a function",
        ),
        (
            "function bit f(); return a; endfunction\n  always_ff @(posedge clk) r <= $past(f());",
            "calls a function",
        ),
        (
            "function automatic bit gated(bit enable); return $past(a, 1, enable); endfunction\n  \
             always_ff @(posedge clk) r <= gated(1'b1);",
            "gate that reads the subroutine's arguments",
        ),
        (
            "function bit [7:0] previous(); return $past(a); endfunction\n  \
             always_ff @(posedge clk) r <= $past(previous());",
            "calls a function",
        ),
    ] {
        let source = format!(
            "module Top(input bit clk, input bit a, output bit r, output bit s, output time t);\n  {body}\nendmodule"
        );
        let Err(error) =
            celox::Simulator::from_sv_sources(vec![(source.as_str(), Path::new("past.sv"))], "Top")
                .build()
        else {
            panic!("{body} builds");
        };
        assert!(error.to_string().contains(message), "{body}: {error}");
    }
}

/// Real-valued arrays need elementwise floating-point operations.
#[test]
fn histories_of_unpacked_real_arrays_are_rejected() {
    let source = "module Top(input bit clk, output bit [2:0] r);\n  \
                  real mem [0:3];\n  \
                  always_ff @(posedge clk) r <= $stable(mem);\n\
                  endmodule";
    let error = celox::Simulator::from_sv_sources(vec![(source, Path::new("past.sv"))], "Top")
        .build()
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("history of an unpacked real array"),
        "{error}"
    );
}
