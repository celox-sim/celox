//! Compact storage for live next-use rows, with lossless wide fallback.
//!
//! Ordinary rows pack 8 bits of loop exits and 24 bits of instructions into
//! one u32. Rows needing more range fall back to two u32 values or usize.
//! On 64-bit targets the ordinary key/distance pair shrinks from 32 to 8 bytes.
//! Completed rows additionally delta-code sorted keys and distances, with
//! indexed chunks for lookup; mutation restores the ordinary representation.
//! Keep the usize-based distance API: a row that needs greater range promotes
//! to the original representation, without saturation or a new compiler limit.

use std::sync::Arc;

use super::NextUseDistance;
use crate::HashMap;
use crate::native::mir::VReg;

#[derive(Debug, Clone)]
pub(in crate::native::regalloc) enum DistanceMap {
    Packed(HashMap<VReg, u32>),
    Frozen(Arc<FrozenRow>),
    Relative(Arc<RelativeRow>),
    Compact(HashMap<VReg, [u32; 2]>),
    Wide(HashMap<VReg, NextUseDistance>),
}

const PACKED_INSTRUCTION_BITS: u32 = 24;
const PACKED_INSTRUCTION_MASK: u32 = (1 << PACKED_INSTRUCTION_BITS) - 1;

fn pack(distance: NextUseDistance) -> Option<u32> {
    let [loop_exits, instructions] = compact(distance)?;
    if loop_exits <= u8::MAX as u32 && instructions <= PACKED_INSTRUCTION_MASK {
        Some((loop_exits << PACKED_INSTRUCTION_BITS) | instructions)
    } else {
        None
    }
}

fn unpack(value: u32) -> NextUseDistance {
    expand([
        value >> PACKED_INSTRUCTION_BITS,
        value & PACKED_INSTRUCTION_MASK,
    ])
}

fn compact(distance: NextUseDistance) -> Option<[u32; 2]> {
    match distance {
        NextUseDistance::Finite {
            loop_exits,
            instructions,
        } => Some([loop_exits.try_into().ok()?, instructions.try_into().ok()?]),
        NextUseDistance::Dead => None,
    }
}

fn expand([loop_exits, instructions]: [u32; 2]) -> NextUseDistance {
    NextUseDistance::Finite {
        loop_exits: loop_exits as usize,
        instructions: instructions as usize,
    }
}

impl Default for DistanceMap {
    fn default() -> Self {
        Self::Packed(HashMap::default())
    }
}

impl PartialEq for DistanceMap {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Packed(left), Self::Packed(right)) => left == right,
            (Self::Frozen(left), Self::Frozen(right)) => {
                left.data == right.data && left.index == right.index
            }
            (Self::Packed(map), Self::Frozen(row)) | (Self::Frozen(row), Self::Packed(map)) => {
                // Dataflow compares a freshly computed map with its frozen
                // predecessor. Decode once in order instead of doing an
                // indexed chunk lookup for every key in the fresh map.
                map.len() == row.len
                    && FrozenIter::new(row, 0, row.len)
                        .all(|(key, value)| map.get(key).copied() == Some(value))
            }
            (Self::Packed(map), Self::Relative(row)) | (Self::Relative(row), Self::Packed(map)) => {
                map.len() == row.len
                    && RelativeIter::new(row)
                        .all(|(key, value)| map.get(key).copied() == Some(value))
            }
            (Self::Relative(left), Self::Relative(right))
                if Arc::ptr_eq(&left.base, &right.base)
                    && left.instruction_delta == right.instruction_delta
                    && left.overrides == right.overrides =>
            {
                true
            }
            (Self::Frozen(_) | Self::Relative(_), Self::Frozen(_) | Self::Relative(_)) => {
                // Both representations iterate in key order. Comparing their
                // streams avoids a fresh indexed chunk lookup for every live
                // value when equivalent transfers have different bases.
                self.len() == other.len() && self.iter().eq(other.iter())
            }
            (Self::Compact(left), Self::Compact(right)) => left == right,
            (Self::Wide(left), Self::Wide(right)) => left == right,
            _ => {
                self.len() == other.len()
                    && self
                        .iter()
                        .all(|(key, value)| other.get(key) == Some(value))
            }
        }
    }
}
impl Eq for DistanceMap {}

