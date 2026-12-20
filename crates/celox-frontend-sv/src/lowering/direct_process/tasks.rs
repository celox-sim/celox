//! Bind task calls at the call site. Automatic formals allocate
//! the same shared cells as lexical locals, so detached children keep the
//! particular invocation's values after the caller returns.
use super::*;
use procedural::recursion::task_body;
use sv::ir::{Expr as SourceExpr, LValue};

#[derive(Default)]
pub(super) struct Features {
    pub framed: bool,
    pub observe_writes: bool,
    pub deferred: bool,
}

/// Classify waits in called bodies before binding any of the caller's
/// declarations. Bound code expansion and reject recursive call graphs.
pub(super) fn analyze(
    context: &mut Context<'_>,
    body: &[Stmt],
    depth: usize,
    remaining: &mut usize,
    features: &mut Features,
) -> Option<()> {
    if depth > procedural::MAX_CALL_DEPTH {
        return None;
    }
    for stmt in body {
        let mut complete = true;
        stmt.walk(&mut |s| {
            if !complete {
                return;
            }
            match s {
                Stmt::Assign { rhs, .. }
                | Stmt::Wait(rhs)
                | Stmt::If { condition: rhs, .. }
                | Stmt::Local {
                    init: Some(rhs), ..
                } if requests::host_expression(context, rhs) => features.framed = true,
                Stmt::SystemTask { task, .. }
                    if file_io::task(*task) || matches!(task, sv::ir::SystemTask::Queue(_)) =>
                {
                    features.framed = true
                }
                Stmt::SystemTask {
                    task,
                    assertion,
                    args,
                    ..
                } => {
                    // A memory load through a property needs a private owner
                    // even when the process has no other host calls.
                    if let Some(position) = task.memory_destination()
                        && matches!(
                            args.get(position),
                            Some(SystemTaskArg::Expr(SourceExpr::Call { .. }))
                        )
                    {
                        features.framed = true;
                    }
                    features.framed |= args.iter().any(|arg| requests::needs_stage(context, arg));
                    features.deferred |= assertion
                        .as_ref()
                        .is_some_and(|site| site.deferral != celox_design::AssertionDeferral::None);
                }
                Stmt::Call { name, args, .. }
                    if context.function_decl(name).is_some()
                        || context
                            .module
                            .dpi_imports()
                            .iter()
                            .any(|i| i.name() == name) =>
                {
                    features.framed |= context.host_functions.contains(name.as_str())
                        || args
                            .iter()
                            .flatten()
                            .any(|arg| requests::host_expression(context, arg));
                }
                Stmt::Call { name, .. } => {
                    features.framed = true;
                    complete = (|| {
                        let task = context.task(name)?;
                        *remaining =
                            remaining.checked_sub(task.body.len() + task.params.len() + 1)?;
                        analyze(
                            context,
                            &task_body(task, None)?,
                            depth + 1,
                            remaining,
                            features,
                        )
                    })()
                    .is_some();
                }
                Stmt::Fork { join, .. } => {
                    features.framed = true;
                    features.observe_writes |= *join == celox_design::ForkJoin::Arm;
                }
                Stmt::Eval(SourceExpr::Literal(_)) => {}
                Stmt::WaitFork | Stmt::DisableFork | Stmt::Eval(_) => features.framed = true,
                Stmt::WaitEvent(items) => {
                    for i in items {
                        features.framed |=
                            i.iff.is_some() || ff::events::named_item(&i.expr).is_some();
                        features.observe_writes |=
                            i.iff.is_some() || !matches!(i.expr, SourceExpr::Ident(_));
                    }
                }
                _ => {}
            }
        });
        if !complete {
            return None;
        }
    }
    Some(())
}

pub(super) fn open_local(context: &Context<'_>, process: &mut Process, name: &str) -> Option<()> {
    if let Some(frame) = &mut process.frame {
        let id = context.lookup(name)?;
        let slot = frame
            .locals
            .iter()
            .position(|(i, _)| *i == id)
            .unwrap_or_else(|| {
                frame.locals.push((id, name.to_owned()));
                frame.locals.len() - 1
            });
        process.actions.push(Action::Local(slot));
    }
    Some(())
}

fn descending_function(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    task: &sv::ir::Subroutine,
) -> Option<Vec<Stmt>> {
    let descent = procedural::recursion::descent(context, task)?;
    let left = descent.count;
    if context.precision(left).is_some() {
        return None;
    }
    let count = context.expr(left, None)?;
    if count.width > 64 {
        return None;
    }
    let (saved, read) = host::cell(
        plan,
        process,
        "recursion_count",
        &count,
        celox_design::ValueKind::Bits,
    )?;
    process.actions.push(Action::Assign(saved.id, count));
    let saved = context.temporary(plan, read, None)?;
    let SourceExpr::Ident(scratch) = &saved else {
        return None;
    };
    Some(descent.expand(scratch.clone()))
}

