//! Performance and scheduling-path invariants for the compiled native scheduler.
//!
//! These tests guard against silent regressions where benign testbench or RTL
//! patterns accidentally pull clocks into `settle_reads`, downgrade from the
//! simple path to domain waves / ordered waves, or disable incremental settles
//! on wave paths while still passing functional differential checks.

use crate::{
    ActivationKind, DomainSchedulePath, KernelSchedule, SchedulerMode, SettleScheduleMode,
    Simulation,
};

fn plan_for_sv(source: &str, four_state: bool) -> crate::scheduler::PlanSummary {
    let builder = Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("perf-invariants.sv"))],
        "top",
    )
    .four_state(four_state)
    .emit_triggers();
    let (mut program, _, _, _, _) = builder
        .into_laid_out_program(crate::MemoryLayoutMode::Packed, false, false)
        .unwrap();
    crate::scheduler::require_native_services(&mut program);
    crate::scheduler::plan_for_test(&program).unwrap()
}

fn run_profiled_with_max_services(
    source: &str,
    four_state: bool,
    until: u64,
    max_service_calls: u64,
) -> (crate::ActivationProfile, u64) {
    let mut sim = Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("perf-invariants.sv"))],
        "top",
    )
    .four_state(four_state)
    .activation_profile(true)
    .scheduler_mode(SchedulerMode::Compiled)
    .build_native()
    .unwrap();
    sim.run_until(until).unwrap();
    let stats = sim.scheduler_stats();
    assert!(stats.compiled_slots > 0, "{stats:?}");
    assert!(
        stats.native_service_calls <= max_service_calls,
        "expected <= {max_service_calls} service calls, got {stats:?}"
    );
    assert!(
        stats.kernels.iter().all(|k| *k == KernelSchedule::Compiled),
        "{stats:?}"
    );
    let profile = sim
        .activation_profile()
        .expect("native build with activation_profile");
    (profile, stats.compiled_slots)
}

fn run_profiled(source: &str, four_state: bool, until: u64) -> (crate::ActivationProfile, u64) {
    run_profiled_with_max_services(source, four_state, until, 0)
}

fn verify_differential(source: &str, four_state: bool, stops: &[u64]) {
    let mut sim = Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("perf-invariants.sv"))],
        "top",
    )
    .four_state(four_state)
    .scheduler_mode(SchedulerMode::DifferentialRuns)
    .build_native()
    .unwrap();
    for &stop in stops {
        sim.run_until(stop).unwrap();
    }
    let stats = sim.scheduler_stats();
    assert!(stats.compiled_slots > 0, "{stats:?}");
    assert!(stats.checked_steps > 0, "{stats:?}");
    assert!(stats.unchecked.is_none(), "{stats:?}");
    assert!(
        stats.kernels.iter().all(|k| *k == KernelSchedule::Compiled),
        "{stats:?}"
    );
}

