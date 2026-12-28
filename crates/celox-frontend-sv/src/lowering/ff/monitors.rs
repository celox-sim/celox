//! History clocks of timed procedures and recognition of vacuous monitors.

use super::*;

/// Infer the clock of a timed procedure with a single leading wait
/// (IEEE 1800-2023 16.9.3, 16.14.6).
pub(in crate::lowering) fn timed_clock(
    pm: &procedural::ProcModule<'_>,
    process: &sv::ir::InitialProcess,
    body: &[sv::ir::Stmt],
) -> Option<Clock> {
    use celox_design::ProcessOp;
    use sv::ir::{Callee, EventEdge, Expr, LoopKind, Stmt, SystemFunction};
    // The analyzer wraps an always procedure in a forever loop.
    let body = match body {
        [
            Stmt::Loop {
                kind: LoopKind::Forever | LoopKind::Repeat(_),
                init,
                condition: None,
                step,
                body,
            },
        ] if init.is_empty() && step.is_empty() => body.as_slice(),
        body => body,
    };
    let (wait, rest) = body.split_first()?;
    let mut terms = HashSet::default();
    match wait {
        Stmt::WaitEvent(items) => {
            // A watcher counts a single subsequence clock, including
            // when a change or an event list specifies that clock (16.13).
            // The procedural clock inference restrictions do not apply.
            if process.is_synthetic()
                && process.clock_only_in_assertions()
                && !items.is_empty()
                && samples_without_waiting(pm, rest)
            {
                return Some(Clock::Single);
            }
            let [item] = items.as_slice() else {
                return edge_clock(pm, items, process.assertion_clock_uses(), rest);
            };
            if item.edge == EventEdge::Any {
                return None;
            }
            // An iff guard qualifies the event. History calls in the
            // control itself would need a separate clock.
            if item.iff.is_some()
                && sampled::history_calls(pm, std::slice::from_ref(wait)).0.iter().any(|(callee, _)| {
                    matches!(callee, Callee::System(function) if function.reads_sampled_values() && *function != SystemFunction::Sampled)
                })
            {
                return None;
            }
            // An assertion monitor has its own explicit clock.
            if matches!(
                rest.first(),
                Some(Stmt::AssertionRegion { reactive: false })
            ) && matches!(item.expr, Expr::Ident(_))
                && matches!(item.edge, EventEdge::Pos | EventEdge::Neg)
            {
                return Some(Clock::Single);
            }
            procedural::expr_idents(&item.expr, &mut terms);
        }
        // Clockvars have separate storage, so reading one is not a
        // second use of the event.
        Stmt::Eval(Expr::Call {
            callee: Callee::System(SystemFunction::Process(ProcessOp::WaitEvent)),
            args,
            ..
        }) => {
            let [Some(event)] = args.as_slice() else {
                return None;
            };
            if let Expr::Ident(name) = event {
                terms.insert(name.clone());
            } else {
                // A virtual modport selects one block when the wait
                // starts. Only the selected event is the clock. Reading
                // the handle to select a clockvar is allowed (16.14.6).
                terms.extend(event.virtual_member_signals()?);
            }
        }
        _ => return None,
    }
    if !samples_without_waiting(pm, rest) {
        return None;
    }
    if !process.clock_only_in_assertions() {
        let mentioned = clock_references(pm, rest);
        if terms.iter().any(|term| mentioned(term)) {
            return None;
        }
    }
    Some(Clock::Single)
}

/// An edge procedure can need an explicit wait, e.g. for a blocking
/// assertion action. Recover the unique clock from that wait, ignoring
/// assertion uses as in the original edge procedure (16.14.6).
fn edge_clock(
    pm: &procedural::ProcModule<'_>,
    items: &[sv::ir::EventItem],
    allowed: &[bool],
    rest: &[sv::ir::Stmt],
) -> Option<Clock> {
    use sv::ir::{EventEdge, Expr};
    if allowed.len() != items.len() || !samples_without_waiting(pm, rest) {
        return None;
    }
    let mentioned = clock_references(pm, rest);
    let mut clock = None;
    for (item, &only) in items.iter().zip(allowed) {
        // Keep a packed selection and its width and state conversions
        // when testing the edge (9.4.2). Don't repeat a call or other
        // side effect in the history guard.
        let mut source = &item.expr;
        while let Expr::Select { expr, .. }
        | Expr::Resize { expr, .. }
        | Expr::Unary {
            op: sv::ir::UnaryOp::ToTwoState,
            expr,
        } = source
        {
            source = expr;
        }
        if !matches!(source, Expr::Ident(_))
            || item.iff.is_some()
            || !matches!(item.edge, EventEdge::Pos | EventEdge::Neg)
        {
            return None;
        }
        if !only {
            // An index is also a term of the event expression (16.14.6).
            let mut terms = HashSet::default();
            procedural::expr_idents(&item.expr, &mut terms);
            if terms.iter().any(|term| mentioned(term)) {
                continue;
            }
        }
        if clock.is_some() {
            return None;
        }
        clock = Some(Clock::Edge {
            signal: Box::new(item.expr.clone()),
            rising: item.edge == EventEdge::Pos,
        });
    }
    clock
}

