use super::*;

#[test]
fn nested_programs_share_their_enclosing_instances_design_signals() {
    let source = r#"
        module Top;
            bit [7:0] shared;
            wire [7:0] inverse = ~shared;
            initial shared = 'h13;
            program Writer;
                initial begin
                    $display("initial %h", shared);
                    shared <= 'h55;
                    #1;
                end
            endprogram
            program Observer;
                bit [7:0] local_copy;
                final begin
                    local_copy = ~shared;
                    $display("final %h %h %h", shared, inverse, local_copy);
                end
            endprogram
        endmodule
    "#;
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["initial 13", "final 55 aa aa"]
    );
}

sv_backends! {

    fn simulates_veryl_generated_countones_sv(sim) {
        @setup {
    let sv = include_str!("../../../testdata/verilator/Countones.sv");
        }
        @build Simulator::from_sv_sources(vec![(sv, Path::new("Countones.sv"))], "Top");

    let i_data = sim.signal("i_data");
    let o_ones = sim.signal("o_ones");

    for value in [0u64, 1, 0xffff, 0xdead_beef, u64::MAX] {
        sim.modify(|io| io.set(i_data, value)).unwrap();
        assert_eq!(sim.get(o_ones), value.count_ones().into());
    }
    }

    fn simulates_veryl_generated_onehot_sv(sim) {
        @setup {
    let sv = include_str!("../../../testdata/verilator/Onehot.sv");
        }
        @build Simulator::from_sv_sources(vec![(sv, Path::new("Onehot.sv"))], "Top");

    let i_data = sim.signal("i_data");
    let o_onehot = sim.signal("o_onehot");
    let o_zero = sim.signal("o_zero");

    for value in [0u64, 1, 2, 3, 1u64 << 63, (1u64 << 63) | 1] {
        sim.modify(|io| io.set(i_data, value)).unwrap();
        assert_eq!(sim.get(o_onehot), u8::from(value.count_ones() == 1).into());
        assert_eq!(sim.get(o_zero), u8::from(value == 0).into());
    }
    }

    fn simulates_veryl_generated_edge_detector_sv(sim) {
        @setup {
    let sv = include_str!("../../../testdata/verilator/EdgeDetector.sv");
        }
        @build Simulator::from_sv_sources(vec![(sv, Path::new("EdgeDetector.sv"))], "Top");

    let clk = sim.event("clk");
    let rst = sim.signal("rst");
    let i_data = sim.signal("i_data");
    let o_edge = sim.signal("o_edge");
    let o_posedge = sim.signal("o_posedge");
    let o_negedge = sim.signal("o_negedge");

    sim.modify(|io| {
        io.set(rst, 0u8);
        io.set(i_data, 0u32);
    }).unwrap();
    sim.tick(clk).unwrap();

    sim.modify(|io| io.set(rst, 1u8)).unwrap();
    sim.tick(clk).unwrap();

    sim.modify(|io| io.set(i_data, 1u32)).unwrap();
    assert_eq!(sim.get(o_edge), 1u8.into());
    assert_eq!(sim.get(o_posedge), 1u8.into());
    assert_eq!(sim.get(o_negedge), 0u8.into());

    sim.tick(clk).unwrap();
    assert_eq!(sim.get(o_edge), 0u8.into());

    sim.modify(|io| io.set(i_data, 0u32)).unwrap();
    assert_eq!(sim.get(o_edge), 1u8.into());
    assert_eq!(sim.get(o_posedge), 0u8.into());
    assert_eq!(sim.get(o_negedge), 1u8.into());

    sim.tick(clk).unwrap();
    assert_eq!(sim.get(o_edge), 0u8.into());
    }

    fn simulates_veryl_generated_std_counter_sv(sim) {
        @setup {
    let sv = include_str!("../../../testdata/verilator/StdCounter.sv");
        }
        @build Simulator::from_sv_sources(vec![(sv, Path::new("StdCounter.sv"))], "Top");

    let clk = sim.event("clk");
    let rst = sim.signal("rst");
    let i_up = sim.signal("i_up");
    let o_count = sim.signal("o_count");

    sim.modify(|io| {
        io.set(rst, 0u8);
        io.set(i_up, 0u8);
    }).unwrap();
    sim.tick(clk).unwrap();
    assert_eq!(sim.get(o_count), 0u32.into());

    sim.modify(|io| {
        io.set(rst, 1u8);
        io.set(i_up, 1u8);
    }).unwrap();
    sim.tick(clk).unwrap();
    assert_eq!(sim.get(o_count), 1u32.into());

    sim.tick(clk).unwrap();
    assert_eq!(sim.get(o_count), 2u32.into());
    }

    fn simulates_veryl_generated_gray_counter_sv(sim) {
        @setup {
    let sv = include_str!("../../../testdata/verilator/GrayCounter.sv");
        }
        @build Simulator::from_sv_sources(vec![(sv, Path::new("GrayCounter.sv"))], "Top");

    let clk = sim.event("clk");
    let rst = sim.signal("rst");
    let i_up = sim.signal("i_up");
    let o_count = sim.signal("o_count");

    sim.modify(|io| {
        io.set(rst, 0u8);
        io.set(i_up, 0u8);
    }).unwrap();
    sim.tick(clk).unwrap();
    assert_eq!(sim.get(o_count), 0u32.into());

    sim.modify(|io| {
        io.set(rst, 1u8);
        io.set(i_up, 1u8);
    }).unwrap();
    sim.tick(clk).unwrap();
    assert_eq!(sim.get(o_count), 1u32.into());

    sim.tick(clk).unwrap();
    assert_eq!(sim.get(o_count), 3u32.into());
    }

    fn simulates_veryl_generated_lfsr_sv(sim) {
        @setup {
    let sv = include_str!("../../../testdata/verilator/Lfsr.sv");
        }
        @build Simulator::from_sv_sources(vec![(sv, Path::new("Lfsr.sv"))], "Top");

    let clk = sim.event("clk");
    let i_en = sim.signal("i_en");
    let i_set = sim.signal("i_set");
    let i_setval = sim.signal("i_setval");
    let o_val = sim.signal("o_val");

    sim.modify(|io| {
        io.set(i_en, 1u8);
        io.set(i_set, 1u8);
        io.set(i_setval, 1u32);
    }).unwrap();
    sim.tick(clk).unwrap();
    assert_eq!(sim.get(o_val), 1u32.into());

    sim.modify(|io| io.set(i_set, 0u8)).unwrap();
    sim.tick(clk).unwrap();
    assert_eq!(sim.get(o_val), 0x8000_0057u32.into());
    }

}

