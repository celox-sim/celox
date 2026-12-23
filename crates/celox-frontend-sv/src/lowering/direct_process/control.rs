//! Control flow for a single direct process. Each branch targets an
//! action index, so a delay or an event wait can resume inside any loop.

use super::*;
use celox_design::{CounterKind, VariableMetadata};
use celox_frontend_core::VariableInfo;

/// An intra-assignment delay moves publication of the sampled value, not
/// the continuation after the assignment. Each concatenand has its own
/// publication site at the same time.
pub(super) fn issue(
    context: &mut Context<'_>,
    statement: &Stmt,
    delay: Sample<u64>,
    drive: Option<celox_design::ClockingDrive>,
    process: &mut Process,
) -> Option<()> {
    if let Stmt::Assign { lhs, rhs, .. } = statement
        && let Some((index, byte)) = rhs.string_character_write()
    {
        // The handle is read at publication. Only the character index
        // and byte are sampled now, so disjoint updates compose.
        let index = context.expr(index, None)?;
        let width = index.width.max(64);
        let signed = index.signed;
        let index = direct::resize(index, width, signed);
        let byte = context.expr(byte, Some(8))?;
        let value = direct::resize(byte, celox_design::HANDLE_WIDTH, false);
        let target = context.write(lhs, value, Driver::Ff)?;
        return nonblocking(target, delay, Some(Box::new(index)), drive, process);
    }
    nonblocking(
        context.statement(statement, Driver::Ff)?,
        delay,
        None,
        drive,
        process,
    )
}

fn nonblocking(
    stmt: DirectStmt,
    delay: Sample<u64>,
    character: Option<Box<Expr>>,
    drive: Option<celox_design::ClockingDrive>,
    process: &mut Process,
) -> Option<()> {
    let (dest, lsb, width, rhs) = match stmt {
        DirectStmt::Assign(dest, rhs) => (dest, Sample::Fixed(0), rhs.width, rhs),
        DirectStmt::Store(dest, offset, width, rhs) => {
            let position = if let Op::Const(value, mask) = &offset.op {
                if *mask != BigUint::default() {
                    return Some(());
                }
                Sample::Fixed(usize::try_from(value).ok()?)
            } else {
                Sample::Dynamic(Box::new(offset))
            };
            (dest, position, width, rhs)
        }
        DirectStmt::Parallel(stmts) | DirectStmt::Block(stmts) => {
            for stmt in stmts {
                nonblocking(stmt, delay.clone(), character.clone(), drive, process)?;
            }
            return Some(());
        }
        // A selection inside an array element or structure member has
        // a per-lane guard so an update cannot spill into the next field.
        DirectStmt::If(guard, body, other) if other.is_empty() => {
            let branch = process.actions.len();
            process.actions.push(Action::IfFalse(guard, 0));
            for write in body {
                nonblocking(write, delay.clone(), character.clone(), drive, process)?;
            }
            let end = process.actions.len();
            let Action::IfFalse(_, target) = &mut process.actions[branch] else {
                unreachable!()
            };
            *target = end;
            return Some(());
        }
        DirectStmt::Eval(_)
        | DirectStmt::Emit(..)
        | DirectStmt::Call(_)
        | DirectStmt::Blocking(_)
        | DirectStmt::Active(_)
        | DirectStmt::If(..)
        | DirectStmt::OnChange(..)
        | DirectStmt::For(_)
        | DirectStmt::RandomStream { .. }
        | DirectStmt::Named(..)
        | DirectStmt::Disable(_)
        | DirectStmt::Loop { .. }
        | DirectStmt::Continue
        | DirectStmt::CopyOut(_)
        | DirectStmt::Break => return None,
    };
    process.actions.push(Action::Nonblocking(
        dest, lsb, width, rhs, delay, character, drive,
    ));
    Some(())
}

pub(super) fn constant_delay(
    context: &mut Context<'_>,
    amount: &sv::ir::Expr,
    ticks_per_unit: u64,
) -> Option<u64> {
    let value = context.constant(&amount.to_const()?)?;
    u64::try_from(value).ok()?.checked_mul(ticks_per_unit)
}

pub(super) fn delay(
    context: &mut Context<'_>,
    amount: &sv::ir::Expr,
    ticks_per_unit: u64,
    ticks_per_precision: u64,
    precision_steps_per_tick: u64,
) -> Option<Action> {
    Some(
        match ticks(
            context,
            amount,
            ticks_per_unit,
            ticks_per_precision,
            precision_steps_per_tick,
        )? {
            Sample::Fixed(amount) => Action::Delay(amount),
            Sample::Dynamic(expr) => Action::Pause(*expr, true),
        },
    )
}

/// Sample the propagation delay at the transition or event trigger.
pub(in crate::lowering) fn delay_value(
    context: &mut Context<'_>,
    arg: &sv::ir::Expr,
) -> Option<Expr> {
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
    Some(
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
        },
    )
}

