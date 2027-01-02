//! Verified SSA register allocator based on Braun & Hack's extended MIN.
//!
//! The pipeline schedules pure DAG regions, plans explicit per-value homes and
//! phi-edge transfers, reconstructs strict SSA, materializes late full-live
//! Perm boundaries, and colors chordal SSA live ranges without an explicit
//! interference graph.

mod analysis;
pub mod assignment;
mod baseline;
mod cfg;
mod color;
mod constraints;
mod cost;
mod facts;
mod home_verify;
mod interval_union;
mod legalize;
mod live_count;
mod live_interval;
mod materialized_state_home;
mod next_use;
mod pressure;
mod reconstruct;
mod reload;
mod schedule;
mod spill_plan;
#[cfg(test)]
mod spilling;
mod ssa;
mod ssa_state_home;
mod stack_color;
#[cfg(test)]
mod test_programs;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod unified;
mod verify;

use std::fmt;

use super::mir::{BaseReg, BlockId, MFunction, MInst, VReg};
pub use assignment::AssignmentMap;

/// Maximum number of available general-purpose registers for allocation.
/// x86-64: 16 GPRs - architectural stack pointer = 15. RBP is excluded at
/// runtime whenever the state base strategy reserves RBP.
pub const NUM_REGS: usize = 15;

/// Result of register allocation: assignment map + spill frame size.
#[derive(Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RegallocResult {
    pub assignment: AssignmentMap,
    /// Bytes of stack frame needed for spill slots.
    pub spill_frame_size: u32,
}

#[derive(Default)]
pub(crate) struct RegallocTrace {
    pub mir_after_late_memory_folds: String,
    pub mir_after_scheduling: String,
}

/// Allocation algorithm requested by native code generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RegallocStrategy {
    /// Verified SSA split/color allocator for the optimizing image.
    Optimizing,
    /// Linear allocator for the baseline image. A release build which hits a
    /// structured baseline failure falls back to the optimizing allocator,
    /// giving each spill a unique slot while the frame stays within
    /// `spill_budget` bytes.
    Baseline { spill_budget: usize },
}

/// Structured failure from a verified register-allocation phase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegallocError {
    pub phase: &'static str,
    pub rule: &'static str,
    pub block: Option<BlockId>,
    pub instruction: Option<usize>,
    pub values: Vec<VReg>,
    pub message: String,
}

impl RegallocError {
    fn new(
        phase: &'static str,
        rule: &'static str,
        block: Option<BlockId>,
        instruction: Option<usize>,
        values: Vec<VReg>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            phase,
            rule,
            block,
            instruction,
            values,
            message: message.into(),
        }
    }

    fn mir(phase: &'static str, error: super::mir_verify::MirVerifyError) -> Self {
        Self::new(
            phase,
            error.invariant,
            error.block,
            error.instruction,
            Vec::new(),
            error.message,
        )
    }
}

/// Phase marker carried by cancellation errors so the emission boundary can
/// recognize them without string parsing.
const CANCELLED_PHASE: &str = "compilation cancelled";

/// The error produced when the allocation pipeline observes cancellation.
pub(crate) fn cancellation_error() -> RegallocError {
    RegallocError::new(
        CANCELLED_PHASE,
        "CANCELLED",
        None,
        None,
        Vec::new(),
        "cancellation was requested",
    )
}

/// Whether this error reports cancellation rather than an allocation bug.
pub(crate) fn is_cancellation(error: &RegallocError) -> bool {
    error.phase == CANCELLED_PHASE
}

impl fmt::Display for RegallocError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "register allocation {} [{}]", self.phase, self.rule)?;
        if let Some(block) = self.block {
            write!(f, " at {block}")?;
        }
        if let Some(instruction) = self.instruction {
            write!(f, "/i{instruction}")?;
        }
        if !self.values.is_empty() {
            write!(f, " values={:?}", self.values)?;
        }
        write!(f, ": {}", self.message)
    }
}

