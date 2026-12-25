//! Independent support minimization (syntactic gate recovery + Arjun-style
//! Padoa definability check via a persistent doubled CDCL solver).
//!
//! A subset `I` of projected variables `P` is a valid independent support if
//! every `y in P \ I` is uniquely determined by `I` in every model of `clauses`.
use super::preprocess::{CLit, lit_neg, lit_pos, lit_var, mk_lit};
use super::*;

/// Compute a minimal independent support `is_decision[v]` (subset of `is_projected`).
pub(super) fn minimize_support(
    n: usize,
    is_projected: &[bool],
    clauses: &[Vec<CLit>],
    b: &mut Budget,
) -> Res<Vec<bool>> {
    let mut is_decision = is_projected.to_vec();
    let proj_count = is_decision.iter().filter(|&&p| p).count();
    if proj_count <= 12 || clauses.is_empty() {
        return Ok(is_decision);
    }

    // Pass 1: Syntactic gate recovery (arbitrary-arity AND/OR, XOR, ITE).
    syntactic_gates(n, is_projected, clauses, &mut is_decision, b)?;

    // Pass 2: Semantic Arjun/Padoa definability check if many decision vars remain.
    let rem_dec = is_decision.iter().filter(|&&p| p).count();
    if rem_dec > 24 && n <= 4096 && clauses.len() <= 30_000 {
        padoa_minimize(n, clauses, &mut is_decision, b)?;
    }

    Ok(is_decision)
}

