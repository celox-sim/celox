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
/// Before that distinction is lost, check each event expression for
/// uses outside assertions (16.14.6 c.2). Leave the ordinary inference
/// path alone for procedures without assertions.
pub(in crate::ast) fn assertion_clock_uses(
    procedure: &Procedure,
    native: &Declarations,
) -> Vec<bool> {
    let mut event = None;
    let mut spans = Vec::new();
    for &id in &procedure.authored_statements {
        let stmt = native.statement(id);
        match stmt.kind {
            StatementKind::Assertion { .. } => spans.push(stmt.tokens),
            StatementKind::Timing { control, .. } => {
                if event.replace(native.timing_control(control)).is_some() {
                    return Vec::new();
                }
            }
            _ => {}
        }
    }
    let Some(event) = event else {
        return Vec::new();
    };
    if spans.is_empty() {
        return Vec::new();
    }
    spans.push(event.tokens);
    let Some(other) = outside_terms(native, native.statement(procedure.body).tokens, spans) else {
        return Vec::new();
    };
    let tokens = native.token_slice();
    let allowed = |expr| {
        let Some(terms) = tokens.get_range(native.expression(expr).tokens.range()) else {
            return false;
        };
        let mut names = terms.filter_map(|token| token.identifier()).peekable();
        names.peek().is_some() && names.all(|name| !other.contains(name))
    };
    match &event.kind {
        TimingControlKind::Event(EventControl::Named(expr)) => vec![allowed(*expr)],
        TimingControlKind::Event(EventControl::Items(items)) => {
            items.iter().map(|item| allowed(item.expression)).collect()
        }
        _ => Vec::new(),
    }
}

/// A call outside an assertion can use the clock without spelling its
/// name in the procedure. Check it before the process is lowered to a
/// kernel or retained as an edge-triggered process (16.14.6 c.2).
pub(super) fn check_indirect_clock_uses(
    process: &mut FfProcess,
    definitions: &HashMap<&str, &Subroutine>,
) {
    let assertions = std::mem::take(&mut process.assertion_calls);
    if definitions.is_empty() || !process.events.iter().any(|event| event.only_in_assertions) {
        return;
    }
    // The same subroutine can be used both inside and outside assertions.
    // Subtract occurrences, distinguishing calls that evaluate defaults.
    let mut counts = HashMap::default();
    for call in assertions {
        *counts.entry(call).or_insert(0usize) += 1;
    }
    let mut roots = final_procedures::walk_calls(process.body.iter());
    roots.calls.retain(|call| {
        if let Some(count) = counts.get_mut(call)
            && *count != 0
        {
            *count -= 1;
            return false;
        }
        true
    });

    let mut pending = vec![roots];
    let mut visited = HashSet::default();
    let mut reads = HashSet::default();
    let mut writes = HashSet::default();
    while let Some(calls) = pending.pop() {
        let (_, _, callees, defaults) = final_procedures::expand(&calls, definitions);
        let mut read = |expr: &Expr| {
            procedural_assigns::reads(expr, &mut |name| {
                reads.insert(name.to_owned());
            })
        };
        for default in defaults {
            read(default);
        }
        for name in callees {
            let Some(sub) = definitions.get(name.as_str()) else {
                continue;
            };
            if !visited.insert(&sub.name) {
                continue;
            }
            let body = sub.body.iter().chain(&sub.sensitivity_body);
            for stmt in body.clone() {
                stmt.visit(
                    &mut read,
                    &mut |lhs| {
                        writes.insert(lhs.name().to_owned());
                    },
                    &mut |_| {},
                );
            }
            pending.push(final_procedures::walk_calls(body));
        }
    }
    for event in &mut process.events {
        if reads.contains(&event.signal) || writes.contains(&event.signal) {
            event.only_in_assertions = false;
        }
    }
}

/// Collect the identifiers outside the assertions and, if present,
/// the clocking event. Scan the body just once for all events. Nested
/// assertions can overlap.
fn outside_terms(
    native: &Declarations,
    range: celox_sv_syntax::TokenRange,
    mut spans: Vec<celox_sv_syntax::TokenRange>,
) -> Option<HashSet<&str>> {
    let tokens = native.token_slice();
    let mut names = HashSet::default();
    spans.sort_unstable_by_key(|span| span.start);
    let mut start = range.start;
    for span in spans {
        if start < span.start {
            names.extend(
                tokens
                    .get_range(start..span.start)?
                    .filter_map(|token| token.identifier()),
            );
        }
        start = start.max(span.end);
    }
    names.extend(
        tokens
            .get_range(start..range.end)?
            .filter_map(|token| token.identifier()),
    );
    Some(names)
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
        if infer && outside_terms(native, range, assertions)?.contains(event.1) {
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