impl std::error::Error for RegallocError {}

pub(crate) fn verify_assignment(
    func: &MFunction,
    assignment: &assignment::AssignmentMap,
) -> Result<(), RegallocError> {
    let analysis = analysis::analyze_for_assignment(func, assignment);
    verify::verify(func, &analysis, assignment).map_err(|error| {
        RegallocError::new(
            "completed-assignment verification",
            "ASSIGNMENT.INVALID",
            Some(error.block),
            error.instruction,
            Vec::new(),
            error.message,
        )
    })?;
    if assignment.x86_vector_count() != func.x86_vec_count() as usize {
        return Err(RegallocError::new(
            "completed-assignment verification",
            "ASSIGNMENT.X86_VECTOR_COMPLETE",
            None,
            None,
            Vec::new(),
            format!(
                "{} x86 vector values exist but {} have assignments",
                func.x86_vec_count(),
                assignment.x86_vector_count()
            ),
        ));
    }
    for block in &func.blocks {
        for (instruction, inst) in block.insts.iter().enumerate() {
            for value in inst
                .x86_vec_def()
                .into_iter()
                .chain(inst.x86_vec_uses().into_iter().flatten())
            {
                if assignment.x86_vector(value).is_none() {
                    return Err(RegallocError::new(
                        "completed-assignment verification",
                        "ASSIGNMENT.X86_VECTOR_MISSING",
                        Some(block.id),
                        Some(instruction),
                        Vec::new(),
                        format!("{value} has no XMM assignment"),
                    ));
                }
            }
        }
    }
    Ok(())
}

fn constraint_error(phase: &'static str, error: constraints::ConstraintError) -> RegallocError {
    RegallocError::new(
        phase,
        error.rule,
        error.block,
        error.instruction,
        error.values,
        error.message,
    )
}

fn cfg_error(phase: &'static str, error: cfg::CfgError) -> RegallocError {
    RegallocError::new(
        phase,
        error.rule,
        error.block,
        None,
        Vec::new(),
        error.message,
    )
}

fn next_use_error(phase: &'static str, error: next_use::NextUseError) -> RegallocError {
    RegallocError::new(
        phase,
        error.rule,
        error.block,
        error.instruction,
        error.values,
        error.message,
    )
}

fn reload_recipe_error(phase: &'static str, error: reload::ReloadRecipeError) -> RegallocError {
    RegallocError::new(
        phase,
        error.rule,
        error.block,
        error.instruction,
        error.value.into_iter().collect(),
        error.message,
    )
}

/// Run the full register allocation pipeline on an MFunction.
/// Returns the assignment map and required spill frame size.
pub fn run_regalloc(func: &mut MFunction) -> Result<RegallocResult, RegallocError> {
    run_regalloc_with_label(func, "unknown")
}

/// Run register allocation and optionally log per-block allocation deltas.
pub fn run_regalloc_with_label(
    func: &mut MFunction,
    label: &str,
) -> Result<RegallocResult, RegallocError> {
    run_regalloc_with_label_and_trace(func, label, None)
}

pub(crate) fn run_regalloc_with_label_and_trace(
    func: &mut MFunction,
    label: &str,
    trace: Option<&mut RegallocTrace>,
) -> Result<RegallocResult, RegallocError> {
    let diagnostics = crate::NativeDiagnostics {
        verify_regalloc: true,
        ..crate::NativeDiagnostics::default()
    };
    run_regalloc_with_label_and_trace_and_diagnostics(
        func,
        label,
        trace,
        &diagnostics,
        true,
        || false,
    )
}