fn syntactic_gates(
    n: usize,
    is_projected: &[bool],
    clauses: &[Vec<CLit>],
    is_decision: &mut [bool],
    b: &mut Budget,
) -> Res<()> {
    // Index binary clauses for arbitrary-arity AND/OR gate detection.
    let mut bin_set = HashSet::<(CLit, CLit)>::new();
    let mut by_vars = HashMap::<Vec<usize>, Vec<usize>>::new();
    for (id, c) in clauses.iter().enumerate() {
        b.tick(1 + c.len() as u64)?;
        if c.len() == 2 {
            bin_set.insert((c[0], c[1]));
            bin_set.insert((c[1], c[0]));
        }
        if c.len() >= 2 && c.len() <= 5 {
            let vars: Vec<usize> = c.iter().map(|&l| lit_var(l)).collect();
            by_vars.entry(vars).or_default().push(id);
        }
    }

    // Collect candidate functional definitions: `defs[v]` holds lists of input variable sets.
    let mut defs = vec![Vec::<Vec<usize>>::new(); n];

    // 1. Arbitrary-arity AND/OR gates: clause `(lit, o_1, ..., o_k)` with `(!lit, !o_i)` present.
    for c in clauses {
        if c.len() < 2 || c.len() > 64 {
            continue;
        }
        b.tick(c.len() as u64)?;
        for (idx, &lit) in c.iter().enumerate() {
            let v = lit_var(lit);
            let neg_lit = lit_neg(lit);
            let mut all_bin = true;
            for (j, &other) in c.iter().enumerate() {
                if j != idx && !bin_set.contains(&(neg_lit, lit_neg(other))) {
                    all_bin = false;
                    break;
                }
            }
            if all_bin {
                let inputs: Vec<usize> = c
                    .iter()
                    .enumerate()
                    .filter_map(|(j, &o)| (j != idx).then_some(lit_var(o)))
                    .collect();
                defs[v].push(inputs);
            }
        }
    }

    // 2. XOR gates: 2^(k-1) clauses on the same k variables with identical parity.
    for (vars, ids) in &by_vars {
        let k = vars.len();
        if k < 2 || ids.len() != (1usize << (k - 1)) {
            continue;
        }
        b.tick(ids.len() as u64)?;
        let first_parity = clauses[ids[0]].iter().filter(|&&l| !lit_pos(l)).count() % 2;
        if ids[1..]
            .iter()
            .all(|&id| clauses[id].iter().filter(|&&l| !lit_pos(l)).count() % 2 == first_parity)
        {
            for &v in vars {
                let inputs: Vec<usize> = vars.iter().copied().filter(|&u| u != v).collect();
                defs[v].push(inputs);
            }
        }
    }

    // 3. ITE / MUX gates: 4 clauses on 4 variables `(v, s, a, b)` defining `v = s ? a : b`.
    // In 4-var clauses on `by_vars`? No, ITE clauses are 3-var: (-v,-s,a), (-v,s,b), (v,-s,-a), (v,s,-b).
    // Group ternary clauses by variable to recognize ITE gates cleanly.
    let mut occ3 = vec![Vec::<usize>::new(); n];
    for (id, c) in clauses.iter().enumerate() {
        if c.len() == 3 {
            for &l in c {
                occ3[lit_var(l)].push(id);
            }
        }
    }
    for v in 0..n {
        if occ3[v].len() < 4 || occ3[v].len() > 32 {
            continue;
        }
        b.tick(occ3[v].len() as u64)?;
        // Check pairs of opposite-polarity clauses sharing a selector literal `s` vs `!s`.
        let v_pos = mk_lit(v, true);
        let v_neg = mk_lit(v, false);
        let mut pos_pairs = Vec::<(CLit, CLit)>::new();
        let mut neg_pairs = Vec::<(CLit, CLit)>::new();
        for &id in &occ3[v] {
            let c = &clauses[id];
            let mut others = [0u32; 2];
            let mut oi = 0;
            let mut is_p = false;
            for &l in c {
                if l == v_pos {
                    is_p = true;
                } else if l != v_neg {
                    others[oi] = l;
                    oi += 1;
                }
            }
            if oi == 2 {
                if is_p {
                    pos_pairs.push((others[0], others[1]));
                    pos_pairs.push((others[1], others[0]));
                } else {
                    neg_pairs.push((others[0], others[1]));
                    neg_pairs.push((others[1], others[0]));
                }
            }
        }
        // Look for selector `s` where `(-v, s, a)` and `(v, s, !a)` AND `(-v, !s, b)` and `(v, !s, !b)`.
        'ite: for &(s, a) in &neg_pairs {
            if pos_pairs.contains(&(s, lit_neg(a))) {
                let ns = lit_neg(s);
                for &(s2, d) in &neg_pairs {
                    if s2 == ns && pos_pairs.contains(&(ns, lit_neg(d))) {
                        let mut inputs = vec![lit_var(s), lit_var(a), lit_var(d)];
                        inputs.sort_unstable();
                        inputs.dedup();
                        defs[v].push(inputs);
                        break 'ite;
                    }
                }
            }
        }
    }

    // Build an acyclic independent support I <= P:
    // Any projected variable with NO gate definition MUST be in I.
    // Any hidden variable with NO gate definition cannot define projected vars without itself
    // being known, so it is NEVER added to `determined`.
    let mut determined = vec![false; n];
    let mut queue = Vec::new();
    let mut in_indep = vec![false; n];

    // Map each input variable to the definitions that depend on it.
    let mut def_list = Vec::<(usize, usize)>::new(); // (output_var, waiting_count)
    let mut input_users = vec![Vec::<usize>::new(); n];
    for v in 0..n {
        if defs[v].is_empty() {
            if is_projected[v] {
                in_indep[v] = true;
                determined[v] = true;
                queue.push(v);
            }
            continue;
        }
        for inputs in &defs[v] {
            let def_id = def_list.len();
            def_list.push((v, inputs.len()));
            for &u in inputs {
                input_users[u].push(def_id);
            }
        }
    }

    let mut remaining_proj: Vec<usize> = (0..n)
        .filter(|&v| is_projected[v] && !determined[v])
        .collect();

    loop {
        while let Some(u) = queue.pop() {
            b.tick(1 + input_users[u].len() as u64)?;
            for &def_id in &input_users[u] {
                let (out, ref mut wait) = def_list[def_id];
                if *wait > 0 {
                    *wait -= 1;
                    if *wait == 0 && !determined[out] {
                        determined[out] = true;
                        queue.push(out);
                    }
                }
            }
        }
        remaining_proj.retain(|&v| !determined[v]);
        if remaining_proj.is_empty() {
            break;
        }
        // Break a gate cycle (e.g., XOR block) by adding one remaining projected variable to I.
        // Pick the one with the most outgoing gate uses to maximize cascade.
        let pick = *remaining_proj
            .iter()
            .max_by_key(|&&v| (input_users[v].len(), std::cmp::Reverse(v)))
            .unwrap();
        in_indep[pick] = true;
        determined[pick] = true;
        queue.push(pick);
    }

    is_decision[..n].copy_from_slice(&in_indep[..n]);
    Ok(())
}

