use std::path::Path;

use celox::{BigUint, LogicLevel, SimBackend, Simulator};

fn assert_four_state<B: SimBackend>(sim: &Simulator<B>, name: &str, expected: LogicLevel) {
    let sig = sim.signal_layout(sim.signal(name));
    let (val, mask) = sim.backend_ref().get_four_state(sig);
    let (exp_val, exp_mask) = match expected {
        LogicLevel::Zero => (0u8, 0u8),
        LogicLevel::One => (1u8, 0u8),
        LogicLevel::X => (1u8, 1u8),
        LogicLevel::Z => (0u8, 1u8),
    };
    assert_eq!(
        (val, mask),
        (BigUint::from(exp_val), BigUint::from(exp_mask)),
        "unexpected four-state level on `{name}`"
    );
}

fn check_async_reset_xz_preserves_level_and_runs_data_arm<B: SimBackend>(mut sim: Simulator<B>) {
    let clk_a = sim.event("clk_a");
    let clk_b = sim.event("clk_b");
    let rst_n = sim.event("rst_n");
    let d_a = sim.signal("d_a");
    let d_b = sim.signal("d_b");
    let q_a = sim.signal("q_a");
    let q_b = sim.signal("q_b");

    // Start with reset asserted (0) and clocks low.
    sim.set(d_a, 0x11u8);
    sim.set(d_b, 0x22u8);
    sim.drive_events(&[
        (clk_a, LogicLevel::Zero),
        (clk_b, LogicLevel::Zero),
        (rst_n, LogicLevel::Zero),
    ])
    .unwrap();
    assert_eq!(sim.get(q_a), 0xAAu8.into());
    assert_eq!(sim.get(q_b), 0x55u8.into());

    // Release reset (0 -> 1): inactive edge for active-low reset.
    sim.drive_event(rst_n, LogicLevel::One).unwrap();
    assert_eq!(sim.get(q_a), 0xAAu8.into());
    assert_eq!(sim.get(q_b), 0x55u8.into());
    assert_four_state(&sim, "rst_n", LogicLevel::One);

    // Transition 1 -> X is a negedge under IEEE 1800-2023 Table 9-2.
    // Both clock domains sensitive to rst_n must run their data arm while
    // rst_n stays X.
    sim.set(d_a, 0x12u8);
    sim.set(d_b, 0x34u8);
    sim.drive_event(rst_n, LogicLevel::X).unwrap();
    assert_four_state(&sim, "rst_n", LogicLevel::X);
    assert_eq!(sim.get(q_a), 0x12u8.into());
    assert_eq!(sim.get(q_b), 0x34u8.into());

    // X -> Z produces no edge (Table 9-2), but updates the stored level to Z.
    sim.set(d_a, 0x99u8);
    sim.set(d_b, 0x88u8);
    sim.drive_event(rst_n, LogicLevel::Z).unwrap();
    assert_four_state(&sim, "rst_n", LogicLevel::Z);
    assert_eq!(sim.get(q_a), 0x12u8.into());
    assert_eq!(sim.get(q_b), 0x34u8.into());

    // Z -> 0 is a negedge with reset asserted.
    sim.drive_event(rst_n, LogicLevel::Zero).unwrap();
    assert_four_state(&sim, "rst_n", LogicLevel::Zero);
    assert_eq!(sim.get(q_a), 0xAAu8.into());
    assert_eq!(sim.get(q_b), 0x55u8.into());

    // Release to 1, then 1 -> Z runs the data arm and keeps Z.
    sim.drive_event(rst_n, LogicLevel::One).unwrap();
    sim.set(d_a, 0x42u8);
    sim.set(d_b, 0x24u8);
    sim.drive_event(rst_n, LogicLevel::Z).unwrap();
    assert_four_state(&sim, "rst_n", LogicLevel::Z);
    assert_eq!(sim.get(q_a), 0x42u8.into());
    assert_eq!(sim.get(q_b), 0x24u8.into());
}

#[test]
fn async_reset_xz_edges_preserve_level_across_domains() {
    let source = r#"
module Top(
    input  logic       clk_a,
    input  logic       clk_b,
    input  logic       rst_n,
    input  logic [7:0] d_a,
    input  logic [7:0] d_b,
    output logic [7:0] q_a,
    output logic [7:0] q_b
);
    always_ff @(posedge clk_a or negedge rst_n) begin
        if (!rst_n) q_a <= 8'hAA;
        else        q_a <= d_a;
    end
    always_ff @(posedge clk_b or negedge rst_n) begin
        if (!rst_n) q_b <= 8'h55;
        else        q_b <= d_b;
    end
endmodule
"#;
    let interp = Simulator::from_sv_sources(vec![(source, Path::new("top.sv"))], "Top")
        .four_state(true)
        .build_interpreter()
        .unwrap();
    check_async_reset_xz_preserves_level_and_runs_data_arm(interp);

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let native = Simulator::from_sv_sources(vec![(source, Path::new("top.sv"))], "Top")
            .four_state(true)
            .build_native()
            .unwrap();
        check_async_reset_xz_preserves_level_and_runs_data_arm(native);
    }
}