impl DistanceMap {
    /// Freeze completed dataflow rows. Delta coding exploits nearby virtual
    /// registers and use positions without changing the distance domain.
    pub(in crate::native::regalloc) fn freeze(&mut self, values: &Arc<[VReg]>) {
        let Self::Packed(map) = self else { return };
        if map.len() < CHUNK_SIZE {
            return;
        }
        let mut sorted = map
            .iter()
            .map(|(&key, &value)| (key, value))
            .collect::<Vec<_>>();
        sorted.sort_unstable_by_key(|&(key, _)| key);
        if sorted
            .last()
            .is_some_and(|&(key, _)| key.0 as usize >= values.len())
        {
            // Preserve malformed rows for the structured MIR verifier.
            return;
        }
        // A pathological ordering can compress poorly. Keep the ordinary map
        // in that case rather than making its representation larger. The
        // estimate is that of one index point per `CHUNK_SIZE` entries, so
        // the finer index changes no row's representation, and with it no
        // iteration order.
        let estimate = sorted
            .chunks(CHUNK_SIZE)
            .map(encoded_len)
            .try_fold(0usize, |len, chunk| {
                u32::try_from(len).ok()?;
                len.checked_add(chunk)
            });
        let Some(estimate) = estimate else {
            return;
        };
        if estimate + sorted.len().div_ceil(CHUNK_SIZE) * std::mem::size_of::<(VReg, u32)>()
            >= map.len() * 8
        {
            return;
        }
        let mut data = Vec::new();
        let mut index = Vec::new();
        let mut max_instructions = 0;
        for chunk in sorted.chunks(INDEX_STRIDE) {
            let Ok(offset) = u32::try_from(data.len()) else {
                return;
            };
            index.push((chunk[0].0, offset));
            let mut previous_key = 0;
            let mut previous_value = 0i64;
            for &(key, value) in chunk {
                max_instructions = max_instructions.max(value & PACKED_INSTRUCTION_MASK);
                write_varint(&mut data, u64::from(key.0 - previous_key));
                let delta = i64::from(value) - previous_value;
                write_varint(&mut data, ((delta << 1) ^ (delta >> 63)) as u64);
                previous_key = key.0;
                previous_value = i64::from(value);
            }
        }
        *self = Self::Frozen(Arc::new(FrozenRow {
            values: Arc::clone(values),
            len: sorted.len(),
            max_instructions,
            data: data.into_boxed_slice(),
            index: index.into_boxed_slice(),
        }));
    }

    /// Freeze an entry already computed by the block transfer. Only the
    /// supplied definitions/local uses can differ from the uniformly shifted
    /// exit row, so inspect those keys instead of sorting/scanning the full row.
    pub(super) fn freeze_block_entry(
        &mut self,
        base: &Self,
        instructions: usize,
        definitions: &crate::HashSet<VReg>,
        local_uses: &[(VReg, usize)],
    ) -> bool {
        let Self::Packed(map) = &*self else {
            return false;
        };
        let Some(entry) = Self::relative_entry(
            base,
            instructions,
            definitions,
            local_uses,
            Some(map.len()),
            |key| Some(map.get(&key).copied()),
        ) else {
            return false;
        };
        *self = entry;
        true
    }

