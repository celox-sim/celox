//! Eliminate hidden CNF inputs before joining all clauses. The Boolean
//! union of the two cofactors accepts each visible assignment once.
mod gates;
mod propagate;
use super::*;
use std::collections::BTreeSet;

pub(in crate::finite::uniform) struct Buckets {
    pub(in crate::finite::uniform) replay: replay::Replay,
    names: Vec<String>,
    projected: usize,
    diagram: Diagram,
    nodes: Vec<Branch>,
    choices: Vec<(usize, usize)>,
    fallback_rows: Vec<dpll::Literals>,
}

struct Factor {
    support: Vec<usize>,
    root: usize,
}

impl Builder {
    // Visit just this root's descendants, with children before parents.
    fn reachable(&self, root: usize, b: &mut Budget) -> Res<Vec<usize>> {
        let mut ids = HashSet::new();
        let mut todo = vec![root];
        while let Some(id) = todo.pop() {
            b.tick(1)?;
            if id > YES && ids.insert(id) {
                let n = self.nodes[id];
                todo.extend([n.low, n.high]);
            }
        }
        let mut ids: Vec<_> = ids.into_iter().collect();
        ids.sort_unstable();
        Ok(ids)
    }

    fn forget(&mut self, root: usize, pivot: usize, b: &mut Budget) -> Res<Factor> {
        let mut map = HashMap::from([(NO, NO), (YES, YES)]);
        for id in self.reachable(root, b)? {
            let n = self.nodes[id];
            let value = if n.level == pivot {
                self.ite([n.low, YES, n.high], b)?
            } else if n.level < pivot {
                // The child levels still follow the parent after quantification.
                self.branch(n.level, map[&n.low], map[&n.high], b)?
            } else {
                id
            };
            map.insert(id, value);
        }
        let root = map[&root];
        let mut support = self
            .reachable(root, b)?
            .into_iter()
            .map(|i| self.nodes[i].level)
            .collect::<Vec<_>>();
        support.sort_unstable();
        support.dedup();
        Ok(Factor { support, root })
    }
}

fn variable_order(
    rows: &[dpll::Literals],
    size: usize,
    projected: usize,
    b: &mut Budget,
) -> Res<Vec<usize>> {
    // Put visible bits that occur in one clause close together. This
    // interleaves corresponding operands of bitwise comparisons.
    let mut adjacent = vec![[0u128; 16]; projected];
    for row in rows {
        // A wide disjunction makes a clique of unrelated positions.
        // Let only short clauses suggest the order. Every clause is
        // still included when building the actual factors below.
        let end = row.partition_point(|&(x, _)| x < projected);
        b.tick(1 + end as u64)?;
        if end > 4 {
            continue;
        }
        for &(x, _) in &row[..end] {
            for &(y, _) in &row[..end] {
                adjacent[x][y / 128] |= 1 << (y % 128);
            }
        }
    }
    let mut order = Vec::new();
    let mut seen = vec![false; size];
    for i in 0..size {
        if seen[i] {
            continue;
        }
        seen[i] = true;
        order.push(i);
        if i < projected {
            b.tick(projected as u64)?;
            for (j, visited) in seen.iter_mut().enumerate().take(projected) {
                if !*visited && adjacent[i][j / 128] & (1 << (j % 128)) != 0 {
                    *visited = true;
                    order.push(j);
                }
            }
        }
    }
    Ok(order)
}

// Stable factor IDs preserve the join order during diagram collection.
// Only hidden bits in a changed factor need a fresh support size.
struct Index {
    projected: usize,
    factors: Vec<Option<Factor>>,
    incident: Vec<BTreeSet<usize>>,
    degrees: Vec<Option<u32>>,
}

impl Index {
    fn new(size: usize, projected: usize) -> Self {
        Self {
            projected,
            factors: Vec::new(),
            incident: vec![Default::default(); size],
            degrees: vec![None; size],
        }
    }

    fn insert(&mut self, f: Factor, b: &mut Budget) -> Res<()> {
        b.tick(1 + f.support.len() as u64)?;
        for &x in &f.support {
            if x >= self.projected {
                self.incident[x].insert(self.factors.len());
                self.degrees[x] = None;
            }
        }
        self.factors.push(Some(f));
        Ok(())
    }