pub(super) fn ticks(
    context: &mut Context<'_>,
    amount: &sv::ir::Expr,
    mut ticks_per_unit: u64,
    ticks_per_precision: u64,
    precision_steps_per_tick: u64,
) -> Option<Sample<u64>> {
    let real = context.precision(amount).is_some();
    let mut time = if real {
        // Round to the scope's precision first, then to simulation ticks.
        // Use an extra carry bit so the second rounding cannot wrap.
        let factor = ticks_per_unit
            .checked_mul(precision_steps_per_tick)?
            .checked_div(ticks_per_precision)?;
        ticks_per_unit = ticks_per_precision;
        let scaled;
        let value = if factor > 1 {
            scaled = sv::ir::Expr::Binary {
                left: Box::new(amount.clone()),
                op: sv::ir::BinaryOp::Mul,
                right: Box::new(sv::ir::Expr::Literal(format!("{factor}.0"))),
            };
            &scaled
        } else {
            amount
        };
        let steps = context.expr(value, Some(PROCESS_DELAY_WIDTH))?;
        if precision_steps_per_tick > 1 {
            let width = PROCESS_DELAY_WIDTH + 1;
            let apply = |op, lhs, n: u64| Expr {
                width,
                signed: false,
                op: Op::Binary(
                    op,
                    Box::new(lhs),
                    Box::new(Expr {
                        width,
                        signed: false,
                        op: Op::Const(n.into(), BigUint::default()),
                    }),
                ),
            };
            let sum = apply(
                BinaryOp::Add,
                direct::resize(steps, width, false),
                precision_steps_per_tick / 2,
            );
            direct::resize(
                apply(BinaryOp::DivU, sum, precision_steps_per_tick),
                PROCESS_DELAY_WIDTH,
                false,
            )
        } else {
            steps
        }
    } else {
        if let Some(ticks) = constant_delay(context, amount, ticks_per_unit) {
            return Some(Sample::Fixed(ticks));
        }
        // A delay is evaluated at its own width, then interpreted as unsigned
        // time. Preserve an unknown in *any* bit even when truncating the value.
        context.expr(amount, None)?
    };
    if time.width > PROCESS_DELAY_WIDTH {
        time = Expr {
            width: time.width,
            signed: time.signed,
            op: Op::Binary(
                BinaryOp::Add,
                Box::new(integer(time.width, 0)),
                Box::new(time),
            ),
        };
    }
    if time.width != PROCESS_DELAY_WIDTH {
        time = Expr {
            width: PROCESS_DELAY_WIDTH,
            signed: time.signed,
            op: Op::Unary(UnaryOp::Ident, Box::new(time)),
        };
    }
    if ticks_per_unit > 1 {
        // Keep the full product so the runtime detects a delay overflow
        // before it writes the 64-bit delay slot.
        // Round a real at the local precision, then convert the scaled
        // signed count to unsigned simulation ticks, including negative values.
        let width = if real {
            PROCESS_DELAY_WIDTH
        } else {
            PROCESS_DELAY_WIDTH * 2
        };
        let factor = Expr {
            width,
            signed: false,
            op: Op::Const(BigUint::from(ticks_per_unit), BigUint::default()),
        };
        time = Expr {
            width,
            signed: false,
            op: Op::Binary(BinaryOp::Mul, Box::new(time), Box::new(factor)),
        };
    }
    Some(Sample::Dynamic(Box::new(time)))
}

/// A child and a called task each start with a fresh lexical jump scope.
/// Only exits whose target is in this activation are resolved as jumps.
#[derive(Default)]
pub(super) struct Scope {
    pub loops: Vec<LoopJumps>,
    pub returns: Option<Vec<usize>>,
    pub result: Option<String>,
    blocks: Vec<Block>,
    combinational: bool,
}

struct Block {
    id: u64,
    exits: Vec<usize>,
    epoch: Option<(usize, Expr)>,
}

fn generation(epoch: usize) -> Expr {
    Expr {
        width: 64,
        signed: false,
        op: Op::Read(epoch),
    }
}

impl Scope {
    pub(super) fn for_body(body: &[Stmt]) -> Self {
        Self {
            combinational: matches!(
                body.last(),
                Some(Stmt::WaitImplicit {
                    always_comb: true,
                    ..
                })
            ),
            ..Self::default()
        }
    }

