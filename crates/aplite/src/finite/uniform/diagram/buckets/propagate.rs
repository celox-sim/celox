//! Propagate forced hidden bits as functions of the projected inputs.
//! A successful pass solves every clause, including any that are not
//! part of a gate definition.
use super::*;

impl Buckets {
    pub(super) fn propagate(
        formula: &Term,
        names: &[&str],
        projected: usize,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        let Some(rows) = dpll::factors(formula, names, b)? else {
            return Ok(None);
        };
        let size = names.len();
        let mut builder = Builder::new(size);
        let mut order = (0..size).collect::<Vec<_>>();
        // Store the condition for false to match reverse witness replay.
        // The last root is the constraint on projected assignments.
        let mut roots = vec![None; size + 1];
        roots[size] = Some(YES);
        for (level, &x) in order.iter().enumerate().take(projected) {
            roots[x] = Some(builder.branch(level, YES, NO, b)?);
        }
        let mut retired = vec![false; size];
        // Eliminate dead hidden variables whose every clause pair resolves
        // tautologically (pure hidden literals and unreferenced output gates).
        // `fallback_rows` retains all original clauses for exact witness replay.
        let mut pending = rows.iter().collect::<Vec<_>>();
        {
            let m = pending.len();
            let mut alive = vec![true; m];
            let mut occ_pos = vec![Vec::<usize>::new(); size];
            let mut occ_neg = vec![Vec::<usize>::new(); size];
            for (ci, row) in pending.iter().enumerate() {
                b.tick(1 + row.len() as u64)?;
                for &(x, pos) in *row {
                    if x >= projected {
                        if pos {
                            occ_pos[x].push(ci);
                        } else {
                            occ_neg[x].push(ci);
                        }
                    }
                }
            }
            let mut queue: Vec<usize> = (projected..size).collect();
            let mut in_q = vec![true; size];
            while let Some(v) = queue.pop() {
                in_q[v] = false;
                b.tick(1)?;
                occ_pos[v].retain(|&ci| alive[ci]);
                occ_neg[v].retain(|&ci| alive[ci]);
                let ps = &occ_pos[v];
                let ns = &occ_neg[v];
                if ps.is_empty() || ns.is_empty() {
                    continue;
                }
                let mut dead = false;
                if ps.len().saturating_mul(ns.len()) <= 64 {
                    dead = true;
                    'pairs: for &pi in ps {
                        let rp = pending[pi];
                        for &ni in ns {
                            let rn = pending[ni];
                            b.tick(1)?;
                            let taut = rp.iter().any(|&(vx, vp)| {
                                vx != v && rn.iter().any(|&(wx, wp)| wx == vx && wp != vp)
                            });
                            if !taut {
                                dead = false;
                                break 'pairs;
                            }
                        }
                    }
                }
                if dead {
                    retired[v] = true;
                    let mut touched = Vec::new();
                    for &ci in ps.iter().chain(ns.iter()) {
                        if alive[ci] {
                            alive[ci] = false;
                            for &(u, _) in pending[ci] {
                                if u >= projected && u != v && !in_q[u] {
                                    in_q[u] = true;
                                    touched.push(u);
                                }
                            }
                        }
                    }
                    queue.extend(touched);
                }
            }
            pending = pending
                .into_iter()
                .enumerate()
                .filter_map(|(ci, row)| alive[ci].then_some(row))
                .collect();
        }
        // Collect temporary functions before sifting. Double the next
        // threshold with the live size to bound passes on growing circuits.
        let limit = b.limits.max_terms;
        let mut sift_at = 2000usize;
        while !pending.is_empty() {
            b.tick(size as u64)?;
            let mut next = Vec::new();
            let mut allowed = vec![[YES; 2]; size];
            let mut waiting = Vec::new();
            let mut mid_collect_at = limit / 2;
            let mut sifts_left = 3usize;
            let mut ready = Vec::new();
            'row: for row in pending {
                b.tick(1 + row.len() as u64)?;
                let mut missing = None;
                let mut max_root = 0usize;
                for &(x, pos) in row {
                    if let Some(id) = roots[x] {
                        max_root = max_root.max(id);
                    } else if missing.replace((x, pos)).is_some() {
                        next.push(row);
                        continue 'row;
                    }
                }
                ready.push((row.len(), max_root, missing, row));
            }
            ready.sort_unstable_by_key(|&(len, mr, _, _)| (len, mr));
            for (_, _, missing, row) in ready {
                if builder.unique.len() >= mid_collect_at {
                    collect_with_allowed(&mut builder, &mut roots, &mut allowed, b)?;
                    mid_collect_at = (limit / 2).max(builder.unique.len() + limit / 8);
                }
                let residual = known_literals_gc(
                    &mut builder,
                    &mut roots,
                    &mut allowed,
                    &mut order[..projected],
                    row,
                    &mut sifts_left,
                    b,
                )?;
                if residual == YES {
                    continue;
                }
                if let Some((x, pos)) = missing {
                    // Only the value falsifying this literal requires the
                    // disjunction of the other terms to hold.
                    let side_idx = usize::from(!pos);
                    let cur = allowed[x][side_idx];
                    let res = ite_with_allowed(
                        &mut builder,
                        [cur, residual, NO],
                        &mut roots,
                        &mut allowed,
                        &mut order[..projected],
                        &mut sifts_left,
                        b,
                    )?;
                    allowed[x][side_idx] = res;
                    waiting.push((x, row));
                } else {
                    let cur_top = roots[size].unwrap();
                    let res = ite_with_allowed(
                        &mut builder,
                        [cur_top, residual, NO],
                        &mut roots,
                        &mut allowed,
                        &mut order[..projected],
                        &mut sifts_left,
                        b,
                    )?;
                    roots[size] = Some(res);
                }
            }
            let mut progress = false;
            let mut forced = Vec::new();
            for x in projected..size {
                let [low, high] = allowed[x];
                if retired[x] || (low == YES && high == YES) {
                    continue;
                }
                if builder.unique.len() >= mid_collect_at {
                    collect_with_allowed(&mut builder, &mut roots, &mut allowed, b)?;
                    mid_collect_at = (limit / 2).max(builder.unique.len() + limit / 8);
                }
                // Disjoint cofactors prove at most one value works. The
                // union excludes inputs on which neither choice works.
                let [low, high] = allowed[x];
                if ite_with_allowed(
                    &mut builder,
                    [low, high, NO],
                    &mut roots,
                    &mut allowed,
                    &mut order[..projected],
                    &mut sifts_left,
                    b,
                )? == NO
                {
                    let [low, _] = allowed[x];
                    roots[x] = Some(low);
                    forced.push(x);
                    progress = true;
                }
            }
            next.extend(
                waiting
                    .into_iter()
                    .filter_map(|(x, row)| roots[x].is_none().then_some(row)),
            );
            if progress {
                // Retire dead hidden roots and unforced `allowed` entries BEFORE
                // building `valid = low | high` and conjoining into `roots[size]`.
                let mut is_forced = vec![false; size];
                for &x in &forced {
                    is_forced[x] = true;
                }
                for (x, pair) in allowed.iter_mut().enumerate().take(size) {
                    if !is_forced[x] {
                        *pair = [YES, YES];
                    }
                }
                let mut used = vec![false; size];
                for row in &next {
                    b.tick(1 + row.len() as u64)?;
                    for &(x, _) in *row {
                        used[x] = true;
                    }
                }
                for x in projected..size {
                    if roots[x].is_some() && !used[x] {
                        roots[x] = None;
                        retired[x] = true;
                    }
                }
                for x in forced {
                    let [low, high] = allowed[x];
                    let valid = ite_with_allowed(
                        &mut builder,
                        [low, YES, high],
                        &mut roots,
                        &mut allowed,
                        &mut order[..projected],
                        &mut sifts_left,
                        b,
                    )?;
                    let cur_top = roots[size].unwrap();
                    let new_top = ite_with_allowed(
                        &mut builder,
                        [cur_top, valid, NO],
                        &mut roots,
                        &mut allowed,
                        &mut order[..projected],
                        &mut sifts_left,
                        b,
                    )?;
                    roots[size] = Some(new_top);
                    allowed[x] = [YES, YES];
                }
            }
            // Remaining ambiguity must go to a complete solver. Only
            // unconstrained hidden bits may keep the default false value.
            if !progress
                && !next.is_empty()
                && !propagate_pairs(
                    &mut builder,
                    &mut roots,
                    &mut allowed,
                    &retired,
                    &mut order[..projected],
                    &next,
                    b,
                )?
            {
                return Ok(None);
            }
            pending = next;
            // Retire hidden gates no longer referenced by any pending clause so
            // GC frees dead intermediate circuit BDDs immediately.
            if !pending.is_empty() && !progress {
                let mut used = vec![false; size];
                for row in &pending {
                    b.tick(1 + row.len() as u64)?;
                    for &(x, _) in *row {
                        used[x] = true;
                    }
                }
                for x in projected..size {
                    if roots[x].is_some() && !used[x] {
                        roots[x] = None;
                        retired[x] = true;
                    }
                }
            }
            let collect_at = (limit / 2).min(sift_at);
            if builder.unique.len() >= collect_at && !pending.is_empty() {
                builder.collect(&mut roots, b)?;
                let live = builder.unique.len();
                let max_sift_at = limit / 5;
                if live >= sift_at && live <= (limit * 3) / 4 {
                    sift::reorder(&mut builder, &mut roots, &mut order[..projected], b)?;
                    sift_at = ((builder.unique.len().max(1000) * 5) / 2).min(max_sift_at);
                }
                sift_at = sift_at.max(builder.unique.len() + 1000).min(max_sift_at);
            }
        }
        let root = roots.pop().unwrap().unwrap();
        let graph = Graph::compact(&builder.nodes, root, &(0..size).collect::<Vec<_>>(), b)?;
        let diagram = Diagram::counted(graph, None, projected, b)?;
        let mut inv = vec![0usize; size];
        for (pos, &orig) in order.iter().enumerate() {
            inv[orig] = pos;
        }
        let fallback_rows: Vec<dpll::Literals> = rows
            .into_iter()
            .map(|row| row.into_iter().map(|(x, pos)| (inv[x], pos)).collect())
            .collect();
        let result = Self {
            replay: replay::Replay::new(formula, b)?,
            names: order.into_iter().map(|i| names[i].to_string()).collect(),
            projected,
            diagram,
            nodes: builder.nodes[..2].to_vec(),
            choices: Vec::new(),
            fallback_rows,
        };
        let (st_nodes, st_words) = result.storage();
        Ok((st_nodes <= b.limits.max_terms && st_words <= b.limits.max_clauses).then_some(result))
    }
}

