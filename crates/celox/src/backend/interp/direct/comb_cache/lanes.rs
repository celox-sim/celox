//! Prepare small assignments that write exactly one watched word. A
//! single visit then covers evaluation, the image write and notification.
//! The general word index remains authoritative for adjacent writes.
use super::*;

#[derive(Clone, Copy)]
enum Source {
    Copy(WireRead),
    Expression(scalar::ValueRange),
    Counted(scalar::ValueRange, Change),
}

// Only a single change counter can be updated without calling the
// observer. Edge counters, gated waits and slice counters need their
// usual tests. As for all lanes, tracing and partitioning are disabled.
#[derive(Clone, Copy)]
struct Change {
    offset: u32,
    width: u8,
}

impl Change {
    fn bind(observer: &Observer, slot: usize) -> Option<(Self, u32, u8)> {
        let counters = observer.counters(slot)?;
        let target = counters.signal;
        let count = counters.changes?;
        if counters.rises.is_some()
            || counters.falls.is_some()
            || observer.needs_service(slot)
            || !target.is_4state
            || !(1..=32).contains(&target.width)
            || target.array_layout.is_some()
            || count.width != 32
            || count.is_4state
            || count.array_layout.is_some()
        {
            return None;
        }
        let change = Self {
            offset: u32::try_from(count.offset).ok()?,
            width: target.width as u8,
        };
        Some((
            change,
            u32::try_from(target.offset).ok()?,
            change.width.div_ceil(8),
        ))
    }

    #[inline]
    fn record(self, image: &mut [u64], delta: u64, plane_bits: usize) {
        // Ignore the high padding bits in each plane and any neighbour.
        if (delta | (delta >> plane_bits)) & narrow_mask(usize::from(self.width)) == 0 {
            return;
        }
        let start = self.offset as usize;
        let bytes = &mut memory_bytes(image)[start..start + 4];
        let count = u32::from_le_bytes(bytes.try_into().unwrap());
        bytes.copy_from_slice(&count.wrapping_add(1).to_le_bytes());
    }
}

#[derive(Clone, Copy)]
pub(super) struct Lane {
    source: Source,
    target: u32,
    plane: u8,
    snapshot: u32,
    first: u32,
    count: u16,
}

impl Lane {
    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    pub(super) fn wire(&self) -> Option<(WireRead, usize)> {
        match self.source {
            Source::Copy(read) => Some((read, self.target as usize)),
            Source::Expression(_) | Source::Counted(..) => None,
        }
    }
}

impl Cache {
    pub(super) fn bind_lanes(&mut self, observer: &Observer) {
        for i in 0..self.entries.len() {
            if let Some(lane) = self.bind_lane(i, observer) {
                self.bindings[i] = Binding::Lane(lane);
            }
        }
    }

    fn bind_lane(&self, index: usize, observer: &Observer) -> Option<Lane> {
        let entry = self.entries[index].as_ref()?;
        if entry.always || entry.self_read {
            return None;
        }
        let &[id] = &self.outputs[entry.outputs.clone()] else {
            return None;
        };
        let word = &self.words[id];
        let (source, target, plane) = if let Binding::Wire(copy) = &self.bindings[index] {
            if copy.read.plane == 0 || copy.counters.is_some() {
                return None;
            }
            (
                Source::Copy(copy.read),
                u32::try_from(copy.target).ok()?,
                copy.read.width.div_ceil(8),
            )
        } else if let Some((range, target, bytes)) = self.assignments.lane(index) {
            (Source::Expression(range), target, bytes)
        } else {
            let (range, slot) = self.assignments.observed_lane(index)?;
            let (change, target, bytes) = Change::bind(observer, slot)?;
            (Source::Counted(range, change), target, bytes)
        };
        let byte = target as usize;
        let bytes = usize::from(plane) * 2;
        if word.index != byte / 8 || byte % 8 + bytes > 8 {
            return None;
        }
        // Keep a subrange of the existing subscriptions. The same
        // word may be shared by unrelated assignments. Exclude sole
        // notifications to this producer at the ends of the range.
        // Cap the scan for a heavily shared clock or multiple writers.
        let all = &self.listeners[word.listeners.clone()];
        if all.len() > 128 {
            return None;
        }
        let snapshot = u32::try_from(id).ok()?;
        let field = narrow_mask(bytes * 8) << (byte % 8 * 8);
        let relevant = |listener: &Listener| {
            listener.mask & field != 0
                && (listener.block != index / 64 || listener.statements != 1 << (index % 64))
        };
        let begin = all.iter().position(relevant).unwrap_or(all.len());
        let count = all[begin..]
            .iter()
            .rposition(relevant)
            .map_or(0, |end| end + 1);
        let first = u32::try_from(word.listeners.start + begin).ok()?;
        let count = u16::try_from(count).ok()?;
        Some(Lane {
            source,
            target,
            plane,
            snapshot,
            first,
            count,
        })
    }

