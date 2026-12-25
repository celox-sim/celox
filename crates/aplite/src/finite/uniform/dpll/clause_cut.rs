//! Exact Clause-Cut Component OR-Convolution / Antichain DP & Universal Cover solver.
//!
//! When removing `L <= 64` cross-component long clauses splits the remaining
//! clauses into `K >= 2` independent small subcomponents, each subcomponent can
//! be enumerated locally (factoring out one-sided leaf variables whose local
//! occurrences are purely binary in one polarity) and coupled via:
//! - **Universal Cross-Clause Cover Certification (Projected)**: computes the
//!   downward-closed intersection `Cap_{x_i in V_i} Down(A_i(x_i))` per component
//!   and greedily certifies whether all `L` cross-clauses are universally
//!   satisfiable for every valid projected product tuple `V_0 x ... x V_{K-1}`.
//! - **All-visible (Track 1, `L <= 16`)**: exact single-mask OR-convolution DP
//!   over reachable bitmasks in `0..(1 << L)`.
//! - **Projected (Track 3, remaining uncovered `<= 16`)**: exact antichain-of-
//!   maximal-masks DP so each projected tuple is counted strictly once even when
//!   multiple hidden witnesses achieve incomparable subsets of cross-clauses.
//!
//! Supports exact bijective forward unranking via backward DP tables.
use super::preprocess::{CLit, lit_pos, lit_var};
use super::*;

const MAX_CROSS_DP: usize = 16;
const MAX_CROSS_ANY: usize = 64;
const MAX_COMP_VARS: usize = 96;
const MAX_CORE_VARS: usize = 32;
const MAX_PROJ_LEAVES: usize = 12;
const MAX_COMP_SOLS: usize = 65_536;
const MAX_TOTAL_SOLS: usize = 200_000;
const MAX_AC_STATES: usize = 8_192;

enum CutKind {
    /// Projected universal cover: all `L` cross-clauses are certified satisfiable
    /// for EVERY tuple in `V_0 x ... x V_{K-1}`!
    UniversalProduct {
        /// For each component `i`: sorted list of valid projected bit-tuples.
        valid_tuples: Vec<Box<[u32]>>,
    },
    /// All-visible fast path: every state is a single `u16` bitmask.
    AllVisible {
        /// For each component `i`: `(sat_mask, Vec<local_assignment_bits>)`.
        buckets: Vec<Vec<(u16, Box<[u32]>)>>,
        /// Sorted reachable `u16` states at each stage `0..=K`.
        states: Vec<Box<[u16]>>,
        /// Backward exact counts `bwd[i][s_idx]` for stages `0..=K`.
        bwd: Vec<Vec<BigUint>>,
    },
    /// Projected path: every state is a canonical sorted antichain of `u16` masks.
    Projected {
        /// For each component `i`: `(antichain, Vec<proj_tuple_bits>)`.
        buckets: Vec<Vec<(Box<[u16]>, Box<[u32]>)>>,
        /// Sorted reachable antichains at each stage `0..=K`.
        states: Vec<Vec<Box<[u16]>>>,
        /// Backward exact counts `bwd[i][s_idx]` for stages `0..=K`.
        bwd: Vec<Vec<BigUint>>,
    },
}

pub(super) struct ClauseCutPlan {
    /// For each component `i` (in DP order): original component variable IDs
    /// whose bits are packed into each bucket entry (all vars for `AllVisible`,
    /// projected vars for `Projected` / `UniversalProduct`).
    comp_vars: Vec<Box<[u32]>>,
    /// `rem_bits[i]` = bitmask of DP cross-clauses still reachable by components `i..K`.
    rem_bits: Vec<u16>,
    kind: CutKind,
    pub(super) total: BigUint,
}

fn antichain_u64(mut raw: Vec<u64>) -> Vec<u64> {
    raw.sort_unstable();
    raw.dedup();
    raw.sort_unstable_by_key(|&m| (std::cmp::Reverse(m.count_ones()), m));
    let mut out = Vec::with_capacity(raw.len());
    for m in raw {
        if !out.iter().any(|&o| (m & o) == m) {
            out.push(m);
        }
    }
    out.sort_unstable();
    out
}

fn intersect_down_u64(ac1: &[u64], ac2: &[u64]) -> Vec<u64> {
    let mut raw = Vec::with_capacity(ac1.len() * ac2.len());
    for &a in ac1 {
        for &b in ac2 {
            raw.push(a & b);
        }
    }
    antichain_u64(raw)
}

/// Reduce a raw list of `u16` masks to a canonical sorted maximal antichain
/// projected onto `keep`, discarding masks that fail `dying`.
fn simplify_antichain(raw: &[u16], dying: u16, keep: u16) -> Option<Box<[u16]>> {
    let mut filt = Vec::with_capacity(raw.len());
    for &m in raw {
        if (m & dying) == dying {
            let proj = m & keep;
            if proj == keep {
                return Some(Box::new([keep]));
            }
            filt.push(proj);
        }
    }
    if filt.is_empty() {
        return None;
    }
    filt.sort_unstable();
    filt.dedup();
    filt.sort_unstable_by_key(|&m| (std::cmp::Reverse(m.count_ones()), m));
    let mut out = Vec::with_capacity(filt.len());
    for m in filt {
        if !out.iter().any(|&o| (m & o) == m) {
            out.push(m);
        }
    }
    out.sort_unstable();
    Some(out.into_boxed_slice())
}

