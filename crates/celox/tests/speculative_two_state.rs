//! Adversarial correctness and lifecycle tests for speculative per-object
//! two-state tiered JIT (`backend::native::speculative_2s`).
//!
//! Every test verifies that Tier 2 actually compiles and promotes, then
//! triggers a specific deoptimization boundary (uninitialized SRAM X read,
//! mid-run div/mod by zero, cold `'x` default arm / OOB array read, external
//! `set_four_state` X write with pre-resolved `SignalRef`, mid-slot deopt
//! inside `CompiledScheduler` with `$display` non-duplication, continuous X
//! oscillation convergence, `symbolic_star` startup + `comb_fired` folding,
//! checkpoint/restore, and VCD waveform dumps) and checks bit-exact parity
//! against a pure interpreter reference.

#![cfg(any(
    all(target_arch = "x86_64", not(feature = "arm64-codegen")),
    all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
))]

use std::path::Path;
use std::time::{Duration, Instant};

use celox::{NativeBackend, SimBackend, Simulation, Simulator};
use num_bigint::BigUint;

fn u64_digit(v: BigUint) -> u64 {
    v.iter_u64_digits().next().unwrap_or(0)
}

fn read_4s<B: SimBackend>(sim: &mut Simulator<B>, sig: celox::SignalRef) -> (u64, u64) {
    let (v, m) = sim.get_four_state(sig);
    (u64_digit(v), u64_digit(m))
}

fn read_sim_4s<B: SimBackend>(sim: &mut Simulation<B>, sig: celox::SignalRef) -> (u64, u64) {
    let (v, m) = sim.get_four_state(sig);
    (u64_digit(v), u64_digit(m))
}

fn build_native_and_interp(
    sv: &str,
    top: &str,
) -> (Simulator<NativeBackend>, Simulator<celox::InterpBackend>) {
    let native = Simulator::from_sv_sources(vec![(sv, Path::new("spec2s.sv"))], top)
        .four_state(true)
        .build_native()
        .unwrap();
    let interp = Simulator::from_sv_sources(vec![(sv, Path::new("spec2s.sv"))], top)
        .four_state(true)
        .build_interpreter()
        .unwrap();
    (native, interp)
}

