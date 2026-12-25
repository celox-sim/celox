//! Exact weighted factor-contraction + treewidth-DP solver for pure 2-SAT
//! components (`n <= 127`).
//!
//! Combines:
//! - Unit propagation and degree-0 / degree-1 / degree-2 exact factor contraction
//!   (2x2 integer transition matrices on edges, exact in `u128` for `n <= 127`).
//! - Connected-component decomposition.
//! - Fast min-fill treewidth `<= 10` weighted factor DP leaf cutoff.
//! - Maximum implication-degree branching for dense/regular 2-SAT (e.g. 6-regular
//!   independent sets / vertex covers).
//! - Exact bijective unranking via a compact top-level Choice/Product tree with
//!   fast bounded-work `Leaf` nodes.
use super::preprocess::{CLit, lit_pos, lit_var};
use super::*;

const DP_TW_CUT: usize = 10;
const DP_MAX_ROWS: usize = 6_144;
const LEAF_WORK_THRESHOLD: u64 = 25_000;

enum Sat2Node {
    Zero,
    One,
    Leaf {
        active: u128,
        count: u128,
    },
    Assign {
        mask: u128,
        vals: u128,
        child: usize,
        count: u128,
    },
    Choice {
        low: usize,
        high: usize,
        count: u128,
    },
    Product {
        children: Box<[usize]>,
        count: u128,
    },
}

impl Sat2Node {
    fn count(&self) -> u128 {
        match *self {
            Self::Zero => 0,
            Self::One => 1,
            Self::Leaf { count, .. }
            | Self::Assign { count, .. }
            | Self::Choice { count, .. }
            | Self::Product { count, .. } => count,
        }
    }
}

pub(super) struct Sat2Plan {
    n: usize,
    /// For each variable `v`, bitmasks of binary implications when `v` is set `false` (0)
    /// or `true` (1): `(force_true_mask, force_false_mask)`.
    imp_true: [[u128; 2]; 127],
    imp_false: [[u128; 2]; 127],
    /// Undirected adjacency bitmask of original 2-clauses.
    orig_adj: [u128; 127],
    /// Deduplicated original binary factor edges `(u, v, [m00, m01, m10, m11])` with `u < v`.
    orig_edges: Vec<(u8, u8, [u8; 4])>,
    nodes: Vec<Sat2Node>,
    root: usize,
    pub(super) total: BigUint,
}

/// Mutable weighted factor graph over a subset of `0..n` variables.
/// Every vertex `i` has `(w0, w1)` and adjacency list of `(neighbor, [m00, m01, m10, m11])`.
#[derive(Clone)]
struct FactorGraph {
    /// Active original variable IDs in this reduced graph.
    vars: Vec<u8>,
    w0: Vec<u128>,
    w1: Vec<u128>,
    adj: Vec<Vec<(u16, [u128; 4])>>,
    alive: Vec<bool>,
}

impl FactorGraph {
    fn from_active(active: u128, edges: &[(u8, u8, [u8; 4])]) -> Self {
        let mut vars = Vec::with_capacity(active.count_ones() as usize);
        let mut to_local = [u16::MAX; 127];
        let mut rem = active;
        while rem != 0 {
            let v = rem.trailing_zeros() as usize;
            rem &= rem - 1;
            to_local[v] = vars.len() as u16;
            vars.push(v as u8);
        }
        let k = vars.len();
        let mut adj = vec![Vec::<(u16, [u128; 4])>::new(); k];
        for &(u, v, m) in edges {
            let lu = to_local[u as usize];
            let lv = to_local[v as usize];
            if lu != u16::MAX && lv != u16::MAX {
                let mu = [m[0] as u128, m[1] as u128, m[2] as u128, m[3] as u128];
                let mv = [m[0] as u128, m[2] as u128, m[1] as u128, m[3] as u128];
                adj[lu as usize].push((lv, mu));
                adj[lv as usize].push((lu, mv));
            }
        }
        Self {
            vars,
            w0: vec![1; k],
            w1: vec![1; k],
            adj,
            alive: vec![true; k],
        }
    }

    #[inline]
    fn remove_edge(adj: &mut [Vec<(u16, [u128; 4])>], u: usize, target: u16) {
        let list = &mut adj[u];
        if let Some(pos) = list.iter().position(|&(nb, _)| nb == target) {
            list.swap_remove(pos);
        }
    }

