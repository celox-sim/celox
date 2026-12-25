//! Four-state mask propagation and value normalization.

use super::*;

// Known unequal bits dominate X/Z in logical equality. Compute each chunk's
// mismatch before reducing chunks, so an unknown in another chunk cannot hide it.
pub(super) fn equality_chunk_state(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    lv: VReg,
    rv: VReg,
    lm: VReg,
    rm: VReg,
) -> (VReg, VReg) {
    let lm_zero = ctx.vreg_const_value(lm) == Some(0);
    let rm_zero = ctx.vreg_const_value(rm) == Some(0);
    let lv_zero = ctx.vreg_const_value(lv) == Some(0);
    let rv_zero = ctx.vreg_const_value(rv) == Some(0);

    let diff = if lv == rv {
        ctx.alloc_zero_vreg(block)
    } else if rv_zero {
        lv
    } else if lv_zero {
        rv
    } else {
        let diff = ctx.alloc_vreg(SpillDesc::transient());
        block.push(MInst::Xor {
            dst: diff,
            lhs: lv,
            rhs: rv,
        });
        diff
    };

    if lm_zero && rm_zero {
        return (lm, diff);
    }

    let unknown = if rm_zero {
        lm
    } else if lm_zero {
        rm
    } else {
        let unknown = ctx.alloc_vreg(SpillDesc::transient());
        block.push(MInst::Or {
            dst: unknown,
            lhs: lm,
            rhs: rm,
        });
        unknown
    };
    if ctx.vreg_const_value(diff) == Some(0) {
        return (unknown, diff);
    }
    let known = ctx.alloc_vreg(SpillDesc::transient());
    block.push(MInst::BitNot {
        dst: known,
        src: unknown,
    });
    let mismatch = ctx.alloc_vreg(SpillDesc::transient());
    block.push(MInst::And {
        dst: mismatch,
        lhs: diff,
        rhs: known,
    });
    (unknown, mismatch)
}

pub(super) fn equality_result_mask(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    unknown: VReg,
    mismatch: VReg,
    d_width: usize,
) -> VReg {
    if ctx.vreg_const_value(unknown) == Some(0) {
        return unknown;
    }
    if ctx.vreg_const_value(mismatch) == Some(0) {
        return mask_if_unknown(ctx, block, unknown, d_width);
    }
    let zero = ctx.alloc_zero_vreg(block);
    let conservative = mask_if_unknown(ctx, block, unknown, d_width);
    let result = ctx.alloc_vreg(SpillDesc::transient());
    block.push(MInst::Select {
        dst: result,
        cond: mismatch,
        true_val: zero,
        false_val: conservative,
    });
    result
}

pub(super) fn mask_to_width_if_needed(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    value: VReg,
    width: usize,
) -> VReg {
    if width >= 64 {
        return value;
    }
    let full = mask_for_width(width);
    if let Some(constant) = ctx.vreg_const_value(value) {
        if (constant & full) == constant {
            return value;
        }
        let masked = ctx.alloc_vreg(SpillDesc::remat(constant & full));
        block.push(MInst::LoadImm {
            dst: masked,
            value: constant & full,
        });
        return masked;
    }
    if ctx.known_bits.get(&value).copied().unwrap_or(64) <= width {
        return value;
    }
    let masked = ctx.alloc_vreg(SpillDesc::transient());
    ctx.emit_and_imm(block, masked, value, full);
    ctx.known_bits.insert(masked, width);
    masked
}

fn scalar_bitwise(
    ctx: &ISelContext,
    instruction: &SIRInstruction<RegionedAbsoluteAddr>,
) -> Option<(RegisterId, RegisterId, BinaryOp, RegisterId, usize)> {
    let SIRInstruction::Binary(dst, lhs, op, rhs) = *instruction else {
        return None;
    };
    let width = ctx.sir_width(&dst);
    if width > 64 || ctx.sir_width(&lhs) != width || ctx.sir_width(&rhs) != width {
        return None;
    }
    let op = match op {
        BinaryOp::LogicAnd if width == 1 => BinaryOp::And,
        BinaryOp::LogicOr if width == 1 => BinaryOp::Or,
        BinaryOp::And | BinaryOp::Or | BinaryOp::Xor => op,
        _ => return None,
    };
    Some((dst, lhs, op, rhs, width))
}

/// Only maximal scalar trees need expansion. Their children are still lowered
/// normally so other ISel patterns can use their captured SSA values.
pub(super) fn associative_children(
    ctx: &ISelContext,
    block: &BasicBlock<RegionedAbsoluteAddr>,
    definitions: &HashMap<RegisterId, usize>,
) -> HashSet<RegisterId> {
    let mut children = HashSet::default();
    if !ctx.four_state {
        return children;
    }
    for instruction in &block.instructions {
        let Some((_, lhs, op, rhs, width)) = scalar_bitwise(ctx, instruction) else {
            continue;
        };
        for source in [lhs, rhs] {
            if ctx.single_use_registers.contains(&source)
                && let Some(&index) = definitions.get(&source)
                && let Some((_, _, child_op, _, child_width)) =
                    scalar_bitwise(ctx, &block.instructions[index])
                && child_op == op
                && child_width == width
            {
                children.insert(source);
            }
        }
    }
    children
}

pub(super) fn try_lower_associative_binary(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    instruction: &SIRInstruction<RegionedAbsoluteAddr>,
    sir_block: &BasicBlock<RegionedAbsoluteAddr>,
    definitions: &HashMap<RegisterId, usize>,
) -> bool {
    if !ctx.four_state {
        return false;
    }
    let Some((dst, lhs, op, rhs, width)) = scalar_bitwise(ctx, instruction) else {
        return false;
    };
    if ctx.associative_children.contains(&dst)
        || (ctx.const_mask_value(lhs) == Some(0) && ctx.const_mask_value(rhs) == Some(0))
    {
        return false;
    }
    let mut pending = vec![rhs, lhs];
    let mut leaves = Vec::new();
    // Bound extra lowering work even for adversarially large expressions.
    let mut remaining = 16;
    while let Some(source) = pending.pop() {
        if remaining > 0
            && ctx.single_use_registers.contains(&source)
            && let Some(&index) = definitions.get(&source)
            && let Some((_, left, child_op, right, child_width)) =
                scalar_bitwise(ctx, &sir_block.instructions[index])
            && child_op == op
            && child_width == width
        {
            remaining -= 1;
            pending.push(right);
            pending.push(left);
        } else {
            leaves.push(source);
        }
    }
    if leaves.len() < 3 {
        return false;
    }
    let operands: Vec<_> = leaves
        .into_iter()
        .map(|source| {
            let value = ctx.reg_map.get(source);
            let mask = ctx.get_mask(source, block);
            (value, mask)
        })
        .collect();
    let (value, mask) = lower_bitwise_planes(ctx, block, op, &operands, width);
    ctx.reg_map.set(dst, value);
    ctx.set_mask(dst, mask);
    true
}

