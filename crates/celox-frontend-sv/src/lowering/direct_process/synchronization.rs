//! Host calls from direct processes use the scheduler's request sites.
//! Snapshot operands before handing control back to the scheduler.
use super::*;
use celox_design::{HostRequestKind, HostRequestSite, ProcessOp, SiteProcess, ValueKind};

pub(super) fn request(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    op: ProcessOp,
    args: &[Option<sv::ir::Expr>],
) -> Option<Expr> {
    use ProcessOp::*;
    if op.is_mailbox() {
        return mailbox::request(plan, context, process, op, args);
    }
    let mut values = Vec::with_capacity(args.len());
    for (index, arg) in args.iter().enumerate() {
        let arg = arg.as_ref()?;
        let string = op == SetRandstate && index == 1;
        let value = if string {
            context.string_value(arg)?
        } else if op == TriggerOnEvent && index == 0 {
            context.repeat_count(arg)?
        } else if op == TriggerNonblocking && index == 1 {
            let sv::ir::Expr::Call {
                callee:
                    sv::ir::Callee::System(sv::ir::SystemFunction::DelayTicks {
                        unit_exponent,
                        precision_exponent,
                        subtick_exponent,
                    }),
                args,
                ..
            } = arg
            else {
                return None;
            };
            match control::ticks(
                context,
                args.first()?.as_ref()?,
                10u64.checked_pow((*unit_exponent).into())?,
                10u64.checked_pow((*precision_exponent).into())?,
                10u64.checked_pow((*subtick_exponent).into())?,
            )? {
                Sample::Fixed(delay) => Expr {
                    width: 64,
                    signed: false,
                    op: Op::Const(delay.into(), BigUint::default()),
                },
                Sample::Dynamic(expr) => direct::resize(*expr, 64, false),
            }
        } else {
            context.expr(arg, Some(celox_design::HANDLE_WIDTH))?
        };
        let kind = if string {
            ValueKind::StrRef
        } else if index == 0 && ff::process::is_process_method(op) {
            ValueKind::ObjRef
        } else {
            ValueKind::Bits
        };
        let (mut input, read) = host::cell(plan, process, "event_arg", &value, kind)?;
        let id = input.id;
        input.signed = false;
        plan.variables[id].metadata.is_4state = !string;
        values.push(input);
        process.actions.push(Action::Assign(id, value));
        if op == TriggerOnEvent && index == 0 {
            // The host takes an unsigned repeat count. Test the captured
            // value at its full width, including its sign and unknown bits.
            let width = read.width;
            let test = process.actions.len();
            process.actions.extend([
                Action::IfFalse(control::positive_count(read), test + 2),
                Action::Jump(test + 3),
                Action::Assign(id, control::integer(width, 0)),
            ]);
        }
    }
    let mut result = control::integer(32, 0);
    result.signed = matches!(op, Status | SemaphoreTryGet);
    let kind = match op {
        GetRandstate => ValueKind::StrRef,
        SelfHandle => ValueKind::ObjRef,
        _ => ValueKind::Bits,
    };
    let (output, read) = host::cell(plan, process, "event_result", &result, kind)?;
    plan.variables[output.id].metadata.is_4state = false;
    host::call(
        process,
        HostRequestKind::Process,
        op as u32,
        values,
        vec![output],
        vec![],
    )?;
    // A named event may already have fired. Only discard deferred
    // reports when this activation actually suspended and resumed.
    if matches!(op, WaitEvent | WaitTriggered | WaitOrder)
        && let Some(site) = context.flush_site
    {
        let pc = process.actions.len();
        process.actions.extend([
            Action::IfFalse(read.clone(), pc + 2),
            Action::Emit(site, Vec::new()),
        ]);
    }
    Some(read)
}

