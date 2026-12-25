//! Bind a pure assignment from the direct plan to a native scalar entry.
//! Driver order, wakeups and dirty-word propagation stay with the scheduler.
use super::*;
use crate::backend::native::scalar_driver::block::Step;
use crate::backend::native::{
    backend::HotspotCode,
    scalar_driver::{Counter, Operation as Emit, Output},
};
struct Expression<'a> {
    // SignalSlot describes the declared type. A two-state image has
    // no mask plane, even for logic and its observation counters.
    four_state: bool,
    signals: &'a [SignalSlot],
    ops: Vec<Emit>,
}
impl Expression<'_> {
    // A part select may reach into a wider signal or an array, but it
    // must stay within a single lane. The emitter checks the actual load.
    fn read(&mut self, source: usize, width: usize, bit: usize) -> Option<()> {
        let (lane, offset, plane) = locate_lane(*self.signals.get(source)?, bit, width)?;
        let base = lane.offset.checked_add(offset / 8)?;
        let mask = if self.four_state && lane.is_4state {
            plane
        } else {
            0
        };
        if offset % 8 + width > 64 {
            return None;
        }
        self.ops.push(Emit::Read(
            base.try_into().ok()?,
            mask.try_into().ok()?,
            (offset % 8) as u8,
        ));
        self.ops.push(Emit::Truncate(width as u8));
        Some(())
    }
    // Keep the synchronous compiler bounded. Every expression leaves
    // both words truncated to its declared width, including intermediates.
    fn expression(&mut self, expr: &Expr, depth: usize) -> Option<()> {
        self.operand(expr, depth, self.four_state)
    }

    fn operand(&mut self, expr: &Expr, depth: usize, keep_unknown: bool) -> Option<()> {
        let w = expr.width;
        if !(1..=64).contains(&w) || depth > 32 || self.ops.len() >= 256 {
            return None;
        }
        match &expr.op {
            Op::Read(i) if self.signals.get(*i)?.width == w => self.read(*i, w, 0)?,
            Op::ElementOffset(x, ..) if x.width == w && !x.signed => {
                self.operand(x, depth + 1, keep_unknown)?
            }
            Op::Const(v, m) => {
                // Explicit X/Z operands need the general expression
                // rules even when storage is two-state.
                if !keep_unknown && !m.is_zero() {
                    return None;
                }
                let mask = u64::MAX >> (64 - w);
                self.ops
                    .push(Emit::Constant(v.to_u64()? & mask, m.to_u64()? & mask));
            }
            Op::Slice(a, index) if w == 1 && !index.signed && a.width <= 64 => {
                self.operand(a, depth + 1, keep_unknown)?;
                self.ops.push(Emit::Save);
                self.operand(index, depth + 1, keep_unknown)?;
                if keep_unknown {
                    self.ops.push(Emit::BitSelect(a.width as u8));
                } else {
                    // A miss produces zero before the surrounding
                    // expression runs. The base is already truncated.
                    self.ops.push(Emit::LogicalShift { right: true });
                    self.ops.push(Emit::Truncate(1));
                }
            }
            Op::Select(a, bit) if bit.checked_add(w)? <= a.width => {
                if let Op::Read(i) = a.op {
                    if a.width != self.signals.get(i)?.width {
                        return None;
                    }
                    self.read(i, w, *bit)?;
                } else {
                    self.operand(a, depth + 1, keep_unknown)?;
                    if *bit != 0 {
                        self.ops.push(Emit::Shift(*bit as u8));
                    }
                    self.ops.push(Emit::Truncate(w as u8));
                }
            }
            Op::Unary(op, a) => {
                self.operand(a, depth + 1, keep_unknown)?;
                match op {
                    // Case comparisons already produce a known result.
                    UnaryOp::ToTwoState
                        if w == a.width
                            && matches!(
                                a.op,
                                Op::Binary(BinaryOp::NeCase | BinaryOp::EqCase, ..)
                            ) => {}
                    // A one-bit conversion maps X and Z to zero. Case
                    // equality with known one gives exactly that value,
                    // including when it is used inside another expression.
                    UnaryOp::ToTwoState if w == 1 && a.width == 1 => {
                        self.ops.push(Emit::Save);
                        self.ops.push(Emit::Constant(1, 0));
                        self.ops.push(Emit::Compare {
                            not: false,
                            case: true,
                        });
                    }
                    UnaryOp::Xor if w == 1 => self.ops.push(Emit::Parity),
                    UnaryOp::And | UnaryOp::Or if w == 1 => {
                        // Reduce by comparing against all ones or all zeroes.
                        // Equality resolves a known mismatch even with unknown bits.
                        let and = matches!(op, UnaryOp::And);
                        self.ops.push(Emit::Save);
                        self.ops.push(Emit::Constant(
                            if and { u64::MAX >> (64 - a.width) } else { 0 },
                            0,
                        ));
                        self.ops.push(Emit::Compare {
                            not: !and,
                            case: false,
                        });
                    }
                    UnaryOp::LogicNot if w == 1 => {
                        if a.width > 1 {
                            self.ops.push(Emit::Save);
                            self.ops.push(Emit::Constant(0, 0));
                            self.ops.push(Emit::Compare {
                                not: false,
                                case: false,
                            });
                        } else {
                            self.ops.push(Emit::Not);
                        }
                    }
                    UnaryOp::BitNot if w == a.width => {
                        self.ops.push(Emit::Invert);
                        self.ops.push(Emit::Truncate(w as u8));
                    }
                    UnaryOp::Ident => {
                        if w < a.width {
                            self.ops.push(Emit::Truncate(w as u8));
                        } else if w > a.width && expr.signed {
                            self.ops.push(Emit::Sign(a.width as u8));
                            self.ops.push(Emit::Truncate(w as u8));
                        }
                    }
                    _ => return None,
                }
            }
            Op::Binary(op @ (BinaryOp::Shl | BinaryOp::Shr), a, b) if w == a.width => {
                self.operand(a, depth + 1, keep_unknown)?;
                self.ops.push(Emit::Save);
                self.operand(b, depth + 1, keep_unknown)?;
                self.ops.push(Emit::LogicalShift {
                    right: *op == BinaryOp::Shr,
                });
                self.ops.push(Emit::Truncate(w as u8));
            }
            Op::Binary(op, a, b) if a.width == b.width => {
                let action = match op {
                    BinaryOp::LogicAnd if a.width == 1 && w == 1 => Emit::And,
                    BinaryOp::LogicOr if a.width == 1 && w == 1 => Emit::Or,
                    BinaryOp::LtS
                    | BinaryOp::LeS
                    | BinaryOp::GtS
                    | BinaryOp::GeS
                    | BinaryOp::LtU
                    | BinaryOp::LeU
                    | BinaryOp::GtU
                    | BinaryOp::GeU
                        if w == 1 =>
                    {
                        let signed = matches!(
                            op,
                            BinaryOp::LtS | BinaryOp::LeS | BinaryOp::GtS | BinaryOp::GeS
                        );
                        let greater = matches!(
                            op,
                            BinaryOp::GtS | BinaryOp::GeS | BinaryOp::GtU | BinaryOp::GeU
                        );
                        let inclusive = matches!(
                            op,
                            BinaryOp::LeS | BinaryOp::GeS | BinaryOp::LeU | BinaryOp::GeU
                        );
                        Emit::Ordered {
                            signed_width: if signed { a.width as u8 } else { 0 },
                            greater,
                            inclusive,
                        }
                    }
                    BinaryOp::Add if w == a.width => Emit::Add,
                    BinaryOp::Sub if w == a.width => Emit::Sub,
                    BinaryOp::Mul if w == a.width => Emit::Mul,
                    BinaryOp::Xor if w == a.width => Emit::Xor,
                    BinaryOp::And if w == a.width => Emit::And,
                    BinaryOp::Or if w == a.width => Emit::Or,
                    BinaryOp::EqWildcard | BinaryOp::NeWildcard if w == 1 => Emit::Wildcard {
                        not: matches!(op, BinaryOp::NeWildcard),
                    },
                    BinaryOp::Eq | BinaryOp::Ne | BinaryOp::EqCase | BinaryOp::NeCase if w == 1 => {
                        Emit::Compare {
                            not: matches!(op, BinaryOp::Ne | BinaryOp::NeCase),
                            case: matches!(op, BinaryOp::EqCase | BinaryOp::NeCase),
                        }
                    }
                    _ => return None,
                };
                let keep_unknown =
                    keep_unknown || matches!(op, BinaryOp::EqCase | BinaryOp::NeCase);
                self.operand(a, depth + 1, keep_unknown)?;
                self.ops.push(Emit::Save);
                self.operand(b, depth + 1, keep_unknown)?;
                self.ops.push(action);
                if matches!(action, Emit::Add | Emit::Sub | Emit::Mul) {
                    self.ops.push(Emit::Truncate(w as u8));
                }
            }
            Op::Mux(c, a, b) if c.width == 1 && w == a.width && w == b.width => {
                self.operand(c, depth + 1, keep_unknown)?;
                self.ops.push(Emit::Save);
                self.operand(a, depth + 1, keep_unknown)?;
                self.ops.push(Emit::Save);
                self.operand(b, depth + 1, keep_unknown)?;
                self.ops.push(Emit::Select);
            }
            Op::Concat(parts) if !parts.is_empty() && parts.len() <= 64 => {
                let mut width = 0;
                for (i, p) in parts.iter().enumerate() {
                    if i > 0 {
                        self.ops.push(Emit::Save);
                    }
                    self.operand(p, depth + 1, keep_unknown)?;
                    width += p.width;
                    if i > 0 {
                        self.ops.push(Emit::Concat(p.width as u8));
                    }
                }
                if width != w {
                    return None;
                }
            }
            _ => return None,
        }
        Some(())
    }
}

