//! Multiclocked sequences (IEEE 1800-2023 16.13.1): singly clocked
//! subsequences, each a linear sequence of steps, joined by `##1` or `##0`
//! at a change of clock.
//!
//! A process for each clock counts the ticks of its clocking event, and the
//! monitor waits for any of them. In the Observed region it tells which
//! clocks ticked from the counts it has not handled yet, then decides each
//! subsequence whose clock ticked, in order: the attempts that
//! reached each tick of a subsequence are counted by age, all those of one
//! age being in step. An attempt that ends a subsequence goes on to the next
//! one at the nearest tick of its clock strictly after (`##1`) or possibly at
//! (`##0`) its end: deciding the subsequences in order lets a `##0` hand-off
//! start in the same time slot, and the time of a `##1` one keeps it from
//! that slot.
use super::*;
use celox_sv_syntax::{SequenceExpr, TimingControlId};

/// Decisions on clock ticks, and any attempts to resolve at end of simulation.
pub(super) struct Monitor {
    pub decisions: Multiclock,
    pub unresolved: Option<Unresolved>,
}

pub(super) struct Unresolved {
    pub count: Expr,
    /// The disabling condition holds now or has held since the last tick.
    pub disabled: Option<Expr>,
    pub outcome: celox_design::AssertionOutcome,
}

/// The decisions of a multiclocked sequence at an activation of its process.
pub(super) struct Multiclock {
    /// The statements that wait for a clock of the sequence to tick.
    pub wake: Vec<Stmt>,
    /// The statements of the Observed region that decide the subsequences.
    pub observed: Vec<Stmt>,
    pub outcomes: Outcomes,
}

pub(super) enum Outcomes {
    Counts {
        passes: String,
        fails: String,
    },
    /// A failed consequent precedes any vacuous successes on the same tick.
    Implication {
        passes: String,
        fails: String,
    },
    /// One Boolean per decided attempt, oldest first.
    Ordered {
        queue: String,
        layout: system_functions::ContainerLayout,
    },
}

impl Outcomes {
    pub fn action_loops(
        self,
        index: &str,
        pass: Vec<Stmt>,
        fail: Vec<Stmt>,
    ) -> Vec<(Expr, Vec<Stmt>)> {
        let actions = |body: Vec<Stmt>| body.into_iter().skip(1).collect();
        match self {
            Self::Counts { passes, fails } => vec![
                (Expr::Ident(passes), actions(pass)),
                (Expr::Ident(fails), actions(fail)),
            ],
            Self::Implication { passes, fails } => vec![
                (Expr::Ident(fails), actions(fail)),
                (Expr::Ident(passes), actions(pass)),
            ],
            Self::Ordered { queue, layout } => {
                use system_functions::ContainerOp;
                let len = containers::call(
                    ContainerOp::Size,
                    layout.clone(),
                    vec![Expr::Ident(queue.clone())],
                );
                let passed = containers::call(
                    ContainerOp::Get,
                    layout,
                    vec![Expr::Ident(queue), Expr::Ident(index.into())],
                );
                vec![(
                    len,
                    vec![Stmt::If {
                        condition: passed,
                        then_body: actions(pass),
                        else_body: actions(fail),
                    }],
                )]
            }
        }
    }
}

/// A singly clocked subsequence of a multiclocked one.
struct Segment {
    clock: TimingControlId,
    expr: SequenceExpr,
    /// The delay from the end of the subsequence before it, `##0` or `##1`.
    delay: u32,
}

/// Whether `expr` has a clocking event of a subsequence (16.13).
pub(super) fn clocked(expr: &SequenceExpr) -> bool {
    match expr {
        SequenceExpr::Clocked { .. } => true,
        SequenceExpr::Boolean(_) => false,
        SequenceExpr::Concat { left, right, .. } => {
            left.as_deref().is_some_and(clocked) || clocked(right)
        }
        SequenceExpr::Or(left, right)
        | SequenceExpr::And(left, right)
        | SequenceExpr::Intersect(left, right) => clocked(left) || clocked(right),
        SequenceExpr::Throughout { sequence, .. } | SequenceExpr::Repeat { sequence, .. } => {
            clocked(sequence)
        }
    }
}

