//! Positive Boolean repetition (IEEE 1800-2023 16.9.2).
use super::*;
use celox_sv_syntax::{CycleDelay, ExprId, Sequence, SequenceExpr, TransitionRepeatKind};
use num_bigint::BigUint;
use system_functions::ContainerOp;

fn assign(name: &str, rhs: Expr) -> Stmt {
    Stmt::Assign {
        lhs: LValue::Ident(name.into()),
        rhs,
        nonblocking: false,
    }
}
fn binary(left: Expr, op: BinaryOp, right: Expr) -> Expr {
    Expr::Binary {
        left: Box::new(left),
        op,
        right: Box::new(right),
    }
}
fn ident(name: &str) -> Expr {
    Expr::Ident(name.into())
}
fn lit(value: &str) -> Expr {
    Expr::Literal(value.into())
}
fn when(condition: Expr, then_body: Vec<Stmt>, else_body: Vec<Stmt>) -> Stmt {
    Stmt::If {
        condition,
        then_body,
        else_body,
    }
}

/// Split off a Boolean adjacent to the repetition. The join to that
/// Boolean must start at the clock immediately following the left endpoint.
fn adjacent(expr: &SequenceExpr) -> Option<(&SequenceExpr, &SequenceExpr)> {
    match expr {
        SequenceExpr::Concat {
            left: Some(left),
            delay: CycleDelay {
                min: 1,
                max: Some(1),
            },
            right,
        } => Some((left, right)),
        _ => None,
    }
}

