//! Procedural continuous assignments (IEEE 1800-2023 10.6.1).
use crate::*;

fn display_lines<B: celox::SimBackend>(sim: &mut celox::Simulation<B>) -> Vec<String> {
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

fn simulation(source: &str, four_state: bool) -> celox::SimulatorBuilder<'_, celox::Simulation> {
    celox::Simulation::from_sv_sources(vec![(source, Path::new("assigns.sv"))], "top")
        .four_state(four_state)
}

/// The assigned variable follows the expression, the assignment overrides
/// procedural assignments to the variable, and a `deassign` leaves the
/// variable its value until the next procedural assignment.
const FOLLOWS: &str = r#"`timescale 1ns/1ns
module top;
  int arg;
  logic en;
  logic clk = 0;
  always @(posedge clk) en <= 1'b0;
  initial begin
    arg = 0;
    assign en = (arg == 1);
    #1 $display("A %b", en);
    arg = 1;
    #1 $display("B %b", en);
    en = 1'b0;
    #1 $display("C %b", en);
    arg = 0;
    #1 $display("D %b", en);
    deassign en;
    arg = 1;
    #1 $display("E %b", en);
    en = 1'b1;
    #1 $display("F %b", en);
    // A nonblocking update scheduled before the assignment executes lands
    // after it, and does not change the variable.
    clk = 1;
    #0 assign en = (arg == 1);
    #1 $display("G %b", en);
    $finish;
  end
endmodule"#;

/// A second `assign` of a variable replaces the first, and the variable of
/// a flip-flop is clocked again after the `deassign`.
const FLIP_FLOP: &str = r#"`timescale 1ns/1ns
module top;
  logic q, d, clock, src;
  always @(posedge clock) q <= d;
  initial begin
    clock = 0; d = 1; src = 1;
    #10 assign q = 0;
    #1 clock = 1; #1 clock = 0;
    #1 $display("A %b", q);
    assign q = src;
    #1 d = 0; clock = 1; #1 clock = 0;
    #1 $display("B %b", q);
    src = 0;
    #1 $display("C %b", q);
    src = 1;
    #1 $display("D %b", q);
    deassign q;
    #1 $display("E %b", q);
    #1 clock = 1; #1 clock = 0;
    #1 $display("F %b", q);
    assign q = src;
    #1 $display("G %b", q);
    $finish;
  end
endmodule"#;

/// The statements in an `always` procedure with an event control, which
/// then runs as a process, in each generate block with its own variable.
const LEVEL_SENSITIVE: &str = r#"`timescale 1ns/1ns
module top;
  logic [1:0] clear, preset;
  logic clock, d;
  int show = 0;
  for (genvar i = 0; i < 2; i++) begin : g
    logic [3:0] q;
    always @(clear[i] or preset[i])
      if (!clear[i]) assign q = 4'd0;
      else if (!preset[i]) assign q = 4'd15;
      else deassign q;
    initial forever @(posedge clock) q = {4{d}} ^ 4'(i);
    always @(show) $display("%0d: %0d %0d", show, i, q);
  end
  initial begin
    clock = 0; d = 1; clear = 2'b11; preset = 2'b11;
    #1 clock = 1; #1 clock = 0;
    #1 show = 1;
    #1 clear = 2'b01;
    #1 clock = 1; #1 clock = 0;
    #1 show = 2;
    #1 clear = 2'b11; preset = 2'b10;
    #1 clock = 1; #1 clock = 0;
    #1 show = 3;
    #1 preset = 2'b11; d = 0;
    #1 show = 4;
    #1 clock = 1; #1 clock = 0;
    #1 show = 5;
    #1 $finish;
  end
endmodule"#;

/// The lines of a run of [`LEVEL_SENSITIVE`] from time 1 on, sorted: the
/// blocks print in either order, and the two-state settle at time zero
/// wakes the printing procedures once more.
fn level_sensitive_lines<B: celox::SimBackend>(sim: &mut celox::Simulation<B>) -> Vec<String> {
    let mut lines = display_lines(sim);
    lines.retain(|line| !line.starts_with("0:"));
    lines.sort();
    lines
}