    /// Eliminate unit, degree-0, degree-1, and degree-2 vertices to fixpoint.
    /// Returns `Ok(Some(mult))` (or `Ok(Some(0))` on contradiction, `Ok(None)` on `u128` overflow).
    fn reduce(&mut self, b: &mut Budget) -> Res<Option<u128>> {
        let k = self.vars.len();
        let mut queue: Vec<usize> = (0..k).filter(|&i| self.alive[i]).collect();
        let mut in_q = vec![false; k];
        for &i in &queue {
            in_q[i] = true;
        }
        let mut mult = 1u128;

        while let Some(u) = queue.pop() {
            in_q[u] = false;
            if !self.alive[u] {
                continue;
            }
            let w0 = self.w0[u];
            let w1 = self.w1[u];
            if w0 == 0 && w1 == 0 {
                return Ok(Some(0));
            }
            let d = self.adj[u].len();
            if d == 0 {
                let Some(s) = w0.checked_add(w1) else {
                    return Ok(None);
                };
                let Some(nm) = mult.checked_mul(s) else {
                    return Ok(None);
                };
                mult = nm;
                self.alive[u] = false;
                continue;
            }
            if w0 == 0 || w1 == 0 {
                b.tick(1 + d as u64)?;
                let val = usize::from(w0 == 0);
                let factor = if val == 1 { w1 } else { w0 };
                let Some(nm) = mult.checked_mul(factor) else {
                    return Ok(None);
                };
                mult = nm;
                let nbs = std::mem::take(&mut self.adj[u]);
                self.alive[u] = false;
                for (v_u16, m) in nbs {
                    let v = v_u16 as usize;
                    Self::remove_edge(&mut self.adj, v, u as u16);
                    let Some(nw0) = self.w0[v].checked_mul(m[val * 2]) else {
                        return Ok(None);
                    };
                    let Some(nw1) = self.w1[v].checked_mul(m[val * 2 + 1]) else {
                        return Ok(None);
                    };
                    self.w0[v] = nw0;
                    self.w1[v] = nw1;
                    if !in_q[v] {
                        in_q[v] = true;
                        queue.push(v);
                    }
                }
                continue;
            }
            if d == 1 {
                b.tick(2)?;
                let (v_u16, m) = self.adj[u].pop().unwrap();
                let v = v_u16 as usize;
                self.alive[u] = false;
                Self::remove_edge(&mut self.adj, v, u as u16);
                let Some(f0) = w0
                    .checked_mul(m[0])
                    .and_then(|a| w1.checked_mul(m[2])?.checked_add(a))
                else {
                    return Ok(None);
                };
                let Some(f1) = w0
                    .checked_mul(m[1])
                    .and_then(|a| w1.checked_mul(m[3])?.checked_add(a))
                else {
                    return Ok(None);
                };
                let Some(nw0) = self.w0[v].checked_mul(f0) else {
                    return Ok(None);
                };
                let Some(nw1) = self.w1[v].checked_mul(f1) else {
                    return Ok(None);
                };
                self.w0[v] = nw0;
                self.w1[v] = nw1;
                if !in_q[v] {
                    in_q[v] = true;
                    queue.push(v);
                }
                continue;
            }
            if d == 2 {
                b.tick(4)?;
                let (b_u16, mb) = self.adj[u].pop().unwrap();
                let (a_u16, ma) = self.adj[u].pop().unwrap();
                let a = a_u16 as usize;
                let bv = b_u16 as usize;
                self.alive[u] = false;
                Self::remove_edge(&mut self.adj, a, u as u16);
                Self::remove_edge(&mut self.adj, bv, u as u16);

                let mul_add = |p0: u128, p1: u128, q0: u128, q1: u128| -> Option<u128> {
                    let t0 = w0.checked_mul(p0)?.checked_mul(q0)?;
                    let t1 = w1.checked_mul(p1)?.checked_mul(q1)?;
                    t0.checked_add(t1)
                };
                let Some(m00) = mul_add(ma[0], ma[2], mb[0], mb[2]) else {
                    return Ok(None);
                };
                let Some(m01) = mul_add(ma[0], ma[2], mb[1], mb[3]) else {
                    return Ok(None);
                };
                let Some(m10) = mul_add(ma[1], ma[3], mb[0], mb[2]) else {
                    return Ok(None);
                };
                let Some(m11) = mul_add(ma[1], ma[3], mb[1], mb[3]) else {
                    return Ok(None);
                };
                let mut nm = [m00, m01, m10, m11];
                if let Some(pos) = self.adj[a].iter().position(|&(nb, _)| nb == b_u16) {
                    let om = self.adj[a][pos].1;
                    for j in 0..4 {
                        let Some(p) = om[j].checked_mul(nm[j]) else {
                            return Ok(None);
                        };
                        nm[j] = p;
                    }
                    if nm == [0, 0, 0, 0] {
                        return Ok(Some(0));
                    }
                    self.adj[a][pos].1 = nm;
                    if let Some(pos_b) = self.adj[bv].iter().position(|&(nb, _)| nb == a_u16) {
                        self.adj[bv][pos_b].1 = [nm[0], nm[2], nm[1], nm[3]];
                    }
                } else {
                    if nm == [0, 0, 0, 0] {
                        return Ok(Some(0));
                    }
                    self.adj[a].push((b_u16, nm));
                    self.adj[bv].push((a_u16, [nm[0], nm[2], nm[1], nm[3]]));
                }
                // Propagate zero rows/cols immediately into vertex weights.
                if nm[0] == 0 && nm[1] == 0 {
                    self.w0[a] = 0;
                }
                if nm[2] == 0 && nm[3] == 0 {
                    self.w1[a] = 0;
                }
                if nm[0] == 0 && nm[2] == 0 {
                    self.w0[bv] = 0;
                }
                if nm[1] == 0 && nm[3] == 0 {
                    self.w1[bv] = 0;
                }
                if !in_q[a] {
                    in_q[a] = true;
                    queue.push(a);
                }
                if !in_q[bv] {
                    in_q[bv] = true;
                    queue.push(bv);
                }
            }
        }
        Ok(Some(mult))
    }

