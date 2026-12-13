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
    // Each ternary clause is checked when its first variable is removed.
    ternary: Vec<(u128, u128)>,
    children: Vec<usize>,
    counts: Vec<u32>,
}

pub(super) struct Tables {
    names: Vec<usize>,
    bags: Vec<Bag>,
    large: Vec<u128>,
}

// Store small counts inline. The high bit marks an index into large.
const INDIRECT: u32 = 1 << 31;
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
                .ternary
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
        self.decode(bag.counts[bag.slot(assignment)])
    }

    fn decode(&self, value: u32) -> u128 {
        if value < INDIRECT {
            value.into()
        } else {
            self.large[(value - INDIRECT) as usize]
        }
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

    fn fill(&mut self, b: &mut Budget, mut words: usize) -> Res<Option<(u128, usize)>> {
        // Reject a wide decomposition before spending work on any of
        // its tables. At most 2^25 compact entries per separator.
        let mut left = b.limits.max_clauses.saturating_sub(words);
        for bag in &self.bags {
            let width = bag.separator.count_ones();
            if width as usize > MAX_WIDTH {
                return Ok(None);
            }
            let Some(rest) = left.checked_sub((1usize << width).div_ceil(2)) else {
                return Ok(None);
            };
            left = rest;
        }
        let start = words;
        for index in 0..self.bags.len() {
            let bag = &self.bags[index];
            let separator = bag.separator;
            let size = 1usize << separator.count_ones();
            words += size.div_ceil(2);
            let cost = 1 + 2 * (bag.children.len() + bag.ternary.len()) as u64;
            if words > b.limits.max_clauses || size as u64 > (b.limits.max_work - b.work) / cost {
                return Ok(None);
            }
            let mut counts = Vec::with_capacity(size);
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
                        low *= self.decode(table[cursor.slot]);
                    }
                    if high != 0 {
                        high *= self.decode(table[cursor.slot | cursor.pivot]);
                    }
                }
                let count = low + high;
                counts.push(if count < INDIRECT as u128 {
                    count as u32
                } else {
                    words += 2;
                    if words > b.limits.max_clauses || self.large.len() >= INDIRECT as usize {
                        return Ok(None);
                    }
                    self.large.push(count);
                    INDIRECT | (self.large.len() - 1) as u32
                });
                assignment = assignment.wrapping_sub(separator) & separator;
            }
            self.bags[index].counts = counts;
        }
        Ok(Some((self.count(self.bags.len() - 1, 0), words - start)))
    }
}

impl<const N: usize> Compiler<'_, N> {
    pub(super) fn separate(&mut self, rows: &[Clause<N>], active: Mask<N>) -> Res<Option<usize>> {
        let n = active.len() as usize;
        // The count of any subset of these 127 bits fits in u128.
        if n > 127 || rows.iter().any(|c| c.vars().len() > 3) {
            return Ok(None);
        }
        let ternary = rows.iter().any(|c| c.vars().len() == 3);
        // Dense 3-SAT usually benefits more from propagation than
        // from allocating a table for every boundary assignment.
        if ternary && rows.len() > 2 * n {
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
        self.b.tick(3 * rows.len() as u64)?;
        for c in rows {
            let vars = pack(c.vars());
            for i in Mask([vars]).indices() {
                graph[i] |= vars & !(1 << i);
            }
        }
        let (order, separators) = order::plan(&graph, ternary, self.b)?;
        let mut bags = Vec::new();
        let mut rank = vec![0; n];
        for (index, &i) in order.iter().enumerate() {
            rank[i] = index;
            bags.push(Bag {
                bit: 1 << i,
                separator: separators[index],
                require: [(0, 0); 2],
                ternary: Vec::new(),
                children: Vec::new(),
                counts: Vec::new(),
            });
        }
        // Give each clause to its earliest pivot. Its other variables
        // necessarily belong to that pivot's separator.
        for c in rows {
            let vars = pack(c.vars());
            let neg = pack(c.neg);
            let first = Mask([vars]).indices().map(|i| rank[i]).min().unwrap();
            let bag = &mut bags[first];
            if vars.count_ones() == 3 {
                bag.ternary.push((vars, neg));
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
        let mut tables = Tables {
            names,
            bags,
            large: Vec::new(),
        };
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
