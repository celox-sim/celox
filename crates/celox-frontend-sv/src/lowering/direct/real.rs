//! Bind real-valued expressions at their own precision. Storage holds
//! IEEE payloads. Only numeric conversions change those payloads.
use super::*;
use celox_design::{
    ConditionalElement, ConditionalLayout, FloatPrecision as Precision, FloatUnaryOp as Unary,
};
use sv::ir::{Callee, SystemFunction as F};

pub(super) fn scalar(ty: &sv::ir::Type) -> bool {
    matches!(
        ty.kind(),
        sv::ir::TypeKind::Real | sv::ir::TypeKind::Shortreal
    ) && ty.container().is_none()
}

pub(super) fn common(left: Option<Precision>, right: Option<Precision>) -> Option<Precision> {
    match (left, right) {
        (Some(Precision::F64), _) | (_, Some(Precision::F64)) => Some(Precision::F64),
        _ => left.or(right),
    }
}

fn unary(value: Expr, p: Precision, op: Unary, width: usize) -> Expr {
    Expr {
        width,
        signed: false,
        op: Op::Unary(UnaryOp::Float { op, precision: p }, Box::new(value)),
    }
}

pub(super) fn boolean(value: Expr, p: Precision) -> Expr {
    unary(value, p, Unary::ToBool, 1)
}

pub(super) fn integer(value: Expr, p: Precision, width: usize, signed: bool, round: bool) -> Expr {
    let op = if signed {
        Unary::ToSigned { width, round }
    } else {
        Unary::ToUnsigned { width, round }
    };
    Expr {
        signed,
        ..unary(value, p, op, width)
    }
}

fn from_integer(value: Expr, p: Precision) -> Expr {
    let width = value.width;
    let op = if value.signed {
        Unary::FromSigned { width }
    } else {
        Unary::FromUnsigned { width }
    };
    let known = Expr {
        width,
        signed: false,
        op: Op::Unary(UnaryOp::ToTwoState, Box::new(value)),
    };
    unary(known, p, op, p.width())
}

pub(super) fn convert(value: Expr, from: Option<Precision>, to: Precision) -> Expr {
    match from {
        None => from_integer(value, to),
        Some(p) if p == to => value,
        Some(p) => unary(value, p, Unary::Convert { to }, to.width()),
    }
}