/// Issue #6924: a guarded `always @(negedge clk)` reset process beside
/// `always @(posedge clk)` core logic must redirect its hidden opposite-edge
/// event copy (`clk@negedge = clk`) to sense `clk` directly, staying on the
/// simple path with ~1 dirty settle per cycle (matching `initial @(negedge clk)`),
/// including when combinational logic contains a multi-block `always_comb` loop.
#[test]
fn guarded_negedge_reset_stays_on_simple_path_with_one_settle_per_cycle() {
    let simple_comb = "wire [31:0] y = {x[24:0], x[31:25]} + (n ^ x);";
    let loop_comb = r#"
      int unsigned y;
      always_comb begin
        y = x;
        for (int i = 0; i < 16; ++i)
          y = {y[24:0], y[31:25]} + (n ^ y);
      end
    "#;
    for (label, comb) in [("wire", simple_comb), ("always_comb_loop", loop_comb)] {
        let persistent = format!(
            r#"`timescale 1ns/1ns
module top #(parameter int N = 200);
  bit clk, rst = 1;
  int unsigned n, x;
  always #5 clk = ~clk;
  always @(negedge clk) if (rst) rst <= 0;
  {comb}
  always @(posedge clk) if (!rst) begin
    n <= n + 1;
    x <= y;
    if (n == N-1) $finish;
  end
endmodule"#
        );
        for four_state in [false, true] {
            // Verify the IR-level invariant: opposite-edge `clk@negedge` is a
            // virtual event handle via `EventTopology::sensed_signals` sharing
            // `clk`'s physical storage, with no combinational copy, no
            // `cascaded_events`, no `combinational_derived`, and no `clk` in
            // `combinationally_read`.
            let (mut program, _, _, _, _) = Simulation::from_sv_sources(
                vec![(
                    persistent.as_str(),
                    std::path::Path::new("perf-invariants.sv"),
                )],
                "top",
            )
            .four_state(four_state)
            .emit_triggers()
            .into_laid_out_program(crate::MemoryLayoutMode::Packed, false, false)
            .unwrap();
            let events = &program.design.events;
            assert!(
                !events.sensed_signals.is_empty(),
                "{label}, four_state={four_state}: expected clk@negedge in sensed_signals"
            );
            assert!(
                events.cascaded_events.is_empty(),
                "{label}, four_state={four_state}: primary dual-edge clock must not be cascaded: {:?}",
                events.cascaded_events
            );
            assert!(
                events.combinational_derived.is_empty(),
                "{label}, four_state={four_state}: primary dual-edge clock must not be combinational_derived"
            );
            assert!(
                events.combinationally_read.is_empty(),
                "{label}, four_state={four_state}: primary dual-edge clock must not be combinationally_read"
            );
            for (&handle, &signal) in &events.sensed_signals {
                assert_eq!(
                    program.layout().offsets[&handle],
                    program.layout().offsets[&signal],
                    "{label}, four_state={four_state}: virtual handle must share its sensed signal's offset"
                );
            }
            crate::scheduler::require_native_services(&mut program);
            let plan = crate::scheduler::plan_for_test(&program).unwrap();
            assert!(
                plan.derived.is_empty(),
                "{label}, four_state={four_state}: clk@negedge should not be derived"
            );
            assert!(
                plan.active.is_empty(),
                "{label}, four_state={four_state}: should have no active commits"
            );
            assert!(
                plan.lazy.is_some(),
                "{label}, four_state={four_state}: stateless comb should keep deferred settles"
            );

            let (profile, _) = run_profiled(&persistent, four_state, 3000);
            let report = profile
                .plan
                .as_ref()
                .expect("profiled build should include plan report");
            assert_eq!(report.domain_path, DomainSchedulePath::Simple);
            assert_eq!(report.settle_mode, SettleScheduleMode::Lazy);
            assert!(
                report.clock_settle_reads.is_empty(),
                "{label}, four_state={four_state}: unexpected clock_settle_reads: {report:?}"
            );
            assert!(
                !report.sensed_signal_events.is_empty(),
                "{label}, four_state={four_state}: expected clk@negedge sensed_signal_events: {report:?}"
            );
            let dirty = profile
                .count(ActivationKind::Settle, "dirty", "")
                .unwrap_or(0);
            let simple_judged = profile
                .count(ActivationKind::DomainJudge, "judged", "simple")
                .unwrap_or(0);
            let wave_judged = profile
                .count(ActivationKind::DomainJudge, "judged", "waves: first")
                .unwrap_or(0)
                + profile
                    .count(
                        ActivationKind::DomainJudge,
                        "judged",
                        "ordered waves: first",
                    )
                    .unwrap_or(0);
            assert!(
                simple_judged >= 400,
                "{label}, four_state={four_state}: expected simple path, got {profile:?}"
            );
            assert_eq!(
                wave_judged, 0,
                "{label}, four_state={four_state}: unexpected wave path: {profile:?}"
            );
            assert!(
                dirty <= 205,
                "{label}, four_state={four_state}: expected ~1 dirty settle/cycle (<=205), got {dirty}"
            );

            verify_differential(&persistent, four_state, &[12, 55, 250, 3000]);
        }
    }
}

/// Guarded `negedge clk` reset that both releases and later reasserts an
/// asynchronous reset stays functionally identical to the reference scheduler
/// in two-state and four-state modes while keeping ~1 dirty settle per cycle.
#[test]
fn guarded_negedge_reset_reassertion_and_async_reset_match_reference() {
    let source = r#"`timescale 1ns/1ns
module top;
  logic clk = 0, rst = 1;
  int unsigned cyc = 0, q = 0, sync_q = 0;
  always #5 clk = ~clk;
  always @(posedge clk) cyc <= cyc + 1;
  always @(negedge clk) begin
    if (rst && cyc == 5) rst <= 0;
    else if (!rst && cyc == 40) rst <= 1;
    else if (rst && cyc == 43) rst <= 0;
  end
  wire [31:0] next_q = {q[24:0], q[31:25]} + (cyc ^ q);
  always_ff @(posedge clk or posedge rst) begin
    if (rst) q <= 0;
    else q <= next_q;
  end
  always_ff @(posedge clk) begin
    if (rst) sync_q <= 0;
    else sync_q <= sync_q + 1;
  end
  initial begin
    #2000;
    $finish;
  end
endmodule"#;
    for four_state in [false, true] {
        let plan = plan_for_sv(source, four_state);
        // `rst` is genuinely register-derived from `clk@negedge`, while
        // `clk@negedge` itself is redirected to `clk` (only 1 derived event,
        // not 2) and `clk` is kept out of `settle_reads`.
        assert_eq!(
            plan.derived.len(),
            1,
            "four_state={four_state}: only async `rst` should be derived"
        );
        assert!(plan.incremental, "four_state={four_state}");

        let (profile, _) = run_profiled(source, four_state, 2500);
        let dirty = profile
            .count(ActivationKind::Settle, "dirty", "")
            .unwrap_or(0);
        // `clk` does not dirty the settle; only posedge updates to `cyc`/`q`
        // (plus the 3 reset transitions) dirty it (~1/cycle).
        assert!(
            dirty <= 215,
            "four_state={four_state}: expected ~1 dirty settle/cycle (<=215), got {dirty} ({profile:?})"
        );

        verify_differential(source, four_state, &[12, 60, 415, 445, 2500]);
    }

    // Multi-pass slot `$finish` (Pass 1 toggles `clk`, settles, wakes a
    // waiter in Pass 2 which terminates) must also preserve exact `clk@negedge`
    // state against the reference in both two-state and four-state modes.
    let multi_pass_finish = r#"`timescale 1ns/1ns
module top;
  logic clk = 0, rst = 1;
  int unsigned cyc = 0;
  always #5 clk = ~clk;
  always @(posedge clk) cyc <= cyc + 1;
  always @(negedge clk) if (rst && cyc == 3) rst <= 0;
  initial begin
    repeat (6) @(posedge clk);
    $finish;
  end
endmodule"#;
    for four_state in [false, true] {
        verify_differential(multi_pass_finish, four_state, &[12, 32, 200]);
    }
}

