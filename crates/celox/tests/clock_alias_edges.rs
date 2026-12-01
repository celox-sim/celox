//! An aliased clock or reset keeps the edge its event control names.
//!
//! `assign g = clk;` makes `g` and `clk` one clock domain, so the domain that
//! the scheduler drives is the port. The domain must still be the
//! edge-triggered domain the `always_ff` control names: a buffered clock is
//! not a double-edge clock, and releasing an asynchronous reset is not a
//! clock edge.

use celox::Simulation;

fn simulation(source: &'static str) -> Simulation {
    Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("clock_alias.sv"))],
        "Top",
    )
    .build()
    .unwrap_or_else(|error| panic!("{error:?}"))
}

/// A register on a buffered clock counts rising edges only, while the clock
/// also has falling edges. Icarus and Verilator both count 4 here.
#[test]
fn a_buffered_clock_counts_rising_edges_only() {
    let mut sim = simulation(
        "module Top(input logic clk, output logic [31:0] cnt);
           logic g1;
           assign g1 = clk;
           logic [31:0] r;
           always_ff @(posedge g1) r <= r + 1;
           assign cnt = r;
         endmodule",
    );
    sim.add_clock("clk", 10, 3); // rising 3, 13, 23, 33; falling 8, 18, 28
    let cnt = sim.signal("cnt");
    sim.run_until(35).unwrap();
    assert_eq!(sim.get(cnt), 4u8.into());
}

/// The same buffered clock with a `negedge` register counts falling edges
/// only: Icarus and Verilator both count 3 here.
#[test]
fn a_buffered_clock_counts_falling_edges_only() {
    let mut sim = simulation(
        "module Top(input logic clk, output logic [31:0] cnt);
           logic g1;
           assign g1 = clk;
           logic [31:0] r;
           always_ff @(negedge g1) r <= r + 1;
           assign cnt = r;
         endmodule",
    );
    sim.add_clock("clk", 10, 3); // rising 3, 13, 23, 33; falling 8, 18, 28
    let cnt = sim.signal("cnt");
    sim.run_until(35).unwrap();
    assert_eq!(sim.get(cnt), 3u8.into());
}

/// An asynchronous reset routed through a buffer keeps its level sensitivity:
/// asserting it acts between clock edges, and releasing it must not run the
/// register's clocked body.
#[test]
fn an_aliased_async_reset_does_not_clock_on_release() {
    let mut sim = simulation(
        "module Top(input logic clk, input logic rst_p, output logic [31:0] q);
           logic rn;
           assign rn = rst_p;
           logic [31:0] r;
           always_ff @(posedge clk or negedge rn) if (!rn) r <= 0; else r <= r + 1;
           assign q = r;
         endmodule",
    );
    sim.add_clock("clk", 10, 5); // rising 5, 15, 25, 35, 45
    sim.schedule("rst_p", 0, 1).unwrap(); // released: not an edge either
    sim.schedule("rst_p", 17, 0).unwrap(); // asserted between edges
    sim.schedule("rst_p", 22, 1).unwrap(); // released between edges
    let q = sim.signal("q");

    sim.run_until(20).unwrap();
    assert_eq!(sim.get(q), 0u8.into(), "t=15 counts, t=17 clears");
    sim.run_until(22).unwrap();
    assert_eq!(sim.get(q), 0u8.into(), "releasing the reset is not a clock");
    sim.run_until(45).unwrap();
    assert_eq!(sim.get(q), 3u8.into(), "rising edges at 25, 35 and 45");
}

