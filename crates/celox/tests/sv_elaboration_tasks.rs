//! End-to-end tests for IEEE 1800-2023 §20.11 elaboration system tasks
//! (`$fatal`, `$error`, `$warning`, `$info`).

use std::fs;
use std::path::Path;
use std::process::Command;

use celox::{DiagnosticLevel, DiagnosticPolicy, Simulator, render_diagnostic};
use miette::Diagnostic as _;

fn build_sv(code: &str, top: &str) -> Result<Simulator, celox::SimulatorError> {
    Simulator::from_sv_sources(vec![(code, Path::new("demo.sv"))], top).build_native()
}

fn build_sv_with_policy(
    code: &str,
    top: &str,
    policy: DiagnosticPolicy,
) -> Result<Simulator, celox::SimulatorError> {
    Simulator::from_sv_sources(vec![(code, Path::new("demo.sv"))], top)
        .diagnostic_policy(policy)
        .build_native()
}

fn build_sv_err(code: &str, top: &str) -> String {
    build_sv(code, top)
        .expect_err("expected elaboration failure")
        .to_string()
}

fn warning_summaries(sim: &Simulator) -> Vec<(String, Option<miette::Severity>, String)> {
    sim.warnings()
        .iter()
        .map(|w| {
            (
                w.code().map(|c| c.to_string()).unwrap_or_default(),
                w.severity(),
                w.to_string(),
            )
        })
        .collect()
}

#[test]
fn issue_8009_selected_and_unselected_conditional_generate_fatal() {
    let code = r#"
module demo #(parameter bit WRONG = 1);
  if (WRONG) begin : bad
    $fatal(1, "wrong configuration");
  end
endmodule
"#;
    let err = build_sv_err(code, "demo");
    assert!(
        err.contains("elaboration_fatal"),
        "expected elaboration_fatal code, got:\n{err}"
    );
    assert!(
        err.contains("wrong configuration"),
        "expected user message, got:\n{err}"
    );
    assert!(
        err.contains("$fatal called here"),
        "expected call-site label, got:\n{err}"
    );
    assert!(
        !err.contains("unsupported_feature"),
        "must not report unsupported_feature:\n{err}"
    );

    let ok = Simulator::from_sv_sources(vec![(code, Path::new("demo.sv"))], "demo")
        .param("WRONG", 0)
        .build_native()
        .expect("unselected branch must elaborate cleanly");
    assert!(
        ok.warnings().is_empty(),
        "unexpected warnings: {:?}",
        ok.warnings()
    );
}

#[test]
fn all_four_severity_tasks_and_bare_or_empty_argument_forms() {
    // Bare and empty-paren $warning and $info succeed with expected codes/severities.
    let sim = build_sv(
        r#"
module Top(output logic y);
  $warning;
  $warning();
  $warning("careful");
  $info;
  $info();
  $info("note");
  assign y = 1'b1;
endmodule
"#,
        "Top",
    )
    .expect("warnings and info should allow elaboration to succeed");

    let summaries = warning_summaries(&sim);
    assert_eq!(summaries.len(), 6, "summaries: {summaries:#?}");
    assert_eq!(
        summaries[0],
        (
            "elaboration_warning".into(),
            Some(miette::Severity::Warning),
            "elaboration $warning".into()
        )
    );
    assert_eq!(
        summaries[1],
        (
            "elaboration_warning".into(),
            Some(miette::Severity::Warning),
            "elaboration $warning".into()
        )
    );
    assert_eq!(
        summaries[2],
        (
            "elaboration_warning".into(),
            Some(miette::Severity::Warning),
            "elaboration $warning: careful".into()
        )
    );
    assert_eq!(
        summaries[3],
        (
            "elaboration_info".into(),
            Some(miette::Severity::Advice),
            "elaboration $info".into()
        )
    );
    assert_eq!(
        summaries[4],
        (
            "elaboration_info".into(),
            Some(miette::Severity::Advice),
            "elaboration $info".into()
        )
    );
    assert_eq!(
        summaries[5],
        (
            "elaboration_info".into(),
            Some(miette::Severity::Advice),
            "elaboration $info: note".into()
        )
    );

    // Rendered diagnostics include call-site labels and omit compiler help noise.
    let rendered_warn = render_diagnostic(&sim.warnings()[2]);
    assert!(
        rendered_warn.contains("$warning called here"),
        "{rendered_warn}"
    );
    let rendered_info = render_diagnostic(&sim.warnings()[5]);
    assert!(
        rendered_info.contains("$info called here"),
        "{rendered_info}"
    );

    // Bare $fatal, $fatal(), $fatal(0), $fatal(2), $fatal(, "msg"), and expr finish_number.
    for (stmt, expected_substr) in [
        ("$fatal;", "elaboration $fatal"),
        ("$fatal();", "elaboration $fatal"),
        ("$fatal(0);", "elaboration $fatal"),
        ("$fatal(2, \"level two\");", "level two"),
        (
            "$fatal(, \"omitted finish number\");",
            "omitted finish number",
        ),
        (
            "$fatal(1 + 1, \"const finish number\");",
            "const finish number",
        ),
    ] {
        let code = format!("module Top; {stmt} endmodule");
        let err = build_sv_err(&code, "Top");
        assert!(err.contains("elaboration_fatal"), "{stmt} -> {err}");
        assert!(err.contains(expected_substr), "{stmt} -> {err}");
    }

    // Bare $error, $error(), and $error("msg").
    for (stmt, expected_substr) in [
        ("$error;", "elaboration $error"),
        ("$error();", "elaboration $error"),
        ("$error(\"bad setting\");", "bad setting"),
    ] {
        let code = format!("module Top; {stmt} endmodule");
        let err = build_sv_err(&code, "Top");
        assert!(err.contains("elaboration_error"), "{stmt} -> {err}");
        assert!(err.contains(expected_substr), "{stmt} -> {err}");
        assert!(err.contains("$error called here"), "{stmt} -> {err}");
    }
}