/// A stateless design with a real gated clock takes the wave path; `lazy`
/// cannot defer settles across slots there and must not suppress
/// `incremental_settle` (`EventSchedule`), so unrelated datapath groups only
/// run when their driving registers change rather than on every clock toggle.
#[test]
fn stateless_gated_clock_keeps_incremental_settle_on_wave_path() {
    // Classic ICG pattern: `en` latches on `negedge clk` while the datapath
    // registers update on `posedge clk`, placing `gclk` and `y` in separate
    // event-domain observe units.
    let source = r#"`timescale 1ns/1ns
module top(output logic [31:0] y_out, output logic gclk_out);
  bit clk = 0, en = 0;
  int unsigned n = 0, x = 0, g = 0;
  always #5 clk = ~clk;
  wire gclk = clk & en;
  assign gclk_out = gclk;
  wire [31:0] y = {x[24:0], x[31:25]} + (n ^ x);
  assign y_out = y;
  always_ff @(posedge clk) begin
    n <= n + 1;
    x <= y;
  end
  always_ff @(negedge clk) en <= n[2];
  always_ff @(posedge gclk) g <= g + 1;
  initial begin
    #2000;
    $finish;
  end
endmodule"#;
    for four_state in [false, true] {
        let plan = plan_for_sv(source, four_state);
        assert!(
            !plan.derived.is_empty(),
            "four_state={four_state}: gclk should be derived"
        );
        assert!(
            plan.lazy.is_none(),
            "four_state={four_state}: wave path should not keep inert lazy plan"
        );
        assert!(
            plan.incremental,
            "four_state={four_state}: wave path should enable incremental settle"
        );

        let (profile, _) = run_profiled(source, four_state, 2500);
        let report = profile
            .plan
            .as_ref()
            .expect("profiled build should include plan report");
        assert_eq!(report.domain_path, DomainSchedulePath::Waves);
        assert_eq!(report.settle_mode, SettleScheduleMode::EventSchedule);
        assert_eq!(report.lazy_disabled_reason.as_deref(), Some("waves"));
        assert!(
            report
                .derived_events
                .iter()
                .any(|name| name.contains("gclk")),
            "four_state={four_state}: expected gclk in derived_events: {report:?}"
        );
        // The `EventSchedule` must separate the clock-input group (`gclk`) from
        // the register-driven datapath group (`y`), so `y` only runs when
        // `n`/`x` change (~200 rising edges) instead of on every `clk` toggle.
        let group_counters: Vec<_> = profile
            .counters
            .iter()
            .filter(|c| c.site.kind == ActivationKind::SettleGroup && c.site.measure == "runs")
            .collect();
        assert!(
            !group_counters.is_empty(),
            "four_state={four_state}: expected EventSchedule settle_group counters ({profile:?})"
        );
        let y_only = group_counters
            .iter()
            .find(|c| {
                (c.site.subject.contains("writes y") || c.site.subject.contains("y_out"))
                    && !c.site.subject.contains("gclk")
            })
            .unwrap_or_else(|| {
                panic!(
                    "four_state={four_state}: expected separate datapath group for `y`, got {group_counters:?}"
                )
            });
        assert!(
            (195..=210).contains(&y_only.count),
            "four_state={four_state}: expected ~200 runs of datapath group `y`, got {} ({profile:?})",
            y_only.count
        );

        verify_differential(source, four_state, &[17, 83, 500, 2500]);
    }

    // Same-domain clock-gate enable (`en` updated on `posedge clk` alongside
    // `n`/`x`): `CombGrouping::EventDomains` must still keep `gclk = clk & en`
    // in a separate observe EU from `y`, so `EventSchedule` does not re-run
    // `y` on inactive `negedge clk` toggles.
    let same_domain_source = r#"`timescale 1ns/1ns
module top(output logic [31:0] y_out, output logic gclk_out);
  bit clk = 0, en = 0;
  int unsigned n = 0, x = 0, g = 0;
  always #5 clk = ~clk;
  wire gclk = clk & en;
  assign gclk_out = gclk;
  wire [31:0] y = {x[24:0], x[31:25]} + (n ^ x);
  assign y_out = y;
  always_ff @(posedge clk) begin
    n <= n + 1;
    x <= y;
    en <= n[2];
  end
  always_ff @(posedge gclk) g <= g + 1;
  initial begin
    #2000;
    $finish;
  end
endmodule"#;
    for four_state in [false, true] {
        let plan = plan_for_sv(same_domain_source, four_state);
        assert!(!plan.derived.is_empty(), "four_state={four_state}");
        assert!(plan.lazy.is_none(), "four_state={four_state}");
        assert!(plan.incremental, "four_state={four_state}");

        let (profile, _) = run_profiled(same_domain_source, four_state, 2500);
        let group_counters: Vec<_> = profile
            .counters
            .iter()
            .filter(|c| c.site.kind == ActivationKind::SettleGroup && c.site.measure == "runs")
            .collect();
        let y_only = group_counters
            .iter()
            .find(|c| {
                (c.site.subject.contains("writes y") || c.site.subject.contains("y_out"))
                    && !c.site.subject.contains("gclk")
            })
            .unwrap_or_else(|| {
                panic!(
                    "same-domain enable, four_state={four_state}: expected separate datapath group for `y`, got {group_counters:?}"
                )
            });
        assert!(
            (195..=210).contains(&y_only.count),
            "same-domain enable, four_state={four_state}: expected ~200 runs of datapath group `y`, got {} ({profile:?})",
            y_only.count
        );
        verify_differential(same_domain_source, four_state, &[17, 83, 500, 2500]);
    }
}

