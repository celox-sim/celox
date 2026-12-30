//! Paged integer associative map and single-entry lookup slot for `celox-heap`.
//!
//! Hardware testbenches routinely model main memory as a SystemVerilog
//! associative array (`bit [7:0] mem[bit [31:0]]`). Storing integer-keyed
//! associative arrays in 64-entry reference-counted pages inside a persistent
//! hash array mapped trie (`imbl::GenericHashMap` with `FxBuildHasher`) paired
//! with an ordered persistent page index (`imbl::OrdSet`) gives O(1) point
//! reads/writes, O(1) structural sharing on clones/snapshots, and O(log P)
//! ordered traversal (`first`/`last`/`next`/`prev`).

use fxhash::FxBuildHasher;
use imbl::{GenericHashMap, OrdMap, OrdSet};
use serde::de::{SeqAccess, Visitor};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::hash::{Hash, Hasher};
use std::ops::Bound;
use std::sync::Arc;

use super::{Element, Key, mix};
use crate::Handle;

const PAGE_SHIFT: u32 = 6;
const PAGE_SIZE: usize = 1 << PAGE_SHIFT;
const PAGE_MASK: u64 = (PAGE_SIZE as u64) - 1;

const ZERO_ELEMENT: Element = Element { value: 0, mask: 0 };

#[derive(Clone, Debug, PartialEq, Eq)]
struct IntPage {
    present: u64,
    elements: [Element; PAGE_SIZE],
}

impl IntPage {
    fn empty() -> Self {
        Self {
            present: 0,
            elements: [ZERO_ELEMENT; PAGE_SIZE],
        }
    }

    fn page_hash(&self) -> u64 {
        let mut h = mix(self.present ^ 0x517c_c1b7_2722_0a95);
        let mut bits = self.present;
        while bits != 0 {
            let slot = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            let elem = self.elements[slot];
            h = mix(h ^ mix(elem.value ^ mix(elem.mask ^ (slot as u64))));
        }
        h
    }
}

type PageMap = GenericHashMap<u64, Arc<IntPage>, FxBuildHasher, imbl::shared_ptr::DefaultSharedPtr>;

/// Paged sparse map for integer-keyed associative arrays.
///
/// Invariant: every page in `pages` has `present != 0`, every unset slot holds
/// `ZERO_ELEMENT`, and `order` contains the exact set of live page indices in
/// `pages`. Storing pages in a persistent HAMT (`GenericHashMap`) plus a
/// persistent ordered index (`OrdSet`) keeps `Clone` O(1) with full structural
/// sharing while giving O(1) point lookups and O(log P) ordered traversal.
#[derive(Clone, Debug, Default)]
pub(crate) struct IntMap {
    pages: PageMap,
    order: OrdSet<u64>,
    len: usize,
}

impl IntMap {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(crate) fn get_int(&self, key: u64) -> Option<&Element> {
        let page = self.pages.get(&(key >> PAGE_SHIFT))?;
        let slot = (key & PAGE_MASK) as usize;
        if (page.present >> slot) & 1 == 0 {
            return None;
        }
        Some(&page.elements[slot])
    }

    #[inline]
    pub(crate) fn contains_int(&self, key: u64) -> bool {
        self.pages
            .get(&(key >> PAGE_SHIFT))
            .is_some_and(|page| ((page.present >> (key & PAGE_MASK)) & 1) != 0)
    }

    #[inline]
    pub(crate) fn get_int_mut(&mut self, key: u64) -> Option<&mut Element> {
        let entry = self.pages.get_mut(&(key >> PAGE_SHIFT))?;
        let slot = (key & PAGE_MASK) as usize;
        if (entry.present >> slot) & 1 == 0 {
            return None;
        }
        Some(&mut Arc::make_mut(entry).elements[slot])
    }