/// The lines of [`LEVEL_SENSITIVE`].
const LEVEL_SENSITIVE_LINES: [&str; 10] = [
    "1: 0 15", "1: 1 14", "2: 0 15", "2: 1 0", "3: 0 15", "3: 1 14", "4: 0 15", "4: 1 14",
    "5: 0 0", "5: 1 1",
];

/// A fractional change must wake both drivers. Replacing the real driver
/// disconnects the old expression, and deassign retains the last value.
const REAL_ASSIGN: &str = r#"`timescale 1ns/1ns
module top;
  real src = 1.25, r;
  shortreal s;
  int n = -3;
  initial begin
    assign r = src;
    assign s = src;
    #1 src = 1.375;
    #1 r = 8.0; s = 9.0;
    $display("%.3f %.3f", r, s);
    assign r = n;
    deassign s;
    #1 src = 5.25; n = -7;
    #1 $display("%.3f %.3f", r, s);
    deassign r;
    r = -0.5; s = 0.25;
    #1 $display("%.3f %.3f", r, s);
  end
endmodule"#;

// The first activation follows startup, but precedes #0. Separate blocks
// may drive disjoint bits, and both updates land in the NBA region.
const QUEUED_STARTUP: &str = r#"`timescale 1ns/1ns
module top;
    bit d;
    bit [1:0] q;
    always_comb begin
        q[0] <= d;
        $display("comb %b", d);
    end
    always_latch if (d) q[1] <= d;
    initial begin
        $display("initial");
        d = 1;
        #0 $display("inactive %b", q);
        #1 $display("after %b", q);
        d = 0;
        #1 $display("after %b", q);
    end
endmodule"#;
const QUEUED_LINES: [&str; 6] = [
    "initial",
    "comb 1",
    "inactive 00",
    "after 11",
    "comb 0",
    "after 10",
];

