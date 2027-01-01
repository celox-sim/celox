//! Preserve expression evaluation order across scheduler requests.
use super::*;
use celox_design::ValueKind;
use ff::locators::{Queries, Traversal};
use sv::ir::{Callee, Expr as SourceExpr, StringOp, SystemFunction};
use synchronization::{format_call, request};

pub(super) fn host(callee: &Callee) -> bool {
    if matches!(callee,Callee::Object(op) if matches!(op.as_ref(),sv::ir::ObjectOp::RecordArrayBits(_)|sv::ir::ObjectOp::Pattern(_)|sv::ir::ObjectOp::TaggedEquality{..}|sv::ir::ObjectOp::TaggedAccess{..}))
    {
        return true;
    }
    if let Callee::System(f) = callee
        && (file_io::operation(*f).is_some() || ff::distribution_operation(*f).is_some())
    {
        return true;
    }
    matches!(
        callee,
        Callee::System(
            SystemFunction::QFull
                | SystemFunction::Process(_)
                | SystemFunction::Sscanf
                | SystemFunction::System
                | SystemFunction::TestPlusargs
                | SystemFunction::ValuePlusargs
                | SystemFunction::Fscanf
                | SystemFunction::ScopedScan { .. }
        ) | Callee::String(StringOp::Format { .. })
    )
}

/// Functions containing a scheduler request must execute in their caller's
/// activation. Propagate that property through calls, including defaults.
pub(super) fn classify(context: &mut Context<'_>) {
    let mut callers = HashMap::<procedural::SubroutineId, Vec<procedural::SubroutineId>>::default();
    let mut pending = Vec::new();
    let mut calls = Vec::with_capacity(context.module.subroutines().len());
    let mut uses_timing = Vec::new();
    let mut parents = HashMap::<procedural::SubroutineId, Vec<procedural::SubroutineId>>::default();
    for (caller, sub) in procedural::declarations(context.module) {
        let mut uses_host = sub.class_member
            && sub.params.first().is_some_and(|this| {
                this.source_name == "this"
                    && sub
                        .params
                        .iter()
                        .any(|p| p.default.as_ref().is_some_and(|v| v.reads(&this.name)))
            })
            || sub.params.iter().any(|p| {
                p.leaves.is_empty()
                    && matches!(
                        p.direction,
                        sv::ir::ParamDirection::Inout | sv::ir::ParamDirection::Output
                    )
            });
        let mut callees = Vec::new();
        let mut blocking = false;
        let mut suspends = false;
        let mut forks = false;
        let mut inspect = |expr| {
            procedural::expr_calls_in(expr, &mut |callee, position| {
                if let Callee::Subroutine(name) = callee
                    && let Some((id, _)) = context.declaration(name)
                {
                    callees.push(id);
                }
                uses_host |= (position && positions::needed(callee))
                    || host(callee)
                    || builtin(context, callee) == Some(sv::ir::DpiBuiltin::HdlRead);
                if let Callee::System(SystemFunction::Process(op)) = callee {
                    blocking |= celox_frontend_core::direct::SuspensionKind::blocking(*op);
                }
                // Recursion can pass through a nested argument of a host call.
                false
            });
        };
        for param in &sub.params {
            if let Some(expr) = &param.default {
                inspect(expr);
            }
        }
        // Analyze the same body that will execute. An eliminated tail call
        // does not require a reentrant frame.
        let body = if sub.is_task {
            procedural::recursion::task_body(sub, None)
        } else {
            None
        };
        let mut statements = Vec::new();
        let mut selected = false;
        let mut statements_in_positions = Vec::new();
        for stmt in body.as_deref().unwrap_or(&sub.body) {
            stmt.visit(
                &mut inspect,
                &mut |lhs| {
                    procedural::lvalue_calls(lhs, &mut |callee| {
                        if let Callee::Subroutine(name) = callee
                            && let Some((id, _)) = context.declaration(name)
                        {
                            statements_in_positions.push(id);
                        }
                        selected |= positions::needed(callee);
                        false
                    });
                },
                &mut |name| {
                    if let Some((id, _)) = context.declaration(name) {
                        statements.push(id);
                    }
                },
            );
            stmt.walk(&mut |s| {
                if matches!(s, Stmt::Fork { .. }) {
                    forks = true;
                }
                suspends |= matches!(
                    s,
                    Stmt::Delay { .. }
                        | Stmt::Wait(_)
                        | Stmt::WaitEvent(_)
                        | Stmt::WaitImplicit { .. }
                        | Stmt::WaitFork
                        | Stmt::Fork { .. }
                );
            });
            if sub.is_task {
                continue;
            }
            // Executing a function as a single value would hide intervening
            // writes from independent event controls. Lower the call into
            // process actions so each shared assignment can be published.
            if context.observes_write(stmt) {
                pending.push(caller);
            }
            stmt.walk(&mut |s| {
                if matches!(
                    s,
                    Stmt::Assign {
                        nonblocking: true,
                        ..
                    } | Stmt::AssignConcat {
                        nonblocking: true,
                        ..
                    } | Stmt::DelayedNonblocking { .. }
                        | Stmt::DisableFork
                        | Stmt::Fork {
                            join: celox_design::ForkJoin::None | celox_design::ForkJoin::Arm,
                            ..
                        }
                ) || matches!(s, Stmt::SystemTask { task,.. } if file_io::task(*task))
                {
                    pending.push(caller);
                }
            });
        }
        uses_host |= selected;
        callees.extend(statements_in_positions);
        callees.extend(statements);
        // A callee can pass a reference on to a fork. Its children
        // write the caller's cell even when the caller itself has no fork.
        if forks
            || callees.iter().any(|id| {
                id.resolve(context.module)
                    .params
                    .iter()
                    .any(|p| p.direction.is_reference())
            })
        {
            context.shared_locals.insert(caller);
        }
        if !sub.is_task {
            if uses_host {
                pending.push(caller);
            } else {
                for &id in &callees {
                    callers.entry(id).or_default().push(caller);
                }
            }
        }
        // A fork in a function can suspend in a detached child. The
        // child inherits the stack of all callers of the function.
        if blocking || suspends {
            uses_timing.push(caller);
        }
        for &callee in &callees {
            parents.entry(callee).or_default().push(caller);
        }
        calls.push(callees);
    }
    while let Some(id) = uses_timing.pop() {
        if context.timed_calls.insert(id)
            && let Some(edges) = parents.remove(&id)
        {
            uses_timing.extend(edges);
        }
    }
    (context.recursive_calls, context.framed_tasks) =
        procedural::call_frames(context.module, calls, &context.timed_calls);
    while let Some(id) = pending.pop() {
        if context.host_functions.insert(id)
            && let Some(users) = callers.remove(&id)
        {
            pending.extend(users);
        }
    }
}