    /// Insert `(key, value)` only if it differs from the currently stored
    /// entry. Returns `Ok(prev)` when modified, or `Err(())` when `key` was
    /// already present with an identical `Element` (avoiding page-table and
    /// `IntPage` clones on no-op stores).
    #[inline]
    pub(crate) fn insert_int_if_changed(
        &mut self,
        key: u64,
        value: Element,
    ) -> Result<Option<Element>, ()> {
        let page_idx = key >> PAGE_SHIFT;
        let slot = (key & PAGE_MASK) as usize;
        let bit = 1u64 << slot;
        if let Some(page) = self.pages.get(&page_idx)
            && (page.present & bit) != 0
            && page.elements[slot] == value
        {
            return Err(());
        }
        if let Some(entry) = self.pages.get_mut(&page_idx) {
            let page = Arc::make_mut(entry);
            let existed = (page.present & bit) != 0;
            let prev = existed.then_some(page.elements[slot]);
            page.present |= bit;
            page.elements[slot] = value;
            if !existed {
                self.len += 1;
            }
            return Ok(prev);
        }
        let mut page = IntPage::empty();
        page.present = bit;
        page.elements[slot] = value;
        self.pages.insert(page_idx, Arc::new(page));
        self.order.insert(page_idx);
        self.len += 1;
        Ok(None)
    }

    #[inline]
    pub(crate) fn insert_int(&mut self, key: u64, value: Element) -> Option<Element> {
        let page_idx = key >> PAGE_SHIFT;
        let slot = (key & PAGE_MASK) as usize;
        let bit = 1u64 << slot;
        if let Some(entry) = self.pages.get_mut(&page_idx) {
            let page = Arc::make_mut(entry);
            let existed = (page.present & bit) != 0;
            let prev = existed.then_some(page.elements[slot]);
            page.present |= bit;
            page.elements[slot] = value;
            if !existed {
                self.len += 1;
            }
            return prev;
        }
        let mut page = IntPage::empty();
        page.present = bit;
        page.elements[slot] = value;
        self.pages.insert(page_idx, Arc::new(page));
        self.order.insert(page_idx);
        self.len += 1;
        None
    }

    #[inline]
    pub(crate) fn remove_int(&mut self, key: u64) -> Option<Element> {
        let page_idx = key >> PAGE_SHIFT;
        let slot = (key & PAGE_MASK) as usize;
        let bit = 1u64 << slot;
        let page = self.pages.get(&page_idx)?;
        if (page.present & bit) == 0 {
            return None;
        }
        let prev = page.elements[slot];
        if page.present == bit {
            self.pages.remove(&page_idx);
            self.order.remove(&page_idx);
            self.len -= 1;
            return Some(prev);
        }
        let entry = self.pages.get_mut(&page_idx)?;
        let page = Arc::make_mut(entry);
        page.present &= !bit;
        page.elements[slot] = ZERO_ELEMENT;
        self.len -= 1;
        Some(prev)
    }

    pub(crate) fn first_int(&self) -> Option<u64> {
        let &page_idx = self.order.get_min()?;
        let page = &self.pages[&page_idx];
        Some((page_idx << PAGE_SHIFT) | u64::from(page.present.trailing_zeros()))
    }

    pub(crate) fn last_int(&self) -> Option<u64> {
        let &page_idx = self.order.get_max()?;
        let page = &self.pages[&page_idx];
        Some((page_idx << PAGE_SHIFT) | u64::from(63 - page.present.leading_zeros()))
    }

    pub(crate) fn next_int(&self, key: u64) -> Option<u64> {
        let page_idx = key >> PAGE_SHIFT;
        let slot = (key & PAGE_MASK) as u32;
        if slot < 63
            && let Some(page) = self.pages.get(&page_idx)
        {
            let above = page.present & (!0u64 << (slot + 1));
            if above != 0 {
                return Some((page_idx << PAGE_SHIFT) | u64::from(above.trailing_zeros()));
            }
        }
        let &next_page = self
            .order
            .range((Bound::Excluded(page_idx), Bound::Unbounded))
            .next()?;
        let page = &self.pages[&next_page];
        Some((next_page << PAGE_SHIFT) | u64::from(page.present.trailing_zeros()))
    }

    pub(crate) fn prev_int(&self, key: u64) -> Option<u64> {
        let page_idx = key >> PAGE_SHIFT;
        let slot = (key & PAGE_MASK) as u32;
        if slot > 0
            && let Some(page) = self.pages.get(&page_idx)
        {
            let below = page.present & ((1u64 << slot) - 1);
            if below != 0 {
                return Some((page_idx << PAGE_SHIFT) | u64::from(63 - below.leading_zeros()));
            }
        }
        let &prev_page = self
            .order
            .range((Bound::Unbounded, Bound::Excluded(page_idx)))
            .next_back()?;
        let page = &self.pages[&prev_page];
        Some((prev_page << PAGE_SHIFT) | u64::from(63 - page.present.leading_zeros()))
    }

