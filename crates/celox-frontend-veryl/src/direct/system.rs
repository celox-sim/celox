//! Pure system functions in Veryl expressions.

use super::*;
use crate::context_width::{system_function_dimension, system_function_type_size};
use celox_design::BinaryOp;
use num_bigint::BigUint;
use veryl_analyzer::ir::{SystemFunctionCall, SystemFunctionKind, ValueVariant};

fn constant(value: impl Into<BigUint>, width: usize) -> Expr {
    Expr {
        width,
        signed: false,
        op: Op::Const(value.into(), Default::default()),
    }
}

/// A display argument with output bindings drives ordinary RTL values.
/// The rest of the combinational block must observe the updated bindings.
pub(super) fn observes_output_calls(comb: &ir::CombDeclaration) -> bool {
    comb.statements.iter().any(|stmt| {
        let Statement::SystemFunctionCall(call) = stmt else { return false };
        let (SystemFunctionKind::Display(args) | SystemFunctionKind::Write(args)) = &call.kind else {
            return false;
        };
        args.iter().any(|arg| {
            let value: &Expression = &arg.0;
            matches!(value, Expression::Term(f) if matches!(f.as_ref(), Factor::FunctionCall(call) if !call.outputs.is_empty()))
        })
    })
}

impl Adapter<'_> {
    pub(super) fn system_function(
        &self,
        call: &SystemFunctionCall,
        effects: Option<&mut Effects<'_>>,
    ) -> Option<Expr> {
        use SystemFunctionKind as S;
        Some(match &call.kind {
            S::Bits(input) | S::Size(input, _) => {
                let ct = input.0.comptime();
                let ty = match &ct.value {
                    ValueVariant::Type(ty) => ty,
                    _ => &ct.r#type,
                };
                let result = if let S::Size(_, dimension) = &call.kind {
                    let dim = system_function_dimension(dimension.as_ref())?;
                    system_function_type_size(ty, dim)
                        .or_else(|| if dim == 1 { width(&input.0) } else { None })
                        .unwrap_or(0)
                } else {
                    ty.total_width()
                        .and_then(|w| w.checked_mul(ty.total_array().unwrap_or(1)))
                        .or_else(|| width(&input.0))?
                };
                constant(result, 32)
            }
            S::Signed(input) | S::Unsigned(input) => unary(
                UnaryOp::Ident,
                self.value(&input.0, None, effects)?,
                matches!(call.kind, S::Signed(_)),
            ),
            S::Onehot(input) => {
                let arg = self.value(&input.0, None, effects)?;
                let w = arg.width;
                let below = binary(BinaryOp::Sub, arg.clone(), constant(1u8, w), w);
                let overlap = binary(BinaryOp::And, arg.clone(), below, w);
                let any = binary(BinaryOp::Ne, arg, constant(0u8, w), 1);
                let single = binary(BinaryOp::Eq, overlap, constant(0u8, w), 1);
                binary(BinaryOp::LogicAnd, any, single, 1)
            }
            S::Clog2(input) => {
                let arg = self.value(&input.0, None, effects)?;
                let w = arg.width;
                // For nonzero n, ceil(log2(n)) = width - leading_zeros(n-1).
                let nonzero = binary(BinaryOp::Ne, arg.clone(), constant(0u8, w), 1);
                let below = binary(BinaryOp::Sub, arg, constant(1u8, w), w);
                let leading = unary(UnaryOp::CountLeadingZeros, below, false);
                let count = binary(BinaryOp::Sub, constant(w, 32), leading, 32);
                Expr {
                    width: 32,
                    signed: false,
                    op: Op::Mux(
                        Box::new(nonzero),
                        Box::new(count),
                        Box::new(constant(0u8, 32)),
                    ),
                }
            }
            _ => return None,
        })
    }
}

impl Adapter<'_> {
    /// The message argument expressions of an assertion execute even
    /// when it passes. Only publication of the report is conditional.
    pub(super) fn clocked_task(
        &self,
        call: &SystemFunctionCall,
        active: &mut Calls,
    ) -> Option<Stmt> {
        use SystemFunctionKind as S;
        use celox_design::RuntimeEventKind;
        use ir::AssertKind;
        if !active.allow_events {
            return None;
        }
        let mut effects = Effects {
            active,
            before: Vec::new(),
        };
        let (condition, args) = match &call.kind {
            S::Display(args) | S::Write(args) => (None, args),
            S::Assert {
                cond,
                kind: AssertKind::Continue,
                args,
                ..
            } => (Some(self.value(&cond.0, None, Some(&mut effects))?), args),
            _ => return None,
        };
        let mut site = crate::testbench::runtime_event_site_for_assert(&AssertKind::Continue, args);
        site.kind = match call.kind {
            S::Display(_) => RuntimeEventKind::Display,
            S::Write(_) => RuntimeEventKind::Write,
            _ => site.kind,
        };
        let mut values = Vec::with_capacity(site.arg_widths.len());
        for (i, arg) in args
            .iter()
            .skip(usize::from(site.template.is_some()))
            .enumerate()
        {
            let from = effects.before.len();
            let value = self.value(&arg.0, None, Some(&mut effects))?;
            for earlier in condition.iter().chain(&values) {
                effects.preserve(from, earlier)?;
            }
            site.arg_widths[i] = value.width;
            site.arg_signed[i] = arg.0.comptime().expr_context.signed;
            values.push(value);
        }
        site.arg_is_handle.clone_from(&site.arg_is_string);
        let sites = &mut effects.active.sites;
        let emit = Stmt::Emit(sites.len(), values);
        sites.push(site);
        let event = if let Some(condition) = condition {
            Stmt::If(condition, Vec::new(), vec![emit])
        } else {
            emit
        };
        if effects.before.is_empty() {
            Some(event)
        } else {
            effects.before.push(event);
            Some(Stmt::Block(effects.before))
        }
    }
}

impl Adapter<'_> {
    /// A string variable holds a heap handle, independent of the length
    /// in bytes of a particular literal or either conditional branch.
    pub(super) fn string_value(
        &self,
        expr: &Expression,
        effects: Option<&mut Effects<'_>>,
    ) -> Option<Expr> {
        let width = celox_design::HANDLE_WIDTH;
        let op = match expr {
            Expression::Term(factor) => match factor.as_ref() {
                Factor::Variable(id, index, select, ct) if !ct.is_const => {
                    let value = self.selected_value(*id, index, select, false, effects)?;
                    return (value.width == width).then_some(value);
                }
                Factor::FunctionCall(call) => {
                    let effects = effects?;
                    let id = self.call_result(call, &mut effects.before, effects.active)?;
                    return Some(self.read(*self.ids.get(&id)?));
                }
                _ => {
                    let value = expr.comptime().get_value().ok()?;
                    let n = value.width().div_ceil(8);
                    let bytes = value.payload().to_bytes_be();
                    let mut data = vec![0; n];
                    let count = bytes.len().min(n);
                    data[n - count..].copy_from_slice(&bytes[bytes.len() - count..]);
                    Op::String(data)
                }
            },
            Expression::Ternary(test, yes, no, _) if !self.four_state => {
                let test = self.value(test, None, effects)?;
                let yes = self.string_value(yes, None)?;
                let no = self.string_value(no, None)?;
                Op::Mux(Box::new(test), Box::new(yes), Box::new(no))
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
