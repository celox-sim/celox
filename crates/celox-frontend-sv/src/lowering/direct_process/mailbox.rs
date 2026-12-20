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
    if create {
        let layout = context.expr(arg(1)?, Some(64))?;
        inputs.push(input(plan, process, layout, ValueKind::Bits, false)?);
    } else if op != MailboxNum {
        let SourceExpr::Literal(literal) = arg(2)? else {
            return None;
        };
        let layout: u64 = literal.strip_prefix("64'd")?.parse().ok()?;
        let width = (layout & 127) as usize;
        let kind = match (layout >> 8) & 3 {
            1 => ValueKind::StrRef,
            2 => ValueKind::ObjRef,
            _ => ValueKind::Bits,
        };
        let four_state = layout & 128 == 0 && context.four_state;
        if matches!(op, MailboxPut | MailboxTryPut) {
            let value = match kind {
                ValueKind::StrRef => context.string_value(arg(1)?)?,
                _ => context.expr(arg(1)?, Some(width))?,
            };
            inputs.push(input(plan, process, value, kind, four_state)?);
        } else {
            let signed = matches!(arg(3), Some(SourceExpr::Literal(v)) if v == "1'd1");
            let message = host::Message {
                width,
                signed,
                kind,
                four_state,
            };
            let (dest, write) = host::destination(plan, context, process, arg(1)?, Some(message))?;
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
        vec![],
    )?;
    context.locations.direct_request(process);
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
