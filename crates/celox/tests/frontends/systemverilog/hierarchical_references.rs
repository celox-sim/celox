use super::*;

pub(super) fn displayed(source: &str) -> Vec<String> {
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("hier.sv"))], "Top")
        .build_cranelift()
        .unwrap();
    sim.run_until(1_000_000).unwrap();
    sim.drain_runtime_events()
        .into_iter()
        .filter_map(|event| match event {
            celox::RuntimeEvent::Display { message } => Some(String::from_utf8(message).unwrap()),
            _ => None,
        })
        .collect()
}

#[test]
fn named_blocks_export_the_same_static_storage_to_other_processes() {
    let source = r#"
        module Top;
            initial @(sub.i) sub.j = sub.i;
            initial begin : sub
                static integer i = 1;
                static integer j = 0;
                #0 $display("%0d %0d", i, j);
                #1 i = 7;
                #1 $display("%0d %0d", i, j);
            end
        endmodule
    "#;
    assert_eq!(displayed(source), ["1 0", "7 7"]);
}

#[test]
fn named_blocks_hide_automatic_and_unnamed_block_variables() {
    for decl in [
        "begin : b automatic integer x = 1; end",
        "begin integer hidden; begin : b static integer x; end end",
    ] {
        let source = format!("module Top; initial {decl} initial $display(b.x); endmodule");
        let error = build_error(&source);
        assert!(error.contains("b.x"), "{error}");
    }
}

#[test]
fn named_blocks_with_only_declarations_keep_their_scope() {
    let source = r#"
        module Leaf;
            initial begin : b reg x; end
            initial fork : c reg x; join
            initial begin
                Leaf.b.x = 0;
                Leaf.c.x = 1;
            end
        endmodule
        module Top;
            Leaf u();
            initial #1 $display("%b %b", u.b.x, u.c.x);
        endmodule
    "#;
    assert_eq!(displayed(source), ["0 1"]);
}

// Each selected generate block declares its own task and static local
// (IEEE 1800-2023 27.3, 23.6). Observe the local while the task is suspended.
#[test]
fn generated_task_enable_and_static_references_share_one_instance() {
    let source = r#"
        `timescale 1ns/1ns
        module Top;
            localparam SELECT = 1;
            if (SELECT) begin : g
                task sample;
                    bit x;
                    x = 1;
                    #2 x = 0;
                endtask
            end else begin : g
                task sample;
                    bit x;
                    x = 0;
                endtask
            end
            task sample;
                bit x;
                x = 1;
            endtask
            initial g.sample;
            initial begin
                sample();
                #1 $display("%b %b", g.sample.x, sample.x);
                #2 $display("%b %b", g.sample.x, sample.x);
            end
        endmodule
    "#;
    assert_eq!(displayed(source), ["1 1", "0 1"]);
}

#[test]
fn generated_task_statics_are_distinct_for_each_loop_iteration() {
    let source = r#"
        module Top;
            for (genvar i = 0; i < 2; i++) begin : lanes
                task set_value(input bit value);
                    bit x;
                    x = value;
                endtask
            end
            localparam LAST = 1;
            initial begin
                lanes[0].set_value(0);
                lanes[LAST].set_value(1);
                $display("%b %b", lanes[0].set_value.x, lanes[LAST].set_value.x);
            end
        endmodule
    "#;
    assert_eq!(displayed(source), ["0 1"]);
}

#[test]
fn unnamed_generated_tasks_are_only_visible_within_their_scope() {
    let source = r#"
        module Top;
            if (1) begin
                task sample;
                    bit x;
                    x = 1;
                endtask
                initial begin sample(); $display("%b", sample.x); end
            end
            EXTERNAL
        endmodule
    "#;
    assert_eq!(displayed(&source.replace("EXTERNAL", "")), ["1"]);
    for statement in ["genblk1.sample;", "$display(genblk1.sample.x);"] {
        let error = build_error(&source.replace("EXTERNAL", &format!("initial {statement}")));
        assert!(
            error.contains("unresolved hierarchical reference `genblk1.sample"),
            "{error}"
        );
    }
}

#[test]
fn interface_calls_respect_unnamed_generate_scopes() {
    let source = r#"
        interface Bus;
            function automatic int read();
                return 37;
            endfunction
        endinterface
        interface Tap(Bus port);
        endinterface
        module Holder(Bus p);
            Bus nested();
            Tap link(p);
        endmodule
        module Driver;
            initial $display("%0d", CALL);
        endmodule
        module Top;
            if (1) begin
                Bus bus();
                Tap local_tap(bus);
                Holder h(bus);
                Driver d();
            end
        endmodule
    "#;
    for path in ["bus", "h.nested", "local_tap.port", "h.link.port"] {
        let call = format!("{path}.read()");
        assert_eq!(displayed(&source.replace("CALL", &call)), ["37"]);
        let error = build_error(&source.replace("CALL", &format!("Top.genblk1.{call}")));
        assert!(
            error.contains(&format!(
                "unresolved hierarchical reference `Top.genblk1.{path}.read`"
            )),
            "{error}"
        );
    }
}

#[test]
fn hierarchical_calls_respect_interface_modport_imports() {
    let source = r#"
        interface Bus;
            function automatic int allowed();
                return hidden();
            endfunction
            function automatic int hidden();
                return 37;
            endfunction
            modport View(import allowed);
        endinterface
        KIND Sink(Bus.View port);
            initial $display("%0d", port.allowed());
        endKIND
        module Top;
            Bus b();
            Sink s(b);
            initial $display("%0d", s.port.hidden());
        endmodule
    "#;
    for kind in ["module", "interface"] {
        let error = build_error(&source.replace("KIND", kind));
        assert!(
            error.contains("unresolved hierarchical reference `s.port.hidden`"),
            "{error}"
        );
    }
}

#[test]
fn generated_tasks_do_not_leak_names_or_expose_automatic_locals() {
    let source = r#"
        module Top;
            if (1) begin : g
                task automatic sample;
                    bit x;
                    x = 1;
                endtask
            end
            initial STATEMENT
        endmodule
    "#;
    let error = build_error(&source.replace("STATEMENT", "sample();"));
    assert!(
        error.contains("unresolved hierarchical reference `sample`"),
        "{error}"
    );
    let error = build_error(&source.replace("STATEMENT", "$display(g.sample.x);"));
    assert!(
        error.contains("unresolved hierarchical reference `g.sample.x`"),
        "{error}"
    );
}

#[test]
fn packed_parameter_bounds_use_the_declared_width_of_earlier_parameters() {
    let source = r#"
        module Child #(parameter logic [3:0] W = 4'hf,
                       parameter logic [(&W):0] P = 2'b10) ();
        endmodule
        module Top;
            Child c();
            initial $display("%b %b", c.P[1], c.P[0]);
        endmodule
    "#;
    assert_eq!(displayed(source), ["1 0"]);
}

