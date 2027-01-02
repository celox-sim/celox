#![cfg(feature = "external")]
use std::collections::{BTreeMap, BTreeSet};

const STATUSES: [&str; 9] = [
    "passed",
    "rejected",
    "unexpected_accept",
    "mismatch",
    "emission_error",
    "compile_error",
    "runtime_error",
    "unsupported",
    "ignored",
];

/// Metadata that changes on every run stays out of retained reports, so that
/// branches adding cases only conflict where they change the same results.
fn assert_no_run_metadata(report: &serde_json::Value) {
    for key in ["context_fingerprint", "incremental", "run_counts", "counts"] {
        assert!(report.get(key).is_none(), "retained report has {key}");
    }
    for row in report["cases"].as_array().unwrap() {
        for key in ["case_fingerprint", "reused", "verified_at_unix"] {
            assert!(row.get(key).is_none(), "{} has {key}", row["name"]);
        }
    }
}

#[test]
fn retained_reports_are_valid_historical_evidence_for_the_live_catalogue() {
    let catalogue: BTreeSet<_> = celox_test_suite::veryl::cases()
        .map(|case| case.name)
        .collect();
    for file in [
        "verification/verilator.json",
        "verification/icarus.json",
        "verification/xezim.json",
    ] {
        let report = celox_test_suite::verification::read_report(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file),
        )
        .unwrap();
        assert_eq!(report["schema_version"], 3);
        assert_no_run_metadata(&report);
        assert!(report["include_ignored"].is_boolean());
        let rows = report["cases"].as_array().unwrap();
        let names: BTreeSet<_> = rows
            .iter()
            .map(|row| row["name"].as_str().unwrap())
            .collect();
        assert_eq!(names.len(), rows.len(), "duplicate results");
        // Passing new cases need no historical baseline row. The daily gate
        // separately requires a fresh report of the complete live catalogue
        // and rejects every new or changed failure without matching evidence.
        assert!(
            names.is_subset(&catalogue),
            "retained evidence names an unknown case"
        );
        for name in &catalogue {
            if celox_test_suite::veryl::verification::known_issue(
                report["tool"].as_str().unwrap(),
                name,
            )
            .is_some()
            {
                assert!(
                    names.contains(name),
                    "missing reviewed exclusion for {name}"
                );
            }
        }
        for row in rows {
            let case = celox_test_suite::veryl::case(row["name"].as_str().unwrap()).unwrap();
            assert_eq!(row["expectation"], format!("{:?}", case.expectation));
            if row["status"] == "rejected" || row["status"] == "unexpected_accept" {
                assert_eq!(
                    case.expectation,
                    celox_test_suite::Expectation::CompilationError
                );
            }
            if row["status"] == "passed" {
                assert_eq!(case.expectation, celox_test_suite::Expectation::Simulation);
            }
            let status = row["status"].as_str().unwrap();
            assert!(STATUSES.contains(&status), "unknown result status");
            if status != "passed" {
                assert!(!row["detail"].as_str().unwrap().is_empty());
            }
            if status == "mismatch" {
                assert_eq!(row["phase"], "execute");
            }
            if status == "ignored" {
                assert_eq!(report["include_ignored"], false);
                assert_eq!(row["phase"], "skip");
                let issue = &row["known_issue"];
                assert_eq!(row["detail"], issue["reason"]);
                assert!(!issue["observed_version"].as_str().unwrap().is_empty());
                if issue.get("category").is_some() {
                    assert!(!issue["category"].as_str().unwrap().is_empty());
                    assert!(matches!(
                        issue["phase"].as_str(),
                        Some("emission" | "compile" | "execute")
                    ));
                } else {
                    assert!(
                        issue["standard"]
                            .as_str()
                            .unwrap()
                            .contains("IEEE 1800-2023")
                    );
                }
                let upstream = issue["upstream"].as_array().unwrap();
                let evidence = issue.get("evidence").and_then(|v| v.as_array());
                assert!(!upstream.is_empty() || evidence.is_some_and(|e| !e.is_empty()));
                for path in evidence.into_iter().flatten() {
                    let file = path.as_str().unwrap().split('#').next().unwrap();
                    assert!(
                        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                            .join(file)
                            .is_file()
                    );
                }
            }
        }
    }
}

/// Confirm the expected status, phase and diagnostic for external specparam cases.
fn specparam_result(tool: &str, name: &str) -> Option<(&'static str, &'static str, &'static str)> {
    if name == "specparam_imports::assignment_pattern_keys" {
        return match tool {
            "icarus" => Some(("compile_error", "compile", "syntax error")),
            "verilator" => Some(("compile_error", "compile", "has no member named")),
            "xezim" => Some(("passed", "execute", "")),
            _ => None,
        };
    }
    if name == "specparam_imports::procedural_shadowing" {
        return match tool {
            "verilator" => Some(("compile_error", "compile", "has no member named")),
            "xezim" => Some(("passed", "execute", "")),
            _ => None,
        };
    }
    let case = name.strip_prefix("specparams::")?;
    Some(match (tool, case) {
        ("icarus", "conditional_path_specparam_operands") => (
            "compile_error",
            "compile",
            "'MATCH' has already been declared in this scope",
        ),
        ("verilator", "conditional_path_specparam_operands") => (
            "compile_error",
            "compile",
            "Duplicate declaration of signal: 'MATCH'",
        ),
        (
            "icarus" | "verilator",
            "conditional_path_local_signals" | "conditional_path_selects_and_replication",
        ) => ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0"),
        (
            "icarus",
            "conditional_module_path_selection"
            | "conditional_module_path_unknown_guard"
            | "module_path_cancelled_leading_edge"
            | "module_path_four_state"
            | "module_path_negative_pulse"
            | "module_path_pulse_styles"
            | "module_path_transition_tables",
        ) => ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0"),
        ("icarus", "module_path_inertial" | "module_path_pulse_limit" | "scalar_module_paths") => {
            ("mismatch", "execute", "assert_eq y: expected 0x0, got 0x1")
        }
        ("icarus", "module_path_rounding") => {
            ("compile_error", "compile", "Syntax error in specify block")
        }
        ("icarus", "reject_internal_module_path_source" | "reject_module_path_delay_count") => (
            "unexpected_accept",
            "execute",
            "invalid design was accepted: ",
        ),
        ("verilator", "module_path_inertial") => {
            ("mismatch", "execute", "assert_eq y: expected 0x0, got 0x1")
        }
        (
            "verilator",
            "conditional_module_path_selection" | "module_path_rounding" | "scalar_module_paths",
        ) => ("compile_error", "compile", "has no member named"),
        ("verilator", "reject_internal_module_path_source" | "reject_module_path_delay_count") => (
            "unexpected_accept",
            "execute",
            "invalid design was accepted: ",
        ),
        (
            "xezim",
            "conditional_module_path_selection"
            | "module_path_cancelled_leading_edge"
            | "module_path_negative_pulse"
            | "module_path_pulse_styles"
            | "conditional_path_specparam_operands",
        ) => ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0"),
        ("xezim", "module_path_rounding") => (
            "mismatch",
            "execute",
            "reads z with unknown bits in a two-state run",
        ),
        ("xezim", "reject_internal_module_path_source" | "reject_module_path_delay_count") => (
            "unexpected_accept",
            "execute",
            "invalid design was accepted: ",
        ),
        ("icarus", "local_enumerators_shadow_later_specparam") => {
            ("compile_error", "compile", "Segmentation fault")
        }
        ("icarus", "isolated_specify_blocks") => (
            "compile_error",
            "compile",
            "'N' has already been declared in this scope",
        ),
        (
            "icarus",
            "reject_assignment_to_instance_parameter"
            | "reject_block_declaration_range"
            | "reject_declaration_range"
            | "reject_defparam_override"
            | "reject_forward_module_specparam_in_specify"
            | "reject_forward_usage"
            | "reject_instance_override"
            | "reject_nonconstant_mintypmax_arm"
            | "reject_other_block_reference"
            | "reject_parameter_dependency",
        ) => (
            "unexpected_accept",
            "execute",
            "invalid design was accepted: ",
        ),
        ("icarus", "reject_procedural_write") => {
            ("compile_error", "compile", "Could not find variable")
        }
        ("verilator", "expression_ranges") => (
            "compile_error",
            "compile",
            "Replication value isn't a constant",
        ),
        ("verilator", "isolated_specify_blocks" | "reject_duplicate_block_constant") => (
            "compile_error",
            "compile",
            "Duplicate declaration of signal: 'N'",
        ),
        (
            "verilator",
            "local_enumerators_shadow_later_specparam"
            | "module_body_timing_constants"
            | "real_and_mintypmax"
            | "reject_forward_module_specparam_in_specify"
            | "reject_forward_usage"
            | "reject_nonconstant_mintypmax_arm"
            | "reject_other_block_reference"
            | "reject_procedural_write"
            | "shadowed_uses",
        ) => ("compile_error", "compile", "has no member named"),
        ("verilator", "reject_assignment_to_instance_parameter") => (
            "compile_error",
            "compile",
            "Can't convert defparam value to constant",
        ),
        ("verilator", "reject_block_declaration_range" | "reject_declaration_range") => (
            "compile_error",
            "compile",
            "left side of bit range isn't a two-state constant",
        ),
        ("verilator", "reject_defparam_override" | "reject_instance_override") => (
            "compile_error",
            "compile",
            "Instance attempts to override 'D' as a parameter, but it is a variable",
        ),
        ("verilator", "reject_parameter_dependency") => (
            "compile_error",
            "compile",
            "Expecting expression to be constant, but variable isn't const: 'D'",
        ),
        ("xezim", "module_path_pulse_limit") => {
            ("mismatch", "execute", "assert_eq y: expected 0x1, got 0x0")
        }
        ("xezim", "local_enumerators_shadow_later_specparam") => (
            "mismatch",
            "execute",
            "assert_eq named_ok: expected 0x1, got 0x0",
        ),
        ("xezim", "isolated_specify_blocks") => {
            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
        }
        ("xezim", "module_path_transition_tables" | "real_and_mintypmax") => {
            ("passed", "execute", "")
        }
        (
            "xezim",
            "reject_assignment_to_instance_parameter"
            | "reject_block_declaration_range"
            | "reject_declaration_range"
            | "reject_forward_module_specparam_in_specify"
            | "reject_forward_usage"
            | "reject_nonconstant_mintypmax_arm"
            | "reject_other_block_reference",
        ) => (
            "unexpected_accept",
            "execute",
            "invalid design was accepted: ",
        ),
        ("xezim", "reject_duplicate_block_constant") => (
            "compile_error",
            "compile",
            "duplicate declaration of 'N' in the same scope",
        ),
        _ => return None,
    })
}

