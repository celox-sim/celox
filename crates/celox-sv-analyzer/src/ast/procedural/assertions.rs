//! Native immediate predicates feed the shared procedural truth conversion.
use super::*;
use celox_sv_syntax::{
    AssertionHeader, CycleDelay, CycleDelayBound, Sequence, SequenceExpr, SequenceId,
};
use num_bigint::BigUint;

impl BodyBuilder<'_, '_, '_> {
    pub(super) fn native_assertion_condition(
        &mut self,
        keyword: &str,
        header: &AssertionHeader,
    ) -> Result<Expr, AnalyzerError> {
        let AssertionHeader::Immediate { condition, .. } = header else {
            return Err(unsupported("concurrent assertion"));
        };
        if !matches!(keyword, "assert" | "assume" | "cover") {
            return Err(unsupported("immediate assertion keyword"));
        }
        self.native_condition(*condition)
            .map(procedural_truth_condition)
    }

    /// Check the calls of a concurrent assertion operand. A function is
    /// called on the sampled values of its arguments and its body reads
    /// current values (IEEE 1800-2023 16.5.1), so it must have no output,
    /// inout or ref formal, keep no state and have no side effects (16.6).
    /// The formals are checked here; the functions are recorded for
    /// `timed_tasks::classify`, which checks their bodies once every
    /// subroutine of the scope is known. A `const ref` formal, which 16.6
    /// allows, would refer to the operand's hidden sampled copy, and is
    /// not supported. `$test$plusargs` only queries immutable simulation
    /// arguments and has no side effects. Other calls with an effect, such
    /// as `$value$plusargs`, `$urandom` or a class method, are rejected.
    pub(super) fn concurrent_operand(&mut self, expr: &Expr) -> Result<(), AnalyzerError> {
        let directions = self.state.subroutine_directions;
        let callees = &mut self.state.assertion_callees;
        let mut error = None;
        const_functions::visit_expr_calls(expr, &mut |callee, _| {
            if error.is_some() {
                return;
            }
            match callee {
                Callee::Subroutine(name) => {
                    if directions.get(name).is_some_and(|directions| {
                        directions
                            .iter()
                            .any(|direction| *direction != crate::procedural::ParamDirection::Input)
                    }) {
                        error = Some(format!(
                            "call `{name}` with an output, inout or ref argument in a concurrent assertion operand"
                        ));
                    } else {
                        callees.push(name.clone());
                    }
                }
                Callee::System(SystemFunction::TestPlusargs) => {}
                callee if callee.is_effectful() => {
                    error = Some(format!("call `{callee}` in concurrent assertion operand"));
                }
                _ => {}
            }
        });
        match error {
            Some(message) => Err(unsupported(message)),
            None => Ok(()),
        }
    }
}

/// Disable conditions do not infer the assertion clock (16.9.3). Only
/// `$sampled`, which needs no clock, is supported here without an explicit one.
pub(super) fn concurrent_disable(expr: &Expr) -> Result<(), AnalyzerError> {
    let mut temporal = false;
    const_functions::visit_expr_calls(expr, &mut |callee, _| {
        temporal |= matches!(callee, Callee::System(function) if function.reads_sampled_values() && *function != SystemFunction::Sampled);
    });
    if temporal {
        return Err(unsupported(
            "sampled history function in disable iff requires an explicit clock",
        ));
    }
    Ok(())
}

/// One step of a sequence over cycles as each tick of the clock decides it
/// (IEEE 1800-2023 16.7, 16.12.7): the attempt that started as many ticks
/// ago as the step's offset reaches it if every earlier step matched.
pub(super) struct SequenceStage {
    /// Whether that attempt reaches the step; the first step always.
    pub alive: Option<Expr>,
    /// Whether the step matches at this tick.
    pub matched: Expr,
    /// An antecedent step, whose miss makes the attempt vacuous.
    pub antecedent: bool,
    /// The last step, whose match makes the attempt succeed.
    pub last: bool,
    /// The subroutine calls of its match items (16.11).
    pub calls: Vec<Stmt>,
    /// The step's offset in ticks from the start of its attempt.
    pub offset: u32,
}

/// A sequence over cycles as its monitor decides it at each tick.
pub(super) struct SequenceMonitor {
    pub stages: Vec<SequenceStage>,
    /// The monitor's count of the ticks it has seen, saturating at the
    /// sequence's length: an attempt `k` ticks old exists only once `k`
    /// ticks have passed.
    pub ticks: Option<(String, u32)>,
    /// The statements that end each tick: they keep the values that later
    /// ticks read.
    pub updates: Vec<Stmt>,
    /// The statements that start each tick in the Observed region, before
    /// any action runs: they read whether assertions are on (20.11).
    pub start: Vec<Stmt>,
    /// The record of its disable condition, with `disable iff`.
    pub disabled: Option<DisableHistory>,
    /// For a multiclocked sequence (16.13) or an until property
    /// (16.12.12), its decisions instead of the stages of one clock.
    pub multiclock: Option<super::multiclock::Multiclock>,
    /// Attempts that are decided only when simulation ends.
    pub unresolved: Option<super::multiclock::Unresolved>,
}

/// The prefix of the name of the index of a loop that runs an assertion's
/// action once for each attempt that passed or failed (see `multiclock` and
/// `until`), by which `timed_tasks::concurrent_actions` finds the action.
pub(super) const ACTION_LOOP: &str = "repeat@assertion";

/// A concurrent assertion starts at most one attempt per time step on
/// its clock (IEEE 1800-2023 16.5). Both the count and the index after
/// the last action must represent every scheduler time slot, including
/// time zero: one more than the largest timestamp.
pub(super) fn attempt_count_type() -> Type {
    let mut ty = vector_type(celox_design::SCHEDULER_TIME_WIDTH + 1, false);
    ty.kind = TypeKind::Bit;
    ty
}

/// Whether the disable condition of a concurrent assertion over cycles was
/// true since each attempt started (IEEE 1800-2023 16.12): an attempt is
/// disabled when the condition is true at any time from its start in the
/// Observed region to its end, over the current values of its variables,
/// and then neither passes nor fails.
pub(super) struct DisableHistory {
    /// Number of consecutive enabled samples, saturated past the oldest tap.
    pub enabled_ticks: String,
    /// Whether the condition was true since the previous tick, which a
    /// process that waits on its changes records (see
    /// `BodyBuilder::disable_watchers`).
    pub seen: String,
}

impl DisableHistory {
    /// Whether the attempt `age` ticks old was disabled.
    pub fn of_age(&self, age: u32) -> Expr {
        Expr::Binary {
            left: Box::new(Expr::Ident(self.enabled_ticks.clone())),
            op: BinaryOp::Le,
            right: Box::new(Expr::Literal(age.to_string())),
        }
    }

