//! Clocked writes are sampled in source order, including the guards and
//! positions. An inactive arm performs no write, even if another edge has
//! published a different value since sampling.
use super::*;
use celox_sir::SIROffset;

// Prove the trip count before reserving storage. Only the blocking
// initialization and step may write during sampling. This also proves
// progress even when the induction variable has four-state storage.
struct Counted<'a> {
    init: &'a Stmt,
    step: &'a Stmt,
    body: &'a [Stmt],
    trips: usize,
}

fn counted(parts: &[Stmt]) -> Option<Counted<'_>> {
    let [
        Stmt::Blocking(init),
        Stmt::Loop {
            test,
            body,
            step,
            progress: Some((index, _)),
        },
    ] = parts
    else {
        return None;
    };
    let Stmt::Assign(dst, zero) = &**init else {
        return None;
    };
    let LoopTest::Before(test) = test.as_ref() else {
        return None;
    };
    let Op::Binary(cmp @ (BinaryOp::LtS | BinaryOp::LtU), cursor, end) = &test.op else {
        return None;
    };
    let [Stmt::Blocking(step)] = step.as_slice() else {
        return None;
    };
    let Stmt::Assign(next, inc) = &**step else {
        return None;
    };
    let Op::Binary(BinaryOp::Add, prev, one) = &inc.op else {
        return None;
    };
    let w = cursor.width;
    if dst != index
        || next != index
        || !(1..=64).contains(&w)
        || test.width != 1
        || [zero.width, end.width, inc.width, prev.width, one.width]
            .iter()
            .any(|&width| width != w)
        || !matches!(cursor.op,Op::Read(i) if i==*index)
        || !matches!(prev.op,Op::Read(i) if i==*index)
        || !matches!(&zero.op,Op::Const(v,m) if v.is_zero() && m.is_zero())
        || !matches!(&one.op,Op::Const(v,m) if v==&BigUint::from(1u8) && m.is_zero())
    {
        return None;
    }
    let Op::Const(limit, mask) = &end.op else {
        return None;
    };
    let max_bits = w - usize::from(*cmp == BinaryOp::LtS);
    if !mask.is_zero() || limit.bits() > max_bits as u64 {
        return None;
    }
    let trips = limit.to_usize()?;
    if !(1..=4096).contains(&trips) {
        return None;
    }
    Some(Counted {
        init,
        step,
        body,
        trips,
    })
}

// Enumerate in exactly the order used by guarded_sample and publish.
pub(super) fn operands(body: &[Stmt], visit: &mut impl FnMut(&Expr) -> Option<()>) -> Option<()> {
    walk(body, &mut |e, _| visit(e), &mut || None, None)
}

pub(super) fn edge_operands(
    body: &[Stmt],
    visit: &mut impl FnMut(&Expr, Option<usize>) -> Option<()>,
) -> Option<()> {
    walk(body, visit, &mut || Some(()), None)
}

fn walk(
    body: &[Stmt],
    visit: &mut impl FnMut(&Expr, Option<usize>) -> Option<()>,
    active: &mut dyn FnMut() -> Option<()>,
    trips: Option<usize>,
) -> Option<()> {
    for stmt in body {
        match stmt {
            Stmt::Assign(_, e) => visit(e, trips)?,
            Stmt::Store(_, pos, _, e) => {
                if !matches!(pos.op, Op::Const(..)) {
                    visit(pos, trips)?;
                }
                visit(e, trips)?;
            }
            Stmt::Block(parts) if let Some(spec) = counted(parts) => {
                active()?;
                // Disallow further blocking writes and nested loops.
                walk(spec.body, visit, &mut || None, Some(spec.trips))?;
            }
            Stmt::Block(parts) => walk(parts, visit, active, trips)?,
            Stmt::Parallel(parts) => walk(parts, visit, &mut || None, trips)?,
            Stmt::Active(s) | Stmt::Blocking(s) if matches!(**s, Stmt::Assign(..)) => active()?,
            Stmt::If(cond, yes, no) => {
                visit(cond, trips)?;
                walk(yes, visit, active, trips)?;
                walk(no, visit, active, trips)?;
            }
            _ => return None,
        }
    }
    Some(())
}

fn element(index: RegisterId, width: usize) -> SIROffset {
    SIROffset::Element {
        index,
        element_width: width,
        bit_offset: 0,
        dynamic_bit_offset: None,
    }
}

