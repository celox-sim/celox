//! Boolean sequence endpoints connected by delay windows and alternatives.
//! A stage matches when some preceding match is in its window (16.7). Within
//! one assertion attempt only existence at a given endpoint matters (16.12).
use super::*;
use celox_sv_syntax::{CycleDelay, ExprId, Sequence, SequenceExpr};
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

/// Each stage refers to endpoints earlier in the same clock sample. Endpoint
/// zero starts a new attempt. Joining endpoints does not duplicate either
/// their input stages or the stages that follow the join (16.7, 16.9.7).
enum Stage {
    Test {
        input: usize,
        delay: (u64, Option<u64>),
        condition: ExprId,
    },
    Either(usize, usize),
}

fn windows(
    expr: &SequenceExpr,
    input: usize,
    initial: (u64, Option<u64>),
    stages: &mut Vec<Stage>,
) -> Option<usize> {
    match expr {
        SequenceExpr::Concat {
            left,
            delay: CycleDelay { min, max },
            right,
        } => {
            let (input, base) = match left {
                Some(left) => (windows(left, input, initial, stages)?, (0, Some(0))),
                None => (input, initial),
            };
            return windows(
                right,
                input,
                (
                    base.0.checked_add(u64::from(*min))?,
                    match (base.1, max) {
                        (Some(base), Some(max)) => Some(base.checked_add(u64::from(*max))?),
                        _ => None,
                    },
                ),
                stages,
            );
        }
        SequenceExpr::Or(left, right) => {
            let left = windows(left, input, initial, stages)?;
            let right = windows(right, input, initial, stages)?;
            stages.push(Stage::Either(left, right));
        }
        _ => stages.push(Stage::Test {
            input,
            delay: initial,
            condition: expr.boolean()?,
        }),
    }
    Some(stages.len())
}

