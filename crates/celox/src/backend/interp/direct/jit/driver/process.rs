//! Compile a regular process whose only suspension is a leading event
//! control. Entry zero samples its sensitivity expressions. Entry one
//! runs the body first, then takes the same samples and rearms the wait.
use super::*;

pub(in crate::backend::interp::direct::jit) fn compile(
    p: &Program,
    id: usize,
    size: usize,
) -> Option<HotspotCode> {
    let k = p.kernels.get(id)?;
    if k.loop_count.is_some() || !p.rearms_first_wait(id) {
        return None;
    }
    let actions = &k.process.actions;
    let wait = actions.iter().position(|a| matches!(a, Action::Wait(0)))?;
    if k.continuations != [0, wait + 1] || actions.len() > 4096 {
        return None;
    }
    let resume = plain(k.resume)?;
    let delay = plain(k.delay)?;
    let status = plain(k.status)?;
    let mut steps = Vec::with_capacity(actions.len() + 3);
    // One branch replaces Wait. Body instruction pc maps to pc - wait.
    // A jump just past the body lands at the first sample.
    let arm = actions.len() - wait;
    steps.push(Step::Unless(
        vec![
            Emit::Read(resume.offset.try_into().ok()?, 0, 0),
            Emit::Truncate(resume.width),
        ],
        arm,
    ));
    let expression = |expr: &Expr| {
        let mut e = Expression {
            signals: &p.signals,
            ops: Vec::with_capacity(12),
        };
        e.expression(expr, 0)?;
        Some(e.ops)
    };
    let write = |expr: &Expr, out: Output| {
        if expr.width != usize::from(out.width) {
            return None;
        }
        Some(Step::Write(expression(expr)?, out))
    };
    for action in actions[wait + 1..].iter().chain(&actions[..wait]) {
        let step = match action {
            Action::Assign(i, e) => write(e, destination(&p.signals, *i, &p.observer)?)?,
            Action::Execute(Stmt::Store(i, pos, width, e)) if *width == e.width => {
                slice(&p.signals, &p.observer, *i, pos, *width, expression(e)?)?
            }
            // Sampling a baseline must not publish a value change.
            Action::Sample(i, e) => write(e, plain(*p.signals.get(*i)?)?)?,
            Action::Jump(to) if *to <= actions.len() => Step::Jump(to.checked_sub(wait)?),
            Action::IfFalse(e, to) if *to <= actions.len() => {
                Step::Unless(expression(e)?, to.checked_sub(wait)?)
            }
            _ => return None,
        };
        steps.push(step);
    }
    for (to, value) in [
        (resume, 1),
        (delay, 0),
        (status, ProcessStatus::Wait.code()),
    ] {
        steps.push(Step::Write(vec![Emit::Constant(u64::from(value), 0)], to));
    }
    HotspotCode::scalar_block(&steps, size)
}

// The assertion scheduler must see both yields, including the Reactive
// yield on success. Only the condition runs in Observed. A failure leaves
// the report pending in the image until the Reactive invocation.
pub(in crate::backend::interp::direct::jit) fn assertion(
    p: &Program,
    id: usize,
    size: usize,
) -> Option<HotspotCode> {
    let k = p.kernels.get(id)?;
    let a = &k.process;
    if !a.repeats
        || !a.assertion
        || a.kind != celox_design::ProcessKind::Regular
        || a.deadline.is_some()
        || a.program.is_some()
        || a.frame.is_some()
        || a.waits.len() != 1
        || k.loop_count.is_some()
        || k.continuations != [0, 1, 2, 4, 6]
    {
        return None;
    }
    let [
        Action::Wait(0),
        Action::AssertionRegion { reactive: false },
        Action::IfFalse(condition, 5),
        Action::AssertionRegion { reactive: true },
        Action::Jump(7),
        Action::AssertionRegion { reactive: true },
        Action::Emit(site, _),
    ] = a.actions.as_slice()
    else {
        return None;
    };
    if p.sites.get(*site)?.0 == RuntimeEventKind::Finish
        || k.resume.width != 16
        || k.resume.is_4state
    {
        return None;
    }
    let resume = plain(k.resume)?;
    let delay = plain(k.delay)?;
    let status = plain(k.status)?;
    let mut emit = Expression {
        signals: &p.signals,
        ops: Vec::with_capacity(12),
    };
    emit.expression(condition, 0)?;
    let offset = i32::try_from(resume.offset).ok()?;
    let at = |id| {
        vec![
            Emit::Read(offset, 0, 0),
            Emit::Truncate(16),
            Emit::Save,
            Emit::Constant(id, 0),
            Emit::Compare {
                case: false,
                not: false,
            },
        ]
    };
    let put = |dst: Output, val: u8| Step::Write(vec![Emit::Constant(val.into(), 0)], dst);
    const OBSERVED: usize = 4;
    const FAIL: usize = 8;
    const REACTIVE: usize = 9;
    const REARM: usize = 11;
    const END: usize = 14;
    let steps = [
        // Entry 1: the clock event has fired.
        Step::Unless(at(1), OBSERVED),
        put(resume, 2),
        put(status, ProcessStatus::AssertionObserved.code()),
        Step::Jump(END),
        // Entry 2: evaluate against the sampled values.
        Step::Unless(at(2), REARM),
        Step::Unless(emit.ops, FAIL),
        put(resume, 3),
        Step::Jump(REACTIVE),
        put(resume, 4),
        put(status, ProcessStatus::AssertionReactive.code()),
        Step::Jump(END),
        // Entry 0 (initial), 3 (pass), or 4 (report delivered).
        put(resume, 1),
        put(delay, 0),
        put(status, ProcessStatus::Wait.code()),
    ];
    HotspotCode::scalar_block(&steps, size)
}
