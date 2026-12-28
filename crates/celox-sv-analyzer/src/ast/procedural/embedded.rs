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

/// An immediate assertion becomes an ordinary conditional in the IR.
/// Before that distinction is lost, check whether the only other mentions
/// of a single clock's terms are inside assertions (16.14.6 c.2).
pub(in crate::ast) fn clock_only_in_assertions(
    procedure: &Procedure,
    native: &Declarations,
) -> bool {
    let mut event = None;
    let mut spans = Vec::new();
    for &id in &procedure.authored_statements {
        let stmt = native.statement(id);
        match stmt.kind {
            StatementKind::Assertion { .. } => spans.push(stmt.tokens),
            StatementKind::Timing { control, .. } => {
                if event.replace(native.timing_control(control)).is_some() {
                    return false;
                }
            }
            _ => {}
        }
    }
    let Some(event) = event else {
        return false;
    };
    if spans.is_empty() {
        return false;
    }
    let expr = match &event.kind {
        TimingControlKind::Event(EventControl::Named(expr)) => *expr,
        TimingControlKind::Event(EventControl::Items(items)) => {
            let [item] = items.as_slice() else {
                return false;
            };
            item.expression
        }
        _ => return false,
    };
    let tokens = native.token_slice();
    let Some(terms) = tokens.get_range(native.expression(expr).tokens.range()) else {
        return false;
    };
    let terms: HashSet<_> = terms.filter_map(|token| token.identifier()).collect();
    if terms.is_empty() {
        return false;
    }
    spans.push(event.tokens);
    only_in_spans(
        native,
        native.statement(procedure.body).tokens,
        spans,
        |name| terms.contains(name),
    )
}

/// Check a source range while omitting the assertions and, if present,
/// the clocking event itself. Nested assertions can overlap.
fn only_in_spans(
    native: &Declarations,
    range: celox_sv_syntax::TokenRange,
    mut spans: Vec<celox_sv_syntax::TokenRange>,
    is_term: impl Fn(&str) -> bool,
) -> bool {
    let tokens = native.token_slice();
    let uses_term = |start, end| {
        tokens
            .get_range(start..end)
            .is_none_or(|items| items.filter_map(|token| token.identifier()).any(&is_term))
    };
    spans.sort_unstable_by_key(|span| span.start);
    let mut start = range.start;
    for span in spans {
        if start < span.start && uses_term(start, span.start) {
            return false;
        }
        start = start.max(span.end);
    }
    !uses_term(start, range.end)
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
        if infer && !only_in_spans(native, range, assertions, |name| name == event.1) {
            return None;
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
