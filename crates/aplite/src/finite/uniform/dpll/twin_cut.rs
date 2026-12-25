//! Exact Twin-Clause Quotient DP solver for all-visible CNFs whose binary clauses
//! partition variables into independent pure-negative components coupled by
//! positive cross-component long clauses that collapse into `<= 14` false-twin
//! classes.
//!
//! Two positive cross-clauses `C_a, C_b` are false twins when they touch the exact
//! same set of binary components (one literal per component), have no binary edges
//! between their literals, and have identical binary neighborhoods inside every
//! component. Each twin class `t` of size `m_t` only needs its count `f_t` of
//! active components (`0..=K`) tracked in DP; the exact number of valid ways to
//! cover all `m_t` clauses using `f_t` active components (each non-empty) is
//! `Cover(f_t, m_t) = sum_{j=0}^{f_t} (-1)^j C(f_t, j) (2^{f_t - j} - 1)^{m_t}`,
//! with exact `O(m_t * 2^{f_t})` column-by-column bijective matrix unranking.
use super::preprocess::{CLit, lit_pos, lit_var};
use super::*;

const MAX_CLASSES: usize = 14;
const MAX_COMPS: usize = 15;
const MAX_PATTERNS_PER_COMP: usize = 256;
const MAX_STATES_PER_STAGE: usize = 120_000;

/// Exact number of `f x m` binary matrices with no all-zero row and no all-zero column.
fn cover_ways(f: usize, m: usize) -> BigUint {
    if f == 0 {
        return BigUint::ZERO;
    }
    if m == 1 {
        return BigUint::from(1u8);
    }
    ways_rem(f, m, f)
}

/// Exact number of `f x rem_cols` binary matrices where every column is non-zero
/// (`1..(1 << f)`) and `u` currently-empty rows all become covered by the end.
fn ways_rem(f: usize, rem_cols: usize, u: usize) -> BigUint {
    if rem_cols == 0 {
        return if u == 0 {
            BigUint::from(1u8)
        } else {
            BigUint::ZERO
        };
    }
    let mut pos_sum = BigUint::ZERO;
    let mut neg_sum = BigUint::ZERO;
    let mut binom = 1u64;
    for s in 0..=u {
        if s > 0 {
            binom = binom * ((u - s + 1) as u64) / (s as u64);
        }
        let base = (1u64 << (f - s)) - 1;
        let term = BigUint::from(base).pow(rem_cols as u32) * binom;
        if s & 1 == 0 {
            pos_sum += term;
        } else {
            neg_sum += term;
        }
    }
    pos_sum - neg_sum
}

/// Exact bijective unranking of an `f x m` binary matrix (no empty row, no empty col).
/// Returns `m` column masks in `1..(1 << f)`.
fn unrank_cover_matrix(f: usize, m: usize, mut r: BigUint) -> Vec<u16> {
    if m == 1 {
        debug_assert_eq!(r, BigUint::ZERO);
        return vec![((1u32 << f) - 1) as u16];
    }
    // Precompute `ways_rem(f, rem_cols, u)` for `rem_cols in 0..m` and `u in 0..=f`.
    let mut table = vec![vec![BigUint::ZERO; f + 1]; m];
    for (rem, row) in table.iter_mut().enumerate().take(m) {
        for (u, cell) in row.iter_mut().enumerate().take(f + 1) {
            *cell = ways_rem(f, rem, u);
        }
    }
    let mut cols = Vec::with_capacity(m);
    let mut empty_rows = ((1u32 << f) - 1) as u16;
    let limit = 1u16 << f;
    for j in 0..m {
        let rem = m - 1 - j;
        let mut chosen = 0u16;
        for col in 1..limit {
            let u_next = (empty_rows & !col).count_ones() as usize;
            let w = &table[rem][u_next];
            if &r < w {
                chosen = col;
                empty_rows &= !col;
                break;
            }
            r -= w;
        }
        debug_assert!(chosen != 0, "cover matrix rank out of range");
        cols.push(chosen);
    }
    cols
}

struct CompPattern {
    /// Bitmask of activated twin classes (`0..T`).
    class_mask: u16,
    /// Unblocked extra variables in this component (each gives a factor of 2).
    free_extras: Box<[u32]>,
}

