//! Propagate forced hidden bits as functions of the projected inputs.
//! A successful pass solves every clause, including any that are not
//! part of a gate definition.
use super::*;

impl Buckets {
    pub(super) fn propagate(
        formula: &Term,
        names: &[&str],
        projected: usize,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        let Some(rows) = dpll::factors(formula, names, b)? else {
            return Ok(None);
        };
        let size = names.len();
        let mut builder = Builder::new(size);
        let mut order = (0..size).collect::<Vec<_>>();
        // Store the condition for false to match reverse witness replay.
        // The last root is the constraint on projected assignments.
        let mut roots = vec![None; size + 1];
        roots[size] = Some(YES);
        for (x, r) in roots.iter_mut().enumerate().take(projected) {
            *r = Some(builder.branch(x, YES, NO, b)?);
        }
        let mut pending = rows.iter().collect::<Vec<_>>();
        // Collect temporary functions before sifting. Double the next
        // threshold with the live size to bound passes on growing circuits.
        let mut sift_at = 2000;
        while !pending.is_empty() {
            b.tick(size as u64)?;
            let mut next = Vec::new();
            let mut allowed = vec![[YES; 2]; size];
            let mut waiting = Vec::new();
            'row: for row in pending {
                b.tick(1 + row.len() as u64)?;
                let mut missing = None;
                for &(x, pos) in row {
                    if roots[x].is_none() && missing.replace((x, pos)).is_some() {
                        next.push(row);
                        continue 'row;
                    }
                }
                let residual = known_literals(&mut builder, &roots, row, b)?;
                if residual == YES {
                    continue;
                }
                if let Some((x, pos)) = missing {
                    // Only the value falsifying this literal requires the
                    // disjunction of the other terms to hold.
                    let side = &mut allowed[x][usize::from(!pos)];
                    *side = builder.ite([*side, residual, NO], b)?;
                    waiting.push((x, row));
                } else {
                    roots[size] = Some(builder.ite([roots[size].unwrap(), residual, NO], b)?);
                }
            }
            let mut progress = false;
            for (x, [low, high]) in allowed.iter().copied().enumerate().skip(projected) {
                if low == YES && high == YES {
                    continue;
                }
                // Disjoint cofactors prove at most one value works. The
                // union excludes inputs on which neither choice works.
                if builder.ite([low, high, NO], b)? == NO {
                    roots[x] = Some(low);
                    let valid = builder.ite([low, YES, high], b)?;
                    roots[size] = Some(builder.ite([roots[size].unwrap(), valid, NO], b)?);
                    progress = true;
                }
            }
            next.extend(
                waiting
                    .into_iter()
                    .filter_map(|(x, row)| roots[x].is_none().then_some(row)),
            );
            // Remaining ambiguity must go to a complete solver. Only
            // unconstrained hidden bits may keep the default false value.
            if !progress
                && !next.is_empty()
                && !propagate_pairs(&mut builder, &mut roots, &mut allowed, &next, b)?
            {
                return Ok(None);
            }
            pending = next;
            if builder.unique.len() >= sift_at && !pending.is_empty() {
                builder.collect(&mut roots, b)?;
                if builder.unique.len() >= sift_at {
                    sift::reorder(&mut builder, &mut roots, &mut order[..projected], b)?;
                    sift_at = 2 * builder.unique.len().max(1000);
                }
                sift_at = sift_at.max(builder.unique.len() + 1000);
            }
        }
        let root = roots.pop().unwrap().unwrap();
        let graph = Graph::compact(&builder.nodes, root, &(0..size).collect::<Vec<_>>(), b)?;
        let diagram = Diagram::counted(graph, None, projected, b)?;
        builder.collect(&mut roots[projected..], b)?;
        let choices = roots
            .into_iter()
            .enumerate()
            .skip(projected)
            .filter_map(|(x, r)| r.map(|id| (x, id)))
            .collect();
        let result = Self {
            replay: replay::Replay::new(formula, b)?,
            names: order.into_iter().map(|i| names[i].to_string()).collect(),
            diagram,
            nodes: builder.nodes,
            choices,
        };
        Ok((result.storage().0 <= b.limits.max_terms).then_some(result))
    }
}

fn known_literals(
    builder: &mut Builder,
    roots: &[Option<usize>],
    row: &dpll::Literals,
    b: &mut Budget,
) -> Res<usize> {
    let mut residual = NO;
    for &(x, pos) in row {
        if let Some(id) = roots[x] {
            residual = builder.ite(
                if pos {
                    [id, residual, YES]
                } else {
                    [id, YES, residual]
                },
                b,
            )?;
        }
    }
    Ok(residual)
}

