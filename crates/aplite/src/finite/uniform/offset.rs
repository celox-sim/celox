//! Replace nonwrapping absolute addresses by offsets before partitioning.
//! All facts used for this change of coordinates must be mandatory.
use super::*;
use crate::{boolv, node, var};

#[derive(Clone)]
enum Base {
    Fixed(u64),
    Variable(String),
}

#[derive(Clone)]
pub(super) struct Address {
    name: String,
    base: Base,
    width: u32,
}

impl Address {
    pub(super) fn restore(&self, model: &mut BTreeMap<String, Scalar>) -> Res<()> {
        let read = |name: &str| {
            model
                .get(name)
                .map(Scalar::word)
                .ok_or("missing address coordinate")
        };
        let base = match &self.base {
            Base::Fixed(k) => *k,
            Base::Variable(name) => read(name)?,
        };
        let value = base
            .checked_add(read(&self.name)?)
            .filter(|&v| v <= mask(self.width))
            .ok_or("uniform address reconstruction overflow")?;
        model.insert(
            self.name.clone(),
            Scalar::Bv {
                width: self.width,
                value,
            },
        );
        Ok(())
    }
}

pub(super) struct Rebased {
    pub formula: Term,
    pub projection: Env,
    pub addresses: Vec<Address>,
}

fn name(t: &Term) -> Option<&str> {
    t.0.op.strip_prefix('@')
}

// An upper bound on the right-hand side, even when the size is variable.
fn ceiling(t: &Term) -> Res<Option<u64>> {
    Ok(match operation(t)? {
        Op::Word(k) => Some(k),
        Op::Zext => match t.0.args[0].0.sort {
            Sort::Bv(w) => Some(mask(w)),
            _ => unreachable!(),
        },
        _ => None,
    })
}

#[derive(Default)]
struct Facts<'a> {
    upper: HashMap<&'a Term, u64>,
    // A <= B, indexed by (A, B).
    ordered: HashMap<(&'a Term, &'a Term), &'a Term>,
    zeros: HashMap<&'a Term, u32>,
    differences: Vec<&'a Term>,
}