#[test]
fn generated_clock_instances_keep_their_own_edge_kind() {
    let mut sim = simulation(
        r#"
module Generator(input logic clk, output logic g);
    initial g = 0;
    always_ff @(posedge clk) g <= ~g;
endmodule
module Top(input logic cp, cn, output logic [7:0] p, n);
    logic gp, gn;
    Generator up(.clk(cp), .g(gp));
    Generator un(.clk(cn), .g(gn));
    initial begin p = 0; n = 0; end
    always_ff @(posedge gp) p <= p + 1;
    always_ff @(negedge gn) n <= n + 1;
endmodule
"#,
    );
    sim.add_clock("cp", 10, 0);
    sim.add_clock("cn", 10, 5);
    sim.run_until(25).unwrap();
    assert_eq!(sim.get(sim.signal("p")), 2u8.into());
    assert_eq!(sim.get(sim.signal("n")), 1u8.into());
}

/// rtlmeter C906's PLIC shape: a clock cell's output lands in one bit of a
/// vector, the bit is replicated over a slice of another vector, and each
/// instance takes its clock from one bit of that. Every instance clock is a
/// copy of the cell's output, so all of them share the root clock's domain.
const REPLICATED_CLOCKS: &str = "
    module clk_cell(input logic clk_in, output logic clk_out);
      assign clk_out = clk_in;
    endmodule
    module kid(input logic kid_clk, input logic kid_nclk, output logic [7:0] up, output logic [7:0] down);
      always_ff @(posedge kid_clk) up <= up + 1;
      always_ff @(negedge kid_nclk) down <= down + 1;
    endmodule
    module Top(input logic clk, output logic [31:0] ups, output logic [31:0] downs);
      logic [1:0] group_clk;
      logic [7:0] kid_clk;
      for (genvar g = 0; g < 2; g++) begin : groups
        clk_cell x_cell(.clk_in(clk), .clk_out(group_clk[g]));
        assign kid_clk[g*4+:4] = {4{group_clk[g]}};
      end
      logic [7:0] up [8];
      logic [7:0] down [8];
      for (genvar i = 0; i < 8; i++) begin : kids
        kid x_kid(.kid_clk(kid_clk[i]), .kid_nclk(kid_clk[i]), .up(up[i]), .down(down[i]));
      end
      always_comb begin
        ups = 0;
        downs = 0;
        for (int i = 0; i < 8; i++) begin
          ups = ups + up[i];
          downs = downs + down[i];
        end
      end
    endmodule";

#[test]
fn replicated_bits_of_a_cell_clock_share_its_domain() {
    let result = celox::Simulator::from_sv_sources(
        vec![(REPLICATED_CLOCKS, std::path::Path::new("replicated.sv"))],
        "Top",
    )
    .trace_post_optimized_sir()
    .build_with_trace();
    result.res.unwrap_or_else(|error| panic!("{error:?}"));
    let program = result.trace.post_optimized_sir.unwrap();
    // The root clock's event shared by every rising-edge copy, and one
    // event shared by the copies sensed at the falling edge: they stay
    // apart from the rising domain but are one signal and edge. Without the
    // wiring, every kid clock is an event.
    assert_eq!(
        program
            .sir
            .updates
            .groups(celox_sir::UpdateEntry::Transition)
            .count(),
        1 + 1
    );

    let mut sim = Simulation::from_sv_sources(
        vec![(REPLICATED_CLOCKS, std::path::Path::new("replicated.sv"))],
        "Top",
    )
    .build()
    .unwrap_or_else(|error| panic!("{error:?}"));
    sim.add_clock("clk", 10, 3); // rising 3, 13, 23, 33; falling 8, 18, 28
    let (ups, downs) = (sim.signal("ups"), sim.signal("downs"));
    sim.run_until(35).unwrap();
    assert_eq!(sim.get(ups), (8u32 * 4).into());
    assert_eq!(sim.get(downs), (8u32 * 3).into());
}

/// A `bit` clock of the top module used only by a child instance is the
/// child's clock domain: the two-state conversion on the port connection
/// is still a whole-variable copy, so the host clock on the top port runs
/// the child's flip-flops (issue #4772).
#[test]
fn a_bit_clock_used_only_in_a_child_instance_is_clocked() {
    let mut sim = simulation(
        "module Child(input bit clk, output bit [3:0] q);
           always_ff @(posedge clk) q <= q + 4'd1;
         endmodule
         module Top(input bit clk, output bit [3:0] q);
           Child u(.clk(clk), .q(q));
         endmodule",
    );
    sim.add_clock("clk", 10, 5); // rising 5, 15, 25, 35
    let q = sim.signal("q");
    sim.run_until(42).unwrap();
    assert_eq!(sim.get(q), 4u8.into());
}