impl Compiler<'_> {
    // The compiler emits one loop for sampling and another for publication.
    // This private counter addresses shadows in both passes, independently
    // of the source variable's final value or any later active writes.
    fn indices(
        &mut self,
        trips: usize,
        body: impl FnOnce(&mut Self, RegisterId) -> Option<()>,
    ) -> Option<()> {
        let start = self.reg(64, false);
        let end = self.reg(64, false);
        let one = self.reg(64, false);
        self.b.emit(I::Imm(start, SIRValue::new(0u8)));
        self.b.emit(I::Imm(end, SIRValue::new(trips as u64)));
        self.b.emit(I::Imm(one, SIRValue::new(1u8)));
        let i = self.reg(64, false);
        let head = self.b.new_block_with(vec![i]);
        let exit = self.b.new_block();
        self.b.seal_block(Term::Jump(head, vec![start]));
        self.b.switch_to_block(head);
        body(self, i)?;
        let next = self.reg(64, false);
        let more = self.reg(1, false);
        self.b.emit(I::Binary(next, i, BinaryOp::Add, one));
        self.b.emit(I::Binary(more, next, BinaryOp::LtU, end));
        self.b.seal_block(Term::Branch {
            cond: more,
            true_block: (head, vec![next]),
            false_block: (exit, vec![]),
        });
        self.b.switch_to_block(exit);
        Some(())
    }

    fn save_operand(
        &mut self,
        addr: AbsoluteAddr,
        value: RegisterId,
        index: Option<RegisterId>,
    ) -> Option<()> {
        if let Some(i) = index {
            let width = self.b.register(&value).width();
            self.store_part(addr, element(i, width), width, value)
        } else {
            self.store(addr, value)
        }
    }

    // Guard active writes in the sample entry. A stored guard, rather
    // than the possibly modified live condition, selects the NBA arm.
    fn guarded_sample(
        &mut self,
        body: &[Stmt],
        slots: &mut impl Iterator<Item = AbsoluteAddr>,
        index: Option<RegisterId>,
    ) -> Option<()> {
        for s in body {
            match s {
                Stmt::Active(inner) | Stmt::Blocking(inner) => self.statement(inner)?,
                Stmt::Block(stmts) if let Some(spec) = counted(stmts) => {
                    self.statement(spec.init)?;
                    self.indices(spec.trips, |this, i| {
                        this.guarded_sample(spec.body, slots, Some(i))?;
                        this.statement(spec.step)
                    })?;
                }
                Stmt::Block(stmts) => self.guarded_sample(stmts, slots, index)?,
                Stmt::If(test, yes, no) => {
                    let cond = self.expr(test)?;
                    self.save_operand(slots.next()?, cond, index)?;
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
                        self.guarded_sample(arm, slots, index)?;
                        self.b.seal_block(Term::Jump(end, vec![]));
                    }
                    self.b.switch_to_block(end);
                }
                _ => operands(std::slice::from_ref(s), &mut |expr| {
                    let value = self.expr(expr)?;
                    self.save_operand(slots.next()?, value, index)
                })?,
            }
        }
        Some(())
    }

    pub(super) fn edge(&mut self, id: usize, body: &[Stmt], at: UpdateEntry) -> Option<Vec<Unit>> {
        // Standalone clock entries have exclusive access to the state
        // header during sampling. Linked services already borrow the heap.
        self.flow.heap_access = self.services.is_none();
        let mut active = false;
        walk(
            body,
            &mut |_, _| Some(()),
            &mut || {
                active = true;
                Some(())
            },
            None,
        )?;
        if active && at != UpdateEntry::Publish {
            let mut slots = self.source.shadows.get(id)?.iter().copied();
            self.guarded_sample(body, &mut slots, None)?;
            if at == UpdateEntry::Sample {
                return Some(self.b.flush_eu().into_iter().collect());
            }
        }
        let mut slots = self.source.shadows.get(id).into_iter().flatten();
        let mut captured = Vec::new();
        let mut repeated = Vec::new();
        edge_operands(body, &mut |expr, trips| {
            if trips.is_some() {
                repeated.push(*slots.next()?);
            } else if active || at == UpdateEntry::Publish {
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
            self.publish_all(body, &mut captured.into_iter(), &mut repeated.into_iter())?;
        }
        Some(self.b.flush_eu().into_iter().collect())
    }

    pub(super) fn publish(
        &mut self,
        body: &[Stmt],
        regs: &mut impl Iterator<Item = RegisterId>,
    ) -> Option<()> {
        self.publish_all(body, regs, &mut std::iter::empty())
    }

    fn publish_all(
        &mut self,
        body: &[Stmt],
        regs: &mut impl Iterator<Item = RegisterId>,
        repeated: &mut impl Iterator<Item = AbsoluteAddr>,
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
                Stmt::Block(parts) if let Some(spec) = counted(parts) => {
                    self.indices(spec.trips, |this, index| {
                        let mut values = Vec::new();
                        operands(spec.body, &mut |e| {
                            let src = repeated.next()?;
                            let r = this.reg(e.width, this.layout.is_4states[&src]);
                            this.b
                                .emit(I::Load(r, stable(src), element(index, e.width), e.width));
                            values.push(r);
                            Some(())
                        })?;
                        this.publish(spec.body, &mut values.into_iter())
                    })?;
                }
                Stmt::Block(parts) | Stmt::Parallel(parts) => {
                    self.publish_all(parts, regs, repeated)?
                }
                Stmt::If(_, yes, no) => {
                    let cond = self.branch_bits(regs.next()?);
                    // Both arms have already been sampled. When they
                    // publish to the same register, select the captured
                    // operand and issue the write (and its watches) once.
                    // Procedural X/Z chooses the false arm.
                    if let ([Stmt::Assign(i, _)], [Stmt::Assign(j, _)]) =
                        (yes.as_slice(), no.as_slice())
                        && i == j
                    {
                        let dst = self.dest(*i)?;
                        let condition = self.b.normalize_branch_condition(cond);
                        let a = regs.next()?;
                        let b = regs.next()?;
                        let width = self.layout.widths[&dst];
                        if [a, b].iter().any(|r| self.b.register(r).width() != width) {
                            return None;
                        }
                        let logic = [a, b].iter().any(|r| {
                            matches!(self.b.register(r), celox_sir::RegisterType::Logic { .. })
                        });
                        let value = self.reg(width, logic);
                        self.b.emit(I::Mux(value, condition, a, b));
                        self.store(dst, value)?;
                        continue;
                    }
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
                        self.publish_all(arm, regs, repeated)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn bounded(cmp: BinaryOp, start: u8, limit: u8, stride: u8) -> Vec<Stmt> {
        let word = |op| Expr {
            width: 4,
            signed: true,
            op,
        };
        let literal = |n: u8| word(Op::Const(n.into(), BigUint::default()));
        let read = || Box::new(word(Op::Read(1)));
        let set = |rhs| Stmt::Blocking(Box::new(Stmt::Assign(1, rhs)));
        let test = Expr {
            width: 1,
            signed: false,
            op: Op::Binary(cmp, read(), Box::new(literal(limit))),
        };
        vec![
            set(literal(start)),
            Stmt::Loop {
                test: Box::new(LoopTest::Before(test)),
                body: vec![Stmt::Assign(2, *read())],
                step: vec![set(word(Op::Binary(
                    BinaryOp::Add,
                    read(),
                    Box::new(literal(stride)),
                )))],
                progress: Some((1, 0)),
            },
        ]
    }

    #[test]
    fn counted_edges_require_known_nonwrapping_induction_and_only_deferred_writes() {
        let good = bounded(BinaryOp::LtS, 0, 7, 1);
        assert_eq!(counted(&good).unwrap().trips, 7);
        assert_eq!(
            counted(&bounded(BinaryOp::LtU, 0, 15, 1)).unwrap().trips,
            15
        );
        for invalid in [
            bounded(BinaryOp::LtS, 0, 8, 1),
            bounded(BinaryOp::LtS, 0, 0, 1),
            bounded(BinaryOp::LtU, 0, 7, 0),
            bounded(BinaryOp::LtU, 0, 7, 2),
            bounded(BinaryOp::LtU, 1, 7, 1),
            bounded(BinaryOp::LeU, 0, 7, 1),
        ] {
            assert!(counted(&invalid).is_none());
        }
        assert!(counted(&good[1..]).is_none());
        let mut masked = good.clone();
        let Stmt::Loop { test, .. } = &mut masked[1] else {
            unreachable!()
        };
        let LoopTest::Before(expr) = test.as_mut() else {
            unreachable!()
        };
        let Op::Binary(_, _, bound) = &mut expr.op else {
            unreachable!()
        };
        bound.op = Op::Const(7u8.into(), 1u8.into());
        assert!(counted(&masked).is_none());

        let collect = |parts| {
            let mut repeats = Vec::new();
            edge_operands(&[Stmt::Block(parts)], &mut |_, n| {
                repeats.push(n);
                Some(())
            })?;
            Some(repeats)
        };
        assert_eq!(collect(good.clone()), Some(vec![Some(7)]));
        for unsafe_body in [good[0].clone(), Stmt::Block(good.clone())] {
            let mut parts = good.clone();
            let Stmt::Loop { body, .. } = &mut parts[1] else {
                unreachable!()
            };
            body.push(unsafe_body);
            assert!(collect(parts).is_none());
        }
    }
}
