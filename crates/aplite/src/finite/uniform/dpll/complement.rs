//! Total-circuit detection and complement counting for projected CNFs.
//!
//! Two exact sound reductions for projected circuit assertions:
//! 1. **BCE-total with implied hidden assertions**: If dropping hidden unit
//!    clauses `U` leaves a base formula `F_base` that is 100% BCE-reducible on
//!    hidden variables (proving every projected tuple has a witness in `F_base`),
//!    AND CDCL proves `F_base & (!u)` is UNSAT for every `u in U`, then ALL
//!    `2^|P|` projected tuples are valid and reverse-BCE reconstructs a witness!
//! 2. **Deterministic feed-forward circuit + complement Decision-DNNF**:
//!    If `F_base` defines every hidden variable uniquely as a total gate of `P`
//!    and a single hidden unit `u` is asserted, then `F_base & [!u]` defines the
//!    exact complement set of projected tuples. Compiling `F_base & [!u]` often
//!    collapses by unit propagation; exact Decision-DNNF complement unranking
//!    recovers every valid projected tuple and reverse-BCE recovers the unique
//!    hidden witness.
use super::cdcl::{
    CdclPlan, CompPlan, DNode, DNodeKind, compile_all_visible_rankable, compile_component,
    compute_scopes, split_initial_components,
};
use super::preprocess::{CLit, UndoStep, lit_neg, lit_pos, lit_var, mk_lit};
use super::*;

/// Exact O(1)-jump swap-bijection complement unranker over a deterministic circuit.
///
/// When `S = M_P(F_base & [neg_target])` has `2 * |S| <= 2^|P|` and every hidden
/// variable in `S`'s simplified formula is uniquely determined by `P`, compiling `S`
/// with all variables visible unlocks `local::Tree` / `separate::Tables` / hidden-gate
/// branching. Using `rank_S(x)`, the cycle-walking bijection `x -> (N - M) + rank_S(x)`
/// maps `[0, N - M)` bijectively onto `{0,1}^P \ S` (and terminates in at most 1 step
/// whenever `forced_vis` is non-empty by placing `forced_vis[0]` at the MSB!).
struct SwapComplement {
    vis_order: Vec<usize>,
    msb_flip: bool,
    neg_clauses: Vec<Vec<CLit>>,
    forced_vis: Vec<CLit>,
    free_vis: Vec<usize>,
    comp_plans: Vec<CompPlan>,
    pos_total: BigUint,
}

impl SwapComplement {
    fn decode_visible(&self, x_int: &BigUint, bits: &mut [bool]) {
        let k = self.vis_order.len();
        for (i, &v) in self.vis_order.iter().enumerate() {
            let mut val = x_int.bit(i as u64);
            if i + 1 == k && self.msb_flip {
                val = !val;
            }
            bits[v] = val;
        }
    }

    fn rank_s(&self, x_int: &BigUint, bits: &mut [bool], undo: &[UndoStep]) -> Option<BigUint> {
        self.decode_visible(x_int, bits);
        for &l in &self.forced_vis {
            if bits[lit_var(l)] != lit_pos(l) {
                return None;
            }
        }
        for step in undo.iter().rev() {
            step.restore(bits);
        }
        if !self
            .neg_clauses
            .iter()
            .all(|c| c.iter().any(|&l| bits[lit_var(l)] == lit_pos(l)))
        {
            return None;
        }
        let mut r = BigUint::ZERO;
        for comp in self.comp_plans.iter().rev() {
            let cr = comp.rank_pos(bits)?;
            r *= &comp.total;
            r += cr;
        }
        r <<= self.free_vis.len();
        for (i, &v) in self.free_vis.iter().enumerate() {
            if bits[v] {
                r.set_bit(i as u64, true);
            }
        }
        Some(r)
    }

    fn unrank(&self, rank: &BigUint, bits: &mut [bool], undo: &[UndoStep]) {
        let mut x = rank.clone();
        if self.pos_total < (BigUint::from(1u8) << self.vis_order.len()) {
            while let Some(j) = self.rank_s(&x, bits, undo) {
                x = &self.pos_total + j;
            }
        }
        self.decode_visible(&x, bits);
        for step in undo.iter().rev() {
            step.restore(bits);
        }
    }
}

pub(super) struct TotalCircuit {
    num_orig: usize,
    visible: Vec<usize>,
    undo: Vec<UndoStep>,
    /// Optional clause base used for BCP + CDCL witness completion when totality
    /// was certified via sound BVE+CCE rather than pure BCE.
    fallback_clauses: Vec<Vec<CLit>>,
    neg_plan: Option<Box<CdclPlan>>,
    swap_comp: Option<Box<SwapComplement>>,
    /// Optional disjoint positive branch (used by Deterministic Bridge / Gate Splitting).
    split_pos: Option<Box<CdclPlan>>,
    pub(super) total: BigUint,
    pub(super) nodes: usize,
    pub(super) words: usize,
}

impl TotalCircuit {
    pub(super) fn unrank(&self, rank: &BigUint, bits: &mut [bool]) {
        debug_assert_eq!(bits.len(), self.num_orig);
        if let Some(ref sc) = self.swap_comp {
            if let Some(ref pos) = self.split_pos
                && rank >= &sc.pos_total
            {
                pos.unrank(&(rank - &sc.pos_total), bits);
                return;
            }
            sc.unrank(rank, bits, &self.undo);
            if self.undo.is_empty() && !self.fallback_clauses.is_empty() {
                complete_witness_clits(self.num_orig, &self.visible, &self.fallback_clauses, bits);
            }
            return;
        }
        if let Some(ref neg) = self.neg_plan {
            if let Some(ref pos) = self.split_pos
                && rank >= &neg.total
            {
                pos.unrank(&(rank - &neg.total), bits);
                return;
            }
            neg.unrank(rank, bits);
        } else {
            for (i, &v) in self.visible.iter().enumerate() {
                bits[v] = rank.bit(i as u64);
            }
        }
        if !self.undo.is_empty() {
            for step in self.undo.iter().rev() {
                step.restore(bits);
            }
        } else if !self.fallback_clauses.is_empty() {
            complete_witness_clits(self.num_orig, &self.visible, &self.fallback_clauses, bits);
        }
    }
}

/// Complete hidden witness bits from `clauses` after all `visible` bits have been set.
fn complete_witness_clits(n: usize, visible: &[usize], clauses: &[Vec<CLit>], bits: &mut [bool]) {
    let mut vals = vec![0i8; n];
    let mut is_vis = vec![false; n];
    let mut queue = Vec::with_capacity(n);
    for &v in visible {
        is_vis[v] = true;
        vals[v] = if bits[v] { 1 } else { -1 };
        queue.push(v);
    }
    let mut occ = vec![Vec::<usize>::new(); n];
    for (ci, row) in clauses.iter().enumerate() {
        for &l in row {
            occ[lit_var(l)].push(ci);
        }
    }
    let mut sat = vec![false; clauses.len()];
    for (ci, row) in clauses.iter().enumerate() {
        let mut un = 0usize;
        let mut last = 0u32;
        for &l in row {
            let lv = vals[lit_var(l)] * if lit_pos(l) { 1 } else { -1 };
            if lv > 0 {
                sat[ci] = true;
                break;
            }
            if lv == 0 {
                un += 1;
                last = l;
            }
        }
        if !sat[ci] && un == 1 {
            let v = lit_var(last);
            if vals[v] == 0 {
                vals[v] = if lit_pos(last) { 1 } else { -1 };
                queue.push(v);
            }
        }
    }
    let mut qhead = visible.len();
    while qhead < queue.len() {
        let u = queue[qhead];
        qhead += 1;
        for &ci in &occ[u] {
            if sat[ci] {
                continue;
            }
            let row = &clauses[ci];
            let mut now_sat = false;
            let mut un = 0usize;
            let mut last = 0u32;
            for &l in row {
                let lv = vals[lit_var(l)] * if lit_pos(l) { 1 } else { -1 };
                if lv > 0 {
                    now_sat = true;
                    break;
                }
                if lv == 0 {
                    un += 1;
                    last = l;
                }
            }
            if now_sat {
                sat[ci] = true;
            } else if un == 1 {
                let v = lit_var(last);
                if vals[v] == 0 {
                    vals[v] = if lit_pos(last) { 1 } else { -1 };
                    queue.push(v);
                }
            }
        }
    }
    let mut unresolved = Vec::new();
    for (ci, row) in clauses.iter().enumerate() {
        if sat[ci] {
            continue;
        }
        let mut is_sat = false;
        let mut rem = Vec::new();
        for &l in row {
            let lv = vals[lit_var(l)] * if lit_pos(l) { 1 } else { -1 };
            if lv > 0 {
                is_sat = true;
                break;
            }
            if lv == 0 {
                rem.push(l);
            }
        }
        if !is_sat && !rem.is_empty() {
            unresolved.push(rem);
        }
    }
    if !unresolved.is_empty() {
        let mut rem_vars = Vec::new();
        let mut map = vec![0usize; n];
        for row in &unresolved {
            for &l in row {
                let v = lit_var(l);
                if map[v] == 0 {
                    rem_vars.push(v);
                    map[v] = rem_vars.len() + 1;
                }
            }
        }
        let mut sat_clauses = Vec::with_capacity(unresolved.len() + 1);
        sat_clauses.push(vec![TRUE]);
        for row in unresolved {
            sat_clauses.push(
                row.into_iter()
                    .map(|l| {
                        let lit = map[lit_var(l)] as Lit;
                        if lit_pos(l) { lit } else { -lit }
                    })
                    .collect(),
            );
        }
        let mut solver = Sat::new(rem_vars.len() + 1, sat_clauses);
        let mut b = Budget {
            limits: Limits {
                timeout_ms: u64::MAX,
                max_work: u64::MAX,
                max_clauses: usize::MAX,
                ..Limits::default()
            },
            start: Instant::now(),
            work: 0,
            time_check_in: 0,
        };
        let verdict = solver
            .run_slice(&mut b, u64::MAX)
            .expect("total-circuit witness CDCL failed");
        debug_assert_eq!(verdict, Search::Complete(Verdict::Sat));
        for (i, &orig) in rem_vars.iter().enumerate() {
            vals[orig] = if solver.values[i + 2] > 0 { 1 } else { -1 };
        }
    }
    for v in 0..n {
        if !is_vis[v] {
            bits[v] = vals[v] > 0;
        }
    }
}

