//! Adapted from Ganak v2.10.1, src/frontier_tables.hpp (word_count).
//! Copyright (C) 2026 Authors of GANAK. MIT, see LICENSE-GANAK.
//! Keep the masks for rank decoding instead of just summing their sizes.
use super::*;

pub(super) struct Words {
    ids: Box<[u16]>,
    allowed: Box<[u64]>,
}

impl Words {
    pub(super) fn unrank(&self, rank: &BigUint, bits: &mut [bool]) {
        let mut rank = u32::try_from(rank).expect("small table rank");
        for (block, &mask) in self.allowed.iter().enumerate() {
            if rank >= mask.count_ones() {
                rank -= mask.count_ones();
                continue;
            }
            let mut row = mask;
            for _ in 0..rank {
                row &= row - 1;
            }
            let assignment = (block << 6) | row.trailing_zeros() as usize;
            for (i, &v) in self.ids.iter().enumerate() {
                bits[v as usize] = assignment & (1 << i) != 0;
            }
            return;
        }
        unreachable!("rank exceeds table count")
    }
}

impl<const N: usize> Compiler<'_, N> {
    // Every bit of the residual must be projected. Retain at most 64
    // words per leaf since many leaves can coexist in the decision DAG.
    pub(super) fn words(&mut self, rows: &[Clause<N>], active: Mask<N>) -> Res<Option<usize>> {
        let n = active.len() as usize;
        if n > 12 {
            return Ok(None);
        }
        let blocks = 1usize << n.saturating_sub(6);
        let storage = blocks + n.div_ceil(4);
        if self.words + storage + 1 > self.b.limits.max_clauses {
            return Ok(None);
        }
        self.b.tick((blocks + n) as u64)?;
        let ids: Box<[u16]> = active.indices().map(|i| i as u16).collect();
        let mut allowed = vec![u64::MAX; blocks];
        // Truth tables for bits 0..6 in binary assignment order.
        const TRUTH: [u64; 6] = [
            0xaaaaaaaaaaaaaaaa,
            0xcccccccccccccccc,
            0xf0f0f0f0f0f0f0f0,
            0xff00ff00ff00ff00,
            0xffff0000ffff0000,
            0xffffffff00000000,
        ];
        for c in rows {
            let mut low = 0;
            let mut fixed = 0;
            let mut free = blocks - 1;
            for (i, &v) in ids.iter().enumerate() {
                let bit = Mask::bit(v as usize);
                if !c.vars().overlaps(bit) {
                    continue;
                }
                let negative = c.neg.overlaps(bit);
                if i < 6 {
                    low |= if negative { !TRUTH[i] } else { TRUTH[i] };
                } else {
                    let high = 1 << (i - 6);
                    free &= !high;
                    if negative {
                        fixed |= high;
                    }
                }
            }
            // Visit precisely the blocks where all high literals are false.
            self.b.tick(n as u64 + (1u64 << free.count_ones()))?;
            let mut subset = free;
            loop {
                allowed[fixed | subset] &= low;
                if subset == 0 {
                    break;
                }
                subset = (subset - 1) & free;
            }
        }
        if n < 6 {
            allowed[0] &= (1u64 << (1 << n)) - 1;
        }
        let count = allowed.iter().map(|w| w.count_ones()).sum::<u32>();
        if count == 0 {
            return Ok(Some(DEAD));
        }
        self.words += storage;
        let table = Words {
            ids,
            allowed: allowed.into_boxed_slice(),
        };
        self.push(count.into(), Kind::Words(Box::new(table)))
            .map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_indices_and_signed_clauses_match_every_rank() {
        // Include high-only clauses and bits on both sides of a mask boundary.
        let positions = [2, 5, 9, 30, 98, 126, 127, 128, 129, 201, 205, 255];
        for n in [3, 6, 7, 9, 12] {
            let ids = &positions[..n];
            let bit = |j: usize| Mask::<2>::bit(ids[j]);
            let active = (0..n).fold(Mask::EMPTY, |m, i| m.union(bit(i)));
            let rows = (0..n)
                .map(|i| Clause {
                    pos: bit(i),
                    neg: bit((i + 1) % n).union(bit((i + 2) % n)),
                })
                .collect::<Vec<_>>();
            let expected = (0..1usize << n)
                .filter(|x| {
                    let high = |i: usize| x & (1 << (i % n)) != 0;
                    (0..n).all(|i| high(i) || !high(i + 1) || !high(i + 2))
                })
                .collect::<Vec<_>>();
            let mut b = Budget {
                limits: Limits::default(),
                start: Instant::now(),
                work: 0,
                time_check_in: 0,
            };
            let mut compiler = Compiler {
                b: &mut b,
                projected: active,
                nodes: Vec::new(),
                words: 0,
                cache: HashMap::new(),
                cache_left: 0,
                live_left: 0,
            };
            let index = compiler.words(&rows, active).unwrap().unwrap();
            let node = &compiler.nodes[index];
            assert_eq!(node.count, expected.len().into());
            let Kind::Words(table) = &node.kind else {
                panic!("expected word table")
            };
            for (rank, assignment) in expected.into_iter().enumerate() {
                let mut bits = [false; 256];
                table.unrank(&rank.into(), &mut bits);
                for (i, &id) in ids.iter().enumerate() {
                    assert_eq!(bits[id], assignment & (1 << i) != 0);
                }
            }
        }
    }
}