impl<'a> Facts<'a> {
    fn collect(formula: &'a Term, b: &mut Budget) -> Res<Self> {
        let mut facts = Self::default();
        let mut pending = vec![formula];
        let mut seen = HashSet::new();
        while let Some(t) = pending.pop() {
            b.tick(1)?;
            if !seen.insert(t) {
                continue;
            }
            let t = functional::predicate(t, b)?;
            if t.0.op == "and" {
                pending.extend(&t.0.args);
                continue;
            }
            let [x, y] = t.0.args.as_slice() else {
                continue;
            };
            match t.0.op.as_str() {
                "bvule" => {
                    if name(y).is_some() {
                        facts.ordered.insert((x, y), t);
                    } else if let Some(k) = ceiling(y)? {
                        facts
                            .upper
                            .entry(x)
                            .and_modify(|v| *v = (*v).min(k))
                            .or_insert(k);
                        if x.0.op == "bvsub" {
                            facts.differences.push(x);
                        }
                    }
                }
                "=" => {
                    for (part, zero) in [(x, y), (y, x)] {
                        if let Op::Extract(hi, 0) = operation(part)?
                            && matches!(operation(zero)?, Op::Word(0))
                        {
                            let n = hi + 1;
                            facts
                                .zeros
                                .entry(&part.0.args[0])
                                .and_modify(|v| *v = (*v).max(n))
                                .or_insert(n);
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(facts)
    }
}

struct Change {
    // The narrow variable uses the original name only in the internal
    // plan. All other uses see its zero extension to the source width.
    narrow: Term,
    extended: Term,
    aligned: u32,
}

pub(super) fn reduce(
    formula: &Term,
    variables: &HashMap<String, Sort>,
    projection: &Env,
    b: &mut Budget,
) -> Res<Option<Rebased>> {
    if formula.0.op != "and"
        || variables.len() > 256
        || !variables.values().any(|s| matches!(s, Sort::Bv(_)))
    {
        return Ok(None);
    }
    let facts = Facts::collect(formula, b)?;
    if facts.differences.is_empty() {
        return Ok(None);
    }
    let selected = projection_names(projection, b)?;
    let mut changes = HashMap::new();
    let mut bases = HashSet::new();
    let mut addresses = Vec::new();
    let mut memo = HashMap::new();
    for diff in facts.differences {
        b.tick(1)?;
        let [addr, base] = diff.0.args.as_slice() else {
            unreachable!()
        };
        let (Some(a), Sort::Bv(width)) = (name(addr), &addr.0.sort) else {
            continue;
        };
        let Some(&guard) = facts.ordered.get(&(base, addr)) else {
            continue;
        };
        if changes.contains_key(a) || bases.contains(a) {
            continue;
        }
        // An address alone is not a projection of its offset: several
        // bases may place distinct offsets at the same address. Allow
        // shared bases, but keep restoration independent of its order.
        let (origin, top, aligned) = match operation(base)? {
            Op::Word(k) => (Base::Fixed(k), k, k.trailing_zeros()),
            Op::Variable(n) => {
                let Some(&top) = facts.upper.get(base) else {
                    continue;
                };
                if a == n
                    || changes.contains_key(n.as_str())
                    || (selected.contains(a) && !selected.contains(n.as_str()))
                {
                    continue;
                }
                let aligned = facts.zeros.get(base).copied().unwrap_or(0);
                (Base::Variable(n), top, aligned)
            }
            _ => continue,
        };
        let max = facts.upper[diff];
        let bits = (64 - max.leading_zeros()).max(1);
        // In the forward direction the guard prevents subtraction
        // underflow. In reverse B + D fits for every allowed offset.
        if bits >= *width || top > mask(*width) - max {
            continue;
        }
        let narrow = var(a.to_owned(), Sort::Bv(bits));
        let extended = node(
            addr.0.sort.clone(),
            format!("(_ zero_extend {})", width - bits),
            vec![narrow.clone()],
        );
        memo.insert(diff, extended.clone());
        memo.insert(guard, boolv(true));
        changes.insert(
            a,
            Change {
                narrow,
                extended,
                aligned,
            },
        );
        if let Some(n) = name(base) {
            bases.insert(n);
        }
        addresses.push(Address {
            name: a.to_owned(),
            base: origin,
            width: *width,
        });
    }
    if changes.is_empty() {
        return Ok(None);
    }
    // Traverse once per DAG node. Any remaining absolute use invalidates
    // this substitution, including one in an inactive conditional branch.
    let mut stack = vec![(formula, false)];
    while let Some((t, join)) = stack.pop() {
        b.tick(1)?;
        if memo.contains_key(t) {
            continue;
        }
        if let Some(n) = name(t)
            && changes.contains_key(n)
        {
            return Ok(None);
        }
        let args = &t.0.args;
        if args.is_empty() {
            memo.insert(t, t.clone());
            continue;
        }
        if let Op::Extract(hi, _) = operation(t)?
            && let Some(change) = name(&args[0]).and_then(|n| changes.get(n))
            && hi < change.aligned
        {
            // The base contributes zero to these low bits.
            memo.insert(
                t,
                node(t.0.sort.clone(), &t.0.op, vec![change.extended.clone()]),
            );
        } else if join {
            let children = args.iter().map(|c| memo[c].clone()).collect();
            memo.insert(t, node(t.0.sort.clone(), &t.0.op, children));
        } else {
            stack.push((t, true));
            stack.extend(args.iter().map(|a| (a, false)));
        }
    }
    let mut projection = projection.clone();
    for t in projection.values_mut() {
        b.tick(1)?;
        if let Some(change) = name(t).and_then(|n| changes.get(n)) {
            *t = change.narrow.clone();
        }
    }
    Ok(Some(Rebased {
        formula: memo.remove(formula).unwrap(),
        projection,
        addresses,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{and, bv, eq, ite, not};

    fn le(x: &Term, y: &Term) -> Term {
        node(Sort::Bool, "bvule", vec![x.clone(), y.clone()])
    }

    fn diff(a: &Term, b: &Term) -> Term {
        node(a.0.sort.clone(), "bvsub", vec![a.clone(), b.clone()])
    }

    fn even(t: &Term) -> Term {
        eq(
            node(Sort::Bv(1), "(_ extract 0 0)", vec![t.clone()]),
            bv(1, 0),
        )
    }

    fn sv(t: Term) -> Term {
        not(eq(ite(t, bv(1, 1), bv(1, 0)), bv(1, 0)))
    }

    #[test]
    fn shared_base_and_all_projections_match_exhaustive_enumeration() {
        let [a, b, x] = ["a", "b", "base"].map(|s| var(s.into(), Sort::Bv(3)));
        let k = var("limit".into(), Sort::Bv(2));
        let delta = diff(&a, &x);
        let f = [
            le(&x, &bv(3, 4)),
            even(&x),
            even(&a),
            le(&x, &a),
            le(&x, &b),
            le(
                &delta,
                &node(Sort::Bv(3), "(_ zero_extend 1)", vec![k.clone()]),
            ),
            le(&diff(&b, &x), &bv(3, 3)),
            not(eq(delta, diff(&b, &x))),
        ]
        .into_iter()
        .map(sv)
        .reduce(and)
        .unwrap();
        let vars = [a, b, x, k];
        for visible in 0..16 {
            let env: Env = vars
                .iter()
                .enumerate()
                .filter(|(i, _)| visible & (1 << i) != 0)
                .map(|(i, t)| (format!("v{i}"), t.clone()))
                .collect();
            let mut cache = UniformCache::default();
            let first = cache.prepare(&f, &env, &Limits::default()).unwrap();
            let sampler = cache.prepare(&f, &env, &Limits::default()).unwrap();
            assert!(Arc::ptr_eq(&first.plan, &sampler.plan));
            assert_eq!(
                sampler.addresses.len(),
                if visible & 4 != 0 {
                    2
                } else {
                    usize::from(visible & 1 == 0) + usize::from(visible & 2 == 0)
                }
            );
            let mut expected = HashSet::new();
            for x in [0, 2, 4u64] {
                for k in 0..=3 {
                    for a in (x..=x + k).step_by(2) {
                        for b in x..=x + 3 {
                            if a == b {
                                continue;
                            }
                            let tuple: Vec<_> = [a, b, x, k]
                                .into_iter()
                                .enumerate()
                                .filter_map(|(i, v)| (visible & (1 << i) != 0).then_some(v))
                                .collect();
                            expected.insert(tuple);
                        }
                    }
                }
            }
            assert_eq!(sampler.count(), &BigUint::from(expected.len()));
            for rank in 0..expected.len() {
                let m = sampler.model_at(&rank.into()).unwrap();
                assert!(m.original_formula_validated);
                assert!(
                    expected.remove(
                        &m.context_values
                            .values()
                            .map(Scalar::word)
                            .collect::<Vec<_>>()
                    )
                );
            }
        }
    }

    #[test]
    fn decline_unproven_bounds_alignment_and_absolute_uses() {
        let [a, x] = ["addr", "base"].map(|s| var(s.into(), Sort::Bv(3)));
        let cap = le(&diff(&a, &x), &bv(3, 3));
        let guard = le(&x, &a);
        let top = le(&x, &bv(3, 4));
        let ok = and(guard.clone(), and(top.clone(), cap.clone()));
        let env = Env::from([("abs".into(), a.clone()), ("start".into(), x.clone())]);
        for (formula, count) in [
            (and(cap.clone(), top.clone()), 20),
            (and(and(guard.clone(), cap.clone()), le(&x, &bv(3, 5))), 23),
            (and(ok.clone(), even(&a)), 10),
            (and(ok.clone(), eq(a.clone(), bv(3, 3))), 4),
            (
                and(
                    and(guard, cap),
                    node(Sort::Bool, "or", vec![top, boolv(true)]),
                ),
                26,
            ),
        ] {
            let sampler = UniformSampler::new(&formula, &env, Limits::default()).unwrap();
            assert!(sampler.addresses.is_empty());
            assert_eq!(sampler.count(), &BigUint::from(count as u32));
        }
        let env = Env::from([("abs".into(), a)]);
        let sampler = UniformSampler::new(&ok, &env, Limits::default()).unwrap();
        assert!(sampler.addresses.is_empty());
        assert_eq!(sampler.count(), &8u8.into());
    }

    #[test]
    fn constant_base_handles_the_last_address_and_zero_span() {
        let a = var("a".into(), Sort::Bv(8));
        let base = bv(8, 252);
        let env = Env::from([("address".into(), a.clone())]);
        for (cap, count) in [(0u64, 1u64), (3, 4), (4, 4)] {
            let f = and(le(&base, &a), le(&diff(&a, &base), &bv(8, cap)));
            let sampler = UniformSampler::new(&f, &env, Limits::default()).unwrap();
            assert_eq!(sampler.addresses.is_empty(), cap == 4);
            assert_eq!(sampler.count(), &count.into());
            let mut values: Vec<_> = (0..count)
                .map(|i| sampler.model_at(&i.into()).unwrap().context_values["address"].word())
                .collect();
            values.sort_unstable();
            assert_eq!(values, (252..252 + count).collect::<Vec<_>>());
        }
    }

    #[test]
    fn restore_full_width_after_computing_dependent_outputs() {
        let [a, x, y] = ["addr", "base", "copy"].map(|s| var(s.into(), Sort::Bv(64)));
        let d = diff(&a, &x);
        let f = [
            le(&x, &bv(64, u64::MAX - 3)),
            le(&x, &a),
            le(&d, &bv(64, 3)),
            eq(y.clone(), d),
        ]
        .into_iter()
        .reduce(and)
        .unwrap();
        let env = Env::from([("addr".into(), a), ("base".into(), x), ("copy".into(), y)]);
        let mut cache = UniformCache::default();
        for _ in 0..2 {
            let sampler = cache.prepare(&f, &env, &Limits::default()).unwrap();
            assert_eq!(sampler.addresses.len(), 1);
            assert!(!sampler.derived.is_empty());
            assert_eq!(sampler.count(), &(BigUint::from(u64::MAX - 2) * 4u8));
            for rank in [BigUint::ZERO, 1u8.into(), sampler.count() - 1u8] {
                let m = sampler.model_at(&rank).unwrap();
                let word = |key: &str| m.context_values[key].word();
                assert_eq!(word("addr"), word("base") + word("copy"));
            }
        }
    }
}