    fn connected_components(&self) -> Vec<Vec<usize>> {
        let k = self.vars.len();
        let mut seen = vec![false; k];
        let mut comps = Vec::new();
        let mut stack = Vec::new();
        for start in 0..k {
            if !self.alive[start] || seen[start] {
                continue;
            }
            seen[start] = true;
            stack.push(start);
            let mut comp = Vec::new();
            while let Some(u) = stack.pop() {
                comp.push(u);
                for &(nb, _) in &self.adj[u] {
                    let nb = nb as usize;
                    if self.alive[nb] && !seen[nb] {
                        seen[nb] = true;
                        stack.push(nb);
                    }
                }
            }
            comps.push(comp);
        }
        comps.sort_unstable_by_key(Vec::len);
        comps
    }

    fn induced(&self, verts: &[usize]) -> Self {
        let k = verts.len();
        let mut map = vec![u16::MAX; self.vars.len()];
        let mut vars = Vec::with_capacity(k);
        let mut w0 = Vec::with_capacity(k);
        let mut w1 = Vec::with_capacity(k);
        for (ni, &old) in verts.iter().enumerate() {
            map[old] = ni as u16;
            vars.push(self.vars[old]);
            w0.push(self.w0[old]);
            w1.push(self.w1[old]);
        }
        let mut adj = vec![Vec::new(); k];
        for (ni, &old) in verts.iter().enumerate() {
            for &(nb, m) in &self.adj[old] {
                let mapped = map[nb as usize];
                if mapped != u16::MAX {
                    adj[ni].push((mapped, m));
                }
            }
        }
        Self {
            vars,
            w0,
            w1,
            adj,
            alive: vec![true; k],
        }
    }