fn builtin(context: &Context<'_>, callee: &Callee) -> Option<sv::ir::DpiBuiltin> {
    let Callee::Subroutine(name) = callee else {
        return None;
    };
    context
        .module
        .dpi_imports()
        .iter()
        .find(|i| i.name() == name)?
        .builtin()
}

pub(super) fn host_expression(context: &Context<'_>, expr: &SourceExpr) -> bool {
    procedural::expr_calls_in(expr, &mut |callee, position| {
        (position && positions::needed(callee))
            || host(callee)
            || matches!(
                builtin(context, callee),
                Some(
                    sv::ir::DpiBuiltin::HdlRead
                        | sv::ir::DpiBuiltin::ReCompExec
                        | sv::ir::DpiBuiltin::ReCompExecFree
                )
            )
            || matches!(callee, Callee::Subroutine(name) if context.host_function(name))
    })
}

/// Save any operand that stays live while a later expression runs.
/// The same statement can be reached again by a recursive invocation
/// in an argument, a conditional arm or a case label.
pub(super) fn capture(
    plan: &mut Plan,
    context: &Context<'_>,
    process: &mut Process,
    value: &mut Expr,
) -> Option<()> {
    if matches!(value.op, Op::Const(..)) {
        return Some(());
    }
    if context.active_tasks.is_empty() {
        return detached::capture(plan, process, value);
    }
    let kind = match value.op {
        Op::Read(id) => plan.variables[id].value_kind,
        _ => ValueKind::Bits,
    };
    let (id, read) = control::operand(plan, context, process, value, kind)?;
    process
        .actions
        .push(Action::Assign(id, std::mem::replace(value, read)));
    Some(())
}

