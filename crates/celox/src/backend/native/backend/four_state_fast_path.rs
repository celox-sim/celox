//! Speculative two-state fast-path analysis for four-state native functions.
//!
//! When every four-state input and destination touched on the active path of an
//! execution unit has an all-zero X/Z mask (and any monotonic 1-bit startup
//! latches such as `comb_fired` are already set to 1), executing the unit with
//! two-state SIR optimization and two-state x86 ISel against the value planes of
//! the four-state `MemoryLayout` is bit-exact identical to full four-state
//! execution.

use celox_design::{BinaryOp, STABLE_REGION, UnaryOp, WORKING_REGION};
use celox_sir::{
    BlockId, ExecutionUnit, RegisterId, RegisterType, SIRInstruction, SIROffset, SIRTerminator,
    SIRValue,
};
use num_bigint::BigUint;
use num_traits::Zero;
use std::collections::VecDeque;

use super::emit::{BoolCheck, DualPathGuard, FlagGateRange, MaskCheckRange};
use crate::backend::MemoryLayout;
use crate::ir::RegionedAbsoluteAddr;
use crate::{HashMap, HashSet};

/// Maximum plane size (bytes) of a 4-state array accessed with a dynamic offset
/// whose entire mask plane we are willing to check at entry.
const MAX_DYNAMIC_FOUR_STATE_ARRAY_MASK_BYTES: usize = 512;

/// Maximum number of monotonic 1-bit guard checks (`comb_fired` etc.) per stub.
const MAX_BOOL_CHECKS: usize = 64;

/// Maximum coalesced 8-byte guard loads per entry stub.
const MAX_GUARD_LOADS: usize = 8192;

pub(super) struct DualPathPlan {
    pub guard: DualPathGuard,
    pub fast_sir: ExecutionUnit<RegionedAbsoluteAddr>,
}

fn has_region_offset(layout: &MemoryLayout, addr: &RegionedAbsoluteAddr) -> bool {
    let abs = addr.absolute_addr();
    match addr.region {
        STABLE_REGION => layout.offsets.contains_key(&abs),
        WORKING_REGION => layout.working_offsets.contains_key(&abs),
        _ => false,
    }
}

fn is_4state_obj(layout: &MemoryLayout, addr: &RegionedAbsoluteAddr) -> bool {
    layout.four_state
        && layout
            .is_4states
            .get(&addr.absolute_addr())
            .copied()
            .unwrap_or(false)
}

fn object_physical_range(
    layout: &MemoryLayout,
    addr: &RegionedAbsoluteAddr,
) -> Option<(usize, usize)> {
    if !has_region_offset(layout, addr) {
        return None;
    }
    let abs = addr.absolute_addr();
    let (start, intra) = layout.regioned_static_byte_and_intra(addr, 0)?;
    debug_assert_eq!(intra, 0);
    let start = usize::try_from(start).ok()?;
    let planes = if is_4state_obj(layout, addr) { 2 } else { 1 };
    let size = layout.plane_size(&abs).checked_mul(planes)?;
    Some((start, start.checked_add(size)?))
}

fn mask_byte_range(
    layout: &MemoryLayout,
    addr: &RegionedAbsoluteAddr,
    offset: &SIROffset,
    width: usize,
) -> Option<(i32, usize)> {
    if !has_region_offset(layout, addr) || width == 0 {
        return None;
    }
    let abs = addr.absolute_addr();
    let plane_size = layout.plane_size(&abs);
    if plane_size == 0 {
        return None;
    }
    let (base_byte, _) = layout.regioned_static_byte_and_intra(addr, 0)?;
    let mask_base = base_byte.checked_add(i32::try_from(plane_size).ok()?)?;

    if let Some(array) = layout.unpacked_arrays.get(&abs) {
        match offset {
            SIROffset::Static(bit_off)
            | SIROffset::PackedElements {
                bit_offset: bit_off,
                ..
            } if array.element_width != 0
                && (array.element_stride * 8 == array.element_width
                    || bit_off % array.element_width + width <= array.element_width) =>
            {
                let (val_byte, intra) = layout.regioned_static_byte_and_intra(addr, *bit_off)?;
                let mask_start = val_byte.checked_add(i32::try_from(plane_size).ok()?)?;
                let byte_len = (intra + width).div_ceil(8);
                return Some((mask_start, byte_len));
            }
            _ => {
                return (plane_size <= MAX_DYNAMIC_FOUR_STATE_ARRAY_MASK_BYTES)
                    .then_some((mask_base, plane_size));
            }
        }
    }

    match offset {
        SIROffset::Static(bit_off)
        | SIROffset::PackedElements {
            bit_offset: bit_off,
            ..
        } => {
            let (val_byte, intra) = layout.regioned_static_byte_and_intra(addr, *bit_off)?;
            let mask_start = val_byte.checked_add(i32::try_from(plane_size).ok()?)?;
            let byte_len = (intra + width).div_ceil(8);
            Some((mask_start, byte_len))
        }
        SIROffset::Dynamic(_) | SIROffset::Element { .. } | SIROffset::ElementRun { .. } => {
            (plane_size <= MAX_DYNAMIC_FOUR_STATE_ARRAY_MASK_BYTES)
                .then_some((mask_base, plane_size))
        }
    }
}

