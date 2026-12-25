//! Timing control: `#delay`, `@(event)` and `wait` in processes, driven
//! through the timed `Simulation`. `scripts/run-vtest.py` runs the shared
//! timing cases; their backends, including the serialized native image, are
//! in `crates/celox/vtest.toml`.

use num_bigint::BigUint;

#[test]
fn level_lists_share_an_ordinary_procedural_target() {
    let source = r#"
        module Top(output bit value);
            timeunit 1ps / 1ps;
            bit a, b, c;
            always @(a) value = 0;
            always @(b or c) value = 1;
            initial begin #1 a = 1; #1 b = 1; #1 a = 0; #1 c = 1; end
        endmodule
    "#;
    for four_state in [false, true] {
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("level_lists.sv"))],
            "Top",
        )
        .four_state(four_state)
        .build()
        .unwrap();
        let value = sim.signal("value");
        for (tick, expected) in [(1, 0u8), (2, 1), (3, 0), (4, 1)] {
            sim.run_until(tick).unwrap();
            assert_eq!(
                sim.get(value),
                BigUint::from(expected),
                "{tick}, four_state={four_state}"
            );
        }
    }
}

#[test]
fn timed_task_activations_survive_each_optimization_level() {
    let source = r#"
        module Top(output int a, b);
            timeunit 1ps / 1ps;
            task automatic pulse(input int d, input int v, output int r);
                int saved[2];
                saved[0] = v;
                saved[1] = v + 1;
                #d;
                r = saved[0] + saved[1];
            endtask
            initial begin a = 0; pulse(5, 10, a); end
            initial begin b = 0; #1; pulse(2, 20, b); end
        endmodule
    "#;
    for level in [
        celox::OptLevel::O0,
        celox::OptLevel::O1,
        celox::OptLevel::O2,
    ] {
        for four_state in [false, true] {
            let mut simulation = celox::Simulation::from_sv_sources(
                vec![(source, std::path::Path::new("optimized_task.sv"))],
                "Top",
            )
            .opt_level(level)
            .four_state(four_state)
            .build()
            .unwrap();
            let a = simulation.signal("a");
            let b = simulation.signal("b");
            simulation.run_until(3).unwrap();
            assert_eq!(
                simulation.get(a),
                0u32.into(),
                "{level:?} four_state={four_state}"
            );
            assert_eq!(
                simulation.get(b),
                41u32.into(),
                "{level:?} four_state={four_state}"
            );
            simulation.run_until(5).unwrap();
            assert_eq!(
                simulation.get(a),
                21u32.into(),
                "{level:?} four_state={four_state}"
            );
        }
    }
}

#[test]
fn full_module_path_delays_each_gate_from_its_first_effective_edge() {
    let source = r#"
        module Top(input wire a, b, output wire y, z);
            timeunit 1ns / 1ps;
            or (y, a, b);
            and (z, a, b);
            specify (a,b *> y,z)=0.4; endspecify
        endmodule
    "#;
    for four_state in [false, true] {
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("full_path.sv"))],
            "Top",
        )
        .four_state(four_state)
        .build()
        .unwrap();
        let [a, b, y, z] = ["a", "b", "y", "z"].map(|name| sim.signal(name));
        sim.run_until(0).unwrap();
        sim.modify(|io| {
            io.set(a, 0u8);
            io.set(b, 0u8);
        })
        .unwrap();
        sim.run_until(400).unwrap();
        // A 399 ps pulse is rejected by the 400 ps inertial path.
        sim.modify(|io| io.set(a, 1u8)).unwrap();
        sim.run_until(799).unwrap();
        sim.modify(|io| io.set(a, 0u8)).unwrap();
        sim.run_until(801).unwrap();
        assert_eq!(sim.get(y), 0u8.into());

        // The second edge changes only the AND result. The pending OR
        // update must still arrive 400 ps after the first edge.
        sim.run_until(900).unwrap();
        sim.modify(|io| io.set(a, 1u8)).unwrap();
        sim.run_until(1100).unwrap();
        sim.modify(|io| io.set(b, 1u8)).unwrap();
        for (time, or, and) in [(1299, 0u8, 0u8), (1300, 1, 0), (1499, 1, 0), (1500, 1, 1)] {
            sim.run_until(time).unwrap();
            assert_eq!(sim.get(y), or.into(), "at {time}, four_state={four_state}");
            assert_eq!(sim.get(z), and.into(), "at {time}, four_state={four_state}");
        }
    }
}

#[test]
fn time_literal_delays_round_at_scope_precision() {
    let source = r#"
        module Fine(output bit done);
            timeunit 1ns / 1ps;
            initial begin #2.75ns; done = 1; end
        endmodule
        module Coarse(output bit done);
            timeunit 1ns / 100ps;
            initial begin #(2.75ns); done = 1; end
        endmodule
        module Top(output bit fine, coarse);
            timeunit 1ns / 1ps;
            Fine f(fine); Coarse c(coarse);
        endmodule
    "#;
    let mut sim = celox::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("scope_precision.sv"))],
        "Top",
    )
    .build()
    .unwrap();
    let fine = sim.signal("fine");
    let coarse = sim.signal("coarse");
    sim.run_until(2749).unwrap();
    assert_eq!(sim.get(fine), 0u8.into());
    assert_eq!(sim.get(coarse), 0u8.into());
    sim.run_until(2750).unwrap();
    assert_eq!(sim.get(fine), 1u8.into());
    assert_eq!(sim.get(coarse), 0u8.into());
    sim.run_until(2799).unwrap();
    assert_eq!(sim.get(coarse), 0u8.into());
    sim.run_until(2800).unwrap();
    assert_eq!(sim.get(coarse), 1u8.into());
}

/// A real delay is rounded at its scope's precision with ties away from
/// zero (IEEE 1800-2023 3.14.1, 6.12.1): 2.7505 ns waits 2751 ps at 1 ps,
/// and 2.75 ns waits 2.8 ns at 100 ps.
#[test]
fn real_delays_round_at_scope_precision() {
    let source = r#"
        module Fine(output int stage);
            timeunit 1ns / 1ps;
            real r = 2.7505;
            initial begin #r stage = 1; #1.5 stage = 2; end
        endmodule
        module Coarse(output int stage);
            timeunit 1ns / 100ps;
            real r = 2.75;
            shortreal half = 0.05;
            initial begin #r stage = 1; #1.25 stage = 2; #half stage = 3; end
        endmodule
        module Top(output int fine, coarse);
            timeunit 1ns / 1ps;
            Fine f(fine); Coarse c(coarse);
        endmodule
    "#;
    for level in [celox::OptLevel::O0, celox::OptLevel::O1] {
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("real_delays.sv"))],
            "Top",
        )
        .opt_level(level)
        .build()
        .unwrap();
        let fine = sim.signal("fine");
        let coarse = sim.signal("coarse");
        // (time in ps, fine stage, coarse stage)
        for (time, f, c) in [
            (2750u64, 0u32, 0u32),
            (2751, 1, 0),
            (2799, 1, 0),
            (2800, 1, 1),
            (4099, 1, 1),
            (4100, 1, 2),
            (4199, 1, 2),
            (4200, 1, 3),
            (4250, 1, 3),
            (4251, 2, 3),
        ] {
            sim.run_until(time).unwrap();
            assert_eq!(sim.get(fine), f.into(), "{level:?} fine at {time}");
            assert_eq!(sim.get(coarse), c.into(), "{level:?} coarse at {time}");
        }
    }
}

/// The variables of an event expression, `$event[k]` and its copies of
/// process-local operands, are state like the process slots: a state file
/// keeps them, while the signal listing and the waveform leave them out.
#[test]
fn event_expression_variables_are_hidden_state() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.vcd");
    let design = |dump: &str| {
        format!(
            r#"
            module Top(output bit [7:0] count);
                bit a;
                task automatic await(input bit i); @(a ^ i); endtask
                {dump}
                initial forever begin await(1); count = count + 8'd1; end
                initial begin #1; a = 1; end
            endmodule
        "#
        )
    };
    let traced = design(&format!(
        r#"initial begin $dumpfile("{}"); $dumpvars(0, Top); end"#,
        path.display()
    ));
    let mut simulation = celox::Simulation::from_sv_sources(
        vec![(traced.as_str(), std::path::Path::new("events.sv"))],
        "Top",
    )
    .build()
    .unwrap();
    simulation.run_until(2000).unwrap();
    assert_eq!(simulation.get(simulation.signal("count")), 1u8.into());
    simulation.flush_vcd().unwrap();
    let waveform = std::fs::read_to_string(&path).unwrap();
    assert!(waveform.contains(" count $end"), "{waveform}");
    assert!(!waveform.contains("$event"), "{waveform}");

    let plain = design("");
    let mut simulation = celox::Simulation::from_sv_sources(
        vec![(plain.as_str(), std::path::Path::new("events.sv"))],
        "Top",
    )
    .build()
    .unwrap();
    simulation.run_until(2000).unwrap();
    assert!(
        simulation
            .named_signals()
            .iter()
            .all(|signal| !signal.name.starts_with('$')),
        "{:?}",
        simulation
            .named_signals()
            .iter()
            .map(|signal| &signal.name)
            .collect::<Vec<_>>()
    );
    let state = simulation.save_state().unwrap();
    // A store of the process does not make the variable a counted signal.
    assert!(
        !state
            .objects
            .iter()
            .any(|object| object.path.starts_with("$counter[$event")),
        "{:?}",
        state.objects
    );
    for name in ["$event[0]", "$event[0].arg[0]", "$initial[0].status"] {
        assert!(
            state
                .objects
                .iter()
                .any(|object| object.path == name && object.role == celox::StateRole::State),
            "{name}: {:?}",
            state.objects
        );
    }
}

#[test]
fn static_task_event_tracks_both_the_signal_and_the_shared_argument() {
    let source = r#"
        module Top(output int indexed_at, changed_at);
            timeunit 1ps / 1ps;
            bit [1:0] ack;
            bit flag;
            task indexed(input bit p);
                @(posedge ack[p]); indexed_at = $time;
            endtask
            task changed(input bit x);
                if (!x) begin @(flag ^ x); changed_at = $time; end
            endtask
            initial indexed(1);
            initial changed(0);
            initial begin
                #1 ack[0] = 1;
                #1 changed(1);
                #1 ack[1] = 1;
            end
        endmodule
    "#;
    for four_state in [false, true] {
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("static_event.sv"))],
            "Top",
        )
        .four_state(four_state)
        .build()
        .unwrap();
        sim.run_until(4).unwrap();
        assert_eq!(sim.get(sim.signal("indexed_at")), BigUint::from(3u8));
        assert_eq!(sim.get(sim.signal("changed_at")), BigUint::from(2u8));
    }
}

#[test]
fn event_expressions_with_effects_are_rejected() {
    for (event, construct) in [
        (
            "count_up(a)",
            "impure call `count_up` in an event expression",
        ),
        ("$time", "impure call `$time` in an event expression"),
    ] {
        let source = format!(
            r#"
            module Top;
                bit a;
                int calls;
                function automatic bit count_up(input bit v); calls++; return v; endfunction
                task t(input bit x); @({event}); endtask
                initial t(0);
            endmodule
        "#
        );
        let error = celox::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("effects.sv"))],
            "Top",
        )
        .build()
        .err()
        .unwrap_or_else(|| panic!("`@({event})` must be rejected"))
        .to_string();
        assert!(error.contains(construct), "{event}: {error}");
    }
}

