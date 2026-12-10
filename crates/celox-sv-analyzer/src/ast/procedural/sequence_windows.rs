//! A linear sequence of Boolean expressions separated by finite delay windows.
//! A stage matches when some preceding match is in its window (16.7). Within
//! one assertion attempt only existence at a given endpoint matters (16.12).
use super::*;
use celox_sv_syntax::{CycleDelay, ExprId, SequenceExpr, SequenceId};
use num_bigint::BigUint;
use system_functions::ContainerOp;

fn assign(name: &str, rhs: Expr) -> Stmt {
    Stmt::Assign {
        lhs: LValue::Ident(name.into()),
        rhs,
        nonblocking: false,
    }
}
fn var(name: &str) -> Expr {
    Expr::Ident(name.into())
}
fn number(n: u64) -> Expr {
    Expr::Literal(n.to_string())
}
fn bin(left: Expr, op: BinaryOp, right: Expr) -> Expr {
    Expr::Binary {
        left: Box::new(left),
        op,
        right: Box::new(right),
    }
}
fn when(condition: Expr, then_body: Vec<Stmt>, else_body: Vec<Stmt>) -> Stmt {
    Stmt::If {
        condition,
        then_body,
        else_body,
    }
}
fn advance(name: &str) -> Stmt {
    assign(name, bin(var(name), BinaryOp::Add, number(1)))
}

/// Flatten concatenations without expanding the individual delay choices.
fn windows(
    expr: &SequenceExpr,
    initial: (BigUint, BigUint),
    out: &mut Vec<((BigUint, BigUint), ExprId)>,
) -> Option<()> {
    match expr {
        SequenceExpr::Concat {
            left,
            delay: CycleDelay { min, max },
            right,
        } => {
            let base = if let Some(left) = left {
                windows(left, initial, out)?;
                Default::default()
            } else {
                initial
            };
            windows(right, (base.0 + min, base.1 + max), out)
        }
        _ => {
            out.push((initial, expr.boolean()?));
            Some(())
        }
    }
}

