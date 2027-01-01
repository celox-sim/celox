//! Project configuration belongs to the CLI, rather than the language suite.

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn invoke(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_celox"))
        .current_dir(cwd)
        .args(args)
        .output()
        .unwrap()
}

fn success(output: &Output) {
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn rejected(output: &Output, message: &str) {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(message),
        "{output:?}"
    );
}

#[test]
fn veryl_projects_select_targets_and_cli_overrides_run_limits() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("top.veryl"),
        "#[test(Top)] module Top { inst clk: $tb::clock_gen; initial { clk.next(3); $finish(); } }",
    )
    .unwrap();
    fs::write(
        root.path().join("celox.toml"),
        r#"
        sources = ["top.veryl"]
        default_target = "smoke"
        opt_level = "O0"
        [targets.smoke]
        top = "Top"
        opt_level = "O2"
        max_steps = 1
        [targets.other]
        top = "Missing"
    "#,
    )
    .unwrap();
    let nested = root.path().join("nested/work");
    fs::create_dir_all(&nested).unwrap();
    let output = invoke(&nested, &["run"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("testbench ticks before completion"));
    success(&invoke(&nested, &["run", "--max-steps", "10", "-O", "O1"]));
    success(&invoke(
        &nested,
        &[
            "run",
            "--target",
            "other",
            "--top",
            "Top",
            "--max-steps",
            "10",
        ],
    ));
    rejected(
        &invoke(&nested, &["run", "--target", "missing"]),
        "unknown target `missing`",
    );
}

#[test]
fn explicit_project_paths_do_not_depend_on_working_directory() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("top.veryl"),
        "#[test(Top)] module Top { initial { $finish(); } }",
    )
    .unwrap();
    fs::write(
        root.path().join("celox.toml"),
        "sources = ['top.veryl']\n[targets.only]\ntop = 'Top'\n",
    )
    .unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let manifest = root.path().join("celox.toml");
    success(&invoke(
        elsewhere.path(),
        &["run", "--project", manifest.to_str().unwrap()],
    ));
    fs::write(
        &manifest,
        "[targets.only]\nsources = ['top.veryl']\ntop = 'Missing'\n",
    )
    .unwrap();
    success(&invoke(
        elsewhere.path(),
        &[
            "run",
            "--project",
            manifest.to_str().unwrap(),
            "--top",
            "Top",
        ],
    ));
}

#[test]
fn explicit_veryl_sources_accept_existing_project_settings() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("top.veryl"),
        "#[test(Top)] module Top { initial { $finish(); } }",
    )
    .unwrap();
    for settings in [
        "exclude = ['src/legacy/**']",
        "[test]\nsources = ['test_veryl']",
        "[simulation]\nmax_steps = 1000",
        "exclude = ['src/legacy/**']\n[test]\nsources = ['test_veryl']\n[simulation]\nmax_steps = 1000",
    ] {
        fs::write(root.path().join("celox.toml"), settings).unwrap();
        for command in [vec!["run"], vec!["vpi", "build"]] {
            let args = command
                .into_iter()
                .chain(["top.veryl", "--top", "Top", "--project", "celox.toml"])
                .collect::<Vec<_>>();
            success(&invoke(root.path(), &args));
        }
        assert!(root.path().join("celox.out").is_file());
    }
}

#[test]
fn project_errors_are_actionable() {
    let root = tempfile::tempdir().unwrap();
    let manifest = root.path().join("celox.toml");
    for (text, expected) in [
        ("sources = [", "invalid project"),
        ("soruces = []", "unknown field"),
        ("exclude = 1", "invalid project"),
        ("[test]\nsources = 1", "invalid project"),
        ("[simulation]\nmax_steps = -1", "invalid project"),
        (
            "sources = ['top.sv']\ntop = 'Top'\nopt_level = 'O3'",
            "invalid opt_level",
        ),
        (
            "sources = ['top.sv']\ntop = 'Top'\nmax_steps = 0",
            "max_steps must be positive",
        ),
        (
            "sources = ['top.sv']\n[targets.a]\ntop = 'A'\n[targets.b]\ntop = 'B'",
            "select --target NAME",
        ),
        (
            "sources = ['top.sv']\ndefault_target = 'missing'",
            "unknown target `missing`",
        ),
        (
            "sources = ['top.sv']\ntop = 'Top'\n[targets.a]\nsource = []",
            "unknown field",
        ),
        ("sources = ['top.sv']", "provide --top MODULE"),
        ("top = 'Top'", "provide sources"),
        (
            "sources = ['top.veryl']\ntop = 'Top'\ninclude_dirs = ['include']",
            "require SystemVerilog sources",
        ),
        (
            "sources = ['top.sv']\ntop = 'Top'\n[defines]\n'not-valid' = '1'",
            "invalid macro definition",
        ),
    ] {
        fs::write(&manifest, text).unwrap();
        rejected(&invoke(root.path(), &["run"]), expected);
    }
}

#[test]
fn filelist_errors_do_not_silently_skip_inputs_or_options() {
    let root = tempfile::tempdir().unwrap();
    for (text, expected) in [
        ("-f files.f", "recursive file list"),
        ("-f missing.f", "failed to open file list"),
        ("-f", "-f requires a value"),
        ("+incdir+", "empty +incdir+ path"),
        ("+define+", "invalid macro definition"),
        ("+define+123bad", "invalid macro definition"),
        ("-unsupported option", "unsupported file-list option"),
        ("\"missing quote", "unterminated quoted path"),
        ("/* missing comment end", "unterminated file-list comment"),
    ] {
        fs::write(root.path().join("files.f"), text).unwrap();
        rejected(
            &invoke(root.path(), &["run", "-f", "files.f", "--top", "Top"]),
            expected,
        );
    }
}

fn sv_project(root: &Path) {
    for dir in ["rtl/space dir", "lists/nested", "include", "work"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    fs::write(
        root.join("rtl/prelude.sv"),
        "package prelude; parameter int BASE = 1; endpackage",
    )
    .unwrap();
    fs::write(
        root.join("rtl/space dir/types.sv"),
        "package values; parameter int BASE = prelude::BASE; endpackage",
    )
    .unwrap();
    fs::write(root.join("rtl/dut.sv"), "module Dut(output logic [7:0] q);\n`include \"value.svh\"\nassign q = values::BASE + VALUE; endmodule").unwrap();
    fs::write(
        root.join("include/value.svh"),
        "localparam int VALUE = `RESULT;\n",
    )
    .unwrap();
    fs::write(root.join("tb.sv"), "module Tb; wire [7:0] q; Dut dut(q); initial begin #1; $display(\"q=%0d\", q); $finish; end endmodule").unwrap();
    fs::write(
        root.join("lists/common.f"),
        "# comment\n\"../rtl/space dir/types.sv\"\n/* block comment */ -f nested/dut.f\n",
    )
    .unwrap();
    fs::write(
        root.join("lists/nested/dut.f"),
        "+incdir+../../include\n+define+RESULT=20\n../../rtl/dut.sv // line comment\n",
    )
    .unwrap();
    fs::write(
        root.join("celox.toml"),
        r#"
        sources = ["rtl/prelude.sv"]
        filelists = ["lists/common.f"]
        default_target = "smoke"
        [defines]
        RESULT = "10"
        [targets.smoke]
        sources = ["tb.sv"]
        top = "Tb"
        opt_level = "O2"
        max_steps = 20
        [targets.smoke.defines]
        RESULT = "41"
        [targets.dut]
        top = "Dut"
    "#,
    )
    .unwrap();
}

#[test]
fn sv_projects_resolve_ordered_lists_includes_defines_and_targets() {
    let root = tempfile::tempdir().unwrap();
    sv_project(root.path());
    let output = invoke(&root.path().join("work"), &["run"]);
    success(&output);
    assert_eq!(output.stdout, b"q=42\n");
    let output = invoke(
        root.path(),
        &["run", "--target", "smoke", "-D", "RESULT=99"],
    );
    success(&output);
    assert_eq!(output.stdout, b"q=100\n");

    let output = invoke(
        root.path(),
        &["vpi", "build", "--target", "dut", "-o", "dut-sim"],
    );
    success(&output);
    let bytes = fs::read(root.path().join("dut-sim")).unwrap();
    let attached = celox::NativeProgramImage::discover_appended(&bytes)
        .unwrap()
        .unwrap();
    assert!(
        attached
            .image
            .reflection()
            .scopes()
            .iter()
            .any(|scope| scope.full_name == "Dut")
    );
}

// A file list names library sources by whatever extension the design uses;
// only a Veryl source makes the design a Veryl one.
#[test]
fn filelist_sources_of_any_extension_are_systemverilog() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("cells.vlib"),
        "module Cell(output logic [7:0] q); assign q = `RESULT; endmodule\n",
    )
    .unwrap();
    fs::write(
        root.path().join("tb.sv"),
        "module Tb; logic [7:0] q; Cell u(q); initial #1 $display(\"q=%0d\", q); endmodule\n",
    )
    .unwrap();
    fs::write(root.path().join("all.f"), "cells.vlib\ntb.sv\n").unwrap();
    let output = invoke(
        root.path(),
        &["run", "-f", "all.f", "--top", "Tb", "-DRESULT=42"],
    );
    success(&output);
    assert_eq!(output.stdout, b"q=42\n");
}