/// A later argument can write variables read by an earlier one. Save
/// self-determined values before issuing that request, retaining the type
/// used by the formatter and by subsequent expression binding.
pub(super) fn snapshot(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    expr: &mut SourceExpr,
) -> Option<()> {
    if matches!(expr, SourceExpr::Literal(_)) {
        return Some(());
    }
    let precision = context.precision(expr);
    let mut value = context.expr(expr, None)?;
    if matches!(value.op, Op::Const(..)) {
        return Some(());
    }
    let string = context.is_string(expr);
    capture(plan, context, process, &mut value)?;
    let Op::Read(id) = value.op else { return None };
    let meta = &mut plan.variables[id].metadata;
    if string {
        meta.value_kind = ValueKind::StrRef;
    }
    meta.is_4state = precision.is_none() && meta.value_kind == ValueKind::Bits;
    *expr = context.temporary(plan, value, precision)?;
    Some(())
}

fn capture_key(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    key: &mut SourceExpr,
    layout: &sv::ir::ContainerLayout,
    op: sv::ir::ContainerOp,
) -> Option<()> {
    if host_expression(context, key) {
        stage(plan, context, process, key)?;
    }
    if !context.is_string(key) {
        let (width, signed) = ff::containers::key_context(layout.kind, op)?;
        *key = SourceExpr::Resize {
            expr: Box::new(key.clone()),
            width,
            signed,
        };
    }
    snapshot(plan, context, process, key)
}

/// Preserve the location while a later operand can suspend. Capture the
/// root object and selectors in order, leaving every container live.
pub(super) fn capture_receiver(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    receiver: &mut SourceExpr,
) -> Option<()> {
    use sv::ir::{ContainerOp, ObjectOp};
    match receiver {
        SourceExpr::Ident(_) => Some(()),
        SourceExpr::Call {
            callee: Callee::Object(operation),
            args,
            ..
        } => match operation.as_ref() {
            ObjectOp::Load(_) => {
                let owner = args.first_mut()?.as_mut()?;
                stage(plan, context, process, owner)?;
                let value = context.expr(owner, Some(32))?;
                let (slot, read) =
                    control::operand(plan, context, process, &value, ValueKind::ObjRef)?;
                process.actions.push(Action::Assign(slot, value));
                *owner = context.temporary(plan, read, None)?;
                Some(())
            }
            ObjectOp::Container {
                op: ContainerOp::Get,
                layout,
            } => {
                let [Some(parent), Some(key)] = args.as_mut_slice() else {
                    return None;
                };
                capture_receiver(plan, context, process, parent)?;
                capture_key(plan, context, process, key, layout, ContainerOp::Get)
            }
            ObjectOp::Container {
                op: ContainerOp::RefValue,
                ..
            } => Some(()),
            _ => None,
        },
        _ => None,
    }
}

/// Capture an element or row before constructing its read-modify-write.
/// Both the receiver and the offset can be used more than once by the store.
pub(super) fn capture_field_selection(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    actual: &mut SourceExpr,
) -> Option<()> {
    let mut selected = match actual {
        SourceExpr::Call { args, .. } => args.first_mut()?.as_mut()?,
        row => row,
    };
    // Match the implicit two-state conversions peeled by scalar_selection.
    while let SourceExpr::Resize { expr, .. }
    | SourceExpr::Unary {
        op: sv::ir::UnaryOp::ToTwoState,
        expr,
    } = selected
    {
        selected = expr;
    }
    let SourceExpr::Select { expr, .. } = selected else {
        return None;
    };
    // A record member is a selection of the unboxed element.
    let field = match expr.as_mut() {
        SourceExpr::Concat(parts) if parts.len() == 1 => &mut parts[0],
        field => field,
    };
    let receiver = match field {
        SourceExpr::Select { expr, .. } => {
            let SourceExpr::Call { args, .. } = expr.as_mut() else {
                return None;
            };
            args.first_mut()?.as_mut()?
        }
        property => property,
    };
    capture_receiver(plan, context, process, receiver)?;
    positions::read(plan, context, process, selected)?;
    // Scan results commit in order. An earlier result can overwrite
    // the variable that selected this element before the request.
    let SourceExpr::Select { lsb, .. } = selected else {
        return None;
    };
    let mut offset = expr_from_const_expr(lsb)?;
    snapshot(plan, context, process, &mut offset)?;
    *lsb = offset.to_const()?;
    Some(())
}

pub(super) fn needs_stage(context: &Context<'_>, arg: &SystemTaskArg<SourceExpr>) -> bool {
    matches!(arg, SystemTaskArg::Expr(e) if host_expression(context, e))
}

