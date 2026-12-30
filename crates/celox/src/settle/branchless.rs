//! Branchless if-conversion of small partitioned-settle flag marks.
//!
//! Partitioned settles (`eval_comb`) and external state writers (`apply_ff`,
//! `eval_apply_ff`, and compiled processes) mark reader partition flags and
//! the scheduler's dirty byte whenever a watched value changes. On large
//! designs, emitting a conditional branch per change check creates tens of
//! thousands of tiny publish blocks and unpredictable ~50/50 branches that
//! collapse IPC and bloat JIT code.
//!
//! After stale-mark pruning, clock-cone extraction, and coactive-settle
//! analysis have finished, this pass converts small single-predecessor
//! constant flag-mark diamonds (`if (changed) { flags[...] = 1; }`) into
//! straight-line bitwise OR read-modify-writes (`flags[...] |= mask`), which
//! native backends fold into single `or [mem], reg` (`MInst::OrStore`)
//! instructions. It also coalesces adjacent single-byte flag writes into
//! 2/4/8-byte runs, accumulates repeated `scheduler_dirty` ORs within a
//! straight-line block, and collapses redundant `skip_unchanged` guards whose
//! body has been completely if-converted.

use crate::ir::{
    ExecutionUnit, LaidOutProgram, RegionedAbsoluteAddr, RegisterId, RegisterType, SIRInstruction,
    SIROffset, STABLE_REGION,
};
use celox_sir::{BinaryOp, BlockId, SIRTerminator, SIRValue};

/// Maximum number of flag OR-stores to emit branchlessly for a settle or
/// inner wide-run diamond (`dirty_bits == 0`) before keeping the branch.
const MAX_BRANCHLESS_PIECES: usize = 6;

/// Maximum number of flag + `scheduler_dirty` OR-stores to emit branchlessly
/// for an outer FF or process diamond (`dirty_bits != 0`). External register
/// commits are idle ~85–95% of cycles, so only single-piece flag + dirty
/// diamonds pay off unconditionally; wider fanouts keep their well-predicted
/// branch while still coalescing adjacent flag stores.
const MAX_DIRTY_BRANCHLESS_PIECES: usize = 2;

/// If-convert small constant flag-mark diamonds across every sequential unit
/// of `program` (settle, FF events, processes, and scheduler callees).
///
/// Parallel lane units (`sir.parallel`) are intentionally left untouched so
/// concurrent lanes never perform non-atomic read-modify-writes on shared
/// flag bytes.
pub(crate) fn if_convert_flag_marks(program: &mut LaidOutProgram) {
    let Some(schema) = program.runtime.runtime_schema.settle_partitions.as_ref() else {
        return;
    };
    let flags = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, schema.flags);
    let scheduler_dirty = program
        .runtime
        .runtime_schema
        .scheduler
        .as_ref()
        .map(|scheduler| {
            RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, scheduler.slots.dirty)
        });

    let mut stats = Stats::default();
    for unit in &mut program.sir.updates.observe {
        stats.add(&if_convert_unit(
            unit,
            flags,
            scheduler_dirty,
            MAX_BRANCHLESS_PIECES,
            MAX_DIRTY_BRANCHLESS_PIECES,
        ));
    }
    for unit in program
        .sir
        .updates
        .events
        .values_mut()
        .flat_map(|event| event.units_mut())
    {
        stats.add(&if_convert_unit(
            unit,
            flags,
            scheduler_dirty,
            MAX_BRANCHLESS_PIECES,
            MAX_DIRTY_BRANCHLESS_PIECES,
        ));
    }
    for unit in &mut program.sir.processes {
        stats.add(&if_convert_unit(
            unit,
            flags,
            scheduler_dirty,
            MAX_BRANCHLESS_PIECES,
            MAX_DIRTY_BRANCHLESS_PIECES,
        ));
    }
    for unit in &mut program.scheduler_callees {
        stats.add(&if_convert_unit(
            unit,
            flags,
            scheduler_dirty,
            MAX_BRANCHLESS_PIECES,
            MAX_DIRTY_BRANCHLESS_PIECES,
        ));
    }
    if stats.diamonds > 0 || stats.outer_guards > 0 {
        tracing::debug!(
            "[settle-branchless] diamonds={} outer_guards={} blocks_removed={}",
            stats.diamonds,
            stats.outer_guards,
            stats.blocks_removed,
        );
    }
}

#[derive(Default)]
struct Stats {
    diamonds: usize,
    outer_guards: usize,
    blocks_removed: usize,
}

impl Stats {
    fn add(&mut self, other: &Self) {
        self.diamonds += other.diamonds;
        self.outer_guards += other.outer_guards;
        self.blocks_removed += other.blocks_removed;
    }
}

struct MarkPayload {
    /// Sorted, deduplicated flag byte indices to OR with `0x01` when `cond == 1`.
    flag_bytes: Vec<usize>,
    /// Number of flag `Store` instructions originally in the mark block.
    flag_store_count: usize,
    /// Bitmask to OR into `scheduler_dirty` when `cond == 1` (`0`, `1`, `2`, or `3`).
    dirty_bits: u8,
}

fn bit_type(width: usize) -> RegisterType {
    RegisterType::Bit {
        width,
        signed: false,
    }
}

fn alloc_reg(
    unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    next_reg: &mut usize,
    width: usize,
) -> RegisterId {
    let reg = RegisterId(*next_reg);
    *next_reg += 1;
    unit.register_map.insert(reg, bit_type(width));
    reg
}

