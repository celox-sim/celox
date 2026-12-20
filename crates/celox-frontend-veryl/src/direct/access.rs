//! Packed and unpacked selects share a logical bit address. Each index
//! must stay inside its own dimension, even when its flattened offset
//! would still address an element of an adjacent row.

use super::instance::Target;
use super::*;
use crate::bitaccess::{
    PartSelectGeometry, eval_var_select, fold_array_range, is_static_access, select_geometry,
};
use celox_design::BinaryOp;
use num_traits::ToPrimitive;
use veryl_analyzer::ir::{AssignDestination, AssignStatement, VarIndex, VarSelect};

pub(super) struct Selection {
    pub width: usize,
    // Usually a single span. An indexed part select can straddle the low
    // end of a row or the boundary of two rows, requiring separate spans.
    offsets: Vec<Expr>,
}

fn literal(value: usize) -> Expr {
    Expr {
        width: usize::BITS as usize,
        signed: false,
        op: Op::Const(value.into(), Default::default()),
    }
}

fn plus(base: Option<&Expr>, relative: Expr) -> Expr {
    match base {
        None => relative,
        Some(base) => binary(
            BinaryOp::Add,
            base.clone(),
            relative,
            usize::BITS as usize + 1,
        ),
    }
}

fn position(index: Expr, scale: usize) -> Expr {
    // Preserve the sign and all product bits through the bounds check.
    // In particular, a wide or negative index must not wrap to element 0.
    let signed = index.signed;
    let width = (index.width + (usize::BITS - scale.leading_zeros()) as usize)
        .max(usize::BITS as usize + 1);
    let index = Expr {
        width,
        signed,
        op: Op::Unary(UnaryOp::Ident, Box::new(index)),
    };
    if scale == 1 {
        index
    } else {
        binary(BinaryOp::Mul, index, literal(scale), width)
    }
}

fn checked_offset(position: Expr, stride: usize, limit: usize, total: usize) -> Expr {
    let valid = binary(BinaryOp::LtU, position.clone(), literal(limit), 1);
    // Out-of-range offsets must neither wrap nor point into the next row.
    // The interpreter treats the first bit past the variable as invalid.
    let width = usize::BITS as usize + 1;
    let term = binary(BinaryOp::Mul, position, literal(stride), width);
    Expr {
        width,
        signed: false,
        op: Op::Mux(Box::new(valid), Box::new(term), Box::new(literal(total))),
    }
}

/// Unrolling leaves a blocking assignment to each iteration's local
/// subscript. Resolve the resulting checked offset before computing the
/// definitely assigned bits. Keep the local itself for reflection.
pub(super) fn fold_local_offsets(body: &mut [Stmt], vars: &[VariableInfo]) {
    fn offset(expr: &Expr, known: &HashMap<usize, usize>) -> Option<usize> {
        let value = match &expr.op {
            Op::Const(n, mask) if mask.bits() == 0 => n.to_usize()?,
            Op::Read(id) => *known.get(id)?,
            Op::Unary(UnaryOp::Ident, src) => {
                let n = offset(src, known)?;
                if expr.signed
                    && expr.width > src.width
                    && src.width <= usize::BITS as usize
                    && n >> (src.width - 1) != 0
                {
                    return None;
                }
                n
            }
            Op::Binary(BinaryOp::Mul, a, b) => offset(a, known)?.checked_mul(offset(b, known)?)?,
            Op::Binary(BinaryOp::Add, a, b) => offset(a, known)?.checked_add(offset(b, known)?)?,
            Op::Binary(BinaryOp::LtU, a, b) => usize::from(offset(a, known)? < offset(b, known)?),
            Op::Mux(cond, a, b) => offset(if offset(cond, known)? != 0 { a } else { b }, known)?,
            _ => return None,
        };
        (expr.width >= usize::BITS as usize || value >> expr.width == 0).then_some(value)
    }
    let mut known = HashMap::default();
    for stmt in body {
        if let Stmt::Blocking(local) = stmt
            && let Stmt::Assign(id, value) = &**local
            && let Op::Const(n, mask) = &value.op
            && mask.bits() == 0
            && vars.get(*id).is_some_and(|v| v.width == value.width)
            && let Some(value) = n.to_usize()
        {
            known.insert(*id, value);
            continue;
        }
        if known.is_empty() {
            continue;
        }
        if let Stmt::Store(_, lsb, _, _) = stmt
            && let Some(pos) = offset(lsb, &known)
        {
            *lsb = literal(pos);
        }
        stmt.visit(&mut |_| {}, &mut |id| {
            known.remove(&id);
        });
    }
}

