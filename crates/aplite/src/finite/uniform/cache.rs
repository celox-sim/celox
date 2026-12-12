//! Reuse a small exact plan without retaining the caller's Rc expression graph.
use super::*;

/// A caller-owned, single-entry cache of immutable exact counts. Cloning
/// shares the prepared data. Sampling and random state remain caller-local.
#[derive(Clone, Default)]
pub struct UniformCache(Option<Arc<Entry>>);

impl std::fmt::Debug for UniformCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UniformCache")
            .field("occupied", &self.0.is_some())
            .finish()
    }
}

struct Entry {
    key: Key,
    limits: Limits,
    plan: Arc<Plan>,
    work: u64,
}

// Preorder plus arity fully describes a tree. Bound expansion of shared
// subterms, long names and projection labels. Larger queries simply bypass
// the cache. A hash alone cannot establish identical supports.
#[derive(PartialEq, Eq)]
struct Key {
    nodes: Vec<(Sort, String, usize)>,
    labels: Vec<String>,
}

impl Key {
    fn new(formula: &Term, projection: &Env) -> Option<Self> {
        const MAX_NODES: usize = 1024;
        if projection.len() >= MAX_NODES || projection.keys().any(|name| name.len() > 128) {
            return None;
        }
        let mut nodes = Vec::new();
        let mut pending = Vec::new();
        for root in std::iter::once(formula).chain(projection.values()) {
            pending.push(root);
            while let Some(term) = pending.pop() {
                let t = &term.0;
                if nodes.len() + pending.len() + t.args.len() >= MAX_NODES || t.op.len() > 128 {
                    return None;
                }
                nodes.push((t.sort.clone(), t.op.clone(), t.args.len()));
                pending.extend(t.args.iter().rev());
            }
        }
        Some(Self {
            nodes,
            labels: projection.keys().cloned().collect(),
        })
    }
}

impl UniformCache {
    /// As [`UniformSampler::new`], reusing a previous plan only for the
    /// same formula, projection (including labels), and solver limits.
    pub fn prepare(
        &mut self,
        formula: &Term,
        projection: &Env,
        limits: &Limits,
    ) -> Res<UniformSampler> {
        let key = Key::new(formula, projection);
        if let (Some(entry), Some(key)) = (&self.0, &key)
            && entry.limits == *limits
            && entry.key == *key
        {
            return Ok(UniformSampler {
                formula: formula.clone(),
                projection: projection.clone(),
                plan: Arc::clone(&entry.plan),
                derived: None,
                limits: limits.clone(),
                preparation_work: entry.work,
            });
        }
        let sampler = UniformSampler::new(formula, projection, limits.clone())?;
        // Derived expressions carry references to the local term graph.
        if let Some(key) = key
            && sampler.derived.is_none()
            && sampler.preparation_work <= 100_000
        {
            self.0 = Some(Arc::new(Entry {
                key,
                limits: limits.clone(),
                plan: Arc::clone(&sampler.plan),
                work: sampler.preparation_work,
            }));
        }
        Ok(sampler)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{and, bv, eq, var};

    #[test]
    fn cache_compares_literals_projection_labels_and_limits() {
        fn send_sync<T: Send + Sync>() {}
        send_sync::<UniformCache>();
        let mut cache = UniformCache::default();
        let x = var("x".into(), Sort::Bv(3));
        let y = var("y".into(), Sort::Bv(3));
        let full = Env::from([("x".into(), x.clone()), ("y".into(), y)]);
        let formula = |n| {
            eq(
                crate::node(Sort::Bv(3), "bvxor", vec![x.clone(), bv(3, 0)]),
                bv(3, n),
            )
        };
        let limits = Limits::default();
        let first = cache.prepare(&formula(1), &full, &limits).unwrap();
        let again = cache.clone().prepare(&formula(1), &full, &limits).unwrap();
        assert!(Arc::ptr_eq(&first.plan, &again.plan));
        assert_eq!(first.count(), &BigUint::from(8u8));
        let small = Limits {
            max_work: 0,
            ..limits.clone()
        };
        assert!(cache.prepare(&formula(1), &full, &small).is_err());
        let second = cache.prepare(&formula(2), &full, &limits).unwrap();
        assert_eq!(
            second.model_at(&BigUint::ZERO).unwrap().context_values["x"],
            Scalar::Bv { width: 3, value: 2 }
        );
        let only_x = Env::from([("label".into(), x.clone())]);
        let last = cache.prepare(&formula(2), &only_x, &limits).unwrap();
        assert_eq!(last.count(), &BigUint::from(1u8));
        assert!(
            last.model_at(&BigUint::ZERO)
                .unwrap()
                .context_values
                .contains_key("label")
        );
        let mut large = formula(2);
        for _ in 0..32 {
            large = and(large.clone(), large);
        }
        assert!(Key::new(&large, &only_x).is_none());
    }
}
