//! Count and unrank an all-different constraint on whole projected words.
use super::*;
use std::collections::BTreeSet;

pub(super) struct Distinct {
    // Each step adds newly allowed values to the shrinking pool.
    steps: Vec<(String, Vec<u64>)>,
    gaps: Vec<u64>,
    width: u32,
    domain: u128,
    pub(super) total: BigUint,
}

fn variable(term: &Term, width: u32) -> Option<&str> {
    if term.0.sort != Sort::Bv(width) || !term.0.args.is_empty() {
        return None;
    }
    term.0.op.strip_prefix('@').filter(|name| !name.is_empty())
}

impl Distinct {
    /// Recognize a complete graph of disequalities after source validation.
    /// Each word can also exclude constants. Its remaining domain must
    /// contain every earlier domain in the chosen ordering.
    pub(super) fn new(formula: &Term, projection: &Env, b: &mut Budget) -> Res<Option<Self>> {
        let n = projection.len();
        if !(2..=256).contains(&n) || !matches!(formula.0.op.as_str(), "and" | "not") {
            return Ok(None);
        }
        let first = projection.values().next().expect("at least two variables");
        let Sort::Bv(width @ 1..=64) = first.0.sort else {
            return Ok(None);
        };
        let mut words = BTreeMap::new();
        for (i, term) in projection.values().enumerate() {
            b.tick(1)?;
            let Some(name) = variable(term, width) else {
                return Ok(None);
            };
            if words.insert(name, i).is_some() {
                return Ok(None);
            }
        }

        let mut pending = vec![formula];
        let mut seen = HashSet::new();
        let mut limits = vec![1u128 << width; n];
        let mut pairs = HashSet::new();
        let mut excluded = vec![BTreeSet::new(); n];
        while let Some(term) = pending.pop() {
            b.tick(1)?;
            if !seen.insert(term.clone()) {
                continue;
            }
            let term = functional::predicate(term, b)?;
            if term.0.sort != Sort::Bool {
                return Ok(None);
            }
            let (x, y) = match (term.0.op.as_str(), term.0.args.as_slice()) {
                ("true", []) => continue,
                ("and", [a, b]) => {
                    pending.extend([a, b]);
                    continue;
                }
                (op @ ("bvult" | "bvule"), [x, bound]) => {
                    let Some(&i) = variable(x, width).and_then(|v| words.get(v)) else {
                        return Ok(None);
                    };
                    let Op::Word(value) = operation(bound)? else {
                        return Ok(None);
                    };
                    let end = u128::from(value) + u128::from(op == "bvule");
                    limits[i] = limits[i].min(end);
                    continue;
                }
                ("not", [eq]) if eq.0.op == "=" && eq.0.sort == Sort::Bool => {
                    let [x, y] = eq.0.args.as_slice() else {
                        return Ok(None);
                    };
                    (x, y)
                }
                _ => return Ok(None),
            };
            // SystemVerilog lowers a predicate p to (p ? 1'b1 : 1'b0) != 0.
            if x.0.op == "ite"
                && x.0.sort == Sort::Bv(1)
                && let [p, one, zero] = x.0.args.as_slice()
                && *one == crate::bv(1, 1)
                && *zero == crate::bv(1, 0)
                && y == zero
            {
                pending.push(p);
                continue;
            }
            let index = |t| variable(t, width).and_then(|v| words.get(v)).copied();
            match (index(x), index(y)) {
                (Some(a), Some(b)) if a != b => {
                    pairs.insert((a.min(b), a.max(b)));
                }
                (Some(i), None) | (None, Some(i)) => {
                    let other = if index(x).is_some() { y } else { x };
                    let Op::Word(value) = operation(other)? else {
                        return Ok(None);
                    };
                    excluded[i].insert(value);
                }
                _ => return Ok(None),
            }
        }
        if pairs.len() != n * (n - 1) / 2 {
            return Ok(None);
        }

        // A common upper bound shrinks the initial pool without
        // materializing the excluded suffix of a 32- or 64-bit word.
        let domain = limits[0];
        if limits.iter().any(|&end| end != domain) {
            return Ok(None);
        }
        if domain < 1u128 << width {
            for blocked in &mut excluded {
                b.tick(1 + blocked.len() as u64)?;
                blocked.retain(|&v| u128::from(v) < domain);
            }
        }

        // With nested domains every previously selected value belongs to
        // the current domain. Exactly i values are therefore unavailable
        // at step i, independent of the rank prefix.
        let mut order: Vec<_> = words.into_iter().collect();
        order.sort_by_key(|&(_, i)| std::cmp::Reverse(excluded[i].len()));
        let mut previous = &excluded[order[0].1];
        // Shift each hole by the number of preceding holes, so a binary
        // search translates a dense index into the initial allowed domain.
        let gaps = previous
            .iter()
            .enumerate()
            .map(|(i, &v)| v - i as u64)
            .collect();
        let mut steps = Vec::with_capacity(n);
        let mut total = BigUint::from(1u8);
        for (i, (name, index)) in order.into_iter().enumerate() {
            let blocked = &excluded[index];
            b.tick(1 + previous.len() as u64 + total.bits().div_ceil(64))?;
            if !blocked.is_subset(previous) {
                return Ok(None);
            }
            let added = previous.difference(blocked).copied().collect();
            steps.push((name.to_owned(), added));
            previous = blocked;
            total *= (domain - blocked.len() as u128).saturating_sub(i as u128);
            if total.bits().div_ceil(64) as usize > b.limits.max_clauses {
                return Err("uniform count storage limit exceeded".into());
            }
        }
        Ok(Some(Self {
            steps,
            gaps,
            width,
            domain,
            total,
        }))
    }