pub(super) struct TwinCutPlan {
    /// Number of twin classes `T <= 14`.
    num_classes: usize,
    /// Number of clauses `m_t` in each twin class `t`.
    class_sizes: Box<[u16]>,
    /// For each class `t` and component `k`: sorted list of original variable IDs
    /// (length `m_t` if class `t` touches component `k`, else empty), aligned across
    /// components in clause order `0..m_t`.
    class_comp_vars: Vec<Vec<Box<[u32]>>>,
    /// Valid independent-set class patterns for each component `0..K`.
    comp_patterns: Vec<Vec<CompPattern>>,
    /// Sorted packed `u64` reachable DP states at each stage `0..=K`.
    states: Vec<Vec<u64>>,
    /// Exact backward DP counts `bwd[k][s_idx]` for stages `0..=K`.
    bwd: Vec<Vec<BigUint>>,
    pub(super) total: BigUint,
}

#[inline]
fn next_state(st: u64, class_mask: u16, num_classes: usize, class_sizes: &[u16]) -> u64 {
    let mut out = st;
    for (t, &sz) in class_sizes.iter().enumerate().take(num_classes) {
        if (class_mask >> t) & 1 != 0 {
            let shift = t * 4;
            let cur = (st >> shift) & 0xf;
            let nxt = if sz == 1 { 1 } else { cur + 1 };
            out = (out & !(0xfu64 << shift)) | (nxt << shift);
        }
    }
    out
}

#[inline]
fn can_still_cover(st: u64, rem_cov: u16, num_classes: usize) -> bool {
    for t in 0..num_classes {
        if ((st >> (t * 4)) & 0xf) == 0 && ((rem_cov >> t) & 1) == 0 {
            return false;
        }
    }
    true
}