/// Blocking assignments in an edge-triggered block that feed ordinary
/// combinational datapath (not waiters, clocks, orphan clocks, or latches)
/// must not be classified as `active_commits` solely because `ordered_available`
/// is true on native JIT; when an orphan clock *does* read such a blocking
/// write, `plan.active` still captures it.
#[test]
fn unobserved_blocking_data_write_stays_on_simple_path() {
    let plain = r#"`timescale 1ns/1ns
module top;
  bit clk = 0;
  int unsigned cnt = 0, q = 0;
  always #5 clk = ~clk;
  wire [31:0] y = (cnt * 3) ^ {q[24:0], q[31:25]};
  always @(posedge clk) begin
    cnt = cnt + 1;
    q <= y;
  end
  initial begin
    #2000;
    $finish;
  end
endmodule"#;
    for four_state in [false, true] {
        let plan = plan_for_sv(plain, four_state);
        assert!(
            plan.active.is_empty(),
            "four_state={four_state}: unobserved blocking data write must not force active_commits"
        );
        assert!(plan.derived.is_empty(), "four_state={four_state}");
        assert!(plan.lazy.is_some(), "four_state={four_state}");

        let (profile, _) = run_profiled(plain, four_state, 2500);
        let simple_judged = profile
            .count(ActivationKind::DomainJudge, "judged", "simple")
            .unwrap_or(0);
        let dirty = profile
            .count(ActivationKind::Settle, "dirty", "")
            .unwrap_or(0);
        assert!(simple_judged >= 390, "four_state={four_state}: {profile:?}");
        assert!(
            dirty <= 210,
            "four_state={four_state}: expected ~1 dirty settle/cycle (<=210), got {dirty}"
        );

        verify_differential(plain, four_state, &[12, 75, 2500]);
    }

    // Negative control: an orphan clock reading a blocking FF write must still
    // classify that FF domain as an active commit and match the reference.
    let orphan_observed = r#"`timescale 1ns/1ns
module top;
  bit clk = 0, other_clk = 0;
  bit en = 0;
  int unsigned q = 0, seen = 0;
  always #5 clk = ~clk;
  always #7 other_clk = ~other_clk;
  wire gclk = other_clk & en;
  always @(posedge clk) begin
    en = ~en;
    q <= q + 1;
  end
  always @(posedge gclk) seen <= q;
  initial begin
    #400;
    $finish;
  end
endmodule"#;
    for four_state in [false, true] {
        let plan = plan_for_sv(orphan_observed, four_state);
        assert!(
            !plan.active.is_empty(),
            "four_state={four_state}: orphan clock observing blocking write must keep active commit"
        );
        verify_differential(orphan_observed, four_state, &[15, 77, 450]);
    }
}

/// A constant tied-off combinational reset/clock (`assign rst_n = 1'b1;`)
/// has zero external inputs and must stay on the simple path instead of
/// falling into `unhandled_rtl_events` / ordered waves when `ordered_available`
/// is true.
#[test]
fn constant_event_signal_stays_on_simple_path() {
    let source = r#"`timescale 1ns/1ns
module top;
  bit clk = 0;
  wire rst_n = 1'b1;
  int unsigned q = 0;
  always #5 clk = ~clk;
  wire [31:0] y = {q[24:0], q[31:25]} + 32'd1;
  always_ff @(posedge clk or negedge rst_n) begin
    if (!rst_n) q <= 0;
    else q <= y;
  end
  initial begin
    #2000;
    $finish;
  end
endmodule"#;
    for four_state in [false, true] {
        let plan = plan_for_sv(source, four_state);
        assert!(plan.derived.is_empty(), "four_state={four_state}");
        assert!(plan.active.is_empty(), "four_state={four_state}");
        let (profile, _) = run_profiled(source, four_state, 2500);
        let simple_judged = profile
            .count(ActivationKind::DomainJudge, "judged", "simple")
            .unwrap_or(0);
        let dirty = profile
            .count(ActivationKind::Settle, "dirty", "")
            .unwrap_or(0);
        assert!(simple_judged >= 390, "four_state={four_state}: {profile:?}");
        assert!(
            dirty <= 210,
            "four_state={four_state}: expected ~1 dirty settle/cycle (<=210), got {dirty}"
        );
        verify_differential(source, four_state, &[12, 88, 2500]);
    }
}

