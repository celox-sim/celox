//! Exact CNF preprocessing with reverse witness reconstruction.
//! Every transformation preserves the exact set of feasible projected tuples:
//! unit propagation, binary SCC equivalences, binary/short subsumption & SSR,
//! partial blocked-clause elimination on hidden literals, hidden-variable BVE,
//! and bounded failed-literal probing.
use super::*;

/// Compact literal encoding: `2 * var` is positive, `2 * var + 1` is negative.
pub(super) type CLit = u32;

#[inline]
pub(super) const fn mk_lit(var: usize, pos: bool) -> CLit {
    ((var as u32) << 1) | (!pos as u32)
}

#[inline]
pub(super) const fn lit_var(lit: CLit) -> usize {
    (lit >> 1) as usize
}

#[inline]
pub(super) const fn lit_pos(lit: CLit) -> bool {
    (lit & 1) == 0
}

#[inline]
pub(super) const fn lit_neg(lit: CLit) -> CLit {
    lit ^ 1
}

#[inline]
pub(super) fn lit_eval(bits: &[bool], lit: CLit) -> bool {
    bits[lit_var(lit)] == lit_pos(lit)
}

#[derive(Clone)]
pub(super) enum UndoStep {
    Unit(u32, bool),
    Alias {
        var: u32,
        target: CLit,
    },
    BveDef {
        var: u32,
        pos_clauses: Vec<Box<[CLit]>>,
    },
    BceClause {
        blocking: CLit,
        clause: Box<[CLit]>,
    },
}

impl UndoStep {
    pub(super) fn restore(&self, bits: &mut [bool]) {
        match self {
            Self::Unit(v, val) => bits[*v as usize] = *val,
            Self::Alias { var, target } => bits[*var as usize] = lit_eval(bits, *target),
            Self::BveDef { var, pos_clauses } => {
                bits[*var as usize] = pos_clauses
                    .iter()
                    .any(|clause| clause.iter().all(|&l| !lit_eval(bits, l)));
            }
            Self::BceClause { blocking, clause } => {
                if !clause.iter().any(|&l| lit_eval(bits, l)) {
                    bits[lit_var(*blocking)] = lit_pos(*blocking);
                }
            }
        }
    }

    pub(super) fn words(&self) -> usize {
        match self {
            Self::Unit(_, _) | Self::Alias { .. } => 1,
            Self::BveDef { pos_clauses, .. } => {
                1 + pos_clauses
                    .iter()
                    .map(|c| 1 + c.len().div_ceil(2))
                    .sum::<usize>()
            }
            Self::BceClause { clause, .. } => 1 + clause.len().div_ceil(2),
        }
    }
}

pub(super) struct Preprocessed {
    pub(super) active_to_orig: Vec<usize>,
    pub(super) is_projected: Vec<bool>,
    pub(super) clauses: Vec<Vec<CLit>>,
    pub(super) free_projected: Vec<usize>,
    pub(super) undo: Vec<UndoStep>,
    pub(super) undo_words: usize,
    pub(super) unsat: bool,
}

fn normalize_clause(clause: &mut Vec<CLit>) -> bool {
    clause.sort_unstable();
    clause.dedup();
    // Complementary literals `2*v` and `2*v + 1` are adjacent after sorting.
    !clause.windows(2).any(|w| (w[0] ^ w[1]) == 1)
}

/// Apply unit propagation to fixpoint. Returns `false` on contradiction.
fn unit_propagate(
    clauses: &mut Vec<Vec<CLit>>,
    values: &mut [i8],
    is_projected: &mut [bool],
    undo: &mut Vec<UndoStep>,
    undo_words: &mut usize,
    b: &mut Budget,
) -> Res<bool> {
    let mut queue = Vec::new();
    for c in clauses.iter() {
        b.tick(1)?;
        if c.is_empty() {
            return Ok(false);
        }
        if c.len() == 1 {
            queue.push(c[0]);
        }
    }
    while !queue.is_empty() {
        for lit in queue.drain(..) {
            b.tick(1)?;
            let v = lit_var(lit);
            let want = if lit_pos(lit) { 1i8 } else { -1i8 };
            if values[v] != 0 {
                if values[v] != want {
                    return Ok(false);
                }
                continue;
            }
            values[v] = want;
            is_projected[v] = false;
            undo.push(UndoStep::Unit(v as u32, want > 0));
            *undo_words += 1;
            if *undo_words > b.limits.max_clauses {
                return Err("uniform preprocessing storage limit exceeded".into());
            }
        }
        let mut keep = 0;
        for i in 0..clauses.len() {
            b.tick(1 + clauses[i].len() as u64)?;
            let mut sat = false;
            let mut write = 0;
            for j in 0..clauses[i].len() {
                let l = clauses[i][j];
                let val = values[lit_var(l)] * if lit_pos(l) { 1 } else { -1 };
                if val > 0 {
                    sat = true;
                    break;
                }
                if val == 0 {
                    clauses[i][write] = l;
                    write += 1;
                }
            }
            if sat {
                continue;
            }
            clauses[i].truncate(write);
            if write == 0 {
                return Ok(false);
            }
            if write == 1 {
                queue.push(clauses[i][0]);
                continue;
            }
            clauses.swap(keep, i);
            keep += 1;
        }
        clauses.truncate(keep);
    }
    Ok(true)
}

