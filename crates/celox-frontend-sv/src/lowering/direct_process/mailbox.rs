//! Bind mailbox messages once, then retry only the host operation when
//! the scheduler resumes a blocked sender or receiver.
use super::*;
use celox_design::{HostRequestKind, HostRequestValue, ProcessOp, ValueKind};
use sv::ir::Expr as SourceExpr;

fn input(
    plan: &mut Plan,
    process: &mut Process,
    value: Expr,
    kind: ValueKind,
    four_state: bool,
) -> Option<HostRequestValue<usize>> {
    let (mut arg, _) = host::cell(plan, process, "mailbox_arg", &value, kind)?;
    arg.signed = false;
    plan.variables[arg.id].metadata.is_4state = four_state;
    process.actions.push(Action::Assign(arg.id, value));
    Some(arg)
}

pub(super) fn request(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    op: ProcessOp,
    args: &[Option<SourceExpr>],
    scope: Option<&mut Scope>,
) -> Option<Expr> {
    use ProcessOp::*;
    let arg = |n: usize| args.get(n)?.as_ref();
    let create = op == MailboxNew;
    let first = context.expr(arg(0)?, Some(32))?;
    let mut inputs = vec![input(
        plan,
        process,
        first,
        if create {
            ValueKind::Bits
        } else {
            ValueKind::ObjRef
        },
        false,
    )?];
    let mut status = control::integer(32, 0);
    status.signed = !create;
    let (result, read) = host::cell(
        plan,
        process,
        "mailbox_status",
        &status,
        if create {
            ValueKind::ObjRef
        } else {
            ValueKind::Bits
        },
    )?;
    plan.variables[result.id].metadata.is_4state = false;
    let mut outputs = vec![result];
    let mut commit = None;
    let mut strings = Vec::new();
    if create {
        let layout = context.expr(arg(1)?, Some(64))?;
        inputs.push(input(plan, process, layout, ValueKind::Bits, false)?);
    } else if op != MailboxNum {
        let ff::process::MailboxPayload {
            width,
            signed,
            four_state,
            kind,
            float: _,
            tag,
        } = ff::process::mailbox_payload(args, context.four_state)?;
        strings.extend(tag.map(str::to_owned));
        if matches!(op, MailboxPut | MailboxTryPut) {
            let value = match kind {
                ValueKind::StrRef => context.string_value(arg(1)?)?,
                _ => context.expr(arg(1)?, Some(width))?,
            };
            inputs.push(input(plan, process, value, kind, four_state)?);
        } else {
            let message = host::Message {
                width,
                signed,
                kind,
                four_state,
            };
            let (dest, write) = destination(plan, context, process, op, args, message)?;
            outputs.push(dest);
            commit = Some(write);
        }
    }
    let retry = process.actions.len();
    host::call(
        process,
        HostRequestKind::Process,
        op as u32,
        inputs,
        outputs,
        strings,
    )?;
    context.locations.direct_request(plan, process);
    let success = Expr {
        width: 1,
        signed: false,
        op: Op::Binary(
            BinaryOp::GtS,
            Box::new(read.clone()),
            Box::new(control::integer(32, 0)),
        ),
    };
    if matches!(op, MailboxPut | MailboxGet | MailboxPeek) {
        if let Some(scope) = scope {
            scope.check_disabled(&mut process.actions);
        }
        process
            .actions
            .push(Action::IfFalse(success.clone(), retry));
    }
    if let Some(write) = commit {
        process.actions.push(Action::Execute(DirectStmt::If(
            success,
            vec![write],
            vec![],
        )));
    }
    Some(read)
}