/// A term of the inferred clock cannot appear as either an operand
/// or an assignment target outside the exceptions in 16.14.6 c.2.
pub(in crate::lowering) fn clock_references<'a>(
    pm: &'a procedural::ProcModule<'_>,
    body: &[sv::ir::Stmt],
) -> impl Fn(&str) -> bool + 'a {
    let reads: HashSet<_> = pm
        .implicit_reads(body, true)
        .into_iter()
        .map(|atom| atom.id)
        .collect();
    let writes = pm.written_names(body);
    move |term| {
        pm.instance_aliases.any(term, |name| {
            writes.contains(name) || pm.id(name).is_some_and(|id| reads.contains(&id))
        })
    }
}

/// Inspect the calls that inherit this clock, including argument defaults.
/// A task that completes without waiting is allowed to read the history.
fn samples_without_waiting(pm: &procedural::ProcModule<'_>, body: &[sv::ir::Stmt]) -> bool {
    use celox_design::ProcessOp;
    use sv::ir::{Callee, Stmt, SystemFunction};
    fn waits(body: &[Stmt]) -> bool {
        body.iter().any(|s| {
            let mut timed = false;
            s.walk(&mut |s| {
                timed |= matches!(
                    s,
                    Stmt::Delay { .. }
                        | Stmt::WaitEvent(_)
                        | Stmt::Wait(_)
                        | Stmt::WaitImplicit { .. }
                        | Stmt::WaitFork
                );
            });
            timed
        })
    }
    if waits(body) {
        return false;
    }
    let mut samples = false;
    for (callee, _) in sampled::history_calls(pm, body).0 {
        match callee {
            Callee::Subroutine(name)
                if pm
                    .subroutine(&name)
                    .is_some_and(|task| task.is_task && waits(&task.body)) =>
            {
                return false;
            }
            // Named event controls and blocking methods are calls in the IR.
            Callee::System(SystemFunction::Process(
                ProcessOp::WaitEvent
                | ProcessOp::WaitTriggered
                | ProcessOp::WaitOrder
                | ProcessOp::TriggerOnEvent
                | ProcessOp::Await
                | ProcessOp::Suspend
                | ProcessOp::SemaphoreGet
                | ProcessOp::MailboxPut
                | ProcessOp::MailboxGet
                | ProcessOp::MailboxPeek,
            )) => return false,
            Callee::System(function) => samples |= function.reads_sampled_values(),
            _ => {}
        }
    }
    samples
}

/// Capture gates immediately after the single wait recognized by
/// `timed_clock`, before assignments or assertion actions. Each completed
/// iteration advances history, even on a disabled assertion tick.
pub(in crate::lowering) fn with_timed_history(
    body: &[sv::ir::Stmt],
    gates: Vec<sv::ir::Stmt>,
    updates: Vec<sv::ir::Stmt>,
) -> Vec<sv::ir::Stmt> {
    use sv::ir::Stmt;
    let mut body = body.to_vec();
    if let [Stmt::Loop { body, step, .. }] = body.as_mut_slice() {
        body.splice(1..1, gates);
        step.extend(updates);
    } else {
        // Direct lowering strips the always loop before lowering its body.
        body.splice(1..1, gates);
        body.extend(updates);
    }
    body
}

/// Whether `body` is a module-level concurrent assertion that can never
/// fail in two-state mode and whose pass action does nothing observable:
/// its predicate is true on every tick, so the monitor process, its region
/// transitions and its sampled-value readers can all be dropped. Anything
/// not in exactly that shape keeps its process.
pub(in crate::lowering) fn vacuous_two_state_monitor(body: &[sv::ir::Stmt]) -> bool {
    use sv::ir::{LoopKind, Stmt};
    let [
        Stmt::Loop {
            kind: LoopKind::Forever,
            init,
            condition: None,
            body: inner,
            ..
        },
    ] = body
    else {
        return false;
    };
    if !init.is_empty() {
        return false;
    }
    let [
        Stmt::WaitEvent(_),
        Stmt::AssertionRegion { reactive: false },
        rest @ ..,
    ] = inner.as_slice()
    else {
        return false;
    };
    let decision = match rest {
        // `disable iff` wraps the decision; it can only suppress attempts,
        // never make a true predicate fail. The guard itself is evaluated
        // on every tick, so it may only be discarded when it calls
        // nothing: an effectful guard (a state-updating function,
        // `$urandom`, ...) must keep its evaluation.
        [
            Stmt::If {
                condition: guard,
                then_body,
                else_body,
            },
        ] if then_body.is_empty() && else_body.len() == 1 && !expr_calls(guard, &mut |_| true) => {
            &else_body[0]
        }
        [decision] => decision,
        _ => return false,
    };
    let Stmt::If {
        condition,
        then_body,
        ..
    } = decision
    else {
        return false;
    };
    then_body
        .iter()
        .all(|stmt| matches!(stmt, Stmt::AssertionRegion { .. }))
        && two_state_condition_always_true(condition)
}