    /// Try exact min-fill treewidth `<= DP_TW_CUT` weighted factor DP on this connected component.
    fn try_tw_dp(&self, b: &mut Budget) -> Res<Option<u128>> {
        let alive_vs: Vec<usize> = (0..self.vars.len()).filter(|&i| self.alive[i]).collect();
        let nv = alive_vs.len();
        if nv == 0 {
            return Ok(Some(1));
        }
        if nv > 56 {
            return Ok(None);
        }
        let ne2: usize = alive_vs.iter().map(|&i| self.adj[i].len()).sum();
        if ne2 > 4 * nv + 28 {
            return Ok(None);
        }
        let mut to_id = vec![usize::MAX; self.vars.len()];
        for (i, &u) in alive_vs.iter().enumerate() {
            to_id[u] = i;
        }
        let mut g = [0u64; 56];
        for (i, &u) in alive_vs.iter().enumerate() {
            for &(nb, _) in &self.adj[u] {
                let j = to_id[nb as usize];
                if j != usize::MAX {
                    g[i] |= 1u64 << j;
                }
            }
        }
        // Fast min-fill on `u64` bitsets with early exit when width > DP_TW_CUT or rows > DP_MAX_ROWS.
        let mut live = (1u64 << nv) - 1;
        let mut order = [0usize; 56];
        let mut seps = [0u64; 56];
        let mut total_rows = 0usize;
        for step in 0..nv {
            let mut best_v = 0usize;
            let mut best_k = (u32::MAX, u32::MAX);
            let mut rem = live;
            while rem != 0 {
                let v = rem.trailing_zeros() as usize;
                rem &= rem - 1;
                let nb = g[v] & live;
                let d = nb.count_ones();
                if d <= 2 {
                    best_v = v;
                    break;
                }
                let mut fill = 0u32;
                let mut tmp = nb;
                while tmp != 0 {
                    let u = tmp.trailing_zeros() as usize;
                    tmp &= tmp - 1;
                    fill += (nb & !g[u]).count_ones() - 1;
                    if fill >= best_k.0 {
                        break;
                    }
                }
                let k = (fill, d);
                if k < best_k {
                    best_k = k;
                    best_v = v;
                }
            }
            let nb = g[best_v] & live;
            let d = nb.count_ones() as usize;
            if d > DP_TW_CUT {
                return Ok(None);
            }
            total_rows += 1usize << d;
            if total_rows > DP_MAX_ROWS {
                return Ok(None);
            }
            order[step] = best_v;
            seps[step] = nb;
            live ^= 1u64 << best_v;
            let mut tmp = nb;
            while tmp != 0 {
                let u = tmp.trailing_zeros() as usize;
                tmp &= tmp - 1;
                g[u] |= nb ^ (1u64 << u);
            }
        }

        // Bottom-up weighted factor DP along `order[0..nv]`.
        let mut rank = [0usize; 56];
        for i in 0..nv {
            rank[order[i]] = i;
        }
        let mut bag_edges: Vec<Vec<(usize, [u128; 4])>> = vec![Vec::new(); nv];
        for (i, &orig_u) in alive_vs.iter().enumerate() {
            let ru = rank[i];
            for &(nb, mat) in &self.adj[orig_u] {
                let j = to_id[nb as usize];
                if j != usize::MAX && ru < rank[j] {
                    bag_edges[ru].push((j, mat));
                }
            }
        }
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); nv];
        for (i, &sep_i) in seps.iter().enumerate().take(nv - 1) {
            let mut s = sep_i;
            let mut parent = i + 1;
            if s != 0 {
                let mut min_r = usize::MAX;
                while s != 0 {
                    let u = s.trailing_zeros() as usize;
                    s &= s - 1;
                    min_r = min_r.min(rank[u]);
                }
                parent = min_r;
            }
            children[parent].push(i);
        }

        let mut sep_vars: Vec<Vec<usize>> = Vec::with_capacity(nv);
        for &sep_i in seps.iter().take(nv) {
            let mut sv = Vec::new();
            let mut s = sep_i;
            while s != 0 {
                let u = s.trailing_zeros() as usize;
                s &= s - 1;
                sv.push(u);
            }
            sep_vars.push(sv);
        }

        let mut tables: Vec<Vec<u128>> = vec![Vec::new(); nv];
        for i in 0..nv {
            let v = order[i];
            let sv = &sep_vars[i];
            let k = sv.len();
            let sz = 1usize << k;
            b.tick(sz as u64)?;
            let mut pos = [u8::MAX; 56];
            for (bit, &u) in sv.iter().enumerate() {
                pos[u] = bit as u8;
            }
            let e_pos: Vec<(u8, [u128; 4])> =
                bag_edges[i].iter().map(|&(u, mat)| (pos[u], mat)).collect();

            // Precompute child slot bit-projection maps (`pivot_bit` = bit in child slot if `v` in child sep).
            let mut ch_info: Vec<(usize, Vec<(u8, u8)>, usize)> =
                Vec::with_capacity(children[i].len());
            for &ci in &children[i] {
                let mut pairs = Vec::new();
                let mut piv_mask = 0usize;
                for (cbit, &u) in sep_vars[ci].iter().enumerate() {
                    if u == v {
                        piv_mask = 1usize << cbit;
                    } else {
                        pairs.push((pos[u], cbit as u8));
                    }
                }
                ch_info.push((ci, pairs, piv_mask));
            }

            let w0 = self.w0[alive_vs[v]];
            let w1 = self.w1[alive_vs[v]];
            let mut tbl = vec![0u128; sz];
            for (mask, slot_out) in tbl.iter_mut().enumerate().take(sz) {
                let mut c0 = w0;
                let mut c1 = w1;
                for &(ep, mat) in &e_pos {
                    let bval = (mask >> ep) & 1;
                    if c0 != 0 {
                        let Some(p) = c0.checked_mul(mat[bval]) else {
                            return Ok(None);
                        };
                        c0 = p;
                    }
                    if c1 != 0 {
                        let Some(p) = c1.checked_mul(mat[2 + bval]) else {
                            return Ok(None);
                        };
                        c1 = p;
                    }
                }
                if c0 != 0 || c1 != 0 {
                    for &(ci, ref pairs, piv_mask) in &ch_info {
                        let mut cm = 0usize;
                        for &(pbit, cbit) in pairs {
                            if (mask >> pbit) & 1 != 0 {
                                cm |= 1usize << cbit;
                            }
                        }
                        let ctbl = &tables[ci];
                        if c0 != 0 {
                            let Some(p) = c0.checked_mul(ctbl[cm]) else {
                                return Ok(None);
                            };
                            c0 = p;
                        }
                        if c1 != 0 {
                            let Some(p) = c1.checked_mul(ctbl[cm | piv_mask]) else {
                                return Ok(None);
                            };
                            c1 = p;
                        }
                    }
                }
                let Some(sum) = c0.checked_add(c1) else {
                    return Ok(None);
                };
                *slot_out = sum;
            }
            tables[i] = tbl;
        }
        Ok(Some(tables[nv - 1][0]))
    }

    /// Pick branching vertex maximizing `(max_implication_deg, sum_implication_deg, total_deg)`.
    fn choose_branch_var(&self) -> usize {
        let mut best_u = 0usize;
        let mut best_key = (0usize, 0usize, 0usize, usize::MAX);
        for u in 0..self.vars.len() {
            if !self.alive[u] {
                continue;
            }
            let mut imp0 = 0usize;
            let mut imp1 = 0usize;
            for &(_, m) in &self.adj[u] {
                if m[0] == 0 || m[1] == 0 {
                    imp0 += 1;
                }
                if m[2] == 0 || m[3] == 0 {
                    imp1 += 1;
                }
            }
            let key = (
                imp0.max(imp1),
                imp0 + imp1,
                self.adj[u].len(),
                usize::MAX - u,
            );
            if key > best_key {
                best_key = key;
                best_u = u;
            }
        }
        best_u
    }
}