/// Check if `base_clauses` is 100% BCE-reducible on hidden literals (returns undo stack if so).
fn full_hidden_bce(
    n: usize,
    base_clauses: &[Vec<CLit>],
    is_projected: &[bool],
    b: &mut Budget,
) -> Res<Option<(Vec<UndoStep>, usize)>> {
    let m = base_clauses.len();
    let mut occ = vec![Vec::<usize>::new(); 2 * n];
    let mut queue = Vec::new();
    let mut words = n.div_ceil(64) + 3 * m;
    for (id, c) in base_clauses.iter().enumerate() {
        b.tick(1 + c.len() as u64)?;
        words += c.len();
        if words > b.limits.max_clauses || c.iter().all(|&l| is_projected[lit_var(l)]) {
            return Ok(None);
        }
        for &l in c {
            occ[l as usize].push(id);
            if !is_projected[lit_var(l)] {
                queue.push((id, l, 0usize));
            }
        }
    }
    let mut watched = vec![Vec::<(usize, CLit, usize)>::new(); m];
    let mut deleted = vec![false; m];
    let mut undo = Vec::with_capacity(m);
    let stop = b.work + (b.limits.max_work - b.work) / 8;

    'candidate: while let Some((id, lit, next)) = queue.pop() {
        if b.work >= stop {
            return Ok(None);
        }
        b.tick(1)?;
        if deleted[id] {
            continue;
        }
        let opp = &occ[lit_neg(lit) as usize];
        let row = &base_clauses[id];
        for (k, &other) in opp.iter().enumerate().skip(next) {
            b.tick(1)?;
            if deleted[other] {
                continue;
            }
            let other_row = &base_clauses[other];
            b.tick((other_row.len().min(row.len()) + 1) as u64)?;
            let mut taut = false;
            let (mut a, mut c) = (0usize, 0usize);
            while a < row.len() && c < other_row.len() {
                let la = row[a];
                let lc = other_row[c];
                let va = lit_var(la);
                let vc = lit_var(lc);
                if va == vc {
                    if la != lit && (la ^ lc) == 1 {
                        taut = true;
                        break;
                    }
                    a += 1;
                    c += 1;
                } else if va < vc {
                    a += 1;
                } else {
                    c += 1;
                }
            }
            if !taut {
                watched[other].push((id, lit, k + 1));
                continue 'candidate;
            }
        }
        deleted[id] = true;
        undo.push(UndoStep::BceClause {
            blocking: lit,
            clause: row.clone().into_boxed_slice(),
        });
        queue.append(&mut watched[id]);
    }
    if undo.len() != m {
        return Ok(None);
    }
    Ok(Some((undo, words)))
}

/// Discover the subset of variables deterministically defined as total feed-forward
/// gates from `known_init` inside `base_clauses`. Every variable marked `true` in the
/// returned mask is uniquely determined by `known_init` using ONLY clauses wholly
/// within the discovered deterministic subset.
pub(super) fn forward_det_vars(
    base_clauses: &[Vec<CLit>],
    known_init: &[bool],
    b: &mut Budget,
) -> Res<Vec<bool>> {
    let mut known = known_init.to_vec();
    let mut bin_set = HashSet::<(CLit, CLit)>::new();
    for c in base_clauses {
        if c.len() == 2 {
            bin_set.insert((c[0], c[1]));
            bin_set.insert((c[1], c[0]));
        }
    }
    let mut pending: Vec<usize> = (0..base_clauses.len()).collect();
    let stop = b.work + (b.limits.max_work - b.work) / 16;
    while !pending.is_empty() && b.work < stop {
        b.tick(1 + pending.len() as u64)?;
        let mut cands = HashMap::<usize, Vec<usize>>::new();
        let mut next = Vec::new();
        for cid in pending {
            let c = &base_clauses[cid];
            let mut unk = None;
            let mut multi = false;
            for &l in c {
                let v = lit_var(l);
                if !known[v] {
                    if unk.replace(v).is_some() {
                        multi = true;
                        break;
                    }
                }
            }
            if multi {
                next.push(cid);
            } else if let Some(v) = unk {
                cands.entry(v).or_default().push(cid);
            }
        }
        let mut progress = false;
        for (v, group) in cands {
            let mut is_gate = false;
            for &cid in &group {
                let c = &base_clauses[cid];
                if let Some(pos) = c.iter().position(|&l| lit_var(l) == v) {
                    let lit = c[pos];
                    let neg_lit = lit_neg(lit);
                    if c.len() >= 2
                        && c.iter()
                            .enumerate()
                            .all(|(j, &o)| j == pos || bin_set.contains(&(neg_lit, lit_neg(o))))
                    {
                        is_gate = true;
                        break;
                    }
                }
            }
            if !is_gate {
                let mut inputs = Vec::new();
                let mut too_wide = false;
                for &cid in &group {
                    for &l in &base_clauses[cid] {
                        let u = lit_var(l);
                        if u != v && !inputs.contains(&u) {
                            if inputs.len() == 6 {
                                too_wide = true;
                                break;
                            }
                            inputs.push(u);
                        }
                    }
                    if too_wide {
                        break;
                    }
                }
                if !too_wide && !inputs.is_empty() {
                    inputs.sort_unstable();
                    let mut allowed = [u64::MAX; 2];
                    for &cid in &group {
                        b.tick(1 + base_clauses[cid].len() as u64)?;
                        let mut residual = 0u64;
                        let mut side = 0usize;
                        for &l in &base_clauses[cid] {
                            let u = lit_var(l);
                            if u == v {
                                side = usize::from(!lit_pos(l));
                            } else {
                                let bit = inputs.binary_search(&u).unwrap();
                                let mask = u64::MAX / ((1u64 << (1 << bit)) + 1);
                                residual |= if lit_pos(l) { !mask } else { mask };
                            }
                        }
                        allowed[side] &= residual;
                    }
                    is_gate = allowed[0] == !allowed[1];
                }
            }
            if is_gate {
                known[v] = true;
                progress = true;
            } else {
                next.extend(group);
            }
        }
        if !progress {
            break;
        }
        pending = next;
    }
    Ok(known)
}

/// Check if `base_clauses` uniquely defines every active hidden variable from `known_init`
/// (a total deterministic feed-forward circuit).
fn verify_feed_forward_deterministic(
    _n: usize,
    base_clauses: &[Vec<CLit>],
    known_init: &[bool],
    b: &mut Budget,
) -> Res<bool> {
    let mut known = known_init.to_vec();
    let mut bin_set = HashSet::<(CLit, CLit)>::new();
    for c in base_clauses {
        if c.len() == 2 {
            bin_set.insert((c[0], c[1]));
            bin_set.insert((c[1], c[0]));
        }
    }
    let mut pending: Vec<usize> = (0..base_clauses.len()).collect();
    while !pending.is_empty() {
        b.tick(1 + pending.len() as u64)?;
        let mut cands = HashMap::<usize, Vec<usize>>::new();
        let mut next = Vec::new();
        for cid in pending {
            let c = &base_clauses[cid];
            let mut unk = None;
            let mut multi = false;
            for &l in c {
                let v = lit_var(l);
                if !known[v] {
                    if unk.replace(v).is_some() {
                        multi = true;
                        break;
                    }
                }
            }
            if multi {
                next.push(cid);
            } else if let Some(v) = unk {
                cands.entry(v).or_default().push(cid);
            } else {
                return Ok(false);
            }
        }
        let mut progress = false;
        for (v, group) in cands {
            let mut is_gate = false;
            for &cid in &group {
                let c = &base_clauses[cid];
                if let Some(pos) = c.iter().position(|&l| lit_var(l) == v) {
                    let lit = c[pos];
                    let neg_lit = lit_neg(lit);
                    if c.len() >= 2
                        && c.iter()
                            .enumerate()
                            .all(|(j, &o)| j == pos || bin_set.contains(&(neg_lit, lit_neg(o))))
                    {
                        let gate_ok = group.iter().all(|&gid| {
                            gid == cid
                                || (base_clauses[gid].len() == 2
                                    && base_clauses[gid].contains(&neg_lit)
                                    && base_clauses[gid]
                                        .iter()
                                        .any(|&o| o != neg_lit && c.contains(&lit_neg(o))))
                        });
                        if gate_ok {
                            is_gate = true;
                            break;
                        }
                    }
                }
            }
            if !is_gate {
                let mut inputs = Vec::new();
                let mut too_wide = false;
                for &cid in &group {
                    for &l in &base_clauses[cid] {
                        let u = lit_var(l);
                        if u != v && !inputs.contains(&u) {
                            if inputs.len() == 6 {
                                too_wide = true;
                                break;
                            }
                            inputs.push(u);
                        }
                    }
                    if too_wide {
                        break;
                    }
                }
                if !too_wide {
                    inputs.sort_unstable();
                    let mut allowed = [u64::MAX; 2];
                    for &cid in &group {
                        b.tick(1 + base_clauses[cid].len() as u64)?;
                        let mut residual = 0u64;
                        let mut side = 0usize;
                        for &l in &base_clauses[cid] {
                            let u = lit_var(l);
                            if u == v {
                                side = usize::from(!lit_pos(l));
                            } else {
                                let bit = inputs.binary_search(&u).unwrap();
                                let mask = u64::MAX / ((1u64 << (1 << bit)) + 1);
                                residual |= if lit_pos(l) { !mask } else { mask };
                            }
                        }
                        allowed[side] &= residual;
                    }
                    is_gate = allowed[0] == !allowed[1];
                }
            }
            if is_gate {
                known[v] = true;
                progress = true;
            } else {
                next.extend(group);
            }
        }
        if !progress {
            return Ok(false);
        }
        pending = next;
    }
    Ok(true)
}