// Gated or slice-specific listeners require their full observation
// context. Whole-signal counters can be maintained in the same entry.
fn destination(
    signals: &[SignalSlot],
    index: usize,
    observer: &Observer,
    four_state: bool,
) -> Option<Output> {
    let signal = *signals.get(index)?;
    if observer.needs_service(index) {
        return None;
    }
    let mut out = plain(signal)?;
    out.four_state &= four_state;
    if observer.observed(index) {
        let refs = observer.counters(index)?;
        for (slot, counter) in [
            (&mut out.changes, refs.changes),
            (&mut out.rises, refs.rises),
            (&mut out.falls, refs.falls),
        ] {
            if let Some(c) = counter {
                if c.width != 32 || c.array_layout.is_some() {
                    return None;
                }
                *slot = Some(Counter {
                    offset: c.offset,
                    four_state: four_state && c.is_4state,
                });
            }
        }
    }
    Some(out)
}

pub(super) fn compile(
    signals: &[SignalSlot],
    observer: &Observer,
    index: usize,
    stmt: &Stmt,
    memory: usize,
    four_state: bool,
) -> Option<HotspotCode> {
    let (ops, out) = bind(signals, observer, index, stmt, four_state)?;
    HotspotCode::scalar_driver(&ops, out, memory)
}

