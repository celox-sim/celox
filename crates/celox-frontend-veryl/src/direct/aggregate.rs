//! Aggregates are built in source order. Each struct member first gets
//! its own assignment context, including any two-state conversion.

use super::*;
use crate::bitaccess::eval_constexpr;
use num_traits::ToPrimitive;
use veryl_analyzer::ir::{ArrayLiteralItem, Type};

#[derive(Default)]
struct Parts {
    width: usize,
    values: Vec<Expr>,
}

impl Parts {
    fn push(&mut self, value: Expr, repeat: Option<&Expression>) -> Option<()> {
        let count = match repeat {
            Some(repeat) => eval_constexpr(repeat)?.to_usize()?,
            None => 1,
        };
        self.extend(value, count)
    }

    fn extend(&mut self, value: Expr, count: usize) -> Option<()> {
        self.width = self.width.checked_add(value.width.checked_mul(count)?)?;
        self.values.try_reserve(count).ok()?;
        self.values.extend(std::iter::repeat_n(value, count));
        Some(())
    }

    fn finish(self) -> Expr {
        Expr {
            width: self.width,
            signed: false,
            op: Op::Concat(self.values),
        }
    }
}

impl Adapter<'_> {
    fn aggregate_value(
        &self,
        value: &Expression,
        mut effects: Option<&mut Effects<'_>>,
        earlier: &mut Parts,
        default: Option<&mut Expr>,
    ) -> Option<Expr> {
        let from = effects.as_ref().map_or(0, |e| e.before.len());
        let value = self.value(value, None, effects.as_deref_mut())?;
        if let Some(effects) = effects
            && effects.before.len() != from
        {
            for item in earlier.values.iter_mut().chain(default) {
                self.sample_if_written(effects, from, item)?;
            }
        }
        Some(value)
    }

    pub(super) fn concat(
        &self,
        parts: &[(Expression, Option<Expression>)],
        mut effects: Option<&mut Effects<'_>>,
    ) -> Option<Expr> {
        let mut result = Parts::default();
        for (part, repeat) in parts {
            let value = self.aggregate_value(part, effects.as_deref_mut(), &mut result, None)?;
            result.push(value, repeat.as_ref())?;
        }
        Some(result.finish())
    }

    pub(super) fn structure(&self, ty: &Type, fields: &[(StrId, Expression)]) -> Option<Expr> {
        let mut result = Parts::default();
        for (name, expr) in fields {
            let member = ty.get_member_type(*name)?;
            let context = ValueContext {
                width: member.total_width()?,
                signed: expression_signed(expr),
            };
            let mut value = self.expression(expr, Some(context))?;
            if member.is_2state() && !expr.comptime().r#type.is_2state() {
                value = unary(UnaryOp::ToTwoState, value, member.signed);
            }
            result.push(value, None)?;
        }
        Some(result.finish())
    }

    pub(super) fn array(
        &self,
        items: &[ArrayLiteralItem],
        width: Option<usize>,
        mut effects: Option<&mut Effects<'_>>,
    ) -> Option<Expr> {
        let mut result = Parts::default();
        let mut default = None;
        for item in items {
            match item {
                ArrayLiteralItem::Value(expr, repeat) => {
                    let value = self.aggregate_value(
                        expr,
                        effects.as_deref_mut(),
                        &mut result,
                        default.as_mut(),
                    )?;
                    result.push(value, repeat.as_deref())?;
                }
                ArrayLiteralItem::Defaul(expr) => {
                    if default.is_some() {
                        return None;
                    }
                    default = Some(self.aggregate_value(
                        expr,
                        effects.as_deref_mut(),
                        &mut result,
                        None,
                    )?);
                }
            }
        }
        if let Some(default) = default {
            let remaining = width?.checked_sub(result.width)?;
            if !remaining.is_multiple_of(default.width) {
                return None;
            }
            let count = remaining / default.width;
            result.extend(default, count)?;
        }
        Some(result.finish())
    }
}
