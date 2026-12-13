//! Count all-visible CNFs using small local assignments and arbitrary
//! precision subtree counts. Only the input graph uses global bit indices.
use super::*;

const WIDTH: usize = 18;

struct Child {
    id: usize,
    // Child separator bits in this bag's local numbering (pivot at bit 0).
    positions: Vec<usize>,
}

impl Child {
    fn slot(&self, assignment: usize) -> usize {
        self.positions
            .iter()
            .enumerate()
            .fold(0, |slot, (k, &i)| slot | ((assignment >> i) & 1) << k)
    }
}

struct Bag {
    pivot: usize,
    forbidden: Vec<(usize, usize)>,
    children: Vec<Child>,
    counts: Vec<BigUint>,
}

pub(super) struct Tree(Vec<Bag>);

impl Tree {
    fn branch(&self, bag: &Bag, assignment: usize) -> BigUint {
        if bag
            .forbidden
            .iter()
            .any(|&(vars, neg)| assignment & vars == neg)
        {
            return BigUint::ZERO;
        }
        let mut count = BigUint::from(1u8);
        for child in &bag.children {
            count *= &self.0[child.id].counts[child.slot(assignment)];
            if count == BigUint::ZERO {
                break;
            }
        }
        count
    }

    pub(super) fn unrank(&self, rank: &BigUint, bits: &mut [bool]) {
        let mut stack = vec![(self.0.len() - 1, 0usize, rank.clone())];
        while let Some((i, slot, mut rank)) = stack.pop() {
            let bag = &self.0[i];
            let mut assignment = slot << 1;
            let low = self.branch(bag, assignment);
            if rank >= low {
                rank -= low;
                assignment |= 1;
                bits[bag.pivot] = true;
            }
            for child in &bag.children {
                let slot = child.slot(assignment);
                let radix = &self.0[child.id].counts[slot];
                stack.push((child.id, slot, &rank % radix));
                rank /= radix;
            }
        }
    }
}

impl<const N: usize> Compiler<'_, N> {
    pub(super) fn local(&mut self, rows: &[Clause<N>], n: usize) -> Res<Option<usize>> {
        if self.projected.len() as usize != n
            || (n <= 127 && rows.iter().all(|c| c.vars().len() <= 3))
        {
            return Ok(None);
        }
        let mut graph = vec![Mask::EMPTY; n];
        for c in rows {
            let vars = c.vars();
            if vars == Mask::EMPTY {
                return Ok(Some(DEAD));
            }
            if vars.len() as usize > WIDTH + 1 {
                return Ok(None);
            }
            self.b.tick(1 + vars.len() as u64)?;
            for x in vars.indices() {
                graph[x] = graph[x].union(vars.without(Mask::bit(x)));
            }
        }
        // Eliminate a minimum-degree vertex. Its neighbours become a
        // clique, so all separator bits will be available in the parent.
        // Keep a bit set per admissible degree. A vertex above WIDTH
        // may become eligible later as its neighbours are eliminated.
        self.b.tick(n as u64)?;
        let mut degrees = [Mask::EMPTY; WIDTH + 1];
        for (x, adjacent) in graph.iter().enumerate() {
            if let Some(bucket) = degrees.get_mut(adjacent.len() as usize) {
                *bucket = bucket.union(Mask::bit(x));
            }
        }
        let mut rank = vec![0; n];
        let mut scopes = Vec::with_capacity(n);
        let mut bags = Vec::with_capacity(n);
        let mut cells = 0usize;
        for i in 0..n {
            let Some(degree) = degrees.iter().position(|s| *s != Mask::EMPTY) else {
                return Ok(None);
            };
            self.b.tick(1 + 2 * degree as u64)?;
            let candidates = degrees[degree];
            let mut best = (u32::MAX, candidates.indices().next().unwrap());
            if degree >= 6 {
                for y in candidates.indices() {
                    self.b.tick(degree as u64)?;
                    let fill = graph[y]
                        .indices()
                        .map(|j| graph[y].without(graph[j]).len())
                        .sum();
                    best = best.min((fill, y));
                }
            }
            let x = best.1;
            let separator = graph[x];
            degrees[degree] = candidates.without(Mask::bit(x));
            cells += 1usize << degree;
            if cells > self.b.limits.max_clauses
                || cells as u64 > self.b.limits.max_work - self.b.work
            {
                return Ok(None);
            }
            // Only neighbours of the pivot gain fill edges or lose
            // an incident edge. Keep the old index as the tie-breaker.
            for j in separator.indices() {
                let before = graph[j].len() as usize;
                let bit = Mask::bit(j);
                graph[j] = graph[j].union(separator).without(Mask::bit(x).union(bit));
                let after = graph[j].len() as usize;
                if before != after {
                    if let Some(bucket) = degrees.get_mut(before) {
                        *bucket = bucket.without(bit);
                    }
                    if let Some(bucket) = degrees.get_mut(after) {
                        *bucket = bucket.union(bit);
                    }
                }
            }
            rank[x] = i;
            scopes.push(
                std::iter::once(x)
                    .chain(separator.indices())
                    .collect::<Vec<_>>(),
            );
            bags.push(Bag {
                pivot: x,
                forbidden: Vec::new(),
                children: Vec::new(),
                counts: Vec::new(),
            });
        }
        let position = |i: usize, x: usize| scopes[i].iter().position(|&j| j == x).unwrap();
        for c in rows {
            let i = c.vars().indices().map(|x| rank[x]).min().unwrap();
            let pack = |m: Mask<N>| m.indices().fold(0usize, |v, x| v | (1 << position(i, x)));
            bags[i].forbidden.push((pack(c.vars()), pack(c.neg)));
        }
        for (i, scope) in scopes.iter().enumerate().take(n - 1) {
            let sep = &scope[1..];
            // A component with no remaining neighbours is an independent
            // factor and can attach to the next bag with a constant slot.
            let parent = sep.iter().map(|&x| rank[x]).min().unwrap_or(i + 1);
            let positions = sep.iter().map(|&x| position(parent, x)).collect();
            bags[parent].children.push(Child { id: i, positions });
        }
        let mut tree = Tree(bags);
        let mut words = self.words;
        for (i, scope) in scopes.iter().enumerate() {
            let bag = &tree.0[i];
            let size = 1usize << (scope.len() - 1);
            let cost = 1 + 2
                * (bag.forbidden.len()
                    + bag
                        .children
                        .iter()
                        .map(|c| 1 + c.positions.len())
                        .sum::<usize>());
            if size as u64 > (self.b.limits.max_work - self.b.work) / cost as u64
                || size > self.b.limits.max_clauses - words
            {
                return Ok(None);
            }
            let mut counts = Vec::with_capacity(size);
            for row in 0..size {
                self.b.tick(cost as u64)?;
                let count = tree.branch(bag, row * 2) + tree.branch(bag, row * 2 + 1);
                words += count.bits().div_ceil(64).max(1) as usize;
                if words > self.b.limits.max_clauses {
                    return Ok(None);
                }
                counts.push(count);
            }
            tree.0[i].counts = counts;
        }
        let total = tree.0[n - 1].counts[0].clone();
        if total == BigUint::ZERO {
            return Ok(Some(DEAD));
        }
        self.words = words;
        self.push(total, Kind::Local(Box::new(tree))).map(Some)
    }
}
