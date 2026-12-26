//! Reduce a Boolean CNF before partitioning it. Ganak's compilation path
//! (run_arjun_compile, v2.10.1) keeps a map back to the original inputs.
//! Here we derive that map with Aplite's watched-literal propagation.
use super::*;

pub(super) struct Reduced {
    pub formula: Term,
    pub projection: Env,
    pub variables: HashMap<String, Sort>,
    pub restore: Vec<(String, Term)>,
}

// Index 1 is the SAT solver's reserved constant. Representatives have
// smaller indices and projected variables always precede hidden ones.
fn representatives(sat: &mut Sat, last: usize, b: &mut Budget) -> Res<Option<Vec<Lit>>> {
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
    let mut rep = (0..sat.values.len() as Lit).collect::<Vec<_>>();
    let stop = b.work + (b.limits.max_work - b.work) / 32;
    for i in 2..=last {
        if b.work >= stop {
            break;
        }
        b.tick(1)?;
        let x = i as Lit;
        if sat.values[i] != 0 || rep[i] != x {
            continue;
        }

        // A conflict on one side proves the other. If both propagate,
        // compare just the newly implied literals, not the entire array.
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
                        -1 if j > i && rep[j] == j as Lit => rep[j] = if p > 0 { x } else { -x },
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
    // A later probe can fix the representative of an earlier alias.
    for lit in rep.iter_mut().skip(2) {
        let value = truth(&sat.values, *lit);
        if value != 0 {
            *lit = value as Lit;
        }
    }
    Ok(Some(rep))
}

fn expr_bounds(
    t: &Term,
    intervals: &HashMap<&str, (u32, u64, u64)>,
    memo: &mut HashMap<*const crate::Node, (u128, u128)>,
    b: &mut Budget,
    depth: usize,
) -> Res<(u128, u128)> {
    b.tick(1)?;
    if depth > b.limits.max_depth {
        return Err("finite solver term depth budget exhausted".into());
    }
    let ptr = std::rc::Rc::as_ptr(&t.0);
    if let Some(&bounds) = memo.get(&ptr) {
        return Ok(bounds);
    }
    let Sort::Bv(w) = t.0.sort else {
        return Ok((0, 0));
    };
    let full = u128::from(mask(w));
    let modulus = 1u128 << w;
    let res = match operation(t)? {
        Op::Word(k) => (u128::from(k), u128::from(k)),
        Op::Variable(name) => match intervals.get(name.as_str()) {
            Some(&(_, lo, hi)) => (u128::from(lo), u128::from(hi)),
            None => (0, full),
        },
        Op::Zext => expr_bounds(&t.0.args[0], intervals, memo, b, depth + 1)?,
        Op::Extract(_, 0) => {
            let (lo, hi) = expr_bounds(&t.0.args[0], intervals, memo, b, depth + 1)?;
            if hi <= full { (lo, hi) } else { (0, full) }
        }
        Op::Add => {
            let (la, ha) = expr_bounds(&t.0.args[0], intervals, memo, b, depth + 1)?;
            let (lb, hb) = expr_bounds(&t.0.args[1], intervals, memo, b, depth + 1)?;
            if ha + hb < modulus {
                (la + lb, ha + hb)
            } else {
                (0, full)
            }
        }
        Op::Mul => {
            let (la, ha) = expr_bounds(&t.0.args[0], intervals, memo, b, depth + 1)?;
            let (lb, hb) = expr_bounds(&t.0.args[1], intervals, memo, b, depth + 1)?;
            if let Some(prod_hi) = ha.checked_mul(hb)
                && prod_hi < modulus
            {
                (la * lb, prod_hi)
            } else {
                (0, full)
            }
        }
        Op::UDiv => {
            let (la, ha) = expr_bounds(&t.0.args[0], intervals, memo, b, depth + 1)?;
            let (lb, hb) = expr_bounds(&t.0.args[1], intervals, memo, b, depth + 1)?;
            if lb >= 1 {
                (la / hb, ha / lb)
            } else if hb == 0 {
                (full, full)
            } else {
                (0, full)
            }
        }
        Op::URem => {
            let (_, ha) = expr_bounds(&t.0.args[0], intervals, memo, b, depth + 1)?;
            let (lb, hb) = expr_bounds(&t.0.args[1], intervals, memo, b, depth + 1)?;
            if lb >= 1 {
                (0, ha.min(hb - 1))
            } else {
                (0, ha)
            }
        }
        Op::Shl => {
            if let Op::Word(s) = operation(&t.0.args[1])? {
                if s >= u64::from(w) {
                    (0, 0)
                } else {
                    let (la, ha) = expr_bounds(&t.0.args[0], intervals, memo, b, depth + 1)?;
                    if let Some(shi) = ha.checked_shl(s as u32)
                        && shi < modulus
                    {
                        (la << s, shi)
                    } else {
                        (0, full)
                    }
                }
            } else {
                (0, full)
            }
        }
        Op::LShr => {
            if let Op::Word(s) = operation(&t.0.args[1])? {
                if s >= 64 {
                    (0, 0)
                } else {
                    let (la, ha) = expr_bounds(&t.0.args[0], intervals, memo, b, depth + 1)?;
                    (la >> s, ha >> s)
                }
            } else {
                (0, full)
            }
        }
        Op::BAnd => {
            let (_, ha) = expr_bounds(&t.0.args[0], intervals, memo, b, depth + 1)?;
            let (_, hb) = expr_bounds(&t.0.args[1], intervals, memo, b, depth + 1)?;
            (0, ha.min(hb))
        }
        Op::Ite => {
            if let Some(known) = known_bool_by_bounds(&t.0.args[0], intervals, memo, b, depth + 1)?
            {
                let branch = if known { &t.0.args[1] } else { &t.0.args[2] };
                expr_bounds(branch, intervals, memo, b, depth + 1)?
            } else {
                let (la, ha) = expr_bounds(&t.0.args[1], intervals, memo, b, depth + 1)?;
                let (lb, hb) = expr_bounds(&t.0.args[2], intervals, memo, b, depth + 1)?;
                (la.min(lb), ha.max(hb))
            }
        }
        _ => (0, full),
    };
    memo.insert(ptr, res);
    Ok(res)
}

fn known_bool_by_bounds(
    cond: &Term,
    intervals: &HashMap<&str, (u32, u64, u64)>,
    memo: &mut HashMap<*const crate::Node, (u128, u128)>,
    b: &mut Budget,
    depth: usize,
) -> Res<Option<bool>> {
    if depth > b.limits.max_depth {
        return Ok(None);
    }
    match operation(cond)? {
        Op::Bool(v) => Ok(Some(v)),
        Op::Not => {
            Ok(known_bool_by_bounds(&cond.0.args[0], intervals, memo, b, depth + 1)?.map(|v| !v))
        }
        Op::Eq if matches!(cond.0.args[0].0.sort, Sort::Bv(_)) => {
            let (la, ha) = expr_bounds(&cond.0.args[0], intervals, memo, b, depth + 1)?;
            let (lb, hb) = expr_bounds(&cond.0.args[1], intervals, memo, b, depth + 1)?;
            if ha < lb || hb < la {
                Ok(Some(false))
            } else if la == ha && lb == hb && la == lb {
                Ok(Some(true))
            } else {
                Ok(None)
            }
        }
        _ => Ok(None),
    }
}

fn tighten_upper<'a>(
    t: &'a Term,
    limit: u128,
    intervals: &mut HashMap<&'a str, (u32, u64, u64)>,
    changed: &mut bool,
    unsat: &mut bool,
    b: &mut Budget,
    depth: usize,
) -> Res<()> {
    b.tick(1)?;
    if *unsat || depth > b.limits.max_depth {
        return Ok(());
    }
    let Sort::Bv(w) = t.0.sort else {
        return Ok(());
    };
    let full = mask(w);
    let modulus = 1u128 << w;
    match operation(t)? {
        Op::Variable(_) => {
            if let Some(name) = t.0.op.strip_prefix('@') {
                let entry = intervals.entry(name).or_insert((w, 0, full));
                let new_hi = entry.2.min(limit.min(u128::from(full)) as u64);
                if new_hi < entry.1 {
                    *unsat = true;
                } else if new_hi < entry.2 {
                    entry.2 = new_hi;
                    *changed = true;
                }
            }
        }
        Op::Zext => {
            tighten_upper(&t.0.args[0], limit, intervals, changed, unsat, b, depth + 1)?;
        }
        Op::Add => {
            let mut memo = HashMap::new();
            let (la, ha) = expr_bounds(&t.0.args[0], intervals, &mut memo, b, 0)?;
            let (lb, hb) = expr_bounds(&t.0.args[1], intervals, &mut memo, b, 0)?;
            if ha + hb < modulus {
                if limit < la + lb {
                    *unsat = true;
                } else {
                    tighten_upper(
                        &t.0.args[0],
                        limit - lb,
                        intervals,
                        changed,
                        unsat,
                        b,
                        depth + 1,
                    )?;
                    tighten_upper(
                        &t.0.args[1],
                        limit - la,
                        intervals,
                        changed,
                        unsat,
                        b,
                        depth + 1,
                    )?;
                }
            }
        }
        Op::Mul => {
            let mut memo = HashMap::new();
            let (la, ha) = expr_bounds(&t.0.args[0], intervals, &mut memo, b, 0)?;
            let (lb, hb) = expr_bounds(&t.0.args[1], intervals, &mut memo, b, 0)?;
            if let Some(prod_hi) = ha.checked_mul(hb)
                && prod_hi < modulus
            {
                if limit < la * lb {
                    *unsat = true;
                } else {
                    if lb >= 1 {
                        tighten_upper(
                            &t.0.args[0],
                            limit / lb,
                            intervals,
                            changed,
                            unsat,
                            b,
                            depth + 1,
                        )?;
                    }
                    if la >= 1 {
                        tighten_upper(
                            &t.0.args[1],
                            limit / la,
                            intervals,
                            changed,
                            unsat,
                            b,
                            depth + 1,
                        )?;
                    }
                }
            }
        }
        Op::UDiv => {
            let mut memo = HashMap::new();
            let (lb, hb) = expr_bounds(&t.0.args[1], intervals, &mut memo, b, 0)?;
            if lb >= 1
                && let Some(prod) = limit.checked_add(1).and_then(|x| x.checked_mul(hb))
            {
                tighten_upper(
                    &t.0.args[0],
                    prod - 1,
                    intervals,
                    changed,
                    unsat,
                    b,
                    depth + 1,
                )?;
            }
        }
        Op::Shl => {
            if let Op::Word(s) = operation(&t.0.args[1])?
                && s < u64::from(w)
            {
                let mut memo = HashMap::new();
                let (_, ha) = expr_bounds(&t.0.args[0], intervals, &mut memo, b, 0)?;
                if let Some(shi) = ha.checked_shl(s as u32)
                    && shi < modulus
                {
                    tighten_upper(
                        &t.0.args[0],
                        limit >> s,
                        intervals,
                        changed,
                        unsat,
                        b,
                        depth + 1,
                    )?;
                }
            }
        }
        Op::LShr => {
            if let Op::Word(s) = operation(&t.0.args[1])?
                && s < u64::from(w)
                && let Some(shifted) = limit.saturating_add(1).checked_shl(s as u32)
            {
                tighten_upper(
                    &t.0.args[0],
                    shifted - 1,
                    intervals,
                    changed,
                    unsat,
                    b,
                    depth + 1,
                )?;
            }
        }
        Op::Extract(hi_bit, lo_bit) => {
            if let Sort::Bv(src_w) = t.0.args[0].0.sort
                && hi_bit + 1 == src_w
                && limit == 0
                && lo_bit < src_w
            {
                let low_mask = if lo_bit == 0 {
                    0
                } else {
                    u128::from(mask(lo_bit))
                };
                tighten_upper(
                    &t.0.args[0],
                    low_mask,
                    intervals,
                    changed,
                    unsat,
                    b,
                    depth + 1,
                )?;
            }
        }
        Op::Ite => {
            let mut memo = HashMap::new();
            if let Some(known) = known_bool_by_bounds(&t.0.args[0], intervals, &mut memo, b, 0)? {
                let branch = if known { &t.0.args[1] } else { &t.0.args[2] };
                tighten_upper(branch, limit, intervals, changed, unsat, b, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn tighten_lower<'a>(
    t: &'a Term,
    limit: u128,
    intervals: &mut HashMap<&'a str, (u32, u64, u64)>,
    changed: &mut bool,
    unsat: &mut bool,
    b: &mut Budget,
    depth: usize,
) -> Res<()> {
    b.tick(1)?;
    if *unsat || depth > b.limits.max_depth {
        return Ok(());
    }
    let Sort::Bv(w) = t.0.sort else {
        return Ok(());
    };
    let full = mask(w);
    let modulus = 1u128 << w;
    match operation(t)? {
        Op::Variable(_) => {
            if let Some(name) = t.0.op.strip_prefix('@') {
                if limit > u128::from(full) {
                    *unsat = true;
                    return Ok(());
                }
                let entry = intervals.entry(name).or_insert((w, 0, full));
                let new_lo = entry.1.max(limit as u64);
                if new_lo > entry.2 {
                    *unsat = true;
                } else if new_lo > entry.1 {
                    entry.1 = new_lo;
                    *changed = true;
                }
            }
        }
        Op::Zext => {
            tighten_lower(&t.0.args[0], limit, intervals, changed, unsat, b, depth + 1)?;
        }
        Op::Add => {
            let mut memo = HashMap::new();
            let (_, ha) = expr_bounds(&t.0.args[0], intervals, &mut memo, b, 0)?;
            let (_, hb) = expr_bounds(&t.0.args[1], intervals, &mut memo, b, 0)?;
            if ha + hb < modulus {
                if limit > hb {
                    tighten_lower(
                        &t.0.args[0],
                        limit - hb,
                        intervals,
                        changed,
                        unsat,
                        b,
                        depth + 1,
                    )?;
                }
                if limit > ha {
                    tighten_lower(
                        &t.0.args[1],
                        limit - ha,
                        intervals,
                        changed,
                        unsat,
                        b,
                        depth + 1,
                    )?;
                }
            }
        }
        Op::Mul => {
            let mut memo = HashMap::new();
            let (_, ha) = expr_bounds(&t.0.args[0], intervals, &mut memo, b, 0)?;
            let (_, hb) = expr_bounds(&t.0.args[1], intervals, &mut memo, b, 0)?;
            if let Some(prod_hi) = ha.checked_mul(hb)
                && prod_hi < modulus
                && limit > 0
            {
                if hb == 0 || ha == 0 {
                    *unsat = true;
                } else {
                    tighten_lower(
                        &t.0.args[0],
                        limit.div_ceil(hb),
                        intervals,
                        changed,
                        unsat,
                        b,
                        depth + 1,
                    )?;
                    tighten_lower(
                        &t.0.args[1],
                        limit.div_ceil(ha),
                        intervals,
                        changed,
                        unsat,
                        b,
                        depth + 1,
                    )?;
                }
            }
        }
        Op::UDiv => {
            let mut memo = HashMap::new();
            let (lb, _) = expr_bounds(&t.0.args[1], intervals, &mut memo, b, 0)?;
            if lb >= 1 {
                if let Some(prod) = limit.checked_mul(lb) {
                    tighten_lower(&t.0.args[0], prod, intervals, changed, unsat, b, depth + 1)?;
                } else {
                    *unsat = true;
                }
            }
        }
        Op::Ite => {
            let mut memo = HashMap::new();
            if let Some(known) = known_bool_by_bounds(&t.0.args[0], intervals, &mut memo, b, 0)? {
                let branch = if known { &t.0.args[1] } else { &t.0.args[2] };
                tighten_lower(branch, limit, intervals, changed, unsat, b, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Propagate exact unsigned bit-vector intervals through mandatory top-level
/// conjuncts (comparisons, non-wrapping sums/products, shifts) and return
/// guaranteed-constant input bits (`1` / `-1`).
fn interval_fixed_inputs(
    formula: &Term,
    blast: &Blast,
    last: usize,
    b: &mut Budget,
) -> Res<Vec<i8>> {
    let mut intervals = HashMap::<&str, (u32, u64, u64)>::new();
    for (name, bits) in &blast.inputs {
        if let Sort::Bv(w) = bits.sort {
            intervals.insert(name.as_str(), (w, 0, mask(w)));
        }
    }
    if intervals.is_empty() {
        return Ok(Vec::new());
    }
    let mut conjuncts = Vec::new();
    let mut pending = vec![formula];
    let mut seen = HashSet::new();
    while let Some(raw) = pending.pop() {
        b.tick(1)?;
        let t = functional::predicate(raw, b)?;
        if !seen.insert(std::rc::Rc::as_ptr(&t.0)) {
            continue;
        }
        if t.0.op == "and" {
            pending.extend(t.0.args.iter().rev());
        } else if matches!(t.0.op.as_str(), "=" | "bvule" | "bvult" | "bvsle" | "bvslt")
            && t.0.args.len() == 2
            && matches!(t.0.args[0].0.sort, Sort::Bv(_))
        {
            conjuncts.push(t);
        }
    }
    if conjuncts.is_empty() {
        return Ok(Vec::new());
    }
    let mut unsat = false;
    for _ in 0..16 {
        let mut changed = false;
        for &c in &conjuncts {
            let [lhs, rhs] = c.0.args.as_slice() else {
                continue;
            };
            let Sort::Bv(w) = lhs.0.sort else {
                continue;
            };
            let mut memo = HashMap::new();
            let (la, ha) = expr_bounds(lhs, &intervals, &mut memo, b, 0)?;
            let (lb, hb) = expr_bounds(rhs, &intervals, &mut memo, b, 0)?;
            match c.0.op.as_str() {
                "=" => {
                    tighten_upper(lhs, hb, &mut intervals, &mut changed, &mut unsat, b, 0)?;
                    tighten_lower(lhs, lb, &mut intervals, &mut changed, &mut unsat, b, 0)?;
                    tighten_upper(rhs, ha, &mut intervals, &mut changed, &mut unsat, b, 0)?;
                    tighten_lower(rhs, la, &mut intervals, &mut changed, &mut unsat, b, 0)?;
                }
                "bvule" => {
                    tighten_upper(lhs, hb, &mut intervals, &mut changed, &mut unsat, b, 0)?;
                    tighten_lower(rhs, la, &mut intervals, &mut changed, &mut unsat, b, 0)?;
                }
                "bvult" => {
                    if hb == 0 {
                        unsat = true;
                    } else {
                        tighten_upper(lhs, hb - 1, &mut intervals, &mut changed, &mut unsat, b, 0)?;
                    }
                    tighten_lower(rhs, la + 1, &mut intervals, &mut changed, &mut unsat, b, 0)?;
                }
                "bvsle" | "bvslt" => {
                    let sign_bit = 1u128 << (w - 1);
                    if ha < sign_bit && hb < sign_bit {
                        let strict = c.0.op == "bvslt";
                        if strict {
                            if hb == 0 {
                                unsat = true;
                            } else {
                                tighten_upper(
                                    lhs,
                                    hb - 1,
                                    &mut intervals,
                                    &mut changed,
                                    &mut unsat,
                                    b,
                                    0,
                                )?;
                            }
                            tighten_lower(
                                rhs,
                                la + 1,
                                &mut intervals,
                                &mut changed,
                                &mut unsat,
                                b,
                                0,
                            )?;
                        } else {
                            tighten_upper(lhs, hb, &mut intervals, &mut changed, &mut unsat, b, 0)?;
                            tighten_lower(rhs, la, &mut intervals, &mut changed, &mut unsat, b, 0)?;
                        }
                    }
                }
                _ => {}
            }
            if unsat {
                // Leave UNSAT proof to the circuit itself without partial clamping.
                return Ok(Vec::new());
            }
        }
        if !changed {
            break;
        }
    }

    let mut fixed = vec![0i8; last + 1];
    let mut any = false;
    for (name, bits) in &blast.inputs {
        let Some(&(w, lo, hi)) = intervals.get(name.as_str()) else {
            continue;
        };
        if lo == 0 && hi == mask(w) {
            continue;
        }
        let diff = lo ^ hi;
        let free_bits = (64 - diff.leading_zeros()).min(w);
        for bit in free_bits..w {
            let lit = bits.bits[bit as usize] as usize;
            if lit <= last {
                fixed[lit] = if (lo >> bit) & 1 != 0 { 1 } else { -1 };
                any = true;
            }
        }
    }
    Ok(if any { fixed } else { Vec::new() })
}

// A multiplier can have exponentially large intermediate diagrams even
// when the input bounds force most of its bits. Probe only the original
// inputs, allocated before the gates. The unit facts at decision level
// zero hold in every model of the asserted circuit.
pub(super) fn fixed_inputs(
    formula: &Term,
    blast: &mut Blast,
    root: Lit,
    b: &mut Budget,
) -> Res<Vec<i8>> {
    b.tick(blast.memo.len() as u64)?;
    let has_arith = blast.memo.keys().any(|term| {
        matches!(
            term.0.op.as_str(),
            "bvmul" | "bvadd" | "bvsub" | "bvshl" | "bvlshr"
        )
    });
    if !has_arith {
        return Ok(Vec::new());
    }
    let has_var_mul = blast.memo.keys().any(|term| {
        term.0.op == "bvmul"
            && term
                .0
                .args
                .iter()
                .all(|arg| !arg.0.args.is_empty() || arg.0.op.starts_with('@'))
    });
    b.tick(blast.vars as u64)?;
    let last = blast
        .inputs
        .values()
        .flat_map(|word| &word.bits)
        .max()
        .copied()
        .unwrap_or(TRUE) as usize;
    let mut fixed = interval_fixed_inputs(formula, blast, last, b)?;
    if !has_var_mul {
        return Ok(fixed);
    }
    let mut sat = Sat::new(blast.vars, std::mem::take(&mut blast.clauses));
    sat.enqueue(root, None);
    for (lit, &val) in fixed.iter().enumerate().skip(2) {
        if val != 0 && !sat.enqueue(if val > 0 { lit as Lit } else { -(lit as Lit) }, None) {
            blast.clauses = sat.clauses;
            return Ok(Vec::new());
        }
    }
    let result = representatives(&mut sat, last, b);
    blast.clauses = sat.clauses;
    if result?.is_none() {
        return Ok(Vec::new());
    }
    sat.values.truncate(last + 1);
    if fixed.is_empty() {
        fixed = sat.values;
    } else {
        for (dst, &src) in fixed.iter_mut().zip(&sat.values) {
            if *dst == 0 {
                *dst = src;
            }
        }
    }
    Ok(fixed)
}

fn join(terms: &[Term], op: &str) -> Term {
    match terms {
        [] => crate::boolv(op == "and"),
        [term] => term.clone(),
        _ => {
            let (l, r) = terms.split_at(terms.len() / 2);
            crate::node(Sort::Bool, op, vec![join(l, op), join(r, op)])
        }
    }
}

pub(super) fn reduce(
    formula: &Term,
    variables: &HashMap<String, Sort>,
    projection: &Env,
    b: &mut Budget,
) -> Res<Option<Reduced>> {
    let n = variables.len();
    if n < 128
        || n >= (Lit::MAX as usize) - 2
        || n >= b.limits.max_variables
        || formula.0.op != "and"
        || variables.values().any(|s| *s != Sort::Bool)
    {
        return Ok(None);
    }
    let selected = projection_names(projection, b)?;
    let mut names: Vec<_> = variables.keys().map(String::as_str).collect();
    names.sort_unstable_by_key(|&s| (!selected.contains(s), s));
    let Some(rows) = dpll::factors(formula, &names, b)? else {
        return Ok(None);
    };
    // Pure gate networks without unit clauses already have dedicated
    // projection and propagation paths. Preserve their structure.
    if !rows.iter().any(|row| row.len() == 1) {
        return Ok(None);
    }
    let mut clauses = Vec::with_capacity(rows.len());
    for row in rows {
        b.tick(1 + row.len() as u64)?;
        clauses.push(
            row.into_iter()
                .map(|(i, pos)| {
                    let lit = i as Lit + 2;
                    if pos { lit } else { -lit }
                })
                .collect(),
        );
    }
    let mut sat = Sat::new(n + 1, clauses);
    let Some(rep) = representatives(&mut sat, n + 1, b)? else {
        return Ok(None);
    };
    // Avoid rebuilding a large DAG for a handful of constants.
    let removed = rep
        .iter()
        .enumerate()
        .filter(|&(i, &r)| i as Lit != r)
        .count();
    if removed < n.div_ceil(16) {
        return Ok(None);
    }
    let literal = |lit: Lit| {
        let t = crate::var(names[lit.unsigned_abs() as usize - 2].into(), Sort::Bool);
        if lit > 0 { t } else { crate::not(t) }
    };
    let mut terms = Vec::new();
    let mut live = vec![false; n + 2];
    let mut size = 0;
    for mut c in sat.clauses {
        b.tick(1 + c.len() as u64)?;
        for p in &mut c {
            *p = rep[p.unsigned_abs() as usize] * p.signum();
        }
        if c.contains(&TRUE) {
            continue;
        }
        c.retain(|&p| p != FALSE);
        c.sort_unstable_by_key(|p| (p.unsigned_abs(), *p));
        c.dedup();
        if c.windows(2).any(|w| w[0] == -w[1]) {
            continue;
        }
        size += 1 + c.len();
        if size > b.limits.max_terms {
            return Ok(None);
        }
        for p in &c {
            live[p.unsigned_abs() as usize] = true;
        }
        terms.push(join(&c.into_iter().map(literal).collect::<Vec<_>>(), "or"));
    }
    let mut restore = Vec::new();
    let mut variables = HashMap::new();
    let mut projection = Env::new();
    for (i, name) in (2..).zip(names.iter().copied()) {
        b.tick(1)?;
        let visible = selected.contains(name);
        let r = rep[i];
        if r != i as Lit {
            let rhs = if r == TRUE || r == FALSE {
                crate::boolv(r == TRUE)
            } else {
                literal(r)
            };
            restore.push((name.to_owned(), rhs));
        } else if !visible && !live[i] {
            restore.push((name.to_owned(), crate::boolv(false)));
        } else {
            variables.insert(name.to_owned(), Sort::Bool);
            if visible {
                projection.insert(name.to_owned(), literal(r));
            }
        }
    }
    Ok(Some(Reduced {
        formula: join(&terms, "and"),
        variables,
        projection,
        restore,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{and, bv, eq, node, not, var};

    #[test]
    fn unsigned_interval_propagation_clamps_implicit_quotient_and_remainder() {
        let [x, y, q, r] = ["x", "y", "q", "r"].map(|n| var(n.into(), Sort::Bv(32)));
        let zext = |t: &Term| node(Sort::Bv(64), "(_ zero_extend 32)", vec![t.clone()]);
        let cmp = |op: &str, a: Term, b: Term| node(Sort::Bool, op, vec![a, b]);
        let mul = node(Sort::Bv(64), "bvmul", vec![zext(&q), zext(&y)]);
        let rhs = node(Sort::Bv(64), "bvadd", vec![mul, zext(&r)]);
        // Hide `y` as well as `r` so cofactor splitting cannot split on `y`,
        // exercising word-level interval propagation on the full 32-bit divider directly.
        let formula = [
            cmp("bvult", x.clone(), bv(32, 4096)),
            cmp("bvule", bv(32, 1), y.clone()),
            cmp("bvule", y.clone(), bv(32, 16)),
            cmp("bvult", r, y),
            eq(zext(&x), rhs),
        ]
        .into_iter()
        .reduce(and)
        .unwrap();
        let env = Env::from([("x".into(), x), ("q".into(), q)]);
        // Count distinct (x, q) pairs where q = floor(x / y) for some 1 <= y <= 16.
        let mut expected = HashSet::new();
        for vx in 0..4096u64 {
            for vy in 1..=16u64 {
                expected.insert((vx, vx / vy));
            }
        }
        let sampler = UniformSampler::new(&formula, &env, Limits::default()).unwrap();
        assert_eq!(sampler.count(), &BigUint::from(expected.len()));
        for rank in [BigUint::ZERO, BigUint::from(1000u64), sampler.count() - 1u8] {
            let m = sampler.model_at(&rank).unwrap();
            assert!(m.original_formula_validated);
            let pair = (m.context_values["x"].word(), m.context_values["q"].word());
            assert!(expected.contains(&pair));
        }
    }

    #[test]
    fn wrapping_product_does_not_drop_modular_solutions() {
        // 4-bit wrapping: x < 4, 1 <= y <= 3, q * y == x (mod 16).
        // Wrapping solution e.g. q=8, y=2 => 16 == 0 (mod 16) MUST be preserved!
        let [x, y, q] = ["x", "y", "q"].map(|n| var(n.into(), Sort::Bv(4)));
        let cmp = |op: &str, a: Term, b: Term| node(Sort::Bool, op, vec![a, b]);
        let formula = [
            cmp("bvult", x.clone(), bv(4, 4)),
            cmp("bvule", bv(4, 1), y.clone()),
            cmp("bvule", y.clone(), bv(4, 3)),
            eq(
                x.clone(),
                node(Sort::Bv(4), "bvmul", vec![q.clone(), y.clone()]),
            ),
        ]
        .into_iter()
        .reduce(and)
        .unwrap();
        let env = Env::from([("x".into(), x), ("y".into(), y), ("q".into(), q)]);
        let mut expected = 0u64;
        for vx in 0..4u64 {
            for vy in 1..=3u64 {
                for vq in 0..16u64 {
                    if (vq * vy) & 15 == vx {
                        expected += 1;
                    }
                }
            }
        }
        let sampler = UniformSampler::new(&formula, &env, Limits::default()).unwrap();
        assert_eq!(sampler.count(), &BigUint::from(expected));
    }

    #[test]
    fn recover_signed_aliases_constants_and_free_projected_bits() {
        let [x, y, z, h, free, forced] =
            ["x", "y", "z", "a_hidden", "free", "forced"].map(|n| var(n.into(), Sort::Bool));
        let or = |a, b| crate::node(Sort::Bool, "or", vec![a, b]);
        let mut clauses = vec![
            or(x.clone(), y.clone()),
            or(not(x.clone()), not(y.clone())),
            or(not(h.clone()), y.clone()),
            or(h.clone(), not(y.clone())),
            or(x.clone(), forced.clone()),
            or(not(x.clone()), forced.clone()),
            or(x.clone(), z.clone()),
        ];
        clauses.extend((0..128).map(|i| var(format!("unit{i}"), Sort::Bool)));
        let formula = join(&clauses, "and");
        let projection = Env::from([
            ("first".into(), x),
            ("second".into(), y),
            ("third".into(), z),
            ("extra".into(), free),
            ("gate".into(), forced),
        ]);
        let sampler = UniformSampler::new(&formula, &projection, Limits::default()).unwrap();
        assert!(sampler.derived.len() >= 131);
        assert_eq!(sampler.count(), &6u8.into());
        let mut seen = HashSet::new();
        for i in 0..6u8 {
            let result = sampler.model_at(&i.into()).unwrap();
            assert!(result.original_formula_validated);
            let value = |s: &str| result.context_values[s] == Scalar::Bool(true);
            let (a, b, c) = (value("first"), value("second"), value("third"));
            assert!(a != b && (a || c) && value("gate"));
            assert_eq!(result.assignments["a_hidden"], Scalar::Bool(b));
            assert!(seen.insert((a, b, c, value("extra"))));
        }
    }
}
