//! Until properties of Boolean operands (IEEE 1800-2023 16.12.12), as the
//! property of a module assertion or the consequent of an implication.
//!
//! An attempt holds while its left operand holds at each tick, until a tick
//! where its right operand holds: the attempt then passes, the left operand
//! holding at that tick too in an overlapping form. It fails at the first
//! tick before that where the left operand does not hold. Every attempt that
//! has not passed or failed sees the same ticks from then on, so one count
//! of the pending attempts decides them all: at each tick they pass, fail or
//! stay pending together, and the pass or fail action runs once for each.
//! A strong form also requires the right operand to hold at some tick: the
//! attempts still pending when the simulation ends fail then (F.5.3.1,
//! neutral satisfaction on the finite trace), in a final procedure; a weak
//! one still pending neither passes nor fails.
use super::multiclock::{Monitor, Unresolved};
use super::*;
use celox_sv_syntax::{ExprId, SequenceExpr, UntilSpec};

impl BodyBuilder<'_, '_, '_> {
    /// The monitor of `condition until release` of form `until`, with
    /// an optional single-clock antecedent and `disable iff (disable)`.
    pub(super) fn until_monitor(
        &mut self,
        antecedent: Option<ExprId>,
        sequence: Option<&SequenceExpr>,
        condition: ExprId,
        until: UntilSpec,
        disable: Option<ExprId>,
    ) -> Converted<Monitor> {
        if self.controls_assertions() {
            return Err(unsupported(
                "until property in a design that calls an assertion control task",
            ));
        }
        // Each operand over sampled values; X and Z are false (16.12.7).
        let truth = |this: &mut Self, id| -> Converted<Expr> {
            let value = this.native_scalar_value(id)?;
            this.concurrent_operand(&value)?;
            Ok(procedural_truth_condition(assertions::sampled(value)))
        };
        let (prefix, endpoint, delay, unbounded) = match sequence {
            None => (antecedent, None, 0, false),
            Some(SequenceExpr::Concat { left, delay, right })
                if delay.max.is_none_or(|max| max == delay.min)
                    && left.as_deref().is_none_or(|expr| expr.boolean().is_some())
                    && right.boolean().is_some() =>
            {
                (
                    left.as_deref().and_then(SequenceExpr::boolean),
                    right.boolean(),
                    delay.min,
                    delay.max.is_none(),
                )
            }
            Some(_) => return Err(unsupported("this sequence antecedent of an until property")),
        };
        let prefix = prefix.map(|id| truth(self, id)).transpose()?;
        let endpoint = endpoint.map(|id| truth(self, id)).transpose()?;
        let hold = truth(self, condition)?;
        let release = truth(self, until.release)?;
        // The disable condition over current values, true at this tick or
        // at any time since the previous one (16.12).
        let disable = disable
            .map(|id| self.native_scalar_value(id).map(procedural_truth_condition))
            .transpose()?;
        let history = match &disable {
            Some(disable) => {
                self.concurrent_operand(disable)?;
                assertions::concurrent_disable(disable)?;
                Some(self.disable_history(disable, delay))
            }
            None => None,
        };
        let pending = self.declare("pending@until", assertions::attempt_count_type());
        let open = unbounded.then(|| self.declare("open@until", assertions::attempt_count_type()));
        let passes = self.declare("passes@until", assertions::attempt_count_type());
        let fails = self.declare("fails@until", assertions::attempt_count_type());

        let ident = |name: &String| Expr::Ident(name.clone());
        let assign = |name: &String, rhs: Expr| Stmt::Assign {
            lhs: LValue::Ident(name.clone()),
            rhs,
            nonblocking: false,
        };
        let literal = |value: &str| Expr::Literal(value.into());
        let add = |name: &String, value: Expr| {
            assign(
                name,
                Expr::Binary {
                    left: Box::new(ident(name)),
                    op: BinaryOp::Add,
                    right: Box::new(value),
                },
            )
        };
        let when = |condition: Expr, then_body: Vec<Stmt>, else_body: Vec<Stmt>| Stmt::If {
            condition,
            then_body,
            else_body,
        };
        let not = |expr: Expr| Expr::Unary {
            op: UnaryOp::LogicNot,
            expr: Box::new(expr),
        };

        // For a ##[N:$] b, open counts attempts old enough to match b.
        // An attempt stays open after a successful consequent: any later
        // match can still falsify it (16.12.7). Pending counts the subset
        // with an outstanding until. On b the subset becomes all open
        // attempts, even when b has matched several times for one start.
        let mut start = Vec::new();
        let mut registers = Vec::new();
        let mut eligible = prefix.unwrap_or_else(|| literal("1'b1"));
        let vacuous = || add(&passes, literal("1"));
        if delay != 0 {
            // A missed prefix succeeds vacuously now. A matching prefix
            // opens the window N clocks later unless disabled in between.
            start.push(when(not(eligible.clone()), vec![vacuous()], vec![]));
            registers.push(assertions::SequenceRegister {
                now: eligible,
                ty: Type::new(TypeKind::Bit),
                chain: Default::default(),
            });
            eligible = Expr::Ident(self.sequence_register(&mut registers, 0, delay));
            if let Some(history) = &history {
                eligible = Expr::Binary {
                    left: Box::new(eligible),
                    op: BinaryOp::LogicAnd,
                    right: Box::new(not(history.of_age(delay - 1))),
                };
            }
        }
        let matched = match (&open, &endpoint) {
            (Some(open), _) => add(open, literal("1")),
            (None, Some(endpoint)) => when(
                endpoint.clone(),
                vec![add(&pending, literal("1"))],
                vec![vacuous()],
            ),
            (None, None) => add(&pending, literal("1")),
        };
        start.push(when(
            eligible,
            vec![matched],
            if delay == 0 { vec![vacuous()] } else { vec![] },
        ));
        if let Some(open) = &open {
            start.push(when(
                endpoint.expect("the end of an unbounded delay"),
                vec![assign(&pending, ident(open))],
                vec![],
            ));
        }
        start.extend(self.register_updates(registers)?);
        let released = if until.overlapping {
            Expr::Binary {
                left: Box::new(hold.clone()),
                op: BinaryOp::LogicAnd,
                right: Box::new(release),
            }
        } else {
            release
        };
        let mut pass = Vec::new();
        let mut fail = vec![add(&fails, ident(&pending))];
        if let Some(open) = &open {
            // A failure retires each affected start just once.
            fail.push(assign(
                open,
                Expr::Binary {
                    left: Box::new(ident(open)),
                    op: BinaryOp::Sub,
                    right: Box::new(ident(&pending)),
                },
            ));
        } else {
            pass.push(add(&passes, ident(&pending)));
        }
        pass.push(assign(&pending, literal("0")));
        fail.push(assign(&pending, literal("0")));
        let decide = when(released, pass, vec![when(not(hold), fail, vec![])]);
        // A nonoverlapped implication checks the old obligations before
        // admitting this tick's matches. An overlapped one checks both.
        if until.next {
            start.insert(0, decide);
        } else {
            start.push(decide);
        }

        let mut observed = vec![assign(&passes, literal("0")), assign(&fails, literal("0"))];
        let disabled = if let (Some(disable), Some(history)) = (&disable, &history) {
            let reset = Expr::Binary {
                left: Box::new(ident(&history.seen)),
                op: BinaryOp::LogicOr,
                right: Box::new(disable.clone()),
            };
            let mut cancel = vec![assign(&pending, literal("0"))];
            cancel.extend(open.iter().map(|open| assign(open, literal("0"))));
            if delay != 0 {
                cancel.push(assign(&history.enabled_ticks, literal("0")));
            }
            observed.push(when(reset.clone(), cancel, Vec::new()));
            observed.push(when(disable.clone(), Vec::new(), start));
            if delay != 0 {
                observed.extend(history.tick(disable, delay));
            } else {
                observed.push(assign(&history.seen, literal("1'b0")));
            }
            Some(reset)
        } else {
            observed.extend(start);
            None
        };
        let unresolved = until.strong.then(|| Unresolved {
            outcome: celox_design::AssertionOutcome::Fail,
            count: ident(&pending),
            disabled,
        });
        Ok(Monitor {
            decisions: multiclock::Multiclock {
                wake: Vec::new(),
                observed,
                outcomes: multiclock::Outcomes::Counts { passes, fails },
            },
            unresolved,
        })
    }
}

/// Inspect the count widths in the generated IR.
/// The same counter range is required when running actions at a tick
/// and at the end of a simulation with a strong until.
#[test]
fn until_attempts_and_actions_cover_the_scheduler_time_range() {
    let source = "module Top(input bit clk, a, b, c, d);
        int passes, fails;
        assert property (@(posedge clk) a ##[1000000000:$] b |=> c s_until d) passes++; else fails++;
    endmodule";
    let ir = crate::analyze_source(source, std::path::Path::new("until-counts.sv")).unwrap();
    let locals = ir.modules()[0].locals();
    for (name, expected) in [
        ("open@until", 1),
        ("pending@until", 1),
        ("passes@until", 1),
        ("fails@until", 1),
        (assertions::ACTION_LOOP, 2),
    ] {
        let mut count = 0;
        for local in locals.iter().filter(|local| local.source_name == name) {
            let ty = &local.r#type;
            assert!(!ty.is_signed(), "{name}");
            assert!(
                ty.resolved_width().unwrap() > celox_design::SCHEDULER_TIME_WIDTH,
                "{name}"
            );
            count += 1;
        }
        assert_eq!(count, expected, "{name}");
    }
}
