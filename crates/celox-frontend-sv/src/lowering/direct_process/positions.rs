//! Scheduler calls in run-time select positions (IEEE 1800-2023 9.4.2,
//! 11.5.1). A flattened position occurs in both bounds, the bounds of
//! enclosing selects and the range guards. Stage a call once per source
//! site while retaining the original evaluation rules of a conditional.
use super::*;
use sv::ir::{BinaryOp, Callee, ConstExpr, Expr as SourceExpr, LValue};

#[derive(Default)]
struct Positions {
    saved: HashMap<ConstExpr, ConstExpr>,
}

pub(super) fn needed(callee: &Callee) -> bool {
    matches!(callee, Callee::Subroutine(_)) || requests::host(callee)
}

impl Positions {
    fn bound(
        &mut self,
        plan: &mut Plan,
        context: &mut Context<'_>,
        process: &mut Process,
        bound: &mut ConstExpr,
    ) -> Option<()> {
        let mut result = Some(());
        bound.rewrite(&mut |part| {
            if result.is_none() {
                return true;
            }
            let stage = match part {
                ConstExpr::Function { callee, .. } => needed(callee),
                ConstExpr::Mux {
                    then_expr,
                    else_expr,
                    ..
                } => {
                    procedural::const_calls(then_expr, &mut needed)
                        || procedural::const_calls(else_expr, &mut needed)
                }
                ConstExpr::Binary {
                    op: BinaryOp::LogicAnd | BinaryOp::LogicOr,
                    right,
                    ..
                } => procedural::const_calls(right, &mut needed),
                _ => false,
            };
            if !stage {
                return false;
            }
            if let Some(value) = self.saved.get(part) {
                *part = value.clone();
            } else {
                let original = part.clone();
                result = self.stage(plan, context, process, part);
                self.saved.insert(original, part.clone());
            }
            true
        });
        result
    }

    fn stage(
        &mut self,
        plan: &mut Plan,
        context: &mut Context<'_>,
        process: &mut Process,
        part: &mut ConstExpr,
    ) -> Option<()> {
        match part {
            ConstExpr::Function { .. } => {
                let mut value = expr_from_const_expr_with_calls(part, true)?;
                requests::stage(plan, context, process, &mut value)?;
                if !matches!(value, SourceExpr::Ident(_)) {
                    requests::snapshot(plan, context, process, &mut value)?;
                }
                *part = value.to_const()?;
                Some(())
            }
            ConstExpr::Mux {
                condition,
                then_expr,
                else_expr,
            } => {
                let test = self.test(plan, context, process, condition)?;
                // A call in both arms is a duplicated index and
                // must run whichever arm is selected.
                let mut shared = Vec::new();
                procedural::shared_calls(then_expr, else_expr, &mut needed, &mut shared);
                for common in shared {
                    self.bound(plan, context, process, &mut common.clone())?;
                }
                self.guarded(plan, context, process, then_expr, &test, false)?;
                self.guarded(plan, context, process, else_expr, &test, true)
            }
            ConstExpr::Binary { op, left, right } => {
                let test = self.test(plan, context, process, left)?;
                self.guarded(
                    plan,
                    context,
                    process,
                    right,
                    &test,
                    *op == BinaryOp::LogicOr,
                )
            }
            _ => None,
        }
    }

    fn test(
        &mut self,
        plan: &mut Plan,
        context: &mut Context<'_>,
        process: &mut Process,
        part: &mut ConstExpr,
    ) -> Option<Expr> {
        self.bound(plan, context, process, part)?;
        let mut condition = expr_from_const_expr_with_calls(part, true)?;
        let test = requests::truth(plan, context, process, &mut condition)?;
        *part = condition.to_const()?;
        Some(test)
    }

    fn guarded(
        &mut self,
        plan: &mut Plan,
        context: &mut Context<'_>,
        process: &mut Process,
        part: &mut ConstExpr,
        test: &Expr,
        skip: bool,
    ) -> Option<()> {
        if !procedural::const_calls(part, &mut needed) {
            return Some(());
        }
        requests::with_guard(process, test, skip, |process| {
            self.bound(plan, context, process, part)
        })
    }

    fn select(
        &mut self,
        plan: &mut Plan,
        context: &mut Context<'_>,
        process: &mut Process,
        value: &mut SourceExpr,
    ) -> Option<()> {
        let SourceExpr::Select { expr, msb, lsb, .. } = value else {
            return requests::stage(plan, context, process, value);
        };
        self.select(plan, context, process, expr)?;
        self.bound(plan, context, process, lsb)?;
        self.bound(plan, context, process, msb)
    }
}

pub(super) fn read(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    expr: &mut SourceExpr,
) -> Option<()> {
    Positions::default().select(plan, context, process, expr)
}

/// Stage calls common to an element's tag and payload before asking
/// whether the payload has a separate, conditional scheduler request.
pub(super) fn checked_read(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    expr: &mut SourceExpr,
) -> Option<()> {
    let mut positions = Positions::default();
    procedural::checked_positions(expr, |position, guard| {
        if guard {
            positions
                .bound(plan, context, process, position)
                .ok_or(())?;
        } else {
            position.rewrite(&mut |part| {
                let Some(saved) = positions.saved.get(part) else {
                    return false;
                };
                *part = saved.clone();
                true
            });
        }
        Ok::<_, ()>(())
    })
    .ok()
}

fn target(lhs: &LValue) -> bool {
    procedural::lvalue_calls(lhs, &mut needed)
}

pub(super) fn assignment(context: &Context<'_>, stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Assign {
            lhs,
            rhs,
            nonblocking,
        } => target(lhs) || (*nonblocking && requests::host_expression(context, rhs)),
        Stmt::AssignConcat { parts, rhs, .. } => {
            parts.iter().any(target) || requests::host_expression(context, rhs)
        }
        Stmt::DelayedNonblocking {
            assignment: inner, ..
        } => assignment(context, inner),
        _ => false,
    }
}

pub(super) fn write(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    lhs: &mut LValue,
) -> Option<()> {
    if let LValue::Select {
        msb, lsb, window, ..
    } = lhs
    {
        let mut positions = Positions::default();
        positions.bound(plan, context, process, lsb)?;
        positions.bound(plan, context, process, msb)?;
        if let Some(at) = window.as_mut().and_then(|window| window.at.as_deref_mut()) {
            positions.bound(plan, context, process, at)?;
        }
    }
    Some(())
}

pub(super) fn prepare(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    stmt: &mut Stmt,
) -> Option<()> {
    let rhs = match stmt {
        Stmt::Assign {
            lhs,
            rhs,
            nonblocking,
        } => {
            write(plan, context, process, lhs)?;
            // Blocking assignments stage the RHS when binding its value.
            if !*nonblocking {
                return Some(());
            }
            rhs
        }
        Stmt::AssignConcat { parts, rhs, .. } => {
            for lhs in parts {
                write(plan, context, process, lhs)?;
            }
            rhs
        }
        Stmt::DelayedNonblocking { assignment, .. } => {
            return prepare(plan, context, process, assignment);
        }
        _ => return Some(()),
    };
    if requests::host_expression(context, rhs) {
        requests::stage(plan, context, process, rhs)?;
    }
    Some(())
}
