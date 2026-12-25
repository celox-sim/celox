//! Opaque layout-independent signal handles ([`SignalRef`]) backed by a dense
//! [`SignalTable`] mapping each handle to the active backend's physical
//! [`SignalSlot`].

use fxhash::FxHashMap as HashMap;

use crate::{AbsoluteAddr, SignalArrayLayout, backend::SimBackend};

/// Physical storage descriptor of a signal within one backend's active memory
/// layout.
///
/// Backends, [`crate::timing::StateView`], and the timed scheduler operate
/// directly on [`SignalSlot`] for zero-indirection access to the active memory
/// image. External callers instead hold an opaque [`SignalRef`] resolved
/// through [`SignalTable`], so tier promotions and layout compaction can
/// relocate storage without invalidating user handles.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct SignalSlot {
    pub offset: usize,
    pub width: usize,
    pub is_4state: bool,
    pub array_layout: Option<SignalArrayLayout>,
}

/// Opaque, layout-independent handle to a signal in a simulator.
///
/// Unlike [`SignalSlot`], a [`SignalRef`] is a 4-byte index into a simulator's
/// [`SignalTable`] and remains valid across tiered promotions, storage
/// compaction, and speculative two-state deoptimization.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[repr(transparent)]
pub struct SignalRef(u32);

impl SignalRef {
    #[inline]
    pub const fn from_index(index: u32) -> Self {
        Self(index)
    }

    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Per-entry metadata stored alongside a physical [`SignalSlot`] in a
/// [`SignalTable`].
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Hash, serde::Serialize, serde::Deserialize,
)]
#[repr(transparent)]
pub struct SignalSlotFlags(u8);

impl SignalSlotFlags {
    pub const EMPTY: Self = Self(0);
    /// The logical signal is four-state, but the active specialized layout
    /// stores only a single value plane under the invariant `mask == 0`.
    /// Writing a non-zero mask from the host triggers deoptimization before
    /// the write completes.
    pub const SPECULATIVE_2S: Self = Self(1 << 0);

    #[inline]
    pub const fn is_speculative_2s(self) -> bool {
        (self.0 & Self::SPECULATIVE_2S.0) != 0
    }

    #[inline]
    pub const fn with_speculative_2s(self, enabled: bool) -> Self {
        if enabled {
            Self(self.0 | Self::SPECULATIVE_2S.0)
        } else {
            Self(self.0 & !Self::SPECULATIVE_2S.0)
        }
    }
}

/// Active physical binding of one [`SignalRef`] inside a [`SignalTable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedSignal {
    pub slot: SignalSlot,
    pub flags: SignalSlotFlags,
}

/// Dense lookup table mapping layout-independent [`SignalRef`] handles to the
/// active backend's physical [`SignalSlot`]s.
///
/// Built once from the simulator's design addresses so lookups take `&self`
/// without interior mutability, and rebound explicitly when a tiered backend
/// changes its [`crate::MemoryLayout`].
#[derive(Debug, Clone, Default)]
pub struct SignalTable {
    slots: Vec<ResolvedSignal>,
    addrs: Vec<Option<AbsoluteAddr>>,
    by_addr: HashMap<AbsoluteAddr, SignalRef>,
    epoch: u64,
}

impl SignalTable {
    fn push_addr<B: SimBackend>(&mut self, backend: &B, addr: AbsoluteAddr) {
        let layout = backend.layout();
        if !layout.offsets.contains_key(&addr) || self.by_addr.contains_key(&addr) {
            return;
        }
        let id = SignalRef(u32::try_from(self.slots.len()).expect("signal count exceeds u32"));
        let slot = backend.resolve_signal(&addr);
        let flags =
            SignalSlotFlags::EMPTY.with_speculative_2s(backend.is_speculative_two_state(&addr));
        self.slots.push(ResolvedSignal { slot, flags });
        self.addrs.push(Some(addr));
        self.by_addr.insert(addr, id);
    }

    /// Build a table covering `addrs` (plus any additional addresses present in
    /// `backend.layout().offsets`) resolved against `backend`.
    pub fn from_backend<B: SimBackend>(
        backend: &B,
        addrs: impl IntoIterator<Item = AbsoluteAddr>,
    ) -> Self {
        let layout = backend.layout();
        let mut table = Self {
            slots: Vec::with_capacity(layout.offsets.len()),
            addrs: Vec::with_capacity(layout.offsets.len()),
            by_addr: HashMap::default(),
            epoch: backend.layout_epoch(),
        };
        table.by_addr.reserve(layout.offsets.len());

        for addr in addrs {
            table.push_addr(backend, addr);
        }
        if table.by_addr.len() < layout.offsets.len() {
            let mut extra: Vec<AbsoluteAddr> = layout
                .offsets
                .keys()
                .copied()
                .filter(|addr| !table.by_addr.contains_key(addr))
                .collect();
            extra.sort_unstable();
            for addr in extra {
                table.push_addr(backend, addr);
            }
        }
        table
    }