sv_backends! {
    fn specialized_always_with_a_procedural_driver_can_disable_a_named_block(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
                module top;
                    bit a, d, q;
                    initial begin : worker
                        #2 $display("still running");
                    end
                    always_comb begin
                        assign a = d;
                        deassign a;
                        q <= d;
                        if (d) disable worker;
                    end
                    initial begin
                        #1 d = 1;
                        #2 $display("q=%b", q);
                    end
                endmodule"#;
        }
        @build simulation(source, true);
        sim.run_until(4).unwrap();
        assert_eq!(display_lines(&mut sim), ["q=1"]);
    }
    fn specialized_always_delayed_nba_does_not_block_reactivation(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
                module top;
                    bit d, q, a, r;
                    always_comb q <= #2 d;
                    // A procedural driver selects a different lowering
                    // path. The independent NBA still does not suspend.
                    always_comb begin
                        assign a = d;
                        deassign a;
                        r <= #2 d;
                    end
                    initial begin
                        d = 1;
                        #1 d = 0;
                        #1 $display("%b%b", q, r);
                        #1 $display("%b%b", q, r);
                        #1 $display("%b%b", q, r);
                    end
                endmodule"#;
        }
        @build simulation(source, true);
        sim.run_until(5).unwrap();
        assert_eq!(display_lines(&mut sim), ["00", "11", "00"]);
    }
    fn specialized_always_startup_two_state(sim) {
        @setup {}
        @build simulation(QUEUED_STARTUP, false);
        sim.run_until(3).unwrap();
        assert_eq!(display_lines(&mut sim), QUEUED_LINES);
    }
    fn specialized_always_startup_four_state(sim) {
        @setup {}
        @build simulation(QUEUED_STARTUP, true);
        sim.run_until(3).unwrap();
        assert_eq!(display_lines(&mut sim), QUEUED_LINES);
    }
    fn static_task_assigns_keep_formals_and_locals_after_return(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
                module top;
                    int from_local, from_input, result;
                    task static drive(input int n, input int mode, output int value);
                        int held;
                        held = 2*n;
                        if (mode == 1) begin
                            assign value = held;
                            assign from_local = held;
                            assign from_input = n;
                        end else if (mode == 2) begin
                            deassign value;
                            deassign from_local;
                            deassign from_input;
                            value = 9;
                        end
                    endtask
                    initial begin
                        drive(3, 1, result);
                        #1 $display("%0d %0d %0d", result, from_local, from_input);
                        drive(5, 0, result);
                        #1 $display("%0d %0d", from_local, from_input);
                        drive(5, 2, result);
                        from_local = 11;
                        from_input = 12;
                        #1 $display("%0d %0d %0d", result, from_local, from_input);
                    end
                endmodule"#;
        }
        @build simulation(source, true);
        sim.run_until(4).unwrap();
        assert_eq!(display_lines(&mut sim), ["6 6 3", "10 5", "9 11 12"]);
    }
    fn specialized_drivers_can_be_released_by_another_process(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
                module top;
                    logic q, a;
                    wire w = 1'b0;
                    bit d;
                    always_comb force q = 1'b1;
                    always_latch if (d) force w = d;
                    always_comb assign a = 1'b1;
                    initial begin
                        #1 d = 1;
                        #1 $display("%b%b%b", q, w, a);
                        release q;
                        release w;
                        deassign a;
                        #1 $display("%b%b%b", q, w, a);
                    end
                endmodule"#;
        }
        @build simulation(source, true);
        sim.run_until(4).unwrap();
        assert_eq!(display_lines(&mut sim), ["111", "101"]);
    }

    fn specialized_always_drivers_and_queued_updates(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
                module top;
                    bit d, clk, a, b, c, q;
                    always_comb begin
                        assign a = d;
                        deassign a;
                        q <= d;
                    end
                    always_latch if (d) begin force b = 1; release b; end
                    always_ff @(posedge clk) begin force c = d; release c; end
                    initial begin
                        #1 $display("%b%b%b%b", a,b,c,q);
                        d = 1;
                        #0 $display("%b%b%b%b", a,b,c,q);
                        #1 clk = 1;
                        #1 $display("%b%b%b%b", a,b,c,q);
                        d = 0;
                        #1 $display("%b%b%b%b", a,b,c,q);
                    end
                endmodule"#;
        }
        @build simulation(source, true);
        sim.run_until(5).unwrap();
        assert_eq!(display_lines(&mut sim), ["0000","1100","1111","0110"]);
    }

    fn concatenated_assignments_keep_independent_variable_drivers(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
                module top;
                    logic [2:0] a;
                    logic [1:0] b;
                    bit c;
                    logic signed [3:0] d = -3;
                    initial begin
                        assign {a, {b, c}} = d;
                        #1 $display("%b%b%b", a, b, c);
                        deassign b;
                        b = 2'b01;
                        d = 4'bx0z1;
                        #1 $display("%b%b%b", a, b, c);
                        deassign {a, c};
                        d = 0;
                        #1 $display("%b%b%b", a, b, c);
                    end
                endmodule"#;
        }
        @build simulation(source, true);
        sim.run_until(3).unwrap();
        assert_eq!(display_lines(&mut sim), ["111101", "xxx011", "xxx011"]);
    }

    fn concatenated_procedural_assignment_samples_before_the_first_write(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
                module top;
                    bit a, b;
                    logic [1:0] x, y;
                    initial begin
                        assign {a, b} = {1'b1, a};
                        deassign {a, b};
                        $display("%b%b", a, b);
                        x = 2'bxz;
                        y = 2'b01;
                        assign {x, y} = {y, x};
                        deassign {x, y};
                        $display("%b%b", x, y);
                    end
                endmodule"#;
        }
        @build simulation(source, true);
        sim.run_until(1).unwrap();
        assert_eq!(display_lines(&mut sim), ["10", "01xz"]);
    }

    fn real_procedural_assignment(sim) {
        @setup {}
        @build simulation(REAL_ASSIGN, false);
        sim.run_until(100).unwrap();
        assert_eq!(display_lines(&mut sim), ["1.375 1.375", "-7.000 1.375", "-0.500 0.250"]);
    }
    fn assigned_variable_follows_its_expression(sim) {
        @setup {}
        @build simulation(FOLLOWS, false);
        sim.run_until(100).unwrap();
        assert_eq!(display_lines(&mut sim), ["A 0", "B 1", "C 1", "D 0", "E 0", "F 1", "G 1"]);
    }
    fn assigned_four_state_variable_follows_its_expression(sim) {
        @setup {}
        @build simulation(FOLLOWS, true);
        sim.run_until(100).unwrap();
        assert_eq!(display_lines(&mut sim), ["A 0", "B 1", "C 1", "D 0", "E 0", "F 1", "G 1"]);
    }
    fn assign_overrides_a_flip_flop_until_deassign(sim) {
        @setup {}
        @build simulation(FLIP_FLOP, false);
        sim.run_until(100).unwrap();
        assert_eq!(display_lines(&mut sim), ["A 0", "B 1", "C 0", "D 1", "E 1", "F 0", "G 1"]);
    }
    fn assign_overrides_a_four_state_flip_flop_until_deassign(sim) {
        @setup {}
        @build simulation(FLIP_FLOP, true);
        sim.run_until(100).unwrap();
        assert_eq!(display_lines(&mut sim), ["A 0", "B 1", "C 0", "D 1", "E 1", "F 0", "G 1"]);
    }
    fn assign_in_level_sensitive_always_of_generate_blocks(sim) {
        @setup {}
        @build simulation(LEVEL_SENSITIVE, false);
        sim.run_until(100).unwrap();
        assert_eq!(level_sensitive_lines(&mut sim), LEVEL_SENSITIVE_LINES);
    }
    fn assign_in_level_sensitive_always_of_four_state_generate_blocks(sim) {
        @setup {}
        @build simulation(LEVEL_SENSITIVE, true);
        sim.run_until(100).unwrap();
        assert_eq!(level_sensitive_lines(&mut sim), LEVEL_SENSITIVE_LINES);
    }
}

