//! Numeric conversions are chosen from the source types, before resizing
//! integer operands to their assignment context.
use super::*;
use crate::float::{binary as float_binary, conversion, precision, type_of};
use celox_design::FloatPrecision;
use ir::{AssignDestination, Type};

impl Adapter<'_> {
    pub(super) fn coerce(
        &self,
        source: &Expression,
        target: &Type,
        context: ValueContext,
        effects: Option<&mut Effects<'_>>,
    ) -> Option<Expr> {
        if let Some(op) = conversion(type_of(source), target) {
            let value = self.value(source, None, effects)?;
            let converted = unary(op, value, target.signed);
            return (converted.width == context.width).then_some(converted);
        }
        self.value(source, Some(context), effects)
    }

    pub(super) fn convert_output(
        &self,
        value: Expr,
        source: &Type,
        destinations: &[AssignDestination],
    ) -> Expr {
        if let [dst] = destinations
            && let Some(op) = conversion(source, &dst.comptime.r#type)
        {
            unary(op, value, dst.comptime.r#type.signed)
        } else {
            value
        }
    }

    pub(super) fn numeric_binary(
        &self,
        left: &Expression,
        op: ir::Op,
        right: &Expression,
        mut effects: Option<&mut Effects<'_>>,
    ) -> Option<Expr> {
        let lhs = type_of(left);
        let rhs = type_of(right);
        let target = if precision(lhs) == Some(FloatPrecision::F64) || precision(rhs).is_none() {
            lhs
        } else {
            rhs
        };
        let precision = precision(target)?;
        let context = ValueContext {
            width: precision.width(),
            signed: false,
        };
        let left = self.coerce(left, target, context, effects.as_deref_mut())?;
        let from = effects.as_ref().map_or(0, |e| e.before.len());
        let right = self.coerce(right, target, context, effects.as_deref_mut())?;
        if let Some(effects) = effects {
            effects.preserve(from, &left)?;
        }
        let width = match op {
            ir::Op::Eq
            | ir::Op::Ne
            | ir::Op::Less
            | ir::Op::LessEq
            | ir::Op::Greater
            | ir::Op::GreaterEq => 1,
            _ => precision.width(),
        };
        let op = BinaryOp::Float {
            op: float_binary(op)?,
            precision,
        };
        Some(binary(op, left, right, width))
    }
}