/// Identify hidden primary inputs (active hidden variables not peeled as deterministic
/// gates in `base_clauses`, excluding variables already fixed by unit propagation).
fn find_hidden_primary_inputs(
    n: usize,
    base_clauses: &[Vec<CLit>],
    projected: &[bool],
    up_fixed: &[i8],
    b: &mut Budget,
) -> Res<Vec<usize>> {
    let m = base_clauses.len();
    let mut occ = vec![Vec::<usize>::new(); 2 * n];
    let mut active_h = vec![false; n];
    for (id, c) in base_clauses.iter().enumerate() {
        b.tick(1 + c.len() as u64)?;
        for &l in c {
            let v = lit_var(l);
            occ[l as usize].push(id);
            if !projected[v] {
                active_h[v] = true;
            }
        }
    }
    let mut alive = vec![true; m];
    let mut peeled = vec![false; n];
    let mut in_q = vec![false; n];
    let mut queue = Vec::new();
    for v in 0..n {
        if active_h[v] {
            in_q[v] = true;
            queue.push(v);
        }
    }
    let stop = b.work + (b.limits.max_work - b.work) / 16;
    while let Some(v) = queue.pop() {
        in_q[v] = false;
        if peeled[v] || b.work >= stop {
            continue;
        }
        let pos_lit = mk_lit(v, true);
        let neg_lit = mk_lit(v, false);
        let p_ids: Vec<usize> = occ[pos_lit as usize]
            .iter()
            .copied()
            .filter(|&id| alive[id])
            .collect();
        let n_ids: Vec<usize> = occ[neg_lit as usize]
            .iter()
            .copied()
            .filter(|&id| alive[id])
            .collect();
        if p_ids.is_empty() || n_ids.is_empty() {
            continue;
        }
        b.tick((p_ids.len() + n_ids.len()) as u64)?;
        let mut is_gate = false;
        if p_ids.len() == 1
            && base_clauses[p_ids[0]].len() >= 2
            && n_ids.len() == base_clauses[p_ids[0]].len() - 1
        {
            let big = &base_clauses[p_ids[0]];
            is_gate = n_ids.iter().all(|&ni| {
                let c = &base_clauses[ni];
                c.len() == 2 && {
                    let other = if c[0] == neg_lit { c[1] } else { c[0] };
                    big.binary_search(&lit_neg(other)).is_ok()
                }
            });
        }
        if !is_gate
            && n_ids.len() == 1
            && base_clauses[n_ids[0]].len() >= 2
            && p_ids.len() == base_clauses[n_ids[0]].len() - 1
        {
            let big = &base_clauses[n_ids[0]];
            is_gate = p_ids.iter().all(|&pi| {
                let c = &base_clauses[pi];
                c.len() == 2 && {
                    let other = if c[0] == pos_lit { c[1] } else { c[0] };
                    big.binary_search(&lit_neg(other)).is_ok()
                }
            });
        }
        if !is_gate && p_ids.len() + n_ids.len() <= 32 {
            let mut inputs = Vec::<usize>::with_capacity(6);
            let mut too_wide = false;
            for &id in p_ids.iter().chain(&n_ids) {
                for &l in &base_clauses[id] {
                    let u = lit_var(l);
                    if u != v && !inputs.contains(&u) {
                        if inputs.len() == 5 {
                            too_wide = true;
                            break;
                        }
                        inputs.push(u);
                    }
                }
                if too_wide {
                    break;
                }
            }
            if !too_wide && !inputs.is_empty() {
                inputs.sort_unstable();
                let full_mask = (1u64 << (1usize << inputs.len())) - 1;
                let mut allow_pos = full_mask;
                let mut allow_neg = full_mask;
                const T64: [u64; 5] = [
                    0xaaaa_aaaa,
                    0xcccc_cccc,
                    0xf0f0_f0f0,
                    0xff00_ff00,
                    0xffff_0000,
                ];
                for (is_pos_side, ids) in [(false, &p_ids), (true, &n_ids)] {
                    for &id in ids {
                        let mut sat = 0u64;
                        for &l in &base_clauses[id] {
                            let u = lit_var(l);
                            if u == v {
                                continue;
                            }
                            let bit = inputs.binary_search(&u).unwrap();
                            sat |= if lit_pos(l) {
                                T64[bit]
                            } else {
                                (!T64[bit]) & full_mask
                            };
                        }
                        if is_pos_side {
                            allow_pos &= sat;
                        } else {
                            allow_neg &= sat;
                        }
                    }
                }
                is_gate = (allow_pos | allow_neg) == full_mask && (allow_pos & allow_neg) == 0;
            }
        }
        if !is_gate {
            continue;
        }
        peeled[v] = true;
        for &id in p_ids.iter().chain(&n_ids) {
            alive[id] = false;
            for &l in &base_clauses[id] {
                let u = lit_var(l);
                if active_h[u] && !peeled[u] && !in_q[u] {
                    in_q[u] = true;
                    queue.push(u);
                }
            }
        }
    }
    Ok((0..n)
        .filter(|&v| active_h[v] && !peeled[v] && up_fixed[v] == 0)
        .collect())
}

/// Unit-propagate `units` over `base_clauses` without fixing any projected variable.
/// Returns `Ok(Some((remaining_clauses, up_undo, fixed_vals)))` or `Ok(None)` on conflict
/// or if any projected variable would be forced.
fn up_hidden_only(
    n: usize,
    base_clauses: &[Vec<CLit>],
    projected: &[bool],
    units: &[CLit],
    b: &mut Budget,
) -> Res<Option<(Vec<Vec<CLit>>, Vec<UndoStep>, Vec<i8>)>> {
    let mut fixed = vec![0i8; n];
    let mut undo = Vec::new();
    let mut queue = units.to_vec();
    let mut simp = base_clauses.to_vec();
    while !queue.is_empty() {
        for u in queue.drain(..) {
            b.tick(1)?;
            let v = lit_var(u);
            if projected[v] {
                return Ok(None);
            }
            let want = if lit_pos(u) { 1i8 } else { -1i8 };
            if fixed[v] != 0 {
                if fixed[v] != want {
                    return Ok(None);
                }
                continue;
            }
            fixed[v] = want;
            undo.push(UndoStep::Unit(v as u32, want > 0));
        }
        let mut keep = 0;
        for i in 0..simp.len() {
            b.tick(1 + simp[i].len() as u64)?;
            let mut sat = false;
            let mut write = 0;
            for j in 0..simp[i].len() {
                let l = simp[i][j];
                let lv = fixed[lit_var(l)] * if lit_pos(l) { 1 } else { -1 };
                if lv > 0 {
                    sat = true;
                    break;
                }
                if lv == 0 {
                    simp[i][write] = l;
                    write += 1;
                }
            }
            if sat {
                continue;
            }
            simp[i].truncate(write);
            if write == 0 {
                return Ok(None);
            }
            if write == 1 {
                queue.push(simp[i][0]);
                continue;
            }
            simp.swap(keep, i);
            keep += 1;
        }
        simp.truncate(keep);
    }
    Ok(Some((simp, undo, fixed)))
}

