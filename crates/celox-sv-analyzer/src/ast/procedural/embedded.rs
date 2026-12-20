//! Single-tick procedural concurrent assertions (IEEE 1800-2023 16.14.6).
use super::*;
use celox_sv_syntax::{
    AssertionHeader, Declarations, EventControl, ExprKind, Procedure, ProcedureKind, StatementKind,
    TimingControlId, TimingControlKind, TimingEdge,
};

/// With no loop, fork, or intervening suspension each assertion can be
/// reached at most once per activation. Its pending instance needs one
/// bit, shared by the procedure and the monitor for that statement.
pub(super) struct EmbeddedAssertions {
    pub clock: TimingControlId,
    pending: Vec<(String, Vec<Stmt>)>,
}

fn edge(native: &Declarations, clock: TimingControlId) -> Option<(TimingEdge, &str)> {
    let TimingControlKind::Event(EventControl::Items(items)) = &native.timing_control(clock).kind
    else {
        return None;
    };
    let [item] = items.as_slice() else {
        return None;
    };
    if item.iff.is_some() || !matches!(item.edge, TimingEdge::Pos | TimingEdge::Neg) {
        return None;
    }
    let ExprKind::Name(name) = &native.expression(item.expression).kind else {
        return None;
    };
    Some((item.edge, name.value()))
}

impl EmbeddedAssertions {
    /// Only accept a single leading edge that also clocks every assertion.
    /// A different clock needs a queue that can outlive the current tick.
    pub fn of(procedure: &Procedure, native: &Declarations) -> Option<Self> {
        if procedure.kind != ProcedureKind::Always {
            return None;
        }
        let StatementKind::Timing { control, body } = native.statement(procedure.body).kind else {
            return None;
        };
        let event = edge(native, control)?;
        let mut infer = false;
        let mut assertions = Vec::new();
        let mut work = vec![(body, false)];
        while let Some((id, action)) = work.pop() {
            let statement = native.statement(id);
            let child_action = match &statement.kind {
                StatementKind::Empty
                | StatementKind::Block { .. }
                | StatementKind::Conditional { .. }
                | StatementKind::Case { .. }
                | StatementKind::Assignment { timing: None, .. } => action,
                // Existing concurrent-action validation checks the callees.
                StatementKind::Expression(_) if action => true,
                StatementKind::Assertion {
                    keyword,
                    header:
                        AssertionHeader::Concurrent {
                            property,
                            module_item: false,
                            ..
                        },
                    ..
                } if !action && keyword != "expect" => {
                    if property.sequence.is_some() || property.until.is_some() {
                        return None;
                    }
                    if let Some(clock) = property.clock {
                        if edge(native, clock)? != event {
                            return None;
                        }
                    } else {
                        infer = true;
                    }
                    assertions.push(statement.tokens);
                    true
                }
                // In particular, no local declarations (automatic values
                // require capture), waits, calls of tasks, loops or forks.
                _ => return None,
            };
            work.extend(statement.kind.children().map(|id| (id, child_action)));
        }
        if assertions.is_empty() {
            return None;
        }
        let tokens = native.token_slice();
        let range = native.statement(body).tokens;
        // Pattern variables and const casts also need capture at the point
        // of queuing (16.14.6.1).
        if tokens
            .get_range(range.range())?
            .any(|t| matches!(t.text, "const" | "matches"))
        {
            return None;
        }
        if infer {
            // The signal of the inferred event must not occur in the body
            // except inside assertions (16.14.6). With declarations and
            // pattern variables excluded, nothing can shadow its name.
            assertions.sort_unstable_by_key(|span| span.start);
            let uses_clock = |start, end| {
                tokens
                    .get_range(start..end)
                    .is_none_or(|mut items| items.any(|t| t.identifier() == Some(event.1)))
            };
            let mut start = range.start;
            for span in assertions {
                if uses_clock(start, span.start) {
                    return None;
                }
                start = span.end;
            }
            if uses_clock(start, range.end) {
                return None;
            }
        }
        Some(Self {
            clock: control,
            pending: Vec::new(),
        })
    }

    /// Reaching the statement queues it in the Active region. The
    /// procedure continues immediately, including subsequent NBA writes.
    pub fn enqueue(&mut self, pending: String, decision: Vec<Stmt>) -> Stmt {
        let enqueue = mark(&pending, true);
        self.pending.push((pending, decision));
        enqueue
    }

    /// Clear the queue when the procedure resumes (16.14.6.2). Independent
    /// monitors sample at every edge, including ticks at which the procedure
    /// skips the statement, so histories such as $fell continue to advance.
    /// Only pending instances mature in Observed and run actions in Reactive.
    pub fn monitors(self, body: &mut Vec<Stmt>) -> Converted<Vec<Vec<Stmt>>> {
        let Some(wait @ Stmt::WaitEvent(_)) = body.first().cloned() else {
            return Err(unsupported("procedural concurrent assertion clock"));
        };
        body.splice(1..1, self.pending.iter().map(|(name, _)| mark(name, false)));
        Ok(self
            .pending
            .into_iter()
            .map(|(name, action)| {
                vec![Stmt::Loop {
                    kind: LoopKind::Forever,
                    init: Vec::new(),
                    condition: None,
                    step: Vec::new(),
                    body: vec![
                        wait.clone(),
                        Stmt::AssertionRegion { reactive: false },
                        Stmt::If {
                            condition: Expr::Ident(name),
                            then_body: action,
                            else_body: Vec::new(),
                        },
                    ],
                }]
            })
            .collect())
    }
}

fn mark(name: &str, value: bool) -> Stmt {
    Stmt::Assign {
        lhs: LValue::Ident(name.to_owned()),
        rhs: Expr::Literal(if value { "1'b1" } else { "1'b0" }.into()),
        nonblocking: false,
    }
}