#[test]
fn simulates_veryl_generated_gray_codec_sv_smoke() {
    let sv = include_str!("../../../testdata/verilator/GrayCodec.sv");
    let mut sim = Simulator::from_sv_sources(vec![(sv, Path::new("GrayCodec.sv"))], "Top")
        .build_native()
        .unwrap();
    let i_bin = sim.signal("i_bin");
    let o_gray = sim.signal("o_gray");
    let o_bin = sim.signal("o_bin");

    sim.modify(|io| io.set(i_bin, 0xdead_beefu32)).unwrap();

    assert_eq!(sim.get(o_gray), 0xb1fb_6198u32.into());
    assert_eq!(sim.get(o_bin), 0xdead_beefu32.into());
}

#[test]
fn builds_veryl_generated_verilator_sv_smoke() {
    for (name, sv) in [
        (
            "Countones.sv",
            include_str!("../../../testdata/verilator/Countones.sv"),
        ),
        (
            "Fifo.sv",
            include_str!("../../../testdata/verilator/Fifo.sv"),
        ),
        (
            "EdgeDetector.sv",
            include_str!("../../../testdata/verilator/EdgeDetector.sv"),
        ),
        (
            "GrayCodec.sv",
            include_str!("../../../testdata/verilator/GrayCodec.sv"),
        ),
        (
            "GrayCounter.sv",
            include_str!("../../../testdata/verilator/GrayCounter.sv"),
        ),
        (
            "Lfsr.sv",
            include_str!("../../../testdata/verilator/Lfsr.sv"),
        ),
        (
            "Onehot.sv",
            include_str!("../../../testdata/verilator/Onehot.sv"),
        ),
        (
            "StdCounter.sv",
            include_str!("../../../testdata/verilator/StdCounter.sv"),
        ),
    ] {
        Simulator::from_sv_sources(vec![(sv, Path::new(name))], "Top")
            .build_native()
            .unwrap_or_else(|err| panic!("failed to build {name}: {err:?}"));
    }
}

fn assert_combinational_loop(source: &str) {
    match Simulator::from_sv_sources(vec![(source, Path::new("loop.sv"))], "Top").build_cranelift()
    {
        Ok(_) => panic!("a genuine combinational loop must be rejected:\n{source}"),
        Err(error) => assert!(
            matches!(
                error.kind(),
                celox::SimulatorErrorKind::SIRParser(
                    celox::ParserError::Scheduler(celox::SchedulerError::CombinationalLoop { .. })
                        | celox::ParserError::SchedulerWithLocation {
                            error: celox::SchedulerError::CombinationalLoop { .. },
                            ..
                        }
                )
            ),
            "expected a combinational loop, got: {error:?}"
        ),
    }
}

// Bit-precise scheduling must still reject feedback through the same bit.
#[test]
fn rejects_feedback_through_the_same_bit_of_one_variable() {
    assert_combinational_loop(
        r#"
        module Top(input logic inp, output logic out);
            logic [1:0] v;
            logic lo;
            assign lo = v[0];
            assign v = {inp, lo};
            assign out = v[0];
        endmodule
    "#,
    );
}

#[test]
fn rejects_feedback_through_the_same_bit_of_child_input() {
    assert_combinational_loop(
        r#"
        module Child(input logic [1:0] a, output logic lo);
            assign lo = a[0];
        endmodule
        module Top(input logic inp, output logic out);
            logic [1:0] v;
            logic lo;
            Child c(.a(v), .lo(lo));
            assign v = {inp, lo};
            assign out = v[1];
        endmodule
    "#,
    );
}