/// Try total-circuit tautology / complement counting on a projected CNF.
pub(super) fn try_total_circuit(
    n: usize,
    raw_clauses: &[Vec<CLit>],
    projected: &[bool],
    b: &mut Budget,
) -> Res<Option<TotalCircuit>> {
    let visible: Vec<usize> = (0..n).filter(|&v| projected[v]).collect();
    if visible.is_empty() || visible.len() == n || raw_clauses.is_empty() {
        return Ok(None);
    }

    let mut hidden_units = Vec::<CLit>::new();
    let mut base_clauses = Vec::<Vec<CLit>>::with_capacity(raw_clauses.len());
    for c in raw_clauses {
        if c.len() == 1 {
            let l = c[0];
            if projected[lit_var(l)] {
                return Ok(None);
            }
            hidden_units.push(l);
        } else {
            let mut row = c.clone();
            row.sort_unstable();
            row.dedup();
            if !row.windows(2).any(|w| (w[0] ^ w[1]) == 1) {
                base_clauses.push(row);
            }
        }
    }
    hidden_units.sort_unstable();
    hidden_units.dedup();
    if hidden_units.len() > 64 {
        return Ok(None);
    }
    if hidden_units.windows(2).any(|w| (w[0] ^ w[1]) == 1) {
        return Ok(None);
    }

    // Case 1b: Constant Hidden-Input Skolem Witness Certification (works even when
    // upstream unit propagation like `probe::reduce` already eliminated the unit clauses!).
    // If `base_clauses` has hidden primary inputs `H_in` (not peeled as deterministic gates),
    // test setting `H_in = all-false` and `H_in = all-true`. If UP fixes 0 projected variables
    // and `full_hidden_bce` eliminates 100% of remaining clauses, EVERY projected tuple has an
    // explicitly verified witness (`count == 2^|P|`)!
    if !base_clauses.is_empty()
        && let Some((_, _, base_up_fixed)) =
            up_hidden_only(n, &base_clauses, projected, &hidden_units, b)?
    {
        let h_in = find_hidden_primary_inputs(n, &base_clauses, projected, &base_up_fixed, b)?;
        if !h_in.is_empty() && h_in.len() <= 256 {
            for sign in [false, true] {
                let mut test_units = hidden_units.clone();
                for &v in &h_in {
                    test_units.push(mk_lit(v, sign));
                }
                if let Some((simp, up_undo, _)) =
                    up_hidden_only(n, &base_clauses, projected, &test_units, b)?
                    && let Some((mut u_bce, w_bce)) = full_hidden_bce(n, &simp, projected, b)?
                {
                    let extra_len = up_undo.len();
                    u_bce.extend(up_undo);
                    return Ok(Some(TotalCircuit {
                        num_orig: n,
                        total: BigUint::from(1u8) << visible.len(),
                        visible,
                        undo: u_bce,
                        fallback_clauses: Vec::new(),
                        neg_plan: None,
                        swap_comp: None,
                        split_pos: None,
                        nodes: 1,
                        words: w_bce + extra_len,
                    }));
                }
            }
        }
    }

    let mut in_base = vec![false; n];
    for c in &base_clauses {
        for &l in c {
            in_base[lit_var(l)] = true;
        }
    }
    let mut active_units = Vec::new();
    let mut isolated_units = Vec::new();
    for &u in &hidden_units {
        if in_base[lit_var(u)] {
            active_units.push(u);
        } else {
            isolated_units.push(u);
        }
    }

    // Case 3: Deterministic Bridge Splitting (when there are no active hidden units).
    // If a single binary bridge clause `(l_a, l_b)` connects a hidden variable `v_a`
    // deterministically defined by `P` to a non-deterministic hidden variable `v_b`,
    // and dropping `bridge` leaves a 100% BCE-reducible formula, then `F` splits into
    // the exact disjoint sum:
    //   1. `l_a == true`: `bridge` is satisfied -> complement of `(base \ {bridge}) & [!l_a]`
    //   2. `l_a == false`: `F & [!l_a]` (compiled by `CdclPlan::compile`).
    if active_units.is_empty() && base_clauses.len() >= 64 {
        let det = forward_det_vars(&base_clauses, projected, b)?;
        let det_hid = (0..n)
            .filter(|&v| det[v] && !projected[v] && in_base[v])
            .count();
        let undet_hid = (0..n)
            .filter(|&v| !det[v] && !projected[v] && in_base[v])
            .count();
        if det_hid > 0 && undet_hid > 0 {
            let mut bridge_cands = Vec::<(usize, CLit)>::new();
            for (cid, c) in base_clauses.iter().enumerate() {
                if c.len() != 2 {
                    continue;
                }
                let (v0, v1) = (lit_var(c[0]), lit_var(c[1]));
                let h0 = det[v0] && !projected[v0];
                let h1 = det[v1] && !projected[v1];
                if h0 && !det[v1] {
                    bridge_cands.push((cid, c[0]));
                } else if h1 && !det[v0] {
                    bridge_cands.push((cid, c[1]));
                }
                if bridge_cands.len() > 4 {
                    break;
                }
            }
            if !bridge_cands.is_empty() && bridge_cands.len() <= 4 {
                for (bridge_cid, la) in bridge_cands {
                    let mut no_bridge = Vec::with_capacity(base_clauses.len() - 1);
                    for (cid, c) in base_clauses.iter().enumerate() {
                        if cid != bridge_cid {
                            no_bridge.push(c.clone());
                        }
                    }
                    let Some((mut bce_undo, bce_words)) =
                        full_hidden_bce(n, &no_bridge, projected, b)?
                    else {
                        continue;
                    };
                    let neg_la = lit_neg(la);
                    // Partition `no_bridge` into `det_clauses` (wholly within `det`) and
                    // `non_det_clauses`. If `non_det_clauses` is 100% BCE-reducible on `!det`,
                    // then `no_bridge & [neg_la]` over `P` equals `det_clauses & [neg_la]`
                    // (100% deterministic over `P` -> unlocks all-visible `SwapComplement`!).
                    let mut det_clauses = Vec::new();
                    let mut non_det_clauses = Vec::new();
                    for c in &no_bridge {
                        if c.iter().all(|&l| det[lit_var(l)]) {
                            det_clauses.push(c.clone());
                        } else {
                            non_det_clauses.push(c.clone());
                        }
                    }
                    let mut swap_opt = None;
                    let mut neg_plan_opt = None;
                    let (neg_total, cn, cw) = if full_hidden_bce(n, &non_det_clauses, &det, b)?
                        .is_some()
                        && let Some((sc, sc_n, sc_w)) =
                            compile_swap_complement(n, &visible, &det_clauses, neg_la, None, b)?
                    {
                        let t = sc.pos_total.clone();
                        swap_opt = Some(Box::new(sc));
                        (t, sc_n, bce_words + isolated_units.len() + sc_w)
                    } else if let Some(neg_comp) =
                        compile_complement_over_visible(n, &visible, &no_bridge, neg_la, b)?
                    {
                        let t = neg_comp.total.clone();
                        let n_nodes = neg_comp.nodes.len();
                        let n_words = bce_words + isolated_units.len() + n_nodes * 2;
                        neg_plan_opt = Some(Box::new(CdclPlan {
                            num_orig: n,
                            free_projected: Vec::new(),
                            undo: Vec::new(),
                            components: vec![neg_comp],
                            total: t.clone(),
                            node_count: n_nodes,
                            word_count: n_words,
                        }));
                        (t, n_nodes, n_words)
                    } else {
                        continue;
                    };
                    let mut pos_clauses = base_clauses.clone();
                    pos_clauses.push(vec![neg_la]);
                    for &u in &isolated_units {
                        pos_clauses.push(vec![u]);
                    }
                    let Ok(pos_plan) = CdclPlan::compile(n, pos_clauses, projected, b) else {
                        continue;
                    };
                    for &u in &isolated_units {
                        bce_undo.push(UndoStep::Unit(lit_var(u) as u32, lit_pos(u)));
                    }
                    let total = &neg_total + &pos_plan.total;
                    let nodes = cn + pos_plan.node_count;
                    let words = cw + pos_plan.word_count;
                    return Ok(Some(TotalCircuit {
                        num_orig: n,
                        visible,
                        undo: bce_undo,
                        fallback_clauses: Vec::new(),
                        neg_plan: neg_plan_opt,
                        swap_comp: swap_opt,
                        split_pos: Some(Box::new(pos_plan)),
                        total,
                        nodes,
                        words,
                    }));
                }
            }
        }
        if let Some(tc) = try_case4_gate_assertion_split(
            n,
            &visible,
            &base_clauses,
            projected,
            &isolated_units,
            b,
        )? {
            return Ok(Some(tc));
        }
    }

    if hidden_units.is_empty() {
        return Ok(None);
    }

    if active_units.is_empty() {
        if let Some((mut undo, words)) = full_hidden_bce(n, &base_clauses, projected, b)? {
            for u in isolated_units {
                undo.push(UndoStep::Unit(lit_var(u) as u32, lit_pos(u)));
            }
            return Ok(Some(TotalCircuit {
                num_orig: n,
                total: BigUint::from(1u8) << visible.len(),
                visible,
                undo,
                fallback_clauses: Vec::new(),
                neg_plan: None,
                swap_comp: None,
                split_pos: None,
                nodes: 1,
                words,
            }));
        }
        return Ok(None);
    }

    let Some((bce_undo, bce_words)) = full_hidden_bce(n, &base_clauses, projected, b)? else {
        return Ok(None);
    };

    // Case 1: Check if keeping all other active units preserves BCE-totality and
    // negating the remaining unit is UNSAT (proving all 2^|P| projected tuples work).
    if active_units.len() <= 4 {
        for omit in 0..active_units.len() {
            let target = active_units[omit];
            let (cur_base, cur_undo, cur_words) = if active_units.len() == 1 {
                (base_clauses.clone(), bce_undo.clone(), bce_words)
            } else {
                // Unit-propagate all OTHER active units to fixpoint (never forcing projected vars).
                let mut fixed = vec![0i8; n];
                let mut extra_undo = Vec::new();
                let mut queue: Vec<CLit> = active_units
                    .iter()
                    .enumerate()
                    .filter_map(|(j, &u)| (j != omit).then_some(u))
                    .collect();
                let mut simp = base_clauses.clone();
                let mut conflict = false;
                while !queue.is_empty() && !conflict {
                    for u in queue.drain(..) {
                        let v = lit_var(u);
                        if projected[v] {
                            conflict = true;
                            break;
                        }
                        let want = if lit_pos(u) { 1i8 } else { -1i8 };
                        if fixed[v] != 0 {
                            if fixed[v] != want {
                                conflict = true;
                                break;
                            }
                            continue;
                        }
                        fixed[v] = want;
                        extra_undo.push(UndoStep::Unit(v as u32, want > 0));
                    }
                    if conflict {
                        break;
                    }
                    let mut keep = 0;
                    for i in 0..simp.len() {
                        let mut sat = false;
                        let mut write = 0;
                        for j in 0..simp[i].len() {
                            let l = simp[i][j];
                            let lv = fixed[lit_var(l)] * if lit_pos(l) { 1 } else { -1 };
                            if lv > 0 {
                                sat = true;
                                break;
                            }
                            if lv == 0 {
                                simp[i][write] = l;
                                write += 1;
                            }
                        }
                        if sat {
                            continue;
                        }
                        simp[i].truncate(write);
                        if write == 0 {
                            conflict = true;
                            break;
                        }
                        if write == 1 {
                            queue.push(simp[i][0]);
                            continue;
                        }
                        simp.swap(keep, i);
                        keep += 1;
                    }
                    simp.truncate(keep);
                }
                if conflict {
                    continue;
                }
                let Some((mut u_bce, w_bce)) = full_hidden_bce(n, &simp, projected, b)? else {
                    continue;
                };
                // Reverse order restores `extra_undo` FIRST (setting constant inputs),
                // then replays `u_bce` in reverse order to reconstruct all gate outputs.
                let extra_len = extra_undo.len();
                u_bce.extend(extra_undo);
                (simp, u_bce, w_bce + extra_len)
            };

            let mut sat_clauses = Vec::with_capacity(cur_base.len() + 2);
            sat_clauses.push(vec![TRUE]);
            for c in &cur_base {
                sat_clauses.push(
                    c.iter()
                        .map(|&l| {
                            let s = (lit_var(l) + 2) as Lit;
                            if lit_pos(l) { s } else { -s }
                        })
                        .collect(),
                );
            }
            let neg_t = lit_neg(target);
            let neg_t_lit = {
                let s = (lit_var(neg_t) + 2) as Lit;
                if lit_pos(neg_t) { s } else { -s }
            };
            sat_clauses.push(vec![neg_t_lit]);
            let mut sat = Sat::new(n + 1, sat_clauses);
            let sat_budget = ((b.limits.max_work - b.work) / 4).max(200_000);
            if sat.run_slice(b, sat_budget)? == Search::Complete(Verdict::Unsat) {
                let mut undo = cur_undo;
                for &u in &isolated_units {
                    undo.push(UndoStep::Unit(lit_var(u) as u32, lit_pos(u)));
                }
                return Ok(Some(TotalCircuit {
                    num_orig: n,
                    total: BigUint::from(1u8) << visible.len(),
                    visible,
                    undo,
                    fallback_clauses: Vec::new(),
                    neg_plan: None,
                    swap_comp: None,
                    split_pos: None,
                    nodes: 1,
                    words: cur_words + isolated_units.len(),
                }));
            }
        }
    }

    // Case 2: Single active hidden unit `u` on a verified deterministic feed-forward circuit!
    // Try fast `SwapComplement` first (4M cap), then Case 2b Polarity-Flip Split
    // `!(A & l_flip) == (!A) u (A & !l_flip)` before committing full budget to direct
    // `SwapComplement` or Decision-DNNF complement.
    if active_units.len() == 1 {
        let target = active_units[0];
        if verify_feed_forward_deterministic(n, &base_clauses, projected, b)? {
            let w0 = b.work;
            let fast_sc = compile_swap_complement(
                n,
                &visible,
                &base_clauses,
                lit_neg(target),
                Some(4_000_000),
                b,
            )?;
            let fast_capped = b.work.saturating_sub(w0) >= 3_500_000;
            if let Some((sc, sc_n, sc_w)) = fast_sc {
                let mut undo = bce_undo;
                for &u in &isolated_units {
                    undo.push(UndoStep::Unit(lit_var(u) as u32, lit_pos(u)));
                }
                let total = sc.pos_total.clone();
                return Ok(Some(TotalCircuit {
                    num_orig: n,
                    visible,
                    undo,
                    fallback_clauses: Vec::new(),
                    neg_plan: None,
                    swap_comp: Some(Box::new(sc)),
                    split_pos: None,
                    total,
                    nodes: sc_n,
                    words: bce_words + isolated_units.len() + sc_w,
                }));
            }
            if let Some(tc) = try_case2_polarity_split(
                n,
                &visible,
                &base_clauses,
                projected,
                target,
                &isolated_units,
                &bce_undo,
                bce_words,
                b,
            )? {
                return Ok(Some(tc));
            }
            if fast_capped
                && let Some((sc, sc_n, sc_w)) = compile_swap_complement(
                    n,
                    &visible,
                    &base_clauses,
                    lit_neg(target),
                    Some(8_000_000),
                    b,
                )?
            {
                let mut undo = bce_undo;
                for &u in &isolated_units {
                    undo.push(UndoStep::Unit(lit_var(u) as u32, lit_pos(u)));
                }
                let total = sc.pos_total.clone();
                return Ok(Some(TotalCircuit {
                    num_orig: n,
                    visible,
                    undo,
                    fallback_clauses: Vec::new(),
                    neg_plan: None,
                    swap_comp: Some(Box::new(sc)),
                    split_pos: None,
                    total,
                    nodes: sc_n,
                    words: bce_words + isolated_units.len() + sc_w,
                }));
            }
            let comp_cap = (b.limits.max_work - b.work).min(8_000_000);
            let mut comp_trial = Budget {
                limits: Limits {
                    max_work: comp_cap,
                    ..b.limits.clone()
                },
                start: b.start,
                work: 0,
                time_check_in: 0,
            };
            let comp_res = compile_complement_over_visible(
                n,
                &visible,
                &base_clauses,
                lit_neg(target),
                &mut comp_trial,
            );
            b.tick(comp_trial.work)?;
            b.check_time()?;
            if let Ok(Some(neg_comp)) = comp_res {
                let mut undo = bce_undo;
                for &u in &isolated_units {
                    undo.push(UndoStep::Unit(lit_var(u) as u32, lit_pos(u)));
                }
                let total = neg_comp.total.clone();
                let cn = neg_comp.nodes.len();
                let cw = bce_words + isolated_units.len() + cn * 2;
                let neg_plan = CdclPlan {
                    num_orig: n,
                    free_projected: Vec::new(),
                    undo: Vec::new(),
                    components: vec![neg_comp],
                    total: total.clone(),
                    node_count: cn,
                    word_count: cw,
                };
                return Ok(Some(TotalCircuit {
                    num_orig: n,
                    visible,
                    undo,
                    fallback_clauses: Vec::new(),
                    neg_plan: Some(Box::new(neg_plan)),
                    swap_comp: None,
                    split_pos: None,
                    total,
                    nodes: cn,
                    words: cw,
                }));
            }
        }
    }

    Ok(None)
}