fn combine_antichain(st: &[u16], ac: &[u16], dying: u16, keep: u16) -> Option<Box<[u16]>> {
    let mut raw = Vec::with_capacity(st.len() * ac.len());
    for &m1 in st {
        for &m2 in ac {
            let comb = m1 | m2;
            if (comb & dying) == dying {
                let proj = comb & keep;
                if proj == keep {
                    return Some(Box::new([keep]));
                }
                raw.push(proj);
            }
        }
    }
    if raw.is_empty() {
        return None;
    }
    raw.sort_unstable();
    raw.dedup();
    raw.sort_unstable_by_key(|&m| (std::cmp::Reverse(m.count_ones()), m));
    let mut out = Vec::with_capacity(raw.len());
    for m in raw {
        if !out.iter().any(|&o| (m & o) == m) {
            out.push(m);
        }
    }
    out.sort_unstable();
    Some(out.into_boxed_slice())
}

/// Enumerate all valid assignments of a small core component (`k <= 32`) using
/// binary unit propagation and internal long-clause checking.
struct LocalComp<'a> {
    k: usize,
    imp: Vec<[Vec<(u8, bool)>; 2]>,
    intern_longs: Vec<(u32, u32)>,
    lmask: Vec<[u64; 2]>,
    vals: Vec<i8>,
    b: &'a mut Budget,
    sol_cap: usize,
    sol_count: usize,
}

impl LocalComp<'_> {
    fn dfs(
        &mut self,
        mut pos: usize,
        cur_assign: u32,
        cur_mask: u64,
        out: &mut Vec<(u32, u64)>,
    ) -> Res<bool> {
        while pos < self.k && self.vals[pos] != 0 {
            pos += 1;
        }
        if pos == self.k {
            for &(vm, nm) in &self.intern_longs {
                if (cur_assign & vm) == nm {
                    return Ok(true);
                }
            }
            self.sol_count += 1;
            if self.sol_count > self.sol_cap {
                return Ok(false);
            }
            out.push((cur_assign, cur_mask));
            return Ok(true);
        }

        let mut trail = Vec::<usize>::new();
        let mut queue = Vec::<(usize, bool)>::new();
        for sign in [false, true] {
            self.b.tick(1)?;
            trail.clear();
            queue.clear();
            queue.push((pos, sign));
            let mut ok = true;
            let mut na = cur_assign;
            let mut nm = cur_mask;
            while let Some((u, s)) = queue.pop() {
                let want = if s { 1i8 } else { -1i8 };
                if self.vals[u] != 0 {
                    if self.vals[u] != want {
                        ok = false;
                        break;
                    }
                    continue;
                }
                self.vals[u] = want;
                trail.push(u);
                if s {
                    na |= 1u32 << u;
                }
                nm |= self.lmask[u][usize::from(s)];
                for &(w, ws) in &self.imp[u][usize::from(s)] {
                    let wi = w as usize;
                    let w_want = if ws { 1i8 } else { -1i8 };
                    if self.vals[wi] == 0 {
                        queue.push((wi, ws));
                    } else if self.vals[wi] != w_want {
                        ok = false;
                        break;
                    }
                }
                if !ok {
                    break;
                }
            }
            if ok && !self.dfs(pos + 1, na, nm, out)? {
                for &u in &trail {
                    self.vals[u] = 0;
                }
                return Ok(false);
            }
            for &u in &trail {
                self.vals[u] = 0;
            }
        }
        Ok(true)
    }
}

/// Information for a one-sided leaf variable `v` in a projected component:
/// `v` appears inside the component ONLY in binary clauses with polarity `!active_sign`
/// connecting strictly to core variables (`core_req_mask`, `core_req_vals`), and in
/// cross-clauses with mask `cross_on[active_sign]` / `cross_on[!active_sign]`.
struct LeafVar {
    /// Sign `s` that is constrained by binary clauses inside the component
    /// (the opposite sign `!s` is ALWAYS allowed by all internal binary clauses!).
    active_sign: bool,
    /// Core bitmask of variables constrained when `v == active_sign`.
    req_mask: u32,
    /// Required values on `req_mask` for `v == active_sign` to be legal.
    req_vals: u32,
    /// Cross-clause mask satisfied when `v == false` (0) or `v == true` (1).
    cross_mask: [u64; 2],
    /// Index in `comp_proj_vars` if projected, or `u8::MAX` if hidden.
    proj_bit: u8,
}

impl ClauseCutPlan {
    fn unsat_plan() -> Self {
        Self {
            comp_vars: Vec::new(),
            rem_bits: Vec::new(),
            kind: CutKind::UniversalProduct {
                valid_tuples: Vec::new(),
            },
            total: BigUint::ZERO,
        }
    }

