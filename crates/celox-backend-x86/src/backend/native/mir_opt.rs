//! MIR optimization passes: run between ISel and regalloc.
//!
//! Pass implementations are grouped by responsibility in child modules;
//! `pipeline` owns pass ordering, and this module provides shared CFG and
//! register utilities plus the remaining lightweight passes.
//!
//! - Copy propagation: `v2 = mov v1` → replace all uses of v2 with v1
//! - Dead code elimination: remove instructions whose defs are unused

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::function_unit::FrameWindow;
use super::memory_effect;
use super::mir::*;
use super::regalloc::assignment::{AssignmentMap, PhysReg, clobbers};
use crate::{HashMap, HashSet};

mod algebraic;
mod bit_copy;
mod bit_permutation;
mod bitmap_worklist;
mod boolean;
mod branch_merge;
pub(super) use branch_merge::merge_guarded_updates;
mod circular_scan;
mod constants;
mod counted_loop;
mod dead_code;
pub(super) use dead_code::removable_definition;
mod exclusive_loop;
mod gvn;
mod gvn_liveness;
mod immediates;
mod increment_change;
mod known_bits;
mod load_table;
mod loop_guard;
mod masks;
mod memory_forward;
mod memory_peephole;
mod pipeline;
mod post_regalloc;
mod selection;

use algebraic::algebraic_simplify;
use bit_copy::{
    eliminate_redundant_or_terms, fold_reconstructed_bit_partitions, fold_relocated_bit_copy_groups,
};
use bit_permutation::{
    fold_add_chain_to_popcnt, fold_bit_toggle_insert, fold_byte_enable_spread_to_pdep,
    fold_deposit_chain_to_pdep, fold_extract_chain_to_pext, fold_swar_stride_pack_to_pext,
    fold_xor_chain_to_pext,
};
use constants::{constant_dedup, constant_fold};
use gvn::global_gvn;
use immediates::{
    and_imm_ok, fold_imm_use, fold_late_serial_and_immediates, lower_to_imm_forms,
    sign_extended_i32,
};
use masks::{
    ValueDefinition, global_possible_one_bits, machine_width_mask, mask_width, possible_bits,
    redundant_mask_eliminate,
};
pub(super) use memory_forward::eliminate_redundant_local_stores;
use memory_forward::{
    forward_live_partial_stores, forward_local_store_loads, promote_partial_store_round_trips,
};
use memory_peephole::{fold_contiguous_load_packs, fold_contiguous_memory_copies};
pub(crate) use post_regalloc::post_regalloc_direct_load_cse;
pub use post_regalloc::{post_regalloc_cleanup, post_regalloc_peephole};
use selection::{fuse_compare_selects, sink_selected_indexed_loads};

#[cfg(test)]
mod memory_forward_tests;
#[cfg(any(target_arch = "x86_64", feature = "cross-codegen"))]
pub(crate) use pipeline::optimize_baseline;
pub use pipeline::{optimize, optimize_with_diagnostics};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VRegCompaction {
    pub before: u32,
    pub after: u32,
}

/// Remove holes left in the VReg namespace by MIR optimization.
///
/// ISel can create many temporary machine values which disappear during DCE.
/// Register allocation indexes several analysis tables by raw VReg ID, so
/// retaining those dead IDs makes its memory cost proportional to historical
/// ISel output rather than to the optimized MIR it actually allocates.
///
/// The remap is stable and monotonic: surviving old IDs are assigned dense new
/// IDs in ascending order. This preserves deterministic MIR output and lets us
/// rewrite use operands in place without a temporary VReg namespace.
pub(crate) fn compact_vregs(func: &mut MFunction) -> VRegCompaction {
    let before = func.vregs.count();
    let old_count = before as usize;
    assert_eq!(
        func.spill_descs.len(),
        old_count,
        "MIR VReg compaction requires one spill descriptor per VReg"
    );

    let mut referenced = vec![false; old_count];
    let mark = |referenced: &mut [bool], value: VReg| {
        let slot = referenced
            .get_mut(value.0 as usize)
            .expect("MIR VReg reference must be inside the allocated namespace");
        *slot = true;
    };
    for block in &func.blocks {
        for phi in &block.phis {
            mark(&mut referenced, phi.dst);
            for &(_, source) in &phi.sources {
                mark(&mut referenced, source);
            }
        }
        for inst in &block.insts {
            if let Some(destination) = inst.def() {
                mark(&mut referenced, destination);
            }
            for source in inst.uses() {
                mark(&mut referenced, source);
            }
        }
    }

    let mut old_to_new = vec![u32::MAX; old_count];
    let mut after = 0u32;
    for (old, is_referenced) in referenced.iter().copied().enumerate() {
        if is_referenced {
            old_to_new[old] = after;
            after = after.checked_add(1).expect("dense VReg count overflow");
        }
    }
    if after == before {
        return VRegCompaction { before, after };
    }

    let remap = |value: VReg| {
        let mapped = old_to_new[value.0 as usize];
        assert_ne!(
            mapped,
            u32::MAX,
            "executable MIR reference must survive VReg compaction"
        );
        VReg(mapped)
    };

    for block in &mut func.blocks {
        for phi in &mut block.phis {
            phi.dst = remap(phi.dst);
            for (_, source) in &mut phi.sources {
                *source = remap(*source);
            }
        }
        for inst in &mut block.insts {
            // The dense mapping never increases an ID. Rewriting original
            // operands from low to high therefore cannot revisit a newly
            // assigned ID as if it were an old operand.
            for source in inst.uses().sorted_unique() {
                inst.rewrite_use(source, remap(source));
            }
            if let Some(destination) = inst.def_mut() {
                *destination = remap(*destination);
            }
        }
    }

    let mut spill_descs = Vec::with_capacity(after as usize);
    for (old, is_referenced) in referenced.into_iter().enumerate() {
        if !is_referenced {
            continue;
        }
        let mut descriptor = func.spill_descs[old].clone();
        if let Some(mut insert) = descriptor.state_insert {
            let mapped = old_to_new[insert.value.0 as usize];
            if mapped == u32::MAX {
                // Provenance naming an instruction removed by MIR DCE cannot
                // provide an executable reload recipe anymore.
                descriptor.state_insert = None;
            } else {
                insert.value = VReg(mapped);
                descriptor.state_insert = Some(insert);
            }
        }
        spill_descs.push(descriptor);
    }

    let mut allocator = VRegAllocator::new();
    for _ in 0..after {
        allocator.alloc();
    }
    func.vregs = allocator;
    func.spill_descs = spill_descs;
    VRegCompaction { before, after }
}

fn inst_may_write_direct_slot(inst: &MInst, base: BaseReg, offset: i32, size: OpSize) -> bool {
    let writes = memory_effect::writes(inst);
    if matches!(
        writes.unknown_memory(),
        Some(memory_effect::UnknownMemory::Direct(b)) if b == base
    ) {
        return true;
    }
    let start = i64::from(offset);
    let end = start + i64::from(size.bytes());
    writes
        .ranges()
        .any(|r| r.base == base && r.end().is_none_or(|r_end| r.offset < end && start < r_end))
}

