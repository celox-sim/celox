//! Inline calls in statements and expressions. Bind inputs
//! before the body and copy outputs back in actual-argument order. The
//! analyzer has already guarded the statements after each early return.

use super::*;
use crate::bitaccess::eval_constexpr;
use num_traits::ToPrimitive;
use std::borrow::Cow;
use veryl_analyzer::ir::{ArrayLiteralItem, AssignDestination, FunctionCall};

/// State shared by all calls in one module. Port connections and host
/// procedures lower after linking, when no new local slots can be added.
#[derive(Default)]
pub(super) struct Calls {
    pub stack: Vec<VarId>,
    pub locals: Option<Vec<VariableInfo>>,
    pub sites: Vec<celox_design::RuntimeEventSite>,
    pub allow_events: bool,
}

/// Calls run in operand order, before the expression that consumes their
/// return slots. Nested guards keep conditional operands lazy.
pub(super) struct Effects<'a> {
    pub active: &'a mut Calls,
    pub before: Vec<Stmt>,
}

impl Effects<'_> {
    /// A later call cannot invalidate an earlier, as-yet unsampled operand.
    /// This also catches two calls sharing the same return slot.
    pub fn preserve(&self, from: usize, earlier: &Expr) -> Option<()> {
        for stmt in &self.before[from..] {
            let mut conflict = false;
            stmt.visit(&mut |_| {}, &mut |dst| {
                earlier.reads(&mut |src| conflict |= src == dst);
            });
            if conflict {
                return None;
            }
        }
        Some(())
    }

    pub fn guard(&mut self, from: usize, cond: &Expr, skip_when: bool) -> Option<()> {
        if let Some(take) = known_condition(cond) {
            // An unreachable call cannot introduce an output driver.
            if take == skip_when {
                self.before.truncate(from);
            }
            return Some(());
        }
        self.preserve(from, cond)?;
        if from < self.before.len() {
            // X requires evaluating both ternary arms or the logical RHS.
            let skip = Expr {
                width: 1,
                signed: false,
                op: Op::Const(u8::from(skip_when).into(), Default::default()),
            };
            let truth = unary(UnaryOp::Or, cond.clone(), false);
            let enabled = binary(BinaryOp::NeCase, truth, skip, 1);
            let body = self.before.split_off(from);
            self.before.push(Stmt::If(enabled, body, Vec::new()));
        }
        Some(())
    }
}

/// One region of an unpacked input. Binding each item before the next
/// actual executes also snapshots expressions containing a function call.
#[derive(Clone, Copy)]
struct Formal<'a> {
    slot: usize,
    offset: usize,
    width: usize,
    shape: &'a [usize],
}

impl Formal<'_> {
    fn store(self, effects: &mut Effects<'_>, value: Expr) {
        let offset = Expr {
            width: usize::BITS as usize,
            signed: false,
            op: Op::Const(self.offset.into(), Default::default()),
        };
        let store = Stmt::Store(self.slot, offset, self.width, value);
        effects.before.push(Stmt::Blocking(Box::new(store)));
    }
}

