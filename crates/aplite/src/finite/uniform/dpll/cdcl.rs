//! CDCL + Component-Caching Decision-DNNF compiler for exact projected model
//! counting and uniform sampling (`unrank`).
//!
//! Features:
//! - Flat clause arena + binary implication lists + 2-watched literals with blockers.
//! - 1-UIP conflict learning + VSIDS + Golden-Invariant non-chronological backjumping.
//! - Zero-allocation timestamp BFS dynamic component decomposition.
//! - Tree-decomposition-guided VSADS decision heuristic.
//! - Exact compact `(active_vars, active_long_clauses)` component cache.
//! - Projected 64-bit word truth-table leaf (`<= 12` variables) and GF(2) parity solver.
//! - Exact positive and complement Decision-DNNF unranking + deterministic witness completion.
use super::indep::minimize_support;
use super::preprocess::{CLit, UndoStep, lit_neg, lit_pos, lit_var, mk_lit, preprocess};
use super::td::TreeDecomp;
use super::*;

#[derive(Clone, Copy)]
struct Watch {
    clause: u32,
    blocker: CLit,
}

#[derive(Clone, Copy)]
enum Reason {
    Decision,
    /// Proven level-0 unit clause: zero antecedents during conflict analysis.
    Unit,
    Binary(CLit),
    Clause(u32),
}

enum Conflict {
    Binary(CLit, CLit),
    Clause(u32),
}

pub(super) struct ParityPivot {
    pub(super) index: u32,
    pub(super) rhs: bool,
    pub(super) others: Box<[u32]>,
}

pub(super) enum DNodeKind {
    Zero,
    One,
    Words {
        vars: Box<[u32]>,
        allowed: Box<[u64]>,
    },
    /// Compact count-only leaf (either a `9..=12`-var word leaf or a collapsed subtree
    /// created when storage approaches limits). Unranking reconstructs deterministically
    /// along the single selected rank path.
    Recompute {
        vars: Box<[u32]>,
        clauses: Box<[u32]>,
    },
    Parity {
        free: Box<[u32]>,
        pivots: Box<[ParityPivot]>,
    },
    Local(Box<super::local::Tree>),
    Separate(Box<super::separate::Tables>),
    Sat2(Box<super::sat2::Sat2Plan>),
    Monotone(Box<super::monotone::MonotonePlan>),
    ClauseCut(Box<super::clause_cut::ClauseCutPlan>),
    TwinCut(Box<super::twin_cut::TwinCutPlan>),
    SmallCnf(Box<super::small_cnf::SmallCnfPlan>),
    SmallAllDec(Box<super::small_all_dec::SmallAllDecPlan>),
    Assign {
        forced: Box<[CLit]>,
        free: Box<[u32]>,
        child: usize,
    },
    Choice {
        var: u32,
        low: usize,
        high: usize,
    },
    Product(Box<[usize]>),
}

pub(super) struct DNode {
    pub(super) count: BigUint,
    pub(super) kind: DNodeKind,
}

pub(super) struct CompPlan {
    pub(super) active_to_orig: Vec<usize>,
    pub(super) is_decision: Vec<bool>,
    /// Retained when `is_decision` does not cover every active variable (for BCP/CDCL
    /// witness completion) or when `Recompute` leaves exist.
    pub(super) clauses: Vec<Vec<CLit>>,
    /// Original binary clauses and long clauses (indexed by `Recompute::clauses`),
    /// retained only when the DAG contains at least one `DNodeKind::Recompute` node.
    pub(super) orig_bin: Vec<(CLit, CLit)>,
    pub(super) orig_long: Vec<Vec<CLit>>,
    /// Tree-decomposition elimination rank per active variable (retained when `Recompute` exists).
    pub(super) td_rank: Vec<u32>,
    /// Variables eligible for disjoint branching/summing (`is_decision` plus deterministic
    /// hidden gates; retained when `Recompute` exists and differs from `is_decision`).
    pub(super) can_branch: Vec<bool>,
    pub(super) nodes: Vec<DNode>,
    pub(super) root: usize,
    /// When `true`, this plan represents the exact complement over all `is_decision`
    /// variables (`total = 2^|I| - nodes[root].count`).
    pub(super) complement: bool,
    /// Per-node sorted decision-variable scope, populated only when `complement == true`.
    pub(super) scopes: Vec<Box<[u32]>>,
    pub(super) total: BigUint,
}

pub(super) struct CdclPlan {
    pub(super) num_orig: usize,
    pub(super) free_projected: Vec<usize>,
    pub(super) undo: Vec<UndoStep>,
    pub(super) components: Vec<CompPlan>,
    pub(super) total: BigUint,
    pub(super) node_count: usize,
    pub(super) word_count: usize,
}

const ZERO_NODE: usize = 0;
const ONE_NODE: usize = 1;

fn luby(mut i: u64) -> u64 {
    if i == 0 {
        return 1;
    }
    let mut size = 1u64;
    let mut seq = 0u32;
    while size < i {
        seq += 1;
        size = 2 * size + 1;
    }
    while size != i {
        let half = size >> 1;
        if i > half {
            i -= half;
        }
        size = half;
        seq -= 1;
    }
    1u64 << seq
}

#[derive(Debug)]
enum SolveErr {
    Budget(String),
    /// Golden Backjump Invariant: a sound learned clause is completely falsified
    /// by `trail[..=level]`, so every branch below `level` has 0 solutions.
    Backjump(usize),
}

impl From<String> for SolveErr {
    fn from(s: String) -> Self {
        Self::Budget(s)
    }
}

struct Solver<'a> {
    b: &'a mut Budget,
    n: usize,
    is_decision: Vec<bool>,
    /// Variables eligible for exact disjoint branching & DP summing (`is_decision` union
    /// hidden gates proven deterministically defined by `is_decision`).
    can_branch: Vec<bool>,
    all_decision: bool,

    // Clause database: original binary clauses precede learned binary clauses in `bin_impl`.
    bin_impl: Vec<Vec<CLit>>,
    orig_bin_count: Vec<usize>,
    /// Flat undirected binary-adjacency bitset (`n * bin_words`) for fast bitset BFS
    /// component discovery when `n <= 1024` and original binary clauses are dense.
    orig_bin_adj: Vec<u64>,
    bin_words: usize,
    bfs_queue: Vec<usize>,

    // Flat arena for long clauses (len >= 3): original clauses are `0..num_orig_long`.
    lits: Vec<CLit>,
    clause_meta: Vec<(u32, u32)>,
    clause_lbd: Vec<u16>,
    clause_active: Vec<bool>,
    num_orig_long: usize,
    watches: Vec<Vec<Watch>>,
    learned_count: usize,
    active_learned: usize,
    next_reduce: usize,
    reduce_step: usize,
    learned_cap: usize,

    // Trail & CDCL state.
    vals: Vec<i8>,
    trail: Vec<CLit>,
    trail_lim: Vec<usize>,
    levels: Vec<u32>,
    reasons: Vec<Reason>,
    qhead: usize,

    // Conflict analysis scratch & VSIDS.
    seen_mark: Vec<u32>,
    seen_stamp: u32,
    lbd_mark: Vec<u32>,
    lbd_stamp: u32,
    vsids: Vec<f64>,
    vsids_inc: f64,
    phase: Vec<bool>,

    // Tree decomposition guidance.
    td_dist: Vec<u32>,
    td_rank: Vec<u32>,
    td_max_dist: u32,
    td_width: usize,

    // Component discovery union-find & scratch (zero dead-clause scans).
    uf_parent: Vec<u32>,
    var_slot: Vec<u32>,
    var_bin_deg: Vec<u32>,
    var_long_deg: Vec<u32>,
    var_pos_score: Vec<u32>,
    var_neg_score: Vec<u32>,
    occ_pol: Vec<u8>,
    comp_id_map: Vec<u32>,

    // Decision-DNNF nodes & exact compact component cache.
    nodes: Vec<DNode>,
    words: usize,
    cache: HashMap<Box<[u64]>, (usize, u32)>,
    count_cache: HashMap<Box<[u64]>, (BigUint, u32)>,
    cache_words: usize,
    cache_limit: usize,
    /// Undo journal of newly inserted cache keys while any active `Branch` has unchecked
    /// sibling components (prevents CDCL learned-clause cache poisoning on UNSAT trails).
    cache_journal: Vec<(bool, Box<[u64]>)>,
    unchecked_siblings: usize,
    allow_recompute: bool,
    node_soft_1: usize,
    node_soft_2: usize,
    word_soft_1: usize,
    word_soft_2: usize,

    // Adaptive CDCL SAT-check & witness cache to escape UNSAT subtrees fast.
    conflicts_seen: u64,
    next_sat_check: u64,
    unsat_streak: u32,
    last_witness: Vec<i8>,

    // Unit clauses learned at decision level 0 during search.
    learned_units: Vec<CLit>,
    unit_vals: Vec<i8>,
}

impl<'a> Solver<'a> {
    fn new(
        n: usize,
        is_decision: Vec<bool>,
        clauses: &[Vec<CLit>],
        td: Option<TreeDecomp>,
        b: &'a mut Budget,
    ) -> Res<Self> {
        let mut bin_impl = vec![Vec::<CLit>::new(); 2 * n];
        let mut lits = Vec::new();
        let mut clause_meta = Vec::new();
        let mut watches = vec![Vec::<Watch>::new(); 2 * n];

        for c in clauses {
            b.tick(1 + c.len() as u64)?;
            if c.len() == 2 {
                let (a, d) = (c[0], c[1]);
                bin_impl[lit_neg(a) as usize].push(d);
                bin_impl[lit_neg(d) as usize].push(a);
            } else if c.len() >= 3 {
                let cid = clause_meta.len() as u32;
                let start = lits.len() as u32;
                lits.extend_from_slice(c);
                clause_meta.push((start, c.len() as u32));
                watches[c[0] as usize].push(Watch {
                    clause: cid,
                    blocker: c[1],
                });
                watches[c[1] as usize].push(Watch {
                    clause: cid,
                    blocker: c[0],
                });
            }
        }
        let orig_bin_count: Vec<usize> = bin_impl.iter().map(Vec::len).collect();
        let total_orig_bin: usize = orig_bin_count.iter().sum();
        let (orig_bin_adj, bin_words) = if n <= 1024 && total_orig_bin >= 6 * n {
            let bw = n.div_ceil(64);
            let mut adj = vec![0u64; n * bw];
            for u in 0..n {
                for sign in [false, true] {
                    let l = mk_lit(u, sign) as usize;
                    for &other in &bin_impl[l] {
                        let w = lit_var(other);
                        adj[u * bw + (w >> 6)] |= 1u64 << (w & 63);
                    }
                }
            }
            (adj, bw)
        } else {
            (Vec::new(), 0)
        };
        let num_orig_long = clause_meta.len();

        let (td_dist, td_rank, td_max_dist, td_width) = if let Some(td) = td {
            let mut rank = vec![0u32; n];
            for (pos, &v) in td.order.iter().enumerate() {
                rank[v] = pos as u32;
            }
            (td.dist, rank, td.max_dist.max(1), td.width)
        } else {
            (vec![0u32; n], (0..n as u32).collect(), 1, usize::MAX)
        };

        let mut nodes = Vec::with_capacity(1024);
        nodes.push(DNode {
            count: BigUint::ZERO,
            kind: DNodeKind::Zero,
        });
        nodes.push(DNode {
            count: BigUint::from(1u8),
            kind: DNodeKind::One,
        });

        let cache_limit = b.limits.max_clauses.saturating_mul(4).min(8_000_000);
        let learned_cap = (b.limits.max_clauses / 4).clamp(4096, 131_072);
        let node_soft_1 = b.limits.max_terms / 3;
        let node_soft_2 = (b.limits.max_terms / 4).saturating_mul(3);
        let word_soft_1 = b.limits.max_clauses / 3;
        let word_soft_2 = (b.limits.max_clauses / 4).saturating_mul(3);

        let all_decision = is_decision.iter().all(|&d| d);
        let can_branch = is_decision.clone();
        Ok(Self {
            b,
            n,
            is_decision,
            can_branch,
            all_decision,
            bin_impl,
            orig_bin_count,
            orig_bin_adj,
            bin_words,
            bfs_queue: Vec::with_capacity(n.min(1024)),
            lits,
            clause_meta,
            clause_lbd: Vec::new(),
            clause_active: Vec::new(),
            num_orig_long,
            watches,
            learned_count: 0,
            active_learned: 0,
            next_reduce: 1200,
            reduce_step: 800,
            learned_cap,
            vals: vec![0; n],
            trail: Vec::with_capacity(n),
            trail_lim: Vec::with_capacity(256),
            levels: vec![0; n],
            reasons: vec![Reason::Decision; n],
            qhead: 0,
            seen_mark: vec![0; n],
            seen_stamp: 0,
            lbd_mark: vec![0; n + 2],
            lbd_stamp: 0,
            vsids: vec![0.0; n],
            vsids_inc: 1.0,
            phase: vec![false; n],
            td_dist,
            td_rank,
            td_max_dist,
            td_width,
            uf_parent: Vec::with_capacity(n),
            var_slot: vec![u32::MAX; n],
            var_bin_deg: vec![0; n],
            var_long_deg: vec![0; n],
            var_pos_score: vec![0; n],
            var_neg_score: vec![0; n],
            occ_pol: vec![0; n],
            comp_id_map: Vec::with_capacity(n),
            nodes,
            words: 0,
            cache: HashMap::new(),
            count_cache: HashMap::new(),
            cache_words: 0,
            cache_limit,
            cache_journal: Vec::new(),
            unchecked_siblings: 0,
            allow_recompute: true,
            node_soft_1,
            node_soft_2,
            word_soft_1,
            word_soft_2,
            conflicts_seen: 0,
            next_sat_check: 16,
            unsat_streak: 0,
            last_witness: Vec::new(),
            learned_units: Vec::new(),
            unit_vals: vec![0; n],
        })
    }

    #[inline]
    fn lit_val(&self, lit: CLit) -> i8 {
        let v = self.vals[lit_var(lit)];
        if lit_pos(lit) { v } else { -v }
    }

    #[inline]
    fn enqueue(&mut self, lit: CLit, reason: Reason) -> bool {
        let v = lit_var(lit);
        let want = if lit_pos(lit) { 1i8 } else { -1i8 };
        if self.vals[v] != 0 {
            return self.vals[v] == want;
        }
        self.vals[v] = want;
        self.levels[v] = self.trail_lim.len() as u32;
        self.reasons[v] = reason;
        self.trail.push(lit);
        true
    }

    fn push_level(&mut self) {
        self.trail_lim.push(self.trail.len());
    }

    fn backtrack(&mut self, target_level: usize) {
        if self.trail_lim.len() <= target_level {
            return;
        }
        let keep = self.trail_lim[target_level];
        for &lit in self.trail[keep..].iter().rev() {
            let v = lit_var(lit);
            self.phase[v] = lit_pos(lit);
            self.vals[v] = 0;
            self.levels[v] = 0;
            self.reasons[v] = Reason::Decision;
        }
        self.trail.truncate(keep);
        self.trail_lim.truncate(target_level);
        self.qhead = self.qhead.min(keep);
    }

    fn backtrack_probe(&mut self, target_level: usize) {
        if self.trail_lim.len() <= target_level {
            return;
        }
        let keep = self.trail_lim[target_level];
        for &lit in self.trail[keep..].iter().rev() {
            let v = lit_var(lit);
            self.vals[v] = 0;
            self.levels[v] = 0;
            self.reasons[v] = Reason::Decision;
        }
        self.trail.truncate(keep);
        self.trail_lim.truncate(target_level);
        self.qhead = self.qhead.min(keep);
    }

    fn propagate(&mut self) -> Res<Option<Conflict>> {
        while self.qhead < self.trail.len() {
            let p = self.trail[self.qhead];
            self.qhead += 1;

            // 1. Binary implications: `p => q` (clause `!p v q`).
            let bins = &self.bin_impl[p as usize];
            if !bins.is_empty() {
                self.b.tick(bins.len() as u64)?;
                for i in 0..bins.len() {
                    let q = self.bin_impl[p as usize][i];
                    let vq = self.lit_val(q);
                    if vq < 0 {
                        return Ok(Some(Conflict::Binary(lit_neg(p), q)));
                    }
                    if vq == 0 {
                        self.enqueue(q, Reason::Binary(lit_neg(p)));
                    }
                }
            }

            // 2. Watched long clauses watching `!p`.
            let watch_lit = lit_neg(p);
            let wlen = self.watches[watch_lit as usize].len();
            if wlen == 0 {
                continue;
            }
            let mut ws = std::mem::take(&mut self.watches[watch_lit as usize]);
            let mut retained = 0usize;
            let mut conflict = None;
            for pos in 0..ws.len() {
                let w = ws[pos];
                if self.lit_val(w.blocker) > 0 {
                    ws[retained] = w;
                    retained += 1;
                    continue;
                }
                self.b.tick(1)?;
                let (start, len) = self.clause_meta[w.clause as usize];
                let s = start as usize;
                let end = s + len as usize;
                if self.lits[s] == watch_lit {
                    self.lits.swap(s, s + 1);
                }
                let first = self.lits[s];
                if self.lit_val(first) > 0 {
                    ws[retained] = Watch {
                        clause: w.clause,
                        blocker: first,
                    };
                    retained += 1;
                    continue;
                }
                let mut found = None;
                for k in (s + 2)..end {
                    self.b.tick(1)?;
                    if self.lit_val(self.lits[k]) >= 0 {
                        found = Some(k);
                        break;
                    }
                }
                if let Some(k) = found {
                    let new_watch = self.lits[k];
                    self.lits.swap(s + 1, k);
                    self.watches[new_watch as usize].push(Watch {
                        clause: w.clause,
                        blocker: first,
                    });
                    continue;
                }
                ws[retained] = Watch {
                    clause: w.clause,
                    blocker: first,
                };
                retained += 1;
                if !self.enqueue(first, Reason::Clause(w.clause)) {
                    let rest = ws.len() - pos - 1;
                    ws.copy_within(pos + 1.., retained);
                    ws.truncate(retained + rest);
                    conflict = Some(Conflict::Clause(w.clause));
                    break;
                }
            }
            if conflict.is_none() {
                ws.truncate(retained);
            }
            self.watches[watch_lit as usize] = ws;
            if let Some(c) = conflict {
                return Ok(Some(c));
            }
        }
        Ok(None)
    }

    fn bump_var(&mut self, v: usize) {
        self.vsids[v] += self.vsids_inc;
        if self.vsids[v] > 1e100 {
            for x in &mut self.vsids {
                *x *= 1e-100;
            }
            self.vsids_inc *= 1e-100;
        }
    }

    /// Standard 1-UIP conflict analysis at the current decision level.
    /// If `stop_at_one` is true, stops when 1 literal at `cur_level` remains (1-UIP);
    /// if `unresolved` reaches 0 (e.g. from an implied literal or level-0 unit), returns
    /// `(learned, max_l, true)` signaling a true Golden Backjump.
    /// If `stop_at_one` is false (used at a decision-less guard level), resolves ALL
    /// literals at `cur_level`, yielding a clause completely falsified at `< cur_level`.
    fn analyze(&mut self, conflict: Conflict, stop_at_one: bool) -> Res<(Vec<CLit>, usize, bool)> {
        let cur_level = self.trail_lim.len() as u32;
        if cur_level == 0 {
            return Ok((Vec::new(), 0, true));
        }
        self.seen_stamp = self.seen_stamp.wrapping_add(1);
        if self.seen_stamp == 0 {
            self.seen_mark.fill(0);
            self.seen_stamp = 1;
        }
        let stamp = self.seen_stamp;
        let mut learned = if stop_at_one { vec![0u32] } else { Vec::new() };
        let mut unresolved = 0usize;

        let process_lit =
            |this: &mut Self, q: CLit, learned: &mut Vec<CLit>, unresolved: &mut usize| {
                let v = lit_var(q);
                if this.seen_mark[v] == stamp || this.levels[v] == 0 {
                    return;
                }
                this.seen_mark[v] = stamp;
                this.bump_var(v);
                if this.levels[v] == cur_level {
                    *unresolved += 1;
                } else {
                    learned.push(q);
                }
            };

        match conflict {
            Conflict::Binary(a, d) => {
                self.b.tick(2)?;
                process_lit(self, a, &mut learned, &mut unresolved);
                process_lit(self, d, &mut learned, &mut unresolved);
            }
            Conflict::Clause(cid) => {
                let (start, len) = self.clause_meta[cid as usize];
                self.b.tick(len as u64)?;
                for k in start as usize..(start + len) as usize {
                    let q = self.lits[k];
                    process_lit(self, q, &mut learned, &mut unresolved);
                }
            }
        }

        let mut cursor = self.trail.len();
        let target = usize::from(stop_at_one);
        while unresolved > target {
            let p = loop {
                cursor -= 1;
                let p = self.trail[cursor];
                if self.seen_mark[lit_var(p)] == stamp {
                    break p;
                }
            };
            let v = lit_var(p);
            self.seen_mark[v] = 0;
            unresolved -= 1;
            match self.reasons[v] {
                Reason::Unit => {
                    // Proven level-0 unit: zero antecedents, continue resolving!
                }
                Reason::Decision => {
                    debug_assert!(stop_at_one, "stop_at_one=false hit Reason::Decision");
                    break;
                }
                Reason::Binary(other) => {
                    self.b.tick(1)?;
                    process_lit(self, other, &mut learned, &mut unresolved);
                }
                Reason::Clause(cid) => {
                    let (start, len) = self.clause_meta[cid as usize];
                    self.b.tick(len as u64)?;
                    for k in (start as usize + 1)..(start + len) as usize {
                        let q = self.lits[k];
                        process_lit(self, q, &mut learned, &mut unresolved);
                    }
                }
            }
        }

        if stop_at_one && unresolved > 0 {
            let p = loop {
                cursor -= 1;
                let p = self.trail[cursor];
                if self.seen_mark[lit_var(p)] == stamp {
                    break p;
                }
            };
            learned[0] = lit_neg(p);
            // Local learned-clause minimization (MiniSat recursive self-subsumption).
            if learned.len() > 2 {
                let mut lvl_mask = 0u64;
                for &q in &learned[1..] {
                    lvl_mask |= 1u64 << (self.levels[lit_var(q)] & 63);
                }
                let mut write = 1usize;
                let mut check_stack = Vec::<usize>::new();
                let mut added_marks = Vec::<usize>::new();
                for read in 1..learned.len() {
                    let q = learned[read];
                    let vq = lit_var(q);
                    let redundant = match self.reasons[vq] {
                        Reason::Decision => false,
                        Reason::Unit => true,
                        Reason::Binary(_) | Reason::Clause(_) => {
                            check_stack.clear();
                            added_marks.clear();
                            check_stack.push(vq);
                            let mut ok = true;
                            while let Some(u) = check_stack.pop() {
                                match self.reasons[u] {
                                    Reason::Decision => {
                                        ok = false;
                                        break;
                                    }
                                    Reason::Unit => {}
                                    Reason::Binary(other) => {
                                        let w = lit_var(other);
                                        let lw = self.levels[w];
                                        if lw > 0 && self.seen_mark[w] != stamp {
                                            if (lvl_mask & (1u64 << (lw & 63))) == 0 {
                                                ok = false;
                                                break;
                                            }
                                            self.seen_mark[w] = stamp;
                                            added_marks.push(w);
                                            check_stack.push(w);
                                        }
                                    }
                                    Reason::Clause(cid) => {
                                        let (st, ln) = self.clause_meta[cid as usize];
                                        self.b.tick(ln as u64)?;
                                        for k in (st as usize + 1)..(st + ln) as usize {
                                            let w = lit_var(self.lits[k]);
                                            let lw = self.levels[w];
                                            if lw > 0 && self.seen_mark[w] != stamp {
                                                if (lvl_mask & (1u64 << (lw & 63))) == 0 {
                                                    ok = false;
                                                    break;
                                                }
                                                self.seen_mark[w] = stamp;
                                                added_marks.push(w);
                                                check_stack.push(w);
                                            }
                                        }
                                        if !ok {
                                            break;
                                        }
                                    }
                                }
                            }
                            if !ok {
                                for w in added_marks.drain(..) {
                                    self.seen_mark[w] = 0;
                                }
                            }
                            ok
                        }
                    };
                    if !redundant {
                        learned[write] = q;
                        write += 1;
                    }
                }
                learned.truncate(write);
            }
            let bt = learned
                .iter()
                .skip(1)
                .map(|&q| self.levels[lit_var(q)] as usize)
                .max()
                .unwrap_or(0);
            if learned.len() > 2 {
                let k = (1..learned.len())
                    .max_by_key(|&i| self.levels[lit_var(learned[i])])
                    .unwrap();
                learned.swap(1, k);
            }
            self.vsids_inc /= 0.95;
            Ok((learned, bt, false))
        } else {
            if stop_at_one {
                // `unresolved == 0`: drop the dummy `learned[0]` placeholder.
                learned.remove(0);
            }
            let max_l = learned
                .iter()
                .map(|&q| self.levels[lit_var(q)] as usize)
                .max()
                .unwrap_or(0);
            if learned.len() > 2 {
                for i in 0..2 {
                    let k = (i..learned.len())
                        .max_by_key(|&j| self.levels[lit_var(learned[j])])
                        .unwrap();
                    learned.swap(i, k);
                }
            }
            self.vsids_inc /= 0.95;
            Ok((learned, max_l, true))
        }
    }

    fn compute_lbd(&mut self, learned: &[CLit]) -> u16 {
        self.lbd_stamp = self.lbd_stamp.wrapping_add(1);
        if self.lbd_stamp == 0 {
            self.lbd_mark.fill(0);
            self.lbd_stamp = 1;
        }
        let stamp = self.lbd_stamp;
        let mut lbd = 0u16;
        for &l in learned {
            let lvl = self.levels[lit_var(l)] as usize;
            if lvl < self.lbd_mark.len() {
                if self.lbd_mark[lvl] != stamp {
                    self.lbd_mark[lvl] = stamp;
                    lbd = lbd.saturating_add(1);
                }
            } else {
                lbd = lbd.saturating_add(1);
            }
        }
        lbd.max(1)
    }