fn select(src: Expr, lsb: usize, width: usize) -> Expr {
    Expr {
        width,
        signed: false,
        op: Op::Select(Box::new(src), lsb),
    }
}

impl Adapter<'_> {
    pub(super) fn selection(
        &self,
        target: &Target<'_>,
        index: &VarIndex,
        select: &VarSelect,
        mut effects: Option<&mut Effects<'_>>,
    ) -> Option<Selection> {
        if index.indices.is_empty() && select.is_empty() {
            return Some(Selection {
                width: self.variables[target.slot].width,
                offsets: vec![literal(0)],
            });
        }
        if is_static_access(index, select) {
            let range = eval_var_select(target.module, target.id, index, select).ok()?;
            return Some(Selection {
                width: range.msb - range.lsb + 1,
                offsets: vec![literal(range.lsb)],
            });
        }

        let folded = fold_array_range(index, select).ok()?;
        let (index, select) = folded.as_ref().map_or((index, select), |(i, s)| (i, s));
        let g = select_geometry(target.module, target.id, index, select).ok()?;
        let mut row = g.total_width;
        let mut base = None;
        let mut coordinates = index.indices.iter().chain(&select.0);
        // Evaluate each subscript once, before duplicating its value in
        // bounds checks. A later call cannot clobber a previous coordinate.
        let mut coordinate = |base: Option<&mut Expr>| {
            let from = effects.as_ref().map_or(0, |e| e.before.len());
            let value = self.value(coordinates.next()?, None, effects.as_deref_mut())?;
            if let (Some(effects), Some(base)) = (effects.as_deref_mut(), base) {
                self.sample_if_written(effects, from, base)?;
            }
            Some(value)
        };
        for &stride in g.strides.iter().take(g.dimension_count) {
            let coord = coordinate(base.as_mut())?;
            let term = checked_offset(position(coord, 1), stride, row / stride, g.total_width);
            base = Some(plus(base.as_ref(), term));
            row = stride;
        }
        let offsets = match g.part {
            None => vec![base?],
            Some(PartSelectGeometry::Colon { lsb, .. }) => {
                let stride = g.strides[g.dimension_count];
                vec![plus(base.as_ref(), literal(lsb.checked_mul(stride)?))]
            }
            Some(part) => {
                let stride = g.strides[g.dimension_count];
                let count = g.selected_width / stride;
                let scale = if matches!(part, PartSelectGeometry::Step { .. }) {
                    count
                } else {
                    1
                };
                let descending = matches!(part, PartSelectGeometry::MinusColon { .. });
                let anchor = position(coordinate(base.as_mut())?, scale);
                let width = anchor.width;
                if !descending && base.is_none() && !anchor.signed {
                    // A contiguous slice clips its high end. A signed
                    // start can also leave the first lanes below zero,
                    // while subsequent lanes still select valid elements.
                    vec![checked_offset(anchor, stride, row / stride, g.total_width)]
                } else {
                    (0..count)
                        .map(|n| {
                            let pos = if descending {
                                binary(BinaryOp::Sub, anchor.clone(), literal(count - 1 - n), width)
                            } else {
                                binary(BinaryOp::Add, anchor.clone(), literal(n), width)
                            };
                            let term = checked_offset(pos, stride, row / stride, g.total_width);
                            plus(base.as_ref(), term)
                        })
                        .collect()
                }
            }
        };
        Some(Selection {
            width: g.selected_width,
            offsets,
        })
    }

    pub(super) fn testbench_target(
        &self,
        dst: &AssignDestination,
    ) -> Option<celox_testbench::TestbenchTarget<usize, Expr>> {
        let target = self.local_target(dst.id)?;
        let access = self.selection(&target, &dst.index, &dst.select, None)?;
        let selection = if dst.index.indices.is_empty() && dst.select.is_empty() {
            None
        } else {
            let [offset] = access.offsets.try_into().ok()?;
            Some(celox_testbench::TestbenchSelection {
                offset,
                width: access.width,
            })
        };
        Some(celox_testbench::TestbenchTarget {
            signal: target.slot,
            selection,
            width: access.width,
        })
    }

    pub(super) fn selected_value(
        &self,
        id: VarId,
        index: &VarIndex,
        selection: &VarSelect,
        signed: bool,
        effects: Option<&mut Effects<'_>>,
    ) -> Option<Expr> {
        self.selected_at(self.local_target(id)?, index, selection, signed, effects)
    }

    pub(super) fn hierarchical_read(&self, reference: &ir::HierVarRef) -> Option<Expr> {
        self.selected_at(
            self.hierarchical_target(&reference.inst_path, &reference.var_path)?,
            &reference.index,
            &reference.select,
            reference.comptime.r#type.signed,
            None,
        )
    }

    fn selected_at(
        &self,
        target: Target<'_>,
        index: &VarIndex,
        selection: &VarSelect,
        signed: bool,
        effects: Option<&mut Effects<'_>>,
    ) -> Option<Expr> {
        let variable = target.slot;
        let src = self.read(variable);
        if index.indices.is_empty() && selection.is_empty() {
            return Some(src);
        }
        let Selection { width, offsets } = self.selection(&target, index, selection, effects)?;
        let span = width / offsets.len();
        let mut parts = Vec::with_capacity(offsets.len());
        for offset in offsets.into_iter().rev() {
            let part = if let Op::Const(lsb, _) = &offset.op {
                select(src.clone(), lsb.to_usize()?, span)
            } else {
                Expr {
                    width: span,
                    signed: false,
                    op: Op::Slice(Box::new(src.clone()), Box::new(offset)),
                }
            };
            parts.push(part);
        }
        let mut result = if parts.len() == 1 {
            parts.pop()?
        } else {
            Expr {
                width,
                signed,
                op: Op::Concat(parts),
            }
        };
        result.signed = signed;
        if self.four_state
            && !self.variables[variable].is_4state
            && !is_static_access(index, selection)
        {
            result = unary(UnaryOp::ToTwoState, result, signed);
        }
        Some(result)
    }

    pub(super) fn assignment_with(
        &self,
        assign: &AssignStatement,
        effects: Option<&mut Effects<'_>>,
    ) -> Option<Stmt> {
        let mut effects = effects;
        let target = match (&assign.hier_dst, assign.dst.as_slice()) {
            (Some(dst), _) => Some((
                self.hierarchical_target(&dst.inst_path, &dst.var_path)?,
                &dst.index,
                &dst.select,
                &dst.comptime.r#type,
            )),
            (None, [dst]) if !dst.index.indices.is_empty() || !dst.select.is_empty() => Some((
                self.local_target(dst.id)?,
                &dst.index,
                &dst.select,
                &dst.comptime.r#type,
            )),
            _ => None,
        };
        if let Some((target, index, select, ty)) = target {
            let mut effects = effects;
            let access = self.selection(&target, index, select, effects.as_deref_mut())?;
            let width = access.width;
            let context = ValueContext {
                width,
                signed: expression_signed(&assign.expr),
            };
            let from = effects.as_ref().map_or(0, |e| e.before.len());
            let rhs = self.coerce(&assign.expr, ty, context, effects.as_deref_mut())?;
            if let Some(effects) = effects {
                for offset in &access.offsets {
                    effects.preserve(from, offset)?;
                }
            }
            return self.writes(vec![(target.slot, access)], width, rhs);
        }
        if assign.dst.len() > 1
            && let Some(effects) = effects.as_mut()
            && self.needs_individual_stores(&assign.dst)
        {
            return self.drive_ordered(&assign.dst, effects.active, |width, active| {
                let mut rhs = Effects {
                    active,
                    before: Vec::new(),
                };
                let context = ValueContext {
                    width,
                    signed: expression_signed(&assign.expr),
                };
                let value = self.value(&assign.expr, Some(context), Some(&mut rhs))?;
                Some((rhs.before, value))
            });
        }
        self.drive(&assign.dst, false, |width| {
            let context = ValueContext {
                width,
                signed: expression_signed(&assign.expr),
            };
            if let [target] = assign.dst.as_slice() {
                self.coerce(&assign.expr, &target.comptime.r#type, context, effects)
            } else {
                self.value(&assign.expr, Some(context), effects)
            }
        })
    }

    pub(super) fn needs_individual_stores(&self, dst: &[AssignDestination]) -> bool {
        // Locals commit immediately, even when the same concatenation
        // also updates a module output. Sample the RHS before either write.
        let local = self.local(dst[0].id);
        dst.iter().any(|d| {
            self.local(d.id) != local
                || self
                    .local_target(d.id)
                    .and_then(|t| self.selection(&t, &d.index, &d.select, None))
                    .is_none()
        })
    }

    // A call in a concatenated destination can read an earlier write.
    // Capture the RHS once, then evaluate the selects from low to high.
    pub(super) fn drive_ordered(
        &self,
        dst: &[AssignDestination],
        active: &mut Calls,
        rhs: impl FnOnce(usize, &mut Calls) -> Option<(Vec<Stmt>, Expr)>,
    ) -> Option<Stmt> {
        let mut parts = Vec::with_capacity(dst.len());
        let mut width = 0usize;
        for d in dst.iter().rev() {
            let target = self.local_target(d.id)?;
            let mut effects = Effects {
                active,
                before: Vec::new(),
            };
            let access = self.selection(&target, &d.index, &d.select, Some(&mut effects))?;
            let start = width;
            width = width.checked_add(access.width)?;
            parts.push((effects.before, d, target.slot, access, start));
        }
        let (mut body, value) = rhs(width, active)?;
        let slot = latch::temporary(self, active.locals.as_mut()?, width, self.four_state);
        body.push(Stmt::Blocking(Box::new(Stmt::Assign(slot, value))));
        let saved = Expr {
            width,
            signed: false,
            op: Op::Read(slot),
        };
        for (before, d, target, access, start) in parts {
            let w = access.width;
            body.extend(before);
            let stmt = self.writes(vec![(target, access)], w, select(saved.clone(), start, w))?;
            body.push(self.store(std::slice::from_ref(d), stmt)?);
        }
        Some(Stmt::Call(body))
    }

    pub(super) fn drive(
        &self,
        destinations: &[AssignDestination],
        element_order: bool,
        rhs: impl FnOnce(usize) -> Option<Expr>,
    ) -> Option<Stmt> {
        if let [dst] = destinations
            && dst.index.indices.is_empty()
            && dst.select.is_empty()
        {
            let variable = *self.ids.get(&dst.id)?;
            return Some(Stmt::Assign(variable, rhs(self.variables[variable].width)?));
        }
        let mut targets = Vec::with_capacity(destinations.len());
        let mut width = 0usize;
        for dst in destinations {
            let target = self.local_target(dst.id)?;
            let access = self.selection(&target, &dst.index, &dst.select, None)?;
            width = width.checked_add(access.width)?;
            targets.push((target.slot, access));
        }
        // The analyzer expands an unpacked output slice in ascending
        // element order. Packed concatenations put the MSB first.
        if element_order {
            targets.reverse();
        }
        self.writes(targets, width, rhs(width)?)
    }

    pub(super) fn writes(
        &self,
        targets: Vec<(usize, Selection)>,
        width: usize,
        rhs: Expr,
    ) -> Option<Stmt> {
        let mut writes = Vec::new();
        let mut end = width;
        for (variable, access) in targets {
            end -= access.width;
            let span = access.width / access.offsets.len();
            for (i, offset) in access.offsets.into_iter().enumerate() {
                let value = if span == width {
                    rhs.clone()
                } else {
                    select(rhs.clone(), end + i * span, span)
                };
                if span == self.variables[variable].width
                    && matches!(&offset.op, Op::Const(lsb, _) if lsb.bits() == 0)
                {
                    writes.push(Stmt::Assign(variable, value));
                } else {
                    writes.push(Stmt::Store(variable, offset, span, value));
                }
            }
        }
        if writes.len() == 1 {
            writes.pop()
        } else {
            Some(Stmt::Parallel(writes))
        }
    }
}