    /// Apply a small block transfer directly to an immutable row. Constructing
    /// a complete temporary hash map first would decode and reinsert every
    /// live-through value merely to discard that map after freezing it.
    pub(super) fn try_block_entry(
        base: &Self,
        instructions: usize,
        definitions: &crate::HashSet<VReg>,
        local_uses: &[(VReg, usize)],
    ) -> Option<Self> {
        Self::relative_entry(base, instructions, definitions, local_uses, None, |key| {
            let distance = if let Some(&(_, position)) =
                local_uses.iter().rev().find(|&&(value, _)| value == key)
            {
                NextUseDistance::local(position)
            } else if definitions.contains(&key) {
                return Some(None);
            } else if let Some(distance) = base.get(&key) {
                distance.checked_prepend_instructions(instructions)?
            } else {
                return Some(None);
            };
            pack(distance).map(Some)
        })
    }

    /// Join two small edits of the same live-through row without decoding the
    /// whole row. Ordinary branch arms commonly share their merge's base;
    /// outside the edited keys, minimum distance is just the smaller delta.
    /// Loop-exit adjustments are deliberately handled by the caller's general
    /// path, since they change a different component of the distance.
    pub(super) fn try_branch_join(
        left: &Self,
        right: &Self,
        left_phi_uses: &[VReg],
        right_phi_uses: &[VReg],
    ) -> Option<Self> {
        let (left_base, left_delta, left_edits) = match left {
            Self::Frozen(base) => (base, 0, &[][..]),
            Self::Relative(row) => (&row.base, row.instruction_delta, row.overrides.as_ref()),
            _ => return None,
        };
        let (right_base, right_delta, right_edits) = match right {
            Self::Frozen(base) => (base, 0, &[][..]),
            Self::Relative(row) => (&row.base, row.instruction_delta, row.overrides.as_ref()),
            _ => return None,
        };
        if !Arc::ptr_eq(left_base, right_base)
            || left_phi_uses.len().saturating_add(right_phi_uses.len()) > 32
        {
            return None;
        }
        let base = if left_delta <= right_delta {
            left
        } else {
            right
        };
        if left_edits.is_empty()
            && right_edits.is_empty()
            && left_phi_uses.is_empty()
            && right_phi_uses.is_empty()
        {
            return Some(base.clone());
        }
        let changed = left_edits
            .iter()
            .chain(right_edits)
            .map(|&(key, _)| key)
            .chain(left_phi_uses.iter().copied())
            .chain(right_phi_uses.iter().copied())
            .collect::<crate::HashSet<_>>();
        Self::relative_entry(base, 0, &changed, &[], None, |key| {
            let distance = if left_phi_uses.contains(&key) || right_phi_uses.contains(&key) {
                Some(NextUseDistance::local(0))
            } else {
                match (left.get(&key), right.get(&key)) {
                    (Some(left), Some(right)) => Some(left.min(right)),
                    (left, right) => left.or(right),
                }
            };
            match distance {
                Some(distance) => pack(distance).map(Some),
                None => Some(None),
            }
        })
    }

