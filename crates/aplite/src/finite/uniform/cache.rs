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
    has_definitions: bool,
    addresses: Vec<offset::Address>,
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
            // A matching key guarantees the same validated expression and
            // projection. Rebuild just the local RHS references in the same
            // deterministic order, keeping the shared plan free of Rc.
            let derived = if entry.has_definitions {
                let mut budget = Budget {
                    limits: limits.clone(),
                    start: Instant::now(),
                    work: 0,
                    time_check_in: 0,
                };
                let selected = projection_names(projection, &mut budget)?;
                functional::eliminate(formula, &selected, &mut Blast::new(), &mut budget)?
            } else {
                Vec::new()
            };
            return Ok(UniformSampler {
                formula: formula.clone(),
                projection: projection.clone(),
                plan: Arc::clone(&entry.plan),
                derived,
                addresses: entry.addresses.clone(),
                limits: limits.clone(),
                preparation_work: entry.work,
            });
        }
        let sampler = UniformSampler::new(formula, projection, limits.clone())?;
        if let Some(key) = key
            && sampler.preparation_work <= 100_000
            // The original DAG cannot rebuild definitions that refer to
            // a narrower offset. Only cache those two paths separately.
            && (sampler.addresses.is_empty() || sampler.derived.is_empty())
        {
            self.0 = Some(Arc::new(Entry {
                key,
                limits: limits.clone(),
                plan: Arc::clone(&sampler.plan),
                work: sampler.preparation_work,
                has_definitions: !sampler.derived.is_empty(),
                addresses: sampler.addresses.clone(),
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
    fn cached_plan_recreates_dependent_words_in_order() {
        let query = || {
            let [a, b, p, q] = ["a", "b", "p", "q"].map(|s| var(s.into(), Sort::Bv(32)));
            let env = Env::from([
                ("a".into(), a.clone()),
                ("b".into(), b.clone()),
                ("p".into(), p.clone()),
                ("q".into(), q.clone()),
            ]);
            let product = eq(p.clone(), crate::node(Sort::Bv(32), "bvmul", vec![a, b]));
            let inverted = eq(q, crate::node(Sort::Bv(32), "bvnot", vec![p.clone()]));
            let odd = eq(
                crate::node(Sort::Bv(32), "bvand", vec![p, bv(32, 1)]),
                bv(32, 1),
            );
            (and(inverted, and(product, odd)), env)
        };
        let mut cache = UniformCache::default();
        let mut prepare = || {
            let (formula, env) = query();
            cache.prepare(&formula, &env, &Limits::default()).unwrap()
        };
        let first = prepare();
        let hit = prepare();
        assert!(Arc::ptr_eq(&first.plan, &hit.plan));
        assert_eq!(hit.count(), &BigUint::from(1u64 << 62));
        for rank in [0, 1, (1u64 << 62) - 1] {
            let model = hit.model_at(&rank.into()).unwrap();
            assert_eq!(
                model.assignments,
                first.model_at(&rank.into()).unwrap().assignments
            );
            assert!(model.original_formula_validated);
        }
    }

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