#[test]
fn standalone_filelists_and_cli_preprocessing_options_work_for_both_commands() {
    let root = tempfile::tempdir().unwrap();
    sv_project(root.path());
    fs::write(
        root.path().join("all.f"),
        "rtl/prelude.sv\n-f lists/common.f\n-Iinclude\n-DRESULT=41\n+define+UNUSED+OTHER=2\ntb.sv\n",
    )
    .unwrap();
    let output = invoke(
        root.path(),
        &["run", "-f", "all.f", "--top", "Tb", "-DRESULT=41"],
    );
    success(&output);
    assert_eq!(output.stdout, b"q=42\n");
    let output = invoke(
        root.path(),
        &[
            "vpi", "build", "-f", "all.f", "--top", "Dut", "-o", "raw-sim",
        ],
    );
    success(&output);

    let output = invoke(
        root.path(),
        &[
            "run",
            "rtl/prelude.sv",
            "rtl/space dir/types.sv",
            "rtl/dut.sv",
            "tb.sv",
            "--top",
            "Tb",
            "-I",
            "include",
            "-D",
            "RESULT=41",
        ],
    );
    success(&output);
    assert_eq!(output.stdout, b"q=42\n");
}

#[test]
fn native_build_applies_target_and_cli_signal_access_contracts() {
    use celox::{BigUint, NativeProgramInstance, SimBackend};
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("top.sv"), "module Top(input logic [7:0] a, output logic [7:0] y); logic [7:0] hidden; assign hidden=a+7; assign y=a+1; endmodule").unwrap();
    fs::write(
        root.path().join("celox.toml"),
        r#"
      sources = ["top.sv"]
      top = "Top"
      opt_level = "O0"
      live_signals = ["Top.bad_common"]
      force_signals = ["Top.bad_common"]
      [targets.selected]
      opt_level = "O2"
      live_signals = ["Top.hidden"]
      force_signals = ["Top.hidden"]
      [targets.empty]
      live_signals = []
      force_signals = []
    "#,
    )
    .unwrap();
    for arguments in [
        vec!["--target", "selected"],
        vec![
            "-O",
            "O2",
            "--live-signal",
            "Top.hidden",
            "--force-signal",
            "Top.hidden",
        ],
    ] {
        let output = invoke(
            root.path(),
            &[vec!["vpi", "build", "-o", "sim"], arguments].concat(),
        );
        success(&output);
        let bytes = fs::read(root.path().join("sim")).unwrap();
        let image = celox::NativeProgramImage::discover_appended(&bytes)
            .unwrap()
            .unwrap()
            .image;
        // Safety: this CLI invocation compiled the trusted test design.
        let mut sim = unsafe { NativeProgramInstance::from_image(image) }.unwrap();
        let lookup = |sim: &NativeProgramInstance, path: &str| {
            celox::ReflectionSignalId(
                sim.reflection()
                    .signals()
                    .iter()
                    .position(|signal| signal.full_name == path)
                    .unwrap() as u32,
            )
        };
        let a = lookup(&sim, "Top.a");
        let hidden = lookup(&sim, "Top.hidden");
        let signal = sim.reflection().signal(a).unwrap().signal;
        sim.backend_mut().set(signal, 11u8);
        sim.eval_comb().unwrap();
        let signal = sim.reflection().signal(hidden).unwrap().signal;
        assert_eq!(
            sim.backend().get_four_state(signal),
            (BigUint::from(18u8), BigUint::from(0u8))
        );
        assert!(!sim.force_signal(a, 1u8.into(), 0u8.into()));
        assert!(sim.force_signal(hidden, 40u8.into(), 0u8.into()));
    }
    success(&invoke(
        root.path(),
        &["vpi", "build", "--target", "empty", "-o", "empty"],
    ));
    success(&invoke(
        root.path(),
        &[
            "vpi",
            "build",
            "--no-live-signals",
            "--no-force-signals",
            "-o",
            "cleared",
        ],
    ));
    let output = invoke(
        root.path(),
        &[
            "vpi",
            "build",
            "--target",
            "selected",
            "--force-signal",
            "Top.typo",
        ],
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Top.typo"));
}

#[test]
fn top_parameters_merge_common_target_and_cli_without_editing_sv() {
    let root = tempfile::tempdir().unwrap();
    let source = "module Top #(parameter W=8, parameter V=1, parameter NEXT=V+1) (output logic [W-1:0] y); assign y=NEXT; initial begin #1; $display(\"v=%0d w=%0d\", y, $bits(y)); $finish; end endmodule";
    fs::write(root.path().join("top.sv"), source).unwrap();
    fs::write(
        root.path().join("celox.toml"),
        r#"
      sources = ["top.sv"]
      top = "Top"
      [parameters]
      W = 8
      V = 2
      [targets.wide.parameters]
      W = 16
      V = "0x1233"
    "#,
    )
    .unwrap();
    let output = invoke(root.path(), &["run", "--target", "wide"]);
    success(&output);
    assert_eq!(output.stdout, b"v=4660 w=16\n");
    let output = invoke(
        root.path(),
        &[
            "run",
            "--target",
            "wide",
            "-GV=0b11",
            "--parameter",
            "V=0o10",
        ],
    );
    success(&output);
    assert_eq!(output.stdout, b"v=9 w=16\n");
    assert_eq!(
        fs::read_to_string(root.path().join("top.sv")).unwrap(),
        source
    );
    success(&invoke(
        root.path(),
        &[
            "vpi",
            "build",
            "--target",
            "wide",
            "--param",
            "V=18446744073709551615",
            "-o",
            "sim",
        ],
    ));
    let mut sim = attached_simulation(&root.path().join("sim"));
    let signal = sim.signal("y");
    assert_eq!(sim.signal_layout(signal).width, 16);
    assert_eq!(sim.get(signal), 0u8.into());
    assert_eq!(
        fs::read_to_string(root.path().join("top.sv")).unwrap(),
        source
    );
    let output = invoke(root.path(), &["run", "--target", "wide", "-GMISSING=1"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("unknown top-level parameter override")
    );
}

#[test]
fn top_parameters_reach_veryl_run_and_native_build() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("tb.veryl"),
        "#[test(Top)] module Top #(param V: u32 = 1) { initial { $assert(V == 7); $finish(); } }",
    )
    .unwrap();
    success(&invoke(
        root.path(),
        &["run", "tb.veryl", "--top", "Top", "-G", "V=7"],
    ));
    fs::write(
        root.path().join("dut.veryl"),
        "module Top #(param W: u32 = 8, param V: u32 = 1) (y: output logic<W>) { assign y=V; }",
    )
    .unwrap();
    success(&invoke(
        root.path(),
        &[
            "vpi",
            "build",
            "dut.veryl",
            "--top",
            "Top",
            "-GW=16",
            "-GV=0x1234",
            "-o",
            "sim",
        ],
    ));
    let bytes = fs::read(root.path().join("sim")).unwrap();
    let image = celox::NativeProgramImage::discover_appended(&bytes)
        .unwrap()
        .unwrap()
        .image;
    // Safety: the CLI just compiled this test's source.
    let sim = unsafe { celox::NativeProgramInstance::from_image(image) }.unwrap();
    let signal = sim.signal_ref("Top.y").unwrap();
    assert_eq!(signal.width, 16);
    assert_eq!(
        celox::SimBackend::get_as::<u16>(sim.backend(), signal),
        0x1234
    );
    let output = invoke(
        root.path(),
        &["vpi", "build", "dut.veryl", "--top", "Top", "-GWIDHT=16"],
    );
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("unknown top-level parameter override")
    );
}

