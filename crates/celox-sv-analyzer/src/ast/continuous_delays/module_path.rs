//! Module path transitions, IEEE 1800-2023 Tables 30-2 and 30-3.
use super::*;
use celox_sv_syntax::TimingEdge;

/// Rows select the old sample, columns the new, both in 0, 1, Z, X order.
/// Diagonal entries are never scheduled and repeat a neighboring delay.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::ast) struct PathDelay([[u64; 4]; 4]);

impl PathDelay {
    /// Simultaneously active paths compete separately for every transition.
    /// Compute the X transitions before comparing the tables (30.5.3).
    pub(in crate::ast) fn minimize(&mut self, other: &Self) {
        for (entry, candidate) in self.0.iter_mut().flatten().zip(other.0.iter().flatten()) {
            *entry = (*entry).min(*candidate);
        }
    }

    pub(in crate::ast) fn new(values: &[u64]) -> Converted<Self> {
        let [t01, t10, t0z, tz1, t1z, tz0] = match *values {
            [t] => return Ok(Self([[t; 4]; 4])),
            [rise, fall] => [rise, fall, rise, rise, fall, fall],
            [rise, fall, off] => [rise, fall, off, rise, off, fall],
            [a, b, c, d, e, f, ..] if matches!(values.len(), 6 | 12) => [a, b, c, d, e, f],
            _ => {
                return Err(AnalyzerError::Parse(
                    "invalid module path delay count".into(),
                ));
            }
        };
        let [t0x, tx1, t1x, tx0, txz, tzx] = if let Some(&[a, b, c, d, e, f]) = values.get(6..) {
            [a, b, c, d, e, f]
        } else {
            [
                t01.min(t0z),
                t01.max(tz1),
                t10.min(t1z),
                t10.max(tz0),
                t0z.max(t1z),
                tz1.min(tz0),
            ]
        };
        Ok(Self([
            [t01, t01, t0z, t0x],
            [t10, t10, t1z, t1x],
            [tz0, tz1, tz0, tzx],
            [tx0, tx1, txz, tx0],
        ]))
    }
}

/// Specify-block pulse thresholds after conversion to simulation ticks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::ast) struct PulseLimits {
    pub reject: u64,
    pub error: u64,
}

/// Active delays compete for each transition. The ifnone delay applies only
/// if every condition is false, even if it would be the shorter delay.
#[derive(Default)]
pub(in crate::ast) struct PathChoices {
    pub(in crate::ast) pulse_limit: Option<PulseLimits>,
    pub(in crate::ast) on_detect: bool,
    pub(in crate::ast) edge: Option<TimingEdge>,
    pub(in crate::ast) unconditional: Option<PathDelay>,
    pub(in crate::ast) ifnone: Option<PathDelay>,
    pub(in crate::ast) conditions: Vec<(Expr, PathDelay)>,
}

impl PathChoices {
    pub(super) fn uniform(&self) -> Option<u64> {
        if !self.conditions.is_empty() {
            return None;
        }
        let table = &self.unconditional.as_ref().or(self.ifnone.as_ref())?.0;
        let first = table[0][0];
        table.iter().flatten().all(|d| *d == first).then_some(first)
    }

    fn transition(&self, old: usize, new: usize) -> Expr {
        let ticks = |n| Expr::Literal(format!("64'd{n}"));
        let unconditional = self.unconditional.as_ref().map(|d| d.0[old][new]);
        let fallback = unconditional.or_else(|| self.ifnone.as_ref().map(|d| d.0[old][new]));
        let mut choices = self
            .conditions
            .iter()
            .map(|(guard, d)| (d.0[old][new], guard))
            .filter(|(n, _)| unconditional.is_none_or(|base| *n < base))
            .collect::<Vec<_>>();
        choices.sort_unstable_by_key(|(n, _)| std::cmp::Reverse(*n));
        choices
            .into_iter()
            .fold(ticks(fallback.unwrap_or(0)), |rest, (n, guard)| Expr::Mux {
                condition: Box::new(guard.clone()),
                then_expr: Box::new(ticks(n)),
                else_expr: Box::new(rest),
            })
    }

    pub(super) fn amount(&self, previous: &str, sample: &str) -> Expr {
        select_transition(previous, sample, |old, new| self.transition(old, new))
    }
}

