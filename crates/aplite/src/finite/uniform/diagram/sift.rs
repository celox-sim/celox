//! Reorder the live functions between gate evaluations or propagation
//! rounds. Swapping two adjacent levels changes only those two layers.
use super::*;

struct Layers {
    nodes: Vec<Branch>,
    refs: Vec<usize>,
    free: Vec<usize>,
    levels: Vec<Vec<usize>>,
    order: Vec<usize>,
}

impl Layers {
    fn size(&self) -> usize {
        self.nodes.len() - self.free.len() - 2
    }

    // Reuse an existing node for the lower level when possible.
    fn child(
        &mut self,
        node: Branch,
        table: &mut HashMap<(u32, u32), usize>,
        b: &mut Budget,
    ) -> Res<usize> {
        if node.low == node.high {
            return Ok(node.low);
        }
        let entry = match table.entry((node.low as u32, node.high as u32)) {
            std::collections::hash_map::Entry::Occupied(e) => return Ok(*e.get()),
            std::collections::hash_map::Entry::Vacant(e) => e,
        };
        if self.size() >= b.limits.max_terms || self.nodes.len() > u32::MAX as usize {
            return Err("uniform sift node limit exceeded".into());
        }
        let id = if let Some(id) = self.free.pop() {
            self.nodes[id] = node;
            id
        } else {
            self.refs.push(0);
            self.nodes.push(node);
            self.nodes.len() - 1
        };
        self.refs[node.low] += 1;
        self.refs[node.high] += 1;
        entry.insert(id);
        self.levels[node.level].push(id);
        Ok(id)
    }

    fn swap(&mut self, pos: usize, b: &mut Budget) -> Res<()> {
        // During sifting a node stores a variable ID. Independent layers
        // commute without changing any nodes.
        let i = self.order[pos];
        let j = self.order[pos + 1];
        self.order.swap(pos, pos + 1);
        if self.levels[i].is_empty() || self.levels[j].is_empty() {
            b.tick(1)?;
            return Ok(());
        }
        b.tick(1 + self.levels[i].len() as u64)?;
        if !self.levels[i].iter().any(|&id| {
            let node = self.nodes[id];
            self.nodes[node.low].level == j || self.nodes[node.high].level == j
        }) {
            return Ok(());
        }
        let upper = std::mem::take(&mut self.levels[i]);
        let lower = std::mem::take(&mut self.levels[j]);
        b.tick(1 + (upper.len() + lower.len()) as u64)?;

        let mut table = HashMap::with_capacity(upper.len());
        // Nodes skipping y keep their children and move down with x.
        for &id in &upper {
            let n = self.nodes[id];
            if self.nodes[n.low].level != j && self.nodes[n.high].level != j {
                self.levels[i].push(id);
                table.insert((n.low as u32, n.high as u32), id);
            }
        }
        // x ? h(y) : l(y) becomes y ? (x ? h(1) : l(1)) : (x ? h(0) : l(0)).
        // Keep the original ID so parents and external roots still refer
        // to the same function.
        for id in upper {
            let n = self.nodes[id];
            if self.nodes[n.low].level != j && self.nodes[n.high].level != j {
                continue;
            }
            let pair = |k: usize| {
                let v = self.nodes[k];
                if v.level == j {
                    (v.low, v.high)
                } else {
                    (k, k)
                }
            };
            let (a, c) = pair(n.low);
            let (d, e) = pair(n.high);
            let low = self.child(
                Branch {
                    level: i,
                    low: a,
                    high: d,
                },
                &mut table,
                b,
            )?;
            let high = self.child(
                Branch {
                    level: i,
                    low: c,
                    high: e,
                },
                &mut table,
                b,
            )?;
            self.refs[n.low] -= 1;
            self.refs[n.high] -= 1;
            self.refs[low] += 1;
            self.refs[high] += 1;
            self.nodes[id] = Branch {
                level: j,
                low,
                high,
            };
            self.levels[j].push(id);
        }
        for id in lower {
            if self.refs[id] == 0 {
                let n = self.nodes[id];
                self.refs[n.low] -= 1;
                self.refs[n.high] -= 1;
                self.free.push(id);
            } else {
                self.levels[j].push(id);
            }
        }
        Ok(())
    }

    fn shift(&mut self, mut pos: usize, to: usize, b: &mut Budget) -> Res<()> {
        while pos != to {
            let next = if pos < to { pos + 1 } else { pos - 1 };
            self.swap(pos.min(next), b)?;
            pos = next;
        }
        Ok(())
    }

