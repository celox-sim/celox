//! SIR specialization, deoptimization guard insertion, rollback verification,
//! and Tier 2 native bundle compilation for speculative per-object two-state
//! JIT.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use celox_design::{BinaryOp, STABLE_REGION, StateAddr as AbsoluteAddr, UnaryOp};
use celox_runtime::{decode_deopt_site, encode_deopt_status};
use celox_sir::native_memory::NativeMemoryOp;
use celox_sir::{
    BasicBlock, BlockId, ExecutionUnit, RegisterId, RegisterType, SIRInstruction, SIROffset,
    SIRTerminator, SIRValue,
};
use num_bigint::BigUint;
use num_traits::Zero;

use crate::backend::MemoryLayout;
use crate::backend::compile_cancel::{CompileCancel, cancelled, cancelled_error};
use crate::backend::native::backend::{
    CompiledNativeFunction, NativeCodeEntry, NativeCodeSymbol, NativeMergeKind, NativeSimFunc,
    RtlDispatchTarget, SharedNativeCode, append_native_code, finalize_merged_sir_chain,
    native_function_at, prepare_merged_sir_pre_chain,
};
use crate::backend::native::{emit, jit_mem};
use crate::ir::{LaidOutProgram, RegionedAbsoluteAddr};
use crate::{CodegenError, HashMap, HashSet, SimulatorError, SimulatorOptions};

use super::profile::SpeculativeProfile;
use super::{is_comb_callee_role, is_pure_rtl_unit};

/// Reason a speculative deoptimization guard fired.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeoptKind {
    /// A store into a `K` object received a runtime X/Z value or X/Z dynamic index.
    StoreX,
    /// A guarded `Div`/`Rem` executed with a zero divisor.
    DivZero,
    /// A cold unknown-mask immediate arm feeding a `K` store was reached.
    ColdUnknownImm,
}

/// Metadata for one emitted deoptimization trap site.
#[derive(Clone, Debug)]
pub(crate) struct DeoptSite {
    pub objects: Vec<AbsoluteAddr>,
    pub kind: DeoptKind,
    /// For partitioned combinational settle (`eval_comb`), the partition index
    /// in which this guard lives. On deoptimization, partitions `< p` already
    /// completed bit-exactly and cleared their flags, so Tier 1 resumes from
    /// partition `p` (`mark_partitions_from_and_waits(state, p)`).
    pub resume_partition: Option<usize>,
}

/// Table of all deoptimization sites in one compiled Tier 2 bundle, indexed by
/// the `u32` site ID encoded in `SIRTerminator::Error(encode_deopt_status(id))`.
#[derive(Clone, Debug, Default)]
pub(crate) struct DeoptTable {
    pub sites: Vec<DeoptSite>,
}

impl DeoptTable {
    pub(crate) fn push(&mut self, kind: DeoptKind, objects: Vec<AbsoluteAddr>) -> u32 {
        let id = u32::try_from(self.sites.len()).expect("deopt site count fits u32");
        self.sites.push(DeoptSite {
            objects,
            kind,
            resume_partition: None,
        });
        id
    }
}

/// Compilation summary for one Tier 2 bundle.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tier2CompileStats {
    pub known_2s_objects: usize,
    pub eligible_4s_objects: usize,
    pub guard_sites: usize,
    pub pure_2s_units: usize,
    pub mixed_units: usize,
    pub compile_ms: u64,
}

/// One specialized Tier 2 native entry point and whether it can trap to deopt.
#[derive(Clone, Copy)]
pub(crate) struct Tier2Entry {
    pub func: NativeSimFunc,
    pub has_guards: bool,
}

/// Metadata for one JIT-stubbed guarded dispatch slot.
#[derive(Clone, Copy)]
pub(crate) struct TrampolineEntry {
    #[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
    pub tier2_func: NativeSimFunc,
    pub tier1_func: NativeSimFunc,
    pub is_comb: bool,
}

/// Complete compiled Tier 2 machine-code bundle sharing Tier 1's physical state
/// offsets (`MemoryLayout_T2` differs only by `is_4states[a] = false` for `a in K`).
pub(crate) struct CompiledTier2Bundle {
    _jit_image: jit_mem::JitCode,
    pub comb: Option<Tier2Entry>,
    pub events: Vec<Option<Tier2Entry>>,
    pub comb_apply: Vec<Option<Tier2Entry>>,
    pub eval_only: HashMap<AbsoluteAddr, Tier2Entry>,
    pub apply: HashMap<AbsoluteAddr, Tier2Entry>,
    /// Precomputed `(extern_slot, fn_ptr)` patches for `ExternFunctionTable`
    /// (direct Tier 2 pointers for guard-free units, JIT trampoline stubs for
    /// guarded units on x86_64).
    pub slot_patches: Vec<(usize, usize)>,
    /// Trampoline table indexed by the `idx` immediate embedded in each JIT
    /// stub (or fallback Rust trampoline on non-x86_64).
    pub trampolines: Vec<TrampolineEntry>,
    pub known_2s: HashSet<AbsoluteAddr>,
    pub known_2s_offsets: HashMap<usize, AbsoluteAddr>,
    /// `(addr, mask_start, plane_size)` of `STABLE` mask planes of all `K`
    /// objects, re-verified at adoption time so objects that turned `X` while
    /// Tier 2 compiled in the background are batch-quarantined before launch.
    pub stable_mask_checks: Vec<(AbsoluteAddr, usize, usize)>,
    /// `(byte_offset, byte_len)` of `WORKING` and `SPARSE_WORKING` mask planes
    /// belonging to `K` that must be zeroed once when promoting to Tier 2.
    pub working_mask_zeros: Vec<(usize, usize)>,
    pub deopt_table: DeoptTable,
    pub required_state_size: usize,
    pub stats: Tier2CompileStats,
}

// Safety: `JitCode` owns an immutable executable mapping (Send+Sync), and all
// `NativeSimFunc` pointers refer strictly into `_jit_image`.
unsafe impl Send for CompiledTier2Bundle {}
unsafe impl Sync for CompiledTier2Bundle {}

#[derive(Clone, Copy, Debug)]
struct SpecializeResult {
    unit_four_state: bool,
    has_guards: bool,
}

fn imm_u64_known(val: &SIRValue) -> Option<u64> {
    if !val.mask.is_zero() {
        return None;
    }
    let digits = val.payload.to_u64_digits();
    (digits.len() <= 1).then(|| digits.first().copied().unwrap_or(0))
}

/// Fold provably monotonic `1` startup latches (`comb_fired`,
/// `comb_initialized`, etc.) into constant `1` and prune dead startup arms.
fn fold_monotonic_ones(
    unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    monotonic_ones: &HashSet<AbsoluteAddr>,
) {
    if monotonic_ones.is_empty() || unit.blocks.is_empty() {
        return;
    }

    let mut folded_any = false;
    let mut const_vals: HashMap<RegisterId, u64> = HashMap::default();
    for block in unit.blocks.values_mut() {
        for inst in &mut block.instructions {
            match inst {
                SIRInstruction::Load(dst, addr, SIROffset::Static(0), 1)
                    if addr.region == STABLE_REGION
                        && monotonic_ones.contains(&addr.absolute_addr()) =>
                {
                    let dst = *dst;
                    *inst = SIRInstruction::Imm(dst, SIRValue::new(1u8));
                    const_vals.insert(dst, 1);
                    folded_any = true;
                }
                SIRInstruction::Imm(dst, val) => {
                    if let Some(v) = imm_u64_known(val) {
                        const_vals.insert(*dst, v);
                    }
                }
                _ => {}
            }
        }
    }
    if !folded_any {
        return;
    }

    // BFS from entry folding constant ops, muxes, and branches.
    let mut visited = HashSet::default();
    let mut queue = VecDeque::new();
    visited.insert(unit.entry_block_id);
    queue.push_back(unit.entry_block_id);

    while let Some(bid) = queue.pop_front() {
        let Some(block) = unit.blocks.get_mut(&bid) else {
            continue;
        };
        for inst in &mut block.instructions {
            match inst {
                SIRInstruction::Imm(dst, val) => {
                    if let Some(v) = imm_u64_known(val) {
                        const_vals.insert(*dst, v);
                    }
                }
                SIRInstruction::Unary(dst, op, src) => {
                    if let Some(&sv) = const_vals.get(src) {
                        let out = match op {
                            UnaryOp::Ident | UnaryOp::ToTwoState => Some(sv),
                            UnaryOp::LogicNot => Some(u64::from(sv == 0)),
                            _ => None,
                        };
                        if let Some(v) = out {
                            const_vals.insert(*dst, v);
                        }
                    }
                }
                SIRInstruction::Binary(dst, lhs, op, rhs) => {
                    if let (Some(&lv), Some(&rv)) = (const_vals.get(lhs), const_vals.get(rhs)) {
                        let out = match op {
                            BinaryOp::Eq | BinaryOp::EqCase => Some(u64::from(lv == rv)),
                            BinaryOp::Ne | BinaryOp::NeCase => Some(u64::from(lv != rv)),
                            BinaryOp::And => Some(lv & rv),
                            BinaryOp::Or => Some(lv | rv),
                            BinaryOp::LogicAnd => Some(u64::from(lv != 0 && rv != 0)),
                            BinaryOp::LogicOr => Some(u64::from(lv != 0 || rv != 0)),
                            _ => None,
                        };
                        if let Some(v) = out {
                            const_vals.insert(*dst, v);
                        }
                    }
                }
                SIRInstruction::Mux(dst, cond, then_v, else_v) => {
                    if let Some(&cv) = const_vals.get(cond) {
                        let live = if cv != 0 { *then_v } else { *else_v };
                        let dst = *dst;
                        *inst = SIRInstruction::Unary(dst, UnaryOp::Ident, live);
                        if let Some(&lv) = const_vals.get(&live) {
                            const_vals.insert(dst, lv);
                        }
                    }
                }
                _ => {}
            }
        }
        match &mut block.terminator {
            SIRTerminator::Jump(target, _) => {
                if visited.insert(*target) {
                    queue.push_back(*target);
                }
            }
            SIRTerminator::Branch {
                cond,
                true_block,
                false_block,
            } => {
                if let Some(&cv) = const_vals.get(cond) {
                    let (target, args) = if cv != 0 {
                        (true_block.0, std::mem::take(&mut true_block.1))
                    } else {
                        (false_block.0, std::mem::take(&mut false_block.1))
                    };
                    block.terminator = SIRTerminator::Jump(target, args);
                    if visited.insert(target) {
                        queue.push_back(target);
                    }
                } else {
                    if visited.insert(true_block.0) {
                        queue.push_back(true_block.0);
                    }
                    if visited.insert(false_block.0) {
                        queue.push_back(false_block.0);
                    }
                }
            }
            SIRTerminator::Switch { cases, default, .. } => {
                for case in cases.iter() {
                    if visited.insert(case.target) {
                        queue.push_back(case.target);
                    }
                }
                if visited.insert(*default) {
                    queue.push_back(*default);
                }
            }
            SIRTerminator::Return | SIRTerminator::Error(_) => {}
        }
    }

    unit.blocks.retain(|bid, _| visited.contains(bid));
    crate::optimizer::sir::remove_dead_sir_definitions(unit);
}

fn prune_unreachable_blocks(unit: &mut ExecutionUnit<RegionedAbsoluteAddr>) {
    if unit.blocks.is_empty() {
        return;
    }
    let mut visited = HashSet::default();
    let mut queue = VecDeque::new();
    visited.insert(unit.entry_block_id);
    queue.push_back(unit.entry_block_id);
    while let Some(bid) = queue.pop_front() {
        let Some(block) = unit.blocks.get(&bid) else {
            continue;
        };
        match &block.terminator {
            SIRTerminator::Jump(target, _) => {
                if visited.insert(*target) {
                    queue.push_back(*target);
                }
            }
            SIRTerminator::Branch {
                true_block,
                false_block,
                ..
            } => {
                if visited.insert(true_block.0) {
                    queue.push_back(true_block.0);
                }
                if visited.insert(false_block.0) {
                    queue.push_back(false_block.0);
                }
            }
            SIRTerminator::Switch { cases, default, .. } => {
                for case in cases {
                    if visited.insert(case.target) {
                        queue.push_back(case.target);
                    }
                }
                if visited.insert(*default) {
                    queue.push_back(*default);
                }
            }
            SIRTerminator::Return | SIRTerminator::Error(_) => {}
        }
    }
    unit.blocks.retain(|bid, _| visited.contains(bid));
}

/// Rewrite constant-RHS `EqWildcard`/`NeWildcard` into explicit two-state
/// `(lhs & compare_mask) ==/!= expected` whenever `lhs` is proven two-state.
fn rewrite_wildcard_patterns_for_known_lhs(
    unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    known_2s_regs: &HashSet<RegisterId>,
) {
    let mut imm_patterns: HashMap<RegisterId, (BigUint, BigUint)> = HashMap::default();
    let mut next_reg = unit.register_map.keys().map(|r| r.0 + 1).max().unwrap_or(0);

    for block in unit.blocks.values() {
        for inst in &block.instructions {
            if let SIRInstruction::Imm(dst, val) = inst
                && !val.mask.is_zero()
            {
                imm_patterns.insert(*dst, (val.payload.clone(), val.mask.clone()));
            }
        }
    }
    if imm_patterns.is_empty() {
        return;
    }

    let mut alloc_reg = |width: usize, map: &mut HashMap<RegisterId, RegisterType>| {
        let id = RegisterId(next_reg);
        next_reg += 1;
        map.insert(
            id,
            RegisterType::Bit {
                width,
                signed: false,
            },
        );
        id
    };

    let block_ids: Vec<BlockId> = unit.blocks.keys().copied().collect();
    for bid in block_ids {
        let has_rewrite = unit.blocks[&bid].instructions.iter().any(|inst| {
            matches!(
                inst,
                SIRInstruction::Binary(_, lhs, BinaryOp::EqWildcard | BinaryOp::NeWildcard, rhs)
                    if known_2s_regs.contains(lhs) && imm_patterns.contains_key(rhs)
            )
        });
        if !has_rewrite {
            continue;
        }
        let old_insts = std::mem::take(&mut unit.blocks.get_mut(&bid).unwrap().instructions);
        let mut new_insts = Vec::with_capacity(old_insts.len() + 8);
        for inst in old_insts {
            if let SIRInstruction::Binary(
                dst,
                lhs,
                op @ (BinaryOp::EqWildcard | BinaryOp::NeWildcard),
                rhs,
            ) = inst
                && known_2s_regs.contains(&lhs)
                && let Some((payload, mask)) = imm_patterns.get(&rhs)
            {
                let lhs_w = unit.register_map.get(&lhs).map_or(0, RegisterType::width);
                let rhs_w = unit.register_map.get(&rhs).map_or(0, RegisterType::width);
                let width = lhs_w.max(rhs_w);
                if width > 0 {
                    let full = (BigUint::from(1u8) << width) - BigUint::from(1u8);
                    let rhs_mask = mask & &full;
                    let compare_mask = &full ^ &rhs_mask;
                    let expected = payload & &compare_mask;
                    let cmp_op = if op == BinaryOp::EqWildcard {
                        BinaryOp::Eq
                    } else {
                        BinaryOp::Ne
                    };
                    if compare_mask.is_zero() {
                        let val = u8::from(op == BinaryOp::EqWildcard);
                        new_insts.push(SIRInstruction::Imm(dst, SIRValue::new(val)));
                    } else {
                        let r_mask = alloc_reg(width, &mut unit.register_map);
                        let r_exp = alloc_reg(width, &mut unit.register_map);
                        let r_and = alloc_reg(width, &mut unit.register_map);
                        new_insts.push(SIRInstruction::Imm(r_mask, SIRValue::new(compare_mask)));
                        new_insts.push(SIRInstruction::Imm(r_exp, SIRValue::new(expected)));
                        new_insts.push(SIRInstruction::Binary(r_and, lhs, BinaryOp::And, r_mask));
                        new_insts.push(SIRInstruction::Binary(dst, r_and, cmp_op, r_exp));
                    }
                    continue;
                }
            }
            new_insts.push(inst);
        }
        unit.blocks.get_mut(&bid).unwrap().instructions = new_insts;
    }
}

