//! Split a packed transfer at byte boundaries in the private shadow.
//! A lane of at most seven bytes fits an unaligned destination and can
//! use the same checked scalar loads as an ordinary part selection.
use super::*;

impl Expression<'_> {
    fn part(&mut self, e: &Expr, at: usize, width: usize, depth: usize) -> Option<()> {
        let end = at.checked_add(width)?;
        if width == 0 || width > 56 || end > e.width || depth > 32 || self.ops.len() >= 256 {
            return None;
        }
        // Select from the full result for narrow arithmetic. Only split
        // operators whose result bits are independent across lanes.
        if e.width <= 64 && !matches!(e.op, Op::Read(_) | Op::Select(..)) {
            self.expression(e, depth)?;
            if at != 0 {
                self.ops.push(Emit::Shift(at as u8));
            }
            if width != e.width {
                self.ops.push(Emit::Truncate(width as u8));
            }
            return Some(());
        }
        match &e.op {
            Op::Read(i) if self.signals.get(*i)?.width == e.width => self.read(*i, width, at)?,
            Op::Select(base, low) if low.checked_add(e.width)? <= base.width => {
                self.part(base, low + at, width, depth + 1)?;
            }
            Op::Const(data, mask) => {
                let lane = |v: &BigUint| {
                    (v >> at).iter_u64_digits().next().unwrap_or(0) & (u64::MAX >> (64 - width))
                };
                self.ops.push(Emit::Constant(lane(data), lane(mask)));
            }
            Op::Unary(UnaryOp::Ident, a) if a.width == e.width => {
                self.part(a, at, width, depth + 1)?;
            }
            Op::Unary(UnaryOp::Ident, a) if matches!(&a.op, Op::Const(v, m) if v.is_zero() && m.is_zero()) =>
            {
                self.ops.push(Emit::Constant(0, 0));
            }
            Op::Concat(parts) if parts.len() <= 4096 => {
                let mut offset = e.width;
                let mut started = false;
                for part in parts {
                    let high = end.min(offset);
                    offset = offset.checked_sub(part.width)?;
                    let low = at.max(offset);
                    if high <= low {
                        continue;
                    }
                    if started {
                        self.ops.push(Emit::Save);
                    }
                    self.part(part, low - offset, high - low, depth + 1)?;
                    if started {
                        self.ops.push(Emit::Concat((high - low) as u8));
                    }
                    started = true;
                }
                if !started || offset != 0 {
                    return None;
                }
            }
            Op::Mux(cond, yes, no)
                if cond.width == 1 && yes.width == e.width && no.width == e.width =>
            {
                self.expression(cond, depth + 1)?;
                self.ops.push(Emit::Save);
                self.part(yes, at, width, depth + 1)?;
                self.ops.push(Emit::Save);
                self.part(no, at, width, depth + 1)?;
                self.ops.push(Emit::Select);
            }
            _ => return None,
        }
        Some(())
    }
}

impl Pair<'_> {
    // Both a direct target and a dynamically selected row must take
    // their entire value from the sample before any store publishes.
    pub(super) fn capture_wide(&mut self, e: &Expr, shadow: usize) -> Option<()> {
        if !(1..=4096).contains(&e.width) {
            return None;
        }
        if let Some(step) = self.read_element(e, shadow) {
            self.steps[0].push(step);
            return Some(());
        }
        let stride = get_byte_size(e.width);
        for start in (0..e.width).step_by(56) {
            let n = (e.width - start).min(56);
            let data = shadow.checked_add(start / 8)?;
            let mut value = Expression {
                four_state: self.layout.four_state,
                signals: self.signals,
                ops: Vec::new(),
            };
            value.part(e, start, n, 0)?;
            self.steps[0].push(write_lane(
                value.ops,
                data,
                stride,
                n,
                self.layout.four_state,
            )?);
        }
        Some(())
    }

    pub(super) fn transfer(&mut self, i: usize, bit: usize, e: &Expr) -> Option<()> {
        let signal = self.signals[i];
        let whole = bit == 0
            && e.width == signal.width
            && signal.array_layout.is_none()
            && self.layout.four_state
            && signal.is_4state
            && signal.width.is_multiple_of(64);
        if self.observer.needs_service(i)
            || bit.checked_add(e.width)? > signal.width
            || !(1..=4096).contains(&e.width)
        {
            return None;
        }
        let shadow = self.slot(e)?;
        let stride = get_byte_size(e.width);
        let changes = if self.observer.observed(i) {
            let counters = self.observer.counters(i)?;
            if !whole || counters.rises.is_some() || counters.falls.is_some() {
                return None;
            }
            let c = counters.changes?;
            if c.width != 32 || c.array_layout.is_some() {
                return None;
            }
            Some(Counter {
                offset: c.offset,
                four_state: c.is_4state,
            })
        } else {
            None
        };
        self.capture_wide(e, shadow)?;
        if whole {
            self.steps[1].push(Step::Publish {
                sample: shadow,
                target: signal.offset,
                words_per_plane: signal.width / 64,
                changes,
            });
            return Some(());
        }
        for start in (0..e.width).step_by(56) {
            let n = (e.width - start).min(56);
            let data = shadow.checked_add(start / 8)?;
            // Adjacent stores can share a destination byte. Read its
            // remaining bits at publication, including previous stores.
            let at = bit + start;
            let (lane, within, plane) = locate_lane(signal, at, n)?;
            let offset = lane.offset.checked_add(within / 8)?;
            let low = within % 8;
            let total = (low + n).next_multiple_of(8).min(lane.width - within + low);
            let high = total - low - n;
            let mut write = Expression {
                four_state: self.layout.four_state,
                signals: self.signals,
                ops: Vec::with_capacity(10),
            };
            if high > 0 {
                write.read(i, high, at + n)?;
                write.ops.push(Emit::Save);
            }
            write.ops.push(Emit::Read(
                data.try_into().ok()?,
                if self.layout.four_state {
                    stride.try_into().ok()?
                } else {
                    0
                },
                0,
            ));
            write.ops.push(Emit::Truncate(n as u8));
            if high > 0 {
                write.ops.push(Emit::Concat(n as u8));
            }
            if low > 0 {
                write.ops.push(Emit::Save);
                write.read(i, low, at - low)?;
                write.ops.push(Emit::Concat(low as u8));
            }
            self.steps[1].push(write_lane(
                write.ops,
                offset,
                plane,
                total,
                self.layout.four_state && signal.is_4state,
            )?);
        }
        Some(())
    }
}

// A payload-only lane must touch exactly its own bytes. In particular
// the next private sample starts where a mask would have been stored.
fn write_lane(
    ops: Vec<Emit>,
    data: usize,
    plane: usize,
    width: usize,
    four_state: bool,
) -> Option<Step> {
    let width = width.try_into().ok()?;
    Some(if four_state {
        Step::WritePlanes {
            ops,
            data,
            mask: data.checked_add(plane)?,
            width,
        }
    } else {
        Step::Write(
            ops,
            Output {
                offset: data,
                width,
                four_state: false,
                changes: None,
                rises: None,
                falls: None,
            },
        )
    })
}
