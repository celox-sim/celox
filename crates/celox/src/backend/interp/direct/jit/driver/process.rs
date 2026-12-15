//! Compile a regular process whose only suspension is a leading event
//! control. Entry zero samples its sensitivity expressions. Entry one
//! runs the body first, then takes the same samples and rearms the wait.
use super::*;
use crate::backend::native::scalar_driver::block::Step;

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
            Action::Execute(Stmt::Store(i, pos, width, e)) => slice(p, *i, pos, *width, e)?,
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

// Form {old_high, rhs, old_low} before the single observed write. This
// preserves both planes of untouched bits even when rhs aliases the slice.
fn slice(p: &Program, i: usize, pos: &Expr, width: usize, rhs: &Expr) -> Option<Step> {
    let out = destination(&p.signals, i, &p.observer)?;
    let Op::Const(value, mask) = &pos.op else {
        return None;
    };
    if !mask.is_zero()
        || pos.width == 0
        || (pos.signed && value.bit(pos.width as u64 - 1))
        || width != rhs.width
    {
        return None;
    }
    let lo = value.to_usize()?;
    let end = lo.checked_add(width)?;
    let hi = usize::from(out.width).checked_sub(end)?;
    let mut e = Expression {
        signals: &p.signals,
        ops: Vec::with_capacity(16),
    };
    if hi > 0 {
        e.read(i, hi, end)?;
        e.ops.push(Emit::Save);
    }
    e.expression(rhs, 0)?;
    if hi > 0 {
        e.ops.push(Emit::Concat(width as u8));
    }
    if lo > 0 {
        e.ops.push(Emit::Save);
        e.read(i, lo, 0)?;
        e.ops.push(Emit::Concat(lo as u8));
    }
    Some(Step::Write(e.ops, out))
}