/// Scalar messages and container elements can use the same destination as
/// other host requests. An unpacked structure can have several destinations
/// even when the mailbox transports it as a single record handle.
fn destination(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    op: ProcessOp,
    args: &[Option<SourceExpr>],
    message: host::Message,
) -> Option<(HostRequestValue<usize>, DirectStmt)> {
    use ff::process::{
        mailbox_indices, mailbox_properties, mailbox_stores, mailbox_target, mailbox_value,
    };

    let (target, record) = mailbox_target(args.get(1)?.as_ref()?);
    let mut address = Vec::new();
    let staged =
        context.locations.enabled() && matches!(op, ProcessOp::MailboxGet | ProcessOp::MailboxPeek);
    let bound = mailbox_indices(target, staged, |index| {
        if context.constant(index).is_some() {
            return Ok(index.clone());
        }
        let mut source = expr_from_const_expr_with_calls(index, true).ok_or(())?;
        requests::stage(plan, context, process, &mut source).ok_or(())?;
        let mut value = context.expr(&source, None).ok_or(())?;
        if matches!(value.op, Op::Const(..)) {
            return Ok(index.clone());
        }
        detached::capture(plan, process, &mut value).ok_or(())?;
        if staged && let Op::Read(id) = value.op {
            address.push(plan.variables[id].id);
        }
        context
            .temporary(plan, value, None)
            .and_then(|e| e.to_const())
            .ok_or(())
    })
    .ok()?;
    let target = bound.as_ref();
    let guards = procedural::tagged_actual_guards(target);
    if record.is_none() && !matches!(target, SourceExpr::Concat(_)) && guards.is_empty() {
        let destination = host::capture_destination(
            plan,
            context,
            process,
            target,
            Some(message),
            true,
            staged.then_some(&mut address),
        )?;
        context.locations.mailbox_destination(op, address);
        return Some(destination);
    }

    let mut shape = control::integer(message.width, 0);
    shape.signed = message.signed;
    let (mut output, read) = host::cell(plan, process, "mailbox_record", &shape, message.kind)?;
    // The host transfers the exact payload. Extend it at the assignment.
    output.signed = false;
    plan.variables[output.id].metadata.is_4state = message.four_state;
    let value = context.temporary(plan, read, None)?;
    let mut value = mailbox_value(record, value);
    let mut writes = Vec::new();
    if record.is_some() {
        // Only decode a successful read, once, before updating any leaf.
        let payload = context.expr(&value, None)?;
        let (temp, read) = host::cell(plan, process, "mailbox_payload", &payload, ValueKind::Bits)?;
        writes.push(DirectStmt::Assign(temp.id, payload));
        value = context.temporary(plan, read, None)?;
    }

    if let Some(properties) = mailbox_properties(target, args) {
        let fields = properties
            .capture(|receiver| {
                let receiver = context.expr(receiver, Some(32)).ok_or(())?;
                let (owner, read) =
                    host::cell(plan, process, "mailbox_owner", &receiver, ValueKind::ObjRef)
                        .ok_or(())?;
                if staged {
                    address.push(plan.variables[owner.id].id);
                }
                process.actions.push(Action::Assign(owner.id, receiver));
                context.temporary(plan, read, None).ok_or(())
            })
            .ok()?;
        for store in mailbox_stores(fields, value, message.signed) {
            writes.push(DirectStmt::Eval(context.expr(&store, None)?));
        }
    } else {
        // Check the active tag before waiting and again on a successful
        // transfer. No destination may be updated if a guard fails.
        for guard in guards {
            let site = access_check(context, sv::ir::AccessCheck::TaggedMember);
            let check = DirectStmt::Eval(Expr {
                width: 1,
                signed: false,
                op: Op::Checked(
                    site,
                    Box::new(context.condition(&guard)?),
                    Box::new(control::integer(1, 0)),
                ),
            });
            process.actions.push(Action::Execute(check.clone()));
            writes.push(check);
        }
        let parts = procedural::lvalue_from_expr(target)?;
        let width = context.concat_width(&parts)?;
        let payload = context.expr(&value, Some(width))?;
        writes.push(context.split_concat(&parts, payload, |ctx, lhs, value| {
            let mut lhs = lhs.clone();
            positions::write(plan, ctx, process, &mut lhs)?;
            ctx.write_selected(&lhs, value, Driver::Comb, |e| {
                detached::capture(plan, process, e)
            })
        })?);
    }
    context.locations.mailbox_destination(op, address);
    Some((output, DirectStmt::Block(writes)))
}