#[test]
fn fatal_terminates_immediately_while_error_collects_sibling_diagnostics() {
    // $fatal keeps prior $info/$warning and stops before later $info/$warning.
    let fatal_err = build_sv_err(
        r#"
module Top;
  $info("before fatal");
  $fatal(1, "stop now");
  $warning("after fatal must not appear");
endmodule
"#,
        "Top",
    );
    assert!(fatal_err.contains("stop now"), "{fatal_err}");
    assert!(fatal_err.contains("before fatal"), "{fatal_err}");
    assert!(
        !fatal_err.contains("elaboration $warning: after fatal must not appear"),
        "task after $fatal should not run:\n{fatal_err}"
    );

    // $error continues through sibling elaboration tasks in the scope.
    let error_err = build_sv_err(
        r#"
module Top;
  $error("first problem");
  $warning("follow-up warning");
  $error("second problem");
endmodule
"#,
        "Top",
    );
    assert!(error_err.contains("elaboration_error"), "{error_err}");
    assert!(error_err.contains("first problem"), "{error_err}");
    assert!(error_err.contains("second problem"), "{error_err}");
    assert!(error_err.contains("follow-up warning"), "{error_err}");
}

#[test]
fn fatal_runs_before_invalid_later_declarations() {
    // When W=0, a later unsupported/invalid construct or bad declaration should not
    // mask the designer's $fatal configuration check.
    let err = build_sv_err(
        r#"
module Top #(parameter int W = 0);
  if (W <= 0) begin : check
    $fatal(1, "W must be positive, got %0d", W);
  end
  logic [W-1:0] data;
endmodule
"#,
        "Top",
    );
    assert!(err.contains("elaboration_fatal"), "{err}");
    assert!(err.contains("W must be positive, got 0"), "{err}");
}

#[test]
fn generate_case_and_for_loop_iterations_all_emit() {
    // Case generate selects only the matching arm.
    let case_sim = build_sv(
        r#"
module Top #(parameter int MODE = 2);
  case (MODE)
    0: $fatal(1, "mode 0 disallowed");
    1: $warning("mode 1 deprecated");
    2: $info("mode 2 selected");
    default: $error("unknown mode");
  endcase
endmodule
"#,
        "Top",
    )
    .expect("mode 2 should succeed");
    let summaries = warning_summaries(&case_sim);
    assert_eq!(summaries.len(), 1, "{summaries:#?}");
    assert!(summaries[0].2.contains("mode 2 selected"), "{summaries:#?}");

    // For-generate emits one diagnostic per iteration without collapsing identical spans.
    let loop_sim = build_sv(
        r#"
module Top;
  for (genvar i = 0; i < 3; i++) begin : lane
    localparam int DOUBLE = i * 2;
    $info("%m: i=%0d double=%0d", i, DOUBLE);
  end
endmodule
"#,
        "Top",
    )
    .expect("for-generate $info should succeed");
    let messages: Vec<String> = loop_sim.warnings().iter().map(|w| w.to_string()).collect();
    assert_eq!(messages.len(), 3, "messages: {messages:#?}");
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Top.lane[0]: i=0 double=0")),
        "{messages:#?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Top.lane[1]: i=1 double=2")),
        "{messages:#?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Top.lane[2]: i=2 double=4")),
        "{messages:#?}"
    );

    // For-generate triggering $fatal only on iteration 2.
    let loop_err = build_sv_err(
        r#"
module Top;
  for (genvar i = 0; i < 4; i++) begin : lane
    if (i == 2) begin : bad
      $fatal(1, "%m: rejected lane %0d", i);
    end
  end
endmodule
"#,
        "Top",
    );
    assert!(
        loop_err.contains("Top.lane[2].bad: rejected lane 2"),
        "{loop_err}"
    );
}

