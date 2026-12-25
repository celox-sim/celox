//! Fast `u128`-bitset exact model counter & Decision-DNNF compiler for high-treewidth
//! small CNFs (`n <= 127`, `m <= 512`).
//!
//! Uses inline `[u64; 8]` active-clause bitsets for O(touched) incremental unit
//! propagation, zero-allocation `u128` component decomposition, dynamic pure-hidden
//! literal elimination, binary-weighted DLCS branching, 64-bit word truth-table
//! leaves (`<= 10` vars), witness-cached hidden-component SAT checking, and exact
//! `u128` count caching with bounded top-level DAG recording + exact path recomputation
//! for fast bijective unranking.
use super::preprocess::{CLit, lit_pos, lit_var};
use super::*;

const MAX_VARS: usize = 127;
const MAX_CLAUSES: usize = 512;
const WORDS: usize = MAX_CLAUSES / 64;
const MAX_RECORDED_NODES: usize = 24_576;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ClMask([u64; WORDS]);

impl ClMask {
    const ZERO: Self = Self([0; WORDS]);

    #[inline]
    fn is_empty(&self, w: usize) -> bool {
        let mut acc = 0u64;
        for &word in self.0.iter().take(w) {
            acc |= word;
        }
        acc == 0
    }

    #[inline]
    fn set(&mut self, ci: usize) {
        self.0[ci >> 6] |= 1u64 << (ci & 63);
    }

    #[inline]
    fn clear(&mut self, ci: usize) {
        self.0[ci >> 6] &= !(1u64 << (ci & 63));
    }

    #[inline]
    fn and_count(&self, other: &Self, w: usize) -> u32 {
        let mut s = 0u32;
        for i in 0..w {
            s += (self.0[i] & other.0[i]).count_ones();
        }
        s
    }

    #[inline]
    fn and_mask(&self, other: &Self, w: usize) -> Self {
        let mut out = Self::ZERO;
        for i in 0..w {
            out.0[i] = self.0[i] & other.0[i];
        }
        out
    }

    #[inline]
    fn intersects(&self, other: &Self, w: usize) -> bool {
        let mut acc = 0u64;
        for i in 0..w {
            acc |= self.0[i] & other.0[i];
        }
        acc != 0
    }

    #[inline]
    fn or_assign(&mut self, other: &Self, w: usize) {
        for i in 0..w {
            self.0[i] |= other.0[i];
        }
    }

