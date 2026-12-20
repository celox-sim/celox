//! Factor independent conjunctions before selecting a representation.
use super::*;

#[derive(Default)]
struct Part {
    terms: Vec<Term>,
    variables: HashMap<String, Sort>,
    projection: Env,
}

// A Boolean carried through a one-bit value and tested for nonzero is
// still the original predicate. Expose the conjunction underneath for
// partitioning. The caller already validated the source DAG.
fn predicate(t: &Term) -> &Term {
    if t.0.op == "not"
        && let [test] = t.0.args.as_slice()
        && test.0.op == "="
        && let [value, zero] = test.0.args.as_slice()
        && value.0.op == "ite"
        && let [condition, one, other] = value.0.args.as_slice()
        && zero == other
        && one.0.op == "(_ bv1 1)"
        && zero.0.op == "(_ bv0 1)"
    {
        condition
    } else {
        t
    }
}

struct Word {
    name: String,
    width: u32,
    fixed: u64,
    free: u64,
}

/// Independent variables whose bits are either fixed or unconstrained.
/// Their product is itself a single radix, even for thousands of words.
pub(super) struct Words {
    entries: Vec<Word>,
    pub(super) total: BigUint,
}

impl Words {
    pub(super) fn unrank(&self, rank: &BigUint) -> BTreeMap<String, Scalar> {
        let mut bits = (0..rank.bits()).map(|i| rank.bit(i));
        self.entries
            .iter()
            .map(|word| {
                let mut value = word.fixed;
                let mut free = word.free;
                while free != 0 {
                    if bits.next().unwrap_or(false) {
                        value |= 1 << free.trailing_zeros();
                    }
                    free &= free - 1;
                }
                (
                    word.name.clone(),
                    Scalar::Bv {
                        width: word.width,
                        value,
                    },
                )
            })
            .collect()
    }
}

// Recognize equalities on one word, including masks. A contradictory
// equality goes to the ordinary solver, which reports the empty product.
fn fixed_bits(part: &Part) -> Option<Word> {
    if part.variables.len() != 1 {
        return None;
    }
    let (name, &Sort::Bv(width)) = part.variables.iter().next()? else {
        return None;
    };
    let mut fixed = 0;
    let mut known = 0;
    for term in &part.terms {
        if term.0.op != "=" {
            return None;
        }
        let [a, b] = term.0.args.as_slice() else {
            return None;
        };
        let (word, value) = match (operation(a).ok()?, operation(b).ok()?) {
            (Op::Word(n), _) => (b, n),
            (_, Op::Word(n)) => (a, n),
            _ => return None,
        };
        let bits = match operation(word).ok()? {
            Op::Variable(_) => mask(width),
            Op::BAnd => match (
                operation(&word.0.args[0]).ok()?,
                operation(&word.0.args[1]).ok()?,
            ) {
                (Op::Variable(_), Op::Word(bits)) | (Op::Word(bits), Op::Variable(_)) => bits,
                _ => return None,
            },
            _ => return None,
        };
        if value & !bits != 0 || (value ^ fixed) & bits & known != 0 {
            return None;
        }
        fixed |= value;
        known |= bits;
    }
    let free = if part.projection.is_empty() {
        0
    } else {
        mask(width) & !known
    };
    Some(Word {
        name: name.clone(),
        width,
        fixed,
        free,
    })
}