    fn relative_entry(
        base: &Self,
        instructions: usize,
        definitions: &crate::HashSet<VReg>,
        local_uses: &[(VReg, usize)],
        expected_len: Option<usize>,
        mut actual: impl FnMut(VReg) -> Option<Option<u32>>,
    ) -> Option<Self> {
        let (base, previous_delta, previous_overrides) = match base {
            Self::Frozen(row) => (row, 0, &[][..]),
            Self::Relative(row) => (&row.base, row.instruction_delta, row.overrides.as_ref()),
            _ => return None,
        };
        let instruction_delta = u32::try_from(instructions)
            .ok()
            .and_then(|delta| delta.checked_add(previous_delta))?;
        if expected_len.is_some_and(|len| len < CHUNK_SIZE)
            || definitions.len().saturating_add(local_uses.len()) > 32
            || instruction_delta > PACKED_INSTRUCTION_MASK
            || base.max_instructions > PACKED_INSTRUCTION_MASK - instruction_delta
        {
            return None;
        }
        let mut changed = definitions
            .iter()
            .copied()
            .chain(local_uses.iter().map(|&(key, _)| key))
            .chain(previous_overrides.iter().map(|&(key, _)| key))
            .collect::<Vec<_>>();
        changed.sort_unstable();
        changed.dedup();
        // Flatten onto the original frozen row, keeping lookup and destruction
        // depth constant even across a long chain of single-successor blocks.
        if changed.len() > 32 {
            return None;
        }
        let mut overrides = Vec::new();
        let mut len = base.len;
        for key in changed {
            if key.0 as usize >= base.values.len() {
                return None;
            }
            let old = base.get(key);
            let actual = actual(key)?;
            match (old, actual) {
                (None, Some(_)) => len += 1,
                (Some(_), None) => len -= 1,
                _ => {}
            }
            if actual != old.and_then(|value| prepend_packed(value, instruction_delta)) {
                overrides.push((key, actual));
            }
        }
        if len < CHUNK_SIZE || expected_len.is_some_and(|expected| len != expected) {
            return None;
        }
        if instruction_delta == 0 && overrides.is_empty() {
            return Some(Self::Frozen(Arc::clone(base)));
        }
        // An ordinary frozen row needs at least two encoded bytes per entry.
        if std::mem::size_of::<RelativeRow>()
            + overrides.len() * std::mem::size_of::<(VReg, Option<u32>)>()
            >= len * 2
        {
            return None;
        }
        Some(Self::Relative(Arc::new(RelativeRow {
            base: Arc::clone(base),
            instruction_delta,
            overrides: overrides.into_boxed_slice(),
            len,
        })))
    }

    fn thaw(&mut self) {
        if let Self::Relative(row) = self {
            *self = Self::Packed(
                RelativeIter::new(row)
                    .map(|(&key, value)| (key, value))
                    .collect(),
            );
        }
        if let Self::Frozen(row) = self {
            let map = FrozenIter::new(row, 0, row.len)
                .map(|(&key, value)| (key, value))
                .collect();
            *self = Self::Packed(map);
        }
    }

    pub(in crate::native::regalloc) fn len(&self) -> usize {
        match self {
            Self::Packed(map) => map.len(),
            Self::Frozen(row) => row.len,
            Self::Relative(row) => row.len,
            Self::Compact(map) => map.len(),
            Self::Wide(map) => map.len(),
        }
    }

    /// Frozen rows and their local edits already validate every key against
    /// their shared identity pool. Reuse that bound when checking a function,
    /// retaining the full key check for a smaller function or mutable rows.
    pub(in crate::native::regalloc) fn first_out_of_range(&self, limit: u32) -> Option<VReg> {
        match self {
            Self::Frozen(row) if row.values.len() <= limit as usize => None,
            Self::Relative(row) if row.base.values.len() <= limit as usize => None,
            _ => self.keys().copied().find(|value| value.0 >= limit),
        }
    }

    pub(in crate::native::regalloc) fn get(&self, key: &VReg) -> Option<NextUseDistance> {
        match self {
            Self::Packed(map) => map.get(key).copied().map(unpack),
            Self::Frozen(row) => row.get(*key).map(unpack),
            Self::Relative(row) => row.get(*key).map(unpack),
            Self::Compact(map) => map.get(key).copied().map(expand),
            Self::Wide(map) => map.get(key).copied(),
        }
    }

    pub(in crate::native::regalloc) fn contains_key(&self, key: &VReg) -> bool {
        self.get(key).is_some()
    }