fn has_intervening_slot_write(
    insts: &[MInst],
    deleted: &[bool],
    write_indices: &[usize],
    load_idx: usize,
    store_idx: usize,
    base: BaseReg,
    offset: i32,
    size: OpSize,
) -> bool {
    let pos = write_indices.partition_point(|&idx| idx <= load_idx);
    for &idx in &write_indices[pos..] {
        if idx >= store_idx {
            break;
        }
        if !deleted[idx] && inst_may_write_direct_slot(&insts[idx], base, offset, size) {
            return true;
        }
    }
    false
}

/// Select x86 direct-memory updates for local load/ALU/store chains
/// (including non-adjacent single-use chains and associative OR chains with
/// no intervening aliasing write), and immediate stores for stores of
/// constant registers.
///
/// The SSA temporaries must have no other users. Wider immediates are
/// truncated to the access width, exactly as the original final store
/// truncates the register. A store of a constant register becomes
/// `mov [mem], imm`: the constant is usually defined once for the whole
/// function and would otherwise be rematerialized into a register before
/// each store. Constants left without a use are removed.
pub(crate) fn fold_direct_immediate_stores(func: &mut MFunction) -> usize {
    let mut use_counts = HashMap::<VReg, usize>::default();
    let mut constants = HashMap::<VReg, u64>::default();
    for block in &func.blocks {
        for phi in &block.phis {
            for (_, source) in &phi.sources {
                *use_counts.entry(*source).or_default() += 1;
            }
        }
        for inst in &block.insts {
            for source in inst.uses() {
                *use_counts.entry(source).or_default() += 1;
            }
            if let MInst::LoadImm { dst, value } = inst {
                constants.insert(*dst, *value);
            }
        }
    }
    let mut folded_constants = 0usize;
    for block in &mut func.blocks {
        for inst in &mut block.insts {
            let MInst::Store {
                base,
                offset,
                src,
                size,
            } = *inst
            else {
                continue;
            };
            let Some(&value) = constants.get(&src) else {
                continue;
            };
            let imm = match size {
                OpSize::S8 => value & u64::from(u8::MAX),
                OpSize::S16 => value & u64::from(u16::MAX),
                OpSize::S32 => value & u64::from(u32::MAX),
                OpSize::S64 => {
                    if sign_extended_i32(value).is_none() {
                        continue;
                    }
                    value
                }
            };
            *inst = MInst::StoreImm {
                base,
                offset,
                size,
                imm,
            };
            *use_counts.get_mut(&src).expect("counted store source") -= 1;
            folded_constants += 1;
        }
    }
    if folded_constants > 0 {
        for block in &mut func.blocks {
            block.insts.retain(|inst| {
                !matches!(inst, MInst::LoadImm { dst, .. } if use_counts.get(dst).copied().unwrap_or(0) == 0)
            });
        }
    }

    let mut folded = 0usize;
    for block in &mut func.blocks {
        let len = block.insts.len();
        if len < 3 {
            continue;
        }
        let mut def_idx: HashMap<VReg, usize> = HashMap::default();
        let mut write_indices: Vec<usize> = Vec::new();
        for (idx, inst) in block.insts.iter().enumerate() {
            if let Some(dst) = inst.def() {
                def_idx.insert(dst, idx);
            }
            if memory_effect::writes(inst).has_effect() {
                write_indices.push(idx);
            }
        }
        let mut deleted = vec![false; len];
        let mut block_folded = 0usize;

        for store_idx in 0..len {
            let MInst::Store {
                base: store_base,
                offset: store_offset,
                src: stored,
                size: store_size,
            } = block.insts[store_idx]
            else {
                continue;
            };
            if use_counts.get(&stored).copied() != Some(1) {
                continue;
            }
            let Some(&update_idx) = def_idx.get(&stored) else {
                continue;
            };
            if deleted[update_idx] || update_idx >= store_idx {
                continue;
            }

            // Case 1: Immediate RMW (`Load` -> `AndImm`/`AndImm32`/`OrImm` -> `Store`).
            let imm_info = match block.insts[update_idx] {
                MInst::AndImm { dst, src, imm } if dst == stored => Some((src, imm, false, false)),
                MInst::AndImm32 { dst, src, imm } if dst == stored => {
                    Some((src, u64::from(imm), false, true))
                }
                MInst::OrImm { dst, src, imm } if dst == stored => Some((src, imm, true, false)),
                _ => None,
            };
            if let Some((loaded, immediate, is_or, word32)) = imm_info {
                if use_counts.get(&loaded).copied() == Some(1)
                    && let Some(&load_idx) = def_idx.get(&loaded)
                    && !deleted[load_idx]
                    && load_idx < update_idx
                    && matches!(
                        block.insts[load_idx],
                        MInst::Load {
                            dst,
                            base,
                            offset,
                            size,
                        } if dst == loaded
                            && base == store_base
                            && offset == store_offset
                            && size == store_size
                    )
                    && !has_intervening_slot_write(
                        &block.insts,
                        &deleted,
                        &write_indices,
                        load_idx,
                        store_idx,
                        store_base,
                        store_offset,
                        store_size,
                    )
                {
                    let width_mask = match store_size {
                        OpSize::S8 => u64::from(u8::MAX),
                        OpSize::S16 => u64::from(u16::MAX),
                        OpSize::S32 => u64::from(u32::MAX),
                        OpSize::S64 => u64::MAX,
                    };
                    let immediate = immediate & width_mask;
                    // x86-64 encodes a qword ALU immediate by sign-extending
                    // imm32. AndImm32 additionally promises a zero-extended
                    // 32-bit result, so its qword form is equivalent only
                    // while that sign extension also has zero upper bits.
                    let encodable = store_size != OpSize::S64
                        || if word32 {
                            immediate <= i32::MAX as u64
                        } else {
                            sign_extended_i32(immediate).is_some()
                        };
                    if encodable {
                        deleted[load_idx] = true;
                        deleted[update_idx] = true;
                        block.insts[store_idx] = if is_or {
                            MInst::OrStoreImm {
                                base: store_base,
                                offset: store_offset,
                                size: store_size,
                                imm: immediate,
                            }
                        } else {
                            MInst::AndStoreImm {
                                base: store_base,
                                offset: store_offset,
                                size: store_size,
                                imm: immediate,
                            }
                        };
                        block_folded += 1;
                    }
                }
                continue;
            }

            // Case 2: Associative register OR chain (`Load` -> `Or`/`Or32`+ -> `Store`).
            // Because bitwise OR is associative and commutative,
            // `(((load | x1) | x2) | ... | xn)` stored back to the same slot
            // with no intervening aliasing write rewrites to `OrStore(slot, x1 | x2 | ... | xn)`
            // without loading the slot early.
            let is_matching_load =
                |insts: &[MInst], deleted: &[bool], reg: VReg| -> Option<usize> {
                    if use_counts.get(&reg).copied() != Some(1) {
                        return None;
                    }
                    let &idx = def_idx.get(&reg)?;
                    if deleted[idx] || idx >= store_idx {
                        return None;
                    }
                    matches!(
                        insts[idx],
                        MInst::Load {
                            dst,
                            base,
                            offset,
                            size,
                        } if dst == reg
                            && base == store_base
                            && offset == store_offset
                            && size == store_size
                    )
                    .then_some(idx)
                };
            let or_operands = |inst: &MInst, expected_dst: VReg| -> Option<(VReg, VReg)> {
                match *inst {
                    MInst::Or { dst, lhs, rhs } if dst == expected_dst => Some((lhs, rhs)),
                    // Or32 zero-extends to 64 bits; folding into an S64
                    // memory OR would not clear the upper 32 bits.
                    MInst::Or32 { dst, lhs, rhs }
                        if dst == expected_dst && store_size != OpSize::S64 =>
                    {
                        Some((lhs, rhs))
                    }
                    _ => None,
                }
            };

            let mut cur_reg = stored;
            let mut cur_idx = update_idx;
            let mut next_in_chain: Option<(usize, VReg)> = None;
            let mut found: Option<(usize, usize, VReg, Option<(usize, VReg)>)> = None;
            for _ in 0..64 {
                let Some((lhs, rhs)) = or_operands(&block.insts[cur_idx], cur_reg) else {
                    break;
                };
                if let Some(load_idx) = is_matching_load(&block.insts, &deleted, lhs) {
                    found = Some((load_idx, cur_idx, rhs, next_in_chain));
                    break;
                }
                if let Some(load_idx) = is_matching_load(&block.insts, &deleted, rhs) {
                    found = Some((load_idx, cur_idx, lhs, next_in_chain));
                    break;
                }
                let step = [lhs, rhs].into_iter().find_map(|cand| {
                    if use_counts.get(&cand).copied() != Some(1) {
                        return None;
                    }
                    let &cand_idx = def_idx.get(&cand)?;
                    if deleted[cand_idx] || cand_idx >= cur_idx {
                        return None;
                    }
                    or_operands(&block.insts[cand_idx], cand).map(|_| (cand, cand_idx))
                });
                let Some((cand, cand_idx)) = step else {
                    break;
                };
                next_in_chain = Some((cur_idx, cand));
                cur_reg = cand;
                cur_idx = cand_idx;
            }

            if let Some((load_idx, top_or_idx, top_other, child)) = found
                && !has_intervening_slot_write(
                    &block.insts,
                    &deleted,
                    &write_indices,
                    load_idx,
                    store_idx,
                    store_base,
                    store_offset,
                    store_size,
                )
            {
                deleted[load_idx] = true;
                deleted[top_or_idx] = true;
                let or_store_src = match child {
                    None => top_other,
                    Some((child_idx, top_dst)) => {
                        block.insts[child_idx].rewrite_use(top_dst, top_other);
                        stored
                    }
                };
                block.insts[store_idx] = MInst::OrStore {
                    base: store_base,
                    offset: store_offset,
                    size: store_size,
                    src: or_store_src,
                };
                block_folded += 1;
            }
        }

        if block_folded > 0 {
            let mut keep = deleted.into_iter();
            block.insts.retain(|_| !keep.next().unwrap_or(false));
            folded += block_folded;
        }
    }
    folded + folded_constants
}