/// An `always_ff` whose event is not an edge of a variable (a member or a
/// bit of one, an expression, `edge`) runs as a process, as a plain `always`
/// of that shape does (IEEE 1800-2023 9.2.2.4, 9.4.2).
#[test]
fn always_ff_edges_of_expressions_run_as_processes() {
    let source = r#"`timescale 1ns/1ns
module top;
  typedef struct packed { logic clk; logic op; } tag_s;
  tag_s tag = '0;
  logic [3:0] v = '0;
  logic clk = 0, en = 0;
  int member = 0, bit_select = 0, gated = 0, both = 0;
  always_ff @(posedge tag.clk) member <= member + 1;
  always_ff @(posedge v[1]) bit_select <= bit_select + 1;
  always_ff @(posedge (clk & en)) gated <= gated + 1;
  always_ff @(edge clk) both <= both + 1;
  initial begin
    #1 tag.clk = 1; v = 4'b0010; clk = 1;
    #1 tag.op = 1; v = 4'b0011; clk = 0;
    #1 tag.clk = 0; v = 4'b0001; en = 1;
    #1 tag.clk = 1; v = 4'b0110; clk = 1;
    #1 $display("%0d %0d %0d %0d", member, bit_select, gated, both);
    $finish;
  end
endmodule"#;
    for four_state in [false, true] {
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("always_ff_edges.sv"))],
            "top",
        )
        .four_state(four_state)
        .build()
        .unwrap();
        sim.run_until(10).unwrap();
        let lines: Vec<_> = sim
            .drain_runtime_events()
            .into_iter()
            .filter_map(|event| match event {
                celox::RuntimeEvent::Display { message } => {
                    Some(String::from_utf8_lossy(&message).into_owned())
                }
                _ => None,
            })
            .collect();
        assert_eq!(lines, ["2 2 1 3"], "four_state={four_state}");
    }
}

/// A flip-flop whose asynchronous reset is a member of a structure port, as
/// register blocks generated by PeakRDL write it (Caliptra's
/// `@(posedge clk or negedge hwif_in.reset_b)`), runs as a process that
/// takes both edges (IEEE 1800-2023 9.2.2.4, 9.4.2).
#[test]
fn always_ff_with_a_reset_member_of_a_structure_port() {
    let source = r#"`timescale 1ns/1ns
typedef struct packed { logic [3:0] data; logic reset_b; logic [2:0] pad; } hwif_t;
module regs(input logic clk, input hwif_t hwif_in, output logic [3:0] q);
  always_ff @(posedge clk or negedge hwif_in.reset_b) begin
    if (!hwif_in.reset_b) q <= 0;
    else q <= q + 1;
  end
endmodule
module top;
  logic clk = 0;
  hwif_t h = '0;
  logic [3:0] q;
  regs r(.clk, .hwif_in(h), .q);
  always #5 clk = ~clk;
  initial begin
    #12 h.reset_b = 1;
    repeat (3) begin @(posedge clk); #1 $display("%0t q=%0d", $time, q); end
    h.reset_b = 0;
    #1 $display("%0t q=%0d", $time, q);
    $finish;
  end
endmodule"#;
    for four_state in [false, true] {
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("reset_member.sv"))],
            "top",
        )
        .four_state(four_state)
        .build()
        .unwrap();
        sim.run_until(100).unwrap();
        let lines: Vec<_> = sim
            .drain_runtime_events()
            .into_iter()
            .filter_map(|event| match event {
                celox::RuntimeEvent::Display { message } => {
                    Some(String::from_utf8_lossy(&message).into_owned())
                }
                _ => None,
            })
            .collect();
        // Icarus Verilog 13.0 prints the same lines.
        assert_eq!(
            lines,
            ["16 q=1", "26 q=2", "36 q=3", "37 q=0"],
            "four_state={four_state}"
        );
    }
}

/// An `always_ff` that runs as a process keeps the rule for the variables
/// it writes through a hierarchical name: the module that declares one may
/// not write it too (IEEE 1800-2023 9.2.2.4).
#[test]
fn always_ff_run_as_a_process_is_the_only_writer_of_a_hierarchical_target() {
    for (event, accepted) in [("posedge v[0]", false), ("v", false)] {
        for keyword in ["always_ff", "always"] {
            let source = format!(
                "module child; logic q; initial q = 0; endmodule \
                 module top; logic [1:0] v; child c (); {keyword} @({event}) c.q <= 1; endmodule"
            );
            let result = celox::Simulation::from_sv_sources(
                vec![(&source, std::path::Path::new("foreign.sv"))],
                "top",
            )
            .build();
            // A plain `always` may share the variable with an `initial`.
            let expected = accepted || keyword == "always";
            match result {
                Ok(_) => assert!(expected, "{keyword} @({event}): accepted"),
                Err(error) => {
                    let error = error.to_string();
                    assert!(
                        !expected && error.contains("an always_ff process"),
                        "{keyword} @({event}): {error}"
                    );
                }
            }
        }
    }
}

/// The module of an `always_ff` that runs as a process may not have a
/// variable it writes written by another module either, also only once
/// (IEEE 1800-2023 9.2.2.4); a plain `always` of that shape may share it.
#[test]
fn always_ff_run_as_a_process_excludes_hierarchical_writers() {
    for keyword in ["always_ff", "always"] {
        let source = format!(
            "module child (input logic clk, input logic en); logic q; \
             {keyword} @(posedge (clk & en)) q <= 1; endmodule \
             module top; logic clk, en; child c (.clk(clk), .en(en)); initial c.q = 0; endmodule"
        );
        let result = celox::Simulation::from_sv_sources(
            vec![(&source, std::path::Path::new("local_ff.sv"))],
            "top",
        )
        .build();
        match result {
            Ok(_) => assert_eq!(keyword, "always", "{keyword}: accepted"),
            Err(error) => {
                let error = error.to_string();
                assert!(
                    keyword == "always_ff" && error.contains("an always_ff process"),
                    "{keyword}: {error}"
                );
            }
        }
    }
}

/// Timing features Celox does not implement yet are rejected with a message
/// naming the construct and its tracking issue, instead of being ignored.
/// The comments name the issue that implements a feature when the message
/// still points to the roadmap.
#[test]
fn unimplemented_timing_features_are_rejected() {
    for (body, construct, issue) in [
        (
            "event e; initial ->> @* e;",
            "implicit nonblocking event trigger control",
            88,
        ),
        (
            "bit a; task t(input bit x); wait (a ^ x); endtask initial t(0);",
            "wait condition reading a static task argument",
            88,
        ),
        (
            "bit a; function automatic bit f(); a = ~a; return a; endfunction initial @(f());",
            "impure call `f` in an event expression",
            88,
        ),
        (
            "bit a, y; int d; assign #(-1,d) y = a;",
            "delayed continuous assignment",
            444,
        ),
    ] {
        let source = format!("module Top; {body} endmodule");
        let error = celox::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("unimplemented.sv"))],
            "Top",
        )
        .build()
        .err()
        .unwrap_or_else(|| panic!("`{body}` must be rejected"))
        .to_string();
        // The report wraps long lines behind a `│` gutter.
        let error = error
            .split(|c: char| c.is_whitespace() || c == '│')
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            error.contains(&format!("[tracking issue #{issue}]"))
                && error.contains(&format!("Unsupported SystemVerilog construct: {construct}")),
            "{body}: {error}"
        );
    }
}

/// A real has no least significant bit, so no edge event control applies to
/// one (IEEE 1800-2023 6.12); a change of its value is an event.
#[test]
fn edge_events_of_reals_are_errors() {
    for (body, edge) in [
        ("real r; initial @(posedge r);", "posedge"),
        ("real r; int n; always @(negedge r) n++;", "negedge"),
        ("real r; initial @(edge (r * 2.0));", "edge"),
        (
            "shortreal r; bit c; int n; always @(posedge c or posedge r) n++;",
            "posedge",
        ),
    ] {
        let source = format!("module Top; {body} endmodule");
        let error = celox::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("real_edge.sv"))],
            "Top",
        )
        .build()
        .err()
        .unwrap_or_else(|| panic!("`{body}` must be rejected"))
        .to_string();
        assert!(
            error.contains(&format!("`{edge}` of a real expression")),
            "{body}: {error}"
        );
    }
    let source = "module Top; real r; initial @(r); endmodule";
    celox::Simulation::from_sv_sources(vec![(source, std::path::Path::new("real.sv"))], "Top")
        .build()
        .expect("a change of a real is an event");
}

/// Only `initial` and `always` processes may suspend (IEEE 1800-2023
/// 9.2.2.2, 9.2.2.4 and 13.4); a timing control elsewhere is an error.
#[test]
fn timing_controls_outside_suspendable_processes_are_rejected() {
    for (body, construct) in [
        (
            "bit a, y; always_comb begin #1 y = a; end",
            "delay control in an always_comb or always_ff body",
        ),
        (
            "bit clk, a, q; always_ff @(posedge clk) begin @(a); q <= a; end",
            "event control in an always_comb or always_ff body",
        ),
        (
            "bit a; function automatic bit f(); #1; return a; endfunction",
            "delay control in a function",
        ),
        (
            "bit q; task t(); #1 q = 1; endtask always_comb t();",
            "timed task call in an always_comb body",
        ),
        (
            "bit q, e; task t(); #1 q = 1; endtask always_latch if (e) t();",
            "timed task call in an always_latch body",
        ),
    ] {
        let source = format!("module Top; {body} endmodule");
        let error = celox::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("outside.sv"))],
            "Top",
        )
        .build()
        .err()
        .unwrap_or_else(|| panic!("`{body}` must be rejected"))
        .to_string();
        assert!(error.contains(construct), "{body}: {error}");
    }
}

/// The default of an omitted task argument is read by the call, so an
/// `always @*` that calls the task waits on what the default reads, as for a
/// combinational `always @*`. Icarus 13.0 agrees; Verilator 5.052 does not
/// wake the process.
#[test]
fn always_star_timed_task_calls_wait_on_omitted_argument_defaults() {
    let source = r#"
        module Top(output logic [7:0] y);
            timeunit 1ns / 1ns;
            logic [7:0] a = 8'd0;
            logic [7:0] y_r = 8'd0;
            task automatic delayed(input logic [7:0] v = a);
                #1 y_r = v;
            endtask
            always @* delayed();
            initial #2 a = 8'd5;
            assign y = y_r;
        endmodule
    "#;
    let mut sim = celox::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("star_default.sv"))],
        "Top",
    )
    .build()
    .unwrap();
    sim.run_until(2).unwrap();
    assert_eq!(sim.get(sim.signal("y")), 0u8.into());
    sim.run_until(4).unwrap();
    assert_eq!(sim.get(sim.signal("y")), 5u8.into());
}

