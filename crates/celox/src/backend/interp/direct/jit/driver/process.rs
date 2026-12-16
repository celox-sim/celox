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