impl BodyBuilder<'_, '_, '_> {
    pub(super) fn bounded_monitor(
        &mut self,
        sequence: &Sequence,
        disable: Option<ExprId>,
        negated: Option<celox_design::AssertionOutcome>,
    ) -> Converted<Option<multiclock::Monitor>> {
        match self.window_monitor(sequence, disable, negated)? {
            Some(monitor) => Ok(Some(monitor)),
            None => self.repetition_monitor(sequence, disable, negated),
        }
    }

    /// A fixed consecutive Boolean antecedent has at most one match per
    /// clock (16.9.2, 16.12.7). Keep the length of the current true suffix
    /// up to N-1, not a separate attempt for every possible starting tick.
    fn repeated_antecedent(
        &mut self,
        sequence: &Sequence,
        disable: Option<ExprId>,
    ) -> Converted<Option<multiclock::Monitor>> {
        let Some(SequenceExpr::Repeat {
            sequence: operand,
            range,
        }) = &sequence.antecedent
        else {
            return Ok(None);
        };
        if range.kind != TransitionRepeatKind::Consecutive || !sequence.locals.is_empty() {
            return Ok(None);
        }
        let (next, consequent) = match &sequence.consequent {
            SequenceExpr::Concat {
                left: None,
                delay:
                    CycleDelay {
                        min: 1,
                        max: Some(1),
                    },
                right,
            } => (true, right.boolean()),
            other => (false, other.boolean()),
        };
        let (Some(operand), Some(consequent)) = (operand.boolean(), consequent) else {
            return Ok(None);
        };
        let n = self.sequence_bound(range.low, "sequence repetition bound")?;
        if let Some(high) = range.high
            && self.sequence_bound(high, "sequence repetition bound")? != n
        {
            return Ok(None);
        }
        if n == BigUint::default() {
            return Err(unsupported("empty sequence repetition"));
        }
        if self.controls_assertions() {
            return Err(unsupported(
                "repetition in a design with assertion control tasks",
            ));
        }
        let mut sample = |id| -> Converted<_> {
            let value = self.native_scalar_value(id)?;
            self.concurrent_operand(&value)?;
            Ok(procedural_truth_condition(assertions::sampled(value)))
        };
        let test = sample(operand)?;
        let result = sample(consequent)?;
        // A nonoverlapping consequent and N vacuous successes can finish
        // together. The consequent's attempt is older than all of them.
        let width = n.bits() as usize + 1;
        let mut ty = vector_type(width, false);
        ty.kind = TypeKind::Bit;
        let count = self.declare("run@antecedent", ty.clone());
        let passes = self.declare("passes@antecedent", ty);
        let fails = self.declare("fails@antecedent", Type::new(TypeKind::Bit));
        let pending = next.then(|| self.declare("next@antecedent", Type::new(TypeKind::Bit)));
        let increment = |name| binary(ident(name), BinaryOp::Add, lit("1'b1"));
        let final_tick = binary(
            ident(&count),
            BinaryOp::Eq,
            Expr::Literal(format!("{width}'h{:x}", n - 1u8)),
        );
        let decide = when(
            result,
            vec![assign(&passes, lit("1"))],
            vec![assign(&fails, lit("1"))],
        );
        let mut reset = vec![assign(&count, lit("0"))];
        let mut run = Vec::new();
        let on_match = if let Some(next) = &pending {
            reset.push(assign(next, lit("0")));
            run.push(when(ident(next), vec![decide], Vec::new()));
            run.push(assign(next, lit("0")));
            assign(next, lit("1"))
        } else {
            decide
        };
        run.push(when(
            test,
            vec![when(
                final_tick,
                vec![on_match],
                vec![assign(&count, increment(&count))],
            )],
            vec![
                assign(
                    &passes,
                    binary(ident(&passes), BinaryOp::Add, increment(&count)),
                ),
                assign(&count, lit("0")),
            ],
        ));
        let mut observed = vec![assign(&passes, lit("0")), assign(&fails, lit("0"))];
        if let Some(id) = disable {
            let disable = procedural_truth_condition(self.native_scalar_value(id)?);
            self.concurrent_operand(&disable)?;
            assertions::concurrent_disable(&disable)?;
            let seen = self.disable_history(&disable, 1).seen;
            let cancel = binary(ident(&seen), BinaryOp::LogicOr, disable.clone());
            observed.push(when(cancel, reset, Vec::new()));
            observed.push(assign(&seen, lit("0")));
            observed.push(when(disable, Vec::new(), run));
        } else {
            observed.extend(run);
        }
        Ok(Some(multiclock::Monitor {
            unresolved: None,
            decisions: multiclock::Multiclock {
                wake: Vec::new(),
                observed,
                outcomes: multiclock::Outcomes::Implication { passes, fails },
            },
        }))
    }

    pub(super) fn repetition_monitor(
        &mut self,
        sequence: &Sequence,
        disable: Option<ExprId>,
        negated: Option<celox_design::AssertionOutcome>,
    ) -> Converted<Option<multiclock::Monitor>> {
        if sequence.antecedent.is_some() {
            return self.repeated_antecedent(sequence, disable);
        }
        let expr = &sequence.consequent;
        let (head, tail) = match adjacent(expr) {
            Some((left, right)) if right.boolean().is_some() => (left, right.boolean()),
            _ => (expr, None),
        };
        let (prefix, repeated) = match adjacent(head) {
            Some((left, right)) if left.boolean().is_some() => (left.boolean(), right),
            _ => (None, head),
        };
        let SequenceExpr::Repeat {
            sequence: operand,
            range,
        } = repeated
        else {
            return Ok(None);
        };
        let Some(operand) = operand.boolean() else {
            return Ok(None);
        };
        if !sequence.locals.is_empty() {
            return Ok(None);
        }
        if self.controls_assertions() {
            return Err(unsupported(
                "repetition in a design with assertion control tasks",
            ));
        }
        let range = range.clone();
        let low = self.sequence_bound(range.low, "sequence repetition bound")?;
        if low == BigUint::default() {
            return Err(unsupported("empty sequence repetition"));
        }
        let unbounded = range.high.is_some_and(|id|
            matches!(&self.syntax().declarations().expression(id).kind, celox_sv_syntax::ExprKind::Name(name) if name.spelling == "$"));
        let high = if unbounded {
            low.clone()
        } else if let Some(high) = range.high {
            self.sequence_bound(high, "sequence repetition bound")?
        } else {
            low.clone()
        };
        if high < low {
            return Err(unsupported("descending sequence repetition range"));
        }
        let width = high.bits() as usize;
        let low = Expr::Literal(format!("{width}'h{low:x}"));
        let high = Expr::Literal(format!("{width}'h{high:x}"));
        let mut sampled = |id| -> Converted<_> {
            let value = self.native_scalar_value(id)?;
            self.concurrent_operand(&value)?;
            Ok(procedural_truth_condition(assertions::sampled(value)))
        };
        let value = sampled(operand)?;
        let prefix = prefix.map(&mut sampled).transpose()?;
        let tail = tail.map(&mut sampled).transpose()?;
        let kind = range.kind;
        let ty = containers::queue_of(
            vector_type(width + 1, false),
            &self.tree,
            self.session,
            &self.dims,
        )?;
        let storage = ty.container().expect("a queue").clone();
        let active = self.declare("active@repetition", ty.clone());
        let pending = self.declare("next@repetition", ty);
        let index = self.declare("index@repetition", int_type());
        let record = self.declare("attempt@repetition", vector_type(width + 1, false));
        let count = self.declare("count@repetition", vector_type(width, false));
        let passes = self.declare("passes@repetition", int_type());
        let fails = self.declare("fails@repetition", int_type());
        let call = |op, args| containers::call(op, storage.layout.clone(), args);
        let push = |queue: &str, value| {
            Stmt::Eval(call(
                ContainerOp::PushBack,
                vec![ident(queue), containers::stored_element(&storage, value)],
            ))
        };
        let inc = |name: &str| assign(name, binary(ident(name), BinaryOp::Add, lit("1")));
        let keep = |eligible| push(&pending, Expr::Concat(vec![ident(&count), eligible]));
        let mut step = vec![
            assign(
                &record,
                containers::element_read(
                    &storage,
                    &self.session.types,
                    call(ContainerOp::Get, vec![ident(&active), ident(&index)]),
                ),
            ),
            assign(&count, binary(ident(&record), BinaryOp::Shr, lit("1"))),
        ];
        // The low bit schedules a possible tail on this tick. Every
        // surviving attempt goes into the queue for the next tick once.
        let enough = || binary(ident(&count), BinaryOp::Ge, low.clone());
        let on_hit = if tail.is_some() {
            vec![keep(enough())]
        } else {
            vec![when(enough(), vec![inc(&passes)], vec![keep(lit("1'b0"))])]
        };
        let mut advance = vec![inc(&count)];
        advance.extend(on_hit.clone());
        let hit = when(
            binary(ident(&count), BinaryOp::Eq, high.clone()),
            if unbounded { on_hit } else { vec![inc(&fails)] },
            advance,
        );
        let gap = match kind {
            TransitionRepeatKind::Consecutive => inc(&fails),
            TransitionRepeatKind::Goto => keep(lit("1'b0")),
            TransitionRepeatKind::NonConsecutive => keep(enough()),
        };
        let mut evaluate = when(value, vec![hit], vec![gap]);
        if !unbounded && kind != TransitionRepeatKind::NonConsecutive {
            evaluate = when(
                binary(ident(&count), BinaryOp::Eq, high),
                vec![inc(&fails)],
                vec![evaluate],
            );
        }
        step.push(if let Some(tail) = tail {
            when(
                binary(
                    binary(ident(&record), BinaryOp::BitAnd, lit("1'b1")),
                    BinaryOp::LogicAnd,
                    tail,
                ),
                vec![inc(&passes)],
                vec![evaluate],
            )
        } else {
            evaluate
        });
        let mut run = vec![assign(&pending, call(ContainerOp::Literal, Vec::new()))];
        if prefix.is_none() {
            run.push(push(&active, lit("0")));
        }
        run.push(Stmt::Loop {
            kind: LoopKind::For,
            init: vec![assign(&index, lit("0"))],
            condition: Some(binary(
                ident(&index),
                BinaryOp::Lt,
                call(ContainerOp::Size, vec![ident(&active)]),
            )),
            step: vec![inc(&index)],
            body: step,
        });
        if let Some(prefix) = prefix {
            run.push(when(
                prefix,
                vec![push(&pending, lit("0"))],
                vec![inc(&fails)],
            ));
        }
        run.push(assign(&active, ident(&pending)));
        let mut observed = vec![assign(&passes, lit("0")), assign(&fails, lit("0"))];
        let mut disabled = None;
        if let Some(id) = disable {
            let disable = procedural_truth_condition(self.native_scalar_value(id)?);
            self.concurrent_operand(&disable)?;
            assertions::concurrent_disable(&disable)?;
            let seen = self.disable_history(&disable, 1).seen;
            let reset = binary(ident(&seen), BinaryOp::LogicOr, disable.clone());
            disabled = Some(reset.clone());
            observed.push(when(
                reset,
                vec![assign(&active, call(ContainerOp::Literal, Vec::new()))],
                Vec::new(),
            ));
            observed.push(assign(&seen, lit("0")));
            observed.push(when(disable, Vec::new(), run));
        } else {
            observed.extend(run);
        }
        let (passes, fails) = if negated.is_some() {
            (fails, passes)
        } else {
            (passes, fails)
        };
        Ok(Some(multiclock::Monitor {
            unresolved: negated.map(|outcome| multiclock::Unresolved {
                count: call(ContainerOp::Size, vec![ident(&active)]),
                disabled,
                outcome,
            }),
            decisions: multiclock::Multiclock {
                wake: Vec::new(),
                observed,
                outcomes: multiclock::Outcomes::Counts { passes, fails },
            },
        }))
    }
}