    #[inline]
    fn and_not_assign(&mut self, other: &Self, w: usize) {
        for i in 0..w {
            self.0[i] &= !other.0[i];
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct CacheKey {
    vars: u128,
    clauses: ClMask,
}

enum SNodeKind {
    Zero,
    One,
    Words {
        vars: Box<[u8]>,
        allowed: Box<[u64]>,
    },
    Recompute {
        vars: u128,
        clauses: ClMask,
    },
    Assign {
        forced_mask: u128,
        forced_true: u128,
        free_mask: u128,
        child: u32,
    },
    Choice {
        var: u8,
        low: u32,
        high: u32,
    },
    Product(Box<[u32]>),
}

struct SNode {
    count: u128,
    kind: SNodeKind,
}

#[derive(Clone)]
struct SmallFormula {
    w: usize,
    proj_mask: u128,
    all_proj: bool,
    c_pos: Vec<u128>,
    c_neg: Vec<u128>,
    c_vars: Vec<u128>,
    var_pos_cl: Vec<ClMask>,
    var_neg_cl: Vec<ClMask>,
    td_score: Vec<u32>,
    td_mode: u8,
    words_cap: usize,
}

impl SmallFormula {
    fn new(
        n: usize,
        is_projected: &[bool],
        clauses: &[Vec<CLit>],
        td_dist: Option<&[u32]>,
        td_mode: u8,
        words_cap: usize,
    ) -> Self {
        let m = clauses.len();
        let w = m.div_ceil(64).max(1);
        let mut proj_mask = 0u128;
        for (i, &p) in is_projected.iter().enumerate() {
            if p {
                proj_mask |= 1u128 << i;
            }
        }
        let all_proj = proj_mask == (1u128 << n) - 1;
        let mut c_pos = vec![0u128; m];
        let mut c_neg = vec![0u128; m];
        let mut c_vars = vec![0u128; m];
        let mut var_pos_cl = vec![ClMask::ZERO; n];
        let mut var_neg_cl = vec![ClMask::ZERO; n];
        for (ci, c) in clauses.iter().enumerate() {
            let mut p = 0u128;
            let mut ng = 0u128;
            for &l in c {
                let v = lit_var(l);
                let bit = 1u128 << v;
                if lit_pos(l) {
                    p |= bit;
                    var_pos_cl[v].set(ci);
                } else {
                    ng |= bit;
                    var_neg_cl[v].set(ci);
                }
            }
            c_pos[ci] = p;
            c_neg[ci] = ng;
            c_vars[ci] = p | ng;
        }
        let td_score = if let Some(dist) = td_dist {
            let max_d = dist.iter().copied().max().unwrap_or(0);
            dist.iter().map(|&d| max_d - d + 1).collect()
        } else {
            vec![1u32; n]
        };
        Self {
            w,
            proj_mask,
            all_proj,
            c_pos,
            c_neg,
            c_vars,
            var_pos_cl,
            var_neg_cl,
            td_score,
            td_mode,
            words_cap,
        }
    }

    /// Compute exact bitset of currently-binary clauses in `(vmask, cmask)`.
    fn compute_bin_mask(&self, vmask: u128, cmask: ClMask) -> ClMask {
        let mut bm = ClMask::ZERO;
        for (wi, &word) in cmask.0.iter().enumerate().take(self.w) {
            let mut bits = word;
            while bits != 0 {
                let tz = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let ci = (wi << 6) | tz;
                if (self.c_vars[ci] & vmask).count_ones() == 2 {
                    bm.set(ci);
                }
            }
        }
        bm
    }

    /// Incremental `u128` unit propagation starting from `init_var = init_val`.
    /// Also maintains `bin_mask` (currently-binary clauses) in O(touched).
    /// Returns `Ok(None)` on conflict, or `Ok(Some((assigned, truth, rem_cl, rem_bin)))`.
    #[inline]
    fn propagate_branch(
        &self,
        vmask: u128,
        mut cmask: ClMask,
        mut bin_mask: ClMask,
        init_var: usize,
        init_val: bool,
        b: Option<&mut Budget>,
    ) -> Res<Option<(u128, u128, ClMask, ClMask)>> {
        let w = self.w;
        let bit0 = 1u128 << init_var;
        let mut assigned = bit0;
        let mut truth = if init_val { bit0 } else { 0 };
        let mut queue = bit0;
        let mut touched = 0u64;

        while queue != 0 {
            let u = queue.trailing_zeros() as usize;
            let ubit = 1u128 << u;
            queue ^= ubit;
            let val = (truth & ubit) != 0;
            let (sat_cl, opp_cl) = if val {
                (&self.var_pos_cl[u], &self.var_neg_cl[u])
            } else {
                (&self.var_neg_cl[u], &self.var_pos_cl[u])
            };
            cmask.and_not_assign(sat_cl, w);
            bin_mask.and_not_assign(sat_cl, w);
            for wi in 0..w {
                let mut hit = cmask.0[wi] & opp_cl.0[wi];
                while hit != 0 {
                    let tz = hit.trailing_zeros() as usize;
                    hit &= hit - 1;
                    let ci = (wi << 6) | tz;
                    touched += 1;
                    if ((self.c_pos[ci] & truth) | (self.c_neg[ci] & (assigned & !truth))) != 0 {
                        cmask.clear(ci);
                        bin_mask.clear(ci);
                        continue;
                    }
                    let rem = self.c_vars[ci] & vmask & !assigned;
                    if rem == 0 {
                        if let Some(budget) = b {
                            budget.tick(1 + touched)?;
                        }
                        return Ok(None);
                    }
                    if (rem & (rem - 1)) == 0 {
                        assigned |= rem;
                        if (self.c_pos[ci] & rem) != 0 {
                            truth |= rem;
                        }
                        queue |= rem;
                        cmask.clear(ci);
                        bin_mask.clear(ci);
                    } else if rem.count_ones() == 2 {
                        bin_mask.set(ci);
                    }
                }
            }
        }
        if let Some(budget) = b {
            budget.tick(1 + (w as u64) + touched)?;
        }
        Ok(Some((assigned, truth, cmask, bin_mask)))
    }

    /// Eliminate pure hidden literals (up to 3 rounds) without altering projected model count.
    #[inline]
    fn strip_pure_hidden(
        &self,
        mut rem_v: u128,
        mut cmask: ClMask,
        mut bin_mask: ClMask,
    ) -> (u128, ClMask, ClMask) {
        if self.all_proj {
            return (rem_v, cmask, bin_mask);
        }
        let w = self.w;
        for _ in 0..3 {
            let mut hid = rem_v & !self.proj_mask;
            let mut dropped = false;
            while hid != 0 {
                let h = hid.trailing_zeros() as usize;
                let hbit = 1u128 << h;
                hid ^= hbit;
                let hp = cmask.intersects(&self.var_pos_cl[h], w);
                let hn = cmask.intersects(&self.var_neg_cl[h], w);
                if hp && !hn {
                    cmask.and_not_assign(&self.var_pos_cl[h], w);
                    bin_mask.and_not_assign(&self.var_pos_cl[h], w);
                    rem_v ^= hbit;
                    dropped = true;
                } else if hn && !hp {
                    cmask.and_not_assign(&self.var_neg_cl[h], w);
                    bin_mask.and_not_assign(&self.var_neg_cl[h], w);
                    rem_v ^= hbit;
                    dropped = true;
                } else if !hp && !hn {
                    rem_v ^= hbit;
                }
            }
            if !dropped {
                break;
            }
        }
        (rem_v, cmask, bin_mask)
    }

    /// Split `(rem_v, cmask)` into connected components using stack-only `u128` merging.
    /// Returns `(free_proj_mask, components)` where each component is `(comp_vars, comp_clauses)`.
    fn split_components(&self, rem_v: u128, cmask: ClMask) -> (u128, Vec<(u128, ClMask)>) {
        let w = self.w;
        let mut comp_v = [0u128; 128];
        let mut comp_c = [ClMask::ZERO; 128];
        let mut num_c = 0usize;
        let mut active_vars = 0u128;

        for (wi, &word) in cmask.0.iter().enumerate().take(w) {
            let mut bits = word;
            while bits != 0 {
                let tz = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let ci = (wi << 6) | tz;
                let mut mv = self.c_vars[ci] & rem_v;
                if mv == 0 {
                    continue;
                }
                active_vars |= mv;
                let mut mc = ClMask::ZERO;
                mc.set(ci);
                let mut write = 0usize;
                for i in 0..num_c {
                    if (comp_v[i] & mv) != 0 {
                        mv |= comp_v[i];
                        mc.or_assign(&comp_c[i], w);
                    } else {
                        comp_v[write] = comp_v[i];
                        comp_c[write] = comp_c[i];
                        write += 1;
                    }
                }
                comp_v[write] = mv;
                comp_c[write] = mc;
                num_c = write + 1;
            }
        }

        let free_proj = (rem_v & self.proj_mask) & !active_vars;
        let mut out = Vec::with_capacity(num_c);
        for i in 0..num_c {
            out.push((comp_v[i], comp_c[i]));
        }
        // Solve hidden-only and smallest components first (fail-fast on UNSAT!).
        out.sort_unstable_by_key(|&(cv, _)| ((cv & self.proj_mask) != 0, cv.count_ones()));
        (free_proj, out)
    }

    /// Evaluate exact projected truth table for a component with `<= 10` active variables.
    fn eval_words(
        &self,
        vmask: u128,
        cmask: ClMask,
        b: Option<&mut Budget>,
    ) -> Res<(Vec<u8>, Vec<u64>, u32)> {
        let total_n = vmask.count_ones() as usize;
        debug_assert!(total_n <= 10);
        let mut ordered = Vec::with_capacity(total_n);
        let mut pm = vmask & self.proj_mask;
        while pm != 0 {
            let v = pm.trailing_zeros() as u8;
            pm &= pm - 1;
            ordered.push(v);
        }
        let d = ordered.len();
        let mut hm = vmask & !self.proj_mask;
        while hm != 0 {
            let v = hm.trailing_zeros() as u8;
            hm &= hm - 1;
            ordered.push(v);
        }
        let mut pos_of = [u8::MAX; MAX_VARS];
        for (i, &v) in ordered.iter().enumerate() {
            pos_of[v as usize] = i as u8;
        }
        let blocks = 1usize << total_n.saturating_sub(6);
        let proj_blocks = 1usize << d.saturating_sub(6);
        let mut allowed = vec![u64::MAX; blocks];
        const TRUTH: [u64; 6] = [
            0xaaaa_aaaa_aaaa_aaaa,
            0xcccc_cccc_cccc_cccc,
            0xf0f0_f0f0_f0f0_f0f0,
            0xff00_ff00_ff00_ff00,
            0xffff_0000_ffff_0000,
            0xffff_ffff_0000_0000,
        ];
        let mut ticks = (blocks + total_n) as u64;
        for (wi, &word) in cmask.0.iter().enumerate().take(self.w) {
            let mut bits = word;
            while bits != 0 {
                let tz = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let ci = (wi << 6) | tz;
                let mut low = 0u64;
                let mut fixed = 0usize;
                let mut free = blocks - 1;
                let mut rem = self.c_vars[ci] & vmask;
                let cp = self.c_pos[ci];
                while rem != 0 {
                    let v = rem.trailing_zeros() as usize;
                    let vbit = 1u128 << v;
                    rem ^= vbit;
                    let pos = pos_of[v] as usize;
                    let is_pos = (cp & vbit) != 0;
                    if pos < 6 {
                        low |= if is_pos { TRUTH[pos] } else { !TRUTH[pos] };
                    } else {
                        let high = 1usize << (pos - 6);
                        free &= !high;
                        if !is_pos {
                            fixed |= high;
                        }
                    }
                }
                ticks += 1 + (1u64 << free.count_ones());
                let mut subset = free;
                loop {
                    allowed[fixed | subset] &= low;
                    if subset == 0 {
                        break;
                    }
                    subset = (subset - 1) & free;
                }
            }
        }
        if let Some(budget) = b {
            budget.tick(ticks)?;
        }
        if total_n < 6 {
            allowed[0] &= (1u64 << (1usize << total_n)) - 1;
        }
        let mut proj = vec![0u64; proj_blocks];
        let hidden = total_n - d;
        if hidden == 0 {
            proj.copy_from_slice(&allowed);
        } else if d >= 6 {
            for s in 0..(1usize << hidden) {
                for bi in 0..proj_blocks {
                    proj[bi] |= allowed[s * proj_blocks + bi];
                }
            }
        } else {
            let mut word = 0u64;
            for &aw in &allowed {
                word |= aw;
            }
            for bit in (d..total_n.min(6)).rev() {
                word |= word >> (1usize << bit);
            }
            proj[0] = word & ((1u64 << (1usize << d)) - 1);
        }
        let count = proj.iter().map(|w| w.count_ones()).sum::<u32>();
        ordered.truncate(d);
        Ok((ordered, proj, count))
    }

    /// Choose best projected branching variable via O(|P| * w) popcnt binary-weighted DLCS
    /// with optional tree-decomposition separator guidance (`td_mode`).
    fn choose_var(
        &self,
        vmask: u128,
        cmask: ClMask,
        bin_mask: ClMask,
        b: Option<&mut Budget>,
    ) -> Res<usize> {
        let w = self.w;
        let mut best_v = 0usize;
        let mut best_key = (0u64, 0u32);
        let mut cand = vmask & self.proj_mask;
        // td_mode == 3: restrict to binary-clause variables when any exist!
        if self.td_mode == 3 && !bin_mask.is_empty(w) {
            let mut bvars = 0u128;
            for wi in 0..w {
                let mut bits = bin_mask.0[wi];
                while bits != 0 {
                    let tz = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    bvars |= self.c_vars[(wi << 6) | tz];
                }
            }
            let bc = cand & bvars;
            if bc != 0 {
                cand = bc;
            }
        }
        let mut nv_p = 0u64;
        while cand != 0 {
            let v = cand.trailing_zeros() as usize;
            cand &= cand - 1;
            nv_p += 1;
            let p_all = cmask.and_count(&self.var_pos_cl[v], w);
            let n_all = cmask.and_count(&self.var_neg_cl[v], w);
            let p_bin = bin_mask.and_count(&self.var_pos_cl[v], w);
            let n_bin = bin_mask.and_count(&self.var_neg_cl[v], w);
            let ps = p_all + p_bin * 7;
            let ns = n_all + n_bin * 7;
            let dlcs = (ps as u64 + 1) * (ns as u64 + 1);
            let key = match self.td_mode {
                // 0: pure binary-weighted DLCS
                0 | 3 => (dlcs, ps + ns),
                // 1: strict TD separator-first (SharpSAT-TD for low/medium TW!)
                1 => (self.td_score[v] as u64, dlcs.min(u32::MAX as u64) as u32),
                // 2: hybrid TD * DLCS (SharpSAT-TD additive/multiplicative blend)
                2 => (dlcs * (self.td_score[v] as u64 + 2), ps + ns),
                // 4: strong TD + bin_mask bonus (td_score^2 * (1 + bin) + dlcs)
                _ => ((self.td_score[v] as u64) * 64 + dlcs, ps + ns),
            };
            if key > best_key || best_key == (0, 0) {
                best_key = key;
                best_v = v;
            }
        }
        if let Some(budget) = b {
            budget.tick(1 + nv_p * 2)?;
        }
        Ok(best_v)
    }

    /// Fast `u128` recursive DPLL satisfiability check for a purely hidden component
    /// (with cached witness check for instant O(m) SAT verification!).
    fn check_hidden_sat(
        &self,
        vmask: u128,
        cmask: ClMask,
        witness: &mut Option<u128>,
        b: Option<&mut Budget>,
    ) -> Res<bool> {
        if cmask.is_empty(self.w) {
            return Ok(true);
        }
        if let Some(wbits) = *witness {
            let mut ok = true;
            for (wi, &word) in cmask.0.iter().enumerate().take(self.w) {
                let mut bits = word;
                while bits != 0 {
                    let tz = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    let ci = (wi << 6) | tz;
                    let p = self.c_pos[ci] & vmask;
                    let ng = self.c_neg[ci] & vmask;
                    if (p & wbits) == 0 && (ng & !wbits) == 0 {
                        ok = false;
                        break;
                    }
                }
                if !ok {
                    break;
                }
            }
            if ok {
                return Ok(true);
            }
        }
        let mut b_opt = b;
        let mut model = 0u128;
        let sat = self.sat_dfs(vmask, cmask, 0, &mut model, &mut b_opt)?;
        if sat {
            *witness = Some(model);
        }
        Ok(sat)
    }

    fn sat_dfs(
        &self,
        vmask: u128,
        cmask: ClMask,
        cur_truth: u128,
        model_out: &mut u128,
        b: &mut Option<&mut Budget>,
    ) -> Res<bool> {
        if cmask.is_empty(self.w) {
            *model_out = cur_truth;
            return Ok(true);
        }
        // Pick first literal of shortest active clause (MOMS).
        let mut best_v = usize::MAX;
        let mut best_sz = u32::MAX;
        let mut best_pol = true;
        for (wi, &word) in cmask.0.iter().enumerate().take(self.w) {
            let mut bits = word;
            while bits != 0 {
                let tz = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let ci = (wi << 6) | tz;
                let rem = self.c_vars[ci] & vmask;
                let sz = rem.count_ones();
                if sz == 0 {
                    return Ok(false);
                }
                if sz < best_sz {
                    best_sz = sz;
                    let v = rem.trailing_zeros() as usize;
                    best_v = v;
                    best_pol = (self.c_pos[ci] & (1u128 << v)) != 0;
                    if sz <= 2 {
                        break;
                    }
                }
            }
            if best_sz <= 2 {
                break;
            }
        }
        for val in [best_pol, !best_pol] {
            let Some((asgn, tr, nc, _)) =
                self.propagate_branch(vmask, cmask, ClMask::ZERO, best_v, val, b.as_deref_mut())?
            else {
                continue;
            };
            if self.sat_dfs(vmask & !asgn, nc, cur_truth | tr, model_out, b)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

struct Engine<'a> {
    f: &'a SmallFormula,
    b: Option<&'a mut Budget>,
    nodes: Vec<SNode>,
    node_cache: HashMap<CacheKey, (u32, u32)>,
    count_cache: HashMap<CacheKey, (u128, u32)>,
    cache_cap: usize,
    hidden_witness: Option<u128>,
    record_nodes: bool,
}

impl<'a> Engine<'a> {
    fn new(f: &'a SmallFormula, b: Option<&'a mut Budget>, record_nodes: bool) -> Self {
        let cache_cap = b.as_ref().map_or(200_000, |bd| {
            (bd.limits.max_clauses / 2).clamp(150_000, 450_000)
        });
        let mut nodes = Vec::with_capacity(if record_nodes { 1024 } else { 2 });
        nodes.push(SNode {
            count: 0,
            kind: SNodeKind::Zero,
        });
        nodes.push(SNode {
            count: 1,
            kind: SNodeKind::One,
        });
        Self {
            f,
            b,
            nodes,
            node_cache: HashMap::new(),
            count_cache: HashMap::new(),
            cache_cap,
            hidden_witness: None,
            record_nodes,
        }
    }

    fn evict_counts(&mut self) {
        self.count_cache.retain(|_, (_, hits)| *hits > 0);
        if self.count_cache.len() * 3 > self.cache_cap * 2 {
            self.count_cache.retain(|_, (_, hits)| {
                *hits >>= 1;
                *hits > 0
            });
        }
        if self.count_cache.len() * 4 > self.cache_cap * 3 {
            self.count_cache.clear();
        }
    }

    fn put_count(&mut self, key: CacheKey, cnt: u128) {
        if self.count_cache.len() >= self.cache_cap {
            self.evict_counts();
        }
        self.count_cache.insert(key, (cnt, 0));
    }

    /// Pure count-only `u128` recursive search (zero `SNode` allocations).
    fn count_rec(&mut self, vmask: u128, cmask: ClMask, bin_mask: ClMask) -> Res<u128> {
        if cmask.is_empty(self.f.w) {
            return Ok(1u128 << (vmask & self.f.proj_mask).count_ones());
        }
        if (vmask & self.f.proj_mask) == 0 {
            let sat = self.f.check_hidden_sat(
                vmask,
                cmask,
                &mut self.hidden_witness,
                self.b.as_deref_mut(),
            )?;
            return Ok(u128::from(sat));
        }
        let key = CacheKey {
            vars: vmask,
            clauses: cmask,
        };
        if let Some((nid, hits)) = self.node_cache.get_mut(&key) {
            *hits = hits.saturating_add(1);
            return Ok(self.nodes[*nid as usize].count);
        }
        if let Some((cnt, hits)) = self.count_cache.get_mut(&key) {
            *hits = hits.saturating_add(1);
            return Ok(*cnt);
        }
        if let Some(ref mut b) = self.b {
            b.tick(1)?;
        }
        let nv = vmask.count_ones() as usize;
        if nv <= self.f.words_cap {
            let (_, _, cnt) = self.f.eval_words(vmask, cmask, self.b.as_deref_mut())?;
            let c = cnt as u128;
            self.put_count(key, c);
            return Ok(c);
        }

        let bv = self
            .f
            .choose_var(vmask, cmask, bin_mask, self.b.as_deref_mut())?;
        let mut total = 0u128;
        let w = self.f.w;
        for val in [false, true] {
            let prop_res =
                self.f
                    .propagate_branch(vmask, cmask, bin_mask, bv, val, self.b.as_deref_mut())?;
            let Some((asgn, _tr, nc, nb)) = prop_res else {
                continue;
            };
            let (rem_v, nc, nb) = self.f.strip_pure_hidden(vmask & !asgn, nc, nb);
            if nc.is_empty(w) {
                total += 1u128 << (rem_v & self.f.proj_mask).count_ones();
                continue;
            }
            let (free_p, comps) = self.f.split_components(rem_v, nc);
            let mut prod = 1u128;
            for (cv, cc) in comps {
                let c = self.count_rec(cv, cc, cc.and_mask(&nb, w))?;
                if c == 0 {
                    prod = 0;
                    break;
                }
                prod *= c;
            }
            if prod != 0 {
                total += prod << free_p.count_ones();
            }
        }
        self.put_count(key, total);
        Ok(total)
    }

    /// Top-level DAG-recording search: builds explicit `SNode`s up to `MAX_RECORDED_NODES`,
    /// then collapses deeper subproblems into compact `Recompute` leaves!
    fn compile_rec(&mut self, vmask: u128, cmask: ClMask, bin_mask: ClMask) -> Res<u32> {
        let w = self.f.w;
        if cmask.is_empty(w) {
            let free = vmask & self.f.proj_mask;
            if free == 0 {
                return Ok(1);
            }
            let id = self.nodes.len() as u32;
            self.nodes.push(SNode {
                count: 1u128 << free.count_ones(),
                kind: SNodeKind::Assign {
                    forced_mask: 0,
                    forced_true: 0,
                    free_mask: free,
                    child: 1,
                },
            });
            return Ok(id);
        }
        if (vmask & self.f.proj_mask) == 0 {
            let sat = self.f.check_hidden_sat(
                vmask,
                cmask,
                &mut self.hidden_witness,
                self.b.as_deref_mut(),
            )?;
            return Ok(u32::from(sat));
        }
        let key = CacheKey {
            vars: vmask,
            clauses: cmask,
        };
        if let Some((nid, hits)) = self.node_cache.get_mut(&key) {
            *hits = hits.saturating_add(1);
            return Ok(*nid);
        }
        if let Some(ref mut b) = self.b {
            b.tick(1)?;
        }
        let nv = vmask.count_ones() as usize;
        if nv <= self.f.words_cap {
            let (vars, allowed, cnt) = self.f.eval_words(vmask, cmask, self.b.as_deref_mut())?;
            let id = if cnt == 0 {
                0
            } else if vars.len() <= 8 {
                let nid = self.nodes.len() as u32;
                self.nodes.push(SNode {
                    count: cnt as u128,
                    kind: SNodeKind::Words {
                        vars: vars.into_boxed_slice(),
                        allowed: allowed.into_boxed_slice(),
                    },
                });
                nid
            } else {
                let nid = self.nodes.len() as u32;
                self.nodes.push(SNode {
                    count: cnt as u128,
                    kind: SNodeKind::Recompute {
                        vars: vmask,
                        clauses: cmask,
                    },
                });
                nid
            };
            self.node_cache.insert(key, (id, 0));
            return Ok(id);
        }

        // Once the top-level DAG reaches `MAX_RECORDED_NODES`, collapse subtrees into
        // compact `Recompute` leaves (counted by zero-allocation `count_rec`!).
        if !self.record_nodes || self.nodes.len() >= MAX_RECORDED_NODES {
            let cnt = self.count_rec(vmask, cmask, bin_mask)?;
            let id = if cnt == 0 {
                0
            } else {
                let nid = self.nodes.len() as u32;
                self.nodes.push(SNode {
                    count: cnt,
                    kind: SNodeKind::Recompute {
                        vars: vmask,
                        clauses: cmask,
                    },
                });
                nid
            };
            return Ok(id);
        }

        let bv = self
            .f
            .choose_var(vmask, cmask, bin_mask, self.b.as_deref_mut())?;
        let mut branch_ids = [0u32; 2];
        for (bi, val) in [false, true].into_iter().enumerate() {
            let Some((asgn, tr, nc, nb)) =
                self.f
                    .propagate_branch(vmask, cmask, bin_mask, bv, val, self.b.as_deref_mut())?
            else {
                branch_ids[bi] = 0;
                continue;
            };
            let forced_p = (asgn ^ (1u128 << bv)) & self.f.proj_mask;
            let forced_t = tr & forced_p;
            let (rem_v, nc, nb) = self.f.strip_pure_hidden(vmask & !asgn, nc, nb);
            if nc.is_empty(w) {
                let free_p = rem_v & self.f.proj_mask;
                if forced_p == 0 && free_p == 0 {
                    branch_ids[bi] = 1;
                } else {
                    let nid = self.nodes.len() as u32;
                    self.nodes.push(SNode {
                        count: 1u128 << free_p.count_ones(),
                        kind: SNodeKind::Assign {
                            forced_mask: forced_p,
                            forced_true: forced_t,
                            free_mask: free_p,
                            child: 1,
                        },
                    });
                    branch_ids[bi] = nid;
                }
                continue;
            }
            let (free_p, comps) = self.f.split_components(rem_v, nc);
            let mut ch = Vec::with_capacity(comps.len());
            let mut prod = 1u128;
            for (cv, cc) in comps {
                let cid = self.compile_rec(cv, cc, cc.and_mask(&nb, w))?;
                let cnt = self.nodes[cid as usize].count;
                if cnt == 0 {
                    prod = 0;
                    break;
                }
                prod *= cnt;
                if cid != 1 {
                    ch.push(cid);
                }
            }
            if prod == 0 {
                branch_ids[bi] = 0;
                continue;
            }
            let inner = if ch.is_empty() {
                1
            } else if ch.len() == 1 {
                ch[0]
            } else {
                let nid = self.nodes.len() as u32;
                self.nodes.push(SNode {
                    count: prod,
                    kind: SNodeKind::Product(ch.into_boxed_slice()),
                });
                nid
            };
            branch_ids[bi] = if forced_p == 0 && free_p == 0 {
                inner
            } else {
                let nid = self.nodes.len() as u32;
                self.nodes.push(SNode {
                    count: prod << free_p.count_ones(),
                    kind: SNodeKind::Assign {
                        forced_mask: forced_p,
                        forced_true: forced_t,
                        free_mask: free_p,
                        child: inner,
                    },
                });
                nid
            };
        }

        let (low, high) = (branch_ids[0], branch_ids[1]);
        let id = if low == 0 && high == 0 {
            0
        } else if low == 0 {
            let nid = self.nodes.len() as u32;
            self.nodes.push(SNode {
                count: self.nodes[high as usize].count,
                kind: SNodeKind::Assign {
                    forced_mask: 1u128 << bv,
                    forced_true: 1u128 << bv,
                    free_mask: 0,
                    child: high,
                },
            });
            nid
        } else if high == 0 {
            let nid = self.nodes.len() as u32;
            self.nodes.push(SNode {
                count: self.nodes[low as usize].count,
                kind: SNodeKind::Assign {
                    forced_mask: 1u128 << bv,
                    forced_true: 0,
                    free_mask: 0,
                    child: low,
                },
            });
            nid
        } else {
            let nid = self.nodes.len() as u32;
            let count = self.nodes[low as usize].count + self.nodes[high as usize].count;
            self.nodes.push(SNode {
                count,
                kind: SNodeKind::Choice {
                    var: bv as u8,
                    low,
                    high,
                },
            });
            nid
        };
        if self.node_cache.len() < self.cache_cap {
            self.node_cache.insert(key, (id, 0));
        }
        Ok(id)
    }

    /// Deterministic single-path unranking for a `Recompute` leaf (shares `count_cache`).
    fn unrank_recompute(
        &mut self,
        vmask: u128,
        cmask: ClMask,
        bin_mask: ClMask,
        mut rank: u128,
        bits: &mut [bool],
    ) {
        let w = self.f.w;
        if cmask.is_empty(w) {
            let mut free = vmask & self.f.proj_mask;
            while free != 0 {
                let v = free.trailing_zeros() as usize;
                free &= free - 1;
                bits[v] = (rank & 1) != 0;
                rank >>= 1;
            }
            return;
        }
        if (vmask & self.f.proj_mask) == 0 {
            return;
        }
        if vmask.count_ones() as usize <= self.f.words_cap {
            let (vars, allowed, _) = self.f.eval_words(vmask, cmask, None).unwrap();
            let mut idx = rank as u32;
            for (block, &mask_w) in allowed.iter().enumerate() {
                let ones = mask_w.count_ones();
                if idx >= ones {
                    idx -= ones;
                    continue;
                }
                let mut row = mask_w;
                for _ in 0..idx {
                    row &= row - 1;
                }
                let assignment = (block << 6) | row.trailing_zeros() as usize;
                for (i, &v) in vars.iter().enumerate() {
                    bits[v as usize] = (assignment >> i) & 1 != 0;
                }
                return;
            }
            unreachable!("small_cnf word rank out of range");
        }
        let bv = self.f.choose_var(vmask, cmask, bin_mask, None).unwrap();
        // Evaluate low branch (`bv = false`).
        let low_res = self
            .f
            .propagate_branch(vmask, cmask, bin_mask, bv, false, None)
            .unwrap();
        let low_cnt = if let Some((asgn, tr, nc, nb)) = low_res {
            let (rem_v, nc, nb) = self.f.strip_pure_hidden(vmask & !asgn, nc, nb);
            if nc.is_empty(w) {
                let free_p = rem_v & self.f.proj_mask;
                let cnt = 1u128 << free_p.count_ones();
                if rank < cnt {
                    bits[bv] = false;
                    let mut fm = (asgn ^ (1u128 << bv)) & self.f.proj_mask;
                    while fm != 0 {
                        let v = fm.trailing_zeros() as usize;
                        let vb = 1u128 << v;
                        fm ^= vb;
                        bits[v] = (tr & vb) != 0;
                    }
                    let mut fp = free_p;
                    while fp != 0 {
                        let v = fp.trailing_zeros() as usize;
                        fp &= fp - 1;
                        bits[v] = (rank & 1) != 0;
                        rank >>= 1;
                    }
                    return;
                }
                cnt
            } else {
                let (free_p, comps) = self.f.split_components(rem_v, nc);
                let mut cnts = Vec::with_capacity(comps.len());
                let mut prod = 1u128;
                for &(cv, cc) in &comps {
                    let c = self.count_rec(cv, cc, cc.and_mask(&nb, w)).unwrap();
                    if c == 0 {
                        prod = 0;
                        break;
                    }
                    prod *= c;
                    cnts.push(c);
                }
                let cnt = prod << free_p.count_ones();
                if rank < cnt {
                    bits[bv] = false;
                    let mut fm = (asgn ^ (1u128 << bv)) & self.f.proj_mask;
                    while fm != 0 {
                        let v = fm.trailing_zeros() as usize;
                        let vb = 1u128 << v;
                        fm ^= vb;
                        bits[v] = (tr & vb) != 0;
                    }
                    let mut fp = free_p;
                    while fp != 0 {
                        let v = fp.trailing_zeros() as usize;
                        fp &= fp - 1;
                        bits[v] = (rank & 1) != 0;
                        rank >>= 1;
                    }
                    for ((cv, cc), c) in comps.into_iter().zip(cnts) {
                        if (cv & self.f.proj_mask) != 0 {
                            self.unrank_recompute(cv, cc, cc.and_mask(&nb, w), rank % c, bits);
                            rank /= c;
                        }
                    }
                    return;
                }
                cnt
            }
        } else {
            0
        };

        // Otherwise take high branch (`bv = true`).
        rank -= low_cnt;
        let (asgn, tr, nc, nb) = self
            .f
            .propagate_branch(vmask, cmask, bin_mask, bv, true, None)
            .unwrap()
            .expect("small_cnf high branch must be SAT");
        bits[bv] = true;
        let mut fm = (asgn ^ (1u128 << bv)) & self.f.proj_mask;
        while fm != 0 {
            let v = fm.trailing_zeros() as usize;
            let vb = 1u128 << v;
            fm ^= vb;
            bits[v] = (tr & vb) != 0;
        }
        let (rem_v, nc, nb) = self.f.strip_pure_hidden(vmask & !asgn, nc, nb);
        if nc.is_empty(w) {
            let mut fp = rem_v & self.f.proj_mask;
            while fp != 0 {
                let v = fp.trailing_zeros() as usize;
                fp &= fp - 1;
                bits[v] = (rank & 1) != 0;
                rank >>= 1;
            }
            return;
        }
        let (free_p, comps) = self.f.split_components(rem_v, nc);
        let mut fp = free_p;
        while fp != 0 {
            let v = fp.trailing_zeros() as usize;
            fp &= fp - 1;
            bits[v] = (rank & 1) != 0;
            rank >>= 1;
        }
        for (cv, cc) in comps {
            if (cv & self.f.proj_mask) != 0 {
                let cb = cc.and_mask(&nb, w);
                let c = self.count_rec(cv, cc, cb).unwrap();
                self.unrank_recompute(cv, cc, cb, rank % c, bits);
                rank /= c;
            }
        }
    }
}

pub(super) struct SmallCnfPlan {
    formula: SmallFormula,
    nodes: Vec<SNode>,
    root: u32,
    pub(super) total: BigUint,
}

impl SmallCnfPlan {
    pub(super) fn compile(
        n: usize,
        is_projected: &[bool],
        clauses: &[Vec<CLit>],
        td_dist: Option<&[u32]>,
        b: &mut Budget,
    ) -> Res<Option<(Self, usize)>> {
        Self::compile_with_cfg(n, is_projected, clauses, td_dist, 0, 7, b)
    }

    pub(super) fn compile_with_cfg(
        n: usize,
        is_projected: &[bool],
        clauses: &[Vec<CLit>],
        td_dist: Option<&[u32]>,
        td_mode: u8,
        words_cap: usize,
        b: &mut Budget,
    ) -> Res<Option<(Self, usize)>> {
        if n == 0 || n > MAX_VARS || clauses.is_empty() || clauses.len() > MAX_CLAUSES {
            return Ok(None);
        }
        if clauses.iter().any(|c| c.len() < 2) {
            return Ok(None);
        }
        let formula = SmallFormula::new(n, is_projected, clauses, td_dist, td_mode, words_cap);
        let vmask = (1u128 << n) - 1;
        let mut cmask = ClMask::ZERO;
        for ci in 0..clauses.len() {
            cmask.set(ci);
        }
        let bin_mask = formula.compute_bin_mask(vmask, cmask);
        let (nodes, root, total, words) = {
            let mut eng = Engine::new(&formula, Some(b), true);
            let root = eng.compile_rec(vmask, cmask, bin_mask)?;
            let total = BigUint::from(eng.nodes[root as usize].count);
            let words = eng.nodes.len() * 4 + clauses.len() * 4;
            if words > eng.b.as_ref().unwrap().limits.max_clauses {
                return Ok(None);
            }
            (eng.nodes, root, total, words)
        };
        Ok(Some((
            Self {
                formula,
                nodes,
                root,
                total,
            },
            words,
        )))
    }

    pub(super) fn unrank(&self, rank: &BigUint, bits: &mut [bool]) {
        let r0 = u128::try_from(rank).expect("small_cnf rank fits u128");
        let mut stack = vec![(self.root, r0)];
        let mut rec_engine: Option<Engine<'_>> = None;
        while let Some((cur, mut r)) = stack.pop() {
            match &self.nodes[cur as usize].kind {
                SNodeKind::Zero => unreachable!("zero small_cnf node"),
                SNodeKind::One => {}
                SNodeKind::Words { vars, allowed } => {
                    let mut idx = r as u32;
                    for (block, &mask_w) in allowed.iter().enumerate() {
                        let ones = mask_w.count_ones();
                        if idx >= ones {
                            idx -= ones;
                            continue;
                        }
                        let mut row = mask_w;
                        for _ in 0..idx {
                            row &= row - 1;
                        }
                        let assignment = (block << 6) | row.trailing_zeros() as usize;
                        for (i, &v) in vars.iter().enumerate() {
                            bits[v as usize] = (assignment >> i) & 1 != 0;
                        }
                        break;
                    }
                }
                SNodeKind::Recompute { vars, clauses } => {
                    let bm = self.formula.compute_bin_mask(*vars, *clauses);
                    let eng =
                        rec_engine.get_or_insert_with(|| Engine::new(&self.formula, None, false));
                    eng.unrank_recompute(*vars, *clauses, bm, r, bits);
                }
                SNodeKind::Assign {
                    forced_mask,
                    forced_true,
                    free_mask,
                    child,
                } => {
                    let mut fm = *forced_mask;
                    while fm != 0 {
                        let v = fm.trailing_zeros() as usize;
                        let vb = 1u128 << v;
                        fm ^= vb;
                        bits[v] = (*forced_true & vb) != 0;
                    }
                    let mut fp = *free_mask;
                    while fp != 0 {
                        let v = fp.trailing_zeros() as usize;
                        fp &= fp - 1;
                        bits[v] = (r & 1) != 0;
                        r >>= 1;
                    }
                    stack.push((*child, r));
                }
                SNodeKind::Choice { var, low, high } => {
                    let left = self.nodes[*low as usize].count;
                    if r < left {
                        bits[*var as usize] = false;
                        stack.push((*low, r));
                    } else {
                        bits[*var as usize] = true;
                        stack.push((*high, r - left));
                    }
                }
                SNodeKind::Product(children) => {
                    for &c in children {
                        let radix = self.nodes[c as usize].count;
                        stack.push((c, r % radix));
                        r /= radix;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::finite::uniform::dpll::preprocess::mk_lit;
    use std::collections::HashSet;

    #[test]
    fn small_cnf_projected_count_and_unrank_match_bruteforce() {
        // 8 projected vars (0..8) and 4 hidden vars (8..12) with 2/3-clauses.
        let n = 12usize;
        let is_proj = [
            true, true, true, true, true, true, true, true, false, false, false, false,
        ];
        let clauses = vec![
            vec![mk_lit(0, true), mk_lit(1, true), mk_lit(8, false)],
            vec![mk_lit(2, false), mk_lit(3, true), mk_lit(8, true)],
            vec![mk_lit(4, true), mk_lit(5, false), mk_lit(9, false)],
            vec![mk_lit(6, true), mk_lit(7, true), mk_lit(9, true)],
            vec![mk_lit(8, true), mk_lit(9, true), mk_lit(10, false)],
            vec![mk_lit(8, false), mk_lit(10, true), mk_lit(11, false)],
            vec![mk_lit(9, false), mk_lit(11, true), mk_lit(0, false)],
            vec![mk_lit(1, false), mk_lit(4, false), mk_lit(6, false)],
            vec![mk_lit(2, true), mk_lit(5, true)],
            vec![mk_lit(3, false), mk_lit(7, false)],
        ];
        let mut expected = HashSet::new();
        for mask in 0usize..(1usize << n) {
            let sat = clauses.iter().all(|c| {
                c.iter()
                    .any(|&l| (((mask >> lit_var(l)) & 1) != 0) == lit_pos(l))
            });
            if sat {
                expected.insert(mask & 0xFF);
            }
        }
        let mut b = Budget {
            limits: Limits::default(),
            start: Instant::now(),
            work: 0,
            time_check_in: 0,
        };
        let (plan, _) = SmallCnfPlan::compile(n, &is_proj, &clauses, None, &mut b)
            .expect("compile ok")
            .expect("plan accepted");
        assert_eq!(plan.total, BigUint::from(expected.len()));
        let mut seen = HashSet::new();
        for r in 0..expected.len() {
            let mut bits = vec![false; n];
            plan.unrank(&BigUint::from(r), &mut bits);
            let mut pmask = 0usize;
            for (v, &bit) in bits[..8].iter().enumerate() {
                if bit {
                    pmask |= 1usize << v;
                }
            }
            assert!(expected.contains(&pmask), "rank {r} invalid tuple {pmask}");
            assert!(seen.insert(pmask), "duplicate projected tuple at rank {r}");
        }
        assert_eq!(seen.len(), expected.len());
    }
}
