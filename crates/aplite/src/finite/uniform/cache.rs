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
    derived: FrozenDerived,
    addresses: Vec<offset::Address>,
}

// Detached, DAG-preserving snapshot of `UniformSampler::derived` so cache
// hits replay the exact definitions chosen by preparation (including from
// component partitioning, probe reduction, or address rebasing) without
// retaining caller `Rc`s or re-running elimination on the outer formula.
pub(super) struct FrozenDerived {
    nodes: Vec<(Sort, String, Vec<usize>)>,
    roots: Vec<(String, usize)>,
}

impl FrozenDerived {
    pub(super) fn empty() -> Self {
        Self {
            nodes: Vec::new(),
            roots: Vec::new(),
        }
    }

    pub(super) fn freeze(derived: &[(String, Term)], max_nodes: usize) -> Option<Self> {
        if derived.is_empty() {
            return Some(Self {
                nodes: Vec::new(),
                roots: Vec::new(),
            });
        }
        let mut nodes = Vec::new();
        let mut index = HashMap::<*const crate::Node, usize>::new();
        let mut roots = Vec::with_capacity(derived.len());
        let mut pending = Vec::<(&Term, bool)>::new();
        for (name, term) in derived {
            let root_ptr = std::rc::Rc::as_ptr(&term.0);
            if !index.contains_key(&root_ptr) {
                pending.push((term, false));
            }
            while let Some((t, ready)) = pending.pop() {
                let ptr = std::rc::Rc::as_ptr(&t.0);
                if index.contains_key(&ptr) {
                    continue;
                }
                if ready {
                    if nodes.len() >= max_nodes {
                        return None;
                    }
                    let args =
                        t.0.args
                            .iter()
                            .map(|a| index[&std::rc::Rc::as_ptr(&a.0)])
                            .collect();
                    let id = nodes.len();
                    nodes.push((t.0.sort.clone(), t.0.op.clone(), args));
                    index.insert(ptr, id);
                } else {
                    if nodes.len() >= max_nodes {
                        return None;
                    }
                    pending.push((t, true));
                    for arg in t.0.args.iter().rev() {
                        if !index.contains_key(&std::rc::Rc::as_ptr(&arg.0)) {
                            pending.push((arg, false));
                        }
                    }
                }
            }
            roots.push((name.clone(), index[&root_ptr]));
        }
        Some(Self { nodes, roots })
    }

    pub(super) fn thaw(&self) -> Vec<(String, Term)> {
        if self.roots.is_empty() {
            return Vec::new();
        }
        let mut built = Vec::<Term>::with_capacity(self.nodes.len());
        for (sort, op, args) in &self.nodes {
            let children = args.iter().map(|&i| built[i].clone()).collect();
            built.push(crate::node(sort.clone(), op.clone(), children));
        }
        self.roots
            .iter()
            .map(|(name, idx)| (name.clone(), built[*idx].clone()))
            .collect()
    }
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
                derived: entry.derived.thaw(),
                addresses: entry.addresses.clone(),
                limits: limits.clone(),
                preparation_work: entry.work,
            });
        }
        let sampler = UniformSampler::new(formula, projection, limits.clone())?;
        if let Some(key) = key
            && sampler.preparation_work <= 100_000
            && let Some(derived) = FrozenDerived::freeze(&sampler.derived, 4096)
        {
            self.0 = Some(Arc::new(Entry {
                key,
                limits: limits.clone(),
                plan: Arc::clone(&sampler.plan),
                work: sampler.preparation_work,
                derived,
                addresses: sampler.addresses.clone(),
            }));
        }
        Ok(sampler)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{and, bv, eq, ite, node, not, var};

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

    #[test]
    fn cached_plan_preserves_sv_wrapped_foreach_definitions_across_components() {
        let carry = |p: Term| not(eq(ite(p, bv(1, 1), bv(1, 0)), bv(1, 0)));
        let ule = |a: Term, b: Term| node(Sort::Bool, "bvule", vec![a, b]);
        let ult = |a: Term, b: Term| node(Sort::Bool, "bvult", vec![a, b]);
        let query = || {
            let [len, dmin, dmax, b0min, b0max, b1min, b1max] =
                ["0", "1", "2", "3", "4", "5", "6"].map(|n| var(n.into(), Sort::Bv(8)));
            let env = Env::from([
                ("0".into(), len.clone()),
                ("1".into(), dmin.clone()),
                ("2".into(), dmax.clone()),
                ("3".into(), b0min.clone()),
                ("4".into(), b0max.clone()),
                ("5".into(), b1min.clone()),
                ("6".into(), b1max.clone()),
            ]);
            let foreach = carry(and(
                carry(eq(b0max.clone(), dmax.clone())),
                carry(eq(b1max.clone(), dmax.clone())),
            ));
            let formula = and(
                and(
                    and(carry(ule(bv(8, 1), len.clone())), carry(ule(len, bv(8, 2)))),
                    and(
                        and(
                            carry(ule(dmin.clone(), dmax.clone())),
                            carry(ult(dmax.clone(), bv(8, 20))),
                        ),
                        carry(ult(bv(8, 5), dmin)),
                    ),
                ),
                and(
                    and(
                        and(
                            carry(ule(b0min, b0max.clone())),
                            carry(ult(b0max, bv(8, 20))),
                        ),
                        and(
                            carry(ule(b1min, b1max.clone())),
                            carry(ult(b1max, bv(8, 20))),
                        ),
                    ),
                    foreach,
                ),
            );
            (formula, env)
        };
        let mut cache = UniformCache::default();
        let (f1, e1) = query();
        let first = cache.prepare(&f1, &e1, &Limits::default()).unwrap();
        let (f2, e2) = query();
        let hit = cache.prepare(&f2, &e2, &Limits::default()).unwrap();
        assert!(Arc::ptr_eq(&first.plan, &hit.plan));
        assert_eq!(first.count(), hit.count());
        for rank in [BigUint::ZERO, first.count() - 1u8] {
            let m1 = first.model_at(&rank).unwrap();
            let m2 = hit.model_at(&rank).unwrap();
            assert_eq!(m1.assignments, m2.assignments);
            assert!(m2.original_formula_validated);
        }
    }

    #[test]
    fn frozen_derived_handles_shared_dag_with_duplicate_descendants() {
        let x = var("x".into(), Sort::Bv(4));
        let shared = node(Sort::Bv(4), "bvnot", vec![x.clone()]);
        let left = node(Sort::Bv(4), "bvadd", vec![shared.clone(), bv(4, 1)]);
        // `shared` appears both inside `left` and directly as the right sibling.
        let rhs = node(Sort::Bv(4), "bvxor", vec![left, shared]);
        let frozen = FrozenDerived::freeze(&[("y".into(), rhs.clone())], 16).unwrap();
        let thawed = frozen.thaw();
        assert_eq!(thawed.len(), 1);
        assert_eq!(thawed[0].0, "y");
        assert_eq!(thawed[0].1, rhs);
    }
}