/// Split `bid` right before `split_idx`, inserting `guard_insts` and a branch
/// `Branch { cond: trap_cond, true_block: deopt_bid, false_block: cont_bid }`.
/// Returns `cont_bid` (which receives `instructions[split_idx..]` and the
/// original terminator).
fn split_block_for_deopt(
    unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    bid: BlockId,
    split_idx: usize,
    guard_insts: Vec<SIRInstruction<RegionedAbsoluteAddr>>,
    trap_cond: RegisterId,
    site_id: u32,
    next_block: &mut usize,
) -> BlockId {
    let deopt_bid = BlockId(*next_block);
    *next_block += 1;
    let cont_bid = BlockId(*next_block);
    *next_block += 1;

    let block = unit.blocks.get_mut(&bid).expect("block exists");
    let tail_insts = block.instructions.split_off(split_idx);
    let orig_term = std::mem::replace(
        &mut block.terminator,
        SIRTerminator::Branch {
            cond: trap_cond,
            true_block: (deopt_bid, Vec::new()),
            false_block: (cont_bid, Vec::new()),
        },
    );
    block.instructions.extend(guard_insts);

    unit.blocks.insert(
        deopt_bid,
        BasicBlock {
            id: deopt_bid,
            params: Vec::new(),
            instructions: Vec::new(),
            terminator: SIRTerminator::Error(encode_deopt_status(site_id)),
        },
    );
    unit.blocks.insert(
        cont_bid,
        BasicBlock {
            id: cont_bid,
            params: Vec::new(),
            instructions: tail_insts,
            terminator: orig_term,
        },
    );
    cont_bid
}

fn offset_dynamic_regs(offset: &SIROffset) -> [Option<RegisterId>; 2] {
    match offset {
        SIROffset::Static(_) | SIROffset::PackedElements { .. } => [None, None],
        SIROffset::Dynamic(r) | SIROffset::ElementRun { index: r, .. } => [Some(*r), None],
        SIROffset::Element {
            index,
            dynamic_bit_offset,
            ..
        } => [Some(*index), *dynamic_bit_offset],
    }
}

fn replace_offset_reg(offset: &mut SIROffset, old: RegisterId, new: RegisterId) {
    match offset {
        SIROffset::Static(_) | SIROffset::PackedElements { .. } => {}
        SIROffset::Dynamic(r) | SIROffset::ElementRun { index: r, .. } => {
            if *r == old {
                *r = new;
            }
        }
        SIROffset::Element {
            index,
            dynamic_bit_offset,
            ..
        } => {
            if *index == old {
                *index = new;
            }
            if let Some(d) = dynamic_bit_offset
                && *d == old
            {
                *d = new;
            }
        }
    }
}

/// Specialize one merged pure-RTL execution unit in place against `profile`
/// and `layout_t2`, inserting minimal deoptimization guards at X-source
/// boundaries into `K`.
fn specialize_sir_unit(
    unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    layout_t2: &MemoryLayout,
    profile: &SpeculativeProfile,
    allow_speculative_div: bool,
    deopt_table: &mut DeoptTable,
) -> SpecializeResult {
    fold_monotonic_ones(unit, &profile.monotonic_ones);

    let mut next_reg = unit.register_map.keys().map(|r| r.0 + 1).max().unwrap_or(0);
    let mut next_block = unit.blocks.keys().map(|b| b.0 + 1).max().unwrap_or(0);
    let mut alloc_reg = |map: &mut HashMap<RegisterId, RegisterType>, ty: RegisterType| {
        let id = RegisterId(next_reg);
        next_reg += 1;
        map.insert(id, ty);
        id
    };

    let mut guarded_div_rems: HashSet<RegisterId> = HashSet::default();
    let mut has_guards = false;

    // Step 1: Optional div/rem zero-divisor guards (propagates 2-state through
    // divisions on known-2-state operands when `rhs != 0`).
    if allow_speculative_div {
        for _ in 0..4 {
            let r_2s = celox_sir_opt::optimizer::known_two_state_registers_with_objects(
                unit,
                &profile.all_known_2s,
                &guarded_div_rems,
            );
            let mut nonzero_imms: HashSet<RegisterId> = HashSet::default();
            for block in unit.blocks.values() {
                for inst in &block.instructions {
                    if let SIRInstruction::Imm(dst, val) = inst
                        && val.mask.is_zero()
                        && !val.payload.is_zero()
                    {
                        nonzero_imms.insert(*dst);
                    }
                }
            }
            let mut div_sites: Vec<(BlockId, usize, RegisterId, RegisterId)> = Vec::new();
            let mut block_ids: Vec<BlockId> = unit.blocks.keys().copied().collect();
            block_ids.sort_unstable();
            for bid in block_ids {
                for (idx, inst) in unit.blocks[&bid].instructions.iter().enumerate() {
                    if let SIRInstruction::Binary(
                        dst,
                        lhs,
                        BinaryOp::DivU | BinaryOp::DivS | BinaryOp::RemU | BinaryOp::RemS,
                        rhs,
                    ) = inst
                        && r_2s.contains(lhs)
                        && r_2s.contains(rhs)
                        && !nonzero_imms.contains(rhs)
                        && !guarded_div_rems.contains(dst)
                        && unit
                            .register_map
                            .get(rhs)
                            .is_some_and(|ty| ty.width() > 0 && ty.width() <= 64)
                    {
                        div_sites.push((bid, idx, *dst, *rhs));
                    }
                }
            }
            if div_sites.is_empty() {
                break;
            }
            // Group by block and process from last index to first so splitting
            // preserves earlier indices in the same block!
            div_sites.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
            for (bid, idx, dst, rhs) in div_sites {
                let rhs_w = unit.register_map[&rhs].width();
                let zero = alloc_reg(
                    &mut unit.register_map,
                    RegisterType::Bit {
                        width: rhs_w,
                        signed: false,
                    },
                );
                let is_zero = alloc_reg(
                    &mut unit.register_map,
                    RegisterType::Bit {
                        width: 1,
                        signed: false,
                    },
                );
                let site_id = deopt_table.push(DeoptKind::DivZero, Vec::new());
                split_block_for_deopt(
                    unit,
                    bid,
                    idx,
                    vec![
                        SIRInstruction::Imm(zero, SIRValue::new(0u64)),
                        SIRInstruction::Binary(is_zero, rhs, BinaryOp::Eq, zero),
                    ],
                    is_zero,
                    site_id,
                    &mut next_block,
                );
                guarded_div_rems.insert(dst);
                has_guards = true;
            }
        }
    }

    // Step 2: Compute known-2-state register set and insert minimal guards at
    // every `Store(addr in K, ...)` whose value or dynamic index is NOT proven
    // two-state. Reuse the validated two-state register when the same SSA
    // register is stored multiple times along the same split block chain.
    let mut r_2s = celox_sir_opt::optimizer::known_two_state_registers_with_objects(
        unit,
        &profile.all_known_2s,
        &guarded_div_rems,
    );
    let mut unknown_imms: HashSet<RegisterId> = HashSet::default();
    for block in unit.blocks.values() {
        for inst in &block.instructions {
            if let SIRInstruction::Imm(dst, val) = inst
                && !val.mask.is_zero()
            {
                unknown_imms.insert(*dst);
            }
        }
    }

    let mut block_ids: Vec<BlockId> = unit.blocks.keys().copied().collect();
    block_ids.sort_unstable();
    let mut truncated_any = false;

    for orig_bid in block_ids {
        let mut cur_bid = orig_bid;
        let mut cursor = 0usize;
        let mut guarded_in_chain: HashMap<RegisterId, (RegisterId, u32)> = HashMap::default();
        while let Some(block) = unit.blocks.get(&cur_bid) {
            if cursor >= block.instructions.len() {
                break;
            }
            let inst_info = match &block.instructions[cursor] {
                SIRInstruction::Store(addr, offset, width, src, ..)
                    if profile.known_2s.contains(&addr.absolute_addr()) =>
                {
                    let dyn_regs = offset_dynamic_regs(offset);
                    let unguarded_idx = dyn_regs.into_iter().flatten().find(|r| !r_2s.contains(r));
                    let unguarded_src = (*width > 0 && !r_2s.contains(src)).then_some(*src);
                    if unguarded_idx.is_some() || unguarded_src.is_some() {
                        Some((addr.absolute_addr(), unguarded_idx, unguarded_src))
                    } else {
                        None
                    }
                }
                _ => None,
            };
            let Some((abs_addr, unguarded_idx, unguarded_src)) = inst_info else {
                cursor += 1;
                continue;
            };

            // Guard an unguarded dynamic offset register first (if any), then
            // re-inspect the same `Store` in `cont_bid` for `unguarded_src`.
            if let Some(idx_reg) = unguarded_idx {
                if let Some(&(clean, site_id)) = guarded_in_chain.get(&idx_reg) {
                    let objs = &mut deopt_table.sites[site_id as usize].objects;
                    if !objs.contains(&abs_addr) {
                        objs.push(abs_addr);
                    }
                    if let SIRInstruction::Store(_, offset, ..) =
                        &mut unit.blocks.get_mut(&cur_bid).unwrap().instructions[cursor]
                    {
                        replace_offset_reg(offset, idx_reg, clean);
                    }
                    continue;
                }
                if unknown_imms.contains(&idx_reg) {
                    let site_id = deopt_table.push(DeoptKind::ColdUnknownImm, vec![abs_addr]);
                    let block = unit.blocks.get_mut(&cur_bid).unwrap();
                    block.instructions.truncate(cursor);
                    block.terminator = SIRTerminator::Error(encode_deopt_status(site_id));
                    has_guards = true;
                    truncated_any = true;
                    break;
                }
                let idx_ty = unit.register_map[&idx_reg].clone();
                let clean = alloc_reg(
                    &mut unit.register_map,
                    RegisterType::Bit {
                        width: idx_ty.width(),
                        signed: idx_ty.is_signed(),
                    },
                );
                let is_x = alloc_reg(
                    &mut unit.register_map,
                    RegisterType::Bit {
                        width: 1,
                        signed: false,
                    },
                );
                let site_id = deopt_table.push(DeoptKind::StoreX, vec![abs_addr]);
                let cont_bid = split_block_for_deopt(
                    unit,
                    cur_bid,
                    cursor,
                    vec![
                        SIRInstruction::Unary(clean, UnaryOp::ToTwoState, idx_reg),
                        SIRInstruction::Binary(is_x, idx_reg, BinaryOp::NeCase, clean),
                    ],
                    is_x,
                    site_id,
                    &mut next_block,
                );
                if let SIRInstruction::Store(_, offset, ..) =
                    &mut unit.blocks.get_mut(&cont_bid).unwrap().instructions[0]
                {
                    replace_offset_reg(offset, idx_reg, clean);
                }
                r_2s.insert(clean);
                guarded_in_chain.insert(idx_reg, (clean, site_id));
                has_guards = true;
                cur_bid = cont_bid;
                cursor = 0;
                continue;
            }

            if let Some(src_reg) = unguarded_src {
                if let Some(&(clean, site_id)) = guarded_in_chain.get(&src_reg) {
                    let objs = &mut deopt_table.sites[site_id as usize].objects;
                    if !objs.contains(&abs_addr) {
                        objs.push(abs_addr);
                    }
                    if let SIRInstruction::Store(_, _, _, store_src, ..) =
                        &mut unit.blocks.get_mut(&cur_bid).unwrap().instructions[cursor]
                    {
                        *store_src = clean;
                    }
                    cursor += 1;
                    continue;
                }
                if unknown_imms.contains(&src_reg) {
                    let site_id = deopt_table.push(DeoptKind::ColdUnknownImm, vec![abs_addr]);
                    let block = unit.blocks.get_mut(&cur_bid).unwrap();
                    block.instructions.truncate(cursor);
                    block.terminator = SIRTerminator::Error(encode_deopt_status(site_id));
                    has_guards = true;
                    truncated_any = true;
                    break;
                }
                let src_ty = unit.register_map[&src_reg].clone();
                let clean = alloc_reg(
                    &mut unit.register_map,
                    RegisterType::Bit {
                        width: src_ty.width(),
                        signed: src_ty.is_signed(),
                    },
                );
                let is_x = alloc_reg(
                    &mut unit.register_map,
                    RegisterType::Bit {
                        width: 1,
                        signed: false,
                    },
                );
                let site_id = deopt_table.push(DeoptKind::StoreX, vec![abs_addr]);
                let cont_bid = split_block_for_deopt(
                    unit,
                    cur_bid,
                    cursor,
                    vec![
                        SIRInstruction::Unary(clean, UnaryOp::ToTwoState, src_reg),
                        SIRInstruction::Binary(is_x, src_reg, BinaryOp::NeCase, clean),
                    ],
                    is_x,
                    site_id,
                    &mut next_block,
                );
                if let SIRInstruction::Store(_, _, _, store_src, ..) =
                    &mut unit.blocks.get_mut(&cont_bid).unwrap().instructions[0]
                {
                    *store_src = clean;
                }
                r_2s.insert(clean);
                guarded_in_chain.insert(src_reg, (clean, site_id));
                has_guards = true;
                cur_bid = cont_bid;
                cursor = 1;
                continue;
            }

            cursor += 1;
        }
    }

    if truncated_any {
        prune_unreachable_blocks(unit);
        crate::optimizer::sir::remove_dead_sir_definitions(unit);
    }

    // Step 3: Rewrite constant-pattern wildcards whose LHS is known 2-state.
    let r_2s = celox_sir_opt::optimizer::known_two_state_registers_with_objects(
        unit,
        &profile.all_known_2s,
        &guarded_div_rems,
    );
    rewrite_wildcard_patterns_for_known_lhs(unit, &r_2s);

    // Step 4: Recompute `r_2s`, downgrade `Logic -> Bit` on `r_2s`, and
    // simplify redundant `ToTwoState` / `EqCase` / `NeCase` on known 2-state
    // operands.
    let r_2s = celox_sir_opt::optimizer::known_two_state_registers_with_objects(
        unit,
        &profile.all_known_2s,
        &guarded_div_rems,
    );
    for &reg in &r_2s {
        if let Some(ty) = unit.register_map.get_mut(&reg)
            && let RegisterType::Logic { width } = *ty
        {
            *ty = RegisterType::Bit {
                width,
                signed: false,
            };
        }
    }
    for block in unit.blocks.values_mut() {
        for inst in &mut block.instructions {
            match inst {
                SIRInstruction::Unary(dst, op @ UnaryOp::ToTwoState, src) if r_2s.contains(src) => {
                    let _ = dst;
                    *op = UnaryOp::Ident;
                }
                SIRInstruction::Binary(_, lhs, op @ BinaryOp::EqCase, rhs)
                    if r_2s.contains(lhs) && r_2s.contains(rhs) =>
                {
                    *op = BinaryOp::Eq;
                }
                SIRInstruction::Binary(_, lhs, op @ BinaryOp::NeCase, rhs)
                    if r_2s.contains(lhs) && r_2s.contains(rhs) =>
                {
                    *op = BinaryOp::Ne;
                }
                _ => {}
            }
        }
    }
    prune_unreachable_blocks(unit);
    crate::optimizer::sir::remove_dead_sir_definitions(unit);

    // Step 5: Decide whether this unit is now 100% pure two-state (so it can
    // run two-state SIR optimization and two-state x86 ISel with zero 4-state
    // overhead).
    let needs_four_state = unit_requires_four_state(unit, layout_t2);
    if !needs_four_state {
        celox_sir::two_state::canonicalize_unit(unit);
        crate::optimizer::sir::remove_dead_sir_definitions(unit);
    }

    SpecializeResult {
        unit_four_state: needs_four_state,
        has_guards,
    }
}

fn unit_requires_four_state(
    unit: &ExecutionUnit<RegionedAbsoluteAddr>,
    layout_t2: &MemoryLayout,
) -> bool {
    let is_4s_addr = |addr: &RegionedAbsoluteAddr| {
        layout_t2
            .is_4states
            .get(&addr.absolute_addr())
            .copied()
            .unwrap_or(false)
    };
    let is_logic_reg =
        |reg: &RegisterId| matches!(unit.register_map.get(reg), Some(RegisterType::Logic { .. }));
    for block in unit.blocks.values() {
        if block.params.iter().any(is_logic_reg) {
            return true;
        }
        for inst in &block.instructions {
            if inst.defined_register().is_some_and(|r| is_logic_reg(&r)) {
                return true;
            }
            match inst {
                SIRInstruction::Imm(_, val) if !val.mask.is_zero() => return true,
                SIRInstruction::Load(_, addr, ..) | SIRInstruction::Store(addr, ..)
                    if is_4s_addr(addr) =>
                {
                    return true;
                }
                SIRInstruction::Commit(src, dst, ..) if is_4s_addr(src) || is_4s_addr(dst) => {
                    return true;
                }
                SIRInstruction::Unary(_, UnaryOp::FromPlanes | UnaryOp::ToPlanes, _) => {
                    return true;
                }
                SIRInstruction::Binary(_, _, BinaryOp::EqWildcard | BinaryOp::NeWildcard, _) => {
                    return true;
                }
                _ => {}
            }
        }
    }
    false
}