    /// Detach watches of the worst half of non-locked, non-glue learned long clauses.
    /// Clause storage in `self.lits` / `self.clause_meta` remains immutable so every
    /// stored `Reason::Clause(cid)` on trails or search frames stays valid.
    fn reduce_learned_db(&mut self) -> Res<()> {
        let num_orig = self.num_orig_long as u32;
        let mut locked = Vec::<usize>::new();
        for &lit in &self.trail {
            if let Reason::Clause(cid) = self.reasons[lit_var(lit)]
                && cid >= num_orig
            {
                locked.push((cid - num_orig) as usize);
            }
        }
        locked.sort_unstable();
        locked.dedup();
        let mut cands = Vec::<(u16, u32, usize)>::new();
        for (idx, &act) in self.clause_active.iter().enumerate() {
            if !act {
                continue;
            }
            let lbd = self.clause_lbd[idx];
            if lbd <= 2 || locked.binary_search(&idx).is_ok() {
                continue;
            }
            let len = self.clause_meta[self.num_orig_long + idx].1;
            cands.push((lbd, len, idx));
        }
        if cands.len() < 256 {
            self.next_reduce = self.active_learned + self.reduce_step;
            return Ok(());
        }
        cands.sort_unstable_by(|a, b| b.cmp(a));
        let drop_n = cands.len() / 2;
        for &(_, _, idx) in &cands[..drop_n] {
            self.clause_active[idx] = false;
            self.active_learned -= 1;
        }
        let mut scanned = 0u64;
        for ws in &mut self.watches {
            scanned += ws.len() as u64;
            ws.retain(|w| {
                w.clause < num_orig || self.clause_active[(w.clause - num_orig) as usize]
            });
        }
        self.b.tick(1 + scanned)?;
        self.reduce_step = (self.reduce_step + 500).min(4000);
        self.next_reduce = self.active_learned + self.reduce_step;
        Ok(())
    }

    fn add_learned_clause(&mut self, learned: &[CLit]) -> Option<u32> {
        if learned.is_empty() {
            return None;
        }
        if learned.len() == 1 {
            let u = learned[0];
            let v = lit_var(u);
            if self.unit_vals[v] == 0 {
                self.unit_vals[v] = if lit_pos(u) { 1 } else { -1 };
                self.learned_units.push(u);
            }
            return None;
        }
        if self.learned_count >= self.learned_cap {
            return None;
        }
        self.learned_count += 1;
        if learned.len() == 2 {
            let (a, d) = (learned[0], learned[1]);
            let na = lit_neg(a) as usize;
            let nd = lit_neg(d) as usize;
            if !self.bin_impl[na].contains(&d) {
                self.bin_impl[na].push(d);
                self.bin_impl[nd].push(a);
            }
            return None;
        }
        let lbd = self.compute_lbd(learned);
        let cid = self.clause_meta.len() as u32;
        let start = self.lits.len() as u32;
        self.lits.extend_from_slice(learned);
        self.clause_meta.push((start, learned.len() as u32));
        self.clause_lbd.push(lbd);
        self.clause_active.push(true);
        self.active_learned += 1;
        self.watches[learned[0] as usize].push(Watch {
            clause: cid,
            blocker: learned[1],
        });
        self.watches[learned[1] as usize].push(Watch {
            clause: cid,
            blocker: learned[0],
        });
        Some(cid)
    }

    fn push_node(&mut self, count: BigUint, kind: DNodeKind) -> Res<usize> {
        self.b.tick(1)?;
        self.words += count.bits().div_ceil(64) as usize;
        if self.nodes.len() >= self.b.limits.max_terms || self.words > self.b.limits.max_clauses {
            return Err("uniform counting storage limit exceeded".into());
        }
        let id = self.nodes.len();
        self.nodes.push(DNode { count, kind });
        Ok(id)
    }

    fn witness_matches_trail(&self, comp_vars: &[u32]) -> bool {
        if self.last_witness.len() != self.n {
            return false;
        }
        if !self.trail.iter().all(|&lit| {
            let v = lit_var(lit);
            let want = if lit_pos(lit) { 1i8 } else { -1i8 };
            self.last_witness[v] == want
        }) {
            return false;
        }
        comp_vars
            .iter()
            .all(|&v| self.last_witness[v as usize] != 0)
    }

    fn evict_cache(&mut self) {
        // Drop unhit entries first; if still over 2/3 capacity, age hit counts and prune again.
        self.count_cache.retain(|_, (_, hits)| *hits > 0);
        self.cache.retain(|_, (_, hits)| *hits > 0);
        let recompute = |cache: &HashMap<Box<[u64]>, (usize, u32)>,
                         cc: &HashMap<Box<[u64]>, (BigUint, u32)>|
         -> usize {
            let w1: usize = cache.keys().map(|k| k.len() + 2).sum();
            let w2: usize = cc
                .iter()
                .map(|(k, (c, _))| k.len() + 2 + c.bits().div_ceil(64) as usize)
                .sum();
            w1 + w2
        };
        self.cache_words = recompute(&self.cache, &self.count_cache);
        if self.cache_words * 3 > self.cache_limit * 2 {
            self.count_cache.retain(|_, (_, hits)| {
                *hits >>= 1;
                *hits > 0
            });
            self.cache.retain(|_, (_, hits)| {
                *hits >>= 1;
                *hits > 0
            });
            self.cache_words = recompute(&self.cache, &self.count_cache);
        }
        if self.cache_words * 4 > self.cache_limit * 3 {
            self.count_cache.clear();
            let mut thresh = 1u32;
            while self.cache_words * 4 > self.cache_limit * 3 && !self.cache.is_empty() {
                self.cache.retain(|_, (_, hits)| *hits > thresh);
                thresh = thresh.saturating_mul(2).max(2);
                self.cache_words = recompute(&self.cache, &self.count_cache);
            }
        }
    }

    fn rollback_cache(&mut self, mark: usize) {
        while self.cache_journal.len() > mark {
            let (is_count, key) = self.cache_journal.pop().unwrap();
            if is_count {
                if let Some((cnt, _)) = self.count_cache.remove(&key) {
                    let cost = key.len() + 2 + cnt.bits().div_ceil(64) as usize;
                    self.cache_words = self.cache_words.saturating_sub(cost);
                }
            } else if self.cache.remove(&key).is_some() {
                let cost = key.len() + 2;
                self.cache_words = self.cache_words.saturating_sub(cost);
            }
        }
    }

    fn cache_put(&mut self, key: Box<[u64]>, id: usize) {
        let cost = key.len() + 2;
        if self.cache_words + cost > self.cache_limit {
            self.evict_cache();
        }
        if self.cache_words + cost <= self.cache_limit && !self.cache.contains_key(&key) {
            if self.unchecked_siblings > 0 {
                self.cache_journal.push((false, key.clone()));
            }
            self.cache.insert(key, (id, 0));
            self.cache_words += cost;
        }
    }

    fn count_cache_put(&mut self, key: Box<[u64]>, cnt: BigUint) {
        let cost = key.len() + 2 + cnt.bits().div_ceil(64) as usize;
        if self.cache_words + cost > self.cache_limit {
            self.evict_cache();
        }
        if self.cache_words + cost <= self.cache_limit && !self.count_cache.contains_key(&key) {
            if self.unchecked_siblings > 0 {
                self.cache_journal.push((true, key.clone()));
            }
            self.count_cache.insert(key, (cnt, 0));
            self.cache_words += cost;
        }
    }

    /// Check satisfiability of a component using integrated CDCL on a decision-less guard
    /// level. When `work_cap < u64::MAX`, returns `Ok(None)` if the probe budget runs out;
    /// returns `Ok(Some(true))` on SAT (caching the witness), `Err(Backjump(max_l))` on UNSAT.
    fn check_sat_component(
        &mut self,
        comp_vars: &[u32],
        work_cap: u64,
    ) -> Result<Option<bool>, SolveErr> {
        let stop_work = self.b.work.saturating_add(work_cap);
        self.push_level();
        let guard_lvl = self.trail_lim.len();
        let mut init_conflict: Option<usize> = None;
        for i in 0..self.learned_units.len() {
            let u = self.learned_units[i];
            if !self.enqueue(u, Reason::Unit) {
                let lv = self.levels[lit_var(u)] as usize;
                init_conflict = Some(lv);
                break;
            }
        }
        let mut local_conflicts = 0u64;
        let mut luby_idx = 1u64;
        let mut next_restart = 64u64;
        let res = if let Some(lv) = init_conflict {
            if lv < guard_lvl {
                Err(SolveErr::Backjump(lv))
            } else {
                Ok(Some(false))
            }
        } else {
            loop {
                if self.b.work >= stop_work {
                    break Ok(None);
                }
                match self.propagate() {
                    Err(e) => break Err(SolveErr::Budget(e)),
                    Ok(Some(conflict)) => {
                        self.conflicts_seen += 1;
                        local_conflicts += 1;
                        let cur = self.trail_lim.len();
                        if cur == guard_lvl {
                            let (learned, max_l, _) = match self.analyze(conflict, false) {
                                Ok(t) => t,
                                Err(e) => break Err(SolveErr::Budget(e)),
                            };
                            self.add_learned_clause(&learned);
                            break Err(SolveErr::Backjump(max_l));
                        }
                        let (learned, bt, is_bj) = match self.analyze(conflict, true) {
                            Ok(t) => t,
                            Err(e) => break Err(SolveErr::Budget(e)),
                        };
                        if is_bj {
                            self.add_learned_clause(&learned);
                            if bt < guard_lvl {
                                break Err(SolveErr::Backjump(bt));
                            }
                            break Ok(Some(false));
                        }
                        let target = bt.max(guard_lvl);
                        self.backtrack(target);
                        let p = learned[0];
                        let reason = if learned.len() == 1 {
                            self.add_learned_clause(&learned);
                            Reason::Unit
                        } else if learned.len() == 2 {
                            self.add_learned_clause(&learned);
                            Reason::Binary(learned[1])
                        } else if let Some(cid) = self.add_learned_clause(&learned) {
                            Reason::Clause(cid)
                        } else {
                            break Ok(None);
                        };
                        if !self.enqueue(p, reason) {
                            let max_l = learned
                                .iter()
                                .map(|&q| self.levels[lit_var(q)] as usize)
                                .max()
                                .unwrap_or(0);
                            if max_l < guard_lvl {
                                break Err(SolveErr::Backjump(max_l));
                            }
                            break Ok(Some(false));
                        }
                        if local_conflicts >= next_restart {
                            self.backtrack(guard_lvl);
                            if self.active_learned >= self.next_reduce
                                && let Err(e) = self.reduce_learned_db()
                            {
                                break Err(SolveErr::Budget(e));
                            }
                            luby_idx += 1;
                            next_restart = local_conflicts + 64 * luby(luby_idx);
                        }
                    }
                    Ok(None) => {
                        let mut pick = None;
                        let mut best = -1.0f64;
                        for &v in comp_vars {
                            let vi = v as usize;
                            if self.vals[vi] == 0 {
                                let s = self.vsids[vi];
                                if s > best {
                                    best = s;
                                    pick = Some(vi);
                                }
                            }
                        }
                        let Some(v) = pick else {
                            // Save current assignment as a witness for `comp_vars` under `trail`.
                            self.last_witness.clear();
                            self.last_witness.extend_from_slice(&self.vals);
                            break Ok(Some(true));
                        };
                        if let Err(e) = self.b.tick(1) {
                            break Err(SolveErr::Budget(e));
                        }
                        self.push_level();
                        let lit = mk_lit(v, self.phase[v]);
                        self.enqueue(lit, Reason::Decision);
                    }
                }
            }
        };
        self.backtrack(guard_lvl - 1);
        res
    }

    fn solve_hidden_sat(&mut self, comp_vars: &[u32]) -> Result<usize, SolveErr> {
        match self.check_sat_component(comp_vars, u64::MAX)? {
            Some(true) => Ok(ONE_NODE),
            Some(false) => Ok(ZERO_NODE),
            None => Err(SolveErr::Budget(
                "uniform hidden SAT budget exhausted".into(),
            )),
        }
    }