    pub(crate) fn iter_int(&self) -> IntMapIter<'_> {
        let mut order = self.order.iter();
        let current = order.next().map(|&idx| {
            let page = &*self.pages[&idx];
            (idx, page, page.present)
        });
        IntMapIter {
            pages: &self.pages,
            order,
            current,
        }
    }

    pub(crate) fn range_int(&self, lo: u64, hi: u64) -> Vec<(u64, &Element)> {
        if lo > hi || self.pages.is_empty() {
            return Vec::new();
        }
        let lo_page = lo >> PAGE_SHIFT;
        let hi_page = hi >> PAGE_SHIFT;
        let mut out = Vec::new();
        for &page_idx in self.order.range(lo_page..=hi_page) {
            let page = &self.pages[&page_idx];
            let mut bits = page.present;
            if page_idx == lo_page {
                let lo_slot = (lo & PAGE_MASK) as u32;
                bits &= !0u64 << lo_slot;
            }
            if page_idx == hi_page {
                let hi_slot = (hi & PAGE_MASK) as u32;
                bits &= if hi_slot == 63 {
                    u64::MAX
                } else {
                    (1u64 << (hi_slot + 1)) - 1
                };
            }
            while bits != 0 {
                let slot = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                out.push((
                    (page_idx << PAGE_SHIFT) | (slot as u64),
                    &page.elements[slot],
                ));
            }
        }
        out
    }

    pub(crate) fn map_elements(&self, mut f: impl FnMut(u64, Element) -> Element) -> Self {
        let mut out = Self::new();
        for (k, &elem) in self.iter_int() {
            out.insert_int(k, f(k, elem));
        }
        out
    }
}

impl PartialEq for IntMap {
    fn eq(&self, other: &Self) -> bool {
        if self.len != other.len || self.pages.len() != other.pages.len() {
            return false;
        }
        if GenericHashMap::ptr_eq(&self.pages, &other.pages) {
            return true;
        }
        self.pages.iter().all(|(idx, left)| {
            other
                .pages
                .get(idx)
                .is_some_and(|right| Arc::ptr_eq(left, right) || left == right)
        })
    }
}

impl Eq for IntMap {}

impl Hash for IntMap {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.len.hash(state);
        let mut acc = 0u64;
        for (&idx, page) in &self.pages {
            acc = acc.wrapping_add(mix(idx ^ page.page_hash()));
        }
        acc.hash(state);
    }
}

impl Serialize for IntMap {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.len))?;
        for (k, &elem) in self.iter_int() {
            seq.serialize_element(&(k, elem))?;
        }
        seq.end()
    }
}

impl<'de> Deserialize<'de> for IntMap {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct IntMapVisitor;
        impl<'de> Visitor<'de> for IntMapVisitor {
            type Value = IntMap;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a sequence of (u64, Element) entries")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<IntMap, A::Error> {
                let mut map = IntMap::new();
                while let Some((k, elem)) = seq.next_element::<(u64, Element)>()? {
                    map.insert_int(k, elem);
                }
                Ok(map)
            }
        }
        deserializer.deserialize_seq(IntMapVisitor)
    }
}

pub(crate) struct IntMapIter<'a> {
    pages: &'a PageMap,
    order: imbl::ordset::Iter<'a, u64, imbl::shared_ptr::DefaultSharedPtr>,
    current: Option<(u64, &'a IntPage, u64)>,
}

impl<'a> Iterator for IntMapIter<'a> {
    type Item = (u64, &'a Element);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let (page_idx, page, bits) = match self.current.as_mut() {
            Some(cur) if cur.2 != 0 => cur,
            _ => {
                let &next_idx = self.order.next()?;
                let next_page = &*self.pages[&next_idx];
                self.current = Some((next_idx, next_page, next_page.present));
                self.current.as_mut()?
            }
        };
        let slot = bits.trailing_zeros() as usize;
        *bits &= *bits - 1;
        Some((
            (*page_idx << PAGE_SHIFT) | (slot as u64),
            &page.elements[slot],
        ))
    }
}