pub(super) fn arguments<'a>(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    args: &'a [SystemTaskArg<SourceExpr>],
) -> Option<std::borrow::Cow<'a, [SystemTaskArg<SourceExpr>]>> {
    let Some(last) = args.iter().rposition(|arg| needs_stage(context, arg)) else {
        return Some(std::borrow::Cow::Borrowed(args));
    };
    let mut args = args.to_vec();
    for (i, arg) in args[..=last].iter_mut().enumerate() {
        if let SystemTaskArg::Expr(e) = arg {
            if host_expression(context, e) {
                stage(plan, context, process, e)?;
            }
            if i != last {
                snapshot(plan, context, process, e)?;
            }
        }
    }
    Some(std::borrow::Cow::Owned(args))
}

/// Distribution functions suspend with a private signed int seed. The
/// destination receives the updated seed only on a successful return.
fn distribution(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    operation: u32,
    args: &[Option<SourceExpr>],
) -> Option<Expr> {
    let mut dest = procedural::lvalue_from_expr(args.first()?.as_ref()?)?;
    let [lhs] = dest.as_mut_slice() else {
        return None;
    };
    positions::write(plan, context, process, lhs)?;
    let mut inputs = Vec::with_capacity(args.len());
    let mut seed = None;
    for (i, arg) in args.iter().enumerate() {
        let mut source = arg.as_ref()?.clone();
        if i == 0
            && let sv::ir::LValue::Select { msb, lsb, .. } = lhs
            && let SourceExpr::Select {
                msb: hi, lsb: lo, ..
            } = &mut source
        {
            *hi = msb.clone();
            *lo = lsb.clone();
        }
        let actual = context.expr(&source, None)?;
        let signed = actual.signed;
        let formal = direct::resize(direct::resize(actual, 32, signed), 32, true);
        let (cell, read) = host::cell(plan, process, "distribution_arg", &formal, ValueKind::Bits)?;
        process.actions.push(Action::Assign(cell.id, formal));
        if inputs.is_empty() {
            seed = Some(read);
        }
        inputs.push(cell);
    }
    let seed = seed?;
    let (result, read) = host::cell(plan, process, "distribution_result", &seed, ValueKind::Bits)?;
    let results = vec![result, inputs.first()?.clone()];
    host::call(
        process,
        celox_design::HostRequestKind::Distribution,
        operation,
        inputs,
        results,
        Vec::new(),
    )?;
    let write = context.write(lhs, seed, Driver::Comb)?;
    process.actions.push(Action::Execute(write));
    Some(read)
}

/// Move a request to the point where its value is needed. Bind each
/// result as a typed local so the surrounding expression keeps its normal
/// sizing, signedness and string conversions.
pub(super) fn stage(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    expr: &mut SourceExpr,
) -> Option<()> {
    stage_in_scope(plan, context, process, expr, None)
}

