//! Eliminate acyclic definitions implied by mandatory conjuncts.
mod gates;
use super::*;
use crate::{bv, node};

struct Definition<'a> {
    equation: Option<&'a Term>,
    name: String,
    value: Term,
    inputs: Vec<&'a str>,
}

/// The source has already been validated. Each removed equation gives a
/// unique extension of the remaining projection, regardless of how many
/// hidden witnesses there are. Keep all other conjuncts, including any
/// additional equations for the same output.
pub(super) fn eliminate(
    formula: &Term,
    selected: &HashSet<&str>,
    blast: &mut Blast,
    b: &mut Budget,
) -> Res<Vec<(String, Term)>> {
    let mut pending = vec![formula];
    let mut seen = HashSet::new();
    let mut outputs = HashMap::new();
    let mut defs = Vec::new();
    let mut clauses = gates::Clauses::default();
    // Shared RHSs can have many more dependencies than source DAG nodes.
    let mut edges_left = b.limits.max_terms;
    while let Some(t) = pending.pop() {
        b.tick(1)?;
        if !seen.insert(t) {
            continue;
        }
        let unwrapped = predicate(t, b)?;
        if !std::rc::Rc::ptr_eq(&unwrapped.0, &t.0) && !seen.insert(unwrapped) {
            continue;
        }
        let t = unwrapped;
        if t.0.op == "and" {
            pending.extend(t.0.args.iter().rev());
        } else if t.0.op == "or" {
            clauses.add(t);
        } else if let Some(def) = recoverable(t, selected, b)?
            && !outputs.contains_key(&def.name)
        {
            let Some(left) = edges_left.checked_sub(def.inputs.len()) else {
                break;
            };
            edges_left = left;
            outputs.insert(def.name.clone(), defs.len());
            defs.push(def);
        }
    }

    for def in clauses.definitions(selected, b)? {
        if outputs.contains_key(&def.name) {
            continue;
        }
        let Some(left) = edges_left.checked_sub(def.inputs.len()) else {
            break;
        };
        edges_left = left;
        outputs.insert(def.name.clone(), defs.len());
        defs.push(def);
    }

    // Process definitions in dependency order. Cycles and anything
    // depending on a cycle stay in the general decision diagram.
    let mut users = vec![Vec::new(); defs.len()];
    let mut waiting = vec![0; defs.len()];
    let mut ready = Vec::new();
    for (i, def) in defs.iter().enumerate() {
        b.tick(1 + def.inputs.len() as u64)?;
        for input in &def.inputs {
            if let Some(&j) = outputs.get(*input) {
                users[j].push(i);
                waiting[i] += 1;
            }
        }
        if waiting[i] == 0 {
            ready.push(i);
        }
    }

    let mut derived = Vec::new();
    while let Some(i) = ready.pop() {
        b.tick(1 + users[i].len() as u64)?;
        let def = &defs[i];
        // Skip the defining conjunct. The encoder expands the RHS lazily
        // if a remaining constraint actually observes this word.
        if let Some(equation) = def.equation {
            blast.memo.insert(
                equation.clone(),
                Bits {
                    sort: Sort::Bool,
                    bits: vec![TRUE],
                },
            );
        }
        blast
            .aliases
            .definitions
            .insert(def.name.clone(), def.value.clone());
        derived.push((def.name.clone(), def.value.clone()));
        for &j in &users[i] {
            waiting[j] -= 1;
            if waiting[j] == 0 {
                ready.push(j);
            }
        }
    }
    Ok(derived)
}

pub(super) fn equation<'a>(formula: &'a Term, b: &mut Budget) -> Res<Option<(&'a Term, &'a Term)>> {
    let term = predicate(formula, b)?;
    Ok(match (term.0.op.as_str(), term.0.args.as_slice()) {
        ("=", [left, right]) => Some((left, right)),
        _ => None,
    })
}