    /// Evaluate the exact projected truth table for a component with `<= 12` active variables.
    /// Returns `(decision_vars, proj_words, count)`.
    fn eval_words(
        &mut self,
        comp_vars: &[u32],
        comp_clauses: &[u32],
    ) -> Result<Option<(Vec<u32>, Vec<u64>, u32)>, SolveErr> {
        let total_n = comp_vars.len();
        if total_n > 12 {
            return Ok(None);
        }
        let mut ordered = Vec::with_capacity(total_n);
        for &v in comp_vars {
            if self.is_decision[v as usize] {
                ordered.push(v);
            }
        }
        let d = ordered.len();
        if d == 0 {
            return Ok(None);
        }
        for &v in comp_vars {
            if !self.is_decision[v as usize] {
                ordered.push(v);
            }
        }
        let blocks = 1usize << total_n.saturating_sub(6);
        let proj_blocks = 1usize << d.saturating_sub(6);
        self.b.tick((blocks + total_n) as u64)?;

        const TRUTH: [u64; 6] = [
            0xaaaa_aaaa_aaaa_aaaa,
            0xcccc_cccc_cccc_cccc,
            0xf0f0_f0f0_f0f0_f0f0,
            0xff00_ff00_ff00_ff00,
            0xffff_0000_ffff_0000,
            0xffff_ffff_0000_0000,
        ];
        let mut allowed = vec![u64::MAX; blocks];
        let apply_clause =
            |allowed: &mut [u64], lits: &[CLit], ordered: &[u32], b: &mut Budget| -> Res<()> {
                let mut low = 0u64;
                let mut fixed = 0usize;
                let mut free = blocks - 1;
                for &l in lits {
                    let v = lit_var(l) as u32;
                    let Some(pos) = ordered.iter().position(|&x| x == v) else {
                        continue;
                    };
                    let negative = !lit_pos(l);
                    if pos < 6 {
                        low |= if negative { !TRUTH[pos] } else { TRUTH[pos] };
                    } else {
                        let high = 1usize << (pos - 6);
                        free &= !high;
                        if negative {
                            fixed |= high;
                        }
                    }
                }
                b.tick(1 + (1u64 << free.count_ones()))?;
                let mut subset = free;
                loop {
                    allowed[fixed | subset] &= low;
                    if subset == 0 {
                        break;
                    }
                    subset = (subset - 1) & free;
                }
                Ok(())
            };

        for (idx, &v) in ordered.iter().enumerate() {
            for sign in [false, true] {
                let l = mk_lit(v as usize, sign);
                let lim = self.orig_bin_count[l as usize];
                for k in 0..lim {
                    let other = self.bin_impl[l as usize][k];
                    let u = lit_var(other) as u32;
                    if v < u && (ordered[idx + 1..].contains(&u) || ordered[..idx].contains(&u)) {
                        let pair = [lit_neg(l), other];
                        apply_clause(&mut allowed, &pair, &ordered, self.b)?;
                    }
                }
            }
        }
        let mut scratch = Vec::with_capacity(12);
        for &cid in comp_clauses {
            let (start, len) = self.clause_meta[cid as usize];
            scratch.clear();
            for k in start as usize..(start + len) as usize {
                let l = self.lits[k];
                if self.vals[lit_var(l)] == 0 {
                    scratch.push(l);
                }
            }
            apply_clause(&mut allowed, &scratch, &ordered, self.b)?;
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
                for b_idx in 0..proj_blocks {
                    proj[b_idx] |= allowed[s * proj_blocks + b_idx];
                }
            }
        } else {
            let mut w = 0u64;
            for &word in &allowed {
                w |= word;
            }
            for bit in (d..total_n.min(6)).rev() {
                w |= w >> (1usize << bit);
            }
            proj[0] = w & ((1u64 << (1usize << d)) - 1);
        }
        let count = proj.iter().map(|w| w.count_ones()).sum::<u32>();
        ordered.truncate(d);
        Ok(Some((ordered, proj, count)))
    }

    /// Exact inline `Bits256` constrained separator-bag DP leaf for sparse/low-TW
    /// components (`11 <= k <= 255`), supporting both all-decision and projected
    /// components by combining the root SA `td_rank` elimination order with min-fill.
    fn eval_small_tw_dp(&mut self, comp_vars: &[u32], comp_clauses: &[u32]) -> Res<Option<u128>> {
        let k = comp_vars.len();
        let (k_cap, tw_cap, max_rows, edge_cap) = if self.td_width <= 26 {
            (255usize, 12usize, 16_384usize, 12 * k + 64)
        } else if self.td_width <= 38 {
            (127usize, 11usize, 8_192usize, 8 * k + 32)
        } else {
            (36usize, 10usize, 2_048usize, 6 * k + 18)
        };
        if k < 11 || k > k_cap {
            return Ok(None);
        }
        let mut local_can_sum = [false; 255];
        let mut any_dec = false;
        for (i, &v) in comp_vars.iter().enumerate() {
            self.var_slot[v as usize] = i as u32;
            local_can_sum[i] = self.can_branch[v as usize];
            any_dec |= self.is_decision[v as usize];
        }
        if !any_dec {
            for &v in comp_vars {
                self.var_slot[v as usize] = u32::MAX;
            }
            return Ok(None);
        }
        let mut local_clauses =
            Vec::<(Bits256, Bits256)>::with_capacity(comp_clauses.len() + k * 2);
        let mut ok = true;
        let mut all_bin = self.all_decision && k <= 127;
        // 1. Active original binary clauses with both endpoints in `comp_vars`.
        for (iv, &v) in comp_vars.iter().enumerate() {
            let vi = v as usize;
            for sign in [false, true] {
                let l = mk_lit(vi, sign);
                let lim = self.orig_bin_count[l as usize];
                for j in 0..lim {
                    let other = self.bin_impl[l as usize][j];
                    let u = lit_var(other);
                    let iu = self.var_slot[u];
                    if iu != u32::MAX && (iv as u32) < iu {
                        let mut vm = Bits256::ZERO;
                        vm.set(iv);
                        vm.set(iu as usize);
                        let mut nm = Bits256::ZERO;
                        if sign {
                            nm.set(iv);
                        }
                        if !lit_pos(other) {
                            nm.set(iu as usize);
                        }
                        local_clauses.push((vm, nm));
                    }
                }
            }
        }
        // 2. Active long clauses in `comp_clauses`.
        for &cid in comp_clauses {
            let (start, len) = self.clause_meta[cid as usize];
            let mut vm = Bits256::ZERO;
            let mut nm = Bits256::ZERO;
            for j in start as usize..(start + len) as usize {
                let l = self.lits[j];
                if self.vals[lit_var(l)] == 0 {
                    let sl = self.var_slot[lit_var(l)];
                    if sl != u32::MAX {
                        let s = sl as usize;
                        vm.set(s);
                        if !lit_pos(l) {
                            nm.set(s);
                        }
                    }
                }
            }
            let cl_len = vm.count_ones() as usize;
            if cl_len > tw_cap + 1 {
                ok = false;
                break;
            }
            if cl_len > 2 {
                all_bin = false;
            }
            if !vm.is_empty() {
                local_clauses.push((vm, nm));
            }
        }
        for &v in comp_vars {
            self.var_slot[v as usize] = u32::MAX;
        }
        if !ok {
            return Ok(None);
        }
        // Build induced elimination order from root SA `td_rank` (hidden first, then decision).
        let mut hint_order = [0usize; 255];
        for (i, slot) in hint_order.iter_mut().enumerate().take(k) {
            *slot = i;
        }
        let hint_slice = if self.td_width <= 38 {
            hint_order[..k]
                .sort_unstable_by_key(|&i| (local_can_sum[i], self.td_rank[comp_vars[i] as usize]));
            Some(&hint_order[..k])
        } else {
            None
        };
        if let Some(cnt) = small_tw_dp_solve(
            k,
            &local_can_sum[..k],
            &local_clauses,
            tw_cap,
            max_rows,
            edge_cap,
            hint_slice,
            Some(self.b),
            None,
        )? {
            return Ok(Some(cnt));
        }
        // Fallback when all surviving clauses are dynamically binary: exact 2-SAT contraction!
        if all_bin && k <= 127 && !local_clauses.is_empty() {
            let mut clits = Vec::with_capacity(local_clauses.len());
            for &(vm, nm) in &local_clauses {
                if vm.count_ones() == 2 {
                    let mut tmp = vm;
                    let a = tmp.pop_lsb().unwrap();
                    let d = tmp.pop_lsb().unwrap();
                    clits.push(vec![mk_lit(a, !nm.test(a)), mk_lit(d, !nm.test(d))]);
                } else {
                    return Ok(None);
                }
            }
            if let Some((plan, _)) = super::sat2::Sat2Plan::compile(k, &clits, self.b)?
                && let Ok(c) = u128::try_from(&plan.total)
            {
                return Ok(Some(c));
            }
        }
        Ok(None)
    }

    fn solve_words(
        &mut self,
        comp_vars: &[u32],
        comp_clauses: &[u32],
    ) -> Result<Option<usize>, SolveErr> {
        let Some((dec_vars, proj, count)) = self.eval_words(comp_vars, comp_clauses)? else {
            return Ok(None);
        };
        if count == 0 {
            return Ok(Some(ZERO_NODE));
        }
        // Store compact truth table directly up to 8 decision vars (<= 4 u64 words).
        // For 9..=12 decision vars, store a tiny `Recompute` leaf (~6 words instead of 64).
        if dec_vars.len() <= 8 || !self.allow_recompute {
            let storage = proj.len() + dec_vars.len().div_ceil(4);
            if self.words + storage + 1 > self.b.limits.max_clauses {
                return Ok(None);
            }
            self.words += storage;
            let node = self.push_node(
                count.into(),
                DNodeKind::Words {
                    vars: dec_vars.into_boxed_slice(),
                    allowed: proj.into_boxed_slice(),
                },
            )?;
            Ok(Some(node))
        } else {
            let storage = comp_vars.len().div_ceil(2) + comp_clauses.len().div_ceil(2);
            self.words += storage;
            let node = self.push_node(
                count.into(),
                DNodeKind::Recompute {
                    vars: comp_vars.to_vec().into_boxed_slice(),
                    clauses: comp_clauses.to_vec().into_boxed_slice(),
                },
            )?;
            Ok(Some(node))
        }
    }

    /// Count-only iterative search for a single connected component: allocates ZERO `DNode`s,
    /// shares both `self.cache` and `self.count_cache`, and uses full CDCL + backjumping.
    fn count_only(
        &mut self,
        init_vars: &[u32],
        init_clauses: &[u32],
        init_key: Box<[u64]>,
    ) -> Result<BigUint, SolveErr> {
        enum CFrame {
            Branch {
                base_level: usize,
                free_bits: usize,
                subcomponents: Vec<(Vec<u32>, Vec<u32>, bool)>,
                idx: usize,
                product: BigUint,
                journal_mark: usize,
                has_siblings: bool,
            },
            Choice {
                comp_vars: Vec<u32>,
                comp_clauses: Vec<u32>,
                key: Box<[u64]>,
                var: u32,
                first_true: bool,
                first_count: Option<BigUint>,
                first_reason: Option<Reason>,
                implied_on_second: Option<(CLit, Reason)>,
            },
        }
        enum CUp {
            Count(BigUint),
            Backjump(usize),
        }

        let entry_level = self.trail_lim.len();
        let entry_unchecked = self.unchecked_siblings;
        let entry_journal = self.cache_journal.len();
        let (var, first_true) = match self.choose_var(init_vars) {
            Ok(pair) => pair,
            Err(e) => {
                self.backtrack(entry_level);
                return Err(SolveErr::Budget(e));
            }
        };
        let mut stack = vec![CFrame::Choice {
            comp_vars: init_vars.to_vec(),
            comp_clauses: init_clauses.to_vec(),
            key: init_key,
            var,
            first_true,
            first_count: None,
            first_reason: None,
            implied_on_second: None,
        }];
        let mut incoming: Option<CUp> = None;

        while let Some(top) = stack.last_mut() {
            if let Some(up) = incoming.take() {
                match top {
                    CFrame::Branch {
                        base_level,
                        free_bits,
                        subcomponents,
                        idx,
                        product,
                        journal_mark,
                        has_siblings,
                    } => match up {
                        CUp::Count(c) if c == BigUint::ZERO => {
                            self.unsat_streak = self.unsat_streak.saturating_add(1);
                            let bl = *base_level;
                            let jm = *journal_mark;
                            let hs = *has_siblings;
                            stack.pop();
                            self.backtrack(bl);
                            self.rollback_cache(jm);
                            if hs {
                                self.unchecked_siblings -= 1;
                                if self.unchecked_siblings == 0 {
                                    self.cache_journal.clear();
                                }
                            }
                            incoming = Some(CUp::Count(BigUint::ZERO));
                            continue;
                        }
                        CUp::Count(c) => {
                            self.unsat_streak = 0;
                            if c != BigUint::from(1u8) {
                                *product *= c;
                            }
                            *idx += 1;
                            if *idx >= subcomponents.len() {
                                let bl = *base_level;
                                let fb = *free_bits;
                                let hs = *has_siblings;
                                let res = std::mem::replace(product, BigUint::ZERO) << fb;
                                stack.pop();
                                self.backtrack(bl);
                                if hs {
                                    self.unchecked_siblings -= 1;
                                    if self.unchecked_siblings == 0 {
                                        self.cache_journal.clear();
                                    }
                                }
                                incoming = Some(CUp::Count(res));
                                continue;
                            }
                        }
                        CUp::Backjump(bj) => {
                            let bl = *base_level;
                            let jm = *journal_mark;
                            let hs = *has_siblings;
                            stack.pop();
                            self.backtrack(bl);
                            self.rollback_cache(jm);
                            if hs {
                                self.unchecked_siblings -= 1;
                                if self.unchecked_siblings == 0 {
                                    self.cache_journal.clear();
                                }
                            }
                            if bj < bl + 1 {
                                incoming = Some(CUp::Backjump(bj));
                            } else {
                                incoming = Some(CUp::Count(BigUint::ZERO));
                            }
                            continue;
                        }
                    },
                    CFrame::Choice { first_count, .. } => match up {
                        CUp::Backjump(bj) => {
                            stack.pop();
                            incoming = Some(CUp::Backjump(bj));
                            continue;
                        }
                        CUp::Count(c) => {
                            if first_count.is_none() {
                                *first_count = Some(c);
                            } else {
                                let total = first_count.take().unwrap() + c;
                                let CFrame::Choice { key, .. } = stack.pop().unwrap() else {
                                    unreachable!()
                                };
                                self.count_cache_put(key, total.clone());
                                incoming = Some(CUp::Count(total));
                                continue;
                            }
                        }
                    },
                }
            }

            match stack.last().unwrap() {
                CFrame::Branch {
                    subcomponents, idx, ..
                } => {
                    if *idx >= subcomponents.len() {
                        let CFrame::Branch {
                            base_level,
                            free_bits,
                            product,
                            has_siblings,
                            ..
                        } = stack.pop().unwrap()
                        else {
                            unreachable!()
                        };
                        self.backtrack(base_level);
                        if has_siblings {
                            self.unchecked_siblings -= 1;
                            if self.unchecked_siblings == 0 {
                                self.cache_journal.clear();
                            }
                        }
                        incoming = Some(CUp::Count(product << free_bits));
                        continue;
                    }
                    let (cv, cc, has_dec) = &subcomponents[*idx];
                    if !*has_dec {
                        if self.witness_matches_trail(cv) {
                            incoming = Some(CUp::Count(BigUint::from(1u8)));
                            continue;
                        }
                        if cv.len() >= 12 {
                            let key = Self::cache_key(cv, cc);
                            if let Err(e) = self.b.tick(1 + key.len() as u64) {
                                self.backtrack(entry_level);
                                return Err(SolveErr::Budget(e));
                            }
                            if let Some((nid, hits)) = self.cache.get_mut(&key) {
                                *hits = hits.saturating_add(1);
                                let nid = *nid;
                                incoming = Some(CUp::Count(self.nodes[nid].count.clone()));
                                continue;
                            }
                            if let Some((cnt, hits)) = self.count_cache.get_mut(&key) {
                                *hits = hits.saturating_add(1);
                                let cnt = cnt.clone();
                                incoming = Some(CUp::Count(cnt));
                                continue;
                            }
                            let cv_c = cv.clone();
                            match self.solve_hidden_sat(&cv_c) {
                                Ok(ONE_NODE) => {
                                    self.count_cache_put(key, BigUint::from(1u8));
                                    incoming = Some(CUp::Count(BigUint::from(1u8)));
                                }
                                Ok(_) => {
                                    self.count_cache_put(key, BigUint::ZERO);
                                    incoming = Some(CUp::Count(BigUint::ZERO));
                                }
                                Err(SolveErr::Backjump(bj)) => incoming = Some(CUp::Backjump(bj)),
                                Err(SolveErr::Budget(e)) => {
                                    self.backtrack(entry_level);
                                    return Err(SolveErr::Budget(e));
                                }
                            }
                        } else {
                            let cv_c = cv.clone();
                            match self.solve_hidden_sat(&cv_c) {
                                Ok(ONE_NODE) => incoming = Some(CUp::Count(BigUint::from(1u8))),
                                Ok(_) => incoming = Some(CUp::Count(BigUint::ZERO)),
                                Err(SolveErr::Backjump(bj)) => incoming = Some(CUp::Backjump(bj)),
                                Err(SolveErr::Budget(e)) => {
                                    self.backtrack(entry_level);
                                    return Err(SolveErr::Budget(e));
                                }
                            }
                        }
                        continue;
                    }
                    let key = Self::cache_key(cv, cc);
                    if let Err(e) = self.b.tick(1 + key.len() as u64) {
                        self.backtrack(entry_level);
                        return Err(SolveErr::Budget(e));
                    }
                    if let Some((nid, hits)) = self.cache.get_mut(&key) {
                        *hits = hits.saturating_add(1);
                        let nid = *nid;
                        incoming = Some(CUp::Count(self.nodes[nid].count.clone()));
                        continue;
                    }
                    if let Some((cnt, hits)) = self.count_cache.get_mut(&key) {
                        *hits = hits.saturating_add(1);
                        let cnt = cnt.clone();
                        incoming = Some(CUp::Count(cnt));
                        continue;
                    }
                    if cv.len() <= 8 || (cv.len() <= 10 && cc.len() <= 32) {
                        let cv_c = cv.clone();
                        let cc_c = cc.clone();
                        match self.eval_words(&cv_c, &cc_c) {
                            Ok(Some((_, _, count))) => {
                                let cnt = BigUint::from(count);
                                self.count_cache_put(key, cnt.clone());
                                incoming = Some(CUp::Count(cnt));
                                continue;
                            }
                            Ok(None) => {}
                            Err(SolveErr::Backjump(bj)) => {
                                incoming = Some(CUp::Backjump(bj));
                                continue;
                            }
                            Err(SolveErr::Budget(e)) => {
                                self.backtrack(entry_level);
                                return Err(SolveErr::Budget(e));
                            }
                        }
                    } else if (self.td_width <= 26
                        && cv.len() <= 255
                        && cc.len() <= 4 * cv.len() + 32)
                        || (self.td_width <= 38 && cv.len() <= 127 && cc.len() <= 2 * cv.len() + 16)
                        || (cv.len() <= 36 && cc.len() <= cv.len() + 14)
                    {
                        let cv_c = cv.clone();
                        let cc_c = cc.clone();
                        match self.eval_small_tw_dp(&cv_c, &cc_c) {
                            Ok(Some(count)) => {
                                let cnt = BigUint::from(count);
                                self.count_cache_put(key, cnt.clone());
                                incoming = Some(CUp::Count(cnt));
                                continue;
                            }
                            Ok(None) => {}
                            Err(e) => {
                                self.backtrack(entry_level);
                                return Err(SolveErr::Budget(e));
                            }
                        }
                    }
                    let immediate_sat = self.td_width > 60
                        && self.conflicts_seen >= 64
                        && self.unsat_streak >= 1
                        && cv.len() >= 25
                        && !self.witness_matches_trail(cv);
                    if immediate_sat
                        || (cv.len() >= 20
                            && self.unsat_streak >= 8
                            && self.conflicts_seen >= self.next_sat_check
                            && !self.witness_matches_trail(cv))
                    {
                        let cv_c = cv.clone();
                        let cap = if immediate_sat {
                            300_000
                        } else if self.conflicts_seen >= 256 {
                            100_000
                        } else {
                            30_000
                        };
                        match self.check_sat_component(&cv_c, cap) {
                            Ok(Some(true)) => {
                                self.unsat_streak = 0;
                                self.next_sat_check = self.conflicts_seen + 48;
                            }
                            Ok(Some(false)) => {
                                self.next_sat_check = self.conflicts_seen + 12;
                                incoming = Some(CUp::Count(BigUint::ZERO));
                                continue;
                            }
                            Ok(None) => self.next_sat_check = self.conflicts_seen + 96,
                            Err(SolveErr::Backjump(bj)) => {
                                self.next_sat_check = self.conflicts_seen + 12;
                                incoming = Some(CUp::Backjump(bj));
                                continue;
                            }
                            Err(SolveErr::Budget(e)) => {
                                self.backtrack(entry_level);
                                return Err(SolveErr::Budget(e));
                            }
                        }
                    }
                    let comp_vars = cv.clone();
                    let comp_clauses = cc.clone();
                    let (var, first_true) = match self.choose_var(&comp_vars) {
                        Ok(pair) => pair,
                        Err(e) => {
                            self.backtrack(entry_level);
                            return Err(SolveErr::Budget(e));
                        }
                    };
                    stack.push(CFrame::Choice {
                        comp_vars,
                        comp_clauses,
                        key,
                        var,
                        first_true,
                        first_count: None,
                        first_reason: None,
                        implied_on_second: None,
                    });
                }
                CFrame::Choice {
                    comp_vars,
                    comp_clauses,
                    var,
                    first_true,
                    first_count,
                    first_reason,
                    implied_on_second,
                    ..
                } => {
                    let is_first = first_count.is_none();
                    let sign = if is_first { *first_true } else { !*first_true };
                    let want = if sign { 1i8 } else { -1i8 };
                    if self.unit_vals[*var as usize] == -want {
                        incoming = Some(CUp::Count(BigUint::ZERO));
                        continue;
                    }
                    let branch_lit = mk_lit(*var as usize, sign);
                    let reason_opt = if is_first { None } else { *first_reason };
                    let extra_opt = if is_first { None } else { *implied_on_second };
                    let base_level = self.trail_lim.len();
                    self.push_level();
                    let enq_reason = reason_opt.unwrap_or(Reason::Decision);
                    self.enqueue(branch_lit, enq_reason);
                    let mut init_fail = false;
                    if let Some((p, r)) = extra_opt
                        && !self.enqueue(p, r)
                    {
                        init_fail = true;
                    }
                    if !init_fail {
                        for i in 0..self.learned_units.len() {
                            let u = self.learned_units[i];
                            if !self.enqueue(u, Reason::Unit) {
                                init_fail = true;
                                break;
                            }
                        }
                    }
                    if init_fail {
                        self.backtrack(base_level);
                        incoming = Some(CUp::Count(BigUint::ZERO));
                        continue;
                    }
                    match self.propagate() {
                        Err(e) => {
                            self.backtrack(entry_level);
                            return Err(SolveErr::Budget(e));
                        }
                        Ok(Some(conflict)) => {
                            self.conflicts_seen += 1;
                            if reason_opt.is_some() {
                                // Double conflict: `branch_lit` was implied by `first_reason`!
                                // Resolve all literals at this level for a true Golden Backjump!
                                let (learned, max_l, _) = match self.analyze(conflict, false) {
                                    Ok(t) => t,
                                    Err(e) => {
                                        self.backtrack(entry_level);
                                        return Err(SolveErr::Budget(e));
                                    }
                                };
                                self.backtrack(base_level);
                                self.add_learned_clause(&learned);
                                incoming = Some(CUp::Backjump(max_l));
                                continue;
                            }
                            let (learned, bt, is_bj) = match self.analyze(conflict, true) {
                                Ok(t) => t,
                                Err(e) => {
                                    self.backtrack(entry_level);
                                    return Err(SolveErr::Budget(e));
                                }
                            };
                            self.backtrack(base_level);
                            if is_bj {
                                self.add_learned_clause(&learned);
                                incoming = Some(CUp::Backjump(bt));
                                continue;
                            }
                            let learned_reason = if learned.len() == 1 {
                                self.add_learned_clause(&learned);
                                Some(Reason::Unit)
                            } else if learned.len() == 2 {
                                self.add_learned_clause(&learned);
                                Some(Reason::Binary(learned[1]))
                            } else if learned.len() >= 3 {
                                self.add_learned_clause(&learned).map(Reason::Clause)
                            } else {
                                None
                            };
                            if is_first
                                && let Some(CFrame::Choice {
                                    first_reason,
                                    implied_on_second,
                                    ..
                                }) = stack.last_mut()
                                && let Some(r) = learned_reason
                            {
                                if learned[0] == lit_neg(branch_lit) {
                                    *first_reason = Some(r);
                                } else {
                                    *implied_on_second = Some((learned[0], r));
                                }
                            }
                            incoming = Some(CUp::Count(BigUint::ZERO));
                            continue;
                        }
                        Ok(None) => {}
                    }
                    let parent_vars = comp_vars.clone();
                    let parent_clauses = comp_clauses.clone();
                    let (free_decisions, subcomponents) =
                        match self.decompose(&parent_vars, &parent_clauses) {
                            Ok(pair) => pair,
                            Err(e) => {
                                self.backtrack(entry_level);
                                self.unchecked_siblings = entry_unchecked;
                                self.rollback_cache(entry_journal);
                                return Err(SolveErr::Budget(e));
                            }
                        };
                    let has_siblings = subcomponents.len() >= 2;
                    let journal_mark = self.cache_journal.len();
                    if has_siblings {
                        self.unchecked_siblings += 1;
                    }
                    stack.push(CFrame::Branch {
                        base_level,
                        free_bits: free_decisions.len(),
                        subcomponents,
                        idx: 0,
                        product: BigUint::from(1u8),
                        journal_mark,
                        has_siblings,
                    });
                }
            }
        }

        self.backtrack(entry_level);
        self.unchecked_siblings = entry_unchecked;
        match incoming {
            Some(CUp::Count(c)) => {
                if c == BigUint::ZERO {
                    self.rollback_cache(entry_journal);
                }
                Ok(c)
            }
            Some(CUp::Backjump(bj)) => {
                self.rollback_cache(entry_journal);
                Err(SolveErr::Backjump(bj))
            }
            None => {
                self.rollback_cache(entry_journal);
                Ok(BigUint::ZERO)
            }
        }
    }

    /// Discover connected components inside `(scope_vars, scope_clauses)` using union-find
    /// strictly over live `scope_clauses` and original binary clauses (zero dead-clause scans).
    /// When hidden variables exist, performs cascading pure-hidden-literal elimination before
    /// splitting components (100% sound without mutating CDCL trail state).
    fn decompose(
        &mut self,
        scope_vars: &[u32],
        scope_clauses: &[u32],
    ) -> Res<(Vec<u32>, Vec<(Vec<u32>, Vec<u32>, bool)>)> {
        let mut unassigned = Vec::with_capacity(scope_vars.len());
        self.uf_parent.clear();
        for &v in scope_vars {
            let vi = v as usize;
            if self.vals[vi] == 0 {
                let slot = unassigned.len() as u32;
                self.var_slot[vi] = slot;
                self.uf_parent.push(slot);
                self.var_bin_deg[vi] = 0;
                self.var_long_deg[vi] = 0;
                self.var_pos_score[vi] = 0;
                self.var_neg_score[vi] = 0;
                unassigned.push(v);
            }
        }
        let k = unassigned.len();
        self.b.tick(1 + k as u64)?;
        if k == 0 {
            return Ok((Vec::new(), Vec::new()));
        }

        // Cascading pure-hidden-literal elimination (only when hidden variables exist).
        // When `self.all_decision`, skip building `live_longs` and do a single direct pass below.
        let mut live_longs = Vec::new();
        if !self.all_decision {
            live_longs.reserve(scope_clauses.len());
            self.b.tick(scope_clauses.len() as u64)?;
            for &cid in scope_clauses {
                let (start, len) = self.clause_meta[cid as usize];
                let s = start as usize;
                let end = s + len as usize;
                let mut sat = false;
                let mut has_un = false;
                for j in s..end {
                    let l = self.lits[j];
                    let lv = self.lit_val(l);
                    if lv > 0 {
                        sat = true;
                        break;
                    }
                    if lv == 0 && self.var_slot[lit_var(l)] != u32::MAX {
                        has_un = true;
                    }
                }
                if !sat && has_un {
                    live_longs.push(cid);
                }
            }
            for _round in 0..4 {
                let mut any_hidden = false;
                for &u in &unassigned {
                    let ui = u as usize;
                    if self.var_slot[ui] != u32::MAX && !self.can_branch[ui] {
                        any_hidden = true;
                        let mut pol = 0u8;
                        let lp = mk_lit(ui, true) as usize;
                        for j in 0..self.orig_bin_count[lp] {
                            let w = lit_var(self.bin_impl[lp][j]);
                            if self.var_slot[w] != u32::MAX {
                                pol |= 1;
                                break;
                            }
                        }
                        let ln = mk_lit(ui, false) as usize;
                        for j in 0..self.orig_bin_count[ln] {
                            let w = lit_var(self.bin_impl[ln][j]);
                            if self.var_slot[w] != u32::MAX {
                                pol |= 2;
                                break;
                            }
                        }
                        self.occ_pol[ui] = pol;
                    }
                }
                if !any_hidden {
                    break;
                }
                for &cid in &live_longs {
                    let (start, len) = self.clause_meta[cid as usize];
                    let s = start as usize;
                    let end = s + len as usize;
                    for j in s..end {
                        let l = self.lits[j];
                        let v = lit_var(l);
                        if self.var_slot[v] != u32::MAX && !self.can_branch[v] {
                            self.occ_pol[v] |= if lit_pos(l) { 2 } else { 1 };
                        }
                    }
                }
                let mut dropped_any = false;
                for &u in &unassigned {
                    let ui = u as usize;
                    if self.var_slot[ui] != u32::MAX && !self.can_branch[ui] {
                        let pol = self.occ_pol[ui];
                        if pol == 1 || pol == 2 {
                            self.var_slot[ui] = u32::MAX;
                            dropped_any = true;
                        }
                    }
                }
                if !dropped_any {
                    break;
                }
                self.b.tick(1 + live_longs.len() as u64)?;
                live_longs.retain(|&cid| {
                    let (start, len) = self.clause_meta[cid as usize];
                    let s = start as usize;
                    let end = s + len as usize;
                    for j in s..end {
                        let l = self.lits[j];
                        let v = lit_var(l);
                        if self.vals[v] == 0 && !self.can_branch[v] && self.var_slot[v] == u32::MAX
                        {
                            return false;
                        }
                    }
                    true
                });
            }
        }

        #[inline]
        fn uf_find(parent: &mut [u32], mut x: u32) -> u32 {
            while parent[x as usize] != x {
                let p = parent[x as usize];
                parent[x as usize] = parent[p as usize];
                x = p;
            }
            x
        }
        #[inline]
        fn uf_union(parent: &mut [u32], a: u32, d: u32) {
            let ra = uf_find(parent, a);
            let rd = uf_find(parent, d);
            if ra != rd {
                parent[rd as usize] = ra;
            }
        }

        // 1. Original binary clauses incident to surviving unassigned variables.
        if self.bin_words > 0 {
            let bw = self.bin_words;
            let mut un_bits = [0u64; 16];
            for &u in &unassigned {
                let ui = u as usize;
                if self.var_slot[ui] != u32::MAX {
                    un_bits[ui >> 6] |= 1u64 << (ui & 63);
                }
            }
            let mut unvisited = un_bits;
            self.b.tick((k * bw.div_ceil(4) + 1) as u64)?;
            for (slot, &start_u) in unassigned.iter().enumerate() {
                let si = start_u as usize;
                if self.var_slot[si] == u32::MAX {
                    continue;
                }
                if self.can_branch[si] {
                    let row = &self.orig_bin_adj[si * bw..(si + 1) * bw];
                    let mut deg = 0u32;
                    for wi in 0..bw {
                        deg += (row[wi] & un_bits[wi]).count_ones();
                    }
                    self.var_bin_deg[si] = deg;
                    self.var_pos_score[si] += deg * 2;
                    self.var_neg_score[si] += deg * 2;
                }
                let s_word = si >> 6;
                let s_bit = 1u64 << (si & 63);
                if unvisited[s_word] & s_bit == 0 {
                    continue;
                }
                unvisited[s_word] &= !s_bit;
                self.bfs_queue.clear();
                self.bfs_queue.push(si);
                let mut head = 0usize;
                let root_slot = slot as u32;
                while head < self.bfs_queue.len() {
                    let cur = self.bfs_queue[head];
                    head += 1;
                    let row = &self.orig_bin_adj[cur * bw..(cur + 1) * bw];
                    for wi in 0..bw {
                        let mut hit = row[wi] & unvisited[wi];
                        if hit != 0 {
                            unvisited[wi] &= !hit;
                            while hit != 0 {
                                let tz = hit.trailing_zeros() as usize;
                                hit &= hit - 1;
                                let nb = (wi << 6) | tz;
                                let nb_slot = self.var_slot[nb];
                                self.uf_parent[nb_slot as usize] = root_slot;
                                if !self.can_branch[nb] {
                                    self.var_bin_deg[nb] = 1;
                                }
                                self.bfs_queue.push(nb);
                            }
                        }
                    }
                }
                if self.bfs_queue.len() > 1 && !self.can_branch[si] {
                    self.var_bin_deg[si] = 1;
                }
            }
        } else {
            for (slot, &u) in unassigned.iter().enumerate() {
                let ui = u as usize;
                if self.var_slot[ui] == u32::MAX {
                    continue;
                }
                let slot = slot as u32;
                for sign in [false, true] {
                    let l = mk_lit(ui, sign) as usize;
                    let lim = self.orig_bin_count[l];
                    if lim > 0 {
                        self.b.tick(lim as u64)?;
                        for j in 0..lim {
                            let w = lit_var(self.bin_impl[l][j]);
                            let w_slot = self.var_slot[w];
                            if w_slot != u32::MAX {
                                self.var_bin_deg[ui] += 1;
                                // Clause is `(!l | other)`: polarity of `u` is `!sign`.
                                if !sign {
                                    self.var_pos_score[ui] += 4;
                                } else {
                                    self.var_neg_score[ui] += 4;
                                }
                                if slot < w_slot {
                                    uf_union(&mut self.uf_parent, slot, w_slot);
                                }
                            }
                        }
                    }
                }
            }
        }

        // 2. Unsatisfied surviving long clauses (single direct pass when `all_decision`).
        let mut active_clauses = Vec::with_capacity(if self.all_decision {
            scope_clauses.len()
        } else {
            live_longs.len()
        });
        let mut small_lits = [0u32; 8];
        if self.all_decision {
            self.b.tick(scope_clauses.len() as u64)?;
        }
        let iter_slice: &[u32] = if self.all_decision {
            scope_clauses
        } else {
            &live_longs
        };
        for &cid in iter_slice {
            let (start, len) = self.clause_meta[cid as usize];
            let s = start as usize;
            let end = s + len as usize;
            let mut sat = false;
            let mut first_slot = u32::MAX;
            let mut un_count = 0usize;
            let mut all_dec_cl = true;
            for j in s..end {
                let l = self.lits[j];
                if self.all_decision {
                    let lv = self.lit_val(l);
                    if lv > 0 {
                        sat = true;
                        break;
                    }
                    if lv != 0 {
                        continue;
                    }
                }
                let v = lit_var(l);
                let sl = self.var_slot[v];
                if sl != u32::MAX {
                    if un_count < 8 {
                        small_lits[un_count] = l;
                    }
                    un_count += 1;
                    all_dec_cl &= self.is_decision[v];
                    if first_slot == u32::MAX {
                        first_slot = sl;
                    } else {
                        uf_union(&mut self.uf_parent, first_slot, sl);
                    }
                }
            }
            if !sat && first_slot != u32::MAX {
                let mut w = if un_count == 2 {
                    8u32
                } else if un_count == 3 {
                    2
                } else {
                    1
                };
                if !self.all_decision && all_dec_cl {
                    w *= 2;
                }
                if un_count <= 8 {
                    for &l in &small_lits[..un_count] {
                        let v = lit_var(l);
                        if un_count == 2 {
                            self.var_bin_deg[v] += 1;
                        } else {
                            self.var_long_deg[v] += 1;
                        }
                        if lit_pos(l) {
                            self.var_pos_score[v] += w;
                        } else {
                            self.var_neg_score[v] += w;
                        }
                    }
                } else {
                    for j in s..end {
                        let l = self.lits[j];
                        let v = lit_var(l);
                        if self.var_slot[v] != u32::MAX {
                            self.var_long_deg[v] += 1;
                            if lit_pos(l) {
                                self.var_pos_score[v] += w;
                            } else {
                                self.var_neg_score[v] += w;
                            }
                        }
                    }
                }
                active_clauses.push((cid, first_slot));
            }
        }

        // 3. Group surviving unassigned variables and active clauses by component root.
        self.comp_id_map.clear();
        self.comp_id_map.resize(k, u32::MAX);
        let mut free_decisions = Vec::new();
        let mut subcomponents: Vec<(Vec<u32>, Vec<u32>, bool)> = Vec::new();
        for (slot, &u) in unassigned.iter().enumerate() {
            let ui = u as usize;
            if self.var_slot[ui] == u32::MAX {
                continue;
            }
            if self.var_bin_deg[ui] == 0 && self.var_long_deg[ui] == 0 {
                if self.is_decision[ui] {
                    free_decisions.push(u);
                }
                continue;
            }
            let r = uf_find(&mut self.uf_parent, slot as u32) as usize;
            let cid_idx = if self.comp_id_map[r] == u32::MAX {
                let idx = subcomponents.len() as u32;
                self.comp_id_map[r] = idx;
                subcomponents.push((Vec::new(), Vec::new(), false));
                idx as usize
            } else {
                self.comp_id_map[r] as usize
            };
            subcomponents[cid_idx].0.push(u);
            subcomponents[cid_idx].2 |= self.is_decision[ui];
        }
        for (cid, rep_slot) in active_clauses {
            let r = uf_find(&mut self.uf_parent, rep_slot) as usize;
            let idx = self.comp_id_map[r] as usize;
            subcomponents[idx].1.push(cid);
        }

        // Clear `var_slot` for next call.
        for &u in &unassigned {
            self.var_slot[u as usize] = u32::MAX;
        }

        subcomponents.sort_unstable_by_key(|(vs, _, has_dec)| (*has_dec, vs.len()));
        Ok((free_decisions, subcomponents))
    }

    /// Choose the best decision variable in a connected component using SharpSAT-TD style
    /// separator-first TD guidance, polarity-product JW/DLCS scoring, VSIDS activity, and
    /// bounded shallow 1-step implicit-BCP / failed-literal lookahead on high-TW components.
    fn choose_var(&mut self, comp_vars: &[u32]) -> Res<(u32, bool)> {
        let mut min_dist = u32::MAX;
        if self.td_width <= 56 {
            for &v in comp_vars {
                let vi = v as usize;
                if self.can_branch[vi] && self.vals[vi] == 0 {
                    let d = self.td_dist[vi];
                    if d < min_dist {
                        min_dist = d;
                    }
                }
            }
        }

        let high_conflict = self.conflicts_seen >= 256;
        let strict_td = self.td_width <= 38 && !(high_conflict && self.td_width >= 30);
        let max_d = self.td_max_dist as f64;
        let do_lookahead = self.td_width > 45
            && comp_vars.len() >= 25
            && ((!high_conflict && self.trail_lim.len() <= 14)
                || (high_conflict && self.td_width > 60 && self.unsat_streak == 0));

        let mut max_act = 0.0f64;
        if self.conflicts_seen >= 32 {
            for &v in comp_vars {
                let vi = v as usize;
                if self.can_branch[vi] && self.vals[vi] == 0 {
                    max_act = max_act.max(self.vsids[vi]);
                }
            }
        }
        let inv_max_act = if max_act > 0.0 { 1.0 / max_act } else { 0.0 };

        let mut best_v = u32::MAX;
        let mut best_score = f64::NEG_INFINITY;
        let mut top = [(f64::NEG_INFINITY, u32::MAX); 6];

        for &v in comp_vars {
            let vi = v as usize;
            if !self.can_branch[vi] || self.vals[vi] != 0 {
                continue;
            }
            if self.unit_vals[vi] != 0 {
                return Ok((v, self.unit_vals[vi] < 0));
            }
            if strict_td && self.td_dist[vi] > min_dist {
                continue;
            }
            let pos = self.var_pos_score[vi] as f64;
            let neg = self.var_neg_score[vi] as f64;
            let occ = ((pos + 1.0) * (neg + 1.0)).sqrt() * 2.0 + (pos + neg);
            let act = self.vsids[vi] * inv_max_act;
            let score = if strict_td {
                occ + 16.0 * act
            } else if self.td_width <= 45 {
                let td_w = if high_conflict { 30.0 } else { 100.0 };
                let td_bonus = td_w * (1.0 - (self.td_dist[vi] - min_dist) as f64 / max_d);
                let act_w = if high_conflict { 180.0 } else { 24.0 };
                td_bonus + occ + act_w * act
            } else if self.td_width <= 56 {
                let td_bonus = 35.0 * (1.0 - (self.td_dist[vi] - min_dist) as f64 / max_d);
                let act_w = if high_conflict { 240.0 } else { 40.0 };
                td_bonus + occ + act_w * act
            } else {
                let act_w = if high_conflict {
                    100.0
                } else if self.conflicts_seen >= 64 {
                    120.0
                } else {
                    24.0
                };
                occ + act_w * act
            };
            if score > best_score || (score == best_score && v < best_v) {
                best_score = score;
                best_v = v;
            }
            if do_lookahead && score > top[5].0 {
                let mut pos_i = 5;
                while pos_i > 0 && score > top[pos_i - 1].0 {
                    top[pos_i] = top[pos_i - 1];
                    pos_i -= 1;
                }
                top[pos_i] = (score, v);
            }
        }

        // Bounded 1-step implicit BCP / failed-literal lookahead on top 6 candidates.
        if do_lookahead {
            let probe_lvl = self.trail_lim.len();
            let mut best_la = (0usize, 0usize, best_score);
            let mut pick_v = best_v;
            let mut pick_true = None;
            for &(base_s, cand) in &top {
                if cand == u32::MAX {
                    break;
                }
                let vi = cand as usize;
                // Probe `cand = false`.
                self.push_level();
                self.enqueue(mk_lit(vi, false), Reason::Decision);
                let before0 = self.trail.len();
                let r0 = self.propagate()?;
                let p0 = self.trail.len() - before0;
                self.backtrack_probe(probe_lvl);
                if r0.is_some() {
                    return Ok((cand, false));
                }
                // Probe `cand = true`.
                self.push_level();
                self.enqueue(mk_lit(vi, true), Reason::Decision);
                let before1 = self.trail.len();
                let r1 = self.propagate()?;
                let p1 = self.trail.len() - before1;
                self.backtrack_probe(probe_lvl);
                if r1.is_some() {
                    return Ok((cand, true));
                }
                if p0 > 0 || p1 > 0 {
                    let prod = (p0 + 1) * (p1 + 1);
                    let sum = p0 + p1;
                    if (prod, sum) > (best_la.0, best_la.1)
                        || ((prod, sum) == (best_la.0, best_la.1) && base_s > best_la.2)
                    {
                        best_la = (prod, sum, base_s);
                        pick_v = cand;
                        pick_true = Some(if self.conflicts_seen >= 64 {
                            self.phase[vi]
                        } else {
                            p1 > p0
                        });
                    }
                }
            }
            if let Some(t) = pick_true {
                return Ok((pick_v, t));
            }
        }

        let vi = best_v as usize;
        let try_true_first = if self.td_width > 60
            && self.conflicts_seen >= 64
            && self.witness_matches_trail(comp_vars)
        {
            self.last_witness[vi] > 0
        } else if self.conflicts_seen >= 64 {
            self.phase[vi]
        } else {
            self.var_neg_score[vi] > self.var_pos_score[vi]
        };
        Ok((best_v, try_true_first))
    }

    /// Exact, collision-free compact component signature (`Box<[u64]>`): chooses the
    /// smallest canonical encoding among dense bitset, sparse `u16`, and sparse `u32`.
    fn cache_key(vars: &[u32], clauses: &[u32]) -> Box<[u64]> {
        debug_assert!(!vars.is_empty());
        let v_min = vars[0];
        let v_max = vars[vars.len() - 1];
        let c_empty = clauses.is_empty();
        let (c_min, c_max) = if c_empty {
            (0, 0)
        } else {
            (clauses[0], clauses[clauses.len() - 1])
        };

        let v_bit_words = (v_max - v_min + 1).div_ceil(64) as usize;
        let c_bit_words = if c_empty {
            0
        } else {
            (c_max - c_min + 1).div_ceil(64) as usize
        };
        let bitset_ok = v_min < (1 << 20) && c_min < (1 << 20) && v_bit_words < (1 << 20);
        let bitset_len = if bitset_ok {
            1 + v_bit_words + c_bit_words
        } else {
            usize::MAX
        };

        let total_items = vars.len() + clauses.len();
        let u16_ok = v_max <= 0xffff
            && c_max <= 0xffff
            && vars.len() < (1 << 20)
            && clauses.len() < (1 << 20);
        let u16_len = if u16_ok {
            1 + total_items.div_ceil(4)
        } else {
            usize::MAX
        };
        let u32_len = 1 + total_items.div_ceil(2);

        if bitset_len <= u16_len && bitset_len <= u32_len {
            let mut key = vec![0u64; bitset_len];
            key[0] =
                1 | ((v_min as u64) << 2) | ((v_bit_words as u64) << 22) | ((c_min as u64) << 42);
            for &v in vars {
                let d = (v - v_min) as usize;
                key[1 + (d >> 6)] |= 1u64 << (d & 63);
            }
            let c_off = 1 + v_bit_words;
            for &c in clauses {
                let d = (c - c_min) as usize;
                key[c_off + (d >> 6)] |= 1u64 << (d & 63);
            }
            key.into_boxed_slice()
        } else if u16_len <= u32_len {
            let mut key = vec![0u64; u16_len];
            key[0] = ((vars.len() as u64) << 2) | ((clauses.len() as u64) << 22);
            let mut pos = 0usize;
            for &v in vars {
                key[1 + (pos >> 2)] |= (v as u64) << ((pos & 3) * 16);
                pos += 1;
            }
            for &c in clauses {
                key[1 + (pos >> 2)] |= (c as u64) << ((pos & 3) * 16);
                pos += 1;
            }
            key.into_boxed_slice()
        } else {
            let mut key = vec![0u64; u32_len];
            key[0] = 2 | ((vars.len() as u64) << 2) | ((clauses.len() as u64) << 33);
            let mut pos = 0usize;
            for &v in vars {
                key[1 + (pos >> 1)] |= (v as u64) << ((pos & 1) * 32);
                pos += 1;
            }
            for &c in clauses {
                key[1 + (pos >> 1)] |= (c as u64) << ((pos & 1) * 32);
                pos += 1;
            }
            key.into_boxed_slice()
        }
    }

    /// Iterative Decision-DNNF search (zero Rust call-stack growth even at huge depth).
    fn solve_root(&mut self) -> Res<usize> {
        enum Frame {
            Branch {
                base_level: usize,
                is_root: bool,
                forced_decision: Vec<CLit>,
                free_decisions: Vec<u32>,
                subcomponents: Vec<(Vec<u32>, Vec<u32>, bool)>,
                idx: usize,
                child_nodes: Vec<usize>,
                journal_mark: usize,
                has_siblings: bool,
            },
            Choice {
                comp_vars: Vec<u32>,
                comp_clauses: Vec<u32>,
                key: Box<[u64]>,
                var: u32,
                first_true: bool,
                first_node: Option<usize>,
                first_reason: Option<Reason>,
                implied_on_second: Option<(CLit, Reason)>,
            },
        }

        let all_vars: Vec<u32> = (0..self.n as u32).collect();
        let all_clauses: Vec<u32> = (0..self.num_orig_long as u32).collect();
        if self.propagate()?.is_some() {
            return Ok(ZERO_NODE);
        }
        let (free_decisions, subcomponents) = self.decompose(&all_vars, &all_clauses)?;
        let root_has_siblings = subcomponents.len() >= 2;
        if root_has_siblings {
            self.unchecked_siblings += 1;
        }
        let mut stack = vec![Frame::Branch {
            base_level: 0,
            is_root: true,
            forced_decision: Vec::new(),
            free_decisions,
            subcomponents,
            idx: 0,
            child_nodes: Vec::new(),
            journal_mark: self.cache_journal.len(),
            has_siblings: root_has_siblings,
        }];

        // Result flowing upward from a finished child frame.
        enum Up {
            Node(usize),
            Backjump(usize),
        }

        let mut incoming: Option<Up> = None;

        while let Some(top) = stack.last_mut() {
            if let Some(up) = incoming.take() {
                match top {
                    Frame::Branch {
                        base_level,
                        is_root,
                        child_nodes,
                        idx,
                        subcomponents,
                        journal_mark,
                        has_siblings,
                        ..
                    } => match up {
                        Up::Node(ZERO_NODE) => {
                            let bl = *base_level;
                            let root = *is_root;
                            let jm = *journal_mark;
                            let hs = *has_siblings;
                            stack.pop();
                            if !root {
                                self.backtrack(bl);
                            }
                            self.rollback_cache(jm);
                            if hs {
                                self.unchecked_siblings -= 1;
                                if self.unchecked_siblings == 0 {
                                    self.cache_journal.clear();
                                }
                            }
                            incoming = Some(Up::Node(ZERO_NODE));
                            continue;
                        }
                        Up::Node(id) => {
                            if id != ONE_NODE {
                                child_nodes.push(id);
                            }
                            *idx += 1;
                            if *idx < subcomponents.len() {
                                // Continue to next subcomponent below.
                            } else {
                                // All subcomponents succeeded! Build Product + Assign.
                                let Frame::Branch {
                                    base_level,
                                    is_root,
                                    forced_decision,
                                    free_decisions,
                                    child_nodes,
                                    has_siblings,
                                    ..
                                } = stack.pop().unwrap()
                                else {
                                    unreachable!()
                                };
                                if !is_root {
                                    self.backtrack(base_level);
                                }
                                if has_siblings {
                                    self.unchecked_siblings -= 1;
                                    if self.unchecked_siblings == 0 {
                                        self.cache_journal.clear();
                                    }
                                }
                                let core = match child_nodes.as_slice() {
                                    [] => ONE_NODE,
                                    &[only] => only,
                                    _ => {
                                        let mut prod = BigUint::from(1u8);
                                        for &cid in &child_nodes {
                                            self.b.tick(
                                                (1 + prod.bits().div_ceil(64)).saturating_mul(
                                                    1 + self.nodes[cid].count.bits().div_ceil(64),
                                                ),
                                            )?;
                                            prod *= &self.nodes[cid].count;
                                        }
                                        self.push_node(
                                            prod,
                                            DNodeKind::Product(child_nodes.into_boxed_slice()),
                                        )?
                                    }
                                };
                                let node =
                                    if forced_decision.is_empty() && free_decisions.is_empty() {
                                        core
                                    } else {
                                        let count = &self.nodes[core].count << free_decisions.len();
                                        self.words += forced_decision.len().div_ceil(2)
                                            + free_decisions.len().div_ceil(2);
                                        self.push_node(
                                            count,
                                            DNodeKind::Assign {
                                                forced: forced_decision.into_boxed_slice(),
                                                free: free_decisions.into_boxed_slice(),
                                                child: core,
                                            },
                                        )?
                                    };
                                incoming = Some(Up::Node(node));
                                continue;
                            }
                        }
                        Up::Backjump(bj) => {
                            let bl = *base_level;
                            let root = *is_root;
                            let jm = *journal_mark;
                            let hs = *has_siblings;
                            stack.pop();
                            if !root {
                                self.backtrack(bl);
                            }
                            self.rollback_cache(jm);
                            if hs {
                                self.unchecked_siblings -= 1;
                                if self.unchecked_siblings == 0 {
                                    self.cache_journal.clear();
                                }
                            }
                            if !root {
                                if bj < bl + 1 {
                                    incoming = Some(Up::Backjump(bj));
                                } else {
                                    incoming = Some(Up::Node(ZERO_NODE));
                                }
                            } else {
                                incoming = Some(Up::Node(ZERO_NODE));
                            }
                            continue;
                        }
                    },
                    Frame::Choice {
                        var,
                        first_true,
                        first_node,
                        ..
                    } => match up {
                        Up::Backjump(bj) => {
                            stack.pop();
                            incoming = Some(Up::Backjump(bj));
                            continue;
                        }
                        Up::Node(node) => {
                            if first_node.is_none() {
                                *first_node = Some(node);
                                // Fall through below to push the second branch!
                            } else {
                                let first = first_node.unwrap();
                                let v = *var;
                                let ft = *first_true;
                                let Frame::Choice { key, .. } = stack.pop().unwrap() else {
                                    unreachable!()
                                };
                                let (low, high) = if ft { (node, first) } else { (first, node) };
                                let result = if low == ZERO_NODE && high == ZERO_NODE {
                                    ZERO_NODE
                                } else if low == ZERO_NODE {
                                    if self.is_decision[v as usize] {
                                        let count = self.nodes[high].count.clone();
                                        self.words += 1;
                                        self.push_node(
                                            count,
                                            DNodeKind::Assign {
                                                forced: Box::new([mk_lit(v as usize, true)]),
                                                free: Box::new([]),
                                                child: high,
                                            },
                                        )?
                                    } else {
                                        high
                                    }
                                } else if high == ZERO_NODE {
                                    if self.is_decision[v as usize] {
                                        let count = self.nodes[low].count.clone();
                                        self.words += 1;
                                        self.push_node(
                                            count,
                                            DNodeKind::Assign {
                                                forced: Box::new([mk_lit(v as usize, false)]),
                                                free: Box::new([]),
                                                child: low,
                                            },
                                        )?
                                    } else {
                                        low
                                    }
                                } else {
                                    let count = &self.nodes[low].count + &self.nodes[high].count;
                                    self.push_node(count, DNodeKind::Choice { var: v, low, high })?
                                };
                                self.cache_put(key, result);
                                if result == ZERO_NODE {
                                    self.unsat_streak = self.unsat_streak.saturating_add(1);
                                } else {
                                    self.unsat_streak = 0;
                                }
                                incoming = Some(Up::Node(result));
                                continue;
                            }
                        }
                    },
                }
            }

            // Advance the top frame (pushing a child frame or producing an immediate `incoming`).
            match stack.last().unwrap() {
                Frame::Branch {
                    subcomponents, idx, ..
                } => {
                    if *idx >= subcomponents.len() {
                        // Empty subcomponents list (e.g. root with all free vars).
                        let Frame::Branch {
                            base_level,
                            is_root,
                            forced_decision,
                            free_decisions,
                            has_siblings,
                            ..
                        } = stack.pop().unwrap()
                        else {
                            unreachable!()
                        };
                        if !is_root {
                            self.backtrack(base_level);
                        }
                        if has_siblings {
                            self.unchecked_siblings -= 1;
                            if self.unchecked_siblings == 0 {
                                self.cache_journal.clear();
                            }
                        }
                        let node = if forced_decision.is_empty() && free_decisions.is_empty() {
                            ONE_NODE
                        } else {
                            let count = BigUint::from(1u8) << free_decisions.len();
                            self.words += forced_decision.len().div_ceil(2)
                                + free_decisions.len().div_ceil(2);
                            self.push_node(
                                count,
                                DNodeKind::Assign {
                                    forced: forced_decision.into_boxed_slice(),
                                    free: free_decisions.into_boxed_slice(),
                                    child: ONE_NODE,
                                },
                            )?
                        };
                        incoming = Some(Up::Node(node));
                        continue;
                    }
                    let (cv, cc, has_dec) = &subcomponents[*idx];
                    if !*has_dec {
                        if self.witness_matches_trail(cv) {
                            incoming = Some(Up::Node(ONE_NODE));
                            continue;
                        }
                        if cv.len() >= 12 {
                            let key = Self::cache_key(cv, cc);
                            self.b.tick(1 + key.len() as u64)?;
                            if let Some((cached, hits)) = self.cache.get_mut(&key) {
                                *hits = hits.saturating_add(1);
                                let cached = *cached;
                                incoming = Some(Up::Node(cached));
                                continue;
                            }
                            let cv_clone = cv.clone();
                            match self.solve_hidden_sat(&cv_clone) {
                                Ok(id) => {
                                    self.cache_put(key, id);
                                    incoming = Some(Up::Node(id));
                                }
                                Err(SolveErr::Backjump(bj)) => incoming = Some(Up::Backjump(bj)),
                                Err(SolveErr::Budget(e)) => return Err(e),
                            }
                        } else {
                            let cv_clone = cv.clone();
                            match self.solve_hidden_sat(&cv_clone) {
                                Ok(id) => incoming = Some(Up::Node(id)),
                                Err(SolveErr::Backjump(bj)) => incoming = Some(Up::Backjump(bj)),
                                Err(SolveErr::Budget(e)) => return Err(e),
                            }
                        }
                        continue;
                    }
                    // ALWAYS check cache BEFORE `solve_words` or `count_only`!
                    let key = Self::cache_key(cv, cc);
                    self.b.tick(1 + key.len() as u64)?;
                    if let Some((cached, hits)) = self.cache.get_mut(&key) {
                        *hits = hits.saturating_add(1);
                        let cached = *cached;
                        if cached != ZERO_NODE {
                            self.unsat_streak = 0;
                        }
                        incoming = Some(Up::Node(cached));
                        continue;
                    }
                    if cv.len() <= 8 || (cv.len() <= 10 && cc.len() <= 32) {
                        let cv_clone = cv.clone();
                        let cc_clone = cc.clone();
                        match self.solve_words(&cv_clone, &cc_clone) {
                            Ok(Some(id)) => {
                                self.cache_put(key, id);
                                if id == ZERO_NODE {
                                    self.unsat_streak = self.unsat_streak.saturating_add(1);
                                } else {
                                    self.unsat_streak = 0;
                                }
                                incoming = Some(Up::Node(id));
                                continue;
                            }
                            Ok(None) => {}
                            Err(SolveErr::Backjump(bj)) => {
                                incoming = Some(Up::Backjump(bj));
                                continue;
                            }
                            Err(SolveErr::Budget(e)) => return Err(e),
                        }
                    } else if self.allow_recompute
                        && ((self.td_width <= 26
                            && cv.len() <= 255
                            && cc.len() <= 4 * cv.len() + 32)
                            || (self.td_width <= 38
                                && cv.len() <= 127
                                && cc.len() <= 2 * cv.len() + 16)
                            || (cv.len() <= 36 && cc.len() <= cv.len() + 14))
                    {
                        let cv_clone = cv.clone();
                        let cc_clone = cc.clone();
                        if let Some(count) = self.eval_small_tw_dp(&cv_clone, &cc_clone)? {
                            let id = if count == 0 {
                                ZERO_NODE
                            } else {
                                let storage =
                                    cv_clone.len().div_ceil(2) + cc_clone.len().div_ceil(2);
                                self.words += storage;
                                self.push_node(
                                    BigUint::from(count),
                                    DNodeKind::Recompute {
                                        vars: cv_clone.into_boxed_slice(),
                                        clauses: cc_clone.into_boxed_slice(),
                                    },
                                )?
                            };
                            self.cache_put(key, id);
                            if id == ZERO_NODE {
                                self.unsat_streak = self.unsat_streak.saturating_add(1);
                            } else {
                                self.unsat_streak = 0;
                            }
                            incoming = Some(Up::Node(id));
                            continue;
                        }
                    }
                    // Two-threshold node/word compaction: collapse small subtrees once 1/3 full,
                    // and any subtree once 3/4 full, via count-only CDCL search!
                    let collapse = self.allow_recompute
                        && ((self.nodes.len() >= self.node_soft_1
                            || self.words >= self.word_soft_1)
                            && cv.len() <= 24
                            || self.nodes.len() >= self.node_soft_2
                            || self.words >= self.word_soft_2);
                    if collapse {
                        let cv_clone = cv.clone();
                        let cc_clone = cc.clone();
                        let count = if let Some((c, hits)) = self.count_cache.get_mut(&key) {
                            *hits = hits.saturating_add(1);
                            c.clone()
                        } else {
                            match self.count_only(&cv_clone, &cc_clone, key.clone()) {
                                Ok(c) => c,
                                Err(SolveErr::Backjump(bj)) => {
                                    incoming = Some(Up::Backjump(bj));
                                    continue;
                                }
                                Err(SolveErr::Budget(e)) => return Err(e),
                            }
                        };
                        let id = if count == BigUint::ZERO {
                            ZERO_NODE
                        } else {
                            let storage = cv_clone.len().div_ceil(2) + cc_clone.len().div_ceil(2);
                            self.words += storage;
                            self.push_node(
                                count,
                                DNodeKind::Recompute {
                                    vars: cv_clone.into_boxed_slice(),
                                    clauses: cc_clone.into_boxed_slice(),
                                },
                            )?
                        };
                        self.cache_put(key, id);
                        if id == ZERO_NODE {
                            self.unsat_streak = self.unsat_streak.saturating_add(1);
                        } else {
                            self.unsat_streak = 0;
                        }
                        incoming = Some(Up::Node(id));
                        continue;
                    }
                    // Adaptive CDCL SAT-check + witness cache to escape UNSAT subtrees fast.
                    let immediate_sat = self.td_width > 60
                        && self.conflicts_seen >= 64
                        && self.unsat_streak >= 1
                        && cv.len() >= 25
                        && !self.witness_matches_trail(cv);
                    let streak_need = if self.conflicts_seen >= 256 { 4 } else { 8 };
                    if immediate_sat
                        || (cv.len() >= 20
                            && self.unsat_streak >= streak_need
                            && self.conflicts_seen >= self.next_sat_check
                            && !self.witness_matches_trail(cv))
                    {
                        let cv_clone = cv.clone();
                        let cap = if immediate_sat {
                            300_000
                        } else if self.conflicts_seen >= 256 {
                            150_000
                        } else {
                            30_000
                        };
                        match self.check_sat_component(&cv_clone, cap) {
                            Ok(Some(true)) => {
                                self.unsat_streak = 0;
                                self.next_sat_check = self.conflicts_seen + 48;
                            }
                            Ok(Some(false)) => {
                                self.cache_put(key, ZERO_NODE);
                                self.next_sat_check = self.conflicts_seen + 12;
                                incoming = Some(Up::Node(ZERO_NODE));
                                continue;
                            }
                            Ok(None) => self.next_sat_check = self.conflicts_seen + 96,
                            Err(SolveErr::Backjump(bj)) => {
                                self.next_sat_check = self.conflicts_seen + 12;
                                incoming = Some(Up::Backjump(bj));
                                continue;
                            }
                            Err(SolveErr::Budget(e)) => return Err(e),
                        }
                    }
                    let comp_vars = cv.clone();
                    let comp_clauses = cc.clone();
                    let (var, first_true) = self.choose_var(&comp_vars)?;
                    stack.push(Frame::Choice {
                        comp_vars,
                        comp_clauses,
                        key,
                        var,
                        first_true,
                        first_node: None,
                        first_reason: None,
                        implied_on_second: None,
                    });
                }
                Frame::Choice {
                    comp_vars,
                    comp_clauses,
                    var,
                    first_true,
                    first_node,
                    first_reason,
                    implied_on_second,
                    ..
                } => {
                    let is_first = first_node.is_none();
                    let sign = if is_first { *first_true } else { !*first_true };
                    let want = if sign { 1i8 } else { -1i8 };
                    if self.unit_vals[*var as usize] == -want {
                        incoming = Some(Up::Node(ZERO_NODE));
                        continue;
                    }
                    let branch_lit = mk_lit(*var as usize, sign);
                    let reason_opt = if is_first { None } else { *first_reason };
                    let extra_opt = if is_first { None } else { *implied_on_second };
                    let base_level = self.trail_lim.len();
                    self.push_level();
                    self.enqueue(branch_lit, reason_opt.unwrap_or(Reason::Decision));
                    let start_trail = self.trail.len();
                    let mut init_fail = false;
                    if let Some((p, r)) = extra_opt
                        && !self.enqueue(p, r)
                    {
                        init_fail = true;
                    }
                    if !init_fail {
                        for i in 0..self.learned_units.len() {
                            let u = self.learned_units[i];
                            if !self.enqueue(u, Reason::Unit) {
                                init_fail = true;
                                break;
                            }
                        }
                    }
                    if init_fail {
                        self.backtrack(base_level);
                        incoming = Some(Up::Node(ZERO_NODE));
                        continue;
                    }
                    if let Some(conflict) = self.propagate()? {
                        self.conflicts_seen += 1;
                        self.unsat_streak = self.unsat_streak.saturating_add(1);
                        if reason_opt.is_some() {
                            let (learned, max_l, _) = self.analyze(conflict, false)?;
                            self.backtrack(base_level);
                            self.add_learned_clause(&learned);
                            incoming = Some(Up::Backjump(max_l));
                            continue;
                        }
                        let (learned, bt, is_bj) = self.analyze(conflict, true)?;
                        self.backtrack(base_level);
                        if is_bj {
                            self.add_learned_clause(&learned);
                            incoming = Some(Up::Backjump(bt));
                            continue;
                        }
                        let learned_reason = if learned.len() == 1 {
                            self.add_learned_clause(&learned);
                            Some(Reason::Unit)
                        } else if learned.len() == 2 {
                            self.add_learned_clause(&learned);
                            Some(Reason::Binary(learned[1]))
                        } else if learned.len() >= 3 {
                            self.add_learned_clause(&learned).map(Reason::Clause)
                        } else {
                            None
                        };
                        if is_first
                            && let Some(Frame::Choice {
                                first_reason,
                                implied_on_second,
                                ..
                            }) = stack.last_mut()
                            && let Some(r) = learned_reason
                        {
                            if learned[0] == lit_neg(branch_lit) {
                                *first_reason = Some(r);
                            } else {
                                *implied_on_second = Some((learned[0], r));
                            }
                        }
                        if self.active_learned >= self.next_reduce {
                            self.reduce_learned_db()?;
                        }
                        incoming = Some(Up::Node(ZERO_NODE));
                        continue;
                    }
                    let parent_vars = comp_vars.clone();
                    let parent_clauses = comp_clauses.clone();
                    let mut forced_decision = Vec::new();
                    for &lit in &self.trail[start_trail..] {
                        let v = lit_var(lit) as u32;
                        if self.is_decision[v as usize] && parent_vars.binary_search(&v).is_ok() {
                            forced_decision.push(lit);
                        }
                    }
                    let (free_decisions, subcomponents) =
                        self.decompose(&parent_vars, &parent_clauses)?;
                    let has_siblings = subcomponents.len() >= 2;
                    let journal_mark = self.cache_journal.len();
                    if has_siblings {
                        self.unchecked_siblings += 1;
                    }
                    stack.push(Frame::Branch {
                        base_level,
                        is_root: false,
                        forced_decision,
                        free_decisions,
                        subcomponents,
                        idx: 0,
                        child_nodes: Vec::new(),
                        journal_mark,
                        has_siblings,
                    });
                }
            }
        }

        match incoming {
            Some(Up::Node(id)) => Ok(id),
            _ => Ok(ZERO_NODE),
        }
    }
}