sv_backends! {
    fn literal_parameter_api_preserves_width_sign_and_unknowns(sim) {
        @setup {
            let source = r#"
                module Top #(parameter TEXT="default", parameter NEG=0,
                    parameter logic [57:0] FILL=0, parameter logic [3:0] UNKNOWN=0,
                    parameter logic [64:0] WIDE=0, parameter FINAL=0,
                    parameter logic [57:0] X=0, parameter logic [57:0] Z=0,
                    parameter logic [57:0] COPY=FILL)(output logic matched);
                    assign matched=(TEXT=="XILINX") && ($bits(TEXT)==48)
                        && (NEG==-8) && (NEG<0) && ($bits(NEG)==32)
                        && (FILL==58'h3ffffffffffffff) && (UNKNOWN===4'b10xz)
                        && (WIDE==65'h10000000000000001) && (FINAL==7)
                        && (COPY==58'h3ffffffffffffff)
                        && (X===58'bx) && (Z===58'bz);
                endmodule
            "#;
        }
        @build Simulator::from_sv_sources(vec![(source, Path::new("parameter_api.sv"))], "Top")
            .param_literal("TEXT", "\"XILINX\"")
            .param("NEG", 3).param_literal("NEG", "-8")
            .param_literal("FILL", "'1").param_literal("UNKNOWN", "4'b10xz")
            .param_literal("WIDE", "65'h10000000000000001")
            .param_literal("FINAL", "-1").param("FINAL", 7)
            .param_literal("X", "'x").param_literal("Z", "'z")
            .four_state(true).opt_level(celox::OptLevel::O2);
        assert_eq!(sim.get(sim.signal("matched")), BigUint::from(1u8));
    }
}

/// Input defaults are constant expressions in the declaring module
/// (IEEE 1800-2023 23.2.2.4). The parameter's own type applies first.
#[test]
fn input_port_defaults_preserve_elaborated_parameter_literals() {
    let source = r#"
        module Child #(parameter logic F = 1'b1)(input logic i = F, output logic y);
            assign y = i;
        endmodule
        module Top #(
            parameter logic signed [1:0] F = 4'b10x1,
            parameter bit B = 1'bx,
            parameter logic [159:0] W = 160'd1 << 159
        )(
            input logic [3:0] extended = F,
            input logic converted = B,
            input logic upper = W[159],
            output logic normal, zero, high_z, unknown, open, connected
        );
            Child a(.y(normal));
            defparam b.F = 1'b0;
            Child b(.y(zero));
            Child #(.F(1'bz)) c(.y(high_z));
            Child #(.F(1'bx)) d(.y(unknown));
            // Explicitly empty `.i()` leaves the input net unconnected (1'bz)
            // rather than applying the default (IEEE 1800-2023 23.2.2.4).
            Child #(.F(1'b1)) f(.i(), .y(open));
            Child #(.F(1'bz)) e(.i(1'b1), .y(connected));
        endmodule
    "#;
    for four_state in [false, true] {
        let mut sim =
            Simulator::from_sv_sources(vec![(source, Path::new("port_defaults.sv"))], "Top")
                .four_state(four_state)
                .build_cranelift()
                .unwrap();
        for (name, value, mask) in [
            ("normal", 1u8, 0u8),
            ("zero", 0, 0),
            ("high_z", 0, 1),
            ("unknown", 1, 1),
            ("open", 0, 1),
            ("connected", 1, 0),
            ("extended", 0b1111, 0b1110),
            ("converted", 0, 0),
            ("upper", 1, 0),
        ] {
            let (value, mask) = if four_state {
                (value, mask)
            } else {
                (value & !mask, 0)
            };
            assert_eq!(
                sim.get_four_state(sim.signal(name)),
                (value.into(), mask.into()),
                "{name}, four_state={four_state}"
            );
        }
    }
}

#[test]
fn input_port_default_cannot_read_a_runtime_signal() {
    let source = "module Top(input logic live, input logic i = live); endmodule";
    let error =
        Simulator::from_sv_sources(vec![(source, Path::new("nonconstant_default.sv"))], "Top")
            .build_cranelift()
            .expect_err("the input signal is not a constant expression");
    assert!(
        error.to_string().contains("nonconstant input port default"),
        "{error}"
    );
}

#[test]
fn rejects_incompatible_named_array_parameter_overrides() {
    for declaration in [
        "logic [7:0] TABLE[3] = '{1, 2, 3}",
        "logic [3:0] TABLE[2] = '{1, 2}",
        "logic signed [7:0] TABLE[2] = '{1, 2}",
        "bit [7:0] TABLE[2] = '{1, 2}",
        "logic [7:0] TABLE[1][2] = '{'{1, 2}}",
    ] {
        let source = format!(
            r#"
            module Child #(parameter logic [7:0] Q[2] = '{{0, 0}})(output logic [7:0] y);
                assign y = Q[0];
            endmodule
            module Top(output logic [7:0] y);
                localparam {declaration};
                Child #(.Q(TABLE)) child(y);
            endmodule
        "#
        );
        let error = match Simulator::from_sv_sources(
            vec![(&source, Path::new("array_override.sv"))],
            "Top",
        )
        .build_cranelift()
        {
            Err(error) => error,
            Ok(_) => panic!("incompatible array parameter must be rejected"),
        };
        assert!(
            error.to_string().contains("is not assignment compatible"),
            "{declaration}: {error}"
        );
    }
}