#[test]
fn formatting_specifiers_constant_functions_and_deferred_type_queries() {
    let sim = build_sv(
        r#"
module Top(input logic [15:0] bus, output logic y);
  typedef enum logic [1:0] { IDLE = 2'd0, RUN = 2'd1 } state_e;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } pair_t;

  localparam int NEG = -42;
  localparam logic [7:0] FOUR_STATE = 8'b1010_xz01;
  localparam real PI_APPROX = 3.14159;
  localparam string LABEL = "cfg";
  localparam state_e INIT_STATE = RUN;
  localparam pair_t PAIR = '{hi: 4'ha, lo: 4'h5};
  localparam int ARR[2] = '{10, 20};

  function automatic int square(int n);
    return n * n;
  endfunction

  $info("dec=%0d pad=%05d hex=%0h HEX=%H oct=%0o bin=%0b char=%c pct=%%",
        NEG, NEG, 8'hab, 8'hab, 8'o75, 4'b1010, 8'd65);
  $info("4s=%b 4sh=%h", FOUR_STATE, FOUR_STATE);
  $info("real=%.2f exp=%.1e", PI_APPROX, 1250.0);
  $info("str=%s pad=%5s lit=%s", LABEL, LABEL, "ok");
  $info("multi=", 8'd7, , "end");
  $info($sformatf("100%% nested=%0d", square(6)));
  $info("type=%s", $typename(logic [7:0]));
  $info("pat int=%p str=%p lit=%p enum=%p struct=%p arr=%p",
        42, LABEL, "hi", INIT_STATE, PAIR, ARR);
  $info("bus_bits=%0d", $bits(bus));

  assign y = 1'b1;
endmodule
"#,
        "Top",
    )
    .expect("all constant formats should elaborate cleanly");

    let messages: Vec<String> = sim.warnings().iter().map(|w| w.to_string()).collect();
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("constant_call_scan_miss")),
        "constant call scan should find square(): {messages:#?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("dec=-42 pad=-0042 hex=ab HEX=ab oct=75 bin=1010 char=A pct=%")),
        "{messages:#?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("4s=1010xz01 4sh=aX")),
        "{messages:#?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("real=3.14 exp=1.2e+03") || m.contains("real=3.14 exp=1.3e+03")),
        "{messages:#?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("str=cfg pad=  cfg lit=ok")),
        "{messages:#?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("multi=  7 end")),
        "{messages:#?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("100% nested=36")),
        "{messages:#?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("type=logic[7:0]")),
        "{messages:#?}"
    );
    assert!(
        messages.iter().any(|m| {
            m.contains(
                "pat int=42 str=\"cfg\" lit=\"hi\" enum=RUN struct='{hi:10, lo:5} arr='{10, 20}",
            )
        }),
        "{messages:#?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("bus_bits=16")),
        "{messages:#?}"
    );
}