    pub(super) fn compile(
        n: usize,
        is_projected: &[bool],
        clauses: &[Vec<CLit>],
        b: &mut Budget,
    ) -> Res<Option<(Self, usize)>> {
        if n <= 12 || clauses.is_empty() {
            return Ok(None);
        }
        let mut bins = Vec::new();
        let mut longs = Vec::new();
        for c in clauses {
            if c.len() == 2 {
                bins.push((c[0], c[1]));
            } else if c.len() >= 3 {
                longs.push(c);
            } else {
                return Ok(None);
            }
        }
        if bins.is_empty() || longs.is_empty() {
            return Ok(None);
        }

        // Union-find over binary clauses.
        let mut parent: Vec<usize> = (0..n).collect();
        fn find(p: &mut [usize], mut x: usize) -> usize {
            while p[x] != x {
                let q = p[x];
                p[x] = p[q];
                x = q;
            }
            x
        }
        for &(a, d) in &bins {
            let ra = find(&mut parent, lit_var(a));
            let rd = find(&mut parent, lit_var(d));
            if ra != rd {
                parent[rd] = ra;
            }
        }
        let mut root_to_comp = vec![usize::MAX; n];
        let mut comps = Vec::<Vec<usize>>::new();
        let mut var_comp = vec![0usize; n];
        for (v, slot) in var_comp.iter_mut().enumerate().take(n) {
            let r = find(&mut parent, v);
            let cid = if root_to_comp[r] == usize::MAX {
                let id = comps.len();
                root_to_comp[r] = id;
                comps.push(Vec::new());
                id
            } else {
                root_to_comp[r]
            };
            *slot = cid;
            comps[cid].push(v);
        }
        if comps.len() < 2 {
            return Ok(None);
        }
        let all_proj = is_projected.iter().all(|&p| p);
        let max_v = if all_proj {
            MAX_CORE_VARS
        } else {
            MAX_COMP_VARS
        };
        if comps.iter().any(|c| c.len() > max_v) {
            return Ok(None);
        }

        let k_comps = comps.len();
        let mut intern_longs: Vec<Vec<&Vec<CLit>>> = vec![Vec::new(); k_comps];
        let mut cross_longs: Vec<&Vec<CLit>> = Vec::new();
        for &c in &longs {
            let first = var_comp[lit_var(c[0])];
            if c.iter().all(|&l| var_comp[lit_var(l)] == first) {
                intern_longs[first].push(c);
            } else {
                cross_longs.push(c);
            }
        }
        let l_cross = cross_longs.len();
        if l_cross == 0 || (all_proj && l_cross > MAX_CROSS_DP) || l_cross > MAX_CROSS_ANY {
            return Ok(None);
        }

        let mut bin_by_comp: Vec<Vec<(CLit, CLit)>> = vec![Vec::new(); k_comps];
        for &(a, d) in &bins {
            bin_by_comp[var_comp[lit_var(a)]].push((a, d));
        }

        // Cross-clause satisfaction masks per original variable.
        let mut var_cross = vec![[0u64; 2]; n];
        for (li, &c) in cross_longs.iter().enumerate() {
            let bit = 1u64 << li;
            for &l in c {
                var_cross[lit_var(l)][usize::from(lit_pos(l))] |= bit;
            }
        }

        if all_proj {
            return Self::compile_all_visible(
                n,
                &comps,
                &bin_by_comp,
                &intern_longs,
                &var_cross,
                l_cross,
                b,
            );
        }

        // Projected path (supports one-sided leaf factoring + universal cover certification + antichain DP).
        Self::compile_projected(
            n,
            is_projected,
            &comps,
            &bin_by_comp,
            &intern_longs,
            &var_cross,
            l_cross,
            b,
        )
    }