/// Associative array storage: paged persistent ordered map for integer keys,
/// persistent ordered map for string/wildcard keys.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) enum AssocMap {
    Int(IntMap),
    Generic(OrdMap<Key, Element>),
}

impl AssocMap {
    pub(crate) fn new(string_keys: bool) -> Self {
        if string_keys {
            Self::Generic(OrdMap::new())
        } else {
            Self::Int(IntMap::new())
        }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Int(m) => m.len(),
            Self::Generic(m) => m.len(),
        }
    }

    #[inline]
    pub(crate) fn contains_key(&self, key: &Key) -> bool {
        match (self, key) {
            (Self::Int(m), Key::Integer(k)) => m.contains_int(*k),
            (Self::Int(_), Key::String(_)) => false,
            (Self::Generic(m), _) => m.contains_key(key),
        }
    }

    #[inline]
    pub(crate) fn get(&self, key: &Key) -> Option<&Element> {
        match (self, key) {
            (Self::Int(m), Key::Integer(k)) => m.get_int(*k),
            (Self::Int(_), Key::String(_)) => None,
            (Self::Generic(m), _) => m.get(key),
        }
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, key: &Key) -> Option<&mut Element> {
        match (self, key) {
            (Self::Int(m), Key::Integer(k)) => m.get_int_mut(*k),
            (Self::Int(_), Key::String(_)) => None,
            (Self::Generic(m), _) => m.get_mut(key),
        }
    }

    #[inline]
    pub(crate) fn insert(&mut self, key: Key, value: Element) -> Option<Element> {
        match (self, key) {
            (Self::Int(m), Key::Integer(k)) => m.insert_int(k, value),
            (this @ Self::Int(_), key @ Key::String(_)) => {
                let Self::Int(m) = std::mem::replace(this, Self::Generic(OrdMap::new())) else {
                    unreachable!()
                };
                let mut generic: OrdMap<Key, Element> =
                    m.iter_int().map(|(k, &v)| (Key::Integer(k), v)).collect();
                let prev = generic.insert(key, value);
                *this = Self::Generic(generic);
                prev
            }
            (Self::Generic(m), key) => m.insert(key, value),
        }
    }

    #[inline]
    pub(crate) fn remove(&mut self, key: &Key) -> Option<Element> {
        match (self, key) {
            (Self::Int(m), Key::Integer(k)) => m.remove_int(*k),
            (Self::Int(_), Key::String(_)) => None,
            (Self::Generic(m), _) => m.remove(key),
        }
    }

    pub(crate) fn iter(&self) -> AssocIter<'_> {
        match self {
            Self::Int(m) => AssocIter::Int(m.iter_int()),
            Self::Generic(m) => AssocIter::Generic(m.iter()),
        }
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = Key> + '_ {
        self.iter().map(|(k, _)| k)
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &Element> + '_ {
        self.iter().map(|(_, v)| v)
    }

    pub(crate) fn first_key(&self) -> Option<Key> {
        match self {
            Self::Int(m) => m.first_int().map(Key::Integer),
            Self::Generic(m) => m.iter().next().map(|(k, _)| k.clone()),
        }
    }

    pub(crate) fn last_key(&self) -> Option<Key> {
        match self {
            Self::Int(m) => m.last_int().map(Key::Integer),
            Self::Generic(m) => m.iter().next_back().map(|(k, _)| k.clone()),
        }
    }

    pub(crate) fn next_key(&self, key: &Key) -> Option<Key> {
        match (self, key) {
            (Self::Int(m), Key::Integer(k)) => m.next_int(*k).map(Key::Integer),
            (Self::Int(_), Key::String(_)) => None,
            (Self::Generic(m), _) => m
                .range((
                    std::ops::Bound::Excluded(key.clone()),
                    std::ops::Bound::Unbounded,
                ))
                .next()
                .map(|(k, _)| k.clone()),
        }
    }

    pub(crate) fn prev_key(&self, key: &Key) -> Option<Key> {
        match (self, key) {
            (Self::Int(m), Key::Integer(k)) => m.prev_int(*k).map(Key::Integer),
            (Self::Int(_), Key::String(_)) => None,
            (Self::Generic(m), _) => m
                .range((
                    std::ops::Bound::Unbounded,
                    std::ops::Bound::Excluded(key.clone()),
                ))
                .next_back()
                .map(|(k, _)| k.clone()),
        }
    }

    pub(crate) fn map_elements(&self, mut f: impl FnMut(&Key, Element) -> Element) -> Self {
        match self {
            Self::Int(m) => Self::Int(m.map_elements(|k, e| f(&Key::Integer(k), e))),
            Self::Generic(m) => {
                Self::Generic(m.iter().map(|(k, &e)| (k.clone(), f(k, e))).collect())
            }
        }
    }

    pub(crate) fn range_integers(&self, lo: u64, hi: u64) -> Vec<(u64, &Element)> {
        match self {
            Self::Int(m) => m.range_int(lo, hi),
            Self::Generic(m) => m
                .range(Key::Integer(lo)..=Key::Integer(hi))
                .filter_map(|(k, v)| match k {
                    Key::Integer(k) => Some((*k, v)),
                    Key::String(_) => None,
                })
                .collect(),
        }
    }
}