    pub(in crate::native::regalloc) fn insert(
        &mut self,
        key: VReg,
        value: NextUseDistance,
    ) -> Option<NextUseDistance> {
        self.thaw();
        if let Self::Packed(map) = self {
            if let Some(value) = pack(value) {
                return map.insert(key, value).map(unpack);
            }
            *self = Self::Compact(
                std::mem::take(map)
                    .into_iter()
                    .map(|(key, value)| {
                        (
                            key,
                            [
                                value >> PACKED_INSTRUCTION_BITS,
                                value & PACKED_INSTRUCTION_MASK,
                            ],
                        )
                    })
                    .collect(),
            );
        }
        if let Self::Compact(map) = self {
            if let Some(value) = compact(value) {
                return map.insert(key, value).map(expand);
            }
            // Distances still have usize precision. Only rows needing a large
            // distance (or an explicit Dead in verifier tests) use wide storage.
            *self = Self::Wide(
                std::mem::take(map)
                    .into_iter()
                    .map(|(key, value)| (key, expand(value)))
                    .collect(),
            );
        }
        let Self::Wide(map) = self else {
            unreachable!()
        };
        map.insert(key, value)
    }

    pub(in crate::native::regalloc) fn insert_min(&mut self, key: VReg, value: NextUseDistance) {
        if self.get(&key).is_none_or(|old| value < old) {
            self.insert(key, value);
        }
    }

    #[cfg(test)]
    pub(in crate::native::regalloc) fn remove(&mut self, key: &VReg) -> Option<NextUseDistance> {
        self.thaw();
        match self {
            Self::Frozen(_) | Self::Relative(_) => unreachable!(),
            Self::Packed(map) => map.remove(key).map(unpack),
            Self::Compact(map) => map.remove(key).map(expand),
            Self::Wide(map) => map.remove(key),
        }
    }

    pub(in crate::native::regalloc) fn iter(&self) -> Iter<'_> {
        match self {
            Self::Packed(map) => Iter::Packed(map.iter()),
            Self::Frozen(row) => Iter::Frozen(FrozenIter::new(row, 0, row.len)),
            Self::Relative(row) => Iter::Relative(RelativeIter::new(row)),
            Self::Compact(map) => Iter::Compact(map.iter()),
            Self::Wide(map) => Iter::Wide(map.iter()),
        }
    }

    pub(in crate::native::regalloc) fn keys(&self) -> impl Iterator<Item = &VReg> {
        self.iter().map(|(key, _)| key)
    }
}

/// The keys of distance rows in ascending order, each shared base row decoded
/// once: a relative row's keys are its base's with its few overrides, so a
/// CFG whose rows share bases costs one decode per base, not one per block.
/// `key` maps a key to the caller's type, keeping the order.
pub(in crate::native::regalloc) struct SortedKeys<T> {
    bases: HashMap<usize, Arc<[T]>>,
}

impl<T> Default for SortedKeys<T> {
    fn default() -> Self {
        Self {
            bases: HashMap::default(),
        }
    }
}

/// A row's keys, ascending: a shared base row's keys less `remove` (keys of
/// it) plus `add` (keys not of it), or the keys themselves.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::native::regalloc) enum RowKeys<T> {
    Shared {
        base: Arc<[T]>,
        add: Vec<T>,
        remove: Vec<T>,
    },
    Owned(Vec<T>),
}

impl<T: Copy> SortedKeys<T> {
    fn base(&mut self, row: &Arc<FrozenRow>, key: impl Fn(VReg) -> T) -> Arc<[T]> {
        Arc::clone(
            self.bases
                .entry(Arc::as_ptr(row) as usize)
                .or_insert_with(|| {
                    FrozenIter::new(row, 0, row.len)
                        .map(|(value, _)| key(*value))
                        .collect()
                }),
        )
    }