    fn compile_all_visible(
        n: usize,
        comps: &[Vec<usize>],
        bin_by_comp: &[Vec<(CLit, CLit)>],
        intern_longs: &[Vec<&Vec<CLit>>],
        var_cross: &[[u64; 2]],
        l_cross: usize,
        b: &mut Budget,
    ) -> Res<Option<(Self, usize)>> {
        let k_comps = comps.len();
        let mut var_local = vec![0usize; n];
        for c in comps {
            for (li, &v) in c.iter().enumerate() {
                var_local[v] = li;
            }
        }

        let mut total_sols = 0usize;
        let mut raw_comp_data = Vec::with_capacity(k_comps);
        let mut covers = vec![0u16; k_comps];
        for ci in 0..k_comps {
            let cv = &comps[ci];
            let k = cv.len();
            let mut imp = vec![[Vec::new(), Vec::new()]; k];
            for &(a, d) in &bin_by_comp[ci] {
                let ua = var_local[lit_var(a)];
                let sa = lit_pos(a);
                let ub = var_local[lit_var(d)];
                let sb = lit_pos(d);
                imp[ua][usize::from(!sa)].push((ub as u8, sb));
                imp[ub][usize::from(!sb)].push((ua as u8, sa));
            }
            let mut local_intern = Vec::with_capacity(intern_longs[ci].len());
            for &c in &intern_longs[ci] {
                let mut vm = 0u32;
                let mut nm = 0u32;
                for &l in c {
                    let bit = 1u32 << var_local[lit_var(l)];
                    vm |= bit;
                    if !lit_pos(l) {
                        nm |= bit;
                    }
                }
                local_intern.push((vm, nm));
            }
            let lmask: Vec<[u64; 2]> = cv.iter().map(|&v| var_cross[v]).collect();
            let mut sols = Vec::new();
            let cap = MAX_COMP_SOLS.min(MAX_TOTAL_SOLS.saturating_sub(total_sols));
            let mut lc = LocalComp {
                k,
                imp,
                intern_longs: local_intern,
                lmask,
                vals: vec![0; k],
                b,
                sol_cap: cap,
                sol_count: 0,
            };
            if !lc.dfs(0, 0, 0, &mut sols)? {
                return Ok(None);
            }
            if sols.is_empty() {
                return Ok(Some((Self::unsat_plan(), 1)));
            }
            total_sols += sols.len();
            let mut cov = 0u16;
            for &(_, m) in &sols {
                cov |= m as u16;
            }
            covers[ci] = cov;
            raw_comp_data.push(sols);
        }

        // Greedy min-clause-frontier component order.
        let mut order = Vec::with_capacity(k_comps);
        let mut placed = vec![false; k_comps];
        let mut started = 0u16;
        for _ in 0..k_comps {
            let mut best = None;
            for ci in 0..k_comps {
                if placed[ci] {
                    continue;
                }
                let st = started | covers[ci];
                let mut rem_cov = 0u16;
                for cj in 0..k_comps {
                    if !placed[cj] && cj != ci {
                        rem_cov |= covers[cj];
                    }
                }
                let frontier = (st & rem_cov).count_ones();
                let key = (
                    frontier,
                    covers[ci].count_ones(),
                    raw_comp_data[ci].len(),
                    ci,
                );
                if best.is_none_or(|(bk, _)| key < bk) {
                    best = Some((key, ci));
                }
            }
            let ci = best.unwrap().1;
            placed[ci] = true;
            started |= covers[ci];
            order.push(ci);
        }

        let mut rem_bits = vec![0u16; k_comps + 1];
        for i in (0..k_comps).rev() {
            rem_bits[i] = rem_bits[i + 1] | covers[order[i]];
        }
        let full = if l_cross == 16 {
            u16::MAX
        } else {
            ((1u32 << l_cross) - 1) as u16
        };
        if rem_bits[0] != full {
            return Ok(Some((Self::unsat_plan(), 1)));
        }

        let mut comp_vars = Vec::with_capacity(k_comps);
        let mut buckets = Vec::with_capacity(k_comps);
        let mut words = 0usize;
        for &ci in &order {
            comp_vars.push(
                comps[ci]
                    .iter()
                    .map(|&v| v as u32)
                    .collect::<Vec<_>>()
                    .into_boxed_slice(),
            );
            let mut by_m = HashMap::<u16, Vec<u32>>::new();
            for &(assign, m) in &raw_comp_data[ci] {
                by_m.entry(m as u16).or_default().push(assign);
            }
            let mut list: Vec<(u16, Box<[u32]>)> = by_m
                .into_iter()
                .map(|(m, v)| {
                    words += v.len().div_ceil(2) + 1;
                    (m, v.into_boxed_slice())
                })
                .collect();
            list.sort_unstable_by_key(|&(m, _)| m);
            buckets.push(list);
        }

        let num_masks = 1usize << l_cross;
        let mut seen = vec![false; num_masks];
        let mut states: Vec<Box<[u16]>> = Vec::with_capacity(k_comps + 1);
        states.push(Box::new([0u16]));
        for i in 0..k_comps {
            let dying = rem_bits[i] & !rem_bits[i + 1];
            let keep = rem_bits[i + 1];
            let mut next = Vec::new();
            for &m in &states[i] {
                for &(hm, _) in &buckets[i] {
                    b.tick(1)?;
                    let comb = m | hm;
                    if (comb & dying) == dying {
                        let nm = comb & keep;
                        if !seen[nm as usize] {
                            seen[nm as usize] = true;
                            next.push(nm);
                        }
                    }
                }
            }
            for &nm in &next {
                seen[nm as usize] = false;
            }
            if next.is_empty() {
                return Ok(Some((Self::unsat_plan(), 1)));
            }
            next.sort_unstable();
            words += next.len().div_ceil(4);
            states.push(next.into_boxed_slice());
        }

        let mut bwd: Vec<Vec<BigUint>> = vec![Vec::new(); k_comps + 1];
        bwd[k_comps] = vec![BigUint::from(1u8)];
        let mut next_id = vec![u32::MAX; num_masks];
        for i in (0..k_comps).rev() {
            let dying = rem_bits[i] & !rem_bits[i + 1];
            let keep = rem_bits[i + 1];
            for (idx, &nm) in states[i + 1].iter().enumerate() {
                next_id[nm as usize] = idx as u32;
            }
            let mut cur = Vec::with_capacity(states[i].len());
            for &m in &states[i] {
                let mut sum = BigUint::ZERO;
                for &(hm, ref sols) in &buckets[i] {
                    b.tick(1)?;
                    let comb = m | hm;
                    if (comb & dying) == dying {
                        let nid = next_id[(comb & keep) as usize];
                        if nid != u32::MAX {
                            sum += &bwd[i + 1][nid as usize] * sols.len();
                        }
                    }
                }
                words += sum.bits().div_ceil(64) as usize;
                if words > b.limits.max_clauses {
                    return Ok(None);
                }
                cur.push(sum);
            }
            for &nm in &states[i + 1] {
                next_id[nm as usize] = u32::MAX;
            }
            bwd[i] = cur;
        }
        let total = bwd[0][0].clone();
        Ok(Some((
            Self {
                comp_vars,
                rem_bits,
                kind: CutKind::AllVisible {
                    buckets,
                    states,
                    bwd,
                },
                total,
            },
            words,
        )))
    }

