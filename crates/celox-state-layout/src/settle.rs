//! Dirty flags of a partitioned combinational settle.
//!
//! Generated code sets the flags of the partitions reading the state it
//! writes; host writes go through [`SettleLayout::mark_range`]. Writes no
//! one reports, through a retained raw view of the state, set the untracked
//! byte, after which every partition runs on every settle.
use serde::{Deserialize, Serialize};

/// State written outside generated code and the partitions reading it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettleObject {
    /// Byte range of the object, both planes.
    pub start: usize,
    pub end: usize,
    pub partitions: Vec<u32>,
    /// The partitions of `partitions` that read and write only some bits of
    /// the object, with those bits (inclusive `lsb`, `msb` ranges of its
    /// value), sorted by partition. Generated code that writes other bits
    /// leaves their flags alone; the others access all of the object.
    #[serde(default)]
    pub read_bits: Vec<(u32, Vec<(usize, usize)>)>,
}

impl SettleObject {
    /// The partitions to mark when bits `lsb..=msb` of the object change.
    pub fn readers_of(&self, lsb: usize, msb: usize) -> Vec<u32> {
        self.partitions
            .iter()
            .copied()
            .filter(|partition| {
                match self
                    .read_bits
                    .binary_search_by_key(partition, |(reader, _)| *reader)
                {
                    Ok(index) => self.read_bits[index]
                        .1
                        .iter()
                        .any(|&(low, high)| low <= msb && lsb <= high),
                    Err(_) => true,
                }
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettleLayout {
    /// One byte per partition, then the untracked byte and the wait flags
    /// (`celox_design::settle_untracked_flag`, `settle_wait_flag`).
    pub flags_offset: usize,
    pub partitions: usize,
    /// Sorted by `start`, disjoint.
    pub objects: Vec<SettleObject>,
    /// Debug cross-check: the backends run each settle again with every
    /// partition flagged and panic where the results differ.
    #[serde(default)]
    pub check: bool,
    /// Flag bytes after the untracked byte: one per process, set when a
    /// signal its edge wait watches changes, cleared when the wait is
    /// checked.
    #[serde(default)]
    pub wait_flags: usize,
    /// Whether the flags end with run counters
    /// (`celox_design::settle_profile_offset`).
    #[serde(default)]
    pub profile: bool,
}

impl SettleLayout {
    pub fn new(flags_offset: usize, partitions: usize, mut objects: Vec<SettleObject>) -> Self {
        objects.sort_unstable_by_key(|object| object.start);
        Self {
            flags_offset,
            partitions,
            objects,
            check: false,
            wait_flags: 0,
            profile: false,
        }
    }

    /// Set the flags of the partitions reading state in `offset..offset + len`.
    ///
    /// # Safety
    /// `memory` must point to the writable state image this layout describes.
    pub unsafe fn mark_range(&self, memory: *mut u8, offset: usize, len: usize) {
        let end = offset + len.max(1);
        let first = self.objects.partition_point(|object| object.end <= offset);
        for object in self.objects[first..]
            .iter()
            .take_while(|object| object.start < end)
        {
            for &partition in &object.partitions {
                // SAFETY: flags lie inside the image (caller contract).
                unsafe { *memory.add(self.flags_offset + partition as usize) = 1 };
            }
        }
    }

    /// The bytes of the flags: the untracked byte, the wait flags and the
    /// run counters included.
    pub fn flags(&self) -> std::ops::Range<usize> {
        let end = if self.profile {
            celox_design::settle_profile_offset(self.partitions, self.wait_flags)
                + celox_design::settle_profile_bytes(self.partitions)
        } else {
            celox_design::settle_flag_count(self.partitions, self.wait_flags)
        };
        self.flags_offset..self.flags_offset + end
    }

    /// The run counters of the settle when it counts its work, read from
    /// the state image `memory` ([`SettleProfile`]).
    pub fn profile(&self, memory: &[u8]) -> Option<SettleProfile> {
        if !self.profile {
            return None;
        }
        let start = self.flags_offset
            + celox_design::settle_profile_offset(self.partitions, self.wait_flags);
        let word = |index: usize| {
            let at = start + index * 8;
            Some(u64::from_le_bytes(memory.get(at..at + 8)?.try_into().ok()?))
        };
        Some(SettleProfile {
            runs: (0..self.partitions).map(word).collect::<Option<_>>()?,
            changed: (self.partitions..2 * self.partitions)
                .map(word)
                .collect::<Option<_>>()?,
            settles: word(2 * self.partitions)?,
        })
    }

    /// Run every partition on every settle from now on: a raw view of the
    /// state can change it without reporting.
    ///
    /// # Safety
    /// `memory` must point to the writable state image this layout describes.
    pub unsafe fn mark_untracked(&self, memory: *mut u8) {
        // SAFETY: the untracked byte follows the flags (caller contract).
        unsafe {
            *memory.add(self.flags_offset + celox_design::settle_untracked_flag(self.partitions)) =
                1
        };
    }

    /// Mark every partition flag and every edge-wait flag dirty without
    /// setting the permanent `untracked` byte.
    ///
    /// Called after an uninstrumented parallel kernel modifies state so a
    /// subsequent activity-aware sequential settle recomputes safely and then
    /// resumes skipping idle partitions.
    ///
    /// # Safety
    /// `memory` must point to the writable state image this layout describes.
    pub unsafe fn mark_all_partitions_and_waits(&self, memory: *mut u8) {
        // SAFETY: caller upholds memory validity; starting from 0 marks every partition.
        unsafe { self.mark_partitions_from_and_waits(memory, 0) };
    }

    /// Mark partition flags `[first_partition .. self.partitions)` and every
    /// edge-wait flag dirty, preserving earlier partition flags, the permanent
    /// `untracked` byte, and any settle profile counters.
    ///
    /// Used when a partitioned speculative combinational settle deoptimizes
    /// inside partition `first_partition`: partitions `< first_partition`
    /// already completed bit-exactly and cleared their flags, so Tier 1 skips
    /// them and re-executes from `first_partition` onward.
    ///
    /// # Safety
    /// `memory` must point to the writable state image this layout describes.
    pub unsafe fn mark_partitions_from_and_waits(&self, memory: *mut u8, first_partition: usize) {
        // SAFETY: partition flags and wait flags lie inside the state image
        // (caller contract). The untracked byte sits at `flags_offset + partitions`
        // and is deliberately preserved.
        unsafe {
            if first_partition < self.partitions {
                std::ptr::write_bytes(
                    memory.add(self.flags_offset + first_partition),
                    1,
                    self.partitions - first_partition,
                );
            }
            if self.wait_flags > 0 {
                let wait_start =
                    self.flags_offset + celox_design::settle_wait_flag(self.partitions, 0);
                std::ptr::write_bytes(memory.add(wait_start), 1, self.wait_flags);
            }
        }
    }
}

/// What a partitioned settle did, counted since the simulation started
/// ([`SettleLayout::profile`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SettleProfile {
    /// The runs of each partition.
    pub runs: Vec<u64>,
    /// The runs of each partition in which something it compares after it
    /// ran changed. A partition comparing nothing (what it writes is read
    /// only outside the settle) counts every run.
    pub changed: Vec<u64>,
    /// The settles.
    pub settles: u64,
}

impl SettleProfile {
    /// The partitions' runs in all.
    pub fn total_runs(&self) -> u64 {
        self.runs.iter().sum()
    }

    /// The runs that changed nothing the partition compares: wasted, as
    /// far as the settle can tell.
    pub fn unchanged_runs(&self) -> u64 {
        self.runs
            .iter()
            .zip(&self.changed)
            .map(|(runs, changed)| runs - changed)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readers_of_bits_are_the_partitions_reading_one_of_them_or_all() {
        let object = SettleObject {
            start: 0,
            end: 4,
            partitions: vec![1, 3, 4, 7],
            read_bits: vec![(1, vec![(0, 3), (20, 23)]), (4, vec![(8, 15)])],
        };
        // Partitions 3 and 7 read all of it.
        assert_eq!(object.readers_of(0, 0), [1, 3, 7]);
        assert_eq!(object.readers_of(4, 7), [3, 7]);
        assert_eq!(object.readers_of(15, 20), [1, 3, 4, 7]);
        assert_eq!(object.readers_of(24, 31), [3, 7]);
    }

    #[test]
    fn mark_all_partitions_and_waits_preserves_untracked_and_profile() {
        let mut layout = SettleLayout::new(16, 4, Vec::new());
        layout.wait_flags = 3;
        layout.profile = true;
        let total = layout.flags().end + 16;
        let mut mem = vec![0u8; total];
        // Write a sentinel into the profile region.
        let profile_off = layout.flags_offset
            + celox_design::settle_profile_offset(layout.partitions, layout.wait_flags);
        mem[profile_off..profile_off + 8].copy_from_slice(&42u64.to_le_bytes());

        // SAFETY: `mem` covers the entire flags + profile layout.
        unsafe { layout.mark_all_partitions_and_waits(mem.as_mut_ptr()) };

        assert_eq!(&mem[16..20], &[1, 1, 1, 1], "all partition flags marked");
        assert_eq!(mem[20], 0, "untracked byte must remain untouched");
        assert_eq!(&mem[21..24], &[1, 1, 1], "all wait flags marked");
        assert_eq!(
            layout.profile(&mem).unwrap().runs[0],
            42,
            "profile counters must remain untouched"
        );
    }

    #[test]
    fn mark_partitions_from_and_waits_preserves_completed_prefix() {
        let mut layout = SettleLayout::new(16, 5, Vec::new());
        layout.wait_flags = 2;
        layout.profile = true;
        let total = layout.flags().end + 16;
        let mut mem = vec![0u8; total];
        let profile_off = layout.flags_offset
            + celox_design::settle_profile_offset(layout.partitions, layout.wait_flags);
        mem[profile_off..profile_off + 8].copy_from_slice(&99u64.to_le_bytes());

        // Resume from partition 2: partitions 0..2 stay cleared, 2..5 and waits marked.
        // SAFETY: `mem` covers the entire flags + profile layout.
        unsafe { layout.mark_partitions_from_and_waits(mem.as_mut_ptr(), 2) };

        assert_eq!(&mem[16..21], &[0, 0, 1, 1, 1]);
        assert_eq!(mem[21], 0, "untracked byte must remain untouched");
        assert_eq!(&mem[22..24], &[1, 1], "all wait flags marked");
        assert_eq!(layout.profile(&mem).unwrap().runs[0], 99);

        // Out-of-range first_partition marks only wait flags without panicking.
        mem[16..24].fill(0);
        // SAFETY: `mem` covers the entire flags + profile layout.
        unsafe { layout.mark_partitions_from_and_waits(mem.as_mut_ptr(), 5) };
        assert_eq!(&mem[16..21], &[0, 0, 0, 0, 0]);
        assert_eq!(&mem[22..24], &[1, 1]);
    }
}