// Emission picks the frame register from the static displacement,
// before applying the dynamic index. Equal offset sums alone do not
// justify changing the base register of a function-unit access.
fn uses_frame(window: Option<FrameWindow>, base: BaseReg, offset: i32) -> bool {
    let Some(window) = window else {
        return false;
    };
    base == BaseReg::SimState && window.frame_offset(offset).is_some()
}

fn same_address_base(window: Option<FrameWindow>, base: BaseReg, old: i32, new: i32) -> bool {
    uses_frame(window, base, old) == uses_frame(window, base, new)
}

/// A widened operand must still be addressable through one register.
/// Check the half-open extent, including a frame strictly inside it.
fn single_address_range(window: Option<FrameWindow>, base: BaseReg, start: i64, end: i64) -> bool {
    let Some(window) = window else {
        return true;
    };
    if base != BaseReg::SimState {
        return true;
    }
    let frame = i64::from(window.base);
    let limit = frame + i64::from(window.size);
    end <= frame || limit <= start || (frame <= start && end <= limit)
}

/// Fold single-use byte displacements and power-of-two indexes into x86
/// memory operands. The offset must remain an encodable signed displacement;
/// scaling preserves the original modulo-64-bit address arithmetic. The alias
/// range still describes the entire original object.
fn fold_indexed_load_addresses(func: &mut MFunction) {
    let mut use_counts = HashMap::<VReg, usize>::default();
    for block in &func.blocks {
        for phi in &block.phis {
            for (_, source) in &phi.sources {
                *use_counts.entry(*source).or_default() += 1;
            }
        }
        for inst in &block.insts {
            for source in inst.uses() {
                *use_counts.entry(source).or_default() += 1;
            }
        }
    }

    for block in &mut func.blocks {
        let mut shifts = HashMap::<VReg, (VReg, u8)>::default();
        let mut displacements = HashMap::<VReg, (VReg, i32)>::default();
        for inst in &mut block.insts {
            if let MInst::AddImm { dst, src, imm } = inst {
                displacements.insert(*dst, (*src, *imm));
                continue;
            }
            if let MInst::ShlImm { dst, src, imm } = inst {
                if (1..=3).contains(imm) {
                    shifts.insert(*dst, (*src, *imm));
                }
                continue;
            }
            let MInst::LoadIndexed {
                base,
                offset,
                index,
                scale,
                ..
            } = inst
            else {
                continue;
            };
            if use_counts.get(index).copied() == Some(1)
                && let Some(&(source, displacement)) = displacements.get(index)
                && let Some(displacement) = displacement.checked_mul(i32::from(*scale))
                && let Some(adjusted) = offset.checked_add(displacement)
                && same_address_base(func.frame_window, *base, *offset, adjusted)
            {
                *index = source;
                *offset = adjusted;
            }
            if *scale != 1 || use_counts.get(index).copied() != Some(1) {
                continue;
            }
            let Some((unscaled, shift)) = shifts.get(index).copied() else {
                continue;
            };
            *index = unscaled;
            *scale = 1 << shift;
        }
    }
}

/// Each successful allocation advances the dense ID counter by one.
/// Reject an optional rewrite before its first allocation or CFG edit.
fn has_vreg_capacity(vregs: &VRegAllocator, additional: usize) -> bool {
    additional <= (u32::MAX - vregs.count()) as usize
}

/// Allocate an optional helper before changing a definition. Exhausting
/// scalar IDs leaves the original instructions and spill table intact.
fn try_alloc_helper(
    vregs: &mut VRegAllocator,
    spill_descs: &mut Vec<SpillDesc>,
    desc: SpillDesc,
) -> Option<VReg> {
    let value = vregs.try_alloc().ok()?;
    while spill_descs.len() < value.0 as usize {
        spill_descs.push(SpillDesc::transient());
    }
    spill_descs.push(desc);
    Some(value)
}

/// Keep allocation metadata in sync with constants created by MIR rewrites.
///
/// ISel attaches `Remat` descriptors to constants it creates directly, but
/// constant folding and algebraic simplification can turn a transient value
/// into a `LoadImm`.  Leaving the old `Stack` descriptor on that destination
/// makes register allocation emit a real spill for a value that should simply
/// be reconstructed at its use.
fn refresh_constant_spill_descs(func: &mut MFunction) {
    for block in &func.blocks {
        for inst in &block.insts {
            if let MInst::LoadImm { dst, value } = inst {
                func.spill_descs[dst.0 as usize] = SpillDesc::remat(*value);
            }
        }
    }
}