fn imm_u64_known(val: &SIRValue) -> Option<u64> {
    if !val.mask.is_zero() {
        return None;
    }
    let digits = val.payload.to_u64_digits();
    (digits.len() <= 1).then(|| digits.first().copied().unwrap_or(0))
}

/// Extract early-out `settle_flags` byte ranges when the entry chain of a
/// partitioned `eval_comb_chunk` exits straight to `Return` with zero side
/// effects whenever those flag bytes are all zero.
fn extract_flag_gates(
    sir_eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    layout: &MemoryLayout,
    label: &str,
) -> Vec<FlagGateRange> {
    if label != "eval_comb_chunk" {
        return Vec::new();
    }
    let Some(settle) = layout.settle.as_ref() else {
        tracing::debug!("[four-state-dual-path] flag_gates empty: no settle layout");
        return Vec::new();
    };
    let flags_range = settle.flags();
    let mut gates = Vec::new();
    let mut cur = sir_eu.entry_block_id;
    let mut visited = HashSet::default();
    let mut zeros = HashSet::default();

    for step in 0..32 {
        if !visited.insert(cur) {
            tracing::debug!("[four-state-dual-path] flag_gates empty: cycle at step={step}");
            return Vec::new();
        }
        let Some(block) = sir_eu.blocks.get(&cur) else {
            return Vec::new();
        };
        if !block.params.is_empty() {
            tracing::debug!("[four-state-dual-path] flag_gates empty: block params at step={step}");
            return Vec::new();
        }
        // Skip empty trampoline blocks.
        if block.instructions.is_empty() {
            match &block.terminator {
                SIRTerminator::Return if !gates.is_empty() => return merge_flag_gates(gates),
                SIRTerminator::Jump(target, args) if args.is_empty() => {
                    cur = *target;
                    continue;
                }
                term => {
                    tracing::debug!(
                        "[four-state-dual-path] flag_gates empty: empty block term={term:?} step={step}"
                    );
                    return Vec::new();
                }
            }
        }
        let mut flag_load: Option<(RegisterId, i32, usize)> = None;
        let mut cmp_reg: Option<(RegisterId, bool /* true_if_nonzero */)> = None;
        for inst in &block.instructions {
            match inst {
                SIRInstruction::Load(dst, addr, SIROffset::Static(bit_off), width)
                    if addr.region == STABLE_REGION
                        && *bit_off % 8 == 0
                        && *width > 0
                        && *width % 8 == 0
                        && flag_load.is_none() =>
                {
                    let Some((byte_off, intra)) =
                        layout.regioned_static_byte_and_intra(addr, *bit_off)
                    else {
                        return Vec::new();
                    };
                    if intra != 0 {
                        return Vec::new();
                    }
                    let start = usize::try_from(byte_off).ok();
                    let byte_len = *width / 8;
                    let Some(start) = start else {
                        return Vec::new();
                    };
                    let Some(end) = start.checked_add(byte_len) else {
                        return Vec::new();
                    };
                    // Exclude the untracked-raw sentinel byte at the end of flags.
                    if start < flags_range.start || end > flags_range.end {
                        tracing::debug!(
                            "[four-state-dual-path] flag_gates empty: load out of flags_range start={start} end={end} flags={flags_range:?} step={step}"
                        );
                        return Vec::new();
                    }
                    // Also check this isn't the `untracked` flag beyond the partition bytes.
                    let partition_end = flags_range.start + settle.partitions;
                    if end > partition_end {
                        tracing::debug!(
                            "[four-state-dual-path] flag_gates empty: load past partition_end end={end} partition_end={partition_end} step={step}"
                        );
                        return Vec::new();
                    }
                    flag_load = Some((*dst, byte_off, byte_len));
                }
                SIRInstruction::Imm(dst, val) if imm_u64_known(val) == Some(0) => {
                    zeros.insert(*dst);
                }
                SIRInstruction::Binary(dst, lhs, op @ (BinaryOp::Ne | BinaryOp::Eq), rhs)
                    if cmp_reg.is_none() =>
                {
                    let Some((load_reg, _, _)) = flag_load else {
                        tracing::debug!(
                            "[four-state-dual-path] flag_gates empty: binary before flag_load step={step}"
                        );
                        return Vec::new();
                    };
                    let matches_load = (*lhs == load_reg && zeros.contains(rhs))
                        || (*rhs == load_reg && zeros.contains(lhs));
                    if !matches_load {
                        tracing::debug!(
                            "[four-state-dual-path] flag_gates empty: binary mismatch step={step}"
                        );
                        return Vec::new();
                    }
                    cmp_reg = Some((*dst, *op == BinaryOp::Ne));
                }
                other => {
                    tracing::debug!(
                        "[four-state-dual-path] flag_gates empty: unexpected inst={other:?} step={step} gates={}",
                        gates.len()
                    );
                    return Vec::new();
                }
            }
        }
        let Some((load_reg, byte_off, byte_len)) = flag_load else {
            return Vec::new();
        };
        let SIRTerminator::Branch {
            cond,
            true_block: (true_bid, true_args),
            false_block: (false_bid, false_args),
        } = &block.terminator
        else {
            tracing::debug!("[four-state-dual-path] flag_gates empty: non-branch term step={step}");
            return Vec::new();
        };
        if !true_args.is_empty() || !false_args.is_empty() {
            return Vec::new();
        }
        let skip_bid = match cmp_reg {
            Some((reg, true)) if *cond == reg => *false_bid,
            Some((reg, false)) if *cond == reg => *true_bid,
            None if *cond == load_reg => *false_bid,
            _ => return Vec::new(),
        };
        gates.push((byte_off, byte_len));
        cur = skip_bid;
    }
    Vec::new()
}

