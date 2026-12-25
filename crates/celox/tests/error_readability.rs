use std::path::Path;

use celox::{
    CompilationWarning, DiagnosticLevel, DiagnosticPolicy, FrontendDiagnostic, Simulation,
    Simulator, SimulatorBuilder, render_diagnostic,
};
use insta::assert_snapshot;

#[test]
fn test_combinational_loop_error_readability() {
    let code = r#"
        module Top (
            a: input logic,
            y: output logic
        ) {
            assign y = ~y & a;
        }
    "#;
    let res = SimulatorBuilder::new(code, "Top").build();

    assert!(res.is_err());
    let err = res.unwrap_err().to_string();
    assert_snapshot!(err);
}

#[test]
fn test_multiple_driver_error_readability() {
    let code = r#"
        module Top (
            a: input logic,
            y: output logic
        ) {
            assign y = a;
            assign y = ~a;
        }
    "#;
    let res = SimulatorBuilder::new(code, "Top").build();

    assert!(res.is_err());
    let err = res.unwrap_err().to_string();
    assert_snapshot!(err);
}

#[test]
fn test_multiple_errors_readability() {
    // Both `assign x = ~x & a` and `assign y = ~y & a` create self-loops.
    // The Veryl analyzer reports both loop paths alongside the unassigned
    // variable warnings.
    let code = r#"
        module Top (
            a: input logic,
            x: output logic,
            y: output logic
        ) {
            assign x = ~x & a;
            assign y = ~y & a;
        }
    "#;
    let res = SimulatorBuilder::new(code, "Top").build();

    assert!(res.is_err());
    let err = res.unwrap_err().to_string();
    assert_snapshot!(err);
}

#[test]
fn test_call_non_function_error_readability() {
    let code = r#"
        module Top (
            a: input logic,
            y: output logic
        ) {
            assign y = a();
        }
    "#;
    let res = SimulatorBuilder::new(code, "Top").build();

    assert!(res.is_err());
    let err = res.unwrap_err().to_string();
    assert_snapshot!(err);
}

#[test]
fn test_top_not_found_error_readability() {
    let code = r#"
        module Foo (a: input logic, b: output logic) {
            assign b = a;
        }
    "#;
    let res = Simulator::builder(code, "NonExistentTop").build();

    assert!(res.is_err());
    let err = res.unwrap_err().to_string();
    assert_snapshot!(err);
}

#[test]
fn test_combinational_loop_sir_error_readability() {
    let code = r#"
        module Top (a: input logic, o: output logic) {
            var x: logic;
            var y: logic;
            var z: logic;
            assign x = y;
            assign y = z;
            assign z = x;
            assign o = x;
        }
    "#;
    let res = Simulator::builder(code, "Top").build();

    assert!(res.is_err());
    let err = res.unwrap_err().to_string();
    assert_snapshot!(err);
}

#[test]
fn test_sv_module_missing_external_module_error_readability() {
    let code = r#"
        module Top (
            i_clk  : input  logic,
            i_rst_n: input  logic,
            i_d    : input  logic,
            o_d    : output logic,
        ) {
            inst u0: $sv::delay (
                i_clk,
                i_rst_n,
                i_d,
                o_d,
            );
        }
    "#;
    let res = Simulator::builder(code, "Top").build();

    assert!(res.is_err());
    let err = res.unwrap_err().to_string();
    assert_snapshot!(err);
}

#[test]
fn test_mutable_for_bound_error_readability() {
    let code = r#"
        module Top {
            var limit: logic<8>;
            always_comb {
                limit = 4;
                for _i in 0..limit {
                    limit = 1;
                }
            }
        }
    "#;
    let error = Simulator::builder(code, "Top").build().unwrap_err();
    assert_snapshot!(error.to_string());
}