/// Reduce equal-width associative bitwise operands in four-state logic.
/// AND collects possible ones and OR collects definite ones; both collect
/// unknown inputs separately. Apply dominance once at the root, rather than
/// materializing a normalized mask after every intermediate operation.
/// IEEE 1800-2023 Tables 11-11 through 11-13 include Z as unknown here.
pub(super) fn lower_bitwise_planes(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    operation: BinaryOp,
    operands: &[(VReg, VReg)],
    width: usize,
) -> (VReg, VReg) {
    let join = |ctx: &mut ISelContext,
                block: &mut MBlock,
                (left, lm): (VReg, VReg),
                (right, rm): (VReg, VReg)| {
        let value = ctx.alloc_vreg(SpillDesc::transient());
        let mask = ctx.alloc_vreg(SpillDesc::transient());
        block.push(match operation {
            BinaryOp::And => MInst::And {
                dst: value,
                lhs: left,
                rhs: right,
            },
            BinaryOp::Or => MInst::Or {
                dst: value,
                lhs: left,
                rhs: right,
            },
            BinaryOp::Xor => MInst::Xor {
                dst: value,
                lhs: left,
                rhs: right,
            },
            _ => unreachable!(),
        });
        block.push(MInst::Or {
            dst: mask,
            lhs: lm,
            rhs: rm,
        });
        (value, mask)
    };
    // Binary-carry reduction balances dependency chains while keeping only
    // logarithmically many partial results live, rather than all operands.
    let mut levels: Vec<Option<(VReg, VReg)>> = Vec::new();
    for &(value, mask) in operands {
        let term = match operation {
            BinaryOp::And => {
                let possible = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::Or {
                    dst: possible,
                    lhs: value,
                    rhs: mask,
                });
                possible
            }
            BinaryOp::Or => {
                let known = ctx.alloc_vreg(SpillDesc::transient());
                let definite = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::BitNot {
                    dst: known,
                    src: mask,
                });
                block.push(MInst::And {
                    dst: definite,
                    lhs: value,
                    rhs: known,
                });
                definite
            }
            BinaryOp::Xor => value,
            _ => unreachable!(),
        };
        let mut pair = (term, mask);
        let mut level = 0;
        while level < levels.len() {
            let Some(previous) = levels[level].take() else {
                break;
            };
            pair = join(ctx, block, previous, pair);
            level += 1;
        }
        if level == levels.len() {
            levels.push(Some(pair));
        } else {
            levels[level] = Some(pair);
        }
    }
    let mut combined = None;
    for part in levels.into_iter().flatten() {
        combined = Some(match combined {
            None => part,
            Some(previous) => join(ctx, block, part, previous),
        });
    }
    let (combined, unknown) = combined.expect("a bitwise reduction has operands");
    let (value, mask) = match operation {
        BinaryOp::And => {
            let mask = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::And {
                dst: mask,
                lhs: combined,
                rhs: unknown,
            });
            (combined, mask)
        }
        BinaryOp::Or => {
            let value = ctx.alloc_vreg(SpillDesc::transient());
            let no_one = ctx.alloc_vreg(SpillDesc::transient());
            let mask = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Or {
                dst: value,
                lhs: combined,
                rhs: unknown,
            });
            block.push(MInst::BitNot {
                dst: no_one,
                src: combined,
            });
            block.push(MInst::And {
                dst: mask,
                lhs: no_one,
                rhs: unknown,
            });
            (value, mask)
        }
        BinaryOp::Xor => {
            let value = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Or {
                dst: value,
                lhs: combined,
                rhs: unknown,
            });
            (value, unknown)
        }
        _ => unreachable!(),
    };
    let (value, mask) = if width < 64 {
        let bounded_value = ctx.alloc_vreg(SpillDesc::transient());
        let bounded_mask = ctx.alloc_vreg(SpillDesc::transient());
        ctx.emit_and_imm(block, bounded_value, value, mask_for_width(width));
        ctx.emit_and_imm(block, bounded_mask, mask, mask_for_width(width));
        (bounded_value, bounded_mask)
    } else {
        (value, mask)
    };
    ctx.known_bits.insert(value, width);
    ctx.known_bits.insert(mask, width);
    (value, mask)
}

