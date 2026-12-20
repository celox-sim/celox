//! A function can start a detached child. Execute the call at its position
//! in the caller's action sequence so the runtime can fork the activation.
//! Every call opens fresh argument and local cells inherited by its children.

use super::*;

pub(super) fn capture(plan: &mut Plan, process: &mut Process, expr: &mut Expr) -> Option<()> {
    if matches!(expr.op, Op::Const(..)) {
        return Some(());
    }
    let (dest, read) = control::slot(plan, expr, "operand")?;
    if let Op::Read(i) = expr.op {
        plan.variables[dest].metadata.value_kind = plan.variables[i].value_kind;
    }
    process.frame.as_mut()?.private.push(dest);
    process
        .actions
        .push(Action::Assign(dest, std::mem::replace(expr, read)));
    Some(())
}

pub(super) fn expand(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    expr: &mut Expr,
) -> Option<()> {
    match &mut expr.op {
        Op::Invoke(call) => {
            // Evaluate actuals in the caller before opening any formal.
            for arg in &mut call.arguments {
                expand(plan, context, process, arg)?;
                capture(plan, process, arg)?;
            }
            let Some(&declaration) = context.detached.get(&call.function) else {
                return Some(());
            };
            let sub = declaration.resolve(context.module);
            let [body @ .., Stmt::Return(Some(result))] = sub.body.as_slice() else {
                return None;
            };
            context.pending_forks = context.pending_forks.checked_sub(1)?;
            let siblings = std::mem::take(&mut context.pending_forks);
            context.expanding.push(call.function);
            for (param, arg) in sub.params.iter().zip(std::mem::take(&mut call.arguments)) {
                tasks::open_local(context, process, &param.name)?;
                process
                    .actions
                    .push(Action::Assign(context.lookup(&param.name)?, arg));
            }
            let parent = context.locations.enter(body);
            block(plan, context, body, process, &mut Scope::default())?;
            context.locations.leave(parent, declaration);
            let (_, mut value) =
                context.assignment(sub.return_var.as_deref()?, result, Driver::Comb)?;
            if context.pending_forks != 0 {
                return None;
            }
            capture(plan, process, &mut value)?;
            context.expanding.pop();
            context.pending_forks = siblings;
            *expr = value;
        }
        Op::Unary(_, value) | Op::Select(value, _) => expand(plan, context, process, value)?,
        Op::Binary(op, left, right) if !matches!(op, BinaryOp::LogicAnd | BinaryOp::LogicOr) => {
            expand(plan, context, process, left)?;
            if context.pending_forks != 0 {
                capture(plan, process, left)?;
                expand(plan, context, process, right)?;
            }
        }
        Op::CountBits(parts) | Op::Concat(parts) => {
            for arg in parts {
                expand(plan, context, process, arg)?;
                if context.pending_forks != 0 {
                    capture(plan, process, arg)?;
                }
            }
        }
        _ => {}
    }
    Some(())
}
