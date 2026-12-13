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
            S::IsUnknown(input) => {
                let arg = self.value(&input.0, None, effects)?;
                let bits = unary(UnaryOp::ToTwoState, arg.clone(), false);
                binary(BinaryOp::NeCase, arg, bits, 1)
            }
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
        if let S::Readmemh(filename, output) = &call.kind {
            let (slot, value) = self.memory_value(filename, output, &mut active.sites)?;
            return Some(Stmt::Assign(slot, value));
        }
        let mut effects = Effects {
            active,
            before: Vec::new(),
        };
        let (mut condition, args, kind) = match &call.kind {
            S::Display(args) | S::Write(args) => (None, args.as_slice(), AssertKind::Continue),
            S::Finish => (None, &[][..], AssertKind::Continue),
            S::Assert {
                cond, kind, args, ..
            } => (
                Some(self.value(&cond.0, None, Some(&mut effects))?),
                args.as_slice(),
                *kind,
            ),
            _ => return None,
        };
        let mut site = crate::testbench::runtime_event_site_for_assert(&kind, args);
        site.kind = match call.kind {
            S::Finish => RuntimeEventKind::Finish,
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
            for earlier in condition.iter_mut().chain(&mut values) {
                self.sample_if_written(&mut effects, from, earlier)?;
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

impl Adapter<'_> {
    pub(super) fn memory_value(
        &self,
        filename: &ir::SystemFunctionInput,
        output: &ir::SystemFunctionOutput,
        sites: &mut Vec<celox_design::RuntimeEventSite>,
    ) -> Option<(usize, Expr)> {
        use celox_frontend_core::direct::{FixedLoad, memory_reports};
        let (slot, descriptor) = match output {
            ir::SystemFunctionOutput::Local(destinations) => {
                let (var, load) =
                    crate::module::readmem_load(self.module, filename, destinations, 16, |dst| {
                        dst.index
                            .eval_value(&mut veryl_analyzer::Context::default())
                    })
                    .ok()?;
                (*self.ids.get(&var)?, load)
            }
            ir::SystemFunctionOutput::Hier(reference) => {
                if !reference.index.indices.is_empty()
                    || !reference.select.is_empty()
                    || reference.select.1.is_some()
                {
                    return None;
                }
                let target = self.hierarchical_target(&reference.inst_path, &reference.var_path)?;
                let info = self.variables.get(target.slot)?;
                let depth = info
                    .array_dims
                    .iter()
                    .try_fold(1usize, |acc, &n| acc.checked_mul(n))?;
                if info.array_dims.is_empty() || depth == 0 || !info.width.is_multiple_of(depth) {
                    return None;
                }
                let load =
                    crate::module::memory_file_load(filename, 16, info.width / depth, 0, depth)
                        .ok()?;
                (target.slot, load)
            }
        };
        let reports = memory_reports(
            sites,
            &self.module.name.to_string(),
            descriptor.location.clone(),
        );
        let width = self.variables[slot].width;
        let current = Expr {
            width,
            signed: false,
            op: Op::Read(slot),
        };
        let load = FixedLoad {
            descriptor,
            text: None,
            reports,
        };
        let value = Expr {
            width,
            signed: false,
            op: Op::ReadMemory(Box::new(load), vec![current]),
        };
        Some((slot, value))
    }
}
