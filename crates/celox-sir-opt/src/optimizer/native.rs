//! Post-merge optimization used by the native backend.

use super::passes::control_flow::{pass_effect_case_dispatch, pass_guarded_region_sinking};
use super::passes::dataflow::{
    pass_circular_priority, pass_concat_folding, pass_pack_concat_phi, pass_vectorize_concat,
};
use super::*;
use std::sync::Arc;

pub fn optimize_merged_chain(
    eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    element_widths: Arc<crate::HashMap<RegionedAbsoluteAddr, usize>>,
    packed_range_is_contiguous: impl Fn(RegionedAbsoluteAddr, usize, usize) -> bool,
    four_state: bool,
    recover_merged_effect_regions: bool,
    diagnostics: &crate::SirDiagnostics,
    is_cancelled: impl Fn() -> bool,
) -> Result<(), crate::OptimizationError> {
    optimize_merged_chain_with_known_two_state(
        eu,
        element_widths,
        packed_range_is_contiguous,
        four_state,
        None,
        recover_merged_effect_regions,
        diagnostics,
        is_cancelled,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn optimize_merged_chain_with_known_two_state(
    eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    element_widths: Arc<crate::HashMap<RegionedAbsoluteAddr, usize>>,
    packed_range_is_contiguous: impl Fn(RegionedAbsoluteAddr, usize, usize) -> bool,
    four_state: bool,
    known_two_state_objects: Option<Arc<crate::HashSet<AbsoluteAddr>>>,
    recover_merged_effect_regions: bool,
    diagnostics: &crate::SirDiagnostics,
    is_cancelled: impl Fn() -> bool,
) -> Result<(), crate::OptimizationError> {
    let pass_opts = PassOptions {
        four_state,
        known_two_state_objects,
        ..PassOptions::default()
    };
    let verify = |eu: &ExecutionUnit<RegionedAbsoluteAddr>, stage| {
        if cfg!(debug_assertions) || diagnostics.verify_boundaries {
            eu.verify_result()
                .map_err(|error| crate::OptimizationError::verification(stage, error))
        } else {
            Ok(())
        }
    };
    // Observed between pass groups so a cancelled pipeline unwinds at the
    // next boundary instead of running the remaining fused-optimization
    // stages. Callers without cancellation pass `|| false`, which folds to
    // nothing after inlining.
    let checkpoint = |stage: &'static str| -> Result<(), crate::OptimizationError> {
        if is_cancelled() {
            Err(crate::OptimizationError::cancelled(stage))
        } else {
            Ok(())
        }
    };
    let timing = diagnostics.pass_timing;
    let mut stage_start = crate::timing::now();
    let mut report_stage = |stage: &'static str| {
        if timing {
            tracing::debug!("[merged-chain-timing] {stage}: {:?}", stage_start.elapsed());
            stage_start = crate::timing::now();
        }
    };
    crate::ir::inline_single_predecessor_jumps(eu).map_err(|error| {
        crate::OptimizationError::verification("during native jump inlining", error)
    })?;
    verify(eu, "after native jump inlining")?;
    report_stage("jump inlining");
    OptimizeBlocksPass {
        skip_final_schedule: false,
        element_widths: Arc::clone(&element_widths),
    }
    .run(eu, &pass_opts);
    verify(eu, "after native block optimization")?;
    report_stage("block optimization");
    // The native function is assembled after the ordinary per-EU pipeline.
    // Merging exposes constants and control-flow facts across the old EU
    // boundaries, and OptimizeBlocks can expose more of them while rewriting
    // the merged blocks.  Run full SCCP here before preserving packed sinks:
    // otherwise constant branches and their entire dead scalar arms survive
    // into lane planning and native lowering.
    ControlFlowSimplifyPass.run(eu, &pass_opts);
    verify(eu, "after native merged-chain CFG simplification")?;
    report_stage("CFG simplification");
    // The native-only recoveries below do not handle calls yet.
    if super::pipeline::pass_manager::makes_calls(eu) {
        return Ok(());
    }
    checkpoint("during native merged-chain optimization")?;
    if recover_merged_effect_regions {
        pass_guarded_region_sinking::recover_merged_effect_regions(eu, four_state);
        pass_guarded_region_sinking::eliminate_dead_control_regions(eu);
        ControlFlowSimplifyPass.run(eu, &pass_opts);
        pass_vectorize_concat::remove_dead_definitions(eu);
        verify(eu, "after native merged effect-region recovery")?;
    }
    report_stage("effect-region recovery");
    checkpoint("during native merged-chain optimization")?;
    {
        let collapsed = pass_vectorize_concat::collapse_packed_conditional_store_chains_with(
            eu,
            packed_range_is_contiguous,
            &pass_opts,
        );
        if collapsed != 0 {
            // The recovered packed predicate is a real sink for the complete
            // scalar lane graph. Run the ordinary recursive packer now, while
            // that graph is still available, rather than lowering the new
            // Concat back into scalar shifts in ISel.
            VectorizeConcatPass::default().run(eu, &pass_opts);
            GvnPass.run(eu, &pass_opts);
            verify(eu, "after native packed conditional-store recovery")?;
        }
        if pass_vectorize_concat::expose_packed_bit_store_sinks(eu) {
            VectorizeConcatPass::default().run(eu, &pass_opts);
            GvnPass.run(eu, &pass_opts);
            verify(eu, "after native packed bit-store vectorization")?;
        }
    }
    checkpoint("during native merged-chain optimization")?;
    let recovered_bit_maps = if four_state {
        0
    } else {
        pass_circular_priority::recover_native_fixed_bit_map_loops(eu)
    };
    if recovered_bit_maps != 0 {
        GvnPass.run(eu, &PassOptions::default());
        OptimizeBlocksPass {
            skip_final_schedule: false,
            element_widths,
        }
        .run(eu, &PassOptions::default());
        VectorizeConcatPass::default().run(eu, &PassOptions::default());
        GvnPass.run(eu, &PassOptions::default());
        verify(eu, "after native fixed bit-map recovery")?;
    }
    report_stage("packed stores and bit maps");
    checkpoint("during native merged-chain optimization")?;
    if !four_state
        && diagnostics.effect_case_dispatch
        && let Some(result) = pass_effect_case_dispatch::run(eu)
    {
        let dead_control_start = crate::timing::now();
        pass_guarded_region_sinking::eliminate_dead_control_regions(eu);
        let dead_control_ns = dead_control_start.elapsed().as_nanos();
        let cfg_cleanup_start = crate::timing::now();
        ControlFlowSimplifyPass.run(eu, &pass_opts);
        let cfg_cleanup_ns = cfg_cleanup_start.elapsed().as_nanos();
        tracing::debug!(
            "[effect-case-dispatch] origin=b{} selector=r{} cases={} sinks={} \
             path_local_exits={} estimated_saving={} planning_ms={:.3} rewrite_ms={:.3} \
             dead_control_ms={:.3} cfg_cleanup_ms={:.3}",
            result.origin.0,
            result.selector.0,
            result.explicit_cases,
            result.sinks,
            result.path_local_exits,
            result.estimated_saving,
            result.planning_ns as f64 / 1_000_000.0,
            result.rewrite_ns as f64 / 1_000_000.0,
            dead_control_ns as f64 / 1_000_000.0,
            cfg_cleanup_ns as f64 / 1_000_000.0,
        );
        verify(eu, "after native effect-case dispatch")?;
    }
    if pass_pack_concat_phi::pack_concat_phis(eu, four_state) != 0 {
        GvnPass.run(eu, &pass_opts);
        verify(eu, "after native packed phi forwarding")?;
    }
    checkpoint("during native merged-chain optimization")?;
    // Fusion and the native-only packed/control rewrites above can create
    // new branch-local pure suffixes after the ordinary per-EU placement
    // pass has already run.  Recompute placement on this final CFG so a
    // value used only by one selected arm is not evaluated in the branch
    // head and kept live across the edge.
    pass_guarded_region_sinking::sink_pure_values_with_predicate_repair(eu);
    verify(eu, "after native final pure-value placement")?;
    super::passes::analysis::dead_working_stores::eliminate_overwritten_working_stores(eu);
    // The schedule and packed-store decisions are final. Removing a pack
    // here cannot change which settle regions execute on an input change.
    pass_concat_folding::fold_private_concat_consumers(eu, four_state);
    pass_vectorize_concat::remove_dead_definitions(eu);
    verify(eu, "after native merged-chain DCE")?;
    report_stage("final placement and DCE");
    Ok(())
}