    #[inline]
    pub(super) fn run_lane(
        &mut self,
        lane: Lane,
        index: usize,
        allow_expression: bool,
        image: &mut [u64],
    ) -> bool {
        let (data, unknown) = match lane.source {
            Source::Copy(read) => read.load(image),
            Source::Expression(range) | Source::Counted(range, _) => {
                if !allow_expression {
                    return false;
                }
                self.assignments.evaluate_lane(range, image)
            }
        };
        let dst = lane.target as usize;
        let shift = dst % 8 * 8;
        let bits = usize::from(lane.plane) * 8;
        let value = ((data & narrow_mask(bits)) | (unknown << bits)) << shift;
        let field = narrow_mask(bits * 2) << shift;
        let old = image[dst / 8];
        image[dst / 8] = (old & !field) | (value & field);
        if let Source::Counted(_, change) = lane.source {
            // Occurrences compare against the value before this write.
            // The snapshot below may predate another writer.
            change.record(image, (old ^ value) >> shift, bits);
        }
        let word = image[dst / 8];
        self.waits.driver(index);
        let id = lane.snapshot as usize;
        let previous = &mut self.previous[id];
        let delta = word ^ *previous;
        if delta != 0 {
            if delta & !field != 0 {
                // A different write may have changed an adjacent lane
                // since the last comparison. Deliver that change too.
                self.words[id].observe(word, previous, &self.listeners, &mut self.pending);
            } else {
                *previous = word;
                let first = lane.first as usize;
                notify(
                    delta,
                    &self.listeners[first..first + usize::from(lane.count)],
                    &mut self.pending,
                );
            }
        }
        self.pending[index / 64] &= !(1 << (index % 64));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared_word() -> Cache {
        let listener = |mask, block, statements| Listener {
            mask,
            block,
            statements,
        };
        Cache {
            bindings: vec![Binding::Wire(WireCopy {
                read: WireRead {
                    source: 0,
                    plane: 1,
                    shift: 3,
                    width: 1,
                },
                target: 10,
                counters: None,
                output: std::num::NonZeroUsize::new(1),
            })],
            entries: vec![Some(Entry {
                outputs: 0..1,
                self_read: false,
                always: false,
            })],
            outputs: vec![0],
            words: vec![Word {
                index: 1,
                listeners: 0..5,
            }],
            previous: vec![0],
            pending: vec![1, 0],
            listeners: vec![
                listener(0xffff << 16, 0, 1),
                listener(1 << 16, 0, 3),
                listener(1 << 32, 0, 4),
                listener(1 << 24, 1, 8),
                listener(1 << 48, 1, 16),
            ],
            ..Default::default()
        }
    }

    fn counters(width: usize) -> celox_runtime::timing::CountedRefs {
        celox_runtime::timing::CountedRefs {
            signal: SignalSlot {
                offset: 10,
                width,
                is_4state: true,
                array_layout: None,
            },
            changes: Some(SignalSlot {
                offset: 22,
                width: 32,
                is_4state: false,
                array_layout: None,
            }),
            rises: None,
            falls: None,
        }
    }

    #[test]
    fn counted_lane_tracks_writes_independently_of_snapshots() {
        let mut cache = shared_word();
        cache.bindings[0] = Binding::Other;
        let c = counters(5);
        let signals = [
            c.signal,
            SignalSlot {
                offset: 0,
                ..c.signal
            },
        ];
        let observer = Observer::for_counter(Some(c));
        let stmt = Stmt::Assign(
            0,
            Expr {
                width: 5,
                signed: false,
                op: Op::Read(1),
            },
        );
        cache.assignments = scalar::Assignments::bind(&[stmt], &signals, &observer, |_| false);
        cache.bind_lanes(&observer);
        let Binding::Lane(lane) = cache.bindings[0] else {
            panic!("counted assignment")
        };
        assert!(matches!(lane.source, Source::Counted(..)));
        let mut image = [0u64; 4];
        // An earlier writer changed the destination after the snapshot.
        // Even the padding bits are initially set.
        image[1] = 0xffff << 16;
        cache.previous[0] = 1 << 32;
        image[2] = u64::MAX;
        image[3] = u64::MAX;
        assert!(!cache.run_lane(lane, 0, false, &mut image));
        for (bits, mask, count) in [
            (31, 31, u32::MAX),
            (15, 31, 0), // X to Z in the top bit, wrapping the counter
            (15, 31, 0),
            (15, 15, 1),
            (15, 0, 2),
            (0, 0, 3),
        ] {
            image[0] = bits | (mask << 8);
            cache.pending = [1, 0].into();
            assert!(cache.run_lane(lane, 0, true, &mut image));
            assert_eq!(image[1], image[0] << 16);
            assert_eq!(cache.previous[0], image[1]);
            let bytes = memory_bytes(&mut image);
            assert_eq!(&bytes[22..26], &count.to_le_bytes());
            assert_eq!(bytes[21], 255);
            assert_eq!(bytes[26], 255);
        }
        // Restoring a previous word must not hide a new write.
        cache.previous[0] = 1 << 16;
        image[0] = 1;
        assert!(cache.run_lane(lane, 0, true, &mut image));
        assert_eq!(&memory_bytes(&mut image)[22..26], &4u32.to_le_bytes());
    }

    #[test]
    fn counted_lane_requires_a_single_plain_change_counter() {
        let mut c = counters(32);
        let eligible = |c| Change::bind(&Observer::for_counter(Some(c)), 0).is_some();
        assert!(eligible(c));
        c.rises = c.changes;
        assert!(!eligible(c));
        c.rises = None;
        c.falls = c.changes;
        assert!(!eligible(c));
        c.falls = None;
        c.changes.as_mut().unwrap().is_4state = true;
        assert!(!eligible(c));
        c.changes = None;
        assert!(!eligible(c));
        assert!(!eligible(counters(33)));
    }

    #[test]
    fn direct_lane_delivers_data_mask_and_adjacent_changes() {
        let mut cache = shared_word();
        cache.bind_lanes(&Observer::for_counter(None));
        let Binding::Lane(lane) = cache.bindings[0] else {
            panic!("unobserved wire")
        };
        assert_eq!((lane.first, lane.count), (1, 3));
        let mut image = [0, 0];
        for (data, mask, other, expected) in [
            (0, 0, 0, [0, 0]),
            (1, 0, 0, [2, 0]),
            (1, 1, 0, [0, 8]),
            (0, 1, 0, [2, 0]),
            (0, 1, 1 << 48, [0, 16]),
            (1, 0, 1 << 32, [2 | 4, 8 | 16]),
        ] {
            image[0] = (data << 3) | (mask << 11);
            image[1] = (image[1] & (0xffff << 16)) | other;
            cache.pending = [1, 0].into();
            assert!(cache.run_lane(lane, 0, false, &mut image));
            assert_eq!(image[1], other | (data << 16) | (mask << 24));
            assert_eq!(cache.previous, [image[1]]);
            assert_eq!(cache.pending, expected);
        }
    }

    #[test]
    fn direct_lane_requires_one_independent_word() {
        let mut cache = shared_word();
        for (self_read, always) in [(true, false), (false, true)] {
            let entry = cache.entries[0].as_mut().unwrap();
            entry.self_read = self_read;
            entry.always = always;
            assert!(cache.bind_lane(0, &Observer::for_counter(None)).is_none());
        }
        cache.entries[0].as_mut().unwrap().always = false;
        let Binding::Wire(copy) = &mut cache.bindings[0] else {
            unreachable!()
        };
        copy.target = 15;
        assert!(cache.bind_lane(0, &Observer::for_counter(None)).is_none());
    }
}