fn collect_with_allowed(
    builder: &mut Builder,
    roots: &mut [Option<usize>],
    allowed: &mut [[usize; 2]],
    b: &mut Budget,
) -> Res<()> {
    let rlen = roots.len();
    let mut all = Vec::with_capacity(rlen + 2 * allowed.len());
    all.extend_from_slice(roots);
    for &[lo, hi] in allowed.iter() {
        all.push(Some(lo));
        all.push(Some(hi));
    }
    builder.collect(&mut all, b)?;
    roots.copy_from_slice(&all[..rlen]);
    for (i, pair) in allowed.iter_mut().enumerate() {
        pair[0] = all[rlen + 2 * i].unwrap();
        pair[1] = all[rlen + 2 * i + 1].unwrap();
    }
    Ok(())
}

fn collect_pairs_state(
    builder: &mut Builder,
    roots: &mut [Option<usize>],
    allowed: &mut [[usize; 2]],
    b: &mut Budget,
) -> Res<()> {
    collect_with_allowed(builder, roots, allowed, b)
}

/// Complete hidden witness bits deterministically from the original CNF clauses
/// once all projected bits `bits[..projected]` have been unranked.
pub(super) fn complete_witness_rows(
    size: usize,
    projected: usize,
    rows: &[dpll::Literals],
    bits: &mut [bool],
) {
    let mut vals = vec![0i8; size];
    let mut queue = Vec::with_capacity(size);
    for (v, &bit) in bits.iter().enumerate().take(projected) {
        vals[v] = if bit { 1 } else { -1 };
        queue.push(v);
    }
    let mut occ = vec![Vec::<usize>::new(); size];
    for (ci, row) in rows.iter().enumerate() {
        for &(x, _) in row {
            occ[x].push(ci);
        }
    }
    let mut sat = vec![false; rows.len()];
    for (ci, row) in rows.iter().enumerate() {
        let mut un = 0usize;
        let mut last = None;
        for &(x, pos) in row {
            let lv = vals[x] * if pos { 1 } else { -1 };
            if lv > 0 {
                sat[ci] = true;
                break;
            }
            if lv == 0 {
                un += 1;
                last = Some((x, pos));
            }
        }
        if !sat[ci]
            && un == 1
            && let Some((x, pos)) = last
            && vals[x] == 0
        {
            vals[x] = if pos { 1 } else { -1 };
            queue.push(x);
        }
    }
    let mut qhead = projected;
    while qhead < queue.len() {
        let u = queue[qhead];
        qhead += 1;
        for &ci in &occ[u] {
            if sat[ci] {
                continue;
            }
            let row = &rows[ci];
            let mut now_sat = false;
            let mut un = 0usize;
            let mut last = None;
            for &(x, pos) in row {
                let lv = vals[x] * if pos { 1 } else { -1 };
                if lv > 0 {
                    now_sat = true;
                    break;
                }
                if lv == 0 {
                    un += 1;
                    last = Some((x, pos));
                }
            }
            if now_sat {
                sat[ci] = true;
            } else if un == 1
                && let Some((x, pos)) = last
                && vals[x] == 0
            {
                vals[x] = if pos { 1 } else { -1 };
                queue.push(x);
            }
        }
    }
    let mut unresolved = Vec::new();
    for (ci, row) in rows.iter().enumerate() {
        if sat[ci] {
            continue;
        }
        let mut is_sat = false;
        let mut rem = Vec::new();
        for &(x, pos) in row {
            let lv = vals[x] * if pos { 1 } else { -1 };
            if lv > 0 {
                is_sat = true;
                break;
            }
            if lv == 0 {
                rem.push((x, pos));
            }
        }
        if !is_sat && !rem.is_empty() {
            unresolved.push(rem);
        }
    }
    if !unresolved.is_empty() {
        let mut rem_vars = Vec::new();
        let mut map = vec![0usize; size];
        for row in &unresolved {
            for &(x, _) in row {
                if map[x] == 0 {
                    rem_vars.push(x);
                    map[x] = rem_vars.len() + 1;
                }
            }
        }
        let mut sat_clauses = Vec::with_capacity(unresolved.len() + 1);
        sat_clauses.push(vec![TRUE]);
        for row in unresolved {
            sat_clauses.push(
                row.into_iter()
                    .map(|(x, pos)| {
                        let lit = map[x] as Lit;
                        if pos { lit } else { -lit }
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
            .expect("witness CDCL failed");
        debug_assert_eq!(verdict, Search::Complete(Verdict::Sat));
        for (i, &orig) in rem_vars.iter().enumerate() {
            vals[orig] = if solver.values[i + 2] > 0 { 1 } else { -1 };
        }
    }
    for (v, bit) in bits.iter_mut().enumerate().skip(projected) {
        *bit = vals[v] > 0;
    }
}

fn ite_with_allowed(
    builder: &mut Builder,
    args: Ite,
    roots: &mut [Option<usize>],
    allowed: &mut [[usize; 2]],
    order_proj: &mut [usize],
    sifts_left: &mut usize,
    b: &mut Budget,
) -> Res<usize> {
    match builder.ite(args, b) {
        Ok(id) => Ok(id),
        Err(e) if e == NODE_LIMIT => {
            let rlen = roots.len();
            let alen = 2 * allowed.len();
            let mut all = Vec::with_capacity(rlen + alen + 3);
            all.extend_from_slice(roots);
            for &[lo, hi] in allowed.iter() {
                all.push(Some(lo));
                all.push(Some(hi));
            }
            all.push(Some(args[0]));
            all.push(Some(args[1]));
            all.push(Some(args[2]));
            builder.collect(&mut all, b)?;
            let live = builder.unique.len();
            if *sifts_left > 0 && live <= (b.limits.max_terms * 9) / 10 {
                *sifts_left -= 1;
                sift::reorder(builder, &mut all, order_proj, b)?;
            }
            roots.copy_from_slice(&all[..rlen]);
            for (i, pair) in allowed.iter_mut().enumerate() {
                pair[0] = all[rlen + 2 * i].unwrap();
                pair[1] = all[rlen + 2 * i + 1].unwrap();
            }
            let remapped = [
                all[rlen + alen].unwrap(),
                all[rlen + alen + 1].unwrap(),
                all[rlen + alen + 2].unwrap(),
            ];
            builder.ite(remapped, b)
        }
        Err(e) => Err(e),
    }
}

fn known_literals_gc(
    builder: &mut Builder,
    roots: &mut [Option<usize>],
    allowed: &mut [[usize; 2]],
    order_proj: &mut [usize],
    row: &dpll::Literals,
    sifts_left: &mut usize,
    b: &mut Budget,
) -> Res<usize> {
    let mut residual = NO;
    for &(x, pos) in row {
        if let Some(id) = roots[x] {
            let args = if pos {
                [id, residual, YES]
            } else {
                [id, YES, residual]
            };
            residual = ite_with_allowed(builder, args, roots, allowed, order_proj, sifts_left, b)?;
        }
    }
    Ok(residual)
}

#[allow(clippy::too_many_arguments)]
fn ite_with_pairs(
    builder: &mut Builder,
    args: Ite,
    roots: &mut [Option<usize>],
    allowed: &mut [[usize; 2]],
    old: &mut [[usize; 2]],
    order_proj: &mut [usize],
    sifted_mid: &mut bool,
    b: &mut Budget,
) -> Res<usize> {
    match builder.ite(args, b) {
        Ok(id) => Ok(id),
        Err(e) if e == NODE_LIMIT => {
            let rlen = roots.len();
            let alen = 2 * allowed.len();
            let olen = 2 * old.len();
            let mut all = Vec::with_capacity(rlen + alen + olen + 3);
            all.extend_from_slice(roots);
            for &[lo, hi] in allowed.iter() {
                all.push(Some(lo));
                all.push(Some(hi));
            }
            for &[lo, hi] in old.iter() {
                all.push(Some(lo));
                all.push(Some(hi));
            }
            all.push(Some(args[0]));
            all.push(Some(args[1]));
            all.push(Some(args[2]));
            builder.collect(&mut all, b)?;
            let live = builder.unique.len();
            if !*sifted_mid && live <= (b.limits.max_terms * 9) / 10 {
                *sifted_mid = true;
                sift::reorder(builder, &mut all, order_proj, b)?;
            }
            roots.copy_from_slice(&all[..rlen]);
            for (i, pair) in allowed.iter_mut().enumerate() {
                pair[0] = all[rlen + 2 * i].unwrap();
                pair[1] = all[rlen + 2 * i + 1].unwrap();
            }
            for (i, pair) in old.iter_mut().enumerate() {
                pair[0] = all[rlen + alen + 2 * i].unwrap();
                pair[1] = all[rlen + alen + 2 * i + 1].unwrap();
            }
            let base = rlen + alen + olen;
            let remapped = [
                all[base].unwrap(),
                all[base + 1].unwrap(),
                all[base + 2].unwrap(),
            ];
            builder.ite(remapped, b)
        }
        Err(e) => Err(e),
    }
}

// For a clause (r OR x OR y), setting x false requires r or
// permission to set y true. These are necessary conditions. Keep the
// original rows to check them again after assigning any forced bits.
#[allow(clippy::too_many_arguments)]
fn propagate_pairs(
    builder: &mut Builder,
    roots: &mut [Option<usize>],
    allowed: &mut [[usize; 2]],
    retired: &[bool],
    order_proj: &mut [usize],
    rows: &[&dpll::Literals],
    b: &mut Budget,
) -> Res<bool> {
    // Store raw clause references instead of pre-building and pinning every
    // residual BDD upfront; residuals are computed lazily only when `req != YES`.
    let mut pairs = Vec::new();
    let mut sifted_mid = false;
    for &row in rows {
        b.tick(1 + row.len() as u64)?;
        let mut unknown = row.iter().copied().filter(|&(x, _)| roots[x].is_none());
        let (Some(x), Some(y), None) = (unknown.next(), unknown.next(), unknown.next()) else {
            continue;
        };
        let max_root = row
            .iter()
            .filter_map(|&(vx, _)| roots[vx])
            .max()
            .unwrap_or(0);
        pairs.push((max_root, x, y, row));
    }
    // Prefer smaller root IDs, which precede their parents in the DAG.
    pairs.sort_by_key(|&(mr, _, _, _)| mr);
    // Partition `pairs` into connected components over unknown hidden variables and
    // process the smallest clusters first. Return immediately as soon as any hidden
    // bit becomes uniquely forced so dead gates retire before touching larger pairs.
    let mut pair_adj = HashMap::<usize, Vec<usize>>::new();
    for (pi, &(_, (x, _), (y, _), _)) in pairs.iter().enumerate() {
        pair_adj.entry(x).or_default().push(pi);
        pair_adj.entry(y).or_default().push(pi);
    }
    let mut visited_pair = vec![false; pairs.len()];
    let mut pair_groups = Vec::<Vec<usize>>::new();
    for start in 0..pairs.len() {
        if visited_pair[start] {
            continue;
        }
        visited_pair[start] = true;
        let mut group = vec![start];
        let mut qi = 0usize;
        while qi < group.len() {
            let pi = group[qi];
            qi += 1;
            let (_, (x, _), (y, _), _) = pairs[pi];
            for v in [x, y] {
                if let Some(inc) = pair_adj.get(&v) {
                    for &np in inc {
                        if !visited_pair[np] {
                            visited_pair[np] = true;
                            group.push(np);
                        }
                    }
                }
            }
        }
        group.sort_unstable();
        pair_groups.push(group);
    }
    pair_groups.sort_unstable_by_key(Vec::len);

    let limit = b.limits.max_terms;
    let mut collect_at = limit / 2;
    for group in pair_groups {
        loop {
            if builder.unique.len() >= collect_at {
                collect_pairs_state(builder, roots, allowed, b)?;
                collect_at = (limit / 2).max(builder.unique.len() + limit / 8);
            }
            // Use one snapshot per pass. Chaining updates in clause order
            // can build enormous functions before discovering a forced bit.
            b.tick((group.len() + allowed.len()) as u64)?;
            let mut old = allowed.to_vec();
            let mut changed = false;
            for &pi in &group {
                let (_, left, right, row) = pairs[pi];
                for ((x, pos), (y, sign)) in [(left, right), (right, left)] {
                    let req = old[y][usize::from(sign)];
                    if req == YES {
                        continue;
                    }
                    let mut residual = NO;
                    for &(vx, p2) in row {
                        if let Some(id2) = roots[vx] {
                            let args = if p2 {
                                [id2, residual, YES]
                            } else {
                                [id2, YES, residual]
                            };
                            residual = ite_with_pairs(
                                builder,
                                args,
                                roots,
                                allowed,
                                &mut old,
                                order_proj,
                                &mut sifted_mid,
                                b,
                            )?;
                            if residual == YES {
                                break;
                            }
                        }
                    }
                    if residual == YES {
                        continue;
                    }
                    let req_now = old[y][usize::from(sign)];
                    let needed = ite_with_pairs(
                        builder,
                        [residual, YES, req_now],
                        roots,
                        allowed,
                        &mut old,
                        order_proj,
                        &mut sifted_mid,
                        b,
                    )?;
                    let side_idx = usize::from(!pos);
                    let cur = allowed[x][side_idx];
                    let id = ite_with_pairs(
                        builder,
                        [cur, needed, NO],
                        roots,
                        allowed,
                        &mut old,
                        order_proj,
                        &mut sifted_mid,
                        b,
                    )?;
                    let cur_after = allowed[x][side_idx];
                    if id != cur_after {
                        changed = true;
                        allowed[x][side_idx] = id;
                        let [low, high] = allowed[x];
                        if !retired[x]
                            && roots[x].is_none()
                            && low != YES
                            && high != YES
                            && ite_with_pairs(
                                builder,
                                [low, high, NO],
                                roots,
                                allowed,
                                &mut old,
                                order_proj,
                                &mut sifted_mid,
                                b,
                            )? == NO
                        {
                            roots[x] = Some(allowed[x][0]);
                            return Ok(true);
                        }
                    }
                }
            }
            if !changed {
                break;
            }
            let mut progress = false;
            for x in 0..allowed.len() {
                if !retired[x] && roots[x].is_none() {
                    let [low, high] = allowed[x];
                    if (low != YES || high != YES)
                        && ite_with_pairs(
                            builder,
                            [low, high, NO],
                            roots,
                            allowed,
                            &mut old,
                            order_proj,
                            &mut sifted_mid,
                            b,
                        )? == NO
                    {
                        roots[x] = Some(allowed[x][0]);
                        progress = true;
                    }
                }
            }
            if progress {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{and, node, not, var};

    #[test]
    fn implications_force_hidden_pairs_but_do_not_hide_conflicts() {
        let names = ["a", "b", "x", "y"];
        let [a, d, x, y] = names.map(|s| var(s.into(), Sort::Bool));
        let or = |p, q| node(Sort::Bool, "or", vec![p, q]);
        let mut b = Budget {
            limits: Limits::default(),
            work: 0,
            time_check_in: 0,
            start: Instant::now(),
        };
        // a => x => y => a. Each one-bit condition alone leaves
        // its hidden bit undetermined for one polarity of a.
        let chain = [
            or(not(a.clone()), x.clone()),
            or(not(x.clone()), y.clone()),
            or(not(y.clone()), a.clone()),
        ]
        .into_iter()
        .reduce(and)
        .unwrap();
        let plan = Buckets::propagate(&chain, &names, 2, &mut b)
            .unwrap()
            .unwrap();
        assert_eq!(plan.count(), &4u8.into());
        for rank in 0..4u8 {
            let m = plan.unrank(&rank.into());
            assert_eq!(m["x"], m["a"]);
            assert_eq!(m["y"], m["a"]);
        }
        // Neither x nor y can satisfy the extra row if a is true
        // and b is false. It must survive even if a bit was forced.
        let formula = and(chain, or(d, or(not(x), not(y))));
        let plan = Buckets::propagate(&formula, &names, 2, &mut b)
            .unwrap()
            .unwrap();
        assert_eq!(plan.count(), &3u8.into());
        let mut seen = HashSet::new();
        for rank in 0..3u8 {
            let m = plan.unrank(&rank.into());
            assert_eq!(m["x"], m["a"]);
            assert_eq!(m["y"], m["a"]);
            let pair = (m["a"] == Scalar::Bool(true), m["b"] == Scalar::Bool(true));
            assert_ne!(pair, (true, false));
            assert!(seen.insert(pair));
        }
    }

    #[test]
    fn propagate_forced_bits_only_and_check_every_constraint() {
        let mut b = Budget {
            limits: Limits::default(),
            work: 0,
            time_check_in: 0,
            start: Instant::now(),
        };
        let names = ["a", "b", "g", "h"];
        let [a, d, g, h] = names.map(|s| var(s.into(), Sort::Bool));
        let or = |x, y| node(Sort::Bool, "or", vec![x, y]);
        // a implies h. If a is false either h works and a later clause
        // could require the other choice, so abandon the partial plan.
        let implication = or(not(a.clone()), h.clone());
        assert!(
            Buckets::propagate(&implication, &names, 2, &mut b)
                .unwrap()
                .is_none()
        );
        // h = a, g = !h. Also require (b or h) and (a or !b).
        // Only (1,0) and (1,1) survive.
        let f = [
            implication,
            or(a.clone(), not(h.clone())),
            or(g.clone(), h.clone()),
            or(not(g), not(h.clone())),
            or(d.clone(), h),
            or(a, not(d)),
        ]
        .into_iter()
        .reduce(and)
        .unwrap();
        let plan = Buckets::propagate(&f, &names, 2, &mut b).unwrap().unwrap();
        assert_eq!(plan.count(), &2u8.into());
        let mut seen = HashSet::new();
        for rank in 0..2u8 {
            let m = plan.unrank(&rank.into());
            assert_eq!(m["a"], Scalar::Bool(true));
            assert_eq!(m["h"], Scalar::Bool(true));
            assert_eq!(m["g"], Scalar::Bool(false));
            assert!(seen.insert(m["b"] == Scalar::Bool(true)));
        }
        assert_eq!(seen.len(), 2);
    }

    #[test]
    fn dead_hidden_output_gate_is_retired_and_replayed() {
        let mut b = Budget {
            limits: Limits::default(),
            work: 0,
            time_check_in: 0,
            start: Instant::now(),
        };
        let names = ["a", "b", "dead_and"];
        let [a, d, h] = names.map(|s| var(s.into(), Sort::Bool));
        let or = |x, y| node(Sort::Bool, "or", vec![x, y]);
        // `h <-> (a & b)` is an unreferenced hidden gate (all resolutions on `h` are tautologies),
        // alongside projected constraint `a | b` (3 projected models).
        let f = [
            or(not(h.clone()), a.clone()),
            or(not(h.clone()), d.clone()),
            or(h, or(not(a.clone()), not(d.clone()))),
            or(a, d),
        ]
        .into_iter()
        .reduce(and)
        .unwrap();
        let plan = Buckets::propagate(&f, &names, 2, &mut b).unwrap().unwrap();
        assert_eq!(plan.count(), &3u8.into());
        let mut seen = HashSet::new();
        for rank in 0..3u8 {
            let m = plan.unrank(&rank.into());
            let av = m["a"] == Scalar::Bool(true);
            let bv = m["b"] == Scalar::Bool(true);
            let hv = m["dead_and"] == Scalar::Bool(true);
            assert!(av || bv);
            assert_eq!(hv, av && bv);
            assert!(seen.insert((av, bv)));
        }
    }
}