pub(super) fn call(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    name: &str,
    args: &[Option<SourceExpr>],
    order: &[usize],
) -> Option<()> {
    let (declaration, task) = context.declaration(name)?;
    if !task.result_leaves.is_empty() {
        return None;
    }
    // Calls reached through a detached function body can enter a task
    // outside the initial statement tree analyzed by analyze().
    if context.active_tasks.len() >= procedural::MAX_CALL_DEPTH
        || context.active_tasks.contains(&task.name.as_str())
    {
        return None;
    }
    context.active_tasks.push(&task.name);
    // Retain the receiver before a default can execute another method
    // or change the array index used to select this object.
    let mut saved;
    let args = if task.class_member
        && task
            .params
            .iter()
            .enumerate()
            .any(|(i, p)| p.default.is_some() && args.get(i).is_none_or(Option::is_none))
    {
        saved = args.to_vec();
        let owner = saved.first_mut()?.as_mut()?;
        let value = context.expr(owner, Some(32))?;
        let (cell, read) = host::cell(
            plan,
            process,
            "receiver",
            &value,
            celox_design::ValueKind::ObjRef,
        )?;
        process.actions.push(Action::Assign(cell.id, value));
        *owner = context.temporary(plan, read, None)?;
        &saved[..]
    } else {
        args
    };
    let args = context.bind_arguments(task, args, order)?;
    let refs = args.refs;
    let mut scope = Scope::default();
    let mut aliases = Vec::new();
    let mut start = 0;
    for (end, formal, actual) in args.captures {
        block(plan, context, &args.inputs[start..end], process, &mut scope)?;
        start = end;
        aliases.push(capture_alias(plan, context, process, formal, actual)?);
    }
    block(plan, context, &args.inputs[start..], process, &mut scope)?;
    // Some automatic cells, such as the saved RHS of a delayed
    // assignment, have no explicit local declaration in the statement tree.
    let mut declared: HashSet<&str> = task.params.iter().map(|p| p.name.as_str()).collect();
    for stmt in &task.body {
        stmt.walk(&mut |s| {
            if let Stmt::Local { name, .. } = s {
                declared.insert(name);
            }
        });
    }
    for name in &task.automatic_locals {
        if !declared.contains(name.as_str()) {
            open_local(context, process, name)?;
        }
    }
    let tail = task_body(task, None)?;
    let mut body = if matches!(tail, std::borrow::Cow::Owned(_))
        && task.automatic
        && task.body.iter().any(|s| {
            matches!(
                s,
                Stmt::Fork {
                    join: celox_design::ForkJoin::None,
                    ..
                }
            )
        }) {
        let [param] = task.params.as_slice() else {
            return None;
        };
        let value = context.expr(&SourceExpr::Ident(param.name.clone()), None)?;
        let (_, read) = host::cell(
            plan,
            process,
            "tail_input",
            &value,
            celox_design::ValueKind::Bits,
        )?;
        let saved = context.temporary(plan, read, None)?;
        task_body(task, Some(&saved))?
    } else if task.is_task || matches!(tail, std::borrow::Cow::Owned(_)) {
        tail
    } else if let Some(body) = descending_function(plan, context, process, task) {
        std::borrow::Cow::Owned(body)
    } else if let [prefix @ .., Stmt::Return(value)] = task.body.as_slice() {
        let mut body = prefix.to_vec();
        if let Some(rhs) = value {
            body.push(Stmt::Assign {
                lhs: LValue::Ident(task.return_var.clone()?),
                rhs: rhs.clone(),
                nonblocking: false,
            });
        }
        std::borrow::Cow::Owned(body)
    } else {
        std::borrow::Cow::Borrowed(task.body.as_slice())
    };
    if !refs.is_empty() {
        // Ref formals name the caller's storage even across suspension.
        for stmt in body.to_mut() {
            stmt.visit_mut(
                &mut |e| *e = ff::rename_idents(e, &refs),
                &mut |lhs| {
                    let name = match lhs {
                        LValue::Ident(name) | LValue::Select { name, .. } => name,
                    };
                    if let Some(actual) = refs.get(name) {
                        name.clone_from(actual);
                    }
                },
                &mut |_| {},
            );
        }
    }
    for alias in aliases {
        let mut partial = false;
        let rewritten = alias
            .rewrite(body.into_owned(), &|e| context.constant(e), &mut |_| {
                partial = true;
                String::new()
            })
            .ok()?;
        if partial {
            return None;
        }
        body = std::borrow::Cow::Owned(rewritten);
    }
    scope.returns = Some(Vec::new());
    scope.result = task.return_var.clone();
    let parent = context.locations.enter(&body);
    block(plan, context, &body, process, &mut scope)?;
    context.locations.leave(parent, declaration);
    // Early returns resume at copy-out, including after a suspension.
    let copy_out = process.actions.len();
    for i in scope.returns.take()? {
        process.actions[i] = Action::Jump(copy_out);
    }
    block(plan, context, &args.outputs, process, &mut scope)?;
    context.active_tasks.pop();
    Some(())
}

