//! Cache the layout and the last observed value of a single wait site.
//! The serialized baseline remains authoritative. It is updated on
//! rearm and on non-triggering changes (for example a falling edge
//! while waiting for a rising one). On a hit we discard the waiter.
use super::*;

/// Bound layout of one term of a static wait. The ordinary baseline remains
/// authoritative, including during a state save or scheduler handoff.
pub(super) struct CompactSite {
    pub(super) valid: bool,
    pub(super) driven: bool,
    pub(super) combinational: bool,
    pub(super) terms: Vec<CompactTerm>,
}

pub(super) struct CompactTerm {
    value: u64,
    seen: u32,
    // For a contiguous narrow signal the mask strips padding in both
    // planes. A wide one has len == 0 and stores its extent here.
    mask: u64,
    offset: u32,
    // u32::MAX denotes a signal without an edge counter.
    counter: u32,
    len: u8,
    width: u32,
    kind: CounterKind,
    pub(super) driven: bool,
}

impl CompactTerm {
    pub(super) fn new(term: &TermRefs, state: &StateView<'_>) -> Option<Self> {
        if term.named || term.signal.width == 0 {
            return None;
        }
        let len = state.planes(term.signal)?.len();
        let width = term.signal.width;
        let bytes = width.div_ceil(8);
        let narrow = len <= 8 && state.word_at(term.signal.offset).is_some();
        let mut mask = len as u64;
        if narrow {
            mask = u64::MAX >> (64 - width);
            if bytes < len {
                mask |= mask << (bytes * 8);
            }
        }
        let counter = if let Some(counter) = term.counter {
            u32::try_from(counter.offset)
                .ok()
                .filter(|&n| n != u32::MAX)?
        } else {
            u32::MAX
        };
        Some(Self {
            value: 0,
            seen: 0,
            mask,
            offset: u32::try_from(term.signal.offset).ok()?,
            counter,
            len: if narrow { len as u8 } else { 0 },
            width: u32::try_from(width).ok()?,
            kind: term.kind,
            driven: term.driven,
        })
    }

    fn wide(&mut self, state: &StateView<'_>, last: &mut Baseline, arm: bool) -> bool {
        let raw = match last {
            Baseline::Raw(v) if self.counter == u32::MAX => v,
            Baseline::RawCounter { seen, raw } if self.counter != u32::MAX => {
                if arm {
                    self.seen = state.counter_at(self.counter as usize);
                    *seen = self.seen;
                }
                raw
            }
            _ => return false,
        };
        let width = self.width as usize;
        if raw.len() != self.mask as usize {
            return false;
        }
        let now = state.bytes_at(self.offset as usize, self.mask as usize);
        if arm {
            if !planes_equal(raw, now, width) {
                copy_planes(raw, now, width);
            }
            return true;
        }
        if planes_equal(raw, now, width) {
            return false;
        }
        if self.kind == CounterKind::Changes || planes_occur(self.kind, raw, now, width) {
            return true;
        }
        copy_planes(raw, now, width);
        false
    }

    #[inline(always)]
    fn arm(&mut self, state: &StateView<'_>, last: &mut Baseline, valid: bool) -> bool {
        if self.len == 0 {
            return self.wide(state, last, true);
        }
        let Some(value) = state.word_at(self.offset as usize) else {
            return false;
        };
        let value = value & self.mask;
        let seen = if self.counter == u32::MAX {
            0
        } else {
            state.counter_at(self.counter as usize)
        };
        if valid && self.value == value && self.seen == seen {
            return true;
        }
        self.value = value;
        self.seen = seen;
        let raw = match last {
            Baseline::Raw(v) if self.counter == u32::MAX => v,
            Baseline::RawCounter { seen: last, raw } if self.counter != u32::MAX => {
                *last = seen;
                raw
            }
            _ => return false,
        };
        if raw.len() != self.len as usize {
            return false;
        }
        match raw.len() {
            1 => raw[0] = value as u8,
            2 => raw.copy_from_slice(&(value as u16).to_le_bytes()),
            n => raw.copy_from_slice(&value.to_le_bytes()[..n]),
        }
        true
    }

    #[inline]
    pub(super) fn rearm(
        terms: &mut [Self],
        state: &StateView<'_>,
        last: &mut [Baseline],
        valid: bool,
        mut changed: u64,
    ) -> bool {
        if valid && changed != u64::MAX {
            while changed != 0 {
                let i = changed.trailing_zeros() as usize;
                if !terms[i].arm(state, &mut last[i], true) {
                    return false;
                }
                changed &= changed - 1;
            }
            return true;
        }
        terms
            .iter_mut()
            .zip(last)
            .all(|(term, last)| term.arm(state, last, valid))
    }
    #[inline]
    pub(super) fn matches(
        terms: &mut [Self],
        state: &StateView<'_>,
        last: &mut [Baseline],
        driven_only: bool,
        mut mask: u64,
    ) -> bool {
        if mask == u64::MAX {
            for (term, baseline) in terms.iter_mut().zip(last) {
                if term.occurred(state, baseline, driven_only) {
                    return true;
                }
            }
        } else {
            while mask != 0 {
                let i = mask.trailing_zeros() as usize;
                if terms[i].occurred(state, &mut last[i], driven_only) {
                    return true;
                }
                mask &= mask - 1;
            }
        }
        false
    }

    #[inline(always)]
    fn occurred(
        &mut self,
        state: &StateView<'_>,
        baseline: &mut Baseline,
        driven_only: bool,
    ) -> bool {
        if driven_only && !self.driven {
            return false;
        }
        if self.counter != u32::MAX && state.counter_at(self.counter as usize) != self.seen {
            return true;
        }
        if self.len == 0 {
            return self.wide(state, baseline, false);
        }
        let value = state.word_at(self.offset as usize).unwrap() & self.mask;
        if self.value == value {
            return false;
        }
        if self.kind == CounterKind::Changes {
            return true;
        }
        let raw = match baseline {
            Baseline::Raw(raw) | Baseline::RawCounter { raw, .. } => raw,
            _ => unreachable!(),
        };
        // For a changed one-bit signal with two known levels the new
        // level determines the edge. Keep the checkpoint bytes current
        // even on an edge of the opposite polarity.
        if self.width == 1 && (self.value | value) <= 1 {
            if (self.kind == CounterKind::Rises) == (value == 1) {
                return true;
            }
            raw[0] = value as u8;
            self.value = value;
            return false;
        }
        let now = value.to_le_bytes();
        let n = raw.len();
        if planes_occur(self.kind, raw, &now[..n], self.width as usize) {
            return true;
        }
        raw.copy_from_slice(&now[..n]);
        self.value = value;
        false
    }
}