#[test]
fn specialized_always_scheduled_writers_still_exclude_other_processes() {
    for bodies in [
        "always_comb q <= a; always_comb q <= b;",
        "always_latch if (a) q <= b; always @(b) q = a;",
        "initial q = 0; always_comb q <= a;",
    ] {
        let source = format!("module top; bit q, a, b; {bodies} endmodule");
        for four_state in [false, true] {
            let builder = || simulation(&source, four_state);
            for error in [builder().build().err(), builder().build_interpreter().err()] {
                let error = error.expect("overlapping writes must fail").to_string();
                assert!(
                    error.contains("multiple variable drivers for `q`"),
                    "{bodies} {error}"
                );
            }
        }
    }
}

/// A `deassign` without an `assign` of its variable ends nothing: it does
/// not make the variable the target of a procedural continuous assignment,
/// so another procedure may write it, and the statement itself is dropped.
#[test]
fn deassign_without_assign_leaves_the_variable_to_its_drivers() {
    let source = r#"`timescale 1ns/1ns
module top;
  logic q, d;
  always_comb q = d;
  initial begin
    deassign q;
    d = 1'b1;
    #1 $display("q=%b", q);
    $finish;
  end
endmodule"#;
    let mut sim = simulation(source, false).build().unwrap();
    sim.run_until(100).unwrap();
    assert_eq!(display_lines(&mut sim), ["q=1"]);
}

