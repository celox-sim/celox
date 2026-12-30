#[test]
fn mixed_active_and_nba_clock_inputs_preserve_both_edges() {
    let source = r#"`timescale 1ns/1ns
module Top;
    bit clk = 0, enable = 1, active_value = 0;
    bit [7:0] edges = 0;
    wire first = clk & enable;
    wire second = first ^ active_value;
    always #1 clk = !clk;
    always @(posedge clk) enable <= 0;
    always @(posedge first) active_value = 1;
    always @(posedge second) edges = edges + 1;
    initial begin #2; if (edges != 2) $fatal(1, "lost repeated edge"); $finish; end
endmodule"#;
    for four_state in [false, true] {
        let mut simulation = crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("repeated-active.sv"))],
            "Top",
        )
        .four_state(four_state)
        .scheduler_mode(crate::SchedulerMode::DifferentialRuns)
        .build_native()
        .unwrap();
        simulation.run_until(3).unwrap();
        assert!(simulation.is_finished());
        let edges = simulation.signal("edges");
        assert_eq!(simulation.get(edges), num_bigint::BigUint::from(2u8));
        #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
        assert!(
            simulation.scheduler_stats().compiled_slots > 0,
            "{:?}",
            simulation.scheduler_stats()
        );
    }
}

/// With a partitioned settle, a process's edge wait is checked only when
/// a signal it watches changed, whoever changed it: a clock toggled by a
/// delay process, a register, an asynchronous reset, combinational logic.
/// Every waiter wakes as in the reference scheduler.
#[test]
fn partitioned_settle_wait_flags_wake_every_waiter() {
    let source = r#"`timescale 1ns/1ns
module Top;
    bit clk = 0;
    bit rst_n = 0;
    bit [7:0] count = 0;
    bit [7:0] twice_seen = 0;
    bit [7:0] odd_seen = 0;
    bit [7:0] resets = 0;
    wire [7:0] twice = count + count;
    wire odd = count[0];
    always #1 clk = !clk;
    initial begin #3; rst_n = 1; #20; rst_n = 0; #4; rst_n = 1; end
    always @(posedge clk or negedge rst_n) if (!rst_n) count = 0; else count = count + 1;
    always @(twice) twice_seen = twice_seen + 1;
    always @(posedge odd) odd_seen = odd_seen + 1;
    always @(negedge rst_n) resets = resets + 1;
    initial begin #40; $finish; end
endmodule"#;
    let run = |partitioned: bool| {
        let builder = crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("wait-flags.sv"))],
            "Top",
        )
        .scheduler_mode(crate::SchedulerMode::Differential);
        let builder = if partitioned {
            builder
                .settle_partition(crate::SettlePartition::Always)
                .settle_check(true)
        } else {
            builder.disable_pass(crate::SirPass::PartitionedSettle)
        };
        let mut simulation = builder.build_native().unwrap();
        simulation.run_until(41).unwrap();
        assert!(simulation.is_finished());
        let stats = simulation.scheduler_stats();
        assert_eq!(stats.unchecked, None, "{stats:?}");
        assert!(stats.checked_steps > 0, "{stats:?}");
        #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
        assert!(stats.compiled_slots > 0, "{stats:?}");
        ["count", "twice_seen", "odd_seen", "resets"].map(|name| {
            let signal = simulation.signal(name);
            simulation.get(signal)
        })
    };
    let partitioned = run(true);
    assert_eq!(partitioned, run(false));
    assert!(
        partitioned
            .iter()
            .all(|value| *value != num_bigint::BigUint::ZERO),
        "{partitioned:?}"
    );
}

#[test]
fn interleaved_wait_flags_wake_only_the_matching_processes() {
    let mut source = String::from(
        "`timescale 1ns/1ns\nmodule Top; bit a; bit [7:0] data;
         initial begin #2; a = 1; #2; data = 1; #2; a = 0; data = 0; #2; a = 1; #1; $finish; end\n",
    );
    // Alternate the two sensitivity lists across a full word and a tail.
    for i in 0..11 {
        let input = if i % 2 == 0 { "a" } else { "data" };
        let factor = 2 * i + 3;
        source.push_str(&format!(
            "wire [7:0] signal_{i} = {input} * {factor};
             int hits_{i}; initial forever begin @(signal_{i}); hits_{i}++; end\n"
        ));
    }
    source.push_str("endmodule");
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source.as_str(), std::path::Path::new("wait-subset.sv"))],
        "Top",
    )
    .settle_partition(crate::SettlePartition::Always)
    .settle_check(true)
    .scheduler_mode(crate::SchedulerMode::Differential)
    .build_native()
    .unwrap();
    let flags = sim
        .program()
        .runtime_schema
        .settle_partitions
        .as_ref()
        .unwrap();
    assert!(flags.waits > 8);
    sim.run_until(10).unwrap();
    assert!(sim.is_finished());
    for i in 0..11 {
        let expected = if i % 2 == 0 { 3u8 } else { 2 };
        assert_eq!(sim.get(sim.signal(&format!("hits_{i}"))), expected.into());
    }
    let stats = sim.scheduler_stats();
    assert_eq!(stats.unchecked, None, "{stats:?}");
    assert!(stats.checked_steps > 0, "{stats:?}");
    #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
    assert!(stats.compiled_slots > 0, "{stats:?}");
}

