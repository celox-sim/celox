//! Positive Boolean repetition (IEEE 1800-2023 16.9.2).
use super::*;
use celox_sv_syntax::{CycleDelay, ExprId, SequenceExpr, SequenceId, TransitionRepeatKind};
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
        id: SequenceId,
        disable: Option<ExprId>,
    ) -> Converted<Option<multiclock::Multiclock>> {
        match self.window_monitor(id, disable)? {
            Some(monitor) => Ok(Some(monitor)),
            None => self.repetition_monitor(id, disable),
        }
    }

    fn repeat_bound(&mut self, id: ExprId) -> Converted<BigUint> {
        let value = self.native_scalar_value(id)?;
        let value = substitute_expr_constants_with_parameter_literals(
            &self.tree,
            self.session,
            value,
            &self.dims.const_env,
            &self.dims.parameter_values,
        );
        let folded = fold_const_integral_expr_preserving_mask(
            &self.tree,
            self.session,
            value,
            &self.dims.const_env,
        );
        if let Expr::Literal(text) = folded
            && let Some(n) = typecheck::parse_integral_literal(&text)
            && n.mask == BigUint::default()
            && !(n.signed && n.value.bit((n.width - 1) as u64))
        {
            return Ok(n.value);
        }
        Err(unsupported(
            "nonconstant or invalid sequence repetition bound",
        ))
    }

    pub(super) fn repetition_monitor(
        &mut self,
        id: SequenceId,
        disable: Option<ExprId>,
    ) -> Converted<Option<multiclock::Multiclock>> {
        let sequence = self.syntax().declarations().sequence(id);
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
        if sequence.antecedent.is_some() || !sequence.locals.is_empty() {
            return Ok(None);
        }
        if self.controls_assertions() {
            return Err(unsupported(
                "repetition in a design with assertion control tasks",
            ));
        }
        let range = range.clone();
        let low = self.repeat_bound(range.low)?;
        if low == BigUint::default() {
            return Err(unsupported("empty sequence repetition"));
        }
        let unbounded = range.high.is_some_and(|id|
            matches!(&self.syntax().declarations().expression(id).kind, celox_sv_syntax::ExprKind::Name(name) if name.spelling == "$"));
        let high = if unbounded {
            low.clone()
        } else if let Some(high) = range.high {
            self.repeat_bound(high)?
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
        if let Some(id) = disable {
            let disable = procedural_truth_condition(self.native_scalar_value(id)?);
            self.concurrent_operand(&disable)?;
            assertions::concurrent_disable(&disable)?;
            let seen = self.disable_history(&disable, 1).seen;
            observed.push(when(
                binary(ident(&seen), BinaryOp::LogicOr, disable.clone()),
                vec![assign(&active, call(ContainerOp::Literal, Vec::new()))],
                Vec::new(),
            ));
            observed.push(assign(&seen, lit("0")));
            observed.push(when(disable, Vec::new(), run));
        } else {
            observed.extend(run);
        }
        Ok(Some(multiclock::Multiclock {
            wake: Vec::new(),
            observed,
            outcomes: multiclock::Outcomes::Counts { passes, fails },
        }))
    }
}
