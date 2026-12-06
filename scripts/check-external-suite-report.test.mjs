import assert from "node:assert/strict";
import test from "node:test";

import { checkExternalSuiteReport } from "./check-external-suite-report.mjs";
import { readVerificationReport } from "./read-verification-report.mjs";

const statuses = [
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

function counts(rows) {
  return Object.fromEntries(
    statuses.map((status) => [
      status,
      rows.filter((row) => row.status === status).length,
    ]),
  );
}

function fixture() {
  const metadata = (name) => ({
    name,
    category: "Operators",
    expectation: "Simulation",
    stronger_than_sv: false,
    tags: [],
    tag_reasons: {},
  });
  const cases = [
    {
      ...metadata("known"),
      status: "compile_error",
      phase: "compile",
      detail: "unsupported array parameter",
      reused: false,
    },
    {
      ...metadata("working"),
      status: "passed",
      phase: "execute",
      detail: "",
      reused: false,
    },
  ];
  const current = {
    schema_version: 3,
    suite: "veryl",
    tool: "icarus",
    version: "pinned",
    incremental: false,
    include_ignored: false,
    exclude_stronger_than_sv: false,
    run_counts: { fresh: 2, reused: 0 },
    cases,
    counts: counts(cases),
  };
  const baseline = structuredClone(current);
  const catalogue = {
    schema_version: 3,
    exclude_stronger_than_sv: false,
    cases: cases.map((row) => metadata(row.name)),
  };
  return { current, baseline, catalogue };
}

function check(
  { current, baseline, catalogue },
  exitStatus = 1,
  suite = "veryl",
) {
  return checkExternalSuiteReport(
    current,
    baseline,
    catalogue,
    exitStatus,
    suite,
  );
}

test("an unchanged retained failure remains visible without failing the daily gate", () => {
  const input = fixture();
  assert.deepEqual(check(input), { cases: 2, accepted_failures: ["known"] });
  assert.equal(input.current.cases[0].status, "compile_error");
  input.current.cases[0] = {
    ...input.current.cases[0],
    status: "passed",
    phase: "execute",
    detail: "",
  };
  input.current.counts = counts(input.current.cases);
  input.current.version = "newer tool that fixed the failure";
  assert.deepEqual(check(input, 0), { cases: 2, accepted_failures: [] });
});

test("a retained baseline without run metadata is accepted", () => {
  const input = fixture();
  for (const key of ["counts", "run_counts", "incremental"])
    delete input.baseline[key];
  input.baseline.cases.forEach((row) => delete row.reused);
  assert.deepEqual(check(input), { cases: 2, accepted_failures: ["known"] });
});

test("new passing cases do not require rewriting the retained baseline", () => {
  for (const status of ["passed", "rejected"]) {
    const input = fixture();
    const expectation = status === "rejected" ? "CompilationError" : "Simulation";
    const row = {
      ...input.current.cases[1],
      name: "new::case",
      expectation,
      status,
    };
    input.current.cases.push(row);
    input.current.counts = counts(input.current.cases);
    input.current.run_counts.fresh++;
    input.catalogue.cases.push({ ...input.catalogue.cases[1], name: row.name, expectation });
    assert.deepEqual(check(input), { cases: 3, accepted_failures: ["known"] });
    row.status = "compile_error";
    row.detail = "new failure";
    input.current.counts = counts(input.current.cases);
    assert.throws(() => check(input), /new or changed external verification failures/);
  }
});

test("new failures, changed diagnostics and changed tools cannot use the baseline", () => {
  for (const mutate of [
    (input) => {
      input.current.cases[1].status = "compile_error";
    },
    (input) => {
      input.current.cases[0].detail = "compiler crashed";
    },
    (input) => {
      input.current.cases[0].status = "runtime_error";
    },
    (input) => {
      input.current.cases[0].phase = "execute";
    },
    (input) => {
      input.current.cases[0].expectation = "CompilationError";
      input.catalogue.cases[0].expectation = "CompilationError";
    },
    (input) => {
      input.current.version = "different tool version";
    },
    (input) => {
      input.baseline.tool = "verilator";
    },
  ]) {
    const input = fixture();
    mutate(input);
    input.current.counts = counts(input.current.cases);
    assert.throws(() => check(input));
  }
});

test("checkout-dependent diagnostic padding does not hide actual changes", () => {
  const input = fixture();
  input.baseline.cases[0].detail =
    "compile error\n                   : continuation\n";
  input.current.cases[0].detail = "compile error\r\n    : continuation\r\n";
  assert.deepEqual(check(input).accepted_failures, ["known"]);
  input.current.cases[0].detail = "compile error\n    : changed continuation\n";
  assert.throws(() => check(input));
});

test("truncated, cached, corrupt and incorrectly classified reports fail closed", () => {
  for (const mutate of [
    (input) => {
      input.current.cases.pop();
      input.current.run_counts.fresh = 1;
    },
    (input) => {
      input.current.cases.push(input.current.cases[0]);
    },
    (input) => {
      input.current.cases[0].status = "unknown";
    },
    (input) => {
      input.current.cases[0].reused = true;
    },
    (input) => {
      input.current.incremental = true;
    },
    (input) => {
      input.current.run_counts.reused = 1;
    },
    (input) => {
      input.current.include_ignored = true;
    },
    (input) => {
      input.current.exclude_stronger_than_sv = true;
    },
    (input) => {
      input.catalogue.cases = [];
    },
    (input) => {
      input.catalogue.exclude_stronger_than_sv = true;
    },
    (input) => {
      input.current.cases[0].category = "Changed";
    },
    (input) => {
      input.current.suite = "sv";
    },
    (input) => {
      input.baseline.counts.compile_error = 999;
    },
    (input) => {
      input.baseline.cases = [];
    },
  ]) {
    const input = fixture();
    mutate(input);
    input.current.counts = counts(input.current.cases);
    assert.throws(() => check(input));
  }
  for (const exitStatus of [0, 2, 124, 137, null, undefined]) {
    const input = fixture();
    assert.throws(() =>
      checkExternalSuiteReport(
        input.current,
        input.baseline,
        input.catalogue,
        exitStatus,
        "veryl",
      ),
    );
  }
});

test("every retained baseline accepts only its existing failures", () => {
  for (const suite of ["veryl", "sv"]) {
    for (const tool of ["verilator", "icarus", "xezim"]) {
      const file = `../crates/celox-test-suite/verification/${suite === "sv" ? "sv/" : ""}${tool}.json`;
      const baseline = readVerificationReport(new URL(file, import.meta.url));
      const current = {
        ...structuredClone(baseline),
        suite,
        incremental: false,
        run_counts: { fresh: baseline.cases.length, reused: 0 },
      };
      current.cases.forEach((row) => {
        row.reused = false;
      });
      const catalogue = {
        schema_version: 3,
        exclude_stronger_than_sv: false,
        cases: current.cases,
      };
      const exitStatus = current.cases.some(
        (row) =>
          !["passed", "rejected", "unsupported", "ignored"].includes(
            row.status,
          ),
      )
        ? 1
        : 0;
      const result = checkExternalSuiteReport(
        current,
        baseline,
        catalogue,
        exitStatus,
        suite,
      );
      if (tool === "xezim") {
        // xezim retains its reviewed failures instead of excluding them.
        const failures = current.cases.filter(
          (row) =>
            !["passed", "rejected", "unsupported", "ignored"].includes(
              row.status,
            ),
        ).length;
        assert.equal(result.accepted_failures.length, failures);
      } else if (suite === "sv") {
        assert.deepEqual(
          result.accepted_failures,
          tool === "icarus"
            ? [
                "array_locators::array_locator_unique_class_handles",
                "array_locators::ordering_methods_with_expressions",
                "checkers::compilation_unit_event_and_data",
                "checkers::data_clock_and_disabled_implication",
                "checkers::grouped_clocks_and_type_operands",
                "checkers::module_scope_cover_instances",
                "class::body_parameters_are_local",
                "class::casts_to_class_properties",
                "class::constrained_enumerations_and_randc",
                "class::constrained_randomize_foreach",
                "class::constrained_randomize_rand_arrays",
                "class::constrained_randomize_rand_objects",
                "class::constrained_randomize_selects_of_packed_elements",
                "class::constrained_randomize_shifts",
                "class::constrained_randomize_state_properties",
                "class::container_type_aliases_of_classes",
                "class::enumeration_constants_of_classes",
                "class::failing_casts_evaluate_their_sources",
                "class::fixed_class_handle_array_dimensions",
                "class::fixed_property_index_width",
                "class::fixed_property_negative_bounds",
                "class::foreign_generic_constructor_lexical_scope",
                "class::foreign_generic_declaration_scope_and_equivalent_defaults",
                "class::foreign_generic_in_a_module_with_interface_instances",
                "class::foreign_generic_inherited_constants",
                "class::foreign_generic_multiple_user_classes",
                "class::foreign_generic_nominal_and_nested_types",
                "class::foreign_generic_package_type_static_storage",
                "class::foreign_generic_static_handle_identity",
                "class::foreign_generic_static_state_across_modules",
                "class::foreign_generic_template_of_the_named_package",
                "class::foreign_generic_unit_type_constructor",
                "class::formatting_task_place_outputs",
                "class::generate_scope_enum_type_arguments",
                "class::imported_member_type_dimensions",
                "class::imported_member_type_inheritance",
                "class::members_hide_module_names",
                "class::members_of_call_results",
                "class::method_ranges_of_scope_declarations",
                "class::methods_called_without_parentheses",
                "class::multidimensional_fixed_properties",
                "class::named_aggregate_type_arguments",
                "class::nested_value_selects",
                "class::output_arguments_write_class_properties",
                "class::package_constant_class_defaults",
                "class::package_constant_type_arguments",
                "class::packed_structure_property_members",
                "class::parameter_literals_hide_module_constants",
                "class::parameter_strings_wider_than_a_constant",
                "class::property_assignment_sites",
                "class::property_member_assignment_sites",
                "class::property_member_place_addresses",
                "class::property_place_addresses",
                "class::prototype_formals_inherit_types",
                "class::real_properties",
                "class::scalar_class_handle_dimensions",
                "class::scoped_typedef_handles",
                "class::specialization_static_members_initialize_before_procedures",
                "class::specializations_of_procedural_aggregate_types",
                "class::specializations_of_procedural_constants",
                "class::specialized_scope_typedef_calls",
                "class::specialized_scope_typedef_properties",
                "class::static_initializers_run_once_before_time_zero",
                "class::tagged_members_of_structure_properties",
                "class::type_alias_lexical_scopes",
                "class::type_alias_members",
                "class::type_parameter_imports",
                "class::type_parameter_shadowing",
                "class::virtual_interface_property_waits",
                "class::void_casts_of_class_handles",
                "class::waits_on_instance_properties",
                "class::waits_on_properties_in_package_subroutines",
                "concurrent_assertions::boolean_iff_properties",
                "concurrent_assertions::expect_statements",
                "concurrent_assertions::named_sequence_leading_clock",
                "concurrent_assertions::named_sequences_and_properties",
                "concurrent_assertions::sequence_values_over_sampled_ticks",
                "concurrent_assertions::sequences_over_cycles",
                "concurrent_assertions::subroutine_calls_in_actions",
                "container_formals::selects_of_four_state_container_elements",
                "container_formals::selects_of_reference_container_elements",
                "containers::ambiguous_conditions_of_containers",
                "containers::array_items_in_concatenations",
                "containers::associative_patterns_with_keys",
                "containers::casts_of_dynamic_arrays_to_fixed_size_ones_check_the_size",
                "containers::compound_element_assignments",
                "containers::conditionals_received_by_containers",
                "containers::container_values_are_converted_on_every_path",
                "containers::containers_received_from_any_expression",
                "containers::conversions_before_ambiguous_merges",
                "containers::element_part_selects",
                "containers::fixed_size_arrays_take_dynamic_array_elements",
                "containers::fixed_size_arrays_take_dynamic_arrays_of_any_element_type",
                "containers::fixed_size_arrays_take_wide_dynamic_array_elements",
                "containers::foreach_enumeration_index_methods",
                "containers::foreach_fixed_row_bounds",
                "containers::four_state_container_equality",
                "containers::functions_returning_containers",
                "containers::inner_dimension_out_of_range",
                "containers::inner_dimension_variable_size_is_illegal",
                "containers::inner_fixed_dimension_queries",
                "containers::integral_associative_bounds",
                "containers::integral_associative_bounds_when_empty",
                "containers::multidimensional_fixed_container_elements",
                "containers::multidimensional_fixed_variable_copies",
                "containers::multidimensional_foreach_break",
                "containers::nested_bounded_queues_are_assigned_elementwise",
                "containers::nested_container_foreach",
                "containers::nested_container_foreach_skipped_index",
                "containers::ordering_default_iterator_named_index",
                "containers::ordering_property_receiver_once",
                "containers::ordering_selected_receiver_once",
                "containers::ordering_updates_in_nested_selectors",
                "containers::ordering_wide_and_fixed_keys",
                "containers::ordering_wide_four_state",
                "containers::package_scoped_container_methods",
                "containers::returned_patterns_take_the_result_type",
                "containers::runtime_bit_stream_size",
                "containers::runtime_container_dimension",
                "containers::runtime_container_dimension_out_of_range",
                "containers::string_container_dimension_counts",
                "containers::string_indices_from_calls",
                "containers::untargeted_and_nested_container_merges",
                "containers::wide_associative_keys",
                "containers::wide_associative_keys_with_unknown_bits",
                "containers::wide_signed_associative_keys",
                "containers::wildcard_wide_keys",
                "containers::wildcard_wide_unknown_key",
                "covergroup::arguments_of_new_and_of_sample",
                "covergroup::arrays_of_covergroup_variables",
                "covergroup::automatic_bins_of_a_coverpoint",
                "covergroup::bin_arrays_have_a_bin_for_each_value_or_share_the_values",
                "covergroup::bin_guard_holds_for_the_count",
                "covergroup::bus_transitions_through_a_reference",
                "covergroup::clocked_instances_take_stop_start_and_sample",
                "covergroup::clocking_event_forms_sample_their_occurrences",
                "covergroup::clocking_events_of_nba_updated_clocks_sample_before_the_updates",
                "covergroup::clocking_events_sample_at_each_edge",
                "covergroup::constructed_instances_of_a_divided_clock_sample_before_the_updates",
                "covergroup::constructed_instances_take_stop_start_and_sample",
                "covergroup::constructions_of_declaration_initializers_sample",
                "covergroup::constructor_arguments_set_the_bins",
                "covergroup::coverage_queries_count_bins_by_reference",
                "covergroup::covergroups_at_clocking_block_events",
                "covergroup::coverpoint_guard_skips_the_sample",
                "covergroup::coverpoints_and_crosses_report_their_coverage",
                "covergroup::cross_bins_take_the_cross_products_they_select",
                "covergroup::cross_guards_hold_for_the_count",
                "covergroup::cross_of_variables_has_a_bin_for_each_pair_of_bins",
                "covergroup::cross_retain_auto_bins_removes_the_automatic_bins",
                "covergroup::cross_select_expressions_combine_binsof_conditions",
                "covergroup::default_bin_is_no_bin_of_the_coverage",
                "covergroup::embedded_covergroup_is_constructed_by_new",
                "covergroup::embedded_covergroup_reads_its_class",
                "covergroup::embedded_covergroup_samples_through_a_virtual_interface",
                "covergroup::embedded_covergroups_sample_at_events_of_their_class",
                "covergroup::handles_are_null_until_constructed",
                "covergroup::ignored_and_illegal_cross_products_are_no_bins",
                "covergroup::ignored_values_are_values_of_no_bin",
                "covergroup::illegal_values_are_values_of_no_other_bin",
                "covergroup::instances_of_a_generate_loop_sample_their_own",
                "covergroup::interface_covergroups_bound_into_each_instance",
                "covergroup::interface_covergroups_sample_at_their_clocking_events",
                "covergroup::interface_covergroups_sample_their_instance",
                "covergroup::merged_instances_unite_bins_by_name",
                "covergroup::named_events_sample_their_triggers",
                "covergroup::option_members_read_back_what_is_assigned",
                "covergroup::options_assigned_after_construction_change_the_coverage",
                "covergroup::options_of_a_definition",
                "covergroup::overlapping_transitions_of_the_example_of_19_5_2",
                "covergroup::procedural_constructions_sample_at_their_clocking_events",
                "covergroup::read_strobe_type_option",
                "covergroup::reference_arguments_are_read_at_each_sample",
                "covergroup::reference_arguments_track_their_actuals",
                "covergroup::repetitions_of_transitions",
                "covergroup::sample_arguments_are_the_sampled_values",
                "covergroup::set_expression_is_the_values_of_a_bin",
                "covergroup::shallow_copy_has_no_embedded_covergroup",
                "covergroup::stop_and_start_control_collection",
                "covergroup::tolerance_ranges_of_a_bin",
                "covergroup::transition_arrays_and_ignored_transitions",
                "covergroup::transition_bins_of_the_example_of_19_5_2",
                "covergroup::transition_operands_of_arguments",
                "covergroup::type_options_weigh_the_merged_items",
                "covergroup::value_bins_count_samples",
                "covergroup::wildcard_bins_stand_for_both_values_of_a_bit",
                "covergroup::with_expression_keeps_the_values_of_a_bin",
                "event_nba::event_nba_named_and_edge",
                "event_nba::event_nba_snapshots",
                "event_nba::event_nba_values_and_lifetime",
                "event_nba::mixed_concurrent_tasks",
                "event_nba::mixed_event_updates",
                "event_nba::mixed_wait_and_iff",
                "event_nba::nba_writes_interleave_with_named_event_gates",
                "event_nba::real_counts_in_repeated_event_controls",
                "event_nba::recursive_task_ref_signal_writes",
                "event_nba::recursive_task_signal_writes",
                "event_nba::repeat_samples_qualified_and_derived_signals",
                "event_nba::repeated_queued_triggers",
                "event_nba::triggered_by_edge_and_signal",
                "event_nba::wide_real_counts_in_repeated_event_controls",
                "event_triggers::controlled_nba_trigger_event_lists",
                "event_triggers::controlled_nba_trigger_repeat",
                "event_triggers::controlled_nba_trigger_repeat_unknown",
                "event_triggers::controlled_nba_trigger_wide_delay",
                "event_triggers::controlled_nba_triggers",
                "events::events_of_class_objects",
                "events::triggered_state_lasts_until_time_advances",
                "events::wait_order_actions",
                "events::wait_order_persistent_and_aliases",
                "file_core::string_memory_loads_follow_address_order",
                "file_io::ferror_writes_string_properties_and_elements",
                "file_io::fgets_reports_failure_for_selected_packed_buffers",
                "file_io::fmonitor_tracks_string_changes",
                "floating_point::copies_of_real_array_slices",
                "floating_point::whole_real_arrays_preserve_their_payloads",
                "fork::compound_event_activations_outlive_parent",
                "fork::compound_event_four_state_lsb_edges",
                "fork::compound_event_function_scratch_isolated",
                "fork::compound_event_tracks_result_not_operands",
                "fork_control::function_join_none_automatic_values_outlive_returns",
                "fork_control::function_join_none_calls_in_defaults_need_process_frames",
                "fork_control::function_join_none_children_can_call_timed_tasks",
                "fork_control::function_join_none_event_driven_caller",
                "fork_control::function_join_none_preserves_expression_temporaries",
                "fork_control::function_join_none_retains_child_only_class_handle",
                "fork_control::process_ancestor_kill_preserves_caller_rng",
                "fork_control::process_external_kill_finishes_program",
                "fork_control::process_final_kill_preserves_cleanup",
                "fork_control::process_final_procedures_share_identity_and_rng",
                "fork_control::process_finished_parent_kills_descendants",
                "fork_control::process_handles_index_associative_arrays",
                "fork_control::process_identity_and_status",
                "fork_control::process_mutual_status_waits_advance_to_cancellation",
                "fork_control::process_nested_calls_preserve_level_wait_resume",
                "fork_control::process_program_exit_wakes_sibling_observers",
                "fork_control::process_random_state_and_handles",
                "fork_control::process_resume_after_program_exit_is_noop",
                "fork_control::process_resume_resamples_automatic_event_expression",
                "fork_control::process_self_kill_finishes_program",
                "fork_control::process_self_suspend_and_await",
                "fork_control::process_status_wait_and_disable",
                "fork_control::process_suspend_and_resume_waits",
                "fork_deferred::child_flush_does_not_inherit_parent_reports",
                "fork_deferred::disable_fork_flushes_live_children_only",
                "fork_deferred::four_state_arguments_are_captured_before_child_exit",
                "fork_deferred::reactive_wakeup_preserves_mature_observed_only",
                "fork_deferred::repeated_static_site_keeps_completed_reports",
                "fork_deferred::reused_slot_cannot_flush_completed_reports",
                "fork_deferred::sibling_event_queues_are_independent",
                "fork_deferred::sibling_wait_queues_are_independent",
                "fork_deferred::zero_delay_is_not_a_flush_point",
                "generate::let_scopes_in_generate_blocks",
                "hierarchy::hierarchical_parameter_packed_dimensions",
                "hierarchy::hierarchical_real_parameters",
                "hierarchy::hierarchical_shortreal_parameters",
                "hierarchy::packed_pattern_parameter_arguments_keep_types_and_unknown_bits",
                "hierarchy::packed_pattern_parameter_arguments_preserve_wide_values",
                "hierarchy::packed_pattern_parameters_forward_whole_values",
                "literals::unsized_decimal_literals_wider_than_32_bits_stay_positive",
                "logic_gates::bidirectional_switch_array",
                "logic_gates::bidirectional_switch_control_delay",
                "logic_gates::udp_combinational_array",
                "logic_gates::udp_delayed_array",
                "logic_gates::udp_drive_strength",
                "logic_gates::udp_sequential_array",
                "mailboxes::get_and_bounded_put_block",
                "mailboxes::messages_come_out_in_put_order",
                "mailboxes::strings_and_class_handles",
                "mailboxes::try_methods_do_not_block",
                "operators::let_captures_generate_parameters_and_signals",
                "operators::let_captures_module_signals_in_shadowing_blocks",
                "operators::let_captures_specialized_module_parameters",
                "operators::let_in_subroutines_and_procedural_blocks",
                "operators::one_bit_casts",
                "operators::unbounded_inside_ranges",
                "procedural::disable_block_after_wait_fork",
                "procedural::disable_prefix_named_block",
                "procedural::dpi_exports_leave_subroutines_unchanged",
                "procedural::randcase_in_always_comb",
                "procedural::randcase_weights",
                "references::const_ref_in_a_continuous_assignment",
                "references::const_ref_reads_the_current_value",
                "references::ref_actual_of_an_equivalent_type",
                "references::ref_array_element_index_is_fixed_at_the_call",
                "references::ref_class_property_names_the_object_of_the_call",
                "references::ref_default_and_named_arguments",
                "references::ref_element_after_an_input_in_forked_activations",
                "references::ref_element_select_past_the_element",
                "references::ref_elements_of_concurrent_task_activations",
                "references::ref_fills_caller_queues",
                "references::ref_formals_of_one_actual_alias_each_other",
                "references::ref_property_forwarded_to_output_and_inout",
                "references::ref_property_of_this",
                "references::ref_replaces_a_class_handle",
                "references::ref_static_class_properties",
                "references::ref_task_keeps_a_property_while_suspended",
                "references::ref_task_keeps_the_reference_while_suspended",
                "references::ref_writes_are_seen_before_the_return",
                "scan::sscanf_byte_sequences_and_properties",
                "scan::sscanf_class_property_outputs",
                "scan::sscanf_fixed_byte_array_words",
                "scan::sscanf_four_state_strength_fields",
                "scan::sscanf_hierarchical_path",
                "scan::sscanf_inputs_before_property_outputs",
                "scan::sscanf_selected_byte_rows",
                "scan::sscanf_selected_strings",
                "scan::sscanf_strength_fields",
                "scan::sscanf_string_and_packed_fields",
                "scan::sscanf_subroutine_scope",
                "scan::sscanf_unformatted_four_state_vectors",
                "scan::sscanf_unpacked_byte_sequences",
                "semaphores::get_waits_until_enough_keys_are_put",
                "semaphores::one_key_admits_one_process_at_a_time",
                "semaphores::try_get_takes_only_available_keys",
                "specparam_imports::assignment_pattern_keys",
                "specparams::conditional_module_path_selection",
                "specparams::conditional_module_path_unknown_guard",
                "specparams::isolated_specify_blocks",
                "specparams::local_enumerators_shadow_later_specparam",
                "specparams::module_path_cancelled_leading_edge",
                "specparams::module_path_four_state",
                "specparams::module_path_inertial",
                "specparams::module_path_rounding",
                "specparams::module_path_transition_tables",
                "specparams::reject_assignment_to_instance_parameter",
                "specparams::reject_block_declaration_range",
                "specparams::reject_declaration_range",
                "specparams::reject_defparam_override",
                "specparams::reject_forward_module_specparam_in_specify",
                "specparams::reject_forward_usage",
                "specparams::reject_instance_override",
                "specparams::reject_internal_module_path_source",
                "specparams::reject_module_path_delay_count",
                "specparams::reject_nonconstant_mintypmax_arm",
                "specparams::reject_other_block_reference",
                "specparams::reject_parameter_dependency",
                "specparams::reject_procedural_write",
                "specparams::scalar_module_paths",
                "string::current_string_array_queries",
                "string::current_string_array_queries_invalid_dimension",
                "string::fixed_array_bit_stream_size",
                "string::fixed_array_bit_stream_size_conditional",
                "string::fixed_string_array_inside",
                "string::fixed_string_subarray_inside",
                "string::foreach_iterates_the_characters",
                "string::runtime_bit_stream_size",
                "string::string_inside_ranges",
                "string::string_inside_ranges_combinational",
                "string_format::byte_array_class_property_as_runtime_format",
                "string_format::byte_arrays_as_runtime_format_strings",
                "string_format::format_to_byte_array_class_properties",
                "string_format::format_to_dynamic_byte_arrays_and_queues",
                "string_format::format_to_fixed_byte_arrays",
                "string_format::formatted_output_keeps_nul_bytes",
                "string_format::formatted_strings_into_integral_outputs",
                "string_format::packed_binary_output_words",
                "string_format::pattern_format_enums",
                "string_format::pattern_format_structure_containers",
                "string_format::pattern_format_structure_values",
                "synthesizable::fixed_array_inside_constant",
                "synthesizable::fixed_array_inside_membership",
                "synthesizable::fixed_array_inside_wildcard",
                "synthesizable::fixed_subarray_inside_membership",
                "system_functions::casts_address_destinations_as_assignments",
                "system_functions::casts_between_numeric_types",
                "system_functions::casts_evaluate_destination_operands_once",
                "system_functions::casts_of_comparisons_and_cast_results",
                "system_functions::casts_of_constants_to_enumerated_types",
                "system_functions::casts_of_members_of_specialized_structures",
                "system_functions::casts_through_struct_members_and_string_keys",
                "system_functions::casts_to_enumerated_types",
                "system_functions::casts_to_enumerated_types_check_whole_values",
                "system_functions::casts_to_enumerated_types_reject_class_handles",
                "system_functions::casts_to_enumerated_types_reject_unknown_bits",
                "system_functions::casts_to_enumerated_types_size_sources_by_themselves",
                "system_functions::coverage_selectors_and_database_names",
                "system_functions::coverage_without_instrumentation",
                "system_functions::fixed_string_array_missing_dimensions",
                "system_functions::fixed_string_array_query_dimensions",
                "system_functions::fixed_string_array_rejects_inner_dimension",
                "system_functions::real_array_function_bounds",
                "system_functions::real_array_query_dimensions",
                "system_functions::size_returns_unknown_for_runtime_dimension_outside_range",
                "system_functions::size_selects_runtime_dimension",
                "system_functions::wide_enumerated_types",
                "tagged_unions::casts_ports_and_registers",
                "tagged_unions::conditional_struct_payload",
                "tagged_unions::constructors_and_checked_members",
                "tagged_unions::default_arguments",
                "tagged_unions::factory_and_union_arguments",
                "tagged_unions::nested_and_void_constructors",
                "tagged_unions::wide_four_state_payload",
                "tagged_unions::writable_system_arguments",
                "tagged_unions::writable_task_arguments",
                "timing::blocking_intra_assignment_real_string",
                "timing::blocking_intra_assignment_wide_repeat",
                "timing::delayed_mixed_state_concatenation",
                "timing::final_procedure_output_survives_program_completion",
                "timing::gate_array_independent_pending_transitions",
                "timing::monitor_reports_changes_of_expression_arguments",
                "timing::nonblocking_intra_assignment_real_string",
                "timing::nonblocking_variable_delay_unknown",
                "timing::static_formals_of_package_tasks",
                "timing::vector_transition_delays",
                "types::chandles_hold_null_and_copies",
                "types::enum_methods_on_packed_array_elements",
                "types::fixed_chandle_arrays",
                "types::local_typedefs",
                "types::ranged_enum_large_suffix",
                "types::type_operator",
                "types::unpacked_array_assignments_through_selects_and_calls",
                "unions::packed_mixed_state",
                "unions::packed_union_as_pattern_element",
                "unions::packed_union_tagged_pattern_elements",
                "unions::rejects_packed_union_as_pattern_target",
                "unions::soft_overlay",
                "unions::soft_signed_ports",
                "unions::soft_wide_four_state",
                "unpacked_structs::conditional_bit_stream_size",
                "unpacked_structs::dynamic_string_records_to_fixed_arrays",
                "unpacked_structs::fixed_string_record_array",
                "unpacked_structs::fixed_string_record_array_formals",
                "unpacked_structs::fixed_string_records_to_dynamic_arrays",
                "unpacked_structs::real_member_class_property",
                "unpacked_structs::real_member_format",
                "unpacked_structs::real_member_nonblocking_copy",
                "unpacked_structs::real_member_port_patterns",
                "unpacked_structs::real_member_property_references",
                "unpacked_structs::real_member_subroutine",
                "unpacked_structs::real_members_copy_and_patterns",
                "unpacked_structs::record_array_bit_stream_size",
                "unpacked_structs::runtime_bit_stream_size",
                "unpacked_structs::structure_array_dimensions",
                "unpacked_structs::structure_dimension_bounds",
                "virtual_interfaces::unit_import_package_variables",
              ]
            : [
                "checkers::compilation_unit_event_and_data",
                "checkers::grouped_clocks_and_type_operands",
                "checkers::module_scope_cover_instances",
                "class::constrained_enumerations_and_randc",
                "class::constrained_randomize_rand_objects",
                "class::failing_casts_evaluate_their_sources",
                "class::fixed_property_negative_bounds",
                "class::foreign_generic_constructor_lexical_scope",
                "class::foreign_generic_declaration_scope_and_equivalent_defaults",
                "class::foreign_generic_inherited_constants",
                "class::foreign_generic_nominal_and_nested_types",
                "class::generate_scope_enum_type_arguments",
                "class::specializations_of_procedural_aggregate_types",
                "class::tagged_members_of_structure_properties",
                "class::waits_on_instance_properties",
                "concurrent_assertions::expect_statements",
                "concurrent_assertions::named_sequence_leading_clock",
                "concurrent_assertions::named_sequences_and_properties",
                "concurrent_assertions::sequence_values_over_sampled_ticks",
                "concurrent_assertions::sequences_over_cycles",
                "concurrent_assertions::subroutine_calls_in_actions",
                "containers::casts_of_dynamic_arrays_to_fixed_size_ones_check_the_size",
                "containers::containers_received_from_any_expression",
                "containers::fixed_size_arrays_take_dynamic_array_elements",
                "containers::fixed_size_arrays_take_dynamic_arrays_of_any_element_type",
                "containers::fixed_size_arrays_take_wide_dynamic_array_elements",
                "containers::inner_dimension_variable_size_is_illegal",
                "containers::inner_fixed_dimension_queries",
                "containers::integral_associative_bounds",
                "containers::multidimensional_fixed_variable_copies",
                "containers::nested_container_foreach_skipped_index",
                "containers::ordering_default_iterator_named_index",
                "containers::ordering_property_receiver_once",
                "containers::ordering_wide_and_fixed_keys",
                "containers::runtime_bit_stream_size",
                "containers::runtime_container_dimension",
                "containers::wildcard_wide_keys",
                "covergroup::bin_arrays_have_a_bin_for_each_value_or_share_the_values",
                "covergroup::bus_transitions_through_a_reference",
                "covergroup::clocked_instances_take_stop_start_and_sample",
                "covergroup::clocking_event_forms_sample_their_occurrences",
                "covergroup::clocking_events_sample_at_each_edge",
                "covergroup::constructed_instances_of_a_divided_clock_sample_before_the_updates",
                "covergroup::constructed_instances_take_stop_start_and_sample",
                "covergroup::constructions_of_declaration_initializers_sample",
                "covergroup::constructor_arguments_set_the_bins",
                "covergroup::coverage_queries_count_bins_by_reference",
                "covergroup::coverpoints_and_crosses_report_their_coverage",
                "covergroup::cross_of_variables_has_a_bin_for_each_pair_of_bins",
                "covergroup::cross_retain_auto_bins_removes_the_automatic_bins",
                "covergroup::cross_select_expressions_combine_binsof_conditions",
                "covergroup::embedded_covergroup_samples_through_a_virtual_interface",
                "covergroup::embedded_covergroups_sample_at_events_of_their_class",
                "covergroup::ignored_and_illegal_cross_products_are_no_bins",
                "covergroup::instances_of_a_generate_loop_sample_their_own",
                "covergroup::interface_covergroups_sample_at_their_clocking_events",
                "covergroup::interface_covergroups_sample_their_instance",
                "covergroup::merged_instances_unite_bins_by_name",
                "covergroup::named_events_sample_their_triggers",
                "covergroup::option_members_read_back_what_is_assigned",
                "covergroup::options_assigned_after_construction_change_the_coverage",
                "covergroup::overlapping_transitions_of_the_example_of_19_5_2",
                "covergroup::procedural_constructions_sample_at_their_clocking_events",
                "covergroup::read_strobe_type_option",
                "covergroup::reference_arguments_are_read_at_each_sample",
                "covergroup::reference_arguments_track_their_actuals",
                "covergroup::repetitions_of_transitions",
                "covergroup::set_expression_is_the_values_of_a_bin",
                "covergroup::shallow_copy_has_no_embedded_covergroup",
                "covergroup::stop_and_start_control_collection",
                "covergroup::tolerance_ranges_of_a_bin",
                "covergroup::transition_arrays_and_ignored_transitions",
                "covergroup::transition_bins_of_the_example_of_19_5_2",
                "covergroup::transition_operands_of_arguments",
                "covergroup::type_options_weigh_the_merged_items",
                "event_nba::event_nba_issue_order",
                "event_nba::event_nba_named_and_edge",
                "event_nba::event_nba_snapshots",
                "event_nba::event_nba_values_and_lifetime",
                "event_nba::mixed_concurrent_tasks",
                "event_nba::mixed_event_updates",
                "event_nba::mixed_wait_and_iff",
                "event_nba::nba_writes_interleave_with_named_event_gates",
                "event_nba::real_counts_in_repeated_event_controls",
                "event_nba::recursive_task_ref_signal_writes",
                "event_nba::recursive_task_signal_writes",
                "event_nba::repeat_counts_each_nba_signal_write",
                "event_nba::repeat_counts_each_signal_write",
                "event_nba::repeat_samples_qualified_and_derived_signals",
                "event_nba::repeated_queued_triggers",
                "event_nba::triggered_by_edge_and_signal",
                "event_nba::wide_real_counts_in_repeated_event_controls",
                "event_triggers::controlled_nba_trigger_event_lists",
                "event_triggers::controlled_nba_trigger_repeat",
                "event_triggers::controlled_nba_trigger_wide_delay",
                "event_triggers::controlled_nba_triggers",
                "events::wait_order_actions",
                "events::wait_order_persistent_and_aliases",
                "file_core::string_memory_loads_follow_address_order",
                "file_io::ferror_writes_string_properties_and_elements",
                "floating_point::copies_of_real_array_slices",
                "floating_point::whole_real_arrays_preserve_their_payloads",
                "fork::compound_event_activations_outlive_parent",
                "fork_control::process_ancestor_kill_preserves_caller_rng",
                "fork_control::process_external_kill_finishes_program",
                "fork_control::process_finished_parent_kills_descendants",
                "fork_control::process_mutual_status_waits_advance_to_cancellation",
                "fork_control::process_nested_calls_preserve_level_wait_resume",
                "fork_control::process_program_exit_wakes_sibling_observers",
                "fork_control::process_resume_after_program_exit_is_noop",
                "fork_control::process_resume_resamples_automatic_event_expression",
                "fork_control::process_self_kill_finishes_program",
                "fork_control::process_self_suspend_and_await",
                "fork_control::process_status_wait_and_disable",
                "fork_control::process_suspend_and_resume_waits",
                "fork_deferred::disable_fork_flushes_live_children_only",
                "fork_deferred::reactive_wakeup_preserves_mature_observed_only",
                "fork_deferred::repeated_static_site_keeps_completed_reports",
                "fork_deferred::reused_slot_cannot_flush_completed_reports",
                "fork_deferred::sibling_event_queues_are_independent",
                "fork_deferred::sibling_wait_queues_are_independent",
                "hierarchy::hierarchical_shortreal_parameters",
                "hierarchy::reads_parameters_of_generated_blocks",
                "literals::unsized_decimal_literals_wider_than_32_bits_stay_positive",
                "logic_gates::bidirectional_switch_generated_bus",
                "logic_gates::pull_sources_and_drive_strength",
                "logic_gates::udp_delayed_array",
                "net_strengths::two_state_drivers_of_different_strengths",
                "operators::let_captures_module_signals_in_shadowing_blocks",
                "operators::let_captures_specialized_module_parameters",
                "operators::parameter_reduction_rejects_real",
                "operators::two_state_case_equality_compares_literal_structure",
                "operators::two_state_case_equality_keeps_unknown_expression_bits",
                "operators::two_state_case_equality_preserves_conditional_unknowns",
                "operators::two_state_case_equality_preserves_unknown_literals",
                "operators::unbounded_inside_ranges",
                "procedural::disable_block_in_concurrent_task",
                "procedural::disable_module_qualified_suspended_block",
                "references::ref_actual_of_an_equivalent_type",
                "references::ref_array_element_index_is_fixed_at_the_call",
                "references::ref_class_property_names_the_object_of_the_call",
                "scan::sscanf_byte_sequences_and_properties",
                "scan::sscanf_fixed_byte_array_words",
                "scan::sscanf_hierarchical_path",
                "scan::sscanf_selected_byte_rows",
                "scan::sscanf_strength_fields",
                "scan::sscanf_string_and_packed_fields",
                "scan::sscanf_subroutine_scope",
                "scan::sscanf_time_format_and_scope",
                "scan::sscanf_timeformat_rounding",
                "scan::sscanf_unpacked_byte_sequences",
                "specparam_imports::assignment_pattern_keys",
                "specparam_imports::procedural_shadowing",
                "specparams::conditional_module_path_selection",
                "specparams::expression_ranges",
                "specparams::isolated_specify_blocks",
                "specparams::local_enumerators_shadow_later_specparam",
                "specparams::module_body_timing_constants",
                "specparams::module_path_inertial",
                "specparams::module_path_rounding",
                "specparams::real_and_mintypmax",
                "specparams::reject_assignment_to_instance_parameter",
                "specparams::reject_block_declaration_range",
                "specparams::reject_declaration_range",
                "specparams::reject_defparam_override",
                "specparams::reject_duplicate_block_constant",
                "specparams::reject_forward_module_specparam_in_specify",
                "specparams::reject_forward_usage",
                "specparams::reject_instance_override",
                "specparams::reject_internal_module_path_source",
                "specparams::reject_module_path_delay_count",
                "specparams::reject_nonconstant_mintypmax_arm",
                "specparams::reject_other_block_reference",
                "specparams::reject_parameter_dependency",
                "specparams::reject_procedural_write",
                "specparams::scalar_module_paths",
                "specparams::shadowed_uses",
                "stochastic_queues::fifo_lifo_and_status",
                "stochastic_queues::statistics_follow_simulation_time",
                "string::current_string_array_queries",
                "string::fixed_array_bit_stream_size",
                "string::fixed_string_array_inside",
                "string::fixed_string_subarray_inside",
                "string::string_inside_ranges",
                "string_format::byte_array_class_property_as_runtime_format",
                "string_format::byte_arrays_as_runtime_format_strings",
                "string_format::display_empty_arguments_and_later_formats",
                "string_format::format_to_byte_array_class_properties",
                "string_format::format_to_dynamic_byte_arrays_and_queues",
                "string_format::format_to_fixed_byte_arrays",
                "string_format::formatted_output_keeps_nul_bytes",
                "string_format::formatted_strings_into_integral_outputs",
                "synthesizable::fixed_array_inside_constant",
                "synthesizable::fixed_array_inside_membership",
                "synthesizable::fixed_subarray_inside_membership",
                "system_functions::casts_evaluate_destination_operands_once",
                "system_functions::casts_to_enumerated_types",
                "system_functions::casts_to_enumerated_types_reject_class_handles",
                "system_functions::casts_to_enumerated_types_size_sources_by_themselves",
                "system_functions::coverage_selectors_and_database_names",
                "system_functions::coverage_without_instrumentation",
                "system_functions::fixed_string_array_query_dimensions",
                "system_functions::fixed_string_array_rejects_inner_dimension",
                "system_functions::wide_enumerated_types",
                "tagged_unions::conditional_struct_payload",
                "tagged_unions::constructors_and_checked_members",
                "tagged_unions::default_arguments",
                "tagged_unions::factory_and_union_arguments",
                "tagged_unions::nested_and_void_constructors",
                "tagged_unions::writable_system_arguments",
                "tagged_unions::writable_task_arguments",
                "timing::blocking_intra_assignment_concatenation",
                "timing::blocking_intra_assignment_real_string",
                "timing::delayed_concatenated_outputs",
                "timing::final_procedure_output_survives_program_completion",
                "timing::fractional_transition_delays",
                "timing::gate_array_independent_pending_transitions",
                "timing::monitor_reports_changes_of_expression_arguments",
                "timing::nonblocking_variable_delay",
                "types::ranged_enum_large_suffix",
                "types::ranged_enum_reject_negative_bound",
                "types::ranged_enum_reject_unknown_bound",
                "types::ranged_enum_reject_zero_count",
                "types::type_operator",
                "unions::packed_union_tagged_pattern_elements",
                "unions::rejects_packed_union_as_pattern_target",
                "unpacked_structs::dynamic_string_records_to_fixed_arrays",
                "unpacked_structs::fixed_string_record_array",
                "unpacked_structs::fixed_string_record_array_formals",
                "unpacked_structs::fixed_string_records_to_dynamic_arrays",
                "unpacked_structs::real_members_copy_and_patterns",
                "unpacked_structs::record_array_bit_stream_size",
                "unpacked_structs::reference_formal_handles_survive_heap_collections",
                "unpacked_structs::reference_formals",
                "unpacked_structs::runtime_bit_stream_size",
                "unpacked_structs::structure_array_dimensions",
              ],
        );
      } else {
        assert.equal(result.accepted_failures.length, tool === "icarus" ? 12 : 3);
      }
    }
  }
});