/// An `always @*` that is still in a timed task when a variable of its event
/// list changes misses the change: its event control waits only for changes
/// after it is reached again (IEEE 1800-2023 9.4.2). Icarus 13.0 agrees;
/// Verilator 5.052 reruns the call for the missed change.
#[test]
fn always_star_timed_task_calls_miss_changes_while_suspended() {
    let source = r#"
        module Top(output logic [7:0] y);
            timeunit 1ns / 1ns;
            logic [7:0] a = 8'd0;
            logic [7:0] y_r = 8'd0;
            task automatic delayed(input logic [7:0] v);
                #2 y_r = v + 8'd1;
            endtask
            always @* delayed(a);
            initial begin
                #1 a = 8'd5;
                #1 a = 8'd6;
                #5 a = 8'd7;
            end
            assign y = y_r;
        endmodule
    "#;
    let mut sim = celox::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("star_missed.sv"))],
        "Top",
    )
    .build()
    .unwrap();
    sim.run_until(6).unwrap();
    assert_eq!(
        sim.get(sim.signal("y")),
        6u8.into(),
        "a = 6 came while suspended"
    );
    sim.run_until(10).unwrap();
    assert_eq!(sim.get(sim.signal("y")), 8u8.into());
}

/// A nonblocking site stages its value (`NbaSite::pending`) only if its
/// target has no other writer and nothing observes the order of the
/// updates in the NBA region: no wait reads the target, directly or through
/// combinational logic, including the `$event` variable of an expression
/// event. Every other site keeps the ordered queue.
#[test]
fn nonblocking_sites_stage_only_unobserved_targets_with_one_writer() {
    let source = r#"
        module Top(output logic [7:0] q, output bit seen_wait, seen_comb, e_at_resume);
            timeunit 1ps / 1ps;
            logic [7:0] stim = 8'd0, blocking = 8'd0, r = 8'd0;
            logic a = 1'b0, b = 1'b0, d = 1'b0, e = 1'b0, s = 1'b0, en = 1'b1, clk = 1'b0;
            logic [7:0] hits = 8'd0;
            wire c = d & ~e;
            always #5 clk = ~clk;
            initial forever @(posedge clk) stim <= stim + 8'd3;
            always_ff @(posedge clk) r <= stim;
            initial begin #2; a <= 1'b1; b <= 1'b1; d <= 1'b1; e <= 1'b1; end
            initial begin #10; b <= 1'b1; e <= 1'b1; end
            initial begin wait (a && !b); seen_wait = 1'b1; end
            initial begin @(posedge c); seen_comb = 1'b1; e_at_resume = e; end
            initial forever @(posedge clk) s <= ~s;
            initial forever @(posedge (s & en)) hits = hits + 8'd1;
            initial begin #1; blocking <= 8'd1; #1 blocking = 8'd2; end
            initial begin #1; q <= stim; end
        endmodule
    "#;
    let simulation = celox::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("staged_sites.sv"))],
        "Top",
    )
    .build()
    .unwrap();
    let program = simulation.program();
    let mut staged: Vec<_> = ["stim", "blocking", "a", "b", "d", "e", "s", "q"]
        .into_iter()
        .filter(|name| {
            let target = program.get_addr(&[], &[name]).unwrap();
            program
                .runtime_schema
                .nba_sites
                .iter()
                .filter(|site| site.target == target)
                .all(|site| site.pending.is_some())
        })
        .collect();
    staged.sort_unstable();
    assert_eq!(staged, ["stim"]);

    // Celox samples edges after each ordered update (4.5, 4.6, 9.4.2).
    // Raising d produces an edge on c before e rises. The awakened
    // process runs after the batch and sees e high. A level-sensitive
    // wait rechecks its condition then, when b is already high.
    let mut sim = celox::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("staged_sites.sv"))],
        "Top",
    )
    .build()
    .unwrap();
    sim.run_until(26).unwrap();
    assert_eq!(sim.get(sim.signal("seen_wait")), 0u8.into());
    assert_eq!(sim.get(sim.signal("seen_comb")), 1u8.into());
    assert_eq!(sim.get(sim.signal("e_at_resume")), 1u8.into());
    assert_eq!(sim.get(sim.signal("q")), 0u8.into());
    assert_eq!(sim.get(sim.signal("stim")), 9u8.into());
    assert_eq!(sim.get(sim.signal("r")), 6u8.into());
    assert_eq!(sim.get(sim.signal("hits")), 2u8.into());
}

/// The narrow updates case covers staged and queued sites alike.
#[test]
fn narrow_nonblocking_updates_cover_staged_and_queued_sites() {
    let design = celox_test_suite::sv::cases()
        .find(|case| case.name == "timing::narrow_nonblocking_updates_keep_the_other_bits")
        .unwrap()
        .design();
    let sources = design
        .sources
        .iter()
        .map(|source| (source.text.as_str(), source.path.as_path()))
        .collect::<Vec<_>>();
    let simulation = celox::Simulation::from_sv_sources(sources, &design.top)
        .build()
        .unwrap();
    let program = simulation.program();
    let staged = |name: &str| {
        let target = program.get_addr(&[], &[name]).unwrap();
        let sites = program
            .runtime_schema
            .nba_sites
            .iter()
            .filter(|site| site.target == target)
            .collect::<Vec<_>>();
        assert!(!sites.is_empty(), "{name}");
        sites.iter().all(|site| site.pending.is_some())
    };
    for name in ["p", "w", "x"] {
        assert!(staged(name), "{name} stages its update");
    }
    for name in ["q", "v", "y"] {
        assert!(!staged(name), "{name} queues its updates");
    }
}

/// An edge whose evaluation a `$fatal` ends before its commit leaves no
/// held write of a watched variable behind: when the host continues, the
/// later edges rewrite `y[0]` to its own value and wake no waiter.
#[test]
fn runtime_error_before_a_commit_leaves_no_held_writes() {
    let source = r#"
        module Top(output bit [1:0] y, output int n, r, f);
            timeunit 1ns / 1ns;
            bit clk, bad = 1;
            initial y = 2'b01;
            always_ff @(posedge clk) begin
                if (bad) begin y[0] <= 0; $fatal(1, "bad edge"); end
                else begin y[0] <= 1; y[0] <= 1; end
            end
            initial #2 forever begin @(y); n++; end
            initial #2 forever begin @(posedge y); r++; end
            initial #2 forever begin @(negedge y); f++; end
            initial begin
                #1 clk = 1;
                #1 clk = 0; bad = 0;
                #1 clk = 1;
                #1 clk = 0;
                #1 clk = 1;
            end
        endmodule
    "#;
    let mut backends = vec!["cranelift", "cranelift-parallel"];
    if cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
        backends.extend(["native", "native-parallel"]);
    }
    for backend in backends {
        let builder = celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("held_after_error.sv"))],
            "Top",
        );
        let builder = if backend.ends_with("-parallel") {
            builder
                .threads(4)
                .parallel_partition(celox::ParallelPartition::Always)
        } else {
            builder
        };
        // The backends build different simulation types.
        macro_rules! check {
            ($sim:expr) => {{
                let mut sim = $sim.unwrap();
                let [y, n, r, f] = ["y", "n", "r", "f"].map(|name| sim.signal(name));
                assert!(
                    sim.run_until(1).is_err(),
                    "{backend}: the first edge reports $fatal"
                );
                sim.run_until(10).unwrap();
                assert_eq!(sim.get(y), 1u8.into(), "{backend}");
                for (signal, label) in [(n, "n"), (r, "r"), (f, "f")] {
                    assert_eq!(sim.get(signal), 0u32.into(), "{backend}: {label}");
                }
            }};
        }
        if backend.starts_with("native") {
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            check!(builder.build_native());
        } else {
            check!(builder.build_cranelift());
        }
    }
}

#[test]
fn delays_named_by_parameters_precede_parenthesized_conditionals() {
    // An unparenthesized delay value is an identifier, so in `#Tp (c) ? a :
    // b` the parentheses begin the delayed conditional (IEEE 1800-2023
    // A.2.2.3, 9.4.5), as in the OpenCores SPI clock generator.
    let source = r#"
        package timing; timeunit 1ns / 1ns; parameter Tp = 2; endpackage
        module Top(output logic [7:0] q, output logic [7:0] r);
            timeunit 1ns / 1ns;
            parameter Tp = 2;
            logic en = 1;
            initial begin
                q = 0; r = 0;
                q <= #Tp (en && q == 0) ? 8'h11 : 8'h22;
                r = #timing::Tp (!en) ? 8'h33 : 8'h44;
            end
        endmodule
    "#;
    let mut sim = celox::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("delay_name.sv"))],
        "Top",
    )
    .build()
    .unwrap();
    let (q, r) = (sim.signal("q"), sim.signal("r"));
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(q), BigUint::from(0u8));
    sim.run_until(3).unwrap();
    assert_eq!(sim.get(q), BigUint::from(0x11u8));
    assert_eq!(sim.get(r), BigUint::from(0x44u8));
}

#[test]
fn timing_controls_precede_parenthesized_expressions() {
    // A delay value or event name takes no arguments, so in `#1 (a | b)`,
    // `#(2) (a | b)` and `@e (a | b)` the parentheses begin the controlled
    // expression (IEEE 1800-2023 A.2.2.3, A.6.5), as in the OpenCores GPIO
    // `rgpio_ints <= #1 (rgpio_ints | ...)`. Each right side is evaluated
    // when the statement runs and assigned after the control (9.4.5).
    let source = r#"
        module Top(output logic [3:0] q, r, s, t);
            timeunit 1ns / 1ns;
            event e;
            logic [3:0] a = 4'h1, b = 4'h2;
            initial begin
                q = 0; r = 0; s = 0; t = 0;
                q <= #1 (a | b);
                r <= #(2) (a | b) & 4'h3;
                t = #1 ((a | 4'h8));
                s = @e (a | b);
            end
            initial begin #2 a = 4'h4; #2 -> e; end
        endmodule
    "#;
    let mut sim = celox::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("delay_paren.sv"))],
        "Top",
    )
    .build()
    .unwrap();
    let (q, r, s, t) = (
        sim.signal("q"),
        sim.signal("r"),
        sim.signal("s"),
        sim.signal("t"),
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(q), BigUint::from(0u8));
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(q), BigUint::from(3u8));
    assert_eq!(sim.get(r), BigUint::from(0u8));
    assert_eq!(sim.get(t), BigUint::from(9u8));
    sim.run_until(3).unwrap();
    assert_eq!(sim.get(r), BigUint::from(3u8));
    assert_eq!(sim.get(s), BigUint::from(0u8));
    sim.run_until(5).unwrap();
    // `s` took `a | b` at 1 ns, before `a` changed at 3 ns.
    assert_eq!(sim.get(s), BigUint::from(3u8));
}

#[test]
fn delayed_nonblocking_updates_survive_checkpoint_and_state_file() {
    let source = r#"
        module Top(input bit [63:0] delay_ticks, output logic [7:0] q);
            timeunit 1ns / 1ns;
            initial begin
                q=0; q <= #3 8'h11; q <= #6 8'h22;
                // IEEE 1800-2023 9.4.1: negative delays use the time width.
                q <= #(4'shf) 8'hee;
                q <= #(-1) 8'hff;
                q <= #(delay_ticks) 8'h0;
                q <= #(delay_ticks + 64'h100000001) 8'h33;
            end
        endmodule
    "#;
    for four_state in [false, true] {
        let build = || {
            celox::Simulation::from_sv_sources(
                vec![(source, std::path::Path::new("delayed_state.sv"))],
                "Top",
            )
            .four_state(four_state)
            .build()
            .unwrap()
        };
        let mut sim = build();
        let q = sim.signal("q");
        sim.run_until(1).unwrap();
        let saved = sim.checkpoint().unwrap();
        let mut bytes = Vec::new();
        sim.save_state().unwrap().write_to(&mut bytes).unwrap();
        let file = celox::StateFile::read_from(bytes.as_slice()).unwrap();
        let pending = &file.schedule.as_ref().unwrap().processes.delayed_nba;
        assert_eq!(
            pending.iter().map(|(time, _, _)| *time).collect::<Vec<_>>(),
            [3, 6, 0x100000001, u64::MAX, u64::MAX]
        );
        let mut loaded = build();
        loaded.load_state(&file).unwrap();
        let loaded_q = loaded.signal("q");
        for (time, expected) in [(4, 0x11u8), (7, 0x22), (0x100000001, 0x33)] {
            sim.run_until(time).unwrap();
            loaded.run_until(time).unwrap();
            assert_eq!(sim.get(q), BigUint::from(expected));
            assert_eq!(loaded.get(loaded_q), BigUint::from(expected));
        }
        sim.restore(&saved).unwrap();
        sim.run_until(4).unwrap();
        assert_eq!(sim.get(q), BigUint::from(0x11u8));
    }
}