/// Compute result mask for a binary operation.
///
/// Mask formulas (from IEEE 1800 / Cranelift backend):
/// - AND: m = (lm & rm) | (lm & rv) | (rm & lv)  ... but dominant-0 cancels X
///   Simplified: any X bit where the other operand's corresponding bit is not
///   definite-0 propagates as X. If the other bit is definite-0, AND = 0 regardless.
///   Formula: res_m = (lm | rm) & ~(~lv & ~lm) & ~(~rv & ~rm)
///   equivalently: res_m = (lm & rm) | (lm & rv) | (rm & lv)
/// - OR:  dual of AND — dominant-1 cancels X
///   res_m = (lm & rm) | (lm & ~rv) | (rm & ~lv)
/// - XOR: res_m = lm | rm
/// - Shift: if shift amount has X → all-X; else shift mask normally
/// - Arithmetic (Add/Sub/Mul/Div/Rem): any X → all-X; Div/Rem by zero → all-X
/// - Equality: known mismatch → definite result; otherwise any X → result X
/// - Ordered comparison: any X → result X (1-bit mask)
/// - LogicAnd: dominant-false (v|m==0) → mask=0; else if any X → mask=all-X
/// - LogicOr: dominant-true (v&~m!=0) → mask=0; else if any X → mask=all-X
pub(super) fn lower_binary_mask(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    op: &BinaryOp,
    lv: VReg,
    rv: VReg,
    lm: VReg,
    rm: VReg,
    d_width: usize,
) -> VReg {
    let lm_c = ctx.vreg_const_value(lm);
    let rm_c = ctx.vreg_const_value(rm);
    let lv_c = ctx.vreg_const_value(lv);
    let rv_c = ctx.vreg_const_value(rv);
    let full_mask = mask_for_width(d_width);

    match op {
        BinaryOp::Eq | BinaryOp::Ne => {
            let (unknown, mismatch) = equality_chunk_state(ctx, block, lv, rv, lm, rm);
            equality_result_mask(ctx, block, unknown, mismatch, d_width)
        }
        BinaryOp::And => {
            // res_m = (lm & rm) | (lm & rv) | (rm & lv)
            if rm_c == Some(0) {
                if lm_c == Some(0) {
                    return rm;
                }
                if let Some(c) = rv_c {
                    let eff = c & full_mask;
                    if eff == 0 {
                        return rm;
                    }
                    if eff == full_mask {
                        return mask_to_width_if_needed(ctx, block, lm, d_width);
                    }
                    let res = ctx.alloc_vreg(SpillDesc::transient());
                    ctx.emit_and_imm(block, res, lm, eff);
                    ctx.known_bits.insert(res, d_width);
                    return res;
                }
                let res = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::And {
                    dst: res,
                    lhs: lm,
                    rhs: rv,
                });
                return mask_to_width_if_needed(ctx, block, res, d_width);
            }
            if lm_c == Some(0) {
                if let Some(c) = lv_c {
                    let eff = c & full_mask;
                    if eff == 0 {
                        return lm;
                    }
                    if eff == full_mask {
                        return mask_to_width_if_needed(ctx, block, rm, d_width);
                    }
                    let res = ctx.alloc_vreg(SpillDesc::transient());
                    ctx.emit_and_imm(block, res, rm, eff);
                    ctx.known_bits.insert(res, d_width);
                    return res;
                }
                let res = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::And {
                    dst: res,
                    lhs: rm,
                    rhs: lv,
                });
                return mask_to_width_if_needed(ctx, block, res, d_width);
            }
            let t1 = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::And {
                dst: t1,
                lhs: lm,
                rhs: rm,
            });
            let t2 = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::And {
                dst: t2,
                lhs: lm,
                rhs: rv,
            });
            let t3 = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::And {
                dst: t3,
                lhs: rm,
                rhs: lv,
            });
            let t4 = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Or {
                dst: t4,
                lhs: t1,
                rhs: t2,
            });
            let res = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Or {
                dst: res,
                lhs: t4,
                rhs: t3,
            });
            mask_to_width_if_needed(ctx, block, res, d_width)
        }
        BinaryOp::Or => {
            // res_m = (lm & rm) | (lm & ~rv) | (rm & ~lv)
            if rm_c == Some(0) {
                if lm_c == Some(0) {
                    return rm;
                }
                if let Some(c) = rv_c {
                    let eff = (!c) & full_mask;
                    if eff == 0 {
                        return rm;
                    }
                    if eff == full_mask {
                        return mask_to_width_if_needed(ctx, block, lm, d_width);
                    }
                    let res = ctx.alloc_vreg(SpillDesc::transient());
                    ctx.emit_and_imm(block, res, lm, eff);
                    ctx.known_bits.insert(res, d_width);
                    return res;
                }
                let not_rv = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::BitNot {
                    dst: not_rv,
                    src: rv,
                });
                let res = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::And {
                    dst: res,
                    lhs: lm,
                    rhs: not_rv,
                });
                return mask_to_width_if_needed(ctx, block, res, d_width);
            }
            if lm_c == Some(0) {
                if let Some(c) = lv_c {
                    let eff = (!c) & full_mask;
                    if eff == 0 {
                        return lm;
                    }
                    if eff == full_mask {
                        return mask_to_width_if_needed(ctx, block, rm, d_width);
                    }
                    let res = ctx.alloc_vreg(SpillDesc::transient());
                    ctx.emit_and_imm(block, res, rm, eff);
                    ctx.known_bits.insert(res, d_width);
                    return res;
                }
                let not_lv = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::BitNot {
                    dst: not_lv,
                    src: lv,
                });
                let res = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::And {
                    dst: res,
                    lhs: rm,
                    rhs: not_lv,
                });
                return mask_to_width_if_needed(ctx, block, res, d_width);
            }
            let t1 = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::And {
                dst: t1,
                lhs: lm,
                rhs: rm,
            });
            let not_rv = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::BitNot {
                dst: not_rv,
                src: rv,
            });
            let t2 = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::And {
                dst: t2,
                lhs: lm,
                rhs: not_rv,
            });
            let not_lv = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::BitNot {
                dst: not_lv,
                src: lv,
            });
            let t3 = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::And {
                dst: t3,
                lhs: rm,
                rhs: not_lv,
            });
            let t4 = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Or {
                dst: t4,
                lhs: t1,
                rhs: t2,
            });
            let res = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Or {
                dst: res,
                lhs: t4,
                rhs: t3,
            });
            mask_to_width_if_needed(ctx, block, res, d_width)
        }
        BinaryOp::Xor => {
            // res_m = lm | rm
            if rm_c == Some(0) {
                return mask_to_width_if_needed(ctx, block, lm, d_width);
            }
            if lm_c == Some(0) {
                return mask_to_width_if_needed(ctx, block, rm, d_width);
            }
            let res = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Or {
                dst: res,
                lhs: lm,
                rhs: rm,
            });
            mask_to_width_if_needed(ctx, block, res, d_width)
        }
        BinaryOp::Shl | BinaryOp::Shr | BinaryOp::Sar => {
            // If shift amount is known 2-state, skip dynamic X-in-shift-amount check.
            if rm_c == Some(0) {
                if lm_c == Some(0) {
                    return lm;
                }
                if let Some(shift_amt) = rv_c {
                    let shifted_m = match op {
                        BinaryOp::Shl => {
                            if shift_amt >= d_width as u64 || shift_amt >= 64 {
                                return rm;
                            }
                            if shift_amt == 0 {
                                lm
                            } else {
                                let dst = ctx.alloc_vreg(SpillDesc::transient());
                                block.push(MInst::ShlImm {
                                    dst,
                                    src: lm,
                                    imm: shift_amt as u8,
                                });
                                dst
                            }
                        }
                        BinaryOp::Shr => {
                            if shift_amt >= 64 {
                                return rm;
                            }
                            if shift_amt == 0 {
                                lm
                            } else {
                                let dst = ctx.alloc_vreg(SpillDesc::transient());
                                block.push(MInst::ShrImm {
                                    dst,
                                    src: lm,
                                    imm: shift_amt as u8,
                                });
                                dst
                            }
                        }
                        BinaryOp::Sar => {
                            if shift_amt == 0 {
                                lm
                            } else {
                                let dst = ctx.alloc_vreg(SpillDesc::transient());
                                block.push(MInst::SarImm {
                                    dst,
                                    src: lm,
                                    imm: shift_amt.min(63) as u8,
                                });
                                dst
                            }
                        }
                        _ => unreachable!(),
                    };
                    return mask_to_width_if_needed(ctx, block, shifted_m, d_width);
                }
                let shifted_m = ctx.alloc_vreg(SpillDesc::transient());
                match op {
                    BinaryOp::Shl => block.push(MInst::Shl {
                        dst: shifted_m,
                        lhs: lm,
                        rhs: rv,
                    }),
                    BinaryOp::Shr => block.push(MInst::Shr {
                        dst: shifted_m,
                        lhs: lm,
                        rhs: rv,
                    }),
                    BinaryOp::Sar => block.push(MInst::Sar {
                        dst: shifted_m,
                        lhs: lm,
                        rhs: rv,
                    }),
                    _ => unreachable!(),
                }
                return mask_to_width_if_needed(ctx, block, shifted_m, d_width);
            }
            if lm_c == Some(0) {
                return mask_if_unknown(ctx, block, rm, d_width);
            }
            // If shift amount has X → all-X; else shift mask by same amount
            let zero = ctx.alloc_zero_vreg(block);
            let has_x = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Cmp {
                dst: has_x,
                lhs: rm,
                rhs: zero,
                kind: CmpKind::Ne,
            });
            // Shift mask by value
            let shifted_m = ctx.alloc_vreg(SpillDesc::transient());
            match op {
                BinaryOp::Shl => block.push(MInst::Shl {
                    dst: shifted_m,
                    lhs: lm,
                    rhs: rv,
                }),
                BinaryOp::Shr => block.push(MInst::Shr {
                    dst: shifted_m,
                    lhs: lm,
                    rhs: rv,
                }),
                BinaryOp::Sar => block.push(MInst::Sar {
                    dst: shifted_m,
                    lhs: lm,
                    rhs: rv,
                }),
                _ => unreachable!(),
            }
            let all_x = ctx.alloc_vreg(SpillDesc::remat(u64::MAX));
            block.push(MInst::LoadImm {
                dst: all_x,
                value: u64::MAX,
            });
            let raw = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Select {
                dst: raw,
                cond: has_x,
                true_val: all_x,
                false_val: shifted_m,
            });
            mask_to_width_if_needed(ctx, block, raw, d_width)
        }
        BinaryOp::LogicAnd => {
            // Dominant false: if either operand is definite false (v|m == 0) → mask=0
            // else if any X → mask = all-X
            if rm_c == Some(0) {
                if lm_c == Some(0) || rv_c == Some(0) {
                    return rm;
                }
                let conservative = mask_if_unknown(ctx, block, lm, d_width);
                if rv_c.is_some() {
                    return conservative;
                }
                let res = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::Select {
                    dst: res,
                    cond: rv,
                    true_val: conservative,
                    false_val: rm,
                });
                return res;
            }
            if lm_c == Some(0) {
                if lv_c == Some(0) {
                    return lm;
                }
                let conservative = mask_if_unknown(ctx, block, rm, d_width);
                if lv_c.is_some() {
                    return conservative;
                }
                let res = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::Select {
                    dst: res,
                    cond: lv,
                    true_val: conservative,
                    false_val: lm,
                });
                return res;
            }
            let zero = ctx.alloc_zero_vreg(block);
            let l_vm = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Or {
                dst: l_vm,
                lhs: lv,
                rhs: lm,
            });
            let r_vm = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Or {
                dst: r_vm,
                lhs: rv,
                rhs: rm,
            });
            let l_def_false = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Cmp {
                dst: l_def_false,
                lhs: l_vm,
                rhs: zero,
                kind: CmpKind::Eq,
            });
            let r_def_false = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Cmp {
                dst: r_def_false,
                lhs: r_vm,
                rhs: zero,
                kind: CmpKind::Eq,
            });
            let either_false = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Or {
                dst: either_false,
                lhs: l_def_false,
                rhs: r_def_false,
            });
            // any X?
            let l_has_x = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Cmp {
                dst: l_has_x,
                lhs: lm,
                rhs: zero,
                kind: CmpKind::Ne,
            });
            let r_has_x = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Cmp {
                dst: r_has_x,
                lhs: rm,
                rhs: zero,
                kind: CmpKind::Ne,
            });
            let any_x = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Or {
                dst: any_x,
                lhs: l_has_x,
                rhs: r_has_x,
            });
            let all_ones = ctx.alloc_vreg(SpillDesc::remat(full_mask));
            block.push(MInst::LoadImm {
                dst: all_ones,
                value: full_mask,
            });
            let conservative = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Select {
                dst: conservative,
                cond: any_x,
                true_val: all_ones,
                false_val: zero,
            });
            let res = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Select {
                dst: res,
                cond: either_false,
                true_val: zero,
                false_val: conservative,
            });
            res
        }
        BinaryOp::LogicOr => {
            // Dominant true: if either operand is definite true → mask=0
            if rm_c == Some(0) {
                if lm_c == Some(0) || rv_c.is_some_and(|v| v != 0) {
                    return rm;
                }
                let not_lm = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::BitNot {
                    dst: not_lm,
                    src: lm,
                });
                let l_def_v = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::And {
                    dst: l_def_v,
                    lhs: lv,
                    rhs: not_lm,
                });
                let either_true_bits = if rv_c == Some(0) {
                    l_def_v
                } else {
                    let combined = ctx.alloc_vreg(SpillDesc::transient());
                    block.push(MInst::Or {
                        dst: combined,
                        lhs: l_def_v,
                        rhs: rv,
                    });
                    combined
                };
                let conservative = mask_if_unknown(ctx, block, lm, d_width);
                let res = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::Select {
                    dst: res,
                    cond: either_true_bits,
                    true_val: rm,
                    false_val: conservative,
                });
                return res;
            }
            if lm_c == Some(0) {
                if lv_c.is_some_and(|v| v != 0) {
                    return lm;
                }
                let not_rm = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::BitNot {
                    dst: not_rm,
                    src: rm,
                });
                let r_def_v = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::And {
                    dst: r_def_v,
                    lhs: rv,
                    rhs: not_rm,
                });
                let either_true_bits = if lv_c == Some(0) {
                    r_def_v
                } else {
                    let combined = ctx.alloc_vreg(SpillDesc::transient());
                    block.push(MInst::Or {
                        dst: combined,
                        lhs: r_def_v,
                        rhs: lv,
                    });
                    combined
                };
                let conservative = mask_if_unknown(ctx, block, rm, d_width);
                let res = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::Select {
                    dst: res,
                    cond: either_true_bits,
                    true_val: lm,
                    false_val: conservative,
                });
                return res;
            }
            let zero = ctx.alloc_zero_vreg(block);
            let not_lm = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::BitNot {
                dst: not_lm,
                src: lm,
            });
            let l_def_v = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::And {
                dst: l_def_v,
                lhs: lv,
                rhs: not_lm,
            });
            let not_rm = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::BitNot {
                dst: not_rm,
                src: rm,
            });
            let r_def_v = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::And {
                dst: r_def_v,
                lhs: rv,
                rhs: not_rm,
            });
            let l_def_true = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Cmp {
                dst: l_def_true,
                lhs: l_def_v,
                rhs: zero,
                kind: CmpKind::Ne,
            });
            let r_def_true = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Cmp {
                dst: r_def_true,
                lhs: r_def_v,
                rhs: zero,
                kind: CmpKind::Ne,
            });
            let either_true = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Or {
                dst: either_true,
                lhs: l_def_true,
                rhs: r_def_true,
            });
            let l_has_x = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Cmp {
                dst: l_has_x,
                lhs: lm,
                rhs: zero,
                kind: CmpKind::Ne,
            });
            let r_has_x = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Cmp {
                dst: r_has_x,
                lhs: rm,
                rhs: zero,
                kind: CmpKind::Ne,
            });
            let any_x = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Or {
                dst: any_x,
                lhs: l_has_x,
                rhs: r_has_x,
            });
            let all_ones = ctx.alloc_vreg(SpillDesc::remat(full_mask));
            block.push(MInst::LoadImm {
                dst: all_ones,
                value: full_mask,
            });
            let conservative = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Select {
                dst: conservative,
                cond: any_x,
                true_val: all_ones,
                false_val: zero,
            });
            let res = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Select {
                dst: res,
                cond: either_true,
                true_val: zero,
                false_val: conservative,
            });
            res
        }
        BinaryOp::EqWildcard | BinaryOp::NeWildcard => {
            // Wildcard mask is handled inline in the Binary handler;
            // this arm should never be reached.
            unreachable!("wildcard mask is computed inline, not via lower_binary_mask")
        }
        // A two-state unit may still carry temporary masks. Only a
        // four-state simulation introduces X for a known zero divisor.
        BinaryOp::DivU | BinaryOp::DivS | BinaryOp::RemU | BinaryOp::RemS
            if ctx.layout.four_state =>
        {
            if rm_c == Some(0) && rv_c.is_some_and(|v| v != 0) {
                return conservative_mask(ctx, block, lm, rm, d_width);
            }
            // IEEE 1800-2023 11.4.3: a zero divisor also produces all X.
            let zero_divisor = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::CmpImm {
                dst: zero_divisor,
                lhs: rv,
                imm: 0,
                kind: CmpKind::Eq,
            });
            let invalid_rhs = if rm_c == Some(0) {
                zero_divisor
            } else {
                let invalid_rhs = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::Or {
                    dst: invalid_rhs,
                    lhs: rm,
                    rhs: zero_divisor,
                });
                invalid_rhs
            };
            conservative_mask(ctx, block, lm, invalid_rhs, d_width)
        }
        _ => {
            // Conservative: any X in either operand → all-X result
            // Covers: Add, Sub, Mul, ordered comparisons (Lt/Le/Gt/Ge)
            conservative_mask(ctx, block, lm, rm, d_width)
        }
    }
}

