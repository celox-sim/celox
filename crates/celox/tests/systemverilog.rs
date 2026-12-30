use std::path::Path;

use celox::Simulator;
use num_bigint::BigUint;

// Each entry is a test written against the Celox API with `@setup` and
// `@build`; it runs on every backend. scripts/run-vtest.py runs the suite
// cases. Tests that inspect scheduling may request the expected presence
// of compiled slots. A tiered run can promote at any scheduler safe point.
macro_rules! sv_backends {
    ($(
        $(#[$attr:meta])*
        fn $name:ident($sim:ident $(, $compiled:ident)?) {
            @setup { $($setup:tt)* }
            @build $builder:expr;
            $($body:tt)*
        }
    )*) => {$(
        mod $name {
            use super::*;

            #[test]
            $(#[$attr])*
            #[allow(unused_mut, unused_variables)]
            fn interpreter() {
                $($setup)*
                let mut $sim = { $builder }.build_interpreter().unwrap();
                $(let $compiled = Some(false);)?
                $($body)*
            }

            #[test]
            $(#[$attr])*
            #[allow(unused_mut, unused_variables)]
            fn tiered() {
                $($setup)*
                let mut $sim = { $builder }.build_tiered().unwrap();
                $(let $compiled = None;)?
                $($body)*
            }

            #[test]
            $(#[$attr])*
            #[allow(unused_mut, unused_variables)]
            fn native() {
                $($setup)*
                let mut $sim = { $builder }.build_native().unwrap();
                $(let $compiled = Some(true);)?
                $($body)*
            }

            #[test]
            $(#[$attr])*
            #[allow(unused_mut, unused_variables)]
            fn cranelift() {
                $($setup)*
                let mut $sim = { $builder }.build_cranelift().unwrap();
                $(let $compiled = Some(true);)?
                $($body)*
            }

            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            #[test]
            $(#[$attr])*
            #[allow(unused_mut, unused_variables)]
            fn native_parallel() {
                $($setup)*
                let mut $sim = { $builder }
                    .threads(4)
                    .parallel_partition(celox::ParallelPartition::Always)
                    .build_native()
                    .unwrap();
                $(let $compiled = Some(true);)?
                $($body)*
            }

            #[test]
            $(#[$attr])*
            #[allow(unused_mut, unused_variables)]
            fn wasm() {
                $($setup)*
                let mut $sim = { $builder }.build_wasm().unwrap();
                $(let $compiled = Some(true);)?
                $($body)*
            }
        }
    )*};
}

/// Unwrap `miette` graphical continuation lines (`  │ ...`) so substring
/// assertions on diagnostic messages stay insensitive to the 120-column wrap
/// boundary, including hyphenated words broken after `-`.
pub(crate) fn unwrap_diagnostic_lines(rendered: &str) -> String {
    let mut out = String::with_capacity(rendered.len());
    for line in rendered.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("│ ") {
            if !(out.ends_with('-') && !out.ends_with(" -")) {
                out.push(' ');
            }
            out.push_str(rest);
        } else {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(line);
        }
    }
    out
}

#[path = "frontends/systemverilog/always_comb.rs"]
mod always_comb;
#[path = "frontends/systemverilog/array_locators.rs"]
mod array_locators;
#[path = "frontends/systemverilog/array_parameters.rs"]
mod array_parameters;
#[path = "frontends/systemverilog/assertion_control.rs"]
mod assertion_control;
#[path = "frontends/systemverilog/binary_file_io.rs"]
mod binary_file_io;
#[path = "frontends/systemverilog/binds.rs"]
mod binds;
#[path = "frontends/systemverilog/class.rs"]
mod class;
#[path = "frontends/systemverilog/corpus.rs"]
mod corpus;
#[path = "frontends/systemverilog/covergroup.rs"]
mod covergroup;
#[path = "frontends/systemverilog/file_core.rs"]
mod file_core;
#[path = "frontends/systemverilog/file_io.rs"]
mod file_io;
#[path = "frontends/systemverilog/file_lines.rs"]
mod file_lines;
#[path = "frontends/systemverilog/final.rs"]
mod final_procedures;
#[path = "frontends/systemverilog/generate.rs"]
mod generate;
#[path = "frontends/systemverilog/hierarchical_calls.rs"]
mod hierarchical_calls;
#[path = "frontends/systemverilog/hierarchical_references.rs"]
mod hierarchical_references;
#[path = "frontends/systemverilog/hierarchy.rs"]
mod hierarchy;
#[path = "frontends/systemverilog/host_clocks.rs"]
mod host_clocks;
#[path = "frontends/systemverilog/indexed_select.rs"]
mod indexed_select;
#[path = "frontends/systemverilog/interfaces.rs"]
mod interfaces;
#[path = "frontends/systemverilog/latch.rs"]
mod latch;
#[path = "frontends/systemverilog/literals.rs"]
mod literals;
#[path = "frontends/systemverilog/mixed.rs"]
mod mixed;
#[path = "frontends/systemverilog/operators.rs"]
mod operators;
#[path = "frontends/systemverilog/out_of_line_calls.rs"]
mod out_of_line_calls;
#[path = "frontends/systemverilog/packed_structs.rs"]
mod packed_structs;
#[path = "frontends/systemverilog/procedural.rs"]
mod procedural;
#[path = "frontends/systemverilog/procedural_assigns.rs"]
mod procedural_assigns;
#[path = "frontends/systemverilog/procedural_forces.rs"]
mod procedural_forces;
#[path = "frontends/systemverilog/realtime.rs"]
mod realtime;
#[path = "frontends/systemverilog/ref_ports.rs"]
mod ref_ports;
#[path = "frontends/systemverilog/review_regressions.rs"]
mod review_regressions;
#[path = "frontends/systemverilog/scan.rs"]
mod scan;
#[path = "frontends/systemverilog/sdf.rs"]
mod sdf;
#[path = "frontends/systemverilog/specify_inout.rs"]
mod specify_inout;
#[path = "frontends/systemverilog/specify_internal.rs"]
mod specify_internal;
#[path = "frontends/systemverilog/specify_setup.rs"]
mod specify_setup;
#[path = "frontends/systemverilog/specify_vectors.rs"]
mod specify_vectors;
#[path = "frontends/systemverilog/streaming.rs"]
mod streaming;
#[path = "frontends/systemverilog/string.rs"]
mod string;
#[path = "frontends/systemverilog/string_format.rs"]
mod string_format;
#[path = "frontends/systemverilog/synthesizable.rs"]
mod synthesizable;
#[path = "frontends/systemverilog/system_functions.rs"]
mod system_functions;
#[path = "frontends/systemverilog/timing.rs"]
mod timing;
#[path = "frontends/systemverilog/types.rs"]
mod types;

#[test]
fn simulates_systemverilog_always_comb() {
    let source = r#"
        module Top(
            input logic [7:0] a,
            input logic [7:0] b,
            output logic [7:0] y
        );
            always_comb y = a ^ b;
        endmodule
    "#;
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("always_comb.sv"))], "Top")
        .build_cranelift()
        .unwrap();

    let a = sim.signal("a");
    let b = sim.signal("b");
    let y = sim.signal("y");
    sim.modify(|io| {
        io.set(a, 0x55u8);
        io.set(b, 0x0fu8);
    })
    .unwrap();
    assert_eq!(sim.get(y), 0x5au8.into());
}

#[test]
fn simulates_systemverilog_hierarchy() {
    let source = r#"
        module Xor8(input logic [7:0] a, input logic [7:0] b, output logic [7:0] y);
            assign y = a ^ b;
        endmodule

        module Top(input logic [7:0] lhs, input logic [7:0] rhs, output logic [7:0] out);
            Xor8 u_xor(.a(lhs), .b(rhs), .y(out));
        endmodule
    "#;
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("hierarchy.sv"))], "Top")
        .build_cranelift()
        .unwrap();

    let lhs = sim.signal("lhs");
    let rhs = sim.signal("rhs");
    let out = sim.signal("out");
    sim.modify(|io| {
        io.set(lhs, 0xa5u8);
        io.set(rhs, 0x3cu8);
    })
    .unwrap();
    assert_eq!(sim.get(out), 0x99u8.into());
}