    /// An intervening disable cancels older attempts. If the condition is
    /// already false on this edge, the attempt starting now can still match.
    pub fn tick(&self, disable: &Expr, length: u32) -> Vec<Stmt> {
        let set = |rhs| Stmt::Assign {
            lhs: LValue::Ident(self.enabled_ticks.clone()),
            rhs,
            nonblocking: false,
        };
        let count = || Expr::Ident(self.enabled_ticks.clone());
        vec![
            Stmt::If {
                condition: disable.clone(),
                then_body: vec![set(Expr::Literal("0".into()))],
                else_body: vec![Stmt::If {
                    condition: Expr::Ident(self.seen.clone()),
                    then_body: vec![set(Expr::Literal("1".into()))],
                    else_body: vec![Stmt::If {
                        condition: Expr::Binary {
                            left: Box::new(count()),
                            op: BinaryOp::Le,
                            right: Box::new(Expr::Literal(length.to_string())),
                        },
                        then_body: vec![set(Expr::Binary {
                            left: Box::new(count()),
                            op: BinaryOp::Add,
                            right: Box::new(Expr::Literal("1".into())),
                        })],
                        else_body: vec![],
                    }],
                }],
            },
            Stmt::Assign {
                lhs: LValue::Ident(self.seen.clone()),
                rhs: Expr::Literal("0".into()),
                nonblocking: false,
            },
        ]
    }
}

/// A value of an attempt that a later tick reads, a step's match or a
/// local variable's assignment: computed at each tick from that tick's
/// sampled values and kept for as many ticks as the latest read needs.
pub(super) struct SequenceRegister {
    /// Its value at this tick, sampled.
    pub now: Expr,
    pub ty: Type,
    /// The values of the previous ticks, the latest first.
    pub chain: std::collections::BTreeMap<u32, String>,
}

/// An assignment to a local variable (16.10): how many assignments of the
/// sequence precede it, the offset of its step, the value with the local
/// reads it makes replaced but not yet sampled, and its register.
pub(super) struct SequenceAssignment {
    pub order: usize,
    pub offset: u32,
    pub value: Expr,
    pub register: usize,
}

/// The local variables of a sequence by unique name, with their
/// assignments in order.
pub(super) type SequenceLocals = HashMap<String, Vec<SequenceAssignment>>;

/// A point of an attempt: the offset of a step and how many local variable
/// assignments of the sequence precede it, so a match item sees the
/// assignments listed before it in its own step (16.10, 16.11).
#[derive(Clone, Copy)]
pub(super) struct SequencePoint {
    pub at: u32,
    pub before: usize,
}

/// `expr` evaluated over sampled values (16.5.1, 16.6): every variable it
/// reads, also in a select's bounds and a function's arguments, takes its
/// sampled value, and a function is evaluated on its sampled arguments.
pub(super) fn sampled(expr: Expr) -> Expr {
    Expr::Call {
        callee: Callee::System(SystemFunction::Sampled),
        args: vec![Some(expr)],
        arg_order: Vec::new(),
    }
}

/// Whether `expr` names one of `locals`.
fn reads_local(expr: &Expr, locals: &SequenceLocals) -> bool {
    let mut reads = false;
    rename_expr_idents(&mut expr.clone(), &mut |name| {
        reads |= locals.contains_key(name.as_str());
        None
    });
    reads
}

/// Replace each identifier of `expr` that `values` gives a value for.
/// `None` when such an identifier is a select's bound, which takes no
/// expression.
fn substitute(expr: &mut Expr, values: &HashMap<String, Expr>) -> Option<()> {
    let mut bound = false;
    let mut check = |bounds: &[&ConstExpr]| {
        for bound_expr in bounds {
            rename_const_idents(&mut (*bound_expr).clone(), &mut |name| {
                bound |= values.contains_key(name.as_str());
                None
            });
        }
    };
    match expr {
        Expr::Ident(name) => {
            if let Some(value) = values.get(name.as_str()) {
                *expr = value.clone();
            }
        }
        Expr::Literal(_) => {}
        Expr::Select { expr, msb, lsb, .. } => {
            check(&[msb, lsb]);
            substitute(expr, values)?;
        }
        Expr::Concat(parts) => {
            for part in parts {
                substitute(part, values)?;
            }
        }
        Expr::RepeatConcat { count, parts } => {
            check(&[count]);
            for part in parts {
                substitute(part, values)?;
            }
        }
        Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => substitute(expr, values)?,
        Expr::Binary { left, right, .. } => {
            substitute(left, values)?;
            substitute(right, values)?;
        }
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            substitute(condition, values)?;
            substitute(then_expr, values)?;
            substitute(else_expr, values)?;
        }
        Expr::Call { args, .. } => {
            for arg in args.iter_mut().flatten() {
                substitute(arg, values)?;
            }
        }
        Expr::Inside { expr, items } => {
            substitute(expr, values)?;
            for item in items {
                match item {
                    InsideItem::Value(value) => substitute(value, values)?,
                    InsideItem::Range { low, high } => {
                        substitute(low, values)?;
                        substitute(high, values)?;
                    }
                }
            }
        }
    }
    (!bound).then_some(())
}