pub(super) fn format_call(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    options: &sv::system_functions::FormatOptions,
    args: &[Option<sv::ir::Expr>],
) -> Option<Expr> {
    let (format, rest) = args.split_first()?;
    let format = format.as_ref()?;
    let template = ff::format::literal_text(format);
    let mut args = rest
        .iter()
        .map(|arg| Some(SystemTaskArg::Expr(arg.clone()?)))
        .collect::<Option<Vec<_>>>()?;
    if let Some(text) = &template {
        ff::format::scale_time_values(text, &mut args, options.ticks_per_unit);
        context.time_arguments(Some(text), &mut args)?;
    } else {
        args.insert(0, SystemTaskArg::Expr(format.clone()));
    }
    let time_format = context.lookup(ff::TIME_FORMAT).is_some()
        && template.as_deref().is_none_or(ff::converts_time);
    if time_format {
        args.push(SystemTaskArg::Expr(sv::ir::Expr::Ident(
            ff::TIME_FORMAT.to_owned(),
        )));
    }
    let mut values = Vec::with_capacity(args.len());
    for arg in args {
        let SystemTaskArg::Expr(arg) = arg else {
            return None;
        };
        let kind = if context.is_string(&arg) {
            ValueKind::StrRef
        } else {
            ValueKind::Bits
        };
        let value = context.expr(&arg, None)?;
        let (mut input, _) = host::cell(plan, process, "format_arg", &value, kind)?;
        input.float_precision = context.precision(&arg);
        process.actions.push(Action::Assign(input.id, value));
        values.push(input);
    }
    let result = control::integer(celox_design::HANDLE_WIDTH, 0);
    let kind = if options.byte_result {
        ValueKind::ObjRef
    } else {
        ValueKind::StrRef
    };
    let (output, read) = host::cell(plan, process, "format", &result, kind)?;
    host::issue(
        process,
        HostRequestSite {
            process: SiteProcess::own(0),
            kind: HostRequestKind::Format,
            operation: u32::from(template.is_none()),
            args: values,
            results: vec![output],
            strings: std::iter::once(
                template.unwrap_or_else(|| options.ticks_per_unit.to_string()),
            )
            .chain(time_format.then(|| celox_design::TIME_FORMAT_ARGUMENT.to_string()))
            .collect(),
            scope: options.scope.clone(),
            home: options.home.clone(),
        },
    )?;
    Some(read)
}

/// Stochastic queues share the scheduler's clock and state. Bind actuals
/// left to right and preserve the four-state job and information words.
pub(super) fn queue(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    op: celox_design::StochasticQueueOp,
    args: &[Option<sv::ir::Expr>],
) -> Option<Expr> {
    use celox_design::StochasticQueueOp as Q;
    let mut inputs = Vec::new();
    let mut outputs = Vec::new();
    let mut writes = Vec::new();
    let mut result = control::integer(32, 0);
    result.signed = true;
    if op == Q::Full {
        let (cell, read) = host::cell(plan, process, "queue_full", &result, ValueKind::Bits)?;
        outputs.push(cell);
        result = read;
    }
    for (index, arg) in args.iter().enumerate() {
        let arg = arg.as_ref()?;
        if op.writes(index) {
            let statistic = op == Q::Examine && index == 2;
            let shape = host::Message {
                width: if statistic { 64 } else { 32 },
                signed: !statistic,
                kind: ValueKind::Bits,
                four_state: true,
            };
            let (mut output, write) = host::destination(plan, context, process, arg, Some(shape))?;
            output.signed = !statistic;
            outputs.push(output);
            writes.push(write);
        } else {
            let divisor = op == Q::Examine && index == 4;
            let value = context.expr(arg, Some(if divisor { 64 } else { 32 }))?;
            let signed = !divisor;
            let (mut input, _) = host::cell(plan, process, "queue_input", &value, ValueKind::Bits)?;
            input.signed = signed;
            plan.variables[input.id].signed = signed;
            process.actions.push(Action::Assign(input.id, value));
            inputs.push(input);
        }
    }
    host::call(
        process,
        HostRequestKind::StochasticQueue,
        op as u32,
        inputs,
        outputs,
        Vec::new(),
    )?;
    process
        .actions
        .extend(writes.into_iter().map(Action::Execute));
    Some(result)
}