    fn optimize(&mut self, b: &mut Budget) -> Res<()> {
        let n = self.order.len();
        let mut candidates: Vec<usize> = (0..n).filter(|&x| !self.levels[x].is_empty()).collect();
        if candidates.len() <= 1 {
            return Ok(());
        }
        candidates.sort_unstable_by_key(|&x| (std::cmp::Reverse(self.levels[x].len()), x));
        // Try the widest active layers first. Stop a sweep after 25% growth,
        // then return to the smallest diagram encountered in either direction.
        // Spend larger work budgets on a wider sweep. A variable missed
        // here can dominate the next join of two independent circuits.
        let cap = (b.limits.max_work / 250_000).clamp(384, 512) as usize;
        let size_start = self.size();
        let growth_div = if size_start >= 40_000 {
            12
        } else if size_start >= 20_000 {
            10
        } else {
            5
        };
        let (stale_min_idx, stale_lim, improve_num, improve_den) = if size_start >= 40_000 {
            (48usize, 12usize, 200usize, 199usize)
        } else {
            (96usize, 24usize, 1000usize, 999usize)
        };
        let mut stale = 0usize;
        for (idx, x) in candidates.into_iter().take(cap).enumerate() {
            if self.levels[x].is_empty() {
                continue;
            }
            let size_before = self.size();
            b.tick(n as u64)?;
            let start = self.order.iter().position(|&y| x == y).unwrap();
            let lo_edge = self
                .order
                .iter()
                .position(|&y| !self.levels[y].is_empty())
                .unwrap_or(0)
                .min(start);
            let hi_edge = self
                .order
                .iter()
                .rposition(|&y| !self.levels[y].is_empty())
                .unwrap_or(n - 1)
                .max(start);
            let mut best = (size_before, start);
            let mut pos = start;
            let hard_cap = b.limits.max_terms.saturating_sub(b.limits.max_terms / 16);
            for edge in [lo_edge, hi_edge] {
                self.shift(pos, start, b)?;
                pos = start;
                while pos != edge {
                    let next = if pos > edge { pos - 1 } else { pos + 1 };
                    let lo_idx = next.min(pos);
                    let upper_len = self.levels[self.order[lo_idx]].len();
                    if self.size() + 2 * upper_len >= hard_cap {
                        break;
                    }
                    self.swap(lo_idx, b)?;
                    pos = next;
                    if self.size() < best.0 {
                        best = (self.size(), pos);
                    }
                    if self.size() > (best.0 + best.0 / growth_div).min(hard_cap) {
                        break;
                    }
                }
            }
            self.shift(pos, best.1, b)?;
            if best.0 * improve_num < size_before * improve_den {
                stale = 0;
            } else {
                stale += 1;
                if idx >= stale_min_idx && stale >= stale_lim {
                    break;
                }
            }
        }
        Ok(())
    }
}

// Call after collecting exactly these roots. The labels track the original
// variables as their levels move.
pub(super) fn reorder<T: Copy>(
    builder: &mut Builder,
    roots: &mut [Option<usize>],
    order: &mut [T],
    b: &mut Budget,
) -> Res<()> {
    b.tick((roots.len() + builder.nodes.len() + order.len()) as u64)?;
    let mut layers = Layers {
        refs: vec![0; builder.nodes.len()],
        nodes: std::mem::take(&mut builder.nodes),
        free: Vec::new(),
        levels: vec![Vec::new(); order.len()],
        order: (0..order.len()).collect(),
    };
    for &id in roots.iter().flatten() {
        layers.refs[id] += 1;
    }
    for (id, n) in layers.nodes.iter().enumerate().skip(2) {
        layers.levels[n.level].push(id);
        layers.refs[n.low] += 1;
        layers.refs[n.high] += 1;
    }
    layers.optimize(b)?;
    // Restore the builder's child-before-parent numbering and invalidate
    // all cached operations on the previous variable order.
    *builder = Builder::new(layers.nodes[0].level);
    let mut ids = vec![NO; layers.nodes.len()];
    ids[YES] = YES;
    for (pos, &x) in layers.order.iter().enumerate().rev() {
        for &id in &layers.levels[x] {
            let n = layers.nodes[id];
            ids[id] = builder.branch(pos, ids[n.low], ids[n.high], b)?;
        }
    }
    for root in roots.iter_mut().flatten() {
        *root = ids[*root];
    }
    let old = order.to_vec();
    for (out, i) in order.iter_mut().zip(layers.order) {
        *out = old[i];
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sifting_preserves_all_roots_and_input_labels() {
        let mut b = Budget {
            limits: Limits::default(),
            work: 0,
            time_check_in: 0,
            start: Instant::now(),
        };
        // A multiplexer with the selector last has to remember both data
        // values. Keep the data inputs and a second function live too.
        let mut builder = Builder::new(10);
        let mut roots = Vec::new();
        let mut inputs = Vec::new();
        for i in 0..10 {
            inputs.push(builder.branch(i, NO, YES, &mut b).unwrap());
        }
        let mut level = inputs[..8].to_vec();
        for &selector in &inputs[8..] {
            level = level
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| builder.ite([selector, p[1], p[0]], &mut b).unwrap())
                .collect();
            roots.extend(level.iter().copied().map(Some));
        }
        roots.extend(inputs.into_iter().map(Some));
        roots.extend([None, Some(NO), Some(YES), roots[5]]);
        let evaluate = |builder: &Builder, roots: &[Option<usize>], order: &[usize]| {
            (0usize..1024)
                .map(|bits| {
                    roots
                        .iter()
                        .map(|root| {
                            root.map(|mut id| {
                                while id > YES {
                                    let n = builder.nodes[id];
                                    id = if bits & (1 << order[n.level]) == 0 {
                                        n.low
                                    } else {
                                        n.high
                                    };
                                }
                                id
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        };
        let mut order = (0..10).collect::<Vec<_>>();
        let expected = evaluate(&builder, &roots, &order);
        builder.collect(&mut roots, &mut b).unwrap();
        let before = builder.nodes.len();
        reorder(&mut builder, &mut roots, &mut order, &mut b).unwrap();
        assert!(builder.nodes.len() < before);
        assert_eq!(evaluate(&builder, &roots, &order), expected);
    }
}