/// A blocking mailbox method is a statement. Its continuation must
/// check the enclosing named blocks before it retries the operation.
pub(super) fn stage_in_scope(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    expr: &mut SourceExpr,
    scope: Option<&mut Scope>,
) -> Option<()> {
    use sv::ir::BinaryOp as Binary;
    if matches!(
        expr,
        SourceExpr::Call {
            callee: Callee::Checked { .. },
            ..
        }
    ) {
        positions::checked_read(plan, context, process, expr)?;
    }
    match expr {
        SourceExpr::Call {
            callee: Callee::System(SystemFunction::Sampled),
            args,
            ..
        } => {
            let [Some(arg)] = args.as_slice() else {
                return None;
            };
            let mut names = HashSet::default();
            procedural::expr_idents(arg, &mut names);
            if names.iter().any(|name| {
                context.lookup(name).is_some()
                    && !context.hidden(name)
                    && !context.sampled.contains_key(name)
            }) {
                return None;
            }
            *expr = ff::rename_idents_with_sampling(arg, &context.sampled, true);
            return stage_in_scope(plan, context, process, expr, scope);
        }
        SourceExpr::Call {
            callee,
            args,
            arg_order,
        } => {
            if let Callee::Object(op) = callee {
                use sv::ir::ObjectOp;
                let mut traversal = ArrayLoop {
                    plan,
                    context,
                    process,
                };
                match op.as_ref() {
                    ObjectOp::Locator(locator)
                        if args
                            .iter()
                            .flatten()
                            .any(|e| host_expression(traversal.context, e)) =>
                    {
                        *expr = traversal.locator(locator.clone(), args).ok()?;
                        return Some(());
                    }
                    ObjectOp::ProjectedReduction {
                        source, op, width, ..
                    } if args
                        .iter()
                        .flatten()
                        .any(|e| host_expression(traversal.context, e)) =>
                    {
                        *expr = traversal
                            .projected_reduction(source.clone(), *op, *width, args)
                            .ok()?;
                        return Some(());
                    }
                    ObjectOp::RecordArrayBits(size) => {
                        *expr = traversal
                            .record_array_bits(size, args.first()?.as_ref()?)
                            .ok()?;
                        return Some(());
                    }
                    ObjectOp::Pattern(pattern) => {
                        *expr = traversal.aggregate_pattern(pattern.clone(), args).ok()?;
                        return Some(());
                    }
                    ObjectOp::TaggedAccess { .. } => {
                        let [Some(actual), Some(member)] = args.as_mut_slice() else {
                            return None;
                        };
                        stage(plan, context, process, actual)?;
                        let mut value = context.expr(actual, None)?;
                        capture(plan, context, process, &mut value)?;
                        let temp = context.temporary(plan, value, None)?;
                        *expr = member.substitute(sv::ir::TAGGED_VALUE, &temp)?;
                        return stage(plan, context, process, expr);
                    }
                    ObjectOp::TaggedEquality { width } => {
                        let [Some(left), Some(right), Some(predicate)] = args.as_slice() else {
                            return None;
                        };
                        let mut result = predicate.clone();
                        for (actual, binding) in
                            [left, right].into_iter().zip(sv::ir::TAGGED_OPERANDS)
                        {
                            let mut actual = actual.clone();
                            stage(plan, context, process, &mut actual)?;
                            let mut value = context.expr(&actual, Some(*width))?;
                            capture(plan, context, process, &mut value)?;
                            let temp = context.temporary(plan, value, None)?;
                            result = ff::containers::replace_expr(
                                &result,
                                &SourceExpr::Ident(binding.into()),
                                &temp,
                            );
                        }
                        *expr = result;
                        return stage(plan, context, process, expr);
                    }
                    _ => {}
                }
            }
            if matches!(
                builtin(context, callee),
                Some(sv::ir::DpiBuiltin::ReCompExec | sv::ir::DpiBuiltin::ReCompExecFree)
            ) {
                let Callee::Subroutine(name) = callee else {
                    unreachable!()
                };
                let mut actuals = args.clone();
                let dest = actuals.get_mut(3)?.take()?;
                let (id, slot) = control::slot(plan, &control::integer(32, 0), "regex_status")?;
                process.frame.as_mut()?.private.push(id);
                actuals[3] = Some(context.temporary(plan, slot.clone(), None)?);
                let result = context.invoke(name, &actuals, arg_order)?;
                let (cell, read) =
                    host::cell(plan, process, "regex_result", &result, ValueKind::Bits)?;
                process.actions.push(Action::Assign(cell.id, result));
                let mut lhs = procedural::lvalue_from_expr(&dest)?;
                let [target] = lhs.as_mut_slice() else {
                    return None;
                };
                positions::write(plan, context, process, target)?;
                let write = context.write(target, slot, Driver::Comb)?;
                process.actions.push(Action::Execute(write));
                *expr = context.temporary(plan, read, None)?;
                return Some(());
            }
            if builtin(context, callee) == Some(sv::ir::DpiBuiltin::HdlRead) {
                let Callee::Subroutine(name) = callee else {
                    unreachable!()
                };
                let import = context
                    .module
                    .dpi_imports()
                    .iter()
                    .find(|i| i.name() == name)?;
                let operation = import.hdl_read_operation()?;
                let mut path = None;
                let mut dest = None;
                for pos in 0..import.arguments().len() {
                    let position = arg_order.get(pos).copied().unwrap_or(pos);
                    let arg = args.get_mut(position)?.as_mut()?;
                    if position == 0 {
                        if host_expression(context, arg) {
                            stage(plan, context, process, arg)?;
                        }
                        let text = context.string_value(arg)?;
                        let (cell, _) =
                            host::cell(plan, process, "hdl_path", &text, ValueKind::StrRef)?;
                        process.actions.push(Action::Assign(cell.id, text));
                        path = Some(cell);
                    } else {
                        let mut lhs = procedural::lvalue_from_expr(arg)?;
                        let [target] = lhs.as_mut_slice() else {
                            return None;
                        };
                        positions::write(plan, context, process, target)?;
                        dest = Some(lhs);
                    }
                }
                let (status, read) = host::cell(
                    plan,
                    process,
                    "hdl_status",
                    &control::integer(32, 0),
                    ValueKind::Bits,
                )?;
                if operation != celox_design::hdl_read::READ {
                    host::call(
                        process,
                        celox_design::HostRequestKind::HdlRead,
                        operation,
                        vec![path?],
                        vec![status],
                        Vec::new(),
                    )?;
                    *expr = context.temporary(plan, read, None)?;
                    return Some(());
                }
                let width = import.arguments().get(1)?.r#type().width();
                let (data, value) = host::cell(
                    plan,
                    process,
                    "hdl_data",
                    &control::integer(width, 0),
                    ValueKind::Bits,
                )?;
                plan.variables[data.id].metadata.is_4state = true;
                let dest = dest?;
                let write = context.write(&dest[0], value, Driver::Comb)?;
                host::call(
                    process,
                    celox_design::HostRequestKind::HdlRead,
                    operation,
                    vec![path?],
                    vec![status, data],
                    Vec::new(),
                )?;
                process.actions.push(Action::Execute(DirectStmt::If(
                    read.clone(),
                    vec![write],
                    Vec::new(),
                )));
                if process.kind == ProcessKind::Regular {
                    process.actions.push(Action::PublishOutput);
                }
                *expr = context.temporary(plan, read, None)?;
                return Some(());
            }
            if let Callee::Subroutine(name) = callee
                && !context
                    .module
                    .dpi_imports()
                    .iter()
                    .any(|i| i.name() == name)
                && (context.host_function(name)
                    || args.iter().flatten().any(|e| host_expression(context, e)))
            {
                *expr = tasks::call(plan, context, process, name, args, arg_order)??;
                return Some(());
            }
            if !arg_order.is_sorted() {
                return None;
            }
            // Host outputs are places. Their address is captured at
            // binding, including any copy of a tagged member's index
            // in its guard. Staging them as input values would lose the
            // destination or issue the index call twice.
            use celox_design::ProcessOp::*;
            let inputs = match callee {
                Callee::System(
                    SystemFunction::Process(
                        MailboxGet | MailboxTryGet | MailboxPeek | MailboxTryPeek,
                    )
                    | SystemFunction::ValuePlusargs,
                ) => 1,
                Callee::System(
                    SystemFunction::Sscanf
                    | SystemFunction::Fscanf
                    | SystemFunction::ScopedScan { .. },
                ) => 2,
                _ => args.len(),
            };
            if let Some(last) = args
                .get(..inputs)?
                .iter()
                .rposition(|arg| arg.as_ref().is_some_and(|e| host_expression(context, e)))
            {
                // The selector or guard always runs once. Keep later operands
                // conditional so an unselected arm cannot issue a request.
                if last != 0 && matches!(callee, Callee::Checked { .. } | Callee::Lookup { .. }) {
                    return None;
                }
                let count = args.len();
                for (i, arg) in args[..=last].iter_mut().enumerate() {
                    let Some(arg) = arg else { return None };
                    if host_expression(context, arg) {
                        stage(plan, context, process, arg)?;
                    }
                    if i == last || matches!(arg, SourceExpr::Literal(_)) {
                        continue;
                    }
                    match callee {
                        Callee::Object(op) => {
                            use sv::ir::{ContainerOp, ObjectOp};
                            match op.as_ref() {
                                ObjectOp::Container {
                                    op: ContainerOp::Keyed { .. },
                                    ..
                                } => snapshot(plan, context, process, arg)?,

                                ObjectOp::Container {
                                    op: ContainerOp::Get,
                                    ..
                                } => snapshot(plan, context, process, arg)?,
                                // A formatted option value can suspend. Keep the
                                // receiver alive and evaluate it only once.
                                ObjectOp::Store(_)
                                | ObjectOp::Coverage(sv::ir::CoverageOp::SetOption { .. })
                                    if i == 0 =>
                                {
                                    let owner = context.expr(arg, Some(32))?;
                                    let (id, read) = control::operand(
                                        plan,
                                        context,
                                        process,
                                        &owner,
                                        ValueKind::ObjRef,
                                    )?;
                                    process.actions.push(Action::Assign(id, owner));
                                    *arg = context.temporary(plan, read, None)?;
                                }
                                ObjectOp::Container {
                                    op:
                                        op @ (ContainerOp::Set
                                        | ContainerOp::Insert
                                        | ContainerOp::PushBack
                                        | ContainerOp::PushFront),
                                    layout,
                                } => {
                                    // Keep the writable receiver. Capture a key at the
                                    // index type's width before evaluating the value.
                                    if i == 0 {
                                        capture_receiver(plan, context, process, arg)?;
                                    } else if i == 1 && count == 3 {
                                        capture_key(plan, context, process, arg, layout, *op)?;
                                    } else {
                                        return None;
                                    }
                                }
                                _ => return None,
                            }
                        }
                        Callee::String(_) | Callee::System(SystemFunction::Process(_)) => {
                            snapshot(plan, context, process, arg)?
                        }
                        _ => return None,
                    }
                }
            }
            let value = match callee {
                Callee::System(
                    function @ (SystemFunction::Sscanf
                    | SystemFunction::Fscanf
                    | SystemFunction::ScopedScan { .. }),
                ) => scan::lower(plan, context, process, *function, args)?,
                Callee::System(
                    f @ (SystemFunction::TestPlusargs | SystemFunction::ValuePlusargs),
                ) => file_io::plusargs(plan, context, process, *f, args)?,
                Callee::System(SystemFunction::System) => {
                    let mut inputs = Vec::new();
                    for arg in args {
                        let value = context.string_value(arg.as_ref()?)?;
                        let (cell, _) =
                            host::cell(plan, process, "system_arg", &value, ValueKind::StrRef)?;
                        process.actions.push(Action::Assign(cell.id, value));
                        inputs.push(cell);
                    }
                    let status = Expr {
                        width: 32,
                        signed: true,
                        op: Op::Const(0u8.into(), 0u8.into()),
                    };
                    let (result, read) =
                        host::cell(plan, process, "system_status", &status, ValueKind::Bits)?;
                    host::call(
                        process,
                        celox_design::HostRequestKind::System,
                        0,
                        inputs,
                        vec![result],
                        Vec::new(),
                    )?;
                    read
                }
                Callee::System(f) if file_io::operation(*f).is_some() => {
                    file_io::function(plan, context, process, *f, args)?
                }
                Callee::System(f) if ff::distribution_operation(*f).is_some() => distribution(
                    plan,
                    context,
                    process,
                    ff::distribution_operation(*f)?,
                    args,
                )?,
                Callee::System(SystemFunction::QFull) => synchronization::queue(
                    plan,
                    context,
                    process,
                    celox_design::StochasticQueueOp::Full,
                    args,
                )?,
                Callee::System(SystemFunction::Process(op)) => {
                    let value = if op.is_mailbox() {
                        mailbox::request(plan, context, process, *op, args, scope)?
                    } else {
                        request(plan, context, process, *op, args)?
                    };
                    let result = context.temporary(plan, value, None)?;
                    *expr = ff::process::result_expression(*op, result);
                    return Some(());
                }
                Callee::String(StringOp::Format { options }) => {
                    format_call(plan, context, process, options, args)?
                }
                _ => return Some(()),
            };
            *expr = context.temporary(plan, value, None)?;
        }
        SourceExpr::Unary { expr, .. } | SourceExpr::Resize { expr, .. } => {
            stage(plan, context, process, expr)?
        }
        SourceExpr::Select { .. } => positions::read(plan, context, process, expr)?,
        SourceExpr::Binary { left, op, right } => {
            stage(plan, context, process, left)?;
            if !host_expression(context, right) {
                return Some(());
            }
            if matches!(op, Binary::LogicAnd | Binary::LogicOr) {
                // Only a known false (&&) or known true (||) suppresses
                // the right operand. An unknown still evaluates it.
                let truth = truth(plan, context, process, left)?;
                guarded(
                    plan,
                    context,
                    process,
                    right,
                    &truth,
                    *op == Binary::LogicOr,
                )?;
            } else {
                snapshot(plan, context, process, left)?;
                stage(plan, context, process, right)?;
            }
        }
        SourceExpr::Inside {
            expr: selector,
            items,
        } => {
            stage(plan, context, process, selector)?;
            snapshot(plan, context, process, selector)?;
            for item in items {
                match item {
                    sv::ir::InsideItem::Value(v) => stage(plan, context, process, v)?,
                    sv::ir::InsideItem::Range { low, high } => {
                        stage(plan, context, process, low)?;
                        snapshot(plan, context, process, low)?;
                        stage(plan, context, process, high)?;
                    }
                }
            }
        }
        SourceExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            stage(plan, context, process, condition)?;
            let test = truth(plan, context, process, condition)?;
            guarded(plan, context, process, then_expr, &test, false)?;
            guarded(plan, context, process, else_expr, &test, true)?;
        }
        SourceExpr::Concat(parts) | SourceExpr::RepeatConcat { parts, .. } => {
            if let Some(last) = parts.iter().rposition(|e| host_expression(context, e)) {
                for (i, part) in parts[..=last].iter_mut().enumerate() {
                    stage(plan, context, process, part)?;
                    if i != last {
                        snapshot(plan, context, process, part)?;
                    }
                }
            }
        }
        _ => {}
    }
    Some(())
}

