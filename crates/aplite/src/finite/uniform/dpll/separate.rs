//! Exact counts for a sparse CNF with small separators. Eliminating a
//! vertex makes its remaining neighbours a clique. Once those separator
//! bits are fixed, the eliminated subtree is independent of the rest.
use super::*;

mod order;

struct Bag {
    bit: u128,
    separator: u128,
    // For each pivot value, which separator bits must be true or false?
    require: [(u128, u128); 2],
    // Each longer clause is checked when its first variable is removed.
    longer: Vec<(u128, u128)>,
    children: Vec<usize>,
    counts: Counts,
    maximum: u128,
}

pub(super) struct Tables {
    names: Vec<usize>,
    bags: Vec<Bag>,
}

// A whole table shares one width. A row has at most two pivot choices
// times the product of the children's maxima. Each child counts disjoint
// bits, so even this upper bound fits in 128 bits.
enum Counts {
    Released,
    Byte(Vec<u8>),
    Short(Vec<u16>),
    Word(Vec<u32>),
    Wide(Vec<u64>),
    Full(Vec<u128>),
}

impl Counts {
    fn new(bits: u32, size: usize) -> Self {
        match bits {
            0..=8 => Self::Byte(Vec::with_capacity(size)),
            9..=16 => Self::Short(Vec::with_capacity(size)),
            17..=32 => Self::Word(Vec::with_capacity(size)),
            33..=64 => Self::Wide(Vec::with_capacity(size)),
            _ => Self::Full(Vec::with_capacity(size)),
        }
    }

    fn push(&mut self, count: u128) {
        match self {
            Self::Released => unreachable!(),
            Self::Byte(t) => t.push(count as u8),
            Self::Short(t) => t.push(count as u16),
            Self::Word(t) => t.push(count as u32),
            Self::Wide(t) => t.push(count as u64),
            Self::Full(t) => t.push(count),
        }
    }

    fn get(&self, i: usize) -> u128 {
        match self {
            Self::Released => unreachable!(),
            Self::Byte(t) => t[i] as u128,
            Self::Short(t) => t[i] as u128,
            Self::Word(t) => t[i] as u128,
            Self::Wide(t) => t[i] as u128,
            Self::Full(t) => t[i],
        }
    }

    fn words(&self) -> usize {
        match self {
            Self::Released => 0,
            Self::Byte(t) => t.len().div_ceil(8),
            Self::Short(t) => t.len().div_ceil(4),
            Self::Word(t) => t.len().div_ceil(2),
            Self::Wide(t) => t.len(),
            Self::Full(t) => t.len() * 2,
        }
    }
}

const MAX_WIDTH: usize = 25;

impl Bag {
    // Pack an assignment in increasing separator-bit order.
    fn slot(&self, assignment: u128) -> usize {
        Mask([self.separator])
            .indices()
            .enumerate()
            .fold(0, |slot, (k, i)| {
                slot | (((assignment >> i) & 1) as usize) << k
            })
    }

    fn allows(&self, assignment: u128, high: bool) -> bool {
        let (ones, zeros) = self.require[high as usize];
        ones & !assignment == 0
            && zeros & assignment == 0
            && self
                .longer
                .iter()
                .all(|&(vars, neg)| assignment & vars != neg)
    }
}

// Incrementing a binary parent index flips a prefix of its bits. Project
// each possible prefix onto the child once, instead of packing every row.
struct Cursor<'a> {
    child: &'a Bag,
    slot: usize,
    pivot: usize,
    flips: [usize; MAX_WIDTH],
}

impl<'a> Cursor<'a> {
    fn new(parent: &Bag, child: &'a Bag) -> Self {
        let mut flips = [0; MAX_WIDTH];
        let mut prefix = 0;
        for (k, i) in Mask([parent.separator]).indices().enumerate() {
            prefix |= 1 << i;
            flips[k] = child.slot(prefix);
        }
        Self {
            child,
            slot: 0,
            pivot: child.slot(parent.bit),
            flips,
        }
    }
}

