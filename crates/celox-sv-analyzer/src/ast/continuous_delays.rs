//! Inertial continuous drivers, using cancellable process waits (10.3.3).
use super::*;
use crate::procedural::{EventEdge, EventItemBase, LoopKind};

mod module_path;
pub(super) use module_path::{PathChoices, PathDelay};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PropagationDelay {
    rise: u64,
    fall: u64,
    off: u64,
    per_bit: bool,
}

impl PropagationDelay {
    pub(super) fn is_zero(self) -> bool {
        self.rise == 0 && self.fall == 0 && self.off == 0
    }

    pub(super) fn per_bit(self) -> Self {
        Self {
            per_bit: true,
            ..self
        }
    }

    /// The sampled RHS is already converted to the destination width.
    /// A scalar transition to X uses the shortest delay (Table 28-9).
    /// On a vector, only all-zero and all-Z have special delays (10.3.3).
    fn amount(self, sample: &str, width: usize) -> Expr {
        let ticks = |value: u64| Expr::Literal(format!("64'd{value}"));
        if self.rise == self.fall && self.rise == self.off {
            return ticks(self.rise);
        }
        let select = |value: &str, delay, otherwise| Expr::Mux {
            condition: Box::new(Expr::Binary {
                left: Box::new(Expr::Ident(sample.into())),
                op: BinaryOp::EqCase,
                right: Box::new(Expr::Literal(format!("{width}'b{value}"))),
            }),
            then_expr: Box::new(ticks(delay)),
            else_expr: Box::new(otherwise),
        };
        let other = if width == 1 {
            select(
                "1",
                self.rise,
                ticks(self.rise.min(self.fall).min(self.off)),
            )
        } else {
            ticks(self.rise)
        };
        select("0", self.fall, select("z", self.off, other))
    }
}