pub(crate) fn run_regalloc_with_label_and_trace_and_diagnostics(
    func: &mut MFunction,
    label: &str,
    trace: Option<&mut RegallocTrace>,
    diagnostics: &crate::NativeDiagnostics,
    native_tick_loop: bool,
    is_cancelled: impl Fn() -> bool,
) -> Result<RegallocResult, RegallocError> {
    // Build the complete result privately. A structured error cannot expose
    // CFG/scheduling/SSA mutations from a failed phase to the caller.
    let mut working = func.clone();
    let allocation = run_regalloc_in_place(
        &mut working,
        label,
        trace,
        diagnostics,
        native_tick_loop,
        RegallocStrategy::Optimizing,
        #[cfg(any(target_arch = "x86_64", feature = "cross-codegen"))]
        None,
        is_cancelled,
    )?;
    *func = working;
    Ok(allocation)
}

/// Allocate the code-generation-owned MIR directly.
///
/// The public allocator keeps its transactional error contract by operating
/// on a clone. Native emission owns and discards this MIR on error, so cloning
/// a multi-million-instruction function only to provide the same rollback is
/// redundant.
#[cfg(test)]
pub(crate) fn run_regalloc_for_codegen(
    func: &mut MFunction,
    label: &str,
    trace: Option<&mut RegallocTrace>,
    diagnostics: &crate::NativeDiagnostics,
    native_tick_loop: bool,
    strategy: RegallocStrategy,
    is_cancelled: impl Fn() -> bool,
) -> Result<RegallocResult, RegallocError> {
    run_regalloc_in_place(
        func,
        label,
        trace,
        diagnostics,
        native_tick_loop,
        strategy,
        #[cfg(any(target_arch = "x86_64", feature = "cross-codegen"))]
        None,
        is_cancelled,
    )
}