#[test]
fn rejects_incompatible_port_pattern_subarray_items() {
    for declaration in [
        "logic [7:0] row",
        "logic [7:0] row[3]",
        "logic [3:0] row[2]",
        "logic signed [7:0] row[2]",
        "bit [7:0] row[2]",
        "logic [7:0] row[1][2]",
    ] {
        let source = format!(
            r#"
            module Child(input logic [7:0] cfg[2][2], output wire [7:0] y);
                assign y=cfg[0][0];
            endmodule
            module Top(output wire [7:0] y);
                {declaration};
                Child c(.cfg('{{row,row}}), .y(y));
            endmodule
            "#
        );
        let error =
            match Simulator::from_sv_sources(vec![(&source, Path::new("subarray_item.sv"))], "Top")
                .build_cranelift()
            {
                Err(error) => error,
                Ok(_) => panic!("incompatible subarray item must be rejected: {declaration}"),
            };
        let error = crate::unwrap_diagnostic_lines(&error.to_string());
        assert!(
            error.contains("is not assignment compatible")
                || (error.contains("scalar")
                    && error.contains("assignment pattern item for unpacked array")),
            "{declaration}: {error}"
        );
    }
}

#[test]
fn rejects_array_values_in_scalar_port_pattern_elements() {
    for pattern in ["'{row,row}", "'{default:row}"] {
        let source = format!(
            r#"
            module Child(input logic [7:0] cfg[2], output wire [7:0] y);
                assign y=cfg[0];
            endmodule
            module Top(output wire [7:0] y);
                logic [7:0] row[2];
                Child c(.cfg({pattern}), .y(y));
            endmodule
            "#
        );
        let error = match Simulator::from_sv_sources(
            vec![(&source, Path::new("array_scalar_item.sv"))],
            "Top",
        )
        .build_cranelift()
        {
            Err(error) => error,
            Ok(_) => panic!("array value must not be truncated to a scalar: {pattern}"),
        };
        let error = crate::unwrap_diagnostic_lines(&error.to_string());
        assert!(
            error.contains("assignment pattern item for scalar"),
            "{pattern}: {error}"
        );
    }
}

/// A default of a port pattern fills each packed union element as a whole
/// (IEEE 1800-2023 10.9.2, 7.3.1), never by its overlapping fields one by
/// one, for module and interface ports and parameters.
#[test]
fn port_pattern_defaults_fill_packed_unions_whole() {
    for (connection, value) in [
        ("Child c(.cfg('{default:'x}), .o(o));", None),
        (
            "Child c(.cfg(P::items_t'{default:'1}), .o(o));",
            Some(0b11u8),
        ),
        ("Cfg c(.cfg('{default:'x})); assign o = '0;", Some(0)),
        ("WithParam #(.CFG('{default:'1})) c(.o(o));", Some(0b11)),
    ] {
        let source = format!(
            r#"
            package P;
                typedef union packed {{logic a; bit b;}} item_t;
                typedef item_t items_t[2];
            endpackage
            module Child(input P::item_t cfg[2], output logic [1:0] o);
                assign o = {{cfg[1], cfg[0]}};
            endmodule
            interface Cfg(input P::item_t cfg[2]); endinterface
            module WithParam #(parameter P::item_t CFG[2]='{{'0,'0}})(output logic [1:0] o);
                assign o = {{CFG[1], CFG[0]}};
            endmodule
            module Top(output logic [1:0] o);
                {connection}
            endmodule
            "#
        );
        let mut sim = Simulator::from_sv_sources(
            vec![(&source, Path::new("union_pattern_default.sv"))],
            "Top",
        )
        .four_state(true)
        .build_cranelift()
        .unwrap_or_else(|error| panic!("{connection}: {error}"));
        let (bits, mask) = sim.get_four_state(sim.signal("o"));
        match value {
            // Each union element is X as a whole.
            None => assert_eq!(mask, 0b11u8.into(), "{connection}"),
            Some(value) => {
                assert_eq!((bits, mask), (value.into(), 0u8.into()), "{connection}")
            }
        }
    }
}

#[test]
fn array_parameter_elements_reject_runtime_values() {
    for (declaration, expression) in [
        ("logic [4:0] A[2]='{5'd3,5'd4};", "A[0]"),
        ("localparam logic [4:0] A[2]='{5'd3,5'd4};", "A[index]"),
    ] {
        let source = format!(
            "module Child #(parameter P=0)(output wire[4:0] y);assign y=P;endmodule\n\
             module Top(input int index,output wire[4:0] y);{declaration}\n\
             Child #(.P({expression})) child(.y(y));endmodule"
        );
        let error = match Simulator::from_sv_sources(
            vec![(&source, Path::new("runtime_array_parameter.sv"))],
            "Top",
        )
        .build_cranelift()
        {
            Err(error) => error,
            Ok(_) => panic!("runtime parameter argument {expression} must be rejected"),
        };
        assert!(
            error.to_string().contains("parameter"),
            "{expression}: {error}"
        );
    }
}

#[test]
fn array_parameter_elements_check_unselected_conditional_branch_types() {
    for declaration in [
        "logic[4:0] B[2]='{1,2};",
        "logic[3:0] B[3]='{1,2,3};",
        "logic signed[3:0] B[2]='{1,2};",
        "bit[3:0] B[2]='{1,2};",
    ] {
        let source = format!(
            "module Child #(parameter logic[3:0] Q[2]='{{0,0}})(output wire[3:0] y);\n\
             assign y=Q[0];endmodule\n\
             module Top(output wire[3:0] y);localparam logic[3:0] A[2]='{{3,4}};\n\
             localparam {declaration}\n\
             Child #(.Q(1 ? A : B)) child(.y(y));endmodule"
        );
        assert!(
            Simulator::from_sv_sources(
                vec![(&source, Path::new("conditional_array_type.sv"))],
                "Top"
            )
            .build_cranelift()
            .is_err(),
            "unselected conditional branch with {declaration} must be rejected"
        );
    }
}

#[test]
fn accepts_matching_non_ansi_port_ranges_from_typedefs() {
    let source = r#"
        typedef logic [7:0] ByteT;
        typedef ByteT [3:0] WordT;
        module Top(a, b);
            parameter N = 4;
            output [N-1:0][7:0] a, b;
            WordT a;
            ByteT [3:0] b;
        endmodule
    "#;
    Simulator::from_sv_sources(vec![(source, Path::new("ranges.sv"))], "Top")
        .build_cranelift()
        .unwrap();
}

#[test]
fn rejects_malformed_non_ansi_port_declarations() {
    for (source, message) in [
        (
            "typedef logic [7:0] ByteT; typedef ByteT [3:0] WordT;
             module Top(a); output [31:0] a; WordT a; endmodule",
            "its net or variable declaration of `a` differ",
        ),
        (
            "typedef bit [0:7] ByteT; module Top(a); ByteT a; output [7:0] a; endmodule",
            "its net or variable declaration of `a` differ",
        ),
        (
            "typedef logic [7:0] ByteT; module Top(a); output [3:0] a; ByteT [3:0] a; endmodule",
            "its net or variable declaration of `a` differ",
        ),
        (
            "module Top(a, y); input a; endmodule",
            "port `y` has no port declaration",
        ),
        (
            "module Top(a); input a; input a; endmodule",
            "port `a` is declared more than once",
        ),
        (
            "module Top(a); input a; output b; endmodule",
            "port declaration `b` names no port",
        ),
        (
            "module Top(a); input [3:0] a; wire [7:0] a; endmodule",
            "its net or variable declaration of `a` differ",
        ),
        (
            "module Top(a); parameter N = 8; input [3:0] a; wire [N-1:0] a; endmodule",
            "its net or variable declaration of `a` differ",
        ),
        (
            "module Top(a); input a; wire [3:0] a; endmodule",
            "its net or variable declaration differ",
        ),
        (
            "module Top(x); output [7:0] x; reg x; endmodule",
            "its net or variable declaration of `x` differ",
        ),
        (
            "module Top(x); output [3:0] x; real x; endmodule",
            "its net or variable declaration of `x` differ",
        ),
        (
            "typedef struct packed { logic [31:0] a; logic [7:0] b; } T; \
             module Top(x); output [47:0] x; T x; endmodule",
            "its net or variable declaration of `x` differ",
        ),
        (
            "module Top; input [1:0] x; wire [3:0] x; endmodule",
            "port declaration in the body of a design element without a list of ports",
        ),
        (
            "module Top(input a); input b; endmodule",
            "port declaration in the body of a design element without a list of ports",
        ),
        (
            "module Top(q); output reg q; reg q; endmodule",
            "port `q` with a net or variable type is declared again",
        ),
        (
            "module Top(q); input q; reg q = 1'b1; endmodule",
            "initializer of non-ANSI port `q` that is not an output",
        ),
        (
            "module Top(a, a); inout a; endmodule",
            "non-ANSI port expressions",
        ),
        (
            "module Top(.p({a, y})); input a; output y; assign y = a; endmodule",
            "non-ANSI port expressions",
        ),
        (
            "module Top(a[1:0]); input [3:0] a; input b; endmodule",
            "port declaration `b` names no port",
        ),
        (
            "module Top(a[1:0]); input [3:0] a; wire [7:0] a; endmodule",
            "written differently in its port and its net or variable declaration",
        ),
        (
            "module Top(output .p(h)); chandle h; endmodule",
            "port `p` of chandle type",
        ),
        (
            "module Top(a[1:0]); input a; wire [3:0] a; endmodule",
            "its net or variable declaration differ",
        ),
    ] {
        let error = Simulator::from_sv_sources(vec![(source, Path::new("ports.sv"))], "Top")
            .build_cranelift()
            .expect_err(source)
            .to_string()
            .replace('│', " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(error.contains(message), "{source}: {error}");
    }
}

/// A port range may name a member of an enumeration of a package that the
/// module header imports (IEEE 1800-2023 26.4), here in modules of two
/// specializations. Verilator 5.054 prints the same lines.
#[test]
fn port_ranges_name_enumeration_members_of_header_imports() {
    let source = r#"`timescale 1ns/1ns
package noc_pkg;
  typedef enum logic [2:0] {P = 3'd0, W, E, N, S} Dirs;
endpackage
module child
  import noc_pkg::*;
  #(parameter width_p = 4)
  (input [S:W][width_p-1:0] outs_i,
   input logic [E:W][width_p-1:0] hor_i,
   output [E:W][width_p-1:0] hor_o);
  assign hor_o = {hor_i[W], hor_i[E]};
  initial #1 $display("%m %0d %0d %h %h %h", $bits(outs_i), $bits(hor_o), outs_i[N], hor_i[E], hor_o[E]);
endmodule
module top;
  logic [3:0][3:0] outs;
  logic [1:0][3:0] hi, ho;
  logic [3:0][7:0] wouts;
  logic [1:0][7:0] whi, who;
  child c(.outs_i(outs), .hor_i(hi), .hor_o(ho));
  child #(.width_p(8)) w(.outs_i(wouts), .hor_i(whi), .hor_o(who));
  initial begin
    outs = 16'h4321; hi = 8'hA5;
    wouts = 32'h44332211; whi = 16'hBBAA;
    #2 $display("%h %h", ho, who);
  end
endmodule"#;
    for four_state in [false, true] {
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(source, Path::new("port_enum_ranges.sv"))],
            "top",
        )
        .four_state(four_state)
        .build()
        .unwrap();
        sim.run_until(10).unwrap();
        let mut lines: Vec<_> = sim
            .drain_runtime_events()
            .into_iter()
            .filter_map(|event| match event {
                celox::RuntimeEvent::Display { message } => {
                    Some(String::from_utf8_lossy(&message).into_owned())
                }
                _ => None,
            })
            .collect();
        lines.sort();
        assert_eq!(
            lines,
            ["5a aabb", "top.c 16 8 3 a 5", "top.w 32 16 33 bb aa"],
            "four_state={four_state}"
        );
    }
}

/// A hierarchical name selects a member of a packed structure of another
/// instance, of a package type or of a type the instance's module declares,
/// to read it and to write it (IEEE 1800-2023 23.6, 7.2). Icarus Verilog
/// 13.0 and Verilator 5.054 print the same lines.
#[test]
fn hierarchical_names_select_members_of_structures() {
    let source = r#"`timescale 1ns/1ns
package p;
  typedef struct packed { logic [1:0] hi; logic [1:0] lo; } s_t;
endpackage
module child(input logic [3:0] a);
  typedef struct packed { logic en; logic [2:0] v; } l_t;
  p::s_t s;
  l_t l;
  always_comb s = a;
  initial begin
  end
endmodule
module top;
  logic [3:0] a = 4'd6;
  child c(.a(a));
  initial begin
    #1 $display("A %b %b", c.s.lo, c.s.hi);
    c.l.v = 3'd5; c.l.en = 1'b1;
    #1 $display("B %b %b %b", c.l, c.l.v, c.l.en);
    $finish;
  end
endmodule"#;
    for four_state in [false, true] {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(source, Path::new("members.sv"))], "top")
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
        assert_eq!(
            lines,
            ["A 10 01", "B 1101 101 1"],
            "four_state={four_state}"
        );
    }
}