impl Adapter<'_> {
    /// An automatic function has one declaration for all calls. Save only
    /// the slots that a nested or later invocation would overwrite.
    fn snapshot(&self, calls: &mut Calls, slot: usize) -> Option<(Stmt, Expr)> {
        let locals = calls.locals.as_mut()?;
        let index = self.variables.len() + locals.len();
        let mut variable = self.variables.get(slot)?.clone();
        variable.id = SourceVarId(u32::try_from(index).ok()?);
        variable.path = vec![format!("__celox_call_{index}")];
        variable.var_kind = VariableKind::Variable;
        locals.push(variable);
        let value = self.read(slot);
        let saved = Expr {
            op: Op::Read(index),
            ..value
        };
        Some((Stmt::Blocking(Box::new(Stmt::Assign(index, value))), saved))
    }

    pub(super) fn sample_if_written(
        &self,
        effects: &mut Effects<'_>,
        from: usize,
        value: &mut Expr,
    ) -> Option<()> {
        if effects.preserve(from, value).is_none() {
            // The operand can be a slice, a comparison, or a computed
            // multidimensional address. Capture the value at its own width.
            let slot = latch::temporary(
                self,
                effects.active.locals.as_mut()?,
                value.width,
                self.four_state,
            );
            let old = std::mem::replace(&mut value.op, Op::Read(slot));
            let sampled = Expr {
                width: value.width,
                signed: value.signed,
                op: old,
            };
            effects
                .before
                .insert(from, Stmt::Blocking(Box::new(Stmt::Assign(slot, sampled))));
        }
        Some(())
    }

    /// The next argument can invoke this same function, even indirectly.
    /// Restore the bindings already made for the enclosing invocation as
    /// soon as the nested call returns, before evaluating any later item.
    fn protect_inputs(&self, calls: &mut Calls, inputs: Vec<Stmt>) -> Option<Vec<Stmt>> {
        if inputs.iter().all(|s| matches!(s, Stmt::Blocking(_))) {
            return Some(inputs);
        }
        let mut bound = crate::HashSet::default();
        let mut block = Vec::with_capacity(inputs.len());
        for stmt in inputs {
            if let Stmt::Blocking(store) = &stmt {
                store.visit(&mut |_| {}, &mut |dst| {
                    bound.insert(dst);
                });
                block.push(stmt);
                continue;
            }
            let mut overwritten = Vec::new();
            stmt.visit(&mut |_| {}, &mut |dst| {
                if bound.contains(&dst) {
                    overwritten.push(dst);
                }
            });
            overwritten.sort_unstable();
            overwritten.dedup();
            let mut restore = Vec::new();
            for slot in overwritten {
                let (save, value) = self.snapshot(calls, slot)?;
                block.push(save);
                restore.push(Stmt::Blocking(Box::new(Stmt::Assign(slot, value))));
            }
            block.push(stmt);
            block.extend(restore);
        }
        Some(block)
    }

    fn bind_array(
        &self,
        formal: Formal<'_>,
        actual: &Expression,
        effects: &mut Effects<'_>,
    ) -> Option<()> {
        let Formal {
            slot,
            offset,
            width,
            shape,
        } = formal;
        if let Some((&count, tail)) = shape.split_first()
            && let Expression::ArrayLiteral(items, _) = actual
        {
            let stride = width.checked_div(count)?;
            // Explicit entries fill the low indices. A default can occur
            // anywhere in source order and supplies the remaining suffix.
            let mut entries = Vec::with_capacity(items.len());
            let mut used = 0usize;
            let mut default = false;
            for item in items {
                let entry = match item {
                    ArrayLiteralItem::Value(expr, repeat) => {
                        let n = match repeat {
                            Some(r) => eval_constexpr(r)?.to_usize()?,
                            None => 1,
                        };
                        let start = used;
                        used = used.checked_add(n)?;
                        (expr, Some((start, n)))
                    }
                    ArrayLiteralItem::Defaul(expr) if !default => {
                        default = true;
                        (expr, None)
                    }
                    _ => return None,
                };
                entries.push(entry);
            }
            if used > count || (!default && used != count) {
                return None;
            }
            for (expr, range) in entries {
                let (start, n) = range.unwrap_or((used, count - used));
                if n == 0 {
                    return None;
                }
                let item = Formal {
                    slot,
                    offset: offset + start * stride,
                    width: stride,
                    shape: tail,
                };
                self.bind_array(item, expr, effects)?;
                // Repeat the sampled item without repeating side effects.
                for i in 1..n {
                    let value = Expr {
                        width: stride,
                        signed: false,
                        op: Op::Select(Box::new(self.read(slot)), item.offset),
                    };
                    Formal {
                        offset: item.offset + i * stride,
                        ..item
                    }
                    .store(effects, value);
                }
            }
            return Some(());
        }

        let count = shape.iter().product::<usize>();
        let element = width.checked_div(count)?;
        let signed = expression_signed(actual);
        let source_count = actual.comptime().r#type.total_array()?;
        let context = (source_count == 1).then_some(ValueContext {
            width: element,
            signed,
        });
        let source = self.value(actual, context, Some(effects))?;
        if source_count == count && source.width == width {
            formal.store(effects, source);
            return Some(());
        }
        // A scalar default broadcasts through every remaining dimension.
        // An array actual is converted independently at each element.
        if source_count != 1 && source_count != count {
            return None;
        }
        let bits = source.width.checked_div(source_count)?;
        for index in 0..count {
            let value = if source_count == 1 {
                source.clone()
            } else {
                let item = Expr {
                    width: bits,
                    signed,
                    op: Op::Select(Box::new(source.clone()), index * bits),
                };
                Expr {
                    width: element,
                    signed,
                    op: Op::Unary(UnaryOp::Ident, Box::new(item)),
                }
            };
            Formal {
                slot,
                offset: offset + index * element,
                width: element,
                shape: &[],
            }
            .store(effects, value);
        }
        Some(())
    }

    /// Evaluate a selector once, even for a case that has only a default.
    pub(super) fn selector<'a>(
        &self,
        expr: &'a Expression,
        before: &mut Vec<Stmt>,
        active: &mut Calls,
    ) -> Option<Cow<'a, Expression>> {
        if let Expression::Term(factor) = expr
            && let Factor::FunctionCall(call) = factor.as_ref()
            && (!call.comptime.is_const || !call.outputs.is_empty())
        {
            let id = self.call_result(call, before, active)?;
            let mut ct = call.comptime.clone();
            ct.is_const = false;
            return Some(Cow::Owned(Expression::Term(Box::new(Factor::Variable(
                id,
                Default::default(),
                Default::default(),
                ct,
            )))));
        }
        Some(Cow::Borrowed(expr))
    }

    pub(super) fn call_result(
        &self,
        call: &FunctionCall,
        before: &mut Vec<Stmt>,
        active: &mut Calls,
    ) -> Option<VarId> {
        let function = self.module.functions.get(&call.id)?;
        let body = function.get_function(call.index.as_deref().unwrap_or_default())?;
        before.push(self.call(call, None, active)?);
        body.ret
    }

    pub(super) fn local(&self, id: VarId) -> bool {
        matches!(
            self.module.variables[&id].affiliation,
            Affiliation::Function | Affiliation::AlwaysFf | Affiliation::AlwaysComb
        )
    }

    pub(super) fn store(&self, destinations: &[AssignDestination], stmt: Stmt) -> Option<Stmt> {
        // drive_ordered already classified each part of the assignment.
        if matches!(stmt, Stmt::Call(_)) {
            return Some(stmt);
        }
        let immediate = self.local(destinations.first()?.id);
        debug_assert!(
            destinations
                .iter()
                .all(|dst| self.local(dst.id) == immediate)
        );
        Some(if immediate {
            Stmt::Blocking(Box::new(stmt))
        } else {
            stmt
        })
    }

    pub(super) fn copy_out(
        &self,
        source: VarId,
        dst: &[AssignDestination],
        live: &[usize],
        active: &mut Calls,
        block: &mut Vec<Stmt>,
    ) -> Option<()> {
        let slot = *self.ids.get(&source)?;
        let mut input = self.read(slot);
        let mut restore = Vec::new();
        let selected = if let [dst] = dst
            && (!dst.index.indices.is_empty() || !dst.select.is_empty())
        {
            let target = self.local_target(dst.id)?;
            let mut effects = Effects {
                active,
                before: Vec::new(),
            };
            let access = self.selection(&target, &dst.index, &dst.select, Some(&mut effects))?;
            // An output subscript can invoke this same function. Preserve
            // its enclosing outputs until the subscript has been consumed.
            if !effects.before.is_empty() {
                for &i in live {
                    if effects.preserve(0, &self.read(i)).is_none() {
                        let (save, saved) = self.snapshot(effects.active, i)?;
                        block.push(save);
                        if i == slot {
                            input = saved.clone();
                        }
                        restore.push(Stmt::Blocking(Box::new(Stmt::Assign(i, saved))));
                    }
                }
                block.extend(effects.before);
            }
            Some((target.slot, access))
        } else {
            None
        };
        let value = self.convert_output(input, &self.module.variables.get(&source)?.r#type, dst);
        let resize = |width| {
            Some(if value.width == width {
                value
            } else {
                Expr {
                    width,
                    signed: value.signed,
                    op: Op::Unary(UnaryOp::Ident, Box::new(value)),
                }
            })
        };
        let stmt = if let Some((slot, access)) = selected {
            let width = access.width;
            self.writes(vec![(slot, access)], width, resize(width)?)?
        } else {
            if dst.len() > 1 && self.needs_individual_stores(dst) {
                self.drive_ordered(dst, active, |w, _| Some((Vec::new(), resize(w)?)))?
            } else {
                self.drive(dst, false, resize)?
            }
        };
        let store = self.store(dst, stmt)?;
        let deferred = matches!(dst,[d] if !self.local(d.id) && !crate::bitaccess::is_static_access(&d.index,&d.select));
        block.push(if deferred {
            Stmt::CopyOut(Box::new(store))
        } else {
            store
        });
        block.extend(restore);
        Some(())
    }

    pub(super) fn call_inputs(&self, call: &FunctionCall, active: &mut Calls) -> Option<Vec<Stmt>> {
        let function = self.module.functions.get(&call.id)?;
        let body = function.get_function(call.index.as_deref().unwrap_or_default())?;
        let mut inputs = Effects {
            active,
            before: Vec::new(),
        };
        for (path, actual) in &call.inputs {
            let id = *body.arg_map.get(path)?;
            let slot = *self.ids.get(&id)?;
            if !self.local(id) {
                return None;
            }
            let variable = &self.variables[slot];
            if !variable.array_dims.is_empty() {
                let formal = Formal {
                    slot,
                    offset: 0,
                    width: variable.width,
                    shape: &variable.array_dims,
                };
                self.bind_array(formal, actual, &mut inputs)?;
                continue;
            }
            let rhs = self.coerce(
                actual,
                &self.module.variables.get(&id)?.r#type,
                ValueContext {
                    width: self.variables[slot].width,
                    signed: expression_signed(actual),
                },
                Some(&mut inputs),
            )?;
            inputs
                .before
                .push(Stmt::Blocking(Box::new(Stmt::Assign(slot, rhs))));
        }
        self.protect_inputs(inputs.active, inputs.before)
    }

    pub(super) fn clear_locals(&self, fresh: &[usize], block: &mut Vec<Stmt>) {
        for &slot in fresh {
            let variable = &self.variables[slot];
            let bits = if variable.is_4state && self.four_state {
                (num_bigint::BigUint::from(1u8) << variable.width) - 1u8
            } else {
                Default::default()
            };
            let initial = Expr {
                width: variable.width,
                signed: variable.signed,
                op: Op::Const(bits.clone(), bits),
            };
            block.push(Stmt::Blocking(Box::new(Stmt::Assign(slot, initial))));
        }
    }

    pub(super) fn call(
        &self,
        call: &FunctionCall,
        destination: Option<&[AssignDestination]>,
        active: &mut Calls,
    ) -> Option<Stmt> {
        if active.stack.contains(&call.id) {
            return None;
        }
        let function = self.module.functions.get(&call.id)?;
        let body = function.get_function(call.index.as_deref().unwrap_or_default())?;
        let mut block = self.call_inputs(call, active)?;
        // Re-entry from an actual is finite syntax. Re-entry from the
        // function body would recursively inline the same declaration.
        active.stack.push(call.id);
        let statements = self.statements_in(&body.statements, None, active, false, None)?;
        active.stack.pop();
        // Automatic locals and outputs start fresh on every invocation.
        // Veryl prefixes their paths with the owning function name. Inspect
        // only written slots, since the others cannot retain a prior write.
        let name = function.name.to_string();
        let mut fresh = Vec::new();
        if let Some(id) = body.ret {
            if !self.local(id) {
                return None;
            }
            fresh.push(*self.ids.get(&id)?);
        }
        for stmt in &statements {
            stmt.visit(&mut |_| {}, &mut |slot| {
                let Some(v) = self.variables.get(slot) else {
                    return;
                };
                if matches!(v.var_kind, VariableKind::Variable | VariableKind::Output)
                    && let [.., owner, _] = v.path.as_slice()
                    && *owner == name
                {
                    fresh.push(slot);
                }
            });
        }
        fresh.sort_unstable();
        fresh.dedup();
        self.clear_locals(&fresh, &mut block);
        block.extend(statements);
        for (path, actual) in &call.outputs {
            let id = *body.arg_map.get(path)?;
            if !self.local(id) || !self.variables[*self.ids.get(&id)?].array_dims.is_empty() {
                return None;
            }
            self.copy_out(id, actual, &fresh, active, &mut block)?;
        }
        if let Some(dst) = destination {
            let result = body.ret?;
            if !self.local(result) {
                return None;
            }
            self.copy_out(result, dst, &fresh, active, &mut block)?;
        }
        Some(Stmt::Call(block))
    }
}