    fn pivot(&mut self, b: &mut Budget) -> Res<usize> {
        b.tick((self.incident.len() - self.projected) as u64)?;
        let mut best = (u32::MAX, usize::MAX);
        for x in self.projected..self.incident.len() {
            if self.degrees[x].is_none() {
                let mut mask = [0u128; 16];
                for &id in &self.incident[x] {
                    let f = self.factors[id].as_ref().unwrap();
                    b.tick(1 + f.support.len() as u64)?;
                    for &y in &f.support {
                        mask[y / 128] |= 1 << (y % 128);
                    }
                }
                self.degrees[x] = Some(mask.iter().map(|w| w.count_ones()).sum());
            }
            best = best.min((self.degrees[x].unwrap(), x));
        }
        Ok(best.1)
    }

    fn take(&mut self, x: usize, b: &mut Budget) -> Res<Vec<(usize, usize)>> {
        let mut group = Vec::new();
        for id in std::mem::take(&mut self.incident[x]) {
            let f = self.factors[id].take().unwrap();
            b.tick(1 + f.support.len() as u64)?;
            group.push((f.support.len(), f.root));
            for y in f.support {
                if y >= self.projected && y != x {
                    self.incident[y].remove(&id);
                    self.degrees[y] = None;
                }
            }
        }
        // The new factor has already quantified x. It cannot reappear.
        self.degrees[x] = Some(u32::MAX);
        group.sort_unstable();
        Ok(group)
    }
}

impl Buckets {
    pub(in crate::finite::uniform) fn new(
        formula: &Term,
        variables: &HashMap<String, Sort>,
        selected: &HashSet<&str>,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        if selected.is_empty()
            || variables.len() > (Lit::MAX - 1) as usize
            || variables.values().any(|s| *s != Sort::Bool)
        {
            return Ok(None);
        }
        let mut names: Vec<_> = variables.keys().map(String::as_str).collect();
        names.sort_unstable_by_key(|&s| (!selected.contains(s), s.len(), s));
        // A component can see only a subset of the original projection.
        let projected = names.partition_point(|s| selected.contains(s));
        if projected == 0 || projected == names.len() {
            return Ok(None);
        }
        // Reserve work for clause search and the general diagram.
        // Large projected circuits (`|P| >= 256`) rely heavily on forward
        // propagation with dynamic sifting.
        let mut trial = Budget {
            limits: Limits {
                max_work: if projected >= 256 && names.len() >= 512 {
                    ((b.limits.max_work - b.work) * 7) / 8
                } else {
                    (b.limits.max_work - b.work) / 2
                },
                ..b.limits.clone()
            },
            work: 0,
            time_check_in: 0,
            start: b.start,
        };
        // Probe bucket elimination before committing a large node or work
        // budget to it. Reserve space for forward propagation first on large
        // projected circuits.
        let full = trial.limits.max_terms;
        let full_work = trial.limits.max_work;
        if projected >= 64 {
            trial.limits.max_terms = full.min(Limits::default().max_terms);
            if names.len() >= 256 {
                trial.limits.max_work = full_work.min(1_500_000);
            }
        }
        let capped = trial.limits.max_terms < full || trial.limits.max_work < full_work;
        let mut result = Self::compile(formula, &names, projected, &mut trial);
        trial.limits.max_terms = full;
        trial.limits.max_work = full_work;
        // A large projection may drive a circuit of hidden gates. On a
        // diagram or probe limit try the opposite direction in the same budget.
        if result.is_err() && projected >= 64 && trial.work < trial.limits.max_work {
            result = Self::propagate(formula, &names, projected, &mut trial);
            if capped && !matches!(result, Ok(Some(_))) && trial.work < trial.limits.max_work {
                result = Self::compile(formula, &names, projected, &mut trial);
            }
        }
        b.tick(trial.work)?;
        b.check_time()?;
        Ok(result.unwrap_or(None))
    }

