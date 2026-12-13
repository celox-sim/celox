//! Preserve expression evaluation order across scheduler requests.
use super::*;
use celox_design::ValueKind;
use ff::locators::Traversal;
use sv::ir::{Callee, Expr as SourceExpr, StringOp, SystemFunction};
use synchronization::{format_call, request};

fn host(callee: &Callee) -> bool {
    if matches!(callee,Callee::Object(op) if matches!(op.as_ref(),sv::ir::ObjectOp::RecordArrayBits(_)|sv::ir::ObjectOp::Pattern(_)|sv::ir::ObjectOp::TaggedEquality{..}))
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
                | SystemFunction::TestPlusargs
                | SystemFunction::ValuePlusargs
                | SystemFunction::Fscanf
                | SystemFunction::ScopedScan { .. }
        ) | Callee::String(StringOp::Format { .. })
    )
}

// Inspect the expression forms that can stage a request without cloning
// argument trees. Reads inside selects and lvalues are bound separately.
fn any_call<'a>(expr: &'a SourceExpr, test: &mut impl FnMut(&'a Callee) -> bool) -> bool {
    match expr {
        SourceExpr::Call { callee, args, .. } => {
            test(callee) || args.iter().flatten().any(|arg| any_call(arg, test))
        }
        SourceExpr::Unary { expr, .. }
        | SourceExpr::Resize { expr, .. }
        | SourceExpr::Select { expr, .. } => any_call(expr, test),
        SourceExpr::Binary { left, right, .. } => any_call(left, test) || any_call(right, test),
        SourceExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => any_call(condition, test) || any_call(then_expr, test) || any_call(else_expr, test),
        SourceExpr::Concat(parts) | SourceExpr::RepeatConcat { parts, .. } => {
            parts.iter().any(|e| any_call(e, test))
        }
        _ => false,
    }
}

/// Functions containing a scheduler request must execute in their caller's
/// activation. Propagate that property through calls, including defaults.
pub(super) fn classify(context: &mut Context<'_>) {
    let mut callers: HashMap<&str, Vec<&str>> = HashMap::default();
    let mut pending = Vec::new();
    for sub in context.module.subroutines().iter().filter(|s| !s.is_task) {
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
        let mut inspect = |expr| {
            uses_host |= any_call(expr, &mut |callee| {
                if let Callee::Subroutine(name) = callee {
                    callees.push(name.as_str());
                }
                host(callee)
            });
        };
        for param in &sub.params {
            if let Some(expr) = &param.default {
                inspect(expr);
            }
        }
        for stmt in &sub.body {
            stmt.visit(&mut inspect, &mut |_| {}, &mut |name| {
                callers.entry(name).or_default().push(&sub.name);
            });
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
                            join: celox_design::ForkJoin::None,
                            ..
                        }
                ) || matches!(s, Stmt::SystemTask { task,.. } if file_io::task(*task))
                {
                    pending.push(sub.name.as_str());
                }
            });
        }
        if uses_host {
            pending.push(sub.name.as_str());
        } else {
            for name in callees {
                callers.entry(name).or_default().push(&sub.name);
            }
        }
    }
    while let Some(name) = pending.pop() {
        if context.host_functions.insert(name)
            && let Some(users) = callers.remove(name)
        {
            pending.extend(users);
        }
    }
}

pub(super) fn host_expression(context: &Context<'_>, expr: &SourceExpr) -> bool {
    any_call(expr, &mut |callee| {
        host(callee)
            || matches!(callee, Callee::Subroutine(name) if context.host_functions.contains(name.as_str()))
    })
}

