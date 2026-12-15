//! A whole-signal dependency cycle can be acyclic at the bit level.
//! Follow constant selects through copies and concatenations until the
//! entire selection comes from one field. Keep the original drivers so
//! the complete values remain observable.

use super::*;

impl Plan {
    pub(super) fn resolve_wiring(&mut self, driver: &[Option<usize>], degree: &[usize]) -> bool {
        let mut rewrites = Vec::new();
        for (i, stmt) in self.comb.iter().enumerate() {
            if degree[i] == 0 {
                continue;
            }
            let mut resolve = |part, rhs: &Expr| {
                if let Op::Select(src, offset) = &rhs.op
                    && let Op::Read(signal) = src.op
                    && let Some(mut value) = self.field(driver, signal, *offset, rhs.width)
                {
                    value.signed = rhs.signed;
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
        let changed = !rewrites.is_empty();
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

    fn field(
        &self,
        driver: &[Option<usize>],
        mut signal: usize,
        mut offset: usize,
        width: usize,
    ) -> Option<Expr> {
        let mut visited = crate::HashSet::default();
        while visited.insert(signal) {
            let end = offset.checked_add(width)?;
            let variable = &self.variables[signal];
            if end > variable.width {
                return None;
            }
            let stmt = &self.comb[driver[signal]?];
            let mut selected = None;
            last_store(stmt, signal, variable.width, offset..end, &mut selected)?;
            let (low, mut field) = selected?;
            offset -= low;
            if let Op::Read(source) = field.op
                && matches!(stmt, Stmt::Assign(..))
            {
                if variable.is_4state != self.variables[source].is_4state {
                    return None;
                }
                signal = source;
                continue;
            }
            // A store to a slice can itself concatenate several fields.
            // The low bit belongs to the rightmost operand.
            while let Op::Concat(parts) = &field.op {
                field = parts.iter().rev().find(|part| {
                    if offset < part.width {
                        true
                    } else {
                        offset -= part.width;
                        false
                    }
                })?;
                if offset.checked_add(width)? > field.width {
                    return None;
                }
            }
            match &field.op {
                Op::Read(source)
                    if *source != signal
                        && variable.is_4state == self.variables[*source].is_4state => {}
                Op::Const(_, mask) if mask.bits() == 0 => {}
                _ => return None,
            }
            return Some(if field.width == width {
                field.clone()
            } else {
                Expr {
                    width,
                    signed: false,
                    op: Op::Select(Box::new(field.clone()), offset),
                }
            });
        }
        None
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
        Stmt::Block(body) => {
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
