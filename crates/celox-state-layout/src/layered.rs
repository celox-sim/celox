//! A map that the clones of a [`crate::MemoryLayout`] share.

use fxhash::FxHashMap as HashMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::hash::Hash;
use std::sync::Arc;

/// A map whose entries the clones of the layout holding it share, behind an
/// `Arc`, with the entries a clone adds to it apart, in an overlay of its
/// own: a clone costs a reference count and an empty overlay, whatever the
/// map's size.
///
/// A unit compile places its frame slots in a clone of the program's layout
/// and removes them after: those go to the overlay, the shared entries stay
/// as they are. A lookup without an overlay, as every one outside such a
/// compile, reads the shared entries after one test.
///
/// Changes go to the shared entries while no clone shares them, to the
/// overlay otherwise. Removing a shared entry from a shared map copies the
/// shared entries first, so the map always holds what a plain map would.
#[derive(Debug)]
pub struct LayeredMap<K, V> {
    base: Arc<HashMap<K, V>>,
    overlay: HashMap<K, V>,
}

impl<K, V> Clone for LayeredMap<K, V>
where
    K: Clone,
    V: Clone,
{
    fn clone(&self) -> Self {
        Self {
            base: Arc::clone(&self.base),
            overlay: self.overlay.clone(),
        }
    }
}

impl<K, V> Default for LayeredMap<K, V> {
    fn default() -> Self {
        Self {
            base: Arc::default(),
            overlay: HashMap::default(),
        }
    }
}

impl<K, V> From<HashMap<K, V>> for LayeredMap<K, V> {
    fn from(map: HashMap<K, V>) -> Self {
        Self {
            base: Arc::new(map),
            overlay: HashMap::default(),
        }
    }
}

impl<K, V> LayeredMap<K, V> {
    /// The entries the shared and the own tables have room for.
    pub fn capacity(&self) -> usize {
        self.base.capacity() + self.overlay.capacity()
    }
}

impl<K: Eq + Hash, V> LayeredMap<K, V> {
    pub fn get(&self, key: &K) -> Option<&V> {
        if self.overlay.is_empty() {
            return self.base.get(key);
        }
        self.overlay.get(key).or_else(|| self.base.get(key))
    }

    pub fn contains_key(&self, key: &K) -> bool {
        if self.overlay.is_empty() {
            return self.base.contains_key(key);
        }
        self.overlay.contains_key(key) || self.base.contains_key(key)
    }

    /// The number of keys, those of the overlay that shadow shared entries
    /// counted once.
    pub fn len(&self) -> usize {
        if self.overlay.is_empty() {
            return self.base.len();
        }
        let shadowed = self
            .overlay
            .keys()
            .filter(|key| self.base.contains_key(key))
            .count();
        self.base.len() + self.overlay.len() - shadowed
    }

    pub fn is_empty(&self) -> bool {
        self.base.is_empty() && self.overlay.is_empty()
    }

    /// The entries, those of the overlay first, each key once.
    pub fn iter(&self) -> Iter<'_, K, V> {
        Iter {
            overlay: &self.overlay,
            in_overlay: self.overlay.iter(),
            in_base: self.base.iter(),
        }
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(key, _)| key)
    }

    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, value)| value)
    }
}

impl<K: Eq + Hash + Clone, V: Clone> LayeredMap<K, V> {
    /// Insert `value` at `key`, returning what `key` held.
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        if self.overlay.is_empty()
            && let Some(base) = Arc::get_mut(&mut self.base)
        {
            return base.insert(key, value);
        }
        let shared = self.base.get(&key).cloned();
        self.overlay.insert(key, value).or(shared)
    }

    /// Remove `key`, returning what it held.
    pub fn remove(&mut self, key: &K) -> Option<V> {
        let removed = self.overlay.remove(key);
        if !self.base.contains_key(key) {
            return removed;
        }
        let shared = Arc::make_mut(&mut self.base).remove(key);
        removed.or(shared)
    }
}

