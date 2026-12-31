//! Veryl initial procedures. A generator advances when started or while a
//! procedure is waiting on it. Keep the remaining cycle count in
//! the simulation image, so long waits need a bounded action sequence and
//! resume correctly after a checkpoint.

mod concurrent;

use super::*;
use celox_design::{
    InitialStateData, ProcessKind, ProcessOrigin, RuntimeEventKind, RuntimeEventSite,
    VariableMetadata,
};
use celox_frontend_core::direct::{Action, Process, Request};
use celox_testbench::ClockCount;
use concurrent::Concurrent;
use num_traits::ToPrimitive;
use veryl_analyzer::ir::{
    AssertKind, SystemFunctionCall, SystemFunctionKind, TbMethod, TbMethodCall,
};

fn literal(value: u64, width: usize) -> Expr {
    Expr {
        width,
        signed: false,
        op: Op::Const(value.into(), Default::default()),
    }
}

fn slot_info(index: usize) -> Option<VariableInfo> {
    sized_slot(index, 64)
}

fn sized_slot(index: usize, width: usize) -> Option<VariableInfo> {
    Some(VariableInfo {
        id: SourceVarId(u32::try_from(index).ok()?),
        path: vec![format!("$cycles[{index}]")],
        var_kind: VariableKind::Variable,
        signed: false,
        metadata: VariableMetadata {
            width,
            is_4state: false,
            kind: DomainKind::Other,
            type_kind: PortTypeKind::Bit,
            array_dims: Vec::new(),
            value_kind: celox_design::ValueKind::Bits,
        },
        packed_dims: vec![width],
        packed_ranges: Vec::new(),
        unpacked_ranges: Vec::new(),
    })
}

/// A constant loop that only waits on a clock has no observable iteration
/// boundary. Use the same decision when reserving slots and binding waits.
fn clock_wait(stmt: &ir::ForStatement) -> Option<(&TbMethodCall, u64)> {
    use ir::{ForBound, ForRange};
    let [Statement::TbMethodCall(method)] = stmt.body.as_slice() else {
        return None;
    };
    let TbMethod::ClockNext { count, .. } = &method.method else {
        return None;
    };
    // A dynamic count is sampled on each iteration.
    let cycles = match count {
        Some(expr) => crate::bitaccess::eval_constexpr(expr)?.to_u64()?,
        None => 1,
    };
    let ForRange::Forward {
        start: ForBound::Const(start, _),
        end,
        inclusive,
        step,
    } = &stmt.range
    else {
        return None;
    };
    let end = match end {
        ForBound::Const(n, _) => *n,
        ForBound::Expression(expr) => crate::bitaccess::eval_constexpr(expr)?.to_usize()?,
    };
    if *step == 0 || end >= i32::MAX as usize {
        return None;
    }
    let count = (end + usize::from(*inclusive))
        .saturating_sub(*start)
        .div_ceil(*step);
    let total = cycles.checked_mul(count as u64)?;
    (start.checked_add(count.checked_mul(*step)?)? <= i32::MAX as usize).then_some((method, total))
}

/// Place a loop's counter and sampled bound in the declaring module's
/// segment before its children are assigned offsets.
pub(super) fn reserve_loop_slots(
    module: &Module,
    variables: &mut Vec<VariableInfo>,
) -> Option<std::ops::Range<usize>> {
    fn reserve(
        module: &Module,
        body: &[Statement],
        vars: &mut Vec<VariableInfo>,
        calls: &mut Vec<VarId>,
    ) -> Option<()> {
        for statement in body {
            match statement {
                Statement::For(stmt) if crate::readmem::statically_empty_range(&stmt.range) => (),
                Statement::For(stmt) if clock_wait(stmt).is_none() => {
                    let (first, last) = stmt.range.bounds();
                    let bits = |b: &ir::ForBound| match b {
                        ir::ForBound::Const(..) => Some(64),
                        ir::ForBound::Expression(e) => width(e),
                    };
                    let bits = bits(first)?.max(bits(last)?).max(64);
                    vars.push(sized_slot(vars.len(), bits)?);
                    vars.push(sized_slot(vars.len(), bits)?);
                    if bits > 64 {
                        vars.push(sized_slot(vars.len(), 1)?);
                    }
                    reserve(module, &stmt.body, vars, calls)?;
                }
                Statement::If(stmt) => {
                    reserve(module, &stmt.true_side, vars, calls)?;
                    reserve(module, &stmt.false_side, vars, calls)?;
                }
                Statement::FunctionCall(call) => {
                    if calls.contains(&call.id) {
                        return None;
                    }
                    let function = module.functions.get(&call.id)?;
                    let body = function.get_function(call.index.as_deref().unwrap_or_default())?;
                    calls.push(call.id);
                    reserve(module, &body.statements, vars, calls)?;
                    calls.pop();
                }
                _ => {}
            }
        }
        Some(())
    }
    let start = variables.len();
    for declaration in &module.declarations {
        if let Declaration::Initial(block) = declaration {
            reserve(module, &block.statements, variables, &mut Vec::new())?;
        }
    }
    Some(start..variables.len())
}