    pub fn enter(
        &mut self,
        plan: &mut Plan,
        context: &mut Context<'_>,
        process: &mut Process,
        id: u64,
        body: &[Stmt],
    ) -> Option<()> {
        // Every live call of the same named block exits when one disables
        // it. A later invocation takes a fresh snapshot of the shared epoch.
        let mut disabled = false;
        if !context.active_tasks.is_empty() {
            for stmt in body {
                stmt.walk(&mut |s| {
                    disabled |= matches!(s, Stmt::DisableBlock(block) if *block == id)
                });
            }
        }
        let epoch = if disabled {
            let epoch = if let Some(&epoch) = context.disable_epochs.get(&id) {
                epoch
            } else {
                let (index, _) = slot(plan, &integer(64, 0), "disable_epoch")?;
                plan.variables[index].metadata.is_4state = false;
                context.disable_epochs.insert(id, index);
                index
            };
            let (index, snapshot) = slot(plan, &generation(epoch), "disable_snapshot")?;
            context
                .locations
                .disable(id, plan.variables[epoch].id, plan.variables[index].id);
            plan.variables[index].metadata.is_4state = false;
            persistent(plan, context, process, index)?;
            process
                .actions
                .push(Action::Assign(index, generation(epoch)));
            Some((epoch, snapshot))
        } else {
            None
        };
        self.blocks.push(Block {
            id,
            exits: Vec::new(),
            epoch,
        });
        Some(())
    }

    pub fn check_disabled(&mut self, actions: &mut Vec<Action>) {
        for block in &mut self.blocks {
            if let Some((epoch, snapshot)) = &block.epoch {
                block.exits.push(actions.len());
                actions.push(Action::IfFalse(
                    Expr {
                        width: 1,
                        signed: false,
                        op: Op::Binary(
                            BinaryOp::EqCase,
                            Box::new(generation(*epoch)),
                            Box::new(snapshot.clone()),
                        ),
                    },
                    0,
                ));
            }
        }
    }

    pub fn leave(&mut self, actions: &mut [Action]) {
        let block = self.blocks.pop().expect("entered block");
        let end = actions.len();
        for exit in block.exits {
            match &mut actions[exit] {
                Action::Jump(target) | Action::IfFalse(_, target) => *target = end,
                _ => unreachable!(),
            }
        }
    }
    pub fn disable(&mut self, id: u64, actions: &mut Vec<Action>) -> Option<()> {
        let block = self.blocks.iter_mut().rev().find(|block| block.id == id)?;
        if let Some((epoch, _)) = &block.epoch {
            actions.push(Action::Assign(
                *epoch,
                Expr {
                    width: 64,
                    signed: false,
                    op: Op::Binary(
                        BinaryOp::Add,
                        Box::new(generation(*epoch)),
                        Box::new(integer(64, 1)),
                    ),
                },
            ));
        }
        block.exits.push(actions.len());
        actions.push(Action::Jump(0));
        Some(())
    }
}

#[derive(Default)]
pub(super) struct LoopJumps {
    breaks: Vec<usize>,
    continues: Vec<usize>,
}

impl LoopJumps {
    pub(super) fn jump(&mut self, actions: &mut Vec<Action>, is_break: bool) {
        let jumps = if is_break {
            &mut self.breaks
        } else {
            &mut self.continues
        };
        jumps.push(actions.len());
        actions.push(Action::Jump(0));
    }
}

fn probe(plan: &mut Plan, process: &mut Process, value: Expr) -> Option<usize> {
    let mut timed = false;
    value.inputs(&mut |i| timed |= matches!(i, celox_frontend_core::direct::Input::Time));
    if timed {
        return None;
    }
    let (id, _) = slot(plan, &value, "probe")?;
    process.frame.as_mut()?.private.push(id);
    process.actions.push(Action::Probe(id, value));
    Some(id)
}

fn reads_only_invariant_storage(context: &Context<'_>, expr: &sv::ir::Expr) -> bool {
    let mut names = HashSet::default();
    procedural::expr_idents(expr, &mut names);
    !names.iter().any(|name| {
        context.lookup(name).is_some()
            && (!context.hidden(name) || context.is_static_task_formal(name))
    })
}

fn is_invariant_plusargs_expr(context: &Context<'_>, expr: &sv::ir::Expr) -> bool {
    if !reads_only_invariant_storage(context, expr) {
        return false;
    }
    let mut calls = Vec::new();
    procedural::collect_calls(expr, &mut calls);
    calls.into_iter().all(|(callee, _)| match callee {
        sv::ir::Callee::System(sv::ir::SystemFunction::TestPlusargs) => true,
        sv::ir::Callee::System(function) => !function.reads_simulation_state(),
        sv::ir::Callee::String(_) | sv::ir::Callee::Lookup { .. } | sv::ir::Callee::Stream(_) => {
            true
        }
        sv::ir::Callee::Subroutine(name) => is_invariant_plusargs_subroutine(context, &name),
        _ => false,
    })
}

