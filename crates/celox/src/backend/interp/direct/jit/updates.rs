//! Clocked writes are sampled in source order, including the guards and
//! positions. An inactive arm performs no write, even if another edge has
//! published a different value since sampling.
use super::*;
use celox_sir::SIROffset;

// Only expressions accepted by Compiler::expr can be speculated here.
// Enumerate the same slots at layout time and when building each entry.
pub(super) fn operands(body: &[Stmt], visit: &mut impl FnMut(&Expr) -> Option<()>) -> Option<()> {
    for stmt in body {
        match stmt {
            Stmt::Assign(_, e) => visit(e)?,
            Stmt::Store(_, pos, _, e) => {
                match pos.op {
                    Op::Const(..) => {}
                    Op::ElementOffset(..) => visit(pos)?,
                    _ => return None,
                }
                visit(e)?;
            }
            Stmt::Block(parts) | Stmt::Parallel(parts) => operands(parts, visit)?,
            Stmt::If(cond, yes, no) => {
                visit(cond)?;
                operands(yes, visit)?;
                operands(no, visit)?;
            }
            _ => return None,
        }
    }
    Some(())
}

impl Compiler<'_> {
    pub(super) fn edge(&mut self, id: usize, body: &[Stmt], at: UpdateEntry) -> Option<Vec<Unit>> {
        let mut slots = self.source.shadows.get(id).into_iter().flatten();
        let mut captured = Vec::new();
        operands(body, &mut |expr| {
            if at == UpdateEntry::Publish {
                captured.push(self.load(*slots.next()?)?);
            } else {
                let reg = self.expr(expr)?;
                if at == UpdateEntry::Sample {
                    self.store(*slots.next()?, reg)?;
                } else {
                    captured.push(reg);
                }
            }
            Some(())
        })?;
        if at != UpdateEntry::Sample {
            self.publish(body, &mut captured.into_iter())?;
        }
        Some(self.b.flush_eu().into_iter().collect())
    }

    pub(super) fn publish(
        &mut self,
        body: &[Stmt],
        regs: &mut impl Iterator<Item = RegisterId>,
    ) -> Option<()> {
        for stmt in body {
            match stmt {
                Stmt::Assign(i, _) => self.store(self.dest(*i)?, regs.next()?)?,
                Stmt::Store(i, pos, width, _) => {
                    let dst = self.dest(*i)?;
                    let total = self.layout.widths[&dst];
                    match &pos.op {
                        Op::Const(bits, mask) if mask.is_zero() => {
                            let bit = bits.to_usize()?;
                            if bit.checked_add(*width)? > total {
                                return None;
                            }
                            self.store_part(dst, Static(bit), *width, regs.next()?)?;
                        }
                        Op::ElementOffset(_, stride, lane)
                            if pos.width <= 64
                                && lane.checked_add(*width)? <= *stride
                                && total.is_multiple_of(*stride)
                                && *width <= total =>
                        {
                            // Unknown and out-of-range indices suppress the store.
                            // Check before forming any native memory address.
                            let offset = regs.next()?;
                            let value = regs.next()?;
                            let end = self.b.new_block();
                            let offset = self.guard_element(pos, offset, total, *width, end)?;
                            let at = if let Some(array) = self.layout.unpacked_arrays.get(&dst) {
                                if array.element_width != *stride {
                                    return None;
                                }
                                self.element_offset(offset, *stride, *lane)
                            } else {
                                SIROffset::Dynamic(offset)
                            };
                            self.store_part(dst, at, *width, value)?;
                            self.b.seal_block(Term::Jump(end, vec![]));
                            self.b.switch_to_block(end);
                        }
                        _ => return None,
                    }
                }
                Stmt::Block(parts) | Stmt::Parallel(parts) => self.publish(parts, regs)?,
                Stmt::If(_, yes, no) => {
                    let cond = self.branch_bits(regs.next()?);
                    let left = self.b.new_block();
                    let right = self.b.new_block();
                    let end = self.b.new_block();
                    self.b.seal_block(Term::Branch {
                        cond,
                        true_block: (left, vec![]),
                        false_block: (right, vec![]),
                    });
                    for (entry, arm) in [(left, yes), (right, no)] {
                        self.b.switch_to_block(entry);
                        self.publish(arm, regs)?;
                        self.b.seal_block(Term::Jump(end, vec![]));
                    }
                    self.b.switch_to_block(end);
                }
                _ => return None,
            }
        }
        Some(())
    }
}
