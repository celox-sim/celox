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
                    if tool == "verilator"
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
                // Verilator 5.054 stops on these with an internal error and
                // with a range of a wrong width, not with the rule they test.
                "compile_error"
                    if tool == "verilator"
                        && matches!(
                            name,
                            "types::ranged_enum_reject_unknown_bound"
                                | "types::ranged_enum_reject_zero_count"
                        ) =>
                {
                    assert_eq!(row["phase"], "compile", "{name}");
                    assert!(
                        row["detail"].as_str().unwrap().contains(
                            if name == "types::ranged_enum_reject_zero_count" {
                                "Width of bit range is huge"
                            } else {
                                "with 4-state 2'b1x"
                            }
                        ),
                        "{name}"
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
                        // xezim rejects these as required, with a diagnostic
                        // that names no source location.
                        "compile_error"
                            if let Some(diagnostic) = match name {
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
                "compile_error" | "mismatch" | "runtime_error" => {
                    let (expected_status, phase, diagnostic) = match (tool, name) {
                        ("icarus", "containers::inner_dimension_out_of_range") => (
                            "compile_error",
                            "compile",
                            "Unpacked structs not supported.",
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
                            "assert_eq checks: expected 0x1f, got 0xf",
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
                                "%Error: Verilator internal fault, sorry. Suggest trying --debug --gdbbt",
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
                            | "tagged_unions::nested_and_void_constructors",
                        ) => ("compile_error", "compile", "Unsupported: tagged union"),
                        (
                            "icarus",
                            "tagged_unions::casts_ports_and_registers"
                            | "tagged_unions::conditional_struct_payload"
                            | "tagged_unions::constructors_and_checked_members"
                            | "tagged_unions::writable_system_arguments"
                            | "tagged_unions::writable_task_arguments"
                            | "tagged_unions::default_arguments"
                            | "tagged_unions::factory_and_union_arguments"
                            | "tagged_unions::nested_and_void_constructors"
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
                            "mailboxes::get_and_bounded_put_block"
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
                        ("icarus", "events::events_of_class_objects") => {
                            ("compile_error", "compile", "Invalid class item")
                        }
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
                        ("icarus", "class::container_type_aliases_of_classes") => (
                            "compile_error",
                            "compile",
                            "Overriding the default variable lifetime is not yet supported",
                        ),
                        ("icarus", "class::members_of_call_results") => {
                            ("compile_error", "compile", "source_0.sv:17: syntax error")
                        }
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
                            "types::unpacked_array_assignments_through_selects_and_calls",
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
                        ("icarus", "array_locators::array_locator_unique_class_handles") => {
                            ("compile_error", "compile", "source_0.sv:18: syntax error")
                        }
                        ("icarus", "class::methods_called_without_parentheses") => {
                            ("compile_error", "compile", "source_0.sv:27: syntax error")
                        }
                        ("icarus", "types::local_typedefs") => (
                            "compile_error",
                            "compile",
                            "Unable to bind wire/reg/memory `HIGH'",
                        ),
                        ("icarus", "class::prototype_formals_inherit_types") => {
                            ("compile_error", "compile", "source_0.sv:7: syntax error")
                        }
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
                        ("icarus", "operators::unbounded_inside_ranges") => {
                            ("compile_error", "compile", "source_0.sv:2: syntax error")
                        }
                        ("verilator", "operators::unbounded_inside_ranges") => (
                            "compile_error",
                            "compile",
                            "Unknown node type reached emitter: UNBOUNDED",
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
                            "source_0.sv:20:20: Implicit conversion to enum 'enum Top.Colors' from 'int' (IEEE 1800-202",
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
                            "source_0.sv:26:28: Unsupported: $cast to 'enum Top.Bit' from 'class Item'",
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
                            "source_0.sv:8:37: Implicit conversion to enum 'enum Top.Wide' from 'logic[7:0]' (IEEE 1800",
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
                            "source_0.sv:6:16: Value too wide for 64-bits expected in this context 128'h800000000000000",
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
                        ("icarus", "scan::sscanf_unformatted_four_state_vectors") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0xX")
                        }
                        ("xezim", "scan::sscanf_unformatted_two_state_words") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        ("xezim", "scan::sscanf_unformatted_four_state_vectors") => {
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
                        ("xezim", "scan::sscanf_unpacked_byte_sequences") => (
                            "mismatch",
                            "execute",
                            "assert_eq fixed_ok: expected 0x1, got 0x0",
                        ),
                        ("icarus", "scan::sscanf_class_property_outputs") => {
                            ("compile_error", "compile", "is not an input port")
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
                        ("icarus", "types::type_operator") => {
                            ("compile_error", "compile", "syntax error")
                        }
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
                            "source_0.sv:41:15: Neither 'int$[$]' or 'int$[]' is castable to the other one",
                        ),
                        (
                            "verilator",
                            "containers::fixed_size_arrays_take_wide_dynamic_array_elements",
                        ) => (
                            "compile_error",
                            "compile",
                            "Assignment between 2-state and 4-state types requires equivalent element types",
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
                            "%Error: Verilator internal fault, sorry. Suggest trying --debug --gdbbt",
                        ),
                        (
                            "xezim",
                            "containers::fixed_size_arrays_take_dynamic_arrays_of_any_element_type",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq structs: expected 0x1, got 0x0",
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
                        ("icarus", "procedural::randcase_weights") => {
                            ("compile_error", "compile", "source_0.sv:7: syntax error")
                        }
                        ("icarus", "procedural::randcase_in_always_comb") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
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
                        ("verilator", "covergroup::read_strobe_type_option") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        ("xezim", "covergroup::read_strobe_type_option") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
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
                            "covergroup::constructions_of_declaration_initializers_sample",
                        ) => (
                            "compile_error",
                            "compile",
                            "syntax error, unexpected new, expecting IDENTIFIER-for-type",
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
                        ("icarus", "binds::interface_into_interface") => {
                            ("compile_error", "compile", "source_0.sv:14: syntax error")
                        }
                        ("icarus", "binds::module_into_every_instance") => {
                            ("compile_error", "compile", "source_0.sv:14: syntax error")
                        }
                        ("icarus", "binds::parameters_from_the_target_scope") => {
                            ("compile_error", "compile", "source_0.sv:12: syntax error")
                        }
                        (
                            "icarus",
                            "class::base_handles_randomize_objects_of_classes_other_packages_derive",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:5: sorry: Constraint declarations not supported.",
                        ),
                        (
                            "icarus",
                            "class::casts_of_specializations_reached_from_other_packages",
                        ) => ("compile_error", "compile", "source_0.sv:7: syntax error"),
                        ("icarus", "class::constrained_randomize_constant_elements") => {
                            ("compile_error", "compile", "source_0.sv:10: syntax error")
                        }
                        ("icarus", "class::constrained_randomize_selects") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:14: sorry: Constraint declarations not supported.",
                        ),
                        ("icarus", "class::constrained_randomize_solve_before") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:7: sorry: \"inside\" expressions not supported yet.",
                        ),
                        ("icarus", "class::constraint_bit_vector_functions") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:9: sorry: Constraint declarations not supported.",
                        ),
                        ("icarus", "class::constraint_function_phases") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:6: sorry: Constraint declarations not supported.",
                        ),
                        ("icarus", "class::constraint_function_pick_sequence") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:11: sorry: Constraint declarations not supported.",
                        ),
                        ("icarus", "class::constraint_function_random_guard") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:12: sorry: Constraint declarations not supported.",
                        ),
                        ("icarus", "class::constraint_functions") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:12: sorry: Constraint declarations not supported.",
                        ),
                        ("icarus", "class::constraint_handle_guards") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:9: sorry: Constraint declarations not supported.",
                        ),
                        ("icarus", "class::constraint_inside_array_sets") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:15: sorry: \"inside\" expressions not supported yet.",
                        ),
                        ("icarus", "class::constraint_member_path_selects") => {
                            ("compile_error", "compile", "source_0.sv:28: syntax error")
                        }
                        ("icarus", "class::constraint_powers_and_element_positions") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:16: sorry: Constraint declarations not supported.",
                        ),
                        ("icarus", "class::constraint_solve_before_state_positions") => {
                            ("compile_error", "compile", "source_0.sv:8: syntax error")
                        }
                        ("icarus", "class::external_constraints") => {
                            ("compile_error", "compile", "source_0.sv:4: syntax error")
                        }
                        ("icarus", "class::external_constraints_in_packages") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:5: sorry: Constraint prototypes not supported.",
                        ),
                        (
                            "icarus",
                            "class::foreign_specializations_call_package_constant_functions",
                        ) => ("compile_error", "compile", "source_0.sv:6: syntax error"),
                        (
                            "icarus",
                            "class::foreign_specializations_extend_specializations_of_later_packages",
                        ) => ("compile_error", "compile", "source_0.sv:6: syntax error"),
                        (
                            "icarus",
                            "class::foreign_specializations_use_package_parameters_and_typedefs",
                        ) => ("compile_error", "compile", "source_0.sv:5: syntax error"),
                        (
                            "icarus",
                            "class::foreign_specializations_use_what_their_package_imports",
                        ) => ("compile_error", "compile", "source_0.sv:11: syntax error"),
                        ("icarus", "class::inline_constraint_caller_elements") => {
                            ("compile_error", "compile", "source_0.sv:17: syntax error")
                        }
                        ("icarus", "class::inline_constraint_caller_expressions") => {
                            ("compile_error", "compile", "source_0.sv:20: syntax error")
                        }
                        (
                            "icarus",
                            "class::inline_constraint_caller_expressions_after_pre_randomize",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:24: warning: Static variable initialization requires explicit lifetime in this",
                        ),
                        ("icarus", "class::inline_constraint_caller_inputs_follow_guards") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:12: warning: Static variable initialization requires explicit lifetime in this",
                        ),
                        ("icarus", "class::inline_constraint_caller_names") => {
                            ("compile_error", "compile", "source_0.sv:17: syntax error")
                        }
                        ("icarus", "class::inline_constraint_four_state_inputs") => {
                            ("compile_error", "compile", "source_0.sv:9: syntax error")
                        }
                        ("icarus", "class::inline_constraint_guards_count_caller_bits") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:12: warning: Static variable initialization requires explicit lifetime in this",
                        ),
                        ("icarus", "class::object_random_state") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:9: warning: Static variable initialization requires explicit lifetime in this ",
                        ),
                        ("icarus", "class::out_of_block_methods_declare_no_package_items") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3: sorry: External constructors are not yet supported.",
                        ),
                        ("icarus", "class::package_class_specializations_across_packages") => {
                            ("compile_error", "compile", "source_0.sv:4: syntax error")
                        }
                        (
                            "icarus",
                            "class::package_classes_name_the_specializations_they_wait_for",
                        ) => ("compile_error", "compile", "source_0.sv:3: syntax error"),
                        (
                            "icarus",
                            "class::package_classes_named_like_randomization_methods_randomize_derived_classes",
                        ) => ("compile_error", "compile", "source_0.sv:3: syntax error"),
                        (
                            "icarus",
                            "class::package_code_randomizes_objects_of_classes_other_packages_derive",
                        ) => ("compile_error", "compile", "source_0.sv:6: syntax error"),
                        (
                            "icarus",
                            "class::package_random_handles_call_the_hooks_of_classes_later_packages_derive",
                        ) => ("compile_error", "compile", "source_0.sv:3: syntax error"),
                        (
                            "icarus",
                            "class::package_specializations_extending_a_class_of_their_scope",
                        ) => ("compile_error", "compile", "source_0.sv:7: syntax error"),
                        (
                            "icarus",
                            "class::package_specializations_extending_a_class_that_hides_a_qualified_name",
                        ) => ("compile_error", "compile", "source_0.sv:7: syntax error"),
                        (
                            "icarus",
                            "class::package_specializations_extending_their_type_parameter_inherit_its_parameters",
                        ) => ("compile_error", "compile", "source_0.sv:3: syntax error"),
                        (
                            "icarus",
                            "class::package_states_reach_specializations_for_other_packages",
                        ) => ("compile_error", "compile", "source_0.sv:4: syntax error"),
                        (
                            "icarus",
                            "class::package_typedefs_specialize_classes_with_package_constants",
                        ) => ("compile_error", "compile", "source_0.sv:8: syntax error"),
                        ("icarus", "class::randomize_four_state_properties") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:8: sorry: \"inside\" expressions not supported yet.",
                        ),
                        ("icarus", "class::randomize_four_state_properties_two_state") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:7: sorry: Constraint declarations not supported.",
                        ),
                        ("icarus", "class::scope_randomize_caller_names") => {
                            ("compile_error", "compile", "source_0.sv:14: syntax error")
                        }
                        ("icarus", "class::scope_randomize_check_only_and_result") => {
                            ("compile_error", "compile", "source_0.sv:6: syntax error")
                        }
                        ("icarus", "class::scope_randomize_class_properties") => {
                            ("compile_error", "compile", "source_0.sv:10: syntax error")
                        }
                        ("icarus", "class::scope_randomize_process_rng") => {
                            ("compile_error", "compile", "source_0.sv:4: syntax error")
                        }
                        ("icarus", "class::scope_randomize_with") => {
                            ("compile_error", "compile", "source_0.sv:6: syntax error")
                        }
                        ("icarus", "class::soft_constraint_classes_and_guarded_disables") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
                        ("icarus", "class::soft_constraints") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
                        ("icarus", "class::soft_constraints_disabled_through_rand_handles") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
                        ("icarus", "class::soft_distributions") => {
                            ("compile_error", "compile", "source_0.sv:6: syntax error")
                        }
                        ("icarus", "class::static_constraint_blocks") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:5: sorry: Constraint declarations not supported.",
                        ),
                        ("icarus", "clocking::drives_before_an_event_mature_in_their_order") => {
                            ("compile_error", "compile", "source_0.sv:8: syntax error")
                        }
                        (
                            "icarus",
                            "clocking::drives_through_virtual_interfaces_mature_at_the_event",
                        ) => ("compile_error", "compile", "source_0.sv:3: syntax error"),
                        (
                            "icarus",
                            "clocking::interface_clocking_blocks_through_virtual_interfaces",
                        ) => ("compile_error", "compile", "source_0.sv:3: syntax error"),
                        ("icarus", "clocking::synchronous_drives_of_recursive_functions") => {
                            ("compile_error", "compile", "source_0.sv:7: syntax error")
                        }
                        (
                            "icarus",
                            "concurrent_assertions::assertion_actions_call_functions_that_may_fork",
                        ) => ("compile_error", "compile", "source_0.sv:14: syntax error"),
                        (
                            "icarus",
                            "concurrent_assertions::assertions_of_nested_interface_instances",
                        ) => ("compile_error", "compile", "source_0.sv:4: syntax error"),
                        (
                            "icarus",
                            "concurrent_assertions::labeled_assertion_actions_name_the_label",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:9: sorry: concurrent_assertion_item not supported. Try -gno-assertions or -gsu",
                        ),
                        ("icarus", "concurrent_assertions::named_until_property") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("icarus", "concurrent_assertions::strong_until_pending_at_finish") => {
                            ("compile_error", "compile", "source_0.sv:9: syntax error")
                        }
                        ("icarus", "concurrent_assertions::until_properties") => {
                            ("compile_error", "compile", "source_0.sv:11: syntax error")
                        }
                        ("icarus", "containers::array_reduction_associative") => {
                            ("compile_error", "compile", "source_0.sv:7: syntax error")
                        }
                        ("icarus", "containers::array_reduction_dynamic_queue") => {
                            ("compile_error", "compile", "source_0.sv:8: syntax error")
                        }
                        ("icarus", "containers::array_reduction_empty_identities") => {
                            ("compile_error", "compile", "source_0.sv:8: syntax error")
                        }
                        ("icarus", "containers::array_reduction_fixed") => {
                            ("compile_error", "compile", "source_0.sv:10: syntax error")
                        }
                        ("icarus", "containers::array_reduction_four_state") => {
                            ("compile_error", "compile", "source_0.sv:8: syntax error")
                        }
                        ("icarus", "containers::array_reduction_type_queries") => {
                            ("compile_error", "compile", "source_0.sv:8: syntax error")
                        }
                        ("icarus", "containers::associative_integer_keys") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3: error: Type names are not valid expressions here.",
                        ),
                        ("icarus", "containers::associative_string_keys") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3: error: Type names are not valid expressions here.",
                        ),
                        ("icarus", "containers::bounded_queue_and_equality") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:5: Warning: Array pattern assignment has more elements (4) than bounded queue ",
                        ),
                        ("icarus", "containers::class_container_copy_and_gc") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:4: sorry: Queues inside classes are not yet supported.",
                        ),
                        ("icarus", "containers::class_container_four_state") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3: error: Type names are not valid expressions here.",
                        ),
                        ("icarus", "containers::class_container_inheritance_static") => {
                            ("compile_error", "compile", "source_0.sv:25: syntax error")
                        }
                        ("icarus", "containers::class_container_properties") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:5: error: Type names are not valid expressions here.",
                        ),
                        ("icarus", "containers::class_container_queue_pool") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("icarus", "containers::class_container_receiver_evaluation") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:4: Sorry: Queue of type `class Store{}` is not yet supported.",
                        ),
                        ("icarus", "containers::class_container_strings_handles") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:6: error: Type names are not valid expressions here.",
                        ),
                        ("icarus", "containers::declaration_initializers_and_locals") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:7: sorry: Overriding the default variable lifetime is not yet supported.",
                        ),
                        ("icarus", "containers::equal_updates_preserve_event_waits") => (
                            "mismatch",
                            "execute",
                            "assert_eq done: expected 0x1, got 0x0",
                        ),
                        ("icarus", "containers::foreach_and_control_flow") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3: error: Type names are not valid expressions here.",
                        ),
                        ("icarus", "containers::four_state_elements_and_indices") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:4: error: Type names are not valid expressions here.",
                        ),
                        ("icarus", "containers::object_elements_keep_handle_semantics") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:6: Sorry: Dynamic array of type `class Cell{}` is not yet supported.",
                        ),
                        ("icarus", "containers::optional_parentheses") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3: error: Type names are not valid expressions here.",
                        ),
                        ("icarus", "containers::optional_parentheses_packed_result") => (
                            "mismatch",
                            "execute",
                            "assert_eq flags: expected 0x1f, got 0x11",
                        ),
                        ("icarus", "containers::optional_parentheses_queries") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:4: error: Type names are not valid expressions here.",
                        ),
                        ("icarus", "containers::ordering_events") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:6: sorry: 'sort()' array sorting method is not currently supported.",
                        ),
                        ("icarus", "containers::ordering_fixed_four_state") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:7: error: Enable of unknown task ``l.reverse''.",
                        ),
                        ("icarus", "containers::ordering_fixed_variables") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:13: error: Can't find task shuffle in class C",
                        ),
                        ("icarus", "containers::ordering_four_state") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:8: sorry: 'reverse()' array sorting method is not currently supported.",
                        ),
                        ("icarus", "containers::ordering_handles") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:4: Sorry: Dynamic array of type `class Cell{}` is not yet supported.",
                        ),
                        ("icarus", "containers::ordering_integral") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:35: sorry: Overriding the default variable lifetime is not yet supported.",
                        ),
                        ("icarus", "containers::ordering_strings") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:6: sorry: 'sort()' array sorting method is not currently supported.",
                        ),
                        ("icarus", "containers::pattern_type_keys") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3: sorry: Unpacked structs not supported.",
                        ),
                        ("icarus", "containers::queue_methods") => {
                            ("compile_error", "compile", "source_0.sv:17: syntax error")
                        }
                        ("icarus", "containers::runtime_queries_and_traversal_conversion") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:4: error: Type names are not valid expressions here.",
                        ),
                        ("icarus", "containers::string_associative_foreach") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3: error: Type names are not valid expressions here.",
                        ),
                        ("icarus", "containers::string_elements_and_gc") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3: error: Type names are not valid expressions here.",
                        ),
                        ("icarus", "containers::wildcard_index") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        (
                            "icarus",
                            "covergroup::shared_sampler_processes_sample_pre_edge_values",
                        ) => ("compile_error", "compile", "source_0.sv:4: syntax error"),
                        ("icarus", "floating_point::shortreal_storage_precision") => (
                            "mismatch",
                            "execute",
                            "assert_eq narrow: expected 0x1000000, got 0x1000001",
                        ),
                        ("icarus", "fork::automatic_task_inputs_outlive_the_call") => (
                            "runtime_error",
                            "execute",
                            "vvp: vthread.cc:3793: bool of_JOIN_DETACH(vthread_t, vvp_code_t): Assertion `child->wt_con",
                        ),
                        ("icarus", "fork::children_share_a_live_automatic_local") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3: sorry: Overriding the default variable lifetime is not yet supported.",
                        ),
                        (
                            "icarus",
                            "fork::event_on_shared_automatic_local_wakes_after_child_write",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3: sorry: Overriding the default variable lifetime is not yet supported.",
                        ),
                        ("icarus", "fork::fork_nonblocking_updates_keep_each_child_value") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:6: sorry: Overriding the default variable lifetime is not yet supported.",
                        ),
                        ("icarus", "fork::four_state_automatic_values_survive_fork_suspension") => {
                            (
                                "runtime_error",
                                "execute",
                                "vvp: vthread.cc:3793: bool of_JOIN_DETACH(vthread_t, vvp_code_t): Assertion `child->wt_con",
                            )
                        }
                        ("icarus", "fork::repeated_forks_capture_each_automatic_local") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:6: sorry: Overriding the default variable lifetime is not yet supported.",
                        ),
                        ("icarus", "fork::suspended_child_keeps_automatic_string_alive") => (
                            "runtime_error",
                            "execute",
                            "vvp: vthread.cc:3793: bool of_JOIN_DETACH(vthread_t, vvp_code_t): Assertion `child->wt_con",
                        ),
                        (
                            "icarus",
                            "fork::wait_on_shared_automatic_local_wakes_after_child_write",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3: sorry: Overriding the default variable lifetime is not yet supported.",
                        ),
                        (
                            "icarus",
                            "fork_control::disable_after_outer_block_killed_names_nothing",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:12: error: Cannot find scope inner in celox_suite_tb.dut",
                        ),
                        ("icarus", "fork_control::disable_reaches_through_completed_parents") => {
                            ("mismatch", "execute", "assert_eq q: expected 0x2, got 0x3")
                        }
                        ("icarus", "fork_control::function_disable_uses_calling_process") => {
                            ("mismatch", "execute", "assert_eq q: expected 0x1, got 0x63")
                        }
                        ("icarus", "fork_control::wait_predicate_preserves_cancellation") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:9: internal error: Empty NexusSet from wait expression.",
                        ),
                        (
                            "icarus",
                            "fork_control::wait_predicate_repeats_effects_on_each_wakeup",
                        ) => ("mismatch", "execute", "assert_eq q: expected 0x1, got 0x63"),
                        ("icarus", "fork_deferred::program_exit_flushes_killed_processes_only") => {
                            (
                                "compile_error",
                                "compile",
                                "source_0.sv:3: sorry: Deferred assertions are not supported. Try -gno-assertions or -gsupp",
                            )
                        }
                        (
                            "icarus",
                            "hierarchical_references::interface_bodies_in_escaped_generate_blocks_search_their_own_blocks",
                        ) => (
                            "compile_error",
                            "compile",
                            "the frontend gives no port information for a generated testbench",
                        ),
                        (
                            "icarus",
                            "hierarchical_references::interface_bodies_name_objects_from_the_scope_that_instantiates_them",
                        ) => (
                            "compile_error",
                            "compile",
                            "the frontend gives no port information for a generated testbench",
                        ),
                        (
                            "icarus",
                            "hierarchical_references::interface_members_and_upward_names_of_one_spelling_are_apart",
                        ) => (
                            "compile_error",
                            "compile",
                            "the frontend gives no port information for a generated testbench",
                        ),
                        (
                            "icarus",
                            "hierarchical_references::spellings_of_one_object_are_one_writer",
                        ) => (
                            "compile_error",
                            "compile",
                            "the frontend gives no port information for a generated testbench",
                        ),
                        (
                            "icarus",
                            "hierarchical_references::upward_interface_members_do_not_alias_formal_interface_ports",
                        ) => ("compile_error", "compile", "source_0.sv:3: syntax error"),
                        (
                            "icarus",
                            "hierarchy::array_parameter_elements_forward_generated_values",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:8: sorry: unpacked array parameters are not supported yet.",
                        ),
                        (
                            "icarus",
                            "hierarchy::array_parameter_elements_keep_signed_element_types",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:11: sorry: unpacked array parameters are not supported yet.",
                        ),
                        (
                            "icarus",
                            "hierarchy::array_parameter_elements_preserve_four_state_and_conversion",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:9: sorry: unpacked array parameters are not supported yet.",
                        ),
                        (
                            "icarus",
                            "hierarchy::array_parameter_elements_preserve_wide_specializations",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:8: sorry: unpacked array parameters are not supported yet.",
                        ),
                        (
                            "icarus",
                            "hierarchy::array_parameter_elements_select_conditional_whole_arrays",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:5: sorry: unpacked array parameters are not supported yet.",
                        ),
                        (
                            "icarus",
                            "hierarchy::array_parameter_elements_select_package_multidimensional_values",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3: sorry: packed array parameters are not supported yet.",
                        ),
                        (
                            "icarus",
                            "hierarchy::explicitly_named_ports_connect_their_expressions",
                        ) => ("compile_error", "compile", "source_0.sv:2: syntax error"),
                        ("icarus", "hierarchy::explicitly_named_ports_of_imported_variables") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
                        ("icarus", "hierarchy::explicitly_named_ports_take_element_types") => {
                            ("compile_error", "compile", "source_0.sv:2: syntax error")
                        }
                        ("icarus", "hierarchy::non_ansi_ports_take_types_of_their_range_width") => {
                            (
                                "compile_error",
                                "compile",
                                "source_0.sv:4: error: Vectored port ``b'' [0:0] has a scalar net declaration at <case>/sou",
                            )
                        }
                        ("icarus", "hierarchy::port_pattern_constant_aggregate_defaults") => {
                            ("compile_error", "compile", "source_0.sv:6: syntax error")
                        }
                        ("icarus", "hierarchy::port_pattern_constant_literal_defaults") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
                        ("icarus", "hierarchy::port_pattern_constant_mixed_state_defaults") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
                        ("icarus", "hierarchy::port_pattern_constant_unpacked_defaults") => {
                            ("compile_error", "compile", "source_0.sv:2: syntax error")
                        }
                        ("icarus", "hierarchy::port_pattern_review_aggregate_defaults") => {
                            ("compile_error", "compile", "source_0.sv:19: syntax error")
                        }
                        ("icarus", "hierarchy::port_pattern_review_conditional_structs") => {
                            ("compile_error", "compile", "source_0.sv:14: syntax error")
                        }
                        ("icarus", "hierarchy::port_pattern_review_interface_inputs") => {
                            ("compile_error", "compile", "source_0.sv:10: syntax error")
                        }
                        ("icarus", "hierarchy::port_pattern_review_member_key_collisions") => {
                            ("compile_error", "compile", "source_0.sv:13: syntax error")
                        }
                        ("icarus", "hierarchy::port_pattern_review_mixed_state_structs") => {
                            ("compile_error", "compile", "source_0.sv:17: syntax error")
                        }
                        ("icarus", "hierarchy::port_pattern_review_packed_struct_arrays") => {
                            ("compile_error", "compile", "source_0.sv:10: syntax error")
                        }
                        ("icarus", "hierarchy::port_pattern_review_packed_value_types") => {
                            ("compile_error", "compile", "source_0.sv:21: syntax error")
                        }
                        ("icarus", "hierarchy::port_pattern_review_subarray_items") => {
                            ("compile_error", "compile", "source_0.sv:12: syntax error")
                        }
                        ("icarus", "hierarchy::port_patterns_bind_nested_structure_elements") => {
                            ("compile_error", "compile", "source_0.sv:10: syntax error")
                        }
                        (
                            "icarus",
                            "hierarchy::port_patterns_keep_caller_values_and_generated_names",
                        ) => ("compile_error", "compile", "source_0.sv:11: syntax error"),
                        ("icarus", "hierarchy::port_patterns_use_specialized_formal_shapes") => {
                            ("compile_error", "compile", "source_0.sv:10: syntax error")
                        }
                        (
                            "icarus",
                            "interfaces::binds_generic_interface_ports_beside_typed_ports",
                        ) => ("compile_error", "compile", "source_0.sv:9: syntax error"),
                        (
                            "icarus",
                            "interfaces::binds_generic_interface_ports_by_implicit_connections",
                        ) => ("compile_error", "compile", "source_0.sv:10: syntax error"),
                        (
                            "icarus",
                            "interfaces::binds_generic_interface_ports_per_generate_scope",
                        ) => ("compile_error", "compile", "source_0.sv:10: syntax error"),
                        (
                            "icarus",
                            "interfaces::binds_generic_interface_ports_to_interfaces_with_ports",
                        ) => ("compile_error", "compile", "source_0.sv:6: syntax error"),
                        (
                            "icarus",
                            "interfaces::connects_interface_array_slices_in_declaration_order",
                        ) => ("compile_error", "compile", "source_0.sv:6: syntax error"),
                        (
                            "icarus",
                            "interfaces::connects_multidimensional_interface_array_slices",
                        ) => ("compile_error", "compile", "source_0.sv:6: syntax error"),
                        (
                            "icarus",
                            "interfaces::defers_interface_dependent_declarations_before_binding_array_ports",
                        ) => ("compile_error", "compile", "source_0.sv:7: syntax error"),
                        (
                            "icarus",
                            "interfaces::drives_interface_array_slices_through_generated_relays",
                        ) => ("compile_error", "compile", "source_0.sv:6: syntax error"),
                        (
                            "icarus",
                            "interfaces::shadows_interface_functions_only_inside_their_blocks",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:14: sorry: modport task/function ports are not yet supported.",
                        ),
                        (
                            "icarus",
                            "interfaces::shadows_interface_items_from_each_declarator_on",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:11: sorry: modport task/function ports are not yet supported.",
                        ),
                        ("icarus", "interfaces::shadows_interface_items_from_the_formal_on") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:11: sorry: modport task/function ports are not yet supported.",
                        ),
                        ("icarus", "interfaces::shadows_interface_items_in_nested_scopes") => {
                            ("compile_error", "compile", "source_0.sv:16: syntax error")
                        }
                        (
                            "icarus",
                            "interfaces::shadows_interface_items_in_tasks_called_through_virtual_interfaces",
                        ) => ("compile_error", "compile", "source_0.sv:13: syntax error"),
                        (
                            "icarus",
                            "interfaces::shadows_interface_items_only_inside_their_blocks",
                        ) => ("compile_error", "compile", "source_0.sv:12: syntax error"),
                        ("icarus", "interfaces::state_of_nested_interface_instances") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:12: error: Module instantiations are not allowed in interfaces.",
                        ),
                        (
                            "icarus",
                            "keyword_versions::words_unreserved_by_begin_keywords_are_identifiers",
                        ) => ("mismatch", "execute", "assert_eq y: expected 0x2, got 0x0"),
                        ("icarus", "logic_gates::sequential_primitive_inputs_take_z_as_x") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:2: assert: pform.cc:2092: failed assertion pa",
                        ),
                        ("icarus", "logic_gates::sequential_primitive_tables") => {
                            ("compile_error", "compile", "source_0.sv:15: syntax error")
                        }
                        ("icarus", "logic_gates::sequential_primitive_unspecified_edges") => {
                            ("compile_error", "compile", "source_0.sv:3: syntax error")
                        }
                        ("icarus", "logic_gates::udp_delayed_array") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:13: sorry: UDPs with a range (drivers [1:0]) are not supported.",
                        ),
                        ("icarus", "operators::let_declarations") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:4: sorry: let declarations (op) are not currently supported.",
                        ),
                        (
                            "icarus",
                            "procedural::constant_functions_called_from_array_query_dimensions",
                        ) => (
                            "runtime_error",
                            "execute",
                            "native testbench exited without reaching $finish",
                        ),
                        (
                            "icarus",
                            "procedural::constant_functions_called_from_assignment_pattern_keys",
                        ) => ("compile_error", "compile", "source_0.sv:5: syntax error"),
                        (
                            "icarus",
                            "procedural::constant_functions_called_from_clocking_drive_selects",
                        ) => ("compile_error", "compile", "source_0.sv:6: syntax error"),
                        (
                            "icarus",
                            "procedural::constant_functions_called_from_covergroup_formal_dimensions",
                        ) => ("compile_error", "compile", "source_0.sv:6: syntax error"),
                        (
                            "icarus",
                            "procedural::constant_functions_called_from_formal_dimensions",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:4: sorry: Subroutine ports with unpacked dimensions are not yet supported.",
                        ),
                        (
                            "icarus",
                            "procedural::constant_functions_called_from_generate_block_indices",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:7: error: Scope index expression is not constant: pick()",
                        ),
                        (
                            "icarus",
                            "procedural::constant_functions_called_from_implicit_generate_block_indices",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:7: error: Scope index expression is not constant: pick()",
                        ),
                        (
                            "icarus",
                            "procedural::constant_functions_called_from_indexed_select_starts",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:5: assert: elab_lval.cc:1032: failed assertion prefix_indices.size()+1 == reg-",
                        ),
                        (
                            "icarus",
                            "procedural::constant_functions_called_from_instance_array_indices",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:6: error: Scope index expression is not constant: f()",
                        ),
                        (
                            "icarus",
                            "procedural::constant_functions_called_from_other_scopes_and_declarations",
                        ) => (
                            "compile_error",
                            "compile",
                            "<case>/testbench.sv:50: syntax error",
                        ),
                        (
                            "icarus",
                            "procedural::constant_functions_called_from_past_ticks_and_properties",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:10: sorry: concurrent_assertion_item not supported. Try -gno-assertions or -gs",
                        ),
                        (
                            "icarus",
                            "procedural::constant_functions_called_from_past_ticks_in_immediate_assertions",
                        ) => (
                            "runtime_error",
                            "execute",
                            "<case>/source_0.sv:9: Error: System task/function $past() is not defined by any module.",
                        ),
                        (
                            "icarus",
                            "procedural::constant_functions_called_from_query_dimensions_without_parentheses",
                        ) => ("compile_error", "compile", "source_0.sv:5: syntax error"),
                        ("icarus", "procedural::constant_functions_called_from_stream_slices") => {
                            ("compile_error", "compile", "source_0.sv:4: syntax error")
                        }
                        (
                            "icarus",
                            "procedural::constant_functions_called_from_types_and_hierarchy",
                        ) => ("compile_error", "compile", "source_1.sv:30: syntax error"),
                        (
                            "icarus",
                            "procedural::string_replications_take_counts_from_methods_of_objects",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:10: error: Concatenation repeat expression is not constant.",
                        ),
                        (
                            "icarus",
                            "program::exited_mailbox_getters_leave_nothing_to_their_reused_activation",
                        ) => ("compile_error", "compile", "source_0.sv:3: syntax error"),
                        ("icarus", "property_selects::property_element_selects") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:5: sorry: Queues inside classes are not yet supported.",
                        ),
                        ("icarus", "ref_ports::always_ff_with_const_ref_clock_and_initializer") => {
                            ("compile_error", "compile", "source_0.sv:1: syntax error")
                        }
                        ("icarus", "ref_ports::ansi_and_non_ansi_ref_and_const_ref_aliasing") => {
                            ("compile_error", "compile", "source_0.sv:5: syntax error")
                        }
                        ("icarus", "ref_ports::chained_ref_and_const_ref_ports") => {
                            ("compile_error", "compile", "source_0.sv:4: syntax error")
                        }
                        ("icarus", "ref_ports::package_variable_through_ref_port") => (
                            "compile_error",
                            "compile",
                            "<case>/testbench.sv:50: syntax error",
                        ),
                        ("icarus", "ref_ports::packed_and_unpacked_array_ref_ports") => (
                            "compile_error",
                            "compile",
                            "<case>/testbench.sv:50: syntax error",
                        ),
                        ("icarus", "ref_ports::separate_instances_and_const_ref_fanout") => {
                            ("compile_error", "compile", "source_0.sv:4: syntax error")
                        }
                        ("icarus", "ref_ports::string_queue_and_event_via_ref_ports") => {
                            ("compile_error", "compile", "source_0.sv:1: syntax error")
                        }
                        ("icarus", "ref_ports::unpacked_struct_ref_ports") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:2: sorry: Unpacked structs not supported.",
                        ),
                        ("icarus", "string::string_case_statements") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:9: warning: Static variable initialization requires explicit lifetime in this ",
                        ),
                        ("icarus", "string::string_inside_sets") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:8: warning: Static variable initialization requires explicit lifetime in this ",
                        ),
                        (
                            "icarus",
                            "system_functions::time_format_sets_the_format_of_later_conversions",
                        ) => (
                            "mismatch",
                            "execute",
                            "expect_output: expected [91, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 3",
                        ),
                        (
                            "icarus",
                            "timing::delayed_nonblocking_assignments_of_recursive_functions",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:12: error: Functions cannot enable/call tasks.",
                        ),
                        (
                            "icarus",
                            "timing::finite_feedback_through_one_interconnect_instance_converges",
                        ) => ("compile_error", "compile", "source_0.sv:7: syntax error"),
                        ("icarus", "timing::port_waits_wake_in_the_slot_of_the_write") => {
                            ("compile_error", "compile", "source_0.sv:23: syntax error")
                        }
                        ("icarus", "unpacked_structs::clock_and_reset_events") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:2: sorry: Unpacked structs not supported.",
                        ),
                        ("icarus", "unpacked_structs::clock_four_state_edges") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:5: sorry: Unpacked structs not supported.",
                        ),
                        (
                            "icarus",
                            "virtual_interfaces::calls_find_hierarchical_names_from_each_instance",
                        ) => ("compile_error", "compile", "source_0.sv:12: syntax error"),
                        (
                            "icarus",
                            "virtual_interfaces::calls_find_names_of_ancestors_and_generate_blocks",
                        ) => ("compile_error", "compile", "source_0.sv:20: syntax error"),
                        ("icarus", "virtual_interfaces::calls_of_interfaces_without_instances") => {
                            ("compile_error", "compile", "source_0.sv:8: syntax error")
                        }
                        (
                            "icarus",
                            "virtual_interfaces::class_property_member_pulse_within_one_step_is_an_occurrence",
                        ) => ("compile_error", "compile", "source_0.sv:9: syntax error"),
                        (
                            "icarus",
                            "virtual_interfaces::class_property_mixed_event_control_with_a_compound_item",
                        ) => ("compile_error", "compile", "source_0.sv:9: syntax error"),
                        ("icarus", "virtual_interfaces::members_sized_by_imported_constants") => {
                            ("compile_error", "compile", "source_0.sv:24: syntax error")
                        }
                        (
                            "icarus",
                            "virtual_interfaces::named_event_triggers_reach_the_instance",
                        ) => ("compile_error", "compile", "source_0.sv:11: syntax error"),
                        (
                            "icarus",
                            "virtual_interfaces::package_types_of_interfaces_with_class_formals",
                        ) => ("compile_error", "compile", "source_0.sv:15: syntax error"),
                        (
                            "icarus",
                            "virtual_interfaces::package_types_of_parameterized_interfaces",
                        ) => ("compile_error", "compile", "source_0.sv:14: syntax error"),
                        (
                            "icarus",
                            "virtual_interfaces::retargeted_class_property_covergroup_sampler_follows_new_interface",
                        ) => ("compile_error", "compile", "source_0.sv:11: syntax error"),
                        (
                            "icarus",
                            "virtual_interfaces::retargeted_class_property_wait_follows_new_interface",
                        ) => ("compile_error", "compile", "source_0.sv:11: syntax error"),
                        (
                            "icarus",
                            "virtual_interfaces::specializations_of_interfaces_with_class_formals",
                        ) => ("compile_error", "compile", "source_0.sv:16: syntax error"),
                        (
                            "icarus",
                            "virtual_interfaces::specializations_of_parameterized_interfaces",
                        ) => ("compile_error", "compile", "source_0.sv:9: syntax error"),
                        ("icarus", "virtual_interfaces::string_members") => {
                            ("compile_error", "compile", "source_0.sv:7: syntax error")
                        }
                        (
                            "icarus",
                            "virtual_interfaces::subroutine_select_bounds_read_instance_members",
                        ) => ("compile_error", "compile", "source_0.sv:13: syntax error"),
                        (
                            "icarus",
                            "virtual_interfaces::subroutines_read_imported_package_items",
                        ) => ("compile_error", "compile", "source_0.sv:12: syntax error"),
                        ("icarus", "virtual_interfaces::unpacked_array_members") => {
                            ("compile_error", "compile", "source_0.sv:9: syntax error")
                        }
                        (
                            "icarus",
                            "virtual_interfaces::waits_on_member_levels_through_class_properties",
                        ) => ("compile_error", "compile", "source_0.sv:6: syntax error"),
                        (
                            "icarus",
                            "virtual_interfaces::waits_on_named_events_through_virtual_interfaces",
                        ) => ("compile_error", "compile", "source_0.sv:8: syntax error"),
                        (
                            "icarus",
                            "virtual_interfaces::waits_on_unknown_member_levels_through_class_properties",
                        ) => ("compile_error", "compile", "source_0.sv:6: syntax error"),
                        (
                            "icarus",
                            "wide_container_elements::assignment_operators_on_wide_container_elements",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:14: error: the number of indices (2) is greater than the number of dimensions ",
                        ),
                        (
                            "icarus",
                            "wide_container_elements::selects_write_wide_container_elements",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:33: sorry: Streaming concatenation not supported.",
                        ),
                        (
                            "verilator",
                            "always_comb::two_state_other_sensitivity_lists_run_at_time_zero",
                        ) => (
                            "mismatch",
                            "execute",
                            "expect_output: expected [49, 32, 55, 10], got [49, 32, 48, 10]",
                        ),
                        (
                            "verilator",
                            "always_comb::wildcard_ignores_variables_read_inside_called_functions",
                        ) => ("mismatch", "execute", "assert_eq y: expected 0x3, got 0xb"),
                        ("verilator", "class::constrained_randomize_constant_elements") => (
                            "mismatch",
                            "execute",
                            "assert_eq bad: expected 0x0, got 0x8",
                        ),
                        ("verilator", "class::constrained_randomize_inside_widths") => (
                            "runtime_error",
                            "execute",
                            "native testbench failed: exit status: 1; see runtime.log and protocol.log",
                        ),
                        ("verilator", "class::constrained_randomize_solve_before") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:14:43: syntax error, unexpected before",
                        ),
                        ("verilator", "class::constraint_function_phases") => (
                            "runtime_error",
                            "execute",
                            "native testbench failed: exit status: 124; see runtime.log and protocol.log",
                        ),
                        ("verilator", "class::constraint_function_random_guard") => (
                            "runtime_error",
                            "execute",
                            "native testbench failed: exit status: 1; see runtime.log and protocol.log",
                        ),
                        ("verilator", "class::constraint_functions") => (
                            "mismatch",
                            "execute",
                            "assert_eq checks: expected 0x1f, got 0x11",
                        ),
                        ("verilator", "class::constraint_member_path_selects") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:32:33: syntax error, unexpected before",
                        ),
                        ("verilator", "class::constraint_powers_and_element_positions") => (
                            "runtime_error",
                            "execute",
                            "native testbench failed: exit status: 1; see runtime.log and protocol.log",
                        ),
                        ("verilator", "class::external_constraints_in_packages") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:14:19: Unsupported: extern constraint definition with class-in-class",
                        ),
                        ("verilator", "class::inline_constraint_guards_count_caller_bits") => (
                            "runtime_error",
                            "execute",
                            "native testbench failed: exit status: 1; see runtime.log and protocol.log",
                        ),
                        (
                            "verilator",
                            "class::package_classes_named_like_randomization_methods_randomize_derived_classes",
                        ) => (
                            "mismatch",
                            "execute",
                            "expect_output: expected [111, 107, 61, 49, 32, 104, 111, 111, 107, 115, 61, 49, 32, 112, 1",
                        ),
                        (
                            "verilator",
                            "class::package_random_handles_call_the_hooks_of_classes_later_packages_derive",
                        ) => (
                            "mismatch",
                            "execute",
                            "expect_output: expected [111, 107, 61, 49, 32, 112, 111, 115, 116, 61, 49, 48, 10, 111, 10",
                        ),
                        (
                            "verilator",
                            "class::package_specializations_extending_a_class_that_hides_a_qualified_name",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq checks: expected 0xf, got 0xd",
                        ),
                        ("verilator", "class::scope_randomize_caller_names") => (
                            "compile_error",
                            "compile",
                            "%Error: Verilator internal fault, sorry. Suggest trying --debug --gdbbt",
                        ),
                        ("verilator", "class::scope_randomize_class_properties") => (
                            "mismatch",
                            "execute",
                            "assert_eq checks: expected 0x1f, got 0x7",
                        ),
                        ("verilator", "class::scope_randomize_process_rng") => (
                            "mismatch",
                            "execute",
                            "assert_eq checks: expected 0x3, got 0x1",
                        ),
                        ("verilator", "class::scope_randomize_with") => (
                            "mismatch",
                            "execute",
                            "assert_eq checks: expected 0x3f, got 0x3b",
                        ),
                        ("verilator", "class::soft_distributions") => (
                            "mismatch",
                            "execute",
                            "assert_eq checks: expected 0x1f, got 0x15",
                        ),
                        ("verilator", "class::static_constraint_blocks") => (
                            "mismatch",
                            "execute",
                            "assert_eq checks: expected 0x3ff, got 0x7f",
                        ),
                        ("verilator", "concurrent_assertions::strong_until_pending_at_finish") => {
                            ("mismatch", "execute", "assert_eq f2: expected 0x8, got 0x2")
                        }
                        ("verilator", "concurrent_assertions::until_properties") => {
                            ("mismatch", "execute", "assert_eq dp: expected 0x6, got 0x7")
                        }
                        ("verilator", "containers::array_reduction_dynamic_queue") => (
                            "mismatch",
                            "execute",
                            "assert_eq flags: expected 0xff, got 0xbf",
                        ),
                        ("verilator", "containers::array_reduction_fixed") => (
                            "mismatch",
                            "execute",
                            "assert_eq flags: expected 0xff, got 0x77",
                        ),
                        ("verilator", "containers::array_reduction_type_queries") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:8:31: syntax error, unexpected ')'",
                        ),
                        ("verilator", "containers::associative_integer_keys") => (
                            "mismatch",
                            "execute",
                            "assert_eq flags: expected 0xff, got 0xc3",
                        ),
                        ("verilator", "containers::equal_updates_preserve_event_waits") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:11:19: Unsupported: Cannot detect changes on expression of complex type 'int$[",
                        ),
                        ("verilator", "containers::foreach_and_control_flow") => (
                            "mismatch",
                            "execute",
                            "assert_eq flags: expected 0xf, got 0xb",
                        ),
                        ("verilator", "containers::ordering_integral") => (
                            "mismatch",
                            "execute",
                            "assert_eq flags: expected 0x7ff, got 0x342",
                        ),
                        ("verilator", "containers::pattern_type_keys") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:18:13: Unsupported: Data-type key in array assignment pattern",
                        ),
                        ("verilator", "containers::queue_methods") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:17:11: Unsupported: Unbounded ('$') outside of queue or string operations",
                        ),
                        ("verilator", "containers::runtime_queries_and_traversal_conversion") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:13:21: Unsupported: Non-variable on LHS of built-in method 'first'",
                        ),
                        ("verilator", "containers::wildcard_index") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:12:20: Array method 'first' not legal on wildcard associative arrays",
                        ),
                        ("verilator", "floating_point::real_conversion_functions") => (
                            "mismatch",
                            "execute",
                            "assert_eq integer_real_bits: expected 0xbff0000000000000, got 0x41efffffffe00000",
                        ),
                        ("verilator", "floating_point::real_display_formats") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:10:9: Unknown $display-like format code: '%+'",
                        ),
                        ("verilator", "floating_point::real_display_negative_zero") => (
                            "mismatch",
                            "execute",
                            "expect_output: expected [122, 101, 114, 111, 61, 91, 45, 48, 46, 48, 48, 93, 32, 115, 99, ",
                        ),
                        (
                            "verilator",
                            "floating_point::real_parameter_overrides_keep_declared_conversion_contexts",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq narrowed_bits: expected 0x4b800000, got 0x10000000",
                        ),
                        ("verilator", "floating_point::real_ports_and_subroutines") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:10:25: Unsupported: Output port connection 'b' connects real to non-real",
                        ),
                        ("verilator", "floating_point::shortreal_storage_precision") => (
                            "mismatch",
                            "execute",
                            "assert_eq narrow: expected 0x1000000, got 0x1000001",
                        ),
                        ("verilator", "fork::fork_nonblocking_updates_keep_each_child_value") => {
                            ("mismatch", "execute", "assert_eq q: expected 0x7, got 0x4")
                        }
                        (
                            "verilator",
                            "fork::join_none_children_start_when_their_parent_blocks",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq log: expected 0x2543d, got 0x2624d",
                        ),
                        (
                            "verilator",
                            "fork_control::disable_after_outer_block_killed_names_nothing",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:12:22: Can't find definition of block/task: 'inner'",
                        ),
                        (
                            "verilator",
                            "fork_control::disable_in_unselected_generate_branch_changes_nothing",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq seen: expected 0x1, got 0x0",
                        ),
                        (
                            "verilator",
                            "fork_control::process_package_constants_keep_their_scope",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq checks: expected 0x3f, got 0x0",
                        ),
                        (
                            "verilator",
                            "fork_control::process_package_qualified_types_keep_their_scope",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_1.sv:4:11: Can't find typedef/interface: 'payload'",
                        ),
                        ("verilator", "fork_control::wait_predicate_preserves_cancellation") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3:3: Internal: Unknown node type reached emitter: DISABLEFORK",
                        ),
                        (
                            "verilator",
                            "fork_control::wait_predicate_repeats_effects_on_each_wakeup",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:5:3: Internal: Unknown node type reached emitter: DISABLEFORK",
                        ),
                        (
                            "verilator",
                            "fork_deferred::program_exit_flushes_killed_processes_only",
                        ) => (
                            "mismatch",
                            "execute",
                            "expect_output: expected [102, 105, 110, 105, 115, 104, 101, 100, 32, 111, 98, 115, 101, 11",
                        ),
                        (
                            "verilator",
                            "generate::preserves_generate_localparam_types_in_child_overrides",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq y: expected 0x45054404, got 0x5050404",
                        ),
                        (
                            "verilator",
                            "hierarchical_references::interface_bodies_in_escaped_generate_blocks_search_their_own_blocks",
                        ) => (
                            "compile_error",
                            "compile",
                            "the frontend gives no port information for a generated testbench",
                        ),
                        (
                            "verilator",
                            "hierarchical_references::interface_bodies_name_objects_from_the_scope_that_instantiates_them",
                        ) => (
                            "compile_error",
                            "compile",
                            "the frontend gives no port information for a generated testbench",
                        ),
                        (
                            "verilator",
                            "hierarchical_references::interface_members_and_upward_names_of_one_spelling_are_apart",
                        ) => (
                            "compile_error",
                            "compile",
                            "the frontend gives no port information for a generated testbench",
                        ),
                        (
                            "verilator",
                            "hierarchical_references::nonblocking_element_writes_keep_hierarchical_writes_of_the_same_step",
                        ) => (
                            "mismatch",
                            "execute",
                            "expect_output: expected [48, 61, 98, 48, 10, 49, 61, 98, 49, 10, 50, 61, 53, 97, 10, 51, 6",
                        ),
                        (
                            "verilator",
                            "hierarchical_references::spellings_of_one_object_are_one_writer",
                        ) => (
                            "compile_error",
                            "compile",
                            "the frontend gives no port information for a generated testbench",
                        ),
                        (
                            "verilator",
                            "hierarchy::explicitly_named_ports_connect_their_expressions",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:2:20: Unsupported: complex ports (IEEE 1800-2023 23.2.2.1/2)",
                        ),
                        (
                            "verilator",
                            "hierarchy::explicitly_named_ports_of_imported_variables",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:5:36: Unsupported: complex ports (IEEE 1800-2023 23.2.2.1/2)",
                        ),
                        ("verilator", "hierarchy::explicitly_named_ports_take_element_types") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:2:24: Unsupported: complex ports (IEEE 1800-2023 23.2.2.1/2)",
                        ),
                        (
                            "verilator",
                            "hierarchy::non_ansi_port_expressions_connect_their_objects",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:2:40: Unsupported: complex ports (IEEE 1800-2023 23.2.2.1/2)",
                        ),
                        (
                            "verilator",
                            "hierarchy::non_ansi_ports_take_types_of_their_range_width",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3:10: Non-ANSI I/O declaration of signal conflicts with type declaration: 'n'",
                        ),
                        ("verilator", "hierarchy::non_ansi_simple_ports_beside_their_selects") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:2:20: Duplicate declaration of port: 'y'",
                        ),
                        (
                            "verilator",
                            "hierarchy::parameter_patterns_keep_fill_and_arithmetic_context",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq expressions: expected 0xffff0100, got 0xffff0000",
                        ),
                        ("verilator", "hierarchy::port_pattern_review_aggregate_defaults") => (
                            "mismatch",
                            "execute",
                            "assert_eq distinct: expected 0x5555, got 0x3535",
                        ),
                        ("verilator", "increment_decrement::increment_decrement_vectors") => (
                            "mismatch",
                            "execute",
                            "expect_output: expected [119, 114, 97, 112, 32, 49, 53, 32, 48, 10, 101, 108, 101, 109, 10",
                        ),
                        (
                            "verilator",
                            "interfaces::rewrites_nested_references_and_keeps_declaration_functions",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:39:32: Can't find definition of 'rows[2]'",
                        ),
                        (
                            "verilator",
                            "interfaces::shadows_interface_items_from_each_declarator_on",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:8:35: Found definition of 'helper' as a VAR but expected a task/function",
                        ),
                        ("verilator", "interfaces::shadows_interface_items_from_the_formal_on") => {
                            (
                                "compile_error",
                                "compile",
                                "source_0.sv:7:70: Found definition of 'helper' as a VAR but expected a task/function",
                            )
                        }
                        ("verilator", "logic_gates::delayed_primitive_instances") => {
                            ("mismatch", "execute", "assert_eq y: expected 0x0, got 0x1")
                        }
                        ("verilator", "logic_gates::udp_delayed_array") => {
                            ("mismatch", "execute", "assert_eq ok: expected 0x1, got 0x0")
                        }
                        ("verilator", "operators::let_declarations") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:6:16: Unsupported: let typed ports",
                        ),
                        (
                            "verilator",
                            "procedural::non_ansi_subroutine_ports_take_variable_declarations",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:28:18: Non-ANSI I/O declaration of signal conflicts with type declaration: 'n'",
                        ),
                        (
                            "verilator",
                            "program::exited_mailbox_getters_leave_nothing_to_their_reused_activation",
                        ) => (
                            "mismatch",
                            "execute",
                            "expect_output: expected [101, 109, 112, 116, 121, 10, 110, 117, 109, 32, 48, 10], got []",
                        ),
                        (
                            "verilator",
                            "system_functions::casts_address_destinations_as_assignments",
                        ) => (
                            "mismatch",
                            "execute",
                            "expect_output: expected [49, 10, 49, 10, 49, 10, 49, 32, 79, 78, 69, 10], got [49, 10, 49,",
                        ),
                        (
                            "verilator",
                            "system_functions::time_format_sets_the_format_of_later_conversions",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:21:20: syntax error, unexpected ';', expecting '('",
                        ),
                        (
                            "verilator",
                            "timing::finite_feedback_through_one_interconnect_instance_converges",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:7:22: Unsupported: interconnect",
                        ),
                        (
                            "verilator",
                            "virtual_interfaces::calls_find_hierarchical_names_from_each_instance",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq d0: expected 0x5a, got 0x0",
                        ),
                        (
                            "verilator",
                            "virtual_interfaces::calls_find_names_of_ancestors_and_generate_blocks",
                        ) => (
                            "mismatch",
                            "execute",
                            "assert_eq b0: expected 0x10, got 0x0",
                        ),
                        (
                            "verilator",
                            "virtual_interfaces::calls_of_interfaces_without_instances",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:4:9: Can't find definition of scope/variable: 'CONTROL'",
                        ),
                        (
                            "verilator",
                            "virtual_interfaces::class_property_member_pulse_within_one_step_is_an_occurrence",
                        ) => (
                            "mismatch",
                            "execute",
                            "expect_output: expected [112, 117, 108, 115, 101, 32, 49, 48, 48, 48, 10], got []",
                        ),
                        (
                            "verilator",
                            "virtual_interfaces::named_event_triggers_reach_the_instance",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3:11: Unsupported: virtual interface trigger on 'event' type",
                        ),
                        (
                            "verilator",
                            "virtual_interfaces::retargeted_class_property_covergroup_sampler_follows_new_interface",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:25:41: Unsupported: arguments of 'get_inst_coverage' of coverpoint or cross 'c",
                        ),
                        ("verilator", "virtual_interfaces::string_members") => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3:12: Unsupported: virtual interface trigger on 'string' type",
                        ),
                        (
                            "verilator",
                            "virtual_interfaces::waits_on_member_levels_through_class_properties",
                        ) => (
                            "runtime_error",
                            "execute",
                            "native testbench failed: exit status: 1; see runtime.log and protocol.log",
                        ),
                        (
                            "verilator",
                            "virtual_interfaces::waits_on_named_events_through_virtual_interfaces",
                        ) => (
                            "compile_error",
                            "compile",
                            "source_0.sv:3:11: Unsupported: virtual interface trigger on 'event' type",
                        ),
                        ("icarus", "timing::continuous_delay_last_pending_change") => {
                            ("mismatch", "execute", "assert_eq y: expected 0x0, got 0xxx")
                        }
                        _ => panic!("unreviewed failure: {tool} {name}: {status}"),
                    };
                    assert_eq!(status, expected_status, "{name}");
                    assert_eq!(row["phase"], phase, "{name}");
                    assert!(
                        row["detail"].as_str().unwrap().contains(diagnostic),
                        "{name}"
                    );
                    assert_eq!(case.expectation, celox_test_suite::Expectation::Simulation);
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