fn is_invariant_plusargs_subroutine(context: &Context<'_>, root: &str) -> bool {
    fn target_names(expr: &sv::ir::Expr) -> Vec<&str> {
        match expr {
            sv::ir::Expr::Ident(name) => vec![name.as_str()],
            sv::ir::Expr::Select { expr, .. } | sv::ir::Expr::Resize { expr, .. } => {
                target_names(expr)
            }
            sv::ir::Expr::Concat(parts) => parts.iter().flat_map(target_names).collect(),
            _ => Vec::new(),
        }
    }
    let local_name = |name: &str| context.hidden(name) && !context.is_static_task_formal(name);
    let mut pending = vec![root.to_string()];
    let mut visited = HashSet::default();
    let mut uses_plusargs = false;
    while let Some(name) = pending.pop() {
        if !visited.insert(name.clone()) {
            continue;
        }
        if context
            .module
            .dpi_imports()
            .iter()
            .any(|import| import.name() == name)
        {
            return false;
        }
        let Some(subroutine) = context.subroutine(&name) else {
            return false;
        };
        if subroutine.is_task
            || !subroutine.persistent_locals.is_empty()
            || subroutine
                .params
                .iter()
                .any(|param| param.direction.is_written())
        {
            return false;
        }
        let mut exprs: Vec<sv::ir::Expr> = subroutine
            .params
            .iter()
            .filter_map(|param| param.default.clone())
            .collect();
        let mut invalid = false;
        for stmt in &subroutine.body {
            stmt.walk(&mut |stmt| match stmt {
                sv::ir::Stmt::Assign {
                    lhs, nonblocking, ..
                } => invalid |= *nonblocking || !local_name(lhs.name()),
                sv::ir::Stmt::AssignConcat {
                    parts, nonblocking, ..
                } => {
                    invalid |= *nonblocking || !parts.iter().all(|lhs| local_name(lhs.name()));
                }
                sv::ir::Stmt::Call { name, .. } => pending.push(name.clone()),
                sv::ir::Stmt::DelayedNonblocking { .. }
                | sv::ir::Stmt::ProceduralAssign { .. }
                | sv::ir::Stmt::Deassign { .. }
                | sv::ir::Stmt::Force { .. }
                | sv::ir::Stmt::Release { .. }
                | sv::ir::Stmt::ForceStore { .. }
                | sv::ir::Stmt::DisableFork
                | sv::ir::Stmt::WaitFork
                | sv::ir::Stmt::Fork { .. }
                | sv::ir::Stmt::SystemTask { .. }
                | sv::ir::Stmt::Delay { .. }
                | sv::ir::Stmt::WaitEvent(_)
                | sv::ir::Stmt::WaitImplicit { .. }
                | sv::ir::Stmt::Wait(_)
                | sv::ir::Stmt::DeferActive
                | sv::ir::Stmt::AssertionRegion { .. } => invalid = true,
                _ => {}
            });
            stmt.clone().visit_mut(
                &mut |expr| exprs.push(expr.clone()),
                &mut |_| {},
                &mut |_| {},
            );
        }
        if invalid {
            return false;
        }
        for expr in exprs {
            if !reads_only_invariant_storage(context, &expr) {
                return false;
            }
            let mut calls = Vec::new();
            procedural::collect_calls(&expr, &mut calls);
            for (callee, args) in calls {
                match callee {
                    sv::ir::Callee::System(sv::ir::SystemFunction::TestPlusargs) => {
                        uses_plusargs = true;
                    }
                    sv::ir::Callee::System(sv::ir::SystemFunction::ValuePlusargs) => {
                        let Some(Some(dest)) = args.get(1) else {
                            return false;
                        };
                        let written = target_names(dest);
                        if written.is_empty() || !written.into_iter().all(local_name) {
                            return false;
                        }
                        uses_plusargs = true;
                    }
                    sv::ir::Callee::System(function) => {
                        if function.reads_simulation_state() {
                            return false;
                        }
                    }
                    sv::ir::Callee::String(_)
                    | sv::ir::Callee::Lookup { .. }
                    | sv::ir::Callee::Stream(_) => {}
                    sv::ir::Callee::Subroutine(callee) => pending.push(callee),
                    sv::ir::Callee::Object(_)
                    | sv::ir::Callee::Checked { .. }
                    | sv::ir::Callee::ChandleConditional { .. } => return false,
                }
            }
        }
    }
    uses_plusargs
}

