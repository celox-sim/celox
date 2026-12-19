//! Shared module symbols with small, independently mutable scope overlays.

use std::sync::Arc;

use fxhash::FxHashMap as HashMap;

#[cfg(test)]
thread_local! {
    pub(super) static COPIED_OVERLAY_BINDINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

type Overlay<V> = HashMap<String, Option<V>>;

/// Cloning a scope shares both tables. Mutation copies only local changes when
/// another scope still shares the overlay, never the complete module table.
/// Scopes allocate their overlay on the first local edit. An entry
/// with value `None` hides a symbol in the shared table.
#[derive(Debug, Clone)]
pub(super) struct ScopedMap<V> {
    base: Arc<HashMap<String, V>>,
    overlay: Option<Arc<Overlay<V>>>,
}

impl<V> Default for ScopedMap<V> {
    fn default() -> Self {
        Self::from(HashMap::default())
    }
}

impl<V> From<HashMap<String, V>> for ScopedMap<V> {
    fn from(base: HashMap<String, V>) -> Self {
        Self::from(Arc::new(base))
    }
}

impl<V> From<Arc<HashMap<String, V>>> for ScopedMap<V> {
    fn from(base: Arc<HashMap<String, V>>) -> Self {
        Self {
            base,
            overlay: None,
        }
    }
}

impl<V> ScopedMap<V> {
    /// The shared table alone, without what the scope added or hid.
    pub fn shared(&self) -> Self {
        Self {
            base: Arc::clone(&self.base),
            overlay: None,
        }
    }

    /// Identity of an immutable snapshot, valid while a borrower retains it.
    pub fn identity(&self) -> (usize, usize) {
        (
            Arc::as_ptr(&self.base) as usize,
            self.overlay
                .as_ref()
                .map_or(0, |map| Arc::as_ptr(map) as usize),
        )
    }

    pub fn get(&self, name: &str) -> Option<&V> {
        match self.overlay.as_ref().and_then(|map| map.get(name)) {
            Some(value) => value.as_ref(),
            None => self.base.get(name),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &V)> {
        let overlay = self.overlay.as_deref();
        self.base
            .iter()
            .filter(move |(name, _)| overlay.is_none_or(|map| !map.contains_key(*name)))
            .chain(
                overlay
                    .into_iter()
                    .flatten()
                    .filter_map(|(name, value)| value.as_ref().map(|value| (name, value))),
            )
    }
}

impl<V: Clone> ScopedMap<V> {
    /// Update every visible binding, leaving shadowed entries unchanged.
    pub fn update(&mut self, mut update: impl FnMut(&mut V)) {
        if let Some(map) = &mut self.overlay {
            for value in Arc::make_mut(map).values_mut().flatten() {
                update(value);
            }
        }
        for (name, value) in Arc::make_mut(&mut self.base).iter_mut() {
            if self
                .overlay
                .as_ref()
                .is_none_or(|map| !map.contains_key(name))
            {
                update(value);
            }
        }
    }

    fn local_changes(&mut self) -> &mut Overlay<V> {
        let map = self.overlay.get_or_insert_default();
        #[cfg(test)]
        if Arc::strong_count(map) > 1 {
            COPIED_OVERLAY_BINDINGS.with(|count| count.set(count.get() + map.len()));
        }
        Arc::make_mut(map)
    }

    pub fn insert(&mut self, name: String, value: V) -> Option<V> {
        // While constructing the module, populate the base without an overlay.
        if self.overlay.is_none()
            && let Some(base) = Arc::get_mut(&mut self.base)
        {
            return base.insert(name, value);
        }
        let old = self.get(&name).cloned();
        self.local_changes().insert(name, Some(value));
        old
    }

    pub fn remove(&mut self, name: &str) -> Option<V> {
        if self.overlay.is_none()
            && let Some(base) = Arc::get_mut(&mut self.base)
        {
            return base.remove(name);
        }
        // Removing a hidden or absent binding need not copy a shared table.
        let old = self.get(name)?.clone();
        if self.base.contains_key(name) {
            self.local_changes().insert(name.to_owned(), None);
        } else {
            let map = self.local_changes();
            map.remove(name);
            if map.is_empty() {
                self.overlay = None;
            }
        }
        Some(old)
    }
}

impl<V: Clone> Extend<(String, V)> for ScopedMap<V> {
    fn extend<T: IntoIterator<Item = (String, V)>>(&mut self, iter: T) {
        for (name, value) in iter {
            self.insert(name, value);
        }
    }
}

impl<V: PartialEq> PartialEq for ScopedMap<V> {
    fn eq(&self, other: &Self) -> bool {
        // A clone shares both tables.
        if self.identity() == other.identity() {
            return true;
        }
        self.iter()
            .all(|(name, value)| other.get(name) == Some(value))
            && self.iter().count() == other.iter().count()
    }
}

impl<V: Eq> Eq for ScopedMap<V> {}

/// Signedness inference accepts both module tables and scoped overlays.
pub(super) trait Signedness {
    fn signedness(&self, name: &str) -> Option<bool>;
}

impl Signedness for HashMap<String, bool> {
    fn signedness(&self, name: &str) -> Option<bool> {
        self.get(name).copied()
    }
}

impl Signedness for ScopedMap<bool> {
    fn signedness(&self, name: &str) -> Option<bool> {
        self.get(name).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_bindings_share_the_source_table_until_shadowed() {
        let bindings = Arc::new(HashMap::from_iter([
            ("N".to_owned(), 5),
            ("M".to_owned(), 8),
        ]));
        let mut scope = ScopedMap::from(Arc::clone(&bindings));
        assert!(
            Arc::ptr_eq(&bindings, &scope.base),
            "reuse generate bindings"
        );
        assert_eq!(scope.insert("N".into(), 2), Some(5));
        assert_eq!(scope.remove("M"), Some(8));
        assert_eq!(scope.get("N"), Some(&2));
        assert_eq!(scope.get("M"), None);
        assert_eq!(bindings["N"], 5);
        assert_eq!(bindings["M"], 8);
    }

    #[test]
    fn untouched_scopes_share_the_same_snapshot_without_an_overlay() {
        let module = ScopedMap::from(HashMap::from_iter([("a".into(), 3), ("b".into(), 7)]));
        let mut local = module.shared();
        assert_eq!(local.identity(), module.identity());
        assert_eq!(local.remove("missing"), None);
        assert_eq!(local.identity(), module.identity());
        local.insert("c".into(), 11);
        let mut other = local.clone();
        assert_ne!(local.identity(), module.identity());
        assert_eq!(local.shared().identity(), module.identity());
        assert_eq!(local.remove("c"), Some(11));
        assert_eq!(local.identity(), module.identity());
        other.remove("b");
        other.insert("a".into(), 1);
        other.update(|v| *v += 1);
        assert_eq!(other.get("a"), Some(&2));
        assert_eq!(other.get("c"), Some(&12));
        assert_eq!(other.get("b"), None);
        assert_eq!(other.iter().count(), 2);
        assert_eq!(local.get("a"), Some(&3));
        assert_eq!(local.get("b"), Some(&7));
        assert_eq!(local.get("c"), None);
        assert_eq!(local, module);
    }

    #[test]
    fn scopes_shadow_remove_and_restore_without_changing_siblings() {
        let base = ScopedMap::from(HashMap::from_iter([("x".into(), 1), ("y".into(), 2)]));
        let mut scope = base.clone();
        assert!(Arc::ptr_eq(&scope.base, &base.base));
        assert_eq!(scope.insert("x".into(), 3), Some(1));
        assert_eq!(scope.remove("y"), Some(2));
        scope.insert("z".into(), 4);
        let mut nested = scope.clone();
        assert_eq!(nested.identity(), scope.identity());
        assert_eq!(nested.remove("x"), Some(3));
        assert_eq!(nested.remove("z"), Some(4));
        assert_eq!(scope.get("x"), Some(&3));
        assert_eq!(scope.get("z"), Some(&4));
        assert_eq!(base.get("x"), Some(&1));
        assert_eq!(base.get("y"), Some(&2));
        scope.insert("x".into(), 1);
        scope.insert("y".into(), 2);
        scope.remove("z");
        assert_eq!(scope, base);
        assert_eq!(scope.iter().count(), 2);
    }
}
