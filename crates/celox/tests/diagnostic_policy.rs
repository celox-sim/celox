use celox::{DiagnosticLevel, DiagnosticPolicy, Simulator, SimulatorErrorKind};

fn policy(code: &str, level: DiagnosticLevel) -> DiagnosticPolicy {
    let mut policy = DiagnosticPolicy::default();
    policy.set(code, level);
    policy
}

const VERYL_WARNING: &str = r#"
module Top (tmp: output logic<8>, out: output logic) {
    function write_outputs(first: output logic<8>, second: output logic<8>) -> logic {
        first = 8'd1;
        second = 8'd2;
        return 1'b1;
    }
    always_comb {
        tmp = 0;
        out = write_outputs(second: tmp, first: tmp) & 1'b1;
    }
}
"#;

#[test]
fn existing_warnings_can_be_suppressed_or_promoted() {
    let code = "unspecified_output_copy_order";
    let sim = Simulator::builder(VERYL_WARNING, "Top").build().unwrap();
    assert_eq!(sim.warnings().len(), 1);
    let sim = Simulator::builder(VERYL_WARNING, "Top")
        .diagnostic_policy(policy(code, DiagnosticLevel::Allow))
        .build()
        .unwrap();
    assert!(sim.warnings().is_empty());
    let error = Simulator::builder(VERYL_WARNING, "Top")
        .diagnostic_policy(policy(code, DiagnosticLevel::Error))
        .build()
        .err()
        .unwrap();
    assert!(matches!(
        error.kind(),
        SimulatorErrorKind::DiagnosticPolicy(_)
    ));
    assert!(error.to_string().contains(code));
}

#[test]
fn invalid_overrides_and_config_levels_fail() {
    for value in [
        "mixed_timescale",
        "=warn",
        "mixed_timescale=quiet",
        "foo-bar=allow",
    ] {
        assert!(
            DiagnosticPolicy::default().set_override(value).is_err(),
            "{value}"
        );
    }
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("celox.toml");
    std::fs::write(&config, "[diagnostics]\nmixed_timescale = 'quiet'\n").unwrap();
    assert!(
        DiagnosticPolicy::from_file(&config)
            .unwrap_err()
            .contains("quiet")
    );
}

mod sv {
    use super::*;
    use std::path::Path;

    const PLAIN: &str = "module Plain(output logic ok); assign ok = $timeunit() == -9 && $timeprecision() == -12; endmodule";
    const EXPLICIT: &str = "module Top(output logic ok); timeunit 10ns / 1ns; wire child_ok; Plain child(child_ok); assign ok = child_ok && $timeunit() == -8 && $timeprecision() == -9 && $timeprecision($root) == -12; endmodule";