impl Tables {
    fn count(&self, index: usize, assignment: u128) -> u128 {
        let bag = &self.bags[index];
        if !matches!(bag.counts, Counts::Released) {
            return bag.counts.get(bag.slot(assignment));
        }
        // Released tables have only resident children. Rebuild one row
        // for the selected assignment without recursively expanding a tree.
        [false, true]
            .into_iter()
            .map(|high| {
                let value = if high {
                    assignment | bag.bit
                } else {
                    assignment & !bag.bit
                };
                if !bag.allows(value, high) {
                    return 0;
                }
                bag.children
                    .iter()
                    .map(|&i| {
                        let child = &self.bags[i];
                        child.counts.get(child.slot(value))
                    })
                    .product::<u128>()
            })
            .sum()
    }

    pub(super) fn unrank(&self, rank: &BigUint, bits: &mut [bool]) {
        let mut assignment = 0;
        let mut stack = vec![(self.bags.len() - 1, u128::try_from(rank).unwrap())];
        while let Some((index, mut rank)) = stack.pop() {
            let bag = &self.bags[index];
            let low = if bag.allows(assignment, false) {
                bag.children
                    .iter()
                    .map(|&child| self.count(child, assignment))
                    .product()
            } else {
                0
            };
            if rank >= low {
                rank -= low;
                assignment |= bag.bit;
            }
            for &child in &bag.children {
                let radix = self.count(child, assignment);
                stack.push((child, rank % radix));
                rank /= radix;
            }
        }
        for (i, &original) in self.names.iter().enumerate() {
            bits[original] = assignment & (1 << i) != 0;
        }
    }

    /// Exact inverse of `unrank`: returns the unique rank in `0..total` if `bits`
    /// satisfies every clause in this separator-table decomposition, or `None` otherwise.
    pub(super) fn rank(&self, bits: &[bool]) -> Option<BigUint> {
        let m = self.bags.len();
        if m == 0 {
            return None;
        }
        let mut assignment = 0u128;
        for (i, &original) in self.names.iter().enumerate() {
            if bits[original] {
                assignment |= 1u128 << i;
            }
        }
        let mut ranks = vec![0u128; m];
        for index in 0..m {
            let bag = &self.bags[index];
            let high = assignment & bag.bit != 0;
            if !bag.allows(assignment, high) {
                return None;
            }
            let mut r = 0u128;
            for &child in bag.children.iter().rev() {
                let radix = self.count(child, assignment);
                r = r * radix + ranks[child];
            }
            if high {
                let low_assign = assignment & !bag.bit;
                let low = if bag.allows(low_assign, false) {
                    bag.children
                        .iter()
                        .map(|&child| self.count(child, low_assign))
                        .product()
                } else {
                    0
                };
                r += low;
            }
            ranks[index] = r;
        }
        Some(BigUint::from(ranks[m - 1]))
    }

    /// Compile an all-visible `<= 127`-variable CNF directly from a precomputed
    /// min-fill/SA elimination order using compact released separator tables.
    pub(super) fn compile_clits(
        n: usize,
        clauses: &[Vec<preprocess::CLit>],
        order: &[usize],
        b: &mut Budget,
    ) -> Res<Option<(Self, BigUint, usize)>> {
        if n == 0 || n > 127 || order.len() != n {
            return Ok(None);
        }
        if clauses.iter().any(|c| c.len() > MAX_WIDTH + 1) {
            return Ok(None);
        }
        let mut adj = [0u128; 127];
        for c in clauses {
            if c.is_empty() {
                return Ok(None);
            }
            b.tick(1 + c.len() as u64)?;
            let mut mask = 0u128;
            for &l in c {
                mask |= 1u128 << preprocess::lit_var(l);
            }
            for i in Mask([mask]).indices() {
                adj[i] |= mask & !(1u128 << i);
            }
        }
        let mut bags = Vec::with_capacity(n);
        let mut rank = vec![0usize; n];
        for (index, &i) in order.iter().enumerate() {
            rank[i] = index;
            let sep = adj[i];
            if sep.count_ones() as usize > MAX_WIDTH {
                return Ok(None);
            }
            let clear_i = !(1u128 << i);
            for j in Mask([sep]).indices() {
                adj[j] = (adj[j] | sep) & clear_i & !(1u128 << j);
            }
            bags.push(Bag {
                bit: 1u128 << i,
                separator: sep,
                require: [(0, 0); 2],
                longer: Vec::new(),
                children: Vec::new(),
                counts: Counts::Released,
                maximum: 0,
            });
        }
        for c in clauses {
            let mut vars = 0u128;
            let mut neg = 0u128;
            let mut first = usize::MAX;
            for &l in c {
                let v = preprocess::lit_var(l);
                let bit = 1u128 << v;
                vars |= bit;
                if !preprocess::lit_pos(l) {
                    neg |= bit;
                }
                first = first.min(rank[v]);
            }
            let bag = &mut bags[first];
            if c.len() >= 3 {
                bag.longer.push((vars, neg));
            } else {
                let (ones, zeros) = &mut bag.require[(neg & bag.bit != 0) as usize];
                *ones |= vars & !neg & !bag.bit;
                *zeros |= neg & !bag.bit;
            }
        }
        for i in 0..n - 1 {
            let parent = (i + 1..n)
                .find(|&j| bags[i].separator & bags[j].bit != 0)
                .unwrap_or(i + 1);
            bags[parent].children.push(i);
        }
        let mut tables = Self {
            names: (0..n).collect(),
            bags,
        };
        let Some((count, words)) = tables.fill(b, 0)? else {
            return Ok(None);
        };
        Ok(Some((tables, count.into(), words)))
    }

