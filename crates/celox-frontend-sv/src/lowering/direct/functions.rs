//! Bind side-effect-free functions before sizing their containing expression.
use super::*;
use sv::ir::{Callee, InsideItem, ParamDirection, SystemFunction};

impl Context<'_> {
    pub(super) fn inline(&self, expr: &mut SourceExpr, active: &mut Vec<String>) -> Option<()> {
        match expr {
            SourceExpr::Binary { left, right, .. } => {
                self.inline(left, active)?;
                self.inline(right, active)?;
            }
            SourceExpr::Unary { expr, .. } | SourceExpr::Resize { expr, .. } => {
                self.inline(expr, active)?
            }
            SourceExpr::Select { expr, msb, lsb, .. } => {
                self.inline(expr, active)?;
                self.sampled_index(msb, active)?;
                self.sampled_index(lsb, active)?;
            }
            SourceExpr::Mux {
                condition,
                then_expr,
                else_expr,
            } => {
                self.inline(condition, active)?;
                self.inline(then_expr, active)?;
                self.inline(else_expr, active)?;
            }
            SourceExpr::Concat(parts) | SourceExpr::RepeatConcat { parts, .. } => {
                for arg in parts {
                    self.inline(arg, active)?;
                }
            }
            SourceExpr::Inside { expr, items } => {
                self.inline(expr, active)?;
                for item in items {
                    match item {
                        InsideItem::Value(value) => self.inline(value, active)?,
                        InsideItem::Range { low, high } => {
                            self.inline(low, active)?;
                            self.inline(high, active)?;
                        }
                    }
                }
            }
            SourceExpr::Call { callee, args, .. } => {
                if let Callee::System(function) = callee
                    && function.reads_sampled_values()
                    && *function != SystemFunction::Sampled
                {
                    *expr = self.historical(*function, args)?;
                    return self.inline(expr, active);
                }
                for arg in args.iter_mut().flatten() {
                    self.inline(arg, active)?;
                }
                if matches!(callee, Callee::System(SystemFunction::Sampled)) {
                    let [Some(arg)] = args.as_slice() else {
                        return None;
                    };
                    let mut names = HashSet::default();
                    procedural::expr_idents(arg, &mut names);
                    if names.iter().any(|name| {
                        self.names
                            .get(name)
                            .is_some_and(|i| !self.variables[i].hidden)
                            && !self.sampled.contains_key(name)
                    }) {
                        return None;
                    }
                    *expr = ff::rename_idents(arg, &self.sampled);
                    return Some(());
                }
                let invoke = match callee {
                    Callee::Subroutine(name) => {
                        self.dpi_import(name).is_some()
                            || self.function_decl(name).is_some_and(|sub| {
                                if self.process_random.is_some() || self.clocked {
                                    return true;
                                }
                                let pure = self.expression_function(sub);
                                // A substituted expression cannot retain a formal's
                                // unpacked dimensions, declared indices or real type.
                                // Keep such calls in their own typed activation.
                                if pure
                                    && (active.contains(name)
                                        || sub.params.iter().any(|p| p.default.is_some())
                                        || !sub.persistent_locals.is_empty()
                                        || Self::function_result(sub).is_none()
                                        || sub.params.iter().any(|p| {
                                            p.direction != ParamDirection::Input
                                                || !self.inline_type(&p.name, &p.r#type)
                                        })
                                        || sub
                                            .return_var
                                            .as_ref()
                                            .zip(sub.return_type.as_ref())
                                            .is_some_and(|(name, ty)| !self.inline_type(name, ty)))
                                {
                                    return true;
                                }
                                // Inlining a formal used twice would repeat a
                                // nested call's copy-out. Bind such actuals once.
                                self.copy_out_function(sub)
                                    && (!pure
                                        || args.iter().flatten().any(|arg| {
                                            procedural::expr_calls(arg, &mut |callee| {
                                                matches!(callee, Callee::Subroutine(_))
                                            })
                                        }))
                            })
                    }
                    Callee::System(SystemFunction::Urandom | SystemFunction::UrandomRange)
                        if self.comb_random =>
                    {
                        true
                    }
                    Callee::System(SystemFunction::Random | SystemFunction::DistUniform)
                        if !self.calls.initialized.is_empty() =>
                    {
                        true
                    }
                    _ => self.process_random.is_some() || self.clocked,
                };
                if invoke {
                    if let Callee::Subroutine(name) = callee
                        && self.result_precision(name).is_none()
                    {
                        let (width, signed) = self.result_shape(name)?;
                        *expr = SourceExpr::Resize {
                            width,
                            signed,
                            expr: Box::new(expr.clone()),
                        };
                    }
                    return Some(());
                }
                if let Callee::Subroutine(name) = callee {
                    if active.contains(name) {
                        return None;
                    }
                    active.push(name.clone());
                    let result = self.function(name, args, active)?;
                    active.pop();
                    *expr = result;
                } else if !matches!(callee, Callee::System(f) if f.is_real_math())
                    && !matches!(
                        callee,
                        Callee::Stream(_)
                            | Callee::Lookup { .. }
                            | Callee::System(
                                SystemFunction::Countbits
                                    | SystemFunction::Countones
                                    | SystemFunction::Isunknown
                                    | SystemFunction::Clog2
                                    | SystemFunction::Onehot
                                    | SystemFunction::Onehot0
                                    | SystemFunction::Time
                                    | SystemFunction::Stime
                                    | SystemFunction::Realtime
                                    | SystemFunction::Bitstoreal
                                    | SystemFunction::Bitstoshortreal
                                    | SystemFunction::Realtobits
                                    | SystemFunction::Shortrealtobits
                                    | SystemFunction::Itor
                                    | SystemFunction::Rtoi
                            )
                    )
                {
                    // Substitution can discard or duplicate an actual.
                    // Its evaluation must therefore be side-effect free.
                    return None;
                }
            }
            SourceExpr::Literal(_) | SourceExpr::Ident(_) => {}
        }
        Some(())
    }

    fn function_result(sub: &sv::ir::Subroutine) -> Option<&SourceExpr> {
        match sub.body.as_slice() {
            [SourceStmt::Return(Some(value))] => Some(value),
            [
                SourceStmt::Assign {
                    lhs: sv::ir::LValue::Ident(dest),
                    rhs,
                    nonblocking: false,
                },
            ] if sub.return_var.as_ref() == Some(dest) => Some(rhs),
            _ => None,
        }
    }

    fn function(
        &self,
        name: &str,
        args: &[Option<SourceExpr>],
        active: &mut Vec<String>,
    ) -> Option<SourceExpr> {
        let sub = self
            .module
            .subroutines()
            .iter()
            .find(|sub| sub.name == name)?;
        if sub.class_member
            || sub.is_task
            || !sub.persistent_locals.is_empty()
            || args.len() > sub.params.len()
        {
            return None;
        }
        let mut result = Self::function_result(sub)?.clone();
        if sub
            .return_var
            .as_ref()
            .is_some_and(|name| result.reads(name))
        {
            return None;
        }
        for (i, param) in sub.params.iter().enumerate() {
            if param.direction != ParamDirection::Input || !param.leaves.is_empty() {
                return None;
            }
            let mut actual = args
                .get(i)
                .and_then(Option::as_ref)
                .or(param.default.as_ref())?
                .clone();
            if args.get(i).is_none_or(Option::is_none) {
                self.inline(&mut actual, active)?;
            }
            let actual = self.convert(actual, &param.name)?;
            result = result.substitute(&param.name, &actual)?;
        }
        self.inline(&mut result, active)?;
        self.convert(result, sub.return_var.as_ref()?)
    }

    fn inline_type(&self, name: &str, ty: &sv::ir::Type) -> bool {
        integral(ty)
            && ty.unpacked_ranges().is_empty()
            && self
                .names
                .get(name)
                .and_then(|id| self.variables.get(id))
                .is_some_and(|v| matches!(v.packed_ranges.as_slice(), [] | [(0.., 0)]))
    }

    fn convert(&self, expr: SourceExpr, name: &str) -> Option<SourceExpr> {
        let ty = self.variables.get(self.names.get(name)?)?;
        let (_, signed) = self.natural(&expr)?;
        let cast = |expr, signed| SourceExpr::Resize {
            expr: Box::new(expr),
            width: ty.width,
            signed,
        };
        let mut value = cast(expr, signed);
        if !ty.is_4state {
            value = SourceExpr::Unary {
                op: sv::ir::UnaryOp::ToTwoState,
                expr: Box::new(value),
            };
        }
        Some(if signed != ty.signed {
            cast(value, ty.signed)
        } else {
            value
        })
    }

    pub(super) fn bit_function(
        &mut self,
        function: SystemFunction,
        args: &[Option<SourceExpr>],
    ) -> Option<Expr> {
        use SystemFunction::*;
        if matches!(function, ResolveStrength | PassStrength { .. }) {
            let endpoints = args
                .iter()
                .map(|arg| self.operand(arg.as_ref()?))
                .collect::<Option<Vec<_>>>()?;
            return Some(Expr {
                width: 8,
                signed: false,
                op: Op::Channel {
                    resistive: matches!(function, PassStrength { resistive: true }),
                    endpoints,
                },
            });
        }
        if function == Countbits {
            let (width, signed) = function.result_type()?;
            let args = args
                .iter()
                .map(|arg| self.operand(arg.as_ref()?))
                .collect::<Option<Vec<_>>>()?;
            return (args.len() >= 2).then_some(Expr {
                width,
                signed,
                op: Op::CountBits(args),
            });
        }
        let [Some(arg)] = args else { return None };
        let value = self.operand(arg)?;
        let bits = value.width;
        let bind = matches!(function, Isunknown | Clog2) && !stateful::pure(&value);
        let value = if bind {
            Expr {
                width: bits,
                signed: value.signed,
                op: Op::Index(Some(0), Box::new(value)),
            }
        } else {
            value
        };
        let known = Expr {
            width: bits,
            signed: false,
            op: Op::Unary(UnaryOp::ToTwoState, Box::new(value.clone())),
        };
        let (width, signed) = function.result_type()?;
        let integer = |v: usize, width| Expr {
            width,
            signed: false,
            op: Op::Const(BigUint::from(v), BigUint::default()),
        };
        let op = match function {
            Time | Stime => {
                let Op::Const(units, mask) = value.op else {
                    return None;
                };
                let units = u64::try_from(units).ok()?;
                if units == 0 || mask != BigUint::default() {
                    return None;
                }
                Op::Time(units)
            }
            Isunknown => Op::Binary(BinaryOp::NeCase, Box::new(value), Box::new(known)),
            Countones => Op::Unary(UnaryOp::PopCount, Box::new(known)),
            Onehot | Onehot0 => {
                let count = Expr {
                    width: 32,
                    signed: false,
                    op: Op::Unary(UnaryOp::PopCount, Box::new(known)),
                };
                let compare = if function == Onehot {
                    BinaryOp::Eq
                } else {
                    BinaryOp::LeU
                };
                Op::Binary(compare, Box::new(count), Box::new(integer(1, 32)))
            }
            Clog2 => {
                let small = predicate(
                    Op::Binary(
                        BinaryOp::LeU,
                        Box::new(known.clone()),
                        Box::new(integer(1, bits)),
                    ),
                    1,
                );
                let previous = Expr {
                    width: bits,
                    signed: false,
                    op: Op::Binary(BinaryOp::Sub, Box::new(known), Box::new(integer(1, bits))),
                };
                let zeros = Expr {
                    width,
                    signed: false,
                    op: Op::Unary(UnaryOp::CountLeadingZeros, Box::new(previous)),
                };
                let length = Expr {
                    width,
                    signed,
                    op: Op::Binary(
                        BinaryOp::Sub,
                        Box::new(integer(bits, width)),
                        Box::new(zeros),
                    ),
                };
                Op::Mux(
                    Box::new(small),
                    Box::new(integer(0, width)),
                    Box::new(length),
                )
            }
            _ => return None,
        };
        let result = Expr { width, signed, op };
        Some(if bind {
            Expr {
                width,
                signed,
                op: Op::Index(None, Box::new(result)),
            }
        } else {
            result
        })
    }
}