/// Allocate the code-generation-owned MIR with an optional offline AOT PGO
/// profile guiding spill/join cost weighting.
#[cfg(any(target_arch = "x86_64", feature = "cross-codegen"))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_regalloc_for_codegen_with_pgo(
    func: &mut MFunction,
    label: &str,
    trace: Option<&mut RegallocTrace>,
    diagnostics: &crate::NativeDiagnostics,
    native_tick_loop: bool,
    strategy: RegallocStrategy,
    aot_pgo_profile: Option<&super::pgo::PgoFunctionProfile>,
    is_cancelled: impl Fn() -> bool,
) -> Result<RegallocResult, RegallocError> {
    run_regalloc_in_place(
        func,
        label,
        trace,
        diagnostics,
        native_tick_loop,
        strategy,
        aot_pgo_profile,
        is_cancelled,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_regalloc_in_place(
    func: &mut MFunction,
    label: &str,
    mut trace: Option<&mut RegallocTrace>,
    diagnostics: &crate::NativeDiagnostics,
    native_tick_loop: bool,
    strategy: RegallocStrategy,
    #[cfg(any(target_arch = "x86_64", feature = "cross-codegen"))] aot_pgo_profile: Option<
        &super::pgo::PgoFunctionProfile,
    >,
    is_cancelled: impl Fn() -> bool,
) -> Result<RegallocResult, RegallocError> {
    // Shared borrow so the checkpoint closure and downstream callees observe
    // the same predicate without moving it.
    let is_cancelled = &is_cancelled;
    let timing = diagnostics.regalloc_timing || diagnostics.phase_timing;
    let verify = cfg!(debug_assertions) || diagnostics.verify_regalloc;
    // Observed between allocation stages so a cancelled compile unwinds at
    // the next boundary instead of finishing the remaining phases. Callers
    // without cancellation pass `|| false`, which folds away after inlining.
    let checkpoint = || -> Result<(), RegallocError> {
        if is_cancelled() {
            Err(cancellation_error())
        } else {
            Ok(())
        }
    };
    // Allocation must never depend on callers having run the optional MIR
    // optimization pipeline. Select flag-consuming register branches at the
    // allocation boundary so their unmaterialized boolean result cannot
    // acquire a live range.
    super::mir_opt::fold_register_branch_predicates(func);
    if verify {
        func.verify_result()
            .map_err(|error| RegallocError::mir("input MIR verification", error))?;
    }
    super::mir_opt::merge_guarded_updates(func);
    // Edge splitting can nearly double the block count. Classify the original
    // MIR so medium-size functions do not pay for global allocator trimming.
    let release_unused_pages =
        cfg!(all(target_os = "linux", target_env = "gnu")) && func.blocks.len() >= 60_000;
    let cfg_start = timing.then(crate::timing::now);
    let normalized_cfg =
        cfg::normalize(func).map_err(|error| cfg_error("CFG normalization", error))?;
    if verify {
        normalized_cfg
            .verify(func)
            .map_err(|error| cfg_error("CFG normalization verification", error))?;
        func.verify_result()
            .map_err(|error| RegallocError::mir("CFG normalization verification", error))?;
    }
    if let Some(start) = cfg_start {
        tracing::debug!(
            "[regalloc-timing] label={label} cfg_normalize blocks={} elapsed={:?}",
            func.blocks.len(),
            start.elapsed()
        );
    }
    checkpoint()?;
    let total_start = timing.then(crate::timing::now);
    let stats_start = timing.then(crate::timing::now);
    let before_stats = diagnostics
        .regalloc_stats
        .then(|| collect_regalloc_block_stats(func));
    if let Some(start) = stats_start {
        tracing::debug!(
            "[regalloc-timing] label={label} collect_before_stats elapsed={:?}",
            start.elapsed()
        );
    }

    let late_memory_fold_start = timing.then(crate::timing::now);
    // These folds run before pressure scheduling. They only remove local
    // instructions and never replace a load with a new cross-block VReg.
    super::mir_opt::eliminate_redundant_local_stores(func);
    let folded_direct_immediate_stores = super::mir_opt::fold_direct_immediate_stores(func);
    let folded_memory_branches = super::mir_opt::fold_memory_branch_predicates(func);
    if verify {
        func.verify_result()
            .map_err(|error| RegallocError::mir("late memory-fold verification", error))?;
    }
    if let Some(trace) = trace.as_deref_mut() {
        trace.mir_after_late_memory_folds = func.to_string();
    }
    if let Some(start) = late_memory_fold_start {
        tracing::debug!(
            "[regalloc-timing] label={label} late_memory_fold folded_direct_immediate_stores={folded_direct_immediate_stores} folded_memory_branches={folded_memory_branches} elapsed={:?}",
            start.elapsed()
        );
    }
    checkpoint()?;
    let alloc_start = timing.then(crate::timing::now);
    let mut implementation = "ssa-split-color";
    let baseline = match strategy {
        RegallocStrategy::Optimizing => None,
        RegallocStrategy::Baseline { .. } => {
            match allocate_baseline(func, &normalized_cfg, label, timing, verify, is_cancelled) {
                Ok(allocation) => {
                    implementation = "baseline-local";
                    if let Some(trace) = trace.as_deref_mut() {
                        trace.mir_after_scheduling = func.to_string();
                    }
                    Some(allocation)
                }
                // Tests and debug builds must not hide allocator bugs.
                Err(error) if verify || is_cancellation(&error) => return Err(error),
                Err(error) => {
                    tracing::warn!(
                        "baseline register allocation of {label} failed, using the optimizing allocator: {error}"
                    );
                    None
                }
            }
        }
    };
    #[cfg(any(target_arch = "x86_64", feature = "cross-codegen"))]
    let pgo_block_counts = aot_pgo_profile
        .filter(|profile| profile.entry_count() > 0)
        .and_then(|profile| profile.map_block_counts_for_cfg(func));
    #[cfg(not(any(target_arch = "x86_64", feature = "cross-codegen")))]
    let pgo_block_counts: Option<Vec<u64>> = None;
    let (mut assignment, mut spill_frame_size) = match baseline {
        Some(allocation) => allocation,
        None => allocate_optimizing(
            func,
            &normalized_cfg,
            label,
            trace,
            timing,
            verify,
            match strategy {
                RegallocStrategy::Optimizing => None,
                RegallocStrategy::Baseline { spill_budget } => Some(spill_budget),
            },
            release_unused_pages,
            pgo_block_counts.as_deref(),
            is_cancelled,
        )?,
    };
    let tick_loop = label == "eval_comb_apply_ff" && native_tick_loop;
    let vector_allocation = super::x86_slp::allocate(func, spill_frame_size, tick_loop);
    for (value, location) in vector_allocation.assignments {
        assignment.set_x86_vector(value, location);
    }
    if vector_allocation.spill_bytes != 0 {
        spill_frame_size = spill_frame_size
            .checked_add(15)
            .map(|size| size & !15)
            .and_then(|base| base.checked_add(vector_allocation.spill_bytes))
            .ok_or_else(|| {
                RegallocError::new(
                    "x86 vector coloring",
                    "ASSIGNMENT.X86_VECTOR_SPILL_FRAME",
                    None,
                    None,
                    Vec::new(),
                    "x86 vector spill frame size overflow",
                )
            })?;
    }
    if timing && vector_allocation.spilled_values != 0 {
        tracing::debug!(
            "[regalloc-timing] label={label} x86_vector_spills={} spill_bytes={}",
            vector_allocation.spilled_values,
            vector_allocation.spill_bytes
        );
    }
    if let Some(start) = alloc_start {
        tracing::debug!(
            "[regalloc-timing] label={label} implementation={implementation} blocks={} insts={} vregs={} spill_frame={} elapsed={:?}",
            func.blocks.len(),
            func.blocks
                .iter()
                .map(|block| block.insts.len())
                .sum::<usize>(),
            func.vregs.count(),
            spill_frame_size,
            start.elapsed()
        );
    }

    let verify_start = timing.then(crate::timing::now);
    if verify {
        verify_assignment(func, &assignment)?;
    }
    if let Some(start) = verify_start {
        tracing::debug!(
            "[regalloc-timing] label={label} verify elapsed={:?}",
            start.elapsed()
        );
    }

    if let Some(before) = before_stats {
        let stats_start = timing.then(crate::timing::now);
        log_regalloc_stats(label, func, &before, spill_frame_size);
        if let Some(start) = stats_start {
            tracing::debug!(
                "[regalloc-timing] label={label} log_stats elapsed={:?}",
                start.elapsed()
            );
        }
    }
    if let Some(start) = total_start {
        tracing::debug!(
            "[regalloc-timing] label={label} total elapsed={:?}",
            start.elapsed()
        );
    }

    Ok(RegallocResult {
        assignment,
        spill_frame_size,
    })
}

fn allocate_baseline(
    func: &mut MFunction,
    cfg: &cfg::NormalizedCfg,
    label: &str,
    timing: bool,
    verify: bool,
    is_cancelled: impl Fn() -> bool,
) -> Result<(AssignmentMap, u32), RegallocError> {
    let allocation = baseline::allocate(func, cfg, label, timing, verify, is_cancelled)?;
    if let Some(facts) = &allocation.frame_facts {
        if verify {
            func.verify_result()
                .map_err(|error| RegallocError::mir("baseline output verification", error))?;
        }
        baseline::verify_frame(func, cfg, facts)?;
    }
    Ok((allocation.assignment, allocation.spill_frame_size))
}

#[allow(clippy::too_many_arguments)]
fn allocate_optimizing(
    func: &mut MFunction,
    normalized_cfg: &cfg::NormalizedCfg,
    label: &str,
    trace: Option<&mut RegallocTrace>,
    timing: bool,
    verify: bool,
    spill_budget: Option<usize>,
    release_unused_pages: bool,
    pgo_block_counts: Option<&[u64]>,
    is_cancelled: impl Fn() -> bool,
) -> Result<(AssignmentMap, u32), RegallocError> {
    let is_cancelled = &is_cancelled;
    let checkpoint = || -> Result<(), RegallocError> {
        if is_cancelled() {
            Err(cancellation_error())
        } else {
            Ok(())
        }
    };
    let rotation_copies = isolate_phi_rotations(func, normalized_cfg)?;
    if timing && rotation_copies != 0 {
        tracing::debug!("[regalloc-timing] label={label} phi_rotation_copies={rotation_copies}");
    }
    let allocation_constraints =
        constraints::ConstraintModel::build_for_codegen(func, normalized_cfg, verify)
            .map_err(|error| constraint_error("placement constraint construction", error))?;
    if verify {
        allocation_constraints
            .verify(func)
            .map_err(|error| constraint_error("placement constraint verification", error))?;
    }
    // W/S planning owns independent homes, explicit phi-edge transfers, and
    // the one authoritative dependency-ready instruction order. Introducing
    // snapshot copies before that walk would lengthen the ranges it is meant
    // to split and make a second instruction order authoritative.
    let reload_recipe_start = timing.then(crate::timing::now);
    let planning_recipes = reload::analyze_for_planning(func, normalized_cfg)
        .map_err(|error| reload_recipe_error("reload-recipe planning analysis", error))?;
    if let Some(start) = reload_recipe_start {
        tracing::debug!(
            "[regalloc-timing] label={label} reload_recipe_plan_analyze elapsed={:?}",
            start.elapsed()
        );
    }
    checkpoint()?;
    // Instruction selection and MIR optimization have dropped their temporary
    // maps. Return unused glibc pages before building the large CFG analyses,
    // rather than retaining both phases' high-water marks in resident memory.
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    let _ = release_unused_pages;
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if release_unused_pages {
        unsafe {
            libc::malloc_trim(0);
        }
    }
    let next_use_start = timing.then(crate::timing::now);
    let next_use = next_use::analyze(func, normalized_cfg)
        .map_err(|error| next_use_error("next-use analysis", error))?;
    if let Some(start) = next_use_start {
        tracing::debug!(
            "[regalloc-timing] label={label} next_use_analyze elapsed={:?}",
            start.elapsed()
        );
    }
    let next_use_verify_start = timing.then(crate::timing::now);
    if verify {
        next_use
            .verify(func, normalized_cfg)
            .map_err(|error| next_use_error("next-use verification", error))?;
    }
    if let Some(start) = next_use_verify_start {
        tracing::debug!(
            "[regalloc-timing] label={label} next_use_verify elapsed={:?}",
            start.elapsed()
        );
    }
    checkpoint()?;
    let allocation = ssa::allocate(
        func,
        normalized_cfg,
        next_use,
        planning_recipes,
        allocation_constraints,
        trace,
        timing,
        verify,
        spill_budget,
        pgo_block_counts,
        is_cancelled,
    )?;
    Ok((allocation.assignment, allocation.spill_frame_size))
}

/// Copy every phi source that is itself a phi of the same block.
///
/// Phis read their sources in parallel, so on a loop backedge a row such as
/// `q = phi(.., latch: p)` needs `p`'s value from this iteration while `p`'s
/// own row writes `p`'s next value. The spill planner gives each value one
/// home and materializes all stores at an edge before its reloads, so a
/// stack-resident `p` would be overwritten before `q` reads it. Reading `p`
/// through a copy made at the end of the predecessor gives the row a
/// distinct value and home, which no row on that edge writes. Only rotated
/// or swapped loop-carried values have such rows.
fn isolate_phi_rotations(
    func: &mut MFunction,
    cfg: &cfg::NormalizedCfg,
) -> Result<usize, RegallocError> {
    let mut inserted = 0;
    for successor in 0..func.blocks.len() {
        let block = &func.blocks[successor];
        if block.phis.is_empty() {
            continue;
        }
        let own = block
            .phis
            .iter()
            .map(|phi| phi.dst)
            .collect::<crate::HashSet<_>>();
        let rows = block
            .phis
            .iter()
            .enumerate()
            .flat_map(|(phi, node)| {
                node.sources
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, source))| own.contains(source))
                    .map(move |(row, &(predecessor, source))| (phi, row, predecessor, source))
            })
            .collect::<Vec<_>>();
        let mut copies = crate::HashMap::<(BlockId, VReg), VReg>::default();
        for (phi, row, predecessor, source) in rows {
            let copy = match copies.get(&(predecessor, source)) {
                Some(&copy) => copy,
                None => {
                    let Some(&predecessor_index) = cfg.block_index.get(&predecessor) else {
                        return Err(RegallocError::new(
                            "phi rotation isolation",
                            "PHI_ISOLATION.PREDECESSOR",
                            Some(func.blocks[successor].id),
                            None,
                            vec![source],
                            format!("phi source predecessor {predecessor} is not in the CFG"),
                        ));
                    };
                    let copy = func.vregs.try_alloc().map_err(|error| {
                        RegallocError::new(
                            "phi rotation isolation",
                            "PHI_ISOLATION.VREG_EXHAUSTED",
                            Some(predecessor),
                            None,
                            vec![source],
                            error.to_string(),
                        )
                    })?;
                    let desc = func.spill_descs[source.0 as usize].copy_for_snapshot();
                    func.spill_descs.push(desc);
                    let insts = &mut func.blocks[predecessor_index].insts;
                    let terminator = insts.len().saturating_sub(1);
                    insts.insert(
                        terminator,
                        MInst::Mov {
                            dst: copy,
                            src: source,
                        },
                    );
                    copies.insert((predecessor, source), copy);
                    inserted += 1;
                    copy
                }
            };
            func.blocks[successor].phis[phi].sources[row].1 = copy;
        }
    }
    Ok(inserted)
}