/// Compute result mask for a unary operation.
pub(super) fn lower_unary_mask(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    op: &UnaryOp,
    src_v: VReg,
    src_m: VReg,
    d_width: usize,
    src_width: usize,
) -> VReg {
    match op {
        UnaryOp::Float { .. } | UnaryOp::ToPlanes | UnaryOp::FromPlanes => {
            unreachable!("float and plane operations are lowered before integer operations")
        }
        UnaryOp::ToTwoState => {
            let zero = ctx.alloc_vreg(SpillDesc::remat(0));
            block.push(MInst::LoadImm {
                dst: zero,
                value: 0,
            });
            zero
        }
        UnaryOp::Ident => {
            // Mask passes through but must be zero-extended for widening.
            // When src is narrower than dst, upper bits should be 0 (definite 0).
            let effective_width = src_width.min(d_width);
            if effective_width < 64 {
                let masked = ctx.alloc_vreg(SpillDesc::transient());
                ctx.emit_and_imm(block, masked, src_m, mask_for_width(effective_width));
                masked
            } else {
                src_m
            }
        }
        UnaryOp::BitNot => {
            // ~X = X, mask passes through
            if d_width < 64 {
                let masked = ctx.alloc_vreg(SpillDesc::transient());
                ctx.emit_and_imm(block, masked, src_m, mask_for_width(d_width));
                masked
            } else {
                src_m
            }
        }
        UnaryOp::Minus
        | UnaryOp::PopCount
        | UnaryOp::CountLeadingZeros
        | UnaryOp::CountTrailingZeros => {
            // Conservative: any X → all-X
            let zero = ctx.alloc_vreg(SpillDesc::remat(0));
            block.push(MInst::LoadImm {
                dst: zero,
                value: 0,
            });
            let has_x = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Cmp {
                dst: has_x,
                lhs: src_m,
                rhs: zero,
                kind: CmpKind::Ne,
            });
            let all_ones = ctx.alloc_vreg(SpillDesc::remat(mask_for_width(d_width)));
            block.push(MInst::LoadImm {
                dst: all_ones,
                value: mask_for_width(d_width),
            });
            let res = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Select {
                dst: res,
                cond: has_x,
                true_val: all_ones,
                false_val: zero,
            });
            res
        }
        UnaryOp::And => {
            // Reduction AND: dominant-0. If any definite 0 → result definite (mask=0).
            // definite_zeros = ~src_v & ~src_m (bits that are definitely 0)
            let zero = ctx.alloc_vreg(SpillDesc::remat(0));
            block.push(MInst::LoadImm {
                dst: zero,
                value: 0,
            });
            let not_v = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::BitNot {
                dst: not_v,
                src: src_v,
            });
            let not_m = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::BitNot {
                dst: not_m,
                src: src_m,
            });
            let def_zeros = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::And {
                dst: def_zeros,
                lhs: not_v,
                rhs: not_m,
            });
            // Mask to src_width
            let def_zeros_masked = if src_width < 64 {
                let m = ctx.alloc_vreg(SpillDesc::transient());
                ctx.emit_and_imm(block, m, def_zeros, mask_for_width(src_width));
                m
            } else {
                def_zeros
            };
            let has_def_zero = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Cmp {
                dst: has_def_zero,
                lhs: def_zeros_masked,
                rhs: zero,
                kind: CmpKind::Ne,
            });
            let has_x = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Cmp {
                dst: has_x,
                lhs: src_m,
                rhs: zero,
                kind: CmpKind::Ne,
            });
            // If definite 0 → mask=0; else if X → mask=1; else mask=0
            let x_mask = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Select {
                dst: x_mask,
                cond: has_x,
                true_val: has_x,
                false_val: zero,
            });
            let res = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Select {
                dst: res,
                cond: has_def_zero,
                true_val: zero,
                false_val: x_mask,
            });
            res
        }
        UnaryOp::LogicNot | UnaryOp::Or => {
            // Reduction OR: dominant-1. If any definite 1 → result definite (mask=0).
            // definite_ones = src_v & ~src_m (bits that are definitely 1)
            let zero = ctx.alloc_vreg(SpillDesc::remat(0));
            block.push(MInst::LoadImm {
                dst: zero,
                value: 0,
            });
            let not_m = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::BitNot {
                dst: not_m,
                src: src_m,
            });
            let def_ones = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::And {
                dst: def_ones,
                lhs: src_v,
                rhs: not_m,
            });
            let has_def_one = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Cmp {
                dst: has_def_one,
                lhs: def_ones,
                rhs: zero,
                kind: CmpKind::Ne,
            });
            let has_x = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Cmp {
                dst: has_x,
                lhs: src_m,
                rhs: zero,
                kind: CmpKind::Ne,
            });
            let x_mask = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Select {
                dst: x_mask,
                cond: has_x,
                true_val: has_x,
                false_val: zero,
            });
            let res = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Select {
                dst: res,
                cond: has_def_one,
                true_val: zero,
                false_val: x_mask,
            });
            res
        }
        UnaryOp::Xor => {
            // Reduction XOR: any X → result X
            let zero = ctx.alloc_vreg(SpillDesc::remat(0));
            block.push(MInst::LoadImm {
                dst: zero,
                value: 0,
            });
            let has_x = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Cmp {
                dst: has_x,
                lhs: src_m,
                rhs: zero,
                kind: CmpKind::Ne,
            });
            has_x
        }
    }
}