fn merge_flag_gates(mut raw: Vec<(i32, usize)>) -> Vec<FlagGateRange> {
    if raw.is_empty() {
        return Vec::new();
    }
    raw.sort_unstable_by_key(|&(start, len)| (start, len));
    let mut merged: Vec<FlagGateRange> = Vec::with_capacity(raw.len());
    for (start, len) in raw {
        if let Some(last) = merged.last_mut()
            && start <= last.start + last.len as i32
        {
            let new_end = (last.start + last.len as i32).max(start + len as i32);
            last.len = (new_end - last.start) as usize;
        } else {
            merged.push(FlagGateRange { start, len });
        }
    }
    merged
}

fn merge_mask_ranges(mut raw: Vec<(i32, usize)>) -> Vec<MaskCheckRange> {
    if raw.is_empty() {
        return Vec::new();
    }
    raw.sort_unstable_by_key(|&(start, len)| (start, len));
    let mut merged: Vec<MaskCheckRange> = Vec::with_capacity(raw.len());
    for (start, len) in raw {
        if len == 0 {
            continue;
        }
        if let Some(last) = merged.last_mut()
            && start <= last.start + last.len as i32
        {
            let new_end = (last.start + last.len as i32).max(start + len as i32);
            last.len = (new_end - last.start) as usize;
        } else {
            merged.push(MaskCheckRange { start, len });
        }
    }
    merged
}