#[test]
fn unknown_then_known_clock_counts_both_four_state_posedges() {
    for four_state in [false, true] {
        let expected = if four_state { 2 } else { 1 };
        let source = format!(
            r#"`timescale 1ns/1ns
module Top;
    bit clk = 0;
    logic enable = 1'bx;
    bit [7:0] edges = 0;
    wire gated = clk & enable;
    always #1 clk = !clk;
    always @(posedge clk) enable = 1;
    always @(posedge gated) edges = edges + 1;
    initial begin #2; if (edges != {expected}) $fatal(1, "bad unknown edges"); $finish; end
endmodule"#
        );
        let mut simulation = crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("unknown-active.sv"))],
            "Top",
        )
        .four_state(four_state)
        .scheduler_mode(crate::SchedulerMode::DifferentialRuns)
        .build_native()
        .unwrap();
        simulation.run_until(3).unwrap();
        assert!(simulation.is_finished());
        let edges = simulation.signal("edges");
        assert_eq!(
            simulation.get(edges),
            num_bigint::BigUint::from(expected as u8)
        );
        #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
        if four_state {
            assert!(
                simulation.scheduler_stats().compiled_slots > 0,
                "{:?}",
                simulation.scheduler_stats()
            );
        }
    }
}

/// A domain a carried NBA edge triggers still executes when the process
/// the publication woke first resumes in the inactive region (IEEE
/// 1800-2023 4.4-4.5, 9.4.2): the edge keeps its approval through the
/// process phase's inactive filter, whose baseline has moved on.
#[test]
fn carried_edge_survives_an_inactive_resume() {
    let source = r#"`timescale 1ns/1ns
module Top(output logic [2:0] q_o, output logic [7:0] seen_o);
    bit clk = 0, div = 0; bit [2:0] q = 0; int seen = 99;
    always #5 clk = ~clk;
    always_ff @(posedge clk) div <= ~div;
    always_ff @(posedge div) q <= q + 3'd1;
    initial begin @(posedge div); #0; seen = q; end
    assign q_o = q; assign seen_o = seen[7:0];
endmodule"#;
    let mut reference = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("carried-inactive.sv"))],
        "Top",
    )
    .scheduler_mode(crate::SchedulerMode::Reference)
    .build_interpreter()
    .unwrap();
    reference.run_until(42).unwrap();
    let q = reference.signal("q_o");
    assert_eq!(reference.get(q), num_bigint::BigUint::from(2u8));
    let seen = reference.signal("seen_o");
    assert_eq!(reference.get(seen), num_bigint::BigUint::from(0u8));
    let mut compiled = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("carried-inactive.sv"))],
        "Top",
    )
    .build_native()
    .unwrap();
    compiled.run_until(42).unwrap();
    let q = compiled.signal("q_o");
    assert_eq!(compiled.get(q), num_bigint::BigUint::from(2u8));
}

/// A process resumed after an NBA publication that queues a nonblocking
/// assignment firing no domain still publishes it in the same time slot
/// (IEEE 1800-2023 4.4-4.5): the sampler at the next slot reads both
/// increments of `x`, from the rising and falling edges of `div`.
#[test]
fn resumed_process_nonblocking_assignment_publishes_without_a_domain() {
    let source = r#"`timescale 1ns/1ns
module Top(output logic [7:0] sx_o, output logic [7:0] q_o);
    bit clk = 0, div = 0; bit [7:0] x = 0, q = 0, sx = 0;
    always #5 clk = ~clk;
    always_ff @(posedge clk) div <= ~div;
    always_ff @(posedge div) q <= q + 8'd1;
    initial forever begin @(div); x <= x + 8'd1; end
    initial begin #16 sx = x; end
    assign sx_o = sx; assign q_o = q;
endmodule"#;
    for mode in [
        crate::SchedulerMode::Reference,
        crate::SchedulerMode::Compiled,
    ] {
        let mut simulation = crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("resumed-nba.sv"))],
            "Top",
        )
        .scheduler_mode(mode)
        .build_native()
        .unwrap();
        simulation.run_until(17).unwrap();
        let sx = simulation.signal("sx_o");
        assert_eq!(
            simulation.get(sx),
            num_bigint::BigUint::from(2u8),
            "{mode:?}"
        );
    }
}

