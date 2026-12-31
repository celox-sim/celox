//! XOR chain folding: replace Binary XOR chains of single-bit Slices
//! from the same source with And(source, mask) + Unary::Xor.
//!
//! Pattern:
//!   bit_a = Slice(src, A, 1)
//!   bit_b = Slice(src, B, 1)
//!   xor1 = Binary(bit_a, Xor, bit_b)
//!   bit_c = Slice(src, C, 1)
//!   xor2 = Binary(xor1, Xor, bit_c)
//!   ...
//!
//! Replacement:
//!   mask = Imm((1<<A) ^ (1<<B) ^ (1<<C) ^ ...)   // as wide as src
//!   masked = Binary(src, And, mask)
//!   result = Unary(Xor, masked)   // ISel: popcnt + and 1

use super::pass_manager::ExecutionUnitPass;
use super::shared::{collect_all_used_registers, def_reg, is_unused_definition, next_register_id};
use crate::HashMap;
use crate::PassOptions;
use crate::ir::*;
use num_bigint::BigUint;

pub(in crate::optimizer) struct XorChainFoldingPass;

impl ExecutionUnitPass for XorChainFoldingPass {
    fn name(&self) -> &'static str {
        "xor_chain_folding"
    }

    fn handles_calls(&self) -> bool {
        true
    }

    fn run(&self, eu: &mut ExecutionUnit<RegionedAbsoluteAddr>, options: &PassOptions) {
        let known_two_state = super::sir_analysis::proven_clear_registers(eu, options);
        let mut any_changed = false;
        let mut max_reg = eu.register_map.keys().map(|r| r.0).max().unwrap_or(0);

        for block in eu.blocks.values_mut() {
            let changed = fold_xor_chains(
                &mut block.instructions,
                &mut eu.register_map,
                &mut max_reg,
                known_two_state.as_ref(),
            );
            if changed {
                any_changed = true;
            }
        }

        if !any_changed {
            return;
        }

        let used = collect_all_used_registers(eu);
        for block in eu.blocks.values_mut() {
            block
                .instructions
                .retain(|inst| !is_unused_definition(inst, &used));
        }
    }
}

/// Try to fold XOR chains into And + Unary::Xor.
fn fold_xor_chains(
    instructions: &mut Vec<SIRInstruction<RegionedAbsoluteAddr>>,
    register_map: &mut HashMap<RegisterId, RegisterType>,
    next_reg: &mut usize,
    known_two_state: Option<&crate::HashSet<RegisterId>>,
) -> bool {
    // Build def map
    let mut defs: HashMap<RegisterId, SIRInstruction<RegionedAbsoluteAddr>> = HashMap::default();
    for inst in instructions.iter() {
        if let Some(d) = def_reg(inst) {
            defs.insert(d, inst.clone());
        }
    }

    let mut replacements: Vec<(usize, RegisterId, RegisterId, BigUint, usize)> = Vec::new();
    // (inst_index, dst_reg, source_reg, mask, source_width)

    for (idx, inst) in instructions.iter().enumerate() {
        // Look for Binary XOR that's the root of a chain
        let SIRInstruction::Binary(dst, lhs, BinaryOp::Xor, rhs) = inst else {
            continue;
        };

        // Binary XOR may widen or have a signed destination. A reduction
        // is required to produce an unsigned single bit.
        if register_map
            .get(dst)
            .is_none_or(|ty| ty.width() != 1 || ty.is_signed())
        {
            continue;
        }

        // Collect all single-bit Slice positions from this XOR chain
        let mut bits: Vec<usize> = Vec::new();
        let mut source: Option<RegisterId> = None;

        if collect_xor_bits([*lhs, *rhs], &defs, &mut bits, &mut source)
            && bits.len() >= 3
            && let Some(src) = source
            && let Some(src_width) = register_map.get(&src).map(RegisterType::width)
        {
            // The mask spans the whole source, and a bit the chain takes
            // twice cancels out of the parity.
            let mut mask = BigUint::ZERO;
            for &pos in &bits {
                let bit = BigUint::from(1u8) << pos;
                mask ^= bit;
            }
            // A repeated unknown bit makes the parity unknown even when
            // its payload cancels. In two-state mode a caller argument or
            // a wide load can still carry a mask.
            let may_have_mask = known_two_state.is_some_and(|known| !known.contains(&src));
            if may_have_mask && mask.count_ones() != bits.len() as u64 {
                continue;
            }
            if mask != BigUint::ZERO {
                replacements.push((idx, *dst, src, mask, src_width));
            }
        }
    }

    if replacements.is_empty() {
        return false;
    }

    // Insert the mask and And before each root, then replace the root
    // with reduction XOR. Work backwards to preserve earlier indices.
    for (idx, dst, src, mask, src_width) in replacements.into_iter().rev() {
        // Create fresh registers
        let mask_reg = next_register_id(register_map, next_reg);
        register_map.insert(
            mask_reg,
            RegisterType::Bit {
                width: src_width,
                signed: false,
            },
        );

        let masked_reg = next_register_id(register_map, next_reg);
        register_map.insert(
            masked_reg,
            RegisterType::Bit {
                width: src_width,
                signed: false,
            },
        );

        // Insert: mask = Imm(mask_value)
        let mask_value = SIRValue {
            payload: mask,
            mask: BigUint::ZERO,
        };
        instructions.insert(idx, SIRInstruction::Imm(mask_reg, mask_value));

        // Insert: masked = Binary(src, And, mask_reg)
        instructions.insert(
            idx + 1,
            SIRInstruction::Binary(masked_reg, src, BinaryOp::And, mask_reg),
        );

        // Replace the original XOR with Unary::Xor of masked
        instructions[idx + 2] = SIRInstruction::Unary(dst, UnaryOp::Xor, masked_reg);
    }

    true
}

/// Visit each occurrence separately. Expanding a DAG into a tree can
/// duplicate a shared subtree exponentially. Stop once the traversal
/// exceeds twice the number of definitions. This covers every unshared
/// tree and bounds the temporary storage for any shared input.
fn collect_xor_bits(
    roots: [RegisterId; 2],
    defs: &HashMap<RegisterId, SIRInstruction<RegionedAbsoluteAddr>>,
    bits: &mut Vec<usize>,
    source: &mut Option<RegisterId>,
) -> bool {
    let mut pending = Vec::from(roots);
    let mut remaining = defs.len().saturating_mul(2);
    while let Some(reg) = pending.pop() {
        if remaining == 0 {
            return false;
        }
        remaining -= 1;
        match defs.get(&reg) {
            Some(SIRInstruction::Slice(_, src, offset, 1)) => {
                if source.is_some_and(|previous| previous != *src) {
                    return false;
                }
                *source = Some(*src);
                bits.push(*offset);
            }
            Some(SIRInstruction::Binary(_, lhs, BinaryOp::Xor, rhs)) => {
                pending.extend([*lhs, *rhs]);
            }
            Some(SIRInstruction::Unary(_, UnaryOp::Ident, src)) => pending.push(*src),
            _ => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests;