fn stage_invariant_plusargs(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    expr: &mut sv::ir::Expr,
) -> Option<()> {
    if !requests::host_expression(context, expr) {
        return Some(());
    }
    use sv::ir::Expr as SourceExpr;
    let hoistable = match &*expr {
        SourceExpr::Call {
            callee: sv::ir::Callee::System(sv::ir::SystemFunction::TestPlusargs),
            args,
            ..
        } => args
            .iter()
            .flatten()
            .all(|arg| is_invariant_plusargs_expr(context, arg)),
        SourceExpr::Call {
            callee: sv::ir::Callee::Subroutine(name),
            args,
            ..
        } => {
            !context.is_string(expr)
                && args
                    .iter()
                    .flatten()
                    .all(|arg| is_invariant_plusargs_expr(context, arg))
                && is_invariant_plusargs_subroutine(context, name)
        }
        _ => false,
    };
    if hoistable {
        return requests::stage(plan, context, process, expr);
    }
    match expr {
        SourceExpr::Unary { expr: inner, .. }
        | SourceExpr::Resize { expr: inner, .. }
        | SourceExpr::Select { expr: inner, .. } => {
            stage_invariant_plusargs(plan, context, process, inner)
        }
        SourceExpr::Binary { left, right, .. } => {
            stage_invariant_plusargs(plan, context, process, left)?;
            stage_invariant_plusargs(plan, context, process, right)
        }
        SourceExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            stage_invariant_plusargs(plan, context, process, condition)?;
            stage_invariant_plusargs(plan, context, process, then_expr)?;
            stage_invariant_plusargs(plan, context, process, else_expr)
        }
        SourceExpr::Concat(parts) | SourceExpr::RepeatConcat { parts, .. } => {
            for part in parts {
                stage_invariant_plusargs(plan, context, process, part)?;
            }
            Some(())
        }
        SourceExpr::Call { args, .. } => {
            for arg in args.iter_mut().flatten() {
                stage_invariant_plusargs(plan, context, process, arg)?;
            }
            Some(())
        }
        SourceExpr::Inside { expr: inner, items } => {
            stage_invariant_plusargs(plan, context, process, inner)?;
            for item in items {
                match item {
                    sv::ir::InsideItem::Value(v) => {
                        stage_invariant_plusargs(plan, context, process, v)?;
                    }
                    sv::ir::InsideItem::Range { low, high } => {
                        stage_invariant_plusargs(plan, context, process, low)?;
                        stage_invariant_plusargs(plan, context, process, high)?;
                    }
                }
            }
            Some(())
        }
        SourceExpr::Ident(_) | SourceExpr::Literal(_) => Some(()),
    }
}

pub(super) fn event_wait(
    plan: &mut Plan,
    context: &mut Context<'_>,
    items: &[sv::ir::EventItem],
    process: &mut Process,
) -> Option<()> {
    event_wait_with_terms(
        plan,
        context,
        items,
        process,
        Vec::with_capacity(items.len()),
    )
}

pub(super) fn event_wait_with_terms(
    plan: &mut Plan,
    context: &mut Context<'_>,
    items: &[sv::ir::EventItem],
    process: &mut Process,
    mut terms: Vec<(usize, CounterKind)>,
) -> Option<()> {
    use sv::ir::EventEdge;
    // Portable checkpoints store baselines by term position. Signal
    // terms precede captured named-event handles on all backends.
    let named = |item: &&sv::ir::EventItem| ff::events::named_item(&item.expr).is_some();
    for item in items
        .iter()
        .filter(|i| !named(i))
        .chain(items.iter().filter(named))
    {
        context.check_event(item, process)?;
        if let Some(iff) = &item.iff {
            let mut iff = iff.clone();
            stage_invariant_plusargs(plan, context, process, &mut iff)?;
            let value = context.expr(&iff, None)?;
            let i = match value {
                Expr {
                    width: 1,
                    op: Op::Read(i),
                    ..
                } => i,
                value => probe(
                    plan,
                    process,
                    Expr {
                        width: 1,
                        signed: false,
                        op: Op::Unary(UnaryOp::Or, Box::new(value)),
                    },
                )?,
            };
            let frame = process.frame.as_mut()?;
            frame.gates.push((process.waits.len(), terms.len(), i));
            if item.edge == EventEdge::Both {
                frame.gates.push((process.waits.len(), terms.len() + 1, i));
            }
        }
        if let Some(handle) = ff::events::named_item(&item.expr) {
            let value = context.expr(handle, Some(celox_design::HANDLE_WIDTH))?;
            let (id, _) = slot(plan, &value, "event_handle")?;
            let frame = process.frame.as_mut()?;
            plan.variables[id].metadata.is_4state = false;
            frame.private.push(id);
            frame.named.push((process.waits.len(), terms.len()));
            process.actions.push(Action::Assign(id, value));
            terms.push((id, CounterKind::Changes));
            continue;
        }
        let value = context.expr(&item.expr, None)?;
        let index = if let (sv::ir::Expr::Ident(_), Op::Read(i)) = (&item.expr, &value.op) {
            // Bare signals use occurrence counters so multiple writes in
            // one activation cannot hide a pulse.
            *i
        } else if process.frame.is_some() {
            probe(plan, process, value)?
        } else {
            // Evaluate the result, not its individual operands. Each wait
            // needs a separate baseline, even for identical expressions.
            let mut timed = false;
            value.inputs(&mut |i| timed |= matches!(i, celox_frontend_core::direct::Input::Time));
            if timed {
                return None;
            }
            let (index, _) = slot(plan, &value, "event")?;
            // An identity function or full-width selection can reduce to
            // a read. Keep it distinct from a transparent port connection.
            let mut source = &value;
            while let Op::Unary(UnaryOp::Ident, inner) = &source.op {
                source = inner;
            }
            let driver = if matches!(source.op, Op::Read(_)) {
                Expr {
                    width: value.width,
                    signed: value.signed,
                    op: Op::Select(Box::new(value.clone()), 0),
                }
            } else {
                value.clone()
            };
            plan.comb.push(DirectStmt::Assign(index, driver));
            process.actions.push(Action::Sample(index, value));
            index
        };
        // A sampled sequence value must remain a heap root. Otherwise a
        // collection between the sample and the next reference capture
        // can give equal contents a new handle and manufacture an edge.
        if ff::Ff::event_value_kind(&item.expr) == celox_design::ValueKind::ObjRef {
            let sampled = &mut plan.variables[index].metadata;
            sampled.value_kind = celox_design::ValueKind::ObjRef;
            sampled.is_4state = false;
        }
        let edge = match item.edge {
            EventEdge::Any => CounterKind::Changes,
            EventEdge::Pos => CounterKind::Rises,
            EventEdge::Neg => CounterKind::Falls,
            EventEdge::Both => {
                terms.push((index, CounterKind::Rises));
                CounterKind::Falls
            }
        };
        terms.push((index, edge));
    }
    process.actions.push(Action::Wait(process.waits.len()));
    process.waits.push(terms);
    if let Some(site) = context.flush_site {
        process.actions.push(Action::Emit(site, Vec::new()));
    }
    Some(())
}