/// Returns `true` if there is any control-flow path from `entry_block_id` that
/// executes an instruction satisfying `is_forbidden_write` and subsequently
/// reaches a deoptimization exit (`SIRTerminator::Error(deopt)`).
fn has_forbidden_write_before_deopt(
    unit: &ExecutionUnit<RegionedAbsoluteAddr>,
    is_forbidden_write: impl Fn(&SIRInstruction<RegionedAbsoluteAddr>) -> bool,
) -> bool {
    let mut deopt_blocks = HashSet::default();
    let mut preds: HashMap<BlockId, Vec<BlockId>> = HashMap::default();
    for (&bid, block) in &unit.blocks {
        match &block.terminator {
            SIRTerminator::Error(code) if decode_deopt_site(*code).is_some() => {
                deopt_blocks.insert(bid);
            }
            SIRTerminator::Jump(target, _) => {
                preds.entry(*target).or_default().push(bid);
            }
            SIRTerminator::Branch {
                true_block,
                false_block,
                ..
            } => {
                preds.entry(true_block.0).or_default().push(bid);
                preds.entry(false_block.0).or_default().push(bid);
            }
            SIRTerminator::Switch { cases, default, .. } => {
                for case in cases {
                    preds.entry(case.target).or_default().push(bid);
                }
                preds.entry(*default).or_default().push(bid);
            }
            SIRTerminator::Return | SIRTerminator::Error(_) => {}
        }
    }
    if deopt_blocks.is_empty() {
        return false;
    }

    // Reverse BFS to find blocks from which a deopt block is reachable.
    let mut can_reach_deopt = deopt_blocks.clone();
    let mut rev_queue: VecDeque<BlockId> = deopt_blocks.iter().copied().collect();
    while let Some(bid) = rev_queue.pop_front() {
        if let Some(ps) = preds.get(&bid) {
            for &p in ps {
                if can_reach_deopt.insert(p) {
                    rev_queue.push_back(p);
                }
            }
        }
    }
    if !can_reach_deopt.contains(&unit.entry_block_id) {
        return false;
    }

    // Forward reachability tracking `(bid, dirty)`.
    let mut seen: HashSet<(BlockId, bool)> = HashSet::default();
    let mut queue = VecDeque::new();
    seen.insert((unit.entry_block_id, false));
    queue.push_back((unit.entry_block_id, false));
    while let Some((bid, mut dirty)) = queue.pop_front() {
        let Some(block) = unit.blocks.get(&bid) else {
            continue;
        };
        if !dirty && block.instructions.iter().any(&is_forbidden_write) {
            dirty = true;
        }
        match &block.terminator {
            SIRTerminator::Error(code) if decode_deopt_site(*code).is_some() => {
                if dirty {
                    return true;
                }
            }
            SIRTerminator::Jump(target, _) => {
                if can_reach_deopt.contains(target) && seen.insert((*target, dirty)) {
                    queue.push_back((*target, dirty));
                }
            }
            SIRTerminator::Branch {
                true_block,
                false_block,
                ..
            } => {
                for target in [true_block.0, false_block.0] {
                    if can_reach_deopt.contains(&target) && seen.insert((target, dirty)) {
                        queue.push_back((target, dirty));
                    }
                }
            }
            SIRTerminator::Switch { cases, default, .. } => {
                for case in cases {
                    if can_reach_deopt.contains(&case.target) && seen.insert((case.target, dirty)) {
                        queue.push_back((case.target, dirty));
                    }
                }
                if can_reach_deopt.contains(default) && seen.insert((*default, dirty)) {
                    queue.push_back((*default, dirty));
                }
            }
            SIRTerminator::Return | SIRTerminator::Error(_) => {}
        }
    }
    false
}

fn writes_any_stable(inst: &SIRInstruction<RegionedAbsoluteAddr>) -> bool {
    match inst {
        SIRInstruction::Store(addr, ..) => addr.region == STABLE_REGION,
        SIRInstruction::Commit(_, dst, ..) => dst.region == STABLE_REGION,
        SIRInstruction::RuntimeEvent { .. }
        | SIRInstruction::CombCaptureEvent { .. }
        | SIRInstruction::CombCaptureEnableIfChanged { .. } => true,
        SIRInstruction::ExternCall { func, .. } => {
            NativeMemoryOp::decode(*func).is_some_and(|op| op.state_store_bytes().is_some())
        }
        _ => false,
    }
}