    fn builder() -> celox::SimulatorBuilder<'static> {
        Simulator::from_sv_sources(
            vec![
                (PLAIN, Path::new("plain.sv")),
                (EXPLICIT, Path::new("top.sv")),
            ],
            "Top",
        )
    }

    #[test]
    fn mixed_timescales_warn_by_default_and_error_in_strict_mode() {
        let sim = builder().build().unwrap();
        assert_eq!(sim.warnings().len(), 1);
        let error = builder().strict(true).build().err().unwrap().to_string();
        assert!(error.contains("mixed explicit and default"), "{error}");
    }

    macro_rules! relaxed_backend {
        ($name:ident, $method:ident) => {
            #[test]
            fn $name() {
                for level in [DiagnosticLevel::Warn, DiagnosticLevel::Allow] {
                    let mut sim = builder()
                        .diagnostic_policy(policy("mixed_timescale", level))
                        .$method()
                        .unwrap();
                    assert_eq!(
                        sim.warnings().len(),
                        usize::from(level == DiagnosticLevel::Warn)
                    );
                    if let Some(warning) = sim.warnings().first() {
                        assert!(celox::render_diagnostic(warning).contains("mixed_timescale"));
                    }
                    sim.eval_comb().unwrap();
                    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
                }
            }
        };
    }
    relaxed_backend!(native_retains_timing_semantics, build_native);
    relaxed_backend!(cranelift_retains_timing_semantics, build_cranelift);
    relaxed_backend!(interpreter_retains_timing_semantics, build_interpreter);
    relaxed_backend!(wasm_retains_timing_semantics, build_wasm);

    #[test]
    fn suppressing_an_sv_warning_does_not_hide_a_different_error() {
        let source = "package P; function automatic int f(); $exit; return 2; endfunction localparam int N = f(); localparam int BAD = missing(); endpackage module Top(output int y); assign y = P::N; endmodule";
        let error = Simulator::from_sv_sources(vec![(source, Path::new("top.sv"))], "Top")
            .diagnostic_policy(policy("exit_outside_program", DiagnosticLevel::Allow))
            .build()
            .err()
            .unwrap();
        assert!(
            error.to_string().contains("`missing` is not declared"),
            "{error}"
        );
        assert!(error.warnings().is_empty(), "{error}");
    }

    /// A rendered diagnostic's text without the line wrapping of its frame.
    fn unwrapped(text: String) -> String {
        text.split_whitespace()
            .filter(|word| *word != "│")
            .collect::<Vec<_>>()
            .join(" ")
    }

    // IEEE 1800-2023 3.14.2.3: an error if some design elements declare a
    // time unit and precision and others do not. The error names the
    // elements without them; relaxed, each takes the default with a warning
    // that names it, as other simulators do.
    #[test]
    fn mixed_timescales_name_each_element_that_takes_the_default() {
        let package = "package P; localparam int N = 1; endpackage";
        let child = "module Child(output int t); initial #1 t = $time; endmodule";
        let top = "module Top(output int t, c); timeunit 10ns / 1ns; Child child(c); initial #1 t = $time; endmodule";
        let builder = || {
            celox::Simulation::from_sv_sources(
                vec![
                    (package, Path::new("p.sv")),
                    (child, Path::new("child.sv")),
                    (top, Path::new("top.sv")),
                ],
                "Top",
            )
        };
        let error = unwrapped(builder().strict(true).build().err().unwrap().to_string());
        assert!(
            error.contains("mixed explicit and default")
                && error.contains(
                    "`Child` declares no time unit or precision, `P` declares no time unit or precision"
                ),
            "{error}"
        );
        let mut sim = builder()
            .diagnostic_policy(policy("mixed_timescale", DiagnosticLevel::Warn))
            .build()
            .unwrap();
        let named: Vec<_> = sim
            .warnings()
            .iter()
            .filter_map(|warning| match warning {
                celox::CompilationWarning::SystemVerilog(celox::SvFrontendWarning {
                    kind:
                        celox::SvFrontendWarningKind::MixedTimescale {
                            element,
                            unit,
                            precision,
                        },
                    ..
                }) => Some((element.clone(), *unit, *precision, warning.to_string())),
                _ => None,
            })
            .collect();
        assert_eq!(
            named
                .iter()
                .map(|(e, u, p, _)| (e.as_str(), *u, *p))
                .collect::<Vec<_>>(),
            [("Child", true, true), ("P", true, true)]
        );
        assert!(
            named[0]
                .3
                .contains("design element `Child` declares no time unit or precision"),
            "{}",
            named[0].3
        );
        // The child's default 1 ns unit waits 1 ns; the top's 10 ns unit 10 ns,
        // both counted in the 1 ps global precision of the default.
        sim.run_until(1_000).unwrap();
        assert_eq!(sim.get(sim.signal("c")), 1u32.into());
        sim.run_until(10_000).unwrap();
        assert_eq!(sim.get(sim.signal("t")), 1u32.into());
    }

    // The error says which part each element lacks, and names an authored
    // element whatever its name.
    #[test]
    fn mixed_timescale_errors_name_what_each_element_lacks() {
        let error = Simulator::from_sv_sources(
            vec![(
                "module __celox_mine; timeunit 1ns; endmodule
                 module Top; timeunit 1ns / 1ps; __celox_mine m(); endmodule",
                Path::new("top.sv"),
            )],
            "Top",
        )
        .strict(true)
        .build()
        .err()
        .unwrap()
        .to_string();
        let error = unwrapped(error);
        assert!(
            error.contains("`__celox_mine` declares no time precision"),
            "{error}"
        );
    }

    #[test]
    fn mixed_language_interface_probes_use_the_same_policy() {
        let veryl = "module Top(a: input logic<8>, y: output logic<8>) { inst bus: $sv::Bus; assign bus.req = a; assign y = bus.rsp; }";
        let explicit = "module Unused; timeunit 1ns / 1ps; endmodule";
        let bus = "interface Bus; logic [7:0] req, rsp; assign rsp = req + 1; endinterface";
        let mut sim = Simulator::from_mixed_sources(
            vec![(veryl, Path::new("top.veryl"))],
            vec![
                (bus, Path::new("bus.sv")),
                (explicit, Path::new("explicit.sv")),
            ],
            "Top",
        )
        .diagnostic_policy(policy("mixed_timescale", DiagnosticLevel::Warn))
        .build()
        .unwrap();
        assert_eq!(
            sim.warnings()
                .iter()
                .filter(|warning| matches!(
                    warning,
                    celox::CompilationWarning::SystemVerilog(celox::SvFrontendWarning {
                        kind: celox::SvFrontendWarningKind::MixedTimescale { .. },
                        ..
                    })
                ))
                .count(),
            1
        );
        let a = sim.signal("a");
        sim.modify(|io| io.set(a, 8u8)).unwrap();
        assert_eq!(sim.get(sim.signal("y")), 9u8.into());
    }

    // A module declared more than once is an error; relaxed, the first
    // declaration is the module and the others are left out.
    #[test]
    fn duplicate_modules_use_the_first_declaration_when_relaxed() {
        let first = "module Leaf(output logic [7:0] y); assign y = 8'd1; endmodule
            module Top(output logic [7:0] y, z); Leaf a(y); Other b(z); endmodule";
        let second = "module Leaf(output logic [7:0] y); assign y = 8'd2; endmodule
            module Other(output logic [7:0] y); Leaf leaf(y); endmodule
            module Leaf(output logic [7:0] y); assign y = 8'd3; endmodule";
        let sources = || {
            vec![
                (first, Path::new("first.sv")),
                (second, Path::new("second.sv")),
            ]
        };
        let error = Simulator::from_sv_sources(sources(), "Top")
            .strict(true)
            .build()
            .err()
            .unwrap();
        assert!(
            error
                .to_string()
                .contains("Duplicate module declaration: Leaf"),
            "{error}"
        );
        for level in [DiagnosticLevel::Warn, DiagnosticLevel::Allow] {
            let mut sim = Simulator::from_sv_sources(sources(), "Top")
                .diagnostic_policy(policy("duplicate_module", level))
                .build()
                .unwrap();
            let reported = sim
                .warnings()
                .iter()
                .filter(|warning| {
                    matches!(
                        warning,
                        celox::CompilationWarning::SystemVerilog(celox::SvFrontendWarning {
                            kind: celox::SvFrontendWarningKind::DuplicateModule { name },
                            ..
                        }) if name == "Leaf"
                    )
                })
                .count();
            assert_eq!(reported, usize::from(level == DiagnosticLevel::Warn));
            assert_eq!(sim.get(sim.signal("y")), 1u8.into());
            assert_eq!(sim.get(sim.signal("z")), 1u8.into());
        }
    }

    // The first declaration is also the one whose interface ports are
    // planned and whose `default_nettype` applies; the implicit net `u`
    // the left-out declaration uses under `default_nettype none` is no
    // error.
    #[test]
    fn duplicate_modules_keep_the_first_ports_and_net_type() {
        let source = "`default_nettype wire
            interface bus; logic v; endinterface
            module Leaf(bus b, output logic y); assign t = b.v; assign y = t; endmodule
            `default_nettype none
            module Leaf(input wire logic x, output wire logic y); assign u = ~x; assign y = u; endmodule
            `default_nettype wire
            module \\Leaf (output logic y);
              `default_nettype none
              assign y = 1'b0;
            endmodule
            `default_nettype wire
            module Top(input logic v, output logic y);
              bus b();
              assign b.v = v;
              Leaf leaf(.b(b), .y(y));
            endmodule";
        let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("leaf.sv"))], "Top")
            .diagnostic_policy(policy("duplicate_module", DiagnosticLevel::Allow))
            .build()
            .unwrap();
        let v = sim.signal("v");
        for value in [0u8, 1] {
            sim.modify(|io| io.set(v, value)).unwrap();
            assert_eq!(sim.get(sim.signal("y")), value.into());
        }
    }

    /// A later declaration goes with the attribute instances in front of
    /// it (IEEE 1800-2023 A.1.2), also as the last item of a source, and a
    /// `macromodule` is the first declaration of its name as a `module` is,
    /// with the implicit-net setting of its own place.
    #[test]
    fn later_declarations_go_with_their_attributes_after_macromodules() {
        let source = "`default_nettype wire
            macromodule Leaf(input logic a, output logic y); assign t = a; assign y = t; endmodule
            `default_nettype none
            module Top(input logic a, output logic y); Leaf leaf(.a(a), .y(y)); endmodule
            (* keep = 1 *) (* note = \"second\" *)
            module Leaf(input logic a, output logic y); assign y = ~a; endmodule";
        let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("leaf.sv"))], "Top")
            .diagnostic_policy(policy("duplicate_module", DiagnosticLevel::Allow))
            .build()
            .unwrap_or_else(|error| panic!("{error}"));
        let a = sim.signal("a");
        for value in [0u8, 1] {
            sim.modify(|io| io.set(a, value)).unwrap();
            assert_eq!(sim.get(sim.signal("y")), value.into());
        }
    }

    /// The checks of a mixed Veryl and SystemVerilog design see the first
    /// declaration too: a later one whose body its source's settings make
    /// invalid is left out before any of them parse the source.
    #[test]
    fn mixed_designs_keep_the_first_declaration_of_a_module() {
        let sv = "module Leaf(input logic [7:0] a, output logic [7:0] b); assign b = a + 8'd1; endmodule
            `default_nettype none
            module Leaf(input logic [7:0] a, output logic [7:0] b); assign t = a; assign b = t; endmodule
            `default_nettype wire";
        let veryl = r#"
module Top (
    y: output logic<8>,
) {
    var a: logic<8>;
    assign a = 8'd7;
    inst leaf: $sv::Leaf (a, b: y);
}
"#;
        let mut sim = Simulator::builder(veryl, "Top")
            .with_sv_sources(vec![(sv, Path::new("leaf.sv"))])
            .diagnostic_policy(policy("duplicate_module", DiagnosticLevel::Allow))
            .build()
            .unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(sim.get(sim.signal("y")), 8u8.into());
    }

    #[test]
    fn relaxed_timescales_still_reject_invalid_precision() {
        let source = "module Top; timeunit 1ps / 1ns; endmodule";
        assert!(
            Simulator::from_sv_sources(vec![(source, Path::new("top.sv"))], "Top")
                .diagnostic_policy(policy("mixed_timescale", DiagnosticLevel::Allow))
                .build()
                .is_err()
        );
    }
}

#[test]
fn strict_mode_promotes_recoverable_diagnostics_and_explicit_overrides_win() {
    use std::path::Path;
    const SV: &str = "module Top(input logic en, input logic [7:0] d, output logic [7:0] q); always_comb if(en) q=d; endmodule";
    let build = || Simulator::from_sv_sources(vec![(SV, Path::new("latch.sv"))], "Top");
    // Default: warning, and the latch still simulates.
    let mut sim = build().build_interpreter().unwrap();
    assert_eq!(sim.warnings().len(), 1);
    let en = sim.signal("en");
    let d = sim.signal("d");
    sim.modify(|io| {
        io.set(en, 1u8);
        io.set(d, 7u8);
    })
    .unwrap();
    assert_eq!(sim.get(sim.signal("q")), 7u8.into());
    // Strict: the same diagnostic is an error.
    let error = build().strict(true).build_interpreter().unwrap_err();
    assert!(error.to_string().contains("inferred_latch"), "{error}");
    // An explicit per-code level wins over strict mode.
    for policy_first in [true, false] {
        let builder = if policy_first {
            build()
                .diagnostic_policy(policy("inferred_latch", DiagnosticLevel::Warn))
                .strict(true)
        } else {
            build()
                .strict(true)
                .diagnostic_policy(policy("inferred_latch", DiagnosticLevel::Warn))
        };
        let sim = builder.build_interpreter().unwrap();
        assert_eq!(sim.warnings().len(), 1);
    }
    // Strict can also come from the policy value itself.
    let error = build()
        .diagnostic_policy(DiagnosticPolicy::default().strict(true))
        .build_interpreter()
        .unwrap_err();
    assert!(error.to_string().contains("inferred_latch"), "{error}");
    // Applying a per-code policy after strict(true) keeps strict mode
    // for the codes it does not list.
    let error = build()
        .strict(true)
        .diagnostic_policy(policy("mixed_timescale", DiagnosticLevel::Allow))
        .build_interpreter()
        .unwrap_err();
    assert!(error.to_string().contains("inferred_latch"), "{error}");
}

#[test]
fn sv_and_mixed_compile_entry_points_apply_the_diagnostic_policy() {
    use std::path::Path;
    const SV: &str = "module Top(input logic en, input logic [7:0] d, output logic [7:0] q); always_comb if(en) q=d; endmodule";
    let compile_sv = |policy: &DiagnosticPolicy| {
        celox::compile_sv_to_sir_with_diagnostic_policy(
            &[(SV, Path::new("latch.sv"))],
            "Top",
            &[],
            &[],
            false,
            &celox::TraceOptions::default(),
            None,
            None,
            None,
            None,
            &[],
            &celox::OptimizeOptions::default(),
            policy,
        )
    };
    let (_, warnings) = compile_sv(&DiagnosticPolicy::default()).unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let error = compile_sv(&DiagnosticPolicy::default().strict(true)).unwrap_err();
    assert!(error.to_string().contains("inferred_latch"), "{error}");

    let veryl = "module Top(en: input logic, d: input logic<8>, q: output logic<8>) { inst dut: $sv::Latch(en,d,q); }";
    let sv_latch = SV.replace("Top", "Latch");
    let compile_mixed = |policy: &DiagnosticPolicy| {
        celox::compile_mixed_to_sir_with_diagnostic_policy(
            &[(veryl, Path::new("top.veryl"))],
            &[(&sv_latch, Path::new("latch.sv"))],
            "Top",
            &[],
            &[],
            false,
            &celox::TraceOptions::default(),
            None,
            None,
            None,
            None,
            &[],
            &celox::OptimizeOptions::default(),
            policy,
        )
    };
    let (_, warnings) = compile_mixed(&DiagnosticPolicy::default()).unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let error = compile_mixed(&DiagnosticPolicy::default().strict(true)).unwrap_err();
    assert!(error.to_string().contains("inferred_latch"), "{error}");
}

#[test]
fn initial_writes_to_always_ff_targets_warn_and_still_simulate() {
    for event in ["clk", "(clk & en)"] {
        let source = format!(
            r#"module Top(output bit [7:0] q);
                timeunit 1ps / 1ps;
                bit clk, en;
                initial begin q = 4; q = 5; en = 1; #1 clk = 1; end
                always_ff @(posedge {event}) q <= q + 1;
            endmodule"#
        );
        let build = || {
            celox::Simulation::from_sv_sources(
                vec![(source.as_str(), std::path::Path::new("initial_ff.sv"))],
                "Top",
            )
        };
        let mut sim = build().build().unwrap();
        assert_eq!(sim.warnings().len(), 1, "{event}: {:?}", sim.warnings());
        let warning = celox::render_diagnostic(&sim.warnings()[0]);
        assert!(warning.contains("multiple_always_ff_drivers"), "{warning}");
        let q = sim.signal("q");
        sim.run_until(0).unwrap();
        assert_eq!(sim.get(q), 5u8.into());
        sim.run_until(1).unwrap();
        assert_eq!(sim.get(q), 6u8.into());

        let error = build().strict(true).build().err().unwrap().to_string();
        assert!(error.contains("multiple_always_ff_drivers"), "{error}");
        let allowed = build()
            .diagnostic_policy(policy("multiple_always_ff_drivers", DiagnosticLevel::Allow))
            .build()
            .unwrap();
        assert!(allowed.warnings().is_empty());
    }
}

#[test]
fn initial_writes_respect_always_ff_slices_and_array_elements() {
    for (target, expected) in [
        ("q[0]", 0),
        ("q[1]", 1),
        ("mem[0]", 0),
        ("mem[1]", 1),
        ("{q[1], mem[1]}", 2),
    ] {
        let source = format!(
            r#"module Top(input bit clk, output bit [1:0] q, output wire y);
                bit mem [2];
                bit ordinary;
                initial begin {target} = 1; ordinary = 1; end
                always @(posedge clk) ordinary <= 0;
                always_ff @(posedge clk) begin q[1] <= ordinary; mem[1] <= q[1]; end
                assign y = mem[1];
            endmodule"#
        );
        let sim = celox::Simulation::from_sv_sources(
            vec![(&source, std::path::Path::new("initial_slice.sv"))],
            "Top",
        )
        .build()
        .unwrap();
        assert_eq!(
            sim.warnings().len(),
            expected,
            "{target}: {:?}",
            sim.warnings()
        );
    }
}

#[test]
fn overlapping_always_ff_memories_require_explicit_relaxation() {
    const SOURCE: &str = r#"module Top(input bit a, b, input bit[1:0] x, y,
      output wire[7:0] q);
      logic[7:0] mem[4];
      always_ff @(posedge a) mem[x] <= 8'h12;
      always_ff @(posedge b) mem[y] <= 8'h34;
      assign q=mem[0];
    endmodule"#;
    let build = |level| {
        celox::Simulation::from_sv_sources(
            vec![(SOURCE, std::path::Path::new("shared_ff_memory.sv"))],
            "Top",
        )
        .diagnostic_policy(policy("multiple_always_ff_drivers", level))
        .build_cranelift()
    };
    let error = build(DiagnosticLevel::Error).err().unwrap().to_string();
    assert!(error.contains("multiple variable drivers"), "{error}");
    for level in [DiagnosticLevel::Warn, DiagnosticLevel::Allow] {
        let sim = build(level).unwrap();
        assert_eq!(
            sim.warnings().len(),
            usize::from(level == DiagnosticLevel::Warn)
        );
    }
    let sim = celox::Simulation::from_sv_sources(
        vec![(SOURCE, std::path::Path::new("shared_ff_memory.sv"))],
        "Top",
    )
    .build_cranelift()
    .unwrap();
    assert_eq!(sim.warnings().len(), 1);
    let error = celox::Simulation::from_sv_sources(
        vec![(SOURCE, std::path::Path::new("shared_ff_memory.sv"))],
        "Top",
    )
    .strict(true)
    .build_cranelift()
    .err()
    .unwrap()
    .to_string();
    assert!(error.contains("multiple variable drivers"), "{error}");
}

mod inferred_latch {
    use super::*;
    use miette::Diagnostic;
    use std::path::Path;

    const VERYL: &str = "module Top(en: input logic, d: input logic<8>, q: output logic<8>, t: output logic<8>) { always_comb { t = d; if en { q = d; } } }";
    const SV: &str = "module Top(input logic en, input logic [7:0] d, output logic [7:0] q, t); always_comb begin t=d; if(en) q=d; end endmodule";

    fn veryl() -> celox::SimulatorBuilder<'static> {
        Simulator::builder(VERYL, "Top")
    }

    fn assert_behavior<B: celox::SimBackend>(mut sim: Simulator<B>, level: DiagnosticLevel) {
        assert_eq!(
            sim.warnings().len(),
            usize::from(level == DiagnosticLevel::Warn),
            "{:?}",
            sim.warnings()
        );
        if let Some(warning) = sim.warnings().first() {
            assert_eq!(warning.code().unwrap().to_string(), "inferred_latch");
            let rendered = celox::render_diagnostic(warning);
            assert!(rendered.contains("if"), "{rendered}");
        }
        let en = sim.signal("en");
        let d = sim.signal("d");
        let q = sim.signal("q");
        sim.modify(|io| {
            io.set(en, 1u8);
            io.set(d, 7u8);
        })
        .unwrap();
        assert_eq!(sim.get(q), 7u8.into());
        sim.modify(|io| io.set(d, 13u8)).unwrap();
        assert_eq!(sim.get(q), 13u8.into());
        sim.modify(|io| {
            io.set(en, 0u8);
            io.set(d, 99u8);
        })
        .unwrap();
        sim.eval_comb().unwrap();
        assert_eq!(sim.get(q), 13u8.into());
    }

    macro_rules! backend {
        ($name:ident, $method:ident) => {
            #[test]
            fn $name() {
                for level in [DiagnosticLevel::Warn, DiagnosticLevel::Allow] {
                    assert_behavior(
                        veryl()
                            .diagnostic_policy(policy("inferred_latch", level))
                            .$method()
                            .unwrap(),
                        level,
                    );
                    assert_behavior(
                        Simulator::from_sv_sources(vec![(SV, Path::new("latch.sv"))], "Top")
                            .diagnostic_policy(policy("inferred_latch", level))
                            .$method()
                            .unwrap(),
                        level,
                    );
                }
            }
        };
    }
    backend!(interpreter, build_interpreter);
    backend!(native, build_native);
    backend!(cranelift, build_cranelift);
    backend!(wasm, build_wasm);
    backend!(tiered, build_tiered);

    #[test]
    fn default_and_explicit_error_report_the_diagnostic_code() {
        // The default is a warning; strict mode and an explicit error
        // level both report the diagnostic code as an error.
        assert_behavior(veryl().build_interpreter().unwrap(), DiagnosticLevel::Warn);
        for level in [None, Some(DiagnosticLevel::Error)] {
            let mut builder = veryl().strict(level.is_none());
            if let Some(level) = level {
                builder = builder.diagnostic_policy(policy("inferred_latch", level));
            }
            let error = builder.build_interpreter().unwrap_err();
            assert!(
                matches!(error.kind(), SimulatorErrorKind::DiagnosticPolicy(_)),
                "{error}"
            );
            assert!(error.to_string().contains("inferred_latch"), "{error}");
            {
                let error = Simulator::from_sv_sources(vec![(SV, Path::new("latch.sv"))], "Top")
                    .diagnostic_policy(policy("inferred_latch", DiagnosticLevel::Error))
                    .build_interpreter()
                    .unwrap_err();
                assert!(error.to_string().contains("inferred_latch"), "{error}");
            }
        }
    }

    #[test]
    fn explicit_policy_wins_over_shorthand_in_both_setter_orders() {
        for level in [
            DiagnosticLevel::Error,
            DiagnosticLevel::Warn,
            DiagnosticLevel::Allow,
        ] {
            for flag in [false, true] {
                for policy_first in [false, true] {
                    let builder = if policy_first {
                        veryl()
                            .diagnostic_policy(policy("inferred_latch", level))
                            .allow_inferred_latches(flag)
                    } else {
                        veryl()
                            .allow_inferred_latches(flag)
                            .diagnostic_policy(policy("inferred_latch", level))
                    };
                    let result = builder.build_interpreter();
                    if level == DiagnosticLevel::Error {
                        assert!(result.unwrap_err().to_string().contains("inferred_latch"));
                    } else {
                        assert_behavior(result.unwrap(), level);
                    }
                }
            }
        }
        assert_behavior(
            veryl()
                .allow_inferred_latches(true)
                .build_interpreter()
                .unwrap(),
            DiagnosticLevel::Allow,
        );
    }

    #[test]
    fn complete_combinational_assignments_do_not_warn() {
        let source = "module Top(en: input logic, d: input logic<8>, q: output logic<8>) { always_comb { if en { q = d; } else { q = 0; } } }";
        let sim = Simulator::builder(source, "Top")
            .diagnostic_policy(policy("inferred_latch", DiagnosticLevel::Warn))
            .build_interpreter()
            .unwrap();
        assert!(sim.warnings().is_empty(), "{:?}", sim.warnings());
    }

    #[test]
    fn explicit_and_wildcard_latches_do_not_emit_inferred_diagnostics() {
        for keyword in ["always_latch", "always @*"] {
            let source = format!(
                "module Top(input logic en,d, output logic q); {keyword} if(en) q=d; endmodule"
            );
            let sim =
                Simulator::from_sv_sources(vec![(source.as_str(), Path::new("latch.sv"))], "Top")
                    .build_interpreter()
                    .unwrap();
            assert!(sim.warnings().is_empty());
        }
    }

    #[test]
    fn relaxation_does_not_hide_nba_or_continuous_feedback_errors() {
        for level in [DiagnosticLevel::Warn, DiagnosticLevel::Allow] {
            for source in [
                "module Top(input logic en,d, output logic q); always_latch if(en) q<=d; endmodule",
                "module Top(input logic en, output logic q); assign q=q^en; endmodule",
            ] {
                assert!(
                    Simulator::from_sv_sources(vec![(source, Path::new("bad.sv"))], "Top")
                        .diagnostic_policy(policy("inferred_latch", level))
                        .build_interpreter()
                        .is_err()
                );
            }
        }
    }
    #[test]
    fn state_reading_processes_use_the_same_latch_diagnostic() {
        let source = "module Top(input logic en, output logic [7:0] q); always_comb if(en) q=$time; endmodule";
        let builder =
            || Simulator::from_sv_sources(vec![(source, Path::new("state_latch.sv"))], "Top");
        assert!(
            builder()
                .strict(true)
                .build_interpreter()
                .unwrap_err()
                .to_string()
                .contains("inferred_latch")
        );
        for level in [DiagnosticLevel::Warn, DiagnosticLevel::Allow] {
            let sim = builder()
                .diagnostic_policy(policy("inferred_latch", level))
                .build_interpreter()
                .unwrap();
            assert_eq!(
                sim.warnings().len(),
                usize::from(level == DiagnosticLevel::Warn)
            );
        }
        assert_eq!(builder().build_interpreter().unwrap().warnings().len(), 1);
        for body in [
            "q=$time;",
            "if(en) q=$time; else q=0;",
            "if(1) q=$time;",
            "q[3:0]=$time; q[7:4]=$time;",
        ] {
            let source = format!(
                "module Top(input logic en, output logic [7:0] q); always_comb begin {body} end endmodule"
            );
            let sim = Simulator::from_sv_sources(
                vec![(source.as_str(), Path::new("complete_state.sv"))],
                "Top",
            )
            .diagnostic_policy(policy("inferred_latch", DiagnosticLevel::Warn))
            .build_interpreter()
            .unwrap();
            assert!(sim.warnings().is_empty(), "{body}: {:?}", sim.warnings());
        }
    }

    #[test]
    fn static_block_locals_participate_in_latch_diagnostics() {
        for body in [
            "int t; if(a) t=5; y=a ? t : 0;",
            // State-reading processes bypass symbolic comb lowering entirely.
            "int t; if(a) t=5; y=$time+t;",
        ] {
            let source = format!(
                "module Top(input logic a, output logic [7:0] y); always_comb begin {body} end endmodule"
            );
            let builder = || {
                Simulator::from_sv_sources(
                    vec![(source.as_str(), Path::new("static_latch.sv"))],
                    "Top",
                )
            };
            assert!(
                builder()
                    .strict(true)
                    .build_interpreter()
                    .expect_err(body)
                    .to_string()
                    .contains("inferred_latch"),
                "{body}"
            );
            assert_eq!(
                builder().build_interpreter().unwrap().warnings().len(),
                1,
                "{body}"
            );
            for level in [DiagnosticLevel::Warn, DiagnosticLevel::Allow] {
                let sim = builder()
                    .diagnostic_policy(policy("inferred_latch", level))
                    .build_interpreter()
                    .unwrap();
                assert_eq!(
                    sim.warnings().len(),
                    usize::from(level == DiagnosticLevel::Warn),
                    "{body}: {:?}",
                    sim.warnings()
                );
            }
        }
        for body in [
            // A static local whose entry value is never observed is safely
            // represented as an initialized activation-local temporary.
            "int t; if(a) t=5; y=$time;",
            "automatic int t; if(a) t=5; y=a ? t : 0;",
            "automatic int t; if(a) t=5; y=$time;",
            "int t; if(a) t=5; else t=0; y=$time+t;",
        ] {
            let source = format!(
                "module Top(input logic a, output logic [7:0] y); always_comb begin {body} end endmodule"
            );
            let sim = Simulator::from_sv_sources(
                vec![(source.as_str(), Path::new("complete_local.sv"))],
                "Top",
            )
            .diagnostic_policy(policy("inferred_latch", DiagnosticLevel::Warn))
            .build_interpreter()
            .unwrap();
            assert!(sim.warnings().is_empty(), "{body}: {:?}", sim.warnings());
        }
    }

    #[test]
    fn complete_nonzero_lsb_state_reading_slice_does_not_warn() {
        let source = "module Top(input logic en, output logic [7:0] q); always_comb if(en) q[7:4]=$time; else q[7:4]=0; endmodule";
        for level in [DiagnosticLevel::Error, DiagnosticLevel::Warn] {
            let sim =
                Simulator::from_sv_sources(vec![(source, Path::new("complete_slice.sv"))], "Top")
                    .diagnostic_policy(policy("inferred_latch", level))
                    .build_interpreter()
                    .unwrap();
            assert!(sim.warnings().is_empty(), "{:?}", sim.warnings());
        }
    }

    // IEEE 1800-2023 9.2.2.2.1 excludes written expressions from implicit
    // sensitivity. A procedural read of previous q is state, not an endlessly
    // retriggering continuous-assignment feedback loop.
    fn assert_complete_read_before_write_activation<B: celox::SimBackend>(
        mut sim: Simulator<B>,
        level: DiagnosticLevel,
    ) {
        assert_eq!(
            sim.warnings().len(),
            usize::from(level == DiagnosticLevel::Warn)
        );
        let en = sim.signal("en");
        let q = sim.signal("q");
        for (input, expected) in [(0u8, 0u8), (1, 1), (0, 1), (1, 0)] {
            sim.modify(|io| io.set(en, input)).unwrap();
            assert_eq!(sim.get(q), expected.into());
            sim.eval_comb().unwrap();
            sim.eval_comb().unwrap();
            assert_eq!(sim.get(q), expected.into());
        }
    }

    #[test]
    fn complete_procedural_read_before_write_is_recoverable_state() {
        let source = "module Top(input logic en, output logic q); always_comb q=q^en; endmodule";
        let builder =
            || Simulator::from_sv_sources(vec![(source, Path::new("procedural_state.sv"))], "Top");
        let error = builder()
            .strict(true)
            .build_interpreter()
            .unwrap_err()
            .to_string();
        assert!(error.contains("inferred_latch"), "{error}");
        assert_complete_read_before_write_activation(
            builder().build_interpreter().unwrap(),
            DiagnosticLevel::Warn,
        );
        for level in [DiagnosticLevel::Warn, DiagnosticLevel::Allow] {
            assert_complete_read_before_write_activation(
                builder()
                    .diagnostic_policy(policy("inferred_latch", level))
                    .build_interpreter()
                    .unwrap(),
                level,
            );
            assert_complete_read_before_write_activation(
                builder()
                    .diagnostic_policy(policy("inferred_latch", level))
                    .build_native()
                    .unwrap(),
                level,
            );
            assert_complete_read_before_write_activation(
                builder()
                    .diagnostic_policy(policy("inferred_latch", level))
                    .build_cranelift()
                    .unwrap(),
                level,
            );
            assert_complete_read_before_write_activation(
                builder()
                    .diagnostic_policy(policy("inferred_latch", level))
                    .build_wasm()
                    .unwrap(),
                level,
            );
        }
    }

    #[test]
    fn complete_state_reading_array_assignments_do_not_warn() {
        let source = "module Top(output logic [7:0] q); logic [7:0] a[2]; always_comb begin a[0]=$time; a[1]=$time; end assign q=a[0]; endmodule";
        let sim = Simulator::from_sv_sources(vec![(source, Path::new("state_array.sv"))], "Top")
            .diagnostic_policy(policy("inferred_latch", DiagnosticLevel::Warn))
            .build_interpreter()
            .unwrap();
        assert!(sim.warnings().is_empty(), "{:?}", sim.warnings());
    }

    #[test]
    fn an_authored_process_warns_once_across_instances() {
        let source = "module Latch(input logic en,d, output logic q); always_comb if(en) q=d; endmodule module Top(input logic en,d, output logic a,b); Latch u(en,d,a); Latch v(en,d,b); endmodule";
        let sim = Simulator::from_sv_sources(vec![(source, Path::new("instances.sv"))], "Top")
            .diagnostic_policy(policy("inferred_latch", DiagnosticLevel::Warn))
            .build_interpreter()
            .unwrap();
        assert_eq!(sim.warnings().len(), 1, "{:?}", sim.warnings());
        let source = "module Latch(en: input logic, d: input logic, q: output logic) { always_comb { if en { q = d; } } } module Top(en: input logic, d: input logic, a: output logic, b: output logic) { inst u: Latch(en,d,q:a); inst v: Latch(en,d,q:b); }";
        let sim = Simulator::builder(source, "Top")
            .diagnostic_policy(policy("inferred_latch", DiagnosticLevel::Warn))
            .build_interpreter()
            .unwrap();
        assert_eq!(sim.warnings().len(), 1, "{:?}", sim.warnings());
    }

    #[test]
    fn out_of_bounds_state_writes_do_not_expand_diagnostic_masks() {
        let source = "module Top(output logic [7:0] q); logic [7:0] a[2]; always_comb begin q=$time; a[-1]=$time; a[2147483647]=$time; end endmodule";
        // Invalid unpacked writes are ignored (IEEE 1800-2023 7.4.5).
        // Their offsets must not enlarge coverage masks or create a latch.
        for level in [DiagnosticLevel::Error, DiagnosticLevel::Warn] {
            let sim = Simulator::from_sv_sources(vec![(source, Path::new("oob_state.sv"))], "Top")
                .diagnostic_policy(policy("inferred_latch", level))
                .build_interpreter()
                .unwrap();
            assert!(sim.warnings().is_empty(), "{:?}", sim.warnings());
        }
    }
}

#[test]
fn interface_array_queries_require_a_recoverable_diagnostic_override() {
    use std::path::Path;
    let source = "interface Lane; logic v; endinterface module Top(output wire [7:0] y); Lane lanes[3:2](); assign y=$size(lanes); endmodule";
    let build =
        || Simulator::from_sv_sources(vec![(source, Path::new("size_extension.sv"))], "Top");
    let mut sim = build().build_cranelift().unwrap();
    assert_eq!(sim.get(sim.signal("y")), 2u8.into());
    assert_eq!(sim.warnings().len(), 1);
    let error = build().strict(true).build_cranelift().err().unwrap();
    assert!(
        matches!(error.kind(), SimulatorErrorKind::DiagnosticPolicy(_)),
        "{error}"
    );
    assert!(
        error.to_string().contains("interface_array_query"),
        "{error}"
    );
    for level in [DiagnosticLevel::Warn, DiagnosticLevel::Allow] {
        let mut sim = build()
            .diagnostic_policy(policy("interface_array_query", level))
            .build_cranelift()
            .unwrap();
        assert_eq!(sim.get(sim.signal("y")), 2u8.into());
        assert_eq!(
            sim.warnings().len(),
            usize::from(level == DiagnosticLevel::Warn)
        );
        if let Some(warning) = sim.warnings().first() {
            let rendered = celox::render_diagnostic(warning);
            assert!(rendered.contains("size_extension.sv"), "{rendered}");
        }
    }
}

#[test]
fn interface_array_extension_keeps_interfaces_out_of_data_expressions() {
    use std::path::Path;
    for expression in [
        "$bits(lanes)",
        "$left(lanes)",
        "$size(lanes[0])",
        "$size(lanes,missing)",
        "$size(lanes,dim)",
        "lanes",
    ] {
        let source = format!(
            "interface Lane; logic v; endinterface module Top(input int dim,output wire [31:0] y); Lane lanes[2](); assign y={expression}; endmodule"
        );
        assert!(
            Simulator::from_sv_sources(vec![(&source, Path::new("bad_interface_query.sv"))], "Top")
                .diagnostic_policy(policy("interface_array_query", DiagnosticLevel::Allow))
                .build_cranelift()
                .is_err(),
            "{expression}"
        );
    }
}

#[test]
fn interface_array_query_warning_survives_a_later_analysis_error() {
    use std::path::Path;
    let source = "interface Lane; logic v; endinterface module Top(output wire y); Lane lanes[2](); localparam N=$size(lanes); assign y=missing; endmodule";
    let error = Simulator::from_sv_sources(vec![(source, Path::new("later_error.sv"))], "Top")
        .diagnostic_policy(policy("interface_array_query", DiagnosticLevel::Warn))
        .build_cranelift()
        .err()
        .unwrap();
    assert!(error.to_string().contains("missing"), "{error}");
    assert_eq!(error.warnings().len(), 1, "{error}");
}

#[test]
fn interface_array_query_policy_covers_formals_and_generated_scopes() {
    use std::path::Path;
    for source in [
        "interface Lane; logic v; endinterface module Reader(Lane ports[2],output wire [7:0] y); assign y=$size(ports); endmodule module Top(output wire [7:0] y); Lane lanes[2](); Reader r(.ports(lanes),.y(y)); endmodule",
        "interface Lane; logic v; endinterface module Top(output wire [7:0] y); if(1) begin: bank Lane lanes[2](); assign y=$size(lanes); end endmodule",
        "interface Lane; logic v; endinterface module Top(output wire [7:0] y); Lane lanes[2](); function automatic int count(); return $size(lanes); endfunction assign y=count(); endmodule",
    ] {
        let error = Simulator::from_sv_sources(vec![(source, Path::new("query_scope.sv"))], "Top")
            .strict(true)
            .build_cranelift()
            .err()
            .unwrap();
        assert!(
            error.to_string().contains("interface_array_query"),
            "{error}"
        );
        let mut sim =
            Simulator::from_sv_sources(vec![(source, Path::new("query_scope.sv"))], "Top")
                .diagnostic_policy(policy("interface_array_query", DiagnosticLevel::Allow))
                .build_cranelift()
                .unwrap();
        assert_eq!(sim.get(sim.signal("y")), 2u8.into());
    }
}

#[test]
fn invalid_interface_array_query_dimensions_return_integer_unknowns() {
    use std::path::Path;
    let source = "interface Lane; logic v; endinterface module Top(output wire [31:0] zero,extra,output wire [63:0] wide); Lane lanes[2](); assign zero=$size(lanes,0); assign extra=$size(lanes,2); assign wide=$size(lanes,2); endmodule";
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("query_rank.sv"))], "Top")
        .four_state(true)
        .diagnostic_policy(policy("interface_array_query", DiagnosticLevel::Allow))
        .build_cranelift()
        .unwrap();
    let wide = sim.signal("wide");
    assert_eq!(sim.get_four_state(wide), (u64::MAX.into(), u64::MAX.into()));
    for name in ["zero", "extra"] {
        let signal = sim.signal(name);
        assert_eq!(
            sim.get_four_state(signal),
            (u32::MAX.into(), u32::MAX.into())
        );
    }
}

#[test]
fn unindexed_interface_array_parameters_have_a_located_recoverable_diagnostic() {
    use std::path::Path;
    let source = "interface Bus #(parameter WIDTH=8); logic [WIDTH-1:0] v; endinterface
        module Top(output wire [31:0] q); Bus #(13) bus[5:4](); assign q=bus.WIDTH; endmodule";
    let build =
        || Simulator::from_sv_sources(vec![(source, Path::new("array_parameter.sv"))], "Top");
    let mut sim = build().build_cranelift().unwrap();
    assert_eq!(sim.get(sim.signal("q")), 13u8.into());
    assert_eq!(sim.warnings().len(), 1);
    let error = build().strict(true).build_cranelift().err().unwrap();
    assert!(
        matches!(error.kind(), SimulatorErrorKind::DiagnosticPolicy(_)),
        "{error}"
    );
    assert!(
        error.to_string().contains("interface_array_parameter"),
        "{error}"
    );
    for level in [DiagnosticLevel::Warn, DiagnosticLevel::Allow] {
        let mut sim = build()
            .diagnostic_policy(policy("interface_array_parameter", level))
            .build_cranelift()
            .unwrap();
        assert_eq!(sim.get(sim.signal("q")), 13u8.into());
        assert_eq!(
            sim.warnings().len(),
            usize::from(level == DiagnosticLevel::Warn)
        );
        if let Some(warning) = sim.warnings().first() {
            let rendered = celox::render_diagnostic(warning);
            assert!(rendered.contains("array_parameter.sv"), "{rendered}");
            assert!(rendered.contains("bus[5]"), "{rendered}");
        }
    }
}

#[test]
fn unindexed_interface_parameter_lookup_respects_lexical_shadowing() {
    use std::path::Path;
    let source = "interface Bus #(parameter WIDTH=13); endinterface
        module Top(output wire [31:0] q);
        Bus bus[2]();
        typedef struct packed {logic [7:0] WIDTH;} Word;
        function automatic int f(input Word bus); return bus.WIDTH; endfunction
        localparam VALUE=f(8'd42); assign q=VALUE; endmodule";
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("shadowed_bus.sv"))], "Top")
        .build_cranelift()
        .unwrap();
    assert_eq!(sim.get(sim.signal("q")), 42u8.into());
    assert!(sim.warnings().is_empty());
}

#[test]
fn unindexed_interface_parameters_resolve_inside_indexed_generate_paths() {
    use std::path::Path;
    let source = "interface Bus #(parameter WIDTH=8); endinterface
        module Top(output wire [31:0] q);
        for(genvar i=0;i<2;i=i+1) begin:g Bus #(10+i) bus[5:4](); end
        assign q=g[1].bus.WIDTH; endmodule";
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("generated_bus.sv"))], "Top")
        .diagnostic_policy(policy("interface_array_parameter", DiagnosticLevel::Warn))
        .build_cranelift()
        .unwrap();
    assert_eq!(sim.get(sim.signal("q")), 11u8.into());
    assert_eq!(sim.warnings().len(), 1);
}

#[test]
fn implicit_static_initializer_warns_by_default_and_errors_in_strict_mode() {
    use std::path::Path;
    let source = "module Top(output int y); initial begin int x = 1; y = x; end endmodule";
    let build = || {
        celox::Simulation::from_sv_sources(vec![(source, Path::new("implicit_static.sv"))], "Top")
    };
    let sim = build().build().unwrap();
    assert_eq!(sim.warnings().len(), 1);
    assert!(celox::render_diagnostic(&sim.warnings()[0]).contains("implicit_static_initializer"));
    let error = build().strict(true).build().err().unwrap().to_string();
    assert!(error.contains("implicit_static_initializer"), "{error}");
    let sim = build()
        .diagnostic_policy(policy(
            "implicit_static_initializer",
            DiagnosticLevel::Allow,
        ))
        .build()
        .unwrap();
    assert!(sim.warnings().is_empty());
}

#[test]
fn systemverilog_extensions_warn_by_default_and_error_in_strict_mode() {
    use miette::Diagnostic;
    use std::path::Path;

    for (code, source, count) in [
        (
            "const_ref_port",
            "module Read(const ref int a, b); endmodule
             module Legacy(a, b); const ref int a, b; endmodule
             module Top;
                int x, y;
                Read first(x, y), second(y, x);
                Legacy third(x, y);
             endmodule",
            2,
        ),
        (
            "packed_to_unpacked_assignment",
            "module Child(input logic [7:0] data[2], output wire [15:0] packed_data);
                assign packed_data = {data[0], data[1]};
             endmodule
             module Top;
                logic [7:0] data[2] = '0;
                wire [7:0] other[2];
                wire [7:0] port_out[2];
                wire [15:0] packed_data = 16'h1234;
                wire [31:0] distributed = 32'h1234_5678;
                assign other = packed_data;
                Child child(.data(16'h1234), .packed_data(port_out));
                Child instances[1:0](.data(distributed), .packed_data());
                initial begin
                    static logic [7:0] local_data[2] = 'x;
                    data <= (16'h5678);
                    data = {16'h9abc};
                end
             endmodule",
            8,
        ),
        (
            "nonstandard_force_target",
            "module Child; logic [3:0] value; endmodule
             module Top;
                Child child();
                logic [7:0] data[2];
                struct packed {logic [3:0] field; logic flag;} word;
                wire [7:0] net_data[2];
                initial begin
                    force child.value[1] = 1'b1;
                    release child.value[1];
                    force word.field = 4'hf;
                    force data[0][3:1] = 3'b111;
                    release net_data[0];
                end
             endmodule",
            5,
        ),
        (
            "standalone_generate_block",
            "module Top;
                generate
                    begin : outer
                        begin : inner
                            wire x = 1;
                        end
                    end
                    if (1) begin : standard end
                    for (genvar i = 0; i < 2; i++) begin : loop_scope
                        begin : repeated end
                    end
                endgenerate
             endmodule",
            3,
        ),
        (
            "isunbounded_literal",
            "package Limits; localparam bit B = $isunbounded(8193'h1); endpackage
             module Top; parameter U = $; parameter N = 3;
                localparam bit L = $isunbounded(-1);
                initial begin
                    if (Limits::B || L || $isunbounded('x) || $isunbounded(N) || !$isunbounded(U))
                        $fatal(1, \"boundedness\");
                end
             endmodule",
            3,
        ),
        (
            "vector_strength_format",
            r#"module Top;
                wire [3:0] net;
                assign (pull1, strong0) net = 4'b0110;
                initial #1 $display("%v", net);
             endmodule"#,
            1,
        ),
        (
            "initial_random_seed_query",
            r#"package Test;
                class Report;
                    function string show();
                        return $sformatf("seed=%0d", $get_initial_random_seed);
                    endfunction
                endclass
             endpackage
             module Top;
                import Test::*;
                initial $display("%0d", $get_initial_random_seed());
             endmodule"#,
            2,
        ),
        (
            "psprintf_alias",
            "`define FORMAT $psprintf
             package Formats;
                localparam string NAME = $psprintf(\"pkg\");
             endpackage
             module Top;
                localparam string NAME = $psprintf(\"%s%0d\", Formats::NAME, 3);
                initial $display(\"%s\", `FORMAT(\"%s\", NAME));
             endmodule",
            3,
        ),
    ] {
        let build = || {
            celox::Simulation::from_sv_sources(vec![(source, Path::new("extensions.sv"))], "Top")
        };
        let matches_code = |warning: &celox::CompilationWarning| {
            warning
                .code()
                .is_some_and(|actual| actual.to_string() == code)
        };
        let sim = build().build().unwrap();
        let warnings: Vec<_> = sim
            .warnings()
            .iter()
            .filter(|warning| matches_code(warning))
            .collect();
        assert_eq!(warnings.len(), count, "{code}: {:?}", sim.warnings());
        assert!(warnings.iter().all(|warning| warning.labels().is_some()));

        for error in [
            build().strict(true).build().err().unwrap(),
            build()
                .diagnostic_policy(policy(code, DiagnosticLevel::Error))
                .build()
                .err()
                .unwrap(),
        ] {
            let SimulatorErrorKind::DiagnosticPolicy(errors) = error.kind() else {
                panic!("{error}");
            };
            assert_eq!(
                errors
                    .iter()
                    .filter(|warning| matches_code(warning))
                    .count(),
                count,
                "{error}"
            );
        }

        let sim = build()
            .diagnostic_policy(policy(code, DiagnosticLevel::Allow).strict(true))
            .build()
            .unwrap();
        assert!(!sim.warnings().iter().any(matches_code));
    }
}

#[test]
fn const_ref_port_warnings_follow_the_instantiated_nested_module() {
    use miette::Diagnostic;
    use std::path::Path;

    let source = r#"module East;
        module Read(const ref int a); endmodule
        int x;
        Read first(x), second(x);
    endmodule
    module West;
        module Read(ref int a); endmodule
        int x;
        Read reader(x);
    endmodule
    module Read(ref int a); endmodule
    module Top;
        int x;
        Read reader(x);
    endmodule"#;
    for (top, count) in [("East", 1), ("West", 0), ("Top", 0)] {
        let sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("nested.sv"))], top)
            .build()
            .unwrap();
        let warnings = sim.warnings().iter().filter(|w| {
            w.code()
                .is_some_and(|code| code.to_string() == "const_ref_port")
        });
        assert_eq!(warnings.count(), count, "{top}: {:?}", sim.warnings());
    }
}