/// Recursive count-only solver for a reduced `FactorGraph`.
fn count_graph(mut fg: FactorGraph, b: &mut Budget) -> Res<Option<u128>> {
    let Some(mut mult) = fg.reduce(b)? else {
        return Ok(None);
    };
    if mult == 0 {
        return Ok(Some(0));
    }
    let comps = fg.connected_components();
    if comps.is_empty() {
        return Ok(Some(mult));
    }
    if comps.len() > 1 {
        for comp in comps {
            let sub_g = fg.induced(&comp);
            let Some(sub) = count_graph(sub_g, b)? else {
                return Ok(None);
            };
            if sub == 0 {
                return Ok(Some(0));
            }
            let Some(nm) = mult.checked_mul(sub) else {
                return Ok(None);
            };
            mult = nm;
        }
        return Ok(Some(mult));
    }
    if let Some(dp_cnt) = fg.try_tw_dp(b)? {
        return Ok(mult.checked_mul(dp_cnt));
    }
    let u = fg.choose_branch_var();
    let w0 = fg.w0[u];
    let w1 = fg.w1[u];

    let mut fg_low = fg.clone();
    fg_low.w0[u] = w0;
    fg_low.w1[u] = 0;
    let Some(c0) = count_graph(fg_low, b)? else {
        return Ok(None);
    };

    fg.w0[u] = 0;
    fg.w1[u] = w1;
    let Some(c1) = count_graph(fg, b)? else {
        return Ok(None);
    };
    let Some(sum) = c0.checked_add(c1) else {
        return Ok(None);
    };
    Ok(mult.checked_mul(sum))
}

impl Sat2Plan {
    /// Propagate a single assignment `(var = val)` strictly within component `active`.
    /// Returns `None` on contradiction, or `Some((new_active, forced_mask, forced_vals))`.
    fn assign_and_prop(
        &self,
        mut active: u128,
        var: usize,
        val: bool,
    ) -> Option<(u128, u128, u128)> {
        let scope = active;
        let mut assigned = 0u128;
        let mut vals = 0u128;
        let mut q_true = if val { 1u128 << var } else { 0 };
        let mut q_false = if val { 0 } else { 1u128 << var };
        while q_true != 0 || q_false != 0 {
            if q_true != 0 {
                let bit = q_true.isolate_lowest_one();
                q_true ^= bit;
                let v = bit.trailing_zeros() as usize;
                if assigned & bit != 0 {
                    if vals & bit == 0 {
                        return None;
                    }
                    continue;
                }
                assigned |= bit;
                vals |= bit;
                active &= !bit;
                let ft = self.imp_true[v][1] & scope;
                let ff = self.imp_false[v][1] & scope;
                if (ft & ff) != 0 || (ft & assigned & !vals) != 0 || (ff & assigned & vals) != 0 {
                    return None;
                }
                q_true |= ft & !assigned;
                q_false |= ff & !assigned;
            } else {
                let bit = q_false.isolate_lowest_one();
                q_false ^= bit;
                let v = bit.trailing_zeros() as usize;
                if assigned & bit != 0 {
                    if vals & bit != 0 {
                        return None;
                    }
                    continue;
                }
                assigned |= bit;
                active &= !bit;
                let ft = self.imp_true[v][0] & scope;
                let ff = self.imp_false[v][0] & scope;
                if (ft & ff) != 0 || (ft & assigned & !vals) != 0 || (ff & assigned & vals) != 0 {
                    return None;
                }
                q_true |= ft & !assigned;
                q_false |= ff & !assigned;
            }
        }
        Some((active, assigned, vals))
    }