/// Compute whether `unit` (a combinational settle / partial-cone unit) can
/// execute a non-idempotent side effect before reaching a deoptimization guard.
///
/// On combinational deoptimization, `handle_trampoline_deopt` marks every
/// settle partition and wait flag dirty (`mark_all_partitions_and_waits`) and
/// immediately re-executes Tier 1 on the same state image. Re-execution is
/// bit-exact whenever no `RuntimeEvent`/`CombCaptureEvent`/triggered store and
/// no `STABLE` store to an upward-exposed data read (closed under physical
/// storage aliasing) can execute before a deopt trap. Pure settle-flag
/// change-detection reads (`old != new` feeding only `settle.flags` stores)
/// are exempt because deopt marks all settle flags unconditionally.
fn comb_verify_and_annotate(
    unit: &ExecutionUnit<RegionedAbsoluteAddr>,
    layout_t2: &MemoryLayout,
    settle_info: Option<(AbsoluteAddr, usize)>,
    deopt_table: &mut DeoptTable,
    failed_deopt_sites: Option<&mut Vec<u32>>,
) -> bool {
    let settle_flags = settle_info.map(|(a, _)| a);
    let num_partitions = settle_info.map(|(_, n)| n).unwrap_or(0);
    // 1. Identify pure `settle.flags` publish blocks and registers used solely
    //    to decide whether to set `settle.flags`.
    let max_reg = unit.register_map.keys().map(|r| r.0 + 1).max().unwrap_or(0);
    let mut defs: Vec<Option<&SIRInstruction<RegionedAbsoluteAddr>>> = vec![None; max_reg];
    for block in unit.blocks.values() {
        for inst in &block.instructions {
            if let Some(dst) = inst.defined_register()
                && dst.0 < max_reg
            {
                defs[dst.0] = Some(inst);
            }
        }
    }

    let mut pure_publish_blocks: HashSet<BlockId> = HashSet::default();
    let mut pure_publish_target: HashMap<BlockId, BlockId> = HashMap::default();
    if let Some(flags_addr) = settle_flags {
        // First collect all blocks whose instructions only touch `settle.flags`
        // (no other state stores, no RuntimeEvent, no Error/Return).
        let is_flags_only_block = |block: &BasicBlock<RegionedAbsoluteAddr>| -> bool {
            block.instructions.iter().all(|inst| match inst {
                SIRInstruction::Imm(..)
                | SIRInstruction::Unary(..)
                | SIRInstruction::Binary(..)
                | SIRInstruction::Slice(..)
                | SIRInstruction::Concat(..)
                | SIRInstruction::Mux(..) => true,
                SIRInstruction::Load(_, addr, ..) => {
                    addr.region == STABLE_REGION && addr.absolute_addr() == flags_addr
                }
                SIRInstruction::Store(addr, _, _, _, triggers, sites) => {
                    addr.region == STABLE_REGION
                        && addr.absolute_addr() == flags_addr
                        && triggers.is_empty()
                        && sites.is_empty()
                }
                _ => false,
            })
        };
        for (&bid, block) in &unit.blocks {
            if block.params.is_empty()
                && is_flags_only_block(block)
                && !matches!(
                    block.terminator,
                    SIRTerminator::Return | SIRTerminator::Error(_)
                )
            {
                pure_publish_blocks.insert(bid);
            }
        }
        // Single-block publish targets (`Jump(target, [])`).
        for &bid in &pure_publish_blocks {
            if let Some(block) = unit.blocks.get(&bid)
                && let SIRTerminator::Jump(target, args) = &block.terminator
                && args.is_empty()
            {
                pure_publish_target.insert(bid, *target);
            }
        }
        // Propagate multi-block pure-publish regions that collapse to a single
        // post-dominating `target` without side effects other than `settle.flags`.
        let resolve = |mut b: BlockId, map: &HashMap<BlockId, BlockId>| -> BlockId {
            for _ in 0..256 {
                if let Some(&next) = map.get(&b)
                    && next != b
                {
                    b = next;
                } else {
                    break;
                }
            }
            b
        };
        let mut changed = true;
        while changed {
            changed = false;
            for &bid in &pure_publish_blocks {
                let Some(block) = unit.blocks.get(&bid) else {
                    continue;
                };
                let resolved = match &block.terminator {
                    SIRTerminator::Jump(t, args) if args.is_empty() => {
                        Some(resolve(*t, &pure_publish_target))
                    }
                    SIRTerminator::Branch {
                        true_block: (t, ta),
                        false_block: (f, fa),
                        ..
                    } if ta.is_empty() && fa.is_empty() => {
                        let rt = resolve(*t, &pure_publish_target);
                        let rf = resolve(*f, &pure_publish_target);
                        (rt == rf).then_some(rt)
                    }
                    _ => None,
                };
                if let Some(target) = resolved
                    && target != bid
                    && pure_publish_target.get(&bid).copied() != Some(target)
                {
                    pure_publish_target.insert(bid, target);
                    changed = true;
                }
            }
        }
    }

    // Mark change-detection-only registers in one linear O(V + E) worklist
    // pass over dense register arrays instead of allocating per-register Vecs.
    let mut settle_change_only = vec![false; max_reg];
    if let Some(flags_addr) = settle_flags {
        let mut total_uses = vec![0u32; max_reg];
        let mut pending_uses = vec![0u32; max_reg];
        let mut has_other = vec![false; max_reg];
        for block in unit.blocks.values() {
            for inst in &block.instructions {
                let is_flags_store = matches!(
                    inst,
                    SIRInstruction::Store(addr, _, _, _, triggers, sites)
                        if addr.region == STABLE_REGION
                            && addr.absolute_addr() == flags_addr
                            && triggers.is_empty()
                            && sites.is_empty()
                );
                let is_pure = matches!(
                    inst,
                    SIRInstruction::Binary(..)
                        | SIRInstruction::Unary(..)
                        | SIRInstruction::Slice(..)
                        | SIRInstruction::Concat(..)
                        | SIRInstruction::Mux(..)
                );
                inst.for_each_use(|reg| {
                    if reg.0 < max_reg {
                        total_uses[reg.0] = total_uses[reg.0].saturating_add(1);
                        if is_flags_store {
                            // SettleFlagSink: already satisfied.
                        } else if is_pure {
                            pending_uses[reg.0] = pending_uses[reg.0].saturating_add(1);
                        } else {
                            has_other[reg.0] = true;
                        }
                    }
                });
            }
            match &block.terminator {
                SIRTerminator::Branch {
                    cond,
                    true_block,
                    false_block,
                } => {
                    let resolve_end = |b: BlockId| -> BlockId {
                        let mut cur = b;
                        for _ in 0..256 {
                            if let Some(&next) = pure_publish_target.get(&cur)
                                && next != cur
                            {
                                cur = next;
                            } else {
                                break;
                            }
                        }
                        cur
                    };
                    let is_publish_branch = true_block.1.is_empty()
                        && false_block.1.is_empty()
                        && (pure_publish_target.contains_key(&true_block.0)
                            || pure_publish_target.contains_key(&false_block.0))
                        && resolve_end(true_block.0) == resolve_end(false_block.0);
                    if cond.0 < max_reg {
                        total_uses[cond.0] = total_uses[cond.0].saturating_add(1);
                        if !is_publish_branch {
                            has_other[cond.0] = true;
                        }
                    }
                    for &arg in true_block.1.iter().chain(&false_block.1) {
                        if arg.0 < max_reg {
                            total_uses[arg.0] = total_uses[arg.0].saturating_add(1);
                            has_other[arg.0] = true;
                        }
                    }
                }
                SIRTerminator::Jump(_, args) => {
                    for &arg in args {
                        if arg.0 < max_reg {
                            total_uses[arg.0] = total_uses[arg.0].saturating_add(1);
                            has_other[arg.0] = true;
                        }
                    }
                }
                SIRTerminator::Switch { selector, .. } => {
                    if selector.0 < max_reg {
                        total_uses[selector.0] = total_uses[selector.0].saturating_add(1);
                        has_other[selector.0] = true;
                    }
                }
                SIRTerminator::Return | SIRTerminator::Error(_) => {}
            }
        }
        let mut worklist = Vec::new();
        for r in 0..max_reg {
            if total_uses[r] > 0 && pending_uses[r] == 0 && !has_other[r] {
                settle_change_only[r] = true;
                worklist.push(RegisterId(r));
            }
        }
        while let Some(dst) = worklist.pop() {
            if let Some(inst) = defs[dst.0]
                && matches!(
                    inst,
                    SIRInstruction::Binary(..)
                        | SIRInstruction::Unary(..)
                        | SIRInstruction::Slice(..)
                        | SIRInstruction::Concat(..)
                        | SIRInstruction::Mux(..)
                )
            {
                inst.for_each_use(|op| {
                    if op.0 < max_reg && !has_other[op.0] && !settle_change_only[op.0] {
                        pending_uses[op.0] = pending_uses[op.0].saturating_sub(1);
                        if pending_uses[op.0] == 0 {
                            settle_change_only[op.0] = true;
                            worklist.push(op);
                        }
                    }
                });
            }
        }
    }
    let is_change_only = |reg: RegisterId| reg.0 < max_reg && settle_change_only[reg.0];

    // 2. Identify partition-flag skip branches (`Load(settle.flags) != 0`),
    //    extracting `(partition_idx, body_entry, merge_block)` for each
    //    partition below the untracked byte.
    let def_of = |reg: RegisterId| -> Option<&SIRInstruction<RegionedAbsoluteAddr>> {
        defs.get(reg.0).copied().flatten()
    };
    let flag_load_partition = |reg: RegisterId| -> Option<usize> {
        let flags_addr = settle_flags?;
        match def_of(reg) {
            Some(SIRInstruction::Load(_, addr, SIROffset::Static(off), 8))
                if addr.region == STABLE_REGION
                    && addr.absolute_addr() == flags_addr
                    && off.is_multiple_of(8)
                    && (off / 8) < num_partitions =>
            {
                Some(off / 8)
            }
            _ => None,
        }
    };
    let is_zero_imm = |reg: RegisterId| -> bool {
        matches!(
            def_of(reg),
            Some(SIRInstruction::Imm(_, val)) if val.mask.is_zero() && val.payload.is_zero()
        )
    };
    let partition_guard_info =
        |block: &BasicBlock<RegionedAbsoluteAddr>| -> Option<(usize, BlockId, BlockId)> {
            let SIRTerminator::Branch {
                cond,
                true_block: (t_body, t_args),
                false_block: (f_body, f_args),
            } = &block.terminator
            else {
                return None;
            };
            if t_args.is_empty()
                && f_args.is_empty()
                && let Some(p) = flag_load_partition(*cond)
            {
                return Some((p, *t_body, *f_body));
            }
            match def_of(*cond) {
                Some(SIRInstruction::Binary(_, lhs, BinaryOp::Ne | BinaryOp::NeCase, rhs))
                    if t_args.is_empty() && f_args.is_empty() =>
                {
                    if let Some(p) = flag_load_partition(*lhs)
                        && is_zero_imm(*rhs)
                    {
                        Some((p, *t_body, *f_body))
                    } else if let Some(p) = flag_load_partition(*rhs)
                        && is_zero_imm(*lhs)
                    {
                        Some((p, *t_body, *f_body))
                    } else {
                        None
                    }
                }
                Some(SIRInstruction::Binary(_, lhs, BinaryOp::Eq | BinaryOp::EqCase, rhs))
                    if t_args.is_empty() && f_args.is_empty() =>
                {
                    if let Some(p) = flag_load_partition(*lhs)
                        && is_zero_imm(*rhs)
                    {
                        Some((p, *f_body, *t_body))
                    } else if let Some(p) = flag_load_partition(*rhs)
                        && is_zero_imm(*lhs)
                    {
                        Some((p, *f_body, *t_body))
                    } else {
                        None
                    }
                }
                Some(SIRInstruction::Unary(_, UnaryOp::LogicNot, src))
                    if t_args.is_empty() && f_args.is_empty() =>
                {
                    flag_load_partition(*src).map(|p| (p, *f_body, *t_body))
                }
                _ => None,
            }
        };
    let is_partition_guard = |block: &BasicBlock<RegionedAbsoluteAddr>| -> Option<BlockId> {
        partition_guard_info(block).map(|(_, body, _)| body)
    };

    // Map every STABLE address to its physical home offset so aliases unify.
    let home_of = |addr: &RegionedAbsoluteAddr| -> Option<usize> {
        (addr.region == STABLE_REGION)
            .then(|| layout_t2.offsets.get(&addr.absolute_addr()).copied())
            .flatten()
    };
    let is_full_static_store = |addr: &RegionedAbsoluteAddr, offset: &SIROffset, width: usize| {
        if addr.region != STABLE_REGION || !matches!(offset, SIROffset::Static(0)) {
            return false;
        }
        let abs = addr.absolute_addr();
        if layout_t2.unpacked_arrays.contains_key(&abs) {
            return false;
        }
        layout_t2.widths.get(&abs).copied() == Some(width)
    };
    let flags_home = settle_flags.and_then(|a| layout_t2.offsets.get(&a).copied());

    // 2b. Fast path for partitioned combinational settle: verify per-partition
    //     containment, CFG acyclicity, no backward flag marks, and intra-partition
    //     rollback safety, then annotate each deopt site with `resume_partition`.
    if let Some(flags_addr) = settle_flags
        && num_partitions > 0
    {
        // Build full CFG predecessors and check acyclicity via Kahn's algorithm.
        let mut full_preds: HashMap<BlockId, Vec<BlockId>> = HashMap::default();
        let mut full_succs: HashMap<BlockId, Vec<BlockId>> = HashMap::default();
        let mut all_reachable: HashSet<BlockId> = HashSet::default();
        let mut r_bfs = VecDeque::new();
        all_reachable.insert(unit.entry_block_id);
        r_bfs.push_back(unit.entry_block_id);
        while let Some(bid) = r_bfs.pop_front() {
            let Some(block) = unit.blocks.get(&bid) else {
                continue;
            };
            let s: Vec<BlockId> = match &block.terminator {
                SIRTerminator::Jump(t, _) => vec![*t],
                SIRTerminator::Branch {
                    true_block,
                    false_block,
                    ..
                } => vec![true_block.0, false_block.0],
                SIRTerminator::Switch { cases, default, .. } => {
                    let mut v: Vec<BlockId> = cases.iter().map(|c| c.target).collect();
                    v.push(*default);
                    v
                }
                SIRTerminator::Return | SIRTerminator::Error(_) => Vec::new(),
            };
            for &t in &s {
                full_preds.entry(t).or_default().push(bid);
                if all_reachable.insert(t) {
                    r_bfs.push_back(t);
                }
            }
            full_succs.insert(bid, s);
        }

        let mut indeg: HashMap<BlockId, usize> = HashMap::default();
        for &bid in &all_reachable {
            indeg.insert(bid, 0);
        }
        for s_list in full_succs.values() {
            for &t in s_list {
                if let Some(d) = indeg.get_mut(&t) {
                    *d += 1;
                }
            }
        }
        let mut kahn: VecDeque<BlockId> = indeg
            .iter()
            .filter_map(|(&b, &d)| (d == 0).then_some(b))
            .collect();
        let mut topo_rank: HashMap<BlockId, usize> = HashMap::default();
        let mut visited_dag = 0usize;
        while let Some(b) = kahn.pop_front() {
            topo_rank.insert(b, visited_dag);
            visited_dag += 1;
            if let Some(s_list) = full_succs.get(&b) {
                for &t in s_list {
                    if let Some(d) = indeg.get_mut(&t) {
                        *d -= 1;
                        if *d == 0 {
                            kahn.push_back(t);
                        }
                    }
                }
            }
        }
        let is_dag = visited_dag == all_reachable.len();

        let all_deopt_blocks: HashMap<BlockId, u32> = all_reachable
            .iter()
            .filter_map(|&bid| {
                let block = unit.blocks.get(&bid)?;
                if let SIRTerminator::Error(code) = block.terminator {
                    decode_deopt_site(code).map(|sid| (bid, sid))
                } else {
                    None
                }
            })
            .collect();

        if is_dag && !all_deopt_blocks.is_empty() {
            let mut site_annotations: HashMap<u32, usize> = HashMap::default();
            let mut failed_sids: Vec<u32> = Vec::new();
            let mut partition_failed = false;

            for &guard_bid in &all_reachable {
                let Some(guard_blk) = unit.blocks.get(&guard_bid) else {
                    continue;
                };
                let Some((p_idx, body_entry, merge_bid)) = partition_guard_info(guard_blk) else {
                    continue;
                };
                if body_entry == merge_bid || body_entry == unit.entry_block_id {
                    continue;
                }
                // Collect all blocks reachable from `body_entry` before `merge_bid`.
                let mut body_set: HashSet<BlockId> = HashSet::default();
                let mut body_order: Vec<BlockId> = Vec::new();
                let mut q = VecDeque::new();
                body_set.insert(body_entry);
                q.push_back(body_entry);
                let mut has_return = false;
                let mut body_deopts: Vec<(BlockId, u32)> = Vec::new();
                while let Some(b) = q.pop_front() {
                    body_order.push(b);
                    if let Some(&sid) = all_deopt_blocks.get(&b) {
                        body_deopts.push((b, sid));
                    }
                    if let Some(blk) = unit.blocks.get(&b) {
                        if matches!(blk.terminator, SIRTerminator::Return) {
                            has_return = true;
                        }
                    }
                    if let Some(s_list) = full_succs.get(&b) {
                        for &t in s_list {
                            if t != merge_bid && body_set.insert(t) {
                                q.push_back(t);
                            }
                        }
                    }
                }
                if body_deopts.is_empty() {
                    continue;
                }
                // Verify single-entry single-exit containment and no backward flag marks.
                let mut contained = !has_return && !body_set.contains(&unit.entry_block_id);
                if contained {
                    for &b in &body_order {
                        for &pred in full_preds.get(&b).map(Vec::as_slice).unwrap_or(&[]) {
                            if b == body_entry && pred == guard_bid {
                                continue;
                            }
                            if !body_set.contains(&pred) {
                                contained = false;
                                break;
                            }
                        }
                        if !contained {
                            break;
                        }
                    }
                }
                if contained {
                    // Check no backward flag write `< p_idx` inside this partition body.
                    for &b in &body_order {
                        let Some(blk) = unit.blocks.get(&b) else {
                            continue;
                        };
                        for inst in &blk.instructions {
                            if let SIRInstruction::Store(addr, off, ..) = inst
                                && addr.region == STABLE_REGION
                                && addr.absolute_addr() == flags_addr
                            {
                                match off {
                                    SIROffset::Static(bit_off) if (bit_off / 8) >= p_idx => {}
                                    _ => {
                                        contained = false;
                                        break;
                                    }
                                }
                            }
                        }
                        if !contained {
                            break;
                        }
                    }
                }
                if !contained {
                    partition_failed = true;
                    failed_sids.extend(body_deopts.iter().map(|&(_, sid)| sid));
                    continue;
                }

                // Single topological pass intra-partition must-written analysis
                // using a compact bitset over only the homes written in this
                // partition (zero HashSet clones).
                body_order
                    .sort_unstable_by_key(|b| topo_rank.get(b).copied().unwrap_or(usize::MAX));
                let mut home_to_bit: HashMap<usize, usize> = HashMap::default();
                let mut block_gen_bits: Vec<Vec<usize>> = Vec::with_capacity(body_order.len());
                for &b in &body_order {
                    let mut g = Vec::new();
                    if let Some(blk) = unit.blocks.get(&b) {
                        for inst in &blk.instructions {
                            if let SIRInstruction::Store(addr, off, w, ..) = inst
                                && is_full_static_store(addr, off, *w)
                                && let Some(h) = home_of(addr)
                            {
                                let next_bit = home_to_bit.len();
                                let bit = *home_to_bit.entry(h).or_insert(next_bit);
                                g.push(bit);
                            }
                        }
                    }
                    block_gen_bits.push(g);
                }

                let mut body_upward: HashSet<usize> = HashSet::default();
                let num_written_homes = home_to_bit.len();
                if num_written_homes == 0 {
                    for &b in &body_order {
                        let Some(blk) = unit.blocks.get(&b) else {
                            continue;
                        };
                        for inst in &blk.instructions {
                            match inst {
                                SIRInstruction::Load(dst, addr, ..) => {
                                    if let Some(h) = home_of(addr)
                                        && Some(h) != flags_home
                                        && !is_change_only(*dst)
                                    {
                                        body_upward.insert(h);
                                    }
                                }
                                SIRInstruction::Commit(src, ..) => {
                                    if let Some(h) = home_of(src)
                                        && Some(h) != flags_home
                                    {
                                        body_upward.insert(h);
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                } else {
                    let n_words = num_written_homes.div_ceil(64);
                    let mut local_idx: HashMap<BlockId, usize> =
                        HashMap::with_capacity_and_hasher(body_order.len(), Default::default());
                    for (idx, &b) in body_order.iter().enumerate() {
                        local_idx.insert(b, idx);
                    }
                    let mut must_out = vec![0u64; body_order.len() * n_words];
                    let mut has_out = vec![false; body_order.len()];
                    let mut cur_written = vec![0u64; n_words];
                    for (idx, &b) in body_order.iter().enumerate() {
                        if b == body_entry {
                            cur_written.fill(0);
                        } else {
                            let mut any_pred = false;
                            for &p in full_preds.get(&b).map(Vec::as_slice).unwrap_or(&[]) {
                                let Some(&p_idx) = local_idx.get(&p) else {
                                    continue;
                                };
                                if !has_out[p_idx] {
                                    continue;
                                }
                                let p_slice = &must_out[p_idx * n_words..(p_idx + 1) * n_words];
                                if !any_pred {
                                    cur_written.copy_from_slice(p_slice);
                                    any_pred = true;
                                } else {
                                    for (dst_w, &src_w) in cur_written.iter_mut().zip(p_slice) {
                                        *dst_w &= src_w;
                                    }
                                }
                            }
                            if !any_pred {
                                cur_written.fill(0);
                            }
                        }
                        if let Some(blk) = unit.blocks.get(&b) {
                            for inst in &blk.instructions {
                                match inst {
                                    SIRInstruction::Load(dst, addr, ..) => {
                                        if let Some(h) = home_of(addr)
                                            && Some(h) != flags_home
                                            && !is_change_only(*dst)
                                        {
                                            let written_here =
                                                home_to_bit.get(&h).is_some_and(|&bit| {
                                                    (cur_written[bit / 64] & (1u64 << (bit % 64)))
                                                        != 0
                                                });
                                            if !written_here {
                                                body_upward.insert(h);
                                            }
                                        }
                                    }
                                    SIRInstruction::Commit(src, ..) => {
                                        if let Some(h) = home_of(src)
                                            && Some(h) != flags_home
                                        {
                                            let written_here =
                                                home_to_bit.get(&h).is_some_and(|&bit| {
                                                    (cur_written[bit / 64] & (1u64 << (bit % 64)))
                                                        != 0
                                                });
                                            if !written_here {
                                                body_upward.insert(h);
                                            }
                                        }
                                    }
                                    SIRInstruction::Store(addr, off, w, ..) => {
                                        if is_full_static_store(addr, off, *w)
                                            && let Some(h) = home_of(addr)
                                            && let Some(&bit) = home_to_bit.get(&h)
                                        {
                                            cur_written[bit / 64] |= 1u64 << (bit % 64);
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        for &bit in &block_gen_bits[idx] {
                            cur_written[bit / 64] |= 1u64 << (bit % 64);
                        }
                        must_out[idx * n_words..(idx + 1) * n_words].copy_from_slice(&cur_written);
                        has_out[idx] = true;
                    }
                }

                // Forward reachability inside `body_set` from `body_entry` to any deopt block.
                let is_body_forbidden = |inst: &SIRInstruction<RegionedAbsoluteAddr>| match inst {
                    SIRInstruction::RuntimeEvent { .. }
                    | SIRInstruction::CombCaptureEvent { .. }
                    | SIRInstruction::CombCaptureEnableIfChanged { .. } => true,
                    SIRInstruction::Store(addr, _, _, _, _tr, sites) => {
                        if addr.region != STABLE_REGION {
                            return false;
                        }
                        if !sites.is_empty() {
                            return true;
                        }
                        match home_of(addr) {
                            Some(h) if Some(h) == flags_home => false,
                            Some(h) => body_upward.contains(&h),
                            None => true,
                        }
                    }
                    SIRInstruction::Commit(_, dst, ..) => {
                        if dst.region != STABLE_REGION {
                            return false;
                        }
                        match home_of(dst) {
                            Some(h) if Some(h) == flags_home => false,
                            Some(h) => body_upward.contains(&h),
                            None => true,
                        }
                    }
                    SIRInstruction::ExternCall { func, .. } => NativeMemoryOp::decode(*func)
                        .is_some_and(|op| op.state_store_bytes().is_some()),
                    _ => false,
                };

                let mut seen_state: HashSet<(BlockId, bool)> = HashSet::default();
                let mut fq = VecDeque::new();
                seen_state.insert((body_entry, false));
                fq.push_back((body_entry, false));
                let mut body_unsafe = false;
                while let Some((b, mut dirty)) = fq.pop_front() {
                    let Some(blk) = unit.blocks.get(&b) else {
                        continue;
                    };
                    if !dirty && blk.instructions.iter().any(is_body_forbidden) {
                        dirty = true;
                    }
                    if all_deopt_blocks.contains_key(&b) {
                        if dirty {
                            body_unsafe = true;
                            break;
                        }
                        continue;
                    }
                    if let Some(s_list) = full_succs.get(&b) {
                        for &t in s_list {
                            if body_set.contains(&t) && seen_state.insert((t, dirty)) {
                                fq.push_back((t, dirty));
                            }
                        }
                    }
                }

                if body_unsafe {
                    partition_failed = true;
                    failed_sids.extend(body_deopts.iter().map(|&(_, sid)| sid));
                    continue;
                }
                for &(_, sid) in &body_deopts {
                    site_annotations.insert(sid, p_idx);
                }
            }

            if !partition_failed && site_annotations.len() == all_deopt_blocks.len() {
                for (sid, p_idx) in site_annotations {
                    if let Some(site) = deopt_table.sites.get_mut(sid as usize) {
                        site.resume_partition = Some(p_idx);
                    }
                }
                return true;
            } else if let Some(out) = failed_deopt_sites {
                out.extend(failed_sids);
                for &sid in all_deopt_blocks.values() {
                    if !site_annotations.contains_key(&sid) {
                        out.push(sid);
                    }
                }
            }
        }
    }

    // 3. Forward definite-written must-analysis (under all partition flags = 1)
    //    to collect upward-exposed STABLE home offsets.
    let mut succs: HashMap<BlockId, Vec<BlockId>> = HashMap::default();
    let mut preds: HashMap<BlockId, Vec<BlockId>> = HashMap::default();
    let mut reachable: HashSet<BlockId> = HashSet::default();
    let mut order: Vec<BlockId> = Vec::new();
    let mut bfs = VecDeque::new();
    reachable.insert(unit.entry_block_id);
    bfs.push_back(unit.entry_block_id);
    while let Some(bid) = bfs.pop_front() {
        order.push(bid);
        let Some(block) = unit.blocks.get(&bid) else {
            continue;
        };
        let next_list: Vec<BlockId> = if let Some(body) = is_partition_guard(block) {
            vec![body]
        } else {
            match &block.terminator {
                SIRTerminator::Jump(t, _) => vec![*t],
                SIRTerminator::Branch {
                    true_block,
                    false_block,
                    ..
                } => vec![true_block.0, false_block.0],
                SIRTerminator::Switch { cases, default, .. } => {
                    let mut v: Vec<BlockId> = cases.iter().map(|c| c.target).collect();
                    v.push(*default);
                    v
                }
                SIRTerminator::Return | SIRTerminator::Error(_) => Vec::new(),
            }
        };
        for &t in &next_list {
            preds.entry(t).or_default().push(bid);
            if reachable.insert(t) {
                bfs.push_back(t);
            }
        }
        succs.insert(bid, next_list);
    }

    // Per-block gen set (full-width static STABLE home offsets written in block).
    let mut block_gen: HashMap<BlockId, HashSet<usize>> = HashMap::default();
    for &bid in &order {
        let mut written_here = HashSet::default();
        if let Some(block) = unit.blocks.get(&bid) {
            for inst in &block.instructions {
                if let SIRInstruction::Store(addr, offset, width, ..) = inst
                    && is_full_static_store(addr, offset, *width)
                    && let Some(home) = home_of(addr)
                {
                    written_here.insert(home);
                }
            }
        }
        block_gen.insert(bid, written_here);
    }

    // Fixed-point must-written-in / must-written-out sets.
    // `None` represents Top (all homes) before a block's predecessors are visited.
    let mut must_in: HashMap<BlockId, Option<HashSet<usize>>> = HashMap::default();
    let mut must_out: HashMap<BlockId, Option<HashSet<usize>>> = HashMap::default();
    for &bid in &order {
        must_in.insert(bid, None);
        must_out.insert(bid, None);
    }
    must_in.insert(unit.entry_block_id, Some(HashSet::default()));
    let mut changed = true;
    while changed {
        changed = false;
        for &bid in &order {
            let new_in = if bid == unit.entry_block_id {
                Some(HashSet::default())
            } else {
                let mut acc: Option<HashSet<usize>> = None;
                for &p in preds.get(&bid).map(Vec::as_slice).unwrap_or(&[]) {
                    if let Some(Some(p_out)) = must_out.get(&p) {
                        acc = match acc {
                            None => Some(p_out.clone()),
                            Some(mut cur) => {
                                cur.retain(|h| p_out.contains(h));
                                Some(cur)
                            }
                        };
                    }
                }
                acc
            };
            let new_out = new_in.as_ref().map(|in_set| {
                let mut out = in_set.clone();
                if let Some(written_here) = block_gen.get(&bid) {
                    out.extend(written_here.iter().copied());
                }
                out
            });
            if must_out.get(&bid) != Some(&new_out) {
                must_in.insert(bid, new_in);
                must_out.insert(bid, new_out);
                changed = true;
            }
        }
    }

    // Collect upward-exposed STABLE homes (any data read before definite full write).
    let mut upward_exposed_homes: HashSet<usize> = HashSet::default();
    for &bid in &order {
        let Some(block) = unit.blocks.get(&bid) else {
            continue;
        };
        let mut written = must_in
            .get(&bid)
            .and_then(|o| o.as_ref())
            .cloned()
            .unwrap_or_default();
        for inst in &block.instructions {
            match inst {
                SIRInstruction::Load(dst, addr, ..) => {
                    if let Some(home) = home_of(addr)
                        && Some(home) != flags_home
                        && !is_change_only(*dst)
                        && !written.contains(&home)
                    {
                        upward_exposed_homes.insert(home);
                    }
                }
                SIRInstruction::Commit(src, dst, ..) => {
                    if let Some(home) = home_of(src)
                        && Some(home) != flags_home
                        && !written.contains(&home)
                    {
                        upward_exposed_homes.insert(home);
                    }
                    let _ = dst;
                }
                SIRInstruction::Store(addr, offset, width, ..) => {
                    if is_full_static_store(addr, offset, *width)
                        && let Some(home) = home_of(addr)
                    {
                        written.insert(home);
                    }
                }
                _ => {}
            }
        }
    }

    let unsafe_found = has_forbidden_write_before_deopt(unit, |inst| match inst {
        SIRInstruction::RuntimeEvent { .. }
        | SIRInstruction::CombCaptureEvent { .. }
        | SIRInstruction::CombCaptureEnableIfChanged { .. } => true,
        SIRInstruction::Store(addr, _, _, _, _triggers, sites) => {
            if addr.region != STABLE_REGION {
                return false;
            }
            // Note: `triggers` only ORs a bit into `triggered_bits` from
            // `new_val != 0`, which is idempotent across Tier 1 re-execution.
            // `sites` (`comb_capture_sites`) records side-effecting captures
            // and must not execute before a deopt guard.
            if !sites.is_empty() {
                return true;
            }
            match home_of(addr) {
                Some(home) if Some(home) == flags_home => false,
                Some(home) => upward_exposed_homes.contains(&home),
                None => true,
            }
        }
        SIRInstruction::Commit(_, dst, ..) => {
            if dst.region != STABLE_REGION {
                return false;
            }
            match home_of(dst) {
                Some(home) if Some(home) == flags_home => false,
                Some(home) => upward_exposed_homes.contains(&home),
                None => true,
            }
        }
        SIRInstruction::ExternCall { func, .. } => {
            NativeMemoryOp::decode(*func).is_some_and(|op| op.state_store_bytes().is_some())
        }
        _ => false,
    });
    !unsafe_found
}

/// Emit a prepared, specialized SIR unit directly to native machine code
/// (without PR #6912's dual-path stub).
fn emit_specialized_sir(
    sir_eu: ExecutionUnit<RegionedAbsoluteAddr>,
    layout_t2: &MemoryLayout,
    unit_four_state: bool,
    label: &str,
    x86_options: &crate::backend::X86BackendOptions,
    cancel: &CompileCancel,
) -> Result<CompiledNativeFunction, SimulatorError> {
    if cancelled(Some(cancel)) {
        return Err(cancelled_error());
    }
    #[cfg(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    ))]
    let (emit_result, required_state_size) = {
        let emission = emit::allocate_owned_prepared_eu(
            sir_eu,
            layout_t2,
            unit_four_state,
            label,
            x86_options,
            None,
            || cancelled(Some(cancel)),
        )
        .and_then(|allocated| {
            allocated.emit_for_image(x86_options.arena_base, None, || cancelled(Some(cancel)))
        })
        .map_err(|source| {
            if matches!(source, emit::ChainedEmitError::Cancelled) {
                SimulatorError::from(CodegenError::Cancelled)
            } else {
                SimulatorError::from(CodegenError::NativePipeline { source })
            }
        })?;
        (emission.native, emission.required_state_size)
    };
    #[cfg(any(
        feature = "arm64-codegen",
        all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
    ))]
    let (emit_result, required_state_size) = {
        let res = emit::emit_prepared_eu_with_functions(
            &sir_eu,
            layout_t2,
            unit_four_state,
            label,
            x86_options.native_tick_loop,
            x86_options.arena_base,
            None,
            None,
            || cancelled(Some(cancel)),
        )
        .map_err(|source| {
            if matches!(source, emit::ChainedEmitError::Cancelled) {
                SimulatorError::from(CodegenError::Cancelled)
            } else {
                SimulatorError::from(CodegenError::NativePipeline { source })
            }
        })?;
        let req = res.required_state_size as usize;
        (res, req)
    };
    Ok(CompiledNativeFunction {
        code: emit_result.code,
        symbols: Vec::new(),
        trace: None,
        required_state_size,
        arena_end: emit_result.required_state_size as usize,
        #[cfg(any(
            feature = "x86_64-codegen",
            all(target_arch = "x86_64", not(feature = "arm64-codegen"))
        ))]
        required_native_features: emit_result.required_image_features,
        #[cfg(any(
            feature = "arm64-codegen",
            all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
        ))]
        required_native_features: 0,
        region_entry_offset: None,
        #[cfg(any(
            feature = "x86_64-codegen",
            all(target_arch = "x86_64", not(feature = "arm64-codegen"))
        ))]
        hot_text_size: emit_result.hot_text_size,
        #[cfg(any(
            feature = "arm64-codegen",
            all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
        ))]
        hot_text_size: emit_result.text_size,
        #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
        pgo: None,
        #[cfg(any(
            feature = "x86_64-codegen",
            all(target_arch = "x86_64", not(feature = "arm64-codegen"))
        ))]
        aot_pgo_pending: None,
        #[cfg(any(
            feature = "x86_64-codegen",
            all(target_arch = "x86_64", not(feature = "arm64-codegen"))
        ))]
        aot_pgo_stats: None,
    })
}