fn is_one_bit_two_state(unit: &ExecutionUnit<RegionedAbsoluteAddr>, reg: RegisterId) -> bool {
    matches!(
        unit.register_map.get(&reg),
        Some(RegisterType::Bit { width: 1, .. })
    )
}

fn imm_u64(val: &SIRValue) -> Option<u64> {
    if val.mask != num_bigint::BigUint::ZERO {
        return None;
    }
    let digits = val.payload.to_u64_digits();
    match digits.as_slice() {
        [] => Some(0),
        [v] => Some(*v),
        _ => None,
    }
}

fn collect_consts(unit: &ExecutionUnit<RegionedAbsoluteAddr>) -> crate::HashMap<RegisterId, u64> {
    let mut consts = crate::HashMap::default();
    for block in unit.blocks.values() {
        for inst in &block.instructions {
            if let SIRInstruction::Imm(r, val) = inst
                && let Some(v) = imm_u64(val)
            {
                consts.insert(*r, v);
            }
        }
    }
    consts
}

fn compute_pred_counts(
    unit: &ExecutionUnit<RegionedAbsoluteAddr>,
) -> crate::HashMap<BlockId, usize> {
    let mut counts: crate::HashMap<BlockId, usize> = crate::HashMap::default();
    for block in unit.blocks.values() {
        match &block.terminator {
            SIRTerminator::Jump(t, _) => *counts.entry(*t).or_default() += 1,
            SIRTerminator::Branch {
                true_block,
                false_block,
                ..
            } => {
                *counts.entry(true_block.0).or_default() += 1;
                *counts.entry(false_block.0).or_default() += 1;
            }
            SIRTerminator::Switch { cases, default, .. } => {
                for case in cases {
                    *counts.entry(case.target).or_default() += 1;
                }
                *counts.entry(*default).or_default() += 1;
            }
            SIRTerminator::Return | SIRTerminator::Error(_) => {}
        }
    }
    counts
}

/// Analyze a single-predecessor `then` block `T` to see if it ONLY performs
/// constant flag / `scheduler_dirty` marks and jumps to `expected_join`.
fn analyze_mark_block(
    unit: &ExecutionUnit<RegionedAbsoluteAddr>,
    block_id: BlockId,
    expected_join: BlockId,
    flags: RegionedAbsoluteAddr,
    scheduler_dirty: Option<RegionedAbsoluteAddr>,
    consts: &crate::HashMap<RegisterId, u64>,
) -> Option<MarkPayload> {
    let block = unit.blocks.get(&block_id)?;
    if !block.params.is_empty() {
        return None;
    }
    match &block.terminator {
        SIRTerminator::Jump(target, args) if *target == expected_join && args.is_empty() => {}
        _ => return None,
    }

    let mut dirty_loads = crate::HashSet::default();
    let mut dirty_ors: crate::HashMap<RegisterId, u8> = crate::HashMap::default();
    let mut flag_bytes = Vec::new();
    let mut flag_store_count = 0usize;
    let mut dirty_bits = 0u8;

    for inst in &block.instructions {
        match inst {
            SIRInstruction::Imm(..) => {
                // Already recorded in `consts`; harmless if unused after conversion.
            }
            SIRInstruction::Load(dst, addr, SIROffset::Static(0), 8)
                if scheduler_dirty == Some(*addr) =>
            {
                dirty_loads.insert(*dst);
            }
            SIRInstruction::Binary(dst, lhs, BinaryOp::Or, rhs) => {
                let bits = if dirty_loads.contains(lhs) {
                    consts.get(rhs).copied()
                } else if dirty_loads.contains(rhs) {
                    consts.get(lhs).copied()
                } else {
                    None
                };
                let bits = bits.filter(|&v| v == 1 || v == 2 || v == 3)? as u8;
                dirty_ors.insert(*dst, bits);
            }
            SIRInstruction::Store(addr, SIROffset::Static(bit_off), width, src, triggers, caps)
                if triggers.is_empty() && caps.is_empty() =>
            {
                if *addr == flags {
                    if !bit_off.is_multiple_of(8) || !matches!(*width, 8 | 16 | 32 | 64) {
                        return None;
                    }
                    flag_store_count += 1;
                    let val = *consts.get(src)?;
                    let num_bytes = *width / 8;
                    let base_byte = *bit_off / 8;
                    for b in 0..num_bytes {
                        let byte_val = ((val >> (b * 8)) & 0xff) as u8;
                        // A zero byte clears a flag rather than preserving it,
                        // so only all-ones mark stores can be if-converted to ORs.
                        if byte_val != 1 {
                            return None;
                        }
                        flag_bytes.push(base_byte + b);
                    }
                } else if scheduler_dirty == Some(*addr) && *bit_off == 0 && *width == 8 {
                    if let Some(&bits) = dirty_ors.get(src) {
                        dirty_bits |= bits;
                    } else if let Some(&c) = consts.get(src)
                        && (c == 1 || c == 2 || c == 3)
                    {
                        dirty_bits |= c as u8;
                    } else {
                        return None;
                    }
                } else {
                    return None;
                }
            }
            _ => return None,
        }
    }

    flag_bytes.sort_unstable();
    flag_bytes.dedup();
    Some(MarkPayload {
        flag_bytes,
        flag_store_count,
        dirty_bits,
    })
}

