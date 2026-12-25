//! Recover a feed-forward Boolean circuit with one asserted output.
//! A local truth table must prove existence AND uniqueness on every
//! input pattern, even those unreachable from the projected inputs.
use super::*;

struct Gate {
    output: usize,
    inputs: Vec<usize>,
    low: u64,
}

impl Gate {
    fn recognize(output: usize, rows: &[&dpll::Literals], b: &mut Budget) -> Res<Option<Self>> {
        let mut inputs = Vec::new();
        for row in rows {
            b.tick(1 + row.len() as u64)?;
            for &(x, _) in row.iter() {
                if x != output && !inputs.contains(&x) {
                    if inputs.len() == 6 {
                        return Ok(None);
                    }
                    inputs.push(x);
                }
            }
        }
        inputs.sort_unstable();
        // Bit k describes input assignment k. Evaluate all patterns
        // simultaneously, once with each polarity of the output.
        let mut allowed = [u64::MAX; 2];
        for row in rows {
            let mut residual = 0;
            let mut side = 0;
            for &(x, pos) in row.iter() {
                if x == output {
                    side = usize::from(!pos);
                } else {
                    let bit = inputs.binary_search(&x).unwrap();
                    let mask = u64::MAX / ((1u64 << (1 << bit)) + 1);
                    residual |= if pos { !mask } else { mask };
                }
            }
            allowed[side] &= residual;
        }
        Ok((allowed[0] == !allowed[1]).then_some(Self {
            output,
            inputs,
            low: allowed[0],
        }))
    }

    // The decoder visits these small tables in topological order.
    fn decoder(&self, builder: &mut Builder, b: &mut Budget) -> Res<usize> {
        let mut ids = (0..1usize << self.inputs.len())
            .map(|i| ((self.low >> i) & 1) as usize)
            .collect::<Vec<_>>();
        for &x in self.inputs.iter().rev() {
            let half = ids.len() / 2;
            for i in 0..half {
                ids[i] = builder.branch(x, ids[i], ids[i + half], b)?;
            }
            ids.truncate(half);
        }
        Ok(ids[0])
    }
}

fn recover(
    size: usize,
    projected: usize,
    mut pending: Vec<&dpll::Literals>,
    b: &mut Budget,
) -> Res<Option<Vec<Gate>>> {
    let mut known = (0..size).map(|x| x < projected).collect::<Vec<_>>();
    let mut gates = Vec::new();
    while !pending.is_empty() {
        b.tick(size as u64)?;
        let mut candidates = vec![Vec::new(); size];
        let mut next = Vec::new();
        for row in pending {
            b.tick(1 + row.len() as u64)?;
            let mut missing = row.iter().filter(|&&(x, _)| !known[x]);
            let Some(&(x, _)) = missing.next() else {
                // An independent assertion cannot be dropped.
                return Ok(None);
            };
            if missing.next().is_some() {
                next.push(row);
            } else {
                candidates[x].push(row);
            }
        }
        let before = gates.len();
        for (x, group) in candidates.iter().enumerate() {
            if group.is_empty() {
                continue;
            }
            if let Some(gate) = Gate::recognize(x, group, b)? {
                gates.push(gate);
                known[x] = true;
            } else {
                next.extend(group);
            }
        }
        if gates.len() == before {
            return Ok(None);
        }
        pending = next;
    }
    Ok(Some(gates))
}