#[derive(Clone, Copy)]
enum RollbackPolicy {
    Comb(Option<(AbsoluteAddr, usize)>),
    NoStableBeforeDeopt,
    NoGuardsAllowed,
}

fn remap_deopt_sites(unit: &mut ExecutionUnit<RegionedAbsoluteAddr>, base: u32) {
    if base == 0 {
        return;
    }
    for block in unit.blocks.values_mut() {
        if let SIRTerminator::Error(code) = &mut block.terminator
            && let Some(local_id) = decode_deopt_site(*code)
        {
            *code = encode_deopt_status(base + local_id);
        }
    }
}

fn unit_weight(unit: &ExecutionUnit<RegionedAbsoluteAddr>) -> usize {
    unit.blocks.len()
        + unit
            .blocks
            .values()
            .map(|b| b.instructions.len())
            .sum::<usize>()
}

fn resolve_tier2_workers(compile_threads: Option<usize>, task_count: usize) -> usize {
    if cfg!(target_arch = "wasm32") || task_count <= 1 {
        return 1;
    }
    let avail = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1);
    let budget = match compile_threads {
        Some(n) => n.max(1),
        // Leave at least one core free for the active simulation thread and
        // cap helper workers at 4 so background compiles stay unobtrusive.
        None => avail.saturating_sub(1).clamp(1, 4),
    };
    budget.min(task_count).max(1)
}

/// Execute independent weighted Tier 2 compilation tasks largest-first across
/// up to `workers` nice+10 scoped threads, preserving original result order.
fn run_parallel_tasks<T: Send, R: Send>(
    tasks: Vec<(usize, T)>,
    workers: usize,
    cancel: &CompileCancel,
    f: impl Fn(T) -> Result<R, SimulatorError> + Sync,
) -> Result<Vec<R>, SimulatorError> {
    let n = tasks.len();
    if n == 0 {
        return Ok(Vec::new());
    }
    let effective_workers = workers.min(n).max(1);
    if effective_workers <= 1 {
        let mut out = Vec::with_capacity(n);
        for (_, task) in tasks {
            if cancelled(Some(cancel)) {
                return Err(cancelled_error());
            }
            out.push(f(task)?);
        }
        return Ok(out);
    }

    let mut indexed: Vec<(usize, usize, Option<T>)> = tasks
        .into_iter()
        .enumerate()
        .map(|(orig_idx, (weight, task))| (orig_idx, weight, Some(task)))
        .collect();
    // Schedule heaviest units first (`eval_comb` + big FF domains) so tail
    // latency equals max(unit) rather than finishing a big unit last.
    indexed.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: scoped Tier 2 workers take tasks and store indexed results"
    )]
    let slots: Vec<std::sync::Mutex<Option<T>>> = indexed
        .iter_mut()
        .map(|(_, _, t)| std::sync::Mutex::new(t.take()))
        .collect();
    let order_to_orig: Vec<usize> = indexed.iter().map(|(orig_idx, _, _)| *orig_idx).collect();
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: scoped Tier 2 workers store indexed compilation results"
    )]
    let results: Vec<std::sync::Mutex<Option<Result<R, SimulatorError>>>> =
        (0..n).map(|_| std::sync::Mutex::new(None)).collect();
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: scoped Tier 2 background workers claim independent units from a shared counter"
    )]
    let next_idx = AtomicUsize::new(0);

    let worker_loop = || {
        #[cfg(target_os = "linux")]
        unsafe {
            let thread = libc::syscall(libc::SYS_gettid) as libc::id_t;
            libc::setpriority(libc::PRIO_PROCESS, thread, 10);
        }
        loop {
            if cancelled(Some(cancel)) {
                break;
            }
            let pos = next_idx.fetch_add(1, Ordering::Relaxed);
            if pos >= n {
                break;
            }
            let task = slots[pos]
                .lock()
                .expect("tier2 task slot poisoned")
                .take()
                .expect("each task claimed once");
            let res = f(task);
            let orig_idx = order_to_orig[pos];
            *results[orig_idx]
                .lock()
                .expect("tier2 result slot poisoned") = Some(res);
        }
    };

    std::thread::scope(|scope| {
        for _ in 1..effective_workers {
            let _ = celox_frontend_core::tasks::compiler_thread()
                .name("celox-jit-spec2s-w".to_string())
                .spawn_scoped(scope, worker_loop);
        }
        worker_loop();
    });

    if cancelled(Some(cancel)) {
        return Err(cancelled_error());
    }
    let mut out = Vec::with_capacity(n);
    for slot in results {
        let res = slot
            .into_inner()
            .expect("tier2 result slot poisoned")
            .ok_or_else(cancelled_error)??;
        out.push(res);
    }
    Ok(out)
}

/// Sorted, disjoint byte intervals in `STABLE`, `WORKING`, and `SPARSE_WORKING`
/// that belong exclusively to mask planes of `K` objects (guaranteed all-zero
/// throughout Tier 2 execution).
struct DeadKMaskRanges {
    dead_ranges: Vec<(usize, usize)>,
}

impl DeadKMaskRanges {
    fn new(base_layout: &MemoryLayout, known_2s: &HashSet<AbsoluteAddr>) -> Self {
        let mut live: Vec<(usize, usize)> = Vec::new();
        let mut cand_dead: Vec<(usize, usize)> = Vec::new();

        for (&addr, &off) in &base_layout.offsets {
            let plane = base_layout.plane_size(&addr);
            if plane == 0 {
                continue;
            }
            let is_4s = base_layout.is_4states.get(&addr).copied().unwrap_or(false);
            let is_k = is_4s && known_2s.contains(&addr);
            let mut record = |base: usize| {
                if is_k {
                    live.push((base, base.saturating_add(plane)));
                    cand_dead.push((
                        base.saturating_add(plane),
                        base.saturating_add(plane.saturating_mul(2)),
                    ));
                } else {
                    let bytes = plane.saturating_mul(if is_4s { 2 } else { 1 });
                    live.push((base, base.saturating_add(bytes)));
                }
            };
            record(off);
            if let Some(&rel) = base_layout.working_offsets.get(&addr) {
                record(base_layout.working_base_offset.saturating_add(rel));
            }
            if let Some(&rel) = base_layout.sparse_offsets.get(&addr) {
                record(base_layout.sparse_base_offset.saturating_add(rel));
            }
        }

        let merge = |mut ranges: Vec<(usize, usize)>| -> Vec<(usize, usize)> {
            ranges.sort_unstable();
            let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
            for (s, e) in ranges {
                if s >= e {
                    continue;
                }
                if let Some(last) = merged.last_mut()
                    && s <= last.1
                {
                    last.1 = last.1.max(e);
                } else {
                    merged.push((s, e));
                }
            }
            merged
        };

        let live = merge(live);
        let cand_dead = merge(cand_dead);
        let mut dead_ranges = Vec::with_capacity(cand_dead.len());
        let mut li = 0usize;
        for (mut ds, de) in cand_dead {
            while li < live.len() && live[li].1 <= ds {
                li += 1;
            }
            let mut j = li;
            while j < live.len() && live[j].0 < de && ds < de {
                let (ls, le) = live[j];
                if ls > ds {
                    dead_ranges.push((ds, ls.min(de)));
                }
                ds = ds.max(le);
                j += 1;
            }
            if ds < de {
                dead_ranges.push((ds, de));
            }
        }
        Self { dead_ranges }
    }

    #[inline]
    fn is_dead_byte(&self, byte_off: usize) -> bool {
        let idx = self
            .dead_ranges
            .partition_point(|&(_, end)| end <= byte_off);
        self.dead_ranges
            .get(idx)
            .is_some_and(|&(start, _)| start <= byte_off)
    }

    /// Byte-lane mask (0xFF per live byte, 0x00 per dead `K` mask byte) for
    /// `[base_off .. base_off + len]` (`len <= 8`).
    fn live_byte_mask(&self, base_off: usize, len: usize) -> u64 {
        let mut mask = 0u64;
        for b in 0..len.min(8) {
            if !self.is_dead_byte(base_off.saturating_add(b)) {
                mask |= 0xFFu64 << (b * 8);
            }
        }
        mask
    }

    /// Bitmask over `0..len` where bit `b` is 1 iff `base_off + b` is live.
    fn live_byte_bits(&self, base_off: usize, len: usize) -> u8 {
        let mut bits = 0u8;
        for b in 0..len.min(8) {
            if !self.is_dead_byte(base_off.saturating_add(b)) {
                bits |= 1u8 << b;
            }
        }
        bits
    }
}