pub(super) fn truth(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    condition: &mut SourceExpr,
) -> Option<Expr> {
    let value = context.condition(condition)?;
    let mut test = Expr {
        width: 1,
        signed: false,
        op: Op::Unary(UnaryOp::Or, Box::new(value)),
    };
    capture(plan, context, process, &mut test)?;
    *condition = context.temporary(plan, test.clone(), None)?;
    Some(test)
}

/// An unknown condition evaluates both alternatives. Only skip a request
/// when the condition is definitely the opposite value.
fn guarded(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    expr: &mut SourceExpr,
    test: &Expr,
    skip: bool,
) -> Option<()> {
    if !host_expression(context, expr) {
        return Some(());
    }
    with_guard(process, test, skip, |process| {
        stage(plan, context, process, expr)
    })
}

pub(super) fn with_guard(
    process: &mut Process,
    test: &Expr,
    skip: bool,
    run: impl FnOnce(&mut Process) -> Option<()>,
) -> Option<()> {
    let enabled = Expr {
        width: 1,
        signed: false,
        op: Op::Binary(
            BinaryOp::NeCase,
            Box::new(test.clone()),
            Box::new(control::integer(1, u8::from(skip))),
        ),
    };
    let pc = process.actions.len();
    process.actions.push(Action::Jump(0));
    run(process)?;
    process.actions[pc] = Action::IfFalse(enabled, process.actions.len());
    Some(())
}

