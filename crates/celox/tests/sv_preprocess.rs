use std::path::Path;

use celox::{
    CompilationWarning, DiagnosticLevel, DiagnosticPolicy, Simulation, Simulator,
    SvFrontendWarningKind, SvPreprocessOptions, preprocess_sv_sources, sv_has_directives,
};

#[test]
fn sv_has_directives_ignores_comments_strings_and_escaped_identifiers() {
    let path = Path::new("example.sv");
    let prefix = r#"
// `include "file.svh" `__FILE__
/* `ifdef DEBUG
   `define FLAG */
initial $display("escaped \" `ifndef FLAG `__LINE__");
wire \signal`name ;
"#;
    assert!(!sv_has_directives(prefix, path).unwrap());
    for directive in ["include", "ifdef", "ifndef", "define", "timescale"] {
        let text = format!("{prefix}/* before */ `{directive} FLAG\n");
        assert!(
            sv_has_directives(&text, path).unwrap(),
            "expected directive `{directive}` to be detected"
        );
    }
}

#[test]
fn preprocess_sv_sources_tracks_observed_headers_including_unused_and_empty() {
    let dir = tempfile::tempdir().unwrap();
    let inc = dir.path().join("inc");
    std::fs::create_dir(&inc).unwrap();

    let defs_path = inc.join("defs.svh");
    let unused_path = inc.join("unused.svh");
    let empty_path = inc.join("empty.svh");
    std::fs::write(&defs_path, "`define BASE 10\n").unwrap();
    std::fs::write(&unused_path, "`define UNUSED_ONLY 42\n").unwrap();
    std::fs::write(&empty_path, "").unwrap();

    let first_path = dir.path().join("first.sv");
    let second_path = dir.path().join("second.sv");
    let first = r#"`include "defs.svh"
`include "unused.svh"
`include "empty.svh"
`ifdef NEVER_DEFINED
`include "does_not_exist.svh"
`endif
`define SHARED_DELTA 5
"#;
    let second = r#"module Top(input logic [7:0] a, output logic [7:0] y);
  assign y = a + `BASE + `SHARED_DELTA + `EXTRA + `FLAG;
endmodule
"#;

    let options = SvPreprocessOptions::new()
        .include_dir(&inc)
        .define("EXTRA", Some("3"))
        .define_flag("FLAG");
    let preprocessed = preprocess_sv_sources(
        &[
            (first, first_path.as_path()),
            (second, second_path.as_path()),
        ],
        &options,
    )
    .unwrap();

    assert_eq!(preprocessed.unit_count(), 1);
    assert!(preprocessed.warnings().is_empty());

    let observed_paths: Vec<&Path> = preprocessed
        .observed_files()
        .iter()
        .map(|file| file.path.as_path())
        .collect();
    assert!(observed_paths.contains(&first_path.as_path()));
    assert!(observed_paths.contains(&second_path.as_path()));
    assert!(observed_paths.contains(&defs_path.as_path()));
    assert!(observed_paths.contains(&unused_path.as_path()));
    assert!(observed_paths.contains(&empty_path.as_path()));
    assert!(
        !observed_paths
            .iter()
            .any(|path| *path == Path::new("<command-line>")),
        "command-line macro definitions must not appear in observed_files: {observed_paths:?}"
    );
    let unused_entry = preprocessed
        .observed_files()
        .iter()
        .find(|file| file.path == unused_path)
        .unwrap();
    assert_eq!(&*unused_entry.text, "`define UNUSED_ONLY 42\n");

    // Reuse the same PreprocessedSv across interpreter and native builds.
    let mut interp = Simulator::from_preprocessed_sv(preprocessed.clone(), "Top")
        .four_state(true)
        .build_interpreter()
        .unwrap();
    let a = interp.signal("a");
    let y = interp.signal("y");
    interp.set(a, 2u8);
    interp.eval_comb().unwrap();
    assert_eq!(interp.get(y), 21u8.into());

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let mut native = Simulator::from_preprocessed_sv(preprocessed, "Top")
            .four_state(true)
            .build_native()
            .unwrap();
        let a = native.signal("a");
        let y = native.signal("y");
        native.set(a, 2u8);
        native.eval_comb().unwrap();
        assert_eq!(native.get(y), 21u8.into());
    }
}