/// Eliminate or narrow raw `ReadState` / `WriteState` / change-mask tests from
/// `settle::emit_wide_run` that touch only known-zero mask planes of `K`
/// objects in Tier 2.
fn prune_dead_k_mask_wide_runs(
    unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    dead_masks: &DeadKMaskRanges,
) {
    if dead_masks.dead_ranges.is_empty() || unit.blocks.is_empty() {
        return;
    }
    let has_raw_state = unit.blocks.values().any(|b| {
        b.instructions.iter().any(|inst| {
            matches!(
                inst,
                SIRInstruction::ExternCall { func, .. }
                    if NativeMemoryOp::decode(*func).is_some()
            )
        })
    });
    if !has_raw_state {
        return;
    }

    let mut imm_u64: HashMap<RegisterId, u64> = HashMap::default();
    for block in unit.blocks.values() {
        for inst in &block.instructions {
            if let SIRInstruction::Imm(dst, val) = inst
                && let Some(v) = imm_u64_known(val)
            {
                imm_u64.insert(*dst, v);
            }
        }
    }

    let rpo = celox_sir::analysis::reverse_postorder(unit);
    let mut next_reg = unit.register_map.keys().map(|r| r.0 + 1).max().unwrap_or(0);
    let mut reg_live_mask: HashMap<RegisterId, u64> = HashMap::default();

    for bid in rpo {
        let Some(block) = unit.blocks.get_mut(&bid) else {
            continue;
        };
        let old_insts = std::mem::take(&mut block.instructions);
        let mut new_insts = Vec::with_capacity(old_insts.len());

        for inst in old_insts {
            match inst {
                SIRInstruction::ExternCall {
                    dst: Some(dst),
                    func,
                    args,
                } if NativeMemoryOp::decode(func) == Some(NativeMemoryOp::ReadState)
                    && args.len() == 1 =>
                {
                    if let Some(&off) = imm_u64.get(&args[0])
                        && let Ok(off_usize) = usize::try_from(off)
                    {
                        let live = dead_masks.live_byte_mask(off_usize, 8);
                        reg_live_mask.insert(dst, live);
                        if live == 0 {
                            new_insts.push(SIRInstruction::Imm(dst, SIRValue::new(0u64)));
                            imm_u64.insert(dst, 0);
                            continue;
                        }
                    }
                    new_insts.push(SIRInstruction::ExternCall {
                        dst: Some(dst),
                        func,
                        args,
                    });
                }
                SIRInstruction::ExternCall {
                    dst: None,
                    func,
                    args,
                } if args.len() == 2 => {
                    if let Some(len) =
                        NativeMemoryOp::decode(func).and_then(|op| op.state_store_bytes())
                        && let Some(&off) = imm_u64.get(&args[0])
                        && let Ok(off_usize) = usize::try_from(off)
                    {
                        let live_bits = dead_masks.live_byte_bits(off_usize, len);
                        if live_bits == 0 {
                            // All written bytes belong strictly to known-zero K mask planes.
                            continue;
                        }
                        let lo = live_bits.trailing_zeros() as usize;
                        let hi = 7usize.saturating_sub(live_bits.leading_zeros() as usize);
                        let span = hi - lo + 1;
                        let exact_sub = matches!(span, 1 | 2 | 4)
                            && span < len
                            && live_bits == (((1u16 << span) - 1) as u8) << lo;
                        if exact_sub && let Some(sub_op) = NativeMemoryOp::state_store(span) {
                            if lo == 0 {
                                new_insts.push(SIRInstruction::ExternCall {
                                    dst: None,
                                    func: sub_op.function(),
                                    args,
                                });
                                continue;
                            } else if unit
                                .register_map
                                .get(&args[1])
                                .is_some_and(|ty| ty.width() == 64)
                            {
                                let addr2 = RegisterId(next_reg);
                                next_reg += 1;
                                unit.register_map.insert(
                                    addr2,
                                    RegisterType::Bit {
                                        width: 64,
                                        signed: false,
                                    },
                                );
                                let sh_reg = RegisterId(next_reg);
                                next_reg += 1;
                                unit.register_map.insert(
                                    sh_reg,
                                    RegisterType::Bit {
                                        width: 64,
                                        signed: false,
                                    },
                                );
                                let val2 = RegisterId(next_reg);
                                next_reg += 1;
                                unit.register_map.insert(
                                    val2,
                                    RegisterType::Bit {
                                        width: 64,
                                        signed: false,
                                    },
                                );
                                new_insts.push(SIRInstruction::Imm(
                                    addr2,
                                    SIRValue::new(off.saturating_add(lo as u64)),
                                ));
                                new_insts.push(SIRInstruction::Imm(
                                    sh_reg,
                                    SIRValue::new((lo * 8) as u64),
                                ));
                                new_insts.push(SIRInstruction::Binary(
                                    val2,
                                    args[1],
                                    BinaryOp::Shr,
                                    sh_reg,
                                ));
                                new_insts.push(SIRInstruction::ExternCall {
                                    dst: None,
                                    func: sub_op.function(),
                                    args: vec![addr2, val2],
                                });
                                continue;
                            }
                        }
                    }
                    new_insts.push(SIRInstruction::ExternCall {
                        dst: None,
                        func,
                        args,
                    });
                }
                SIRInstruction::Binary(dst, lhs, BinaryOp::Xor, rhs) => {
                    if let (Some(&lm), Some(&rm)) =
                        (reg_live_mask.get(&lhs), reg_live_mask.get(&rhs))
                    {
                        reg_live_mask.insert(dst, lm | rm);
                    }
                    new_insts.push(SIRInstruction::Binary(dst, lhs, BinaryOp::Xor, rhs));
                }
                SIRInstruction::Binary(dst, lhs, BinaryOp::And, rhs) => {
                    let pair = if let (Some(&live), Some(&m)) =
                        (reg_live_mask.get(&lhs), imm_u64.get(&rhs))
                    {
                        Some((lhs, live, m, false))
                    } else if let (Some(&live), Some(&m)) =
                        (reg_live_mask.get(&rhs), imm_u64.get(&lhs))
                    {
                        Some((rhs, live, m, true))
                    } else {
                        None
                    };
                    if let Some((diff, live, m, mask_on_left)) = pair {
                        let trimmed = m & live;
                        if trimmed == 0 {
                            new_insts.push(SIRInstruction::Imm(dst, SIRValue::new(0u64)));
                            imm_u64.insert(dst, 0);
                            reg_live_mask.insert(dst, 0);
                            continue;
                        }
                        reg_live_mask.insert(dst, trimmed);
                        if trimmed != m {
                            let mask_ty = unit
                                .register_map
                                .get(if mask_on_left { &lhs } else { &rhs })
                                .cloned()
                                .unwrap_or(RegisterType::Bit {
                                    width: 64,
                                    signed: false,
                                });
                            let new_mask = RegisterId(next_reg);
                            next_reg += 1;
                            unit.register_map.insert(new_mask, mask_ty);
                            imm_u64.insert(new_mask, trimmed);
                            new_insts.push(SIRInstruction::Imm(new_mask, SIRValue::new(trimmed)));
                            let (nl, nr) = if mask_on_left {
                                (new_mask, diff)
                            } else {
                                (diff, new_mask)
                            };
                            new_insts.push(SIRInstruction::Binary(dst, nl, BinaryOp::And, nr));
                            continue;
                        }
                    }
                    new_insts.push(SIRInstruction::Binary(dst, lhs, BinaryOp::And, rhs));
                }
                other => new_insts.push(other),
            }
        }
        block.instructions = new_insts;
    }
}

/// Prepare, specialize, verify rollback safety, and optimize one pure RTL unit
/// group into a standalone SIR unit plus its local [`DeoptTable`]. Returns
/// `Ok(None)` if the unit is not eligible or cannot satisfy its rollback
/// safety invariant.
#[allow(clippy::too_many_arguments)]
fn prepare_speculative_group(
    units: &[&ExecutionUnit<RegionedAbsoluteAddr>],
    fallback_units: Option<&[&ExecutionUnit<RegionedAbsoluteAddr>]>,
    layout_t2: &MemoryLayout,
    dead_masks: &DeadKMaskRanges,
    profile: &SpeculativeProfile,
    allow_speculative_div: bool,
    label: &str,
    merge_kind: NativeMergeKind,
    options: &SimulatorOptions,
    policy: RollbackPolicy,
    cancel: &CompileCancel,
) -> Result<
    Option<(
        ExecutionUnit<RegionedAbsoluteAddr>,
        SpecializeResult,
        DeoptTable,
    )>,
    SimulatorError,