pub(super) fn ticks(
    delay: &celox_sv_syntax::AssignmentDelay,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<PropagationDelay> {
    let mut value = |id| {
        timescales::constant_delay(id, tree, session, dimensions, || {
            unsupported(
                "delayed continuous assignment with nonconstant, negative or overflowing delay",
            )
        })
    };
    let (rise, fall, off) = match *delay.values.as_slice() {
        [rise] => {
            let rise = value(rise)?;
            (rise, rise, rise)
        }
        [rise, fall] => {
            let (rise, fall) = (value(rise)?, value(fall)?);
            (rise, fall, rise.min(fall))
        }
        [rise, fall, off] => (value(rise)?, value(fall)?, value(off)?),
        _ => return Err(unsupported("invalid propagation delay")),
    };
    Ok(PropagationDelay {
        rise,
        fall,
        off,
        per_bit: false,
    })
}

pub(super) fn lower(
    paths: &HashMap<usize, PathChoices>,
    tree: &AnalysisContext<'_>,
    table: &semantic_types::TyTable,
    dimensions: &PackedDimensions,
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
        let ticks = match (paths.get(&index), process.delay.take()) {
            (Some(path), None) if path.uniform() != Some(0) => DriverDelay::Path(path),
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
        if inlining::effectful(&value) {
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
        let delayed = if matches!(ticks, DriverDelay::Gate(gate) if gate.per_bit) && ty.width > 1 {
            // Bind the vector once. Each scalar instance observes its bit
            // independently and can cancel only its own pending transition.
            let input = driver.bind_input(value, ty.width, &mut intermediates);
            let initial_value = driver.process.delay_initial.take();
            let bits = (0..ty.width)
                .rev()
                .map(|bit| {
                    let index = ConstExpr::Literal(bit.to_string());
                    let bit = Expr::Select {
                        expr: Box::new(Expr::Ident(input.clone())),
                        msb: index.clone(),
                        lsb: index,
                        signed: false,
                    };
                    driver.schedule(bit, 1, false, initial_value.clone())
                })
                .collect();
            Expr::Concat(bits)
        } else {
            let initial_value = driver.process.delay_initial.take();
            driver.schedule(value, ty.width, ty.signed, initial_value)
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
    Gate(PropagationDelay),
    Path(&'a PathChoices),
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

        loop {
            let serial = *self.serial;
            *self.serial += 1;
            let name = format!("%continuous_delay{serial}_{suffix}");
            if self.dimensions.get(&name).is_none() && self.names.insert(name.clone()) {
                self.signals.push(Signal::new(name.clone(), storage));
                return name;
            }
        }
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
    ) -> Expr {
        // The parent and its fork children share module storage across waits.
        let driven = self.signal("driven", width, signed);
        let sample = self.signal("sample", width, signed);
        let mut body = Vec::new();
        let amount = match self.ticks {
            DriverDelay::Gate(delay) => delay.amount(&sample, width),
            DriverDelay::Path(path) => match path.uniform() {
                Some(ticks) => Expr::Literal(format!("64'd{ticks}")),
                None => {
                    // Use consecutive undelayed output samples (30.7). The
                    // leading edge may still be awaiting delivery or cancellation.
                    let previous = self.signal("previous", width, signed);
                    body.push(Stmt::Assign {
                        lhs: LValue::Ident(previous.clone()),
                        rhs: Expr::Ident(sample.clone()),
                        nonblocking: false,
                    });
                    path.amount(&previous, &sample)
                }
            },
        };
        body.push(Stmt::Assign {
            lhs: LValue::Ident(sample.clone()),
            rhs: value.clone(),
            nonblocking: false,
        });
        // A guard change alone does not schedule, cancel or retime a transition.
        let amount = if matches!(self.ticks, DriverDelay::Path(path) if !path.conditions.is_empty())
        {
            let captured = self.signal("path_delay", 64, false);
            body.push(Stmt::Assign {
                lhs: LValue::Ident(captured.clone()),
                rhs: amount,
                nonblocking: false,
            });
            Expr::Ident(captured)
        } else {
            amount
        };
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
                assertion_actions: false,
            });
        }
        let different = |left, right| Expr::Binary {
            left: Box::new(left),
            op: BinaryOp::NeCase,
            right: Box::new(right),
        };
        // Wait only for a change of the evaluated, sized RHS. Changes to inputs
        // that leave it unchanged must not move an already scheduled update.
        let changed = different(value.clone(), Expr::Ident(sample.clone()));
        body.push(Stmt::If {
            condition: different(Expr::Ident(sample.clone()), Expr::Ident(driven.clone())),
            then_body: vec![
                Stmt::Fork {
                    join: celox_design::ForkJoin::Any,
                    unseeded: false,
                    branches: vec![
                        vec![
                            Stmt::Delay {
                                amount,
                                ticks_per_unit: 1,
                                ticks_per_precision: 1,
                                precision_steps_per_tick: 1,
                            },
                            Stmt::Assign {
                                lhs: LValue::Ident(driven.clone()),
                                rhs: Expr::Ident(sample.clone()),
                                nonblocking: false,
                            },
                        ],
                        vec![Stmt::Wait(changed)],
                    ],
                },
                Stmt::DisableFork,
            ],
            else_body: vec![Stmt::WaitEvent(vec![EventItemBase {
                edge: EventEdge::Any,
                expr: value,
                iff: None,
            }])],
        });
        self.initial.push(InitialProcess {
            creation_order: process.creation_order,
            site: process.process_site.clone().map(|mut site| {
                site.construct = "delayed continuous assignment";
                site
            }),
            condition: process.condition.clone(),
            body: vec![Stmt::Loop {
                kind: LoopKind::Forever,
                init: Vec::new(),
                condition: None,
                step: Vec::new(),
                body,
            }],
            kind: celox_design::ProcessKind::Regular,
            validation_body: Vec::new(),
            synthetic: true,
            repeats: true,
            assertion_actions: false,
        });
        Expr::Ident(driven)
    }
}
