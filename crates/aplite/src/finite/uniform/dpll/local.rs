//! Count all-visible CNFs using small local assignments and arbitrary
//! precision subtree counts. Only the input graph uses global bit indices.
use super::*;

const WIDTH: usize = 18;
const CLITS_WIDTH: usize = 20;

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

enum BagCounts {
    Released,
    Dense(Vec<BigUint>),
    Sparse {
        bits: Vec<u64>,
        prefix: Vec<u32>,
        vals: Vec<BigUint>,
    },
}

impl BagCounts {
    fn is_released(&self) -> bool {
        matches!(self, Self::Released)
    }

    fn get(&self, slot: usize) -> Option<&BigUint> {
        match self {
            Self::Released => None,
            Self::Dense(v) => Some(&v[slot]),
            Self::Sparse { bits, prefix, vals } => {
                let w = slot >> 6;
                let mask = 1u64 << (slot & 63);
                if bits[w] & mask == 0 {
                    return None;
                }
                let idx = prefix[w] as usize + (bits[w] & (mask - 1)).count_ones() as usize;
                Some(&vals[idx])
            }
        }
    }
}

struct Bag {
    pivot: usize,
    forbidden: Vec<(usize, usize)>,
    children: Vec<Child>,
    counts: BagCounts,
}

pub(super) struct Tree(Vec<Bag>);