impl BodyBuilder<'_, '_, '_> {
    /// `expr` at `point` of an attempt with each read of a local variable
    /// replaced by the value of its last earlier assignment: the value
    /// itself when that assignment is at the same tick, else the register
    /// that keeps it. The result is not yet sampled; [`sampled`] samples
    /// it whole, the registers included, which change only at the end of
    /// a tick.
    pub(super) fn sequence_value(
        &mut self,
        expr: &Expr,
        point: SequencePoint,
        locals: &SequenceLocals,
        registers: &mut [SequenceRegister],
    ) -> Converted<Expr> {
        if !reads_local(expr, locals) {
            return Ok(expr.clone());
        }
        // A sampled-value function keeps the history of what it names,
        // which a local variable has none of.
        let mut history = false;
        const_functions::visit_expr_calls(expr, &mut |callee, args| {
            if let Callee::System(function) = callee
                && function.reads_sampled_values()
            {
                match args {
                    const_functions::CallArguments::Expressions(args) => {
                        history |= args.iter().flatten().any(|arg| reads_local(arg, locals));
                    }
                    const_functions::CallArguments::Constants(args) => {
                        for arg in args {
                            rename_const_idents(&mut arg.clone(), &mut |name| {
                                history |= locals.contains_key(name.as_str());
                                None
                            });
                        }
                    }
                }
            }
        });
        if history {
            return Err(unsupported(
                "sampled-value function of a local variable of a sequence",
            ));
        }
        // The assignment each local read sees.
        let mut reads = Vec::new();
        let mut missing = false;
        rename_expr_idents(&mut expr.clone(), &mut |name| {
            if let Some(assignments) = locals.get(name.as_str()) {
                match assignments
                    .iter()
                    .rev()
                    .find(|assignment| assignment.order < point.before)
                {
                    Some(assignment) => reads.push((name.clone(), assignment)),
                    None => missing = true,
                }
            }
            None
        });
        if missing {
            return Err(unsupported(
                "local variable of a sequence read before a step assigns it",
            ));
        }
        // A register is a variable, which also a select's bound may name.
        let mut values = HashMap::default();
        let mut renames = HashMap::default();
        for (name, assignment) in reads {
            let ago = point.at - assignment.offset;
            if ago == 0 {
                values.insert(name, assignment.value.clone());
            } else {
                let register = self.sequence_register(registers, assignment.register, ago);
                renames.insert(name, register);
            }
        }
        let mut result = expr.clone();
        rename_expr_idents(&mut result, &mut |name| {
            if let Some(register) = renames.get(name.as_str()) {
                *name = register.clone();
            }
            None
        });
        substitute(&mut result, &values).ok_or_else(|| {
            unsupported("select bound reading a local variable of a sequence assigned in its step")
        })?;
        Ok(result)
    }

    /// The variable of `registers[index]` that holds its value of `ago`
    /// ticks before this one.
    pub(super) fn sequence_register(
        &mut self,
        registers: &mut [SequenceRegister],
        index: usize,
        ago: u32,
    ) -> String {
        let register = &mut registers[index];
        register
            .chain
            .entry(ago)
            .or_insert_with(|| {
                self.declare(&format!("past{index}@{ago}@sequence"), register.ty.clone())
            })
            .clone()
    }

    /// Keep only the samples observed during simulation. A tap a billion
    /// ticks away needs one read in the compiled design.
    pub(super) fn register_updates(
        &mut self,
        registers: Vec<SequenceRegister>,
    ) -> Converted<Vec<Stmt>> {
        use system_functions::ContainerOp;
        let assign = |name: String, rhs: Expr| Stmt::Assign {
            lhs: LValue::Ident(name),
            rhs,
            nonblocking: false,
        };
        let mut computed = Vec::new();
        let mut moves = Vec::new();
        for register in registers {
            let Some((&maximum, _)) = register.chain.last_key_value() else {
                continue;
            };
            let now = self.declare("now@sequence", register.ty.clone());
            computed.push(assign(now.clone(), register.now));
            if maximum == 1 {
                moves.push(assign(register.chain[&1].clone(), Expr::Ident(now)));
                continue;
            }
            let ty = containers::queue_of(register.ty, &self.tree, self.session, &self.dims)?;
            let storage = ty.container().expect("a queue").clone();
            let history = self.declare("history@sequence", ty);
            let call = |op, mut args: Vec<Expr>| {
                args.insert(0, Expr::Ident(history.clone()));
                containers::call(op, storage.layout.clone(), args)
            };
            moves.push(Stmt::If {
                condition: Expr::Binary {
                    left: Box::new(call(ContainerOp::Size, vec![])),
                    op: BinaryOp::Ge,
                    right: Box::new(Expr::Literal(maximum.to_string())),
                },
                then_body: vec![Stmt::Eval(call(ContainerOp::PopBack, vec![]))],
                else_body: vec![],
            });
            moves.push(Stmt::Eval(call(
                ContainerOp::PushFront,
                vec![containers::stored_element(&storage, Expr::Ident(now))],
            )));
            for (delay, name) in register.chain {
                let value = call(
                    ContainerOp::Get,
                    vec![Expr::Literal((delay - 1).to_string())],
                );
                moves.push(assign(
                    name,
                    containers::element_read(&storage, &self.session.types, value),
                ));
            }
        }
        computed.extend(moves);
        Ok(computed)
    }
}

/// The default failure action of a native immediate assertion.
/// The default fail action of an `assert` or `assume`: a call to `$error`
/// at the assertion (IEEE 1800-2023 20.10).
pub(super) fn assertion_failure(
    keyword: &str,
    site: Option<crate::procedural::SourceSpan>,
) -> Vec<Stmt> {
    vec![Stmt::SystemTask {
        task: SystemTask::Severity(system_functions::Severity::Error),
        args: vec![SystemTaskArg::Str(format!("{keyword} failed"))],
        site,
        assertion: None,
        home: None,
    }]
}

/// Check the action of a deferred assertion: one subroutine call (IEEE
/// 1800-2023 16.4). Only display and severity tasks are supported, since
/// a user subroutine would run in the Reactive region and could wake
/// processes there.
pub(super) fn deferred_action(body: &[Stmt]) -> Result<(), AnalyzerError> {
    match body {
        [] => Ok(()),
        [
            Stmt::SystemTask {
                task:
                    SystemTask::Display(_)
                    | SystemTask::Write(_)
                    | SystemTask::Severity(_)
                    | SystemTask::Fatal,
                ..
            },
        ] => Ok(()),
        _ => Err(unsupported(
            "deferred assertion action other than one display or severity task call",
        )),
    }
}

/// Attribute the severity tasks of an assertion's action block to it, and
/// for a deferred assertion its display tasks, which wait in the same
/// queue. Tasks in subroutines the block calls are not attributed, and the
/// tasks of a nested assertion keep its own attribution.
pub(super) fn attribute_reports(
    body: &mut [Stmt],
    assertion: &celox_design::AssertionSite,
    outcome: celox_design::AssertionOutcome,
) {
    for stmt in body {
        stmt.walk_mut(&mut |stmt| {
            let deferred = assertion.deferral != celox_design::AssertionDeferral::None;
            if let Stmt::SystemTask {
                task,
                assertion: attributed @ None,
                ..
            } = stmt
                && (matches!(task, SystemTask::Severity(_) | SystemTask::Fatal)
                    || deferred && matches!(task, SystemTask::Display(_) | SystemTask::Write(_)))
            {
                *attributed = Some(celox_design::AssertionSite {
                    outcome,
                    ..assertion.clone()
                });
            }
        });
    }
}

