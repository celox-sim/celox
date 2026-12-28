//! A whole-signal dependency cycle can be acyclic at the bit level.
//! Follow constant selects through copies, concatenations and bitwise
//! operations that preserve lane independence. Keep the original drivers so
//! the complete values remain observable.

use super::*;

impl Plan {
    /// Generated procedures can each drive part of several signals and read
    /// back their own assignments. Keep the blocking order inside each block.
    /// A pair of procedures sharing several outputs belongs to just one group.
    pub(super) fn join_partial_blocks(
        &mut self,
        shared: &[(usize, usize, usize)],
    ) -> Result<(), usize> {
        let mut adjacent = HashMap::<usize, Vec<usize>>::default();
        for &(a, b, _) in shared {
            adjacent.entry(a).or_default().push(b);
            adjacent.entry(b).or_default().push(a);
        }
        let mut groups = Vec::new();
        for &(start, _, signal) in shared {
            if !adjacent.contains_key(&start) {
                continue;
            }
            let mut pending = vec![start];
            let mut group = Vec::new();
            let mut used = HashMap::<usize, BigUint>::default();
            let mut external = Vec::new();
            while let Some(i) = pending.pop() {
                let Some(neighbors) = adjacent.remove(&i) else {
                    continue;
                };
                pending.extend(neighbors);
                group.push(i);
                let stmt = &self.comb[i];
                // The driver check already proved every store is covered on
                // all paths. Only pure blocks may move past another driver.
                if !instance::pure_comb_block(stmt) {
                    return Err(signal);
                }
                let mut writes = HashMap::default();
                stmt.coverage(&self.variables, &mut writes, &mut external);
                for (v, bits) in writes {
                    let mask = used.entry(v).or_default();
                    if (&*mask & &bits).bits() != 0 {
                        return Err(v);
                    }
                    *mask |= bits;
                }
            }
            // A read before its definition may depend on another lane.
            if external.iter().any(|i| used.contains_key(i)) {
                return Err(signal);
            }
            group.sort_unstable();
            groups.push(group);
        }
        // Touch the plan only after validating every group.
        let mut removed = crate::HashSet::default();
        for group in groups {
            let mut body = Vec::new();
            for &i in &group {
                let Stmt::Block(parts) = &mut self.comb[i] else {
                    unreachable!()
                };
                body.append(parts);
            }
            self.comb[group[0]] = Stmt::Block(body);
            removed.extend(group.into_iter().skip(1));
        }
        let mut index = 0..self.comb.len();
        self.comb
            .retain(|_| !removed.contains(&index.next().unwrap()));
        Ok(())
    }

