//! Veryl initial procedures. A clock generator advances only while an
//! initial procedure is waiting on it. Keep the remaining cycle count in
//! the simulation image, so long waits need a bounded action sequence and
//! resume correctly after a checkpoint.

mod concurrent;

use super::*;
use celox_design::{
    InitialStateData, ProcessKind, ProcessOrigin, RuntimeEventKind, RuntimeEventSite,
    VariableMetadata,
};
use celox_frontend_core::direct::{Action, Process, Request};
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
    Some(VariableInfo {
        id: SourceVarId(u32::try_from(index).ok()?),
        path: vec![format!("$cycles[{index}]")],
        var_kind: VariableKind::Variable,
        signed: false,
        metadata: VariableMetadata {
            width: 64,
            is_4state: false,
            kind: DomainKind::Other,
            type_kind: PortTypeKind::Bit,
            array_dims: Vec::new(),
            value_kind: celox_design::ValueKind::Bits,
        },
        packed_dims: vec![64],
        packed_ranges: Vec::new(),
        unpacked_ranges: Vec::new(),
    })
}

/// A constant loop that only waits on a clock has no observable iteration
/// boundary. Use the same decision when reserving slots and binding waits.
fn clock_wait(stmt: &ir::ForStatement) -> Option<(&TbMethodCall, usize)> {
    use ir::{ForBound, ForRange};
    let [Statement::TbMethodCall(method)] = stmt.body.as_slice() else {
        return None;
    };
    if !matches!(method.method, TbMethod::ClockNext { .. }) {
        return None;
    }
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
    (start.checked_add(count.checked_mul(*step)?)? <= i32::MAX as usize).then_some((method, count))
}

/// Place a loop's counter and sampled bound in the declaring module's
/// segment before its children are assigned offsets.
pub(super) fn reserve_loop_slots(
    module: &Module,
    variables: &mut Vec<VariableInfo>,
) -> Option<std::ops::Range<usize>> {
    fn reserve(body: &[Statement], vars: &mut Vec<VariableInfo>) -> Option<()> {
        for statement in body {
            match statement {
                Statement::For(stmt) if clock_wait(stmt).is_none() => {
                    vars.push(slot_info(vars.len())?);
                    vars.push(slot_info(vars.len())?);
                    reserve(&stmt.body, vars)?;
                }
                Statement::If(stmt) => {
                    reserve(&stmt.true_side, vars)?;
                    reserve(&stmt.false_side, vars)?;
                }
                _ => {}
            }
        }
        Some(())
    }
    let start = variables.len();
    for declaration in &module.declarations {
        if let Declaration::Initial(block) = declaration {
            reserve(&block.statements, variables)?;
        }
    }
    Some(start..variables.len())
}