/// Fold comparisons whose result follows from a conservative unsigned upper
/// bound. Legalization expresses an x86 variable-shift guard as
/// `count < 64 ? raw_shift : 0`; bit-offset lowering commonly defines count as
/// `offset & 7`, so retaining that guard is unnecessary. Bounds here are
/// intentionally limited to operations that cannot underestimate a value.
fn fold_proven_comparisons(func: &mut MFunction) {
    let mut defs = HashMap::default();
    for block in &func.blocks {
        for inst in &block.insts {
            if let Some(dst) = inst.def() {
                defs.insert(dst, inst);
            }
        }
    }
    // Prove against the original definitions, then apply only the rewrites.
    // Cloning every instruction here multiplies memory for large SMP designs.
    let mut replacements = Vec::new();
    let mut upper_bounds = UpperBounds::default();
    for (block_index, block) in func.blocks.iter().enumerate() {
        for (inst_index, inst) in block.insts.iter().enumerate() {
            let replacement = match inst {
                MInst::CmpSelect {
                    dst,
                    lhs,
                    rhs,
                    kind: CmpKind::LtU,
                    true_val,
                    ..
                } if matches!(defs.get(rhs), Some(MInst::LoadImm { value, .. }) if *value > 0
                    && unsigned_upper_bound(
                        *lhs,
                        &defs,
                        &mut upper_bounds,
                    )
                    .is_some_and(|bound| bound < *value)) =>
                {
                    Some(MInst::Mov {
                        dst: *dst,
                        src: *true_val,
                    })
                }
                MInst::CmpImmSelect {
                    dst,
                    lhs,
                    imm,
                    kind: CmpKind::LtU,
                    true_val,
                    ..
                } if *imm > 0
                    && unsigned_upper_bound(*lhs, &defs, &mut upper_bounds)
                        .is_some_and(|bound| bound < *imm as u64) =>
                {
                    Some(MInst::Mov {
                        dst: *dst,
                        src: *true_val,
                    })
                }
                _ => None,
            };
            if let Some(replacement) = replacement {
                replacements.push((block_index, inst_index, replacement));
            }
        }
    }
    drop(defs);
    for (block, inst, replacement) in replacements {
        func.blocks[block].insts[inst] = replacement;
    }
}

/// Remove redundant normalization of values already known to be boolean, and
/// fold an exclusively consumed `cmp.eq (cmp ...), 0` by inverting the inner
/// comparison. These forms become visible especially after immediate lowering;
/// eliminating them here avoids materializing an intermediate condition.
fn fold_boolean_normalizations(func: &mut MFunction) {
    let mut defs = HashMap::default();
    let mut use_counts = HashMap::<VReg, usize>::default();
    for block in &func.blocks {
        for phi in &block.phis {
            for &(_, source) in &phi.sources {
                *use_counts.entry(source).or_default() += 1;
            }
        }
        for inst in &block.insts {
            if let Some(dst) = inst.def() {
                defs.insert(dst, inst);
            }
            for source in inst.uses() {
                *use_counts.entry(source).or_default() += 1;
            }
        }
    }
    // Prove against the original definitions, then apply only the rewrites.
    // Cloning every instruction here multiplies memory for large SMP designs.
    let mut replacements = Vec::new();
    let mut upper_bounds = UpperBounds::default();
    for (block_index, block) in func.blocks.iter().enumerate() {
        for (inst_index, inst) in block.insts.iter().enumerate() {
            let replacement = match inst {
                MInst::CmpImm {
                    dst,
                    lhs,
                    imm: 0,
                    kind: CmpKind::Ne,
                } if unsigned_upper_bound(*lhs, &defs, &mut upper_bounds)
                    .is_some_and(|bound| bound <= 1) =>
                {
                    Some(MInst::Mov {
                        dst: *dst,
                        src: *lhs,
                    })
                }
                MInst::Cmp {
                    dst,
                    lhs,
                    rhs,
                    kind: CmpKind::Ne,
                } if unsigned_upper_bound(*rhs, &defs, &mut upper_bounds) == Some(0)
                    && unsigned_upper_bound(*lhs, &defs, &mut upper_bounds)
                        .is_some_and(|bound| bound <= 1) =>
                {
                    Some(MInst::Mov {
                        dst: *dst,
                        src: *lhs,
                    })
                }
                MInst::CmpImm {
                    dst,
                    lhs,
                    imm: 0,
                    kind: CmpKind::Eq,
                } if use_counts.get(lhs).copied() == Some(1) => match defs.get(lhs) {
                    Some(MInst::Cmp { lhs, rhs, kind, .. }) => Some(MInst::Cmp {
                        dst: *dst,
                        lhs: *lhs,
                        rhs: *rhs,
                        kind: invert_compare_kind(*kind),
                    }),
                    Some(MInst::CmpImm { lhs, imm, kind, .. }) => Some(MInst::CmpImm {
                        dst: *dst,
                        lhs: *lhs,
                        imm: *imm,
                        kind: invert_compare_kind(*kind),
                    }),
                    _ => None,
                },
                _ => None,
            };
            if let Some(replacement) = replacement {
                replacements.push((block_index, inst_index, replacement));
            }
        }
    }
    drop(defs);
    for (block, inst, replacement) in replacements {
        func.blocks[block].insts[inst] = replacement;
    }
}

fn invert_compare_kind(kind: CmpKind) -> CmpKind {
    match kind {
        CmpKind::Eq => CmpKind::Ne,
        CmpKind::Ne => CmpKind::Eq,
        CmpKind::LtU => CmpKind::GeU,
        CmpKind::LtS => CmpKind::GeS,
        CmpKind::LeU => CmpKind::GtU,
        CmpKind::LeS => CmpKind::GtS,
        CmpKind::GtU => CmpKind::LeU,
        CmpKind::GtS => CmpKind::LeS,
        CmpKind::GeU => CmpKind::LtU,
        CmpKind::GeS => CmpKind::LtS,
    }
}

/// Read-only view of the defining instruction of each VReg, so bound proofs
/// can consume borrowed maps without cloning definitions.
trait DefLookup {
    fn def_inst(&self, reg: VReg) -> Option<&MInst>;
}

impl DefLookup for HashMap<VReg, MInst> {
    fn def_inst(&self, reg: VReg) -> Option<&MInst> {
        self.get(&reg)
    }
}

impl DefLookup for HashMap<VReg, &MInst> {
    fn def_inst(&self, reg: VReg) -> Option<&MInst> {
        self.get(&reg).copied()
    }
}

impl DefLookup for Vec<Option<&MInst>> {
    fn def_inst(&self, reg: VReg) -> Option<&MInst> {
        self[reg.0 as usize]
    }
}

#[derive(Clone, Copy)]
enum Bound {
    Known(u64),
    Copy(VReg),
    Mask(VReg, u64),
    Shift(VReg, u8),
    And(VReg, VReg),
    Boolean(VReg, VReg),
    Select(VReg, VReg),
}