#[test]
fn invalid_parameter_assignments_are_rejected() {
    let root = tempfile::tempdir().unwrap();
    for value in [
        "V", "=1", "x.y=1", "V=", "V=--1", "V=1+2", "V=8'hG", "V=0x", "V=0b2", "V=_1",
    ] {
        let output = invoke(root.path(), &["run", "dut.sv", "--top", "Top", "-G", value]);
        rejected(&output, "parameter");
    }
}

#[test]
fn sv_parameter_literals_preserve_types_across_project_target_and_cli() {
    let root = tempfile::tempdir().unwrap();
    let source = r#"
        module Top #(parameter VENDOR="GENERIC", parameter NEG=3,
            parameter logic [64:0] WIDE=0, parameter logic [57:0] FILL=0,
            parameter logic [3:0] UNKNOWN=0)(output logic matched);
            assign matched=(VENDOR == "XILINX") && (NEG == -8) && (NEG < 0)
                && ($bits(NEG) == 32) && ($bits(VENDOR) == 48)
                && (WIDE == 65'h10000000000000001) && (FILL == 58'h3ffffffffffffff)
                && (UNKNOWN === 4'b10xz);
            initial begin #1; assert(matched) else $fatal(1,"literal parameter types");
                $display("ok"); $finish; end
        endmodule
    "#;
    fs::write(root.path().join("top.sv"), source).unwrap();
    fs::write(
        root.path().join("celox.toml"),
        r#"
        sources=["top.sv"]
        top="Top"
        [parameters]
        VENDOR="GENERIC"
        NEG=3
        FILL=0
        [targets.literals.parameters]
        VENDOR="XILINX"
        NEG=-8
        WIDE="65'h10000000000000001"
        FILL="'1"
        UNKNOWN="4'b10xz"
    "#,
    )
    .unwrap();
    let output = invoke(root.path(), &["run", "--target", "literals"]);
    success(&output);
    assert_eq!(output.stdout, b"ok\n");
    let args = [
        "--target",
        "literals",
        "-GVENDOR=0",
        "-GVENDOR=\"XILINX\"",
        "-GNEG=8",
        "-GNEG=-8",
        "-GFILL=0",
        "-GFILL='1",
    ];
    let output = invoke(root.path(), &[&["run"][..], &args].concat());
    success(&output);
    assert_eq!(output.stdout, b"ok\n");
    assert_eq!(
        fs::read_to_string(root.path().join("top.sv")).unwrap(),
        source
    );
    success(&invoke(
        root.path(),
        &[&["vpi", "build"][..], &args, &["-o", "sim"]].concat(),
    ));
    let mut sim = attached_simulation(&root.path().join("sim"));
    let matched = sim.signal("matched");
    assert_eq!(sim.get(matched), 1u8.into());
    assert_eq!(
        fs::read_to_string(root.path().join("top.sv")).unwrap(),
        source
    );
}

#[test]
fn state_mode_merges_project_target_and_cli_for_run_and_native_build() {
    let root = tempfile::tempdir().unwrap();
    let timed = r#"
        module Top(output logic[3:0] y);
            logic[3:0] uninitialized;
            assign y=uninitialized;
            initial begin #1; $display("value=%b",y); $finish; end
        endmodule
    "#;
    fs::write(
        root.path().join("celox.toml"),
        "sources=['top.sv']\ntop='Top'\nfour_state=true\n[targets.two]\nfour_state=false\n",
    )
    .unwrap();
    for (args, expected, is_four) in [
        (vec![], "value=xxxx\n", true),
        (vec!["--two-state"], "value=0000\n", false),
        (vec!["--target", "two"], "value=0000\n", false),
        (
            vec!["--target", "two", "--four-state"],
            "value=xxxx\n",
            true,
        ),
    ] {
        fs::write(root.path().join("top.sv"), timed).unwrap();
        let run = invoke(root.path(), &[&["run"][..], &args].concat());
        success(&run);
        assert_eq!(String::from_utf8(run.stdout).unwrap(), expected);
        success(&invoke(
            root.path(),
            &[&["vpi", "build"][..], &args, &["-o", "sim"]].concat(),
        ));
        let mut sim = attached_simulation(&root.path().join("sim"));
        let y = sim.signal("y");
        let (value, mask) = sim.get_four_state(y);
        assert_eq!(
            mask.to_u64_digits(),
            if is_four { vec![15] } else { vec![] }
        );
        if !is_four {
            assert_eq!(value.to_u64_digits(), Vec::<u64>::new());
        }
    }
}

#[test]
fn sv_literal_parameters_are_rejected_for_veryl_in_both_commands() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("top.veryl"),
        "module Top #(param W:u32=8) (y:output logic<W>) { assign y=0; }",
    )
    .unwrap();
    for prefix in [&["run"][..], &["vpi", "build"][..]] {
        let output = invoke(
            root.path(),
            &[prefix, &["top.veryl", "--top", "Top", "-GW=-8"]].concat(),
        );
        rejected(&output, "SV parameter literals require");
    }
}

#[test]
fn veryl_native_images_preserve_the_selected_state_mode() {
    for with_metadata in [false, true] {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("top.veryl"),
            "module Top (y:output logic<4>) { assign y=3; }",
        )
        .unwrap();
        if with_metadata {
            fs::write(
                root.path().join("Veryl.toml"),
                "[project]\nname='state_mode'\nversion='0.1.0'\n",
            )
            .unwrap();
        }
        for (flag, four_state) in [("--two-state", false), ("--four-state", true)] {
            let output = invoke(
                root.path(),
                &[
                    "vpi",
                    "build",
                    "top.veryl",
                    "--top",
                    "Top",
                    flag,
                    "-o",
                    "sim",
                ],
            );
            success(&output);
            let bytes = fs::read(root.path().join("sim")).unwrap();
            let image = celox::NativeProgramImage::discover_appended(&bytes)
                .unwrap()
                .unwrap()
                .image;
            // Safety: the CLI compiled this test's source into this image.
            let instance = unsafe { celox::NativeProgramInstance::from_image(image) }.unwrap();
            assert_eq!(instance.four_state(), four_state);
        }
    }
}