/// One-shot startup `initial` blocks that target an asynchronous reset via NBA
/// or a runtime-computed delay (`plan.inactive`) must keep ~1 dirty settle per
/// cycle and skip quiet `negedge` ordered waves via `finish_read_only_wave`
/// once startup completes.
#[test]
fn oneshot_initial_async_reset_keeps_one_settle_and_skips_quiet_waves() {
    let nba_reset = r#"`timescale 1ns/1ns
module top;
  bit clk = 0, rst = 1;
  int unsigned n = 0, x = 0;
  always #5 clk = ~clk;
  initial @(negedge clk) if (rst) rst <= 0;
  wire [31:0] y = {x[24:0], x[31:25]} + (n ^ x);
  always_ff @(posedge clk or posedge rst) begin
    if (rst) begin
      n <= 0;
      x <= 0;
    end else begin
      n <= n + 1;
      x <= y;
    end
  end
  initial begin
    #2000;
    $finish;
  end
endmodule"#;
    let runtime_delay_reset = r#"`timescale 1ns/1ns
module top;
  bit clk = 0, rst = 1;
  int unsigned d = 10;
  int unsigned n = 0, x = 0;
  always #5 clk = ~clk;
  initial begin
    #(d);
    rst = 0;
  end
  wire [31:0] y = {x[24:0], x[31:25]} + (n ^ x);
  always_ff @(posedge clk or posedge rst) begin
    if (rst) begin
      n <= 0;
      x <= 0;
    end else begin
      n <= n + 1;
      x <= y;
    end
  end
  initial begin
    #2000;
    $finish;
  end
endmodule"#;
    for (label, source, max_services) in [
        ("nba_async_reset", nba_reset, 1),
        ("runtime_delay_async_reset", runtime_delay_reset, 1),
    ] {
        for four_state in [false, true] {
            let (profile, _) =
                run_profiled_with_max_services(source, four_state, 2500, max_services);
            let report = profile
                .plan
                .as_ref()
                .expect("profiled build should include plan report");
            assert_eq!(
                report.domain_path,
                DomainSchedulePath::OrderedWaves,
                "{label}, four_state={four_state}: {report:?}"
            );
            assert!(
                !report.ordered_reasons.is_empty(),
                "{label}, four_state={four_state}: expected ordered_reasons: {report:?}"
            );
            let dirty = profile
                .count(ActivationKind::Settle, "dirty", "")
                .unwrap_or(0);
            let later_judged = profile
                .count(
                    ActivationKind::DomainJudge,
                    "judged",
                    "ordered waves: later",
                )
                .unwrap_or(0);
            assert!(
                dirty <= 210,
                "{label}, four_state={four_state}: expected ~1 dirty settle/cycle (<=210), got {dirty}"
            );
            // Quiet falling-edge slots (~200 of 400 slots) take the read-only
            // fast exit and do not run `ordered waves: later`.
            assert!(
                later_judged <= 215,
                "{label}, four_state={four_state}: expected quiet negedge slots to skip `ordered waves: later` (<=215), got {later_judged} ({profile:?})"
            );
            verify_differential(source, four_state, &[12, 55, 2500]);
        }
    }
}

/// An unchanged `$sampled(...)` shadow read by combinational logic must not
/// mark `slots.dirty` on every timestamp advance.
#[test]
fn unchanged_sample_shadow_does_not_dirty_every_slot() {
    let source = r#"`timescale 1ns/1ns
module top;
  bit clk = 0, rst = 1;
  int unsigned n = 0, x = 0;
  always #5 clk = ~clk;
  initial #10 rst = 0;
  wire sr = $sampled(rst);
  wire [31:0] y = sr ? 32'd0 : ({x[24:0], x[31:25]} + (n ^ x));
  always_ff @(posedge clk) begin
    n <= n + 1;
    x <= y;
  end
  initial begin
    #2000;
    $finish;
  end
endmodule"#;
    for four_state in [false, true] {
        let (profile, _) = run_profiled(source, four_state, 2500);
        let dirty = profile
            .count(ActivationKind::Settle, "dirty", "")
            .unwrap_or(0);
        // 200 rising edges update n/x (~200 dirty settles); unchanged `sr`
        // across the 200 falling edges must not add another 200 settles.
        assert!(
            dirty <= 215,
            "four_state={four_state}: expected ~1 dirty settle/cycle (<=215), got {dirty} ({profile:?})"
        );
        verify_differential(source, four_state, &[12, 35, 2500]);
    }
}

