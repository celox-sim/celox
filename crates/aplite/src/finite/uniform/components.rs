//! Factor independent conjunctions before selecting a representation.
use super::*;

#[derive(Default)]
struct Part {
    terms: Vec<Term>,
    variables: HashMap<String, Sort>,
    projection: Env,
}

// Use the original support, including hidden variables and the operands
// of eliminated equations. Each shared subexpression joins its owners,
// so even a shared DAG needs only one traversal of its children.
fn partition(
    formula: &Term,
    variables: &HashMap<String, Sort>,
    selected: &HashSet<&str>,
    b: &mut Budget,
) -> Res<Option<Vec<Part>>> {
    if formula.0.op != "and" {
        return Ok(None);
    }
    let mut pending = vec![formula];
    let mut seen = HashSet::new();
    let mut terms = Vec::new();
    let mut groups = Aliases::default();
    let mut owners = HashMap::new();
    while let Some(term) = pending.pop() {
        b.tick(1)?;
        if !seen.insert(term) || term.0.op == "true" {
            continue;
        }
        if term.0.op == "and" {
            pending.extend(term.0.args.iter().rev());
            continue;
        }
        let index = groups.intern(terms.len().to_string());
        terms.push(term);
        let mut todo = vec![term];
        while let Some(t) = todo.pop() {
            b.tick(1)?;
            if t.0.args.is_empty() && !t.0.op.starts_with('@') {
                continue;
            }
            if let Some(previous) = owners.insert(t, index) {
                groups.join(index.to_string(), previous.to_string(), b)?;
            } else {
                todo.extend(&t.0.args);
            }
        }
    }
    if terms.is_empty() {
        return Ok(None);
    }
    let mut parts = BTreeMap::<usize, Part>::new();
    for (i, term) in terms.into_iter().enumerate() {
        parts
            .entry(groups.root(i, b)?)
            .or_default()
            .terms
            .push(term.clone());
    }
    for (name, sort) in variables {
        b.tick(1)?;
        let t = crate::var(name.clone(), sort.clone());
        let id = match owners.get(&t) {
            Some(&i) => groups.root(i, b)?,
            None => usize::MAX, // free projected words
        };
        let part = parts.entry(id).or_default();
        part.variables.insert(name.clone(), sort.clone());
        if selected.contains(name.as_str()) {
            part.projection.insert(name.clone(), t);
        }
    }
    // Bound the number of arbitrary-precision divisions per rank.
    Ok((2..=256)
        .contains(&parts.len())
        .then(|| parts.into_values().collect()))
}

fn conjunction(terms: &[Term]) -> Term {
    match terms {
        [] => crate::boolv(true),
        [t] => t.clone(),
        _ => {
            let (left, right) = terms.split_at(terms.len() / 2);
            crate::and(conjunction(left), conjunction(right))
        }
    }
}

pub(super) fn compile(
    mut blast: Blast,
    formula: &Term,
    projection: &Env,
    variables: HashMap<String, Sort>,
    selected: &HashSet<&str>,
    b: &mut Budget,
) -> Res<Plan> {
    let Some(parts) = partition(formula, &variables, selected, b)? else {
        return Plan::compile(&mut blast, formula, projection, variables, selected, b);
    };

    let original = b.limits.clone();
    let mut plans = Vec::new();
    let mut total = BigUint::from(1u8);
    let mut count_words = original.max_clauses;
    let mut clauses = original.max_clauses;
    for part in parts {
        b.tick((part.terms.len() + part.variables.len()) as u64)?;
        let mut local = Blast::new();
        local.lookup.source_nodes = blast.lookup.source_nodes;
        for name in part.variables.keys() {
            if let Some(rhs) = blast.aliases.definitions.remove(name) {
                local.aliases.definitions.insert(name.clone(), rhs);
            }
        }
        for term in &part.terms {
            if let Some(bits) = blast.memo.remove(term) {
                local.memo.insert(term.clone(), bits);
            }
        }
        b.limits.max_clauses = clauses.min(count_words);
        let plan = Plan::compile(
            &mut local,
            &conjunction(&part.terms),
            &part.projection,
            part.variables,
            selected,
            b,
        )?;
        // One budget across all components. Each new encoder reserves
        // literal 1 and its unit clause, already paid for by the query.
        b.limits.max_variables -= local.vars - 1;
        clauses -= local.clauses.len() - 1;
        let (nodes, words) = match &plan {
            Plan::Bits { diagram, .. } => diagram.storage(),
            Plan::Sum(sum) => sum.storage(),
            Plan::Dpll(tree) => tree.storage(),
            Plan::Buckets(tree) => tree.storage(),
            Plan::Distinct(_) | Plan::Modular(_) => (0, plan.count().bits().div_ceil(64) as usize),
            Plan::Product { .. } => unreachable!("flat partition"),
        };
        b.limits.max_terms = b
            .limits
            .max_terms
            .checked_sub(nodes)
            .ok_or("uniform decision diagram node limit exceeded")?;
        count_words = count_words
            .checked_sub(words)
            .ok_or("uniform count storage limit exceeded")?;
        b.tick(
            (1 + total.bits().div_ceil(64)).saturating_mul(1 + plan.count().bits().div_ceil(64)),
        )?;
        total *= plan.count();
        if total.bits().div_ceil(64) as usize > count_words {
            return Err("uniform count storage limit exceeded".into());
        }
        plans.push(plan);
    }
    b.limits = original;
    Ok(Plan::Product { plans, total })
}
