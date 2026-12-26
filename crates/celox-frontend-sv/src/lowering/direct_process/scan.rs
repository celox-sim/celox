//! Evaluate scan arguments in source order. The host fills private cells,
//! then the process commits only the assignments included in the count.
use super::*;
use celox_design::{HostRequestKind, HostRequestSite, HostRequestValue, SiteProcess, ValueKind};
use host::cell;
use sv::ir::{Callee, Expr as SourceExpr, ObjectOp, SystemFunction};

fn input(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    arg: &SourceExpr,
    descriptor: bool,
) -> Option<HostRequestValue<usize>> {
    let kind = if context.is_string(arg) {
        ValueKind::StrRef
    } else if matches!(arg, SourceExpr::Call { callee: Callee::Object(op), .. }
        if matches!(op.as_ref(), ObjectOp::Stream(sv::ir::StreamOp::ToContainer(_))))
    {
        ValueKind::ObjRef
    } else {
        ValueKind::Bits
    };
    let value = context.expr(arg, descriptor.then_some(32))?;
    let (mut param, _) = cell(plan, process, "scan_input", &value, kind)?;
    param.signed = false;
    param.is_string = !descriptor;
    process.actions.push(Action::Assign(param.id, value));
    Some(param)
}

pub(super) fn lower(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    function: SystemFunction,
    args: &[Option<SourceExpr>],
) -> Option<Expr> {
    let (file, unit_power) = match function {
        SystemFunction::Sscanf => (false, 0),
        SystemFunction::Fscanf => (true, 0),
        SystemFunction::ScopedScan { file, unit_power } => (file, unit_power),
        _ => return None,
    };
    let [Some(source), Some(format), targets @ ..] = args else {
        return None;
    };
    let (format, scope, home) = match format {
        SourceExpr::Call {
            callee: Callee::Object(op),
            args,
            ..
        } if let ObjectOp::ScanFormat { options, .. } = op.as_ref() => (
            args.first()?.as_ref()?,
            options.scope.clone(),
            options.home.clone(),
        ),
        _ => (format, None, None),
    };
    let mut inputs = vec![
        input(plan, context, process, source, file)?,
        input(plan, context, process, format, false)?,
    ];
    let mut value = control::integer(32, 0);
    value.signed = true;
    let (count, read) = cell(plan, process, "scan_count", &value, ValueKind::Bits)?;
    plan.variables[count.id].metadata.is_4state = false;
    let mut results = vec![count];
    let mut writes = Vec::with_capacity(targets.len());
    for target in targets {
        let target = target.as_ref()?;
        let (output, write) = if matches!(target, SourceExpr::Call { .. })
            && matches!(ff::element_place(target), SourceExpr::Select { .. })
        {
            // The scanner writes a scalar. Merge its encoding into the
            // current field only when the conversion succeeds.
            let precision = context.precision(target)?;
            let mut actual = target.clone();
            requests::capture_float_selection(plan, context, process, &mut actual)?;
            let shape = control::integer(precision.width(), 0);
            let (mut output, read) = cell(plan, process, "scan_value", &shape, ValueKind::Bits)?;
            output.float_precision = Some(precision);
            plan.variables[output.id].metadata.is_4state = false;
            let value = context.temporary(plan, read, Some(precision))?;
            let store = context.place_output(&actual, &value)?;
            (output, DirectStmt::Eval(context.expr(&store, None)?))
        } else {
            host::destination(plan, context, process, target, None)?
        };
        results.push(output);
        writes.push(write);
    }
    if context.lookup(ff::TIME_FORMAT).is_some()
        && ff::format::literal_text(format)
            .as_deref()
            .is_none_or(ff::converts_time)
    {
        inputs.push(input(
            plan,
            context,
            process,
            &SourceExpr::Ident(ff::TIME_FORMAT.to_owned()),
            false,
        )?);
    }
    host::issue(
        process,
        HostRequestSite {
            process: SiteProcess::own(0),
            kind: HostRequestKind::Scan,
            operation: u32::from(file),
            args: inputs,
            results,
            strings: vec![unit_power.to_string()],
            scope,
            home,
        },
    )?;
    for (index, write) in writes.into_iter().enumerate() {
        let index = Expr {
            width: 32,
            signed: true,
            op: Op::Const(index.into(), BigUint::default()),
        };
        let matched = Expr {
            width: 1,
            signed: false,
            op: Op::Binary(BinaryOp::GtS, Box::new(read.clone()), Box::new(index)),
        };
        process.actions.push(Action::Execute(DirectStmt::If(
            matched,
            vec![write],
            Vec::new(),
        )));
    }
    Some(read)
}
