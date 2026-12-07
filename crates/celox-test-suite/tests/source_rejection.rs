//! The rejection classifiers against this suite's retained diagnostics.
#![cfg(any(feature = "verilator", feature = "icarus", feature = "xezim"))]
use std::path::PathBuf;

/// The emitted sources a retained diagnostic names.
fn logged_sources(log: &str) -> Vec<PathBuf> {
    let mut sources: Vec<PathBuf> = log
        .split(|c: char| c.is_whitespace() || c == ':')
        .filter(|word| word.starts_with("<case>/") && word.ends_with(".sv"))
        .map(PathBuf::from)
        .collect();
    sources.sort();
    sources.dedup();
    sources
}

#[cfg(feature = "icarus")]
mod icarus {
    use super::*;
    use celox_test_suite::icarus::is_source_rejection;

    #[test]
    fn retained_negative_diagnostics_are_source_rejections() {
        let report: serde_json::Value = celox_test_suite::verification::read_report(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("verification/icarus.json"),
        )
        .unwrap();
        let mut checked = 0;
        for case in report["cases"].as_array().unwrap() {
            if case["status"] != "rejected" {
                continue;
            }
            let (status, log) = case["detail"].as_str().unwrap().split_once('\n').unwrap();
            let code = status
                .strip_prefix("Icarus build exit status: ")
                .unwrap()
                .split(';')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            assert!(
                is_source_rejection(Some(code), log, &["<case>/source_0.sv".into()]),
                "{}",
                case["name"]
            );
            checked += 1;
        }
        assert_eq!(checked, 8);
    }

    #[test]
    fn retained_systemverilog_negative_diagnostics_are_source_rejections() {
        let report: serde_json::Value = celox_test_suite::verification::read_report(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("verification/sv/icarus.json"),
        )
        .unwrap();
        let mut checked = 0;
        for case in report["cases"].as_array().unwrap() {
            if case["status"] != "rejected" {
                continue;
            }
            let (status, log) = case["detail"].as_str().unwrap().split_once('\n').unwrap();
            let code = status
                .strip_prefix("Icarus build exit status: ")
                .unwrap()
                .split(';')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            let sources = logged_sources(log);
            assert!(
                is_source_rejection(Some(code), log, &sources),
                "{}",
                case["name"]
            );
            assert!(!is_source_rejection(Some(code), log, &["other.sv".into()]));
            checked += 1;
        }
        assert_eq!(checked, 8);
    }

    #[test]
    fn real_reduction_operands_are_language_rejections() {
        let sources = ["design.sv".into()];
        for op in ["&", "|", "^", "~&", "~|", "~^"] {
            let log = format!(
                "design.sv:4: error: {op} operator may not have a REAL operand.\n1 error(s) during elaboration."
            );
            assert!(is_source_rejection(Some(1), &log, &sources));
        }
    }

    #[test]
    fn incomplete_or_unattributed_diagnostics_do_not_prove_rejection() {
        let sources = [PathBuf::from("design.sv")];
        for log in [
            "",
            "Elaboration failed",
            "1 error(s) during elaboration.",
            "design.sv:1: error: Function f port q is not an input port.\ndesign.sv:1:      : Function arguments must be input ports.\n1 error(s) during elaboration.",
            "unknown.sv:1: error: Bit select expressions must be a constant integral value.",
            "design.sv:1: error: internal compiler error",
            "design.sv:1: error: failed to read input",
        ] {
            assert!(!is_source_rejection(Some(1), log, &sources), "{log}");
        }
        let source_error =
            "design.sv:1: error: Bit select expressions must be a constant integral value.\n";
        for code in [
            None,
            Some(0),
            Some(124),
            Some(125),
            Some(126),
            Some(127),
            Some(137),
        ] {
            assert!(!is_source_rejection(code, source_error, &sources));
        }
        for failure in [
            "internal compiler error",
            "design.sv: No such file or directory",
            "ivl: Assertion failed",
        ] {
            assert!(!is_source_rejection(
                Some(1),
                &format!("{source_error}{failure}"),
                &sources
            ));
        }
    }
}

#[cfg(feature = "verilator")]
mod verilator {
    use super::*;
    use celox_test_suite::verilator::is_source_rejection;

    #[test]
    fn union_assignment_pattern_diagnostic_rejects_the_authored_source() {
        let log = "%Error: source_0.sv:5:24: Assignment pattern cannot be used for union (IEEE 1800-2023 10.9)\n%Error: Exiting due to 1 error(s)";
        assert!(is_source_rejection(Some(1), log, &["source_0.sv".into()]));
        assert!(!is_source_rejection(Some(1), log, &["different.sv".into()]));
    }

    #[test]
    fn retained_negative_diagnostic_is_a_source_rejection() {
        let report: serde_json::Value = celox_test_suite::verification::read_report(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("verification/verilator.json"),
        )
        .unwrap();
        let mut checked = 0;
        for case in report["cases"].as_array().unwrap() {
            if case["status"] != "rejected" {
                continue;
            }
            let (_, log) = case["detail"].as_str().unwrap().split_once('\n').unwrap();
            let sources = [PathBuf::from("<case>/source_0.sv")];
            assert!(is_source_rejection(Some(1), log, &sources));
            assert!(!is_source_rejection(Some(1), log, &["other.sv".into()]));
            assert!(!is_source_rejection(None, log, &sources));
            checked += 1;
        }
        assert_eq!(checked, 1);
    }