struct ArrayLoop<'a, 'm> {
    plan: &'a mut Plan,
    context: &'a mut Context<'m>,
    process: &'a mut Process,
}

impl Queries for ArrayLoop<'_, '_> {
    fn four_state(&self) -> bool {
        self.context.four_state
    }
    fn key_slot(
        &mut self,
        width: usize,
        signed: bool,
        four_state: bool,
        kind: ValueKind,
    ) -> String {
        self.typed_slot("locator_key", width, signed, four_state, kind)
    }
    fn locator_copy(&mut self, name: &str) -> Result<String, sv::AnalyzerError> {
        let slot = self
            .context
            .lookup(name)
            .ok_or_else(|| procedural::unsupported("array locator local"))?;
        let v = &self.plan.variables[slot];
        let mut var = self.context.variables[&v.id].clone();
        let name = self.typed_slot(
            "locator_chosen",
            v.width,
            v.signed,
            v.is_4state,
            v.value_kind,
        );
        let slot = self
            .context
            .lookup(&name)
            .ok_or_else(|| procedural::unsupported("array locator result"))?;
        let v = &self.plan.variables[slot];
        var.path = v.path.clone();
        var.activation_scratch = true;
        self.context.variables.insert(v.id, var);
        Ok(name)
    }
}

impl ArrayLoop<'_, '_> {
    fn typed_slot(
        &mut self,
        name: &str,
        width: usize,
        signed: bool,
        four_state: bool,
        kind: ValueKind,
    ) -> String {
        let mut shape = control::integer(width, 0);
        shape.signed = signed;
        let (slot, read) = control::slot(self.plan, &shape, name).expect("array scratch slot");
        let meta = &mut self.plan.variables[slot].metadata;
        meta.value_kind = kind;
        meta.is_4state = four_state;
        let Some(SourceExpr::Ident(name)) = self.context.temporary(self.plan, read, None) else {
            unreachable!()
        };
        name
    }
}

impl Traversal for ArrayLoop<'_, '_> {
    fn scratch(&mut self, name: &str, width: usize, signed: bool, kind: ValueKind) -> String {
        self.typed_slot(name, width, signed, false, kind)
    }
    fn run_traversal(&mut self, stmts: &[Stmt]) -> Result<bool, sv::AnalyzerError> {
        Ok(block(
            self.plan,
            self.context,
            stmts,
            self.process,
            &mut Scope::default(),
        )
        .is_some())
    }
}