impl TwinCutPlan {
    /// Attempt to compile an all-visible CNF with pure-negative binary components
    /// and positive cross-long clauses collapsing to `<= 14` false-twin classes.
    pub(super) fn compile(
        n: usize,
        clauses: &[Vec<CLit>],
        b: &mut Budget,
    ) -> Res<Option<(Self, usize)>> {
        if n <= 16 || clauses.is_empty() {
            return Ok(None);
        }
        let mut bins = Vec::new();
        let mut longs = Vec::new();
        for c in clauses {
            if c.len() == 2 {
                // Require pure-negative binary clauses (`!u | !v`, independent set edges).
                if lit_pos(c[0]) || lit_pos(c[1]) {
                    return Ok(None);
                }
                bins.push((lit_var(c[0]), lit_var(c[1])));
            } else if c.len() >= 3 {
                // Require purely positive cross-clauses.
                if c.iter().any(|&l| !lit_pos(l)) {
                    return Ok(None);
                }
                longs.push(c);
            } else {
                return Ok(None);
            }
        }
        if bins.is_empty() || longs.len() <= 16 || longs.len() > 256 {
            return Ok(None);
        }

        // Build adjacency lists & connected components of binary clauses.
        let mut adj = vec![Vec::<usize>::new(); n];
        for &(u, v) in &bins {
            b.tick(1)?;
            adj[u].push(v);
            adj[v].push(u);
        }
        for list in &mut adj {
            list.sort_unstable();
            list.dedup();
        }
        let mut comp_of = vec![usize::MAX; n];
        let mut comps = Vec::<Vec<usize>>::new();
        let mut q = Vec::new();
        for start in 0..n {
            if comp_of[start] != usize::MAX {
                continue;
            }
            let cid = comps.len();
            comp_of[start] = cid;
            q.clear();
            q.push(start);
            let mut vs = Vec::new();
            let mut head = 0;
            while head < q.len() {
                let u = q[head];
                head += 1;
                vs.push(u);
                for &w in &adj[u] {
                    if comp_of[w] == usize::MAX {
                        comp_of[w] = cid;
                        q.push(w);
                    }
                }
            }
            vs.sort_unstable();
            comps.push(vs);
        }
        let k_comps = comps.len();
        if !(2..=MAX_COMPS).contains(&k_comps) {
            return Ok(None);
        }

        // Verify each long clause has at most 1 variable per binary component, and
        // each variable appears in at most 1 long clause (clean partition of long-vars).
        let mut var_to_long = vec![usize::MAX; n];
        let mut cl_comp_var: Vec<Vec<(usize, usize)>> = Vec::with_capacity(longs.len());
        for (li, &c) in longs.iter().enumerate() {
            let mut pairs = Vec::with_capacity(c.len());
            for &l in c {
                let v = lit_var(l);
                if var_to_long[v] != usize::MAX {
                    return Ok(None);
                }
                var_to_long[v] = li;
                pairs.push((comp_of[v], v));
            }
            pairs.sort_unstable_by_key(|&(cid, _)| cid);
            if pairs.windows(2).any(|w| w[0].0 == w[1].0) {
                return Ok(None);
            }
            cl_comp_var.push(pairs);
        }

        // Group long clauses into exact false-twin classes:
        // Two clauses are false twins iff they touch the same components and their
        // literals in every component have IDENTICAL binary neighbor sets `adj[v]`!
        // (Note: identical `adj[v]` automatically implies they are non-adjacent, since
        // `adj` has no self-loops.)
        let mut sig_map = HashMap::<Vec<(usize, Vec<usize>)>, usize>::new();
        let mut classes = Vec::<Vec<usize>>::new();
        for (li, pairs) in cl_comp_var.iter().enumerate() {
            b.tick(1 + pairs.len() as u64)?;
            let sig: Vec<(usize, Vec<usize>)> = pairs
                .iter()
                .map(|&(cid, v)| (cid, adj[v].clone()))
                .collect();
            if let Some(&tid) = sig_map.get(&sig) {
                classes[tid].push(li);
            } else {
                let tid = classes.len();
                if tid >= MAX_CLASSES {
                    return Ok(None);
                }
                sig_map.insert(sig, tid);
                classes.push(vec![li]);
            }
        }
        let num_classes = classes.len();
        if num_classes == 0 || num_classes > MAX_CLASSES {
            return Ok(None);
        }

        let mut class_of_var = vec![usize::MAX; n];
        let mut class_sizes = Vec::with_capacity(num_classes);
        let mut class_comp_vars = vec![vec![Vec::<u32>::new(); k_comps]; num_classes];
        for (ti, group) in classes.iter().enumerate() {
            class_sizes.push(group.len() as u16);
            for &li in group {
                for &(cid, v) in &cl_comp_var[li] {
                    class_of_var[v] = ti;
                    class_comp_vars[ti][cid].push(v as u32);
                }
            }
        }

        // For each component `k`, enumerate all valid independent sets of present twin
        // classes plus any extra variables (not in any long clause).
        let mut comp_patterns = Vec::with_capacity(k_comps);
        let mut comp_covers = vec![0u16; k_comps];
        for k in 0..k_comps {
            let mut present = Vec::new();
            let mut rep_var = [usize::MAX; MAX_CLASSES];
            for ti in 0..num_classes {
                if !class_comp_vars[ti][k].is_empty() {
                    present.push(ti);
                    rep_var[ti] = class_comp_vars[ti][k][0] as usize;
                }
            }
            let extras: Vec<usize> = comps[k]
                .iter()
                .copied()
                .filter(|&v| var_to_long[v] == usize::MAX)
                .collect();
            // Extra variables must not have edges to each other (otherwise would need sub-enum).
            for &ev in &extras {
                if adj[ev].iter().any(|&nb| var_to_long[nb] == usize::MAX) {
                    return Ok(None);
                }
            }

            let mut cadj = [0u16; MAX_CLASSES];
            for &ti in &present {
                for &nb in &adj[rep_var[ti]] {
                    let tj = class_of_var[nb];
                    if tj != usize::MAX {
                        cadj[ti] |= 1u16 << tj;
                    }
                }
            }

            let mut pats = Vec::new();
            let mut stack = vec![(0usize, 0u16, 0u16)];
            while let Some((idx, cur_mask, forb)) = stack.pop() {
                if idx == present.len() {
                    if pats.len() >= MAX_PATTERNS_PER_COMP {
                        return Ok(None);
                    }
                    let mut free_ex = Vec::new();
                    for &ev in &extras {
                        let blocked = adj[ev].iter().any(|&nb| {
                            let tj = class_of_var[nb];
                            tj != usize::MAX && ((cur_mask >> tj) & 1) != 0
                        });
                        if !blocked {
                            free_ex.push(ev as u32);
                        }
                    }
                    comp_covers[k] |= cur_mask;
                    pats.push(CompPattern {
                        class_mask: cur_mask,
                        free_extras: free_ex.into_boxed_slice(),
                    });
                    continue;
                }
                let ti = present[idx];
                stack.push((idx + 1, cur_mask, forb));
                if (forb >> ti) & 1 == 0 {
                    stack.push((idx + 1, cur_mask | (1u16 << ti), forb | cadj[ti]));
                }
            }
            comp_patterns.push(pats);
        }

        // Suffix coverage masks to prune dead DP states immediately.
        let mut rem_cov = vec![0u16; k_comps + 1];
        for k in (0..k_comps).rev() {
            rem_cov[k] = rem_cov[k + 1] | comp_covers[k];
        }
        let full_cls = ((1u32 << num_classes) - 1) as u16;
        if rem_cov[0] != full_cls {
            return Ok(Some((
                Self {
                    num_classes,
                    class_sizes: class_sizes.into_boxed_slice(),
                    class_comp_vars: Vec::new(),
                    comp_patterns: Vec::new(),
                    states: Vec::new(),
                    bwd: Vec::new(),
                    total: BigUint::ZERO,
                },
                1,
            )));
        }

        // Forward reachability pass over packed `u64` states for stages `0..k_comps`
        // (stage `k_comps` is evaluated on the fly via closed-form `cover_ways`,
        // halving both memory and work).
        let mut states: Vec<Vec<u64>> = Vec::with_capacity(k_comps);
        states.push(vec![0u64]);
        let mut words = 0usize;
        for k in 0..k_comps - 1 {
            let rc = rem_cov[k + 1];
            let mut next_set = HashSet::<u64>::new();
            for &st in &states[k] {
                for pat in &comp_patterns[k] {
                    b.tick(1)?;
                    let nst = next_state(st, pat.class_mask, num_classes, &class_sizes);
                    if can_still_cover(nst, rc, num_classes) {
                        next_set.insert(nst);
                        if next_set.len() > MAX_STATES_PER_STAGE {
                            return Ok(None);
                        }
                    }
                }
            }
            if next_set.is_empty() {
                return Ok(Some((
                    Self {
                        num_classes,
                        class_sizes: class_sizes.into_boxed_slice(),
                        class_comp_vars: Vec::new(),
                        comp_patterns: Vec::new(),
                        states: Vec::new(),
                        bwd: Vec::new(),
                        total: BigUint::ZERO,
                    },
                    1,
                )));
            }
            let mut next_vec: Vec<u64> = next_set.into_iter().collect();
            next_vec.sort_unstable();
            words += next_vec.len();
            if words > b.limits.max_clauses {
                return Ok(None);
            }
            states.push(next_vec);
        }

        // Precompute `cover_ways(f, m_t)` for all `t` and `f in 0..=k_comps`.
        let mut cw_tbl = vec![vec![BigUint::ZERO; k_comps + 1]; num_classes];
        for (t, row) in cw_tbl.iter_mut().enumerate().take(num_classes) {
            for (f, cell) in row.iter_mut().enumerate().take(k_comps + 1).skip(1) {
                *cell = cover_ways(f, class_sizes[t] as usize);
            }
        }

        // Backward DP counts from stage `k_comps - 1` down to `0`.
        let mut bwd: Vec<Vec<BigUint>> = vec![Vec::new(); k_comps];
        {
            let k = k_comps - 1;
            let mut cur = Vec::with_capacity(states[k].len());
            for &st in &states[k] {
                let mut sum = BigUint::ZERO;
                for pat in &comp_patterns[k] {
                    b.tick(1)?;
                    let nst = next_state(st, pat.class_mask, num_classes, &class_sizes);
                    if can_still_cover(nst, 0, num_classes) {
                        let mut prod = BigUint::from(1u8);
                        for (t, row) in cw_tbl.iter().enumerate().take(num_classes) {
                            let f = ((nst >> (t * 4)) & 0xf) as usize;
                            prod *= &row[f];
                        }
                        sum += prod << pat.free_extras.len();
                    }
                }
                words += sum.bits().div_ceil(64) as usize;
                if words > b.limits.max_clauses {
                    return Ok(None);
                }
                cur.push(sum);
            }
            bwd[k] = cur;
        }

        for k in (0..k_comps - 1).rev() {
            let rc = rem_cov[k + 1];
            let next_map: HashMap<u64, usize> = states[k + 1]
                .iter()
                .enumerate()
                .map(|(idx, &s)| (s, idx))
                .collect();
            let mut cur = Vec::with_capacity(states[k].len());
            for &st in &states[k] {
                let mut sum = BigUint::ZERO;
                for pat in &comp_patterns[k] {
                    b.tick(1)?;
                    let nst = next_state(st, pat.class_mask, num_classes, &class_sizes);
                    if can_still_cover(nst, rc, num_classes)
                        && let Some(&nid) = next_map.get(&nst)
                    {
                        sum += &bwd[k + 1][nid] << pat.free_extras.len();
                    }
                }
                words += sum.bits().div_ceil(64) as usize;
                if words > b.limits.max_clauses {
                    return Ok(None);
                }
                cur.push(sum);
            }
            bwd[k] = cur;
        }

        let total = bwd[0][0].clone();
        let boxed_ccv: Vec<Vec<Box<[u32]>>> = class_comp_vars
            .into_iter()
            .map(|row| row.into_iter().map(Vec::into_boxed_slice).collect())
            .collect();
        Ok(Some((
            Self {
                num_classes,
                class_sizes: class_sizes.into_boxed_slice(),
                class_comp_vars: boxed_ccv,
                comp_patterns,
                states,
                bwd,
                total,
            },
            words,
        )))
    }