impl Buckets {
    pub(super) fn gates(
        formula: &Term,
        names: &[&str],
        projected: usize,
        rows: &[dpll::Literals],
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        let mut units = rows.iter().filter(|r| r.len() == 1);
        let Some(unit) = units.next() else {
            return Ok(None);
        };
        let (output, _) = unit[0];
        if output < projected || units.next().is_some() || rows.len() >= b.limits.max_clauses {
            return Ok(None);
        }
        let size = names.len();
        let pending = rows.iter().filter(|r| r.len() != 1).collect();
        let Some(gates) = recover(size, projected, pending, b)? else {
            return Ok(None);
        };
        // Every input has a completion before asserting the output.
        // Only an UNSAT proof for the opposite output permits all ranks.
        let mut clauses = vec![vec![TRUE]];
        for row in rows {
            b.tick(1 + row.len() as u64)?;
            clauses.push(
                row.iter()
                    .map(|&(x, pos)| {
                        let lit = x as Lit + 2;
                        if pos ^ (row.len() == 1) { lit } else { -lit }
                    })
                    .collect(),
            );
        }
        let mut solver = Sat::new(size + 1, clauses);
        if solver.run_slice(b, 100_000)? != Search::Complete(Verdict::Unsat) {
            return Ok(None);
        }
        let mut builder = Builder::new(size);
        let mut choices = Vec::new();
        for gate in gates.iter().rev() {
            choices.push((gate.output, gate.decoder(&mut builder, b)?));
        }
        let graph = Graph {
            nodes: builder.nodes[..2].to_vec(),
            root: YES,
        };
        let diagram = Diagram::counted(graph, None, projected, b)?;
        Ok(Some(Self {
            replay: replay::Replay::new(formula, b)?,
            names: names.iter().map(|s| s.to_string()).collect(),
            projected,
            diagram,
            nodes: builder.nodes,
            choices,
            fallback_rows: Vec::new(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{and, node, not, var};

    #[test]
    fn only_total_gates_and_a_proved_output_can_admit_all_inputs() {
        let names = ["a", "b", "g", "h", "out"];
        let [a, d, g, h, out] = names.map(|name| var(name.into(), Sort::Bool));
        let or = |x, y| node(Sort::Bool, "or", vec![x, y]);
        let compile = |terms: Vec<Term>| {
            let formula = terms.into_iter().reduce(and).unwrap();
            let mut b = Budget {
                limits: Limits::default(),
                start: Instant::now(),
                work: 0,
                time_check_in: 0,
            };
            let rows = dpll::factors(&formula, &names, &mut b).unwrap().unwrap();
            Buckets::gates(&formula, &names, 2, &rows, &mut b).unwrap()
        };
        // g = a AND b, h = !a. The disjunction of g, h and !b is
        // always true. The output is its negation, asserted false.
        let mut terms = vec![
            or(not(g.clone()), a.clone()),
            or(not(g.clone()), d.clone()),
            or(g.clone(), or(not(a.clone()), not(d.clone()))),
            or(h.clone(), a.clone()),
            or(not(h.clone()), not(a.clone())),
            or(not(out.clone()), not(g.clone())),
            or(not(out.clone()), not(h.clone())),
            or(not(out.clone()), d.clone()),
            or(out.clone(), or(g, or(h, not(d.clone())))),
            not(out.clone()),
        ];
        let plan = compile(terms.clone()).unwrap();
        assert_eq!(plan.count(), &4u8.into());
        let mut seen = HashSet::new();
        for rank in 0..4u8 {
            let m = plan.unrank(&rank.into());
            let x = m["a"] == Scalar::Bool(true);
            let y = m["b"] == Scalar::Bool(true);
            assert!(seen.insert((x, y)));
            assert_eq!(m["g"], Scalar::Bool(x && y));
            assert_eq!(m["h"], Scalar::Bool(!x));
            assert_eq!(m["out"], Scalar::Bool(false));
        }
        // A counterexample to the opposite assertion precludes this path.
        *terms.last_mut().unwrap() = out;
        assert!(compile(terms).is_none());

        // Asserting g where g = a AND b permits only one input pair.
        let g = var("g".into(), Sort::Bool);
        let mut terms = vec![
            or(not(g.clone()), a.clone()),
            or(not(g.clone()), d.clone()),
            or(g.clone(), or(not(a.clone()), not(d.clone()))),
            g,
        ];
        assert!(compile(terms.clone()).is_none());
        // Even if the opposite assertion is impossible, a projected
        // constraint cannot be discarded as a gate definition.
        terms.push(or(a.clone(), not(d.clone())));
        terms.push(or(not(a.clone()), d.clone()));
        terms.push(or(a, d));
        assert!(compile(terms).is_none());
    }
}