    fn fill(&mut self, b: &mut Budget, mut words: usize) -> Res<Option<(u128, usize)>> {
        // Reject a wide decomposition before spending work on any of
        // its tables. At most 2^25 compact entries per separator.
        let mut left = b.limits.max_work - b.work;
        for bag in &self.bags {
            let width = bag.separator.count_ones();
            if width as usize > MAX_WIDTH {
                return Ok(None);
            }
            let cost = 1 + 2 * (bag.children.len() + bag.longer.len()) as u64;
            let Some(rest) = left.checked_sub(cost << width) else {
                return Ok(None);
            };
            left = rest;
        }
        let start = words;
        for index in 0..self.bags.len() {
            let bag = &self.bags[index];
            let separator = bag.separator;
            let size = 1usize << separator.count_ones();
            let bound = bag
                .children
                .iter()
                .fold(2u128, |p, &i| p * self.bags[i].maximum);
            let bits = 128 - bound.leading_zeros();
            let bytes = bits.div_ceil(8).max(1).next_power_of_two() as usize;
            words += (size * bytes).div_ceil(8);
            let cost = 1 + 2 * (bag.children.len() + bag.longer.len()) as u64;
            if words > b.limits.max_clauses || size as u64 > (b.limits.max_work - b.work) / cost {
                return Ok(None);
            }
            let mut counts = Counts::new(bits, size);
            let mut maximum = 0;
            // Enumerate subsets in the same order as count's packed index.
            let mut assignment = 0u128;
            // Project each prefix and the pivot through the child's slot map.
            for &i in &bag.children {
                b.tick(
                    (separator.count_ones() as u64 + 1)
                        * self.bags[i].separator.count_ones() as u64,
                )?;
            }
            let mut children = bag
                .children
                .iter()
                .map(|&i| Cursor::new(bag, &self.bags[i]))
                .collect::<Vec<_>>();
            for row in 0..size {
                b.tick(cost)?;
                let mut low = u128::from(bag.allows(assignment, false));
                let mut high = u128::from(bag.allows(assignment | bag.bit, true));
                for cursor in &mut children {
                    if row != 0 {
                        cursor.slot ^= cursor.flips[row.trailing_zeros() as usize];
                    }
                    let table = &cursor.child.counts;
                    if low != 0 {
                        low *= table.get(cursor.slot);
                    }
                    if high != 0 {
                        high *= table.get(cursor.slot | cursor.pivot);
                    }
                }
                let count = low + high;
                debug_assert!(count <= bound);
                maximum = maximum.max(count);
                counts.push(count);
                assignment = assignment.wrapping_sub(separator) & separator;
            }
            // A child table has just had its last full scan. Release large
            // ones unless doing so would require more than one level of
            // recomputation on a draw.
            for k in 0..self.bags[index].children.len() {
                let i = self.bags[index].children[k];
                let child = &self.bags[i];
                let saved = child.counts.words();
                if saved >= 512
                    && child
                        .children
                        .iter()
                        .all(|&j| !matches!(self.bags[j].counts, Counts::Released))
                {
                    words -= saved;
                    self.bags[i].counts = Counts::Released;
                }
            }
            self.bags[index].counts = counts;
            self.bags[index].maximum = maximum;
        }
        Ok(Some((self.count(self.bags.len() - 1, 0), words - start)))
    }
}