    #[inline]
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    #[inline]
    pub fn lookup(&self, addr: &AbsoluteAddr) -> Option<SignalRef> {
        self.by_addr.get(addr).copied()
    }

    #[inline]
    pub fn resolve(&self, signal: SignalRef) -> ResolvedSignal {
        self.slots[signal.index()]
    }

    #[inline]
    pub fn slot(&self, signal: SignalRef) -> SignalSlot {
        self.slots[signal.index()].slot
    }

    #[inline]
    pub fn addr(&self, signal: SignalRef) -> Option<AbsoluteAddr> {
        self.addrs[signal.index()]
    }

    /// Refresh every physical [`SignalSlot`] and [`SignalSlotFlags`] after the
    /// backend switched layouts for the same [`AbsoluteAddr`] space (e.g.
    /// Tier 1 <-> Tier 2 speculative two-state promotion/deopt).
    pub fn rebind_same_program<B: SimBackend>(&mut self, backend: &B) {
        let layout = backend.layout();
        for (slot_entry, addr_entry) in self.slots.iter_mut().zip(self.addrs.iter()) {
            if let Some(addr) = addr_entry
                && layout.offsets.contains_key(addr)
            {
                slot_entry.slot = backend.resolve_signal(addr);
                slot_entry.flags = SignalSlotFlags::EMPTY
                    .with_speculative_2s(backend.is_speculative_two_state(addr));
            }
        }
        self.epoch = backend.layout_epoch();
    }

    /// Rebind existing [`SignalRef`] handles across a promotion whose target
    /// program assigned new [`AbsoluteAddr`]s (e.g. `direct` -> whole-image
    /// `native`).
    ///
    /// Every handle previously issued for an `old_addr` listed in `addr_map`
    /// keeps its numeric [`SignalRef`] ID while pointing at the new backend's
    /// `new_addr` physical slot. Any `next_addrs` without an existing handle
    /// receive fresh [`SignalRef`] IDs.
    pub fn rebind_transferred<B: SimBackend>(
        &mut self,
        addr_map: &[(AbsoluteAddr, AbsoluteAddr)],
        next_addrs: impl IntoIterator<Item = AbsoluteAddr>,
        backend: &B,
    ) {
        let layout = backend.layout();
        let mut old_to_new: HashMap<AbsoluteAddr, AbsoluteAddr> = HashMap::default();
        old_to_new.reserve(addr_map.len());
        for &(old_addr, new_addr) in addr_map {
            old_to_new.entry(old_addr).or_insert(new_addr);
        }

        self.by_addr.clear();
        for (index, (slot_entry, addr_entry)) in
            self.slots.iter_mut().zip(self.addrs.iter_mut()).enumerate()
        {
            let id = SignalRef(index as u32);
            if let Some(old_addr) = *addr_entry
                && let Some(&new_addr) = old_to_new.get(&old_addr)
                && layout.offsets.contains_key(&new_addr)
            {
                *addr_entry = Some(new_addr);
                slot_entry.slot = backend.resolve_signal(&new_addr);
                slot_entry.flags = SignalSlotFlags::EMPTY
                    .with_speculative_2s(backend.is_speculative_two_state(&new_addr));
                self.by_addr.entry(new_addr).or_insert(id);
            } else {
                *addr_entry = None;
            }
        }

        // Also register reverse mappings when multiple old addresses share a
        // new canonical address, and allocate fresh handles for new addresses.
        for addr in next_addrs {
            self.push_addr(backend, addr);
        }
        if self.by_addr.len() < layout.offsets.len() {
            let mut extra: Vec<AbsoluteAddr> = layout
                .offsets
                .keys()
                .copied()
                .filter(|addr| !self.by_addr.contains_key(addr))
                .collect();
            extra.sort_unstable();
            for addr in extra {
                self.push_addr(backend, addr);
            }
        }
        self.epoch = backend.layout_epoch();
    }

    /// Snapshot the current physical slots for O(1) restoration on deopt.
    pub fn snapshot_slots(&self) -> Vec<ResolvedSignal> {
        self.slots.clone()
    }

    /// Restore a previously snapshotted slot table in O(1) time.
    pub fn restore_slots(&mut self, slots: Vec<ResolvedSignal>, epoch: u64) {
        debug_assert_eq!(slots.len(), self.slots.len());
        self.slots = slots;
        self.epoch = epoch;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_ref_is_four_bytes_and_flags_roundtrip() {
        assert_eq!(std::mem::size_of::<SignalRef>(), 4);
        let flags = SignalSlotFlags::EMPTY;
        assert!(!flags.is_speculative_2s());
        let spec = flags.with_speculative_2s(true);
        assert!(spec.is_speculative_2s());
        assert!(!spec.with_speculative_2s(false).is_speculative_2s());
    }
}