/// Pack sorted, deduplicated flag byte offsets into minimal 1/2/4/8-byte runs.
fn pack_flag_pieces(bytes: &[usize]) -> Vec<(usize, usize)> {
    let mut pieces = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let first = bytes[index];
        let mut run = 1;
        while index + run < bytes.len() && bytes[index + run] == first + run {
            run += 1;
        }
        index += run;
        let mut at = first;
        let mut left = run;
        while left > 0 {
            let piece = [8, 4, 2, 1]
                .into_iter()
                .find(|&p| p <= left)
                .expect("left > 0");
            pieces.push((at, piece));
            at += piece;
            left -= piece;
        }
    }
    pieces
}

fn inst_may_touch_dirty(
    inst: &SIRInstruction<RegionedAbsoluteAddr>,
    dirty: RegionedAbsoluteAddr,
) -> bool {
    match inst {
        SIRInstruction::Call { .. }
        | SIRInstruction::ExternCall { .. }
        | SIRInstruction::RuntimeEvent { .. }
        | SIRInstruction::CombCaptureEnableIfChanged { .. } => true,
        _ => {
            inst.state_reads().overlaps(&dirty, 0, 8) || inst.state_writes().overlaps(&dirty, 0, 8)
        }
    }
}

fn emit_dirty_flush(
    unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    next_reg: &mut usize,
    out: &mut Vec<SIRInstruction<RegionedAbsoluteAddr>>,
    dirty: RegionedAbsoluteAddr,
    mask: RegisterId,
) {
    let cur = alloc_reg(unit, next_reg, 8);
    out.push(SIRInstruction::Load(cur, dirty, SIROffset::Static(0), 8));
    let next = alloc_reg(unit, next_reg, 8);
    out.push(SIRInstruction::Binary(next, cur, BinaryOp::Or, mask));
    out.push(SIRInstruction::Store(
        dirty,
        SIROffset::Static(0),
        8,
        next,
        Vec::new(),
        Vec::new(),
    ));
}

fn emit_cond_byte_mask(
    unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    next_reg: &mut usize,
    out: &mut Vec<SIRInstruction<RegionedAbsoluteAddr>>,
    cond: RegisterId,
    changed8_cache: &mut Option<RegisterId>,
    bits: u8,
) -> RegisterId {
    match bits {
        1 => *changed8_cache.get_or_insert_with(|| {
            let zero7 = alloc_reg(unit, next_reg, 7);
            out.push(SIRInstruction::Imm(zero7, SIRValue::new(0u64)));
            let c8 = alloc_reg(unit, next_reg, 8);
            out.push(SIRInstruction::Concat(c8, vec![zero7, cond]));
            c8
        }),
        2 => {
            let zero6 = alloc_reg(unit, next_reg, 6);
            out.push(SIRInstruction::Imm(zero6, SIRValue::new(0u64)));
            let zero1 = alloc_reg(unit, next_reg, 1);
            out.push(SIRInstruction::Imm(zero1, SIRValue::new(0u64)));
            let c8 = alloc_reg(unit, next_reg, 8);
            out.push(SIRInstruction::Concat(c8, vec![zero6, cond, zero1]));
            c8
        }
        _ => {
            let imm = alloc_reg(unit, next_reg, 8);
            out.push(SIRInstruction::Imm(imm, SIRValue::new(u64::from(bits))));
            let zero = alloc_reg(unit, next_reg, 8);
            out.push(SIRInstruction::Imm(zero, SIRValue::new(0u64)));
            let mask = alloc_reg(unit, next_reg, 8);
            out.push(SIRInstruction::Mux(mask, cond, imm, zero));
            mask
        }
    }
}