/// Remap variable IDs inside a `DNodeKind` using `remap: &[u32]`.
fn remap_node(kind: &mut DNodeKind, remap: &[u32]) {
    match kind {
        DNodeKind::Zero
        | DNodeKind::One
        | DNodeKind::Product(_)
        | DNodeKind::Local(_)
        | DNodeKind::Separate(_)
        | DNodeKind::Sat2(_)
        | DNodeKind::Monotone(_)
        | DNodeKind::ClauseCut(_)
        | DNodeKind::TwinCut(_)
        | DNodeKind::SmallCnf(_)
        | DNodeKind::SmallAllDec(_) => {}
        DNodeKind::Recompute { vars, .. } => {
            for v in vars.iter_mut() {
                *v = remap[*v as usize];
            }
            vars.sort_unstable();
        }
        DNodeKind::Words { vars, .. } => {
            for v in vars.iter_mut() {
                *v = remap[*v as usize];
            }
        }
        DNodeKind::Parity { free, pivots } => {
            for v in free.iter_mut() {
                *v = remap[*v as usize];
            }
            for p in pivots.iter_mut() {
                p.index = remap[p.index as usize];
                for o in p.others.iter_mut() {
                    *o = remap[*o as usize];
                }
            }
        }
        DNodeKind::Assign { forced, free, .. } => {
            for l in forced.iter_mut() {
                *l = mk_lit(remap[lit_var(*l)] as usize, lit_pos(*l));
            }
            for v in free.iter_mut() {
                *v = remap[*v as usize];
            }
        }
        DNodeKind::Choice { var, .. } => {
            *var = remap[*var as usize];
        }
    }
}

/// Case 2b Polarity-Flip Split for a deterministic terminal gate `target`:
/// If `lit_neg(target) <-> (⋀ cond_A) ∧ l_flip` (verified by exact <=6-input truth table)
/// where flipping hidden literal `l_flip -> !l_flip` triggers a strong UP cascade while
/// `l_flip` did not, split `!(cond_A ∧ l_flip)` into the exact disjoint union:
///   1. `!cond_A` via `SwapComplement` (dropping `l_flip` peels its entire dead cone!)
///   2. `cond_A ∧ !l_flip` via `CdclPlan::compile` (flipping `!l_flip` cascades UP!).
#[allow(clippy::too_many_arguments)]
fn try_case2_polarity_split(
    n: usize,
    visible: &[usize],
    base_clauses: &[Vec<CLit>],
    projected: &[bool],
    target: CLit,
    isolated_units: &[CLit],
    bce_undo: &[UndoStep],
    bce_words: usize,
    b: &mut Budget,
) -> Res<Option<TotalCircuit>> {
    let tv = lit_var(target);
    let neg_t = lit_neg(target);
    let mut target_clauses = Vec::new();
    let mut base_no_target = Vec::with_capacity(base_clauses.len());
    for c in base_clauses {
        if c.iter().any(|&l| lit_var(l) == tv) {
            target_clauses.push(c.clone());
        } else {
            base_no_target.push(c.clone());
        }
    }
    if target_clauses.is_empty() || target_clauses.len() > 16 {
        return Ok(None);
    }
    let mut inputs = Vec::<usize>::new();
    let mut cond_clauses = Vec::<Vec<CLit>>::new();
    for c in &target_clauses {
        for &l in c {
            let u = lit_var(l);
            if u != tv && !inputs.contains(&u) {
                inputs.push(u);
                if inputs.len() > 6 {
                    return Ok(None);
                }
            }
        }
        if c.contains(&target) {
            let mut rest: Vec<CLit> = c.iter().copied().filter(|&l| l != target).collect();
            rest.sort_unstable();
            if rest.is_empty() {
                return Ok(None);
            }
            cond_clauses.push(rest);
        }
    }
    if cond_clauses.len() < 2 {
        return Ok(None);
    }
    inputs.sort_unstable();
    let k = inputs.len();
    let full_mask = if k == 6 {
        u64::MAX
    } else {
        (1u64 << (1usize << k)) - 1
    };
    const T64: [u64; 6] = [
        0xaaaa_aaaa_aaaa_aaaa,
        0xcccc_cccc_cccc_cccc,
        0xf0f0_f0f0_f0f0_f0f0,
        0xff00_ff00_ff00_ff00,
        0xffff_0000_ffff_0000,
        0xffff_ffff_0000_0000,
    ];
    let clause_sat = |cl: &[CLit], skip_var: Option<usize>| -> u64 {
        let mut m = 0u64;
        for &l in cl {
            let u = lit_var(l);
            if skip_var == Some(u) {
                continue;
            }
            let bit = inputs.binary_search(&u).unwrap();
            m |= if lit_pos(l) {
                T64[bit]
            } else {
                (!T64[bit]) & full_mask
            };
        }
        m
    };
    let mut allow_neg_t = full_mask;
    let mut allow_t = full_mask;
    for c in &target_clauses {
        let sat = clause_sat(c, Some(tv));
        if c.contains(&target) {
            allow_neg_t &= sat;
        } else {
            allow_t &= sat;
        }
    }
    let mut cond_mask = full_mask;
    for c in &cond_clauses {
        cond_mask &= clause_sat(c, None);
    }
    if allow_neg_t != cond_mask
        || (allow_neg_t | allow_t) != full_mask
        || (allow_neg_t & allow_t) != 0
    {
        return Ok(None);
    }

    // Rank unit hidden literals `l_flip` in `cond_clauses` by how many projected vars
    // `!l_flip` forces via UP compared to `l_flip`.
    let count_up_p = |unit: CLit| -> usize {
        let mut vals = vec![0i8; n];
        let mut q = vec![unit];
        let mut occ = vec![Vec::<usize>::new(); 2 * n];
        for (i, c) in base_no_target.iter().enumerate() {
            for &l in c {
                occ[l as usize].push(i);
            }
        }
        while let Some(u) = q.pop() {
            let v = lit_var(u);
            let want = if lit_pos(u) { 1i8 } else { -1i8 };
            if vals[v] != 0 {
                if vals[v] != want {
                    return 0;
                }
                continue;
            }
            vals[v] = want;
            for &cid in &occ[lit_neg(u) as usize] {
                let mut sat = false;
                let mut un = 0usize;
                let mut last = 0u32;
                for &l in &base_no_target[cid] {
                    let lv = vals[lit_var(l)] * if lit_pos(l) { 1 } else { -1 };
                    if lv > 0 {
                        sat = true;
                        break;
                    }
                    if lv == 0 {
                        un += 1;
                        last = l;
                    }
                }
                if !sat {
                    if un == 0 {
                        return 0;
                    }
                    if un == 1 {
                        q.push(last);
                    }
                }
            }
        }
        (0..n).filter(|&v| projected[v] && vals[v] != 0).count()
    };

    let mut flip_cands = Vec::<(usize, usize, CLit)>::new();
    for (idx, c) in cond_clauses.iter().enumerate() {
        if c.len() == 1 && !projected[lit_var(c[0])] {
            let l_flip = c[0];
            let p_same = count_up_p(l_flip);
            let p_opp = count_up_p(lit_neg(l_flip));
            if p_opp >= 8 && p_opp > p_same {
                flip_cands.push((p_opp - p_same, idx, l_flip));
            }
        }
    }
    flip_cands.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));

    for (_, drop_idx, l_flip) in flip_cands {
        let cond_a: Vec<Vec<CLit>> = cond_clauses
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != drop_idx)
            .map(|(_, c)| c.clone())
            .collect();
        let sc_res =
            compile_swap_complement_clauses(n, visible, &base_no_target, &cond_a, None, b)?;
        let Some((sc, sc_n, sc_w)) = sc_res else {
            continue;
        };
        let mut pos_clauses = base_clauses.to_vec();
        pos_clauses.push(vec![target]);
        pos_clauses.extend(cond_a.iter().cloned());
        pos_clauses.push(vec![lit_neg(l_flip)]);
        for &u in isolated_units {
            pos_clauses.push(vec![u]);
        }
        let pos_res = CdclPlan::compile(n, pos_clauses, projected, b);
        let Ok(pos_plan) = pos_res else {
            continue;
        };
        let mut undo = bce_undo.to_vec();
        for &u in isolated_units {
            undo.push(UndoStep::Unit(lit_var(u) as u32, lit_pos(u)));
        }
        let total = &sc.pos_total + &pos_plan.total;
        let nodes = sc_n + pos_plan.node_count;
        let words = bce_words + isolated_units.len() + sc_w + pos_plan.word_count;
        let _ = neg_t;
        return Ok(Some(TotalCircuit {
            num_orig: n,
            visible: visible.to_vec(),
            undo,
            fallback_clauses: Vec::new(),
            neg_plan: None,
            swap_comp: Some(Box::new(sc)),
            split_pos: Some(Box::new(pos_plan)),
            total,
            nodes,
            words,
        }));
    }
    Ok(None)
}

/// Compile a 100% deterministic circuit complement `det_clauses & [neg_target]` with all
/// remaining variables treated as visible (`SwapComplement`).
fn compile_swap_complement(
    n: usize,
    visible: &[usize],
    det_clauses: &[Vec<CLit>],
    neg_target: CLit,
    work_cap: Option<u64>,
    b: &mut Budget,
) -> Res<Option<(SwapComplement, usize, usize)>> {
    let neg_clauses = vec![vec![neg_target]];
    compile_swap_complement_clauses(n, visible, det_clauses, &neg_clauses, work_cap, b)
}

