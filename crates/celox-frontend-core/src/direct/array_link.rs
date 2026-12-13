//! A child output may drive just one element or a slice of a larger array.
//! Unconnected elements are not procedural latches. Accept the connection
//! only when all consumers read elements that the child actually supplies.

use super::*;
use crate::VariableKind;

impl Plan {
    pub(super) fn output_slice(&self, stmt: &Stmt, dest: usize) -> Option<()> {
        let var = &self.variables[dest];
        let Stmt::Parallel(parts) = stmt else {
            return None;
        };
        let first = self.instances.first()?.first;
        if dest >= first || var.var_kind != VariableKind::Variable || var.array_dims.is_empty() {
            return None;
        }
        let mut written = BigUint::default();
        for part in parts {
            let Stmt::Store(i, pos, width, rhs) = part else {
                return None;
            };
            let Op::Const(offset, mask) = &pos.op else {
                return None;
            };
            let low = usize::try_from(offset).ok()?;
            let (source, start) = match &rhs.op {
                Op::Select(expr, start) => (expr.as_ref(), *start),
                Op::Read(_) => (rhs, 0),
                _ => return None,
            };
            let Op::Read(index) = source.op else {
                return None;
            };
            let child = &self.variables[index];
            if *i != dest
                || mask.bits() != 0
                || low.checked_add(*width)? > var.width
                || index < first
                || child.var_kind != VariableKind::Output
                || child.array_dims.is_empty() && *width != child.width
                || rhs.width != *width
                || start.checked_add(*width)? > child.width
            {
                return None;
            }
            let bits = ((BigUint::from(1u8) << *width) - 1u8) << low;
            if (&written & &bits).bits() != 0 {
                return None;
            }
            written |= bits;
        }
        Some(())
    }

    pub(super) fn covered_reads(&self, slices: &HashMap<usize, BigUint>) -> bool {
        if !self.ff.is_empty() || !self.processes.is_empty() {
            return false;
        }
        self.comb.iter().all(|stmt| {
            let mut valid = true;
            if let Stmt::Assign(_, expr) = stmt {
                expr.input_ranges(&mut |input, range| {
                    if let Input::Signal(i) = input
                        && let Some(bits) = slices.get(&i)
                    {
                        valid &= range.is_some_and(|(start, width)| {
                            (bits >> start).trailing_ones() >= width as u64
                        });
                    }
                });
            } else {
                stmt.visit(&mut |i| valid &= !slices.contains_key(&i), &mut |_| {});
            }
            valid
        })
    }
}
