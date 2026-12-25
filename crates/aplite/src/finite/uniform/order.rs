//! Exact counting and uniform unranking for pure partial-order constraints
//! over projected bit-vector words sharing an effective interval `[lo, hi]`.
//!
//! Any order-preserving assignment `f: P -> [lo, hi]` decomposes uniquely into:
//! 1. An ordered partition `(A_1, ..., A_k)` of `P` into `k` nonempty tie-classes
//!    such that every prefix `I_r = A_1 U ... U A_r` is an order ideal of the
//!    weak order (`<=`) and no tie-class `A_r` contains a strict edge (`<`).
//! 2. A strictly increasing `k`-subset `{v_1 < ... < v_k} <= [lo, hi]`.
//!
//! Counting ordered partitions over the order-ideal lattice via DP and combining
//! with binomial coefficients `C(hi - lo + 1, k)` makes wide monotone chains and
//! grids (such as 16-element chains or 3x3 strict grids at 16..64-bit widths)
//! exact and instantaneous.
use super::*;
use std::collections::VecDeque;

const MAX_VARS: usize = 64;
const MAX_IDEALS: usize = 4096;
const MAX_TRANSITIONS: usize = 32_768;

pub(super) struct Order {
    width: u32,
    sign: u64,
    lo: u64,
    domain: u128,
    groups: Vec<Vec<String>>,
    full_mask: u64,
    k_max: usize,
    ideals: Vec<u64>,
    transitions: Vec<Vec<usize>>,
    // `dp[ideal_idx][steps]` = number of valid ordered partitions of
    // `V \ ideals[ideal_idx]` into `steps` nonempty tie-classes.
    dp: Vec<Vec<BigUint>>,
    binom: Vec<BigUint>,
    k_blocks: Vec<BigUint>,
    nodes: usize,
    words: usize,
    pub(super) total: BigUint,
}

fn binom_u128(n: u128, k: usize) -> BigUint {
    if (k as u128) > n {
        return BigUint::ZERO;
    }
    let mut value = BigUint::from(1u8);
    for i in 0..k {
        value *= n - i as u128;
        value /= (i + 1) as u64;
    }
    value
}