    #[allow(clippy::too_many_arguments)]
    fn compile_projected(
        n: usize,
        is_projected: &[bool],
        comps: &[Vec<usize>],
        bin_by_comp: &[Vec<(CLit, CLit)>],
        intern_longs: &[Vec<&Vec<CLit>>],
        var_cross: &[[u64; 2]],
        l_cross: usize,
        b: &mut Budget,
    ) -> Res<Option<(Self, usize)>> {
        let k_comps = comps.len();
        let full64 = if l_cross == 64 {
            u64::MAX
        } else {
            (1u64 << l_cross) - 1
        };

        // Per-component projected map: `proj_orig[ci]`, `per_comp_ac[ci]: Vec<(u32, Vec<u64>)>`
        // mapping each valid projected tuple `pt` to its maximal `u64` antichain of cross-masks.
        let mut proj_orig: Vec<Vec<u32>> = Vec::with_capacity(k_comps);
        let mut per_comp_ac: Vec<Vec<(u32, Vec<u64>)>> = Vec::with_capacity(k_comps);
        let mut total_sols = 0usize;

        for ci in 0..k_comps {
            let cv = &comps[ci];
            let p_orig: Vec<u32> = cv
                .iter()
                .copied()
                .filter(|&v| is_projected[v])
                .map(|v| v as u32)
                .collect();
            if p_orig.len() > 32 {
                return Ok(None);
            }
            let mut p_idx = HashMap::with_capacity(p_orig.len());
            for (pi, &v) in p_orig.iter().enumerate() {
                p_idx.insert(v as usize, pi as u8);
            }

            // Identify one-sided leaf variables inside `cv` when `cv.len() > MAX_CORE_VARS`
            // (or whenever it speeds up enumeration cleanly!).
            let mut in_intern = HashSet::new();
            for &c in &intern_longs[ci] {
                for &l in c {
                    in_intern.insert(lit_var(l));
                }
            }
            let mut bin_pol = HashMap::<usize, u8>::with_capacity(cv.len());
            let mut bin_nbs = HashMap::<usize, Vec<(usize, bool, bool)>>::with_capacity(cv.len());
            for &(a, d) in &bin_by_comp[ci] {
                let (va, sa) = (lit_var(a), lit_pos(a));
                let (vd, sd) = (lit_var(d), lit_pos(d));
                *bin_pol.entry(va).or_default() |= if sa { 2 } else { 1 };
                *bin_pol.entry(vd).or_default() |= if sd { 2 } else { 1 };
                bin_nbs.entry(va).or_default().push((vd, sa, sd));
                bin_nbs.entry(vd).or_default().push((va, sd, sa));
            }

            // Greedily collect an independent set of one-sided binary-only leaf vars
            // (never touching internal longs, single local polarity, no leaf-leaf edges),
            // ordered by ascending binary degree so true low-degree leaves are preferred
            // over high-degree hubs.
            let mut is_leaf = HashSet::<usize>::new();
            if cv.len() > 24 {
                let mut leaf_cands: Vec<(usize, usize)> = cv
                    .iter()
                    .copied()
                    .filter(|v| {
                        !in_intern.contains(v) && matches!(bin_pol.get(v).copied(), Some(1 | 2))
                    })
                    .map(|v| (bin_nbs.get(&v).map_or(0, Vec::len), v))
                    .collect();
                leaf_cands.sort_unstable();
                for (_, v) in leaf_cands {
                    let nbs = bin_nbs.get(&v).map_or(&[][..], Vec::as_slice);
                    if nbs.iter().any(|&(w, _, _)| is_leaf.contains(&w)) {
                        continue;
                    }
                    is_leaf.insert(v);
                }
            }

            let core: Vec<usize> = cv
                .iter()
                .copied()
                .filter(|v| !is_leaf.contains(v))
                .collect();
            if core.len() > MAX_CORE_VARS {
                return Ok(None);
            }
            let mut core_local = vec![usize::MAX; n];
            for (li, &v) in core.iter().enumerate() {
                core_local[v] = li;
            }

            // Build `LeafVar` descriptors.
            let mut hid_leaves = Vec::<LeafVar>::new();
            let mut proj_leaves = Vec::<LeafVar>::new();
            for &v in cv {
                if !is_leaf.contains(&v) {
                    continue;
                }
                let pol = bin_pol[&v];
                // If `pol == 1` (`-v | w`), `v == true` forces `w`, while `v == false` is always free.
                // If `pol == 2` (`+v | w`), `v == false` forces `w`, while `v == true` is always free.
                let active_sign = pol == 1;
                let mut req_mask = 0u32;
                let mut req_vals = 0u32;
                let mut impossible_active = false;
                for &(w, _sv, sw) in bin_nbs.get(&v).map_or(&[][..], Vec::as_slice) {
                    let bit = 1u32 << core_local[w];
                    if req_mask & bit != 0 {
                        let prev = (req_vals & bit) != 0;
                        if prev != sw {
                            impossible_active = true;
                        }
                    } else {
                        req_mask |= bit;
                        if sw {
                            req_vals |= bit;
                        }
                    }
                }
                let lv = LeafVar {
                    active_sign,
                    req_mask: if impossible_active { 0 } else { req_mask },
                    req_vals: if impossible_active { 1 } else { req_vals },
                    cross_mask: var_cross[v],
                    proj_bit: p_idx.get(&v).copied().unwrap_or(u8::MAX),
                };
                if lv.proj_bit == u8::MAX {
                    hid_leaves.push(lv);
                } else {
                    proj_leaves.push(lv);
                }
            }
            if proj_leaves.len() > MAX_PROJ_LEAVES {
                return Ok(None);
            }

            // Build core `LocalComp` (strictly over `core` variables).
            let k = core.len();
            let mut imp = vec![[Vec::new(), Vec::new()]; k];
            for &(a, d) in &bin_by_comp[ci] {
                let (va, vd) = (lit_var(a), lit_var(d));
                if core_local[va] != usize::MAX && core_local[vd] != usize::MAX {
                    let (ua, sa) = (core_local[va], lit_pos(a));
                    let (ub, sd) = (core_local[vd], lit_pos(d));
                    imp[ua][usize::from(!sa)].push((ub as u8, sd));
                    imp[ub][usize::from(!sd)].push((ua as u8, sa));
                }
            }
            let mut local_intern = Vec::with_capacity(intern_longs[ci].len());
            for &c in &intern_longs[ci] {
                let mut vm = 0u32;
                let mut nm = 0u32;
                for &l in c {
                    let bit = 1u32 << core_local[lit_var(l)];
                    vm |= bit;
                    if !lit_pos(l) {
                        nm |= bit;
                    }
                }
                local_intern.push((vm, nm));
            }
            let lmask: Vec<[u64; 2]> = core.iter().map(|&v| var_cross[v]).collect();
            let core_proj_bits: Vec<(usize, u8)> = core
                .iter()
                .enumerate()
                .filter_map(|(li, &v)| p_idx.get(&v).map(|&pb| (li, pb)))
                .collect();

            let mut sols = Vec::new();
            let cap = MAX_COMP_SOLS.min(MAX_TOTAL_SOLS.saturating_sub(total_sols));
            let mut lc = LocalComp {
                k,
                imp,
                intern_longs: local_intern,
                lmask,
                vals: vec![0; k],
                b,
                sol_cap: cap,
                sol_count: 0,
            };
            if !lc.dfs(0, 0, 0, &mut sols)? {
                return Ok(None);
            }
            if sols.is_empty() {
                return Ok(Some((Self::unsat_plan(), 1)));
            }
            total_sols += sols.len();

            // Expand core solutions with leaf variables to build `by_p: pt -> Vec<u64>`.
            let mut by_p = HashMap::<u32, Vec<u64>>::new();
            let mut free_p_idx = Vec::with_capacity(proj_leaves.len());
            for &(assign, base_cm) in &sols {
                b.tick(1 + hid_leaves.len() as u64)?;
                let mut core_pt = 0u32;
                for &(li, pb) in &core_proj_bits {
                    if (assign >> li) & 1 != 0 {
                        core_pt |= 1u32 << pb;
                    }
                }
                // Hidden leaf variables: each can take `!active_sign` ALWAYS, and `active_sign`
                // iff `(assign & req_mask) == req_vals`! Since hidden leaf vars are independent,
                // if both signs are allowed and only ONE sign appears in cross-clauses, take the
                // maximizing one; if both signs appear in different cross-clauses, fall back cleanly!
                let mut hid_cm = base_cm;
                for lv in &hid_leaves {
                    let can_act = (assign & lv.req_mask) == lv.req_vals;
                    let m_free = lv.cross_mask[usize::from(!lv.active_sign)];
                    let m_act = lv.cross_mask[usize::from(lv.active_sign)];
                    if !can_act {
                        hid_cm |= m_free;
                    } else if m_free == 0 || (m_free & m_act) == m_free {
                        hid_cm |= m_act;
                    } else if m_act == 0 || (m_act & m_free) == m_act {
                        hid_cm |= m_free;
                    } else {
                        // Incomparable cross masks on both polarities of a hidden leaf var:
                        // rare, bail cleanly to CDCL.
                        return Ok(None);
                    }
                }
                // Projected leaf variables: enumerate valid combinations!
                free_p_idx.clear();
                let mut fixed_pt = core_pt;
                let mut fixed_cm = hid_cm;
                for (i, lv) in proj_leaves.iter().enumerate() {
                    let can_act = (assign & lv.req_mask) == lv.req_vals;
                    if can_act {
                        free_p_idx.push(i);
                    } else {
                        let s = !lv.active_sign;
                        if s {
                            fixed_pt |= 1u32 << lv.proj_bit;
                        }
                        fixed_cm |= lv.cross_mask[usize::from(s)];
                    }
                }
                let n_free = free_p_idx.len();
                for sub in 0..(1usize << n_free) {
                    let mut pt = fixed_pt;
                    let mut cm = fixed_cm;
                    for (j, &li) in free_p_idx.iter().enumerate() {
                        let lv = &proj_leaves[li];
                        let s = (sub >> j) & 1 != 0;
                        if s {
                            pt |= 1u32 << lv.proj_bit;
                        }
                        cm |= lv.cross_mask[usize::from(s)];
                    }
                    by_p.entry(pt).or_default().push(cm);
                }
            }

            let mut ac_list: Vec<(u32, Vec<u64>)> = by_p
                .into_iter()
                .map(|(pt, ms)| (pt, antichain_u64(ms)))
                .collect();
            ac_list.sort_unstable_by_key(|&(pt, _)| pt);
            proj_orig.push(p_orig);
            per_comp_ac.push(ac_list);
        }

        // Universal Cross-Clause Cover Certification:
        // Compute `common[ci] = Cap_{pt in V_ci} Down(A_ci(pt))` for every component `ci`.
        let mut common: Vec<Vec<u64>> = Vec::with_capacity(k_comps);
        for ac_list in &per_comp_ac {
            let mut cur = ac_list[0].1.clone();
            for (_, ac) in &ac_list[1..] {
                b.tick(1 + (cur.len() * ac.len()) as u64)?;
                cur = intersect_down_u64(&cur, ac);
                if cur.len() > 256 {
                    cur.truncate(256);
                }
            }
            common.push(cur);
        }

        // Greedily pick `chosen_cov[ci] in common[ci]` to cover as many cross-clauses as possible.
        let mut uncovered = full64;
        let mut chosen_cov = vec![0u64; k_comps];
        let mut used_comp = vec![false; k_comps];
        for _ in 0..k_comps {
            if uncovered == 0 {
                break;
            }
            let mut best = None;
            for ci in 0..k_comps {
                if used_comp[ci] {
                    continue;
                }
                for &m in &common[ci] {
                    let g = (m & uncovered).count_ones();
                    if g > 0 && best.is_none_or(|(bg, _, _)| g > bg) {
                        best = Some((g, ci, m));
                    }
                }
            }
            let Some((_, ci, m)) = best else {
                break;
            };
            used_comp[ci] = true;
            chosen_cov[ci] = m & uncovered;
            uncovered &= !m;
        }

        // Case 1: ALL `L` cross-clauses are certified universally satisfiable!
        if uncovered == 0 {
            let mut total = BigUint::from(1u8);
            let mut comp_vars = Vec::with_capacity(k_comps);
            let mut valid_tuples = Vec::with_capacity(k_comps);
            let mut words = 0usize;
            for ci in 0..k_comps {
                let pts: Vec<u32> = per_comp_ac[ci].iter().map(|&(pt, _)| pt).collect();
                total *= pts.len();
                words += pts.len().div_ceil(2) + proj_orig[ci].len().div_ceil(2) + 1;
                comp_vars.push(proj_orig[ci].clone().into_boxed_slice());
                valid_tuples.push(pts.into_boxed_slice());
            }
            return Ok(Some((
                Self {
                    comp_vars,
                    rem_bits: Vec::new(),
                    kind: CutKind::UniversalProduct { valid_tuples },
                    total,
                },
                words,
            )));
        }

        // Case 2: Exact Antichain DP over all cross-clauses that are NOT unconditionally
        // satisfied in every witness of every tuple of some single component.
        // Note: partial witness choices from `chosen_cov` CANNOT be forced when `uncovered != 0`,
        // because a different witness of component `ci` might be needed for `uncovered` clauses
        // when another component satisfies `chosen_cov[ci]`.
        let mut always_cov = 0u64;
        for ac_list in &per_comp_ac {
            let mut comp_always = full64;
            for (_, ac64) in ac_list {
                for &m in ac64 {
                    comp_always &= m;
                }
            }
            always_cov |= comp_always;
        }
        let active_cross = full64 & !always_cov;
        let rem_l = active_cross.count_ones() as usize;
        if rem_l > MAX_CROSS_DP {
            return Ok(None);
        }
        // Map surviving active cross-clause bit positions to `0..rem_l`.
        let mut bit_pos = Vec::with_capacity(rem_l);
        let mut u_rem = active_cross;
        while u_rem != 0 {
            let bit = u_rem.trailing_zeros() as usize;
            u_rem &= u_rem - 1;
            bit_pos.push(bit);
        }
        let proj_mask = |m: u64| -> u16 {
            let mut out = 0u16;
            for (i, &bp) in bit_pos.iter().enumerate() {
                if (m >> bp) & 1 != 0 {
                    out |= 1u16 << i;
                }
            }
            out
        };
        let full16 = if rem_l == 16 {
            u16::MAX
        } else {
            ((1u32 << rem_l) - 1) as u16
        };

        let mut covers16 = vec![0u16; k_comps];
        let mut raw_buckets: Vec<Vec<(Box<[u16]>, Box<[u32]>)>> = Vec::with_capacity(k_comps);
        let mut words = 0usize;
        for ci in 0..k_comps {
            let mut by_ac = HashMap::<Box<[u16]>, Vec<u32>>::new();
            let mut cov = 0u16;
            for &(pt, ref ac64) in &per_comp_ac[ci] {
                let projected_ms: Vec<u16> = ac64.iter().copied().map(proj_mask).collect();
                let ac16 = simplify_antichain(&projected_ms, 0, full16).unwrap();
                for &m in &ac16 {
                    cov |= m;
                }
                by_ac.entry(ac16).or_default().push(pt);
            }
            covers16[ci] = cov;
            let mut list: Vec<(Box<[u16]>, Box<[u32]>)> = by_ac
                .into_iter()
                .map(|(ac, mut pts)| {
                    pts.sort_unstable();
                    words += ac.len().div_ceil(4) + pts.len().div_ceil(2) + 1;
                    (ac, pts.into_boxed_slice())
                })
                .collect();
            list.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            raw_buckets.push(list);
        }

        // Greedy min-clause-frontier component order.
        let mut order = Vec::with_capacity(k_comps);
        let mut placed = vec![false; k_comps];
        let mut started = 0u16;
        for _ in 0..k_comps {
            let mut best = None;
            for ci in 0..k_comps {
                if placed[ci] {
                    continue;
                }
                let st = started | covers16[ci];
                let mut rc = 0u16;
                for cj in 0..k_comps {
                    if !placed[cj] && cj != ci {
                        rc |= covers16[cj];
                    }
                }
                let frontier = (st & rc).count_ones();
                let key = (
                    frontier,
                    covers16[ci].count_ones(),
                    raw_buckets[ci].len(),
                    ci,
                );
                if best.is_none_or(|(bk, _)| key < bk) {
                    best = Some((key, ci));
                }
            }
            let ci = best.unwrap().1;
            placed[ci] = true;
            started |= covers16[ci];
            order.push(ci);
        }

        let mut rem_bits = vec![0u16; k_comps + 1];
        for i in (0..k_comps).rev() {
            rem_bits[i] = rem_bits[i + 1] | covers16[order[i]];
        }
        if rem_bits[0] != full16 {
            return Ok(Some((Self::unsat_plan(), 1)));
        }

        let comp_vars: Vec<Box<[u32]>> = order
            .iter()
            .map(|&ci| proj_orig[ci].clone().into_boxed_slice())
            .collect();
        let buckets: Vec<Vec<(Box<[u16]>, Box<[u32]>)>> =
            order.iter().map(|&ci| raw_buckets[ci].clone()).collect();

        let mut states: Vec<Vec<Box<[u16]>>> = Vec::with_capacity(k_comps + 1);
        states.push(vec![Box::new([0u16])]);
        for i in 0..k_comps {
            let dying = rem_bits[i] & !rem_bits[i + 1];
            let keep = rem_bits[i + 1];
            let mut next_set = HashSet::<Box<[u16]>>::new();
            for st in &states[i] {
                for (ac, _) in &buckets[i] {
                    b.tick(1 + (st.len() * ac.len()) as u64)?;
                    if let Some(nac) = combine_antichain(st, ac, dying, keep) {
                        next_set.insert(nac);
                        if next_set.len() > MAX_AC_STATES {
                            return Ok(None);
                        }
                    }
                }
            }
            if next_set.is_empty() {
                return Ok(Some((Self::unsat_plan(), 1)));
            }
            let mut next: Vec<Box<[u16]>> = next_set.into_iter().collect();
            next.sort_unstable();
            words += next.iter().map(|s| s.len().div_ceil(4) + 1).sum::<usize>();
            if words > b.limits.max_clauses {
                return Ok(None);
            }
            states.push(next);
        }

        let mut bwd: Vec<Vec<BigUint>> = vec![Vec::new(); k_comps + 1];
        bwd[k_comps] = vec![BigUint::from(1u8)];
        for i in (0..k_comps).rev() {
            let dying = rem_bits[i] & !rem_bits[i + 1];
            let keep = rem_bits[i + 1];
            let mut cur = Vec::with_capacity(states[i].len());
            for st in &states[i] {
                let mut sum = BigUint::ZERO;
                for (ac, pts) in &buckets[i] {
                    b.tick(1 + (st.len() * ac.len()) as u64)?;
                    if let Some(nac) = combine_antichain(st, ac, dying, keep)
                        && let Ok(nid) = states[i + 1].binary_search(&nac)
                    {
                        sum += &bwd[i + 1][nid] * pts.len();
                    }
                }
                words += sum.bits().div_ceil(64) as usize;
                if words > b.limits.max_clauses {
                    return Ok(None);
                }
                cur.push(sum);
            }
            bwd[i] = cur;
        }
        let total = bwd[0][0].clone();
        Ok(Some((
            Self {
                comp_vars,
                rem_bits,
                kind: CutKind::Projected {
                    buckets,
                    states,
                    bwd,
                },
                total,
            },
            words,
        )))
    }