    pub(super) fn resolve_wiring(
        &mut self,
        driver: &[Option<usize>],
        degree: &[usize],
        ordered_parts: &mut HashMap<usize, usize>,
    ) -> bool {
        let mut rewrites = Vec::new();
        for (i, stmt) in self.comb.iter().enumerate() {
            if degree[i] == 0 {
                continue;
            }
            let mut resolve = |part, rhs: &Expr| {
                let mut value = rhs.clone();
                let mut projection = Projection {
                    plan: self,
                    driver,
                    degree,
                    width: rhs.width,
                    budget: 64,
                };
                if projection.rewrite(&mut value) {
                    rewrites.push((i, part, value));
                }
            };
            match stmt {
                Stmt::Assign(_, rhs) => resolve(None, rhs),
                Stmt::Parallel(parts) => {
                    for (j, part) in parts.iter().enumerate() {
                        if let Stmt::Store(_, _, _, rhs) = part {
                            resolve(Some(j), rhs);
                        }
                    }
                }
                _ => {}
            }
        }
        let mut changed = !rewrites.is_empty();
        for (i, part, value) in rewrites {
            let stmt = match (&mut self.comb[i], part) {
                (Stmt::Parallel(parts), Some(j)) => &mut parts[j],
                (stmt, _) => stmt,
            };
            match stmt {
                Stmt::Assign(_, rhs) | Stmt::Store(_, _, _, rhs) => *rhs = value,
                _ => unreachable!(),
            }
        }
        // A masked prefix dependency may read several previous lanes.
        // Execute stores in order only if every read of the destination
        // has already been defined by the preceding stores.
        for (i, stmt) in self.comb.iter_mut().enumerate() {
            if degree[i] != 0
                && let Stmt::Parallel(parts) = stmt
                && parts.iter().all(|s| matches!(s, Stmt::Store(..)))
            {
                // A downstream driver can still be waiting on a cycle.
                // Ordering its stores only helps if it reads its own output.
                // Keep independent stores parallel so any undriven lanes
                // remain legal when we rebuild the dependency graph.
                let mut feedback = false;
                for part in parts.iter() {
                    part.visit(&mut |v| feedback |= driver[v] == Some(i), &mut |_| {});
                }
                if !feedback {
                    continue;
                }
                // Generated prefix chains can propagate from either end.
                // The stores cover disjoint constant ranges. Only serialize
                // them if each read sees a fully defined range.
                let Some(&Stmt::Store(dest, ..)) = parts.first() else {
                    continue;
                };
                // Only these constant stores contribute to the current
                // evaluation. Other lanes, for example a register feeding
                // the head of a chain, are already available on entry.
                let mut block = Stmt::Block(std::mem::take(parts));
                let available = if self.allow_undriven_parts {
                    written_mask(&block, &self.variables, dest).map(|written| {
                        let all = (BigUint::from(1u8) << self.variables[dest].width) - 1u8;
                        all ^ written
                    })
                } else {
                    None
                };
                let ready = |block: &Stmt| {
                    let Some(available) = &available else {
                        return !block.retains(&self.variables);
                    };
                    let mut assigned = HashMap::default();
                    assigned.insert(dest, available.clone());
                    let mut reads = Vec::new();
                    block.coverage(&self.variables, &mut assigned, &mut reads);
                    !reads.contains(&dest)
                };
                if !ready(&block) {
                    let Stmt::Block(body) = &mut block else {
                        unreachable!()
                    };
                    let mut descending = body.clone();
                    descending.sort_by_cached_key(|s| {
                        std::cmp::Reverse(match s {
                            Stmt::Store(_, expr, width, _) => expr.store_range(*width),
                            _ => unreachable!(),
                        })
                    });
                    let candidate = Stmt::Block(descending);
                    if !ready(&candidate) {
                        *parts = std::mem::take(body);
                        continue;
                    }
                    block = candidate;
                }
                *stmt = block;
                ordered_parts.insert(i, dest);
                changed = true;
            }
        }
        if !self.processes.is_empty() || self.comb.iter().any(|s| matches!(s, Stmt::OnChange(..))) {
            return changed;
        }
        let mut extra = Vec::new();
        for (i, stmt) in self.comb.iter_mut().enumerate() {
            if degree[i] != 0
                && let Stmt::Block(body) = stmt
                && let Some(groups) = independent_groups(body)
            {
                let mut blocks = vec![Vec::new(); groups.len()];
                for (stmt, group) in std::mem::take(body).into_iter().zip(groups) {
                    blocks[group].push(stmt);
                }
                let mut blocks = blocks.into_iter().filter(|block| !block.is_empty());
                *body = blocks.next().unwrap();
                extra.extend(blocks.map(Stmt::Block));
            }
        }
        let split = !extra.is_empty();
        self.comb.extend(extra);
        changed || split
    }
}

/// Project only unresolved drivers. Bound the number of expanded branches
/// so a shared expression graph cannot become an exponential expression tree.
struct Projection<'a> {
    plan: &'a Plan,
    driver: &'a [Option<usize>],
    degree: &'a [usize],
    width: usize,
    budget: usize,
}

