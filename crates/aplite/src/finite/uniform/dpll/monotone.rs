//! Exact bitwise solver for unate (monotone) 2/3-CNF components (`n <= 127`).
//!
//! When every variable in an all-visible component appears with at most one
//! polarity and every clause has length 2 or 3, flipping negative-only variables
//! yields a purely positive 2/3-CNF whose satisfying assignments are precisely
//! the complements of sets `F` containing no 2-clause and no 3-clause.
//!
//! Counting enumerates `F` in descending-degree order using `u128` bitmasks
//! (`m2[v]` and `tri[u][v]`), materializing a compact top-level tree for
//! microsecond exact bijective unranking.
use super::preprocess::{CLit, lit_pos, lit_var};
use super::*;

const MAX_NODES: usize = 16_000;
const LEAF_WORK_THRESHOLD: u64 = 4_000;

struct MonoNode {
    /// `(ordered_var_idx, subtree_count, child_node_id_or_u32_max)`
    children: Box<[(u8, u128, u32)]>,
}

pub(super) struct MonotonePlan {
    n: usize,
    /// Maps ordered bit position `0..n` back to original component variable ID.
    order: Box<[u8]>,
    /// True if original variable `v` appeared only negatively (so normalized `x' = !x`).
    flip: Box<[bool]>,
    m2: Vec<u128>,
    tri: Vec<u128>,
    nodes: Vec<MonoNode>,
    root: u32,
    pub(super) total: BigUint,
}

impl MonotonePlan {
    /// Attempt to compile an all-visible unate 2/3-CNF component (`n <= 127`).
    pub(super) fn compile(
        n: usize,
        clauses: &[Vec<CLit>],
        b: &mut Budget,
    ) -> Res<Option<(Self, usize)>> {
        if !(13..=127).contains(&n) || clauses.is_empty() {
            return Ok(None);
        }
        let mut seen_pos = 0u128;
        let mut seen_neg = 0u128;
        let mut has_tri = false;
        let mut deg = [0u32; 127];

        for c in clauses {
            let len = c.len();
            if len != 2 && len != 3 {
                return Ok(None);
            }
            if len == 3 {
                has_tri = true;
            }
            let w = if len == 2 { 4 } else { 1 };
            for &l in c {
                let v = lit_var(l);
                let bit = 1u128 << v;
                if lit_pos(l) {
                    seen_pos |= bit;
                } else {
                    seen_neg |= bit;
                }
                deg[v] = deg[v].saturating_add(w);
            }
        }
        if !has_tri || (seen_pos & seen_neg) != 0 {
            return Ok(None);
        }
        b.tick(clauses.len() as u64 + (n * n) as u64)?;

        let mut flip = vec![false; n];
        for (v, f) in flip.iter_mut().enumerate() {
            *f = (seen_neg >> v) & 1 != 0;
        }

        // Descending degree ordering shrinks candidate sets fastest.
        let mut order: Vec<u8> = (0..n as u8).collect();
        order.sort_unstable_by_key(|&v| (std::cmp::Reverse(deg[v as usize]), v));
        let mut pos_of = [0usize; 127];
        for (i, &v) in order.iter().enumerate() {
            pos_of[v as usize] = i;
        }

        let mut m2 = vec![0u128; n];
        let mut tri = vec![0u128; n * n];
        for c in clauses {
            if c.len() == 2 {
                let a = pos_of[lit_var(c[0])];
                let d = pos_of[lit_var(c[1])];
                m2[a] |= 1u128 << d;
                m2[d] |= 1u128 << a;
            } else {
                let a = pos_of[lit_var(c[0])];
                let d = pos_of[lit_var(c[1])];
                let e = pos_of[lit_var(c[2])];
                tri[a * n + d] |= 1u128 << e;
                tri[d * n + a] |= 1u128 << e;
                tri[a * n + e] |= 1u128 << d;
                tri[e * n + a] |= 1u128 << d;
                tri[d * n + e] |= 1u128 << a;
                tri[e * n + d] |= 1u128 << a;
            }
        }

        let mut plan = Self {
            n,
            order: order.into_boxed_slice(),
            flip: flip.into_boxed_slice(),
            m2,
            tri,
            nodes: Vec::new(),
            root: u32::MAX,
            total: BigUint::ZERO,
        };

        let all_mask = (1u128 << n) - 1;
        let mut f_list = Vec::with_capacity(n);
        let mut trial = Budget {
            limits: Limits {
                max_work: ((b.limits.max_work - b.work) / 4).saturating_mul(3),
                ..b.limits.clone()
            },
            start: b.start,
            work: 0,
            time_check_in: 0,
        };
        let res = plan.count_build(&mut f_list, all_mask, 0, &mut trial);
        b.tick(trial.work)?;
        let Ok((total_u128, root)) = res else {
            return Ok(None);
        };
        plan.root = root;
        plan.total = BigUint::from(total_u128);
        let words = 2 * n
            + 2 * n * n
            + plan
                .nodes
                .iter()
                .map(|nd| nd.children.len() * 3)
                .sum::<usize>();
        if words > b.limits.max_clauses {
            return Ok(None);
        }
        Ok(Some((plan, words)))
    }

    /// Zero-allocation exact bitwise counter for leaf subtrees.
    fn count_fast(&self, f_list: &mut Vec<u8>, cand: u128, b: &mut Budget) -> Res<u128> {
        b.tick(1)?;
        let n = self.n;
        let mut total = 1u128;
        let mut rem = cand;
        while rem != 0 {
            let v = rem.trailing_zeros() as usize;
            rem &= rem - 1;
            let mut nc = rem & !self.m2[v];
            for &u in f_list.iter() {
                nc &= !self.tri[u as usize * n + v];
            }
            if nc == 0 {
                total += 1;
            } else if (nc & (nc - 1)) == 0 {
                total += 2;
            } else {
                f_list.push(v as u8);
                total += self.count_fast(f_list, nc, b)?;
                f_list.pop();
            }
        }
        Ok(total)
    }