pub(super) fn lower(
    adapter: &Adapter<'_>,
    mode: Mode,
    reserved: std::ops::Range<usize>,
    initial: &mut Vec<InitialStateValue<usize>>,
    processes: &mut Vec<Process>,
    sites: &mut Vec<RuntimeEventSite>,
) -> Option<Vec<VariableInfo>> {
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
        for block in blocks {
            builder.body(block)?;
            processes.push(builder.process(ProcessKind::Callable)?);
        }
        return builder.reserved.is_empty().then_some(slots);
    }
    let first = blocks.next()?;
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
                construct: "initial".to_owned(),
                location: None,
                scope: Some(self.adapter.module.name.to_string()),
            },
            frame: None,
            repeats: false,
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
            let mut local = true;
            let calls = Stmt::Block(effects.before);
            calls.visit(&mut |_| {}, &mut |i| {
                local &= self.adapter.ids.iter().any(|(id, &slot)| {
                    i == slot
                        && self.adapter.module.variables[id].affiliation == Affiliation::Function
                });
            });
            if !local || self.mode != Mode::Rtl {
                return None;
            }
            self.actions.push(Action::Testbench(Request::Settle));
            self.actions.push(Action::Execute(calls));
        }
        Some(result)
    }

    fn body(&mut self, body: &[Statement]) -> Option<()> {
        for statement in body {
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
                    let test = self.adapter.expression(&branch.cond, None)?;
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
                Statement::For(stmt) if self.mode == Mode::Rtl => self.for_loop(stmt)?,
                Statement::Break => {
                    self.breaks.as_mut()?.push(self.actions.len());
                    self.actions.push(Action::Jump(0));
                }
                Statement::TbMethodCall(method) => self.wait(method)?,
                Statement::SystemFunctionCall(call) => self.event(call)?,
                Statement::Null => (),
                _ => return None,
            }
        }
        Some(())
    }

    /// A host wait can suspend inside a loop. Keep both the counter and
    /// sampled upper bound in the process image across resumptions.
    fn for_loop(&mut self, stmt: &ir::ForStatement) -> Option<()> {
        use ir::{ForBound, ForRange};
        let ForRange::Forward {
            start: ForBound::Const(start, _),
            end,
            inclusive,
            step,
        } = &stmt.range
        else {
            return None;
        };
        let index = *self.adapter.ids.get(&stmt.var_id)?;
        let variable = &self.adapter.variables[index];
        if variable.width != 32
            || !variable.signed
            || *start > i32::MAX as usize
            || *step == 0
            || *step > i32::MAX as usize
        {
            return None;
        }
        if let Some((method, iterations)) = clock_wait(stmt) {
            if iterations != 0 {
                self.wait(method)?;
                let Action::Testbench(Request::Next { cycles, .. }) = self.actions.last_mut()?
                else {
                    return None;
                };
                *cycles = cycles.checked_mul(iterations as u64)?;
            }
            return Some(());
        }
        let max = i32::MAX as u64;
        let limit = match end {
            ForBound::Const(end, _) if *end <= max as usize => literal(*end as u64, 64),
            ForBound::Expression(end) => {
                let value = self.adapter.expression(end, None)?;
                if value.width > 32 {
                    return None;
                }
                self.settle_before_read(&value);
                let signed = expression_signed(end);
                let value = unary(UnaryOp::ToTwoState, value, signed);
                Expr {
                    width: 64,
                    signed,
                    op: Op::Unary(UnaryOp::Ident, Box::new(value)),
                }
            }
            _ => return None,
        };
        let counter = self.slot()?;
        let bound = self.slot()?;
        let current = Expr {
            width: 64,
            signed: false,
            op: Op::Read(counter),
        };
        let upper = Expr {
            width: 64,
            signed: limit.signed,
            op: Op::Read(bound),
        };
        self.actions.push(Action::Assign(bound, limit));
        self.actions
            .push(Action::Assign(counter, literal(*start as u64, 64)));
        // Preserve the existing error for unsigned endpoints outside int.
        let overflow = binary(
            BinaryOp::GtS,
            upper.clone(),
            literal(max + u64::from(!*inclusive), 64),
            1,
        );
        self.actions
            .push(Action::IfFalse(overflow, self.actions.len() + 2));
        self.actions
            .push(Action::Testbench(Request::NonProgressingLoop));
        let check = self.actions.len();
        self.actions.push(Action::Jump(0));
        self.actions.push(Action::Assign(index, current.clone()));
        self.actions
            .push(Action::Testbench(Request::Written(index)));
        let outer = self.breaks.replace(Vec::new());
        self.body(&stmt.body)?;
        let next = binary(
            BinaryOp::Add,
            current.clone(),
            literal(*step as u64, 64),
            64,
        );
        self.actions.push(Action::Assign(counter, next));
        let overflow = binary(BinaryOp::GtU, current.clone(), literal(max, 64), 1);
        self.actions.push(Action::IfFalse(overflow, check));
        self.actions
            .push(Action::Testbench(Request::NonProgressingLoop));
        let exit = self.actions.len();
        let op = if *inclusive {
            BinaryOp::LeS
        } else {
            BinaryOp::LtS
        };
        self.actions[check] = Action::IfFalse(binary(op, current, upper, 1), exit);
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
        let count = |expr: &Option<Expression>, default| match expr {
            Some(expr) => crate::bitaccess::eval_constexpr(expr)?.to_u64(),
            None => Some(default),
        };
        let (name, cycles, period, release) = match &call.method {
            TbMethod::ClockNext { count: n, period } => {
                let period = match period {
                    Some(expr) => crate::bitaccess::eval_constexpr(expr)?.to_u64()?,
                    None => *self.periods.get(&call.inst).unwrap_or(&2),
                };
                (call.inst, count(n, 1)?, period, None)
            }
            TbMethod::ResetAssert { clock, duration } => {
                let signal = *self.signals.get(&call.inst)?;
                let low = matches!(
                    self.adapter.variables[signal].type_kind,
                    PortTypeKind::ResetAsyncLow | PortTypeKind::ResetSyncLow
                );
                let cycles = count(duration, 3)?.max(1);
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

    fn event(&mut self, call: &SystemFunctionCall) -> Option<()> {
        use SystemFunctionKind as S;
        let (kind, args) = match &call.kind {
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