// Freeze the address, leaving the value live. The frame owns each
// activation's captured position or object through suspension.
fn capture_alias(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    formal: String,
    actual: SourceExpr,
) -> Option<ff::references::Alias> {
    use ff::references::{Alias, Target};
    use sv::ir::{Callee, ObjectOp};
    let formal_slot = plan.variables.get(context.lookup(&formal)?)?;
    let width = formal_slot.width;
    let declaration = formal_slot.id;
    let capture = |process: &mut Process,
                   plan: &mut Plan,
                   context: &mut Context<'_>,
                   value: Expr,
                   object: bool| {
        let (id, read) = control::slot(
            plan,
            &value,
            if object { "ref_object" } else { "ref_position" },
        )?;
        if let Some(frame) = &mut process.frame {
            frame.private.push(id);
        }
        context
            .locations
            .reference(declaration, plan.variables[id].id);
        if object {
            plan.variables[id].metadata.value_kind = celox_design::ValueKind::ObjRef;
            plan.variables[id].metadata.is_4state = false;
        }
        process.actions.push(Action::Assign(id, value));
        let SourceExpr::Ident(name) = context.temporary(plan, read, None)? else {
            return None;
        };
        Some(name)
    };
    let target = match ff::into_element_place(actual) {
        SourceExpr::Select {
            expr, lsb, signed, ..
        } => {
            let SourceExpr::Ident(name) = *expr else {
                return None;
            };
            let total = plan.variables.get(context.lookup(&name)?)?.width;
            let index =
                ff::references::element_index(&lsb, width, context.constants, context.parameters);
            let value = context.expr(&expr_from_const_expr_with_calls(&index, true)?, None)?;
            let position = capture(process, plan, context, value, false)?;
            Target::Element {
                element: Box::new(ff::references::frozen_element(name, position, width)),
                signed,
                width,
                total,
            }
        }
        SourceExpr::Call {
            callee: Callee::Object(op),
            args,
            ..
        } => {
            use celox_frontend_core::direct::ContainerMethod;
            use sv::ir::{ContainerKind, ContainerOp};
            match *op {
                ObjectOp::Load(field) => {
                    let [Some(receiver)] = args.as_slice() else {
                        return None;
                    };
                    let value = context.expr(receiver, Some(32))?;
                    let handle = capture(process, plan, context, value, true)?;
                    Target::Property {
                        handle,
                        field,
                        queue: None,
                    }
                }
                ObjectOp::Container {
                    op: method @ (ContainerOp::Get | ContainerOp::RefValue),
                    layout,
                } if matches!(
                    layout.kind,
                    ContainerKind::Queue { .. } | ContainerKind::Dynamic
                ) =>
                {
                    let [Some(receiver), Some(index)] = args.as_slice() else {
                        return None;
                    };
                    // Capture the entire place from the root outwards. A
                    // stored element still needs its parent for copy-on-write,
                    // but must never re-run the parent's selector on resume.
                    // A forwarded RefValue already carries a bound cell.
                    let queue = match receiver {
                        SourceExpr::Call {
                            callee: Callee::Object(owner),
                            ..
                        } if matches!(
                            owner.as_ref(),
                            ObjectOp::Load(_)
                                | ObjectOp::Container {
                                    op: ContainerOp::Get,
                                    ..
                                }
                        ) =>
                        {
                            capture_alias(plan, context, process, formal.clone(), receiver.clone())?
                                .load()
                        }
                        _ => receiver.clone(),
                    };
                    if method == ContainerOp::Get && context.fixed_row(&layout, index) {
                        let value = context.expr(index, Some(64))?;
                        let index = capture(process, plan, context, value, false)?;
                        context.fixed_row_indices.insert(context.lookup(&index)?);
                        Target::QueueRow {
                            array: Box::new(queue),
                            index,
                            layout: Box::new(layout),
                        }
                    } else {
                        let handle = if method == ContainerOp::RefValue {
                            let SourceExpr::Ident(handle) = index else {
                                return None;
                            };
                            handle.clone()
                        } else {
                            let get = ObjectOp::Container {
                                op: ContainerOp::Get,
                                layout: layout.clone(),
                            };
                            let element = context
                                .object(&get, &[Some(queue.clone()), Some(index.clone())])?;
                            let Op::Container(ContainerMethod::Element { .. }, param, mut values) =
                                element.op
                            else {
                                return None;
                            };
                            values.truncate(2);
                            context.container_receiver(values.first()?, &queue)?;
                            let cell = Expr {
                                width: 32,
                                signed: false,
                                op: Op::Container(ContainerMethod::Capture, param, values),
                            };
                            capture(process, plan, context, cell, true)?
                        };
                        Target::Property {
                            handle,
                            field: ff::containers::cell_field(&layout),
                            queue: Some((Box::new(queue), Box::new(layout))),
                        }
                    }
                }
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(Alias {
        source_name: formal.clone(),
        formal,
        target,
    })
}
