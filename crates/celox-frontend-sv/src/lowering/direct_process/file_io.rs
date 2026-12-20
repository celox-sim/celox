//! File operations suspend at the request site. The scheduler owns file
//! descriptors and the order of writes relative to display events.
use super::*;
use celox_design::{HostRequestKind, HostRequestValue, ValueKind};
use sv::ir::{Expr as SourceExpr, SystemFunction as F, SystemTask as T};

pub(super) fn task(task: T) -> bool {
    matches!(
        task,
        T::Vcd(_)
            | T::SdfAnnotate
            | T::SdfPath
            | T::Writemem(_)
            | T::WritememContainer(..)
            | T::Fflush
            | T::Fclose
            | T::Fdisplay(_)
            | T::Fwrite(_)
            | T::Strobe(_)
            | T::Fstrobe(_)
            | T::Monitor(_)
            | T::Fmonitor(_)
            | T::MonitorOn
            | T::MonitorOff
    )
}

pub(super) fn operation(f: F) -> Option<u32> {
    Some(match f {
        F::Fopen => 0,
        F::Ftell => 7,
        F::Fseek => 8,
        F::Rewind => 9,
        F::Fgetc => 10,
        F::Ungetc => 11,
        F::Feof => 12,
        F::Fread => 13,
        F::Fgets => 14,
        F::Ferror => 15,
        _ => return None,
    })
}

fn input(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    arg: &SystemTaskArg<SourceExpr>,
    int_signed: Option<bool>,
) -> Option<HostRequestValue<usize>> {
    let mut kind = ValueKind::Bits;
    let mut precision = None;
    let value = match arg {
        SystemTaskArg::Expr(expr) => {
            if int_signed.is_none() {
                precision = context.precision(expr);
                if context.is_string(expr) {
                    kind = ValueKind::StrRef;
                }
            }
            context.expr(expr, int_signed.map(|_| 32))?
        }
        SystemTaskArg::Str(text) => {
            let bytes = procedural::unescape(text).ok()?;
            Expr {
                width: (bytes.len() * 8).max(8),
                signed: false,
                op: Op::Const(BigUint::from_bytes_be(&bytes), BigUint::default()),
            }
        }
        SystemTaskArg::Empty => return None,
    };
    let (mut param, _) = host::cell(plan, process, "file_arg", &value, kind)?;
    param.is_string = matches!(arg, SystemTaskArg::Str(_));
    param.float_precision = precision;
    param.signed = int_signed.unwrap_or(value.signed);
    process.actions.push(Action::Assign(param.id, value));
    Some(param)
}