    fn split_active(&self, mut active: u128) -> (u128, Vec<u128>) {
        let mut free = 0u128;
        let mut comps = Vec::new();
        while active != 0 {
            let seed = active.isolate_lowest_one();
            let v0 = seed.trailing_zeros() as usize;
            if self.orig_adj[v0] & active == 0 {
                free |= seed;
                active ^= seed;
                continue;
            }
            let mut comp = seed;
            let mut front = seed;
            while front != 0 {
                let bit = front.isolate_lowest_one();
                front ^= bit;
                let u = bit.trailing_zeros() as usize;
                let new = self.orig_adj[u] & active & !comp;
                comp |= new;
                front |= new;
            }
            active ^= comp;
            comps.push(comp);
        }
        comps.sort_unstable_by_key(|c| c.count_ones());
        (free, comps)
    }

    /// Build a compact `Sat2Node` tree strictly over `active` (collapsing cheap subtrees into `Leaf`).
    fn build_node(&mut self, active: u128, b: &mut Budget) -> Res<Option<usize>> {
        if active == 0 {
            return Ok(Some(1));
        }

        let start_work = b.work;
        let saved_nodes = self.nodes.len();

        // Split on original graph components first so `Product` scopes are disjoint.
        let (free, comps) = self.split_active(active);
        if comps.is_empty() {
            let cnt = 1u128 << free.count_ones();
            let id = self.nodes.len();
            self.nodes.push(Sat2Node::Leaf {
                active: free,
                count: cnt,
            });
            return Ok(Some(id));
        }
        if comps.len() > 1 || free != 0 {
            let mut children = Vec::new();
            let mut prod = 1u128;
            if free != 0 {
                let cid = self.nodes.len();
                let cnt = 1u128 << free.count_ones();
                self.nodes.push(Sat2Node::Leaf {
                    active: free,
                    count: cnt,
                });
                children.push(cid);
                prod = cnt;
            }
            for c in comps {
                let Some(cid) = self.build_node(c, b)? else {
                    return Ok(None);
                };
                let sub = self.nodes[cid].count();
                if sub == 0 {
                    self.nodes.truncate(saved_nodes);
                    return Ok(Some(0));
                }
                let Some(np) = prod.checked_mul(sub) else {
                    return Ok(None);
                };
                prod = np;
                children.push(cid);
            }
            if b.work - start_work <= LEAF_WORK_THRESHOLD {
                self.nodes.truncate(saved_nodes);
                let id = self.nodes.len();
                self.nodes.push(Sat2Node::Leaf {
                    active,
                    count: prod,
                });
                return Ok(Some(id));
            }
            if self.nodes.len() >= b.limits.max_terms {
                return Ok(None);
            }
            let id = self.nodes.len();
            self.nodes.push(Sat2Node::Product {
                children: children.into_boxed_slice(),
                count: prod,
            });
            return Ok(Some(id));
        }

        // Single connected component: reduce via weighted deg-0/1/2 contraction!
        let mut fg = FactorGraph::from_active(active, &self.orig_edges);
        let Some(mult) = fg.reduce(b)? else {
            return Ok(None);
        };
        if mult == 0 {
            return Ok(Some(0));
        }
        let r_comps = fg.connected_components();
        if r_comps.is_empty() {
            let id = self.nodes.len();
            self.nodes.push(Sat2Node::Leaf {
                active,
                count: mult,
            });
            return Ok(Some(id));
        }
        if r_comps.len() == 1
            && let Some(dp_cnt) = fg.try_tw_dp(b)?
        {
            let Some(cnt) = mult.checked_mul(dp_cnt) else {
                return Ok(None);
            };
            if cnt == 0 {
                return Ok(Some(0));
            }
            let id = self.nodes.len();
            self.nodes.push(Sat2Node::Leaf { active, count: cnt });
            return Ok(Some(id));
        }

        // For small remaining subgraphs (`<= 44` vars), count directly via `count_graph`
        // (avoids repeated `FactorGraph::from_active` rebuilds; unranks in < 0.1ms).
        if active.count_ones() <= 44 {
            let sub_cnt = if r_comps.len() == 1 {
                let u = fg.choose_branch_var();
                let w0 = fg.w0[u];
                let w1 = fg.w1[u];
                let mut fg_low = fg.clone();
                fg_low.w0[u] = w0;
                fg_low.w1[u] = 0;
                let Some(c0) = count_graph(fg_low, b)? else {
                    return Ok(None);
                };
                fg.w0[u] = 0;
                fg.w1[u] = w1;
                let Some(c1) = count_graph(fg, b)? else {
                    return Ok(None);
                };
                let Some(sum) = c0.checked_add(c1) else {
                    return Ok(None);
                };
                mult.checked_mul(sum)
            } else {
                let mut prod = mult;
                for comp in r_comps {
                    let sub_g = fg.induced(&comp);
                    let Some(s) = count_graph(sub_g, b)? else {
                        return Ok(None);
                    };
                    if s == 0 {
                        prod = 0;
                        break;
                    }
                    let Some(np) = prod.checked_mul(s) else {
                        return Ok(None);
                    };
                    prod = np;
                }
                Some(prod)
            };
            let Some(cnt) = sub_cnt else {
                return Ok(None);
            };
            if cnt == 0 {
                return Ok(Some(0));
            }
            let id = self.nodes.len();
            self.nodes.push(Sat2Node::Leaf { active, count: cnt });
            return Ok(Some(id));
        }

        // Pick the best branching variable from the reduced core (maximizing implication deg!).
        let branch_orig = if r_comps.len() == 1 {
            let u = fg.choose_branch_var();
            fg.vars[u] as usize
        } else {
            let sub = fg.induced(&r_comps[r_comps.len() - 1]);
            let u = sub.choose_branch_var();
            sub.vars[u] as usize
        };

        let low = if let Some((a0, fm0, fv0)) = self.assign_and_prop(active, branch_orig, false) {
            let Some(child) = self.build_node(a0, b)? else {
                return Ok(None);
            };
            let cnt = self.nodes[child].count();
            if cnt == 0 {
                0
            } else {
                let id = self.nodes.len();
                self.nodes.push(Sat2Node::Assign {
                    mask: fm0,
                    vals: fv0,
                    child,
                    count: cnt,
                });
                id
            }
        } else {
            0
        };
        let high = if let Some((a1, fm1, fv1)) = self.assign_and_prop(active, branch_orig, true) {
            let Some(child) = self.build_node(a1, b)? else {
                return Ok(None);
            };
            let cnt = self.nodes[child].count();
            if cnt == 0 {
                0
            } else {
                let id = self.nodes.len();
                self.nodes.push(Sat2Node::Assign {
                    mask: fm1,
                    vals: fv1,
                    child,
                    count: cnt,
                });
                id
            }
        } else {
            0
        };
        let Some(cnt) = self.nodes[low]
            .count()
            .checked_add(self.nodes[high].count())
        else {
            return Ok(None);
        };
        if cnt == 0 {
            self.nodes.truncate(saved_nodes);
            return Ok(Some(0));
        }
        // Collapse cheap subtrees into a single tiny `Leaf` (recomputed in < 0.05ms on draw!).
        if b.work - start_work <= LEAF_WORK_THRESHOLD {
            self.nodes.truncate(saved_nodes);
            let id = self.nodes.len();
            self.nodes.push(Sat2Node::Leaf { active, count: cnt });
            return Ok(Some(id));
        }
        if self.nodes.len() >= b.limits.max_terms {
            return Ok(None);
        }
        let id = self.nodes.len();
        self.nodes.push(Sat2Node::Choice {
            low,
            high,
            count: cnt,
        });
        Ok(Some(id))
    }

