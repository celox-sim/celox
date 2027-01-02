"""Check the optimizer theorems and their correspondence with Rust rewrite arms."""

import argparse
import os
import re
import subprocess
import tempfile
from collections import deque
from concurrent.futures import FIRST_COMPLETED, ProcessPoolExecutor, ThreadPoolExecutor, wait
from graphlib import TopologicalSorter
from pathlib import Path

from project_rules import OriginalRules, from_source, project
from store_rules import overlap_predicate, state_reads_name
from gvn_rules import commutative
from typed_rules import body, compile_mir
import process_rules
import builder_rules
import cofactor_rules
import x86_bound_rules
import sir_layout_alias_rules
import sir_late_join_rules
import sir_late_updates_rules
import sir_pass_calls_rules
import sir_late_lanes_rules
import sir_scatter_driver_rules
import sir_scatter_prune_rules
import sir_scatter_apply_rules
import sir_scatter_plan_rules
import sir_low_slice_rules
import sir_selector_rules
import sir_exact_rules
import sir_scatter_build_rules
import sir_peel_rules
import sir_scatter_rules
import sir_register_rules
import sir_working_rules
import sir_undefined_rules
import sir_parallel_edit_rules
import sir_call_rules
import sir_parallel_rules
import sir_lane_rules
import sir_event_merge_rules
import sir_hazard_range_rules
import sir_endpoint_rules
import sir_hazard_rules
import sir_unified_rules
import sir_pending_rules
import sir_cache_rules
import sir_runner_rules
import sir_sparse_rules
import x86_frame_rules
import array_search_rules
import block_rules
import split_rules
import forwarding_rules
import segment_rules
import partial_rules
import working_rules
import operand_rules
import compact_rules
import path_rules
import motion_rules
import local_rules
import concat_rules
import concat_merge_rules
import x86_facts_rules

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
MODULES = {
    "X86Zero": ["self_test", "dword_result", "preserve_zero", "narrow_counterexample"],
    "Program": ["program_sound"],
    "SirMux": ["foldMux_sound"],
    "SirParity": ["xor_chain_sound"],
    "SirExtract": ["extract_sound"],
    "SirPipeline": ["pipeline_sound"],
    "SirTrace": [
        "eval_complete", "eval_sound", "finished_unique", "simulation_sound", "divergence_iff", "silent",
    ],
    "SirExecution": ["load_bit", "load_store"],
    "SirExamples": ["two_state_imm", "loaded_word", "loop_diverges", "rejects_bad_mux"],
    "SvSpec": ["two_idempotent"],
    "SvValues": ["decode_encode", "encode_decode", "canonical_sound", "immediate_sound", "resize_sound"],
    "SvOperators": [
        "xor_sound", "parity_sound", "field_sound", "truth_sound", "conditional_sound", "direct_mux_iff",
        "shared_z_counterexample",
    ],
    "X86Predicate": [
        "low_byte_sound", "movzx_sound", "full_test_counterexample", "clean_setcc", "masked_byte",
        "extended_byte",
    ],
    "MirIdentity": ["identities_sound", "mov32_required"],
    "MirDce": ["mark_least", "mark_sound", "dce_sound", "dce_fixed"],
    "MirPipeline": ["pipeline_sound"],
    "MirArithmetic": ["same", "flag_le", "log_index", "fallback", "fill"],
    "MirKnownBits": [
        "any", "exact_value", "refined", "joined", "agree", "bounds", "determined", "all_zero",
        "test_of_truth", "bool_value", "trunc", "limited", "inv", "and_ok", "or_ok", "xor_ok", "impossible",
        "between", "monotone", "computed", "carry_eq", "fixed_sum", "sum", "difference", "trailing",
        "trailing_dvd", "agrees_low", "delta", "power", "residue", "same_low", "low_bit", "high_bit",
        "high_zero", "product", "flip", "biased", "ordered", "bound", "interval_ok", "range_ok",
    ],
    "MirNativeFoldModel": [
        "conflict_ok", "for_flag", "comparison", "left", "right", "shift_ok", "low_zeros", "move_add",
        "move_mul", "shifted_eq", "move_shl", "count_lt", "count_sub", "range",
    ],
    "MirVisitor": ["valid_fields", "fold_fields", "rewritten", "complete"],
    "SirLattice": ["keeps", "decreases", "upper"],
    "SirPieces": ["made", "kept"],
    "Projected": [
        "arm64_eq", "x86_eq", "select_eq", "mux_eq", "extract_guard", "parity_guard", "compare_eq",
        "inverted_eq", "signed32_eq", "multiply_eq", "low_eq", "remove_mask", "fold_pair", "x86_pair",
        "x86_test", "x86_scan", "alg_masks", "alg_masks32", "alg_add32", "alg_store", "alg_restore",
        "alg_select", "kb_constant", "kb_truncate", "kb_join", "kb_not", "kb_and", "kb_or", "kb_xor",
        "kb_add", "kb_sub", "kb_mul", "kb_shl", "kb_shr", "kb_refine", "kb_truth", "kb_value", "kb_exact",
        "kb_conflict", "kb_order", "kb_interval", "kb_compare", "kb_binary", "kb_imm", "kb_scale",
        "kb_query", "kb_scan", "kb_unknown_condition", "kb_guard", "kb_arm", "component_count",
        "component_parent", "component_skip", "component_tree", "component_meet", "component_short",
        "component_alloc", "component_split", "component_move", "cse_key", "cse_distance", "cse_move",
        "arm_find", "arm_clear", "arm_cover", "arm_read", "arm_window", "arm_move", "arm_field", "arm_zero",
        "arm_unique", "arm_fits", "arm_within", "arm_adjust", "sccp_join", "sccp_truth", "sccp_cancel",
        "sccp_entry", "sccp_imm", "sccp_unary", "sccp_binary", "sccp_jump", "positive_one",
        "proves_equality", "same_width", "edge_dominates", "algebraic_id", "self_id", "neutral_id",
        "unshift_id", "keep_and", "known_self", "self_cmp", "controls_iff", "zero_product",
        "commutative_table", "order_independent", "gvn_binary", "gvn_mux", "skip_mask_analysis", "wide_load",
        "two_state_load", "two_state_call", "two_state_division", "plane_seed", "divisor_seed", "plane_need",
        "initial_unknown", "equal_edge", "wildcard_right", "case_present", "load_planes", "field_inside",
        "field_ident", "fields_begin", "fields_end", "fields_keep", "reject_pair", "pair_op",
        "original_planes", "can_read", "adjacent_fields", "combined_width", "beyond_width", "merged_planes",
        "splits_element", "emit_run", "merged_slice", "use_packed", "merged_width", "local_arg",
        "local_param", "local_dest", "local_merge", "local_store", "join_use", "join_foreign", "join_late",
        "join_kind", "join_load_barrier", "path_id", "path_conflict", "path_kind", "path_seed", "path_entry",
        "path_survives", "path_record", "path_predicate", "path_read", "path_query", "path_diff", "path_arg",
        "bypass_entry", "bypass_incoming", "bypass_take", "bypass_outside", "bypass_cycle", "bypass_type",
        "if_eligible", "if_plain", "if_conflict", "if_reject", "if_arguments", "if_values", "rhs_immediate",
        "lhs_immediate", "below_eq", "normalize_eq", "invert_use", "record_shift", "x_scale", "x_can_scale",
        "x_disp", "sink_window", "sink_base", "sink_move", "sink_changed", "sink_swap", "compact_mark",
        "compact_zero", "compact_next", "compact_skip", "compact_drop", "compact_keep", "flag_condition",
        "operand_layout", "cfg_eligible", "cfg_break", "cfg_insert", "cfg_retain", "cfg_pair", "cfg_table",
        "x_sign32", "x_store_mask", "x_update_mask", "x_decrement", "x_prune", "x_unique", "x_flags",
        "x_store_or", "x_reject", "x_and_fits", "x_shift_fits", "x_adjusted", "armKeep_eq",
        "x86Candidate_eq", "x86Keep_eq", "phi_policy", "mark_policy", "sirKeep_eq", "seedParams_eq",
        "dropBlock_eq", "branch_uses", "memory_targets", "fuse_uses", "fuse_values", "copy_zero",
        "copy_bound", "compress_key", "publication_guard", "covers_nil", "covers_step", "commit_part",
        "exclusive_step", "piece_read", "piece_eq", "piece_contains", "piece_left", "piece_right",
        "piece_whole", "piece_order", "forward_planes", "previous_store", "covers_load", "or_alias",
        "copy_ident", "copy_mux", "stop_alias", "interp_and", "reduce_logic", "arm_and_mask", "x86_and_mask",
        "working_key", "working_overlap", "working_covers", "working_keep", "next_id", "retry_id",
        "concat_source", "alias_eq", "seal_eq", "coalescible_eq", "barrier_eq", "access_overlaps",
        "store_reads", "store_keep", "can_redirect", "copy_removed", "phi_control", "phi_eligible",
        "phi_width", "phi_sense", "phi_member", "phi_combine", "segment_write", "segment_read",
        "segment_clip", "process_order", "cfg_order", "cfg_again", "cfg_finish", "hoist_targets",
        "hoist_shared", "hoist_pair", "hoist_barrier", "hoist_remove", "add_initial_simplification_order",
        "add_if_conversion_order", "add_memory_lowering_order", "add_packed_recovery_order",
        "fused_ff_order", "fused_comb_ff_order", "fused_comb_ff_late_order", "fused_ff_post_order",
        "eval_only_order", "apply_only_order", "function_order", "combinational_order", "block_local_order",
        "cache_origin", "cache_load", "cache_commit", "cache_slice", "block_order", "split_target",
        "split_source", "split_size", "split_new", "split_barrier", "split_lo", "split_hi", "split_next",
        "shift_chain", "shift_cancel_right", "shift_cancel_left", "shift_exclusive", "indexed_domain",
        "indexed_bound", "indexed_lane", "indexed_element", "indexed_exit", "region_arms", "region_targets",
        "case_stage", "case_omit", "case_limit", "case_domain", "case_default", "count_minimum",
        "count_width", "count_rows", "array_size", "array_lane", "array_scan", "array_next",
        "array_decrement", "array_answer", "circular_allowed", "circular_mask", "circular_shift",
        "circular_extract", "circular_first", "circular_narrow", "circular_found", "circular_empty",
        "dedup_pair", "dedup_operand", "dedup_keep", "bound_flag", "bound_mask", "bound_and", "bound_select",
        "bound_boolean", "bound_shift", "bound_reads", "selected_arm", "selected_value", "selected_input",
        "clone_binding", "shared_zero", "frame_relative", "frame_uses", "frame_base", "frame_operand",
        "sparse_single", "sparse_src", "sparse_dst", "sparse_remove", "sparse_keep", "sparse_block",
        "sparse_name", "sparse_entry", "sparse_transition", "sparse_fromInputs", "sparse_disabled",
        "runner_transitionBuilder", "runner_inputBuilder", "runner_lateBuilder", "runner_postBuilder",
        "runner_observeBuilder", "runner_sampleBuilder", "runner_publishBuilder", "runner_processBuilder",
        "runner_functionBuilder", "runner_first", "runner_second", "runner_readEntry", "runner_writeEntry",
        "runner_sinking", "runner_forwarding", "runner_compare", "runner_op", "runner_lateEntry",
        "grouping_shape", "grouping_hash", "grouping_body", "grouping_chunk", "grouping_skip",
        "pending_track", "pending_unseen", "pending_stable", "pending_published", "pending_working",
        "pending_triggers", "pending_sites", "pending_pure", "pending_moved", "pending_still",
        "unified_pending", "unified_count", "unified_sink", "unified_inline", "unified_first",
        "unified_last", "hazard_span", "hazard_initial", "hazard_staged", "hazard_sparse",
        "hazard_published", "hazard_called", "hazard_unknown", "hazard_missing", "hazard_union",
        "hazard_accumulate", "hazard_changed", "endpoint_inputs", "endpoint_staged", "endpoint_committed",
        "endpoint_omit", "endpoint_count", "endpoint_empty", "endpoint_first", "endpoint_last",
        "coalesce_discard", "coalesce_key", "coalesce_touch", "coalesce_combine", "coalesce_stop",
        "coalesce_left", "coalesce_right", "merge_singleton", "merge_highest", "merge_bound", "merge_final",
        "merge_following", "merge_first", "lanes_observe", "lanes_initial", "lanes_evaluate", "lanes_later",
        "lanes_publish", "window_length", "window_error", "window_call", "window_lower", "window_default",
        "window_upper", "window_end", "window_empty", "window_opaque", "window_count", "window_scan_left",
        "window_scan_right", "window_uses", "window_left", "window_right", "window_offset", "window_dest",
        "window_same", "window_last", "window_once", "window_number", "window_unique", "window_pairs",
        "window_remaining", "window_evaluation", "window_application", "lane_call", "lane_kernel",
        "lane_fatal", "edit_dense", "edit_sparse", "edit_same", "edit_region", "edit_keep", "edit_other",
        "undef_inputs", "undef_span", "undef_initial", "undef_reads", "undef_whole", "undef_limit",
        "undef_store", "undef_source", "undef_destination", "undef_same", "undef_defined", "undef_visit",
        "undef_empty", "undef_merge", "undef_combine", "undef_changed", "working_full", "working_call",
        "working_allowed", "working_foreign", "working_seed", "working_publish", "working_flush",
        "working_start", "working_read", "working_sparse_read", "working_public", "working_write",
        "working_sparse_write", "working_eligible", "working_keep_seed", "working_keep_publish",
        "working_remove", "working_redirect", "working_retain", "relocate_base", "relocate_op",
        "relocate_binary", "relocate_unary", "relocate_slice", "relocate_mux", "relocate_binary_def",
        "relocate_unary_def", "relocate_slice_def", "relocate_mux_def", "relocate_capture",
        "relocate_packed", "relocate_dynamic", "scatter_byte_min", "scatter_byte_max", "scatter_byte_size",
        "scatter_half_min", "scatter_half_max", "scatter_half_size", "scatter_word_min", "scatter_word_max",
        "scatter_word_size", "scatter_wide_min", "scatter_wide_max", "scatter_wide_size", "scatter_scale",
        "scatter_origin", "scatter_divisor", "scatter_extent", "scatter_inclusive", "peel_width",
        "peel_limit", "peel_stop", "peel_shift", "peel_from", "peel_count", "peel_zero", "peel_rest",
        "peel_upper", "peel_lane", "peel_base", "peel_stride", "peel_intra", "peel_start", "peel_extend",
        "peel_overflow", "peel_boundary", "build_fresh", "build_base", "build_width", "build_direct",
        "build_size", "build_sign", "build_extend", "build_scalar", "build_array", "build_unit",
        "build_multiply", "build_origin", "build_direction", "build_plus", "build_minus", "build_skip",
        "build_units", "build_order", "build_increase", "build_decrease", "build_zero", "build_low",
        "build_lower", "build_high", "build_upper", "build_exact", "build_lane", "build_bias",
        "build_stride", "build_intra", "build_conditional", "build_gate", "exactEval_shr", "exactEval_fits",
        "exactEval_mask", "exactEval_minus", "exactEval_root", "exactEval_parent", "exactEval_child",
        "exactEval_width", "exactEval_clear", "exactEval_literal", "exactEval_mode", "exactEval_slice",
        "exactEval_shift", "exactEval_join", "exactEval_output", "exactEval_payload", "selector_op",
        "selector_result", "selector_compare", "selector_same", "selector_root", "selector_high",
        "selector_total", "selector_length", "selector_unknown", "selector_slice", "selector_source",
        "selector_nonzero", "selector_extent", "selector_fit", "sliceMatch_base", "sliceMatch_match",
        "sliceMatch_direct", "sliceMatch_initial", "sliceMatch_range", "sliceMatch_size", "sliceMatch_slice",
        "sliceMatch_shift", "sliceMatch_distance", "sliceMatch_mask", "sliceMatch_align", "sliceMatch_merge",
        "sliceMatch_test", "sliceMatch_finish", "sliceMatch_ones", "scatterPlan_effects",
        "scatterPlan_capture", "scatterPlan_zero", "scatterPlan_index", "scatterPlan_start",
        "scatterPlan_width", "scatterPlan_packed", "scatterPlan_trigger", "scatterPlan_observer",
        "scatterPlan_sameBlock", "scatterPlan_order", "scatterPlan_minParts", "scatterPlan_nonzero",
        "scatterPlan_equal", "scatterPlan_product", "scatterPlan_total", "scatterPlan_clear",
        "scatterPlan_gateMask", "scatterPlan_selector", "scatterPlan_bits", "scatterPlan_range",
        "scatterPlan_last", "scatterPlan_stride", "scatterPlan_gate", "scatterPlan_keyReg",
        "scatterPlan_replacement", "scatterPlan_literal", "scatterPlan_root", "scatterPlan_interval",
        "scatterPlan_base", "scatterPlan_size", "scatterPlan_past", "scatterPlan_element",
        "scatterPlan_align", "scatterPlan_consistent", "scatterPlan_gateWidth", "scatterPlan_gateSigned",
        "scatterPlan_dynamic", "scatterPlan_suffix", "scatterPlan_slots", "scatterPlan_limit",
        "scatterPlan_testId", "scatterPlan_writeId", "scatterPlan_benefit", "applyScatter_counts",
        "applyScatter_mode", "applyScatter_tail", "applyScatter_suffix", "applyScatter_first",
        "applyScatter_entry", "applyScatter_dynamic", "applyScatter_join", "applyScatter_step",
        "applyScatter_last", "applyScatter_next", "applyScatter_done", "pruneScatter_seed",
        "pruneScatter_seen", "pruneScatter_none", "pruneScatter_live", "pruneScatter_erase",
        "pruneScatter_keep", "pruneScatter_register", "pruneScatter_effect", "pruneScatter_true",
        "pruneScatter_false", "scatterLoop_mode", "scatterLoop_error", "scatterLoop_begin",
        "scatterLoop_dirty", "scatterLoop_sweep", "scatterLoop_clear", "scatterLoop_first",
        "scatterLoop_empty", "scatterLoop_gain", "scatterLoop_tie", "scatterLoop_order",
        "scatterLoop_choose", "lateLane_scatter", "lateLane_indexed", "lateLane_dispatch", "lateLane_loop",
        "lateLane_sink", "lateLane_branch", "lateLane_gvn", "lateLane_simplify", "lateLane_missing",
        "lateLane_start", "lateLane_calls", "lateLane_repair", "callGate_BranchifyMux",
        "callGate_ControlFlowSimplify", "callGate_PostGvnCfgCleanup", "callGate_GuardedRegionSinking",
        "callGate_IfConversion", "callGate_OptimizeBlocks", "callGate_PhiOutcomeCompression",
        "callGate_SparseCaseDispatch", "callGate_BitExtractPeephole", "callGate_CircularPriority",
        "callGate_ConcatFolding", "callGate_DeadCodeElimination", "callGate_Gvn",
        "callGate_HoistCommonBranchLoads", "callGate_IndexedStoreRecovery", "callGate_LoopIdiom",
        "callGate_MaskedArrayAny", "callGate_PackedScatterStore", "callGate_VectorizeConcat",
        "callGate_XorChainFolding", "callGate_CoalesceStores", "callGate_CommitSinking",
        "callGate_EliminateDeadWorkingStores", "callGate_PartialForward", "callGate_Reschedule",
        "callGate_SplitCoalescedStores", "callGate_SplitWideCommits", "callGate_StoreLoadForwarding",
        "callGate_single", "callGate_ordinary", "callGate_body", "callGate_noCall", "callGate_support",
        "lateUpdates_identity", "lateUpdates_loop", "lateUpdates_scatter", "lateUpdates_indexed",
        "lateUpdates_sink", "lateUpdates_dispatch", "lateUpdates_branch", "lateUpdates_gvn",
        "lateUpdates_simplify", "lateUpdates_start", "lateUpdates_mode", "lateUpdates_aliases",
        "lateUpdates_calls", "lateUpdates_repair", "lateJoin_recover", "lateJoin_global", "lateJoin_enable",
        "lateJoin_equal", "lateJoin_absent", "lateJoin_skip", "alias_root", "alias_cache", "alias_step",
        "alias_memo", "alias_publish",
    ],
    "SirEquivalence": [
        "projected_parity", "valid_optimize", "bypass_empty_jump", "optimizer_correct", "divergence",
        "equivalent_of_simulations",
    ],
    "SvNBA": ["swap", "last_write"],
    "SirXorScan": [
        "replays", "all_inputs", "with_facts", "traced", "tree", "sound", "repeated", "mixed_sources",
        "budget",
    ],
    "SirSimulation": [
        "aligned", "stutter_sound", "lockstep_sound", "executable_traces", "equivalent_aligned",
        "equivalent_on", "equivalent_of_units",
    ],
    "Worklist": ["mark_eq_run", "mark_spec", "same_live", "lookup_eq", "lookup_or_inputs"],
    "SirDce": [
        "apply", "sound", "mem_rows", "body_sound", "remove_args", "remove_widths", "transfer_sound",
        "covered", "linked", "valid", "sound",
    ],
    "SirSSA": ["definition_lookup", "defined"],
    "SvLogic": [
        "or_self", "and_self_value", "or_word", "and_word", "logical_word", "flags_sound", "wasm_mask",
        "scalar", "reduce_eq", "wide",
    ],
    "SirLogic": [
        "interp", "native", "reduce_value", "neutral_left", "neutral_right", "rewrite", "concrete",
        "idempotent", "alias", "different_types", "z_is_not_an_identity", "selection", "mux_one", "mux_zero",
    ],
    "SvNumeric": [
        "wildcard_right", "known_mismatch", "bit_compare", "equal_word", "comparison_word",
        "unknown_product", "unknown_distance", "decode_unknown", "clear_mask", "unsigned_clear",
        "arithmetic_word", "xor_word", "division_zero", "uncomparable", "int_clear", "relation_word",
        "div_word", "clear_relation", "reduce_and", "reduce_or", "reduce_xor", "reduce_truth",
    ],
    "SirArithmetic": [
        "grows", "bound", "caller", "trans", "shift_word", "zero_count", "typed_eval", "numeric_word",
        "conforms", "typed_shift", "shift_conforms", "neutral_shift", "folded", "known", "sub_truncate",
        "truncate", "narrow", "low_sign", "cancel_left", "left_same", "one_left", "one_right", "zero_left",
        "cancel", "idempotent", "zero_lhs", "zero_rhs", "one_lhs", "one_rhs", "ones_lhs", "ones_rhs",
        "mul_lhs", "mul_rhs", "and_lhs", "and_rhs", "cast_low", "cast_clear", "low",
    ],
    "SirVisibility": [
        "hole", "successor", "reachable", "fresh", "correct", "overflow", "trans", "cons", "append",
        "lower_eq", "valid", "store_events", "append", "observes", "execute_same", "stores_commute",
        "no_read", "shape", "write_eq", "store_eq",
    ],
    "SirSchedule": [
        "write_commute", "assigns", "assign_store", "commute", "exchange", "ready", "correct", "ordered",
        "sound", "probe_eq", "limits", "records", "complete", "rows_unique", "available_fresh", "before",
        "ssa", "can_exchange", "pull", "all_orders",
    ],
    "SirCoalesce": [
        "narrow_eq", "low_bit", "cat_bit", "merged_cons", "width", "join", "store_run", "low_same",
        "prepare", "emit", "ready_inputs", "fuse", "decoded", "ordered_stores", "pack_ok", "gather_ok",
        "attempt_ok", "sound", "widened_capture", "moved_after_error",
    ],
    "MirAliases": ["unique", "member", "nodup", "follow_eq", "walk", "resolve_ok", "edge"],
    "SirStoreTable": [
        "prior", "predecessor", "unique", "removed", "member", "inserted", "put", "found", "complete",
        "definitions", "same", "uses", "correct",
    ],
    "SirSubstitution": [
        "across", "earlier", "fresh_params", "scope", "tail", "keeps", "dst", "uses", "written_map",
        "execute", "successors_term", "termUses_map", "choose", "transfer", "transfer_keeps",
        "candidate_use", "candidate_value", "lookup", "covered", "param",
    ],
    "SirAliases": [
        "next", "prior_ready", "forest", "walk_eq", "resolves", "typed", "ends", "advance", "same_body",
        "incoming", "well_formed", "same_edges", "same_sites", "valid", "unmasked", "produces", "next",
    ],
    "SirStoreForward": [
        "member", "left", "right", "overlay", "total", "loaded_bit", "whole", "size", "assemble",
        "reconstruct", "dest", "read_ok", "after_read", "after_store", "next", "step", "correct", "assigned",
        "framed", "origin", "stored", "extract_eq", "exact_copy", "raw_slice", "lookup_ok", "copy_ok",
        "dest", "sound", "preserves",
    ],
    "SirPartial": [
        "origin", "valid", "update", "initial", "prepare", "single_value", "emitted", "base", "overlay",
        "clean", "actual", "emit", "assigned", "framed", "recorded", "stored", "lookup_ok", "sound",
        "preserves", "remaining", "barriers", "narrow",
    ],
    "SirCommit": [
        "edit_at", "correct", "edits_eq", "lost_notification", "join", "widths", "parts_sound", "triggered",
        "lower_eq", "safe_step", "safe_body", "unique_bit", "one_reader", "other_reads",
    ],
    "SirSink": [
        "read_after", "cover", "advance", "progress", "forward", "sim", "join_body", "direct", "pred_body",
        "body_edit", "finish_edit", "sound", "find_ok", "all_edges", "sound",
    ],
    "SirPasses": [
        "valid", "sound", "dce", "sink", "pipeline", "trans", "finish_sound", "trace", "sound", "preserves",
    ],
    "SirAllocation": [
        "restrict", "total", "disjoint", "retype", "assembled", "split_last", "unpack_ids", "widths_eq",
        "assembled", "allocate", "generated", "fields_available", "allocate", "generated",
    ],
    "SirSlots": [
        "transfer_eq", "unit_sound", "observes", "checked_sound", "preserves", "ready_eq", "source_decode",
        "edit", "source_script", "anchor_ok", "fragments", "start", "edge", "checked", "start", "finish",
        "seed", "publish", "store",
    ],
    "SirDeadStores": [
        "other_step", "one", "block", "valid", "unit_sound", "sound", "pipeline", "readable", "discarded",
        "valid", "sound", "pipeline",
    ],
    "SirSegments": [
        "recorded", "test", "update", "marked", "bounded", "union", "le", "full", "at_slot", "safe", "track",
        "ready_of_check", "published", "initial", "joined", "included", "accepts_of_check", "sound",
        "untouched", "capture_before", "early_trigger", "keeps_observers",
    ],
    "VectorQueue": [
        "increasing", "changed", "progress", "fixed", "value", "extremal", "start", "pop", "drained",
        "project", "grows", "progress", "start", "next", "run", "finish",
    ],
    "SirWorking": [
        "exclusive_ok", "scan_ok", "edit", "valid", "unit_sound", "sound", "meet", "kill", "included",
        "at_exit", "required", "before_other", "dead", "writing", "retained", "removed", "stopped", "edit",
    ],
    "SirOptimization": [
        "block", "before_mono", "monotone", "depends", "queue", "live_eq", "successor", "out_exit", "enter",
        "advance", "unit_sound", "valid", "step_sound", "sound", "valid",
    ],
    "SirWorkingQueue": [
        "localize_mono", "update_restrict", "localize_depends", "localize_solve", "raw_alike", "propagate",
        "same_scan", "closed", "local_column", "alike_column", "within_step", "unknown_done",
        "sliced_update", "alike_done", "combined_done", "same_decisions", "safe_step", "zero_gen",
        "finite_step", "moves_step", "finite_flow", "converges", "both_paths", "reads", "overflow",
    ],
    "SirPlane": [
        "edges_subset", "term_subset", "reduce_eq", "truth_value", "selected", "cast", "mux_clear", "basic",
        "encoding", "records", "mono", "infer", "transfer_param", "argument_use", "next", "enter",
    ],
    "SirAlgebraic": [
        "settled", "executes", "fold", "literal", "identity", "arms_ok", "choice_ok", "observed", "accurate",
        "logic", "select_left", "select_right", "neutral_value", "all_ones_value", "shift_value",
        "same_value", "unary_value", "binary_value", "clear_two", "clear_not", "combined", "fact_zero",
        "fact_one", "zeroProduct_value", "zeroAnd_value", "control_value", "equality_conforms", "self_value",
        "exec", "sound", "row",
    ],
    "SirSccpValue": [
        "cancellation", "numeric_zero", "neutral_sound", "identity_value", "numeric", "shift", "compare",
        "logic", "logic_conforms", "unaryOp", "plain_ok", "slice", "collect_dep", "collected", "concatOp",
        "select", "selectFallback", "core_src",
    ],
    "SirSccpQueue": [
        "bit_not_word", "negate_word", "logic_not_word", "and_reduction", "xor_reduction", "grows",
        "settled", "written_eq", "defined_edit", "send_grows", "send_keeps", "received", "keeps",
        "transfer_ok", "propagate_grows", "propagate_keeps", "no_new", "delivered", "keeps", "basic",
        "grows", "output_eq", "foreign", "complete_self", "complete_other", "complete", "score_le", "drops",
        "drain", "pop", "fixed", "step", "same_body", "unit", "finish_sound", "trace",
    ],
    "SirSccp": [
        "prune_valid", "extend", "embed", "reachable_path", "prune_path", "prune_rows", "fewer",
        "same_sites", "available_more", "valid", "reachable_active", "active_filter", "sound", "preserves",
    ],
    "SirSSACheck": [
        "located", "bypass_path", "inside_iff", "inside_prev", "ready_iff", "uses_iff", "check_iff",
        "well_formed", "equivalent", "backedge", "arity", "dedup", "fifo_decreases", "fifo_complete",
        "solve_eq_run", "narrow", "repeats", "spinning", "mask_matters",
    ],
    "SirExpressions": [
        "unpromoted", "swap_spec", "swap_word", "swapped", "swapped_logic", "swapped_eq", "ordinary",
        "binaryRule", "static_application", "exchange", "operands_eq", "dst", "source_clear", "execute_eq",
        "canonical", "eval_same", "eval_width", "collision", "fixed", "erase", "specialize",
    ],
    "SirGvn": [
        "input", "parameters", "closed", "unique_destination", "unique", "enter", "next", "incoming",
        "same_width", "common_found", "common_value", "constant", "selection", "previous", "edit_eq",
        "sweep_defs", "sweep_uses", "sweep_body", "edges_eq", "sites_eq", "preserves", "finish_eq", "plan",
        "finish_ok", "trace", "sound", "preserves",
    ],
    "SirBranchFacts": [
        "guarded", "not_entry", "previous", "dominates", "taken", "known_iff", "earlier", "initial",
        "incoming", "restrict", "external_only", "assign", "response", "step", "same_body", "chosen",
        "edge_ok", "run", "body", "safe", "argument_value", "ready", "start", "accessible",
    ],
    "SirRedirect": [
        "step", "copied", "identity", "select", "muxRow", "basic_src", "target", "enter", "link", "keep",
        "uses", "targets", "chosen", "stopped", "well_formed", "avoids", "expand", "dominates_important",
        "same_sites", "valid", "finish_sound", "now", "trace", "then_related", "sound", "preserves",
        "all_inputs",
    ],
    "SirCaseChain": [
        "one", "fold_test", "forward", "backward", "establishes", "outcome", "exact", "case_mask", "unknown",
        "ordered", "partition", "no_later", "misses", "thread", "ambiguous", "order", "repeated", "read",
        "raw", "value", "world", "evaluate",
    ],
    "SirSSAPipeline": [
        "used", "preserves_reg", "used", "explicit", "untouched", "picked", "convert", "invert",
        "conversion", "negate", "defs", "uses", "body_ok", "plan", "finish_ok", "trace", "sound",
        "preserves", "pass_sound", "all_inputs", "forwarding",
    ],
    "SirCaseThread": [
        "miss_mem", "selector", "identifies", "after_body", "establishes", "mono", "fixed", "next",
        "entry_value", "edge_value", "step", "jump", "chooses", "test", "isolated_iff", "walk", "route",
        "sound", "preserves", "layout", "all_inputs", "legal", "pruned", "visible_event", "matched",
        "masked", "clear", "needed", "duplicate", "dynamic", "arms", "reaches_consumer", "edges",
        "mask_only", "active", "reversed",
    ],
    "SirSpeculation": [
        "postpone", "assign", "filter_written", "compute_defined", "run", "speculate", "fit", "delivers",
        "deliver", "arguments", "publish_sound", "stored_input", "sound", "transfer", "transfer_self",
        "widths_equal",
    ],
    "SirSelection": [
        "params_block", "finish_eq", "runs_change", "append", "run", "trans", "aligned", "packed",
        "terminal", "ordinary", "sound", "owned_perm", "owner", "distinct_sites", "prior_iff", "target",
        "prior_at_join", "uses", "order", "travel", "recompute", "defined", "nonzero", "same_values",
    ],
    "SirIfConversion": [
        "fits", "edit", "arm_scope", "explicit", "enter", "at_head", "sound", "all_inputs", "single_entry",
        "live", "expand", "dominance", "old", "prior_at", "distinct", "valid", "region", "via", "route",
    ],
    "SirJumps": [
        "append", "inputs", "selected", "published", "found", "actual", "mapped", "mapped_values",
        "mapped_widths", "view", "path", "unit", "finish_eq", "expand", "preserved", "ready", "declarations",
        "valid", "local_read", "local_term", "transfer_world", "follows", "through",
    ],
    "SirBypass": [
        "last", "batch", "sound", "incoming_mem", "filter_spec", "privacy", "only_jump", "branch_type",
        "one", "scan", "selected", "empty_iff", "plan", "kept", "forward", "reachable_old", "survivors",
        "typed", "explicit", "smaller", "loop_spec", "preserves", "sound", "all_inputs", "valid",
        "choose_one", "cross_type", "copied",
    ],
    "SirJoinPredicate": [
        "trim_clear", "clear", "shift_clear", "logical_clear", "comparison_clear", "div_clear",
        "concat_clear", "clear_numeric", "clear_binary", "other_need", "conditions", "allowed", "fast_empty",
        "allMarked", "maskFacts", "entry_unmarked", "wide_refuses", "clear", "feeds", "encoding", "sccp",
        "indexed", "const_sound", "gvn_sound", "constants_all_inputs", "gvn_all_inputs", "parts",
        "known_after", "known_before", "snapshot", "evaluated", "copied", "canonical_value", "inverted",
        "polarity", "resolved", "exact_compare", "comparison",
    ],
    "SirJoinFlow": [
        "unique", "keep", "operand_value", "rhs_value", "predicate_value", "different", "deduced",
        "inserted", "recorded", "located", "packed", "extend", "member", "compatible", "answer", "found",
        "queried", "route_list", "incoming_mem", "incoming_source", "chosen", "subset", "arrive", "along",
        "meet_allows", "intersect_allows", "includes", "updated", "put_sound", "safe", "monotone_insert",
        "add", "monotone_record", "pruned", "monotone_edge",
    ],
    "SirJoinSolve": [
        "offered", "inc", "put", "has_edge", "put", "grid", "inside", "progress", "stable", "arc_edge",
        "untouched", "pop", "skip", "done", "fixed", "width", "widths", "declared", "member", "names",
        "equal", "transferred", "zipped", "append_args", "inst_value", "keep", "consume", "tail", "aligned",
    ],
    "SirJoin": [
        "source", "accepted", "usable_at", "entry", "route", "ready_value", "votes", "accurate", "enters",
        "no_args", "paths", "taken", "reduced", "cfg", "perm", "sites_perm", "prior_new", "end_ready",
        "available_end", "preserves", "begin_at", "finish_sound", "sound", "preserves", "sound",
        "all_inputs", "replayed", "solved", "masked_load", "legal", "inverted_batch",
    ],
    "SirMotionBody": [
        "assignment", "equal_result", "typed", "typed_lookup", "move_iff", "code_written", "prefix",
        "assign", "executes", "operands", "start", "skip", "step", "prefix", "final", "kept", "left",
        "retain_cons", "tail", "pending", "skip", "selected", "one", "parallel",
    ],
    "SirMotionTrace": [
        "selected", "outside", "code", "stop", "cfg", "public_left", "early", "append", "begin_edge",
        "predicted", "cross", "terminal", "start", "sound", "block_at", "at_motion", "base_sub",
        "base_public", "origin", "unique_prelude", "distinct", "site", "unique", "filter_defined",
        "same_owner", "prior_after", "available_mid", "defined_base",
    ],
    "SirMotion": [
        "defined_prelude", "ends", "preserves", "active_iff", "checked", "covered", "jumps", "visible_iff",
        "localOK", "prepare", "guarded", "accepted", "result", "all_inputs", "legal", "load_and_chain",
        "write_prevents_hoisting",
    ],
    "SirReadDiamond": [
        "pair_inputs", "emitted", "defined_head", "writes_all", "outside", "merged_names", "names",
        "arm_names", "taken_iff", "taken_unique", "fresh_of_slots", "owned_mem", "layout", "preserves",
        "only", "two", "parse", "inspect", "shapes", "enters", "only",
    ],
    "SirPairing": [
        "pairing", "render", "compatible", "assembled", "publish_defs", "build_stores", "control", "outside",
        "join_fresh", "pair", "name", "select_sub", "emitted_names", "later",
    ],
    "SirDiamond": [
        "mapping", "distinct", "scratch", "conversion", "marked", "build", "reserved", "allocateNames",
        "allocates", "attempt", "smaller", "sound", "preserves", "progress", "correct", "fixed",
        "all_inputs", "input", "collapse", "masked", "alias", "destinations", "operands",
    ],
    "SirPacking": [
        "join_bits", "append_bits", "concat_bits", "pack_bits", "part_bits", "span_cons", "span_append",
        "append", "width", "size", "upper", "lower", "cut_bit", "field", "middle", "pack_bit", "project",
        "select", "full", "located", "extract", "grow", "skipped", "selected_fields", "dst", "inputs",
        "step", "rewrite", "values", "use_field", "sliced",
    ],
    "SirInPlace": [
        "pair", "binary", "folded", "transform", "sound", "unaffected", "untouched", "scope", "old",
        "sequence", "evaluate", "sound", "graph", "local_names", "other_names", "includes", "unique",
        "new_scope", "preserves", "result", "avoids_range", "load_site", "read_back",
    ],
    "SirPackScan": [
        "planes", "snapshot", "compose", "read_mem", "facts", "direct_ok", "resolved", "table_ok",
        "value_eq", "bits_one", "bits_append", "singleton", "extend", "sequence", "added", "pushed",
        "scanned", "helper_step", "helper_name", "helper_dep", "output", "retains",
    ],
    "SirPackExecute": [
        "generate", "allocated", "combine", "emitted", "subset", "closed", "depends", "dependency",
        "single_scope", "push_scope", "scan_scope", "names", "prepared", "joined", "completed", "generated",
        "inputs", "fits", "correct", "sound",
    ],
    "SirPack": [
        "coverage", "arguments", "preserves", "finish_ok", "sound", "explicit", "visit_sound", "result_ok",
        "all_inputs", "grows", "push_ok", "eligibility", "whole_elements", "bounded", "table_size", "grew",
        "representable", "valid", "merge", "preserve_planes", "barrier", "emitted_register", "observes_same",
    ],
    "SirLateSplit": [
        "private_dst", "later", "retained", "explicit", "stays", "skip", "take", "replay", "deliver", "one",
        "two", "red", "runs", "fit", "select", "assigned", "send", "exec", "edge_eq", "covers", "old",
        "same_params", "first", "side", "merge", "blocks", "fresh_keys",
    ],
    "SirLateTrace": [
        "existing", "typed", "finish_old", "head_go", "jump_go", "terminal", "final", "runs", "scope",
        "clear", "run_head", "run_arm", "path", "stopped", "changed", "unchanged", "sound", "head_edges",
        "arm_edges", "last_edges", "outside", "outside_edges", "ends", "lift", "reachable", "ge", "more",
        "collapse", "partition", "names", "no_dst", "no_out", "middle", "sub", "names", "original_names",
        "sub", "from_chunk", "unique",
    ],
    "SirLatePass": [
        "other", "distinct", "head_mem", "arm_mem", "row", "head_use", "arm_use", "used", "kept", "earlier",
        "prev", "into", "input", "offset", "use", "mux_inputs", "head_defined", "arm_defined",
        "last_defined", "preserves", "count", "count", "original", "decrease", "atBlock", "elsewhere",
        "smaller", "progress", "correct", "exhausted", "sound", "all_inputs",
    ],
    "SirOutcomeEmit": [
        "source", "target", "same", "chosen", "step_at", "body_at", "step", "body", "selector_width",
        "number", "same", "test", "compare_value", "combine_step", "compare_step", "first", "tail",
        "prepare", "generated", "column",
    ],
    "SirOutcomeCode": [
        "types", "idem", "run", "drop_transfer", "append_transfer", "stable", "start", "issue_ok", "issue",
        "carry", "code_ok",
    ],
    "SirOutcomeEdges": [
        "taken", "select", "bypass", "enter", "direction", "exit_ready", "identified", "across",
        "signature_eq", "finish", "unit_sound",
    ],
    "SirOutcomeSSA": [
        "cfg", "edges_eq", "extend_defs", "emitted", "fresh_defs", "dom", "present", "safe", "unique",
        "remapped", "terminal", "defined", "valid_out", "correct", "valid", "all_inputs",
    ],
    "SirOutcomeCases": [
        "checked", "prepared", "supports_iff", "check_sound", "raw_control", "event_reads_mask", "aliased",
        "caller", "accepted", "all_values", "uses_ports",
    ],
    "SirHoistSite": [
        "separate", "advance", "run", "cached_reg", "incoming", "reg_retained", "fixed_param", "well_formed",
        "edges_eq", "placed", "unique", "tail_scope", "not_before", "not_redefined", "stable", "input_ok",
        "renamed", "scope", "valid",
    ],
    "SirHoistTrace": [
        "peel", "added", "absorb", "append_match", "produces", "run", "pass", "finish", "sound", "total",
        "decreases", "only_pred", "ready",
    ],
    "SirHoist": [
        "compose_inst", "compose_block", "removal", "commutes", "postpone", "once", "sound", "transitive",
        "resolved", "flushed", "flush_eq", "smaller", "correct", "unique", "budget", "decreases", "result",
        "all_inputs", "chain", "invalidated", "argument", "preserved", "collision", "host_effect",
        "adjacent",
    ],
    "SirTypedPipeline": [
        "stage_sound", "schedule_sound", "schedule_signature", "correct", "post_gvn", "first_stop", "stable",
        "cleanup_only", "control_all_inputs", "optimize_stable", "step", "preserves", "all_inputs", "legal",
        "signed_order", "signed_separate", "unsigned_share", "unknown_zero", "minus_one",
    ],
    "SvLowerNBA": [
        "source_to_pipeline", "source_to_optimizer", "normalize_sound", "view_memory", "source_to_optimized",
        "shared_z_observable", "capture_sound", "publish_sound", "slot_sound", "valid_program",
        "optimized_slot",
    ],
    "SvNBAInput": ["source_to_schedule", "valid_ssa", "source_to_ssa_optimizer"],
    "SirBlockCache": [
        "kept", "remembered", "next", "exact", "slice", "raw", "replay", "same_planes", "dest", "correct",
        "record_ok", "all_inputs", "entry", "erased", "body_eq", "finish_eq", "sound", "result", "result",
        "delayed", "optimize_blocks", "boundary", "both_planes", "caller_mask", "no_drop", "replayed",
        "from_store", "adjacent", "grouped", "in_use",
    ],
    "SirSplitChunks": [
        "decode", "unsliced", "combined", "together", "bounded", "stores_append", "offsets", "retained",
        "recorded", "updated", "candidate_ok", "replace_ok", "expand_ok", "pre", "post", "then", "move_many",
        "move_store", "expr_world", "over_expr",
    ],
    "SirSplitStores": [
        "commute_chunk", "place_ok", "arranged", "direct", "match_code", "reads", "write_ok", "materialized",
        "built", "placed", "edited", "all_inputs", "action", "input_valid", "packed", "blocked",
        "partial_write", "overflow",
    ],
    "SirContraction": ["aligned", "commit"],
    "SirIndexed": [
        "direct", "chosen", "store_hit", "kept", "compares", "unaffected", "written_twice", "independent",
        "postpone", "result", "covers", "collapsed", "bare", "exit_bare", "arrival", "run", "run",
        "ready_in", "ready", "resume_eq", "all_inputs", "apply", "action", "complete_domain",
        "repeated_lane", "path", "replaced",
    ],
    "SirFan": [
        "old", "side", "first", "final_block", "unit", "finish_old", "unchanged", "suffix", "enter", "send",
        "region", "packed", "commit", "signature_eq", "all_inputs",
    ],
    "SirGuardedTransfer": [
        "widths", "parallel", "routes", "apply", "action", "rejects_masked_load", "split", "keeps_values",
    ],
    "SirDispatch": [
        "known", "get", "save", "send", "selectOp_value", "select", "picked", "last", "evaluate", "unique",
        "member", "miss", "partial_domain", "ordered", "routes_to", "dispatch", "edge", "routes", "apply",
        "action", "first_wins", "direct_switch", "values",
    ],
    "SirCount": [
        "bound", "before", "hit", "forward", "backward", "scan", "pop", "zero_run", "complete", "selected",
        "detected", "capacity", "imm", "binary", "read_keep", "slice", "taken", "plus", "eq", "band",
        "ready", "begin_at", "step", "fit", "run", "replace", "collapse", "all_inputs", "apply", "action",
        "fires",
    ],
    "SirSubgraph": [
        "first", "merge", "at_offset", "params", "covers", "unit", "finish_old", "marked_boundary",
        "same_finish", "identical", "same_eval", "unchanged", "suffix", "refines", "replace", "region",
        "packed_at", "packed", "commit", "arrive", "run", "transfer_to",
    ],
    "SirArraySearch": [
        "carry", "cleared", "valid", "progress", "witness", "step", "eager", "read_known", "test", "convert",
        "compare_ok", "reduce_ok", "and_ok", "or_ok", "compute", "one", "loaded",
    ],
    "SirArrayLoop": ["stop", "setup", "loop", "advance", "checks", "send", "stop_run", "branch_if", "touch"],
    "SirArrayScan": [
        "probe", "equal", "decrement", "advance_run", "current", "later", "walk", "compare_run", "header",
        "iterations", "visible", "setup_run", "enters", "routes", "apply", "action", "fires",
    ],
    "SirCircularAge": [
        "age_eq", "index_lt", "index_age", "age_index", "rotated", "tagged", "scanned", "complete", "has",
        "keep", "private_set", "send", "init", "send_cons", "computes", "visible", "mask", "head",
    ],
    "SirCircularTarget": [
        "select_block", "miss_block", "prepare", "exit", "empty_run", "selected_run", "routes",
    ],
    "SirCircularLoop": [
        "get", "quiet", "intact", "send", "init", "better", "down", "up", "at_head", "at_test", "at_skip",
        "at_update", "at_latch", "save", "start", "header_run", "candidate_body",
    ],
    "SirCircularRun": [
        "forward", "paths", "more", "latch_body", "taken", "walk", "routes", "signature_eq", "all_inputs",
        "before", "apply", "action", "replaced", "wraparound",
    ],
    "SirCofactor": [
        "hit", "miss", "stable", "original", "inputs", "fixed", "skip", "emit", "bind", "promote", "use",
        "run", "same", "clone", "gate_clear", "eval", "zero_use",
    ],
    "SirCofactorArm": ["sound", "sound", "send", "run", "start"],
    "SirCofactorPlan": [
        "block_eq", "locate", "choose_arm", "execute_arm", "refines", "apply", "action", "committed",
        "shared", "signed_guard",
    ],
    "SirBuilder": [
        "trans", "step_correct", "all_stages", "expand", "tasks", "all_inputs", "arbitrary", "applied",
        "retained", "enabled", "replay",
    ],
    "SvActivations": [
        "assignments", "store_word", "drive", "start", "activate", "complete", "before_stop", "exact_trace",
        "all_inputs", "source_to_builder",
    ],
    "SvIntegral": ["extended", "binary", "unary", "available", "empty", "append", "single"],
    "SvIntegralEmit": [
        "result", "prior", "emitExpr", "read", "literal_value", "bin", "un", "un_value", "chooseWord",
        "normalize", "produce", "readAt", "constant", "one", "two", "select", "compile",
    ],
    "SvIntegralProgram": [
        "capture", "store_defs", "stores_defined", "store_run", "allocated", "declared", "valid",
        "capture_slot", "batch", "layoutOf", "outcome", "equivalent", "source_to_builder", "source_defs",
        "wrapped_add", "folded_add", "reused_literals",
    ],
    "MirBranch": [
        "trace_map_steps", "counts", "dead", "sound", "count_eq", "branch_single", "stable", "test_value",
        "targets_sound", "evaluate", "checked", "sound", "live_eq_mark", "retained_phi", "worklist_sound",
    ],
    "MirBranchPipeline": [
        "terminates", "unique", "fold_sound", "arm_eq", "classify", "x86_sound", "sound", "sound",
        "pipeline", "found", "mark_eq", "all_inputs", "sublist", "map_ssa", "ssa", "effects", "preserved",
        "emit_eq", "rewriteRev_eq", "run_eq", "run_sound", "run_valid", "run_effects", "pipeline",
    ],
    "MirPublication": ["agree", "lower_fields", "retained"],
    "MirAliasesFlow": [
        "take_eq", "drain", "compress_eq", "resolves", "compressed", "fold", "collapse_ok",
        "definitions_map", "graph_sub", "run_defs", "drains_iff", "exact_marks", "sound", "after_cons",
        "global", "owner", "fresh", "flow", "fresh_cons", "distinct", "ends", "extend", "path", "forest",
        "incoming", "outgoing",
    ],
    "MirCopy": [
        "block_renamed", "rename_reads", "selected", "step_rename", "same", "start", "advance", "body",
        "snapshot_in", "renamed_block", "rename_trace", "live_root", "delete", "sound", "arm64", "x86_eq",
        "x86_sound", "initial_link", "edits", "linked_visit", "linked_incoming", "linked_outgoing", "fewer",
        "ssa", "phi", "phis", "preserves_phi",
    ],
    "MirRangeAnalysis": [
        "exact32", "input_defs", "outside", "inside", "lookup", "covered", "candidates", "tracks", "proven",
        "sound", "unbounded", "both_eq", "join_ok", "mask_ok", "shr_ok", "flag_ok", "immediate_ok",
        "producer", "select_ok", "transfer_ok", "unique_site", "learned", "learn", "iterate", "inferred",
        "all_inputs",
    ],
    "MirCompare": [
        "identity_eq", "immediate", "select_step", "select", "filter_eq", "valid", "effects", "defs",
        "x86_eq", "x86_sound", "arm_eq", "arm_sound", "eval", "last_eq", "lookup_mem", "choose_mem",
        "writes_eq", "initial", "ready", "advance", "select_step", "evaluate", "single", "counts", "inputs",
        "outputs", "delete",
    ],
    "MirOptimization": [
        "checked", "valid", "effects", "defs", "sound", "step_sound", "valid", "sound", "indexed",
        "lower_change", "typed_eq", "local_ssa", "preserve_effects", "legal", "pipeline", "dangling",
        "fixed", "rewritten", "valid", "realizes", "zero_load", "phi_use", "overlapping",
    ],
    "MirRewrite": [
        "encoded_sound", "low_bits", "mask_ok", "shift_count", "strength_ok", "imm8", "narrow_and", "shape",
        "evaluates", "block_eq", "definitions_eq", "executes", "realizes", "definitions_eq", "visit_eq",
        "snapshot_eq", "ssa", "routes", "effects", "edits", "ssa", "unique_op", "origin", "ready", "extend",
        "extend",
    ],
    "MirConstants": [
        "step", "sound", "advance", "block_facts", "simulate", "sound", "visit_ok", "scan_ok", "analyze_ok",
        "arm_folded", "arm_persistent", "imm_value", "query_value", "x86_folded", "x86_persistent", "skip",
        "folded", "transfer", "persistent", "correct", "scan_extend", "stable", "fixed", "solved",
    ],
    "MirImmediate": [
        "solve", "seeded", "seed_facts", "valid", "agrees", "inside_scan", "complete", "initialized",
        "writeback_ok", "stable_tail", "sweep_ok", "materialized", "initial", "runs", "all_inputs", "right",
        "commute", "left", "use", "short", "right", "commute", "use", "chosen", "picked", "correct",
        "all_inputs",
    ],
    "MirUnsigned": ["capped", "cast32", "pair", "wide", "pair_ok", "unary_ok", "bound_ok", "valid"],
    "MirUpper": [
        "and_lower", "boolean_lower", "binary_estimate", "immediate_estimate", "estimate", "analysis",
        "lookup_dst", "correct_mark", "correct_commit", "weaken", "prefix", "seen_mark", "mark", "fresh",
        "enqueued", "indexed", "schedule_ok", "step_ok",
    ],
    "MirUpperWalk": [
        "monotone", "marked", "single", "scheduled", "decrease", "drained", "run_ok", "step_seen",
        "run_seen", "present", "ask_ok", "execute_ok", "table_ok", "valid", "fits", "copy_bounds",
        "copy_correct",
    ],
    "MirArithmeticSSA": [
        "words", "correct", "all_inputs", "both_checks", "invariant", "correct", "all_inputs", "defined",
        "ssa", "found", "inverse", "prior", "flag_copy", "correct", "all_inputs",
    ],
    "MirCse": [
        "immediate_roundtrip", "swap", "key", "subst_args", "subst_value", "resolve", "rewritten", "advance",
        "record", "bind", "lookup_iff", "choose_ok", "edit", "visit_ok", "scan_edits", "defined", "execute",
        "edits", "ssa", "block_sound", "all_inputs", "justified", "one", "steps", "pipeline", "transitive",
        "reduce", "negated", "shared_unchanged", "reuse", "conditions", "boundary", "snapshot",
        "strict_limit", "masked_input", "copy_boundary", "cycle",
    ],
    "MirMemory": [
        "at_bit", "restore", "disjoint", "from_load", "from_store", "preserve", "fields", "copy", "extract",
        "source_eq", "block_eq", "store_step", "store_silent", "preserves", "ssa", "all_inputs", "legal",
        "edit", "ready", "next", "same", "advance", "edits", "defined", "execute", "correct", "all_inputs",
    ],
    "MirNarrow": [
        "next", "unchanged", "append", "chosen", "shift_index", "slice", "covers", "same", "cons", "pre",
        "append_iff", "append", "append", "at_pc", "edits", "result", "preserves", "only_use", "no_write",
        "one_pair", "set", "field", "set", "shape", "segment", "user_eq", "load_eq", "selected",
    ],
    "MirMemoryPipeline": [
        "paired", "chosen", "changes", "block", "blocks", "preserves", "all_inputs", "tagged", "marked",
        "bits", "filtered", "eliminates", "overwritten", "delayed", "invisible", "edits", "defined",
        "execute", "correct", "all_inputs", "one", "result", "all_inputs", "pipeline", "order_matters",
        "round_up", "phi_protects", "lifetime", "dirty_high",
    ],
    "MirConstantStore": [
        "agrees", "selection", "stable", "relative", "adjusted", "displacement_ok", "power", "shifted",
        "scale_ok", "source_eq", "block_eq", "scope", "masked", "encoded", "low", "same", "body_eq",
        "execute", "step_inputs", "partition", "consume", "exact_count", "references", "reads_eq",
        "sweep_eq", "cleanup_ok", "step", "all_inputs", "positive", "low", "correct",
    ],
    "MirDirectStore": [
        "detected", "exact_step", "original", "rematerialize", "single", "counts", "delete", "original_eq",
        "checked", "all_inputs", "adjusted", "scaled", "folded", "edit", "visit", "result", "edits", "ready",
        "execute", "ssa", "legal", "all_inputs", "all_inputs", "pipeline", "crossing", "truncation", "sign",
        "also_phi", "combined",
    ],
    "MirNamed": [
        "completes", "replay", "fixed", "unchanged", "in_bounds", "normalized", "follows", "eval_simplify",
        "eval_redirect", "edge_edit", "exists_iff", "running", "lift_trace_from",
    ],
    "MirSimplify": [
        "jumps", "complete", "rewrite_eq", "kept", "kept_dst", "entry_eq", "lookup_eq", "edge_eq",
        "closed_to", "private_dest", "shortcut", "new", "ids", "same_pred", "preserved", "leave", "edit",
        "no_phi", "skipping", "align_chain", "aligned", "all_inputs", "divergence",
    ],
    "MirNamedTyped": [
        "row_eq", "index_unique", "at_index", "indexed_edge", "visited", "written", "visits_chain",
        "visit_old", "ready", "outgoing", "definitions_sub", "edit_defined", "ssa", "preserved", "locate",
        "phi_reads", "body_phis", "select", "paths", "routes", "scalar", "start_entry", "short_eq",
        "branch_eq", "raise_eq", "term_eq", "lower_eq",
    ],
    "MirSinkPlan": [
        "perm", "cross", "exchange", "execute", "defined", "phis", "paths", "prepend", "inserted",
        "fill_correct", "positions_ok", "exchange_twice", "swap", "frozen", "decreases", "total", "permutes",
        "correct", "recorded", "prepend", "inserted", "found", "bounded", "window", "far", "unchanged",
        "initial", "prepend",
    ],
    "MirSink": [
        "splice", "perm", "next", "scan", "block", "collected", "permutation", "output", "motion", "started",
        "suffix_ok", "row_ok", "rows", "fits", "atBlock", "visit", "ssa", "routes", "trace_eq", "all_inputs",
        "arithmetic_ok", "scalar_ok", "cfg_preserves", "valid", "pipeline", "preserved_cycle", "folded",
        "pruned", "kept_phi", "selects", "moved_both", "near_limit", "stale_position",
    ],
    "MirRenumber": [
        "marked", "bounds", "strict", "inject", "dense", "at_id", "skip_id", "order_spec", "distinct_step",
        "sweep", "spec", "apply_spec", "simultaneous", "field", "projected_fields", "value", "contracting",
        "one_to_one", "in_bounds", "onto", "table_on", "not_missing", "absent_iff", "same_name", "initial",
    ],
    "MirCompaction": [
        "run_block", "all_traces", "all_inputs", "descriptor_ok", "skipped_desc", "at_rank", "spills_size",
        "spill_location", "rename_on", "packed_refs", "run_eq", "full", "safe", "preserved", "fixed",
        "packed_pipeline", "pack_zero", "sample_uses", "overlap",
    ],
    "MirNativeAddress": [
        "refl", "scalar", "written", "defined", "execute", "same", "ssa", "step", "trace_eq", "edge",
        "valid", "cfg_eq", "all_inputs", "shape", "legal", "sound", "ordinary_iff", "mapped", "around",
        "refl", "rows", "scalar", "edit_rewrite", "phase_ok", "trans", "phases", "unpacked", "adjusted",
        "picked", "fewer", "equal",
    ],
    "MirNativePass": [
        "kind_eq", "ordinary", "exec", "local_ok", "operands", "emits", "changed", "all_inputs",
        "constant_edge", "upper_limit", "product_first", "negative_step", "shared_register", "shift_limit",
        "next_operand", "edges", "end_eq", "phi_eq", "record_eq", "code", "program_eq", "source", "shape",
        "body", "legal", "scalar_eq", "map_eq", "source_eq", "graph_eq", "row", "stays", "visit", "before",
        "exit", "defined", "ssa", "eliminate_eq", "remove_ok", "dce_ok", "dce_marks",
    ],
    "MirNativeDedup": [
        "recognized", "edits", "advance", "local_ok", "change", "legal", "same", "earlier", "terminal",
        "via", "proof", "drop_moves", "original", "program_eq", "routes", "all_inputs", "local_only",
        "later_source",
    ],
    "MirAlgebra": [
        "program_copy", "paths", "copy_ok", "count64", "product", "product_args", "narrow", "args",
        "binary_value", "combine", "trunc", "joined", "restored", "stored", "mask_value", "prior", "operand",
        "or_left", "or_low", "subset", "chain_uses", "chain", "restore_uses", "restore", "store_uses",
        "store", "short_mask", "joined_or", "merge_inputs", "merge_value", "uses", "value", "learned", "one",
    ],
    "MirAugment": [
        "index", "allocated", "fresh", "injective", "first_slot", "slot_spec", "freshSlot", "owner",
        "inside", "pair_limit", "double_limit", "triple_limit", "distinct", "args", "update", "extra", "nil",
        "unchanged", "append", "rest", "mapped", "limit", "visit", "before", "after", "ssa", "trace_eq",
        "form", "through", "reads_op", "decoded", "found", "node_op", "counts", "unique_parent", "user",
        "local_def", "parent_def", "consumed", "covers", "path", "path_iff", "terminal", "follows", "member",
        "combine_eq", "meet", "below", "absorb", "through", "masked",
    ],
    "MirComponent": [
        "same", "target", "no_user", "edge", "covers_node", "root_mask", "short", "emit_args", "edited_args",
        "emit_raw", "emit_end", "ordinary", "arg", "shared", "observables", "dst", "uses", "set",
        "unchanged", "step", "row", "writes_eq", "local_ssa", "ssa", "execute", "prefixes", "all_inputs",
        "length", "invariant", "rows", "rewrite", "inputs", "same", "valid", "memory",
    ],
    "MirNativePlace": [
        "mem", "scan", "all_inputs", "expanded", "bodies", "lower_change", "calc_valid", "raised",
        "ordinary", "lowered", "all_inputs",
    ],
    "MirShiftLaws": [
        "moved", "opposite", "compose", "chain_ok", "cancel_ok", "masked_ok", "large_ok", "empty_ok",
        "previous", "pass_mask", "selected", "good", "line", "single_ok",
    ],
    "MirShiftExchange": [
        "planned", "sole", "producer", "defined", "dst", "args", "restrict", "unaffected", "set", "kept",
        "retained", "ordinary_step", "same_source", "step", "row", "writes_eq", "local_ssa", "ssa",
        "execute", "prefixes", "all_inputs", "lifted", "delayed_ok", "all_inputs",
    ],
    "MirNativeMask": [
        "extent_lt", "bounds", "read", "source_eq", "output_eq", "row", "changes", "between", "all_inputs",
        "unchanged", "pure", "proof", "lowered", "all_inputs", "pure_reads", "pair", "split_ok", "split",
        "relocation", "sink_ok", "all_inputs", "delayed_mask", "shared_phi", "crosses_word", "low_result",
        "narrow", "high_result", "exhausted", "shared",
    ],
    "MirKnownExpr": [
        "wide", "reduced", "narrow", "binary_ok", "scale_ok", "immediate", "query_ok", "scan_ok", "choose",
        "guarded", "checks", "condition", "correct",
    ],
    "MirReachability": [
        "occurs_lt", "mem", "legal", "fromEnd", "after_end", "prefix_facts", "prefix", "before", "args",
        "one", "initial", "rule", "learn", "no_increase", "decrease", "processed", "walked", "solved",
        "actual_on_path", "reached", "at_visit", "with_stable",
    ],
    "MirKnownAnalysis": [
        "stable", "phi_in_row", "previous", "selected", "chosen", "improve", "reduce_ok", "common",
        "power_data", "modulo", "quotient", "division", "special_ok", "width", "written", "computed", "row",
        "phi_ok", "inst_ok", "all", "initial", "inferred", "from_scratch", "inductive_facts", "weaken",
    ],
    "SirSparse": [
        "independent", "install_first", "no_writes", "complete", "reorder", "posted", "stable_read",
        "first_image", "after_write", "all_writes", "nba", "deposited", "accumulated", "shadow_read",
        "included", "unseeded",
    ],
    "SirDeferred": [
        "scan_eq", "keep_eq", "found", "legal", "covers", "discarded", "edit", "valid", "body_eq",
        "same_edges", "evaluator_eq", "emitted_tail", "tail_valid", "tail_eq",
    ],
    "SirEvents": [
        "scheduled_iff", "move_eq", "move_valid", "order", "preserved", "updates", "executables",
        "all_requests", "disabled", "well_scheduled", "straight", "moved", "exact_group", "delayed",
    ],
    "SirEventInput": [
        "keys_after", "member", "listed", "recover", "recover_event", "recover_roots", "assembled",
        "optional", "all_inputs",
    ],
    "SirFocus": [
        "controls", "unchanged", "all", "skip", "storage", "active", "reverse", "self", "guarded_sound",
        "step_sound", "selected", "pass_sound", "passes_sound", "passes_off", "stage_sound", "stage_off",
        "stage_all", "preserves", "local_off", "step_off", "step_all", "run_sound", "run_off", "run_all",
        "arbitrary", "unselected", "everyone",
    ],
    "SirOccurrences": [
        "pass_eq", "stage_eq", "step_eq", "ops_eq", "pipeline_eq", "any_roots", "numbers", "recover",
        "lookup", "member", "valid", "owner", "restored", "event", "roots_eq", "auxiliary", "all_roots",
        "optional", "standalone", "all_inputs",
    ],
    "SirRunner": [
        "batch", "split", "initial", "order", "paths", "disabled", "selected", "local_only", "unit_passes",
        "all_inputs",
    ],
    "SirGrouping": [
        "exact_match", "collision", "insert_valid", "insert_members", "classify_from", "classification",
        "separate", "sorted", "collision_case", "distinct", "restore", "batch_map", "ordered",
        "example_lengths", "owner", "own", "never_cleared", "retained", "scatter", "untouched", "written",
        "outside", "filled", "copied", "result", "same_input", "sizes", "duplicate_empty",
    ],
    "SirCached": [
        "unchanged", "run", "chain", "map_map", "reuse", "belongs", "same", "untouched", "active",
        "representative", "schedule_rows", "valid", "inactive", "numbered", "indices", "index", "present",
        "position", "unique", "addr", "same_entry", "located", "whole", "tag", "step_correct",
        "schedule_correct", "off", "all_roots", "restored", "all_inputs",
    ],
    "SirPending": ["swap", "store_zero", "zero", "unrelated", "independent", "exchange", "delay"],
    "SirPendingOrder": [
        "silent_iff", "normalization", "normalize_all", "local_cross", "classified", "lex", "stable",
        "original", "target", "head", "cross_head", "extend", "invariant", "trans", "total", "insert",
        "sorted", "unit_sound", "valid", "actual",
    ],
    "SirPendingEvent": [
        "inventory", "marked", "opaque_iff", "excluded", "safe", "sound", "outside", "member", "aborted",
        "applied", "legal", "overlap", "remote_observer", "barrier", "refuse", "no_publication",
    ],
    "SirUnified": [
        "unique", "included", "absent", "visit", "loop", "skip", "prepared", "ran", "address_ok", "away",
        "disabled", "empty", "order", "correct", "elsewhere", "job_ok", "compose", "required_only",
        "any_roots", "restored", "all_inputs",
    ],
    "SirHazards": [
        "refl", "trans", "ext", "union", "left", "right", "differences", "stable", "fresh", "increase",
        "complete", "listed", "weak", "strict", "sent", "grows", "stays", "progress", "broadcast_progress",
        "done", "drained", "delivered", "propagated", "unchanged", "reports", "start", "maintain",
        "converges", "fixed", "entry", "reached", "walk", "reports_all",
    ],
    "SirHazardFlow": [
        "capacity", "access", "subset", "of_subset", "update_read", "fill_mono", "clipped", "sample_iff",
        "recorded", "record_mono", "mono", "transfer_mono", "transfer_append", "monotone", "coverage",
        "observed", "on_exit", "classified", "assigned", "full", "precise", "allocated", "initial",
        "path_bit", "all_paths", "terminal", "above_word", "backedge", "sparse_flush", "in_flight",
    ],
    "SirEndpoints": [
        "nodup", "ordered", "present", "selected_iff", "included", "width", "pair", "about", "found",
        "membership", "allocated", "cell_object", "separated", "split_at", "limit", "span", "covers",
        "exact_range", "proper", "exact_change", "covered", "all_cells", "exact_object",
    ],
    "SirObservations": [
        "event", "events", "contains", "prefix", "lift", "watches", "observation", "exit_hazard",
        "clean_read", "clean_exit",
    ],
    "SirHazardRanges": [
        "cons", "join_iff", "scan_iff", "scan_valid", "sorted", "inserted", "aggregate", "coverage", "valid",
        "query", "safe_iff", "arbitrary_order", "combined", "boundary",
    ],
    "SirEventGraph": [
        "exclusive_region", "trigger_only", "clean_commit", "sparse_commit", "edge_iff", "chosen", "stops",
        "faults", "follows", "allocated_iff", "block", "position",
    ],
    "SirEventMerge": [
        "below", "split", "unique", "ahead", "behind", "left", "right", "renamed", "shifted_wire", "prepend",
        "first_entry", "one", "next_entry", "connected", "shifted_zero", "placement", "original", "lifted",
        "error_stop", "last_return", "link_return", "full_index",
    ],
    "SirEventSites": [
        "full_read", "unique_reader", "contributes", "rejects_second", "plain", "present", "actual",
        "graph_eq", "reads_eq", "span_eq", "guard", "one_access", "tracked", "cleared", "event_read",
        "forward_gate", "sink_gate", "forward_index", "no_optimization", "all_roots", "all_inputs",
        "local_keys",
    ],
    "SirDriverTrace": [
        "transition", "scheduled", "canonical", "original", "correct", "batches", "source_to_runner",
        "same_history",
    ],
    "SirLaneRunner": [
        "paired", "by_unit", "assigned", "unpack", "reassemble", "forget", "unchanged", "restored", "order",
        "ownership", "schedules", "stage", "absent", "any_order",
    ],
    "SirLaneGuard": [
        "no_last", "suffix", "end_cons", "prior", "range_iff", "bounded", "call_iff", "capture_iff",
        "no_exit", "block_clear", "finish_ok", "no_failure", "continues", "inWindow_iff", "between_exit",
        "decomposition",
    ],
    "SirLaneAccess": [
        "contains", "occurrence", "touches_iff", "direct_access", "call_access", "last_fold", "last_eq",
        "last_at", "count_fold", "one_application", "one_pair", "unshared", "unique_at", "publisher",
        "conditions", "sides", "exclusive", "isolated", "no_unknown", "from_summary", "no_direct",
        "allowed_reads", "preserved", "ordinary", "summarized", "sequence", "in_kernel", "early",
        "instruction", "block", "next", "transfer_link", "unchanged",
    ],
    "SirLaneRewrite": [
        "chosen_iff", "stable", "object", "omitted", "removed", "not_chosen", "unrelated", "layout_eq",
        "unchanged", "subtract", "admitted", "endpoints", "empty_lane", "idle", "modified", "through",
        "different", "current", "read_before_write", "immutable_inputs", "result", "distinct", "visits",
        "from_merged", "decisions", "at_index", "each_pair", "placement", "unique_writer",
    ],
    "SirLaneSequence": [
        "stationary", "append", "advance", "all_inputs", "passing", "all_pieces", "middle", "unpin",
        "crossing", "bridge", "surrounding", "pair", "pair_trial", "dispatch", "schedules",
    ],
    "SirLaneFacts": [
        "joined", "first", "chosen", "failure", "resume", "done", "included", "representative", "uniform",
        "recorded", "initial", "follow", "checked",
    ],
    "SirLaneDense": [
        "local_cut", "local_pending", "start", "exit", "finish_link", "step", "unmodified", "evaluate",
        "apply", "locations", "redirects", "retained", "edit", "block_eq", "rewrite_eq", "unit_eq",
        "preserves", "pair",
    ],
    "SirLaneContext": [
        "visible_step", "visible_body", "stationary", "other_pairs", "clear_of_unused", "surrounding",
        "kernel", "ext", "no_edit", "one_edit", "inactive_steps", "compare", "all_inputs",
    ],
    "SirUndefined": [
        "full", "start", "monotone", "entry", "fixed", "unroll", "record_read", "change", "flags",
        "contains", "covered", "lift", "observation", "common", "requeue", "contains_iff", "defined_read",
        "includes", "input_defined", "partial_bit",
    ],
    "SirDefinitionSites": [
        "dense_eq", "stable", "seed_iff", "publishes_iff", "hit", "overflow", "trigger", "load", "write",
        "copy", "commit", "stable_load", "publication", "allocated", "pending", "undefined", "follows",
        "no_edges", "untouched", "bound_change", "no_definition", "no_publication",
    ],
    "SirLaneChecks": [
        "bound", "staged", "hit", "stable_hit", "missing_step", "store_events", "seed_events",
        "pending_step", "filters", "covered", "update", "observation", "read", "ready_of_no_conflict",
        "step", "block", "done", "start", "local_actions", "source_events", "transfer", "in_rows",
        "next_seen", "reachable", "accepted", "check_pair", "compare", "all_inputs",
    ],
    "SirWorkingTargets": [
        "occurs", "append", "collected", "dense_iff", "sparse_iff", "exclusive", "dense_mem", "sparse_mem",
        "dense_target", "sparse_target", "one_map", "remains", "stable_region", "dropped", "removed",
        "classified", "rewritten", "subtraction", "dense_iff_absent", "sparse_iff_absent",
    ],
    "SirRegisterShift": [
        "adds", "uses", "classify", "preserve", "packed_bits", "evaluate", "map_inputs", "map_output",
        "preserve_site", "preserve_notifications", "preserve_slots", "unchanged", "moved", "disjoint",
        "first", "second", "injective", "within", "arguments", "earlier", "representation", "instruction",
        "recovered", "precise", "after_shift", "block",
    ],
    "SirLaneTrial": [
        "on_pair", "from_renamed", "in_application", "candidate", "choice", "entries", "identity", "unique",
        "identifies", "original", "absent", "verdict", "accepts", "run", "certified", "all_inputs",
    ],
    "SirLaneDiscipline": [
        "unrelated", "source", "destination", "working", "stable", "sparse", "inside_slot", "skip", "load",
        "store", "observed", "copy", "fits", "no_trigger", "no_sparse_load", "no_sparse_store", "unstaged",
        "load_checked", "store_checked", "observed_checked", "local_copy", "directions", "copy_checked",
        "inspect", "derive", "endpoints_ok", "modes", "both_units", "direct", "domain", "all_inputs",
    ],
    "SirLaneComposition": [
        "selects", "redirect", "retained", "step", "block", "unit", "lane", "entries", "identity", "compose",
        "commute", "idempotent", "reconstruct", "miss", "hit", "insert", "start", "inactive", "active",
        "finish", "args", "bindings", "parameters", "fits", "no_change", "complete", "dispatch", "valid",
        "transition", "compare", "all_inputs",
    ],
    "SirLanePreservation": [
        "separate_object", "untouched", "independent_commit", "moved", "change", "local_check", "head",
        "ignore", "evolution", "blocks", "rows", "body", "rules", "wellFormed", "side", "allocated", "entry",
        "name", "edge", "successors", "same_rows", "same_graph", "same_marks", "shifted", "safe",
        "still_valid", "guards", "after_other_edits",
    ],
    "SirLaneEffects": [
        "ordinary_edit", "ordinary_code", "plain_effect", "no_indirect", "known_effects", "match_move",
        "mismatch", "probe_edit", "publication_edit", "any_edit", "users", "publishes", "as_probe",
        "private_iff", "failure_free", "effect_free", "retag_touch", "retag_clear", "extract", "prefix_mem",
        "suffix_mem", "same_map", "inside", "still_basic", "still_between", "window", "still_inactive",
        "all_known", "all_users", "all_touches", "allowed_again", "indexed", "still_candidate",
        "snapshot_eq", "tagged", "tag_all", "snapshot_all", "snapshot_pair",
    ],
    "SirLaneBatch": ["separate", "no_choice", "chosen_object", "subset", "many", "dense_inputs"],
    "SirLaneSelection": [
        "cell_iff", "selected_iff", "target_iff", "distinct", "valid_slot", "key_eq", "keys_eq", "covers",
        "stable_public", "exposes", "source", "all_inputs",
    ],
    "SirScratch": [
        "base", "included", "extends_add", "extends_after", "store", "copy", "instruction", "body_match",
        "extends_path", "extends_returned", "expose", "leaving", "edge", "piece", "front", "chain",
        "surrounding",
    ],
    "SirScratchRewrite": [
        "remote", "keep_mark", "different", "mark_address", "omitted", "add_edit", "allow_edit", "add_some",
        "add_none", "marks", "reads_edit", "path_edit", "restore", "safe_edit", "same_returns", "cons",
        "part", "one_list", "kernel_list",
    ],
    "SirScratchPublish": [
        "later", "center", "splice", "compare", "event", "transition", "induction_step", "all_inputs",
    ],
    "SirSparseEntry": [
        "first", "later", "prepare", "read_snapshot", "seeded_of_visible", "agrees", "eval", "clean",
        "store", "published", "reset", "decode_marker", "decoding", "erase", "opening", "flush_marker",
    ],
    "SirSparseMarks": [
        "no_conflict", "defined", "store_site", "advance", "observation", "ready", "block", "start",
        "local_actions", "transfer", "checked", "evaluate", "apply",
    ],
    "SirSparseEdit": [
        "locations", "compatible_of_body", "verdict", "accepts", "evaluation", "application", "middle",
        "outside", "kernel", "unused", "no_owner", "owner_of_trial", "parameters", "legal", "dispatch",
        "compiled", "compare", "all_inputs",
    ],
    "SirSparseSites": [
        "unrelated", "remote", "destination", "sparse_region", "no_staged_read", "store_flags", "load_ok",
        "store_ok", "observed_ok", "foreign_ok", "direction", "copy_ok", "inspect", "derive", "endpoints_ok",
        "no_sparse", "absent", "missing", "classify", "unused_iff", "certified", "all_inputs",
    ],
    "SirSparseLift": [
        "refl", "trans", "edit_others", "remote", "expand_one", "expand_other", "commute", "skip", "unique",
        "side", "allocated", "name", "edge", "successors", "extract", "transport", "compatible", "same_cut",
        "result", "dense_valid", "sparse_valid", "unit", "prior_edits", "dense_pair", "sparse_pair",
    ],
    "SirSparsePlan": [
        "as_map", "preserved", "commit", "shape", "rows", "code", "ordinary_lane", "basic", "test", "users",
        "publishes", "touches", "uses_eq", "effect_free", "window", "counts", "touches_list",
        "allowed_again", "candidate", "rewrite", "commute", "commute_unit", "commute_lane", "commute_kernel",
        "same_tags", "snapshot", "prior_candidate", "commute_pair", "indexed",
    ],
    "SirSparseOwner": [
        "direct", "unchanged", "same_search", "prior", "modified", "other", "erased", "erased_lane",
        "unused_range", "unused_eval", "before_edit", "none_after", "selected", "opens_iff", "stable", "own",
        "agreement", "different", "preserves", "quiet", "pending", "opening", "separate", "absent",
        "dense_absent",
    ],
    "SirSparseSchedule": [
        "prepare_both", "indexed", "splitAt", "unfold_parts", "separate", "updated", "combine", "outside",
        "crossing", "between_lanes", "active", "plain_base", "one", "agrees", "layout", "dense", "sparse",
    ],
    "SirSparseMixed": [
        "no_use", "idle", "one", "args", "parameters", "arities", "valid", "roots", "transition", "compare",
        "all_inputs", "visible", "all_stable",
    ],
    "SirSparseKinds": [
        "no_working", "absent", "missing", "classify", "used", "storage", "absent_slot", "key", "kind",
        "keys_eq", "covers", "kinds", "source", "all_inputs",
    ],
    "SirSparseReuse": [
        "same", "suffix", "refreshed", "dormant", "first_use", "lengths", "prior", "prefix_ok", "tail_ok",
        "start_here", "idle", "keeps_scratch", "chain", "dense", "working",
    ],
    "SirSparseProgram": ["event", "stable", "exposes", "transition", "trace", "schedules", "all_inputs"],
    "SirScatterBounds": [
        "access_end_iff", "contained_iff", "prefix_closed", "access_shape", "can_size", "worst_case",
        "footprint", "dynamic_size", "prefix_ok", "split_iff", "split_positive", "static_iff",
        "static_footprint", "dynamic", "partition", "tail_keys", "in_tail", "unique_keys", "static_ok",
        "plan_accepted", "window_iff", "peeled_iff", "disjoint", "exact_keys", "covers", "plan_all",
        "reject_uncovered", "peel_last",
    ],
    "SirScatterIndex": [
        "sv_arithmetic", "widen_eq", "scale_eq", "adjust_eq", "scalar_eq", "element_eq", "imm_exact",
        "unscaled_lt", "address_eq", "static_eq", "prepare_at", "targets", "wrap", "combine_iff",
        "peeled_iff", "condition_iff", "absent_iff", "branch_iff", "first_match", "choose_dynamic",
        "choose_peeled", "choose_skip", "selected_iff", "selected_none", "generated_eq", "selector_valid",
        "all_addresses",
    ],
    "SirScatterStore": [
        "test_eq", "mux_bit", "guarded_eq", "lane_eq", "packed_succ", "packed_bit", "copy_bit",
        "lane_unique", "patch_bit", "value_eq", "write_cells", "edits_same", "selected_end", "update_cells",
        "all_inputs", "mixed_plan", "mixed", "repeated_scalar", "array_peeled", "disabled", "outside",
    ],
    "SirExactValue": [
        "truncate_eq", "word", "bound", "result_ok", "cut_ok", "low_ok", "cat_ok", "gather_ok", "compute_ok",
        "def_mem", "insert_le", "spend", "progress", "write_ok", "visit_ok", "drain_ok", "evaluate_ok",
        "all_inputs", "line_of_def", "realized", "available", "query_fits", "state_independent",
    ],
    "SirScatterSelector": [
        "active", "possible", "shorter", "walk_ok", "fits_iff", "ident_known", "cut_known", "start_le",
        "all_zero", "zero_pack", "padded", "padded_step", "selector_step", "canonical_ok", "alias_value",
        "alias_step", "stripped_ok", "normalize_ok", "equality_result", "sides_ok", "equality_ok",
        "observed",
    ],
    "SirScatterSlice": [
        "covered", "ones", "ident_bit", "trim_bit", "shr_bit", "band_bit", "binary_ok", "step_ok",
        "finish_ok", "resolve_ok", "low_ok", "mux_ok", "simple_ok", "gated_ok", "guarded_match",
        "direct_match", "all_lanes",
    ],
    "SirScatterPlan": [
        "candidate_ok", "collect_ok", "sinks_ok", "arrays", "inputs_clear", "at_lane", "pack_one",
        "lanes_ok", "packed_parts", "direct_ok", "maximum_eq", "dimensions_ok", "recover_ok", "stored",
        "write_same", "all_inputs",
    ],
    "SirScatterBlocks": [
        "fresh", "identifies", "distinct", "bounded", "initial_eq", "next_eq", "suffix", "tail", "dispatch",
        "branch_eq", "edited", "aligned_iff", "no_tail", "allocation_ok", "inline", "execute_chain",
    ],
    "SirScatterPass": [
        "at_store", "required_store", "read_packed", "split", "installed", "outside", "at_prefix", "region",
        "returns", "packs", "covers", "install_ok", "all_inputs",
    ],
    "SirScatterPrune": [
        "exits_eq", "initial", "lookup", "pop", "tracked_result", "pure_dst", "coverage", "keep_eq",
        "erased_iff", "still_present", "body_eq", "changes", "preserves", "explicit", "retained", "boundary",
        "minimal", "finish_ok", "sound", "backwards", "backwards_pack", "all_inputs",
    ],
    "SirScatterOperations": [
        "arg_eq", "restored", "execute_change", "sequence", "whole", "copied", "trimmed", "base_step",
        "copy_body", "write_step", "write_body", "gate_eq", "test_eq", "flag_eq", "computed",
        "execute_tests", "flag_args", "same_base", "same_write", "branched", "straight", "append",
        "copies_uses", "write_uses", "test_uses", "header_uses",
    ],
    "SirScatterCfg": [
        "member", "extra_iff", "install", "installed_old", "original", "cases_block", "covers",
        "fresh_target", "fallback", "valid_jump", "old_edge", "valid_edges", "entry_signature", "jump",
        "choose_target", "linked_tail", "linked_first", "linked_next", "small_term", "small_inputs",
        "original_finish", "chunk", "emitted_step", "original_code", "suffix", "before_site", "run_head",
        "run_old", "run_new", "materializes", "preserves_execution", "explicit", "emitted_all_inputs",
    ],
    "SirScatterInputs": [
        "row", "walk_inside", "canonical_inside", "normalized_inside", "test_inside", "follows",
        "next_inside", "root_inside", "lane_inputs", "ladder_inputs", "internal", "uses_internal",
        "prefix_closed", "ready",
    ],
    "SirScatterMeasure": [
        "refs_append", "counted", "each_store", "group_count", "exclusive", "no_results", "after_edit",
        "shrinks", "after_prune",
    ],
    "SirScatterSSA": [
        "node_high", "head_low", "head_hit", "new_hit", "old_hit", "old_edges", "plain_edges",
        "branch_edges", "dynamic_edges", "suffix_edges", "test_edges", "write_edges", "onward", "lift_path",
        "decision_path", "reaches", "extend_path", "next_old", "tail_member", "project_path", "disjoint_ids",
        "extra_high", "keys_valid", "old_names", "head_names", "inserted_names", "more_names", "local_names",
        "flags_fresh", "flags_unique", "unaffected", "unique_sites", "earlier_old", "old_prior", "in_front",
        "entry_prior", "flag_mem", "before_after", "generated", "head_valid", "generated_valid",
        "valid_result",
    ],
    "SirScatterDriver": [
        "insert_perm", "insert_order", "scan_order", "positions_iff", "location_ok", "search_tables",
        "fresh", "offer_site", "ranks_refl", "ranks_trans", "order", "advance", "select", "best",
        "exhausted", "selected", "read_rest", "read_head", "read_new", "normal", "progress", "finishes",
        "stable", "fixed", "bypass", "sound", "all_inputs",
    ],
    "SirScatterExamples": [
        "checked", "plan", "matched", "blocks", "private_flags", "swept", "tie_skips", "no_masks", "trace",
        "nested_valid", "outer_only", "waiting", "exposed", "second_rewrite", "live", "exits",
    ],
    "SirLateLanes": [
        "once", "included", "switches", "selects", "ordered", "all_selected", "branch_group",
        "compress_group", "parallel_eq", "no_work", "exactly", "occurrence", "unique", "at_start",
        "call_check", "separate", "visit_one", "elsewhere", "sequence", "untouched", "same_marks",
        "lane_only", "per_lane", "all_inputs", "observers",
    ],
    "SirPassCalls": [
        "supports", "same_guard", "honor", "late_gate", "call_support", "coverage", "unfiltered",
        "force_function", "all_inputs", "admitted", "dispatch",
    ],
    "SirLateUpdates": [
        "same_switches", "mode", "alias_trigger", "same_branch", "same_repair", "same_watermark", "stages",
        "combined", "segment", "concat", "block", "sequential", "concurrent", "same_passes", "all_inputs",
        "local_owners", "compare",
    ],
    "SirLatePipeline": [
        "representable_iff", "after", "emitted", "four_bypass", "consumes", "want_iff", "accepted",
        "fresh_join", "every_stage", "chosen", "preserves", "all_inputs",
    ],
    "SirStateAlias": [
        "unique", "follow", "same", "longer", "no_root", "terminal", "empty", "push", "stop", "lookup",
        "updates", "source", "apply", "complete", "fresh_cons", "removed", "extends", "walk_ok", "sweep_ok",
        "valid_output", "all_inputs", "deterministic", "order_independent", "sharing", "cycle", "prepend",
        "endpoint", "owner", "no_accidental_sharing",
    ],
}
ALLOWED = {"propext", "Classical.choice", "Quot.sound"}

# These edits must reach Lean successfully and fail a correspondence proof.
FAILURE_EDGE = (
    r"(::may_fail\(copy _\d+\)[^;]+;\s*}\s*bb\d+: \{\s*"
    r"switchInt\(move _\d+\) -> \[0: )(bb\d+)(, otherwise: )(bb\d+)",
    r"\g<1>\4\3\2",
)
SPLIT_STORE = "celox-sir-opt/src/optimizer/passes/memory/pass_split_coalesced_stores.rs"
BLOCK_OPT = "celox-sir-opt/src/optimizer/passes/memory/block_opt.rs"
OPTIMIZE_BLOCKS = "celox-sir-opt/src/optimizer/passes/control_flow/pass_optimize_blocks.rs"
BUILDER = "celox-sir-opt/src/optimizer/pipeline/builder.rs"
PROCESS_START = (
    "fn process(&self) -> ExecutionUnitPassManager {\n        let mut passes = self.manager();\n"
    "        if self.on(SirPass::"
)
ARM_OPT = "celox-backend-arm64/src/mir_opt.rs"
X86_OPT = "celox-backend-x86/src/backend/native/mir_opt.rs"
X86_WINDOW = "celox-backend-x86/src/backend/native/function_unit.rs"
X86_OPERANDS = "celox-backend-x86/src/backend/native/emit/operands.rs"
SCCP = "celox-sir-opt/src/optimizer/passes/control_flow/pass_control_flow_simplify.rs"
CASE_PRED = "pass_control_flow_simplify::exact_equality_predicate"
GVN = "celox-sir-opt/src/optimizer/passes/dataflow/pass_gvn.rs"
MASK_ANALYSIS = "celox-sir-opt/src/optimizer/passes/analysis/sir_analysis.rs"
SHARED_LOAD = "celox-sir-opt/src/optimizer/passes/analysis/shared.rs"
HOIST_NAME = "hoist_common_branch_loads"
ARM_MEMORY = "celox-backend-arm64/src/mir_opt/memory.rs"
ARM_FORWARD = "mir_opt::memory::run"
ARM_DEAD = "eliminate_overwritten_stores"
X86_INDEX = "mir_opt::fold_indexed_load_addresses"
X86_IMMEDIATES = "celox-backend-x86/src/backend/native/mir_opt/immediates.rs"
X86_STORE = "fold_direct_immediate_stores"
UPDATE_PREFIX = (
    "let width_mask = match store_size {\n"
    "                        OpSize::S8 => u64::from(u8::MAX),\n"
    "                        OpSize::S16 => u64::from(u16::MAX),\n"
    "                        OpSize::S32 => "
)
MAX_32 = r"<u64 as From<u32>>::from\(const core::num::<impl u32>::MAX\)"
MAX_16 = "<u64 as From<u16>>::from(const core::num::<impl u16>::MAX)"
IF_CONVERSION = "celox-sir-opt/src/optimizer/passes/control_flow/pass_if_conversion.rs"
SWAP_ALTERNATIVES = (r", copy (_\d+), copy (_\d+)\);", r"\1, copy \3, copy \2);")
X86_CFG = "mir_opt::simplify_cfg"
SWITCH_TAIL = r"\s*}\s*bb\d+: \{\s*switchInt\(move _\d+\) -> \[0: )(bb\d+)(, otherwise: )(bb\d+)"
SWITCH_ARMS = r"\g<1>\4\3\2"
X86_SINK = "mir_opt::sink_loads"
X86_MIR = "celox-backend-x86/src/backend/native/mir.rs"
BYPASS = "celox-sir-opt/src/optimizer/passes/control_flow/pass_branchify_mux/cleanup.rs"
INLINE = "inline_param_only_jump_blocks"
PATH_FACTS = "celox-sir-opt/src/optimizer/passes/control_flow/pass_branchify_mux/path_facts.rs"
JOINS = "celox-sir-opt/src/optimizer/passes/control_flow/pass_branchify_mux/controlled_joins.rs"
POLARITY = r"BitXor(?=\(copy _\d+, copy _\d+\);\s*_\d+ = "
X86_CONSTANTS = "celox-backend-x86/src/backend/native/mir_opt/constants.rs"
X86_FOLD = "constants::constant_fold"
X86_ALGEBRA = "celox-backend-x86/src/backend/native/mir_opt/algebraic.rs"
X86_SIMPLIFY = "algebraic::algebraic_simplify"
X86_FACTS = "celox-backend-x86/src/backend/native/mir_opt/known_bits.rs"
LOCAL_MUX = "celox-sir-opt/src/optimizer/passes/control_flow/pass_branchify_mux/local_mux.rs"
CONCAT = "celox-sir-opt/src/optimizer/passes/dataflow/pass_concat_folding.rs"
PRIVATE = CONCAT.removesuffix(".rs") + "/private.rs"
INDEXED = "celox-sir-opt/src/optimizer/passes/dataflow/pass_indexed_store_recovery.rs"
REGION_EDGE = "celox-sir-opt/src/optimizer/passes/control_flow/pass_guarded_region_sinking/same_predicate.rs"
CASE_EDGE = "celox-sir-opt/src/optimizer/passes/control_flow/pass_sparse_case_dispatch.rs"
COUNT_LOOP = "celox-sir-opt/src/optimizer/passes/dataflow/pass_loop_idiom.rs"
ARRAY_SEARCH = "celox-sir-opt/src/optimizer/passes/dataflow/pass_masked_array_any.rs"
CIRCULAR_LOOP = "celox-sir-opt/src/optimizer/passes/dataflow/pass_circular_priority/recognize_loops.rs"
CIRCULAR_APPLY = "celox-sir-opt/src/optimizer/passes/dataflow/pass_circular_priority/apply.rs"
X86_DEDUP = "constants::constant_dedup"
REGION_ROOT = "celox-sir-opt/src/optimizer/passes/control_flow/pass_guarded_region_sinking.rs"
MUTATIONS = [
    (
        "alias_root", "celox-state-layout/src/lib.rs",
        "break offsets.get(&current).copied();", "break offsets.get(&alias).copied();",
        sir_layout_alias_rules.RUN,
        r"(_16 = &)_12;", r"\g<1>_11;",
    ),
    (
        "alias_cache", "celox-state-layout/src/lib.rs",
        "if let Some(&home) = resolved.get(&current) {", "if let Some(&home) = resolved.get(&alias) {",
        sir_layout_alias_rules.RUN,
        r"(_23 = &)_12;", r"\g<1>_11;",
    ),
    (
        "alias_step", "celox-state-layout/src/lib.rs",
        "            current = next;\n        }", "            current = alias;\n        }",
        sir_layout_alias_rules.RUN,
        r"(_12 = copy )_17;", r"\g<1>_11;",
    ),
    (
        "alias_memo", "celox-state-layout/src/lib.rs",
        "resolved.insert(address, Some(offset));", "resolved.insert(alias, Some(offset));",
        sir_layout_alias_rules.RUN,
        r"(::insert\(move _43, copy )_41,", r"\g<1>_11,",
    ),
    (
        "alias_publish", "celox-state-layout/src/lib.rs",
        "offsets.insert(address, offset);\n            }\n        }\n        path.clear();", "offsets.insert(alias, offset);\n            }\n        }\n        path.clear();",
        sir_layout_alias_rules.RUN,
        r"(::insert\(copy _1, copy )_41,", r"\g<1>_11,",
    ),
    (
        "lateJoin_recover", "celox-sir-opt/src/optimizer/passes/control_flow/pass_branchify_mux.rs",
        "run_branchify_mux(eu, options, Some(previous_max_block), true, true);", "run_branchify_mux(eu, options, Some(previous_max_block), false, true);",
        sir_late_join_rules.LATE,
        r"const true, const true", r"const false, const true",
    ),
    (
        "lateJoin_global", "celox-sir-opt/src/optimizer/passes/control_flow/pass_branchify_mux.rs",
        "run_branchify_mux(eu, options, Some(previous_max_block), true, true);", "run_branchify_mux(eu, options, Some(previous_max_block), true, false);",
        sir_late_join_rules.LATE,
        r"const true, const true", r"const true, const false",
    ),
    (
        "lateJoin_enable", "celox-sir-opt/src/optimizer/passes/control_flow/pass_branchify_mux.rs",
        "if recover_controlled_joins {", "if !recover_controlled_joins {",
        sir_late_join_rules.RUN,
        r"(switchInt\(copy _4\) -> \[)0:", r"\g<1>1:",
    ),
    (
        "lateJoin_equal", "celox-sir-opt/src/optimizer/passes/control_flow/pass_branchify_mux/controlled_joins.rs",
        "block_id.0 <= watermark", "block_id.0 < watermark",
        sir_late_join_rules.BEFORE,
        r"_0 = Le\(", r"_0 = Lt(",
    ),
    (
        "lateJoin_absent", "celox-sir-opt/src/optimizer/passes/control_flow/pass_branchify_mux/controlled_joins.rs",
        "controlled_join_after.is_some_and", "controlled_join_after.is_none_or",
        sir_late_join_rules.SCAN,
        r"(Option::<usize>::)is_some_and", r"\g<1>is_none_or",
    ),
    (
        "lateJoin_skip", "celox-sir-opt/src/optimizer/passes/control_flow/pass_branchify_mux/controlled_joins.rs",
        "if controlled_join_after.is_some_and", "if !controlled_join_after.is_some_and",
        sir_late_join_rules.SCAN,
        r"(switchInt\(move _\d+\) -> \[)0:(?= bb\d+, otherwise: bb\d+\];\s*\}\s*bb\d+: \{\s*_\d+ = &\(\(\*_1\)\.1: std::collections::HashMap)", r"\g<1>1:",
    ),
    (
        "lateUpdates_identity", "celox-sir-opt/src/optimizer/pipeline/late.rs",
        "on(SirPass::IdentityStoreBypass)", "on(SirPass::Gvn)",
        sir_late_updates_rules.RUN,
        r"SirPass::IdentityStoreBypass;", r"SirPass::Gvn;",
    ),
    (
        "lateUpdates_loop", "celox-sir-opt/src/optimizer/pipeline/late.rs",
        "on(SirPass::LoopIdiom)", "on(SirPass::IdentityStoreBypass)",
        sir_late_updates_rules.RUN,
        r"SirPass::LoopIdiom;", r"SirPass::IdentityStoreBypass;",
    ),
    (
        "lateUpdates_scatter", "celox-sir-opt/src/optimizer/pipeline/late.rs",
        "on(SirPass::PackedScatterStore)", "on(SirPass::IdentityStoreBypass)",
        sir_late_updates_rules.RUN,
        r"SirPass::PackedScatterStore;", r"SirPass::IdentityStoreBypass;",
    ),
    (
        "lateUpdates_indexed", "celox-sir-opt/src/optimizer/pipeline/late.rs",
        "on(SirPass::IndexedStoreRecovery)", "on(SirPass::IdentityStoreBypass)",
        sir_late_updates_rules.RUN,
        r"SirPass::IndexedStoreRecovery;", r"SirPass::IdentityStoreBypass;",
    ),
    (
        "lateUpdates_sink", "celox-sir-opt/src/optimizer/pipeline/late.rs",
        "on(SirPass::GuardedRegionSinking)", "on(SirPass::IdentityStoreBypass)",
        sir_late_updates_rules.RUN,
        r"SirPass::GuardedRegionSinking;", r"SirPass::IdentityStoreBypass;",
    ),
    (
        "lateUpdates_dispatch", "celox-sir-opt/src/optimizer/pipeline/late.rs",
        "on(SirPass::SparseCaseDispatch)", "on(SirPass::IdentityStoreBypass)",
        sir_late_updates_rules.RUN,
        r"SirPass::SparseCaseDispatch;", r"SirPass::IdentityStoreBypass;",
    ),
    (
        "lateUpdates_branch", "celox-sir-opt/src/optimizer/pipeline/late.rs",
        "on(SirPass::BranchifyMux)", "on(SirPass::IdentityStoreBypass)",
        sir_late_updates_rules.RUN,
        r"SirPass::BranchifyMux;", r"SirPass::IdentityStoreBypass;",
    ),
    (
        "lateUpdates_gvn", "celox-sir-opt/src/optimizer/pipeline/late.rs",
        "on(SirPass::Gvn)", "on(SirPass::IdentityStoreBypass)",
        sir_late_updates_rules.RUN,
        r"SirPass::Gvn;", r"SirPass::IdentityStoreBypass;",
    ),
    (
        "lateUpdates_simplify", "celox-sir-opt/src/optimizer/pipeline/late.rs",
        "on(SirPass::ControlFlowSimplify)", "on(SirPass::IdentityStoreBypass)",
        sir_late_updates_rules.RUN,
        r"SirPass::ControlFlowSimplify;", r"SirPass::IdentityStoreBypass;",
    ),
    (
        "lateUpdates_start", "celox-sir-opt/src/optimizer/pipeline/late.rs",
        "block.0).max().unwrap_or(0)", "block.0).max().unwrap_or(1)",
        sir_late_updates_rules.MARK,
        r"const 0_usize", r"const 1_usize",
    ),
    (
        "lateUpdates_mode", "celox-sir-opt/src/optimizer/pipeline/late.rs",
        "options.four_state", "options.preserve_element_storage_layout",
        sir_late_updates_rules.RUN,
        r"(copy \(\(\*_3\)\.)1: bool", r"\g<1>3: bool",
    ),
    (
        "lateUpdates_aliases", "celox-sir-opt/src/optimizer/pipeline/late.rs",
        "if !identity_aliases.is_empty()", "if identity_aliases.is_empty()",
        sir_late_updates_rules.RUN,
        r"(::is_empty\(move _\d+\) -> \[return: bb\d+, unwind: bb\d+\];\s*}\s*bb\d+: \{\s*switchInt\(move _\d+\) -> \[)0:", r"\g<1>1:",
    ),
    (
        "lateUpdates_calls", "celox-sir-opt/src/optimizer/pipeline/late.rs",
        "handles_calls(&BranchifyMuxPass)\n                    || !pass_manager::makes_calls(eu)", "handles_calls(&BranchifyMuxPass)\n                    || pass_manager::makes_calls(eu)",
        sir_late_updates_rules.REPAIR,
        r"(switchInt\(move _\d+\) -> \[)0:(?= bb\d+, otherwise: bb\d+\];\s*\}\s*bb\d+: \{\s*_\d+ = no_retag copy [^;]+;\s*_\d+ = run_late_branchify_mux)", r"\g<1>1:",
    ),
    (
        "lateUpdates_repair", "celox-sir-opt/src/optimizer/pipeline/late.rs",
        "handles_calls(&GuardedRegionSinkingPass)\n                    || !pass_manager::makes_calls(eu)", "handles_calls(&GuardedRegionSinkingPass)\n                    || pass_manager::makes_calls(eu)",
        sir_late_updates_rules.REPAIR,
        r"(switchInt\(move _\d+\) -> \[)0:(?= bb\d+, otherwise: bb\d+\];\s*\}\s*bb\d+: \{\s*_\d+ = live_ranges::sink_pure_values_with_predicate_repair)", r"\g<1>1:",
    ),
    (
        "callGate_BranchifyMux", "celox-sir-opt/src/optimizer/passes/control_flow/pass_branchify_mux.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("BranchifyMux"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_ControlFlowSimplify", "celox-sir-opt/src/optimizer/passes/control_flow/pass_control_flow_simplify.rs",
        "    fn name(&self) -> &'static str {\n        \"control_flow_simplify\"\n    }\n\n    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn name(&self) -> &'static str {\n        \"control_flow_simplify\"\n    }\n\n    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("ControlFlowSimplify"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_PostGvnCfgCleanup", "celox-sir-opt/src/optimizer/passes/control_flow/pass_control_flow_simplify.rs",
        "    fn name(&self) -> &'static str {\n        \"post_gvn_cfg_cleanup\"\n    }\n\n    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn name(&self) -> &'static str {\n        \"post_gvn_cfg_cleanup\"\n    }\n\n    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("PostGvnCfgCleanup"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_GuardedRegionSinking", "celox-sir-opt/src/optimizer/passes/control_flow/pass_guarded_region_sinking.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("GuardedRegionSinking"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_IfConversion", "celox-sir-opt/src/optimizer/passes/control_flow/pass_if_conversion.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("IfConversion"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_OptimizeBlocks", "celox-sir-opt/src/optimizer/passes/control_flow/pass_optimize_blocks.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("OptimizeBlocks"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_PhiOutcomeCompression", "celox-sir-opt/src/optimizer/passes/control_flow/pass_phi_outcome_compression.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("PhiOutcomeCompression"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_SparseCaseDispatch", "celox-sir-opt/src/optimizer/passes/control_flow/pass_sparse_case_dispatch.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("SparseCaseDispatch"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_BitExtractPeephole", "celox-sir-opt/src/optimizer/passes/dataflow/pass_bit_extract_peephole.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("BitExtractPeephole"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_CircularPriority", "celox-sir-opt/src/optimizer/passes/dataflow/pass_circular_priority.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("CircularPriority"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_ConcatFolding", "celox-sir-opt/src/optimizer/passes/dataflow/pass_concat_folding.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("ConcatFolding"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_DeadCodeElimination", "celox-sir-opt/src/optimizer/passes/dataflow/pass_dead_code_elimination.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("DeadCodeElimination"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_Gvn", "celox-sir-opt/src/optimizer/passes/dataflow/pass_gvn.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("Gvn"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_HoistCommonBranchLoads", "celox-sir-opt/src/optimizer/passes/dataflow/pass_hoist_common_branch_loads.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("HoistCommonBranchLoads"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_IndexedStoreRecovery", "celox-sir-opt/src/optimizer/passes/dataflow/pass_indexed_store_recovery.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("IndexedStoreRecovery"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_LoopIdiom", "celox-sir-opt/src/optimizer/passes/dataflow/pass_loop_idiom.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("LoopIdiom"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_MaskedArrayAny", "celox-sir-opt/src/optimizer/passes/dataflow/pass_masked_array_any.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("MaskedArrayAny"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_PackedScatterStore", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("PackedScatterStore"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_VectorizeConcat", "celox-sir-opt/src/optimizer/passes/dataflow/pass_vectorize_concat.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("VectorizeConcat"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_XorChainFolding", "celox-sir-opt/src/optimizer/passes/dataflow/pass_xor_chain_folding.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("XorChainFolding"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_CoalesceStores", "celox-sir-opt/src/optimizer/passes/memory/pass_coalesce_stores.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("CoalesceStores"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_CommitSinking", "celox-sir-opt/src/optimizer/passes/memory/pass_commit_sinking.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("CommitSinking"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_EliminateDeadWorkingStores", "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_dead_working_stores.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("EliminateDeadWorkingStores"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_PartialForward", "celox-sir-opt/src/optimizer/passes/memory/pass_partial_forward.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("PartialForward"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_Reschedule", "celox-sir-opt/src/optimizer/passes/memory/pass_reschedule.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("Reschedule"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_SplitCoalescedStores", "celox-sir-opt/src/optimizer/passes/memory/pass_split_coalesced_stores.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("SplitCoalescedStores"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_SplitWideCommits", "celox-sir-opt/src/optimizer/passes/memory/pass_split_wide_commits.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("SplitWideCommits"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_StoreLoadForwarding", "celox-sir-opt/src/optimizer/passes/memory/pass_store_load_forwarding.rs",
        "    fn handles_calls(&self) -> bool {\n        true\n    }", "    fn handles_calls(&self) -> bool {\n        false\n    }",
        sir_pass_calls_rules.implementation("StoreLoadForwarding"),
        r"(_0 = const )true;", r"\g<1>false;",
    ),
    (
        "callGate_single", "celox-sir-opt/src/optimizer/pipeline/pass_manager.rs",
        "if pass.handles_calls() || !makes_calls(eu)", "if !pass.handles_calls() || !makes_calls(eu)",
        sir_pass_calls_rules.SINGLE,
        r"(switchInt\(move _\d+\) -> \[)0:(?= bb\d+, otherwise: bb\d+\];\s*\}\s*bb\d+: \{\s*_\d+ = &\(\*_2\))", r"\g<1>1:",
    ),
    (
        "callGate_ordinary", "celox-sir-opt/src/optimizer/pipeline/pass_manager.rs",
        "if pass.handles_calls() || !makes_calls(eu)", "if pass.handles_calls() || makes_calls(eu)",
        sir_pass_calls_rules.SINGLE,
        r"(switchInt\(move _\d+\) -> \[)0:(?= bb\d+, otherwise: bb\d+\];\s*\}\s*bb\d+: \{\s*_0 = const)", r"\g<1>1:",
    ),
    (
        "callGate_body", "celox-sir-opt/src/optimizer/pipeline/pass_manager.rs",
        "self.run_passes(eu, options, true)", "self.run_passes(eu, options, false)",
        sir_pass_calls_rules.FUNCTION,
        r"const true", r"const false",
    ),
    (
        "callGate_noCall", "celox-sir-opt/src/optimizer/pipeline/pass_manager.rs",
        "if calls && !pass.handles_calls()", "if !calls && !pass.handles_calls()",
        sir_pass_calls_rules.PIPELINE,
        r"(switchInt\(copy _4\) -> \[)0:", r"\g<1>1:",
    ),
    (
        "callGate_support", "celox-sir-opt/src/optimizer/pipeline/pass_manager.rs",
        "if calls && !pass.handles_calls()", "if calls && pass.handles_calls()",
        sir_pass_calls_rules.PIPELINE,
        r"(switchInt\(move _\d+\) -> \[)0:(?= bb\d+, otherwise: bb\d+\];\s*\}\s*bb\d+: \{\s*_\d+ = core::bool::<impl bool>::then)", r"\g<1>1:",
    ),
    (
        "lateLane_scatter", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "on(SirPass::PackedScatterStore)", "on(SirPass::Gvn)",
        sir_late_lanes_rules.RUN,
        r"SirPass::PackedScatterStore;", r"SirPass::Gvn;",
    ),
    (
        "lateLane_indexed", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "on(SirPass::IndexedStoreRecovery)", "on(SirPass::PackedScatterStore)",
        sir_late_lanes_rules.RUN,
        r"SirPass::IndexedStoreRecovery;", r"SirPass::PackedScatterStore;",
    ),
    (
        "lateLane_dispatch", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "on(SirPass::SparseCaseDispatch)", "on(SirPass::PackedScatterStore)",
        sir_late_lanes_rules.RUN,
        r"SirPass::SparseCaseDispatch;", r"SirPass::PackedScatterStore;",
    ),
    (
        "lateLane_loop", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "on(SirPass::LoopIdiom)", "on(SirPass::PackedScatterStore)",
        sir_late_lanes_rules.RUN,
        r"SirPass::LoopIdiom;", r"SirPass::PackedScatterStore;",
    ),
    (
        "lateLane_sink", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "on(SirPass::GuardedRegionSinking)", "on(SirPass::PackedScatterStore)",
        sir_late_lanes_rules.RUN,
        r"SirPass::GuardedRegionSinking;", r"SirPass::PackedScatterStore;",
    ),
    (
        "lateLane_branch", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "on(SirPass::BranchifyMux)", "on(SirPass::PackedScatterStore)",
        sir_late_lanes_rules.RUN,
        r"SirPass::BranchifyMux;", r"SirPass::PackedScatterStore;",
    ),
    (
        "lateLane_gvn", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "on(SirPass::Gvn)", "on(SirPass::PackedScatterStore)",
        sir_late_lanes_rules.RUN,
        r"SirPass::Gvn;", r"SirPass::PackedScatterStore;",
    ),
    (
        "lateLane_simplify", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "on(SirPass::ControlFlowSimplify)", "on(SirPass::PackedScatterStore)",
        sir_late_lanes_rules.RUN,
        r"SirPass::ControlFlowSimplify;", r"SirPass::PackedScatterStore;",
    ),
    (
        "lateLane_missing", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "is_none_or(|parallel| parallel.observe.is_empty())", "is_some_and(|parallel| parallel.observe.is_empty())",
        sir_late_lanes_rules.RUN,
        r"::is_none_or::", r"::is_some_and::",
    ),
    (
        "lateLane_start", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "block.0).max().unwrap_or(0)", "block.0).max().unwrap_or(1)",
        sir_late_lanes_rules.RUN,
        r"const 0_usize", r"const 1_usize",
    ),
    (
        "lateLane_calls", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "handles_calls(&BranchifyMuxPass)\n                || !pass_manager::makes_calls(unit)", "handles_calls(&BranchifyMuxPass)\n                || pass_manager::makes_calls(unit)",
        sir_late_lanes_rules.RUN,
        r"(switchInt\(move _\d+\) -> \[)0:(?= bb\d+, otherwise: bb\d+\];\s*\}\s*bb\d+: \{\s*_\d+ = run_late_branchify_mux)", r"\g<1>1:",
    ),
    (
        "lateLane_repair", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "handles_calls(&GuardedRegionSinkingPass)\n                || !pass_manager::makes_calls(unit)", "handles_calls(&GuardedRegionSinkingPass)\n                || pass_manager::makes_calls(unit)",
        sir_late_lanes_rules.RUN,
        r"(switchInt\(move _\d+\) -> \[)0:(?= bb\d+, otherwise: bb\d+\];\s*\}\s*bb\d+: \{\s*_\d+ = live_ranges::sink_pure_values_with_predicate_repair)", r"\g<1>1:",
    ),
    (
        "scatterLoop_mode", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if options.four_state || eu.verify_result().is_err()", "if !options.four_state || eu.verify_result().is_err()",
        sir_scatter_driver_rules.run,
        r"(= copy \(\(\*_3\)\.1: bool\);\s*switchInt\(move _\d+\) -> \[)0:", r"\g<1>1:",
    ),
    (
        "scatterLoop_error", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "eu.verify_result().is_err()", "eu.verify_result().is_ok()",
        sir_scatter_driver_rules.run,
        r"::is_err\(", r"::is_ok(",
    ),
    (
        "scatterLoop_begin", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "let mut pending_dce = false;", "let mut pending_dce = true;",
        sir_scatter_driver_rules.run,
        r"(drop\(_\d+\) -> \[return: bb\d+, unwind continue\];\s*\}\s*bb\d+: \{\s*_\d+ = const )false;", r"\1true;",
    ),
    (
        "scatterLoop_dirty", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "pending_dce = true;", "pending_dce = false;",
        sir_scatter_driver_rules.run,
        r"= const true;", r"= const false;",
    ),
    (
        "scatterLoop_sweep", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if pending_dce {", "if !pending_dce {",
        sir_scatter_driver_rules.run,
        r"(= copy _\d+;\s*switchInt\(move _\d+\) -> \[)0:", r"\g<1>1:",
    ),
    (
        "scatterLoop_clear", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "pending_dce = false;\n                continue;", "pending_dce = true;\n                continue;",
        sir_scatter_driver_rules.run,
        r"(prune_dead_pure_instructions\(copy _2\) -> \[return: (bb\d+),[\s\S]*?\n\s*\2: \{\s*_\d+ = const )false;", r"\1true;",
    ),
    (
        "scatterLoop_first", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "for store_index in 0..block.instructions.len()", "for store_index in 1..block.instructions.len()",
        sir_scatter_driver_rules.FIND,
        r"start: const 0_usize", r"start: const 1_usize",
    ),
    (
        "scatterLoop_empty", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "best.as_ref().is_none_or(|current: &ScatterPlan|", "best.as_ref().is_some_and(|current: &ScatterPlan|",
        sir_scatter_driver_rules.FIND,
        r"::is_none_or::", r"::is_some_and::",
    ),
    (
        "scatterLoop_gain", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "plan.benefit > current.benefit", "plan.benefit < current.benefit",
        sir_scatter_driver_rules.BETTER,
        r"Gt\(move ", r"Lt(move ",
    ),
    (
        "scatterLoop_tie", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "plan.benefit == current.benefit", "plan.benefit != current.benefit",
        sir_scatter_driver_rules.BETTER,
        r"Eq\(move ", r"Ne(move ",
    ),
    (
        "scatterLoop_order", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "< (current.block.0, current.store_index)", "> (current.block.0, current.store_index)",
        sir_scatter_driver_rules.BETTER,
        r"as PartialOrd>::lt\(", r"as PartialOrd>::gt(",
    ),
    (
        "scatterLoop_choose", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if replace {", "if !replace {",
        sir_scatter_driver_rules.FIND,
        r"(is_none_or::[^\n]+\n\s*\}\s*bb\d+: \{\s*switchInt\(copy _\d+\) -> \[)0:", r"\g<1>1:",
    ),
    (
        "pruneScatter_seed", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if !is_removable_pure(instruction) {\n                work.extend(instruction_uses(instruction));", "if is_removable_pure(instruction) {\n                work.extend(instruction_uses(instruction));",
        sir_scatter_prune_rules.PRUNE,
        r"(is_removable_pure\(copy _\d+\)[^\n]+\n\s*\}\s*bb\d+: \{\s*switchInt\(move _\d+\) -> \[)0:", r"\g<1>1:",
    ),
    (
        "pruneScatter_seen", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if !live.insert(register) {", "if live.insert(register) {",
        sir_scatter_prune_rules.PRUNE,
        r"(HashSet::<celox_sir::RegisterId,[^\n]+::insert\(move _\d+, copy _\d+\)[^\n]+\n\s*\}\s*bb\d+: \{\s*switchInt\(move _\d+\) -> \[)0:", r"\g<1>1:",
    ),
    (
        "pruneScatter_none", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "def_reg(instruction).is_none_or(|register| !live.contains(&register))", "def_reg(instruction).is_some_and(|register| !live.contains(&register))",
        sir_scatter_prune_rules.KEEP,
        r"::is_none_or::", r"::is_some_and::",
    ),
    (
        "pruneScatter_live", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "!live.contains(&register)", "live.contains(&register)",
        sir_scatter_prune_rules.DEAD,
        r"_0 = Not\(move (_\d+)\)", r"_0 = move \1",
    ),
    (
        "pruneScatter_erase", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if remove && let Some(register) = def_reg(instruction)", "if !remove && let Some(register) = def_reg(instruction)",
        sir_scatter_prune_rules.KEEP,
        r"(= copy _\d+;\s+switchInt\(move _\d+\) -> \[)0:", r"\g<1>1:",
    ),
    (
        "pruneScatter_keep", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "!remove\n        });", "remove\n        });",
        sir_scatter_prune_rules.KEEP,
        r"_0 = Not\(move (_\d+)\)", r"_0 = move \1",
    ),
    (
        "pruneScatter_register", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "!removed_registers.contains(register)", "removed_registers.contains(register)",
        sir_scatter_prune_rules.REGISTER,
        r"_0 = Not\(move (_\d+)\)", r"_0 = move \1",
    ),
    (
        "pruneScatter_effect", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "!instruction.has_side_effects()", "instruction.has_side_effects()",
        sir_scatter_prune_rules.PURE,
        r"_0 = Not\(move (_\d+)\)", r"_0 = move \1",
    ),
    (
        "pruneScatter_true", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "result.extend(true_block.1.iter().copied());", "result.extend(false_block.1.iter().copied());",
        sir_scatter_prune_rules.TERM,
        r"((_\d+) = &\(\(\(\*_1\) as Branch\)\.1:[^;]+;\s+(_\d+) = &\(\(\(\*_1\) as Branch\)\.2:[^;]+;[\s\S]*?= &\(\(\*)\2(?=\)\.1: std::vec::Vec<celox_sir::RegisterId>)", r"\1\3",
    ),
    (
        "pruneScatter_false", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "result.extend(false_block.1.iter().copied());", "result.extend(true_block.1.iter().copied());",
        sir_scatter_prune_rules.TERM,
        r"((_\d+) = &\(\(\(\*_1\) as Branch\)\.1:[^;]+;\s+(_\d+) = &\(\(\(\*_1\) as Branch\)\.2:[^;]+;[\s\S]*?= &\(\(\*)\3(?=\)\.1: std::vec::Vec<celox_sir::RegisterId>)", r"\1\2",
    ),
    (
        "applyScatter_counts", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "blocks.static_updates.len() != plan.rewrite.static_updates.len()", "blocks.static_updates.len() == plan.rewrite.static_updates.len()",
        sir_scatter_apply_rules.CHECK,
        r"Ne\(", r"Eq(",
    ),
    (
        "applyScatter_mode", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "conditional.is_none() && !plan.rewrite.static_updates.is_empty()", "conditional.is_some() && !plan.rewrite.static_updates.is_empty()",
        sir_scatter_apply_rules.APPLY,
        r"::is_none\(", r"::is_some(",
    ),
    (
        "applyScatter_tail", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "conditional.is_none() && !plan.rewrite.static_updates.is_empty()", "conditional.is_none() && plan.rewrite.static_updates.is_empty()",
        sir_scatter_apply_rules.APPLY,
        r"(StaticUpdate>::is_empty\([^\n]+\n\s*\}\s*bb\d+: \{\s*switchInt\(move _\d+\) -> \[)0:", r"\g<1>1:",
    ),
    (
        "applyScatter_suffix", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "let suffix_start = plan.store_index + plan.store_count", "let suffix_start = plan.store_index - plan.store_count",
        sir_scatter_apply_rules.APPLY,
        r"AddWithOverflow\(copy (_\d+), copy (_\d+)\)", r"SubWithOverflow(copy \1, copy \2)",
    ),
    (
        "applyScatter_first", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        ".first()\n            .map_or(blocks.suffix, |(decision, _)| *decision)", ".first()\n            .map_or(blocks.dynamic_update, |(decision, _)| *decision)",
        sir_scatter_apply_rules.APPLY,
        r"(::first\(copy _\d+\)[^;]+;\s*\}\s*bb\d+: \{\s*_\d+ = copy \(_\d+\.)1(?=: celox_sir::BlockId)", r"\g<1>0",
    ),
    (
        "applyScatter_entry", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        ".first()\n            .map_or(blocks.suffix, |(decision, _)| *decision)", ".first()\n            .map_or(blocks.suffix, |(_, decision)| *decision)",
        sir_scatter_apply_rules.FIRST,
        r"\.0: celox_sir::BlockId", r".1: celox_sir::BlockId",
    ),
    (
        "applyScatter_dynamic", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "true_block: (blocks.dynamic_update, Vec::new())", "true_block: (blocks.suffix, Vec::new())",
        sir_scatter_apply_rules.APPLY,
        r"(= move _\d+;\s*_\d+ = copy \(_\d+\.)0(?=: celox_sir::BlockId)", r"\g<1>1",
    ),
    (
        "applyScatter_join", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "instructions: plan.rewrite.update,\n                terminator: SIRTerminator::Jump(blocks.suffix", "instructions: plan.rewrite.update,\n                terminator: SIRTerminator::Jump(blocks.dynamic_update",
        sir_scatter_apply_rules.APPLY,
        r"(\.2: (?:std::vec::)?Vec<celox_sir::SIRInstruction<[^;]+;\s*_\d+ = copy \(_\d+\.)1(?=: celox_sir::BlockId)", r"\g<1>0",
    ),
    (
        "applyScatter_step", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        ".get(index + 1)\n                .map_or(blocks.suffix, |(decision, _)| *decision)", ".get(index + 2)\n                .map_or(blocks.suffix, |(decision, _)| *decision)",
        sir_scatter_apply_rules.APPLY,
        r"AddWithOverflow\(copy (_\d+), const 1_usize", r"AddWithOverflow(copy \1, const 2_usize",
    ),
    (
        "applyScatter_last", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        ".get(index + 1)\n                .map_or(blocks.suffix, |(decision, _)| *decision)", ".get(index + 1)\n                .map_or(blocks.dynamic_update, |(decision, _)| *decision)",
        sir_scatter_apply_rules.APPLY,
        r"(::get::<usize>\([^;]+;\s*\}\s*bb\d+: \{\s*_\d+ = copy \(_\d+\.)1(?=: celox_sir::BlockId)", r"\g<1>0",
    ),
    (
        "applyScatter_next", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        ".get(index + 1)\n                .map_or(blocks.suffix, |(decision, _)| *decision)", ".get(index + 1)\n                .map_or(blocks.suffix, |(_, decision)| *decision)",
        sir_scatter_apply_rules.NEXT,
        r"\.0: celox_sir::BlockId", r".1: celox_sir::BlockId",
    ),
    (
        "applyScatter_done", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "instructions: static_update.stores,\n                    terminator: SIRTerminator::Jump(blocks.suffix", "instructions: static_update.stores,\n                    terminator: SIRTerminator::Jump(blocks.dynamic_update",
        sir_scatter_apply_rules.APPLY,
        r"(\.1: (?:std::vec::)?Vec<celox_sir::SIRInstruction<[^;]+;\s*_\d+ = copy \(_\d+\.)1(?=: celox_sir::BlockId)", r"\g<1>0",
    ),
    (
        "scatterPlan_effects", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "!triggers.is_empty()", "triggers.is_empty()",
        sir_scatter_plan_rules.PLAN,
        r"(TriggerIdWithKind>::is_empty\(copy _\d+\) -> \[return: bb\d+, unwind continue\];\s*\}\s*bb\d+: \{\s*switchInt\(move _\d+\) -> \[)0:", r"\g<1>1:",
    ),
    (
        "scatterPlan_capture", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "!capture_sites.is_empty() || *width == 0", "capture_sites.is_empty() || *width == 0",
        sir_scatter_plan_rules.PLAN,
        r"(<u32>::is_empty\(copy _\d+\) -> \[return: bb\d+, unwind continue\];\s*\}\s*bb\d+: \{\s*switchInt\(move _\d+\) -> \[)0:", r"\g<1>1:",
    ),
    (
        "scatterPlan_zero", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "!capture_sites.is_empty() || *width == 0", "!capture_sites.is_empty() || *width != 0",
        sir_scatter_plan_rules.PLAN,
        r"(= copy \(\*_\d+\);\s*_\d+ = )Eq(?=\(move _\d+, const 0_usize)", r"\g<1>Ne",
    ),
    (
        "scatterPlan_index", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "let store_end = store_index.checked_add(store_count)?", "let store_end = store_index.checked_mul(store_count)?",
        sir_scatter_plan_rules.PLAN,
        r"checked_add\(copy _3, copy", r"checked_mul(copy _3, copy",
    ),
    (
        "scatterPlan_start", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "candidate_start != destination_start", "candidate_start == destination_start",
        sir_scatter_plan_rules.PLAN,
        r"(Vec<u32>\);\s*_\d+ = &_\d+;\s*_\d+ = &_\d+;\s*_\d+ = <&usize as PartialEq>::)ne", r"\g<1>eq",
    ),
    (
        "scatterPlan_width", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "candidate_width != width", "candidate_width == width",
        sir_scatter_plan_rules.PLAN,
        r"(bb\d+: \{\s*_\d+ = &_\d+;\s*_\d+ = &_\d+;\s*_\d+ = <&usize as PartialEq>::)ne", r"\g<1>eq",
    ),
    (
        "scatterPlan_packed", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "candidate_packed != packed", "candidate_packed == packed",
        sir_scatter_plan_rules.PLAN,
        r"(<&celox_sir::RegisterId as PartialEq>::)ne", r"\g<1>eq",
    ),
    (
        "scatterPlan_trigger", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "!candidate_triggers.is_empty()", "candidate_triggers.is_empty()",
        sir_scatter_plan_rules.PLAN,
        r"(TriggerIdWithKind>::is_empty\(copy _\d+\) -> \[return: bb\d+, unwind: bb\d+\];\s*\}\s*bb\d+: \{\s*switchInt\(move _\d+\) -> \[)0:", r"\g<1>1:",
    ),
    (
        "scatterPlan_observer", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "!candidate_capture_sites.is_empty()", "candidate_capture_sites.is_empty()",
        sir_scatter_plan_rules.PLAN,
        r"(<u32>::is_empty\(copy _\d+\) -> \[return: bb\d+, unwind: bb\d+\];\s*\}\s*bb\d+: \{\s*switchInt\(move _\d+\) -> \[)0:", r"\g<1>1:",
    ),
    (
        "scatterPlan_sameBlock", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "concat_site.block != block.id", "concat_site.block == block.id",
        sir_scatter_plan_rules.PLAN,
        r"(BlockId as PartialEq>::)ne", r"\g<1>eq",
    ),
    (
        "scatterPlan_order", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "concat_site.index >= store_index", "concat_site.index > store_index",
        sir_scatter_plan_rules.PLAN,
        r"Ge\(move (_\d+), copy _3\)", r"Gt(move \1, copy _3)",
    ),
    (
        "scatterPlan_minParts", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if lanes.len() < 2", "if lanes.len() < 3",
        sir_scatter_plan_rules.PLAN,
        r"Lt\(move (_\d+), const 2_usize", r"Lt(move \1, const 3_usize",
    ),
    (
        "scatterPlan_nonzero", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if lane_width == 0\n        || lanes", "if lane_width != 0\n        || lanes",
        sir_scatter_plan_rules.PLAN,
        r"Eq(\(copy _\d+, const 0_usize\)[\s\S]{1,300}?<Vec<celox_sir::RegisterId> as Deref>)", r"Ne\1",
    ),
    (
        "scatterPlan_equal", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "|lane| eu.register_map.get(lane).map(RegisterType::width) != Some(lane_width)", "|lane| eu.register_map.get(lane).map(RegisterType::width) == Some(lane_width)",
        sir_scatter_plan_rules.PART,
        r"(<Option<usize> as PartialEq>::)ne", r"\g<1>eq",
    ),
    (
        "scatterPlan_product", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "lane_width.checked_mul(lanes.len())? != *width", "lane_width.checked_add(lanes.len())? != *width",
        sir_scatter_plan_rules.PLAN,
        r"(::<celox_sir::RegisterId>::len\(copy _\d+\)[\s\S]{1,176}?impl usize>::)checked_mul", r"\g<1>checked_add",
    ),
    (
        "scatterPlan_total", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "lane_width.checked_mul(lanes.len())? != *width", "lane_width.checked_mul(lanes.len())? == *width",
        sir_scatter_plan_rules.PLAN,
        r"(as Continue\).0: usize\);\s*_\d+ = copy \(\*_\d+\);\s*_\d+ = )Ne(?=\(copy _\d+, move _\d+\))", r"\g<1>Eq",
    ),
    (
        "scatterPlan_clear", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "clear.is_some_and(|known| {\n        !known.contains(&first.selector)", "clear.is_none_or(|known| {\n        !known.contains(&first.selector)",
        sir_scatter_plan_rules.PLAN,
        r"(Option::<&std::collections::HashSet<[^;\n]+?>::)is_some_and", r"\g<1>is_none_or",
    ),
    (
        "scatterPlan_gateMask", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "first.gate.is_some_and(|gate| !known.contains(&gate))", "first.gate.is_none_or(|gate| !known.contains(&gate))",
        sir_scatter_plan_rules.MASK,
        r"is_some_and", r"is_none_or",
    ),
    (
        "scatterPlan_selector", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "selector_width == 0 || selector_width > 64", "selector_width != 0 || selector_width > 64",
        sir_scatter_plan_rules.PLAN,
        r"Eq(\(copy (_\d+), const 0_usize\)[\s\S]{1,164}?Gt\(copy \2, const 64_usize)", r"Ne\1",
    ),
    (
        "scatterPlan_bits", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "selector_width == 0 || selector_width > 64", "selector_width == 0 || selector_width >= 64",
        sir_scatter_plan_rules.PLAN,
        r"Gt\(copy (_\d+), const 64_usize", r"Ge(copy \1, const 64_usize",
    ),
    (
        "scatterPlan_range", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "matches.len().checked_sub(1)?", "matches.len().checked_sub(2)?",
        sir_scatter_plan_rules.PLAN,
        r"checked_sub\(move (_\d+), const 1_usize", r"checked_sub(move \1, const 2_usize",
    ),
    (
        "scatterPlan_last", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if last_key > maximum_key", "if last_key >= maximum_key",
        sir_scatter_plan_rules.PLAN,
        r"(as Continue\)\.0: u64\);\s*_\d+ = copy _\d+;\s*_\d+ = )Gt", r"\1Ge",
    ),
    (
        "scatterPlan_stride", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "let lane_offset = lane_width.checked_mul(lane)?", "let lane_offset = lane_width.checked_add(lane)?",
        sir_scatter_plan_rules.PLAN,
        r"(LaneMatch\);\s*_\d+ = core::num::<impl usize>::)checked_mul", r"\1checked_add",
    ),
    (
        "scatterPlan_gate", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "matched.gate != gate", "matched.gate == gate",
        sir_scatter_plan_rules.PLAN,
        r"(RegisterId> as PartialEq>::)ne", r"\g<1>eq",
    ),
    (
        "scatterPlan_keyReg", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "matched.selector != first.selector", "matched.selector == first.selector",
        sir_scatter_plan_rules.PLAN,
        r"(\.1: celox_sir::RegisterId\);\s*_\d+ = <celox_sir::RegisterId as PartialEq>::)ne", r"\g<1>eq",
    ),
    (
        "scatterPlan_replacement", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "matched.value != value", "matched.value == value",
        sir_scatter_plan_rules.PLAN,
        r"(\.3: celox_sir::RegisterId\);\s*_\d+ = &_\d+;\s*_\d+ = <celox_sir::RegisterId as PartialEq>::)ne", r"\g<1>eq",
    ),
    (
        "scatterPlan_literal", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "matched.key != first.key.checked_add", "matched.key == first.key.checked_add",
        sir_scatter_plan_rules.PLAN,
        r"(as Continue\).0: u64\);\s*_\d+ = )Ne", r"\g<1>Eq",
    ),
    (
        "scatterPlan_root", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "matched.base.root != base_root", "matched.base.root == base_root",
        sir_scatter_plan_rules.PLAN,
        r"(\.0: celox_sir::RegisterId\);\s*_\d+ = &_\d+;\s*_\d+ = <celox_sir::RegisterId as PartialEq>::)ne", r"\g<1>eq",
    ),
    (
        "scatterPlan_interval", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "matched.base.offset != base_start.checked_add", "matched.base.offset == base_start.checked_add",
        sir_scatter_plan_rules.PLAN,
        r"(as Continue\).0: usize\);\s*_\d+ = )Ne(?=\(move _\d+, copy _\d+)", r"\g<1>Eq",
    ),
    (
        "scatterPlan_base", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "matched.base.offset != base_start.checked_add(lane_offset)", "matched.base.offset != base_start.checked_mul(lane_offset)",
        sir_scatter_plan_rules.PLAN,
        r"(\.1: usize\);\s*_\d+ = core::num::<impl usize>::)checked_add", r"\g<1>checked_mul",
    ),
    (
        "scatterPlan_size", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if eu.register_map.get(&value)?.width() != lane_width", "if eu.register_map.get(&value)?.width() == lane_width",
        sir_scatter_plan_rules.PLAN,
        r"(RegisterType::width\(copy _\d+\) -> \[return: (bb\d+)[\s\S]{1,420}?\2: \{\s*_\d+ = )Ne", r"\1Eq",
    ),
    (
        "scatterPlan_past", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "base_start.checked_add(*width)? > eu.register_map.get(&base_root)", "base_start.checked_add(*width)? >= eu.register_map.get(&base_root)",
        sir_scatter_plan_rules.PLAN,
        r"(RegisterType::width\(copy _\d+\) -> \[return: (bb\d+)[\s\S]{1,420}?\2: \{\s*_\d+ = )Gt", r"\1Ge",
    ),
    (
        "scatterPlan_element", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "element_width != lane_width", "element_width == lane_width",
        sir_scatter_plan_rules.PLAN,
        r"(as Some\).0: usize\);\s*_\d+ = )Ne", r"\g<1>Eq",
    ),
    (
        "scatterPlan_align", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "destination_start % element_width != 0", "destination_start % element_width == 0",
        sir_scatter_plan_rules.PLAN,
        r"Ne\(move (_\d+), const 0_usize", r"Eq(move \1, const 0_usize",
    ),
    (
        "scatterPlan_consistent", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "|&candidate| candidate != element_width", "|&candidate| candidate == element_width",
        sir_scatter_plan_rules.ARRAY,
        r"Ne\(", r"Eq(",
    ),
    (
        "scatterPlan_gateWidth", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "width: 1,\n                signed: false\n            })\n        )", "width: 2,\n                signed: false\n            })\n        )",
        sir_scatter_plan_rules.PLAN,
        r"(as Bit\)\.0: usize\)\) -> \[)1:", r"\g<1>2:",
    ),
    (
        "scatterPlan_gateSigned", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "width: 1,\n                signed: false\n            })\n        )", "width: 1,\n                signed: true\n            })\n        )",
        sir_scatter_plan_rules.PLAN,
        r"(as Bit\)\.1: bool\)\) -> \[)0:", r"\g<1>1:",
    ),
    (
        "scatterPlan_dynamic", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "let dynamic_update = max_block.checked_add(1)?", "let dynamic_update = max_block.checked_add(2)?",
        sir_scatter_plan_rules.PLAN,
        r"checked_add\(copy (_\d+), const 1_usize", r"checked_add(copy \1, const 2_usize",
    ),
    (
        "scatterPlan_suffix", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "let suffix = max_block.checked_add(2)?", "let suffix = max_block.checked_add(1)?",
        sir_scatter_plan_rules.PLAN,
        r"checked_add\(copy (_\d+), const 2_usize", r"checked_add(copy \1, const 1_usize",
    ),
    (
        "scatterPlan_slots", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "checked_add(rewrite.static_updates.len().checked_mul(2)?)?", "checked_add(rewrite.static_updates.len().checked_mul(1)?)?",
        sir_scatter_plan_rules.PLAN,
        r"checked_mul\(move (_\d+), const 2_usize", r"checked_mul(move \1, const 1_usize",
    ),
    (
        "scatterPlan_limit", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if last > u32::MAX as usize", "if last >= u32::MAX as usize",
        sir_scatter_plan_rules.PLAN,
        r"(impl u32>::MAX as usize \(IntToInt\);\s*_\d+ = )Gt", r"\g<1>Ge",
    ),
    (
        "scatterPlan_testId", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "let decision = max_block.checked_add(3 + index * 2)?", "let decision = max_block.checked_add(4 + index * 2)?",
        sir_scatter_plan_rules.LABEL,
        r"AddWithOverflow\(const 3_usize", r"AddWithOverflow(const 4_usize",
    ),
    (
        "scatterPlan_writeId", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "let update = max_block.checked_add(4 + index * 2)?", "let update = max_block.checked_add(3 + index * 2)?",
        sir_scatter_plan_rules.LABEL,
        r"AddWithOverflow\(const 4_usize", r"AddWithOverflow(const 3_usize",
    ),
    (
        "scatterPlan_benefit", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if removed_cost <= introduced_cost", "if removed_cost < introduced_cost",
        sir_scatter_plan_rules.PLAN,
        r"Le\(copy (_\d+), copy (_\d+)\)", r"Lt(copy \1, copy \2)",
    ),
    (
        "sliceMatch_base", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "inner_slice == outer_slice", "inner_slice != outer_slice",
        sir_low_slice_rules.LANE,
        r"BitSlice as PartialEq>::eq", r"BitSlice as PartialEq>::ne",
    ),
    (
        "sliceMatch_match", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "eu.register_map.get(value).map(RegisterType::width) == Some(lane_width)", "eu.register_map.get(value).map(RegisterType::width) != Some(lane_width)",
        sir_low_slice_rules.LANE,
        r"Option<usize> as PartialEq>::eq", r"Option<usize> as PartialEq>::ne",
    ),
    (
        "sliceMatch_direct", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "eu.register_map.get(outer_true).map(RegisterType::width) != Some(lane_width)", "eu.register_map.get(outer_true).map(RegisterType::width) == Some(lane_width)",
        sir_low_slice_rules.LANE,
        r"Option<usize> as PartialEq>::ne", r"Option<usize> as PartialEq>::eq",
    ),
    (
        "sliceMatch_initial", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "let mut offset = 0usize;", "let mut offset = 1usize;",
        sir_low_slice_rules.RESOLVE,
        r"const 0_usize;", r"const 1_usize;",
    ),
    (
        "sliceMatch_range", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if offset.checked_add(width)? > eu", "if offset.checked_add(width)? >= eu",
        sir_low_slice_rules.RESOLVE,
        r"= Gt\(", r"= Ge(",
    ),
    (
        "sliceMatch_size", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if *slice_width >= width", "if *slice_width < width",
        sir_low_slice_rules.RESOLVE,
        r"= Ge\(", r"= Lt(",
    ),
    (
        "sliceMatch_slice", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "offset.checked_add(*slice_offset)", "offset.checked_mul(*slice_offset)",
        sir_low_slice_rules.RESOLVE,
        r"checked_add\(move (_\d+), move", r"checked_mul(move \1, move",
    ),
    (
        "sliceMatch_shift", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "SIRInstruction::Binary(_, source, BinaryOp::Shr, amount)", "SIRInstruction::Binary(_, source, BinaryOp::Shl, amount)",
        sir_low_slice_rules.RESOLVE,
        r", 11: bb", r", 10: bb",
    ),
    (
        "sliceMatch_distance", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "offset.checked_add(amount)", "offset.checked_mul(amount)",
        sir_low_slice_rules.RESOLVE,
        r"checked_add\(move (_\d+), copy (?!_4\))(_\d+)\)", r"checked_mul(move \1, copy \2)",
    ),
    (
        "sliceMatch_mask", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "SIRInstruction::Binary(_, lhs, BinaryOp::And, rhs)", "SIRInstruction::Binary(_, lhs, BinaryOp::Or, rhs)",
        sir_low_slice_rules.RESOLVE,
        r"\[7: bb", r"[8: bb",
    ),
    (
        "sliceMatch_align", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "low_mask(width) << offset", "low_mask(width) >> offset",
        sir_low_slice_rules.RESOLVE,
        r"Shl<usize>>::shl", r"Shr<usize>>::shr",
    ),
    (
        "sliceMatch_merge", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "(&mask & &needed) != needed", "(&mask | &needed) != needed",
        sir_low_slice_rules.RESOLVE,
        r"BitAnd>::bitand", r"BitOr>::bitor",
    ),
    (
        "sliceMatch_test", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "(&mask & &needed) != needed", "(&mask & &needed) == needed",
        sir_low_slice_rules.RESOLVE,
        r"BigUint as PartialEq>::ne", r"BigUint as PartialEq>::eq",
    ),
    (
        "sliceMatch_finish", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "offset.checked_add(width)? <= eu", "offset.checked_add(width)? < eu",
        sir_low_slice_rules.RESOLVE,
        r"= Le\(", r"= Lt(",
    ),
    (
        "sliceMatch_ones", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "(BigUint::one() << width) - BigUint::one()", "(BigUint::one() << width) + BigUint::one()",
        sir_low_slice_rules.MASK,
        r"Sub>::sub", r"Add>::add",
    ),
    (
        "selector_op", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "let SIRInstruction::Binary(result, lhs, BinaryOp::Eq, rhs)", "let SIRInstruction::Binary(result, lhs, BinaryOp::Ne, rhs)",
        sir_selector_rules.MATCH,
        r"\[13: bb", r"[14: bb",
    ),
    (
        "selector_result", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "get(result)?.width() != 1", "get(result)?.width() != 2",
        sir_selector_rules.MATCH,
        r"(Ne\(move _\d+, const )1_usize", r"\g<1>2_usize",
    ),
    (
        "selector_compare", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if compare_width == 0", "if compare_width != 0",
        sir_selector_rules.MATCH,
        r"Eq\(copy (_\d+), const 0_usize(?=[\s\S]{32,370}?HashMap)", r"Ne(copy \1, const 0_usize",
    ),
    (
        "selector_same", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "get(&key_reg)?.width() != compare_width", "get(&key_reg)?.width() == compare_width",
        sir_selector_rules.MATCH,
        r"Ne\(move (_\d+), copy", r"Eq(move \1, copy",
    ),
    (
        "selector_root", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "selector_width == 0 || !fits_width", "selector_width != 0 || !fits_width",
        sir_selector_rules.MATCH,
        r"Eq\(copy (_\d+), const 0_usize(?=[\s\S]{30,300}?::fits_width)", r"Ne(copy \1, const 0_usize",
    ),
    (
        "selector_high", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "high.iter().any(|part|", "high.iter().all(|part|",
        sir_selector_rules.SELECTOR,
        r"::any::<", r"::all::<",
    ),
    (
        "selector_total", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "sum.checked_add(eu.register_map.get(part)?.width())", "sum.checked_mul(eu.register_map.get(part)?.width())",
        sir_selector_rules.SUM,
        r"::checked_add", r"::checked_mul",
    ),
    (
        "selector_length", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "get(dst).map(RegisterType::width) != Some(total)", "get(dst).map(RegisterType::width) == Some(total)",
        sir_selector_rules.SELECTOR,
        r"PartialEq>::ne", r"PartialEq>::eq",
    ),
    (
        "selector_unknown", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "is_none_or(|value| !value.is_zero())", "is_some_and(|value| !value.is_zero())",
        sir_selector_rules.NONZERO,
        r"::is_none_or", r"::is_some_and",
    ),
    (
        "selector_slice", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "Slice(dst, source, 0, width)", "Slice(dst, source, 1, width)",
        sir_selector_rules.SELECTOR,
        r"( as Slice\)\.2: usize\)\) -> \[)0:", r"\g<1>1:",
    ),
    (
        "selector_source", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "*width\n                    == eu", "*width\n                    != eu",
        sir_selector_rules.SELECTOR,
        r"= Eq\(", r"= Ne(",
    ),
    (
        "selector_nonzero", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "source.width() != 0 && destination.width()", "source.width() == 0 && destination.width()",
        sir_selector_rules.IDENT,
        r"= Ne\(", r"= Eq(",
    ),
    (
        "selector_extent", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "destination.width() >= source.width()", "destination.width() < source.width()",
        sir_selector_rules.IDENT,
        r"= Ge\(", r"= Lt(",
    ),
    (
        "selector_fit", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "value.bits() <= width as u64", "value.bits() > width as u64",
        sir_selector_rules.FITS,
        r"= Le\(", r"= Gt(",
    ),
    (
        "exactEval_shr", "celox-sir-opt/src/optimizer/passes/analysis/exact_value.rs",
        "| BinaryOp::Shr),", "| BinaryOp::Sar),",
        sir_exact_rules.COMPUTE,
        r", 11: bb", r", 12: bb",
    ),
    (
        "exactEval_fits", "celox-sir-opt/src/optimizer/passes/analysis/exact_value.rs",
        "value.bits() <= width", "value.bits() > width",
        sir_exact_rules.TRUNCATE,
        r"= Le\(", r"= Gt(",
    ),
    (
        "exactEval_mask", "celox-sir-opt/src/optimizer/passes/analysis/exact_value.rs",
        "value & ((BigUint", "value | ((BigUint",
        sir_exact_rules.TRUNCATE,
        r"BitAnd>::bitand", r"BitOr>::bitor",
    ),
    (
        "exactEval_minus", "celox-sir-opt/src/optimizer/passes/analysis/exact_value.rs",
        "width) - 1u8", "width) - 0u8",
        sir_exact_rules.TRUNCATE,
        r"1_u8", r"0_u8",
    ),
    (
        "exactEval_root", "celox-sir-opt/src/optimizer/passes/analysis/exact_value.rs",
        "vec![(root, false)]", "vec![(root, true)]",
        sir_exact_rules.EVALUATE,
        r"copy _2, const false", r"copy _2, const true",
    ),
    (
        "exactEval_parent", "celox-sir-opt/src/optimizer/passes/analysis/exact_value.rs",
        "pending.push((reg, true))", "pending.push((reg, false))",
        sir_exact_rules.EVALUATE,
        r"const true\);", r"const false);",
    ),
    (
        "exactEval_child", "celox-sir-opt/src/optimizer/passes/analysis/exact_value.rs",
        "pending.push((operand, false))", "pending.push((operand, true))",
        sir_exact_rules.CHILD,
        r"copy _2, const false", r"copy _2, const true",
    ),
    (
        "exactEval_width", "celox-sir-opt/src/optimizer/passes/analysis/exact_value.rs",
        "if width == 0", "if width != 0",
        sir_exact_rules.COMPUTE,
        r"= Eq\(", r"= Ne(",
    ),
    (
        "exactEval_clear", "celox-sir-opt/src/optimizer/passes/analysis/exact_value.rs",
        "if value.mask.is_zero()", "if value.payload.is_zero()",
        sir_exact_rules.COMPUTE,
        r"(= &\(\(\*_\d+\))\.1: num_bigint::BigUint\);", r"\1.0: num_bigint::BigUint);",
    ),
    (
        "exactEval_literal", "celox-sir-opt/src/optimizer/passes/analysis/exact_value.rs",
        "truncate(value.payload.clone()", "truncate(value.mask.clone()",
        sir_exact_rules.COMPUTE,
        r"(= &\(\*?[\w()*]+)\.0: num_bigint::BigUint\);", r"\1.1: num_bigint::BigUint);",
    ),
    (
        "exactEval_mode", "celox-sir-opt/src/optimizer/passes/analysis/exact_value.rs",
        "ty.is_signed(),\n                false,", "ty.is_signed(),\n                true,",
        sir_exact_rules.COMPUTE,
        r"(alu_binary\([^\n]+const )false", r"\1true",
    ),
    (
        "exactEval_slice", "celox-sir-opt/src/optimizer/passes/analysis/exact_value.rs",
        "get(src)? >> offset", "get(src)? << offset",
        sir_exact_rules.COMPUTE,
        r"Shr<&usize>>::shr", r"Shl<&usize>>::shl",
    ),
    (
        "exactEval_shift", "celox-sir-opt/src/optimizer/passes/analysis/exact_value.rs",
        "result << types", "result >> types",
        sir_exact_rules.COMPUTE,
        r"Shl<usize>>::shl", r"Shr<usize>>::shr",
    ),
    (
        "exactEval_join", "celox-sir-opt/src/optimizer/passes/analysis/exact_value.rs",
        "width()) | get(arg)", "width()) & get(arg)",
        sir_exact_rules.COMPUTE,
        r"BitOr<&num_bigint::BigUint>>::bitor", r"BitAnd<&num_bigint::BigUint>>::bitand",
    ),
    (
        "exactEval_output", "celox-sir-opt/src/optimizer/passes/analysis/exact_value.rs",
        "value.mask.is_zero().then_some(value.payload)", "value.payload.is_zero().then_some(value.payload)",
        sir_exact_rules.COMPUTE,
        r"(= &\(_\d+)\.1: num_bigint::BigUint\);", r"\1.0: num_bigint::BigUint);",
    ),
    (
        "exactEval_payload", "celox-sir-opt/src/optimizer/passes/analysis/exact_value.rs",
        "then_some(value.payload)", "then_some(value.mask)",
        sir_exact_rules.COMPUTE,
        r"(= move \(_\d+)\.0: num_bigint::BigUint\);", r"\1.1: num_bigint::BigUint);",
    ),
    (
        "build_fresh", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "next = next.checked_add(1)?;", "next = next.checked_add(0)?;",
        sir_scatter_build_rules.ALLOCATE,
        r"1_usize", r"0_usize",
    ),
    (
        "build_base", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if base_start == 0 && width == base_root_width", "if base_start != 0 && width == base_root_width",
        sir_scatter_build_rules.BUILD,
        r"Eq\(copy _7,", r"Ne(copy _7,",
    ),
    (
        "build_width", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if base_start == 0 && width == base_root_width", "if base_start == 0 && width != base_root_width",
        sir_scatter_build_rules.BUILD,
        r"Eq\(copy _4,", r"Ne(copy _4,",
    ),
    (
        "build_direct", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "let selector64 = if selector_width == 64", "let selector64 = if selector_width == 63",
        sir_scatter_build_rules.BUILD,
        r"(Eq\(copy _\d+, const )64_usize", r"\g<1>63_usize",
    ),
    (
        "build_size", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "let widened = alloc(RegisterType::Bit {\n            width: 64,\n            signed: false,", "let widened = alloc(RegisterType::Bit {\n            width: 63,\n            signed: false,",
        sir_scatter_build_rules.BUILD,
        r"(Eq\(copy _\d+, const 64_usize\)[\s\S]{40,475}?width: const )64_usize", r"\g<1>63_usize",
    ),
    (
        "build_sign", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "let widened = alloc(RegisterType::Bit {\n            width: 64,\n            signed: false,", "let widened = alloc(RegisterType::Bit {\n            width: 64,\n            signed: true,",
        sir_scatter_build_rules.BUILD,
        r"(Eq\(copy _\d+, const 64_usize\)[\s\S]{40,475}?signed: const )false", r"\1true",
    ),
    (
        "build_extend", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "Unary(widened, UnaryOp::Ident, selector)", "Unary(widened, UnaryOp::Minus, selector)",
        sir_scatter_build_rules.BUILD,
        r"= Ident;", r"= Minus;",
    ),
    (
        "build_scalar", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        ".any(|address| !unpacked_element_widths", ".all(|address| !unpacked_element_widths",
        sir_scatter_build_rules.BUILD,
        r"::any(?=::<\{closure@[^>]*\}>[^\n]+\s*\}\s+bb\d+: \{\s*_\d+ = core::slice)", r"::all",
    ),
    (
        "build_array", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        ".any(|address| unpacked_element_widths", ".all(|address| unpacked_element_widths",
        sir_scatter_build_rules.BUILD,
        r"::any(?=::<\{closure@[^>]*\}>[^\n]+\s*\}\s+bb\d+: \{\s*switchInt)", r"::all",
    ),
    (
        "build_unit", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "} else if lane_width == 1 {", "} else if lane_width == 2 {",
        sir_scatter_build_rules.BUILD,
        r"Eq\(copy _5, const 1_usize", r"Eq(copy _5, const 2_usize",
    ),
    (
        "build_multiply", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "selector64,\n            BinaryOp::Mul", "selector64,\n            BinaryOp::Add",
        sir_scatter_build_rules.BUILD,
        r"BinaryOp::Mul;", r"BinaryOp::Add;",
    ),
    (
        "build_origin", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "first_key.checked_mul(lane_width_u64)", "first_key.checked_add(lane_width_u64)",
        sir_scatter_build_rules.BUILD,
        r"impl u64>::checked_mul", r"impl u64>::checked_add",
    ),
    (
        "build_direction", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "destination_origin >= key_origin", "destination_origin < key_origin",
        sir_scatter_build_rules.BUILD,
        r"(as Continue\)\.0: u64\);\s*_\d+ = )Ge\(", r"\1Lt(",
    ),
    (
        "build_plus", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "(BinaryOp::Add, destination_origin", "(BinaryOp::Sub, destination_origin",
        sir_scatter_build_rules.BUILD,
        r"(as Continue\)\.0: u64\);\s*_\d+ = Ge\([^\n]+[\s\S]{10,420}?)BinaryOp::Add", r"\1BinaryOp::Sub",
    ),
    (
        "build_minus", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "(BinaryOp::Sub, key_origin", "(BinaryOp::Add, key_origin",
        sir_scatter_build_rules.BUILD,
        r"BinaryOp::Sub(?=;[\s\S]{20,460}?: u64\))", r"BinaryOp::Add",
    ),
    (
        "build_skip", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "} else if bias == 0", "} else if bias == 1",
        sir_scatter_build_rules.BUILD,
        r"(Eq\(copy _\d+, const )0_u64", r"\g<1>1_u64",
    ),
    (
        "build_units", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "destination_start.checked_div(lane_width)", "destination_start.checked_mul(lane_width)",
        sir_scatter_build_rules.BUILD,
        r"checked_div\(copy _3,", r"checked_mul(copy _3,",
    ),
    (
        "build_order", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "destination_element >= first_key", "destination_element < first_key",
        sir_scatter_build_rules.BUILD,
        r"(as Continue\)\.0: usize\);\s*_\d+ = )Ge\(", r"\1Lt(",
    ),
    (
        "build_increase", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "(BinaryOp::Add, destination_element", "(BinaryOp::Sub, destination_element",
        sir_scatter_build_rules.BUILD,
        r"(as Continue\)\.0: usize\);\s*_\d+ = Ge\([^\n]+[\s\S]{10,420}?)BinaryOp::Add", r"\1BinaryOp::Sub",
    ),
    (
        "build_decrease", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "(BinaryOp::Sub, first_key", "(BinaryOp::Add, first_key",
        sir_scatter_build_rules.BUILD,
        r"BinaryOp::Sub(?=;[\s\S]{20,460}?: usize\))", r"BinaryOp::Add",
    ),
    (
        "build_zero", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if index_bias == 0", "if index_bias == 1",
        sir_scatter_build_rules.BUILD,
        r"(\.1: usize\);\s*_\d+ = Eq\(copy _\d+, const )0_usize", r"\g<1>1_usize",
    ),
    (
        "build_low", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if first_key != 0 {", "if first_key == 0 {",
        sir_scatter_build_rules.BUILD,
        r"Ne\(copy _9,", r"Eq(copy _9,",
    ),
    (
        "build_lower", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "BinaryOp::GeU, key", "BinaryOp::GtU, key",
        sir_scatter_build_rules.BUILD,
        r"= GeU;", r"= GtU;",
    ),
    (
        "build_high", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if dynamic_last_key != maximum_key", "if dynamic_last_key == maximum_key",
        sir_scatter_build_rules.BUILD,
        r"Ne\(copy _10, copy _11", r"Eq(copy _10, copy _11",
    ),
    (
        "build_upper", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "BinaryOp::LeU, key", "BinaryOp::LtU, key",
        sir_scatter_build_rules.BUILD,
        r"= LeU;", r"= LtU;",
    ),
    (
        "build_exact", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "selector,\n            BinaryOp::Eq,\n            key,", "selector,\n            BinaryOp::Ne,\n            key,",
        sir_scatter_build_rules.BUILD,
        r"BinaryOp::Eq;", r"BinaryOp::Ne;",
    ),
    (
        "build_lane", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "peeled_key.checked_sub(first_key)", "peeled_key.checked_add(first_key)",
        sir_scatter_build_rules.BUILD,
        r"impl u64>::checked_sub", r"impl u64>::checked_add",
    ),
    (
        "build_bias", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "destination_start.checked_add(lane_width.checked_mul(lane)?)?;\n        static_updates.push", "destination_start.checked_mul(lane_width.checked_mul(lane)?)?;\n        static_updates.push",
        sir_scatter_build_rules.BUILD,
        r"checked_add\(copy _3,", r"checked_mul(copy _3,",
    ),
    (
        "build_stride", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "destination_start.checked_add(lane_width.checked_mul(lane)?)?;\n        static_updates.push", "destination_start.checked_add(lane_width.checked_add(lane)?)?;\n        static_updates.push",
        sir_scatter_build_rules.BUILD,
        r"checked_mul\(copy _5,", r"checked_add(copy _5,",
    ),
    (
        "build_intra", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "element_width,\n                    bit_offset: 0", "element_width,\n                    bit_offset: 1",
        sir_scatter_build_rules.UPDATE,
        r"bit_offset: const 0_usize", r"bit_offset: const 1_usize",
    ),
    (
        "build_conditional", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "let update = if condition.is_some()", "let update = if condition.is_none()",
        sir_scatter_build_rules.BUILD,
        r"::is_some\(", r"::is_none(",
    ),
    (
        "build_gate", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "BinaryOp::LogicAnd,\n        rhs,", "BinaryOp::LogicOr,\n        rhs,",
        sir_scatter_build_rules.COMBINE,
        r"BinaryOp::LogicAnd;", r"BinaryOp::LogicOr;",
    ),
    (
        "peel_width", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if lane_width > 57", "if lane_width >= 57",
        sir_peel_rules.PLAN,
        r"Gt\(copy (_\d+), const 57_usize", r"Ge(copy \1, const 57_usize",
    ),
    (
        "peel_limit", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "if lane_width > 57", "if lane_width > 58",
        sir_peel_rules.PLAN,
        r"57_usize", r"58_usize",
    ),
    (
        "peel_stop", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "checked_add(*width)?.div_ceil(8)", "checked_add(*width)?.div_ceil(7)",
        sir_peel_rules.PLAN,
        r"(div_ceil\(copy _\d+, const )8_usize", r"\g<1>7_usize",
    ),
    (
        "peel_shift", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "lane_width.checked_add(7)", "lane_width.checked_add(6)",
        sir_peel_rules.PLAN,
        r"const 7_usize", r"const 6_usize",
    ),
    (
        "peel_from", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "(0..matches.len())", "(1..matches.len())",
        sir_peel_rules.PLAN,
        r"(Range::<usize> \{ start: const )0_usize(?=[\s\S]{0,475}::take_while)", r"\g<1>1_usize",
    ),
    (
        "peel_count", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        ".take_while(|&lane|", ".skip_while(|&lane|",
        sir_peel_rules.PLAN,
        r"::take_while", r"::skip_while",
    ),
    (
        "peel_zero", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "dynamic_lanes == 0", "dynamic_lanes != 0",
        sir_peel_rules.PLAN,
        r"(Iterator>::count\(move _\d+\)[^\n]+\s*}\s+bb\d+: \{\s*_\d+ = )Eq(?=\(copy _\d+, const 0_usize)", r"\1Ne",
    ),
    (
        "peel_rest", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "(dynamic_lanes..matches.len()).any(", "(dynamic_lanes..matches.len()).all(",
        sir_peel_rules.PLAN,
        r"(<std::ops::Range<usize> as Iterator>::)any", r"\1all",
    ),
    (
        "peel_upper", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "dynamic_lanes.checked_sub(1)", "dynamic_lanes.checked_sub(0)",
        sir_peel_rules.PLAN,
        r"(checked_sub\(copy _\d+, const )1_usize", r"\g<1>0_usize",
    ),
    (
        "peel_lane", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "key.checked_sub(first.key)", "key.checked_add(first.key)",
        sir_peel_rules.PLAN,
        r"impl u64>::checked_sub", r"impl u64>::checked_add",
    ),
    (
        "peel_base", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "destination_start.checked_add(lane_width.checked_mul(lane)?)?;\n        let intra = bit_offset % 8;", "destination_start.checked_mul(lane_width.checked_mul(lane)?)?;\n        let intra = bit_offset % 8;",
        sir_peel_rules.PLAN,
        r"(impl usize>::)checked_add(?=\(move _\d+, copy _\d+\)[\s\S]{300,740}?Eq\(const 8_usize)", r"\1checked_mul",
    ),
    (
        "peel_stride", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "destination_start.checked_add(lane_width.checked_mul(lane)?)?;\n        let intra = bit_offset % 8;", "destination_start.checked_add(lane_width.checked_add(lane)?)?;\n        let intra = bit_offset % 8;",
        sir_peel_rules.PLAN,
        r"(= copy \(\*_\d+\);\s*_\d+ = core::num::<impl usize>::)checked_mul(?=\(copy _\d+, copy _\d+\))", r"\1checked_add",
    ),
    (
        "peel_intra", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "let intra = bit_offset % 8", "let intra = bit_offset % 7",
        sir_peel_rules.PLAN,
        r"(Eq\(const )8(_usize, const 0_usize\);[\s\S]{30,560}?Rem\(copy _\d+, const )8_usize", r"\g<1>7\g<2>7_usize",
    ),
    (
        "peel_start", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "bit_offset\n            .div_euclid(8)", "bit_offset\n            .div_euclid(7)",
        sir_peel_rules.PLAN,
        r"(div_euclid\(copy _\d+, const )8_usize", r"\g<1>7_usize",
    ),
    (
        "peel_extend", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        ".checked_add(bytes)", ".checked_mul(bytes)",
        sir_peel_rules.PLAN,
        r"(div_euclid\(copy _\d+, const 8_usize\)[\s\S]{20,390}?impl usize>::)checked_add", r"\1checked_mul",
    ),
    (
        "peel_overflow", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        ".is_none_or(|end| end > destination_end)", ".is_some_and(|end| end > destination_end)",
        sir_peel_rules.PLAN,
        r"Option::<usize>::is_none_or", r"Option::<usize>::is_some_and",
    ),
    (
        "peel_boundary", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "|end| end > destination_end", "|end| end >= destination_end",
        sir_peel_rules.END,
        r"= Gt\(", r"= Ge(",
    ),
    (
        "scatter_byte_min", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "1..=8 => Some(1),", "2..=8 => Some(1),",
        sir_scatter_rules.NATIVE,
        r"Le\(const 1_usize", r"Le(const 2_usize",
    ),
    (
        "scatter_byte_max", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "1..=8 => Some(1),", "1..=7 => Some(1),",
        sir_scatter_rules.NATIVE,
        r"(Le\(copy _1, const )8_usize", r"\g<1>7_usize",
    ),
    (
        "scatter_byte_size", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "1..=8 => Some(1),", "1..=8 => Some(2),",
        sir_scatter_rules.NATIVE,
        r"Some\(const 1_usize", r"Some(const 2_usize",
    ),
    (
        "scatter_half_min", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "9..=16 => Some(2),", "10..=16 => Some(2),",
        sir_scatter_rules.NATIVE,
        r"Le\(const 9_usize", r"Le(const 10_usize",
    ),
    (
        "scatter_half_max", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "9..=16 => Some(2),", "9..=15 => Some(2),",
        sir_scatter_rules.NATIVE,
        r"(Le\(copy _1, const )16_usize", r"\g<1>15_usize",
    ),
    (
        "scatter_half_size", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "9..=16 => Some(2),", "9..=16 => Some(4),",
        sir_scatter_rules.NATIVE,
        r"Some\(const 2_usize", r"Some(const 4_usize",
    ),
    (
        "scatter_word_min", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "17..=32 => Some(4),", "18..=32 => Some(4),",
        sir_scatter_rules.NATIVE,
        r"Le\(const 17_usize", r"Le(const 18_usize",
    ),
    (
        "scatter_word_max", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "17..=32 => Some(4),", "17..=31 => Some(4),",
        sir_scatter_rules.NATIVE,
        r"(Le\(copy _1, const )32_usize", r"\g<1>31_usize",
    ),
    (
        "scatter_word_size", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "17..=32 => Some(4),", "17..=32 => Some(8),",
        sir_scatter_rules.NATIVE,
        r"Some\(const 4_usize", r"Some(const 8_usize",
    ),
    (
        "scatter_wide_min", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "33..=64 => Some(8),", "34..=64 => Some(8),",
        sir_scatter_rules.NATIVE,
        r"Le\(const 33_usize", r"Le(const 34_usize",
    ),
    (
        "scatter_wide_max", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "33..=64 => Some(8),", "33..=63 => Some(8),",
        sir_scatter_rules.NATIVE,
        r"(Le\(copy _1, const )64_usize", r"\g<1>63_usize",
    ),
    (
        "scatter_wide_size", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "33..=64 => Some(8),", "33..=64 => Some(16),",
        sir_scatter_rules.NATIVE,
        r"Some\(const 8_usize", r"Some(const 16_usize",
    ),
    (
        "scatter_scale", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "lane_width\n        .checked_mul(lane)", "lane_width\n        .checked_add(lane)",
        sir_scatter_rules.CONTAINED,
        r"checked_mul", r"checked_add",
    ),
    (
        "scatter_origin", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "|offset| destination_start.checked_add(offset)", "|offset| destination_start.checked_mul(offset)",
        sir_scatter_rules.START,
        r"checked_add", r"checked_mul",
    ),
    (
        "scatter_divisor", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "bit_offset.div_euclid(8).checked_add(dynamic_bytes)", "bit_offset.div_euclid(7).checked_add(dynamic_bytes)",
        sir_scatter_rules.END,
        r"8_usize", r"7_usize",
    ),
    (
        "scatter_extent", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        ".checked_add(dynamic_bytes)", ".checked_mul(dynamic_bytes)",
        sir_scatter_rules.END,
        r"checked_add", r"checked_mul",
    ),
    (
        "scatter_inclusive", "celox-sir-opt/src/optimizer/passes/dataflow/pass_packed_scatter_store.rs",
        "|end| end <= destination_end", "|end| end < destination_end",
        sir_scatter_rules.CHECK,
        r"= Le\(", r"= Lt(",
    ),
    (
        "relocate_base", "celox-sir/src/transform.rs",
        "|register: &mut RegisterId| register.0 += ro;", "|register: &mut RegisterId| register.0 += _bo;",
        sir_register_rules.RENAME,
        r"&_2;([\s\S]*?closure@crates/celox-sir/src/transform[^\n]*?\{ )ro:", r"&_3;\1_bo:",
    ),
    (
        "relocate_op", "celox-sir/src/transform.rs",
        "|register: &mut RegisterId| register.0 += ro;", "|register: &mut RegisterId| register.0 -= ro;",
        sir_register_rules.SHIFT,
        r"AddWithOverflow([\s\S]*?attempt to compute .\{\} )\+", r"SubWithOverflow\1-",
    ),
    (
        "relocate_binary", "celox-sir/src/effects.rs",
        "Binary(_, lhs, _, rhs) => {\n                visit(lhs);", "Binary(lhs, _, _, rhs) => {\n                visit(lhs);",
        sir_register_rules.uses,
        r"as Binary\)\.1: RegisterId", r"as Binary).0: RegisterId",
    ),
    (
        "relocate_unary", "celox-sir/src/effects.rs",
        "Unary(_, _, source) | SIRInstruction::Slice(_, source, _, _) => {\n                visit(source);", "Unary(source, _, _) | SIRInstruction::Slice(_, source, _, _) => {\n                visit(source);",
        sir_register_rules.uses,
        r"as Unary\)\.2: RegisterId", r"as Unary).0: RegisterId",
    ),
    (
        "relocate_slice", "celox-sir/src/effects.rs",
        "Unary(_, _, source) | SIRInstruction::Slice(_, source, _, _) => {\n                visit(source);", "Unary(_, _, source) | SIRInstruction::Slice(source, _, _, _) => {\n                visit(source);",
        sir_register_rules.uses,
        r"as Slice\)\.1: RegisterId", r"as Slice).0: RegisterId",
    ),
    (
        "relocate_mux", "celox-sir/src/effects.rs",
        "Mux(_, condition, then_value, else_value) => {\n                visit(condition);", "Mux(condition, _, then_value, else_value) => {\n                visit(condition);",
        sir_register_rules.uses,
        r"as Mux\)\.1: RegisterId", r"as Mux).0: RegisterId",
    ),
    (
        "relocate_binary_def", "celox-sir/src/effects.rs",
        "pub fn defined_register_mut(&mut self) -> Option<&mut RegisterId> {\n        match self {\n            SIRInstruction::Imm(dst, _)\n            | SIRInstruction::Binary(dst, _, _, _)\n            | SIRInstruction::Unary(dst, _, _)", "pub fn defined_register_mut(&mut self) -> Option<&mut RegisterId> {\n        match self {\n            SIRInstruction::Imm(dst, _)\n            | SIRInstruction::Binary(_, dst, _, _)\n            | SIRInstruction::Unary(dst, _, _)",
        sir_register_rules.defs,
        r"as Binary\)\.0: RegisterId", r"as Binary).1: RegisterId",
    ),
    (
        "relocate_unary_def", "celox-sir/src/effects.rs",
        "pub fn defined_register_mut(&mut self) -> Option<&mut RegisterId> {\n        match self {\n            SIRInstruction::Imm(dst, _)\n            | SIRInstruction::Binary(dst, _, _, _)\n            | SIRInstruction::Unary(dst, _, _)", "pub fn defined_register_mut(&mut self) -> Option<&mut RegisterId> {\n        match self {\n            SIRInstruction::Imm(dst, _)\n            | SIRInstruction::Binary(dst, _, _, _)\n            | SIRInstruction::Unary(_, _, dst)",
        sir_register_rules.defs,
        r"as Unary\)\.0: RegisterId", r"as Unary).2: RegisterId",
    ),
    (
        "relocate_slice_def", "celox-sir/src/effects.rs",
        "Slice(dst, _, _, _)\n            | SIRInstruction::Mux(dst, _, _, _) => Some(dst),\n            SIRInstruction::ExternCall { dst, .. } | SIRInstruction::Call { dst, .. } => {\n                dst.as_mut()", "Slice(_, dst, _, _)\n            | SIRInstruction::Mux(dst, _, _, _) => Some(dst),\n            SIRInstruction::ExternCall { dst, .. } | SIRInstruction::Call { dst, .. } => {\n                dst.as_mut()",
        sir_register_rules.defs,
        r"as Slice\)\.0: RegisterId", r"as Slice).1: RegisterId",
    ),
    (
        "relocate_mux_def", "celox-sir/src/effects.rs",
        "Slice(dst, _, _, _)\n            | SIRInstruction::Mux(dst, _, _, _) => Some(dst),\n            SIRInstruction::ExternCall { dst, .. } | SIRInstruction::Call { dst, .. } => {\n                dst.as_mut()", "Slice(dst, _, _, _)\n            | SIRInstruction::Mux(_, _, dst, _) => Some(dst),\n            SIRInstruction::ExternCall { dst, .. } | SIRInstruction::Call { dst, .. } => {\n                dst.as_mut()",
        sir_register_rules.defs,
        r"as Mux\)\.0: RegisterId", r"as Mux).2: RegisterId",
    ),
    (
        "relocate_capture", "celox-sir/src/effects.rs",
        "CombCaptureEnableIfChanged { old, new, .. } => {\n                visit(old);", "CombCaptureEnableIfChanged { new: old, old: new, .. } => {\n                visit(old);",
        sir_register_rules.uses,
        r"Changed\)\.0: RegisterId([\s\S]*?Changed\)\.)1: RegisterId", r"Changed).1: RegisterId\g<1>0: RegisterId",
    ),
    (
        "relocate_packed", "celox-sir/src/lib.rs",
        "SIROffset::PackedElements { bit_offset, .. } => {\n                Some(*bit_offset)", "SIROffset::PackedElements { element_width: bit_offset, .. } => {\n                Some(*bit_offset)",
        sir_register_rules.constant,
        r"as PackedElements\)\.0: usize", r"as PackedElements).1: usize",
    ),
    (
        "relocate_dynamic", "celox-sir/src/lib.rs",
        "SIROffset::Dynamic(_) | SIROffset::Element { .. } | SIROffset::ElementRun { .. }\n        )", "SIROffset::Dynamic(_) | SIROffset::Element { .. } | SIROffset::PackedElements { .. }\n        )",
        sir_register_rules.dynamic,
        r"4: bb", r"3: bb",
    ),
    (
        "working_full", "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "eliminate_working_round_trip_impl(eu, false);", "eliminate_working_round_trip_impl(eu, true);",
        sir_working_rules.FULL,
        r"const false", r"const true",
    ),
    (
        "working_call", "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "addr.region != celox_design::STABLE_REGION", "addr.region == celox_design::STABLE_REGION",
        sir_working_rules.ADDRESS,
        r"= Ne\(", r"= Eq(",
    ),
    (
        "working_allowed", "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "addr.region != celox_design::STABLE_REGION", "addr.region != celox_design::WORKING_REGION",
        sir_working_rules.ADDRESS,
        r"celox_design::STABLE_REGION", r"celox_design::WORKING_REGION",
    ),
    (
        "working_foreign", "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "abs != dst.absolute_addr()", "abs == dst.absolute_addr()",
        sir_working_rules.RUN,
        r"as PartialEq>::ne\(", r"as PartialEq>::eq(",
    ),
    (
        "working_seed", "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "(STABLE_REGION, WORKING_REGION) =>", "(STABLE_REGION, SPARSE_WORKING_REGION) =>",
        sir_working_rules.RUN,
        r"(\.1: u32\)\) -> \[)1: bb", r"\g<1>2: bb",
    ),
    (
        "working_publish", "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "(WORKING_REGION, STABLE_REGION) =>", "(WORKING_REGION, WORKING_REGION) =>",
        sir_working_rules.RUN,
        r"(\.1: u32\)\) -> \[)0: bb(?=[\s\S]*\.1: u32\)\) -> \[0: bb)", r"\g<1>1: bb",
    ),
    (
        "working_flush", "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "(SPARSE_WORKING_REGION, STABLE_REGION)\n                        if !partial", "(SPARSE_WORKING_REGION, WORKING_REGION)\n                        if !partial",
        sir_working_rules.RUN,
        r"(\.1: u32\)\) -> \[)0: bb(?![\s\S]*\.1: u32\)\) -> \[0: bb)", r"\g<1>1: bb",
    ),
    (
        "working_start", "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "!partial && matches!(offset, SIROffset::Static(0))", "!partial && matches!(offset, SIROffset::Static(1))",
        sir_working_rules.RUN,
        r"(as Static\)\.0: usize\)\) -> \[)0: bb", r"\g<1>1: bb",
    ),
    (
        "working_read", "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "SIRInstruction::Load(_, addr, ..) if addr.region == WORKING_REGION =>", "SIRInstruction::Load(_, addr, ..) if addr.region == STABLE_REGION =>",
        sir_working_rules.RUN,
        r"celox_design::WORKING_REGION(?=[\s\S]*celox_design::WORKING_REGION)", r"celox_design::STABLE_REGION",
    ),
    (
        "working_sparse_read", "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "SIRInstruction::Load(_, addr, ..) if addr.region == SPARSE_WORKING_REGION =>", "SIRInstruction::Load(_, addr, ..) if addr.region == WORKING_REGION =>",
        sir_working_rules.RUN,
        r"celox_design::SPARSE_WORKING_REGION(?=[\s\S]*celox_design::SPARSE_WORKING_REGION)", r"celox_design::WORKING_REGION",
    ),
    (
        "working_public", "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "if addr.region == STABLE_REGION || !triggers.is_empty() || !sites.is_empty()", "if addr.region == SPARSE_WORKING_REGION || !triggers.is_empty() || !sites.is_empty()",
        sir_working_rules.RUN,
        r"celox_design::STABLE_REGION", r"celox_design::SPARSE_WORKING_REGION",
    ),
    (
        "working_write", "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "} else if addr.region == WORKING_REGION {", "} else if addr.region == STABLE_REGION {",
        sir_working_rules.RUN,
        r"celox_design::WORKING_REGION(?![\s\S]*celox_design::WORKING_REGION)", r"celox_design::STABLE_REGION",
    ),
    (
        "working_sparse_write", "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "} else if addr.region == SPARSE_WORKING_REGION {", "} else if addr.region == WORKING_REGION {",
        sir_working_rules.RUN,
        r"celox_design::SPARSE_WORKING_REGION(?![\s\S]*celox_design::SPARSE_WORKING_REGION)", r"celox_design::WORKING_REGION",
    ),
    (
        "working_remove", "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "if sparse_stable_addrs.contains_key(&abs) {\n                            return false;", "if sparse_stable_addrs.contains_key(&abs) {\n                            return true;",
        sir_working_rules.EDIT,
        r"_0 = const false;(?![\s\S]*_0 = const false;)", r"_0 = const true;",
    ),
    (
        "working_redirect", "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "if addr.region == SPARSE_WORKING_REGION =>\n                {", "if addr.region == STABLE_REGION =>\n                {",
        sir_working_rules.EDIT,
        r"celox_design::SPARSE_WORKING_REGION(?![\s\S]*celox_design::SPARSE_WORKING_REGION)", r"celox_design::STABLE_REGION",
    ),
    (
        "working_retain", "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "true\n                }\n                _ => true,\n            }", "false\n                }\n                _ => true,\n            }",
        sir_working_rules.EDIT,
        r"_0 = const true;(?![\s\S]*_0 = const true;)", r"_0 = const false;",
    ),
    (
        "undef_inputs", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "let segments = PendingSegments::build_with_working_inputs(eu, true);", "let segments = PendingSegments::build_with_working_inputs(eu, false);",
        sir_undefined_rules.RUN,
        r"(build_with_working_inputs\(copy _1, const )true", r"\1false",
    ),
    (
        "undef_span", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "let words = segments.count.div_ceil(64);", "let words = segments.count.div_ceil(32);",
        sir_undefined_rules.RUN,
        r"64_usize", r"32_usize",
    ),
    (
        "undef_initial", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "incoming.insert(eu.entry_block_id, vec![u64::MAX; words]);", "incoming.insert(eu.entry_block_id, vec![u64::MIN; words]);",
        sir_undefined_rules.RUN,
        r"u64>::MAX", r"u64>::MIN",
    ),
    (
        "undef_reads", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "StateAccess::Access(access) if access.addr.region == WORKING_REGION => {\n                    let (start, end) =\n                        instruction_range(&eu.register_map, access.offset, access.width);\n                    segments.record_observation(\n                        &mut hazards,\n                        &undefined,", "StateAccess::Access(access) if access.addr.region == STABLE_REGION => {\n                    let (start, end) =\n                        instruction_range(&eu.register_map, access.offset, access.width);\n                    segments.record_observation(\n                        &mut hazards,\n                        &undefined,",
        sir_undefined_rules.RUN,
        r"celox_design::WORKING_REGION(?=[\s\S]*celox_design::STABLE_REGION)", r"celox_design::STABLE_REGION",
    ),
    (
        "undef_whole", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "objects.iter().filter(|a| a.region == WORKING_REGION) {\n                        segments.record_observation(\n                            &mut hazards,\n                            &undefined,", "objects.iter().filter(|a| a.region == STABLE_REGION) {\n                        segments.record_observation(\n                            &mut hazards,\n                            &undefined,",
        sir_undefined_rules.FILTER,
        r"celox_design::WORKING_REGION", r"celox_design::STABLE_REGION",
    ),
    (
        "undef_limit", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "object.absolute_addr(),\n                            0,\n                            usize::MAX,\n                        );\n                    }\n                }\n                StateAccess::Everything => segments.record_pending(&mut hazards, &undefined),", "object.absolute_addr(),\n                            0,\n                            usize::MIN,\n                        );\n                    }\n                }\n                StateAccess::Everything => segments.record_pending(&mut hazards, &undefined),",
        sir_undefined_rules.RUN,
        r"usize>::MAX", r"usize>::MIN",
    ),
    (
        "undef_store", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "SIRInstruction::Store(address, offset, width, ..)\n                    if address.region == WORKING_REGION =>", "SIRInstruction::Store(address, offset, width, ..)\n                    if address.region == STABLE_REGION =>",
        sir_undefined_rules.RUN,
        r"celox_design::WORKING_REGION(?=[\s\S]*celox_design::WORKING_REGION)(?!(?:[\s\S]*)celox_design::STABLE_REGION)", r"celox_design::STABLE_REGION",
    ),
    (
        "undef_source", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "if source.region == STABLE_REGION\n                        && destination.region == WORKING_REGION\n                        && source.absolute_addr() == destination.absolute_addr()", "if source.region == WORKING_REGION\n                        && destination.region == WORKING_REGION\n                        && source.absolute_addr() == destination.absolute_addr()",
        sir_undefined_rules.RUN,
        r"celox_design::STABLE_REGION", r"celox_design::WORKING_REGION",
    ),
    (
        "undef_destination", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "if source.region == STABLE_REGION\n                        && destination.region == WORKING_REGION\n                        && source.absolute_addr() == destination.absolute_addr()", "if source.region == STABLE_REGION\n                        && destination.region == STABLE_REGION\n                        && source.absolute_addr() == destination.absolute_addr()",
        sir_undefined_rules.RUN,
        r"celox_design::WORKING_REGION(?![\s\S]*celox_design::WORKING_REGION)", r"celox_design::STABLE_REGION",
    ),
    (
        "undef_same", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "if source.region == STABLE_REGION\n                        && destination.region == WORKING_REGION\n                        && source.absolute_addr() == destination.absolute_addr()", "if source.region == STABLE_REGION\n                        && destination.region == WORKING_REGION\n                        && source.absolute_addr() != destination.absolute_addr()",
        sir_undefined_rules.RUN,
        r"as PartialEq>::eq\(", r"as PartialEq>::ne(",
    ),
    (
        "undef_defined", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "update_segments(&mut undefined, range, false);", "update_segments(&mut undefined, range, true);",
        sir_undefined_rules.RUN,
        r"(update_segments\(copy _\d+, copy _\d+, const )false", r"\1true",
    ),
    (
        "undef_visit", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "let is_new = !incoming.contains_key(&successor);", "let is_new = incoming.contains_key(&successor);",
        sir_undefined_rules.RUN,
        r"Not\((move _\d+)\)", r"\1",
    ),
    (
        "undef_empty", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        ".entry(successor).or_insert_with(|| vec![0; words])", ".entry(successor).or_insert_with(|| vec![1; words])",
        sir_undefined_rules.ZERO,
        r"0_u64", r"1_u64",
    ),
    (
        "undef_merge", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "for (destination, source) in entry.iter_mut().zip(&undefined) {\n                let merged = *destination | *source;\n                changed |= merged != *destination;", "for (destination, source) in entry.iter_mut().zip(&undefined) {\n                let merged = *destination & *source;\n                changed |= merged != *destination;",
        sir_undefined_rules.RUN,
        r"BitOr\(move", r"BitAnd(move",
    ),
    (
        "undef_combine", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "for (destination, source) in entry.iter_mut().zip(&undefined) {\n                let merged = *destination | *source;\n                changed |= merged != *destination;", "for (destination, source) in entry.iter_mut().zip(&undefined) {\n                let merged = *destination | *source;\n                changed &= merged != *destination;",
        sir_undefined_rules.RUN,
        r"BitOr\(copy", r"BitAnd(copy",
    ),
    (
        "undef_changed", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "for (destination, source) in entry.iter_mut().zip(&undefined) {\n                let merged = *destination | *source;\n                changed |= merged != *destination;", "for (destination, source) in entry.iter_mut().zip(&undefined) {\n                let merged = *destination | *source;\n                changed |= merged == *destination;",
        sir_undefined_rules.RUN,
        r"Ne\(copy", r"Eq(copy",
    ),
    (
        "edit_dense", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "matches!(address.region, WORKING_REGION | SPARSE_WORKING_REGION)\n            && direct.contains", "matches!(address.region, STABLE_REGION | SPARSE_WORKING_REGION)\n            && direct.contains",
        sir_parallel_edit_rules.STAGED,
        r"\[1: bb", r"[0: bb",
    ),
    (
        "edit_sparse", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "matches!(address.region, WORKING_REGION | SPARSE_WORKING_REGION)\n            && direct.contains", "matches!(address.region, WORKING_REGION | STABLE_REGION)\n            && direct.contains",
        sir_parallel_edit_rules.STAGED,
        r", 2: bb", r", 0: bb",
    ),
    (
        "edit_same", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "source.absolute_addr() == destination.absolute_addr()\n                        && (staged(source)", "source.absolute_addr() != destination.absolute_addr()\n                        && (staged(source)",
        sir_parallel_edit_rules.EDIT,
        r"as PartialEq>::eq\(", r"as PartialEq>::ne(",
    ),
    (
        "edit_region", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "if staged(address) {\n                        address.region = STABLE_REGION;", "if staged(address) {\n                        address.region = WORKING_REGION;",
        sir_parallel_edit_rules.EDIT,
        r"= const celox_design::STABLE_REGION", r"= const celox_design::WORKING_REGION",
    ),
    (
        "edit_keep", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "address.region = STABLE_REGION;\n                    }\n                    true", "address.region = STABLE_REGION;\n                    }\n                    false",
        sir_parallel_edit_rules.EDIT,
        r"_0 = const true;(?![\s\S]*STABLE_REGION)", r"_0 = const false;",
    ),
    (
        "edit_other", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "true\n                }\n                _ => true,\n            });", "true\n                }\n                _ => false,\n            });",
        sir_parallel_edit_rules.EDIT,
        r"_0 = const true;(?=[\s\S]*STABLE_REGION)", r"_0 = const false;",
    ),
    (
        "lane_call", "celox-sir/src/effects.rs",
        "|effects| effects.may_fail || effects.kernel", "|effects| effects.kernel || effects.kernel",
        sir_call_rules.failure_bits,
        r"(copy \(\(\*_2\)\.)5(: bool\))", r"\g<1>4\2",
    ),
    (
        "lane_kernel", "celox-sir/src/effects.rs",
        "|effects| effects.may_fail || effects.kernel", "|effects| effects.may_fail || effects.may_fail",
        sir_call_rules.failure_bits,
        r"(copy \(\(\*_2\)\.)4(: bool\))", r"\g<1>5\2",
    ),
    (
        "lane_fatal", "celox-sir/src/effects.rs",
        "fatal_error_code: Some(_),", "fatal_error_code: None,",
        sir_call_rules.failure_site,
        r"(switchInt\(move _\d+\) -> \[)1(: bb\d+, )0(: bb\d+, otherwise: bb\d+\];)",
        r"\g<1>0\g<2>1\3",
    ),
    (
        "window_length", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "if kernel.evaluations.len() != kernel.applications.len()", "if kernel.evaluations.len() == kernel.applications.len()",
        sir_parallel_rules.KERNEL,
        r"= Ne\(move", r"= Eq(move",
    ),
    (
        "window_error", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "matches!(block.terminator, SIRTerminator::Error(_))", "matches!(block.terminator, SIRTerminator::Return)",
        sir_parallel_rules.BLOCK,
        r"\[4: bb", r"[3: bb",
    ),
    (
        "window_call", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "block.instructions.iter().any(SIRInstruction::may_fail)", "block.instructions.iter().all(SIRInstruction::may_fail)",
        sir_parallel_rules.BLOCK,
        r"::any::", r"::all::",
    ),
    (
        "window_lower", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "rposition(can_fail)", "position(can_fail)",
        sir_parallel_rules.KERNEL,
        r"::rposition::", r"::position::",
    ),
    (
        "window_default", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "rposition(can_fail).unwrap_or(0)", "rposition(can_fail).unwrap_or(1)",
        sir_parallel_rules.KERNEL,
        r"(unwrap_or\(move _\d+, const )0_usize", r"\g<1>1_usize",
    ),
    (
        "window_upper", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        ".position(can_fail)", ".rposition(can_fail)",
        sir_parallel_rules.KERNEL,
        r"::position::", r"::rposition::",
    ),
    (
        "window_end", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "|index| index + 1", "|index| index + 0",
        sir_parallel_rules.INCLUDE,
        r"1_usize([^;]*;\s+assert[^;]*const )1_usize", r"0_usize\g<1>0_usize",
    ),
    (
        "window_empty", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "if first >= end {", "if first < end {",
        sir_parallel_rules.KERNEL,
        r"= Ge\(copy", r"= Lt(copy",
    ),
    (
        "window_opaque", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "instruction.opaque_accessed_objects().is_none()", "instruction.opaque_accessed_objects().is_some()",
        sir_parallel_rules.OPAQUE,
        r"::is_none\(", r"::is_some(",
    ),
    (
        "window_count", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "*application_count.entry(object).or_default() += 1;", "*application_count.entry(object).or_default() += 2;",
        sir_parallel_rules.KERNEL,
        r"(= AddWithOverflow\(copy \(\*_\d+\), const )1_usize([^;]*;\s+assert[^;]*const )1_usize(?=[\s\S]*AddWithOverflow)", r"\g<1>2_usize\g<2>2_usize",
    ),
    (
        "window_scan_left", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "kernel.evaluations.iter().zip(&kernel.applications)", "kernel.applications.iter().zip(&kernel.applications)",
        sir_parallel_rules.KERNEL,
        r"(= &\(\(\*_1\)\.)0(: std::vec::Vec<celox_sir::LaneUnit[^;]+;\s+[^;]+ as Deref>::deref\([^;]+;\s+}\s+bb\d+: \{\s+[^;]+>::iter\([^;]+;\s+}\s+bb\d+: \{\s+[^;]+;\s+[^;]+ as Iterator>::zip::)", r"\g<1>1\2",
    ),
    (
        "window_scan_right", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "kernel.evaluations.iter().zip(&kernel.applications)", "kernel.evaluations.iter().zip(&kernel.evaluations)",
        sir_parallel_rules.KERNEL,
        r"(= &\(\(\*_1\)\.)1(: std::vec::Vec<celox_sir::LaneUnit[^;]+;\s+[^;]+ as Iterator>::zip::)", r"\g<1>0\2",
    ),
    (
        "window_uses", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "*staged_pairs.entry(object).or_default() += 1;", "*staged_pairs.entry(object).or_default() += 2;",
        sir_parallel_rules.KERNEL,
        r"(= AddWithOverflow\(copy \(\*_\d+\), const )1_usize([^;]*;\s+assert[^;]*const )1_usize(?![\s\S]*AddWithOverflow)", r"\g<1>2_usize\g<2>2_usize",
    ),
    (
        "window_left", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "let evaluation = &kernel.evaluations[index].unit;", "let evaluation = &kernel.applications[index].unit;",
        sir_parallel_rules.KERNEL,
        r"(= &\(\(\*_1\)\.)0(: std::vec::Vec<celox_sir::LaneUnit[^;]+;\s+[^;]+ as Index<usize>>)", r"\g<1>1\2",
    ),
    (
        "window_right", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "let application = &kernel.applications[index].unit;", "let application = &kernel.evaluations[index].unit;",
        sir_parallel_rules.KERNEL,
        r"(= &\(\(\*_1\)\.)1(: std::vec::Vec<celox_sir::LaneUnit[^;]+;\s+[^;]+ as Index<usize>>)", r"\g<1>0\2",
    ),
    (
        "window_offset", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "Commit(source, destination, SIROffset::Static(0), _, triggers)", "Commit(source, destination, SIROffset::Static(1), _, triggers)",
        sir_parallel_rules.CANDIDATE,
        r"(as Static\)\.0: usize\)\) -> \[)0:", r"\g<1>1:",
    ),
    (
        "window_dest", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "&& destination.region == STABLE_REGION", "&& destination.region != STABLE_REGION",
        sir_parallel_rules.CANDIDATE,
        r"= Eq\(move", r"= Ne(move",
    ),
    (
        "window_same", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "&& source.absolute_addr() == destination.absolute_addr()\n                        && triggers.is_empty()", "&& source.absolute_addr() != destination.absolute_addr()\n                        && triggers.is_empty()",
        sir_parallel_rules.CANDIDATE,
        r"as PartialEq>::eq\(", r"as PartialEq>::ne(",
    ),
    (
        "window_last", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "last_evaluation.get(object) == Some(&index)", "last_evaluation.get(object) != Some(&index)",
        sir_parallel_rules.ACCESS,
        r"as PartialEq>::eq\((?=[\s\S]*promoted\[1\])", r"as PartialEq>::ne(",
    ),
    (
        "window_once", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "application_count.get(object) == Some(&1)", "application_count.get(object) != Some(&1)",
        sir_parallel_rules.ACCESS,
        r"as PartialEq>::eq\((?![\s\S]*promoted\[1\])(?=[\s\S]*promoted\[0\])", r"as PartialEq>::ne(",
    ),
    (
        "window_number", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "application_count.get(object) == Some(&1)", "application_count.get(object) == Some(&3)",
        sir_parallel_rules.REQUIRED,
        r"const 1_usize", r"const 3_usize",
    ),
    (
        "window_unique", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "staged_pairs.get(object) == Some(&1)", "staged_pairs.get(object) != Some(&1)",
        sir_parallel_rules.ACCESS,
        r"as PartialEq>::eq\((?![\s\S]*promoted\[)", r"as PartialEq>::ne(",
    ),
    (
        "window_pairs", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "staged_pairs.get(object) == Some(&1)", "staged_pairs.get(object) == Some(&2)",
        sir_parallel_rules.STAGED,
        r"const 1_usize", r"const 2_usize",
    ),
    (
        "window_remaining", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "if destination.region == STABLE_REGION =>", "if destination.region != STABLE_REGION =>",
        sir_parallel_rules.RETAINED,
        r"= Eq\(move", r"= Ne(move",
    ),
    (
        "window_evaluation", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "rewrite_direct_publication(&mut kernel.evaluations[index].unit, &direct);", "rewrite_direct_publication(&mut kernel.applications[index].unit, &direct);",
        sir_parallel_rules.KERNEL,
        r"(= &mut \(\(\*_1\)\.)0(: std::vec::Vec<celox_sir::LaneUnit[^;]+;\s+[^;]+ as IndexMut<usize>>)", r"\g<1>1\2",
    ),
    (
        "window_application", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "rewrite_direct_publication(&mut kernel.applications[index].unit, &direct);", "rewrite_direct_publication(&mut kernel.evaluations[index].unit, &direct);",
        sir_parallel_rules.KERNEL,
        r"(= &mut \(\(\*_1\)\.)1(: std::vec::Vec<celox_sir::LaneUnit[^;]+;\s+[^;]+ as IndexMut<usize>>)", r"\g<1>0\2",
    ),
    (
        "lanes_observe", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "run_lane_units(&mut parallel.observe, comb_passes, options);", "run_lane_units(&mut parallel.observe, apply_passes, options);",
        sir_lane_rules.RUN,
        r"(run_lane_units\(copy _\d+, copy )_2", r"\g<1>_4",
    ),
    (
        "lanes_initial", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "run_lane_units(&mut kernel.evaluations, eval_only_passes, options);", "run_lane_units(&mut kernel.applications, eval_only_passes, options);",
        sir_lane_rules.RUN,
        r"(= &mut \(\(\*_\d+\)\.)0(: std::vec::Vec<celox_sir::LaneUnit)", r"\g<1>1\2",
    ),
    (
        "lanes_evaluate", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "run_lane_units(&mut kernel.evaluations, eval_only_passes, options);", "run_lane_units(&mut kernel.evaluations, apply_passes, options);",
        sir_lane_rules.RUN,
        r"(run_lane_units\(copy _\d+, copy )_3", r"\g<1>_4",
    ),
    (
        "lanes_later", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "run_lane_units(&mut kernel.applications, apply_passes, options);", "run_lane_units(&mut kernel.evaluations, apply_passes, options);",
        sir_lane_rules.RUN,
        r"(= &mut \(\(\*_\d+\)\.)1(: std::vec::Vec<celox_sir::LaneUnit)(?=[^;]+;\s+_\d+ = run_lane_units\(copy _\d+, copy _4,)", r"\g<1>0\2",
    ),
    (
        "lanes_publish", "celox-sir-opt/src/optimizer/pipeline/parallel.rs",
        "run_lane_units(&mut kernel.applications, apply_passes, options);", "run_lane_units(&mut kernel.applications, eval_only_passes, options);",
        sir_lane_rules.RUN,
        r"(run_lane_units\(copy _\d+, copy )_4", r"\g<1>_3",
    ),
    (
        "merge_singleton", "celox-sir/src/transform.rs",
        "if units.len() == 1 {", "if units.len() != 1 {",
        sir_event_merge_rules.MERGE,
        r"Eq\(move (_\d+), const 1_usize\)", r"Ne(move \1, const 1_usize)",
    ),
    (
        "merge_highest", "celox-sir/src/transform.rs",
        "let max_block = eu.blocks.keys().map(|b| b.0).max().unwrap_or(0);", "let max_block = eu.blocks.keys().map(|b| b.0).min().unwrap_or(0);",
        sir_event_merge_rules.MERGE,
        r"(Keys<'_, BlockId, BasicBlock<A>>, \{closure@[^}]+\}> as Iterator>::)max", r"\1min",
    ),
    (
        "merge_bound", "celox-sir/src/transform.rs",
        "block_offset += max_block + 1;", "block_offset += max_block + 0;",
        sir_event_merge_rules.MERGE,
        r"(?s)(Keys<'_, BlockId, BasicBlock<A>>, \{closure@[^}]+\}> as Iterator>::max\(move .*?AddWithOverflow\(copy _\d+, const )1(_usize\);\s+assert\(.*?, const )1_usize", r"\g<1>0\g<2>0_usize",
    ),
    (
        "merge_final", "celox-sir/src/transform.rs",
        "let is_last = eu_idx == units.len() - 1;", "let is_last = eu_idx != units.len() - 1;",
        sir_event_merge_rules.MERGE,
        r"Eq\(copy (_\d+), move (_\d+)\)", r"Ne(copy \1, move \2)",
    ),
    (
        "merge_following", "celox-sir/src/transform.rs",
        "Some(entry_blocks[eu_idx + 1])", "Some(entry_blocks[eu_idx + 2])",
        sir_event_merge_rules.MERGE,
        r"(?s)(= &_\d+;\s+_\d+ = AddWithOverflow\(copy _\d+, const )1(_usize\);\s+assert\(.*?, const )1_usize", r"\g<1>2\g<2>2_usize",
    ),
    (
        "merge_first", "celox-sir/src/transform.rs",
        "entry_block_id: entry_blocks[0],", "entry_block_id: entry_blocks[1],",
        sir_event_merge_rules.MERGE,
        r"(<Vec<BlockId> as Index<usize>>::index\(move _\d+, const )0_usize", r"\g<1>1_usize",
    ),
    (
        "coalesce_discard", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "fn insert(&mut self, addr: AbsoluteAddr, start: usize, end: usize) {\n        if start >= end {", "fn insert(&mut self, addr: AbsoluteAddr, start: usize, end: usize) {\n        if start < end {",
        sir_hazard_range_rules.insert,
        r"Ge\(copy _3", r"Lt(copy _3",
    ),
    (
        "coalesce_key", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "ranges.sort_unstable_by_key(|range| range.0);", "ranges.sort_unstable_by_key(|range| range.1);",
        sir_hazard_range_rules.key,
        r"\)\.0: usize", r").1: usize",
    ),
    (
        "coalesce_touch", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "&& start <= last.1", "&& start > last.1",
        sir_hazard_range_rules.insert,
        r"Le\(copy", r"Gt(copy",
    ),
    (
        "coalesce_combine", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "last.1 = last.1.max(end);", "last.1 = last.1.min(end);",
        sir_hazard_range_rules.insert,
        r"::max\(", r"::min(",
    ),
    (
        "coalesce_stop", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "let end = start.saturating_add(bits);\n        self.ranges.get(&addr)", "let end = start.saturating_sub(bits);\n        self.ranges.get(&addr)",
        sir_hazard_range_rules.query,
        r"::saturating_add", r"::saturating_sub",
    ),
    (
        "coalesce_left", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "start < hazard_end && hazard_start < end", "start > hazard_end && hazard_start < end",
        sir_hazard_range_rules.compare,
        r"Lt\(move", r"Gt(move",
    ),
    (
        "coalesce_right", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "start < hazard_end && hazard_start < end", "start < hazard_end && hazard_start > end",
        sir_hazard_range_rules.compare,
        r"Lt\(copy", r"Gt(copy",
    ),
    (
        "endpoint_inputs", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "Self::build_with_working_inputs(eu, false)", "Self::build_with_working_inputs(eu, true)",
        sir_endpoint_rules.default,
        r"const false", r"const true",
    ),
    (
        "endpoint_staged", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "if start < end {\n                            endpoints\n                                .entry(addr.absolute_addr())\n                                ", "if start > end {\n                            endpoints\n                                .entry(addr.absolute_addr())\n                                ",
        sir_endpoint_rules.collect,
        r"Lt(?=\(copy _\d+, copy _\d+\)[\s\S]*Lt\(copy _\d+, copy _\d+\))", r"Gt",
    ),
    (
        "endpoint_committed", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "if start < end {\n                            endpoints\n                                .entry(src.absolute_addr())\n                                ", "if start > end {\n                            endpoints\n                                .entry(src.absolute_addr())\n                                ",
        sir_endpoint_rules.collect,
        r"Lt(?=\(copy _\d+, copy _\d+\))(?![\s\S]*?Lt\(copy _\d+, copy _\d+\))", r"Gt",
    ),
    (
        "endpoint_omit", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "if points.len() < 2 {", "if points.len() < 3 {",
        sir_endpoint_rules.collect,
        r"(Lt\(move _\d+, const )2_usize", r"\g<1>3_usize",
    ),
    (
        "endpoint_count", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "count += points.len() - 1;", "count += points.len() - 2;",
        sir_endpoint_rules.collect,
        r"(SubWithOverflow\(copy _\d+, const )1_usize(\);[^;]+const )1_usize", r"\g<1>2_usize\g<2>2_usize",
    ),
    (
        "endpoint_empty", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "if start >= end {\n            return None;", "if start > end {\n            return None;",
        sir_endpoint_rules.locate,
        r"Ge\(copy _3, copy _4\)", r"Gt(copy _3, copy _4)",
    ),
    (
        "endpoint_first", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "let first = endpoints.binary_search(&start).ok()?;", "let first = endpoints.binary_search(&end).ok()?;",
        sir_endpoint_rules.locate,
        r"= &_3;", r"= &_4;",
    ),
    (
        "endpoint_last", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "let limit = endpoints.binary_search(&end).ok()?;", "let limit = endpoints.binary_search(&start).ok()?;",
        sir_endpoint_rules.locate,
        r"= &_4;", r"= &_3;",
    ),
    (
        "hazard_span", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "let word_count = segments.count.div_ceil(64);", "let word_count = segments.count.div_ceil(32);",
        sir_hazard_rules.RUN,
        r"64_usize", r"32_usize",
    ),
    (
        "hazard_initial", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "in_written.insert(eu.entry_block_id, vec![0; word_count]);", "in_written.insert(eu.entry_block_id, vec![1; word_count]);",
        sir_hazard_rules.RUN,
        r"0_u64", r"1_u64",
    ),
    (
        "hazard_staged", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "update_segments(&mut written, range, true);", "update_segments(&mut written, range, false);",
        sir_hazard_rules.RUN,
        r"(update_segments\(copy _\d+, copy _\d+, const )true", r"\1false",
    ),
    (
        "hazard_sparse", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "*base..(*base + endpoints.len() - 1),\n                                false,", "*base..(*base + endpoints.len() - 1),\n                                true,",
        sir_hazard_rules.RUN,
        r"(update_segments\(copy _\d+, move _\d+, const )false", r"\1true",
    ),
    (
        "hazard_published", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "update_segments(&mut written, range, false);", "update_segments(&mut written, range, true);",
        sir_hazard_rules.RUN,
        r"(update_segments\(copy _\d+, copy _\d+, const )false", r"\1true",
    ),
    (
        "hazard_called", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "update_object_segments(\n                                        &segments,\n                                        &mut written,\n                                        object.absolute_addr(),\n                                        true,", "update_object_segments(\n                                        &segments,\n                                        &mut written,\n                                        object.absolute_addr(),\n                                        false,",
        sir_hazard_rules.RUN,
        r"(update_object_segments\(copy _\d+, copy _\d+, move _\d+, const )true", r"\1false",
    ),
    (
        "hazard_unknown", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "written.fill(u64::MAX);", "written.fill(u64::MIN);",
        sir_hazard_rules.RUN,
        r"(core::num::<impl u64>::)MAX", r"\1MIN",
    ),
    (
        "hazard_missing", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "let is_new = !in_written.contains_key(&succ);", "let is_new = in_written.contains_key(&succ);",
        sir_hazard_rules.PROPAGATE,
        r"Not\((move _\d+)\)", r"\1",
    ),
    (
        "hazard_union", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "let mut changed = is_new;\n            for (destination, source) in entry.iter_mut().zip(&written) {\n                let merged = *destination | *source;\n                changed |= merged != *destination;\n                *destination = merged;\n            }\n            if changed {", "let mut changed = is_new;\n            for (destination, source) in entry.iter_mut().zip(&written) {\n                let merged = *destination & *source;\n                changed |= merged != *destination;\n                *destination = merged;\n            }\n            if changed {",
        sir_hazard_rules.PROPAGATE,
        r"BitOr\(move", r"BitAnd(move",
    ),
    (
        "hazard_accumulate", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "let mut changed = is_new;\n            for (destination, source) in entry.iter_mut().zip(&written) {\n                let merged = *destination | *source;\n                changed |= merged != *destination;\n                *destination = merged;\n            }\n            if changed {", "let mut changed = is_new;\n            for (destination, source) in entry.iter_mut().zip(&written) {\n                let merged = *destination | *source;\n                changed &= merged != *destination;\n                *destination = merged;\n            }\n            if changed {",
        sir_hazard_rules.PROPAGATE,
        r"BitOr\(copy", r"BitAnd(copy",
    ),
    (
        "hazard_changed", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "let mut changed = is_new;\n            for (destination, source) in entry.iter_mut().zip(&written) {\n                let merged = *destination | *source;\n                changed |= merged != *destination;\n                *destination = merged;\n            }\n            if changed {", "let mut changed = is_new;\n            for (destination, source) in entry.iter_mut().zip(&written) {\n                let merged = *destination | *source;\n                changed |= merged == *destination;\n                *destination = merged;\n            }\n            if changed {",
        sir_hazard_rules.PROPAGATE,
        r"Ne\(copy", r"Eq(copy",
    ),
    (
        "unified_pending", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "if forward {\n            commit_ops::schedule_pending_writes(units);", "if sink {\n            commit_ops::schedule_pending_writes(units);",
        sir_unified_rules.RUN,
        r"switchInt\(copy _3(?=\) -> \[0: bb\d+, otherwise: bb\d+\];\s+\}\s+bb\d+: \{\s+_\d+ = <[^;]+ as DerefMut>::deref_mut\(copy _\d+\)[^;]+;\s+\}\s+bb\d+: \{\s+[^}]*?schedule_pending_writes\()", r"switchInt(copy _2",
    ),
    (
        "unified_count", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "let hazards = if units.len() == 1 {", "let hazards = if units.len() == 2 {",
        sir_unified_rules.RUN,
        r"Eq\(move (_\d+), const 1_usize\)", r"Eq(move \1, const 2_usize)",
    ),
    (
        "unified_sink", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "if sink {\n            pass_commit_sinking::run_complete_event(units, &hazards);", "if forward {\n            pass_commit_sinking::run_complete_event(units, &hazards);",
        sir_unified_rules.RUN,
        r"switchInt\(copy _2(?=\) -> \[0: bb\d+, otherwise: bb\d+\];\s+\}\s+bb\d+: \{\s+_\d+ = <[^;]+ as DerefMut>::deref_mut\(copy _\d+\)[^;]+;\s+\}\s+bb\d+: \{\s+[^}]*?pass_commit_sinking::run_complete_event\()", r"switchInt(copy _3",
    ),
    (
        "unified_inline", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "if forward {\n            pass_inline_commit_forwarding::run_complete_event(units, &hazards);", "if sink {\n            pass_inline_commit_forwarding::run_complete_event(units, &hazards);",
        sir_unified_rules.RUN,
        r"switchInt\(copy _3(?=\) -> \[0: bb\d+, otherwise: bb\d+\];\s+\}\s+bb\d+: \{\s+_\d+ = <[^;]+ as DerefMut>::deref_mut\(copy _\d+\)[^;]+;\s+\}\s+bb\d+: \{\s+[^}]*?pass_inline_commit_forwarding::run_complete_event\()", r"switchInt(copy _2",
    ),
    (
        "unified_first", "celox-sir-opt/src/optimizer/passes/memory/pass_commit_sinking.rs",
        "optimize_commit_sinking_with_hazards(unit, hazards);", "inline_commit_forwarding_with_hazards(unit, hazards);",
        sir_unified_rules.SINK,
        r"optimize_commit_sinking_with_hazards", r"inline_commit_forwarding_with_hazards",
    ),
    (
        "unified_last", "celox-sir-opt/src/optimizer/passes/memory/pass_inline_commit_forwarding.rs",
        "inline_commit_forwarding_with_hazards(unit, hazards);", "optimize_commit_sinking_with_hazards(unit, hazards);",
        sir_unified_rules.INLINE,
        r"inline_commit_forwarding_with_hazards", r"optimize_commit_sinking_with_hazards",
    ),
    (
        "pending_track", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "reads\n                .filter(|a| a.region == WORKING_REGION)", "reads\n                .filter(|a| a.region != WORKING_REGION)",
        sir_pending_rules.OBSERVE,
        r"Eq(\(move _\d+, const celox_design::WORKING_REGION\))", r"Ne\1",
    ),
    (
        "pending_unseen", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "if !observed.contains(&target) {", "if observed.contains(&target) {",
        sir_pending_rules.RUN,
        r"((std::collections::HashSet::<[^;]+>::contains::<[^;]+>)\([^;]+;\s+\}\s+bb\d+: \{\s+switchInt\(move _\d+\) -> \[0: )(bb\d+)(, otherwise: )(bb\d+)\];(?=\s+\}\s+bb\d+: \{\s+_\d+ = &mut _\d+;\s+_\d+ = std::collections::HashSet::<)", r"\1\5\4\3];",
    ),
    (
        "pending_stable", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "if addr.region == STABLE_REGION =>\n                {\n                    let target = addr.absolute_addr();", "if addr.region != STABLE_REGION =>\n                {\n                    let target = addr.absolute_addr();",
        sir_pending_rules.RUN,
        r"Eq(\(move _\d+, const celox_design::STABLE_REGION\))", r"Ne\1",
    ),
    (
        "pending_published", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "if publications.contains(&target) {", "if !publications.contains(&target) {",
        sir_pending_rules.RUN,
        r"((std::collections::HashSet::<[^;]+>::contains::<[^;]+>)\([^;]+;\s+\}\s+bb\d+: \{\s+switchInt\(move _\d+\) -> \[0: )(bb\d+)(, otherwise: )(bb\d+)\];(?=\s+\}\s+bb\d+: \{\s+_\d+ = &mut _\d+;\s+_\d+ = std::collections::HashMap::<)", r"\1\5\4\3];",
    ),
    (
        "pending_working", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "if addr.region == WORKING_REGION && triggers.is_empty() && sites.is_empty()", "if addr.region != WORKING_REGION && triggers.is_empty() && sites.is_empty()",
        sir_pending_rules.RUN,
        r"Eq(\(move _\d+, const celox_design::WORKING_REGION\))", r"Ne\1",
    ),
    (
        "pending_triggers", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "if addr.region == WORKING_REGION && triggers.is_empty() && sites.is_empty()", "if addr.region == WORKING_REGION && !triggers.is_empty() && sites.is_empty()",
        sir_pending_rules.RUN,
        r"((TriggerIdWithKind>::is_empty)\([^;]+;\s+\}\s+bb\d+: \{\s+switchInt\(move _\d+\) -> \[0: )(bb\d+)(, otherwise: )(bb\d+)\];", r"\1\5\4\3];",
    ),
    (
        "pending_sites", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "if addr.region == WORKING_REGION && triggers.is_empty() && sites.is_empty()", "if addr.region == WORKING_REGION && triggers.is_empty() && !sites.is_empty()",
        sir_pending_rules.RUN,
        r"((Vec::<u32>::is_empty)\([^;]+;\s+\}\s+bb\d+: \{\s+switchInt\(move _\d+\) -> \[0: )(bb\d+)(, otherwise: )(bb\d+)\];", r"\1\5\4\3];",
    ),
    (
        "pending_pure", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "_ if inst.is_pure() => {}", "_ if !inst.is_pure() => {}",
        sir_pending_rules.RUN,
        r"(?s)(::is_pure\([^;]+return: (bb\d+),[^;]+;.*?\s\2: \{\s+switchInt\(move _\d+\) -> \[0: )(bb\d+)(, otherwise: )(bb\d+)\];", r"\1\5\4\3];",
    ),
    (
        "pending_moved", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "Some(&last) => (last, true)", "Some(&last) => (last, false)",
        sir_pending_rules.KEY,
        r"const true", r"const false",
    ),
    (
        "pending_still", "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "None => (*index, false)", "None => (*index, true)",
        sir_pending_rules.KEY,
        r"const false", r"const true",
    ),
    (
        "grouping_shape", "celox-sir-opt/src/optimizer/pipeline/cache.rs",
        "class.shape == candidate_shape", "class.shape != candidate_shape",
        sir_cache_rules.MATCH,
        r"(<Vec<UnitShape> as PartialEq>)::eq", r"\1::ne",
    ),
    (
        "grouping_hash", "celox-sir-opt/src/optimizer/pipeline/cache.rs",
        "class.fingerprint == candidate_fingerprint", "class.fingerprint != candidate_fingerprint",
        sir_cache_rules.MATCH,
        r"\bEq\(", r"Ne(",
    ),
    (
        "grouping_body", "celox-sir-opt/src/optimizer/pipeline/cache.rs",
        "groups[&class.representative] == groups[&address]", "groups[&class.representative] != groups[&address]",
        sir_cache_rules.MATCH,
        r"(<&mut [^;\n]+ as PartialEq>)::eq", r"\1::ne",
    ),
    (
        "grouping_chunk", "celox-sir-opt/src/optimizer/pipeline/cache.rs",
        "optimized.by_ref().take(count).collect()", "optimized.by_ref().skip(count).collect()",
        sir_cache_rules.RUN,
        r"::take(\(copy _\d+, copy _\d+\) -> \[return: bb\d+, unwind: bb\d+\];\s+\}\s+bb\d+: \{\s+_\d+ = <std::iter::)Take<", r"::skip\1Skip<",
    ),
    (
        "grouping_skip", "celox-sir-opt/src/optimizer/pipeline/cache.rs",
        "if class.aliases.is_empty() {", "if !class.aliases.is_empty() {",
        sir_cache_rules.RUN,
        r"(?s)(::is_empty\([^;]+return: (bb\d+),[^;]+;.*?\s\2: \{\s+switchInt\(move _\d+\) -> \[0: )(bb\d+)(, otherwise: )(bb\d+)\];", r"\1\5\4\3];",
    ),
    (
        "runner_transitionBuilder", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "pipeline_builder.fused_ff(", "pipeline_builder.fused_comb_ff(",
        sir_runner_rules.RUN,
        r"::fused_ff\(", r"::fused_comb_ff(",
    ),
    (
        "runner_inputBuilder", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "pipeline_builder.fused_comb_ff(", "pipeline_builder.fused_ff(",
        sir_runner_rules.RUN,
        r"::fused_comb_ff\(", r"::fused_ff(",
    ),
    (
        "runner_lateBuilder", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "pipeline_builder.fused_comb_ff_late(", "pipeline_builder.eval_only(",
        sir_runner_rules.RUN,
        r"::fused_comb_ff_late\(", r"::eval_only(",
    ),
    (
        "runner_postBuilder", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "pipeline_builder.fused_ff_post(", "pipeline_builder.apply_only(",
        sir_runner_rules.RUN,
        r"::fused_ff_post\(", r"::apply_only(",
    ),
    (
        "runner_observeBuilder", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "pipeline_builder.combinational(", "pipeline_builder.fused_comb_ff(",
        sir_runner_rules.RUN,
        r"::combinational\(", r"::fused_comb_ff(",
    ),
    (
        "runner_sampleBuilder", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "pipeline_builder.eval_only(", "pipeline_builder.combinational(",
        sir_runner_rules.RUN,
        r"::eval_only\(", r"::combinational(",
    ),
    (
        "runner_publishBuilder", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "pipeline_builder.apply_only(", "pipeline_builder.fused_ff_post(",
        sir_runner_rules.RUN,
        r"::apply_only\(", r"::fused_ff_post(",
    ),
    (
        "runner_processBuilder", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "pipeline_builder.process(", "pipeline_builder.function(",
        sir_runner_rules.RUN,
        r"::process\(", r"::function(",
    ),
    (
        "runner_functionBuilder", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "pipeline_builder.function(", "pipeline_builder.process(",
        sir_runner_rules.RUN,
        r"::function\(", r"::process(",
    ),
    (
        "runner_first", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "UpdateEntry::Transition, &ff_passes", "UpdateEntry::Sample, &ff_passes",
        sir_runner_rules.RUN,
        r"= Transition;(?=\s+_\d+ = &_\d+;)", r"= Sample;",
    ),
    (
        "runner_second", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "UpdateEntry::FromInputs, &comb_ff_passes", "UpdateEntry::Publish, &comb_ff_passes",
        sir_runner_rules.RUN,
        r"= FromInputs;(?=\s+_\d+ = &_\d+;)", r"= Publish;",
    ),
    (
        "runner_readEntry", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "groups_mut(celox_sir::UpdateEntry::Sample)", "groups_mut(celox_sir::UpdateEntry::Publish)",
        sir_runner_rules.RUN,
        r"= Sample;(?=\s+_\d+ = StateUpdates::<[^;]+>::groups_mut\()", r"= Publish;",
    ),
    (
        "runner_writeEntry", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "groups_mut(celox_sir::UpdateEntry::Publish)", "groups_mut(celox_sir::UpdateEntry::Transition)",
        sir_runner_rules.RUN,
        r"= Publish;(?=\s+_\d+ = StateUpdates::<[^;]+>::groups_mut\()", r"= Transition;",
    ),
    (
        "runner_sinking", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "on(SirPass::CommitSinking)", "on(SirPass::InlineCommitForwarding)",
        sir_runner_rules.RUN,
        r"SirPass::CommitSinking;", r"SirPass::InlineCommitForwarding;",
    ),
    (
        "runner_forwarding", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "on(SirPass::InlineCommitForwarding)", "on(SirPass::CommitSinking)",
        sir_runner_rules.RUN,
        r"SirPass::InlineCommitForwarding;", r"SirPass::CommitSinking;",
    ),
    (
        "runner_compare", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "if index < count {", "if index <= count {",
        sir_runner_rules.SELECT,
        r"\bLt\(copy _2,", r"Le(copy _2,",
    ),
    (
        "runner_op", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "if at == celox_sir::UpdateEntry::FromInputs {", "if at != celox_sir::UpdateEntry::FromInputs {",
        sir_runner_rules.RUN,
        r"<UpdateEntry as PartialEq>::eq", r"<UpdateEntry as PartialEq>::ne",
    ),
    (
        "runner_lateEntry", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "if at == celox_sir::UpdateEntry::FromInputs {", "if at == celox_sir::UpdateEntry::Transition {",
        sir_runner_rules.promoted,
        r"= FromInputs;", r"= Transition;",
    ),
    (
        "sparse_single", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "if units.len() <= 1", "if units.len() < 1",
        sir_sparse_rules.MOVE,
        r"\bLe\(", r"Lt(",
    ),
    (
        "sparse_src", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "if src.region == SPARSE_WORKING_REGION", "if src.region != SPARSE_WORKING_REGION",
        sir_sparse_rules.RETAIN,
        r"Eq(\(move _\d+, const celox_design::SPARSE_WORKING_REGION\))", r"Ne\1",
    ),
    (
        "sparse_dst", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "&& dst.region == STABLE_REGION", "&& dst.region != STABLE_REGION",
        sir_sparse_rules.RETAIN,
        r"Eq(\(move _\d+, const celox_design::STABLE_REGION\))", r"Ne\1",
    ),
    (
        "sparse_remove", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "commits.push(inst.clone());\n                        false", "commits.push(inst.clone());\n                        true",
        sir_sparse_rules.RETAIN,
        r"_0 = const false;", r"_0 = const true;",
    ),
    (
        "sparse_keep", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "} else {\n                        true\n                    }\n                });", "} else {\n                        false\n                    }\n                });",
        sir_sparse_rules.RETAIN,
        r"_0 = const true;", r"_0 = const false;",
    ),
    (
        "sparse_block", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "blocks.insert(\n            BlockId(0),", "blocks.insert(\n            BlockId(7),",
        sir_sparse_rules.MOVE,
        r"(celox_sir::BlockId\(const )0_usize(\);\s+_\d+ = celox_sir::BlockId\()", r"\g<1>7_usize\2",
    ),
    (
        "sparse_name", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "id: BlockId(0),\n                params:", "id: BlockId(7),\n                params:",
        sir_sparse_rules.MOVE,
        r"(celox_sir::BlockId\(const 0_usize\);\s+_\d+ = celox_sir::BlockId\(const )0_usize", r"\g<1>7_usize",
    ),
    (
        "sparse_entry", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        "entry_block_id: BlockId(0)", "entry_block_id: BlockId(7)",
        sir_sparse_rules.MOVE,
        r"(celox_sir::BlockId\(const )0_usize(\);\s+_\d+ = <std::collections::HashMap<celox_sir::RegisterId)", r"\g<1>7_usize\2",
    ),
    (
        "sparse_transition", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        ".groups_mut(celox_sir::UpdateEntry::Transition),\n    );", ".groups_mut(celox_sir::UpdateEntry::Publish),\n    );",
        sir_sparse_rules.REQUIRED,
        r" = Transition;", r" = Publish;",
    ),
    (
        "sparse_fromInputs", "celox-sir-opt/src/optimizer/pipeline/runner.rs",
        ".groups_mut(celox_sir::UpdateEntry::FromInputs),\n    );", ".groups_mut(celox_sir::UpdateEntry::Sample),\n    );",
        sir_sparse_rules.REQUIRED,
        r" = FromInputs;", r" = Sample;",
    ),
    (
        "sparse_disabled", "celox-sir-opt/src/optimizer/pipeline.rs",
        "if !options.optimize_options.any_enabled()", "if options.optimize_options.any_enabled()",
        sir_sparse_rules.RUN,
        r"(switchInt\(move _\d+\) -> \[0: )(bb\d+)(, otherwise: )(bb\d+)\];", r"\1\4\3\2];",
    ),
    (
        "frame_relative", X86_WINDOW,
        "(0..self.size).contains(&relative)", "(1..self.size).contains(&relative)",
        x86_frame_rules.offset_name,
        r"start: const 0_i32", r"start: const 1_i32",
    ),
    (
        "frame_uses", X86_OPT,
        "base == BaseReg::SimState && window.frame_offset(offset).is_some()", "base != BaseReg::SimState && window.frame_offset(offset).is_some()",
        x86_frame_rules.USES,
        r"PartialEq>::eq", r"PartialEq>::ne",
    ),
    (
        "frame_base", X86_OPT,
        "uses_frame(window, base, old) == uses_frame(window, base, new)", "uses_frame(window, base, old) != uses_frame(window, base, new)",
        x86_frame_rules.SAME,
        r" = Eq\(", r" = Ne(",
    ),
    (
        "frame_operand", X86_OPERANDS,
        "if base != BaseReg::SimState {", "if base == BaseReg::SimState {",
        x86_frame_rules.EMIT,
        r"PartialEq>::ne", r"PartialEq>::eq",
    ),
    (
        "selected_arm", REGION_ROOT, "self.true_arm", "self.false_arm", cofactor_rules.method,
        r"_0 = copy \(_1\.2:", "_0 = copy (_1.3:",
    ),
    (
        "selected_value", REGION_ROOT, "ConditionalArm::Value(true_value)", "ConditionalArm::Value(false_value)",
        "pass_guarded_region_sinking::conditional_source",
        r"(?s)( = copy \(\(\(\*_2\) as Mux\)\.2: celox_sir::RegisterId\);\s+)(_\d+)"
        r"( = copy \(\(\(\*_2\) as Mux\)\.3: [^;]+;\s+_\d+ = [^;]*::Value\(copy )_\d+",
        r"\1\2\3\2",
    ),
    (
        "selected_input", REGION_ROOT, "if lhs == condition {\n                rhs",
        "if lhs == condition {\n                lhs", "pass_guarded_region_sinking::conditional_source",
        r"(?s)(_\d+)( = copy \(\(\(\*_2\) as Binary\)\.1: celox_sir::RegisterId\);\s+)"
        r"(_\d+)( = copy \(\(\(\*_2\) as Binary\)\.3: [^;]+;.*?_\d+ = copy )\3;",
        r"\1\2\3\4\1;",
    ),
    (
        "clone_binding", REGION_EDGE, "replacements.insert(old_dst, new_dst)",
        "replacements.insert(old_dst, old_dst)", "build_same_predicate_arm",
        r"(HashMap::<celox_sir::RegisterId, celox_sir::RegisterId, [^;]+>::insert\(move _\d+, copy )"
        r"(_\d+), copy _\d+\)", r"\1\2, copy \2)",
    ),
    (
        "shared_zero", REGION_EDGE, "SIRValue::new(0u8)", "SIRValue::new(1u8)",
        "build_same_predicate_arm::{closure#0}", "const 0_u8", "const 1_u8",
    ),
    (
        "bound_flag", X86_OPT, "=> Self::Known(1),", "=> Self::Known(0),",
        lambda t: x86_bound_rules.method(t, "expression"), r"Bound::Known\(const 1_u64\)", "Bound::Known(const 0_u64)",
    ),
    (
        "bound_mask", X86_OPT, "get(src).unwrap_or(u64::MAX).min(imm)", "get(src).unwrap_or(u64::MAX).max(imm)",
        lambda t: x86_bound_rules.method(t, "evaluate"), r"::min\(move ", "::max(move ",
    ),
    (
        "bound_and", X86_OPT, "Some(a.min(b))", "Some(a.max(b))",
        lambda t: x86_bound_rules.method(t, "evaluate"), r"::min\(copy ", "::max(copy ",
    ),
    (
        "bound_select", X86_OPT, "get(x)?.max(get(y)?)", "get(x)?.min(get(y)?)",
        lambda t: x86_bound_rules.method(t, "evaluate"), r"::max\(copy ", "::min(copy ",
    ),
    (
        "bound_boolean", X86_OPT, "get(rhs)? <= 1).then_some(1)", "get(rhs)? <= 2).then_some(1)",
        lambda t: x86_bound_rules.method(t, "evaluate"), r"(Le\(copy _\d+, const )1_u64(\);\s+goto)", r"\g<1>2_u64\2",
    ),
    (
        "bound_shift", X86_OPT, "get(src)?.checked_shr", "get(src)?.checked_shl",
        lambda t: x86_bound_rules.method(t, "evaluate"), "::checked_shr", "::checked_shl",
    ),
    (
        "bound_reads", X86_OPT, "work.push(Visit::Read(y));", "work.push(Visit::Read(x));",
        "unsigned_upper_bound",
        r"(?s)((_\d+) = copy \(\(_\d+ as And\).0: native::mir::VReg\);\s+(_\d+) = copy"
        r" \(\(_\d+ as And\).1: native::mir::VReg\);.*?Visit::Finish\(.*? = copy )\3;", r"\1\2;",
    ),
    (
        "dedup_pair", X86_CONSTANTS, "aliases.insert(*dst, canonical);", "aliases.insert(*dst, *dst);",
        X86_DEDUP, r"(::insert\(move _\d+, move )(_\d+)(, copy )_\d+\)", r"\1\2\3\2)",
    ),
    (
        "dedup_operand", X86_CONSTANTS, "inst.rewrite_use(u, target);", "inst.rewrite_use(u, u);",
        X86_DEDUP, r"(::rewrite_use\(copy _\d+, copy )(_\d+)(, copy )_\d+\)", r"\1\2\3\2)",
    ),
    (
        "dedup_keep", X86_CONSTANTS, "!aliases.contains_key(dst)", "aliases.contains_key(dst)",
        X86_DEDUP + "::{closure#0}", r"_0 = Not\(move (_\d+)\);", r"_0 = move \1;",
    ),
    (
        "circular_allowed", CIRCULAR_LOOP, "!(4..=32).contains(&lanes)", "!(4..=64).contains(&lanes)",
        "recognize_loops::recognize_loop::promoted[0]", "const 32_usize", "const 64_usize",
    ),
    (
        "circular_mask", CIRCULAR_LOOP, "let mask = u64::try_from(lanes - 1)",
        "let mask = u64::try_from(lanes - 2)", "match_circular_age",
        r"SubWithOverflow\(copy _5, const 1_usize\)", "SubWithOverflow(copy _5, const 2_usize)",
    ),
    (
        "circular_shift", CIRCULAR_APPLY, "doubled,\n        BinaryOp::Shr,",
        "doubled,\n        BinaryOp::Shl,", "apply::apply_plan",
        "celox_design::BinaryOp::Shr;", "celox_design::BinaryOp::Shl;",
    ),
    (
        "circular_extract", CIRCULAR_APPLY, "Slice(rotated, shifted, 0,", "Slice(rotated, shifted, 1,",
        "apply::apply_plan", r"(?s)\A(.*?::Slice\(copy _\d+, copy _\d+, const )0_usize", r"\g<1>1_usize",
    ),
    (
        "circular_first", CIRCULAR_APPLY, "Unary(count, UnaryOp::CountTrailingZeros, rotated)",
        "Unary(count, UnaryOp::CountLeadingZeros, rotated)", "apply::apply_plan",
        r"(?s)\A(.*CountTrailingZeros;.*?)CountTrailingZeros;", r"\1CountLeadingZeros;",
    ),
    (
        "circular_narrow", CIRCULAR_APPLY, "Slice(selected_age, count, 0,", "Slice(selected_age, count, 1,",
        "apply::apply_plan", r"(?s)\A(.*::Slice\(copy _\d+, copy _\d+, const )0_usize", r"\g<1>1_usize",
    ),
    (
        "circular_found", CIRCULAR_APPLY, "Imm(not_found, SIRValue::new(0u8))",
        "Imm(not_found, SIRValue::new(1u8))", "apply::apply_plan",
        r"(?s)\A(.*?SIRValue::new::<u8>\(const )0_u8", r"\g<1>1_u8",
    ),
    (
        "circular_empty", CIRCULAR_APPLY, "Imm(no_age, SIRValue::new(0u8))",
        "Imm(no_age, SIRValue::new(2u8))", "apply::apply_plan",
        r"(?s)\A(.*SIRValue::new::<u8>\(const )0_u8", r"\g<1>2_u8",
    ),
    (
        "array_size", ARRAY_SEARCH, "key_count.saturating_add(8)", "key_count.saturating_add(9)",
        lambda text: array_search_rules.method(text, "recognize_orientation"),
        r"const 8_usize", "const 9_usize",
    ),
    (
        "array_lane", ARRAY_SEARCH, "let lane = width - 1 - part_index;", "let lane = width - 2 - part_index;",
        lambda text: array_search_rules.method(text, "match_compare_pack"),
        r"SubWithOverflow\(copy _3, const 1_usize\)", "SubWithOverflow(copy _3, const 2_usize)",
    ),
    (
        "array_scan", ARRAY_SEARCH,
        "UnaryOp::CountTrailingZeros,\n                remaining,",
        "UnaryOp::CountLeadingZeros,\n                remaining,",
        array_search_rules.APPLY, r"(?s)\A(.*CountTrailingZeros;.*?)CountTrailingZeros;", r"\1CountLeadingZeros;",
    ),
    (
        "array_next", ARRAY_SEARCH, "compare_ids.get(index + 1)", "compare_ids.get(index + 2)",
        array_search_rules.APPLY, r"AddWithOverflow\(copy (_\d+), const 1_usize\)",
        r"AddWithOverflow(copy \1, const 2_usize)",
    ),
    (
        "array_decrement", ARRAY_SEARCH, "mask_one, SIRValue::new(1u8)", "mask_one, SIRValue::new(2u8)",
        array_search_rules.APPLY, r"(?s)\A(.*?SIRValue::new::<u8>\(const )1_u8", r"\g<1>2_u8",
    ),
    (
        "array_answer", ARRAY_SEARCH, "false_value, SIRValue::new(0u8)", "false_value, SIRValue::new(1u8)",
        array_search_rules.APPLY, r"const 0_u8", "const 1_u8",
    ),
    (
        "count_width", COUNT_LOOP, "maximum < (1usize << width)", "maximum <= (1usize << width)",
        "width_can_represent", r"_0 = Lt\(copy _2,", "_0 = Le(copy _2,",
    ),
    (
        "count_rows", COUNT_LOOP,
        "bit == j)\n    {\n        UnaryOp::CountLeadingZeros",
        "bit == j)\n    {\n        UnaryOp::CountTrailingZeros",
        "match_priority_count", r"(?s)\A(.*? = )CountLeadingZeros;", r"\1CountTrailingZeros;",
    ),
    (
        "region_arms", REGION_EDGE, "&plan, true, reg_counter", "&plan, false, reg_counter",
        "apply_same_predicate_plan",
        r"( = build_same_predicate_arm\([^\n]+, const )true(, copy _6\))", r"\1false\2",
    ),
    (
        "region_targets", REGION_EDGE, "true_block: (true_id,", "true_block: (false_id,",
        "apply_same_predicate_plan", r"( = \(copy )_3(, move _\d+\);)", r"\g<1>_4\2",
    ),
    (
        "case_stage", CASE_EDGE,
        "value: *true_value,\n        });\n        cursor = *false_value;",
        "value: *false_value,\n        });\n        cursor = *false_value;",
        "recognize_sparse_case_chain",
        r"(debug false_value => (_\d+);[\s\S]*? = copy \(\*)_\d+(\);\s+_\d+ = CaseStage \{)",
        r"\1\2\3",
    ),
    (
        "case_omit", CASE_EDGE, "if arm != 0 {", "if arm == 0 {",
        "recognize_sparse_case_chain", r"Ne(\(copy _\d+, const 0_usize\))", r"Eq\1",
    ),
    (
        "case_limit", CASE_EDGE, "selector_width <= 8;", "selector_width <= 7;",
        "recognize_sparse_case_chain", r"(Le\(copy _\d+, const )8_usize", r"\g<1>7_usize",
    ),
    (
        "case_domain", CASE_EDGE, "let domain_size = 1usize.checked_shl(selector_width",
        "let domain_size = 2usize.checked_shl(selector_width",
        "recognize_sparse_case_chain", r"checked_shl\(const 1_usize", "checked_shl(const 2_usize",
    ),
    (
        "case_default", CASE_EDGE, "if cases.len() < domain_size", "if cases.len() <= domain_size",
        "recognize_sparse_case_chain", r"Lt(\(move _\d+, copy _\d+\))", r"Le\1",
    ),
    (
        "indexed_domain", INDEXED, "1usize.checked_shl(selector_width", "2usize.checked_shl(selector_width",
        "recognize_stage", r"checked_shl\(const 1_usize", "checked_shl(const 2_usize",
    ),
    (
        "indexed_bound", INDEXED, "key >= shape.element_count", "key > shape.element_count",
        "recognize_stage", r"Ge(\(copy _\d+, move _\d+\);\s+switchInt\([^\n]+\n\s+\}\s+bb\d+: \{\s+"
        r"_\d+ = <Option<RawStage> as FromResidual<Option<!>>)", r"Gt\1",
    ),
    (
        "indexed_lane", INDEXED, "key.checked_mul(shape.element_width)", "key.checked_add(shape.element_width)",
        "recognize_stage", r"checked_mul\(copy ", "checked_add(copy ",
    ),
    (
        "indexed_element", INDEXED, "bit_offset: 0,\n            dynamic_bit_offset: None,",
        "bit_offset: 1,\n            dynamic_bit_offset: None,",
        "prepare_plan", "bit_offset: const 0_usize", "bit_offset: const 1_usize",
    ),
    (
        "indexed_exit", INDEXED, "continuation: last.next", "continuation: last.decision",
        "plan_complete_chain", r"(\(_\d+\.)3(: celox_sir::BlockId\);\s+_\d+ = copy \(_\d+\.4: celox_sir::RegisterId)",
        r"\g<1>0\2",
    ),
    (
        "seedParams_eq",
        "celox-sir-opt/src/optimizer/passes/dataflow/pass_vectorize_concat.rs",
        "if block_id == eu.entry_block_id {",
        "if block_id != eu.entry_block_id {",
        "remove_dead_definitions",
        "<celox_sir::BlockId as PartialEq>::eq",
        "<celox_sir::BlockId as PartialEq>::ne",
    ),
    (
        "original_planes", CONCAT, "options.four_state, *width, 64", "options.four_state, *width, 65",
        concat_merge_rules.method, r"(same_load_planes\(move _\d+, move _\d+, const )64", r"\g<1>65",
    ),
    (
        "can_read", CONCAT, "!writes.written_between", "writes.written_between",
        lambda t: concat_merge_rules.method(t) + "::{closure#1}", r"_0 = Not\((move _\d+)\)", r"_0 = \1",
    ),
    (
        "adjacent_fields", CONCAT, "prev_info.bit_offset ==", "prev_info.bit_offset !=",
        concat_merge_rules.method, r"Eq\(move", "Ne(move",
    ),
    (
        "combined_width", CONCAT, "checked_add(prev_info.width)", "checked_add(prev_info.bit_offset)",
        concat_merge_rules.method, r"(copy \(_\d+\.)2(: usize\);\s+_\d+ = core::num::<impl usize>::checked_add)", r"\g<1>1\2",
    ),
    (
        "beyond_width", CONCAT, "combined_width > self", "combined_width >= self",
        concat_merge_rules.method, r"Gt\(copy", "Ge(copy",
    ),
    (
        "merged_planes", CONCAT, "64,\n                                                combined_width,",
        "65,\n                                                combined_width,",
        concat_merge_rules.method, r"(same_load_planes\(move _\d+, const )64", r"\g<1>65",
    ),
    (
        "splits_element", CONCAT, "run_start % element_width !=", "run_start % element_width ==",
        concat_merge_rules.method, r"(?s)(debug run_start => )(_\d+)(;.*?Rem\(copy \2, copy _\d+\);\s+_\d+ = )Ne", r"\1\2\3Eq",
    ),
    (
        "emit_run", CONCAT, "run_count >= 2", "run_count > 2",
        concat_merge_rules.method, r"Ge\(move", "Gt(move",
    ),
    (
        "merged_slice", CONCAT, "new_reg, src, run_start, run_width", "new_reg, src, run_width, run_width",
        concat_merge_rules.method, r"(?s)(debug run_width => )(_\d+)(;.*?::Slice\(copy _\d+, copy _\d+, copy )_\d+", r"\1\2\3\2",
    ),
    (
        "use_packed", CONCAT, "!= (run_start + run_width - 1)", "== (run_start + run_width - 1)",
        lambda t: concat_merge_rules.method(t) + "::{closure#2}", r"_0 = Ne\(", "_0 = Eq(",
    ),
    (
        "merged_width", CONCAT, "new_reg, addr, offset, run_width", "new_reg, addr, offset, run_start",
        concat_merge_rules.method, r"(?s)(debug run_start => )(_\d+)(;.*?_\d+ = copy )_\d+(;\s+_\d+ = [^;]+::Load\(copy)", r"\1\2\3\2\4",
    ),
    (
        "load_planes", "celox-sir-opt/src/optimizer/passes/analysis/shared.rs", "before <= 64", "before < 64",
        concat_rules.PLANES, r"Le\(copy _2,", "Lt(copy _2,",
    ),
    (
        "field_inside", CONCAT, "*offset >= argument_start", "*offset > argument_start",
        concat_rules.INNER, r"Ge\(move", "Gt(move",
    ),
    (
        "field_ident", CONCAT, "inner_offset == 0", "inner_offset != 0",
        concat_rules.INNER, r"Eq\(copy (_\d+), const 0_usize\)", r"Ne(copy \1, const 0_usize)",
    ),
    (
        "fields_begin", PRIVATE, "start == offset", "start != offset",
        concat_rules.OUTER, r"Eq\(move (_\d+), copy _3", r"Ne(move \1, copy _3",
    ),
    (
        "fields_end", PRIVATE, "start >= end", "start > end",
        concat_rules.OUTER, r"Ge\(move", "Gt(move",
    ),
    (
        "fields_keep", PRIVATE, "start == end", "start != end",
        concat_rules.OUTER, r"Eq\(move (_\d+), copy (_(?!3\))\d+)\)", r"Ne(move \1, copy \2)",
    ),
    (
        "reject_pair", PRIVATE, "[&a].width() != 1", "[&a].width() == 1",
        concat_rules.PAIR, r"Ne\(move (_\d+), const 1_usize\)(?=;\s+switchInt\(move _\d+\) -> \[0: (bb\d+), otherwise: bb\d+\];\s+\}\s+\2: \{\s+_\d+ = &\(\(\*_1\).2)",
        r"Eq(move \1, const 1_usize)",
    ),
    (
        "pair_op", PRIVATE, "BinaryOp::And", "BinaryOp::Or",
        concat_rules.PAIR, r"BinaryOp::And;", "BinaryOp::Or;",
    ),
    (
        "local_arg", LOCAL_MUX, "vec![plan.true_val]", "vec![plan.false_val]",
        local_rules.APPLY, r"copy \(_2\.4: celox_sir::RegisterId", "copy (_2.5: celox_sir::RegisterId",
    ),
    (
        "local_param", LOCAL_MUX, "vec![plan.dst]", "vec![plan.true_val]",
        local_rules.APPLY, r"copy \(_2\.2: celox_sir::RegisterId", "copy (_2.4: celox_sir::RegisterId",
    ),
    (
        "local_dest", LOCAL_MUX, "true_block: (true_id,", "true_block: (false_id,",
        local_rules.APPLY, r"(?s)( = \(copy )_\d+(, move _\d+\);\s+_\d+ = Vec::<celox_sir::RegisterId>::new"
        r"[^(]*\(\).*? = \(copy )(_\d+)(, move _\d+\);\s+_\d+ = Branch \{)", r"\1\3\2\3\4",
    ),
    (
        "local_merge", LOCAL_MUX, "Jump(merge_id, true_args)", "Jump(true_id, true_args)",
        local_rules.APPLY, r"(?s)(_+\d+ = copy \(\*_5\);\s+)(_\d+)( = celox_sir::BlockId\(move .*?"
        r" = Jump\(copy )_\d+", r"\1\2\3\2",
    ),
    (
        "local_store", LOCAL_MUX, "                    true_val,", "                    false_val,",
        local_rules.DISTRIBUTE, r"(::Store\(move _\d+, move _\d+, move _\d+, copy )_4,", r"\g<1>_5,",
    ),
    (
        "kb_guard", X86_FACTS, "(Some(false), _) | (_, Some(false)) => Some(false),",
        "(Some(false), _) | (_, Some(false)) => Some(true),",
        "comparison_selection", r"Some\(const false\)", "Some(const true)",
    ),
    (
        "kb_arm", X86_FACTS, "condition.map(|condition| if condition { true_val } else { false_val })",
        "condition.map(|condition| if condition { false_val } else { true_val })",
        "comparison_selection::{closure#0}", r"copy \(_1\.0(: &native::mir::VReg[\s\S]{1,190}?copy \(_1\.)1:",
        r"copy (_1.1\g<1>0:",
    ),
    (
        "kb_binary", X86_FACTS, "MInst::Xor { lhs, rhs, .. } => bits(*lhs).xor(bits(*rhs)),",
        "MInst::Xor { lhs, rhs, .. } => bits(*lhs).or(bits(*rhs)),",
        "instruction_bits", r"_0 = KnownBits::xor(?=[\s\S]*_0 = KnownBits::xor)", "_0 = KnownBits::or",
    ),
    (
        "kb_imm", X86_FACTS, "bits(*src).xor(KnownBits::constant(*imm))",
        "bits(*src).or(KnownBits::constant(*imm))",
        "instruction_bits", r"_0 = KnownBits::xor(?![\s\S]*_0 = KnownBits::xor)", "_0 = KnownBits::or",
    ),
    (
        "kb_imm", X86_FACTS, "bits(*src).shl(*imm)", "bits(*src).shr(*imm)",
        "instruction_bits", "_0 = KnownBits::shl", "_0 = KnownBits::shr",
    ),
    (
        "kb_query", X86_FACTS, "KnownBits::default().truncate(0x7f)",
        "KnownBits::default().truncate(0x3f)", "instruction_bits", "const 127_u64", "const 63_u64",
    ),
    (
        "kb_scan", X86_FACTS, "0x3f | u64::from(*zero_value)", "0x3f & u64::from(*zero_value)",
        "instruction_bits", r"BitOr\(const 63_u64", "BitAnd(const 63_u64",
    ),
    (
        "kb_unknown_condition", X86_FACTS, "None => bits(*true_val).join(bits(*false_val))",
        "None => bits(*true_val).and(bits(*false_val))", "instruction_bits",
        "_0 = KnownBits::join", "_0 = KnownBits::and",
    ),
    (
        "kb_exact", X86_FACTS, "CmpKind::LtS => (lhs as i64) < (rhs as i64)",
        "CmpKind::LtS => (lhs as i64) <= (rhs as i64)",
        x86_facts_rules.selector("compare"), r"Lt\(move (_\d+), move (_\d+)\)", r"Le(move \1, move \2)",
    ),
    (
        "kb_conflict", X86_FACTS, "(self.one & other.zero) != 0", "(self.one & other.zero) == 0",
        x86_facts_rules.selector("compare"), r"Ne\(move (_\d+), const 0_u64\)", r"Eq(move \1, const 0_u64)",
    ),
    (
        "kb_order", X86_FACTS, "let sign = Self::constant(1 << 63)", "let sign = Self::constant(1 << 62)",
        x86_facts_rules.selector("compare"), r"63_i32([\s\S]{1,225}?)63_i32([\s\S]{1,135}?)63_i32", r"62_i32\g<1>62_i32\g<2>62_i32",
    ),
    (
        "kb_interval", X86_FACTS, "if max_left < min_right => Some(true)",
        "if max_left <= min_right => Some(true)",
        x86_facts_rules.selector("compare"),
        r"= Lt\(copy (_\d+), copy (_\d+)\)(;\s*switchInt[\s\S]{1,160}? = )Lt\(copy \1, copy \2\)(?=;\s*switchInt[\s\S]{1,130}?::Some\(const true\))",
        r"= Le(copy \1, copy \2)\3Le(copy \1, copy \2)",
    ),
    (
        "kb_join", X86_FACTS, "zero: self.zero & other.zero,\n            one: self.one &",
        "zero: self.zero | other.zero,\n            one: self.one &",
        x86_facts_rules.selector("join"), r"(\.0: u64\);\s*_\d+ = )BitAnd", r"\1BitOr",
    ),
    (
        "kb_refine", X86_FACTS, "self.one |= computed.one", "self.one &= computed.one",
        x86_facts_rules.selector("refine"), r"(\.1: u64\) = )BitOr", r"\1BitAnd",
    ),
    (
        "kb_truth", X86_FACTS, "if self.one != 0 {", "if self.one == 0 {",
        x86_facts_rules.selector("truth"), r"Ne\(move ", "Eq(move ",
    ),
    (
        "kb_add", X86_FACTS, "!(min_carry ^ max_carry)", "!(min_carry & max_carry)",
        x86_facts_rules.selector("add"), r"BitXor(\(copy _\d+, copy _\d+\))", r"BitAnd\1",
    ),
    (
        "kb_mul", X86_FACTS, "zero |= u64::MAX.checked_shl", "zero ^= u64::MAX.checked_shl",
        x86_facts_rules.selector("mul"), r"(_\d+) = BitOr\(copy \1,", r"\1 = BitXor(copy \1,",
    ),
    (
        "kb_shr", X86_FACTS, "one: self.one.checked_shr", "one: self.one.checked_shl",
        x86_facts_rules.selector("shr"), r"checked_shr(\(move _\d+, move _\d+\) -> \[return: bb5,)", r"checked_shl\1",
    ),
    (
        "component_count", X86_ALGEBRA,
        "use_counts[index] += 1;\n                consumers[index] = None;",
        "use_counts[index] += 0;\n                consumers[index] = None;",
        "sink_bitwise_and_masks",
        r"(as Some\).0: &\(native::mir::BlockId, native::mir::VReg\)[\s\S]{1,650}?\n    \}\n\n    bb\d+: \{\n"
        r".*?AddWithOverflow\(copy \(\*_\d+\), const )1(_usize.*?\n        assert.*?const )1_usize",
        r"\g<1>0\g<2>0_usize",
    ),
    (
        "component_skip", X86_ALGEBRA, "!is_root && use_counts[value_index] != 1",
        "!is_root && use_counts[value_index] == 1", "sink_bitwise_and_masks",
        r"Ne\(move (_\d+), const 1_usize\)", r"Eq(move \1, const 1_usize)",
    ),
    (
        "component_meet", X86_ALGEBRA, "combined_mask &= *imm", "combined_mask |= *imm",
        "sink_bitwise_and_masks",
        r"(= move \(_\d+\.0: usize\);\n        _\d+ = copy \(\*_\d+\);\n        _\d+ = )BitAnd",
        r"\1BitOr",
    ),
    (
        "component_short", X86_ALGEBRA, "plan.combined_mask <= u64::from(u32::MAX)",
        "plan.combined_mask >= u64::from(u32::MAX)", "sink_bitwise_and_masks",
        r"Le\(move (_\d+), move (_\d+)\)", r"Ge(move \1, move \2)",
    ),
    (
        "component_move", X86_ALGEBRA, "plan.combined_mask == u64::MAX",
        "plan.combined_mask != u64::MAX", "sink_bitwise_and_masks",
        r"Eq\(move (_\d+), const core::num::<impl u64>::MAX\)", r"Ne(move \1, const core::num::<impl u64>::MAX)",
    ),
    (
        "alg_add32", X86_ALGEBRA, "MInst::Add32 { dst, lhs, rhs } => {\n                    if const32(&consts, *rhs) == Some(0)",
        "MInst::Add32 { dst, lhs, rhs } => {\n                    if const32(&consts, *rhs) == Some(1)",
        X86_SIMPLIFY + "::promoted[24]", "Some\\(const 0_u32", "Some(const 1_u32",
    ),
    (
        "shift_chain", X86_ALGEBRA,
        "if total >= 64 {\n                            *inst = MInst::LoadImm { dst, value: 0 };\n"
        "                        } else {\n                            *inst = MInst::ShrImm",
        "if total >= 63 {\n                            *inst = MInst::LoadImm { dst, value: 0 };\n"
        "                        } else {\n                            *inst = MInst::ShrImm",
        "fold_immediate_shifts", r"(Ge\(copy _\d+, const )64(?=_u16\);(?:(?!Ge\()[\s\S])*?MInst::ShrImm \{)",
        r"\g<1>63",
    ),
    (
        "shift_cancel_right", X86_ALGEBRA, "(32..64).contains(&imm)", "(31..64).contains(&imm)",
        "fold_immediate_shifts::promoted[1]", "start: const 32_u8", "start: const 31_u8",
    ),
    (
        "shift_cancel_left", X86_ALGEBRA, "(1..=31).contains(&imm)", "(1..=32).contains(&imm)",
        "fold_immediate_shifts::promoted[0]", "const 31_u8", "const 32_u8",
    ),
    (
        "shift_exclusive", X86_ALGEBRA, "use_counts[src.0 as usize] == 1 && shifted",
        "use_counts[src.0 as usize] == 2 && shifted", "fold_immediate_shifts",
        r"(Eq\(move _\d+, const )1_usize", r"\g<1>2_usize",
    ),
    (
        "alg_store", X86_ALGEBRA, "mask & stored == stored", "mask & stored != stored",
        X86_SIMPLIFY, r"(BitAnd\(copy _\d+, copy (_\d+)\);\s*_\d+ = )Eq(\(move _\d+, copy \2\))", r"\1Ne\3",
    ),
    (
        "alg_masks", X86_ALGEBRA, "let combined = lm | rm;\n                        if combined == u64::MAX",
        "let combined = lm & rm;\n                        if combined == u64::MAX", X86_SIMPLIFY,
        r"BitOr(\(copy _\d+, copy _\d+\);\s*_\d+ = Eq\(copy _\d+, const core::num::<impl u64>::MAX)", r"BitAnd\1",
    ),
    (
        "alg_masks32", X86_ALGEBRA, "let combined = lm | rm;\n                        if combined == u32::MAX",
        "let combined = lm & rm;\n                        if combined == u32::MAX", X86_SIMPLIFY,
        r"BitOr(\(copy _\d+, copy _\d+\);\s*_\d+ = Eq\(copy _\d+, const core::num::<impl u32>::MAX)", r"BitAnd\1",
    ),
    (
        "alg_restore", X86_ALGEBRA, "*keep_mask | *imm == u64::MAX", "*keep_mask | *imm != u64::MAX",
        X86_SIMPLIFY + "::{closure#6}", "Eq\\(move ", "Ne(move ",
    ),
    (
        "alg_select", X86_ALGEBRA, "if c != 0 {", "if c == 0 {",
        X86_SIMPLIFY, r"Ne\(copy (_\d+), const 0_u64\)", r"Eq(copy \1, const 0_u64)",
    ),
    (
        "x_and_fits", X86_IMMEDIATES, "is_some() || value <= u32::MAX", "is_some() || value < u32::MAX",
        "immediates::and_imm_ok", r"Le\(copy _1,", "Lt(copy _1,",
    ),
    (
        "x_shift_fits", X86_IMMEDIATES, "value < 64 => Some(MInst::SarImm", "value <= 64 => Some(MInst::SarImm",
        "immediates::fold_imm_use", r"Lt\(copy _3, const 64_u64\)(?![\s\S]*Lt\(copy _3, const 64_u64\))",
        "Le(copy _3, const 64_u64)",
    ),
    (
        "x_adjusted", X86_IMMEDIATES,
        "offset.checked_add(index))\n            .filter(|&adjusted| same_address_base(window, *base, *offset, adjusted))"
        "\n            .map(|offset| MInst::Load {",
        "offset.checked_sub(index))\n            .filter(|&adjusted| same_address_base(window, *base, *offset, adjusted))"
        "\n            .map(|offset| MInst::Load {",
        "immediates::fold_imm_use::{closure#10}", "checked_add", "checked_sub",
    ),
    (
        "x86_pair", X86_CONSTANTS, "u32::wrapping_mul", "u32::wrapping_sub",
        X86_FOLD, r"wrapping_mul(.*core::num::<impl u32>::)wrapping_mul", r"wrapping_sub\1wrapping_sub",
    ),
    (
        "x86_test", X86_CONSTANTS, "CmpKind::GtS => (l as i64) > (r as i64)",
        "CmpKind::GtS => (l as i64) >= (r as i64)", X86_FOLD, r"Gt\(move ", "Ge(move ",
    ),
    (
        "x86_scan", X86_CONSTANTS, "(v != 0).then_some", "(v == 0).then_some",
        X86_FOLD + "::{closure#22}", r"Ne\(copy ", "Eq(copy ",
    ),
    (
        "join_use", JOINS, "get(&value).copied().unwrap_or(0) != 1", "get(&value).copied().unwrap_or(0) != 2",
        motion_rules.COLLECT, "const 1_usize", "const 2_usize",
    ),
    (
        "join_foreign", JOINS, "definition_block != block_id", "definition_block == block_id",
        motion_rules.COLLECT, "PartialEq>::ne", "PartialEq>::eq",
    ),
    (
        "join_late", JOINS, "index >= user_index", "index > user_index",
        motion_rules.COLLECT, r"Ge\(copy ", "Gt(copy ",
    ),
    (
        "join_kind", JOINS, "| SIRInstruction::Slice(..)", "| SIRInstruction::Mux(..)",
        motion_rules.COLLECT, r", 7: bb", ", 8: bb",
    ),
    (
        "join_load_barrier", JOINS, "index >= first_effect", "index > first_effect",
        motion_rules.AVAILABLE, r"Ge\(copy ", "Gt(copy ",
    ),
    (
        "path_kind", PATH_FACTS, "PredicateKind::Equal\n                    }",
        "PredicateKind::NotEqual\n                    }", path_rules.PREDICATE,
        "PredicateKind::Equal;", "PredicateKind::NotEqual;",
    ),
    (
        "path_id", PATH_FACTS, "if added_key == key", "if added_key != key",
        "lookup_edge_fact", r"Eq\(copy ", "Ne(copy ",
    ),
    (
        "path_conflict", PATH_FACTS, "known != value", "known == value",
        "edge_has_contradiction::{closure#0}::{closure#0}", r"Ne\(copy ", "Eq(copy ",
    ),
    (
        "path_seed", PATH_FACTS, "(RegisterId, bool) {\n    let mut inverted = false;",
        "(RegisterId, bool) {\n    let mut inverted = true;",
        path_rules.ALIAS, "= const false;", "= const true;",
    ),
    (
        "path_entry", PATH_FACTS, "target_id == eu.entry_block_id", "target_id != eu.entry_block_id",
        "indexed_incoming_edges", r"(\.\d+: celox_sir::BlockId\);\s*_\d+ = <celox_sir::BlockId as PartialEq>::)eq",
        r"\1ne",
    ),
    (
        "path_survives", PATH_FACTS, "definitions.get(r) != Some", "definitions.get(r) == Some",
        path_rules.stable_name, r"PartialEq>::ne", "PartialEq>::eq",
    ),
    (
        "path_record", PATH_FACTS, "truth ^ reg_inverted", "truth & reg_inverted",
        path_rules.TRANSFER, POLARITY + r"\(copy )", "BitAnd",
    ),
    (
        "path_predicate", PATH_FACTS, "truth ^ pred_inverted", "truth | pred_inverted",
        path_rules.TRANSFER, POLARITY + "const 1_usize)", "BitOr",
    ),
    (
        "path_read", PATH_FACTS, "value ^ inverted", "value & inverted",
        path_rules.QUERY, r"(as Some\)\.0: bool\);\s*_\d+ = )BitXor", r"\1BitAnd",
    ),
    (
        "path_query", PATH_FACTS, "value ^ predicate_inverted", "value | predicate_inverted",
        path_rules.QUERY, r"(as Continue\)\.0: bool\);\s*_\d+ = )BitXor", r"\1BitOr",
    ),
    (
        "path_diff", PATH_FACTS, "left_payload != right_payload", "left_payload == right_payload",
        "different_constants", "PartialEq>::ne", "PartialEq>::eq",
    ),
    (
        "path_arg", JOINS, "if edge.select_true {\n                    plan.true_val\n"
        "                } else {\n                    plan.false_val",
        "if edge.select_true {\n                    plan.false_val\n"
        "                } else {\n                    plan.true_val",
        path_rules.APPLY, r"\.3(: celox_sir::RegisterId\);[^{}]*\}\s*bb\d+: \{\s*_\d+ = copy \(_\d+\.)4",
        r".4\g<1>3",
    ),
    (
        "bypass_entry", BYPASS, "block_id != eu.entry_block_id", "block_id == eu.entry_block_id",
        INLINE + "::{closure#0}", r"PartialEq>::ne", "PartialEq>::eq",
    ),
    (
        "bypass_incoming", BYPASS, "pred_counts.get(block_id) == Some", "pred_counts.get(block_id) != Some",
        INLINE + "::{closure#2}::{closure#0}", r"PartialEq>::eq", "PartialEq>::ne",
    ),
    (
        "bypass_take", BYPASS, "selected.insert(*block_id);\n                    true",
        "selected.insert(*block_id);\n                    false",
        INLINE + "::{closure#3}", r"_0 = const true;", "_0 = const false;",
    ),
    (
        "bypass_outside", BYPASS, "*use_block != block_id", "*use_block == block_id",
        "param_only_replacement" + "::{closure#0}" * 3, r"PartialEq>::ne", "PartialEq>::eq",
    ),
    (
        "bypass_cycle", BYPASS, "if *target == block_id => None", "if *target != block_id => None",
        "param_only_replacement", r"PartialEq>::eq", "PartialEq>::ne",
    ),
    (
        "bypass_type", BYPASS, "get(&args[index]) == eu.register_map", "get(&args[index]) != eu.register_map",
        "branch_type_preserved::{closure#1}", r"PartialEq>::eq", "PartialEq>::ne",
    ),
    (
        "compact_mark", X86_OPT, "*slot = true;", "*slot = false;",
        "compact_vregs::{closure#0}", "const true", "const false",
    ),
    (
        "compact_zero", X86_OPT, "let mut after = 0u32;", "let mut after = 1u32;",
        "compact_vregs", "= const 0_u32;", "= const 1_u32;",
    ),
    (
        "compact_next", X86_OPT, "after.checked_add(1)", "after.checked_add(2)",
        "compact_vregs", "const 1_u32", "const 2_u32",
    ),
    (
        "compact_skip", X86_OPT, "after == before", "after != before",
        "compact_vregs", r"Eq\(move (_\d+), copy _2\)", r"Ne(move \1, copy _2)",
    ),
    (
        "compact_drop", X86_OPT, "mapped == u32::MAX", "mapped != u32::MAX",
        "compact_vregs", r"Eq\(copy (_\d+), const core::num::<impl u32>::MAX", r"Ne(copy \1, const core::num::<impl u32>::MAX",
    ),
    (
        "compact_keep", X86_MIR, "self.buf[index] != self.buf[len - 1]", "self.buf[index] == self.buf[len - 1]",
        compact_rules.sorted_name,
        "PartialEq>::ne", "PartialEq>::eq",
    ),
    (
        "flag_condition",
        "celox-backend-x86/src/backend/native/mir_verify.rs",
        "cond.is_some() == predicate.is_some()",
        "cond.is_some() != predicate.is_some()",
        "verify_instruction_constraints",
        r"(Option::<native::mir::BranchPredicate>::is_some\([^\n]+\s+}\s+bb\d+: \{\s+_\d+ = )Eq\(",
        r"\1Ne(",
    ),
    (
        "operand_layout", X86_MIR, "Uses::one(*c)", "Uses::none()",
        lambda text: operand_rules.method_name(text, "uses"),
        r"(as Some\)\.0: native::mir::VReg\);)\s*_\d+ = copy \(\*_\d+\);\s*_0 = Uses::one\(move _\d+\)",
        r"\1 _0 = Uses::none()",
    ),
    (
        "operand_layout", X86_MIR,
        "Some(BranchPredicate::Compare { lhs, rhs, .. }) => Uses::two(*lhs, *rhs)",
        "Some(BranchPredicate::Compare { lhs, rhs, .. }) => Uses::two(*lhs, *lhs)",
        lambda text: operand_rules.method_name(text, "uses"),
        r"(as Some\)\.0: native::mir::BranchPredicate\) as Compare\)\.)1(: native::mir::VReg)", r"\g<1>0\2",
    ),
    (
        "operand_layout", X86_MIR, "Uses::five(*guard, *lhs, *rhs, *true_val, *false_val)",
        "Uses::five(*guard, *lhs, *rhs, *true_val, *true_val)",
        lambda text: operand_rules.method_name(text, "uses"),
        r"(Uses::five\((?:move _\d+, ){3}move (_\d+), move )_\d+", r"\g<1>\2",
    ),
    (
        "operand_layout", X86_MIR, "if *high == old {\n                    *high = new;",
        "if *low == old {\n                    *low = new;",
        lambda text: operand_rules.method_name(text, "rewrite_use"),
        r"(as Pack128\)\.)2(: native::mir::VReg)", r"\g<1>1\2",
    ),
    (
        "sink_window", X86_OPT, "const WINDOW: usize = 4;", "const WINDOW: usize = 3;",
        X86_SINK, r"(\[copy _\d+; )4\]", r"\g<1>3]",
    ),
    (
        "sink_base", X86_OPT, "let mut base = 1;", "let mut base = 0;",
        X86_SINK, r"(= const )1_usize;", r"\g<1>0_usize;",
    ),
    (
        "sink_move", X86_OPT, "pos >= base", "pos <= base",
        X86_SINK, r"Ge\(copy", "Le(copy",
    ),
    (
        "sink_move", X86_OPT, "!near.contains(&(pos - base))", "near.contains(&(pos - base))",
        X86_SINK, r"(usize\]>::contains\([^;]+;" + SWITCH_TAIL, SWITCH_ARMS,
    ),
    (
        "sink_changed", X86_OPT, "previous[target] = i;\n                    changed = true;",
        "previous[target] = i;\n                    changed = false;", X86_SINK, "const true;", "const false;",
    ),
    (
        "sink_swap", X86_OPT, "while previous[i] != i", "while previous[i] == i",
        X86_SINK, r"Ne\(move", "Eq(move",
    ),
    (
        "cfg_eligible", X86_OPT, "!phi_predecessors.contains", "phi_predecessors.contains",
        X86_CFG, r"(::contains::<native::mir::BlockId>\([^;]+;" + SWITCH_TAIL, SWITCH_ARMS,
    ),
    (
        "cfg_eligible", X86_OPT, "block.insts.len() == 1", "block.insts.len() == 2",
        X86_CFG, r"(Eq\(move _\d+, const )1_usize", r"\g<1>2_usize",
    ),
    (
        "cfg_break", X86_OPT, "!seen.insert(next)", "seen.insert(next)",
        X86_CFG, r"(::insert\(move _\d+, copy _\d+\) ->[^;]+;" + SWITCH_TAIL, SWITCH_ARMS,
    ),
    (
        "cfg_insert", X86_OPT, "target != src", "target == src",
        X86_CFG, r"<native::mir::BlockId as PartialEq>::ne", "<native::mir::BlockId as PartialEq>::eq",
    ),
    (
        "cfg_retain", X86_OPT, "!resolved.contains_key", "resolved.contains_key",
        X86_CFG + "::{closure#4}", r"Not\((move _\d+)\)", r"\1",
    ),
    (
        "cfg_pair", X86_OPT, "true_bb == false_bb", "true_bb != false_bb",
        X86_CFG, r"(?s)(PartialEq>::)eq(.*?<&mut native::mir::BlockId as PartialEq>::)eq", r"\1ne\2ne",
    ),
    (
        "cfg_table", X86_OPT, "candidate == target", "candidate != target",
        X86_CFG + "::{closure#5}::{closure#0}", "PartialEq>::eq", "PartialEq>::ne",
    ),
    (
        "if_eligible", IF_CONVERSION, "known.is_none_or", "known.is_some_and",
        "convert", "::is_none_or::", "::is_some_and::",
    ),
    (
        "if_plain", IF_CONVERSION, "&& triggers.is_empty()", "&& !triggers.is_empty()",
        "plain_store", r"(TriggerIdWithKind>::is_empty\([^;]+;\s*}\s*bb\d+: \{\s*"
        r"switchInt\(move _\d+\) -> \[0: )(bb\d+)(, otherwise: )(bb\d+)", r"\g<1>\4\3\2",
    ),
    (
        "if_conflict", IF_CONVERSION, "then_target != else_target", "then_target == else_target",
        "pass_if_conversion::plan::{closure#1}", "PartialEq>::ne", "PartialEq>::eq",
    ),
    (
        "if_reject", IF_CONVERSION, "|| loads_overlap_stores(eu", "|| !loads_overlap_stores(eu",
        "pass_if_conversion::plan", r"(loads_overlap_stores\([^;]+;\s*}\s*bb\d+: \{\s*"
        r"switchInt\(move _\d+\) -> \[0: )(bb\d+)(, otherwise: )(bb\d+)", r"\g<1>\4\3\2",
    ),
    (
        "if_arguments", IF_CONVERSION, "Mux(selected, cond, then_value, else_value)",
        "Mux(selected, cond, else_value, then_value)", "apply",
        r"(::Mux\(move _\d+, copy _\d+)" + SWAP_ALTERNATIVES[0], SWAP_ALTERNATIVES[1],
    ),
    (
        "if_values", IF_CONVERSION, "Mux(value, cond, then_value, else_value)",
        "Mux(value, cond, else_value, then_value)", "apply",
        r"(::Mux\(copy _\d+, copy _\d+)" + SWAP_ALTERNATIVES[0], SWAP_ALTERNATIVES[1],
    ),
    (
        "x_sign32", X86_IMMEDIATES, "((imm as i64 as u64) == value)", "((imm as i64 as u64) != value)",
        "immediates::sign_extended_i32", r"Eq\(move", "Ne(move",
    ),
    (
        "x_store_mask", X86_OPT, "OpSize::S32 => value & u64::from(u32::MAX)",
        "OpSize::S32 => value & u64::from(u16::MAX)", X86_STORE, MAX_32 + r"(?=[\s\S]*" + MAX_32 + ")", MAX_16,
    ),
    (
        "x_update_mask", X86_OPT, UPDATE_PREFIX + "u64::from(u32::MAX)",
        UPDATE_PREFIX + "u64::from(u16::MAX)", X86_STORE, MAX_32 + r"(?![\s\S]*" + MAX_32 + ")", MAX_16,
    ),
    (
        "x_decrement", X86_OPT, 'expect("counted store source") -= 1', 'expect("counted store source") -= 2',
        X86_STORE, r"(SubWithOverflow\(copy \(\*_\d+\), const )1(_usize\);[^;]*const )1_usize",
        r"\g<1>2\g<2>2_usize",
    ),
    (
        "x_prune", X86_OPT, "use_counts.get(dst).copied().unwrap_or(0) == 0",
        "use_counts.get(dst).copied().unwrap_or(0) != 0", X86_STORE + "::{closure#0}", r"Eq\(move", "Ne(move",
    ),
    (
        "x_unique", X86_OPT, "use_counts.get(&stored).copied() != Some(1)",
        "use_counts.get(&stored).copied() != Some(2)", X86_STORE + "::promoted[2]", "1_usize", "2_usize",
    ),
    (
        "x_flags", X86_OPT, "Some((src, imm, true, false))", "Some((src, imm, false, false))",
        X86_STORE, "const true, const false", "const false, const false",
    ),
    (
        "x_store_or", X86_OPT, "if is_or {\n                            MInst::OrStoreImm",
        "if is_or {\n                            MInst::AndStoreImm",
        X86_STORE, "MInst::OrStoreImm", "MInst::AndStoreImm",
    ),
    (
        "x_reject", X86_OPT, "immediate <= i32::MAX as u64", "immediate > i32::MAX as u64",
        X86_STORE, r"Le\(copy", "Gt(copy",
    ),
    (
        "record_shift", X86_OPT, "(1..=3).contains(imm)", "(1..=4).contains(imm)",
        X86_INDEX + "::promoted[2]", "3_u8", "4_u8",
    ),
    (
        "x_scale", X86_OPT, "*scale = 1 << shift;", "*scale = 2 << shift;",
        X86_INDEX, r"Shl\(const 1_u8", "Shl(const 2_u8",
    ),
    (
        "x_can_scale", X86_OPT, "if *scale != 1 || use_counts", "if *scale != 2 || use_counts",
        X86_INDEX, r"(Ne\(move _\d+, const )1_u8", r"\g<1>2_u8",
    ),
    (
        "x_disp", X86_OPT, "displacement.checked_mul(i32::from(*scale))",
        "displacement.checked_add(i32::from(*scale))", X86_INDEX, "::checked_mul", "::checked_add",
    ),
    (
        "arm_unique", ARM_MEMORY, "uses.get(&source) != Some(&1)", "uses.get(&source) != Some(&2)",
        "narrow_masked_loads::promoted[0]", "1_usize", "2_usize",
    ),
    (
        "arm_fits", ARM_MEMORY, "remaining_lsb + width <=", "remaining_lsb + width >=",
        "narrow_masked_loads::{closure#0}", r"Le\(", "Ge(",
    ),
    (
        "arm_within", ARM_MEMORY, "byte_delta + new_size.bytes() >", "byte_delta + new_size.bytes() <",
        "narrow_masked_loads", r"Gt\(move", "Lt(move",
    ),
    (
        "arm_adjust", ARM_MEMORY, "*lsb = remaining_lsb;", "*lsb = byte_delta;",
        "narrow_masked_loads",
        r"(?s)((_\d+) = Div\(copy _\d+, const 8_u8\);.*?)(_\d+)( = Rem\(copy _\d+, const 8_u8\);"
        r".*?as BitExtract\)\.2: u8\);\s*\(\*_\d+\) = copy )\3;",
        r"\1\3\4\2;",
    ),
    (
        "arm_find", ARM_MEMORY, "value.start <= start", "value.start >= start",
        ARM_FORWARD + "::{closure#1}", r"Le(?=\(move _\d+, move _\d+\);\s*switchInt)", "Ge",
    ),
    (
        "arm_clear", ARM_MEMORY, "value.end <= start", "value.end >= start",
        ARM_FORWARD + "::{closure#2}", r"Le(?=\(move _\d+, move _\d+\);\s*switchInt)", "Ge",
    ),
    (
        "arm_cover", ARM_MEMORY, "old_end <= end", "old_end >= end",
        ARM_DEAD + "::{closure#1}", r"Le\(copy", "Ge(copy",
    ),
    (
        "arm_read", ARM_MEMORY, "end <= old_start", "end >= old_start",
        ARM_DEAD + "::{closure#2}", r"Le\(move", "Ge(move",
    ),
    (
        "arm_window", ARM_MEMORY, "position - store <= 16", "position - store <= 15",
        ARM_DEAD + "::{closure#0}", "16_usize", "15_usize",
    ),
    (
        "arm_move", ARM_MEMORY, "size == OpSize::S64", "size == OpSize::S32",
        ARM_FORWARD + "::promoted[0]", "OpSize::S64", "OpSize::S32",
    ),
    (
        "arm_field", ARM_MEMORY, "(start - value.start) * 8", "(start - value.start) * 4",
        ARM_FORWARD, r"(MulWithOverflow\(copy _\d+, const )8(_i64\);[^;]*const )8_i64", r"\g<1>4\g<2>4_i64",
    ),
    (
        "arm_zero", ARM_MEMORY, "zero_extended: false", "zero_extended: true",
        ARM_FORWARD, "zero_extended: const false", "zero_extended: const true",
    ),
    (
        "hoist_targets", SHARED_LOAD, "true_block.0 == false_block.0", "true_block.0 != false_block.0",
        HOIST_NAME, r"(?s)\A(.*?as Branch\)\.1:.*?as PartialEq>::)eq", r"\1ne",
    ),
    (
        "hoist_shared", SHARED_LOAD, ".as_slice() != [cfg.index[&bid]]", ".as_slice() == [cfg.index[&bid]]",
        HOIST_NAME + "::{closure#1}", r"as PartialEq<\[usize; 1\]>>::ne", "as PartialEq<[usize; 1]>>::eq",
    ),
    (
        "hoist_pair", SHARED_LOAD, "addr_t == addr_f", "addr_t != addr_f",
        HOIST_NAME, r"(<&RegionedAbsoluteAddrBase<StateObjectId> as PartialEq>::)eq", r"\1ne",
    ),
    (
        "hoist_barrier", SHARED_LOAD, "if inst.is_host_interaction()", "if !inst.is_host_interaction()",
        HOIST_NAME + "::{closure#2}",
        r"(?s)\A(.*?::is_host_interaction\(.*?switchInt\(move _\d+\) -> \[0: )(bb\d+)(, otherwise: )(bb\d+)",
        r"\g<1>\4\3\2",
    ),
    (
        "hoist_remove", SHARED_LOAD, "t_block.instructions.remove(0)", "t_block.instructions.remove(1)",
        HOIST_NAME, r"(?s)\A(.*?::remove\(move _\d+, const )0_usize", r"\g<1>1_usize",
    ),
    (
        "add_initial_simplification_order", BUILDER,
        "partial_forwarding && self.on(SirPass::PartialForward)",
        "partial_forwarding && self.on(SirPass::Gvn)",
        builder_rules.method(builder_rules.INITIAL), "policy::SirPass::PartialForward", "policy::SirPass::Gvn",
    ),
    (
        "add_initial_simplification_order", BUILDER,
        "AfterGvn::PostCleanup => passes.add_pass(PostGvnCfgCleanupPass)",
        "AfterGvn::PostCleanup => passes.add_pass(ControlFlowSimplifyPass)",
        builder_rules.method(builder_rules.INITIAL),
        r"PostGvnCfgCleanupPass>\(copy _2, const pass_control_flow_simplify::PostGvnCfgCleanupPass",
        "ControlFlowSimplifyPass>(copy _2, const pass_control_flow_simplify::ControlFlowSimplifyPass",
    ),
    (
        "combinational_order", BUILDER,
        "program, true, false, AfterGvn::Simplify", "program, true, false, AfterGvn::PostCleanup",
        builder_rules.method("combinational"), "AfterGvn::Simplify", "AfterGvn::PostCleanup",
    ),
    (
        "combinational_order", BUILDER,
        "skip_final_schedule: false,", "skip_final_schedule: true,",
        builder_rules.method("combinational"), "skip_final_schedule: const false", "skip_final_schedule: const true",
    ),
    (
        "combinational_order", BUILDER,
        "IfConversionPass::GuardedSelect", "IfConversionPass::General",
        builder_rules.method("combinational"), "IfConversionPass::GuardedSelect", "IfConversionPass::General",
    ),
    (
        "apply_only_order", BUILDER,
        "if self.on(SirPass::CommitSinking)", "if self.on(SirPass::SplitWideCommits)",
        builder_rules.method("apply_only"), "policy::SirPass::CommitSinking", "policy::SirPass::SplitWideCommits",
    ),
    (
        "fused_ff_post_order", BUILDER,
        "if self.on(SirPass::SplitCoalescedStores)", "if self.on(SirPass::CoalesceStores)",
        builder_rules.method("fused_ff_post"), "policy::SirPass::SplitCoalescedStores", "policy::SirPass::CoalesceStores",
    ),
    (
        "fused_comb_ff_late_order", BUILDER,
        "if self.on(SirPass::SparseCaseDispatch)", "if self.on(SirPass::ControlFlowSimplify)",
        builder_rules.method("fused_comb_ff_late"), "policy::SirPass::SparseCaseDispatch",
        "policy::SirPass::ControlFlowSimplify",
    ),
    (
        "cache_origin", BLOCK_OPT,
        "Cached::Stored(src_reg, *width)", "Cached::Loaded(src_reg, *width)",
        block_rules.ELIMINATE, r"Cached::Stored\(copy ", "Cached::Loaded(copy ",
    ),
    (
        "cache_load", BLOCK_OPT,
        "can_forward_planes(planes.four_state", "can_forward_planes(!planes.four_state",
        block_rules.cache_method("for_load"),
        r"( = copy \(_2.0: bool\);)(\s+_\d+ = copy \(_2.1:[^\n]+;\s+_\d+ = can_forward_planes\(move )(_\d+),",
        r"\1 _900 = Not(move \3);\2_900,",
    ),
    (
        "cache_commit", BLOCK_OPT,
        "four_state || width > 64", "four_state || width >= 64",
        block_rules.cache_method("for_commit"), r"Gt\(copy ", "Ge(copy ",
    ),
    (
        "cache_slice", BLOCK_OPT,
        "load.load_width > width", "load.load_width >= width",
        block_rules.SUBSUME + "::{closure#1}::{closure#0}", r"Gt\(move ", "Ge(move ",
    ),
    (
        "block_local_order", BLOCK_OPT,
        "if !skip_final_schedule {", "if skip_final_schedule {",
        block_rules.ORDER,
        r"(switchInt\(copy _5\) -> \[0: )(bb\d+), otherwise: (bb\d+)", r"\1\3, otherwise: \2",
    ),
    (
        "block_order", OPTIMIZE_BLOCKS,
        "schedule_instructions(&mut block.instructions, 8)", "schedule_instructions(&mut block.instructions, 7)",
        block_rules.run_name, r"(schedule_instructions::<[^\n]+, const )8_usize", r"\g<1>7_usize",
    ),
    (
        "block_order", OPTIMIZE_BLOCKS,
        "true,\n                &self.element_widths,", "false,\n                &self.element_widths,",
        block_rules.run_name, r"(optimize_block::<[^\n]+, const )true,", r"\1false,",
    ),
    (
        "split_target", SPLIT_STORE,
        "if *width > 64 && triggers.is_empty()", "if *width >= 64 && triggers.is_empty()",
        split_rules.MAIN, r"Gt\(move (_\d+), const 64_usize\)", r"Ge(move \1, const 64_usize)",
    ),
    (
        "split_target", SPLIT_STORE,
        "args.len() >= 4", "args.len() > 4",
        split_rules.closure(1), r"Ge\(move ", "Gt(move ",
    ),
    (
        "split_source", SPLIT_STORE,
        "*width == 0 || *width > 64", "*width == 0 || *width > 32",
        split_rules.closure(3), "const 64_usize", "const 32_usize",
    ),
    (
        "split_size", SPLIT_STORE,
        "!= Some(width)", "== Some(width)",
        split_rules.MAIN, r"(<Option<usize> as PartialEq>::)ne\(", r"\1eq(",
    ),
    (
        "split_barrier", SPLIT_STORE,
        "inst.is_observable() || inst.may_fail()", "inst.is_observable() || !inst.may_fail()",
        split_rules.MAIN,
        r"(?s)(::may_fail\(copy _\d+\) -> \[return: (bb\d+), unwind: bb\d+\];\s+}\s+\2: \{\s+"
        r"switchInt\(move _\d+\) -> \[0: )(bb\d+), otherwise: (bb\d+)", r"\1\4, otherwise: \3",
    ),
    (
        "split_new", SPLIT_STORE,
        "> max_store_width", ">= max_store_width",
        split_rules.closure(4), r"Gt\(move ", "Ge(move ",
    ),
    (
        "split_next", SPLIT_STORE, "chunk_offset += chunk_width", "chunk_offset -= chunk_width",
        split_rules.MAIN,
        r"AddWithOverflow(\(copy _\d+, copy _\d+\);\s+assert\(!move \(_\d+.1: bool\), "
        r"\"attempt to compute .\{\} )\+", r"SubWithOverflow\1-",
    ),
    (
        "split_lo", SPLIT_STORE,
        "zip(arg_widths).rev().collect", "zip(arg_widths).collect",
        split_rules.MAIN,
        r"(_\d+) = <(Zip<[^\n]+>) as Iterator>::rev\(move (_\d+)\) -> \[return: (bb\d+), unwind: bb\d+\];"
        r"\s+}\s+\4: \{\s+(_\d+ = <)Rev<\2>( as Iterator>::collect::<[^\n]+>\(move )\1\)",
        r"\5\2\6\3)",
    ),
    (
        "split_hi", SPLIT_STORE,
        ".rev()\n                        .map(|(source, _)| *source)", ".map(|(source, _)| *source)",
        split_rules.MAIN,
        r"(_\d+) = <(std::slice::Iter<[^\n]+>) as Iterator>::rev\(move (_\d+)\) -> "
        r"\[return: (bb\d+), unwind: bb\d+\];\s+}\s+\4: \{\s+(_\d+ = <)Rev<\2>"
        r"( as Iterator>::map::<[^\n]+>\(move )\1(, const ZeroSized:[^\n]+\s+}\s+bb\d+: \{\s+_\d+ = <Map<)Rev<\2>",
        r"\5\2\6\3\7\2",
    ),
    (
        "cfg_order", SCCP,
        "thread_correlated_case_edges(eu, known_two_state.as_ref());\n            if !dominated_mux_changed",
        "simplify_dominated_muxes(eu, known_two_state.as_ref());\n            if !dominated_mux_changed",
        process_rules.cleanup_name, " = thread_correlated_case_edges\\(", " = simplify_dominated_muxes(",
    ),
    (
        "cfg_again", SCCP,
        "if !sccp_changed && !dominated_mux_changed", "if sccp_changed && !dominated_mux_changed",
        process_rules.control_name,
        r"(?s)\A(.*?debug sccp_changed => (_\d+);.*?switchInt\(copy \2\) -> \[0: )(bb\d+)(, otherwise: )(bb\d+)",
        r"\g<1>\5\4\3",
    ),
    (
        "cfg_finish", SCCP, "if !changed {", "if changed {", "finish_cfg_rewrites",
        r"(switchInt\(copy _2\) -> \[0: )(bb\d+)(, otherwise: )(bb\d+)", r"\g<1>\4\3\2",
    ),
    (
        "process_order", "celox-sir-opt/src/optimizer/pipeline/builder.rs",
        PROCESS_START + "ControlFlowSimplify)", PROCESS_START + "Gvn)",
        process_rules.process_name, "policy::SirPass::ControlFlowSimplify", "policy::SirPass::Gvn",
    ),
    (
        "process_order", "celox-sir-opt/src/optimizer/pipeline/builder.rs",
        PROCESS_START + "ControlFlowSimplify) {\n            passes.add_pass(ControlFlowSimplifyPass);",
        PROCESS_START + "ControlFlowSimplify) {\n            passes.add_pass(DeadCodeEliminationPass);",
        process_rules.process_name,
        "pass_control_flow_simplify::ControlFlowSimplifyPass>"
        r"\(move (_\d+), const pass_control_flow_simplify::ControlFlowSimplifyPass",
        r"pass_dead_code_elimination::DeadCodeEliminationPass>"
        r"(move \1, const pass_dead_code_elimination::DeadCodeEliminationPass",
    ),
    (
        "wide_load", MASK_ANALYSIS, "65..) | SIRInstruction::Call", "66..) | SIRInstruction::Call",
        "proven_clear_registers::{closure#1}::{closure#0}", "65_usize", "66_usize",
    ),
    (
        "two_state_load", MASK_ANALYSIS, "ty.width() <= 64", "ty.width() <= 65",
        "proven_clear_registers::{closure#2}::{closure#0}", "64_usize", "65_usize",
    ),
    (
        "two_state_call", MASK_ANALYSIS, "|_| false,\n        |_| true,", "|_| true,\n        |_| true,",
        "proven_clear_registers::{closure#3}", "const false;", "const true;",
    ),
    (
        "two_state_division", MASK_ANALYSIS, "|_| false,\n        |_| true,", "|_| false,\n        |_| false,",
        "proven_clear_registers::{closure#4}", "const true;", "const false;",
    ),
    (
        "plane_seed", MASK_ANALYSIS, "if val.mask.is_zero()", "if val.payload.is_zero()",
        "infer_two_state", r"\.1: num_bigint::BigUint", ".0: num_bigint::BigUint",
    ),
    (
        "divisor_seed", MASK_ANALYSIS, "if !val.payload.is_zero()", "if !val.mask.is_zero()",
        "infer_two_state", r"\.0: num_bigint::BigUint", ".1: num_bigint::BigUint",
    ),
    (
        "plane_need", MASK_ANALYSIS, "nonzero_imm.contains(*rhs)", "nonzero_imm.contains(*lhs)",
        "infer_two_state",
        r"(?s)\A(.*?debug nonzero_imm => (_\d+);.*?debug lhs => (_\d+);.*?debug rhs => (_\d+);.*?"
        r"= &\2;\s*_\d+ = copy \(\*)\4(?=\);\s*_\d+ = RegisterSet::contains)",
        r"\1\3",
    ),
    (
        "commutative_table", "celox-design/src/lib.rs",
        "BinaryOp::Add\n                | BinaryOp::Mul\n                | BinaryOp::And",
        "BinaryOp::Add\n                | BinaryOp::Sub\n                | BinaryOp::And",
        commutative, r", 2: bb", ", 1: bb",
    ),
    (
        "order_independent", GVN, "dst.width() <= lhs.width()", "dst.width() >= lhs.width()",
        "order_independent", r"(_[1-9]\d* = )Le\(move ", r"\1Ge(move ",
    ),
    (
        "gvn_binary", GVN, "PureExprKey::Binary(*op, lhs, rhs)", "PureExprKey::Binary(*op, lhs, lhs)",
        "pure_expression_key", r"(PureExprKey::Binary\(move _\d+, copy (_\d+), copy )_\d+", r"\1\2",
    ),
    (
        "gvn_mux", GVN, "PureExprKey::Mux(*cond, *then_value, *else_value)",
        "PureExprKey::Mux(*cond, *then_value, *then_value)", "pure_expression_key",
        r"(PureExprKey::Mux\(move _\d+, move (_\d+), move )_\d+", r"\1\2",
    ),
    (
        "next_id", "celox-sir-opt/src/optimizer/passes/analysis/shared.rs",
        "*counter = counter.wrapping_add(1);", "*counter = counter.wrapping_add(2);",
        "shared::next_register_id", "const 1_usize", "const 2_usize",
    ),
    (
        "retry_id", "celox-sir-opt/src/optimizer/passes/analysis/shared.rs",
        "if !register_map.contains_key(&candidate)", "if register_map.contains_key(&candidate)",
        "shared::next_register_id",
        r"switchInt\(move (_\d+)\) -> \[0: (bb\d+), otherwise: (bb\d+)\];",
        r"switchInt(move \1) -> [0: \3, otherwise: \2];",
    ),
    (
        "initial_unknown", SCCP, "let mut unknown_edge = true;", "let mut unknown_edge = false;",
        CASE_PRED, r"( = const false;\s+_\d+ = )const true;(\s+_\d+ = <std::collections::HashSet)",
        r"\1const false;\2",
    ),
    (
        "equal_edge", SCCP, "raw_equal_when_true ^ inverted", "raw_equal_when_true & inverted",
        CASE_PRED, r"BitXor\(move ", "BitAnd(move ",
    ),
    (
        "wildcard_right", SCCP, "&& input == rhs", "&& input != rhs",
        CASE_PRED, r"RegisterId as PartialEq>::eq", "RegisterId as PartialEq>::ne",
    ),
    (
        "case_present", SCCP, "*candidate < position", "*candidate <= position",
        "constant_occurs_at_or_after::{closure#0}", r"Lt\(move ", "Le(move ",
    ),
    (
        "known_self", SCCP, "if reg_two_state(*lhs) && lhs == rhs",
        "if reg_two_state(*lhs) && lhs != rhs", "evaluate_instruction",
        r"<&celox_sir::RegisterId as PartialEq>::eq", "<&celox_sir::RegisterId as PartialEq>::ne",
    ),
    (
        "self_cmp", SCCP,
        "BinaryOp::Eq => return LatticeValue::Constant(SIRValue::new(1u8))",
        "BinaryOp::Eq => return LatticeValue::Constant(SIRValue::new(0u8))",
        "evaluate_instruction", r"(?s)\A(.*?new::<u8>\(const )1_u8", r"\g<1>0_u8",
    ),
    (
        "controls_iff", SCCP, "let zero = |operand| exact_truth(operand) == Some(false)",
        "let zero = |operand| exact_truth(operand) == Some(true)",
        "evaluate_instruction::{closure#3}::promoted[0]", r"Some\(const false\)", "Some(const true)",
    ),
    (
        "zero_product", SCCP, "zero(left) && unmasked(*rhs, right)",
        "zero(left) && unmasked(*lhs, left)", "evaluate_instruction",
        r"(?s)\A(.*?(_\d+) = &\(\(\(\*_1\) as Binary\)\.1: .*?"
        r"(_\d+) = LatticeValues::get\(copy _2, copy \2\).*?= copy \(\*)_\d+"
        r"(\);\s*_\d+ = \(move _\d+, copy )_\d+(?=\);\s*_\d+ = <\{closure@[^}]+} "
        r"as Fn<\(celox_sir::RegisterId, Option<&LatticeValue>)",
        r"\1\2\4\3",
    ),
    (
        "algebraic_id", SCCP,
        "is_some_and(|(a, b)| a == b)\n    };\n    let identity",
        "is_some_and(|(a, b)| a != b)\n    };\n    let identity",
        "algebraic_replacement::{closure#3}::{closure#0}", r"PartialEq>::eq", "PartialEq>::ne",
    ),
    (
        "keep_and", SCCP, "exact(constant)?.payload == width_mask(width)",
        "exact(constant)?.payload != width_mask(width)",
        "algebraic_replacement::{closure#7}", r"PartialEq>::eq", "PartialEq>::ne",
    ),
    *[
        (
            name, SCCP, old, old.replace("identity(*" + arg, "identity(*" + other),
            "algebraic_replacement",
            rf"(?s)\A(.*?(_\d+) = &\(\(\(\*_1\) as Binary\)\.{field}: "
            rf"(?:.*?_0 = <\{{closure@){{{prior}}}.*?= copy \(\*)_\d+"
            r"(?=\);\s*_\d+ = \(move _\d+,\);\s*_0 = <\{closure@)",
            r"\1\2",
        )
        for name, old, arg, other, field, prior in [
            ("self_id", "two_state(*lhs) => return identity(*lhs)", "lhs", "rhs", 3, 0),
            ("neutral_id", "Xor if is_zero(*lhs) && two_state(*rhs) => {\n            identity(*rhs)",
             "rhs", "lhs", 1, 1),
            ("unshift_id", "Sar if is_zero(*rhs) => identity(*lhs)", "lhs", "rhs", 3, 5),
        ]
    ],
    (
        "positive_one", SCCP, "!signed || width > 1", "!signed || width >= 1",
        "positive_one", r"Gt\(copy _2, const 1_usize\)", "Ge(copy _2, const 1_usize)",
    ),
    (
        "proves_equality", SCCP, "unknown_edge != equal_edge", "unknown_edge == equal_edge",
        "proves_equality", r"Ne\(copy _4, copy _5\)", "Eq(copy _4, copy _5)",
    ),
    (
        "same_width", "celox-sir-opt/src/optimizer/passes/analysis/shared.rs", "a.width() == b.width()", "a.width() != b.width()",
        "shared::same_width::{closure#0}", r"Eq\(move ", "Ne(move ",
    ),
    (
        "edge_dominates", SCCP, "predecessor == source", "predecessor != source",
        "branch_edge_dominates_block::{closure#0}", r"Eq\(copy ", "Ne(copy ",
    ),
    (
        "sccp_join", SCCP,
        "if old == &new", "if old != &new", "merge_value",
        "SIRValue as PartialEq>::eq", "SIRValue as PartialEq>::ne",
    ),
    (
        "sccp_truth", SCCP,
        "Some(!value.payload.is_zero())", "Some(!value.mask.is_zero())",
        "exact_truth", r"\.0: num_bigint::BigUint", ".1: num_bigint::BigUint",
    ),
    (
        "sccp_cancel", SCCP, "out.width() <= arg.width()", "out.width() >= arg.width()",
        "self_cancels::{closure#0}", r"Le\(move ", "Ge(move ",
    ),
    (
        "sccp_entry", SCCP,
        "values.insert(parameter, LatticeValue::Overdefined)", "values.insert(parameter, LatticeValue::Unknown)",
        "analyze", r"LatticeValue::Overdefined;", "LatticeValue::Unknown;",
    ),
    (
        "sccp_imm", SCCP,
        "SIRValue::new(value.payload.clone())", "SIRValue::new(value.mask.clone())",
        "evaluate_instruction", r"(\(\*_\d+\)\.)0: num_bigint::BigUint", r"\g<1>1: num_bigint::BigUint",
    ),
    *[
        (
            name, SCCP, old, new, "evaluate_instruction",
            rf"(?s)\A(.*?debug {src} => (_\d+);.*?debug {other} => (_\d+);.*?"
            r"celox_sir::RegisterType::is_signed\(copy )\2\)", r"\1\3)",
        )
        for name, old, new, src, other in [
            ("sccp_unary", "src.is_signed()", "out.is_signed()", "src", "out"),
            ("sccp_binary", "lt.is_signed()", "rt.is_signed()", "lt", "rt"),
        ]
    ],
    (
        "sccp_jump", SCCP,
        "SIRTerminator::Jump(true_block.0, true_block.1.clone())",
        "SIRTerminator::Jump(false_block.0, false_block.1.clone())",
        "apply_sccp_rewrites::{closure#4}", r"(?s)(no_retag copy \(_1\.)0(: &\(celox_sir::BlockId.*?no_retag copy \(_1\.)0(: &\(celox_sir::BlockId)",
        r"\g<1>1\g<2>1\3",
    ),
    (
        "stop_alias", "celox-sir-opt/src/optimizer/passes/analysis/shared.rs",
        "if next == target", "if next != target", "resolve_transitive_aliases",
        "as PartialEq>::eq", "as PartialEq>::ne",
    ),
    (
        "copy_mux", "celox-sir-opt/src/optimizer/passes/memory/pass_store_load_forwarding.rs",
        "if then_value == else_value", "if then_value != else_value",
        forwarding_rules.FUNCTION, r"(<&mut celox_sir::RegisterId as PartialEq>::)eq\(copy",
        r"\1ne(copy",
    ),
    (
        "interp_and", "celox-sir/src/interp.rs",
        "&& logic_operand_definitely_true(rhs, rhs_width)\n            {\n                SIRValue::new(1u8)",
        "&& logic_operand_definitely_true(rhs, rhs_width)\n            {\n                SIRValue::new(0u8)",
        "alu_binary",
        r"(?s)\A(.*?logic_operand_definitely_true\(copy _3, copy _5\)[^{}]*}\s*bb\d+: \{[^{}]*}"
        r"\s*bb\d+: \{\s*_\d+ = SIRValue::new::<u8>\(const )1_u8",
        r"\g<1>0_u8",
    ),
    (
        "reduce_logic", SCCP,
        "LogicAnd if is_one(*lhs) => Some(SIRInstruction::Unary(*dst, UnaryOp::Or, *rhs))",
        "LogicAnd if is_one(*lhs) => Some(SIRInstruction::Unary(*dst, UnaryOp::Or, *lhs))",
        "algebraic_replacement",
        r"(?s)\A(.*?(_\d+) = &\(\(\(\*_1\) as Binary\)\.1: .*?UnaryOp::Or;\s*_\d+ = copy \(\*)_\d+",
        r"\1\2",
    ),
    *[
        (
            name, path,
            "MInst::Xor {\n                dst: mask,\n                lhs: possible,",
            "MInst::Or {\n                dst: mask,\n                lhs: possible,",
            prefix + "four_state::lower_binary_mask", "MInst::Xor ", "MInst::Or ",
        )
        for name, path, prefix in [
            ("arm_and_mask", "celox-backend-arm64/src/isel/four_state.rs", ""),
            ("x86_and_mask", "celox-backend-x86/src/backend/native/isel/four_state.rs", "isel::"),
        ]
    ],
    (
        "below_eq", X86_OPT,
        "bound < *imm as u64", "bound <= *imm as u64",
        "mir_opt::fold_proven_comparisons::{closure#0}", r"Lt\(copy _2,", "Le(copy _2,",
    ),
    (
        "normalize_eq", X86_OPT,
        "\n                    .is_some_and(|bound| bound <= 1) =>\n                {",
        "\n                    .is_some_and(|bound| bound >= 1) =>\n                {",
        "mir_opt::fold_boolean_normalizations::{closure#0}", r"Le\(copy _2,", "Ge(copy _2,",
    ),
    (
        "invert_use", X86_OPT,
        "use_counts.get(lhs).copied() == Some(1)", "use_counts.get(lhs).copied() == Some(2)",
        "mir_opt::fold_boolean_normalizations::promoted[0]", "const 1_usize", "const 2_usize",
    ),
    (
        "cse_key", ARM_OPT,
        "commutative(CseOpcode::Add, lhs, rhs)", "commutative(CseOpcode::Sub, lhs, rhs)",
        "cse_key", "CseOpcode::Add;", "CseOpcode::Sub;",
    ),
    (
        "cse_distance", ARM_OPT,
        "index - definition_index <= MAX_REUSE_DISTANCE", "index - definition_index < MAX_REUSE_DISTANCE",
        "eliminate_nearby_common_expressions", r"Le\(move ", "Lt(move ",
    ),
    (
        "cse_move", ARM_OPT,
        "*instruction = MInst::Mov {\n                    dst: destination,",
        "*instruction = MInst::Mov32 {\n                    dst: destination,",
        "eliminate_nearby_common_expressions", r"MInst::Mov \{", "MInst::Mov32 {",
    ),
    (
        "fold_pair", ARM_OPT,
        "u32::wrapping_sub", "u32::wrapping_add", "fold_constants",
        r"wrapping_sub(.*core::num::<impl u32>::)wrapping_sub",
        r"wrapping_add\1wrapping_add",
    ),
    (
        "lhs_immediate", ARM_OPT,
        "MInst::AddImm { dst, src: rhs, imm }", "MInst::SubImm { dst, src: rhs, imm }",
        "fold_immediate_use::{closure#2}", "MInst::AddImm", "MInst::SubImm",
    ),
    (
        "rhs_immediate", ARM_OPT,
        "value < 64 => Some(MInst::SarImm", "value < 64 => Some(MInst::ShrImm",
        "fold_immediate_use", "MInst::SarImm", "MInst::ShrImm",
    ),
    (
        "compare_eq", ARM_OPT,
        "CmpKind::LtU => lhs < rhs,", "CmpKind::LtU => lhs <= rhs,",
        "compare", r"Lt\(copy _2, copy _3\)", "Le(copy _2, copy _3)",
    ),
    (
        "inverted_eq", X86_OPT,
        "CmpKind::GeS => CmpKind::LtS,", "CmpKind::GeS => CmpKind::LtU,",
        "mir_opt::invert_compare_kind", "CmpKind::LtS;", "CmpKind::LtU;",
    ),
    (
        "signed32_eq", ARM_OPT,
        "(immediate as i64 as u64) == value", "(immediate as i64 as u64) != value",
        "signed_i32", r"Eq\(move (_\d+), copy _1\)", r"Ne(move \1, copy _1)",
    ),
    (
        "multiply_eq", ARM_OPT,
        "value if value.is_power_of_two() => Some(MInst::ShlImm",
        "value if value.is_power_of_two() => Some(MInst::ShrImm",
        "multiply_by_constant", "MInst::ShlImm", "MInst::ShrImm",
    ),
    (
        "low_eq", ARM_OPT,
        "value != 0 && value.checked_add(1)", "value == 0 && value.checked_add(1)",
        "is_low_mask", r"Ne\(copy _1, const 0_u64\)", "Eq(copy _1, const 0_u64)",
    ),
    (
        "remove_mask", ARM_OPT,
        "bound <= u64::from(imm)", "bound >= u64::from(imm)",
        "remove_redundant_low_masks::{closure#1}",
        r"Le\(copy (_\d+), move (_\d+)\)", r"Ge(copy \1, move \2)",
    ),
    (
        "previous_store",
        "celox-sir-opt/src/optimizer/passes/memory/pass_store_load_forwarding.rs",
        "start + entry.width > off", "start + entry.width >= off",
        forwarding_rules.FUNCTION,
        r"Gt\(move (_\d+), copy (_\d+)\)", r"Ge(move \1, copy \2)",
    ),
    (
        "covers_load",
        "celox-sir-opt/src/optimizer/passes/memory/pass_store_load_forwarding.rs",
        "load_end <= store_offset + entry.width", "load_end < store_offset + entry.width",
        forwarding_rules.FUNCTION,
        r"Le\(copy (_\d+), move (_\d+)\)", r"Lt(copy \1, move \2)",
    ),
    (
        "forward_planes",
        "celox-sir-opt/src/optimizer/passes/analysis/sir_analysis.rs",
        "load_width > 64",
        "load_width >= 64",
        "can_forward_planes",
        r"Gt\(copy _2, const 64_usize\)",
        r"Ge(copy _2, const 64_usize)",
    ),
    (
        "or_alias",
        "celox-sir-opt/src/optimizer/passes/memory/pass_store_load_forwarding.rs",
        "if register_map.get(dst) == register_map.get(lhs) {\n                                    aliases.",
        "if register_map.get(dst) != register_map.get(lhs) {\n                                    aliases.",
        forwarding_rules.FUNCTION,
        r"(<Option<&celox_sir::RegisterType> as PartialEq>::)eq(?=[^{}]+;\s*\}\s*"
        r"bb\d+: \{\s*switchInt[^{}]+\}\s*bb\d+: \{[^{}]+::insert\([^{}]+\}\s*"
        r"bb\d+: \{[^{}]+BooleanExpression::Same\(move [^{}]+\}\s*bb\d+: \{[^{}]+boolean_selection\()",
        r"\1ne",
    ),
    (
        "piece_read",
        "celox-sir-opt/src/optimizer/passes/memory/pass_partial_forward.rs",
        "previous.base.end == base.end", "previous.base.end != base.end",
        "partial_forward_block",
        r"(\.1: usize\);\s*_\d+ = )Eq\(move (_\d+), move (_\d+)\)",
        r"\1Ne(move \2, move \3)",
    ),
    (
        "piece_contains",
        "celox-sir-opt/src/optimizer/passes/memory/pass_partial_forward.rs",
        "other.end <= self.end", "other.end < self.end",
        partial_rules.contains,
        r"_0 = Le\(move ", "_0 = Lt(move ",
    ),
    (
        "piece_left",
        "celox-sir-opt/src/optimizer/passes/memory/pass_partial_forward.rs",
        "self.start < cut", "self.start <= cut",
        partial_rules.left,
        r" = Lt\(move ", " = Le(move ",
    ),
    (
        "piece_right",
        "celox-sir-opt/src/optimizer/passes/memory/pass_partial_forward.rs",
        "self.end <= cut", "self.end < cut",
        partial_rules.right,
        r" = Le\(move ", " = Lt(move ",
    ),
    (
        "piece_whole",
        "celox-sir-opt/src/optimizer/passes/memory/pass_partial_forward.rs",
        "register_map[&p.src].width() == width", "register_map[&p.src].width() != width",
        "synthesize_load",
        r" = Eq\(move (_\d+), copy (_\d+)\)", r" = Ne(move \1, copy \2)",
    ),
    (
        "working_overlap",
        "celox-sir-opt/src/optimizer/passes/analysis/dead_working_stores.rs",
        "self.offset < other.end()",
        "self.offset <= other.end()",
        working_rules.overlaps,
        r"(\b_[1-9]\d* = )Lt\(move (_\d+), move (_\d+)\);",
        r"\1Le(move \2, move \3);",
    ),
    (
        "working_covers",
        "celox-sir-opt/src/optimizer/passes/analysis/dead_working_stores.rs",
        "other.end() <= self.end()",
        "other.end() < self.end()",
        working_rules.covers,
        r"_0 = Le\(move ",
        "_0 = Lt(move ",
    ),
    (
        "working_keep",
        "celox-sir-opt/src/optimizer/passes/analysis/dead_working_stores.rs",
        "keep[index] = false;",
        "keep[index] = true;",
        "eliminate_stores",
        r"(\(\*_\d+\) = const )false;(\s*_\d+ = const true;)",
        r"\1true;\2",
    ),
    (
        "compress_key",
        "celox-backend-x86/src/backend/native/mir_opt.rs",
        "if reg != root {",
        "if reg == root {",
        "collapse_copy_chains",
        "PartialEq>::ne",
        "PartialEq>::eq",
    ),
    (
        "copy_bound",
        "celox-backend-x86/src/backend/native/mir_opt.rs",
        "bound <= u32::MAX as u64",
        "bound >= u32::MAX as u64",
        "mir_opt::copy_propagate::{closure#1}",
        r"Le\(copy _2",
        "Ge(copy _2",
    ),
    (
        "copy_zero",
        "celox-backend-arm64/src/mir_opt.rs",
        "zero & !u64::from(u32::MAX) == !u64::from(u32::MAX)",
        "zero & !u64::from(u32::MAX) != !u64::from(u32::MAX)",
        "known_u32_values::{closure#0}",
        r"Eq\(move ",
        "Ne(move ",
    ),
    (
        "concat_source",
        "celox-sir-opt/src/optimizer/passes/memory/block_opt.rs",
        "Slice(narrowed, source, 0, width)",
        "Slice(narrowed, source, 1, width)",
        "store_concat_source",
        r"(::Slice\(copy _\d+, copy _1, const )0_usize",
        r"\g<1>1_usize",
    ),
    (
        "alias_eq",
        "celox-sir-opt/src/optimizer/passes/memory/block_opt.rs",
        "a.saturating_sub(b) < width_b",
        "a.saturating_sub(b) <= width_b",
        "ranges_alias",
        r"Lt\(move (_\d+), copy _4\)",
        r"Le(move \1, copy _4)",
    ),
    (
        "coalescible_eq",
        "celox-sir-opt/src/optimizer/passes/memory/block_opt.rs",
        "width != 0 && triggers.is_empty()",
        "width == 0 && triggers.is_empty()",
        "coalescible_store",
        "Ne\\(copy _1, const 0_usize\\)",
        "Eq(copy _1, const 0_usize)",
    ),
    (
        "barrier_eq",
        "celox-sir-opt/src/optimizer/passes/memory/block_opt.rs",
        "inst.is_observable() || inst.may_fail()",
        "inst.is_observable() || !inst.may_fail()",
        "block_opt::is_memory_barrier",
        *FAILURE_EDGE,
    ),
    (
        "seal_eq",
        "celox-sir-opt/src/optimizer/passes/memory/pass_coalesce_stores.rs",
        "inst.is_host_interaction() || inst.may_fail()",
        "inst.is_host_interaction() || !inst.may_fail()",
        "coalesce_block",
        *FAILURE_EDGE,
    ),
    (
        "fuse_uses",
        "celox-backend-arm64/src/mir_opt.rs",
        "if uses.get(&cond).copied() != Some(1)",
        "if uses.get(&cond).copied() != Some(2)",
        "fuse_compare_selects::promoted[0]",
        r"Some\(const 1_usize\)",
        r"Some(const 2_usize)",
    ),
    (
        "fuse_values",
        "celox-backend-arm64/src/mir_opt.rs",
        "Some(MInst::CmpImmSelect {\n                    dst,\n                    lhs,\n"
        "                    imm,\n                    kind,\n                    true_val,",
        "Some(MInst::CmpImmSelect {\n                    dst,\n                    lhs,\n"
        "                    imm,\n                    kind,\n                    true_val: false_val,",
        "fuse_compare_selects",
        r"(MInst::CmpImmSelect \{ [^\n]*?true_val: copy )_\d+(, false_val: copy )(_\d+)",
        r"\g<1>\3\2\3",
    ),
    (
        "can_redirect",
        "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "!undefined.contains_addr(*addr)",
        "undefined.contains_addr(*addr)",
        "eliminate_working_round_trip_impl::{closure#8}",
        r"_0 = Not\(move (_\d+)\);",
        r"_0 = move \1;",
    ),
    (
        "copy_removed",
        "celox-sir-opt/src/optimizer/passes/memory/pass_eliminate_working_round_trip.rs",
        "return false;\n                        } // remove apply",
        "return true;\n                        } // remove apply",
        "eliminate_working_round_trip_impl::{closure#9}",
        r"((?:_0 = const false;[\s\S]*?)_0 = const )false;",
        r"\g<1>true;",
    ),
    (
        "segment_write",
        "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "bits[bit / 64] |= mask;",
        "bits[bit / 64] ^= mask;",
        "update_segments",
        "BitOr",
        "BitXor",
    ),
    (
        "segment_write",
        "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "bits[bit / 64] &= !mask;",
        "bits[bit / 64] |= !mask;",
        "update_segments",
        "BitAnd",
        "BitOr",
    ),
    (
        "segment_read",
        "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "!= 0 {\n                hazards.insert(address, start.max",
        "== 0 {\n                hazards.insert(address, start.max",
        lambda mir: segment_rules.method(mir, "record_observation"),
        r"Ne\(move (_\d+), const 0_u64\)",
        r"Eq(move \1, const 0_u64)",
    ),
    (
        "segment_read",
        "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "!= 0 {\n                    hazards.insert(address, endpoints[index]",
        "== 0 {\n                    hazards.insert(address, endpoints[index]",
        lambda mir: segment_rules.method(mir, "record_pending"),
        r"Ne\(move (_\d+), const 0_u64\)",
        r"Eq(move \1, const 0_u64)",
    ),
    (
        "segment_clip",
        "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "start >= segment_end",
        "start > segment_end",
        lambda mir: segment_rules.method(mir, "record_observation"),
        r"Ge\(copy _5,",
        r"Gt(copy _5,",
    ),
    (
        "phi_control",
        "celox-sir-opt/src/optimizer/passes/control_flow/pass_phi_outcome_compression.rs",
        ".all(|site| matches!(site, UseSite::BranchCondition { .. }))",
        ".any(|site| matches!(site, UseSite::BranchCondition { .. }))",
        "find_compressions",
        r"(UseSite> as Iterator>::)all::",
        r"\1any::",
    ),
    (
        "phi_width",
        "celox-sir-opt/src/optimizer/passes/control_flow/pass_phi_outcome_compression.rs",
        "selector_width.max(1)",
        "selector_width.max(2)",
        "apply_compression",
        r"(<usize as Ord>::max\(copy _\d+, const )1_usize",
        r"\g<1>2_usize",
    ),
    (
        "phi_sense",
        "celox-sir-opt/src/optimizer/passes/control_flow/pass_phi_outcome_compression.rs",
        "(false_edge, BinaryOp::Ne)",
        "(false_edge, BinaryOp::Eq)",
        "apply_compression",
        r"BinaryOp::Ne;",
        r"BinaryOp::Eq;",
    ),
    (
        "phi_member",
        "celox-sir-opt/src/optimizer/passes/control_flow/pass_phi_outcome_compression.rs",
        "BinaryOp::Eq,\n                        constant,",
        "BinaryOp::Ne,\n                        constant,",
        "apply_compression",
        r"BinaryOp::Eq;(\s+_\d+ = celox_sir::SIRInstruction)",
        r"BinaryOp::Ne;\1",
    ),
    (
        "phi_combine",
        "celox-sir-opt/src/optimizer/passes/control_flow/pass_phi_outcome_compression.rs",
        "BinaryOp::Or,",
        "BinaryOp::And,",
        "apply_compression",
        r"BinaryOp::Or;",
        r"BinaryOp::And;",
    ),
    (
        "access_overlaps",
        "celox-sir/src/effects.rs",
        "offset.saturating_sub(start) < width",
        "offset.saturating_sub(start) <= width",
        overlap_predicate,
        r" = Lt\(move (_\d+), move (_\d+)\);\s*switchInt",
        r" = Le(move \1, move \2); switchInt",
    ),
    (
        "store_reads",
        "celox-sir/src/effects.rs",
        "let reads_old = if *width == 0",
        "let reads_old = if *width != 0",
        state_reads_name,
        r"Eq\(move (_\d+), const 0_usize\)",
        r"Ne(move \1, const 0_usize)",
    ),
    (
        "store_keep",
        "celox-sir-opt/src/optimizer/passes/memory/pass_dead_store_elimination.rs",
        "&& triggers.is_empty()",
        "&& !triggers.is_empty()",
        "eliminate_dead_stores::{closure#10}",
        r"(Vec::<celox_design::TriggerIdWithKind>::is_empty\(copy _\d+\)[^;]+;\s*}\s*bb\d+: \{\s*"
        r"switchInt\(move _\d+\) -> \[0: )(bb\d+)(, otherwise: )(bb\d+)",
        r"\g<1>\4\3\2",
    ),
    (
        "memory_targets",
        "celox-backend-x86/src/backend/native/mir_opt.rs",
        "if kind == CmpKind::Ne {\n                (true_bb, false_bb)",
        "if kind == CmpKind::Ne {\n                (false_bb, true_bb)",
        "fold_branch_predicates",
        r"(_\d+ = \(copy )(_\d+)(, copy )(_\d+)(\);\s+goto -> bb\d+;\s+}\s+bb\d+: \{\s+"
        r"_\d+ = \(copy \4, copy \2\);)",
        r"\g<1>\4\3\2\5",
    ),
    (
        "branch_uses",
        "celox-backend-x86/src/backend/native/mir_opt.rs",
        "&& use_counts[cond.0 as usize] == 1",
        "&& use_counts[cond.0 as usize] == 2",
        "fold_branch_predicates",
        r"(Eq\(move _\d+, const )1(_u8\);\s+switchInt\(move _\d+\) -> \[0: bb\d+, otherwise: "
        r"(bb\d+)\];\s+}\s+\3: \{\s+_\d+ = discriminant\(_2\);)",
        r"\g<1>2\2",
    ),
    (
        "exclusive_step",
        "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "prior_end = prior_end.max(end);",
        "prior_end = prior_end.min(end);",
        "exclusive_working_reads",
        "<usize as Ord>::max",
        "<usize as Ord>::min",
    ),
    (
        "publication_guard",
        "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "|| !triggers.is_empty()",
        "|| triggers.is_empty()",
        "plain_publication",
        r"(Vec::<celox_design::TriggerIdWithKind>::is_empty\(copy _\d+\)[^;]+;\s*}\s*bb\d+: \{\s*"
        r"switchInt\(move _\d+\) -> \[0: )(bb\d+)(, otherwise: )(bb\d+)",
        r"\g<1>\4\3\2",
    ),
    (
        "covers_nil",
        "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "remaining == 0\n}",
        "remaining != 0\n}",
        "covers_commit",
        r" = Eq\(move (_\d+), const 0_usize\)",
        r" = Ne(move \1, const 0_usize)",
    ),
    (
        "covers_step",
        "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "if offset != next || width == 0",
        "if offset != next || width != 0",
        "covers_commit",
        r" = Eq\(copy (_\d+), const 0_usize\)",
        r" = Ne(copy \1, const 0_usize)",
    ),
    (
        "covers_step",
        "celox-sir-opt/src/optimizer/passes/memory/commit_ops.rs",
        "if offset != next",
        "if offset == next",
        "covers_commit",
        r" = Ne\(copy ",
        " = Eq(copy ",
    ),
    (
        "select_eq",
        "celox-backend-x86/src/backend/native/mir_opt.rs",
        "dst: *dst,\n                    src: *true_val,",
        "dst: *dst,\n                    src: *dst,",
        "mir_opt::simplify_equal_value_selects",
        r"(_\d+ = copy \(\*)(_\d+)(\);\s+_\d+ = copy \(\*)_\d+(\);\s+_\d+ = native::mir::MInst::Mov )",
        r"\g<1>\2\3\2\4",
    ),
    (
        "armKeep_eq",
        "celox-backend-arm64/src/mir_opt.rs",
        ".is_some_and(|definition| used.contains(&definition))",
        ".is_none_or(|definition| used.contains(&definition))",
        "mir_opt::dead_code_eliminate::{closure#0}",
        "::is_some_and::",
        "::is_none_or::",
    ),
    (
        "x86Candidate_eq",
        "celox-backend-x86/src/backend/native/mir_opt/dead_code.rs",
        "if matches!(inst, MInst::BranchlessFlagPublish { .. })",
        "if !matches!(inst, MInst::BranchlessFlagPublish { .. })",
        "dead_code::removable_definition",
        r"(switchInt\(move _\d+\) -> \[0: )(bb\d+)(, otherwise: )(bb\d+)",
        r"\1\4\3\2",
    ),
    (
        "x86Keep_eq",
        "celox-backend-x86/src/backend/native/mir_opt/dead_code.rs",
        ".is_none_or(|dst| live[dst.0 as usize])",
        ".is_some_and(|dst| live[dst.0 as usize])",
        "eliminate::{closure#1}",
        "::is_none_or::",
        "::is_some_and::",
    ),
    (
        "mark_policy",
        "celox-backend-x86/src/backend/native/mir_opt/dead_code.rs",
        "std::mem::replace(&mut live[value.0 as usize], true)",
        "std::mem::replace(&mut live[value.0 as usize], false)",
        "eliminate::{closure#0}",
        "const true",
        "const false",
    ),
    (
        "phi_policy",
        "celox-backend-x86/src/backend/native/mir_opt.rs",
        "dead_code::eliminate(func, false);",
        "dead_code::eliminate(func, true);",
        "mir_opt::dead_code_eliminate_preserving_phis",
        "const false",
        "const true",
    ),
    (
        "sirKeep_eq",
        "celox-sir-opt/src/optimizer/passes/dataflow/pass_vectorize_concat.rs",
        "let Some(definition) = def_reg(inst) else {\n                return true;",
        "let Some(definition) = def_reg(inst) else {\n                return false;",
        "remove_dead_definitions::{closure#2}",
        "_0 = const true;",
        "_0 = const false;",
    ),
    (
        "arm64_eq",
        "celox-backend-arm64/src/mir_opt.rs",
        "Some(MInst::Mov32 { dst, src })",
        "Some(MInst::Mov { dst, src })",
        "canonicalize_identity_operations",
        r"mir::MInst::Mov32 ",
        "mir::MInst::Mov ",
    ),
    (
        "x86_eq",
        "celox-backend-x86/src/backend/native/mir_opt/algebraic.rs",
        "if *imm == u64::MAX {",
        "if *imm == 1 {",
        "algebraic::algebraic_simplify",
        r"Eq\(move (_\d+), const core::num::<impl u64>::MAX\)",
        r"Eq(move \1, const 1_u64)",
    ),
    (
        "extract_guard",
        "celox-sir-opt/src/optimizer/passes/dataflow/pass_bit_extract_peephole.rs",
        "ty.width() < w.min(result_width)",
        "ty.width() > w.min(result_width)",
        "optimize_bit_extracts::{closure#1}",
        "_0 = Lt",
        "_0 = Gt",
    ),
    (
        "parity_guard",
        "celox-sir-opt/src/optimizer/passes/dataflow/pass_xor_chain_folding.rs",
        "mask.count_ones() != bits.len() as u64",
        "mask.count_ones() == bits.len() as u64",
        "fold_xor_chains",
        r"(as u64 \(IntToInt\);\s+_\d+ = )Ne",
        r"\1Eq",
    ),
    (
        "mux_eq",
        SCCP,
        "if then_value == else_value {",
        "if then_value != else_value {",
        "apply_sccp_rewrites::{closure#3}",
        "PartialEq>::eq",
        "PartialEq>::ne",
    ),
]


def check(lean, out, source, negative=None):
    result = subprocess.run(
        [
            lean,
            "-DwarningAsError=true",
            "-R",
            source.parent,
            "-o",
            out / source.with_suffix(".olean").name,
            source,
        ],
        env={**os.environ, "LEAN_PATH": str(out)},
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        timeout=120,
        check=False,
    )
    if negative:
        check_negative(negative, result.returncode, result.stdout)
        return

    print(result.stdout, end="", flush=True)
    result.check_returncode()
    check_axioms(source, result.stdout)


def reports(output):
    return re.findall(
        r"^'([^'\n]+)' (?:does not depend on any axioms|depends on axioms: \[([^\]]*)\])$",
        output,
        re.MULTILINE,
    )


def check_negative(theorem, code, output):
    # Lean recovers from a failed tactic with sorryAx in the affected theorem.
    # A parse error, timeout or failure in a different proof is not evidence.
    failed = {name.split(".")[-1] for name, deps in reports(output) if "sorryAx" in deps.split(", ")}
    errors = re.findall(r"^.*?:\d+:\d+: error(?:\([^)]+\))?: (.*)$", output, re.MULTILINE)
    tactic = r"(unsolved goals|Tactic .rfl. failed|Tactic .decide. proved|omega could not prove the goal|`grind` failed)"
    if code != 1 or failed != {theorem} or not errors or any(not re.match(tactic, e) for e in errors):
        raise SystemExit(f"Expected a failed equality proof in {theorem}\n{output}")


def check_axioms(source, output):
    rows = reports(output)
    if sorted(name.split(".")[-1] for name, _ in rows) != sorted(MODULES[source.stem]):
        raise SystemExit(f"Missing or unexpected axiom report for {source}")
    for name, axioms in rows:
        dependencies = {a.strip() for a in axioms.split(",")} if axioms else set()
        if extra := dependencies - ALLOWED:
            raise SystemExit(f"{name} uses unapproved axioms {extra}")


def negative_source(generated, mutant):
    """Recheck every changed section and the declarations it depends on.

    The positive check elaborates the entire projection. Repeating that work
    for hundreds of single-site mutants dominates a CI run. The emitters
    delimit independent sections with top-level namespace declarations.
    A missed dependency fails the mutation test as a Lean elaboration error.
    """
    boundary = r"(?m)(?=^namespace Optimizer(?:\.|$))"
    original = re.split(boundary, generated)
    edited = re.split(boundary, mutant)
    if len(original) != len(edited) or original[0] != edited[0]:
        raise SystemExit("Mutation changed the projection structure")
    if generated == mutant:
        raise SystemExit("Mutation had no effect on the projected Lean rules")
    required = set()
    parts = []
    for before, after in reversed(list(zip(original[1:], edited[1:], strict=True))):
        if before == after:
            # Sections are self-contained namespaces. A reference can see
            # its own namespace and its parents, or a namespace mentioned
            # by a qualified name or an open. Common local names such as
            # "first" otherwise pull in dozens of unrelated sections.
            scope = after.split(None, 2)[1].rsplit(".", 1)[-1]
            if scope not in required:
                continue
            names = re.findall(r"^(?:def|theorem|abbrev|structure|inductive) (\w+)", after, re.MULTILINE)
            if required.isdisjoint(names):
                continue
        parts.append(after)
        required.update(re.findall(r"\w+", after))
    return original[0] + "".join(reversed(parts))


def mutants(out, mir, start=0, step=1):
    # Each worker edits its own Rust sources. Mutant numbers remain global
    # so the generated Lean modules and compiler outputs never collide.
    scratch = out / f"worker{start}"
    generated = (out / "Projected.lean").read_text()
    originals = OriginalRules(mir)
    support = {"celox-sir/src/lib.rs", "celox-backend-arm64/src/mir.rs", "celox-backend-x86/src/backend/native/mir.rs"}
    for file in support | {file for _, file, *_ in MUTATIONS}:
        path = scratch / "crates" / file
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text((ROOT / "crates" / file).read_text())

    for index in range(start, len(MUTATIONS), step):
        theorem, file, old, new, function, pattern, replacement = MUTATIONS[index]
        path = scratch / "crates" / file
        text = path.read_text()
        if text.count(old) != 1:
            raise SystemExit(f"Expected one mutation site in {file}")
        path.write_text(text.replace(old, new))
        # Make the equivalent edit in the compiler output, scoped to one
        # function. The two readers must agree even on the incorrect rule.
        crate = file.split("/")[0]
        if callable(function):
            function = function(mir[crate])
        original = body(mir[crate], function, const="::promoted[" in function)
        changed, count = re.subn(pattern, replacement, original)
        if count != 1:
            raise SystemExit(f"Expected one MIR mutation site in {function}, got {count}")
        mutant = project({**mir, crate: mir[crate].replace(original, changed)}, originals=originals)
        if mutant != from_source(scratch):
            raise SystemExit(f"Rust source and rustc MIR mutations disagree in {file}")
        source = out / f"Mutant{index}.lean"
        source.write_text(negative_source(generated, mutant))
        path.write_text(text)
        yield source, theorem, file


def check_shard(lean, out, mir, start, step):
    checked = 0
    for source, theorem, file in mutants(out, mir, start, step):
        check(lean, out, source, negative=theorem)
        print(f"{theorem} rejected mutation in {file}", flush=True)
        checked += 1
    return checked


def mutations(lean, out, mir, jobs):
    # Regenerating both projections for every edit is CPU-bound. Pass the
    # frozen compiler dumps once per worker, never once per mutation.
    if jobs == 1:
        checked = check_shard(lean, out, mir, 0, 1)
    else:
        with ProcessPoolExecutor(max_workers=jobs) as pool:
            tasks = [pool.submit(check_shard, lean, out, mir, i, jobs) for i in range(jobs)]
            checked = sum(task.result() for task in tasks)
    if checked != len(MUTATIONS):
        raise SystemExit(f"Checked {checked} of {len(MUTATIONS)} mutations")


def imports(text):
    return set(re.findall(r"^import (\w+)$", text, re.MULTILINE)) - {"Std"}


def proofs(lean, out, projected, jobs):
    """Compile independent modules in parallel. Each imports checked oleans."""
    sources = {m: projected if m == "Projected" else HERE / f"{m}.lean" for m in MODULES}
    order = TopologicalSorter()
    for name, source in sources.items():
        required = imports(source.read_text())
        if missing := required - sources.keys():
            raise SystemExit(f"Unregistered imports in {name}: {sorted(missing)}")
        order.add(name, *sorted(required))
    order.prepare()
    ready = deque()
    running = {}
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        while order.is_active():
            ready.extend(order.get_ready())
            while ready and len(running) < jobs:
                name = ready.popleft()
                running[pool.submit(check, lean, out, sources[name])] = name
            completed, _ = wait(running, return_when=FIRST_COMPLETED)
            for job in completed:
                job.result()
                order.done(running.pop(job))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lean", default="lean")
    parser.add_argument("--jobs", type=int, default=min(4, os.cpu_count() or 1),
                        help="maximum number of simultaneous Lean checks")
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    work = ROOT / "work"
    work.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=work) as directory:
        out = Path(directory)
        projected = out / "Projected.lean"
        mir = compile_mir(ROOT, out)
        generated = project(mir)
        projected.write_text(generated)
        if generated != from_source(ROOT):
            raise SystemExit("Rust source and rustc MIR projections disagree")
        proofs(args.lean, out, projected, args.jobs)
        mutations(args.lean, out, mir, args.jobs)


if __name__ == "__main__":
    main()
