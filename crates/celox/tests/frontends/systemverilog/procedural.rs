use super::*;

#[test]
fn consecutive_edges_see_blocking_writes_before_nba() {
    for action in [
        "",
        "$display(\"active\");",
        "if (!skip) assert final (0) else $fatal(1,\"stale\");",
    ] {
        let source = format!(
            r#"`timescale 1ns/1ns
            module Top(output int active_count, nba_count);
                bit clk, skip;
                initial begin
                    #1 clk = 1;
                    #0 clk = 0;
                    skip = 1;
                    #0 clk = 1;
                end
                always_ff @(posedge clk) begin
                    {action}
                    active_count = active_count + 1;
                    nba_count <= nba_count + 1;
                end
            endmodule"#
        );
        // A second edge in the inactive region sees the blocking
        // count immediately. Both NBA assignments still sample zero.
        fn check<B: celox::SimBackend>(mut sim: celox::Simulation<B>) {
            sim.run_until(2).unwrap();
            assert_eq!(sim.get(sim.signal("active_count")), BigUint::from(2u8));
            assert_eq!(sim.get(sim.signal("nba_count")), BigUint::from(1u8));
        }
        for four_state in [false, true] {
            let build = || {
                celox::Simulation::from_sv_sources(
                    vec![(&source, Path::new("consecutive.sv"))],
                    "Top",
                )
                .four_state(four_state)
            };
            check(build().build_cranelift().unwrap());
            check(build().build_native().unwrap());
            check(build().build_interpreter().unwrap());
            check(build().build_tiered().unwrap());
            check(build().build_wasm().unwrap());
        }
    }
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn native_merged_optimization_preserves_large_and_wide_array_boundaries() {
    for width in [58, 65, 129] {
        let source = format!(
            r#"
            module Top(input logic [7:0] index, output logic [{top}:0] y);
                function [{width}:0] identity(input logic [7:0] selected);
                    logic [{top}:0] words[{top}:0];
                    for (integer i=0; i<{width}; i=i+1) begin
                        words[i]='0;
                        words[i][i]=1'b1;
                    end
                    identity[{top}:0]=words[selected];
                endfunction
                assign y=identity(index);
            endmodule
            "#,
            top = width - 1,
        );
        for four_state in [false, true] {
            for level in [
                celox::OptLevel::O0,
                celox::OptLevel::O1,
                celox::OptLevel::O2,
            ] {
                let mut sim = Simulator::from_sv_sources(
                    vec![(&source, Path::new("native_array_boundaries.sv"))],
                    "Top",
                )
                .four_state(four_state)
                .opt_level(level)
                .build_native()
                .unwrap();
                let index = sim.signal("index");
                let y = sim.signal("y");
                for bit in 0..width {
                    sim.modify(|io| io.set(index, bit as u32)).unwrap();
                    assert_eq!(
                        sim.get(y),
                        BigUint::from(1u8) << bit,
                        "width={width}, four_state={four_state}, level={level:?}, bit={bit}",
                    );
                }
            }
        }
    }
}

sv_backends! {
    // A `break` in a named block that a `disable` names leaves the whole
    // multidimensional foreach, as one outside the block does (IEEE
    // 1800-2023 9.6.2, 12.8). Icarus 13.0 leaves only the innermost
    // dimension, so the case is not a shared one.
    fn disable_block_keeps_foreach_break(sim) {
        @setup { let source = r#"
module Top(output int count);
  int m[2][3];
  initial begin
    foreach (m[i, j]) begin : body
      if (j == 2) disable body;
      count++;
      if (i == 0 && j == 1) break;
    end
  end
endmodule
"#; }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("disable_block_keeps_foreach_break.sv"))], "Top");
        sim.run_until(0).unwrap();
        assert_eq!(sim.get(sim.signal("count")), 2u32.into());
    }
    fn disable_from_a_task_fork_resumes_after_the_enclosing_block(sim) {
        @setup { let source = r#"
module Top(output int continued, output int late);
  timeunit 1ps / 1ps;
  bit trigger;
  task worker;
    begin : work
      fork
        begin #5; late++; end
        begin @(trigger); disable work; late++; end
      join
      late++;
    end
    continued++;
  endtask
  initial repeat (2) worker();
  initial begin #2 trigger = 1; #2 trigger = 0; end
endmodule
"#; }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("task_fork_disable.sv"))], "Top");
        sim.run_until(10).unwrap();
        assert_eq!(sim.get(sim.signal("continued")), 2u32.into());
        assert_eq!(sim.get(sim.signal("late")), 0u32.into());
    }

    // A sibling `disable` that runs before the fork branch it names has
    // started finds a block that is not executing, so it has no effect and
    // the branch then runs (IEEE 1800-2023 9.6.2). The order in which the
    // branches of a fork start is not specified (4.7), and Icarus 13.0 ends
    // the branch instead, so the case is not a shared one.
    fn disable_before_fork_branch_starts_has_no_effect(sim) {
        @setup { let source = r#"
`timescale 1ns/1ns
module Top(output int ran, output int late);
  initial begin
    fork
      disable second;
      begin : second
        ran = 1;
        #5;
        late = 1;
      end
    join
  end
endmodule
"#; }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("disable_before_fork_branch_starts_has_no_effect.sv"))], "Top");
        sim.run_until(10).unwrap();
        assert_eq!(sim.get(sim.signal("ran")), 1u32.into());
        assert_eq!(sim.get(sim.signal("late")), 1u32.into());
    }

}

sv_backends! {
    fn real_for_loop_without_progress_reports_an_error(sim) {
        // A step below the precision of the variable leaves its bits as they
        // are, so the loop would never end.
        @setup { let source = r#"
            module Top(input bit clk, output int q);
                real r;
                always_ff @(posedge clk) begin
                    q = 0;
                    for (r = 1e20; r < 1e21; r = r + 1) q = q + 1;
                end
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("real_loop_stall.sv"))], "Top");
        let clk = sim.event("clk");
        let error = sim.tick(clk).unwrap_err().to_string();
        assert!(error.contains("Non-progressing for loop"), "{error}");
    }
}

sv_backends! {
    fn shortreal_for_loop_without_progress_reports_an_error(sim) {
        @setup { let source = r#"
            module Top(input bit clk, output int q);
                shortreal r;
                always_ff @(posedge clk) begin
                    q = 0;
                    for (r = 16777216.0; r < 16777232.0; r = r + 1.0) q = q + 1;
                end
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("shortreal_loop_stall.sv"))], "Top");
        let clk = sim.event("clk");
        let error = sim.tick(clk).unwrap_err().to_string();
        assert!(error.contains("Non-progressing for loop"), "{error}");
    }
}

sv_backends! {
    fn static_function_real_storage_restores_checkpoint(sim) {
        @setup { let source = r#"
            module Top(input bit clk, output logic [63:0] value);
                function real step();
                    static real saved = 0.25;
                    saved += 0.5;
                    return saved;
                endfunction
                always_ff @(posedge clk) value <= $realtobits(step());
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("static_checkpoint.sv"))], "Top").four_state(true);
        let clk = sim.event("clk");
        let value = sim.signal("value");
        sim.tick(clk).unwrap();
        assert_eq!(sim.get(value), num_bigint::BigUint::from(0.75f64.to_bits()));
        let checkpoint = sim.checkpoint().unwrap();
        sim.tick(clk).unwrap();
        let next = sim.get(value);
        assert_eq!(next, num_bigint::BigUint::from(1.25f64.to_bits()));
        sim.restore(&checkpoint).unwrap();
        sim.tick(clk).unwrap();
        assert_eq!(sim.get(value), next);
    }
}

/// Two `always @*` blocks that use a module-level variable as their loop
/// index (#2129). Each block's writes to `j` wake the other, which reads it
/// (IEEE 1800-2023 9.4.2.2); whether they settle depends on the permitted
/// Active-region interleaving (4.7).
const SHARED_INDEX: &str = r#"`timescale 1ns/1ns
module top;
  reg [3:0] a = 4'b0000;
  reg [3:0] b = 4'b0000;
  reg any_a, any_b;
  integer j;
  always @(*) begin
    any_a = 1'b0;
    for (j = 0; j < 4; j = j + 1) any_a = any_a | a[j];
  end
  always @(*) begin
    any_b = 1'b0;
    for (j = 0; j < 4; j = j + 1) any_b = any_b | b[j];
  end
  initial begin
    #1 a = 4'b0100;
    #1 b = 4'b0010;
    #1 $display("%b %b", any_a, any_b);
    $finish;
  end
endmodule
"#;

fn shared_index(source: &str, temporary: bool) -> Result<celox::Simulation, celox::SimulatorError> {
    celox::Simulation::from_sv_sources(vec![(source, Path::new("shared.sv"))], "top")
        .shared_always_temporary(temporary)
        .build()
}

fn display_lines(sim: &mut celox::Simulation) -> Vec<String> {
    sim.drain_runtime_events()
        .into_iter()
        .filter_map(|event| match event {
            celox::RuntimeEvent::Display { message } => {
                Some(String::from_utf8_lossy(&message).into_owned())
            }
            _ => None,
        })
        .collect()
}

/// The time the blocks keep waking each other, and both blocks.
fn assert_does_not_settle(mut sim: celox::Simulation) {
    let error = sim.run_until(10).unwrap_err().to_string();
    assert!(error.contains("does not settle"), "{error}");
    assert!(error.contains("shared.sv:7:"), "{error}");
    assert!(error.contains("shared.sv:11:"), "{error}");
}

#[test]
fn level_blocks_sharing_an_isolated_loop_index_can_settle() {
    // 4.7 permits other Active work between the body and the next @* wait.
    // Shared storage and event notifications remain; this is not privatization.
    for (four_state, mode) in [false, true].into_iter().flat_map(|four_state| {
        [
            celox::SchedulerMode::Compiled,
            celox::SchedulerMode::Differential,
            celox::SchedulerMode::DifferentialRuns,
        ]
        .map(move |mode| (four_state, mode))
    }) {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(SHARED_INDEX, Path::new("shared.sv"))], "top")
                .four_state(four_state)
                .scheduler_mode(mode)
                .build()
                .unwrap();
        assert!(sim.warnings().is_empty());
        sim.run_until(10).unwrap();
        assert!(
            sim.scheduler_stats().compiled_slots > 0,
            "{mode:?} four_state={four_state}: {:?}",
            sim.scheduler_stats()
        );
        assert_eq!(display_lines(&mut sim), ["1 1"]);
        let j = sim.signal("j");
        assert_eq!(sim.get(j), BigUint::from(4u8));
    }
}

#[test]
fn shared_always_rearms_before_flip_flop_nba_updates() {
    let source = SHARED_INDEX
        .replace("reg any_a, any_b;", "reg any_a, any_b; reg clk=0;")
        .replace("#1 a = 4'b0100;", "#1 a = 4'b0100; clk=1;")
        .replace("#1 b = 4'b0010;", "")
        .replace(
            "  initial begin",
            "  always @(posedge clk) b <= 4'b0010;\n  initial begin",
        );
    for (four_state, mode) in [false, true].into_iter().flat_map(|four_state| {
        [
            celox::SchedulerMode::Compiled,
            celox::SchedulerMode::Differential,
            celox::SchedulerMode::DifferentialRuns,
        ]
        .map(move |mode| (four_state, mode))
    }) {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(&source, Path::new("shared-nba.sv"))], "top")
                .four_state(four_state)
                .scheduler_mode(mode)
                .build()
                .unwrap();
        sim.run_until(10).unwrap();
        assert!(
            sim.scheduler_stats().compiled_slots > 0,
            "{mode:?} four_state={four_state}: {:?}",
            sim.scheduler_stats()
        );
        assert_eq!(display_lines(&mut sim), ["1 1"]);
    }
}

#[test]
fn shared_always_runs_at_time_zero_in_two_state_mode() {
    // Regression for #4439: `always @*` blocks converted to repeating processes
    // (for example because they share a loop index) must still run once at
    // time zero in two-state mode, matching `lower_comb_process`.
    let source = r#"`timescale 1ns/1ns
module top;
  reg q = 1'b0;
  wire [1:0] indic = {1'b0, ~q};
  wire [1:0] o_rdy = {1'b0, ~q};
  wire [1:0] rsp_id = 2'b00;
  wire [1:0] rsp_err = 2'b00;
  reg sel_rdy, sel_err;
  integer j;

  always @(*) begin : p1
    sel_rdy = 1'b0;
    for (j = 0; j < 2; j = j + 1) begin
      sel_rdy = sel_rdy | (indic[j] & o_rdy[j]);
    end
  end

  always @(*) begin : p2
    sel_err = 1'b0;
    for (j = 0; j < 2; j = j + 1) begin
      sel_err = sel_err | (rsp_id[j] & rsp_err[j]);
    end
  end

  initial begin
    #1 $display("%b %b", sel_rdy, sel_err);
    $finish;
  end
endmodule
"#;
    for mode in [
        celox::SchedulerMode::Compiled,
        celox::SchedulerMode::Differential,
        celox::SchedulerMode::DifferentialRuns,
    ] {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(source, Path::new("shared-t0.sv"))], "top")
                .four_state(false)
                .scheduler_mode(mode)
                .build()
                .unwrap();
        assert!(sim.warnings().is_empty());
        sim.run_until(10).unwrap();
        assert!(
            sim.scheduler_stats().compiled_slots > 0,
            "{mode:?}: {:?}",
            sim.scheduler_stats()
        );
        assert_eq!(display_lines(&mut sim), ["1 0"], "{mode:?}");
    }
}

#[test]
fn shared_always_active_continuations_survive_stop() {
    let source = SHARED_INDEX.replace("endmodule", "initial #1 $stop;\nendmodule");
    for four_state in [false, true] {
        let build = || {
            celox::Simulation::from_sv_sources(vec![(&source, Path::new("shared-stop.sv"))], "top")
                .four_state(four_state)
                .build()
                .unwrap()
        };
        let mut sim = build();
        sim.run_until(10).unwrap();
        assert!(sim.is_stopped());
        sim.run_until(10).unwrap();
        assert_eq!(display_lines(&mut sim), ["1 1"]);
    }
}

#[test]
fn shared_always_temporary_runs_each_block_with_its_own_index() {
    // Icarus 13 prints `1 1`: it does not wake a block on the other's writes.
    for four_state in [false, true] {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(SHARED_INDEX, Path::new("shared.sv"))], "top")
                .four_state(four_state)
                .shared_always_temporary(true)
                .build()
                .unwrap();
        // The deviation is always reported when it applies.
        assert_eq!(sim.warnings().len(), 1, "{:?}", sim.warnings());
        sim.run_until(10).unwrap();
        assert_eq!(display_lines(&mut sim), ["1 1"], "four_state={four_state}");
    }
    let sim = shared_index(SHARED_INDEX, true).unwrap();
    let warnings: Vec<String> = sim.warnings().iter().map(ToString::to_string).collect();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("`j`"), "{warnings:?}");
    assert!(warnings[0].contains("shared.sv:7"), "{warnings:?}");
    assert!(warnings[0].contains("shared.sv:11"), "{warnings:?}");
}