/// Compact reachable d-DNNF nodes from `root` to drop dead/backjumped branches.
fn compact_nodes(nodes: Vec<DNode>, root: usize) -> (Vec<DNode>, usize, usize) {
    let mut live = vec![false; nodes.len()];
    let mut todo = vec![root];
    live[root] = true;
    while let Some(id) = todo.pop() {
        match &nodes[id].kind {
            DNodeKind::Zero
            | DNodeKind::One
            | DNodeKind::Words { .. }
            | DNodeKind::Recompute { .. }
            | DNodeKind::Parity { .. }
            | DNodeKind::Local(_)
            | DNodeKind::Separate(_)
            | DNodeKind::Sat2(_)
            | DNodeKind::Monotone(_)
            | DNodeKind::ClauseCut(_)
            | DNodeKind::TwinCut(_)
            | DNodeKind::SmallCnf(_)
            | DNodeKind::SmallAllDec(_) => {}
            DNodeKind::Assign { child, .. } => {
                if !live[*child] {
                    live[*child] = true;
                    todo.push(*child);
                }
            }
            DNodeKind::Choice { low, high, .. } => {
                for &c in [low, high] {
                    if !live[c] {
                        live[c] = true;
                        todo.push(c);
                    }
                }
            }
            DNodeKind::Product(children) => {
                for &c in children {
                    if !live[c] {
                        live[c] = true;
                        todo.push(c);
                    }
                }
            }
        }
    }
    let mut remap = vec![0usize; nodes.len()];
    let mut out = Vec::new();
    let mut words = 0usize;
    for (id, node) in nodes.into_iter().enumerate() {
        if !live[id] {
            continue;
        }
        remap[id] = out.len();
        words += node.count.bits().div_ceil(64) as usize;
        match &node.kind {
            DNodeKind::Words { vars, allowed } => words += allowed.len() + vars.len().div_ceil(2),
            DNodeKind::Recompute { vars, clauses } => {
                words += vars.len().div_ceil(2) + clauses.len().div_ceil(2);
            }
            DNodeKind::Parity { free, pivots } => {
                words += free.len().div_ceil(2)
                    + pivots
                        .iter()
                        .map(|p| 1 + p.others.len().div_ceil(2))
                        .sum::<usize>();
            }
            DNodeKind::Assign { forced, free, .. } => {
                words += forced.len().div_ceil(2) + free.len().div_ceil(2);
            }
            DNodeKind::Product(children) => words += children.len().div_ceil(2),
            _ => {}
        }
        out.push(node);
    }
    for node in &mut out {
        match &mut node.kind {
            DNodeKind::Assign { child, .. } => *child = remap[*child],
            DNodeKind::Choice { low, high, .. } => {
                *low = remap[*low];
                *high = remap[*high];
            }
            DNodeKind::Product(children) => {
                for c in children.iter_mut() {
                    *c = remap[*c];
                }
            }
            _ => {}
        }
    }
    (out, remap[root], words)
}