impl Tree {
    fn count_slot(&self, id: usize, slot: usize) -> BigUint {
        let bag = &self.0[id];
        match &bag.counts {
            BagCounts::Released => {
                // Released table has only resident children: 1-level recomputation in O(1).
                self.branch(bag, slot << 1) + self.branch(bag, (slot << 1) | 1)
            }
            BagCounts::Dense(v) => v[slot].clone(),
            BagCounts::Sparse { .. } => bag.counts.get(slot).cloned().unwrap_or(BigUint::ZERO),
        }
    }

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
            let c = &self.0[child.id];
            let slot = child.slot(assignment);
            match &c.counts {
                BagCounts::Released => count *= self.count_slot(child.id, slot),
                BagCounts::Dense(v) => count *= &v[slot],
                BagCounts::Sparse { .. } => {
                    if let Some(val) = c.counts.get(slot) {
                        count *= val;
                    } else {
                        return BigUint::ZERO;
                    }
                }
            }
            if count == BigUint::ZERO {
                break;
            }
        }
        count
    }

    pub(super) fn remap_pivots(&mut self, map: &[usize]) {
        for bag in &mut self.0 {
            bag.pivot = map.get(bag.pivot).copied().unwrap_or(usize::MAX);
        }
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
                if bag.pivot < bits.len() {
                    bits[bag.pivot] = true;
                }
            }
            for child in &bag.children {
                let slot = child.slot(assignment);
                let radix = self.count_slot(child.id, slot);
                stack.push((child.id, slot, &rank % &radix));
                rank /= radix;
            }
        }
    }

    /// Exact inverse of `unrank`: returns the unique rank in `0..total` if `bits`
    /// satisfies every clause in this tree, or `None` otherwise.
    pub(super) fn rank(&self, bits: &[bool]) -> Option<BigUint> {
        let m = self.0.len();
        if m == 0 {
            return None;
        }
        let mut slots = vec![0usize; m];
        let mut stack = vec![m - 1];
        while let Some(i) = stack.pop() {
            let bag = &self.0[i];
            let assignment = (slots[i] << 1) | usize::from(bits[bag.pivot]);
            if bag
                .forbidden
                .iter()
                .any(|&(vars, neg)| assignment & vars == neg)
            {
                return None;
            }
            for child in &bag.children {
                slots[child.id] = child.slot(assignment);
                stack.push(child.id);
            }
        }
        let mut ranks: Vec<BigUint> = vec![BigUint::ZERO; m];
        for i in 0..m {
            let bag = &self.0[i];
            let mut r = BigUint::ZERO;
            for child in bag.children.iter().rev() {
                let radix = self.count_slot(child.id, slots[child.id]);
                r *= radix;
                r += &ranks[child.id];
            }
            if bits[bag.pivot] {
                r += self.branch(bag, slots[i] << 1);
            }
            ranks[i] = r;
        }
        Some(ranks.pop().unwrap())
    }

    /// Compile an arbitrary-size all-visible CNF directly from a precomputed
    /// min-fill elimination order when treewidth `<= 18`, with 1-level table release.
    pub(super) fn compile_clits(
        n: usize,
        clauses: &[Vec<preprocess::CLit>],
        order: &[usize],
        b: &mut Budget,
    ) -> Res<Option<(Self, BigUint, usize)>> {
        if n == 0 || order.len() != n {
            return Ok(None);
        }
        let mut rank = vec![0usize; n];
        for (i, &v) in order.iter().enumerate() {
            rank[v] = i;
        }
        // Reconstruct elimination bags directly via sorted adjacency lists (no width cap on n).
        let mut adj = vec![Vec::<usize>::new(); n];
        for c in clauses {
            if c.is_empty() {
                return Ok(Some((Self(Vec::new()), BigUint::ZERO, 0)));
            }
            if c.len() > CLITS_WIDTH + 1 {
                return Ok(None);
            }
            b.tick(1 + c.len() as u64)?;
            for i in 0..c.len() {
                let u = preprocess::lit_var(c[i]);
                for &l2 in &c[i + 1..] {
                    let v = preprocess::lit_var(l2);
                    if rank[u] < rank[v] {
                        adj[u].push(v);
                    } else if rank[v] < rank[u] {
                        adj[v].push(u);
                    }
                }
            }
        }
        let mut scopes = Vec::with_capacity(n);
        let mut bags = Vec::with_capacity(n);
        for &x in order.iter().take(n) {
            adj[x].sort_unstable();
            adj[x].dedup();
            let sep = std::mem::take(&mut adj[x]);
            if sep.len() > CLITS_WIDTH {
                return Ok(None);
            }
            if let Some(&first_parent_var) = sep.iter().min_by_key(|&&u| rank[u]) {
                b.tick(1 + sep.len() as u64)?;
                for &u in &sep {
                    if u != first_parent_var {
                        adj[first_parent_var].push(u);
                    }
                }
            }
            let mut scope = Vec::with_capacity(sep.len() + 1);
            scope.push(x);
            scope.extend_from_slice(&sep);
            scopes.push(scope);
            bags.push(Bag {
                pivot: x,
                forbidden: Vec::new(),
                children: Vec::new(),
                counts: BagCounts::Released,
            });
        }
        let position = |i: usize, x: usize| scopes[i].iter().position(|&j| j == x).unwrap();
        for c in clauses {
            let i = c
                .iter()
                .map(|&l| rank[preprocess::lit_var(l)])
                .min()
                .unwrap();
            let mut vars = 0usize;
            let mut neg = 0usize;
            for &l in c {
                let bit = 1usize << position(i, preprocess::lit_var(l));
                vars |= bit;
                if !preprocess::lit_pos(l) {
                    neg |= bit;
                }
            }
            bags[i].forbidden.push((vars, neg));
        }
        for (i, scope) in scopes.iter().enumerate().take(n - 1) {
            let sep = &scope[1..];
            let parent = sep.iter().map(|&x| rank[x]).min().unwrap_or(i + 1);
            let positions = sep.iter().map(|&x| position(parent, x)).collect();
            bags[parent].children.push(Child { id: i, positions });
        }

        // Pre-check total work and row count before allocating tables.
        let mut left_work = b.limits.max_work - b.work;
        let mut total_rows = 0u64;
        for (i, scope) in scopes.iter().enumerate() {
            let bag = &bags[i];
            let size = 1u64 << (scope.len() - 1);
            total_rows = total_rows.saturating_add(size);
            if scope.len() - 1 > WIDTH && total_rows > 6_000_000 {
                return Ok(None);
            }
            let cost = (1 + bag.children.len() + bag.forbidden.len().min(4)) as u64;
            let Some(rem) = left_work.checked_sub(size.saturating_mul(cost)) else {
                return Ok(None);
            };
            left_work = rem;
        }

        let mut tree = Self(bags);
        let mut bag_words = vec![0usize; n];
        let mut words = 0usize;
        for (i, scope) in scopes.iter().enumerate() {
            let d = scope.len() - 1;
            let size = 1usize << d;
            let cost = (1 + tree.0[i].children.len() + tree.0[i].forbidden.len().min(4)) as u64;
            if size as u64 > (b.limits.max_work - b.work) / cost {
                return Ok(None);
            }

            // Precompute O(1) incremental cursors (prefix-flip masks) for every child.
            struct LocalCursor {
                id: usize,
                slot: usize,
                piv_mask: usize,
                flips: [usize; CLITS_WIDTH],
            }
            let mut cursors: Vec<LocalCursor> = tree.0[i]
                .children
                .iter()
                .map(|c| {
                    let mut piv_mask = 0usize;
                    let mut bit_mask = [0usize; CLITS_WIDTH];
                    for (cbit, &p) in c.positions.iter().enumerate() {
                        if p == 0 {
                            piv_mask |= 1usize << cbit;
                        } else {
                            bit_mask[p - 1] |= 1usize << cbit;
                        }
                    }
                    let mut flips = [0usize; CLITS_WIDTH];
                    let mut acc = 0usize;
                    for k in 0..d {
                        acc ^= bit_mask[k];
                        flips[k] = acc;
                    }
                    LocalCursor {
                        id: c.id,
                        slot: 0,
                        piv_mask,
                        flips,
                    }
                })
                .collect();

            // Split forbidden clauses by pivot value (shifted right by 1 to match `row`).
            let mut forb_low = Vec::new();
            let mut forb_high = Vec::new();
            for &(vars, neg) in &tree.0[i].forbidden {
                if (vars & 1) == 0 {
                    forb_low.push((vars >> 1, neg >> 1));
                    forb_high.push((vars >> 1, neg >> 1));
                } else if (neg & 1) == 0 {
                    forb_low.push((vars >> 1, neg >> 1));
                } else {
                    forb_high.push((vars >> 1, neg >> 1));
                }
            }

            let eval_side = |tree: &Tree, cursors: &[LocalCursor], high: bool| -> BigUint {
                let mut prod = BigUint::from(1u8);
                for cur in cursors {
                    let slot = if high {
                        cur.slot | cur.piv_mask
                    } else {
                        cur.slot
                    };
                    let c = &tree.0[cur.id];
                    match &c.counts {
                        BagCounts::Released => prod *= tree.count_slot(cur.id, slot),
                        BagCounts::Dense(v) => {
                            if v[slot] == BigUint::ZERO {
                                return BigUint::ZERO;
                            }
                            prod *= &v[slot];
                        }
                        BagCounts::Sparse { .. } => {
                            if let Some(val) = c.counts.get(slot) {
                                prod *= val;
                            } else {
                                return BigUint::ZERO;
                            }
                        }
                    }
                }
                prod
            };

            let (stored, w_i) = if size >= 256 {
                let nwords = size.div_ceil(64);
                let mut bits = vec![0u64; nwords];
                let mut prefix = Vec::with_capacity(nwords);
                let mut vals = Vec::new();
                let mut w_i = nwords + nwords.div_ceil(2);
                if words + w_i > b.limits.max_clauses {
                    return Ok(None);
                }
                for row in 0..size {
                    if (row & 63) == 0 {
                        prefix.push(vals.len() as u32);
                    }
                    b.tick(cost)?;
                    let low_ok = !forb_low.iter().any(|&(vm, nm)| row & vm == nm);
                    let high_ok = !forb_high.iter().any(|&(vm, nm)| row & vm == nm);
                    let mut count = BigUint::ZERO;
                    if low_ok {
                        count += eval_side(&tree, &cursors, false);
                    }
                    if high_ok {
                        count += eval_side(&tree, &cursors, true);
                    }
                    if count != BigUint::ZERO {
                        bits[row >> 6] |= 1u64 << (row & 63);
                        w_i += count.bits().div_ceil(64).max(1) as usize;
                        if words + w_i > b.limits.max_clauses {
                            return Ok(None);
                        }
                        vals.push(count);
                    }
                    if row + 1 < size {
                        let tz = (row + 1).trailing_zeros() as usize;
                        for cur in &mut cursors {
                            cur.slot ^= cur.flips[tz];
                        }
                    }
                }
                (BagCounts::Sparse { bits, prefix, vals }, w_i)
            } else {
                let mut counts = Vec::with_capacity(size);
                let mut w_i = 0usize;
                for row in 0..size {
                    b.tick(cost)?;
                    let low_ok = !forb_low.iter().any(|&(vm, nm)| row & vm == nm);
                    let high_ok = !forb_high.iter().any(|&(vm, nm)| row & vm == nm);
                    let mut count = BigUint::ZERO;
                    if low_ok {
                        count += eval_side(&tree, &cursors, false);
                    }
                    if high_ok {
                        count += eval_side(&tree, &cursors, true);
                    }
                    w_i += count.bits().div_ceil(64).max(1) as usize;
                    if words + w_i > b.limits.max_clauses {
                        return Ok(None);
                    }
                    counts.push(count);
                    if row + 1 < size {
                        let tz = (row + 1).trailing_zeros() as usize;
                        for cur in &mut cursors {
                            cur.slot ^= cur.flips[tz];
                        }
                    }
                }
                (BagCounts::Dense(counts), w_i)
            };
            words += w_i;
            bag_words[i] = w_i;
            tree.0[i].counts = stored;

            // Release large child tables whose own children are all resident.
            let child_ids: Vec<usize> = tree.0[i].children.iter().map(|c| c.id).collect();
            for cid in child_ids {
                let saved = bag_words[cid];
                if saved >= 512
                    && tree.0[cid]
                        .children
                        .iter()
                        .all(|gc| !tree.0[gc.id].counts.is_released())
                {
                    words -= saved;
                    bag_words[cid] = 0;
                    tree.0[cid].counts = BagCounts::Released;
                }
            }
        }
        let total = tree.count_slot(n - 1, 0);
        Ok(Some((tree, total, words)))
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
                counts: BagCounts::Released,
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
            tree.0[i].counts = BagCounts::Dense(counts);
        }
        let total = tree.count_slot(n - 1, 0);
        if total == BigUint::ZERO {
            return Ok(Some(DEAD));
        }
        self.words = words;
        self.push(total, Kind::Local(Box::new(tree))).map(Some)
    }
}
