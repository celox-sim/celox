//! Lower timed SV processes to interpreter actions.
//! Branches and delay continuations address actions within a single process.

pub(super) mod control;
mod detached;
mod file_io;
mod host;
mod mailbox;
mod positions;
mod requests;
mod scan;
mod synchronization;
mod tasks;

/// Re-evaluating a forwarding assignment during settle must not suspend
/// the process or repeat a subroutine's effects.
pub(super) fn forwards_armed_input(body: &[sv::ir::Stmt], armed: &HashSet<String>) -> bool {
    let [
        sv::ir::Stmt::Assign {
            lhs: sv::ir::LValue::Ident(output),
            rhs,
            nonblocking: false,
            ..
        },
    ] = body
    else {
        return false;
    };
    armed.contains(output) && !procedural::expr_calls(rhs, &mut |_| true)
}

/// Only the static part of a reference selects a body. The actual
/// handle or position belongs to this invocation and can change on
/// every trip around the call graph.
#[derive(PartialEq, Eq, Hash)]
enum ReferencePlace {
    Variable(usize),
    Property(sv::ir::ObjectField),
    Element { array: usize, signed: bool },
}

#[derive(PartialEq, Eq, Hash)]
pub(super) struct CallKey {
    declaration: procedural::SubroutineId,
    places: Vec<(usize, ReferencePlace)>,
}

#[derive(Clone, Copy)]
struct ReferenceSlot {
    formal: SourceVarId,
    local: usize,
}

pub(super) struct CallBody {
    entry: usize,
    references: Vec<ReferenceSlot>,
    omitted: Option<usize>,
}

use super::direct::{Context, Driver};
use super::*;
use celox_design::ProcessKind;
use celox_frontend_core::direct::Sample;
use celox_frontend_core::direct::{Action, Expr, Op, Plan, Process, Stmt as DirectStmt};
use control::Scope;
use sv::ir::{LoopKind, Stmt, SystemTaskArg};

pub(super) fn lower<'a>(
    module: &'a sv::ir::Module,
    plan: &mut Plan,
    context: &mut Context<'a>,
    mut wildcard_waits: HashMap<usize, Vec<usize>>,
    rtl: bool,
) -> Option<()> {
    if context.property_changes.is_empty()
        && (module.initial_processes().len() > 1 || !module.subroutines().is_empty())
    {
        let mut keys = std::collections::BTreeSet::new();
        ff::watched_properties(module, &mut keys);
        for key in keys {
            // All aliases of a property must wake the same waiting processes.
            let zero = Expr {
                width: 32,
                signed: false,
                op: Op::Const(0u8.into(), 0u8.into()),
            };
            let (slot, counter) = control::slot(plan, &zero, "property_changes")?;
            plan.call_writes.push(slot);
            context.property_changes.insert(key, counter);
        }
    }
    requests::classify(context);
    let mut deferred_calls = false;
    for sub in module.subroutines() {
        for stmt in &sub.body {
            stmt.walk(&mut |s| deferred_calls |= matches!(s,Stmt::SystemTask{assertion:Some(site),..} if site.deferral!=celox_design::AssertionDeferral::None));
        }
    }
    let has_detached = module.subroutines().iter().any(|sub| {
        !sub.is_task
            && sub.body.iter().any(|s| {
                matches!(
                    s,
                    Stmt::Fork {
                        join: celox_design::ForkJoin::None,
                        ..
                    }
                )
            })
    });
    let mut seeds = None;
    let mut program = None;
    for (index, source) in module.initial_processes().iter().enumerate() {
        if source.is_scheduled_edge()
            || rtl && (source.is_final() || source.repeats() || module.is_program())
        {
            return None;
        }
        if let Some(condition) = source.condition()
            && context.constant(condition)? == 0
        {
            continue;
        }
        let Some(timed) = initial_processes::timed_body(source, context.four_state) else {
            continue;
        };
        let mut body = timed.as_ref();
        if context.diagnostic.staged {
            context.locations = staging::Locations::of(body);
        }
        context.sampling.select(false, index);
        let mut prefix = &[][..];
        if source.repeats() {
            // The analyzer wraps an always procedure in a forever loop.
            let [
                once @ ..,
                Stmt::Loop {
                    kind: LoopKind::Forever,
                    init,
                    condition: None,
                    step,
                    body: repeated,
                },
            ] = body
            else {
                return None;
            };
            if !init.is_empty()
                || !step.is_empty()
                || !(suspends(context, repeated, 0)
                    || (source.runs_assertion_actions()
                        && repeated
                            .iter()
                            .any(|stmt| matches!(stmt, Stmt::AssertionRegion { reactive: false }))))
            {
                return None;
            }
            prefix = once;
            body = repeated;
        }
        let mut origin = process_origin(source);
        if initial_processes::initializes_storage(source) {
            origin.construct = Process::STORAGE_INITIALIZER.into();
        }
        origin.scope = Some(plan.name.clone());
        context.unrolled = 0;
        let mut features = tasks::Features::default();
        if (has_detached || deferred_calls) && !source.is_initializer() {
            // A call in a formal's default can start a child, too.
            let mut calls = Vec::new();
            for s in body {
                s.walk(&mut |s| procedural::stmt_calls(s, &mut calls));
            }
            features.framed = calls
                .iter()
                .any(|(callee, _)| matches!(callee, sv::ir::Callee::Subroutine(_)));
        }
        features.deferred = deferred_calls && features.framed;
        let mut budget = u16::MAX as usize;
        tasks::analyze(context, prefix, 0, &mut budget, &mut features)?;
        tasks::analyze(context, body, 0, &mut budget, &mut features)?;
        context.flush_site = features.deferred.then(|| {
            let index = context.sites.len();
            let mut site = procedural::deferred_flush_point();
            if features.framed {
                site.deferred = Some(celox_design::DeferredSite::ProcessFlushPoint);
            }
            context.sites.push(site);
            index
        });
        context.process_random = (!rtl).then_some(false);
        let mut make_frame = || celox_frontend_core::direct::Frame {
            signed_random: None,
            observe_writes: features.observe_writes,
            named: Vec::new(),
            gates: Vec::new(),
            requests: Vec::new(),
            locals: Vec::new(),
            private: Vec::new(),
            seed: seeds
                .get_or_insert_with(|| process_random_seeds(module))
                .get(&(1, index))
                .copied()
                .unwrap_or(UNSEEDED_PROCESS),
        };
        context.host_units.clear();
        let mut process = Process {
            sv_index: Some(index),
            assertion: source.runs_assertion_actions(),
            deadline: match source.deadline() {
                Some(name) => Some(context.lookup(name)?),
                None => None,
            },
            program: (module.is_program()
                && !source.is_initializer()
                && !source.is_final()
                && !source.repeats())
            .then(|| *program.get_or_insert(plan.processes.len())),
            frame: features.framed.then(&mut make_frame),
            origin,
            kind: source.kind(),
            actions: Vec::with_capacity(body.len()),
            repeats: source.repeats(),
            arms_before_initial: source.arms_before_initial(),
            waits: Vec::new(),
        };
        // A sequential UDP initializes its state and previous inputs
        // once, before entering the repeating evaluation and event wait.
        block(plan, context, prefix, &mut process, &mut Scope::default())?;
        let restart = process.actions.len();
        let mut trailing_wait = None;
        if source.repeats()
            && let Some(reads) = wildcard_waits.remove(&source.creation_order())
        {
            // A two-state wildcard runs once at time zero and waits at the
            // end of its body. A four-state wildcard waits on entry.
            let (wait, rest) = if context.four_state {
                body.split_first()?
            } else {
                body.split_last()?
            };
            if !matches!(
                wait,
                Stmt::WaitImplicit {
                    always_comb: false,
                    ..
                }
            ) {
                return None;
            }
            body = rest;
            context.locations.event(wait, 0, process.waits.len(), false);
            if context.four_state {
                control::implicit_wait(reads, &mut process, context.flush_site);
            } else {
                trailing_wait = Some(reads);
            }
        }
        let sampled_body;
        if context.sampling.has_history() {
            sampled_body = ff::monitors::with_timed_history(
                body,
                context.sampling.gates(),
                context.sampling.updates(&context.sampled)?,
            );
            body = &sampled_body;
            if context.diagnostic.staged {
                context.locations = staging::Locations::of(body);
            }
        }
        let mut scope = Scope::for_body(body);
        for (index, statement) in body.iter().enumerate() {
            block(
                plan,
                context,
                std::slice::from_ref(statement),
                &mut process,
                &mut scope,
            )
            .or_else(|| {
                context.diagnostic.failure =
                    Some(format!("statement {} in {}", index + 1, process.origin));
                None
            })?;
        }

        if let Some(reads) = trailing_wait {
            control::implicit_wait(reads, &mut process, context.flush_site);
        }
        rearm_inputs(plan, &mut process, restart)?;
        if restart > 0 && process.repeats {
            process.actions.push(Action::Jump(restart));
            process.repeats = false;
        }
        if context.process_random.take().unwrap_or(false) {
            process.frame.get_or_insert_with(&mut make_frame);
        }
        if std::mem::take(&mut context.signed_random) {
            let slot = direct::stateful::slot(plan, "random_seed", 32, false)?;
            process.frame.get_or_insert_with(make_frame).signed_random = Some(slot);
        }
        if let Some(frame) = &mut process.frame {
            let mut seen = HashSet::default();
            frame.private.retain(|id| seen.insert(*id));
            for (_, name) in &mut frame.locals {
                // Bound traversal temporaries already carry unique names.
                if let Some(local) = module.locals().iter().find(|local| local.name == *name) {
                    name.clone_from(&local.source_name);
                }
            }
        }
        if process.repeats
            && !process.actions.iter().any(|a| {
                matches!(
                    a,
                    Action::Delay(1..)
                        | Action::Pause(..)
                        | Action::Wait(_)
                        | Action::LevelWait(_)
                        | Action::Pending(_)
                        | Action::Host(_)
                        | Action::Finish
                )
            })
        {
            return None;
        }
        // Install literal initial assignments after declaration values.
        // Other initial blocks stay in the time-zero active queue, where
        // they can read live signals and trigger waiting processes.
        if !rtl
            // Runtime declaration assignments precede the ordinary active
            // queue. A literal overwrite must still wake wildcard waiters.
            && !module.initial_processes().iter().any(|p|p.is_initializer())
            && process.kind == ProcessKind::Regular
            && process.program.is_none()
            && !process.repeats
            && process
                .actions
                .iter()
                .all(|a| matches!(a, Action::Assign(..)))
            && body.iter().all(|s| {
                matches!(
                    s,
                    Stmt::Assign {
                        lhs: sv::ir::LValue::Ident(_),
                        rhs: sv::ir::Expr::Literal(_),
                        nonblocking: false,
                    }
                )
            })
        {
            process.kind = ProcessKind::Initializer;
        }
        if context.diagnostic.staged {
            let points = std::mem::take(&mut context.locations).direct(&process);
            context.points.insert(index, points);
        }
        plan.processes.push(process);
    }
    Some(())
}