/// Try arbitrary-width GF(2) parity solving for a pure-XOR component.
fn try_parity(
    n: usize,
    is_projected: &[bool],
    clauses: &[Vec<CLit>],
    b: &mut Budget,
) -> Res<Option<DNode>> {
    if clauses.is_empty() {
        return Ok(None);
    }
    let first_vars: Vec<usize> = clauses[0].iter().map(|&l| lit_var(l)).collect();
    if first_vars.len() > 1
        && !clauses[1..].iter().any(|c| {
            c.len() == first_vars.len() && c.iter().zip(&first_vars).all(|(&l, &v)| lit_var(l) == v)
        })
    {
        return Ok(None);
    }
    let mut blocks = HashMap::<Vec<usize>, (bool, usize)>::new();
    let mut equations = Vec::<(Vec<usize>, bool)>::new();
    for c in clauses {
        b.tick(1 + c.len() as u64)?;
        let vars: Vec<usize> = c.iter().map(|&l| lit_var(l)).collect();
        let rhs = c.iter().filter(|&&l| !lit_pos(l)).count().is_multiple_of(2);
        let (val, count) = blocks.entry(vars.clone()).or_insert_with(|| {
            equations.push((vars, rhs));
            (rhs, 0usize)
        });
        if *val != rhs {
            return Ok(None);
        }
        *count += 1;
    }
    for (vars, (_, count)) in blocks {
        if vars.len() > 20 || 1usize.checked_shl((vars.len() - 1) as u32) != Some(count) {
            return Ok(None);
        }
    }

    // Gaussian elimination over GF(2) using packed u64 bitsets.
    let w = n.div_ceil(64);
    let mut rows: Vec<(Vec<u64>, bool)> = equations
        .into_iter()
        .map(|(vars, rhs)| {
            let mut bits = vec![0u64; w];
            for v in vars {
                bits[v >> 6] |= 1u64 << (v & 63);
            }
            (bits, rhs)
        })
        .collect();

    let mut free = Vec::new();
    let mut pivots = Vec::new();
    let hidden = (0..n).filter(|&v| !is_projected[v]);
    let proj = (0..n).filter(|&v| is_projected[v]);
    for col in hidden.chain(proj) {
        let word = col >> 6;
        let bit = 1u64 << (col & 63);
        b.tick(1 + (rows.len() * w.min(16)) as u64)?;
        let Some(j) = rows.iter().position(|(r, _)| r[word] & bit != 0) else {
            if is_projected[col] {
                free.push(col as u32);
            }
            continue;
        };
        let (pivot, rhs) = rows.swap_remove(j);
        for (r, val) in &mut rows {
            if r[word] & bit != 0 {
                for wi in 0..w {
                    r[wi] ^= pivot[wi];
                }
                *val ^= rhs;
            }
        }
        let mut others = Vec::new();
        for (wi, &mask_w) in pivot.iter().enumerate() {
            let mut m = mask_w;
            if wi == word {
                m &= !bit;
            }
            while m != 0 {
                let tz = m.trailing_zeros() as usize;
                others.push(((wi << 6) | tz) as u32);
                m &= m - 1;
            }
        }
        pivots.push(ParityPivot {
            index: col as u32,
            rhs,
            others: others.into_boxed_slice(),
        });
    }
    if rows.iter().any(|&(_, rhs)| rhs) {
        return Ok(Some(DNode {
            count: BigUint::ZERO,
            kind: DNodeKind::Zero,
        }));
    }
    let count = BigUint::from(1u8) << free.len();
    Ok(Some(DNode {
        count,
        kind: DNodeKind::Parity {
            free: free.into_boxed_slice(),
            pivots: pivots.into_boxed_slice(),
        },
    }))
}

/// Partition preprocessed active variables and clauses into connected components.
pub(super) fn split_initial_components(
    n: usize,
    clauses: &[Vec<CLit>],
    b: &mut Budget,
) -> Res<Vec<(Vec<usize>, Vec<Vec<CLit>>)>> {
    if n == 0 || clauses.is_empty() {
        return Ok(Vec::new());
    }
    let mut occ = vec![Vec::<usize>::new(); n];
    for (cid, c) in clauses.iter().enumerate() {
        b.tick(1 + c.len() as u64)?;
        for &l in c {
            occ[lit_var(l)].push(cid);
        }
    }
    let mut seen_v = vec![false; n];
    let mut seen_c = vec![false; clauses.len()];
    let mut result = Vec::new();
    let mut queue = Vec::new();
    for start in 0..n {
        if seen_v[start] {
            continue;
        }
        seen_v[start] = true;
        queue.clear();
        queue.push(start);
        let mut vars = Vec::new();
        let mut cls = Vec::new();
        let mut head = 0;
        while head < queue.len() {
            let v = queue[head];
            head += 1;
            vars.push(v);
            for &cid in &occ[v] {
                if !seen_c[cid] {
                    seen_c[cid] = true;
                    cls.push(cid);
                    for &l in &clauses[cid] {
                        let w = lit_var(l);
                        if !seen_v[w] {
                            seen_v[w] = true;
                            queue.push(w);
                        }
                    }
                }
            }
        }
        vars.sort_unstable();
        let mut local_map = HashMap::with_capacity(vars.len());
        for (i, &v) in vars.iter().enumerate() {
            local_map.insert(v, i);
        }
        let local_clauses: Vec<Vec<CLit>> = cls
            .into_iter()
            .map(|cid| {
                let mut row: Vec<CLit> = clauses[cid]
                    .iter()
                    .map(|&l| mk_lit(local_map[&lit_var(l)], lit_pos(l)))
                    .collect();
                row.sort_unstable();
                row
            })
            .collect();
        result.push((vars, local_clauses));
    }
    Ok(result)
}

/// Factor shared literal blocks (`|S| >= 4`, occurring in `>= 2` clauses of len `>= 6`)
/// into deterministic 2-input OR-chains ordered along short-clause min-fill rank,
/// returning the expanded `(cur_n, work_clauses, td_ext)` whenever factoring shrinks
/// clauses and produces a tighter tree decomposition.
fn factor_wide_clauses(
    n: usize,
    clauses: &[Vec<CLit>],
    b: &mut Budget,
) -> Res<Option<(usize, Vec<Vec<CLit>>, TreeDecomp)>> {
    if n == 0 || n > 600 {
        return Ok(None);
    }
    // 1. Compute greedy min-fill elimination rank on short clauses (`len <= 5`).
    let mut adj = vec![Vec::<usize>::new(); n];
    for c in clauses {
        if c.len() <= 5 {
            b.tick(1 + c.len() as u64)?;
            for i in 0..c.len() {
                let u = lit_var(c[i]);
                for &l2 in &c[i + 1..] {
                    let v = lit_var(l2);
                    if u != v {
                        adj[u].push(v);
                        adj[v].push(u);
                    }
                }
            }
        }
    }
    for row in &mut adj {
        row.sort_unstable();
        row.dedup();
    }
    let mut alive = vec![true; n];
    let mut short_rank = vec![0usize; n];
    let mut mark = vec![0u32; n];
    let mut stamp = 0u32;
    for step in 0..n {
        let mut best_v = usize::MAX;
        let mut best_key = (usize::MAX, usize::MAX);
        for v in 0..n {
            if !alive[v] {
                continue;
            }
            let nb: Vec<usize> = adj[v].iter().copied().filter(|&u| alive[u]).collect();
            let deg = nb.len();
            if deg <= 1 {
                best_v = v;
                break;
            }
            let mut fill = 0usize;
            if deg <= 24 {
                stamp = stamp.wrapping_add(1);
                if stamp == 0 {
                    mark.fill(0);
                    stamp = 1;
                }
                for &u in &nb {
                    mark[u] = stamp;
                }
                for &u in &nb {
                    let mut common = 0usize;
                    for &w in &adj[u] {
                        if mark[w] == stamp {
                            common += 1;
                        }
                    }
                    fill += deg.saturating_sub(1 + common);
                }
                fill /= 2;
            } else {
                fill = deg * (deg - 1) / 2;
            }
            let key = (fill, deg);
            if key < best_key {
                best_key = key;
                best_v = v;
            }
        }
        b.tick(1 + n as u64)?;
        alive[best_v] = false;
        short_rank[best_v] = step;
        let nb: Vec<usize> = adj[best_v].iter().copied().filter(|&u| alive[u]).collect();
        if nb.len() <= 24 {
            for i in 0..nb.len() {
                let u = nb[i];
                for &w in &nb[i + 1..] {
                    if adj[u].binary_search(&w).is_err() {
                        let p = adj[u].partition_point(|&x| x < w);
                        adj[u].insert(p, w);
                    }
                    if adj[w].binary_search(&u).is_err() {
                        let p = adj[w].partition_point(|&x| x < u);
                        adj[w].insert(p, u);
                    }
                }
            }
        }
    }

    let is_subset = |sub: &[CLit], sup: &[CLit]| -> bool {
        if sub.len() > sup.len() {
            return false;
        }
        let (mut i, mut j) = (0usize, 0usize);
        while i < sub.len() && j < sup.len() {
            if sub[i] == sup[j] {
                i += 1;
                j += 1;
            } else if sup[j] < sub[i] {
                j += 1;
            } else {
                return false;
            }
        }
        i == sub.len()
    };

    // 2. Greedily factor shared literal blocks (`|S| >= 4`, `count >= 2`) into deterministic
    //    2-input OR-chains `z_i <-> (cur | l_i)` ordered by `short_rank`. Stop once max clause
    //    length drops to `<= 8` so we avoid bloating `cur_n` with tiny non-TW-reducing blocks.
    let mut work_clauses = clauses.to_vec();
    let mut cur_n = n;
    let max_n = if n <= 256 { 256 } else { (n + 160).min(700) };
    let mut inter = Vec::<CLit>::new();

    for _ in 0..32 {
        let max_len = work_clauses.iter().map(Vec::len).max().unwrap_or(0);
        if max_len <= 8 {
            break;
        }
        let mut wide: Vec<usize> = (0..work_clauses.len())
            .filter(|&i| work_clauses[i].len() >= 6)
            .collect();
        if wide.len() < 2 {
            break;
        }
        if wide.len() > 96 {
            wide.truncate(96);
        }
        let mut best_gain = 0usize;
        let mut best_sub = Vec::<CLit>::new();
        for a in 0..wide.len() {
            let ca = &work_clauses[wide[a]];
            for d in (a + 1)..wide.len() {
                let cd = &work_clauses[wide[d]];
                inter.clear();
                let (mut i, mut j) = (0usize, 0usize);
                while i < ca.len() && j < cd.len() {
                    if ca[i] == cd[j] {
                        inter.push(ca[i]);
                        i += 1;
                        j += 1;
                    } else if ca[i] < cd[j] {
                        i += 1;
                    } else {
                        j += 1;
                    }
                }
                if inter.len() < 4 || cur_n + inter.len() - 1 > max_n {
                    continue;
                }
                b.tick(wide.len() as u64)?;
                let mut cnt = 0usize;
                for &wi in &wide {
                    if is_subset(&inter, &work_clauses[wi]) {
                        cnt += 1;
                    }
                }
                let gain = (inter.len() - 1) * cnt;
                if gain > best_gain || (gain == best_gain && inter.len() > best_sub.len()) {
                    best_gain = gain;
                    best_sub.clear();
                    best_sub.extend_from_slice(&inter);
                }
            }
        }
        if best_sub.is_empty() {
            break;
        }
        let sub_sorted = best_sub.clone();
        let mut sub_chain = best_sub;
        sub_chain.sort_unstable_by_key(|&l| {
            let v = lit_var(l);
            (short_rank.get(v).copied().unwrap_or(usize::MAX), l)
        });

        let prev_len = work_clauses.len();
        let mut cur = sub_chain[0];
        for &lit in &sub_chain[1..] {
            let z = cur_n;
            cur_n += 1;
            let zp = mk_lit(z, true);
            let zn = mk_lit(z, false);
            let mut c1 = vec![zn, cur, lit];
            c1.sort_unstable();
            let mut c2 = vec![zp, lit_neg(cur)];
            c2.sort_unstable();
            let mut c3 = vec![zp, lit_neg(lit)];
            c3.sort_unstable();
            work_clauses.push(c1);
            work_clauses.push(c2);
            work_clauses.push(c3);
            cur = zp;
        }
        for c in &mut work_clauses[..prev_len] {
            if c.len() >= sub_sorted.len() && is_subset(&sub_sorted, c) {
                c.retain(|l| sub_sorted.binary_search(l).is_err());
                c.push(cur);
                c.sort_unstable();
                c.dedup();
            }
        }
    }

    if cur_n == n {
        return Ok(None);
    }
    work_clauses.sort_unstable();
    work_clauses.dedup();
    let all_true = vec![true; cur_n];
    let Some(td_ext) = TreeDecomp::compute(cur_n, &all_true, &work_clauses, b)? else {
        return Ok(None);
    };
    Ok(Some((cur_n, work_clauses, td_ext)))
}

/// Try compiling an all-visible (or deterministic-auxiliary-extended) CNF via
/// top-hub splitting (depth <= 2, up to 4 branches) into `local::Tree::compile_clits`
/// leaves whenever direct `local::Tree` exceeded storage/width (`td.width in 19..=22`).
fn try_hub_split_local(
    orig_n: usize,
    cur_n: usize,
    clauses: &[Vec<CLit>],
    td: &TreeDecomp,
    b: &mut Budget,
) -> Res<Option<(Vec<DNode>, usize)>> {
    if !(19..=22).contains(&td.width) || cur_n > 400 || orig_n < 2 {
        return Ok(None);
    }
    let mut deg = vec![0usize; orig_n];
    for c in clauses {
        for &l in c {
            let v = lit_var(l);
            if v < orig_n {
                deg[v] += 1;
            }
        }
    }
    let mut cands: Vec<usize> = (0..orig_n).filter(|&v| deg[v] > 0).collect();
    cands.sort_unstable_by_key(|&v| (td.dist[v] > 1, std::cmp::Reverse(deg[v]), v));
    let hubs: Vec<usize> = cands.into_iter().take(2).collect();
    if hubs.is_empty() {
        return Ok(None);
    }

    let mut nodes = vec![
        DNode {
            count: BigUint::ZERO,
            kind: DNodeKind::Zero,
        },
        DNode {
            count: BigUint::from(1u8),
            kind: DNodeKind::One,
        },
    ];

    fn rec(
        depth: usize,
        orig_n: usize,
        cur_n: usize,
        hubs: &[usize],
        scope_orig: &[usize],
        clauses: &[Vec<CLit>],
        nodes: &mut Vec<DNode>,
        b: &mut Budget,
    ) -> Res<Option<usize>> {
        // First try direct `local::Tree::compile_clits` on each connected component when depth > 0.
        if depth > 0 {
            let mut in_cl = vec![false; cur_n];
            for c in clauses {
                for &l in c {
                    in_cl[lit_var(l)] = true;
                }
            }
            let mut active = Vec::new();
            let mut map = vec![usize::MAX; cur_n];
            for v in 0..cur_n {
                if in_cl[v] {
                    map[v] = active.len();
                    active.push(v);
                }
            }
            let mut compact = Vec::with_capacity(clauses.len());
            for c in clauses {
                let mut row: Vec<CLit> = c
                    .iter()
                    .map(|&l| mk_lit(map[lit_var(l)], lit_pos(l)))
                    .collect();
                row.sort_unstable();
                compact.push(row);
            }
            let comps = split_initial_components(active.len(), &compact, b)?;
            let mut comp_nodes = Vec::with_capacity(comps.len());
            let mut prod = BigUint::from(1u8);
            let mut all_ok = true;
            for (lv, lc) in comps {
                let all_t = vec![true; lv.len()];
                let td_c = TreeDecomp::compute(lv.len(), &all_t, &lc, b)?;
                let compiled = if let Some(ref tdc) = td_c
                    && tdc.width <= 19
                {
                    super::local::Tree::compile_clits(lv.len(), &lc, &tdc.order, b)?
                } else {
                    None
                };
                let Some((mut tree, total, _w)) = compiled else {
                    all_ok = false;
                    break;
                };
                if total == BigUint::ZERO {
                    return Ok(Some(ZERO_NODE));
                }
                let piv_map: Vec<usize> = lv
                    .iter()
                    .map(|&x| {
                        let g = active[x];
                        if g < orig_n { g } else { usize::MAX }
                    })
                    .collect();
                tree.remap_pivots(&piv_map);
                let nid = nodes.len();
                prod *= &total;
                nodes.push(DNode {
                    count: total,
                    kind: DNodeKind::Local(Box::new(tree)),
                });
                comp_nodes.push(nid);
            }
            if all_ok {
                let id = if comp_nodes.is_empty() {
                    ONE_NODE
                } else if comp_nodes.len() == 1 {
                    comp_nodes[0]
                } else {
                    let nid = nodes.len();
                    nodes.push(DNode {
                        count: prod,
                        kind: DNodeKind::Product(comp_nodes.into_boxed_slice()),
                    });
                    nid
                };
                return Ok(Some(id));
            }
        }

        if depth >= hubs.len() {
            return Ok(None);
        }
        let Some(&hub) = hubs[depth..]
            .iter()
            .find(|&&h| scope_orig.binary_search(&h).is_ok())
        else {
            return Ok(None);
        };

        let mut branch_ids = [ZERO_NODE; 2];
        for (bi, sign) in [false, true].into_iter().enumerate() {
            let mut vals = vec![0i8; cur_n];
            let mut q = vec![mk_lit(hub, sign)];
            let mut rem: Vec<Vec<CLit>> = clauses.to_vec();
            let mut conflict = false;
            while !q.is_empty() && !conflict {
                for u in q.drain(..) {
                    let v = lit_var(u);
                    let want = if lit_pos(u) { 1i8 } else { -1i8 };
                    if vals[v] != 0 {
                        if vals[v] != want {
                            conflict = true;
                            break;
                        }
                        continue;
                    }
                    vals[v] = want;
                }
                if conflict {
                    break;
                }
                let mut keep = 0;
                for i in 0..rem.len() {
                    let mut sat = false;
                    let mut w = 0;
                    for j in 0..rem[i].len() {
                        let l = rem[i][j];
                        let lv = vals[lit_var(l)] * if lit_pos(l) { 1 } else { -1 };
                        if lv > 0 {
                            sat = true;
                            break;
                        }
                        if lv == 0 {
                            rem[i][w] = l;
                            w += 1;
                        }
                    }
                    if sat {
                        continue;
                    }
                    rem[i].truncate(w);
                    if w == 0 {
                        conflict = true;
                        break;
                    }
                    if w == 1 {
                        q.push(rem[i][0]);
                        continue;
                    }
                    rem.swap(keep, i);
                    keep += 1;
                }
                rem.truncate(keep);
            }
            if conflict {
                branch_ids[bi] = ZERO_NODE;
                continue;
            }
            let mut in_rem = vec![false; cur_n];
            for c in &rem {
                for &l in c {
                    in_rem[lit_var(l)] = true;
                }
            }
            let mut forced = Vec::<CLit>::new();
            let mut free = Vec::<u32>::new();
            let mut next_scope = Vec::<usize>::new();
            for &v in scope_orig {
                if v == hub {
                    continue;
                }
                if vals[v] != 0 {
                    forced.push(mk_lit(v, vals[v] > 0));
                } else if !in_rem[v] {
                    free.push(v as u32);
                } else {
                    next_scope.push(v);
                }
            }
            let child = if rem.is_empty() {
                ONE_NODE
            } else {
                let Some(cid) = rec(depth + 1, orig_n, cur_n, hubs, &next_scope, &rem, nodes, b)?
                else {
                    return Ok(None);
                };
                cid
            };
            branch_ids[bi] = if child == ZERO_NODE {
                ZERO_NODE
            } else if forced.is_empty() && free.is_empty() {
                child
            } else {
                let count = &nodes[child].count << free.len();
                let nid = nodes.len();
                nodes.push(DNode {
                    count,
                    kind: DNodeKind::Assign {
                        forced: forced.into_boxed_slice(),
                        free: free.into_boxed_slice(),
                        child,
                    },
                });
                nid
            };
        }

        let (low, high) = (branch_ids[0], branch_ids[1]);
        let id = if low == ZERO_NODE && high == ZERO_NODE {
            ZERO_NODE
        } else if low == ZERO_NODE {
            let count = nodes[high].count.clone();
            let nid = nodes.len();
            nodes.push(DNode {
                count,
                kind: DNodeKind::Assign {
                    forced: Box::new([mk_lit(hub, true)]),
                    free: Box::new([]),
                    child: high,
                },
            });
            nid
        } else if high == ZERO_NODE {
            let count = nodes[low].count.clone();
            let nid = nodes.len();
            nodes.push(DNode {
                count,
                kind: DNodeKind::Assign {
                    forced: Box::new([mk_lit(hub, false)]),
                    free: Box::new([]),
                    child: low,
                },
            });
            nid
        } else {
            let count = &nodes[low].count + &nodes[high].count;
            let nid = nodes.len();
            nodes.push(DNode {
                count,
                kind: DNodeKind::Choice {
                    var: hub as u32,
                    low,
                    high,
                },
            });
            nid
        };
        Ok(Some(id))
    }

    let init_scope: Vec<usize> = (0..orig_n).collect();
    let Some(root) = rec(0, orig_n, cur_n, &hubs, &init_scope, clauses, &mut nodes, b)? else {
        return Ok(None);
    };
    let (nodes, root, _w) = compact_nodes(nodes, root);
    Ok(Some((nodes, root)))
}