/// The baselines of waits on a counted variable survive a state file: a
/// simulation loaded between two pulses of `y` wakes the waiters as the
/// uninterrupted one does, and saves the same baselines again.
#[test]
fn counted_wait_baselines_survive_a_state_file() {
    let source = r#"
        module Top(output int n, r);
            timeunit 1ns / 1ns;
            bit a, b, c;
            logic y;
            always_comb begin y = 0; if (a) y = 1; c = b; end
            initial #1 forever begin @(y); n++; end
            initial #1 forever begin @(posedge y); r++; end
            initial begin
                #2 a = 1;
                #1 b = 1;
                #1 b = 0;
                #1 b = 1;
                #1 a = 0;
            end
        endmodule
    "#;
    let build = |four_state: bool| {
        celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("counted_state.sv"))],
            "Top",
        )
        .four_state(four_state)
        .build()
        .unwrap()
    };
    let through_bytes = |file: &celox::StateFile| {
        let mut bytes = Vec::new();
        file.write_to(&mut bytes).unwrap();
        celox::StateFile::read_from(bytes.as_slice()).unwrap()
    };
    for four_state in [false, true] {
        let counts = |sim: &mut celox::Simulation| {
            ["n", "r"].map(|name| {
                let signal = sim.signal(name);
                sim.get(signal)
            })
        };
        let mut whole = build(four_state);
        whole.run_until(10).unwrap();
        let expected = counts(&mut whole);
        assert_eq!(
            expected,
            [5u32.into(), 4u32.into()],
            "four_state={four_state}"
        );

        let mut first = build(four_state);
        first.run_until(3).unwrap();
        let file = through_bytes(&first.save_state().unwrap());
        assert!(
            file.schedule
                .as_ref()
                .unwrap()
                .processes
                .waiters
                .iter()
                .flat_map(|waiter| &waiter.baselines)
                .any(|baseline| matches!(baseline, celox::BaselineRecord::Counter { .. })),
            "four_state={four_state}: `y` is counted"
        );
        let mut loaded = build(four_state);
        loaded.load_state(&file).unwrap();
        assert_eq!(
            through_bytes(&loaded.save_state().unwrap()),
            file,
            "four_state={four_state}"
        );
        loaded.run_until(10).unwrap();
        assert_eq!(counts(&mut loaded), expected, "four_state={four_state}");
        // A baseline taken at a check in this run saves as the loaded one.
        first.run_until(4).unwrap();
        loaded = build(four_state);
        let file = through_bytes(&first.save_state().unwrap());
        loaded.load_state(&file).unwrap();
        loaded.run_until(10).unwrap();
        assert_eq!(counts(&mut loaded), expected, "four_state={four_state}");
    }
}

/// The run-time position cases cover staged and queued sites alike.
#[test]
fn run_time_nonblocking_positions_cover_staged_and_queued_sites() {
    for (case, staged, queued) in [
        (
            "timing::process_nonblocking_assignments_at_run_time_positions",
            &["r", "p"][..],
            &["q"][..],
        ),
        (
            "timing::process_nonblocking_assignments_to_array_elements",
            &[][..],
            &["m", "grid", "mem"][..],
        ),
    ] {
        let design = celox_test_suite::sv::cases()
            .find(|candidate| candidate.name == case)
            .unwrap()
            .design();
        let sources = design
            .sources
            .iter()
            .map(|source| (source.text.as_str(), source.path.as_path()))
            .collect::<Vec<_>>();
        let simulation = celox::Simulation::from_sv_sources(sources, &design.top)
            .build()
            .unwrap();
        let program = simulation.program();
        let sites = |name: &str| {
            let target = program.get_addr(&[], &[name]).unwrap();
            let sites = program
                .runtime_schema
                .nba_sites
                .iter()
                .filter(|site| site.target == target)
                .collect::<Vec<_>>();
            assert!(
                sites.iter().any(|site| site.position.is_some()),
                "{name} has a run-time position"
            );
            sites
        };
        for name in staged {
            assert!(
                sites(name).iter().all(|site| site.pending.is_some()),
                "{name} stages its updates"
            );
        }
        for name in queued {
            assert!(
                sites(name).iter().all(|site| site.pending.is_none()),
                "{name} queues its updates"
            );
        }
    }
}

/// A nonblocking assignment to a slice of an unpacked array whose range
/// runs against the array's takes the elements in reverse order, as a
/// blocking one does (IEEE 1800-2023 7.6). Neither Icarus nor Verilator
/// compiles the slice.
#[test]
fn nonblocking_assignments_to_reversed_array_slices_reverse_the_elements() {
    let source = r#"
        module Top(output logic [31:0] elements);
            timeunit 1ps / 1ps;
            logic [7:0] m [4];
            logic [7:0] w [2];
            assign elements = {m[3], m[2], m[1], m[0]};
            initial begin
                m[0] = 8'd1; m[1] = 8'd2; m[2] = 8'd3; m[3] = 8'd4;
                w[0] = 8'haa; w[1] = 8'hbb;
                #1;
                m[1:0] <= w;
                m[3:2] = w;
            end
        endmodule
    "#;
    let mut sim = celox::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("reversed_slice.sv"))],
        "Top",
    )
    .build()
    .unwrap();
    sim.run_until(2).unwrap();
    // m[1:0] <= w writes w[0] to m[1], as m[3:2] = w writes w[0] to m[3].
    assert_eq!(sim.get(sim.signal("elements")), 0xaabb_aabbu32.into());
}

/// A program that executes `$stop` leaves its other procedures of the time
/// slot in the reactive region set (IEEE 1800-2023 24.3.1, 20.2). The
/// simulation cannot be saved there; continued, the slot runs its Re-Inactive
/// and Re-NBA regions and then the design activity they create (4.5), which
/// leaves the reactive region set empty, so a state file saved then resumes as
/// the uninterrupted simulation does.
#[test]
fn programs_continue_after_a_stop_and_survive_a_state_file() {
    let source = r#"
        module Top(output bit [7:0] a, b, c);
            timeunit 1ns / 1ns;
            bit go;
            always @(posedge go) c <= c + 8'd1;
            Tb t(a, b, go);
        endmodule
        program Tb(output bit [7:0] a, b, output bit go);
            timeunit 1ns / 1ns;
            initial begin #1 $stop; a = 1; #0 a = 2; b <= 3; go = 1; #2 go = 0; #1 go = 1; end
            initial begin #1 b = 4; #0 b = 5; end
            // Keeps the program running past the stop.
            initial forever #1;
        endprogram
    "#;
    let build = |four_state: bool| {
        celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("reactive_state.sv"))],
            "Top",
        )
        .four_state(four_state)
        .build()
        .unwrap()
    };
    let through_bytes = |file: &celox::StateFile| {
        let mut bytes = Vec::new();
        file.write_to(&mut bytes).unwrap();
        celox::StateFile::read_from(bytes.as_slice()).unwrap()
    };
    let values = |sim: &mut celox::Simulation| {
        ["a", "b", "c"].map(|name| {
            let signal = sim.signal(name);
            sim.get(signal)
        })
    };
    for four_state in [false, true] {
        let mut whole = build(four_state);
        whole.run_until(10).unwrap();
        assert!(whole.is_stopped(), "four_state={four_state}");
        assert!(whole.save_state().is_err(), "four_state={four_state}");
        whole.run_until(1).unwrap();
        // The Re-NBA update `b <= 3` follows `#0 b = 5`, and the flip-flop the
        // program clocks runs after both.
        assert_eq!(
            values(&mut whole),
            [2u8.into(), 3u8.into(), 1u8.into()],
            "four_state={four_state}"
        );
        let file = through_bytes(&whole.save_state().unwrap());
        let mut loaded = build(four_state);
        loaded.load_state(&file).unwrap();
        assert_eq!(
            through_bytes(&loaded.save_state().unwrap()),
            file,
            "four_state={four_state}"
        );
        whole.run_until(10).unwrap();
        loaded.run_until(10).unwrap();
        let expected = values(&mut whole);
        assert_eq!(expected[2], 2u8.into(), "four_state={four_state}");
        assert_eq!(values(&mut loaded), expected, "four_state={four_state}");
    }
}

/// A design process that a program's write wakes runs in the active region
/// set with the flip-flop that write clocks, before the nonblocking update
/// (IEEE 1800-2023 4.5): it reads the flip-flop's old value, as Icarus 13.0,
/// Verilator 5.052 and xezim 0.11.3 do.
#[test]
fn design_processes_a_program_wakes_run_before_the_nonblocking_updates() {
    let source = r#"
        module Top(output logic [7:0] seen, q);
            timeunit 1ns / 1ns;
            wire go;
            initial q = 0;
            always_ff @(posedge go) q <= q + 8'd1;
            always @(posedge go) seen = q;
            P p(go);
        endmodule
        program P(output logic go);
            timeunit 1ns / 1ns;
            initial begin go = 0; #1 go = 1; #10; end
        endprogram
    "#;
    for four_state in [false, true] {
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("program_wakes.sv"))],
            "Top",
        )
        .four_state(four_state)
        .build()
        .unwrap();
        sim.run_until(5).unwrap();
        let values = ["seen", "q"].map(|name| {
            let signal = sim.signal(name);
            sim.get(signal)
        });
        assert_eq!(values, [0u8.into(), 1u8.into()], "four_state={four_state}");
    }
}

/// An `iff` wait on a clock only the scheduler drives: the occurrence is
/// judged with the condition after the edge settles, on every backend.
#[test]
fn iff_waits_on_scheduled_clocks_see_their_condition() {
    let source = r#"
        module Top(input bit clk, output int n, m);
            timeunit 1ns / 1ns;
            bit en, q;
            wire gate = en & 1'b1;
            always_ff @(posedge clk) q <= ~q;
            initial forever begin @(posedge clk iff gate); n++; end
            initial forever begin @(posedge clk); m++; end
            initial begin
                #25 en = 1;
                #40 en = 0;
            end
        endmodule
    "#;
    let mut backends = vec!["cranelift", "cranelift-parallel"];
    if cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
        backends.extend(["native", "native-parallel"]);
    }
    for backend in backends {
        let builder = celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("iff_clock.sv"))],
            "Top",
        );
        let builder = if backend.ends_with("-parallel") {
            builder
                .threads(4)
                .parallel_partition(celox::ParallelPartition::Always)
        } else {
            builder
        };
        // The backends build different simulation types.
        macro_rules! check {
            ($sim:expr) => {{
                let mut sim = $sim.unwrap();
                // Rising edges at 0, 10, ..., 90; the waits begin after the
                // first. `en` is 1 from 25 to 65.
                sim.add_clock("clk", 10, 0);
                sim.run_until(95).unwrap();
                let [n, m] = ["n", "m"].map(|name| sim.signal(name));
                assert_eq!(sim.get(m), 9u32.into(), "{backend}");
                assert_eq!(sim.get(n), 4u32.into(), "{backend}");
            }};
        }
        if backend.starts_with("native") {
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            check!(builder.build_native());
        } else {
            check!(builder.build_cranelift());
        }
    }
}