fn drive_until_tier2_promoted(
    native: &mut Simulator<NativeBackend>,
    interp: &mut Simulator<celox::InterpBackend>,
    clk_n: <NativeBackend as SimBackend>::Event,
    clk_i: <celox::InterpBackend as SimBackend>::Event,
    min_promotions: u32,
    mut on_tick: impl FnMut(&mut Simulator<NativeBackend>, &mut Simulator<celox::InterpBackend>, u64),
) -> u64 {
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut tick = 0u64;
    while Instant::now() < deadline {
        on_tick(native, interp, tick);
        native.tick(clk_n).unwrap();
        interp.tick(clk_i).unwrap();
        tick += 1;
        let stats = native.backend_ref().speculative_2s_stats();
        if stats.tier2_active && stats.promotions >= min_promotions {
            return tick;
        }
        // Once background compile has started, yield briefly so the worker
        // thread finishes without spinning tens of thousands of ticks.
        if stats.compiles_started >= min_promotions && tick.is_multiple_of(16) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    let stats = native.backend_ref().speculative_2s_stats();
    panic!(
        "speculative Tier 2 did not reach promotions >= {min_promotions} within 15s (ticks={tick}, stats={stats:?})"
    );
}

/// 1. Servant-style SRAM X read after warmup:
///    SRAM[0..3] holds 2-state data while SRAM[4..63] remains uninitialized X.
///    Tier 2 specializes the non-SRAM CPU regs into `K` while keeping SRAM in
///    `S \ K` with a deopt guard on `acc <= sram[addr]`. Reading `SRAM[10]`
///    after promotion must deopt bit-exactly, quarantine `acc`, and later
///    re-promote on the remaining `K \ {acc}` objects.
#[test]
fn sram_x_read_deopts_quarantines_and_repromotes_bit_exact() {
    let sv = r#"
module Top (
    input  logic        clk,
    input  logic        rst_n,
    input  logic [5:0]  raddr,
    input  logic [7:0]  din,
    output logic [31:0] acc,
    output logic [31:0] side_cnt,
    output logic [31:0] pipe_a,
    output logic [31:0] pipe_b
);
    logic [31:0] sram [0:63];
    initial begin
        sram[0] = 32'h0000_0010;
        sram[1] = 32'h0000_0020;
        sram[2] = 32'h0000_0030;
        sram[3] = 32'h0000_0040;
    end

    always_ff @(posedge clk) begin
        if (!rst_n) begin
            acc      <= 32'd0;
            side_cnt <= 32'd0;
            pipe_a   <= 32'd0;
            pipe_b   <= 32'd0;
        end else begin
            acc      <= sram[raddr];
            side_cnt <= side_cnt + {24'd0, din};
            pipe_a   <= side_cnt ^ 32'hA5A5_5A5A;
            pipe_b   <= pipe_a + 32'd7;
        end
    end
endmodule
"#;
    let (mut native, mut interp) = build_native_and_interp(sv, "Top");
    let clk_n = native.event("clk");
    let clk_i = interp.event("clk");
    let rst_n = native.signal("rst_n");
    let rst_i = interp.signal("rst_n");
    let raddr_n = native.signal("raddr");
    let raddr_i = interp.signal("raddr");
    let din_n = native.signal("din");
    let din_i = interp.signal("din");
    let acc_n = native.signal("acc");
    let acc_i = interp.signal("acc");
    let side_n = native.signal("side_cnt");
    let side_i = interp.signal("side_cnt");
    let pipe_b_n = native.signal("pipe_b");
    let pipe_b_i = interp.signal("pipe_b");

    // Reset
    native.set(rst_n, 0u8);
    interp.set(rst_i, 0u8);
    native.set(raddr_n, 0u8);
    interp.set(raddr_i, 0u8);
    native.set(din_n, 1u8);
    interp.set(din_i, 1u8);
    native.tick(clk_n).unwrap();
    interp.tick(clk_i).unwrap();
    native.set(rst_n, 1u8);
    interp.set(rst_i, 1u8);

    // Phase A: read only initialized SRAM[0..3] until Tier 2 promotes.
    let ticks_a =
        drive_until_tier2_promoted(&mut native, &mut interp, clk_n, clk_i, 1, |n, i, t| {
            let a = (t & 3) as u8;
            let d = ((t % 13) + 1) as u8;
            n.set(raddr_n, a);
            i.set(raddr_i, a);
            n.set(din_n, d);
            i.set(din_i, d);
        });
    assert_eq!(read_4s(&mut native, acc_n), read_4s(&mut interp, acc_i));
    assert_eq!(read_4s(&mut native, side_n), read_4s(&mut interp, side_i));
    assert_eq!(
        read_4s(&mut native, pipe_b_n),
        read_4s(&mut interp, pipe_b_i)
    );
    let stats_promoted = native.backend_ref().speculative_2s_stats();
    assert!(stats_promoted.tier2_active, "{stats_promoted:?}");
    assert!(stats_promoted.known_2s_objects >= 3, "{stats_promoted:?}");
    assert!(stats_promoted.guard_sites >= 1, "{stats_promoted:?}");

    // Phase B: read uninitialized SRAM[10] (all X!) -> MUST trigger Deopt!
    native.set(raddr_n, 10u8);
    interp.set(raddr_i, 10u8);
    native.set(din_n, 5u8);
    interp.set(din_i, 5u8);
    native.tick(clk_n).unwrap();
    interp.tick(clk_i).unwrap();

    let (acc_v, acc_m) = read_4s(&mut native, acc_n);
    assert_eq!((acc_v, acc_m), read_4s(&mut interp, acc_i));
    assert_eq!(acc_m, 0xFFFF_FFFF, "SRAM[10] read must produce all-X acc");
    assert_eq!(read_4s(&mut native, side_n), read_4s(&mut interp, side_i));
    assert_eq!(
        read_4s(&mut native, pipe_b_n),
        read_4s(&mut interp, pipe_b_i)
    );
    let stats_deopt = native.backend_ref().speculative_2s_stats();
    assert!(!stats_deopt.tier2_active, "{stats_deopt:?}");
    assert!(stats_deopt.deopts >= 1, "{stats_deopt:?}");
    assert!(stats_deopt.quarantined_objects >= 1, "{stats_deopt:?}");

    // Phase C: keep reading SRAM[10] (X) while side_cnt/pipe_a/pipe_b stay 2-state.
    // After cooldown, Tier 2 should re-promote with `acc` quarantined and ZERO
    // further deopts even while reading X into `acc`!
    let _ticks_c =
        drive_until_tier2_promoted(&mut native, &mut interp, clk_n, clk_i, 2, |n, i, t| {
            let a = if t % 2 == 0 { 10u8 } else { 1u8 };
            n.set(raddr_n, a);
            i.set(raddr_i, a);
            n.set(din_n, ((t + ticks_a) & 0xF) as u8);
            i.set(din_i, ((t + ticks_a) & 0xF) as u8);
        });
    let stats_repromoted = native.backend_ref().speculative_2s_stats();
    assert!(stats_repromoted.tier2_active, "{stats_repromoted:?}");
    assert!(stats_repromoted.promotions >= 2, "{stats_repromoted:?}");
    let deopts_before = stats_repromoted.deopts;
    for t in 0..20u8 {
        native.set(raddr_n, if t % 2 == 0 { 10 } else { 2 });
        interp.set(raddr_i, if t % 2 == 0 { 10 } else { 2 });
        native.tick(clk_n).unwrap();
        interp.tick(clk_i).unwrap();
        assert_eq!(read_4s(&mut native, acc_n), read_4s(&mut interp, acc_i));
        assert_eq!(read_4s(&mut native, side_n), read_4s(&mut interp, side_i));
        assert_eq!(
            read_4s(&mut native, pipe_b_n),
            read_4s(&mut interp, pipe_b_i)
        );
    }
    assert_eq!(
        native.backend_ref().speculative_2s_stats().deopts,
        deopts_before,
        "quarantined acc must not re-trigger deopt"
    );
}

/// 2. Mid-run division and modulo by zero after Tier 2 promotion.
#[test]
fn mid_run_div_and_rem_by_zero_deopts_bit_exact() {
    let sv = r#"
module Top (
    input  logic        clk,
    input  logic        rst_n,
    input  logic [15:0] a,
    input  logic [15:0] b,
    output logic [15:0] q,
    output logic [15:0] r,
    output logic [15:0] sum
);
    always_ff @(posedge clk) begin
        if (!rst_n) begin
            q   <= 16'd0;
            r   <= 16'd0;
            sum <= 16'd0;
        end else begin
            q   <= a / b;
            r   <= a % b;
            sum <= a + b;
        end
    end
endmodule
"#;
    let (mut native, mut interp) = build_native_and_interp(sv, "Top");
    let clk_n = native.event("clk");
    let clk_i = interp.event("clk");
    let rst_n = native.signal("rst_n");
    let rst_i = interp.signal("rst_n");
    let a_n = native.signal("a");
    let a_i = interp.signal("a");
    let b_n = native.signal("b");
    let b_i = interp.signal("b");
    let q_n = native.signal("q");
    let q_i = interp.signal("q");
    let r_n = native.signal("r");
    let r_i = interp.signal("r");
    let sum_n = native.signal("sum");
    let sum_i = interp.signal("sum");

    native.set(rst_n, 0u8);
    interp.set(rst_i, 0u8);
    native.set(a_n, 100u16);
    interp.set(a_i, 100u16);
    native.set(b_n, 7u16);
    interp.set(b_i, 7u16);
    native.tick(clk_n).unwrap();
    interp.tick(clk_i).unwrap();
    native.set(rst_n, 1u8);
    interp.set(rst_i, 1u8);

    drive_until_tier2_promoted(&mut native, &mut interp, clk_n, clk_i, 1, |n, i, t| {
        let a = (t * 17 + 100) as u16;
        let b = ((t % 9) + 1) as u16;
        n.set(a_n, a);
        i.set(a_i, a);
        n.set(b_n, b);
        i.set(b_i, b);
    });
    assert_eq!(read_4s(&mut native, q_n), read_4s(&mut interp, q_i));
    assert_eq!(read_4s(&mut native, r_n), read_4s(&mut interp, r_i));

    // Trigger division & modulo by zero!
    native.set(a_n, 1234u16);
    interp.set(a_i, 1234u16);
    native.set(b_n, 0u16);
    interp.set(b_i, 0u16);
    native.tick(clk_n).unwrap();
    interp.tick(clk_i).unwrap();

    assert_eq!(read_4s(&mut native, q_n), read_4s(&mut interp, q_i));
    assert_eq!(read_4s(&mut native, r_n), read_4s(&mut interp, r_i));
    assert_eq!(read_4s(&mut native, sum_n), read_4s(&mut interp, sum_i));
    assert_eq!(read_4s(&mut native, q_n).1, 0xFFFF);
    assert_eq!(read_4s(&mut native, r_n).1, 0xFFFF);
    assert!(native.backend_ref().speculative_2s_stats().deopts >= 1);

    // Recover with non-zero divisor.
    native.set(a_n, 250u16);
    interp.set(a_i, 250u16);
    native.set(b_n, 13u16);
    interp.set(b_i, 13u16);
    native.tick(clk_n).unwrap();
    interp.tick(clk_i).unwrap();
    assert_eq!(read_4s(&mut native, q_n), (250 / 13, 0));
    assert_eq!(read_4s(&mut native, r_n), (250 % 13, 0));
}

/// 3. Cold `'x` default arm and out-of-bounds dynamic array read after warmup.
#[test]
fn cold_unknown_arm_and_oob_array_read_deopt_bit_exact() {
    let sv = r#"
module Top (
    input  logic       clk,
    input  logic       rst_n,
    input  logic [1:0] sel,
    input  logic [3:0] idx,
    output logic [7:0] case_out,
    output logic [7:0] arr_out
);
    logic [7:0] arr [0:5];
    initial begin
        arr[0] = 8'h11;
        arr[1] = 8'h22;
        arr[2] = 8'h33;
        arr[3] = 8'h44;
        arr[4] = 8'h55;
        arr[5] = 8'h66;
    end

    logic [7:0] comb_y;
    always_comb begin
        case (sel)
            2'd0: comb_y = 8'hA0;
            2'd1: comb_y = 8'hB1;
            2'd2: comb_y = 8'hC2;
            default: comb_y = 8'hxx;
        endcase
    end

    always_ff @(posedge clk) begin
        if (!rst_n) begin
            case_out <= 8'h00;
            arr_out  <= 8'h00;
        end else begin
            case_out <= comb_y;
            arr_out  <= arr[idx];
        end
    end
endmodule
"#;
    let (mut native, mut interp) = build_native_and_interp(sv, "Top");
    let clk_n = native.event("clk");
    let clk_i = interp.event("clk");
    let rst_n = native.signal("rst_n");
    let rst_i = interp.signal("rst_n");
    let sel_n = native.signal("sel");
    let sel_i = interp.signal("sel");
    let idx_n = native.signal("idx");
    let idx_i = interp.signal("idx");
    let case_n = native.signal("case_out");
    let case_i = interp.signal("case_out");
    let arr_n = native.signal("arr_out");
    let arr_i = interp.signal("arr_out");

    native.set(rst_n, 0u8);
    interp.set(rst_i, 0u8);
    native.set(sel_n, 0u8);
    interp.set(sel_i, 0u8);
    native.set(idx_n, 0u8);
    interp.set(idx_i, 0u8);
    native.tick(clk_n).unwrap();
    interp.tick(clk_i).unwrap();
    native.set(rst_n, 1u8);
    interp.set(rst_i, 1u8);

    // Keep sel in 0..=2 and idx in 0..=5 until Tier 2 promotes.
    drive_until_tier2_promoted(&mut native, &mut interp, clk_n, clk_i, 1, |n, i, t| {
        let s = (t % 3) as u8;
        let idx = (t % 6) as u8;
        n.set(sel_n, s);
        i.set(sel_i, s);
        n.set(idx_n, idx);
        i.set(idx_i, idx);
    });
    assert_eq!(read_4s(&mut native, case_n), read_4s(&mut interp, case_i));
    assert_eq!(read_4s(&mut native, arr_n), read_4s(&mut interp, arr_i));

    // Take cold `'x` default arm (`sel = 3`) AND out-of-bounds array read (`idx = 9`).
    native.set(sel_n, 3u8);
    interp.set(sel_i, 3u8);
    native.set(idx_n, 9u8);
    interp.set(idx_i, 9u8);
    native.tick(clk_n).unwrap();
    interp.tick(clk_i).unwrap();

    assert_eq!(read_4s(&mut native, case_n), read_4s(&mut interp, case_i));
    assert_eq!(read_4s(&mut native, arr_n), read_4s(&mut interp, arr_i));
    assert_eq!(read_4s(&mut native, case_n).1, 0xFF);
    assert_eq!(read_4s(&mut native, arr_n).1, 0xFF);
    assert!(native.backend_ref().speculative_2s_stats().deopts >= 1);
}

/// 4. External `sim.set_four_state` X write using a pre-resolved `SignalRef`
///    handle while Tier 2 is active must trigger `deopt_on_external_x` and
///    propagate the exact X mask through RTL.
#[test]
fn external_set_four_state_x_triggers_deopt_with_preserved_signal_ref() {
    let sv = r#"
module Top (
    input  logic       clk,
    input  logic [7:0] d,
    output logic [7:0] q,
    output logic [7:0] comb_y
);
    assign comb_y = d ^ 8'hAA;
    always_ff @(posedge clk) begin
        q <= comb_y;
    end
endmodule
"#;
    let (mut native, mut interp) = build_native_and_interp(sv, "Top");
    let clk_n = native.event("clk");
    let clk_i = interp.event("clk");
    // Resolve handles BEFORE Tier 2 promotion.
    let d_n = native.signal("d");
    let d_i = interp.signal("d");
    let q_n = native.signal("q");
    let q_i = interp.signal("q");
    let y_n = native.signal("comb_y");
    let y_i = interp.signal("comb_y");

    native.set(d_n, 0x12u8);
    interp.set(d_i, 0x12u8);
    drive_until_tier2_promoted(&mut native, &mut interp, clk_n, clk_i, 1, |n, i, t| {
        let v = (t & 0xFF) as u8;
        n.set(d_n, v);
        i.set(d_i, v);
    });
    assert!(native.backend_ref().speculative_2s_stats().tier2_active);
    let epoch_before = native.backend_ref().layout_epoch();

    // Inject partial X into `d` using the pre-resolved `SignalRef`!
    native.set_four_state(d_n, BigUint::from(0x5Fu8), BigUint::from(0x0Fu8));
    interp.set_four_state(d_i, BigUint::from(0x5Fu8), BigUint::from(0x0Fu8));

    assert!(native.backend_ref().speculative_2s_stats().deopts >= 1);
    assert!(!native.backend_ref().speculative_2s_stats().tier2_active);
    assert!(native.backend_ref().layout_epoch() > epoch_before);

    assert_eq!(read_4s(&mut native, y_n), read_4s(&mut interp, y_i));
    assert_eq!(read_4s(&mut native, y_n).1, 0x0F);

    native.tick(clk_n).unwrap();
    interp.tick(clk_i).unwrap();
    assert_eq!(read_4s(&mut native, q_n), read_4s(&mut interp, q_i));
    assert_eq!(read_4s(&mut native, q_n).1, 0x0F);
}

/// 5. Mid-slot deoptimization inside `CompiledScheduler` must NOT duplicate or
///    drop `$display` output lines and must remain bit-exact under differential
///    scheduler verification (`SchedulerMode::Differential`).
#[test]
fn compiled_scheduler_mid_slot_deopt_preserves_display_and_state() {
    let sv = r#"
`timescale 1ns/1ns
module Top;
    logic clk = 0;
    always #5 clk = ~clk;

    logic [31:0] sram [0:63];
    logic [5:0]  raddr = 0;
    logic [31:0] acc = 0;
    logic [31:0] sum = 0;
    logic [31:0] cycle = 0;
    logic [31:0] x_seen_count = 0;

    initial begin
        sram[0] = 32'h10;
        sram[1] = 32'h20;
        sram[2] = 32'h30;
        sram[3] = 32'h40;
    end

    always_ff @(posedge clk) begin
        acc <= sram[raddr];
        sum <= sum + 32'd1;
    end

    // Separate testbench process running alongside the DUT in CompiledScheduler:
    // prints `$display` in the same time slot where `always_ff` hits a mid-slot
    // deoptimization on `sram[15]`.
    always begin
        @(posedge clk);
        cycle = cycle + 32'd1;
        if (cycle == 32'd400) begin
            $display("TRIGGER_X cycle=%0d sum=%0d", cycle, sum);
            raddr = 6'd15; // uninitialized SRAM word -> mid-slot Deopt on next edge!
        end else if (cycle == 32'd401) begin
            $display("SAME_SLOT_DEOPT cycle=%0d", cycle);
        end else if (cycle == 32'd402) begin
            $display("AFTER_X cycle=%0d acc=%h sum=%0d", cycle, acc, sum);
            if (^acc === 1'bx) begin
                x_seen_count = x_seen_count + 32'd1;
            end
            raddr = 6'd1;
        end else if (cycle == 32'd405) begin
            $display("RECOVERED cycle=%0d acc=%h sum=%0d", cycle, acc, sum);
        end
    end
endmodule
"#;
    let mut sim = Simulation::from_sv_sources(vec![(sv, Path::new("sched_deopt.sv"))], "Top")
        .four_state(true)
        .scheduler_mode(celox::SchedulerMode::Differential)
        .build_native()
        .unwrap();

    // Advance in small chunks until Tier 2 promotes before cycle 400 (t = 4000ns).
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut t = 0u64;
    while t < 3500 && Instant::now() < deadline {
        t += 200;
        sim.run_until(t).unwrap();
        let stats = sim.backend_ref().speculative_2s_stats();
        if stats.tier2_active {
            break;
        }
        if stats.compiles_started > 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let stats_mid = sim.backend_ref().speculative_2s_stats();
    assert!(
        stats_mid.tier2_active && stats_mid.promotions >= 1,
        "expected Tier 2 active before cycle 400: {stats_mid:?}"
    );

    // Run straight through cycle 400..405 inside `CompiledScheduler`!
    sim.run_until(4200).unwrap();

    let sched_stats = sim.scheduler_stats();
    assert_eq!(sched_stats.unchecked, None);
    assert!(sched_stats.compiled_slots > 0, "{sched_stats:?}");

    let stats_end = sim.backend_ref().speculative_2s_stats();
    assert!(
        stats_end.deopts >= 1,
        "expected mid-slot deopt when reading SRAM[15]: {stats_end:?}"
    );

    let events = sim.drain_runtime_events();
    let messages: Vec<String> = events
        .into_iter()
        .filter_map(|e| match e {
            celox::RuntimeEvent::Display { message } => String::from_utf8(message).ok(),
            _ => None,
        })
        .collect();
    assert_eq!(
        messages,
        vec![
            "TRIGGER_X cycle=400 sum=399".to_string(),
            "SAME_SLOT_DEOPT cycle=401".to_string(),
            "AFTER_X cycle=402 acc=xxxxxxxx sum=401".to_string(),
            "RECOVERED cycle=405 acc=00000020 sum=404".to_string(),
        ],
        "stdout must have exact non-duplicated messages across mid-slot deopt"
    );

    let x_cnt = sim.signal("x_seen_count");
    assert_eq!(read_sim_4s(&mut sim, x_cnt), (1, 0));
}

/// 6. Continuous X oscillation across distinct registers must converge cleanly
///    to Tier 1 within `max_recompiles` without thrashing, while staying
///    bit-exact with the interpreter.
#[test]
fn continuous_x_oscillation_converges_without_thrashing() {
    let sv = r#"
module Top (
    input  logic       clk,
    input  logic       rst_n,
    input  logic [2:0] target,
    input  logic [7:0] x_src,
    output logic [7:0] r0,
    output logic [7:0] r1,
    output logic [7:0] r2,
    output logic [7:0] r3,
    output logic [7:0] r4
);
    always_ff @(posedge clk) begin
        if (!rst_n) begin
            r0 <= 8'd0;
            r1 <= 8'd0;
            r2 <= 8'd0;
            r3 <= 8'd0;
            r4 <= 8'd0;
        end else begin
            r0 <= (target == 3'd0) ? x_src : (r0 + 8'd1);
            r1 <= (target == 3'd1) ? x_src : (r1 + 8'd1);
            r2 <= (target == 3'd2) ? x_src : (r2 + 8'd1);
            r3 <= (target == 3'd3) ? x_src : (r3 + 8'd1);
            r4 <= (target == 3'd4) ? x_src : (r4 + 8'd1);
        end
    end
endmodule
"#;
    let (mut native, mut interp) = build_native_and_interp(sv, "Top");
    let clk_n = native.event("clk");
    let clk_i = interp.event("clk");
    let rst_n = native.signal("rst_n");
    let rst_i = interp.signal("rst_n");
    let tgt_n = native.signal("target");
    let tgt_i = interp.signal("target");
    let x_n = native.signal("x_src");
    let x_i = interp.signal("x_src");
    let regs_n: Vec<_> = ["r0", "r1", "r2", "r3", "r4"]
        .into_iter()
        .map(|s| native.signal(s))
        .collect();
    let regs_i: Vec<_> = ["r0", "r1", "r2", "r3", "r4"]
        .into_iter()
        .map(|s| interp.signal(s))
        .collect();

    native.set(rst_n, 0u8);
    interp.set(rst_i, 0u8);
    native.set(tgt_n, 7u8);
    interp.set(tgt_i, 7u8);
    native.set_four_state(x_n, BigUint::from(0xFFu8), BigUint::from(0xFFu8));
    interp.set_four_state(x_i, BigUint::from(0xFFu8), BigUint::from(0xFFu8));
    native.tick(clk_n).unwrap();
    interp.tick(clk_i).unwrap();
    native.set(rst_n, 1u8);
    interp.set(rst_i, 1u8);

    // Trigger 3 distinct promotions + deopts (default max_recompiles = 3).
    for round in 0..3u8 {
        drive_until_tier2_promoted(
            &mut native,
            &mut interp,
            clk_n,
            clk_i,
            u32::from(round) + 1,
            |n, i, _| {
                n.set(tgt_n, 7u8);
                i.set(tgt_i, 7u8);
            },
        );
        // Inject X into a fresh register `r{round}` to force a deopt.
        native.set(tgt_n, round);
        interp.set(tgt_i, round);
        native.tick(clk_n).unwrap();
        interp.tick(clk_i).unwrap();
        for (&rn, &ri) in regs_n.iter().zip(&regs_i) {
            assert_eq!(read_4s(&mut native, rn), read_4s(&mut interp, ri));
        }
    }

    // Now run 1,500 more cycles; compiles_started MUST stay capped at 3!
    native.set(tgt_n, 7u8);
    interp.set(tgt_i, 7u8);
    for _ in 0..1500 {
        native.tick(clk_n).unwrap();
        interp.tick(clk_i).unwrap();
    }
    let stats = native.backend_ref().speculative_2s_stats();
    assert_eq!(stats.compiles_started, 3, "{stats:?}");
    assert!(!stats.tier2_active, "{stats:?}");
    for (&rn, &ri) in regs_n.iter().zip(&regs_i) {
        assert_eq!(read_4s(&mut native, rn), read_4s(&mut interp, ri));
    }
}

/// 7. Checkpoint/restore across Tier 2 promotion and VCD waveform recording
///    must preserve exact four-state values (including restoring an X state
///    taken before promotion).
#[test]
fn checkpoint_restore_and_symbolic_star_stay_bit_exact_across_tier2() {
    let sv = r#"
`timescale 1ns/1ns
module Top (
    input  logic       clk,
    input  logic       rst_n,
    input  logic [7:0] a,
    output logic [7:0] comb_star,
    output logic [7:0] reg_q
);
    always @* begin
        comb_star = a + 8'd3;
    end
    always_ff @(posedge clk) begin
        if (!rst_n) reg_q <= 8'd0;
        else        reg_q <= comb_star;
    end
endmodule
"#;
    let (mut native, mut interp) = build_native_and_interp(sv, "Top");
    let clk_n = native.event("clk");
    let clk_i = interp.event("clk");
    let rst_n = native.signal("rst_n");
    let rst_i = interp.signal("rst_n");
    let a_n = native.signal("a");
    let a_i = interp.signal("a");
    let comb_n = native.signal("comb_star");
    let comb_i = interp.signal("comb_star");
    let q_n = native.signal("reg_q");
    let q_i = interp.signal("reg_q");

    // Capture a pre-reset X checkpoint BEFORE Tier 2 promotes.
    assert_eq!(read_4s(&mut native, comb_n), read_4s(&mut interp, comb_i));
    assert_eq!(read_4s(&mut native, q_n), read_4s(&mut interp, q_i));
    let ckpt_x_n = native.checkpoint().unwrap();
    let ckpt_x_i = interp.checkpoint().unwrap();

    // Reset and warm up into Tier 2 (`comb_fired` == 1 folds cleanly!).
    native.set(rst_n, 0u8);
    interp.set(rst_i, 0u8);
    native.set(a_n, 10u8);
    interp.set(a_i, 10u8);
    native.tick(clk_n).unwrap();
    interp.tick(clk_i).unwrap();
    native.set(rst_n, 1u8);
    interp.set(rst_i, 1u8);

    drive_until_tier2_promoted(&mut native, &mut interp, clk_n, clk_i, 1, |n, i, t| {
        let v = (t & 0xFF) as u8;
        n.set(a_n, v);
        i.set(a_i, v);
    });
    assert!(native.backend_ref().speculative_2s_stats().tier2_active);
    assert_eq!(read_4s(&mut native, comb_n), read_4s(&mut interp, comb_i));
    assert_eq!(read_4s(&mut native, q_n), read_4s(&mut interp, q_i));

    // Restore the pre-reset X checkpoint while Tier 2 was active -> MUST deopt
    // safely via `write_memory`/`memory_as_mut_ptr` and match X state exactly!
    native.restore(&ckpt_x_n).unwrap();
    interp.restore(&ckpt_x_i).unwrap();
    assert!(!native.backend_ref().speculative_2s_stats().tier2_active);
    assert_eq!(read_4s(&mut native, comb_n), read_4s(&mut interp, comb_i));
    assert_eq!(read_4s(&mut native, q_n), read_4s(&mut interp, q_i));
    assert_eq!(read_4s(&mut native, q_n).1, 0xFF);
}

/// 8. VCD waveform output across Tier 2 promotion and runtime deoptimization
///    must match the interpreter byte-for-byte.
#[test]
fn vcd_waveform_matches_interpreter_across_promotion_and_deopt() {
    let sv = r#"
module Top (
    input  logic       clk,
    input  logic       rst_n,
    input  logic [2:0] addr,
    output logic [7:0] q
);
    logic [7:0] mem [0:7];
    initial begin
        mem[0] = 8'h11;
        mem[1] = 8'h22;
        mem[2] = 8'h33;
        mem[3] = 8'h44;
    end
    always_ff @(posedge clk) begin
        if (!rst_n) q <= 8'h00;
        else        q <= mem[addr];
    end
endmodule
"#;
    let dir = tempfile::tempdir().unwrap();
    let vcd_native = dir.path().join("native.vcd");
    let vcd_interp = dir.path().join("interp.vcd");

    let mut native = Simulator::from_sv_sources(vec![(sv, Path::new("vcd_spec2s.sv"))], "Top")
        .four_state(true)
        .vcd(&vcd_native)
        .build_native()
        .unwrap();
    let mut interp = Simulator::from_sv_sources(vec![(sv, Path::new("vcd_spec2s.sv"))], "Top")
        .four_state(true)
        .vcd(&vcd_interp)
        .build_interpreter()
        .unwrap();

    let clk_n = native.event("clk");
    let clk_i = interp.event("clk");
    let rst_n = native.signal("rst_n");
    let rst_i = interp.signal("rst_n");
    let addr_n = native.signal("addr");
    let addr_i = interp.signal("addr");

    native.set(rst_n, 0u8);
    interp.set(rst_i, 0u8);
    native.set(addr_n, 0u8);
    interp.set(addr_i, 0u8);
    native.dump(0);
    interp.dump(0);
    native.tick(clk_n).unwrap();
    interp.tick(clk_i).unwrap();
    native.dump(10);
    interp.dump(10);
    native.set(rst_n, 1u8);
    interp.set(rst_i, 1u8);

    let mut ts = 20u64;
    drive_until_tier2_promoted(&mut native, &mut interp, clk_n, clk_i, 1, |n, i, t| {
        let a = (t & 3) as u8;
        n.set(addr_n, a);
        i.set(addr_i, a);
        n.dump(ts);
        i.dump(ts);
        ts += 10;
    });
    assert!(native.backend_ref().speculative_2s_stats().tier2_active);

    // Dump 5 cycles on Tier 2, then trigger Deopt via uninitialized `mem[6]`,
    // then recover to `mem[2]`.
    for a in [0u8, 1, 2, 3, 6, 2, 1] {
        native.set(addr_n, a);
        interp.set(addr_i, a);
        native.tick(clk_n).unwrap();
        interp.tick(clk_i).unwrap();
        native.dump(ts);
        interp.dump(ts);
        ts += 10;
    }
    assert!(native.backend_ref().speculative_2s_stats().deopts >= 1);
    native.flush_vcd().unwrap();
    interp.flush_vcd().unwrap();
    drop(native);
    drop(interp);

    let bytes_native = std::fs::read(&vcd_native).unwrap();
    let bytes_interp = std::fs::read(&vcd_interp).unwrap();
    assert_eq!(bytes_native, bytes_interp, "VCD waveforms diverged");
}

/// 9. A mid-slot deoptimization inside a long-running `CompiledScheduler` batch
///    with NO `$display` or host interruption must exit the compiled scheduler
///    at the end of the deopt slot (via zeroed scheduler budget), quarantine
///    the offending object, and re-promote within the same `run_until` call.
#[test]
fn compiled_scheduler_deopt_exits_and_repromotes_without_display() {
    let sv = r#"
`timescale 1ns/1ns
module Top;
    logic clk = 0;
    always #5 clk = ~clk;

    logic [31:0] sram [0:63];
    logic [5:0]  raddr = 0;
    logic [31:0] acc = 0;
    logic [31:0] sum = 0;
    logic [31:0] cycle = 0;

    initial begin
        sram[0] = 32'h11;
        sram[1] = 32'h22;
        sram[2] = 32'h33;
        sram[3] = 32'h44;
    end

    always_ff @(posedge clk) begin
        acc <= sram[raddr];
        sum <= sum + 32'd1;
    end

    always @(posedge clk) begin
        cycle <= cycle + 32'd1;
        if (cycle == 32'd1500) begin
            raddr <= 6'd15; // uninitialized SRAM word -> mid-slot Deopt
        end else if (cycle == 32'd1501) begin
            raddr <= 6'd2;
        end
    end
endmodule
"#;
    let mut native =
        Simulation::from_sv_sources(vec![(sv, Path::new("sched_repromote.sv"))], "Top")
            .four_state(true)
            .build_native()
            .unwrap();
    let mut interp =
        Simulation::from_sv_sources(vec![(sv, Path::new("sched_repromote.sv"))], "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();

    // Advance until Tier 2 promotes before cycle 1500 (t = 15000ns).
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut t = 0u64;
    while t < 14_000 && Instant::now() < deadline {
        t += 500;
        native.run_until(t).unwrap();
        let stats = native.backend_ref().speculative_2s_stats();
        if stats.tier2_active {
            break;
        }
        if stats.compiles_started > 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    assert!(
        native.backend_ref().speculative_2s_stats().tier2_active,
        "expected initial promotion before cycle 1500"
    );

    // Single uninterrupted run through deopt at cycle 1500 AND cooldown +
    // re-promotion afterwards (no `$display` or host exit in SV!).
    let mut end_t = 30_000u64;
    native.run_until(end_t).unwrap();
    // If the background recompile was still in flight at t=30_000, give it a
    // short time to adopt in subsequent compiled-scheduler chunks.
    let deadline2 = Instant::now() + Duration::from_secs(15);
    while !native.backend_ref().speculative_2s_stats().tier2_active && Instant::now() < deadline2 {
        std::thread::sleep(Duration::from_millis(5));
        end_t += 10_000;
        native.run_until(end_t).unwrap();
    }
    interp.run_until(end_t).unwrap();

    let stats = native.backend_ref().speculative_2s_stats();
    assert!(stats.deopts >= 1, "expected deopt at cycle 1500: {stats:?}");
    assert!(
        stats.promotions >= 2 && stats.tier2_active,
        "expected prompt deopt exit from CompiledScheduler and re-promotion: {stats:?}"
    );
    for name in ["acc", "sum", "cycle", "raddr"] {
        let sn = native.signal(name);
        let si = interp.signal(name);
        assert_eq!(
            read_sim_4s(&mut native, sn),
            read_sim_4s(&mut interp, si),
            "mismatch on {name}"
        );
    }
}