    pub(super) fn unrank(&self, rank: &BigUint, bits: &mut [bool]) {
        let k_comps = self.comp_vars.len();
        let mut r = rank.clone();
        match &self.kind {
            CutKind::UniversalProduct { valid_tuples } => {
                for i in 0..k_comps {
                    let pts = &valid_tuples[i];
                    let radix = pts.len();
                    let idx = usize::try_from(&r % radix).expect("universal tuple idx");
                    r /= radix;
                    let pt = pts[idx];
                    for (bit, &v) in self.comp_vars[i].iter().enumerate() {
                        bits[v as usize] = (pt >> bit) & 1 != 0;
                    }
                }
            }
            CutKind::AllVisible {
                buckets,
                states,
                bwd,
            } => {
                let mut cur_m = 0u16;
                for i in 0..k_comps {
                    let dying = self.rem_bits[i] & !self.rem_bits[i + 1];
                    let keep = self.rem_bits[i + 1];
                    let mut matched = false;
                    for &(hm, ref sols) in &buckets[i] {
                        let comb = cur_m | hm;
                        if (comb & dying) != dying {
                            continue;
                        }
                        let nm = comb & keep;
                        let Ok(nid) = states[i + 1].binary_search(&nm) else {
                            continue;
                        };
                        let next_cnt = &bwd[i + 1][nid];
                        let ways = next_cnt * sols.len();
                        if r < ways {
                            let idx = usize::try_from(&r / next_cnt).expect("bucket index");
                            r %= next_cnt;
                            let assign = sols[idx];
                            for (bit, &v) in self.comp_vars[i].iter().enumerate() {
                                bits[v as usize] = (assign >> bit) & 1 != 0;
                            }
                            cur_m = nm;
                            matched = true;
                            break;
                        }
                        r -= ways;
                    }
                    debug_assert!(matched, "clause_cut all-visible rank out of range");
                }
            }
            CutKind::Projected {
                buckets,
                states,
                bwd,
            } => {
                let mut cur_s = 0usize;
                for i in 0..k_comps {
                    let dying = self.rem_bits[i] & !self.rem_bits[i + 1];
                    let keep = self.rem_bits[i + 1];
                    let st = &states[i][cur_s];
                    let mut matched = false;
                    for (ac, pts) in &buckets[i] {
                        let Some(nac) = combine_antichain(st, ac, dying, keep) else {
                            continue;
                        };
                        let Ok(nid) = states[i + 1].binary_search(&nac) else {
                            continue;
                        };
                        let next_cnt = &bwd[i + 1][nid];
                        let ways = next_cnt * pts.len();
                        if r < ways {
                            let idx = usize::try_from(&r / next_cnt).expect("bucket index");
                            r %= next_cnt;
                            let pt = pts[idx];
                            for (bit, &v) in self.comp_vars[i].iter().enumerate() {
                                bits[v as usize] = (pt >> bit) & 1 != 0;
                            }
                            cur_s = nid;
                            matched = true;
                            break;
                        }
                        r -= ways;
                    }
                    debug_assert!(matched, "clause_cut projected rank out of range");
                }
            }
        }
    }
}