fn other_operator() -> AnalyzerError {
    unsupported(
        "multiclocked sequence with a clock change other than one joined by ##0 or ##1 (IEEE 1800-2023 16.13.1)",
    )
}

/// The singly clocked subsequences of `expr`, clocked by `clock` until a
/// clocking event of its own. A clocking event clocks the rest of the group
/// it is written in, and does not flow out of the group's parentheses: the
/// clock around the group resumes after it (IEEE 1800-2023 16.13.3). The
/// parser nests the rest of a group in the node of its clocking event, so
/// the clocks follow the tree.
fn segments(expr: &SequenceExpr, clock: TimingControlId) -> Converted<Vec<Segment>> {
    match expr {
        SequenceExpr::Clocked {
            clock: next,
            sequence,
        } => segments(sequence, *next),
        SequenceExpr::Concat { left, delay, right } if clocked(expr) => {
            let mut found = match left {
                Some(left) => segments(left, clock)?,
                None => Vec::new(),
            };
            let mut rest = segments(right, clock)?.into_iter();
            let first = rest.next().expect("a sequence has a subsequence");
            match found.last_mut() {
                // Both sides end and start at one clock: one subsequence.
                Some(last) if last.clock == first.clock => {
                    let joined = SequenceExpr::Concat {
                        left: Some(Box::new(last.expr.clone())),
                        delay: *delay,
                        right: Box::new(first.expr),
                    };
                    last.expr = joined;
                }
                Some(_) => {
                    if Some(delay.min) != delay.max || delay.min > 1 {
                        return Err(unsupported(
                            "multiclocked sequence with a cycle delay other than ##0 or ##1 at a clock change (IEEE 1800-2023 16.13.1)",
                        ));
                    }
                    found.push(Segment {
                        delay: delay.min,
                        ..first
                    });
                }
                // `##n s` whose `s` starts at the clock around it.
                None if first.clock == clock => found.push(Segment {
                    expr: SequenceExpr::Concat {
                        left: None,
                        delay: *delay,
                        right: Box::new(first.expr),
                    },
                    ..first
                }),
                // A subsequence before a clock change matches a nonempty word.
                None => {
                    return Err(unsupported(
                        "multiclocked sequence whose subsequence before a clock change is empty (IEEE 1800-2023 16.13.1)",
                    ));
                }
            }
            found.extend(rest);
            Ok(found)
        }
        expr if clocked(expr) => Err(other_operator()),
        expr => Ok(vec![Segment {
            clock,
            expr: expr.clone(),
            delay: 0,
        }]),
    }
}

/// The procedure for one clocking event, shared by every segment
/// on that clock. It runs even when no attempt reaches the segment.
struct ClockTick {
    event: TimingControlId,
    count: String,
    ticked: String,
    body: Vec<Stmt>,
}

/// Normalize a clock that consists solely of named events or clocking
/// blocks to the same event list as a mix of edges and named events.
fn clock_wait(wait: &mut [Stmt]) -> Converted<()> {
    let other = || unsupported("multiclocked sequence with a dynamic clocking event");
    let [stmt] = wait else {
        return Err(other());
    };
    match stmt {
        Stmt::WaitEvent(_) => Ok(()),
        Stmt::Eval(Expr::Call {
            callee: Callee::System(SystemFunction::Process(celox_design::ProcessOp::WaitEvent)),
            args,
            ..
        }) => {
            let mut items = Vec::with_capacity(args.len());
            for arg in args {
                let Some(event @ Expr::Ident(_)) = arg else {
                    return Err(other());
                };
                items.push(EventItemBase {
                    edge: EventEdge::Any,
                    expr: events::call(celox_design::ProcessOp::WaitEvent, vec![event.clone()]),
                    iff: None,
                });
            }
            *stmt = Stmt::WaitEvent(items);
            Ok(())
        }
        Stmt::Loop {
            kind: crate::procedural::LoopKind::EventBlock,
            body,
            ..
        } => {
            if body.iter().any(|stmt| matches!(stmt, Stmt::Local { .. })) {
                return Err(unsupported(
                    "multiclocked sequence clocked by a member through a virtual interface handle that no variable of the design holds",
                ));
            }
            Ok(())
        }
        _ => Err(other()),
    }
}