    /// Mixed-radix digits select entries from the current allowed pool.
    /// Sparse Fisher-Yates records the positions changed by removals or additions.
    pub(super) fn unrank(&self, rank: &BigUint) -> BTreeMap<String, Scalar> {
        debug_assert!(rank < &self.total);
        let mut rank = rank.clone();
        let mut left = self.domain - self.gaps.len() as u128;
        let mut moved = HashMap::new();
        let initial = |i| i + self.gaps.partition_point(|&gap| gap <= i) as u64;
        let mut assignments = BTreeMap::new();
        for (name, added) in &self.steps {
            for &value in added {
                moved.insert(left as u64, value);
                left += 1;
            }
            let index = u64::try_from(&rank % left).expect("digit fits the word width");
            rank /= left;
            left -= 1;
            let last = left as u64;
            let value = moved.remove(&index).unwrap_or_else(|| initial(index));
            if index != last {
                let tail = moved.remove(&last).unwrap_or_else(|| initial(last));
                moved.insert(index, tail);
            }
            assignments.insert(
                name.clone(),
                Scalar::Bv {
                    width: self.width,
                    value,
                },
            );
        }
        assignments
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{and, boolv, bv, eq, ite, not, var};

    fn budget() -> Budget {
        Budget {
            limits: Limits::default(),
            start: Instant::now(),
            work: 0,
            time_check_in: 0,
        }
    }

    fn query(n: usize, width: u32) -> (Term, Env) {
        let mut projection = Env::new();
        let mut formula = boolv(true);
        for i in 0..n {
            let x = var(format!("x{i}"), Sort::Bv(width));
            for y in projection.values() {
                formula = and(formula, not(eq(x.clone(), y.clone())));
            }
            projection.insert(format!("label{i}"), x);
        }
        (formula, projection)
    }

    #[test]
    fn every_injection_has_exactly_one_rank() {
        for (n, count) in [(2, 12u32), (3, 24), (4, 24), (5, 0)] {
            let (formula, vars) = query(n, 2);
            // Duplicate an edge in reverse under an SV truth conversion.
            let edge = not(eq(vars["label0"].clone(), vars["label1"].clone()));
            let wrapped = not(eq(ite(edge, bv(1, 1), bv(1, 0)), bv(1, 0)));
            let d = Distinct::new(&and(formula, wrapped), &vars, &mut budget())
                .unwrap()
                .unwrap();
            assert_eq!(d.total, BigUint::from(count));
            let mut tuples = HashSet::new();
            for rank in 0..count {
                let model = d.unrank(&rank.into());
                let tuple: Vec<_> = (0..n).map(|i| model[&format!("x{i}")].word()).collect();
                assert!(tuple.iter().all(|&v| v < 4));
                assert_eq!(tuple.iter().collect::<HashSet<_>>().len(), n);
                assert!(tuples.insert(tuple));
            }
        }
    }

    #[test]
    fn bounded_words_keep_every_rank_with_holes_and_sv_wrappers() {
        let (mut formula, vars) = query(3, 32);
        let limit = |x: &Term, op: &str, v| crate::node(Sort::Bool, op, vec![x.clone(), bv(32, v)]);
        let x = &vars["label0"];
        let partial = and(formula.clone(), limit(x, "bvult", 5));
        assert!(
            Distinct::new(&partial, &vars, &mut budget())
                .unwrap()
                .is_none()
        );
        for v in vars.values() {
            let p = limit(v, "bvult", 5);
            formula = and(formula, not(eq(ite(p, bv(1, 1), bv(1, 0)), bv(1, 0))));
            formula = and(formula, limit(v, "bvule", 9));
            formula = and(formula, not(eq(v.clone(), bv(32, 7))));
        }
        formula = and(formula, not(eq(x.clone(), bv(32, 1))));
        let d = Distinct::new(&formula, &vars, &mut budget())
            .unwrap()
            .unwrap();
        assert_eq!(d.total, BigUint::from(4 * 4 * 3u32));
        let mut seen = HashSet::new();
        for i in 0..48u8 {
            let m = d.unrank(&i.into());
            let tuple = ["x0", "x1", "x2"].map(|name| m[name].word());
            assert_ne!(tuple[0], 1);
            assert!(tuple.iter().all(|&v| v < 5));
            assert_eq!(tuple.into_iter().collect::<HashSet<_>>().len(), 3);
            assert!(seen.insert(tuple));
        }
        for v in vars.values() {
            formula = and(formula, limit(v, "bvule", 1));
        }
        assert_eq!(
            Distinct::new(&formula, &vars, &mut budget())
                .unwrap()
                .unwrap()
                .total,
            BigUint::ZERO
        );
    }

    #[test]
    fn full_width_radix_and_count_storage_limit() {
        let (formula, vars) = query(3, 64);
        let d = Distinct::new(&formula, &vars, &mut budget())
            .unwrap()
            .unwrap();
        let domain = 1u128 << 64;
        assert_eq!(d.total, BigUint::from(domain) * (domain - 1) * (domain - 2));
        let last = d.unrank(&(&d.total - 1u8));
        assert_eq!(last["x0"].word(), u64::MAX);
        assert_eq!(last["x1"].word(), u64::MAX - 1);
        assert_eq!(last["x2"].word(), u64::MAX - 2);
        let mut b = budget();
        b.limits.max_clauses = 2;
        assert!(Distinct::new(&formula, &vars, &mut b).is_err());
    }

    #[test]
    fn incomplete_or_additionally_constrained_graphs_are_declined() {
        let (all, vars) = query(3, 2);
        let x = &vars["label0"];
        let y = &vars["label1"];
        let z = &vars["label2"];
        let different = |a: &Term, b: &Term| not(eq(a.clone(), b.clone()));
        let inverted = ite(different(x, y), bv(1, 0), bv(1, 1));
        for formula in [
            and(and(different(x, y), different(y, x)), different(x, z)),
            and(all.clone(), different(x, x)),
            and(
                all.clone(),
                different(x, &var("hidden".into(), Sort::Bv(2))),
            ),
            and(
                all.clone(),
                and(different(x, &bv(2, 0)), different(y, &bv(2, 1))),
            ),
            and(all.clone(), different(&inverted, &bv(1, 0))),
            and(all.clone(), eq(x.clone(), y.clone())),
        ] {
            assert!(
                Distinct::new(&formula, &vars, &mut budget())
                    .unwrap()
                    .is_none()
            );
        }
        let mut mixed = vars.clone();
        mixed.insert("other".into(), var("w".into(), Sort::Bv(3)));
        assert!(
            Distinct::new(&all, &mixed, &mut budget())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn permutation_16_charges_shared_conjuncts_once() {
        let (mut formula, vars) = query(16, 4);
        for _ in 0..64 {
            formula = and(formula.clone(), formula);
        }
        let mut b = budget();
        b.limits.max_work = 1024;
        let d = Distinct::new(&formula, &vars, &mut b).unwrap().unwrap();
        assert_eq!(d.total, BigUint::from(20_922_789_888_000u64));
        b.limits.max_work = b.work;
        assert!(Distinct::new(&formula, &vars, &mut b).is_err());
    }
}