/// An `iff` wait on a clock only the scheduler drives, with a gate the host
/// writes: each edge is judged with the gate the host left, on every
/// backend.
#[test]
fn iff_waits_on_scheduled_clocks_judge_host_written_gates() {
    let source = r#"
        module Top(input bit clk, input bit en, output int n);
            timeunit 1ns / 1ns;
            bit q;
            always_ff @(posedge clk) q <= ~q;
            initial forever begin @(posedge clk iff en); n++; end
        endmodule
    "#;
    let mut backends = vec!["cranelift", "cranelift-parallel"];
    if cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
        backends.extend(["native", "native-parallel"]);
    }
    for backend in backends {
        let builder = celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("iff_host_gate.sv"))],
            "Top",
        );
        let builder = if backend.ends_with("-parallel") {
            builder
                .threads(4)
                .parallel_partition(celox::ParallelPartition::Always)
        } else {
            builder
        };
        // The backends build different simulation types.
        macro_rules! check {
            ($sim:expr) => {{
                let mut sim = $sim.unwrap();
                let [en, n] = ["en", "n"].map(|name| sim.signal(name));
                // Rising edges at 0, 10, ..., 90; `en` is 1 from 25 to 65.
                sim.add_clock("clk", 10, 0);
                sim.run_until(25).unwrap();
                sim.modify(|io| io.set(en, 1u8)).unwrap();
                sim.run_until(65).unwrap();
                sim.modify(|io| io.set(en, 0u8)).unwrap();
                sim.run_until(95).unwrap();
                assert_eq!(sim.get(n), 4u32.into(), "{backend}");
            }};
        }
        if backend.starts_with("native") {
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            check!(builder.build_native());
        } else {
            check!(builder.build_cranelift());
        }
    }
}

/// The baselines of `iff` waits whose gate is judged at the write survive a
/// state file: a simulation loaded between edges wakes as the uninterrupted
/// one does, and saves the same baselines again.
#[test]
fn gated_wait_baselines_survive_a_state_file() {
    let source = r#"
        module Top(output int n);
            timeunit 1ns / 1ns;
            bit clk, en;
            initial forever begin @(posedge clk iff en); n++; end
            initial begin
                #1 en = 1;
                #1 clk = 1; en = 0;
                #1 clk = 0;
                #1 en = 1;
                #1 clk = 1;
                #1 clk = 0; en = 0;
                #1 clk = 1;
            end
        endmodule
    "#;
    let build = || {
        celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("gated_state.sv"))],
            "Top",
        )
        .build()
        .unwrap()
    };
    let through_bytes = |file: &celox::StateFile| {
        let mut bytes = Vec::new();
        file.write_to(&mut bytes).unwrap();
        celox::StateFile::read_from(bytes.as_slice()).unwrap()
    };
    let count = |sim: &mut celox::Simulation| {
        let n = sim.signal("n");
        sim.get(n)
    };
    let mut whole = build();
    whole.run_until(10).unwrap();
    assert_eq!(count(&mut whole), 2u32.into());
    for at in [2, 4] {
        let mut first = build();
        first.run_until(at).unwrap();
        let file = through_bytes(&first.save_state().unwrap());
        let mut loaded = build();
        loaded.load_state(&file).unwrap();
        assert_eq!(
            through_bytes(&loaded.save_state().unwrap()),
            file,
            "at {at}"
        );
        loaded.run_until(10).unwrap();
        assert_eq!(count(&mut loaded), 2u32.into(), "at {at}");
    }
}

/// A host pulse `clk = 1; clk = 0;` between two steps, while the `iff`
/// condition holds, is one event of the wait (IEEE 1800-2023 9.4.2.3).
#[test]
fn host_pulses_of_iff_gated_clocks_wake_once() {
    let source = r#"
        module Top(input bit clk, input bit en, output int n);
            timeunit 1ns / 1ns;
            initial forever begin @(posedge clk iff en); n++; end
        endmodule
    "#;
    let mut backends = vec!["cranelift", "cranelift-parallel"];
    if cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
        backends.extend(["native", "native-parallel"]);
    }
    for backend in backends {
        let builder = celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("iff_host_pulse.sv"))],
            "Top",
        );
        let builder = if backend.ends_with("-parallel") {
            builder
                .threads(4)
                .parallel_partition(celox::ParallelPartition::Always)
        } else {
            builder
        };
        // The backends build different simulation types.
        macro_rules! check {
            ($sim:expr) => {{
                let mut sim = $sim.unwrap();
                let [clk, en, n] = ["clk", "en", "n"].map(|name| sim.signal(name));
                sim.run_until(1).unwrap();
                sim.modify(|io| io.set(en, 1u8)).unwrap();
                sim.run_until(2).unwrap();
                sim.modify(|io| {
                    io.set(clk, 1u8);
                    io.set(clk, 0u8);
                })
                .unwrap();
                sim.run_until(3).unwrap();
                assert_eq!(sim.get(n), 1u32.into(), "{backend}");
            }};
        }
        if backend.starts_with("native") {
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            check!(builder.build_native());
        } else {
            check!(builder.build_cranelift());
        }
    }
}

const IFF_HOST_GATE: &str = r#"
    module Top(input bit clk, input bit en, output int n);
        timeunit 1ns / 1ns;
        initial forever begin @(posedge clk iff en); n++; end
    endmodule
"#;

fn iff_host_gate() -> celox::Simulation {
    let mut sim = celox::Simulation::from_sv_sources(
        vec![(IFF_HOST_GATE, std::path::Path::new("iff_host_gate.sv"))],
        "Top",
    )
    .build()
    .unwrap();
    sim.run_until(1).unwrap();
    sim
}

/// A state file saved between host writes keeps what the writes already
/// counted: `clk = 1` while `en` is 0 is no event, and `en = 1` after it
/// does not turn it into one, in the loaded simulation as in the saved one.
#[test]
fn state_files_keep_occurrences_an_iff_gate_rejected() {
    let mut whole = iff_host_gate();
    let [clk, en, n] = ["clk", "en", "n"].map(|name| whole.signal(name));
    whole.modify(|io| io.set(clk, 1u8)).unwrap();
    whole.modify(|io| io.set(en, 1u8)).unwrap();
    let file = whole.save_state().unwrap();
    whole.run_until(2).unwrap();
    assert_eq!(whole.get(n), 0u32.into());

    let mut bytes = Vec::new();
    file.write_to(&mut bytes).unwrap();
    let file = celox::StateFile::read_from(bytes.as_slice()).unwrap();
    let mut loaded = iff_host_gate();
    loaded.load_state(&file).unwrap();
    loaded.run_until(2).unwrap();
    assert_eq!(loaded.get(n), 0u32.into());
}

/// A raw write after tracked host writes is judged from where they left
/// the signal: a rejected pulse `clk = 1; clk = 0;` while `en` is 0, then
/// raw writes of `en = 1` and `clk = 1`, wake the wait once.
#[test]
fn raw_edges_after_rejected_host_pulses_wake_iff_waits() {
    let mut sim = iff_host_gate();
    let [clk, en, n] = ["clk", "en", "n"].map(|name| sim.signal(name));
    sim.modify(|io| {
        io.set(clk, 1u8);
        io.set(clk, 0u8);
    })
    .unwrap();
    let clk_offset = sim.signal_layout(clk).offset;
    let en_offset = sim.signal_layout(en).offset;
    let (memory, size) = sim.memory_as_mut_ptr();
    assert!(clk_offset < size && en_offset < size);
    // Safety: clk and en are live one-bit inputs within the allocation.
    unsafe {
        memory.add(en_offset).write(1);
        memory.add(clk_offset).write(1);
    }
    sim.note_raw_writes();
    sim.run_until(2).unwrap();
    assert_eq!(sim.get(n), 1u32.into());
}

/// What the host does between and at the steps of an `iff` wait.
#[derive(Clone, Copy, Debug)]
enum HostOp {
    Run(u64),
    Set(&'static str, u8),
    Raw(&'static str, u8),
    NoteRaw,
}

const IFF_HOST_OPS: &[HostOp] = &[
    HostOp::Run(1),
    // An edge while the gate is 0 is no event; the gate rising after it is
    // none either, nor is an unrelated raw write.
    HostOp::Set("clk", 1),
    HostOp::Set("en", 1),
    HostOp::Raw("u", 1),
    HostOp::NoteRaw,
    HostOp::Run(2),
    // A host pulse while the gate holds is one event.
    HostOp::Set("clk", 0),
    HostOp::Set("clk", 1),
    HostOp::Set("clk", 0),
    HostOp::Run(3),
    // Raw edges: a rejected one, then one while the gate holds.
    HostOp::Set("en", 0),
    HostOp::Raw("clk", 1),
    HostOp::NoteRaw,
    HostOp::Raw("clk", 0),
    HostOp::Set("en", 1),
    HostOp::Raw("clk", 1),
    HostOp::NoteRaw,
    HostOp::Run(4),
];

/// The count after each step of `ops`.
fn apply_host_ops(sim: &mut celox::Simulation, ops: &[HostOp], counts: &mut Vec<u32>) {
    for &op in ops {
        match op {
            HostOp::Run(time) => {
                sim.run_until(time).unwrap();
                let n = sim.signal("n");
                counts.push(u32::try_from(sim.get(n)).unwrap());
            }
            HostOp::Set(name, value) => {
                let signal = sim.signal(name);
                sim.modify(|io| io.set(signal, value)).unwrap();
            }
            HostOp::Raw(name, value) => {
                let offset = sim.signal_layout(sim.signal(name)).offset;
                let (memory, size) = sim.memory_as_mut_ptr();
                assert!(offset < size);
                // Safety: a live one-bit input within the allocation.
                unsafe { memory.add(offset).write(value) };
            }
            HostOp::NoteRaw => sim.note_raw_writes(),
        }
    }
}

/// Every piece of the state of an `iff` wait, its gate counters and the
/// host's tracked and raw writes survives a state file and a checkpoint at
/// any point: the rest of the run gives the same counts as without them.
#[test]
fn iff_wait_state_survives_saves_between_host_writes() {
    let source = r#"
        module Top(input bit clk, input bit en, input bit u, output int n);
            timeunit 1ns / 1ns;
            initial forever begin @(posedge clk iff en); n++; end
        endmodule
    "#;
    let build = || {
        celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("iff_host_ops.sv"))],
            "Top",
        )
        .build()
        .unwrap()
    };
    let mut expected = Vec::new();
    apply_host_ops(&mut build(), IFF_HOST_OPS, &mut expected);
    assert_eq!(expected, [0, 0, 1, 2], "the uninterrupted run");
    for at in 1..IFF_HOST_OPS.len() {
        let (before, after) = IFF_HOST_OPS.split_at(at);
        let mut first = build();
        let mut counts = Vec::new();
        apply_host_ops(&mut first, before, &mut counts);
        let mut bytes = Vec::new();
        first.save_state().unwrap().write_to(&mut bytes).unwrap();
        let file = celox::StateFile::read_from(bytes.as_slice()).unwrap();
        let checkpoint = first.checkpoint().unwrap();

        let mut loaded = build();
        loaded.load_state(&file).unwrap();
        let mut loaded_counts = counts.clone();
        apply_host_ops(&mut loaded, after, &mut loaded_counts);
        assert_eq!(loaded_counts, expected, "state file saved after {before:?}");

        let mut continued = counts.clone();
        apply_host_ops(&mut first, after, &mut continued);
        assert_eq!(continued, expected, "the run saved after {before:?}");
        first.restore(&checkpoint).unwrap();
        let mut restored = counts;
        apply_host_ops(&mut first, after, &mut restored);
        assert_eq!(restored, expected, "checkpoint taken after {before:?}");
    }
}

