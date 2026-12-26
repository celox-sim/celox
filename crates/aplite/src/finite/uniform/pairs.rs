//! Saturated pair budgets. If each field appears in d pairs, adding
//! all inequalities bounds d times the total. Equality leaves no slack.
use super::*;

type Edges = Vec<Vec<(usize, i128)>>;

struct Group {
    // Each entry represents sign * root + offset.
    values: Vec<(String, i128, i128)>,
    lo: i128,
    choices: u64,
}

pub(super) struct Pairs {
    groups: Vec<Group>,
    width: u32,
    pub(super) total: BigUint,
}

fn operands(sum: &Term, index: &HashMap<&str, usize>, b: &mut Budget) -> Res<Option<Vec<usize>>> {
    let mut pending = vec![sum];
    let mut seen = HashSet::new();
    let mut fields = Vec::new();
    let mut inputs = HashSet::new();
    while let Some(t) = pending.pop() {
        b.tick(1)?;
        // Repeated operands in an addition DAG are coefficients.
        if !seen.insert(t) {
            return Ok(None);
        }
        match operation(t)? {
            Op::Add => pending.extend(&t.0.args),
            Op::Zext => {
                let Some(name) = t.0.args[0].0.op.strip_prefix('@') else {
                    return Ok(None);
                };
                if !inputs.insert(index[name]) {
                    return Ok(None);
                }
                fields.push(index[name]);
            }
            _ => return Ok(None),
        }
    }
    Ok(Some(fields))
}

impl Pairs {
    pub(super) fn new(
        formula: &Term,
        vars: &HashMap<String, Sort>,
        selected: Option<&HashSet<&str>>,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        let n = vars.len();
        let Some(&Sort::Bv(width)) = vars.values().next() else {
            return Ok(None);
        };
        if n < 3
            || n > b.limits.max_terms
            || n > b.limits.max_clauses
            || vars.values().any(|s| *s != Sort::Bv(width))
        {
            return Ok(None);
        }
        let mut names: Vec<_> = vars.keys().map(String::as_str).collect();
        names.sort_unstable();
        let index: HashMap<_, _> = names.iter().enumerate().map(|(i, &s)| (s, i)).collect();
        let mut edges: Edges = vec![Vec::new(); n];
        let mut pending = vec![formula];
        let mut seen = HashSet::new();
        let mut target = None;
        let mut capacity = 0i128;
        let mut edge_count = 0usize;
        let max = i128::from(mask(width));
        while let Some(t) = pending.pop() {
            b.tick(1)?;
            if !seen.insert(t) {
                continue;
            }
            let t = functional::predicate(t, b)?;
            if t.0.op == "true" {
                continue;
            }
            if t.0.op == "and" {
                pending.extend(&t.0.args);
                continue;
            }
            let [lhs, rhs] = t.0.args.as_slice() else {
                return Ok(None);
            };
            let (sum, k) = match (operation(lhs)?, operation(rhs)?) {
                (Op::Add, Op::Word(k)) => (lhs, i128::from(k)),
                (Op::Word(k), Op::Add) if t.0.op == "=" => (rhs, i128::from(k)),
                _ => return Ok(None),
            };
            let Sort::Bv(w) = sum.0.sort else {
                return Ok(None);
            };
            let Some(fields) = operands(sum, &index, b)? else {
                return Ok(None);
            };
            // The equation and comparisons must be valid over integers.
            // Signed comparisons additionally require a clear sign bit.
            let bound = if t.0.op == "bvsle" {
                mask(w) >> 1
            } else {
                mask(w)
            };
            if max * fields.len() as i128 > i128::from(bound) || k > i128::from(bound) {
                return Ok(None);
            }
            match (t.0.op.as_str(), fields.as_slice()) {
                ("=", all) if all.len() == n && target.is_none() => target = Some(k),
                ("bvule" | "bvsle", [a, c]) => {
                    edge_count += 1;
                    if edge_count > b.limits.max_clauses {
                        return Ok(None);
                    }
                    edges[*a].push((*c, k));
                    edges[*c].push((*a, k));
                    capacity += k;
                }
                _ => return Ok(None),
            }
        }
        let Some(target) = target else {
            return Ok(None);
        };
        let degree = edges[0].len();
        if degree == 0 || edges.iter().any(|line| line.len() != degree) {
            return Ok(None);
        }
        let used = target * degree as i128;
        if used < capacity {
            return Ok(None);
        }
        let mut plan = Self {
            groups: Vec::new(),
            width,
            total: BigUint::ZERO,
        };
        if used > capacity {
            return Ok(Some(plan));
        }
        // For equal totals each edge has x + y = capacity(x,y).
        let mut values = vec![None; n];
        let mut total = BigUint::from(1u8);
        for root in 0..n {
            if values[root].is_some() {
                continue;
            }
            let mut pending = vec![root];
            values[root] = Some((1i128, 0i128));
            let (mut lo, mut hi) = (0, max);
            let mut group = Vec::new();
            let mut visible = false;
            while let Some(i) = pending.pop() {
                b.tick(1 + edges[i].len() as u64)?;
                let (sign, offset) = values[i].unwrap();
                let lower = if sign == 1 { -offset } else { offset - max };
                lo = lo.max(lower);
                hi = hi.min(lower + max);
                visible |= selected.is_none_or(|s| s.contains(names[i]));
                group.push((names[i].to_owned(), sign, offset));
                for &(j, k) in &edges[i] {
                    let next = (-sign, k - offset);
                    if let Some((s, t)) = values[j] {
                        if next.0 == s {
                            if next.1 != t {
                                return Ok(Some(plan));
                            }
                        } else {
                            // An odd cycle fixes twice the root. A half
                            // integer gives no integral assignment.
                            let delta = next.1 - t;
                            if delta % 2 != 0 {
                                return Ok(Some(plan));
                            }
                            let fixed = delta / (s - next.0);
                            lo = lo.max(fixed);
                            hi = hi.min(fixed);
                        }
                    } else {
                        values[j] = Some(next);
                        pending.push(j);
                    }
                }
            }
            if lo > hi {
                return Ok(Some(plan));
            }
            // Any one visible field determines the root bijectively.
            // A fully hidden group contributes a single witness.
            let choices = if visible { (hi - lo + 1) as u64 } else { 1 };
            total *= choices;
            if n + total.bits().div_ceil(64) as usize > b.limits.max_clauses {
                return Ok(None);
            }
            plan.groups.push(Group {
                values: group,
                lo,
                choices,
            });
        }
        plan.total = total;
        Ok(Some(plan))
    }