#[test]
fn simulator_builder_sv_preprocess_options_single_and_separate_units() {
    let dir = tempfile::tempdir().unwrap();
    let inc = dir.path().join("headers");
    std::fs::create_dir(&inc).unwrap();
    std::fs::write(inc.join("math.svh"), "`define SCALE 4\n").unwrap();

    let first_path = dir.path().join("macros.sv");
    let second_path = dir.path().join("top.sv");
    let first = "`include \"math.svh\"\n`define LOCAL_OFFSET 7\n";
    let second = r#"module Top(input logic [7:0] x, output logic [7:0] y);
  assign y = x * `SCALE + `LOCAL_OFFSET + `BIAS;
endmodule
"#;

    // Default single_unit = true shares macros across files.
    let mut sim = Simulator::from_sv_sources(
        vec![
            (first, first_path.as_path()),
            (second, second_path.as_path()),
        ],
        "Top",
    )
    .sv_include_dir(&inc)
    .sv_define("BIAS", Some("1"))
    .build_interpreter()
    .unwrap();
    let x = sim.signal("x");
    let y = sim.signal("y");
    sim.set(x, 3u8);
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(y), 20u8.into());

    // With sv_single_unit(false), macros defined in first.sv do not leak to second.sv.
    let separate_err = Simulator::from_sv_sources(
        vec![
            (first, first_path.as_path()),
            (second, second_path.as_path()),
        ],
        "Top",
    )
    .sv_include_dir(&inc)
    .sv_define("BIAS", Some("1"))
    .sv_single_unit(false)
    .build_interpreter();
    assert!(
        separate_err.is_err(),
        "macros must not leak across separate compilation units"
    );
}

#[test]
fn preprocessed_sv_works_with_mixed_veryl_and_sv_both_directions() {
    let dir = tempfile::tempdir().unwrap();
    let inc = dir.path().join("inc");
    std::fs::create_dir(&inc).unwrap();
    std::fs::write(inc.join("const.svh"), "`define ADDEND 8'd5\n").unwrap();

    let sv_path = dir.path().join("child.sv");
    let sv_code = r#"`include "const.svh"
module SvChild(input logic [7:0] a, output logic [7:0] y);
  assign y = a + `ADDEND + `EXTRA;
endmodule
"#;
    let veryl_path = dir.path().join("top.veryl");
    let veryl_code = r#"module VerylTop (
    a: input  logic<8>,
    y: output logic<8>,
) {
    inst u: $sv::SvChild (
        a: a,
        y: y,
    );
}
"#;

    let options = SvPreprocessOptions::new()
        .include_dir(&inc)
        .define("EXTRA", Some("8'd2"));
    let preprocessed = preprocess_sv_sources(&[(sv_code, sv_path.as_path())], &options).unwrap();

    let mut sim = Simulator::from_mixed_preprocessed(
        vec![(veryl_code, veryl_path.as_path())],
        preprocessed,
        "VerylTop",
    )
    .build_interpreter()
    .unwrap();
    let a = sim.signal("a");
    let y = sim.signal("y");
    sim.set(a, 10u8);
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(y), 17u8.into());

    // Also verify SV top instantiating a Veryl child via SimulatorBuilder options.
    let sv_top_path = dir.path().join("sv_top.sv");
    let sv_top_code = r#"`include "const.svh"
module SvTop(input logic [7:0] a, output logic [7:0] y);
  logic [7:0] mid;
  prj_VerylLeaf u_leaf(.a(a), .y(mid));
  assign y = mid + `ADDEND;
endmodule
"#;
    let veryl_leaf_path = dir.path().join("leaf.veryl");
    let veryl_leaf_code = r#"module VerylLeaf (
    a: input  logic<8>,
    y: output logic<8>,
) {
    assign y = a + 8'd1;
}
"#;
    let mut mixed_builder = Simulator::from_mixed_sources(
        vec![(veryl_leaf_code, veryl_leaf_path.as_path())],
        vec![(sv_top_code, sv_top_path.as_path())],
        "SvTop",
    )
    .sv_include_dir(&inc)
    .build_interpreter()
    .unwrap();
    let a = mixed_builder.signal("a");
    let y = mixed_builder.signal("y");
    mixed_builder.set(a, 4u8);
    mixed_builder.eval_comb().unwrap();
    assert_eq!(mixed_builder.get(y), 10u8.into());
}

#[test]
fn preprocessed_sv_supports_interfaces_across_headers_and_multi_top() {
    let dir = tempfile::tempdir().unwrap();
    let inc = dir.path().join("inc");
    std::fs::create_dir(&inc).unwrap();
    std::fs::write(
        inc.join("bus.svh"),
        r#"interface Bus;
  logic [7:0] data;
  modport producer(output data);
  modport consumer(input data);
endinterface
"#,
    )
    .unwrap();

    let top_path = dir.path().join("top.sv");
    let top_code = r#"`include "bus.svh"
