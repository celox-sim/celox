//! Some large encodings only admit a few projected tuples. Block a tuple
//! at a time in a private SAT database, retaining one completion of each.
use super::*;

pub(super) fn can_enumerate(size: usize, projected: usize) -> bool {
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
    if projected == 0 || !can_enumerate(size, projected) {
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

// The blocker contains one false literal per projected variable, with
// no duplicates. Keep the longest possible prefix of the current trail
// while restoring a valid pair of watches (or a single asserting literal).
fn block_tuple(solver: &mut Sat, mut clause: Vec<Lit>, b: &mut Budget) -> Res<bool> {
    b.tick(1 + clause.len() as u64)?;
    let level = |lit: Lit| solver.levels[lit.unsigned_abs() as usize];
    clause.retain(|&lit| level(lit) != 0);
    if clause.is_empty() {
        return Ok(false);
    }
    if solver.clauses.len() >= b.limits.max_clauses {
        return Err("uniform blocking-clause budget exhausted".into());
    }
    for i in 0..clause.len().min(2) {
        let best = (i..clause.len()).max_by_key(|&j| level(clause[j])).unwrap();
        clause.swap(i, best);
    }
    let first = clause[0];
    let top = level(first);
    let second = clause.get(1).map_or(0, |&lit| level(lit));
    // A tie leaves both watches unset. Otherwise the highest literal
    // becomes forced exactly at the second-highest decision level.
    solver.backtrack(second.min(top - 1), b)?;
    let id = solver.clauses.len();
    solver.clauses.push(clause);
    solver.attach(id);
    Ok(top == second || solver.enqueue(first, Some(id)))
}

impl Dpll {
    // SAT blockers only need the selected columns and the literals present
    // in each clause. They can handle more inputs than the dense masks.
    pub(super) fn sparse(
        formula: &Term,
        inputs: &[&str],
        selected: &HashSet<&str>,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        let projected = inputs
            .iter()
            .enumerate()
            .filter_map(|(i, name)| selected.contains(*name).then_some(i))
            .collect::<Vec<_>>();
        if !can_enumerate(inputs.len(), projected.len()) {
            return Ok(None);
        }
        let Some(rows) = factors(formula, inputs, b)? else {
            return Ok(None);
        };
        Self::enumerate(formula, inputs, rows, projected, b)
    }

    pub(super) fn enumerate(
        formula: &Term,
        inputs: &[&str],
        rows: Vec<Literals>,
        projected: Vec<usize>,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        let n = inputs.len();
        if rows.len() >= b.limits.max_clauses || b.limits.max_terms == 0 {
            return Ok(None);
        }
        let mut clauses = Vec::with_capacity(rows.len() + 1);
        clauses.push(vec![TRUE]);
        for row in rows {
            b.tick(1 + row.len() as u64)?;
            clauses.push(
                row.into_iter()
                    .map(|(i, pos)| {
                        let lit = i as Lit + 2;
                        if pos { lit } else { -lit }
                    })
                    .collect(),
            );
        }
        let mut solver = Sat::new(n + 1, clauses);
        let mut models = Vec::new();
        let words = n.div_ceil(64);
        // Above the dense mask width there is no recursive search to
        // reserve space for. Bound both the number of SAT calls and the
        // retained full witnesses independently.
        let cap = if n > 2048 { 4096 } else { 256 };
        let limit = cap.min((b.limits.max_clauses - 1) / words);
        loop {
            match solver.run_slice_assuming(b, u64::MAX, &[])? {
                Search::Complete(Verdict::Unsat) => break,
                Search::Complete(Verdict::Sat) if models.len() < limit => {}
                // A truncated enumeration never supplies a count or a rank.
                _ => return Ok(None),
            }
            b.tick(n as u64)?;
            let mut model = vec![0u64; words];
            for i in 0..n {
                if truth(&solver.values, i as Lit + 2) > 0 {
                    model[i / 64] |= 1 << (i % 64);
                }
            }
            let blocking = projected
                .iter()
                .map(|&i| {
                    let lit = i as Lit + 2;
                    if truth(&solver.values, lit) > 0 {
                        -lit
                    } else {
                        lit
                    }
                })
                .collect();
            models.push(model.into_boxed_slice());
            if !block_tuple(&mut solver, blocking, b)? {
                break;
            }
        }
        Ok(Some(Self {
            replay: replay::Replay::new(formula, b)?,
            names: inputs.iter().map(|x| x.to_string()).collect(),
            definitions: Vec::new(),
            words: 1 + models.len() * words,
            root: 0,
            nodes: vec![Node {
                count: models.len().into(),
                kind: Kind::Models(models),
            }],
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blockers_preserve_all_projections_across_implied_and_free_decisions() {
        // The first two variables always move together. The fourth has
        // a one-way implication, the fifth is free and the sixth fixed.
        let clauses = vec![
            vec![1, -2],
            vec![-1, 2],
            vec![2, 3, 4],
            vec![-3, 4],
            vec![-6],
        ];
        for mask in 0u32..64 {
            let expected = (0u32..64)
                .filter(|&bits| {
                    clauses.iter().all(|row| {
                        row.iter().any(|&lit: &Lit| {
                            (bits & (1 << (lit.unsigned_abs() - 1)) != 0) == (lit > 0)
                        })
                    })
                })
                .map(|bits| bits & mask)
                .collect::<HashSet<_>>();
            let mut budget = Budget {
                limits: Limits::default(),
                start: Instant::now(),
                work: 0,
                time_check_in: 0,
            };
            let mut solver = Sat::new(6, clauses.clone());
            let mut seen = HashSet::new();
            while solver.run_slice(&mut budget, u64::MAX).unwrap() == Search::Complete(Verdict::Sat)
            {
                let mut tuple = 0;
                let mut clause = Vec::new();
                for lit in 1..=6 {
                    let bit = 1 << (lit - 1);
                    if mask & bit != 0 {
                        if truth(&solver.values, lit) > 0 {
                            tuple |= bit;
                            clause.push(-lit);
                        } else {
                            clause.push(lit);
                        }
                    }
                }
                assert!(seen.insert(tuple), "repeated tuple for mask {mask}");
                if !block_tuple(&mut solver, clause, &mut budget).unwrap() {
                    break;
                }
            }
            assert_eq!(seen, expected);
        }
    }

    #[test]
    fn search_first_keeps_the_diagram_fallback_for_large_projections() {
        for (size, shown, forced) in [(256, 2, 1), (1025, 15, 5), (3073, 2, 1)] {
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
    fn sparse_enumeration_needs_space_for_every_witness() {
        let labels = (0..2049).map(|i| format!("v{i}")).collect::<Vec<_>>();
        let names = labels.iter().map(String::as_str).collect::<Vec<_>>();
        let selected = HashSet::from([names[0], names[2048]]);
        let first = crate::var(labels[0].clone(), Sort::Bool);
        let last = crate::var(labels[2048].clone(), Sort::Bool);
        let or = |x, y| crate::node(Sort::Bool, "or", vec![x, y]);
        // Normalization must preserve both ends of the input range,
        // remove duplicate literals and ignore the tautology.
        let formula = crate::and(
            or(first.clone(), or(last.clone(), last.clone())),
            or(first.clone(), crate::not(first)),
        );
        let compile = |slots| {
            let mut b = Budget {
                limits: Limits {
                    max_clauses: 1 + slots * names.len().div_ceil(64),
                    ..Limits::default()
                },
                start: Instant::now(),
                work: 0,
                time_check_in: 0,
            };
            Dpll::sparse(&formula, &names, &selected, &mut b).unwrap()
        };
        assert!(compile(2).is_none());
        let tree = compile(3).unwrap();
        assert_eq!(tree.count(), &3u8.into());
        let mut seen = HashSet::new();
        for rank in 0..3u8 {
            let m = tree.unrank(&rank.into());
            let pair = (
                m["v0"] == Scalar::Bool(true),
                m["v2048"] == Scalar::Bool(true),
            );
            assert!(pair.0 || pair.1);
            assert!(seen.insert(pair));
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