    pub(super) fn storage(&self) -> (usize, usize) {
        let n: usize = self.groups.iter().map(|g| g.values.len()).sum();
        (n, n + self.total.bits().div_ceil(64) as usize)
    }

    pub(super) fn unrank(&self, rank: &BigUint) -> BTreeMap<String, Scalar> {
        let mut rank = rank.clone();
        let mut model = BTreeMap::new();
        for group in &self.groups {
            let digit = u64::try_from(&rank % group.choices).expect("bounded digit");
            rank /= group.choices;
            let root = group.lo + i128::from(digit);
            for (name, sign, offset) in &group.values {
                let value = (sign * root + offset) as u64;
                model.insert(
                    name.clone(),
                    Scalar::Bv {
                        width: self.width,
                        value,
                    },
                );
            }
        }
        model
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{and, bv, eq, node, var};

    type Edge = (usize, usize, u64);

    fn problem(
        fields: &[usize],
        edges: &[Edge],
        target: u64,
        widths: [u32; 3],
    ) -> (Term, Vec<Term>) {
        let [width, pair, total] = widths;
        let xs: Vec<_> = (0..fields.len())
            .map(|i| var(format!("x{i}"), Sort::Bv(width)))
            .collect();
        let sum = |ids: &[usize], w| {
            ids.iter()
                .map(|&i| {
                    node(
                        Sort::Bv(w),
                        format!("(_ zero_extend {})", w - width),
                        vec![xs[i].clone()],
                    )
                })
                .reduce(|a, b| node(Sort::Bv(w), "bvadd", vec![a, b]))
                .unwrap()
        };
        let mut formula = eq(sum(fields, total), bv(total, target));
        for &(i, j, k) in edges {
            let op = if i % 2 == 0 { "bvsle" } else { "bvule" };
            formula = and(
                formula,
                node(Sort::Bool, op, vec![sum(&[i, j], pair), bv(pair, k)]),
            );
        }
        (formula, xs)
    }

    fn check(n: usize, edges: &[Edge], target: u64) {
        let (formula, xs) = problem(&(0..n).collect::<Vec<_>>(), edges, target, [2, 5, 5]);
        let solutions: Vec<Vec<_>> = (0..1u64 << (2 * n))
            .map(|bits| (0..n).map(|i| (bits >> (2 * i)) & 3).collect::<Vec<_>>())
            .filter(|v| {
                v.iter().sum::<u64>() == target && edges.iter().all(|&(i, j, k)| v[i] + v[j] <= k)
            })
            .collect();
        for projection in 0..1usize << n {
            let visible: Vec<_> = (0..n).filter(|i| projection & (1 << i) != 0).collect();
            let env = visible
                .iter()
                .map(|&i| (format!("x{i}"), xs[i].clone()))
                .collect();
            let sampler = UniformSampler::new(&formula, &env, Limits::default()).unwrap();
            assert!(matches!(sampler.plan.as_ref(), Plan::Pairs(_)));
            let mut expected: HashSet<Vec<_>> = solutions
                .iter()
                .map(|v| visible.iter().map(|&i| v[i]).collect())
                .collect();
            assert_eq!(sampler.count(), &BigUint::from(expected.len()));
            for rank in 0..expected.len() {
                let m = sampler.model_at(&rank.into()).unwrap();
                assert!(m.original_formula_validated);
                let tuple: Vec<_> = visible
                    .iter()
                    .map(|i| m.context_values[&format!("x{i}")].word())
                    .collect();
                assert!(expected.remove(&tuple));
            }
        }
    }

    #[test]
    fn saturated_graphs_match_exhaustive_projections() {
        check(4, &[(0, 1, 2), (1, 2, 3), (2, 3, 4), (3, 0, 3)], 6);
        check(4, &[(0, 1, 2), (1, 2, 3), (2, 3, 2), (3, 0, 3)], 5);
        check(4, &[(0, 1, 2), (2, 3, 3)], 5);
        check(4, &[(0, 1, 2), (2, 3, 3)], 6);
        check(3, &[(0, 1, 2), (1, 2, 2), (2, 0, 2)], 3);
        check(
            6,
            &[
                (0, 1, 3),
                (1, 2, 3),
                (2, 0, 3),
                (3, 4, 3),
                (4, 5, 3),
                (5, 3, 3),
            ],
            9,
        );
    }

    #[test]
    fn decline_slack_irregular_and_wrapping_sums() {
        let ring = [(0, 1, 3), (1, 2, 3), (2, 3, 3), (3, 0, 3)];
        let all = [0, 1, 2, 3];
        for (f, _) in [
            problem(&all, &ring, 5, [2, 5, 5]),
            problem(&all, &ring[..3], 6, [2, 5, 5]),
            problem(&[0, 0, 2, 3], &ring, 6, [2, 5, 5]),
            problem(&all, &ring, 6, [2, 3, 5]),
            problem(&all, &ring, 6, [2, 5, 3]),
        ] {
            let sampler = UniformSampler::new(&f, &Env::new(), Limits::default()).unwrap();
            assert!(!matches!(sampler.plan.as_ref(), Plan::Pairs(_)));
        }
    }

    #[test]
    fn full_credit_ring_has_one_free_queue() {
        let edges: Vec<_> = (0..32).map(|i| (i, (i + 1) % 32, 65535)).collect();
        for (target, expected, verdict) in [
            (1048560, 65536u64, Verdict::Sat),
            (1048561, 0, Verdict::Unsat),
        ] {
            let (f, xs) = problem(&(0..32).collect::<Vec<_>>(), &edges, target, [16, 32, 32]);
            let env = Env::from([("first".into(), xs[0].clone())]);
            let sampler = UniformSampler::new(&f, &env, Limits::default()).unwrap();
            assert_eq!(sampler.count(), &expected.into());
            if expected > 0 {
                for rank in [0u64, 65535] {
                    let m = sampler.model_at(&rank.into()).unwrap();
                    assert_eq!(m.context_values["first"].word(), rank);
                }
            }
            for seed in 1..=3 {
                assert_eq!(
                    solve_seeded(&f, &env, Limits::default(), seed).verdict,
                    verdict
                );
            }
        }
    }
}