impl Context<'_> {
    pub(in crate::lowering) fn precision(&self, e: &SourceExpr) -> Option<Precision> {
        floating::precision_with(e, self.variables, self.names, &|name| {
            self.result_precision(name)
        })
    }

    pub(super) fn result_precision(&self, name: &str) -> Option<Precision> {
        let result = self.function_decl(name)?.return_var.as_ref()?;
        self.variables.get(self.names.get(result)?)?.float
    }

    pub(in crate::lowering) fn repeat_count(&mut self, e: &SourceExpr) -> Option<Expr> {
        let value = self.expr(e, None)?;
        Some(match self.precision(e) {
            Some(p) => Expr {
                width: if p == Precision::F32 { 128 } else { 1024 },
                signed: false,
                op: Op::RealCount(Box::new(value)),
            },
            None => value,
        })
    }

    pub(in crate::lowering) fn condition(&mut self, e: &SourceExpr) -> Option<Expr> {
        let value = self.expr(e, None)?;
        Some(match self.precision(e) {
            Some(p) => boolean(value, p),
            None => value,
        })
    }

    pub(in crate::lowering) fn port_input(
        &mut self,
        expr: &SourceExpr,
        width: usize,
        precision: Option<Precision>,
    ) -> Option<Expr> {
        if let Some(p) = precision {
            let rhs = self.prepare(expr, self.four_state)?;
            self.real_operand(&rhs, p)
        } else {
            self.expr(expr, Some(width))
        }
    }

    pub(super) fn real_operand(&mut self, e: &SourceExpr, to: Precision) -> Option<Expr> {
        let Some(from) = self.precision(e) else {
            return Some(from_integer(self.operand(e)?, to));
        };
        let value = self.real_value(e, from)?;
        Some(convert(value, Some(from), to))
    }

    pub(super) fn real_conversion(&mut self, f: F, args: &[Option<SourceExpr>]) -> Option<Expr> {
        let arg = args.first()?.as_ref()?;
        match f {
            F::Rtoi => {
                let p = self.precision(arg).unwrap_or(Precision::F64);
                Some(integer(self.real_operand(arg, p)?, p, 32, true, false))
            }
            F::Realtobits => self.real_operand(arg, Precision::F64),
            F::Shortrealtobits => self.real_operand(arg, Precision::F32),
            _ => None,
        }
    }

    pub(super) fn real_value(&mut self, e: &SourceExpr, p: Precision) -> Option<Expr> {
        let width = p.width();
        let binary = |op, left, right| {
            Op::Binary(
                BinaryOp::Float { op, precision: p },
                Box::new(left),
                Box::new(right),
            )
        };
        let op = match e {
            SourceExpr::Ident(_) | SourceExpr::Select { .. } => {
                return self.non_binary(e, width, false);
            }
            SourceExpr::Literal(text) => Op::Const(
                text.replace('_', "").parse::<f64>().ok()?.to_bits().into(),
                BigUint::default(),
            ),
            SourceExpr::Unary { op, expr } => {
                let input = self.real_operand(expr, p)?;
                return match op {
                    sv::ir::UnaryOp::Plus | sv::ir::UnaryOp::ToTwoState => Some(input),
                    sv::ir::UnaryOp::Minus => Some(unary(input, p, Unary::Neg, width)),
                    _ => None,
                };
            }
            SourceExpr::Mux {
                condition,
                then_expr,
                else_expr,
            } => {
                let cond = Box::new(self.condition(condition)?);
                let then_val = Box::new(self.real_operand(then_expr, p)?);
                let else_val = Box::new(self.real_operand(else_expr, p)?);
                if self.four_state && self.precision(condition).is_none() {
                    Op::ElementMux(
                        ConditionalLayout {
                            width,
                            element_width: width,
                            element: ConditionalElement::Real(p),
                        },
                        cond,
                        then_val,
                        else_val,
                    )
                } else {
                    Op::Mux(cond, then_val, else_val)
                }
            }
            SourceExpr::Binary { left, op, right } => binary(
                floating::binary(*op)?.0,
                self.real_operand(left, p)?,
                self.real_operand(right, p)?,
            ),
            SourceExpr::Call {
                callee: Callee::Subroutine(name),
                args,
                arg_order,
            } => return self.invoke(name, args, arg_order),
            SourceExpr::Call {
                callee: Callee::String(op @ sv::ir::StringOp::Atoreal),
                args,
                ..
            } => return self.string_method(op, args),
            SourceExpr::Call {
                callee: Callee::Object(op),
                args,
                ..
            } => return self.object(op, args),
            SourceExpr::Call {
                callee: Callee::System(f),
                args,
                ..
            } => {
                let arg = args.first()?.as_ref()?;
                match f {
                    F::Bitstoreal | F::Bitstoshortreal => {
                        return Some(resize(self.operand(arg)?, width, false));
                    }
                    F::Itor => {
                        let arg = self.prepare(arg, self.four_state)?;
                        let value = if let Some(from) = self.precision(&arg) {
                            integer(self.real_value(&arg, from)?, from, 32, true, true)
                        } else {
                            // Evaluate the argument self-determined, size it
                            // with its own signedness, then interpret the
                            // 32-bit integer formal as signed.
                            let value = self.operand(&arg)?;
                            let signed = value.signed;
                            resize(resize(value, 32, signed), 32, true)
                        };
                        return Some(from_integer(value, p));
                    }
                    F::Realtime => {
                        let ticks = Expr {
                            width: 64,
                            signed: false,
                            op: Op::Time(1),
                        };
                        binary(
                            celox_design::FloatBinaryOp::Div,
                            from_integer(ticks, p),
                            self.real_operand(arg, p)?,
                        )
                    }
                    _ if f.is_real_math() => {
                        let left = self.real_operand(arg, p)?;
                        if let Some(op) = f.real_math_unary() {
                            return Some(unary(left, p, op, width));
                        }
                        binary(
                            f.real_math_binary()?,
                            left,
                            self.real_operand(args.get(1)?.as_ref()?, p)?,
                        )
                    }
                    _ => return None,
                }
            }
            _ => return None,
        };
        Some(Expr {
            width,
            signed: false,
            op,
        })
    }
}