impl<const N: usize> Compiler<'_, N> {
    pub(super) fn separate(&mut self, rows: &[Clause<N>], active: Mask<N>) -> Res<Option<usize>> {
        let n = active.len() as usize;
        // The count of any subset of these 127 bits fits in u128.
        if n > 127 || rows.iter().any(|c| c.vars().len() as usize > MAX_WIDTH + 1) {
            return Ok(None);
        }
        let longer = rows.iter().any(|c| c.vars().len() >= 3);
        // Dense CNF usually benefits more from propagation than
        // from allocating a table for every boundary assignment.
        if longer && rows.len() > 2 * n {
            return Ok(None);
        }
        let names = active.indices().collect::<Vec<_>>();
        let mut positions = vec![0; 128 * N];
        for (i, &name) in names.iter().enumerate() {
            positions[name] = i;
        }
        let pack = |mask: Mask<N>| {
            mask.indices()
                .fold(0u128, |bits, i| bits | (1 << positions[i]))
        };
        let mut graph = vec![0u128; n];
        for c in rows {
            self.b.tick(c.vars().len().max(3) as u64)?;
            let vars = pack(c.vars());
            for i in Mask([vars]).indices() {
                graph[i] |= vars & !(1 << i);
            }
        }
        let (order, separators) = order::plan(&graph, longer, self.b)?;
        let mut bags = Vec::new();
        let mut rank = vec![0; n];
        for (index, &i) in order.iter().enumerate() {
            rank[i] = index;
            bags.push(Bag {
                bit: 1 << i,
                separator: separators[index],
                require: [(0, 0); 2],
                longer: Vec::new(),
                children: Vec::new(),
                counts: Counts::Released,
                maximum: 0,
            });
        }
        // Give each clause to its earliest pivot. Its other variables
        // necessarily belong to that pivot's separator.
        for c in rows {
            let vars = pack(c.vars());
            let neg = pack(c.neg);
            let first = Mask([vars]).indices().map(|i| rank[i]).min().unwrap();
            let bag = &mut bags[first];
            if vars.count_ones() >= 3 {
                bag.longer.push((vars, neg));
            } else {
                let (ones, zeros) = &mut bag.require[(neg & bag.bit != 0) as usize];
                *ones |= vars & !neg & !bag.bit;
                *zeros |= neg & !bag.bit;
            }
        }
        // The first later neighbour becomes the parent. The fill
        // edges put every other separator bit in that parent's bag.
        for i in 0..n - 1 {
            let parent = (i + 1..n)
                .find(|&j| bags[i].separator & bags[j].bit != 0)
                .unwrap();
            bags[parent].children.push(i);
        }
        let mut tables = Tables { names, bags };
        let Some((count, words)) = tables.fill(self.b, self.words)? else {
            return Ok(None);
        };
        if count == 0 {
            return Ok(Some(DEAD));
        }
        self.words += words;
        self.push(count.into(), Kind::Separate(Box::new(tables)))
            .map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_creates_a_long_clause_with_one_rank_per_visible_tuple() {
        let names = ["a", "b", "c", "d", "e", "hidden"];
        let [a, b, c, d, e, h] = names.map(|s| crate::var(s.into(), Sort::Bool));
        let or = |x, y| crate::node(Sort::Bool, "or", vec![x, y]);
        // Resolving h forbids only (0,1,0,1,0). When both sides are
        // already satisfied either witness works for the same tuple.
        let formula = crate::and(
            or(or(a, crate::not(b)), h.clone()),
            or(or(c, crate::not(d)), or(e, crate::not(h))),
        );
        let selected = names[..5].iter().copied().collect();
        let mut budget = Budget {
            limits: Limits::default(),
            start: Instant::now(),
            work: 0,
            time_check_in: 0,
        };
        let tree = Dpll::compile::<1>(&formula, &names, &selected, &mut budget)
            .unwrap()
            .unwrap();
        assert!(matches!(tree.nodes[tree.root].kind, Kind::Separate(_)));
        assert_eq!(tree.count(), &31u8.into());
        let mut seen = HashSet::new();
        for rank in 0..31u8 {
            let model = tree.unrank(&rank.into());
            let [a, b, c, d, e, h] = names.map(|s| model[s] == Scalar::Bool(true));
            assert!((a || !b || h) && (c || !d || e || !h));
            assert!(seen.insert([a, b, c, d, e]));
        }
    }
}
