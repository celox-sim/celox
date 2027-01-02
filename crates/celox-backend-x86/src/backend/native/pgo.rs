//! Online profile-guided optimization (JIT-PGO) for x86-64 native kernels.
//!
//! Captures already-allocated [`PgoFunction`] blueprints without redoing ISel,
//! MIR optimization, or register allocation, then supports a two-step runtime
//! feedback loop:
//! 1. [`PgoFunction::emit_instrumented`] emits a lightweight instrumented build
//!    that increments `u32` counters in a caller-provided state-image buffer
//!    using register-clobber-free `inc dword ptr [state + offset]` instructions.
//! 2. [`PgoFunction::emit_pgo`] reconstructs exact block/edge execution counts,
//!    coalesces consecutive zero-activity settle-flag guards into wider
//!    `S64`/`S32`/`S16` checks (Pass 1) and 128-bit AVX `MemoryRangeNonZero`
//!    checks across contiguous `S64` outer partition groups (Pass 2, zero
//!    deoptimization risk), computes a 3-tier Hot/Warm/Cold ExtTSP basic-block
//!    layout, and splits Tier 1 (Warm) and Tier 2 (Cold) blocks behind a
//!    64-byte L1i cache-line barrier after the hot epilogue.

use std::cmp::Reverse;
use std::ops::Range;

use crate::HashMap;
use crate::native::emit::{
    ChainedEmitError, EmitError, EmitOverrides, EmitResult, ImageEmission, PgoCounterWidth,
    emit_planned_with_callees_overrides, prepend_host_entry_trampoline,
};
use crate::native::features::StateBaseStrategy;
use crate::native::mir::{BaseReg, BlockId, BranchPredicate, MBlock, MFunction, MInst, OpSize};
use crate::native::regalloc::assignment::{AssignmentMap, PhysReg, clobbers, frame_register};
use crate::native::ssa_destroy::{ParallelCopyDestination, ParallelCopySource, SsaDestructionPlan};

/// Smallest basic-block count eligible for online JIT-PGO capture.
///
/// Focuses online PGO on kernels large enough to benefit from L1i hot/cold
/// code splitting and settle-guard coalescing while skipping tiny helpers.
pub const MIN_PGO_BLOCKS: usize = 24;

/// Default super-hot block threshold (percentage of function entries, `0..=100`).
pub const DEFAULT_HOT_PCT: u64 = 5;

/// State-base register convention used by internal native region entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PgoProbeBase {
    Rbp,
    Gs,
    Fs,
}

/// Emit a tiny (~18–20 byte) machine-code entry-counting trampoline that
/// increments a `u32` counter at `SimState + counter_offset` and tail-jumps to
/// `target_addr`.
///
/// - `is_region_entry == false`: C-ABI host entry (`rdi` holds `state_ptr`).
/// - `is_region_entry == true`: internal native region entry (`rbp`, `gs:`, or
///   `fs:` holds `state_ptr`; `rax` and `FLAGS` are caller-clobbered across
///   `emit_region_call`).
pub fn emit_entry_probe_trampoline(
    counter_offset: i32,
    target_addr: usize,
    is_region_entry: bool,
    probe_base: PgoProbeBase,
) -> Result<Vec<u8>, ChainedEmitError> {
    use iced_x86::code_asm::*;
    let mut asm = CodeAssembler::new(64).map_err(EmitError::from)?;
    let mem = if !is_region_entry {
        rdi + counter_offset
    } else {
        match probe_base {
            PgoProbeBase::Rbp => rbp + counter_offset,
            PgoProbeBase::Gs => ptr(counter_offset).gs(),
            PgoProbeBase::Fs => ptr(counter_offset).fs(),
        }
    };
    asm.inc(dword_ptr(mem)).map_err(EmitError::from)?;
    asm.mov(rax, target_addr as u64).map_err(EmitError::from)?;
    asm.jmp(rax).map_err(EmitError::from)?;
    asm.assemble(0)
        .map_err(|e| ChainedEmitError::from(EmitError::from(e)))
}

/// Serializable, already-allocated x86-64 function blueprint for fast online
/// instrumented and PGO-optimized re-emission.
#[derive(Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PgoFunction {
    pub(crate) function: MFunction,
    pub(crate) assignment: AssignmentMap,
    pub(crate) spill_frame_size: u32,
    pub(crate) destruction: SsaDestructionPlan,
    pub(crate) semantic_size: usize,
    pub(crate) image_size: usize,
    pub(crate) scratch: Option<Range<usize>>,
    pub(crate) arena_base: Option<usize>,
    pub(crate) tick_loop: bool,
    pub(crate) dual_entry: bool,
    pub(crate) check_runtime_events: bool,
}

/// Per-function instrumentation counter plan.
#[derive(Clone, Debug)]
pub struct PgoInstrumentPlan {
    /// For each block index `bi`, its dense counter index in `0..num_counters`,
    /// or `None` when `bi` inherits its sole predecessor's count.
    counter_slots: Vec<Option<u32>>,
    /// Total number of `u32` counters required by this function.
    num_counters: u32,
    /// Predecessors per block index (cached for profile reconstruction).
    preds: Vec<Vec<usize>>,
    /// Successors per block index (cached for profile reconstruction).
    succs: Vec<Vec<usize>>,
}

/// Deterministic structural CFG fingerprint (FNV-1a over block count,
/// terminator kinds, and successor indices) used to detect stale offline PGO
/// profiles safely without misapplying counts after RTL/IR edits.
pub fn compute_cfg_hash(func: &MFunction) -> u64 {
    const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = FNV_OFFSET_BASIS;
    let mix = |h: &mut u64, val: u64| {
        for byte in val.to_le_bytes() {
            *h ^= u64::from(byte);
            *h = h.wrapping_mul(FNV_PRIME);
        }
    };
    let block_index: HashMap<BlockId, usize> = func
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.id, i))
        .collect();
    mix(&mut hash, func.blocks.len() as u64);
    for block in &func.blocks {
        let term_tag: u64 = match block.terminator() {
            None => 0,
            Some(MInst::Jump { .. }) => 1,
            Some(MInst::Branch { .. }) => 2,
            Some(MInst::BranchPred { .. }) => 3,
            Some(MInst::JumpTable { .. }) => 4,
            Some(MInst::Return) => 5,
            Some(MInst::ReturnError { .. }) => 6,
            Some(_) => 7,
        };
        mix(&mut hash, term_tag);
        let succs = block.successors();
        mix(&mut hash, succs.len() as u64);
        for succ_id in succs {
            let idx = block_index
                .get(&succ_id)
                .map_or(u64::MAX, |&idx| idx as u64);
            mix(&mut hash, idx);
        }
    }
    hash
}

/// Offline / AOT profile data for one compiled native function.
///
/// Stores both the pre-RA and post-RA CFG fingerprints along with `BlockId`s
/// so counts can guide both register allocation (pre-RA) and post-RA MIR
/// optimizations / ExtTSP hot-cold block layout even if pre-RA PGO alters an
/// edge-split block.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PgoFunctionProfile {
    pub name: String,
    pub pre_ra_cfg_hash: u64,
    pub post_ra_cfg_hash: u64,
    pub block_ids: Vec<u32>,
    pub block_counts: Vec<u64>,
}

impl PgoFunctionProfile {
    pub fn entry_count(&self) -> u64 {
        self.block_counts.first().copied().unwrap_or(0)
    }

    /// Map recorded post-RA block counts onto any CFG sharing the same
    /// pre-RA `BlockId` provenance (such as the normalized CFG during register
    /// allocation, or a post-RA CFG after profile-guided regalloc).
    pub fn map_block_counts_for_cfg(&self, func: &MFunction) -> Option<Vec<u64>> {
        let n = func.blocks.len();
        if n == 0 || self.block_counts.is_empty() {
            return None;
        }
        let by_id: HashMap<u32, u64> = self
            .block_ids
            .iter()
            .copied()
            .zip(self.block_counts.iter().copied())
            .collect();
        let (preds, succs) = build_cfg_adj(func);
        let mut counts = vec![0u64; n];
        let mut known = vec![false; n];
        for (bi, block) in func.blocks.iter().enumerate() {
            if let Some(&count) = by_id.get(&block.id.0) {
                counts[bi] = count;
                known[bi] = true;
            }
        }
        if !known[0] {
            counts[0] = self.block_counts[0];
            known[0] = true;
        }
        // Propagate counts across synthetic critical-edge split blocks and
        // single-pred/single-succ chains.
        loop {
            let mut changed = false;
            for bi in 0..n {
                if known[bi] {
                    continue;
                }
                if preds[bi].len() == 1 {
                    let p = preds[bi][0];
                    if succs[p].len() == 1 && known[p] {
                        counts[bi] = counts[p];
                        known[bi] = true;
                        changed = true;
                        continue;
                    }
                }
                if succs[bi].len() == 1 {
                    let s = succs[bi][0];
                    if preds[s].len() == 1 && known[s] {
                        counts[bi] = counts[s];
                        known[bi] = true;
                        changed = true;
                        continue;
                    }
                }
                if preds[bi].len() == 1 && succs[bi].len() == 1 {
                    let p = preds[bi][0];
                    let s = succs[bi][0];
                    if known[p] && known[s] {
                        counts[bi] = counts[p].min(counts[s]);
                        known[bi] = true;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        Some(counts)
    }

    /// Reconstruct a [`PgoProfile`] for a post-RA `MFunction`, using exact
    /// array matching when `post_ra_cfg_hash` matches and falling back to
    /// `BlockId` mapping + propagation when pre-RA PGO changed an edge block.
    pub fn reconstruct_for_post_ra(&self, func: &MFunction) -> Option<PgoProfile> {
        if func.blocks.is_empty() || self.block_counts.is_empty() {
            return None;
        }
        let (preds, _) = build_cfg_adj(func);
        let block_counts = if self.post_ra_cfg_hash == compute_cfg_hash(func)
            && self.block_counts.len() == func.blocks.len()
        {
            self.block_counts.clone()
        } else {
            self.map_block_counts_for_cfg(func)?
        };
        let edge_weights = compute_edge_weights(func, &preds, &block_counts);
        Some(PgoProfile {
            block_counts,
            edge_weights,
        })
    }

    /// Saturating-add `other`'s counts into `self` if both share the same
    /// pre-RA CFG fingerprint. Returns `false` if incompatible.
    pub fn merge_from(&mut self, other: &Self) -> bool {
        if self.pre_ra_cfg_hash != other.pre_ra_cfg_hash {
            return false;
        }
        if self.post_ra_cfg_hash == other.post_ra_cfg_hash
            && self.block_ids == other.block_ids
            && self.block_counts.len() == other.block_counts.len()
        {
            for (dst, &src) in self.block_counts.iter_mut().zip(&other.block_counts) {
                *dst = dst.saturating_add(src);
            }
            return true;
        }
        let other_map: HashMap<u32, u64> = other
            .block_ids
            .iter()
            .copied()
            .zip(other.block_counts.iter().copied())
            .collect();
        for (&id, dst) in self.block_ids.iter().zip(&mut self.block_counts) {
            if let Some(&src) = other_map.get(&id) {
                *dst = dst.saturating_add(src);
            }
        }
        true
    }
}

/// Compact instrumentation metadata stored in a `--pgo-profile-generate`
/// image so exact `u64` block counts can be reconstructed after simulation
/// without retaining MIR blueprints.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AotPgoInstrumentMeta {
    pub name: String,
    pub pre_ra_cfg_hash: u64,
    pub post_ra_cfg_hash: u64,
    pub block_ids: Vec<u32>,
    pub counter_slots: Vec<Option<u32>>,
    pub num_counters: u32,
    pub preds: Vec<Vec<usize>>,
    pub succs: Vec<Vec<usize>>,
}

impl AotPgoInstrumentMeta {
    /// Reconstruct exact per-block `u64` counts from the function's raw `u64`
    /// counter slice collected during training execution.
    pub fn reconstruct_function_profile(&self, counters: &[u64]) -> PgoFunctionProfile {
        let block_counts = reconstruct_block_counts_u64(
            self.block_ids.len(),
            &self.counter_slots,
            &self.preds,
            &self.succs,
            counters,
        );
        PgoFunctionProfile {
            name: self.name.clone(),
            pre_ra_cfg_hash: self.pre_ra_cfg_hash,
            post_ra_cfg_hash: self.post_ra_cfg_hash,
            block_ids: self.block_ids.clone(),
            block_counts,
        }
    }
}

fn reconstruct_block_counts_u64(
    n: usize,
    counter_slots: &[Option<u32>],
    preds: &[Vec<usize>],
    succs: &[Vec<usize>],
    counters: &[u64],
) -> Vec<u64> {
    let mut block_counts = vec![0u64; n];
    let mut known = vec![false; n];

    for (bi, &slot) in counter_slots.iter().enumerate() {
        if let Some(slot) = slot {
            block_counts[bi] = counters.get(slot as usize).copied().unwrap_or(0);
            known[bi] = true;
        }
    }

    // Propagate counts along uninstrumented single-pred, single-succ chains.
    for start in 0..n {
        if known[start] || preds[start].len() != 1 {
            continue;
        }
        let mut chain = Vec::new();
        let mut cur = start;
        let mut resolved = 0u64;
        while !known[cur] && preds[cur].len() == 1 {
            let p = preds[cur][0];
            if succs[p].len() != 1 || chain.contains(&cur) {
                break;
            }
            chain.push(cur);
            cur = p;
        }
        if known[cur] {
            resolved = block_counts[cur];
        }
        for bi in chain {
            block_counts[bi] = resolved;
            known[bi] = true;
        }
    }
    block_counts
}

/// Reconstructed per-block and per-edge execution counts.
#[derive(Clone, Debug)]
pub struct PgoProfile {
    pub block_counts: Vec<u64>,
    pub edge_weights: Vec<Vec<(usize, u64)>>,
}

/// Options controlling PGO Tier 2 code generation.
#[derive(Clone, Copy, Debug)]
pub struct PgoEmitOptions {
    /// Minimum block execution percentage of `entry_count` (`0..=100`) to place
    /// a block in Tier 0 (Super-Hot) before the 64-byte L1i barrier. When `0`,
    /// any block executing `>= 0.05%` of entries stays in Tier 0.
    pub hot_pct: u64,
    /// Populate per-block IP offsets (required for `CELOX_PERF_MAP=1` and exact
    /// `hot_text_bytes` in `CELOX_PGO_REPORT=1`).
    pub need_block_offsets: bool,
}

impl Default for PgoEmitOptions {
    fn default() -> Self {
        Self {
            hot_pct: DEFAULT_HOT_PCT,
            need_block_offsets: false,
        }
    }
}

/// Telemetry reported for one PGO-optimized function re-emission.
#[derive(Clone, Copy, Debug, Default)]
pub struct PgoEmitStats {
    pub entry_count: u64,
    pub total_blocks: usize,
    pub hot_blocks: usize,
    pub warm_blocks: usize,
    pub cold_blocks: usize,
    pub coalesced_s8_guards: usize,
    pub coalesced_s64_guards: usize,
    pub eliminated_pub_branches: usize,
    pub eliminated_cmov_branches: usize,
    pub unpredictable_branches: usize,
    pub cmov_candidate_diamonds: usize,
    pub unpred_pub_only: usize,
    pub unpred_store_and_pub: usize,
    pub unpred_single_store: usize,
    pub unpred_settle_guard: usize,
    pub hot_text_bytes: usize,
    pub total_text_bytes: usize,
}

impl PgoEmitStats {
    pub fn total_coalesced_guards(&self) -> usize {
        self.coalesced_s8_guards + self.coalesced_s64_guards
    }
}

impl PgoInstrumentPlan {
    /// Number of `u32` counter slots required by this function.
    pub fn num_counters(&self) -> usize {
        self.num_counters as usize
    }

    /// Reconstruct exact block and edge counts from a raw counter slice of
    /// length `>= self.num_counters()`.
    pub fn reconstruct_profile(&self, func: &MFunction, counters: &[u32]) -> PgoProfile {
        let n = func.blocks.len();
        let mut block_counts = vec![0u64; n];
        let mut known = vec![false; n];

        for (bi, &slot) in self.counter_slots.iter().enumerate() {
            if let Some(slot) = slot {
                block_counts[bi] = u64::from(counters.get(slot as usize).copied().unwrap_or(0));
                known[bi] = true;
            }
        }

        // Propagate counts along uninstrumented single-pred, single-succ chains.
        for start in 0..n {
            if known[start] || self.preds[start].len() != 1 {
                continue;
            }
            let mut chain = Vec::new();
            let mut cur = start;
            let mut resolved = 0u64;
            while !known[cur] && self.preds[cur].len() == 1 {
                let p = self.preds[cur][0];
                if self.succs[p].len() != 1 || chain.contains(&cur) {
                    break;
                }
                chain.push(cur);
                cur = p;
            }
            if known[cur] {
                resolved = block_counts[cur];
            }
            for bi in chain {
                block_counts[bi] = resolved;
                known[bi] = true;
            }
        }

        let edge_weights = compute_edge_weights(func, &self.preds, &block_counts);
        PgoProfile {
            block_counts,
            edge_weights,
        }
    }
}

impl PgoProfile {
    pub fn entry_count(&self) -> u64 {
        self.block_counts.first().copied().unwrap_or(0)
    }

    pub fn peak_count(&self) -> u64 {
        self.block_counts.iter().copied().max().unwrap_or(0)
    }

    /// Reference execution count for hotness percentages (`hot_pct`).
    ///
    /// Regular per-cycle kernels use `entry_count()`; outer-looping driver or
    /// compiled-scheduler functions (`peak_count > 16 * entry_count`) use
    /// `peak_count()` so one-shot reset/init blocks do not stay in Tier 0.
    pub fn reference_count(&self) -> u64 {
        let entry = self.entry_count();
        let peak = self.peak_count();
        if peak > entry.saturating_mul(16) {
            peak
        } else {
            entry
        }
    }
}

fn build_cfg_adj(func: &MFunction) -> (Vec<Vec<usize>>, Vec<Vec<usize>>) {
    let n = func.blocks.len();
    let block_index: HashMap<BlockId, usize> = func
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.id, i))
        .collect();
    let mut succs = vec![Vec::new(); n];
    let mut preds = vec![Vec::new(); n];
    for (u, block) in func.blocks.iter().enumerate() {
        for succ_id in block.successors() {
            if let Some(&v) = block_index.get(&succ_id) {
                succs[u].push(v);
                if !preds[v].contains(&u) {
                    preds[v].push(u);
                }
            }
        }
    }
    (preds, succs)
}

fn compute_edge_weights(
    func: &MFunction,
    preds: &[Vec<usize>],
    block_counts: &[u64],
) -> Vec<Vec<(usize, u64)>> {
    let n = func.blocks.len();
    let block_index: HashMap<BlockId, usize> = func
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.id, i))
        .collect();
    let mut edge_weights = vec![Vec::new(); n];

    for (u, block) in func.blocks.iter().enumerate() {
        let cu = block_counts[u];
        match block.terminator() {
            Some(MInst::Jump { target }) => {
                if let Some(&v) = block_index.get(target) {
                    edge_weights[u].push((v, cu));
                }
            }
            Some(MInst::Branch {
                true_bb, false_bb, ..
            })
            | Some(MInst::BranchPred {
                true_bb, false_bb, ..
            }) => {
                let Some(&t) = block_index.get(true_bb) else {
                    continue;
                };
                let Some(&f) = block_index.get(false_bb) else {
                    continue;
                };
                if t == f {
                    edge_weights[u].push((t, cu));
                    continue;
                }
                let (wt, wf) = if preds[t].len() == 1 {
                    let wt = block_counts[t].min(cu);
                    (wt, cu.saturating_sub(wt))
                } else if preds[f].len() == 1 {
                    let wf = block_counts[f].min(cu);
                    (cu.saturating_sub(wf), wf)
                } else {
                    let ct = block_counts[t];
                    let cf = block_counts[f];
                    let sum = ct.saturating_add(cf);
                    if sum == 0 || cu == 0 {
                        (0, 0)
                    } else {
                        let wt = ((u128::from(cu) * u128::from(ct)) / u128::from(sum)) as u64;
                        (wt, cu.saturating_sub(wt))
                    }
                };
                edge_weights[u].push((t, wt));
                edge_weights[u].push((f, wf));
            }
            Some(MInst::JumpTable { targets, .. }) => {
                let mut unique = Vec::new();
                for target in targets {
                    if let Some(&v) = block_index.get(target)
                        && !unique.contains(&v)
                    {
                        unique.push(v);
                    }
                }
                let mut remaining = cu;
                let mut shared = Vec::new();
                for v in unique {
                    if preds[v].len() == 1 {
                        let w = block_counts[v].min(remaining);
                        remaining = remaining.saturating_sub(w);
                        edge_weights[u].push((v, w));
                    } else {
                        shared.push(v);
                    }
                }
                if !shared.is_empty() {
                    let denom: u128 = shared.iter().map(|&v| u128::from(block_counts[v])).sum();
                    let mut left = remaining;
                    for (idx, v) in shared.iter().copied().enumerate() {
                        let w = if denom == 0 || left == 0 {
                            0
                        } else if idx + 1 == shared.len() {
                            left
                        } else {
                            ((u128::from(remaining) * u128::from(block_counts[v])) / denom) as u64
                        };
                        left = left.saturating_sub(w);
                        edge_weights[u].push((v, w));
                    }
                }
            }
            _ => {}
        }
    }
    edge_weights
}