impl BodyBuilder<'_, '_, '_> {
    pub(super) fn window_monitor(
        &mut self,
        sequence: &Sequence,
        disable: Option<ExprId>,
        negated: Option<celox_design::AssertionOutcome>,
    ) -> Converted<Option<multiclock::Monitor>> {
        let (consequent, throughout) = match &sequence.consequent {
            SequenceExpr::Throughout {
                condition,
                sequence,
            } if condition.items.is_empty() => (sequence.as_ref(), Some(condition.expression)),
            other => (other, None),
        };
        if !sequence.locals.is_empty() {
            return Ok(None);
        }
        let mut stages = Vec::new();
        if let Some(antecedent) = &sequence.antecedent
            && (windows(antecedent, 0, (0, Some(0)), &mut stages).is_none()
                || !stages
                    .iter()
                    .all(|s| matches!(s, Stage::Test { delay: (a, b), .. } if Some(*a) == *b)))
        {
            return Ok(None);
        }
        let antecedent_end = stages.len();
        if windows(consequent, antecedent_end, (0, Some(0)), &mut stages).is_none() {
            return Ok(None);
        }
        let mut maximum = 0;
        let mut needs_window = throughout.is_some();
        let mut needs_storage = false;
        for stage in &stages {
            match stage {
                Stage::Test {
                    delay: (low, high), ..
                } => {
                    maximum = maximum.max(high.unwrap_or(*low));
                    needs_window |= Some(*low) != *high;
                    needs_storage |= *high != Some(0);
                }
                Stage::Either(..) => needs_window = true,
            }
        }
        if negated.is_none() && (!needs_storage || !needs_window) {
            return Ok(None);
        }
        let throughout = throughout
            .map(|id| -> Converted<Expr> {
                let value = self.native_scalar_value(id)?;
                self.concurrent_operand(&value)?;
                Ok(procedural_truth_condition(assertions::sampled(value)))
            })
            .transpose()?;
        let mut stamp_ty = vector_type(maximum.max(1).ilog2() as usize + 1, false);
        stamp_ty.kind = TypeKind::Bit;
        let clock = self.declare("tick@window", stamp_ty.clone());
        let age = self.declare("age@window", stamp_ty.clone());
        let timers_ty = containers::queue_of(stamp_ty, &self.tree, self.session, &self.dims)?;
        let rows_ty =
            containers::queue_of(timers_ty.clone(), &self.tree, self.session, &self.dims)?;
        let timers_layout = timers_ty.container().expect("timestamps").layout.clone();
        let rows_layout = rows_ty.container().expect("attempts").layout.clone();
        let timers = |op, args| containers::call(op, timers_layout.clone(), args);
        let rows = |op, args| containers::call(op, rows_layout.clone(), args);
        let count = self.declare("count@window", int_type());
        let index = self.declare("index@window", int_type());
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
                vec![var(&outcomes), number(pass ^ u64::from(negated.is_some()))],
            ))
        };
        let new_attempt = || bin(var(&index), BinaryOp::Eq, var(&count));
        let mut init = Vec::new();
        let mut remaining = None;
        let mut step = vec![assign(&future, number(0))];
        // An attempt can fail its deterministic antecedent at just one step.
        // Its action is a vacuous success on that tick (16.12.7).
        let vacuous =
            (antecedent_end != 0).then(|| self.declare("vacuous@window", Type::new(TypeKind::Bit)));
        if let Some(vacuous) = &vacuous {
            step.push(assign(vacuous, number(0)));
        }
        let antecedent_pending = (antecedent_end != 0 && throughout.is_some())
            .then(|| self.declare("antecedent_pending@window", Type::new(TypeKind::Bit)));
        let mut endpoints = vec![new_attempt()];
        let mut retain = Vec::new();
        let mut commit = Vec::new();
        let mut reset = Vec::new();
        for (index_in_sequence, stage) in stages.into_iter().enumerate() {
            if index_in_sequence == antecedent_end
                && let Some(pending) = &antecedent_pending
            {
                step.push(assign(pending, var(&future)));
            }
            let matched = self.declare("matched@window", Type::new(TypeKind::Bit));
            let (input, (low, high), id) = match stage {
                Stage::Either(left, right) => {
                    step.push(assign(
                        &matched,
                        bin(
                            endpoints[left].clone(),
                            BinaryOp::LogicOr,
                            endpoints[right].clone(),
                        ),
                    ));
                    endpoints.push(var(&matched));
                    continue;
                }
                Stage::Test {
                    input,
                    delay,
                    condition,
                } => (endpoints[input].clone(), delay, condition),
            };
            endpoints.push(var(&matched));
            let value = self.native_scalar_value(id)?;
            self.concurrent_operand(&value)?;
            let condition = procedural_truth_condition(assertions::sampled(value));
            let test = |ready: Expr| {
                let success = assign(
                    &matched,
                    bin(ready.clone(), BinaryOp::LogicAnd, condition.clone()),
                );
                let mut body = vec![success];
                if index_in_sequence < antecedent_end {
                    let missed = bin(
                        ready,
                        BinaryOp::LogicAnd,
                        Expr::Unary {
                            op: UnaryOp::LogicNot,
                            expr: Box::new(var(&matched)),
                        },
                    );
                    body.push(when(
                        missed,
                        vec![assign(vacuous.as_ref().expect("antecedent"), number(1))],
                        vec![],
                    ));
                }
                body
            };
            if high == Some(0) {
                step.extend(test(input));
                continue;
            }
            // Keep an ordered queue of preceding endpoints per attempt. At
            // most one is added per clock, so at most one expires per clock.
            let active = self.declare("active@window", rows_ty.clone());
            let next = self.declare("next@window", rows_ty.clone());
            let q = self.declare("timestamps@window", timers_ty.clone());
            if init.is_empty() {
                // All stages retain one row per pending attempt.
                let size = rows(ContainerOp::Size, vec![var(&active)]);
                init.push(assign(&count, size.clone()));
                remaining = Some(size);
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
            let size = || timers(ContainerOp::Size, vec![var(&q)]);
            let front = || timers(ContainerOp::Get, vec![var(&q), number(0)]);
            let (enqueue, initial) = if high.is_some() {
                (input, var(&clock))
            } else {
                // The first predecessor opens this window permanently once the
                // lower bound elapses. Later predecessors cannot open it sooner.
                (
                    bin(
                        input,
                        BinaryOp::LogicAnd,
                        bin(size(), BinaryOp::Eq, number(0)),
                    ),
                    number(low),
                )
            };
            step.push(when(
                enqueue,
                vec![Stmt::Eval(timers(
                    ContainerOp::PushBack,
                    vec![var(&q), initial],
                ))],
                vec![],
            ));
            step.push(assign(&matched, number(0)));
            let mut live = Vec::new();
            if let Some(high) = high {
                live.push(assign(&age, bin(var(&clock), BinaryOp::Sub, front())));
                live.extend(test(bin(var(&age), BinaryOp::Ge, number(low))));
                live.push(when(
                    bin(var(&age), BinaryOp::Eq, number(high)),
                    vec![Stmt::Eval(timers(ContainerOp::PopFront, vec![var(&q)]))],
                    vec![],
                ));
            } else {
                // A saturating countdown keeps the endpoint eligible even
                // after an arbitrary number of wraps of the finite-window clock.
                live.push(assign(&age, front()));
                live.extend(test(bin(var(&age), BinaryOp::Eq, number(0))));
                if low != 0 {
                    live.push(when(
                        var(&age),
                        vec![Stmt::Eval(timers(
                            ContainerOp::Set,
                            vec![var(&q), number(0), bin(var(&age), BinaryOp::Sub, number(1))],
                        ))],
                        vec![],
                    ));
                }
            }
            live.push(assign(
                &future,
                bin(var(&future), BinaryOp::LogicOr, size()),
            ));
            step.push(when(size(), live, vec![]));
            retain.push(Stmt::Eval(rows(
                ContainerOp::PushBack,
                vec![var(&next), var(&q)],
            )));
            commit.push(assign(&active, var(&next)));
        }
        let mut outcome = when(
            endpoints.pop().expect("sequence endpoint"),
            vec![record(1)],
            vec![when(var(&future), retain, vec![record(0)])],
        );
        if let Some(mut condition) = throughout {
            if let Some(pending) = antecedent_pending {
                condition = bin(var(&pending), BinaryOp::LogicOr, condition);
            }
            outcome = when(condition, vec![outcome], vec![record(0)]);
        }
        if let Some(vacuous) = vacuous {
            outcome = when(var(&vacuous), vec![record(1)], vec![outcome]);
        }
        step.push(outcome);
        let include_new = if self.controls_assertions() {
            assertion_control::on()
        } else {
            number(1)
        };
        if !needs_storage {
            init.push(assign(&count, number(0)));
        }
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
        let mut disabled = None;
        if let Some(disable) = disable {
            let disable = procedural_truth_condition(self.native_scalar_value(disable)?);
            self.concurrent_operand(&disable)?;
            assertions::concurrent_disable(&disable)?;
            let seen = self.disable_history(&disable, 1).seen;
            let cancel = bin(var(&seen), BinaryOp::LogicOr, disable.clone());
            disabled = Some(cancel.clone());
            observed.push(when(cancel, reset, vec![]));
            observed.push(assign(&seen, number(0)));
            observed.push(when(disable, vec![], init));
        } else {
            observed.extend(init);
        }
        Ok(Some(multiclock::Monitor {
            unresolved: negated
                .zip(remaining)
                .map(|(outcome, count)| multiclock::Unresolved {
                    count,
                    disabled,
                    outcome,
                }),
            decisions: multiclock::Multiclock {
                wake: vec![],
                observed,
                outcomes: multiclock::Outcomes::Ordered {
                    queue: outcomes,
                    layout,
                },
            },
        }))
    }
}