pub(super) fn implicit_wait(reads: Vec<usize>, process: &mut Process, flush: Option<usize>) {
    process.actions.push(Action::Wait(process.waits.len()));
    process.waits.push(
        reads
            .into_iter()
            .map(|i| (i, CounterKind::Changes))
            .collect(),
    );
    if let Some(site) = flush {
        process.actions.push(Action::Emit(site, Vec::new()));
    }
}

pub(super) fn level_wait(
    condition: Expr,
    process: &mut Process,
    scope: &mut Scope,
    flush: Option<usize>,
) {
    let mut inputs = BTreeSet::new();
    condition.reads(&mut |i| {
        inputs.insert(i);
    });
    let site = process.waits.len();
    process.waits.push(
        inputs
            .into_iter()
            .map(|i| (i, CounterKind::Changes))
            .collect(),
    );
    // Test before registering, then retest on every observed change.
    let test = process.actions.len();
    process.actions.extend([
        Action::IfFalse(condition.clone(), test + 2),
        Action::Jump(0),
        Action::LevelWait(site),
    ]);
    scope.check_disabled(&mut process.actions);
    if let Some(queue) = flush {
        // Only a wait which actually suspended and whose condition
        // now holds discards the activation's deferred reports.
        process.actions.extend([
            Action::IfFalse(condition, test + 2),
            Action::Emit(queue, Vec::new()),
        ]);
    } else {
        process.actions.push(Action::Jump(test));
    }
    process.actions[test + 1] = Action::Jump(process.actions.len());
}

// Give each iteration its own fixed NBA operands and issue bit. Keep
// the blocking initializer and steps, including the final counter value.
// Only selects can use the induction variable as a constant. Reads in
// conditions and values still see the ordinary active-region stores.
fn indexed_nba_loop(
    context: &mut Context<'_>,
    init: &[Stmt],
    condition: Option<&sv::ir::Expr>,
    step: &[Stmt],
    body: &[Stmt],
    actions: &[Action],
) -> Option<procedural::LoopVariable> {
    let [
        Stmt::Assign {
            lhs: sv::ir::LValue::Ident(name),
            nonblocking: false,
            ..
        },
    ] = init
    else {
        return None;
    };
    if init.iter().chain(step).any(|s| context.observes_write(s)) {
        return None;
    }
    let mut targets = Vec::new();
    let mut calls = Vec::new();
    let mut count = 0;
    for item in body {
        let mut ok = true;
        item.walk(&mut |stmt| {
            count += 1;
            match stmt {
                Stmt::If { .. } => {}
                Stmt::Assign {
                    nonblocking: true,
                    lhs: lhs @ sv::ir::LValue::Select { lsb, .. },
                    ..
                } if lsb.reads(name) => targets.push(lhs),
                _ => ok = false,
            }
            procedural::stmt_calls(stmt, &mut calls);
        });
        if !ok || count > 5 || !calls.is_empty() {
            return None;
        }
    }
    // A staged entry has one bit per site, including both arms of
    // conditional writes. Bound code growth even for nested expressions.
    let used = actions
        .iter()
        .filter(|a| matches!(a, Action::Nonblocking(..)))
        .count();
    let limit = 64usize
        .checked_sub(used)?
        .checked_div(targets.len())?
        .min(16);
    let variable = context.clocked_loop_values(init, condition, step, body, limit)?;
    if variable.values.len() < 2 {
        return None;
    }
    for &v in &variable.values {
        context
            .indices
            .push((variable.name.clone(), variable.literal(v)?));
        let valid = targets
            .iter()
            .all(|lhs| context.fixed_nba_target(lhs).is_some());
        context.indices.pop();
        if !valid {
            return None;
        }
    }
    Some(variable)
}

