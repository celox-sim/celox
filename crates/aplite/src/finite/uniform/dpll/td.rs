//! Fast incremental min-fill primal graph tree decomposition (with multi-start
//! randomized tie-breaking and simulated annealing for `n <= 128`) to guide
//! #SAT branching (SharpSAT-TD / Ganak style separator-first ordering).
use super::preprocess::{CLit, lit_var};
use super::*;

pub(super) struct TreeDecomp {
    /// Distance of each variable from the centroid bag (0 = root separator).
    pub(super) dist: Vec<u32>,
    pub(super) max_dist: u32,
    pub(super) width: usize,
    /// Elimination order of variables (for direct reuse by low-TW DP solvers).
    pub(super) order: Vec<usize>,
}

/// Evaluate an elimination order on a `<= 128`-vertex bitset graph, returning
/// `(width, sum(1u128 << sep_width))` (clamped on overflow).
fn eval_order_u128(base_adj: &[u128], order: &[usize]) -> (usize, u128) {
    let mut adj = [0u128; 128];
    let n = base_adj.len();
    adj[..n].copy_from_slice(base_adj);
    let mut width = 0usize;
    let mut cost = 0u128;
    for &i in order {
        let sep = adj[i];
        let w = sep.count_ones() as usize;
        if w > width {
            width = w;
        }
        let add = if w < 127 { 1u128 << w } else { u128::MAX };
        cost = cost.saturating_add(add);
        let clear_i = !(1u128 << i);
        let mut rem = sep;
        while rem != 0 {
            let j = rem.trailing_zeros() as usize;
            rem &= rem - 1;
            adj[j] = (adj[j] | sep) & clear_i & !(1u128 << j);
        }
    }
    (width, cost)
}

/// Fast multi-start randomized min-fill + bounded simulated annealing for `n <= 128`.
fn best_order_u128(n: usize, base_adj: &[u128], b: &mut Budget) -> Res<(Vec<usize>, usize)> {
    let mut best_order = Vec::with_capacity(n);
    let mut best_width = usize::MAX;
    let mut best_cost = u128::MAX;

    let trials = if n <= 128 { 20 } else { 10 };
    let stop = b.work + (b.limits.max_work - b.work) / 14;
    let mut rng_state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next_u32 = || {
        rng_state = rng_state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (rng_state >> 32) as u32
    };

    let mut adj = [0u128; 128];
    let mut order = Vec::with_capacity(n);

    for t in 0..trials {
        if t > 0 && b.work >= stop {
            break;
        }
        adj[..n].copy_from_slice(base_adj);
        order.clear();
        let mut live = if n == 128 {
            u128::MAX
        } else {
            (1u128 << n) - 1
        };
        let mut width = 0usize;
        let mut cost = 0u128;

        while live != 0 {
            let mut best_v = 0usize;
            let mut best_key = (u32::MAX, u32::MAX, u32::MAX);
            let mut rem = live;
            while rem != 0 {
                let v = rem.trailing_zeros() as usize;
                rem &= rem - 1;
                let nb = adj[v] & live;
                let d = nb.count_ones();
                if d <= 2 {
                    best_v = v;
                    break;
                }
                b.tick(1 + d as u64)?;
                let mut fill = 0u32;
                let mut tmp = nb;
                while tmp != 0 {
                    let u = tmp.trailing_zeros() as usize;
                    tmp &= tmp - 1;
                    fill += (nb & !adj[u]).count_ones() - 1;
                    if fill >= best_key.0 {
                        break;
                    }
                }
                let tie = if t == 0 { v as u32 } else { next_u32() };
                let key = (fill, d, tie);
                if key < best_key {
                    best_key = key;
                    best_v = v;
                }
            }
            let nb = adj[best_v] & live;
            let d = nb.count_ones() as usize;
            width = width.max(d);
            cost = cost.saturating_add(if d < 127 { 1u128 << d } else { u128::MAX });
            live &= !(1u128 << best_v);
            order.push(best_v);
            let mut tmp = nb;
            while tmp != 0 {
                let u = tmp.trailing_zeros() as usize;
                tmp &= tmp - 1;
                adj[u] |= nb & !(1u128 << u);
            }
        }

        if (width, cost) < (best_width, best_cost) {
            best_width = width;
            best_cost = cost;
            best_order.clear();
            best_order.extend_from_slice(&order);
        }
    }

    // Simulated annealing refinement when width is in the critical 16..=44 window!
    if (16..=44).contains(&best_width) && b.work < stop {
        let sa_cap = if n <= 90 && (18..=32).contains(&best_width) {
            3_500_000
        } else {
            2_500_000
        };
        let sa_stop = b.work + ((b.limits.max_work - b.work) / 16).min(sa_cap);
        let mut trial = best_order.clone();
        const STEPS: u64 = 10_000;
        let passes = if n <= 90 && (18..=32).contains(&best_width) {
            3
        } else {
            2
        };
        for pass in 0..passes {
            let mut cur_w = best_width;
            let mut cur_c = best_cost;
            trial.copy_from_slice(&best_order);
            for step in (1..=STEPS).rev() {
                if b.work >= sa_stop {
                    break;
                }
                let from = next_u32() as usize % n;
                let to = next_u32() as usize % n;
                if from == to {
                    continue;
                }
                let do_swap = pass > 0 && (step & 1) == 0;
                if do_swap {
                    trial.swap(from, to);
                } else {
                    let v = trial.remove(from);
                    trial.insert(to, v);
                }
                b.tick(n as u64)?;
                let (w, c) = eval_order_u128(base_adj, &trial);
                let better = (w, c) < (cur_w, cur_c);
                let accept = if better {
                    true
                } else if w <= cur_w + 1 {
                    let frac = (step as u128) * (step as u128);
                    let den = (STEPS as u128) * (STEPS as u128);
                    let slack = (cur_c / 4).saturating_mul(frac) / den;
                    c <= cur_c.saturating_add(slack)
                } else {
                    false
                };
                if accept {
                    cur_w = w;
                    cur_c = c;
                    if (w, c) < (best_width, best_cost) {
                        best_width = w;
                        best_cost = c;
                        best_order.copy_from_slice(&trial);
                    }
                } else if do_swap {
                    trial.swap(from, to);
                } else {
                    let v = trial.remove(to);
                    trial.insert(from, v);
                }
            }
        }
    }

    Ok((best_order, best_width))
}