/// Conservative mask: if either operand has any X bits, result is all-X.
fn conservative_mask(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    lm: VReg,
    rm: VReg,
    d_width: usize,
) -> VReg {
    let lm_zero = ctx.vreg_const_value(lm) == Some(0);
    let rm_zero = ctx.vreg_const_value(rm) == Some(0);
    if lm_zero && rm_zero {
        return lm;
    }
    let unknown = if rm_zero {
        lm
    } else if lm_zero {
        rm
    } else {
        let unknown = ctx.alloc_vreg(SpillDesc::transient());
        block.push(MInst::Or {
            dst: unknown,
            lhs: lm,
            rhs: rm,
        });
        unknown
    };
    mask_if_unknown(ctx, block, unknown, d_width)
}

// Select tests the whole word for nonzero. A one-bit mask can use
// the comparison result directly, including for unknown high bits.
fn mask_if_unknown(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    unknown: VReg,
    d_width: usize,
) -> VReg {
    if ctx.vreg_const_value(unknown) == Some(0) {
        return unknown;
    }
    if d_width == 1 {
        let mask = ctx.alloc_vreg(SpillDesc::transient());
        block.push(MInst::CmpImm {
            dst: mask,
            lhs: unknown,
            imm: 0,
            kind: CmpKind::Ne,
        });
        ctx.known_bits.insert(mask, 1);
        return mask;
    }
    let zero = ctx.alloc_zero_vreg(block);
    let all_ones = ctx.alloc_vreg(SpillDesc::remat(mask_for_width(d_width)));
    block.push(MInst::LoadImm {
        dst: all_ones,
        value: mask_for_width(d_width),
    });
    let res = ctx.alloc_vreg(SpillDesc::transient());
    block.push(MInst::Select {
        dst: res,
        cond: unknown,
        true_val: all_ones,
        false_val: zero,
    });
    res
}

// Preserve shifted Z bits. Only an X/Z in the count forces an all-X payload.
pub(super) fn finish_shift_value(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    dst: RegisterId,
    rhs: RegisterId,
) {
    if ctx.is_mask_known_zero(rhs) {
        return;
    }
    let masks = get_wide_mask_chunks(
        ctx,
        block,
        &rhs,
        ISelContext::num_chunks(ctx.sir_width(&rhs)),
    );
    let has_unknown = any_chunk_has_x(ctx, block, &masks);
    if ctx.vreg_const_value(has_unknown) == Some(0) {
        return;
    }
    let chunks = ctx
        .wide_regs
        .get(&dst)
        .cloned()
        .unwrap_or_else(|| vec![(ctx.reg_map.get(dst), ctx.sir_width(&dst))]);
    let mut result = Vec::with_capacity(chunks.len());
    for (value, width) in chunks {
        let all_x = ctx.alloc_vreg(SpillDesc::remat(mask_for_width(width)));
        block.push(MInst::LoadImm {
            dst: all_x,
            value: mask_for_width(width),
        });
        let selected = ctx.alloc_vreg(SpillDesc::transient());
        block.push(MInst::Select {
            dst: selected,
            cond: has_unknown,
            true_val: all_x,
            false_val: value,
        });
        result.push((selected, width));
    }
    if ctx.sir_width(&dst) > 64 {
        ctx.set_wide_chunks(dst, result);
    } else {
        ctx.reg_map.set(dst, result[0].0);
    }
}

/// Normalize wide 4-state value: operations produce X (v=1,m=1), never Z.
/// For each chunk, computes `v_chunk |= m_chunk`.
pub(super) fn normalize_wide_value(ctx: &mut ISelContext, block: &mut MBlock, dst: RegisterId) {
    if ctx.sir_width(&dst) <= 64 {
        // A comparison of wide operands can have just a scalar mask.
        let Some(mask) = ctx.mask_map.map[dst.0] else {
            ctx.wide_regs.remove(&dst);
            ctx.wide_masks.remove(&dst);
            return;
        };
        if ctx.vreg_const_value(mask) == Some(0) {
            ctx.wide_regs.remove(&dst);
            ctx.wide_masks.remove(&dst);
            return;
        }
        let value = ctx.reg_map.get(dst);
        let normalized = ctx.alloc_vreg(SpillDesc::transient());
        block.push(MInst::Or {
            dst: normalized,
            lhs: value,
            rhs: mask,
        });
        ctx.reg_map.set(dst, normalized);
        ctx.wide_regs.remove(&dst);
        ctx.wide_masks.remove(&dst);
        return;
    }

    let Some(mask_chunks) = ctx.wide_masks.get(&dst).cloned() else {
        return;
    };
    if let Some(val_chunks) = ctx.wide_regs.get(&dst).cloned() {
        let mut changed = false;
        let mut new_chunks = Vec::with_capacity(val_chunks.len());
        for (i, &(vc, width)) in val_chunks.iter().enumerate() {
            if let Some(&(mc, _)) = mask_chunks.get(i)
                && ctx.vreg_const_value(mc) != Some(0)
            {
                let normed = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::Or {
                    dst: normed,
                    lhs: vc,
                    rhs: mc,
                });
                new_chunks.push((normed, width));
                changed = true;
            } else {
                new_chunks.push((vc, width));
            }
        }
        if changed {
            ctx.set_wide_chunks(dst, new_chunks);
        }
    }
}