/// Unwrap the one-bit truth conversion used by the SV heap.
pub(super) fn predicate<'a>(formula: &'a Term, b: &mut Budget) -> Res<&'a Term> {
    let mut term = formula;
    loop {
        b.tick(1)?;
        term = match (operation(term)?, term.0.args.as_slice()) {
            (Op::And, [x, y]) if x.0.op == "true" => y,
            (Op::And, [x, y]) if y.0.op == "true" => x,
            // SV truth(ite(predicate, 1'b1, 1'b0)).
            (Op::Not, [test]) => {
                let [bit, zero] = test.0.args.as_slice() else {
                    return Ok(term);
                };
                let [predicate, yes, no] = bit.0.args.as_slice() else {
                    return Ok(term);
                };
                if test.0.op != "="
                    || bit.0.op != "ite"
                    || *yes != bv(1, 1)
                    || *no != bv(1, 0)
                    || no != zero
                {
                    return Ok(term);
                }
                predicate
            }
            _ => return Ok(term),
        };
    }
}

// Hidden inputs can give a projected output more than one possible value.
fn recoverable<'a>(
    formula: &'a Term,
    selected: &HashSet<&'a str>,
    b: &mut Budget,
) -> Res<Option<Definition<'a>>> {
    let Some((left, right)) = equation(formula, b)? else {
        return Ok(None);
    };
    for (lhs, rhs) in [(left, right), (right, left)] {
        let (output, value) = match (operation(lhs)?, lhs.0.args.as_slice()) {
            (Op::Variable(name), _) => (name, rhs.clone()),
            (Op::Mul, [x, y]) => {
                let (name, k) = match (operation(x)?, operation(y)?) {
                    (Op::Variable(name), Op::Word(k)) | (Op::Word(k), Op::Variable(name))
                        if k & 1 == 1 =>
                    {
                        (name, k)
                    }
                    _ => continue,
                };
                let Sort::Bv(width) = lhs.0.sort else {
                    continue;
                };
                let args = vec![rhs.clone(), bv(width, inverse_odd(k))];
                (name, node(Sort::Bv(width), "bvmul", args))
            }
            _ => continue,
        };
        if !selected.contains(output.as_str()) {
            continue;
        }
        // This expression is evaluated with a fresh memo before source
        // replay. Charge the same visits, including any inverse we built.
        let mut inputs = Vec::new();
        let mut pending = vec![(&value, 0usize)];
        let mut seen = HashSet::new();
        while let Some((t, depth)) = pending.pop() {
            b.tick(1)?;
            if depth > b.limits.max_depth {
                return Err("finite solver term depth budget exhausted".into());
            }
            if !seen.insert(t) {
                continue;
            }
            if let Some(name) = t.0.op.strip_prefix('@') {
                let Some(&input) = selected.get(name) else {
                    return Ok(None);
                };
                if input == output {
                    return Ok(None);
                }
                inputs.push(input);
            }
            pending.extend(t.0.args.iter().rev().map(|arg| (arg, depth + 1)));
        }
        return Ok(Some(Definition {
            equation: Some(formula),
            name: output,
            value,
            inputs,
        }));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{and, boolv, eq, ite, not, var};

    fn mul(a: Term, b: Term) -> Term {
        node(a.0.sort.clone(), "bvmul", vec![a, b])
    }

    #[test]
    fn sv_product_has_one_rank_per_pair_of_factors() {
        let word = |name: &str| var(name.into(), Sort::Bv(64));
        let relation = eq(mul(word("a"), word("b")), word("c"));
        let bit = ite(relation, bv(1, 1), bv(1, 0));
        let formula = and(boolv(true), not(eq(bit, bv(1, 0))));
        let projection = Env::from(["a", "b", "c"].map(|s| (s.into(), word(s))));
        let sampler = UniformSampler::new(&formula, &projection, Limits::default()).unwrap();
        assert_eq!(sampler.count(), &(BigUint::from(1u8) << 128usize));
        for rank in [0, 0x1234_5678_9abc_def0, u128::MAX] {
            let model = sampler.model_at(&rank.into()).unwrap();
            assert!(model.original_formula_validated);
            let value = |name: &str| model.assignments[name].word();
            assert_eq!(value("c"), value("a").wrapping_mul(value("b")));
        }
    }

    #[test]
    fn a_shared_rhs_is_visited_as_a_dag() {
        let x = var("x".into(), Sort::Bv(32));
        let y = var("y".into(), Sort::Bv(32));
        let mut rhs = x.clone();
        for _ in 0..40 {
            rhs = mul(rhs.clone(), rhs);
        }
        let formula = eq(y.clone(), rhs);
        let projection = Env::from([("x".into(), x), ("y".into(), y)]);
        let limits = Limits {
            max_work: 10_000,
            ..Limits::default()
        };
        let sampler = UniformSampler::new(&formula, &projection, limits).unwrap();
        assert_eq!(sampler.count(), &BigUint::from(1u64 << 32));
        assert!(
            sampler
                .model_at(&3u8.into())
                .unwrap()
                .original_formula_validated
        );
    }

    #[test]
    fn shared_term_depth_is_checked_in_replay_order() {
        let x = var("x".into(), Sort::Bv(2));
        let y = var("y".into(), Sort::Bv(2));
        let t = node(Sort::Bv(2), "bvnot", vec![x.clone()]);
        let nested = node(Sort::Bv(2), "bvnot", vec![t.clone()]);
        let projection = Env::from([("x".into(), x), ("y".into(), y.clone())]);
        // With the nested use first, replay reaches x at depth four.
        // With the shallow use first, the nested use reuses the memo.
        for (args, required) in [(vec![nested.clone(), t.clone()], 4), (vec![t, nested], 3)] {
            let formula = eq(y.clone(), node(Sort::Bv(2), "bvadd", args));
            let prepare = |max_depth| {
                let limits = Limits {
                    max_depth,
                    ..Limits::default()
                };
                UniformSampler::new(&formula, &projection, limits)
            };
            assert!(prepare(required - 1).is_err());
            let sampler = prepare(required).unwrap();
            for rank in 0..4u8 {
                assert!(
                    sampler
                        .model_at(&rank.into())
                        .unwrap()
                        .original_formula_validated
                );
            }
        }
    }

    #[test]
    fn odd_factor_is_invertible_at_every_supported_width() {
        let factor = 0x9e37_79b9_7f4a_7c15;
        for width in 1..=64 {
            let x = var("x".into(), Sort::Bv(width));
            let product = mul(bv(width, factor), x.clone());
            let formula = eq(bv(width, u64::MAX), product);
            let projection = Env::from([("input".into(), x)]);
            let sampler = UniformSampler::new(&formula, &projection, Limits::default()).unwrap();
            assert_eq!(sampler.count(), &BigUint::from(1u8));
            let model = sampler.model_at(&BigUint::ZERO).unwrap();
            let value = model.context_values["input"].word();
            assert_eq!(value.wrapping_mul(factor) & mask(width), mask(width));
        }
    }

    #[test]
    fn sv_wrapped_foreach_conjunction_eliminates_all_definitions() {
        let word = |name: &str| var(name.into(), Sort::Bv(64));
        let carry = |p: Term| not(eq(ite(p, bv(1, 1), bv(1, 0)), bv(1, 0)));
        let [x, y, z] = ["x", "y", "z"].map(word);
        let formula = carry(and(
            carry(eq(y.clone(), x.clone())),
            carry(eq(z.clone(), y.clone())),
        ));
        let projection = Env::from([("x".into(), x), ("y".into(), y), ("z".into(), z)]);
        let sampler = UniformSampler::new(&formula, &projection, Limits::default()).unwrap();
        assert_eq!(sampler.count(), &(BigUint::from(1u8) << 64usize));
        for rank in [0u64, 0x0123_4567_89ab_cdef, u64::MAX] {
            let model = sampler.model_at(&rank.into()).unwrap();
            assert!(model.original_formula_validated);
            let vx = model.assignments["x"].word();
            assert_eq!(model.assignments["y"].word(), vx);
            assert_eq!(model.assignments["z"].word(), vx);
        }
    }

    #[test]
    fn nonfunctional_relations_keep_their_original_counts() {
        let x = var("x".into(), Sort::Bv(4));
        let hidden = var("y".into(), Sort::Bv(4));
        let projection = Env::from([("input".into(), x.clone())]);
        for (formula, count) in [
            (eq(x.clone(), mul(hidden, bv(4, 2))), 8u8),
            (eq(x.clone(), mul(x.clone(), x.clone())), 2),
            (eq(mul(x.clone(), bv(4, 2)), bv(4, 0)), 2),
            (not(eq(x.clone(), bv(4, 1))), 15),
            (and(eq(x.clone(), bv(4, 0)), eq(x.clone(), bv(4, 1))), 0),
        ] {
            let sampler = UniformSampler::new(&formula, &projection, Limits::default()).unwrap();
            assert_eq!(sampler.count(), &BigUint::from(count));
        }
        let malformed = eq(x, bv(3, 1));
        assert!(UniformSampler::new(&malformed, &projection, Limits::default()).is_err());
    }
}