impl BodyBuilder<'_, '_, '_> {
    /// The nonnegative integral constant shared by cycle delays (16.7)
    /// and repetition bounds (16.9.2), including instance overrides.
    pub(super) fn sequence_bound(
        &mut self,
        id: celox_sv_syntax::ExprId,
        description: &str,
    ) -> Converted<BigUint> {
        let value = self.native_scalar_value(id)?;
        let value = substitute_expr_constants_with_parameter_literals(
            &self.tree,
            self.session,
            value,
            &self.dims.const_env,
            &self.dims.parameter_values,
        );
        let folded = fold_const_integral_expr_preserving_mask(
            &self.tree,
            self.session,
            value,
            &self.dims.const_env,
        );
        if let Expr::Literal(text) = folded
            && let Some(n) = typecheck::parse_integral_literal(&text)
            && n.mask == BigUint::default()
            && !(n.signed && n.value.bit((n.width - 1) as u64))
        {
            return Ok(n.value);
        }
        Err(unsupported(format!("nonconstant or invalid {description}")))
    }

    /// Resolve bounds once, before selecting the monitor. Named sequences
    /// share syntax across instances, so leave the original tree intact.
    pub(super) fn bind_sequence(&mut self, id: SequenceId) -> Converted<Sequence> {
        let sequence = self.syntax().declarations().sequence(id);
        Ok(Sequence {
            antecedent: sequence
                .antecedent
                .as_ref()
                .map(|expr| self.bind_delays(expr))
                .transpose()?,
            consequent: self.bind_delays(&sequence.consequent)?,
            locals: sequence.locals.clone(),
        })
    }

    fn bind_delays(&mut self, expr: &SequenceExpr<CycleDelayBound>) -> Converted<SequenceExpr> {
        Ok(match expr {
            SequenceExpr::Boolean(test) => SequenceExpr::Boolean(test.clone()),
            SequenceExpr::Repeat { sequence, range } => SequenceExpr::Repeat {
                sequence: Box::new(self.bind_delays(sequence)?),
                range: range.clone(),
            },
            SequenceExpr::Concat { left, delay, right } => SequenceExpr::Concat {
                left: left
                    .as_deref()
                    .map(|expr| self.bind_delays(expr).map(Box::new))
                    .transpose()?,
                delay: self.bind_cycle_delay(*delay)?,
                right: Box::new(self.bind_delays(right)?),
            },
            SequenceExpr::Or(a, b) => SequenceExpr::Or(
                Box::new(self.bind_delays(a)?),
                Box::new(self.bind_delays(b)?),
            ),
            SequenceExpr::And(a, b) => SequenceExpr::And(
                Box::new(self.bind_delays(a)?),
                Box::new(self.bind_delays(b)?),
            ),
            SequenceExpr::Intersect(a, b) => SequenceExpr::Intersect(
                Box::new(self.bind_delays(a)?),
                Box::new(self.bind_delays(b)?),
            ),
            SequenceExpr::Throughout {
                condition,
                sequence,
            } => SequenceExpr::Throughout {
                condition: condition.clone(),
                sequence: Box::new(self.bind_delays(sequence)?),
            },
            SequenceExpr::Clocked { clock, sequence } => SequenceExpr::Clocked {
                clock: *clock,
                sequence: Box::new(self.bind_delays(sequence)?),
            },
        })
    }

    fn bind_cycle_delay(&mut self, delay: CycleDelay<CycleDelayBound>) -> Converted<CycleDelay> {
        let mut ticks = |bound| match bound {
            CycleDelayBound::Ticks(n) => Ok(n),
            CycleDelayBound::Expression(id) => {
                let value = self.sequence_bound(id, "cycle delay")?;
                u32::try_from(value)
                    .map_err(|_| unsupported("cycle delay overflows its representation"))
            }
        };
        let min = ticks(delay.min)?;
        let max = match delay.max {
            Some(high) if high == delay.min => Some(min),
            Some(high) => Some(ticks(high)?),
            None => None,
        };
        if max.is_some_and(|high| high < min) {
            return Err(unsupported(
                "cycle delay range whose upper bound is below its lower bound (IEEE 1800-2023 16.7)",
            ));
        }
        Ok(CycleDelay { min, max })
    }
}

/// The most Boolean operands of a sequence the analyzer expands.
const MAX_SEQUENCE_OPERANDS: usize = 1024;

/// A single-path consumer can reject an explicit choice before expanding
/// its range. Intersection can discard choices with different lengths.
fn has_alternatives(expr: &SequenceExpr) -> bool {
    match expr {
        SequenceExpr::Or(..) => true,
        SequenceExpr::Concat { left, delay, right } => {
            Some(delay.min) != delay.max
                || left.as_deref().is_some_and(has_alternatives)
                || has_alternatives(right)
        }
        SequenceExpr::And(a, b) => has_alternatives(a) || has_alternatives(b),
        SequenceExpr::Throughout { sequence, .. } => has_alternatives(sequence),
        _ => false,
    }
}

pub(super) fn single_path(
    expr: &SequenceExpr,
    diagnostic: &str,
) -> Converted<Vec<celox_sv_syntax::SequenceStep>> {
    if has_alternatives(expr) {
        return Err(unsupported(diagnostic));
    }
    let mut paths = sequence_paths(expr)?;
    if paths.len() != 1 {
        return Err(unsupported(diagnostic));
    }
    Ok(paths.pop().expect("a single path"))
}

/// The ways sequence `expr` matches (IEEE 1800-2023 16.7, 16.9.5 to
/// 16.9.7), each a linear sequence of steps a fixed number of ticks apart:
/// a delay range is one way per delay, `or` the ways of either operand,
/// `and` a way of each, matching at the later of their matches,
/// `intersect` a way of each matching at one tick, and `throughout` a way
/// of its sequence with its condition at each of its ticks.
pub(super) fn sequence_paths(
    expr: &SequenceExpr,
) -> Result<Vec<Vec<celox_sv_syntax::SequenceStep>>, AnalyzerError> {
    // The expansion follows the tree, as deep as it has operands.
    if expr.booleans().len() > MAX_SEQUENCE_OPERANDS {
        return Err(unsupported(format!(
            "sequence with more than {MAX_SEQUENCE_OPERANDS} Boolean operands"
        )));
    }
    expand_paths(expr)
}

