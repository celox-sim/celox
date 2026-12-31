//! Inertial continuous drivers (IEEE 1800-2023 10.3.3), as one static
//! process that waits for a change of the assigned value or the time the
//! pending value is due ([`ir::InitialProcess::deadline`]).
use super::*;
use crate::procedural::LoopKind;

mod module_path;
use module_path::InputPaths;
pub(super) use module_path::{PathChoices, PathDelay, PathInput, Paths, PulseLimits};

/// One slot per driven bit in increasing order, empty for undelayed bits.
pub(super) type DriverPaths = Vec<Option<Paths>>;

#[derive(Debug, Clone, PartialEq, Eq)]
enum DelayValue {
    Fixed(u64),
    Runtime(Box<Expr>),
}

impl DelayValue {
    fn ticks(&self) -> Expr {
        match self {
            Self::Fixed(ticks) => Expr::Literal(format!("64'd{ticks}")),
            Self::Runtime(expr) => (**expr).clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PropagationDelay {
    /// Keep the one, two or three authored values distinct. In particular,
    /// turn-off and X delays can depend on the same sampled expression.
    values: Vec<DelayValue>,
    per_bit: bool,
}

impl PropagationDelay {
    pub(super) fn is_zero(&self) -> bool {
        self.values
            .iter()
            .all(|d| matches!(d, DelayValue::Fixed(0)))
    }

    pub(super) fn per_bit(mut self) -> Self {
        self.per_bit = true;
        self
    }

    pub(super) fn qualify(&mut self, item: &generate::Item) {
        for value in &mut self.values {
            if let DelayValue::Runtime(expr) = value {
                item.expr(expr);
            }
        }
    }

    /// Select the needed expressions and their values with the same rule.
    /// The RHS is already sized. A scalar transition to X uses the minimum
    /// delay (Table 28-9). Only all-zero and all-Z are special on vectors
    /// (10.3.3). A two-delay turn-off also uses the minimum.
    fn amount(
        &self,
        sample: Expr,
        width: usize,
        mut capture: impl FnMut(Expr, Expr) -> Expr,
    ) -> Expr {
        if let [only] = self.values.as_slice() {
            return only.ticks();
        }
        let select = |value: &str, delay, otherwise| Expr::Mux {
            condition: Box::new(Expr::Binary {
                left: Box::new(sample.clone()),
                op: BinaryOp::EqCase,
                right: Box::new(Expr::Literal(format!("{width}'b{value}"))),
            }),
            then_expr: Box::new(delay),
            else_expr: Box::new(otherwise),
        };
        let choose = |rise, fall, off, unknown| {
            let other = if width == 1 {
                select("1", rise, unknown)
            } else {
                rise
            };
            select("0", fall, select("z", off, other))
        };
        let bit = |value: bool| Expr::Literal(if value { "1'b1" } else { "1'b0" }.into());
        let sampled = self
            .values
            .iter()
            .enumerate()
            .map(|(index, delay)| match delay {
                DelayValue::Fixed(_) => delay.ticks(),
                DelayValue::Runtime(_) => {
                    let needed = choose(
                        bit(index == 0),
                        bit(index == 1),
                        bit(index == 2 || self.values.len() == 2),
                        bit(true),
                    );
                    capture(needed, delay.ticks())
                }
            })
            .collect::<Vec<_>>();
        // Only constants and saved tick values occur in this comparison.
        let shortest = sampled
            .iter()
            .cloned()
            .reduce(|left, right| Expr::Mux {
                condition: Box::new(Expr::Binary {
                    left: Box::new(left.clone()),
                    op: BinaryOp::Lt,
                    right: Box::new(right.clone()),
                }),
                then_expr: Box::new(left),
                else_expr: Box::new(right),
            })
            .expect("one to three propagation delays");
        let off = sampled.get(2).cloned().unwrap_or_else(|| shortest.clone());
        choose(sampled[0].clone(), sampled[1].clone(), off, shortest)
    }
}

pub(super) fn ticks(
    delay: &celox_sv_syntax::AssignmentDelay,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<PropagationDelay> {
    if !(1..=3).contains(&delay.values.len()) {
        return Err(unsupported("invalid propagation delay"));
    }
    let mut values = Vec::with_capacity(delay.values.len());
    for &id in &delay.values {
        if let Some(ticks) =
            timescales::constant_propagation_ticks(id, tree, session, dimensions, false, || {
                unsupported("delayed continuous assignment with negative or overflowing delay")
            })?
        {
            values.push(DelayValue::Fixed(ticks));
            continue;
        }
        // Bind each expression in its own scope. DelayTicks preserves the
        // self-determined operand width (11.6.1) and rounds real values at
        // that scope's precision before converting to global ticks (3.14.1).
        expression_binding::check_chandle_array_operand(
            id,
            tree.declarations(),
            tree,
            session,
            dimensions,
        )?;
        let amount = expression_binding::bind(id, tree, session, dimensions)?;
        let amount = constants::substitute_expr_constants_with_parameter_literals(
            tree,
            session,
            amount,
            &dimensions.const_env,
            &dimensions.parameter_values,
        );
        values.push(DelayValue::Runtime(Box::new(Expr::Call {
            callee: Callee::System(SystemFunction::DelayTicks {
                unit_exponent: timescales::time_divisor(id, tree)?.ilog10() as u8,
                precision_exponent: timescales::precision_divisor(id, tree)?.ilog10() as u8,
                subtick_exponent: timescales::precision_steps_per_tick(id, tree)?.ilog10() as u8,
            }),
            args: vec![Some(amount)],
            arg_order: Vec::new(),
        })));
    }
    if matches!(values[0], DelayValue::Fixed(_)) && values.iter().all(|v| *v == values[0]) {
        values.truncate(1);
    }
    Ok(PropagationDelay {
        values,
        per_bit: false,
    })
}

pub(super) fn lower(
    paths: &HashMap<usize, DriverPaths>,
    tree: &AnalysisContext<'_>,
    table: &semantic_types::TyTable,
    dimensions: &PackedDimensions,
    subroutines: &[Subroutine],
    signals: &mut Vec<Signal>,
    processes: &mut Vec<CombProcess>,
    initial: &mut Vec<InitialProcess>,
) -> Converted<()> {
    if paths.is_empty() && !processes.iter().any(|process| process.delay.is_some()) {
        return Ok(());
    }
    let mut names: HashSet<_> = signals.iter().map(|s| s.name().to_owned()).collect();
    let mut intermediates = Vec::new();
    let mut serial = 0;
    for (index, process) in processes.iter_mut().enumerate() {
        let delay = process.delay.take();
        let ticks = match (paths.get(&index), delay.as_ref()) {
            (Some(bits), None) if bits.iter().flatten().any(|p| p.uniform() != Some(0)) => {
                DriverDelay::Path(bits)
            }
            (None, Some(gate)) if !gate.is_zero() => DriverDelay::Gate(gate),
            (Some(_), Some(_)) => {
                return Err(unsupported(
                    "module path combined with a distributed driver delay",
                ));
            }
            _ => continue,
        };
        let mut part_types = Vec::new();
        let (value, ty, two_state) = match process.body.as_slice() {
            [
                Stmt::Assign {
                    lhs,
                    rhs,
                    nonblocking: false,
                },
            ] => {
                let (ty, two_state) = target_type(tree, table, lhs, dimensions)?;
                (
                    coerce_procedural_assignment_rhs(tree, rhs.clone(), lhs, dimensions),
                    ty,
                    two_state,
                )
            }
            [
                Stmt::AssignConcat {
                    parts,
                    rhs,
                    nonblocking: false,
                },
            ] => {
                let mut width = 0usize;
                for part in parts {
                    let (ty, two_state) = target_type(tree, table, part, dimensions)?;
                    part_types.push((ty.width, two_state));
                    width = width
                        .checked_add(ty.width)
                        .ok_or_else(|| unsupported("delayed continuous assignment width"))?;
                }
                let signed = expr_signedness_with_return_types(
                    rhs,
                    dimensions,
                    &HashMap::default(),
                    &dimensions.function_return_types,
                )
                .unwrap_or(false);
                let value = Expr::Resize {
                    expr: Box::new(rhs.clone()),
                    width,
                    signed,
                };
                (
                    value,
                    ExprType {
                        width,
                        signed: false,
                    },
                    part_types.iter().all(|(_, two_state)| *two_state),
                )
            }
            _ => return Err(unsupported("delayed continuous assignment target")),
        };
        // bind_input evaluates the call once for the whole driver. Each
        // delayed bit then watches the bound result.
        if inlining::effectful_except(&value, |callee, args| {
            inlining::driver_call(callee, args, subroutines)
        }) {
            return Err(unsupported("delayed continuous assignment with calls"));
        }
        let mut driver = DelayedDriver {
            process,
            ticks,
            two_state,
            dimensions,
            signals,
            initial,
            names: &mut names,
            serial: &mut serial,
        };
        let value = driver.convert_concat(value, ty.width, &part_types, &mut intermediates);
        let delayed = if driver.process.three_state_gate
            && matches!(ticks, DriverDelay::Gate(_))
            && part_types.is_empty()
            && !inlining::effectful(&value)
        {
            driver.schedule_gate(ty.width, &mut intermediates)?
        } else if ty.width > 1 && !matches!(ticks, DriverDelay::Gate(gate) if !gate.per_bit) {
            // Bind the vector once. Each scalar instance observes its bit
            // independently and can cancel only its own pending transition.
            let input = driver.bind_input(value, ty.width, &mut intermediates);
            let initial_value = driver.process.delay_initial.take();
            let bits = (0..ty.width)
                .rev()
                .map(|bit| {
                    let index = ConstExpr::Literal(bit.to_string());
                    let value = Expr::Select {
                        expr: Box::new(Expr::Ident(input.clone())),
                        msb: index.clone(),
                        lsb: index,
                        signed: false,
                    };
                    if let DriverDelay::Path(bits) = ticks
                        && bits[bit]
                            .as_ref()
                            .is_none_or(|path| path.uniform() == Some(0))
                    {
                        return value;
                    }
                    driver.schedule(value, 1, false, initial_value.clone(), bit)
                })
                .collect();
            Expr::Concat(bits)
        } else {
            let initial_value = driver.process.delay_initial.take();
            // Compare the RHS and the saved sample in the same state
            // representation. In two-state simulation an X or Z expression
            // would otherwise differ from its stored value on every wake.
            let value = match value {
                Expr::Ident(_) => value,
                _ => Expr::Ident(driver.bind_input(value, ty.width, &mut intermediates)),
            };
            driver.schedule(value, ty.width, ty.signed, initial_value, 0)
        };
        match &mut process.body[0] {
            Stmt::Assign { lhs, rhs, .. } => {
                *rhs = delayed.clone();
                process.assignments = vec![Assignment::new(lhs.clone(), delayed)];
            }
            Stmt::AssignConcat { rhs, .. } => *rhs = delayed,
            _ => unreachable!(),
        }
    }
    processes.extend(intermediates);
    Ok(())
}

fn target_type(
    tree: &AnalysisContext<'_>,
    table: &semantic_types::TyTable,
    lhs: &LValue,
    dimensions: &PackedDimensions,
) -> Converted<(ExprType, bool)> {
    let name = lhs.name();
    let shape = dimensions
        .get(name)
        .ok_or_else(|| unsupported("delayed continuous assignment target"))?;
    if shape.string
        || shape.real
        || shape.class_in(table).is_some()
        || shape.chandle
        || shape.container().is_some()
        || !shape.unpacked.is_empty()
        || shape.is_unpacked_struct_in(table)
    {
        return Err(unsupported(
            "nonintegral or unpacked delayed continuous assignment",
        ));
    }
    if let LValue::Select { msb, lsb, .. } = lhs
        && [msb, lsb]
            .iter()
            .any(|expr| eval_ast_const_expr(&tree.functions, expr, &dimensions.const_env).is_none())
    {
        return Err(unsupported("dynamic delayed continuous assignment target"));
    }
    let ty = lvalue_expr_type(&tree.functions, lhs, dimensions)
        .ok_or_else(|| unsupported("delayed continuous assignment width"))?;
    let two_state = shape.is_2state
        || matches!(
            lhs,
            LValue::Select {
                is_2state: true,
                ..
            }
        );
    Ok((ty, two_state))
}

#[derive(Clone, Copy)]
enum DriverDelay<'a> {
    Gate(&'a PropagationDelay),
    Path(&'a [Option<Paths>]),
}

/// Each distinct driver has its own pending transition and cancellable wait.
struct DelayedDriver<'a> {
    process: &'a mut CombProcess,
    ticks: DriverDelay<'a>,
    two_state: bool,
    dimensions: &'a PackedDimensions,
    signals: &'a mut Vec<Signal>,
    initial: &'a mut Vec<InitialProcess>,
    names: &'a mut HashSet<String>,
    serial: &'a mut usize,
}

impl DelayedDriver<'_> {
    fn signal(&mut self, suffix: &str, width: usize, signed: bool) -> String {
        let mut storage = Type::new(if self.two_state {
            TypeKind::Bit
        } else {
            TypeKind::Logic
        });
        storage.is_signed = signed;
        storage.packed_ranges.push(PackedRange::new(
            ConstExpr::Literal((width - 1).to_string()),
            ConstExpr::Literal("0".into()),
        ));

        self.storage_signal(suffix, storage)
    }

    fn storage_signal(&mut self, suffix: &str, storage: Type) -> String {
        let name = self.next_name(suffix);
        self.signals.push(Signal::new(name.clone(), storage));
        name
    }

    fn next_name(&mut self, suffix: &str) -> String {
        loop {
            let serial = *self.serial;
            *self.serial += 1;
            let name = format!("%continuous_delay{serial}_{suffix}");
            if self.dimensions.get(&name).is_none() && self.names.insert(name.clone()) {
                return name;
            }
        }
    }

    /// Resolve the undelayed primitive on a private wire. Store its
    /// strength byte and logic bit in the same inertial event (28.12.2,
    /// 28.16). In particular L -> H changes an output even though both
    /// levels read as logic X. Each array element has its own event.
    fn schedule_gate(
        &mut self,
        width: usize,
        intermediates: &mut Vec<CombProcess>,
    ) -> Converted<Expr> {
        let raw = self.next_name("gate");
        let strength = format!("@strength:{raw}");
        let bits = width
            .checked_mul(8)
            .ok_or_else(|| unsupported("net strength storage exceeds addressable memory"))?;
        self.signals.push(Signal::new_net(
            raw.clone(),
            procedural::vector_type(width, false),
        ));
        self.signals
            .push(Signal::new(strength.clone(), classes::unsigned_type(bits)));
        let mut gate = self.process.clone();
        let [Stmt::Assign { lhs, rhs, .. }] = gate.body.as_mut_slice() else {
            return Err(unsupported("delayed gate driver"));
        };
        *lhs = LValue::Ident(raw.clone());
        gate.assignments = vec![Assignment::new(lhs.clone(), rhs.clone())];
        intermediates.push(gate);

        let unknown = Expr::Literal("1'bx".into());
        let drive = self
            .process
            .drive_strength
            .unwrap_or(crate::ir::DriveStrength::STRONG);
        let initial = Expr::Concat(vec![driven_strength(&unknown, drive), unknown]);
        let select = |expr, high: usize, low: usize| Expr::Select {
            expr: Box::new(expr),
            msb: ConstExpr::Literal(high.to_string()),
            lsb: ConstExpr::Literal(low.to_string()),
            signed: false,
        };
        let mut lanes = Vec::with_capacity(width);
        for bit in (0..width).rev() {
            let input = Expr::Concat(vec![
                select(Expr::Ident(strength.clone()), bit * 8 + 7, bit * 8),
                select(Expr::Ident(raw.clone()), bit, bit),
            ]);
            let input = self.bind_input(input, 9, intermediates);
            let payload = self.schedule(Expr::Ident(input), 9, false, Some(initial.clone()), bit);
            // The frontend uses the upper byte of this same payload when
            // joining several drivers or observing a gate's strength.
            lanes.push(select(payload, 0, 0));
        }
        Ok(if lanes.len() == 1 {
            lanes.pop().unwrap()
        } else {
            Expr::Concat(lanes)
        })
    }

    fn bind_input(
        &mut self,
        value: Expr,
        width: usize,
        intermediates: &mut Vec<CombProcess>,
    ) -> String {
        let input = self.signal("input", width, false);
        intermediates.push(CombProcess::new(
            CombProcessKind::ContinuousAssign,
            self.process.condition.clone(),
            vec![Assignment::new(LValue::Ident(input.clone()), value)],
        ));
        input
    }

    /// Compare the value that the parts would actually receive (10.3.3).
    /// A change to an X/Z bit that still assigns zero cannot replace an event.
    fn convert_concat(
        &mut self,
        value: Expr,
        width: usize,
        parts: &[(usize, bool)],
        intermediates: &mut Vec<CombProcess>,
    ) -> Expr {
        if !parts.iter().any(|(_, two_state)| *two_state) {
            return value;
        }
        let convert = |value| Expr::Unary {
            op: UnaryOp::ToTwoState,
            expr: Box::new(value),
        };
        if self.two_state {
            return convert(value);
        }
        let input = self.bind_input(value, width, intermediates);
        let mut end = width;
        let mut converted = Vec::with_capacity(parts.len());
        for &(part_width, two_state) in parts {
            let start = end - part_width;
            let slice = Expr::Select {
                expr: Box::new(Expr::Ident(input.clone())),
                msb: ConstExpr::Literal((end - 1).to_string()),
                lsb: ConstExpr::Literal(start.to_string()),
                signed: false,
            };
            converted.push(if two_state { convert(slice) } else { slice });
            end = start;
        }
        Expr::Concat(converted)
    }

    fn schedule(
        &mut self,
        value: Expr,
        width: usize,
        signed: bool,
        initial_value: Option<Expr>,
        bit: usize,
    ) -> Expr {
        // Module storage preserves the pending transition across checkpoints.
        let driven = self.signal("driven", width, signed);
        let sample = self.signal("sample", width, signed);
        let due = self.storage_signal(
            "due",
            classes::unsigned_type(celox_design::PROCESS_DEADLINE_WIDTH),
        );
        let mut changed_body = Vec::new();
        let mut schedule = Vec::new();
        // Net and three-state gate delays carry a strength byte alongside
        // the logic bit.
        // Only the scalar logic value selects a delay (28.16, Table 28-9).
        let (transition, logic_width) =
            if self.process.net_delay || (self.process.three_state_gate && width == 9) {
                (
                    Expr::Select {
                        expr: Box::new(Expr::Ident(sample.clone())),
                        msb: ConstExpr::Literal("0".into()),
                        lsb: ConstExpr::Literal("0".into()),
                        signed: false,
                    },
                    1,
                )
            } else {
                (Expr::Ident(sample.clone()), width)
            };
        let binary = |left, op, right| Expr::Binary {
            left: Box::new(left),
            op,
            right: Box::new(right),
        };
        let ident = |name: &String| Expr::Ident(name.clone());
        let assign = |name: &String, rhs| Stmt::Assign {
            lhs: LValue::Ident(name.clone()),
            rhs,
            nonblocking: false,
        };
        let now = Expr::Call {
            callee: Callee::System(SystemFunction::Time),
            // In ticks of the global precision.
            args: vec![Some(Expr::Literal("64'd1".into()))],
            arg_order: Vec::new(),
        };
        let mut paths = module_path::Sampling::default();
        let mut propagation = None;
        let mut error_window = None;
        let mut show_cancelled = None;
        let amount = match self.ticks {
            DriverDelay::Gate(delay) => delay.amount(transition, logic_width, |condition, rhs| {
                // A dynamic operand can feed several paths through a minimum.
                // Sample it just once, and only for a transition that uses it.
                let name = self.storage_signal(
                    "ticks",
                    classes::unsigned_type(celox_design::PROCESS_DELAY_WIDTH),
                );
                schedule.push(Stmt::If {
                    condition,
                    then_body: vec![Stmt::Assign {
                        lhs: LValue::Ident(name.clone()),
                        rhs,
                        nonblocking: false,
                    }],
                    else_body: Vec::new(),
                });
                Expr::Ident(name)
            }),
            DriverDelay::Path(bits) => {
                let path = bits[bit].as_ref().expect("only delayed bits are scheduled");
                show_cancelled = path.show_cancelled;
                match path.uniform() {
                    Some(ticks) => {
                        if let InputPaths::Shared(path) = &path.inputs
                            && let Some(limit) = path.pulse_limit
                        {
                            propagation = Some(ticks - limit.error);
                            if limit.error > limit.reject {
                                error_window = Some((limit.error - limit.reject, path.on_detect));
                            }
                            Expr::Literal(format!("64'd{}", limit.error))
                        } else {
                            Expr::Literal(format!("64'd{ticks}"))
                        }
                    }
                    None => {
                        // Use consecutive undelayed output samples (30.7). The
                        // leading edge may still be awaiting delivery or cancellation.
                        let previous = self.signal("previous", width, signed);
                        changed_body.push(Stmt::Assign {
                            lhs: LValue::Ident(previous.clone()),
                            rhs: Expr::Ident(sample.clone()),
                            nonblocking: false,
                        });
                        match &path.inputs {
                            InputPaths::Shared(path) => path.amount(&previous, &sample),
                            InputPaths::Individual(paths_by_input) => paths.select(
                                self,
                                paths_by_input,
                                &previous,
                                &sample,
                                &now,
                                &mut schedule,
                            ),
                        }
                    }
                }
            }
        };
        // Wait until the error limit before forwarding a stable edge.
        // A trailing edge in the error window filters the pulse to X
        // instead. The remaining delay preserves each accepted edge.
        let mut deadline = |name| {
            self.storage_signal(
                name,
                classes::unsigned_type(celox_design::PROCESS_DEADLINE_WIDTH),
            )
        };
        let leading = show_cancelled.map(|_| deadline("leading"));
        let pending = (show_cancelled == Some(false) || matches!(error_window, Some((_, false))))
            .then(|| (deadline("x_due"), deadline("next_due")));
        let output = propagation
            .filter(|&delay| delay != 0)
            .map(|delay| (self.signal("propagated", width, signed), delay));
        let process = &self.process;
        // A value the target has before the first delay ends, such as the
        // initial value of a sequential UDP (29.3.3), starts both.
        if let Some(value) = initial_value {
            self.initial.push(InitialProcess {
                creation_order: process.creation_order,
                site: None,
                condition: process.condition.clone(),
                body: [&driven, &sample]
                    .into_iter()
                    .map(|name| Stmt::Assign {
                        lhs: LValue::Ident(name.clone()),
                        rhs: value.clone(),
                        nonblocking: false,
                    })
                    .collect(),
                kind: celox_design::ProcessKind::Initializer,
                validation_body: Vec::new(),
                synthetic: true,
                repeats: false,
                assertion_clock_uses: AssertionClockUses::default(),
                assertion_actions: false,
                arms_before_initial: false,
                deadline: None,
            });
        }
        let forever = |body| {
            vec![Stmt::Loop {
                kind: LoopKind::Forever,
                init: Vec::new(),
                condition: None,
                step: Vec::new(),
                body,
            }]
        };
        let site = process.process_site.clone().map(|mut site| {
            site.construct = "delayed continuous assignment";
            site
        });
        // `{1'b1, time}`: due at `time`; zero: nothing is due. The 64-bit
        // sum in a concatenation wraps past the end of simulation time.
        let never = Expr::Literal(format!("{}'d0", celox_design::PROCESS_DEADLINE_WIDTH));
        let armed = |time| Expr::Concat(vec![Expr::Literal("1'b1".into()), time]);
        // A change of the evaluated, sized value (a change of its inputs that
        // leaves it unchanged moves nothing) is due `ticks` later; one undoing
        // the pending one before then cancels it, and of several pending the
        // last is applied (inertial delay, 10.3.3). The process waits for the
        // next change or the time a value is due, whichever comes first: the
        // schedulers wake it at `due` too, and a new `due` replaces the time
        // they wait for, so a cancelled update leaves no event. A `due` past
        // the end of simulation time wraps to an earlier time, which the
        // wait does not take as due: the schedulers report the overflow.
        // Only showcancelled needs the delay of a cancellation. Changes to the delay
        // alone must never shift a pending deadline (10.3.2, 10.3.3).
        schedule.push(assign(
            &due,
            armed(binary(now.clone(), BinaryOp::Add, amount)),
        ));
        let mut must_schedule = binary(ident(&sample), BinaryOp::NeCase, ident(&driven));
        if let Some((window, _)) = error_window {
            // Exact error-limit ties have already delivered the leading
            // edge and disarmed due. A pending leading edge qualifies for
            // X from due - (error - reject), inclusive (30.7, 30.7.4.1).
            let threshold = binary(
                ident(&due),
                BinaryOp::Sub,
                Expr::Literal(format!("64'd{window}")),
            );
            let mut filtered = binary(
                binary(ident(&due), BinaryOp::Ne, never.clone()),
                BinaryOp::LogicAnd,
                binary(threshold, BinaryOp::Le, armed(now.clone())),
            );
            let event = if let Some((x_due, _)) = &pending {
                // Only the first X needs a slot. Later X events precede
                // the next stable transition and cannot change the value.
                filtered = binary(
                    filtered,
                    BinaryOp::LogicAnd,
                    binary(ident(x_due), BinaryOp::Eq, never.clone()),
                );
                assign(x_due, ident(&due))
            } else {
                assign(&driven, Expr::Literal("1'bx".into()))
            };
            changed_body.push(Stmt::If {
                condition: filtered,
                then_body: vec![event],
                else_body: Vec::new(),
            });
        }
        // Even a return to the driven value must recover from X.
        if let Some((x_due, _)) = &pending {
            must_schedule = binary(
                must_schedule,
                BinaryOp::LogicOr,
                binary(ident(x_due), BinaryOp::Ne, never.clone()),
            );
        }
        changed_body.push(assign(&sample, value.clone()));
        if let Some(leading) = leading {
            // A return to the driven value can precede the pending
            // transition. Compute the trailing time once to compare them.
            changed_body.push(assign(&leading, ident(&due)));
            changed_body.extend(schedule);
            changed_body.push(module_path::show_cancelled(
                &leading,
                &due,
                &driven,
                pending.as_ref().map(|(x, _)| x.as_str()),
                must_schedule,
                never.clone(),
            ));
        } else {
            changed_body.push(Stmt::If {
                condition: must_schedule,
                then_body: schedule,
                else_body: vec![assign(&due, never.clone())],
            });
        }
        let mut wake = binary(
            binary(value.clone(), BinaryOp::NeCase, ident(&sample)),
            BinaryOp::LogicOr,
            binary(ident(&due), BinaryOp::Eq, armed(now.clone())),
        );
        // A full path can monitor every bit of an annotated input bus.
        if !paths.changes.is_empty() {
            let changed = array_reductions::balanced_fold(BinaryOp::LogicOr, paths.changes);
            wake = binary(wake, BinaryOp::LogicOr, changed);
        }
        if let Some((x_due, _)) = &pending {
            wake = binary(
                wake,
                BinaryOp::LogicOr,
                binary(ident(x_due), BinaryOp::Eq, armed(now.clone())),
            );
        }
        let mut cycle = vec![Stmt::Wait(wake)];
        cycle.extend(paths.capture);
        if let Some((x_due, _)) = &pending {
            let mut corrupt = vec![
                assign(&driven, Expr::Literal("1'bx".into())),
                assign(x_due, never.clone()),
            ];
            if let Some((target, delay)) = &output {
                corrupt.push(module_path::propagate(&driven, target, *delay));
            }
            cycle.push(Stmt::If {
                condition: binary(ident(x_due), BinaryOp::Eq, armed(now.clone())),
                then_body: corrupt,
                else_body: Vec::new(),
            });
        }
        let mut deliver = vec![assign(&driven, ident(&sample)), assign(&due, never.clone())];
        if let Some((target, delay)) = &output {
            deliver.push(module_path::propagate(&sample, target, *delay));
        }
        if propagation.is_some() {
            // A pulse ending exactly at the limit qualifies. Commit its
            // leading edge before observing the simultaneous trailing edge.
            cycle.push(Stmt::If {
                condition: binary(ident(&due), BinaryOp::Eq, armed(now.clone())),
                then_body: std::mem::take(&mut deliver),
                else_body: Vec::new(),
            });
        }
        cycle.push(Stmt::If {
            condition: binary(value.clone(), BinaryOp::NeCase, ident(&sample)),
            then_body: changed_body,
            else_body: if paths.watch_inputs || pending.is_some() {
                // A change to an input or a transition to X can wake
                // the process before the stable value is due.
                vec![Stmt::If {
                    condition: binary(ident(&due), BinaryOp::Eq, armed(now)),
                    then_body: deliver,
                    else_body: Vec::new(),
                }]
            } else {
                deliver
            },
        });
        let deadline = if let Some((x_due, next_due)) = pending {
            // A pending X belongs to an earlier edge than the sample.
            cycle.push(assign(
                &next_due,
                Expr::Mux {
                    condition: Box::new(binary(ident(&x_due), BinaryOp::Ne, never)),
                    then_expr: Box::new(ident(&x_due)),
                    else_expr: Box::new(ident(&due)),
                },
            ));
            next_due
        } else {
            due
        };
        let mut body = paths.descriptors;
        body.extend(forever(cycle));
        // `due` starts at zero: the first wait finds it due, applies the
        // value the target already has and waits with nothing due.
        self.initial.push(InitialProcess {
            creation_order: process.creation_order,
            site,
            condition: process.condition.clone(),
            body,
            kind: celox_design::ProcessKind::Regular,
            validation_body: Vec::new(),
            synthetic: true,
            repeats: true,
            assertion_clock_uses: AssertionClockUses::default(),
            assertion_actions: false,
            arms_before_initial: false,
            deadline: Some(deadline),
        });
        Expr::Ident(output.map_or(driven, |(target, _)| target))
    }
}
