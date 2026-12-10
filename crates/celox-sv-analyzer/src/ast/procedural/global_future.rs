//! Single-tick properties on the global clock (IEEE 1800-2023 16.9.4).
use super::*;
use celox_sv_syntax::{ExprId, ExprKind, TokenKind};
use num_bigint::BigUint;

/// At the tick following an attempt, a forward transition is the corresponding
/// backwards-looking transition. Both endpoints have their Preponed values.
fn next_sample(name: &str) -> Option<SystemFunction> {
    if name.ends_with("_gclk")
        && let system_functions::Support::GlobalFuture(function) =
            system_functions::lookup(name)?.support
    {
        Some(function)
    } else {
        None
    }
}

impl BodyBuilder<'_, '_, '_> {
    /// Bind the Boolean property's operators normally. A future call takes
    /// its operand at the resolving tick; an ordinary operand belongs to the
    /// original attempt. Never enable future calls in actions or disables.
    pub(super) fn prepare_future_operands(
        &mut self,
        roots: [Option<ExprId>; 3],
    ) -> Converted<Option<Vec<Stmt>>> {
        let native = self.syntax().declarations();
        if !self.dims.sampling_global_clock {
            return Ok(None);
        }
        let roots = roots.into_iter().flatten();
        let mut positions = Vec::new();
        for root in roots.clone() {
            let range = native.expression(root).tokens.range();
            positions.extend(range.filter(|&i| {
                let token = &native.tokens[i];
                token.kind == TokenKind::SystemIdentifier && next_sample(&token.text).is_some()
            }));
        }
        if positions.is_empty() {
            return Ok(None);
        }
        positions.sort_unstable();
        let has_future = |id| {
            let range = native.expression(id).tokens.range();
            positions
                .get(positions.partition_point(|&at| at < range.start))
                .is_some_and(|&at| at < range.end)
        };
        let mut captures = Vec::new();
        let mut pending: Vec<_> = roots.collect();
        while let Some(id) = pending.pop() {
            let kind = &native.expression(id).kind;
            let (function, argument) = match kind {
                ExprKind::Literal(_) => continue,
                ExprKind::Group(inner)
                | ExprKind::Unary {
                    expression: inner, ..
                } => {
                    pending.push(*inner);
                    continue;
                }
                ExprKind::Binary { left, right, .. } => {
                    pending.extend([*left, *right]);
                    continue;
                }
                ExprKind::Conditional {
                    condition,
                    then_expression,
                    else_expression,
                } => {
                    pending.extend([*condition, *then_expression, *else_expression]);
                    continue;
                }
                ExprKind::Concatenation(items) => {
                    pending.extend(items);
                    continue;
                }
                ExprKind::Call {
                    expression,
                    arguments,
                } if let ExprKind::Name(name) = &native.expression(*expression).kind
                    && let Some(function) = next_sample(&name.spelling) =>
                {
                    let argument = match arguments.as_slice() {
                        [arg] if arg.name.is_none() => arg.value,
                        _ => None,
                    }
                    .ok_or_else(|| AnalyzerError::InvalidSystemTfCall {
                        name: name.spelling.clone(),
                        detail: "expected one expression".into(),
                    })?;
                    if has_future(argument) {
                        return Err(unsupported(
                            "nested global clocking future sampled value functions (16.9.4)",
                        ));
                    }
                    (function, argument)
                }
                _ if !has_future(id) => (SystemFunction::Sampled, id),
                _ => {
                    return Err(unsupported(
                        "global clocking future sampled value function in this property expression",
                    ));
                }
            };
            let value = self.native_scalar_value(argument)?;
            self.concurrent_operand(&value)?;
            let sampled = expressions::numeric_system_function(
                &self.tree,
                self.session,
                function,
                vec![value],
                &self.dims,
            )?;
            let replacement = if id == argument {
                // An ordinary operand belongs to the starting tick. Holding
                // its result also works for calls with their own histories.
                let ty = match &sampled {
                    Expr::Resize { width, signed, .. } => vector_type(*width, *signed),
                    _ => Type::new(TypeKind::Real),
                };
                let last = self.declare("saved@future", ty.clone());
                let previous = self.declare("previous@future", ty);
                captures.push(Stmt::Assign {
                    lhs: LValue::Ident(previous.clone()),
                    rhs: Expr::Ident(last.clone()),
                    nonblocking: false,
                });
                captures.push(Stmt::Assign {
                    lhs: LValue::Ident(last),
                    rhs: sampled,
                    nonblocking: false,
                });
                Expr::Ident(previous)
            } else {
                sampled
            };
            Arc::make_mut(&mut self.dims.effect_values).insert(id, replacement);
        }
        Ok(Some(captures))
    }

    /// The attempt ends at its original tick. Only its action waits one
    /// tick, so a later disable or $assertoff cannot cancel it (16.9.4).
    pub(super) fn future_decision(
        &mut self,
        matched: Expr,
        disable: Option<Expr>,
    ) -> assertions::SequenceMonitor {
        let pending = self.declare("pending@future", Type::new(TypeKind::Bit));
        let active = self.declare("active@future", Type::new(TypeKind::Bit));
        let mut enabled = if self.controls_assertions() {
            assertion_control::on()
        } else {
            Expr::Literal("1'b1".into())
        };
        if let Some(disable) = disable {
            enabled = Expr::Binary {
                left: Box::new(enabled),
                op: BinaryOp::LogicAnd,
                right: Box::new(Expr::Unary {
                    op: UnaryOp::LogicNot,
                    expr: Box::new(disable),
                }),
            };
        }
        let assign = |name: String, rhs| Stmt::Assign {
            lhs: LValue::Ident(name),
            rhs,
            nonblocking: false,
        };
        assertions::SequenceMonitor {
            stages: vec![assertions::SequenceStage {
                alive: Some(Expr::Ident(active.clone())),
                matched,
                antecedent: false,
                last: true,
                calls: Vec::new(),
                offset: BigUint::ONE,
            }],
            start: vec![
                assign(active, Expr::Ident(pending.clone())),
                assign(pending, enabled),
            ],
            updates: Vec::new(),
            ticks: None,
            disabled: None,
            multiclock: None,
            unresolved: None,
        }
    }
}
