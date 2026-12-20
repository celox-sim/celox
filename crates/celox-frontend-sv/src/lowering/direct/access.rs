//! A single packed dimension uses declared indices. The analyzer has
//! already converted all other dimensions to flat bit coordinates.
use super::*;
use sv::ir::{ConstExpr, LValue};

fn number(value: i128, width: usize) -> Expr {
    Expr {
        width,
        signed: true,
        op: Op::Const(parameter_value_bits(value, width), BigUint::default()),
    }
}

// Specialize the width, stride and direction arithmetic of a dynamic
// select after sizing. Track a single pure input so that a direction mux
// may discard an arm only when the implicit sensitivity is unchanged.
enum Position {
    Fixed(u64),
    Signal(usize),
}

fn fold_position(expr: &mut Expr) -> Option<Position> {
    use Position::{Fixed, Signal};
    use num_traits::{ToPrimitive, Zero};

    if !(1..=64).contains(&expr.width) {
        return None;
    }
    let result = match &mut expr.op {
        Op::Const(data, mask) if mask.is_zero() => {
            return Some(Fixed(data.to_u64()? & (u64::MAX >> (64 - expr.width))));
        }
        Op::Read(id) => return Some(Signal(*id)),
        Op::Binary(
            op @ (BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::DivU
            | BinaryOp::DivS
            | BinaryOp::GeS
            | BinaryOp::GeU
            | BinaryOp::LeS
            | BinaryOp::LeU
            | BinaryOp::LogicAnd),
            a,
            b,
        ) => {
            // Visit both sides even when only one is constant.
            match (fold_position(a), fold_position(b)) {
                // A quotient such as BYTES / 4 often sizes both bounds
                // of an array. Leave division by zero to the evaluator:
                // a four-state address then contains unknown bits.
                (Some(Fixed(_)), Some(Fixed(0)))
                    if matches!(op, BinaryOp::DivU | BinaryOp::DivS) =>
                {
                    return None;
                }
                (Some(Fixed(lhs)), Some(Fixed(rhs))) => celox_sir::interp::alu_binary_u64(
                    op, lhs, rhs, a.width, b.width, expr.width, a.signed,
                ),
                (Some(Signal(i)), Some(Fixed(_))) | (Some(Fixed(_)), Some(Signal(i))) => {
                    return Some(Signal(i));
                }
                (Some(Signal(i)), Some(Signal(j))) if i == j => return Some(Signal(i)),
                _ => return None,
            }
        }
        Op::Mux(test, yes, no) if yes.width == expr.width && no.width == expr.width => {
            match (fold_position(test), fold_position(yes), fold_position(no)) {
                (Some(Fixed(c)), Some(Fixed(a)), Some(Fixed(b))) => {
                    if c != 0 {
                        a
                    } else {
                        b
                    }
                }
                (Some(Fixed(c)), Some(Signal(i)), Some(Signal(j)))
                    if i == j && yes.signed == expr.signed && no.signed == expr.signed =>
                {
                    let chosen = if c != 0 { yes } else { no };
                    expr.op = std::mem::replace(&mut chosen.op, Op::Read(i));
                    return Some(Signal(i));
                }
                _ => return None,
            }
        }
        Op::Unary(UnaryOp::Ident, child) => {
            match fold_position(child)? {
                Fixed(value) if child.width == expr.width => value,
                Fixed(_) => return None,
                // Resizing a signal changes its bits but keeps its sensitivity.
                signal => return Some(signal),
            }
        }
        _ => return None,
    };
    expr.op = Op::Const(result.into(), BigUint::default());
    Some(Fixed(result))
}

// Recognize the two range tests generated for an unpacked dimension.
// Read one zero-extended input throughout. In particular, two separately
// captured calls with the same spelling need not return the same index.
fn full_address_range(test: &Expr, width: usize) -> Option<(usize, usize)> {
    let Op::Binary(BinaryOp::LogicAnd, lower, upper) = &test.op else {
        return None;
    };
    let Op::Binary(BinaryOp::GeU, l, lo) = &lower.op else {
        return None;
    };
    let Op::Binary(BinaryOp::LeU, r, hi) = &upper.op else {
        return None;
    };
    if test.width != 1 || lower.width != 1 || upper.width != 1 {
        return None;
    }
    let (id, bits) = extended_input(l, width)?;
    let first = known_offset(lo, width)?;
    let last = known_offset(hi, width)?;
    (first == 0 && extended_input(r, width)? == (id, bits) && last >= (1u64 << bits) - 1)
        .then_some((id, bits))
}

fn known_offset(expr: &Expr, width: usize) -> Option<u64> {
    use num_traits::{ToPrimitive, Zero};
    match &expr.op {
        Op::Const(n, m) if m.is_zero() && expr.width == width && n.bits() <= width as u64 => {
            n.to_u64()
        }
        _ => None,
    }
}

fn extended_input(expr: &Expr, width: usize) -> Option<(usize, usize)> {
    if let Op::Unary(UnaryOp::Ident, child) = &expr.op
        && !expr.signed
        && expr.width == width
        && (1..width).contains(&child.width)
        && let Op::Read(id) = child.op
    {
        Some((id, child.width))
    } else {
        None
    }
}