impl Bound {
    fn expression(inst: &MInst) -> Option<Self> {
        Some(match *inst {
            MInst::LoadImm { value, .. } => Self::Known(value),
            MInst::Load { size, .. } | MInst::LoadIndexed { size, .. } => Self::Known(match size {
                OpSize::S8 => u64::from(u8::MAX),
                OpSize::S16 => u64::from(u16::MAX),
                OpSize::S32 => u64::from(u32::MAX),
                OpSize::S64 => u64::MAX,
            }),
            MInst::Mov { src, .. } => Self::Copy(src),
            MInst::Mov32 { .. }
            | MInst::Add32 { .. }
            | MInst::Sub32 { .. }
            | MInst::Mul32 { .. }
            | MInst::MulImm32 { .. }
            | MInst::And32 { .. }
            | MInst::Or32 { .. }
            | MInst::Xor32 { .. } => Self::Known(u64::from(u32::MAX)),
            MInst::AndImm32 { imm, .. } => Self::Known(u64::from(imm)),
            MInst::AndImm { src, imm, .. } => Self::Mask(src, imm),
            MInst::And { lhs, rhs, .. } => Self::And(lhs, rhs),
            MInst::Or { lhs, rhs, .. } | MInst::Xor { lhs, rhs, .. } => Self::Boolean(lhs, rhs),
            MInst::ShrImm { src, imm, .. } => Self::Shift(src, imm),
            MInst::Cmp { .. } | MInst::CmpImm { .. } => Self::Known(1),
            MInst::Select {
                true_val,
                false_val,
                ..
            }
            | MInst::CmpSelect {
                true_val,
                false_val,
                ..
            }
            | MInst::CmpImmSelect {
                true_val,
                false_val,
                ..
            }
            | MInst::GuardedCmpSelect {
                true_val,
                false_val,
                ..
            } => Self::Select(true_val, false_val),
            _ => return None,
        })
    }

    fn evaluate(self, values: &HashMap<VReg, Option<u64>>) -> Option<u64> {
        let get = |r| values[&r];
        match self {
            Self::Known(value) => Some(value),
            Self::Copy(src) => get(src),
            Self::Mask(src, imm) => Some(get(src).unwrap_or(u64::MAX).min(imm)),
            Self::Shift(src, imm) => get(src)?.checked_shr(u32::from(imm)),
            Self::And(lhs, rhs) => match (get(lhs), get(rhs)) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(bound), None) | (None, Some(bound)) => Some(bound),
                (None, None) => None,
            },
            Self::Boolean(lhs, rhs) => (get(lhs)? <= 1 && get(rhs)? <= 1).then_some(1),
            Self::Select(x, y) => Some(get(x)?.max(get(y)?)),
        }
    }
}

enum Visit {
    Read(VReg),
    Finish(VReg, Bound),
}

#[derive(Default)]
struct UpperBounds {
    values: HashMap<VReg, Option<u64>>,
    work: Vec<Visit>,
}

/// Postorder over the defining instructions. Each register is scheduled
/// once per pass. A back edge sees an unknown bound until its owner finishes.
fn unsigned_upper_bound<L: DefLookup>(
    reg: VReg,
    defs: &L,
    bounds: &mut UpperBounds,
) -> Option<u64> {
    use std::collections::hash_map::Entry;

    let UpperBounds { values, work } = bounds;
    if let Some(&value) = values.get(&reg) {
        return value;
    }
    work.push(Visit::Read(reg));
    while let Some(visit) = work.pop() {
        match visit {
            Visit::Read(dst) => {
                let Entry::Vacant(slot) = values.entry(dst) else {
                    continue;
                };
                let result = slot.insert(None);
                let Some(expr) = defs.def_inst(dst).and_then(Bound::expression) else {
                    continue;
                };
                match expr {
                    Bound::Known(value) => {
                        *result = Some(value);
                    }
                    Bound::Copy(x) | Bound::Mask(x, _) | Bound::Shift(x, _) => {
                        work.push(Visit::Finish(dst, expr));
                        work.push(Visit::Read(x));
                    }
                    Bound::And(x, y) | Bound::Boolean(x, y) | Bound::Select(x, y) => {
                        work.push(Visit::Finish(dst, expr));
                        work.push(Visit::Read(y));
                        work.push(Visit::Read(x));
                    }
                }
            }
            Visit::Finish(dst, expr) => {
                values.insert(dst, expr.evaluate(values));
            }
        }
    }
    values[&reg]
}

/// Replace selects whose result is independent of their predicate with a copy.
///
/// This is kept separate from emitter-side physical-register coalescing: doing
/// it on MIR lets DCE remove the compare, guard, and their complete producer
/// graphs before they create allocation pressure.
fn simplify_equal_value_selects(func: &mut MFunction) {
    for block in &mut func.blocks {
        for inst in &mut block.insts {
            let replacement = match inst {
                MInst::Select {
                    dst,
                    true_val,
                    false_val,
                    ..
                }
                | MInst::CmpSelect {
                    dst,
                    true_val,
                    false_val,
                    ..
                }
                | MInst::CmpImmSelect {
                    dst,
                    true_val,
                    false_val,
                    ..
                }
                | MInst::GuardedCmpSelect {
                    dst,
                    true_val,
                    false_val,
                    ..
                } if true_val == false_val => Some(MInst::Mov {
                    dst: *dst,
                    src: *true_val,
                }),
                _ => None,
            };
            if let Some(replacement) = replacement {
                *inst = replacement;
            }
        }
    }
}

/// Compute immediate dominators using the iterative algorithm.
/// Returns idom[i] = Some(j) where j immediately dominates i, or None for entry.
fn compute_dominators(n: usize, preds: &[Vec<usize>], succs: &[Vec<usize>]) -> Vec<Option<usize>> {
    // Cooper-Harvey-Kennedy immediate dominators. `intersect` requires reverse
    // postorder numbers; MFunction block storage order is not a CFG ordering.
    let mut visited = vec![false; n];
    let mut postorder = Vec::with_capacity(n);
    let mut stack = vec![(0usize, 0usize)];
    visited[0] = true;
    while let Some((node, next_successor)) = stack.last_mut() {
        if *next_successor < succs[*node].len() {
            let successor = succs[*node][*next_successor];
            *next_successor += 1;
            if !visited[successor] {
                visited[successor] = true;
                stack.push((successor, 0));
            }
        } else {
            postorder.push(*node);
            stack.pop();
        }
    }
    postorder.reverse();
    let rpo = postorder;
    let mut rpo_number = vec![usize::MAX; n];
    for (number, &block) in rpo.iter().enumerate() {
        rpo_number[block] = number;
    }

    let mut idom: Vec<Option<usize>> = vec![None; n];
    idom[0] = Some(0); // Entry dominates itself (sentinel)

    let mut changed = true;
    while changed {
        changed = false;
        for &b in rpo.iter().skip(1) {
            // Find first processed predecessor
            let mut new_idom: Option<usize> = None;
            for &p in &preds[b] {
                if idom[p].is_some() {
                    new_idom = Some(match new_idom {
                        None => p,
                        Some(cur) => intersect_dom(cur, p, &idom, &rpo_number),
                    });
                }
            }
            if new_idom != idom[b] {
                idom[b] = new_idom;
                changed = true;
            }
        }
    }

    // Fix entry: idom[0] = None (no dominator)
    idom[0] = None;
    idom
}