#[test]
fn test_time_advancing_for_bound_warning_readability() {
    let code = r#"
        module Counter (
            clk: input clock,
            count: output logic<8>,
        ) {
            always_ff {
                count += 1;
            }
        }

        #[test(t)]
        module t {
            inst clk: $tb::clock_gen;
            var count: logic<8>;
            inst dut: Counter (clk, count);
            initial {
                for _i in 0..count {
                    clk.next();
                }
                $finish();
            }
        }
    "#;
    let simulator = Simulator::builder(code, "t").build().unwrap();
    let warning = simulator
        .warnings()
        .iter()
        .find(|warning| {
            matches!(
                warning,
                CompilationWarning::Frontend(FrontendDiagnostic::TimeAdvancingForBound { .. })
            )
        })
        .expect("expected a time-advancing continuation-bound warning");
    assert_snapshot!(render_diagnostic(warning));
}

#[test]
fn test_generic_top_error_readability() {
    let code = r#"
        module GenericPass::<T: type> (
            a: input  T,
            b: output T,
        ) {
            assign b = a;
        }
    "#;
    let err = Simulator::builder(code, "GenericPass")
        .build()
        .unwrap_err()
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_veryl_syntax_error_readability() {
    let code = r#"
        module Top (a: input logic<8>, q: output logic<8>) {
            always_comb {
                for i: u32 in 0..8 {
                    q[i] = a[i];
                }
            }
        }
    "#;
    let err = Simulator::builder(code, "Top")
        .build()
        .unwrap_err()
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_veryl_unknown_param_override_error_readability() {
    let code = r#"
        module Top #(
            param WIDTH: u32 = 8,
        ) (
            a: input  logic<WIDTH>,
            y: output logic<WIDTH>,
        ) {
            assign y = a;
        }
    "#;
    let err = Simulator::builder(code, "Top")
        .param("WIDHT", 16)
        .build()
        .unwrap_err()
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_veryl_external_sv_port_count_mismatch_error_readability() {
    let veryl = r#"
        module Top (
            a: input  logic,
            y: output logic,
        ) {
            inst u0: $sv::sub (
                a,
            );
            assign y = a;
        }
    "#;
    let sv = r#"
        module sub (
            input  logic a,
            output logic y
        );
            assign y = a;
        endmodule
    "#;
    let err = Simulator::from_sources(vec![(veryl, Path::new("top.veryl"))], "Top")
        .with_sv_sources(vec![(sv, Path::new("sub.sv"))])
        .build()
        .unwrap_err()
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_veryl_inferred_latch_warning_and_strict_error_readability() {
    let code = r#"
        module Top (sel: input logic, a: input logic, y: output logic) {
            var x: logic;
            always_comb {
                if sel {
                    x = a;
                }
                y = x;
            }
        }
    "#;
    let sim = Simulator::builder(code, "Top").build().unwrap();
    let warning = render_diagnostic(&sim.warnings()[0]);
    assert_snapshot!("veryl_inferred_latch_warning", warning);

    let err = Simulator::builder(code, "Top")
        .strict(true)
        .build()
        .unwrap_err()
        .to_string();
    assert_snapshot!("veryl_inferred_latch_strict_error", err);
}

#[test]
fn test_veryl_expression_helper_selected_destination_error_readability() {
    let code = r#"
        module Driver (source: output logic<8>) {
            assign source = 8'h05;
        }

        #[test(t)]
        module t {
            var source: logic<8>;
            inst dut: Driver (source);

            function update(x: input logic<8>) -> logic<8> {
                var tmp: logic<8>;
                tmp = 8'ha0;
                tmp[3:0] = x;
                return tmp;
            }

            initial {
                $assert(update(source) == 8'ha5);
                $finish();
            }
        }
    "#;
    let err = Simulator::builder(code, "t")
        .build()
        .unwrap_err()
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_sv_syntax_error_readability() {
    let sv = r#"module Top (
    input  logic a,
    output logic y
);
    assign y = a
endmodule
"#;
    let err = Simulator::from_sv_sources(vec![(sv, Path::new("design.sv"))], "Top")
        .build()
        .unwrap_err()
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_sv_unsupported_construct_error_readability() {
    let sv = r#"module Top (
    input  logic a,
    input  logic b,
    output logic y
);
    tran g(y, a);
endmodule
"#;
    let err = Simulator::from_sv_sources(vec![(sv, Path::new("gates.sv"))], "Top")
        .build()
        .unwrap_err()
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_sv_top_not_found_error_readability() {
    let sv = r#"module Foo (
    input  logic a,
    output logic y
);
    assign y = a;
endmodule
"#;
    let err = Simulator::from_sv_sources(vec![(sv, Path::new("design.sv"))], "MissingTop")
        .build()
        .unwrap_err()
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_sv_undeclared_identifier_error_readability() {
    let sv = r#"`default_nettype none
module Top (
    input  logic a,
    output logic y
);
    assign y = missing_sig;
endmodule
`default_nettype wire
"#;
    let err = Simulator::from_sv_sources(vec![(sv, Path::new("design.sv"))], "Top")
        .build()
        .unwrap_err()
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_sv_procedural_net_assignment_error_readability() {
    let sv = r#"module Top (
    input  logic a,
    output wire  y
);
    always_comb begin
        y = a;
    end
endmodule
"#;
    let err = Simulator::from_sv_sources(vec![(sv, Path::new("design.sv"))], "Top")
        .build()
        .unwrap_err()
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_sv_duplicate_module_error_readability() {
    let sv = r#"module Top (input logic a, output logic y);
    assign y = a;
endmodule

module Top (input logic a, output logic y);
    assign y = ~a;
endmodule
"#;
    let sim = Simulator::from_sv_sources(vec![(sv, Path::new("design.sv"))], "Top")
        .build()
        .unwrap();
    let warning = sim
        .warnings()
        .iter()
        .find(|w| w.to_string().contains("declared more than once"))
        .expect("expected duplicate_module warning");
    assert_snapshot!("sv_duplicate_module_warning", render_diagnostic(warning));

    let err = Simulator::from_sv_sources(vec![(sv, Path::new("design.sv"))], "Top")
        .strict(true)
        .build()
        .unwrap_err()
        .to_string();
    assert_snapshot!("sv_duplicate_module_strict_error", err);
}

#[test]
fn test_sv_timing_control_in_always_comb_error_readability() {
    let sv = r#"module Top (
    input  logic clk,
    input  logic a,
    output logic y
);
    always_comb begin
        @(posedge clk);
        y = a;
    end
endmodule
"#;
    let err = Simulator::from_sv_sources(vec![(sv, Path::new("design.sv"))], "Top")
        .build()
        .unwrap_err()
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_sv_unknown_system_tf_error_readability() {
    let sv = r#"module Top;
    initial begin
        $not_a_real_task();
        $finish;
    end
endmodule
"#;
    let err = Simulation::from_sv_sources(vec![(sv, Path::new("tb.sv"))], "Top")
        .build()
        .map(|_| ())
        .expect_err("expected unknown system task error")
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_sv_missing_module_parameter_error_readability() {
    let sv = r#"module Sub #(parameter int W) (
    input  logic [W-1:0] a,
    output logic [W-1:0] y
);
    assign y = a;
endmodule

module Top (
    input  logic [7:0] a,
    output logic [7:0] y
);
    Sub u0 (.a(a), .y(y));
endmodule
"#;
    let err = Simulator::from_sv_sources(vec![(sv, Path::new("design.sv"))], "Top")
        .build()
        .unwrap_err()
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_sv_real_edge_event_error_readability() {
    let sv = r#"module Top;
    real r;
    initial begin
        @(posedge r);
        $finish;
    end
endmodule
"#;
    let err = Simulation::from_sv_sources(vec![(sv, Path::new("tb.sv"))], "Top")
        .build()
        .map(|_| ())
        .expect_err("expected real edge event error")
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_sv_incompatible_class_handle_error_readability() {
    let sv = r#"module Top;
    class A;
    endclass
    class B;
    endclass
    initial begin
        A a = new();
        B b;
        b = a;
        $finish;
    end
endmodule
"#;
    let err = Simulation::from_sv_sources(vec![(sv, Path::new("tb.sv"))], "Top")
        .build()
        .map(|_| ())
        .expect_err("expected incompatible class handle error")
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_sv_combinational_loop_error_readability() {
    let sv = r#"module Top (
    input  logic a,
    output logic o
);
    logic x;
    logic y;
    logic z;
    assign x = y & a;
    assign y = z;
    assign z = x;
    assign o = x;
endmodule
"#;
    let err = Simulator::from_sv_sources(vec![(sv, Path::new("loop.sv"))], "Top")
        .build()
        .unwrap_err()
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_sv_multiple_driver_error_readability() {
    let sv = r#"module Top (
    input  logic a,
    output logic y
);
    always_comb y = a;
    always_comb y = ~a;
endmodule
"#;
    let err = Simulator::from_sv_sources(vec![(sv, Path::new("drivers.sv"))], "Top")
        .build()
        .unwrap_err()
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_sv_inferred_latch_warning_readability() {
    let sv = r#"module Top (
    input  logic       en,
    input  logic [7:0] d,
    output logic [7:0] q
);
    always_comb begin
        if (en) q = d;
    end
endmodule
"#;
    let sim = Simulator::from_sv_sources(vec![(sv, Path::new("latch.sv"))], "Top")
        .build()
        .unwrap();
    let warning = render_diagnostic(&sim.warnings()[0]);
    assert_snapshot!(warning);
}

#[test]
fn test_sv_implicit_static_initializer_warning_readability() {
    let sv = r#"module Top;
    task automatic run();
        int count = 0;
        count = count + 1;
    endtask
    task run_static();
        int count = 0;
        count = count + 1;
    endtask
    initial begin
        run();
        run_static();
        $finish;
    end
endmodule
"#;
    let sim = Simulation::from_sv_sources(vec![(sv, Path::new("static_init.sv"))], "Top")
        .build()
        .unwrap();
    let warning = sim
        .warnings()
        .iter()
        .find(|w| w.to_string().contains("not declared `static`"))
        .expect("expected implicit_static_initializer warning");
    assert_snapshot!(render_diagnostic(warning));
}

#[test]
fn test_sv_unpacked_port_default_warning_readability() {
    let sv = r#"module Child (
    input  logic [7:0] a[2] = '{8'ha5, 8'h5a},
    output logic [7:0] y
);
    assign y = a[0];
endmodule

module Top (
    output logic [7:0] y
);
    Child c0 (.y(y));
endmodule
"#;
    let mut policy = DiagnosticPolicy::default();
    policy.set("unpacked_port_default", DiagnosticLevel::Warn);
    let sim = Simulator::from_sv_sources(vec![(sv, Path::new("ports.sv"))], "Top")
        .diagnostic_policy(policy)
        .build()
        .unwrap();
    let warning = sim
        .warnings()
        .iter()
        .find(|w| w.to_string().contains("unpacked input port"))
        .expect("expected unpacked_port_default warning");
    assert_snapshot!(render_diagnostic(warning));
}

#[test]
fn test_sv_standalone_generate_block_warning_readability() {
    let sv = r#"module Top (
    input  logic a,
    output logic y
);
    generate
        begin : blk
            assign y = a;
        end
    endgenerate
endmodule
"#;
    let mut policy = DiagnosticPolicy::default();
    policy.set("standalone_generate_block", DiagnosticLevel::Warn);
    let sim = Simulator::from_sv_sources(vec![(sv, Path::new("gen.sv"))], "Top")
        .diagnostic_policy(policy)
        .build()
        .unwrap();
    let warning = sim
        .warnings()
        .iter()
        .find(|w| w.to_string().contains("standalone generate block"))
        .expect("expected standalone_generate_block warning");
    assert_snapshot!(render_diagnostic(warning));
}

#[test]
fn test_sv_process_requires_simulation_error_readability() {
    let sv = r#"module Top (
    output logic y
);
    initial begin
        y = 1'b0;
        #10;
        y = 1'b1;
        $finish;
    end
endmodule
"#;
    let err = Simulator::from_sv_sources(vec![(sv, Path::new("tb.sv"))], "Top")
        .build()
        .unwrap_err()
        .to_string();
    assert_snapshot!(err);
}

#[test]
fn test_runtime_not_an_event_error_readability() {
    let code = r#"
        module Top (
            a: input  logic,
            y: output logic,
        ) {
            assign y = a;
        }
    "#;
    let mut sim = Simulator::builder(code, "Top").build().unwrap();
    let a = sim.signal("a");
    let err = sim.eval_comb();
    assert!(err.is_ok());
    let _ = a;
    let err = celox::SimulatorError::from(celox::RuntimeErrorCode::NotAnEvent("a".into()));
    assert_snapshot!(err.to_string());
}