#[test]
fn fork_indexed_events_watch_shared_writes_and_each_activations_index() {
    let source = r#"
        module Top(output int low, high, moved);
            timeunit 1ns / 1ns;
            bit [7:0] mem[2];
            task automatic watch(input int slot, output int stamp);
                fork
                    begin @(mem[slot]); stamp=$time; end
                    begin #1; end
                join
            endtask
            initial watch(0, low);
            initial watch(1, high);
            initial begin
                automatic int idx=0;
                fork
                    begin @(mem[idx]); moved=$time; end
                    begin #1 idx=1; #2 idx=0; #2 idx=1; end
                join
            end
            initial begin
                #2 mem[0]=7; mem[0]=0;
                #2 mem[1]=1;
            end
        endmodule
    "#;
    fn check<B: celox::SimBackend>(mut sim: celox::Simulation<B>) {
        sim.run_until(1).unwrap();
        let mut bytes = Vec::new();
        sim.save_state().unwrap().write_to(&mut bytes).unwrap();
        let file = celox::StateFile::read_from(bytes.as_slice()).unwrap();
        for restored in [false, true] {
            if restored {
                sim.load_state(&file).unwrap();
            }
            sim.run_until(6).unwrap();
            for (name, expected) in [("low", 2u32), ("high", 4), ("moved", 5)] {
                assert_eq!(sim.get(sim.signal(name)), expected.into(), "{name}");
            }
        }
    }
    for four_state in [false, true] {
        let build = || {
            celox::Simulation::from_sv_sources(
                vec![(source, std::path::Path::new("fork_indexed.sv"))],
                "Top",
            )
            .four_state(four_state)
        };
        check(build().build_interpreter().unwrap());
        let image = build().compile_native().unwrap().into_program_image();
        let image =
            celox::NativeProgramImage::from_container_bytes(&image.to_container_bytes().unwrap())
                .unwrap();
        check(
            celox::Simulation::from_sv_sources(Vec::new(), "Top")
                .four_state(four_state)
                .build_native_from_image(image)
                .unwrap(),
        );
    }
}

#[test]
fn fork_indexed_event_rejects_unobserved_function_writes_in_other_processes() {
    for (function, expression) in [
        (
            "function automatic int pulse(); mem[0]=1; mem[0]=0; return 0; endfunction",
            "pulse()",
        ),
        (
            "function automatic int put(output int dst, input int x); dst=x; return 0; endfunction",
            "put(mem[0],1)+put(mem[0],0)",
        ),
    ] {
        let source = format!(
            r#"
        module Top;
            int mem[2];
            {function}
            initial begin
                automatic int idx=0;
                fork begin @(mem[idx]); end begin #2; end join
            end
            initial begin int unused_result; #1; unused_result={expression}; end
        endmodule
    "#
        );
        let error = celox::Simulation::from_sv_sources(
            vec![(
                source.as_str(),
                std::path::Path::new("fork_indexed_write.sv"),
            )],
            "Top",
        )
        .build()
        .err()
        .unwrap_or_else(|| panic!("unobserved writes to a shared probe input"))
        .to_string();
        assert!(
            error.contains("activation-local event expression reading a non-automatic variable")
                || error.contains("implicit write to an activation-local event operand"),
            "{expression}: {error}"
        );
    }
}

#[test]
fn fork_compound_event_rejects_nonautomatic_operands() {
    let source = r#"
        module Top;
            int operand;
            function automatic int pulse(); operand=1; operand=0; return 0; endfunction
            initial begin
                automatic int local_value=1;
                int unused_result;
                fork
                    begin @(operand && local_value); end
                    begin #1; unused_result=pulse(); end
                join
            end
        endmodule
    "#;
    let error = celox::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("function_operand_write.sv"))],
        "Top",
    )
    .build()
    .err()
    .unwrap_or_else(|| panic!("mixed global operands need additional observation boundaries"))
    .to_string();
    assert!(
        error.contains("activation-local event expression reading a non-automatic variable"),
        "{error}"
    );
}

#[test]
fn fork_compound_event_rejects_transitive_global_and_default_reads() {
    for expression in ["outer(local_value)", "with_default(local_value)"] {
        let source = format!(
            r#"
            module Top;
                int global_value=1;
                function automatic int inner(); return global_value; endfunction
                function automatic int outer(input int x); return x+inner(); endfunction
                function automatic int with_default(input int x, input int y=inner()); return x+y; endfunction
                initial begin
                    automatic int local_value=0;
                    fork begin @({expression}); end begin #1; local_value=1; end join
                end
            endmodule
        "#
        );
        let error = celox::Simulation::from_sv_sources(
            vec![(
                source.as_str(),
                std::path::Path::new("global_probe_read.sv"),
            )],
            "Top",
        )
        .build()
        .err()
        .unwrap_or_else(|| panic!("global reads require additional event observation"))
        .to_string();
        assert!(
            error.contains("activation-local event expression reading a non-automatic variable"),
            "{expression}: {error}"
        );
    }
}

#[test]
fn fork_compound_event_rejects_implicit_expression_writes() {
    for expression in [
        "put(value,1)+put(value,0)",
        "$random(value)",
        "$dist_uniform(value,0,1)",
        "$value$plusargs(\"v=%d\",value)",
    ] {
        let source = format!(
            r#"
            module Top;
                function automatic int put(output int dst,input int x); dst=x; return 0; endfunction
                initial begin
                    automatic int value=0;
                    int discard;
                    fork
                        begin @(value==1); end
                        begin #1; discard={expression}; end
                    join
                end
            endmodule
        "#
        );
        let error = celox::Simulation::from_sv_sources(
            vec![(
                source.as_str(),
                std::path::Path::new("implicit_probe_write.sv"),
            )],
            "Top",
        )
        .build()
        .err()
        .unwrap_or_else(|| panic!("implicit writes need safe observation boundaries"))
        .to_string();
        assert!(
            error.contains("implicit write to an activation-local event operand"),
            "{expression}: {error}"
        );
    }
}

#[test]
fn iff_fork_waits_keep_gates_across_state_files() {
    let source = r#"
        module Top(output int accepted, rejected, global_seen);
            timeunit 1ns / 1ns;
            bit first, second, clk, en;
            initial begin
                automatic bit enable = 1;
                fork
                    begin @(posedge first iff enable); accepted++; end
                    begin @(posedge second iff enable); rejected++; end
                    begin @(posedge clk iff en); global_seen++; end
                    begin @(posedge clk iff en); global_seen++; end
                    begin #2 first=1; enable=0; second=1; en=1; clk=1; en=0; end
                join_none
                #4;
            end
        endmodule
    "#;
    let builder = || {
        celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("iff_fork_state.sv"))],
            "Top",
        )
    };
    let mut original = builder().build_interpreter().unwrap();
    original.run_until(1).unwrap();
    let mut bytes = Vec::new();
    original.save_state().unwrap().write_to(&mut bytes).unwrap();
    let file = celox::StateFile::read_from(bytes.as_slice()).unwrap();
    let mut loaded = builder().build_native().unwrap();
    loaded.load_state(&file).unwrap();
    original.run_until(4).unwrap();
    loaded.run_until(4).unwrap();
    for (name, expected) in [("accepted", 1u32), ("rejected", 0), ("global_seen", 2)] {
        assert_eq!(
            original.get(original.signal(name)),
            expected.into(),
            "{name}"
        );
        assert_eq!(loaded.get(loaded.signal(name)), expected.into(), "{name}");
    }
}

#[test]
fn iff_automatic_gate_rejects_unobserved_function_writes() {
    let source = r#"
        module Top(output int n);
            bit clk;
            function automatic int pulse(output bit gate);
                clk=1; gate=0; return 0;
            endfunction
            initial begin
                automatic bit enable=1;
                int unused;
                fork
                    begin @(posedge clk iff enable); n++; end
                    begin #1; unused=pulse(enable); end
                join_none
                #3;
            end
        endmodule
    "#;
    let error = celox::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("iff_function_write.sv"))],
        "Top",
    )
    .build()
    .err()
    .unwrap_or_else(|| panic!("implicit function writes require observation boundaries"))
    .to_string();
    assert!(
        error.contains("implicit write to an activation-local event operand"),
        "{error}"
    );
    let unrelated = source
        .replace("bit clk;", "bit clk, other;")
        .replace("clk=1; gate=0;", "other=1; gate=0;")
        .replace(
            "automatic bit enable=1;",
            "automatic bit enable=1, other_gate=0;",
        )
        .replace("pulse(enable)", "pulse(other_gate)");
    assert!(
        celox::Simulation::from_sv_sources(
            vec![(
                unrelated.as_str(),
                std::path::Path::new("iff_unrelated_function.sv")
            )],
            "Top"
        )
        .build()
        .is_ok()
    );
}

#[test]
fn iff_host_pulses_use_the_waiting_automatic_gate() {
    let source = r#"
        module Top(input bit clk, output int accepted, rejected);
            timeunit 1ns / 1ns;
            initial begin
                automatic bit enabled=1, disabled=0;
                fork
                    begin @(posedge clk iff enabled); accepted++; end
                    begin @(posedge clk iff disabled); rejected++; end
                join_none
                #4;
            end
        endmodule
    "#;
    let build = || {
        celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("iff_local_host_pulse.sv"))],
            "Top",
        )
    };
    macro_rules! check {
        ($sim:expr) => {{
            let mut sim = $sim.unwrap();
            sim.run_until(1).unwrap();
            let clk = sim.signal("clk");
            sim.modify(|io| {
                io.set(clk, 1u8);
                io.set(clk, 0u8);
            })
            .unwrap();
            let mut bytes = Vec::new();
            sim.save_state().unwrap().write_to(&mut bytes).unwrap();
            let file = celox::StateFile::read_from(bytes.as_slice()).unwrap();
            for restored in [false, true] {
                if restored {
                    sim.load_state(&file).unwrap();
                }
                sim.run_until(2).unwrap();
                assert_eq!(sim.get(sim.signal("accepted")), 1u32.into());
                assert_eq!(sim.get(sim.signal("rejected")), 0u32.into());
            }
        }};
    }
    check!(build().build_interpreter());
    check!(build().build_native());
    check!(build().build_cranelift());
    check!(build().build_wasm());
}