#[test]
fn hierarchical_instances_arrays_and_uninstantiated_modules() {
    // Uninstantiated modules must NOT execute elaboration tasks.
    let sim = build_sv(
        r#"
module Unused;
  $fatal(1, "unused module must not fire");
endmodule

module Leaf #(parameter int W = 8);
  $info("%m: W=%0d", W);
endmodule

module Top;
  Leaf #(8) u0();
  Leaf #(8) u1();
  Leaf #(4) arr[0:1]();
endmodule
"#,
        "Top",
    )
    .expect("instantiated leaves with $info should succeed");

    let messages: Vec<String> = sim.warnings().iter().map(|w| w.to_string()).collect();
    assert_eq!(
        messages.len(),
        4,
        "expected one $info per concrete instance: {messages:#?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("Top.u0: W=8")),
        "{messages:#?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("Top.u1: W=8")),
        "{messages:#?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("Top.arr[0]: W=4")),
        "{messages:#?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("Top.arr[1]: W=4")),
        "{messages:#?}"
    );

    // Child module $fatal binds concrete hierarchical instance path for %m.
    let err = build_sv_err(
        r#"
module Leaf #(parameter bit BAD = 0);
  if (BAD) begin : err
    $fatal(1, "%m: bad leaf");
  end
endmodule

module Top;
  Leaf #(0) ok();
  Leaf #(1) broken();
endmodule
"#,
        "Top",
    );
    assert!(err.contains("Top.broken.err: bad leaf"), "{err}");
}

#[test]
fn interfaces_programs_and_static_checkers() {
    // Parameterized interface instantiated in Top and passed through an interface port
    // must fire once for the real instance (with %m = Top.u_if) and NOT again for the port view.
    let if_sim = build_sv(
        r#"
interface UnusedIf;
  $fatal(1, "unused interface must not fire");
endinterface

interface BusIf #(parameter int W = 8);
  logic [W-1:0] data;
  if (W > 4) begin : info_blk
    $info("%m: bus width %0d", W);
  end
endinterface

module Consumer(BusIf bus);
  logic sink;
  assign sink = bus.data[0];
endmodule

module Top;
  BusIf #(8) u_if();
  Consumer u_cons(.bus(u_if));
endmodule
"#,
        "Top",
    )
    .expect("interface $info should succeed");
    let messages: Vec<String> = if_sim.warnings().iter().map(|w| w.to_string()).collect();
    assert_eq!(
        messages.len(),
        1,
        "interface port view must not duplicate: {messages:#?}"
    );
    assert!(
        messages[0].contains("Top.u_if.info_blk: bus width 8"),
        "{messages:#?}"
    );

    // Interface $fatal fails elaboration with concrete %m.
    let if_err = build_sv_err(
        r#"
interface BusIf #(parameter int W = 0);
  if (W == 0) begin : bad
    $fatal(1, "%m: zero width bus");
  end
endinterface

module Top;
  BusIf #(0) u_bad_if();
endmodule
"#,
        "Top",
    );
    assert!(if_err.contains("elaboration_fatal"), "{if_err}");
    assert!(
        if_err.contains("Top.u_bad_if.bad: zero width bus"),
        "{if_err}"
    );

    // Program with elaboration tasks.
    let prog_err = build_sv_err(
        r#"
program P #(parameter bit BAD = 1);
  if (BAD) begin : check
    $error("%m: bad program");
  end
endprogram
"#,
        "P",
    );
    assert!(prog_err.contains("elaboration_error"), "{prog_err}");
    assert!(prog_err.contains("P.check: bad program"), "{prog_err}");

    // Static checker with elaboration $fatal and conditional generate inside checker.
    let chk_sim = build_sv(
        r#"
checker UnusedChk;
  $fatal(1, "unused checker must not fire");
endchecker

checker WidthChk(input int w);
  $info("%m: checker saw w=%0d", w);
endchecker

module Top;
  WidthChk u_chk(16);
endmodule
"#,
        "Top",
    )
    .expect("static checker $info should succeed");
    let chk_msgs: Vec<String> = chk_sim.warnings().iter().map(|w| w.to_string()).collect();
    assert_eq!(chk_msgs.len(), 1, "{chk_msgs:#?}");
    assert!(
        chk_msgs[0].contains("Top.u_chk: checker saw w=16"),
        "{chk_msgs:#?}"
    );

    let chk_err = build_sv_err(
        r#"
module Top;
  checker LocalChk(input int w);
    if (w == 0) begin : zero
      $fatal(1, "%m: width cannot be zero");
    end
  endchecker
  LocalChk u_chk(0);
endmodule
"#,
        "Top",
    );
    assert!(chk_err.contains("elaboration_fatal"), "{chk_err}");
    assert!(
        chk_err.contains("Top.u_chk.zero: width cannot be zero"),
        "{chk_err}"
    );
}