    #[test]
    fn retained_systemverilog_negative_diagnostics_are_source_rejections() {
        let report: serde_json::Value = celox_test_suite::verification::read_report(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("verification/sv/verilator.json"),
        )
        .unwrap();
        let mut checked = 0;
        for case in report["cases"].as_array().unwrap() {
            if case["status"] != "rejected" {
                continue;
            }
            let (_, log) = case["detail"].as_str().unwrap().split_once('\n').unwrap();
            let sources = logged_sources(log);
            assert!(
                is_source_rejection(Some(1), log, &sources),
                "{}",
                case["name"]
            );
            assert!(!is_source_rejection(Some(1), log, &["other.sv".into()]));
            assert!(!is_source_rejection(None, log, &sources));
            checked += 1;
        }
        assert_eq!(checked, 15);
    }
}

#[cfg(feature = "xezim")]
mod xezim {
    use super::*;
    use celox_test_suite::xezim::is_source_rejection;

    #[test]
    fn retained_systemverilog_negative_diagnostics_are_source_rejections() {
        let report: serde_json::Value = celox_test_suite::verification::read_report(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("verification/sv/xezim.json"),
        )
        .unwrap();
        let mut checked = 0;
        for case in report["cases"].as_array().unwrap() {
            if case["status"] != "rejected" {
                continue;
            }
            let (status, log) = case["detail"].as_str().unwrap().split_once('\n').unwrap();
            let code = status
                .strip_prefix("xezim build exit status: ")
                .unwrap()
                .split(';')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            let sources = logged_sources(log);
            assert!(
                is_source_rejection(Some(code), log, &sources),
                "{}",
                case["name"]
            );
            assert!(!is_source_rejection(Some(code), log, &["other.sv".into()]));
            checked += 1;
        }
        assert_eq!(checked, 10);
    }
}

#[cfg(feature = "verilator")]
#[test]
fn procedural_wire_diagnostics_need_a_reviewed_message_and_source() {
    let sources = [PathBuf::from("design.sv")];
    let log = "%Error-PROCASSWIRE: design.sv:4:11: Procedural assignment to wire, perhaps intended var (IEEE 1800-2023 6.5): 'w'\n : ... note: In instance 'Top'\n 4 | initial w = #10 a & b;\n   |         ^\n ... For error description see https://verilator.org/warn/PROCASSWIRE?v=5.052\n%Error: Exiting due to 1 error(s)\n";
    let rejects = celox_test_suite::verilator::is_source_rejection;
    assert!(rejects(Some(1), log, &sources));
    assert!(!rejects(Some(2), log, &sources));
    assert!(!rejects(Some(1), log, &["other.sv".into()]));
    assert!(!rejects(
        Some(1),
        &log.replace(
            "Procedural assignment to wire, perhaps intended var",
            "Unsupported assignment to wire"
        ),
        &sources
    ));
    assert!(!rejects(
        Some(1),
        &(log.to_owned() + "%Error: internal compiler error\n"),
        &sources
    ));
}

#[cfg(feature = "icarus")]
#[test]
fn procedural_wire_rejections_need_the_matching_net_declaration() {
    let sources = [PathBuf::from("design.sv")];
    let error = "design.sv:4: error: 'w' is not a valid l-value for a procedural assignment.\n";
    let declaration = "design.sv:3:      : 'w' is declared here as a wire.\nElaboration failed\n";
    let log = error.to_owned() + declaration;
    let rejects = celox_test_suite::icarus::is_source_rejection;
    assert!(rejects(Some(1), &log, &sources));
    let task_context =
        "design.sv:4: Unable to elaborate statement in task Top.write_value at design.sv:4.\n";
    assert!(rejects(Some(1), &(log.clone() + task_context), &sources));
    assert!(!rejects(Some(1), task_context, &sources));
    assert!(!rejects(
        Some(1),
        &(log.clone() + &task_context.replace("at design.sv", "at other.sv")),
        &sources
    ));
    assert!(!rejects(Some(124), &log, &sources));
    assert!(!rejects(Some(1), &log, &["other.sv".into()]));
    assert!(!rejects(Some(1), error, &sources));
    assert!(!rejects(
        Some(1),
        &log.replace("'w' is declared", "'other' is declared"),
        &sources
    ));
    assert!(!rejects(
        Some(1),
        &(log + "design.sv:4: error: internal compiler error\n"),
        &sources
    ));
}

#[cfg(feature = "icarus")]
#[test]
fn enum_name_rejections_require_an_attributed_source_diagnostic() {
    let sources = [PathBuf::from("enum.sv")];
    for diagnostic in [
        "Zero count used in enum name sequence.",
        "Negative value used in enum name sequence.",
        "Undefined value used in enum name sequence.",
        "Duplicate enumeration name 'N2'.",
    ] {
        let log = format!("enum.sv:1: error: {diagnostic}");
        assert!(celox_test_suite::icarus::is_source_rejection(
            Some(1),
            &log,
            &sources
        ));
        assert!(!celox_test_suite::icarus::is_source_rejection(
            Some(139),
            &log,
            &sources
        ));
        assert!(!celox_test_suite::icarus::is_source_rejection(
            Some(1),
            &log,
            &[]
        ));
    }
}

#[cfg(feature = "verilator")]
#[test]
fn duplicate_enum_names_require_a_source_diagnostic_and_source_location() {
    let sources = [PathBuf::from("enum.sv")];
    let log = "%Error: enum.sv:1:25: Duplicate declaration of enum value: N2\n        enum.sv:1:19: ... Location of original declaration\n%Error: Exiting due to 1 error(s)";
    assert!(celox_test_suite::verilator::is_source_rejection(
        Some(1),
        log,
        &sources
    ));
    assert!(!celox_test_suite::verilator::is_source_rejection(
        Some(1),
        &log.replace("enum.sv:1:19", "other.sv:1:19"),
        &sources
    ));
    assert!(!celox_test_suite::verilator::is_source_rejection(
        Some(1),
        &log.replace("Duplicate declaration", "Internal Error"),
        &sources
    ));
}