#[test]
fn blocking_intra_assignment_tag_errors_observe_the_right_time() {
    for backend in [
        "native",
        "cranelift",
        "wasm",
        "native-parallel",
        "cranelift-parallel",
    ] {
        for (declarations, setup, write, invalidate, delayed) in [
            (
                "union tagged packed {void Empty; logic [7:0] Full;} item;",
                "item=tagged Full 8'd0;",
                "item.Full = #4 8'hff;",
                "item=tagged Empty;",
                true,
            ),
            (
                "union tagged packed {void Empty; logic [7:0] Full;} item, src;",
                "item=tagged Full 8'd0; src=tagged Empty;",
                "item.Full = #4 src.Full;",
                "src=tagged Full 8'd1;",
                false,
            ),
            (
                "typedef union tagged packed {void Empty; logic [7:0] Full;} I; union tagged packed {I Nested; logic [15:0] Word;} item;",
                "item=tagged Nested (tagged Full 8'd0);",
                "item.Nested.Full = #4 8'hff;",
                "item=tagged Word 16'd0;",
                true,
            ),
            (
                "typedef union tagged packed {void Empty; logic [7:0] Full;} I; union tagged packed {I Nested; logic [15:0] Word;} item;",
                "item=tagged Nested (tagged Full 8'd0);",
                "item.Nested.Full = #4 8'hff;",
                "item=tagged Nested (tagged Empty);",
                true,
            ),
        ] {
            let source = format!(
                "module Top; timeunit 1ps / 1ps; {declarations} initial begin {setup} {write} end initial begin #2 {invalidate} end endmodule"
            );
            let builder = celox::Simulation::from_sv_sources(
                vec![(&source, std::path::Path::new("intra_tag_error.sv"))],
                "Top",
            )
            .four_state(true);
            let builder = if backend.ends_with("-parallel") {
                builder
                    .threads(4)
                    .parallel_partition(celox::ParallelPartition::Always)
            } else {
                builder
            };
            macro_rules! check {
                ($sim:expr) => {{
                    let mut sim = $sim.unwrap();
                    if delayed {
                        sim.run_until(3).unwrap();
                    }
                    let error = sim
                        .run_until(if delayed { 4 } else { 0 })
                        .expect_err(&format!("{backend}: delayed={delayed}: {source}"));
                    assert!(
                        error.to_string().contains("tagged union member"),
                        "{backend}: {error}"
                    );
                }};
            }
            if backend.starts_with("native") {
                check!(builder.build_native());
            } else if backend == "wasm" {
                check!(builder.build_wasm());
            } else {
                check!(builder.build_cranelift());
            }
        }
    }
}

sv_backends! {
    fn continuous_delay_samples_function_results_and_force_tracks_inputs(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
                module Top(output wire [7:0] delayed, output int forced_value);
                    int v = 4;
                    function automatic int sum(input int a=2, input int b=1);
                        return a + b;
                    endfunction
                    function [7:0] twice(input [7:0] n);
                        twice = n * 2;
                    endfunction
                    assign #3 delayed = twice(v) + $rtoi(1.5);
                    initial begin
                        force forced_value = sum(, v);
                        #5 v = 6;
                        #5 release forced_value;
                        v = 7;
                    end
                endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, std::path::Path::new("function_drivers.sv"))], "Top").four_state(true);
        for (tick, delayed, forced) in [(3, 9u8, 6u8), (5, 9, 8), (7, 9, 8), (8, 13, 8), (13, 15, 8)] {
            sim.run_until(tick).unwrap();
            assert_eq!(sim.get_four_state(sim.signal("delayed")), (BigUint::from(delayed), 0u8.into()), "tick {tick}");
            assert_eq!(sim.get(sim.signal("forced_value")), forced.into(), "tick {tick}");
        }
    }

    fn event_nba_samples_concatenated_array_indices_at_issue(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
                module Top(output logic [11:0] result, output bit early);
                    logic [3:0] words[1:0];
                    logic [3:0] data = 4'b1z01;
                    int i;
                    event e;
                    initial begin
                        words[0] = 0;
                        words[1] = 0;
                        {words[i+1][i+:2], words[i]} <= @e {2'b11, data};
                        i = 1;
                        data = 0;
                        #1 ->e;
                        early = |{words[1], words[0]};
                        #1 result = {words[1], words[0], data};
                    end
                endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, std::path::Path::new("array_nba.sv"))], "Top").four_state(true);
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("early")), 0u8.into());
        assert_eq!(sim.get_four_state(sim.signal("result")), (BigUint::from(0x390u16), 0x040u16.into()));
    }

    fn continuous_delay_checkpoint_restores_pending_updates(sim) {
        @setup {
            let source = r#"module Top(input bit a, output wire y);
                timeunit 1ps / 1ps;
                assign #10 y = a;
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, std::path::Path::new("continuous_checkpoint.sv"))], "Top");
        sim.run_until(0).unwrap();
        let a = sim.signal("a"); let y = sim.signal("y");
        sim.modify(|io| io.set(a, 1u8)).unwrap();
        sim.run_until(3).unwrap();
        let bytes = sim.checkpoint().unwrap().to_bytes().unwrap();
        // SAFETY: bytes were serialized by this simulation.
        let saved = unsafe { sim.checkpoint_from_bytes(&bytes) }.unwrap();
        sim.run_until(11).unwrap();
        assert_eq!(sim.get(y), BigUint::from(1u8));
        sim.restore(&saved).unwrap();
        sim.modify(|io| io.set(a, 0u8)).unwrap();
        sim.run_until(11).unwrap();
        assert_eq!(sim.get(y), BigUint::from(0u8));
        sim.restore(&saved).unwrap();
        sim.run_until(11).unwrap();
        assert_eq!(sim.get(y), BigUint::from(1u8));
    }
}

#[test]
fn continuous_delay_rounds_time_literals_in_the_declaring_scope() {
    let source = r#"module Top(output bit same);
        timeunit 1ns / 100ps;
        bit a = 1;
        localparam real R = 0.25;
        wire y,z;
        assign #1.25ns y = a;
        assign #(1.0 + R) z = a;
        initial begin
            #1.2; same = y == 0 && z == 0;
            #0.2; same = same && y == 1 && z == 1;
        end
    endmodule"#;
    let mut sim = celox::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("continuous_units.sv"))],
        "Top",
    )
    .build_cranelift()
    .unwrap();
    sim.run_until(14).unwrap();
    assert_eq!(sim.get(sim.signal("same")), BigUint::from(1u8));
}

#[test]
fn continuous_delay_unsupported_forms_are_explicit() {
    for body in [
        "bit a; wire #(-1) y = a;",
        "wire #(-1) y;",
        "wire #1 y [2];",
        "wire [3:0] #1 y; bit a; int i; assign y[i]=a;",
        "bit a, y; assign #(-1) y = a;",
        "bit a, y; assign #(-1.5) y = a;",
        "bit a, b; wire [1:0] y; int i; assign #1 {y[i],b} = {a,a};",
        "bit a; wire [3:0] y; int i; assign #1 y[i] = a;",
        "bit a, y; function bit f(); a = ~a; return a; endfunction assign #1 y = f();",
    ] {
        let source = format!("module Top; {body} endmodule");
        let Err(error) = celox::Simulation::from_sv_sources(
            vec![(&source, std::path::Path::new("continuous_unsupported.sv"))],
            "Top",
        )
        .build_cranelift() else {
            panic!("unsupported delayed assignment accepted: {body}");
        };
        assert!(
            error.to_string().contains("continuous assignment"),
            "{body}: {error}"
        );
    }
}

sv_backends! {
    fn continuous_delay_mixed_fixed_rise_and_variable_fall(sim) {
        @setup {
            let source = r#"module Top(output bit y);
                timeunit 1ps / 1ps;
                bit a;
                int d = 3;
                assign #(1,d) y = a;
                initial begin #4 a = 1; #3 a = 0; end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, std::path::Path::new("delay_mixed.sv"))], "Top");
        let y = sim.signal("y");
        for (time, value) in [(4, 0u8), (5, 1), (9, 1), (10, 0)] {
            sim.run_until(time).unwrap();
            assert_eq!(sim.get(y), BigUint::from(value));
        }
    }
}

sv_backends! {
    fn continuous_delay_two_state_wait_compares_the_stored_rhs(sim) {
        @setup {
            let source = r#"module Top(output wire y, output bit done);
                timeunit 1ps / 1ps;
                bit off;
                int d = 2;
                bufif0 #(d, d) gate_out(y, 1'b1, off);
                initial begin #4 off = 1; #4 done = 1; end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, std::path::Path::new("delay_state.sv"))], "Top").four_state(false);
        sim.run_until(3).unwrap();
        assert_eq!(sim.get(sim.signal("y")), BigUint::from(1u8));
        sim.run_until(9).unwrap();
        assert_eq!(sim.get(sim.signal("y")), BigUint::from(0u8));
        assert_eq!(sim.get(sim.signal("done")), BigUint::from(1u8));
    }
}

sv_backends! {
    fn continuous_delay_cancelled_timer_leaves_no_future_event(sim) {
        @setup {
            let source = r#"module Top(output wire y, output time stopped_at);
                timeunit 1ps / 1ps;
                bit a;
                assign #5 y = a;
                initial begin #6; a = 1; #2; a = 0; end
                final stopped_at = $time;
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, std::path::Path::new("continuous_cancel.sv"))], "Top");
        sim.run_slots(64, || false).unwrap();
        assert_eq!(sim.time(), 8);
        assert_eq!(sim.next_event_time(), None);
        sim.finish().unwrap();
        assert_eq!(sim.get(sim.signal("y")), BigUint::from(0u8));
        assert_eq!(sim.get(sim.signal("stopped_at")), BigUint::from(8u8));
    }
}

sv_backends! {
    fn continuous_delay_net_checkpoint_restores_each_bit(sim) {
        @setup {
            let source = r#"module Top(input bit [1:0] a, output wire [1:0] y);
                timeunit 1ps / 1ps;
                wire [1:0] #5 w;
                assign w=a;
                assign y=w;
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, std::path::Path::new("net_checkpoint.sv"))], "Top");
        sim.run_until(5).unwrap();
        let a=sim.signal("a"); let y=sim.signal("y");
        sim.modify(|io| io.set(a,1u8)).unwrap();
        sim.run_until(7).unwrap();
        sim.modify(|io| io.set(a,3u8)).unwrap();
        sim.run_until(8).unwrap();
        let bytes=sim.checkpoint().unwrap().to_bytes().unwrap();
        // SAFETY: this simulation produced these checkpoint bytes.
        let saved=unsafe {sim.checkpoint_from_bytes(&bytes)}.unwrap();
        sim.run_until(10).unwrap();
        assert_eq!(sim.get(y),BigUint::from(1u8));
        sim.run_until(12).unwrap();
        assert_eq!(sim.get(y),BigUint::from(3u8));
        sim.restore(&saved).unwrap();
        sim.modify(|io| io.set(a,0u8)).unwrap();
        sim.run_until(12).unwrap();
        assert_eq!(sim.get(y),BigUint::from(0u8));
        sim.restore(&saved).unwrap();
        sim.run_until(10).unwrap();
        assert_eq!(sim.get(y),BigUint::from(1u8));
        sim.run_until(12).unwrap();
        assert_eq!(sim.get(y),BigUint::from(3u8));
    }
}