/// A hierarchical name of another instance's structure variable selects
/// members of the elements of its packed array member by run-time indices,
/// as Caliptra's testbench reads
/// `key_vault1.kv_reg_hwif_out.KEY_ENTRY[kv_entry_id]` (IEEE 1800-2023
/// 23.6, 7.4.5); the name is resolved although its scan ends at the index.
/// Verilator 5.054 prints the same lines.
#[test]
fn hierarchical_names_select_member_elements_by_run_time_indices() {
    let source = r#"`timescale 1ns/1ns
package p;
  typedef struct packed { logic [3:0] data; logic v; } e_t;
  typedef struct packed { logic [7:0] pre; e_t [3:0] KEY_ENTRY; } o_t;
endpackage
module kv;
  p::o_t hwif_out;
  initial begin
    hwif_out = '0;
    for (int k = 0; k < 4; k++) hwif_out.KEY_ENTRY[k].data = 4'(k + 9);
  end
endmodule
module top;
  kv key_vault1();
  int id;
  initial begin
    #1;
    for (id = 0; id < 4; id++) $display("R %0d %h", id, key_vault1.hwif_out.KEY_ENTRY[id].data);
    id = 2;
    key_vault1.hwif_out.KEY_ENTRY[id].v = 1'b1;
    #1 $display("W %h", key_vault1.hwif_out);
  end
endmodule"#;
    for four_state in [false, true] {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(source, Path::new("indices.sv"))], "top")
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
        assert_eq!(
            lines,
            ["R 0 9", "R 1 a", "R 2 b", "R 3 c", "W 00c5e92"],
            "four_state={four_state}"
        );
    }
}