#[test]
fn rejects_illegal_contexts_invalid_finish_number_and_non_constant_args() {
    // Disallowed in package.
    let pkg_err = build_sv_err(
        r#"
package P;
  $fatal(1, "in package");
endpackage
module Top;
endmodule
"#,
        "Top",
    );
    assert!(pkg_err.contains("package"), "{pkg_err}");

    // Disallowed at compilation-unit scope ($unit).
    let unit_err = build_sv_err(
        r#"
$fatal(1, "at root");
module Top;
endmodule
"#,
        "Top",
    );
    assert!(unit_err.contains("elaboration system task"), "{unit_err}");

    // Invalid finish_number values.
    for stmt in [
        "$fatal(3, \"bad finish\");",
        "$fatal(-1, \"negative finish\");",
        "$fatal(1'bx, \"unknown finish\");",
        "$fatal(\"string as finish\");",
    ] {
        let code = format!("module Top; {stmt} endmodule");
        let err = build_sv_err(&code, "Top");
        assert!(
            err.contains("finish_number"),
            "expected finish_number error for `{stmt}`, got:\n{err}"
        );
    }

    // Non-constant signal argument.
    let nonconst_err = build_sv_err(
        r#"
module Top(input logic [7:0] x);
  $fatal(1, "x=%0d", x);
endmodule
"#,
        "Top",
    );
    assert!(
        nonconst_err.contains("constant"),
        "expected constant-expression error, got:\n{nonconst_err}"
    );

    // Simulation-state system function ($time).
    let time_err = build_sv_err(
        r#"
module Top;
  $info("t=%0d", $time);
endmodule
"#,
        "Top",
    );
    assert!(
        time_err.contains("constant"),
        "expected constant-expression error for $time, got:\n{time_err}"
    );
}

#[test]
fn diagnostic_policy_respects_strict_and_explicit_overrides() {
    let code = r#"
module Top(output logic y);
  $warning("careful");
  $info("fyi");
  assign y = 1'b1;
endmodule
"#;

    // Strict mode does NOT fail on user $warning or $info.
    let strict_sim = build_sv_with_policy(code, "Top", DiagnosticPolicy::default().strict(true))
        .expect("strict mode should not promote user elaboration $warning/$info");
    assert_eq!(strict_sim.warnings().len(), 2);

    // Explicit allow suppresses each code independently.
    let mut allow_info = DiagnosticPolicy::default();
    allow_info.set("elaboration_info", DiagnosticLevel::Allow);
    let sim = build_sv_with_policy(code, "Top", allow_info).expect("should succeed");
    assert_eq!(sim.warnings().len(), 1);
    assert!(sim.warnings()[0].to_string().contains("careful"));

    // Explicit error promotes elaboration_warning to failure.
    let mut deny_warn = DiagnosticPolicy::default();
    deny_warn.set("elaboration_warning", DiagnosticLevel::Error);
    let err = build_sv_with_policy(code, "Top", deny_warn)
        .expect_err("elaboration_warning=error should fail")
        .to_string();
    assert!(
        err.contains("elaboration_warning") && err.contains("careful"),
        "{err}"
    );
}