module Producer(Bus.producer bus, input logic [7:0] val);
  assign bus.data = val + `OFFSET;
endmodule
module Consumer(Bus.consumer bus, output logic [7:0] out);
  assign out = bus.data;
endmodule
module Top(input logic [7:0] val, output logic [7:0] out);
  Bus b();
  Producer p(.bus(b.producer), .val(val));
  Consumer c(.bus(b.consumer), .out(out));
endmodule
"#;
    let preprocessed = preprocess_sv_sources(
        &[(top_code, top_path.as_path())],
        &SvPreprocessOptions::new()
            .include_dir(&inc)
            .define("OFFSET", Some("8'd3")),
    )
    .unwrap();

    let mut sim = Simulator::from_preprocessed_sv(preprocessed, "Top")
        .build_interpreter()
        .unwrap();
    let val = sim.signal("val");
    let out = sim.signal("out");
    sim.set(val, 9u8);
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(out), 12u8.into());

    // Multi-top timed simulation with preprocessed SV.
    let multi_path = dir.path().join("multi.sv");
    let multi_code = r#"`define INIT_A 8'd11
`define INIT_B 8'd22
module TopA;
  logic [7:0] v;
  initial v = `INIT_A;
endmodule
module TopB;
  logic [7:0] v;
  initial v = `INIT_B;
endmodule
"#;
    let multi_pp = preprocess_sv_sources(
        &[(multi_code, multi_path.as_path())],
        &SvPreprocessOptions::new(),
    )
    .unwrap();
    let mut multi = Simulation::from_preprocessed_sv(multi_pp, "TopA")
        .tops(["TopA", "TopB"])
        .build_interpreter()
        .unwrap();
    multi.run_until(1).unwrap();
    assert_eq!(multi.get(multi.signal("TopA.v")), 11u8.into());
    assert_eq!(multi.get(multi.signal("TopB.v")), 22u8.into());
}

#[test]
fn preprocess_warnings_flow_through_diagnostic_policy_and_conflicting_options_fail() {
    let dir = tempfile::tempdir().unwrap();
    let inc = dir.path().join("inc");
    std::fs::create_dir(&inc).unwrap();
    std::fs::write(inc.join("val.svh"), "`define V 8'd9\n").unwrap();

    let src_path = dir.path().join("warn.sv");
    let src = r#"`include "val.svh";
module Top(output logic [7:0] y);
  assign y = `V;
endmodule
"#;

    let pp = preprocess_sv_sources(
        &[(src, src_path.as_path())],
        &SvPreprocessOptions::new().include_dir(&inc),
    )
    .unwrap();
    assert_eq!(pp.warnings().len(), 1);
    assert_eq!(
        pp.warnings()[0].kind,
        SvFrontendWarningKind::IncludeTrailingSemicolon
    );

    // Default policy retains the warning.
    let sim = Simulator::from_preprocessed_sv(pp.clone(), "Top")
        .build_interpreter()
        .unwrap();
    assert!(sim.warnings().iter().any(|warning| matches!(
        warning,
        CompilationWarning::SystemVerilog(sv)
            if sv.kind == SvFrontendWarningKind::IncludeTrailingSemicolon
    )));

    // Error policy promotes the preprocessor warning to a build error.
    let mut error_policy = DiagnosticPolicy::default();
    error_policy.set("include_trailing_semicolon", DiagnosticLevel::Error);
    let err = Simulation::from_preprocessed_sv(pp.clone(), "Top")
        .diagnostic_policy(error_policy)
        .check_sv_elaboration();
    assert!(err.is_err());

    // Combining already-preprocessed SV with sv_preprocess options is rejected.
    let conflict = Simulator::from_preprocessed_sv(pp, "Top")
        .sv_define_flag("CONFLICT")
        .build_interpreter();
    assert!(conflict.is_err());
}