/// The hierarchical name may select an element of an instance array by a
/// constant index before the variable, as
/// `key_vault[1].hwif_out.KEY_ENTRY[id]` (IEEE 1800-2023 23.6, 7.4.5).
/// Verilator 5.054 prints the same lines.
#[test]
fn hierarchical_names_of_instance_array_elements_select_member_elements_by_run_time_indices() {
    let source = r#"`timescale 1ns/1ns
package p;
  typedef struct packed { logic [3:0] data; logic v; } e_t;
  typedef struct packed { logic [7:0] pre; e_t [3:0] KEY_ENTRY; } o_t;
endpackage
module kv #(parameter int B = 0);
  p::o_t hwif_out;
  initial begin
    hwif_out = '0;
    for (int k = 0; k < 4; k++) hwif_out.KEY_ENTRY[k].data = 4'(k + B);
  end
endmodule
module top;
  kv #(.B(3)) key_vault[2] ();
  int id;
  initial begin
    #1;
    for (id = 0; id < 4; id++) $display("R %0d %h", id, key_vault[1].hwif_out.KEY_ENTRY[id].data);
    id = 1;
    key_vault[1].hwif_out.KEY_ENTRY[id].v = 1'b1;
    #1 $display("W %h %h", key_vault[0].hwif_out, key_vault[1].hwif_out);
  end
endmodule"#;
    for four_state in [false, true] {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(source, Path::new("indices.sv"))], "top")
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
        assert_eq!(
            lines,
            ["R 0 3", "R 1 4", "R 2 5", "R 3 6", "W 0062906 0062926"],
            "four_state={four_state}"
        );
    }
}

/// The `$display` lines a timed simulation of `source` prints by time 10.
fn implicit_net_lines(source: &str, four_state: bool) -> Vec<String> {
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("implicit.sv"))], "tb")
            .four_state(four_state)
            .build()
            .unwrap();
    sim.run_until(10).unwrap();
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

/// An identifier that a port connection uses and no declaration names is
/// an implicit scalar net (IEEE 1800-2023 6.10), which the port connections
/// convert as assignments do (23.3.3.7): an undriven one reads `z` (0 in
/// two-state), zero-extended to a wider input. An output drives one, which
/// inputs of other instances, continuous assignments and procedures read.
/// This is the shape of OpenTitan's `chip_earlgrey_verilator` `u_ast`.
/// Icarus 13 prints the four-state lines, Verilator 5.054 the two-state
/// ones.
#[test]
fn port_connections_declare_implicit_nets() {
    let source = r#"`timescale 1ns/1ns
module ast(input logic [3:0] req_i, input logic flag_req_i, output logic [3:0] req_o,
           output logic flag_req_o, output logic [3:0] ack_o, output logic [3:0] scan_md_o,
           output logic flag_o);
  assign req_o = req_i;
  assign flag_req_o = flag_req_i;
  assign ack_o = 4'b0101;
  assign scan_md_o = 4'b1010;
  assign flag_o = 1'b1;
endmodule
module sink(input logic [3:0] scanmode_i, input logic ack_i, input logic [1:0] flag_i,
            output logic [3:0] s_o, output logic a_o, output logic [1:0] f_o);
  assign s_o = scanmode_i;
  assign a_o = ack_i;
  assign f_o = flag_i;
endmodule
module tb;
  logic [3:0] req, s; logic flag_req, a, nf; logic [1:0] f;
  ast u_ast(.req_i(clk_byp_req), .flag_req_i(flag_byp_req), .req_o(req), .flag_req_o(flag_req),
            .ack_o(clk_byp_ack), .scan_md_o(scanmode), .flag_o(flag));
  sink u_sink(.scanmode_i(scanmode), .ack_i(clk_byp_ack), .flag_i(flag), .s_o(s), .a_o(a),
              .f_o(f));
  assign nf = ~flag;
  initial #1 $display("%b %b %b %b %b %b %b %b", req, flag_req, s, a, f, flag, nf, scanmode);
endmodule"#;
    assert_eq!(
        implicit_net_lines(source, false),
        ["0000 0 0000 1 01 1 0 0"]
    );
    assert_eq!(implicit_net_lines(source, true), ["000z z 0000 1 01 1 0 0"]);
}