pub(super) fn execute(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    task: T,
    args: &[SystemTaskArg<SourceExpr>],
    site: Option<&sv::ir::SourceSpan>,
    home: Option<&celox_design::SiteHome>,
) -> Option<()> {
    let mut values = Vec::new();
    let mut strings = Vec::new();
    let operation = match task {
        T::SdfAnnotate => {
            let (file, fields) = procedural::sdf_arguments(args)?;
            let file = input(plan, context, process, file, None)?;
            return host::call(process, HostRequestKind::Sdf, 0, vec![file], vec![], fields);
        }
        T::SdfPath => {
            let (SystemTaskArg::Expr(SourceExpr::Ident(name)), fields) =
                procedural::sdf_arguments(args)?
            else {
                return None;
            };
            let id = context.lookup(name)?;
            let site = procedural::sdf_path_site(0, id, plan.variables[id].width, fields);
            process.frame.as_mut()?.requests.push(site);
            return Some(());
        }
        T::Vcd(op) => {
            use sv::ir::VcdTask;
            for (i, arg) in args.iter().enumerate() {
                match arg {
                    SystemTaskArg::Empty
                        if op == VcdTask::Vars && i == 0
                            || op == VcdTask::Ports && (i == 0 || i + 1 == args.len()) => {}
                    SystemTaskArg::Str(name)
                        if op == VcdTask::Vars && i > 0 || op == VcdTask::Ports =>
                    {
                        strings.push(name.clone())
                    }
                    SystemTaskArg::Expr(_) => {
                        values.push(input(plan, context, process, arg, None)?)
                    }
                    SystemTaskArg::Str(_) if op == VcdTask::File => {
                        values.push(input(plan, context, process, arg, None)?)
                    }
                    _ => return None,
                }
            }
            return host::call(
                process,
                HostRequestKind::Vcd,
                op as u32,
                values,
                vec![],
                strings,
            );
        }
        T::Writemem(format) | T::WritememContainer(format, ..) => {
            values.push(input(plan, context, process, args.first()?, None)?);
            let mut bounds = Vec::new();
            for arg in args.iter().skip(2) {
                bounds.push(input(plan, context, process, arg, None)?);
            }
            let array = if let T::WritememContainer(_, width, kind) = task {
                let mut array = input(plan, context, process, args.get(1)?, None)?;
                array.value_kind = ValueKind::ObjRef;
                plan.variables[array.id].metadata.value_kind = ValueKind::ObjRef;
                strings = match kind {
                    sv::ir::MemoryDumpKind::Fixed { left, right } => vec![
                        "fixed".into(),
                        left.to_string(),
                        right.to_string(),
                        width.to_string(),
                    ],
                    sv::ir::MemoryDumpKind::Associative { key_width, signed } => vec![
                        "associative".into(),
                        key_width.to_string(),
                        signed.to_string(),
                        width.to_string(),
                    ],
                    sv::ir::MemoryDumpKind::Sequence => vec!["sequence".into(), width.to_string()],
                };
                array
            } else {
                let SystemTaskArg::Expr(expr @ SourceExpr::Ident(name)) = args.get(1)? else {
                    return None;
                };
                let (true, left, right, width) = context.file_shape(name)? else {
                    return None;
                };
                strings = vec![left.to_string(), right.to_string(), width.to_string()];
                // The host snapshots the memory synchronously at this request,
                // before another process can run. A plain array needs no
                // extra copy in every suspended frame. Keep the evaluated
                // filename and bounds in their original private slots.
                let value = context.expr(expr, None)?;
                if let Op::Read(id) = value.op {
                    HostRequestValue {
                        id,
                        width: value.width,
                        signed: value.signed,
                        is_string: false,
                        float_precision: None,
                        value_kind: ValueKind::Bits,
                    }
                } else {
                    input(plan, context, process, &args[1], None)?
                }
            };
            values.push(array);
            values.extend(bounds);
            if format == sv::ir::MemoryFormat::Binary {
                5
            } else {
                4
            }
        }
        T::MonitorOn => 19,
        T::MonitorOff => 20,
        T::Strobe(radix) | T::Fstrobe(radix) | T::Monitor(radix) | T::Fmonitor(radix) => {
            let file = matches!(task, T::Fstrobe(_) | T::Fmonitor(_));
            let monitor = matches!(task, T::Monitor(_) | T::Fmonitor(_));
            if !context.active_tasks.is_empty() {
                return None;
            }
            let mut args = args.to_vec();
            if file {
                let descriptor = input(plan, context, process, args.first()?, Some(false))?;
                let slot = Expr {
                    width: 32,
                    signed: false,
                    op: Op::Read(descriptor.id),
                };
                args[0] = SystemTaskArg::Expr(context.temporary(plan, slot, None)?);
                values.push(descriptor);
            }
            let mut watched = Vec::new();
            let strength_args = strength_format::indices(&args);
            for (index, arg) in args.iter().enumerate().skip(usize::from(file)) {
                let SystemTaskArg::Expr(expr) = arg else {
                    continue;
                };
                // Monitor the range used by %v even if the logic stays X.
                let sample = if monitor && strength_args.binary_search(&index).is_ok() {
                    context.with_format_module(|pm| strength_format::operand(pm, expr, false))
                } else {
                    None
                };
                let expr = sample.as_ref().unwrap_or(expr);
                let mut names = HashSet::default();
                procedural::expr_idents(expr, &mut names);
                if names.iter().any(|name| {
                    context
                        .module
                        .locals()
                        .iter()
                        .any(|local| &local.name == name)
                }) {
                    return None;
                }
                let mut calls = Vec::new();
                procedural::collect_calls(expr, &mut calls);
                if calls.iter().any(
                    |(callee, _)| !matches!(callee,sv::ir::Callee::System(f) if !f.is_effectful()),
                ) {
                    return None;
                }
                if !monitor {
                    continue;
                }
                // A conversion can wrap a time query in a scaling expression.
                // The passage of time alone never triggers a monitor.
                if names.is_empty()
                    && calls.iter().any(|(c, _)| {
                        matches!(c, sv::ir::Callee::System(F::Time | F::Stime | F::Realtime))
                    })
                {
                    continue;
                }
                let id = match expr {
                    SourceExpr::Literal(_) => continue,
                    SourceExpr::Ident(name) => context.lookup(name)?,
                    _ => {
                        // Monitor the expression value. A change outside
                        // a selected range need not trigger a report.
                        let value = context.expr(expr, None)?;
                        let (id, _) = control::slot(plan, &value, "monitor")?;
                        plan.comb.push(DirectStmt::Assign(id, value));
                        id
                    }
                };
                let var = &plan.variables[id];
                if !var.array_dims.is_empty() || var.value_kind == ValueKind::ObjRef {
                    return None;
                }
                let term = (id, celox_design::CounterKind::Changes);
                if !watched.contains(&term) {
                    watched.push(term);
                    values.push(HostRequestValue {
                        id,
                        width: var.width,
                        signed: var.signed,
                        is_string: false,
                        float_precision: context.precision(expr),
                        value_kind: var.value_kind,
                    });
                }
            }
            if !watched.is_empty() {
                process.waits.push(watched);
            }
            let resume = process.continuations().count();
            let pc = process.actions.len();
            process.actions.push(Action::Postponed(0));
            if file {
                execute(
                    plan,
                    context,
                    process,
                    T::Fdisplay(radix),
                    &args,
                    site,
                    home,
                )?;
            } else {
                process
                    .actions
                    .push(event(context, T::Display(radix), &args, site, home)?);
            }
            process.actions.push(Action::EndPostponed);
            process.actions[pc] = Action::Postponed(process.actions.len());
            strings.push(resume.to_string());
            if monitor {
                if file { 18 } else { 17 }
            } else {
                16
            }
        }
        T::Fflush | T::Fclose => {
            for arg in args {
                values.push(input(
                    plan,
                    context,
                    process,
                    arg,
                    (task == T::Fflush).then_some(false),
                )?);
            }
            if task == T::Fflush { 6 } else { 1 }
        }
        T::Fdisplay(radix) | T::Fwrite(radix) => {
            let (fd, rest) = args.split_first()?;
            values.push(input(plan, context, process, fd, None)?);
            let kind = procedural::SystemTaskKind::Print(RuntimeEventKind::Write, radix.letter());
            let (template, mut args) =
                procedural::task_template(&kind, rest, |arg| context.default_format(arg)).ok()?;
            context.time_arguments(template.as_deref(), &mut args)?;
            strings.push(template.unwrap_or_default());
            if context.lookup(ff::TIME_FORMAT).is_some() && ff::converts_time(strings.last()?) {
                args.push(SystemTaskArg::Expr(SourceExpr::Ident(
                    ff::TIME_FORMAT.to_owned(),
                )));
                strings.push(celox_design::TIME_FORMAT_ARGUMENT.to_owned());
            }
            for arg in args {
                values.push(input(plan, context, process, &arg, None)?);
            }
            if matches!(task, T::Fdisplay(_)) { 3 } else { 2 }
        }
        _ => return None,
    };
    host::call(
        process,
        HostRequestKind::FileIo,
        operation,
        values,
        vec![],
        strings,
    )?;
    if matches!(task, T::Monitor(_) | T::Fmonitor(_)) && context.locations.enabled() {
        let Action::Host(word) = process.actions.last()? else {
            return None;
        };
        let (_, site) = HostRequestKind::decode(*word)?;
        context.locations.monitor(site);
    }
    Some(())
}