/// Compile a 100% deterministic circuit complement `det_clauses & neg_clauses` with all
/// remaining variables treated as visible (`SwapComplement`), unlocking `local::Tree`,
/// `separate::Tables`, and hidden-gate branching!
fn compile_swap_complement_clauses(
    n: usize,
    visible: &[usize],
    det_clauses: &[Vec<CLit>],
    neg_clauses: &[Vec<CLit>],
    work_cap: Option<u64>,
    b: &mut Budget,
) -> Res<Option<(SwapComplement, usize, usize)>> {
    let mut values = vec![0i8; n];
    let mut clauses = det_clauses.to_vec();
    clauses.extend(neg_clauses.iter().cloned());

    let mut is_vis = vec![false; n];
    for &v in visible {
        is_vis[v] = true;
    }

    let n_total = BigUint::from(1u8) << visible.len();
    if !super::preprocess::simplify_deterministic_only(
        n,
        &mut clauses,
        &mut values,
        &is_vis,
        false,
        b,
    )? {
        // Complement is UNSAT -> all 2^|P| projected tuples are valid!
        return Ok(Some((
            SwapComplement {
                vis_order: visible.to_vec(),
                msb_flip: false,
                neg_clauses: neg_clauses.to_vec(),
                forced_vis: Vec::new(),
                free_vis: visible.to_vec(),
                comp_plans: Vec::new(),
                pos_total: n_total,
            },
            1,
            1,
        )));
    }

    let mut in_rem = vec![false; n];
    for c in &clauses {
        for &l in c {
            in_rem[lit_var(l)] = true;
        }
    }
    let mut forced_vis = Vec::<CLit>::new();
    let mut free_vis = Vec::<usize>::new();
    for &v in visible {
        if values[v] != 0 {
            forced_vis.push(mk_lit(v, values[v] > 0));
        } else if !in_rem[v] {
            free_vis.push(v);
        }
    }

    let mut sub_to_orig = Vec::new();
    let mut orig_to_sub = vec![usize::MAX; n];
    for v in 0..n {
        if in_rem[v] {
            orig_to_sub[v] = sub_to_orig.len();
            sub_to_orig.push(v);
        }
    }

    let mut comp_plans = Vec::new();
    let mut prod_total = BigUint::from(1u8);
    let mut total_nodes = 1usize;
    let mut total_words = 1usize;
    if !clauses.is_empty() {
        let sub_clauses: Vec<Vec<CLit>> = clauses
            .into_iter()
            .map(|c| {
                let mut row: Vec<CLit> = c
                    .into_iter()
                    .map(|l| mk_lit(orig_to_sub[lit_var(l)], lit_pos(l)))
                    .collect();
                row.sort_unstable();
                row
            })
            .collect();
        let sub_comps = split_initial_components(sub_to_orig.len(), &sub_clauses, b)?;
        let mut trial_cap = ((b.limits.max_work - b.work) / 3).saturating_mul(2);
        if let Some(cap) = work_cap {
            trial_cap = trial_cap.min(cap);
        }
        let mut trial = Budget {
            limits: Limits {
                max_work: trial_cap,
                ..b.limits.clone()
            },
            start: b.start,
            work: 0,
            time_check_in: 0,
        };
        let mut ok = true;
        let mut unsat = false;
        for (lv, lc) in sub_comps {
            let comp_orig: Vec<usize> = lv.iter().map(|&v| sub_to_orig[v]).collect();
            let compiled = compile_all_visible_rankable(comp_orig, lc, &mut trial);
            let Ok(plan) = compiled else {
                ok = false;
                break;
            };
            if plan.total == BigUint::ZERO {
                unsat = true;
                break;
            }
            if !plan.supports_rank() {
                ok = false;
                break;
            }
            prod_total *= &plan.total;
            total_nodes += plan.nodes.len();
            total_words += plan.nodes.len() * 2;
            comp_plans.push(plan);
        }
        b.tick(trial.work)?;
        if !ok {
            return Ok(None);
        }
        if unsat {
            return Ok(Some((
                SwapComplement {
                    vis_order: visible.to_vec(),
                    msb_flip: false,
                    neg_clauses: neg_clauses.to_vec(),
                    forced_vis: Vec::new(),
                    free_vis: visible.to_vec(),
                    comp_plans: Vec::new(),
                    pos_total: n_total,
                },
                1,
                1,
            )));
        }
    }

    let neg_total = prod_total << free_vis.len();
    if (&neg_total << 1usize) > n_total {
        return Ok(None);
    }
    let pos_total = n_total - neg_total;

    // Order `vis_order` with `forced_vis[0]` at the MSB (`vis_order[k - 1]`) and `msb_flip`
    // chosen so every `x in S` has MSB = 0, guaranteeing `S cap R = empty` (<= 1 jump!).
    let mut vis_order = visible.to_vec();
    let mut msb_flip = false;
    if let Some(&first_f) = forced_vis.first() {
        let fv = lit_var(first_f);
        if let Some(pos) = vis_order.iter().position(|&v| v == fv) {
            let last = vis_order.len() - 1;
            vis_order.swap(pos, last);
            msb_flip = lit_pos(first_f);
        }
    }

    Ok(Some((
        SwapComplement {
            vis_order,
            msb_flip,
            neg_clauses: neg_clauses.to_vec(),
            forced_vis,
            free_vis,
            comp_plans,
            pos_total,
        },
        total_nodes,
        total_words,
    )))
}

/// Compile `base_clauses & [neg_target]` into a single complement `CompPlan` whose
/// decision variables are `0..visible.len()` (mapped 1-to-1 to `visible`).
fn compile_complement_over_visible(
    n: usize,
    visible: &[usize],
    base_clauses: &[Vec<CLit>],
    neg_target: CLit,
    b: &mut Budget,
) -> Res<Option<CompPlan>> {
    let mut values = vec![0i8; n];
    let mut clauses = base_clauses.to_vec();
    clauses.push(vec![neg_target]);

    let mut is_vis = vec![false; n];
    let mut orig_to_vis = vec![u32::MAX; n];
    for (vi, &v) in visible.iter().enumerate() {
        is_vis[v] = true;
        orig_to_vis[v] = vi as u32;
    }

    if !super::preprocess::simplify_hidden_only(n, &mut clauses, &mut values, &is_vis, b)? {
        // Negation is UNSAT -> all 2^|P| tuples valid!
        let nodes = vec![DNode {
            count: BigUint::ZERO,
            kind: DNodeKind::Zero,
        }];
        let is_dec = vec![true; visible.len()];
        let scopes = vec![
            (0..visible.len() as u32)
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        ];
        return Ok(Some(CompPlan {
            active_to_orig: visible.to_vec(),
            is_decision: is_dec,
            clauses: Vec::new(),
            orig_bin: Vec::new(),
            orig_long: Vec::new(),
            td_rank: Vec::new(),
            can_branch: Vec::new(),
            nodes,
            root: 0,
            complement: true,
            scopes,
            total: BigUint::from(1u8) << visible.len(),
        }));
    }

    // Identify active variables appearing in remaining `clauses`.
    let mut in_rem = vec![false; n];
    for c in &clauses {
        for &l in c {
            in_rem[lit_var(l)] = true;
        }
    }
    let mut forced_vis = Vec::<CLit>::new();
    let mut free_vis = Vec::<u32>::new();
    for (vi, &v) in visible.iter().enumerate() {
        if values[v] != 0 {
            forced_vis.push(mk_lit(vi, values[v] > 0));
        } else if !in_rem[v] {
            free_vis.push(vi as u32);
        }
    }

    // Compact remaining clauses onto `0..sub_n`.
    let mut sub_to_orig = Vec::new();
    let mut orig_to_sub = vec![usize::MAX; n];
    let mut sub_proj = Vec::new();
    for v in 0..n {
        if in_rem[v] {
            orig_to_sub[v] = sub_to_orig.len();
            sub_to_orig.push(v);
            sub_proj.push(is_vis[v]);
        }
    }

    let (mut nodes, inner_root, ext_active_to_orig, ext_is_decision, orig_bin, orig_long) =
        if clauses.is_empty() {
            (
                vec![DNode {
                    count: BigUint::from(1u8),
                    kind: DNodeKind::One,
                }],
                0,
                visible.to_vec(),
                vec![true; visible.len()],
                Vec::new(),
                Vec::new(),
            )
        } else {
            let sub_clauses: Vec<Vec<CLit>> = clauses
                .into_iter()
                .map(|c| {
                    let mut row: Vec<CLit> = c
                        .into_iter()
                        .map(|l| mk_lit(orig_to_sub[lit_var(l)], lit_pos(l)))
                        .collect();
                    row.sort_unstable();
                    row
                })
                .collect();
            let sub_comps = split_initial_components(sub_to_orig.len(), &sub_clauses, b)?;
            let mut ext_active_to_orig = visible.to_vec();
            let mut ext_is_decision = vec![true; visible.len()];
            let mut sub_to_ext = Vec::with_capacity(sub_to_orig.len());
            for &orig in &sub_to_orig {
                if orig_to_vis[orig] != u32::MAX {
                    sub_to_ext.push(orig_to_vis[orig]);
                } else {
                    let idx = ext_active_to_orig.len() as u32;
                    ext_active_to_orig.push(orig);
                    ext_is_decision.push(false);
                    sub_to_ext.push(idx);
                }
            }
            let mut merged_nodes = Vec::<DNode>::new();
            let mut orig_bin = Vec::<(CLit, CLit)>::new();
            let mut orig_long = Vec::<Vec<CLit>>::new();
            let mut comp_roots = Vec::<usize>::with_capacity(sub_comps.len());
            let mut prod_count = BigUint::from(1u8);
            let mut any_zero = false;
            let mut trial = Budget {
                limits: Limits {
                    max_work: ((b.limits.max_work - b.work) / 4).saturating_mul(3),
                    ..b.limits.clone()
                },
                start: b.start,
                work: 0,
                time_check_in: 0,
            };
            let mut failed = false;
            for (lv, lc) in sub_comps {
                let comp_orig: Vec<usize> = lv.iter().map(|&v| sub_to_orig[v]).collect();
                let comp_proj: Vec<bool> = lv.iter().map(|&v| sub_proj[v]).collect();
                let comp_has_proj = comp_proj.iter().any(|&p| p);
                let compiled = compile_component(comp_orig, comp_proj, lc, true, &mut trial);
                let Ok(mut inner) = compiled else {
                    failed = true;
                    break;
                };
                if inner.total == BigUint::ZERO {
                    any_zero = true;
                    break;
                }
                if !comp_has_proj {
                    continue;
                }
                let node_off = merged_nodes.len();
                let long_off = orig_long.len() as u32;
                let comp_to_ext: Vec<u32> = lv.iter().map(|&v| sub_to_ext[v]).collect();
                let remap_lit = |l: CLit| mk_lit(comp_to_ext[lit_var(l)] as usize, lit_pos(l));
                for node in &mut inner.nodes {
                    remap_node(&mut node.kind, &comp_to_ext);
                    match &mut node.kind {
                        DNodeKind::Assign { child, .. } => *child += node_off,
                        DNodeKind::Choice { low, high, .. } => {
                            *low += node_off;
                            *high += node_off;
                        }
                        DNodeKind::Product(ch) => {
                            for c in ch.iter_mut() {
                                *c += node_off;
                            }
                        }
                        DNodeKind::Recompute { clauses, .. } => {
                            for cid in clauses.iter_mut() {
                                *cid += long_off;
                            }
                        }
                        _ => {}
                    }
                }
                orig_bin.extend(
                    inner
                        .orig_bin
                        .into_iter()
                        .map(|(a, d)| (remap_lit(a), remap_lit(d))),
                );
                orig_long.extend(inner.orig_long.into_iter().map(|c| {
                    let mut row: Vec<CLit> = c.into_iter().map(remap_lit).collect();
                    row.sort_unstable();
                    row
                }));
                let root_id = inner.root + node_off;
                prod_count *= &inner.nodes[inner.root].count;
                merged_nodes.extend(inner.nodes);
                comp_roots.push(root_id);
            }
            b.tick(trial.work)?;
            if failed {
                return Ok(None);
            }
            let inner_root = if any_zero {
                merged_nodes.clear();
                merged_nodes.push(DNode {
                    count: BigUint::ZERO,
                    kind: DNodeKind::Zero,
                });
                0
            } else if comp_roots.is_empty() {
                merged_nodes.clear();
                merged_nodes.push(DNode {
                    count: BigUint::from(1u8),
                    kind: DNodeKind::One,
                });
                0
            } else if comp_roots.len() == 1 {
                comp_roots[0]
            } else {
                let id = merged_nodes.len();
                merged_nodes.push(DNode {
                    count: prod_count,
                    kind: DNodeKind::Product(comp_roots.into_boxed_slice()),
                });
                id
            };
            (
                merged_nodes,
                inner_root,
                ext_active_to_orig,
                ext_is_decision,
                orig_bin,
                orig_long,
            )
        };

    // Wrap with `forced_vis` and `free_vis` if non-empty (and if inner is non-Zero).
    let root = if nodes[inner_root].count == BigUint::ZERO {
        inner_root
    } else if !forced_vis.is_empty() || !free_vis.is_empty() {
        let count = &nodes[inner_root].count << free_vis.len();
        let id = nodes.len();
        nodes.push(DNode {
            count,
            kind: DNodeKind::Assign {
                forced: forced_vis.into_boxed_slice(),
                free: free_vis.into_boxed_slice(),
                child: inner_root,
            },
        });
        id
    } else {
        inner_root
    };

    let scopes = compute_scopes(&nodes, &ext_is_decision);
    let total = (BigUint::from(1u8) << visible.len()) - &nodes[root].count;
    Ok(Some(CompPlan {
        active_to_orig: ext_active_to_orig,
        is_decision: ext_is_decision,
        // Witness reconstruction of hidden vars is handled by `TotalCircuit`!
        clauses: Vec::new(),
        orig_bin,
        orig_long,
        td_rank: Vec::new(),
        can_branch: Vec::new(),
        nodes,
        root,
        complement: true,
        scopes,
        total,
    }))
}