#[test]
fn simulates_systemverilog_always_ff() {
    let source = r#"
        module Top(input logic clk, input logic rst_n, input logic d, output logic q);
            always_ff @(posedge clk, negedge rst_n) begin
                if (!rst_n) q <= 1'b0;
                else q <= d;
            end
        endmodule
    "#;
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("ff.sv"))], "Top")
        .build_cranelift()
        .unwrap();

    let clk = sim.event("clk");
    let rst_n = sim.signal("rst_n");
    let d = sim.signal("d");
    let q = sim.signal("q");
    sim.modify(|io| {
        io.set(rst_n, 0u8);
        io.set(d, 1u8);
    })
    .unwrap();
    sim.tick(clk).unwrap();
    assert_eq!(sim.get(q), 0u8.into());

    sim.modify(|io| io.set(rst_n, 1u8)).unwrap();
    sim.tick(clk).unwrap();
    assert_eq!(sim.get(q), 1u8.into());
}

#[test]
fn case_decision_tree_preserves_context_width_unknown_selector_and_impure_default() {
    let source = r#"
        module Top(
            input  logic       clk,
            input  logic [1:0] a,
            input  logic [1:0] b,
            input  logic [1:0] sel,
            output logic [3:0] sum_out,
            output logic [3:0] unk_out,
            output logic [3:0] oob_out,
            output logic [3:0] call_out,
            output logic [7:0] bumps
        );
            function automatic int bump();
                bumps = bumps + 8'd1;
                return 0;
            endfunction

            task automatic t(input int unused = bump(), input logic [3:0] value = 4'd1);
                call_out = value;
            endtask

            always_ff @(posedge clk) begin
                // Context-determined selector `a + b` must widen to the 32-bit
                // unsized labels so 2 + 2 == 4 takes default instead of 0.
                case (a + b)
                    0: sum_out <= 4'd1;
                    1: sum_out <= 4'd2;
                    2: sum_out <= 4'd3;
                    3: sum_out <= 4'd4;
                    default: sum_out <= 4'd9;
                endcase

                // Exact `case` with a literal X in the selector must still take
                // `default` in two-state mode rather than rewriting 1'bx to 0.
                case ({a[0], 1'bx})
                    2'b00: unk_out <= 4'd1;
                    2'b01: unk_out <= 4'd2;
                    2'b10: unk_out <= 4'd3;
                    2'b11: unk_out <= 4'd4;
                    default: unk_out <= 4'd7;
                endcase

                // Exact `case` with an out-of-range constant select on a
                // `logic` vector must preserve bit 2 as X and take `default`.
                case (a[2:1])
                    2'b00: oob_out <= 4'd1;
                    2'b01: oob_out <= 4'd2;
                    2'b10: oob_out <= 4'd3;
                    2'b11: oob_out <= 4'd4;
                    default: oob_out <= 4'd11;
                endcase

                // Erasing a pure explicit unused argument `0` must not collide
                // with an omitted argument whose default calls `bump()`.
                case (sel)
                    2'd0: t(0, 4'd5);
                    2'd1: t(, 4'd5);
                    2'd2: t(1, 4'd5);
                    2'd3: t(2, 4'd5);
                endcase
            end
        endmodule
    "#;
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("case_dt.sv"))], "Top")
        .build_native()
        .unwrap();
    let clk = sim.event("clk");
    let a = sim.signal("a");
    let b = sim.signal("b");
    let sel = sim.signal("sel");
    let sum_out = sim.signal("sum_out");
    let unk_out = sim.signal("unk_out");
    let oob_out = sim.signal("oob_out");
    let call_out = sim.signal("call_out");
    let bumps = sim.signal("bumps");

    sim.modify(|io| {
        io.set(a, 2u8);
        io.set(b, 2u8);
        io.set(sel, 0u8);
    })
    .unwrap();
    sim.tick(clk).unwrap();
    assert_eq!(sim.get(sum_out), 9u8.into());
    assert_eq!(sim.get(unk_out), 7u8.into());
    assert_eq!(sim.get(oob_out), 11u8.into());
    assert_eq!(sim.get(call_out), 5u8.into());
    assert_eq!(sim.get(bumps), 0u8.into());

    sim.modify(|io| io.set(sel, 1u8)).unwrap();
    sim.tick(clk).unwrap();
    assert_eq!(sim.get(call_out), 5u8.into());
    assert_eq!(sim.get(bumps), 1u8.into());

    sim.modify(|io| {
        io.set(a, 1u8);
        io.set(b, 2u8);
        io.set(sel, 2u8);
    })
    .unwrap();
    sim.tick(clk).unwrap();
    assert_eq!(sim.get(sum_out), 4u8.into());
    assert_eq!(sim.get(bumps), 1u8.into());
}