#[test]
fn shared_always_temporary_keeps_the_standard_when_it_would_show() {
    let allow = true;
    for (what, source) in [
        (
            "another reader",
            SHARED_INDEX.replace("  initial begin\n", "  wire [31:0] q = j;\n  initial begin\n"),
        ),
        (
            "a read before the write",
            SHARED_INDEX.replace(
                "    any_b = 1'b0;\n",
                "    any_b = j[0];\n",
            ),
        ),
        (
            "a hierarchical reader",
            SHARED_INDEX.replace("module top;", "module dut;").replace(
                "endmodule\n",
                "endmodule\nmodule top;\n  dut d();\n  initial #5 $display(\"%0d\", d.j);\nendmodule\n",
            ),
        ),
    ] {
        let sim = shared_index(&source, allow).unwrap();
        assert!(sim.warnings().is_empty(), "{what}");
        assert_does_not_settle(sim);
    }
}

#[test]
fn always_comb_blocks_may_not_share_a_variable() {
    let source = SHARED_INDEX.replace("always @(*)", "always_comb");
    let error = match shared_index(&source, true) {
        Ok(_) => panic!("always_comb restricts a variable to one process"),
        Err(error) => error.to_string(),
    };
    assert!(
        error.contains("multiple variable drivers for `j`"),
        "{error}"
    );
    assert!(error.contains("shared.sv:7"), "{error}");
    assert!(error.contains("shared.sv:11"), "{error}");
}

#[test]
fn a_scheduled_queue_writer_still_conflicts_with_always_ff() {
    let source = r#"
        module Top(input bit clk);
            int q[$];
            bit pending;
            always_ff @(posedge clk) q.push_back(42);
            always @(posedge clk) pending <= 1;
            always @(negedge clk) if (pending) begin
                void'(q.pop_front());
                pending <= 0;
            end
        endmodule"#;
    let Err(error) =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("exclusive_queue.sv"))], "Top")
            .build_native()
    else {
        panic!("accepted a second writer to a queue written by always_ff");
    };
    assert!(
        error
            .to_string()
            .contains("multiple variable drivers for `q`"),
        "{error}"
    );
}

/// Processes that write bits of a variable through selects indexed by the
/// variables of `for` loops, next to other drivers of its other bits. A
/// process drives the bits it may write, those a select takes in the loop's
/// iterations (IEEE 1800-2023 6.5, 12.7.1). Verilator 5.054 prints the same.
const LOOP_SELECT_DRIVERS: &str = r#"`timescale 1ns/1ns
module top;
  logic clk = 0;
  logic [7:0] a = 8'ha5, b = 8'h0f;
  logic [7:0] v, w, q;
  logic [15:0] n;
  always_comb for (int i = 0; i < 4; i++) v[i] = a[i];
  assign v[7:4] = ~a[7:4];
  always_comb for (int i = 0; i < 4; i++) w[2 * i] = a[i];
  always_comb for (int i = 0; i < 4; i++) w[2 * i + 1] = b[i];
  always_comb for (int i = 1; i >= 0; i--) for (int j = 0; j < 4; j++) n[i * 4 + j] = a[j + 4 - i * 4];
  assign n[15:8] = 8'hc3;
  always_ff @(posedge clk) q[7:4] <= ~a[7:4];
  always_ff @(posedge clk) for (int i = 0; i < 4; i++) q[i] <= a[i];
  initial begin
    #1 $display("%h %h %h", v, w, n);
    clk = 1;
    #1 $display("%h", q);
    a = 8'h3c;
    clk = 0;
    #1 clk = 1;
    #1 $display("%h %h %h %h", v, w, n, q);
  end
endmodule
"#;

#[test]
fn loop_selects_drive_the_bits_of_their_iterations() {
    for four_state in [false, true] {
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(LOOP_SELECT_DRIVERS, Path::new("loop_drivers.sv"))],
            "top",
        )
        .four_state(four_state)
        .build()
        .unwrap();
        sim.run_until(10).unwrap();
        assert_eq!(
            display_lines(&mut sim),
            ["55 bb c35a", "55", "cc fa c3c3 cc"],
            "four-state {four_state}"
        );
    }
}