/// A later argument can write variables read by an earlier one. Save
/// self-determined values before issuing that request, retaining the type
/// used by the formatter and by subsequent expression binding.
fn snapshot(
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
    detached::capture(plan, process, &mut value)?;
    let Op::Read(id) = value.op else { return None };
    let meta = &mut plan.variables[id].metadata;
    if string {
        meta.value_kind = ValueKind::StrRef;
    }
    meta.is_4state = precision.is_none() && meta.value_kind == ValueKind::Bits;
    *expr = context.temporary(plan, value, precision)?;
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
    let SourceExpr::Ident(name) = args.first()?.as_ref()? else {
        return None;
    };
    let (target, width) = context.target(name, Driver::Comb)?;
    let mut inputs = Vec::with_capacity(args.len());
    let mut seed = None;
    for arg in args {
        let actual = context.expr(arg.as_ref()?, None)?;
        let formal = direct::resize(actual, 32, true);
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
    process
        .actions
        .push(Action::Assign(target, direct::resize(seed, width, true)));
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
    use sv::ir::BinaryOp as Binary;
    match expr {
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
                            detached::capture(plan, process, &mut value)?;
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
            if let Callee::Subroutine(name) = callee
                && (context.host_functions.contains(name.as_str())
                    || args.iter().flatten().any(|e| host_expression(context, e)))
            {
                let sub = context.function_decl(name)?;
                let result = sub.return_var.as_ref()?;
                tasks::call(plan, context, process, name, args, arg_order)?;
                // Another invocation may open a new cell for the same return
                // variable before the surrounding expression consumes it.
                *expr = SourceExpr::Ident(result.clone());
                return snapshot(plan, context, process, expr);
            }
            if !arg_order.is_sorted() {
                return None;
            }
            if let Some(last) = args
                .iter()
                .rposition(|arg| arg.as_ref().is_some_and(|e| host_expression(context, e)))
            {
                if matches!(callee, Callee::Checked { .. } | Callee::Lookup { .. }) {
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
                                ObjectOp::Store(_) if i == 0 => {
                                    let owner = context.expr(arg, Some(32))?;
                                    let (cell, read) = host::cell(
                                        plan,
                                        process,
                                        "host_owner",
                                        &owner,
                                        ValueKind::ObjRef,
                                    )?;
                                    process.actions.push(Action::Assign(cell.id, owner));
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
                                    if i == 0 && matches!(arg, SourceExpr::Ident(_)) {
                                        continue;
                                    }
                                    if i == 0
                                        && let SourceExpr::Call {
                                            callee: Callee::Object(field),
                                            args,
                                            ..
                                        } = arg
                                        && matches!(field.as_ref(), ObjectOp::Load(_))
                                    {
                                        let owner = args.first_mut()?.as_mut()?;
                                        snapshot(plan, context, process, owner)?;
                                        continue;
                                    }
                                    if i != 1 || count != 3 {
                                        return None;
                                    }
                                    if !context.is_string(arg) {
                                        let (width, signed) =
                                            ff::containers::key_context(layout.kind, *op)?;
                                        *arg = SourceExpr::Resize {
                                            expr: Box::new(arg.clone()),
                                            width,
                                            signed,
                                        };
                                    }
                                    snapshot(plan, context, process, arg)?;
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
                    request(plan, context, process, *op, args)?
                }
                Callee::String(StringOp::Format { options }) => {
                    format_call(plan, context, process, options, args)?
                }
                _ => return Some(()),
            };
            *expr = context.temporary(plan, value, None)?;
        }
        SourceExpr::Unary { expr, .. }
        | SourceExpr::Resize { expr, .. }
        | SourceExpr::Select { expr, .. } => stage(plan, context, process, expr)?,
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
                match &**left {
                    SourceExpr::Literal(_) => {}
                    SourceExpr::Ident(_) => snapshot(plan, context, process, left)?,
                    _ => return None,
                }
                stage(plan, context, process, right)?;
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

fn truth(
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
    detached::capture(plan, process, &mut test)?;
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
    stage(plan, context, process, expr)?;
    process.actions[pc] = Action::IfFalse(enabled, process.actions.len());
    Some(())
}

struct ArrayLoop<'a, 'm> {
    plan: &'a mut Plan,
    context: &'a mut Context<'m>,
    process: &'a mut Process,
}

impl Traversal for ArrayLoop<'_, '_> {
    fn scratch(&mut self, name: &str, width: usize, signed: bool, kind: ValueKind) -> String {
        let mut shape = control::integer(width, 0);
        shape.signed = signed;
        let (slot, read) = control::slot(self.plan, &shape, name).expect("array scratch slot");
        let meta = &mut self.plan.variables[slot].metadata;
        meta.value_kind = kind;
        meta.is_4state = false;
        let Some(SourceExpr::Ident(name)) = self.context.temporary(self.plan, read, None) else {
            unreachable!()
        };
        name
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