fn if_convert_unit(
    unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    flags: RegionedAbsoluteAddr,
    scheduler_dirty: Option<RegionedAbsoluteAddr>,
    max_clean_pieces: usize,
    max_dirty_pieces: usize,
) -> Stats {
    let mut stats = Stats::default();
    if unit.blocks.len() < 3 {
        return stats;
    }

    let consts = collect_consts(unit);
    let mut pred_counts = compute_pred_counts(unit);
    let mut next_reg = unit.register_map.keys().map(|r| r.0 + 1).max().unwrap_or(0);

    // Deterministic visit order so identical units (e.g. `events` vs
    // `scheduler_callees`) get identical register numbering and structure.
    let mut block_ids: Vec<BlockId> = unit.blocks.keys().copied().collect();
    block_ids.sort_unstable_by_key(|b| b.0);

    // Pass 1: Convert simple `Branch(cond, mark, join)` diamonds into
    // straight-line `OrStore`s and merge single-predecessor `join` chains.
    for pred_id in block_ids {
        if !unit.blocks.contains_key(&pred_id) {
            continue;
        }
        let mut pending_dirty: Option<RegisterId> = None;

        while let Some((cond, mark_id, join_id)) =
            unit.blocks
                .get(&pred_id)
                .and_then(|block| match &block.terminator {
                    SIRTerminator::Branch {
                        cond,
                        true_block: (t, t_args),
                        false_block: (f, f_args),
                    } if t_args.is_empty() && f_args.is_empty() => Some((*cond, *t, *f)),
                    _ => None,
                })
        {
            if mark_id == pred_id
                || mark_id == join_id
                || mark_id == unit.entry_block_id
                || pred_counts.get(&mark_id).copied().unwrap_or(0) != 1
                || !is_one_bit_two_state(unit, cond)
            {
                break;
            }
            let Some(payload) =
                analyze_mark_block(unit, mark_id, join_id, flags, scheduler_dirty, &consts)
            else {
                break;
            };
            let pieces = pack_flag_pieces(&payload.flag_bytes);
            let op_count = pieces.len() + usize::from(payload.dirty_bits != 0);
            let limit = if payload.dirty_bits != 0 {
                max_dirty_pieces
            } else {
                max_clean_pieces
            };
            if op_count > limit {
                // Keep the conditional branch for wide fanout, but coalesce
                // adjacent single-byte flag stores into 2/4/8-byte runs to
                // cut code size and I-cache footprint.
                if pieces.len() < payload.flag_store_count {
                    let mut packed = Vec::with_capacity(pieces.len() + 6);
                    if payload.dirty_bits != 0
                        && let Some(dirty) = scheduler_dirty
                    {
                        match payload.dirty_bits {
                            1 => {
                                let one = alloc_reg(unit, &mut next_reg, 8);
                                packed.push(SIRInstruction::Imm(one, SIRValue::new(1u64)));
                                packed.push(SIRInstruction::Store(
                                    dirty,
                                    SIROffset::Static(0),
                                    8,
                                    one,
                                    Vec::new(),
                                    Vec::new(),
                                ));
                            }
                            2 => {
                                let two = alloc_reg(unit, &mut next_reg, 8);
                                let old = alloc_reg(unit, &mut next_reg, 8);
                                let ored = alloc_reg(unit, &mut next_reg, 8);
                                packed.push(SIRInstruction::Imm(two, SIRValue::new(2u64)));
                                packed.push(SIRInstruction::Load(
                                    old,
                                    dirty,
                                    SIROffset::Static(0),
                                    8,
                                ));
                                packed.push(SIRInstruction::Binary(ored, old, BinaryOp::Or, two));
                                packed.push(SIRInstruction::Store(
                                    dirty,
                                    SIROffset::Static(0),
                                    8,
                                    ored,
                                    Vec::new(),
                                    Vec::new(),
                                ));
                            }
                            bits => {
                                let val = alloc_reg(unit, &mut next_reg, 8);
                                packed
                                    .push(SIRInstruction::Imm(val, SIRValue::new(u64::from(bits))));
                                packed.push(SIRInstruction::Store(
                                    dirty,
                                    SIROffset::Static(0),
                                    8,
                                    val,
                                    Vec::new(),
                                    Vec::new(),
                                ));
                            }
                        }
                    }
                    let mut const_ones: [Option<RegisterId>; 4] = [None; 4]; // 1, 2, 4, 8
                    for (start_byte, piece_bytes) in pieces {
                        let slot = match piece_bytes {
                            1 => 0,
                            2 => 1,
                            4 => 2,
                            8 => 3,
                            _ => unreachable!(),
                        };
                        let width = piece_bytes * 8;
                        let marked = *const_ones[slot].get_or_insert_with(|| {
                            let ones = 0x0101_0101_0101_0101u64 & (u64::MAX >> (64 - width));
                            let r = alloc_reg(unit, &mut next_reg, width);
                            packed.push(SIRInstruction::Imm(r, SIRValue::new(ones)));
                            r
                        });
                        packed.push(SIRInstruction::Store(
                            flags,
                            SIROffset::Static(start_byte * 8),
                            width,
                            marked,
                            Vec::new(),
                            Vec::new(),
                        ));
                    }
                    unit.blocks
                        .get_mut(&mark_id)
                        .expect("mark block exists")
                        .instructions = packed;
                }
                break;
            }

            // Build the replacement straight-line OR-stores.
            let mut extra = Vec::with_capacity(pieces.len() * 4 + 4);
            let mut changed8: Option<RegisterId> = None;
            let mut wide_masks: [Option<RegisterId>; 3] = [None; 3]; // sizes 2, 4, 8

            if payload.dirty_bits != 0 && scheduler_dirty.is_some() {
                let dmask = emit_cond_byte_mask(
                    unit,
                    &mut next_reg,
                    &mut extra,
                    cond,
                    &mut changed8,
                    payload.dirty_bits,
                );
                pending_dirty = Some(match pending_dirty {
                    None => dmask,
                    Some(prev) => {
                        let merged = alloc_reg(unit, &mut next_reg, 8);
                        extra.push(SIRInstruction::Binary(merged, prev, BinaryOp::Or, dmask));
                        merged
                    }
                });
            }

            for (start_byte, piece_bytes) in pieces {
                let width = piece_bytes * 8;
                let mask = if piece_bytes == 1 {
                    emit_cond_byte_mask(unit, &mut next_reg, &mut extra, cond, &mut changed8, 1)
                } else {
                    let slot = match piece_bytes {
                        2 => 0,
                        4 => 1,
                        8 => 2,
                        _ => unreachable!(),
                    };
                    *wide_masks[slot].get_or_insert_with(|| {
                        let ones_val = 0x0101_0101_0101_0101u64 & (u64::MAX >> (64 - width));
                        let ones = alloc_reg(unit, &mut next_reg, width);
                        extra.push(SIRInstruction::Imm(ones, SIRValue::new(ones_val)));
                        let zero = alloc_reg(unit, &mut next_reg, width);
                        extra.push(SIRInstruction::Imm(zero, SIRValue::new(0u64)));
                        let m = alloc_reg(unit, &mut next_reg, width);
                        extra.push(SIRInstruction::Mux(m, cond, ones, zero));
                        m
                    })
                };
                let cur = alloc_reg(unit, &mut next_reg, width);
                extra.push(SIRInstruction::Load(
                    cur,
                    flags,
                    SIROffset::Static(start_byte * 8),
                    width,
                ));
                let next = alloc_reg(unit, &mut next_reg, width);
                extra.push(SIRInstruction::Binary(next, cur, BinaryOp::Or, mask));
                extra.push(SIRInstruction::Store(
                    flags,
                    SIROffset::Static(start_byte * 8),
                    width,
                    next,
                    Vec::new(),
                    Vec::new(),
                ));
            }

            unit.blocks.remove(&mark_id);
            pred_counts.remove(&mark_id);
            if let Some(count) = pred_counts.get_mut(&join_id) {
                *count = count.saturating_sub(1);
            }
            stats.diamonds += 1;
            stats.blocks_removed += 1;

            let pred_block = unit.blocks.get_mut(&pred_id).expect("pred block exists");
            pred_block.instructions.extend(extra);
            pred_block.terminator = SIRTerminator::Jump(join_id, Vec::new());

            // Fuse `join_id` into `pred_id` when `pred_id` is now its sole predecessor.
            let can_merge_join = join_id != pred_id
                && join_id != unit.entry_block_id
                && pred_counts.get(&join_id).copied().unwrap_or(0) == 1
                && unit
                    .blocks
                    .get(&join_id)
                    .is_some_and(|b| b.params.is_empty());
            if !can_merge_join {
                break;
            }
            let join_block = unit.blocks.remove(&join_id).expect("join block exists");
            pred_counts.remove(&join_id);
            stats.blocks_removed += 1;

            let mut moved = Vec::with_capacity(join_block.instructions.len() + 3);
            for inst in join_block.instructions {
                if let (Some(dirty), Some(mask)) = (scheduler_dirty, pending_dirty)
                    && inst_may_touch_dirty(&inst, dirty)
                {
                    emit_dirty_flush(unit, &mut next_reg, &mut moved, dirty, mask);
                    pending_dirty = None;
                }
                moved.push(inst);
            }
            let pred_block = unit.blocks.get_mut(&pred_id).expect("pred block exists");
            pred_block.instructions.extend(moved);
            pred_block.terminator = join_block.terminator;
        }

        if let (Some(dirty), Some(mask)) = (scheduler_dirty, pending_dirty) {
            let mut flush = Vec::with_capacity(3);
            emit_dirty_flush(unit, &mut next_reg, &mut flush, dirty, mask);
            unit.blocks
                .get_mut(&pred_id)
                .expect("pred block exists")
                .instructions
                .extend(flush);
        }
    }

    // Pass 2: Collapse outer `skip_unchanged` guards (`if (c0 | c1 | ...) { dispatch }`)
    // whose `dispatch` body was completely if-converted in Pass 1 into pure
    // idempotent `OrStore`s controlled by `c0, c1, ...`.
    if stats.diamonds > 0 {
        collapse_outer_or_guards(unit, flags, scheduler_dirty, max_clean_pieces, &mut stats);
        celox_sir_opt::optimizer::remove_dead_sir_definitions(unit);
    }

    stats
}