fn check_split_drive_events_from_preserves_xz_and_coincident_clocks<B: SimBackend>(
    mut sim: Simulator<B>,
) {
    let clk = sim.event("clk");
    let rst = sim.event("rst");
    let clk_sig = sim.signal("clk");
    let rst_sig = sim.signal("rst");
    let d = sim.signal("d");
    let q = sim.signal("q");

    // Initialize known low levels and reset state.
    sim.set(d, 0x05u8);
    sim.drive_events(&[(clk, LogicLevel::Zero), (rst, LogicLevel::One)])
        .unwrap();
    assert_eq!(sim.get(q), 0xFFu8.into());
    sim.drive_event(rst, LogicLevel::Zero).unwrap();
    assert_eq!(sim.get(q), 0xFFu8.into());

    // Split settle/commit loop: host writes the new four-state levels and
    // calls eval_comb() BEFORE committing the coincident edges.
    sim.set(d, 0x3Au8);
    sim.set_four_state(clk_sig, 1u8.into(), 0u8.into()); // 0 -> 1
    sim.set_four_state(rst_sig, 1u8.into(), 1u8.into()); // 0 -> X (active-high posedge)
    sim.eval_comb().unwrap();
    // Pre-edge combinational observation sees new rst = X while q is still 0xFF.
    assert_four_state(&sim, "comb_rst", LogicLevel::X);
    assert_eq!(sim.get(q), 0xFFu8.into());

    // Commit explicit from -> to transitions without re-arming manually.
    sim.drive_events_from(&[
        (clk, LogicLevel::Zero, LogicLevel::One),
        (rst, LogicLevel::Zero, LogicLevel::X),
    ])
    .unwrap();
    assert_four_state(&sim, "clk", LogicLevel::One);
    assert_four_state(&sim, "rst", LogicLevel::X);
    assert_four_state(&sim, "comb_rst", LogicLevel::X);
    assert_eq!(sim.get(q), 0x3Au8.into());
}

#[test]
fn drive_events_from_supports_split_settle_commit_with_four_state_edges() {
    let source = r#"
module Top(
    input  logic       clk,
    input  logic       rst,
    input  logic [7:0] d,
    output logic [7:0] q,
    output logic       comb_rst
);
    assign comb_rst = rst;
    always_ff @(posedge clk or posedge rst) begin
        if (rst) q <= 8'hFF;
        else     q <= d;
    end
endmodule
"#;
    let interp = Simulator::from_sv_sources(vec![(source, Path::new("split.sv"))], "Top")
        .four_state(true)
        .build_interpreter()
        .unwrap();
    check_split_drive_events_from_preserves_xz_and_coincident_clocks(interp);

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let native = Simulator::from_sv_sources(vec![(source, Path::new("split.sv"))], "Top")
            .four_state(true)
            .build_native()
            .unwrap();
        check_split_drive_events_from_preserves_xz_and_coincident_clocks(native);
    }
}

fn check_gated_clock_four_state_transition<B: SimBackend>(mut sim: Simulator<B>) {
    let clk = sim.event("clk");
    let en = sim.signal("en");
    let d = sim.signal("d");
    let q = sim.signal("q");
    let direct = sim.signal("direct");

    // Start with clk = 0, en = 1, d = 0x10; clock once to establish q = 0x10.
    sim.set(en, 1u8);
    sim.set(d, 0x10u8);
    sim.drive_event(clk, LogicLevel::Zero).unwrap();
    sim.drive_event(clk, LogicLevel::One).unwrap();
    assert_eq!(sim.get(q), 0x10u8.into());
    assert_eq!(sim.get(direct), 0x10u8.into());

    // Lower clk to 0, change d, then drive clk 0 -> X while en = 1:
    // both `clk` and gated clock `clk & en` move 0 -> X (posedge), clocking
    // both FFs and leaving clk = X.
    sim.drive_event(clk, LogicLevel::Zero).unwrap();
    sim.set(d, 0x77u8);
    sim.drive_event(clk, LogicLevel::X).unwrap();
    assert_four_state(&sim, "clk", LogicLevel::X);
    assert_eq!(sim.get(q), 0x77u8.into());
    assert_eq!(sim.get(direct), 0x77u8.into());

    // X -> Z on clk produces no edge on either clock.
    sim.set(d, 0xEEu8);
    sim.drive_event(clk, LogicLevel::Z).unwrap();
    assert_four_state(&sim, "clk", LogicLevel::Z);
    assert_eq!(sim.get(q), 0x77u8.into());
    assert_eq!(sim.get(direct), 0x77u8.into());

    // With en = 0, 0 -> X on clk clocks `direct` but NOT `q`.
    sim.drive_event(clk, LogicLevel::Zero).unwrap();
    sim.set(en, 0u8);
    sim.set(d, 0x33u8);
    sim.drive_event(clk, LogicLevel::X).unwrap();
    assert_four_state(&sim, "clk", LogicLevel::X);
    assert_eq!(sim.get(direct), 0x33u8.into());
    assert_eq!(sim.get(q), 0x77u8.into());
}

#[test]
fn gated_clock_propagates_four_state_lever_transitions() {
    let source = r#"
module Top(
    input  logic       clk,
    input  logic       en,
    input  logic [7:0] d,
    output logic [7:0] q,
    output logic [7:0] direct
);
    wire gclk = clk & en;
    always_ff @(posedge clk) begin
        direct <= d;
    end
    always_ff @(posedge gclk) begin
        q <= d;
    end
endmodule
"#;
    let interp = Simulator::from_sv_sources(vec![(source, Path::new("gated.sv"))], "Top")
        .four_state(true)
        .build_interpreter()
        .unwrap();
    check_gated_clock_four_state_transition(interp);

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let native = Simulator::from_sv_sources(vec![(source, Path::new("gated.sv"))], "Top")
            .four_state(true)
            .build_native()
            .unwrap();
        check_gated_clock_four_state_transition(native);
    }
}