/// Regression for banked explicit-feedback flip-flops (`q <= en ? d : q`):
/// when a clock domain evaluates twice before NBA publication (via `#0`), a
/// second edge with `en == 0` must publish its sampled hold value (`0`) over
/// the first edge's staged `d == 1`.
#[test]
fn banked_feedback_preserves_sampled_hold_across_repeated_deferred_edges() {
    let source = r#"`timescale 1ns/1ns
module Top(output logic [63:0] q_o);
    bit clk = 0;
    bit en = 0;
    bit [63:0] d = 64'd0;
    bit [63:0] q = 64'd0;
    always_ff @(posedge clk) q <= en ? d : q;
    initial begin
        #1;
        en = 1;
        d = 64'd1;
        clk = 1;
        #0;
        clk = 0;
        en = 0;
        #0;
        clk = 1;
        #1;
        $finish;
    end
    assign q_o = q;
endmodule"#;
    for mode in [
        crate::SchedulerMode::Reference,
        crate::SchedulerMode::Compiled,
    ] {
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("banked-reeval-hold.sv"))],
            "Top",
        )
        .scheduler_mode(mode)
        .build_native()
        .unwrap();
        sim.run_until(5).unwrap();
        let q = sim.signal("q_o");
        assert_eq!(
            sim.get(q),
            num_bigint::BigUint::from(0u64),
            "second deferred edge hold must overwrite first staged write ({mode:?})"
        );
    }
}

/// Regression for cross-event blocking/procedural writers targeting a 64-bit
/// explicit-feedback flip-flop: simultaneous edges sampling `en == 0` must
/// still publish the sampled old value rather than leaving the other event's
/// blocking write in place.
#[test]
fn banked_feedback_excludes_cross_event_blocking_writer() {
    let source = r#"`timescale 1ns/1ns
module Top(output logic [63:0] q_o);
    bit clk1 = 0;
    bit clk2 = 0;
    bit en = 0;
    bit [63:0] d = 64'hdeadbeef;
    bit [63:0] q = 64'd0;
    always @(posedge clk1) q <= en ? d : q;
    always @(posedge clk2) begin
        $display("blocking write");
        q = 64'd42;
    end
    initial begin
        #1;
        clk1 = 1;
        clk2 = 1;
        #1;
        $finish;
    end
    assign q_o = q;
endmodule"#;
    for mode in [
        crate::SchedulerMode::Reference,
        crate::SchedulerMode::Compiled,
    ] {
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(
                source,
                std::path::Path::new("banked-cross-event-blocking.sv"),
            )],
            "Top",
        )
        .scheduler_mode(mode)
        .build_native()
        .unwrap();
        sim.run_until(5).unwrap();
        let q = sim.signal("q_o");
        assert_eq!(
            sim.get(q),
            num_bigint::BigUint::from(0u64),
            "NBA sampled hold must overwrite simultaneous blocking write ({mode:?})"
        );
    }
}

/// Regression for two independent events writing the exact same 64-bit
/// explicit-feedback expression (`q <= en ? d : q`): if `clk1` stages `1`
/// with `en == 1` and `#0` triggers `clk2` with `en == 0` before NBA
/// publication, `clk2` must stage its sampled hold value (`0`) via the shared
/// cross-event pending flag so `0` is committed.
#[test]
fn banked_feedback_preserves_sampled_hold_across_independent_identical_events() {
    let source = r#"`timescale 1ns/1ns
module Top(output logic [63:0] q_o);
    bit clk1 = 0;
    bit clk2 = 0;
    bit en = 0;
    bit [63:0] d = 64'd0;
    bit [63:0] q = 64'd0;
    always @(posedge clk1) q <= en ? d : q;
    always @(posedge clk2) q <= en ? d : q;
    initial begin
        #1;
        en = 1;
        d = 64'd1;
        clk1 = 1;
        #0;
        en = 0;
        clk2 = 1;
        #1;
        $finish;
    end
    assign q_o = q;
endmodule"#;
    for mode in [
        crate::SchedulerMode::Reference,
        crate::SchedulerMode::Compiled,
    ] {
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(
                source,
                std::path::Path::new("banked-cross-event-identical-hold.sv"),
            )],
            "Top",
        )
        .scheduler_mode(mode)
        .build_native()
        .unwrap();
        sim.run_until(5).unwrap();
        let q = sim.signal("q_o");
        assert_eq!(
            sim.get(q),
            num_bigint::BigUint::from(0u64),
            "second independent event hold must overwrite first event's staged write ({mode:?})"
        );
    }
}