// Check a continuation against the elaborated instance, before its slots
// are relocated into the parent. Two instances can have different clocks.
pub(super) struct Bounds<'a> {
    pub comb: &'a [Stmt],
    pub ff: &'a [(usize, Vec<Stmt>)],
    pub diagnostics: &'a mut Vec<crate::FrontendDiagnostic>,
    pub blocks: Option<&'a mut Vec<super::InitialBlock>>,
}

impl Bounds<'_> {
    fn check(&mut self, stmt: &ir::ForStatement, limit: &Expr, body: &[Action]) {
        let mut events = crate::HashSet::default();
        for action in body {
            match action {
                Action::Testbench(Request::Next { clock, .. }) => {
                    events.insert(*clock);
                }
                Action::Testbench(Request::Reset { clock, signal, .. }) => {
                    events.extend([*clock, *signal]);
                }
                _ => (),
            }
        }
        if events.is_empty() {
            return;
        }
        // Propagate changes across port connections and combinational logic.
        let propagate = |changed: &mut crate::HashSet<usize>| {
            loop {
                let before = changed.len();
                for driver in self.comb {
                    let mut depends = false;
                    driver.visit(&mut |id| depends |= changed.contains(&id), &mut |_| {});
                    if depends {
                        driver.visit(&mut |_| {}, &mut |id| {
                            changed.insert(id);
                        });
                    }
                }
                if changed.len() == before {
                    break;
                }
            }
        };
        propagate(&mut events);
        let mut written = crate::HashSet::default();
        for (event, updates) in self.ff {
            if events.contains(event) {
                for update in updates {
                    update.visit(&mut |_| {}, &mut |id| {
                        written.insert(id);
                    });
                }
            }
        }
        propagate(&mut written);
        let mut conflict = false;
        limit.reads(&mut |id| conflict |= written.contains(&id));
        if conflict {
            self.diagnostics.push(crate::FrontendDiagnostic::time_advancing_for_bound(&stmt.token,
                "the loop body advances an event that may update state read by the continuation bound"));
        }
    }
}

pub(super) fn lower(
    adapter: &Adapter<'_>,
    mode: Mode,
    reserved: std::ops::Range<usize>,
    initial: &mut Vec<InitialStateValue<usize>>,
    processes: &mut Vec<Process>,
    sites: &mut Vec<RuntimeEventSite>,
    bounds: Bounds<'_>,
) -> Option<Vec<VariableInfo>> {
    // The untimed host initializes local RAMs when each simulator starts.
    // Hierarchical writes remain in the callable, in statement order.
    if mode == Mode::Rtl {
        for decl in &adapter.module.declarations {
            let Declaration::Initial(block) = decl else {
                continue;
            };
            if !block
                .statements
                .iter()
                .any(crate::module::has_initial_memory_effect)
            {
                continue;
            }
            let mut context = veryl_analyzer::Context::default();
            context.variables = adapter.module.variables.clone();
            for statement in &block.statements {
                crate::module::visit_initial_statement(
                    statement,
                    &mut context,
                    &mut |filename, output, ctx| {
                        if let ir::SystemFunctionOutput::Local(destinations) = output {
                            let (var, load) = crate::module::readmem_load(
                                adapter.module,
                                filename,
                                destinations,
                                16,
                                |dst| dst.index.eval_value(ctx),
                            )?;
                            initial.push(InitialStateValue {
                                address: adapter.ids[&var],
                                data: InitialStateData::MemoryFile(load),
                            });
                        }
                        Ok(())
                    },
                )
                .ok()?;
            }
        }
    }
    let periods = crate::schedule::configured_clock_periods(adapter.module).ok()?;
    let signals: HashMap<_, _> = adapter
        .module
        .variables
        .iter()
        .filter_map(|(id, v)| {
            let [name] = v.path.0.as_slice() else {
                return None;
            };
            Some((*name, adapter.ids[id]))
        })
        .collect();
    for name in periods.keys() {
        let address = *signals.get(name)?;
        initial.push(InitialStateValue {
            address,
            data: InitialStateData::Packed {
                value: Default::default(),
                mask: Default::default(),
                written_mask: 1u8.into(),
            },
        });
    }
    let mut slots = Vec::new();
    let mut builder = Builder {
        bounds,
        scopes: Vec::new(),
        adapter,
        mode,
        signals: &signals,
        periods: &periods,
        slots: &mut slots,
        reserved,
        counter: None,
        concurrent: None,
        breaks: None,
        actions: Vec::new(),
        sites,
    };
    let mut blocks = adapter
        .module
        .declarations
        .iter()
        .filter_map(|d| match d {
            Declaration::Initial(block) => Some(&block.statements),
            _ => None,
        })
        .peekable();
    if mode == Mode::Rtl {
        for (source, block) in blocks.enumerate() {
            builder.body(block)?;
            if let Some(blocks) = &mut builder.bounds.blocks {
                blocks.push(super::InitialBlock {
                    source,
                    statements: builder.scopes.pop()?,
                });
            }
            processes.push(builder.process(ProcessKind::Callable)?);
        }
        return builder.reserved.is_empty().then_some(slots);
    }
    for declaration in &adapter.module.declarations {
        if let Declaration::Final(block) = declaration {
            builder.body(&block.statements)?;
            processes.push(builder.process(ProcessKind::Final)?);
        }
    }
    let Some(first) = blocks.next() else {
        return Some(slots);
    };
    if blocks.peek().is_none() {
        builder.body(first)?;
    } else {
        builder.concurrent = Some(Concurrent::new(builder.slot()?));
        for block in std::iter::once(first).chain(blocks) {
            builder.concurrent_block(block)?;
        }
        builder.concurrent.take()?.finish(&mut builder.actions);
    }
    processes.push(builder.process(ProcessKind::Regular)?);
    Some(slots)
}