#[test]
fn loop_selects_overlapping_other_drivers_are_rejected() {
    for (process, other) in [
        (
            "always_comb for (int i = 0; i < 5; i++) v[i] = a[i];",
            "assign v[7:4] = ~a[7:4];",
        ),
        (
            "always_ff @(posedge clk) for (int i = 0; i < 4; i++) v[2 * i] <= a[i];",
            "always_ff @(posedge clk) for (int i = 0; i < 4; i++) v[i + 4] <= a[i];",
        ),
    ] {
        let source = format!(
            "module top(input logic clk, input logic [7:0] a, output logic [7:0] v);
               {process}
               {other}
             endmodule"
        );
        let error = celox::Simulation::from_sv_sources(
            vec![(source.as_str(), Path::new("overlap.sv"))],
            "top",
        )
        .build()
        .map(|_| ())
        .expect_err("overlapping drivers are rejected")
        .to_string();
        assert!(
            error.contains("multiple variable drivers for `v`"),
            "{process}: {error}"
        );
    }
}

/// The display lines a simulation of `source`, of top module `tb`, prints
/// by time 10.
fn loop_display_lines(source: &str, four_state: bool) -> Vec<String> {
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("loops.sv"))], "tb")
        .four_state(four_state)
        .build()
        .unwrap();
    sim.run_until(10).unwrap();
    display_lines(&mut sim)
}

/// A call that writes the variable of a loop through an output argument,
/// of a system function or of a user function, makes it take other values
/// than the loop's step gives it: a select at it may write any bit, all of
/// which an edge process commits. Verilator 5.054 prints the same line.
#[test]
fn loop_variables_written_by_calls_select_any_bit() {
    let source = r#"`timescale 1ns/1ns
module tb;
  logic clk = 0;
  logic [7:0] q = '0, r = '0;
  int tmp, tmp2;
  function automatic int setf(output int x);
    x = 3;
    return 0;
  endfunction
  always_ff @(posedge clk)
    for (int i = 0; i < 1; i++) begin
      tmp = $sscanf("2", "%d", i);
      q[i] <= 1'b1;
    end
  always_ff @(posedge clk)
    for (int i = 0; i < 1; i++) begin
      tmp2 = setf(i);
      r[i] <= 1'b1;
    end
  initial begin #1 clk = 1; #1 $display("%h %h", q, r); end
endmodule
"#;
    for four_state in [false, true] {
        assert_eq!(
            loop_display_lines(source, four_state),
            ["04 08"],
            "four-state {four_state}"
        );
    }
}

/// The bounds of a select at the variable of a loop take the variable at
/// its type's width: `i + 32'hffff_ffff` wraps to `i - 1` (IEEE 1800-2023
/// 11.6.1), so the loop writes bits 0 to 2, which the edge process commits.
/// Verilator 5.054 prints the same line.
#[test]
fn loop_select_bounds_wrap_at_the_width_of_their_operands() {
    let source = r#"`timescale 1ns/1ns
module tb;
  logic clk = 0;
  logic [7:0] a = 8'hff, q, v;
  always_ff @(posedge clk) q[7:3] <= 5'h15;
  always_ff @(posedge clk) for (int i = 0; i < 4; i++) q[i + 32'hffff_ffff] <= a[i];
  always_comb for (int i = 0; i < 4; i++) v[i + 32'hffff_ffff] = a[i];
  assign v[7:3] = 5'h0a;
  initial begin #1 clk = 1; #1 $display("%h %h", q, v); end
endmodule
"#;
    for four_state in [false, true] {
        assert_eq!(
            loop_display_lines(source, four_state),
            ["af 57"],
            "four-state {four_state}"
        );
    }
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn plan_builds_report_kernels_and_warnings_without_code() {
    // `build_plan` stops after the compiled scheduler's plan: each kernel
    // is scheduled or falls back, or, without a compiled plan, runs in the
    // reference loop; a warning a build would return is reported too.
    let source = r#"`timescale 1ns/1ns
        module Top;
            logic clk = 0;
            logic [7:0] mem [0:1];
            always #5 clk = ~clk;
            initial $exit;
        endmodule"#;
    let report = celox::Simulation::from_sv_sources(vec![(source, Path::new("top.sv"))], "Top")
        .build_plan()
        .unwrap();
    assert!(report.contains("processes: 1"), "{report}");
    assert!(
        report.contains("`always` at top.sv:5:13 in `Top`: scheduled"),
        "{report}"
    );
    assert!(
        report.contains("warning: `$exit` outside a program block is ignored"),
        "{report}"
    );
    let report = celox::Simulation::from_sv_sources(vec![(source, Path::new("top.sv"))], "Top")
        .scheduler_mode(celox::SchedulerMode::Reference)
        .build_plan()
        .unwrap();
    assert!(
        report.contains("`always` at top.sv:5:13 in `Top`: reference loop"),
        "{report}"
    );
    assert!(
        report.contains("scheduler: none (reference loop)"),
        "{report}"
    );
}

sv_backends! {
    // Several ordinary `always` processes may write one variable or memory;
    // each write stores as it executes and the last one determines the
    // value (IEEE 1800-2023 6.5). Only always_comb, always_latch and
    // always_ff restrict a variable to one process (9.2.2).
    fn ordinary_always_processes_share_variables(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            module Top(output logic [3:0] x, m0, m1, seen);
                logic a = 0, b = 0;
                logic [3:0] m [0:1];
                assign m0 = m[0];
                assign m1 = m[1];
                always @(a) if (a) begin
                    x = 4'h3;
                    m[0] = 4'h3;
                end
                always @(b) if (b) begin
                    x = x | 4'hc;
                    m[0][3:2] = 2'b11;
                    m[1] <= 4'h5;
                end
                initial begin
                    #1 a = 1;
                    #1 b = 1;
                    #1 seen = {x[3], m[0][3], x[0], m[0][0]};
                    a = 0;
                    b = 0;
                    #1 a = 1;
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("shared_always.sv"))], "Top");
        sim.run_until(10).unwrap();
        for (name, value) in [("seen", 0xfu8), ("x", 3), ("m0", 3), ("m1", 5)] {
            assert_eq!(sim.get(sim.signal(name)), BigUint::from(value), "{name}");
        }
    }

    // Edge procedures without timing may write one variable together too,
    // as OpenPiton's monitors do: a clocked `always` assigns bits of it by
    // nonblocking assignments and an `always @(posedge rst_l)` the whole
    // variable by a blocking one (IEEE 1800-2023 6.5).
    fn edge_always_processes_share_a_variable(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            module Top(output logic [3:0] q, r, output logic [7:0] m, output logic [3:0] seen);
                logic clk = 0, rst_l = 0;
                logic [3:0] d = 4'b0101;
                // On the same edge, the nonblocking update comes last.
                always @(posedge clk) r <= d;
                always @(posedge clk) r = ~d;
                always @(posedge clk)
                    if (~rst_l) begin q[0] <= 1'b0; q[1] <= 1'b0; end
                    else begin q[0] <= d[0]; q[1] <= d[1]; end
                always @(posedge rst_l) q = 4'b1100;
                always @(posedge clk) m <= {4'h0, d};
                always @(negedge clk) if (~rst_l) m = 8'hff;
                initial begin
                    #1 clk = 1;
                    #1 clk = 0;
                    #1 seen = m[7:4];
                    rst_l = 1;
                    #1 clk = 1;
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("edge_shared.sv"))], "Top");
        sim.run_until(10).unwrap();
        for (name, value) in [("q", 0b1101u8), ("r", 0b0101), ("m", 0x05), ("seen", 0xf)] {
            assert_eq!(sim.get(sim.signal(name)), BigUint::from(value), "{name}");
        }
    }

    // The two NBAs to pending need scheduled processes. Follow the
    // writers from the queue to word_in and then mem, so the compiled
    // scheduler never splits their blocking stores across representations.
    fn scheduled_edge_writes_propagate_through_shared_storage(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int seen, residue);
  bit first, second, clk, pending;
  int mem[2], word_in, q[$];
  always @(posedge first) mem[1] = 37;
  always @(posedge second) begin
    mem[1] += 2;
    word_in = mem[1];
  end
  always @(posedge clk) begin
    word_in += 3;
    q.push_back(word_in);
  end
  always @(posedge clk) pending <= 1;
  always @(negedge clk) if (pending) begin
    seen = q[0];
    void'(q.pop_front());
    pending <= 0;
  end
  initial begin
    #1 first = 1;
    #1 second = 1;
    #1 clk = 1;
    #1 clk = 0;
    #1 residue = q.size();
  end
endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("shared_queue.sv"))], "Top");
        sim.run_until(6).unwrap();
        assert_eq!(sim.get(sim.signal("seen")), 42u8.into());
        assert_eq!(sim.get(sim.signal("residue")), 0u8.into());
    }

    // An `always @*` and an edge-sensitive `always` may write one variable
    // too, as OpenPiton's monitor does with its done flags (IEEE 1800-2023
    // 6.5, 9.2.2): each write stores as it executes.
    fn edge_and_level_always_processes_share_a_variable(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            module Top(output logic [1:0] done, output logic [1:0] seen);
                logic rst_l = 0, inst_done = 0, first_rst;
                initial begin
                    done = 0;
                    first_rst = 1;
                end
                always @(posedge rst_l)
                    if (first_rst) begin
                        first_rst = 0;
                        done = 2'b10;
                    end
                always @* done[0] = inst_done;
                initial begin
                    #1 rst_l = 1;
                    #1 seen = done;
                    inst_done = 1;
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("level_edge_shared.sv"))], "Top");
        sim.run_until(10).unwrap();
        // The reset writes both bits; the `always @*` then sets bit 0 again.
        assert_eq!(sim.get(sim.signal("seen")), BigUint::from(0b10u8));
        assert_eq!(sim.get(sim.signal("done")), BigUint::from(0b11u8));
    }

    // Edge procedures that call timed tasks run as processes, and two of
    // them may write one variable; the later write determines its value.
    fn timed_edge_processes_share_a_variable(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            module Top(output bit q, output int changes);
                bit clk = 0, a = 0;
                task automatic pause; #1; endtask
                always @(posedge clk) begin pause(); q = a; end
                always @(negedge clk) begin pause(); q = ~a; end
                initial begin
                    #1 clk = 1;
                    #3 clk = 0;
                    #3 a = 1; clk = 1;
                    #3 clk = 0;
                end
                initial begin
                    changes = 0;
                    #1 forever @(q) changes = changes + 1;
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("timed_shared.sv"))], "Top");
        sim.run_until(20).unwrap();
        assert_eq!(sim.get(sim.signal("q")), BigUint::from(0u8));
        assert_eq!(sim.get(sim.signal("changes")), BigUint::from(2u8));
    }

    // The writers of a generate loop each write one bit of the element a
    // run-time address selects, as a behavioural memory with bit write
    // enables does.
    fn generated_always_processes_write_the_bits_of_one_memory(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            module Ram #(parameter bits = 4) (
                input w_clk, input [2:0] w_addr, input [bits-1:0] w_din, w_bwe,
                input [2:0] r_addr, output [bits-1:0] r_dout);
                reg [bits-1:0] array [0:7];
                wire [bits-1:0] bitclk = {bits{w_clk}} & w_bwe;
                genvar idx;
                generate
                    for (idx = 0; idx < bits; idx = idx + 1) begin : write
                        always @(bitclk[idx] or w_clk or w_addr or w_din[idx]) begin
                            if (bitclk[idx] && w_clk) array[w_addr][idx] <= w_din[idx];
                        end
                    end
                endgenerate
                assign r_dout = array[r_addr];
            endmodule
            module Top(output logic [3:0] whole, masked, cleared);
                reg clk = 0, clobber = 0;
                reg [2:0] wa = 0, ra = 0;
                reg [3:0] din = 0, bwe = 4'hf;
                wire [3:0] dout;
                integer i;
                Ram ram(.w_clk(clk), .w_addr(wa), .w_din(din), .w_bwe(bwe), .r_addr(ra), .r_dout(dout));
                // Another module's process writes the memory too.
                always @(clobber) begin
                    if (clobber) begin
                        for (i = 0; i < 8; i = i + 1) ram.array[i] <= 4'b0;
                    end
                end
                initial begin
                    #1 wa = 5; din = 4'hf; #1 clk = 1; #1 clk = 0;
                    #1 wa = 3; din = 4'ha; #1 clk = 1; #1 clk = 0;
                    #1 wa = 5; din = 4'h5; bwe = 4'h3; #1 clk = 1; #1 clk = 0;
                    #1 ra = 3; #1 whole = dout;
                    ra = 5; #1 masked = dout;
                    clobber = 1; #1 cleared = dout;
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("bit_writers.sv"))], "Top");
        sim.run_until(20).unwrap();
        for (name, value) in [("whole", 0xau8), ("masked", 0xd), ("cleared", 0)] {
            assert_eq!(sim.get(sim.signal(name)), BigUint::from(value), "{name}");
        }
    }

    // An edge procedure that assigns a memory by blocking assignments, while
    // a process of another module writes the memory too, stores each write
    // as it executes.
    fn blocking_edge_writes_share_a_memory_with_another_module(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            module Mem(input clk, we, input [3:0] wa, ra, input [7:0] wd, output logic [7:0] rd);
                logic [7:0] memory [16];
                always @(posedge clk) begin
                    if (we) memory[wa][3:0] = wd[3:0];
                    rd <= memory[ra];
                end
            endmodule
            module Loader(input clk, load);
                always @(posedge clk) begin
                    if (load) begin
                        Top.m.memory[3] = 8'hb2;
                        Top.m.memory[4] = 8'hc3;
                    end
                end
            endmodule
            module Top(output logic [7:0] merged, loaded);
                logic clk = 0, we = 0, load = 0;
                logic [3:0] wa = 0, ra = 0;
                logic [7:0] wd = 0, rd;
                Mem m(.*);
                Loader l(.*);
                always #1 clk = ~clk;
                initial begin
                    @(negedge clk) load = 1;
                    @(negedge clk) load = 0;
                    we = 1; wa = 3; wd = 8'hff;
                    @(negedge clk) we = 0; ra = 3;
                    @(negedge clk) merged = rd;
                    ra = 4;
                    @(negedge clk) loaded = rd;
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("shared_memory.sv"))], "Top");
        sim.run_until(20).unwrap();
        for (name, value) in [("merged", 0xbfu8), ("loaded", 0xc3)] {
            assert_eq!(sim.get(sim.signal(name)), BigUint::from(value), "{name}");
        }
    }
}