    pub(super) fn compile(
        n: usize,
        clauses: &[Vec<CLit>],
        b: &mut Budget,
    ) -> Res<Option<(Self, usize)>> {
        if n == 0 || n > 127 || clauses.is_empty() || !clauses.iter().all(|c| c.len() == 2) {
            return Ok(None);
        }
        let mut imp_true = [[0u128; 2]; 127];
        let mut imp_false = [[0u128; 2]; 127];
        let mut orig_adj = [0u128; 127];
        let mut edge_map = HashMap::<(u8, u8), [u8; 4]>::with_capacity(clauses.len());

        for c in clauses {
            b.tick(1)?;
            let (mut a, mut d) = (c[0], c[1]);
            let (mut u, mut v) = (lit_var(a), lit_var(d));
            if u > v {
                std::mem::swap(&mut a, &mut d);
                std::mem::swap(&mut u, &mut v);
            }
            let su = lit_pos(a);
            let sv = lit_pos(d);
            let au = usize::from(!su);
            if sv {
                imp_true[u][au] |= 1u128 << v;
            } else {
                imp_false[u][au] |= 1u128 << v;
            }
            let av = usize::from(!sv);
            if su {
                imp_true[v][av] |= 1u128 << u;
            } else {
                imp_false[v][av] |= 1u128 << u;
            }
            orig_adj[u] |= 1u128 << v;
            orig_adj[v] |= 1u128 << u;

            let m = edge_map.entry((u as u8, v as u8)).or_insert([1, 1, 1, 1]);
            let bu = usize::from(!su);
            let bv = usize::from(!sv);
            m[bu * 2 + bv] = 0;
        }
        let orig_edges: Vec<(u8, u8, [u8; 4])> =
            edge_map.into_iter().map(|((u, v), m)| (u, v, m)).collect();

        let mut plan = Self {
            n,
            imp_true,
            imp_false,
            orig_adj,
            orig_edges,
            nodes: vec![Sat2Node::Zero, Sat2Node::One],
            root: 0,
            total: BigUint::ZERO,
        };
        let all_active = (1u128 << n) - 1;
        let Some(root) = plan.build_node(all_active, b)? else {
            return Ok(None);
        };
        plan.root = root;
        plan.total = BigUint::from(plan.nodes[root].count());
        let words = plan.nodes.len() * 6 + plan.orig_edges.len();
        Ok(Some((plan, words)))
    }