pub(crate) enum AssocIter<'a> {
    Int(IntMapIter<'a>),
    Generic(imbl::ordmap::Iter<'a, Key, Element, imbl::shared_ptr::DefaultSharedPtr>),
}

impl<'a> Iterator for AssocIter<'a> {
    type Item = (Key, &'a Element);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Int(it) => it.next().map(|(k, v)| (Key::Integer(k), v)),
            Self::Generic(it) => it.next().map(|(k, v)| (k.clone(), v)),
        }
    }
}

/// Inline single-handle slot for `Heap::container_lookup`, avoiding a heap
/// `Vec` allocation for the 99.9%+ of digest buckets with one handle.
#[derive(Clone, Debug)]
pub(crate) enum LookupSlot {
    One(Handle),
    Many(Vec<Handle>),
}

impl LookupSlot {
    #[inline]
    pub(crate) fn as_slice(&self) -> &[Handle] {
        match self {
            Self::One(h) => std::slice::from_ref(h),
            Self::Many(v) => v.as_slice(),
        }
    }

    #[inline]
    pub(crate) fn push(&mut self, handle: Handle) {
        match self {
            Self::One(existing) => {
                if *existing != handle {
                    *self = Self::Many(vec![*existing, handle]);
                }
            }
            Self::Many(v) => {
                if !v.contains(&handle) {
                    v.push(handle);
                }
            }
        }
    }

    #[inline]
    pub(crate) fn retain_live(&mut self, mut keep: impl FnMut(Handle) -> bool) -> bool {
        match self {
            Self::One(h) => keep(*h),
            Self::Many(v) => {
                v.retain(|&h| keep(h));
                match v.len() {
                    0 => false,
                    1 => {
                        *self = Self::One(v[0]);
                        true
                    }
                    _ => true,
                }
            }
        }
    }
}

/// Metadata saved by `SET` so an immediately following `SET_MASK(..., 0)` can
/// skip re-traversing the container and recomputing its digest.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LastSet {
    pub(crate) handle: Handle,
    pub(crate) source: Handle,
    pub(crate) index: u64,
    pub(crate) written: Element,
    pub(crate) len: usize,
    pub(crate) key_digest: Option<u64>,
}

/// Tracks container handles created by `SET` or `INSERT` that have not yet
/// been finalized by `SET_MASK`. In normal execution at most one handle is
/// unfinished at a time, so the inline `one` slot avoids hashing and allocation.
#[derive(Clone, Debug, Default)]
pub(crate) struct UnfinishedSet {
    one: Option<Handle>,
    more: crate::HashSet<Handle>,
}

impl UnfinishedSet {
    #[inline]
    pub(crate) fn mark(&mut self, handle: Handle) {
        match self.one {
            None => self.one = Some(handle),
            Some(existing) if existing == handle => {}
            Some(_) => {
                self.more.insert(handle);
            }
        }
    }