/// Find binary implication graph SCCs (Tarjan) and collapse equivalent literals.
/// Returns `Ok(None)` on contradiction, `Ok(Some(changed))` otherwise.
fn binary_scc_equivalences(
    n: usize,
    clauses: &mut Vec<Vec<CLit>>,
    values: &mut [i8],
    is_projected: &mut [bool],
    hidden_only: bool,
    undo: &mut Vec<UndoStep>,
    undo_words: &mut usize,
    b: &mut Budget,
) -> Res<Option<bool>> {
    let mut adj = vec![Vec::<CLit>::new(); 2 * n];
    let mut has_bin = false;
    for c in clauses.iter() {
        if c.len() == 2 {
            b.tick(1)?;
            has_bin = true;
            let (a, d) = (c[0], c[1]);
            adj[lit_neg(a) as usize].push(d);
            adj[lit_neg(d) as usize].push(a);
        }
    }
    if !has_bin {
        return Ok(Some(false));
    }
    for list in &mut adj {
        if list.len() > 1 {
            list.sort_unstable();
            list.dedup();
        }
    }

    // Iterative Tarjan SCC over 0..2*n.
    let mut index = vec![u32::MAX; 2 * n];
    let mut low = vec![0u32; 2 * n];
    let mut on_stack = vec![false; 2 * n];
    let mut stack = Vec::new();
    let mut call = Vec::<(usize, usize)>::new();
    let mut next_idx = 0u32;
    let mut sccs = Vec::<Vec<CLit>>::new();

    for start in 0..2 * n {
        if index[start] != u32::MAX || adj[start].is_empty() {
            continue;
        }
        call.push((start, 0));
        while let Some((v, ni)) = call.last_mut() {
            let v = *v;
            if *ni == 0 {
                b.tick(1)?;
                index[v] = next_idx;
                low[v] = next_idx;
                next_idx += 1;
                stack.push(v as CLit);
                on_stack[v] = true;
            }
            if *ni < adj[v].len() {
                let w = adj[v][*ni] as usize;
                *ni += 1;
                if index[w] == u32::MAX {
                    call.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
            } else {
                call.pop();
                if let Some(&(parent, _)) = call.last() {
                    low[parent] = low[parent].min(low[v]);
                }
                if low[v] == index[v] {
                    let mut comp = Vec::new();
                    loop {
                        let w = stack.pop().unwrap();
                        on_stack[w as usize] = false;
                        comp.push(w);
                        if w as usize == v {
                            break;
                        }
                    }
                    if comp.len() > 1 {
                        sccs.push(comp);
                    }
                }
            }
        }
    }
    if sccs.is_empty() {
        return Ok(Some(false));
    }

    let mut rep = (0..n as u32).map(|v| v << 1).collect::<Vec<CLit>>();
    let mut changed = false;
    for comp in sccs {
        b.tick(comp.len() as u64)?;
        // Check if x and !x appear in the same SCC -> UNSAT.
        let mut sorted = comp.clone();
        sorted.sort_unstable();
        if sorted.windows(2).any(|w| (w[0] ^ w[1]) == 1) {
            return Ok(None);
        }
        // Pick canonical representative: prefer projected variable, then smallest var ID.
        let best = *comp
            .iter()
            .min_by_key(|&&l| (!is_projected[lit_var(l)], lit_var(l), l & 1))
            .unwrap();
        let best_var = lit_var(best);
        // Only apply once per dual SCC pair (when best_var hasn't been remapped).
        if rep[best_var] != mk_lit(best_var, true) {
            continue;
        }
        for &l in &comp {
            let v = lit_var(l);
            if v == best_var || rep[v] != mk_lit(v, true) || (hidden_only && is_projected[v]) {
                continue;
            }
            // l <-> best  ==>  pos(v) <-> (if lit_pos(l) { best } else { !best })
            let target = if lit_pos(l) { best } else { lit_neg(best) };
            rep[v] = target;
            is_projected[v] = false;
            values[v] = 2; // mark eliminated by alias
            if !hidden_only {
                undo.push(UndoStep::Alias {
                    var: v as u32,
                    target,
                });
                *undo_words += 1;
                if *undo_words > b.limits.max_clauses {
                    return Err("uniform preprocessing storage limit exceeded".into());
                }
            }
            changed = true;
        }
    }
    if !changed {
        return Ok(Some(false));
    }
    substitute_aliases(clauses, &rep, b)?;
    Ok(Some(true))
}

fn substitute_aliases(clauses: &mut Vec<Vec<CLit>>, rep: &[CLit], b: &mut Budget) -> Res<()> {
    let mut keep = 0;
    for i in 0..clauses.len() {
        b.tick(1 + clauses[i].len() as u64)?;
        for l in &mut clauses[i] {
            let r = rep[lit_var(*l)];
            *l = if lit_pos(*l) { r } else { lit_neg(r) };
        }
        if normalize_clause(&mut clauses[i]) {
            clauses.swap(keep, i);
            keep += 1;
        }
    }
    clauses.truncate(keep);
    Ok(())
}

/// Binary subsumption & self-subsuming resolution (SSR).
/// Returns true if any clause was deleted or shortened.
fn binary_subsumption_ssr(n: usize, clauses: &mut Vec<Vec<CLit>>, b: &mut Budget) -> Res<bool> {
    let mut bin_adj = vec![Vec::<CLit>::new(); 2 * n];
    let mut has_bin = false;
    for c in clauses.iter() {
        if c.len() == 2 {
            b.tick(1)?;
            has_bin = true;
            bin_adj[c[0] as usize].push(c[1]);
            bin_adj[c[1] as usize].push(c[0]);
        }
    }
    if !has_bin {
        return Ok(false);
    }
    for list in &mut bin_adj {
        if list.len() > 1 {
            list.sort_unstable();
            list.dedup();
        }
    }
    let mut mark = vec![0u32; 2 * n];
    let mut stamp = 0u32;
    let mut changed = false;
    let mut keep = 0;
    for i in 0..clauses.len() {
        if clauses[i].len() <= 2 {
            clauses.swap(keep, i);
            keep += 1;
            continue;
        }
        b.tick(1 + clauses[i].len() as u64)?;
        stamp += 1;
        if stamp == u32::MAX {
            mark.fill(0);
            stamp = 1;
        }
        for &l in &clauses[i] {
            mark[l as usize] = stamp;
        }
        let mut subsumed = false;
        let mut shortened = false;
        let mut j = 0;
        while j < clauses[i].len() {
            let a = clauses[i][j];
            if mark[a as usize] != stamp {
                j += 1;
                continue;
            }
            let partners = &bin_adj[a as usize];
            b.tick(partners.len() as u64)?;
            for &partner in partners {
                if mark[partner as usize] == stamp {
                    subsumed = true;
                    break;
                }
                let neg_p = lit_neg(partner);
                if mark[neg_p as usize] == stamp {
                    mark[neg_p as usize] = 0;
                    shortened = true;
                }
            }
            if subsumed {
                break;
            }
            j += 1;
        }
        if subsumed {
            changed = true;
            continue;
        }
        if shortened {
            clauses[i].retain(|&l| mark[l as usize] == stamp);
            changed = true;
            if clauses[i].len() == 2 {
                let (a, d) = (clauses[i][0], clauses[i][1]);
                if !bin_adj[a as usize].contains(&d) {
                    bin_adj[a as usize].push(d);
                    bin_adj[d as usize].push(a);
                }
            }
        }
        clauses.swap(keep, i);
        keep += 1;
    }
    clauses.truncate(keep);
    Ok(changed)
}

/// Partial blocked-clause elimination on hidden literals only.
/// Deletes any clause blocked on a hidden literal and records an undo step.
fn partial_bce(
    n: usize,
    clauses: &mut Vec<Vec<CLit>>,
    is_projected: &[bool],
    undo: &mut Vec<UndoStep>,
    undo_words: &mut usize,
    b: &mut Budget,
) -> Res<bool> {
    if clauses.is_empty() || is_projected.iter().all(|&p| p) {
        return Ok(false);
    }
    let m = clauses.len();
    let mut occ = vec![Vec::<usize>::new(); 2 * n];
    let mut queue = Vec::new();
    for (id, c) in clauses.iter().enumerate() {
        b.tick(1 + c.len() as u64)?;
        for &l in c {
            occ[l as usize].push(id);
            if !is_projected[lit_var(l)] {
                queue.push((id, l, 0usize));
            }
        }
    }
    let mut watched = vec![Vec::<(usize, CLit, usize)>::new(); m];
    let mut deleted = vec![false; m];
    let mut deleted_any = false;
    let stop = b.work + (b.limits.max_work - b.work) / 8;

    'candidate: while let Some((id, lit, next)) = queue.pop() {
        if b.work >= stop {
            break;
        }
        b.tick(1)?;
        if deleted[id] {
            continue;
        }
        let opp = &occ[lit_neg(lit) as usize];
        let row = &clauses[id];
        for (k, &other) in opp.iter().enumerate().skip(next) {
            b.tick(1)?;
            if deleted[other] {
                continue;
            }
            let other_row = &clauses[other];
            b.tick((other_row.len().min(row.len()) + 1) as u64)?;
            // Both rows are sorted by CLit. Two-pointer check for complementary pair != lit.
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
        deleted_any = true;
        let step = UndoStep::BceClause {
            blocking: lit,
            clause: clauses[id].clone().into_boxed_slice(),
        };
        *undo_words += step.words();
        if *undo_words > b.limits.max_clauses {
            return Err("uniform BCE reconstruction storage limit exceeded".into());
        }
        undo.push(step);
        queue.append(&mut watched[id]);
    }

    if deleted_any {
        let mut keep = 0;
        for (i, &is_del) in deleted.iter().enumerate().take(m) {
            if !is_del {
                clauses.swap(keep, i);
                keep += 1;
            }
        }
        clauses.truncate(keep);
    }
    Ok(deleted_any)
}

/// Bounded variable elimination (and pure-literal elimination) on hidden variables only.
#[allow(clippy::too_many_arguments)]
fn hidden_bve(
    n: usize,
    clauses: &mut Vec<Vec<CLit>>,
    values: &mut [i8],
    is_projected: &[bool],
    max_res_len: usize,
    undo: &mut Vec<UndoStep>,
    undo_words: &mut usize,
    b: &mut Budget,
) -> Res<Option<bool>> {
    if clauses.is_empty() || is_projected.iter().all(|&p| p) {
        return Ok(Some(false));
    }
    let mut occ = vec![Vec::<usize>::new(); 2 * n];
    for (id, c) in clauses.iter().enumerate() {
        b.tick(1 + c.len() as u64)?;
        for &l in c {
            occ[l as usize].push(id);
        }
    }
    let mut alive = vec![true; clauses.len()];
    let mut candidates = Vec::new();
    for v in 0..n {
        if values[v] != 0 || is_projected[v] {
            continue;
        }
        let p = occ[mk_lit(v, true) as usize].len();
        let neg = occ[mk_lit(v, false) as usize].len();
        if p + neg > 0 && p.saturating_mul(neg) <= 128 {
            candidates.push((p.saturating_mul(neg), p + neg, v));
        }
    }
    candidates.sort_unstable();

    let mut changed = false;
    let stop = b.work + (b.limits.max_work - b.work) / 8;
    for (_, _, v) in candidates {
        if b.work >= stop {
            break;
        }
        if values[v] != 0 {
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
        if p_ids.is_empty() && n_ids.is_empty() {
            continue;
        }
        // Pure hidden literal!
        if p_ids.is_empty() || n_ids.is_empty() {
            let assign_true = !p_ids.is_empty();
            values[v] = if assign_true { 1 } else { -1 };
            undo.push(UndoStep::Unit(v as u32, assign_true));
            *undo_words += 1;
            if *undo_words > b.limits.max_clauses {
                return Err("uniform BVE storage limit exceeded".into());
            }
            for id in p_ids.into_iter().chain(n_ids) {
                alive[id] = false;
            }
            changed = true;
            continue;
        }
        let removed = p_ids.len() + n_ids.len();
        if p_ids.len().saturating_mul(n_ids.len()) > 128 {
            continue;
        }
        let mut added = Vec::<Vec<CLit>>::new();
        let mut ok = true;
        'resolve: for &pi in &p_ids {
            let cp = &clauses[pi];
            for &ni in &n_ids {
                let cn = &clauses[ni];
                b.tick(1 + (cp.len() + cn.len()) as u64)?;
                // Merge sorted clauses omitting pos_lit and neg_lit; abort on tautology.
                let mut res = Vec::with_capacity(cp.len() + cn.len() - 2);
                let (mut a, mut c) = (0usize, 0usize);
                let mut taut = false;
                while a < cp.len() || c < cn.len() {
                    if a < cp.len() && cp[a] == pos_lit {
                        a += 1;
                        continue;
                    }
                    if c < cn.len() && cn[c] == neg_lit {
                        c += 1;
                        continue;
                    }
                    let next_l = if a == cp.len() {
                        let l = cn[c];
                        c += 1;
                        l
                    } else if c == cn.len() {
                        let l = cp[a];
                        a += 1;
                        l
                    } else {
                        let la = cp[a];
                        let lc = cn[c];
                        if la == lc {
                            a += 1;
                            c += 1;
                            la
                        } else if (la ^ lc) == 1 {
                            taut = true;
                            break;
                        } else if la < lc {
                            a += 1;
                            la
                        } else {
                            c += 1;
                            lc
                        }
                    };
                    res.push(next_l);
                }
                if taut {
                    continue;
                }
                if res.is_empty() {
                    return Ok(None); // UNSAT!
                }
                if res.len() > max_res_len {
                    ok = false;
                    break 'resolve;
                }
                added.push(res);
                if added.len() > removed {
                    ok = false;
                    break 'resolve;
                }
            }
        }
        if !ok {
            continue;
        }
        // Deduplicate resolvents before checking size.
        added.sort_unstable();
        added.dedup();
        if added.len() > removed {
            continue;
        }
        // Record BveDef reconstruction using the positive clauses (minus pos_lit).
        let pos_clauses: Vec<Box<[CLit]>> = p_ids
            .iter()
            .map(|&pi| {
                clauses[pi]
                    .iter()
                    .copied()
                    .filter(|&l| l != pos_lit)
                    .collect::<Vec<_>>()
                    .into_boxed_slice()
            })
            .collect();
        let step = UndoStep::BveDef {
            var: v as u32,
            pos_clauses,
        };
        *undo_words += step.words();
        if *undo_words > b.limits.max_clauses {
            return Err("uniform BVE reconstruction storage limit exceeded".into());
        }
        undo.push(step);
        values[v] = 2; // eliminated
        for id in p_ids.into_iter().chain(n_ids) {
            alive[id] = false;
        }
        for res in added {
            let new_id = clauses.len();
            for &l in &res {
                occ[l as usize].push(new_id);
            }
            clauses.push(res);
            alive.push(true);
        }
        changed = true;
    }

    if changed {
        let mut keep = 0;
        for (i, &is_alive) in alive.iter().enumerate().take(clauses.len()) {
            if is_alive {
                clauses.swap(keep, i);
                keep += 1;
            }
        }
        clauses.truncate(keep);
    }
    Ok(Some(changed))
}

/// Bounded failed-literal probing using Aplite's 2-watched-literal `Sat` propagator.
/// Discovers forced units and literal equivalences even without initial unit clauses.
/// When `hidden_only` is `true`, extracts all forced units (projected and hidden) but
/// only aliases hidden variables (never removing any projected variable).
/// When `units_only` is `true`, extracts only forced units (no aliasing at all).
#[allow(clippy::too_many_arguments)]
fn failed_literal_probe(
    n: usize,
    clauses: &mut Vec<Vec<CLit>>,
    values: &mut [i8],
    is_projected: &mut [bool],
    hidden_only: bool,
    units_only: bool,
    undo: &mut Vec<UndoStep>,
    undo_words: &mut usize,
    b: &mut Budget,
) -> Res<Option<bool>> {
    if clauses.is_empty() || n > (Lit::MAX as usize) - 2 {
        return Ok(Some(false));
    }
    // Collect active variables; prioritize projected variables first so they become
    // canonical representatives of equivalences.
    let mut deg = vec![0u32; n];
    for c in clauses.iter() {
        b.tick(1)?;
        let w = if c.len() == 2 { 4 } else { 1 };
        for &l in c {
            deg[lit_var(l)] = deg[lit_var(l)].saturating_add(w);
        }
    }
    let mut order: Vec<usize> = (0..n).filter(|&v| values[v] == 0 && deg[v] > 0).collect();
    if order.is_empty() {
        return Ok(Some(false));
    }
    // Projected variables first (higher priority as representative), then higher degree.
    order.sort_unstable_by_key(|&v| (!is_projected[v], std::cmp::Reverse(deg[v]), v));
    // Remap active variables into Sat indices 2..=active+1 in priority order.
    let mut var_to_sat = vec![0usize; n];
    for (i, &v) in order.iter().enumerate() {
        var_to_sat[v] = i + 2;
    }
    let mut sat_clauses = Vec::with_capacity(clauses.len());
    for c in clauses.iter() {
        b.tick(1 + c.len() as u64)?;
        sat_clauses.push(
            c.iter()
                .map(|&l| {
                    let s = var_to_sat[lit_var(l)] as Lit;
                    if lit_pos(l) { s } else { -s }
                })
                .collect(),
        );
    }
    let mut sat = Sat::new(order.len() + 1, sat_clauses);
    for i in 0..sat.clauses.len() {
        b.tick(1)?;
        if sat.clauses[i].len() == 1 && !sat.enqueue(sat.clauses[i][0], Some(i)) {
            return Ok(None);
        }
        sat.attach(i);
    }
    if sat.propagate(b)?.is_some() {
        return Ok(None);
    }

    let mut rep_sat = (0..sat.values.len() as Lit).collect::<Vec<_>>();
    let stop = b.work + (b.limits.max_work - b.work) / 32;
    let probe_limit = order.len().min(1024);
    for idx in 0..probe_limit {
        if b.work >= stop {
            break;
        }
        let i = idx + 2;
        let x = i as Lit;
        if sat.values[i] != 0 || rep_sat[i] != x {
            continue;
        }
        b.tick(1)?;
        let root = sat.trail.len();
        sat.starts.push(root);
        sat.enqueue(x, None);
        let high = sat.propagate(b)?.is_none();
        let implied = sat.trail[root + 1..].to_vec();
        b.tick(1 + implied.len() as u64)?;
        sat.backtrack(0, b)?;
        let mut forced = Vec::new();
        if high {
            sat.starts.push(root);
            sat.enqueue(-x, None);
            if sat.propagate(b)?.is_some() {
                forced.push(x);
            } else {
                for p in implied {
                    let j = p.unsigned_abs() as usize;
                    match truth(&sat.values, p) {
                        1 => forced.push(p),
                        -1 if j > i && rep_sat[j] == j as Lit => {
                            rep_sat[j] = if p > 0 { x } else { -x };
                        }
                        _ => {}
                    }
                }
            }
            sat.backtrack(0, b)?;
        } else {
            forced.push(-x);
        }
        for p in forced {
            if !sat.enqueue(p, None) {
                return Ok(None);
            }
        }
        if sat.propagate(b)?.is_some() {
            return Ok(None);
        }
    }

    // Resolve chains in rep_sat and extract forced units and aliases.
    let mut changed = false;
    let mut rep = (0..n as u32).map(|v| v << 1).collect::<Vec<CLit>>();
    let mut has_alias = false;
    for (idx, &orig_v) in order.iter().enumerate() {
        let i = idx + 2;
        if sat.values[i] != 0 {
            let val = sat.values[i] > 0;
            clauses.push(vec![mk_lit(orig_v, val)]);
            changed = true;
            continue;
        }
        // Chase representative chain.
        let mut r = rep_sat[i];
        while r != TRUE && r != FALSE {
            let rv = r.unsigned_abs() as usize;
            if sat.values[rv] != 0 {
                let val = (sat.values[rv] > 0) == (r > 0);
                r = if val { TRUE } else { FALSE };
                break;
            }
            let next = rep_sat[rv];
            if next == rv as Lit {
                break;
            }
            r = if r > 0 { next } else { -next };
        }
        if r == TRUE || r == FALSE {
            clauses.push(vec![mk_lit(orig_v, r == TRUE)]);
            changed = true;
        } else if !units_only && r != i as Lit && !(hidden_only && is_projected[orig_v]) {
            let target_orig = order[r.unsigned_abs() as usize - 2];
            let target = mk_lit(target_orig, r > 0);
            rep[orig_v] = target;
            is_projected[orig_v] = false;
            values[orig_v] = 2;
            undo.push(UndoStep::Alias {
                var: orig_v as u32,
                target,
            });
            *undo_words += 1;
            if *undo_words > b.limits.max_clauses {
                return Err("uniform probe storage limit exceeded".into());
            }
            has_alias = true;
            changed = true;
        }
    }
    if has_alias {
        substitute_aliases(clauses, &rep, b)?;
    }
    Ok(Some(changed))
}

/// Peel unconstrained terminal deterministic gates (even on projected variables!).
/// If every clause containing `v` belongs to a single total deterministic gate
/// `v <-> f(inputs)`, eliminating `v` and its gate clauses preserves the exact
/// projected model count; `UndoStep::BveDef` deterministically reconstructs `v`.
fn peel_terminal_gates(
    n: usize,
    clauses: &mut Vec<Vec<CLit>>,
    values: &mut [i8],
    is_projected: &mut [bool],
    hidden_only: bool,
    undo: &mut Vec<UndoStep>,
    undo_words: &mut usize,
    b: &mut Budget,
) -> Res<bool> {
    if clauses.is_empty() {
        return Ok(false);
    }
    let m = clauses.len();
    let mut occ = vec![Vec::<usize>::new(); 2 * n];
    for (id, c) in clauses.iter().enumerate() {
        b.tick(1 + c.len() as u64)?;
        for &l in c {
            occ[l as usize].push(id);
        }
    }
    let mut alive = vec![true; m];
    let mut in_queue = vec![true; n];
    let mut queue: Vec<usize> = (0..n)
        .filter(|&v| values[v] == 0 && !(hidden_only && is_projected[v]))
        .collect();
    let mut peeled_any = false;
    let stop = b.work + (b.limits.max_work - b.work) / 16;

    while let Some(v) = queue.pop() {
        in_queue[v] = false;
        if values[v] != 0 || (hidden_only && is_projected[v]) || b.work >= stop {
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
        if p_ids.is_empty() && n_ids.is_empty() {
            continue;
        }
        if p_ids.is_empty() || n_ids.is_empty() {
            if !is_projected[v] {
                let assign_true = !p_ids.is_empty();
                let mut neighbors = Vec::new();
                for &id in p_ids.iter().chain(&n_ids) {
                    alive[id] = false;
                    for &l in &clauses[id] {
                        let u = lit_var(l);
                        if u != v {
                            neighbors.push(u);
                        }
                    }
                }
                undo.push(UndoStep::Unit(v as u32, assign_true));
                *undo_words += 1;
                if *undo_words > b.limits.max_clauses {
                    return Err("uniform gate-peel reconstruction storage limit exceeded".into());
                }
                values[v] = if assign_true { 1 } else { -1 };
                peeled_any = true;
                for u in neighbors {
                    if values[u] == 0 && !in_queue[u] {
                        in_queue[u] = true;
                        queue.push(u);
                    }
                }
            }
            continue;
        }
        b.tick((p_ids.len() + n_ids.len()) as u64)?;

        let mut is_gate = false;
        // Case 0 (hidden variables only): Any variable whose positive and negative clauses
        // have pairwise-tautological resolvents is an unconstrained terminal gate/variable;
        // eliminating it preserves both exact projected count and determinism of all
        // remaining variables!
        if !is_projected[v] && p_ids.len().saturating_mul(n_ids.len()) <= 256 {
            let mut all_taut = true;
            'taut_check: for &pi in &p_ids {
                let cp = &clauses[pi];
                for &ni in &n_ids {
                    let cn = &clauses[ni];
                    b.tick(1 + cp.len().min(cn.len()) as u64)?;
                    let (mut a, mut c) = (0usize, 0usize);
                    let mut taut = false;
                    while a < cp.len() && c < cn.len() {
                        let la = cp[a];
                        let lc = cn[c];
                        let va = lit_var(la);
                        let vc = lit_var(lc);
                        if va == vc {
                            if va != v && (la ^ lc) == 1 {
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
                        all_taut = false;
                        break 'taut_check;
                    }
                }
            }
            if all_taut {
                is_gate = true;
            }
        }
        // Case 1a: `v <-> OR(!o)` (one clause `[+v, o1, ..., ok]` + `k` binary `[-v, !oi]`).
        if !is_gate
            && p_ids.len() == 1
            && clauses[p_ids[0]].len() >= 2
            && n_ids.len() == clauses[p_ids[0]].len() - 1
        {
            let big = &clauses[p_ids[0]];
            let mut matched = 0usize;
            let mut ok = true;
            for &ni in &n_ids {
                let c = &clauses[ni];
                if c.len() != 2 {
                    ok = false;
                    break;
                }
                let other = if c[0] == neg_lit { c[1] } else { c[0] };
                if big.binary_search(&lit_neg(other)).is_ok() {
                    matched += 1;
                } else {
                    ok = false;
                    break;
                }
            }
            if ok && matched == n_ids.len() {
                is_gate = true;
            }
        }
        // Case 1b: `v <-> AND(o)` (one clause `[-v, o1, ..., ok]` + `k` binary `[+v, !oi]`).
        if !is_gate
            && n_ids.len() == 1
            && clauses[n_ids[0]].len() >= 2
            && p_ids.len() == clauses[n_ids[0]].len() - 1
        {
            let big = &clauses[n_ids[0]];
            let mut matched = 0usize;
            let mut ok = true;
            for &pi in &p_ids {
                let c = &clauses[pi];
                if c.len() != 2 {
                    ok = false;
                    break;
                }
                let other = if c[0] == pos_lit { c[1] } else { c[0] };
                if big.binary_search(&lit_neg(other)).is_ok() {
                    matched += 1;
                } else {
                    ok = false;
                    break;
                }
            }
            if ok && matched == p_ids.len() {
                is_gate = true;
            }
        }
        // Case 2: Small total deterministic gate on <= 5 inputs (XOR, ITE, MUX, etc.).
        if !is_gate && p_ids.len() + n_ids.len() <= 32 {
            let mut inputs = Vec::<usize>::with_capacity(6);
            let mut too_wide = false;
            for &id in p_ids.iter().chain(&n_ids) {
                for &l in &clauses[id] {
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
                        for &l in &clauses[id] {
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
                if (allow_pos | allow_neg) == full_mask && (allow_pos & allow_neg) == 0 {
                    is_gate = true;
                }
            }
        }
        if !is_gate {
            continue;
        }

        // Record `UndoStep::BveDef` from `p_ids` (stripping `+v`), remove all gate clauses,
        // mark `v` eliminated & non-projected, and re-queue its input variables!
        let mut pos_clauses = Vec::with_capacity(p_ids.len());
        let mut neighbors = Vec::new();
        for &id in &p_ids {
            let mut row = Vec::with_capacity(clauses[id].len() - 1);
            for &l in &clauses[id] {
                if l != pos_lit {
                    row.push(l);
                    neighbors.push(lit_var(l));
                }
            }
            pos_clauses.push(row.into_boxed_slice());
            alive[id] = false;
        }
        for &id in &n_ids {
            for &l in &clauses[id] {
                if l != neg_lit {
                    neighbors.push(lit_var(l));
                }
            }
            alive[id] = false;
        }
        let step = UndoStep::BveDef {
            var: v as u32,
            pos_clauses,
        };
        *undo_words += step.words();
        if *undo_words > b.limits.max_clauses {
            return Err("uniform gate-peel reconstruction storage limit exceeded".into());
        }
        undo.push(step);
        values[v] = 2;
        is_projected[v] = false;
        peeled_any = true;

        for u in neighbors {
            if values[u] == 0 && !in_queue[u] {
                in_queue[u] = true;
                queue.push(u);
            }
        }
    }

    if peeled_any {
        let mut keep = 0;
        for (i, &is_alive) in alive.iter().enumerate().take(m) {
            if is_alive {
                clauses.swap(keep, i);
                keep += 1;
            }
        }
        clauses.truncate(keep);
    }
    Ok(peeled_any)
}

/// Run lightweight normalization + unit propagation only (preserving binary-component
/// structure before BVE can lengthen clauses).
pub(super) fn preprocess_up_only(
    n: usize,
    raw_clauses: &[Vec<CLit>],
    projected: &[bool],
    b: &mut Budget,
) -> Res<Preprocessed> {
    let mut clauses = Vec::with_capacity(raw_clauses.len());
    for raw in raw_clauses {
        let mut c = raw.clone();
        b.tick(1 + c.len() as u64)?;
        if normalize_clause(&mut c) {
            if c.is_empty() {
                return Ok(Preprocessed {
                    active_to_orig: Vec::new(),
                    is_projected: Vec::new(),
                    clauses: Vec::new(),
                    free_projected: Vec::new(),
                    undo: Vec::new(),
                    undo_words: 0,
                    unsat: true,
                });
            }
            clauses.push(c);
        }
    }
    let mut values = vec![0i8; n];
    let mut is_projected = projected.to_vec();
    let mut undo = Vec::new();
    let mut undo_words = 0usize;
    if !unit_propagate(
        &mut clauses,
        &mut values,
        &mut is_projected,
        &mut undo,
        &mut undo_words,
        b,
    )? {
        return Ok(Preprocessed {
            active_to_orig: Vec::new(),
            is_projected: Vec::new(),
            clauses: Vec::new(),
            free_projected: Vec::new(),
            undo: Vec::new(),
            undo_words: 0,
            unsat: true,
        });
    }
    clauses.sort_unstable();
    clauses.dedup();

    let mut active_mark = vec![false; n];
    for c in &clauses {
        for &l in c {
            active_mark[lit_var(l)] = true;
        }
    }
    let mut active_to_orig = Vec::new();
    let mut orig_to_active = vec![u32::MAX; n];
    let mut active_proj = Vec::new();
    let mut free_projected = Vec::new();
    for v in 0..n {
        if active_mark[v] {
            orig_to_active[v] = active_to_orig.len() as u32;
            active_to_orig.push(v);
            active_proj.push(is_projected[v]);
        } else if values[v] == 0 && is_projected[v] {
            free_projected.push(v);
        }
    }
    for c in &mut clauses {
        for l in c.iter_mut() {
            let new_v = orig_to_active[lit_var(*l)] as usize;
            *l = mk_lit(new_v, lit_pos(*l));
        }
        c.sort_unstable();
    }
    Ok(Preprocessed {
        active_to_orig,
        is_projected: active_proj,
        clauses,
        free_projected,
        undo,
        undo_words,
        unsat: false,
    })
}

/// Run the full exact preprocessing pipeline on a Boolean CNF.
pub(super) fn preprocess(
    n: usize,
    raw_clauses: Vec<Vec<CLit>>,
    projected: &[bool],
    b: &mut Budget,
) -> Res<Preprocessed> {
    let mut clauses = Vec::with_capacity(raw_clauses.len());
    for mut c in raw_clauses {
        b.tick(1 + c.len() as u64)?;
        if normalize_clause(&mut c) {
            if c.is_empty() {
                return Ok(Preprocessed {
                    active_to_orig: Vec::new(),
                    is_projected: Vec::new(),
                    clauses: Vec::new(),
                    free_projected: Vec::new(),
                    undo: Vec::new(),
                    undo_words: 0,
                    unsat: true,
                });
            }
            clauses.push(c);
        }
    }
    let mut values = vec![0i8; n];
    let mut is_projected = projected.to_vec();
    let mut undo = Vec::new();
    let mut undo_words = 0usize;
    let mut fl_rounds = 0u32;

    for round in 0..8 {
        if !unit_propagate(
            &mut clauses,
            &mut values,
            &mut is_projected,
            &mut undo,
            &mut undo_words,
            b,
        )? {
            return Ok(Preprocessed {
                active_to_orig: Vec::new(),
                is_projected: Vec::new(),
                clauses: Vec::new(),
                free_projected: Vec::new(),
                undo: Vec::new(),
                undo_words: 0,
                unsat: true,
            });
        }
        if clauses.is_empty() {
            break;
        }
        // Deduplicate clauses cleanly.
        clauses.sort_unstable();
        clauses.dedup();

        let mut progress = false;
        match binary_scc_equivalences(
            n,
            &mut clauses,
            &mut values,
            &mut is_projected,
            false,
            &mut undo,
            &mut undo_words,
            b,
        )? {
            None => {
                return Ok(Preprocessed {
                    active_to_orig: Vec::new(),
                    is_projected: Vec::new(),
                    clauses: Vec::new(),
                    free_projected: Vec::new(),
                    undo: Vec::new(),
                    undo_words: 0,
                    unsat: true,
                });
            }
            Some(c) => progress |= c,
        }
        if progress {
            continue;
        }
        if binary_subsumption_ssr(n, &mut clauses, b)? {
            progress = true;
        }
        // When initial unit propagation simplified a large circuit, run failed-literal
        // probing BEFORE BVE so forced units simplify gate structures cleanly.
        if round == 0 && !undo.is_empty() && n >= 256 && fl_rounds < 3 {
            fl_rounds += 1;
            match failed_literal_probe(
                n,
                &mut clauses,
                &mut values,
                &mut is_projected,
                false,
                false,
                &mut undo,
                &mut undo_words,
                b,
            )? {
                None => {
                    return Ok(Preprocessed {
                        active_to_orig: Vec::new(),
                        is_projected: Vec::new(),
                        clauses: Vec::new(),
                        free_projected: Vec::new(),
                        undo: Vec::new(),
                        undo_words: 0,
                        unsat: true,
                    });
                }
                Some(true) => continue,
                Some(false) => {}
            }
        }
        if partial_bce(
            n,
            &mut clauses,
            &is_projected,
            &mut undo,
            &mut undo_words,
            b,
        )? {
            progress = true;
        }
        if peel_terminal_gates(
            n,
            &mut clauses,
            &mut values,
            &mut is_projected,
            false,
            &mut undo,
            &mut undo_words,
            b,
        )? {
            progress = true;
        }
        match hidden_bve(
            n,
            &mut clauses,
            &mut values,
            &is_projected,
            8,
            &mut undo,
            &mut undo_words,
            b,
        )? {
            None => {
                return Ok(Preprocessed {
                    active_to_orig: Vec::new(),
                    is_projected: Vec::new(),
                    clauses: Vec::new(),
                    free_projected: Vec::new(),
                    undo: Vec::new(),
                    undo_words: 0,
                    unsat: true,
                });
            }
            Some(c) => progress |= c,
        }
        if !progress && fl_rounds < 3 {
            fl_rounds += 1;
            match failed_literal_probe(
                n,
                &mut clauses,
                &mut values,
                &mut is_projected,
                false,
                false,
                &mut undo,
                &mut undo_words,
                b,
            )? {
                None => {
                    return Ok(Preprocessed {
                        active_to_orig: Vec::new(),
                        is_projected: Vec::new(),
                        clauses: Vec::new(),
                        free_projected: Vec::new(),
                        undo: Vec::new(),
                        undo_words: 0,
                        unsat: true,
                    });
                }
                Some(c) => progress |= c,
            }
        }
        if !progress {
            break;
        }
    }

    // Final UP and dedup.
    if !unit_propagate(
        &mut clauses,
        &mut values,
        &mut is_projected,
        &mut undo,
        &mut undo_words,
        b,
    )? {
        return Ok(Preprocessed {
            active_to_orig: Vec::new(),
            is_projected: Vec::new(),
            clauses: Vec::new(),
            free_projected: Vec::new(),
            undo: Vec::new(),
            undo_words: 0,
            unsat: true,
        });
    }
    clauses.sort_unstable();
    clauses.dedup();

    // Identify active variables and free projected variables.
    let mut active_mark = vec![false; n];
    for c in &clauses {
        for &l in c {
            active_mark[lit_var(l)] = true;
        }
    }
    let mut active_to_orig = Vec::new();
    let mut orig_to_active = vec![u32::MAX; n];
    let mut active_proj = Vec::new();
    let mut free_projected = Vec::new();
    for v in 0..n {
        if active_mark[v] {
            orig_to_active[v] = active_to_orig.len() as u32;
            active_to_orig.push(v);
            active_proj.push(is_projected[v]);
        } else if values[v] == 0 && is_projected[v] {
            free_projected.push(v);
        }
    }
    for c in &mut clauses {
        for l in c.iter_mut() {
            let new_v = orig_to_active[lit_var(*l)] as usize;
            *l = mk_lit(new_v, lit_pos(*l));
        }
        c.sort_unstable();
    }

    Ok(Preprocessed {
        active_to_orig,
        is_projected: active_proj,
        clauses,
        free_projected,
        undo,
        undo_words,
        unsat: false,
    })
}

/// Extract proven backbone unit literals via one persistent incremental CDCL `Sat` solver.
/// Returns `Ok(false)` on UNSAT; appends newly discovered backbone units to `clauses`.
fn extract_backbone(
    n: usize,
    clauses: &mut Vec<Vec<CLit>>,
    values: &[i8],
    is_projected: &[bool],
    work_cap: u64,
    b: &mut Budget,
) -> Res<bool> {
    if clauses.is_empty() {
        return Ok(true);
    }
    let mut active = Vec::new();
    let mut in_active = vec![false; n];
    for c in clauses.iter() {
        for &l in c {
            let v = lit_var(l);
            if values[v] == 0 && !in_active[v] {
                in_active[v] = true;
                active.push(v);
            }
        }
    }
    if active.is_empty() {
        return Ok(true);
    }
    // Order projected variables first, then hidden variables.
    active.sort_unstable_by_key(|&v| (!is_projected[v], v));
    let mut to_sat = vec![0usize; n];
    for (idx, &v) in active.iter().enumerate() {
        to_sat[v] = idx + 2;
    }
    let mut sat_clauses = Vec::with_capacity(clauses.len() + 1);
    sat_clauses.push(vec![TRUE]);
    for c in clauses.iter() {
        b.tick(1)?;
        sat_clauses.push(
            c.iter()
                .map(|&l| {
                    let s = to_sat[lit_var(l)] as Lit;
                    if lit_pos(l) { s } else { -s }
                })
                .collect(),
        );
    }
    let mut sat = Sat::new(active.len() + 1, sat_clauses);
    let stop = b
        .work
        .saturating_add(work_cap)
        .min(b.limits.max_work - (b.limits.max_work - b.work) / 4);
    let init_budget = (stop.saturating_sub(b.work) / 4).max(50_000);
    match sat.run_slice(b, init_budget)? {
        Search::Complete(Verdict::Unsat) => return Ok(false),
        Search::Pending => return Ok(true),
        Search::Complete(Verdict::Sat) => {}
        Search::Complete(Verdict::Unknown) => return Ok(true),
    }

    let witness: Vec<i8> = (0..active.len()).map(|i| sat.values[i + 2]).collect();
    let mut cand = vec![true; active.len()];
    for i in 0..active.len() {
        if !cand[i] || b.work >= stop {
            continue;
        }
        cand[i] = false;
        let lit = (i + 2) as Lit;
        let opp = if witness[i] > 0 { -lit } else { lit };
        sat.backtrack(0, b)?;
        let q = stop.saturating_sub(b.work).clamp(1, 120_000);
        match sat.run_slice_assuming(b, q, &[opp])? {
            Search::Complete(Verdict::Unsat) => {
                // Proven backbone literal!
                let pos = witness[i] > 0;
                clauses.push(vec![mk_lit(active[i], pos)]);
                // Permanently assert it in `sat` at level 0 to speed up subsequent checks.
                sat.backtrack(0, b)?;
                let unit_lit = if pos { lit } else { -lit };
                let cid = sat.clauses.len();
                sat.clauses.push(vec![unit_lit]);
                if !sat.enqueue(unit_lit, Some(cid)) {
                    return Ok(false);
                }
            }
            Search::Complete(Verdict::Sat) => {
                // Cross off every candidate whose value flipped in this witness!
                for j in (i + 1)..active.len() {
                    if cand[j] && sat.values[j + 2] != witness[j] {
                        cand[j] = false;
                    }
                }
            }
            Search::Pending | Search::Complete(Verdict::Unknown) => {}
        }
    }
    Ok(true)
}

/// Hidden-only simplification for complement counting: runs UP, binary SSR,
/// partial BCE on hidden literals, hidden-variable BVE, and CDCL backbone extraction
/// without aliasing any projected variable. Updates `values` for forced units and returns `false` on UNSAT.
pub(super) fn simplify_hidden_only(
    n: usize,
    clauses: &mut Vec<Vec<CLit>>,
    values: &mut [i8],
    is_projected: &[bool],
    b: &mut Budget,
) -> Res<bool> {
    let mut dummy_proj = is_projected.to_vec();
    let mut dummy_undo = Vec::new();
    let mut dummy_words = 0usize;
    let mut backbone_rounds = 0u32;
    let mut fl_rounds = 0u32;
    for _ in 0..12 {
        let before = clauses.len();
        if !unit_propagate(
            clauses,
            values,
            &mut dummy_proj,
            &mut dummy_undo,
            &mut dummy_words,
            b,
        )? {
            return Ok(false);
        }
        if clauses.is_empty() {
            break;
        }
        clauses.sort_unstable();
        clauses.dedup();
        let mut prog = false;
        match binary_scc_equivalences(
            n,
            clauses,
            values,
            &mut dummy_proj,
            true,
            &mut dummy_undo,
            &mut dummy_words,
            b,
        )? {
            None => return Ok(false),
            Some(c) => prog |= c,
        }
        if prog {
            dummy_undo.clear();
            dummy_words = 0;
            continue;
        }
        if binary_subsumption_ssr(n, clauses, b)? {
            prog = true;
        }
        if partial_bce(
            n,
            clauses,
            is_projected,
            &mut dummy_undo,
            &mut dummy_words,
            b,
        )? {
            prog = true;
        }
        match hidden_bve(
            n,
            clauses,
            values,
            is_projected,
            6,
            &mut dummy_undo,
            &mut dummy_words,
            b,
        )? {
            None => return Ok(false),
            Some(c) => prog |= c,
        }
        if !prog && fl_rounds < 3 && !clauses.is_empty() {
            fl_rounds += 1;
            match failed_literal_probe(
                n,
                clauses,
                values,
                &mut dummy_proj,
                true,
                false,
                &mut dummy_undo,
                &mut dummy_words,
                b,
            )? {
                None => return Ok(false),
                Some(c) => prog |= c,
            }
        }
        if !prog && backbone_rounds < 2 && !clauses.is_empty() {
            backbone_rounds += 1;
            let pre_len = clauses.len();
            if !extract_backbone(n, clauses, values, is_projected, 4_000_000, b)? {
                return Ok(false);
            }
            if clauses.len() > pre_len {
                prog = true;
            }
        }
        if !prog && clauses.len() == before {
            break;
        }
        dummy_undo.clear();
        dummy_words = 0;
    }
    if !unit_propagate(
        clauses,
        values,
        &mut dummy_proj,
        &mut dummy_undo,
        &mut dummy_words,
        b,
    )? {
        return Ok(false);
    }
    clauses.sort_unstable();
    clauses.dedup();
    Ok(true)
}

/// Determinism-preserving hidden-only simplification for all-visible complement
/// counting (`SwapComplement`): runs UP, hidden-only SCC, binary SSR, hidden-only
/// terminal gate peeling, hidden-only BVE, hidden-only failed-literal probing, and
/// CDCL backbone extraction — NEVER dropping half-gates via `partial_bce`, so every
/// remaining hidden variable stays uniquely determined by `is_projected`!
pub(super) fn simplify_deterministic_only(
    n: usize,
    clauses: &mut Vec<Vec<CLit>>,
    values: &mut [i8],
    is_projected: &[bool],
    allow_bve: bool,
    b: &mut Budget,
) -> Res<bool> {
    let mut dummy_proj = is_projected.to_vec();
    let mut dummy_undo = Vec::new();
    let mut dummy_words = 0usize;
    let mut fl_rounds = 0u32;
    let mut backbone_rounds = 0u32;
    for _ in 0..12 {
        let before = clauses.len();
        if !unit_propagate(
            clauses,
            values,
            &mut dummy_proj,
            &mut dummy_undo,
            &mut dummy_words,
            b,
        )? {
            return Ok(false);
        }
        if clauses.is_empty() {
            break;
        }
        clauses.sort_unstable();
        clauses.dedup();
        let mut prog = false;
        if peel_terminal_gates(
            n,
            clauses,
            values,
            &mut dummy_proj,
            true,
            &mut dummy_undo,
            &mut dummy_words,
            b,
        )? {
            prog = true;
        }
        match binary_scc_equivalences(
            n,
            clauses,
            values,
            &mut dummy_proj,
            true,
            &mut dummy_undo,
            &mut dummy_words,
            b,
        )? {
            None => return Ok(false),
            Some(c) => prog |= c,
        }
        if prog {
            dummy_undo.clear();
            dummy_words = 0;
            continue;
        }
        if binary_subsumption_ssr(n, clauses, b)? {
            prog = true;
        }
        if fl_rounds < 3 && !clauses.is_empty() {
            fl_rounds += 1;
            match failed_literal_probe(
                n,
                clauses,
                values,
                &mut dummy_proj,
                true,
                false,
                &mut dummy_undo,
                &mut dummy_words,
                b,
            )? {
                None => return Ok(false),
                Some(c) => prog |= c,
            }
        }
        if allow_bve && !prog && !clauses.is_empty() {
            match hidden_bve(
                n,
                clauses,
                values,
                is_projected,
                4,
                &mut dummy_undo,
                &mut dummy_words,
                b,
            )? {
                None => return Ok(false),
                Some(c) => prog |= c,
            }
        }
        if !prog && backbone_rounds < 2 && !clauses.is_empty() {
            backbone_rounds += 1;
            let pre_len = clauses.len();
            if !extract_backbone(n, clauses, values, is_projected, 4_000_000, b)? {
                return Ok(false);
            }
            if clauses.len() > pre_len {
                prog = true;
            }
        }
        if !prog && clauses.len() == before {
            break;
        }
        dummy_undo.clear();
        dummy_words = 0;
    }
    if !unit_propagate(
        clauses,
        values,
        &mut dummy_proj,
        &mut dummy_undo,
        &mut dummy_words,
        b,
    )? {
        return Ok(false);
    }
    clauses.sort_unstable();
    clauses.dedup();
    Ok(true)
}

/// Project out all non-deterministic hidden variables (`!det`) via sound UP + FL +
/// partial BCE + subsumption-aided BVE on `!det` ONLY, while preserving every
/// clause over `det` (variables proven deterministically defined by `projected`).
/// If every `!det` variable is eliminated, every surviving active variable is uniquely
/// determined by `projected`, so the returned `Preprocessed` sets `is_projected = all true`
/// (exact 1-to-1 bijection with full witness reconstruction via `undo`!).
pub(super) fn try_eliminate_nondet_hidden(
    n: usize,
    raw_clauses: &[Vec<CLit>],
    projected: &[bool],
    b: &mut Budget,
) -> Res<Option<Preprocessed>> {
    if n < 200 || raw_clauses.is_empty() || projected.iter().all(|&p| p) {
        return Ok(None);
    }
    let mut clauses = Vec::with_capacity(raw_clauses.len());
    for raw in raw_clauses {
        let mut c = raw.clone();
        b.tick(1 + c.len() as u64)?;
        if normalize_clause(&mut c) {
            if c.is_empty() {
                return Ok(Some(Preprocessed {
                    active_to_orig: Vec::new(),
                    is_projected: Vec::new(),
                    clauses: Vec::new(),
                    free_projected: Vec::new(),
                    undo: Vec::new(),
                    undo_words: 0,
                    unsat: true,
                }));
            }
            clauses.push(c);
        }
    }
    // Discover deterministic hidden variables BEFORE UP/FL (using original gate clauses).
    let det = super::complement::forward_det_vars(&clauses, projected, b)?;
    let det_hid = (0..n).filter(|&v| det[v] && !projected[v]).count();
    if det_hid < 32 {
        return Ok(None);
    }

    let mut values = vec![0i8; n];
    let mut is_proj_track = projected.to_vec();
    let mut undo = Vec::new();
    let mut undo_words = 0usize;

    // Run UP + units-only failed-literal probing (never aliasing `det` into `!det`).
    for _ in 0..4 {
        if !unit_propagate(
            &mut clauses,
            &mut values,
            &mut is_proj_track,
            &mut undo,
            &mut undo_words,
            b,
        )? {
            return Ok(Some(Preprocessed {
                active_to_orig: Vec::new(),
                is_projected: Vec::new(),
                clauses: Vec::new(),
                free_projected: Vec::new(),
                undo: Vec::new(),
                undo_words: 0,
                unsat: true,
            }));
        }
        if clauses.is_empty() {
            break;
        }
        clauses.sort_unstable();
        clauses.dedup();
        let mut dummy_p = projected.to_vec();
        match failed_literal_probe(
            n,
            &mut clauses,
            &mut values,
            &mut dummy_p,
            true,
            true,
            &mut undo,
            &mut undo_words,
            b,
        )? {
            None => {
                return Ok(Some(Preprocessed {
                    active_to_orig: Vec::new(),
                    is_projected: Vec::new(),
                    clauses: Vec::new(),
                    free_projected: Vec::new(),
                    undo: Vec::new(),
                    undo_words: 0,
                    unsat: true,
                }));
            }
            Some(false) => break,
            Some(true) => {}
        }
    }

    // Partition surviving clauses into `det_clauses` (untouched!) and `nondet_clauses`.
    let mut det_clauses = Vec::new();
    let mut nondet_clauses = Vec::new();
    for c in clauses {
        if c.iter().all(|&l| det[lit_var(l)]) {
            det_clauses.push(c);
        } else {
            nondet_clauses.push(c);
        }
    }

    if !nondet_clauses.is_empty() {
        // Count distinct `!det` variables in `nondet_clauses`.
        let mut priv_seen = vec![false; n];
        let mut priv_count = 0usize;
        for c in &nondet_clauses {
            for &l in c {
                let v = lit_var(l);
                if !det[v] && !priv_seen[v] {
                    priv_seen[v] = true;
                    priv_count += 1;
                }
            }
        }
        if priv_count > 600 {
            return Ok(None);
        }

        let subsume = |cls: &mut Vec<Vec<CLit>>, b: &mut Budget| -> Res<()> {
            cls.sort_unstable_by(|a, d| a.len().cmp(&d.len()).then_with(|| a.cmp(d)));
            cls.dedup();
            let mut kept: Vec<Vec<CLit>> = Vec::with_capacity(cls.len());
            for c in cls.drain(..) {
                b.tick(1 + kept.len().min(64) as u64)?;
                let mut is_sub = false;
                for prev in &kept {
                    if prev.len() > c.len() {
                        break;
                    }
                    let (mut i, mut j) = (0usize, 0usize);
                    while i < prev.len() && j < c.len() {
                        if prev[i] == c[j] {
                            i += 1;
                            j += 1;
                        } else if c[j] < prev[i] {
                            j += 1;
                        } else {
                            break;
                        }
                    }
                    if i == prev.len() {
                        is_sub = true;
                        break;
                    }
                }
                if !is_sub {
                    kept.push(c);
                }
            }
            *cls = kept;
            Ok(())
        };

        let stop = b.work + ((b.limits.max_work - b.work) / 10).min(4_000_000);
        let mut ok_elim = false;
        for _step in 0..600 {
            if b.work >= stop || nondet_clauses.len() > 2500 {
                break;
            }
            partial_bce(n, &mut nondet_clauses, &det, &mut undo, &mut undo_words, b)?;
            // Propagate any unit clause over `!det` inside `nondet_clauses`.
            let mut has_priv_unit = false;
            for c in &nondet_clauses {
                if c.len() == 1 && !det[lit_var(c[0])] {
                    has_priv_unit = true;
                    break;
                }
            }
            if has_priv_unit {
                let mut priv_vals = vec![0i8; n];
                let mut priv_q: Vec<CLit> = nondet_clauses
                    .iter()
                    .filter_map(|c| (c.len() == 1 && !det[lit_var(c[0])]).then_some(c[0]))
                    .collect();
                while let Some(u) = priv_q.pop() {
                    let v = lit_var(u);
                    if det[v] {
                        continue;
                    }
                    let want = if lit_pos(u) { 1i8 } else { -1i8 };
                    if priv_vals[v] != 0 {
                        if priv_vals[v] != want {
                            return Ok(Some(Preprocessed {
                                active_to_orig: Vec::new(),
                                is_projected: Vec::new(),
                                clauses: Vec::new(),
                                free_projected: Vec::new(),
                                undo: Vec::new(),
                                undo_words: 0,
                                unsat: true,
                            }));
                        }
                        continue;
                    }
                    priv_vals[v] = want;
                    values[v] = want;
                    undo.push(UndoStep::Unit(v as u32, want > 0));
                    undo_words += 1;
                    let mut keep = 0;
                    for i in 0..nondet_clauses.len() {
                        let mut sat = false;
                        let mut w = 0;
                        for j in 0..nondet_clauses[i].len() {
                            let l = nondet_clauses[i][j];
                            let lv = priv_vals[lit_var(l)] * if lit_pos(l) { 1 } else { -1 };
                            if lv > 0 {
                                sat = true;
                                break;
                            }
                            if lv == 0 {
                                nondet_clauses[i][w] = l;
                                w += 1;
                            }
                        }
                        if sat {
                            continue;
                        }
                        nondet_clauses[i].truncate(w);
                        if w == 0 {
                            return Ok(Some(Preprocessed {
                                active_to_orig: Vec::new(),
                                is_projected: Vec::new(),
                                clauses: Vec::new(),
                                free_projected: Vec::new(),
                                undo: Vec::new(),
                                undo_words: 0,
                                unsat: true,
                            }));
                        }
                        if w == 1 && !det[lit_var(nondet_clauses[i][0])] {
                            priv_q.push(nondet_clauses[i][0]);
                            continue;
                        }
                        nondet_clauses.swap(keep, i);
                        keep += 1;
                    }
                    nondet_clauses.truncate(keep);
                }
                continue;
            }

            // Pick `!det` variable with minimum `pos_count * neg_count`.
            let mut pos_cnt = vec![0usize; n];
            let mut neg_cnt = vec![0usize; n];
            let mut priv_vars = Vec::new();
            for c in &nondet_clauses {
                for &l in c {
                    let v = lit_var(l);
                    if !det[v] {
                        if pos_cnt[v] == 0 && neg_cnt[v] == 0 {
                            priv_vars.push(v);
                        }
                        if lit_pos(l) {
                            pos_cnt[v] += 1;
                        } else {
                            neg_cnt[v] += 1;
                        }
                    }
                }
            }
            if priv_vars.is_empty() {
                ok_elim = true;
                break;
            }
            let v = *priv_vars
                .iter()
                .min_by_key(|&&x| {
                    (
                        pos_cnt[x].saturating_mul(neg_cnt[x]),
                        pos_cnt[x] + neg_cnt[x],
                        x,
                    )
                })
                .unwrap();
            if pos_cnt[v].saturating_mul(neg_cnt[v]) > 2048 {
                break;
            }
            let pos_lit = mk_lit(v, true);
            let neg_lit = mk_lit(v, false);
            let mut p_ids = Vec::with_capacity(pos_cnt[v]);
            let mut n_ids = Vec::with_capacity(neg_cnt[v]);
            for (cid, c) in nondet_clauses.iter().enumerate() {
                if c.binary_search(&pos_lit).is_ok() {
                    p_ids.push(cid);
                } else if c.binary_search(&neg_lit).is_ok() {
                    n_ids.push(cid);
                }
            }
            if p_ids.is_empty() || n_ids.is_empty() {
                let assign_true = !p_ids.is_empty();
                values[v] = if assign_true { 1 } else { -1 };
                undo.push(UndoStep::Unit(v as u32, assign_true));
                undo_words += 1;
                let mut dead = vec![false; nondet_clauses.len()];
                for id in p_ids.into_iter().chain(n_ids) {
                    dead[id] = true;
                }
                let mut keep = 0;
                for (i, &is_dead) in dead.iter().enumerate().take(nondet_clauses.len()) {
                    if !is_dead {
                        nondet_clauses.swap(keep, i);
                        keep += 1;
                    }
                }
                nondet_clauses.truncate(keep);
                continue;
            }
            let mut added = Vec::new();
            let mut aborted = false;
            for &pi in &p_ids {
                let cp = &nondet_clauses[pi];
                for &ni in &n_ids {
                    let cn = &nondet_clauses[ni];
                    b.tick(1 + (cp.len() + cn.len()) as u64)?;
                    let mut res = Vec::with_capacity(cp.len() + cn.len() - 2);
                    let (mut a, mut c) = (0usize, 0usize);
                    let mut taut = false;
                    while a < cp.len() || c < cn.len() {
                        if a < cp.len() && cp[a] == pos_lit {
                            a += 1;
                            continue;
                        }
                        if c < cn.len() && cn[c] == neg_lit {
                            c += 1;
                            continue;
                        }
                        let next_l = if a == cp.len() {
                            let l = cn[c];
                            c += 1;
                            l
                        } else if c == cn.len() {
                            let l = cp[a];
                            a += 1;
                            l
                        } else {
                            let la = cp[a];
                            let lc = cn[c];
                            if la == lc {
                                a += 1;
                                c += 1;
                                la
                            } else if (la ^ lc) == 1 {
                                taut = true;
                                break;
                            } else if la < lc {
                                a += 1;
                                la
                            } else {
                                c += 1;
                                lc
                            }
                        };
                        res.push(next_l);
                    }
                    if taut {
                        continue;
                    }
                    if res.is_empty() {
                        return Ok(Some(Preprocessed {
                            active_to_orig: Vec::new(),
                            is_projected: Vec::new(),
                            clauses: Vec::new(),
                            free_projected: Vec::new(),
                            undo: Vec::new(),
                            undo_words: 0,
                            unsat: true,
                        }));
                    }
                    if res.len() > 16 {
                        aborted = true;
                        break;
                    }
                    added.push(res);
                }
                if aborted {
                    break;
                }
            }
            if aborted {
                break;
            }
            let pos_clauses: Vec<Box<[CLit]>> = p_ids
                .iter()
                .map(|&pi| {
                    nondet_clauses[pi]
                        .iter()
                        .copied()
                        .filter(|&l| l != pos_lit)
                        .collect::<Vec<_>>()
                        .into_boxed_slice()
                })
                .collect();
            let step = UndoStep::BveDef {
                var: v as u32,
                pos_clauses,
            };
            undo_words += step.words();
            if undo_words > b.limits.max_clauses {
                return Ok(None);
            }
            undo.push(step);
            values[v] = 2;
            let mut dead = vec![false; nondet_clauses.len()];
            for id in p_ids.into_iter().chain(n_ids) {
                dead[id] = true;
            }
            let mut keep = 0;
            for (i, &is_dead) in dead.iter().enumerate().take(nondet_clauses.len()) {
                if !is_dead {
                    nondet_clauses.swap(keep, i);
                    keep += 1;
                }
            }
            nondet_clauses.truncate(keep);
            nondet_clauses.extend(added);
            subsume(&mut nondet_clauses, b)?;
        }
        if !ok_elim {
            return Ok(None);
        }
    }

    // Merge `det_clauses` + projected `nondet_clauses` (every literal is in `det`!),
    // run final UP, peel dead deterministic terminal gates, extract CDCL backbone
    // on large remaining circuits (which collapses forced cones cleanly), dedup,
    // and compact onto all-visible active vars!
    let mut final_clauses = det_clauses;
    final_clauses.extend(nondet_clauses);
    for bb_round in 0..3 {
        if !unit_propagate(
            &mut final_clauses,
            &mut values,
            &mut is_proj_track,
            &mut undo,
            &mut undo_words,
            b,
        )? {
            return Ok(Some(Preprocessed {
                active_to_orig: Vec::new(),
                is_projected: Vec::new(),
                clauses: Vec::new(),
                free_projected: Vec::new(),
                undo: Vec::new(),
                undo_words: 0,
                unsat: true,
            }));
        }
        let _ = peel_terminal_gates(
            n,
            &mut final_clauses,
            &mut values,
            &mut is_proj_track,
            true,
            &mut undo,
            &mut undo_words,
            b,
        )?;
        final_clauses.sort_unstable();
        final_clauses.dedup();
        if bb_round >= 2 || final_clauses.len() < 150 {
            break;
        }
        let pre_len = final_clauses.len();
        if !extract_backbone(n, &mut final_clauses, &values, projected, 4_000_000, b)? {
            return Ok(Some(Preprocessed {
                active_to_orig: Vec::new(),
                is_projected: Vec::new(),
                clauses: Vec::new(),
                free_projected: Vec::new(),
                undo: Vec::new(),
                undo_words: 0,
                unsat: true,
            }));
        }
        if final_clauses.len() == pre_len {
            break;
        }
    }

    let mut active_mark = vec![false; n];
    for c in &final_clauses {
        for &l in c {
            active_mark[lit_var(l)] = true;
        }
    }
    let mut active_to_orig = Vec::new();
    let mut orig_to_active = vec![u32::MAX; n];
    let mut free_projected = Vec::new();
    for v in 0..n {
        if active_mark[v] {
            orig_to_active[v] = active_to_orig.len() as u32;
            active_to_orig.push(v);
        } else if values[v] == 0 && projected[v] {
            free_projected.push(v);
        }
    }
    for c in &mut final_clauses {
        for l in c.iter_mut() {
            let new_v = orig_to_active[lit_var(*l)] as usize;
            *l = mk_lit(new_v, lit_pos(*l));
        }
        c.sort_unstable();
    }
    let active_proj = vec![true; active_to_orig.len()];
    Ok(Some(Preprocessed {
        active_to_orig,
        is_projected: active_proj,
        clauses: final_clauses,
        free_projected,
        undo,
        undo_words,
        unsat: false,
    }))
}
