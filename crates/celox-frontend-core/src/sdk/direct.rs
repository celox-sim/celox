//! Project the validated, flat SDK model into the interpreter plan.

use std::collections::BTreeSet;

use celox_design::{ProcessKind, ProcessOrigin};
use num_bigint::BigUint;

use super::*;
use crate::VariableInfo;
use crate::direct::{Action, Expr, Op, Plan, Process, Sample, Stmt};

type Result<T> = std::result::Result<T, FrontendArtifactError>;

fn index(signal: SignalId) -> usize {
    signal.index() as usize
}

/// Lower a standalone SDK design without building a symbolic module.
pub fn lower_frontend_artifact_direct(artifact: &FrontendArtifact) -> Result<Plan> {
    artifact.validate()?;
    let mut plan = Plan {
        name: artifact.module_name().to_owned(),
        allow_undriven_parts: true,
        variables: Vec::with_capacity(artifact.signals().len()),
        ..Default::default()
    };
    let mut roles = HashMap::default();
    for register in artifact.registers() {
        set_role(
            &mut roles,
            artifact,
            register.clock(),
            match register.edge() {
                Edge::Posedge => (DomainKind::ClockPosedge, PortTypeKind::Clock),
                Edge::Negedge => (DomainKind::ClockNegedge, PortTypeKind::Clock),
            },
        )?;
        if let Some(reset) = register.async_reset() {
            set_role(
                &mut roles,
                artifact,
                reset.signal(),
                match reset.active() {
                    ActiveLevel::High => (DomainKind::ResetAsyncHigh, PortTypeKind::ResetAsyncHigh),
                    ActiveLevel::Low => (DomainKind::ResetAsyncLow, PortTypeKind::ResetAsyncLow),
                },
            )?;
        }
    }
    for signal in artifact.signals() {
        let ty = signal.value_type();
        let (kind, type_kind) = roles.get(&signal.id()).copied().unwrap_or((
            DomainKind::Other,
            if ty.is_four_state() {
                PortTypeKind::Logic
            } else {
                PortTypeKind::Bit
            },
        ));
        plan.variables.push(VariableInfo {
            id: source_id(signal.id()),
            path: vec![signal.name().to_owned()],
            var_kind: match signal.direction() {
                Direction::Input => VariableKind::Input,
                Direction::Output => VariableKind::Output,
                Direction::Inout => VariableKind::Inout,
                _ => VariableKind::Variable,
            },
            signed: ty.is_signed(),
            metadata: VariableMetadata {
                width: ty.width(),
                is_4state: ty.is_four_state(),
                kind,
                type_kind,
                array_dims: Vec::new(),
                value_kind: Default::default(),
            },
            packed_dims: vec![ty.width()],
            packed_ranges: Vec::new(),
            unpacked_ranges: Vec::new(),
        });
        if let Some(initial) = signal.initial() {
            plan.initial.push(InitialStateValue {
                address: index(signal.id()),
                data: InitialStateData::Packed {
                    value: initial.payload().clone(),
                    mask: initial.mask().clone(),
                    written_mask: (BigUint::from(1u8) << ty.width()) - 1u8,
                },
            });
        }
    }

    let mut lower = Lower::new(artifact, &mut plan.variables);
    for assignment in artifact.assignments() {
        lower.prepare(assignment.value(), &mut plan.comb)?;
        plan.comb
            .push(lower.assignment(assignment.target(), assignment.value())?);
    }
    for register in artifact.registers() {
        let clock = index(register.clock());
        lower.prepare(register.next(), &mut plan.comb)?;
        let target = register.target();
        let mut stmt = lower.assignment(target, register.next())?;
        if let Some(enable) = register.enable() {
            stmt = Stmt::If(
                control(enable.signal(), enable.active()),
                vec![stmt],
                Vec::new(),
            );
        }
        if let Some(reset) = register.async_reset() {
            let id = index(reset.signal());
            if let Some(previous) = plan.reset_clock_map.insert(id, clock)
                && previous != clock
            {
                let name = |i: usize| artifact.signals()[i].name().to_owned();
                return Err(FrontendArtifactError::SharedResetAcrossClocks {
                    reset: name(id),
                    first_clock: name(previous),
                    second_clock: name(clock),
                });
            }
            lower.prepare(reset.value(), &mut plan.comb)?;
            stmt = Stmt::If(
                control(reset.signal(), reset.active()),
                vec![lower.assignment(target, reset.value())?],
                vec![stmt],
            );
            plan.ff.push((id, vec![stmt.clone()]));
        }
        plan.ff.push((clock, vec![stmt]));
    }
    for block in artifact.comb_processes() {
        let start = lower.variables.len();
        let mut body = lower.comb(block.body())?;
        // A temporary used on one conditional path is local to the block.
        // Initialize it before the branch so it has complete drive coverage.
        let initial = (start..lower.variables.len()).map(|i| {
            Stmt::Assign(
                i,
                Expr {
                    width: lower.variables[i].width,
                    signed: false,
                    op: Op::Const(BigUint::default(), BigUint::default()),
                },
            )
        });
        body.splice(..0, initial);
        plan.comb.push(Stmt::Block(body));
    }
    for source in artifact.processes() {
        let mut process = Process {
            sv_index: None,
            deadline: None,
            assertion: false,
            program: None,
            origin: ProcessOrigin {
                construct: "process".to_owned(),
                location: None,
                scope: None,
            },
            kind: ProcessKind::Regular,
            actions: Vec::with_capacity(source.body().len()),
            frame: None,
            repeats: false,
            arms_before_initial: false,
            waits: Vec::new(),
        };
        lower.actions(source.body(), &mut process)?;
        // Resume IDs index suspension points, not ordinary statements.
        if process.continuations().count() > usize::from(u16::MAX) + 1 {
            return Err(ProcessKernelError::TooManySuspensions.into());
        }
        plan.processes.push(process);
    }
    plan.try_schedule()
        .map_err(|reason| FrontendArtifactError::Dependencies {
            module: artifact.module_name().to_owned(),
            reason,
        })
}

