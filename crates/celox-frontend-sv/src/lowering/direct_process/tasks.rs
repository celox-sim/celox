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
    pub scanned: HashSet<procedural::SubroutineId>,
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
            features.framed |= positions::assignment(context, s);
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
                    features.framed |= context.host_function(name)
                        || args
                            .iter()
                            .flatten()
                            .any(|arg| requests::host_expression(context, arg));
                }
                Stmt::Call { name, .. } => {
                    features.framed = true;
                    complete = (|| {
                        let (id, task) = context.declaration(name)?;
                        if !features.scanned.insert(id) {
                            return Some(());
                        }
                        *remaining =
                            remaining.checked_sub(task.body.len() + task.params.len() + 1)?;
                        analyze(
                            context,
                            task_body(task, None).as_deref().unwrap_or(&task.body),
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
                Stmt::WaitFork | Stmt::DisableFork | Stmt::Eval(_) | Stmt::Postponed(_) => {
                    features.framed = true
                }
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

pub(super) fn private(context: &Context<'_>) -> bool {
    context.expanding.is_empty()
        && context.active_tasks.last().is_some_and(|id| {
            !context.recursive_calls.contains(id) && !context.shared_locals.contains(id)
        })
}

fn local_index(frame: &mut celox_frontend_core::direct::Frame, id: usize, name: &str) -> usize {
    frame
        .locals
        .iter()
        .position(|(i, _)| *i == id)
        .unwrap_or_else(|| {
            frame.locals.push((id, name.to_owned()));
            frame.locals.len() - 1
        })
}

pub(super) fn open_local(context: &Context<'_>, process: &mut Process, name: &str) -> Option<()> {
    if !context.in_postponed
        && let Some(frame) = &mut process.frame
    {
        let slot = local_index(frame, context.lookup(name)?, name);
        process.actions.push(Action::Local(slot));
    }
    Some(())
}

/// A module variable can be named directly by the callee. A reference to
/// an automatic local must follow this invocation's cell, even when the
/// callee opens its own instance of the same declaration.
fn borrow_locals(
    context: &Context<'_>,
    process: &mut Process,
    refs: &mut HashMap<String, String>,
) -> Option<Vec<celox_design::CallReference>> {
    let frame = process.frame.as_mut()?;
    let mut locals = Vec::new();
    for (name, actual) in refs.iter() {
        let id = context.lookup(actual)?;
        if let Some(index) = frame.locals.iter().position(|(v, _)| *v == id) {
            locals.push((context.lookup(name)?, index, name.clone()));
        }
    }
    locals.sort_unstable_by_key(|(id, _, _)| *id);
    let mut bindings = Vec::with_capacity(locals.len());
    let mut borrowed = HashMap::<usize, String>::default();
    for (id, actual, name) in locals {
        if let Some(first) = borrowed.get(&actual) {
            // More than one formal can denote the same cell.
            refs.insert(name, first.clone());
        } else {
            let formal = local_index(frame, id, &name);
            refs.remove(&name);
            borrowed.insert(actual, name);
            bindings.push(celox_design::CallReference { actual, formal });
        }
    }
    Some(bindings)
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

impl CallKey {
    /// Each declaration must have the same kind of continuation at every
    /// call site. Recursive calls specialize the body by reference targets.
    fn bind(
        context: &Context<'_>,
        declaration: procedural::SubroutineId,
        args: &direct::Arguments,
    ) -> Option<Self> {
        if !context.recursive_calls.contains(&declaration)
            && (!args.captures.is_empty()
                || declaration.resolve(context.module).is_task
                    && context.timed_calls.contains(&declaration)
                    && !context.framed_tasks.contains(&declaration))
        {
            return None;
        }
        let mut places = Vec::with_capacity(args.refs.len() + args.captures.len());
        for (formal, actual) in &args.refs {
            places.push((
                context.lookup(formal)?,
                ReferencePlace::Variable(context.lookup(actual)?),
            ));
        }
        for (_, formal, actual) in &args.captures {
            use sv::ir::{Callee, ObjectOp};
            let place = match actual {
                SourceExpr::Select { expr, signed, .. } => {
                    let SourceExpr::Ident(array) = expr.as_ref() else {
                        return None;
                    };
                    ReferencePlace::Element {
                        array: context.lookup(array)?,
                        signed: *signed,
                    }
                }
                SourceExpr::Call {
                    callee: Callee::Object(op),
                    ..
                } => {
                    let ObjectOp::Load(field) = op.as_ref() else {
                        return None;
                    };
                    ReferencePlace::Property(*field)
                }
                _ => return None,
            };
            places.push((context.lookup(formal)?, place));
        }
        // Named actuals may be evaluated in different orders.
        places.sort_unstable_by_key(|(formal, _)| *formal);
        Some(Self {
            declaration,
            places,
        })
    }
}

pub(super) fn call(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    name: &str,
    args: &[Option<SourceExpr>],
    order: &[usize],
) -> Option<Option<SourceExpr>> {
    let (declaration, task) = context.declaration(name)?;
    if !task.result_leaves.is_empty() {
        return None;
    }
    // Calls reached through a detached function body can enter a task
    // outside the initial statement tree analyzed by analyze().
    if context.active_tasks.len() >= procedural::MAX_CALL_DEPTH {
        return None;
    }
    context.active_tasks.push(declaration);
    // Retain the receiver before a default can execute another method
    // or change the array index used to select this object.
    let mut saved;
    let args = if task.defaults_read_object(args) {
        saved = args.to_vec();
        let owner = saved.first_mut()?.as_mut()?;
        requests::stage(plan, context, process, owner)?;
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
    let mut stores = Vec::new();
    let mut save = |ctx: &mut Context<'_>, slot: direct::CopySlot<'_>| {
        let name = match slot {
            direct::CopySlot::Result(name) => name,
            direct::CopySlot::Receiver | direct::CopySlot::Scratch { .. } => {
                let (width, signed, kind) = match slot {
                    direct::CopySlot::Receiver => (
                        celox_design::HANDLE_WIDTH,
                        false,
                        celox_design::ValueKind::ObjRef,
                    ),
                    direct::CopySlot::Scratch { width, signed } => {
                        (width, signed, celox_design::ValueKind::Bits)
                    }
                    _ => unreachable!(),
                };
                let bits = Expr {
                    width,
                    signed,
                    op: Op::Const(0u8.into(), 0u8.into()),
                };
                let (_, read) = host::cell(plan, process, "copy_out", &bits, kind)?;
                return ctx.temporary(plan, read, None);
            }
        };
        let source = SourceExpr::Ident(name.to_owned());
        let formal = ctx.lookup(name)?;
        let value = ctx.expr(&source, None)?;
        let kind = plan.variables[formal].value_kind;
        let (cell, read) = host::cell(plan, process, "returned", &value, kind)?;
        let id = cell.id;
        let precision = ctx.precision(&source);
        plan.variables[id].metadata.is_4state = plan.variables[formal].is_4state;
        stores.push(Action::Assign(id, value));
        ctx.temporary(plan, read, precision)
    };
    let result = if let Some(name) = task.return_var.as_ref() {
        Some(save(context, direct::CopySlot::Result(name))?)
    } else {
        None
    };
    let nested = args
        .iter()
        .flatten()
        .any(|value| requests::host_expression(context, value));
    // Copy-out resolves the place after the call. Stage selectors with
    // side effects once before the read-modify-write duplicates the address.
    let mut args = context.bind_outputs(task, args, order, save, |actual| {
        (ff::scalar_selection(actual).1.is_some() || ff::row_place(actual).is_some())
            && procedural::expr_calls(actual, &mut positions::needed)
    })?;
    let key = (!context.in_postponed)
        .then(|| {
            process
                .frame
                .as_ref()
                .and_then(|_| CallKey::bind(context, declaration, &args))
        })
        .flatten();
    let shared = key.is_some();
    let defaulted = if shared && context.timed_calls.contains(&declaration) {
        procedural::unit_defaulted_params(task, |name| {
            context.lookup(name).is_some() || context.constants.contains_key(name)
        })
    } else {
        Vec::new()
    };
    let bits = args.omit_inputs(&defaulted);
    let mut refs = args.refs;
    let borrowed = if shared {
        borrow_locals(context, process, &mut refs)?
    } else {
        Vec::new()
    };
    let mut scope = Scope::default();
    let mut aliases = Vec::new();
    // As in ff::inline_calls, evaluate captured addresses before input
    // values for shared calls (IEEE 1800-2023 13.5). Both must still
    // see the caller, on initial entry and on every recursive edge.
    let mut captured = Vec::new();
    let mut start = 0;
    for (end, formal, mut actual) in args.captures {
        if !shared {
            block(plan, context, &args.inputs[start..end], process, &mut scope)?;
            start = end;
        }
        // Capture a reference actual at entry. Output copy-out
        // assignments resolve their own selects at return (13.5).
        if matches!(actual, SourceExpr::Select { .. })
            && requests::host_expression(context, &actual)
        {
            positions::read(plan, context, process, &mut actual)?;
        }
        aliases.push(capture_alias(
            plan,
            context,
            process,
            formal,
            actual,
            shared.then_some(&mut captured),
        )?);
    }
    captured.sort_unstable_by_key(|(slot, _)| slot.formal);
    // Inputs belong to the caller until the call begins. A later actual
    // may enter this very call site before we consume an earlier value.
    if shared && (nested || context.recursive_calls.contains(&declaration) || !borrowed.is_empty())
    {
        for input in &mut args.inputs {
            let (name, value) = match input {
                Stmt::Local {
                    name,
                    init: Some(v),
                }
                | Stmt::Assign {
                    lhs: LValue::Ident(name),
                    rhs: v,
                    ..
                } => (name, v),
                _ => continue,
            };
            if matches!(value, SourceExpr::Literal(_)) {
                continue;
            }
            let id = context.lookup(name)?;
            let formal = context.expr(&SourceExpr::Ident(name.clone()), None)?;
            let kind = plan.variables[id].value_kind;
            let precision = context.precision(&SourceExpr::Ident(name.clone()));
            let (saved, read) = control::operand(plan, context, process, &formal, kind)?;
            plan.variables[saved].metadata.is_4state = plan.variables[id].is_4state;
            let temp = context.temporary(plan, read, precision)?;
            let SourceExpr::Ident(slot) = temp.clone() else {
                return None;
            };
            let stage = Stmt::Assign {
                lhs: LValue::Ident(slot),
                rhs: std::mem::replace(value, temp),
                nonblocking: false,
            };
            block(plan, context, &[stage], process, &mut Scope::default())?;
        }
    }
    let return_pc = if shared {
        process.actions.push(Action::EnterCall(borrowed));
        process.actions.push(Action::Jump(0));
        Some(process.actions.len() - 1)
    } else {
        None
    };
    block(plan, context, &args.inputs[start..], process, &mut scope)?;
    let mut omitted = None;
    if !defaulted.is_empty() {
        let value = Expr {
            width: 64,
            signed: false,
            op: Op::Const(bits.into(), 0u8.into()),
        };
        let id = if let Some(body) = context.host_units.get(key.as_ref()?) {
            body.omitted?
        } else {
            let (id, read) = control::slot(plan, &value, "call_omitted")?;
            plan.variables[id].metadata.is_4state = false;
            context.temporary(plan, read, None)?;
            id
        };
        let name = plan.variables[id].path.first()?;
        open_local(context, process, name)?;
        process.actions.push(Action::Assign(id, value));
        omitted = Some(id);
    }
    let mut unit = None;
    if let (Some(key), Some(pc)) = (key, return_pc) {
        let known = context.host_units.get(&key);
        let entry = known.map_or(process.actions.len(), |body| body.entry);
        if context.timed_calls.contains(&declaration) {
            context.locations.call(declaration, pc, entry);
            unit = Some(entry);
        }
        if let Some(body) = known {
            // The body's slots are shadowed only after all actuals have
            // been read. LeaveCall restores the previous bindings.
            let frame = process.frame.as_ref()?;
            debug_assert_eq!(body.references.len(), captured.len());
            for (dst, (src, read)) in body.references.iter().zip(captured) {
                debug_assert_eq!(dst.formal, src.formal);
                process.actions.push(Action::Local(dst.local));
                process
                    .actions
                    .push(Action::Assign(frame.locals[dst.local].0, read));
            }
            process.actions.push(Action::Jump(entry));
            return finish_call(
                plan,
                context,
                process,
                (&args.outputs, args.deferred),
                scope,
                (return_pc, stores, result),
            );
        }
        context.host_units.insert(
            key,
            CallBody {
                entry,
                omitted,
                references: captured.iter().map(|(slot, _)| *slot).collect(),
            },
        );
    }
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
    // A resumable unit shares its body with every call, including back
    // edges. Keep those edges and their lexical waits intact. Only inline
    // expansions use the loop rewrites shared with ff::expand_recursive.
    let tail = if unit.is_some() {
        std::borrow::Cow::Borrowed(task.body.as_slice())
    } else {
        task_body(task, None).unwrap_or(std::borrow::Cow::Borrowed(&task.body))
    };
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
    } else if unit.is_none()
        && let Some(body) = descending_function(plan, context, process, task)
    {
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
    if let Some(id) = omitted {
        procedural::prepend_defaults(
            body.to_mut(),
            task,
            plan.variables[id].path.first()?,
            &defaulted,
        );
    }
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
        let mut partial = None;
        let rewritten = alias
            .rewrite(body.into_owned(), &|e| context.constant(e), &mut |field| {
                // Keep the raw array private to this activation, including
                // when a call suspends between the load and the store.
                let value = Expr {
                    width: field.width as usize,
                    signed: field.signed,
                    op: Op::Const(0u8.into(), 0u8.into()),
                };
                let (cell, read) = host::cell(
                    plan,
                    process,
                    "ref_part",
                    &value,
                    celox_design::ValueKind::Bits,
                )?;
                plan.variables[cell.id].metadata.is_4state = field.four_state;
                partial = Some(read);
                Some(plan.variables[cell.id].path[0].clone())
            })
            .ok()?;
        if let Some(read) = partial {
            context.temporary(plan, read, None)?;
        }
        body = std::borrow::Cow::Owned(rewritten);
    }
    scope.returns = Some(Vec::new());
    scope.result = task.return_var.clone();
    let parent = context.locations.enter(&body);
    for (slot, _) in captured {
        let id = process.frame.as_ref()?.locals[slot.local].0;
        context
            .locations
            .reference(slot.formal, plan.variables[id].id);
    }
    if let Some(id) = omitted {
        context.locations.omitted(plan.variables[id].id);
    }
    block(plan, context, &body, process, &mut scope)?;
    if let Some(unit) = unit {
        context.locations.leave_body(parent, unit);
    } else {
        context.locations.leave(parent, declaration);
    }
    // Early returns resume at copy-out, including after a suspension.
    let copy_out = process.actions.len();
    for i in scope.returns.take()? {
        process.actions[i] = Action::Jump(copy_out);
    }
    if shared {
        process.actions.push(Action::ReturnCall);
    }
    finish_call(
        plan,
        context,
        process,
        (&args.outputs, args.deferred),
        scope,
        (return_pc, stores, result),
    )
}

fn finish_call(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    (outputs, deferred): (&[Stmt], Vec<(usize, direct::DeferredOutput)>),
    mut scope: Scope,
    (return_pc, stores, result): (Option<usize>, Vec<Action>, Option<SourceExpr>),
) -> Option<Option<SourceExpr>> {
    if let Some(pc) = return_pc {
        process.actions[pc] = Action::Jump(process.actions.len());
    }
    process.actions.extend(stores);
    if return_pc.is_some() {
        process.actions.push(Action::LeaveCall);
    }
    let mut start = 0;
    for (before, step) in deferred {
        block(plan, context, &outputs[start..before], process, &mut scope)?;
        start = before;
        match step {
            direct::DeferredOutput::Element(element) => {
                let (mut actual, value) = *element;
                requests::capture_field_selection(plan, context, process, &mut actual)?;
                let store = Stmt::Eval(context.place_output(&actual, &value)?);
                block(plan, context, &[store], process, &mut scope)?;
            }
            direct::DeferredOutput::Member(mut update) => {
                // An index may update a sibling field. Run it once, after
                // the enclosing indices but before the read-modify-write.
                let [_, Stmt::Assign { lhs, .. }, _] = update.as_mut() else {
                    return None;
                };
                positions::write(plan, context, process, lhs)?;
                block(plan, context, update.as_ref(), process, &mut scope)?;
            }
        }
    }
    block(plan, context, &outputs[start..], process, &mut scope)?;
    context.active_tasks.pop();
    Some(result)
}

// Freeze the address, leaving the value live. The frame owns each
// activation's captured position or object through suspension.
fn capture_alias(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    formal: String,
    actual: SourceExpr,
    mut captured: Option<&mut Vec<(ReferenceSlot, Expr)>>,
) -> Option<ff::references::Alias> {
    use ff::references::{Alias, Target};
    use sv::ir::{Callee, ObjectOp};
    let formal_slot = plan.variables.get(context.lookup(&formal)?)?;
    let width = formal_slot.width;
    let declaration = formal_slot.id;
    let mut capture = |process: &mut Process,
                       plan: &mut Plan,
                       context: &mut Context<'_>,
                       value: Expr,
                       object: bool| {
        let (id, read) = control::slot(
            plan,
            &value,
            if object { "ref_object" } else { "ref_position" },
        )?;
        if let Some(slots) = &mut captured {
            let frame = process.frame.as_mut()?;
            let local = frame.locals.len();
            process.actions.push(Action::Local(local));
            frame
                .locals
                .push((id, plan.variables[id].path.first()?.clone()));
            slots.push((
                ReferenceSlot {
                    formal: declaration,
                    local,
                },
                read.clone(),
            ));
        } else {
            if let Some(frame) = &mut process.frame {
                frame.private.push(id);
            }
            context
                .locations
                .reference(declaration, plan.variables[id].id);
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
    let mut actual = ff::into_element_place(actual);
    let array = ff::references::take_array(&mut actual);
    let target = match actual {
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
                element: Box::new(ff::references::frozen_element(
                    name,
                    position,
                    context.variables.get(&declaration)?,
                )),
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
            use sv::ir::ContainerOp;
            match *op {
                ObjectOp::Load(field) => {
                    let [Some(receiver)] = args.as_slice() else {
                        return None;
                    };
                    let value = context.expr(receiver, Some(32))?;
                    let handle = capture(process, plan, context, value, true)?;
                    Target::property(
                        handle,
                        field,
                        context
                            .variables
                            .get(&declaration)
                            .and_then(floating::array_precision),
                        array,
                    )
                }
                ObjectOp::Container {
                    op: method @ (ContainerOp::Get | ContainerOp::RefValue),
                    layout,
                } => {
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
                            capture_alias(
                                plan,
                                context,
                                process,
                                formal.clone(),
                                receiver.clone(),
                                None,
                            )?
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
                            array_precision: None,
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
