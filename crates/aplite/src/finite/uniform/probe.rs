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

// A multiplier can have exponentially large intermediate diagrams even
// when the input bounds force most of its bits. Probe only the original
// inputs, allocated before the gates. The unit facts at decision level
// zero hold in every model of the asserted circuit.
pub(super) fn fixed_inputs(blast: &mut Blast, root: Lit, b: &mut Budget) -> Res<Vec<i8>> {
    b.tick(blast.memo.len() as u64)?;
    if !blast.memo.keys().any(|term| {
        term.0.op == "bvmul"
            && term
                .0
                .args
                .iter()
                .all(|arg| !arg.0.args.is_empty() || arg.0.op.starts_with('@'))
    }) {
        return Ok(Vec::new());
    }
    b.tick(blast.vars as u64)?;
    let last = blast
        .inputs
        .values()
        .flat_map(|word| &word.bits)
        .max()
        .copied()
        .unwrap_or(TRUE) as usize;
    let mut sat = Sat::new(blast.vars, std::mem::take(&mut blast.clauses));
    sat.enqueue(root, None);
    let result = representatives(&mut sat, last, b);
    blast.clauses = sat.clauses;
    if result?.is_none() {
        return Ok(Vec::new());
    }
    sat.values.truncate(last + 1);
    Ok(sat.values)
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
    use crate::{not, var};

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
