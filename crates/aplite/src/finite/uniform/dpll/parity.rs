//! Recover complete XOR encodings from CNF and rank their affine solutions.
use super::*;

struct Pivot {
    index: u16,
    rhs: bool,
    others: Box<[u16]>,
}

pub(super) struct Parity {
    free: Vec<u16>,
    pivots: Vec<Pivot>,
}

impl Parity {
    pub(super) fn unrank(&self, rank: &BigUint, bits: &mut [bool]) {
        for (i, &index) in self.free.iter().enumerate() {
            bits[index as usize] = rank.bit(i as u64);
        }
        // Free hidden bits stay false. Recover projected pivots first,
        // then complete one hidden witness.
        for p in self.pivots.iter().rev() {
            bits[p.index as usize] = p.others.iter().fold(p.rhs, |v, &i| v ^ bits[i as usize]);
        }
    }
}

// A clause forbids exactly the assignment with its negative bits set.
// A k-bit parity equation forbids 2^(k-1) DISTINCT such assignments,
// all of the same parity. Never infer an equation from a partial block.
fn equations<const N: usize>(
    rows: &[Clause<N>],
    b: &mut Budget,
) -> Res<Option<Vec<(Mask<N>, bool)>>> {
    let Some(first) = rows.first() else {
        return Ok(None);
    };
    b.tick(rows.len() as u64)?;
    if first.vars().len() > 1 && !rows[1..].iter().any(|c| c.vars() == first.vars()) {
        return Ok(None);
    }
    let mut seen = HashSet::new();
    let mut blocks = HashMap::new();
    let mut equations = Vec::new();
    for &c in rows {
        b.tick(1)?;
        if !seen.insert(c) {
            continue;
        }
        let vars = c.vars();
        let rhs = c.neg.len().is_multiple_of(2);
        let (value, count) = blocks.entry(vars).or_insert_with(|| {
            equations.push((vars, rhs));
            (rhs, 0usize)
        });
        if *value != rhs {
            return Ok(None);
        }
        *count += 1;
    }
    for (vars, (_, count)) in blocks {
        if 1usize.checked_shl(vars.len() - 1) != Some(count) {
            return Ok(None);
        }
    }
    Ok(Some(equations))
}

impl<const N: usize> Compiler<'_, N> {
    pub(super) fn parity(&mut self, rows: &[Clause<N>], inputs: usize) -> Res<Option<usize>> {
        let Some(mut matrix) = equations(rows, self.b)? else {
            return Ok(None);
        };
        let mut plan = Parity {
            free: Vec::new(),
            pivots: Vec::new(),
        };
        // Eliminate hidden columns first. The remaining constraints only
        // involve projected bits. Every setting of their free columns
        // determines a different tuple with at least one extension.
        let projected = self.projected;
        let hidden = (0..inputs).filter(|&i| !projected.overlaps(Mask::bit(i)));
        for i in hidden.chain(projected.indices()) {
            let bit = Mask::bit(i);
            self.b.tick(1 + (2 * N * matrix.len()) as u64)?;
            let Some(j) = matrix.iter().position(|(vars, _)| vars.overlaps(bit)) else {
                if projected.overlaps(bit) {
                    plan.free.push(i as u16);
                }
                continue;
            };
            let (pivot, rhs) = matrix.swap_remove(j);
            for (vars, value) in &mut matrix {
                if vars.overlaps(bit) {
                    *vars = Mask(std::array::from_fn(|k| vars.0[k] ^ pivot.0[k]));
                    *value ^= rhs;
                }
            }
            self.b.tick(pivot.len() as u64)?;
            self.words += 1 + pivot.len().div_ceil(4) as usize;
            if self.words > self.b.limits.max_clauses {
                return Err("uniform parity storage limit exceeded".into());
            }
            plan.pivots.push(Pivot {
                index: i as u16,
                rhs,
                others: pivot.without(bit).indices().map(|k| k as u16).collect(),
            });
        }
        if matrix.iter().any(|&(_, rhs)| rhs) {
            return Ok(Some(DEAD));
        }
        self.words += plan.free.len().div_ceil(4);
        let count = BigUint::from(1u8) << plan.free.len();
        self.push(count, Kind::Parity(Box::new(plan))).map(Some)
    }
}