/// Whether `expr` is true on every evaluation in two-state mode, where no
/// stored value carries unknown bits. Only the shapes proved here count;
/// everything else is left to runtime evaluation.
pub(super) fn two_state_condition_always_true(expr: &sv::ir::Expr) -> bool {
    use sv::ir::{BinaryOp, Callee, Expr, SystemFunction, UnaryOp};
    if let Some((value, mask)) = two_state_literal(expr) {
        return mask.is_zero() && !value.is_zero();
    }
    match expr {
        // Truthiness-preserving wrappers the assertion transform puts
        // around a Boolean predicate: sampled in Preponed, converted to
        // two-state and reduced to one bit.
        Expr::Unary {
            op: UnaryOp::RedOr | UnaryOp::Plus | UnaryOp::ToTwoState,
            expr,
        } => two_state_condition_always_true(expr),
        Expr::Call {
            callee: Callee::System(SystemFunction::Sampled),
            args,
            ..
        } if args.len() == 1 => args[0]
            .as_ref()
            .is_some_and(two_state_condition_always_true),
        // `known !== <literal with X/Z>` (or mirrored) can never be an
        // exact match for the literal, whatever the known side holds
        // (IEEE 1800-2023 11.4.10): extending either side to the common
        // width keeps the literal's unknown bits and adds none to the
        // known side.
        Expr::Binary {
            left,
            op: BinaryOp::NeCase,
            right,
        } => {
            (two_state_literal(left).is_some_and(|(_, mask)| !mask.is_zero())
                && two_state_mask_zero(right))
                || (two_state_literal(right).is_some_and(|(_, mask)| !mask.is_zero())
                    && two_state_mask_zero(left))
        }
        Expr::Binary {
            left,
            op: BinaryOp::LogicAnd,
            right,
        } => two_state_condition_always_true(left) && two_state_condition_always_true(right),
        _ => false,
    }
}

/// Whether `expr` provably carries no unknown bits in two-state mode.
/// Stored values are two-state there, so unknown bits can only come from
/// a literal that carries them or from an operation that produces them
/// out of known operands; both are refused here, as is anything whose
/// result this function cannot bound.
pub(super) fn two_state_mask_zero(expr: &sv::ir::Expr) -> bool {
    use sv::ir::{BinaryOp, Callee, Expr, SystemFunction, UnaryOp};
    match expr {
        Expr::Literal(_) => two_state_literal(expr).is_some_and(|(_, mask)| mask.is_zero()),
        Expr::Ident(_) => true,
        // A sampled or past value is its first operand's value, so a
        // literal operand that carries unknown bits carries them through.
        Expr::Call {
            callee: Callee::System(SystemFunction::Sampled | SystemFunction::Past),
            args,
            ..
        } => args
            .first()
            .and_then(Option::as_ref)
            .is_some_and(two_state_mask_zero),
        Expr::Call { .. } => false,
        // `inside` compares with `==?` and the relational operators, which
        // are unknown when an operand is (11.4.13).
        Expr::Inside { expr, items } => {
            two_state_mask_zero(expr)
                && items
                    .iter()
                    .flat_map(sv::ir::InsideItem::exprs)
                    .all(two_state_mask_zero)
        }
        Expr::Unary { op, expr } => matches!(op, UnaryOp::ToTwoState) || two_state_mask_zero(expr),
        Expr::Binary { left, op, right } => match op {
            BinaryOp::EqCase | BinaryOp::NeCase => true,
            // A zero divisor, or zero raised to a negative power, gives X
            // from known operands (11.4.3).
            BinaryOp::Div | BinaryOp::Mod | BinaryOp::Pow => false,
            _ => two_state_mask_zero(left) && two_state_mask_zero(right),
        },
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            two_state_mask_zero(condition)
                && two_state_mask_zero(then_expr)
                && two_state_mask_zero(else_expr)
        }
        Expr::Concat(parts) => parts.iter().all(two_state_mask_zero),
        Expr::RepeatConcat { parts, .. } => parts.iter().all(two_state_mask_zero),
        Expr::Resize { expr, .. } => two_state_mask_zero(expr),
        // A select outside its operand's bounds, or at an unknown
        // position, reads X whatever the operand holds (11.5.1, 7.4.5),
        // and the bounds are not known here.
        Expr::Select { .. } => false,
    }
}

/// The `(value, unknown mask)` of a sized literal; `None` for anything
/// else. Constant operators are deliberately not folded here: their
/// operands take their width and signedness from the enclosing
/// expression (11.6, 11.8), which only the lowering tracks. An unbased
/// unsized literal is sized by that context too (5.7.1).
pub(super) fn two_state_literal(expr: &sv::ir::Expr) -> Option<(BigUint, BigUint)> {
    let sv::ir::Expr::Literal(text) = expr else {
        return None;
    };
    let text = text.trim();
    if text.len() == 2 && text.starts_with('\'') {
        return None;
    }
    let literal = sv::typecheck::parse_integral_literal(text)?;
    Some((literal.value, literal.mask))
}