    #[inline]
    pub(crate) fn finish(&mut self, handle: Handle) {
        if self.one == Some(handle) {
            self.one = None;
        } else if !self.more.is_empty() {
            self.more.remove(&handle);
        }
    }

    #[inline]
    pub(crate) fn contains(&self, handle: Handle) -> bool {
        self.one == Some(handle) || (!self.more.is_empty() && self.more.contains(&handle))
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(Handle) -> bool) {
        if let Some(h) = self.one
            && !keep(h)
        {
            self.one = None;
        }
        if !self.more.is_empty() {
            self.more.retain(|&h| keep(h));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_page_ordered_traversal_and_removal() {
        let mut map = IntMap::new();
        let count = 4096u64;
        for i in 0..count {
            let key = i * 64 + (i % 64);
            map.insert_int(
                key,
                Element {
                    value: key,
                    mask: 0,
                },
            );
        }
        assert_eq!(map.len(), count as usize);
        assert_eq!(map.first_int(), Some(0));
        assert_eq!(map.last_int(), Some((count - 1) * 64 + ((count - 1) % 64)));

        // Forward traversal via next_int visits every key in order.
        let mut cur = map.first_int();
        let mut seen = 0u64;
        while let Some(k) = cur {
            assert_eq!(k, seen * 64 + (seen % 64));
            seen += 1;
            cur = map.next_int(k);
        }
        assert_eq!(seen, count);

        // Reverse traversal via prev_int visits every key in reverse order.
        let mut cur = map.last_int();
        let mut rem = count;
        while let Some(k) = cur {
            rem -= 1;
            assert_eq!(k, rem * 64 + (rem % 64));
            cur = map.prev_int(k);
        }
        assert_eq!(rem, 0);

        // Boundary and missing-page queries.
        assert_eq!(map.prev_int(0), None);
        assert_eq!(map.next_int(u64::MAX), None);
        assert_eq!(map.next_int(1), Some(65));
        assert_eq!(map.prev_int(65), Some(0));

        // Removing all odd pages keeps page structure synchronized.
        for i in (1..count).step_by(2) {
            let key = i * 64 + (i % 64);
            assert!(map.remove_int(key).is_some());
        }
        assert_eq!(map.pages.len(), (count / 2) as usize);
        assert_eq!(map.next_int(0), Some(130));
        assert_eq!(map.prev_int(130), Some(0));
        assert_eq!(
            map.range_int(0, 260)
                .into_iter()
                .map(|(k, _)| k)
                .collect::<Vec<_>>(),
            vec![0, 130, 260]
        );
        let iter_keys: Vec<u64> = map.iter_int().map(|(k, _)| k).collect();
        assert_eq!(iter_keys.len(), (count / 2) as usize);
        assert_eq!(iter_keys[0], 0);
        assert_eq!(iter_keys[1], 130);

        // insert_int_if_changed also preserves ordered traversal on new pages.
        let fresh_key = count * 64 + 7;
        let elem = Element { value: 99, mask: 0 };
        assert_eq!(map.insert_int_if_changed(fresh_key, elem), Ok(None));
        assert_eq!(map.insert_int_if_changed(fresh_key, elem), Err(()));
        assert_eq!(map.last_int(), Some(fresh_key));
    }

    #[test]
    fn page_table_clone_preserves_structural_sharing() {
        let mut map = IntMap::new();
        let count = 4096u64;
        for i in 0..count {
            map.insert_int(
                i * 64,
                Element {
                    value: i + 1,
                    mask: 0,
                },
            );
        }
        let cloned = map.clone();
        assert!(GenericHashMap::ptr_eq(&map.pages, &cloned.pages));
        assert!(OrdSet::ptr_eq(&map.order, &cloned.order));
        assert_eq!(Arc::strong_count(map.pages.get(&0).unwrap()), 1);

        // Removing every sparse entry via clone-then-remove shares untouched
        // subtrees instead of copying the full page table each step.
        let mut cur = map;
        for i in 0..count {
            let mut next = cur.clone();
            assert_eq!(
                next.remove_int(i * 64),
                Some(Element {
                    value: i + 1,
                    mask: 0
                })
            );
            cur = next;
        }
        assert_eq!(cur.len(), 0);
        assert_eq!(cloned.len(), count as usize);
    }
}