/// Check if sorted `a` is a subset of sorted `b`.
fn is_sorted_subset(a: &[CLit], d: &[CLit]) -> bool {
    if a.len() > d.len() {
        return false;
    }
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < d.len() {
        if a[i] == d[j] {
            i += 1;
            j += 1;
        } else if a[i] > d[j] {
            j += 1;
        } else {
            return false;
        }
    }
    i == a.len()
}

/// Check if sorted clauses `a` and `d` resolve tautologically on pivot `pivot_a in a`.
fn resolves_taut(a: &[CLit], d: &[CLit], pivot_a: CLit) -> bool {
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < d.len() {
        let la = a[i];
        let ld = d[j];
        let va = lit_var(la);
        let vd = lit_var(ld);
        if va == vd {
            if la != pivot_a && (la ^ ld) == 1 {
                return true;
            }
            i += 1;
            j += 1;
        } else if va < vd {
            i += 1;
        } else {
            j += 1;
        }
    }
    false
}

/// Sound hidden-variable totality certificate via Subsumption + Hidden BCE +
/// Hidden BVE (`grow <= 0`) + Hidden-pivot Covered Clause Elimination (CCE).
/// Returns `Ok(true)` ONLY if `init_clauses` reduces to 0 clauses while preserving
/// exact existential projection `∃H. F(P, H)` for every `P ∈ {0,1}^|P|`.
fn is_hidden_total_bve_cce(
    n: usize,
    init_clauses: &[Vec<CLit>],
    projected: &[bool],
    b: &mut Budget,
) -> Res<bool> {
    let mut clauses: Vec<Vec<CLit>> = init_clauses.to_vec();
    let mut active: Vec<bool> = vec![true; clauses.len()];
    let mut live_count = clauses.len();
    let mut occ = vec![Vec::<usize>::new(); 2 * n];
    for (cid, c) in clauses.iter().enumerate() {
        b.tick(1 + c.len() as u64)?;
        for &l in c {
            occ[l as usize].push(cid);
        }
    }
    let stop = b.work + ((b.limits.max_work - b.work) / 8).min(2_000_000);

    let deactivate = |cid: usize, active: &mut [bool], live_count: &mut usize| {
        if active[cid] {
            active[cid] = false;
            *live_count -= 1;
        }
    };

    for _round in 0..64 {
        if live_count == 0 {
            return Ok(true);
        }
        if b.work >= stop {
            return Ok(false);
        }
        let mut progress = false;

        // 1. Subsumption (occurrence-indexed on minimum-frequency literal).
        for cid in 0..clauses.len() {
            if !active[cid] {
                continue;
            }
            if b.work >= stop {
                return Ok(false);
            }
            if clauses[cid].is_empty() {
                return Ok(false);
            }
            let min_l = *clauses[cid]
                .iter()
                .min_by_key(|&&l| occ[l as usize].len())
                .unwrap();
            let list = occ[min_l as usize].clone();
            b.tick(1 + list.len() as u64)?;
            for other in list {
                if other == cid || !active[other] {
                    continue;
                }
                if clauses[cid].len() <= clauses[other].len()
                    && is_sorted_subset(&clauses[cid], &clauses[other])
                {
                    deactivate(other, &mut active, &mut live_count);
                    progress = true;
                }
            }
        }
        if live_count == 0 {
            return Ok(true);
        }

        // 2. Hidden BCE pass.
        for cid in 0..clauses.len() {
            if !active[cid] {
                continue;
            }
            if b.work >= stop {
                return Ok(false);
            }
            let mut blocked = false;
            for &l in &clauses[cid] {
                if projected[lit_var(l)] {
                    continue;
                }
                let opp = &occ[lit_neg(l) as usize];
                let mut all_taut = true;
                b.tick(1)?;
                for &other in opp {
                    if !active[other] || other == cid {
                        continue;
                    }
                    b.tick(1)?;
                    if !resolves_taut(&clauses[cid], &clauses[other], l) {
                        all_taut = false;
                        break;
                    }
                }
                if all_taut {
                    blocked = true;
                    break;
                }
            }
            if blocked {
                deactivate(cid, &mut active, &mut live_count);
                progress = true;
            }
        }
        if live_count == 0 {
            return Ok(true);
        }

        // 3. Hidden BVE (`grow <= 0`, pure hidden literals eliminated immediately).
        for v in 0..n {
            if projected[v] {
                continue;
            }
            if b.work >= stop {
                return Ok(false);
            }
            let lp = mk_lit(v, true) as usize;
            let ln = mk_lit(v, false) as usize;
            occ[lp].retain(|&id| active[id]);
            occ[ln].retain(|&id| active[id]);
            let np = occ[lp].len();
            let nn = occ[ln].len();
            if np == 0 && nn == 0 {
                continue;
            }
            if np == 0 || nn == 0 {
                let list = if np > 0 {
                    occ[lp].clone()
                } else {
                    occ[ln].clone()
                };
                for id in list {
                    deactivate(id, &mut active, &mut live_count);
                }
                occ[lp].clear();
                occ[ln].clear();
                progress = true;
                continue;
            }
            if np * nn > 20 || np + nn > 14 {
                continue;
            }
            let pos_ids = occ[lp].clone();
            let neg_ids = occ[ln].clone();
            let limit_res = np + nn;
            let mut resolvents = Vec::<Vec<CLit>>::new();
            let mut ok_bve = true;
            'outer: for &pid in &pos_ids {
                for &nid in &neg_ids {
                    b.tick(1 + (clauses[pid].len() + clauses[nid].len()) as u64)?;
                    if resolves_taut(&clauses[pid], &clauses[nid], mk_lit(v, true)) {
                        continue;
                    }
                    let mut res = Vec::with_capacity(clauses[pid].len() + clauses[nid].len());
                    for &l in &clauses[pid] {
                        if lit_var(l) != v {
                            res.push(l);
                        }
                    }
                    for &l in &clauses[nid] {
                        if lit_var(l) != v {
                            res.push(l);
                        }
                    }
                    res.sort_unstable();
                    res.dedup();
                    if res.is_empty() {
                        return Ok(false);
                    }
                    if res.len() == 1 && projected[lit_var(res[0])] {
                        return Ok(false);
                    }
                    if res.len() > 16 || resolvents.len() >= limit_res {
                        ok_bve = false;
                        break 'outer;
                    }
                    if !resolvents.contains(&res) {
                        resolvents.push(res);
                    }
                }
            }
            if ok_bve {
                for id in pos_ids {
                    deactivate(id, &mut active, &mut live_count);
                }
                for id in neg_ids {
                    deactivate(id, &mut active, &mut live_count);
                }
                occ[lp].clear();
                occ[ln].clear();
                for res in resolvents {
                    let new_id = clauses.len();
                    for &l in &res {
                        occ[l as usize].push(new_id);
                    }
                    clauses.push(res);
                    active.push(true);
                    live_count += 1;
                }
                progress = true;
            }
        }
        if live_count == 0 {
            return Ok(true);
        }

        // Propagate any newly derived hidden unit clauses.
        let mut unit_q = Vec::<CLit>::new();
        for cid in 0..clauses.len() {
            if active[cid] && clauses[cid].len() == 1 {
                let u = clauses[cid][0];
                if projected[lit_var(u)] {
                    return Ok(false);
                }
                unit_q.push(u);
                deactivate(cid, &mut active, &mut live_count);
                progress = true;
            }
        }
        while let Some(u) = unit_q.pop() {
            let pos_list = occ[u as usize].clone();
            for id in pos_list {
                deactivate(id, &mut active, &mut live_count);
            }
            occ[u as usize].clear();
            let neg_u = lit_neg(u);
            let neg_list = occ[neg_u as usize].clone();
            occ[neg_u as usize].clear();
            for id in neg_list {
                if !active[id] {
                    continue;
                }
                clauses[id].retain(|&l| l != neg_u);
                if clauses[id].is_empty() {
                    return Ok(false);
                }
                if clauses[id].len() == 1 {
                    let nu = clauses[id][0];
                    if projected[lit_var(nu)] {
                        return Ok(false);
                    }
                    unit_q.push(nu);
                    deactivate(id, &mut active, &mut live_count);
                }
            }
        }
        if live_count == 0 {
            return Ok(true);
        }

        // 4. Hidden-pivot Covered Clause Elimination (CCE) once BCE/BVE stalls.
        if !progress && live_count <= 2048 {
            for list in occ.iter_mut().take(2 * n) {
                list.retain(|&id| active[id]);
            }
            for cid in 0..clauses.len() {
                if !active[cid] {
                    continue;
                }
                if b.work >= stop {
                    return Ok(false);
                }
                let mut ext = clauses[cid].clone();
                let mut eliminated = false;
                for _iter in 0..8 {
                    if ext.len() > 32 {
                        break;
                    }
                    let mut added = false;
                    let snap = ext.clone();
                    for &l in &snap {
                        if projected[lit_var(l)] {
                            continue;
                        }
                        let neg_l = lit_neg(l);
                        let opp = &occ[neg_l as usize];
                        let mut cov: Option<Vec<CLit>> = None;
                        let mut has_partner = false;
                        for &other in opp {
                            if !active[other] || other == cid {
                                continue;
                            }
                            b.tick(1)?;
                            if resolves_taut(&ext, &clauses[other], l) {
                                continue;
                            }
                            has_partner = true;
                            if let Some(ref mut cur) = cov {
                                cur.retain(|m| clauses[other].binary_search(m).is_ok());
                                if cur.is_empty() {
                                    break;
                                }
                            } else {
                                let mut init: Vec<CLit> = clauses[other]
                                    .iter()
                                    .copied()
                                    .filter(|&m| m != neg_l)
                                    .collect();
                                init.retain(|m| ext.binary_search(m).is_err());
                                cov = Some(init);
                                if cov.as_ref().is_some_and(Vec::is_empty) {
                                    break;
                                }
                            }
                        }
                        if !has_partner {
                            eliminated = true;
                            break;
                        }
                        if let Some(new_lits) = cov
                            && !new_lits.is_empty()
                        {
                            for m in new_lits {
                                if ext.binary_search(&m).is_err() {
                                    ext.push(m);
                                    added = true;
                                }
                            }
                            if added {
                                ext.sort_unstable();
                                break;
                            }
                        }
                    }
                    if eliminated || !added {
                        break;
                    }
                }
                if eliminated {
                    deactivate(cid, &mut active, &mut live_count);
                    progress = true;
                }
            }
        }
        if live_count == 0 {
            return Ok(true);
        }
        if !progress {
            return Ok(false);
        }
    }
    Ok(live_count == 0)
}