struct Builder<'a> {
    bounds: Bounds<'a>,
    scopes: Vec<Vec<super::StatementBinding>>,
    mode: Mode,
    adapter: &'a Adapter<'a>,
    signals: &'a HashMap<StrId, usize>,
    periods: &'a HashMap<StrId, u64>,
    slots: &'a mut Vec<VariableInfo>,
    reserved: std::ops::Range<usize>,
    counter: Option<usize>,
    concurrent: Option<Concurrent>,
    breaks: Option<Vec<usize>>,
    actions: Vec<Action>,
    sites: &'a mut Vec<RuntimeEventSite>,
}

impl Builder<'_> {
    fn process(&mut self, kind: ProcessKind) -> Option<Process> {
        u16::try_from(self.actions.len()).ok()?;
        Some(Process {
            sv_index: None,
            deadline: None,
            assertion: false,
            program: None,
            actions: std::mem::take(&mut self.actions),
            kind,
            origin: ProcessOrigin {
                construct: if kind == ProcessKind::Final {
                    "final"
                } else {
                    "initial"
                }
                .to_owned(),
                location: None,
                scope: Some(self.adapter.module.name.to_string()),
            },
            frame: None,
            repeats: false,
            arms_before_initial: false,
            waits: Vec::new(),
        })
    }

    fn settle_before_read(&mut self, expr: &Expr) {
        if self.mode == Mode::Rtl {
            let mut reads = false;
            expr.reads(&mut |_| reads = true);
            if reads {
                self.actions.push(Action::Testbench(Request::Settle));
            }
        }
    }

    // An expression in a testbench can call an automatic function. Run
    // its local stores after settling inputs and before reading its return
    // slot. Nonlocal writes need separate dirty notifications at the host.
    fn with_calls<T>(
        &mut self,
        lower: impl FnOnce(&Adapter<'_>, &mut Effects<'_>) -> Option<T>,
    ) -> Option<T> {
        let mut effects = Effects {
            active: &mut Calls::default(),
            before: Vec::new(),
        };
        let result = lower(self.adapter, &mut effects)?;
        if !effects.before.is_empty() {
            let calls = Stmt::Block(effects.before);
            let mut writes = std::collections::BTreeSet::new();
            calls.visit(&mut |_| {}, &mut |i| {
                if !self.adapter.ids.iter().any(|(id, &slot)| {
                    i == slot
                        && self.adapter.module.variables[id].affiliation == Affiliation::Function
                }) {
                    writes.insert(i);
                }
            });
            if self.mode != Mode::Rtl {
                return None;
            }
            self.actions.push(Action::Testbench(Request::Settle));
            self.actions.push(Action::Execute(calls));
            self.actions.extend(
                writes
                    .into_iter()
                    .map(|i| Action::Testbench(Request::Written(i))),
            );
        }
        Some(result)
    }

    fn body(&mut self, body: &[Statement]) -> Option<()> {
        if self.bounds.blocks.is_some() {
            self.scopes.push(Vec::with_capacity(body.len()));
        }
        for (index, statement) in body.iter().enumerate() {
            if let Some(nodes) = self.scopes.last_mut() {
                nodes.push(super::StatementBinding {
                    source: index,
                    children: Vec::new(),
                    resume_pc: None,
                    frame: None,
                    folded: None,
                });
            }
            match statement {
                Statement::Assign(assign) => {
                    let stmt = self.with_calls(|adapter, effects| {
                        adapter.assignment_with(assign, Some(effects))
                    })?;
                    if self.mode == Mode::Rtl {
                        let mut reads = false;
                        let mut writes = Vec::new();
                        stmt.visit(&mut |_| reads = true, &mut |dst| writes.push(dst));
                        if reads {
                            self.actions.push(Action::Testbench(Request::Settle));
                        }
                        self.actions.push(Action::Execute(stmt));
                        // Hierarchical assignments have no local destinations.
                        // Notify the host using the resolved instance slots.
                        writes.dedup();
                        for signal in writes {
                            self.actions
                                .push(Action::Testbench(Request::Written(signal)));
                        }
                    } else {
                        self.actions.push(Action::Execute(stmt));
                        // A following assertion may read a combinational output
                        // of the design just driven by this procedure.
                        self.actions.push(Action::Delay(0));
                    }
                }
                Statement::If(branch) => {
                    let test = self.with_calls(|adapter, effects| {
                        adapter.value(&branch.cond, None, Some(effects))
                    })?;
                    self.settle_before_read(&test);
                    let guard = self.actions.len();
                    self.actions.push(Action::Jump(0));
                    self.body(&branch.true_side)?;
                    let end = self.actions.len();
                    self.actions.push(Action::Jump(0));
                    self.actions[guard] = Action::IfFalse(test, self.actions.len());
                    self.body(&branch.false_side)?;
                    self.actions[end] = Action::Jump(self.actions.len());
                }
                Statement::For(stmt) if crate::readmem::statically_empty_range(&stmt.range) => (),
                Statement::For(stmt) if self.mode == Mode::Rtl => self.for_loop(stmt)?,
                Statement::Break => {
                    self.breaks.as_mut()?.push(self.actions.len());
                    self.actions.push(Action::Jump(0));
                }
                Statement::FunctionCall(call) if self.mode == Mode::Rtl => self.helper(call)?,
                Statement::TbMethodCall(method) => self.wait(method)?,
                Statement::SystemFunctionCall(call) => self.event(call)?,
                Statement::Null => (),
                _ => return None,
            }
        }
        if self.scopes.len() > 1 {
            let body = self.scopes.pop()?;
            self.scopes.last_mut()?.last_mut()?.children.push(body);
        }
        Some(())
    }

    // A helper can suspend at a clock or resource request. Expand the
    // body into this continuation and preserve its automatic variables
    // across the host's switches between concurrent initial blocks.
    fn helper(&mut self, call: &ir::FunctionCall) -> Option<()> {
        let adapter = self.adapter;
        let function = adapter.module.functions.get(&call.id)?;
        let body = function.get_function(call.index.as_deref().unwrap_or_default())?;
        let mut calls = Calls::default();
        let mut input = adapter.call_inputs(call, &mut calls)?;
        let name = function.name.to_string();
        let fresh: Vec<_> = adapter
            .variables
            .iter()
            .enumerate()
            .filter_map(|(i, v)| {
                (matches!(v.var_kind, VariableKind::Variable | VariableKind::Output)
                    && matches!(v.path.as_slice(),[..,owner,_] if *owner==name))
                .then_some(i)
            })
            .collect();
        adapter.clear_locals(&fresh, &mut input);
        self.actions.push(Action::Testbench(Request::Settle));
        self.actions.push(Action::Execute(Stmt::Call(input)));
        let outer = self.breaks.take();
        self.body(&body.statements)?;
        self.breaks = outer;
        for (path, actual) in &call.outputs {
            let id = *body.arg_map.get(path)?;
            let mut output = Vec::new();
            adapter.copy_out(id, actual, &fresh, &mut calls, &mut output)?;
            let block = Stmt::Call(output);
            let mut writes = std::collections::BTreeSet::new();
            block.visit(&mut |_| {}, &mut |i| {
                writes.insert(i);
            });
            self.actions.push(Action::Execute(block));
            self.actions.extend(
                writes
                    .into_iter()
                    .map(|i| Action::Testbench(Request::Written(i))),
            );
        }
        Some(())
    }

    // Save each endpoint before evaluating the next one. Either expression
    // can call a helper or read a combinational output.
    fn capture_bound(&mut self, bound: &ir::ForBound, slot: usize, bits: usize) -> Option<Expr> {
        let mut expr = match bound {
            ir::ForBound::Const(n, signed) => {
                let mut value = literal(*n as u64, bits);
                value.signed = *signed;
                value
            }
            ir::ForBound::Expression(e) => {
                let value = self.with_calls(|a, effects| a.value(e, None, Some(effects)))?;
                self.settle_before_read(&value);
                let signed = expression_signed(e);
                let value = unary(UnaryOp::ToTwoState, value, signed);
                unary(UnaryOp::Ident, value, signed)
            }
        };
        expr.width = bits;
        let signed = expr.signed;
        self.actions.push(Action::Assign(slot, expr));
        Some(Expr {
            width: bits,
            signed,
            op: Op::Read(slot),
        })
    }

    // A wait can suspend the body. The sampled limit and the induction
    // variable live in the image and survive switches between processes.
    fn for_loop(&mut self, stmt: &ir::ForStatement) -> Option<()> {
        use ir::{ForBound, ForRange};
        let index = *self.adapter.ids.get(&stmt.var_id)?;
        let variable = &self.adapter.variables[index];
        if variable.width != 32 || !variable.signed {
            return None;
        }
        if let Some((method, total)) = clock_wait(stmt) {
            if let Some(nodes) = self.scopes.last_mut() {
                nodes.last_mut()?.folded = Some(total);
            }
            if total != 0 {
                self.wait(method)?;
                let Action::Testbench(Request::Next { cycles, .. }) = self.actions.last_mut()?
                else {
                    return None;
                };
                *cycles = ClockCount::Static(total);
            }
            return Some(());
        }
        let (inclusive, step, op) = match &stmt.range {
            ForRange::Forward {
                inclusive, step, ..
            } => (*inclusive, *step, BinaryOp::Add),
            ForRange::Reverse {
                inclusive, step, ..
            } => (*inclusive, *step, BinaryOp::Sub),
            ForRange::Stepped {
                inclusive,
                op,
                step,
                ..
            } => {
                let op = match op {
                    ir::Op::Mul => BinaryOp::Mul,
                    ir::Op::BitOr => BinaryOp::Or,
                    ir::Op::BitXor => BinaryOp::Xor,
                    ir::Op::LogicShiftL | ir::Op::ArithShiftL => BinaryOp::Shl,
                    _ => return None,
                };
                (*inclusive, *step, op)
            }
        };
        let reverse = op == BinaryOp::Sub;
        let (start, end) = stmt.range.bounds();
        let counter = self.slot()?;
        let bound = self.slot()?;
        let bits = self.adapter.variables[counter].width;
        let first = self.capture_bound(start, if reverse { bound } else { counter }, bits)?;
        let start_capture = self.actions.len() - 1;
        let last = self.capture_bound(end, if reverse { counter } else { bound }, bits)?;
        let (limit, limit_expr, capture) = if reverse {
            (first.clone(), start, start_capture)
        } else {
            (last.clone(), end, self.actions.len() - 1)
        };
        let cmp = match (inclusive, limit.signed) {
            (true, true) => BinaryOp::LeS,
            (true, false) => BinaryOp::LeU,
            (false, true) => BinaryOp::LtS,
            (false, false) => BinaryOp::LtU,
        };
        // Empty ranges need no representable induction variable.
        let initial_check = self.actions.len();
        self.actions.push(Action::Jump(0));
        let nonempty = binary(cmp, first.clone(), last.clone(), 1);
        let mut singleton = None;
        let single = if bits > 64 {
            let id = self.slot()?;
            if self.bounds.blocks.is_some() {
                singleton = Some(self.adapter.variables[id].id);
            }
            let equal = binary(BinaryOp::Eq, first.clone(), last.clone(), 1);
            let wide = binary(BinaryOp::GtU, first.clone(), literal(u64::MAX, bits), 1);
            self.actions
                .push(Action::Assign(id, binary(BinaryOp::And, equal, wide, 1)));
            Some(Expr {
                width: 1,
                signed: false,
                op: Op::Read(id),
            })
        } else {
            None
        };
        let overflows = |value: Expr, extra: bool| {
            let max = literal(i32::MAX as u64 + u64::from(extra), bits);
            if value.signed {
                let min = Expr {
                    width: bits,
                    signed: true,
                    op: Op::Const(
                        (num_bigint::BigUint::from(1u8) << bits)
                            - (num_bigint::BigUint::from(1u8) << 31usize),
                        Default::default(),
                    ),
                };
                let too_low = binary(BinaryOp::LtS, value.clone(), min, 1);
                let too_high = binary(BinaryOp::GtS, value, max, 1);
                binary(BinaryOp::Or, too_low, too_high, 1)
            } else {
                binary(BinaryOp::GtU, value, max, 1)
            }
        };
        let invalid = binary(
            BinaryOp::Or,
            overflows(first.clone(), false),
            overflows(last.clone(), !inclusive),
            1,
        );
        let invalid = if let Some(single) = &single {
            binary(
                BinaryOp::And,
                invalid,
                binary(BinaryOp::Xor, single.clone(), literal(1, 1), 1),
                1,
            )
        } else {
            invalid
        };
        self.actions
            .push(Action::IfFalse(invalid, self.actions.len() + 2));
        self.actions
            .push(Action::Testbench(Request::NonProgressingLoop));
        if reverse && !inclusive {
            self.actions.push(Action::Assign(
                counter,
                binary(BinaryOp::Sub, last, literal(1, bits), bits),
            ));
        }
        let current = Expr {
            width: 32,
            signed: true,
            op: Op::Select(
                Box::new(Expr {
                    width: bits,
                    signed: false,
                    op: Op::Read(counter),
                }),
                0,
            ),
        };
        let body = self.actions.len();
        self.actions.push(Action::Assign(index, current.clone()));
        self.actions
            .push(Action::Testbench(Request::Written(index)));
        let outer = self.breaks.replace(Vec::new());
        let begin = self.actions.len();
        if let Some(nodes) = self.scopes.last_mut() {
            nodes.last_mut()?.frame = Some(super::LoopFrame {
                current: self.adapter.variables[counter].id,
                limit: self.adapter.variables[bound].id,
                singleton,
            });
        }
        self.body(&stmt.body)?;
        if matches!(limit_expr, ForBound::Expression(_))
            && let Action::Assign(_, limit) = &self.actions[capture]
        {
            self.bounds.check(stmt, limit, &self.actions[begin..]);
        }
        // Check for wrap and zero progress before the continuation test,
        // including after the last iteration of a singleton range.
        let step = if op == BinaryOp::Shl {
            step.min(32)
        } else {
            step
        };
        let mut next = binary(op, current.clone(), literal(step as u32 as u64, 32), 32);
        next.signed = true;
        let progress = binary(
            if reverse {
                BinaryOp::LtS
            } else {
                BinaryOp::GtS
            },
            next.clone(),
            current,
            1,
        );
        self.actions
            .push(Action::IfFalse(progress, self.actions.len() + 2));
        self.actions.push(Action::Jump(self.actions.len() + 2));
        self.actions
            .push(Action::Testbench(Request::NonProgressingLoop));
        let mut extended = unary(UnaryOp::Ident, next, true);
        extended.width = bits;
        self.actions.push(Action::Assign(counter, extended));
        let current = Expr {
            width: bits,
            signed: true,
            op: Op::Read(counter),
        };
        let cont = if reverse {
            binary(
                if limit.signed {
                    BinaryOp::GeS
                } else {
                    BinaryOp::GeU
                },
                current,
                limit,
                1,
            )
        } else {
            binary(cmp, current, limit, 1)
        };
        let cont = if let Some(single) = single {
            binary(
                BinaryOp::And,
                cont,
                binary(BinaryOp::Xor, single, literal(1, 1), 1),
                1,
            )
        } else {
            cont
        };
        self.actions
            .push(Action::IfFalse(cont, self.actions.len() + 2));
        self.actions.push(Action::Jump(body));
        let exit = self.actions.len();
        self.actions[initial_check] = Action::IfFalse(nonempty, exit);
        for site in std::mem::replace(&mut self.breaks, outer)? {
            self.actions[site] = Action::Jump(exit);
        }
        Some(())
    }

    fn slot(&mut self) -> Option<usize> {
        if self.mode == Mode::Rtl {
            return self.reserved.next();
        }
        let index = self.adapter.variables.len() + self.slots.len();
        self.slots.push(slot_info(index)?);
        Some(index)
    }

    fn resource(&mut self, call: &TbMethodCall) -> Option<()> {
        use celox_frontend_core::direct::{ResourceCall, ResourceMethod};
        let ret = match call.ret.as_deref() {
            Some(dst) => Some(self.adapter.testbench_target(dst)?),
            None => None,
        };
        let method = match &call.method {
            TbMethod::Queue {
                op,
                value,
                width,
                signed,
                four_state,
                capacity,
            } => {
                let value = match value {
                    Some(expr) => Some(self.adapter.expression(
                        expr,
                        Some(ValueContext {
                            width: *width as usize,
                            signed: expression_signed(expr),
                        }),
                    )?),
                    None => None,
                };
                ResourceMethod::Queue {
                    op: crate::testbench::queue_op(*op),
                    value,
                    width: *width,
                    signed: *signed,
                    four_state: *four_state,
                    capacity: *capacity,
                }
            }
            TbMethod::RandomSeed { value } => {
                ResourceMethod::RandomSeed(self.adapter.expression(value, None)?)
            }
            TbMethod::RandomGet { width, signed } => ResourceMethod::RandomGet {
                width: *width,
                signed: *signed,
                range: None,
            },
            TbMethod::RandomGetRange {
                min,
                max,
                width,
                signed,
            } => ResourceMethod::RandomGet {
                width: *width,
                signed: *signed,
                range: Some((
                    self.adapter.expression(min, None)?,
                    self.adapter.expression(max, None)?,
                )),
            },
            TbMethod::RuntimeArg { name, op } => {
                use veryl_analyzer::ir::RuntimeArgOp;
                let (default, string) = match op {
                    RuntimeArgOp::Exists => (None, false),
                    RuntimeArgOp::GetString { default } => {
                        (Some(self.adapter.expression(default, None)?), true)
                    }
                    RuntimeArgOp::GetInt { default } => {
                        (Some(self.adapter.expression(default, None)?), false)
                    }
                };
                ResourceMethod::RuntimeArg {
                    name: self.adapter.expression(name, None)?,
                    default,
                    string,
                }
            }
            TbMethod::RandomGetSeed => ResourceMethod::RandomGetSeed,
            _ => return None,
        };
        let handle = veryl_parser::resource_table::get_str_value(call.inst)?;
        self.actions
            .push(Action::Testbench(Request::Resource(Box::new(
                ResourceCall {
                    handle,
                    method,
                    ret,
                },
            ))));
        Some(())
    }

    fn wait(&mut self, call: &TbMethodCall) -> Option<()> {
        self.emit_method(call)?;
        if matches!(
            call.method,
            TbMethod::ClockNext { .. } | TbMethod::ResetAssert { .. }
        ) && let Some(nodes) = self.scopes.last_mut()
        {
            nodes.last_mut()?.resume_pc = Some(self.actions.len());
        }
        Some(())
    }

    fn clock_count(&mut self, expr: &Option<Expression>, default: u64) -> Option<ClockCount<Expr>> {
        let Some(expr) = expr else {
            return Some(ClockCount::Static(default));
        };
        if let Some(value) = crate::bitaccess::eval_constexpr(expr).and_then(|v| v.to_u64()) {
            return Some(ClockCount::Static(value));
        }
        if self.mode != Mode::Rtl {
            return None;
        }
        let value = self.with_calls(|adapter, effects| adapter.value(expr, None, Some(effects)))?;
        self.settle_before_read(&value);
        Some(ClockCount::Dynamic(value))
    }

    fn emit_method(&mut self, call: &TbMethodCall) -> Option<()> {
        let (name, cycles, period, release) = match &call.method {
            TbMethod::ClockNext { count: n, period } => {
                let period = match period {
                    Some(expr) => crate::bitaccess::eval_constexpr(expr)?.to_u64()?,
                    None => *self.periods.get(&call.inst).unwrap_or(&2),
                };
                (call.inst, self.clock_count(n, 1)?, period, None)
            }
            TbMethod::ClockStart { max_cycles, period } if self.mode == Mode::Rtl => {
                let period = match period {
                    Some(expr) => crate::bitaccess::eval_constexpr(expr)?.to_u64()?,
                    None => *self.periods.get(&call.inst).unwrap_or(&2),
                };
                let limit = if let Some(expr) = max_cycles {
                    let value = self
                        .with_calls(|adapter, effects| adapter.value(expr, None, Some(effects)))?;
                    self.settle_before_read(&value);
                    Some(value)
                } else {
                    None
                };
                self.actions.push(Action::Testbench(Request::Start {
                    name: veryl_parser::resource_table::get_str_value(call.inst)?,
                    clock: *self.signals.get(&call.inst)?,
                    limit,
                    period: period.max(2),
                }));
                return Some(());
            }
            TbMethod::ResetAssert { clock, duration } => {
                let signal = *self.signals.get(&call.inst)?;
                let low = matches!(
                    self.adapter.variables[signal].type_kind,
                    PortTypeKind::ResetAsyncLow | PortTypeKind::ResetSyncLow
                );
                let cycles = self.clock_count(duration, 3)?;
                let period = *self.periods.get(clock).unwrap_or(&2);
                if self.mode == Mode::Rtl {
                    self.actions.push(Action::Testbench(Request::Reset {
                        signal,
                        clock: *self.signals.get(clock)?,
                        cycles,
                        period,
                        low,
                    }));
                    return Some(());
                }
                self.actions
                    .push(Action::Assign(signal, literal(u64::from(!low), 1)));
                let release = Action::Assign(signal, literal(u64::from(low), 1));
                (*clock, cycles, period, Some(release))
            }
            _ if self.mode == Mode::Rtl => return self.resource(call),
            _ => return None,
        };
        let signal = *self.signals.get(&name)?;
        let period = period.max(2);
        if self.mode == Mode::Rtl {
            self.actions.push(Action::Testbench(Request::Next {
                clock: signal,
                cycles,
                period,
            }));
            return Some(());
        }
        let ClockCount::Static(cycles) = cycles else {
            return None;
        };
        let cycles = if release.is_some() {
            cycles.max(1)
        } else {
            cycles
        };
        if cycles == 0 {
            return Some(());
        }
        if self.concurrent.is_some() {
            return self.concurrent_wait(signal, period, cycles, release);
        }
        let repeat = if cycles > 1 {
            let index = match self.counter {
                Some(index) => index,
                None => {
                    let index = self.slot()?;
                    self.counter = Some(index);
                    index
                }
            };
            self.actions
                .push(Action::Assign(index, literal(cycles, 64)));
            Some((index, self.actions.len()))
        } else {
            None
        };
        // Let concurrent stimulus and reset drives settle before the edge.
        self.actions.extend([
            Action::Delay(0),
            Action::Assign(signal, literal(1, 1)),
            Action::Delay(period.div_ceil(2)),
            Action::Assign(signal, literal(0, 1)),
            Action::Delay(period / 2),
        ]);
        if let Some((index, start)) = repeat {
            let left = Expr {
                width: 64,
                signed: false,
                op: Op::Read(index),
            };
            let next = binary(BinaryOp::Sub, left.clone(), literal(1, 64), 64);
            self.actions.push(Action::Assign(index, next));
            self.actions
                .push(Action::IfFalse(left, self.actions.len() + 2));
            self.actions.push(Action::Jump(start));
        }
        if let Some(release) = release {
            self.actions.push(release);
            self.actions.push(Action::Delay(0));
        }
        Some(())
    }

    fn readmem(
        &mut self,
        filename: &ir::SystemFunctionInput,
        output: &ir::SystemFunctionOutput,
    ) -> Option<()> {
        if matches!(output, ir::SystemFunctionOutput::Local(_)) && self.mode == Mode::Rtl {
            return Some(());
        }
        let (slot, value) = self.adapter.memory_value(filename, output, self.sites)?;
        self.actions
            .push(Action::Execute(Stmt::Assign(slot, value)));
        self.actions.push(if self.mode == Mode::Rtl {
            Action::Testbench(Request::Written(slot))
        } else {
            Action::Delay(0)
        });
        Some(())
    }

    fn event(&mut self, call: &SystemFunctionCall) -> Option<()> {
        use SystemFunctionKind as S;
        let (kind, args) = match &call.kind {
            S::Readmemh(filename, output) => return self.readmem(filename, output),
            S::Assert { kind, args, .. } => (*kind, args.as_slice()),
            S::Display(args) | S::Write(args) => (AssertKind::Continue, args.as_slice()),
            S::Finish if self.mode == Mode::Rtl => {
                self.actions.push(Action::Testbench(Request::Finish));
                return Some(());
            }
            S::Finish => (AssertKind::Continue, &[][..]),
            _ => return None,
        };
        let mut site = crate::testbench::runtime_event_site_for_assert(&kind, args);
        site.kind = match call.kind {
            S::Display(_) => RuntimeEventKind::Display,
            S::Write(_) => RuntimeEventKind::Write,
            S::Finish => RuntimeEventKind::Finish,
            _ => site.kind,
        };
        let mut values = Vec::with_capacity(site.arg_widths.len());
        for (i, arg) in args
            .iter()
            .skip(usize::from(site.template.is_some()))
            .enumerate()
        {
            let value = self.adapter.expression(&arg.0, None)?;
            site.arg_widths[i] = value.width;
            values.push(value);
        }
        site.arg_is_handle.clone_from(&site.arg_is_string);
        let index = self.sites.len();
        if self.mode == Mode::Rtl {
            let request = if let S::Assert { cond, .. } = &call.kind {
                let value = self
                    .with_calls(|adapter, effects| adapter.value(&cond.0, None, Some(effects)))?;
                self.settle_before_read(&value);
                Request::Assert {
                    site: index,
                    args: values,
                    value,
                    keep_going: matches!(kind, AssertKind::Continue),
                    location: crate::testbench::extract_source_location(&call.comptime.token)
                        .map(|l| (l.file, l.line, l.column)),
                }
            } else {
                Request::Display {
                    site: index,
                    args: values,
                }
            };
            self.actions.push(Action::Testbench(request));
        } else {
            if let S::Assert { cond, .. } = &call.kind {
                let test = self.adapter.expression(&cond.0, None)?;
                let pc = self.actions.len();
                self.actions.push(Action::IfFalse(test, pc + 2));
                self.actions.push(Action::Jump(pc + 3));
            }
            site.scope = Some(self.adapter.module.name.to_string());
            self.actions.push(Action::Emit(index, values));
        }
        self.sites.push(site);
        Some(())
    }
}