#[test]
fn sv_cli_defaults_to_two_state_for_run_and_native_images() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("top.sv"),
        r#"module Top(output logic[3:0] y);
      logic[3:0] uninitialized;
      assign y=uninitialized;
      initial begin #1; $display("value=%b", y); $finish; end
    endmodule"#,
    )
    .unwrap();
    let run = invoke(root.path(), &["run", "top.sv", "--top", "Top"]);
    success(&run);
    assert_eq!(run.stdout, b"value=0000\n");
    // A VPI image runs no process.
    fs::write(
        root.path().join("top.sv"),
        "module Top(output logic[3:0] y); logic[3:0] uninitialized; assign y=uninitialized; endmodule",
    )
    .unwrap();
    success(&invoke(
        root.path(),
        &["vpi", "build", "top.sv", "--top", "Top", "-o", "sim"],
    ));
    let bytes = fs::read(root.path().join("sim")).unwrap();
    let image = celox::NativeProgramImage::discover_appended(&bytes)
        .unwrap()
        .unwrap()
        .image;
    // Safety: this test compiled the source into the image above.
    let instance = unsafe { celox::NativeProgramInstance::from_image(image) }.unwrap();
    assert!(!instance.four_state());
}

#[test]
fn timescale_reaches_run_and_native_images_with_target_and_cli_precedence() {
    let root = tempfile::tempdir().unwrap();
    let timed = r#"
`timescale 1ns/1ps
module Top(input bit clk, output bit q);
    always_ff @(posedge clk) q <= !q;
    initial begin
        $display("SCALE %0d %0d", $timeprecision(), $timeprecision($root));
        #1ns $finish;
    end
endmodule
"#;
    // A VPI image runs no process.
    let untimed = r#"
`timescale 1ns/1ps
module Top(input bit clk, output bit q);
    always_ff @(posedge clk) q <= !q;
endmodule
"#;
    fs::write(
        root.path().join("celox.toml"),
        r#"
sources = ["top.sv"]
top = "Top"
timescale = "1ns/10fs"
[targets.fine]
timescale = "1ns/1fs"
"#,
    )
    .unwrap();
    for (options, precision) in [
        (vec![], -14),
        (vec!["--target", "fine"], -15),
        (vec!["--target", "fine", "--timescale", "10ns/100fs"], -13),
        (vec!["--timescale", "1ns/10ps"], -12),
    ] {
        fs::write(root.path().join("top.sv"), timed).unwrap();
        let output = invoke(root.path(), &[vec!["run"], options.clone()].concat());
        success(&output);
        assert!(
            String::from_utf8_lossy(&output.stdout).contains(&format!("SCALE -12 {precision}")),
            "{output:?}"
        );
        fs::write(root.path().join("top.sv"), untimed).unwrap();
        success(&invoke(
            root.path(),
            &[vec!["vpi", "build", "-o", "sim"], options].concat(),
        ));
        let bytes = fs::read(root.path().join("sim")).unwrap();
        // Safety: the test compiled this trusted runtime itself.
        let instance =
            unsafe { celox::NativeProgramInstance::from_attached_bytes(&bytes) }.unwrap();
        assert_eq!(instance.time_precision().exponent(), precision);
    }
    fs::write(root.path().join("top.sv"), timed).unwrap();
    rejected(
        &invoke(root.path(), &["run", "--timescale", "1ps/1ns"]),
        "invalid timescale",
    );
    fs::write(
        root.path().join("celox.toml"),
        "sources=['top.sv']\ntop='Top'\ntimescale='1ns/2fs'",
    )
    .unwrap();
    rejected(&invoke(root.path(), &["run"]), "invalid timescale");
}

/// The timed simulation of the design an executable built by `vpi build`
/// carries, for a design with processes.
fn attached_simulation(executable: &Path) -> celox::Simulation<celox::NativeBackend> {
    let bytes = fs::read(executable).unwrap();
    let image = celox::NativeProgramImage::discover_appended(&bytes)
        .unwrap()
        .unwrap()
        .image;
    assert!(image.has_processes());
    celox::Simulation::from_sv_sources(Vec::new(), "")
        .build_native_from_image(image)
        .unwrap()
}

#[test]
fn single_unit_reads_repeated_root_paths_once_but_expands_each_include() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("inputs.f"), "pkg.sv\ntop.sv\npkg.sv\n").unwrap();
    fs::write(
        root.path().join("pkg.sv"),
        "package P; localparam int N = 42; endpackage",
    )
    .unwrap();
    fs::write(
        root.path().join("field.svh"),
        "localparam int `NAME = P::N;",
    )
    .unwrap();
    fs::write(
        root.path().join("top.sv"),
        r#"module Top;
            `define NAME first
            `include "field.svh"
            `undef NAME
            `define NAME second
            `include "field.svh"
            initial $display("%0d %0d", first, second);
        endmodule"#,
    )
    .unwrap();
    let output = invoke(root.path(), &["run", "-f", "inputs.f", "--top", "Top"]);
    success(&output);
    assert_eq!(output.stdout, b"42 42\n");

    let separate = invoke(
        root.path(),
        &["run", "-f", "inputs.f", "--top", "Top", "--separate-units"],
    );
    assert!(!separate.status.success());
    let error = String::from_utf8_lossy(&separate.stderr);
    assert!(
        error.contains("Duplicate package declaration: P"),
        "{error}"
    );
}

#[test]
fn single_unit_shares_header_macros_and_unit_declarations_in_filelist_order() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("include")).unwrap();
    fs::write(
        root.path().join("include/defs.vh"),
        "`define WIDTH 8\n`define ADD(x) ((x)+1)\n`undef COMMAND\n",
    )
    .unwrap();
    fs::write(
        root.path().join("defs.h"),
        "`include \"defs.vh\"\ntypedef logic [`WIDTH-1:0] Word;\nlocalparam Word VALUE=41;\n",
    )
    .unwrap();
    fs::write(
        root.path().join("dut.sv"),
        "module Dut(output Word y); assign y=`ADD(VALUE); endmodule\n`undef WIDTH\n",
    )
    .unwrap();
    fs::write(root.path().join("tb.sv"), "`ifdef WIDTH\ninvalid\n`endif\n`ifdef COMMAND\ninvalid\n`endif\nmodule Tb; wire [7:0] y; Dut dut(y); initial begin #1; $display(\"y=%0d\",y); $finish; end endmodule").unwrap();
    fs::write(root.path().join("all.f"), "defs.h\ndut.sv\ntb.sv\n").unwrap();
    let args = [
        "run",
        "-f",
        "all.f",
        "--top",
        "Tb",
        "-Iinclude",
        "-DCOMMAND",
        "--single-unit",
    ];
    let output = invoke(root.path(), &args);
    success(&output);
    assert_eq!(output.stdout, b"y=42\n");
    let output = invoke(root.path(), &args[..args.len() - 1]);
    success(&output);
    assert_eq!(output.stdout, b"y=42\n");
    let mut separate = args[..args.len() - 1].to_vec();
    separate.push("--separate-units");
    assert!(
        !invoke(root.path(), &separate).status.success(),
        "separate files must not share source macros"
    );
    success(&invoke(
        root.path(),
        &[
            "vpi",
            "build",
            "-f",
            "all.f",
            "--top",
            "Dut",
            "-Iinclude",
            "--single-unit",
            "-o",
            "dut-sim",
        ],
    ));
    fs::write(root.path().join("celox.toml"), "sources=['defs.h','dut.sv','tb.sv']\ninclude_dirs=['include']\ntop='Tb'\nsingle_unit=true\n[targets.separate]\nsingle_unit=false\n").unwrap();
    let output = invoke(root.path(), &["run"]);
    success(&output);
    assert_eq!(output.stdout, b"y=42\n");
    assert!(
        !invoke(root.path(), &["run", "--separate-units"])
            .status
            .success()
    );
    assert!(
        !invoke(root.path(), &["run", "--target", "separate"])
            .status
            .success()
    );
    success(&invoke(
        root.path(),
        &["run", "--target", "separate", "--single-unit"],
    ));
}

