//! Clocked writes are sampled in source order, including the guards and
//! positions. An inactive arm performs no write, even if another edge has
//! published a different value since sampling.
use super::*;
use celox_sir::SIROffset;

// Only expressions accepted by Compiler::expr can be speculated here.
// Enumerate the same slots at layout time and when building each entry.
pub(super) fn operands(body: &[Stmt], visit: &mut impl FnMut(&Expr) -> Option<()>) -> Option<()> {
    walk(body, visit, &mut || None)
}

pub(super) fn edge_operands(
    body: &[Stmt],
    visit: &mut impl FnMut(&Expr) -> Option<()>,
) -> Option<()> {
    walk(body, visit, &mut || Some(()))
}

fn walk(
    body: &[Stmt],
    visit: &mut impl FnMut(&Expr) -> Option<()>,
    active: &mut impl FnMut() -> Option<()>,
) -> Option<()> {
    for stmt in body {
        match stmt {
            Stmt::Assign(_, e) => visit(e)?,
            Stmt::Store(_, pos, _, e) => {
                // Capture a dynamic address with the value. At publication
                // guard_element checks that this is a whole-lane store.
                if !matches!(pos.op, Op::Const(..)) {
                    visit(pos)?;
                }
                visit(e)?;
            }
            Stmt::Block(parts) => walk(parts, visit, active)?,
            Stmt::Parallel(parts) => operands(parts, visit)?,
            Stmt::Active(s) | Stmt::Blocking(s) if matches!(**s, Stmt::Assign(..)) => active()?,
            Stmt::If(cond, yes, no) => {
                visit(cond)?;
                walk(yes, visit, active)?;
                walk(no, visit, active)?;
            }
            _ => return None,
        }
    }
    Some(())
}

impl Compiler<'_> {
    // Guard active writes in the sample entry. A stored guard, rather
    // than the possibly modified live condition, selects the NBA arm.
    fn guarded_sample(
        &mut self,
        body: &[Stmt],
        slots: &mut impl Iterator<Item = AbsoluteAddr>,
    ) -> Option<()> {
        for s in body {
            match s {
                Stmt::Active(inner) | Stmt::Blocking(inner) => self.statement(inner)?,
                Stmt::Block(stmts) => self.guarded_sample(stmts, slots)?,
                Stmt::If(test, yes, no) => {
                    let cond = self.expr(test)?;
                    self.store(slots.next()?, cond)?;
                    let cond = self.branch_bits(cond);
                    let a = self.b.new_block();
                    let b = self.b.new_block();
                    let end = self.b.new_block();
                    self.b.seal_block(Term::Branch {
                        cond,
                        true_block: (a, vec![]),
                        false_block: (b, vec![]),
                    });
                    for (block, arm) in [(a, yes), (b, no)] {
                        self.b.switch_to_block(block);
                        self.guarded_sample(arm, slots)?;
                        self.b.seal_block(Term::Jump(end, vec![]));
                    }
                    self.b.switch_to_block(end);
                }
                _ => operands(std::slice::from_ref(s), &mut |expr| {
                    let value = self.expr(expr)?;
                    self.store(slots.next()?, value)
                })?,
            }
        }
        Some(())
    }

    pub(super) fn edge(&mut self, id: usize, body: &[Stmt], at: UpdateEntry) -> Option<Vec<Unit>> {
        let mut active = false;
        walk(body, &mut |_| Some(()), &mut || {
            active = true;
            Some(())
        })?;
        if active && at != UpdateEntry::Publish {
            let mut slots = self.source.shadows.get(id)?.iter().copied();
            self.guarded_sample(body, &mut slots)?;
            if at == UpdateEntry::Sample {
                return Some(self.b.flush_eu().into_iter().collect());
            }
        }
        let mut slots = self.source.shadows.get(id).into_iter().flatten();
        let mut captured = Vec::new();
        edge_operands(body, &mut |expr| {
            if active || at == UpdateEntry::Publish {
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
                Stmt::Active(_) | Stmt::Blocking(_) => {}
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
                        _ if !matches!(pos.op, Op::Const(..)) && pos.width <= 64 => {
                            // Unknown and out-of-range indices suppress the store.
                            // Check before forming any native memory address.
                            let offset = regs.next()?;
                            let value = regs.next()?;
                            let end = self.b.new_block();
                            let (offset, stride, lane) =
                                self.guard_element(pos, offset, total, *width, end)?;
                            let at = if *width == 1 && stride == 1 {
                                self.bit_offset(dst, offset)?
                            } else if let Some(array) = self.layout.unpacked_arrays.get(&dst) {
                                if array.element_width != stride {
                                    return None;
                                }
                                self.element_offset(offset, stride, lane)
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