pub(in crate::backend::interp::direct) fn bind(
    signals: &[SignalSlot],
    observer: &Observer,
    index: usize,
    stmt: &Stmt,
    four_state: bool,
) -> Option<(Vec<Emit>, Output)> {
    let Stmt::Assign(i, e) = stmt else {
        return None;
    };
    if observer.sensitive(index) {
        return None;
    }
    let out = destination(signals, *i, observer, four_state)?;
    if e.width != usize::from(out.width) {
        return None;
    }
    let mut program = Expression {
        four_state,
        signals,
        ops: Vec::with_capacity(12),
    };
    program.expression(e, 0)?;
    let header = celox_state_layout::STATE_HEADER_SIZE;
    if out.offset < header
        || [out.changes, out.rises, out.falls]
            .into_iter()
            .flatten()
            .any(|c| c.offset < header)
    {
        return None;
    }
    Some((program.ops, out))
}

fn plain(signal: SignalSlot) -> Option<Output> {
    if signal.array_layout.is_some() || !(1..=64).contains(&signal.width) {
        return None;
    }
    Some(Output {
        offset: signal.offset,
        width: signal.width as u8,
        four_state: signal.is_4state,
        changes: None,
        rises: None,
        falls: None,
    })
}

// Form {old_high, rhs, old_low} before the single observed write. This
// preserves both planes of untouched bits even when rhs aliases the slice.
fn slice(
    signals: &[SignalSlot],
    observer: &Observer,
    i: usize,
    pos: &Expr,
    width: usize,
    rhs: Vec<Emit>,
    four_state: bool,
) -> Option<Step> {
    let out = destination(signals, i, observer, four_state)?;
    let Op::Const(value, mask) = &pos.op else {
        return None;
    };
    if !mask.is_zero() || pos.width == 0 || (pos.signed && value.bit(pos.width as u64 - 1)) {
        return None;
    }
    let lo = value.to_usize()?;
    let end = lo.checked_add(width)?;
    let hi = usize::from(out.width).checked_sub(end)?;
    let mut e = Expression {
        four_state,
        signals,
        ops: Vec::with_capacity(16),
    };
    if hi > 0 {
        e.read(i, hi, end)?;
        e.ops.push(Emit::Save);
    }
    e.ops.extend(rhs);
    if hi > 0 {
        e.ops.push(Emit::Concat(width as u8));
    }
    if lo > 0 {
        e.ops.push(Emit::Save);
        e.read(i, lo, 0)?;
        e.ops.push(Emit::Concat(lo as u8));
    }
    Some(Step::Write(e.ops, out))
}

mod edge;
pub(super) use edge::compile as edge;
mod process;
pub(super) use process::{Assertion, AssertionStep, assertion, compile as process};