impl TreeDecomp {
    pub(super) fn compute(
        n: usize,
        is_decision: &[bool],
        clauses: &[Vec<CLit>],
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        if n <= 12 || n > 4096 {
            return Ok(None);
        }

        // Fast `u128` multi-start min-fill + SA path for `n <= 128`!
        let (order, bags, width) = if n <= 128 {
            let mut base_adj = vec![0u128; n];
            for c in clauses {
                let len = c.len();
                b.tick(1 + len as u64)?;
                if len <= 32 {
                    let mut mask = 0u128;
                    for &l in c {
                        mask |= 1u128 << lit_var(l);
                    }
                    let mut rem = mask;
                    while rem != 0 {
                        let u = rem.trailing_zeros() as usize;
                        rem &= rem - 1;
                        base_adj[u] |= mask & !(1u128 << u);
                    }
                } else {
                    for w in c.windows(2) {
                        let u = lit_var(w[0]);
                        let v = lit_var(w[1]);
                        base_adj[u] |= 1u128 << v;
                        base_adj[v] |= 1u128 << u;
                    }
                }
            }
            let (order, width) = best_order_u128(n, &base_adj, b)?;
            let mut adj = base_adj;
            let mut bags = Vec::with_capacity(n);
            for &v in &order {
                let sep = adj[v];
                let mut bag = Vec::with_capacity(sep.count_ones() as usize + 1);
                bag.push(v);
                let mut rem = sep;
                let clear_v = !(1u128 << v);
                while rem != 0 {
                    let u = rem.trailing_zeros() as usize;
                    rem &= rem - 1;
                    bag.push(u);
                    adj[u] = (adj[u] | sep) & clear_v & !(1u128 << u);
                }
                bags.push(bag);
            }
            (order, bags, width)
        } else {
            // Incremental min-fill on `Vec<u64>` bitsets (recomputes fill ONLY for
            // dirty vertices within distance <= 2 of each eliminated vertex!).
            let words = n.div_ceil(64);
            let mut adj = vec![vec![0u64; words]; n];
            let mut deg = vec![0usize; n];
            let add_edge = |u: usize, v: usize, adj: &mut [Vec<u64>], deg: &mut [usize]| {
                let bit = 1u64 << (v & 63);
                if adj[u][v >> 6] & bit == 0 {
                    adj[u][v >> 6] |= bit;
                    deg[u] += 1;
                }
            };
            for c in clauses {
                let len = c.len();
                b.tick(1 + len as u64)?;
                if len <= 32 {
                    for i in 0..len {
                        let u = lit_var(c[i]);
                        for &l2 in &c[i + 1..] {
                            let v = lit_var(l2);
                            add_edge(u, v, &mut adj, &mut deg);
                            add_edge(v, u, &mut adj, &mut deg);
                        }
                    }
                } else {
                    for w in c.windows(2) {
                        let u = lit_var(w[0]);
                        let v = lit_var(w[1]);
                        add_edge(u, v, &mut adj, &mut deg);
                        add_edge(v, u, &mut adj, &mut deg);
                    }
                }
            }

            let stop = b.work + (b.limits.max_work - b.work) / 10;
            let fill_deg_cap = if n <= 512 {
                64
            } else if n <= 1024 {
                32
            } else {
                16
            };
            let max_trials = if n <= 600 {
                6
            } else if n > 1024 && n <= 4096 {
                4
            } else {
                1
            };
            let base_adj = if max_trials > 1 {
                Some(adj.clone())
            } else {
                None
            };
            let base_deg = if max_trials > 1 {
                Some(deg.clone())
            } else {
                None
            };

            let mut rng_state = 0x9e37_79b9_7f4a_7c15u64;
            let mut next_u32 = || {
                rng_state = rng_state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                (rng_state >> 32) as u32
            };

            let mut best_order = Vec::new();
            let mut best_bags = Vec::new();
            let mut best_width = usize::MAX;
            let mut best_cost = u128::MAX;
            let mut nbs = Vec::<usize>::new();

            for trial in 0..max_trials {
                let trial_min_fill = n <= 1024 || trial > 0;
                if trial > 0 {
                    let hi = if n > 1024 { 36 } else { 28 };
                    if b.work >= stop || !(17..=hi).contains(&best_width) {
                        break;
                    }
                    adj = base_adj.as_ref().unwrap().clone();
                    deg = base_deg.as_ref().unwrap().clone();
                }

                let mut alive = vec![true; n];
                let mut order = Vec::with_capacity(n);
                let mut bags = Vec::<Vec<usize>>::with_capacity(n);
                let mut width = 0usize;
                let mut cost = 0u128;
                let mut cached_fill = vec![usize::MAX; n];
                let mut dirty = vec![true; n];
                let mut tie_vals = vec![0u32; n];
                if trial > usize::from(n > 1024) {
                    for tv in &mut tie_vals {
                        *tv = next_u32();
                    }
                } else {
                    for (v, tv) in tie_vals.iter_mut().enumerate() {
                        *tv = v as u32;
                    }
                }

                let mut aborted = false;
                for _step in 0..n {
                    if b.work >= stop {
                        aborted = true;
                        break;
                    }
                    let mut best_v = usize::MAX;
                    let mut best_key = (usize::MAX, usize::MAX, u32::MAX);

                    // First fast scan for degree <= 2 (zero fill, instant O(n)).
                    for v in 0..n {
                        if alive[v] && deg[v] <= 2 {
                            best_v = v;
                            break;
                        }
                    }
                    if best_v == usize::MAX {
                        for v in 0..n {
                            if !alive[v] {
                                continue;
                            }
                            let d = deg[v];
                            if !trial_min_fill || d > fill_deg_cap {
                                let key = (usize::MAX, d, tie_vals[v]);
                                if key < best_key {
                                    best_key = key;
                                    best_v = v;
                                }
                                continue;
                            }
                            if dirty[v] {
                                dirty[v] = false;
                                b.tick(1 + d as u64)?;
                                nbs.clear();
                                for (wi, &word) in adj[v].iter().enumerate() {
                                    let mut w = word;
                                    while w != 0 {
                                        let tz = w.trailing_zeros() as usize;
                                        nbs.push((wi << 6) | tz);
                                        w &= w - 1;
                                    }
                                }
                                let mut fill = 0usize;
                                for &u in &nbs {
                                    let mut missing = 0usize;
                                    for wi in 0..words {
                                        missing += (adj[v][wi] & !adj[u][wi]).count_ones() as usize;
                                    }
                                    fill += missing.saturating_sub(1);
                                }
                                cached_fill[v] = fill / 2;
                            }
                            let key = (cached_fill[v], d, tie_vals[v]);
                            if key < best_key {
                                best_key = key;
                                best_v = v;
                            }
                        }
                    }

                    let v = best_v;
                    alive[v] = false;
                    order.push(v);

                    nbs.clear();
                    for (wi, &word) in adj[v].iter().enumerate() {
                        let mut w = word;
                        while w != 0 {
                            let tz = w.trailing_zeros() as usize;
                            nbs.push((wi << 6) | tz);
                            w &= w - 1;
                        }
                    }
                    let d = nbs.len();
                    width = width.max(d);
                    cost = cost.saturating_add(if d < 127 { 1u128 << d } else { u128::MAX });
                    let mut bag = Vec::with_capacity(d + 1);
                    bag.push(v);
                    bag.extend_from_slice(&nbs);
                    bags.push(bag);

                    let v_word = v >> 6;
                    let v_bit = 1u64 << (v & 63);
                    for &u in &nbs {
                        adj[u][v_word] &= !v_bit;
                        deg[u] -= 1;
                        dirty[u] = true;
                    }
                    if d <= 128 {
                        b.tick((d * words.min(16) + 1) as u64)?;
                        for &u in &nbs {
                            let u_word = u >> 6;
                            let u_bit = 1u64 << (u & 63);
                            let mut gained = false;
                            for wi in 0..words {
                                let added = adj[v][wi] & !adj[u][wi];
                                if added != 0 {
                                    adj[u][wi] |= added;
                                    deg[u] += added.count_ones() as usize;
                                    gained = true;
                                }
                            }
                            if adj[u][u_word] & u_bit != 0 {
                                adj[u][u_word] &= !u_bit;
                                deg[u] -= 1;
                            }
                            if trial_min_fill && gained && deg[u] <= fill_deg_cap {
                                for (wi, &word) in adj[u].iter().enumerate() {
                                    let mut w = word;
                                    while w != 0 {
                                        let tz = w.trailing_zeros() as usize;
                                        let z = (wi << 6) | tz;
                                        if deg[z] <= fill_deg_cap {
                                            dirty[z] = true;
                                        }
                                        w &= w - 1;
                                    }
                                }
                            }
                        }
                    }
                }
                if aborted {
                    if trial == 0 {
                        return Ok(None);
                    }
                    break;
                }
                if (width, cost) < (best_width, best_cost) {
                    best_width = width;
                    best_cost = cost;
                    best_order = order;
                    best_bags = bags;
                }
            }
            // Fast 256-bit simulated annealing refinement for `128 < n <= 256` when
            // min-fill width is in the critical `18..=32` window (e.g. sparse ~160-var
            // and shared-OR factored ~256-var CNFs).
            if n <= 256 && (18..=32).contains(&best_width) && b.work < stop {
                let b_adj = base_adj.as_ref().unwrap();
                let mut g256 = [[0u64; 4]; 256];
                for v in 0..n {
                    for wi in 0..words.min(4) {
                        g256[v][wi] = b_adj[v][wi];
                    }
                }
                let eval_256 = |ord: &[usize]| -> (usize, u128) {
                    let mut a = [[0u64; 4]; 256];
                    a[..n].copy_from_slice(&g256[..n]);
                    let mut w_max = 0usize;
                    let mut c_sum = 0u128;
                    for &i in ord {
                        let sep = a[i];
                        let d = (sep[0].count_ones()
                            + sep[1].count_ones()
                            + sep[2].count_ones()
                            + sep[3].count_ones()) as usize;
                        if d > w_max {
                            w_max = d;
                        }
                        c_sum = c_sum.saturating_add(if d < 127 { 1u128 << d } else { u128::MAX });
                        let iw = i >> 6;
                        let ib = !(1u64 << (i & 63));
                        for wi in 0..4 {
                            let mut rem = sep[wi];
                            while rem != 0 {
                                let tz = rem.trailing_zeros() as usize;
                                rem &= rem - 1;
                                let j = (wi << 6) | tz;
                                a[j][0] |= sep[0];
                                a[j][1] |= sep[1];
                                a[j][2] |= sep[2];
                                a[j][3] |= sep[3];
                                a[j][iw] &= ib;
                                a[j][wi] &= !(1u64 << tz);
                            }
                        }
                    }
                    (w_max, c_sum)
                };
                let sa_cap = if best_width <= 24 {
                    4_000_000
                } else {
                    2_000_000
                };
                let sa_stop = b.work + ((b.limits.max_work - b.work) / 16).min(sa_cap);
                let mut trial_ord = best_order.clone();
                let mut cur_w = best_width;
                let mut cur_c = best_cost;
                let mut improved = false;
                let steps_total: u64 = if best_width <= 24 { 6_000 } else { 3_000 };
                for step in (1..=steps_total).rev() {
                    if b.work >= sa_stop {
                        break;
                    }
                    let from = next_u32() as usize % n;
                    let to = next_u32() as usize % n;
                    if from == to {
                        continue;
                    }
                    let do_swap = (step & 1) == 0;
                    if do_swap {
                        trial_ord.swap(from, to);
                    } else {
                        let v = trial_ord.remove(from);
                        trial_ord.insert(to, v);
                    }
                    b.tick((n * 2) as u64)?;
                    let (w, c) = eval_256(&trial_ord);
                    let accept = if (w, c) < (cur_w, cur_c) {
                        true
                    } else if w <= cur_w + 1 {
                        let frac = (step as u128) * (step as u128);
                        let den = (steps_total as u128) * (steps_total as u128);
                        let slack = (cur_c / 4).saturating_mul(frac) / den;
                        c <= cur_c.saturating_add(slack)
                    } else {
                        false
                    };
                    if accept {
                        cur_w = w;
                        cur_c = c;
                        if (w, c) < (best_width, best_cost) {
                            best_width = w;
                            best_cost = c;
                            best_order.copy_from_slice(&trial_ord);
                            improved = true;
                        }
                    } else if do_swap {
                        trial_ord.swap(from, to);
                    } else {
                        let v = trial_ord.remove(to);
                        trial_ord.insert(from, v);
                    }
                }
                if improved {
                    let mut a = [[0u64; 4]; 256];
                    a[..n].copy_from_slice(&g256[..n]);
                    let mut bags = Vec::with_capacity(n);
                    for &i in &best_order {
                        let sep = a[i];
                        let mut bag = Vec::new();
                        bag.push(i);
                        let iw = i >> 6;
                        let ib = !(1u64 << (i & 63));
                        for wi in 0..4 {
                            let mut rem = sep[wi];
                            while rem != 0 {
                                let tz = rem.trailing_zeros() as usize;
                                rem &= rem - 1;
                                let j = (wi << 6) | tz;
                                bag.push(j);
                                a[j][0] |= sep[0];
                                a[j][1] |= sep[1];
                                a[j][2] |= sep[2];
                                a[j][3] |= sep[3];
                                a[j][iw] &= ib;
                                a[j][wi] &= !(1u64 << tz);
                            }
                        }
                        bags.push(bag);
                    }
                    best_bags = bags;
                }
            }
            (best_order, best_bags, best_width)
        };

        let mut rank = vec![0usize; n];
        for (i, &v) in order.iter().enumerate() {
            rank[v] = i;
        }

        // Build elimination tree: parent of bag `i` is the earliest later neighbor in `bag[i]`.
        let mut tree_adj = vec![Vec::<usize>::new(); n];
        for i in 0..n - 1 {
            let parent = bags[i][1..].iter().map(|&u| rank[u]).min().unwrap_or(i + 1);
            tree_adj[i].push(parent);
            tree_adj[parent].push(i);
        }

        // Find centroid bag weighted by decision variables in each bag's pivot.
        let mut total_weight = 0usize;
        let weights: Vec<usize> = (0..n)
            .map(|i| {
                let w = usize::from(is_decision[order[i]]);
                total_weight += w;
                w
            })
            .collect();
        let total_weight = total_weight.max(1);

        let mut parent = vec![usize::MAX; n];
        let mut post = Vec::with_capacity(n);
        let mut stack = vec![n - 1];
        parent[n - 1] = n - 1;
        while let Some(u) = stack.pop() {
            post.push(u);
            for &w in &tree_adj[u] {
                if parent[w] == usize::MAX {
                    parent[w] = u;
                    stack.push(w);
                }
            }
        }
        let mut sub = weights;
        let mut centroid = n - 1;
        let mut best_max = usize::MAX;
        for &u in post.iter().rev() {
            let mut max_part = total_weight.saturating_sub(sub[u]);
            for &w in &tree_adj[u] {
                if parent[w] == u {
                    max_part = max_part.max(sub[w]);
                }
            }
            if max_part < best_max {
                best_max = max_part;
                centroid = u;
            }
            if parent[u] != u {
                sub[parent[u]] += sub[u];
            }
        }

        let mut bag_dist = vec![u32::MAX; n];
        let mut bfs = std::collections::VecDeque::new();
        bag_dist[centroid] = 0;
        bfs.push_back(centroid);
        while let Some(u) = bfs.pop_front() {
            let d = bag_dist[u] + 1;
            for &w in &tree_adj[u] {
                if bag_dist[w] == u32::MAX {
                    bag_dist[w] = d;
                    bfs.push_back(w);
                }
            }
        }

        let mut dist = vec![u32::MAX; n];
        for (bag_id, bag) in bags.iter().enumerate() {
            let d = bag_dist[bag_id];
            for &v in bag {
                if d < dist[v] {
                    dist[v] = d;
                }
            }
        }
        let max_dist = dist
            .iter()
            .copied()
            .filter(|&d| d != u32::MAX)
            .max()
            .unwrap_or(1)
            .max(1);
        for d in &mut dist {
            if *d == u32::MAX {
                *d = max_dist;
            }
        }
        Ok(Some(Self {
            dist,
            max_dist,
            width,
            order,
        }))
    }
}