#[path = "frontends/systemverilog/floating_point.rs"]
mod floating_point;

#[path = "frontends/systemverilog/tagged_unions.rs"]
mod tagged_unions;

#[path = "frontends/systemverilog/unions.rs"]
mod unions;

#[path = "frontends/systemverilog/references.rs"]
mod references;

#[path = "frontends/systemverilog/module_class_overrides.rs"]
mod module_class_overrides;

#[path = "frontends/systemverilog/block_imports.rs"]
mod block_imports;
#[path = "frontends/systemverilog/import_positions.rs"]
mod import_positions;

#[path = "frontends/systemverilog/configuration_instances.rs"]
mod configuration_instances;
#[path = "frontends/systemverilog/top_level_modules.rs"]
mod top_level_modules;
#[path = "frontends/systemverilog/virtual_interfaces.rs"]
mod virtual_interfaces;

#[path = "frontends/systemverilog/virtual_interface_calls.rs"]
mod virtual_interface_calls;

#[path = "frontends/systemverilog/wide_container_elements.rs"]
mod wide_container_elements;

#[path = "frontends/systemverilog/container_formals.rs"]
mod container_formals;

#[path = "frontends/systemverilog/events.rs"]
mod events;

#[path = "frontends/systemverilog/clocking.rs"]
mod clocking;

#[path = "frontends/systemverilog/semaphores.rs"]
mod semaphores;

#[path = "frontends/systemverilog/mailboxes.rs"]
mod mailboxes;

#[path = "frontends/systemverilog/containers.rs"]
mod containers;

#[path = "frontends/systemverilog/concurrent_assertions.rs"]
mod concurrent_assertions;
#[path = "frontends/systemverilog/unpacked_structs.rs"]
mod unpacked_structs;

#[path = "frontends/systemverilog/file_errors.rs"]
mod file_errors;

#[path = "frontends/systemverilog/strobe.rs"]
mod strobe;

#[path = "frontends/systemverilog/monitor.rs"]
mod monitor;