/// Compile one connected component into a `CompPlan`.
/// When `raw_for_complement` is `true`, skips parity and support minimization so
/// every variable marked in `is_projected` appears explicitly in the Decision-DNNF.
pub(super) fn compile_component(
    active_to_orig: Vec<usize>,
    is_projected: Vec<bool>,
    clauses: Vec<Vec<CLit>>,
    raw_for_complement: bool,
    b: &mut Budget,
) -> Res<CompPlan> {
    let n = active_to_orig.len();
    // Fast-path: pure parity component (for non-complement components).
    if !raw_for_complement && let Some(node) = try_parity(n, &is_projected, &clauses, b)? {
        let total = node.count.clone();
        let needs_completion = is_projected.iter().any(|&p| !p);
        return Ok(CompPlan {
            active_to_orig,
            is_decision: is_projected,
            clauses: if needs_completion {
                clauses
            } else {
                Vec::new()
            },
            orig_bin: Vec::new(),
            orig_long: Vec::new(),
            td_rank: Vec::new(),
            can_branch: Vec::new(),
            nodes: vec![node],
            root: 0,
            complement: false,
            scopes: Vec::new(),
            total,
        });
    }

    // Fast-path: exact clause-cut component OR-convolution / antichain DP (Track 1 & Track 3).
    if !raw_for_complement
        && let Some((plan, _w)) =
            super::clause_cut::ClauseCutPlan::compile(n, &is_projected, &clauses, b)?
    {
        let total = plan.total.clone();
        let kind = if total == BigUint::ZERO {
            DNodeKind::Zero
        } else {
            DNodeKind::ClauseCut(Box::new(plan))
        };
        let needs_completion = is_projected.iter().any(|&p| !p);
        return Ok(CompPlan {
            active_to_orig,
            is_decision: is_projected,
            clauses: if needs_completion {
                clauses
            } else {
                Vec::new()
            },
            orig_bin: Vec::new(),
            orig_long: Vec::new(),
            td_rank: Vec::new(),
            can_branch: Vec::new(),
            nodes: vec![DNode {
                count: total.clone(),
                kind,
            }],
            root: 0,
            complement: false,
            scopes: Vec::new(),
            total,
        });
    }

    // Stage 1 & 2: Compute tree decomposition and independent support.
    // For Track 1 (all projected) with tight treewidth (tw <= 24), keep all variables
    // in `is_decision` unless independent support shrinks variables by > 2x, so that
    // small TD separator bags stay intact and split cleanly!
    let all_proj = is_projected.iter().all(|&p| p);
    let (is_decision, td) = if raw_for_complement {
        let td = TreeDecomp::compute(n, &is_projected, &clauses, b)?;
        (is_projected, td)
    } else if all_proj {
        let td_full = TreeDecomp::compute(n, &is_projected, &clauses, b)?;
        // Fast bottom-up separator-table DP on all-visible low-TW components!
        if let Some(ref tdf) = td_full {
            if n <= 127 && tdf.width <= 25 {
                if let Some((tables, total, _w)) =
                    super::separate::Tables::compile_clits(n, &clauses, &tdf.order, b)?
                {
                    let kind = if total == BigUint::ZERO {
                        DNodeKind::Zero
                    } else {
                        DNodeKind::Separate(Box::new(tables))
                    };
                    return Ok(CompPlan {
                        active_to_orig,
                        is_decision: is_projected,
                        clauses: Vec::new(),
                        orig_bin: Vec::new(),
                        orig_long: Vec::new(),
                        td_rank: Vec::new(),
                        can_branch: Vec::new(),
                        nodes: vec![DNode {
                            count: total.clone(),
                            kind,
                        }],
                        root: 0,
                        complement: false,
                        scopes: Vec::new(),
                        total,
                    });
                }
            }
            if tdf.width <= 20 {
                if let Some((tree, total, _w)) =
                    super::local::Tree::compile_clits(n, &clauses, &tdf.order, b)?
                {
                    let kind = if total == BigUint::ZERO {
                        DNodeKind::Zero
                    } else {
                        DNodeKind::Local(Box::new(tree))
                    };
                    return Ok(CompPlan {
                        active_to_orig,
                        is_decision: is_projected,
                        clauses: Vec::new(),
                        orig_bin: Vec::new(),
                        orig_long: Vec::new(),
                        td_rank: Vec::new(),
                        can_branch: Vec::new(),
                        nodes: vec![DNode {
                            count: total.clone(),
                            kind,
                        }],
                        root: 0,
                        complement: false,
                        scopes: Vec::new(),
                        total,
                    });
                }
            }
        }
        // Deterministic shared-OR factoring for wide clauses inflating primal treewidth!
        // Tries `local::Tree::compile_clits` first, and if the expanded formula still beats
        // the original TW (`td_ext.width <= 22`), runs `Solver` on the factored CNF directly
        // (every auxiliary `z_i` is uniquely determined by `0..n` -> exact 1-to-1 counting!).
        if n <= 600
            && clauses.iter().filter(|c| c.len() >= 6).count() >= 4
            && let Some((cur_n, work_clauses, td_ext)) = factor_wide_clauses(n, &clauses, b)?
        {
            if td_ext.width <= 20
                && let Some((tree, total, _w)) =
                    super::local::Tree::compile_clits(cur_n, &work_clauses, &td_ext.order, b)?
            {
                let kind = if total == BigUint::ZERO {
                    DNodeKind::Zero
                } else {
                    DNodeKind::Local(Box::new(tree))
                };
                return Ok(CompPlan {
                    active_to_orig,
                    is_decision: is_projected,
                    clauses: Vec::new(),
                    orig_bin: Vec::new(),
                    orig_long: Vec::new(),
                    td_rank: Vec::new(),
                    can_branch: Vec::new(),
                    nodes: vec![DNode {
                        count: total.clone(),
                        kind,
                    }],
                    root: 0,
                    complement: false,
                    scopes: Vec::new(),
                    total,
                });
            }
            if let Some((nodes, root)) = try_hub_split_local(n, cur_n, &work_clauses, &td_ext, b)? {
                let total = nodes[root].count.clone();
                return Ok(CompPlan {
                    active_to_orig,
                    is_decision: is_projected,
                    clauses: Vec::new(),
                    orig_bin: Vec::new(),
                    orig_long: Vec::new(),
                    td_rank: Vec::new(),
                    can_branch: Vec::new(),
                    nodes,
                    root,
                    complement: false,
                    scopes: Vec::new(),
                    total,
                });
            }
            let orig_w = td_full.as_ref().map_or(usize::MAX, |t| t.width);
            if td_ext.width <= 22 && td_ext.width < orig_w {
                let mut ext_dec = vec![false; cur_n];
                ext_dec[..n].fill(true);
                let ext_branch = vec![true; cur_n];
                let mut solver =
                    Solver::new(cur_n, ext_dec.clone(), &work_clauses, Some(td_ext), b)?;
                solver.can_branch = ext_branch.clone();
                solver.allow_recompute = true;
                let root = solver.solve_root()?;
                let (nodes, root, _words) = compact_nodes(solver.nodes, root);
                let has_recompute = nodes
                    .iter()
                    .any(|node| matches!(node.kind, DNodeKind::Recompute { .. }));
                let (orig_bin, orig_long, td_rank, saved_can_branch) = if has_recompute {
                    let mut bins = Vec::new();
                    let mut longs = Vec::new();
                    for c in &work_clauses {
                        if c.len() == 2 {
                            bins.push((c[0], c[1]));
                        } else if c.len() >= 3 {
                            longs.push(c.clone());
                        }
                    }
                    (bins, longs, solver.td_rank, ext_branch)
                } else {
                    (Vec::new(), Vec::new(), Vec::new(), Vec::new())
                };
                let total = nodes[root].count.clone();
                return Ok(CompPlan {
                    active_to_orig,
                    is_decision: ext_dec,
                    clauses: Vec::new(),
                    orig_bin,
                    orig_long,
                    td_rank,
                    can_branch: saved_can_branch,
                    nodes,
                    root,
                    complement: false,
                    scopes: Vec::new(),
                    total,
                });
            }
        }
        // Fast-path: exact twin-clause quotient DP for pure-negative binary components + >16 positive cross-clauses.
        if let Some((plan, _w)) = super::twin_cut::TwinCutPlan::compile(n, &clauses, b)? {
            let total = plan.total.clone();
            let kind = if total == BigUint::ZERO {
                DNodeKind::Zero
            } else {
                DNodeKind::TwinCut(Box::new(plan))
            };
            return Ok(CompPlan {
                active_to_orig,
                is_decision: is_projected,
                clauses: Vec::new(),
                orig_bin: Vec::new(),
                orig_long: Vec::new(),
                td_rank: Vec::new(),
                can_branch: Vec::new(),
                nodes: vec![DNode {
                    count: total.clone(),
                    kind,
                }],
                root: 0,
                complement: false,
                scopes: Vec::new(),
                total,
            });
        }
        // Dedicated bitwise solver for unate/monotone 2/3-CNF components (`n <= 127`)!
        if n <= 127 && clauses.iter().all(|c| c.len() == 2 || c.len() == 3) {
            if let Some((plan, _w)) = super::monotone::MonotonePlan::compile(n, &clauses, b)? {
                let total = plan.total.clone();
                let kind = if total == BigUint::ZERO {
                    DNodeKind::Zero
                } else {
                    DNodeKind::Monotone(Box::new(plan))
                };
                return Ok(CompPlan {
                    active_to_orig,
                    is_decision: is_projected,
                    clauses: Vec::new(),
                    orig_bin: Vec::new(),
                    orig_long: Vec::new(),
                    td_rank: Vec::new(),
                    can_branch: Vec::new(),
                    nodes: vec![DNode {
                        count: total.clone(),
                        kind,
                    }],
                    root: 0,
                    complement: false,
                    scopes: Vec::new(),
                    total,
                });
            }
        }
        // Dedicated weighted factor-contraction + TW-DP solver for pure 2-SAT (`n <= 127`)!
        if n <= 127 && clauses.iter().all(|c| c.len() == 2) {
            if let Some((plan, _w)) = super::sat2::Sat2Plan::compile(n, &clauses, b)? {
                let total = plan.total.clone();
                let kind = if total == BigUint::ZERO {
                    DNodeKind::Zero
                } else {
                    DNodeKind::Sat2(Box::new(plan))
                };
                return Ok(CompPlan {
                    active_to_orig,
                    is_decision: is_projected,
                    clauses: Vec::new(),
                    orig_bin: Vec::new(),
                    orig_long: Vec::new(),
                    td_rank: Vec::new(),
                    can_branch: Vec::new(),
                    nodes: vec![DNode {
                        count: total.clone(),
                        kind,
                    }],
                    root: 0,
                    complement: false,
                    scopes: Vec::new(),
                    total,
                });
            }
        }
        let low_tw = td_full.as_ref().is_some_and(|t| t.width <= 20);
        let dense_no_bin = td_full.as_ref().is_some_and(|t| t.width > 60)
            && clauses.len() >= 3 * n
            && clauses.iter().all(|c| c.len() >= 3);
        if (low_tw && n <= 600) || dense_no_bin {
            (is_projected, td_full)
        } else {
            let minimized = minimize_support(n, &is_projected, &clauses, b)?;
            let dec_count = minimized.iter().filter(|&&d| d).count();
            if low_tw && dec_count * 4 >= n * 3 {
                (is_projected, td_full)
            } else {
                let td = if dec_count == n {
                    td_full
                } else {
                    TreeDecomp::compute(n, &minimized, &clauses, b)?
                };
                (minimized, td)
            }
        }
    } else {
        let minimized = minimize_support(n, &is_projected, &clauses, b)?;
        let td = TreeDecomp::compute(n, &minimized, &clauses, b)?;
        (minimized, td)
    };

    // Fast `u128`-bitset exact counter for high-treewidth all-decision small CNFs
    // (`n <= 127`, `m <= 512`, `td_w >= 21`, `m / n <= 3.5`).
    let td_w = td.as_ref().map_or(usize::MAX, |t| t.width);
    if !raw_for_complement
        && n <= 127
        && clauses.len() <= 512
        && td_w >= 21
        && clauses.len() * 10 <= n * 35
        && is_decision.iter().all(|&d| d)
        && let Some((plan, _w)) = super::small_all_dec::SmallAllDecPlan::compile(n, &clauses, b)?
    {
        let total = plan.total.clone();
        let kind = if total == BigUint::ZERO {
            DNodeKind::Zero
        } else {
            DNodeKind::SmallAllDec(Box::new(plan))
        };
        return Ok(CompPlan {
            active_to_orig,
            is_decision,
            clauses: Vec::new(),
            orig_bin: Vec::new(),
            orig_long: Vec::new(),
            td_rank: Vec::new(),
            can_branch: Vec::new(),
            nodes: vec![DNode {
                count: total.clone(),
                kind,
            }],
            root: 0,
            complement: false,
            scopes: Vec::new(),
            total,
        });
    }

    // Fast `u128`-bitset exact counter for high-treewidth under-constrained small CNFs
    // and compact sparse projected CNFs (`n <= 64, m <= 96, tw >= 25`).
    if !raw_for_complement
        && n <= 127
        && clauses.len() <= 512
        && ((td_w > 34 && clauses.len() * 10 <= n * 35)
            || (td_w >= 25 && n <= 64 && clauses.len() <= 96))
        && let Some((plan, _w)) = super::small_cnf::SmallCnfPlan::compile(
            n,
            &is_decision,
            &clauses,
            td.as_ref().map(|t| t.dist.as_slice()),
            b,
        )?
    {
        let total = plan.total.clone();
        let kind = if total == BigUint::ZERO {
            DNodeKind::Zero
        } else {
            DNodeKind::SmallCnf(Box::new(plan))
        };
        let needs_completion = is_decision.iter().any(|&d| !d);
        return Ok(CompPlan {
            active_to_orig,
            is_decision,
            clauses: if needs_completion {
                clauses
            } else {
                Vec::new()
            },
            orig_bin: Vec::new(),
            orig_long: Vec::new(),
            td_rank: Vec::new(),
            can_branch: Vec::new(),
            nodes: vec![DNode {
                count: total.clone(),
                kind,
            }],
            root: 0,
            complement: false,
            scopes: Vec::new(),
            total,
        });
    }

    // Stage 3: CDCL + Component-Caching Decision-DNNF compiler.
    // On projected components, discover hidden gates deterministically defined by
    // `is_decision` so `Solver` and `small_tw_dp_solve` can branch/sum on them
    // without overcounting.
    let can_branch = if !raw_for_complement && !is_decision.iter().all(|&d| d) {
        super::complement::forward_det_vars(&clauses, &is_decision, b)?
    } else {
        is_decision.clone()
    };
    let mut solver = Solver::new(n, is_decision.clone(), &clauses, td, b)?;
    solver.can_branch = can_branch.clone();
    solver.allow_recompute = true;
    let root = solver.solve_root()?;
    let (nodes, root, _words) = compact_nodes(solver.nodes, root);
    let has_recompute = nodes
        .iter()
        .any(|node| matches!(node.kind, DNodeKind::Recompute { .. }));
    let (orig_bin, orig_long, td_rank, saved_can_branch) = if has_recompute {
        let mut bins = Vec::new();
        let mut longs = Vec::new();
        for c in &clauses {
            if c.len() == 2 {
                bins.push((c[0], c[1]));
            } else if c.len() >= 3 {
                longs.push(c.clone());
            }
        }
        let cb = if can_branch != is_decision {
            can_branch
        } else {
            Vec::new()
        };
        (bins, longs, solver.td_rank, cb)
    } else {
        (Vec::new(), Vec::new(), Vec::new(), Vec::new())
    };
    let needs_completion = !raw_for_complement && is_decision.iter().any(|&d| !d);
    let total = nodes[root].count.clone();
    Ok(CompPlan {
        active_to_orig,
        is_decision,
        clauses: if needs_completion {
            clauses
        } else {
            Vec::new()
        },
        orig_bin,
        orig_long,
        td_rank,
        can_branch: saved_can_branch,
        nodes,
        root,
        complement: false,
        scopes: Vec::new(),
        total,
    })
}

/// Compile an all-visible connected component into a rankable `CompPlan`
/// (`supports_rank() == true`, zero `Recompute` leaves), prioritizing `separate::Tables`
/// and `local::Tree` before falling back to CDCL Decision-DNNF compilation.
pub(super) fn compile_all_visible_rankable(
    active_to_orig: Vec<usize>,
    clauses: Vec<Vec<CLit>>,
    b: &mut Budget,
) -> Res<CompPlan> {
    let n = active_to_orig.len();
    let all_true = vec![true; n];
    let td = TreeDecomp::compute(n, &all_true, &clauses, b)?;
    if let Some(ref tdf) = td {
        if n <= 127
            && tdf.width <= 25
            && let Some((tables, total, _w)) =
                super::separate::Tables::compile_clits(n, &clauses, &tdf.order, b)?
        {
            let kind = if total == BigUint::ZERO {
                DNodeKind::Zero
            } else {
                DNodeKind::Separate(Box::new(tables))
            };
            return Ok(CompPlan {
                active_to_orig,
                is_decision: all_true,
                clauses: Vec::new(),
                orig_bin: Vec::new(),
                orig_long: Vec::new(),
                td_rank: Vec::new(),
                can_branch: Vec::new(),
                nodes: vec![DNode {
                    count: total.clone(),
                    kind,
                }],
                root: 0,
                complement: false,
                scopes: Vec::new(),
                total,
            });
        }
        if tdf.width <= 20
            && let Some((tree, total, _w)) =
                super::local::Tree::compile_clits(n, &clauses, &tdf.order, b)?
        {
            let kind = if total == BigUint::ZERO {
                DNodeKind::Zero
            } else {
                DNodeKind::Local(Box::new(tree))
            };
            return Ok(CompPlan {
                active_to_orig,
                is_decision: all_true,
                clauses: Vec::new(),
                orig_bin: Vec::new(),
                orig_long: Vec::new(),
                td_rank: Vec::new(),
                can_branch: Vec::new(),
                nodes: vec![DNode {
                    count: total.clone(),
                    kind,
                }],
                root: 0,
                complement: false,
                scopes: Vec::new(),
                total,
            });
        }
    }
    let mut solver = Solver::new(n, all_true.clone(), &clauses, td, b)?;
    solver.allow_recompute = false;
    let root = solver.solve_root()?;
    let (nodes, root, _words) = compact_nodes(solver.nodes, root);
    let total = nodes[root].count.clone();
    Ok(CompPlan {
        active_to_orig,
        is_decision: all_true,
        clauses: Vec::new(),
        orig_bin: Vec::new(),
        orig_long: Vec::new(),
        td_rank: Vec::new(),
        can_branch: Vec::new(),
        nodes,
        root,
        complement: false,
        scopes: Vec::new(),
        total,
    })
}