#[test]
fn separate_units_resolve_relative_headers_without_command_macros_or_include_paths() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("rtl")).unwrap();
    fs::write(root.path().join("rtl/width.svh"), "`define WIDTH 8\n").unwrap();
    fs::write(
        root.path().join("rtl/child.sv"),
        "`include \"width.svh\"\nmodule Child(output logic [`WIDTH-1:0] y); assign y=42; endmodule",
    )
    .unwrap();
    fs::write(root.path().join("tb.sv"), "`ifdef WIDTH\ninvalid\n`endif\nmodule Tb; wire [7:0] y; Child dut(y); initial begin #1; $display(\"y=%0d\",y); $finish; end endmodule").unwrap();
    let output = invoke(
        root.path(),
        &[
            "run",
            "rtl/child.sv",
            "tb.sv",
            "--top",
            "Tb",
            "--separate-units",
        ],
    );
    success(&output);
    assert_eq!(output.stdout, b"y=42\n");
}

#[test]
fn non_utf8_source_and_header_comments_are_allowed_by_default() {
    let root = tempfile::tempdir().unwrap();
    let top = root.path().join("tb.sv");
    fs::write(&top, b"// \xa9\n`include \"value.svh\"\nmodule Tb; initial begin $display(\"value=%0d\", `VALUE); $finish; end endmodule").unwrap();
    fs::write(
        root.path().join("value.svh"),
        b"/* \xff */\n`define VALUE 42\n",
    )
    .unwrap();
    for mode in ["--single-unit", "--separate-units"] {
        let output = invoke(root.path(), &["run", "tb.sv", "--top", "Tb", mode]);
        success(&output);
        assert_eq!(output.stdout, b"value=42\n");
        let output = invoke(
            root.path(),
            &[
                "run",
                "tb.sv",
                "--top",
                "Tb",
                mode,
                "--strict-source-encoding",
            ],
        );
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("utf-8"));
    }
    fs::write(&top, "`include \"value.svh\"\nmodule Tb; endmodule").unwrap();
    fs::write(root.path().join("celox.toml"), "sources=['tb.sv']\ntop='Tb'\nstrict_source_encoding=true\n[targets.compat]\nstrict_source_encoding=false\n").unwrap();
    let output = invoke(root.path(), &["run"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot read include"));
    success(&invoke(root.path(), &["run", "--target", "compat"]));
}

#[test]
fn macro_expansion_preserves_operator_boundaries_in_both_compilation_modes() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("tb.sv"), "`define NEG -\n`define POS +\n`define DIGIT 3\n`define WIDTH 4\n`define DIV /\nmodule Tb; int y; initial begin y=`NEG-1; $display(\"y=%0d\", y); y=`POS+1; $display(\"y=%0d\", y); y=4'd`DIGIT; $display(\"y=%0d\", y); y=`WIDTH'd3; $display(\"y=%0d\", y); y=6`DIV/*block*/2; $display(\"y=%0d\", y); y=6`DIV//line\n2; $display(\"y=%0d\", y); $finish; end endmodule").unwrap();
    for mode in ["--single-unit", "--separate-units"] {
        let output = invoke(root.path(), &["run", "tb.sv", "--top", "Tb", mode]);
        success(&output);
        assert_eq!(output.stdout, b"y=1\ny=1\ny=3\ny=3\ny=3\ny=3\n");
    }
}

#[test]
fn expanded_escaped_identifiers_are_terminated_before_block_and_line_comments() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("tb.sv"), "`define ESC1 \\escaped1\n`define ESC2 \\escaped2\nmodule Tb; wire `ESC1/*block*/ =1'b1; wire `ESC2//line\n=1'b0; wire \\literal/*part*/ =1'b1; initial begin #1; $display(\"%b%b%b\", \\escaped1 , \\escaped2 , \\literal/*part*/ ); $finish; end endmodule").unwrap();
    for mode in [None, Some("--single-unit"), Some("--separate-units")] {
        let mut args = vec!["run", "tb.sv", "--top", "Tb"];
        args.extend(mode);
        let output = invoke(root.path(), &args);
        success(&output);
        assert_eq!(output.stdout, b"101\n");
    }
}

#[test]
fn line_comments_at_included_file_eof_do_not_swallow_the_caller() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("header.svh"),
        "// header without final newline",
    )
    .unwrap();
    fs::write(root.path().join("tb.sv"), "`include \"header.svh\"\nmodule Tb; initial begin $display(\"alive\"); $finish; end endmodule").unwrap();
    for mode in ["--single-unit", "--separate-units"] {
        let output = invoke(root.path(), &["run", "tb.sv", "--top", "Tb", mode]);
        success(&output);
        assert_eq!(output.stdout, b"alive\n");
    }
}

/// Build `source` into the shared library `name` under `root` with the
/// host's C compiler.
#[cfg(target_os = "linux")]
fn c_library(root: &Path, name: &str, source: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let c_source = path.with_extension("c");
    fs::write(&c_source, source).unwrap();
    let compiled = std::process::Command::new("cc")
        .args(["-shared", "-fPIC", "-o"])
        .arg(&path)
        .arg(&c_source)
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn dpi_libraries_link_from_the_project_the_target_and_the_command_line() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    fs::write(
        root.join("top.sv"),
        r#"import "DPI-C" function int scale(input int value);
        import "DPI-C" function string greeting(input string name);
        module Top;
            import "DPI-C" function void fill(output longint data);
            longint data;
            initial begin
                fill(data);
                $display("%0d %s %h", scale(4), greeting("celox"), data);
                $finish;
            end
        endmodule"#,
    )
    .unwrap();
    c_library(
        root,
        "lib/base.so",
        r#"#include <stdio.h>
        int scale(int value) { return value * 10; }
        const char *greeting(const char *name) {
            static char buffer[64];
            snprintf(buffer, sizeof buffer, "hello %s", name);
            return buffer;
        }
        void fill(long long *data) { *data = 0x1122334455667788LL; }"#,
    );
    // An earlier library provides a function first.
    c_library(
        root,
        "lib/scale.so",
        "int scale(int value) { return value * 2; }",
    );
    fs::write(
        root.join("celox.toml"),
        r#"
        sources = ["top.sv"]
        top = "Top"
        default_target = "base"
        [targets.base]
        dpi_libs = ["lib/base.so"]
        [targets.scaled]
        dpi_libs = ["lib/scale.so", "lib/base.so"]
        [targets.unlinked]
    "#,
    )
    .unwrap();
    let nested = root.join("nested");
    fs::create_dir_all(&nested).unwrap();
    for state in ["--two-state", "--four-state"] {
        let output = invoke(&nested, &["run", state]);
        success(&output);
        assert_eq!(output.stdout, b"40 hello celox 1122334455667788\n");
    }
    let output = invoke(root, &["run", "--target", "scaled"]);
    success(&output);
    assert_eq!(output.stdout, b"8 hello celox 1122334455667788\n");
    // Command-line libraries resolve from the working directory and follow
    // those of the project.
    let output = invoke(
        &nested,
        &["run", "--target", "unlinked", "--dpi-lib", "../lib/base.so"],
    );
    success(&output);
    assert_eq!(output.stdout, b"40 hello celox 1122334455667788\n");
    let output = invoke(
        root,
        &["run", "top.sv", "--top", "Top", "--dpi-lib", "lib/scale.so"],
    );
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("is not provided by any registered function or library"),
        "{stderr}"
    );
    let output = invoke(
        root,
        &["run", "--target", "unlinked", "--dpi-lib", "missing.so"],
    );
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("cannot load DPI-C library"), "{stderr}");
    let output = invoke(root, &["vpi", "build", "-o", "sim"]);
    rejected(&output, "DPI-C libraries are linked by `celox run` only");
}