// For a descending array the flat element number is left - index. If the
// declared range covers every value of the address, the bounds check
// always passes on known inputs. With any X/Z address bit the subtraction
// gives all X. Merging that result with the invalid offset still gives
// all X, which suppresses writes and preserves the invalid read.
fn simplify_array_address(expr: &mut Expr) {
    let width = expr.width;
    if !(2..=64).contains(&width) {
        return;
    }
    if let Op::Mux(test, yes, no) = &mut expr.op
        && let Some((id, bits)) = full_address_range(test, width)
        && known_offset(no, width).is_some()
        && yes.width == width
        && yes.signed == expr.signed
    {
        // A parameterized element width may only have become one here.
        let position = match &mut yes.op {
            Op::Binary(BinaryOp::Mul, diff, stride)
                if diff.width == width
                    && diff.signed == expr.signed
                    && known_offset(stride, width) == Some(1) =>
            {
                &mut diff.op
            }
            op => op,
        };
        if let Op::Binary(BinaryOp::Sub, base, index) = position
            && known_offset(base, width).is_some()
            && extended_input(index, width) == Some((id, bits))
        {
            expr.op = std::mem::replace(position, Op::Read(id));
        }
    }
}

// A concatenation can drive both the carry and the low bits of a sum.
// Expose its independent destinations so the planner can group each part
// with the other stores to the same signal. Keep a single evaluation when
// any output is read, writes overlap or an expression has effects.
pub(super) fn independent_parts(parts: &[Stmt]) -> bool {
    let mut outputs = HashSet::default();
    let mut partial = false;
    let mut repeated = false;
    for part in parts {
        let (dest, rhs) = match part {
            Stmt::Assign(dest, rhs) => (*dest, rhs),
            Stmt::Store(dest, pos, _, rhs) if matches!(&pos.op, Op::Const(_, mask) if mask.bits() == 0) =>
            {
                partial = true;
                (*dest, rhs)
            }
            _ => return false,
        };
        repeated |= !outputs.insert(dest);
        if !stateful::pure(rhs) {
            return false;
        }
    }
    if !partial || parts.len() < 2 || (repeated && !disjoint_parts(parts)) {
        return false;
    }
    let mut feedback = false;
    for part in parts {
        part.visit(&mut |i| feedback |= outputs.contains(&i), &mut |_| {});
    }
    !feedback
}

// An element read by a generated procedure can have its own driver,
// for example ready[i] = ready[i+1] || !valid[i+1]. Do not turn that
// into a latch on the entire array. A dynamic select still needs the
// whole source (IEEE 1800-2023 9.2.2.2.1).
pub(super) fn independent_procedure(stmt: &Stmt) -> bool {
    use celox_frontend_core::direct::Input;
    let parts = match stmt {
        Stmt::Block(body) => body.as_slice(),
        _ => std::slice::from_ref(stmt),
    };
    let [Stmt::Store(dest, pos, width, rhs)] = parts else {
        return parts.len() > 1
            && parts.iter().any(|s| matches!(s, Stmt::Store(..)))
            && independent_parts(parts);
    };
    let Op::Const(offset, mask) = &pos.op else {
        return false;
    };
    let Ok(start) = usize::try_from(offset) else {
        return false;
    };
    let Some(end) = start.checked_add(*width) else {
        return false;
    };
    if mask.bits() != 0 || !stateful::pure(rhs) {
        return false;
    }
    let mut retained = false;
    rhs.input_ranges(&mut |input, range| {
        if matches!(input, Input::Signal(v) if v == *dest) {
            retained |= range.is_none_or(|(i, w)| i < end && start < i.saturating_add(w));
        }
    });
    !retained
}

// A port concatenation may interleave fields of several packed structures.
// Check the static ranges only when a destination occurs more than once.
fn disjoint_parts(parts: &[Stmt]) -> bool {
    let mut ranges = Vec::with_capacity(parts.len());
    for part in parts {
        match part {
            Stmt::Assign(dest, _) => ranges.push((*dest, 0, usize::MAX)),
            Stmt::Store(dest, pos, width, _) => {
                let Op::Const(offset, _) = &pos.op else {
                    return false;
                };
                let Ok(start) = usize::try_from(offset) else {
                    return false;
                };
                let Some(end) = start.checked_add(*width) else {
                    return false;
                };
                ranges.push((*dest, start, end));
            }
            _ => return false,
        }
    }
    ranges.sort_unstable();
    ranges
        .array_windows()
        .all(|[(a, _, end), (b, start, _)]| a != b || end <= start)
}

fn select(value: Expr, lsb: usize, width: usize) -> Expr {
    // A ROM row can be small even when its packed literal spans hundreds
    // of kilobits. Keep only the selected bits in the execution plan.
    let op = if let Op::Const(mut bits, mut mask) = value.op {
        bits >>= lsb;
        mask >>= lsb;
        if bits.bits().max(mask.bits()) > width as u64 {
            let keep = (BigUint::from(1u8) << width) - 1u8;
            bits &= &keep;
            mask &= keep;
        }
        Op::Const(bits, mask)
    } else {
        Op::Select(Box::new(value), lsb)
    };
    Expr {
        width,
        signed: false,
        op,
    }
}