pub(super) fn compute_scopes(nodes: &[DNode], is_decision: &[bool]) -> Vec<Box<[u32]>> {
    // Nodes are not guaranteed strictly topological after `compact_nodes` if Choice/Assign
    // came from cache, so compute via iterative postorder DFS.
    let mut scopes: Vec<Option<Box<[u32]>>> = vec![None; nodes.len()];
    for start in 0..nodes.len() {
        if scopes[start].is_some() {
            continue;
        }
        let mut stack = vec![(start, false)];
        while let Some((id, ready)) = stack.pop() {
            if scopes[id].is_some() {
                continue;
            }
            if !ready {
                stack.push((id, true));
                match &nodes[id].kind {
                    DNodeKind::Assign { child, .. } => stack.push((*child, false)),
                    DNodeKind::Choice { low, high, .. } => {
                        stack.push((*low, false));
                        stack.push((*high, false));
                    }
                    DNodeKind::Product(children) => {
                        for &c in children {
                            stack.push((c, false));
                        }
                    }
                    _ => {}
                }
                continue;
            }
            let mut vars = Vec::<u32>::new();
            match &nodes[id].kind {
                DNodeKind::Zero
                | DNodeKind::One
                | DNodeKind::Local(_)
                | DNodeKind::Separate(_)
                | DNodeKind::Sat2(_)
                | DNodeKind::Monotone(_)
                | DNodeKind::ClauseCut(_)
                | DNodeKind::TwinCut(_)
                | DNodeKind::SmallCnf(_)
                | DNodeKind::SmallAllDec(_) => {}
                DNodeKind::Words { vars: vs, .. } => vars.extend_from_slice(vs),
                DNodeKind::Recompute { vars: vs, .. } => {
                    for &v in vs {
                        if is_decision[v as usize] {
                            vars.push(v);
                        }
                    }
                }
                DNodeKind::Parity { free, pivots } => {
                    vars.extend_from_slice(free);
                    for p in pivots {
                        if is_decision[p.index as usize] {
                            vars.push(p.index);
                        }
                    }
                }
                DNodeKind::Assign {
                    forced,
                    free,
                    child,
                } => {
                    for &l in forced {
                        vars.push(lit_var(l) as u32);
                    }
                    vars.extend_from_slice(free);
                    vars.extend_from_slice(scopes[*child].as_ref().unwrap());
                }
                DNodeKind::Choice { var, low, high } => {
                    vars.push(*var);
                    vars.extend_from_slice(scopes[*low].as_ref().unwrap());
                    vars.extend_from_slice(scopes[*high].as_ref().unwrap());
                }
                DNodeKind::Product(children) => {
                    for &c in children {
                        vars.extend_from_slice(scopes[c].as_ref().unwrap());
                    }
                }
            }
            vars.sort_unstable();
            vars.dedup();
            scopes[id] = Some(vars.into_boxed_slice());
        }
    }
    scopes.into_iter().map(Option::unwrap).collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Bits256([u64; 4]);

impl Bits256 {
    const ZERO: Self = Self([0; 4]);

    #[inline]
    fn full(k: usize) -> Self {
        let mut w = [0u64; 4];
        let full_words = k / 64;
        for slot in w.iter_mut().take(full_words) {
            *slot = u64::MAX;
        }
        let rem = k % 64;
        if rem > 0 {
            w[full_words] = (1u64 << rem) - 1;
        }
        Self(w)
    }

    #[inline]
    fn set(&mut self, i: usize) {
        self.0[i >> 6] |= 1u64 << (i & 63);
    }

    #[inline]
    fn clear(&mut self, i: usize) {
        self.0[i >> 6] &= !(1u64 << (i & 63));
    }

    #[inline]
    fn test(self, i: usize) -> bool {
        (self.0[i >> 6] >> (i & 63)) & 1 != 0
    }

    #[inline]
    fn or(self, other: Self) -> Self {
        Self([
            self.0[0] | other.0[0],
            self.0[1] | other.0[1],
            self.0[2] | other.0[2],
            self.0[3] | other.0[3],
        ])
    }

    #[inline]
    fn and(self, other: Self) -> Self {
        Self([
            self.0[0] & other.0[0],
            self.0[1] & other.0[1],
            self.0[2] & other.0[2],
            self.0[3] & other.0[3],
        ])
    }

    #[inline]
    fn and_not(self, other: Self) -> Self {
        Self([
            self.0[0] & !other.0[0],
            self.0[1] & !other.0[1],
            self.0[2] & !other.0[2],
            self.0[3] & !other.0[3],
        ])
    }

    #[inline]
    fn count_ones(self) -> u32 {
        self.0[0].count_ones()
            + self.0[1].count_ones()
            + self.0[2].count_ones()
            + self.0[3].count_ones()
    }

    #[inline]
    fn is_empty(self) -> bool {
        (self.0[0] | self.0[1] | self.0[2] | self.0[3]) == 0
    }

    #[inline]
    fn pop_lsb(&mut self) -> Option<usize> {
        for (wi, slot) in self.0.iter_mut().enumerate() {
            let w = *slot;
            if w != 0 {
                let tz = w.trailing_zeros() as usize;
                *slot = w & (w - 1);
                return Some((wi << 6) | tz);
            }
        }
        None
    }
}

const MAX_SMALL_TW: usize = 13;

/// Shared exact `Bits256` constrained separator-bag DP kernel for `k <= 255`
/// subproblems with O(1) incremental `flips[tz]` cursors and overflow-safe `u128`
/// arithmetic. Evaluates both an optional root-SA `hint_order` (O(k * tw)) and
/// constrained min-fill, picking the ordering with fewer total DP rows.
#[allow(clippy::too_many_arguments)]
fn small_tw_dp_solve(
    k: usize,
    is_dec: &[bool],
    clauses: &[(Bits256, Bits256)],
    tw_cap: usize,
    max_rows: usize,
    edge_cap: usize,
    hint_order: Option<&[usize]>,
    mut b: Option<&mut Budget>,
    unrank: Option<(u128, &mut [bool])>,
) -> Res<Option<u128>> {
    if k == 0 || k > 255 || is_dec.len() != k || tw_cap > MAX_SMALL_TW {
        return Ok(None);
    }
    let mut hidden_mask = Bits256::ZERO;
    for (i, &d) in is_dec.iter().enumerate() {
        if !d {
            hidden_mask.set(i);
        }
    }
    let all_mask = Bits256::full(k);
    if hidden_mask == all_mask {
        return Ok(None);
    }
    let mut base_g = [Bits256::ZERO; 255];
    for &(vm, _) in clauses {
        if vm.count_ones() as usize > tw_cap + 1 {
            return Ok(None);
        }
        let mut rem = vm;
        while let Some(u) = rem.pop_lsb() {
            let mut m = vm;
            m.clear(u);
            base_g[u] = base_g[u].or(m);
        }
    }

    let mut best_order = [0usize; 255];
    let mut best_seps = [Bits256::ZERO; 255];
    let mut best_rows = max_rows + 1;

    // Candidate 1: O(k * tw) evaluation of the induced root SA elimination order.
    if let Some(hint) = hint_order {
        let mut g = base_g;
        let mut live = all_mask;
        let mut seps = [Bits256::ZERO; 255];
        let mut total_rows = 0usize;
        let mut ok = true;
        for (step, &v) in hint.iter().enumerate() {
            let nb = g[v].and(live);
            let d = nb.count_ones() as usize;
            if d > tw_cap {
                ok = false;
                break;
            }
            total_rows += 1usize << d;
            if total_rows > max_rows {
                ok = false;
                break;
            }
            seps[step] = nb;
            live.clear(v);
            let mut tmp = nb;
            while let Some(u) = tmp.pop_lsb() {
                let mut m = nb;
                m.clear(u);
                g[u] = g[u].or(m);
            }
        }
        if ok {
            best_order[..k].copy_from_slice(hint);
            best_seps[..k].copy_from_slice(&seps[..k]);
            best_rows = total_rows;
        }
    }

    // Candidate 2: Constrained greedy min-fill (only for moderate `k` and edge count,
    // and skipped when `hint_order` already gave a very cheap DP table).
    let ne2: usize = base_g[..k].iter().map(|m| m.count_ones() as usize).sum();
    if k <= 96 && ne2 <= edge_cap && (best_rows > max_rows || best_rows > 1024) {
        let mut g = base_g;
        let mut live = all_mask;
        let mut order = [0usize; 255];
        let mut seps = [Bits256::ZERO; 255];
        let mut total_rows = 0usize;
        let row_limit = best_rows.min(max_rows + 1);
        let mut ok = true;
        for step in 0..k {
            let h_live = live.and(hidden_mask);
            let mut rem = if !h_live.is_empty() { h_live } else { live };
            let mut best_v = usize::MAX;
            let mut best_key = (u32::MAX, u32::MAX);
            while let Some(v) = rem.pop_lsb() {
                let nb = g[v].and(live);
                let d = nb.count_ones();
                if d as usize > tw_cap {
                    continue;
                }
                if d <= 2 {
                    best_v = v;
                    break;
                }
                let mut fill = 0u32;
                let mut tmp = nb;
                while let Some(u) = tmp.pop_lsb() {
                    fill += nb.and_not(g[u]).count_ones() - 1;
                    if fill >= best_key.0 {
                        break;
                    }
                }
                let key = (fill, d);
                if key < best_key {
                    best_key = key;
                    best_v = v;
                }
            }
            if best_v == usize::MAX {
                ok = false;
                break;
            }
            let nb = g[best_v].and(live);
            let d = nb.count_ones() as usize;
            total_rows += 1usize << d;
            if total_rows >= row_limit {
                ok = false;
                break;
            }
            order[step] = best_v;
            seps[step] = nb;
            live.clear(best_v);
            let mut tmp = nb;
            while let Some(u) = tmp.pop_lsb() {
                let mut m = nb;
                m.clear(u);
                g[u] = g[u].or(m);
            }
        }
        if ok && total_rows < best_rows {
            best_order[..k].copy_from_slice(&order[..k]);
            best_seps[..k].copy_from_slice(&seps[..k]);
            best_rows = total_rows;
        }
    }

    if best_rows > max_rows {
        return Ok(None);
    }

    let order = &best_order[..k];
    let seps = &best_seps[..k];
    let mut rank = [0usize; 255];
    for i in 0..k {
        rank[order[i]] = i;
    }
    let mut sep_vars: Vec<Vec<usize>> = Vec::with_capacity(k);
    for &sep_i in seps.iter().take(k) {
        let mut sv = Vec::new();
        let mut s = sep_i;
        while let Some(u) = s.pop_lsb() {
            sv.push(u);
        }
        sep_vars.push(sv);
    }

    let mut forbid_low: Vec<Vec<(usize, usize)>> = vec![Vec::new(); k];
    let mut forbid_high: Vec<Vec<(usize, usize)>> = vec![Vec::new(); k];
    for &(vm, nm) in clauses {
        if vm.is_empty() {
            return Ok(Some(0));
        }
        let mut first = usize::MAX;
        let mut rem = vm;
        while let Some(u) = rem.pop_lsb() {
            first = first.min(rank[u]);
        }
        let piv = order[first];
        let mut s_vm = 0usize;
        let mut s_nm = 0usize;
        let sv = &sep_vars[first];
        let mut rem2 = vm;
        rem2.clear(piv);
        while let Some(u) = rem2.pop_lsb() {
            let bit = 1usize << sv.iter().position(|&x| x == u).unwrap();
            s_vm |= bit;
            if nm.test(u) {
                s_nm |= bit;
            }
        }
        if !nm.test(piv) {
            forbid_low[first].push((s_vm, s_nm));
        } else {
            forbid_high[first].push((s_vm, s_nm));
        }
    }

    let mut children: Vec<Vec<usize>> = vec![Vec::new(); k];
    for (i, &sep_i) in seps.iter().enumerate().take(k - 1) {
        let mut s = sep_i;
        let mut parent = i + 1;
        if !s.is_empty() {
            let mut min_r = usize::MAX;
            while let Some(u) = s.pop_lsb() {
                min_r = min_r.min(rank[u]);
            }
            parent = min_r;
        }
        children[parent].push(i);
    }

    struct DpCursor {
        ci: usize,
        slot: usize,
        piv_mask: usize,
        flips: [usize; MAX_SMALL_TW],
    }

    // Final-clique tail fusion (count-only): when trailing decision bags have no
    // external children (`children[j] == [j - 1]`) and every variable in their clauses
    // already lives in `sep_vars[dp_limit - 1]`, we can filter `tables[dp_limit - 1]`
    // directly against those trailing clauses and sum it — avoiding all trailing tables!
    let mut dp_limit = k;
    if unrank.is_none() {
        while dp_limit > 1 {
            let j = dp_limit - 1;
            if is_dec[order[j]] && children[j].len() == 1 && children[j][0] == j - 1 {
                dp_limit -= 1;
            } else {
                break;
            }
        }
        // Verify every trailing bag variable `order[j]` (j >= dp_limit) with clauses
        // is present in `sep_vars[dp_limit - 1]`; shrink `dp_limit` back up if not.
        while dp_limit < k {
            let base_sep = seps[dp_limit - 1];
            let ok = (dp_limit..k).all(|j| {
                (forbid_low[j].is_empty() && forbid_high[j].is_empty())
                    || (base_sep.test(order[j]) && seps[j].and_not(base_sep).is_empty())
            });
            if ok {
                break;
            }
            dp_limit += 1;
        }
    }

    const TRUTH64: [u64; 6] = [
        0xaaaa_aaaa_aaaa_aaaa,
        0xcccc_cccc_cccc_cccc,
        0xf0f0_f0f0_f0f0_f0f0,
        0xff00_ff00_ff00_ff00,
        0xffff_0000_ffff_0000,
        0xffff_ffff_0000_0000,
    ];

    let mut ch_info: Vec<Vec<(usize, Vec<(u8, u8)>, usize)>> = Vec::with_capacity(dp_limit);
    let mut tables: Vec<Vec<u128>> = vec![Vec::new(); dp_limit];
    for i in 0..dp_limit {
        let v = order[i];
        let sv = &sep_vars[i];
        let d = sv.len();
        let sz = 1usize << d;
        let mut pos = [u8::MAX; 255];
        for (bit, &u) in sv.iter().enumerate() {
            pos[u] = bit as u8;
        }
        let mut info = Vec::with_capacity(children[i].len());
        let mut cursors = Vec::with_capacity(children[i].len());
        for &ci in &children[i] {
            let mut pairs = Vec::new();
            let mut piv_mask = 0usize;
            let mut bit_mask = [0usize; MAX_SMALL_TW];
            for (cbit, &u) in sep_vars[ci].iter().enumerate() {
                if u == v {
                    piv_mask = 1usize << cbit;
                } else {
                    let pbit = pos[u];
                    pairs.push((pbit, cbit as u8));
                    bit_mask[pbit as usize] |= 1usize << cbit;
                }
            }
            let mut flips = [0usize; MAX_SMALL_TW];
            let mut acc = 0usize;
            for bit_k in 0..d {
                acc ^= bit_mask[bit_k];
                flips[bit_k] = acc;
            }
            cursors.push(DpCursor {
                ci,
                slot: 0,
                piv_mask,
                flips,
            });
            info.push((ci, pairs, piv_mask));
        }
        let fl = &forbid_low[i];
        let fh = &forbid_high[i];
        let v_is_dec = is_dec[v];
        let mut tbl = vec![0u128; sz];
        // Precompute u64 clause validity bitmasks `m0` (for v=0) and `m1` (for v=1).
        let blocks = 1usize << d.saturating_sub(6);
        let mut m0 = [u64::MAX; 64]; // MAX_SMALL_TW = 12 -> 2^(12-6) = 64 words
        let mut m1 = [u64::MAX; 64];
        if d < 6 {
            let m = (1u64 << sz) - 1;
            m0[0] = m;
            m1[0] = m;
        }
        for (forbids, tgt) in [(fl, &mut m0), (fh, &mut m1)] {
            for &(vm, nm) in forbids {
                // Forbidden iff `mask & vm == nm`, i.e., allowed iff at least one bit in `vm`
                // differs from `nm`!
                let mut low_ok = 0u64;
                let mut fixed_blk = 0usize;
                let mut free_blk = blocks - 1;
                let mut rem_bits = vm;
                while rem_bits != 0 {
                    let bit = rem_bits.trailing_zeros() as usize;
                    rem_bits &= rem_bits - 1;
                    let bad_is_one = ((nm >> bit) & 1) != 0;
                    if bit < 6 {
                        low_ok |= if bad_is_one {
                            !TRUTH64[bit]
                        } else {
                            TRUTH64[bit]
                        };
                    } else {
                        let h = 1usize << (bit - 6);
                        free_blk &= !h;
                        if bad_is_one {
                            fixed_blk |= h;
                        }
                    }
                }
                let mut sub = free_blk;
                loop {
                    tgt[fixed_blk | sub] &= low_ok;
                    if sub == 0 {
                        break;
                    }
                    sub = (sub - 1) & free_blk;
                }
            }
        }
        let mut active_rows = 0u64;
        if cursors.is_empty() {
            // Pure-clause bucket: no child tables at all!
            for blk in 0..blocks {
                let w0 = m0[blk];
                let w1 = m1[blk];
                let any = w0 | w1;
                if any == 0 {
                    continue;
                }
                let base = blk << 6;
                active_rows += any.count_ones() as u64;
                if v_is_dec {
                    let mut t = w0 & w1;
                    while t != 0 {
                        let bit = t.trailing_zeros() as usize;
                        t &= t - 1;
                        tbl[base + bit] = 2;
                    }
                    let mut t = w0 ^ w1;
                    while t != 0 {
                        let bit = t.trailing_zeros() as usize;
                        t &= t - 1;
                        tbl[base + bit] = 1;
                    }
                } else {
                    let mut t = any;
                    while t != 0 {
                        let bit = t.trailing_zeros() as usize;
                        t &= t - 1;
                        tbl[base + bit] = 1;
                    }
                }
            }
        } else {
            // Fast path when `m0 | m1` has sparse surviving entries: jump directly via
            // bitmasks when `< sz / 2` survive, else use Gray/cursor incremental update.
            let surv: u32 = (0..blocks)
                .map(|blk| (m0[blk] | m1[blk]).count_ones())
                .sum();
            if (surv as usize) * 2 < sz && cursors.len() <= 8 {
                let mut bit_maps = [[0usize; MAX_SMALL_TW]; 8];
                for (ci_idx, (_, pairs, _)) in info.iter().enumerate() {
                    for &(pbit, cbit) in pairs {
                        bit_maps[ci_idx][pbit as usize] |= 1usize << cbit;
                    }
                }
                for blk in 0..blocks {
                    let w0 = m0[blk];
                    let w1 = m1[blk];
                    let mut any = w0 | w1;
                    let base = blk << 6;
                    while any != 0 {
                        let bit = any.trailing_zeros() as usize;
                        any &= any - 1;
                        let mask = base + bit;
                        active_rows += 1;
                        let mut low = u128::from(((w0 >> bit) & 1) != 0);
                        let mut high = u128::from(((w1 >> bit) & 1) != 0);
                        for (ci_idx, cur) in cursors.iter().enumerate() {
                            let mut slot = 0usize;
                            let mut rem_m = mask;
                            while rem_m != 0 {
                                let b_i = rem_m.trailing_zeros() as usize;
                                rem_m &= rem_m - 1;
                                slot |= bit_maps[ci_idx][b_i];
                            }
                            let ctbl = &tables[cur.ci];
                            if low != 0 {
                                let Some(prod) = low.checked_mul(ctbl[slot]) else {
                                    return Ok(None);
                                };
                                low = prod;
                            }
                            if high != 0 {
                                let Some(prod) = high.checked_mul(ctbl[slot | cur.piv_mask]) else {
                                    return Ok(None);
                                };
                                high = prod;
                            }
                            if low == 0 && high == 0 {
                                break;
                            }
                        }
                        tbl[mask] = if v_is_dec {
                            let Some(sum) = low.checked_add(high) else {
                                return Ok(None);
                            };
                            sum
                        } else {
                            u128::from(low > 0 || high > 0)
                        };
                    }
                }
            } else {
                for (mask, out_slot) in tbl.iter_mut().enumerate().take(sz) {
                    let blk = mask >> 6;
                    let bit = mask & 63;
                    let mut low = u128::from(((m0[blk] >> bit) & 1) != 0);
                    let mut high = u128::from(((m1[blk] >> bit) & 1) != 0);
                    if low != 0 || high != 0 {
                        active_rows += 1;
                        for cur in &cursors {
                            let ctbl = &tables[cur.ci];
                            if low != 0 {
                                let Some(prod) = low.checked_mul(ctbl[cur.slot]) else {
                                    return Ok(None);
                                };
                                low = prod;
                            }
                            if high != 0 {
                                let Some(prod) = high.checked_mul(ctbl[cur.slot | cur.piv_mask])
                                else {
                                    return Ok(None);
                                };
                                high = prod;
                            }
                            if low == 0 && high == 0 {
                                break;
                            }
                        }
                    }
                    *out_slot = if v_is_dec {
                        let Some(sum) = low.checked_add(high) else {
                            return Ok(None);
                        };
                        sum
                    } else {
                        u128::from(low > 0 || high > 0)
                    };
                    if mask + 1 < sz {
                        let tz = (mask + 1).trailing_zeros() as usize;
                        for cur in &mut cursors {
                            cur.slot ^= cur.flips[tz];
                        }
                    }
                }
            }
        }
        if let Some(ref mut budget) = b {
            budget.tick(blocks as u64 + fl.len() as u64 + fh.len() as u64 + active_rows)?;
        }
        ch_info.push(info);
        tables[i] = tbl;
    }

    let total = if dp_limit < k {
        let last = dp_limit - 1;
        let last_sv = &sep_vars[last];
        let mut last_pos = [u8::MAX; 255];
        for (bit, &u) in last_sv.iter().enumerate() {
            last_pos[u] = bit as u8;
        }
        let mut tail_forbids = Vec::<(usize, usize)>::new();
        for j in dp_limit..k {
            let pj = order[j];
            let pbit = 1usize << (last_pos[pj] as usize);
            for &(vm, nm) in &forbid_low[j] {
                let mut fvm = pbit;
                let mut fnm = 0usize; // pj == 0
                for (cbit, &u) in sep_vars[j].iter().enumerate() {
                    if (vm >> cbit) & 1 != 0 {
                        let b_u = 1usize << (last_pos[u] as usize);
                        fvm |= b_u;
                        if (nm >> cbit) & 1 != 0 {
                            fnm |= b_u;
                        }
                    }
                }
                tail_forbids.push((fvm, fnm));
            }
            for &(vm, nm) in &forbid_high[j] {
                let mut fvm = pbit;
                let mut fnm = pbit; // pj == 1
                for (cbit, &u) in sep_vars[j].iter().enumerate() {
                    if (vm >> cbit) & 1 != 0 {
                        let b_u = 1usize << (last_pos[u] as usize);
                        fvm |= b_u;
                        if (nm >> cbit) & 1 != 0 {
                            fnm |= b_u;
                        }
                    }
                }
                tail_forbids.push((fvm, fnm));
            }
        }
        let mut sum = 0u128;
        if tail_forbids.is_empty() {
            for &val in &tables[last] {
                let Some(next) = sum.checked_add(val) else {
                    return Ok(None);
                };
                sum = next;
            }
        } else {
            for (mask, &val) in tables[last].iter().enumerate() {
                if val == 0 || tail_forbids.iter().any(|&(vm, nm)| mask & vm == nm) {
                    continue;
                }
                let Some(next) = sum.checked_add(val) else {
                    return Ok(None);
                };
                sum = next;
            }
        }
        let free_tail = (k - dp_limit).saturating_sub(last_sv.len());
        if free_tail >= 128 {
            return Ok(None);
        }
        let Some(scaled) = sum.checked_mul(1u128 << free_tail) else {
            return Ok(None);
        };
        scaled
    } else {
        tables[k - 1][0]
    };
    if let Some((r0, bits)) = unrank {
        let mut stack = vec![(k - 1, 0usize, r0)];
        while let Some((i, mask, mut r)) = stack.pop() {
            debug_assert!(is_dec[order[i]]);
            let fl = &forbid_low[i];
            let mut low = u128::from(!fl.iter().any(|&(vm, nm)| mask & vm == nm));
            if low != 0 {
                for &(ci, ref pairs, _) in &ch_info[i] {
                    let mut cm = 0usize;
                    for &(pbit, cbit) in pairs {
                        if (mask >> pbit) & 1 != 0 {
                            cm |= 1usize << cbit;
                        }
                    }
                    low *= tables[ci][cm];
                }
            }
            let piv_val = if r < low {
                false
            } else {
                r -= low;
                true
            };
            bits[order[i]] = piv_val;
            for &(ci, ref pairs, piv_mask) in &ch_info[i] {
                if !is_dec[order[ci]] {
                    continue;
                }
                let mut cm = if piv_val { piv_mask } else { 0 };
                for &(pbit, cbit) in pairs {
                    if (mask >> pbit) & 1 != 0 {
                        cm |= 1usize << cbit;
                    }
                }
                let radix = tables[ci][cm];
                stack.push((ci, cm, r % radix));
                r /= radix;
            }
        }
    }
    Ok(Some(total))
}

fn try_unrank_small_tw_dp(
    k: usize,
    local_is_dec: &[bool],
    local_clauses: &[Vec<CLit>],
    hint_order: Option<&[usize]>,
    rank: u128,
    bits: &mut [bool],
) -> bool {
    if !(11..=255).contains(&k) {
        return false;
    }
    let mut packed = Vec::with_capacity(local_clauses.len());
    for c in local_clauses {
        if c.len() > MAX_SMALL_TW + 1 {
            return false;
        }
        let mut vm = Bits256::ZERO;
        let mut nm = Bits256::ZERO;
        for &l in c {
            let v = lit_var(l);
            vm.set(v);
            if !lit_pos(l) {
                nm.set(v);
            }
        }
        packed.push((vm, nm));
    }
    small_tw_dp_solve(
        k,
        local_is_dec,
        &packed,
        12,
        24_576,
        12 * k + 64,
        hint_order,
        None,
        Some((rank, bits)),
    )
    .expect("unrank small_tw_dp")
    .is_some()
}

fn unrank_words(vars: &[u32], allowed: &[u64], r: &BigUint, bits: &mut [bool]) {
    let mut idx = u32::try_from(r).expect("word table rank fits u32");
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
            bits[v as usize] = assignment & (1 << i) != 0;
        }
        return;
    }
    unreachable!("word table rank out of range")
}

impl Solver<'_> {
    /// Deterministic decision variable choice (independent of VSIDS/learned-clause history)
    /// used strictly to define the rank-splitting tree inside `unrank_recompute`.
    fn choose_var_deterministic(&self, comp_vars: &[u32]) -> u32 {
        let mut min_dist = u32::MAX;
        if self.td_width <= 45 {
            for &v in comp_vars {
                let vi = v as usize;
                if self.is_decision[vi] && self.vals[vi] == 0 {
                    min_dist = min_dist.min(self.td_dist[vi]);
                }
            }
        }
        let strict_td = self.td_width <= 38;
        let max_d = self.td_max_dist as f64;
        let mut best_v = u32::MAX;
        let mut best_score = f64::NEG_INFINITY;
        for &v in comp_vars {
            let vi = v as usize;
            if !self.is_decision[vi] || self.vals[vi] != 0 {
                continue;
            }
            if strict_td && self.td_dist[vi] > min_dist {
                continue;
            }
            let occ = (self.var_bin_deg[vi] as f64) * 2.5 + (self.var_long_deg[vi] as f64);
            let score = if strict_td || self.td_width > 45 {
                occ
            } else {
                100.0 * (1.0 - (self.td_dist[vi] - min_dist) as f64 / max_d) + occ
            };
            if score > best_score || (score == best_score && v < best_v) {
                best_score = score;
                best_v = v;
            }
        }
        best_v
    }

    /// Count a single branch `branch_lit` inside a connected component via `count_only`
    /// without mutating the caller's trail.
    fn count_branch_only(
        &mut self,
        comp_vars: &[u32],
        comp_clauses: &[u32],
        branch_lit: CLit,
    ) -> BigUint {
        let base_level = self.trail_lim.len();
        self.push_level();
        self.enqueue(branch_lit, Reason::Decision);
        if let Ok(Some(conflict)) = self.propagate() {
            if let Ok((learned, _, _)) = self.analyze(conflict, true) {
                self.backtrack(base_level);
                self.add_learned_clause(&learned);
            } else {
                self.backtrack(base_level);
            }
            return BigUint::ZERO;
        }
        let (free_decisions, subcomponents) = self
            .decompose(comp_vars, comp_clauses)
            .expect("unrank decompose");
        let mut prod = BigUint::from(1u8) << free_decisions.len();
        for (cv, cc, has_dec) in subcomponents {
            if !has_dec {
                match self.solve_hidden_sat(&cv) {
                    Ok(ONE_NODE) => continue,
                    _ => {
                        self.backtrack(base_level);
                        return BigUint::ZERO;
                    }
                }
            }
            let key = Self::cache_key(&cv, &cc);
            let sub_cnt = if let Some((c, hits)) = self.count_cache.get_mut(&key) {
                *hits = hits.saturating_add(1);
                c.clone()
            } else if cv.len() <= 10 {
                let (_, _, c) = self
                    .eval_words(&cv, &cc)
                    .expect("unrank words")
                    .expect("has decision");
                let cnt = BigUint::from(c);
                self.count_cache_put(key, cnt.clone());
                cnt
            } else if cv.len() <= 127
                && cc.len() <= 2 * cv.len() + 16
                && let Some(c) = self.eval_small_tw_dp(&cv, &cc).expect("unrank small_tw")
            {
                let cnt = BigUint::from(c);
                self.count_cache_put(key, cnt.clone());
                cnt
            } else {
                match self.count_only(&cv, &cc, key) {
                    Ok(c) => c,
                    Err(SolveErr::Backjump(_)) => BigUint::ZERO,
                    Err(SolveErr::Budget(e)) => panic!("unrank count_only failed: {e}"),
                }
            };
            if sub_cnt == BigUint::ZERO {
                self.backtrack(base_level);
                return BigUint::ZERO;
            }
            prod *= sub_cnt;
        }
        self.backtrack(base_level);
        prod
    }

    /// Deterministically unrank one connected subcomponent `(comp_vars, comp_clauses)` at `rank`.
    fn unrank_subcomponent(
        &mut self,
        comp_vars: &[u32],
        comp_clauses: &[u32],
        mut rank: BigUint,
        bits: &mut [bool],
    ) {
        if comp_vars.len() <= 12 {
            let (dec_vars, proj, _) = self
                .eval_words(comp_vars, comp_clauses)
                .expect("unrank eval_words")
                .expect("has decision");
            unrank_words(&dec_vars, &proj, &rank, bits);
            return;
        }
        // Recompute active degrees for `comp_vars` so `choose_var_deterministic` is exact.
        let (_, _) = self.decompose(comp_vars, comp_clauses).expect("unrank deg");
        let var = self.choose_var_deterministic(comp_vars);
        let low_lit = mk_lit(var as usize, false);
        let low_count = self.count_branch_only(comp_vars, comp_clauses, low_lit);
        let (chosen_lit, chosen_val) = if rank < low_count {
            (low_lit, false)
        } else {
            rank -= low_count;
            (mk_lit(var as usize, true), true)
        };
        bits[var as usize] = chosen_val;

        let base_level = self.trail_lim.len();
        self.push_level();
        self.enqueue(chosen_lit, Reason::Decision);
        let start_trail = self.trail.len();
        let confl = self.propagate().expect("unrank propagate");
        debug_assert!(confl.is_none(), "chosen valid rank cannot conflict");

        for &lit in &self.trail[start_trail..] {
            let v = lit_var(lit) as u32;
            if self.is_decision[v as usize] && comp_vars.binary_search(&v).is_ok() {
                bits[v as usize] = lit_pos(lit);
            }
        }
        let (free_decisions, subcomponents) = self
            .decompose(comp_vars, comp_clauses)
            .expect("unrank branch decompose");
        for v in free_decisions {
            bits[v as usize] = rank.bit(0);
            rank >>= 1usize;
        }

        // Compute exact radices for all decision-bearing subcomponents first.
        let mut dec_subs = Vec::new();
        for (cv, cc, has_dec) in subcomponents {
            if !has_dec {
                continue;
            }
            let key = Self::cache_key(&cv, &cc);
            let radix = if let Some((c, hits)) = self.count_cache.get_mut(&key) {
                *hits = hits.saturating_add(1);
                c.clone()
            } else if cv.len() <= 10 {
                let (_, _, c) = self
                    .eval_words(&cv, &cc)
                    .expect("unrank radix words")
                    .expect("has decision");
                let cnt = BigUint::from(c);
                self.count_cache_put(key, cnt.clone());
                cnt
            } else {
                self.count_only(&cv, &cc, key)
                    .expect("unrank radix count_only")
            };
            dec_subs.push((cv, cc, radix));
        }

        for (cv, cc, radix) in dec_subs {
            let sub_r = &rank % &radix;
            rank /= radix;
            self.unrank_subcomponent(&cv, &cc, sub_r, bits);
        }
        self.backtrack(base_level);
    }

    /// Deterministically unrank the EXACT COMPLEMENT of a connected subcomponent
    /// `(comp_vars, comp_clauses)` over its sorted decision variables `scope_dec`.
    fn unrank_neg_subcomponent(
        &mut self,
        comp_vars: &[u32],
        comp_clauses: &[u32],
        scope_dec: &[u32],
        mut rank: BigUint,
        bits: &mut [bool],
    ) {
        if comp_vars.len() <= 10 {
            let (dec_vars, proj, _) = self
                .eval_words(comp_vars, comp_clauses)
                .expect("unrank_neg eval_words")
                .expect("has decision");
            let d = dec_vars.len();
            let mut idx = u32::try_from(&rank).expect("complement word rank fits u32");
            let top_mask = if d < 6 {
                (1u64 << (1usize << d)) - 1
            } else {
                u64::MAX
            };
            for (block, &mask_w) in proj.iter().enumerate() {
                let neg_w = (!mask_w) & top_mask;
                let ones = neg_w.count_ones();
                if idx >= ones {
                    idx -= ones;
                    continue;
                }
                let mut row = neg_w;
                for _ in 0..idx {
                    row &= row - 1;
                }
                let assignment = (block << 6) | row.trailing_zeros() as usize;
                for (i, &v) in dec_vars.iter().enumerate() {
                    bits[v as usize] = assignment & (1 << i) != 0;
                }
                return;
            }
            unreachable!("complement eval_words rank out of range");
        }

        let (_, _) = self
            .decompose(comp_vars, comp_clauses)
            .expect("unrank_neg deg");
        let var = self.choose_var_deterministic(comp_vars);
        let sub_scope: Vec<u32> = scope_dec.iter().copied().filter(|&v| v != var).collect();
        let low_lit = mk_lit(var as usize, false);
        let low_pos = self.count_branch_only(comp_vars, comp_clauses, low_lit);
        let half = BigUint::from(1u8) << sub_scope.len();
        let neg_low = &half - &low_pos;
        let (chosen_lit, chosen_val) = if rank < neg_low {
            (low_lit, false)
        } else {
            rank -= neg_low;
            (mk_lit(var as usize, true), true)
        };
        bits[var as usize] = chosen_val;

        let base_level = self.trail_lim.len();
        self.push_level();
        self.enqueue(chosen_lit, Reason::Decision);
        let start_trail = self.trail.len();
        if self.propagate().expect("unrank_neg propagate").is_some() {
            for (i, &v) in sub_scope.iter().enumerate() {
                bits[v as usize] = rank.bit(i as u64);
            }
            self.backtrack(base_level);
            return;
        }

        let mut forced = Vec::new();
        for &lit in &self.trail[start_trail..] {
            let v = lit_var(lit) as u32;
            if self.is_decision[v as usize] && comp_vars.binary_search(&v).is_ok() {
                forced.push(lit);
            }
        }
        let (free_decisions, subcomponents) = self
            .decompose(comp_vars, comp_clauses)
            .expect("unrank_neg branch decompose");

        // Check hidden-only subcomponents; if any is UNSAT, every assignment to `sub_scope`
        // belongs to the complement.
        let mut dec_subs = Vec::new();
        for (cv, cc, has_dec) in subcomponents {
            if !has_dec {
                match self.solve_hidden_sat(&cv) {
                    Ok(ONE_NODE) => continue,
                    _ => {
                        for (i, &v) in sub_scope.iter().enumerate() {
                            bits[v as usize] = rank.bit(i as u64);
                        }
                        self.backtrack(base_level);
                        return;
                    }
                }
            }
            let sub_dec: Vec<u32> = cv
                .iter()
                .copied()
                .filter(|&v| self.is_decision[v as usize])
                .collect();
            let key = Self::cache_key(&cv, &cc);
            let pos_cnt = if let Some((c, hits)) = self.count_cache.get_mut(&key) {
                *hits = hits.saturating_add(1);
                c.clone()
            } else if cv.len() <= 10 {
                let (_, _, c) = self
                    .eval_words(&cv, &cc)
                    .expect("unrank_neg sub words")
                    .expect("has decision");
                let cnt = BigUint::from(c);
                self.count_cache_put(key, cnt.clone());
                cnt
            } else {
                match self.count_only(&cv, &cc, key) {
                    Ok(c) => c,
                    Err(SolveErr::Backjump(_)) => BigUint::ZERO,
                    Err(SolveErr::Budget(e)) => panic!("unrank_neg count_only failed: {e}"),
                }
            };
            if pos_cnt == BigUint::ZERO {
                for (i, &v) in sub_scope.iter().enumerate() {
                    bits[v as usize] = rank.bit(i as u64);
                }
                self.backtrack(base_level);
                return;
            }
            dec_subs.push((cv, cc, sub_dec, pos_cnt));
        }

        // Part 1: violate at least one forced literal.
        let k = forced.len();
        let rest_bits = sub_scope.len() - k;
        let part1 = ((BigUint::from(1u8) << k) - 1u8) << rest_bits;
        if rank < part1 {
            let mut r = rank;
            for &v in &free_decisions {
                bits[v as usize] = r.bit(0);
                r >>= 1usize;
            }
            for (_, _, sub_dec, _) in &dec_subs {
                for &v in sub_dec {
                    bits[v as usize] = r.bit(0);
                    r >>= 1usize;
                }
            }
            let mut match_pat = BigUint::ZERO;
            for (i, &l) in forced.iter().enumerate() {
                if lit_pos(l) {
                    match_pat.set_bit(i as u64, true);
                }
            }
            let chosen = if r >= match_pat { r + 1u8 } else { r };
            for (i, &l) in forced.iter().enumerate() {
                bits[lit_var(l)] = chosen.bit(i as u64);
            }
            self.backtrack(base_level);
            return;
        }

        // Part 2: satisfy all forced literals, assign free decisions, telescope `dec_subs`.
        for &l in &forced {
            bits[lit_var(l)] = lit_pos(l);
        }
        let mut rem = rank - part1;
        for &v in &free_decisions {
            bits[v as usize] = rem.bit(0);
            rem >>= 1usize;
        }
        let m = dec_subs.len();
        let mut suffix_bits = vec![0usize; m + 1];
        for j in (0..m).rev() {
            suffix_bits[j] = suffix_bits[j + 1] + dec_subs[j].2.len();
        }
        let mut prefix_prod = BigUint::from(1u8);
        for j in 0..m {
            let neg_j = (BigUint::from(1u8) << dec_subs[j].2.len()) - &dec_subs[j].3;
            let block = (&prefix_prod * &neg_j) << suffix_bits[j + 1];
            if rem < block {
                for (_, _, sd, _) in &dec_subs[j + 1..] {
                    for &v in sd {
                        bits[v as usize] = rem.bit(0);
                        rem >>= 1usize;
                    }
                }
                let r_j = &rem % &neg_j;
                rem /= &neg_j;
                self.unrank_neg_subcomponent(
                    &dec_subs[j].0,
                    &dec_subs[j].1,
                    &dec_subs[j].2,
                    r_j,
                    bits,
                );
                for (cv_i, cc_i, _, pos_i) in &dec_subs[..j] {
                    self.unrank_subcomponent(cv_i, cc_i, &rem % pos_i, bits);
                    rem /= pos_i;
                }
                self.backtrack(base_level);
                return;
            }
            rem -= block;
            prefix_prod *= &dec_subs[j].3;
        }
        unreachable!("complement recompute rank out of range")
    }
}