fn control(id: SignalId, active: ActiveLevel) -> Expr {
    let value = Expr {
        width: 1,
        signed: false,
        op: Op::Read(index(id)),
    };
    if active == ActiveLevel::Low {
        Expr {
            width: 1,
            signed: false,
            op: Op::Unary(UnaryOp::LogicNot, Box::new(value)),
        }
    } else {
        value
    }
}

fn resize(value: Expr, width: usize) -> Expr {
    if value.width == width {
        value
    } else {
        Expr {
            width,
            signed: value.signed,
            op: Op::Unary(UnaryOp::Ident, Box::new(value)),
        }
    }
}

fn two_state(value: Expr) -> Expr {
    Expr {
        width: value.width,
        signed: value.signed,
        op: Op::Unary(UnaryOp::ToTwoState, Box::new(value)),
    }
}

fn inputs(node: &ExprNode, mut read: impl FnMut(ExprId)) {
    match node {
        ExprNode::Binary { lhs, rhs, .. } => {
            read(*lhs);
            read(*rhs);
        }
        ExprNode::Unary { input, .. } | ExprNode::Slice { input, .. } => read(*input),
        ExprNode::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            read(*condition);
            read(*then_expr);
            read(*else_expr);
        }
        ExprNode::Concat(parts) => parts.iter().copied().for_each(read),
        _ => {}
    }
}

struct Lower<'a> {
    artifact: &'a FrontendArtifact,
    variables: &'a mut Vec<VariableInfo>,
    // IDs in the SDK are already ordered with inputs before their users.
    // Estimate expanded sizes once, saturating before an exponential DAG
    // can overflow. Small trees are inlined without allocating scratch state.
    large: Vec<bool>,
    spill: Vec<bool>,
    shared: HashMap<ExprId, usize>,
}