/// Commit a load to the same place that supplied its existing contents.
/// The filename and bounds may change the property or even its owner.
pub(super) fn load_memory(plan: &mut Plan, process: &mut Process, mut value: Expr) -> Option<()> {
    use celox_frontend_core::direct::ObjectMethod;
    let (receiver, operands) = match &mut value.op {
        Op::ReadSequence(_, args) | Op::ReadMemory(_, args) => args.split_first_mut()?,
        _ => return None,
    };
    match &mut receiver.op {
        Op::Read(dest) => process.actions.push(Action::Assign(*dest, value)),
        Op::Object(method, args) => {
            let ObjectMethod::Load(field) = **method else {
                return None;
            };
            for operand in operands {
                detached::capture(plan, process, operand)?;
            }
            let owner = args.first_mut()?;
            let (param, read) =
                host::cell(plan, process, "memory_owner", owner, ValueKind::ObjRef)?;
            process
                .actions
                .push(Action::Assign(param.id, std::mem::replace(owner, read)));
            let mut store = args.clone();
            store.insert(1, value);
            process.actions.push(Action::Execute(DirectStmt::Eval(Expr {
                width: 32,
                signed: false,
                op: Op::Object(Box::new(ObjectMethod::Store(field)), store),
            })));
        }
        _ => return None,
    }
    Some(())
}