#[test]
fn systemverilog_retained_reports_explain_exclusions_and_executed_failures() {
    let catalogue: BTreeSet<_> = celox_test_suite::sv::cases()
        .map(|case| case.name)
        .collect();
    for tool in ["verilator", "icarus", "xezim"] {
        let report = celox_test_suite::verification::read_report(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("verification/sv/{tool}.json")),
        )
        .unwrap();
        assert_eq!(report["schema_version"], 3);
        assert_no_run_metadata(&report);
        let rows = report["cases"].as_array().unwrap();
        let names: BTreeSet<_> = rows
            .iter()
            .map(|row| row["name"].as_str().unwrap())
            .collect();
        assert_eq!(names.len(), rows.len(), "duplicate results");
        // Passing new cases need no historical baseline row. The daily gate
        // separately requires a fresh report of the complete live catalogue
        // and rejects every new or changed failure without matching evidence.
        assert!(
            names.is_subset(&catalogue),
            "retained evidence names an unknown case"
        );
        for name in &catalogue {
            if celox_test_suite::sv::verification::known_issue(tool, name).is_some() {
                assert!(
                    names.contains(name),
                    "missing reviewed exclusion for {name}"
                );
            }
        }
        for row in rows {
            let name = row["name"].as_str().unwrap();
            let case = celox_test_suite::sv::case(name).unwrap();
            let status = row["status"].as_str().unwrap();
            if let Some((expected, phase, diagnostic)) = specparam_result(tool, name) {
                assert_eq!(status, expected, "{name}");
                assert_eq!(row["phase"], phase, "{name}");
                if status == "unexpected_accept" {
                    assert_eq!(row["detail"], format!("{diagnostic}{name}"));
                } else if status == "passed" {
                    assert_eq!(row["detail"], "");
                } else {
                    assert!(
                        row["detail"].as_str().unwrap().contains(diagnostic),
                        "{name}"
                    );
                }
                let expectation = if name.starts_with("specparams::reject_") {
                    celox_test_suite::Expectation::CompilationError
                } else {
                    celox_test_suite::Expectation::Simulation
                };
                assert_eq!(case.expectation, expectation, "{name}");
                assert!(row.get("known_issue").is_none(), "{name}");
                continue;
            }
            // Reviewed failures stay executable and retain their diagnostics;
            // they are distinct from exclusions and passing cases.
            match status {
                "passed" => {
                    assert_eq!(case.expectation, celox_test_suite::Expectation::Simulation)
                }
                "rejected" => assert_eq!(
                    case.expectation,
                    celox_test_suite::Expectation::CompilationError
                ),
                "unsupported" => assert!(case.script().four_state, "{name}"),
                "ignored" => {
                    let issue = &row["known_issue"];
                    assert_eq!(row["detail"], issue["reason"]);
                    assert_eq!(
                        celox_test_suite::sv::verification::known_issue(tool, name).as_ref(),
                        Some(issue)
                    );
                    for path in issue["evidence"].as_array().unwrap() {
                        let file = path.as_str().unwrap().split('#').next().unwrap();
                        assert!(
                            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                                .join(file)
                                .is_file()
                        );
                    }
                }
                "unexpected_accept"
                    if matches!(tool, "icarus" | "verilator")
                        && name
                            == "system_functions::fixed_string_array_rejects_inner_dimension"
                        || tool == "verilator"
                            && matches!(
                                name,
                                "containers::inner_dimension_variable_size_is_illegal"
                                    | "types::ranged_enum_reject_negative_bound"
                                    | "types::ranged_enum_reject_zero_count"
                            ) =>
                {
                    assert_eq!(row["phase"], "execute", "{name}");
                    assert_eq!(
                        row["detail"],
                        format!("invalid design was accepted: {name}")
                    );
                    assert_eq!(
                        case.expectation,
                        celox_test_suite::Expectation::CompilationError
                    );
                }
                "compile_error"
                    if tool == "verilator" && name == "types::ranged_enum_reject_unknown_bound" =>
                {
                    assert_eq!(row["phase"], "compile", "{name}");
                    assert!(
                        row["detail"]
                            .as_str()
                            .unwrap()
                            .contains("toUInt with 4-state 2'b1x")
                    );
                    assert_eq!(
                        case.expectation,
                        celox_test_suite::Expectation::CompilationError
                    );
                }
                // xezim_retained_failures_match_their_review accounts for
                // each one.
                "mismatch" | "compile_error" | "runtime_error" | "unexpected_accept"
                    if tool == "xezim" =>
                {
                    assert!(!row["detail"].as_str().unwrap().is_empty(), "{name}");
                    assert!(row.get("known_issue").is_none(), "{name}");
                    let (phase, expectation) = match status {
                        // xezim rejects these invalid designs. The adapter
                        // cannot classify these diagnostics as source rejections.
                        "compile_error"
                            if let Some(diagnostic) = match name {
                                "containers::inner_dimension_variable_size_is_illegal" => {
                                    Some("$size dimension 2 is variable-sized")
                                }
                                "generate::rejects_an_escaped_generate_block_named_like_a_port" => {
                                    Some("duplicate declaration of 'a': already declared in module")
                                }
                                "hierarchical_references::package_import_explicit_is_private"
                                | "hierarchical_references::package_import_wildcard_is_private" => {
                                    Some("'value' is only imported into the instantiated module")
                                }
                                "types::local_enum_reject_duplicate" => Some(
                                    "duplicate declaration of 'B': already declared in this block",
                                ),
                                "types::ranged_enum_reject_unknown_bound"
                                | "types::ranged_enum_reject_zero_count" => {
                                    Some("error: enum name sequence 'Unused'")
                                }
                                "program::programs_reject_always_procedures" => Some(
                                    "error: an always procedure is not allowed in a program block",
                                ),
                                "program::programs_reject_instances" => Some(
                                    "error: a module instantiation is not allowed in a program block",
                                ),
                                "timing::blocking_intra_assignment_rejects_net"
                                | "timing::blocking_intra_assignment_rejects_task_net_write"
                                | "timing::blocking_intra_assignment_rejects_net_port_select" => {
                                    Some("error: net 'w' is the target of a procedural assignment")
                                }
                                _ => None,
                            } =>
                        {
                            assert!(
                                row["detail"].as_str().unwrap().contains(diagnostic),
                                "{name}"
                            );
                            ("compile", celox_test_suite::Expectation::CompilationError)
                        }
                        "compile_error" => ("compile", celox_test_suite::Expectation::Simulation),
                        "unexpected_accept" => {
                            ("execute", celox_test_suite::Expectation::CompilationError)
                        }
                        _ => ("execute", celox_test_suite::Expectation::Simulation),
                    };
                    assert_eq!(row["phase"], phase, "{name}");
                    assert_eq!(case.expectation, expectation, "{name}");
                }
                "unexpected_accept"
                    if tool == "verilator"
                        && name == "operators::parameter_reduction_rejects_real" =>
                {
                    assert_eq!(row["phase"], "execute", "{name}");
                    assert_eq!(
                        row["detail"],
                        format!("invalid design was accepted: {name}")
                    );
                    assert_eq!(
                        case.expectation,
                        celox_test_suite::Expectation::CompilationError
                    );
                    assert!(row.get("known_issue").is_none());
                }
                "compile_error"
                    if tool == "icarus"
                        && name == "containers::inner_dimension_variable_size_is_illegal" =>
                {
                    assert_eq!(
                        case.expectation,
                        celox_test_suite::Expectation::CompilationError
                    );
                    assert_eq!(row["phase"], "compile");
                    assert!(
                        row["detail"]
                            .as_str()
                            .unwrap()
                            .contains("Queue of type `queue of")
                    );
                }
                "compile_error" | "mismatch" | "runtime_error" | "unexpected_accept" => {
                    let (expected_status, phase, diagnostic) = match (tool, name) {
                        ("icarus", "containers::fixed_array_sequence_operands") => (
                            "compile_error",
                            "compile",
                            "failed assertion ntype->type_compatible",
                        ),
                        ("verilator", "containers::fixed_array_sequence_operands") => {
                            ("compile_error", "compile", "no match for ‘operator=’")
                        }
                        ("icarus", "clocking::real_constant_skews") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
                        ("verilator", "clocking::real_constant_skews") => (
                            "mismatch",
                            "execute",
                            "assert_eq sampled: expected 0x3, got 0x7",
                        ),
                        (
                            "icarus",
                            "mixed_array_dimensions::fixed_arrays_of_associative_arrays",
                        ) => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here",
                        ),
                        (
                            "icarus",
                            "mixed_array_dimensions::fixed_array_of_queues"
                            | "mixed_array_dimensions::multiple_fixed_outer_dimensions",
                        ) => (
                            "compile_error",
                            "compile",
                            "array of queue type is not yet supported",
                        ),
                        ("icarus", "mixed_array_dimensions::fixed_dynamic_fixed_dimensions") => (
                            "compile_error",
                            "compile",
                            "Dynamic array of type `11netuarray_t` is not yet supported",
                        ),
                        ("icarus", "mixed_array_dimensions::fixed_row_slice_through_inout") => (
                            "compile_error",
                            "compile",
                            "array of dynamic array type is not yet supported.",
                        ),
                        ("verilator", "mixed_array_dimensions::fixed_row_slice_through_inout") => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x7, got 0x3",
                        ),
                        ("xezim", "mixed_array_dimensions::fixed_row_slice_through_inout") => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x7, got 0x0",
                        ),
                        ("verilator", "mixed_array_dimensions::fixed_array_of_queues") => (
                            "compile_error",
                            "compile",
                            "is not an unpacked array, but is in an unpacked array context",
                        ),
                        ("verilator", "mixed_array_dimensions::fixed_dynamic_fixed_dimensions") => {
                            (
                                "mismatch",
                                "execute",
                                "assert_eq inner_size: expected 0x5, got 0x0",
                            )
                        }
                        (
                            "icarus",
                            "system_functions::size_returns_unknown_for_runtime_dimension_outside_range",
                        ) => (
                            "runtime_error",
                            "execute",
                            "native testbench exited without reaching $finish",
                        ),
                        ("icarus", "system_functions::typename_function_result") => (
                            "runtime_error",
                            "execute",
                            "System task/function $typename() is not defined by any module.",
                        ),
                        (
                            "xezim",
                            "system_functions::pla_async_array"
                            | "system_functions::pla_sync_array",
                        ) => (
                            "mismatch",
                            "execute",
                            "reads y with unknown bits in a two-state run",
                        ),
                        (
                            "xezim",
                            "system_functions::pla_async_plane"
                            | "system_functions::pla_sync_plane",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq y: expected 0x9c, got 0xxx",
                        ),
                        ("xezim", "system_functions::typename_function_result") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        ("icarus", "system_functions::real_array_function_bounds") => {
                            ("compile_error", "compile", "source_0.sv:10: syntax error")
                        }
                        (
                            "icarus",
                            "system_functions::real_array_query_dimensions"
                            | "system_functions::size_selects_runtime_dimension",
                        ) => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here.",
                        ),
                        ("icarus", "containers::inner_dimension_out_of_range") => (
                            "compile_error",
                            "compile",
                            "Unpacked structs not supported.",
                        ),
                        (
                            "icarus",
                            "containers::integral_associative_bounds"
                            | "containers::integral_associative_bounds_when_empty",
                        ) => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here.",
                        ),
                        ("icarus", "containers::string_container_dimension_counts") => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here.",
                        ),
                        ("icarus", "containers::runtime_container_dimension") => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here.",
                        ),
                        ("icarus", "containers::runtime_container_dimension_out_of_range") => (
                            "compile_error",
                            "compile",
                            "array of dynamic array type is not yet supported",
                        ),
                        ("verilator", "containers::runtime_container_dimension") => (
                            "mismatch",
                            "execute",
                            "assert_eq outer_ok: expected 0x1, got 0x0",
                        ),
                        ("verilator", "containers::integral_associative_bounds") => (
                            "mismatch",
                            "execute",
                            "assert_eq declared_ok: expected 0x1, got 0x0",
                        ),
                        ("icarus", "containers::inner_fixed_dimension_queries") => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here.",
                        ),
                        ("verilator", "containers::inner_fixed_dimension_queries") => (
                            "mismatch",
                            "execute",
                            "assert_eq empty_size: expected 0x3, got 0x0",
                        ),
                        (
                            "verilator",
                            "fork_control::process_program_exit_wakes_sibling_observers",
                        ) => (
                            "mismatch",
                            "execute",
                            "the simulation ended before the script did",
                        ),
                        (
                            "verilator",
                            "fork_control::process_ancestor_kill_preserves_caller_rng",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq checks: expected 0x1f, got 0xb",
                        ),
                        (
                            "verilator",
                            "fork_control::process_finished_parent_kills_descendants",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq checks: expected 0xf, got 0x0",
                        ),
                        (
                            "verilator",
                            "fork_control::process_self_kill_finishes_program"
                            | "fork_control::process_external_kill_finishes_program",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq ticks: expected 0x1, got 0x5",
                        ),
                        (
                            "verilator" | "icarus",
                            "timing::final_procedure_output_survives_program_completion",
                        ) => (
                            "mismatch",
                            "execute",
                            "the design did not finish after run_to_finish",
                        ),
                        (
                            "icarus",
                            "checkers::compilation_unit_event_and_data"
                            | "checkers::data_clock_and_disabled_implication",
                        ) => ("compile_error", "compile", "source_0.sv:2: syntax error"),
                        ("icarus", "checkers::module_scope_cover_instances") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("verilator", "checkers::compilation_unit_event_and_data") => (
                            "compile_error",
                            "compile",
                            "syntax error, unexpected posedge",
                        ),
                        ("verilator", "checkers::module_scope_cover_instances") => (
                            "compile_error",
                            "compile",
                            "Unsupported: 'checker' below unit-level",
                        ),
                        ("icarus", "procedural::dpi_exports_leave_subroutines_unchanged") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("icarus", "fork_control::process_self_kill_finishes_program") => {
                            ("compile_error", "compile", "source_0.sv:10: syntax error")
                        }
                        (
                            "icarus",
                            "fork_control::process_external_kill_finishes_program"
                            | "fork_control::process_final_kill_preserves_cleanup"
                            | "fork_control::process_program_exit_wakes_sibling_observers",
                        ) => ("compile_error", "compile", "source_0.sv:2: syntax error"),
                        (
                            "verilator",
                            "fork_control::process_mutual_status_waits_advance_to_cancellation",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq checks: expected 0x2, got 0x0",
                        ),
                        (
                            "icarus" | "verilator",
                            "fork_control::task_disable_interrupts_wait_fork",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq returned: expected 0x1, got 0x0",
                        ),
                        ("verilator", "fork_control::process_status_wait_and_disable") => (
                            "mismatch",
                            "execute",
                            "assert_eq checks: expected 0x3, got 0x0",
                        ),
                        (
                            "verilator",
                            "fork_control::process_self_suspend_and_await"
                            | "fork_control::process_suspend_and_resume_waits"
                            | "fork_control::process_nested_calls_preserve_level_wait_resume"
                            | "fork_control::process_resume_after_program_exit_is_noop",
                        ) => (
                            "runtime_error",
                            "execute",
                            "native testbench failed: exit status: 1",
                        ),
                        (
                            "verilator",
                            "fork_control::process_resume_resamples_automatic_event_expression",
                        ) => ("compile_error", "compile", "%Error-LIFETIME:"),
                        (
                            "icarus",
                            "fork_control::process_nested_calls_preserve_level_wait_resume",
                        ) => ("compile_error", "compile", "source_0.sv:4: syntax error"),
                        ("icarus", "fork_control::process_handles_index_associative_arrays") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
                        (
                            "icarus",
                            "fork_control::process_ancestor_kill_preserves_caller_rng"
                            | "fork_control::process_final_procedures_share_identity_and_rng"
                            | "fork_control::process_finished_parent_kills_descendants"
                            | "fork_control::process_identity_and_status"
                            | "fork_control::process_mutual_status_waits_advance_to_cancellation"
                            | "fork_control::process_random_state_and_handles"
                            | "fork_control::process_resume_after_program_exit_is_noop"
                            | "fork_control::process_resume_resamples_automatic_event_expression"
                            | "fork_control::process_self_suspend_and_await"
                            | "fork_control::process_status_wait_and_disable"
                            | "fork_control::process_suspend_and_resume_waits",
                        ) => ("compile_error", "compile", "source_0.sv:3: syntax error"),
                        ("verilator", "fork::compound_event_activations_outlive_parent") => (
                            "runtime_error",
                            "execute",
                            "native testbench failed: exit status: 1",
                        ),
                        (
                            "icarus",
                            "fork::compound_event_activations_outlive_parent"
                            | "fork::compound_event_function_scratch_isolated",
                        ) => (
                            "compile_error",
                            "compile",
                            "complex event expressions are not yet supported in automatic tasks",
                        ),
                        (
                            "icarus",
                            "fork::compound_event_tracks_result_not_operands"
                            | "fork::compound_event_four_state_lsb_edges",
                        ) => (
                            "compile_error",
                            "compile",
                            "Overriding the default variable lifetime is not yet supported",
                        ),
                        ("verilator", "fork_deferred::disable_fork_flushes_live_children_only") => {
                            (
                                "compile_error",
                                "compile",
                                "AstNode is not of expected type",
                            )
                        }
                        (
                            "verilator",
                            "fork_deferred::repeated_static_site_keeps_completed_reports"
                            | "fork_deferred::reused_slot_cannot_flush_completed_reports",
                        ) => ("compile_error", "compile", "Verilator internal fault"),
                        (
                            "verilator",
                            "fork_deferred::reactive_wakeup_preserves_mature_observed_only"
                            | "fork_deferred::sibling_event_queues_are_independent"
                            | "fork_deferred::sibling_wait_queues_are_independent",
                        ) => ("mismatch", "execute", "expect_output: expected"),
                        (
                            "icarus",
                            "fork_deferred::child_flush_does_not_inherit_parent_reports"
                            | "fork_deferred::disable_fork_flushes_live_children_only"
                            | "fork_deferred::four_state_arguments_are_captured_before_child_exit"
                            | "fork_deferred::reactive_wakeup_preserves_mature_observed_only"
                            | "fork_deferred::repeated_static_site_keeps_completed_reports"
                            | "fork_deferred::reused_slot_cannot_flush_completed_reports"
                            | "fork_deferred::sibling_event_queues_are_independent"
                            | "fork_deferred::sibling_wait_queues_are_independent"
                            | "fork_deferred::zero_delay_is_not_a_flush_point",
                        ) => (
                            "compile_error",
                            "compile",
                            "Deferred assertions are not supported",
                        ),
                        (
                            "verilator",
                            "tagged_unions::conditional_struct_payload"
                            | "tagged_unions::constructors_and_checked_members"
                            | "tagged_unions::writable_system_arguments"
                            | "tagged_unions::writable_task_arguments"
                            | "tagged_unions::default_arguments"
                            | "tagged_unions::factory_and_union_arguments"
                            | "tagged_unions::nested_and_void_constructors"
                            | "tagged_unions::packed_union_array_field",
                        ) => ("compile_error", "compile", "Unsupported: tagged union"),
                        (
                            "icarus",
                            "tagged_unions::casts_ports_and_registers"
                            | "tagged_unions::fixed_real_array_equality"
                            | "tagged_unions::fixed_real_array_payload"
                            | "tagged_unions::conditional_struct_payload"
                            | "tagged_unions::constructors_and_checked_members"
                            | "tagged_unions::writable_system_arguments"
                            | "tagged_unions::writable_task_arguments"
                            | "tagged_unions::default_arguments"
                            | "tagged_unions::factory_and_union_arguments"
                            | "tagged_unions::nested_and_void_constructors"
                            | "tagged_unions::packed_union_array_field"
                            | "tagged_unions::wide_four_state_payload",
                        ) => ("compile_error", "compile", "syntax error"),
                        (
                            "icarus",
                            "fork_control::function_join_none_automatic_values_outlive_returns"
                            | "fork_control::function_join_none_calls_in_defaults_need_process_frames"
                            | "fork_control::function_join_none_children_can_call_timed_tasks"
                            | "fork_control::function_join_none_event_driven_caller"
                            | "fork_control::function_join_none_preserves_expression_temporaries"
                            | "fork_control::function_join_none_retains_child_only_class_handle",
                        ) => (
                            "compile_error",
                            "compile",
                            "functions cannot have delay statements.",
                        ),
                        ("icarus", "class::fixed_class_handle_array_dimensions") => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here",
                        ),
                        ("icarus", "class::scalar_class_handle_dimensions") => {
                            ("compile_error", "compile", "source_0.sv:17: syntax error")
                        }
                        (
                            "icarus",
                            "class::imported_member_type_dimensions"
                            | "class::imported_member_type_inheritance",
                        ) => ("compile_error", "compile", "source_0.sv:3: syntax error"),
                        (
                            "icarus",
                            "class::specialization_static_members_initialize_before_procedures",
                        ) => ("compile_error", "compile", "source_0.sv:8: syntax error"),
                        ("icarus", "class::package_constant_class_defaults") => {
                            ("compile_error", "compile", "source_0.sv:4: syntax error")
                        }
                        ("icarus", "class::method_ranges_of_scope_declarations") => {
                            ("compile_error", "compile", "source_0.sv:9: syntax error")
                        }
                        ("icarus", "class::generate_scope_enum_type_arguments") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("verilator", "class::generate_scope_enum_type_arguments") => (
                            "mismatch",
                            "execute",
                            "assert_eq sum: expected 0x4bc, got 0x8ae",
                        ),
                        ("icarus", "class::named_aggregate_type_arguments") => {
                            ("compile_error", "compile", "source_0.sv:8: syntax error")
                        }
                        ("icarus", "class::package_constant_type_arguments") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
                        ("icarus", "class::package_referenced_only_by_a_class_member_type") => {
                            ("compile_error", "compile", "source_0.sv:8: syntax error")
                        }
                        ("icarus", "class::managed_record_array_result") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3: sorry: Unpacked structs not supported.",
                        ),
                        ("xezim", "class::managed_record_array_result") => (
                            "mismatch",
                            "execute",
                            "assert_eq direct: expected 0x10, got 0x0",
                        ),
                        ("icarus", "class::select_inherited_array_result") => {
                            ("compile_error", "compile", "source_0.sv:21: syntax error")
                        }
                        ("xezim", "class::select_inherited_array_result") => (
                            "mismatch",
                            "execute",
                            "assert_eq first: expected 0x9, got 0x0",
                        ),
                        ("icarus", "class::type_alias_members") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("icarus", "class::type_alias_lexical_scopes") => (
                            "compile_error",
                            "compile",
                            "External methods are not yet supported",
                        ),
                        ("icarus", "class::type_parameter_imports") => {
                            ("compile_error", "compile", "source_0.sv:7: syntax error")
                        }
                        ("icarus", "class::type_parameter_shadowing") => {
                            ("compile_error", "compile", "Invalid module item")
                        }
                        ("icarus", "unions::packed_mixed_state") => (
                            "mismatch",
                            "execute",
                            "assert_eq two: expected 0xa0, got 0xaX",
                        ),
                        (
                            "icarus",
                            "unions::soft_overlay"
                            | "unions::soft_signed_ports"
                            | "unions::soft_wide_four_state",
                        ) => ("compile_error", "compile", "syntax error"),
                        (
                            "icarus",
                            "hierarchy::packed_pattern_parameter_arguments_keep_types_and_unknown_bits"
                            | "hierarchy::packed_pattern_parameter_arguments_preserve_wide_values"
                            | "hierarchy::packed_pattern_parameters_forward_whole_values",
                        ) => (
                            "compile_error",
                            "compile",
                            "packed array parameters are not supported yet",
                        ),
                        // Icarus 13.0 preserves Z in identical arms with an
                        // ambiguous selector. IEEE 1800-2023 Table 11-20 gives X.
                        ("icarus", "review_regressions::folds_compound_four_state_case_labels") => {
                            (
                                "mismatch",
                                "execute",
                                "assert_eq dynamic_y: expected 0x1, got 0x0",
                            )
                        }
                        (
                            "icarus",
                            "review_regressions::preserves_four_state_equality_case_selectors",
                        ) => ("mismatch", "execute", "assert_eq y8: expected 0x1, got 0xX"),
                        ("icarus", "operators::conditional_fixed_array_elements") => (
                            "compile_error",
                            "compile",
                            "Array a needs an array index here.",
                        ),
                        (
                            "icarus",
                            "property_selects::fixed_array_property_patterns_as_conditional_arms",
                        ) => ("compile_error", "compile", "source_0.sv:11: syntax error"),
                        (
                            "xezim",
                            "property_selects::fixed_array_property_patterns_as_conditional_arms",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq last: expected 0x17, got 0x15",
                        ),
                        ("icarus", "operators::conditional_shared_z") => (
                            "mismatch",
                            "execute",
                            "assert_eq same: expected 0xX, got 0xZ",
                        ),
                        (
                            "icarus",
                            "operators::two_state_case_equality_keeps_unknown_expression_bits",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq q: expected 0x17ef6, got 0x1fef6",
                        ),
                        (
                            "verilator",
                            "operators::two_state_case_equality_compares_literal_structure"
                            | "operators::two_state_case_equality_preserves_conditional_unknowns"
                            | "operators::two_state_case_equality_keeps_unknown_expression_bits",
                        ) => ("compile_error", "compile", "Unsupported tristate construct"),
                        (
                            "verilator",
                            "operators::two_state_case_equality_preserves_unknown_literals",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unsupported: tristate in top-level IO",
                        ),
                        (
                            "icarus",
                            "mailboxes::first_hierarchical_mailbox_argument"
                            | "mailboxes::get_and_bounded_put_block"
                            | "mailboxes::hierarchical_mailbox_destinations"
                            | "mailboxes::imported_task_updates_mailbox"
                            | "mailboxes::messages_come_out_in_put_order"
                            | "mailboxes::try_methods_do_not_block",
                        ) => ("compile_error", "compile", "Invalid module instantiation"),
                        ("icarus", "mailboxes::strings_and_class_handles") => {
                            ("compile_error", "compile", "Invalid module item")
                        }
                        (
                            "icarus",
                            "semaphores::get_waits_until_enough_keys_are_put"
                            | "semaphores::try_get_takes_only_available_keys",
                        ) => ("compile_error", "compile", "Invalid module instantiation"),
                        ("icarus", "semaphores::one_key_admits_one_process_at_a_time") => {
                            ("compile_error", "compile", "semaphore doesn't name a type")
                        }
                        ("icarus", "checkers::grouped_clocks_and_type_operands") => {
                            ("compile_error", "compile", "source_0.sv:1: syntax error")
                        }
                        ("verilator", "checkers::grouped_clocks_and_type_operands") => (
                            "compile_error",
                            "compile",
                            "syntax error, unexpected negedge",
                        ),
                        ("icarus", "logic_gates::bidirectional_switch_array") => {
                            ("mismatch", "execute", "assert_eq b: expected 0xZ, got 0x9")
                        }
                        ("icarus", "logic_gates::udp_combinational_array") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:12: sorry: UDPs with a range (gates [9:12]) are not supported.",
                        ),
                        ("icarus", "logic_gates::udp_drive_strength") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:11: error: Invalid module instantiation",
                        ),
                        ("icarus", "logic_gates::udp_sequential_array") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:17: sorry: UDPs with a range (ff [4:3]) are not supported.",
                        ),
                        ("verilator", "logic_gates::bidirectional_switch_generated_bus") => (
                            "compile_error",
                            "compile",
                            "Unsupported: Verilog 1995 gate primitive: tran",
                        ),
                        ("verilator", "logic_gates::pull_sources_and_drive_strength") => {
                            ("compile_error", "compile", "Unsupported: pulldown strength")
                        }
                        ("icarus", "events::wait_order_actions") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("icarus", "events::wait_order_persistent_and_aliases") => {
                            ("compile_error", "compile", "source_0.sv:6: syntax error")
                        }
                        ("verilator", "events::wait_order_actions") => {
                            ("compile_error", "compile", "Unsupported: wait_order")
                        }
                        ("verilator", "events::wait_order_persistent_and_aliases") => {
                            ("compile_error", "compile", "Unsupported: wait_order")
                        }
                        ("icarus", "unions::packed_union_as_pattern_element") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:9: error: Syntax error in continuous assignment",
                        ),
                        ("icarus", "unions::packed_union_tagged_pattern_elements") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:5: error: Syntax error in typedef clause.",
                        ),
                        ("icarus", "unions::rejects_packed_union_as_pattern_target") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:5: error: Syntax error in continuous assignment",
                        ),
                        ("verilator", "unions::packed_union_tagged_pattern_elements") => (
                            "compile_error",
                            "compile",
                            "Unsupported: void (for tagged unions)",
                        ),
                        ("verilator", "unions::rejects_packed_union_as_pattern_target") => (
                            "unexpected_accept",
                            "execute",
                            "invalid design was accepted: unions::rejects_packed_union_as_pattern_target",
                        ),
                        ("icarus", "timing::blocking_intra_assignment_real_string") => {
                            ("runtime_error", "execute", "model.vvp:80: syntax error")
                        }
                        ("icarus", "timing::blocking_intra_assignment_wide_repeat") => (
                            "mismatch",
                            "execute",
                            "assert_eq unknown_done: expected 0x1, got 0x0",
                        ),
                        ("icarus", "event_nba::event_nba_named_and_edge") => {
                            ("compile_error", "compile", "source_0.sv:9: syntax error")
                        }
                        ("icarus", "event_nba::event_nba_snapshots") => (
                            "mismatch",
                            "execute",
                            "assert_eq bits_out: expected 0xa, got 0x0",
                        ),
                        ("icarus", "event_nba::event_nba_values_and_lifetime") => (
                            "compile_error",
                            "compile",
                            "ivl: eval_vec4.c:1359: draw_eval_vec4: Assertion `ivl_expr_value(expr) == IVL_VT_BOOL || ivl_expr_value(expr) == IVL_VT_VECTOR' failed.",
                        ),
                        ("icarus", "event_nba::mixed_concurrent_tasks") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
                        ("icarus", "event_nba::mixed_event_updates") => {
                            ("compile_error", "compile", "source_0.sv:9: syntax error")
                        }
                        ("icarus", "event_nba::real_counts_in_repeated_event_controls") => {
                            ("compile_error", "compile", "draw_eval_vec4")
                        }
                        ("icarus", "event_nba::repeated_queued_triggers") => (
                            "compile_error",
                            "compile",
                            "vvp.tgt sorry: ->> is not currently supported.",
                        ),
                        (
                            "verilator",
                            "event_nba::real_counts_in_repeated_event_controls"
                            | "event_nba::repeated_queued_triggers",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unsupported: repeat event control",
                        ),
                        ("icarus", "event_nba::nba_writes_interleave_with_named_event_gates") => (
                            "compile_error",
                            "compile",
                            "Malformed event control expression.",
                        ),
                        (
                            "icarus",
                            "unpacked_structs::record_array_checked_indices"
                            | "unpacked_structs::record_array_checked_receivers",
                        ) => ("compile_error", "compile", "source_0.sv:3: syntax error"),
                        (
                            "icarus",
                            "types::selected_row_slices" | "types::selected_row_slices_four_state",
                        ) => ("compile_error", "compile", "doesn't match the context type"),
                        (
                            "icarus",
                            "floating_point::floating_array_forwarded_references"
                            | "floating_point::floating_array_row_references",
                        ) => ("compile_error", "compile", "source_0.sv:5: syntax error"),
                        (
                            "xezim",
                            "floating_point::floating_array_forwarded_references"
                            | "floating_point::floating_array_property_references"
                            | "floating_point::floating_array_property_rows"
                            | "floating_point::floating_array_queue_actuals"
                            | "floating_point::floating_array_reference_bounds"
                            | "pattern_matching::floating_array_struct_pattern"
                            | "floating_point::floating_array_row_references",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x1, got 0x0",
                        ),
                        (
                            "xezim",
                            "pattern_matching::fixed_real_array_pattern"
                            | "tagged_unions::fixed_real_array_equality"
                            | "tagged_unions::fixed_real_array_payload",
                        ) => (
                            "compile_error",
                            "compile",
                            "expected Semicolon, found Identifier 'samples'",
                        ),
                        ("icarus", "floating_point::floating_array_reference_bounds") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:5: sorry: Reference ports not supported yet.",
                        ),
                        ("icarus", "class::module_class_overrides_access_instance_handles") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:4: error: Invalid class item",
                        ),
                        ("icarus", "floating_point::whole_real_arrays_preserve_their_payloads") => {
                            (
                                "compile_error",
                                "compile",
                                "the type of the variable 'one' doesn't match the context type.",
                            )
                        }
                        (
                            "verilator",
                            "event_nba::nba_writes_interleave_with_named_event_gates",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq seen: expected 0x1, got 0x0",
                        ),
                        (
                            "verilator",
                            "floating_point::whole_real_arrays_preserve_their_payloads",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq nba_bits: expected 0x400e000000000000, got 0x0",
                        ),
                        ("icarus", "floating_point::copies_of_real_array_slices") => (
                            "compile_error",
                            "compile",
                            "the type of the variable 'values['sd3:'sd3]' doesn't match the context type.",
                        ),
                        ("verilator", "event_nba::repeat_counts_each_signal_write") => (
                            "compile_error",
                            "compile",
                            "Unsupported: repeat event control",
                        ),
                        ("verilator", "floating_point::copies_of_real_array_slices") => (
                            "mismatch",
                            "execute",
                            "assert_eq short_bits: expected 0x3f000000, got 0x0",
                        ),
                        ("verilator", "event_nba::repeat_counts_each_nba_signal_write") => (
                            "compile_error",
                            "compile",
                            "Unsupported: repeat event control",
                        ),
                        ("icarus", "event_nba::repeat_samples_qualified_and_derived_signals") => (
                            "compile_error",
                            "compile",
                            "Malformed event control expression.",
                        ),
                        (
                            "verilator",
                            "event_nba::repeat_samples_qualified_and_derived_signals",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unsupported: repeat event control",
                        ),
                        ("icarus", "event_nba::recursive_task_ref_signal_writes") => (
                            "compile_error",
                            "compile",
                            "Reference ports not supported yet.",
                        ),
                        ("icarus", "event_nba::recursive_task_signal_writes") => (
                            "mismatch",
                            "execute",
                            "assert_eq prior: expected 0x0, got 0x7",
                        ),
                        ("verilator", "event_nba::recursive_task_ref_signal_writes") => (
                            "compile_error",
                            "compile",
                            "Unsupported: repeat event control",
                        ),
                        ("verilator", "event_nba::recursive_task_signal_writes") => (
                            "compile_error",
                            "compile",
                            "Unsupported: repeat event control",
                        ),
                        ("icarus", "event_nba::mixed_wait_and_iff") => {
                            ("compile_error", "compile", "source_0.sv:7: syntax error")
                        }
                        ("icarus", "timing::nonblocking_intra_assignment_real_string") => (
                            "compile_error",
                            "compile",
                            "ivl: eval_vec4.c:1359: draw_eval_vec4: Assertion `ivl_expr_value(expr) == IVL_VT_BOOL || ivl_expr_value(expr) == IVL_VT_VECTOR' failed.",
                        ),
                        ("icarus", "event_nba::triggered_by_edge_and_signal") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:9: sorry: ->> with event control is not currently supported.",
                        ),
                        ("verilator", "timing::blocking_intra_assignment_concatenation") => (
                            "mismatch",
                            "execute",
                            "assert_eq low: expected 0x7, got 0x0",
                        ),
                        ("verilator", "timing::blocking_intra_assignment_real_string") => (
                            "compile_error",
                            "compile",
                            "Unsupported: repeat event control",
                        ),
                        ("verilator", "event_nba::event_nba_issue_order") => (
                            "compile_error",
                            "compile",
                            "Unsupported: repeat event control",
                        ),
                        ("verilator", "event_nba::event_nba_named_and_edge") => (
                            "compile_error",
                            "compile",
                            "Unsupported: repeat event control",
                        ),
                        ("verilator", "event_nba::event_nba_snapshots") => (
                            "compile_error",
                            "compile",
                            "Unsupported: repeat event control",
                        ),
                        ("verilator", "event_nba::event_nba_values_and_lifetime") => (
                            "mismatch",
                            "execute",
                            "assert_eq real_ok: expected 0x1, got 0x0",
                        ),
                        ("verilator", "event_nba::mixed_concurrent_tasks") => (
                            "mismatch",
                            "execute",
                            "assert_eq ones: expected 0x1, got 0x0",
                        ),
                        ("verilator", "event_nba::mixed_event_updates") => (
                            "compile_error",
                            "compile",
                            "Unsupported: repeat event control",
                        ),
                        ("verilator", "event_nba::mixed_wait_and_iff") => (
                            "compile_error",
                            "compile",
                            "Assignment to and from event in statically scheduled context.",
                        ),
                        ("verilator", "event_nba::triggered_by_edge_and_signal") => (
                            "compile_error",
                            "compile",
                            "Unsupported: repeat event control",
                        ),
                        ("icarus", "events::events_of_class_objects") => {
                            ("compile_error", "compile", "Invalid class item")
                        }
                        ("icarus", "event_triggers::controlled_nba_trigger_event_lists") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:4: sorry: ->> with event control is not currently supported.",
                        ),
                        ("icarus", "event_triggers::controlled_nba_trigger_repeat") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:9: sorry: ->> with repeat event control is not currently supported.",
                        ),
                        ("icarus", "event_triggers::controlled_nba_trigger_repeat_unknown") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3: sorry: ->> with repeat event control is not currently supported.",
                        ),
                        ("icarus", "event_triggers::controlled_nba_trigger_wide_delay") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3: vvp.tgt sorry: ->> is not currently supported.",
                        ),
                        ("icarus", "event_triggers::controlled_nba_triggers") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:6: sorry: ->> with event control is not currently supported.",
                        ),
                        ("verilator", "event_triggers::controlled_nba_trigger_event_lists") => {
                            ("mismatch", "execute", "assert_eq n: expected 0x1, got 0x0")
                        }
                        ("verilator", "event_triggers::controlled_nba_trigger_repeat") => (
                            "compile_error",
                            "compile",
                            "Unsupported: repeat event control",
                        ),
                        ("verilator", "event_triggers::controlled_nba_trigger_wide_delay") => (
                            "mismatch",
                            "execute",
                            "assert_eq done: expected 0x1, got 0x0",
                        ),
                        ("verilator", "event_triggers::controlled_nba_triggers") => (
                            "compile_error",
                            "compile",
                            "Assignment to and from event in statically scheduled context.",
                        ),
                        ("icarus", "events::triggered_state_lasts_until_time_advances") => (
                            "compile_error",
                            "compile",
                            "Event name blast can't have member names (triggered)",
                        ),
                        (
                            "icarus",
                            "unpacked_structs::structure_array_dimensions"
                            | "unpacked_structs::structure_dimension_bounds",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unpacked structs not supported.",
                        ),
                        (
                            "icarus",
                            "indexed_select::unpacked_constant_slices_keep_their_row"
                            | "indexed_select::unpacked_indexed_slice_preserves_order_and_position",
                        ) => ("compile_error", "compile", "doesn't match the context type"),
                        (
                            "verilator",
                            "indexed_select::unpacked_constant_slices_keep_their_row",
                        ) => (
                            "compile_error",
                            "compile",
                            "Slice selection index '[5:3]' outside data type's '[4:2]'",
                        ),
                        (
                            "verilator",
                            "indexed_select::unpacked_indexed_slice_preserves_order_and_position",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unsupported: Slice of non-constant bounds",
                        ),
                        ("icarus", "class::fixed_property_slice_through_inout") => (
                            "compile_error",
                            "compile",
                            "Syntax error in task arguments.",
                        ),
                        ("verilator", "class::fixed_property_slice_through_inout") => (
                            "compile_error",
                            "compile",
                            "Unsupported: Slice of non-constant bounds",
                        ),
                        ("xezim", "class::fixed_property_slice_through_inout") => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x7, got 0x3",
                        ),
                        (
                            "icarus",
                            "class::reversed_property_slice_through_inout"
                            | "class::reversed_two_state_member_through_inout",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unpacked structs not supported.",
                        ),
                        ("icarus", "class::reversed_slice_through_class_method") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:26: error: Malformed statement",
                        ),
                        (
                            "verilator",
                            "class::reversed_property_slice_through_inout"
                            | "class::reversed_slice_through_class_method"
                            | "class::reversed_two_state_member_through_inout",
                        ) => (
                            "compile_error",
                            "compile",
                            "has reversed range order versus data type",
                        ),
                        ("xezim", "class::reversed_property_slice_through_inout") => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x7, got 0x0",
                        ),
                        ("verilator", "unpacked_structs::class_array_record_member_inout") => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x7, got 0x0",
                        ),
                        ("xezim", "unpacked_structs::class_array_record_member_inout") => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x7, got 0x3",
                        ),
                        ("xezim", "unpacked_structs::class_record_integral_array_fields") => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x7, got 0x6",
                        ),
                        ("verilator", "unpacked_structs::structure_array_dimensions") => (
                            "mismatch",
                            "execute",
                            "assert_eq fixed_rank: expected 0x2, got 0x3",
                        ),
                        ("verilator", "references::ref_actual_of_an_equivalent_type") => (
                            "compile_error",
                            "compile",
                            "Ref argument requires matching types",
                        ),
                        (
                            "icarus",
                            "unpacked_structs::real_member_class_property"
                            | "floating_point::floating_array_property_references"
                            | "floating_point::floating_array_property_rows"
                            | "floating_point::floating_array_queue_actuals"
                            | "floating_point::floating_array_queue_rows"
                            | "scan::sscanf_real_array_members"
                            | "unpacked_structs::real_array_property_actuals"
                            | "unpacked_structs::real_array_class_property"
                            | "unpacked_structs::string_array_member_slices"
                            | "unpacked_structs::record_element_property_actual"
                            | "unpacked_structs::record_property_actual"
                            | "unpacked_structs::class_record_string_array_fields"
                            | "unpacked_structs::string_array_property_element_inout"
                            | "unpacked_structs::class_array_record_member_inout"
                            | "unpacked_structs::nested_record_array_property_patterns"
                            | "unpacked_structs::whole_record_property_array_references"
                            | "unpacked_structs::nested_record_array_property_references"
                            | "unpacked_structs::nested_record_array_property_copy"
                            | "unpacked_structs::class_record_integral_array_fields"
                            | "unpacked_structs::string_fields_in_record_arrays"
                            | "floating_point::record_array_member_precision"
                            | "floating_point::record_output_member_index_effect"
                            | "floating_point::record_array_output_preserves_four_state"
                            | "unpacked_structs::mixed_record_array_member"
                            | "floating_point::record_array_value_comparison"
                            | "unpacked_structs::record_comparison_unknown_and_unequal_fields"
                            | "floating_point::record_real_value_comparison"
                            | "unpacked_structs::real_fields_in_fixed_record_arrays"
                            | "unpacked_structs::mixed_state_fixed_record_arrays"
                            | "unpacked_structs::negative_bounds_on_array_members"
                            | "unpacked_structs::selected_array_member_rows"
                            | "unpacked_structs::selected_array_member_rows_four_state"
                            | "unpacked_structs::selected_array_member_rows_real"
                            | "unpacked_structs::string_array_fields_bit_size"
                            | "unpacked_structs::string_array_fields"
                            | "unpacked_structs::string_array_field_equality"
                            | "unpacked_structs::real_array_fields"
                            | "unpacked_structs::real_array_field_rows"
                            | "unpacked_structs::packed_array_fields_four_state"
                            | "unpacked_structs::packed_array_fields"
                            | "unpacked_structs::record_array_members_in_containers_four_state"
                            | "unpacked_structs::record_array_members_in_containers"
                            | "unpacked_structs::record_array_leaf_initializer"
                            | "unpacked_structs::record_array_leaf_in_tagged_payload"
                            | "unpacked_structs::arrays_of_records_as_members_four_state"
                            | "unpacked_structs::conditional_integral_struct_elements"
                            | "unpacked_structs::conditional_record_array_comparisons"
                            | "unpacked_structs::defaults_of_records_in_fixed_array_members"
                            | "unpacked_structs::typed_dynamic_array_patterns"
                            | "unpacked_structs::cast_to_dynamic_record_array"
                            | "unpacked_structs::cast_unpacked_record_arguments"
                            | "unpacked_structs::concatenate_record_array_arguments"
                            | "unpacked_structs::copy_fixed_record_member_into_class_array"
                            | "unpacked_structs::conditional_record_member_defaults"
                            | "unpacked_structs::constant_structure_results"
                            | "unpacked_structs::fixed_array_function_results"
                            | "unpacked_structs::fixed_record_array_ports"
                            | "unpacked_structs::fixed_record_array_results"
                            | "unpacked_structs::fixed_record_rows_across_instance_arrays"
                            | "unpacked_structs::function_result_members"
                            | "unpacked_structs::indexed_record_array_result"
                            | "unpacked_structs::array_element_members_in_generate_blocks"
                            | "unpacked_structs::arrays_of_records_as_members"
                            | "unpacked_structs::member_initial_values_in_container_elements"
                            | "unpacked_structs::member_initial_values_in_subroutine_interfaces"
                            | "unpacked_structs::real_member_format"
                            | "unpacked_structs::real_member_nonblocking_copy"
                            | "unpacked_structs::real_member_port_patterns"
                            | "unpacked_structs::real_member_property_references"
                            | "unpacked_structs::real_member_subroutine"
                            | "unpacked_structs::real_members_copy_and_patterns"
                            | "wide_container_elements::bits_of_popped_record_and_vector",
                        ) => ("compile_error", "compile", "Unpacked structs not supported"),
                        ("verilator", "unpacked_structs::typed_dynamic_array_patterns") => (
                            "mismatch",
                            "execute",
                            "assert_eq first: expected 0x35, got 0x47",
                        ),
                        ("xezim", "unpacked_structs::typed_dynamic_array_patterns") => (
                            "mismatch",
                            "execute",
                            "assert_eq first: expected 0x35, got 0x0",
                        ),
                        ("verilator", "unpacked_structs::cast_to_dynamic_record_array") => (
                            "compile_error",
                            "compile",
                            "Unsupported: static cast to 'struct",
                        ),
                        ("xezim", "unpacked_structs::cast_to_dynamic_record_array") => (
                            "mismatch",
                            "execute",
                            "assert_eq from_fixed: expected 0xe7, got 0xffffffff",
                        ),
                        ("verilator", "unpacked_structs::cast_unpacked_record_arguments") => (
                            "compile_error",
                            "compile",
                            "Unimplemented: Casting non-simple data type",
                        ),
                        ("xezim", "unpacked_structs::cast_unpacked_record_arguments") => (
                            "mismatch",
                            "execute",
                            "assert_eq from_call: expected 0x19f, got 0x0",
                        ),
                        ("verilator", "unpacked_structs::concatenate_record_array_arguments") => (
                            "compile_error",
                            "compile",
                            "Assignment pattern missed initializing elements: 8",
                        ),
                        ("xezim", "unpacked_structs::concatenate_record_array_arguments") => (
                            "mismatch",
                            "execute",
                            "assert_eq split: expected 0x149, got 0x1d",
                        ),
                        ("verilator", "unpacked_structs::constant_structure_results") => (
                            "compile_error",
                            "compile",
                            "Location of non-constant STRUCTSEL 'n'",
                        ),
                        ("xezim", "unpacked_structs::constant_structure_results") => (
                            "mismatch",
                            "execute",
                            "assert_eq first: expected 0x5, got 0x2",
                        ),
                        ("xezim", "unpacked_structs::function_result_members") => (
                            "mismatch",
                            "execute",
                            "assert_eq delta: expected 0xfffffff9, got 0xf9",
                        ),
                        ("xezim", "unpacked_structs::fixed_array_function_results") => (
                            "mismatch",
                            "execute",
                            "assert_eq direct: expected 0x9, got 0x0",
                        ),
                        (
                            "verilator",
                            "unpacked_structs::member_initial_values_in_subroutine_interfaces",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x1f, got 0xf",
                        ),
                        (
                            "xezim",
                            "unpacked_structs::member_initial_values_in_subroutine_interfaces",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x1f, got 0x3",
                        ),
                        (
                            "xezim",
                            "unpacked_structs::member_initial_values_in_container_elements",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x3f, got 0x37",
                        ),
                        ("xezim", "unpacked_structs::fixed_record_array_ports") => (
                            "mismatch",
                            "execute",
                            "assert_eq first: expected 0x7, got 0x0",
                        ),
                        ("xezim", "unpacked_structs::fixed_record_array_results") => (
                            "mismatch",
                            "execute",
                            "assert_eq first: expected 0x3, got 0x0",
                        ),
                        ("xezim", "unpacked_structs::indexed_record_array_result") => (
                            "mismatch",
                            "execute",
                            "assert_eq first: expected 0x11, got 0x0",
                        ),
                        ("xezim", "unpacked_structs::fixed_record_rows_across_instance_arrays") => {
                            (
                                "mismatch",
                                "execute",
                                "assert_eq first: expected 0xb, got 0x7",
                            )
                        }
                        ("xezim", "unpacked_structs::array_element_members_in_generate_blocks") => {
                            (
                                "mismatch",
                                "execute",
                                "assert_eq bound: expected 0x6, got 0x1f",
                            )
                        }
                        (
                            "xezim",
                            "unpacked_structs::defaults_of_records_in_fixed_array_members",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq tag: expected 0x1f, got 0x0",
                        ),
                        (
                            "verilator",
                            "unpacked_structs::defaults_of_records_in_fixed_array_members",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq scale: expected 0x7d, got 0x0",
                        ),
                        (
                            "xezim",
                            "unpacked_structs::copy_fixed_record_member_into_class_array",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq first: expected 0xd, got 0x0",
                        ),
                        ("xezim", "unpacked_structs::conditional_record_member_defaults") => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x1f, got 0x9",
                        ),
                        ("verilator", "unpacked_structs::real_members_copy_and_patterns") => (
                            "mismatch",
                            "execute",
                            "assert_eq defaults: expected 0x1, got 0x0",
                        ),
                        (
                            "verilator",
                            "references::ref_array_element_index_is_fixed_at_the_call"
                            | "references::ref_class_property_names_the_object_of_the_call"
                            | "unpacked_structs::reference_formal_handles_survive_heap_collections"
                            | "unpacked_structs::reference_formals",
                        ) => (
                            "compile_error",
                            "compile",
                            "External variable referenced by non-inlined function/task",
                        ),
                        (
                            "icarus",
                            "references::const_ref_in_a_continuous_assignment"
                            | "references::const_ref_reads_the_current_value"
                            | "references::ref_static_class_properties",
                        ) => ("compile_error", "compile", "syntax error"),
                        (
                            "icarus",
                            "references::ref_actual_of_an_equivalent_type"
                            | "references::ref_array_element_index_is_fixed_at_the_call"
                            | "references::ref_default_and_named_arguments"
                            | "references::ref_element_select_past_the_element"
                            | "references::ref_formals_of_one_actual_alias_each_other"
                            | "references::ref_writes_are_seen_before_the_return",
                        ) => (
                            "compile_error",
                            "compile",
                            "Reference ports not supported yet",
                        ),
                        (
                            "icarus",
                            "references::ref_class_property_names_the_object_of_the_call"
                            | "references::ref_element_after_an_input_in_forked_activations"
                            | "references::ref_elements_of_concurrent_task_activations"
                            | "references::ref_fills_caller_queues"
                            | "references::ref_property_forwarded_to_output_and_inout"
                            | "references::ref_property_of_this"
                            | "references::ref_replaces_a_class_handle"
                            | "references::ref_task_keeps_a_property_while_suspended"
                            | "references::ref_task_keeps_the_reference_while_suspended",
                        ) => (
                            "compile_error",
                            "compile",
                            "Overriding the default variable lifetime is not yet supported",
                        ),
                        ("verilator", "class::foreign_generic_constructor_lexical_scope") => {
                            ("compile_error", "compile", "FuncRef without fvar")
                        }
                        (
                            "verilator",
                            "class::foreign_generic_declaration_scope_and_equivalent_defaults",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq checks: expected 0x7f, got 0x5f",
                        ),
                        ("verilator", "class::foreign_generic_inherited_constants") => (
                            "mismatch",
                            "execute",
                            "assert_eq checks: expected 0x1f, got 0x0",
                        ),
                        ("verilator", "class::foreign_generic_nominal_and_nested_types") => (
                            "compile_error",
                            "compile",
                            "Unsupported: Multiple '::' package/class reference",
                        ),
                        ("icarus", "class::multidimensional_fixed_properties") => (
                            "compile_error",
                            "compile",
                            "Syntax in assignment statement l-value.",
                        ),
                        ("icarus", "class::fixed_property_negative_bounds") => {
                            ("compile_error", "compile", "syntax error")
                        }
                        ("icarus", "class::fixed_property_index_width") => (
                            "compile_error",
                            "compile",
                            "ivl_type_packed_lsb(ptype,0) == 0",
                        ),
                        ("verilator", "class::fixed_property_negative_bounds") => (
                            "mismatch",
                            "execute",
                            "assert_eq found: expected 0xffffffff, got 0x2",
                        ),
                        ("icarus", "class::container_type_aliases_of_classes") => (
                            "compile_error",
                            "compile",
                            "Overriding the default variable lifetime is not yet supported",
                        ),
                        ("icarus", "class::members_of_call_results") => {
                            ("compile_error", "compile", "source_0.sv:17: syntax error")
                        }
                        ("icarus", "containers::ordering_default_iterator_named_index") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:6: error: Malformed statement",
                        ),
                        ("icarus", "streaming::wide_sequence_stream_destination") => (
                            "compile_error",
                            "compile",
                            "sorry: Streaming concatenation not supported.",
                        ),
                        ("verilator", "streaming::wide_sequence_stream_destination") => (
                            "compile_error",
                            "compile",
                            "Unsupported: static cast to 'bit[80:0]$[]' from 'bit[161:0]'",
                        ),
                        ("xezim", "streaming::wide_sequence_stream_destination") => (
                            "mismatch",
                            "execute",
                            "assert_eq padded: expected 0x1, got 0x0",
                        ),
                        ("icarus", "string::fixed_array_bit_stream_size") => (
                            "mismatch",
                            "execute",
                            "assert_eq empty_bits: expected 0x0, got 0x6",
                        ),
                        ("icarus", "string::fixed_array_bit_stream_size_conditional") => (
                            "mismatch",
                            "execute",
                            "assert_eq chosen: expected 0x50, got 0x2",
                        ),
                        ("verilator", "string::fixed_array_bit_stream_size") => (
                            "mismatch",
                            "execute",
                            "assert_eq empty_bits: expected 0x0, got 0x180",
                        ),
                        ("icarus", "unpacked_structs::fixed_string_record_array") => (
                            "compile_error",
                            "compile",
                            "Unpacked structs not supported.",
                        ),
                        ("icarus", "unpacked_structs::fixed_string_record_array_formals") => (
                            "compile_error",
                            "compile",
                            "Unpacked structs not supported.",
                        ),
                        ("verilator", "unpacked_structs::fixed_string_record_array") => (
                            "mismatch",
                            "execute",
                            "assert_eq whole_bits: expected 0x2a, got 0x2",
                        ),
                        ("verilator", "unpacked_structs::fixed_string_record_array_formals") => (
                            "mismatch",
                            "execute",
                            "assert_eq static_output: expected 0x2c, got 0x4",
                        ),
                        ("icarus", "unpacked_structs::dynamic_string_records_to_fixed_arrays") => (
                            "compile_error",
                            "compile",
                            "Unpacked structs not supported.",
                        ),
                        (
                            "verilator",
                            "unpacked_structs::dynamic_string_records_to_fixed_arrays",
                        ) => (
                            "compile_error",
                            "compile",
                            "is not an unpacked array, but is in an unpacked array context",
                        ),
                        ("icarus", "unpacked_structs::fixed_string_records_to_dynamic_arrays") => (
                            "compile_error",
                            "compile",
                            "Unpacked structs not supported.",
                        ),
                        (
                            "verilator",
                            "unpacked_structs::fixed_string_records_to_dynamic_arrays",
                        ) => ("compile_error", "compile", "error: cannot convert"),
                        ("icarus", "unpacked_structs::record_array_bit_stream_size") => (
                            "compile_error",
                            "compile",
                            "Unpacked structs not supported.",
                        ),
                        ("verilator", "unpacked_structs::record_array_bit_stream_size") => (
                            "compile_error",
                            "compile",
                            "Unsupported: $bits for dynamic array",
                        ),
                        ("icarus", "unpacked_structs::runtime_bit_stream_size") => (
                            "compile_error",
                            "compile",
                            "Unpacked structs not supported.",
                        ),
                        ("icarus", "unpacked_structs::conditional_bit_stream_size") => (
                            "compile_error",
                            "compile",
                            "Unpacked structs not supported.",
                        ),
                        ("verilator", "unpacked_structs::runtime_bit_stream_size") => (
                            "mismatch",
                            "execute",
                            "assert_eq empty_bits: expected 0x3, got 0x1",
                        ),
                        ("icarus", "string::runtime_bit_stream_size") => (
                            "mismatch",
                            "execute",
                            "assert_eq empty_bits: expected 0x0, got 0x1",
                        ),
                        ("icarus", "containers::runtime_bit_stream_size") => {
                            ("compile_error", "compile", "Malformed statement")
                        }
                        ("verilator", "containers::runtime_bit_stream_size") => (
                            "compile_error",
                            "compile",
                            "Unsupported: $bits for dynamic array",
                        ),
                        ("xezim", "containers::runtime_bit_stream_size") => (
                            "mismatch",
                            "execute",
                            "assert_eq assoc_bits: expected 0x40, got 0x20",
                        ),
                        ("icarus", "containers::ordering_property_receiver_once") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:15: error: Malformed statement",
                        ),
                        ("icarus", "containers::ordering_selected_receiver_once") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:15: error: Malformed statement",
                        ),
                        ("icarus", "containers::ordering_updates_in_nested_selectors") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:8: error: Malformed statement",
                        ),
                        ("icarus", "containers::ordering_wide_and_fixed_keys") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:12: error: Malformed statement",
                        ),
                        ("icarus", "containers::ordering_wide_four_state") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:5: internal error: I don't know how to elaborate(ivl_type_t) this expression: {1'bx, 72'b0000",
                        ),
                        ("verilator", "containers::ordering_default_iterator_named_index") => (
                            "compile_error",
                            "compile",
                            "'with' function expects simple variable name",
                        ),
                        ("verilator", "containers::ordering_property_receiver_once") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        ("verilator", "containers::ordering_wide_and_fixed_keys") => (
                            "compile_error",
                            "compile",
                            "'with' function expects only up to one argument",
                        ),
                        ("icarus", "containers::dynamic_array_slices_keep_missing_slots") => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x1f, got 0x0",
                        ),
                        ("verilator", "containers::dynamic_array_slices_keep_missing_slots") => {
                            ("compile_error", "compile", "Illegal +: or -: select")
                        }
                        ("xezim", "containers::dynamic_array_slices_keep_missing_slots") => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x1f, got 0xc",
                        ),
                        ("icarus", "containers::queue_indexed_slices_clip_the_selected_range") => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x1f, got 0x0",
                        ),
                        (
                            "verilator",
                            "containers::queue_indexed_slices_clip_the_selected_range",
                        ) => ("compile_error", "compile", "Illegal +: or -: select"),
                        ("xezim", "containers::queue_indexed_slices_clip_the_selected_range") => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x1f, got 0x10",
                        ),
                        (
                            "icarus",
                            "containers::queue_slice_last_index_uses_the_evaluated_source",
                        ) => ("compile_error", "compile", "source_0.sv:12: syntax error"),
                        (
                            "verilator",
                            "containers::queue_slice_last_index_uses_the_evaluated_source",
                        ) => (
                            "compile_error",
                            "compile",
                            "Expecting expression to be constant, but can't determine constant for FUNCREF 'read_q'",
                        ),
                        (
                            "xezim",
                            "containers::queue_slice_last_index_uses_the_evaluated_source",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0xf, got 0x0",
                        ),
                        ("icarus", "containers::last_queue_index_uses_the_evaluated_source") => {
                            ("compile_error", "compile", "source_0.sv:20: syntax error")
                        }
                        ("verilator", "containers::last_queue_index_uses_the_evaluated_source") => {
                            (
                                "compile_error",
                                "compile",
                                "Unsupported: Unbounded ('$') outside of queue or string operations",
                            )
                        }
                        ("xezim", "containers::last_queue_index_uses_the_evaluated_source") => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x1f, got 0x13",
                        ),
                        ("icarus", "containers::queue_last_index_in_operator_expressions") => {
                            ("compile_error", "compile", "source_0.sv:17: syntax error")
                        }
                        ("verilator", "containers::queue_last_index_in_operator_expressions") => (
                            "compile_error",
                            "compile",
                            "Unsupported: Unbounded ('$') outside of queue or string operations",
                        ),
                        ("xezim", "containers::queue_last_index_in_operator_expressions") => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x7f, got 0xf",
                        ),
                        ("icarus", "containers::queue_slice_starting_at_last") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
                        ("verilator", "containers::queue_slice_starting_at_last") => (
                            "runtime_error",
                            "execute",
                            "Assertion '__n < this->size()' failed.",
                        ),
                        ("icarus", "containers::compound_element_assignments") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:7: error: Type names are not valid expressions here.",
                        ),
                        ("icarus", "containers::string_indices_from_calls") => (
                            "compile_error",
                            "compile",
                            "source_1.sv:6: sorry: Overriding the default variable lifetime is not yet supported.",
                        ),
                        ("icarus", "containers::array_items_in_concatenations") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:26: sorry: Overriding the default variable lifetime is not yet supported.",
                        ),
                        ("icarus", "string_format::format_to_dynamic_byte_arrays_and_queues") => (
                            "runtime_error",
                            "execute",
                            "native testbench exited without reaching $finish",
                        ),
                        ("icarus", "string_format::format_to_byte_array_class_properties") => (
                            "compile_error",
                            "compile",
                            "Queues inside classes are not yet supported",
                        ),
                        (
                            "verilator",
                            "string_format::format_to_dynamic_byte_arrays_and_queues",
                        ) => (
                            "compile_error",
                            "compile",
                            "no matching function for call to ‘VL_SFORMAT_NX",
                        ),
                        ("verilator", "string_format::format_to_byte_array_class_properties") => (
                            "compile_error",
                            "compile",
                            "no matching function for call to ‘VL_SFORMAT_NX",
                        ),
                        ("xezim", "string_format::format_to_dynamic_byte_arrays_and_queues") => (
                            "mismatch",
                            "execute",
                            "assert_eq lengths: expected 0x17, got 0x18",
                        ),
                        ("xezim", "string_format::format_to_byte_array_class_properties") => (
                            "mismatch",
                            "execute",
                            "assert_eq property_bytes: expected 0xff52, got 0x0",
                        ),
                        ("icarus", "string_format::byte_arrays_as_runtime_format_strings") => (
                            "compile_error",
                            "compile",
                            "Array fmts[pick()] needs 2 indices",
                        ),
                        (
                            "icarus",
                            "string_format::byte_array_class_property_as_runtime_format",
                        ) => (
                            "compile_error",
                            "compile",
                            "expecting 1 to index the property fmt",
                        ),
                        ("verilator", "string_format::byte_arrays_as_runtime_format_strings") => (
                            "compile_error",
                            "compile",
                            "cannot convert ‘VlUnpacked<unsigned char, 3>’",
                        ),
                        (
                            "verilator",
                            "string_format::byte_array_class_property_as_runtime_format",
                        ) => (
                            "compile_error",
                            "compile",
                            "cannot convert ‘VlUnpacked<unsigned char, 3>’",
                        ),
                        ("xezim", "string_format::byte_arrays_as_runtime_format_strings") => (
                            "mismatch",
                            "execute",
                            "assert_eq fixed_ok: expected 0x1, got 0x0",
                        ),
                        ("xezim", "string_format::byte_array_class_property_as_runtime_format") => {
                            (
                                "mismatch",
                                "execute",
                                "assert_eq property_ok: expected 0x1, got 0x0",
                            )
                        }
                        ("icarus" | "xezim", "string_format::packed_binary_output_words") => (
                            "mismatch",
                            "execute",
                            "assert_eq runtime_ok: expected 0x1, got 0x0",
                        ),
                        ("xezim", "string_format::packed_binary_output_xz") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        ("icarus", "string_format::formatted_output_keeps_nul_bytes") => (
                            "runtime_error",
                            "execute",
                            "native testbench exited without reaching $finish",
                        ),
                        ("verilator", "string_format::formatted_output_keeps_nul_bytes") => (
                            "compile_error",
                            "compile",
                            "no matching function for call to ‘VL_SFORMAT_NX",
                        ),
                        ("xezim", "string_format::formatted_output_keeps_nul_bytes") => (
                            "mismatch",
                            "execute",
                            "assert_eq fixed_ok: expected 0x1, got 0x0",
                        ),
                        ("icarus", "string_format::format_to_fixed_byte_arrays") => (
                            "compile_error",
                            "compile",
                            "Array rows['sd1] needs 2 indices",
                        ),
                        ("verilator", "string_format::format_to_fixed_byte_arrays") => (
                            "compile_error",
                            "compile",
                            "no matching function for call to ‘VL_SFORMAT_NX",
                        ),
                        ("xezim", "string_format::format_to_fixed_byte_arrays") => (
                            "mismatch",
                            "execute",
                            "assert_eq ascending: expected 0x41310000, got 0x0",
                        ),
                        ("verilator", "string_format::formatted_strings_into_integral_outputs") => {
                            (
                                "mismatch",
                                "execute",
                                "assert_eq d: expected 0x5a, got 0x58",
                            )
                        }
                        ("icarus", "string_format::formatted_strings_into_integral_outputs") => (
                            "runtime_error",
                            "execute",
                            "native testbench exited without reaching $finish",
                        ),
                        ("icarus", "class::parameter_literals_hide_module_constants") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:4: error: Invalid module item.",
                        ),
                        ("icarus", "class::parameter_strings_wider_than_a_constant") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("icarus", "class::scoped_typedef_handles") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:4: error: Invalid class item.",
                        ),
                        (
                            "icarus",
                            "floating_point::floating_array_arguments"
                            | "floating_point::floating_array_output_arguments"
                            | "floating_point::floating_array_row_arguments"
                            | "types::unpacked_array_assignments_through_selects_and_calls",
                        ) => (
                            "compile_error",
                            "compile",
                            "Subroutine ports with unpacked dimensions are not yet supported",
                        ),
                        (
                            "xezim",
                            "types::unpacked_array_assignments_through_selects_and_calls",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq sum: expected 0x1179b59, got 0x117b2e7",
                        ),
                        ("icarus", "containers::wide_associative_keys") => {
                            ("compile_error", "compile", "syntax error")
                        }
                        ("icarus", "containers::wide_associative_keys_with_unknown_bits") => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here",
                        ),
                        ("icarus", "containers::wide_signed_associative_keys") => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here",
                        ),
                        ("icarus", "string_format::pattern_format_structure_containers") => {
                            ("compile_error", "compile", "Unpacked structs not supported")
                        }
                        ("icarus", "string_format::pattern_format_structure_values") => {
                            ("compile_error", "compile", "Unpacked structs not supported")
                        }
                        ("icarus", "containers::package_scoped_container_methods") => {
                            ("compile_error", "compile", "syntax error")
                        }
                        ("verilator", "containers::nested_container_foreach_skipped_index") => {
                            ("compile_error", "compile", "Verilator internal fault")
                        }
                        ("icarus", "containers::foreach_fixed_row_bounds") => (
                            "compile_error",
                            "compile",
                            "Multi-index foreach loops not supported",
                        ),
                        ("icarus", "containers::multidimensional_fixed_container_elements") => {
                            ("compile_error", "compile", "Dynamic array of type")
                        }
                        ("icarus", "containers::multidimensional_fixed_variable_copies") => {
                            ("compile_error", "compile", "Dynamic array of type")
                        }
                        ("verilator", "containers::multidimensional_fixed_variable_copies") => (
                            "compile_error",
                            "compile",
                            "V3Premit.cpp:64: Should have been",
                        ),
                        ("icarus", "containers::nested_container_foreach") => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here",
                        ),
                        ("icarus", "containers::nested_container_foreach_skipped_index") => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here",
                        ),
                        ("icarus", "containers::multidimensional_foreach_break") => {
                            ("compile_error", "compile", "Queue of type")
                        }
                        ("icarus", "class::static_initializers_run_once_before_time_zero") => (
                            "compile_error",
                            "compile",
                            "sorry: Overriding the default variable lifetime is not yet supported.",
                        ),
                        ("icarus", "class::specialized_scope_typedef_calls") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("icarus", "class::specialized_scope_typedef_properties") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("xezim", "class::specialized_scope_typedef_properties") => (
                            "mismatch",
                            "execute",
                            "reads count with unknown bits in a two-state run",
                        ),
                        ("icarus", "string_format::pattern_format_enums") => {
                            ("compile_error", "compile", "Unpacked structs not supported")
                        }
                        (
                            "icarus",
                            "container_formals::selects_of_four_state_container_elements",
                        ) => (
                            "compile_error",
                            "compile",
                            "failed assertion name_tail.index.size() == 1",
                        ),
                        (
                            "icarus",
                            "container_formals::selects_of_reference_container_elements",
                        ) => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here.",
                        ),
                        ("icarus", "class::casts_to_class_properties") => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here.",
                        ),
                        ("icarus", "class::void_casts_of_class_handles") => (
                            "runtime_error",
                            "execute",
                            "System task/function $cast() is not defined by any module.",
                        ),
                        ("icarus", "class::failing_casts_evaluate_their_sources") => {
                            ("compile_error", "compile", "source_0.sv:23: syntax error")
                        }
                        ("verilator", "class::failing_casts_evaluate_their_sources") => (
                            "mismatch",
                            "execute",
                            "expect_output: expected [49, 10, 50, 10, 51, 10, 49, 32, 49, 10], got [48, 10, 48, 10, 48, 10, 49, 32, 49, 10]",
                        ),
                        ("icarus", "class::members_hide_module_names") => (
                            "compile_error",
                            "compile",
                            "Object f in celox_suite_tb.dut is not a function.",
                        ),
                        ("icarus", "array_locators::discarded_locator_calls") => {
                            ("compile_error", "compile", "source_0.sv:11: syntax error")
                        }
                        ("verilator", "array_locators::discarded_locator_calls") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:13:42: syntax error, unexpected ')'",
                        ),
                        ("icarus", "array_locators::wide_associative_index_results") => {
                            ("compile_error", "compile", "source_0.sv:9: syntax error")
                        }
                        ("verilator", "array_locators::wide_associative_index_results") => (
                            "mismatch",
                            "execute",
                            "assert_eq first_last: expected 0x1, got 0x0",
                        ),
                        ("icarus", "array_locators::array_locator_unique_class_handles") => {
                            ("compile_error", "compile", "source_0.sv:18: syntax error")
                        }
                        ("icarus", "class::methods_called_without_parentheses") => {
                            ("compile_error", "compile", "source_0.sv:27: syntax error")
                        }
                        ("icarus", "interfaces::enum_literals_through_aliased_ports") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:7: Errors in port declarations.",
                        ),
                        ("xezim", "interfaces::enum_literals_through_aliased_ports") => (
                            "mismatch",
                            "execute",
                            "assert_eq x_ok: expected 0x1, got 0x0",
                        ),
                        ("icarus", "interfaces::virtual_enum_parameter_defaults") => {
                            ("compile_error", "compile", "source_0.sv:14: syntax error")
                        }
                        ("verilator", "interfaces::virtual_enum_parameter_defaults") => (
                            "compile_error",
                            "compile",
                            "Operator ASSIGN expected 'State' interface on Assign RHS",
                        ),
                        ("icarus", "types::fixed_array_casts_preserve_element_order") => (
                            "compile_error",
                            "compile",
                            "the type of the variable 'source' doesn't match the context type",
                        ),
                        ("verilator", "types::fixed_array_casts_preserve_element_order") => (
                            "compile_error",
                            "compile",
                            "Unsupported: static cast to 'int$[5:3]' from 'int$[0:2]'",
                        ),
                        ("xezim", "types::fixed_array_casts_preserve_element_order") => (
                            "mismatch",
                            "execute",
                            "assert_eq second: expected 0xc, got 0x0",
                        ),
                        ("icarus", "types::fixed_chandle_arrays") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3: error: Syntax error in typedef clause.",
                        ),
                        ("icarus", "types::local_typedefs") => (
                            "compile_error",
                            "compile",
                            "Unable to bind wire/reg/memory `HIGH'",
                        ),
                        ("icarus", "class::prototype_formals_inherit_types") => {
                            ("compile_error", "compile", "source_0.sv:7: syntax error")
                        }
                        ("icarus", "wide_container_elements::integral_reductions") => {
                            ("compile_error", "compile", "source_0.sv:12: syntax error")
                        }
                        ("icarus", "wide_container_elements::four_state_reductions") => {
                            ("compile_error", "compile", "source_0.sv:9: syntax error")
                        }
                        ("verilator", "wide_container_elements::integral_reductions") => {
                            ("compile_error", "compile", "VlWide<3>::VlWide(int)")
                        }
                        ("icarus", "wide_container_elements::constant_concatenation_casts") => (
                            "compile_error",
                            "compile",
                            "Unable to evaluate parameter S value",
                        ),
                        ("verilator", "wide_container_elements::constant_concatenation_casts") => (
                            "compile_error",
                            "compile",
                            "Unsupported: static cast to 'bit[96:0]$[4:3]' from 'logic[7:0]'",
                        ),
                        ("xezim", "wide_container_elements::constant_concatenation_casts") => (
                            "mismatch",
                            "execute",
                            "assert_eq widened: expected 0x1, got 0x0",
                        ),
                        ("icarus", "wide_container_elements::fixed_expression_concatenation") => (
                            "compile_error",
                            "compile",
                            "the type of the variable 'sample' doesn't match the context type.",
                        ),
                        (
                            "verilator",
                            "wide_container_elements::fixed_expression_concatenation",
                        ) => ("compile_error", "compile", "Internal: Unexpected Call"),
                        ("icarus", "wide_container_elements::numeric_array_concatenation") => (
                            "compile_error",
                            "compile",
                            "the type of the variable 'values' doesn't match the context type.",
                        ),
                        ("verilator", "wide_container_elements::numeric_array_concatenation") => (
                            "compile_error",
                            "compile",
                            "cannot convert ‘VlQueue<VlWide<3> >’ to ‘const VlQueue<VlWide<4> >&’",
                        ),
                        ("xezim", "wide_container_elements::numeric_array_concatenation") => (
                            "mismatch",
                            "execute",
                            "assert_eq rounded: expected 0x1, got 0x0",
                        ),
                        (
                            "icarus",
                            "hierarchical_references::unqualified_calls_search_enclosing_instances",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq result: expected 0x2a, got 0x8d",
                        ),
                        (
                            "verilator",
                            "hierarchical_references::unqualified_calls_search_enclosing_instances",
                        ) => (
                            "compile_error",
                            "compile",
                            "Can't find definition of task/function: 'adjust'",
                        ),
                        (
                            "icarus",
                            "hierarchical_references::nested_module_keeps_its_own_ports",
                        ) => ("compile_error", "compile", "Unknown module type: Client"),
                        (
                            "verilator",
                            "hierarchical_references::nested_module_keeps_its_own_ports",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unsupported: module decls within module decls",
                        ),
                        (
                            "verilator",
                            "hierarchical_references::upward_calls_in_parameterized_parents",
                        ) => ("mismatch", "execute", "assert_eq b: expected 0xc, got 0x9"),
                        (
                            "verilator",
                            "hierarchical_references::calls_search_enclosing_generate_blocks",
                        ) => (
                            "compile_error",
                            "compile",
                            "Can't find definition of task/function: 'adjust'",
                        ),
                        (
                            "verilator",
                            "hierarchical_references::interface_calls_in_generate_blocks",
                        ) => (
                            "compile_error",
                            "compile",
                            "Can't find definition of task/function: 'adjust'",
                        ),
                        (
                            "verilator",
                            "hierarchical_references::interface_calls_in_enclosing_instances",
                        ) => (
                            "compile_error",
                            "compile",
                            "Can't find definition of task/function: 'adjust'",
                        ),
                        (
                            "xezim",
                            "hierarchical_references::escaped_instance_indices_are_separate_from_literal_brackets",
                        ) => (
                            "compile_error",
                            "compile",
                            "duplicate instance name 'row.id[1]' in the same scope",
                        ),
                        (
                            "xezim",
                            "hierarchical_references::calls_choose_a_sibling_in_the_enclosing_generate_block",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq first: expected 0x29, got 0x2b",
                        ),
                        (
                            "verilator",
                            "hierarchical_references::interface_calls_choose_the_sibling_of_each_instance",
                        ) => (
                            "compile_error",
                            "compile",
                            "Can't find definition of 'adjust' in dotted task/function: 'src.adjust'",
                        ),
                        (
                            "xezim",
                            "hierarchical_references::interface_calls_choose_the_sibling_of_each_instance",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq first: expected 0x29, got 0x2b",
                        ),
                        ("icarus", "virtual_interfaces::memberless_array_port_order")
                        | ("icarus", "virtual_interfaces::memberless_interface_port_identity") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:4: Errors in port declarations.",
                        ),
                        ("icarus", "virtual_interfaces::package_function_return_queries") => {
                            ("compile_error", "compile", "source_0.sv:10: syntax error")
                        }
                        ("xezim", "virtual_interfaces::package_function_return_queries") => (
                            "mismatch",
                            "execute",
                            "assert_eq ends: expected 0x4b5, got 0x2bc",
                        ),
                        ("icarus", "virtual_interfaces::specialized_enum_members") => {
                            ("compile_error", "compile", "source_0.sv:12: syntax error")
                        }
                        ("verilator", "virtual_interfaces::specialized_enum_members") => (
                            "compile_error",
                            "compile",
                            "Member 'READY' not found in interface 'Bus__N2a'",
                        ),
                        ("xezim", "virtual_interfaces::specialized_enum_members") => (
                            "mismatch",
                            "execute",
                            "assert_eq negative: expected 0xffffffff, got 0xff",
                        ),
                        ("xezim", "virtual_interfaces::virtual_record_class_keys") => (
                            "mismatch",
                            "execute",
                            "assert_eq first: expected 0x1f, got 0x0",
                        ),
                        ("icarus", "virtual_interfaces::unit_import_package_variables") => {
                            ("compile_error", "compile", "source_0.sv:17: syntax error")
                        }
                        ("icarus", "containers::functions_returning_containers") => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here.",
                        ),
                        ("xezim", "containers::functions_returning_containers") => {
                            ("mismatch", "execute", "got [49, 32, 48, 32, 48, 10")
                        }
                        ("icarus", "class::real_properties") => (
                            "runtime_error",
                            "execute",
                            "recv_real(1.000000) not implemented",
                        ),
                        ("icarus", "operators::one_bit_casts") => (
                            "compile_error",
                            "compile",
                            "Method name nesting is not supported yet",
                        ),
                        ("xezim", "operators::one_bit_casts") => (
                            "mismatch",
                            "execute",
                            "assert_eq was_rand: expected 0x1, got 0x0",
                        ),
                        ("icarus", "timing::nonblocking_variable_delay_unknown") => {
                            ("mismatch", "execute", "assert_eq q: expected 0x1, got 0x0")
                        }
                        ("verilator", "timing::nonblocking_variable_delay") => (
                            "mismatch",
                            "execute",
                            "assert_eq q: expected 0x22, got 0x33",
                        ),
                        ("icarus", "logic_gates::udp_delayed_array") => (
                            "compile_error",
                            "compile",
                            "UDPs with a range (drivers [1:0]) are not supported",
                        ),
                        ("icarus", "logic_gates::bidirectional_switch_control_delay")
                        | ("verilator", "logic_gates::udp_delayed_array") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        ("icarus", "timing::gate_array_independent_pending_transitions") => {
                            ("mismatch", "execute", "assert_eq y: expected 0x1, got 0x0")
                        }
                        ("icarus", "timing::vector_transition_delays") => {
                            ("compile_error", "compile", "Net delays not supported.")
                        }
                        ("icarus" | "xezim", "timing::delayed_mixed_state_concatenation") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        ("verilator", "timing::delayed_concatenated_outputs") => {
                            ("mismatch", "execute", "assert_eq hi: expected 0x2, got 0x0")
                        }
                        ("verilator", "timing::fractional_transition_delays") => {
                            ("mismatch", "execute", "assert_eq y: expected 0x1, got 0x0")
                        }
                        ("verilator", "timing::gate_array_independent_pending_transitions") => {
                            ("mismatch", "execute", "assert_eq y: expected 0x1, got 0x0")
                        }
                        ("icarus", "timing::static_formals_of_package_tasks") => {
                            ("compile_error", "compile", "syntax error")
                        }
                        ("xezim", "timing::static_formals_of_package_tasks") => (
                            "mismatch",
                            "execute",
                            "assert_eq first: expected 0x3, got 0x2",
                        ),
                        ("icarus", "class::constrained_enumerations_and_randc") => (
                            "compile_error",
                            "compile",
                            "Constraint declarations not supported",
                        ),
                        ("xezim", "class::constrained_enumerations_and_randc") => (
                            "mismatch",
                            "execute",
                            "assert_eq selected: expected 0x1, got 0x0",
                        ),
                        ("verilator", "class::constrained_enumerations_and_randc") => (
                            "mismatch",
                            "execute",
                            "assert_eq independent: expected 0x1, got 0x0",
                        ),
                        ("icarus", "string::current_string_array_queries") => {
                            ("compile_error", "compile", "Segmentation fault")
                        }
                        ("icarus", "string::current_string_array_queries_invalid_dimension") => {
                            ("runtime_error", "execute", "native testbench failed")
                        }
                        ("icarus", "string::string_array_field_selector_copy_out") => (
                            "compile_error",
                            "compile",
                            "Unpacked structs not supported.",
                        ),
                        ("verilator", "string::string_array_field_selector_copy_out") => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x7, got 0x0",
                        ),
                        ("xezim", "string::string_array_field_selector_copy_out") => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0x7, got 0x6",
                        ),
                        ("verilator", "string::current_string_array_queries") => (
                            "mismatch",
                            "execute",
                            "assert_eq empty_ok: expected 0x1, got 0x0",
                        ),
                        (
                            "icarus",
                            "string::string_inside_ranges"
                            | "string::string_inside_ranges_combinational",
                        ) => (
                            "compile_error",
                            "compile",
                            "\"inside\" expressions not supported yet",
                        ),
                        ("verilator", "string::string_inside_ranges") => (
                            "compile_error",
                            "compile",
                            "Unsupported: Unbounded ('$') outside of queue or string operations",
                        ),
                        (
                            "icarus",
                            "hierarchy::array_parameter_typedef_copies_and_initializers",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unable to evaluate parameter a value",
                        ),
                        ("icarus", "hierarchy::cast_array_parameter_copies_and_overrides") => (
                            "compile_error",
                            "compile",
                            "unpacked array parameters are not supported yet.",
                        ),
                        ("verilator", "hierarchy::cast_array_parameter_copies_and_overrides") => (
                            "compile_error",
                            "compile",
                            "Unsupported: static cast to 'int$[5:3]' from 'int$[0:2]'",
                        ),
                        ("xezim", "hierarchy::cast_array_parameter_copies_and_overrides") => (
                            "mismatch",
                            "execute",
                            "assert_eq local_code: expected 0x1b26d, got 0x0",
                        ),
                        ("xezim", "hierarchy::wide_bit_stream_array_parameter_casts") => (
                            "mismatch",
                            "execute",
                            "assert_eq local_ok: expected 0x1, got 0x0",
                        ),
                        ("xezim", "hierarchy::ambiguous_array_parameter_conditionals") => (
                            "mismatch",
                            "execute",
                            "assert_eq sum: expected 0xb, got 0x20",
                        ),
                        ("xezim", "hierarchy::array_parameter_typedef_copies_and_initializers") => {
                            (
                                "mismatch",
                                "execute",
                                "assert_eq first: expected 0x15, got 0x0",
                            )
                        }
                        ("xezim", "hierarchy::imported_array_constants_in_generate_conditions") => {
                            (
                                "mismatch",
                                "execute",
                                "assert_eq first: expected 0x5, got 0xffffffff",
                            )
                        }
                        ("icarus", "hierarchy::implicit_nested_module_instance") => {
                            ("compile_error", "compile", "Unknown module type: addend")
                        }
                        ("icarus", "hierarchy::nested_modules_with_the_same_name") => {
                            ("compile_error", "compile", "Unknown module type: Child")
                        }
                        ("xezim", "hierarchy::nested_modules_with_the_same_name") => (
                            "compile_error",
                            "compile",
                            "port 'word' is not a port of module 'Child'",
                        ),
                        ("icarus", "hierarchy::nested_module_enclosing_typedef") => {
                            ("compile_error", "compile", "Unknown module type: Leaf")
                        }
                        (
                            "verilator",
                            "hierarchy::implicit_nested_module_instance"
                            | "hierarchy::nested_module_enclosing_typedef"
                            | "hierarchy::nested_modules_with_the_same_name",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unsupported: module decls within module decls",
                        ),
                        ("xezim", "hierarchy::implicit_nested_module_instance") => (
                            "mismatch",
                            "execute",
                            "reads observed with unknown bits in a two-state run",
                        ),
                        (
                            "icarus",
                            "hierarchy::interface_port_calls_from_a_sibling_share_the_owner"
                            | "hierarchy::interface_port_calls_reach_the_selected_instance",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:9: Errors in port declarations.",
                        ),
                        ("icarus", "hierarchy::large_array_parameter_elements_are_constants") => {
                            ("compile_error", "compile", "Invalid module item.")
                        }
                        (
                            "icarus",
                            "hierarchy::ambiguous_array_parameter_conditionals"
                            | "hierarchy::generated_array_parameters_in_instance_overrides"
                            | "hierarchy::imported_array_constants_in_generate_conditions"
                            | "hierarchy::wide_array_parameter_elements"
                            | "hierarchy::wide_bit_stream_array_parameter_casts",
                        ) => (
                            "compile_error",
                            "compile",
                            "unpacked array parameters are not supported yet",
                        ),
                        ("icarus", "hierarchy::large_module_instance_array") => (
                            "compile_error",
                            "compile",
                            "Array a needs an array index here.",
                        ),
                        ("icarus", "hierarchy::hierarchical_real_parameters") => (
                            "mismatch",
                            "execute",
                            "assert_eq typed: expected 0x1, got 0x0",
                        ),
                        (
                            "icarus" | "verilator" | "xezim",
                            "hierarchy::hierarchical_shortreal_parameters",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq rounded: expected 0x1, got 0x0",
                        ),
                        ("icarus", "hierarchy::hierarchical_parameter_packed_dimensions") => (
                            "compile_error",
                            "compile",
                            "packed array parameters are not supported yet",
                        ),
                        ("verilator", "hierarchy::reads_parameters_of_generated_blocks") => (
                            "compile_error",
                            "compile",
                            "Genvar 'i' used outside generate for loop",
                        ),
                        (
                            "xezim",
                            "hierarchy::generated_array_parameters_in_instance_overrides",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq left: expected 0x2d, got 0x0",
                        ),
                        ("xezim", "hierarchy::reads_parameters_of_generated_blocks") => (
                            "compile_error",
                            "compile",
                            "hierarchical name 'a.row[1].i' does not resolve",
                        ),
                        (
                            "icarus",
                            "operators::inside_real_constants"
                            | "operators::inside_real_fixed_arrays"
                            | "operators::inside_real_values"
                            | "string::fixed_string_array_inside"
                            | "string::fixed_string_subarray_inside"
                            | "synthesizable::fixed_array_inside_membership"
                            | "synthesizable::fixed_array_inside_wildcard"
                            | "synthesizable::fixed_subarray_inside_membership",
                        ) => (
                            "compile_error",
                            "compile",
                            "\"inside\" expressions not supported yet",
                        ),
                        ("icarus", "synthesizable::fixed_array_inside_constant") => (
                            "compile_error",
                            "compile",
                            "unpacked array parameters are not supported yet",
                        ),
                        ("icarus", "synthesizable::instance_array_distributes_unpacked_rows") => (
                            "compile_error",
                            "compile",
                            "failed assertion prts.size()==1",
                        ),
                        ("xezim", "synthesizable::instance_array_distributes_unpacked_rows") => (
                            "mismatch",
                            "execute",
                            "assert_eq y: expected 0xd143, got 0x0",
                        ),
                        ("verilator", "synthesizable::fixed_array_inside_constant") => (
                            "compile_error",
                            "compile",
                            "can't convert a CMETHODHARD 'inside' to constant",
                        ),
                        (
                            "verilator",
                            "synthesizable::fixed_array_inside_membership"
                            | "synthesizable::fixed_subarray_inside_membership",
                        ) => ("compile_error", "compile", "cannot convert"),
                        (
                            "verilator",
                            "string::fixed_string_array_inside"
                            | "string::fixed_string_subarray_inside",
                        ) => ("compile_error", "compile", "no match for"),
                        ("icarus", "hierarchy::unselected_configuration") => {
                            ("compile_error", "compile", "source_0.sv:6: syntax error")
                        }
                        ("verilator", "hierarchy::unselected_configuration") => (
                            "compile_error",
                            "compile",
                            "Unsupported: config localparam declaration",
                        ),
                        ("xezim", "hierarchy::unselected_configuration") => {
                            ("compile_error", "compile", "unexpected token: \"config\"")
                        }
                        (
                            "icarus",
                            "string::character_nba_edge"
                            | "string::character_nba_order"
                            | "string::character_nba_unknown_array_index",
                        ) => ("runtime_error", "execute", "of_ASSIGN_VEC4_OFF_D"),
                        ("icarus", "string::character_nba_fixed_array") => {
                            ("compile_error", "compile", "eval_logic_into_integer")
                        }
                        ("icarus", "string::character_nba_timing") => {
                            ("compile_error", "compile", "show_stmt_assign_sig_string")
                        }
                        ("verilator", "string::character_nba_fixed_array") => (
                            "compile_error",
                            "compile",
                            "lvalue required as left operand of assignment",
                        ),
                        ("verilator", "string::character_nba_order") => (
                            "mismatch",
                            "execute",
                            "assert_eq after_nba: expected 0x1, got 0x0",
                        ),
                        ("verilator", "string::character_nba_timing") => (
                            "compile_error",
                            "compile",
                            "Unsupported: repeat event control",
                        ),
                        ("icarus", "string::foreach_iterates_the_characters") => {
                            ("compile_error", "compile", "syntax error")
                        }
                        ("xezim", "string::foreach_iterates_the_characters") => (
                            "mismatch",
                            "execute",
                            "assert_eq before_b: expected 0x2, got 0x1",
                        ),
                        ("icarus", "array_locators::ordering_methods_with_expressions") => {
                            ("compile_error", "compile", "syntax error")
                        }
                        ("icarus", "types::enum_methods_on_packed_array_elements") => {
                            ("compile_error", "compile", "has no method \"name(...)\"")
                        }
                        (
                            "icarus",
                            "operators::case_inside_collection_selector"
                            | "operators::case_inside_collections",
                        ) => (
                            "compile_error",
                            "compile",
                            "Incomprehensible case expression.",
                        ),
                        ("icarus", "operators::unbounded_inside_ranges") => {
                            ("compile_error", "compile", "source_0.sv:2: syntax error")
                        }
                        ("verilator", "operators::unbounded_inside_ranges") => (
                            "mismatch",
                            "execute",
                            "assert_eq result: expected 0x5, got 0x1",
                        ),
                        (
                            "icarus",
                            "operators::let_captures_module_signals_in_shadowing_blocks",
                        ) => (
                            "compile_error",
                            "compile",
                            "let declarations (value) are not currently supported",
                        ),
                        ("icarus", "operators::let_captures_generate_parameters_and_signals") => (
                            "compile_error",
                            "compile",
                            "let declarations (f) are not currently supported",
                        ),
                        ("xezim", "operators::let_captures_generate_parameters_and_signals") => {
                            ("mismatch", "execute", "assert_eq a: expected 0x4, got 0x9")
                        }
                        ("icarus", "operators::let_captures_specialized_module_parameters") => (
                            "compile_error",
                            "compile",
                            "let declarations (captured) are not currently supported",
                        ),
                        (
                            "verilator",
                            "operators::let_captures_module_signals_in_shadowing_blocks",
                        ) => (
                            "compile_error",
                            "compile",
                            "Non-constant default value in missing argument",
                        ),
                        ("verilator", "operators::let_captures_specialized_module_parameters") => {
                            ("compile_error", "compile", "Verilator internal fault")
                        }
                        ("icarus", "operators::let_in_subroutines_and_procedural_blocks") => (
                            "compile_error",
                            "compile",
                            "let declarations (add) are not currently supported",
                        ),
                        ("icarus", "generate::enum_members_in_generate_subroutines") => (
                            "compile_error",
                            "compile",
                            "Unable to bind wire/reg/memory `IDLE' in `celox_suite_tb.dut.lane[0].advance'",
                        ),
                        ("xezim", "generate::enum_members_in_generate_subroutines") => (
                            "mismatch",
                            "execute",
                            "assert_eq second: expected 0x2b, got 0x2a",
                        ),
                        ("icarus", "generate::let_scopes_in_generate_blocks") => (
                            "compile_error",
                            "compile",
                            "let declarations (combine) are not currently supported",
                        ),
                        ("icarus", "containers::foreach_enumeration_index_methods") => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here",
                        ),
                        ("icarus", "containers::four_state_container_equality") => {
                            ("compile_error", "compile", "draw_eval_vec4: Assertion")
                        }
                        ("xezim", "containers::four_state_container_equality") => (
                            "mismatch",
                            "execute",
                            "assert_eq flags: expected 0xf, got 0xd",
                        ),
                        ("icarus", "system_functions::casts_to_enumerated_types") => (
                            "compile_error",
                            "compile",
                            "Method name nesting is not supported yet.",
                        ),
                        ("verilator", "system_functions::casts_to_enumerated_types") => (
                            "compile_error",
                            "compile",
                            "Implicit conversion to enum 'enum{}Top.Colors'",
                        ),
                        ("xezim", "system_functions::casts_to_enumerated_types") => (
                            "mismatch",
                            "execute",
                            "52, 32, 51, 10, 49, 32, 72, 73, 71, 72, 10]",
                        ),
                        (
                            "icarus",
                            "system_functions::casts_to_enumerated_types_check_whole_values",
                        ) => (
                            "compile_error",
                            "compile",
                            "\"inside\" expressions not supported yet.",
                        ),
                        (
                            "icarus",
                            "system_functions::casts_to_enumerated_types_reject_class_handles",
                        ) => ("compile_error", "compile", "source_0.sv:19: syntax error"),
                        (
                            "verilator",
                            "system_functions::casts_to_enumerated_types_reject_class_handles",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unsupported: $cast to 'enum{}Top.Bit' from 'class{}Item'",
                        ),
                        (
                            "xezim",
                            "system_functions::casts_to_enumerated_types_check_whole_values",
                        ) => (
                            "mismatch",
                            "execute",
                            "48, 32, 72, 73, 71, 72, 10, 49, 32, 79, 78, 69, 10, 49, 32, 79, 78, 69, 10, 49, 32, 79, 78, 69, 10]",
                        ),
                        (
                            "xezim",
                            "system_functions::casts_to_enumerated_types_reject_class_handles",
                        ) => (
                            "mismatch",
                            "execute",
                            "49, 32, 90, 69, 82, 79, 10, 49, 32, 90, 69, 82, 79, 10, 49, 32, 90, 69, 82, 79, 10]",
                        ),
                        (
                            "icarus",
                            "system_functions::casts_to_enumerated_types_size_sources_by_themselves",
                        ) => (
                            "runtime_error",
                            "execute",
                            "System task/function $cast() is not defined by any module.",
                        ),
                        (
                            "verilator",
                            "system_functions::casts_to_enumerated_types_size_sources_by_themselves",
                        ) => (
                            "compile_error",
                            "compile",
                            "Implicit conversion to enum 'enum{}Top.Wide'",
                        ),
                        (
                            "icarus",
                            "system_functions::casts_evaluate_destination_operands_once",
                        ) => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here.",
                        ),
                        (
                            "verilator",
                            "system_functions::casts_evaluate_destination_operands_once",
                        ) => (
                            "mismatch",
                            "execute",
                            "got [48, 32, 48, 10, 49, 32, 49, 32, 72",
                        ),
                        ("xezim", "system_functions::casts_evaluate_destination_operands_once") => {
                            (
                                "mismatch",
                                "execute",
                                "got [49, 32, 49, 10, 49, 32, 50, 32, 72",
                            )
                        }
                        (
                            "xezim",
                            "system_functions::casts_to_enumerated_types_size_sources_by_themselves",
                        ) => (
                            "mismatch",
                            "execute",
                            "got [49, 32, 85, 78, 73, 84, 10, 49, 32, 10]",
                        ),
                        ("icarus", "system_functions::casts_of_constants_to_enumerated_types") => {
                            ("compile_error", "compile", "source_0.sv:11: syntax error")
                        }
                        ("xezim", "system_functions::casts_of_constants_to_enumerated_types") => (
                            "compile_error",
                            "compile",
                            "expected RParen, found Identifier 'P'",
                        ),
                        ("icarus", "system_functions::casts_of_comparisons_and_cast_results") => (
                            "runtime_error",
                            "execute",
                            "System task/function $cast() is not defined by any module.",
                        ),
                        (
                            "icarus",
                            "system_functions::casts_through_struct_members_and_string_keys",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unpacked structs not supported.",
                        ),
                        (
                            "xezim",
                            "system_functions::casts_through_struct_members_and_string_keys",
                        ) => (
                            "mismatch",
                            "execute",
                            "49, 32, 50, 10, 51, 32, 49, 32, 78, 73, 78, 69, 10]",
                        ),
                        (
                            "icarus",
                            "system_functions::casts_address_destinations_as_assignments",
                        ) => (
                            "compile_error",
                            "compile",
                            "Streaming concatenation not supported.",
                        ),
                        (
                            "icarus",
                            "system_functions::casts_of_members_of_specialized_structures",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unpacked structs not supported.",
                        ),
                        (
                            "icarus",
                            "system_functions::casts_to_enumerated_types_reject_unknown_bits",
                        ) => ("compile_error", "compile", "draw_eval_vec4: Assertion"),
                        (
                            "xezim",
                            "system_functions::casts_to_enumerated_types_reject_unknown_bits",
                        ) => ("mismatch", "execute", "49, 32, 79, 70, 70, 10]"),
                        ("verilator", "system_functions::wide_enumerated_types") => (
                            "compile_error",
                            "compile",
                            "Unsupported: enum next/prev/name method on enum with > 64 bits",
                        ),
                        ("icarus", "system_functions::wide_enumerated_types") => {
                            ("compile_error", "compile", "source_0.sv:26: syntax error")
                        }
                        ("xezim", "system_functions::wide_enumerated_types") => (
                            "mismatch",
                            "execute",
                            "90, 69, 82, 79, 10, 48, 32, 48, 32, 49, 10]",
                        ),
                        ("icarus", "class::nested_value_selects") => (
                            "compile_error",
                            "compile",
                            "Index expressions don't apply to this type of property",
                        ),
                        ("icarus", "class::property_assignment_sites") => {
                            ("compile_error", "compile", "source_0.sv:19: syntax error")
                        }
                        ("icarus", "class::packed_structure_property_members") => {
                            ("compile_error", "compile", "source_0.sv:27: syntax error")
                        }
                        ("verilator", "class::tagged_members_of_structure_properties") => (
                            "compile_error",
                            "compile",
                            "Unsupported: void (for tagged unions)",
                        ),
                        ("icarus", "class::tagged_members_of_structure_properties") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("icarus", "class::property_member_assignment_sites") => {
                            ("compile_error", "compile", "source_0.sv:17: syntax error")
                        }
                        ("icarus", "class::property_place_addresses") => (
                            "compile_error",
                            "compile",
                            "sorry: Streaming concatenation not supported.",
                        ),
                        ("icarus", "class::property_member_place_addresses") => (
                            "compile_error",
                            "compile",
                            "sorry: I do not know how to elaborate assignment patterns using old method.",
                        ),
                        ("icarus", "class::formatting_task_place_outputs") => (
                            "runtime_error",
                            "execute",
                            "native testbench exited without reaching $finish",
                        ),
                        ("icarus", "containers::element_part_selects") => {
                            ("compile_error", "compile", "Unpacked structs not supported")
                        }
                        ("icarus" | "xezim", "scan::sscanf_hierarchical_path")
                        | ("xezim", "scan::sscanf_subroutine_scope") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        ("icarus", "scan::sscanf_subroutine_scope") => (
                            "compile_error",
                            "compile",
                            "modport task/function ports are not yet supported",
                        ),
                        ("verilator", "scan::sscanf_hierarchical_path") => {
                            ("compile_error", "compile", "expecting STRING")
                        }
                        ("verilator", "scan::sscanf_subroutine_scope") => {
                            ("compile_error", "compile", "Unsupported: %m in $fscanf")
                        }
                        ("verilator", "scan::sscanf_timeformat_rounding") => {
                            ("compile_error", "compile", "expression had 2, format had 3")
                        }
                        (
                            "xezim",
                            "scan::sscanf_timeformat_rounding"
                            | "scan::sscanf_default_and_updated_time_units",
                        ) => ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0"),
                        ("icarus", "scan::sscanf_selected_byte_rows") => (
                            "compile_error",
                            "compile",
                            "array of dynamic array type is not yet supported",
                        ),
                        ("verilator" | "xezim", "scan::sscanf_selected_byte_rows") => (
                            "mismatch",
                            "execute",
                            "assert_eq fixed_ok: expected 0x1, got 0x0",
                        ),
                        ("icarus", "scan::sscanf_unformatted_four_state_vectors") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0xX")
                        }
                        ("xezim", "scan::sscanf_unformatted_two_state_words") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        ("xezim", "scan::sscanf_unformatted_four_state_vectors") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        (
                            "icarus",
                            "scan::sscanf_strength_fields"
                            | "scan::sscanf_four_state_strength_fields",
                        ) => (
                            "runtime_error",
                            "execute",
                            "native testbench exited without reaching $finish",
                        ),
                        ("verilator", "scan::sscanf_strength_fields") => (
                            "runtime_error",
                            "execute",
                            "native testbench failed: exit status: 1",
                        ),
                        (
                            "xezim",
                            "scan::sscanf_strength_fields"
                            | "scan::sscanf_four_state_strength_fields",
                        ) => ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0"),
                        ("icarus", "scan::sscanf_byte_sequences_and_properties") => (
                            "compile_error",
                            "compile",
                            "Queues inside classes are not yet supported",
                        ),
                        ("verilator" | "xezim", "scan::sscanf_byte_sequences_and_properties") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        ("icarus", "scan::sscanf_fixed_byte_array_words") => (
                            "compile_error",
                            "compile",
                            "Array rows[pick()] needs 2 indices",
                        ),
                        ("verilator" | "xezim", "scan::sscanf_fixed_byte_array_words") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        ("verilator", "scan::sscanf_time_format_and_scope") => (
                            "mismatch",
                            "execute",
                            "assert_eq format_rounds: expected 0x1, got 0x0",
                        ),
                        ("icarus", "scan::sscanf_string_and_packed_fields") => (
                            "runtime_error",
                            "execute",
                            "native testbench exited without reaching $finish",
                        ),
                        ("icarus", "scan::sscanf_selected_strings") => (
                            "runtime_error",
                            "execute",
                            "get_word(vvp_vector4_t) not implemented for 17vvp_darray_string",
                        ),
                        (
                            "verilator",
                            "stochastic_queues::fifo_lifo_and_status"
                            | "stochastic_queues::statistics_follow_simulation_time",
                        ) => (
                            "compile_error",
                            "compile",
                            "reserved word not implemented: '$q_initialize'",
                        ),
                        ("verilator", "scan::sscanf_string_and_packed_fields") => (
                            "mismatch",
                            "execute",
                            "assert_eq words_ok: expected 0x1, got 0x0",
                        ),
                        ("xezim", "scan::sscanf_string_and_packed_fields") => (
                            "mismatch",
                            "execute",
                            "assert_eq words_ok: expected 0x1, got 0x0",
                        ),
                        ("xezim", "scan::sscanf_selected_strings") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        ("icarus", "scan::sscanf_unpacked_byte_sequences") => (
                            "compile_error",
                            "compile",
                            "Array rows[pick()] needs 2 indices",
                        ),
                        ("verilator", "scan::sscanf_unpacked_byte_sequences") => (
                            "compile_error",
                            "compile",
                            "cannot convert ‘VlUnpacked<unsigned char, 3>’",
                        ),
                        ("xezim", "scan::sscanf_unpacked_byte_sequences") => (
                            "mismatch",
                            "execute",
                            "assert_eq fixed_ok: expected 0x1, got 0x0",
                        ),
                        ("icarus", "scan::sscanf_class_property_outputs") => {
                            ("compile_error", "compile", "is not an input port")
                        }
                        ("icarus", "scan::sscanf_inputs_before_property_outputs") => {
                            ("runtime_error", "execute", "unresolved functor reference")
                        }
                        ("icarus", "class::specializations_of_procedural_constants") => {
                            ("compile_error", "compile", "syntax error")
                        }
                        ("icarus", "class::specializations_of_procedural_aggregate_types") => {
                            ("compile_error", "compile", "syntax error")
                        }
                        ("verilator", "class::specializations_of_procedural_aggregate_types") => (
                            "mismatch",
                            "execute",
                            "assert_eq sum: expected 0x20907, got 0x51647",
                        ),
                        ("icarus", "containers::returned_patterns_take_the_result_type") => (
                            "compile_error",
                            "compile",
                            "Unpacked structs not supported.",
                        ),
                        ("xezim", "containers::returned_patterns_take_the_result_type") => (
                            "mismatch",
                            "execute",
                            "54, 52, 32, 50, 10, 49, 32, 49, 32, 49, 10]",
                        ),
                        ("icarus", "containers::conditionals_received_by_containers") => {
                            ("compile_error", "compile", "source_0.sv:16: syntax error")
                        }
                        ("xezim", "containers::conditionals_received_by_containers") => (
                            "mismatch",
                            "execute",
                            "49, 10, 49, 32, 49, 10, 49, 32, 48, 10]",
                        ),
                        ("verilator", "containers::containers_received_from_any_expression") => (
                            "compile_error",
                            "compile",
                            "Unsupported: static cast to 'int$[$]' from 'int$[]'",
                        ),
                        ("icarus", "containers::containers_received_from_any_expression") => (
                            "compile_error",
                            "compile",
                            "Streaming concatenation not supported.",
                        ),
                        ("xezim", "containers::containers_received_from_any_expression") => {
                            ("mismatch", "execute", "49, 32, 49, 10, 49, 32, 48, 10]")
                        }
                        (
                            "icarus",
                            "containers::nested_bounded_queues_are_assigned_elementwise",
                        ) => ("compile_error", "compile", "is not yet supported."),
                        ("xezim", "containers::nested_bounded_queues_are_assigned_elementwise") => {
                            ("mismatch", "execute", "10, 49, 32, 49, 32, 49, 10]")
                        }
                        ("icarus", "containers::container_values_are_converted_on_every_path") => {
                            ("compile_error", "compile", "source_0.sv:30: syntax error")
                        }
                        ("xezim", "containers::container_values_are_converted_on_every_path") => {
                            ("mismatch", "execute", "10, 48, 10, 49, 32, 49, 10]")
                        }
                        ("icarus", "class::constrained_randomize_state_properties") => (
                            "compile_error",
                            "compile",
                            "Constraint declarations not supported",
                        ),
                        ("icarus", "class::constrained_randomize_rand_objects") => (
                            "compile_error",
                            "compile",
                            "Constraint declarations not supported",
                        ),
                        ("verilator", "class::constrained_randomize_rand_objects") => {
                            ("runtime_error", "execute", "native testbench failed")
                        }
                        ("icarus", "class::constrained_randomize_rand_arrays") => (
                            "compile_error",
                            "compile",
                            "Constraint declarations not supported",
                        ),
                        ("icarus", "class::constrained_randomize_shifts") => (
                            "compile_error",
                            "compile",
                            "Constraint declarations not supported",
                        ),
                        ("icarus", "class::output_arguments_write_class_properties") => {
                            ("compile_error", "compile", "syntax error")
                        }
                        ("icarus", "class::virtual_interface_property_waits") => {
                            ("compile_error", "compile", "Invalid class item")
                        }
                        ("icarus", "class::constrained_randomize_foreach") => (
                            "compile_error",
                            "compile",
                            "Constraint declarations not supported",
                        ),
                        ("icarus", "containers::associative_patterns_with_keys") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
                        ("icarus", "containers::ambiguous_conditions_of_containers") => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here.",
                        ),
                        ("xezim", "containers::associative_patterns_with_keys") => {
                            ("mismatch", "execute", "50, 32, 53, 10, 50, 32, 53, 10]")
                        }
                        ("xezim", "containers::ambiguous_conditions_of_containers") => {
                            ("mismatch", "execute", "49, 32, 49, 10, 49, 10]")
                        }
                        ("icarus", "containers::conversions_before_ambiguous_merges") => {
                            ("compile_error", "compile", "source_0.sv:13: syntax error")
                        }
                        ("xezim", "containers::conversions_before_ambiguous_merges") => {
                            ("mismatch", "execute", "48, 32, 48, 32, 48, 10]")
                        }
                        ("icarus", "containers::untargeted_and_nested_container_merges") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:17: error: The expression 'row' cannot be implicitly cast",
                        ),
                        ("xezim", "containers::untargeted_and_nested_container_merges") => {
                            ("mismatch", "execute", "49, 32, 48, 10, 120, 10]")
                        }
                        ("icarus", "concurrent_assertions::subroutine_calls_in_actions") => {
                            ("compile_error", "compile", "source_0.sv:22: syntax error")
                        }
                        ("verilator", "concurrent_assertions::subroutine_calls_in_actions") => (
                            "mismatch",
                            "execute",
                            "assert_eq sampled: expected 0x1, got 0x0",
                        ),
                        ("verilator", "concurrent_assertions::named_sequences_and_properties") => {
                            ("compile_error", "compile", "Verilator internal fault")
                        }
                        ("verilator", "concurrent_assertions::named_sequence_leading_clock") => (
                            "compile_error",
                            "compile",
                            "Unsupported: multiclocked sequence or property",
                        ),
                        ("icarus", "concurrent_assertions::named_sequences_and_properties") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:5: sorry: concurrent_assertion_item not supported",
                        ),
                        ("icarus", "concurrent_assertions::named_sequence_leading_clock") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
                        ("xezim", "concurrent_assertions::named_sequence_leading_clock") => (
                            "mismatch",
                            "execute",
                            "assert_eq low_passed: expected 0x1, got 0x2",
                        ),
                        ("icarus", "types::ranged_enum_large_suffix") => (
                            "compile_error",
                            "compile",
                            "Unable to bind wire/reg/memory `V18446744073709551616'",
                        ),
                        ("verilator", "types::ranged_enum_large_suffix") => (
                            "compile_error",
                            "compile",
                            "Too many digits for 1 bit number",
                        ),
                        ("verilator", "types::type_operator") => (
                            "mismatch",
                            "execute",
                            "assert_eq hits: expected 0xff, got 0xef",
                        ),
                        ("icarus", "types::type_operator") => {
                            ("compile_error", "compile", "syntax error")
                        }
                        ("xezim", "types::enum_members_on_function_results") => (
                            "compile_error",
                            "compile",
                            "Undeclared identifier 'Ready' at <case>/source_0.sv:8:22",
                        ),
                        ("xezim", "types::type_operator") => (
                            "mismatch",
                            "execute",
                            "assert_eq hits: expected 0xff, got 0x4be",
                        ),
                        ("icarus", "system_functions::casts_between_numeric_types") => {
                            ("compile_error", "compile", "source_0.sv:39: syntax error")
                        }
                        ("xezim", "system_functions::casts_between_numeric_types") => {
                            ("mismatch", "execute", "expect_output: expected")
                        }
                        ("verilator", "concurrent_assertions::sequences_over_cycles") => (
                            "compile_error",
                            "compile",
                            "Unsupported: Write to variable in sampled expression",
                        ),
                        ("icarus", "concurrent_assertions::sequences_over_cycles") => {
                            ("compile_error", "compile", "Icarus build exit status")
                        }
                        (
                            "verilator",
                            "concurrent_assertions::sequence_values_over_sampled_ticks",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq marks: expected 0x5, got 0x0",
                        ),
                        ("xezim", "concurrent_assertions::sequence_values_over_sampled_ticks") => (
                            "mismatch",
                            "execute",
                            "assert_eq n_passed: expected 0x12, got 0x3",
                        ),
                        ("icarus", "concurrent_assertions::sequence_values_over_sampled_ticks") => {
                            ("compile_error", "compile", "source_0.sv:14: syntax error")
                        }
                        ("icarus", "containers::fixed_size_arrays_take_dynamic_array_elements") => {
                            (
                                "compile_error",
                                "compile",
                                "the type of the variable 'q' doesn't match the context type",
                            )
                        }
                        (
                            "icarus",
                            "containers::fixed_size_arrays_take_wide_dynamic_array_elements",
                        ) => (
                            "compile_error",
                            "compile",
                            "the type of the variable 'w' doesn't match the context type",
                        ),
                        (
                            "verilator",
                            "containers::fixed_size_arrays_take_dynamic_array_elements",
                        ) => (
                            "compile_error",
                            "compile",
                            "is not an unpacked array, but is in an unpacked array context",
                        ),
                        (
                            "verilator",
                            "containers::fixed_size_arrays_take_wide_dynamic_array_elements",
                        ) => (
                            "compile_error",
                            "compile",
                            "Assignment between 2-state and 4-state types requires equivalent element types",
                        ),
                        ("verilator", "class::waits_on_instance_properties") => (
                            "mismatch",
                            "execute",
                            "assert_eq t_func: expected 0x6, got 0x0",
                        ),
                        ("icarus", "class::waits_on_instance_properties") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:22: sorry: Constraint declarations not supported.",
                        ),
                        ("icarus", "class::waits_on_properties_in_package_subroutines") => (
                            "compile_error",
                            "compile",
                            "internal error: Empty NexusSet from wait expression.",
                        ),
                        (
                            "icarus",
                            "containers::fixed_size_arrays_take_dynamic_arrays_of_any_element_type",
                        ) => (
                            "compile_error",
                            "compile",
                            "sorry: Unpacked structs not supported.",
                        ),
                        (
                            "verilator",
                            "containers::fixed_size_arrays_take_dynamic_arrays_of_any_element_type",
                        ) => (
                            "compile_error",
                            "compile",
                            "is not an unpacked array, but is in an unpacked array context",
                        ),
                        (
                            "xezim",
                            "containers::fixed_size_arrays_take_dynamic_arrays_of_any_element_type",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq structs: expected 0x1, got 0x0",
                        ),
                        ("icarus", "containers::numeric_array_concatenation") => (
                            "compile_error",
                            "compile",
                            "the type of the variable 'tail' doesn't match the context type.",
                        ),
                        ("verilator", "containers::numeric_array_concatenation") => (
                            "compile_error",
                            "compile",
                            "cannot convert ‘VlQueue<double>’ to ‘const VlQueue<unsigned int>&’",
                        ),
                        ("icarus", "containers::cast_to_dynamic_array") => (
                            "compile_error",
                            "compile",
                            "Array pair needs an array index here.",
                        ),
                        ("verilator", "containers::cast_to_dynamic_array") => (
                            "compile_error",
                            "compile",
                            "Unsupported: static cast to 'int$[]' from 'int$[7:6]'",
                        ),
                        ("xezim", "containers::cast_to_dynamic_array") => (
                            "mismatch",
                            "execute",
                            "assert_eq tail: expected 0xf07, got 0xaf0",
                        ),
                        (
                            "icarus",
                            "containers::casts_of_dynamic_arrays_to_fixed_size_ones_check_the_size",
                        ) => (
                            "compile_error",
                            "compile",
                            "Dynamic array of type `class Cell{}` is not yet supported.",
                        ),
                        (
                            "verilator",
                            "containers::casts_of_dynamic_arrays_to_fixed_size_ones_check_the_size",
                        ) => ("compile_error", "compile", "Unsupported: $cast to"),
                        (
                            "xezim",
                            "containers::casts_of_dynamic_arrays_to_fixed_size_ones_check_the_size",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq first: expected 0x5, got 0x0",
                        ),
                        ("xezim", "containers::fixed_size_arrays_take_dynamic_array_elements") => (
                            "mismatch",
                            "execute",
                            "assert_eq element: expected 0x5, got 0x0",
                        ),
                        ("icarus", "concurrent_assertions::asserted_clock_with_async_reset") => (
                            "runtime_error",
                            "execute",
                            "System task/function $past() is not defined by any module.",
                        ),
                        (
                            "icarus",
                            "concurrent_assertions::timed_history_with_two_async_controls",
                        ) => (
                            "runtime_error",
                            "execute",
                            "System task/function $past() is not defined by any module.",
                        ),
                        ("icarus", "concurrent_assertions::history_on_modport_clock") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:7: Errors in port declarations.",
                        ),
                        ("icarus", "concurrent_assertions::history_with_distinct_clock_names") => (
                            "runtime_error",
                            "execute",
                            "System task/function $past() is not defined by any module.",
                        ),
                        ("icarus", "concurrent_assertions::history_on_packed_clock_and_reset") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:7: Errors in port declarations.",
                        ),
                        ("icarus", "concurrent_assertions::history_on_part_select") => (
                            "runtime_error",
                            "execute",
                            "System task/function $past() is not defined by any module.",
                        ),
                        ("icarus", "concurrent_assertions::history_on_generate_array_clock") => (
                            "runtime_error",
                            "execute",
                            "System task/function $past() is not defined by any module.",
                        ),
                        ("icarus", "concurrent_assertions::history_on_interface_array_port") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:7: Errors in port declarations.",
                        ),
                        ("icarus", "concurrent_assertions::history_on_disjoint_union_bits") => (
                            "runtime_error",
                            "execute",
                            "System task/function $past() is not defined by any module.",
                        ),
                        ("icarus", "concurrent_assertions::boolean_iff_properties") => {
                            ("compile_error", "compile", "source_0.sv:4: syntax error")
                        }
                        ("xezim", "concurrent_assertions::boolean_iff_properties") => {
                            ("mismatch", "execute", "assert_eq p2: expected 0x4, got 0x3")
                        }
                        ("icarus", "class::body_parameters_are_local") => (
                            "compile_error",
                            "compile",
                            "sorry: External methods are not yet supported.",
                        ),
                        ("xezim", "class::body_parameters_are_local") => (
                            "mismatch",
                            "execute",
                            "assert_eq body: expected 0x7, got 0x1",
                        ),
                        ("verilator", "concurrent_assertions::expect_statements") => {
                            ("compile_error", "compile", "Unsupported: expect")
                        }
                        ("icarus", "concurrent_assertions::expect_statements") => {
                            ("compile_error", "compile", "source_0.sv:6: syntax error")
                        }
                        ("xezim", "concurrent_assertions::expect_statements") => {
                            ("mismatch", "execute", "assert_eq r2: expected 0x1, got 0x2")
                        }
                        // xezim initializes static members of a specialization at its first
                        // use, not before the procedures start (6.8).
                        (
                            "xezim",
                            "class::specialization_static_members_initialize_before_procedures",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq early: expected 0x1, got 0x0",
                        ),
                        ("icarus", "packed_structs::packed_struct_parameter_member_constants") => (
                            "compile_error",
                            "compile",
                            "A hierarchical reference (`C.payload') is not allowed in a constant expression.",
                        ),
                        ("icarus", "procedural::disable_block_after_wait_fork") => (
                            "mismatch",
                            "execute",
                            "assert_eq passed: expected 0x0, got 0x1",
                        ),
                        ("icarus", "procedural::disable_prefix_named_block") => {
                            ("compile_error", "compile", "source_0.sv:4: syntax error")
                        }
                        ("verilator", "procedural::disable_module_qualified_suspended_block") => {
                            ("mismatch", "execute", "assert_eq c0: expected 0x1, got 0x0")
                        }
                        ("verilator", "procedural::disable_block_in_concurrent_task") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        ("icarus", "procedural::randsequence_weight_code") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
                        ("verilator", "procedural::randsequence_weight_code") => (
                            "compile_error",
                            "compile",
                            "Unsupported: randsequence production function variable",
                        ),
                        ("icarus", "procedural::randcase_weights") => {
                            ("compile_error", "compile", "source_0.sv:7: syntax error")
                        }
                        ("icarus", "procedural::randcase_in_always_comb") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
                        ("icarus", "procedural::select_fixed_array_results") => {
                            ("compile_error", "compile", "source_0.sv:15: syntax error")
                        }
                        ("xezim", "procedural::select_fixed_array_results") => (
                            "mismatch",
                            "execute",
                            "assert_eq first: expected 0x17, got 0x0",
                        ),
                        (
                            "icarus",
                            "program::nested_program_ports_bind_only_declared_instances",
                        ) => ("compile_error", "compile", "Unknown module type: Check"),
                        (
                            "verilator",
                            "program::nested_program_ports_bind_only_declared_instances",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unsupported: program decls within module decls",
                        ),
                        ("icarus", "program::program_ports_in_an_interface_follow_net_updates") => {
                            (
                                "compile_error",
                                "compile",
                                "Module instantiations are not allowed in interfaces.",
                            )
                        }
                        (
                            "verilator",
                            "program::program_calls_use_the_interface_parameter_bounds"
                            | "program::program_ports_in_an_interface_follow_net_updates",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unsupported: program decls within interface decls",
                        ),
                        ("icarus", "system_functions::coverage_selectors_and_database_names") => {
                            ("compile_error", "compile", "macro SV_COV_TOGGLE undefined")
                        }
                        ("icarus", "system_functions::coverage_without_instrumentation") => {
                            ("compile_error", "compile", "macro SV_COV_CHECK undefined")
                        }
                        (
                            "verilator",
                            "system_functions::coverage_selectors_and_database_names",
                        ) => (
                            "compile_error",
                            "compile",
                            "reserved word not implemented: '$coverage_save'",
                        ),
                        ("verilator", "system_functions::coverage_without_instrumentation") => (
                            "compile_error",
                            "compile",
                            "reserved word not implemented: '$coverage_control'",
                        ),
                        (
                            "verilator",
                            "literals::unsized_decimal_literals_wider_than_32_bits_stay_positive",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq positive_34: expected 0x1, got 0x0",
                        ),
                        (
                            "icarus",
                            "literals::unsized_decimal_literals_wider_than_32_bits_stay_positive",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq bits_34: expected 0x22, got 0x20",
                        ),
                        (
                            "verilator",
                            "timing::monitor_reports_changes_of_expression_arguments",
                        ) => ("mismatch", "execute", "expect_output: expected"),
                        ("icarus", "timing::monitor_reports_changes_of_expression_arguments") => (
                            "runtime_error",
                            "execute",
                            "native testbench exited without reaching $finish",
                        ),
                        (
                            "verilator",
                            "string_format::display_empty_arguments_and_later_formats",
                        ) => ("compile_error", "compile", "syntax error, unexpected ')'"),
                        (
                            "verilator",
                            "net_strengths::two_state_drivers_of_different_strengths",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unable to resolve unequal strength specifier",
                        ),
                        ("icarus", "class::constrained_randomize_selects_of_packed_elements") => (
                            "compile_error",
                            "compile",
                            "Constraint declarations not supported",
                        ),
                        ("icarus", "covergroup::handles_are_null_until_constructed") => {
                            ("compile_error", "compile", "Invalid module item")
                        }
                        ("icarus", "file_core::string_memory_loads_follow_address_order") => (
                            "runtime_error",
                            "execute",
                            "exited without reaching $finish",
                        ),
                        ("verilator", "file_core::string_memory_loads_follow_address_order") => (
                            "compile_error",
                            "compile",
                            "Unsupported or unknown PLI call: '$sreadmemh'",
                        ),
                        ("xezim", "file_core::string_memory_loads_follow_address_order") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        ("icarus", "covergroup::arguments_of_new_and_of_sample") => {
                            ("compile_error", "compile", "Invalid module item")
                        }
                        ("icarus", "covergroup::arrays_of_covergroup_variables") => {
                            ("compile_error", "compile", "Invalid module item")
                        }
                        ("icarus", "covergroup::embedded_covergroup_is_constructed_by_new") => {
                            ("compile_error", "compile", "Invalid class item")
                        }
                        ("icarus", "covergroup::shallow_copy_has_no_embedded_covergroup") => {
                            ("compile_error", "compile", "Invalid class item")
                        }
                        ("verilator", "covergroup::shallow_copy_has_no_embedded_covergroup") => {
                            ("mismatch", "execute", "assert_eq q: expected 0x7, got 0x5")
                        }
                        ("icarus", "covergroup::read_strobe_type_option") => {
                            ("compile_error", "compile", "syntax error")
                        }
                        ("verilator", "covergroup::read_strobe_type_option") => (
                            "compile_error",
                            "compile",
                            "invalid use of non-static data member",
                        ),
                        ("xezim", "covergroup::read_strobe_type_option") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        (
                            "icarus",
                            "file_io::fgets_reports_failure_for_selected_packed_buffers",
                        ) => (
                            "runtime_error",
                            "execute",
                            "exited without reaching $finish",
                        ),
                        ("xezim", "file_io::fgets_reports_failure_for_selected_packed_buffers") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        ("icarus", "file_io::ferror_writes_string_properties_and_elements") => (
                            "runtime_error",
                            "execute",
                            "exited without reaching $finish",
                        ),
                        (
                            "verilator" | "xezim",
                            "file_io::ferror_writes_string_properties_and_elements",
                        ) => ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0"),
                        ("icarus", "file_io::fmonitor_tracks_string_changes") => {
                            ("runtime_error", "execute", "__vpiStringVar::vpi_get")
                        }
                        ("icarus", "covergroup::automatic_bins_of_a_coverpoint") => {
                            ("compile_error", "compile", "Invalid module item")
                        }
                        ("icarus", "covergroup::constructor_arguments_set_the_bins") => {
                            ("compile_error", "compile", "Invalid module item")
                        }
                        ("icarus", "covergroup::coverpoint_guard_skips_the_sample") => {
                            ("compile_error", "compile", "Invalid module item")
                        }
                        ("icarus", "covergroup::embedded_covergroup_reads_its_class") => {
                            ("compile_error", "compile", "Invalid class item")
                        }
                        ("icarus", "covergroup::options_of_a_definition") => {
                            ("compile_error", "compile", "Invalid module item")
                        }
                        ("icarus", "covergroup::sample_arguments_are_the_sampled_values") => {
                            ("compile_error", "compile", "Invalid module item")
                        }
                        ("icarus", "covergroup::value_bins_count_samples") => {
                            ("compile_error", "compile", "Invalid module item")
                        }
                        ("verilator", "covergroup::constructor_arguments_set_the_bins") => (
                            "compile_error",
                            "compile",
                            "Non-constant expression in bin range",
                        ),
                        (
                            "icarus",
                            "covergroup::bin_arrays_have_a_bin_for_each_value_or_share_the_values"
                            | "covergroup::bin_guard_holds_for_the_count"
                            | "covergroup::default_bin_is_no_bin_of_the_coverage"
                            | "covergroup::ignored_values_are_values_of_no_bin"
                            | "covergroup::illegal_values_are_values_of_no_other_bin"
                            | "covergroup::tolerance_ranges_of_a_bin"
                            | "covergroup::wildcard_bins_stand_for_both_values_of_a_bit"
                            | "covergroup::with_expression_keeps_the_values_of_a_bin"
                            | "covergroup::cross_bins_take_the_cross_products_they_select"
                            | "covergroup::cross_guards_hold_for_the_count"
                            | "covergroup::cross_of_variables_has_a_bin_for_each_pair_of_bins"
                            | "covergroup::cross_retain_auto_bins_removes_the_automatic_bins"
                            | "covergroup::cross_select_expressions_combine_binsof_conditions"
                            | "covergroup::ignored_and_illegal_cross_products_are_no_bins"
                            | "covergroup::options_assigned_after_construction_change_the_coverage"
                            | "covergroup::option_members_read_back_what_is_assigned"
                            | "covergroup::type_options_weigh_the_merged_items"
                            | "covergroup::merged_instances_unite_bins_by_name"
                            | "covergroup::coverage_queries_count_bins_by_reference"
                            | "covergroup::coverpoints_and_crosses_report_their_coverage"
                            | "covergroup::stop_and_start_control_collection"
                            | "covergroup::clocking_events_sample_at_each_edge"
                            | "covergroup::clocking_event_forms_sample_their_occurrences"
                            | "covergroup::named_events_sample_their_triggers"
                            | "covergroup::instances_of_a_generate_loop_sample_their_own"
                            | "covergroup::clocked_instances_take_stop_start_and_sample"
                            | "covergroup::clocking_events_of_nba_updated_clocks_sample_before_the_updates"
                            | "covergroup::procedural_constructions_sample_at_their_clocking_events"
                            | "covergroup::constructed_instances_take_stop_start_and_sample"
                            | "covergroup::constructed_instances_of_a_divided_clock_sample_before_the_updates"
                            | "covergroup::reference_arguments_track_their_actuals"
                            | "covergroup::reference_arguments_are_read_at_each_sample"
                            | "covergroup::transition_bins_of_the_example_of_19_5_2"
                            | "covergroup::overlapping_transitions_of_the_example_of_19_5_2"
                            | "covergroup::repetitions_of_transitions"
                            | "covergroup::transition_arrays_and_ignored_transitions"
                            | "covergroup::transition_operands_of_arguments"
                            | "covergroup::bus_transitions_through_a_reference"
                            | "covergroup::interface_covergroups_sample_their_instance"
                            | "covergroup::interface_covergroups_sample_at_their_clocking_events"
                            | "covergroup::interface_covergroups_bound_into_each_instance"
                            | "covergroup::covergroups_at_clocking_block_events",
                        ) => ("compile_error", "compile", "Invalid module item"),
                        (
                            "verilator",
                            "covergroup::repetitions_of_transitions"
                            | "covergroup::transition_arrays_and_ignored_transitions"
                            | "covergroup::transition_operands_of_arguments",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unsupported: '[*]' in cover transition",
                        ),
                        (
                            "verilator",
                            "covergroup::overlapping_transitions_of_the_example_of_19_5_2",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unsupported: '[->' in cover transition",
                        ),
                        ("verilator", "covergroup::transition_bins_of_the_example_of_19_5_2") => (
                            "mismatch",
                            "execute",
                            // "4 11 1 11 0 11" expected, "0 0" for each
                            // instance displayed.
                            "expect_output: expected [52, 32, 49, 49, 32, 49, 32, 49, 49, 32, 48, 32, 49, 49, 10], got [48, 32, 48, 32, 48, 32, 48, 32, 48, 32, 48, 10]",
                        ),
                        ("verilator", "covergroup::bus_transitions_through_a_reference") => (
                            "mismatch",
                            "execute",
                            // "2 120" expected, "0 0" displayed.
                            "expect_output: expected [50, 32, 49, 50, 48, 10], got [48, 32, 48, 10]",
                        ),
                        (
                            "icarus",
                            "covergroup::embedded_covergroups_sample_at_events_of_their_class"
                            | "covergroup::embedded_covergroup_samples_through_a_virtual_interface"
                            | "covergroup::constructions_of_declaration_initializers_sample",
                        ) => ("compile_error", "compile", "Invalid class item"),
                        ("icarus", "covergroup::wide_container_bin_sets") => {
                            ("compile_error", "compile", "Invalid module item.")
                        }
                        ("verilator", "covergroup::wide_container_bin_sets") => (
                            "compile_error",
                            "compile",
                            "syntax error, unexpected '(', expecting with-then-(",
                        ),
                        ("icarus", "covergroup::set_expression_is_the_values_of_a_bin") => (
                            "compile_error",
                            "compile",
                            "unpacked array parameters are not supported yet",
                        ),
                        (
                            "verilator",
                            "covergroup::bin_arrays_have_a_bin_for_each_value_or_share_the_values",
                        ) => (
                            "mismatch",
                            "execute",
                            // "values 7.14" expected, "values 9.59" displayed.
                            "expect_output: expected [118, 97, 108, 117, 101, 115, 32, 55, 46, 49, 52, 10,",
                        ),
                        ("verilator", "covergroup::set_expression_is_the_values_of_a_bin") => (
                            "compile_error",
                            "compile",
                            "syntax error, unexpected ';', expecting with-then-(",
                        ),
                        ("verilator", "covergroup::tolerance_ranges_of_a_bin") => {
                            ("compile_error", "compile", "Unsupported: +/- range")
                        }
                        (
                            "verilator",
                            "covergroup::cross_of_variables_has_a_bin_for_each_pair_of_bins",
                        ) => (
                            "mismatch",
                            "execute",
                            // "8.59" expected, "0.00" displayed.
                            "expect_output: expected [56, 46, 53, 57, 10], got [48, 46, 48, 48, 10]",
                        ),
                        (
                            "verilator",
                            "covergroup::ignored_and_illegal_cross_products_are_no_bins",
                        ) => (
                            "mismatch",
                            "execute",
                            // "6.42" and "38.89" expected, "0.00" twice displayed.
                            "expect_output: expected [54, 46, 52, 50, 10, 51, 56, 46, 56, 57, 10], got [48,",
                        ),
                        (
                            "verilator",
                            "covergroup::cross_retain_auto_bins_removes_the_automatic_bins",
                        ) => (
                            "mismatch",
                            "execute",
                            // "91.67" expected, "76.67" displayed.
                            "expect_output: expected [57, 49, 46, 54, 55, 10], got [55, 54, 46, 54, 55, 10]",
                        ),
                        (
                            "verilator",
                            "covergroup::cross_select_expressions_combine_binsof_conditions",
                        ) => (
                            "mismatch",
                            "execute",
                            // "75.76" expected, "72.55" displayed.
                            "expect_output: expected [55, 53, 46, 55, 54, 10], got [55, 50, 46, 53, 53, 10]",
                        ),
                        (
                            "verilator",
                            "covergroup::options_assigned_after_construction_change_the_coverage",
                        ) => (
                            "compile_error",
                            "compile",
                            "Unsupported: 'option' of coverpoint or cross 'ca'",
                        ),
                        ("verilator", "covergroup::option_members_read_back_what_is_assigned") => (
                            "compile_error",
                            "compile",
                            "Unsupported: 'option' of coverpoint or cross 'ca'",
                        ),
                        ("verilator", "covergroup::type_options_weigh_the_merged_items") => (
                            "compile_error",
                            "compile",
                            "Package/class for ':: reference' not found: 'a'",
                        ),
                        ("verilator", "covergroup::merged_instances_unite_bins_by_name") => (
                            "compile_error",
                            "compile",
                            "Non-constant expression in array bins range",
                        ),
                        ("verilator", "covergroup::coverage_queries_count_bins_by_reference") => (
                            "compile_error",
                            "compile",
                            "Package/class for ':: reference' not found: 'x'",
                        ),
                        (
                            "verilator",
                            "covergroup::coverpoints_and_crosses_report_their_coverage",
                        ) => (
                            "compile_error",
                            "compile",
                            "Package/class for ':: reference' not found: 'pb'",
                        ),
                        ("verilator", "covergroup::stop_and_start_control_collection") => (
                            "compile_error",
                            "compile",
                            "Unsupported: 'stop' of coverpoint or cross 'cb'",
                        ),
                        ("verilator", "covergroup::clocking_events_sample_at_each_edge") => (
                            "compile_error",
                            "compile",
                            "Unsupported: arguments of 'get_inst_coverage' of coverpoint or cross 'early'",
                        ),
                        (
                            "verilator",
                            "covergroup::clocking_event_forms_sample_their_occurrences",
                        ) => (
                            "mismatch",
                            "execute",
                            // "8 8" ... "2 8" expected, "0 0" displayed five times.
                            "expect_output: expected [56, 32, 56, 10, 56, 32, 56, 10, 56, 32, 56, 10, 52, 32, 56, 10, 50, 32, 56, 10, 50, 53, 46, 48, 48, 10], got [48, 32, 48, 10, 48, 32, 48, 10, 48, 32, 48, 10, 48, 32, 48, 10, 48, 32, 48, 10, 50, 53, 46, 48, 48, 10]",
                        ),
                        ("verilator", "covergroup::named_events_sample_their_triggers") => (
                            "mismatch",
                            "execute",
                            // "2 4" and "3 4" expected, "0 0" displayed twice.
                            "expect_output: expected [50, 32, 52, 10, 51, 32, 52, 10], got [48, 32, 48, 10, 48, 32, 48, 10]",
                        ),
                        (
                            "verilator",
                            "covergroup::instances_of_a_generate_loop_sample_their_own",
                        ) => (
                            "compile_error",
                            "compile",
                            "Non-constant expression in bin range; values must be constants",
                        ),
                        (
                            "verilator",
                            "covergroup::clocked_instances_take_stop_start_and_sample",
                        ) => (
                            "mismatch",
                            "execute",
                            // "3 8" and "37.50" expected, "0 0" and "50.00" displayed.
                            "expect_output: expected [51, 32, 56, 10, 51, 55, 46, 53, 48, 10], got [48, 32, 48, 10, 53, 48, 46, 48, 48, 10]",
                        ),
                        (
                            "verilator",
                            "covergroup::constructed_instances_take_stop_start_and_sample",
                        ) => (
                            "mismatch",
                            "execute",
                            // "3 8" and "37.50" expected, "0 0" and "50.00" displayed.
                            "expect_output: expected [51, 32, 56, 10, 51, 55, 46, 53, 48, 10], got [48, 32, 48, 10, 53, 48, 46, 48, 48, 10]",
                        ),
                        (
                            "verilator",
                            "covergroup::constructed_instances_of_a_divided_clock_sample_before_the_updates",
                        ) => (
                            "mismatch",
                            "execute",
                            // "3" six times and "37.50" expected, "0" six times
                            // and the expected 37.50 displayed.
                            "expect_output: expected [51, 32, 51, 32, 51, 32, 51, 32, 51, 32, 51, 32, 51, 55, 46, 53, 48, 10], got [48, 32, 48, 32, 48, 32, 48, 32, 48, 32, 48, 32, 51, 55, 46, 53, 48, 10]",
                        ),
                        (
                            "verilator",
                            "covergroup::interface_covergroups_sample_their_instance",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:18:53: Member 'X' not found in covergroup 'cg_t'",
                        ),
                        (
                            "verilator",
                            "covergroup::interface_covergroups_sample_at_their_clocking_events",
                        ) => (
                            "runtime_error",
                            "execute",
                            // "Null pointer dereferenced" at `cg c;`: it
                            // samples the variable of the instance a procedure
                            // constructs at 12 before it holds one, where 19.4
                            // samples nothing through `null`.
                            "native testbench failed: exit status: 1",
                        ),
                        ("verilator", "covergroup::reference_arguments_track_their_actuals") => (
                            "mismatch",
                            "execute",
                            // "7 32", "6 32" and "18.75 12.50" expected, "0 0"
                            // twice and the expected 18.75 12.50 displayed.
                            "expect_output: expected [55, 32, 51, 50, 10, 54, 32, 51, 50, 10, 49, 56, 46, 55, 53, 32, 49, 50, 46, 53, 48, 10], got [48, 32, 48, 10, 48, 32, 48, 10, 49, 56, 46, 55, 53, 32, 49, 50, 46, 53, 48, 10]",
                        ),
                        (
                            "verilator",
                            "covergroup::reference_arguments_are_read_at_each_sample",
                        ) => (
                            "mismatch",
                            "execute",
                            // "6 24", "4 24" and "37.50 12.50" expected, "0 0"
                            // twice and the expected 37.50 12.50 displayed.
                            "expect_output: expected [54, 32, 50, 52, 10, 52, 32, 50, 52, 10, 51, 55, 46, 53, 48, 32, 49, 50, 46, 53, 48, 10], got [48, 32, 48, 10, 48, 32, 48, 10, 51, 55, 46, 53, 48, 32, 49, 50, 46, 53, 48, 10]",
                        ),
                        (
                            "verilator",
                            "covergroup::embedded_covergroup_samples_through_a_virtual_interface",
                        ) => (
                            "mismatch",
                            "execute",
                            // "3 16" expected, "0 0" displayed.
                            "expect_output: expected [51, 32, 49, 54, 10], got [48, 32, 48, 10]",
                        ),
                        (
                            "verilator",
                            "covergroup::procedural_constructions_sample_at_their_clocking_events",
                        ) => (
                            // "Null pointer dereferenced" at the covergroup
                            // declaration when the instances are sampled.
                            "runtime_error",
                            "execute",
                            "native testbench failed: exit status: 1",
                        ),
                        (
                            "verilator",
                            "covergroup::embedded_covergroups_sample_at_events_of_their_class",
                        ) => (
                            "compile_error",
                            "compile",
                            "cannot convert ‘Vdut___024root*’ to ‘Vdut_Top__03a__03aC*’",
                        ),
                        (
                            "verilator",
                            "covergroup::constructions_of_declaration_initializers_sample",
                        ) => (
                            "compile_error",
                            "compile",
                            "syntax error, unexpected new, expecting IDENTIFIER-for-type",
                        ),
                        ("icarus", "unions::unpacked_aggregate_members") => {
                            ("compile_error", "compile", "Unpacked structs not supported")
                        }
                        ("icarus", "unions::unpacked_class_properties") => {
                            ("compile_error", "compile", "Unpacked structs not supported")
                        }
                        ("icarus", "unions::unpacked_floating_members") => {
                            ("compile_error", "compile", "Unpacked structs not supported")
                        }
                        ("icarus", "unions::unpacked_member_initializers") => {
                            ("compile_error", "compile", "Unpacked structs not supported")
                        }
                        ("icarus", "unions::unpacked_module_ports") => {
                            ("compile_error", "compile", "Unpacked structs not supported")
                        }
                        ("verilator", "unions::unpacked_aggregate_members") => {
                            ("compile_error", "compile", "no match for ‘operator&’")
                        }
                        ("verilator", "unions::unpacked_module_ports") => {
                            ("compile_error", "compile", "no match for ‘operator[]’")
                        }
                        ("icarus", "unions::unpacked_stream_members") => {
                            ("compile_error", "compile", "Unpacked structs not supported")
                        }
                        ("verilator", "unions::unpacked_stream_members") => (
                            "compile_error",
                            "compile",
                            "Unsupported: with[] stream expression",
                        ),
                        ("icarus", "unions::unpacked_overlay") => {
                            ("compile_error", "compile", "Unpacked structs not supported")
                        }
                        ("icarus", "unions::unpacked_four_state") => {
                            ("compile_error", "compile", "Unpacked structs not supported")
                        }
                        ("icarus", "unions::unpacked_four_state_equality") => {
                            ("compile_error", "compile", "Unpacked structs not supported")
                        }
                        ("icarus", "unions::unpacked_whole_values") => {
                            ("compile_error", "compile", "Unpacked structs not supported")
                        }
                        ("verilator", "unions::unpacked_whole_values") => {
                            ("compile_error", "compile", "no match for ‘operator[]’")
                        }
                        ("verilator", "unions::unpacked_overlay") => (
                            "mismatch",
                            "execute",
                            "assert_eq wide: expected 0x85, got 0x5",
                        ),
                        ("icarus", "class::enumeration_constants_of_classes") => {
                            ("compile_error", "compile", "source_0.sv:12: syntax error")
                        }
                        ("icarus", "class::foreign_generic_constructor_lexical_scope") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
                        (
                            "icarus",
                            "class::foreign_generic_declaration_scope_and_equivalent_defaults",
                        ) => ("compile_error", "compile", "source_0.sv:5: syntax error"),
                        (
                            "icarus",
                            "class::foreign_generic_in_a_module_with_interface_instances",
                        ) => ("compile_error", "compile", "source_0.sv:3: syntax error"),
                        ("icarus", "class::foreign_generic_inherited_constants") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("icarus", "class::foreign_generic_multiple_user_classes") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("icarus", "class::foreign_generic_nominal_and_nested_types") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("icarus", "class::foreign_generic_package_type_static_storage") => {
                            ("compile_error", "compile", "source_0.sv:10: syntax error")
                        }
                        ("icarus", "class::foreign_generic_template_of_the_named_package") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("icarus", "class::foreign_generic_static_handle_identity") => {
                            ("compile_error", "compile", "source_0.sv:11: syntax error")
                        }
                        ("icarus", "class::foreign_generic_static_state_across_modules") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("icarus", "class::foreign_generic_unit_type_constructor") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("icarus", "types::chandles_hold_null_and_copies") => {
                            ("compile_error", "compile", "Invalid class item")
                        }
                        ("icarus", "containers::wildcard_wide_keys") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("icarus", "containers::wildcard_wide_unknown_key") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("verilator", "containers::wildcard_wide_keys") => (
                            "compile_error",
                            "compile",
                            "Under node VARREF 'a' has no expected width",
                        ),
                        ("icarus", "system_functions::fixed_string_array_missing_dimensions") => (
                            "runtime_error",
                            "execute",
                            "native testbench exited without reaching $finish",
                        ),
                        (
                            "icarus",
                            "system_functions::queue_element_queries_and_copy_out_relative_to_last",
                        ) => ("compile_error", "compile", "syntax error"),
                        (
                            "xezim",
                            "system_functions::queue_element_queries_and_copy_out_relative_to_last",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq good: expected 0xf, got 0xe",
                        ),
                        ("icarus", "system_functions::fixed_string_array_query_dimensions") => (
                            "compile_error",
                            "compile",
                            "Type names are not valid expressions here.",
                        ),
                        ("verilator", "system_functions::fixed_string_array_query_dimensions") => (
                            "mismatch",
                            "execute",
                            "assert_eq string_ok: expected 0x1, got 0x0",
                        ),
                        ("icarus", "event_nba::wide_real_counts_in_repeated_event_controls") => (
                            "compile_error",
                            "compile",
                            "->> with repeat event control is not currently supported",
                        ),
                        ("verilator", "event_nba::wide_real_counts_in_repeated_event_controls") => {
                            (
                                "compile_error",
                                "compile",
                                "Unsupported: repeat event control",
                            )
                        }
                        _ => panic!("unreviewed failure: {tool} {name}: {status}"),
                    };
                    assert_eq!(status, expected_status, "{name}");
                    assert_eq!(row["phase"], phase, "{name}");
                    assert!(
                        row["detail"].as_str().unwrap().contains(diagnostic),
                        "{name}"
                    );
                    let expected = match (tool, name) {
                        (
                            "icarus" | "verilator",
                            "unions::rejects_packed_union_as_pattern_target",
                        ) => celox_test_suite::Expectation::CompilationError,
                        _ => celox_test_suite::Expectation::Simulation,
                    };
                    assert_eq!(case.expectation, expected, "{name}");
                    assert!(row.get("known_issue").is_none(), "{name}");
                    assert!(celox_test_suite::sv::verification::known_issue(tool, name).is_none());
                }
                _ => panic!("{tool} {name}: {status}"),
            }
        }
    }
}