    /// The keys of `map`.
    pub(in crate::native::regalloc) fn of(
        &mut self,
        map: &DistanceMap,
        key: impl Fn(VReg) -> T,
    ) -> RowKeys<T> {
        fn sorted<'a, T>(
            keys: impl Iterator<Item = &'a VReg>,
            key: impl Fn(VReg) -> T,
        ) -> RowKeys<T> {
            let mut keys = keys.copied().collect::<Vec<_>>();
            keys.sort_unstable();
            RowKeys::Owned(keys.into_iter().map(key).collect())
        }
        match map {
            DistanceMap::Frozen(row) => RowKeys::Shared {
                base: self.base(row, key),
                add: Vec::new(),
                remove: Vec::new(),
            },
            DistanceMap::Relative(row) => {
                // As `RelativeIter`: an override replaces or removes the base
                // key it names, or adds one.
                let (mut add, mut remove) = (Vec::new(), Vec::new());
                for &(changed, value) in &row.overrides {
                    match (row.base.get(changed).is_some(), value.is_some()) {
                        (true, false) => remove.push(key(changed)),
                        (false, true) => add.push(key(changed)),
                        _ => {}
                    }
                }
                RowKeys::Shared {
                    base: self.base(&row.base, key),
                    add,
                    remove,
                }
            }
            DistanceMap::Packed(map) => sorted(map.keys(), key),
            DistanceMap::Compact(map) => sorted(map.keys(), key),
            DistanceMap::Wide(map) => sorted(map.keys(), key),
        }
    }
}