pub(super) fn function(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    f: F,
    args: &[Option<SourceExpr>],
) -> Option<Expr> {
    if f == F::Fread {
        return fread(plan, context, process, args);
    }
    let mut args_in = Vec::new();
    let mut dest = None;
    // $fgets evaluates the destination before the descriptor. $ferror
    // evaluates it afterwards. A selected index may itself call a function.
    for (i, arg) in args.iter().enumerate() {
        let expr = arg.as_ref()?;
        if (f == F::Fgets && i == 0) || (f == F::Ferror && i == 1) {
            let (output, write) = host::destination(plan, context, process, expr, None)?;
            if output.float_precision.is_some()
                || output.value_kind == ValueKind::ObjRef
                || (f == F::Ferror && output.value_kind == ValueKind::Bits && output.width < 640)
            {
                return None;
            }
            plan.variables[output.id].metadata.is_4state = false;
            dest = Some((output, write));
        } else {
            let signed =
                (f != F::Fopen).then_some(f == F::Fseek && i > 0 || f == F::Ungetc && i == 0);
            args_in.push(input(
                plan,
                context,
                process,
                &SystemTaskArg::Expr(expr.clone()),
                signed,
            )?);
        }
    }
    let mut shape = control::integer(32, 0);
    shape.signed = f != F::Fopen;
    let (result, read) = host::cell(plan, process, "file_result", &shape, ValueKind::Bits)?;
    plan.variables[result.id].metadata.is_4state = false;
    let mut results = vec![result];
    let write = dest.map(|(output, write)| {
        results.push(output);
        write
    });
    host::call(
        process,
        HostRequestKind::FileIo,
        operation(f)?,
        args_in,
        results,
        vec![],
    )?;
    if let Some(write) = write {
        let write = if f == F::Fgets {
            let ok = Expr {
                width: 1,
                signed: false,
                op: Op::Binary(
                    BinaryOp::GtS,
                    Box::new(read.clone()),
                    Box::new(control::integer(32, 0)),
                ),
            };
            DirectStmt::If(ok, vec![write], vec![])
        } else {
            write
        };
        process.actions.push(Action::Execute(write));
    }
    Some(read)
}

pub(super) fn plusargs(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    f: F,
    args: &[Option<SourceExpr>],
) -> Option<Expr> {
    let query = args.first()?.as_ref()?;
    let mut input = input(
        plan,
        context,
        process,
        &SystemTaskArg::Expr(query.clone()),
        None,
    )?;
    input.is_string = true;
    input.signed = false;
    let (result, read) = host::cell(
        plan,
        process,
        "plusargs_result",
        &control::integer(32, 0),
        ValueKind::Bits,
    )?;
    plan.variables[result.id].metadata.is_4state = false;
    let mut results = vec![result];
    let write = if f == F::ValuePlusargs {
        let (output, write) =
            host::destination(plan, context, process, args.get(1)?.as_ref()?, None)?;
        results.push(output);
        Some(write)
    } else {
        None
    };
    host::call(
        process,
        HostRequestKind::Plusargs,
        u32::from(write.is_some()),
        vec![input],
        results,
        Vec::new(),
    )?;
    // On a miss the destination is untouched, including any X/Z lanes.
    if let Some(write) = write {
        process.actions.push(Action::Execute(DirectStmt::If(
            read.clone(),
            vec![write],
            Vec::new(),
        )));
    }
    Some(read)
}

fn fread(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    args: &[Option<SourceExpr>],
) -> Option<Expr> {
    let dest = args.first()?.as_ref()?;
    // Capture the selected address once, before descriptor side effects.
    // Its value, including any unknown bits, is read after those effects.
    let (data, write) = host::destination(plan, context, process, dest, None)?;
    let (memory, left, right, bits) = match dest {
        SourceExpr::Ident(name) => context.file_shape(name)?,
        SourceExpr::Select { .. } => (false, 0, 0, data.width),
        _ => return None,
    };
    let mut inputs = Vec::new();
    for (i, arg) in args.iter().enumerate().skip(1) {
        let value = arg
            .clone()
            .unwrap_or_else(|| SourceExpr::Literal("0".into()));
        inputs.push(input(
            plan,
            context,
            process,
            &SystemTaskArg::Expr(value),
            Some(i > 1),
        )?);
    }
    // Snapshot after the addressing operands. The host overwrites only
    // bytes actually read, so an empty read preserves both value planes.
    let (result, read) = host::cell(
        plan,
        process,
        "fread_count",
        &control::integer(32, 0),
        ValueKind::Bits,
    )?;
    plan.variables[result.id].metadata.is_4state = false;
    let snapshot = match &write {
        DirectStmt::Store(slot, offset, width, _) if *width == data.width => Expr {
            width: *width,
            signed: false,
            op: Op::Slice(
                Box::new(Expr {
                    width: plan.variables[*slot].width,
                    signed: false,
                    op: Op::Read(*slot),
                }),
                Box::new(offset.clone()),
            ),
        },
        // Whole variables and constant selects clipped to the declaration
        // have no run-time address to capture.
        _ => context.expr(dest, None)?,
    };
    process.actions.push(Action::Assign(data.id, snapshot));
    let supplied = |i: usize| u8::from(args.get(i).is_some_and(Option::is_some)).to_string();
    host::call(
        process,
        HostRequestKind::FileIo,
        13,
        inputs,
        vec![result, data],
        vec![
            left.to_string(),
            right.to_string(),
            bits.to_string(),
            u8::from(memory).to_string(),
            supplied(2),
            supplied(3),
        ],
    )?;
    process.actions.push(Action::Execute(write));
    Some(read)
}