#[test]
fn standard_ref_ports_and_const_ref_formals_are_quiet_in_strict_mode() {
    use std::path::Path;

    let source = r#"module Read(ref int a);
        function automatic int read(const ref int x);
            return x;
        endfunction
        task automatic show(const ref int x);
            $display("%0d", read(x));
        endtask
        initial show(a);
    endmodule
    module Top;
        int x;
        Read child(x);
    endmodule"#;
    let sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("ref.sv"))], "Top")
        .strict(true)
        .build()
        .unwrap();
    assert!(sim.warnings().is_empty());
}

#[test]
fn standalone_generate_blocks_keep_their_scope_inside_explicit_regions() {
    use std::path::Path;

    let source = "module Top(output wire [1:0] y);
        generate
            begin : outer
                begin : left
                    wire [1:0] x = 2'b10;
                end
                begin : right
                    wire [1:0] x = 2'b01;
                end
                assign y = left.x ^ right.x;
            end
        endgenerate
    endmodule";
    let build = |source| {
        celox::Simulation::from_sv_sources(vec![(source, Path::new("blocks.sv"))], "Top")
            .diagnostic_policy(policy("standalone_generate_block", DiagnosticLevel::Allow))
    };
    let mut sim = build(source).build().unwrap();
    assert_eq!(sim.get(sim.signal("y")), 3u8.into());
    for invalid in [
        "module Top; begin : bare end endmodule",
        "module Top; generate begin : a end begin : a end endgenerate endmodule",
    ] {
        assert!(build(invalid).build().is_err(), "{invalid}");
    }
}

