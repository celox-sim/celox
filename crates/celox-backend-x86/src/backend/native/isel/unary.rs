//! Unary operation lowering: dispatch to the wide, float and plane paths,
//! and the scalar (at most 64-bit) operators.

use super::four_state::mask_to_width_if_needed;
use super::*;

/// Lower `Unary(dst, op, src)`.
pub(super) fn lower_unary(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    dst: &RegisterId,
    op: &UnaryOp,
    src: &RegisterId,
    sir_block: &crate::BasicBlock<RegionedAbsoluteAddr>,
    sir_defs: &HashMap<RegisterId, usize>,
) {
    if let UnaryOp::Float { op, precision } = op {
        extern_call::lower_float(
            ctx,
            block,
            *dst,
            *src,
            None,
            celox_sir::float::unary_code(*op, *precision),
        );
        return;
    }
    if matches!(op, UnaryOp::ToPlanes | UnaryOp::FromPlanes) {
        lower_planes(ctx, block, *dst, op, *src);
        return;
    }
    let d_width = ctx.sir_width(dst);
    let src_width = ctx.sir_width(src);
    debug_assert!(src_width > 64 || !ctx.wide_regs.contains_key(src));
    if d_width > 64 || src_width > 64 {
        lower_wide_unary(ctx, block, *dst, op, *src);
        if ctx.four_state {
            if ctx.is_mask_known_zero(*src) {
                ctx.set_zero_mask(block, *dst, d_width);
            } else {
                lower_wide_unary_mask(ctx, block, *dst, op, *src, d_width, src_width);
                if matches!(op, UnaryOp::ToTwoState) {
                    lower_wide_to_two_state(ctx, block, *dst, *src, d_width, src_width);
                } else if !matches!(op, UnaryOp::Ident) {
                    normalize_wide_value(ctx, block, *dst);
                }
            }
        }
        // Inverted zeros, a borrow and the excess of a truncated source can
        // reach the bits above the result width.
        let truncates = src_width > d_width;
        if matches!(op, UnaryOp::BitNot | UnaryOp::Minus)
            || (truncates && matches!(op, UnaryOp::Ident | UnaryOp::ToTwoState))
        {
            ctx.clear_wide_padding(block, *dst);
        }
        ctx.canonicalize_narrow_wide_result(block, *dst);
        return;
    }
    let dst_vreg = ctx.reg_map.get(*dst);
    let src_vreg = ctx.reg_map.get(*src);

    // 4-state scalar idiom lowering:
    // 1. `ToTwoState(Or(LogicNot(x)))` / `ToTwoState(LogicNot(x))` -> `(x_v | x_m) == 0`
    // 2. `ToTwoState(Or(x))` -> `(x_v & ~x_m) != 0` (or `x_v & ~x_m` for 1-bit `x`)
    // 3. `ToTwoState(a | !a)` (1-bit `a`) -> `a_m == 0`
    // 4. 1-bit `Or`/`And`/`Xor` -> `src_v | src_m`, mask = `src_m`
    // 5. 1-bit `LogicNot` -> `((~src_v) & 1) | src_m`, mask = `src_m`
    if ctx.four_state {
        if matches!(op, UnaryOp::ToTwoState)
            && d_width == 1
            && src_width == 1
            && try_lower_four_state_to_two_state_idiom(
                ctx, block, *dst, dst_vreg, *src, sir_block, sir_defs,
            )
        {
            return;
        }
        if src_width == 1
            && d_width == 1
            && ctx.const_mask_value(*src) != Some(0)
            && matches!(
                op,
                UnaryOp::Or | UnaryOp::And | UnaryOp::Xor | UnaryOp::LogicNot
            )
        {
            let s_v = mask_to_width_if_needed(ctx, block, src_vreg, 1);
            let raw_m = ctx.get_mask(*src, block);
            let s_m = mask_to_width_if_needed(ctx, block, raw_m, 1);
            if matches!(op, UnaryOp::LogicNot) {
                let inverted = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::BitNot {
                    dst: inverted,
                    src: s_v,
                });
                let inv_bit = ctx.alloc_vreg(SpillDesc::transient());
                ctx.emit_and_imm(block, inv_bit, inverted, 1);
                block.push(MInst::Or {
                    dst: dst_vreg,
                    lhs: inv_bit,
                    rhs: s_m,
                });
            } else {
                block.push(MInst::Or {
                    dst: dst_vreg,
                    lhs: s_v,
                    rhs: s_m,
                });
            }
            ctx.known_bits.insert(dst_vreg, 1);
            ctx.set_mask(*dst, s_m);
            return;
        }
    }

    match op {
        UnaryOp::Float { .. } | UnaryOp::ToPlanes | UnaryOp::FromPlanes => {
            unreachable!("float and plane operations are lowered before integer operations")
        }
        UnaryOp::Ident | UnaryOp::ToTwoState => {
            // A narrower destination takes the low bits of the source, and
            // a narrow register keeps no bits above its width.
            if d_width < src_width {
                ctx.emit_and_imm(block, dst_vreg, src_vreg, mask_for_width(d_width));
            } else {
                ctx.emit_mov(block, dst_vreg, src_vreg);
            }
        }
        UnaryOp::Minus => {
            if d_width < 64 {
                let negated = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::Neg {
                    dst: negated,
                    src: src_vreg,
                });
                ctx.emit_and_imm(block, dst_vreg, negated, mask_for_width(d_width));
            } else {
                block.push(MInst::Neg {
                    dst: dst_vreg,
                    src: src_vreg,
                });
            }
        }
        UnaryOp::BitNot => {
            let width = ctx.sir_width(src);
            if width < 64 {
                let tmp = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::BitNot {
                    dst: tmp,
                    src: src_vreg,
                });
                ctx.emit_and_imm(block, dst_vreg, tmp, mask_for_width(width));
            } else {
                block.push(MInst::BitNot {
                    dst: dst_vreg,
                    src: src_vreg,
                });
            }
        }
        UnaryOp::LogicNot => {
            // dst = (src == 0) ? 1 : 0; a two-state one-bit source
            // flips its bit instead.
            if (!ctx.four_state || ctx.const_mask_value(*src) == Some(0))
                && ctx.known_bits.get(&src_vreg) == Some(&1)
            {
                let inverted = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::BitNot {
                    dst: inverted,
                    src: src_vreg,
                });
                ctx.emit_and_imm(block, dst_vreg, inverted, 1);
            } else {
                let zero = ctx.alloc_vreg(SpillDesc::remat(0));
                block.push(MInst::LoadImm {
                    dst: zero,
                    value: 0,
                });
                block.push(MInst::Cmp {
                    dst: dst_vreg,
                    lhs: src_vreg,
                    rhs: zero,
                    kind: CmpKind::Eq,
                });
            }
        }
        UnaryOp::And => {
            // Reduction AND: dst = (src == all_ones_mask) ? 1 : 0
            let width = ctx.sir_width(src);
            let mask = if width >= 64 {
                u64::MAX
            } else {
                mask_for_width(width)
            };
            let mask_vreg = ctx.alloc_vreg(SpillDesc::remat(mask));
            block.push(MInst::LoadImm {
                dst: mask_vreg,
                value: mask,
            });
            block.push(MInst::Cmp {
                dst: dst_vreg,
                lhs: src_vreg,
                rhs: mask_vreg,
                kind: CmpKind::Eq,
            });
        }
        UnaryOp::Or => {
            // Reduction OR: dst = (src != 0) ? 1 : 0
            let zero = ctx.alloc_vreg(SpillDesc::remat(0));
            block.push(MInst::LoadImm {
                dst: zero,
                value: 0,
            });
            block.push(MInst::Cmp {
                dst: dst_vreg,
                lhs: src_vreg,
                rhs: zero,
                kind: CmpKind::Ne,
            });
        }
        UnaryOp::Xor => {
            // Reduction XOR: dst = popcount(src) & 1
            // Uses x86 POPCNT (SSE4.2) for single-instruction parity.
            let pc = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Popcnt {
                dst: pc,
                src: src_vreg,
            });
            ctx.emit_and_imm(block, dst_vreg, pc, 1);
            ctx.known_bits.insert(dst_vreg, 1);
        }
        UnaryOp::PopCount | UnaryOp::CountLeadingZeros | UnaryOp::CountTrailingZeros => {
            lower_narrow_bit_count(ctx, block, dst_vreg, op, src_vreg, src_width);
            ctx.known_bits.insert(dst_vreg, d_width);
        }
    }

    // 4-state: compute result mask for unary ops
    if ctx.four_state {
        let s_m = ctx.get_mask(*src, block);
        if ctx.const_mask_value(*src) == Some(0) {
            ctx.set_mask(*dst, s_m);
            return;
        }
        if matches!(op, UnaryOp::ToTwoState) {
            let defined = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::BitNot {
                dst: defined,
                src: s_m,
            });
            let cleared = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::And {
                dst: cleared,
                lhs: ctx.reg_map.get(*dst),
                rhs: defined,
            });
            ctx.reg_map.set(*dst, cleared);
            let zero = ctx.alloc_vreg(SpillDesc::remat(0));
            block.push(MInst::LoadImm {
                dst: zero,
                value: 0,
            });
            ctx.set_mask(*dst, zero);
            return;
        }
        let res_m = lower_unary_mask(ctx, block, op, src_vreg, s_m, d_width, src_width);
        ctx.set_mask(*dst, res_m);

        if !matches!(op, UnaryOp::Ident) {
            // Identity/casts preserve X versus Z. Other unary
            // operations normalize unknown bits to X.
            let old_v = ctx.reg_map.get(*dst);
            let normalized = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::Or {
                dst: normalized,
                lhs: old_v,
                rhs: res_m,
            });
            ctx.reg_map.set(*dst, normalized);
        }
    }
}