/// Unrank the `rank`-th strictly increasing `k`-subset of `0..domain`
/// in colexicographic (combinatorial number system) order.
fn unrank_k_subset(domain: u128, k: usize, mut rank: BigUint) -> Vec<u128> {
    let mut chosen = vec![0u128; k];
    let mut limit = domain;
    for j in (0..k).rev() {
        if j == 0 {
            let val = u128::try_from(&rank).expect("k-subset rank fits in u128");
            debug_assert!(val < limit);
            chosen[0] = val;
            break;
        }
        // Find the largest `c` in `j..limit` such that `C(c, j + 1) <= rank`.
        let mut lo = j as u128;
        let mut hi = limit;
        while lo + 1 < hi {
            let mid = lo + (hi - lo) / 2;
            if binom_u128(mid, j + 1) <= rank {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let coeff = binom_u128(lo, j + 1);
        debug_assert!(coeff <= rank);
        rank -= coeff;
        chosen[j] = lo;
        limit = lo;
    }
    chosen
}

fn unwrap_var(t: &Term, width: u32) -> Option<(&str, u8)> {
    match t.0.op.as_str() {
        op if op.starts_with("(_ zero_extend ") => {
            let child = &t.0.args[0];
            if child.0.sort != Sort::Bv(width) {
                return None;
            }
            Some((child.0.op.strip_prefix('@')?, 1))
        }
        op if op.starts_with("(_ sign_extend ") => {
            let child = &t.0.args[0];
            if child.0.sort != Sort::Bv(width) {
                return None;
            }
            Some((child.0.op.strip_prefix('@')?, 2))
        }
        op => {
            if t.0.sort != Sort::Bv(width) {
                return None;
            }
            Some((op.strip_prefix('@')?, 0))
        }
    }
}

fn signed_i128(value: u64, width: u32) -> i128 {
    let masked = value & mask(width);
    if masked & (1u64 << (width - 1)) != 0 {
        i128::from(masked) - (1i128 << width)
    } else {
        i128::from(masked)
    }
}

/// Convert a signed integer in `[-(1<<(w-1)), (1<<(w-1))-1]` to shifted unsigned
/// coordinates `0..=mask(w)` (`raw ^ sign_bit`).
fn signed_to_shifted(v: i128, width: u32) -> u64 {
    (v + (1i128 << (width - 1))) as u64
}

impl Order {
    pub(super) fn new(
        formula: &Term,
        inputs: &[Input],
        selected: &HashSet<&str>,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        let n = inputs.len();
        if !(2..=MAX_VARS).contains(&n) {
            return Ok(None);
        }
        let Sort::Bv(width @ 1..=64) = inputs[0].sort else {
            return Ok(None);
        };
        if inputs
            .iter()
            .any(|x| x.sort != Sort::Bv(width) || !selected.contains(x.name.as_str()))
        {
            return Ok(None);
        }
        let index: HashMap<&str, usize> = inputs
            .iter()
            .enumerate()
            .map(|(i, x)| (x.name.as_str(), i))
            .collect();

        let full_w = mask(width);
        let mut order_signed: Option<bool> = None;
        let mut weak = vec![0u64; n];
        let mut strict = vec![0u64; n];
        let mut orig_lo = vec![0u64; n];
        let mut orig_hi = vec![full_w; n];
        let mut unsat = false;
        let mut has_edge = false;

        let mut pending = vec![formula];
        let mut seen = HashSet::new();
        while let Some(raw) = pending.pop() {
            b.tick(1)?;
            let t = functional::predicate(raw, b)?;
            if !seen.insert(std::rc::Rc::as_ptr(&t.0)) {
                continue;
            }
            match t.0.op.as_str() {
                "true" => continue,
                "false" => {
                    unsat = true;
                    continue;
                }
                "and" => {
                    pending.extend(t.0.args.iter().rev());
                    continue;
                }
                _ => {}
            }
            // Handle direct comparisons and negated comparisons `not(bvule(x, y))` == `bvult(y, x)`.
            let (cmp_op, lhs, rhs) = if t.0.op == "not" && t.0.args.len() == 1 {
                let inner = functional::predicate(&t.0.args[0], b)?;
                let [a, c] = inner.0.args.as_slice() else {
                    return Ok(None);
                };
                let flipped = match inner.0.op.as_str() {
                    "bvult" => "bvule",
                    "bvule" => "bvult",
                    "bvslt" => "bvsle",
                    "bvsle" => "bvslt",
                    _ => return Ok(None),
                };
                (flipped, c, a)
            } else {
                let [a, c] = t.0.args.as_slice() else {
                    return Ok(None);
                };
                if !matches!(t.0.op.as_str(), "bvult" | "bvule" | "bvslt" | "bvsle") {
                    return Ok(None);
                }
                (t.0.op.as_str(), a, c)
            };

            let Sort::Bv(cmp_w) = lhs.0.sort else {
                return Ok(None);
            };
            let cmp_signed = matches!(cmp_op, "bvslt" | "bvsle");
            let is_strict = matches!(cmp_op, "bvult" | "bvslt");

            let lv = unwrap_var(lhs, width);
            let rv = unwrap_var(rhs, width);
            match (lv, rv) {
                (Some((ln, lext)), Some((rn, rext))) => {
                    let (Some(&u), Some(&v)) = (index.get(ln), index.get(rn)) else {
                        return Ok(None);
                    };
                    // Determine effective variable signedness for this edge.
                    let var_signed = match (cmp_signed, lext, rext) {
                        (false, 0 | 1, 0 | 1) => false,
                        (true, 1, 1) if cmp_w > width => false,
                        (true, 0 | 2, 0 | 2) => true,
                        _ => return Ok(None),
                    };
                    if let Some(prev) = order_signed
                        && prev != var_signed
                    {
                        return Ok(None);
                    }
                    order_signed = Some(var_signed);
                    if u == v {
                        if is_strict {
                            unsat = true;
                        }
                        continue;
                    }
                    weak[u] |= 1u64 << v;
                    if is_strict {
                        strict[u] |= 1u64 << v;
                    }
                    has_edge = true;
                }
                (Some((name, ext)), None) | (None, Some((name, ext))) => {
                    let (var_on_left, other) = if lv.is_some() {
                        (true, rhs)
                    } else {
                        (false, lhs)
                    };
                    let Op::Word(k) = operation(other)? else {
                        return Ok(None);
                    };
                    let Some(&u) = index.get(name) else {
                        return Ok(None);
                    };
                    let var_signed = match (cmp_signed, ext) {
                        (false, 0 | 1) => false,
                        (true, 1) if cmp_w > width => false,
                        (true, 0 | 2) => true,
                        _ => return Ok(None),
                    };
                    if let Some(prev) = order_signed
                        && prev != var_signed
                    {
                        return Ok(None);
                    }
                    order_signed = Some(var_signed);

                    // Compute bound in shifted unsigned coordinates `0..=full_w`.
                    let (bound_lo, bound_hi) = if !var_signed {
                        if cmp_signed && (k & (1u64 << (cmp_w - 1))) != 0 {
                            // `zext(u)` is non-negative, `k` is negative.
                            if var_on_left {
                                // zext(u) <= neg or < neg: impossible.
                                (1u64, 0u64)
                            } else {
                                // neg <= zext(u) or < zext(u): tautology.
                                (0u64, full_w)
                            }
                        } else if var_on_left {
                            // u <= k  or  u < k
                            if is_strict {
                                if k == 0 {
                                    (1, 0)
                                } else {
                                    (0, (k - 1).min(full_w))
                                }
                            } else {
                                (0, k.min(full_w))
                            }
                        } else {
                            // k <= u  or  k < u
                            if is_strict {
                                match k.checked_add(1) {
                                    Some(v) if v <= full_w => (v, full_w),
                                    _ => (1, 0),
                                }
                            } else if k <= full_w {
                                (k, full_w)
                            } else {
                                (1, 0)
                            }
                        }
                    } else {
                        // Signed comparison on signed `width`-bit variable.
                        let ks = signed_i128(k, cmp_w);
                        let min_s = -(1i128 << (width - 1));
                        let max_s = (1i128 << (width - 1)) - 1;
                        if var_on_left {
                            // u <= ks  or  u < ks
                            let hi_s = ks - i128::from(is_strict);
                            if hi_s < min_s {
                                (1, 0)
                            } else {
                                (0, signed_to_shifted(hi_s.min(max_s), width))
                            }
                        } else {
                            // ks <= u  or  ks < u
                            let lo_s = ks + i128::from(is_strict);
                            if lo_s > max_s {
                                (1, 0)
                            } else {
                                (signed_to_shifted(lo_s.max(min_s), width), full_w)
                            }
                        }
                    };
                    if bound_lo > bound_hi {
                        unsat = true;
                    } else {
                        orig_lo[u] = orig_lo[u].max(bound_lo);
                        orig_hi[u] = orig_hi[u].min(bound_hi);
                        if orig_lo[u] > orig_hi[u] {
                            unsat = true;
                        }
                    }
                }
                (None, None) => return Ok(None),
            }
        }

        if !has_edge {
            return Ok(None);
        }
        let sign = if order_signed.unwrap_or(false) {
            1u64 << (width - 1)
        } else {
            0
        };
        let empty_unsat = || Self {
            width,
            sign,
            lo: 0,
            domain: 0,
            groups: Vec::new(),
            full_mask: 0,
            k_max: 0,
            ideals: Vec::new(),
            transitions: Vec::new(),
            dp: Vec::new(),
            binom: Vec::new(),
            k_blocks: Vec::new(),
            nodes: 0,
            words: 0,
            total: BigUint::ZERO,
        };
        if unsat {
            return Ok(Some(empty_unsat()));
        }

        // Transitive closure of weak edges (n <= 64).
        let mut reach = weak.clone();
        for k in 0..n {
            b.tick(n as u64)?;
            let bit_k = 1u64 << k;
            let rk = reach[k];
            for r in &mut reach {
                if *r & bit_k != 0 {
                    *r |= rk;
                }
            }
        }
        // Any strict edge inside a cycle makes the system UNSAT.
        for (u, &strict_u) in strict.iter().enumerate() {
            let mut s = strict_u;
            while s != 0 {
                let v = s.trailing_zeros() as usize;
                s &= s - 1;
                if u == v || (reach[v] & (1u64 << u)) != 0 {
                    return Ok(Some(empty_unsat()));
                }
            }
        }

        // Collapse weak SCCs into supernodes.
        let mut comp = vec![usize::MAX; n];
        let mut groups: Vec<Vec<String>> = Vec::new();
        let mut scc_lo = Vec::new();
        let mut scc_hi = Vec::new();
        for i in 0..n {
            if comp[i] != usize::MAX {
                continue;
            }
            let id = groups.len();
            let mut members = Vec::new();
            let mut lo = 0u64;
            let mut hi = full_w;
            for j in i..n {
                if j == i || ((reach[i] & (1u64 << j)) != 0 && (reach[j] & (1u64 << i)) != 0) {
                    comp[j] = id;
                    members.push(inputs[j].name.clone());
                    lo = lo.max(orig_lo[j]);
                    hi = hi.min(orig_hi[j]);
                }
            }
            if lo > hi {
                return Ok(Some(empty_unsat()));
            }
            groups.push(members);
            scc_lo.push(lo);
            scc_hi.push(hi);
        }
        let m = groups.len();
        let mut succ_weak = vec![0u64; m];
        let mut succ_strict = vec![0u64; m];
        let mut pred_weak = vec![0u64; m];
        let mut pred_strict = vec![0u64; m];
        for u in 0..n {
            let cu = comp[u];
            let mut w = weak[u];
            while w != 0 {
                let v = w.trailing_zeros() as usize;
                w &= w - 1;
                let cv = comp[v];
                if cu != cv {
                    succ_weak[cu] |= 1u64 << cv;
                    pred_weak[cv] |= 1u64 << cu;
                    if (strict[u] & (1u64 << v)) != 0 {
                        succ_strict[cu] |= 1u64 << cv;
                        pred_strict[cv] |= 1u64 << cu;
                    }
                }
            }
        }

        // Topological sort of collapsed DAG.
        let mut indeg = vec![0u32; m];
        let mut queue = VecDeque::new();
        for v in 0..m {
            indeg[v] = pred_weak[v].count_ones();
            if indeg[v] == 0 {
                queue.push_back(v);
            }
        }
        let mut topo = Vec::with_capacity(m);
        while let Some(u) = queue.pop_front() {
            topo.push(u);
            let mut s = succ_weak[u];
            while s != 0 {
                let v = s.trailing_zeros() as usize;
                s &= s - 1;
                indeg[v] -= 1;
                if indeg[v] == 0 {
                    queue.push_back(v);
                }
            }
        }
        debug_assert_eq!(topo.len(), m);

        // Propagate tight individual bounds along the DAG.
        let mut prop_lo = scc_lo.clone();
        let mut prop_hi = scc_hi.clone();
        for &u in &topo {
            let mut s = succ_weak[u];
            while s != 0 {
                let v = s.trailing_zeros() as usize;
                s &= s - 1;
                let is_s = (succ_strict[u] & (1u64 << v)) != 0;
                let next_lo = if is_s {
                    match prop_lo[u].checked_add(1) {
                        Some(x) if x <= full_w => x,
                        _ => return Ok(Some(empty_unsat())),
                    }
                } else {
                    prop_lo[u]
                };
                prop_lo[v] = prop_lo[v].max(next_lo);
            }
        }
        for &v in topo.iter().rev() {
            let mut p = pred_weak[v];
            while p != 0 {
                let u = p.trailing_zeros() as usize;
                p &= p - 1;
                let is_s = (pred_strict[v] & (1u64 << u)) != 0;
                let next_hi = if is_s {
                    match prop_hi[v].checked_sub(1) {
                        Some(x) => x,
                        None => return Ok(Some(empty_unsat())),
                    }
                } else {
                    prop_hi[v]
                };
                prop_hi[u] = prop_hi[u].min(next_hi);
            }
        }
        for u in 0..m {
            if prop_lo[u] > prop_hi[u] {
                return Ok(Some(empty_unsat()));
            }
        }

        // Verify exact equivalence with a single shared interval `[lo_global, hi_global]`:
        // Check that `lo_global + strict_depth[u] >= scc_lo[u]` and
        // `hi_global - strict_height[u] <= scc_hi[u]` for every node `u`.
        let lo_global = *prop_lo.iter().min().unwrap();
        let hi_global = *prop_hi.iter().max().unwrap();
        let mut strict_depth = vec![0u64; m];
        for &u in &topo {
            let mut s = succ_weak[u];
            while s != 0 {
                let v = s.trailing_zeros() as usize;
                s &= s - 1;
                let step = u64::from((succ_strict[u] & (1u64 << v)) != 0);
                strict_depth[v] = strict_depth[v].max(strict_depth[u] + step);
            }
        }
        let mut strict_height = vec![0u64; m];
        for &v in topo.iter().rev() {
            let mut p = pred_weak[v];
            while p != 0 {
                let u = p.trailing_zeros() as usize;
                p &= p - 1;
                let step = u64::from((pred_strict[v] & (1u64 << u)) != 0);
                strict_height[u] = strict_height[u].max(strict_height[v] + step);
            }
        }
        for u in 0..m {
            let implied_lo = lo_global.saturating_add(strict_depth[u]);
            let implied_hi = hi_global.saturating_sub(strict_height[u]);
            if scc_lo[u] > implied_lo || implied_hi > scc_hi[u] {
                return Ok(None);
            }
        }

        // Enumerate order ideals of the collapsed DAG via BFS.
        let full_mask = mask(m as u32);
        let mut ideals = vec![0u64];
        let mut ideal_index = HashMap::from([(0u64, 0usize)]);
        let mut head = 0usize;
        while head < ideals.len() {
            let cur = ideals[head];
            head += 1;
            b.tick(m as u64)?;
            let mut rem = full_mask & !cur;
            while rem != 0 {
                let v = rem.trailing_zeros() as usize;
                rem &= rem - 1;
                if (pred_weak[v] & cur) == pred_weak[v] {
                    let next = cur | (1u64 << v);
                    if let std::collections::hash_map::Entry::Vacant(e) = ideal_index.entry(next) {
                        if ideals.len() >= MAX_IDEALS || ideals.len() >= b.limits.max_terms {
                            return Ok(None);
                        }
                        let idx = ideals.len();
                        e.insert(idx);
                        ideals.push(next);
                    }
                }
            }
        }
        // Sort ideals by increasing popcount so every transition goes to a larger index.
        ideals.sort_unstable_by_key(|&mask| (mask.count_ones(), mask));
        ideal_index.clear();
        for (idx, &imask) in ideals.iter().enumerate() {
            ideal_index.insert(imask, idx);
        }

        // For each ideal `I`, enumerate all valid next ideals `I' = I U A` where
        // `A` is nonempty, `I'` is an ideal, and every `v in A` has `pred_strict[v] <= I`.
        let num_ideals = ideals.len();
        let mut transitions = vec![Vec::new(); num_ideals];
        let mut total_transitions = 0usize;
        for (idx, &cur) in ideals.iter().enumerate() {
            if cur == full_mask {
                continue;
            }
            let mut local_queue = VecDeque::from([cur]);
            let mut local_seen = HashSet::from([cur]);
            let mut nexts = Vec::new();
            while let Some(state) = local_queue.pop_front() {
                b.tick(m as u64)?;
                let mut rem = full_mask & !state;
                while rem != 0 {
                    let v = rem.trailing_zeros() as usize;
                    rem &= rem - 1;
                    if (pred_weak[v] & state) == pred_weak[v]
                        && (pred_strict[v] & cur) == pred_strict[v]
                    {
                        let next = state | (1u64 << v);
                        if local_seen.insert(next) {
                            total_transitions += 1;
                            if total_transitions > MAX_TRANSITIONS
                                || total_transitions > b.limits.max_terms
                            {
                                return Ok(None);
                            }
                            nexts.push(ideal_index[&next]);
                            local_queue.push_back(next);
                        }
                    }
                }
            }
            nexts.sort_unstable();
            transitions[idx] = nexts;
        }

        let domain = u128::from(hi_global) - u128::from(lo_global) + 1;
        let k_max = m.min(domain.min(m as u128) as usize);
        let nodes = num_ideals
            .saturating_mul(k_max + 1)
            .saturating_add(total_transitions);
        if nodes > b.limits.max_terms {
            return Ok(None);
        }

        // Bottom-up DP over the order-ideal DAG.
        let mut dp = vec![vec![BigUint::ZERO; k_max + 1]; num_ideals];
        dp[num_ideals - 1][0] = BigUint::from(1u8);
        let mut words = 1usize;
        for idx in (0..num_ideals - 1).rev() {
            let mut row = vec![BigUint::ZERO; k_max + 1];
            for &next_idx in &transitions[idx] {
                b.tick(k_max as u64 + 1)?;
                for s in 1..=k_max {
                    if dp[next_idx][s - 1] != BigUint::ZERO {
                        row[s] += &dp[next_idx][s - 1];
                    }
                }
            }
            for cell in &row {
                words += cell.bits().div_ceil(64) as usize;
            }
            if words > b.limits.max_clauses {
                return Ok(None);
            }
            dp[idx] = row;
        }

        let mut binom = Vec::with_capacity(k_max + 1);
        let mut cur_binom = BigUint::from(1u8);
        binom.push(cur_binom.clone());
        for k in 1..=k_max {
            b.tick(1 + cur_binom.bits().div_ceil(64))?;
            cur_binom *= domain - (k - 1) as u128;
            cur_binom /= k as u64;
            words += cur_binom.bits().div_ceil(64) as usize;
            binom.push(cur_binom.clone());
        }

        let mut k_blocks = Vec::with_capacity(k_max + 1);
        k_blocks.push(BigUint::ZERO);
        let mut total = BigUint::ZERO;
        for k in 1..=k_max {
            let block = &dp[0][k] * &binom[k];
            b.tick(1 + block.bits().div_ceil(64))?;
            words += block.bits().div_ceil(64) as usize;
            total += &block;
            k_blocks.push(block);
        }
        words += total.bits().div_ceil(64) as usize;
        if words > b.limits.max_clauses {
            return Err("uniform count storage limit exceeded".into());
        }

        Ok(Some(Self {
            width,
            sign,
            lo: lo_global,
            domain,
            groups,
            full_mask,
            k_max,
            ideals,
            transitions,
            dp,
            binom,
            k_blocks,
            nodes,
            words,
            total,
        }))
    }

    pub(super) fn storage(&self) -> (usize, usize) {
        (self.nodes, self.words)
    }

    pub(super) fn unrank(&self, rank: &BigUint) -> BTreeMap<String, Scalar> {
        debug_assert!(rank < &self.total);
        let mut rem = rank.clone();
        let mut chosen_k = 0usize;
        for (k, block) in self
            .k_blocks
            .iter()
            .enumerate()
            .take(self.k_max + 1)
            .skip(1)
        {
            if rem < *block {
                chosen_k = k;
                break;
            }
            rem -= block;
        }
        debug_assert!(chosen_k >= 1);
        let mut part_rank = &rem / &self.binom[chosen_k];
        let set_rank = &rem % &self.binom[chosen_k];

        let mut cur_idx = 0usize;
        let mut classes = Vec::with_capacity(chosen_k);
        for rem_steps in (1..=chosen_k).rev() {
            let cur_mask = self.ideals[cur_idx];
            let mut chosen_next = None;
            for &next_idx in &self.transitions[cur_idx] {
                let ways = &self.dp[next_idx][rem_steps - 1];
                if part_rank < *ways {
                    chosen_next = Some(next_idx);
                    break;
                }
                part_rank -= ways;
            }
            let next_idx = chosen_next.expect("order partition rank in range");
            classes.push(self.ideals[next_idx] ^ cur_mask);
            cur_idx = next_idx;
        }
        debug_assert_eq!(self.ideals[cur_idx], self.full_mask);

        let subset = unrank_k_subset(self.domain, chosen_k, set_rank);
        let mut model = BTreeMap::new();
        for (mut class_mask, offset) in classes.into_iter().zip(subset) {
            let shifted = (u128::from(self.lo) + offset) as u64;
            let value = shifted ^ self.sign;
            while class_mask != 0 {
                let node = class_mask.trailing_zeros() as usize;
                class_mask &= class_mask - 1;
                for name in &self.groups[node] {
                    model.insert(
                        name.clone(),
                        Scalar::Bv {
                            width: self.width,
                            value,
                        },
                    );
                }
            }
        }
        model
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{and, bv, eq, ite, node, not, var};

    fn sv(p: Term) -> Term {
        not(eq(ite(p, bv(1, 1), bv(1, 0)), bv(1, 0)))
    }

    fn cmp(op: &str, a: Term, b: Term) -> Term {
        node(Sort::Bool, op, vec![a, b])
    }

    fn zext(from: u32, to: u32, t: &Term) -> Term {
        node(
            Sort::Bv(to),
            format!("(_ zero_extend {})", to - from),
            vec![t.clone()],
        )
    }

    #[test]
    fn mixed_strict_and_weak_poset_matches_exhaustive_ranks() {
        // 4 variables in [2, 6]: x0 < x1, x1 <= x2, x0 <= x3, x3 < x2
        let xs: Vec<_> = (0..4).map(|i| var(format!("x{i}"), Sort::Bv(4))).collect();
        let formula = [
            sv(cmp("bvule", bv(4, 2), xs[0].clone())),
            sv(cmp("bvule", xs[2].clone(), bv(4, 6))),
            sv(cmp("bvult", xs[0].clone(), xs[1].clone())),
            sv(cmp("bvule", xs[1].clone(), xs[2].clone())),
            sv(cmp("bvule", xs[0].clone(), xs[3].clone())),
            sv(cmp("bvult", xs[3].clone(), xs[2].clone())),
        ]
        .into_iter()
        .reduce(and)
        .unwrap();
        let env: Env = xs
            .iter()
            .enumerate()
            .map(|(i, t)| (format!("x{i}"), t.clone()))
            .collect();
        let mut expected = HashSet::new();
        for a in 2..=6u64 {
            for b in (a + 1)..=6 {
                for c in b..=6 {
                    for d in a..c {
                        expected.insert([a, b, c, d]);
                    }
                }
            }
        }
        let sampler = UniformSampler::new(&formula, &env, Limits::default()).unwrap();
        assert!(matches!(sampler.plan.as_ref(), Plan::Order(_)));
        assert_eq!(sampler.count(), &BigUint::from(expected.len()));
        let mut seen = HashSet::new();
        for rank in 0..expected.len() {
            let m = sampler.model_at(&rank.into()).unwrap();
            assert!(m.original_formula_validated);
            let tuple = [0, 1, 2, 3].map(|i| m.context_values[&format!("x{i}")].word());
            assert!(expected.contains(&tuple));
            assert!(seen.insert(tuple));
        }
    }

    #[test]
    fn strict_chain_16_and_3x3_grid_16b_match_exact_combinatorial_counts() {
        // 16-element strict chain < 1000
        let arr: Vec<_> = (0..16)
            .map(|i| var(format!("l{i:02}"), Sort::Bv(16)))
            .collect();
        let mut terms: Vec<_> = arr
            .iter()
            .map(|v| sv(cmp("bvult", zext(16, 32, v), bv(32, 1000))))
            .collect();
        for i in 0..15 {
            terms.push(sv(cmp("bvult", arr[i].clone(), arr[i + 1].clone())));
        }
        let formula = terms.into_iter().reduce(and).unwrap();
        let env: Env = arr
            .iter()
            .enumerate()
            .map(|(i, t)| (format!("l{i:02}"), t.clone()))
            .collect();
        let sampler = UniformSampler::new(&formula, &env, Limits::default()).unwrap();
        assert!(matches!(sampler.plan.as_ref(), Plan::Order(_)));
        assert_eq!(sampler.count(), &binom_u128(1000, 16));
        for rank in [
            BigUint::ZERO,
            sampler.count() >> 1usize,
            sampler.count() - 1u8,
        ] {
            let m = sampler.model_at(&rank).unwrap();
            assert!(m.original_formula_validated);
        }

        // 3x3 strict grid < 1000
        let g: Vec<_> = (0..9).map(|i| var(format!("x{i}"), Sort::Bv(16))).collect();
        let grid_formula = [
            sv(cmp("bvult", g[8].clone(), bv(16, 1000))),
            sv(cmp("bvult", g[0].clone(), g[1].clone())),
            sv(cmp("bvult", g[1].clone(), g[2].clone())),
            sv(cmp("bvult", g[3].clone(), g[4].clone())),
            sv(cmp("bvult", g[4].clone(), g[5].clone())),
            sv(cmp("bvult", g[6].clone(), g[7].clone())),
            sv(cmp("bvult", g[7].clone(), g[8].clone())),
            sv(cmp("bvult", g[0].clone(), g[3].clone())),
            sv(cmp("bvult", g[3].clone(), g[6].clone())),
            sv(cmp("bvult", g[1].clone(), g[4].clone())),
            sv(cmp("bvult", g[4].clone(), g[7].clone())),
            sv(cmp("bvult", g[2].clone(), g[5].clone())),
            sv(cmp("bvult", g[5].clone(), g[8].clone())),
        ]
        .into_iter()
        .reduce(and)
        .unwrap();
        let grid_env: Env = g
            .iter()
            .enumerate()
            .map(|(i, t)| (format!("x{i}"), t.clone()))
            .collect();
        let grid_sampler =
            UniformSampler::new(&grid_formula, &grid_env, Limits::default()).unwrap();
        assert!(matches!(grid_sampler.plan.as_ref(), Plan::Order(_)));
        assert_eq!(
            grid_sampler.count(),
            &"113673311749833376241700".parse::<BigUint>().unwrap()
        );
        for rank in [
            BigUint::ZERO,
            BigUint::from(123_456_789u64),
            grid_sampler.count() - 1u8,
        ] {
            let m = grid_sampler.model_at(&rank).unwrap();
            assert!(m.original_formula_validated);
        }
    }

    #[test]
    fn signed_bounds_weak_scc_strict_cycle_and_asymmetric_bounds_behave_soundly() {
        // Signed 3-bit values in [-3, 2]: a < b <= c
        let [a, b, c] = ["a", "b", "c"].map(|n| var(n.into(), Sort::Bv(3)));
        let signed_formula = [
            cmp("bvsle", bv(3, (-3i8 as u8) as u64), a.clone()),
            cmp("bvsle", c.clone(), bv(3, 2)),
            cmp("bvslt", a.clone(), b.clone()),
            cmp("bvsle", b.clone(), c.clone()),
        ]
        .into_iter()
        .reduce(and)
        .unwrap();
        let env = Env::from([
            ("a".into(), a.clone()),
            ("b".into(), b.clone()),
            ("c".into(), c.clone()),
        ]);
        let mut expected = HashSet::new();
        for va in -3i8..=2 {
            for vb in (va + 1)..=2 {
                for vc in vb..=2 {
                    expected.insert((va & 7, vb & 7, vc & 7));
                }
            }
        }
        let sampler = UniformSampler::new(&signed_formula, &env, Limits::default()).unwrap();
        assert!(matches!(sampler.plan.as_ref(), Plan::Order(_)));
        assert_eq!(sampler.count(), &BigUint::from(expected.len()));
        let mut seen = HashSet::new();
        for rank in 0..expected.len() {
            let m = sampler.model_at(&rank.into()).unwrap();
            assert!(m.original_formula_validated);
            let t = (
                m.context_values["a"].word() as i8,
                m.context_values["b"].word() as i8,
                m.context_values["c"].word() as i8,
            );
            assert!(expected.contains(&t));
            assert!(seen.insert(t));
        }

        // Weak SCC: a <= b && b <= a && a < 5 => 5 models
        let scc_formula = [
            cmp("bvule", a.clone(), b.clone()),
            cmp("bvule", b.clone(), a.clone()),
            cmp("bvult", a.clone(), bv(3, 5)),
        ]
        .into_iter()
        .reduce(and)
        .unwrap();
        let env2 = Env::from([("a".into(), a.clone()), ("b".into(), b.clone())]);
        let scc_sampler = UniformSampler::new(&scc_formula, &env2, Limits::default()).unwrap();
        assert!(matches!(scc_sampler.plan.as_ref(), Plan::Order(_)));
        assert_eq!(scc_sampler.count(), &BigUint::from(5u8));
        for rank in 0..5u8 {
            let m = scc_sampler.model_at(&rank.into()).unwrap();
            assert!(m.original_formula_validated);
            assert_eq!(m.context_values["a"], m.context_values["b"]);
        }

        // Strict cycle: a < b && b <= a => UNSAT
        let cycle = and(
            cmp("bvult", a.clone(), b.clone()),
            cmp("bvule", b.clone(), a.clone()),
        );
        let cyc_sampler = UniformSampler::new(&cycle, &env2, Limits::default()).unwrap();
        assert!(matches!(cyc_sampler.plan.as_ref(), Plan::Order(_)));
        assert_eq!(cyc_sampler.count(), &BigUint::ZERO);

        // Asymmetric intermediate bound `a < 2` with `a < b < 6` MUST decline Order and still count accurately.
        let asym = [
            cmp("bvult", a.clone(), b.clone()),
            cmp("bvult", a.clone(), bv(3, 2)),
            cmp("bvult", b.clone(), bv(3, 6)),
        ]
        .into_iter()
        .reduce(and)
        .unwrap();
        let asym_sampler = UniformSampler::new(&asym, &env2, Limits::default()).unwrap();
        assert!(!matches!(asym_sampler.plan.as_ref(), Plan::Order(_)));
        // a=0: b in 1..6 (5), a=1: b in 2..6 (4) => 9
        assert_eq!(asym_sampler.count(), &BigUint::from(9u8));

        // Full 64-bit unsigned pair `x < y` => C(2^64, 2)
        let x64 = var("x".into(), Sort::Bv(64));
        let y64 = var("y".into(), Sort::Bv(64));
        let full64 = cmp("bvult", x64.clone(), y64.clone());
        let env64 = Env::from([("x".into(), x64), ("y".into(), y64)]);
        let s64 = UniformSampler::new(&full64, &env64, Limits::default()).unwrap();
        assert!(matches!(s64.plan.as_ref(), Plan::Order(_)));
        assert_eq!(s64.count(), &binom_u128(1u128 << 64, 2));
        for rank in [BigUint::ZERO, s64.count() - 1u8] {
            let m = s64.model_at(&rank).unwrap();
            assert!(m.original_formula_validated);
            assert!(m.context_values["x"].word() < m.context_values["y"].word());
        }
    }
}