#[test]
fn cli_compile_only_and_normal_run_match_issue_8009_and_preserve_warnings_with_cache() {
    let dir = tempfile::tempdir().unwrap();
    let demo_sv = dir.path().join("demo.sv");
    fs::write(
        &demo_sv,
        r#"module demo #(parameter bit WRONG = 1);
  if (WRONG) begin : bad
    $fatal(1, "wrong configuration");
  end
endmodule
"#,
    )
    .unwrap();

    // --compile-only with WRONG=1 (default) exits 1 and reports "wrong configuration".
    let out = Command::new(env!("CARGO_BIN_EXE_celox"))
        .args(["run", "--top", "demo", "--compile-only"])
        .arg(&demo_sv)
        .output()
        .unwrap();
    assert!(!out.status.success(), "expected exit 1, got {out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("elaboration_fatal"), "{stderr}");
    assert!(stderr.contains("wrong configuration"), "{stderr}");
    assert!(!stderr.contains("unsupported_feature"), "{stderr}");

    // Without --compile-only also fails with the same message.
    let out = Command::new(env!("CARGO_BIN_EXE_celox"))
        .args(["run", "--top", "demo"])
        .arg(&demo_sv)
        .output()
        .unwrap();
    assert!(!out.status.success(), "expected exit 1, got {out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("wrong configuration"), "{stderr}");

    // -G WRONG=0 exits 0 cleanly.
    let out = Command::new(env!("CARGO_BIN_EXE_celox"))
        .args(["run", "--top", "demo", "--compile-only", "-G", "WRONG=0"])
        .arg(&demo_sv)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "expected exit 0 with WRONG=0, stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );

    // $warning and $info print on repeated --compile-only runs even with build cache enabled.
    let warn_sv = dir.path().join("warn.sv");
    fs::write(
        &warn_sv,
        r#"module Top(output logic y);
  $warning("check clock");
  $info("ready");
  assign y = 1'b1;
endmodule
"#,
    )
    .unwrap();
    let cache_dir = dir.path().join("cache");
    for run_idx in 0..2 {
        let out = Command::new(env!("CARGO_BIN_EXE_celox"))
            .args(["run", "--top", "Top", "--compile-only", "--build-cache-dir"])
            .arg(&cache_dir)
            .arg(&warn_sv)
            .output()
            .unwrap();
        assert!(out.status.success(), "run {run_idx} failed: {out:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("check clock"), "run {run_idx}: {stderr}");
        assert!(stderr.contains("ready"), "run {run_idx}: {stderr}");
    }
}

#[test]
fn defparam_interface_arrays_deep_hierarchy_and_timed_simulation() {
    // defparam can override a parameter to disable an elaboration $fatal.
    let defparam_sim = build_sv(
        r#"
module Child #(parameter bit WRONG = 1);
  if (WRONG) begin : bad
    $fatal(1, "should be disabled by defparam");
  end
endmodule
module Top;
  Child u();
  defparam u.WRONG = 0;
endmodule
"#,
        "Top",
    )
    .expect("defparam WRONG=0 must disable $fatal");
    assert!(defparam_sim.warnings().is_empty());

    // Unselected generate branch with invalid finish_number or $time is ignored.
    let unselected_sim = build_sv(
        r#"
module Top #(parameter bit EN = 0);
  if (EN) begin : dead
    $fatal(99, "t=%0d", $time);
  end
endmodule
"#,
        "Top",
    )
    .expect("unselected generate branch must not evaluate elaboration task");
    assert!(unselected_sim.warnings().is_empty());

    // Interface array instances each report their own %m index.
    let if_arr_sim = build_sv(
        r#"
interface LaneIf #(parameter int W = 8);
  logic [W-1:0] v;
  $info("%m: W=%0d", W);
endinterface
module Top;
  LaneIf #(8) u_if[0:1]();
endmodule
"#,
        "Top",
    )
    .expect("interface array $info should succeed");
    let msgs: Vec<String> = if_arr_sim
        .warnings()
        .iter()
        .map(|w| w.to_string())
        .collect();
    assert_eq!(msgs.len(), 2, "{msgs:#?}");
    assert!(
        msgs.iter().any(|m| m.contains("Top.u_if[0]: W=8")),
        "{msgs:#?}"
    );
    assert!(
        msgs.iter().any(|m| m.contains("Top.u_if[1]: W=8")),
        "{msgs:#?}"
    );

    // Deep 3-level hierarchy %m on both $info and $fatal.
    let deep_err = build_sv_err(
        r#"
module Leaf #(parameter bit BAD = 0);
  if (BAD) begin : bad
    $fatal(1, "%m: deep failure");
  end
endmodule
module Mid;
  Leaf #(1) u_leaf();
endmodule
module Top;
  Mid u_mid();
endmodule
"#,
        "Top",
    );
    assert!(
        deep_err.contains("Top.u_mid.u_leaf.bad: deep failure"),
        "{deep_err}"
    );

    // Timed Simulation (interpreter & native) preserves elaboration warnings/info.
    let timed_code = r#"
module Top;
  $warning("timed warn");
  $info("timed info");
  initial begin
    #1;
    $finish;
  end
endmodule
"#;
    let interp_sim =
        celox::Simulation::from_sv_sources(vec![(timed_code, Path::new("timed.sv"))], "Top")
            .build_interpreter()
            .expect("interpreter build");
    let native_sim =
        celox::Simulation::from_sv_sources(vec![(timed_code, Path::new("timed.sv"))], "Top")
            .build_native()
            .expect("native build");
    for warnings in [interp_sim.warnings(), native_sim.warnings()] {
        let msgs: Vec<String> = warnings.iter().map(|w| w.to_string()).collect();
        assert!(msgs.iter().any(|m| m.contains("timed warn")), "{msgs:#?}");
        assert!(msgs.iter().any(|m| m.contains("timed info")), "{msgs:#?}");
    }
}