#[cfg(target_os = "linux")]
#[test]
fn dpi_callbacks_use_only_instances_under_the_requested_top() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    fs::write(
        root.join("top.sv"),
        r#"module Leaf #(parameter type T = int);
    import "DPI-C" context function int echo(input T value);
    initial begin
        if (echo(T'(42)) != 42) $fatal(1, "DPI value");
        $display("PASS");
    end
endmodule
module Proxy #(parameter type T = int);
    Leaf #(T) u();
endmodule
module top;
    Proxy #(int) selected();
endmodule
module Other;
    Proxy #(shortint) alternate();
endmodule
module Second;
    Proxy #(int) also_selected();
endmodule
module Both;
    top a();
    Other b();
endmodule"#,
    )
    .unwrap();
    fs::write(
        root.join("model.c"),
        r#"#include "sv_dpi.h"
int echo(int value) { return value; }"#,
    )
    .unwrap();
    let run = |tops: &[&str]| {
        let mut args = vec!["run", "top.sv", "--dpi-source", "model.c"];
        for &top in tops {
            args.extend(["--top", top]);
        }
        invoke(root, &args)
    };
    for tops in [&["top"][..], &["top", "Second"]] {
        let output = run(tops);
        success(&output);
        assert_eq!(
            String::from_utf8_lossy(&output.stdout)
                .matches("PASS")
                .count(),
            tops.len()
        );
    }
    for tops in [&["Both"][..], &["top", "Other"]] {
        let bad = run(tops);
        let stderr = String::from_utf8_lossy(&bad.stderr);
        assert!(!bad.status.success());
        assert!(
            stderr.contains("incompatible DPI-C callback layouts"),
            "{stderr}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn dpi_callback_layout_uses_top_parameter_values() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    fs::write(
        root.join("top.sv"),
        r#"module Child #(parameter int W = 1);
    typedef struct { int lanes[W]; } payload_t;
    import "DPI-C" context function int inspect(input payload_t value);
    payload_t data;
    initial begin
        data.lanes[2] = 42;
        if (inspect(data) != 42) $fatal(1, "layout");
        $display("PASS");
    end
endmodule
module top #(parameter int N = 2, parameter int OFFSET = 0);
    if (N > 2) begin: selected
        Child #(.W(N + OFFSET)) u();
    end
endmodule
module Other #(parameter int N = 8);
    Child #(N + 1) other();
endmodule
config Run;
    design top;
    instance top use #(.N(4), .OFFSET(-1));
endconfig
config Override;
    design top;
    instance top use #(.N(5), .OFFSET(-1));
endconfig
config Both;
    design top Other;
    instance top use #(.N(3));
    instance Other use #(.N(2));
endconfig"#,
    )
    .unwrap();
    fs::write(
        root.join("model.c"),
        r#"#include "sv_dpi.h"
_Static_assert(sizeof(payload_t) == 3*sizeof(int), "expected three lanes");
int inspect(const payload_t *value) { return value->lanes[2]; }"#,
    )
    .unwrap();
    for (top, overrides, calls) in [
        ("top", &["-GN=4", "-GOFFSET=-1"][..], 1),
        ("top", &["-GN=5", "-GOFFSET=4'she"], 1),
        ("Run:config", &[], 1),
        ("work.Override:config", &["-GN=4"], 1),
        ("Both:config", &[], 2),
    ] {
        let mut args = vec!["run", "top.sv", "--top", top, "--dpi-source", "model.c"];
        args.extend_from_slice(overrides);
        let output = invoke(root, &args);
        success(&output);
        assert_eq!(
            String::from_utf8_lossy(&output.stdout)
                .matches("PASS")
                .count(),
            calls,
            "{top}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn dpi_callback_layout_tracks_configured_children() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    fs::write(
        root.join("top.sv"),
        r#"module Source #(parameter int W = 2);
    import "DPI-C" function shortint inspect(input shortint v);
    initial $fatal(1, "Source should have been replaced");
endmodule
module Empty #(parameter int W = 2);
endmodule
module Model #(parameter int W = 2);
    typedef struct { int lanes[W]; } payload_t;
    import "DPI-C" context function int inspect(input payload_t p);
    payload_t data;
    initial begin
        data.lanes[2] = 42;
        if (inspect(data) != 42) $fatal(1, "layout");
        $display("PASS");
    end
endmodule
module Pair #(parameter int N = 2);
    Source #(N) first(), second();
endmodule
module top;
    Pair a(), b();
endmodule
config Run;
    design top;
    cell Source use Empty;
    instance top.b.second use Model #(.W(N+1));
endconfig
config Conflict;
    design top;
    cell Source use Model #(.W(3));
    instance top.a.second use Model #(.W(4));
endconfig"#,
    )
    .unwrap();
    fs::write(
        root.join("model.c"),
        r#"#include "sv_dpi.h"
_Static_assert(sizeof(payload_t) == 3*sizeof(int), "expected three lanes");
int inspect(const payload_t *p) { return p->lanes[2]; }"#,
    )
    .unwrap();
    let run = |top: &str| {
        invoke(
            root,
            &["run", "top.sv", "--top", top, "--dpi-source", "model.c"],
        )
    };
    let output = run("Run:config");
    success(&output);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout)
            .matches("PASS")
            .count(),
        1
    );
    let bad = run("Conflict:config");
    assert!(!bad.status.success());
    let stderr = String::from_utf8_lossy(&bad.stderr);
    assert!(
        stderr.contains("incompatible DPI-C callback layouts"),
        "{stderr}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn dpi_legacy_warnings_survive_callback_rewriting() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    fs::write(
        root.join("top.sv"),
        r#"module Top;
    import
"DPI" context task drive();
`line 83 "device.svh" 0
    export "DPI" function echo;
    function int echo(int x); return x; endfunction
    initial drive();
endmodule"#,
    )
    .unwrap();
    fs::write(
        root.join("model.c"),
        r#"#include "sv_dpi.h"
int drive(void) { return 0; }"#,
    )
    .unwrap();
    let output = invoke(
        root,
        &["run", "top.sv", "--top", "Top", "--dpi-source", "model.c"],
    );
    success(&output);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        stderr.matches("\"DPI\" is deprecated").count(),
        2,
        "{stderr}"
    );
    assert!(stderr.contains("top.sv:3:1"), "{stderr}");
    assert!(stderr.contains("device.svh:83:12"), "{stderr}");
    assert!(!stderr.contains("celox_dpi_legacy"), "{stderr}");
    assert!(
        stderr.contains("\"DPI-C\"") && stderr.contains("changes to the C code"),
        "{stderr}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn dpi_mixed_c_and_cpp_sources_can_call_a_timed_export() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    fs::write(
        root.join("top.sv"),
        r#"module Top;
    import "DPI-C" context task drive(output int value);
    export "DPI-C" task tick;
    task automatic tick(inout int v);
        #2;
        v++;
    endtask
    initial begin
        int value;
        drive(value);
        if ($time != 2 || value != 42) $fatal(1, "wrong C++ result");
    end
endmodule"#,
    )
    .unwrap();
    // Keep a C-only keyword and a C++ standard library dependency in
    // the same model. The generated header gives drive C linkage.
    fs::write(
        root.join("model.c"),
        "void base(int *restrict v) { *v = 40; }",
    )
    .unwrap();
    fs::write(
        root.join("model.cc"),
        r#"#include "sv_dpi.h"
#include <vector>
extern "C" void base(int *);
int increment(const std::vector<int>&);
int drive(int *value) {
    base(value);
    std::vector<int> values{*value};
    if (tick(&values.front())) return 1;
    *value = increment(values);
    return 0;
}"#,
    )
    .unwrap();
    fs::write(
        root.join("model.cpp"),
        r#"#include <string>
#include <vector>
int increment(const std::vector<int>& values) {
    return std::stoi(std::to_string(values.at(0))) + 1;
}"#,
    )
    .unwrap();
    success(&invoke(
        root,
        &[
            "run",
            "top.sv",
            "--top",
            "Top",
            "--dpi-source",
            "model.c",
            "--dpi-source",
            "model.cc",
            "--dpi-source",
            "model.cpp",
        ],
    ));
}

#[cfg(target_os = "linux")]
#[test]
fn dpi_caller_locations_survive_nested_includes_and_macro_calls() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    fs::write(
        root.join("top.sv"),
        r#"module Top;
    import "DPI-C" context function int check_site(input string file, input int line);
`line 80 "mapped top.sv" 0
    `include "checks.svh"
    initial begin
        `CHECK("mapped top.sv", 82)
        if (!check_site("mapped top.sv", 83)) $fatal(1, "root");
        `CHECK({"mapped ",
                "top.sv"}, 84)
        if (!check_site("mapped top.sv", 86)) $fatal(1, "after multiline call");
    end
endmodule"#,
    )
    .unwrap();
    fs::write(
        root.join("checks.svh"),
        r#"`define CHECK(F, N) if (!check_site(F, N)) $fatal(1, "wrong caller");
initial begin
    `CHECK("checks.svh", 3)
    `include "inner.svh"
    `CHECK("checks.svh", 5)
end // no final newline"#,
    )
    .unwrap();
    fs::write(root.join("inner.svh"), r#"`CHECK("inner.svh", 1)"#).unwrap();
    fs::write(
        root.join("model.c"),
        r#"#include "sv_dpi.h"
#include <string.h>
int check_site(const char *expected, int n) {
    const char *file = NULL;
    int line = 0;
    return svGetCallerInfo(&file, &line) && file && strstr(file, expected) && n == line;
}"#,
    )
    .unwrap();
    for mode in ["--single-unit", "--separate-units"] {
        success(&invoke(
            root,
            &[
                "run",
                "top.sv",
                "--top",
                "Top",
                "--dpi-source",
                "model.c",
                mode,
            ],
        ));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn dpi_logic_part_selects_accept_a_precompiled_pointer_and_both_cpp_forms() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    fs::write(
        root.join("top.sv"),
        r#"module Top;
    import "DPI-C" function int exercise();
    initial if (exercise() != 0) $fatal(1, "packed part-select ABI");
endmodule"#,
    )
    .unwrap();
    // Compile against independent declarations, just like a prebuilt
    // model using Verilator's svdpi.h. Exercise both sides of bit 32.
    c_library(
        root,
        "model.so",
        r#"#include <stdint.h>
typedef struct { uint32_t c, d; } svLogicVec32;
extern void svPutPartSelectLogic(void *, const svLogicVec32 *, int, int);
extern void svPutPartSelectBit(void *, uint32_t, int, int);
int exercise(void) {
    svLogicVec32 dest[2] = {{3, 9}, {64, 32}};
    const svLogicVec32 src = {0x65, 0xa6};
    svPutPartSelectLogic(dest, &src, 29, 8);
    if (dest[0].c != 0xa0000003u || dest[0].d != 0xc0000009u ||
        dest[1].c != 0x4c || dest[1].d != 0x34) return 1;
    uint32_t bits[2] = {3, 64};
    svPutPartSelectBit(bits, 0x65, 29, 8);
    if (bits[0] != 0xa0000003u || bits[1] != 0x4c) return 2;
    return 0;
}"#,
    );
    success(&invoke(
        root,
        &["run", "top.sv", "--top", "Top", "--dpi-lib", "model.so"],
    ));
    fs::write(
        root.join("model.cpp"),
        r#"#include "sv_dpi.h"
extern "C" int exercise() {
    svLogicVec32 words[2]{};
    const svLogicVec32 part{0x65, 0xa6};
    svPutPartSelectLogic(words, &part, 29, 8);
    svPutPartSelectLogic(words, part, 8, 8);
    return words[0].c != 0xa0006500u || words[0].d != 0xc000a600u ||
           words[1].c != 0x0c || words[1].d != 0x14;
}"#,
    )
    .unwrap();
    success(&invoke(
        root,
        &["run", "top.sv", "--top", "Top", "--dpi-source", "model.cpp"],
    ));
}

#[cfg(target_os = "linux")]
#[test]
fn dpi_logic_part_selects_use_the_selected_by_value_abi() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let sv = r#"module Top;
    import "DPI-C" function int exercise();
    initial if (exercise() != 0) $fatal(1, "logic part select by value");
endmodule"#;
    fs::write(root.join("top.sv"), sv).unwrap();
    let args = [
        "run",
        "top.sv",
        "--top",
        "Top",
        "--dpi-logic-part-select",
        "value",
    ];
    let missing = invoke(root, &args);
    assert!(!missing.status.success());
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("requires --dpi-source or a DPI library")
    );

    // The shared object has no access to Celox's header or inline adapters.
    let independent = r#"#include <stdint.h>
typedef struct { uint32_t c, d; } svLogicVec32;
typedef void *svLogicPackedArrRef;
extern void svPutPartSelectLogic(svLogicPackedArrRef, svLogicVec32, int, int);
"#;
    let caller = r#"
typedef void (*put_t)(svLogicPackedArrRef, svLogicVec32, int, int);
#ifdef __cplusplus
extern "C"
#else
_Static_assert(_Generic(&svPutPartSelectLogic, put_t: 1, default: 0), "expected by value");
#endif
int exercise(void) {
    put_t put = svPutPartSelectLogic;
    svLogicVec32 dest[2] = {{3, 9}, {64, 32}};
    const svLogicVec32 word = {0x65, 0xa6};
    put(dest, word, 29, 8);
    return dest[0].c != 0xa0000003u || dest[0].d != 0xc0000009u ||
           dest[1].c != 0x4c || dest[1].d != 0x34;
}"#;
    c_library(root, "model.so", &[independent, caller].concat());
    let library = [&args[..], &["--dpi-lib", "model.so"]].concat();
    success(&invoke(root, &library));
    for name in ["model_with_header.c", "model.cpp"] {
        fs::write(
            root.join(name),
            ["#include \"sv_dpi.h\"\n", caller].concat(),
        )
        .unwrap();
        success(&invoke(
            root,
            &[&args[..], &["--dpi-source", name]].concat(),
        ));
    }
    fs::write(
        root.join("top.sv"),
        sv.replace("function int", "context function int"),
    )
    .unwrap();
    success(&invoke(root, &library));
}

#[cfg(target_os = "linux")]
#[test]
fn dpi_library_calls_an_exported_function_in_its_import_scope() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    fs::write(
        root.join("top.sv"),
        r#"
        module Top;
            int offset = 7;
            import "DPI-C" context function int round_trip(input int x);
            export "DPI-C" function add_offset;
            function automatic int add_offset(input int x);
                return x + offset;
            endfunction
            initial begin
                int y;
                y = round_trip(35);
                $display("round trip %0d", y);
                $finish;
            end
        endmodule
    "#,
    )
    .unwrap();
    c_library(
        root,
        "model.so",
        r#"
        void *svGetScope(void);
        int add_offset(int);
        int round_trip(int x) {
            return svGetScope() ? add_offset(x) : -1;
        }
    "#,
    );
    let output = invoke(
        root,
        &["run", "top.sv", "--top", "Top", "--dpi-lib", "model.so"],
    );
    success(&output);
    assert_eq!(output.stdout, b"round trip 42\n");
}

