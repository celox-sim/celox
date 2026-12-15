//! The initializer and continuation bound are sampled once. The body sees
//! the signed 32-bit induction variable that Veryl emits as an SV int.

use super::*;
use celox_frontend_core::direct::ForLoop;
use veryl_analyzer::ir::{ForBound, ForRange, ForStatement};

impl Adapter<'_> {
    fn bound(
        &self,
        bound: &ForBound,
        exclusive_end: bool,
        effects: &mut Effects<'_>,
    ) -> Option<Expr> {
        match bound {
            ForBound::Const(value, signed) => {
                // The exclusive upper sentinel may be one above i32::MAX.
                // Leave invalid constants to the frontend's range diagnostic.
                if *value > i32::MAX as usize + usize::from(exclusive_end) {
                    return None;
                }
                Some(Expr {
                    width: 32,
                    signed: *signed,
                    op: Op::Const((*value).into(), Default::default()),
                })
            }
            ForBound::Expression(expr) if !expr.comptime().is_const && !self.four_state => {
                let signed = expression_signed(expr);
                let context = ValueContext {
                    width: width(expr)?.max(32),
                    signed,
                };
                let mut result = self.value(expr, Some(context), Some(effects))?;
                result.signed = signed;
                Some(result)
            }
            _ => None,
        }
    }

    pub(super) fn counted_loop(
        &self,
        stmt: &ForStatement,
        active_calls: &mut Calls,
    ) -> Option<Stmt> {
        let counter = *self.ids.get(&stmt.var_id)?;
        let var = &self.variables[counter];
        if !matches!(
            self.module.variables[&stmt.var_id].affiliation,
            Affiliation::AlwaysComb | Affiliation::AlwaysFf | Affiliation::Function
        ) || !var.signed
            || var.width != 32
        {
            return None;
        }
        let (start, end) = stmt.range.bounds();
        let (inclusive, step, op) = match &stmt.range {
            ForRange::Forward {
                inclusive, step, ..
            } => (*inclusive, *step, BinaryOp::Add),
            ForRange::Reverse {
                inclusive, step, ..
            } => (*inclusive, *step, BinaryOp::Sub),
            ForRange::Stepped {
                inclusive,
                step,
                op,
                ..
            } => {
                let op = match op {
                    ir::Op::Mul => BinaryOp::Mul,
                    ir::Op::LogicShiftL | ir::Op::ArithShiftL => BinaryOp::Shl,
                    ir::Op::BitOr => BinaryOp::Or,
                    ir::Op::BitXor => BinaryOp::Xor,
                    _ => return None,
                };
                (*inclusive, *step, op)
            }
        };
        let mut effects = Effects {
            active: active_calls,
            before: Vec::new(),
        };
        let start = self.bound(start, false, &mut effects)?;
        let from = effects.before.len();
        let mut limit = self.bound(end, !inclusive, &mut effects)?;
        effects.preserve(from, &start)?;
        // A signed constant is materialized at the comparison width.
        // In a wider comparison this keeps the exclusive sentinel positive.
        if matches!(end, ForBound::Const(_, true)) {
            limit.width = limit.width.max(start.width);
        }
        let stmt = Stmt::For(Box::new(ForLoop {
            variable_name: stmt.var_name.to_string(),
            clocked: self.module.variables[&stmt.var_id].affiliation == Affiliation::AlwaysFf,
            counter,
            start,
            end: limit,
            inclusive,
            step,
            op,
            body: self.statements_in(&stmt.body, None, effects.active, true, None)?,
        }));
        if effects.before.is_empty() {
            Some(stmt)
        } else {
            effects.before.push(stmt);
            Some(Stmt::Block(effects.before))
        }
    }
}