fn expand_paths(
    expr: &SequenceExpr,
) -> Result<Vec<Vec<celox_sv_syntax::SequenceStep>>, AnalyzerError> {
    use celox_sv_syntax::SequenceStep;
    Ok(match expr {
        SequenceExpr::Repeat { .. } => {
            return Err(unsupported("repetition in this sequence expression"));
        }
        SequenceExpr::Boolean(boolean) => vec![vec![SequenceStep {
            delay: 0,
            expression: boolean.expression,
            items: boolean.items.clone(),
            tokens: boolean.tokens,
        }]],
        SequenceExpr::Or(left, right) => {
            if expr
                .booleans()
                .iter()
                .any(|boolean| !boolean.items.is_empty())
            {
                return Err(unsupported(
                    "match item in a sequence with more than one way to match",
                ));
            }
            let mut paths = expand_paths(left)?;
            paths.extend(expand_paths(right)?);
            paths
        }
        SequenceExpr::And(left, right) | SequenceExpr::Intersect(left, right) => {
            let intersect = matches!(expr, SequenceExpr::Intersect(..));
            let lefts = expand_paths(left)?;
            let rights = expand_paths(right)?;
            if lefts
                .iter()
                .chain(&rights)
                .flatten()
                .any(|step| !step.items.is_empty())
            {
                return Err(unsupported(if intersect {
                    "match item in an operand of intersect"
                } else {
                    "match item in an operand of and"
                }));
            }
            let mut paths = Vec::new();
            for left in &lefts {
                for right in &rights {
                    if intersect && path_length(left) != path_length(right) {
                        continue;
                    }
                    paths.push(merged_path(left, right));
                }
            }
            // Ways of different lengths never intersect.
            if paths.is_empty() {
                return Err(unsupported(
                    "intersect of sequences without ways to match of one length",
                ));
            }
            paths
        }
        // A clocking event of a subsequence (16.13) joins only a
        // concatenation of subsequences, which `multiclock` takes.
        SequenceExpr::Clocked { .. } => {
            return Err(unsupported(
                "multiclocked sequence with a clock change other than one joined by ##0 or ##1 (IEEE 1800-2023 16.13.1)",
            ));
        }
        SequenceExpr::Throughout {
            condition,
            sequence,
        } => {
            if !condition.items.is_empty() {
                return Err(unsupported("match item in the left operand of throughout"));
            }
            let mut paths = expand_paths(sequence)?;
            // `condition` at each tick of each way, from its start to its
            // match.
            for path in &mut paths {
                if path.iter().any(|step| !step.items.is_empty()) {
                    return Err(unsupported("match item in the right operand of throughout"));
                }
                let length = path_length(path);
                // Each tick takes a step; a monitor decides no longer way.
                let ticks = (0..=length)
                    .map(|_| SequenceStep {
                        delay: 1,
                        expression: condition.expression,
                        items: Vec::new(),
                        tokens: condition.tokens,
                    })
                    .collect::<Vec<_>>();
                let mut ticks = ticks;
                ticks[0].delay = 0;
                *path = merged_path(path, &ticks);
            }
            paths
        }
        SequenceExpr::Concat { left, delay, right } => {
            let lefts = match left {
                Some(left) => expand_paths(left)?,
                None => vec![Vec::new()],
            };
            let rights = expand_paths(right)?;
            let mut paths = Vec::new();
            let max = delay
                .max
                .ok_or_else(|| unsupported("unbounded cycle delay in this sequence expression"))?;
            for left in &lefts {
                for ticks in delay.min..=max {
                    for right in &rights {
                        let mut path = left.clone();
                        let mut right = right.clone();
                        right[0].delay = right[0]
                            .delay
                            .checked_add(ticks)
                            .ok_or_else(|| unsupported("cycle delay longer than 2^32 - 1 ticks"))?;
                        path.extend(right);
                        paths.push(path);
                    }
                }
            }
            paths
        }
    })
}

/// The ticks way `path` spans after its start.
fn path_length(path: &[celox_sv_syntax::SequenceStep]) -> u64 {
    path.iter().map(|step| u64::from(step.delay)).sum()
}

/// Ways `left` and `right` started at one tick as one way: the steps of
/// both at their ticks, so it matches when the later one matches.
fn merged_path(
    left: &[celox_sv_syntax::SequenceStep],
    right: &[celox_sv_syntax::SequenceStep],
) -> Vec<celox_sv_syntax::SequenceStep> {
    let absolute = |path: &[celox_sv_syntax::SequenceStep]| {
        let mut at = 0u64;
        path.iter()
            .map(|step| {
                at += u64::from(step.delay);
                (at, step.clone())
            })
            .collect::<Vec<_>>()
    };
    let mut steps = absolute(left);
    steps.extend(absolute(right));
    // A stable sort keeps the left operand's steps of a tick first.
    steps.sort_by_key(|(at, _)| *at);
    let mut previous = 0u64;
    steps
        .into_iter()
        .map(|(at, mut step)| {
            // Too long a way is rejected by its length later.
            step.delay = u32::try_from(at - previous).unwrap_or(u32::MAX);
            previous = at;
            step
        })
        .collect()
}

/// Keep the expression depth logarithmic in the number of alternatives.
fn combine(terms: impl IntoIterator<Item = Expr>, op: BinaryOp, empty: &str) -> Expr {
    let mut terms = terms.into_iter().collect::<Vec<_>>();
    if terms.is_empty() {
        return Expr::Literal(empty.into());
    }
    while terms.len() > 1 {
        let mut next = Vec::with_capacity(terms.len().div_ceil(2));
        let mut it = terms.into_iter();
        while let Some(left) = it.next() {
            next.push(match it.next() {
                Some(right) => Expr::Binary {
                    left: Box::new(left),
                    op,
                    right: Box::new(right),
                },
                None => left,
            });
        }
        terms = next;
    }
    terms.pop().expect("nonempty")
}
pub(super) fn all(terms: impl IntoIterator<Item = Expr>) -> Expr {
    combine(terms, BinaryOp::LogicAnd, "1'b1")
}
fn any(terms: impl IntoIterator<Item = Expr>) -> Expr {
    combine(terms, BinaryOp::LogicOr, "1'b0")
}

fn not(expr: Expr) -> Expr {
    Expr::Unary {
        op: UnaryOp::LogicNot,
        expr: Box::new(expr),
    }
}