/// The same through a waiting process in the child, and with a four-state
/// top port feeding the two-state child port.
#[test]
fn a_bit_clock_used_only_in_a_child_instance_wakes_its_waits() {
    for top_type in ["bit", "logic"] {
        let source = format!(
            "module Child(input bit clk, output bit [3:0] q, output int n);
               always_ff @(posedge clk) q <= q + 4'd1;
               initial forever begin @(posedge clk); n++; end
             endmodule
             module Top(input {top_type} clk, output bit [3:0] q, output int n);
               Child u(.clk(clk), .q(q), .n(n));
             endmodule"
        );
        let mut sim = simulation(Box::leak(source.into_boxed_str()));
        sim.add_clock("clk", 10, 5);
        let (q, n) = (sim.signal("q"), sim.signal("n"));
        sim.run_until(42).unwrap();
        assert_eq!(sim.get(q), 4u8.into(), "{top_type} top port");
        assert_eq!(sim.get(n), 4u32.into(), "{top_type} top port");
    }
}

/// A process that reads a vector before it writes it sees the vector's old
/// value: `g` takes the level `clk` had before the edge, so it is not a
/// copy of `clk` and its rising edges are `clk`'s falling ones.
const PREVIOUS_VALUE_CLOCK: &str = "
    module Top(input logic clk, output logic [31:0] cnt);
      logic g;
      logic [1:0] v;
      always_comb begin
        g = v[0];
        v = {2{clk}};
      end
      logic [31:0] r;
      always_ff @(posedge g) r <= r + 1;
      assign cnt = r;
    endmodule";

#[test]
fn a_bit_read_before_its_write_is_not_a_copy() {
    let result = celox::Simulator::from_sv_sources(
        vec![(PREVIOUS_VALUE_CLOCK, std::path::Path::new("previous.sv"))],
        "Top",
    )
    .trace_post_optimized_sir()
    .build_with_trace();
    result.res.unwrap_or_else(|error| panic!("{error:?}"));
    let program = result.trace.post_optimized_sir.unwrap();
    let g = program.get_addr(&[], &["g"]).unwrap();
    assert!(
        program
            .sir
            .updates
            .at(&g, celox_sir::UpdateEntry::Transition)
            .is_some(),
        "`g` is a clock of its own"
    );
}

/// A `bit` copy of a four-state `logic` clock keeps its own domain: the
/// source's 0-to-x transition is a posedge of the source (IEEE 1800-2023
/// Table 9-2) that the two-state copy, which maps x to 0, does not have.
/// The copy rises only on x-to-1 and 0-to-1, so the child's register
/// counts 2, not the source domain's 3.
#[test]
fn a_four_state_logic_clock_converted_to_bit_keeps_its_own_domain() {
    let mut sim = Simulation::from_sv_sources(
        vec![(
            "`timescale 1ns/1ns
module Child(input bit clk, output logic [3:0] q_o);
    bit [3:0] q = 0;
    always_ff @(posedge clk) q <= q + 4'd1;
    assign q_o = q;
endmodule
module Top(output logic [3:0] q_o);
    logic src = 0;
    Child u(.clk(src), .q_o(q_o));
    initial begin #5 src = 1'bx; #5 src = 1; #5 src = 0; #5 src = 1; end
endmodule",
            std::path::Path::new("four_state_copy.sv"),
        )],
        "Top",
    )
    .four_state(true)
    .build()
    .unwrap();
    sim.run_until(30).unwrap();
    assert_eq!(sim.get(sim.signal("q_o")), 2u8.into());
}