impl CompPlan {
    fn build_local_recompute(&self, vars: &[u32], clauses: &[u32]) -> (Vec<bool>, Vec<Vec<CLit>>) {
        let k = vars.len();
        let mut local_is_dec = Vec::with_capacity(k);
        for &v in vars {
            local_is_dec.push(self.is_decision[v as usize]);
        }
        let mut local_clauses = Vec::new();
        for &(a, d) in &self.orig_bin {
            let va = lit_var(a) as u32;
            let vd = lit_var(d) as u32;
            if let (Ok(ia), Ok(id)) = (vars.binary_search(&va), vars.binary_search(&vd)) {
                let mut row = vec![mk_lit(ia, lit_pos(a)), mk_lit(id, lit_pos(d))];
                row.sort_unstable();
                local_clauses.push(row);
            }
        }
        for &cid in clauses {
            let mut row = Vec::new();
            for &l in &self.orig_long[cid as usize] {
                let v = lit_var(l) as u32;
                if let Ok(idx) = vars.binary_search(&v) {
                    row.push(mk_lit(idx, lit_pos(l)));
                }
            }
            if row.len() >= 2 {
                row.sort_unstable();
                local_clauses.push(row);
            }
        }
        (local_is_dec, local_clauses)
    }

    fn unrank_neg_recompute(
        &self,
        vars: &[u32],
        clauses: &[u32],
        rank: BigUint,
        bits: &mut [bool],
    ) {
        let k = vars.len();
        let (local_is_dec, local_clauses) = self.build_local_recompute(vars, clauses);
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
        let td = if k > 12 {
            TreeDecomp::compute(k, &local_is_dec, &local_clauses, &mut b).unwrap()
        } else {
            None
        };
        let mut solver = Solver::new(k, local_is_dec.clone(), &local_clauses, td, &mut b).unwrap();
        let all_vars: Vec<u32> = (0..k as u32).collect();
        let all_clauses: Vec<u32> = (0..solver.num_orig_long as u32).collect();
        let local_dec: Vec<u32> = (0..k as u32)
            .filter(|&i| local_is_dec[i as usize])
            .collect();
        let mut local_bits = vec![false; k];
        solver.unrank_neg_subcomponent(&all_vars, &all_clauses, &local_dec, rank, &mut local_bits);
        for (i, &v) in vars.iter().enumerate() {
            if local_is_dec[i] {
                bits[v as usize] = local_bits[i];
            }
        }
    }

    fn unrank_recompute(&self, vars: &[u32], clauses: &[u32], rank: BigUint, bits: &mut [bool]) {
        let k = vars.len();
        let (local_is_dec, local_clauses) = self.build_local_recompute(vars, clauses);
        if k <= 255 {
            let mut local_bits = vec![false; k];
            let local_can_sum: Vec<bool> = if !self.can_branch.is_empty() {
                vars.iter().map(|&v| self.can_branch[v as usize]).collect()
            } else {
                local_is_dec.clone()
            };
            let mut hint = [0usize; 255];
            let hint_slice = if !self.td_rank.is_empty() {
                for (i, slot) in hint.iter_mut().enumerate().take(k) {
                    *slot = i;
                }
                hint[..k]
                    .sort_unstable_by_key(|&i| (local_can_sum[i], self.td_rank[vars[i] as usize]));
                Some(&hint[..k])
            } else {
                None
            };
            if let Ok(r128) = u128::try_from(&rank)
                && try_unrank_small_tw_dp(
                    k,
                    &local_can_sum,
                    &local_clauses,
                    hint_slice,
                    r128,
                    &mut local_bits,
                )
            {
                for (i, &v) in vars.iter().enumerate() {
                    if local_is_dec[i] {
                        bits[v as usize] = local_bits[i];
                    }
                }
                return;
            }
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
        if k <= 127
            && local_is_dec.iter().all(|&d| d)
            && local_clauses.iter().all(|c| c.len() == 2)
            && let Ok(Some((plan, _))) = super::sat2::Sat2Plan::compile(k, &local_clauses, &mut b)
        {
            let mut local_bits = vec![false; k];
            plan.unrank(&rank, &mut local_bits);
            for (i, &v) in vars.iter().enumerate() {
                bits[v as usize] = local_bits[i];
            }
            return;
        }
        let td = if k > 12 {
            TreeDecomp::compute(k, &local_is_dec, &local_clauses, &mut b).unwrap()
        } else {
            None
        };
        let mut solver = Solver::new(k, local_is_dec.clone(), &local_clauses, td, &mut b).unwrap();
        let all_vars: Vec<u32> = (0..k as u32).collect();
        let all_clauses: Vec<u32> = (0..solver.num_orig_long as u32).collect();
        let mut local_bits = vec![false; k];
        solver.unrank_subcomponent(&all_vars, &all_clauses, rank, &mut local_bits);
        for (i, &v) in vars.iter().enumerate() {
            if local_is_dec[i] {
                bits[v as usize] = local_bits[i];
            }
        }
    }

    fn unrank_pos(&self, id: usize, rank: BigUint, bits: &mut [bool]) {
        let mut stack = vec![(id, rank)];
        while let Some((cur, mut r)) = stack.pop() {
            match &self.nodes[cur].kind {
                DNodeKind::Zero => unreachable!("zero node cannot be unranked"),
                DNodeKind::One => {}
                DNodeKind::Words { vars, allowed } => {
                    unrank_words(vars, allowed, &r, bits);
                }
                DNodeKind::Recompute { vars, clauses } => {
                    self.unrank_recompute(vars, clauses, r, bits);
                }
                DNodeKind::Parity { free, pivots } => {
                    for (i, &v) in free.iter().enumerate() {
                        bits[v as usize] = r.bit(i as u64);
                    }
                    for p in pivots.iter().rev() {
                        bits[p.index as usize] = p
                            .others
                            .iter()
                            .fold(p.rhs, |acc, &i| acc ^ bits[i as usize]);
                    }
                }
                DNodeKind::Local(tree) => tree.unrank(&r, bits),
                DNodeKind::Separate(tables) => tables.unrank(&r, bits),
                DNodeKind::Sat2(plan) => plan.unrank(&r, bits),
                DNodeKind::Monotone(plan) => plan.unrank(&r, bits),
                DNodeKind::ClauseCut(plan) => plan.unrank(&r, bits),
                DNodeKind::TwinCut(plan) => plan.unrank(&r, bits),
                DNodeKind::SmallCnf(plan) => plan.unrank(&r, bits),
                DNodeKind::SmallAllDec(plan) => plan.unrank(&r, bits),
                DNodeKind::Assign {
                    forced,
                    free,
                    child,
                } => {
                    for &l in forced {
                        bits[lit_var(l)] = lit_pos(l);
                    }
                    for &v in free {
                        bits[v as usize] = r.bit(0);
                        r >>= 1usize;
                    }
                    stack.push((*child, r));
                }
                DNodeKind::Choice { var, low, high } => {
                    let left = &self.nodes[*low].count;
                    if &r < left {
                        bits[*var as usize] = false;
                        stack.push((*low, r));
                    } else {
                        bits[*var as usize] = true;
                        stack.push((*high, r - left));
                    }
                }
                DNodeKind::Product(children) => {
                    for &c in children {
                        let radix = &self.nodes[c].count;
                        stack.push((c, &r % radix));
                        r /= radix;
                    }
                }
            }
        }
    }

    /// Exact Decision-DNNF complement unranking over `scope_vars`.
    fn unrank_neg(&self, id: usize, scope_vars: &[u32], rank: BigUint, bits: &mut [bool]) {
        // Recursive over DAG height (bounded by number of projected vars in component).
        match &self.nodes[id].kind {
            DNodeKind::Zero => {
                for (i, &v) in scope_vars.iter().enumerate() {
                    bits[v as usize] = rank.bit(i as u64);
                }
            }
            DNodeKind::One => unreachable!("negation of One has count 0"),
            DNodeKind::Words { vars, allowed } => {
                let d = vars.len();
                let mut idx = u32::try_from(&rank).expect("complement word rank fits u32");
                let top_mask = if d < 6 {
                    (1u64 << (1usize << d)) - 1
                } else {
                    u64::MAX
                };
                for (block, &mask_w) in allowed.iter().enumerate() {
                    let neg_w = (!mask_w) & top_mask;
                    let ones = neg_w.count_ones();
                    if idx >= ones {
                        idx -= ones;
                        continue;
                    }
                    let mut row = neg_w;
                    for _ in 0..idx {
                        row &= row - 1;
                    }
                    let assignment = (block << 6) | row.trailing_zeros() as usize;
                    for (i, &v) in vars.iter().enumerate() {
                        bits[v as usize] = assignment & (1 << i) != 0;
                    }
                    return;
                }
                unreachable!("complement word rank out of range")
            }
            DNodeKind::Assign {
                forced,
                free,
                child,
            } => {
                let k = forced.len();
                let f = free.len();
                let child_scope = &self.scopes[*child];
                let s = child_scope.len();
                let rest_bits = f + s;
                // Part 1: violate at least one forced literal (`(2^k - 1) * 2^(f + s)`).
                let part1 = ((BigUint::from(1u8) << k) - 1u8) << rest_bits;
                if rank < part1 {
                    let mut r = rank;
                    // Low `f + s` bits assign `free` and `child_scope` freely.
                    for &v in free {
                        bits[v as usize] = r.bit(0);
                        r >>= 1usize;
                    }
                    for &v in child_scope {
                        bits[v as usize] = r.bit(0);
                        r >>= 1usize;
                    }
                    // Remaining `m in [0, 2^k - 1)` skips the unique matching pattern `pat`.
                    let mut match_pat = BigUint::ZERO;
                    for (i, &l) in forced.iter().enumerate() {
                        if lit_pos(l) {
                            match_pat.set_bit(i as u64, true);
                        }
                    }
                    let chosen = if r >= match_pat { r + 1u8 } else { r };
                    for (i, &l) in forced.iter().enumerate() {
                        bits[lit_var(l)] = chosen.bit(i as u64);
                    }
                } else {
                    // Part 2: satisfy all forced literals, assign `free`, negate `child`.
                    for &l in forced {
                        bits[lit_var(l)] = lit_pos(l);
                    }
                    let mut r = rank - part1;
                    for &v in free {
                        bits[v as usize] = r.bit(0);
                        r >>= 1usize;
                    }
                    self.unrank_neg(*child, child_scope, r, bits);
                }
            }
            DNodeKind::Choice { var, low, high } => {
                let sub_scope: Vec<u32> =
                    scope_vars.iter().copied().filter(|&v| v != *var).collect();
                let total_half = BigUint::from(1u8) << sub_scope.len();
                let neg_low = &total_half - &self.nodes[*low].count;
                if rank < neg_low {
                    bits[*var as usize] = false;
                    self.unrank_neg(*low, &sub_scope, rank, bits);
                } else {
                    bits[*var as usize] = true;
                    self.unrank_neg(*high, &sub_scope, rank - neg_low, bits);
                }
            }
            DNodeKind::Product(children) => {
                // Telescoping disjoint union:
                // for j = 0..m: (c_0 & ... & c_{j-1}) & (!c_j) & top(c_{j+1..})
                let m = children.len();
                let mut suffix_bits = vec![0usize; m + 1];
                for j in (0..m).rev() {
                    suffix_bits[j] = suffix_bits[j + 1] + self.scopes[children[j]].len();
                }
                let mut prefix_prod = BigUint::from(1u8);
                let mut rem = rank;
                for j in 0..m {
                    let cj = children[j];
                    let sj = &self.scopes[cj];
                    let neg_j = (BigUint::from(1u8) << sj.len()) - &self.nodes[cj].count;
                    let block = (&prefix_prod * &neg_j) << suffix_bits[j + 1];
                    if rem < block {
                        // Assign free suffix bits first (low bits).
                        for &ck in &children[j + 1..] {
                            for &v in &self.scopes[ck] {
                                bits[v as usize] = rem.bit(0);
                                rem >>= 1usize;
                            }
                        }
                        // Unrank `neg_j` on `cj`.
                        let r_j = &rem % &neg_j;
                        rem /= &neg_j;
                        self.unrank_neg(cj, sj, r_j, bits);
                        // Unrank positive prefix `0..j`.
                        for &ci in &children[..j] {
                            let radix = &self.nodes[ci].count;
                            self.unrank_pos(ci, &rem % radix, bits);
                            rem /= radix;
                        }
                        return;
                    }
                    rem -= block;
                    prefix_prod *= &self.nodes[cj].count;
                }
                unreachable!("complement product rank out of range")
            }
            DNodeKind::Recompute { vars, clauses } => {
                self.unrank_neg_recompute(vars, clauses, rank, bits);
            }
            DNodeKind::Parity { .. }
            | DNodeKind::Local(_)
            | DNodeKind::Separate(_)
            | DNodeKind::Sat2(_)
            | DNodeKind::Monotone(_)
            | DNodeKind::ClauseCut(_)
            | DNodeKind::TwinCut(_)
            | DNodeKind::SmallCnf(_)
            | DNodeKind::SmallAllDec(_) => {
                unreachable!("complement never wraps specialized leaf plans")
            }
        }
    }

    pub(super) fn supports_rank(&self) -> bool {
        !self.complement
            && self.nodes.iter().all(|n| {
                matches!(
                    n.kind,
                    DNodeKind::Zero
                        | DNodeKind::One
                        | DNodeKind::Words { .. }
                        | DNodeKind::Local(_)
                        | DNodeKind::Separate(_)
                        | DNodeKind::Assign { .. }
                        | DNodeKind::Choice { .. }
                        | DNodeKind::Product(_)
                )
            })
    }

    fn rank_node(&self, id: usize, local: &[bool]) -> Option<BigUint> {
        match &self.nodes[id].kind {
            DNodeKind::Zero => None,
            DNodeKind::One => Some(BigUint::ZERO),
            DNodeKind::Words { vars, allowed } => {
                let mut assignment = 0usize;
                for (i, &v) in vars.iter().enumerate() {
                    if local[v as usize] {
                        assignment |= 1usize << i;
                    }
                }
                let block = assignment >> 6;
                let bit = assignment & 63;
                if block >= allowed.len() || (allowed[block] >> bit) & 1 == 0 {
                    return None;
                }
                let mut r = 0u32;
                for &w in &allowed[..block] {
                    r += w.count_ones();
                }
                r += (allowed[block] & ((1u64 << bit) - 1)).count_ones();
                Some(BigUint::from(r))
            }
            DNodeKind::Local(tree) => tree.rank(local),
            DNodeKind::Separate(tables) => tables.rank(local),
            DNodeKind::Assign {
                forced,
                free,
                child,
            } => {
                for &l in forced {
                    if local[lit_var(l)] != lit_pos(l) {
                        return None;
                    }
                }
                let mut r = self.rank_node(*child, local)?;
                r <<= free.len();
                for (i, &v) in free.iter().enumerate() {
                    if local[v as usize] {
                        r.set_bit(i as u64, true);
                    }
                }
                Some(r)
            }
            DNodeKind::Choice { var, low, high } => {
                if !local[*var as usize] {
                    self.rank_node(*low, local)
                } else {
                    Some(&self.nodes[*low].count + self.rank_node(*high, local)?)
                }
            }
            DNodeKind::Product(children) => {
                let mut r = BigUint::ZERO;
                for &c in children.iter().rev() {
                    let cr = self.rank_node(c, local)?;
                    r *= &self.nodes[c].count;
                    r += cr;
                }
                Some(r)
            }
            _ => None,
        }
    }

    /// Exact inverse of `unrank` for positive all-visible `CompPlan`s (`supports_rank() == true`).
    pub(super) fn rank_pos(&self, orig_bits: &[bool]) -> Option<BigUint> {
        let local: Vec<bool> = self.active_to_orig.iter().map(|&v| orig_bits[v]).collect();
        self.rank_node(self.root, &local)
    }

    fn unrank(&self, rank: &BigUint, orig_bits: &mut [bool]) {
        let n = self.is_decision.len();
        let mut local = vec![false; n];
        if self.complement {
            let all_dec: Vec<u32> = (0..n as u32)
                .filter(|&v| self.is_decision[v as usize])
                .collect();
            let root_scope = &self.scopes[self.root];
            if root_scope.len() == all_dec.len() {
                self.unrank_neg(self.root, root_scope, rank.clone(), &mut local);
            } else {
                // Any decision var outside `root_scope` was not constrained by `root`;
                // it multiplies the count by 2^extra, already accounted for by `Assign`
                // unless `root` is `Zero` or `One`.
                self.unrank_neg(self.root, &all_dec, rank.clone(), &mut local);
            }
        } else {
            self.unrank_pos(self.root, rank.clone(), &mut local);
        }

        // Complete non-decision variables (dependent projected vars & hidden witnesses)
        // via fast deterministic BCP + CDCL fallback if any remain unassigned.
        if !self.clauses.is_empty() {
            complete_witness(n, &self.is_decision, &self.clauses, &mut local);
        }

        for (i, &orig_v) in self.active_to_orig.iter().enumerate() {
            orig_bits[orig_v] = local[i];
        }
    }

    fn storage(&self) -> (usize, usize) {
        let words: usize = self
            .nodes
            .iter()
            .map(|n| n.count.bits().div_ceil(64) as usize)
            .sum();
        (self.nodes.len(), words)
    }
}

/// Deterministic BCP + CDCL witness completion once every `is_decision` variable is fixed.
fn complete_witness(n: usize, is_decision: &[bool], clauses: &[Vec<CLit>], bits: &mut [bool]) {
    let mut vals = vec![0i8; n];
    for v in 0..n {
        if is_decision[v] {
            vals[v] = if bits[v] { 1 } else { -1 };
        }
    }
    // Fast unit propagation pass.
    let mut changed = true;
    while changed {
        changed = false;
        for c in clauses {
            let mut sat = false;
            let mut last_un = None;
            let mut un_count = 0usize;
            for &l in c {
                let v = lit_var(l);
                let lv = vals[v] * if lit_pos(l) { 1 } else { -1 };
                if lv > 0 {
                    sat = true;
                    break;
                }
                if lv == 0 {
                    last_un = Some(l);
                    un_count += 1;
                    if un_count > 1 {
                        break;
                    }
                }
            }
            if !sat && un_count == 1 {
                let l = last_un.unwrap();
                vals[lit_var(l)] = if lit_pos(l) { 1 } else { -1 };
                changed = true;
            }
        }
    }

    // Check if any clause is still unsatisfied (meaning remaining unassigned vars are coupled).
    let mut unresolved = Vec::new();
    for c in clauses {
        let mut sat = false;
        let mut rem = Vec::new();
        for &l in c {
            let v = lit_var(l);
            let lv = vals[v] * if lit_pos(l) { 1 } else { -1 };
            if lv > 0 {
                sat = true;
                break;
            }
            if lv == 0 {
                rem.push(l);
            }
        }
        if !sat {
            unresolved.push(rem);
        }
    }
    if !unresolved.is_empty() {
        // Run deterministic CDCL `Sat` on the tiny residual formula (guaranteed SAT!).
        let mut rem_vars = Vec::new();
        let mut map = vec![0usize; n];
        for c in &unresolved {
            for &l in c {
                let v = lit_var(l);
                if map[v] == 0 {
                    rem_vars.push(v);
                    map[v] = rem_vars.len() + 1; // 2..
                }
            }
        }
        let mut sat_clauses = Vec::with_capacity(unresolved.len() + 1);
        sat_clauses.push(vec![TRUE]);
        for c in unresolved {
            sat_clauses.push(
                c.into_iter()
                    .map(|l| {
                        let s = map[lit_var(l)] as Lit;
                        if lit_pos(l) { s } else { -s }
                    })
                    .collect(),
            );
        }
        let mut sat = Sat::new(rem_vars.len() + 1, sat_clauses);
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
        let verdict = sat
            .run_slice(&mut b, u64::MAX)
            .expect("witness CDCL failed");
        debug_assert_eq!(verdict, Search::Complete(Verdict::Sat));
        for (i, &orig_v) in rem_vars.iter().enumerate() {
            vals[orig_v] = if sat.values[i + 2] > 0 { 1 } else { -1 };
        }
    }

    for v in 0..n {
        if !is_decision[v] {
            bits[v] = vals[v] > 0;
        }
    }
}

impl CdclPlan {
    fn try_up_clause_cut(
        n: usize,
        raw_clauses: &[Vec<CLit>],
        projected: &[bool],
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        // Fast structural pre-filter: only worth checking when projected (or mixed)
        // formulas have binary clauses plus a bounded number of long clauses.
        let mut n_bin = 0usize;
        let mut n_long = 0usize;
        for c in raw_clauses {
            if c.len() == 2 {
                n_bin += 1;
            } else if c.len() >= 3 {
                n_long += 1;
            }
        }
        if n_bin == 0 || n_long == 0 || n_long > 512 || projected.iter().all(|&p| p) {
            return Ok(None);
        }
        let prep = super::preprocess::preprocess_up_only(n, raw_clauses, projected, b)?;
        if prep.unsat {
            return Ok(Some(Self {
                num_orig: n,
                free_projected: Vec::new(),
                undo: Vec::new(),
                components: Vec::new(),
                total: BigUint::ZERO,
                node_count: 1,
                word_count: 1,
            }));
        }
        let initial_comps = split_initial_components(prep.active_to_orig.len(), &prep.clauses, b)?;
        let mut components = Vec::with_capacity(initial_comps.len());
        let mut total = BigUint::from(1u8) << prep.free_projected.len();
        let mut node_count = 1usize;
        let mut word_count = prep.undo_words + total.bits().div_ceil(64) as usize;
        for (local_vars, local_clauses) in initial_comps {
            let comp_orig: Vec<usize> =
                local_vars.iter().map(|&v| prep.active_to_orig[v]).collect();
            let comp_proj: Vec<bool> = local_vars.iter().map(|&v| prep.is_projected[v]).collect();
            let Some((plan, cw)) = super::clause_cut::ClauseCutPlan::compile(
                comp_orig.len(),
                &comp_proj,
                &local_clauses,
                b,
            )?
            else {
                return Ok(None);
            };
            let comp_total = plan.total.clone();
            if comp_total == BigUint::ZERO {
                return Ok(Some(Self {
                    num_orig: n,
                    free_projected: Vec::new(),
                    undo: Vec::new(),
                    components: Vec::new(),
                    total: BigUint::ZERO,
                    node_count: 1,
                    word_count: 1,
                }));
            }
            let needs_completion = comp_proj.iter().any(|&p| !p);
            let comp = CompPlan {
                active_to_orig: comp_orig,
                is_decision: comp_proj,
                clauses: if needs_completion {
                    local_clauses
                } else {
                    Vec::new()
                },
                orig_bin: Vec::new(),
                orig_long: Vec::new(),
                td_rank: Vec::new(),
                can_branch: Vec::new(),
                nodes: vec![DNode {
                    count: comp_total.clone(),
                    kind: DNodeKind::ClauseCut(Box::new(plan)),
                }],
                root: 0,
                complement: false,
                scopes: Vec::new(),
                total: comp_total.clone(),
            };
            node_count += 1;
            word_count += cw;
            if word_count > b.limits.max_clauses {
                return Ok(None);
            }
            total *= &comp_total;
            components.push(comp);
        }
        Ok(Some(Self {
            num_orig: n,
            free_projected: prep.free_projected,
            undo: prep.undo,
            components,
            total,
            node_count,
            word_count,
        }))
    }

    pub(super) fn compile(
        n: usize,
        raw_clauses: Vec<Vec<CLit>>,
        projected: &[bool],
        b: &mut Budget,
    ) -> Res<Self> {
        // Check for clean clause-cut binary-component structure right after UP
        // (before hidden-variable BVE can merge binary components or lengthen clauses).
        if let Some(plan) = Self::try_up_clause_cut(n, &raw_clauses, projected, b)? {
            return Ok(plan);
        }
        // Check if eliminating only non-deterministic hidden variables (`!det`) reduces
        // the formula to an all-deterministic circuit over `det` (preserving low TW!).
        let prep = if let Some(det_prep) =
            super::preprocess::try_eliminate_nondet_hidden(n, &raw_clauses, projected, b)?
        {
            det_prep
        } else {
            preprocess(n, raw_clauses, projected, b)?
        };
        if prep.unsat {
            return Ok(Self {
                num_orig: n,
                free_projected: Vec::new(),
                undo: Vec::new(),
                components: Vec::new(),
                total: BigUint::ZERO,
                node_count: 1,
                word_count: 1,
            });
        }

        let initial_comps = split_initial_components(prep.active_to_orig.len(), &prep.clauses, b)?;
        let mut components = Vec::with_capacity(initial_comps.len());
        let mut total = BigUint::from(1u8) << prep.free_projected.len();
        let mut node_count = 1usize;
        let mut word_count = prep.undo_words + total.bits().div_ceil(64) as usize;

        for (local_vars, local_clauses) in initial_comps {
            let comp_orig: Vec<usize> =
                local_vars.iter().map(|&v| prep.active_to_orig[v]).collect();
            let comp_proj: Vec<bool> = local_vars.iter().map(|&v| prep.is_projected[v]).collect();
            let plan = compile_component(comp_orig, comp_proj, local_clauses, false, b)?;
            if plan.total == BigUint::ZERO {
                return Ok(Self {
                    num_orig: n,
                    free_projected: Vec::new(),
                    undo: Vec::new(),
                    components: Vec::new(),
                    total: BigUint::ZERO,
                    node_count: 1,
                    word_count: 1,
                });
            }
            let (cn, cw) = plan.storage();
            node_count += cn;
            word_count += cw;
            if node_count > b.limits.max_terms || word_count > b.limits.max_clauses {
                return Err("uniform counting storage limit exceeded".into());
            }
            total *= &plan.total;
            components.push(plan);
        }

        Ok(Self {
            num_orig: n,
            free_projected: prep.free_projected,
            undo: prep.undo,
            components,
            total,
            node_count,
            word_count,
        })
    }

    pub(super) fn unrank(&self, rank: &BigUint, bits: &mut [bool]) {
        debug_assert_eq!(bits.len(), self.num_orig);
        let mut rem = rank.clone();
        for &v in &self.free_projected {
            bits[v] = rem.bit(0);
            rem >>= 1usize;
        }
        for comp in &self.components {
            let radix = &comp.total;
            comp.unrank(&(&rem % radix), bits);
            rem /= radix;
        }
        for step in self.undo.iter().rev() {
            step.restore(bits);
        }
    }
}