#[test]
fn run_infers_sole_top_module_for_sv_and_veryl_and_rejects_ambiguity() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();

    // 1. Single SystemVerilog module without --top.
    fs::write(
        root.join("single.sv"),
        r#"
        module SingleTop;
            initial begin
                $display("inferred single sv");
                $finish;
            end
        endmodule
        "#,
    )
    .unwrap();
    let output = invoke(root, &["run", "single.sv"]);
    success(&output);
    assert_eq!(output.stdout, b"inferred single sv\n");

    // 2. Multi-file SV hierarchy: Tb instantiates Dut, so Tb is the sole top.
    fs::write(
        root.join("dut.sv"),
        r#"
        module Dut(input logic [7:0] a, output logic [7:0] y);
            assign y = a + 8'd1;
        endmodule
        "#,
    )
    .unwrap();
    fs::write(
        root.join("tb.sv"),
        r#"
        module Tb;
            logic [7:0] a, y;
            Dut u_dut(.a(a), .y(y));
            initial begin
                a = 8'd41;
                #1;
                $display("y=%0d", y);
                $finish;
            end
        endmodule
        "#,
    )
    .unwrap();
    let output = invoke(root, &["run", "dut.sv", "tb.sv"]);
    success(&output);
    assert_eq!(output.stdout, b"y=42\n");

    // 3. Ambiguous multi-top SV sources list every candidate.
    fs::write(
        root.join("ambiguous.sv"),
        r#"
        module Alpha;
            initial $finish;
        endmodule
        module Beta;
            initial $finish;
        endmodule
        "#,
    )
    .unwrap();
    let output = invoke(root, &["run", "ambiguous.sv"]);
    rejected(
        &output,
        "multiple top-level SystemVerilog modules found (Alpha, Beta)",
    );
    rejected(&output, "provide --top MODULE");

    // 4. SV source with no modules fails clearly.
    fs::write(root.join("pkg_only.sv"), "package P; endpackage\n").unwrap();
    rejected(
        &invoke(root, &["run", "pkg_only.sv"]),
        "no top-level SystemVerilog module found",
    );

    // 5. Standalone Veryl testbench with hierarchy and $tb::clock_gen without --top.
    fs::write(
        root.join("single.veryl"),
        r#"
        module Child (
            a: input logic<8>,
            y: output logic<8>,
        ) {
            assign y = a + 8'd1;
        }

        #[test(SingleVerylTop)]
        module SingleVerylTop {
            inst clk: $tb::clock_gen;
            var a: logic<8>;
            var y: logic<8>;
            inst u_child: Child (
                a: a,
                y: y,
            );
            initial {
                a = 8'd41;
                clk.next(1);
                $display("inferred single veryl y=%0d", y);
                $finish();
            }
        }
        "#,
    )
    .unwrap();
    let output = invoke(root, &["run", "single.veryl"]);
    success(&output);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("inferred single veryl y=42"),
        "expected Veryl display output in stderr: {stderr}"
    );

    // 6. celox vpi build also infers the sole top module without --top.
    let vpi_out = root.join("dut-sim");
    let output = invoke(
        root,
        &["vpi", "build", "dut.sv", "-o", vpi_out.to_str().unwrap()],
    );
    success(&output);
    assert!(vpi_out.is_file());
}