fn select_transition(
    previous: &str,
    sample: &str,
    transition: impl Fn(usize, usize) -> Expr,
) -> Expr {
    let select = |name: &str, [zero, one, z, x]: [Expr; 4]| {
        [("z", z), ("1", one), ("0", zero)]
            .into_iter()
            .fold(x, |rest, (state, value)| {
                if value == rest {
                    return rest;
                }
                Expr::Mux {
                    condition: Box::new(Expr::Binary {
                        left: Box::new(Expr::Ident(name.into())),
                        op: BinaryOp::EqCase,
                        right: Box::new(Expr::Literal(format!("1'b{state}"))),
                    }),
                    then_expr: Box::new(value),
                    else_expr: Box::new(rest),
                }
            })
    };
    select(
        previous,
        std::array::from_fn(|old| select(sample, std::array::from_fn(|new| transition(old, new)))),
    )
}

/// A contiguous part of an input port. Parallel paths and inputs that
/// can be annotated independently by SDF watch one bit at a time.
#[derive(PartialEq, Eq)]
pub(in crate::ast) struct PathInput {
    pub(in crate::ast) name: String,
    pub(in crate::ast) width: usize,
    pub(in crate::ast) bounds: (i128, i128),
    pub(in crate::ast) whole: bool,
    pub(in crate::ast) indexed: bool,
}

impl PathInput {
    fn value(&self) -> Expr {
        let port = Expr::Ident(self.name.clone());
        if self.whole {
            return port;
        }
        Expr::Select {
            expr: Box::new(port),
            msb: parameters::const_expr_from_i128(self.bounds.0),
            lsb: parameters::const_expr_from_i128(self.bounds.1),
            signed: false,
        }
    }
}

pub(in crate::ast) struct Paths {
    pub(super) inputs: InputPaths,
    /// Some(on_detect) when a negative pulse must be displayed as X.
    pub(in crate::ast) show_cancelled: Option<bool>,
}
pub(super) enum InputPaths {
    Shared(Box<PathChoices>),
    Individual(IndividualPaths),
}

pub(in crate::ast) struct IndividualPaths {
    inputs: Vec<(PathInput, PathChoices)>,
    destination: String,
    destination_bit: Option<i128>,
    sdf_scale: Option<(u64, u64)>,
    watch_inputs: bool,
}

impl Paths {
    pub(in crate::ast) fn set_pulse_limit(
        &mut self,
        limit: PulseLimits,
        on_detect: bool,
    ) -> Converted<()> {
        let InputPaths::Shared(path) = &mut self.inputs else {
            return Err(unsupported(
                "PATHPULSE$ with individually selected module paths",
            ));
        };
        let Some(delay) = path.uniform() else {
            return Err(unsupported("PATHPULSE$ with nonuniform module path delays"));
        };
        if limit.error > delay {
            return Err(unsupported(
                "PATHPULSE$ limit longer than the module path delay",
            ));
        }
        if on_detect && limit.error != limit.reject && limit.error < delay {
            return Err(unsupported(
                "pulsestyle_ondetect with a shorter error limit than the path delay",
            ));
        }
        path.on_detect = on_detect;
        path.pulse_limit = Some(limit);
        Ok(())
    }

    pub(in crate::ast) fn new(
        mut inputs: Vec<(PathInput, PathChoices)>,
        destination: &str,
        destination_bit: Option<i128>,
        sdf_scale: Option<(u64, u64)>,
        covered: bool,
    ) -> Self {
        // Equal paths need no source tracking, unless annotation can
        // change them independently later (including a declared zero).
        let first = &inputs[0].1;
        let inputs = if covered
            && sdf_scale.is_none()
            && inputs.iter().all(|(_, path)| path.edge.is_none())
            && inputs.iter().skip(1).all(|(_, other)| {
                first.unconditional == other.unconditional
                    && first.ifnone == other.ifnone
                    && first.conditions.len() == other.conditions.len()
                    && first
                        .conditions
                        .iter()
                        .all(|pair| other.conditions.contains(pair))
            }) {
            InputPaths::Shared(Box::new(inputs.swap_remove(0).1))
        } else {
            InputPaths::Individual(IndividualPaths {
                // An uncovered input can change the output on its own. A
                // lone declared path must still be active to apply its delay.
                watch_inputs: !covered || inputs.len() != 1 || first.edge.is_some(),
                inputs,
                destination: destination.into(),
                destination_bit,
                sdf_scale,
            })
        };
        Self {
            inputs,
            show_cancelled: None,
        }
    }