impl BodyBuilder<'_, '_, '_> {
    /// The monitor of a sequence with several ways to match, `paths`
    /// (see [`sequence_paths`]), without local variables or match items,
    /// as the consequent of an implication whose antecedent is the one way
    /// `antecedent` when that is not empty.
    ///
    /// An attempt matches at the first tick one of its ways matches, and
    /// fails at the first tick none of them can match any more (16.7,
    /// 16.12.2, 16.14.1); each tick decides the attempt of each age it
    /// reaches from the matches of the Boolean expressions of its earlier
    /// ticks, so a decided attempt needs no state of its own. A step of the
    /// antecedent that misses makes the attempt succeed vacuously; the
    /// consequent starts at the tick the antecedent ends, `|=>` having added
    /// its tick to the consequent's first delay (16.12.7).
    pub(super) fn sequence_alternatives(
        &mut self,
        paths: Vec<Vec<celox_sv_syntax::SequenceStep>>,
        antecedent: Vec<celox_sv_syntax::SequenceStep>,
    ) -> Converted<SequenceMonitor> {
        // The assertion control tasks stop new attempts while assertions are
        // off and let started ones finish (20.11). This monitor decides each
        // age from history registers alone and keeps no per-attempt state
        // to tell the two apart.
        if self.controls_assertions() {
            return Err(unsupported(
                "sequence with more than one way to match in a design that calls $assertoff or $asserton",
            ));
        }
        // The antecedent and each way as the offsets of their Boolean
        // expressions from the start.
        let offsets_of = |path: &[celox_sv_syntax::SequenceStep], start: u32| {
            let mut at = start;
            let mut steps = Vec::new();
            for step in path {
                if !step.items.is_empty() {
                    return Err(unsupported(
                        "match item in a sequence with more than one way to match",
                    ));
                }
                at = at
                    .checked_add(step.delay)
                    .ok_or_else(|| unsupported("sequence longer than 2^32 ticks"))?;
                steps.push((at, step.expression));
            }
            Ok(steps)
        };
        let antecedent = offsets_of(&antecedent, 0)?;
        // The tick the consequent starts at.
        let first = antecedent.last().map_or(0, |(at, _)| *at);
        let mut offsets: Vec<Vec<(u32, celox_sv_syntax::ExprId)>> = Vec::new();
        for path in &paths {
            offsets.push(offsets_of(path, first)?);
        }
        let ends: Vec<u32> = offsets
            .iter()
            .map(|steps| steps.last().map_or(first, |(at, _)| *at))
            .collect();
        let length = ends.iter().copied().max().unwrap_or(first);
        // The antecedent's expressions are kept as those of a way are, after
        // the ways.
        let antecedent = (!antecedent.is_empty()).then(|| {
            offsets.push(antecedent);
            offsets.len() - 1
        });
        let ticks = (length > 0).then(|| {
            self.declare(
                "ticks@sequence",
                classes::unsigned_type(length.ilog2() as usize + 1),
            )
        });
        // Each Boolean expression's match at this tick, kept for the later
        // ticks of the attempts.
        let mut bit = Type::new(TypeKind::Bit);
        bit.is_signed = false;
        let mut registers = Vec::new();
        let mut register_of = HashMap::default();
        for (_, expression) in offsets.iter().flatten() {
            if register_of.contains_key(expression) {
                continue;
            }
            let condition = self.native_scalar_value(*expression)?;
            self.concurrent_operand(&condition)?;
            registers.push(SequenceRegister {
                now: procedural_truth_condition(sampled(condition)),
                ty: bit.clone(),
                chain: Default::default(),
            });
            register_of.insert(*expression, registers.len() - 1);
        }
        // Whether way `path` of the attempt `age` ticks old has matched each
        // of its expressions that `keep` keeps, by position and tick.
        let mut matched =
            |this: &mut Self, path: usize, age: u32, keep: &dyn Fn(usize, u32) -> bool| {
                let terms = offsets[path]
                    .iter()
                    .enumerate()
                    .filter(|(index, (at, _))| keep(*index, *at))
                    .map(|(_, (at, expression))| {
                        let register = register_of[expression];
                        let ago = age - at;
                        if ago == 0 {
                            registers[register].now.clone()
                        } else {
                            Expr::Ident(this.sequence_register(&mut registers, register, ago))
                        }
                    })
                    .collect::<Vec<_>>();
                all(terms)
            };
        let upto = |tick: u32| move |_: usize, at: u32| at <= tick;
        let exists_at = |ticks: &Option<String>, age: u32| {
            ticks
                .as_ref()
                .filter(|_| age > 0)
                .map(|ticks| Expr::Binary {
                    left: Box::new(Expr::Ident(ticks.clone())),
                    op: BinaryOp::Ge,
                    right: Box::new(Expr::Literal(age.to_string())),
                })
        };
        let mut stages = Vec::new();
        // Each step of the antecedent that an attempt reaches: a miss makes
        // it succeed vacuously.
        if let Some(index) = antecedent {
            for (position, &(at, _)) in offsets[index].clone().iter().enumerate() {
                let before = matched(self, index, at, &|step, _| step < position);
                let now = matched(self, index, at, &|step, _| step == position);
                stages.push(SequenceStage {
                    alive: Some(all(exists_at(&ticks, at).into_iter().chain([before]))),
                    matched: now,
                    antecedent: true,
                    last: false,
                    calls: Vec::new(),
                    offset: at,
                });
            }
        }
        // A way can only newly match or fail when it tests an expression.
        let ages = offsets
            .iter()
            .flatten()
            .map(|(at, _)| *at)
            .filter(|at| *at >= first)
            .collect::<std::collections::BTreeSet<_>>();
        for age in ages {
            // A way that ends earlier matched before this tick.
            let mut earlier = Vec::new();
            for (path, &end) in ends.iter().enumerate() {
                if end < age {
                    earlier.push(matched(self, path, age, &upto(end)));
                }
            }
            let passed_before = any(earlier);
            // Every way ended or failed by the previous tick.
            let failed_before = if age == first {
                Expr::Literal("1'b0".into())
            } else {
                let mut dead = Vec::new();
                for (path, &end) in ends.iter().enumerate() {
                    if end >= age {
                        dead.push(not(matched(self, path, age, &upto(age - 1))));
                    }
                }
                all(dead)
            };
            let mut exists = vec![not(passed_before), not(failed_before)];
            // The consequent of an attempt whose antecedent matched.
            if let Some(index) = antecedent {
                exists.push(matched(self, index, age, &|_, _| true));
            }
            if age > 0
                && let Some(ticks) = &ticks
            {
                exists.insert(
                    0,
                    Expr::Binary {
                        left: Box::new(Expr::Ident(ticks.clone())),
                        op: BinaryOp::Ge,
                        right: Box::new(Expr::Literal(age.to_string())),
                    },
                );
            }
            let undecided = all(exists);
            let mut ending = Vec::new();
            let mut alive = Vec::new();
            for (path, &end) in ends.iter().enumerate() {
                if end == age {
                    ending.push(matched(self, path, age, &upto(age)));
                } else if end > age {
                    alive.push(matched(self, path, age, &upto(age)));
                }
            }
            let pass = any(ending);
            stages.push(SequenceStage {
                alive: Some(all([undecided.clone(), pass.clone()])),
                matched: Expr::Literal("1'b1".into()),
                antecedent: false,
                last: true,
                calls: Vec::new(),
                offset: age,
            });
            stages.push(SequenceStage {
                alive: Some(all([undecided, not(pass), not(any(alive))])),
                matched: Expr::Literal("1'b0".into()),
                antecedent: false,
                last: true,
                calls: Vec::new(),
                offset: age,
            });
        }
        let updates = self.register_updates(registers)?;
        Ok(SequenceMonitor {
            stages,
            ticks: ticks.map(|ticks| (ticks, length)),
            updates,
            start: Vec::new(),
            disabled: None,
            multiclock: None,
            unresolved: None,
        })
    }
}