pub(super) fn lower_loop(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    scope: &mut Scope,
    kind: &LoopKind<sv::ir::Expr>,
    init: &[Stmt],
    condition: Option<&sv::ir::Expr>,
    step: &[Stmt],
    body: &[Stmt],
) -> Option<()> {
    // A combinational body moved to an event control needs the same
    // statically selected slices as an ordinary combinational body.
    // Otherwise the activation check sees a possible zero-trip path.
    let indexed = if matches!(kind, LoopKind::For)
        && scope.combinational
        && (!context.locations.enabled() || ff::runs_without_others(body))
        && !procedural::stmts_may_jump(body, false)
    {
        context.loop_values(init, condition, step, body)
    } else if matches!(kind, LoopKind::For)
        && process.repeats
        && process.frame.is_none()
        && process.program.is_none()
        && process.deadline.is_none()
        && !process.assertion
        && process.kind == ProcessKind::Regular
        && process.waits.len() == 1
        && context.pending_forks == 0
        && scope.loops.is_empty()
        && scope.blocks.is_empty()
    {
        indexed_nba_loop(context, init, condition, step, body, &process.actions)
            .inspect(|v| context.unrolled += v.values.len())
    } else {
        None
    };
    if let Some(variable) = indexed {
        block(plan, context, init, process, scope)?;
        for &v in &variable.values {
            context
                .indices
                .push((variable.name.clone(), variable.literal(v)?));
            block(plan, context, body, process, scope)?;
            context.indices.pop();
            block(plan, context, step, process, scope)?;
        }
        return Some(());
    }
    // A suspended fork child identifies the iteration by its resume
    // entry in a portable state file. The counted loop's induction
    // variable is shared across iterations. Only the declarations in
    // its body open a new activation-local cell on each entry.
    if matches!(kind, LoopKind::For)
        && process
            .frame
            .as_ref()
            .map_or(context.strings, |f| !f.observe_writes)
        && let [
            Stmt::Local {
                name,
                init: Some(start),
            },
        ] = init
        && (!context.locations.enabled() || ff::runs_without_others(body))
        && let Some(variable) = context.loop_values(init, condition, step, body)
    {
        let (id, value) = context.assignment(name, start, Driver::Comb)?;
        process.actions.push(Action::Assign(id, value));
        let mut breaks = Vec::new();
        for _ in variable.values {
            scope.loops.push(LoopJumps::default());
            block(plan, context, body, process, scope)?;
            let jumps = scope.loops.pop()?;
            breaks.extend(jumps.breaks);
            for i in jumps.continues {
                process.actions[i] = Action::Jump(process.actions.len());
            }
            block(plan, context, step, process, scope)?;
        }
        for i in breaks {
            process.actions[i] = Action::Jump(process.actions.len());
        }
        return Some(());
    }
    block(plan, context, init, process, scope)?;
    let mut counter = None;
    let mut test = match kind {
        LoopKind::Repeat(count) => {
            // Evaluate the count only once. An X/Z or a non-positive
            // count fails the comparison and executes no iterations.
            let count = context.repeat_count(count)?;
            let (index, read) = slot(plan, &count, "repeat")?;
            context.locations.counter(kind, plan.variables[index].id);
            persistent(plan, context, process, index)?;
            process.actions.push(Action::Assign(index, count));
            counter = Some((index, read.clone()));
            Some(positive_count(read))
        }
        _ => None,
    };
    let start = process.actions.len();
    let post_test = matches!(kind, LoopKind::DoWhile);
    let mut jumps = LoopJumps::default();
    let stage_test =
        |plan: &mut Plan, context: &mut Context<'_>, process: &mut Process, expr: &sv::ir::Expr| {
            let mut expr = std::borrow::Cow::Borrowed(expr);
            if requests::host_expression(context, &expr) {
                requests::stage(plan, context, process, expr.to_mut())?;
            }
            context.condition(&expr)
        };
    if !post_test && let Some(expr) = condition {
        test = Some(stage_test(plan, context, process, expr)?);
    }
    if !post_test && let Some(condition) = test.take() {
        jumps.breaks.push(process.actions.len());
        process.actions.push(Action::IfFalse(condition, 0));
    }
    // Both engines expose the remaining count at every suspension,
    // excluding the iteration already in progress.
    if let Some((index, read)) = counter {
        let width = read.width;
        process.actions.push(Action::Assign(
            index,
            Expr {
                width,
                signed: false,
                op: Op::Binary(BinaryOp::Sub, Box::new(read), Box::new(integer(width, 1))),
            },
        ));
    }
    scope.loops.push(jumps);
    block(plan, context, body, process, scope)?;
    let mut jumps = scope.loops.pop().expect("entered loop");
    let next = process.actions.len();
    for i in jumps.continues {
        process.actions[i] = Action::Jump(next);
    }
    block(plan, context, step, process, scope)?;
    if post_test && let Some(expr) = condition {
        let condition = stage_test(plan, context, process, expr)?;
        jumps.breaks.push(process.actions.len());
        process.actions.push(Action::IfFalse(condition, 0));
    }
    process.actions.push(Action::Jump(start));
    let end = process.actions.len();
    for i in jumps.breaks {
        match &mut process.actions[i] {
            Action::Jump(target) | Action::IfFalse(_, target) => *target = end,
            _ => unreachable!("every loop exit is a branch"),
        }
    }
    Some(())
}