fn collapse_outer_or_guards(
    unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    flags: RegionedAbsoluteAddr,
    scheduler_dirty: Option<RegionedAbsoluteAddr>,
    max_pieces: usize,
    stats: &mut Stats,
) {
    let consts = collect_consts(unit);
    let mut pred_counts = compute_pred_counts(unit);
    // Map each `Bit(1)` `Or` definition `(lhs, rhs)` so we can expand the
    // exact set of 1-bit flags guaranteed to be 0 when `any == 0`.
    let mut bool_or_defs: crate::HashMap<RegisterId, (RegisterId, RegisterId)> =
        crate::HashMap::default();
    for block in unit.blocks.values() {
        for inst in &block.instructions {
            if let SIRInstruction::Binary(dst, lhs, BinaryOp::Or, rhs) = inst
                && is_one_bit_two_state(unit, *dst)
                && is_one_bit_two_state(unit, *lhs)
                && is_one_bit_two_state(unit, *rhs)
            {
                bool_or_defs.insert(*dst, (*lhs, *rhs));
            }
        }
    }

    let mut block_ids: Vec<BlockId> = unit.blocks.keys().copied().collect();
    block_ids.sort_unstable_by_key(|b| b.0);

    for pred_id in block_ids {
        let Some((cond, disp_id, done_id)) =
            unit.blocks
                .get(&pred_id)
                .and_then(|block| match &block.terminator {
                    SIRTerminator::Branch {
                        cond,
                        true_block: (t, t_args),
                        false_block: (f, f_args),
                    } if t_args.is_empty() && f_args.is_empty() => Some((*cond, *t, *f)),
                    _ => None,
                })
        else {
            continue;
        };
        if disp_id == pred_id
            || disp_id == done_id
            || disp_id == unit.entry_block_id
            || pred_counts.get(&disp_id).copied().unwrap_or(0) != 1
            || !is_one_bit_two_state(unit, cond)
        {
            continue;
        }
        let Some(disp_block) = unit.blocks.get(&disp_id) else {
            continue;
        };
        if !disp_block.params.is_empty() {
            continue;
        }
        if !matches!(
            &disp_block.terminator,
            SIRTerminator::Jump(target, args) if *target == done_id && args.is_empty()
        ) {
            continue;
        }

        // Expand `cond = c0 | c1 | ...` into all 1-bit registers that MUST be 0
        // whenever `cond == 0`.
        let mut implied_zero = crate::HashSet::default();
        let mut stack = vec![cond];
        while let Some(r) = stack.pop() {
            if implied_zero.insert(r)
                && let Some(&(a, b)) = bool_or_defs.get(&r)
            {
                stack.push(a);
                stack.push(b);
            }
        }

        // Prove every instruction in `disp_block` is a no-op when `cond == 0`
        // (only pure computations + `Load(target) | zero_mask -> Store(target)`).
        let mut zero_vals = implied_zero;
        let mut loaded_targets: crate::HashMap<RegisterId, (RegionedAbsoluteAddr, usize, usize)> =
            crate::HashMap::default();
        let mut rmw_targets: crate::HashMap<RegisterId, (RegionedAbsoluteAddr, usize, usize)> =
            crate::HashMap::default();
        let mut store_count = 0usize;
        let mut valid = true;

        for inst in &disp_block.instructions {
            match inst {
                SIRInstruction::Imm(dst, val) => {
                    if imm_u64(val) == Some(0) {
                        zero_vals.insert(*dst);
                    }
                }
                SIRInstruction::Concat(dst, args) => {
                    if args
                        .iter()
                        .all(|a| zero_vals.contains(a) || consts.get(a) == Some(&0))
                    {
                        zero_vals.insert(*dst);
                    }
                }
                SIRInstruction::Mux(dst, c, _then_val, else_val) => {
                    if zero_vals.contains(c)
                        && (zero_vals.contains(else_val) || consts.get(else_val) == Some(&0))
                    {
                        zero_vals.insert(*dst);
                    }
                }
                SIRInstruction::Load(dst, addr, SIROffset::Static(bit_off), width)
                    if *addr == flags || scheduler_dirty == Some(*addr) =>
                {
                    loaded_targets.insert(*dst, (*addr, *bit_off, *width));
                }
                SIRInstruction::Binary(dst, lhs, BinaryOp::Or, rhs) => {
                    if zero_vals.contains(lhs) && zero_vals.contains(rhs) {
                        zero_vals.insert(*dst);
                    } else if let Some(&target) = loaded_targets.get(lhs)
                        && zero_vals.contains(rhs)
                    {
                        rmw_targets.insert(*dst, target);
                    } else if let Some(&target) = loaded_targets.get(rhs)
                        && zero_vals.contains(lhs)
                    {
                        rmw_targets.insert(*dst, target);
                    } else {
                        valid = false;
                        break;
                    }
                }
                SIRInstruction::Store(
                    addr,
                    SIROffset::Static(bit_off),
                    width,
                    src,
                    triggers,
                    caps,
                ) if triggers.is_empty()
                    && caps.is_empty()
                    && rmw_targets.get(src) == Some(&(*addr, *bit_off, *width)) =>
                {
                    store_count += 1;
                    if store_count > max_pieces {
                        valid = false;
                        break;
                    }
                }
                _ => {
                    valid = false;
                    break;
                }
            }
        }
        if !valid {
            continue;
        }

        let disp_block = unit.blocks.remove(&disp_id).expect("dispatch exists");
        pred_counts.remove(&disp_id);
        if let Some(count) = pred_counts.get_mut(&done_id) {
            *count = count.saturating_sub(1);
        }
        stats.outer_guards += 1;
        stats.blocks_removed += 1;

        let pred_block = unit.blocks.get_mut(&pred_id).expect("pred exists");
        pred_block.instructions.extend(disp_block.instructions);
        pred_block.terminator = SIRTerminator::Jump(done_id, Vec::new());

        let can_merge_done = done_id != pred_id
            && done_id != unit.entry_block_id
            && pred_counts.get(&done_id).copied().unwrap_or(0) == 1
            && unit
                .blocks
                .get(&done_id)
                .is_some_and(|b| b.params.is_empty());
        if can_merge_done {
            let done_block = unit.blocks.remove(&done_id).expect("done exists");
            pred_counts.remove(&done_id);
            stats.blocks_removed += 1;
            let pred_block = unit.blocks.get_mut(&pred_id).expect("pred exists");
            pred_block.instructions.extend(done_block.instructions);
            pred_block.terminator = done_block.terminator;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::AbsoluteAddr;
    use celox_sir::SIRBuilder;

    fn addr(id: u32) -> RegionedAbsoluteAddr {
        RegionedAbsoluteAddr::from_absolute_addr(
            STABLE_REGION,
            AbsoluteAddr {
                instance_id: celox_design::InstanceId(0),
                var_id: celox_design::StateObjectId(id),
            },
        )
    }

    #[test]
    fn converts_mark_diamond_and_coalesces_adjacent_flags_and_dirty() {
        let flags = addr(1);
        let dirty = addr(2);
        let sig = addr(3);

        let mut b = SIRBuilder::new();
        let one = b.alloc_bit(8, false);
        b.emit(SIRInstruction::Imm(one, SIRValue::new(1u64)));
        let a = b.alloc_bit(32, false);
        let c = b.alloc_bit(32, false);
        b.emit(SIRInstruction::Load(a, sig, SIROffset::Static(0), 32));
        b.emit(SIRInstruction::Load(c, sig, SIROffset::Static(32), 32));
        let cond1 = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Binary(cond1, a, BinaryOp::NeCase, c));
        let mark1 = b.new_block();
        let mid = b.new_block();
        b.seal_block(SIRTerminator::Branch {
            cond: cond1,
            true_block: (mark1, vec![]),
            false_block: (mid, vec![]),
        });

        b.switch_to_block(mark1);
        b.emit(SIRInstruction::Store(
            dirty,
            SIROffset::Static(0),
            8,
            one,
            vec![],
            vec![],
        ));
        // Two adjacent flags (bytes 4 and 5) -> coalesced to a single 16-bit OR-store.
        b.emit(SIRInstruction::Store(
            flags,
            SIROffset::Static(4 * 8),
            8,
            one,
            vec![],
            vec![],
        ));
        b.emit(SIRInstruction::Store(
            flags,
            SIROffset::Static(5 * 8),
            8,
            one,
            vec![],
            vec![],
        ));
        b.seal_block(SIRTerminator::Jump(mid, vec![]));

        b.switch_to_block(mid);
        let cond2 = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Binary(cond2, c, BinaryOp::NeCase, a));
        let mark2 = b.new_block();
        let end = b.new_block();
        b.seal_block(SIRTerminator::Branch {
            cond: cond2,
            true_block: (mark2, vec![]),
            false_block: (end, vec![]),
        });

        b.switch_to_block(mark2);
        // Cone dirty mark (OR 2) + single byte flag (byte 10).
        let two = b.alloc_bit(8, false);
        let d_old = b.alloc_bit(8, false);
        let d_or = b.alloc_bit(8, false);
        b.emit(SIRInstruction::Imm(two, SIRValue::new(2u64)));
        b.emit(SIRInstruction::Load(d_old, dirty, SIROffset::Static(0), 8));
        b.emit(SIRInstruction::Binary(d_or, d_old, BinaryOp::Or, two));
        b.emit(SIRInstruction::Store(
            dirty,
            SIROffset::Static(0),
            8,
            d_or,
            vec![],
            vec![],
        ));
        b.emit(SIRInstruction::Store(
            flags,
            SIROffset::Static(10 * 8),
            8,
            one,
            vec![],
            vec![],
        ));
        b.seal_block(SIRTerminator::Jump(end, vec![]));

        b.switch_to_block(end);
        b.seal_block(SIRTerminator::Return);

        let (blocks, register_map, _) = b.drain();
        let mut unit = ExecutionUnit {
            entry_block_id: BlockId(0),
            blocks,
            register_map,
        };
        let stats = if_convert_unit(
            &mut unit,
            flags,
            Some(dirty),
            MAX_BRANCHLESS_PIECES,
            MAX_DIRTY_BRANCHLESS_PIECES,
        );
        assert_eq!(stats.diamonds, 2);
        // All 5 blocks collapse into a single straight-line block!
        assert_eq!(unit.blocks.len(), 1);
        unit.verify_result().expect("valid SIR after if-conversion");

        let insts = &unit.blocks[&BlockId(0)].instructions;
        // One 16-bit store at byte 4, one 8-bit store at byte 10, and one
        // coalesced 8-bit store to `dirty`.
        let flag_stores: Vec<_> = insts
            .iter()
            .filter_map(|i| match i {
                SIRInstruction::Store(a, SIROffset::Static(off), w, ..) if *a == flags => {
                    Some((*off, *w))
                }
                _ => None,
            })
            .collect();
        assert_eq!(flag_stores, vec![(32, 16), (80, 8)]);
        let dirty_stores = insts
            .iter()
            .filter(|i| matches!(i, SIRInstruction::Store(a, ..) if *a == dirty))
            .count();
        assert_eq!(dirty_stores, 1);
    }

    #[test]
    fn collapses_outer_skip_unchanged_guard() {
        let flags = addr(1);
        let sig = addr(3);

        let mut b = SIRBuilder::new();
        let one = b.alloc_bit(8, false);
        b.emit(SIRInstruction::Imm(one, SIRValue::new(1u64)));
        let x = b.alloc_bit(8, false);
        let y = b.alloc_bit(8, false);
        b.emit(SIRInstruction::Load(x, sig, SIROffset::Static(0), 8));
        b.emit(SIRInstruction::Load(y, sig, SIROffset::Static(8), 8));
        let c0 = b.alloc_bit(1, false);
        let c1 = b.alloc_bit(1, false);
        let any = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Binary(c0, x, BinaryOp::NeCase, y));
        b.emit(SIRInstruction::Binary(c1, y, BinaryOp::NeCase, x));
        b.emit(SIRInstruction::Binary(any, c0, BinaryOp::Or, c1));

        let disp = b.new_block();
        let done = b.new_block();
        b.seal_block(SIRTerminator::Branch {
            cond: any,
            true_block: (disp, vec![]),
            false_block: (done, vec![]),
        });

        b.switch_to_block(disp);
        let p0 = b.new_block();
        let d0 = b.new_block();
        b.seal_block(SIRTerminator::Branch {
            cond: c0,
            true_block: (p0, vec![]),
            false_block: (d0, vec![]),
        });
        b.switch_to_block(p0);
        b.emit(SIRInstruction::Store(
            flags,
            SIROffset::Static(8),
            8,
            one,
            vec![],
            vec![],
        ));
        b.seal_block(SIRTerminator::Jump(d0, vec![]));

        b.switch_to_block(d0);
        let p1 = b.new_block();
        let d1 = b.new_block();
        b.seal_block(SIRTerminator::Branch {
            cond: c1,
            true_block: (p1, vec![]),
            false_block: (d1, vec![]),
        });
        b.switch_to_block(p1);
        b.emit(SIRInstruction::Store(
            flags,
            SIROffset::Static(24),
            8,
            one,
            vec![],
            vec![],
        ));
        b.seal_block(SIRTerminator::Jump(d1, vec![]));

        b.switch_to_block(d1);
        b.seal_block(SIRTerminator::Jump(done, vec![]));

        b.switch_to_block(done);
        b.seal_block(SIRTerminator::Return);

        let (blocks, register_map, _) = b.drain();
        let mut unit = ExecutionUnit {
            entry_block_id: BlockId(0),
            blocks,
            register_map,
        };
        let stats = if_convert_unit(
            &mut unit,
            flags,
            None,
            MAX_BRANCHLESS_PIECES,
            MAX_DIRTY_BRANCHLESS_PIECES,
        );
        assert_eq!(stats.diamonds, 2);
        assert_eq!(stats.outer_guards, 1);
        assert_eq!(unit.blocks.len(), 1);
        unit.verify_result()
            .expect("valid SIR after outer collapse");
    }

    #[test]
    fn rejects_flag_clearing_zero_store_diamond() {
        let flags = addr(1);
        let mut b = SIRBuilder::new();
        let flag = b.alloc_bit(8, false);
        b.emit(SIRInstruction::Load(flag, flags, SIROffset::Static(0), 8));
        let zero8 = b.alloc_bit(8, false);
        b.emit(SIRInstruction::Imm(zero8, SIRValue::new(0u64)));
        let cond = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Binary(cond, flag, BinaryOp::Ne, zero8));
        let clear = b.new_block();
        let done = b.new_block();
        b.seal_block(SIRTerminator::Branch {
            cond,
            true_block: (clear, vec![]),
            false_block: (done, vec![]),
        });

        b.switch_to_block(clear);
        b.emit(SIRInstruction::Store(
            flags,
            SIROffset::Static(0),
            8,
            zero8,
            vec![],
            vec![],
        ));
        b.seal_block(SIRTerminator::Jump(done, vec![]));

        b.switch_to_block(done);
        b.seal_block(SIRTerminator::Return);

        let (blocks, register_map, _) = b.drain();
        let mut unit = ExecutionUnit {
            entry_block_id: BlockId(0),
            blocks,
            register_map,
        };
        let stats = if_convert_unit(
            &mut unit,
            flags,
            None,
            MAX_BRANCHLESS_PIECES,
            MAX_DIRTY_BRANCHLESS_PIECES,
        );
        assert_eq!(stats.diamonds, 0);
        assert_eq!(unit.blocks.len(), 3);
        assert!(unit.blocks[&clear].instructions.iter().any(|i| matches!(
            i,
            SIRInstruction::Store(a, SIROffset::Static(0), 8, ..) if *a == flags
        )));
        unit.verify_result().expect("valid SIR");
    }

    #[test]
    fn keeps_multi_piece_dirty_diamond_branched_and_coalesced() {
        let flags = addr(1);
        let dirty = addr(2);
        let sig = addr(3);

        let mut b = SIRBuilder::new();
        let one = b.alloc_bit(8, false);
        b.emit(SIRInstruction::Imm(one, SIRValue::new(1u64)));
        let a = b.alloc_bit(32, false);
        let c = b.alloc_bit(32, false);
        b.emit(SIRInstruction::Load(a, sig, SIROffset::Static(0), 32));
        b.emit(SIRInstruction::Load(c, sig, SIROffset::Static(32), 32));
        let cond = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Binary(cond, a, BinaryOp::NeCase, c));
        let mark = b.new_block();
        let end = b.new_block();
        b.seal_block(SIRTerminator::Branch {
            cond,
            true_block: (mark, vec![]),
            false_block: (end, vec![]),
        });

        b.switch_to_block(mark);
        b.emit(SIRInstruction::Store(
            dirty,
            SIROffset::Static(0),
            8,
            one,
            vec![],
            vec![],
        ));
        // Two disjoint pieces (bytes 4..=5 and byte 10) + dirty = 3 > MAX_DIRTY_BRANCHLESS_PIECES.
        for byte in [4, 5, 10] {
            b.emit(SIRInstruction::Store(
                flags,
                SIROffset::Static(byte * 8),
                8,
                one,
                vec![],
                vec![],
            ));
        }
        b.seal_block(SIRTerminator::Jump(end, vec![]));

        b.switch_to_block(end);
        b.seal_block(SIRTerminator::Return);

        let (blocks, register_map, _) = b.drain();
        let mut unit = ExecutionUnit {
            entry_block_id: BlockId(0),
            blocks,
            register_map,
        };
        let stats = if_convert_unit(
            &mut unit,
            flags,
            Some(dirty),
            MAX_BRANCHLESS_PIECES,
            MAX_DIRTY_BRANCHLESS_PIECES,
        );
        assert_eq!(stats.diamonds, 0);
        assert_eq!(unit.blocks.len(), 3);
        let flag_stores: Vec<_> = unit.blocks[&mark]
            .instructions
            .iter()
            .filter_map(|i| match i {
                SIRInstruction::Store(a, SIROffset::Static(off), w, ..) if *a == flags => {
                    Some((*off, *w))
                }
                _ => None,
            })
            .collect();
        assert_eq!(flag_stores, vec![(32, 16), (80, 8)]);
        unit.verify_result().expect("valid SIR");
    }
}