/// Collapse unknown source bits to zero for an explicit four-state to
/// two-state conversion, then clear every destination mask chunk.
pub(super) fn lower_wide_to_two_state(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    dst: RegisterId,
    src: RegisterId,
    d_width: usize,
    src_width: usize,
) {
    if ctx.is_mask_known_zero(src) {
        return;
    }
    let source_masks =
        get_wide_mask_chunks(ctx, block, &src, ISelContext::num_chunks(src_width).max(1));
    let values = ctx.get_wide_chunks(&dst, block);
    let n_dst = ISelContext::num_chunks(d_width).max(1);
    let mut cleared_chunks = Vec::with_capacity(n_dst);

    for index in 0..n_dst {
        let value = ctx.wide_chunk_or_zero(&values, index, block);
        let chunk_width = (d_width - index * 64).min(64);
        let Some(source_mask) = source_masks
            .get(index)
            .copied()
            .filter(|&m| ctx.vreg_const_value(m) != Some(0))
        else {
            cleared_chunks.push((value, chunk_width));
            continue;
        };
        let defined = ctx.alloc_vreg(SpillDesc::transient());
        block.push(MInst::BitNot {
            dst: defined,
            src: source_mask,
        });
        let cleared = ctx.alloc_vreg(SpillDesc::transient());
        block.push(MInst::And {
            dst: cleared,
            lhs: value,
            rhs: defined,
        });
        cleared_chunks.push((cleared, chunk_width));
    }

    ctx.set_wide_chunks(dst, cleared_chunks);
}

// ────────────────────────────────────────────────────────────────
// Wide (>64-bit) 4-state mask computation
// ────────────────────────────────────────────────────────────────

/// Helper: get wide mask chunks for a register, or create zero chunks.
pub(super) fn get_wide_mask_chunks(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    reg: &RegisterId,
    n_chunks: usize,
) -> Vec<VReg> {
    if let Some(mchunks) = ctx.wide_masks.get(reg).cloned() {
        let mut result: Vec<VReg> = mchunks.iter().map(|c| c.0).collect();
        while result.len() < n_chunks {
            let z = ctx.alloc_vreg(SpillDesc::remat(0));
            block.push(MInst::LoadImm { dst: z, value: 0 });
            result.push(z);
        }
        result
    } else {
        // Use scalar mask if available
        let scalar_m = ctx.mask_map.map.get(reg.0).copied().flatten();
        let mut result = Vec::with_capacity(n_chunks);
        if let Some(m) = scalar_m {
            result.push(m);
        } else {
            let z = ctx.alloc_vreg(SpillDesc::remat(0));
            block.push(MInst::LoadImm { dst: z, value: 0 });
            result.push(z);
        }
        for _ in 1..n_chunks {
            let z = ctx.alloc_vreg(SpillDesc::remat(0));
            block.push(MInst::LoadImm { dst: z, value: 0 });
            result.push(z);
        }
        result
    }
}

/// Slice the four-state mask in exactly the same bit positions as the value.
/// Keeping this separate from value selection avoids the static-load shortcut
/// silently leaving a destination mask undefined.
pub(super) fn lower_slice_mask(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    dst: RegisterId,
    src: RegisterId,
    bit_offset: usize,
    width: usize,
) {
    if ctx.is_mask_known_zero(src) {
        ctx.set_zero_mask(dst);
        return;
    }
    let src_width = ctx.sir_width(&src);
    let n_src = ISelContext::num_chunks(src_width).max(1);
    let src_chunks = get_wide_mask_chunks(ctx, block, &src, n_src);
    let n_dst = ISelContext::num_chunks(width).max(1);
    let mut dst_chunks = Vec::with_capacity(n_dst);

    for dst_index in 0..n_dst {
        let absolute_bit = bit_offset + dst_index * 64;
        let src_index = absolute_bit / 64;
        let intra_bit = absolute_bit % 64;
        let chunk_width = (width - dst_index * 64).min(64);

        let low = src_chunks
            .get(src_index)
            .copied()
            .filter(|&v| ctx.vreg_const_value(v) != Some(0));
        let high = if intra_bit != 0 && intra_bit + chunk_width > 64 {
            src_chunks
                .get(src_index + 1)
                .copied()
                .filter(|&v| ctx.vreg_const_value(v) != Some(0))
        } else {
            None
        };

        let masked = match (low, high) {
            (None, None) => ctx.alloc_zero_vreg(block),
            (Some(low), None) => {
                let shifted = if intra_bit == 0 {
                    low
                } else {
                    let shifted_low = ctx.alloc_vreg(SpillDesc::transient());
                    block.push(MInst::ShrImm {
                        dst: shifted_low,
                        src: low,
                        imm: intra_bit as u8,
                    });
                    ctx.known_bits.insert(shifted_low, 64 - intra_bit);
                    shifted_low
                };
                mask_to_width_if_needed(ctx, block, shifted, chunk_width)
            }
            (None, Some(high)) => {
                let shifted_high = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::ShlImm {
                    dst: shifted_high,
                    src: high,
                    imm: (64 - intra_bit) as u8,
                });
                mask_to_width_if_needed(ctx, block, shifted_high, chunk_width)
            }
            (Some(low), Some(high)) => {
                let shifted_low = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::ShrImm {
                    dst: shifted_low,
                    src: low,
                    imm: intra_bit as u8,
                });
                let shifted_high = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::ShlImm {
                    dst: shifted_high,
                    src: high,
                    imm: (64 - intra_bit) as u8,
                });
                let combined = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::Or {
                    dst: combined,
                    lhs: shifted_low,
                    rhs: shifted_high,
                });
                mask_to_width_if_needed(ctx, block, combined, chunk_width)
            }
        };
        dst_chunks.push((masked, chunk_width));
    }

    ctx.set_mask(dst, dst_chunks[0].0);
    if width > 64 {
        ctx.wide_masks.insert(dst, dst_chunks);
    }
}

/// Check if any chunk has X bits (OR-reduce all mask chunks).
pub(super) fn any_chunk_has_x(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    mask_chunks: &[VReg],
) -> VReg {
    let mut combined: Option<VReg> = None;
    for &mc in mask_chunks {
        if ctx.vreg_const_value(mc) == Some(0) {
            continue;
        }
        combined = Some(match combined {
            None => mc,
            Some(prev) => {
                let t = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::Or {
                    dst: t,
                    lhs: prev,
                    rhs: mc,
                });
                t
            }
        });
    }
    let Some(combined) = combined else {
        return ctx.alloc_zero_vreg(block);
    };
    let has_x = ctx.alloc_vreg(SpillDesc::transient());
    block.push(MInst::CmpImm {
        dst: has_x,
        lhs: combined,
        imm: 0,
        kind: CmpKind::Ne,
    });
    ctx.known_bits.insert(has_x, 1);
    has_x
}