impl Projection<'_> {
    // A child can consume just one lane of a port in an expression.
    // Project that read without duplicating or reordering its neighbours.
    fn rewrite(&mut self, expr: &mut Expr) -> bool {
        match &mut expr.op {
            Op::Select(src, offset) if matches!(src.op, Op::Read(_)) => {
                let Op::Read(signal) = src.op else {
                    unreachable!()
                };
                if !self.driver[signal].is_some_and(|index| self.degree[index] != 0) {
                    return false;
                }
                self.width = expr.width;
                let Some(mut value) = self.field(signal, *offset) else {
                    return false;
                };
                value.signed = expr.signed;
                *expr = value;
                true
            }
            Op::Unary(_, operand) => self.rewrite(operand),
            Op::StringMethod(_, parts) | Op::Concat(parts) => {
                let mut changed = false;
                for part in parts {
                    changed |= self.rewrite(part);
                }
                changed
            }
            Op::Mux(c, a, b) | Op::ElementMux(_, c, a, b) => {
                self.rewrite(c) | self.rewrite(a) | self.rewrite(b)
            }
            Op::Binary(BinaryOp::And, a, b) => {
                narrow_masked_read(a, b)
                    || narrow_masked_read(b, a)
                    || (self.rewrite(a) | self.rewrite(b))
            }
            Op::Binary(_, a, b) => self.rewrite(a) | self.rewrite(b),
            _ => false,
        }
    }

    fn field(&mut self, mut signal: usize, mut offset: usize) -> Option<Expr> {
        let mut visited = crate::HashSet::default();
        while visited.insert(signal) {
            let end = offset.checked_add(self.width)?;
            let variable = &self.plan.variables[signal];
            if end > variable.width {
                return None;
            }
            let stmt = &self.plan.comb[self.driver[signal]?];
            let mut selected = None;
            last_store(stmt, signal, variable.width, offset..end, &mut selected)?;
            let (low, field) = selected?;
            offset -= low;
            // Keep chains of simple port aliases iterative.
            if let Op::Read(source) = field.op
                && matches!(stmt, Stmt::Assign(..))
            {
                if variable.is_4state != self.plan.variables[source].is_4state {
                    return None;
                }
                signal = source;
                continue;
            }
            return self.project(field, offset, variable.is_4state);
        }
        None
    }

    fn project(&mut self, mut field: &Expr, mut offset: usize, four_state: bool) -> Option<Expr> {
        self.budget = self.budget.checked_sub(1)?;
        while let Op::Concat(parts) = &field.op {
            field = parts.iter().rev().find(|part| {
                if offset < part.width {
                    true
                } else {
                    offset -= part.width;
                    false
                }
            })?;
        }
        if offset.checked_add(self.width)? > field.width {
            return None;
        }
        let operand = |this: &mut Self, arg: &Expr| {
            if arg.width != field.width {
                return None;
            }
            this.project(arg, offset, four_state).map(Box::new)
        };
        let op = match &field.op {
            Op::Read(source) if four_state == self.plan.variables[*source].is_4state => {
                if self.driver[*source].is_some_and(|i| self.degree[i] != 0)
                    && self.width < field.width
                {
                    return self.field(*source, offset);
                }
                return Some(self.slice(field, offset));
            }
            Op::Const(_, mask) if mask.bits() == 0 => return Some(self.slice(field, offset)),
            Op::String(_) | Op::StringMethod(_, _) if offset == 0 && field.width == self.width => {
                return Some(field.clone());
            }
            Op::Select(src, start) => {
                return self.project(src, start.checked_add(offset)?, four_state);
            }
            // A simple control can be read again without repeating effects.
            Op::Mux(c, a, b) if matches!(c.op, Op::Read(i) if four_state || !self.plan.variables[i].is_4state) => {
                Op::Mux(c.clone(), operand(self, a)?, operand(self, b)?)
            }
            Op::Binary(op @ (BinaryOp::And | BinaryOp::Or | BinaryOp::Xor), a, b) => {
                Op::Binary(*op, operand(self, a)?, operand(self, b)?)
            }
            _ => return None,
        };
        Some(Expr {
            width: self.width,
            signed: false,
            op,
        })
    }

    fn slice(&self, field: &Expr, offset: usize) -> Expr {
        if field.width == self.width {
            field.clone()
        } else {
            Expr {
                width: self.width,
                signed: false,
                op: Op::Select(Box::new(field.clone()), offset),
            }
        }
    }
}

/// Only follow unconditional stores to a single signal. A blocking block
/// may overwrite part of an earlier concatenation. The final store must
/// supply every bit of the requested range, with no implicit resize.
fn last_store<'a>(
    stmt: &'a Stmt,
    signal: usize,
    width: usize,
    range: std::ops::Range<usize>,
    selected: &mut Option<(usize, &'a Expr)>,
) -> Option<()> {
    let (start, span, rhs) = match stmt {
        Stmt::Assign(dest, rhs) if *dest == signal => (0, width, rhs),
        Stmt::Store(dest, pos, span, rhs) if *dest == signal => (constant(pos)?, *span, rhs),
        Stmt::Parallel(parts) | Stmt::Block(parts) => {
            for part in parts {
                last_store(part, signal, width, range.clone(), selected)?;
            }
            return Some(());
        }
        _ => return None,
    };
    let end = start.checked_add(span)?;
    if end > width || rhs.width != span {
        return None;
    }
    if start < range.end && range.start < end {
        *selected = (start <= range.start && end >= range.end).then_some((start, rhs));
    }
    Some(())
}

// Only evaluate fully known, non-overflowing words. The mask itself
// stays in the expression, including any holes below its highest bit.
fn mask_word(expr: &Expr) -> Option<usize> {
    let value = match &expr.op {
        Op::Unary(UnaryOp::Ident, a) if !a.signed => mask_word(a)?,
        Op::Binary(BinaryOp::Sub, a, b) => mask_word(a)?.checked_sub(mask_word(b)?)?,
        Op::Binary(BinaryOp::Shr, a, b) => {
            mask_word(a)?.checked_shr(mask_word(b)?.try_into().ok()?)?
        }
        _ => constant(expr)?,
    };
    ((usize::BITS - value.leading_zeros()) as usize <= expr.width).then_some(value)
}

