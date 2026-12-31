//! Constants used to establish exhaustive case keys for indexed stores.
//! The recovery passes operate on verified SIR in two-state mode. Keep
//! their evaluation consistent with the interpreter's operand promotion,
//! truncation and treatment of shift counts.

use crate::HashMap;
use crate::ir::*;
use celox_sir::interp::{alu_binary, alu_unary};
use num_bigint::BigUint;
use num_traits::{One, Zero};

pub(in crate::optimizer::passes) fn truncate(value: BigUint, width: usize) -> BigUint {
    if value.bits() <= width as u64 {
        value
    } else {
        value & ((BigUint::one() << width) - 1u8)
    }
}

pub(in crate::optimizer::passes) fn evaluate<'a>(
    types: &HashMap<RegisterId, RegisterType>,
    root: RegisterId,
    cache: &mut HashMap<RegisterId, Option<BigUint>>,
    definition: impl Fn(RegisterId) -> Option<&'a SIRInstruction<RegionedAbsoluteAddr>>,
) -> Option<BigUint> {
    if let Some(value) = cache.get(&root) {
        return value.clone();
    }
    // Visit each reachable definition once. A pending entry reads as
    // unknown, so a cycle cannot bootstrap its own constant. Never recurse
    // on the Rust stack, even through a long chain of identity casts.
    let mut pending = vec![(root, false)];
    while let Some((reg, ready)) = pending.pop() {
        if ready {
            let value = compute(types, cache, reg, definition(reg)?);
            cache.insert(reg, value);
        } else {
            if cache.contains_key(&reg) {
                continue;
            }
            cache.insert(reg, None);
            if let Some(inst) = definition(reg) {
                pending.push((reg, true));
                inst.for_each_use(|operand| pending.push((operand, false)));
            }
        }
    }
    cache.get(&root)?.clone()
}

fn compute(
    types: &HashMap<RegisterId, RegisterType>,
    cache: &HashMap<RegisterId, Option<BigUint>>,
    reg: RegisterId,
    inst: &SIRInstruction<RegionedAbsoluteAddr>,
) -> Option<BigUint> {
    let width = types.get(&reg)?.width();
    if width == 0 {
        return None;
    }
    let get = |r| cache.get(r)?.as_ref();
    let value = match inst {
        SIRInstruction::Imm(_, value) if value.mask.is_zero() => {
            return Some(truncate(value.payload.clone(), width));
        }
        SIRInstruction::Unary(_, op @ (UnaryOp::Ident | UnaryOp::ToTwoState), src) => {
            let ty = types.get(src)?;
            alu_unary(
                op,
                &SIRValue::new(get(src)?.clone()),
                ty.width(),
                ty.is_signed(),
                width,
            )
            .ok()?
        }
        SIRInstruction::Binary(
            _,
            lhs,
            op @ (BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::And
            | BinaryOp::Or
            | BinaryOp::Xor
            | BinaryOp::Shl
            | BinaryOp::Shr),
            rhs,
        ) => {
            let ty = types.get(lhs)?;
            alu_binary(
                op,
                &SIRValue::new(get(lhs)?.clone()),
                &SIRValue::new(get(rhs)?.clone()),
                ty.width(),
                types.get(rhs)?.width(),
                width,
                ty.is_signed(),
                false,
            )
            .ok()?
        }
        SIRInstruction::Slice(_, src, offset, _) => {
            return Some(truncate(get(src)? >> offset, width));
        }
        SIRInstruction::Concat(_, args) => {
            let mut result = BigUint::zero();
            for arg in args {
                result = (result << types.get(arg)?.width()) | get(arg)?;
            }
            return Some(truncate(result, width));
        }
        _ => return None,
    };
    value.mask.is_zero().then_some(value.payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overshift_by_the_largest_machine_integer_is_zero() {
        let ty = RegisterType::Logic { width: 64 };
        let regs = [RegisterId(0), RegisterId(1), RegisterId(2)];
        let types = regs.into_iter().map(|r| (r, ty.clone())).collect();
        let [x, n, y] = regs;
        let rows = [
            SIRInstruction::Imm(x, SIRValue::new(1u8)),
            SIRInstruction::Imm(n, SIRValue::new(u64::MAX)),
            SIRInstruction::Binary(y, x, BinaryOp::Shl, n),
        ];
        assert_eq!(
            evaluate(&types, y, &mut HashMap::default(), |r| rows.get(r.0)),
            Some(BigUint::zero())
        );
    }

    #[test]
    fn long_shared_chains_do_not_expand_or_recurse() {
        let count = 16384;
        let types = (0..count)
            .map(|i| (RegisterId(i), RegisterType::Logic { width: 3 }))
            .collect();
        let mut rows = vec![SIRInstruction::Imm(RegisterId(0), SIRValue::new(5u8))];
        for i in 1..count {
            let prev = RegisterId(i - 1);
            rows.push(SIRInstruction::Binary(
                RegisterId(i),
                prev,
                BinaryOp::Or,
                prev,
            ));
        }
        let mut cache = HashMap::default();
        assert_eq!(
            evaluate(&types, RegisterId(count - 1), &mut cache, |r| rows.get(r.0)),
            Some(BigUint::from(5u8))
        );
        assert_eq!(cache.len(), count);
    }
}