/// Run the fast two-state SIR optimization passes that Tier 1 had to skip in
/// four-state mode, right after Tier 2 speculative specialization exposes
/// `known_two_state_objects` (`K`).
#[allow(clippy::too_many_arguments)]
pub fn optimize_speculative_two_state_unit(
    eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    unpacked_element_widths: Arc<crate::HashMap<AbsoluteAddr, usize>>,
    four_state: bool,
    known_two_state_objects: Option<Arc<crate::HashSet<AbsoluteAddr>>>,
    run_branchify: bool,
    diagnostics: &crate::SirDiagnostics,
    is_cancelled: impl Fn() -> bool,
) -> Result<(), crate::OptimizationError> {
    let verify = |eu: &ExecutionUnit<RegionedAbsoluteAddr>, stage| {
        if cfg!(debug_assertions) || diagnostics.verify_boundaries {
            eu.verify_result()
                .map_err(|error| crate::OptimizationError::verification(stage, error))
        } else {
            Ok(())
        }
    };
    let checkpoint = |stage: &'static str| -> Result<(), crate::OptimizationError> {
        if is_cancelled() {
            Err(crate::OptimizationError::cancelled(stage))
        } else {
            Ok(())
        }
    };
    let pass_opts = PassOptions {
        four_state,
        known_two_state_objects,
        ..PassOptions::default()
    };

    StoreLoadForwardingPass.run(eu, &pass_opts);
    verify(eu, "after spec2s store-load forwarding")?;
    checkpoint("during spec2s SIR optimization")?;

    BitExtractPeepholePass.run(eu, &pass_opts);
    verify(eu, "after spec2s bit-extract peephole")?;
    checkpoint("during spec2s SIR optimization")?;

    VectorizeConcatPass::new(unpacked_element_widths).run(eu, &pass_opts);
    verify(eu, "after spec2s vectorize concat")?;
    checkpoint("during spec2s SIR optimization")?;

    XorChainFoldingPass.run(eu, &pass_opts);
    GvnPass.run(eu, &pass_opts);
    verify(eu, "after spec2s GVN")?;
    checkpoint("during spec2s SIR optimization")?;

    if run_branchify && !super::pipeline::pass_manager::makes_calls(eu) {
        super::passes::control_flow::pass_branchify_mux::run_local_branchify_mux(eu, &pass_opts);
        verify(eu, "after spec2s branchify mux")?;
        checkpoint("during spec2s SIR optimization")?;
    }

    ControlFlowSimplifyPass.run(eu, &pass_opts);
    pass_vectorize_concat::remove_dead_definitions(eu);
    verify(eu, "after spec2s CFG simplify")?;
    Ok(())
}