/// Verilator 5.052 shifted a 63-bit operand arithmetically by 64 to 0
/// (`verification/repros/partial_word_arithmetic_shift.json`); 5.054 gives
/// the sign fill, so the case passes, with no reviewed exclusion.
#[test]
fn partial_word_sar_matrix_passes_on_verilator() {
    let report: serde_json::Value = celox_test_suite::verification::read_report(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("verification/verilator.json"),
    )
    .unwrap();
    assert!(
        report["version"]
            .as_str()
            .unwrap()
            .starts_with("Verilator 5.054")
    );
    let name = "partial_word_shift::two_state_matrix";
    let row = report["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == name)
        .expect("a result of the SAR matrix");
    assert_eq!(row["status"], "passed");
    assert!(celox_test_suite::veryl::verification::known_issue("verilator", name).is_none());
}

/// xezim retains its failures as executed evidence instead of exclusions.
/// Each one is reviewed against IEEE 1800-2023, and a xezim defect names the
/// reported bug it reproduces.
#[test]
fn xezim_retained_failures_match_their_review() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let review: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("verification/xezim-review.json")).unwrap(),
    )
    .unwrap();
    let bugs = review["bugs"].as_object().unwrap();
    for bug in bugs.values() {
        assert!(!bug["title"].as_str().unwrap().is_empty());
        assert!(
            bug["standard"]
                .as_str()
                .unwrap()
                .starts_with("IEEE 1800-2023 ")
        );
    }
    let mut cited = BTreeSet::new();
    for (suite, file) in [
        ("veryl", "verification/xezim.json"),
        ("sv", "verification/sv/xezim.json"),
    ] {
        let report = celox_test_suite::verification::read_report(&root.join(file)).unwrap();
        let failures: BTreeMap<_, _> = report["cases"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| {
                !matches!(
                    row["status"].as_str(),
                    // The statuses check-external-suite-report.mjs counts as
                    // successes.
                    Some("passed" | "rejected" | "unsupported" | "ignored")
                )
            })
            .map(|row| {
                (
                    row["name"].as_str().unwrap(),
                    row["status"].as_str().unwrap(),
                )
            })
            .collect();
        let mut reviewed = BTreeMap::new();
        for case in review["cases"].as_array().unwrap() {
            if case["suite"] != suite {
                continue;
            }
            let name = case["name"].as_str().unwrap();
            assert!(!case["note"].as_str().unwrap().is_empty(), "{name}");
            let classification = case["classification"].as_str().unwrap();
            assert!(
                matches!(
                    classification,
                    "xezim_bug"
                        | "optional_annex_d_task"
                        | "suite_issue"
                        | "lrm_ambiguous"
                        | "lrm_permitted_race"
                        | "adapter_two_state_init"
                        | "adapter_two_state_semantics"
                ),
                "{name}: {classification}"
            );
            let bug = case.get("bug").and_then(|bug| bug.as_str());
            assert_eq!(classification == "xezim_bug", bug.is_some(), "{name}");
            if let Some(bug) = bug {
                assert!(bugs.contains_key(bug), "{name}: unknown bug {bug}");
                cited.insert(bug);
            }
            let status = case["status"].as_str().unwrap();
            assert!(reviewed.insert(name, status).is_none(), "duplicate {name}");
        }
        assert_eq!(
            failures, reviewed,
            "{suite}: unreviewed or stale xezim results"
        );
    }
    assert_eq!(cited.len(), bugs.len(), "every listed bug has a case");
}
