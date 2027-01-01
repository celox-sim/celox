//! Bind string values to interned handles and the shared heap operations.
use super::*;
use celox_frontend_core::direct::StringMethod;
use celox_heap::ops;
use sv::ir::{Callee, Radix, StringOp};

impl Context<'_> {
    pub(super) fn string_inside(
        &mut self,
        selector: Expr,
        items: &[sv::ir::InsideItem],
    ) -> Option<Expr> {
        use celox_frontend_core::direct::StringPattern;
        use sv::ir::InsideItem;
        let mut args = vec![selector];
        let mut patterns = Vec::with_capacity(items.len());
        for item in items {
            match item {
                InsideItem::Value(value) => {
                    patterns.push(StringPattern::Value);
                    // The analyzer already converted integral items with FromBits.
                    // An expanded array item is a select of an interned handle.
                    args.push(self.expr(value, Some(celox_design::HANDLE_WIDTH))?);
                }
                InsideItem::Range { low, high } => {
                    patterns.push(StringPattern::Range {
                        low: !low.is_unbounded_endpoint(),
                        high: !high.is_unbounded_endpoint(),
                    });
                    for bound in [low, high] {
                        if !bound.is_unbounded_endpoint() {
                            args.push(self.expr(bound, Some(celox_design::HANDLE_WIDTH))?);
                        }
                    }
                }
            }
        }
        Some(Expr {
            width: 1,
            signed: false,
            op: Op::StringMethod(StringMethod::Inside(patterns.into_boxed_slice()), args),
        })
    }

    pub(in crate::lowering) fn is_string(&self, expr: &SourceExpr) -> bool {
        match expr {
            SourceExpr::Call {
                callee:
                    Callee::System(sv::ir::SystemFunction::Sampled | sv::ir::SystemFunction::Past),
                args,
                ..
            } => matches!(args.first(), Some(Some(arg)) if self.is_string(arg)),
            // Reordering a fixed string array reads each handle as a
            // flattened select. Converting it from packed bytes would
            // intern the numeric handle itself as a new string.
            SourceExpr::Select { expr: base, .. }
                if let SourceExpr::Ident(name) = base.as_ref() =>
            {
                self.names
                    .get(name)
                    .and_then(|id| self.variables.get(id))
                    .is_some_and(|var| {
                        var.value_kind == celox_design::ValueKind::StrRef
                            && !var.array_dims.is_empty()
                            && self
                                .natural(expr)
                                .is_some_and(|(width, _)| width == celox_design::HANDLE_WIDTH)
                    })
            }
            SourceExpr::Ident(name) => self
                .names
                .get(name)
                .and_then(|i| self.variables.get(i))
                .is_some_and(|v| {
                    v.value_kind == celox_design::ValueKind::StrRef && v.array_dims.is_empty()
                }),
            SourceExpr::Call {
                callee: Callee::String(op),
                ..
            } => op.returns_string(),
            SourceExpr::Resize { expr, .. } => self.is_string(expr),
            SourceExpr::Call {
                callee: Callee::Object(op),
                ..
            } => match &**op {
                sv::ir::ObjectOp::GetRandstate
                | sv::ir::ObjectOp::Stream(
                    sv::ir::StreamOp::ToString | sv::ir::StreamOp::TakeString { .. },
                ) => true,
                sv::ir::ObjectOp::Coverage(op) => op.returns_string(),
                sv::ir::ObjectOp::Load(field) => field.single_string_handle(),
                sv::ir::ObjectOp::Container {
                    op:
                        sv::ir::ContainerOp::Get
                        | sv::ir::ContainerOp::RefValue
                        | sv::ir::ContainerOp::PopFront
                        | sv::ir::ContainerOp::PopBack,
                    layout,
                } => layout.handle == Some(sv::ir::HandleProperty::String),
                _ => false,
            },
            SourceExpr::Call {
                callee: Callee::Subroutine(name),
                ..
            } => {
                self.dpi_import(name)
                    .is_some_and(|i| i.return_type() == Some(sv::ir::DpiType::String))
                    || self
                        .function_decl(name)
                        .and_then(|s| s.return_type.as_ref())
                        .is_some_and(|ty| {
                            ty.kind() == sv::ir::TypeKind::String && ty.container().is_none()
                        })
            }
            SourceExpr::Mux {
                then_expr,
                else_expr,
                ..
            } => self.is_string(then_expr) || self.is_string(else_expr),
            _ => false,
        }
    }

    pub(in crate::lowering) fn string_value(&mut self, expr: &SourceExpr) -> Option<Expr> {
        if self.is_string(expr) {
            self.expr(expr, Some(celox_design::HANDLE_WIDTH))
        } else {
            self.packed_string(expr)
        }
    }

    fn packed_string(&mut self, value: &SourceExpr) -> Option<Expr> {
        // The byte padding is separate from the integral expression
        // whose value the cast converts (6.16).
        let bits = self.operand(value)?;
        let width = bits.width.div_ceil(8) * 8;
        let bytes = resize(bits, width, false);
        let op = match &bytes.op {
            Op::Const(value, mask) if mask == &BigUint::default() => {
                Op::String(value.to_bytes_be())
            }
            _ => Op::StringMethod(StringMethod::FromBits, vec![bytes]),
        };
        Some(Expr {
            width: celox_design::HANDLE_WIDTH,
            signed: false,
            op,
        })
    }

    pub(super) fn string_method(
        &mut self,
        op: &StringOp,
        args: &[Option<SourceExpr>],
    ) -> Option<Expr> {
        let arg = |i: usize| args.get(i)?.as_ref();
        let handle = |this: &mut Self, i| this.expr(arg(i)?, Some(celox_design::HANDLE_WIDTH));
        // String index methods take 32-bit signed `int` formals (6.16.2,
        // 6.16.3, 6.16.8); convert to 32 bits first, then sign-extend to the
        // 64-bit signed operand expected by the heap ops.
        let index = |this: &mut Self, i| Some(resize(this.expr(arg(i)?, Some(32))?, 64, true));
        let byte = |this: &mut Self, i| this.expr(arg(i)?, Some(8));
        let count = |this: &mut Self, i| this.expr(arg(i)?, Some(64));
        let (width, signed) = op.result_type();
        let result = |method, values| Expr {
            width,
            signed,
            op: Op::StringMethod(method, values),
        };
        let radix = |r: &Radix| match r {
            Radix::Binary => 2,
            Radix::Octal => 8,
            Radix::Decimal => 10,
            Radix::Hexadecimal => 16,
        };
        let (code, values) = match op {
            StringOp::FromBits => return self.packed_string(arg(0)?),
            StringOp::FromHandle => {
                return Some(result(StringMethod::FromHandle, vec![handle(self, 0)?]));
            }
            StringOp::Concat => {
                let parts = args
                    .iter()
                    .map(|a| self.string_value(a.as_ref()?))
                    .collect::<Option<_>>()?;
                return Some(result(StringMethod::Concat, parts));
            }
            StringOp::Compare => (ops::COMPARE, vec![handle(self, 0)?, handle(self, 1)?]),
            StringOp::ICompare => (ops::ICOMPARE, vec![handle(self, 0)?, handle(self, 1)?]),
            StringOp::Replicate => (ops::REPLICATE, vec![handle(self, 0)?, count(self, 1)?]),
            StringOp::Getc => (ops::GETC, vec![handle(self, 0)?, index(self, 1)?]),
            StringOp::Putc => (
                ops::PUTC,
                vec![handle(self, 0)?, index(self, 1)?, byte(self, 2)?],
            ),
            StringOp::Substr => (
                ops::SUBSTR,
                vec![handle(self, 0)?, index(self, 1)?, index(self, 2)?],
            ),
            StringOp::ToUpper => (ops::TO_UPPER, vec![handle(self, 0)?]),
            StringOp::ToLower => (ops::TO_LOWER, vec![handle(self, 0)?]),
            StringOp::Atoi(r) => (
                ops::encode(ops::ATOI, ops::radix_parameter(radix(r), 0, false)),
                vec![handle(self, 0)?],
            ),
            StringOp::Itoa(r) => (
                ops::encode(ops::ITOA, ops::radix_parameter(radix(r), 32, true)),
                vec![self.expr(arg(0)?, Some(32))?],
            ),
            StringOp::Pattern(layout) => {
                use celox_heap::containers as heap;
                let code = if let Some(layout) = layout {
                    let signed = if layout.signed {
                        heap::SIGNED_ELEMENTS
                    } else {
                        0
                    };
                    ops::encode(
                        heap::PATTERN,
                        ff::containers::parameter(layout, self.four_state) | signed,
                    )
                } else {
                    heap::HANDLE_PATTERN
                };
                (code, vec![handle(self, 0)?])
            }
            StringOp::WildcardKeyText => {
                return Some(result(
                    StringMethod::Call {
                        code: ops::KEY_DECIMAL,
                        freeze: false,
                    },
                    vec![handle(self, 0)?],
                ));
            }
            StringOp::Atoreal => (ops::ATOREAL, vec![handle(self, 0)?]),
            StringOp::Realtoa => (
                ops::REALTOA,
                vec![self.real_operand(arg(0)?, celox_design::FloatPrecision::F64)?],
            ),
            StringOp::BitSize { elements } => {
                let array = self.expr(
                    arg(0)?,
                    Some(elements.checked_mul(celox_design::HANDLE_WIDTH)?),
                )?;
                return Some(result(StringMethod::ArrayBits(*elements), vec![array]));
            }
            StringOp::Len => (ops::LEN, vec![handle(self, 0)?]),
            _ => return None,
        };
        let value = result(
            StringMethod::Call {
                code,
                freeze: op.returns_string(),
            },
            values,
        );
        Some(value)
    }
}