impl BodyBuilder<'_, '_, '_> {
    pub(super) fn window_monitor(
        &mut self,
        id: SequenceId,
        disable: Option<ExprId>,
    ) -> Converted<Option<multiclock::Multiclock>> {
        let sequence = self.syntax().declarations().sequence(id);
        let (consequent, throughout) = match &sequence.consequent {
            SequenceExpr::Throughout {
                condition,
                sequence,
            } if condition.items.is_empty() => (sequence.as_ref(), Some(condition.expression)),
            other => (other, None),
        };
        let mut stages = Vec::new();
        if !sequence.locals.is_empty()
            || windows(consequent, Default::default(), &mut stages).is_none()
            || !stages.iter().any(|((low, high), _)| {
                low != high || throughout.is_some() && *high != BigUint::ZERO
            })
        {
            return Ok(None);
        }
        let guard = sequence.antecedent.as_ref().and_then(SequenceExpr::boolean);
        if sequence.antecedent.is_some() && guard.is_none() {
            return Ok(None);
        }
        let mut sample = |id| -> Converted<Expr> {
            let value = self.native_scalar_value(id)?;
            self.concurrent_operand(&value)?;
            Ok(procedural_truth_condition(assertions::sampled(value)))
        };
        let guard = guard.map(&mut sample).transpose()?;
        let throughout = throughout.map(&mut sample).transpose()?;
        let stages = stages
            .into_iter()
            .map(|(range, id)| Ok((range, sample(id)?)))
            .collect::<Converted<Vec<_>>>()?;
        let stamp_width = stages
            .iter()
            .map(|((_, high), _)| high.bits())
            .max()
            .unwrap_or(0);
        let mut stamp_ty = vector_type(stamp_width as usize, false);
        stamp_ty.kind = TypeKind::Bit;
        let clock = self.declare("tick@window", stamp_ty.clone());
        let age = self.declare("age@window", stamp_ty.clone());
        let timers_ty = containers::queue_of(stamp_ty, &self.tree, self.session, &self.dims)?;
        let rows_ty =
            containers::queue_of(timers_ty.clone(), &self.tree, self.session, &self.dims)?;
        let storage = timers_ty.container().expect("timestamps").clone();
        let timers_layout = storage.layout.clone();
        let rows_layout = rows_ty.container().expect("attempts").layout.clone();
        let timers = |op, args| containers::call(op, timers_layout.clone(), args);
        let rows = |op, args| containers::call(op, rows_layout.clone(), args);
        let count = self.declare("count@window", int_type());
        let index = self.declare("index@window", int_type());
        let last = self.declare("matched@window", Type::new(TypeKind::Bit));
        let future = self.declare("pending@window", Type::new(TypeKind::Bit));
        let outcomes_ty = containers::queue_of(
            Type::new(TypeKind::Bit),
            &self.tree,
            self.session,
            &self.dims,
        )?;
        let layout = outcomes_ty
            .container()
            .expect("outcome queue")
            .layout
            .clone();
        let outcomes = self.declare("outcomes@window", outcomes_ty);
        let record = |pass| {
            Stmt::Eval(containers::call(
                ContainerOp::PushBack,
                layout.clone(),
                vec![var(&outcomes), number(pass)],
            ))
        };
        let new_attempt = || bin(var(&index), BinaryOp::Eq, var(&count));
        let mut init = Vec::new();
        let mut step = vec![assign(&future, number(0)), assign(&last, new_attempt())];
        let mut retain = Vec::new();
        let mut commit = Vec::new();
        let mut reset = Vec::new();
        for ((low, high), condition) in stages {
            if high == BigUint::ZERO {
                step.push(assign(
                    &last,
                    bin(var(&last), BinaryOp::LogicAnd, condition),
                ));
                continue;
            }
            // Keep an ordered queue of preceding endpoints per attempt. At
            // most one is added per clock, so at most one expires per clock.
            let active = self.declare("active@window", rows_ty.clone());
            let next = self.declare("next@window", rows_ty.clone());
            let q = self.declare("timestamps@window", timers_ty.clone());
            if init.is_empty() {
                init.push(assign(&count, rows(ContainerOp::Size, vec![var(&active)])));
            }
            init.push(assign(&next, rows(ContainerOp::Literal, vec![])));
            reset.push(assign(&active, rows(ContainerOp::Literal, vec![])));
            step.push(when(
                new_attempt(),
                vec![assign(&q, timers(ContainerOp::Literal, vec![]))],
                vec![assign(
                    &q,
                    rows(ContainerOp::Get, vec![var(&active), var(&index)]),
                )],
            ));
            step.push(when(
                var(&last),
                vec![Stmt::Eval(timers(
                    ContainerOp::PushBack,
                    vec![var(&q), containers::stored_element(&storage, var(&clock))],
                ))],
                vec![],
            ));
            step.push(assign(&last, number(0)));
            let size = || timers(ContainerOp::Size, vec![var(&q)]);
            step.push(when(
                size(),
                vec![
                    assign(
                        &age,
                        bin(
                            var(&clock),
                            BinaryOp::Sub,
                            containers::element_read(
                                &storage,
                                &self.session.types,
                                timers(ContainerOp::Get, vec![var(&q), number(0)]),
                            ),
                        ),
                    ),
                    assign(
                        &last,
                        bin(
                            bin(var(&age), BinaryOp::Ge, assertions::tick_literal(&low)),
                            BinaryOp::LogicAnd,
                            condition,
                        ),
                    ),
                    when(
                        bin(var(&age), BinaryOp::Eq, assertions::tick_literal(&high)),
                        vec![Stmt::Eval(timers(ContainerOp::PopFront, vec![var(&q)]))],
                        vec![],
                    ),
                    assign(&future, bin(var(&future), BinaryOp::LogicOr, size())),
                ],
                vec![],
            ));
            retain.push(Stmt::Eval(rows(
                ContainerOp::PushBack,
                vec![var(&next), var(&q)],
            )));
            commit.push(assign(&active, var(&next)));
        }
        step.push(when(
            var(&last),
            vec![record(1)],
            vec![when(var(&future), retain, vec![record(0)])],
        ));
        if let Some(condition) = throughout {
            step = vec![when(condition, step, vec![record(0)])];
        }
        if let Some(guard) = guard {
            step = vec![when(
                bin(
                    new_attempt(),
                    BinaryOp::LogicAnd,
                    Expr::Unary {
                        op: UnaryOp::LogicNot,
                        expr: Box::new(guard),
                    },
                ),
                vec![record(1)],
                step,
            )];
        }
        let include_new = if self.controls_assertions() {
            assertion_control::on()
        } else {
            number(1)
        };
        init.push(Stmt::Loop {
            kind: LoopKind::For,
            init: vec![assign(&index, number(0))],
            condition: Some(bin(
                var(&index),
                BinaryOp::Lt,
                bin(var(&count), BinaryOp::Add, include_new),
            )),
            step: vec![advance(&index)],
            body: step,
        });
        init.extend(commit);
        init.push(advance(&clock));
        let mut observed = vec![assign(
            &outcomes,
            containers::call(ContainerOp::Literal, layout.clone(), vec![]),
        )];
        if let Some(disable) = disable {
            let disable = procedural_truth_condition(self.native_scalar_value(disable)?);
            self.concurrent_operand(&disable)?;
            assertions::concurrent_disable(&disable)?;
            let seen = self.disable_history(&disable, &BigUint::ONE).seen;
            observed.push(when(
                bin(var(&seen), BinaryOp::LogicOr, disable.clone()),
                reset,
                vec![],
            ));
            observed.push(assign(&seen, number(0)));
            observed.push(when(disable, vec![], init));
        } else {
            observed.extend(init);
        }
        Ok(Some(multiclock::Multiclock {
            wake: vec![],
            observed,
            outcomes: multiclock::Outcomes::Ordered {
                queue: outcomes,
                layout,
            },
        }))
    }
}