impl PgoFunction {
    /// Number of MIR basic blocks in this function.
    pub fn block_count(&self) -> usize {
        self.function.blocks.len()
    }

    /// State-base addressing convention used by this function's internal region
    /// entry.
    pub fn probe_base(&self) -> PgoProbeBase {
        match self.function.target_features.state_base() {
            StateBaseStrategy::Rbp | StateBaseStrategy::RbpGs => PgoProbeBase::Rbp,
            StateBaseStrategy::Gs => PgoProbeBase::Gs,
            StateBaseStrategy::Fs => PgoProbeBase::Fs,
        }
    }

    /// Whether the function's primary entry point (`offset 0`) uses the
    /// internal region-call ABI (`rbp`/`gs:`/`fs:` state base) rather than
    /// the host C ABI (`rdi` state pointer).
    pub fn primary_entry_is_region(&self) -> bool {
        self.function.region_entry && !self.dual_entry
    }

    /// Plan which basic blocks need instrumentation counters.
    pub fn plan_instrumentation(&self) -> PgoInstrumentPlan {
        let n = self.function.blocks.len();
        let (preds, succs) = build_cfg_adj(&self.function);
        let mut counter_slots = vec![None; n];
        let mut num_counters = 0u32;

        for bi in 0..n {
            let needs_counter = if bi == 0 {
                true
            } else if preds[bi].is_empty() {
                false
            } else if preds[bi].len() > 1 {
                true
            } else {
                // Single predecessor: instrument only if that predecessor branches.
                let p = preds[bi][0];
                succs[p].len() > 1
            };
            if needs_counter {
                counter_slots[bi] = Some(num_counters);
                num_counters += 1;
            }
        }

        PgoInstrumentPlan {
            counter_slots,
            num_counters,
            preds,
            succs,
        }
    }