#[test]
fn rejected_procedural_continuous_assignments_name_their_reason() {
    for (body, expected) in [
        (
            "logic [3:0] v; initial assign v[0] = 1'b1;",
            "assigns a whole variable",
        ),
        ("wire w; initial assign w = 1'b1;", "net `w`"),
        (
            "logic v, a; always_comb begin assign v = a; #1 deassign v; end",
            "timing control",
        ),
        (
            "logic v; function void f(); assign v = 1'b1; endfunction initial f();",
            "in a subroutine",
        ),
        (
            "logic v, r, d; task automatic t(); fork assign r = d; join_none endtask \
             initial begin assign v = 1'b1; t(); end",
            "in a subroutine",
        ),
        (
            "logic v; initial begin automatic logic a = 1; assign v = a; end",
            "reads a variable of a procedural block",
        ),
        (
            "logic v; task static t(); automatic logic a; assign v = a; endtask initial t();",
            "reads a variable of a procedural block",
        ),
        (
            "task static t(); automatic logic a; assign a = 1; endtask initial t();",
            "to a variable of a procedural block",
        ),
        (
            "initial begin static logic v; assign v = 1'b1; end",
            "to a variable of a procedural block",
        ),
        (
            "logic v, a; assign v = a; initial assign v = 1'b1;",
            "which a continuous assignment",
        ),
        (
            "logic v, a; function void set(); v = a; endfunction always_comb set(); \
             initial assign v = 1'b1;",
            "which a continuous assignment",
        ),
        (
            "logic v, a; task pass(output logic o); o = a; endtask \
             always_comb pass(v); initial assign v = 1'b1;",
            "which a continuous assignment",
        ),
        (
            "logic v, a; task bump(inout logic o); o = a; endtask \
             task wrap(output logic o); bump(o); endtask \
             always_comb wrap(v); initial assign v = 1'b1;",
            "which a continuous assignment",
        ),
        (
            "logic v, r, a; task pass(output logic [1:0] o); o = {a, a}; endtask \
             always_comb pass({v, r}); initial assign v = 1'b1;",
            "which a continuous assignment",
        ),
        (
            "logic v; integer n; always_comb n = $sscanf(\"1\", \"%d\", v); \
             initial assign v = 1'b1;",
            "which a continuous assignment",
        ),
        (
            "logic v; integer n; function void scan(); n = $sscanf(\"1\", \"%d\", v); \
             endfunction always_comb scan(); initial assign v = 1'b1;",
            "which a continuous assignment",
        ),
        (
            "logic v, a; function logic twice(logic x); return x; endfunction \
             initial assign v = twice(a);",
            "procedural continuous assignment of an expression",
        ),
        (
            "logic [1:0] a; logic b; initial assign {a[0], b} = 2'b01;",
            "bit-select or part-select",
        ),
        // A `deassign` without an `assign` names a valid target too.
        ("wire w; initial deassign w;", "net `w`"),
        ("string s; initial deassign s;", "numeric variable"),
    ] {
        let source = format!("module top; {body} endmodule");
        let error = match simulation(&source, false).build() {
            Ok(_) => panic!("{body}: accepted"),
            Err(error) => error.to_string(),
        };
        // The report wraps long lines behind a `│` gutter.
        let error = error
            .split(|c: char| c.is_whitespace() || c == '│')
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(error.contains(expected), "{body}: {error}");
    }
}

/// A package task that writes its `output` actual from an `always_comb` is
/// that procedure's write of the actual (9.2.2.2.1), also through an import.
#[test]
fn imported_task_outputs_are_writes_of_the_calling_procedure() {
    for call in ["p::pass(v)", "pass(v)"] {
        let source = format!(
            "package p; task automatic pass(output logic o); o = 1'b0; endtask endpackage \
             module top; import p::*; logic v; always_comb {call}; \
             initial assign v = 1'b1; endmodule"
        );
        let error = match simulation(&source, false).build() {
            Ok(_) => panic!("{call}: accepted"),
            Err(error) => error.to_string(),
        };
        let error = error
            .split(|c: char| c.is_whitespace() || c == '│')
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            error.contains("which a continuous assignment"),
            "{call}: {error}"
        );
    }
}

#[test]
fn virtual_interface_handles_are_not_procedural_assign_targets() {
    let source = "interface bus_if; logic data; endinterface \
                  module top; virtual bus_if vif1, vif2; \
                  initial assign vif1 = vif2; endmodule";
    let error = match simulation(source, false).build() {
        Ok(_) => panic!("virtual interface target: accepted"),
        Err(error) => error.to_string(),
    };
    let error = error
        .split(|c: char| c.is_whitespace() || c == '│')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        error.contains("numeric variable"),
        "virtual interface target: {error}"
    );
}