#[test]
fn vector_strength_format_allow_displays_the_most_significant_bit_first() {
    use std::path::Path;

    let source = r#"`timescale 1ns/1ns
        module Top;
            wire [0:2] bus;
            assign (pull1, strong0) bus = 3'b100;
            initial #1 $display("%V %v", bus, bus[0]);
        endmodule"#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("strength.sv"))], "Top")
            .diagnostic_policy(
                policy("vector_strength_format", DiagnosticLevel::Allow).strict(true),
            )
            .build()
            .unwrap();
    assert!(sim.warnings().is_empty());
    sim.run_until(1).unwrap();
    assert_eq!(
        sim.drain_runtime_events(),
        [celox::RuntimeEvent::Display {
            message: b"Pu1_St0_St0 Pu1".to_vec(),
        }]
    );
}

#[test]
fn standard_array_assignments_force_targets_and_formatting_work_in_strict_mode() {
    use std::path::Path;

    let source = r#"module Child(input logic [7:0] data[2]);
        initial $display("%h", data[0]);
    endmodule
    module PackedChild(input logic [15:0] data);
        initial $display("%h", data);
    endmodule
    module Top;
        typedef logic [7:0] array_t[2];
        array_t a;
        logic [7:0] b[2];
        byte bytes[3] = "abc";
        logic [7:0] variable_word;
        wire [7:0] net_word = '0;
        wire [31:0] distributed = 32'h1234_5678;
        Child child(.data(array_t'(16'h1234)));
        Child broadcast[1:0](.data(a));
        Child patterns[1:0](.data('{default: '0}));
        PackedChild instances[1:0](.data(distributed));
        initial begin
            a = '{default: '0};
            b = {8'h12, 8'h34};
            a = array_t'(16'h5678);
            a = b;
            force variable_word = 8'hff;
            force net_word[3:0] = 4'hf;
            release net_word[3:0];
            release variable_word;
            $display("%s", $sformatf("%h", a[0]));
            $display("%v", distributed[0]);
        end
    endmodule"#;
    let sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("standard.sv"))], "Top")
        .strict(true)
        .build()
        .unwrap();
    assert!(sim.warnings().is_empty());
}