fn intersect_dom(
    mut a: usize,
    mut b: usize,
    idom: &[Option<usize>],
    rpo_number: &[usize],
) -> usize {
    while a != b {
        while rpo_number[a] > rpo_number[b] {
            a = idom[a].unwrap_or(0);
        }
        while rpo_number[b] > rpo_number[a] {
            b = idom[b].unwrap_or(0);
        }
    }
    a
}

/// Select flag-consuming branch forms before allocation.
///
/// A compare or direct load whose only use is a branch has no independently
/// observable SSA result. Keeping that result
/// until emission invents a live range and can make the allocator spill around
/// a value which the machine code never materializes.
///
/// Direct-memory predicates are selected by a separate late pass after
/// StateSSA forwarding. Register comparisons are selected exactly once at the
/// register-allocation boundary, before pressure scheduling.
/// An immediate comparison can move past intervening instructions: carrying
/// its one SSA input instead of its boolean result does not add register
/// pressure. Two-register comparisons and memory reads remain adjacent to
/// avoid extending two input live ranges or moving a read across a write.
pub(crate) fn fold_register_branch_predicates(func: &mut MFunction) -> usize {
    fold_branch_predicates(func, BranchPredicateClass::Register)
}

pub(crate) fn fold_memory_branch_predicates(func: &mut MFunction) -> usize {
    fold_branch_predicates(func, BranchPredicateClass::Memory)
}

#[derive(Clone, Copy)]
enum BranchPredicateClass {
    Register,
    Memory,
}