    /// Count and materialize compact top-level nodes so unranking runs in microseconds.
    fn count_build(
        &mut self,
        f_list: &mut Vec<u8>,
        cand: u128,
        depth: usize,
        b: &mut Budget,
    ) -> Res<(u128, u32)> {
        if cand == 0 {
            return Ok((1, u32::MAX));
        }
        if (cand & (cand - 1)) == 0 {
            return Ok((2, u32::MAX));
        }
        if self.nodes.len() >= MAX_NODES || (depth >= 2 && cand.count_ones() <= 24) {
            let c = self.count_fast(f_list, cand, b)?;
            return Ok((c, u32::MAX));
        }
        let work_before = b.work;
        b.tick(1)?;
        let n = self.n;
        let mut total = 1u128;
        let mut children = Vec::with_capacity(cand.count_ones() as usize);
        let mut rem = cand;
        while rem != 0 {
            let v = rem.trailing_zeros() as usize;
            rem &= rem - 1;
            let mut nc = rem & !self.m2[v];
            for &u in f_list.iter() {
                nc &= !self.tri[u as usize * n + v];
            }
            let (c, cid) = if nc == 0 {
                (1, u32::MAX)
            } else if (nc & (nc - 1)) == 0 {
                (2, u32::MAX)
            } else {
                f_list.push(v as u8);
                let res = self.count_build(f_list, nc, depth + 1, b)?;
                f_list.pop();
                res
            };
            total += c;
            children.push((v as u8, c, cid));
        }
        let heavy = depth == 0
            || (b.work - work_before >= LEAF_WORK_THRESHOLD && self.nodes.len() < MAX_NODES);
        if heavy {
            let id = self.nodes.len() as u32;
            self.nodes.push(MonoNode {
                children: children.into_boxed_slice(),
            });
            Ok((total, id))
        } else {
            Ok((total, u32::MAX))
        }
    }

    fn count_leaf(&self, f_list: &mut Vec<u8>, cand: u128) -> u128 {
        let n = self.n;
        let mut total = 1u128;
        let mut rem = cand;
        while rem != 0 {
            let v = rem.trailing_zeros() as usize;
            rem &= rem - 1;
            let mut nc = rem & !self.m2[v];
            for &u in f_list.iter() {
                nc &= !self.tri[u as usize * n + v];
            }
            if nc == 0 {
                total += 1;
            } else if (nc & (nc - 1)) == 0 {
                total += 2;
            } else {
                f_list.push(v as u8);
                total += self.count_leaf(f_list, nc);
                f_list.pop();
            }
        }
        total
    }

    fn unrank_rec(
        &self,
        node_id: u32,
        f_list: &mut Vec<u8>,
        cand: u128,
        mut r: u128,
        chosen_false: &mut u128,
    ) {
        if r == 0 {
            return;
        }
        r -= 1;
        let n = self.n;
        if node_id != u32::MAX {
            let mut rem = cand;
            for &(v_u8, c, cid) in &self.nodes[node_id as usize].children {
                let v = v_u8 as usize;
                rem &= !(1u128 << v);
                if r < c {
                    *chosen_false |= 1u128 << v;
                    let mut nc = rem & !self.m2[v];
                    for &u in f_list.iter() {
                        nc &= !self.tri[u as usize * n + v];
                    }
                    if nc == 0 {
                        debug_assert_eq!(r, 0);
                        return;
                    }
                    if (nc & (nc - 1)) == 0 {
                        if r == 1 {
                            *chosen_false |= nc;
                        }
                        return;
                    }
                    f_list.push(v_u8);
                    self.unrank_rec(cid, f_list, nc, r, chosen_false);
                    f_list.pop();
                    return;
                }
                r -= c;
            }
            unreachable!("monotone branch rank out of range");
        }

        let mut rem = cand;
        while rem != 0 {
            let v = rem.trailing_zeros() as usize;
            rem &= rem - 1;
            let mut nc = rem & !self.m2[v];
            for &u in f_list.iter() {
                nc &= !self.tri[u as usize * n + v];
            }
            let c = if nc == 0 {
                1
            } else if (nc & (nc - 1)) == 0 {
                2
            } else {
                f_list.push(v as u8);
                let c = self.count_leaf(f_list, nc);
                f_list.pop();
                c
            };
            if r < c {
                *chosen_false |= 1u128 << v;
                if nc == 0 {
                    debug_assert_eq!(r, 0);
                    return;
                }
                if (nc & (nc - 1)) == 0 {
                    if r == 1 {
                        *chosen_false |= nc;
                    }
                    return;
                }
                f_list.push(v as u8);
                self.unrank_rec(u32::MAX, f_list, nc, r, chosen_false);
                f_list.pop();
                return;
            }
            r -= c;
        }
        unreachable!("monotone leaf rank out of range");
    }

    pub(super) fn unrank(&self, rank: &BigUint, bits: &mut [bool]) {
        let r = u128::try_from(rank).expect("monotone rank fits u128");
        let all_mask = (1u128 << self.n) - 1;
        let mut f_list = Vec::with_capacity(self.n);
        let mut chosen_false = 0u128;
        self.unrank_rec(self.root, &mut f_list, all_mask, r, &mut chosen_false);
        for new_i in 0..self.n {
            let orig_v = self.order[new_i] as usize;
            let norm_val = ((chosen_false >> new_i) & 1) == 0;
            bits[orig_v] = norm_val ^ self.flip[orig_v];
        }
    }
}