fn int(value: u32) -> Expr {
    Expr::Literal(format!("32'sd{value}"))
}

fn add(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        left: Box::new(left),
        op: BinaryOp::Add,
        right: Box::new(right),
    }
}

fn assign(name: &str, value: Expr) -> Stmt {
    Stmt::Assign {
        lhs: LValue::Ident(name.to_owned()),
        rhs: value,
        nonblocking: false,
    }
}

fn not_equal(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        left: Box::new(left),
        op: BinaryOp::Ne,
        right: Box::new(right),
    }
}

impl BodyBuilder<'_, '_, '_> {
    /// Only the sampled value functions need a particular clock (16.9.3,
    /// 16.13.3). Compute those in the corresponding tick process, which
    /// maintains their history just as for a singly clocked sequence.
    /// Keep the enclosing predicate in the Observed region, where it
    /// reads these temporaries and evaluates its other calls (16.5.1).
    fn multiclock_condition(
        &mut self,
        expression: celox_sv_syntax::ExprId,
        tick: &mut ClockTick,
    ) -> Converted<Expr> {
        use celox_sv_syntax::ExprKind;
        let native = self.syntax().declarations();
        let saved = self.dims.effect_values.clone();
        let condition = (|| {
            let mut pending = vec![expression];
            while let Some(id) = pending.pop() {
                let kind = &native.expression(id).kind;
                if let ExprKind::Call {
                    expression: callee, ..
                } = kind
                    && let ExprKind::Name(name) = &native.expression(*callee).kind
                    && let Some(function) = SystemFunction::from_name(&name.spelling)
                    && function.reads_sampled_values()
                    && function != SystemFunction::Sampled
                {
                    let (sample, value) = self.saved_operand(id)?;
                    self.concurrent_operand(&value)?;
                    tick.body.push(assign(&sample, value));
                } else {
                    pending.extend(effects::evaluated_operands(native, kind).into_iter().rev());
                }
            }
            self.native_scalar_value(expression)
        })();
        self.dims.effect_values = saved;
        let condition = condition?;
        self.concurrent_operand(&condition)?;
        Ok(procedural_truth_condition(assertions::sampled(condition)))
    }

    /// The monitor of `sequence`, a multiclocked sequence led by `leading`.
    pub(super) fn multiclock_monitor(
        &mut self,
        leading: TimingControlId,
        sequence: &celox_sv_syntax::Sequence,
    ) -> Converted<Multiclock> {
        if sequence.antecedent.is_some() {
            return Err(unsupported("implication of multiclocked sequences"));
        }
        if !sequence.locals.is_empty() {
            return Err(unsupported("local variable of a multiclocked sequence"));
        }
        let segments = segments(&sequence.consequent, leading)?;
        // Each subsequence a linear sequence of steps at their offsets.
        let mut linear = Vec::new();
        for segment in &segments {
            let path = assertions::single_path(
                &segment.expr,
                "multiclocked sequence whose subsequence has more than one way to match",
            )?;
            let mut at = 0u32;
            let mut steps = Vec::new();
            for step in path {
                if !step.items.is_empty() {
                    return Err(unsupported("match item in a multiclocked sequence"));
                }
                at = at.checked_add(step.delay).ok_or_else(|| {
                    unsupported("multiclocked subsequence delay overflows its representation")
                })?;
                steps.push((at, step.expression));
            }
            linear.push(steps);
        }
        // A process for each distinct clock counts the occurrences of its
        // clocking event, waiting for it as an event control does: the
        // edges of 4-state values, an `iff` judged when the event occurs
        // (IEEE 1800-2023 9.4.2), and members selected through virtual
        // interfaces. The monitor sees their counts in the Observed region.
        let mut observed = Vec::new();
        let mut clocks: Vec<ClockTick> = Vec::new();
        let mut wakes = Vec::new();
        let mut pending: Option<Expr> = None;
        let mut bit = Type::new(TypeKind::Bit);
        bit.is_signed = false;
        for segment in &segments {
            if clocks.iter().any(|clock| clock.event == segment.clock) {
                continue;
            }
            let mut wait = self.timing_control_statements(segment.clock)?;
            clock_wait(&mut wait)?;
            // Bind each event once. Rearming a combined wait after a
            // different clock ticks could retarget a pending named event
            // (15.5.5.1). Give the count a module change counter so that
            // the monitor can wait for the watcher instead.
            let tick = self.declare("tick@multiclock", int_type());
            self.state.statics.push((tick.clone(), int_type()));
            self.state.explicit_statics.insert(tick.clone());
            wakes.push(EventItemBase {
                edge: EventEdge::Any,
                expr: Expr::Ident(tick.clone()),
                iff: None,
            });
            let handled = self.declare("handled@multiclock", int_type());
            let ticked = self.declare("ticked@multiclock", bit.clone());
            wait.push(assign(&tick, add(Expr::Ident(tick.clone()), int(1))));
            let unhandled = not_equal(Expr::Ident(tick.clone()), Expr::Ident(handled.clone()));
            observed.push(assign(&ticked, unhandled.clone()));
            observed.push(assign(&handled, Expr::Ident(tick.clone())));
            pending = Some(match pending {
                None => unhandled,
                Some(pending) => Expr::Binary {
                    left: Box::new(pending),
                    op: BinaryOp::LogicOr,
                    right: Box::new(unhandled),
                },
            });
            clocks.push(ClockTick {
                event: segment.clock,
                count: tick,
                ticked,
                body: wait,
            });
        }
        // The monitor waits for a clock to tick, unless one ticked since it
        // last decided.
        let wake = vec![Stmt::If {
            condition: Expr::Unary {
                op: UnaryOp::LogicNot,
                expr: Box::new(pending.expect("a sequence has a clock")),
            },
            then_body: vec![Stmt::WaitEvent(wakes)],
            else_body: Vec::new(),
        }];
        let passes = self.declare("passes@multiclock", int_type());
        let fails = self.declare("fails@multiclock", int_type());
        observed.push(assign(&passes, int(0)));
        observed.push(assign(&fails, int(0)));
        // For ##1, hold new attempts until after the time of hand-off.
        // For ##0, remember the time of the receiving clock's last tick.
        let mut ready = vec![String::new()];
        let mut held = vec![String::new()];
        let mut handoff_time = vec![String::new()];
        for _ in 1..segments.len() {
            ready.push(self.declare("ready@multiclock", int_type()));
            held.push(self.declare("held@multiclock", int_type()));
            handoff_time.push(self.declare("time@multiclock", clocking::timestamp_type()));
        }
        // `##1` hand-offs of an earlier time may start now.
        let release = |index: usize| Stmt::If {
            condition: not_equal(
                Expr::Ident(handoff_time[index].clone()),
                clocking::timestamp(),
            ),
            then_body: vec![
                assign(
                    &ready[index],
                    add(
                        Expr::Ident(ready[index].clone()),
                        Expr::Ident(held[index].clone()),
                    ),
                ),
                assign(&held[index], int(0)),
            ],
            else_body: Vec::new(),
        };
        for (index, (segment, steps)) in segments.iter().zip(&linear).enumerate() {
            let clock = clocks
                .iter_mut()
                .find(|clock| clock.event == segment.clock)
                .expect("each clock is known");
            let length = steps.last().map_or(0, |(at, _)| *at);
            let ages = std::iter::once(0)
                .chain(steps.iter().map(|(at, _)| *at))
                .collect::<std::collections::BTreeSet<_>>();
            let counts = ages
                .into_iter()
                .map(|at| (at, self.declare("count@multiclock", int_type())))
                .collect::<std::collections::BTreeMap<_, _>>();
            let mut tick = Vec::new();
            // The attempts that start at this tick: one of each tick of the
            // first clock while assertions are on, read in the Observed region
            // before any action of the tick (4.4.2.5, 20.11), and those
            // handed over to a later subsequence, which an attempt started
            // before `$assertoff` goes on to.
            // A clocking block triggers in Observed (14.10). A ##0
            // hand-off from it may arrive after a second clock has
            // already been processed in this time slot (16.13.1).
            let overlap = index > 0 && segment.delay == 0;
            let mut enter = Vec::new();
            let start = if index == 0 {
                if self.controls_assertions() {
                    assertion_control::on()
                } else {
                    int(1)
                }
            } else if overlap {
                tick.push(assign(&handoff_time[index], clocking::timestamp()));
                int(0)
            } else {
                tick.push(release(index));
                Expr::Ident(ready[index].clone())
            };
            let mut histories = Vec::new();
            let mut previous = None;
            for (&age, name) in &counts {
                if let Some((at, source)) = previous {
                    let i = histories.len();
                    histories.push(assertions::SequenceRegister {
                        now: Expr::Ident(source),
                        ty: int_type(),
                        chain: Default::default(),
                    });
                    let tap = self.sequence_register(&mut histories, i, age - at);
                    tick.push(assign(name, Expr::Ident(tap)));
                }
                previous = Some((age, name.clone()));
            }
            tick.push(assign(&counts[&0], start));
            if index > 0 && !overlap {
                tick.push(assign(&ready[index], int(0)));
            }
            // Each age with steps, the oldest attempts first: a miss fails
            // them, a match of the last step ends the subsequence.
            for (&age, name) in counts.iter().rev() {
                let conditions = steps
                    .iter()
                    .filter(|(at, _)| *at == age)
                    .map(|(_, expression)| self.multiclock_condition(*expression, clock))
                    .collect::<Converted<Vec<_>>>()?;
                let Some(matched) = conditions.into_iter().reduce(|left, right| Expr::Binary {
                    left: Box::new(left),
                    op: BinaryOp::LogicAnd,
                    right: Box::new(right),
                }) else {
                    continue;
                };
                let (body, name) = if overlap && age == 0 {
                    (&mut enter, &ready[index])
                } else {
                    (&mut tick, name)
                };
                let count = Expr::Ident(name.clone());
                let ended = if age < length {
                    Vec::new()
                } else if index + 1 == segments.len() {
                    vec![assign(
                        &passes,
                        add(Expr::Ident(passes.clone()), count.clone()),
                    )]
                } else if segments[index + 1].delay == 0 {
                    vec![assign(
                        &ready[index + 1],
                        add(Expr::Ident(ready[index + 1].clone()), count.clone()),
                    )]
                } else {
                    vec![
                        release(index + 1),
                        assign(&handoff_time[index + 1], clocking::timestamp()),
                        assign(
                            &held[index + 1],
                            add(Expr::Ident(held[index + 1].clone()), count.clone()),
                        ),
                    ]
                };
                let mut on_match = ended;
                if age == length {
                    on_match.push(assign(name, int(0)));
                }
                body.push(Stmt::If {
                    condition: not_equal(count.clone(), int(0)),
                    then_body: vec![Stmt::If {
                        condition: matched,
                        then_body: on_match,
                        else_body: vec![
                            assign(&fails, add(Expr::Ident(fails.clone()), count)),
                            assign(name, int(0)),
                        ],
                    }],
                    else_body: Vec::new(),
                });
            }
            // Advance once at the start of a tick, after all ##0
            // arrivals of the preceding tick have been counted.
            let mut advance = self.register_updates(histories)?;
            advance.extend(tick);
            observed.push(Stmt::If {
                condition: Expr::Ident(clock.ticked.clone()),
                then_body: advance,
                else_body: Vec::new(),
            });
            if overlap {
                // Only test the new attempts at age zero. Older attempts
                // and the sampled value functions have already advanced.
                if length > 0 {
                    enter.push(assign(
                        &counts[&0],
                        add(
                            Expr::Ident(counts[&0].clone()),
                            Expr::Ident(ready[index].clone()),
                        ),
                    ));
                    enter.push(assign(&ready[index], int(0)));
                }
                observed.push(Stmt::If {
                    condition: clocking::occurred(handoff_time[index].clone()),
                    then_body: enter,
                    else_body: Vec::new(),
                });
            }
        }
        for clock in clocks {
            self.multiclock_watchers.push(vec![
                Stmt::Local {
                    name: clock.count,
                    init: Some(int(0)),
                },
                Stmt::Loop {
                    kind: crate::procedural::LoopKind::Forever,
                    init: Vec::new(),
                    condition: None,
                    step: Vec::new(),
                    body: clock.body,
                },
            ]);
        }
        Ok(Multiclock {
            wake,
            observed,
            outcomes: Outcomes::Counts { passes, fails },
        })
    }
}