/// An isolated, shared loop index must not retrigger both writers forever.
/// While its rearm is deferred, other active processes and continuous
/// assignments may still change *inputs* of this block. Resample those
/// before waiting so that an update during that settle is not swallowed.
fn rearm_inputs(plan: &mut Plan, process: &mut Process, restart: usize) -> Option<()> {
    let (site, body, trailing) = match process.actions[restart..] {
        [Action::Wait(site), .., Action::DeferActive] => (site, restart + 1, false),
        [.., Action::DeferActive, Action::Wait(site)] => (site, restart, true),
        _ => return Some(()),
    };
    let mut written = HashSet::default();
    for action in &process.actions[body..] {
        match action {
            Action::Assign(i, _) | Action::Sample(i, _) | Action::Probe(i, _) => {
                written.insert(*i);
            }
            Action::Execute(s) | Action::ForceStore(s) => s.visit(&mut |_| {}, &mut |i| {
                written.insert(i);
            }),
            _ => {}
        }
    }
    if trailing {
        process.actions.pop();
    }
    process.actions.pop();
    let mut retry = Vec::new();
    for &(i, _) in &process.waits[site] {
        if written.contains(&i) {
            continue;
        }
        let input = Expr {
            width: plan.variables[i].width,
            signed: plan.variables[i].signed,
            op: Op::Read(i),
        };
        let (id, saved) = control::slot(plan, &input, "rearm")?;
        process.actions.push(Action::Assign(id, input.clone()));
        let unchanged = Expr {
            width: 1,
            signed: false,
            op: Op::Binary(BinaryOp::EqCase, Box::new(saved), Box::new(input)),
        };
        retry.push(Action::IfFalse(unchanged, body));
    }
    process.actions.push(Action::DeferActive);
    process.actions.extend(retry);
    if trailing {
        process.actions.push(Action::Wait(site));
    }
    Some(())
}

// An always procedure must yield before its next iteration. A joined
// child or an inlined task may contain the only timing control.
fn suspends(context: &Context<'_>, body: &[Stmt], depth: usize) -> bool {
    depth < procedural::MAX_CALL_DEPTH
        && body.iter().any(|stmt| match stmt {
            Stmt::Delay { .. }
            | Stmt::Wait(_)
            | Stmt::WaitEvent(_)
            | Stmt::WaitImplicit { .. }
            | Stmt::Eval(sv::ir::Expr::Call {
                callee:
                    sv::ir::Callee::System(sv::ir::SystemFunction::Process(
                        celox_design::ProcessOp::WaitEvent,
                    )),
                ..
            }) => true,
            Stmt::Loop {
                kind: LoopKind::EventBlock,
                body,
                ..
            } => suspends(context, body, depth + 1),
            Stmt::Call { name, .. } => context
                .task(name)
                .is_some_and(|task| suspends(context, &task.body, depth + 1)),
            Stmt::Fork {
                join: celox_design::ForkJoin::All,
                branches,
                ..
            } => branches
                .iter()
                .any(|branch| suspends(context, branch, depth + 1)),
            _ => false,
        })
}