// Use the original support, including hidden variables and the operands
// of eliminated equations. Only subexpressions containing a variable
// join their owners. In particular, reusing the same arithmetic constant
// in otherwise independent clauses does not connect them.
fn partition(
    formula: &Term,
    variables: &HashMap<String, Sort>,
    selected: &HashSet<&str>,
    b: &mut Budget,
) -> Res<Option<Vec<Part>>> {
    let formula = predicate(formula);
    if formula.0.op != "and" {
        return Ok(None);
    }
    let mut pending = vec![formula];
    let mut seen = HashSet::new();
    let mut terms = Vec::new();
    let mut groups = Groups::default();
    let mut owners = HashMap::<&Term, Option<usize>>::new();
    while let Some(term) = pending.pop() {
        b.tick(1)?;
        if !seen.insert(term) || term.0.op == "true" {
            continue;
        }
        let term = predicate(term);
        if term.0.op == "and" {
            pending.extend(term.0.args.iter().rev());
            continue;
        }
        let index = groups.push();
        terms.push(term);
        let mut todo = vec![(term, false)];
        while let Some((t, visited)) = todo.pop() {
            b.tick(1)?;
            if let Some(owner) = owners.get(t) {
                if let Some(previous) = owner {
                    groups.join(index, *previous, b)?;
                }
            } else if t.0.args.is_empty() {
                owners.insert(t, t.0.op.starts_with('@').then_some(index));
            } else if visited {
                let variable = t.0.args.iter().any(|arg| owners[arg].is_some());
                owners.insert(t, variable.then_some(index));
            } else {
                todo.push((t, true));
                todo.extend(t.0.args.iter().map(|child| (child, false)));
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
            Some(&Some(i)) => groups.root(i, b)?,
            _ => usize::MAX, // free projected words
        };
        let part = parts.entry(id).or_default();
        part.variables.insert(name.clone(), sort.clone());
        if selected.contains(name.as_str()) {
            part.projection.insert(name.clone(), t);
        }
    }
    Ok((parts.len() >= 2).then(|| parts.into_values().collect()))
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
    blast: &Blast,
    formula: &Term,
    variables: &HashMap<String, Sort>,
    selected: &HashSet<&str>,
    derived: &mut Vec<(String, Term)>,
    b: &mut Budget,
) -> Res<Option<Plan>> {
    let Some(parts) = partition(formula, variables, selected, b)? else {
        return Ok(None);
    };

    let mut words = Vec::new();
    let mut remaining = Vec::new();
    for part in parts {
        b.tick((part.terms.len() + part.variables.len()) as u64)?;
        if let Some(word) = fixed_bits(&part) {
            words.push(word);
        } else if part.terms.is_empty() && part.variables.values().all(|s| matches!(s, Sort::Bv(_)))
        {
            let mut names: Vec<_> = part.variables.keys().collect();
            names.sort_unstable();
            for name in names {
                let Sort::Bv(width) = part.variables[name] else {
                    unreachable!()
                };
                words.push(Word {
                    name: name.clone(),
                    width,
                    fixed: 0,
                    free: if selected.contains(name.as_str()) {
                        mask(width)
                    } else {
                        0
                    },
                });
            }
        } else {
            remaining.push(part);
        }
    }
    let original = b.limits.clone();
    let mut plans = Vec::new();
    let mut total = BigUint::from(1u8);
    let mut count_words = original.max_clauses;
    let mut clauses = original.max_clauses;
    if !words.is_empty() {
        let bits = words
            .iter()
            .map(|w| w.free.count_ones() as usize)
            .sum::<usize>();
        b.tick((bits + words.len()) as u64)?;
        if words.len() >= b.limits.max_variables {
            return Err("finite solver variable budget exhausted".into());
        }
        b.limits.max_variables -= words.len();
        count_words = count_words
            .checked_sub(1 + bits / 64)
            .ok_or("uniform count storage limit exceeded")?;
        total <<= bits;
        plans.push(Plan::Words(Words {
            entries: words,
            total: total.clone(),
        }));
    }
    for part in remaining {
        let mut local = Blast::new();
        local.lookup.source_nodes = blast.lookup.source_nodes;
        b.limits.max_clauses = clauses.min(count_words);
        let plan = Plan::compile(
            &mut local,
            &conjunction(&part.terms),
            &part.projection,
            part.variables,
            false,
            derived,
            b,
        )?;
        // One budget across all components. Each new encoder reserves
        // literal 1 and its unit clause, already paid for by the query.
        b.limits.max_variables -= local.vars - 1;
        clauses -= local.clauses.len() - 1;
        let (nodes, words) = match &plan {
            Plan::Bits { diagram, .. } => diagram.storage(),
            Plan::Affine(a) => a.storage(),
            Plan::Pairs(p) => p.storage(),
            Plan::Sum(sum) => sum.storage(),
            Plan::Quotas(table) => table.storage(),
            Plan::Matching(m) => m.storage(),
            Plan::Dpll(tree) => tree.storage(),
            Plan::Buckets(tree) => tree.storage(),
            Plan::Distinct(_) | Plan::Modular(_) => (0, plan.count().bits().div_ceil(64) as usize),
            Plan::Words(_) | Plan::Product { .. } => unreachable!("flat partition"),
        };
        b.limits.max_terms = b
            .limits
            .max_terms
            .checked_sub(nodes)
            .ok_or("uniform decision diagram node limit exceeded")?;
        count_words = count_words
            .checked_sub(words)
            .ok_or("uniform count storage limit exceeded")?;
        // Account for the mixed-radix product and the corresponding
        // rank division by their word lengths, not a component limit.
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
    Ok(Some(Plan::Product { plans, total }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{and, bv, eq, ite, node, not, var};

    #[test]
    fn shared_constant_expressions_do_not_connect_variables() {
        let x = var("x".into(), Sort::Bv(8));
        let y = var("y".into(), Sort::Bv(8));
        let minus_one = node(Sort::Bv(8), "bvsub", vec![bv(8, 0), bv(8, 1)]);
        let formula = and(eq(x.clone(), minus_one.clone()), eq(y.clone(), minus_one));
        let projection = Env::from([("x".into(), x), ("y".into(), y)]);
        let sampler = UniformSampler::new(&formula, &projection, Limits::default()).unwrap();
        assert!(matches!(&*sampler.plan, Plan::Product { plans, .. } if plans.len() == 2));
        assert_eq!(sampler.count(), &BigUint::from(1u8));
        assert!(
            sampler
                .model_at(&BigUint::ZERO)
                .unwrap()
                .original_formula_validated
        );
    }

    #[test]
    fn independent_masked_words_preserve_projected_ranks() {
        let w = |name: &str| var(name.into(), Sort::Bv(4));
        let masked = |v, m, x| eq(node(Sort::Bv(4), "bvand", vec![v, bv(4, m)]), bv(4, x));
        let x = w("x");
        let y = w("y");
        let hidden = w("hidden");
        let formula = and(
            and(masked(x.clone(), 10, 8), masked(y.clone(), 7, 3)),
            masked(hidden, 1, 1),
        );
        let projection = Env::from([("first".into(), x.clone()), ("second".into(), y.clone())]);
        let sampler = UniformSampler::new(&formula, &projection, Limits::default()).unwrap();
        assert_eq!(sampler.count(), &BigUint::from(8u8));
        let mut seen = HashSet::new();
        for rank in 0..8u8 {
            let result = sampler.model_at(&BigUint::from(rank)).unwrap();
            assert!(result.original_formula_validated);
            assert!(seen.insert((
                result.context_values["first"].word(),
                result.context_values["second"].word()
            )));
        }
        let conflict = and(formula, masked(x, 8, 0));
        assert_eq!(
            UniformSampler::new(&conflict, &projection, Limits::default())
                .unwrap()
                .count(),
            &BigUint::ZERO
        );
    }

    #[test]
    fn separate_fixed_and_free_words_before_blasting() {
        let mut vars = Env::new();
        let carry = |p| not(eq(ite(p, bv(1, 1), bv(1, 0)), bv(1, 0)));
        let mut clauses = Vec::new();
        for index in 0..4096 {
            let name = index.to_string();
            let word = var(name.clone(), Sort::Bv(64));
            if index % 16 != 0 {
                clauses.push(carry(eq(word.clone(), bv(64, 0))));
            }
            vars.insert(name, word);
        }
        let formula = carry(conjunction(&clauses));
        let sampler = UniformSampler::new(&formula, &vars, Limits::default()).unwrap();
        assert_eq!(sampler.count(), &(BigUint::from(1u8) << 16384usize));
        let result = sampler.model_at(&(sampler.count() - 1u8)).unwrap();
        assert!(result.original_formula_validated);
        assert_eq!(result.context_values["0"].word(), u64::MAX);
        assert_eq!(result.context_values["4095"].word(), 0);
    }
}