#[test]
fn run_infers_veryl_top_across_project_sources_and_preserves_namespaces() {
    // 1. Passing a non-top Veryl file inside a Veryl.toml project discovers
    //    sibling sources and infers the real sole root (Tb, not Child).
    let proj = tempfile::tempdir().unwrap();
    let proj = proj.path();
    fs::create_dir_all(proj.join("src")).unwrap();
    fs::write(
        proj.join("Veryl.toml"),
        "[project]\nname = \"app\"\nversion = \"0.1.0\"\n\n[build]\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        proj.join("src/child.veryl"),
        r#"
        module Child (
            a: input logic<8>,
            y: output logic<8>,
        ) {
            assign y = a + 8'd1;
        }
        "#,
    )
    .unwrap();
    fs::write(
        proj.join("src/tb.veryl"),
        r#"
        #[test(Tb)]
        module Tb {
            inst clk: $tb::clock_gen;
            var a: logic<8>;
            var y: logic<8>;
            inst u_child: Child (
                a: a,
                y: y,
            );
            initial {
                a = 8'd41;
                clk.next(1);
                $display("project_tb y=%0d", y);
                $finish();
            }
        }
        "#,
    )
    .unwrap();

    let output = invoke(proj, &["run", "src/child.veryl"]);
    success(&output);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("project_tb y=42"),
        "expected sibling testbench Tb to be inferred and run: {stderr}"
    );

    // 2. Project and dependency modules sharing a bare name stay distinct:
    //    instantiating `lib::Child` must not mark application `Child` as instantiated.
    let ns = tempfile::tempdir().unwrap();
    let ns = ns.path();
    fs::create_dir_all(ns.join("src")).unwrap();
    fs::create_dir_all(ns.join("lib/src")).unwrap();
    fs::write(
        ns.join("Veryl.toml"),
        "[project]\nname = \"app\"\nversion = \"0.1.0\"\n\n[build]\nsources = [\"src\"]\n\n[dependencies]\nlib = { path = \"lib\" }\n",
    )
    .unwrap();
    fs::write(
        ns.join("Veryl.lock"),
        "version = 1\n\n[[projects]]\nname = \"lib\"\nsource = \"lib\"\ndependencies = []\n\n[projects.properties]\n",
    )
    .unwrap();
    fs::write(
        ns.join("lib/Veryl.toml"),
        "[project]\nname = \"lib\"\nversion = \"0.1.0\"\n\n[build]\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        ns.join("lib/src/child.veryl"),
        r#"
        pub module Child (
            a: input logic<8>,
            y: output logic<8>,
        ) {
            assign y = a + 8'd2;
        }

        pub module UnusedLibModule (
            a: input logic<8>,
            y: output logic<8>,
        ) {
            assign y = a;
        }
        "#,
    )
    .unwrap();
    fs::write(
        ns.join("src/child.veryl"),
        r#"
        module Child (
            a: input logic<8>,
            y: output logic<8>,
        ) {
            assign y = a + 8'd1;
        }
        "#,
    )
    .unwrap();
    fs::write(
        ns.join("src/tb.veryl"),
        r#"
        #[test(Tb)]
        module Tb {
            inst clk: $tb::clock_gen;
            var a: logic<8>;
            var y: logic<8>;
            inst u_child: lib::Child (
                a: a,
                y: y,
            );
            initial {
                a = 8'd40;
                clk.next(1);
                $display("dep_tb y=%0d", y);
                $finish();
            }
        }
        "#,
    )
    .unwrap();

    // Both application roots (Child and Tb) are uninstantiated -> must report ambiguity.
    let output = invoke(ns, &["run", "src/tb.veryl"]);
    rejected(
        &output,
        "multiple top-level Veryl modules found (Child, Tb)",
    );

    // Removing the uninstantiated application Child leaves Tb as the sole application root,
    // even though the dependency still declares UnusedLibModule.
    fs::remove_file(ns.join("src/child.veryl")).unwrap();
    let output = invoke(ns, &["run", "src/tb.veryl"]);
    success(&output);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("dep_tb y=42"),
        "expected Tb to run using lib::Child: {stderr}"
    );
}
