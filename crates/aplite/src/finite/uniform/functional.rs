//! Eliminate the dependent word of a single total functional equation.
use super::*;
use crate::{bv, node};

/// After `validate_scalar`, look for a bijection between assignments to all
/// other projected inputs and solutions. A hidden input to the definition
/// could give the same projected inputs several different output values.
pub(super) fn recoverable(
    formula: &Term,
    selected: &HashSet<&str>,
    b: &mut Budget,
) -> Res<Option<(String, Term)>> {
    let mut term = formula;
    let (left, right) = loop {
        b.tick(1)?;
        term = match (operation(term)?, term.0.args.as_slice()) {
            (Op::Eq, [left, right]) => break (left, right),
            (Op::And, [x, y]) if x.0.op == "true" => y,
            (Op::And, [x, y]) if y.0.op == "true" => x,
            // SV truth(ite(predicate, 1'b1, 1'b0)).
            (Op::Not, [test]) => {
                let [bit, zero] = test.0.args.as_slice() else {
                    return Ok(None);
                };
                let [predicate, yes, no] = bit.0.args.as_slice() else {
                    return Ok(None);
                };
                if test.0.op != "="
                    || bit.0.op != "ite"
                    || *yes != bv(1, 1)
                    || *no != bv(1, 0)
                    || no != zero
                {
                    return Ok(None);
                }
                predicate
            }
            _ => return Ok(None),
        };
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
            if let Some(name) = t.0.op.strip_prefix('@')
                && (name == output.as_str() || !selected.contains(name))
            {
                return Ok(None);
            }
            pending.extend(t.0.args.iter().rev().map(|arg| (arg, depth + 1)));
        }
        return Ok(Some((output, value)));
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