fn try_lower_four_state_to_two_state_idiom(
    ctx: &mut ISelContext,
    block: &mut MBlock,
    dst: RegisterId,
    dst_vreg: VReg,
    src: RegisterId,
    sir_block: &crate::BasicBlock<RegionedAbsoluteAddr>,
    sir_defs: &HashMap<RegisterId, usize>,
) -> bool {
    let Some(&src_idx) = sir_defs.get(&src) else {
        return false;
    };
    let emit_is_all_zero_known =
        |ctx: &mut ISelContext, block: &mut MBlock, x: RegisterId| -> bool {
            let xw = ctx.sir_width(&x);
            if xw > 64 || ctx.wide_regs.contains_key(&x) {
                return false;
            }
            let raw_v = ctx.reg_map.get(x);
            let x_v = mask_to_width_if_needed(ctx, block, raw_v, xw);
            let any_nonzero_or_x = if ctx.const_mask_value(x) == Some(0) {
                x_v
            } else {
                let raw_m = ctx.get_mask(x, block);
                let x_m = mask_to_width_if_needed(ctx, block, raw_m, xw);
                let combined = ctx.alloc_vreg(SpillDesc::transient());
                block.push(MInst::Or {
                    dst: combined,
                    lhs: x_v,
                    rhs: x_m,
                });
                combined
            };
            block.push(MInst::CmpImm {
                dst: dst_vreg,
                lhs: any_nonzero_or_x,
                imm: 0,
                kind: CmpKind::Eq,
            });
            ctx.known_bits.insert(dst_vreg, 1);
            let zero = ctx.alloc_zero_vreg(block);
            ctx.set_mask(dst, zero);
            true
        };
    let emit_has_known_one = |ctx: &mut ISelContext, block: &mut MBlock, x: RegisterId| -> bool {
        let xw = ctx.sir_width(&x);
        if xw > 64 || ctx.wide_regs.contains_key(&x) {
            return false;
        }
        let raw_v = ctx.reg_map.get(x);
        let x_v = mask_to_width_if_needed(ctx, block, raw_v, xw);
        let known_ones = if ctx.const_mask_value(x) == Some(0) {
            x_v
        } else {
            let raw_m = ctx.get_mask(x, block);
            let x_m = mask_to_width_if_needed(ctx, block, raw_m, xw);
            let defined = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::BitNot {
                dst: defined,
                src: x_m,
            });
            let ones = ctx.alloc_vreg(SpillDesc::transient());
            block.push(MInst::And {
                dst: ones,
                lhs: x_v,
                rhs: defined,
            });
            ones
        };
        if xw == 1 {
            ctx.emit_mov(block, dst_vreg, known_ones);
        } else {
            block.push(MInst::CmpImm {
                dst: dst_vreg,
                lhs: known_ones,
                imm: 0,
                kind: CmpKind::Ne,
            });
        }
        ctx.known_bits.insert(dst_vreg, 1);
        let zero = ctx.alloc_zero_vreg(block);
        ctx.set_mask(dst, zero);
        true
    };

    match sir_block.instructions[src_idx] {
        SIRInstruction::Unary(_, UnaryOp::LogicNot, x) => emit_is_all_zero_known(ctx, block, x),
        SIRInstruction::Unary(_, UnaryOp::Or, inner) => {
            if let Some(&inner_idx) = sir_defs.get(&inner)
                && let SIRInstruction::Unary(_, UnaryOp::LogicNot, x) =
                    sir_block.instructions[inner_idx]
            {
                return emit_is_all_zero_known(ctx, block, x);
            }
            emit_has_known_one(ctx, block, inner)
        }
        SIRInstruction::Binary(_, a, BinaryOp::Or, b)
            if ctx.sir_width(&a) == 1 && ctx.sir_width(&b) == 1 =>
        {
            let is_not_of = |cand: RegisterId, target: RegisterId| {
                sir_defs.get(&cand).is_some_and(|&idx| {
                    matches!(
                        sir_block.instructions[idx],
                        SIRInstruction::Unary(_, UnaryOp::LogicNot, x) if x == target
                    )
                })
            };
            let base = if is_not_of(b, a) {
                Some(a)
            } else if is_not_of(a, b) {
                Some(b)
            } else {
                None
            };
            let Some(base) = base else {
                return false;
            };
            if ctx.const_mask_value(base) == Some(0) {
                ctx.spill_descs[dst_vreg.0 as usize] = SpillDesc::remat(1);
                block.push(MInst::LoadImm {
                    dst: dst_vreg,
                    value: 1,
                });
                ctx.consts.insert(dst, 1);
            } else {
                let raw_m = ctx.get_mask(base, block);
                let m = mask_to_width_if_needed(ctx, block, raw_m, 1);
                block.push(MInst::CmpImm {
                    dst: dst_vreg,
                    lhs: m,
                    imm: 0,
                    kind: CmpKind::Eq,
                });
            }
            ctx.known_bits.insert(dst_vreg, 1);
            let zero = ctx.alloc_zero_vreg(block);
            ctx.set_mask(dst, zero);
            true
        }
        _ => false,
    }
}
