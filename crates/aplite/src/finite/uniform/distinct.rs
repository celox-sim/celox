//! Count and unrank an all-different constraint on whole projected words.
use super::*;

pub(super) struct Distinct {
    names: Vec<String>,
    width: u32,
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
    /// Every edge must join two different projected variables of equal width.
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
        let mut pairs = HashSet::new();
        while let Some(term) = pending.pop() {
            b.tick(1)?;
            if !seen.insert(term.clone()) {
                continue;
            }
            if term.0.sort != Sort::Bool {
                return Ok(None);
            }
            let (x, y) = match (term.0.op.as_str(), term.0.args.as_slice()) {
                ("true", []) => continue,
                ("and", [a, b]) => {
                    pending.extend([a, b]);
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
            let (Some(a), Some(b)) = (index(x), index(y)) else {
                return Ok(None);
            };
            if a == b {
                return Ok(None);
            }
            pairs.insert((a.min(b), a.max(b)));
        }
        if pairs.len() != n * (n - 1) / 2 {
            return Ok(None);
        }

        // The first word can take any value, the second any but the first,
        // and so on. The radix of a 64-bit word can itself require 65 bits.
        let domain = 1u128 << width;
        let mut total = BigUint::from(1u8);
        for i in 0..n {
            b.tick(total.bits().div_ceil(64))?;
            total *= domain - i as u128;
            if total == BigUint::ZERO {
                break;
            }
            if total.bits().div_ceil(64) as usize > b.limits.max_clauses {
                return Err("uniform count storage limit exceeded".into());
            }
        }
        Ok(Some(Self {
            names: words.into_keys().map(str::to_owned).collect(),
            width,
            total,
        }))
    }

    /// Mixed-radix digits select successive entries of a shrinking domain.
    /// Sparse Fisher-Yates records only the positions changed by removals.
    pub(super) fn unrank(&self, rank: &BigUint) -> BTreeMap<String, Scalar> {
        debug_assert!(rank < &self.total);
        let mut rank = rank.clone();
        let mut left = 1u128 << self.width;
        let mut moved = HashMap::new();
        let mut assignments = BTreeMap::new();
        for name in &self.names {
            let index = u64::try_from(&rank % left).expect("digit fits the word width");
            rank /= left;
            left -= 1;
            let last = left as u64;
            let value = moved.remove(&index).unwrap_or(index);
            if index != last {
                let tail = moved.remove(&last).unwrap_or(last);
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
            and(all.clone(), different(x, &bv(2, 0))),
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