fn block(
    plan: &mut Plan,
    context: &mut Context<'_>,
    body: &[Stmt],
    process: &mut Process,
    scope: &mut Scope,
) -> Option<()> {
    let enclosing = context.locations.statement();
    for statement in body {
        context.locations.select(statement);
        scope.check_disabled(&mut process.actions);
        let mut staged;
        let statement = if positions::assignment(context, statement) {
            staged = statement.clone();
            positions::prepare(plan, context, process, &mut staged)?;
            &staged
        } else {
            statement
        };
        match statement {
            Stmt::Assign {
                nonblocking: true, ..
            }
            | Stmt::AssignConcat {
                nonblocking: true, ..
            } => {
                control::issue(context, statement, Sample::Fixed(0), None, process)?;
            }
            Stmt::DelayedNonblocking {
                control,
                assignment,
                drive,
            } => {
                let Stmt::Delay {
                    amount,
                    ticks_per_unit,
                    ticks_per_precision,
                    precision_steps_per_tick,
                } = control.as_ref()
                else {
                    return None;
                };
                let ticks = control::ticks(
                    context,
                    amount,
                    *ticks_per_unit,
                    *ticks_per_precision,
                    *precision_steps_per_tick,
                )?;
                control::issue(context, assignment, ticks, *drive, process)?;
            }
            Stmt::Block { id, body } => {
                scope.enter(plan, context, process, *id, body)?;
                block(plan, context, body, process, scope)?;
                scope.leave(&mut process.actions);
            }
            Stmt::DeferActive => process.actions.push(Action::DeferActive),
            Stmt::AssertionRegion { reactive } => process.actions.push(Action::AssertionRegion {
                reactive: *reactive,
            }),
            Stmt::Postponed(body) => {
                let mut args = Vec::new();
                let call;
                let body = if context.active_tasks.is_empty() {
                    body.as_slice()
                } else {
                    // As in Ff::postpone_sample, keep the detached sampler's
                    // receiver when several activations share this site.
                    let [
                        Stmt::Call {
                            name, args: inputs, ..
                        },
                    ] = body.as_slice()
                    else {
                        return None;
                    };
                    let [Some(receiver)] = inputs.as_slice() else {
                        return None;
                    };
                    let value = context.expr(receiver, None)?;
                    let (captured, read) = host::cell(
                        plan,
                        process,
                        "file_arg",
                        &value,
                        celox_design::ValueKind::Bits,
                    )?;
                    process.actions.push(Action::Assign(captured.id, value));
                    args.push(captured);
                    call = Stmt::Call {
                        name: name.clone(),
                        args: vec![Some(context.temporary(plan, read, None)?)],
                        arg_order: vec![0],
                    };
                    std::slice::from_ref(&call)
                };
                let resume = process.continuations().count();
                let pc = process.actions.len();
                process.actions.push(Action::Postponed(0));
                let was_postponed = std::mem::replace(&mut context.in_postponed, true);
                let lowered = block(plan, context, body, process, scope);
                context.in_postponed = was_postponed;
                lowered?;
                // A postponed continuation runs synchronously at slot end without
                // yielding, suspending, or invoking non-output host requests.
                if process.continuations().count() != resume + 1
                    || process.actions[pc + 1..].iter().any(|action| {
                        matches!(
                            action,
                            Action::Finish
                                | Action::Stop
                                | Action::Exit
                                | Action::EndChild
                                | Action::ReturnCall
                                | Action::LeaveCall
                        )
                    })
                {
                    return None;
                }
                process.actions.push(Action::EndPostponed);
                process.actions[pc] = Action::Postponed(process.actions.len());
                host::call(
                    process,
                    celox_design::HostRequestKind::FileIo,
                    16,
                    args,
                    Vec::new(),
                    vec![resume.to_string(), "coalesce".to_string()],
                )?;
            }
            Stmt::Return(value) => {
                if let Some(rhs) = value {
                    let name = scope.result.as_ref()?.clone();
                    let store = Stmt::Assign {
                        lhs: sv::ir::LValue::Ident(name),
                        rhs: rhs.clone(),
                        nonblocking: false,
                    };
                    block(plan, context, &[store], process, scope)?;
                }
                scope.returns.as_mut()?.push(process.actions.len());
                process.actions.push(Action::Jump(0));
            }
            Stmt::DisableBlock(id) => scope.disable(*id, &mut process.actions)?,
            Stmt::Call {
                name,
                args,
                arg_order,
            } if context
                .module
                .dpi_imports()
                .iter()
                .any(|i| i.name() == name)
                || context.function_decl(name).is_some_and(|sub| {
                    // With no formal, result or local slot there is no separate
                    // invocation frame to address. Execute the body in place.
                    !sub.params.is_empty()
                        || sub.return_var.is_some()
                        || !sub.automatic_locals.is_empty()
                }) && !context.host_function(name)
                    && !args
                        .iter()
                        .flatten()
                        .any(|arg| requests::host_expression(context, arg)) =>
            {
                process
                    .actions
                    .push(Action::Eval(context.invoke(name, args, arg_order)?));
                // A postponed sampling call only updates coverage. It has
                // no active-region property writes to publish.
                if !context.in_postponed
                    && process.kind == ProcessKind::Regular
                    && !context.property_changes.is_empty()
                {
                    process.actions.push(Action::Yield);
                }
            }
            Stmt::Call {
                name,
                args,
                arg_order,
            } => {
                tasks::call(plan, context, process, name, args, arg_order)?;
            }
            Stmt::Eval(sv::ir::Expr::Literal(_)) => {}
            Stmt::Eval(expr) => {
                let mut expr = std::borrow::Cow::Borrowed(expr);
                if requests::host_expression(context, &expr) {
                    requests::stage_in_scope(plan, context, process, expr.to_mut(), Some(scope))?;
                    if matches!(&*expr, sv::ir::Expr::Ident(_)) {
                        // The outer request ran during staging. Its result is unused.
                        continue;
                    }
                }
                if let sv::ir::Expr::Call {
                    callee: sv::ir::Callee::Object(op),
                    args,
                    ..
                } = &*expr
                {
                    process
                        .actions
                        .push(Action::Eval(context.object(op, args)?));
                    if process.kind == ProcessKind::Regular
                        && (!context.property_changes.is_empty()
                            || context.observes_write(statement)
                            || process.frame.as_ref().is_some_and(|f| f.observe_writes))
                    {
                        // A subsequent assignment can change the gate before
                        // a probe reads it. Publish each observed property
                        // store at the same boundary as a signal assignment.
                        process.actions.push(if context.observes_store(op) {
                            Action::PublishOutput
                        } else {
                            Action::Yield
                        });
                    }
                } else {
                    process
                        .actions
                        .push(Action::Eval(context.expr(&expr, None)?));
                }
            }
            Stmt::Fork {
                join,
                unseeded,
                branches,
            } => {
                let count = u16::try_from(branches.len()).ok()?;
                process.actions.push(Action::Fork {
                    count,
                    join: *join,
                    unseeded: *unseeded,
                });
                let entries = process.actions.len();
                if *join != celox_design::ForkJoin::None {
                    context.locations.join(statement, entries + branches.len());
                }
                process
                    .actions
                    .resize_with(entries + branches.len() + 1, || Action::Jump(0));
                for (i, branch) in branches.iter().enumerate() {
                    process.actions[entries + i] = Action::Jump(process.actions.len());
                    block(plan, context, branch, process, &mut Scope::default())?;
                    process.actions.push(Action::EndChild);
                }
                process.actions[entries + branches.len()] = Action::Jump(process.actions.len());
            }
            Stmt::WaitFork => {
                process.actions.push(Action::WaitFork);
                context.locations.join(statement, process.actions.len());
            }
            Stmt::DisableFork => process.actions.push(Action::DisableFork),
            Stmt::ForceStore { lhs, rhs } => {
                // The explicit store has no procedural driver. In particular
                // a force can store through the alias of an input port.
                let index = context.lookup(lhs.name())?;
                let width = context.target_width(lhs)?;
                let value = context.expr(rhs, Some(width))?;
                process.actions.push(Action::ForceStore(context.write_at(
                    index,
                    lhs,
                    value,
                    None,
                    |_| Some(()),
                )?));
                process.actions.push(Action::Yield);
            }
            Stmt::Assign { .. } | Stmt::AssignConcat { .. } | Stmt::Local { .. } => {
                if let Stmt::Local { name, .. } = statement {
                    tasks::open_local(context, process, name)?;
                }
                if let Stmt::Assign {
                    lhs: sv::ir::LValue::Ident(name),
                    rhs,
                    ..
                }
                | Stmt::Local {
                    name,
                    init: Some(rhs),
                } = statement
                    && matches!(rhs, sv::ir::Expr::Call {callee:sv::ir::Callee::Object(op),..} if matches!(**op,sv::ir::ObjectOp::NewEvent))
                {
                    process
                        .actions
                        .push(Action::NewEvent(context.lookup(name)?));
                    continue;
                }
                let assignment = if let Stmt::AssignConcat { parts, rhs, .. } = statement
                    && parts.len() > 1
                    && !matches!(rhs, sv::ir::Expr::Ident(_) | sv::ir::Expr::Literal(_))
                {
                    // Splitting a structure or concatenation into several
                    // destinations must only evaluate the RHS once.
                    context.captured_concat(parts, rhs, Driver::Comb, |value| {
                        let (slot, read) = control::slot(plan, &value, "concat")?;
                        if let Some(frame) = &mut process.frame {
                            frame.private.push(slot);
                        }
                        process.actions.push(Action::Assign(slot, value));
                        Some(read)
                    })?
                } else if let Stmt::Assign { rhs, .. }
                | Stmt::Local {
                    init: Some(rhs), ..
                } = statement
                    && requests::host_expression(context, rhs)
                {
                    let mut staged = statement.clone();
                    let (Stmt::Assign { rhs, .. }
                    | Stmt::Local {
                        init: Some(rhs), ..
                    }) = &mut staged
                    else {
                        unreachable!()
                    };
                    requests::stage(plan, context, process, rhs)?;
                    context.statement(&staged, Driver::Comb)?
                } else if context.process_random.is_none()
                    && let Stmt::Assign {
                        lhs: sv::ir::LValue::Ident(_),
                        rhs,
                        ..
                    } = statement
                    && procedural::expr_calls(rhs, &mut |callee| {
                        matches!(callee, sv::ir::Callee::Subroutine(_))
                    })
                {
                    // RTL startup only accepts blocks whose inputs are
                    // already defined. Calls can update the block's own
                    // destinations, including short-circuited operands.
                    let mut initialized = Vec::new();
                    for action in &process.actions {
                        let Action::Assign(id, _) = action else {
                            break;
                        };
                        initialized.push(*id);
                    }
                    context.owned_assignment(statement, Driver::Comb, &mut initialized)?
                } else {
                    context.statement(statement, Driver::Comb)?
                };
                let action = match assignment {
                    // $asserton and $assertoff update shared simulator state
                    // immediately, even when invoked by different always_ff blocks.
                    DirectStmt::Assign(i, value) if Some(i) == context.assertion_control => {
                        Action::Execute(DirectStmt::Active(Box::new(DirectStmt::Assign(i, value))))
                    }
                    DirectStmt::Assign(i, mut value) => {
                        if context.pending_forks != 0 {
                            detached::expand(plan, context, process, &mut value)?;
                        }
                        Action::Assign(i, value)
                    }
                    other => Action::Execute(other),
                };
                process.actions.push(action);
                if process.kind == ProcessKind::Regular && !matches!(statement, Stmt::Local { .. })
                {
                    if context.observes_write(statement) {
                        process.actions.push(Action::PublishOutput);
                    } else if process.frame.as_ref().is_some_and(|f| f.observe_writes) {
                        process.actions.push(Action::Yield);
                    }
                }
            }
            Stmt::Delay {
                amount,
                ticks_per_unit,
                ticks_per_precision,
                precision_steps_per_tick,
            } => {
                process.actions.push(control::delay(
                    context,
                    amount,
                    *ticks_per_unit,
                    *ticks_per_precision,
                    *precision_steps_per_tick,
                )?);
                context.locations.timer(statement, process.actions.len());
            }
            Stmt::WaitEvent(items) => {
                context
                    .locations
                    .event(statement, 0, process.waits.len(), false);
                control::event_wait(plan, context, items, process)?;
            }
            Stmt::WaitImplicit { reads, always_comb } => {
                context
                    .locations
                    .event(statement, 0, process.waits.len(), false);
                let events = context.implicit_sensitivity(reads, *always_comb)?;
                let terms = events
                    .terms
                    .into_iter()
                    .map(|(id, kind)| (id.0 as usize, kind))
                    .collect();
                control::event_wait_with_terms(plan, context, &events.selected, process, terms)?;
            }
            // A level wait on e.triggered observes the variable as well
            // as the event. Re-evaluate if e is rebound while suspended.
            Stmt::Wait(condition) if requests::host_expression(context, condition) => {
                context
                    .locations
                    .event(statement, 0, process.waits.len(), true);
                control::wait_request(plan, context, process, scope, condition)?;
            }
            Stmt::Wait(condition) => {
                context
                    .locations
                    .event(statement, 0, process.waits.len(), true);
                control::level_wait(
                    context.wait_condition(condition)?,
                    process,
                    scope,
                    context.flush_site,
                );
            }
            Stmt::Loop {
                kind,
                init,
                condition,
                step,
                body,
            } => {
                control::lower_loop(
                    plan,
                    context,
                    process,
                    scope,
                    kind,
                    init,
                    condition.as_ref(),
                    step,
                    body,
                )?;
            }
            Stmt::Break | Stmt::Continue => {
                scope
                    .loops
                    .last_mut()?
                    .jump(&mut process.actions, matches!(statement, Stmt::Break));
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                let mut condition = std::borrow::Cow::Borrowed(condition);
                if requests::host_expression(context, &condition) {
                    requests::stage(plan, context, process, condition.to_mut())?;
                }
                let condition = context.condition(&condition)?;
                // Do not attach a file or other host resource to the image
                // when a constant branch cannot issue the request. In an
                // if-statement only a known set bit is true.
                let test_op = match &condition.op {
                    Op::Unary(UnaryOp::ToTwoState, expr) => &expr.op,
                    op => op,
                };
                if let Op::Const(value, mask) = test_op {
                    let selected = if value & (value ^ mask) != BigUint::default() {
                        then_body
                    } else {
                        else_body
                    };
                    block(plan, context, selected, process, scope)?;
                    continue;
                }
                let test = process.actions.len();
                process.actions.push(Action::Jump(0));
                block(plan, context, then_body, process, scope)?;
                let end_then = process.actions.len();
                if !else_body.is_empty() {
                    process.actions.push(Action::Jump(0));
                }
                process.actions[test] = Action::IfFalse(condition, process.actions.len());
                if !else_body.is_empty() {
                    block(plan, context, else_body, process, scope)?;
                    process.actions[end_then] = Action::Jump(process.actions.len());
                }
            }
            Stmt::Case {
                kind,
                selector,
                items,
                default,
            } => {
                if let Some(body) =
                    procedural::literal_case(*kind, selector, items, default.as_deref())
                {
                    block(plan, context, body, process, scope)?;
                    continue;
                }
                if requests::host_expression(context,selector) || items.iter().flat_map(|item|&item.labels).any(|l|matches!(l,sv::ir::CaseLabel::Value(e) if requests::host_expression(context,e))) {
                    let (width,signed)=context.case_shape(selector,items)?;
                    let mut selector=selector.clone();
                    requests::stage(plan,context,process,&mut selector)?;
                    let mut value=context.expr(&sv::ir::Expr::Resize{width,signed,expr:Box::new(selector)},None)?;
                    requests::capture(plan,context,process,&mut value)?;
                    let saved=context.temporary(plan,value,None)?;
                    let mut exits=Vec::new();
                    // Enter a label's requests only after all preceding labels
                    // missed. The selector survives all intervening suspensions.
                    for item in items {
                        let mut matched=Vec::new();
                        for label in &item.labels{
                            let sv::ir::CaseLabel::Value(mut label)=label.clone() else{return None};
                            requests::stage(plan,context,process,&mut label)?;
                            let test=sv::ir::CaseItem{labels:vec![sv::ir::CaseLabel::Value(label)],body:Vec::new()};
                            let cond=context.case_conditions(*kind,&saved,&[test],false,Some)?.pop()?;
                            process.actions.push(Action::IfFalse(cond,process.actions.len()+2));
                            matched.push(process.actions.len());
                            process.actions.push(Action::Jump(0));
                        }
                        let skip=process.actions.len();
                        process.actions.push(Action::Jump(0));
                        for i in matched {process.actions[i]=Action::Jump(process.actions.len());}
                        block(plan,context,&item.body,process,scope)?;
                        exits.push(process.actions.len());
                        process.actions.push(Action::Jump(0));
                        process.actions[skip]=Action::Jump(process.actions.len());
                    }
                    if let Some(otherwise)=default {block(plan,context,otherwise,process,scope)?;}
                    for i in exits{process.actions[i]=Action::Jump(process.actions.len());}
                    continue;
                }
                let mut exits = Vec::with_capacity(items.len());
                // A label may change a variable used by the selector. Capture
                // the selector before the first label, including its side effects.
                let string = context.is_string(selector);
                let exact = context.four_state
                    && default.is_none()
                    && *kind == sv::ir::CaseKind::Exact
                    && context.precision(selector).is_none();
                let start = process.actions.len();
                let conditions =
                    context.case_conditions(*kind, selector, items, exact, |value| {
                        let (slot, read) = control::slot(plan, &value, "selector")?;
                        if string {
                            plan.variables[slot].metadata.value_kind =
                                celox_design::ValueKind::StrRef;
                            plan.variables[slot].metadata.is_4state = false;
                        }
                        process.actions.push(Action::Assign(slot, value));
                        Some(read)
                    })?;
                let guaranteed = if exact
                    && let Some(Action::Assign(_, selector)) = process.actions.get(start)
                {
                    if !string && procedural::covers_four_state_domain(items, selector.width) {
                        items.len().checked_sub(1)
                    } else {
                        context.guaranteed_match(&conditions, Some(selector), None)
                    }
                } else {
                    None
                };
                for (index, (item, condition)) in items.iter().zip(conditions).enumerate() {
                    let test = process.actions.len();
                    process.actions.push(Action::Jump(0));
                    block(plan, context, &item.body, process, scope)?;
                    exits.push(process.actions.len());
                    process.actions.push(Action::Jump(0));
                    // An exhaustive last comparison cannot miss. Keep all
                    // earlier tests in source order and the same action slots.
                    process.actions[test] = if guaranteed == Some(index) {
                        Action::Jump(test + 1)
                    } else {
                        Action::IfFalse(condition, process.actions.len())
                    };
                }
                if let Some(otherwise) = default {
                    block(plan, context, otherwise, process, scope)?;
                }
                for i in exits {
                    process.actions[i] = Action::Jump(process.actions.len());
                }
            }
            Stmt::SystemTask {
                task: sv::ir::SystemTask::Timeformat,
                args,
                ..
            } => {
                let args = requests::arguments(plan, context, process, args)?;
                let (id, value) = context.time_format(&args)?;
                process.actions.push(Action::Assign(id, value));
            }
            Stmt::SystemTask {
                task:
                    task @ (sv::ir::SystemTask::Sreadmem(format) | sv::ir::SystemTask::Readmem(format)),
                args,
                site,
                ..
            } => {
                let store = context.memory_load(
                    *format,
                    matches!(task, sv::ir::SystemTask::Sreadmem(_)),
                    args,
                    site.as_ref(),
                )?;
                process.actions.push(match store {
                    DirectStmt::Assign(dest, value) => Action::Assign(dest, value),
                    stmt => Action::Execute(stmt),
                });
            }
            Stmt::SystemTask {
                task: sv::ir::SystemTask::Queue(op),
                args,
                ..
            } => {
                let args = args
                    .iter()
                    .map(|arg| match arg {
                        SystemTaskArg::Expr(expr) => Some(Some(expr.clone())),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()?;
                synchronization::queue(plan, context, process, *op, &args)?;
            }
            Stmt::SystemTask {
                task,
                args,
                home,
                assertion: None,
                site,
            } if file_io::task(*task) => {
                let args = requests::arguments(plan, context, process, args)?;
                // Argument requests have their own scopes. A postponed task
                // can emit both a registration and a later display request.
                let first = process.frame.as_ref()?.requests.len();
                file_io::execute(
                    plan,
                    context,
                    process,
                    *task,
                    &args,
                    site.as_ref(),
                    home.as_ref(),
                )?;
                if let Some(home) = home {
                    for request in &mut process.frame.as_mut()?.requests[first..] {
                        request.home = Some(home.clone());
                    }
                }
            }
            Stmt::SystemTask {
                task: sv::ir::SystemTask::Stop,
                ..
            } => process.actions.push(Action::Stop),
            Stmt::SystemTask {
                task: sv::ir::SystemTask::Exit,
                site,
                ..
            } => {
                if process.program.is_some() {
                    process.actions.push(Action::Exit);
                } else {
                    context
                        .diagnostic
                        .warnings
                        .push((crate::FrontendWarningKind::ExitOutsideProgram, site.clone()));
                }
            }
            Stmt::SystemTask {
                task,
                args,
                site,
                assertion,
                home,
            } => {
                let args = requests::arguments(plan, context, process, args)?;
                let action = event(context, *task, &args, site.as_ref(), home.as_ref())?;
                if let Some(assertion) = assertion {
                    let Action::Emit(site, _) = &action else {
                        return None;
                    };
                    let report = &mut context.sites[*site];
                    report.assertion = Some(assertion.clone());
                    if assertion.deferral != celox_design::AssertionDeferral::None {
                        let region = assertion.deferral;
                        report.deferred = Some(if process.frame.is_some() {
                            celox_design::DeferredSite::ProcessAction { region }
                        } else {
                            celox_design::DeferredSite::Action {
                                queue: u32::try_from(context.flush_site?).ok()?,
                                region,
                            }
                        });
                    }
                }
                process.actions.push(action);
            }
            _ => return None,
        }
    }
    context.locations.restore(enclosing);
    Some(())
}

pub(super) fn access_check(context: &mut Context<'_>, check: sv::ir::AccessCheck) -> usize {
    fatal_site(context, check.message().to_string())
}

pub(super) fn fatal_site(context: &mut Context<'_>, message: String) -> usize {
    let index = context.sites.len();
    context.sites.push(RuntimeEventSite {
        kind: RuntimeEventKind::Report(celox_design::Severity::Fatal),
        template: Some(message),
        sizing: DisplaySizing::Ieee,
        scope: Some(context.module.name().to_string()),
        location: None,
        assertion: None,
        deferred: None,
        timestamp_arg: false,
        time_format_arg: false,
        arg_float_precision: Vec::new(),
        arg_is_handle: Vec::new(),
        arg_widths: Vec::new(),
        arg_signed: Vec::new(),
        arg_is_string: Vec::new(),
        home: None,
    });
    index
}

pub(super) fn event(
    context: &mut Context<'_>,
    task: sv::ir::SystemTask,
    args: &[SystemTaskArg<sv::ir::Expr>],
    site: Option<&sv::ir::SourceSpan>,
    home: Option<&celox_design::SiteHome>,
) -> Option<Action> {
    use procedural::SystemTaskKind;
    let kind = procedural::system_task_kind(task)?;
    let timestamp_arg = match kind {
        SystemTaskKind::Print(..)
        | SystemTaskKind::Assertion(_)
        | SystemTaskKind::Control(RuntimeEventKind::Finish) => false,
        SystemTaskKind::Message(_) | SystemTaskKind::Fatal => true,
        _ => return None,
    };
    let (template, mut values) =
        procedural::task_template(&kind, args, |arg| context.default_format(arg)).ok()?;
    context.time_arguments(template.as_deref(), &mut values)?;
    let time_format_arg = context.lookup(ff::TIME_FORMAT).is_some()
        && template.as_deref().is_some_and(ff::converts_time);
    if time_format_arg {
        values.push(SystemTaskArg::Expr(sv::ir::Expr::Ident(
            ff::TIME_FORMAT.to_owned(),
        )));
    }
    let mut operands = Vec::with_capacity(values.len());
    let mut arg_is_string = Vec::with_capacity(values.len());
    let mut arg_is_handle = Vec::with_capacity(values.len());
    let mut arg_float_precision = Vec::with_capacity(values.len());
    for arg in values {
        arg_float_precision.push(match &arg {
            SystemTaskArg::Expr(value) => context.precision(value),
            _ => None,
        });
        arg_is_string.push(matches!(arg, SystemTaskArg::Str(_)));
        arg_is_handle.push(matches!(&arg, SystemTaskArg::Expr(value) if context.is_string(value)));
        operands.push(match arg {
            SystemTaskArg::Expr(value) => context.expr(&value, None)?,
            SystemTaskArg::Str(text) => {
                let bytes = procedural::unescape(&text).ok()?;
                Expr {
                    width: (bytes.len() * 8).max(8),
                    signed: false,
                    op: Op::Const(BigUint::from_bytes_be(&bytes), BigUint::default()),
                }
            }
            SystemTaskArg::Empty => return None,
        });
    }
    let mut arg_widths: Vec<_> = operands.iter().map(|e| e.width).collect();
    let mut arg_signed: Vec<_> = operands.iter().map(|e| e.signed).collect();
    // The executor supplies the report time after the explicit operands.
    if timestamp_arg {
        arg_widths.push(TIME_SLOT_WIDTH);
        arg_float_precision.push(None);
        arg_signed.push(false);
        arg_is_string.push(false);
        arg_is_handle.push(false);
    }
    let index = context.sites.len();
    if let Some(home) = home {
        context.report_homes.push((index, home.clone()));
    }
    context.sites.push(RuntimeEventSite {
        kind: kind.event_kind(),
        template,
        sizing: DisplaySizing::Ieee,
        scope: Some(context.module.name().to_string()),
        location: procedural::report_location(site),
        assertion: None,
        deferred: None,
        timestamp_arg,
        time_format_arg,
        arg_float_precision,
        arg_is_handle,
        arg_widths,
        arg_signed,
        arg_is_string,
        home: None,
    });
    Some(Action::Emit(index, operands))
}

#[cfg(test)]
mod tests {
    use super::*;
    use celox_frontend_core::direct::Interpretation;

    fn plan(source: &str) -> Option<Plan> {
        let ir = sv::analyze_source(source, Path::new("process.sv")).unwrap();
        direct::lower(&ir.modules()[0], true, Interpretation::Timed)?.schedule()
    }

    #[test]
    fn sdf_paths_publish_instance_storage_without_issuing_requests() {
        use celox_design::HostRequestKind;
        let plan = plan(
            r#"module tb(input wire a, output wire q);
                assign q = a;
                specify (a => q) = 1; endspecify
                initial begin
                    $sdf_annotate("first.sdf");
                    #5 $sdf_annotate("second.sdf");
                end
            endmodule"#,
        )
        .unwrap();
        let mut calls = Vec::new();
        let mut paths = 0;
        for process in &plan.processes {
            let Some(frame) = &process.frame else {
                continue;
            };
            for site in &frame.requests {
                if site.kind == HostRequestKind::Sdf && site.operation == 1 {
                    paths += 1;
                    assert!(site.args.is_empty());
                    let [table] = site.results.as_slice() else {
                        panic!("expected a path delay table");
                    };
                    assert!(!frame.private.contains(&table.id));
                    assert_eq!(table.width, plan.variables[table.id].width);
                }
            }
            for action in &process.actions {
                if let Action::Host(word) = action
                    && let Some((HostRequestKind::Sdf, index)) = HostRequestKind::decode(*word)
                {
                    let site = celox_design::host_request_site(
                        &frame.requests,
                        HostRequestKind::Sdf,
                        index,
                    )
                    .unwrap();
                    assert_eq!(site.operation, 0);
                    calls.push(index);
                }
            }
        }
        assert_eq!(paths, 1);
        assert_eq!(calls, [0, 1]);
    }

    #[test]
    fn fixed_memory_dumps_borrow_the_array_at_the_request_site() {
        let plan = plan(
            r#"module tb;
            logic [4:0] words [1023:0];
            int index;
            initial begin
                #1 index=10;
                words[index]=5'bx1z01;
                $writememh("hex",words,index,9);
                #1 $writememb("bin",words,7,index);
            end
        endmodule"#,
        )
        .unwrap();
        let memory = signal(&plan, "words");
        let frame = plan.processes[0].frame.as_ref().unwrap();
        let mut calls = Vec::new();
        for site in &frame.requests {
            if site.kind == celox_design::HostRequestKind::FileIo {
                calls.push(site.operation);
                assert_eq!(site.args[1].id, memory);
                assert_eq!(site.args[1].width, 5 * 1024);
                for index in [0, 2, 3] {
                    assert!(frame.private.contains(&site.args[index].id));
                }
            }
        }
        assert_eq!(calls, [4, 5]);
        assert!(
            frame
                .private
                .iter()
                .all(|&slot| plan.variables[slot].metadata.width < 5 * 1024)
        );
    }

    #[test]
    fn delay_continuations_and_report_arguments() {
        let plan = plan(
            r#"`timescale 1ns/1ps
            module tb;
              logic [7:0] q;
              initial begin
                if (q) #2 q = 3;
                else $fatal(1, "bad %h", q);
                $display("q=%d", q);
                $finish;
              end
            endmodule"#,
        )
        .unwrap();
        let process = &plan.processes[0];
        assert!(
            matches!(
                process.actions.as_slice(),
                [
                    Action::IfFalse(_, 4),
                    Action::Delay(2000),
                    Action::Assign(_, Expr { width: 8, .. }),
                    Action::Jump(5),
                    Action::Emit(0, _),
                    Action::Emit(1, _),
                    Action::Emit(2, _),
                ]
            ),
            "{process:?}"
        );
        let fatal = &plan.sites[0];
        assert_eq!(fatal.scope.as_deref(), Some("tb"));
        assert_eq!(fatal.template.as_deref(), Some("bad %h"));
        assert_eq!(fatal.arg_widths, [8, TIME_SLOT_WIDTH]);
        assert!(fatal.timestamp_arg);
        assert_eq!(plan.sites[1].arg_widths, [8]);
        assert_eq!(plan.sites[2].kind, RuntimeEventKind::Finish);
    }

    #[test]
    fn four_state_wildcards_wait_for_the_first_change() {
        let source = "module Top(input logic a, output logic y);
                          always @* y = ~a;
                      endmodule";
        let plan = plan(source).unwrap();
        assert!(plan.comb.is_empty());
        let p = &plan.processes[0];
        assert!(p.repeats);
        assert_eq!(p.waits, [vec![(0, celox_design::CounterKind::Changes)]]);
        assert!(matches!(
            &p.actions[..],
            [Action::Wait(0), Action::Assign(1, _)]
        ));

        let ir = sv::analyze_source(source, Path::new("star.sv")).unwrap();
        let two_state = direct::lower(&ir.modules()[0], false, Interpretation::Timed).unwrap();
        assert_eq!(two_state.comb.len(), 1);
        assert!(two_state.processes.is_empty());
    }

    #[test]
    fn guarded_two_state_wildcards_run_after_initial_blocks_then_wait() {
        let source = "module Top(input logic en, input logic [1:0] d, output logic y);
                          always @* if (en) y = d[0];
                      endmodule";
        let ir = sv::analyze_source(source, Path::new("guard.sv")).unwrap();
        let plan = direct::lower(&ir.modules()[0], false, Interpretation::Timed).unwrap();
        let p = &plan.processes[0];
        assert_eq!(
            p.waits,
            [vec![
                (0, celox_design::CounterKind::Changes),
                (1, celox_design::CounterKind::Changes)
            ]]
        );
        assert!(matches!(
            &p.actions[..],
            [Action::Delay(0), .., Action::Wait(0), Action::Jump(1)]
        ));
    }

    #[test]
    fn two_state_level_lists_settle_once_then_rearm_without_a_delay() {
        let source = "module Top(input logic a, b, output logic y);
                          always @(a) y = a ^ b;
                      endmodule";
        let ir = sv::analyze_source(source, Path::new("level.sv")).unwrap();
        let two_state = direct::lower(&ir.modules()[0], false, Interpretation::Timed).unwrap();
        let p = &two_state.processes[0];
        assert_eq!(p.waits, [vec![(0, celox_design::CounterKind::Changes)]]);
        assert!(matches!(
            &p.actions[..],
            [
                Action::Delay(0),
                Action::Assign(2, _),
                Action::Wait(0),
                Action::Jump(1)
            ]
        ));

        let four_state = direct::lower(&ir.modules()[0], true, Interpretation::Timed).unwrap();
        assert!(matches!(
            &four_state.processes[0].actions[..],
            [Action::Wait(0), Action::Assign(2, _)]
        ));
    }

    #[test]
    fn clocked_array_loops_keep_their_local_iterators() {
        let array = plan(
            "module Top(input logic clk, output logic [19:0] q);
                logic [19:0] matrix [2][3];
                always_ff @(posedge clk)
                    for (int i = 0; i < 2; i++)
                        for (int j = 0; j < 3; j++)
                            matrix[i][j] <= 20'(i * 3 + j + 1);
                assign q = matrix[1][2];
             endmodule",
        )
        .unwrap();
        let iterator = |stmt: &DirectStmt| {
            let DirectStmt::Block(body) = stmt else {
                panic!("expected iterator and loop")
            };
            let [DirectStmt::Blocking(init), DirectStmt::Loop { .. }] = &body[..] else {
                panic!("expected local iterator")
            };
            let DirectStmt::Assign(id, _) = init.as_ref() else {
                panic!()
            };
            *id
        };
        let outer = &array.ff[0].1[0];
        let DirectStmt::Block(stmts) = outer else {
            panic!()
        };
        let DirectStmt::Loop { body, .. } = &stmts[1] else {
            panic!()
        };
        assert_ne!(iterator(outer), iterator(&body[0]));
        let dynamic = plan(
            "module Top(input logic clk, input int n, output logic [7:0] q);
                       always_ff @(posedge clk)
                           for (int i = 0; i < n; i++) q[i] <= 1;
                      endmodule",
        )
        .unwrap();
        iterator(&dynamic.ff[0].1[0]);
    }

    fn signal(plan: &Plan, name: &str) -> usize {
        plan.variables
            .iter()
            .position(|v| v.path == [name])
            .unwrap()
    }

    #[test]
    fn direct_two_state_omits_implicit_memory_defaults_before_scheduling() {
        let ir = sv::analyze_source(
            "module tb(output logic [7:0] q);
               logic [64:0] mem [0:256];
               wire [8:0] floating;
               initial begin #2; mem[256][7:0]=8'h35; end
            endmodule",
            Path::new("defaults.sv"),
        )
        .unwrap();
        let p = direct::lower(&ir.modules()[0], false, Interpretation::Timed).unwrap();
        let mem = signal(&p, "mem");
        let q = signal(&p, "q");
        let net = signal(&p, "floating");
        assert!(p.initial.iter().all(|v| v.address != mem && v.address != q));
        assert!(p.initial.iter().any(|v| v.address == net));
    }

    #[test]
    fn direct_resident_x_omits_only_implicit_variables() {
        let p = plan(
            "module tb;
            logic [64:0] mem[0:256];
            logic [8:0] data;
            wire [8:0] floating;
        endmodule",
        )
        .unwrap();
        let mem = signal(&p, "mem");
        let data = signal(&p, "data");
        let net = signal(&p, "floating");
        assert!(
            p.initial
                .iter()
                .all(|v| v.address != mem && v.address != data)
        );
        let initial = p.initial.iter().find(|v| v.address == net).unwrap();
        assert_eq!(
            initial.data,
            celox_design::InitialStateData::Packed {
                value: 0u8.into(),
                mask: 511u16.into(),
                written_mask: 511u16.into()
            }
        );
    }

    #[test]
    fn timed_edges_use_waits_for_vectors_and_independent_signals() {
        use celox_design::CounterKind::{Falls, Rises};
        let plan = plan(
            "module tb;
                bit [3:0] bus;
                bit a, b, x, y;
                always @(posedge bus) x = ~x;
                always @(posedge a or negedge b) y <= ~y;
             endmodule",
        )
        .unwrap();
        assert!(plan.ff.is_empty());
        assert_eq!(
            plan.processes[0].waits,
            [vec![(signal(&plan, "bus"), Rises)]]
        );
        assert_eq!(
            plan.processes[1].waits,
            [vec![
                (signal(&plan, "a"), Rises),
                (signal(&plan, "b"), Falls)
            ]]
        );
    }

    #[test]
    fn nonblocking_latch_waits_on_function_inputs_and_excludes_its_writes() {
        use celox_design::CounterKind::Changes;
        let plan = plan(
            "module tb;
            bit en, d, q, previous;
            function automatic bit sample(); return d; endfunction
            always_latch if (en) begin q <= sample(); previous <= q; end
        endmodule",
        )
        .unwrap();
        let mut inputs = vec![
            (signal(&plan, "en"), Changes),
            (signal(&plan, "d"), Changes),
        ];
        inputs.sort_by_key(|entry| entry.0);
        assert_eq!(plan.processes[0].waits, [inputs]);
    }

    #[test]
    fn implicit_wait_watches_data_and_lhs_select_but_not_delay() {
        use celox_design::CounterKind::Changes;
        let plan = plan(
            "module tb;
                bit a, i;
                bit [3:0] duration, v;
                initial forever @* begin #(duration); v[i] = a; end
             endmodule",
        )
        .unwrap();
        let mut inputs = vec![(signal(&plan, "a"), Changes), (signal(&plan, "i"), Changes)];
        inputs.sort_by_key(|entry| entry.0);
        assert_eq!(plan.processes[0].waits, [inputs]);
    }

    #[test]
    fn event_expressions_take_private_baselines_before_suspending() {
        use celox_design::CounterKind::{Changes, Falls, Rises};
        let plan = plan(
            "module tb;
                bit a, b;
                bit [3:0] v;
                initial begin
                    #1; a = 1;
                    @(a ^ b);
                    @(posedge v[2] or negedge b);
                end
                initial @(a ^ b);
             endmodule",
        )
        .unwrap();
        let p = &plan.processes[0];
        let [
            Action::Delay(_),
            Action::Assign(0, _),
            Action::Sample(first, _),
            Action::Wait(0),
            Action::Sample(selected, _),
            Action::Wait(1),
        ] = &p.actions[..]
        else {
            panic!("expected a sample before each wait: {p:?}")
        };
        assert_eq!(p.waits[0], vec![(*first, Changes)]);
        assert_eq!(p.waits[1], vec![(*selected, Rises), (1, Falls)]);
        let second = plan.processes[1].waits[0][0].0;
        assert_ne!(*first, second);
        for slot in [*first, *selected, second] {
            assert!(
                plan.comb
                    .iter()
                    .any(|stmt| { matches!(stmt, DirectStmt::Assign(index, _) if *index == slot) })
            );
        }
    }

    #[test]
    fn repeat_waits_share_one_continuation_for_all_iterations() {
        let plan = plan(
            r#"module tb;
            bit clk;
            bit [7:0] q;
            initial begin clk = 0; forever #1 clk = ~clk; end
            always_ff @(posedge clk) q <= q + 1;
            initial begin
                repeat (100000) @(posedge clk);
                @(negedge clk);
                wait (q == 0);
                $finish;
            end
        endmodule"#,
        )
        .unwrap();
        let process = &plan.processes[1];
        use celox_design::CounterKind::{Changes, Falls, Rises};
        assert_eq!(
            process.waits,
            [vec![(0, Rises)], vec![(0, Falls)], vec![(1, Changes)]]
        );
        assert!(process.actions.len() < 16);
    }

    #[test]
    fn indexed_nba_loop_keeps_the_visible_steps_and_fixed_sites() {
        let p = plan(
            "module Top(input logic clk, input logic [7:0] d, output logic [7:0] q);
               integer i;
               always @(posedge clk or negedge clk)
                 for(i=7;i>=1;i=i-2)
                   if(d[i]) q[i] <= 0;
                   else q[i] <= d[i];
             endmodule",
        )
        .unwrap();
        let actions = &p.processes[0].actions;
        let mut sites = Vec::new();
        let mut stores = 0;
        for (pc, action) in actions.iter().enumerate() {
            match action {
                Action::Assign(..) => stores += 1,
                Action::Nonblocking(_, Sample::Fixed(lsb), 1, ..) => sites.push(*lsb),
                Action::IfFalse(_, target) | Action::Jump(target) => assert!(*target > pc),
                Action::Wait(0) => {}
                _ => panic!("unexpected action {action:?}"),
            }
        }
        assert_eq!(stores, 5);
        assert_eq!(sites, [7, 7, 5, 5, 3, 3, 1, 1]);
    }

    #[test]
    fn indexed_nba_loop_preserves_dynamic_and_out_of_range_issues() {
        for header in [
            "for(i=0;i<n;i=i+1) q[i] <= 1;",
            "for(i=-1;i<8;i=i+1) q[i] <= 1;",
            "for(i=0;i<9;i=i+1) q[i] <= 1;",
            "for(i=0;i<8;i=i+1) begin if(n==i) break; q[i]<=1; end",
            "for(i=0;i<8;i=i+1) begin q[i]<=1; i=i+1; end",
        ] {
            let p = plan(&format!(
                "module Top(input logic clk, input integer n, output logic [7:0] q);
               integer i;
               always @(posedge clk or negedge clk) begin
                 {header}
               end
             endmodule"
            ))
            .unwrap();
            let actions = &p.processes[0].actions;
            assert!(
                actions
                    .iter()
                    .enumerate()
                    .any(|(pc, op)| matches!(op,Action::Jump(to) if *to<pc)),
                "{header}"
            );
            assert!(
                actions
                    .iter()
                    .any(|op| matches!(op, Action::Nonblocking(_, Sample::Dynamic(_), ..))),
                "{header}"
            );
        }
    }

    #[test]
    fn indexed_nba_loop_checks_the_selected_array_element() {
        for (start, fixed) in [(4, true), (6, false)] {
            let p = plan(&format!(
                "module Top(input bit clk);
                    logic [7:0] q[0:1];
                    integer i;
                    always @(posedge clk or negedge clk)
                        for(i={start};i<{start}+2;i=i+1) q[0][i +: 2] <= 2'b11;
                 endmodule"
            ))
            .unwrap();
            let actions = &p.processes[0].actions;
            let dynamic = actions
                .iter()
                .enumerate()
                .any(|(pc, op)| matches!(op,Action::Jump(to) if *to<pc));
            assert_eq!(dynamic, !fixed, "{actions:?}");
        }
    }

    #[test]
    fn timed_loop_branches_rejoin_at_the_correct_action() {
        let plan = plan(
            r#"module tb;
            bit [7:0] i;
            initial begin
                for (i = 0; i < 8; i = i + 1) begin
                    #0;
                    if (i == 2) continue;
                    if (i == 4) break;
                end
                $finish;
            end
        endmodule"#,
        )
        .unwrap();
        let actions = &plan.processes[0].actions;
        assert!(matches!(actions[2], Action::Delay(0)));
        assert!(matches!(actions[4], Action::Jump(7))); // continue -> step
        assert!(matches!(actions[6], Action::Jump(9))); // break -> finish
        assert!(matches!(actions[8], Action::Jump(1))); // step -> condition
    }

    #[test]
    fn static_nonblocking_sites_sample_immediate_and_delayed_values() {
        let plan = plan(
            "`timescale 1ns/1ps
             module tb;
                logic [7:0] q;
                initial begin
                    q <= 8'h42;
                    q[7:4] <= #3 4'hc;
                    #4;
                end
             endmodule",
        )
        .unwrap();
        let process = &plan.processes[0];
        assert_eq!(process.kind, ProcessKind::Regular);
        assert!(
            matches!(
                process.actions.as_slice(),
                [
                    Action::Nonblocking(
                        0,
                        Sample::Fixed(0),
                        8,
                        Expr { width: 8, .. },
                        Sample::Fixed(0),
                        None,
                        None
                    ),
                    Action::Nonblocking(
                        0,
                        Sample::Fixed(4),
                        4,
                        Expr { width: 4, .. },
                        Sample::Fixed(3000),
                        None,
                        None
                    ),
                    Action::Delay(4000),
                ]
            ),
            "{process:?}"
        );
    }

    #[test]
    fn each_edge_samples_the_position_and_delay_of_its_own_update() {
        let plan = plan(
            "module tb(input logic clk, input bit [3:0] pos, ticks, output logic [7:0] q);
                always_ff @(posedge clk) q[pos] <= #(ticks) 1'b1;
             endmodule",
        )
        .unwrap();
        assert!(
            plan.processes
                .iter()
                .any(|p| p.actions.iter().any(|a| matches!(
                    a,
                    Action::Nonblocking(
                        _,
                        Sample::Dynamic(_),
                        1,
                        _,
                        Sample::Dynamic(_),
                        None,
                        None
                    )
                )))
        );
    }

    #[test]
    fn runtime_delay_scales_after_the_operand_is_evaluated() {
        let plan = plan(
            "`timescale 1ns/1ps
             module tb(input logic [7:0] duration);
                initial begin #(duration) $finish; end
             endmodule",
        )
        .unwrap();
        let [Action::Pause(delay, true), Action::Emit(_, _)] = &plan.processes[0].actions[..]
        else {
            panic!("expected a timed continuation")
        };
        let Op::Binary(BinaryOp::Mul, _, factor) = &delay.op else {
            panic!("time scale")
        };
        assert!(matches!(&factor.op, Op::Const(v, _) if *v == BigUint::from(1000u32)));
    }

    #[test]
    fn repeating_process_must_advance_time() {
        let clock = plan("module tb; bit clk; always #1 clk = ~clk; endmodule").unwrap();
        assert!(clock.processes[0].repeats);
        for body in ["always #0 clk = ~clk;", "always if (clk) #1 clk = 0;"] {
            assert!(
                plan(&format!("module tb; bit clk; {body} endmodule")).is_none(),
                "{body}"
            );
        }
    }
}
