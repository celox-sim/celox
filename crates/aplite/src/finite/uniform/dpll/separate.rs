//! Exact counts for a binary CNF with small separators. Eliminating a
//! vertex makes its remaining neighbours a clique. Once those separator
//! bits are fixed, the eliminated subtree is independent of the rest.
use super::*;

struct Bag {
    bit: u128,
    separator: u128,
    // For each pivot value, which separator bits must be true or false?
    require: [(u128, u128); 2],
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

impl Tables {
    fn count(&self, index: usize, assignment: u128) -> u128 {
        let bag = &self.bags[index];
        // Pack the assignment in increasing separator-bit order.
        let mut mask = bag.separator;
        let mut slot = 0;
        let mut stride = 1;
        while mask != 0 {
            if assignment & mask.isolate_lowest_one() != 0 {
                slot |= stride;
            }
            stride <<= 1;
            mask &= mask - 1;
        }
        let value = bag.counts[slot];
        if value < INDIRECT {
            value.into()
        } else {
            self.large[(value - INDIRECT) as usize]
        }
    }

    fn branch(&self, index: usize, assignment: u128, high: bool) -> u128 {
        let bag = &self.bags[index];
        let (ones, zeros) = bag.require[high as usize];
        if ones & !assignment != 0 || zeros & assignment != 0 {
            return 0;
        }
        let bits = if high {
            assignment | bag.bit
        } else {
            assignment
        };
        let mut count = 1;
        for &child in &bag.children {
            count *= self.count(child, bits);
            if count == 0 {
                break;
            }
        }
        count
    }

    pub(super) fn unrank(&self, rank: &BigUint, bits: &mut [bool]) {
        let mut assignment = 0;
        let mut stack = vec![(self.bags.len() - 1, u128::try_from(rank).unwrap())];
        while let Some((index, mut rank)) = stack.pop() {
            let bag = &self.bags[index];
            let low = self.branch(index, assignment, false);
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
        // its tables. At most 2^20 compact entries per separator.
        let mut left = b.limits.max_clauses.saturating_sub(words);
        for bag in &self.bags {
            let width = bag.separator.count_ones();
            if width > 20 {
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
            let cost = 1 + 2 * bag.children.len() as u64;
            if words > b.limits.max_clauses || size as u64 > (b.limits.max_work - b.work) / cost {
                return Ok(None);
            }
            let mut counts = Vec::with_capacity(size);
            // Enumerate subsets in the same order as count's packed index.
            let mut assignment = 0u128;
            for _ in 0..size {
                b.tick(cost)?;
                let count =
                    self.branch(index, assignment, false) + self.branch(index, assignment, true);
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
        // All intermediate counts fit in u128, including a completely
        // unconstrained component. Wider components continue with DPLL.
        let n = active.len() as usize;
        if n > 127 || rows.iter().any(|c| c.vars().len() != 2) {
            return Ok(None);
        }
        let names = active.indices().collect::<Vec<_>>();
        let mut positions = vec![0; 128 * N];
        for (i, &name) in names.iter().enumerate() {
            positions[name] = i;
        }
        let mut graph = vec![0u128; n];
        let mut required = vec![[(0u128, 0u128); 2]; n];
        self.b.tick(2 * rows.len() as u64)?;
        for c in rows {
            // Store both directions now. Only the first endpoint
            // eliminated checks the clause against its separator.
            let pair = c.vars();
            for i in pair.indices() {
                let j = pair.without(Mask::bit(i)).indices().next().unwrap();
                let neighbor = 1 << positions[j];
                graph[positions[i]] |= neighbor;
                let (ones, zeros) =
                    &mut required[positions[i]][c.neg.overlaps(Mask::bit(i)) as usize];
                if c.pos.overlaps(Mask::bit(j)) {
                    *ones |= neighbor;
                } else {
                    *zeros |= neighbor;
                }
            }
        }
        let mut bags = Vec::new();
        let mut live = (1u128 << n) - 1;
        while live != 0 {
            // Minimum fill prefers a cut introducing few new edges.
            let mut best = (u32::MAX, 0, 0);
            for i in Mask([live]).indices() {
                let adjacent = graph[i] & live;
                self.b.tick(1 + adjacent.count_ones() as u64)?;
                let fill = Mask([adjacent])
                    .indices()
                    .map(|j| (adjacent & !graph[j]).count_ones() - 1)
                    .sum();
                best = best.min((fill, adjacent.count_ones(), i));
            }
            let i = best.2;
            let bit = 1u128 << i;
            live &= !bit;
            let separator = graph[i] & live;
            if separator == 0 && live != 0 {
                return Ok(None);
            }
            for j in Mask([separator]).indices() {
                graph[j] |= separator & !(1 << j);
            }
            let require = required[i].map(|(ones, zeros)| (ones & separator, zeros & separator));
            bags.push(Bag {
                bit,
                separator,
                require,
                children: Vec::new(),
                counts: Vec::new(),
            });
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