impl<'a> Lower<'a> {
    fn new(artifact: &'a FrontendArtifact, variables: &'a mut Vec<VariableInfo>) -> Self {
        const INLINE: u8 = 48;
        let count = artifact.expressions().len();
        let mut sizes = Vec::with_capacity(count);
        let mut large: Vec<bool> = Vec::with_capacity(count);
        let mut spill = Vec::with_capacity(count);
        for expr in artifact.expressions() {
            let mut size = 1u8;
            let mut has_temporary = false;
            inputs(expr.node(), |id| {
                let i = id.index() as usize;
                size = size.saturating_add(sizes[i]);
                has_temporary |= large[i];
            });
            let store = size > INLINE;
            sizes.push(if store { 1 } else { size });
            large.push(store || has_temporary);
            spill.push(store);
        }
        Self {
            artifact,
            variables,
            large,
            spill,
            shared: HashMap::default(),
        }
    }

    /// Materialize each large subexpression once in dependency order.
    /// Register and net drivers can share results across a settle. Procedural
    /// use must resample inputs after each write and on every loop iteration.
    fn prepare(&mut self, root: ExprId, body: &mut Vec<Stmt>) -> Result<()> {
        if !self.large[root.index() as usize] {
            return Ok(());
        }
        let mut pending = vec![root];
        let mut used = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if self.large[id.index() as usize] && !self.shared.contains_key(&id) && used.insert(id)
            {
                inputs(
                    self.artifact.expressions()[id.index() as usize].node(),
                    |next| pending.push(next),
                );
            }
        }
        for id in used {
            if !self.spill[id.index() as usize] {
                continue;
            }
            let value = self.expr(id)?;
            let ty = self.artifact.expressions()[id.index() as usize].value_type();
            let i = self.variables.len();
            self.variables.push(VariableInfo {
                id: SourceVarId(i as u32),
                path: vec!["$expr".into(), i.to_string()],
                var_kind: VariableKind::Variable,
                signed: ty.is_signed(),
                metadata: VariableMetadata {
                    width: ty.width(),
                    is_4state: ty.is_four_state(),
                    kind: DomainKind::Other,
                    type_kind: if ty.is_four_state() {
                        PortTypeKind::Logic
                    } else {
                        PortTypeKind::Bit
                    },
                    array_dims: Vec::new(),
                    value_kind: Default::default(),
                },
                packed_dims: vec![ty.width()],
                packed_ranges: Vec::new(),
                unpacked_ranges: Vec::new(),
            });
            body.push(Stmt::Assign(i, value));
            self.shared.insert(id, i);
        }
        Ok(())
    }

    fn prepare_statement(&mut self, stmt: &Statement, body: &mut Vec<Stmt>) -> Result<()> {
        self.shared.clear();
        match stmt {
            Statement::Assign { value, .. } | Statement::Nonblocking { value, .. } => {
                self.prepare(*value, body)
            }
            Statement::If { condition, .. }
            | Statement::While { condition, .. }
            | Statement::WaitLevel { condition } => self.prepare(*condition, body),
            Statement::Delay { amount } | Statement::InactiveDelay { amount } => {
                self.prepare(*amount, body)
            }
            _ => Ok(()),
        }
    }

    fn expr(&self, id: ExprId) -> Result<Expr> {
        let expr = &self.artifact.expressions()[id.index() as usize];
        let ty = expr.value_type();
        let width = ty.width();
        if let Some(&i) = self.shared.get(&id) {
            return Ok(Expr {
                width,
                signed: ty.is_signed(),
                op: Op::Read(i),
            });
        }
        let mut result_width = width;
        let mut signed = ty.is_signed();
        let mut convert = false;
        let op = match expr.node() {
            ExprNode::Signal(slice) => {
                let i = index(slice.signal());
                let signal = self.artifact.signals()[i].value_type();
                if signal.width() == width {
                    Op::Read(i)
                } else {
                    Op::Select(
                        Box::new(Expr {
                            width: signal.width(),
                            signed: signal.is_signed(),
                            op: Op::Read(i),
                        }),
                        slice.lsb(),
                    )
                }
            }
            ExprNode::Constant(c) => Op::Const(c.payload().clone(), c.mask().clone()),
            ExprNode::Slice { input, lsb } => Op::Select(Box::new(self.expr(*input)?), *lsb),
            ExprNode::Concat(parts) => Op::Concat(
                parts
                    .iter()
                    .map(|id| self.expr(*id))
                    .collect::<Result<_>>()?,
            ),
            ExprNode::Mux {
                condition,
                then_expr,
                else_expr,
            } => Op::Mux(
                Box::new(self.expr(*condition)?),
                Box::new(self.expr(*then_expr)?),
                Box::new(self.expr(*else_expr)?),
            ),
            ExprNode::Unary { op, input } => {
                let op = unary_op(*op)?;
                let mut a = self.expr(*input)?;
                if matches!(op, UnaryOp::Minus | UnaryOp::BitNot) {
                    a = resize(a, width);
                } else {
                    result_width = op.result_width(a.width);
                    signed = op == UnaryOp::ToTwoState && a.signed;
                }
                convert = !ty.is_four_state() && op != UnaryOp::ToTwoState;
                Op::Unary(op, Box::new(a))
            }
            ExprNode::Binary { op, lhs, rhs } => {
                let op = binary_op(*op)?;
                let mut a = self.expr(*lhs)?;
                let mut b = self.expr(*rhs)?;
                match op {
                    BinaryOp::Shl | BinaryOp::Shr | BinaryOp::Sar => a = resize(a, width),
                    BinaryOp::LogicAnd | BinaryOp::LogicOr => {
                        result_width = 1;
                        signed = false;
                    }
                    BinaryOp::Eq
                    | BinaryOp::Ne
                    | BinaryOp::EqCase
                    | BinaryOp::NeCase
                    | BinaryOp::LtU
                    | BinaryOp::LtS
                    | BinaryOp::LeU
                    | BinaryOp::LeS
                    | BinaryOp::GtU
                    | BinaryOp::GtS
                    | BinaryOp::GeU
                    | BinaryOp::GeS => {
                        let common = a.width.max(b.width);
                        a = resize(a, common);
                        b = resize(b, common);
                        result_width = 1;
                        signed = false;
                    }
                    _ => {
                        a = resize(a, width);
                        b = resize(b, width);
                    }
                }
                convert = !ty.is_four_state();
                Op::Binary(op, Box::new(a), Box::new(b))
            }
            _ => return Err(FrontendArtifactError::UnsupportedOperation),
        };
        let mut value = resize(
            Expr {
                width: result_width,
                signed,
                op,
            },
            width,
        );
        if convert {
            value = two_state(value);
        }
        if value.signed != ty.is_signed() {
            value = Expr {
                width,
                signed: ty.is_signed(),
                op: Op::Unary(UnaryOp::Ident, Box::new(value)),
            };
        }
        Ok(value)
    }

    fn value(&self, target: SignalSlice, id: ExprId) -> Result<Expr> {
        let ty = signal_slice_type(self.artifact, target)?;
        let mut value = resize(self.expr(id)?, ty.width());
        if !ty.is_four_state()
            && self.artifact.expressions()[id.index() as usize]
                .value_type()
                .is_four_state()
        {
            value = two_state(value);
        }
        Ok(value)
    }

    fn assignment(&self, target: SignalSlice, id: ExprId) -> Result<Stmt> {
        let i = index(target.signal());
        let value = self.value(target, id)?;
        if self.artifact.signals()[i].value_type().width() == target.width() {
            Ok(Stmt::Assign(i, value))
        } else {
            let lsb = Expr {
                width: usize::BITS as usize,
                signed: false,
                op: Op::Const(target.lsb().into(), BigUint::default()),
            };
            Ok(Stmt::Store(i, lsb, target.width(), value))
        }
    }

    fn comb(&mut self, body: &[Statement]) -> Result<Vec<Stmt>> {
        let mut result = Vec::with_capacity(body.len());
        for stmt in body {
            self.prepare_statement(stmt, &mut result)?;
            result.push(match stmt {
                Statement::Assign { target, value } => self.assignment(*target, *value)?,
                Statement::If {
                    condition,
                    then_body,
                    else_body,
                } => Stmt::If(
                    self.expr(*condition)?,
                    self.comb(then_body)?,
                    self.comb(else_body)?,
                ),
                _ => return Err(FrontendArtifactError::UnsupportedOperation),
            });
        }
        Ok(result)
    }

    fn actions(&mut self, body: &[Statement], p: &mut Process) -> Result<()> {
        let mut prepare = Vec::new();
        for stmt in body {
            let start = p.actions.len();
            self.prepare_statement(stmt, &mut prepare)?;
            p.actions.extend(prepare.drain(..).map(Action::Execute));
            match stmt {
                Statement::Assign { target, value } => {
                    let stmt = self.assignment(*target, *value)?;
                    p.actions.push(match stmt {
                        Stmt::Assign(i, rhs) => Action::Assign(i, rhs),
                        other => Action::Execute(other),
                    });
                }
                Statement::If {
                    condition,
                    then_body,
                    else_body,
                } => {
                    let condition = self.expr(*condition)?;
                    let test = p.actions.len();
                    p.actions.push(Action::Jump(0));
                    self.actions(then_body, p)?;
                    let end = p.actions.len();
                    if !else_body.is_empty() {
                        p.actions.push(Action::Jump(0));
                    }
                    p.actions[test] = Action::IfFalse(condition, p.actions.len());
                    if !else_body.is_empty() {
                        self.actions(else_body, p)?;
                        p.actions[end] = Action::Jump(p.actions.len());
                    }
                }
                Statement::While { condition, body } => {
                    let condition = self.expr(*condition)?;
                    let test = p.actions.len();
                    p.actions.push(Action::Jump(0));
                    self.actions(body, p)?;
                    p.actions.push(Action::Jump(start));
                    p.actions[test] = Action::IfFalse(condition, p.actions.len());
                }
                Statement::Forever { body } => {
                    let begin = p.actions.len();
                    self.actions(body, p)?;
                    p.actions.push(Action::Jump(begin));
                    break;
                }
                Statement::Delay { amount } | Statement::InactiveDelay { amount } => {
                    let inactive = matches!(stmt, Statement::InactiveDelay { .. });
                    if let Some(ticks) = constant_delay(self.artifact, *amount)
                        && (inactive || ticks > 0)
                    {
                        p.actions.push(Action::Delay(ticks));
                    } else {
                        let ticks = two_state(resize(self.expr(*amount)?, PROCESS_DELAY_WIDTH));
                        p.actions.push(Action::Pause(ticks, inactive));
                    }
                }
                Statement::WaitEvent { terms } => {
                    let site = p.waits.len();
                    p.waits.push(
                        terms
                            .iter()
                            .map(|term| {
                                let kind = match term.edge {
                                    EventEdge::Change => CounterKind::Changes,
                                    EventEdge::Posedge => CounterKind::Rises,
                                    EventEdge::Negedge => CounterKind::Falls,
                                };
                                (index(term.signal), kind)
                            })
                            .collect(),
                    );
                    p.actions.push(Action::Wait(site));
                }
                Statement::WaitLevel { condition } => {
                    let condition = self.expr(*condition)?;
                    let mut signals = BTreeSet::new();
                    let mut read = |i| {
                        if i < self.artifact.signals().len() {
                            signals.insert(i);
                        }
                    };
                    for action in &p.actions[start..] {
                        if let Action::Execute(stmt) = action {
                            stmt.visit(&mut read, &mut |_| {});
                        }
                    }
                    condition.reads(&mut read);
                    let site = p.waits.len();
                    p.waits.push(
                        signals
                            .into_iter()
                            .map(|i| (i, CounterKind::Changes))
                            .collect(),
                    );
                    let test = p.actions.len();
                    p.actions.extend([
                        Action::IfFalse(condition, test + 2),
                        Action::Jump(test + 4),
                        Action::Wait(site),
                        Action::Jump(start),
                    ]);
                }
                Statement::Nonblocking { target, value } => {
                    p.actions.push(Action::Nonblocking(
                        index(target.signal()),
                        Sample::Fixed(target.lsb()),
                        target.width(),
                        self.value(*target, *value)?,
                        Sample::Fixed(0),
                        None,
                        None,
                    ));
                }
                Statement::Finish => {
                    p.actions.push(Action::Finish);
                    break;
                }
                _ => return Err(FrontendArtifactError::UnsupportedOperation),
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use celox_frontend_sdk::{BinaryOp as SdkBinaryOp, Constant, ModuleBuilder};

    #[test]
    fn shared_expressions_are_sampled_once_per_evaluation() {
        let mut module = ModuleBuilder::new("Top").unwrap();
        let ty = ValueType::bits(8).unwrap();
        let input = module.input("a", ty).unwrap();
        let y = module.output("y", ty).unwrap();
        let z = module.output("z", ty).unwrap();
        let mut value = module.read(input).unwrap();
        for _ in 0..100 {
            value = module.binary(SdkBinaryOp::Add, value, value, ty).unwrap();
        }
        module.assign(module.whole(y).unwrap(), value).unwrap();
        module.assign(module.whole(z).unwrap(), value).unwrap();
        module
            .process(vec![
                Statement::WaitLevel { condition: value },
                Statement::Finish,
            ])
            .unwrap();
        let plan = lower_frontend_artifact_direct(&module.finish()).unwrap();
        assert!((3..=102).contains(&plan.comb.len()));
        let process = &plan.processes[0];
        assert_eq!(process.waits[0], [(index(input), CounterKind::Changes)]);
        assert!(matches!(process.actions.last(), Some(Action::Finish)));
        assert!(matches!(
            process.actions[process.actions.len() - 2],
            Action::Jump(0)
        ));
    }

    #[test]
    fn register_reset_has_priority_over_enable() {
        let mut module = ModuleBuilder::new("Top").unwrap();
        let bit = ValueType::bits(1).unwrap();
        let clk = module.input("clk", bit).unwrap();
        let rst = module.input("rst", bit).unwrap();
        let en = module.input("en", bit).unwrap();
        let d = module.input("d", bit).unwrap();
        let q = module.output("q", bit).unwrap();
        let next = module.read(d).unwrap();
        let zero = module.constant(Constant::two_state(0u8, 1).unwrap());
        let reset = module.async_reset(rst, ActiveLevel::Low, zero).unwrap();
        let enable = module.enable(en, ActiveLevel::High).unwrap();
        module
            .register(
                module.whole(q).unwrap(),
                next,
                clk,
                Edge::Negedge,
                Some(reset),
                Some(enable),
            )
            .unwrap();
        let plan = lower_frontend_artifact_direct(&module.finish()).unwrap();
        assert_eq!(plan.variables[index(clk)].kind, DomainKind::ClockNegedge);
        assert_eq!(plan.variables[index(rst)].kind, DomainKind::ResetAsyncLow);
        assert_eq!(plan.reset_clock_map[&index(rst)], index(clk));
        assert_eq!(plan.ff.len(), 2);
        for (_, body) in plan.ff {
            let [Stmt::If(_, reset, normal)] = body.as_slice() else {
                panic!("reset guard")
            };
            assert!(matches!(reset.as_slice(), [Stmt::Assign(_, _)]));
            assert!(matches!(normal.as_slice(), [Stmt::If(_, _, _)]));
        }
    }

    #[test]
    fn zero_delay_regions_and_nba_part_selects_are_distinct() {
        let mut module = ModuleBuilder::new("Top").unwrap();
        let output = module.output("out", ValueType::bits(8).unwrap()).unwrap();
        let amount = module.constant(Constant::two_state(0u8, 4).unwrap());
        let target = module.slice(output, 2, 4).unwrap();
        module
            .process(vec![
                Statement::Nonblocking {
                    target,
                    value: amount,
                },
                Statement::InactiveDelay { amount },
                Statement::Delay { amount },
            ])
            .unwrap();
        let plan = lower_frontend_artifact_direct(&module.finish()).unwrap();
        assert!(matches!(
            plan.processes[0].actions.as_slice(),
            [
                Action::Nonblocking(0, Sample::Fixed(2), 4, _, Sample::Fixed(0), None, None),
                Action::Delay(0),
                Action::Pause(_, false)
            ]
        ));
    }
}