fn fold_branch_predicates(func: &mut MFunction, class: BranchPredicateClass) -> usize {
    // Only distinguish unused, single-use, and shared values.
    let mut use_counts = vec![0u8; func.vregs.count() as usize];
    for block in &func.blocks {
        for phi in &block.phis {
            for &(_, source) in &phi.sources {
                let count = &mut use_counts[source.0 as usize];
                *count = count.saturating_add(1);
            }
        }
        for instruction in &block.insts {
            for source in instruction.uses() {
                let count = &mut use_counts[source.0 as usize];
                *count = count.saturating_add(1);
            }
        }
    }

    let mut consts: HashMap<VReg, u64> = HashMap::default();
    if matches!(class, BranchPredicateClass::Register) {
        for block in &func.blocks {
            for inst in &block.insts {
                if let MInst::LoadImm { dst, value } = *inst {
                    consts.insert(dst, value);
                }
            }
        }
    }

    let mut folded = 0usize;
    for block in &mut func.blocks {
        if block.insts.len() < 2 {
            continue;
        }
        let adjacent = block.insts.len() - 2;
        // A zero test of a direct load whose only use is the branch: the
        // register-class fold of an earlier stage leaves `load; test; jcc`,
        // which the machine compares in memory.
        if let BranchPredicateClass::Memory = class
            && let MInst::BranchPred {
                predicate:
                    BranchPredicate::CompareImm {
                        lhs,
                        imm: 0,
                        kind: kind @ (CmpKind::Eq | CmpKind::Ne),
                    },
                true_bb,
                false_bb,
            } = block.insts[block.insts.len() - 1].clone()
            && use_counts[lhs.0 as usize] == 1
            && let MInst::Load {
                dst,
                base,
                offset,
                size,
            } = block.insts[adjacent].clone()
            && dst == lhs
        {
            let (true_bb, false_bb) = if kind == CmpKind::Ne {
                (true_bb, false_bb)
            } else {
                (false_bb, true_bb)
            };
            block.insts.pop();
            block.insts.remove(adjacent);
            block.insts.push(MInst::BranchPred {
                predicate: BranchPredicate::MemoryNonZero { base, offset, size },
                true_bb,
                false_bb,
            });
            folded += 1;
            continue;
        }

        let mut block_folded = false;
        if let MInst::Branch {
            cond,
            true_bb,
            false_bb,
        } = block.insts[block.insts.len() - 1].clone()
            && use_counts[cond.0 as usize] == 1
        {
            let definition = if matches!(class, BranchPredicateClass::Register) {
                block.insts[..=adjacent]
                    .iter()
                    .rposition(|inst| inst.def() == Some(cond))
            } else {
                Some(adjacent)
            };
            if let Some(definition) = definition {
                let predicate = match block.insts[definition].clone() {
                    MInst::Cmp {
                        dst,
                        lhs,
                        rhs,
                        kind,
                    } if matches!(class, BranchPredicateClass::Register)
                        && definition == adjacent
                        && dst == cond =>
                    {
                        Some(BranchPredicate::Compare { lhs, rhs, kind })
                    }
                    MInst::CmpImm {
                        dst,
                        lhs,
                        imm,
                        kind,
                    } if matches!(class, BranchPredicateClass::Register) && dst == cond => {
                        Some(BranchPredicate::CompareImm { lhs, imm, kind })
                    }
                    MInst::Load {
                        dst,
                        base,
                        offset,
                        size,
                    } if matches!(class, BranchPredicateClass::Memory) && dst == cond => {
                        Some(BranchPredicate::MemoryNonZero { base, offset, size })
                    }
                    _ => None,
                };
                if let Some(predicate) = predicate {
                    block.insts.pop();
                    block.insts.remove(definition);
                    block.insts.push(MInst::BranchPred {
                        predicate,
                        true_bb,
                        false_bb,
                    });
                    block_folded = true;
                }
            }
        }

        // In the register pass, also fold single-use masked/bit-extracted
        // branch conditions (`AndImm`, `AndImm32`, `And` with power-of-two
        // constant, and `ShrImm + AndImm32(1)`) directly into `BitTest`
        // (`bt r64, imm8` / `test r8, imm8`) or `TestImm` (`test r32, imm32`)
        // so the source register is tested in place without copying or
        // materializing 64-bit bit masks.
        if matches!(class, BranchPredicateClass::Register) && block.insts.len() >= 2 {
            let zero_test = match block.insts[block.insts.len() - 1].clone() {
                MInst::Branch {
                    cond,
                    true_bb,
                    false_bb,
                } => Some((cond, true, true_bb, false_bb)),
                MInst::BranchPred {
                    predicate:
                        BranchPredicate::CompareImm {
                            lhs,
                            imm: 0,
                            kind: kind @ (CmpKind::Eq | CmpKind::Ne),
                        },
                    true_bb,
                    false_bb,
                } => Some((lhs, kind == CmpKind::Ne, true_bb, false_bb)),
                _ => None,
            };
            if let Some((tested, non_zero, true_bb, false_bb)) = zero_test
                && use_counts[tested.0 as usize] == 1
                && let Some(def_idx) = block.insts[..block.insts.len() - 1]
                    .iter()
                    .rposition(|inst| inst.def() == Some(tested))
            {
                let mut extra_remove: Option<usize> = None;
                let pred = match block.insts[def_idx].clone() {
                    MInst::AndImm { src, imm, .. } if imm.is_power_of_two() => {
                        Some(BranchPredicate::BitTest {
                            lhs: src,
                            bit: imm.trailing_zeros() as u8,
                            non_zero,
                        })
                    }
                    MInst::AndImm { src, imm, .. } if imm > 0 && imm <= u64::from(u32::MAX) => {
                        Some(BranchPredicate::TestImm {
                            lhs: src,
                            imm: imm as u32,
                            non_zero,
                        })
                    }
                    MInst::AndImm32 { src, imm: 1, .. } => {
                        if use_counts[src.0 as usize] == 1
                            && let Some(prev_idx) = block.insts[..def_idx]
                                .iter()
                                .rposition(|inst| inst.def() == Some(src))
                        {
                            match block.insts[prev_idx] {
                                MInst::ShrImm {
                                    src: base,
                                    imm: shift,
                                    ..
                                } if shift < 64 => {
                                    extra_remove = Some(prev_idx);
                                    Some(BranchPredicate::BitTest {
                                        lhs: base,
                                        bit: shift,
                                        non_zero,
                                    })
                                }
                                MInst::BitNot { src: base, .. }
                                | MInst::XorImm32 {
                                    src: base, imm: 1, ..
                                }
                                | MInst::XorImm {
                                    src: base, imm: 1, ..
                                } => {
                                    extra_remove = Some(prev_idx);
                                    Some(BranchPredicate::BitTest {
                                        lhs: base,
                                        bit: 0,
                                        non_zero: !non_zero,
                                    })
                                }
                                _ => Some(BranchPredicate::BitTest {
                                    lhs: src,
                                    bit: 0,
                                    non_zero,
                                }),
                            }
                        } else {
                            Some(BranchPredicate::BitTest {
                                lhs: src,
                                bit: 0,
                                non_zero,
                            })
                        }
                    }
                    MInst::AndImm32 { src, imm, .. } if imm.is_power_of_two() => {
                        Some(BranchPredicate::BitTest {
                            lhs: src,
                            bit: imm.trailing_zeros() as u8,
                            non_zero,
                        })
                    }
                    MInst::AndImm32 { src, imm, .. } if imm > 0 => Some(BranchPredicate::TestImm {
                        lhs: src,
                        imm,
                        non_zero,
                    }),
                    MInst::And { lhs, rhs, .. } => {
                        let pick = [(lhs, rhs), (rhs, lhs)].into_iter().find_map(|(val, c)| {
                            let mask = consts.get(&c).copied()?;
                            mask.is_power_of_two().then_some((val, c, mask))
                        });
                        if let Some((val, c_reg, mask)) = pick {
                            if use_counts[c_reg.0 as usize] == 1 {
                                extra_remove = block.insts[..def_idx]
                                    .iter()
                                    .rposition(|inst| inst.def() == Some(c_reg));
                            }
                            Some(BranchPredicate::BitTest {
                                lhs: val,
                                bit: mask.trailing_zeros() as u8,
                                non_zero,
                            })
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if let Some(predicate) = pred {
                    block.insts.pop();
                    block.insts.remove(def_idx);
                    if let Some(extra_idx) = extra_remove {
                        debug_assert!(extra_idx < def_idx);
                        block.insts.remove(extra_idx);
                    }
                    block.insts.push(MInst::BranchPred {
                        predicate,
                        true_bb,
                        false_bb,
                    });
                    block_folded = true;
                }
            }
        }

        if block_folded {
            folded += 1;
        }
    }
    folded
}

enum Simplification {
    Mov(VReg, VReg),
    Mov32(VReg, VReg),
    Const(VReg, u64),
    Shl(VReg, VReg, u8),
    OrImm(VReg, VReg, u64),
    AndImm(VReg, VReg, u64),
    AndImm32(VReg, VReg, u32),
}

fn const32(consts: &HashMap<VReg, u64>, value: VReg) -> Option<u32> {
    consts.get(&value).map(|&value| value as u32)
}

fn try_simplify_mul(
    dst: VReg,
    lhs: VReg,
    rhs: VReg,
    consts: &HashMap<VReg, u64>,
) -> Option<Simplification> {
    // Check each operand for constant
    for &(val_vreg, const_vreg) in &[(lhs, rhs), (rhs, lhs)] {
        if let Some(&c) = consts.get(&const_vreg) {
            if c == 0 {
                return Some(Simplification::Const(dst, 0));
            }
            if c == 1 {
                return Some(Simplification::Mov(dst, val_vreg));
            }
            // Power of 2: mul → shl
            if c.is_power_of_two() {
                let shift = c.trailing_zeros() as u8;
                return Some(Simplification::Shl(dst, val_vreg, shift));
            }
        }
    }
    None
}

// ────────────────────────────────────────────────────────────────
// CFG simplification
// ────────────────────────────────────────────────────────────────

/// Simplify the control flow graph:
/// - Thread jumps through empty blocks (jmp-only blocks)
/// - Fold branch targets through jump chains
fn simplify_cfg(func: &mut MFunction) {
    let entry = func.blocks.first().map(|block| block.id);
    let phi_predecessors = func
        .blocks
        .iter()
        .flat_map(|block| &block.phis)
        .flat_map(|phi| phi.sources.iter().map(|(pred, _)| *pred))
        .collect::<HashSet<_>>();

    // Build jump-through map: if a block contains only `jmp target`,
    // redirect all references to this block directly to `target`.
    let mut redirect: HashMap<BlockId, BlockId> = HashMap::default();
    for block in &func.blocks {
        if Some(block.id) != entry
            && !phi_predecessors.contains(&block.id)
            && block.phis.is_empty()
            && block.insts.len() == 1
        {
            if let MInst::Jump { target } = &block.insts[0] {
                redirect.insert(block.id, *target);
            }
        }
    }

    if !redirect.is_empty() {
        // Transitively resolve redirects
        let mut resolved: HashMap<BlockId, BlockId> = HashMap::default();
        for &src in redirect.keys() {
            let mut target = src;
            let mut seen = HashSet::default();
            while let Some(&next) = redirect.get(&target) {
                if !seen.insert(next) {
                    break;
                } // cycle
                target = next;
            }
            if target != src {
                resolved.insert(src, target);
            }
        }

        // Rewrite all jump/branch targets
        for block in &mut func.blocks {
            for inst in &mut block.insts {
                inst.rewrite_successors(|target| resolved.get(&target).copied().unwrap_or(target));
            }
        }

        // Remove empty blocks that are now unreachable (keep entry block)
        func.blocks
            .retain(|block| Some(block.id) == entry || !resolved.contains_key(&block.id));
    }

    // Target threading can turn both arms, or every jump-table entry, into the
    // same edge.  Canonicalize those terminators immediately: retaining the
    // dead predicate/index graph until allocation creates pressure for values
    // which the emitted control flow cannot observe.
    for block in &mut func.blocks {
        let Some(terminator) = block.insts.last_mut() else {
            continue;
        };
        let target = match terminator {
            MInst::Branch {
                true_bb, false_bb, ..
            }
            | MInst::BranchPred {
                true_bb, false_bb, ..
            } if true_bb == false_bb => Some(*true_bb),
            MInst::JumpTable { targets, .. } => targets
                .first()
                .copied()
                .filter(|target| targets.iter().all(|candidate| candidate == target)),
            _ => None,
        };
        if let Some(target) = target {
            *terminator = MInst::Jump { target };
        }
    }
}

// ────────────────────────────────────────────────────────────────
// Load sinking (instruction reordering for shorter live ranges)
// ────────────────────────────────────────────────────────────────

/// Move operand-free materializations closer to their first use within
/// each basic block. This shortens live ranges, reducing register pressure
/// and improving the quality of the single-pass register allocator.
///
/// Only moves instructions that have no side effects and whose operands
/// don't depend on intervening instructions.
fn sink_loads(func: &mut MFunction) {
    const WINDOW: usize = 4;
    let materialization = |inst: &MInst| match inst {
        MInst::LoadImm { dst, .. } | MInst::LoadConstantTableAddr { dst, .. } => Some(*dst),
        _ => None,
    };
    let mut users = Vec::new();
    let mut previous = Vec::new();
    // Block-relative lookups only see positions recorded in this block.
    let mut base = 1;
    for block in &mut func.blocks {
        let len = block.insts.len();
        let Some(first) = block.insts[..len.saturating_sub(WINDOW + 1)]
            .iter()
            .position(|i| materialization(i).is_some())
        else {
            continue;
        };
        let insts = &mut block.insts[first..];
        let n = insts.len();
        users.resize(func.vregs.count() as usize, 0);
        previous.resize(n + 1, 0);
        let mut near = [n; WINDOW];
        let mut front = n;
        let mut changed = false;
        // Only operand-free instructions move. Their first user stays
        // fixed, so splice into the already ordered suffix in O(1).
        for i in (0..n).rev() {
            if let Some(dst) = materialization(&insts[i]) {
                let pos = users[dst.0 as usize];
                if pos >= base && !near.contains(&(pos - base)) {
                    let target = pos - base;
                    previous[i] = previous[target];
                    previous[target] = i;
                    changed = true;
                    // Insertion strictly beyond the window cannot affect
                    // the next four instructions seen by an earlier load.
                    continue;
                }
            } else {
                for source in insts[i].uses() {
                    users[source.0 as usize] = base + i;
                }
            }
            previous[front] = i;
            front = i;
            near.rotate_right(1);
            near[0] = i;
        }
        base += n;
        if !changed {
            continue;
        }
        // Turn predecessor links into a source-to-destination permutation
        // and apply it in place, without repeatedly shifting instructions.
        let mut node = previous[n];
        for dst in (0..n).rev() {
            node = std::mem::replace(&mut previous[node], dst);
        }
        for i in 0..n {
            while previous[i] != i {
                let dst = previous[i];
                insts.swap(i, dst);
                previous.swap(i, dst);
            }
        }
    }
}

fn byte_range(offset: i32, byte_len: usize) -> Option<(i64, i64)> {
    let start = i64::from(offset);
    let byte_len = i64::try_from(byte_len).ok()?;
    Some((start, start.checked_add(byte_len)?))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct MemorySlot {
    base: BaseReg,
    offset: i32,
    size: OpSize,
}

fn resolve_alias(mut reg: VReg, aliases: &HashMap<VReg, VReg>) -> VReg {
    while let Some(&next) = aliases.get(&reg) {
        if next == reg {
            break;
        }
        reg = next;
    }
    reg
}

/// Blocks can appear before their dominators in layout order. Only after
/// collecting all copies can each use be redirected to a surviving definition.
fn collapse_copy_chains(aliases: &mut [Option<VReg>]) {
    let mut path = Vec::new();
    for i in 0..aliases.len() {
        let Some(src) = aliases[i] else { continue };
        if aliases[src.0 as usize].is_none() {
            continue;
        }

        // Each indirect edge becomes direct on the first traversal. Taking
        // visited edges also bounds the walk on malformed cyclic input.
        let mut root = VReg(i as u32);
        while let Some(next) = aliases[root.0 as usize].take() {
            path.push(root);
            root = next;
        }
        for reg in path.drain(..) {
            if reg != root {
                aliases[reg.0 as usize] = Some(root);
            }
        }
    }
}

/// Copy propagation: replace every full-word copy, and every `Mov32` whose
/// source is already structurally proven zero-extended to 32 bits, with its
/// source throughout the function. A `Mov32` from an arbitrary 64-bit source
/// remains a real truncating definition.
fn copy_propagate(func: &mut MFunction) {
    // Registers are dense. Most blocks do not need a proof for Mov32,
    // so index their definitions only on the first such instruction.
    let count = func.vregs.count() as usize;
    let mut aliases: Vec<Option<VReg>> = Vec::new();
    let mut definitions = None;
    let index = || {
        let mut defs = vec![None; count];
        for inst in func.blocks.iter().flat_map(|block| &block.insts) {
            if let Some(dst) = inst.def() {
                defs[dst.0 as usize] = Some(inst);
            }
        }
        defs
    };
    let mut upper_bounds = UpperBounds::default();

    for block in &func.blocks {
        for inst in &block.insts {
            let copy = match inst {
                MInst::Mov { dst, src } => Some((*dst, *src)),
                MInst::Mov32 { dst, src }
                    if unsigned_upper_bound(
                        *src,
                        definitions.get_or_insert_with(index),
                        &mut upper_bounds,
                    )
                    .is_some_and(|bound| bound <= u32::MAX as u64) =>
                {
                    Some((*dst, *src))
                }
                _ => None,
            };
            if let Some((dst, src)) = copy
                && dst != src
            {
                if aliases.is_empty() {
                    aliases.resize(count, None);
                }
                aliases[dst.0 as usize] = Some(src);
            }
        }
    }

    if aliases.is_empty() {
        return;
    }
    collapse_copy_chains(&mut aliases);

    // Rewrite surviving uses and drop the copies in one traversal.
    let lookup = |v: VReg| aliases[v.0 as usize];
    for block in &mut func.blocks {
        block.insts.retain_mut(|inst| {
            if let MInst::Mov { dst, src } | MInst::Mov32 { dst, src } = inst
                && (lookup(*dst).is_some() || dst == src)
            {
                return false;
            }
            rewrite_uses_with(inst, lookup);
            true
        });
        for phi in &mut block.phis {
            for (_, src) in &mut phi.sources {
                if let Some(a) = lookup(*src) {
                    *src = a;
                }
            }
        }
    }
}

/// Remove scalar definitions that cannot affect an observable instruction.
fn dead_code_eliminate(func: &mut MFunction) {
    dead_code::eliminate(func, true);
}

/// Post-allocation DCE must preserve the phi rows used to construct the
/// already-verified parallel-copy plan.
fn dead_code_eliminate_preserving_phis(func: &mut MFunction) {
    dead_code::eliminate(func, false);
}

/// Rewrite all use operands in an instruction according to the alias map.
fn rewrite_uses(inst: &mut MInst, aliases: &HashMap<VReg, VReg>) {
    rewrite_uses_with(inst, |v| aliases.get(&v).copied());
}

fn rewrite_uses_with(inst: &mut MInst, lookup: impl Fn(VReg) -> Option<VReg>) {
    for u in inst.uses() {
        if let Some(target) = lookup(u) {
            inst.rewrite_use(u, target);
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "../../../../../conformance/optimizer/x86.rs"]
mod formal;
