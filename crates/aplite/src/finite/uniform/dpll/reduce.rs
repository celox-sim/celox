//! Bounded resolution with witness reconstruction. Hidden variables can
//! always be quantified out. A projected variable needs a uniqueness proof.
use super::*;

pub(super) struct Definition {
    index: usize,
    // Set the eliminated bit if any positive clause needs it to be true.
    positive: Vec<Vec<(u16, bool)>>,
}

impl Definition {
    pub(super) fn restore(&self, bits: &mut [bool]) {
        bits[self.index] = self.positive.iter().any(|clause| {
            clause
                .iter()
                .all(|&(i, negative)| bits[i as usize] == negative)
        });
    }
}

impl<const N: usize> Compiler<'_, N> {
    // If x can be both true and false, each incident clause must hold
    // without x. A conflict after deleting both signs of x proves it
    // is determined. Restrict this proof to the remaining projection:
    // different hidden witnesses must never change a reconstructed tuple.
    fn determined(&mut self, rows: impl Iterator<Item = Clause<N>>, bit: Mask<N>) -> Res<bool> {
        let mut residual = rows
            .filter(|c| c.vars().without(self.projected) == Mask::EMPTY)
            .map(|c| Clause {
                pos: c.pos.without(bit),
                neg: c.neg.without(bit),
            })
            .collect();
        let mut fixed = Mask::EMPTY;
        let mut ones = Mask::EMPTY;
        Ok(!self.propagate(&mut residual, &mut fixed, &mut ones)?)
    }

    fn eliminate(&mut self, rows: &mut Vec<Clause<N>>, i: usize) -> Res<Option<Definition>> {
        let bit = Mask::bit(i);
        self.b.tick(1 + rows.len() as u64)?;
        let mut positive = Vec::new();
        let mut negative = Vec::new();
        for &c in rows.iter() {
            if c.pos.overlaps(bit) {
                positive.push(c);
            }
            if c.neg.overlaps(bit) {
                negative.push(c);
            }
        }
        let removed = positive.len() + negative.len();
        if removed == 0 || positive.len().saturating_mul(negative.len()) > 512 {
            return Ok(None);
        }
        if self.projected.overlaps(bit)
            && !self.determined(positive.iter().chain(&negative).copied(), bit)?
        {
            return Ok(None);
        }
        // Each pair forbids precisely the residual assignments that
        // would force opposite values for the same bit.
        let mut added = Vec::new();
        let mut seen = HashSet::new();
        self.b.tick((positive.len() * negative.len()) as u64)?;
        for p in &positive {
            for n in &negative {
                let pos = p.pos.without(bit).union(n.pos);
                let neg = n.neg.without(bit).union(p.neg);
                let c = Clause { pos, neg };
                if !pos.overlaps(neg) && seen.insert(c) {
                    added.push(c);
                    if added.len() > removed {
                        return Ok(None);
                    }
                }
            }
        }
        let mut def = Definition {
            index: i,
            positive: Vec::new(),
        };
        for c in positive {
            let vars = c.vars().without(bit);
            self.b.tick(1 + vars.len() as u64)?;
            self.words += 1 + vars.len().div_ceil(2) as usize;
            if self.words > self.b.limits.max_clauses {
                return Err("uniform reconstruction storage limit exceeded".into());
            }
            def.positive.push(
                vars.indices()
                    .map(|j| (j as u16, c.neg.overlaps(Mask::bit(j))))
                    .collect(),
            );
        }
        self.projected = self.projected.without(bit);
        rows.retain(|c| !c.vars().overlaps(bit));
        rows.extend(added);
        Ok(Some(def))
    }

    pub(super) fn reduced_root(
        &mut self,
        mut rows: Vec<Clause<N>>,
        inputs: usize,
        defs: &mut Vec<Definition>,
    ) -> Res<usize> {
        let mut fixed = Mask::EMPTY;
        let mut ones = Mask::EMPTY;
        // Propagation can expose new definitions after resolution. Bound
        // passes and pair products, and never increase the clause count.
        for _ in 0..16 {
            if !self.propagate(&mut rows, &mut fixed, &mut ones)? {
                return Ok(DEAD);
            }
            let mut unique = HashSet::new();
            rows.retain(|c| unique.insert(*c));
            let mut occurrences = vec![(0usize, 0usize); inputs];
            let mut binary = Mask::EMPTY;
            for c in rows.iter() {
                self.b.tick(1 + c.vars().len() as u64)?;
                if c.vars().len() == 2 {
                    binary = binary.union(c.vars());
                }
                for i in c.pos.indices() {
                    occurrences[i].0 += 1;
                }
                for i in c.neg.indices() {
                    occurrences[i].1 += 1;
                }
            }
            let mut candidates = Vec::new();
            for (i, (p, n)) in occurrences.into_iter().enumerate() {
                let bit = Mask::bit(i);
                let visible = self.projected.overlaps(bit);
                if p + n > 0 && (!visible || (binary.overlaps(bit) && p.min(n) > 0)) {
                    candidates.push((visible, p.saturating_mul(n), i));
                }
            }
            candidates.sort_unstable();
            let before = defs.len();
            for (_, _, i) in candidates {
                if let Some(def) = self.eliminate(&mut rows, i)? {
                    defs.push(def);
                }
            }
            if defs.len() == before {
                break;
            }
        }
        self.solve(rows, self.projected, fixed, ones, 0)
    }
}