    /// Emit an instrumented build writing `u32` block counters starting at
    /// `SimState` byte offset `counter_base_offset` (used by online JIT-PGO).
    pub fn emit_instrumented(
        &self,
        plan: &PgoInstrumentPlan,
        counter_base_offset: i32,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<ImageEmission, ChainedEmitError> {
        self.emit_instrumented_with_width(
            plan,
            counter_base_offset,
            PgoCounterWidth::U32,
            is_cancelled,
        )
    }

    /// Emit an instrumented build writing `u64` block counters starting at
    /// `SimState` byte offset `counter_base_offset` (used by offline AOT PGO
    /// training runs so multi-billion-cycle runs never wrap).
    pub fn emit_instrumented_u64(
        &self,
        plan: &PgoInstrumentPlan,
        counter_base_offset: i32,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<ImageEmission, ChainedEmitError> {
        self.emit_instrumented_with_width(
            plan,
            counter_base_offset,
            PgoCounterWidth::U64,
            is_cancelled,
        )
    }

    /// Extract compact instrumentation metadata (without MIR) for reconstructing
    /// an offline [`PgoFunctionProfile`] after a training run.
    pub fn aot_instrument_meta(
        &self,
        name: String,
        pre_ra_cfg_hash: u64,
        plan: &PgoInstrumentPlan,
    ) -> AotPgoInstrumentMeta {
        AotPgoInstrumentMeta {
            name,
            pre_ra_cfg_hash,
            post_ra_cfg_hash: compute_cfg_hash(&self.function),
            block_ids: self.function.blocks.iter().map(|b| b.id.0).collect(),
            counter_slots: plan.counter_slots.clone(),
            num_counters: plan.num_counters,
            preds: plan.preds.clone(),
            succs: plan.succs.clone(),
        }
    }

    fn emit_instrumented_with_width(
        &self,
        plan: &PgoInstrumentPlan,
        counter_base_offset: i32,
        counter_width: PgoCounterWidth,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<ImageEmission, ChainedEmitError> {
        let stride: u64 = match counter_width {
            PgoCounterWidth::U32 => 4,
            PgoCounterWidth::U64 => 8,
        };
        let mut offsets = vec![None; self.function.blocks.len()];
        for (bi, &slot) in plan.counter_slots.iter().enumerate() {
            if let Some(slot) = slot {
                let delta = i32::try_from(u64::from(slot) * stride).map_err(|_| {
                    ChainedEmitError::Analysis {
                        phase: "pgo instrumentation counter range",
                        message: "PGO counter offset exceeds i32".to_string(),
                    }
                })?;
                let off = counter_base_offset.checked_add(delta).ok_or_else(|| {
                    ChainedEmitError::Analysis {
                        phase: "pgo instrumentation counter range",
                        message: "PGO counter base + delta overflows i32".to_string(),
                    }
                })?;
                offsets[bi] = Some(off);
            }
        }
        self.emit_with_overrides(
            &self.function,
            &self.assignment,
            EmitOverrides {
                block_order: None,
                cold_split_order_idx: None,
                block_counters: Some(&offsets),
                counter_width,
                // Instrumented code skips optional instruction shortening and
                // per-block offset extraction to minimize compilation latency.
                skip_shorten: true,
                skip_block_offsets: true,
            },
            is_cancelled,
        )
    }

    /// Emit a profile-guided optimized build from raw `u32` counters collected
    /// by [`Self::emit_instrumented`]. Returns `Ok(None)` when the function
    /// did not execute or needs no changes over Tier 1.
    pub fn emit_pgo(
        &self,
        plan: &PgoInstrumentPlan,
        counters: &[u32],
        options: PgoEmitOptions,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<Option<(ImageEmission, PgoEmitStats)>, ChainedEmitError> {
        let profile = plan.reconstruct_profile(&self.function, counters);
        self.emit_pgo_with_profile(profile, options, true, is_cancelled)
    }

    /// Emit a profile-guided optimized build from an already-reconstructed
    /// [`PgoProfile`]. When `skip_if_unchanged` is `true` (online re-emission),
    /// returns `Ok(None)` if Tier 1 is already optimal; when `false` (AOT
    /// first-pass emission), always emits the optimized code when executed.
    pub fn emit_pgo_with_profile(
        &self,
        mut profile: PgoProfile,
        options: PgoEmitOptions,
        skip_if_unchanged: bool,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<Option<(ImageEmission, PgoEmitStats)>, ChainedEmitError> {
        let entry_count = profile.entry_count();
        if entry_count == 0 {
            return Ok(None);
        }

        let mut candidate_func = self.function.clone();
        let mut candidate_assignment = self.assignment.clone();
        let mut mutated = false;

        let mut coalesced_s8 = 0usize;
        let mut coalesced_s64 = 0usize;
        if candidate_func.settle_flags.is_some() {
            let (s8, s64) =
                coalesce_cold_settle_guards(&mut candidate_func, &self.destruction, &mut profile);
            if s8 + s64 > 0 {
                coalesced_s8 = s8;
                coalesced_s64 = s64;
                mutated = true;
            }
        }

        // Phase 2A: Convert hot unpredictable settle-flag publication triangles
        // (`15%..85%` taken) into branchless `setcc` + `or [flag], mask`.
        let eliminated_pub = if candidate_func.settle_flags.is_some() {
            let n = eliminate_unpred_flag_publications(
                &mut candidate_func,
                &mut candidate_assignment,
                &self.destruction,
                &mut profile,
            );
            if n > 0 {
                mutated = true;
            }
            n
        } else {
            0
        };

        // Phase 2B: Convert hot unpredictable pure-ALU diamonds (`15%..85%`
        // taken) into branchless `Neg` or `Select`/`CmpSelect`/`CmpImmSelect`.
        let eliminated_cmov = eliminate_unpred_cmov_diamonds(
            &mut candidate_func,
            &mut candidate_assignment,
            &self.destruction,
            &mut profile,
        );
        if eliminated_cmov > 0 {
            mutated = true;
        }

        let func = if mutated {
            &candidate_func
        } else {
            &self.function
        };
        let assignment = if mutated {
            &candidate_assignment
        } else {
            &self.assignment
        };
        let layout = pgo_block_order(func, &profile, options.hot_pct);
        let total_blocks = layout.order.len();
        let total_rewrites = coalesced_s8 + coalesced_s64 + eliminated_pub + eliminated_cmov;

        // Skip re-emitting functions that have no warm/cold split, no IR
        // rewrites, and an identity block order (already optimal in Tier 1).
        if skip_if_unchanged
            && layout.cold_split.is_none()
            && total_rewrites == 0
            && layout.order.iter().enumerate().all(|(i, &bi)| i == bi)
        {
            return Ok(None);
        }

        let unpred_info = if options.need_block_offsets {
            analyze_unpredictable_branches(func, &profile)
        } else {
            UnpredBreakdown::default()
        };

        let emission = self.emit_with_overrides(
            func,
            assignment,
            EmitOverrides {
                block_order: Some(layout.order.clone()),
                cold_split_order_idx: layout.cold_split,
                block_counters: None,
                counter_width: PgoCounterWidth::U32,
                skip_shorten: false,
                skip_block_offsets: !options.need_block_offsets,
            },
            is_cancelled,
        )?;

        let total_text_bytes = emission.native.text_size;
        let hot_text_bytes = emission.native.hot_text_size;

        let stats = PgoEmitStats {
            entry_count,
            total_blocks,
            hot_blocks: layout.hot_blocks,
            warm_blocks: layout.warm_blocks,
            cold_blocks: layout.cold_blocks,
            coalesced_s8_guards: coalesced_s8,
            coalesced_s64_guards: coalesced_s64,
            eliminated_pub_branches: eliminated_pub,
            eliminated_cmov_branches: eliminated_cmov,
            unpredictable_branches: unpred_info.total,
            cmov_candidate_diamonds: unpred_info.cmov_diamonds,
            unpred_pub_only: unpred_info.pub_only,
            unpred_store_and_pub: unpred_info.store_and_pub,
            unpred_single_store: unpred_info.single_store,
            unpred_settle_guard: unpred_info.settle_guard,
            hot_text_bytes,
            total_text_bytes,
        };
        Ok(Some((emission, stats)))
    }

    /// Emit unprofiled machine code from this blueprint (fallback when an AOT
    /// profile has zero recorded entries or counter offsets overflow `i32`).
    pub fn emit_plain(
        &self,
        need_block_offsets: bool,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<ImageEmission, ChainedEmitError> {
        self.emit_with_overrides(
            &self.function,
            &self.assignment,
            EmitOverrides {
                block_order: None,
                cold_split_order_idx: None,
                block_counters: None,
                counter_width: PgoCounterWidth::U32,
                skip_shorten: false,
                skip_block_offsets: !need_block_offsets,
            },
            is_cancelled,
        )
    }

    fn emit_with_overrides(
        &self,
        func: &MFunction,
        assignment: &AssignmentMap,
        overrides: EmitOverrides<'_>,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<ImageEmission, ChainedEmitError> {
        if is_cancelled() {
            return Err(ChainedEmitError::Cancelled);
        }
        let start = self
            .scratch
            .as_ref()
            .map_or(self.semantic_size, |range| range.start);
        let state_size = start.max(self.arena_base.unwrap_or_default());
        let native_callee_end = [self.arena_base.unwrap_or(0)];
        let callee_ends = if self.arena_base.is_some() {
            &native_callee_end[..]
        } else {
            &[]
        };
        let mut native: EmitResult = emit_planned_with_callees_overrides(
            func,
            assignment,
            self.spill_frame_size,
            state_size,
            &self.destruction,
            self.tick_loop,
            self.check_runtime_events,
            callee_ends,
            overrides,
        )?;
        if self.dual_entry {
            native = prepend_host_entry_trampoline(native, func.target_features.state_base())?;
        }
        if let Some(range) = &self.scratch
            && native.required_state_size as usize > range.end
        {
            return Err(ChainedEmitError::Analysis {
                phase: "pgo arena range",
                message: "PGO re-emitted arena exceeds reserved scratch range".to_string(),
            });
        }
        Ok(ImageEmission {
            required_state_size: self.image_size.max(native.required_state_size as usize),
            native,
        })
    }
}

/// Coalesce consecutive zero-activity settle-flag guards in two passes:
/// 1. Inner `S8` guards -> `S64`/`S32`/`S16` wide scalar checks.
/// 2. Outer `S64` partition-group guards (and Pass-1 `S64` checks) ->
///    128-bit AVX `MemoryRangeNonZero` checks (`64`/`48`/`32`/`16` bytes)
///    when AVX is available.
///
/// Whenever all bytes in a coalesced chunk are zero, execution jumps straight
/// past the run; if any byte is non-zero, execution branches to the original
/// guard chain in the cold tail so all original partition ordering and
/// cascading side effects are preserved bit-for-bit.
///
/// Returns `(coalesced_s8_guards, coalesced_s64_guards)`.
pub(crate) fn coalesce_cold_settle_guards(
    func: &mut MFunction,
    plan: &SsaDestructionPlan,
    profile: &mut PgoProfile,
) -> (usize, usize) {
    let Some(flags) = func.settle_flags.clone() else {
        return (0, 0);
    };
    if func.blocks.len() < 2 {
        return (0, 0);
    }

    let s8 = coalesce_s8_guard_chains(func, plan, profile, &flags);
    let s64 = if func.target_features.avx() {
        coalesce_s64_guard_chains_avx(func, plan, profile, &flags)
    } else {
        0
    };

    if s8 + s64 > 0 {
        let (preds, _) = build_cfg_adj(func);
        profile.edge_weights = compute_edge_weights(func, &preds, &profile.block_counts);
    }
    (s8, s64)
}

fn coalesce_s8_guard_chains(
    func: &mut MFunction,
    plan: &SsaDestructionPlan,
    profile: &mut PgoProfile,
    flags: &Range<i32>,
) -> usize {
    let orig_len = func.blocks.len();
    let block_index: HashMap<BlockId, usize> = func
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.id, i))
        .collect();

    #[derive(Clone, Copy)]
    struct ColdGuard {
        offset: i32,
        next_bi: usize,
        next_id: BlockId,
    }

    let match_cold_guard = |bi: usize, profile: &PgoProfile| -> Option<ColdGuard> {
        let block = &func.blocks[bi];
        if !block.phis.is_empty() || block.insts.len() != 1 {
            return None;
        }
        let MInst::BranchPred {
            predicate:
                BranchPredicate::MemoryNonZero {
                    base: BaseReg::SimState,
                    offset,
                    size: OpSize::S8,
                },
            true_bb,
            false_bb,
        } = block.insts[0]
        else {
            return None;
        };
        if offset < flags.start || offset >= flags.end {
            return None;
        }
        let &body_bi = block_index.get(&true_bb)?;
        let &next_bi = block_index.get(&false_bb)?;
        if body_bi == next_bi || body_bi == bi || next_bi == bi {
            return None;
        }
        // Coalesce guards whose body fires <= 0.25% of the time (covers zero
        // activity in post-warmup online sampling AND reset/boot-phase activity
        // in full-run offline AOT PGO while keeping >=99.75% fast-path skip).
        let guard_count = profile.block_counts[bi];
        if profile.block_counts[body_bi].saturating_mul(400) > guard_count {
            return None;
        }
        if plan
            .edge(block.id, false_bb)
            .is_some_and(|edge| edge.has_effective_copies())
            || plan
                .edge(block.id, true_bb)
                .is_some_and(|edge| edge.has_effective_copies())
        {
            return None;
        }
        Some(ColdGuard {
            offset,
            next_bi,
            next_id: false_bb,
        })
    };

    let mut consumed = vec![false; orig_len];
    let mut chains: Vec<(Vec<usize>, i32, BlockId)> = Vec::new();

    for g0 in 0..orig_len {
        if consumed[g0] || profile.block_counts[g0] == 0 {
            continue;
        }
        let Some(first) = match_cold_guard(g0, profile) else {
            continue;
        };
        let mut chain = vec![g0];
        let mut expected_off = first.offset + 1;
        let mut cur_next_bi = first.next_bi;
        let mut cur_next_id = first.next_id;

        while chain.len() < 256
            && cur_next_bi != 0
            && !consumed[cur_next_bi]
            && !chain.contains(&cur_next_bi)
            && profile.block_counts[cur_next_bi] > 0
        {
            let Some(next) = match_cold_guard(cur_next_bi, profile) else {
                break;
            };
            if next.offset != expected_off {
                break;
            }
            chain.push(cur_next_bi);
            expected_off += 1;
            cur_next_bi = next.next_bi;
            cur_next_id = next.next_id;
        }

        if chain.len() >= 2 {
            for &bi in &chain {
                consumed[bi] = true;
            }
            chains.push((chain, first.offset, cur_next_id));
        }
    }

    if chains.is_empty() {
        return 0;
    }

    let mut next_block_id = func
        .blocks
        .iter()
        .map(|b| b.id.0)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .expect("BlockId space exhausted");
    let mut alloc_block_id = || {
        let id = BlockId(next_block_id);
        next_block_id = next_block_id.checked_add(1).expect("BlockId overflow");
        id
    };

    let mut eliminated = 0usize;
    for (chain, start_offset, exit_id) in chains {
        let g0 = chain[0];
        let g0_count = profile.block_counts[g0];

        // Decompose the contiguous cold byte run into wide x86 comparisons.
        let mut chunks: Vec<(usize, OpSize)> = Vec::new();
        let mut pos = 0usize;
        while pos < chain.len() {
            let rem = chain.len() - pos;
            let (width, size) = if rem >= 8 {
                (8, OpSize::S64)
            } else if rem >= 4 {
                (4, OpSize::S32)
            } else if rem >= 2 {
                (2, OpSize::S16)
            } else {
                (1, OpSize::S8)
            };
            chunks.push((pos, size));
            pos += width;
        }
        if chunks.len() >= chain.len() {
            continue;
        }
        eliminated += chain.len() - chunks.len();

        // Preserve `g0`'s original S8 check in a cold clone so any non-zero
        // flag in the first chunk falls back to the exact original chain.
        let g0_cold_id = alloc_block_id();
        let mut g0_cold = func.blocks[g0].clone();
        g0_cold.id = g0_cold_id;
        func.blocks.push(g0_cold);
        profile.block_counts.push(0);

        // Allocate fresh hot block IDs for chunks 1..chunks.len().
        let extra_hot_ids: Vec<BlockId> = (1..chunks.len()).map(|_| alloc_block_id()).collect();

        // Rewrite `g0` in place to hold chunk 0, and append hot blocks for chunks 1..N.
        for (c_idx, &(start_in_chain, size)) in chunks.iter().enumerate() {
            let slow_target = if start_in_chain == 0 {
                g0_cold_id
            } else {
                func.blocks[chain[start_in_chain]].id
            };
            let fast_target = if c_idx + 1 < chunks.len() {
                extra_hot_ids[c_idx]
            } else {
                exit_id
            };
            let inst = MInst::BranchPred {
                predicate: BranchPredicate::MemoryNonZero {
                    base: BaseReg::SimState,
                    offset: start_offset + start_in_chain as i32,
                    size,
                },
                true_bb: slow_target,
                false_bb: fast_target,
            };
            if c_idx == 0 {
                func.blocks[g0].insts[0] = inst;
            } else {
                let mut block = MBlock::new(extra_hot_ids[c_idx - 1]);
                block.push(inst);
                func.blocks.push(block);
                profile.block_counts.push(g0_count);
            }
        }

        // The hot spine now bypasses `chain[1..]` whenever flags are zero, so
        // subtract `g0_count` from their hotness so layout moves them to the
        // cold tail alongside `g0_cold`.
        for &bi in &chain[1..] {
            profile.block_counts[bi] = profile.block_counts[bi].saturating_sub(g0_count);
        }
    }

    eliminated
}

fn coalesce_s64_guard_chains_avx(
    func: &mut MFunction,
    plan: &SsaDestructionPlan,
    profile: &mut PgoProfile,
    flags: &Range<i32>,
) -> usize {
    let orig_len = func.blocks.len();
    let block_index: HashMap<BlockId, usize> = func
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.id, i))
        .collect();

    #[derive(Clone, Copy)]
    struct ColdS64Guard {
        offset: i32,
        next_bi: usize,
        next_id: BlockId,
    }

    let match_cold_s64 = |bi: usize, profile: &PgoProfile| -> Option<ColdS64Guard> {
        let block = &func.blocks[bi];
        if !block.phis.is_empty() || block.insts.len() != 1 {
            return None;
        }
        let MInst::BranchPred {
            predicate:
                BranchPredicate::MemoryNonZero {
                    base: BaseReg::SimState,
                    offset,
                    size: OpSize::S64,
                },
            true_bb,
            false_bb,
        } = block.insts[0]
        else {
            return None;
        };
        if offset < flags.start || offset.checked_add(8).is_none_or(|end| end > flags.end) {
            return None;
        }
        let &body_bi = block_index.get(&true_bb)?;
        let &next_bi = block_index.get(&false_bb)?;
        if body_bi == next_bi || body_bi == bi || next_bi == bi {
            return None;
        }
        // Coalesce guards whose body fires <= 0.25% of the time (covers zero
        // activity in post-warmup online sampling AND reset/boot-phase activity
        // in full-run offline AOT PGO while keeping >=99.75% fast-path skip).
        let guard_count = profile.block_counts[bi];
        if profile.block_counts[body_bi].saturating_mul(400) > guard_count {
            return None;
        }
        if plan
            .edge(block.id, false_bb)
            .is_some_and(|edge| edge.has_effective_copies())
            || plan
                .edge(block.id, true_bb)
                .is_some_and(|edge| edge.has_effective_copies())
        {
            return None;
        }
        Some(ColdS64Guard {
            offset,
            next_bi,
            next_id: false_bb,
        })
    };

    let mut consumed = vec![false; orig_len];
    let mut chains: Vec<(Vec<usize>, i32, BlockId)> = Vec::new();

    for g0 in 0..orig_len {
        if consumed[g0] || profile.block_counts[g0] == 0 {
            continue;
        }
        let Some(first) = match_cold_s64(g0, profile) else {
            continue;
        };
        let mut chain = vec![g0];
        let mut expected_off = first.offset.saturating_add(8);
        let mut cur_next_bi = first.next_bi;
        let mut cur_next_id = first.next_id;

        while chain.len() < 256
            && cur_next_bi != 0
            && !consumed[cur_next_bi]
            && !chain.contains(&cur_next_bi)
            && profile.block_counts[cur_next_bi] > 0
        {
            let Some(next) = match_cold_s64(cur_next_bi, profile) else {
                break;
            };
            if next.offset != expected_off {
                break;
            }
            chain.push(cur_next_bi);
            expected_off = expected_off.saturating_add(8);
            cur_next_bi = next.next_bi;
            cur_next_id = next.next_id;
        }

        // Only coalesce pairs of 8-byte guards (multiples of 16 bytes) so any
        // trailing odd S64 guard stays untouched in place.
        let even_len = chain.len() & !1;
        if even_len >= 2 {
            let exit_id = if even_len < chain.len() {
                func.blocks[chain[even_len]].id
            } else {
                cur_next_id
            };
            chain.truncate(even_len);
            for &bi in &chain {
                consumed[bi] = true;
            }
            chains.push((chain, first.offset, exit_id));
        }
    }

    if chains.is_empty() {
        return 0;
    }

    let mut next_block_id = func
        .blocks
        .iter()
        .map(|b| b.id.0)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .expect("BlockId space exhausted");
    let mut alloc_block_id = || {
        let id = BlockId(next_block_id);
        next_block_id = next_block_id.checked_add(1).expect("BlockId overflow");
        id
    };

    let mut eliminated = 0usize;
    for (chain, start_offset, exit_id) in chains {
        let g0 = chain[0];
        let g0_count = profile.block_counts[g0];

        // Decompose the contiguous S64 run (even length) into 64/48/32/16-byte
        // 128-bit AVX `MemoryRangeNonZero` checks (up to 1 cache line / branch).
        let mut chunks: Vec<(usize, u16)> = Vec::new();
        let mut pos = 0usize;
        while pos < chain.len() {
            let rem = chain.len() - pos;
            let width = if rem >= 8 {
                8
            } else if rem >= 6 {
                6
            } else if rem >= 4 {
                4
            } else {
                2
            };
            chunks.push((pos, (width * 8) as u16));
            pos += width;
        }
        if chunks.len() >= chain.len() {
            continue;
        }
        eliminated += chain.len() - chunks.len();

        let g0_cold_id = alloc_block_id();
        let mut g0_cold = func.blocks[g0].clone();
        g0_cold.id = g0_cold_id;
        func.blocks.push(g0_cold);
        profile.block_counts.push(0);

        let extra_hot_ids: Vec<BlockId> = (1..chunks.len()).map(|_| alloc_block_id()).collect();

        for (c_idx, &(start_in_chain, byte_len)) in chunks.iter().enumerate() {
            let slow_target = if start_in_chain == 0 {
                g0_cold_id
            } else {
                func.blocks[chain[start_in_chain]].id
            };
            let fast_target = if c_idx + 1 < chunks.len() {
                extra_hot_ids[c_idx]
            } else {
                exit_id
            };
            let inst = MInst::BranchPred {
                predicate: BranchPredicate::MemoryRangeNonZero {
                    base: BaseReg::SimState,
                    offset: start_offset + (start_in_chain * 8) as i32,
                    byte_len,
                },
                true_bb: slow_target,
                false_bb: fast_target,
            };
            if c_idx == 0 {
                func.blocks[g0].insts[0] = inst;
            } else {
                let mut block = MBlock::new(extra_hot_ids[c_idx - 1]);
                block.push(inst);
                func.blocks.push(block);
                profile.block_counts.push(g0_count);
            }
        }

        for &bi in &chain[1..] {
            profile.block_counts[bi] = profile.block_counts[bi].saturating_sub(g0_count);
        }
    }

    eliminated
}

struct PgoLayout {
    order: Vec<usize>,
    cold_split: Option<usize>,
    hot_blocks: usize,
    warm_blocks: usize,
    cold_blocks: usize,
}

/// Compute a 3-tier profile-guided Hot / Warm / Cold basic-block layout using
/// weighted Pettis-Hansen / ExtTSP chain merging.
///
/// - **Tier 0 (Super-Hot)**: Entry block `0` plus every block executing at
///   least `hot_pct%` of function entries (or `>= 0.05%` when `hot_pct == 0`).
///   Placed first, followed immediately by the hot epilogue and a 64-byte L1i
///   barrier (`cold_split`).
/// - **Tier 1 (Warm)**: Executed at least once during sampling, below the
///   super-hot threshold. Ordered with ExtTSP chain merging sorted
///   hottest-chain-first right after the 64-byte barrier so rare-but-active
///   paths never dilute Tier 0 L1i lines while keeping warm internal locality.
/// - **Tier 2 (Cold)**: Executed zero times during sampling, placed last in
///   original RPO order.
fn pgo_block_order(func: &MFunction, profile: &PgoProfile, hot_pct: u64) -> PgoLayout {
    let n = func.blocks.len();
    if n < 2 {
        return PgoLayout {
            order: (0..n).collect(),
            cold_split: None,
            hot_blocks: n,
            warm_blocks: 0,
            cold_blocks: 0,
        };
    }
    let ref_count = profile.reference_count();
    if ref_count == 0 {
        return PgoLayout {
            order: (0..n).collect(),
            cold_split: None,
            hot_blocks: n,
            warm_blocks: 0,
            cold_blocks: 0,
        };
    }

    let mut is_hot = vec![false; n];
    let mut is_warm = vec![false; n];
    is_hot[0] = true;
    for bi in 1..n {
        let c = profile.block_counts[bi];
        if c == 0 {
            continue;
        }
        let hot = if hot_pct == 0 {
            ref_count < 200 || c.saturating_mul(2000) >= ref_count
        } else {
            ref_count < 20 || c.saturating_mul(100) >= ref_count.saturating_mul(hot_pct)
        };
        if hot {
            is_hot[bi] = true;
        } else if ref_count < 2000 || c.saturating_mul(2000) >= ref_count {
            // Keep genuinely warm blocks (>= 0.05% of ref_count) in Tier 1;
            // demote ultra-rare reset/init blocks (< 0.05% in long full-run
            // AOT profiles) directly to Tier 2 (Cold) so they neither bloat
            // warm L1i/L2 locality nor slow ExtTSP chain merging.
            is_warm[bi] = true;
        }
    }

    let mut order = order_tier_exttsp(func, profile, &is_hot, Some(0));
    let hot_blocks = order.len();
    let warm_order = order_tier_exttsp(func, profile, &is_warm, None);
    let warm_blocks = warm_order.len();
    let cold_order: Vec<usize> = (0..n).filter(|&bi| !is_hot[bi] && !is_warm[bi]).collect();
    let cold_blocks = cold_order.len();

    let cold_split = (hot_blocks < n).then_some(hot_blocks);
    order.extend(warm_order);
    order.extend(cold_order);

    debug_assert_eq!(order.len(), n);
    debug_assert_eq!(order[0], 0);
    PgoLayout {
        order,
        cold_split,
        hot_blocks,
        warm_blocks,
        cold_blocks,
    }
}

fn order_tier_exttsp(
    func: &MFunction,
    profile: &PgoProfile,
    in_tier: &[bool],
    fixed_entry: Option<usize>,
) -> Vec<usize> {
    let n = func.blocks.len();
    let tier_count = in_tier.iter().filter(|&&b| b).count();
    if tier_count == 0 {
        return Vec::new();
    }
    if tier_count == 1 {
        return (0..n).filter(|&bi| in_tier[bi]).collect();
    }

    let (preds, succs) = build_cfg_adj(func);

    // Precompute intra-tier forward incoming edges per block (`u < v` in RPO).
    let mut fwd_preds: Vec<Vec<(usize, u64)>> = vec![Vec::new(); n];
    for u in 0..n {
        if !in_tier[u] {
            continue;
        }
        for &(v, w) in &profile.edge_weights[u] {
            if in_tier[v] && u < v && w > 0 {
                fwd_preds[v].push((u, w));
            }
        }
    }

    // Rule A (Local Triangle Preservation):
    // For a bi-modal triangle `u -> {a, b}` where `a` has single pred `u`,
    // unconditionally jumps to `b`, and `a` runs >= 20% of `u`'s entries,
    // keep `[u, a, b]` together instead of jumping out to `a` and back to `b`
    // across tens/hundreds of KiB.
    let mut forbid_merge = crate::HashSet::<(usize, usize)>::default();
    let mut boosted_merge = crate::HashSet::<(usize, usize)>::default();
    for u in 0..n {
        if !in_tier[u] || profile.edge_weights[u].len() != 2 {
            continue;
        }
        let cu = profile.block_counts[u];
        if cu == 0 {
            continue;
        }
        let (s0, w0) = profile.edge_weights[u][0];
        let (s1, w1) = profile.edge_weights[u][1];
        if !in_tier[s0] || !in_tier[s1] || s0 == s1 {
            continue;
        }
        for ((a, wa), (b, _)) in [((s0, w0), (s1, w1)), ((s1, w1), (s0, w0))] {
            if a > u
                && b > a
                && preds[a].len() == 1
                && succs[a].len() == 1
                && succs[a][0] == b
                && wa.saturating_mul(100) >= cu.saturating_mul(20)
            {
                forbid_merge.insert((u, b));
                boosted_merge.insert((u, a));
                boosted_merge.insert((a, b));
                break;
            }
        }
    }

    // Rule B (Local Diamond Preservation):
    // If a join block `v` has >= 2 significant forward hot predecessors (each
    // contributing >= 15% of `v`'s forward hot entries), forbid merging the
    // hotter predecessor(s) into `v` and let the least-hot significant
    // predecessor merge `[other, v]`. Combined with topological chain ordering,
    // `H -> {T(60%), F(40%)} -> J` lays out as `H -> T -> F -> J` in the same
    // L1i cache line with short 2-byte `rel8` branches instead of stranding `F`
    // hundreds of KiB away at the end of the function.
    for v in 0..n {
        if !in_tier[v] || Some(v) == fixed_entry || fwd_preds[v].len() < 2 {
            continue;
        }
        let total_in: u64 = fwd_preds[v].iter().map(|&(_, w)| w).sum();
        if total_in == 0 {
            continue;
        }
        let significant: Vec<(usize, u64)> = fwd_preds[v]
            .iter()
            .copied()
            .filter(|&(_, w)| w.saturating_mul(100) >= total_in.saturating_mul(15))
            .collect();
        if significant.len() >= 2 {
            // Keep the least-hot significant pred (tie-break: largest RPO idx)
            // eligible to fall through into `v`; forbid all hotter preds so
            // they don't swallow `v` and strand their sibling arm.
            let allowed = significant
                .iter()
                .copied()
                .min_by_key(|&(u, w)| (w, Reverse(u)))
                .expect("non-empty significant preds")
                .0;
            for &(u, _) in &significant {
                if u != allowed && !boosted_merge.contains(&(u, v)) {
                    forbid_merge.insert((u, v));
                }
            }
        }
    }

    // Build weighted intra-tier candidate edges for greedy chain merging.
    let mut edges: Vec<(u64, u64, usize, usize)> = Vec::new();
    for u in 0..n {
        if !in_tier[u] {
            continue;
        }
        let is_uncond = matches!(func.blocks[u].terminator(), Some(MInst::Jump { .. }));
        let cu = profile.block_counts[u];
        for &(v, w) in &profile.edge_weights[u] {
            if !in_tier[v] || u == v || Some(v) == fixed_entry || w == 0 {
                continue;
            }
            if forbid_merge.contains(&(u, v)) {
                continue;
            }
            let score = if boosted_merge.contains(&(u, v)) {
                cu.saturating_mul(12) / 10
            } else if is_uncond {
                w.saturating_mul(11) / 10
            } else if w.saturating_mul(2) > cu {
                w
            } else {
                w.saturating_mul(85) / 100
            };
            edges.push((score, w, u, v));
        }
    }

    edges.sort_unstable_by_key(|&(score, w, u, v)| {
        let forward = u8::from(v > u);
        (Reverse(score), Reverse(w), Reverse(forward), u, v)
    });

    let mut chain_of: Vec<usize> = (0..n).collect();
    let mut chains: Vec<Vec<usize>> = (0..n)
        .map(|bi| if in_tier[bi] { vec![bi] } else { Vec::new() })
        .collect();

    for &(_, _, u, v) in &edges {
        let cu = chain_of[u];
        let cv = chain_of[v];
        if cu == cv {
            continue;
        }
        if chains[cu].last() != Some(&u) || chains[cv].first() != Some(&v) {
            continue;
        }
        let tail = std::mem::take(&mut chains[cv]);
        for &b in &tail {
            chain_of[b] = cu;
        }
        chains[cu].extend(tail);
    }

    let heads: Vec<usize> = (0..n)
        .filter(|&bi| in_tier[bi] && !chains[bi].is_empty())
        .collect();
    let num_chains = heads.len();
    let mut head_to_cid = HashMap::default();
    let mut chain_peak = Vec::with_capacity(num_chains);
    let mut min_rpo = Vec::with_capacity(num_chains);
    for (cid, &head) in heads.iter().enumerate() {
        head_to_cid.insert(head, cid);
        let mut peak = 0u64;
        let mut rpo = usize::MAX;
        for &bi in &chains[head] {
            peak = peak.max(profile.block_counts[bi]);
            rpo = rpo.min(bi);
        }
        chain_peak.push(peak);
        min_rpo.push(rpo);
    }

    if let Some(entry_bi) = fixed_entry {
        // Tier 0 (Super-Hot): Topological RPO-preserving DAG placement!
        // Only edges with `min_rpo[cu] < min_rpo[cv]` form dependencies,
        // guaranteeing an acyclic DAG that keeps settle partitions streaming
        // monotonically forward for L1i hardware prefetchers while placing
        // bi-modal diamond arms immediately adjacent to their parent and join.
        let mut fwd_adj: Vec<Vec<(usize, u64)>> = vec![Vec::new(); num_chains];
        let mut in_deg = vec![0usize; num_chains];
        for u in 0..n {
            if !in_tier[u] {
                continue;
            }
            let cu = head_to_cid[&chain_of[u]];
            for &(v, w) in &profile.edge_weights[u] {
                if !in_tier[v] || w == 0 {
                    continue;
                }
                let cv = head_to_cid[&chain_of[v]];
                if cu == cv || min_rpo[cu] >= min_rpo[cv] {
                    continue;
                }
                if let Some(entry) = fwd_adj[cu].iter_mut().find(|(dst, _)| *dst == cv) {
                    entry.1 = entry.1.saturating_add(w);
                } else {
                    fwd_adj[cu].push((cv, w));
                    in_deg[cv] += 1;
                }
            }
        }

        let mut placed_chain = vec![false; num_chains];
        let mut order = Vec::with_capacity(tier_count);
        let mut current_cid = head_to_cid[&chain_of[entry_bi]];

        for step in 0..num_chains {
            placed_chain[current_cid] = true;
            order.extend_from_slice(&chains[heads[current_cid]]);
            if step + 1 == num_chains {
                break;
            }
            for &(dst, _) in &fwd_adj[current_cid] {
                in_deg[dst] = in_deg[dst].saturating_sub(1);
            }
            // Prefer a ready direct forward successor of `current_cid` (keeps
            // `[H, T]` immediately followed by `[F, J]`); otherwise pick the
            // earliest ready chain in RPO order to preserve forward streaming.
            let mut best_direct: Option<(u64, Reverse<usize>, usize)> = None;
            for &(dst, w) in &fwd_adj[current_cid] {
                if !placed_chain[dst] && in_deg[dst] == 0 {
                    let cand = (w, Reverse(min_rpo[dst]), dst);
                    if best_direct.is_none_or(|b| cand > b) {
                        best_direct = Some(cand);
                    }
                }
            }
            current_cid = if let Some((_, _, dst)) = best_direct {
                dst
            } else {
                (0..num_chains)
                    .filter(|&cid| !placed_chain[cid] && in_deg[cid] == 0)
                    .min_by_key(|&cid| min_rpo[cid])
                    .expect("acyclic forward chain DAG has ready node")
            };
        }
        return order;
    }

    // Tier 1 (Warm): Sort hottest warm chains closest to the 64-byte barrier,
    // preferring direct chain successors for warm-path internal locality.
    let mut chain_adj: Vec<Vec<(usize, u64)>> = vec![Vec::new(); num_chains];
    for u in 0..n {
        if !in_tier[u] {
            continue;
        }
        let cu = head_to_cid[&chain_of[u]];
        for &(v, w) in &profile.edge_weights[u] {
            if !in_tier[v] || w == 0 {
                continue;
            }
            let cv = head_to_cid[&chain_of[v]];
            if cu == cv {
                continue;
            }
            if let Some(entry) = chain_adj[cu].iter_mut().find(|(dst, _)| *dst == cv) {
                entry.1 = entry.1.saturating_add(w);
            } else {
                chain_adj[cu].push((cv, w));
            }
        }
    }

    let mut placed_chain = vec![false; num_chains];
    let mut placed_affinity = vec![0u64; num_chains];
    let mut order = Vec::with_capacity(tier_count);
    let mut current_cid = (0..num_chains)
        .max_by_key(|&cid| (chain_peak[cid], Reverse(min_rpo[cid])))
        .expect("non-empty warm tier");

    for step in 0..num_chains {
        placed_chain[current_cid] = true;
        order.extend_from_slice(&chains[heads[current_cid]]);
        if step + 1 == num_chains {
            break;
        }
        for &(dst, w) in &chain_adj[current_cid] {
            if !placed_chain[dst] {
                placed_affinity[dst] = placed_affinity[dst].saturating_add(w);
            }
        }
        let mut best_cid = None;
        let mut best_key = (0u64, 0u64, Reverse(usize::MAX));
        for cid in 0..num_chains {
            if placed_chain[cid] {
                continue;
            }
            let direct = chain_adj[current_cid]
                .iter()
                .find(|&&(dst, _)| dst == cid)
                .map_or(0, |&(_, w)| w);
            let score = placed_affinity[cid].saturating_add(direct.saturating_mul(2));
            let key = (score, chain_peak[cid], Reverse(min_rpo[cid]));
            if best_cid.is_none() || key > best_key {
                best_cid = Some(cid);
                best_key = key;
            }
        }
        current_cid = best_cid.expect("unplaced warm chain");
    }

    order
}

const CALLER_SAVED_SCRATCH: &[PhysReg] = &[
    PhysReg::RAX,
    PhysReg::RCX,
    PhysReg::RDX,
    PhysReg::RSI,
    PhysReg::RDI,
    PhysReg::R8,
    PhysReg::R9,
    PhysReg::R10,
    PhysReg::R11,
];

#[inline]
fn phys_bit(reg: PhysReg) -> u16 {
    1u16 << (reg as u8)
}

fn pick_dead_caller_saved(forbidden_mask: u16, frame_reg: Option<PhysReg>) -> Option<PhysReg> {
    let blocked = forbidden_mask | frame_reg.map_or(0, phys_bit);
    CALLER_SAVED_SCRATCH
        .iter()
        .copied()
        .find(|&r| (blocked & phys_bit(r)) == 0)
}

/// Compute exact conservative backward physical-register liveness (`live_in[bi]`)
/// across `func`, accounting for `AssignmentMap`, instruction clobbers, and
/// `SsaDestructionPlan` edge-copy rows.
fn compute_phys_reg_liveness(
    func: &MFunction,
    assignment: &AssignmentMap,
    plan: &SsaDestructionPlan,
    succs: &[Vec<usize>],
) -> Vec<u16> {
    let n = func.blocks.len();
    let mut use_mask = vec![0u16; n];
    let mut def_mask = vec![0u16; n];

    for (bi, block) in func.blocks.iter().enumerate() {
        let mut defined = 0u16;
        let mut used = 0u16;
        for inst in &block.insts {
            for v in inst.uses() {
                if let Some(r) = assignment.get(v) {
                    let bit = phys_bit(r);
                    if (defined & bit) == 0 {
                        used |= bit;
                    }
                }
            }
            if let Some(v) = inst.def()
                && let Some(r) = assignment.get(v)
            {
                defined |= phys_bit(r);
            }
            for &r in clobbers(inst) {
                defined |= phys_bit(r);
            }
        }
        use_mask[bi] = used;
        def_mask[bi] = defined;
    }

    let mut live_in = use_mask.clone();
    loop {
        let mut changed = false;
        for bi in (0..n).rev() {
            let mut live_out = 0u16;
            let src_id = func.blocks[bi].id;
            for &succ_bi in &succs[bi] {
                let dst_id = func.blocks[succ_bi].id;
                let mut edge_live = live_in[succ_bi];
                if let Some(edge) = plan.edge(src_id, dst_id) {
                    let mut e_use = 0u16;
                    let mut e_def = 0u16;
                    for row in &edge.rows {
                        if let ParallelCopySource::Register(r) = row.source {
                            e_use |= phys_bit(r);
                        }
                        if let ParallelCopyDestination::Register(r) = row.destination {
                            e_def |= phys_bit(r);
                        }
                    }
                    edge_live = (edge_live & !e_def) | e_use;
                }
                live_out |= edge_live;
            }
            let new_in = use_mask[bi] | (live_out & !def_mask[bi]);
            if new_in != live_in[bi] {
                live_in[bi] = new_in;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    live_in
}

fn is_all_ones_flag_const(size: OpSize, val: u64) -> bool {
    match size {
        OpSize::S8 => val == 0x01,
        OpSize::S16 => val == 0x0101,
        OpSize::S32 => val == 0x0101_0101,
        OpSize::S64 => val == 0x0101_0101_0101_0101,
    }
}

/// Phase 2A: Eliminate hot unpredictable settle-flag publication branches
/// (`15%..85%` taken) by lowering pure flag-writing triangle arms (`0x01`,
/// `0x0101`, `0x01010101`, `0x0101010101010101`) into branchless
/// [`MInst::BranchlessFlagPublish`].
pub(crate) fn eliminate_unpred_flag_publications(
    func: &mut MFunction,
    assignment: &mut AssignmentMap,
    plan: &SsaDestructionPlan,
    profile: &mut PgoProfile,
) -> usize {
    let Some(flags) = func.settle_flags.clone() else {
        return 0;
    };
    let entry = profile.reference_count();
    if entry == 0 || func.blocks.len() < 3 {
        return 0;
    }

    let is_flag = |base: BaseReg, offset: i32, size: OpSize| -> bool {
        base == BaseReg::SimState
            && offset >= flags.start
            && offset
                .checked_add(size.bytes() as i32)
                .is_some_and(|end| end <= flags.end)
    };

    let (preds, succs) = build_cfg_adj(func);
    let live_in = compute_phys_reg_liveness(func, assignment, plan, &succs);
    let frame_reg = frame_register(func);
    let block_index: HashMap<BlockId, usize> = func
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.id, i))
        .collect();

    let mut eliminated = 0usize;
    let mut consumed = vec![false; func.blocks.len()];

    for u in 0..func.blocks.len() {
        if consumed[u] {
            continue;
        }
        let cu = profile.block_counts[u];
        if cu.saturating_mul(100) < entry.saturating_mul(5) {
            continue;
        }
        if profile.edge_weights[u].len() != 2 {
            continue;
        }
        let wt = profile.edge_weights[u][0].1;
        let wf = profile.edge_weights[u][1].1;
        if wt.min(wf).saturating_mul(100) < cu.saturating_mul(15) {
            continue;
        }

        let (cond, predicate, true_bb, false_bb) = match func.blocks[u].terminator() {
            Some(&MInst::Branch {
                cond,
                true_bb,
                false_bb,
            }) => (Some(cond), None, true_bb, false_bb),
            Some(&MInst::BranchPred {
                predicate,
                true_bb,
                false_bb,
            }) => {
                // Never rewrite settle-flag guard tests or AVX range guards.
                if matches!(predicate, BranchPredicate::MemoryRangeNonZero { .. })
                    || matches!(
                        predicate,
                        BranchPredicate::MemoryNonZero { base, offset, size } if is_flag(base, offset, size)
                    )
                {
                    continue;
                }
                (None, Some(predicate), true_bb, false_bb)
            }
            _ => continue,
        };
        if true_bb == false_bb {
            continue;
        }
        let (Some(&t_bi), Some(&f_bi)) = (block_index.get(&true_bb), block_index.get(&false_bb))
        else {
            continue;
        };

        let u_id = func.blocks[u].id;
        let mut chosen = None;
        for (arm_bi, arm_id, join_bi, join_id, invert) in [
            (t_bi, true_bb, f_bi, false_bb, false),
            (f_bi, false_bb, t_bi, true_bb, true),
        ] {
            if consumed[arm_bi] || arm_bi == u || join_bi == u || arm_bi == join_bi {
                continue;
            }
            if preds[arm_bi].len() != 1 || !func.blocks[arm_bi].phis.is_empty() {
                continue;
            }
            if !matches!(
                func.blocks[arm_bi].terminator(),
                Some(MInst::Jump { target }) if *target == join_id
            ) {
                continue;
            }
            if plan
                .edge(u_id, arm_id)
                .is_some_and(|e| e.has_effective_copies())
                || plan
                    .edge(arm_id, join_id)
                    .is_some_and(|e| e.has_effective_copies())
                || plan
                    .edge(u_id, join_id)
                    .is_some_and(|e| e.has_effective_copies())
            {
                continue;
            }

            let arm = &func.blocks[arm_bi];
            if arm.insts.len() < 2 || arm.insts.len() > 20 {
                continue;
            }

            let mut loaded_consts: HashMap<crate::native::mir::VReg, u64> = HashMap::default();
            let mut targets: Vec<(i32, OpSize)> = Vec::new();
            let mut rmw_ops = 0usize;
            let mut ok = true;
            for inst in &arm.insts[..arm.insts.len() - 1] {
                match *inst {
                    MInst::StoreImm {
                        base,
                        offset,
                        size,
                        imm,
                    }
                    | MInst::OrStoreImm {
                        base,
                        offset,
                        size,
                        imm,
                    } if is_flag(base, offset, size) && is_all_ones_flag_const(size, imm) => {
                        targets.push((offset, size));
                        rmw_ops += if size == OpSize::S64 { 2 } else { 1 };
                    }
                    MInst::LoadImm { dst, value } => {
                        let Some(r) = assignment.get(dst) else {
                            ok = false;
                            break;
                        };
                        if (live_in[join_bi] & phys_bit(r)) != 0 {
                            ok = false;
                            break;
                        }
                        loaded_consts.insert(dst, value);
                    }
                    MInst::Store {
                        base,
                        offset,
                        src,
                        size,
                    } if is_flag(base, offset, size)
                        && loaded_consts
                            .get(&src)
                            .is_some_and(|&v| is_all_ones_flag_const(size, v)) =>
                    {
                        targets.push((offset, size));
                        rmw_ops += if size == OpSize::S64 { 2 } else { 1 };
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok || targets.is_empty() || rmw_ops > 12 {
                continue;
            }
            let Some(scratch_preg) = pick_dead_caller_saved(live_in[join_bi], frame_reg) else {
                continue;
            };
            chosen = Some((arm_bi, join_id, invert, scratch_preg, targets));
            break;
        }

        let Some((arm_bi, join_id, invert, scratch_preg, targets)) = chosen else {
            continue;
        };

        let scratch_vreg = func.vregs.alloc();
        assignment.map.insert(scratch_vreg, scratch_preg);

        let block = &mut func.blocks[u];
        block.insts.pop(); // remove original Branch/BranchPred
        block.insts.push(MInst::BranchlessFlagPublish {
            cond,
            predicate,
            invert,
            scratch: scratch_vreg,
            targets: targets.into_boxed_slice(),
        });
        block.insts.push(MInst::Jump { target: join_id });

        func.blocks[arm_bi].insts = vec![MInst::Jump { target: join_id }];
        profile.block_counts[arm_bi] = 0;
        consumed[u] = true;
        consumed[arm_bi] = true;
        eliminated += 1;
    }

    if eliminated > 0 {
        let (new_preds, _) = build_cfg_adj(func);
        profile.edge_weights = compute_edge_weights(func, &new_preds, &profile.block_counts);
    }
    eliminated
}

fn is_pure_cmov_alu_inst(inst: &MInst) -> bool {
    matches!(
        inst,
        MInst::Mov { .. }
            | MInst::Mov32 { .. }
            | MInst::LoadImm { .. }
            | MInst::Add { .. }
            | MInst::Add32 { .. }
            | MInst::Sub { .. }
            | MInst::Sub32 { .. }
            | MInst::Mul { .. }
            | MInst::Mul32 { .. }
            | MInst::And { .. }
            | MInst::And32 { .. }
            | MInst::Or { .. }
            | MInst::Or32 { .. }
            | MInst::Xor { .. }
            | MInst::Xor32 { .. }
            | MInst::AndImm { .. }
            | MInst::AndImm32 { .. }
            | MInst::OrImm { .. }
            | MInst::XorImm { .. }
            | MInst::XorImm32 { .. }
            | MInst::ShrImm { .. }
            | MInst::ShlImm { .. }
            | MInst::SarImm { .. }
            | MInst::MulImm { .. }
            | MInst::MulImm32 { .. }
            | MInst::AddImm { .. }
            | MInst::SubImm { .. }
            | MInst::BitNot { .. }
            | MInst::Neg { .. }
            | MInst::Popcnt { .. }
            | MInst::Cmp { .. }
            | MInst::CmpImm { .. }
            | MInst::Bsf { .. }
            | MInst::Bsr { .. }
            | MInst::BsrOr { .. }
            | MInst::Pext { .. }
            | MInst::Pdep { .. }
    )
}

/// Phase 2B: Eliminate hot unpredictable pure-ALU diamonds (`15%..85%` taken)
/// where one arm produces a constant and the other arm computes a short pure
/// GPR expression (`1..=5` ALU ops), lowering either:
/// - `if cond != 0 { -cond } else { 0 }` -> single branchless `Neg`, or
/// - general pure diamond -> branchless `Select` / `CmpSelect` / `CmpImmSelect`.
pub(crate) fn eliminate_unpred_cmov_diamonds(
    func: &mut MFunction,
    assignment: &mut AssignmentMap,
    plan: &SsaDestructionPlan,
    profile: &mut PgoProfile,
) -> usize {
    let entry = profile.reference_count();
    if entry == 0 || func.blocks.len() < 4 {
        return 0;
    }

    let (preds, succs) = build_cfg_adj(func);
    let live_in = compute_phys_reg_liveness(func, assignment, plan, &succs);
    let frame_reg = frame_register(func);
    let block_index: HashMap<BlockId, usize> = func
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.id, i))
        .collect();

    let mut eliminated = 0usize;
    let mut consumed = vec![false; func.blocks.len()];

    for u in 0..func.blocks.len() {
        if consumed[u] {
            continue;
        }
        let cu = profile.block_counts[u];
        if cu.saturating_mul(100) < entry.saturating_mul(5) {
            continue;
        }
        if profile.edge_weights[u].len() != 2 {
            continue;
        }
        let wt = profile.edge_weights[u][0].1;
        let wf = profile.edge_weights[u][1].1;
        if wt.min(wf).saturating_mul(100) < cu.saturating_mul(15) {
            continue;
        }

        enum DiamondCond {
            Bool(crate::native::mir::VReg),
            Cmp {
                lhs: crate::native::mir::VReg,
                rhs: crate::native::mir::VReg,
                kind: crate::native::mir::CmpKind,
            },
            CmpImm {
                lhs: crate::native::mir::VReg,
                imm: i32,
                kind: crate::native::mir::CmpKind,
            },
        }

        let (dcond, true_bb, false_bb) = match func.blocks[u].terminator() {
            Some(&MInst::Branch {
                cond,
                true_bb,
                false_bb,
            }) => (DiamondCond::Bool(cond), true_bb, false_bb),
            Some(&MInst::BranchPred {
                predicate: BranchPredicate::Compare { lhs, rhs, kind },
                true_bb,
                false_bb,
            }) => (DiamondCond::Cmp { lhs, rhs, kind }, true_bb, false_bb),
            Some(&MInst::BranchPred {
                predicate: BranchPredicate::CompareImm { lhs, imm, kind },
                true_bb,
                false_bb,
            }) => (DiamondCond::CmpImm { lhs, imm, kind }, true_bb, false_bb),
            _ => continue,
        };
        if true_bb == false_bb {
            continue;
        }
        let (Some(&t_bi), Some(&f_bi)) = (block_index.get(&true_bb), block_index.get(&false_bb))
        else {
            continue;
        };
        if consumed[t_bi] || consumed[f_bi] || t_bi == u || f_bi == u || t_bi == f_bi {
            continue;
        }
        if preds[t_bi].len() != 1
            || preds[f_bi].len() != 1
            || !func.blocks[t_bi].phis.is_empty()
            || !func.blocks[f_bi].phis.is_empty()
        {
            continue;
        }
        let Some(&MInst::Jump { target: j_t }) = func.blocks[t_bi].terminator() else {
            continue;
        };
        let Some(&MInst::Jump { target: j_f }) = func.blocks[f_bi].terminator() else {
            continue;
        };
        if j_t != j_f {
            continue;
        }
        let join_id = j_t;
        let Some(&join_bi) = block_index.get(&join_id) else {
            continue;
        };
        if join_bi == u || join_bi == t_bi || join_bi == f_bi {
            continue;
        }
        let u_id = func.blocks[u].id;
        if plan
            .edge(u_id, true_bb)
            .is_some_and(|e| e.has_effective_copies())
            || plan
                .edge(u_id, false_bb)
                .is_some_and(|e| e.has_effective_copies())
            || plan.edge(u_id, join_id).is_some()
        {
            continue;
        }

        // Inspect phi edge copies on `t_bi -> join_id` and `f_bi -> join_id`.
        // Require exactly one differing register phi destination (any extra
        // rows must be identical pass-through identity copies on both arms).
        let (Some(edge_t), Some(edge_f)) =
            (plan.edge(true_bb, join_id), plan.edge(false_bb, join_id))
        else {
            continue;
        };
        if edge_t.rows.len() != edge_f.rows.len() || edge_t.rows.is_empty() {
            continue;
        }
        let mut phi_dst_reg: Option<PhysReg> = None;
        let mut phi_src_t: Option<ParallelCopySource> = None;
        let mut phi_src_f: Option<ParallelCopySource> = None;
        let mut edges_ok = true;
        for row_t in &edge_t.rows {
            let Some(row_f) = edge_f
                .rows
                .iter()
                .find(|r| r.phi_destination == row_t.phi_destination)
            else {
                edges_ok = false;
                break;
            };
            if row_t.destination != row_f.destination {
                edges_ok = false;
                break;
            }
            if row_t.source_value == row_f.source_value
                && row_t.source == row_f.source
                && matches!(
                    (row_t.destination, row_t.source),
                    (
                        ParallelCopyDestination::Register(d),
                        ParallelCopySource::Register(s)
                    ) if d == s
                )
            {
                continue;
            }
            let ParallelCopyDestination::Register(dst_r) = row_t.destination else {
                edges_ok = false;
                break;
            };
            if phi_dst_reg.is_some() {
                edges_ok = false;
                break;
            }
            phi_dst_reg = Some(dst_r);
            phi_src_t = Some(row_t.source);
            phi_src_f = Some(row_f.source);
        }
        let (Some(r_dst), Some(src_t), Some(src_f)) = (phi_dst_reg, phi_src_t, phi_src_f) else {
            continue;
        };
        if !edges_ok {
            continue;
        }

        // Helper: extract constant value produced by a trivial const arm.
        let extract_const_arm = |arm_bi: usize, phi_src: ParallelCopySource| -> Option<u64> {
            let insts = &func.blocks[arm_bi].insts;
            match (insts.len(), phi_src) {
                (1, ParallelCopySource::Immediate(v)) => Some(v),
                (2, ParallelCopySource::Register(r)) => {
                    if let MInst::LoadImm { dst, value } = insts[0]
                        && assignment.get(dst) == Some(r)
                    {
                        Some(value)
                    } else {
                        None
                    }
                }
                _ => None,
            }
        };

        // Try either orientation: (comp = T, const = F) or (comp = F, const = T).
        let mut selected = None;
        for (comp_bi, comp_src, const_bi, const_src, comp_is_true) in [
            (t_bi, src_t, f_bi, src_f, true),
            (f_bi, src_f, t_bi, src_t, false),
        ] {
            let Some(const_val) = extract_const_arm(const_bi, const_src) else {
                continue;
            };
            let ParallelCopySource::Register(r_comp) = comp_src else {
                continue;
            };
            let comp_insts = &func.blocks[comp_bi].insts;
            if comp_insts.len() < 2 || comp_insts.len() > 6 {
                continue;
            }
            let body = &comp_insts[..comp_insts.len() - 1];
            if !body.iter().all(is_pure_cmov_alu_inst) {
                continue;
            }
            let Some(comp_last_def) = body.last().and_then(MInst::def) else {
                continue;
            };
            if assignment.get(comp_last_def) != Some(r_comp) {
                continue;
            }
            let mut comp_written = 0u16;
            let mut all_assigned = true;
            for inst in body {
                if let Some(d) = inst.def() {
                    if let Some(r) = assignment.get(d) {
                        comp_written |= phys_bit(r);
                    } else {
                        all_assigned = false;
                        break;
                    }
                }
                for &r in clobbers(inst) {
                    comp_written |= phys_bit(r);
                }
            }
            if !all_assigned {
                continue;
            }
            let pass_through_live = live_in[join_bi] & !phys_bit(r_dst);
            if (comp_written & pass_through_live) != 0 {
                continue;
            }
            selected = Some((
                comp_bi,
                comp_last_def,
                r_comp,
                comp_written,
                const_val,
                comp_is_true,
            ));
            break;
        }
        let Some((comp_bi, comp_last_def, r_comp, comp_written, const_val, comp_is_true)) =
            selected
        else {
            continue;
        };

        // Fast-path: `if cond != 0 { -cond } else { 0 }` -> single `Neg` since `-0 == 0`!
        if comp_is_true
            && const_val == 0
            && func.blocks[comp_bi].insts.len() == 2
            && let (DiamondCond::Bool(cond_v), MInst::Neg { src: neg_src, .. }) =
                (&dcond, &func.blocks[comp_bi].insts[0])
            && assignment.get(*neg_src) == assignment.get(*cond_v)
        {
            let dst_v = func.vregs.alloc();
            assignment.map.insert(dst_v, r_dst);
            let block = &mut func.blocks[u];
            block.insts.pop();
            block.insts.push(MInst::Neg {
                dst: dst_v,
                src: *cond_v,
            });
            block.insts.push(MInst::Jump { target: join_id });
            func.blocks[t_bi].insts = vec![MInst::Jump { target: join_id }];
            func.blocks[f_bi].insts = vec![MInst::Jump { target: join_id }];
            profile.block_counts[t_bi] = 0;
            profile.block_counts[f_bi] = 0;
            consumed[u] = true;
            consumed[t_bi] = true;
            consumed[f_bi] = true;
            eliminated += 1;
            continue;
        }

        // General CMOV diamond: if `comp_arm` overwrites any condition
        // register(s), save them into free caller-saved GPR(s) before running
        // `comp_arm`, then materialize `const_val` into another free GPR.
        let orig_pred_regs = match dcond {
            DiamondCond::Bool(c) => match assignment.get(c) {
                Some(r) => phys_bit(r),
                None => continue,
            },
            DiamondCond::Cmp { lhs, rhs, .. } => match (assignment.get(lhs), assignment.get(rhs)) {
                (Some(rl), Some(rr)) => phys_bit(rl) | phys_bit(rr),
                _ => continue,
            },
            DiamondCond::CmpImm { lhs, .. } => match assignment.get(lhs) {
                Some(rl) => phys_bit(rl),
                None => continue,
            },
        };
        let mut comp_read = 0u16;
        for inst in &func.blocks[comp_bi].insts[..func.blocks[comp_bi].insts.len() - 1] {
            for v in inst.uses() {
                if let Some(r) = assignment.get(v) {
                    comp_read |= phys_bit(r);
                }
            }
        }
        let mut saved_moves: Vec<MInst> = Vec::new();
        let mut reserved_cond_saves = 0u16;
        let save_if_clobbered = |v: crate::native::mir::VReg,
                                 func: &mut MFunction,
                                 assignment: &mut AssignmentMap,
                                 reserved: &mut u16,
                                 moves: &mut Vec<MInst>|
         -> Option<crate::native::mir::VReg> {
            let r = assignment.get(v)?;
            if (comp_written & phys_bit(r)) == 0 {
                return Some(v);
            }
            let blocked = live_in[join_bi]
                | comp_written
                | comp_read
                | orig_pred_regs
                | phys_bit(r_comp)
                | phys_bit(r_dst)
                | *reserved;
            let save_reg = pick_dead_caller_saved(blocked, frame_reg)?;
            *reserved |= phys_bit(save_reg);
            let save_v = func.vregs.alloc();
            assignment.map.insert(save_v, save_reg);
            moves.push(MInst::Mov {
                dst: save_v,
                src: v,
            });
            Some(save_v)
        };

        let resolved_cond = match dcond {
            DiamondCond::Bool(c) => {
                let Some(c2) = save_if_clobbered(
                    c,
                    func,
                    assignment,
                    &mut reserved_cond_saves,
                    &mut saved_moves,
                ) else {
                    continue;
                };
                DiamondCond::Bool(c2)
            }
            DiamondCond::Cmp { lhs, rhs, kind } => {
                let Some(l2) = save_if_clobbered(
                    lhs,
                    func,
                    assignment,
                    &mut reserved_cond_saves,
                    &mut saved_moves,
                ) else {
                    continue;
                };
                let Some(r2) = save_if_clobbered(
                    rhs,
                    func,
                    assignment,
                    &mut reserved_cond_saves,
                    &mut saved_moves,
                ) else {
                    continue;
                };
                DiamondCond::Cmp {
                    lhs: l2,
                    rhs: r2,
                    kind,
                }
            }
            DiamondCond::CmpImm { lhs, imm, kind } => {
                let Some(l2) = save_if_clobbered(
                    lhs,
                    func,
                    assignment,
                    &mut reserved_cond_saves,
                    &mut saved_moves,
                ) else {
                    continue;
                };
                DiamondCond::CmpImm { lhs: l2, imm, kind }
            }
        };

        let pred_regs = match resolved_cond {
            DiamondCond::Bool(c) => match assignment.get(c) {
                Some(r) => phys_bit(r),
                None => continue,
            },
            DiamondCond::Cmp { lhs, rhs, .. } => match (assignment.get(lhs), assignment.get(rhs)) {
                (Some(rl), Some(rr)) => phys_bit(rl) | phys_bit(rr),
                _ => continue,
            },
            DiamondCond::CmpImm { lhs, .. } => match assignment.get(lhs) {
                Some(rl) => phys_bit(rl),
                None => continue,
            },
        };
        let forbidden =
            live_in[join_bi] | pred_regs | reserved_cond_saves | phys_bit(r_comp) | phys_bit(r_dst);
        let Some(r_const_tmp) = pick_dead_caller_saved(forbidden, frame_reg) else {
            continue;
        };

        let mut moved_body = func.blocks[comp_bi].insts.clone();
        moved_body.pop(); // drop Jump(join_id)

        let v_const_tmp = func.vregs.alloc();
        assignment.map.insert(v_const_tmp, r_const_tmp);
        let v_dst = func.vregs.alloc();
        assignment.map.insert(v_dst, r_dst);

        let (true_val, false_val) = if comp_is_true {
            (comp_last_def, v_const_tmp)
        } else {
            (v_const_tmp, comp_last_def)
        };
        let select_inst = match resolved_cond {
            DiamondCond::Bool(cond) => MInst::Select {
                dst: v_dst,
                cond,
                true_val,
                false_val,
            },
            DiamondCond::Cmp { lhs, rhs, kind } => MInst::CmpSelect {
                dst: v_dst,
                lhs,
                rhs,
                kind,
                true_val,
                false_val,
            },
            DiamondCond::CmpImm { lhs, imm, kind } => MInst::CmpImmSelect {
                dst: v_dst,
                lhs,
                imm,
                kind,
                true_val,
                false_val,
            },
        };

        let block = &mut func.blocks[u];
        block.insts.pop(); // remove original Branch/BranchPred
        block.insts.extend(saved_moves);
        block.insts.extend(moved_body);
        block.insts.push(MInst::LoadImm {
            dst: v_const_tmp,
            value: const_val,
        });
        block.insts.push(select_inst);
        block.insts.push(MInst::Jump { target: join_id });

        func.blocks[t_bi].insts = vec![MInst::Jump { target: join_id }];
        func.blocks[f_bi].insts = vec![MInst::Jump { target: join_id }];
        profile.block_counts[t_bi] = 0;
        profile.block_counts[f_bi] = 0;
        consumed[u] = true;
        consumed[t_bi] = true;
        consumed[f_bi] = true;
        eliminated += 1;
    }

    if eliminated > 0 {
        let (new_preds, _) = build_cfg_adj(func);
        profile.edge_weights = compute_edge_weights(func, &new_preds, &profile.block_counts);
    }
    eliminated
}

#[derive(Clone, Copy, Default)]
struct UnpredBreakdown {
    total: usize,
    cmov_diamonds: usize,
    pub_only: usize,
    store_and_pub: usize,
    single_store: usize,
    settle_guard: usize,
}

/// Classify remaining hot unpredictable 2-way branches (15%–85% taken) by CFG
/// shape and side-effect pattern for `CELOX_PGO_REPORT=1` diagnostics.
fn analyze_unpredictable_branches(func: &MFunction, profile: &PgoProfile) -> UnpredBreakdown {
    let mut out = UnpredBreakdown::default();
    let entry = profile.entry_count();
    if entry == 0 {
        return out;
    }
    let flags = func.settle_flags.clone();
    let is_flag = |base: BaseReg, offset: i32, size: OpSize| -> bool {
        base == BaseReg::SimState
            && flags.as_ref().is_some_and(|r| {
                offset >= r.start && offset.saturating_add(size.bytes() as i32) <= r.end
            })
    };
    let (preds, _) = build_cfg_adj(func);
    let block_index: HashMap<BlockId, usize> = func
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.id, i))
        .collect();

    let is_side_effect_free_arm = |bi: usize| -> Option<BlockId> {
        let block = &func.blocks[bi];
        if preds[bi].len() != 1 || !block.phis.is_empty() || block.insts.len() > 9 {
            return None;
        }
        let Some(MInst::Jump { target }) = block.terminator() else {
            return None;
        };
        let has_side_effect = block.insts[..block.insts.len() - 1].iter().any(|inst| {
            matches!(
                inst,
                MInst::Store { .. }
                    | MInst::StoreImm { .. }
                    | MInst::AndStoreImm { .. }
                    | MInst::OrStoreImm { .. }
                    | MInst::OrStore { .. }
                    | MInst::StoreIndexed { .. }
                    | MInst::OrStoreIndexed { .. }
                    | MInst::LoadIndexed { .. }
                    | MInst::CallExtern { .. }
                    | MInst::MemCopy { .. }
                    | MInst::MemFill { .. }
                    | MInst::UDiv { .. }
                    | MInst::URem { .. }
                    | MInst::SDiv { .. }
                    | MInst::SRem { .. }
                    | MInst::Return
                    | MInst::ReturnError { .. }
            )
        });
        if has_side_effect {
            return None;
        }
        Some(*target)
    };

    for (u, block) in func.blocks.iter().enumerate() {
        let cu = profile.block_counts[u];
        if cu.saturating_mul(100) < entry.saturating_mul(5) {
            continue;
        }
        let (true_bb, false_bb, is_guard_pred) = match block.terminator() {
            Some(MInst::Branch {
                true_bb, false_bb, ..
            }) => (*true_bb, *false_bb, false),
            Some(MInst::BranchPred {
                predicate,
                true_bb,
                false_bb,
            }) => {
                let guard = matches!(
                    *predicate,
                    BranchPredicate::MemoryNonZero { base, offset, size } if is_flag(base, offset, size)
                );
                (*true_bb, *false_bb, guard)
            }
            _ => continue,
        };
        if true_bb == false_bb || profile.edge_weights[u].len() != 2 {
            continue;
        }
        let wt = profile.edge_weights[u][0].1;
        let wf = profile.edge_weights[u][1].1;
        if wt.min(wf).saturating_mul(100) < cu.saturating_mul(15) {
            continue;
        }
        out.total += 1;
        if is_guard_pred {
            out.settle_guard += 1;
            continue;
        }

        let (Some(&t_bi), Some(&f_bi)) = (block_index.get(&true_bb), block_index.get(&false_bb))
        else {
            continue;
        };

        let mut matched_store = false;
        for (arm_bi, other_id) in [(t_bi, false_bb), (f_bi, true_bb)] {
            let arm = &func.blocks[arm_bi];
            if preds[arm_bi].len() != 1
                || !arm.phis.is_empty()
                || arm.insts.len() > 16
                || !matches!(arm.terminator(), Some(MInst::Jump { target }) if *target == other_id)
            {
                continue;
            }
            let mut flag_stores = 0usize;
            let mut state_stores = 0usize;
            let mut bad = false;
            for inst in &arm.insts[..arm.insts.len() - 1] {
                match *inst {
                    MInst::StoreImm {
                        base, offset, size, ..
                    }
                    | MInst::OrStoreImm {
                        base, offset, size, ..
                    } if is_flag(base, offset, size) => flag_stores += 1,
                    MInst::Store {
                        base: BaseReg::SimState,
                        ..
                    }
                    | MInst::StoreImm {
                        base: BaseReg::SimState,
                        ..
                    } => state_stores += 1,
                    MInst::Load { .. }
                    | MInst::LoadImm { .. }
                    | MInst::Mov { .. }
                    | MInst::Mov32 { .. }
                    | MInst::Or { .. }
                    | MInst::Or32 { .. }
                    | MInst::OrImm { .. }
                    | MInst::AndImm { .. }
                    | MInst::AndImm32 { .. } => {}
                    _ => {
                        bad = true;
                        break;
                    }
                }
            }
            if !bad && (flag_stores > 0 || state_stores > 0) {
                if state_stores == 0 && flag_stores > 0 {
                    out.pub_only += 1;
                } else if state_stores <= 2 && flag_stores > 0 {
                    out.store_and_pub += 1;
                } else if state_stores <= 2 && flag_stores == 0 {
                    out.single_store += 1;
                }
                matched_store = true;
                break;
            }
        }
        if matched_store {
            continue;
        }

        let t_join = is_side_effect_free_arm(t_bi);
        let f_join = is_side_effect_free_arm(f_bi);
        let is_triangle_or_diamond = match (t_join, f_join) {
            (Some(tj), Some(fj)) if tj == fj => true,
            (Some(tj), _) if tj == false_bb => true,
            (_, Some(fj)) if fj == true_bb => true,
            _ => false,
        };
        if is_triangle_or_diamond {
            out.cmov_diamonds += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::features::{StateBaseStrategy, X86Features};
    use crate::native::jit_mem::JitCode;
    use crate::native::mir::{CmpKind, VRegAllocator};
    use crate::native::regalloc::assignment::PhysReg;

    fn make_simple_diamond(strategy: StateBaseStrategy) -> PgoFunction {
        let mut vregs = VRegAllocator::new();
        let v0 = vregs.alloc();
        let mut func = MFunction::new(vregs, Vec::new());
        func.target_features = X86Features::for_test_with_state_base(false, strategy);

        let mut bb0 = MBlock::new(BlockId(0));
        bb0.push(MInst::Load {
            dst: v0,
            base: BaseReg::SimState,
            offset: 0,
            size: OpSize::S8,
        });
        bb0.push(MInst::BranchPred {
            predicate: BranchPredicate::CompareImm {
                lhs: v0,
                imm: 0,
                kind: CmpKind::Ne,
            },
            true_bb: BlockId(1),
            false_bb: BlockId(2),
        });

        let mut bb1 = MBlock::new(BlockId(1));
        bb1.push(MInst::StoreImm {
            base: BaseReg::SimState,
            offset: 8,
            size: OpSize::S8,
            imm: 1,
        });
        bb1.push(MInst::Jump { target: BlockId(3) });

        let mut bb2 = MBlock::new(BlockId(2));
        bb2.push(MInst::StoreImm {
            base: BaseReg::SimState,
            offset: 8,
            size: OpSize::S8,
            imm: 2,
        });
        bb2.push(MInst::Jump { target: BlockId(3) });

        let mut bb3 = MBlock::new(BlockId(3));
        bb3.push(MInst::Return);

        func.blocks = vec![bb0, bb1, bb2, bb3];
        let mut assignment = AssignmentMap::default();
        assignment.map.insert(v0, PhysReg::RAX);

        PgoFunction {
            function: func,
            assignment,
            spill_frame_size: 0,
            destruction: SsaDestructionPlan::default(),
            semantic_size: 4096,
            image_size: 4096,
            scratch: None,
            arena_base: None,
            tick_loop: false,
            dual_entry: false,
            check_runtime_events: false,
        }
    }

    fn make_settle_chain(num_partitions: usize, strategy: StateBaseStrategy) -> PgoFunction {
        let flags_base = 64i32;
        let out_base = 512i32;
        let vregs = VRegAllocator::new();
        let mut func = MFunction::new(vregs, Vec::new());
        func.target_features = X86Features::for_test_with_state_base(false, strategy);
        func.settle_flags = Some(flags_base..(flags_base + num_partitions as i32));

        let exit_id = BlockId((num_partitions * 2) as u32);
        for p in 0..num_partitions {
            let guard_id = BlockId((p * 2) as u32);
            let body_id = BlockId((p * 2 + 1) as u32);
            let next_id = if p + 1 < num_partitions {
                BlockId(((p + 1) * 2) as u32)
            } else {
                exit_id
            };

            let mut guard = MBlock::new(guard_id);
            guard.push(MInst::BranchPred {
                predicate: BranchPredicate::MemoryNonZero {
                    base: BaseReg::SimState,
                    offset: flags_base + p as i32,
                    size: OpSize::S8,
                },
                true_bb: body_id,
                false_bb: next_id,
            });

            let mut body = MBlock::new(body_id);
            body.push(MInst::StoreImm {
                base: BaseReg::SimState,
                offset: flags_base + p as i32,
                size: OpSize::S8,
                imm: 0,
            });
            body.push(MInst::StoreImm {
                base: BaseReg::SimState,
                offset: out_base + p as i32,
                size: OpSize::S8,
                imm: 1,
            });
            if p == 3 && num_partitions > 9 {
                body.push(MInst::StoreImm {
                    base: BaseReg::SimState,
                    offset: flags_base + 9,
                    size: OpSize::S8,
                    imm: 1,
                });
            }
            body.push(MInst::Jump { target: next_id });

            func.blocks.push(guard);
            func.blocks.push(body);
        }

        let mut exit = MBlock::new(exit_id);
        exit.push(MInst::Return);
        func.blocks.push(exit);

        PgoFunction {
            function: func,
            assignment: AssignmentMap::default(),
            spill_frame_size: 0,
            destruction: SsaDestructionPlan::default(),
            semantic_size: 4096,
            image_size: 4096,
            scratch: None,
            arena_base: None,
            tick_loop: false,
            dual_entry: false,
            check_runtime_events: false,
        }
    }

    fn make_s64_group_chain(
        num_groups: usize,
        flags_base: i32,
        strategy: StateBaseStrategy,
    ) -> PgoFunction {
        // Each group guards 8 contiguous flag bytes with an S64 MemoryNonZero
        // check, matching `open_partition_group`'s outer partition-group chain.
        let out_base = 1024i32;
        let vregs = VRegAllocator::new();
        let mut func = MFunction::new(vregs, Vec::new());
        func.target_features =
            X86Features::for_test_with_state_base(false, strategy).with_avx(true);
        func.settle_flags = Some(flags_base..(flags_base + (num_groups * 8) as i32));

        let exit_id = BlockId((num_groups * 2) as u32);
        for g in 0..num_groups {
            let guard_id = BlockId((g * 2) as u32);
            let body_id = BlockId((g * 2 + 1) as u32);
            let next_id = if g + 1 < num_groups {
                BlockId(((g + 1) * 2) as u32)
            } else {
                exit_id
            };

            let mut guard = MBlock::new(guard_id);
            guard.push(MInst::BranchPred {
                predicate: BranchPredicate::MemoryNonZero {
                    base: BaseReg::SimState,
                    offset: flags_base + (g * 8) as i32,
                    size: OpSize::S64,
                },
                true_bb: body_id,
                false_bb: next_id,
            });

            let mut body = MBlock::new(body_id);
            body.push(MInst::StoreImm {
                base: BaseReg::SimState,
                offset: flags_base + (g * 8) as i32,
                size: OpSize::S64,
                imm: 0,
            });
            body.push(MInst::StoreImm {
                base: BaseReg::SimState,
                offset: out_base + g as i32,
                size: OpSize::S8,
                imm: 1,
            });
            if g == 2 && num_groups > 11 {
                // Cascade from chunk 0 (group 2) into chunk 1 (group 11, byte 5).
                body.push(MInst::StoreImm {
                    base: BaseReg::SimState,
                    offset: flags_base + (11 * 8 + 5),
                    size: OpSize::S8,
                    imm: 1,
                });
            }
            body.push(MInst::Jump { target: next_id });

            func.blocks.push(guard);
            func.blocks.push(body);
        }

        let mut exit = MBlock::new(exit_id);
        exit.push(MInst::Return);
        func.blocks.push(exit);

        PgoFunction {
            function: func,
            assignment: AssignmentMap::default(),
            spill_frame_size: 0,
            destruction: SsaDestructionPlan::default(),
            semantic_size: 4096,
            image_size: 4096,
            scratch: None,
            arena_base: None,
            tick_loop: false,
            dual_entry: false,
            check_runtime_events: false,
        }
    }

    #[test]
    fn instrumented_counts_and_pgo_layout_execute_both_hot_and_cold_paths() {
        let pgo_fn = make_simple_diamond(StateBaseStrategy::Rbp);
        let plan = pgo_fn.plan_instrumentation();
        assert!(plan.num_counters() >= 3);

        let counter_base = 8192i32;
        let inst_emitted = pgo_fn
            .emit_instrumented(&plan, counter_base, || false)
            .expect("emit instrumented");
        let inst_jit = JitCode::new(&inst_emitted.native.code).expect("jit");
        let inst_func = inst_jit.fn_ptr;

        let mut state = vec![0u8; 16384];
        state[0] = 0;
        for _ in 0..100 {
            let status = unsafe { inst_func(state.as_mut_ptr()) };
            assert_eq!(status, 0);
            assert_eq!(state[8], 2);
        }

        let counters: Vec<u32> = (0..plan.num_counters())
            .map(|i| {
                let off = counter_base as usize + i * 4;
                u32::from_le_bytes(state[off..off + 4].try_into().unwrap())
            })
            .collect();
        let profile = plan.reconstruct_profile(&pgo_fn.function, &counters);
        assert_eq!(profile.block_counts, vec![100, 0, 100, 100]);

        let (pgo_emitted, stats) = pgo_fn
            .emit_pgo(
                &plan,
                &counters,
                PgoEmitOptions {
                    hot_pct: 5,
                    need_block_offsets: true,
                },
                || false,
            )
            .expect("emit pgo")
            .expect("pgo changed layout");
        assert_eq!(stats.entry_count, 100);
        assert_eq!(stats.hot_blocks, 3);
        assert_eq!(stats.warm_blocks, 0);
        assert_eq!(stats.cold_blocks, 1);

        let pgo_jit = JitCode::new(&pgo_emitted.native.code).expect("pgo jit");
        let pgo_func = pgo_jit.fn_ptr;

        state[0] = 0;
        state[8] = 0;
        assert_eq!(unsafe { pgo_func(state.as_mut_ptr()) }, 0);
        assert_eq!(state[8], 2);

        state[0] = 1;
        state[8] = 0;
        assert_eq!(unsafe { pgo_func(state.as_mut_ptr()) }, 0);
        assert_eq!(state[8], 1);
    }

    #[test]
    fn cold_settle_guard_coalescing_preserves_exact_semantics_including_cascades() {
        let pgo_fn = make_settle_chain(14, StateBaseStrategy::Rbp);
        let plan = pgo_fn.plan_instrumentation();
        let counter_base = 8192i32;

        let inst_emitted = pgo_fn
            .emit_instrumented(&plan, counter_base, || false)
            .expect("emit instrumented");
        let inst_jit = JitCode::new(&inst_emitted.native.code).expect("inst jit");
        let inst_func = inst_jit.fn_ptr;

        let mut state = vec![0u8; 16384];
        for _ in 0..50 {
            state[64] = 1;
            state[64 + 13] = 1;
            assert_eq!(unsafe { inst_func(state.as_mut_ptr()) }, 0);
        }
        let counters: Vec<u32> = (0..plan.num_counters())
            .map(|i| {
                let off = counter_base as usize + i * 4;
                u32::from_le_bytes(state[off..off + 4].try_into().unwrap())
            })
            .collect();

        let (pgo_emitted, stats) = pgo_fn
            .emit_pgo(&plan, &counters, PgoEmitOptions::default(), || false)
            .expect("emit pgo")
            .expect("pgo optimized");
        assert_eq!(stats.coalesced_s8_guards, 10);
        assert_eq!(stats.coalesced_s64_guards, 0);
        assert!(stats.cold_blocks >= 22);

        let pgo_jit = JitCode::new(&pgo_emitted.native.code).expect("pgo jit");
        let pgo_func = pgo_jit.fn_ptr;

        // Case 1: Only hot partitions 0 & 13 dirty.
        state[64..64 + 14].fill(0);
        state[512..512 + 14].fill(0);
        state[64] = 1;
        state[64 + 13] = 1;
        assert_eq!(unsafe { pgo_func(state.as_mut_ptr()) }, 0);
        for p in 0..14 {
            assert_eq!(state[512 + p], u8::from(p == 0 || p == 13), "p={p}");
            assert_eq!(state[64 + p], 0, "flag cleared p={p}");
        }

        // Case 2: Cold partition 3 wakes and cascades into partition 9.
        state[64..64 + 14].fill(0);
        state[512..512 + 14].fill(0);
        state[64 + 3] = 1;
        assert_eq!(unsafe { pgo_func(state.as_mut_ptr()) }, 0);
        for p in 0..14 {
            assert_eq!(state[512 + p], u8::from(p == 3 || p == 9), "cascade p={p}");
            assert_eq!(state[64 + p], 0, "cascade flag cleared p={p}");
        }

        // Case 3: Cold partition 11 (chunk 2) alone wakes.
        state[64..64 + 14].fill(0);
        state[512..512 + 14].fill(0);
        state[64 + 11] = 1;
        assert_eq!(unsafe { pgo_func(state.as_mut_ptr()) }, 0);
        for p in 0..14 {
            assert_eq!(state[512 + p], u8::from(p == 11), "chunk2 p={p}");
            assert_eq!(state[64 + p], 0, "chunk2 flag cleared p={p}");
        }
    }

    #[test]
    fn cold_s64_settle_guards_coalesce_to_avx_memory_range_nonzero() {
        if !X86Features::detect().avx() {
            return;
        }
        // Test BOTH aligned (64) and unaligned (72 = 8 mod 16) base offsets.
        for flags_base in [64i32, 72i32] {
            // 18 S64 groups: group 0 hot, groups 1..17 (16 consecutive = 128B)
            // cold -> coalesced into two 64B AVX MemoryRangeNonZero checks
            // (14 S64 guards eliminated!), group 17 hot.
            let pgo_fn = make_s64_group_chain(18, flags_base, StateBaseStrategy::Rbp);
            let plan = pgo_fn.plan_instrumentation();
            let counter_base = 8192i32;

            let inst_emitted = pgo_fn
                .emit_instrumented(&plan, counter_base, || false)
                .expect("emit inst");
            let inst_jit = JitCode::new(&inst_emitted.native.code).expect("inst jit");
            let inst_func = inst_jit.fn_ptr;

            let mut state = vec![0u8; 16384];
            let fb = flags_base as usize;
            for _ in 0..40 {
                state[fb] = 1;
                state[fb + 17 * 8] = 1;
                assert_eq!(unsafe { inst_func(state.as_mut_ptr()) }, 0);
            }
            let counters: Vec<u32> = (0..plan.num_counters())
                .map(|i| {
                    let off = counter_base as usize + i * 4;
                    u32::from_le_bytes(state[off..off + 4].try_into().unwrap())
                })
                .collect();

            let (pgo_emitted, stats) = pgo_fn
                .emit_pgo(
                    &plan,
                    &counters,
                    PgoEmitOptions {
                        hot_pct: 5,
                        need_block_offsets: true,
                    },
                    || false,
                )
                .expect("emit pgo")
                .expect("pgo optimized");
            assert_eq!(stats.coalesced_s64_guards, 14, "flags_base={flags_base}");

            let pgo_jit = JitCode::new(&pgo_emitted.native.code).expect("pgo jit");
            let pgo_func = pgo_jit.fn_ptr;

            // Case 1: Only hot groups 0 & 17 dirty.
            state[fb..fb + 18 * 8].fill(0);
            state[1024..1024 + 18].fill(0);
            state[fb + 3] = 1;
            state[fb + 17 * 8 + 7] = 1;
            assert_eq!(unsafe { pgo_func(state.as_mut_ptr()) }, 0);
            for g in 0..18 {
                assert_eq!(state[1024 + g], u8::from(g == 0 || g == 17), "g={g}");
            }

            // Case 2: Cold group 2 (byte 6 of its 8B slot) wakes -> runs group 2
            // AND cascades into group 11 (second 64B AVX chunk!).
            state[fb..fb + 18 * 8].fill(0);
            state[1024..1024 + 18].fill(0);
            state[fb + 2 * 8 + 6] = 0x80;
            assert_eq!(unsafe { pgo_func(state.as_mut_ptr()) }, 0);
            for g in 0..18 {
                assert_eq!(
                    state[1024 + g],
                    u8::from(g == 2 || g == 11),
                    "cascade g={g} fb={flags_base}"
                );
            }

            // Case 3: Cold group 15 (last byte of second 64B AVX chunk) wakes.
            state[fb..fb + 18 * 8].fill(0);
            state[1024..1024 + 18].fill(0);
            state[fb + 15 * 8 + 7] = 1;
            assert_eq!(unsafe { pgo_func(state.as_mut_ptr()) }, 0);
            for g in 0..18 {
                assert_eq!(state[1024 + g], u8::from(g == 15), "tail g={g}");
            }
        }
    }

    #[test]
    fn three_tier_hot_warm_cold_splits_warm_behind_barrier() {
        // 3-way dispatch:
        //   bb0: if state[0] == 1 -> bb1 (warm: 2%) else -> bb2
        //   bb2: if state[0] == 2 -> bb3 (cold: 0%) else -> bb4 (hot: 98%)
        //   bb1, bb3, bb4 -> bb5 (return)
        let mut vregs = VRegAllocator::new();
        let v0 = vregs.alloc();
        let mut func = MFunction::new(vregs, Vec::new());
        func.target_features = X86Features::for_test_with_state_base(false, StateBaseStrategy::Rbp);

        let mut bb0 = MBlock::new(BlockId(0));
        bb0.push(MInst::Load {
            dst: v0,
            base: BaseReg::SimState,
            offset: 0,
            size: OpSize::S8,
        });
        bb0.push(MInst::BranchPred {
            predicate: BranchPredicate::CompareImm {
                lhs: v0,
                imm: 1,
                kind: CmpKind::Eq,
            },
            true_bb: BlockId(1),
            false_bb: BlockId(2),
        });
        let mut bb1 = MBlock::new(BlockId(1));
        bb1.push(MInst::StoreImm {
            base: BaseReg::SimState,
            offset: 8,
            size: OpSize::S8,
            imm: 11,
        });
        bb1.push(MInst::Jump { target: BlockId(5) });

        let mut bb2 = MBlock::new(BlockId(2));
        bb2.push(MInst::BranchPred {
            predicate: BranchPredicate::CompareImm {
                lhs: v0,
                imm: 2,
                kind: CmpKind::Eq,
            },
            true_bb: BlockId(3),
            false_bb: BlockId(4),
        });
        let mut bb3 = MBlock::new(BlockId(3));
        bb3.push(MInst::StoreImm {
            base: BaseReg::SimState,
            offset: 8,
            size: OpSize::S8,
            imm: 22,
        });
        bb3.push(MInst::Jump { target: BlockId(5) });

        let mut bb4 = MBlock::new(BlockId(4));
        bb4.push(MInst::StoreImm {
            base: BaseReg::SimState,
            offset: 8,
            size: OpSize::S8,
            imm: 33,
        });
        bb4.push(MInst::Jump { target: BlockId(5) });

        let mut bb5 = MBlock::new(BlockId(5));
        bb5.push(MInst::Return);

        func.blocks = vec![bb0, bb1, bb2, bb3, bb4, bb5];
        let mut assignment = AssignmentMap::default();
        assignment.map.insert(v0, PhysReg::RAX);

        let pgo_fn = PgoFunction {
            function: func,
            assignment,
            spill_frame_size: 0,
            destruction: SsaDestructionPlan::default(),
            semantic_size: 4096,
            image_size: 4096,
            scratch: None,
            arena_base: None,
            tick_loop: false,
            dual_entry: false,
            check_runtime_events: false,
        };
        let plan = pgo_fn.plan_instrumentation();
        let counter_base = 8192i32;
        let inst_emitted = pgo_fn
            .emit_instrumented(&plan, counter_base, || false)
            .expect("inst");
        let inst_jit = JitCode::new(&inst_emitted.native.code).expect("jit");
        let inst_func = inst_jit.fn_ptr;

        let mut state = vec![0u8; 16384];
        for i in 0..100 {
            state[0] = u8::from(i < 2); // 2 warm, 98 hot, 0 cold
            assert_eq!(unsafe { inst_func(state.as_mut_ptr()) }, 0);
        }
        let counters: Vec<u32> = (0..plan.num_counters())
            .map(|i| {
                let off = counter_base as usize + i * 4;
                u32::from_le_bytes(state[off..off + 4].try_into().unwrap())
            })
            .collect();

        let (pgo_emitted, stats) = pgo_fn
            .emit_pgo(
                &plan,
                &counters,
                PgoEmitOptions {
                    hot_pct: 5,
                    need_block_offsets: true,
                },
                || false,
            )
            .expect("emit pgo")
            .expect("pgo optimized");
        assert_eq!(stats.hot_blocks, 4); // bb0, bb2, bb4, bb5
        assert_eq!(stats.warm_blocks, 1); // bb1 (2%)
        assert_eq!(stats.cold_blocks, 1); // bb3 (0%)

        let pgo_jit = JitCode::new(&pgo_emitted.native.code).expect("pgo jit");
        let pgo_func = pgo_jit.fn_ptr;
        for (input, expected) in [(0u8, 33u8), (1, 11), (2, 22)] {
            state[0] = input;
            state[8] = 0;
            assert_eq!(unsafe { pgo_func(state.as_mut_ptr()) }, 0);
            assert_eq!(state[8], expected, "input={input}");
        }
    }

    #[test]
    fn dual_entry_pgo_preserves_region_entry_offset() {
        let mut pgo_fn = make_simple_diamond(StateBaseStrategy::Rbp);
        pgo_fn.function.region_entry = true;
        pgo_fn.dual_entry = true;
        let plan = pgo_fn.plan_instrumentation();
        let inst_emitted = pgo_fn
            .emit_instrumented(&plan, 8192, || false)
            .expect("emit instrumented dual");
        assert!(inst_emitted.native.region_entry_offset.is_some());

        // Make bb1 cold (0) and bb2 hot (10) so emit_pgo produces an optimized image.
        let mut counters = vec![0u32; plan.num_counters()];
        counters[0] = 10;
        for (bi, &slot) in plan.counter_slots.iter().enumerate() {
            if let Some(slot) = slot
                && bi != 1
            {
                counters[slot as usize] = 10;
            }
        }
        let (pgo_emitted, _) = pgo_fn
            .emit_pgo(&plan, &counters, PgoEmitOptions::default(), || false)
            .expect("emit pgo dual")
            .expect("pgo changed layout");
        assert!(pgo_emitted.native.region_entry_offset.is_some());
    }

    #[test]
    fn bimodal_diamond_keeps_both_arms_local_before_join() {
        // bb0 -> {bb1 (60%), bb2 (40%)} -> bb3 -> bb4 (tail)
        let mut pgo_fn = make_simple_diamond(StateBaseStrategy::Rbp);
        // Append a trailing block bb4 after bb3 so we verify bb2 isn't pushed
        // behind bb4.
        pgo_fn.function.blocks[3].insts[0] = MInst::Jump { target: BlockId(4) };
        let mut bb4 = MBlock::new(BlockId(4));
        bb4.push(MInst::Return);
        pgo_fn.function.blocks.push(bb4);

        let (preds, _) = build_cfg_adj(&pgo_fn.function);
        let counts = vec![100u64, 60, 40, 100, 100];
        let profile = PgoProfile {
            edge_weights: compute_edge_weights(&pgo_fn.function, &preds, &counts),
            block_counts: counts,
        };
        let layout = pgo_block_order(&pgo_fn.function, &profile, 5);
        assert_eq!(layout.order, vec![0, 1, 2, 3, 4]);
        assert_eq!(layout.cold_split, None);

        // Skewed diamond (95% / 5% with hot_pct=10): bb2 moves to Warm behind
        // barrier, keeping bb0 -> bb1 -> bb3 -> bb4 straight-line.
        let skewed_counts = vec![100u64, 95, 5, 100, 100];
        let skewed_profile = PgoProfile {
            edge_weights: compute_edge_weights(&pgo_fn.function, &preds, &skewed_counts),
            block_counts: skewed_counts,
        };
        let skewed_layout = pgo_block_order(&pgo_fn.function, &skewed_profile, 10);
        assert_eq!(skewed_layout.order, vec![0, 1, 3, 4, 2]);
        assert_eq!(skewed_layout.cold_split, Some(4));
    }

    #[test]
    fn entry_probe_trampoline_increments_counter_and_tail_calls_target() {
        let pgo_fn = make_simple_diamond(StateBaseStrategy::Rbp);
        let base_emitted = pgo_fn
            .emit_with_overrides(
                &pgo_fn.function,
                &pgo_fn.assignment,
                EmitOverrides::default(),
                || false,
            )
            .expect("base emit");
        let base_jit = JitCode::new(&base_emitted.native.code).expect("base jit");
        let target_addr = base_jit.fn_ptr as usize;

        let counter_off = 4096i32;
        let probe_bytes =
            emit_entry_probe_trampoline(counter_off, target_addr, false, PgoProbeBase::Rbp)
                .expect("probe trampoline");
        assert!(probe_bytes.len() <= 24);
        let probe_jit = JitCode::new(&probe_bytes).expect("probe jit");
        let probe_fn = probe_jit.fn_ptr;

        let mut state = vec![0u8; 8192];
        state[0] = 1;
        for _ in 0..7 {
            assert_eq!(unsafe { probe_fn(state.as_mut_ptr()) }, 0);
            assert_eq!(state[8], 1);
        }
        let count = u32::from_le_bytes(state[4096..4100].try_into().unwrap());
        assert_eq!(count, 7);
    }

    #[test]
    fn branchless_flag_publish_preserves_s8_s16_s32_s64_settle_flags() {
        // State:
        //   [0]: input cond byte (0 or non-zero)
        //   [64..96]: settle_flags (S8 at 64, S16 at 66, S32 at 68, S64 at 72)
        let mut vregs = VRegAllocator::new();
        let v_cond = vregs.alloc();
        let v_const64 = vregs.alloc();
        let mut func = MFunction::new(vregs, Vec::new());
        func.target_features = X86Features::for_test_with_state_base(false, StateBaseStrategy::Rbp);
        func.settle_flags = Some(64..96);

        let mut bb0 = MBlock::new(BlockId(0));
        bb0.push(MInst::Load {
            dst: v_cond,
            base: BaseReg::SimState,
            offset: 0,
            size: OpSize::S8,
        });
        bb0.push(MInst::Branch {
            cond: v_cond,
            true_bb: BlockId(1),
            false_bb: BlockId(2),
        });

        let mut bb1 = MBlock::new(BlockId(1));
        bb1.push(MInst::StoreImm {
            base: BaseReg::SimState,
            offset: 64,
            size: OpSize::S8,
            imm: 1,
        });
        bb1.push(MInst::StoreImm {
            base: BaseReg::SimState,
            offset: 66,
            size: OpSize::S16,
            imm: 0x0101,
        });
        bb1.push(MInst::StoreImm {
            base: BaseReg::SimState,
            offset: 68,
            size: OpSize::S32,
            imm: 0x0101_0101,
        });
        bb1.push(MInst::LoadImm {
            dst: v_const64,
            value: 0x0101_0101_0101_0101,
        });
        bb1.push(MInst::Store {
            base: BaseReg::SimState,
            offset: 72,
            src: v_const64,
            size: OpSize::S64,
        });
        bb1.push(MInst::Jump { target: BlockId(2) });

        let mut bb2 = MBlock::new(BlockId(2));
        bb2.push(MInst::Return);

        func.blocks = vec![bb0, bb1, bb2];
        let mut assignment = AssignmentMap::default();
        assignment.map.insert(v_cond, PhysReg::RAX);
        assignment.map.insert(v_const64, PhysReg::RCX);

        let pgo_fn = PgoFunction {
            function: func,
            assignment,
            spill_frame_size: 0,
            destruction: SsaDestructionPlan::default(),
            semantic_size: 4096,
            image_size: 4096,
            scratch: None,
            arena_base: None,
            tick_loop: false,
            dual_entry: false,
            check_runtime_events: false,
        };
        let plan = pgo_fn.plan_instrumentation();
        let counter_base = 8192i32;
        let inst_emitted = pgo_fn
            .emit_instrumented(&plan, counter_base, || false)
            .expect("inst");
        let inst_jit = JitCode::new(&inst_emitted.native.code).expect("jit");
        let inst_fn = inst_jit.fn_ptr;

        let mut state = vec![0u8; 16384];
        // 50% taken / 50% not taken -> unpredictable!
        for i in 0..100 {
            state[0] = (i & 1) as u8;
            assert_eq!(unsafe { inst_fn(state.as_mut_ptr()) }, 0);
        }
        let counters: Vec<u32> = (0..plan.num_counters())
            .map(|i| {
                let off = counter_base as usize + i * 4;
                u32::from_le_bytes(state[off..off + 4].try_into().unwrap())
            })
            .collect();

        let (pgo_emitted, stats) = pgo_fn
            .emit_pgo(&plan, &counters, PgoEmitOptions::default(), || false)
            .expect("emit pgo")
            .expect("optimized");
        assert_eq!(stats.eliminated_pub_branches, 1);

        let pgo_jit = JitCode::new(&pgo_emitted.native.code).expect("pgo jit");
        let pgo_call = pgo_jit.fn_ptr;

        // Case 1: cond == 0 -> untouched (pre-existing 1 stays 1, 0 stays 0).
        state[64..96].fill(0);
        state[65] = 0x55; // untouched guard byte
        state[70] = 1; // pre-existing flag stays 1
        state[0] = 0;
        assert_eq!(unsafe { pgo_call(state.as_mut_ptr()) }, 0);
        assert_eq!(state[64], 0);
        assert_eq!(state[65], 0x55);
        assert_eq!(state[66], 0);
        assert_eq!(state[67], 0);
        assert_eq!(state[68..72], [0, 0, 1, 0]);
        assert_eq!(state[72..80], [0; 8]);

        // Case 2: cond != 0 -> all target flag bytes set to 1; guard byte untouched.
        state[64..96].fill(0);
        state[65] = 0x55;
        state[0] = 3;
        assert_eq!(unsafe { pgo_call(state.as_mut_ptr()) }, 0);
        assert_eq!(state[64], 1);
        assert_eq!(state[65], 0x55);
        assert_eq!(state[66..68], [1, 1]);
        assert_eq!(state[68..72], [1, 1, 1, 1]);
        assert_eq!(state[72..80], [1; 8]);
        assert_eq!(state[80], 0);
    }

    #[test]
    fn branchless_neg_and_cmov_diamonds_execute_identically() {
        use crate::native::ssa_destroy::{EdgeCopyPlan, ParallelCopy};

        // Test 0: `if cond != 0 { -cond } else { 0 }` -> single Neg
        // Test 1: `if cond != 0 { (a >> 6) & b } else { 0 }` -> pure ALU + Select
        // Test 2: same as Test 1, but `v_shr` reuses `cond`'s register (RAX) ->
        //         verifies `save_if_clobbered` preserves `cond` before `comp_arm`!
        for mode in [0u8, 1u8, 2u8] {
            let mut vregs = VRegAllocator::new();
            let v_cond = vregs.alloc();
            let v_a = vregs.alloc();
            let v_b = vregs.alloc();
            let v_shr = vregs.alloc();
            let v_t = vregs.alloc();
            let v_f = vregs.alloc();
            let v_phi = vregs.alloc();

            let mut func = MFunction::new(vregs, Vec::new());
            func.target_features =
                X86Features::for_test_with_state_base(false, StateBaseStrategy::Rbp);

            let mut bb0 = MBlock::new(BlockId(0));
            bb0.push(MInst::Load {
                dst: v_cond,
                base: BaseReg::SimState,
                offset: 0,
                size: OpSize::S64,
            });
            bb0.push(MInst::Load {
                dst: v_a,
                base: BaseReg::SimState,
                offset: 8,
                size: OpSize::S64,
            });
            bb0.push(MInst::Load {
                dst: v_b,
                base: BaseReg::SimState,
                offset: 16,
                size: OpSize::S64,
            });
            bb0.push(MInst::Branch {
                cond: v_cond,
                true_bb: BlockId(1),
                false_bb: BlockId(2),
            });

            let mut bb1 = MBlock::new(BlockId(1));
            if mode == 0 {
                bb1.push(MInst::Neg {
                    dst: v_t,
                    src: v_cond,
                });
            } else {
                bb1.push(MInst::ShrImm {
                    dst: v_shr,
                    src: v_a,
                    imm: 6,
                });
                bb1.push(MInst::And32 {
                    dst: v_t,
                    lhs: v_b,
                    rhs: v_shr,
                });
            }
            bb1.push(MInst::Jump { target: BlockId(3) });

            let mut bb2 = MBlock::new(BlockId(2));
            bb2.push(MInst::LoadImm { dst: v_f, value: 0 });
            bb2.push(MInst::Jump { target: BlockId(3) });

            let mut bb3 = MBlock::new(BlockId(3));
            // Also store `v_b` to verify pass-through live registers survive!
            bb3.push(MInst::Store {
                base: BaseReg::SimState,
                offset: 24,
                src: v_phi,
                size: OpSize::S64,
            });
            bb3.push(MInst::Store {
                base: BaseReg::SimState,
                offset: 32,
                src: v_b,
                size: OpSize::S64,
            });
            bb3.push(MInst::Return);

            func.blocks = vec![bb0, bb1, bb2, bb3];
            let mut assignment = AssignmentMap::default();
            assignment.map.insert(v_cond, PhysReg::RAX);
            assignment.map.insert(v_a, PhysReg::RCX);
            assignment.map.insert(v_b, PhysReg::RDX);
            assignment
                .map
                .insert(v_shr, if mode == 2 { PhysReg::RAX } else { PhysReg::R8 });
            assignment.map.insert(v_t, PhysReg::R9);
            assignment.map.insert(v_f, PhysReg::R9);
            assignment.map.insert(v_phi, PhysReg::R9);

            let mut destruction = SsaDestructionPlan::default();
            destruction.insert_edge_for_test(
                BlockId(1),
                BlockId(3),
                EdgeCopyPlan::from_rows_for_test(vec![ParallelCopy {
                    phi_destination: v_phi,
                    source_value: v_t,
                    destination: ParallelCopyDestination::Register(PhysReg::R9),
                    source: ParallelCopySource::Register(PhysReg::R9),
                }]),
            );
            destruction.insert_edge_for_test(
                BlockId(2),
                BlockId(3),
                EdgeCopyPlan::from_rows_for_test(vec![ParallelCopy {
                    phi_destination: v_phi,
                    source_value: v_f,
                    destination: ParallelCopyDestination::Register(PhysReg::R9),
                    source: ParallelCopySource::Register(PhysReg::R9),
                }]),
            );

            let pgo_fn = PgoFunction {
                function: func,
                assignment,
                spill_frame_size: 0,
                destruction,
                semantic_size: 4096,
                image_size: 4096,
                scratch: None,
                arena_base: None,
                tick_loop: false,
                dual_entry: false,
                check_runtime_events: false,
            };
            let plan = pgo_fn.plan_instrumentation();
            let counter_base = 8192i32;
            let inst_emitted = pgo_fn
                .emit_instrumented(&plan, counter_base, || false)
                .expect("inst");
            let inst_jit = JitCode::new(&inst_emitted.native.code).expect("jit");
            let inst_fn = inst_jit.fn_ptr;

            let mut state = vec![0u8; 16384];
            for i in 0..100u64 {
                state[0..8].copy_from_slice(&(i & 1).to_le_bytes());
                state[8..16].copy_from_slice(&0x1234u64.to_le_bytes());
                state[16..24].copy_from_slice(&0x00FFu64.to_le_bytes());
                assert_eq!(unsafe { inst_fn(state.as_mut_ptr()) }, 0);
            }
            let counters: Vec<u32> = (0..plan.num_counters())
                .map(|i| {
                    let off = counter_base as usize + i * 4;
                    u32::from_le_bytes(state[off..off + 4].try_into().unwrap())
                })
                .collect();

            let (pgo_emitted, stats) = pgo_fn
                .emit_pgo(&plan, &counters, PgoEmitOptions::default(), || false)
                .expect("emit pgo")
                .expect("optimized");
            assert_eq!(stats.eliminated_cmov_branches, 1, "mode={mode}");

            let pgo_jit = JitCode::new(&pgo_emitted.native.code).expect("pgo jit");
            let pgo_call = pgo_jit.fn_ptr;

            for (cond, a, b) in [
                (0u64, 0x1234u64, 0xFFu64),
                (1, 0x1234, 0xFF),
                (7, 0xABCD, 0x0F0F),
                (0, 0xFFFF, 0x1234),
            ] {
                state[0..8].copy_from_slice(&cond.to_le_bytes());
                state[8..16].copy_from_slice(&a.to_le_bytes());
                state[16..24].copy_from_slice(&b.to_le_bytes());
                state[24..40].fill(0xAA);
                assert_eq!(unsafe { pgo_call(state.as_mut_ptr()) }, 0);
                let got = u64::from_le_bytes(state[24..32].try_into().unwrap());
                let got_b = u64::from_le_bytes(state[32..40].try_into().unwrap());
                let expected = if cond == 0 {
                    0
                } else if mode == 0 {
                    cond.wrapping_neg()
                } else {
                    u64::from(((a >> 6) as u32) & (b as u32))
                };
                assert_eq!(got, expected, "mode={mode} cond={cond}");
                assert_eq!(got_b, b, "pass-through reg b clobbered");
            }
        }
    }

    #[test]
    fn u64_instrumentation_counts_past_u32_max_and_reconstructs_aot_profile() {
        let mut vregs = VRegAllocator::new();
        let v_cond = vregs.alloc();
        let v_val = vregs.alloc();
        let mut func = MFunction::new(vregs, vec![crate::native::mir::SpillDesc::transient(); 2]);

        let mut bb0 = MBlock::new(BlockId(0));
        bb0.push(MInst::Load {
            dst: v_cond,
            base: BaseReg::SimState,
            offset: 0,
            size: OpSize::S64,
        });
        bb0.push(MInst::Branch {
            cond: v_cond,
            true_bb: BlockId(1),
            false_bb: BlockId(2),
        });

        let mut bb1 = MBlock::new(BlockId(1));
        bb1.push(MInst::LoadImm {
            dst: v_val,
            value: 0xAA,
        });
        bb1.push(MInst::Store {
            base: BaseReg::SimState,
            offset: 8,
            src: v_val,
            size: OpSize::S64,
        });
        bb1.push(MInst::Jump { target: BlockId(3) });

        let mut bb2 = MBlock::new(BlockId(2));
        bb2.push(MInst::LoadImm {
            dst: v_val,
            value: 0x55,
        });
        bb2.push(MInst::Store {
            base: BaseReg::SimState,
            offset: 8,
            src: v_val,
            size: OpSize::S64,
        });
        bb2.push(MInst::Jump { target: BlockId(3) });

        let mut bb3 = MBlock::new(BlockId(3));
        bb3.push(MInst::Return);

        func.blocks = vec![bb0, bb1, bb2, bb3];
        let mut assignment = AssignmentMap::default();
        assignment.map.insert(v_cond, PhysReg::RAX);
        assignment.map.insert(v_val, PhysReg::RCX);

        let pre_hash = compute_cfg_hash(&func);
        let pgo_fn = PgoFunction {
            function: func,
            assignment,
            spill_frame_size: 0,
            destruction: SsaDestructionPlan::default(),
            semantic_size: 4096,
            image_size: 4096,
            scratch: None,
            arena_base: None,
            tick_loop: false,
            dual_entry: false,
            check_runtime_events: false,
        };
        let plan = pgo_fn.plan_instrumentation();
        let meta = pgo_fn.aot_instrument_meta("test_fn".into(), pre_hash, &plan);
        let counter_base = 8192i32;
        let inst = pgo_fn
            .emit_instrumented_u64(&plan, counter_base, || false)
            .expect("emit u64 instrumented");
        let jit = JitCode::new(&inst.native.code).expect("jit");

        let mut state = vec![0u8; 16384];
        // Seed entry counter at u32::MAX to prove 64-bit counters never wrap.
        let seed = u64::from(u32::MAX);
        state[counter_base as usize..counter_base as usize + 8]
            .copy_from_slice(&seed.to_le_bytes());

        // Execute hot false branch 5 times, never take true branch.
        for _ in 0..5 {
            state[0..8].copy_from_slice(&0u64.to_le_bytes());
            assert_eq!(unsafe { (jit.fn_ptr)(state.as_mut_ptr()) }, 0);
            assert_eq!(u64::from_le_bytes(state[8..16].try_into().unwrap()), 0x55);
        }

        let counters: Vec<u64> = (0..meta.num_counters as usize)
            .map(|i| {
                let off = counter_base as usize + i * 8;
                u64::from_le_bytes(state[off..off + 8].try_into().unwrap())
            })
            .collect();
        let fn_profile = meta.reconstruct_function_profile(&counters);
        assert_eq!(fn_profile.name, "test_fn");
        assert_eq!(fn_profile.pre_ra_cfg_hash, pre_hash);
        assert_eq!(fn_profile.block_counts[0], seed + 5);
        assert_eq!(fn_profile.block_counts[1], 0);
        assert_eq!(fn_profile.block_counts[2], 5);
        assert_eq!(fn_profile.block_counts[3], 5);

        // Emit AOT PGO directly from the reconstructed profile and verify BOTH
        // hot and cold branches execute bit-exact.
        let reconstructed = fn_profile
            .reconstruct_for_post_ra(&pgo_fn.function)
            .expect("reconstruct");
        let (opt_emission, stats) = pgo_fn
            .emit_pgo_with_profile(reconstructed, PgoEmitOptions::default(), false, || false)
            .expect("emit aot pgo")
            .expect("optimized");
        assert_eq!(stats.entry_count, seed + 5);
        let opt_jit = JitCode::new(&opt_emission.native.code).expect("opt jit");

        state[0..8].copy_from_slice(&0u64.to_le_bytes());
        assert_eq!(unsafe { (opt_jit.fn_ptr)(state.as_mut_ptr()) }, 0);
        assert_eq!(u64::from_le_bytes(state[8..16].try_into().unwrap()), 0x55);

        state[0..8].copy_from_slice(&1u64.to_le_bytes());
        assert_eq!(unsafe { (opt_jit.fn_ptr)(state.as_mut_ptr()) }, 0);
        assert_eq!(u64::from_le_bytes(state[8..16].try_into().unwrap()), 0xAA);
    }

    #[test]
    fn aot_profile_reconstructs_counts_across_block_id_mapped_cfg_changes() {
        let mut vregs = VRegAllocator::new();
        let cond = vregs.alloc();
        let mut func = MFunction::new(vregs, vec![crate::native::mir::SpillDesc::transient()]);
        let mut bb0 = MBlock::new(BlockId(0));
        bb0.push(MInst::Branch {
            cond,
            true_bb: BlockId(1),
            false_bb: BlockId(2),
        });
        let mut bb1 = MBlock::new(BlockId(1));
        bb1.push(MInst::Jump {
            target: BlockId(99),
        });
        // Synthetic split-edge block `BlockId(99)` absent from the original profile.
        let mut bb_split = MBlock::new(BlockId(99));
        bb_split.push(MInst::Jump { target: BlockId(3) });
        let mut bb2 = MBlock::new(BlockId(2));
        bb2.push(MInst::Jump { target: BlockId(3) });
        let mut bb3 = MBlock::new(BlockId(3));
        bb3.push(MInst::Return);
        func.blocks = vec![bb0, bb1, bb_split, bb2, bb3];

        let profile = PgoFunctionProfile {
            name: "split_test".into(),
            pre_ra_cfg_hash: 0x1234,
            post_ra_cfg_hash: 0xdead_beef, // force BlockId-mapped path
            block_ids: vec![0, 1, 2, 3],
            block_counts: vec![1000, 990, 10, 1000],
        };
        let mapped = profile
            .reconstruct_for_post_ra(&func)
            .expect("mapped profile");
        assert_eq!(mapped.block_counts, vec![1000, 990, 990, 10, 1000]);
    }
}