/// Implicit nets in two connections of one instance: an output drives one
/// that an input of the same instance reads, and another input reads an
/// undriven one. A wildcard import that supplies one name of the
/// connections leaves the others implicit nets (IEEE 1800-2023 6.10, 26.3).
/// Verilator 5.054 prints the two-state line. Icarus 13 prints `000x z`,
/// as it does with `n` declared `wire n;`, for the loop through one
/// instance.
#[test]
fn implicit_nets_of_one_instance_and_wildcard_imports() {
    let source = r#"`timescale 1ns/1ns
package p; localparam logic [3:0] K = 4'b0110; endpackage
module c(input logic [3:0] i, input logic [3:0] k, input logic j, output logic [3:0] o,
         output logic [3:0] q, output logic z);
  assign o = 4'b1011;
  assign q = i ^ k;
  assign z = j;
endmodule
module tb;
  import p::*;
  logic [3:0] q; logic z;
  c u(.i(n), .k(K), .j(m), .o(n), .q(q), .z(z));
  initial #1 $display("%b %b", q, z);
endmodule"#;
    assert_eq!(implicit_net_lines(source, false), ["0111 0"]);
    assert_eq!(implicit_net_lines(source, true), ["0111 z"]);
}

#[test]
fn nested_generate_instances_respect_their_own_default_nettype() {
    let source = "module Source(output wire q); assign q = 1'b1; endmodule
        module East;
            module Child; Source s(.q(allowed)); endmodule
            Child u();
        endmodule
        `default_nettype none
        module West;
            module Child; if (1) begin : g Source s(.q(forbidden)); end endmodule
            Child u();
        endmodule
        module Top; East e(); West w(); endmodule";
    let error = Simulator::from_sv_sources(vec![(source, Path::new("nested_nets.sv"))], "Top")
        .build_cranelift()
        .expect_err("West.Child must not allow implicit nets")
        .to_string();
    assert!(
        error.contains("forbidden") && error.contains("`default_nettype none"),
        "{error}"
    );
}