#[test]
fn continuous_delay_net_boundaries_are_explicit() {
    for source in [
        "module Top(a,y); input a; output y; wire #1 a; assign y=a; endmodule",
        "module Top(io); inout io; wire #1 io; endmodule",
        "module Child(input bit a); endmodule module Top; wire #1 w; assign w=0; Child c(w); endmodule",
        "module Child(output wire y); assign y=0; endmodule module Top; wire #1 w; Child c(w); endmodule",
        "module Child(input wire w); endmodule module Top; wire #1 w; assign w=0; Child c(.w); endmodule",
        "module Child(input wire w); endmodule module Top; wire #1 w; assign w=0; Child c(.w(w & 1'b1)); endmodule",
    ] {
        let Err(error) = celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("net_boundary.sv"))],
            "Top",
        )
        .build_cranelift() else {
            panic!("unsupported net delay accepted: {source}");
        };
        let error = crate::unwrap_diagnostic_lines(&error.to_string());
        assert!(
            error.contains("independent net delay in an instance connection")
                || error.contains("non-ANSI port"),
            "{source}: {error}"
        );
    }
}

/// Forked processes share the description of their kernel, its wait sites
/// among them, rather than copying it, so the memory a fork holds does not
/// grow with the kernel: one that `process::self()` names stays held after it
/// ends (IEEE 1800-2023 9.7), and one no handle names is reused.
#[test]
fn forked_processes_share_their_kernel_description() {
    // Many wait sites make the kernel's description large.
    let waits = "@(posedge c); ".repeat(200);
    // The children also need a large table of automatic local bindings
    // while live. A process handle must not keep that allocation after exit.
    let locals: String = (0..64).map(|i| format!("int tag{i} = {i}; ")).collect();
    let source = format!(
        r#"`timescale 1ns/1ns
        package p;
            class Spawner;
                int named, unnamed;
                task run();
                    for (int i = 0; i < 300; i++) begin
                        fork begin
                            process h = process::self();
                            {locals}
                            #1 named += tag1;
                        end join_none
                        fork unnamed++; join_none
                        #2;
                    end
                endtask
            endclass
        endpackage
        module Top(output int named);
            bit c;
            always #1 c = ~c;
            initial begin
                p::Spawner s = new;
                fork s.run(); join_none
                #601 named = s.named;
                {waits}
            end
        endmodule
        "#
    );
    let mut sim = celox::Simulation::from_sv_sources(
        vec![(source.as_str(), std::path::Path::new("fork_footprint.sv"))],
        "Top",
    )
    // The runtime's loop runs the forks, as it does for UVM testbenches.
    .scheduler_mode(celox::SchedulerMode::Reference)
    .build()
    .unwrap();
    let named = sim.signal("named");
    // Sample just after a child exits with its parent still suspended.
    // The parent's saved frame is larger than all the held children.
    sim.run_until(199).unwrap();
    let early = sim.scheduler_stats();
    sim.run_until(599).unwrap();
    let late = sim.scheduler_stats();
    sim.run_until(601).unwrap();
    assert_eq!(sim.get(named), 300u32.into());
    // Each named process stays held, each unnamed one is reused.
    let held = late.activations - early.activations;
    assert!((190..=210).contains(&held), "{held} activations held");
    // A held activation costs its own state, not a copy of the description
    // of 200 wait sites.
    assert!(
        late.activation_bytes < early.activation_bytes + held * 1024,
        "{} to {} bytes for {held} more activations",
        early.activation_bytes,
        late.activation_bytes,
    );
}

/// An ended fork whose own children ended is reused as well: a nested fork
/// tree repeated in a loop holds a bounded number of activations.
#[test]
fn nested_fork_trees_reuse_their_activations() {
    let source = r#"`timescale 1ns/1ns
        package p;
            class Nester;
                int n;
                task run();
                    for (int i = 0; i < 200; i++) begin
                        fork
                            begin
                                fork begin #1; n++; end join
                            end
                        join
                        #1;
                    end
                endtask
            endclass
        endpackage
        module Top(output int n);
            initial begin
                p::Nester s = new;
                fork s.run(); join_none
                #500 n = s.n;
            end
        endmodule
        "#;
    let mut sim = celox::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("nested_forks.sv"))],
        "Top",
    )
    // The runtime's loop runs the forks, as it does for UVM testbenches.
    .scheduler_mode(celox::SchedulerMode::Reference)
    .build()
    .unwrap();
    let n = sim.signal("n");
    sim.run_until(500).unwrap();
    assert_eq!(sim.get(n), 200u32.into());
    let activations = sim.scheduler_stats().activations;
    assert!(activations < 16, "{activations} activations held");
}

/// The display lines of `source` run to its last event and finished, the
/// time of that event, natively with `mode`, and the scheduler's counters.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
fn delayed_run(
    source: &str,
    four_state: bool,
    mode: celox::SchedulerMode,
) -> (Vec<String>, u64, celox::SchedulerStats) {
    let mut sim = celox::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("delayed.sv"))],
        "Top",
    )
    .four_state(four_state)
    .scheduler_mode(mode)
    .build_native()
    .unwrap();
    // To the last event, not to a later time: where it ends is compared.
    sim.run_slots(100_000, || false).unwrap();
    let end = sim.time();
    if !sim.is_finished() {
        sim.finish().unwrap();
    }
    let lines = sim
        .drain_runtime_events()
        .into_iter()
        .filter_map(|event| match event {
            celox::RuntimeEvent::Display { message } => {
                Some(String::from_utf8_lossy(&message).into_owned())
            }
            _ => None,
        })
        .collect();
    (lines, end, sim.scheduler_stats())
}

/// Delayed continuous assignments (IEEE 1800-2023 10.3.3) run in the
/// compiled scheduler as the reference scheduler runs them: inertial delay
/// (the last of several pending changes applies, a change back to the
/// driven value cancels, a change to the same value moves nothing), unknown
/// values, part-select targets, delays from parameters, values the NBA region
/// writes, and a cancelled update at the end of the simulation, which leaves
/// no event to run to.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn delayed_continuous_assignments_run_compiled_as_the_reference_runs_them() {
    let inertial = r#"`timescale 1ns/1ns
module Top;
  parameter D = 7;
  logic [7:0] a = 0;
  wire [7:0] y;
  assign #10 y = a;
  logic [7:0] b = 0;
  wire [15:0] w;
  assign #(D) w[11:4] = b;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [3:0] q = 0;
  wire [3:0] qd;
  always_ff @(posedge clk) q <= q + 4'd3;
  assign #3 qd = q;
  initial begin
    #1 a = 1; #3 a = 2; #3 a = 3;
    #20 a = 5; #4 a = 3;
    #2 a = 3;
    #2 a = 'x; #12 a = 'z; #12 a = 9;
    #3 b = 8'h5a; #2 b = 8'ha5; #10 b = 8'h0f; #3 b = 8'ha5;
  end
  initial begin
    repeat (90) begin
      #1 $display("%0t y=%h w=%h qd=%h", $time, y, w, qd);
    end
    $finish;
  end
endmodule
"#;
    let cancelled_last = r#"`timescale 1ns/1ns
module Top;
  bit a;
  wire y;
  assign #5 y = a;
  initial begin #6 a = 1; #2 a = 0; end
  final $display("end %0t y=%0d", $time, y);
endmodule
"#;
    for source in [inertial, cancelled_last] {
        for four_state in [false, true] {
            let (reference, reference_end, _) =
                delayed_run(source, four_state, celox::SchedulerMode::Reference);
            let (compiled, compiled_end, stats) =
                delayed_run(source, four_state, celox::SchedulerMode::Compiled);
            assert!(!reference.is_empty());
            assert_eq!(compiled, reference, "four_state={four_state}");
            assert_eq!(compiled_end, reference_end, "four_state={four_state}");
            assert!(
                stats.compiled_slots > 0,
                "the slots of delayed assignments are compiled: {stats:?}"
            );
            delayed_run(source, four_state, celox::SchedulerMode::Differential);
        }
    }
}

/// A delayed continuous assignment whose update would be due past the end
/// of simulation time reports the overflow, as a delay does, instead of
/// applying the value at once.
#[test]
fn delayed_continuous_assignment_past_the_end_of_time_overflows() {
    let source = r#"`timescale 1ns/1ns
module Top(output wire y);
  bit a;
  assign #100 y = a;
  initial #(64'hFFFF_FFFF_FFFF_FFF0) a = 1;
endmodule
"#;
    let build = || {
        celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("delayed.sv"))],
            "Top",
        )
    };
    let overflows = |result: Result<(), celox::RuntimeErrorCode>, what: &str| {
        let error = result.unwrap_err();
        assert!(
            matches!(&error, celox::RuntimeErrorCode::Runtime { message, .. }
                if message.contains("overflows simulation time")),
            "{what}: {error:?}"
        );
    };
    let mut interpreter = build().build_interpreter().unwrap();
    overflows(interpreter.run_until(u64::MAX), "interpreter");
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    for mode in [
        celox::SchedulerMode::Reference,
        celox::SchedulerMode::Compiled,
    ] {
        let mut native = build().scheduler_mode(mode).build_native().unwrap();
        overflows(native.run_until(u64::MAX), &format!("{mode:?}"));
    }
}

/// An update due at the last representable time is applied then: every time
/// up to `u64::MAX` is a deadline.
#[test]
fn delayed_continuous_assignment_due_at_the_last_time_applies() {
    let source = r#"`timescale 1ns/1ns
module Top(output wire y);
  bit a;
  assign #1 y = a;
  initial #(64'hFFFF_FFFF_FFFF_FFFE) a = 1;
endmodule
"#;
    fn check<B: celox::SimBackend>(mut sim: celox::Simulation<B>, what: &str) {
        sim.run_until(u64::MAX - 1).unwrap();
        assert_eq!(sim.get(sim.signal("y")), 0u8.into(), "{what}");
        sim.run_until(u64::MAX).unwrap();
        assert_eq!(sim.get(sim.signal("y")), 1u8.into(), "{what}");
    }
    let build = || {
        celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("delayed.sv"))],
            "Top",
        )
    };
    check(build().build_interpreter().unwrap(), "interpreter");
    #[cfg(feature = "cranelift")]
    check(build().build_cranelift().unwrap(), "cranelift");
    #[cfg(feature = "wasm-runtime")]
    check(build().build_wasm().unwrap(), "wasm");
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    for mode in [
        celox::SchedulerMode::Reference,
        celox::SchedulerMode::Compiled,
    ] {
        check(
            build().scheduler_mode(mode).build_native().unwrap(),
            &format!("native {mode:?}"),
        );
    }
}

#[test]
fn simultaneous_module_paths_use_the_shorter_delay_for_each_transition() {
    let source = r#"
        module Delay(input wire a, output wire y);
            timeunit 1ns / 1ns;
            assign y = a;
            specify
                (a+=>y) = (2, 8);
                (a + *> y) = (6, 3);
            endspecify
        endmodule
        module Top(output wire y);
            timeunit 1ns / 1ns;
            bit a;
            Delay d(a, y);
            initial begin #10 a = 1; #10 a = 0; end
        endmodule
    "#;
    for four_state in [false, true] {
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("paths.sv"))],
            "Top",
        )
        .four_state(four_state)
        .build()
        .unwrap();
        let y = sim.signal("y");
        for (time, value) in [(11, 0u8), (12, 1), (22, 1), (23, 0)] {
            sim.run_until(time).unwrap();
            assert_eq!(
                sim.get(y),
                value.into(),
                "tick {time}, four_state={four_state}"
            );
        }
    }
}