// A concatenation is the target of an assignment operator as of `=`:
// `{a, b} op= v` is `{a, b} = {a, b} op v` (IEEE 1800-2023 11.4.1, 11.4.12),
// the concatenation unsigned, as OpenTitan's debug module masks its hart
// selection with `{hartselhi, hartsello} &= (2**$clog2(NrHarts))-1`.
#[test]
fn assignment_operators_assign_concatenations() {
    let source = r#"
        `timescale 1ns/1ns
        module Top;
          typedef struct packed { logic [3:0] hi; logic [5:0] lo; logic x; } ctl_t;
          ctl_t d;
          logic [3:0] a; logic [3:0] b; logic [7:0] arr [2]; logic [1:0] i;
          int unsigned n;
          initial begin
            d = '{hi: 4'hf, lo: 6'h3f, x: 1'b1};
            {d.hi, d.lo} &= (2**$clog2(5))-1;
            a = 4'h1; b = 4'hf;
            {a, b} += 8'h01;
            arr[0] = 8'h80; arr[1] = 8'h01; i = 1;
            {arr[i], arr[0]} >>= 4;
            n = 3;
            {a, b} <<= n;
            $display("d=%h a=%h b=%h arr=%h %h", d, a, b, arr[1], arr[0]);
          end
          logic clk = 0; logic [3:0] p, q;
          always_ff @(posedge clk) {p, q} |= 8'h81;
          initial begin
            p = 0; q = 0; #2 clk = 1; #1 clk = 0; #1 clk = 1;
            #1 $display("p=%h q=%h", p, q);
          end
        endmodule
    "#;
    for four_state in [false, true] {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(source, Path::new("concat_ops.sv"))], "Top")
                .four_state(four_state)
                .build()
                .unwrap();
        sim.run_until(20).unwrap();
        assert_eq!(
            display_lines(&mut sim),
            ["d=00f a=0 b=0 arr=00 18", "p=8 q=1"],
            "four-state {four_state}"
        );
    }
}

/// An assignment operator updates each part of a concatenation as a target
/// of its own (IEEE 1800-2023 11.4.1): an enumerated part is updated as a
/// direct one is (6.19.3), and a part whose select has an effectful call, a subroutine or a random
/// function, which the read and the write of the part would each call, is
/// not taken.
#[test]
fn assignment_operators_check_each_part_of_a_concatenation() {
    for (body, expected) in [
        (
            "typedef enum logic [1:0] { A, B, C } e_t; e_t state; logic [1:0] bits;
             initial begin state = A; bits = 0; {state, bits} += 1; end",
            "not assignment compatible",
        ),
        (
            "logic [7:0] arr [4]; logic [3:0] b; int k = 0;
             function automatic int next(); k = k + 1; return k; endfunction
             initial begin {arr[next()], b} += 1; end",
            "select has an effectful call",
        ),
        (
            "logic [7:0] arr [4]; logic [3:0] b;
             initial begin {arr[$urandom % 4], b} += 1; end",
            "select has an effectful call",
        ),
    ] {
        let source = format!("module Top; {body} endmodule");
        let error = celox::Simulation::from_sv_sources(
            vec![(source.as_str(), Path::new("concat_parts.sv"))],
            "Top",
        )
        .build()
        .map(|_| ())
        .expect_err("the assignment is rejected")
        .to_string()
        .replace(['\n', '│'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
        assert!(error.contains(expected), "{body}: {error}");
    }
}

#[test]
fn randsequence_expands_productions_and_picks_rules_by_weight() {
    // IEEE 1800-2023 18.17, 18.17.1: the main production's items in order,
    // a code block seeing the function's variables, a nested randsequence
    // starting from its first production; a rule of weight 0 never picked,
    // and rules without weights both picked over many runs.
    let source = "module Top;
        function automatic int sequence_value();
            int x;
            randsequence(main)
                main : first second done;
                first : { x = x + 1; };
                second : { x = x * 10; randsequence() inner : { x = x + 5; }; endsequence };
                done : { x = x + 3; };
            endsequence
            return x;
        endfunction
        function automatic int weighted();
            int x;
            randsequence(main)
                main : a := 0 | b := 3;
                a : { x = 1; };
                b : { x = 2; };
            endsequence
            return x;
        endfunction
        function automatic int either();
            int x;
            randsequence(main)
                main : a | b;
                a : { x = 1; };
                b : { x = 2; };
            endsequence
            return x;
        endfunction
        initial begin
            int heavy = 1, ones = 0, twos = 0;
            repeat (64) begin
                heavy &= weighted() == 2;
                if (either() == 1) ones++; else twos++;
            end
            $display(\"%0d %0d %0d\", sequence_value(), heavy, ones > 0 && twos > 0);
        end
    endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["18 1 1"]
    );
}

#[test]
fn randsequence_weights_sum_without_wrapping() {
    // IEEE 1800-2023 18.17.1: a rule is picked in proportion to its
    // weight; two of the largest 32-bit weights are equally likely, their
    // sum wider than either.
    let source = "module Top;
        function automatic int pick();
            int x;
            randsequence(main)
                main : a := 32'hffff_ffff | b := 32'hffff_ffff;
                a : { x = 1; };
                b : { x = 2; };
            endsequence
            return x;
        endfunction
        initial begin
            int ones = 0, twos = 0;
            repeat (64) if (pick() == 1) ones++; else twos++;
            $display(\"%0d\", ones > 0 && twos > 0);
        end
    endmodule";
    assert_eq!(super::hierarchical_references::displayed(source), ["1"]);
}

#[test]
fn randsequence_expansion_is_bounded() {
    // A long chain of productions expands without nesting native calls,
    // here on a test thread's small stack; a grammar doubling at each
    // production is rejected once it expands too many.
    let chain = (0..10_000)
        .map(|index| format!("p{index} : p{};", index + 1))
        .collect::<String>()
        + "p10000 : { x++; };";
    let chain = format!(
        "module Top; initial begin int x; randsequence(p0) {chain} endsequence $display(\"%0d\", x); end endmodule"
    );
    assert_eq!(super::hierarchical_references::displayed(&chain), ["1"]);
    let doubling = (0..20)
        .map(|index| format!("p{index} : p{next} p{next};", next = index + 1))
        .collect::<String>()
        + "p20 : { x++; };";
    let doubling = format!(
        "module Top; initial begin int x; randsequence(p0) {doubling} endsequence end endmodule"
    );
    let Err(error) =
        celox::Simulation::from_sv_sources(vec![(&doubling, Path::new("rs.sv"))], "Top")
            .build_cranelift()
    else {
        panic!("accepted");
    };
    let message = "randsequence expanding more than 65536 productions";
    assert!(format!("{error:?}").contains(message), "{error:?}");
    // So is a `rand join` of as many productions, whose rules are expanded
    // without entering them.
    let joined = format!(
        "module Top; initial begin int x; randsequence(main) main : rand join {}; a : {{ x++; }}; endsequence end endmodule",
        vec!["a"; 70_000].join(" ")
    );
    let Err(error) = celox::Simulation::from_sv_sources(vec![(&joined, Path::new("rs.sv"))], "Top")
        .build_cranelift()
    else {
        panic!("accepted");
    };
    assert!(format!("{error:?}").contains(message), "{error:?}");
}

#[test]
fn randsequence_code_block_loops_keep_their_break_and_continue() {
    // A `break` or `continue` in a loop of a code block is the loop's own
    // (12.8): the code block and the productions after it go on.
    let source = "module Top;
        initial begin
            int x;
            randsequence(main)
                main : { repeat (5) begin x++; if (x == 2) continue; if (x == 3) break; end x += 10; } done;
                done : { x += 100; };
            endsequence
            $display(\"%0d\", x);
        end
    endmodule";
    assert_eq!(super::hierarchical_references::displayed(source), ["113"]);
}

#[test]
fn randsequence_production_controls_choose_their_productions() {
    // IEEE 1800-2023 18.17.2-18.17.4: `if` and `case` choose a production
    // as the statements of their names do (`case` by `===`, several labels,
    // `default`), and `repeat` repeats one, its count evaluated once.
    let source = "module Top;
        int calls;
        function automatic int count(); calls++; return 3; endfunction
        function automatic int run(int select, bit flag);
            int x;
            randsequence(main)
                main : if (flag) set else clear pick repeat (count()) bump;
                set : { x = 100; };
                clear : { x = 0; };
                pick : case (select) 0, 1 : low; 2 : high; default : none; endcase;
                low : { x += 10; };
                high : { x += 20; };
                none : { x += 30; };
                bump : { x++; };
            endsequence
            return x;
        endfunction
        initial $display(\"%0d %0d %0d %0d %0d\", run(0, 1), run(1, 0), run(2, 1), run(7, 0), calls);
    endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["113 13 123 33 4"]
    );
}

#[test]
fn randsequence_case_controls_compare_as_the_case_statement() {
    // IEEE 1800-2023 18.17.3: a case production control is the case
    // statement's comparison, chandles and `null` included (6.14).
    let source = "module Top;
        function automatic int run(chandle h, chandle other);
            int x;
            randsequence(main)
                main : case (h) null : none; other : same; default : some; endcase;
                none : { x = 1; };
                same : { x = 2; };
                some : { x = 3; };
            endsequence
            return x;
        endfunction
        initial begin
            chandle h, k;
            $display(\"%0d %0d\", run(null, k), run(h, null));
        end
    endmodule";
    assert_eq!(super::hierarchical_references::displayed(source), ["1 1"]);
}

#[test]
fn randsequence_break_and_return_leave_the_statement_and_the_production() {
    // IEEE 1800-2023 18.17.6: `return` aborts the production whose code
    // block it is in, generation continuing after it (the LRM's example);
    // `break` leaves the randsequence, or the loop around it in the code
    // block; a nested randsequence's `break` leaves only that one.
    let source = "module Top;
        function automatic string run(int flag);
            string s;
            randsequence()
                top : p1 p2;
                p1 : a b c;
                p2 : a { if (flag == 1) return; } b c;
                a : { s = {s, \"A\"}; };
                b : { if (flag == 2) return; s = {s, \"B\"}; };
                c : { s = {s, \"C\"}; };
            endsequence
            return s;
        endfunction
        function automatic int leave(int stop);
            int x;
            randsequence(main)
                main : first second third;
                first : { x += 1; for (int i = 0; i < 5; i++) if (i == 2) break; else x += 10; };
                second : { if (stop) break; randsequence() inner : { x += 100; break; }; endsequence } fourth;
                third : { x += 1000; };
                fourth : { x += 10000; };
            endsequence
            return x;
        endfunction
        initial $display(\"%s %s %s %0d %0d\", run(0), run(1), run(2), leave(1), leave(0));
    endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["ABCABC ABCA ACAC 21 11121"]
    );
}

#[test]
fn randsequence_exits_belong_to_their_activation_and_statement() {
    // IEEE 1800-2023 18.17.6: a `break` leaves its own activation's
    // randsequence (two overlapping automatic task calls go on each by its
    // own), the randsequence also inside a loop (the loop goes on), and a
    // `repeat` production's repetitions; a `return` in a loop of a code
    // block leaves the loop and the production.
    let source = "`timescale 1ns/1ns
    module Top;
        task automatic run(int stop, output int x);
            x = 0;
            randsequence(main)
                main : first second;
                first : { #(stop ? 1 : 3); x += 1; if (stop) break; };
                second : { #2; x += 10; };
            endsequence
        endtask
        function automatic int looped();
            int x;
            for (int i = 0; i < 3; i++)
                randsequence()
                    main : { x++; break; } other;
                    other : { x += 100; };
                endsequence
            return x;
        endfunction
        function automatic int repeated();
            int x;
            randsequence()
                main : repeat (5) p after;
                p : { x++; if (x == 2) break; };
                after : { x += 100; };
            endsequence
            return x;
        endfunction
        function automatic int returned();
            int x;
            randsequence()
                main : p q;
                p : { for (int i = 0; i < 10; i++) begin x++; if (i == 2) return; end x += 100; } r;
                q : { x += 1000; };
                r : { x += 10000; };
            endsequence
            return x;
        endfunction
        initial begin
            int a, b;
            fork
                run(1, a);
                run(0, b);
            join
            $display(\"%0d %0d %0d %0d %0d\", a, b, looped(), repeated(), returned());
        end
    endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["1 11 3 2 1003"]
    );
}

#[test]
fn randsequence_rand_join_interleaves_its_productions_at_random() {
    // IEEE 1800-2023 18.17.5: `rand join` interleaves the productions'
    // items at random from the thread's generator, each production's in
    // its order: with the default bias every interleaving occurs; a bias
    // of 0.0 gives priority to the shortest (A B C D, C D A B) and 1.0 to
    // the longest (A C B D, A C D B, C A B D, C A D B). The bias is
    // evaluated once each time. A `return` leaves only its production, a
    // `break` the statement.
    let source = "module Top;
        int calls;
        function automatic real bias(real value); calls++; return value; endfunction
        function automatic string run(int mode);
            string s;
            randsequence(top)
                top : if (mode == 0) plain else if_biased;
                if_biased : if (mode == 1) shortest else longest_or_exits;
                longest_or_exits : if (mode == 2) longest else exits;
                exits : if (mode == 3) returned else broken;
                plain : rand join s1 s2;
                shortest : rand join (bias(0.0)) s1 s2;
                longest : rand join (bias(1.0)) s1 s2;
                returned : rand join r s2;
                broken : rand join k s2;
                s1 : a b;
                s2 : c d;
                r : a { return; } b;
                k : a { break; } b;
                a : { s = {s, \"A\"}; };
                b : { s = {s, \"B\"}; };
                c : { s = {s, \"C\"}; };
                d : { s = {s, \"D\"}; };
            endsequence
            return s;
        endfunction
        initial begin
            int seen[string][int];
            string s;
            int ordered = 1, exits = 1, runs = 0, cut = 0;
            for (int mode = 0; mode < 3; mode++)
                repeat (400) begin
                    s = run(mode);
                    if (s.len() != 4 || s.getc(0) == \"B\" || s.getc(0) == \"D\") ordered = 0;
                    seen[s][mode] = 1;
                    if (mode > 0) runs++;
                end
            repeat (100) begin
                // `return` leaves `r` after A; `s2` goes on to its end.
                s = run(3);
                for (int i = 0; i < s.len(); i++) if (s.getc(i) == \"B\") exits = 0;
                if (s.len() != 3) exits = 0;
                // `break` leaves the statement, sometimes before D.
                s = run(4);
                for (int i = 0; i < s.len(); i++) if (s.getc(i) == \"B\") exits = 0;
                if (s.len() < 3) cut++;
            end
            $display(\"%0d %0d %0d\", ordered, exits && cut > 0, calls == runs);
            foreach (seen[order]) $display(\"%s %0d%0d%0d\", order,
                seen[order].exists(0), seen[order].exists(1), seen[order].exists(2));
        end
    endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        [
            "1 1 1", "ABCD 110", "ACBD 101", "ACDB 101", "CABD 101", "CADB 101", "CDAB 110"
        ]
    );
}

#[test]
fn randsequence_productions_return_values_to_the_rules_using_them() {
    // IEEE 1800-2023 18.17.7, its examples: a `return` with an expression
    // gives a production its value and leaves it; the code of the rule
    // using it reads the value by the production's name, or as an element
    // from 1 of an array for a production the rule names several times,
    // also in its production controls, in order.
    let source = "module Top;
        int cnt;
        function automatic string example1();
            string s;
            byte unsigned v = 7;
            randsequence( bin_op )
                void bin_op : value operator value
                    { s = $sformatf(\"%s %0d %0d\", operator, value[1], value[2]); };
                bit [7:0] value : { v += 3; return v; };
                string operator : { return \"+\"; } | { return \"-\"; } | { return \"*\"; };
            endsequence
            return s;
        endfunction
        function automatic string example2(bit cond);
            string s;
            randsequence( A )
                void A : A1 A2;
                void A1 : { cnt = 1; } B repeat(5) C B
                    { s = $sformatf(\"c=%0d b1=%0d b2=%0d\", C, B[1], B[2]); };
                void A2 : if (cond) D(5) else D(20)
                    { s = {s, $sformatf(\" d=%0d\", cond ? D[1] : D[2])}; };
                int B : C C { return C[2]; cnt += 100; };
                int C : { cnt = cnt + 1; return cnt; };
                int D (int prm) : { return prm; };
            endsequence
            return s;
        endfunction
        function automatic string texts();
            string s;
            int n;
            randsequence( main )
                main : word word { s = {word[2], word[1]}; } nibble { s = $sformatf(\"%s %0d\", s, nibble); };
                string word : { n++; return n == 1 ? \"a\" : \"b\"; };
                bit [3:0] nibble : { return 8'h1f; };
            endsequence
            return s;
        endfunction
        initial begin
            int plus = 0, minus = 0, times = 0, values = 1;
            string s;
            repeat (64) begin
                s = example1();
                plus += s.substr(0, 0) == \"+\";
                minus += s.substr(0, 0) == \"-\";
                times += s.substr(0, 0) == \"*\";
                values &= s.substr(1, s.len() - 1) == \" 10 13\";
            end
            $display(\"%0d %0d\", plus > 0 && minus > 0 && times > 0 && plus + minus + times == 64, values);
            $display(\"%s|%s|%s\", example2(1), example2(0), texts());
        end
    endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["1 1", "c=8 b1=3 b2=10 d=5|c=8 b1=3 b2=10 d=20|ba 15"]
    );
}

#[test]
fn randsequence_productions_take_arguments() {
    // IEEE 1800-2023 18.17.7: a production's formals take the arguments of
    // the item that uses it, by position or by name, an omitted one its
    // default, as a task call's do; the rule's code, production controls and
    // weights see them, an argument sees the code of the rule passing it,
    // and a production does not see those of the productions using it.
    // Each production of a `rand join` keeps its own arguments.
    let source = "module Top;
        function automatic string passing();
            string out;
            int y = 1000;
            randsequence(main)
                main : gen gen(\"b\") gen(.n(3), .s(\"c\")) gen(, 4) count(3)
                    weighted(0) weighted(1) choose(2) choose(5) lexical(7) chain;
                void gen(string s = \"a\", int n = 1) : { out = {out, $sformatf(\"%s%0d \", s, n)}; };
                count(int n) : repeat (n) tick { out = {out, $sformatf(\"%0d \", n)}; };
                tick : { out = {out, \"t\"}; };
                weighted(int w) : x := w | z := (1 - w);
                choose(int k) : if (k == 2) x else z case (k) 2 : x; default : z; endcase;
                x : { out = {out, \"x\"}; };
                z : { out = {out, \"z\"}; };
                lexical(int y) : peek { out = {out, $sformatf(\" %0d \", y)}; };
                peek : { out = {out, $sformatf(\"%0d\", y)}; };
                chain : one show(one + 1);
                int one : { return 41; };
                show(int v) : { out = {out, $sformatf(\"%0d\", v)}; };
            endsequence
            return out;
        endfunction
        function automatic string joined();
            string out;
            randsequence(main)
                main : rand join gen(\"j\") gen(\"k\");
                gen(string s) : { out = {out, s}; } { out = {out, s}; };
            endsequence
            return out;
        endfunction
        initial begin
            int ok = 1;
            string s;
            repeat (32) begin
                s = joined();
                ok &= s == \"jjkk\" || s == \"jkjk\" || s == \"jkkj\" || s == \"kjjk\"
                    || s == \"kjkj\" || s == \"kkjj\";
            end
            $display(\"%s|%0d\", passing(), ok);
        end
    endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["a1 b1 c3 a4 ttt3 zxxxzz1000 7 42|1"]
    );
}

#[test]
fn randsequence_arguments_are_evaluated_as_a_call_evaluates_them() {
    // IEEE 1800-2023 18.17.7, 13.5.4: a production's arguments are bound as
    // a task call's are, its actuals evaluated as written, named ones out
    // of the formals' order included, and then the defaults of the formals
    // given none.
    let source = "module Top;
        int count;
        function automatic int tick();
            count++;
            return count;
        endfunction
        function automatic string ordered();
            string out;
            randsequence(main)
                main : show(.b(tick()), .a(tick())) show(tick());
                show(int a, int b = tick(), int c = tick() * 10) :
                    { out = {out, $sformatf(\"%0d %0d %0d|\", a, b, c)}; };
            endsequence
            return out;
        endfunction
        initial $display(\"%s\", ordered());
    endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["2 1 30|4 5 60|"]
    );
}

#[test]
fn randsequence_forms_not_expanded_are_named() {
    // Each form the expansion does not provide yet is rejected by name; a
    // production that reaches itself has no expansion; an undeclared one is
    // an error.
    for (productions, message) in [
        (
            "main : a; a : main;",
            "recursive randsequence production `main`",
        ),
        ("main : missing;", "no randsequence production of this name"),
        (
            "main : rand join a; a : {};",
            "randsequence rand join of fewer than two production items",
        ),
        (
            "main : rand join a {}; a : {};",
            "randsequence rand join of fewer than two production items",
        ),
        (
            "main : case (1) default : a; 2 : a; default a; endcase; a : {};",
            "randsequence case production with more than one default",
        ),
        (
            "main : a := 1 { return 1; }; a : {};",
            "return with a value in void randsequence production `main`",
        ),
        (
            "main : { continue; };",
            "continue outside a loop in a randsequence code block",
        ),
        (
            "main : { return 1; };",
            "return with a value in void randsequence production `main`",
        ),
        (
            "main : a; int a : { return; };",
            "return without a value in randsequence production `a` with a value",
        ),
        (
            "main : { fork break; join };",
            "break leaving a fork branch in a randsequence code block",
        ),
        (
            "main : { fork begin return; end join_none };",
            "return in a fork branch in a randsequence code block",
        ),
        (
            "main : a(1); a : {};",
            "arguments of `a`: 1 actuals for 0 formals",
        ),
        (
            "main : a; void a(int v) : {};",
            "formal `v` has no default and is not given an actual",
        ),
        ("main : a(.w(1)); a(int v) : {};", "no formal named `w`"),
        (
            "main : a(1, .v(2)); a(int v) : {};",
            "formal `v` is bound twice",
        ),
        (
            "main : a(.v(1), 2); a(int v, int w) : {};",
            "a positional actual after a named one",
        ),
        (
            "main : a(1, 2); a(int v, int v) : {};",
            "randsequence production `a` declares formal `v` twice",
        ),
        (
            "main : a(x); a(output int v) : {};",
            "randsequence production `a` formal `v` that is not an input",
        ),
        (
            "main : a; a(int v[2] = '{1, 2}) : {};",
            "randsequence production `a` formal `v` of an unpacked, dynamically sized or event type",
        ),
    ] {
        let source =
            format!("module Top; initial randsequence(main) {productions} endsequence endmodule");
        let Err(error) =
            celox::Simulation::from_sv_sources(vec![(&source, Path::new("rs.sv"))], "Top")
                .build_cranelift()
        else {
            panic!("accepted: {productions}");
        };
        assert!(
            format!("{error:?}").contains(message),
            "{productions}: {error:?}"
        );
    }
}

#[test]
fn repeat_counts_are_evaluated_once() {
    // IEEE 1800-2023 12.7.2: the count of a `repeat` is evaluated once,
    // before the first iteration, a call or an increment in it included; a
    // negative count runs the body zero times.
    let source = "module Top;
        int calls, n;
        function automatic int count(int value); calls++; return value; endfunction
        initial begin
            int x = 0, y = 0, z = 0;
            repeat (count(3)) x++;
            repeat (count(-2)) y++;
            repeat (count(32'd2)) y++;
            n = 4;
            repeat (n++) z++;
            $display(\"%0d %0d %0d %0d %0d\", x, y, calls, z, n);
        end
    endmodule";
    for four_state in [false, true] {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(source, Path::new("repeat.sv"))], "Top")
                .four_state(four_state)
                .build_cranelift()
                .unwrap();
        sim.run_until(0).unwrap();
        let displayed = sim
            .drain_runtime_events()
            .into_iter()
            .filter_map(|event| match event {
                celox::RuntimeEvent::Display { message } => {
                    Some(String::from_utf8(message).unwrap())
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(displayed, ["3 2 3 4 5"], "four_state={four_state}");
    }
}

#[test]
fn casez_and_casex_on_real_values_are_rejected() {
    for body in [
        "real r; int x; initial casez (r) 1.0: x = 1; default: x = 2; endcase",
        "real r; int x; always_comb casex (r) 1.0: x = 1; default: x = 2; endcase",
    ] {
        let source = format!("module Top; {body} endmodule");
        let error =
            celox::Simulation::from_sv_sources(vec![(&source, Path::new("real_casez.sv"))], "Top")
                .build_cranelift()
                .expect_err("casez on a real value was accepted");
        assert!(
            error.to_string().contains("casez or casex on a real value"),
            "{body}: {error}"
        );
    }
}

/// The analysis checks every subroutine, also one that nothing calls
/// (IEEE 1800-2023 3.12): its errors are reported like those of the
/// subroutines the processes reach.
#[test]
fn errors_in_subroutines_nothing_calls_are_reported() {
    for (body, expected) in [
        (
            "wire w; task automatic unused(); w = 1; endtask",
            "procedural assignment to net `w`",
        ),
        (
            "real r; task automatic unused(); @(posedge r); endtask",
            "`posedge` of a real expression",
        ),
        (
            "function automatic void v(); endfunction \
             function automatic int unused(); return v() + 1; endfunction",
            "not used as a value",
        ),
        (
            "task automatic t(); endtask \
             function automatic int unused(); return t(); endfunction",
            "not used as a value",
        ),
        (
            "class C; function void v(); endfunction \
             function int unused(); return v(); endfunction endclass",
            "not used as a value",
        ),
    ] {
        let source = format!("module Top; {body} initial $finish; endmodule");
        let error =
            celox::Simulation::from_sv_sources(vec![(&source, Path::new("unused.sv"))], "Top")
                .build_cranelift()
                .expect_err("an illegal subroutine nothing calls was accepted");
        let error = error.to_string().replace('│', " ");
        let error = error.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(error.contains(expected), "{body}: {error}");
    }
}

/// The calls a statement makes of tasks and void functions, and the
/// discarded results of functions, stay legal.
#[test]
fn subroutine_calls_as_statements_are_accepted() {
    let source = "module Top; int x; \
        function automatic void v(); x = x + 1; endfunction \
        function automatic int f(); v(); return x; endfunction \
        task automatic t(); v(); void'(f()); endtask \
        function automatic void unused(); v(); void'(f()); endfunction \
        initial begin t(); v(); void'(f()); $finish; end endmodule";
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("calls.sv"))], "Top")
        .build_cranelift()
        .unwrap();
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(sim.signal("x")), 4u32.into());
}

/// A module carries only the code it reaches: a method nothing calls is not
/// lowered, so an interface the lowering does not support yet (here a fixed
/// string array formal) no longer rejects the design. The analysis still
/// checks the method (IEEE 1800-2023 3.12).
#[test]
fn unsupported_interfaces_of_methods_nothing_calls_are_accepted() {
    let source = "module Top; int x; \
        class C; \
            function void unused(string s[2]); endfunction \
            function int used(); return 2; endfunction \
        endclass \
        C c; \
        initial begin c = new; x = c.used(); $finish; end endmodule";
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("unused.sv"))], "Top")
        .build_cranelift()
        .unwrap();
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(sim.signal("x")), 2u32.into());
}

#[test]
fn stream_with_indices_call_constant_functions() {
    // A call of a function in the index of a stream's `with` range (11.4.14.4) is a constant
    // function call, also in procedural code (IEEE 1800-2023 13.4.3).
    // xezim 0.11.4 streams another element, so this is no shared case.
    let source = "module Top(output int y);
    function automatic int f(); int r = 0; for (int i = 0; i < 1; i++) r++; return r; endfunction
    int a[4] = '{1, 2, 3, 4};
    initial begin y = {<< int {a with [f()]}}; $display(\"%0d\", y); end
endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["2"].map(String::from)
    );
}

#[test]
fn stream_with_indexed_ranges_call_constant_functions() {
    // A call of a function in the start of a stream's indexed `with` range (11.4.14.4) is a constant
    // function call, also in procedural code (IEEE 1800-2023 13.4.3).
    // xezim 0.11.4 streams other elements, so this is no shared case.
    let source = "module Top(output longint y);
    function automatic int f(); int r = 0; for (int i = 0; i < 1; i++) r++; return r; endfunction
    int a[4] = '{1, 2, 3, 4};
    initial begin y = {<< int {a with [f() +: 2]}}; $display(\"%0d\", y); end
endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["12884901890"].map(String::from)
    );
}

#[test]
fn interface_array_indices_of_method_calls_call_constant_functions() {
    // A call of a function in the index of an element of an interface array whose task is called (25.5) is a constant
    // function call, also in procedural code (IEEE 1800-2023 13.4.3).
    // xezim 0.11.4 leaves the element unchanged, so this is no shared case.
    let source = "interface I; int n = 0; task automatic t(); n = 5; endtask endinterface
module Top(output int y);
    function automatic int f(); int r = 0; for (int i = 0; i < 1; i++) r++; return r; endfunction
    I ifs[2]();
    initial begin ifs[f()].t(); y = ifs[1].n; $display(\"%0d\", y); end
endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["5"].map(String::from)
    );
}

#[test]
fn iterator_index_queries_call_constant_functions() {
    // A call of a function in the dimension of an iterator's index query (7.12.4) is a constant
    // function call, also in procedural code (IEEE 1800-2023 13.4.3).
    // xezim 0.11.4 rejects `item.index` as a call on a null handle, so this is no shared case.
    let source = "module Top(output int y);
    function automatic int f(); int r = 0; for (int i = 0; i < 1; i++) r++; return r; endfunction
    int a[4] = '{5, 6, 7, 8}; int q[$];
    initial begin q = a.find_index with (item.index(f()) == 1); y = q[0]; $display(\"%0d\", y); end
endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["1"].map(String::from)
    );
}

#[test]
fn force_targets_call_constant_functions() {
    // A call of a function in the bit of a forced select (10.6.2) is a constant
    // function call, also in procedural code (IEEE 1800-2023 13.4.3).
    // Forcing a select of a variable is a language extension, so this is no shared case.
    let source = "module Top(output logic [3:0] y);
    function automatic int f(); int r = 0; for (int i = 0; i < 1; i++) r++; return r; endfunction
    logic [3:0] w = 0;
    initial begin force w[f()] = 1'b1; #1 y = w; $display(\"%b\", y); release w[f()]; end
endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["0010"].map(String::from)
    );
}

#[test]
fn constant_function_calls_ignore_system_tasks_in_selects() {
    // A select of a constant expression folds a call of a function that
    // runs a system task, which a constant function call ignores (IEEE
    // 1800-2023 13.4.3). xezim 0.11.4 runs them, so this is no shared case.
    let source = "module Top(output int r, output int s, output int t);
    function automatic int sh(int x);
        $display(\"sh %0d\", x);
        return x;
    endfunction
    localparam int Q[4] = '{1, 2, 3, 4};
    localparam int P = Q[sh(1)];
    localparam logic [7:0] B = 8'hf0;
    localparam bit b = B[sh(4)];
    localparam logic [3:0] N = B[sh(4) +: 4];
    logic [sh(3):0] w;
    initial begin r = P; s = b; t = N + $bits(w); $display(\"%0d %0d %0d\", r, s, t); end
endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["2 1 19"].map(String::from)
    );
}

#[test]
fn part_select_bounds_fold_calls_that_run_system_tasks() {
    // The bounds of a part-select and the width of an indexed one are
    // constant expressions also in procedural code (IEEE 1800-2023 11.5.1):
    // a call there is a constant function call, which ignores its system
    // tasks (13.4.3), while the start of the indexed select runs at run time
    // and runs them. xezim 0.11.4 rejects calls in part-select bounds, so
    // this is no shared case.
    for source in [
        "module Top(output int r, output int s);
    function automatic int show(int x);
        $display(\"show %0d\", x);
        return x;
    endfunction
    logic [7:0] v = 8'h5a;
    initial begin
        r = v[{show(3)}:0];
        s = v[show(1) +: {show(4)}];
        $display(\"r=%0d s=%0d\", r, s);
    end
endmodule",
        "module Top(output int r, output int s);
    function automatic int show(int x);
        $display(\"show %0d\", x);
        return x;
    endfunction
    logic [7:0] v = 8'h5a;
    initial begin
        r = v[show(3):0];
        s = v[show(1) +: show(4)];
        $display(\"r=%0d s=%0d\", r, s);
    end
endmodule",
    ] {
        assert_eq!(
            super::hierarchical_references::displayed(source),
            ["show 1", "r=10 s=13"].map(String::from)
        );
    }
}

#[test]
fn select_operands_that_call_functions_across_positions_and_contexts() {
    // Every position of a select operand, with a call in each form, in each
    // context. A call in an operand evaluated at run time (a bit or element
    // index, the start of an indexed select, an index of a nested select)
    // runs, and runs its function's system tasks once; a call in an operand
    // that is a constant expression (the bounds of a range, the width of an
    // indexed select, the index of an instance array) is a constant
    // function call, which ignores them (IEEE 1800-2023 11.5.1, 13.4.3,
    // 23.6). `show` and `calc` return their argument, so the values are the
    // same with either.
    let positions = [
        ("m[X]", true, 1, "9"),
        ("v[X]", true, 1, "1'b0"),
        ("v[X:0]", false, 3, "4'h3"),
        ("v[X +: 2]", true, 1, "2'b11"),
        ("v[1 +: X]", false, 2, "2'b11"),
        ("mm[1][X]", true, 2, "9"),
        ("u[X].x", false, 1, "9"),
    ];
    // Plain, in a concatenation, in arithmetic, with named arguments in
    // another order, with a default argument, a static method, a method of
    // an object.
    let forms = [
        "{f}({k})",
        "{{{f}({k})}}",
        "({f}({k}) * 2 - {k})",
        "{f}2(.y(0), .x({k}))",
        "{f}d({k})",
        "K::{f}({k})",
        "obj.{f}({k})",
    ];
    for (select, runtime, k, value) in positions {
        for form in forms {
            // A method of an object is no constant function (13.4.3), so a
            // call of one is no operand of a constant expression: no bound,
            // width or index of an instance array.
            if !runtime && form.starts_with("obj.") {
                continue;
            }
            for context in ["rvalue", "assign", "compound", "nba"] {
                let outputs = ["show", "calc"].map(|function| {
                    let operand = form
                        .replace("{{", "\u{1}")
                        .replace("}}", "\u{2}")
                        .replace("{f}", function)
                        .replace("{k}", &k.to_string())
                        .replace('\u{1}', "{")
                        .replace('\u{2}', "}");
                    let select = select.replace('X', &operand);
                    let statement = match context {
                        "rvalue" => format!("r = {select};"),
                        "assign" => format!("{select} = {value};"),
                        "compound" => format!("{select} += 1;"),
                        _ => format!("{select} <= {value};"),
                    };
                    let source = format!(
                        "class K;
                            static function int show(int a);
                                $display(\"show %0d\", a);
                                return a;
                            endfunction
                            static function int calc(int a);
                                int t = 0;
                                for (int i = 0; i < a; i++) t++;
                                return t;
                            endfunction
                        endclass
                        module Sub;
                            int x = 7;
                        endmodule
                        module Top(output int r);
                            function automatic int show(int a);
                                $display(\"show %0d\", a);
                                return a;
                            endfunction
                            function automatic int calc(int a);
                                int t = 0;
                                for (int i = 0; i < a; i++) t++;
                                return t;
                            endfunction
                            function automatic int show2(int x, int y);
                                $display(\"show %0d\", x);
                                return x + y;
                            endfunction
                            function automatic int calc2(int x, int y);
                                int t = 0;
                                for (int i = 0; i < x; i++) t++;
                                return t + y;
                            endfunction
                            function automatic int showd(int x, int y = 0);
                                $display(\"show %0d\", x);
                                return x + y;
                            endfunction
                            function automatic int calcd(int x, int y = 0);
                                int t = 0;
                                for (int i = 0; i < x; i++) t++;
                                return t + y;
                            endfunction
                            K obj;
                            logic [7:0] v = 8'h5a;
                            int m[4] = '{{1, 2, 3, 4}};
                            int mm[4][4];
                            Sub u[3]();
                            initial begin
                                r = 0;
                                obj = new;
                                for (int i = 0; i < 4; i++) for (int j = 0; j < 4; j++) mm[i][j] = i * 4 + j;
                                {statement}
                                #1 $display(\"r=%0d v=%h m=%0d,%0d,%0d,%0d mm=%0d,%0d,%0d u=%0d,%0d\", r, v, m[0], m[1], m[2], m[3], mm[1][1], mm[1][2], mm[1][3], u[0].x, u[1].x);
                            end
                        endmodule"
                    );
                    (statement, super::hierarchical_references::displayed(&source))
                });
                let [(statement, shown), (_, calculated)] = outputs;
                let shows = shown
                    .iter()
                    .filter(|line| line.starts_with("show "))
                    .count();
                assert_eq!(shows, usize::from(runtime), "{statement}: {shown:?}");
                assert_eq!(shown.last(), calculated.last(), "{statement}");
                assert_eq!(calculated.len(), 1, "{statement}: {calculated:?}");
            }
        }
    }
}

#[test]
fn assignment_operators_keep_the_constant_bounds_of_their_targets() {
    // An assignment operator evaluates the runtime index of its target once
    // (IEEE 1800-2023 11.4.1), while the bounds of a part-select of it stay
    // constant expressions (11.5.1): their call ignores its system task
    // (13.4.3). xezim 0.11.4 rejects calls in part-select bounds, so this is
    // no shared case.
    let source = "module Top(output int r);
    int count = 0;
    int m[4] = '{16, 16, 16, 16};
    function automatic int next();
        count++;
        return 1;
    endfunction
    function automatic int show(int x);
        $display(\"show %0d\", x);
        return x;
    endfunction
    initial begin
        m[next()][show(3):0] += 1;
        $display(\"count=%0d m1=%0d\", count, m[1]);
    end
endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["count=1 m1=17"].map(String::from)
    );
}

#[test]
fn runtime_indices_the_runtime_path_cannot_represent_fold_as_before() {
    // A call with named arguments whose arguments call functions keeps the
    // order of their effects only when it is folded: a runtime index that
    // cannot represent it folds the call, as master does, so its system
    // task does not run, rather than rejecting the design.
    let source = "module Top(output int r);
    function automatic int show2(int x, int y);
        $display(\"show %0d\", x);
        return x + y;
    endfunction
    function automatic int calc(int a);
        int t = 0;
        for (int i = 0; i < a; i++) t++;
        return t;
    endfunction
    logic [7:0] v = 8'h5a;
    initial begin
        r = v[show2(.y(calc(0)), .x(1))];
        $display(\"r=%0d\", r);
    end
endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["r=1"].map(String::from)
    );
}

#[test]
fn constant_operands_take_enum_methods_and_data_queries_of_method_calls() {
    // `num`, `first` and `last` of an enum are constant (IEEE 1800-2023
    // 6.19.5), and a data query does not evaluate its operand (20.6), so they
    // give the bounds and the width of part-selects, also with a method of
    // an object in the query. xezim 0.11.4 rejects both, so this is no
    // shared case.
    let source = "class K;
    function int f(int a); return a; endfunction
    function bit [1:0] g(); return 0; endfunction
endclass
module Top(output int a, output int b, output int c, output int d);
    typedef enum {A, B, C} e_t;
    logic [7:0] v = 8'h5a;
    e_t e;
    string s, t = \"ab\";
    K obj;
    initial begin
        obj = new;
        a = v[e.num():0];
        b = v[e.last():e.first()];
        c = v[1 +: $bits(obj.g())];
        s = {obj.f(2){t}};
        d = s.len();
        $display(\"%0d %0d %0d %0d\", a, b, c, d);
    end
endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["10 2 1 4"].map(String::from)
    );
}

#[test]
fn part_select_bounds_take_next_of_constant_enums() {
    // `next` of an enum parameter is a constant expression (IEEE 1800-2023
    // 6.19.5.3, 11.2.1). xezim 0.11.4 rejects enum methods in bounds, so
    // this is no shared case.
    let source = "module Top(output int a, output int b);
    typedef enum {A, B, C} e_t;
    localparam e_t p = A;
    logic [7:0] v = 8'h5a;
    initial begin
        a = v[p.next():0];
        b = v[p.next().next():p.next()];
        $display(\"%0d %0d\", a, b);
    end
endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["2 1"].map(String::from)
    );
}

#[test]
fn string_replications_of_conditionals_take_counts_from_methods_of_objects() {
    // A replication of strings may have a count that is not constant
    // (IEEE 1800-2023 11.4.12.2), also of a conditional of strings. xezim
    // 0.11.4 gives `ab ab` for the first, so this is no shared case.
    let source = "class K;
    function int f(int a); return a; endfunction
endclass
module Top(output int d);
    string s, t = \"ab\", u = \"xyz\";
    bit flag = 1;
    K obj;
    initial begin
        obj = new;
        s = {obj.f(2){flag ? t : u}};
        d = s.len();
        $display(\"%0d %s\", d, s);
        flag = 0;
        s = {obj.f(2){flag ? t : u}};
        $display(\"%0d %s\", s.len(), s);
    end
endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["4 abab", "6 xyzxyz"].map(String::from)
    );
}

#[test]
fn constant_operands_take_enum_methods_of_method_results_and_type_operators_of_method_calls() {
    // `num` and `last` of an enum value do not depend on the value (IEEE
    // 1800-2023 6.19.5), and a type operator does not evaluate its operand
    // (6.23). xezim 0.11.4 rejects enum methods in bounds, so this is no
    // shared case.
    let source = "class K;
    function int f(int a); return a; endfunction
    function bit [1:0] g(); return 0; endfunction
endclass
module Top(output int a, output int b, output int c);
    typedef enum {A, B, C} e_t;
    logic [7:0] v = 8'h5a;
    e_t e = B;
    K obj;
    initial begin
        obj = new;
        a = v[e.next().num():0];
        b = v[e.next().prev().last():e.first()];
        c = {<<type(obj.g()){v}};
        $display(\"%0d %0d %0d\", a, b, c);
    end
endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["10 2 -1526726656"].map(String::from)
    );
}
