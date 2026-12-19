//! Static blocked-clause elimination on hidden variables only.
//! Adapted from Ganak v2.10.1, src/bce.cpp (MIT, see LICENSE-GANAK).
//! Unlike dynamic blocking during search, this is a certificate that
//! every projected tuple extends to a model of the whole formula.
use super::*;

pub(super) struct Blocked {
    visible: Vec<usize>,
    rows: Vec<Literals>,
    undo: Vec<(usize, usize, bool)>,
}

impl Blocked {
    pub(super) fn unrank(&self, rank: &BigUint, bits: &mut [bool]) {
        for (i, &v) in self.visible.iter().enumerate() {
            bits[v] = rank.bit(i as u64);
        }
        // If a deleted clause is false, flip its blocking literal. Every
        // remaining clause containing the opposite literal then has another
        // true literal, since the corresponding resolvent was tautological.
        for &(id, x, sign) in self.undo.iter().rev() {
            if !self.rows[id].iter().any(|&(v, p)| bits[v] == p) {
                bits[x] = sign;
            }
        }
    }
}

impl Dpll {
    pub(super) fn blocked(
        formula: &Term,
        names: &[&str],
        selected: &HashSet<&str>,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        let Some(rows) = factors(formula, names, b)? else {
            return Ok(None);
        };
        let mut occurrences = vec![Vec::new(); 2 * names.len()];
        let mut queue = Vec::new();
        let mut words = names.len().div_ceil(64) + selected.len() + 3 * rows.len();
        let mut visible = Vec::new();
        for (i, &name) in names.iter().enumerate() {
            if selected.contains(name) {
                visible.push(i);
            }
        }
        for (id, row) in rows.iter().enumerate() {
            b.tick(1 + row.len() as u64)?;
            words += 2 * row.len();
            if words > b.limits.max_clauses || row.iter().all(|&(x, _)| selected.contains(names[x]))
            {
                return Ok(None);
            }
            for &(x, sign) in row {
                occurrences[2 * x + usize::from(sign)].push(id);
                if !selected.contains(names[x]) {
                    queue.push((id, x, sign, 0));
                }
            }
        }
        let mut watched = vec![Vec::new(); rows.len()];
        let mut deleted = vec![false; rows.len()];
        let mut undo = Vec::with_capacity(rows.len());
        let stop = b.work + (b.limits.max_work - b.work) / 4;
        // For each candidate retain one clause preventing deletion.
        // Occurrence lists never grow, so each cursor only moves forward.
        'candidate: while let Some((id, x, sign, next)) = queue.pop() {
            if b.work >= stop {
                return Ok(None);
            }
            b.tick(1)?;
            if deleted[id] {
                continue;
            }
            let opposite = &occurrences[2 * x + usize::from(!sign)];
            for (k, &other) in opposite.iter().enumerate().skip(next) {
                b.tick(1)?;
                if deleted[other] {
                    continue;
                }
                let row = &rows[id];
                b.tick((rows[other].len() * (1 + row.len().ilog2() as usize)) as u64)?;
                if !rows[other]
                    .iter()
                    .any(|&(y, p)| y != x && row.binary_search(&(y, !p)).is_ok())
                {
                    watched[other].push((id, x, sign, k + 1));
                    continue 'candidate;
                }
            }
            deleted[id] = true;
            undo.push((id, x, sign));
            queue.append(&mut watched[id]);
        }
        if undo.len() != rows.len() || b.limits.max_terms == 0 {
            return Ok(None);
        }
        let count = BigUint::from(1u8) << visible.len();
        let plan = Blocked {
            visible,
            rows,
            undo,
        };
        Ok(Some(Self {
            replay: replay::Replay::new(formula, b)?,
            names: names.iter().map(|s| s.to_string()).collect(),
            definitions: Vec::new(),
            nodes: vec![Node {
                count,
                kind: Kind::Blocked(Box::new(plan)),
            }],
            root: 0,
            words,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_hidden_bits_in_reverse_without_changing_visible_ranks() {
        let names = ["a", "b", "free", "x", "y"];
        let [a, b, _, x, y] = names.map(|s| crate::var(s.into(), Sort::Bool));
        let or = |p, q| crate::node(Sort::Bool, "or", vec![p, q]);
        // x must equal a. A clause using x may prevent removal of its
        // definition until the pure y clause is gone.
        let formula = crate::and(
            or(or(crate::not(x.clone()), b.clone()), y),
            crate::and(
                or(a.clone(), crate::not(x.clone())),
                or(crate::not(a.clone()), x.clone()),
            ),
        );
        let mut budget = Budget {
            limits: Limits::default(),
            start: Instant::now(),
            work: 0,
            time_check_in: 0,
        };
        let selected = HashSet::from(["a", "b", "free"]);
        let tree = Dpll::blocked(&formula, &names, &selected, &mut budget)
            .unwrap()
            .unwrap();
        assert_eq!(tree.count(), &8u8.into());
        for rank in 0..8u8 {
            let model = tree.unrank(&rank.into());
            let [a, b, free, x, y] = names.map(|s| model[s] == Scalar::Bool(true));
            assert_eq!((a, b, free), (rank & 1 != 0, rank & 2 != 0, rank & 4 != 0));
            assert!(x == a && (!x || b || y));
        }
        // Forcing x or requiring a visible literal rejects some ranks.
        for constraint in [x, a] {
            assert!(
                Dpll::blocked(
                    &crate::and(formula.clone(), constraint),
                    &names,
                    &selected,
                    &mut budget
                )
                .unwrap()
                .is_none()
            );
        }
    }
}