/// An untaken opaque host call (such as a guarded `std::randomize` on
/// `negedge clk`) must not mark `slots.dirty` and trigger an empty settle,
/// while a taken opaque host call must still mark `slots.dirty` and update
/// combinational readers.
#[test]
fn untaken_opaque_call_does_not_dirty_settle() {
    let untaken = r#"`timescale 1ns/1ns
module top;
  bit clk = 0;
  bit rand_en = 0;
  int unsigned n = 0, x = 0, ws = 0;
  always #5 clk = ~clk;
  wire [31:0] y = ({x[24:0], x[31:25]} + (n ^ x) + ws);
  always_ff @(posedge clk) begin
    n <= n + 1;
    x <= y;
  end
  always @(negedge clk) begin
    if (rand_en) begin
      int ok;
      ok = std::randomize(ws);
    end
  end
  initial begin
    #2000;
    $finish;
  end
endmodule"#;
    let taken = r#"`timescale 1ns/1ns
module top;
  bit clk = 0;
  bit rand_en = 1;
  int unsigned n = 0, x = 0, ws = 0;
  always #5 clk = ~clk;
  wire [31:0] y = ({x[24:0], x[31:25]} + (n ^ x) + ws);
  always_ff @(posedge clk) begin
    n <= n + 1;
    x <= y;
  end
  always @(negedge clk) begin
    if (rand_en) begin
      int ok;
      ok = std::randomize(ws) with { ws == 32'h5a5a_0001; };
    end
  end
  initial begin
    #200;
    $finish;
  end
endmodule"#;
    for four_state in [false, true] {
        let (profile, _) = run_profiled(untaken, four_state, 2500);
        let dirty = profile
            .count(ActivationKind::Settle, "dirty", "")
            .unwrap_or(0);
        // 200 rising edges dirty the settle; the 200 falling edges with
        // `rand_en == 0` must not add another 200 settles.
        assert!(
            dirty <= 215,
            "four_state={four_state}: expected ~1 dirty settle/cycle (<=215), got {dirty} ({profile:?})"
        );
        verify_differential(untaken, four_state, &[12, 35, 2500]);
        verify_differential(taken, four_state, &[12, 35, 250]);
    }
}

/// A guarded `$finish` on a rising-edge domain (Issue #6964) must keep
/// non-terminating edges on `eval_apply` while taking split `eval_only` (and
/// skipping `apply`) on the actual terminating edge so NBAs stay unpublished.
#[test]
fn guarded_finish_uses_eval_apply_until_termination() {
    let never_taken = r#"`timescale 1ns/1ns
module top;
  bit clk = 0, rst = 1;
  int unsigned n = 0;
  int unsigned x [0:3];
  always #5 clk = ~clk;
  always @(negedge clk) if (rst) rst <= 0;
  always @(posedge clk) if (!rst) begin
    n <= n + 1;
    x[0] <= n + x[3];
    for (int i = 1; i < 4; ++i)
      x[i] <= x[i] + x[i - 1];
    if (n == 500) $finish;
  end
  initial begin
    #1006;
    $finish;
  end
endmodule"#;
    let taken = r#"`timescale 1ns/1ns
module top;
  bit clk = 0, rst = 1;
  int unsigned n = 0;
  int unsigned x [0:3];
  always #5 clk = ~clk;
  always @(negedge clk) if (rst) rst <= 0;
  always @(posedge clk) if (!rst) begin
    n <= n + 1;
    x[0] <= n + x[3];
    for (int i = 1; i < 4; ++i)
      x[i] <= x[i] + x[i - 1];
    if (n == 50) $finish;
  end
endmodule"#;

    for four_state in [false, true] {
        let (profile, _) = run_profiled(never_taken, four_state, 2000);
        let eval_apply = profile
            .count(ActivationKind::Domain, "eval_apply", "clk")
            .unwrap_or(0);
        let eval_only = profile
            .count(ActivationKind::Domain, "eval_only", "clk")
            .unwrap_or(0);
        let apply = profile
            .count(ActivationKind::Domain, "apply", "clk")
            .unwrap_or(0);
        assert!(
            eval_apply >= 100,
            "four_state={four_state}: expected clk eval_apply >= 100, got {profile:?}"
        );
        assert_eq!(eval_only, 0, "four_state={four_state}: {profile:?}");
        assert_eq!(apply, 0, "four_state={four_state}: {profile:?}");
        verify_differential(never_taken, four_state, &[15, 250, 2000]);

        let (profile, _) = run_profiled(taken, four_state, 2000);
        let eval_apply = profile
            .count(ActivationKind::Domain, "eval_apply", "clk")
            .unwrap_or(0);
        let eval_only = profile
            .count(ActivationKind::Domain, "eval_only", "clk")
            .unwrap_or(0);
        let apply = profile
            .count(ActivationKind::Domain, "apply", "clk")
            .unwrap_or(0);
        assert_eq!(
            eval_apply, 51,
            "four_state={four_state}: 1 reset edge + 50 non-terminating edges ({profile:?})"
        );
        assert_eq!(
            eval_only, 1,
            "four_state={four_state}: only the terminating edge should split ({profile:?})"
        );
        assert_eq!(
            apply, 0,
            "four_state={four_state}: terminating edge must stop before apply ({profile:?})"
        );
        verify_differential(taken, four_state, &[15, 250, 2000]);
    }
}

/// A guarded `$finish` that reads a deferred combinational signal must still
/// settle before checking the guard, run `eval_apply` on non-terminating edges,
/// and stop before NBA publication when the combinational condition becomes true.
#[test]
fn guarded_finish_reading_deferred_comb_stays_on_eval_apply() {
    let source = r#"`timescale 1ns/1ns
module top;
  bit clk = 0;
  int unsigned n = 0, acc = 0;
  always #5 clk = ~clk;
  wire hit = (n == 32'd40);
  wire [31:0] next_acc = acc + n;
  always @(posedge clk) begin
    n <= n + 1;
    acc <= next_acc;
    if (hit) $finish;
  end
endmodule"#;

    for four_state in [false, true] {
        let (profile, _) = run_profiled(source, four_state, 2000);
        let eval_apply = profile
            .count(ActivationKind::Domain, "eval_apply", "clk")
            .unwrap_or(0);
        let eval_only = profile
            .count(ActivationKind::Domain, "eval_only", "clk")
            .unwrap_or(0);
        let apply = profile
            .count(ActivationKind::Domain, "apply", "clk")
            .unwrap_or(0);
        assert_eq!(eval_apply, 40, "four_state={four_state}: {profile:?}");
        assert_eq!(eval_only, 1, "four_state={four_state}: {profile:?}");
        assert_eq!(apply, 0, "four_state={four_state}: {profile:?}");
        verify_differential(source, four_state, &[15, 200, 2000]);
    }
}

/// On the wave path (gated clock), a guarded `$finish` on a single-domain wave
/// must keep non-terminating edges on `eval_apply` and split only when the
/// guard fires.
#[test]
fn guarded_finish_on_wave_path_uses_eval_apply_until_termination() {
    let source = r#"`timescale 1ns/1ns
module top;
  bit clk = 0, en = 0;
  int unsigned n = 0, g = 0;
  always #5 clk = ~clk;
  wire gclk = clk & en;
  always @(posedge clk) begin
    n <= n + 1;
    if (n == 30) $finish;
  end
  always @(posedge gclk) g <= g + 1;
endmodule"#;

    for four_state in [false, true] {
        let (profile, _) = run_profiled(source, four_state, 2000);
        let report = profile
            .plan
            .as_ref()
            .expect("profiled build should include plan report");
        assert_eq!(report.domain_path, DomainSchedulePath::Waves);
        let eval_apply = profile
            .count(ActivationKind::Domain, "eval_apply", "clk")
            .unwrap_or(0);
        let eval_only = profile
            .count(ActivationKind::Domain, "eval_only", "clk")
            .unwrap_or(0);
        let apply = profile
            .count(ActivationKind::Domain, "apply", "clk")
            .unwrap_or(0);
        assert_eq!(eval_apply, 30, "four_state={four_state}: {profile:?}");
        assert_eq!(eval_only, 1, "four_state={four_state}: {profile:?}");
        assert_eq!(apply, 0, "four_state={four_state}: {profile:?}");
        verify_differential(source, four_state, &[15, 150, 2000]);
    }
}

/// When a `$finish` guard depends on a blocking write made inside the same
/// domain, the pre-NBA guard must NOT hoist that read and must keep the split
/// `eval_only` + `apply` path so termination happens on the exact right cycle.
#[test]
fn blocking_write_before_finish_guard_stays_split_and_exact() {
    let source = r#"`timescale 1ns/1ns
module top;
  bit clk = 0;
  int unsigned c = 0, n = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    c = c + 1;
    n <= n + 1;
    if (c == 5) $finish;
  end
endmodule"#;

    for four_state in [false, true] {
        let (profile, _) = run_profiled(source, four_state, 2000);
        let eval_apply = profile
            .count(ActivationKind::Domain, "eval_apply", "clk")
            .unwrap_or(0);
        let eval_only = profile
            .count(ActivationKind::Domain, "eval_only", "clk")
            .unwrap_or(0);
        let apply = profile
            .count(ActivationKind::Domain, "apply", "clk")
            .unwrap_or(0);
        assert_eq!(eval_apply, 0, "four_state={four_state}: {profile:?}");
        assert_eq!(eval_only, 5, "four_state={four_state}: {profile:?}");
        assert_eq!(apply, 4, "four_state={four_state}: {profile:?}");
        verify_differential(source, four_state, &[15, 2000]);
    }
}

/// One physical clock, including a sensed opposite edge that writes a settle
/// input (`rst`) via a `Pending` domain, and a retained value feeding a
/// deferred datapath. Because `negedge clk` mutates `rst` without settling
/// first, the eager latch slice must stay active; unchanged pass boundaries
/// still reuse it while `clock_data` and `two_clocks` stay conservative.
#[test]
fn single_clock_reuses_only_unchanged_eager_settles() {
    let source = r#"
`timescale 1ns/1ns
module top;
  bit clk, rst=1;
  bit [15:0] q=1, held, x;
  int unsigned n;
  always #5 clk = ~clk;
  always @(negedge clk) if (rst) rst <= 0;
  always_latch if (q[0] && !rst) held = q;
  always_comb begin
    x = held ^ q;
    for (int i = 0; i < 8; ++i)
        x = {x[12:0], x[15:13]} + (q ^ i[15:0]);
  end
  always @(posedge clk) if (!rst) begin
    q <= x ^ (n[0] ? 16'hac13 : 16'h9d14);
    n <= n + 1;
    if (n == 63) begin
      $display("%h %h %h", q, held, x);
      $finish;
    end
  end
endmodule
"#;
    let clock_data = source.replace("if (q[0] && !rst)", "if (q[0] && !rst && clk)");
    let two_clocks = source.replace("bit clk,", "bit clk2, clk,").replace(
        "always @(negedge clk)",
        "always #7 clk2 = ~clk2; always @(negedge clk2)",
    );
    for four_state in [false, true] {
        for sv in [source, clock_data.as_str(), two_clocks.as_str()] {
            verify_differential(sv, four_state, &[12, 55, 250, 1500]);
        }
    }

    let (profile, _) = run_profiled(source, false, 1500);
    let full = profile.count(ActivationKind::Settle, "dirty", "").unwrap();
    let inputs = profile
        .count(ActivationKind::Settle, "dirty: inputs", "")
        .unwrap();
    let eager = profile
        .count(ActivationKind::EagerSettle, "dirty", "")
        .unwrap();
    assert_eq!(full, inputs);
    // `posedge` and `negedge` both dirty `settle_reads`, so eager runs once
    // per edge (~129) rather than also repeating at every process-phase pass.
    assert!((126..=132).contains(&eager), "{eager} eager settles");
    // Additional clocks and clocks used as data stay conservative.
    for sv in [&clock_data, &two_clocks] {
        let (profile, _) = run_profiled(sv, false, 1500);
        let guarded = profile
            .count(ActivationKind::EagerSettle, "dirty", "")
            .unwrap();
        assert!(guarded >= 2 * eager - 5, "{guarded} vs {eager}");
    }
}

/// When every writer of settle inputs settles before writing (no other domain,
/// kernel, or clock mutates `settle_reads` while a settle is pending), the
/// eager slice is redundant and omitted entirely while keeping exact semantics.
#[test]
fn settle_before_write_schedule_omits_redundant_eager_settle() {
    let source = r#"
`timescale 1ns/1ns
module top;
  bit clk, rst=1;
  bit [15:0] q=1, held, x;
  int unsigned n;
  always #5 clk = ~clk;
  always @(negedge clk) if (rst) rst <= 0;
  always_latch if (q[0]) held = q;
  always_comb begin
    x = held ^ q;
    for (int i = 0; i < 8; ++i)
        x = {x[12:0], x[15:13]} + (q ^ i[15:0]);
  end
  always @(posedge clk) if (!rst) begin
    q <= x ^ (n[0] ? 16'hac13 : 16'h9d14);
    n <= n + 1;
    if (n == 63) begin
      $display("%h %h %h", q, held, x);
      $finish;
    end
  end
endmodule
"#;
    let single_edge = r#"
`timescale 1ns/1ns
module top;
  bit clk;
  bit [15:0] q=1, held, x;
  int unsigned n;
  always #5 clk = ~clk;
  always_latch if (q[0]) held = q;
  always_comb begin
    x = held ^ q;
    for (int i = 0; i < 8; ++i)
        x = {x[12:0], x[15:13]} + (q ^ i[15:0]);
  end
  always @(posedge clk) begin
    q <= x ^ (n[0] ? 16'hac13 : 16'h9d14);
    n <= n + 1;
    if (n == 63) begin
      $display("%h %h %h", q, held, x);
      $finish;
    end
  end
endmodule
"#;
    // Negative control: `negedge clk` mutates `en` (a settle input) without
    // settling first, so the latch MUST still run eagerly after `posedge clk`.
    let negedge_mutates_latch_input = r#"
`timescale 1ns/1ns
module top;
  bit clk, en = 1;
  bit [15:0] q = 1, held, x;
  int unsigned n;
  always #5 clk = ~clk;
  always @(negedge clk) en <= ~en;
  always_latch if (en) held = q;
  always_comb begin
    x = held ^ q;
    for (int i = 0; i < 8; ++i)
        x = {x[12:0], x[15:13]} + (q ^ i[15:0]);
  end
  always @(posedge clk) begin
    q <= x ^ (n[0] ? 16'hac13 : 16'h9d14);
    n <= n + 1;
    if (n == 63) begin
      $display("%h %h %h", q, held, x);
      $finish;
    end
  end
endmodule
"#;
    let startup_gated_comb = r#"
`timescale 1ns/1ns
module top;
  bit clk;
  bit [15:0] q = 1, x, y;
  int unsigned n;
  always #5 clk = ~clk;
  initial q = 16'h1234;
  always_comb begin
    if (q[0]) y = q;
    x = y ^ q;
    for (int i = 0; i < 8; ++i)
        x = {x[12:0], x[15:13]} + (q ^ i[15:0]);
  end
  always @(posedge clk) begin
    q <= x ^ (n[0] ? 16'hac13 : 16'h9d14);
    n <= n + 1;
    if (n == 63) begin
      $display("%h %h %h", q, y, x);
      $finish;
    end
  end
endmodule
"#;
    for four_state in [false, true] {
        for sv in [
            source,
            single_edge,
            startup_gated_comb,
            negedge_mutates_latch_input,
        ] {
            verify_differential(sv, four_state, &[12, 55, 250, 1500]);
        }
    }
    for sv in [source, single_edge, startup_gated_comb] {
        let (profile, _) = run_profiled(sv, false, 1500);
        let eager = profile
            .count(ActivationKind::EagerSettle, "dirty", "")
            .unwrap_or(0);
        let requests = profile
            .count(
                ActivationKind::EagerSettle,
                "requests",
                "domains: after domains",
            )
            .unwrap_or(0);
        let eval_apply = profile
            .count(ActivationKind::Domain, "eval_apply", "clk")
            .unwrap_or(0);
        let eval_only = profile
            .count(ActivationKind::Domain, "eval_only", "clk")
            .unwrap_or(0);
        let apply = profile
            .count(ActivationKind::Domain, "apply", "clk")
            .unwrap_or(0);
        assert_eq!(eager, 0, "expected redundant eager settle to be omitted");
        assert_eq!(requests, 0, "expected no eager settle dispatch");
        assert!(
            eval_apply >= 60,
            "expected termination guard to keep eval_apply fast path, got {eval_apply}"
        );
        assert_eq!(eval_only, 1, "expected only the terminating cycle to split");
        assert_eq!(apply, 0, "expected terminating cycle to stop before apply");
    }
    let (profile, _) = run_profiled(negedge_mutates_latch_input, false, 1500);
    let eager = profile
        .count(ActivationKind::EagerSettle, "dirty", "")
        .unwrap_or(0);
    assert!(
        eager >= 63,
        "expected eager settle to be preserved when negedge mutates settle input, got {eager}"
    );
}