    fn compile(
        formula: &Term,
        names: &[&str],
        projected: usize,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        let Some(rows) = dpll::factors(formula, names, b)? else {
            return Ok(None);
        };
        let size = names.len();
        if projected >= 64
            && let Some(plan) = Self::gates(formula, names, projected, &rows, b)?
        {
            return Ok(Some(plan));
        }
        // Gate recovery uses sparse literals. The bucket order and
        // pivot heuristics below need a dense bit for every variable.
        if size > 2048 {
            return Ok(None);
        }
        let order = variable_order(&rows, size, projected, b)?;
        let mut level = vec![0; size];
        for (i, &x) in order.iter().enumerate() {
            level[x] = i;
        }
        let mut builder = Builder::new(size);
        let mut index = Index::new(size, projected);
        for row in rows {
            let mut terms = row
                .into_iter()
                .map(|(x, sign)| (level[x], sign))
                .collect::<Vec<_>>();
            terms.sort_unstable();
            let mut root = NO;
            for &(x, pos) in terms.iter().rev() {
                root = if pos {
                    builder.branch(x, root, YES, b)?
                } else {
                    builder.branch(x, YES, root, b)?
                };
            }
            index.insert(
                Factor {
                    root,
                    support: terms.into_iter().map(|p| p.0).collect(),
                },
                b,
            )?;
        }
        let mut choices = Vec::new();
        let mut collect_at = b.limits.max_terms / 2;
        for _ in projected..size {
            let x = index.pivot(b)?;
            let group = index.take(x, b)?;
            let mut root = YES;
            for (_, id) in group {
                root = builder.ite([root, id, NO], b)?;
            }
            choices.push((x, root));
            let reduced = builder.forget(root, x, b)?;
            if reduced.root != YES {
                index.insert(reduced, b)?;
            }
            if builder.unique.len() >= collect_at {
                let mut roots = index
                    .factors
                    .iter()
                    .flatten()
                    .map(|f| Some(f.root))
                    .chain(choices.iter().map(|p| Some(p.1)))
                    .collect::<Vec<_>>();
                builder.collect(&mut roots, b)?;
                collect_at = collect_at.max(builder.unique.len() + b.limits.max_terms / 4);
                for (id, r) in index
                    .factors
                    .iter_mut()
                    .flatten()
                    .map(|f| &mut f.root)
                    .chain(choices.iter_mut().map(|p| &mut p.1))
                    .zip(roots)
                {
                    *id = r.unwrap();
                }
            }
        }
        let mut root = YES;
        for f in index.factors.into_iter().flatten() {
            root = builder.ite([root, f.root, NO], b)?;
        }
        let graph = Graph::compact(&builder.nodes, root, &(0..size).collect::<Vec<_>>(), b)?;
        let diagram = Diagram::counted(graph, None, projected, b)?;
        let mut roots = choices.iter().map(|p| Some(p.1)).collect::<Vec<_>>();
        builder.collect(&mut roots, b)?;
        for (p, r) in choices.iter_mut().zip(roots) {
            p.1 = r.unwrap();
        }
        let result = Self {
            replay: replay::Replay::new(formula, b)?,
            names: order.into_iter().map(|i| names[i].to_string()).collect(),
            projected,
            diagram,
            nodes: builder.nodes,
            choices,
            fallback_rows: Vec::new(),
        };
        if result.storage().0 > b.limits.max_terms {
            return Ok(None);
        }
        Ok(Some(result))
    }

    pub(in crate::finite::uniform) fn count(&self) -> &BigUint {
        &self.diagram.total
    }
    pub(in crate::finite::uniform) fn storage(&self) -> (usize, usize) {
        let (nodes, words) = self.diagram.storage();
        let row_words: usize = self.fallback_rows.iter().map(|r| 1 + r.len()).sum();
        (nodes + self.nodes.len() - 2, words + row_words)
    }
    pub(in crate::finite::uniform) fn unrank(&self, rank: &BigUint) -> BTreeMap<String, Scalar> {
        let mut bits = self.diagram.unrank(rank.clone());
        if !self.fallback_rows.is_empty() {
            propagate::complete_witness_rows(
                self.names.len(),
                self.projected,
                &self.fallback_rows,
                &mut bits,
            );
        } else {
            // Later variables are known. Try false in the pre-elimination
            // relation. If it fails, existential projection guarantees true.
            for &(x, mut id) in self.choices.iter().rev() {
                while id > YES {
                    let n = self.nodes[id];
                    id = if bits[n.level] { n.high } else { n.low };
                }
                bits[x] = id == NO;
            }
        }
        self.names
            .iter()
            .cloned()
            .zip(bits.into_iter().map(Scalar::Bool))
            .collect()
    }
}
