//! Some large encodings only admit a few projected tuples. Block a tuple
//! at a time in a private SAT database, retaining one completion of each.
use super::*;

impl<const N: usize> Compiler<'_, N> {
    pub(super) fn enumerate(&mut self, rows: &[Clause<N>], n: usize) -> Res<Option<usize>> {
        if n < 256 || self.projected.len() > 64 || rows.len() >= self.b.limits.max_clauses {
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