/// Compute wide mask for unary operations.
pub(super) fn lower_wide_unary_mask(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    dst: RegisterId,
    op: &UnaryOp,
    src: RegisterId,
    d_width: usize,
    src_width: usize,
) {
    let n_src = ISelContext::num_chunks(src_width);
    let sm_chunks = get_wide_mask_chunks(ctx, block, &src, n_src);

    match op {
        UnaryOp::Float { .. } | UnaryOp::ToPlanes | UnaryOp::FromPlanes => {
            unreachable!("float and plane operations are lowered before integer operations")
        }
        UnaryOp::ToTwoState => {
            let n_dst = ISelContext::num_chunks(d_width);
            let mut dst_m_chunks = Vec::with_capacity(n_dst);
            for index in 0..n_dst {
                let zero = ctx.alloc_vreg(SpillDesc::remat(0));
                block.push(MInst::LoadImm {
                    dst: zero,
                    value: 0,
                });
                let chunk_width = (d_width - index * 64).min(64);
                dst_m_chunks.push((zero, chunk_width));
            }
            ctx.set_mask(dst, dst_m_chunks[0].0);
            ctx.wide_masks.insert(dst, dst_m_chunks);
        }
        UnaryOp::Ident | UnaryOp::BitNot => {
            // Mask passes through (per-chunk)
            let n_dst = ISelContext::num_chunks(d_width);
            let mut dst_m_chunks = Vec::with_capacity(n_dst);
            for i in 0..n_dst {
                let m = sm_chunks.get(i).copied().unwrap_or_else(|| {
                    let z = ctx.alloc_vreg(SpillDesc::remat(0));
                    block.push(MInst::LoadImm { dst: z, value: 0 });
                    z
                });
                dst_m_chunks.push((m, 64));
            }
            ctx.set_mask(dst, dst_m_chunks[0].0);
            ctx.wide_masks.insert(dst, dst_m_chunks);
        }
        UnaryOp::Minus
        | UnaryOp::PopCount
        | UnaryOp::CountLeadingZeros
        | UnaryOp::CountTrailingZeros => {
            // Conservative: any X → all-X
            let has_x = any_chunk_has_x(ctx, block, &sm_chunks);
            let n_dst = ISelContext::num_chunks(d_width);
            let zero = ctx.alloc_vreg(SpillDesc::remat(0));
            block.push(MInst::LoadImm {
                dst: zero,
                value: 0,
            });

            if d_width <= 64 {
                let all_ones = ctx.alloc_vreg(SpillDesc::remat(mask_for_width(d_width)));
                block.push(MInst::LoadImm {
                    dst: all_ones,
                    value: mask_for_width(d_width),
                });
                let res = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::Select {
                    dst: res,
                    cond: has_x,
                    true_val: all_ones,
                    false_val: zero,
                });
                ctx.set_mask(dst, res);
                ctx.wide_masks.insert(dst, vec![(res, d_width)]);
            } else {
                let all_ones = ctx.alloc_vreg(SpillDesc::remat(u64::MAX));
                block.push(MInst::LoadImm {
                    dst: all_ones,
                    value: u64::MAX,
                });
                let mut dst_m_chunks = Vec::with_capacity(n_dst);
                for i in 0..n_dst {
                    let chunk_m = ctx.alloc_vreg(SpillDesc::transient());
                    let chunk_w = if i == n_dst - 1 {
                        let r = d_width % 64;
                        if r == 0 { 64 } else { r }
                    } else {
                        64
                    };
                    if chunk_w < 64 {
                        let mask_val = ctx.alloc_vreg(SpillDesc::remat(mask_for_width(chunk_w)));
                        block.push(MInst::LoadImm {
                            dst: mask_val,
                            value: mask_for_width(chunk_w),
                        });
                        block.push(MInst::Select {
                            dst: chunk_m,
                            cond: has_x,
                            true_val: mask_val,
                            false_val: zero,
                        });
                    } else {
                        block.push(MInst::Select {
                            dst: chunk_m,
                            cond: has_x,
                            true_val: all_ones,
                            false_val: zero,
                        });
                    }
                    dst_m_chunks.push((chunk_m, 64));
                }
                ctx.set_mask(dst, dst_m_chunks[0].0);
                ctx.wide_masks.insert(dst, dst_m_chunks);
            }
        }
        UnaryOp::And | UnaryOp::LogicNot | UnaryOp::Or | UnaryOp::Xor => {
            // Reduction ops: result is 1-bit
            // AND: dominant-0 across all chunks
            // OR: dominant-1 across all chunks
            // XOR: any X → result X
            let sv_chunks: Vec<VReg> = if let Some(chunks) = ctx.wide_regs.get(&src).cloned() {
                chunks.iter().map(|c| c.0).collect()
            } else {
                vec![ctx.reg_map.get(src)]
            };

            let zero = ctx.alloc_vreg(SpillDesc::remat(0));
            block.push(MInst::LoadImm {
                dst: zero,
                value: 0,
            });
            let has_x = any_chunk_has_x(ctx, block, &sm_chunks);

            match op {
                UnaryOp::And => {
                    // Check for definite-0 across all chunks: ~v & ~m
                    let mut any_def_zero = zero;
                    for i in 0..n_src {
                        let not_v = ctx.alloc_vreg(SpillDesc::transient());
                        block.push(MInst::BitNot {
                            dst: not_v,
                            src: sv_chunks[i.min(sv_chunks.len() - 1)],
                        });
                        let not_m = ctx.alloc_vreg(SpillDesc::transient());
                        block.push(MInst::BitNot {
                            dst: not_m,
                            src: sm_chunks[i],
                        });
                        let def_z = ctx.alloc_vreg(SpillDesc::transient());
                        block.push(MInst::And {
                            dst: def_z,
                            lhs: not_v,
                            rhs: not_m,
                        });
                        let combined = ctx.alloc_vreg(SpillDesc::transient());
                        block.push(MInst::Or {
                            dst: combined,
                            lhs: any_def_zero,
                            rhs: def_z,
                        });
                        any_def_zero = combined;
                    }
                    let has_def_zero = ctx.alloc_vreg(SpillDesc::transient());
                    block.push(MInst::Cmp {
                        dst: has_def_zero,
                        lhs: any_def_zero,
                        rhs: zero,
                        kind: CmpKind::Ne,
                    });
                    let x_mask = ctx.alloc_vreg(SpillDesc::transient());
                    block.push(MInst::Select {
                        dst: x_mask,
                        cond: has_x,
                        true_val: has_x,
                        false_val: zero,
                    });
                    let res = ctx.alloc_vreg(SpillDesc::transient());
                    block.push(MInst::Select {
                        dst: res,
                        cond: has_def_zero,
                        true_val: zero,
                        false_val: x_mask,
                    });
                    ctx.set_mask(dst, res);
                    ctx.wide_masks.insert(dst, vec![(res, d_width)]);
                }
                UnaryOp::LogicNot | UnaryOp::Or => {
                    // Check for definite-1 across all chunks: v & ~m
                    let mut any_def_one = zero;
                    for i in 0..n_src {
                        let not_m = ctx.alloc_vreg(SpillDesc::transient());
                        block.push(MInst::BitNot {
                            dst: not_m,
                            src: sm_chunks[i],
                        });
                        let def_one = ctx.alloc_vreg(SpillDesc::transient());
                        block.push(MInst::And {
                            dst: def_one,
                            lhs: sv_chunks[i.min(sv_chunks.len() - 1)],
                            rhs: not_m,
                        });
                        let combined = ctx.alloc_vreg(SpillDesc::transient());
                        block.push(MInst::Or {
                            dst: combined,
                            lhs: any_def_one,
                            rhs: def_one,
                        });
                        any_def_one = combined;
                    }
                    let has_def_one = ctx.alloc_vreg(SpillDesc::transient());
                    block.push(MInst::Cmp {
                        dst: has_def_one,
                        lhs: any_def_one,
                        rhs: zero,
                        kind: CmpKind::Ne,
                    });
                    let x_mask = ctx.alloc_vreg(SpillDesc::transient());
                    block.push(MInst::Select {
                        dst: x_mask,
                        cond: has_x,
                        true_val: has_x,
                        false_val: zero,
                    });
                    let res = ctx.alloc_vreg(SpillDesc::transient());
                    block.push(MInst::Select {
                        dst: res,
                        cond: has_def_one,
                        true_val: zero,
                        false_val: x_mask,
                    });
                    ctx.set_mask(dst, res);
                    ctx.wide_masks.insert(dst, vec![(res, d_width)]);
                }
                _ => {
                    // XOR: any X → result X
                    ctx.set_mask(dst, has_x);
                    ctx.wide_masks.insert(dst, vec![(has_x, d_width)]);
                }
            }
        }
    }
}