/// The entries of a [`LayeredMap`], those of its overlay first.
pub struct Iter<'a, K, V> {
    overlay: &'a HashMap<K, V>,
    in_overlay: std::collections::hash_map::Iter<'a, K, V>,
    in_base: std::collections::hash_map::Iter<'a, K, V>,
}

impl<'a, K: Eq + Hash, V> Iterator for Iter<'a, K, V> {
    type Item = (&'a K, &'a V);

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(entry) = self.in_overlay.next() {
            return Some(entry);
        }
        // The shared entries the overlay does not shadow.
        let overlay = self.overlay;
        self.in_base
            .by_ref()
            .find(|(key, _)| overlay.is_empty() || !overlay.contains_key(key))
    }
}

impl<'a, K: Eq + Hash, V> IntoIterator for &'a LayeredMap<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = Iter<'a, K, V>;

    fn into_iter(self) -> Iter<'a, K, V> {
        self.iter()
    }
}

impl<K: Eq + Hash + Clone, V: Clone> Extend<(K, V)> for LayeredMap<K, V> {
    fn extend<I: IntoIterator<Item = (K, V)>>(&mut self, entries: I) {
        for (key, value) in entries {
            self.insert(key, value);
        }
    }
}

impl<K: Eq + Hash, V> FromIterator<(K, V)> for LayeredMap<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(entries: I) -> Self {
        Self::from(entries.into_iter().collect::<HashMap<K, V>>())
    }
}

impl<K: Eq + Hash, V> std::ops::Index<&K> for LayeredMap<K, V> {
    type Output = V;

    fn index(&self, key: &K) -> &V {
        self.get(key).expect("no entry for the key")
    }
}

impl<K: Eq + Hash, V: PartialEq> PartialEq for LayeredMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .all(|(key, value)| other.get(key) == Some(value))
    }
}

impl<K: Eq + Hash, V: Eq> Eq for LayeredMap<K, V> {}

impl<K: Serialize + Eq + Hash, V: Serialize> Serialize for LayeredMap<K, V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        // With its length first, as compact formats need.
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for (key, value) in self.iter() {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

impl<'de, K, V> Deserialize<'de> for LayeredMap<K, V>
where
    K: Deserialize<'de> + Eq + Hash,
    V: Deserialize<'de>,
{
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        HashMap::deserialize(deserializer).map(Self::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clone_shares_the_entries_and_keeps_its_own_apart() {
        let mut map: LayeredMap<u32, u32> = (0..4).map(|key| (key, key * 10)).collect();
        // Unshared, a change goes to the shared entries.
        map.insert(4, 40);
        let mut clone = map.clone();
        assert!(Arc::ptr_eq(&map.base, &clone.base));
        // Shared, a change of the clone goes to its overlay.
        assert_eq!(clone.insert(9, 90), None);
        assert_eq!(clone.insert(1, 11), Some(10));
        assert!(Arc::ptr_eq(&map.base, &clone.base));
        assert_eq!(clone.get(&9), Some(&90));
        assert_eq!(clone.get(&1), Some(&11));
        assert_eq!(clone[&2], 20);
        assert_eq!(clone.len(), 6);
        assert_eq!(map.get(&9), None);
        assert_eq!(map.get(&1), Some(&10));
        assert_eq!(map.len(), 5);
        // Removing what the overlay added restores the shared view.
        assert_eq!(clone.remove(&9), Some(90));
        assert_eq!(clone.len(), 5);
        assert!(Arc::ptr_eq(&map.base, &clone.base));
        // Removing a shared entry copies the shared entries first.
        assert_eq!(clone.remove(&3), Some(30));
        assert!(!Arc::ptr_eq(&map.base, &clone.base));
        assert_eq!(clone.get(&3), None);
        assert_eq!(map.get(&3), Some(&30));
        let mut keys: Vec<_> = clone.keys().copied().collect();
        keys.sort_unstable();
        assert_eq!(keys, [0, 1, 2, 4]);
        assert_eq!(clone.get(&1), Some(&11));
    }
}