/// Normalize block layout to reverse postorder before the single forward
/// allocation walk. ISel may append CFG-lowering blocks after their logical
/// successors (for example runtime-event blocks), so numeric/block-vector
/// order is not a valid way to distinguish forward edges from backedges.
fn reorder_blocks_rpo(func: &mut MFunction) -> Result<(), cfg::CfgError> {
    use super::mir::BlockId;
    use crate::{HashMap, HashSet};

    let Some(entry) = func.blocks.first().map(|block| block.id) else {
        return Ok(());
    };
    let successors = func
        .blocks
        .iter()
        .map(|block| (block.id, block.successors()))
        .collect::<HashMap<_, _>>();
    let mut visited = HashSet::default();
    let mut postorder = Vec::with_capacity(func.blocks.len());
    let mut stack: Vec<(BlockId, usize)> = vec![(entry, 0)];
    visited.insert(entry);

    while let Some((block, next_successor)) = stack.last_mut() {
        let succs = &successors[block];
        if *next_successor < succs.len() {
            let successor = succs[*next_successor];
            *next_successor += 1;
            if visited.insert(successor) {
                stack.push((successor, 0));
            }
        } else {
            postorder.push(*block);
            stack.pop();
        }
    }
    postorder.reverse();

    // MIR verification rejects unreachable blocks, but retain them
    // deterministically here so this normalization is total on raw inputs.
    let mut remaining = func
        .blocks
        .iter()
        .map(|block| block.id)
        .filter(|id| !visited.contains(id))
        .collect::<Vec<_>>();
    remaining.sort();
    postorder.extend(remaining);

    let positions = postorder
        .into_iter()
        .enumerate()
        .map(|(position, id)| (id, position))
        .collect::<HashMap<_, _>>();
    if positions.len() != func.blocks.len()
        || func
            .blocks
            .iter()
            .any(|block| !positions.contains_key(&block.id))
    {
        return Err(cfg::CfgError::new(
            "CFG.RPO_BIJECTION",
            None,
            "reverse-postorder layout is not a bijection over MIR blocks",
        ));
    }
    func.blocks
        .sort_by_key(|block| positions.get(&block.id).copied().unwrap_or(usize::MAX));
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct RegallocBlockStats {
    insts: usize,
    mov: usize,
    load_stack: usize,
    store_stack: usize,
    load_imm: usize,
}

fn collect_regalloc_block_stats(
    func: &MFunction,
) -> Vec<(super::mir::BlockId, RegallocBlockStats)> {
    func.blocks
        .iter()
        .map(|block| {
            let mut stats = RegallocBlockStats {
                insts: block.insts.len(),
                ..RegallocBlockStats::default()
            };
            for inst in &block.insts {
                match inst {
                    MInst::Mov { .. } => stats.mov += 1,
                    MInst::LoadImm { .. } => stats.load_imm += 1,
                    MInst::Load {
                        base: BaseReg::StackFrame,
                        ..
                    } => stats.load_stack += 1,
                    MInst::Store {
                        base: BaseReg::StackFrame,
                        ..
                    } => stats.store_stack += 1,
                    _ => {}
                }
            }
            (block.id, stats)
        })
        .collect()
}

fn log_regalloc_stats(
    label: &str,
    func: &MFunction,
    before: &[(super::mir::BlockId, RegallocBlockStats)],
    spill_frame_size: u32,
) {
    let after = collect_regalloc_block_stats(func);
    let before_by_block = before.iter().copied().collect::<crate::HashMap<_, _>>();
    let mut rows = Vec::new();
    let mut total = RegallocBlockStats::default();
    let mut total_delta = RegallocBlockStats::default();

    for (block_id, after_stats) in after {
        let before_stats = before_by_block.get(&block_id).copied().unwrap_or_default();
        total.insts += after_stats.insts;
        total.mov += after_stats.mov;
        total.load_stack += after_stats.load_stack;
        total.store_stack += after_stats.store_stack;
        total.load_imm += after_stats.load_imm;

        let delta = RegallocBlockStats {
            insts: after_stats.insts.saturating_sub(before_stats.insts),
            mov: after_stats.mov.saturating_sub(before_stats.mov),
            load_stack: after_stats
                .load_stack
                .saturating_sub(before_stats.load_stack),
            store_stack: after_stats
                .store_stack
                .saturating_sub(before_stats.store_stack),
            load_imm: after_stats.load_imm.saturating_sub(before_stats.load_imm),
        };
        total_delta.insts += delta.insts;
        total_delta.mov += delta.mov;
        total_delta.load_stack += delta.load_stack;
        total_delta.store_stack += delta.store_stack;
        total_delta.load_imm += delta.load_imm;
        rows.push((
            delta.load_stack + delta.store_stack + delta.mov + delta.load_imm,
            block_id,
            before_stats,
            after_stats,
            delta,
        ));
    }

    tracing::debug!(
        "[regalloc-stats] label={label} spill_frame={spill_frame_size} total_insts={} delta_insts={} total_mov={} delta_mov={} total_load_stack={} delta_load_stack={} total_store_stack={} delta_store_stack={} total_load_imm={} delta_load_imm={}",
        total.insts,
        total_delta.insts,
        total.mov,
        total_delta.mov,
        total.load_stack,
        total_delta.load_stack,
        total.store_stack,
        total_delta.store_stack,
        total.load_imm,
        total_delta.load_imm,
    );

    rows.sort_unstable_by_key(|row| std::cmp::Reverse(row.0));
    for (rank, (_score, block_id, before_stats, after_stats, delta)) in
        rows.into_iter().take(12).enumerate()
    {
        tracing::debug!(
            "[regalloc-block-stats] label={label} rank={} block={} before_insts={} after_insts={} delta_insts={} delta_mov={} delta_load_stack={} delta_store_stack={} delta_load_imm={}",
            rank + 1,
            block_id.0,
            before_stats.insts,
            after_stats.insts,
            delta.insts,
            delta.mov,
            delta.load_stack,
            delta.store_stack,
            delta.load_imm,
        );
    }
}