#[cfg(test)]
mod tests {
    fn analyze(locals: &str, property: &str) -> Result<(), String> {
        let source = format!(
            "module Top(input bit clk, b, input bit [7:0] bus, input int i); \
             int g; function automatic int reads_g(); return g; endfunction \
             function automatic int twice(int v); return v * 2; endfunction \
             function automatic int bump(); g++; return g; endfunction \
             function automatic void note(int v); endfunction bit [7:0] mem [0:3]; \
             function automatic void fill(output int v); v = 1; endfunction \
             property p; {locals} @(posedge clk) {property}; endproperty \
             assert property (p); endmodule"
        );
        crate::analyze_source(&source, std::path::Path::new("steps.sv"))
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    /// Every value of a sequence is evaluated over the sampled values of
    /// the tick that decides it and kept for later ticks, so sampled-value
    /// functions, `$time`, other system functions, variable selects and
    /// calls of functions without side effects in any step are supported
    /// (IEEE 1800-2023 16.6, 16.10).
    #[test]
    fn values_of_earlier_steps_are_kept_from_their_ticks() {
        for (locals, property) in [
            ("", "$rose(b) ##1 b"),
            ("", "($time == 1) |-> ##1 b"),
            ("int idx;", "(1, idx = i) ##1 bus[idx]"),
            ("int x;", "(b, x = $countones(bus)) ##1 x == i"),
            ("", "b ##1 bus[i] == $countones(bus)"),
            ("", "(b, $readmemh(\"m.hex\", mem)) ##1 b"),
            ("int x;", "(b, x = twice(i)) ##1 x == i"),
            ("", "(b, note(reads_g())) ##1 b"),
        ] {
            if let Err(error) = analyze(locals, property) {
                panic!("{property}: {error}");
            }
        }
    }

    /// What a sequence cannot keep is rejected: a select of a local as an
    /// assignment target, a sampled-value function of a local, a select
    /// bound reading a local assigned in its own step, and a function with a
    /// side effect in a local's value or a call's argument (16.6).
    #[test]
    fn values_a_sequence_cannot_keep_are_rejected() {
        for (locals, property, expected) in [
            (
                "int x;",
                "(b, x[0] = 1) ##1 x",
                "select of a local variable",
            ),
            (
                "int x;",
                "(b, x = i) ##1 $rose(x)",
                "sampled-value function of a local",
            ),
            (
                "int x;",
                "(b, x = i, x = bus[x]) ##1 x",
                "select bound reading a local",
            ),
            (
                "int x;",
                "(b, x = bump()) ##1 x == i",
                "function `bump` in a concurrent assertion operand has a side effect (writes `g`)",
            ),
            (
                "",
                "(b, note(bump())) ##1 b",
                "function `bump` in a concurrent assertion operand has a side effect (writes `g`)",
            ),
            (
                "int x;",
                "(b, x = i, fill(x)) ##1 b",
                "passed to an output, inout or ref",
            ),
        ] {
            let Err(error) = analyze(locals, property) else {
                panic!("{property} is accepted");
            };
            assert!(error.contains(expected), "{property}: {error}");
        }
    }

    /// `p iff q` of two Booleans is supported as a property and as the
    /// consequent of an implication, which binds looser (IEEE 1800-2023
    /// 16.12.8, Table 16-3); an operand over cycles, a chain and a named
    /// operand are rejected.
    #[test]
    fn iff_of_booleans() {
        for property in ["b iff bus[0]", "b |-> b iff bus[0] == g"] {
            if let Err(error) = analyze("", property) {
                panic!("{property}: {error}");
            }
        }
        for property in ["b ##1 b iff b", "b iff b iff b"] {
            let source = format!(
                "module Top(input bit clk, b); assert property (@(posedge clk) {property}); endmodule"
            );
            let Err(error) = crate::analyze_source(&source, std::path::Path::new("iff.sv")) else {
                panic!("{property} is accepted");
            };
            let error = error.to_string();
            assert!(
                error.contains("iff of properties over cycles"),
                "{property}: {error}"
            );
            // A named property with it is captured unconverted.
            if let Ok(()) = analyze("", property) {
                panic!("{property} is accepted in a named property");
            }
        }
        let source = "module Top(input bit clk, a, b); sequence s; a; endsequence \
                      assert property (@(posedge clk) s iff b); endmodule";
        let Err(error) = crate::analyze_source(source, std::path::Path::new("iff.sv")) else {
            panic!("a named operand of iff is accepted");
        };
        assert!(error.to_string().contains("operand of iff"), "{error}");
    }

    /// `expect` (IEEE 1800-2023 16.17) takes a property with an explicit
    /// clock, also a named one, and rejects what its one attempt cannot
    /// decide yet.
    #[test]
    fn expect_statements() {
        let analyze = |body: &str| {
            let source = format!(
                "module Top(input bit clk, b); sequence s; b ##1 b; endsequence \
                 sequence kept; int x; (b, x = 1) ##1 x == 1; endsequence \
                 property p; @(posedge clk) b |=> b; endproperty {body} endmodule"
            );
            crate::analyze_source(&source, std::path::Path::new("expect.sv"))
                .map(|_| ())
                .map_err(|error| error.to_string())
        };
        for body in [
            "initial expect (@(posedge clk) b ##2 b);",
            "initial expect (@(posedge clk) s) else $display(\"miss\");",
            "task automatic t(int v); expect (@(posedge clk) b |=> v == 1); endtask",
            "initial expect (p);",
            "initial expect (@(posedge clk) b |-> b iff b);",
        ] {
            if let Err(error) = analyze(body) {
                panic!("{body}: {error}");
            }
        }
        for (body, expected) in [
            (
                "initial expect (b);",
                "expect statement without a clocking event",
            ),
            (
                "initial expect (@(posedge clk) disable iff (b) b);",
                "disable iff in an expect statement",
            ),
            (
                "initial expect (@(posedge clk) kept);",
                "local variable of a sequence in an expect statement",
            ),
            (
                "initial expect (@(posedge clk) (b, $display(\"m\")) ##1 b);",
                "match item in an expect statement",
            ),
        ] {
            let Err(error) = analyze(body) else {
                panic!("{body} is accepted");
            };
            assert!(error.contains(expected), "{body}: {error}");
        }
    }

    /// A declaration whose body starts with a cast of a built-in type
    /// declares no local variable.
    #[test]
    fn leading_casts_are_no_local_declarations() {
        let source = "module Top(input bit clk, b); sequence s; int'(b) ##1 b; endsequence \
                      assert property (@(posedge clk) s); endmodule";
        if let Err(error) = crate::analyze_source(source, std::path::Path::new("cast.sv")) {
            panic!("{error}");
        }
    }

    #[test]
    fn disable_conditions_do_not_infer_the_property_clock() {
        for condition in [
            "$past(a)",
            "$rose(a)",
            "$fell(a)",
            "$stable(a)",
            "$changed(a)",
            "$sampled($past(a))",
        ] {
            let source = format!(
                "module Top(input bit clk,a); assert property (@(posedge clk) disable iff ({condition}) a); endmodule"
            );
            let error = crate::analyze_source(&source, std::path::Path::new("disable-clock.sv"))
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("disable iff requires an explicit clock"),
                "{error}"
            );
        }
        crate::analyze_source("module Top(input bit clk,a); assert property (@(posedge clk) disable iff ($sampled(a)) a); endmodule", std::path::Path::new("disable-sampled.sv")).unwrap();
    }