/// Analyze whether `sir_eu` can soundly execute through a speculative two-state
/// fast path guarded by an entry mask/flag check.
pub(super) fn analyze_dual_path(
    sir_eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    layout: &MemoryLayout,
    label: &str,
) -> Option<DualPathPlan> {
    if !layout.four_state || sir_eu.blocks.is_empty() {
        return None;
    }

    // Build global def table + known-constant table + 1-bit two-state STABLE load table.
    let mut defs: HashMap<RegisterId, &SIRInstruction<RegionedAbsoluteAddr>> = HashMap::default();
    let mut known_imms: HashMap<RegisterId, u64> = HashMap::default();
    let mut unknown_imms: HashSet<RegisterId> = HashSet::default();
    // 1-bit two-state STABLE loads: reg -> (byte_offset, bit_in_byte)
    let mut bool_loads: HashMap<RegisterId, (i32, u8)> = HashMap::default();

    for block in sir_eu.blocks.values() {
        for inst in &block.instructions {
            if let Some(dst) = inst.defined_register() {
                defs.insert(dst, inst);
            }
            match inst {
                SIRInstruction::Imm(dst, val) => {
                    if let Some(v) = imm_u64_known(val) {
                        known_imms.insert(*dst, v);
                    } else if !val.mask.is_zero() {
                        unknown_imms.insert(*dst);
                    }
                }
                SIRInstruction::Load(dst, addr, SIROffset::Static(bit_off), 1)
                    if addr.region == STABLE_REGION
                        && !is_4state_obj(layout, addr)
                        && sir_eu
                            .register_map
                            .get(dst)
                            .is_some_and(|ty| ty.width() == 1) =>
                {
                    if let Some((byte_off, intra)) =
                        layout.regioned_static_byte_and_intra(addr, *bit_off)
                        && intra < 8
                    {
                        bool_loads.insert(*dst, (byte_off, intra as u8));
                    }
                }
                _ => {}
            }
        }
    }
    // Also recognize `Unary(ToTwoState, load)` and `Slice(wide_load, bit, 1)`
    // over 2-state STABLE loads (e.g. coalesced `comb_fired` flags).
    let mut stable_2s_loads: HashMap<RegisterId, (RegionedAbsoluteAddr, usize)> =
        HashMap::default();
    for block in sir_eu.blocks.values() {
        for inst in &block.instructions {
            if let SIRInstruction::Load(dst, addr, SIROffset::Static(bit_off), _) = inst
                && addr.region == STABLE_REGION
                && !is_4state_obj(layout, addr)
            {
                stable_2s_loads.insert(*dst, (*addr, *bit_off));
            }
        }
    }
    for block in sir_eu.blocks.values() {
        for inst in &block.instructions {
            match inst {
                SIRInstruction::Unary(dst, UnaryOp::ToTwoState | UnaryOp::Ident, src) => {
                    if let Some(&loc) = bool_loads.get(src) {
                        bool_loads.insert(*dst, loc);
                    }
                }
                SIRInstruction::Slice(dst, src, slice_off, 1) => {
                    if let Some(&(addr, base_bit)) = stable_2s_loads.get(src)
                        && let Some((byte_off, intra)) =
                            layout.regioned_static_byte_and_intra(&addr, base_bit + slice_off)
                        && intra < 8
                    {
                        bool_loads.insert(*dst, (byte_off, intra as u8));
                    }
                }
                _ => {}
            }
        }
    }

    // Helper: check whether a 1-bit two-state STABLE byte `(byte_off, bit)` is
    // guaranteed to stay `expected` throughout `sir_eu` if it starts at `expected`.
    // Returns `(ok, has_any_write)`.
    let check_bool_immutable_at =
        |target_byte: i32, target_bit: u8, expected: u8| -> (bool, bool) {
            let Ok(target_pos) = usize::try_from(target_byte) else {
                return (false, false);
            };
            let mut has_write = false;
            for block in sir_eu.blocks.values() {
                for inst in &block.instructions {
                    match inst {
                        SIRInstruction::Store(addr, offset, width, src, _, _) => {
                            if *width == 0 {
                                continue;
                            }
                            let Some((start, end)) = object_physical_range(layout, addr) else {
                                return (false, has_write);
                            };
                            if target_pos < start || target_pos >= end {
                                continue;
                            }
                            // Exact 1-bit static store to the same bit with constant `expected`?
                            if let SIROffset::Static(bit_off) = offset
                                && *width == 1
                                && addr.region == STABLE_REGION
                                && !is_4state_obj(layout, addr)
                                && let Some((w_byte, w_intra)) =
                                    layout.regioned_static_byte_and_intra(addr, *bit_off)
                            {
                                if w_byte != target_byte || w_intra as u8 != target_bit {
                                    // Disjoint bit in same byte: still safe!
                                    continue;
                                }
                                has_write = true;
                                if known_imms
                                    .get(src)
                                    .is_some_and(|&v| (v & 1) as u8 == expected)
                                {
                                    continue;
                                }
                            }
                            return (false, has_write);
                        }
                        SIRInstruction::Commit(_, dst, _, width, _) => {
                            if *width == 0 {
                                continue;
                            }
                            let Some((start, end)) = object_physical_range(layout, dst) else {
                                return (false, has_write);
                            };
                            if target_pos >= start && target_pos < end {
                                return (false, has_write);
                            }
                        }
                        SIRInstruction::Call { .. } | SIRInstruction::ExternCall { .. } => {
                            return (false, has_write);
                        }
                        _ => {}
                    }
                }
            }
            (true, has_write)
        };

    // Discover useful monotonic 1-bit `required_bools` (`comb_fired == 1` etc.):
    // 1. Mux(_, cond, then_v, else_v) where one arm is an unknown Imm and `cond` is a 1-bit STABLE load.
    // 2. Branch { cond, .. } where `cond` is a monotonic 1-bit STABLE load that is only ever written 1.
    let mut required_bools: HashMap<(i32, u8), u8> = HashMap::default();
    for block in sir_eu.blocks.values() {
        for inst in &block.instructions {
            if let SIRInstruction::Mux(_, cond, then_v, else_v) = inst {
                let then_unk = unknown_imms.contains(then_v);
                let else_unk = unknown_imms.contains(else_v);
                if then_unk == else_unk {
                    continue;
                }
                let expected = if else_unk { 1u8 } else { 0u8 };
                if let Some(&(byte_off, bit)) = bool_loads.get(cond) {
                    if let Some(&prev) = required_bools.get(&(byte_off, bit)) {
                        if prev != expected {
                            return None;
                        }
                    } else {
                        let (ok, _) = check_bool_immutable_at(byte_off, bit, expected);
                        if ok {
                            required_bools.insert((byte_off, bit), expected);
                        }
                    }
                }
            }
        }
        if let SIRTerminator::Branch { cond, .. } = &block.terminator {
            let cand = bool_loads.get(cond).copied().or_else(|| {
                if let Some(SIRInstruction::Binary(_, lhs, BinaryOp::Ne, rhs)) =
                    defs.get(cond).copied()
                {
                    if known_imms.get(rhs) == Some(&0) {
                        bool_loads.get(lhs).copied()
                    } else if known_imms.get(lhs) == Some(&0) {
                        bool_loads.get(rhs).copied()
                    } else {
                        None
                    }
                } else {
                    None
                }
            });
            if let Some((byte_off, bit)) = cand
                && !required_bools.contains_key(&(byte_off, bit))
            {
                let (ok, has_write) = check_bool_immutable_at(byte_off, bit, 1);
                // Only guard branches on flags that are monotonically set to 1
                // (e.g. `comb_fired_unit`: `if (comb_fired) goto done; else { ...; comb_fired = 1; }`).
                if ok && has_write {
                    required_bools.insert((byte_off, bit), 1);
                }
            }
        }
    }
    if required_bools.len() > MAX_BOOL_CHECKS {
        return None;
    }

    // BFS reachability from entry under `required_bools`, validating every
    // reachable instruction and collecting mask ranges + rewrites.
    let mut const_vals: HashMap<RegisterId, u64> = known_imms.clone();
    let mut bool_load_replacements = Vec::new();
    let mut mux_rewrites = Vec::new();
    let mut branch_rewrites: Vec<(BlockId, BlockId, Vec<RegisterId>)> = Vec::new();
    let mut mask_ranges_raw: Vec<(i32, usize)> = Vec::new();
    let mut reachable_insts = 0usize;

    let mut visited = HashSet::default();
    let mut queue = VecDeque::new();
    visited.insert(sir_eu.entry_block_id);
    queue.push_back(sir_eu.entry_block_id);

    while let Some(bid) = queue.pop_front() {
        let block = sir_eu.blocks.get(&bid)?;
        for (inst_idx, inst) in block.instructions.iter().enumerate() {
            reachable_insts += 1;
            match inst {
                SIRInstruction::Imm(_, _) => {}
                SIRInstruction::Load(dst, addr, offset, width) => {
                    if !has_region_offset(layout, addr) {
                        tracing::debug!(
                            "[four-state-dual-path] reject label={label} reason=load-region region={} addr={:?}",
                            addr.region,
                            addr.absolute_addr()
                        );
                        return None;
                    }
                    if let Some(&(byte_off, bit)) = bool_loads.get(dst)
                        && let Some(&expected) = required_bools.get(&(byte_off, bit))
                    {
                        const_vals.insert(*dst, u64::from(expected));
                        bool_load_replacements.push((bid, inst_idx, expected));
                        continue;
                    }
                    if is_4state_obj(layout, addr) {
                        let Some(range) = mask_byte_range(layout, addr, offset, *width) else {
                            tracing::debug!(
                                "[four-state-dual-path] reject label={label} reason=load-mask-range width={width} offset={offset:?}"
                            );
                            return None;
                        };
                        mask_ranges_raw.push(range);
                    }
                }
                SIRInstruction::Store(addr, offset, width, _src, _triggers, capture_sites) => {
                    if !capture_sites.is_empty() {
                        tracing::debug!(
                            "[four-state-dual-path] reject label={label} reason=store-capture-sites"
                        );
                        return None;
                    }
                    if !has_region_offset(layout, addr) {
                        tracing::debug!(
                            "[four-state-dual-path] reject label={label} reason=store-region region={}",
                            addr.region
                        );
                        return None;
                    }
                    if *width > 0 && is_4state_obj(layout, addr) {
                        // Destination old mask must also be zero so leaving the
                        // mask plane untouched on the fast path is bit-exact.
                        let Some(range) = mask_byte_range(layout, addr, offset, *width) else {
                            tracing::debug!(
                                "[four-state-dual-path] reject label={label} reason=store-mask-range width={width} offset={offset:?}"
                            );
                            return None;
                        };
                        mask_ranges_raw.push(range);
                    }
                }
                SIRInstruction::Commit(src, dst, offset, width, _triggers) => {
                    if !has_region_offset(layout, src)
                        || !has_region_offset(layout, dst)
                        || offset.is_dynamic()
                    {
                        tracing::debug!(
                            "[four-state-dual-path] reject label={label} reason=commit-region src_region={} dst_region={}",
                            src.region,
                            dst.region
                        );
                        return None;
                    }
                    if *width > 0 {
                        if is_4state_obj(layout, src) {
                            mask_ranges_raw.push(mask_byte_range(layout, src, offset, *width)?);
                        }
                        if is_4state_obj(layout, dst) {
                            mask_ranges_raw.push(mask_byte_range(layout, dst, offset, *width)?);
                        }
                    }
                }
                SIRInstruction::Binary(dst, lhs, op, rhs) => {
                    match op {
                        BinaryOp::DivU | BinaryOp::DivS | BinaryOp::RemU | BinaryOp::RemS => {
                            // Zero divisor produces X in 4-state even from known operands.
                            if !const_vals.get(rhs).is_some_and(|&v| v != 0) {
                                tracing::debug!(
                                    "[four-state-dual-path] reject label={label} reason=div-rem-nonconst"
                                );
                                return None;
                            }
                        }
                        BinaryOp::EqWildcard | BinaryOp::NeWildcard => {
                            // Constant RHS patterns with X/Z don't-care bits are
                            // rewritten to `(lhs & ~mask) ==/!= (val & ~mask)` in
                            // `fast_sir`. Non-constant RHS registers have mask==0 on
                            // the fast path (or fail the post-DCE unknown-imm check).
                        }
                        _ => {}
                    }
                    if let (Some(&lv), Some(&rv)) = (const_vals.get(lhs), const_vals.get(rhs)) {
                        match op {
                            BinaryOp::Eq | BinaryOp::EqCase => {
                                const_vals.insert(*dst, u64::from(lv == rv));
                            }
                            BinaryOp::Ne | BinaryOp::NeCase => {
                                const_vals.insert(*dst, u64::from(lv != rv));
                            }
                            BinaryOp::And => {
                                const_vals.insert(*dst, lv & rv);
                            }
                            BinaryOp::Or => {
                                const_vals.insert(*dst, lv | rv);
                            }
                            BinaryOp::LogicAnd => {
                                const_vals.insert(*dst, u64::from(lv != 0 && rv != 0));
                            }
                            BinaryOp::LogicOr => {
                                const_vals.insert(*dst, u64::from(lv != 0 || rv != 0));
                            }
                            _ => {}
                        }
                    }
                }
                SIRInstruction::Unary(dst, op, src) => {
                    match op {
                        UnaryOp::FromPlanes | UnaryOp::ToPlanes | UnaryOp::Float { .. } => {
                            tracing::debug!(
                                "[four-state-dual-path] reject label={label} reason=unary-{op:?}"
                            );
                            return None;
                        }
                        _ => {}
                    }
                    if let Some(&sv) = const_vals.get(src) {
                        match op {
                            UnaryOp::Ident | UnaryOp::ToTwoState => {
                                const_vals.insert(*dst, sv);
                            }
                            UnaryOp::LogicNot => {
                                const_vals.insert(*dst, u64::from(sv == 0));
                            }
                            _ => {}
                        }
                    }
                }
                SIRInstruction::Mux(dst, cond, then_v, else_v) => {
                    if let Some(&cv) = const_vals.get(cond) {
                        let live = if cv != 0 { *then_v } else { *else_v };
                        mux_rewrites.push((bid, inst_idx, live));
                        if let Some(&lv) = const_vals.get(&live) {
                            const_vals.insert(*dst, lv);
                        }
                    }
                }
                SIRInstruction::Slice(dst, _, _, _) => {
                    if let Some(&(byte_off, bit)) = bool_loads.get(dst)
                        && let Some(&expected) = required_bools.get(&(byte_off, bit))
                    {
                        const_vals.insert(*dst, u64::from(expected));
                        bool_load_replacements.push((bid, inst_idx, expected));
                    }
                }
                SIRInstruction::Concat(_, _) => {}
                SIRInstruction::RuntimeEvent { .. }
                | SIRInstruction::CombCaptureEvent { .. }
                | SIRInstruction::CombCaptureEnableIfChanged { .. }
                | SIRInstruction::ExternCall { .. }
                | SIRInstruction::Call { .. } => {
                    tracing::debug!(
                        "[four-state-dual-path] reject label={label} reason=side-effect-inst"
                    );
                    return None;
                }
            }
        }

        match &block.terminator {
            SIRTerminator::Return => {}
            SIRTerminator::Error(_) => {
                tracing::debug!("[four-state-dual-path] reject label={label} reason=error-term");
                return None;
            }
            SIRTerminator::Jump(target, _) => {
                if visited.insert(*target) {
                    queue.push_back(*target);
                }
            }
            SIRTerminator::Branch {
                cond,
                true_block: (t_bid, t_args),
                false_block: (f_bid, f_args),
            } => {
                if let Some(&cv) = const_vals.get(cond) {
                    let (target, args) = if cv != 0 {
                        (*t_bid, t_args)
                    } else {
                        (*f_bid, f_args)
                    };
                    branch_rewrites.push((bid, target, args.clone()));
                    if visited.insert(target) {
                        queue.push_back(target);
                    }
                } else {
                    if visited.insert(*t_bid) {
                        queue.push_back(*t_bid);
                    }
                    if visited.insert(*f_bid) {
                        queue.push_back(*f_bid);
                    }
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
        }
    }

    let mask_ranges = merge_mask_ranges(mask_ranges_raw);
    if mask_ranges.is_empty() {
        // Nothing 4-state is touched: already as fast as 2-state.
        return None;
    }
    if reachable_insts < 8 {
        return None;
    }

    let mut bool_checks: Vec<BoolCheck> = required_bools
        .into_iter()
        .map(|((offset, bit), expected)| BoolCheck {
            offset,
            bit,
            expected,
        })
        .collect();
    bool_checks.sort_unstable_by_key(|c| (c.offset, c.bit, c.expected));

    let guard_loads: usize =
        mask_ranges.iter().map(|r| r.len.div_ceil(8)).sum::<usize>() + bool_checks.len();
    let flag_gates = extract_flag_gates(sir_eu, layout, label);
    let profitable = if label == "eval_comb_chunk" {
        // Partitioned settle chunks often run only 1-2 dirty partitions per
        // call, so only wrap chunks with a tiny guard relative to their body
        // and a valid settle-flag early-out gate.
        !flag_gates.is_empty() && guard_loads <= 48 && guard_loads * 8 <= reachable_insts
    } else {
        guard_loads <= MAX_GUARD_LOADS && guard_loads * 5 <= reachable_insts
    };
    if !profitable {
        tracing::debug!(
            "[four-state-dual-path] reject label={label} reason=guard-cost guard_loads={guard_loads} reachable_insts={reachable_insts} flag_gates={}",
            flag_gates.len()
        );
        return None;
    }

    // Specialize the fast SIR now, prune dead blocks & dead definitions, and
    // verify that ZERO unknown-mask immediates remain live anywhere.
    let mut fast_sir = sir_eu.clone();
    for &(bid, inst_idx, expected) in &bool_load_replacements {
        if let Some(block) = fast_sir.blocks.get_mut(&bid)
            && let Some(inst) = block.instructions.get(inst_idx)
            && let Some(dst) = inst.defined_register()
        {
            block.instructions[inst_idx] = SIRInstruction::Imm(dst, SIRValue::new(expected));
        }
    }
    for &(bid, inst_idx, live_arm) in &mux_rewrites {
        if let Some(block) = fast_sir.blocks.get_mut(&bid)
            && let Some(SIRInstruction::Mux(dst, ..)) = block.instructions.get(inst_idx)
        {
            let dst = *dst;
            block.instructions[inst_idx] = SIRInstruction::Unary(dst, UnaryOp::Ident, live_arm);
        }
    }
    for (bid, target, args) in branch_rewrites {
        if let Some(block) = fast_sir.blocks.get_mut(&bid) {
            block.terminator = SIRTerminator::Jump(target, args);
        }
    }
    fast_sir.blocks.retain(|bid, _| visited.contains(bid));

    // Rewrite constant-pattern `EqWildcard`/`NeWildcard` into explicit
    // two-state `(lhs & compare_mask) ==/!= expected` so X/Z don't-care bits
    // in the pattern work identically under two-state ISel (when `mask(lhs)==0`).
    rewrite_wildcard_patterns(&mut fast_sir);

    crate::optimizer::sir::remove_dead_sir_definitions(&mut fast_sir);

    if fast_sir.blocks.values().any(|block| {
        block
            .instructions
            .iter()
            .any(|inst| matches!(inst, SIRInstruction::Imm(_, val) if !val.mask.is_zero()))
    }) {
        tracing::debug!("[four-state-dual-path] reject label={label} reason=live-unknown-imm");
        return None;
    }

    celox_sir::two_state::canonicalize_unit(&mut fast_sir);
    crate::optimizer::sir::remove_dead_sir_definitions(&mut fast_sir);

    tracing::debug!(
        "[four-state-dual-path] accept label={label} reachable_insts={reachable_insts} mask_ranges={} guard_loads={guard_loads} bool_checks={} flag_gates={}",
        mask_ranges.len(),
        bool_checks.len(),
        flag_gates.len(),
    );

    Some(DualPathPlan {
        guard: DualPathGuard {
            flag_gates,
            mask_ranges,
            bool_checks,
        },
        fast_sir,
    })
}

/// Rewrite constant-RHS `EqWildcard`/`NeWildcard` into explicit two-state
/// `(lhs & compare_mask) ==/!= expected` when the pattern has X/Z wildcard bits.
fn rewrite_wildcard_patterns(unit: &mut ExecutionUnit<RegionedAbsoluteAddr>) {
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
                SIRInstruction::Binary(_, _, BinaryOp::EqWildcard | BinaryOp::NeWildcard, rhs)
                    if imm_patterns.contains_key(rhs)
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
                        // Every bit is a wildcard: always equal (1) / never not-equal (0).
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