    fn count_active(&self, active: u128) -> u128 {
        if active == 0 {
            return 1;
        }
        let mut b = Budget {
            limits: Limits {
                timeout_ms: u64::MAX,
                max_work: u64::MAX,
                max_clauses: usize::MAX,
                max_terms: usize::MAX,
                ..Limits::default()
            },
            start: Instant::now(),
            work: 0,
            time_check_in: 0,
        };
        let fg = FactorGraph::from_active(active, &self.orig_edges);
        count_graph(fg, &mut b)
            .expect("sat2 unrank count")
            .expect("sat2 u128 fit")
    }

    fn unrank_leaf(&self, mut active: u128, mut rank: u128, bits: &mut [bool]) {
        while active != 0 {
            let (free, comps) = self.split_active(active);
            let mut fm = free;
            while fm != 0 {
                let v = fm.trailing_zeros() as usize;
                fm &= fm - 1;
                bits[v] = (rank & 1) != 0;
                rank >>= 1;
            }
            if comps.is_empty() {
                return;
            }
            if comps.len() > 1 {
                for c in comps {
                    let radix = self.count_active(c);
                    self.unrank_leaf(c, rank % radix, bits);
                    rank /= radix;
                }
                return;
            }
            let comp = comps[0];
            let v = comp.trailing_zeros() as usize;
            let low_cnt = if let Some((a0, _, _)) = self.assign_and_prop(comp, v, false) {
                self.count_active(a0)
            } else {
                0
            };
            let chosen = if rank < low_cnt {
                false
            } else {
                rank -= low_cnt;
                true
            };
            let (na, fm, fv) = self
                .assign_and_prop(comp, v, chosen)
                .expect("valid sat2 rank");
            let mut nm = fm;
            while nm != 0 {
                let u = nm.trailing_zeros() as usize;
                nm &= nm - 1;
                bits[u] = (fv >> u) & 1 != 0;
            }
            active = na;
        }
    }

    pub(super) fn unrank(&self, rank: &BigUint, bits: &mut [bool]) {
        debug_assert!(bits.len() >= self.n);
        let r0 = u128::try_from(rank).expect("sat2 rank fits u128");
        let mut stack = vec![(self.root, r0)];
        while let Some((id, mut r)) = stack.pop() {
            match &self.nodes[id] {
                Sat2Node::Zero => unreachable!("zero sat2 node"),
                Sat2Node::One => {}
                Sat2Node::Leaf { active, .. } => {
                    self.unrank_leaf(*active, r, bits);
                }
                Sat2Node::Assign {
                    mask, vals, child, ..
                } => {
                    let mut m = *mask;
                    while m != 0 {
                        let u = m.trailing_zeros() as usize;
                        m &= m - 1;
                        bits[u] = (*vals >> u) & 1 != 0;
                    }
                    stack.push((*child, r));
                }
                Sat2Node::Choice { low, high, .. } => {
                    let left = self.nodes[*low].count();
                    if r < left {
                        stack.push((*low, r));
                    } else {
                        stack.push((*high, r - left));
                    }
                }
                Sat2Node::Product { children, .. } => {
                    for &c in children {
                        let radix = self.nodes[c].count();
                        stack.push((c, r % radix));
                        r /= radix;
                    }
                }
            }
        }
    }
}
