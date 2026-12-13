//! Some large encodings only admit a few projected tuples. Block a tuple
//! at a time in a private SAT database, retaining one completion of each.
use super::*;

fn can_enumerate(size: usize, projected: usize) -> bool {
    size >= 256 && projected <= 64
}

// Dense encodings or many forced visible bits can leave few tuples even
// when eliminating hidden gates creates a large diagram. This only orders
// two bounded attempts. Neither the estimate nor a partial enumeration
// can supply a count.
pub(in crate::finite::uniform) fn prefer_search(
    formula: &Term,
    size: usize,
    projected: usize,
    selected: &HashSet<&str>,
    b: &mut Budget,
) -> Res<bool> {
    if size > 2048 || projected == 0 || !can_enumerate(size, projected) {
        return Ok(false);
    }
    let mut pending = vec![formula];
    let mut seen = HashSet::new();
    let mut forced = HashSet::new();
    let mut clauses = 0;
    while let Some(t) = pending.pop() {
        b.tick(1)?;
        if !seen.insert(t) || t.0.op == "true" {
            continue;
        }
        if t.0.op == "and" {
            pending.extend(&t.0.args);
            continue;
        }
        clauses += 1;
        let v = if t.0.op == "not" { &t.0.args[0] } else { t };
        if let Some(name) = v.0.op.strip_prefix('@')
            && selected.contains(name)
        {
            forced.insert(name);
        }
        if clauses >= 3 * size || 3 * forced.len() >= projected {
            return Ok(true);
        }
    }
    Ok(false)
}

impl<const N: usize> Compiler<'_, N> {
    pub(super) fn enumerate(&mut self, rows: &[Clause<N>], n: usize) -> Res<Option<usize>> {
        if !can_enumerate(n, self.projected.len() as usize)
            || rows.len() >= self.b.limits.max_clauses
        {
            return Ok(None);
        }
        let mut clauses = Vec::with_capacity(rows.len() + 1);
        clauses.push(vec![TRUE]);
        for c in rows {
            self.b.tick(1 + c.vars().len() as u64)?;
            clauses.push(
                c.vars()
                    .indices()
                    .map(|i| {
                        let lit = i as Lit + 2;
                        if c.pos.overlaps(Mask::bit(i)) {
                            lit
                        } else {
                            -lit
                        }
                    })
                    .collect(),
            );
        }
        let mut solver = Sat::new(n + 1, clauses);
        let mut models = Vec::new();
        let words = n.div_ceil(64);
        let limit = 256.min((self.b.limits.max_clauses - self.words) / words);
        loop {
            match solver.run_slice_assuming(self.b, u64::MAX, &[])? {
                Search::Complete(Verdict::Unsat) => break,
                Search::Complete(Verdict::Sat) if models.len() < limit => {}
                // A truncated enumeration never supplies a count or a rank.
                _ => return Ok(None),
            }
            self.b.tick(n as u64)?;
            let mut model = vec![0u64; words];
            let mut blocking = Vec::new();
            for i in 0..n {
                let lit = i as Lit + 2;
                let set = truth(&solver.values, lit) > 0;
                if set {
                    model[i / 64] |= 1 << (i % 64);
                }
                if self.projected.overlaps(Mask::bit(i)) {
                    blocking.push(if set { -lit } else { lit });
                }
            }
            models.push(model.into_boxed_slice());
            solver.backtrack(0, self.b)?;
            if !prepared::add_blocking_clause(&mut solver, blocking, self.b)? {
                break;
            }
        }
        if models.is_empty() {
            return Ok(Some(DEAD));
        }
        self.words += models.len() * words;
        self.push(models.len().into(), Kind::Models(models))
            .map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_first_keeps_the_diagram_fallback_for_large_projections() {
        for (size, shown, forced) in [(256, 2, 1), (1025, 15, 5)] {
            // Setting the last visible bit frees every hidden bit. Clearing
            // it admits just one completion, but carries the same mass.
            let vars = (0..size)
                .map(|i| crate::var(format!("v{i}"), Sort::Bool))
                .collect::<Vec<_>>();
            let projection = (0..shown)
                .map(|i| (format!("v{i}"), vars[i].clone()))
                .collect();
            let gate = &vars[shown - 1];
            let mut terms = vars[..forced].to_vec();
            for (i, v) in vars.iter().enumerate().skip(1) {
                let other = if i < shown { &vars[0] } else { gate };
                terms.push(crate::node(
                    Sort::Bool,
                    "or",
                    vec![v.clone(), other.clone()],
                ));
            }
            let formula = terms
                .chunks(32)
                .map(|c| c.iter().cloned().reduce(crate::and).unwrap())
                .reduce(crate::and)
                .unwrap();
            let sampler = UniformSampler::new(&formula, &projection, Limits::default()).unwrap();
            let count = 1usize << (shown - forced);
            assert_eq!(sampler.count(), &BigUint::from(count));
            if count <= 256 {
                assert!(matches!(sampler.plan.as_ref(), Plan::Dpll(_)));
            } else {
                // Too many tuples to enumerate and too many inputs for
                // recursive search. Bucket elimination must still run.
                assert!(matches!(sampler.plan.as_ref(), Plan::Buckets(_)));
            }
            let first = sampler.model_at(&BigUint::ZERO).unwrap();
            let last = sampler.model_at(&(count - 1).into()).unwrap();
            assert_ne!(first.context_values, last.context_values);
        }
    }

    #[test]
    fn only_complete_projected_sets_can_supply_ranks() {
        // Constrain only hidden variables. Each visible pattern has many
        // completions. Eight visible bits hit the cap, nine exceed it.
        let labels = (0..256).map(|i| format!("v{i}")).collect::<Vec<_>>();
        let names = labels.iter().map(String::as_str).collect::<Vec<_>>();
        let h = crate::var(labels[255].clone(), Sort::Bool);
        let g = crate::var(labels[254].clone(), Sort::Bool);
        let f = crate::node(Sort::Bool, "or", vec![h, g]);
        for shown in [8, 9] {
            let selected = names[..shown].iter().copied().collect();
            let mut budget = Budget {
                limits: Limits::default(),
                start: Instant::now(),
                work: 0,
                time_check_in: 0,
            };
            let tree = Dpll::compile::<2>(&f, &names, &selected, &mut budget)
                .unwrap()
                .unwrap();
            assert_eq!(tree.count(), &BigUint::from(1usize << shown));
            assert_eq!(
                matches!(tree.nodes[tree.root].kind, Kind::Models(_)),
                shown == 8
            );
            let mut seen = HashSet::new();
            for i in 0..1usize << shown {
                let m = tree.unrank(&i.into());
                assert!(m["v254"] == Scalar::Bool(true) || m["v255"] == Scalar::Bool(true));
                let tuple = names[..shown]
                    .iter()
                    .map(|&name| m[name] == Scalar::Bool(true))
                    .collect::<Vec<_>>();
                assert!(seen.insert(tuple));
            }
        }
    }
}