/// Under `default_nettype none` a port connection declares no implicit net
/// (IEEE 1800-2023 22.8): its undeclared identifier is an error.
#[test]
fn default_nettype_none_rejects_undeclared_port_connection_identifiers() {
    for connection in [".i(undeclared_in), .o(o)", ".i(4'd0), .o(undeclared_out)"] {
        let source = format!(
            "`default_nettype none
            module c(input logic [3:0] i, output logic [3:0] o); assign o = i; endmodule
            module tb; logic [3:0] o; c u({connection}); endmodule
            `default_nettype wire"
        );
        let error = Simulator::from_sv_sources(vec![(source.as_str(), Path::new("none.sv"))], "tb")
            .build_cranelift()
            .expect_err("an undeclared identifier under `default_nettype none` is rejected")
            .to_string();
        let name = if connection.contains("undeclared_in") {
            "undeclared_in"
        } else {
            "undeclared_out"
        };
        assert!(
            error.contains(&format!("`{name}` is not declared")),
            "{error}"
        );
    }
}

/// IEEE 1800-2023 §23.3.2.3 permits implicit `.name` / `.*` connections between
/// dissimilar net types of the same bit width even when their data types differ
/// (such as signing), while still rejecting equivalent net types whose data
/// types are not equivalent.
#[test]
fn implicit_port_connection_preserves_net_type_identity_for_dissimilar_exception() {
    let accepted = r#"
        module AnsiPull(input tri1 [7:0] p, output logic [7:0] y);
            assign y = p;
        endmodule
        module NonAnsiPull(q, y);
            input [7:0] q;
            tri1 [7:0] q;
            output logic [7:0] y;
            assign y = q;
        endmodule
        module SupplyChild(input supply1 [7:0] r, output logic [7:0] y);
            assign y = r;
        endmodule
        module CrossPull(input tri1 [7:0] s, output logic [7:0] y);
            assign y = s;
        endmodule
        module WildcardPull(input tri1 [7:0] t, output logic [7:0] y);
            assign y = t;
        endmodule
        module Top(
            output logic [7:0] ya, yb, yc, yd, ye
        );
            wire signed [7:0] p;
            wire signed [7:0] q;
            wire signed [7:0] r;
            tri0 signed [7:0] s;
            wire signed [7:0] t;
            assign p = 8'h3c;
            assign t = 8'ha5;
            AnsiPull u_a(.p, .y(ya));
            NonAnsiPull u_b(.q, .y(yb));
            SupplyChild u_c(.r, .y(yc));
            CrossPull u_d(.s, .y(yd));
            WildcardPull u_e(.*, .y(ye));
        endmodule
    "#;
    let mut sim =
        Simulator::from_sv_sources(vec![(accepted, Path::new("dissimilar_nets.sv"))], "Top")
            .four_state(true)
            .build_cranelift()
            .expect("dissimilar same-width nets should be allowed on implicit connections");
    assert_eq!(sim.get(sim.signal("ya")), 0x3cu8.into());
    assert_eq!(sim.get(sim.signal("yb")), 0xffu8.into());
    assert_eq!(sim.get(sim.signal("yc")), 0xffu8.into());
    assert_eq!(sim.get(sim.signal("ye")), 0xa5u8.into());

    for (label, parent_decl, child_port) in [
        ("same wire", "wire signed [7:0] p;", "input wire [7:0] p"),
        (
            "wire vs tri synonym",
            "wire signed [7:0] p;",
            "input tri [7:0] p",
        ),
        ("same tri1", "tri1 signed [7:0] p;", "input tri1 [7:0] p"),
        (
            "different width",
            "wire signed [7:0] p;",
            "input tri1 [3:0] p",
        ),
    ] {
        let source = format!(
            "module Child({child_port}, output logic [7:0] y); assign y = 8'h00; endmodule
             module Top(output logic [7:0] y);
                 {parent_decl}
                 Child u(.p, .y(y));
             endmodule"
        );
        let error = Simulator::from_sv_sources(
            vec![(source.as_str(), Path::new("reject_implicit.sv"))],
            "Top",
        )
        .build_cranelift()
        .expect_err(&format!("{label} must be rejected"))
        .to_string();
        assert!(
            error.contains("equivalent data types"),
            "{label}: unexpected error: {error}"
        );
    }
}

/// IEEE 1800-2023 §7.4.1 and §23.3.3.5: a packed array of a signed typedef
/// (`S1 [1:0] b`) is unsigned as a whole, while its distributed elements are
/// signed (`S1`). Implicit `.name` / `.*` connections across an instance array
/// must compare the distributed element type rather than the whole array's
/// signing.
#[test]
fn implicit_port_connection_distributes_signed_typedef_packed_arrays() {
    let accepted = r#"
        package pkg;
            typedef logic signed [7:0] S;
            typedef logic signed S1;
            typedef enum logic { E0 = 1'b0, E1 = 1'b1 } E1;
        endpackage
        module SignedChild(input pkg::S p, output logic [7:0] y);
            assign y = p;
        endmodule
        module BitSignedChild(input pkg::S1 b, output logic y);
            assign y = b;
        endmodule
        module EnumChild(input pkg::E1 e, output logic y);
            assign y = e;
        endmodule
        module FlatChild(input logic [7:0] flat, output logic [7:0] y);
            assign y = flat;
        endmodule
        module Top(
            output logic [1:0] yb,
            output logic [1:0] ye,
            output logic [15:0] yf,
            output logic [15:0] yu
        );
            pkg::S1 [1:0] b;
            pkg::E1 [1:0] e;
            logic [15:0] flat;
            pkg::S p[2];
            assign b = 2'b10;
            assign e = {pkg::E1, pkg::E0};
            assign flat = 16'hbeef;
            assign p[0] = 8'sd11;
            assign p[1] = -8'sd3;
            BitSignedChild u_b[1:0](.*, .y(yb));
            EnumChild u_e[1:0](.e, .y(ye));
            FlatChild u_f[1:0](.flat, .y(yf));
            SignedChild u_u[1:0](.p, .y(yu));
        endmodule
    "#;
    let mut sim = Simulator::from_sv_sources(
        vec![(accepted, Path::new("distributed_signed_typedef.sv"))],
        "Top",
    )
    .build_cranelift()
    .expect("distributed signed typedef/enum/flat/unpacked implicit array ports should succeed");
    assert_eq!(sim.get(sim.signal("yb")), 0b10u8.into());
    assert_eq!(sim.get(sim.signal("ye")), 0b10u8.into());
    assert_eq!(sim.get(sim.signal("yf")), 0xbeefu16.into());
    assert_eq!(sim.get(sim.signal("yu")), 0x0bfdu16.into());

    for (label, parent_decl, child_port) in [
        (
            "signed typedef packed array to unsigned formal",
            "pkg::S1 [1:0] p;",
            "input logic p",
        ),
        (
            "unsigned packed array to signed formal",
            "logic [1:0] p;",
            "input logic signed p",
        ),
        (
            "whole-signed packed vector has unsigned bit-select elements",
            "logic signed [1:0] p;",
            "input logic signed p",
        ),
        (
            "packed enum array to non-enum formal",
            "pkg::E1 [1:0] p;",
            "input logic p",
        ),
        (
            "unpacked signed typedef array to unsigned formal",
            "pkg::S p[2];",
            "input logic [7:0] p",
        ),
    ] {
        let source = format!(
            "package pkg;
                 typedef logic signed [7:0] S;
                 typedef logic signed S1;
                 typedef enum logic {{ E0 = 1'b0, E1 = 1'b1 }} E1;
             endpackage
             module Child({child_port}, output logic y); assign y = 1'b0; endmodule
             module Top(output logic [1:0] y);
                 {parent_decl}
                 Child u[1:0](.p, .y(y));
             endmodule"
        );
        let error = Simulator::from_sv_sources(
            vec![(source.as_str(), Path::new("reject_distributed.sv"))],
            "Top",
        )
        .build_cranelift()
        .expect_err(&format!("{label} must be rejected"))
        .to_string();
        assert!(
            error.contains("equivalent data types"),
            "{label}: unexpected error: {error}"
        );
    }
}