fn build_error(source: &str) -> String {
    Simulator::from_sv_sources(vec![(source, Path::new("hier.sv"))], "Top")
        .build_cranelift()
        .expect_err("the design must be rejected")
        .to_string()
        // The report wraps long messages.
        .replace('│', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn design_code_cannot_access_program_signals_or_call_program_code() {
    for statement in [
        "$display(p.value);",
        "$root.Top.p.value = 42;",
        "$display(p.connected);",
        "$display(p.read_value());",
    ] {
        let source = format!(
            "module Top;
                program p;
                    int value = 11;
                    wire connected = 1;
                    function int read_value(); return value; endfunction
                endprogram
                initial {statement}
            endmodule"
        );
        let error = build_error(&source);
        assert!(error.contains("outside a program"), "{statement}: {error}");
    }
}

#[test]
fn programs_can_read_other_programs_and_their_enclosing_design() {
    let source = r#"
        module Top;
            int design_value = 7;
            program source_program;
                int value = 11;
                localparam int P = 9;
            endprogram
            program observer;
                initial $display("%0d %0d", source_program.value, design_value);
            endprogram
            initial $display("%0d", source_program.P);
            if (0) initial $display(source_program.value);
        endmodule
    "#;
    assert_eq!(displayed(source), ["9", "11 7"]);
}

// `$root` names the top instance from anywhere in the hierarchy (IEEE
// 1800-2023 23.3.1), including as an edge event of a flip-flop.
#[test]
fn root_names_start_at_the_top_instance() {
    let source = r#"
        `timescale 1ns/1ns
        module Leaf;
            logic [7:0] ticks = 8'd0;
            always @(posedge $root.Top.clk) ticks <= ticks + 8'd1;
        endmodule
        module Top;
            logic clk = 0;
            Leaf l0();
            Leaf l1();
            always #5 clk = ~clk;
            initial begin
                #22 $display("%0d %0d", $root.Top.l0.ticks, l1.ticks);
                $finish;
            end
        endmodule
    "#;
    assert_eq!(displayed(source), ["2 2"]);
}

// The source must be the simulation root. A wrapper would change
// the absolute paths these two operations bind (23.3.1, 23.6).
#[test]
fn root_names_can_first_appear_as_update_targets() {
    let source = r#"
        `timescale 1ns/1ns
        module Worker;
            task automatic bump(inout int n);
                n += 9;
            endtask
            initial begin
                bump($root.Top.count);
                $root.Top.index++;
            end
        endmodule
        module Top;
            int count = 5;
            int index = 3;
            Worker w();
            initial #1 $display("%0d %0d", count, index);
        endmodule
    "#;
    assert_eq!(displayed(source), ["14 4"]);
}

// A continuous assignment may drive a variable of another instance through a
// hierarchical name when nothing else writes it (IEEE 1800-2023 6.5, 23.6).
#[test]
fn continuous_assignments_drive_variables_of_other_instances() {
    let source = r#"
        `timescale 1ns/1ns
        module Child; logic [7:0] v; logic [7:0] w; assign w = v + 8'd1; endmodule
        module Top;
            logic [7:0] a = 8'h41;
            Child c();
            assign c.v = a;
            initial begin
                #1 $display("%h", c.w);
                a = 8'h7f;
                #1 $display("%h", c.w);
            end
        endmodule
    "#;
    // Verilator 5.054 prints the same.
    assert_eq!(displayed(source), ["42", "80"]);
    // The variable's own module may not drive it as well.
    for driver in ["assign v = 8'd5;", "always_comb v = 8'd5;"] {
        let error = build_error(&format!(
            "module Child; logic [7:0] v; {driver} endmodule \
             module Top(input logic [7:0] a); Child c(); assign c.v = a; endmodule"
        ));
        assert!(
            error.contains("multiple variable drivers for `v`, which another module writes"),
            "{driver}: {error}"
        );
    }
}

#[test]
fn continuous_net_drivers_resolve_across_instance_boundaries() {
    let source = r#"`timescale 1ns/1ns
        module Pins(input wire [1:0] clk); endmodule
        module Probe(input wire [1:0] extra); assign pins.clk = extra; endmodule
        module Pair(input wire [1:0] clk, extra);
            Pins pins(clk);
            Probe probe(extra);
        endmodule
        module Top;
            logic [1:0] clk, extra;
            Pair p(clk, extra), other(extra, 2'bzz);
            initial begin
                clk = 2'b10; extra = 2'bzz;
                #1 $display("%b %b", p.pins.clk, other.pins.clk);
                extra = 2'b11;
                #1 $display("%b %b", p.pins.clk, other.pins.clk);
                clk = 2'bzz;
                #1 $display("%b %b", p.pins.clk, other.pins.clk);
            end
        endmodule"#;
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("net.sv"))], "Top")
        .four_state(true)
        .build_cranelift()
        .unwrap();
    assert!(sim.warnings().iter().any(|warning| matches!(
        warning, celox::CompilationWarning::SystemVerilog(celox::SvFrontendWarning {
            kind: celox::SvFrontendWarningKind::DrivenInputPort {port}, ..
        }) if port == "Pins.clk"
    )));
    sim.run_until(1_000_000).unwrap();
    let lines: Vec<_> = sim
        .drain_runtime_events()
        .into_iter()
        .filter_map(|event| match event {
            celox::RuntimeEvent::Display { message } => Some(String::from_utf8(message).unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(lines, ["10 zz", "1x 11", "11 11"]);
}

#[test]
fn hierarchical_wire_drivers_keep_strength_across_input_connections() {
    let source = r#"`timescale 1ns/1ns
        module Leaf(input wire p); endmodule
        module Relay(input wire w); Leaf leaf(w); endmodule
        module Top; wire weak_net; assign (weak0, weak1) weak_net = 1'b0;
            Relay r(weak_net); assign r.leaf.p = 1'b1;
            initial #1 $display("%b", r.leaf.p);
        endmodule"#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("weak-input.sv"))], "Top")
            .four_state(true)
            .build_cranelift()
            .unwrap();
    sim.run_until(1_000_000).unwrap();
    assert!(
        sim.drain_runtime_events()
            .iter()
            .any(|e| matches!(e, celox::RuntimeEvent::Display {message} if message == b"1"))
    );
}

#[test]
fn hierarchical_wire_drivers_keep_strength_across_output_connections() {
    let source = r#"`timescale 1ns/1ns
        module Weak(output wire y); assign (weak0, weak1) y = 0; endmodule
        module Relay(output wire y); Weak w(y); endmodule
        module Box; wire w; Relay r(w); endmodule
        module Top;
            Box b();
            assign b.w = 1'b1;
            initial #1 $display("%b", b.w);
        endmodule"#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("strength.sv"))], "Top")
            .four_state(true)
            .build_cranelift()
            .unwrap();
    sim.run_until(1_000_000).unwrap();
    assert!(
        sim.drain_runtime_events()
            .iter()
            .any(|e| matches!(e,celox::RuntimeEvent::Display{message} if message==b"1"))
    );
}

#[test]
fn hierarchical_assignments_in_one_scope_keep_their_own_strengths() {
    let source = r#"`timescale 1ns/1ns
        module Leaf; wire w; endmodule
        module Top;
            Leaf l();
            assign (weak0, weak1) l.w = 1'b0;
            assign l.w = 1'b1;
            initial #1 $display("%b", l.w);
        endmodule"#;
    assert_eq!(displayed(source), ["1"]);
}

#[test]
fn floating_and_partially_driven_child_outputs_in_two_state_resolution() {
    let source = r#"`timescale 1ns/1ns
        module Float(output wire y); endmodule
        module Box; wire w; Float f(w); endmodule
        module Top; Box b(); assign b.w = 1'b1;
            initial #1 $display("%b", b.w);
        endmodule"#;
    assert_eq!(displayed(source), ["1"]);
    let wider = source
        .replace("wire w; Float f(w)", "wire [1:0] w; Float f(w)")
        .replace("assign b.w = 1'b1", "assign b.w = 2'b11");
    assert_eq!(displayed(&wider), ["01"]);
    let concat = wider.replace("Float f(w)", "Float f({w[0], w[1]})");
    assert_eq!(displayed(&concat), ["10"]);
    let error = build_error(
        "module Half(output wire [1:0] y); assign y[0] = 1'b1; endmodule
         module Box; wire [1:0] w; Half h(w); endmodule
         module Top; Box b(); assign b.w[1] = 1'b1; endmodule",
    );
    assert!(
        error.contains("two-state resolution of an X/Z driver"),
        "{error}"
    );
}

#[test]
fn competing_drivers_of_a_forwarded_hierarchically_driven_output() {
    let source = "module Leaf(output wire y); assign (weak0, weak1) y = 1'b0; endmodule
        module Box; wire w; Leaf l(w); endmodule
        module Top; Box b(); assign b.l.y = 1'b1; assign b.w = 1'b0; endmodule";
    // A strong-only forwarded net retains its effective strength in both scopes.
    let strong = source
        .replace("assign (weak0, weak1) y = 1'b0;", "")
        .replace(
            "assign b.w = 1'b0;",
            "assign b.w = 1'b1; initial #1 $display(\"%b\", b.w);",
        );
    assert_eq!(displayed(&strong), ["1"]);
    let error = Simulator::from_sv_sources(vec![(source, Path::new("forwarded.sv"))], "Top")
        .four_state(true)
        .build_cranelift()
        .expect_err("the effective output strength varies");
    assert!(
        error.to_string().contains("net type or strengths for `w`"),
        "{error}"
    );
}

#[test]
fn disjoint_hierarchical_driver_ranges_keep_their_own_strength_and_state() {
    let source = r#"`timescale 1ns/1ns
        module Pins; wire [1:0] w; assign w[0] = 1'b1; endmodule
        module Top;
            Pins pins();
            assign pins.w[0] = 1'b1;
            assign pins.w[1] = 1'bz;
            initial #1 $display("%b", pins.w[0]);
        endmodule"#;
    assert_eq!(displayed(source), ["1"]);
}

#[test]
fn disjoint_foreign_drive_preserves_locally_resolved_high_impedance_strengths() {
    let source = r#"`timescale 1ns/1ns
        module Leaf; wire [1:0] w;
            assign (highz0, strong1) w[0] = 1'b0;
            assign w[0] = 1'b0;
        endmodule
        module Top; Leaf l(); assign l.w[1] = 1'b1;
            initial #1 $display("%b", l.w);
        endmodule"#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("disjoint.sv"))], "Top")
            .four_state(true)
            .build_cranelift()
            .unwrap();
    sim.run_until(1_000_000).unwrap();
    assert!(
        sim.drain_runtime_events()
            .iter()
            .any(|e| matches!(e, celox::RuntimeEvent::Display {message} if message == b"10"))
    );
}

#[test]
fn omitted_input_connections_allow_hierarchical_drives() {
    let source = r#"`timescale 1ns/1ns
        module Leaf(input wire [1:0] p); endmodule
        module Def(input wire p = 1'b0); endmodule
        module Top;
            Leaf open(), named(.p());
            Def known();
            assign open.p = 2'b11;
            assign named.p[1] = 1'b1;
            assign known.p = 1'b1;
            initial #1 $display("%b %b %b", open.p, named.p, known.p);
        endmodule"#;
    assert_eq!(displayed(source), ["11 10 0"]);
    let error = build_error(
        "module Leaf(input wire p = 1'bz); endmodule
         module Top; Leaf l(); assign l.p = 1'b1; endmodule",
    );
    assert!(
        error.contains("two-state resolution of an X/Z driver"),
        "{error}"
    );
}

#[test]
fn hierarchical_net_resolution_reports_unrepresentable_connections() {
    let error = build_error(
        "module Leaf; wire w = 1'b1; endmodule
        module Top; Leaf l(); assign l.w = 1'bz; endmodule",
    );
    assert!(
        error.contains("two-state resolution of an X/Z driver"),
        "{error}"
    );
    let error = build_error(
        "module Leaf(inout wire p); endmodule
        module Top; wire w = 1'b0; Leaf l(w); assign l.p = 1'b1; endmodule",
    );
    assert!(error.contains("bidirectional connection"), "{error}");
}

#[test]
fn rejects_unsupported_hierarchical_drivers_by_name() {
    let child = "module Child; logic [7:0] v; wire [7:0] n = 8'd3; endmodule";
    let error = build_error(&format!(
        "{child} module Top; Child c(); initial c.n = 8'd1; endmodule"
    ));
    assert!(
        error.contains("driver of a net through hierarchical name `c.n`"),
        "{error}"
    );
}

#[test]
fn escaped_literal_brackets_do_not_select_an_instance_element() {
    for (declaration, reference) in [
        (r"\row.id [1:0]", r"\row.id[1] .value"),
        (r"\row.id[1] ", r"\row.id [1].value"),
    ] {
        let error = build_error(&format!(
            "module Child; int value; endmodule
             module Top; int y; Child {declaration}(); initial y = {reference}; endmodule"
        ));
        assert!(
            error.contains("unresolved hierarchical reference"),
            "{error}"
        );
    }
}

#[test]
fn rejects_names_that_denote_no_signal() {
    let error = build_error(
        "module Child; logic v; endmodule \
         module Top; logic y; Child c(); initial y = c.missing; endmodule",
    );
    assert!(
        error.contains("unresolved hierarchical reference `c.missing`"),
        "{error}"
    );
}

#[test]
fn rejects_hierarchical_writes_next_to_exclusive_drivers() {
    let error = build_error(
        "module C(input logic [7:0] a); logic [7:0] v; assign v = a; endmodule \
         module Top; logic [7:0] a = 1; C c(.a(a)); initial #1 c.v = 8'd5; endmodule",
    );
    assert!(
        error.contains("which another module writes through a hierarchical name: its module drives it continuously"),
        "{error}"
    );
    let error = build_error(
        "module C(input logic clk); logic [7:0] v = 0; always @(posedge clk) v <= v + 1; endmodule \
         module Top; logic clk = 0; C c(.clk(clk)); always_ff @(posedge clk) c.v <= 8'd9; endmodule",
    );
    assert!(error.contains("an always_ff process writes it"), "{error}");
}

// Ordinary `always` processes may write one variable, also through a
// hierarchical name (IEEE 1800-2023 6.5): each write stores the bits it
// assigns, so neither loses the bits of the other.
#[test]
fn ordinary_always_processes_share_a_variable_through_hierarchical_names() {
    let source = r#"
        `timescale 1ns/1ns
        module C(input logic clk, input logic [2:0] idx);
            logic [7:0] q = 0;
            always @(posedge clk) q[idx] <= 1'b1;
        endmodule
        module Top(output logic [7:0] seen);
            logic clk = 0;
            logic [2:0] idx = 7;
            C c(.clk(clk), .idx(idx));
            always @(posedge clk) c.q[0] = 1'b1;
            initial begin
                #1 clk = 1;
                #1 clk = 0; idx = 3;
                #1 clk = 1;
                #1 seen = c.q;
            end
        endmodule
    "#;
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("hier.sv"))], "Top")
        .build_cranelift()
        .unwrap();
    sim.run_until(10).unwrap();
    assert_eq!(sim.get(sim.signal("seen")), 0b1000_1001u8.into());
}

// Names in a module with an interface port resolve in the module as
// written, not in the specialization made for the interface, including
// names that start at its own name.
#[test]
fn names_resolve_below_instances_with_interface_ports() {
    let source = r#"
        `timescale 1ns/1ns
        interface Bus; logic [7:0] d; endinterface
        module C; logic [7:0] v = 8'd4; endmodule
        module Leaf(interface bus);
            C c();
            bit q = 1;
            initial #1 $display("%0d %0d", c.v, Leaf.q);
        endmodule
        module Top; Bus b(); Leaf l(.bus(b)); endmodule
    "#;
    assert_eq!(displayed(source), ["4 1"]);
}

// A member of an interface instance of another instance, also of an
// element of an interface instance array, is named through the instance
// (IEEE 1800-2023 23.6, 25.3), as Caliptra's bus monitor reads
// `caliptra_top_dut.responder_inst[sl_i].hreadyout`.
#[test]
fn members_of_interface_instances_of_other_instances() {
    let source = r#"
        `timescale 1ns/1ns
        interface Bus #(parameter W = 8); logic [W-1:0] d; logic r; endinterface
        module Dut(input logic [7:0] base);
            Bus #(.W(8)) one();
            Bus #(.W(8)) many[0:2]();
            assign one.d = base;
            for (genvar k = 0; k < 3; k++) begin : drive
                assign many[k].d = base + 8'(k);
            end
        endmodule
        module Top;
            logic [7:0] base = 8'h10;
            Dut dut(base);
            logic [7:0] seen [0:2];
            for (genvar i = 0; i < 3; i++) begin : mon
                always @* seen[i] = dut.many[i].d;
            end
            initial begin
                #1 $display("%h %h %h %h %h", dut.one.d, dut.many[0].d, dut.many[2].d, seen[1], seen[2]);
                base = 8'h40;
                #1 $display("%h %h %h %h %h", dut.one.d, dut.many[0].d, dut.many[2].d, seen[1], seen[2]);
            end
        endmodule
    "#;
    // Icarus and Verilator print the same.
    assert_eq!(displayed(source), ["10 10 12 11 12", "40 40 42 41 42"]);
}

// An upward name finds its scope from instances at different depths (IEEE
// 1800-2023 23.8): when that scope is one instance of the design, every
// instance of the module denotes the same object.
#[test]
fn upward_names_from_instances_at_different_depths_denote_one_object() {
    let design = |cores: &str| {
        format!(
            r#"
            `timescale 1ns/1ns
            module Probe(output logic [7:0] value, output logic odd);
                assign value = Core.counter;
                assign odd = Core.counter[0];
            endmodule
            module Leaf(output logic [7:0] value);
                logic odd;
                Probe probe(value, odd);
            endmodule
            module Mid(output logic [7:0] near, far);
                logic odd;
                Probe probe(near, odd);
                Leaf leaf(far);
            endmodule
            module Core(input logic clk, output logic [23:0] seen);
                logic [7:0] counter = 8'd5;
                logic [7:0] direct, near, far, below;
                logic odd;
                always @(posedge clk) counter <= counter + 8'd3;
                Probe probe(direct, odd);
                Mid mid(near, far);
                Leaf leaf(below);
                assign seen = {{direct, near, far}} ^ {{16'd0, below}} ^ {{23'd0, odd}};
            endmodule
            module Top;
                logic clk = 0;
                logic [23:0] seen{cores};
                initial begin
                    #1 $display("%h", seen);
                    clk = 1;
                    #1 $display("%h", seen);
                end
            endmodule
        "#
        )
    };
    // 5 and then 8 in each of the three bytes; the fourth probe and the
    // parity cancel in the low byte but for the parity bit.
    assert_eq!(
        displayed(&design("; Core core(clk, seen)")),
        ["050501", "080800"]
    );
    // From two cores the name denotes two objects, one for each.
    let error = build_error(&design(", other; Core a(clk, seen), b(clk, other)"));
    assert!(
        error.contains(
            "upward hierarchical reference `Core.counter` that denotes different objects in \
             instances of module"
        ),
        "{error}"
    );
}

// A forced signal that is the target of a hierarchical name stays forceable
// in the specialization the name resolution makes.
#[test]
fn forced_targets_of_hierarchical_names_stay_forceable() {
    let source = r#"
        `timescale 1ns/1ns
        module C; logic [7:0] v = 8'd4; logic [7:0] q = 8'd1; endmodule
        module Top;
            C c();
            initial #1 $display("%0d %0d", c.v, c.q);
        endmodule
    "#;
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("hier.sv"))], "Top")
        .native_force_support(true)
        .signal_access(celox::SignalAccessOptions {
            force_signals: vec!["Top.c.q".into()],
            ..Default::default()
        })
        .build_cranelift()
        .unwrap();
    sim.run_until(10).unwrap();
    let displayed: Vec<_> = sim
        .drain_runtime_events()
        .into_iter()
        .filter_map(|event| match event {
            celox::RuntimeEvent::Display { message } => Some(String::from_utf8(message).unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(displayed, ["4 1"]);
}

#[test]
fn generated_array_members_require_all_indices_and_a_visible_scope() {
    let source = r#"
        typedef struct { int n = 7; real r; } item_t;
        module Top;
            if (1) begin : g
                item_t a[4:2][6:5];
            end
            initial begin STATEMENT end
        endmodule
    "#;
    for (statement, expected) in [
        ("g.a[3].n = 1;", "g.a[3].n"),
        ("$display(g.a[3].n);", "g.a[3].n"),
        ("int g; g.a[3][6].n = 1;", "structure member"),
    ] {
        let error = build_error(&source.replace("STATEMENT", statement));
        assert!(error.contains(expected), "{statement}: {error}");
    }
}

#[test]
fn a_relative_generate_name_stops_at_the_nearest_declaration() {
    for (outer, inner, name) in [
        ("if (1)", "if (1)", "g"),
        (
            "for (genvar i = 0; i < 1; i++)",
            "for (genvar i = 0; i < 0; i++)",
            "g[0]",
        ),
    ] {
        let error = build_error(&format!(
            "module Top(output wire y);
                {outer} begin : g wire x = 1; end
                if (1) begin : outer
                    assign y = {name}.x;
                    {inner} begin : g end
                end
            endmodule"
        ));
        assert!(
            error.contains(&format!(
                "unresolved hierarchical reference `outer.{name}.x`"
            )),
            "{error}"
        );
    }
}

#[test]
fn an_empty_local_generate_scope_hides_its_ancestors_parameter() {
    let error = build_error(
        "
        module Child(output int q);
            if (1) begin : g end
            assign q = g.P;
        endmodule
        module Top(output int q);
            if (1) begin : g localparam int P = 7; end
            Child u(q);
        endmodule
    ",
    );
    assert!(
        error.contains("unresolved hierarchical reference `g.P`"),
        "{error}"
    );
}

// With no local g, 23.8(b,c) continues the search past an ancestor's
// generate block that lacks P. The complete name matches in Top.
#[test]
fn upward_search_continues_past_an_ancestor_generate_block_without_the_item() {
    let source = r#"
        module Reader(output int y); assign y = g.P; endmodule
        module Middle(output int y);
            if (1) begin : g end
            Reader r(y);
        endmodule
        module Top;
            if (1) begin : g localparam int P = 7; end
            wire [31:0] y;
            Middle m(y);
            initial #1 $display("ancestor %0d",y);
        endmodule
    "#;
    assert_eq!(displayed(source), ["ancestor 7"]);
}

#[test]
fn local_interface_scopes_block_upward_fallback_even_when_empty() {
    for body in ["", "logic other;"] {
        let source = format!(
            r#"
            interface Bus; logic v; endinterface
            interface Empty; {body} endinterface
            module Child(output wire q);
                Empty ancestor_bus();
                assign q = ancestor_bus.v;
            endmodule
            module Top(input logic d, output wire q);
                Bus ancestor_bus();
                assign ancestor_bus.v = d;
                Child child(q);
            endmodule
        "#
        );
        let error = build_error(&source);
        assert!(
            error.contains("unresolved hierarchical reference `ancestor_bus.v`"),
            "{error}"
        );
    }
    let source = r#"
        interface Bus; logic v; endinterface
        interface Empty; endinterface
        module Child(output wire q);
            Empty ancestor_bus[2]();
            assign q = ancestor_bus[0].v;
        endmodule
        module Top(input logic d, output wire q);
            Bus ancestor_bus[2]();
            assign ancestor_bus[0].v = d;
            Child child(q);
        endmodule
    "#;
    let error = build_error(source);
    assert!(
        error.contains("unresolved hierarchical reference `ancestor_bus[0].v`"),
        "{error}"
    );
}

// Each instance declares its own enumeration (IEEE 1800-2023 6.22).
// An assignment from another instance's enumeration requires a cast
// (6.19.3), even when both are instances of the same specialization.
#[test]
fn enum_assignments_distinguish_instances_of_one_module() {
    for assignment in [
        "b.v = a.v;",
        "b.v = a.Y;",
        "b.i = a.i;",
        "b.p.e = a.v;",
        "u[0].v = u[1].v;",
        "u[1].v = $root.Top.u[0].Y;",
    ] {
        let source = format!(
            r#"
            module Leaf;
                typedef enum logic [1:0] {{X, Y, Z}} e_t;
                e_t v;
                enum integer {{ A }} i;
                struct packed {{ e_t e; }} p;
            endmodule
            module Top;
                Leaf a(), b(), u[1:0]();
                initial {assignment}
            endmodule
            "#
        );
        let error = build_error(&source);
        assert!(
            error.contains("distinct enum types") && error.contains("is not assignment compatible"),
            "{assignment}: {error}"
        );
    }
}

// A packed structure remains assignment compatible as a whole (6.22.3).
#[test]
fn enum_assignments_keep_same_instance_and_packed_structure_values() {
    let source = r#"
        `timescale 1ns/1ns
        module Leaf(input logic set);
            typedef enum logic [1:0] {X, Y, Z} e_t;
            typedef struct packed { logic [3:0] a; e_t e; } p_t;
            e_t v;
            p_t p;
            initial begin
                #1;
                if (set) begin
                    v = Y;
                    p = '{a: 4'd5, e: Z};
                end
            end
        endmodule
        module Top;
            Leaf a(1'b1);
            Leaf b(1'b0);
            initial begin
                #2;
                b.v = $root.Top.b.Y;
                b.p = a.p;
                #1;
                $display("v=%0d p.a=%0d p.e=%0d", b.v, b.p.a, b.p.e);
            end
        endmodule
    "#;
    assert_eq!(displayed(source), ["v=1 p.a=5 p.e=2"]);
}

#[test]
fn hierarchical_signatures_use_the_callee_instance_enumeration() {
    let source = r#"
        module Leaf;
            typedef enum { A, B } e_t;
            e_t v;
            function automatic e_t echo(input e_t arg); return arg; endfunction
        endmodule
        module Top;
            Leaf a(), b();
            initial begin
                a.v = a.echo(a.B);
                $display("%0d", a.v);
            end
        endmodule
    "#;
    assert_eq!(displayed(source), ["1"]);
    let error = build_error(&source.replace("a.v =", "b.v ="));
    assert!(error.contains("is not assignment compatible"), "{error}");
}

#[test]
fn upward_enumerators_can_return_through_different_parent_specializations() {
    let source = r#"
        module Leaf;
            enum { A, B } v;
            initial begin
                v = u.B;
                $display("%0d", v);
            end
        endmodule
        module Parent #(parameter int P = 0);
            Leaf u();
        endmodule
        module Top;
            Parent #(.P(1)) a();
            Parent #(.P(2)) b();
        endmodule
    "#;
    assert_eq!(displayed(source), ["1", "1"]);
    let error = build_error(&source.replace("Leaf u();", "Leaf u(), other();"));
    assert!(error.contains("is not assignment compatible"), "{error}");
}

#[test]
fn hierarchical_type_arguments_keep_the_declaring_instance() {
    let source = r#"
        module Leaf #(parameter type T = bit);
            T v;
        endmodule
        module Parent;
            typedef enum { A, B } E;
            Leaf #(.T(E)) u();
        endmodule
        module Top;
            Parent a(), b();
            initial begin
                a.u.v = a.B;
                $display("%0d", a.u.v);
            end
        endmodule
    "#;
    assert_eq!(displayed(source), ["1"]);
    let error = build_error(&source.replace("a.u.v =", "b.u.v ="));
    assert!(error.contains("is not assignment compatible"), "{error}");
}

#[test]
fn sibling_instances_share_the_parent_enumeration_through_root_names() {
    let source = r#"
        module Child #(parameter type T = bit);
            T v;
            initial begin
                v = $root.Top.p.B;
                $display("%0d", v);
            end
        endmodule
        module Parent;
            typedef enum { A, B } E;
            Child #(.T(E)) x(), y();
        endmodule
        module Top;
            Parent p();
        endmodule
    "#;
    assert_eq!(displayed(source), ["1", "1"]);
    let error = build_error(&source.replace("Parent p();", "Parent p(), q();"));
    assert!(error.contains("is not assignment compatible"), "{error}");
}

#[test]
fn recursive_module_type_arguments_keep_the_outer_enumeration() {
    let source = r#"
        module M #(parameter bit LEAF = 0, parameter type T = bit);
            typedef enum { A, B } E;
            T v;
            if (!LEAF) begin : g
                M #(.LEAF(1), .T(E)) u();
            end
        endmodule
        module Top;
            M p();
            initial begin
                p.g.u.v = p.B;
                $display("%0d", p.g.u.v);
            end
        endmodule
    "#;
    assert_eq!(displayed(source), ["1"]);
    let error = build_error(&source.replace("= p.B;", "= p.g.u.B;"));
    assert!(error.contains("is not assignment compatible"), "{error}");
}

#[test]
fn hierarchical_unpacked_struct_elements_keep_the_instance_enumeration() {
    let source = r#"
        `timescale 1ns/1ns
        module Leaf;
            typedef enum { A, B } E;
            typedef struct { E e; } S;
            S q[$];
            E v;
            initial q.push_back('{e:B});
        endmodule
        module Top;
            Leaf u(), other();
            initial begin
                #1 u.v = u.q[0].e;
                $display("%0d", u.v);
            end
        endmodule
    "#;
    assert_eq!(displayed(source), ["1"]);
    let error = build_error(&source.replace("u.v =", "other.v ="));
    assert!(error.contains("is not assignment compatible"), "{error}");
}

#[test]
fn hierarchical_packed_enum_fields_keep_the_declaring_width() {
    let source = r#"
        module Leaf #(parameter W = 3);
            typedef enum logic [W-1:0] { A, B = 5 } E;
            struct packed { E e; } p;
            E v;
        endmodule
        module Top;
            localparam W = 1;
            Leaf u();
            initial begin
                u.p.e = u.B;
                u.v = u.p.e;
                $display("%0d %0d", $bits(u.p.e), u.v);
            end
        endmodule
    "#;
    assert_eq!(displayed(source), ["3 5"]);
    assert_eq!(displayed(&source.replace("localparam W = 1;", "")), ["3 5"]);
}

#[test]
fn hierarchical_queue_elements_keep_the_instance_enumeration() {
    let source = r#"
        `timescale 1ns/1ns
        module Leaf;
            typedef enum { A, B } E;
            E v, q[$];
            initial q.push_back(B);
        endmodule
        module Top;
            Leaf a(), b();
            initial begin
                #1 a.v = a.q[0];
                $display("%0d", a.v);
            end
        endmodule
    "#;
    assert_eq!(displayed(source), ["1"]);
    let error = build_error(&source.replace("a.v =", "b.v ="));
    assert!(error.contains("is not assignment compatible"), "{error}");
}

#[test]
fn hierarchical_enums_keep_shared_declarations_and_instance_aliases() {
    let source = r#"
        package P; typedef enum { Off, On } flag_t; endpackage
        typedef enum { First, Second } index_t;
        module Child;
            P::flag_t flag;
            index_t idx;
            enum { A, B } x, y;
        endmodule
        module Top;
            Child u[1:0]();
            initial begin
                u[0].flag = P::On;
                u[1].flag = u[0].flag;
                u[0].idx = Second;
                u[1].idx = u[0].idx;
                u[1].x = Top.u[1].B;
                u[1].y = $root.Top.u[1].x;
                $display("%0d %0d %0d", u[1].flag, u[1].idx, u[1].y);
            end
        endmodule
    "#;
    assert_eq!(displayed(source), ["1 1 1"]);
}

#[test]
fn static_variables_of_subroutines_are_named_through_their_subroutines() {
    // `f.v` names the static variable `v` of subroutine `f` (IEEE 1800-2023
    // 23.6, 6.21): of a method of the class or a base, also when only the
    // method writes it, per specialization, and of a function or task of the
    // module; it is read and written through the name (uvm-1.2's
    // `visit.compiled_regex`).
    let source = "package p;
    class Base;
        virtual function void visit(int n);
            static int count;
            static int last;
            static chandle h;
            count += n;
            last = n;
            if (h == null) h = null;
        endfunction
        function int peek(); return visit.count * 100 + visit.last + (visit.h == null); endfunction
    endclass
    class Derived extends Base;
        function void reset(); visit.count = 0; endfunction
    endclass
    class G #(int W = 1);
        function int bump(); static int k; k += W; return k; endfunction
        function int seen(); return bump.k; endfunction
    endclass
    endpackage
    module Top;
        import p::*;
        typedef G#(1) g1_t;
        typedef G#(10) g10_t;
        function automatic int tally(); static int calls; calls++; return calls; endfunction
        task automatic tick(); static int n; n++; endtask
        initial begin
            Derived d = new;
            g1_t a = new;
            g10_t b = new;
            d.visit(2);
            d.visit(3);
            $display(\"%0d\", d.peek());
            d.reset();
            d.visit(7);
            $display(\"%0d\", d.peek());
            void'(a.bump());
            void'(a.bump());
            void'(b.bump());
            $display(\"%0d %0d\", a.seen(), b.seen());
            void'(tally());
            tick();
            tally.calls = 10;
            $display(\"%0d %0d %0d\", tally(), tally.calls, tick.n);
        end
    endmodule";
    assert_eq!(displayed(source), ["504", "708", "2 10", "11 11 1"]);
}

#[test]
fn automatic_variables_of_subroutines_have_no_hierarchical_names() {
    // An automatic variable is no object a hierarchical name reaches
    // (IEEE 1800-2023 6.21).
    let source = "class V;
        function void visit(); int count; count++; endfunction
        function int peek(); return visit.count; endfunction
    endclass
    module Top; initial begin V v = new; $display(\"%0d\", v.peek()); end endmodule";
    let Err(error) =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("auto.sv"))], "Top")
            .build_cranelift()
    else {
        panic!("an automatic variable was named hierarchically");
    };
    assert!(error.to_string().contains("visit.count"), "{error}");
}

#[test]
fn static_variable_references_resolve_where_they_are_written() {
    // `f.v` names the static `v` of the `f` visible at the reference (IEEE
    // 1800-2023 23.6): a module's own function, not another module's; a
    // method of the class before a function of the module (8.5); a
    // protected method of a base (8.18). `v` has the type `f` declares it
    // with, a local typedef included, and its initial value before `f` is
    // ever called (6.21); a formal of a static function is a static
    // variable of it too (13.3.1).
    for (body, expected) in [
        (
            "module M1; function int f(); static int v = 7; v++; return v; endfunction
                initial void'(f()); endmodule
             module Top; M1 m1();
                function int f(); static int v = 100; return v; endfunction
                initial #1 $display(\"%0d\", f.v); endmodule",
            "100",
        ),
        (
            "module Top;
                function int f(); static int v = 1; return v; endfunction
                class C;
                    function int f(); static int v = 2; return v; endfunction
                    function int g(); return f.v; endfunction
                endclass
                initial begin C c = new; $display(\"%0d %0d\", c.g(), f.v); end
             endmodule",
            "2 1",
        ),
        (
            "class B; protected function int h(); static int w = 4; return w; endfunction endclass
             class D extends B; function int g(); return h.w; endfunction endclass
             module Top; initial begin D d = new; $display(\"%0d\", d.g()); end endmodule",
            "4",
        ),
        (
            "module Top;
                function int f(); typedef bit [11:0] w_t; static w_t v; return v; endfunction
                initial begin f.v = 13'h1fff; $display(\"%h %0d\", f.v, $bits(f.v)); end
             endmodule",
            "fff 12",
        ),
        (
            "module Top; function int f(int arg); return arg; endfunction
                initial begin void'(f(5)); $display(\"%0d\", f.arg); end endmodule",
            "5",
        ),
    ] {
        assert_eq!(displayed(body), [expected], "{body}");
    }
    // Rejected: a function of another module, an automatic variable by the
    // unit's default lifetime (6.21), a local method of a base (8.18).
    for body in [
        "module M1; function int f(); static int v = 7; return v; endfunction endmodule
         module Top; M1 m1(); initial $display(\"%0d\", f.v); endmodule",
        "module automatic Top; function int f(); int v = 1; return v; endfunction
            initial $display(\"%0d\", f.v); endmodule",
        "class B; local function int f(); static int v = 3; return v; endfunction endclass
         class D extends B; function int g(); return f.v; endfunction endclass
         module Top; initial begin D d = new; $display(\"%0d\", d.g()); end endmodule",
    ] {
        let Err(error) =
            celox::Simulation::from_sv_sources(vec![(body, Path::new("refs.sv"))], "Top")
                .build_cranelift()
        else {
            panic!("accepted: {body}");
        };
        assert!(error.to_string().contains("f.v"), "{body}: {error}");
    }
}

/// A name the body of an interface does not declare denotes an object
/// relative to where the instance is (IEEE 1800-2023 23.8). A module that
/// receives the instance through an interface port, or an interface whose
/// body instantiates it, is not that scope; the name is rejected there.
#[test]
fn outward_names_of_interfaces_through_ports_and_nested_instances_are_unsupported() {
    let interfaces = "interface Ctl; logic clk; endinterface
        interface Counter; int n = 0; always @(posedge CONTROL.clk) n++; endinterface";
    for (design, expected) in [
        (
            "module User(Counter p); endmodule
             module Top; Ctl CONTROL(); Counter c(); User u(c); endmodule",
            "hierarchical name `CONTROL.clk` in the body of an interface that interface port `p` connects",
        ),
        (
            "interface Outer; Counter inner(); endinterface
             module Top; Ctl CONTROL(); Outer o(); endmodule",
            "hierarchical name `CONTROL.clk` in the body of an interface instance nested in interface instance `o`",
        ),
    ] {
        let source = format!("{interfaces}\n{design}");
        let error =
            match Simulator::from_sv_sources(vec![(source.as_str(), Path::new("up.sv"))], "Top")
                .build_interpreter()
            {
                Ok(_) => panic!("{design}: an outward name of this body is unsupported"),
                Err(error) => crate::unwrap_diagnostic_lines(&error.to_string()),
            };
        assert!(error.contains(expected), "{design}: {error}");
    }
}

/// A task called through a virtual interface reads and writes, in each
/// instance, the object its name denotes from that instance's parent (IEEE
/// 1800-2023 23.8, 25.9). One subroutine serves every instance, so those
/// objects must have one type; instances whose objects differ are rejected.
#[test]
fn outward_names_of_virtual_interface_calls_need_one_type() {
    let source = "interface Drv; task put(logic [7:0] v); CONTROL.data = v; endtask endinterface
        interface C8; logic [7:0] data; endinterface
        interface C16; logic [15:0] data; endinterface
        package cfg; virtual Drv vs[2]; endpackage
        module A; C8 CONTROL(); Drv d(); initial cfg::vs[0] = d; endmodule
        module B; C16 CONTROL(); Drv d(); initial cfg::vs[1] = d; endmodule
        module Top; A a(); B b(); initial cfg::vs[0].put(8'h11); endmodule";
    let error = match Simulator::from_sv_sources(vec![(source, Path::new("up.sv"))], "Top")
        .build_interpreter()
    {
        Ok(_) => panic!("objects of different types must be rejected"),
        Err(error) => error.to_string(),
    };
    let error = error
        .split_whitespace()
        .filter(|word| *word != "│")
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        error.contains("which denotes objects of different types in different instances"),
        "{error}"
    );
}

// A hierarchical name may select a member of an element of an array of
// packed structures of another instance, as `ctrl.kv_read[0].read_entry`
// (IEEE 1800-2023 7.4.5, 23.6): from above and below, inside the index of
// another hierarchical name, by a genvar, of an unpacked array, and as the
// target of a write. The values are those Verilator 5.054 prints.
#[test]
fn members_of_elements_of_arrays_of_other_instances() {
    let source = r#"
        `timescale 1ns/1ns
        typedef struct packed { logic [4:0] read_entry; logic [3:0] read_offset; } kv_read_t;
        typedef struct packed { logic [3:0] last; logic [3:0] first; } ctrl_t;
        module Ctrl(output kv_read_t [2:0] kv_read);
            assign kv_read[0] = {5'd7, 4'd1};
            assign kv_read[1] = {5'd2, 4'd2};
            assign kv_read[2] = {5'd3, 4'd5};
        endmodule
        module Vault;
            ctrl_t [7:0] key_ctrl;
            kv_read_t u_arr [3];
            kv_read_t [1:0][1:0] two;
            initial begin
                for (int i = 0; i < 8; i++) key_ctrl[i] = {4'(i + 8), 4'(i)};
                u_arr[0] = {5'd11, 4'd3};
                u_arr[1] = {5'd12, 4'd4};
                u_arr[2] = '0;
                two = '0;
            end
        endmodule
        module Dut;
            Ctrl c();
            Vault v();
        endmodule
        module Checker;
            initial #3 $display("up %0d", Top.d.c.kv_read[2].read_offset);
        endmodule
        module Top;
            Dut d();
            Checker chk();
            for (genvar g = 0; g < 3; g++) begin : gen
                initial #1 $display("gen%0d %0d", g, d.c.kv_read[g].read_entry);
            end
            initial begin
                #1 $display("nested %0d", Top.d.v.key_ctrl[Top.d.c.kv_read[1].read_entry].last);
                $display("element %0d", d.c.kv_read[0].read_entry);
                $display("unpacked %0d %0d", Top.d.v.u_arr[1].read_entry, d.v.u_arr[0].read_offset);
                d.v.u_arr[2].read_entry = 5'd21;
                Top.d.v.two[1][0].read_offset = 4'd9;
                #1 $display("written %0d %0d %0d", d.v.u_arr[2].read_entry,
                    Top.d.v.two[1][0].read_offset, Top.d.v.two[0][1].read_offset);
                #2 $finish;
            end
        endmodule
    "#;
    for four_state in [false, true] {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(source, Path::new("hier.sv"))], "Top")
                .four_state(four_state)
                .build()
                .unwrap();
        sim.run_until(10).unwrap();
        let mut lines: Vec<_> = sim
            .drain_runtime_events()
            .into_iter()
            .filter_map(|event| match event {
                celox::RuntimeEvent::Display { message } => {
                    Some(String::from_utf8(message).unwrap())
                }
                _ => None,
            })
            .collect();
        // The generate blocks print at the same time as the initial block.
        lines.sort();
        assert_eq!(
            lines,
            [
                "element 7",
                "gen0 7",
                "gen1 2",
                "gen2 3",
                "nested 10",
                "unpacked 12 3",
                "up 5",
                "written 21 9 0",
            ],
            "four_state={four_state}"
        );
    }
}

// Each instance supplies the named constants of its own enumerations
// (IEEE 1800-2023 6.19, 23.6), even in the absence of a variable of the type.
#[test]
fn enumeration_members_of_other_instances() {
    let source = r#"
        `timescale 1ns/1ns
        module Child #(parameter int W = 3);
            typedef enum logic [2:0] { Idle, Run } state_t;
            state_t state = Idle;
            typedef enum logic [W-1:0] { Last = '1 } code_t;
            enum logic [2:0] { First = 3'd4, Next } index;
        endmodule
        module Top;
            Child u();
            Child #(.W(5)) v();
            logic clk = 0;
            int failures = 0;
            a_idle: assert property (@(posedge clk) u.state == u.Idle) else failures++;
            initial begin
                #1 clk = 1;
                #1 $display("%0d %0d %0d %0d %0d", failures, u.Run, u.Next, u.Last, v.Last);
            end
        endmodule
    "#;
    assert_eq!(displayed(source), ["0 1 5 7 31"]);
}

#[test]
fn a_variable_of_a_package_enum_does_not_declare_its_enumerators() {
    let error = build_error(
        r#"
        package p;
            typedef enum { Idle, Run } state_t;
        endpackage
        module Child;
            p::state_t state;
        endmodule
        module Top;
            Child u();
            initial $display("%0d", u.Idle);
        endmodule
    "#,
    );
    assert!(
        error.contains("unresolved hierarchical reference `u.Idle`"),
        "{error}"
    );
}

// A hierarchical name of a parameter or local parameter of another
// instance reads its value in that instance (IEEE 1800-2023 23.6): of each
// specialization, typed or not, signed, inside a select index and an
// assertion, and from below. The values are those Verilator 5.054 prints.
#[test]
fn parameters_of_other_instances() {
    let source = r#"
        `timescale 1ns/1ns
        module Core #(parameter int W = 8, parameter logic [3:0] K = 4'hA, parameter S = -3);
            localparam N = W / 2;
            localparam logic [15:0] WIDE = 16'hBEEF;
            logic [N-1:0][7:0] regs;
            initial for (int i = 0; i < N; i++) regs[i] = 8'(i * 16 + 1);
        endmodule
        module Low;
            initial #2 $display("up %0d %0d", Top.c1.N, Top.c2.N);
        endmodule
        module Top;
            logic clk = 0;
            Core #(.W(8)) c1();
            Core #(.W(12), .K(4'h3)) c2();
            Low l();
            always #1 clk = ~clk;
            int dword = 1;
            int failures = 0;
            initial begin
                #1;
                $display("params %0d %0d %0d %0d %h", c1.W, c1.N, c2.N, c2.K, c1.WIDE);
                $display("signed %0d %0d", c1.S, c1.S + 1);
                $display("index %0d %0d", c1.regs[(c1.N - 1) - dword], Top.c2.regs[c2.N - 1]);
                $display("width %0d", $bits(c1.K + 1'b0));
                #4 $display("failures %0d", failures);
                $finish;
            end
            a_n: assert property (@(posedge clk) c2.N == 5) else failures++;
        endmodule
    "#;
    for four_state in [false, true] {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(source, Path::new("hier.sv"))], "Top")
                .four_state(four_state)
                .build()
                .unwrap();
        sim.run_until(10).unwrap();
        let lines: Vec<_> = sim
            .drain_runtime_events()
            .into_iter()
            .filter_map(|event| match event {
                celox::RuntimeEvent::Display { message } => {
                    Some(String::from_utf8(message).unwrap())
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            lines,
            [
                "params 8 4 6 3 beef",
                "signed -3 -2",
                "index 33 81",
                "width 4",
                "up 4 6",
                "failures 2",
            ],
            "four_state={four_state}"
        );
    }
}

// A parameter wider than 128 bits, such as the 384-bit prime of Caliptra's
// HMAC DRBG, reads its value of each specialization too (IEEE 1800-2023
// 23.6), with the values Verilator 5.054 prints.
#[test]
fn wide_parameters_of_other_instances() {
    let source = r#"
        `timescale 1ns/1ns
        module Drbg #(parameter [383:0] PRIME = 384'hFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFC7634D81F4372DDF581A0DB248B0A77AECEC196ACCC52973,
                      parameter [191:0] SMALL = 192'h1,
                      // Of the parameter's signedness, not of its literal's.
                      parameter logic signed [255:0] NEG = 256'hFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF,
                      parameter logic [199:0] POS = 200'sh1);
            logic [383:0] drbg = 384'h5;
        endmodule
        module Wrap;
            localparam [383:0] ORDER = 384'hABCD;
            Drbg #(.PRIME(ORDER)) d();
            Drbg e();
        endmodule
        module Top;
            Wrap w();
            initial begin
                #1 $display("%h", w.d.PRIME);
                $display("%h", w.e.PRIME);
                $display("%0d %0d", w.d.drbg < w.d.PRIME, w.e.drbg < w.e.PRIME);
                $display("%h", w.e.SMALL + 1);
                $display("%0d %0d %0d", w.e.NEG < 0, w.e.NEG + 1 == 0, w.e.POS > 0);
            end
        endmodule
    "#;
    assert_eq!(
        displayed(source),
        [
            format!("{}abcd", "0".repeat(92)),
            "ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf581a0db248b0a77aecec196accc52973"
                .to_string(),
            "1 1".to_string(),
            format!("{}2", "0".repeat(47)),
            "1 1 1".to_string(),
        ]
    );
}

#[test]
fn interface_parameters_do_not_expose_synthesized_names() {
    for path in ["Top.left.inner$N", "Top.genblk1.bus.N"] {
        let source = format!(
            r#"
            interface Inner #(parameter int N = 11); endinterface
            interface Outer; Inner inner(); endinterface
            module Reader(output wire [31:0] q);
                assign q = {path};
            endmodule
            module Top(output wire [31:0] q);
                Outer left();
                if (1) begin Inner bus(); end
                Reader r(q);
            endmodule
        "#
        );
        let error = build_error(&source);
        assert!(
            error.contains(&format!("unresolved hierarchical reference `{path}`")),
            "{error}"
        );
    }
}

// A hierarchical name of a parameter is no constant expression (IEEE
// 1800-2023 11.2.1, A.8.4), so a declaration's range cannot use one.
#[test]
fn parameters_of_other_instances_are_no_constant_expressions() {
    let error = build_error(
        r#"
        module Core #(parameter int W = 8); endmodule
        module Top;
            Core c1();
            logic [c1.W-1:0] v;
            initial $display("%0d", $bits(v));
        endmodule
    "#,
    );
    assert!(error.contains("c1.W"), "{error}");
}

#[test]
fn hierarchical_real_parameters_keep_ieee_payloads_and_types() {
    let source = r#"
        module Child;
            localparam real Infinity = $bitstoreal(64'h7ff0000000000000);
            if (1) begin : g
                localparam real Nan = $bitstoreal(64'h7ff8000000001234);
                localparam shortreal Half = 0.5;
            end
        endmodule
        module Top(output bit passed);
            Child c();
            assign passed = $realtobits(c.Infinity) == 64'h7ff0000000000000
                         && $realtobits(c.g.Nan) == 64'h7ff8000000001234
                         && type(c.Infinity) == type(real) && type(c.g.Half) == type(shortreal);
        endmodule
    "#;
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("real.sv"))], "Top")
        .build_interpreter()
        .unwrap();
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("passed")), 1u32.into());

    let error = build_error(
        "module Child; parameter real P=1.0; endmodule
        module Top(output logic y); Child c(); assign y=c.P[0]; endmodule",
    );
    assert!(error.contains("select of a real parameter"), "{error}");
}

#[test]
fn packed_parameter_selects_preserve_the_element_type_of_the_declaration() {
    let source = r#"
        module Child;
            typedef logic signed [3:0] nibble;
            localparam nibble [1:0] Words = 8'ha7;
            if (1) begin : g
                localparam bit [7:4] B = 4'hf;
                localparam logic [7:4] L = 4'hf;
            end
        endmodule
        module Top;
            Child c();
            initial $display("%0d %0d %b %b", c.Words[1], c.Words[0], c.g.B[8], c.g.L[8]);
        endmodule
    "#;
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("layout.sv"))], "Top")
        .four_state(true)
        .build()
        .unwrap();
    sim.run_until(0).unwrap();
    let messages: Vec<_> = sim
        .drain_runtime_events()
        .into_iter()
        .filter_map(|event| match event {
            celox::RuntimeEvent::Display { message } => Some(String::from_utf8(message).unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(messages, ["-6 7 0 x"]);
}

#[test]
fn hierarchical_parameter_runtime_selects_preserve_coordinates_and_state() {
    let source = r#"
`timescale 1fs/1fs
module Child;
    parameter logic [7:0] P = 8'ha5;
    if (1) begin : g
        localparam bit [7:4] B = 4'b1010;
        localparam logic [7:4] L = 4'b1010;
        localparam bit [4:7] A = 4'b1010;
    end
endmodule
module Top;
    Child c();
    logic signed [63:0] i;
    initial begin
        i = 6;
        #1 $display("%b %b %b %b %b", c.P[i+:2], c.g.A[i-:2], c.g.B[i], c.g.L[i], c.g.B[i+:2]);
        i = 64'h1_0000_0006;
        #1 $display("%b %b %b %b %b", c.P[i+:2], c.g.A[i-:2], c.g.B[i], c.g.L[i], c.g.B[i+:2]);
        i = 'x;
        #1 $display("%b %b %b %b %b", c.P[i+:2], c.g.A[i-:2], c.g.B[i], c.g.L[i], c.g.B[i+:2]);
    end
endmodule
    "#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("indices.sv"))], "Top")
            .four_state(true)
            .build()
            .unwrap();
    sim.run_until(3).unwrap();
    let messages: Vec<_> = sim
        .drain_runtime_events()
        .into_iter()
        .filter_map(|event| match event {
            celox::RuntimeEvent::Display { message } => Some(String::from_utf8(message).unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(messages, ["10 01 0 0 10", "xx xx 0 x xx", "xx xx 0 x xx"]);
}

// Hierarchical names indexed by a genvar of a loop generate construct, into
// an interface instance array, read and written, resolve to each element
// (IEEE 1800-2023 23.6, 27.4). The values are those Verilator 5.054 prints.
#[test]
fn genvar_indexed_names_of_instance_arrays() {
    let source = r#"`timescale 1ns/1ns
interface bus_if;
  logic [7:0] addr;
  logic [7:0] data;
endinterface
module leaf #(parameter int K = 0);
  logic [7:0] v;
  initial v = 8'(K * 3);
endmodule
module Dut;
  bus_if bus[0:3]();
  leaf #(.K(1)) u0();
  leaf #(.K(2)) u1();
  for (genvar i = 0; i < 4; i++) begin : g
    assign bus[i].addr = 8'(i + 10);
  end
endmodule
module Top;
  Dut d();
  for (genvar i = 0; i < 4; i++) begin : chk
    initial begin
      #1 d.bus[i].data = d.bus[i].addr + 8'(i);
      #1 $display("bus%0d %0d %0d", i, d.bus[i].addr, d.bus[i].data);
    end
  end
  initial #3 $display("leaf %0d %0d", d.u0.v, d.u1.v);
endmodule
"#;
    for four_state in [false, true] {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(source, Path::new("hier.sv"))], "Top")
                .four_state(four_state)
                .build()
                .unwrap();
        sim.run_until(10).unwrap();
        let mut lines: Vec<_> = sim
            .drain_runtime_events()
            .into_iter()
            .filter_map(|event| match event {
                celox::RuntimeEvent::Display { message } => {
                    Some(String::from_utf8(message).unwrap())
                }
                _ => None,
            })
            .collect();
        lines.sort();
        assert_eq!(
            lines,
            [
                "bus0 10 10",
                "bus1 11 12",
                "bus2 12 14",
                "bus3 13 16",
                "leaf 3 6"
            ],
            "four_state={four_state}"
        );
    }
}