> {
    if units.is_empty() || !units.iter().all(|u| is_pure_rtl_unit(u)) {
        return Ok(None);
    }
    if cancelled(Some(cancel)) {
        return Err(cancelled_error());
    }
    let is_comb = matches!(policy, RollbackPolicy::Comb(_));

    let attempt = |src_units: &[&ExecutionUnit<RegionedAbsoluteAddr>],
                   skip_working_elim: bool|
     -> Result<
        Option<(
            ExecutionUnit<RegionedAbsoluteAddr>,
            SpecializeResult,
            DeoptTable,
        )>,
        SimulatorError,
    > {
        let mut table = DeoptTable::default();
        let mut sir_eu = if skip_working_elim {
            celox_sir::merge_sir_eu_refs(src_units).0
        } else {
            prepare_merged_sir_pre_chain(
                crate::backend::native::backend::SirSources::Group(src_units),
                label,
                merge_kind,
                &options.optimize_options.diagnostics,
                Some(cancel),
                false,
                false,
                None,
            )?
            .0
        };
        let spec = specialize_sir_unit(
            &mut sir_eu,
            layout_t2,
            profile,
            allow_speculative_div,
            &mut table,
        );
        prune_dead_k_mask_wide_runs(&mut sir_eu, dead_masks);
        if cfg!(debug_assertions) {
            sir_eu.verify_result().map_err(|source| {
                SimulatorError::from(CodegenError::SirVerification {
                    phase: format!("speculative 2-state specialization: {label}"),
                    source,
                })
            })?;
        }
        crate::optimizer::sir::optimize_speculative_two_state_sir(
            &mut sir_eu,
            layout_t2,
            spec.unit_four_state,
            is_comb,
            &options.optimize_options.diagnostics,
            || cancelled(Some(cancel)),
        )
        .map_err(|source| {
            if source.kind() == celox_sir_opt::OptimizationErrorKind::Cancelled {
                cancelled_error()
            } else {
                SimulatorError::from(CodegenError::Optimization {
                    context: "speculative 2-state SIR optimization",
                    source,
                })
            }
        })?;
        finalize_merged_sir_chain(
            &mut sir_eu,
            layout_t2,
            spec.unit_four_state,
            label,
            merge_kind,
            &options.optimize_options.diagnostics,
            Some(cancel),
        )?;
        prune_unreachable_blocks(&mut sir_eu);
        let safe = match policy {
            RollbackPolicy::Comb(settle_info) => {
                !spec.has_guards
                    || comb_verify_and_annotate(&sir_eu, layout_t2, settle_info, &mut table, None)
            }
            RollbackPolicy::NoStableBeforeDeopt => {
                !spec.has_guards || !has_forbidden_write_before_deopt(&sir_eu, writes_any_stable)
            }
            RollbackPolicy::NoGuardsAllowed => !spec.has_guards,
        };
        if !safe {
            return Ok(None);
        }
        Ok(Some((sir_eu, spec, table)))
    };

    match attempt(units, false)? {
        Some(res) => Ok(Some(res)),
        None => match fallback_units {
            Some(fb) if !fb.is_empty() && fb.iter().all(|u| is_pure_rtl_unit(u)) => {
                attempt(fb, true)
            }
            _ => Ok(None),
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_prepared_speculative_unit(
    sir_eu: ExecutionUnit<RegionedAbsoluteAddr>,
    spec: SpecializeResult,
    layout_t2: &MemoryLayout,
    label: &str,
    options: &SimulatorOptions,
    arena_ceiling: usize,
    arena_fallback_base: usize,
    cancel: &CompileCancel,
) -> Result<CompiledNativeFunction, SimulatorError> {
    let mut x86_options = options.x86_options.clone();
    x86_options.baseline = false;
    x86_options.functions = None;
    x86_options.function = None;
    if spec.has_guards {
        // Never allow in-function native tick loops to swallow or miscount a
        // deopt status mid-batch.
        x86_options.native_tick_loop = false;
    }

    let mut func = emit_specialized_sir(
        sir_eu.clone(),
        layout_t2,
        spec.unit_four_state,
        label,
        &x86_options,
        cancel,
    )?;
    // If this callee's spill arena would overlap `CompiledScheduler`'s spill
    // arena, re-emit strictly above Tier 1's total native memory size.
    if func.arena_end > arena_ceiling {
        x86_options.arena_base = Some(arena_fallback_base);
        func = emit_specialized_sir(
            sir_eu,
            layout_t2,
            spec.unit_four_state,
            label,
            &x86_options,
            cancel,
        )?;
    }
    Ok(func)
}

/// Build a complete Tier 2 [`CompiledTier2Bundle`] on the background compiler
/// thread from `program` and `profile`.
pub(crate) fn build_tier2_bundle(
    program: &LaidOutProgram,
    options: &SimulatorOptions,
    tier1: &SharedNativeCode,
    profile: &SpeculativeProfile,
    allow_speculative_div: bool,
    compile_threads: Option<usize>,
    cancel: &CompileCancel,
) -> Result<Option<CompiledTier2Bundle>, SimulatorError> {
    let started = Instant::now();
    let base_layout = program.layout();
    let settle_flags = program
        .runtime
        .runtime_schema
        .settle_partitions
        .as_ref()
        .map(|s| (s.flags, s.partitions as usize));
    let mut effective_profile = profile.clone();
    let mut effective_allow_div = allow_speculative_div;
    let mut layout_t2 = base_layout.clone();
    for &addr in &effective_profile.known_2s {
        layout_t2.is_4states.insert(addr, false);
    }

    // Surgical pre-check for hot `eval_apply` scheduler callees: if an
    // `eval_apply` FF domain fails `NoStableBeforeDeopt` because of a small
    // handful (`<= 16`) of guarded store targets (for example `sysclk` on
    // XuanTie-E902 with 2 guards), demote those few objects out of `K` now so
    // the entire domain compiles directly with zero guards and zero trampoline.
    {
        let mut seen_eval_apply: HashSet<usize> = HashSet::default();
        let mut eval_apply_demote: HashSet<AbsoluteAddr> = HashSet::default();
        for &(_, target, _) in tier1.rtl_dispatch_slots() {
            let RtlDispatchTarget::SchedulerCallee(callee_idx) = target else {
                continue;
            };
            if !seen_eval_apply.insert(callee_idx) {
                continue;
            }
            let role = program
                .scheduler_callee_roles
                .get(callee_idx)
                .map(String::as_str)
                .unwrap_or("");
            if !role.ends_with(" eval_apply") {
                continue;
            }
            let Some(unit) = program.scheduler_callees.get(callee_idx) else {
                continue;
            };
            let inst_count: usize = unit.blocks.values().map(|b| b.instructions.len()).sum();
            if inst_count < 256 || !is_pure_rtl_unit(unit) {
                continue;
            }
            let mut tmp = unit.clone();
            let mut tmp_table = DeoptTable::default();
            let spec = specialize_sir_unit(
                &mut tmp,
                &layout_t2,
                &effective_profile,
                effective_allow_div,
                &mut tmp_table,
            );
            if spec.has_guards && has_forbidden_write_before_deopt(&tmp, writes_any_stable) {
                let mut targets: HashSet<AbsoluteAddr> = HashSet::default();
                let mut has_div = false;
                for site in &tmp_table.sites {
                    match site.kind {
                        DeoptKind::DivZero => has_div = true,
                        DeoptKind::StoreX | DeoptKind::ColdUnknownImm => {
                            targets.extend(site.objects.iter().copied());
                        }
                    }
                }
                if !has_div && !targets.is_empty() && targets.len() <= 16 {
                    eval_apply_demote.extend(targets);
                }
            }
        }
        if !eval_apply_demote.is_empty() {
            super::profile::close_under_aliases(&mut eval_apply_demote, base_layout);
            for addr in &eval_apply_demote {
                if effective_profile.known_2s.remove(addr) {
                    effective_profile.all_known_2s.remove(addr);
                    layout_t2.is_4states.insert(*addr, true);
                }
            }
        }
    }

    // Surgical pre-check for partitioned `eval_comb`: if a handful of
    // partitions have intra-partition unsafe writes before a deopt guard,
    // demote ONLY the guard targets of those failing partitions out of `K`
    // (closed under physical aliases) before emitting any unit so all units in
    // the bundle agree on `layout_t2.is_4states` and `eval_comb` specializes
    // cleanly. Run `comb_verify_and_annotate` before `finalize_merged_sir_chain`
    // on demotion iterations so heavy SIR optimization only runs once after
    // convergence, then cache the finalized SIR(s) for direct Step 1 emission.
    let split_comb = !tier1.comb_chunk_slots().is_empty();
    let mut cached_observe_sirs: Option<(
        Vec<(ExecutionUnit<RegionedAbsoluteAddr>, SpecializeResult)>,
        DeoptTable,
    )> = None;
    if settle_flags.is_some()
        && !program.sir.updates.observe.is_empty()
        && program.sir.updates.observe.iter().all(is_pure_rtl_unit)
    {
        let observe_groups: Vec<(Vec<&ExecutionUnit<RegionedAbsoluteAddr>>, NativeMergeKind)> =
            if split_comb {
                program
                    .sir
                    .updates
                    .observe
                    .iter()
                    .map(|u| (vec![u], NativeMergeKind::Partial))
                    .collect()
            } else {
                vec![(
                    program.sir.updates.observe.iter().collect(),
                    NativeMergeKind::Complete,
                )]
            };
        let obs_workers = resolve_tier2_workers(compile_threads, observe_groups.len());
        let prep_obs_tasks: Vec<_> = observe_groups
            .iter()
            .map(|(refs, merge_kind)| {
                let w: usize = refs.iter().map(|u| unit_weight(u)).sum();
                (w, (refs.as_slice(), *merge_kind))
            })
            .collect();
        let base_observe_sirs =
            run_parallel_tasks(prep_obs_tasks, obs_workers, cancel, |(refs, merge_kind)| {
                let (sir_eu, _) = prepare_merged_sir_pre_chain(
                    crate::backend::native::backend::SirSources::Group(refs),
                    "spec2s_comb_precheck",
                    merge_kind,
                    &options.optimize_options.diagnostics,
                    Some(cancel),
                    false,
                    false,
                    None,
                )?;
                Ok((sir_eu, merge_kind))
            })?;
        for _iter in 0..4 {
            if cancelled(Some(cancel)) {
                return Err(cancelled_error());
            }
            let mut demote: HashSet<AbsoluteAddr> = HashSet::default();
            let mut disable_div = false;
            // Fast pre-check across all chunks before running heavy
            // `finalize_merged_sir_chain` on any chunk.
            let mut pre_checked: Vec<(
                ExecutionUnit<RegionedAbsoluteAddr>,
                SpecializeResult,
                DeoptTable,
                NativeMergeKind,
            )> = Vec::with_capacity(base_observe_sirs.len());
            let mut all_pre_ok = true;
            for (base_sir, merge_kind) in &base_observe_sirs {
                let mut sir_eu = base_sir.clone();
                let mut local_table = DeoptTable::default();
                let spec = specialize_sir_unit(
                    &mut sir_eu,
                    &layout_t2,
                    &effective_profile,
                    effective_allow_div,
                    &mut local_table,
                );
                prune_unreachable_blocks(&mut sir_eu);
                let mut failed_sids = Vec::new();
                let pre_ok = !spec.has_guards
                    || comb_verify_and_annotate(
                        &sir_eu,
                        &layout_t2,
                        settle_flags,
                        &mut local_table,
                        Some(&mut failed_sids),
                    );
                if !pre_ok {
                    all_pre_ok = false;
                    failed_sids.sort_unstable();
                    failed_sids.dedup();
                    for sid in failed_sids {
                        if let Some(site) = local_table.sites.get(sid as usize) {
                            match site.kind {
                                DeoptKind::DivZero => disable_div = true,
                                DeoptKind::StoreX | DeoptKind::ColdUnknownImm => {
                                    demote.extend(site.objects.iter().copied());
                                }
                            }
                        }
                    }
                    continue;
                }
                pre_checked.push((sir_eu, spec, local_table, *merge_kind));
            }
            if all_pre_ok {
                let fin_workers = resolve_tier2_workers(compile_threads, pre_checked.len());
                let fin_tasks: Vec<_> = pre_checked
                    .into_iter()
                    .map(|item| (unit_weight(&item.0), item))
                    .collect();
                let finalized = run_parallel_tasks(
                    fin_tasks,
                    fin_workers,
                    cancel,
                    |(mut sir_eu, spec, mut local_table, merge_kind)| {
                        crate::optimizer::sir::optimize_speculative_two_state_sir(
                            &mut sir_eu,
                            &layout_t2,
                            spec.unit_four_state,
                            true,
                            &options.optimize_options.diagnostics,
                            || cancelled(Some(cancel)),
                        )
                        .map_err(|source| {
                            if source.kind() == celox_sir_opt::OptimizationErrorKind::Cancelled {
                                cancelled_error()
                            } else {
                                SimulatorError::from(CodegenError::Optimization {
                                    context: "speculative 2-state comb SIR optimization",
                                    source,
                                })
                            }
                        })?;
                        finalize_merged_sir_chain(
                            &mut sir_eu,
                            &layout_t2,
                            spec.unit_four_state,
                            "spec2s_comb_precheck",
                            merge_kind,
                            &options.optimize_options.diagnostics,
                            Some(cancel),
                        )?;
                        prune_unreachable_blocks(&mut sir_eu);
                        let mut post_failed_sids = Vec::new();
                        let ok = !spec.has_guards
                            || comb_verify_and_annotate(
                                &sir_eu,
                                &layout_t2,
                                settle_flags,
                                &mut local_table,
                                Some(&mut post_failed_sids),
                            );
                        Ok((sir_eu, spec, local_table, ok, post_failed_sids))
                    },
                )?;
                let mut iter_table = DeoptTable::default();
                let mut iter_sirs = Vec::with_capacity(finalized.len());
                let mut all_ok = true;
                for (mut sir_eu, spec, local_table, ok, mut post_failed_sids) in finalized {
                    if ok {
                        if !local_table.sites.is_empty() {
                            let base = u32::try_from(iter_table.sites.len())
                                .expect("deopt site count fits u32");
                            remap_deopt_sites(&mut sir_eu, base);
                            iter_table.sites.extend(local_table.sites);
                        }
                        iter_sirs.push((sir_eu, spec));
                    } else {
                        all_ok = false;
                        post_failed_sids.sort_unstable();
                        post_failed_sids.dedup();
                        for sid in post_failed_sids {
                            if let Some(site) = local_table.sites.get(sid as usize) {
                                match site.kind {
                                    DeoptKind::DivZero => disable_div = true,
                                    DeoptKind::StoreX | DeoptKind::ColdUnknownImm => {
                                        demote.extend(site.objects.iter().copied());
                                    }
                                }
                            }
                        }
                    }
                }
                if all_ok {
                    cached_observe_sirs = Some((iter_sirs, iter_table));
                    break;
                }
            }
            if demote.is_empty() && !disable_div {
                break;
            }
            super::profile::close_under_aliases(&mut demote, base_layout);
            let mut removed = 0usize;
            for addr in &demote {
                if effective_profile.known_2s.remove(addr) {
                    effective_profile.all_known_2s.remove(addr);
                    layout_t2.is_4states.insert(*addr, true);
                    removed += 1;
                }
            }
            if disable_div {
                effective_allow_div = false;
            }
            if removed == 0 && !disable_div {
                break;
            }
        }
    }
    if effective_profile.known_2s.is_empty() {
        return Ok(None);
    }
    let profile = &effective_profile;
    let allow_speculative_div = effective_allow_div;
    let dead_masks = DeadKMaskRanges::new(base_layout, &profile.known_2s);

    // Collect `STABLE` mask planes of `K` for fast adoption-time re-check, and
    // `WORKING`/`SPARSE_WORKING` mask planes to zero once on promotion.
    let mut stable_mask_checks = Vec::with_capacity(profile.known_2s.len());
    let mut working_mask_zeros = Vec::new();
    for &addr in &profile.known_2s {
        let plane = base_layout.plane_size(&addr);
        if plane == 0 {
            continue;
        }
        if let Some(&off) = base_layout.offsets.get(&addr) {
            stable_mask_checks.push((addr, off + plane, plane));
        }
        if let Some(&rel) = base_layout.working_offsets.get(&addr) {
            working_mask_zeros.push((base_layout.working_base_offset + rel + plane, plane));
        }
        if let Some(&rel) = base_layout.sparse_offsets.get(&addr) {
            working_mask_zeros.push((base_layout.sparse_base_offset + rel + plane, plane));
        }
    }
    working_mask_zeros.sort_unstable();
    working_mask_zeros.dedup();

    let known_2s_offsets: HashMap<usize, AbsoluteAddr> = profile
        .known_2s
        .iter()
        .filter_map(|&addr| base_layout.offsets.get(&addr).map(|&off| (off, addr)))
        .collect();

    let has_compiled_scheduler = program
        .runtime
        .runtime_schema
        .scheduler
        .as_ref()
        .and_then(|s| s.unit)
        .is_some()
        && !tier1.rtl_dispatch_slots().is_empty();
    let arena_ceiling = tier1.scheduler_callee_arena_ceiling();
    let arena_fallback_base = tier1.native_memory_size;
    let mut deopt_table = DeoptTable::default();
    let mut stats = Tier2CompileStats {
        known_2s_objects: profile.known_2s.len(),
        eligible_4s_objects: profile.eligible_4s_count,
        ..Default::default()
    };

    let mut packed_code = Vec::new();
    let mut code_entries: Vec<NativeCodeEntry> = Vec::new();
    let mut symbols: Vec<NativeCodeSymbol> = Vec::new();
    let mut required_state_size = tier1.native_memory_size;
    let mut any_compiled = false;

    let mut pack =
        |name: String, compiled: &CompiledNativeFunction| -> Result<usize, SimulatorError> {
            required_state_size = required_state_size.max(compiled.required_state_size);
            any_compiled = true;
            append_native_code(
                &mut packed_code,
                &mut code_entries,
                &mut symbols,
                name,
                compiled,
            )
        };

    // Collect all Tier 2 unit compilation tasks, run SIR preparation /
    // specialization / optimization in parallel across bounded nice+10
    // workers, deterministically merge and remap `DeoptSite` IDs, then run
    // MIR + register allocation + machine-code emission in parallel across
    // all units (including cached combinational settles).
    enum Tier2UnitSlot {
        Comb,
        CombChunk(usize),
        EventTransition(usize),
        EventCombApply(usize),
        EventEvalOnly(AbsoluteAddr),
        EventApply(AbsoluteAddr),
        SchedulerCallee(usize),
    }

    struct PrepTask<'a> {
        slot: Tier2UnitSlot,
        pack_name: String,
        label: String,
        units: Vec<&'a ExecutionUnit<RegionedAbsoluteAddr>>,
        fallback_refs: Option<Vec<&'a ExecutionUnit<RegionedAbsoluteAddr>>>,
        fallback_owned: Option<Vec<ExecutionUnit<RegionedAbsoluteAddr>>>,
        merge_kind: NativeMergeKind,
        policy: RollbackPolicy,
    }

    struct EmitTask {
        slot: Tier2UnitSlot,
        pack_name: String,
        label: String,
        sir_eu: ExecutionUnit<RegionedAbsoluteAddr>,
        spec: SpecializeResult,
    }

    let mut prep_tasks: Vec<(usize, PrepTask<'_>)> = Vec::new();
    let mut emit_tasks: Vec<(usize, EmitTask)> = Vec::new();

    // 1. Combinational settle (`eval_comb` or `eval_comb_chunk[i]`).
    let mut comb_offset: Option<(usize, bool)> = None;
    let mut comb_chunk_offsets: Vec<Option<(usize, bool)>> = if split_comb {
        vec![None; program.sir.updates.observe.len()]
    } else {
        Vec::new()
    };
    if let Some((cached_sirs, cached_table)) = cached_observe_sirs {
        // `deopt_table` is empty here, so site IDs in `cached_table` align 1:1.
        debug_assert!(deopt_table.sites.is_empty());
        deopt_table = cached_table;
        if split_comb {
            for (idx, (sir_eu, spec)) in cached_sirs.into_iter().enumerate() {
                let w = unit_weight(&sir_eu);
                emit_tasks.push((
                    w,
                    EmitTask {
                        slot: Tier2UnitSlot::CombChunk(idx),
                        pack_name: format!("spec2s_eval_comb_chunk[{idx}]"),
                        label: "spec2s_eval_comb_chunk".into(),
                        sir_eu,
                        spec,
                    },
                ));
            }
        } else if let Some((sir_eu, spec)) = cached_sirs.into_iter().next() {
            let w = unit_weight(&sir_eu);
            emit_tasks.push((
                w,
                EmitTask {
                    slot: Tier2UnitSlot::Comb,
                    pack_name: "spec2s_eval_comb".into(),
                    label: "spec2s_eval_comb".into(),
                    sir_eu,
                    spec,
                },
            ));
        }
    } else if split_comb {
        for (idx, unit) in program.sir.updates.observe.iter().enumerate() {
            prep_tasks.push((
                unit_weight(unit),
                PrepTask {
                    slot: Tier2UnitSlot::CombChunk(idx),
                    pack_name: format!("spec2s_eval_comb_chunk[{idx}]"),
                    label: "spec2s_eval_comb_chunk".into(),
                    units: vec![unit],
                    fallback_refs: None,
                    fallback_owned: None,
                    merge_kind: NativeMergeKind::Partial,
                    policy: RollbackPolicy::Comb(settle_flags),
                },
            ));
        }
    } else if !program.sir.updates.observe.is_empty() {
        let refs: Vec<_> = program.sir.updates.observe.iter().collect();
        let w: usize = refs.iter().map(|u| unit_weight(u)).sum();
        prep_tasks.push((
            w,
            PrepTask {
                slot: Tier2UnitSlot::Comb,
                pack_name: "spec2s_eval_comb".into(),
                label: "spec2s_eval_comb".into(),
                units: refs,
                fallback_refs: None,
                fallback_owned: None,
                merge_kind: NativeMergeKind::Complete,
                policy: RollbackPolicy::Comb(settle_flags),
            },
        ));
    }

    // 2. Event FF kernels (`eval_apply_ff`, `eval_comb_apply_ff`, `eval_only_ff`, `apply_ff`).
    //    When `CompiledScheduler` owns execution and dispatches RTL through
    //    `rtl_dispatch_slots` (`eval_comb` + `scheduler_callees`), skip
    //    redundant host-side FF entry points so Tier 2 compiles in ~3x less
    //    time and promotes promptly.
    let event_count = tier1.event_count();
    let mut event_offsets: Vec<Option<(usize, bool)>> = vec![None; event_count];
    let mut comb_apply_offsets: Vec<Option<(usize, bool)>> = vec![None; event_count];
    let mut eval_only_offsets: HashMap<AbsoluteAddr, (usize, bool)> = HashMap::default();
    let mut apply_offsets: HashMap<AbsoluteAddr, (usize, bool)> = HashMap::default();

    if !has_compiled_scheduler {
        // Transition (`eval_apply_ff`)
        let mut seen_transition = HashSet::default();
        for (addr, units) in program
            .sir
            .updates
            .groups(celox_sir::UpdateEntry::Transition)
        {
            let canonical = program.design.events.canonical(*addr);
            if !seen_transition.insert(canonical) {
                continue;
            }
            let Some(ev) = tier1.event_by_addr(&canonical) else {
                continue;
            };
            let refs: Vec<_> = units.iter().collect();
            let sample_publish: Vec<_> = program
                .sir
                .updates
                .at(addr, celox_sir::UpdateEntry::Sample)
                .or_else(|| {
                    program
                        .sir
                        .updates
                        .at(&canonical, celox_sir::UpdateEntry::Sample)
                })
                .into_iter()
                .flatten()
                .chain(
                    program
                        .sir
                        .updates
                        .at(addr, celox_sir::UpdateEntry::Publish)
                        .or_else(|| {
                            program
                                .sir
                                .updates
                                .at(&canonical, celox_sir::UpdateEntry::Publish)
                        })
                        .into_iter()
                        .flatten(),
                )
                .collect();
            let fallback_refs = if !sample_publish.is_empty() {
                Some(sample_publish)
            } else {
                Some(refs.clone())
            };
            let w: usize = refs.iter().map(|u| unit_weight(u)).sum();
            prep_tasks.push((
                w,
                PrepTask {
                    slot: Tier2UnitSlot::EventTransition(ev.id),
                    pack_name: format!("spec2s_eval_apply_ff[{}]", ev.id),
                    label: "spec2s_eval_apply_ff".into(),
                    units: refs,
                    fallback_refs,
                    fallback_owned: None,
                    merge_kind: NativeMergeKind::Complete,
                    policy: RollbackPolicy::NoStableBeforeDeopt,
                },
            ));
        }

        // Fused (`eval_comb_apply_ff`) — only compile when guard-free so
        // native tick loops stay 100% exact without rollback ambiguity.
        let mut seen_from_inputs = HashSet::default();
        for (addr, units) in program
            .sir
            .updates
            .groups(celox_sir::UpdateEntry::FromInputs)
        {
            let canonical = program.design.events.canonical(*addr);
            if !seen_from_inputs.insert(canonical) {
                continue;
            }
            let Some(ev) = tier1.event_by_addr(&canonical) else {
                continue;
            };
            if ev.comb_apply_func.is_none() {
                continue;
            }
            let refs: Vec<_> = units.iter().collect();
            let w: usize = refs.iter().map(|u| unit_weight(u)).sum();
            prep_tasks.push((
                w,
                PrepTask {
                    slot: Tier2UnitSlot::EventCombApply(ev.id),
                    pack_name: format!("spec2s_eval_comb_apply_ff[{}]", ev.id),
                    label: "spec2s_eval_comb_apply_ff".into(),
                    units: refs,
                    fallback_refs: None,
                    fallback_owned: None,
                    merge_kind: NativeMergeKind::FromInputs,
                    policy: RollbackPolicy::NoGuardsAllowed,
                },
            ));
        }

        // Sample (`eval_only_ff`)
        let mut seen_sample = HashSet::default();
        let mut eval_only_ordinal = 0usize;
        for (addr, units) in program.sir.updates.groups(celox_sir::UpdateEntry::Sample) {
            let canonical = program.design.events.canonical(*addr);
            if !seen_sample.insert(canonical) {
                continue;
            }
            let refs: Vec<_> = units.iter().collect();
            let w: usize = refs.iter().map(|u| unit_weight(u)).sum();
            let ord = eval_only_ordinal;
            eval_only_ordinal += 1;
            prep_tasks.push((
                w,
                PrepTask {
                    slot: Tier2UnitSlot::EventEvalOnly(canonical),
                    pack_name: format!("spec2s_eval_only_ff[{ord}]"),
                    label: "spec2s_eval_only_ff".into(),
                    units: refs,
                    fallback_refs: None,
                    fallback_owned: None,
                    merge_kind: NativeMergeKind::Complete,
                    policy: RollbackPolicy::NoStableBeforeDeopt,
                },
            ));
        }

        // Publish (`apply_ff`)
        let mut seen_publish = HashSet::default();
        let mut apply_ordinal = 0usize;
        for (addr, units) in program.sir.updates.groups(celox_sir::UpdateEntry::Publish) {
            let canonical = program.design.events.canonical(*addr);
            if !seen_publish.insert(canonical) {
                continue;
            }
            let refs: Vec<_> = units.iter().collect();
            let w: usize = refs.iter().map(|u| unit_weight(u)).sum();
            let ord = apply_ordinal;
            apply_ordinal += 1;
            prep_tasks.push((
                w,
                PrepTask {
                    slot: Tier2UnitSlot::EventApply(canonical),
                    pack_name: format!("spec2s_apply_ff[{ord}]"),
                    label: "spec2s_apply_ff".into(),
                    units: refs,
                    fallback_refs: None,
                    fallback_owned: None,
                    merge_kind: NativeMergeKind::Complete,
                    policy: RollbackPolicy::NoStableBeforeDeopt,
                },
            ));
        }
    } // !has_compiled_scheduler

    // 3. Standalone pure-RTL `scheduler_callees` called by `CompiledScheduler`.
    let mut scheduler_callee_offsets: HashMap<usize, (usize, bool)> = HashMap::default();
    let mut seen_callee_indices: HashSet<usize> = HashSet::default();
    let unit_shape = |u: &ExecutionUnit<RegionedAbsoluteAddr>| {
        (u.entry_block_id, u.blocks.len(), u.register_map.len())
    };
    for &(_, target, _) in tier1.rtl_dispatch_slots() {
        let RtlDispatchTarget::SchedulerCallee(callee_idx) = target else {
            continue;
        };
        if !seen_callee_indices.insert(callee_idx) {
            continue;
        }
        let Some(unit) = program.scheduler_callees.get(callee_idx) else {
            continue;
        };
        let role = program
            .scheduler_callee_roles
            .get(callee_idx)
            .map(String::as_str)
            .unwrap_or("");
        let (policy, fallback_owned): (
            RollbackPolicy,
            Option<Vec<ExecutionUnit<RegionedAbsoluteAddr>>>,
        ) = if is_comb_callee_role(role) {
            (RollbackPolicy::Comb(settle_flags), None)
        } else if role.ends_with(" eval_apply") {
            // Find matching event's `Sample + Publish` so guarded FF domains
            // can fall back to `WORKING`-buffered writes before any `STABLE`
            // commit, passing `NoStableBeforeDeopt`.
            let callee_shape = unit_shape(unit);
            let mut matched: Option<Vec<ExecutionUnit<RegionedAbsoluteAddr>>> = None;
            for (ev_addr, trans_units) in program
                .sir
                .updates
                .groups(celox_sir::UpdateEntry::Transition)
            {
                if trans_units.len() != 1 || unit_shape(&trans_units[0]) != callee_shape {
                    continue;
                }
                let exact = trans_units[0] == *unit;
                let stripped =
                    !exact && *crate::settle::without_shadow_commits(&trans_units[0]) == *unit;
                if exact || stripped {
                    let canonical = program.design.events.canonical(*ev_addr);
                    let sp: Vec<ExecutionUnit<RegionedAbsoluteAddr>> = program
                        .sir
                        .updates
                        .at(ev_addr, celox_sir::UpdateEntry::Sample)
                        .or_else(|| {
                            program
                                .sir
                                .updates
                                .at(&canonical, celox_sir::UpdateEntry::Sample)
                        })
                        .into_iter()
                        .flatten()
                        .chain(
                            program
                                .sir
                                .updates
                                .at(ev_addr, celox_sir::UpdateEntry::Publish)
                                .or_else(|| {
                                    program
                                        .sir
                                        .updates
                                        .at(&canonical, celox_sir::UpdateEntry::Publish)
                                })
                                .into_iter()
                                .flatten(),
                        )
                        .map(|u| {
                            if stripped {
                                crate::settle::without_shadow_commits(u).into_owned()
                            } else {
                                u.clone()
                            }
                        })
                        .collect();
                    if !sp.is_empty() {
                        matched = Some(sp);
                    }
                    break;
                }
            }
            (RollbackPolicy::NoStableBeforeDeopt, matched)
        } else {
            (RollbackPolicy::NoStableBeforeDeopt, None)
        };
        let fallback_refs = if fallback_owned.is_none() && !is_comb_callee_role(role) {
            Some(vec![unit])
        } else {
            None
        };
        prep_tasks.push((
            unit_weight(unit),
            PrepTask {
                slot: Tier2UnitSlot::SchedulerCallee(callee_idx),
                pack_name: format!("spec2s_scheduler_callee[{callee_idx}]"),
                label: format!("spec2s_callee[{callee_idx}:{role}]"),
                units: vec![unit],
                fallback_refs,
                fallback_owned,
                merge_kind: NativeMergeKind::Complete,
                policy,
            },
        ));
    }

    // Phase A (parallel): prepare, specialize, optimize, and verify all units.
    let prep_workers = resolve_tier2_workers(compile_threads, prep_tasks.len());
    let prepared = run_parallel_tasks(prep_tasks, prep_workers, cancel, |task| {
        let fb_owned_refs: Option<Vec<&ExecutionUnit<RegionedAbsoluteAddr>>> =
            task.fallback_owned.as_ref().map(|v| v.iter().collect());
        let fallback: Option<&[&ExecutionUnit<RegionedAbsoluteAddr>]> = match &fb_owned_refs {
            Some(refs) => Some(refs.as_slice()),
            None => task.fallback_refs.as_deref(),
        };
        let out = prepare_speculative_group(
            &task.units,
            fallback,
            &layout_t2,
            &dead_masks,
            profile,
            allow_speculative_div,
            &task.label,
            task.merge_kind,
            options,
            task.policy,
            cancel,
        )?;
        Ok((task.slot, task.pack_name, task.label, out))
    })?;

    // Phase B (sequential, deterministic): merge local DeoptTables and remap
    // `SIRTerminator::Error` site IDs before machine-code emission.
    for (slot, pack_name, label, maybe_unit) in prepared {
        let Some((mut sir_eu, spec, local_table)) = maybe_unit else {
            continue;
        };
        if !local_table.sites.is_empty() {
            let base = u32::try_from(deopt_table.sites.len()).expect("deopt site count fits u32");
            remap_deopt_sites(&mut sir_eu, base);
            deopt_table.sites.extend(local_table.sites);
        }
        let w = unit_weight(&sir_eu);
        emit_tasks.push((
            w,
            EmitTask {
                slot,
                pack_name,
                label,
                sir_eu,
                spec,
            },
        ));
    }

    // Phase C (parallel): emit MIR -> regalloc -> x86/arm64 code across all units.
    let emit_workers = resolve_tier2_workers(compile_threads, emit_tasks.len());
    let emitted = run_parallel_tasks(emit_tasks, emit_workers, cancel, |task| {
        let compiled = emit_prepared_speculative_unit(
            task.sir_eu,
            task.spec,
            &layout_t2,
            &task.label,
            options,
            arena_ceiling,
            arena_fallback_base,
            cancel,
        )?;
        Ok((task.slot, task.pack_name, task.spec, compiled))
    })?;

    // Phase D (sequential, deterministic): pack code image & record entry offsets.
    for (slot, pack_name, spec, compiled) in emitted {
        if spec.unit_four_state {
            stats.mixed_units += 1;
        } else {
            stats.pure_2s_units += 1;
        }
        let off = pack(pack_name, &compiled)?;
        match slot {
            Tier2UnitSlot::Comb => comb_offset = Some((off, spec.has_guards)),
            Tier2UnitSlot::CombChunk(idx) => {
                if idx < comb_chunk_offsets.len() {
                    comb_chunk_offsets[idx] = Some((off, spec.has_guards));
                }
            }
            Tier2UnitSlot::EventTransition(ev_id) => {
                if ev_id < event_offsets.len() {
                    event_offsets[ev_id] = Some((off, spec.has_guards));
                }
            }
            Tier2UnitSlot::EventCombApply(ev_id) => {
                if ev_id < comb_apply_offsets.len() {
                    comb_apply_offsets[ev_id] = Some((off, spec.has_guards));
                }
            }
            Tier2UnitSlot::EventEvalOnly(canonical) => {
                eval_only_offsets.insert(canonical, (off, spec.has_guards));
            }
            Tier2UnitSlot::EventApply(canonical) => {
                apply_offsets.insert(canonical, (off, spec.has_guards));
            }
            Tier2UnitSlot::SchedulerCallee(callee_idx) => {
                scheduler_callee_offsets.insert(callee_idx, (off, spec.has_guards));
            }
        }
    }

    if !any_compiled {
        return Ok(None);
    }

    enum SlotPatchTarget {
        JitOffset(usize),
        #[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
        DirectPtr(usize),
    }

    // Emit compact 33-byte JIT trampoline stubs (13-byte fast path with direct
    // `call rel32`, zero memory loads, zero indirect branches) for guarded
    // `ExternFunctionTable` RTL dispatch slots on x86_64.
    let mut slot_patch_targets: Vec<(usize, SlotPatchTarget)> = Vec::new();
    let mut trampoline_specs: Vec<(usize, NativeSimFunc, bool)> = Vec::new();
    for &(slot, target, tier1_func) in tier1.rtl_dispatch_slots() {
        let off_entry = match target {
            RtlDispatchTarget::Comb => comb_offset,
            RtlDispatchTarget::CombChunk(idx) => comb_chunk_offsets.get(idx).copied().flatten(),
            RtlDispatchTarget::EventTransition(event_id) => {
                event_offsets.get(event_id).copied().flatten()
            }
            RtlDispatchTarget::SchedulerCallee(callee_idx) => {
                scheduler_callee_offsets.get(&callee_idx).copied()
            }
        };
        let Some((unit_offset, has_guards)) = off_entry else {
            continue;
        };
        if !has_guards {
            slot_patch_targets.push((slot, SlotPatchTarget::JitOffset(unit_offset)));
            continue;
        }
        let is_comb = match target {
            RtlDispatchTarget::Comb | RtlDispatchTarget::CombChunk(_) => true,
            RtlDispatchTarget::SchedulerCallee(callee_idx) => program
                .scheduler_callee_roles
                .get(callee_idx)
                .is_some_and(|role| is_comb_callee_role(role)),
            RtlDispatchTarget::EventTransition(_) => false,
        };
        let idx = trampoline_specs.len();
        trampoline_specs.push((unit_offset, tier1_func, is_comb));

        #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
        {
            while !packed_code.len().is_multiple_of(16) {
                packed_code.push(0xCC);
            }
            let stub_offset = packed_code.len();
            let rel = (unit_offset as isize) - ((stub_offset + 6) as isize);
            let rel32 = i32::try_from(rel).map_err(|_| {
                SimulatorError::from(CodegenError::Message {
                    message: "speculative Tier 2 stub rel32 overflow".into(),
                })
            })?;
            let idx32 = u32::try_from(idx).map_err(|_| {
                SimulatorError::from(CodegenError::Message {
                    message: "speculative Tier 2 trampoline index overflow".into(),
                })
            })?;
            let handler =
                super::runtime::speculative_deopt_trampoline_cold as *const () as usize as u64;
            // Fast path (13 bytes): push rdi; call rel32; pop rdi; test rax,rax; js +1; ret
            packed_code.push(0x57);
            packed_code.push(0xE8);
            packed_code.extend_from_slice(&rel32.to_le_bytes());
            packed_code.push(0x5F);
            packed_code.extend_from_slice(&[0x48, 0x85, 0xC0]);
            packed_code.extend_from_slice(&[0x78, 0x01]);
            packed_code.push(0xC3);
            // Cold deopt path (20 bytes): mov rsi, rax; mov edx, idx; movabs rax, handler; jmp rax
            packed_code.extend_from_slice(&[0x48, 0x89, 0xC6]);
            packed_code.push(0xBA);
            packed_code.extend_from_slice(&idx32.to_le_bytes());
            packed_code.extend_from_slice(&[0x48, 0xB8]);
            packed_code.extend_from_slice(&handler.to_le_bytes());
            packed_code.extend_from_slice(&[0xFF, 0xE0]);
            slot_patch_targets.push((slot, SlotPatchTarget::JitOffset(stub_offset)));
        }
        #[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
        {
            if let Some(trampoline_fn) = super::runtime::fallback_trampoline_fn(idx) {
                slot_patch_targets.push((slot, SlotPatchTarget::DirectPtr(trampoline_fn as usize)));
            }
        }
    }

    let jit_symbols: Vec<jit_mem::JitSymbol> = symbols
        .iter()
        .map(|s| jit_mem::JitSymbol {
            offset: s.offset,
            size: s.size,
            name: s.name.clone(),
        })
        .collect();
    let jit_image = jit_mem::JitCode::new_named_with_symbols_profiled(
        &packed_code,
        "celox_spec2s_tier2",
        &jit_symbols,
        options.x86_options.diagnostics.perf_map,
    )
    .map_err(|source| SimulatorError::from(CodegenError::NativeMemory { source }))?;

    let to_entry = |(offset, has_guards): (usize, bool)| -> Result<Tier2Entry, SimulatorError> {
        Ok(Tier2Entry {
            func: native_function_at(&jit_image, offset)?,
            has_guards,
        })
    };

    let mut slot_patches = Vec::with_capacity(slot_patch_targets.len());
    for (slot, target) in slot_patch_targets {
        let ptr = match target {
            SlotPatchTarget::JitOffset(offset) => native_function_at(&jit_image, offset)? as usize,
            #[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
            SlotPatchTarget::DirectPtr(ptr) => ptr,
        };
        slot_patches.push((slot, ptr));
    }
    let mut trampolines = Vec::with_capacity(trampoline_specs.len());
    for (_unit_offset, tier1_func, is_comb) in trampoline_specs {
        trampolines.push(TrampolineEntry {
            #[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
            tier2_func: native_function_at(&jit_image, _unit_offset)?,
            tier1_func,
            is_comb,
        });
    }

    let comb = comb_offset.map(to_entry).transpose()?;
    let events = event_offsets
        .into_iter()
        .map(|o| o.map(to_entry).transpose())
        .collect::<Result<Vec<_>, _>>()?;
    let comb_apply = comb_apply_offsets
        .into_iter()
        .map(|o| o.map(to_entry).transpose())
        .collect::<Result<Vec<_>, _>>()?;
    let eval_only = eval_only_offsets
        .into_iter()
        .map(|(k, v)| Ok((k, to_entry(v)?)))
        .collect::<Result<HashMap<_, _>, SimulatorError>>()?;
    let apply = apply_offsets
        .into_iter()
        .map(|(k, v)| Ok((k, to_entry(v)?)))
        .collect::<Result<HashMap<_, _>, SimulatorError>>()?;

    stats.guard_sites = deopt_table.sites.len();
    stats.compile_ms = started.elapsed().as_millis() as u64;

    Ok(Some(CompiledTier2Bundle {
        _jit_image: jit_image,
        comb,
        events,
        comb_apply,
        eval_only,
        apply,
        slot_patches,
        trampolines,
        known_2s: profile.known_2s.clone(),
        known_2s_offsets,
        stable_mask_checks,
        working_mask_zeros,
        deopt_table,
        required_state_size,
        stats,
    }))
}
