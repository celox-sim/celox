//! Bind task calls at the call site. Automatic formals allocate
//! the same shared cells as lexical locals, so detached children keep the
//! particular invocation's values after the caller returns.
use super::*;
use sv::ir::{Expr as SourceExpr, LValue, ParamDirection};

#[derive(Default)]
pub(super) struct Features {
    pub framed: bool,
    pub observe_writes: bool,
    pub deferred: bool,
}

/// A tail call with a single changing input needs no return stack. Re-enter
/// through the same loop header, including after a wait or a joined fork.
/// A detached child can still see the old input, so bind a fresh cell then.
fn task_body<'a>(
    task: &'a sv::ir::Subroutine,
    saved: Option<&SourceExpr>,
) -> Option<std::borrow::Cow<'a, [Stmt]>> {
    use std::borrow::Cow;
    let body = task.body.as_slice();
    let (prefix, condition, before, tail, other) = match body {
        [
            prefix @ ..,
            Stmt::If {
                condition,
                then_body,
                else_body,
            },
        ] if !then_body.is_empty() => {
            let (tail, before) = then_body.split_last()?;
            (prefix, Some(condition), before, tail, else_body.as_slice())
        }
        [prefix @ .., tail @ Stmt::Call { .. }] => (prefix, None, &[][..], tail, &[][..]),
        _ => return Some(Cow::Borrowed(body)),
    };
    let Stmt::Call {
        name,
        args,
        arg_order,
    } = tail
    else {
        return Some(Cow::Borrowed(body));
    };
    if *name != task.name {
        return Some(Cow::Borrowed(body));
    }
    if !arg_order.is_sorted() || args.len() != task.params.len() {
        return None;
    }
    let mut update = None;
    for (arg, formal) in args.iter().zip(&task.params) {
        let value = arg.as_ref()?;
        if matches!(value, SourceExpr::Ident(var) if *var == formal.name) {
            continue;
        }
        if update.is_some() || formal.direction != ParamDirection::Input {
            return None;
        }
        update = Some((&formal.name, value));
    }
    let (formal, value) = update?;
    let mut steps = before.to_vec();
    if let Some(read @ SourceExpr::Ident(temp)) = saved {
        steps.push(Stmt::Assign {
            lhs: LValue::Ident(temp.clone()),
            rhs: value.clone(),
            nonblocking: false,
        });
        steps.push(Stmt::Local {
            name: formal.clone(),
            init: Some(read.clone()),
        });
    } else {
        steps.push(Stmt::Assign {
            lhs: LValue::Ident(formal.clone()),
            rhs: value.clone(),
            nonblocking: false,
        });
    }
    let mut iteration = prefix.to_vec();
    if let Some(condition) = condition {
        let mut exit = other.to_vec();
        exit.push(Stmt::Break);
        iteration.push(Stmt::If {
            condition: condition.clone(),
            then_body: steps,
            else_body: exit,
        });
    } else {
        iteration.extend(steps);
    }
    Some(Cow::Owned(vec![Stmt::Loop {
        kind: LoopKind::Forever,
        init: Vec::new(),
        condition: None,
        step: Vec::new(),
        body: iteration,
    }]))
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
                    assertion, args, ..
                } => {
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

/// A descending automatic function with invariant inputs can use two
/// loops instead of expanding a recursive call graph. Open a fresh cell
/// on each return so a detached child retains that invocation's argument.
fn descending_function(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    task: &sv::ir::Subroutine,
) -> Option<Vec<Stmt>> {
    use sv::ir::{BinaryOp as B, Expr as E};
    if !task.automatic
        || task.return_type.is_some()
        || task
            .params
            .iter()
            .any(|p| p.direction != ParamDirection::Input)
    {
        return None;
    }
    let at = task
        .body
        .iter()
        .position(|s| matches!(s, Stmt::If { .. }))?;
    let (prefix, rest) = task.body.split_at(at);
    let [
        Stmt::If {
            condition:
                E::Binary {
                    left,
                    op: B::Gt,
                    right,
                },
            then_body,
            else_body,
        },
        suffix @ ..,
    ] = rest
    else {
        return None;
    };
    let [
        Stmt::Call {
            name,
            args,
            arg_order,
        },
    ] = then_body.as_slice()
    else {
        return None;
    };
    let E::Ident(counter) = left.as_ref() else {
        return None;
    };
    if name != &task.name
        || !else_body.is_empty()
        || !matches!(&**right,E::Literal(n) if n=="0")
        || !arg_order.is_sorted()
        || args.len() != task.params.len()
        || !prefix.iter().all(|s| {
            matches!(
                s,
                Stmt::Assign {
                    nonblocking: false,
                    ..
                }
            )
        })
        || task
            .automatic_locals
            .iter()
            .any(|n| !task.params.iter().any(|p| p.name == *n))
    {
        return None;
    }
    let mut written = HashSet::default();
    procedural::written_names_with_calls(context.module, prefix, &mut written);
    procedural::written_names_with_calls(context.module, suffix, &mut written);
    let mut update = None;
    for (p, arg) in task.params.iter().zip(args) {
        let value = arg.as_ref()?;
        if written.contains(&p.name) {
            return None;
        }
        if p.name == *counter {
            let E::Binary {
                left,
                op: B::Sub,
                right,
            } = value
            else {
                return None;
            };
            if !matches!(left.as_ref(),E::Ident(n) if n==counter)
                || !matches!(right.as_ref(),E::Literal(n) if n=="1")
            {
                return None;
            }
            update = Some(value.clone());
        } else if !matches!(value,E::Ident(n) if *n==p.name) {
            return None;
        }
    }
    let decrement = update?;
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
    let E::Ident(scratch) = &saved else {
        return None;
    };
    let mut down = prefix.to_vec();
    down.push(Stmt::Assign {
        lhs: LValue::Ident(counter.clone()),
        rhs: decrement,
        nonblocking: false,
    });
    let mut up = vec![
        Stmt::Assign {
            lhs: LValue::Ident(scratch.clone()),
            rhs: E::Binary {
                left: left.clone(),
                op: B::Add,
                right: Box::new(E::Literal("1".into())),
            },
            nonblocking: false,
        },
        Stmt::Local {
            name: counter.clone(),
            init: Some(saved.clone()),
        },
    ];
    up.extend_from_slice(suffix);
    // Repeat captures its count at entry, so the second loop can reuse
    // the saved count to carry the value across the change of binding.
    let repeat = |body| Stmt::Loop {
        kind: LoopKind::Repeat(saved.clone()),
        init: Vec::new(),
        condition: None,
        step: Vec::new(),
        body,
    };
    let mut result = vec![repeat(down)];
    result.extend_from_slice(prefix);
    result.extend_from_slice(suffix);
    result.push(repeat(up));
    Some(result)
}

pub(super) fn call(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    name: &str,
    args: &[Option<SourceExpr>],
    order: &[usize],
) -> Option<()> {
    let task = context.task(name).or_else(|| context.function_decl(name))?;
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
    block(plan, context, &body, process, &mut scope)?;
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
    use sv::ir::{Callee, ConstExpr, ObjectOp};
    let width = plan.variables.get(context.lookup(&formal)?)?.width;
    let mut capture = |plan: &mut Plan, context: &mut Context<'_>, value: Expr, object: bool| {
        let (id, read) = control::slot(
            plan,
            &value,
            if object { "ref_object" } else { "ref_position" },
        )?;
        if let Some(frame) = &mut process.frame {
            frame.private.push(id);
        }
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
    let target = match actual {
        SourceExpr::Select {
            expr, lsb, signed, ..
        } => {
            let SourceExpr::Ident(name) = *expr else {
                return None;
            };
            let total = plan.variables.get(context.lookup(&name)?)?.width;
            let value = context.expr(&expr_from_const_expr_with_calls(&lsb, true)?, None)?;
            let position = capture(plan, context, value, false)?;
            context.array_positions.insert(position.clone());
            let lsb = ConstExpr::Ident(position);
            let msb = ConstExpr::Binary {
                left: Box::new(lsb.clone()),
                op: sv::ir::BinaryOp::Add,
                right: Box::new(ConstExpr::Literal(width.checked_sub(1)?.to_string())),
            };
            Target::Element {
                element: Box::new(LValue::Select {
                    name,
                    msb,
                    lsb,
                    array_slice_width: None,
                    array_slice_reversed: false,
                    window: None,
                }),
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
            let ObjectOp::Load(field) = *op else {
                return None;
            };
            let [Some(receiver)] = args.as_slice() else {
                return None;
            };
            let value = context.expr(receiver, Some(32))?;
            let handle = capture(plan, context, value, true)?;
            Target::Property {
                handle,
                field,
                queue: None,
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