/// The shards a daily run splits the SystemVerilog catalogue into are whole
/// groups that together hold every case once, and none of them has more
/// cases than another by more than the largest group.
#[test]
fn shards_partition_the_catalogue_by_group() {
    let cases: Vec<_> = celox_test_suite::sv::cases().collect();
    let group = |name: &str| name.split("::").next().unwrap().to_owned();
    let shards: Vec<Vec<_>> = (1..=4)
        .map(|index| celox_test_suite::verification::shard_cases(&cases, index, 4))
        .collect();
    let mut covered: Vec<_> = shards.iter().flatten().map(|case| case.name).collect();
    covered.sort_unstable();
    let mut all: Vec<_> = cases.iter().map(|case| case.name).collect();
    all.sort_unstable();
    assert_eq!(covered, all);
    let groups: Vec<BTreeSet<_>> = shards
        .iter()
        .map(|shard| shard.iter().map(|case| group(case.name)).collect())
        .collect();
    for (index, shard) in groups.iter().enumerate() {
        for other in &groups[index + 1..] {
            assert!(shard.is_disjoint(other));
        }
    }
    let largest = cases
        .iter()
        .map(|case| {
            cases
                .iter()
                .filter(|other| group(other.name) == group(case.name))
                .count()
        })
        .max()
        .unwrap();
    let sizes: Vec<_> = shards.iter().map(Vec::len).collect();
    assert!(
        sizes.iter().max().unwrap() - sizes.iter().min().unwrap() <= largest,
        "{sizes:?}"
    );
}