// For a clause (r OR x OR y), setting x false requires r or
// permission to set y true. These are necessary conditions. Keep the
// original rows to check them again after assigning any forced bits.
fn propagate_pairs(
    builder: &mut Builder,
    roots: &mut [Option<usize>],
    allowed: &mut [[usize; 2]],
    rows: &[&dpll::Literals],
    b: &mut Budget,
) -> Res<bool> {
    let mut pairs = Vec::new();
    for row in rows {
        b.tick(1 + row.len() as u64)?;
        let mut unknown = row.iter().copied().filter(|&(x, _)| roots[x].is_none());
        let (Some(x), Some(y), None) = (unknown.next(), unknown.next(), unknown.next()) else {
            continue;
        };
        let residual = known_literals(builder, roots, row, b)?;
        pairs.push((x, y, residual));
    }
    // Prefer smaller root IDs, which precede their parents in the DAG.
    pairs.sort_by_key(|&(_, _, r)| r);
    loop {
        // Use one snapshot per pass. Chaining updates in clause order
        // can build enormous functions before discovering a forced bit.
        b.tick((pairs.len() + allowed.len()) as u64)?;
        let old = allowed.to_vec();
        let mut changed = false;
        for &(left, right, residual) in &pairs {
            for ((x, pos), (y, sign)) in [(left, right), (right, left)] {
                let req = old[y][usize::from(sign)];
                if req == YES {
                    continue;
                }
                let needed = builder.ite([residual, YES, req], b)?;
                let side = &mut allowed[x][usize::from(!pos)];
                let id = builder.ite([*side, needed, NO], b)?;
                changed |= id != *side;
                *side = id;
            }
        }
        if !changed {
            return Ok(false);
        }
        let mut progress = false;
        for (x, &[low, high]) in allowed.iter().enumerate() {
            if roots[x].is_none() && builder.ite([low, high, NO], b)? == NO {
                roots[x] = Some(low);
                progress = true;
            }
        }
        if progress {
            return Ok(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{and, node, not, var};

    #[test]
    fn implications_force_hidden_pairs_but_do_not_hide_conflicts() {
        let names = ["a", "b", "x", "y"];
        let [a, d, x, y] = names.map(|s| var(s.into(), Sort::Bool));
        let or = |p, q| node(Sort::Bool, "or", vec![p, q]);
        let mut b = Budget {
            limits: Limits::default(),
            work: 0,
            time_check_in: 0,
            start: Instant::now(),
        };
        // a => x => y => a. Each one-bit condition alone leaves
        // its hidden bit undetermined for one polarity of a.
        let chain = [
            or(not(a.clone()), x.clone()),
            or(not(x.clone()), y.clone()),
            or(not(y.clone()), a.clone()),
        ]
        .into_iter()
        .reduce(and)
        .unwrap();
        let plan = Buckets::propagate(&chain, &names, 2, &mut b)
            .unwrap()
            .unwrap();
        assert_eq!(plan.count(), &4u8.into());
        for rank in 0..4u8 {
            let m = plan.unrank(&rank.into());
            assert_eq!(m["x"], m["a"]);
            assert_eq!(m["y"], m["a"]);
        }
        // Neither x nor y can satisfy the extra row if a is true
        // and b is false. It must survive even if a bit was forced.
        let formula = and(chain, or(d, or(not(x), not(y))));
        let plan = Buckets::propagate(&formula, &names, 2, &mut b)
            .unwrap()
            .unwrap();
        assert_eq!(plan.count(), &3u8.into());
        let mut seen = HashSet::new();
        for rank in 0..3u8 {
            let m = plan.unrank(&rank.into());
            assert_eq!(m["x"], m["a"]);
            assert_eq!(m["y"], m["a"]);
            let pair = (m["a"] == Scalar::Bool(true), m["b"] == Scalar::Bool(true));
            assert_ne!(pair, (true, false));
            assert!(seen.insert(pair));
        }
    }

    #[test]
    fn propagate_forced_bits_only_and_check_every_constraint() {
        let mut b = Budget {
            limits: Limits::default(),
            work: 0,
            time_check_in: 0,
            start: Instant::now(),
        };
        let names = ["a", "b", "g", "h"];
        let [a, d, g, h] = names.map(|s| var(s.into(), Sort::Bool));
        let or = |x, y| node(Sort::Bool, "or", vec![x, y]);
        // a implies h. If a is false either h works and a later clause
        // could require the other choice, so abandon the partial plan.
        let implication = or(not(a.clone()), h.clone());
        assert!(
            Buckets::propagate(&implication, &names, 2, &mut b)
                .unwrap()
                .is_none()
        );
        // h = a, g = !h. Also require (b or h) and (a or !b).
        // Only (1,0) and (1,1) survive.
        let f = [
            implication,
            or(a.clone(), not(h.clone())),
            or(g.clone(), h.clone()),
            or(not(g), not(h.clone())),
            or(d.clone(), h),
            or(a, not(d)),
        ]
        .into_iter()
        .reduce(and)
        .unwrap();
        let plan = Buckets::propagate(&f, &names, 2, &mut b).unwrap().unwrap();
        assert_eq!(plan.count(), &2u8.into());
        let mut seen = HashSet::new();
        for rank in 0..2u8 {
            let m = plan.unrank(&rank.into());
            assert_eq!(m["a"], Scalar::Bool(true));
            assert_eq!(m["h"], Scalar::Bool(true));
            assert_eq!(m["g"], Scalar::Bool(false));
            assert!(seen.insert(m["b"] == Scalar::Bool(true)));
        }
    }
}