impl Context<'_> {
    // Reading a two-state element coerces missing bits to zero. Bind
    // writable arguments to the place underneath that conversion so
    // the callee can capture the index once for both read and write.
    pub(super) fn place_operand(&mut self, actual: &SourceExpr) -> Option<Expr> {
        let place = self.operand(actual)?;
        if let Op::Unary(UnaryOp::ToTwoState, inner) = place.op {
            Some(*inner)
        } else {
            Some(place)
        }
    }

    /// A dynamic packed position within a constant unpacked element has
    /// flattened coordinates. Recover its element before clipping the range.
    fn element_window(&self, var: &SvVariable, lsb: &ConstExpr) -> Option<BitAccess> {
        // Structure member indices are already relative to the flat
        // allocation and carry the member's own window.
        if var.is_unpacked_struct {
            return None;
        }
        runtime_select_window(
            lsb,
            unpacked_element_width(var)?,
            var.width,
            self.constants,
            self.parameters,
        )
    }

    fn select_width(&self, msb: &ConstExpr, lsb: &ConstExpr) -> Option<usize> {
        if let (Some(high), Some(low)) = (self.constant(msb), self.constant(lsb)) {
            return usize::try_from(high.abs_diff(low)).ok()?.checked_add(1);
        }
        runtime_select_width(msb, lsb, self.names, self.constants, self.parameters)
    }

    /// Both a select position and the operands of a memory load evaluate
    /// their calls once, in order, before accessing the selected storage.
    pub(super) fn address_operand<T>(
        &mut self,
        bind: impl FnOnce(&mut Self) -> Option<T>,
    ) -> Option<T> {
        let outer = std::mem::replace(&mut self.calls.in_index, true);
        let result = bind(self);
        self.calls.in_index = outer;
        result
    }

    /// Bind repeated copies of one call using its analyzer site. Names
    /// exist only while sizing the index and never allocate design state.
    fn index_expression(&mut self, bound: &ConstExpr) -> Option<Expr> {
        let mut bound = bound.clone();
        let mut sites = HashMap::default();
        self.index_sites(&mut bound, &mut sites)?;
        let source = expr_from_const_expr_with_calls(&bound, true)?;
        let mut value = self.expr(&source, None)?;
        if !sites.is_empty() {
            for (_, name) in sites {
                let id = self.names.remove(&name)?;
                self.variables.remove(&id);
                self.calls.index_values.remove(&id);
            }
            value = Expr {
                width: value.width,
                signed: value.signed,
                op: Op::Index(None, Box::new(value)),
            };
        }
        Some(value)
    }

    fn index_sites(
        &mut self,
        node: &mut ConstExpr,
        sites: &mut HashMap<usize, String>,
    ) -> Option<()> {
        use ConstExpr::*;
        match node {
            Function {
                site: Some(site), ..
            } => {
                let site = *site;
                if let Some(name) = sites.get(&site) {
                    *node = Ident(name.clone());
                    return Some(());
                }
                if let Function { args, .. } = node {
                    for arg in args {
                        self.index_sites(arg, sites)?;
                    }
                }
                let call = expr_from_const_expr_with_calls(node, true)?;
                let mut value = self.expr(&call, None)?;
                let mut id = SourceVarId(self.variables.len().try_into().ok()?);
                while self.variables.contains_key(&id) {
                    id.0 = id.0.checked_add(1)?;
                }
                let name = format!("%index_call@{}", id.0);
                let var =
                    SvVariable::temporary(name.clone(), value.width, value.signed, self.four_state);
                self.variables.insert(id, var);
                self.names.insert(name.clone(), id);
                value = Expr {
                    width: value.width,
                    signed: value.signed,
                    op: Op::Index(Some(sites.len()), Box::new(value)),
                };
                self.calls.index_values.insert(id, value);
                sites.insert(site, name.clone());
                *node = Ident(name);
            }
            Function { args, .. } => {
                for arg in args {
                    self.index_sites(arg, sites)?;
                }
            }
            Resize { expr, .. } | Unary { expr, .. } => self.index_sites(expr, sites)?,
            Binary { left, right, .. }
            | Select {
                expr: left,
                bit: right,
            } => {
                self.index_sites(left, sites)?;
                self.index_sites(right, sites)?;
            }
            SelectRange { expr, msb, lsb, .. }
            | Mux {
                condition: expr,
                then_expr: msb,
                else_expr: lsb,
            } => {
                self.index_sites(expr, sites)?;
                self.index_sites(msb, sites)?;
                self.index_sites(lsb, sites)?;
            }
            Literal(_) | Ident(_) => {}
        }
        Some(())
    }

    /// Compute a signed distance from bit zero. Keep the index at its own
    /// width until after evaluation, then leave room for the subtraction.
    fn offset(&mut self, id: Option<SourceVarId>, lsb: &ConstExpr) -> Option<Expr> {
        let mut saved;
        let lsb = if self.sampling.enabled {
            saved = lsb.clone();
            self.sampled_index(&mut saved, &mut Vec::new())?;
            &saved
        } else {
            lsb
        };
        let var = id.and_then(|id| self.variables.get(&id));
        if let Some(index) = self.constant(lsb) {
            let bit = match var {
                Some(var) => packed_index_position(var, index)?,
                None => index,
            };
            return Some(number(bit, 128));
        }
        let (left, right) = var
            .filter(|v| v.array_dims.is_empty())
            .and_then(|v| match v.packed_ranges.as_slice() {
                [range] => Some(*range),
                _ => None,
            })
            .unwrap_or((0, 0));
        // A bit position is evaluated once even though the analyzed
        // high and low bounds are identical. Keep calls in the expression
        // so short-circuit operators can skip them.
        let mut index =
            if let Some(expr) = expr_from_select_position(lsb, self.constants, self.parameters) {
                self.expr(&expr, None)?
            } else {
                self.address_operand(|ctx| ctx.index_expression(lsb))?
            };
        fold_position(&mut index);
        simplify_array_address(&mut index);

        // An indexed part-select can produce a negative low coordinate
        // even when its base was unsigned (e.g. v[base -: 8]). For a
        // parameter the analyzer chooses the direction of the subtraction
        // with a mux over the declared bounds (packed_index_offset).
        let subtraction = |expr: &ConstExpr| {
            matches!(
                expr,
                ConstExpr::Binary {
                    op: sv::ir::BinaryOp::Sub,
                    ..
                }
            )
        };
        let wrapped = index.width >= 32
            && match lsb {
                ConstExpr::Mux {
                    then_expr,
                    else_expr,
                    ..
                } => subtraction(then_expr) && subtraction(else_expr),
                _ => subtraction(lsb),
            };
        let signed = index.signed || wrapped;
        if left >= right && right == 0 {
            return Some(Expr { signed, ..index });
        }
        let width = index.width.max(128).checked_add(2)?;
        let index = resize(index, width, signed);
        let boundary = number(right, width);
        let (a, b) = if left >= right {
            (index, boundary)
        } else {
            (boundary, index)
        };
        Some(Expr {
            width,
            signed: true,
            op: Op::Binary(BinaryOp::Sub, Box::new(a), Box::new(b)),
        })
    }

    pub(super) fn read_select(
        &mut self,
        expr: &SourceExpr,
        msb: &ConstExpr,
        lsb: &ConstExpr,
        signed: bool,
    ) -> Option<Expr> {
        let id = match expr {
            SourceExpr::Ident(name) => self.names.get(name).copied(),
            _ => None,
        };
        let input = self.operand(expr)?;
        let var = id.and_then(|id| self.variables.get(&id));
        let width = self.select_width(msb, lsb)?;
        if let Some(low) = self.constant(lsb) {
            let low = match var {
                Some(var) => packed_index_position(var, low)?,
                None => low,
            };
            if let Ok(low) = usize::try_from(low)
                && let Some(end) = low.checked_add(width)
                && end <= input.width
                // Folding a loop index can place a packed select inside
                // the allocation but outside the selected array element.
                // Keep the guarded slice for any missing bits.
                && (self.indices.is_empty()
                    || var.and_then(|v| self.element_window(v, lsb))
                        .is_none_or(|w| low >= w.lsb && end <= w.msb + 1))
            {
                return Some(Expr {
                    signed,
                    ..select(input, low, width)
                });
            }
        }
        let mut offset = self.offset(id, lsb)?;
        let var = id.and_then(|id| self.variables.get(&id));
        let input = if let Some(window) = var.and_then(|v| self.element_window(v, lsb)) {
            let bits = window.msb - window.lsb + 1;
            let n = offset.width.max(128).checked_add(2)?;
            let signed = offset.signed || offset.width >= 32;
            offset = Expr {
                width: n,
                signed: true,
                op: Op::Binary(
                    BinaryOp::Sub,
                    Box::new(resize(offset, n, signed)),
                    Box::new(number(window.lsb as i128, n)),
                ),
            };
            select(input, window.lsb, bits)
        } else {
            input
        };
        let slice = Expr {
            width,
            signed,
            op: Op::Slice(Box::new(input), Box::new(offset)),
        };
        // A bit select must still convert missing lanes to zero when
        // a case comparison keeps X bits in a two-state simulation.
        if var.is_some_and(|var| !var.is_4state) {
            Some(Expr {
                width,
                signed,
                op: Op::Unary(UnaryOp::ToTwoState, Box::new(slice)),
            })
        } else {
            Some(slice)
        }
    }

    pub(in crate::lowering) fn target_width(&self, lhs: &LValue) -> Option<usize> {
        match lhs {
            LValue::Ident(name) => Some(self.variables.get(self.names.get(name)?)?.width),
            LValue::Select { msb, lsb, .. } => self.select_width(msb, lsb),
        }
    }

    // A dynamic out-of-range NBA still suspends, whereas a static
    // out-of-range store can disappear. Specialize only complete writes.
    pub(in crate::lowering) fn fixed_nba_target(&self, lhs: &LValue) -> Option<()> {
        (self.fixed_select_width(lhs)? <= 64).then_some(())
    }

    pub(super) fn fixed_select_width(&self, lhs: &LValue) -> Option<usize> {
        let LValue::Select {
            msb,
            lsb,
            window,
            array_slice_width,
            ..
        } = lhs
        else {
            return None;
        };
        if window.as_ref().is_some_and(|w| w.at.is_some()) {
            return None;
        }
        let var = self.variables.get(self.names.get(lhs.name())?)?;
        let limits = window
            .as_ref()
            .map(|w| (i128::from(w.lsb), i128::from(w.msb)));
        let (bits, _) =
            constant_select_write(var, self.constant(msb)?, self.constant(lsb)?, limits)?;
        let bits = bits?;
        // As in write(), recover an implicit element window from the
        // original position. A clipped or missing write needs its dynamic
        // site, even when the adjacent element has storage for those bits.
        if window.is_none()
            && array_slice_width.is_none()
            && let Some(element) = self.element_window(var, lsb)
            && (bits.lsb < element.lsb || bits.msb > element.msb)
        {
            return None;
        }
        let size = bits.msb - bits.lsb + 1;
        (size == self.target_width(lhs)?).then_some(size)
    }

    pub(in crate::lowering) fn write(
        &mut self,
        lhs: &LValue,
        value: Expr,
        driver: Driver,
    ) -> Option<Stmt> {
        self.write_selected(lhs, value, driver, |_| Some(()))
    }

    /// Capture a deferred destination before deriving its guards and
    /// force-mask slices. The force itself remains live until copy-out.
    pub(in crate::lowering) fn write_selected(
        &mut self,
        lhs: &LValue,
        value: Expr,
        driver: Driver,
        capture: impl FnMut(&mut Expr) -> Option<()>,
    ) -> Option<Stmt> {
        let (index, width) = self.target(lhs.name(), driver)?;
        let mask = self.force_mask(index, driver).map(|c| (c, width));
        self.write_at(index, lhs, value, mask, capture)
    }

    pub(in crate::lowering) fn write_at(
        &mut self,
        index: usize,
        lhs: &LValue,
        value: Expr,
        mask: Option<(Force, usize)>,
        mut capture: impl FnMut(&mut Expr) -> Option<()>,
    ) -> Option<Stmt> {
        let four_state = self.four_state;
        let masked = |value: Expr, pos: Option<&Expr>| match mask {
            Some((control, width)) => {
                forces::select(control, value, pos.map(|p| (width, p)), four_state)
            }
            None => value,
        };
        let store = |pos: Expr, value: Expr| {
            let value = masked(value, Some(&pos));
            Stmt::Store(index, pos, value.width, value)
        };
        let width = self.target_width(lhs)?;
        let signed = value.signed;
        let mut value = resize(value, width, signed);
        let LValue::Select {
            msb,
            lsb,
            window,
            array_slice_reversed,
            array_slice_width,
            ..
        } = lhs
        else {
            return Some(Stmt::Assign(index, masked(value, None)));
        };
        if *array_slice_reversed {
            let stride = usize::try_from(self.constant(array_slice_width.as_ref()?)?).ok()?;
            if stride == 0 || !width.is_multiple_of(stride) {
                return None;
            }
            let parts = (0..width)
                .step_by(stride)
                .map(|bit| select(value.clone(), bit, stride))
                .collect();
            value = Expr {
                width,
                signed: false,
                op: Op::Concat(parts),
            };
        }
        let var = self.variables.get(&SourceVarId(index as u32))?;
        if let (Some(msb), Some(lsb)) = (self.constant(msb), self.constant(lsb))
            && window.as_ref().is_none_or(|w| w.at.is_none())
        {
            let limits = window
                .as_ref()
                .map(|w| (i128::from(w.lsb), i128::from(w.msb)));
            let (bits, skip) = constant_select_write(var, msb, lsb, limits)?;
            let Some(bits) = bits else {
                return Some(Stmt::Block(Vec::new()));
            };
            let size = bits.msb - bits.lsb + 1;
            if size != width {
                value = select(value, skip, size);
            }
            return Some(store(number(bits.lsb as i128, 128), value));
        }
        let mut offset = self.offset(Some(SourceVarId(index as u32)), lsb)?;
        let var = self.variables.get(&SourceVarId(index as u32))?;
        let inferred;
        let window = if window.is_none()
            && array_slice_width.is_none()
            && let Some(bits) = self.element_window(var, lsb)
        {
            offset.signed |= offset.width >= 32;
            inferred = sv::ir::SelectWindow::bits(
                u32::try_from(bits.lsb).ok()?,
                u32::try_from(bits.msb).ok()?,
            );
            Some(&inferred)
        } else {
            window.as_ref()
        };
        capture(&mut offset)?;
        if let Some(window) = window {
            // A select within a member must not write its neighbours.
            // Test each selected bit against that member's moving window.
            let base = match window.at.as_deref() {
                Some(at) => {
                    let mut base = self.offset(None, at)?;
                    capture(&mut base)?;
                    base
                }
                None => number(0, 128),
            };
            let n = base.width.max(offset.width).max(128).checked_add(2)?;
            let offset = resize(offset.clone(), n, offset.signed);
            let base = resize(base.clone(), n, base.signed);
            let binary = |op, a, b| Expr {
                width: n,
                signed: true,
                op: Op::Binary(op, Box::new(a), Box::new(b)),
            };
            let mut writes = Vec::with_capacity(width);
            for bit in 0..width {
                let pos = binary(BinaryOp::Add, offset.clone(), number(bit as i128, n));
                let first = binary(
                    BinaryOp::Add,
                    base.clone(),
                    number(i128::from(window.lsb), n),
                );
                let relative = binary(BinaryOp::Sub, pos.clone(), first);
                let valid = predicate(
                    Op::Binary(
                        BinaryOp::LeU,
                        Box::new(relative),
                        Box::new(number(i128::from(window.msb.checked_sub(window.lsb)?), n)),
                    ),
                    1,
                );
                // A one-bit member has only one possible destination.
                // Retain the dynamic guard for invalid indices but expose
                // the static lane to driver and coverage analysis.
                let pos = if window.at.is_none() && window.msb == window.lsb {
                    number(i128::from(window.lsb), 128)
                } else if window.at.is_none() {
                    let start = usize::try_from(window.lsb).ok()?;
                    let len = usize::try_from(window.msb)
                        .ok()?
                        .checked_sub(start)?
                        .checked_add(1)?;
                    Expr {
                        width: pos.width,
                        signed: pos.signed,
                        op: Op::Window(Box::new(pos), start, len),
                    }
                } else {
                    pos
                };
                let write = store(pos, select(value.clone(), bit, 1));
                writes.push(Stmt::If(valid, vec![write], vec![]));
            }
            return Some(Stmt::Parallel(writes));
        }
        // Preserve the analyzer's stride proof so independent byte enables
        // in different clocked processes can share a memory.
        if let Some((_, stride, _, access)) = dynamic_array_element_lvalue(
            lhs,
            self.variables,
            self.names,
            self.constants,
            self.parameters,
        ) && access.msb - access.lsb + 1 == width
            // A power-of-two stride preserves the lane even on wraparound.
            // For other strides the flattened position must also fit the
            // analyzer's out-of-bounds sentinel plus this lane.
            && (stride.is_power_of_two()
                || (!offset.signed && var.width.checked_add(access.lsb).is_some_and(|last| {
                    offset.width >= (usize::BITS - last.leading_zeros()) as usize
                })))
        {
            offset = Expr {
                width: offset.width,
                signed: offset.signed,
                op: Op::ElementOffset(Box::new(offset), stride, access.lsb),
            };
        }
        Some(store(offset, value))
    }

    /// Output actuals may select a constant slice or concatenate several
    /// places. The child produces a single value in the formal's type.
    pub(in crate::lowering) fn port_output(
        &mut self,
        expr: &SourceExpr,
        value: Expr,
        precision: Option<celox_design::FloatPrecision>,
    ) -> Option<Stmt> {
        let parts = map_output_lvalues(expr, |part, two_state| {
            let [lhs]: [LValue; 1] = procedural::lvalue_from_expr(part)?.try_into().ok()?;
            if let LValue::Select { msb, lsb, .. } = &lhs {
                self.constant(msb)?;
                self.constant(lsb)?;
            }
            let width = self.target_width(&lhs)?;
            Some((lhs, width, two_state))
        })?;
        let width = parts.iter().try_fold(0usize, |n, p| n.checked_add(p.1))?;
        let value = match (precision, self.precision(expr)) {
            (from, Some(to)) => real::convert(value, from, to),
            (Some(from), None) => real::integer(value, from, width, true, true),
            (None, None) => value,
        };
        // Extend with the formal's signedness before splitting the output
        // and clearing X/Z in the two-state destinations.
        let signed = value.signed;
        let value = resize(value, width, signed);
        let mut write = |lhs: &LValue, part: Expr, two_state| {
            let part = if two_state {
                Expr {
                    width: part.width,
                    signed: part.signed,
                    op: Op::Unary(UnaryOp::ToTwoState, Box::new(part)),
                }
            } else {
                part
            };
            self.write(lhs, part, Driver::Continuous)
        };
        if let [(lhs, _, two_state)] = parts.as_slice() {
            return write(lhs, value, *two_state);
        }
        let mut high = width;
        let mut writes = Vec::with_capacity(parts.len());
        for (lhs, bits, two_state) in parts {
            high = high.checked_sub(bits)?;
            writes.push(write(&lhs, select(value.clone(), high, bits), two_state)?);
        }
        Some(Stmt::Parallel(writes))
    }

    pub(in crate::lowering) fn concat_width(&self, parts: &[LValue]) -> Option<usize> {
        parts
            .iter()
            .try_fold(0usize, |sum, lhs| sum.checked_add(self.target_width(lhs)?))
    }

    pub(super) fn write_concat(
        &mut self,
        parts: &[LValue],
        rhs: &SourceExpr,
        driver: Driver,
    ) -> Option<Stmt> {
        self.captured_concat(parts, rhs, driver, Some)
    }

    pub(in crate::lowering) fn captured_concat(
        &mut self,
        parts: &[LValue],
        rhs: &SourceExpr,
        driver: Driver,
        capture: impl FnOnce(Expr) -> Option<Expr>,
    ) -> Option<Stmt> {
        let width = self.concat_width(parts)?;
        let value = capture(self.expr(rhs, Some(width))?)?;
        self.split_concat(parts, value, |ctx, lhs, part| ctx.write(lhs, part, driver))
    }

    pub(in crate::lowering) fn split_concat(
        &mut self,
        parts: &[LValue],
        value: Expr,
        mut write: impl FnMut(&mut Self, &LValue, Expr) -> Option<Stmt>,
    ) -> Option<Stmt> {
        let mut high = value.width;
        let mut writes = Vec::with_capacity(parts.len());
        for lhs in parts {
            let width = self.target_width(lhs)?;
            high = high.checked_sub(width)?;
            writes.push(write(self, lhs, select(value.clone(), high, width))?);
        }
        Some(Stmt::Parallel(writes))
    }
}