/// Padoa / Beth definability check: returns `Ok(true)` iff `target_var` is uniquely
/// determined by `projected` across all models of `clauses` (proved via UNSAT on
/// duplicated hidden variables with `target_copy1 = true` and `target_copy2 = false`).
fn verify_padoa_unique(
    n: usize,
    clauses: &[Vec<CLit>],
    projected: &[bool],
    target_var: usize,
    budget_cap: u64,
    b: &mut Budget,
) -> Res<bool> {
    let mut copy2 = vec![0usize; n];
    let mut next_v = n;
    for v in 0..n {
        if projected[v] {
            copy2[v] = v;
        } else {
            copy2[v] = next_v;
            next_v += 1;
        }
    }
    if next_v > b.limits.max_variables || 2 * clauses.len() + 3 > b.limits.max_clauses {
        return Ok(false);
    }
    let mut sat_clauses = Vec::with_capacity(2 * clauses.len() + 3);
    sat_clauses.push(vec![TRUE]);
    for c in clauses {
        sat_clauses.push(
            c.iter()
                .map(|&l| {
                    let s = (lit_var(l) + 2) as Lit;
                    if lit_pos(l) { s } else { -s }
                })
                .collect(),
        );
        sat_clauses.push(
            c.iter()
                .map(|&l| {
                    let s = (copy2[lit_var(l)] + 2) as Lit;
                    if lit_pos(l) { s } else { -s }
                })
                .collect(),
        );
    }
    sat_clauses.push(vec![(target_var + 2) as Lit]);
    sat_clauses.push(vec![-((copy2[target_var] + 2) as Lit)]);
    let mut sat = Sat::new(next_v + 1, sat_clauses);
    let cap = budget_cap.min((b.limits.max_work - b.work) / 4);
    Ok(sat.run_slice(b, cap)? == Search::Complete(Verdict::Unsat))
}

/// Case 4: Gate-Assertion Splitting via BVE+CCE Totality + Padoa Definability.
///
/// Finds a hidden Tseitin OR/AND gate literal `L` that also carries `1..=8` extra
/// assertion clauses `A` all containing `L`. If dropping `A` leaves `F_base` 100%
/// total over `P` (certified by sound hidden-variable Subsumption+BCE+BVE+CCE) AND
/// Padoa's SAT test proves `var(L)` is uniquely determined by `P` in `F_base`, then:
///   `M_P(F) = ({0,1}^P \ M_P(F_base & [!L])) ⊔ M_P(F & [!L])`.
fn try_case4_gate_assertion_split(
    n: usize,
    visible: &[usize],
    base_clauses: &[Vec<CLit>],
    projected: &[bool],
    isolated_units: &[CLit],
    b: &mut Budget,
) -> Res<Option<TotalCircuit>> {
    let mut occ = vec![Vec::<usize>::new(); 2 * n];
    let mut bin_map = HashMap::<(CLit, CLit), usize>::new();
    for (cid, c) in base_clauses.iter().enumerate() {
        b.tick(1 + c.len() as u64)?;
        for &l in c {
            occ[l as usize].push(cid);
        }
        if c.len() == 2 {
            bin_map.insert((c[0], c[1]), cid);
            bin_map.insert((c[1], c[0]), cid);
        }
    }

    let mut cands = Vec::<(usize, CLit, Vec<usize>)>::new();
    for (v, &is_proj) in projected.iter().enumerate().take(n) {
        if is_proj {
            continue;
        }
        for sign in [false, true] {
            let l = mk_lit(v, sign);
            let neg_l = lit_neg(l);
            if occ[neg_l as usize].len() != 1 {
                continue;
            }
            let def_cid = occ[neg_l as usize][0];
            let def_cl = &base_clauses[def_cid];
            if def_cl.len() < 3 {
                continue;
            }
            let mut gate_bins = Vec::with_capacity(def_cl.len() - 1);
            let mut all_gate = true;
            for &a in def_cl {
                if a == neg_l {
                    continue;
                }
                if let Some(&bcid) = bin_map.get(&(l, lit_neg(a))) {
                    gate_bins.push(bcid);
                } else {
                    all_gate = false;
                    break;
                }
            }
            if !all_gate {
                continue;
            }
            gate_bins.sort_unstable();
            let extra: Vec<usize> = occ[l as usize]
                .iter()
                .copied()
                .filter(|cid| gate_bins.binary_search(cid).is_err())
                .collect();
            if !extra.is_empty() && extra.len() <= 8 {
                cands.push((extra.len(), l, extra));
            }
        }
    }
    if cands.is_empty() {
        return Ok(None);
    }
    cands.sort_unstable_by_key(|&(len, l, _)| (len, l));

    for (_, l, extra) in cands.into_iter().take(4) {
        let mut is_extra = vec![false; base_clauses.len()];
        for cid in extra {
            is_extra[cid] = true;
        }
        let mut f_base = Vec::with_capacity(base_clauses.len());
        for (cid, c) in base_clauses.iter().enumerate() {
            if !is_extra[cid] {
                f_base.push(c.clone());
            }
        }
        if !is_hidden_total_bve_cce(n, &f_base, projected, b)? {
            continue;
        }
        if !verify_padoa_unique(n, &f_base, projected, lit_var(l), 500_000, b)? {
            continue;
        }
        let neg_l = lit_neg(l);
        let Some(neg_comp) = compile_complement_over_visible(n, visible, &f_base, neg_l, b)? else {
            continue;
        };
        let mut pos_clauses = base_clauses.to_vec();
        pos_clauses.push(vec![neg_l]);
        for &u in isolated_units {
            pos_clauses.push(vec![u]);
        }
        let Ok(pos_plan) = CdclPlan::compile(n, pos_clauses, projected, b) else {
            continue;
        };
        let neg_total = neg_comp.total.clone();
        let cn = neg_comp.nodes.len();
        let cw = cn * 2 + f_base.len();
        let neg_plan = CdclPlan {
            num_orig: n,
            free_projected: Vec::new(),
            undo: Vec::new(),
            components: vec![neg_comp],
            total: neg_total.clone(),
            node_count: cn,
            word_count: cw,
        };
        let mut fallback = f_base;
        fallback.push(vec![l]);
        for &u in isolated_units {
            fallback.push(vec![u]);
        }
        let total = &neg_total + &pos_plan.total;
        let nodes = cn + pos_plan.node_count;
        let words = cw + pos_plan.word_count;
        return Ok(Some(TotalCircuit {
            num_orig: n,
            visible: visible.to_vec(),
            undo: Vec::new(),
            fallback_clauses: fallback,
            neg_plan: Some(Box::new(neg_plan)),
            swap_comp: None,
            split_pos: Some(Box::new(pos_plan)),
            total,
            nodes,
            words,
        }));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn total_circuit_counts_and_unranks_bijectively() {
        // Inputs: a=0, b=1, c=2, d=3 (projected).
        // Hidden gates: g1 = a & b (var 4), g2 = c & d (var 5), out = g1 | g2 (var 6).
        // Require `out = true` -> projected count = 16 - 9 = 7.
        let clauses = vec![
            // g1 <-> (a & b)
            vec![mk_lit(4, false), mk_lit(0, true)],
            vec![mk_lit(4, false), mk_lit(1, true)],
            vec![mk_lit(4, true), mk_lit(0, false), mk_lit(1, false)],
            // g2 <-> (c & d)
            vec![mk_lit(5, false), mk_lit(2, true)],
            vec![mk_lit(5, false), mk_lit(3, true)],
            vec![mk_lit(5, true), mk_lit(2, false), mk_lit(3, false)],
            // out <-> (g1 | g2)
            vec![mk_lit(6, true), mk_lit(4, false)],
            vec![mk_lit(6, true), mk_lit(5, false)],
            vec![mk_lit(6, false), mk_lit(4, true), mk_lit(5, true)],
            // assert out
            vec![mk_lit(6, true)],
        ];
        let projected = [true, true, true, true, false, false, false];
        let mut b = Budget {
            limits: Limits::default(),
            start: Instant::now(),
            work: 0,
            time_check_in: 0,
        };
        let circuit = try_total_circuit(7, &clauses, &projected, &mut b)
            .expect("compile ok")
            .expect("detected total circuit");
        assert_eq!(circuit.total, BigUint::from(7u8));
        let mut seen = HashSet::new();
        for r in 0..7u8 {
            let mut bits = vec![false; 7];
            circuit.unrank(&BigUint::from(r), &mut bits);
            for c in &clauses {
                assert!(
                    c.iter().any(|&l| bits[lit_var(l)] == lit_pos(l)),
                    "rank {r} violates clause {c:?}: {bits:?}"
                );
            }
            assert!(seen.insert(bits[..4].to_vec()), "duplicate projected tuple");
        }
        assert_eq!(seen.len(), 7);
    }
}