/// Lower the SystemVerilog truth state of a mux condition.
///
/// A vector condition is definitely true when at least one *known* bit is one.
/// It is unknown when there is no known-one bit and at least one X/Z bit; all
/// remaining conditions are definitely false.  Both returned VRegs are 0/1.
pub(super) fn lower_mux_condition_state(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    cond: RegisterId,
) -> (VReg, VReg) {
    let width = ctx.sir_width(&cond);
    // A known scalar condition has no unknown bits. One-bit conditions are
    // their own truth once upper bits are clear; wider known conditions only
    // need a nonzero test.
    if width <= 64 && !ctx.wide_regs.contains_key(&cond) && ctx.const_mask_value(cond) == Some(0) {
        let value = ctx.reg_map.get(cond);
        let zero = ctx.alloc_zero_vreg(block);
        let is_true = if width == 1 {
            if ctx.known_bits.get(&value).is_some_and(|&bits| bits <= 1) {
                value
            } else {
                let masked = ctx.alloc_vreg(SpillDesc::transient());
                ctx.emit_and_imm(block, masked, value, 1);
                ctx.known_bits.insert(masked, 1);
                masked
            }
        } else {
            let masked = mask_to_width_if_needed(ctx, block, value, width);
            let cmp = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Cmp {
                dst: cmp,
                lhs: masked,
                rhs: zero,
                kind: CmpKind::Ne,
            });
            ctx.known_bits.insert(cmp, 1);
            cmp
        };
        return (is_true, zero);
    }
    let cond_four_state = ctx.four_state && !ctx.is_mask_known_zero(cond);
    let n_chunks = ISelContext::num_chunks(width).max(1);
    let value_chunks = ctx.get_wide_chunks(&cond, block);
    let mask_chunks = if cond_four_state {
        get_wide_mask_chunks(ctx, block, &cond, n_chunks)
    } else {
        Vec::new()
    };

    let zero = ctx.alloc_zero_vreg(block);
    let mut known_one_bits = zero;
    let mut unknown_bits = zero;

    for index in 0..n_chunks {
        let chunk_width = (width.saturating_sub(index * 64)).min(64);
        let value = value_chunks.get(index).map(|chunk| chunk.0).unwrap_or(zero);
        let mask = mask_chunks.get(index).copied().unwrap_or(zero);
        let (value, mask) = if chunk_width < 64 {
            let masked_value = mask_to_width_if_needed(ctx, block, value, chunk_width);
            let masked_mask = if cond_four_state {
                mask_to_width_if_needed(ctx, block, mask, chunk_width)
            } else {
                zero
            };
            (masked_value, masked_mask)
        } else {
            (value, mask)
        };

        let known_ones = if cond_four_state && ctx.vreg_const_value(mask) != Some(0) {
            let not_mask = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::BitNot {
                dst: not_mask,
                src: mask,
            });
            let known_ones = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::And {
                dst: known_ones,
                lhs: value,
                rhs: not_mask,
            });
            known_ones
        } else {
            value
        };
        known_one_bits = if ctx.vreg_const_value(known_one_bits) == Some(0) {
            known_ones
        } else if ctx.vreg_const_value(known_ones) == Some(0) {
            known_one_bits
        } else {
            let next_known = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Or {
                dst: next_known,
                lhs: known_one_bits,
                rhs: known_ones,
            });
            next_known
        };

        if cond_four_state && ctx.vreg_const_value(mask) != Some(0) {
            unknown_bits = if ctx.vreg_const_value(unknown_bits) == Some(0) {
                mask
            } else {
                let next_unknown = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::Or {
                    dst: next_unknown,
                    lhs: unknown_bits,
                    rhs: mask,
                });
                next_unknown
            };
        }
    }

    let is_true = ctx.alloc_vreg(SpillDesc::transient());
    block.push(MInst::Cmp {
        dst: is_true,
        lhs: known_one_bits,
        rhs: zero,
        kind: CmpKind::Ne,
    });
    ctx.known_bits.insert(is_true, 1);

    let is_unknown = if cond_four_state && ctx.vreg_const_value(unknown_bits) != Some(0) {
        let has_unknown = ctx.alloc_vreg(SpillDesc::transient());
        block.push(MInst::Cmp {
            dst: has_unknown,
            lhs: unknown_bits,
            rhs: zero,
            kind: CmpKind::Ne,
        });
        let is_not_true = ctx.alloc_vreg(SpillDesc::transient());
        block.push(MInst::Cmp {
            dst: is_not_true,
            lhs: is_true,
            rhs: zero,
            kind: CmpKind::Eq,
        });
        let is_unknown = ctx.alloc_vreg(SpillDesc::transient());
        block.push(MInst::And {
            dst: is_unknown,
            lhs: has_unknown,
            rhs: is_not_true,
        });
        ctx.known_bits.insert(is_unknown, 1);
        is_unknown
    } else {
        zero
    };

    (is_true, is_unknown)
}

/// Merge one result chunk for an unknown four-state mux condition.
/// Identical 4-state bits are preserved; every differing bit becomes X.
pub(super) fn lower_four_state_mux_chunk(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    cond_is_true: VReg,
    cond_is_unknown: VReg,
    then_value: VReg,
    then_mask: VReg,
    else_value: VReg,
    else_mask: VReg,
    width: usize,
) -> (VReg, VReg) {
    let tm_zero = ctx.vreg_const_value(then_mask) == Some(0);
    let em_zero = ctx.vreg_const_value(else_mask) == Some(0);
    let both_masks_zero = tm_zero && em_zero;

    let selected_value = if then_value == else_value {
        then_value
    } else {
        let selected_value = ctx.alloc_vreg(SpillDesc::transient());
        block.push(MInst::Select {
            dst: selected_value,
            cond: cond_is_true,
            true_val: then_value,
            false_val: else_value,
        });
        let tv_bits = ctx.known_bits.get(&then_value).copied().unwrap_or(64);
        let ev_bits = ctx.known_bits.get(&else_value).copied().unwrap_or(64);
        ctx.known_bits.insert(selected_value, tv_bits.max(ev_bits));
        selected_value
    };
    let selected_mask = if both_masks_zero || then_mask == else_mask {
        then_mask
    } else {
        let selected_mask = ctx.alloc_vreg(SpillDesc::transient());
        block.push(MInst::Select {
            dst: selected_mask,
            cond: cond_is_true,
            true_val: then_mask,
            false_val: else_mask,
        });
        let tm_bits = ctx.known_bits.get(&then_mask).copied().unwrap_or(64);
        let em_bits = ctx.known_bits.get(&else_mask).copied().unwrap_or(64);
        ctx.known_bits.insert(selected_mask, tm_bits.max(em_bits));
        selected_mask
    };

    if ctx.vreg_const_value(cond_is_unknown) == Some(0) {
        return (
            mask_to_width_if_needed(ctx, block, selected_value, width),
            mask_to_width_if_needed(ctx, block, selected_mask, width),
        );
    }

    let value_diff = if then_value == else_value {
        None
    } else if ctx.vreg_const_value(else_value) == Some(0) {
        Some(then_value)
    } else if ctx.vreg_const_value(then_value) == Some(0) {
        Some(else_value)
    } else {
        let value_diff = ctx.alloc_vreg(SpillDesc::transient());
        block.push(MInst::Xor {
            dst: value_diff,
            lhs: then_value,
            rhs: else_value,
        });
        Some(value_diff)
    };
    let mask_diff = if both_masks_zero || then_mask == else_mask {
        None
    } else if em_zero {
        Some(then_mask)
    } else if tm_zero {
        Some(else_mask)
    } else {
        let mask_diff = ctx.alloc_vreg(SpillDesc::transient());
        block.push(MInst::Xor {
            dst: mask_diff,
            lhs: then_mask,
            rhs: else_mask,
        });
        Some(mask_diff)
    };
    let Some(diff) = (match (value_diff, mask_diff) {
        (None, None) => None,
        (Some(d), None) | (None, Some(d)) => Some(d),
        (Some(vd), Some(md)) => {
            let diff = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Or {
                dst: diff,
                lhs: vd,
                rhs: md,
            });
            Some(diff)
        }
    }) else {
        return (
            mask_to_width_if_needed(ctx, block, selected_value, width),
            mask_to_width_if_needed(ctx, block, selected_mask, width),
        );
    };

    // When the condition is ambiguous, every differing bit becomes X
    // (value=1, mask=1); equal bits already match either selected arm.
    // Select the differing bits once and share them between the planes.
    let zero = ctx.alloc_zero_vreg(block);
    let uncertain = ctx.alloc_vreg(SpillDesc::transient());
    block.push(MInst::Select {
        dst: uncertain,
        cond: cond_is_unknown,
        true_val: diff,
        false_val: zero,
    });
    let value = ctx.alloc_vreg(SpillDesc::transient());
    block.push(MInst::Or {
        dst: value,
        lhs: selected_value,
        rhs: uncertain,
    });
    let mask = if both_masks_zero {
        uncertain
    } else {
        let mask = ctx.alloc_vreg(SpillDesc::transient());
        block.push(MInst::Or {
            dst: mask,
            lhs: selected_mask,
            rhs: uncertain,
        });
        mask
    };

    (
        mask_to_width_if_needed(ctx, block, value, width),
        mask_to_width_if_needed(ctx, block, mask, width),
    )
}