impl Context<'_> {
    /// A flattened subscript repeats the same call in both bounds and
    /// in range checks. Capture it once before suspending at a host call.
    pub(in crate::lowering) fn capture_index(
        &mut self,
        plan: &mut Plan,
        process: &mut celox_frontend_core::direct::Process,
        lhs: &mut LValue,
    ) -> Option<()> {
        let LValue::Select { msb, lsb, .. } = lhs else {
            return Some(());
        };
        if !msb.calls_subroutine() && !lsb.calls_subroutine() {
            return Some(());
        }
        let mut captured = None;
        let mut capture = |call: &ConstExpr| {
            if let Some((original, name)) = &captured {
                return (call == original).then(|| ConstExpr::Ident(String::clone(name)));
            }
            let ConstExpr::Function {
                callee: sv::ir::Callee::Subroutine(name),
                site: Some(_),
                ..
            } = call
            else {
                return None;
            };
            let result = self.function_decl(name)?.return_var.as_ref()?;
            let mut variable = self.variables.get(self.names.get(result)?)?.clone();
            if !variable.array_dims.is_empty()
                || variable.float.is_some()
                || variable.value_kind.is_handle()
            {
                return None;
            }
            let value = self.expr(&expr_from_const_expr_with_calls(call, true)?, None)?;
            let (slot, _) = super::super::direct_process::control::slot(plan, &value, "index")?;
            process.frame.as_mut()?.private.push(slot);
            process
                .actions
                .push(celox_frontend_core::direct::Action::Assign(slot, value));
            let info = &plan.variables[slot];
            let name = info.path.first()?.clone();
            variable.path = info.path.clone();
            if self.names.insert(name.clone(), info.id).is_some() {
                return None;
            }
            self.variables.insert(info.id, variable);
            captured = Some((call.clone(), name.clone()));
            Some(ConstExpr::Ident(name))
        };
        capture_bound(lsb, &mut capture)?;
        capture_bound(msb, &mut capture)
    }
}