pub(super) fn positive_count(read: Expr) -> Expr {
    let op = if read.signed {
        BinaryOp::GtS
    } else {
        BinaryOp::GtU
    };
    let zero = integer(read.width, 0);
    Expr {
        width: 1,
        signed: false,
        op: Op::Binary(op, Box::new(read), Box::new(zero)),
    }
}

pub(super) fn integer(width: usize, value: u8) -> Expr {
    Expr {
        width,
        signed: false,
        op: Op::Const(BigUint::from(value), BigUint::default()),
    }
}

/// Retain a value across a suspension, including the case where a
/// recursive call runs the same statement before this one continues.
fn persistent(plan: &Plan, context: &Context<'_>, process: &mut Process, id: usize) -> Option<()> {
    let Some(frame) = &mut process.frame else {
        return Some(());
    };
    if context
        .active_tasks
        .iter()
        .any(|id| context.recursive_calls.contains(id))
    {
        process.actions.push(Action::Local(frame.locals.len()));
        frame
            .locals
            .push((id, plan.variables[id].path.first()?.clone()));
    } else {
        frame.private.push(id);
    }
    Some(())
}

/// A scratch value live across a call may be shadowed when that call
/// re-enters its caller. Keep its cell in the caller's activation.
pub(super) fn operand(
    plan: &mut Plan,
    context: &Context<'_>,
    process: &mut Process,
    value: &Expr,
    kind: celox_design::ValueKind,
) -> Option<(usize, Expr)> {
    let (id, read) = slot(plan, value, "operand")?;
    plan.variables[id].metadata.value_kind = kind;
    if let Some(frame) = process.frame.as_mut() {
        if tasks::private(context) {
            frame.private.push(id);
            return Some((id, read));
        }
        process.actions.push(Action::Local(frame.locals.len()));
        frame
            .locals
            .push((id, plan.variables[id].path.first()?.clone()));
    }
    Some((id, read))
}

pub(in crate::lowering) fn slot(
    plan: &mut Plan,
    value: &Expr,
    name: &str,
) -> Option<(usize, Expr)> {
    let index = plan.variables.len();
    let width = value.width;
    plan.variables.push(VariableInfo {
        id: SourceVarId(u32::try_from(index).ok()?),
        path: vec![format!("${name}[{index}]")],
        var_kind: VariableKind::Variable,
        signed: value.signed,
        metadata: VariableMetadata {
            width,
            is_4state: true,
            kind: DomainKind::Other,
            type_kind: PortTypeKind::Logic,
            array_dims: Vec::new(),
            value_kind: celox_design::ValueKind::Bits,
        },
        packed_dims: vec![width],
        packed_ranges: vec![(width as i128 - 1, 0)],
        unpacked_ranges: Vec::new(),
    });
    Some((
        index,
        Expr {
            width,
            signed: value.signed,
            op: Op::Read(index),
        },
    ))
}

/// The scheduler observes process handles on each evaluation. A wakeup
/// re-enters the whole predicate, including calls and their side effects.
pub(super) fn wait_request(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    scope: &mut Scope,
    source: &sv::ir::Expr,
) -> Option<()> {
    use celox_design::{HostRequestKind, ProcessOp};
    let inputs = context.wait_dependencies(source)?;
    let site = process.waits.len();
    process.waits.push(
        inputs
            .into_iter()
            .map(|i| (i, CounterKind::Changes))
            .collect(),
    );
    let flush = context.flush_site;
    let mut predicate = |process: &mut Process| {
        let mut test = source.clone();
        let start = process.frame.as_ref()?.requests.len();
        synchronization::request(plan, context, process, ProcessOp::Observe, &[])?;
        requests::stage(plan, context, process, &mut test)?;
        for request in &mut process.frame.as_mut()?.requests[start..] {
            if request.kind == HostRequestKind::Process {
                request.operation |= 0x100;
            }
        }
        context.condition(&test)
    };
    let first = predicate(process)?;
    let branch = process.actions.len();
    process.actions.extend([
        Action::IfFalse(first, branch + 2),
        Action::Jump(0),
        Action::LevelWait(site),
    ]);
    let retry = process.actions.len();
    scope.check_disabled(&mut process.actions);
    let next = predicate(process)?;
    let done = process.actions.len() + 4;
    process.actions.extend([
        Action::IfFalse(next, done - 2),
        Action::Jump(done),
        Action::Pending(site),
        Action::Jump(retry),
    ]);
    if let Some(flush) = flush {
        process.actions.push(Action::Emit(flush, Vec::new()));
    }
    process.actions[branch + 1] = Action::Jump(process.actions.len());
    Some(())
}