// A forward-only body stages each site at most once per wake. Preserve
// site order, including mutually exclusive branches. The private delay
// slot is zero at this wait and carries the selected sites until return.
// The scheduler uses the static delay of each selected site to queue
// its private value, in exactly the same order as individual returns.
pub(super) fn staged(
    k: &Kernel,
    signals: &[SignalSlot],
    observer: &Observer,
    size: usize,
) -> Option<HotspotCode> {
    let process = &k.process;
    if !process.repeats
        || process.deadline.is_some()
        || process.waits.len() != 1
        || process.frame.is_some()
        || process.program.is_some()
        || process.assertion
        || process.kind != celox_design::ProcessKind::Regular
        || k.loop_count.is_some()
        || k.nonblocking.is_empty()
        || k.nonblocking.len() > 64
        || k.delay.width != 64
        || k.delay.is_4state
        || process.actions.len() > 4096
    {
        return None;
    }
    let flags = plain(k.delay)?;
    let actions = &process.actions;
    let wait = actions.iter().position(|a| matches!(a, Action::Wait(0)))?;
    if k.continuations.get(1) != Some(&(wait + 1)) {
        return None;
    }
    let body = &actions[wait + 1..];
    // Each NBA expands to a value store and a site bit. Resolve jumps
    // in the expanded body before appending the next wait's samples.
    let mut labels = Vec::with_capacity(body.len() + 1);
    let mut len = 0;
    for action in body {
        labels.push(len);
        len += if matches!(action, Action::Nonblocking(..)) {
            2
        } else {
            1
        };
    }
    labels.push(len);
    let mut steps = Vec::with_capacity(len + wait);
    let expression = |e: &Expr| {
        let mut code = Expression {
            four_state: true,
            ops: Vec::with_capacity(12),
            signals,
        };
        code.expression(e, 0)?;
        Some(code.ops)
    };
    let destination = |to: usize| labels.get(to.checked_sub(wait + 1)?).copied();
    let mut site = 0;
    for (i, action) in body.iter().enumerate() {
        let pc = wait + 1 + i;
        match action {
            // The ready group checks scheduler listeners. Separately
            // exclude counters, slices, gates and sensitivity services.
            Action::Assign(i, e) if !observer.observed(*i) && !observer.sensitive(*i) => {
                let to = plain(signals[*i])?;
                if e.width != usize::from(to.width) {
                    return None;
                }
                steps.push(Step::Write(expression(e)?, to));
            }
            Action::Nonblocking(_, Sample::Fixed(_), width, e, Sample::Fixed(_), None, None) => {
                let n = k.nonblocking.get(&pc)?;
                if n.pending.is_some()
                    || n.delay.is_some()
                    || n.position.is_some()
                    || n.string_index.is_some()
                    || n.value.width != *width
                    || e.width != *width
                    || n.site != site
                    || site >= 64
                {
                    return None;
                }
                steps.push(Step::Write(expression(e)?, plain(n.value)?));
                steps.push(Step::Write(
                    vec![
                        Emit::Read(flags.offset.try_into().ok()?, 0, 0),
                        Emit::Save,
                        Emit::Constant(1u64 << site, 0),
                        Emit::Or,
                    ],
                    flags,
                ));
                site += 1;
            }
            Action::Jump(to) if *to > pc => steps.push(Step::Jump(destination(*to)?)),
            Action::IfFalse(e, to) if *to > pc => {
                steps.push(Step::Unless(expression(e)?, destination(*to)?))
            }
            _ => return None,
        }
    }
    for action in &actions[..wait] {
        let Action::Sample(i, e) = action else {
            return None;
        };
        let to = plain(signals[*i])?;
        if e.width != usize::from(to.width) {
            return None;
        }
        steps.push(Step::Write(expression(e)?, to));
    }
    HotspotCode::scalar_block(&steps, size)
}

#[cfg(test)]
#[test]
fn nested_indices_keep_unknowns_only_for_masked_operands() {
    let signal = SignalSlot {
        offset: celox_state_layout::STATE_HEADER_SIZE,
        width: 8,
        is_4state: true,
        array_layout: None,
    };
    let expr = |width, op| Expr {
        width,
        signed: false,
        op,
    };
    let bit = |index: Expr| {
        expr(
            1,
            Op::Slice(Box::new(expr(8, Op::Read(0))), Box::new(index)),
        )
    };
    let nested = bit(bit(expr(4, Op::Const(8u8.into(), 0u8.into()))));
    let signals = [signal];
    let mut code = Expression {
        four_state: false,
        signals: &signals,
        ops: Vec::new(),
    };
    for keep in [false, true] {
        code.ops.clear();
        code.operand(&nested, 0, keep).unwrap();
        assert_eq!(
            code.ops
                .iter()
                .filter(|op| matches!(op, Emit::BitSelect(8)))
                .count(),
            if keep { 2 } else { 0 }
        );
    }
}