pub(in crate::lowering) fn capture_bound(
    e: &mut ConstExpr,
    capture: &mut impl FnMut(&ConstExpr) -> Option<ConstExpr>,
) -> Option<()> {
    use ConstExpr::*;
    match e {
        Literal(_) | Ident(_) => {}
        Function {
            callee:
                sv::ir::Callee::Subroutine(_)
                | sv::ir::Callee::System(sv::ir::SystemFunction::TestPlusargs),
            ..
        } => *e = capture(e)?,
        Function { args, .. } => {
            for arg in args {
                capture_bound(arg, capture)?;
            }
        }
        Select { expr, bit } => {
            capture_bound(expr, capture)?;
            capture_bound(bit, capture)?;
        }
        SelectRange { expr, msb, lsb, .. } => {
            capture_bound(expr, capture)?;
            capture_bound(lsb, capture)?;
            capture_bound(msb, capture)?;
        }
        Resize { expr, .. } | Unary { expr, .. } => capture_bound(expr, capture)?,
        Binary { left, op, right } => {
            // A short-circuited call may only be a copy of one already
            // captured on the left.
            if matches!(op, sv::ir::BinaryOp::LogicAnd | sv::ir::BinaryOp::LogicOr)
                && right.calls_subroutine()
                && !left.calls_subroutine()
            {
                return None;
            }
            capture_bound(left, capture)?;
            capture_bound(right, capture)?;
        }
        Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            if !condition.calls_subroutine()
                && then_expr.calls_subroutine() != else_expr.calls_subroutine()
            {
                return None;
            }
            capture_bound(condition, capture)?;
            capture_bound(then_expr, capture)?;
            capture_bound(else_expr, capture)?;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_literal_windows_keep_both_planes_without_retaining_the_source() {
        let bit = |i: usize| BigUint::from(1u8) << i;
        let start = 170_001;
        let width = 2688;
        let input = Expr {
            signed: true,
            width: 344_064,
            op: Op::Const(
                bit(2) | bit(start) | bit(start + 65) | bit(start + width - 1) | bit(start + width),
                bit(start - 1) | bit(start) | bit(start + 67) | bit(start + width + 1),
            ),
        };
        let window = select(input, start, width);
        assert!(!window.signed);
        assert_eq!(window.width, width);
        let Op::Const(value, mask) = window.op else {
            panic!("expected a folded literal")
        };
        assert_eq!(value, bit(0) | bit(65) | bit(width - 1));
        assert_eq!(mask, bit(0) | bit(67));

        let input = Expr {
            signed: true,
            width: 64,
            op: Op::Read(6),
        };
        assert!(matches!(select(input, 15, 4).op, Op::Select(_, 15)));
    }

    #[test]
    fn procedural_lanes_require_provably_disjoint_reads() {
        let bus = Expr {
            op: Op::Read(1),
            ..number(0, 12)
        };
        let window = |i| select(bus.clone(), i, 4);
        let separate = |pos, rhs| independent_procedure(&Stmt::Store(1, pos, 4, rhs));
        let mid = || number(4, 32);
        assert!(separate(mid(), window(0)));
        assert!(separate(mid(), window(8)));
        assert!(!separate(mid(), window(1)));
        assert!(!separate(mid(), window(7)));
        assert!(!separate(mid(), bus.clone()));
        assert!(!separate(bus.clone(), window(0)));
        assert!(!separate(
            mid(),
            Expr {
                op: Op::Slice(Box::new(bus.clone()), Box::new(bus.clone())),
                ..number(0, 4)
            }
        ));
        assert!(!separate(
            mid(),
            Expr {
                op: Op::Error("observed"),
                ..number(0, 4)
            }
        ));
    }

    #[test]
    fn repeated_concat_targets_require_disjoint_independent_ranges() {
        let store = |dst, offset| Stmt::Store(dst, number(offset, 32), 3, number(5, 3));
        let read = |i| Expr {
            op: Op::Read(i),
            ..number(0, 3)
        };
        let safe = |last| independent_parts(&[store(1, 4), store(2, 4), store(1, 10), last]);
        assert!(safe(store(1, 7)));
        assert!(!safe(store(1, 6)));
        assert!(!safe(store(1, 8)));
        assert!(!safe(Stmt::Assign(1, number(0, 16))));
        assert!(!safe(Stmt::Store(
            1,
            Expr {
                op: Op::Const(7u8.into(), 1u8.into()),
                ..number(0, 8)
            },
            3,
            number(1, 3)
        )));
        assert!(!safe(Stmt::Store(1, read(3), 3, number(0, 3))));
        assert!(!safe(Stmt::Store(1, number(0, 8), 3, read(2))));
    }

    #[test]
    fn select_position_folds_only_known_nonzero_divisors() {
        let quotient = |op, a, b| Expr {
            width: 8,
            signed: op == BinaryOp::DivS,
            op: Op::Binary(op, Box::new(a), Box::new(b)),
        };
        for (op, expected) in [(BinaryOp::DivS, 254), (BinaryOp::DivU, 62)] {
            let mut index = quotient(op, number(-8, 8), number(4, 8));
            assert!(matches!(fold_position(&mut index), Some(Position::Fixed(v)) if v == expected));
            for divisor in [
                number(0, 8),
                Expr {
                    op: Op::Const(4u8.into(), 1u8.into()),
                    ..number(0, 8)
                },
            ] {
                let mut index = quotient(op, number(16, 8), divisor);
                assert!(fold_position(&mut index).is_none());
                assert!(matches!(index.op, Op::Binary(..)));
            }
        }
    }

    #[test]
    fn select_position_folding_preserves_sensitivity_and_unknowns() {
        let read = |id| Expr {
            width: 8,
            signed: true,
            op: Op::Read(id),
        };
        let sub = |a, b| Expr {
            width: 8,
            signed: true,
            op: Op::Binary(BinaryOp::Sub, Box::new(a), Box::new(b)),
        };
        let mux = |c, a, b| Expr {
            width: 8,
            signed: true,
            op: Op::Mux(Box::new(c), Box::new(a), Box::new(b)),
        };

        let mut wrapped = sub(number(0, 8), number(1, 8));
        assert!(matches!(
            fold_position(&mut wrapped),
            Some(Position::Fixed(255))
        ));
        let mut direction = mux(
            number(1, 1),
            sub(read(0), number(2, 8)),
            sub(number(2, 8), read(0)),
        );
        fold_position(&mut direction);
        assert!(matches!(direction.op, Op::Binary(BinaryOp::Sub, ..)));

        let mut different = mux(number(1, 1), read(0), read(1));
        fold_position(&mut different);
        assert!(matches!(different.op, Op::Mux(..)));

        let unknown = Expr {
            op: Op::Const(0u8.into(), 1u8.into()),
            ..number(0, 1)
        };
        let mut x = mux(unknown, number(1, 8), number(2, 8));
        fold_position(&mut x);
        assert!(matches!(x.op, Op::Mux(..)));
    }
}
