//! Eliminate hidden CNF inputs before joining all clauses. The Boolean
//! union of the two cofactors accepts each visible assignment once.
use super::*;

pub(in crate::finite::uniform) struct Buckets {
    pub(in crate::finite::uniform) replay: replay::Replay,
    names: Vec<String>,
    diagram: Diagram,
    nodes: Vec<Branch>,
    choices: Vec<(usize, usize)>,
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
        for &(x, _) in row.iter().take_while(|&&(x, _)| x < projected) {
            b.tick(row.len() as u64)?;
            for &(y, _) in row.iter().take_while(|&&(y, _)| y < projected) {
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

fn pivot(factors: &[Factor], live: &[bool], projected: usize, b: &mut Budget) -> Res<usize> {
    let size = live.len();
    // Prefer the smallest union of supports. Count only variables
    // that survive reduction of each factor's decision diagram.
    let mut scopes = vec![[0u128; 16]; size - projected];
    b.tick((size - projected) as u64 + factors.len() as u64)?;
    for f in factors {
        let mut mask = [0u128; 16];
        b.tick(f.support.len() as u64)?;
        for &x in &f.support {
            mask[x / 128] |= 1 << (x % 128);
        }
        for &x in f.support.iter().rev().take_while(|&&x| x >= projected) {
            for (w, part) in scopes[x - projected].iter_mut().zip(mask) {
                *w |= part;
            }
        }
    }
    let x = (projected..size)
        .filter(|&x| live[x])
        .min_by_key(|&x| {
            scopes[x - projected]
                .iter()
                .map(|w| w.count_ones())
                .sum::<u32>()
        })
        .unwrap();
    Ok(x)
}

impl Buckets {
    pub(in crate::finite::uniform) fn new(
        formula: &Term,
        variables: &HashMap<String, Sort>,
        selected: &HashSet<&str>,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        if selected.is_empty()
            || variables.len() > 2048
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
        // Reserve half the work for clause search and the general diagram.
        let mut trial = Budget {
            limits: Limits {
                max_work: (b.limits.max_work - b.work) / 2,
                ..b.limits.clone()
            },
            work: 0,
            time_check_in: 0,
            start: b.start,
        };
        let result = Self::compile(formula, names, projected, &mut trial);
        b.tick(trial.work)?;
        b.check_time()?;
        Ok(result.unwrap_or(None))
    }

    fn compile(
        formula: &Term,
        names: Vec<&str>,
        projected: usize,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        let Some(rows) = dpll::factors(formula, &names, b)? else {
            return Ok(None);
        };
        let size = names.len();
        let order = variable_order(&rows, size, projected, b)?;
        let mut level = vec![0; size];
        for (i, &x) in order.iter().enumerate() {
            level[x] = i;
        }
        let mut builder = Builder::new(size);
        let mut factors = Vec::new();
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
            factors.push(Factor {
                root,
                support: terms.into_iter().map(|p| p.0).collect(),
            });
        }
        let mut choices = Vec::new();
        let mut live = vec![true; size];
        let mut collect_at = b.limits.max_terms / 2;
        for _ in projected..size {
            let x = pivot(&factors, &live, projected, b)?;
            live[x] = false;
            let mut group = Vec::new();
            factors.retain(|f| {
                if f.support.binary_search(&x).is_ok() {
                    group.push((f.support.len(), f.root));
                    false
                } else {
                    true
                }
            });
            group.sort_unstable();
            let mut root = YES;
            for (_, id) in group {
                root = builder.ite([root, id, NO], b)?;
            }
            choices.push((x, root));
            let reduced = builder.forget(root, x, b)?;
            if reduced.root != YES {
                factors.push(reduced);
            }
            if builder.unique.len() >= collect_at {
                let mut roots = factors
                    .iter()
                    .map(|f| Some(f.root))
                    .chain(choices.iter().map(|p| Some(p.1)))
                    .collect::<Vec<_>>();
                builder.collect(&mut roots, b)?;
                collect_at = collect_at.max(builder.unique.len() + b.limits.max_terms / 4);
                for (id, r) in factors
                    .iter_mut()
                    .map(|f| &mut f.root)
                    .chain(choices.iter_mut().map(|p| &mut p.1))
                    .zip(roots)
                {
                    *id = r.unwrap();
                }
            }
        }
        let mut root = YES;
        for f in factors {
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
            diagram,
            nodes: builder.nodes,
            choices,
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
        (nodes + self.nodes.len() - 2, words)
    }
    pub(in crate::finite::uniform) fn unrank(&self, rank: &BigUint) -> BTreeMap<String, Scalar> {
        let mut bits = self.diagram.unrank(rank.clone());
        // Later variables are known. Try false in the pre-elimination
        // relation. If it fails, existential projection guarantees true.
        for &(x, mut id) in self.choices.iter().rev() {
            while id > YES {
                let n = self.nodes[id];
                id = if bits[n.level] { n.high } else { n.low };
            }
            bits[x] = id == NO;
        }
        self.names
            .iter()
            .cloned()
            .zip(bits.into_iter().map(Scalar::Bool))
            .collect()
    }
}