    pub(in crate::ast) fn uniform(&self) -> Option<u64> {
        match &self.inputs {
            InputPaths::Shared(path) => path.uniform(),
            InputPaths::Individual(_) => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Sampling {
    pub(super) descriptors: Vec<Stmt>,
    pub(super) changes: Vec<Expr>,
    pub(super) capture: Vec<Stmt>,
    pub(super) watch_inputs: bool,
}

fn binary(left: Expr, op: BinaryOp, right: Expr) -> Expr {
    Expr::Binary {
        left: Box::new(left),
        op,
        right: Box::new(right),
    }
}

fn assign(name: &str, rhs: Expr) -> Stmt {
    Stmt::Assign {
        lhs: LValue::Ident(name.into()),
        rhs,
        nonblocking: false,
    }
}

/// A second edge scheduled before the first turns the interval between
/// them into X. The return to the new sample is due at the later time.
/// On-detect includes a tie, so even coincident edges can give a visible
/// interval from detection to delivery (30.7.4.2, Figures 30-7 to 30-9).
pub(super) fn show_cancelled(
    leading: &str,
    due: &str,
    driven: &str,
    x_due: Option<&str>,
    must_schedule: Expr,
    never: Expr,
) -> Stmt {
    let id = |name: &str| Expr::Ident(name.into());
    let (test, event) = if let Some(x_due) = x_due {
        let earlier = binary(
            binary(id(x_due), BinaryOp::Eq, never.clone()),
            BinaryOp::LogicOr,
            binary(id(due), BinaryOp::Lt, id(x_due)),
        );
        (
            BinaryOp::Lt,
            Stmt::If {
                condition: earlier,
                then_body: vec![assign(x_due, id(due))],
                else_body: Vec::new(),
            },
        )
    } else {
        (BinaryOp::Le, assign(driven, Expr::Literal("1'bx".into())))
    };
    Stmt::If {
        // An unarmed leading deadline is zero, below every armed due time.
        condition: binary(id(due), test, id(leading)),
        then_body: vec![event, assign(due, id(leading))],
        else_body: vec![Stmt::If {
            condition: must_schedule,
            then_body: Vec::new(),
            else_body: vec![assign(due, never)],
        }],
    }
}

/// The rejection window has elapsed. Capture the accepted bit now and
/// deliver it independently after the remaining path delay (30.7.1).
/// A subsequent edge can qualify while this one is still in flight.
/// Each branch carries its own literal, so no later input change can
/// overwrite the value awaiting delivery.
pub(super) fn propagate(sample: &str, target: &str, delay: u64) -> Stmt {
    let bit = |value| Expr::Literal(format!("1'b{value}"));
    let deliver = |value| Stmt::Fork {
        join: celox_design::ForkJoin::None,
        unseeded: true,
        branches: vec![vec![
            Stmt::Delay {
                amount: Expr::Literal(format!("64'd{delay}")),
                ticks_per_unit: 1,
                ticks_per_precision: 1,
                precision_steps_per_tick: 1,
            },
            assign(target, bit(value)),
        ]],
    };
    ['z', '1', '0']
        .into_iter()
        .fold(deliver('x'), |other, value| Stmt::If {
            condition: binary(Expr::Ident(sample.into()), BinaryOp::EqCase, bit(value)),
            then_body: vec![deliver(value)],
            else_body: vec![other],
        })
}

impl Sampling {
    // Input changes that leave the output unchanged still participate in
    // ties within the same time slot (30.5.3). Observe the input even if
    // the continuous driver has not yet propagated its new value.
    fn active(
        &mut self,
        driver: &mut DelayedDriver<'_>,
        input: &PathInput,
        edge: TimingEdge,
        now: &Expr,
    ) -> Expr {
        self.watch_inputs = true;
        let mut storage = Type::new(TypeKind::Logic);
        if input.width > 1 {
            storage.packed_ranges.push(PackedRange::new(
                ConstExpr::Literal((input.width - 1).to_string()),
                ConstExpr::Literal("0".into()),
            ));
        }
        let saved = driver.storage_signal("source", storage);
        let last = driver.storage_signal(
            "changed",
            classes::unsigned_type(celox_design::PROCESS_DEADLINE_WIDTH),
        );
        // A separate validity bit distinguishes a time-zero transition
        // from an input that has never changed.
        let stamp = Expr::Concat(vec![Expr::Literal("1'b1".into()), now.clone()]);
        let change = binary(input.value(), BinaryOp::NeCase, Expr::Ident(saved.clone()));
        // A posedge starts at 0 or ends at 1, and a negedge starts
        // at 1 or ends at 0. A change between X and Z is neither.
        let transition = |from: &str, to: &str| {
            binary(
                binary(
                    Expr::Ident(saved.clone()),
                    BinaryOp::EqCase,
                    Expr::Literal(from.into()),
                ),
                BinaryOp::LogicOr,
                binary(input.value(), BinaryOp::EqCase, Expr::Literal(to.into())),
            )
        };
        let mut capture = Vec::new();
        let record = assign(&last, stamp.clone());
        let pos = || transition("1'b0", "1'b1");
        let neg = || transition("1'b1", "1'b0");
        capture.push(match edge {
            TimingEdge::Any => record,
            _ => Stmt::If {
                condition: match edge {
                    TimingEdge::Pos => pos(),
                    TimingEdge::Neg => neg(),
                    _ => binary(pos(), BinaryOp::LogicOr, neg()),
                },
                then_body: vec![record],
                // A later delta can change this same input in the opposite
                // direction without advancing the simulation clock.
                else_body: vec![assign(&last, Expr::Literal("1'b0".into()))],
            },
        });
        capture.push(assign(&saved, input.value()));
        self.changes.push(change.clone());
        self.capture.push(Stmt::If {
            condition: change,
            then_body: capture,
            else_body: Vec::new(),
        });
        binary(Expr::Ident(last), BinaryOp::Eq, stamp)
    }

    pub(super) fn select(
        &mut self,
        driver: &mut DelayedDriver<'_>,
        paths: &IndividualPaths,
        previous: &str,
        sample: &str,
        now: &Expr,
        schedule: &mut Vec<Stmt>,
    ) -> Expr {
        let selected = driver.storage_signal("selected", classes::unsigned_type(64));
        let found = driver.storage_signal("active", classes::unsigned_type(1));
        schedule.push(assign(&selected, Expr::Literal("64'd0".into())));
        schedule.push(assign(&found, Expr::Literal("1'b0".into())));
        // The input/edge pairs are in source order from the BTreeMap.
        // An ifnone path is simple, but the conditions that disable it
        // may be edge-sensitive (30.4.4.4). Group by terminal first.
        for group in paths.inputs.chunk_by(|a, b| a.0 == b.0) {
            let inputs = group
                .iter()
                .map(|(input, choices)| {
                    let active = if !paths.watch_inputs {
                        Expr::Literal("1'b1".into())
                    } else {
                        self.active(driver, input, choices.edge.unwrap_or(TimingEdge::Any), now)
                    };
                    (input, choices, active)
                })
                .collect::<Vec<_>>();
            let fallback = inputs
                .iter()
                .flat_map(|(_, choices, active)| {
                    choices.conditions.iter().map(move |(guard, _)| {
                        binary(active.clone(), BinaryOp::LogicAnd, guard.clone())
                    })
                })
                .reduce(|a, b| binary(a, BinaryOp::LogicOr, b))
                .map(|guard| Expr::Unary {
                    op: UnaryOp::LogicNot,
                    expr: Box::new(guard),
                });
            for (input, choices, active) in inputs {
                let paths_for_input = choices
                    .conditions
                    .iter()
                    .map(|(guard, delay)| (Some(guard), delay))
                    .chain(choices.unconditional.iter().map(|delay| (None, delay)))
                    .chain(
                        choices
                            .ifnone
                            .iter()
                            .map(|delay| (fallback.as_ref(), delay)),
                    );
                for (guard, delay) in paths_for_input {
                    let condition = match guard {
                        Some(guard) => binary(active.clone(), BinaryOp::LogicAnd, guard.clone()),
                        None => active.clone(),
                    };
                    let ticks = if let Some(scale) = paths.sdf_scale {
                        let table = self.table(driver, input, paths, choices.edge, scale, delay);
                        select_transition(previous, sample, |old, new| {
                            table_entry(&table, old, new)
                        })
                    } else {
                        select_transition(previous, sample, |old, new| {
                            Expr::Literal(format!("64'd{}", delay.0[old][new]))
                        })
                    };
                    let candidate = driver.storage_signal("candidate", classes::unsigned_type(64));
                    let earlier = binary(
                        Expr::Ident(candidate.clone()),
                        BinaryOp::Lt,
                        Expr::Ident(selected.clone()),
                    );
                    let first = binary(
                        Expr::Ident(found.clone()),
                        BinaryOp::Eq,
                        Expr::Literal("1'b0".into()),
                    );
                    schedule.push(Stmt::If {
                        condition,
                        then_body: vec![
                            assign(&candidate, ticks),
                            Stmt::If {
                                condition: binary(first, BinaryOp::LogicOr, earlier),
                                then_body: vec![
                                    assign(&selected, Expr::Ident(candidate)),
                                    assign(&found, Expr::Literal("1'b1".into())),
                                ],
                                else_body: Vec::new(),
                            },
                        ],
                        else_body: Vec::new(),
                    });
                }
            }
        }
        Expr::Ident(selected)
    }

    // Keep the twelve entries in ordinary instance state, including across
    // checkpoints. The task descriptor identifies the storage to the host.
    fn table(
        &mut self,
        driver: &mut DelayedDriver<'_>,
        input: &PathInput,
        paths: &IndividualPaths,
        edge: Option<TimingEdge>,
        (precision, tick): (u64, u64),
        delay: &PathDelay,
    ) -> String {
        use crate::procedural::SystemTaskArg::{Expr as Value, Str};
        let name = driver.storage_signal("path", classes::unsigned_type(12 * 64));
        let mut literal = String::from("768'h");
        for (old, new) in TRANSITIONS.into_iter().rev() {
            use std::fmt::Write;
            write!(literal, "{:016x}", delay.0[old][new]).unwrap();
        }
        driver.initial.push(InitialProcess {
            creation_order: driver.process.creation_order,
            site: None,
            condition: driver.process.condition.clone(),
            body: vec![assign(&name, Expr::Literal(literal))],
            kind: celox_design::ProcessKind::Initializer,
            validation_body: Vec::new(),
            synthetic: true,
            repeats: false,
            assertion_clock_uses: AssertionClockUses::default(),
            assertion_actions: false,
            arms_before_initial: false,
            deadline: None,
        });
        self.descriptors.push(Stmt::SystemTask {
            task: SystemTask::SdfPath,
            args: vec![
                Value(Expr::Ident(name.clone())),
                Str(input.name.clone()),
                Str(paths.destination.clone()),
                Str(precision.to_string()),
                Str(tick.to_string()),
                Str(match edge {
                    Some(TimingEdge::Pos) => "posedge",
                    Some(TimingEdge::Neg) => "negedge",
                    Some(TimingEdge::Both) => "edge",
                    _ => "",
                }
                .into()),
                // Keep indices separate from spellings. Brackets can be
                // literal characters of escaped SystemVerilog identifiers.
                Str(if input.indexed {
                    debug_assert_eq!(input.width, 1);
                    input.bounds.0.to_string()
                } else {
                    String::new()
                }),
                Str(paths
                    .destination_bit
                    .map(|i| i.to_string())
                    .unwrap_or_default()),
            ],
            site: None,
            assertion: None,
            home: None,
        });
        name
    }
}

// Table 32-4 order. The diagonal is unreachable for a transition.
const TRANSITIONS: [(usize, usize); 12] = [
    (0, 1),
    (1, 0),
    (0, 2),
    (2, 1),
    (1, 2),
    (2, 0),
    (0, 3),
    (3, 1),
    (1, 3),
    (3, 0),
    (3, 2),
    (2, 3),
];
fn table_entry(table: &str, old: usize, new: usize) -> Expr {
    let bit = 64
        * TRANSITIONS
            .iter()
            .position(|pair| *pair == (old, new))
            .unwrap_or_default();
    Expr::Select {
        expr: Box::new(Expr::Ident(table.into())),
        msb: ConstExpr::Literal((bit + 63).to_string()),
        lsb: ConstExpr::Literal(bit.to_string()),
        signed: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simultaneous_paths_select_each_transition_after_expanding_delays() {
        let mut delay = PathDelay::new(&[2, 8, 7, 9, 3, 1]).unwrap();
        delay.minimize(&PathDelay::new(&[6, 4, 2, 1, 5, 7]).unwrap());
        assert_eq!(delay.0[0][1], 2);
        assert_eq!(delay.0[1][0], 4);
        assert_eq!(delay.0[3][1], 6); // min(max(2,9), max(6,1))
        assert_eq!(delay.0[3][0], 7); // min(max(8,1), max(4,7))
    }
}