/// Arjun-style Padoa definability minimization using one persistent doubled CDCL `Sat` solver.
/// Variable layout in `Sat` (1-indexed, Lit 1 = TRUE):
/// - `copy1(v)` = `2 + v` for `v in 0..n`
/// - `copy2(v)` = `2 + n + v` for `v in 0..n`
/// - `ind(i)` = `2 + 2*n + i` for `i in 0..cand.len()`: `ind(i) => (copy1(v) <-> copy2(v))`
fn padoa_minimize(
    n: usize,
    clauses: &[Vec<CLit>],
    is_decision: &mut [bool],
    b: &mut Budget,
) -> Res<()> {
    let cands: Vec<usize> = (0..n).filter(|&v| is_decision[v]).collect();
    let k = cands.len();
    let total_vars = 2 * n + k + 1;
    if total_vars >= (Lit::MAX as usize) - 2
        || total_vars >= b.limits.max_variables
        || 2 * clauses.len() + 2 * k + 1 >= b.limits.max_clauses
    {
        return Ok(());
    }
    let copy1 = |l: CLit| -> Lit {
        let s = (lit_var(l) + 2) as Lit;
        if lit_pos(l) { s } else { -s }
    };
    let copy2 = |l: CLit| -> Lit {
        let s = (lit_var(l) + n + 2) as Lit;
        if lit_pos(l) { s } else { -s }
    };
    let ind = |i: usize| -> Lit { (2 * n + i + 2) as Lit };

    let mut sat_clauses = Vec::with_capacity(2 * clauses.len() + 2 * k + 1);
    sat_clauses.push(vec![TRUE]);
    for c in clauses {
        b.tick(1 + c.len() as u64)?;
        sat_clauses.push(c.iter().map(|&l| copy1(l)).collect());
        sat_clauses.push(c.iter().map(|&l| copy2(l)).collect());
    }
    for (i, &v) in cands.iter().enumerate() {
        b.tick(2)?;
        let a = ind(i);
        let u1 = (v + 2) as Lit;
        let u2 = (v + n + 2) as Lit;
        // a => (u1 <-> u2): (!a v !u1 v u2) and (!a v u1 v !u2)
        sat_clauses.push(vec![-a, -u1, u2]);
        sat_clauses.push(vec![-a, u1, -u2]);
    }

    let mut sat = Sat::new(total_vars, sat_clauses);
    // Spend at most 1/16 of remaining work on Padoa minimization.
    let stop = b.work + (b.limits.max_work - b.work) / 16;
    let mut kept = vec![true; k];
    // Test candidates in reverse order (higher-numbered vars are often derived outputs).
    for i in (0..k).rev() {
        if b.work >= stop {
            break;
        }
        let v = cands[i];
        let mut assumptions = Vec::with_capacity(k + 1);
        for (j, &keep) in kept.iter().enumerate() {
            if j != i && keep {
                assumptions.push(ind(j));
            }
        }
        assumptions.push((v + 2) as Lit);
        assumptions.push(-((v + n + 2) as Lit));
        let quantum = 25_000u64.min(stop.saturating_sub(b.work));
        if quantum == 0 {
            break;
        }
        let res = sat.run_slice_assuming(b, quantum, &assumptions);
        // Backtrack to level 0 before the next query (preserving learned clauses).
        let _ = sat.backtrack(0, b);
        match res {
            Ok(Search::Complete(Verdict::Unsat)) => {
                // Proven uniquely determined by remaining kept variables!
                kept[i] = false;
                is_decision[v] = false;
            }
            Ok(Search::Complete(Verdict::Sat | Verdict::Unknown)) | Ok(Search::Pending) => {}
            Err(_) => break,
        }
    }
    Ok(())
}