    pub(super) fn unrank(&self, rank: &BigUint, bits: &mut [bool]) {
        let k_comps = self.comp_patterns.len();
        let mut r = rank.clone();
        let mut cur_st = 0u64;
        let mut chosen_masks = Vec::with_capacity(k_comps);

        // Step 1: Forward unranking of per-component class activation patterns & extra bits.
        for k in 0..k_comps {
            let mut matched = false;
            for pat in &self.comp_patterns[k] {
                let nst = next_state(cur_st, pat.class_mask, self.num_classes, &self.class_sizes);
                let next_cnt = if k + 1 < k_comps {
                    let Ok(nid) = self.states[k + 1].binary_search(&nst) else {
                        continue;
                    };
                    self.bwd[k + 1][nid].clone()
                } else {
                    if !can_still_cover(nst, 0, self.num_classes) {
                        continue;
                    }
                    let mut prod = BigUint::from(1u8);
                    for t in 0..self.num_classes {
                        let f = ((nst >> (t * 4)) & 0xf) as usize;
                        prod *= cover_ways(f, self.class_sizes[t] as usize);
                    }
                    prod
                };
                let ways = &next_cnt << pat.free_extras.len();
                if r < ways {
                    let ex_bits = &r / &next_cnt;
                    r %= &next_cnt;
                    for (bi, &ev) in pat.free_extras.iter().enumerate() {
                        bits[ev as usize] = ex_bits.bit(bi as u64);
                    }
                    chosen_masks.push(pat.class_mask);
                    cur_st = nst;
                    matched = true;
                    break;
                }
                r -= ways;
            }
            debug_assert!(matched, "twin_cut pattern rank out of range");
        }

        // Step 2: Independently unrank each twin class's exact f_t x m_t covering matrix!
        for t in 0..self.num_classes {
            let active_comps: Vec<usize> = (0..k_comps)
                .filter(|&k| ((chosen_masks[k] >> t) & 1) != 0)
                .collect();
            let f = active_comps.len();
            let m = self.class_sizes[t] as usize;
            let radix = cover_ways(f, m);
            let r_t = &r % &radix;
            r /= &radix;
            let cols = unrank_cover_matrix(f, m, r_t);
            for (j, &col_mask) in cols.iter().enumerate() {
                for (row_i, &k) in active_comps.iter().enumerate() {
                    let v = self.class_comp_vars[t][k][j] as usize;
                    bits[v] = ((col_mask >> row_i) & 1) != 0;
                }
            }
        }
    }
}