pub(in crate::native::regalloc) enum Iter<'a> {
    Frozen(FrozenIter<'a>),
    Relative(RelativeIter<'a>),
    Packed(std::collections::hash_map::Iter<'a, VReg, u32>),
    Compact(std::collections::hash_map::Iter<'a, VReg, [u32; 2]>),
    Wide(std::collections::hash_map::Iter<'a, VReg, NextUseDistance>),
}

impl<'a> Iterator for Iter<'a> {
    type Item = (&'a VReg, NextUseDistance);
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Packed(iter) => iter.next().map(|(key, value)| (key, unpack(*value))),
            Self::Frozen(iter) => iter.next().map(|(key, value)| (key, unpack(value))),
            Self::Relative(iter) => iter.next().map(|(key, value)| (key, unpack(value))),
            Self::Compact(iter) => iter.next().map(|(key, value)| (key, expand(*value))),
            Self::Wide(iter) => iter.next().map(|(key, value)| (key, *value)),
        }
    }
}

impl<'a> IntoIterator for &'a DistanceMap {
    type Item = (&'a VReg, NextUseDistance);
    type IntoIter = Iter<'a>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// The fewest live values a row needs to be frozen.
const CHUNK_SIZE: usize = 64;

/// Entries per index point of a frozen row. Delta coding restarts at each
/// one, so a lookup is a binary search over the index and at most this many
/// decoded entries.
const INDEX_STRIDE: usize = 16;

#[derive(Debug)]
pub(in crate::native::regalloc) struct FrozenRow {
    // Shared dense identity table preserves the borrowed-key iterator API.
    values: Arc<[VReg]>,
    len: usize,
    max_instructions: u32,
    data: Box<[u8]>,
    index: Box<[(VReg, u32)]>,
}

fn prepend_packed(value: u32, instructions: u32) -> Option<u32> {
    let distance = (value & PACKED_INSTRUCTION_MASK).checked_add(instructions)?;
    (distance <= PACKED_INSTRUCTION_MASK).then_some((value & !PACKED_INSTRUCTION_MASK) | distance)
}

#[derive(Debug)]
pub(in crate::native::regalloc) struct RelativeRow {
    base: Arc<FrozenRow>,
    instruction_delta: u32,
    overrides: Box<[(VReg, Option<u32>)]>,
    len: usize,
}

impl RelativeRow {
    fn get(&self, key: VReg) -> Option<u32> {
        if let Ok(index) = self.overrides.binary_search_by_key(&key, |&(key, _)| key) {
            return self.overrides[index].1;
        }
        self.base
            .get(key)
            .and_then(|value| prepend_packed(value, self.instruction_delta))
    }
}

pub(in crate::native::regalloc) struct RelativeIter<'a> {
    row: &'a RelativeRow,
    base: std::iter::Peekable<FrozenIter<'a>>,
    position: usize,
}

impl<'a> RelativeIter<'a> {
    fn new(row: &'a RelativeRow) -> Self {
        Self {
            row,
            base: FrozenIter::new(&row.base, 0, row.base.len).peekable(),
            position: 0,
        }
    }
}

impl<'a> Iterator for RelativeIter<'a> {
    type Item = (&'a VReg, u32);
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let base = self.base.peek().copied();
            let change = self.row.overrides.get(self.position).copied();
            match (base, change) {
                (Some((key, value)), change)
                    if change.is_none_or(|(changed, _)| *key < changed) =>
                {
                    self.base.next();
                    return Some((
                        key,
                        prepend_packed(value, self.row.instruction_delta)
                            .expect("relative row validated distance"),
                    ));
                }
                (base, Some((key, value))) => {
                    if base.is_some_and(|(base_key, _)| *base_key == key) {
                        self.base.next();
                    }
                    self.position += 1;
                    if let Some(value) = value {
                        return Some((&self.row.base.values[key.0 as usize], value));
                    }
                }
                (None, None) => return None,
                _ => unreachable!(),
            }
        }
    }
}

/// The bytes [`DistanceMap::freeze`] writes for `chunk`, one run of delta
/// coding.
fn encoded_len(chunk: &[(VReg, u32)]) -> usize {
    let varint_len = |value: u64| (64 - value.leading_zeros() as usize).div_ceil(7).max(1);
    let mut previous_key = 0;
    let mut previous_value = 0i64;
    chunk
        .iter()
        .map(|&(key, value)| {
            let delta = i64::from(value) - previous_value;
            let len = varint_len(u64::from(key.0 - previous_key))
                + varint_len(((delta << 1) ^ (delta >> 63)) as u64);
            previous_key = key.0;
            previous_value = i64::from(value);
            len
        })
        .sum()
}

fn write_varint(data: &mut Vec<u8>, mut value: u64) {
    while value >= 128 {
        data.push(value as u8 | 128);
        value >>= 7;
    }
    data.push(value as u8);
}

fn read_varint(data: &[u8], offset: &mut usize) -> u64 {
    let mut value = 0;
    let mut shift = 0;
    loop {
        let byte = data[*offset];
        *offset += 1;
        value |= u64::from(byte & 127) << shift;
        if byte < 128 {
            return value;
        }
        shift += 7;
    }
}

impl FrozenRow {
    fn get(&self, key: VReg) -> Option<u32> {
        let chunk = self
            .index
            .partition_point(|&(first, _)| first <= key)
            .checked_sub(1)?;
        let start = chunk * INDEX_STRIDE;
        for (&candidate, value) in
            FrozenIter::new(self, chunk, (self.len - start).min(INDEX_STRIDE))
        {
            if candidate == key {
                return Some(value);
            }
            if candidate > key {
                break;
            }
        }
        None
    }
}

pub(in crate::native::regalloc) struct FrozenIter<'a> {
    row: &'a FrozenRow,
    offset: usize,
    position: usize,
    remaining: usize,
    key: u32,
    value: i64,
}

impl<'a> FrozenIter<'a> {
    fn new(row: &'a FrozenRow, chunk: usize, remaining: usize) -> Self {
        Self {
            row,
            offset: row.index[chunk].1 as usize,
            position: 0,
            remaining,
            key: 0,
            value: 0,
        }
    }
}

impl<'a> Iterator for FrozenIter<'a> {
    type Item = (&'a VReg, u32);
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        if self.position.is_multiple_of(INDEX_STRIDE) {
            self.key = 0;
            self.value = 0;
        }
        self.key += read_varint(&self.row.data, &mut self.offset) as u32;
        let delta = read_varint(&self.row.data, &mut self.offset);
        self.value += ((delta >> 1) as i64) ^ -((delta & 1) as i64);
        self.position += 1;
        self.remaining -= 1;
        Some((&self.row.values[self.key as usize], self.value as u32))
    }
}

#[cfg(test)]
mod tests;
#[test]
fn shared_base_branch_joins_match_materialized_minimums() {
    let pool = (0..4096).map(VReg).collect::<Arc<[_]>>();
    let mut base = DistanceMap::default();
    for value in 0..1000 {
        base.insert(
            VReg(value * 3),
            NextUseDistance::Finite {
                loop_exits: (value % 7) as usize,
                instructions: (value % 101) as usize,
            },
        );
    }
    base.freeze(&pool);
    let mut rows = vec![base.clone()];
    for seed in 0..8 {
        rows.push(
            DistanceMap::try_block_entry(
                &base,
                seed + 1,
                &[VReg(0), VReg(seed as u32 * 3 + 3)].into_iter().collect(),
                &[(VReg(15), seed), (VReg(3001 + seed as u32), 0)],
            )
            .unwrap(),
        );
    }
    for left in &rows {
        for right in &rows {
            for phi in [&[][..], &[VReg(0), VReg(15), VReg(4095), VReg(15)][..]] {
                let actual = DistanceMap::try_branch_join(left, right, phi, &[]).unwrap();
                let reverse = DistanceMap::try_branch_join(right, left, &[], phi).unwrap();
                let mut expected = std::collections::BTreeMap::new();
                for (&key, distance) in left.iter().chain(right.iter()) {
                    expected
                        .entry(key)
                        .and_modify(|value: &mut NextUseDistance| *value = (*value).min(distance))
                        .or_insert(distance);
                }
                for &key in phi {
                    expected.insert(key, NextUseDistance::local(0));
                }
                for row in [&actual, &reverse] {
                    assert_eq!(row.len(), expected.len());
                    assert_eq!(
                        row.iter()
                            .map(|(&key, value)| (key, value))
                            .collect::<std::collections::BTreeMap<_, _>>(),
                        expected
                    );
                }
            }
        }
    }
    assert!(DistanceMap::try_branch_join(&base, &DistanceMap::default(), &[], &[]).is_none());
    assert!(
        DistanceMap::try_branch_join(&base, &base, &(0..33).map(VReg).collect::<Vec<_>>(), &[])
            .is_none()
    );
    let mut independent = DistanceMap::default();
    for (&key, distance) in &base {
        independent.insert(key, distance);
    }
    independent.freeze(&pool);
    assert_eq!(base, independent);
    assert!(DistanceMap::try_branch_join(&base, &independent, &[], &[]).is_none());
}

#[test]
fn cached_key_bounds_preserve_invalid_value_checks() {
    let pool = (0..512).map(VReg).collect::<Arc<[_]>>();
    let mut packed = DistanceMap::default();
    for value in 0..256 {
        packed.insert(VReg(value * 2), NextUseDistance::local(1));
    }
    let mut frozen = packed.clone();
    frozen.freeze(&pool);
    assert!(matches!(frozen, DistanceMap::Frozen(_)));
    let relative = DistanceMap::try_block_entry(
        &frozen,
        1,
        &[VReg(510)].into_iter().collect(),
        &[(VReg(511), 0)],
    )
    .unwrap();
    let removed =
        DistanceMap::try_block_entry(&frozen, 1, &[VReg(510)].into_iter().collect(), &[]).unwrap();
    let mut malformed = packed.clone();
    malformed.insert(VReg(512), NextUseDistance::local(0));
    malformed.freeze(&pool);
    assert!(matches!(malformed, DistanceMap::Packed(_)));
    let compact = DistanceMap::Compact(packed.iter().map(|(&key, _)| (key, [0, 1])).collect());
    let wide = DistanceMap::Wide(packed.iter().map(|(&key, value)| (key, value)).collect());
    for row in [
        packed,
        frozen,
        relative,
        removed,
        malformed,
        compact,
        wide,
        DistanceMap::default(),
    ] {
        for limit in [0, 1, 256, 509, 510, 511, 512, 513, u32::MAX] {
            assert_eq!(
                row.first_out_of_range(limit),
                row.keys().copied().find(|value| value.0 >= limit)
            );
        }
    }
}