fn narrow_masked_read(value: &mut Expr, mask: &Expr) -> bool {
    let Some(bits) = mask_word(mask) else {
        return false;
    };
    let width = (usize::BITS - bits.leading_zeros()) as usize;
    let Op::Unary(UnaryOp::Ident, src) = &mut value.op else {
        return false;
    };
    if src.signed || !matches!(src.op, Op::Read(_)) || width >= src.width {
        return false;
    }
    if width == 0 {
        value.op = Op::Const(BigUint::default(), BigUint::default());
    } else {
        **src = Expr {
            width,
            signed: false,
            op: Op::Select(src.clone(), 0),
        };
    }
    true
}

fn constant(expr: &Expr) -> Option<usize> {
    if let Op::Const(value, mask) = &expr.op
        && mask.bits() == 0
    {
        usize::try_from(value).ok()
    } else {
        None
    }
}

/// Collect all bits a procedure can write. A branch need not write every
/// bit on every path here. The usual coverage check proves that separately.
fn written_parts(
    stmt: &Stmt,
    vars: &[VariableInfo],
    dest: &mut Option<usize>,
    bits: &mut BigUint,
) -> Option<()> {
    match stmt {
        Stmt::Store(i, pos, width, _) => {
            let start = constant(pos)?;
            if start.checked_add(*width)? > vars[*i].width
                || dest.replace(*i).is_some_and(|j| j != *i)
            {
                return None;
            }
            *bits |= ((BigUint::from(1u8) << *width) - 1u8) << start;
        }
        Stmt::Block(body) | Stmt::Parallel(body) => {
            for s in body {
                written_parts(s, vars, dest, bits)?;
            }
        }
        Stmt::If(_, yes, no) => {
            for s in yes.iter().chain(no) {
                written_parts(s, vars, dest, bits)?;
            }
        }
        _ => return None,
    }
    Some(())
}

pub(super) fn written_mask(stmt: &Stmt, vars: &[VariableInfo], signal: usize) -> Option<BigUint> {
    let mut mask = BigUint::default();
    let mut dest = None;
    written_parts(stmt, vars, &mut dest, &mut mask)?;
    (dest == Some(signal)).then_some(mask)
}

pub(super) fn static_parts(stmt: &Stmt, vars: &[VariableInfo]) -> Option<(usize, BigUint)> {
    let mut bits = BigUint::default();
    let mut dest = None;
    written_parts(stmt, vars, &mut dest, &mut bits)?;
    let dest = dest?;
    if !matches!(stmt, Stmt::Store(..)) {
        // Leave complete procedures intact. Combining partial ones into
        // a parallel group is safe only if no store can affect a later read.
        if bits.trailing_ones() >= vars[dest].width as u64 {
            return None;
        }
        let mut feedback = false;
        stmt.visit(&mut |v| feedback |= v == dest, &mut |_| {});
        if feedback {
            return None;
        }
    }
    Some((dest, bits))
}

/// Independent reductions can share a source block. Scheduling them as a
/// single node creates a false cycle if the result of one feeds another
/// through an external wire. Keep each destination's updates in order.
fn independent_groups(body: &[Stmt]) -> Option<Vec<usize>> {
    fn target(stmt: &Stmt, dest: &mut Option<usize>) -> Option<()> {
        match stmt {
            Stmt::Assign(i, _) => {
                if dest.replace(*i).is_some_and(|v| v != *i) {
                    return None;
                }
            }
            Stmt::If(_, yes, no) => {
                for s in yes.iter().chain(no) {
                    target(s, dest)?;
                }
            }
            _ => return None,
        }
        Some(())
    }
    let mut outputs = HashMap::default();
    let mut groups = Vec::with_capacity(body.len());
    for stmt in body {
        let mut dest = None;
        target(stmt, &mut dest)?;
        let next = outputs.len();
        groups.push(*outputs.entry(dest?).or_insert(next));
    }
    if outputs.len() < 2 {
        return None;
    }
    let mut independent = true;
    for stmt in body {
        stmt.visit(
            &mut |i| independent &= !outputs.contains_key(&i),
            &mut |_| {},
        );
    }
    independent.then_some(groups)
}

#[cfg(test)]
mod tests;