    #[test]
    fn actions_do_not_call_suspending_or_scheduling_subroutines() {
        for (callee, action, expected) in [
            (
                "task automatic wait_tick(); #1; endtask task automatic run(); wait_tick(); endtask",
                "run();",
                "concurrent assertion action that may suspend (through `run`)",
            ),
            (
                "task automatic late(); x <= 1; endtask task automatic run(); late(); endtask",
                "run();",
                "concurrent assertion action that performs a nonblocking assignment (through `run`)",
            ),
            // A fork of the action itself or of a task it calls, unlike
            // that of a function it calls (see below).
            (
                "",
                "fork x = 1; join_none",
                "concurrent assertion action that may suspend",
            ),
            (
                "task automatic run(); fork x = 1; join_none endtask",
                "run();",
                "concurrent assertion action that may suspend (through `run`)",
            ),
            (
                "task automatic poke(); ->> e; endtask task automatic run(); poke(); endtask",
                "run();",
                "concurrent assertion action that triggers an event or controls a process (through `run`)",
            ),
            (
                "function automatic void run(); -> e; endfunction",
                "run();",
                "concurrent assertion action that triggers an event or controls a process (through `run`)",
            ),
            (
                "",
                "->> e;",
                "concurrent assertion action that triggers an event or controls a process",
            ),
            (
                "task automatic stop(); disable fork; endtask task automatic run(); stop(); endtask",
                "run();",
                "concurrent assertion action that triggers an event or controls a process (through `run`)",
            ),
            (
                "",
                "disable fork;",
                "concurrent assertion action that triggers an event or controls a process",
            ),
            (
                "",
                "#1 x = 1;",
                "concurrent assertion action that may suspend",
            ),
            // An omitted argument's default is evaluated at the call.
            (
                "mailbox #(int) mb = new; function automatic void note(int placed = mb.try_put(1)); endfunction",
                "note();",
                "concurrent assertion action that triggers an event or controls a process",
            ),
            (
                "",
                "{x, y} <= 0;",
                "concurrent assertion action that performs a nonblocking assignment",
            ),
        ] {
            for action in [action.to_owned(), format!("else {action}")] {
                let source = format!(
                    "module Top(input bit clk); int x, y; event e; {callee} assert property (@(posedge clk) x == 0) {action} endmodule"
                );
                let error = crate::analyze_source(&source, std::path::Path::new("action-call.sv"))
                    .unwrap_err()
                    .to_string();
                assert!(error.contains(expected), "{source}: {error}");
            }
        }
        crate::analyze_source(
            "module Top(input bit clk); int x; task automatic run(); x = 1; endtask always @(posedge clk) run(); assert property (@(posedge clk) x == 0) run(); endmodule",
            std::path::Path::new("action-untimed.sv"),
        )
        .unwrap();
        // Reading event or process state neither suspends nor schedules.
        crate::analyze_source(
            "module Top(input bit clk); int x; event e; function automatic bit fired(); return e.triggered; endfunction assert property (@(posedge clk) x == 0) x = e.triggered; else x = fired(); endmodule",
            std::path::Path::new("action-triggered.sv"),
        )
        .unwrap();
        // A function's `fork … join_none`, also through a task, does not
        // suspend or schedule from the action, whatever its children do:
        // when one runs, it is an error of the simulation (IEEE 1800-2023
        // 13.4.4).
        for child in ["#1 x = 1;", "x <= 1;", "-> e;", "@(e) x = 1;"] {
            let source = format!(
                "module Top(input bit clk); int x; event e; \
                 function automatic void spawn(); if (x > 1) fork {child} join_none endfunction \
                 task automatic run(); spawn(); endtask \
                 assert property (@(posedge clk) x == 0) run(); else spawn(); endmodule"
            );
            if let Err(error) =
                crate::analyze_source(&source, std::path::Path::new("action-function-fork.sv"))
            {
                panic!("{source}: {error}");
            }
        }
    }

    #[test]
    fn procedural_concurrent_assertions_require_a_matching_single_edge() {
        for body in [
            "always @(posedge clk) assert property (@(negedge clk) a);",
            "always @(posedge clk) assert property (@(posedge other) a);",
            "always @(posedge clk or posedge other) assert property (a);",
            "always @(posedge clk) if (clk) assert property (a);",
            "always @(posedge clk) begin #1; assert property (a); end",
            "always @(posedge clk) repeat (2) assert property (a);",
            "always @(posedge clk) begin automatic bit b = a; assert property (b); end",
            "always @(posedge clk) assert property (a ##1 a);",
        ] {
            let source = format!("module Top(input bit clk, other, a); {body} endmodule");
            let error = crate::analyze_source(&source, std::path::Path::new("embedded.sv"))
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("procedural concurrent assertion"),
                "{body}: {error}"
            );
        }
    }

    /// Actions are found in every body, also a subroutine's; a concurrent
    /// assertion there is procedural, which is rejected before.
    #[test]
    fn subroutine_assertions_are_procedural() {
        let error = crate::analyze_source(
            "module Top(input bit clk); int x; task automatic wait_tick(); #1; endtask task automatic check(); assert property (@(posedge clk) x == 0) wait_tick(); endtask initial check(); endmodule",
            std::path::Path::new("task-assertion.sv"),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("procedural concurrent assertion"), "{error}");
    }

    #[test]
    fn plusargs_in_concurrent_assertion_operands_and_helper_functions() {
        let analyze_plusargs = |body: &str| {
            let source = format!(
                "module Top(input bit clk, rst, a, b); int g;\n\
                 function automatic bit flag(); return $test$plusargs(\"ON\"); endfunction\n\
                 function automatic int limit();\n\
                   int v = 2;\n\
                   void'($value$plusargs(\"LIM=%d\", v));\n\
                   return v;\n\
                 endfunction\n\
                 function automatic int bad_limit();\n\
                   void'($value$plusargs(\"LIM=%d\", g));\n\
                   return g;\n\
                 endfunction\n\
                 {body}\nendmodule"
            );
            crate::analyze_source(&source, std::path::Path::new("sva_plusargs.sv"))
                .map(|_| ())
                .map_err(|error| error.to_string())
        };
        for body in [
            "assert property (@(posedge clk) $test$plusargs(\"ON\") |-> a);",
            "assert property (@(posedge clk) disable iff (rst || $test$plusargs(\"OFF\")) a |=> b);",
            "assert property (@(posedge clk) disable iff ($test$plusargs(\"OFF\")) a s_until b);",
            "assert property (@(posedge clk) flag() && (g <= limit()));",
            "property p; int x; @(posedge clk) (a, x = $test$plusargs(\"ON\")) ##1 (b == x); endproperty assert property (p);",
            "initial expect (@(posedge clk) $test$plusargs(\"ON\") |-> a);",
        ] {
            if let Err(error) = analyze_plusargs(body) {
                panic!("{body}: {error}");
            }
        }
        for (body, expected) in [
            (
                "assert property (@(posedge clk) $value$plusargs(\"LIM=%d\", g));",
                "call `$value$plusargs` in concurrent assertion operand",
            ),
            (
                "assert property (@(posedge clk) bad_limit() > 0);",
                "function `bad_limit` in a concurrent assertion operand has a side effect (writes `g`)",
            ),
        ] {
            let Err(error) = analyze_plusargs(body) else {
                panic!("{body} is accepted");
            };
            assert!(error.contains(expected), "{body}: {error}");
        }
    }
}
