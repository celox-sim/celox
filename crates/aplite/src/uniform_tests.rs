use crate::{
    Env, Limits, Scalar, Sort, Term, UniformSampler, Verdict, and, boolv, bv, eq,
    finite::evaluate_scalar_terms, ite, node, var,
};
use num_bigint::BigUint;
use std::collections::BTreeSet;

// Each projected tuple must have exactly one rank, regardless of how many
// assignments to hidden variables can witness it. Replay the whole witness.
fn check_ranks(formula: &Term, projection: &Env, mut expected: BTreeSet<Vec<u64>>) {
    let sampler = UniformSampler::new(formula, projection, Limits::default()).unwrap();
    let count = expected.len();
    assert_eq!(sampler.count(), &BigUint::from(count));
    assert!(sampler.model_at(sampler.count()).is_err());
    if count == 0 {
        let result = sampler.sample_with(|| panic!("empty solution set"));
        assert_eq!(result.verdict, Verdict::Unsat);
        assert!(result.assignments.is_empty() && result.context_values.is_empty());
    }
    let terms = Env::from([("ok".into(), formula.clone())]);
    for rank in 0..count {
        let result = sampler.model_at(&rank.into()).unwrap();
        assert_eq!(result.verdict, Verdict::Sat);
        assert!(result.original_formula_validated);
        let replay =
            |terms| evaluate_scalar_terms(terms, &result.assignments, Limits::default()).unwrap();
        assert_eq!(replay(&terms)["ok"], Scalar::Bool(true));
        assert_eq!(replay(projection), result.context_values);
        let tuple: Vec<_> = result
            .context_values
            .values()
            .map(|s| match s {
                Scalar::Bool(b) => u64::from(*b),
                Scalar::Bv { value, .. } => *value,
            })
            .collect();
        assert!(
            expected.remove(&tuple),
            "unexpected or repeated tuple {tuple:?}"
        );
        let sample = sampler.sample_with(|| rank as u64);
        assert_eq!(sample.verdict, Verdict::Sat);
        assert_eq!(sample.context_values, result.context_values);
    }
    assert!(expected.is_empty());
}

#[test]
fn every_boolean_relation_and_projection_has_one_rank_per_tuple() {
    let vars = [var("x".into(), Sort::Bool), var("y".into(), Sort::Bool)];
    for mask in 0..16u8 {
        let rows: Vec<_> = (0u64..4).filter(|i| mask & (1 << i) != 0).collect();
        let mut formula = boolv(false);
        for &i in &rows {
            let row = and(
                eq(vars[0].clone(), boolv(i & 1 != 0)),
                eq(vars[1].clone(), boolv(i & 2 != 0)),
            );
            formula = node(Sort::Bool, "or", vec![formula, row]);
        }
        for select in 0..4 {
            let bits: Vec<_> = (0usize..2).filter(|i| select & (1 << i) != 0).collect();
            let projection = bits
                .iter()
                .map(|&i| (format!("label{i}"), vars[i].clone()))
                .collect();
            let expected = rows
                .iter()
                .map(|row| bits.iter().map(|i| (row >> i) & 1).collect())
                .collect();
            check_ranks(&formula, &projection, expected);
        }
    }
}

#[test]
fn hidden_mux_and_wrapping_arithmetic_preserve_joint_counts() {
    let x = var("x".into(), Sort::Bv(3));
    let y = var("y".into(), Sort::Bv(3));
    let op = |name| node(Sort::Bv(3), name, vec![x.clone(), y.clone()]);
    let result = ite(var("select".into(), Sort::Bool), op("bvadd"), op("bvmul"));
    let projection = Env::from([("a".into(), x), ("b".into(), y)]);
    for k in 0..8 {
        let mut expected = BTreeSet::new();
        for a in 0..8 {
            for b in 0..8 {
                if (a + b) % 8 == k || (a * b) % 8 == k {
                    expected.insert(vec![a, b]);
                }
            }
        }
        check_ranks(&eq(result.clone(), bv(3, k)), &projection, expected);
    }
}

#[test]
fn sparse_aliased_words_reject_excess_ranks_without_bias() {
    let x = var("x".into(), Sort::Bv(64));
    let y = var("y".into(), Sort::Bv(64));
    let values = [0, 1 << 63, u64::MAX];
    let inside = values.into_iter().fold(boolv(false), |rest, k| {
        node(Sort::Bool, "or", vec![rest, eq(x.clone(), bv(64, k))])
    });
    let formula = and(eq(x.clone(), y.clone()), inside);
    let projection = Env::from([("first".into(), y), ("second".into(), x)]);
    check_ranks(&formula, &projection, values.map(|k| vec![k, k]).into());
    let sampler = UniformSampler::new(&formula, &projection, Limits::default()).unwrap();
    for rank in 0..3u64 {
        let mut words = [3, u64::MAX, !3 | rank].into_iter();
        let sample = sampler.sample_with(|| words.next().unwrap());
        assert_eq!(words.len(), 0);
        assert_eq!(
            sample.assignments,
            sampler.model_at(&rank.into()).unwrap().assignments
        );
    }
    let mut draws = 0;
    let exhausted = sampler.sample_with(|| {
        draws += 1;
        3
    });
    assert_eq!(draws, 128);
    assert_eq!(exhausted.verdict, Verdict::Unknown);
    assert!(!exhausted.original_formula_validated);
    assert!(exhausted.assignments.is_empty() && exhausted.context_values.is_empty());
}

#[test]
fn free_projection_can_consume_more_than_one_word_of_entropy() {
    let projection = Env::from([
        ("data".into(), var("x".into(), Sort::Bv(64))),
        ("flag".into(), var("y".into(), Sort::Bool)),
    ]);
    let sampler = UniformSampler::new(&boolv(true), &projection, Limits::default()).unwrap();
    assert_eq!(sampler.count(), &(BigUint::from(1u8) << 65usize));
    let mut words = [42, u64::MAX].into_iter();
    let sample = sampler.sample_with(|| words.next().unwrap());
    assert_eq!(words.len(), 0);
    let rank = (BigUint::from(1u8) << 64usize) + 42u64;
    assert_eq!(
        sample.context_values,
        sampler.model_at(&rank).unwrap().context_values
    );
    assert_ne!(
        sample.context_values,
        sampler.model_at(&42u64.into()).unwrap().context_values
    );
}

#[test]
fn preparation_fails_closed_on_invalid_projection_and_resource_limits() {
    let x = var("x".into(), Sort::Bool);
    for projection in [
        Env::from([("one".into(), x.clone()), ("two".into(), x.clone())]),
        Env::from([("constant".into(), boolv(true))]),
        Env::from([("wide".into(), var("wide".into(), Sort::Bv(65)))]),
        Env::from([("conflict".into(), var("x".into(), Sort::Bv(1)))]),
        Env::from([("memory".into(), var("m".into(), Sort::Mem(2, 8)))]),
    ] {
        assert!(UniformSampler::new(&x, &projection, Limits::default()).is_err());
    }
    let dead = ite(
        boolv(true),
        x.clone(),
        node(Sort::Bool, "unsupported", vec![]),
    );
    assert!(UniformSampler::new(&dead, &Env::new(), Limits::default()).is_err());
    let projection = Env::from([("flag".into(), x.clone())]);
    let sampler = UniformSampler::new(&x, &projection, Limits::default()).unwrap();
    for limits in [
        Limits {
            max_work: sampler.preparation_work() - 1,
            ..Limits::default()
        },
        Limits {
            timeout_ms: 0,
            ..Limits::default()
        },
        Limits {
            max_terms: 0,
            ..Limits::default()
        },
        Limits {
            max_variables: 0,
            ..Limits::default()
        },
    ] {
        assert!(UniformSampler::new(&x, &projection, limits).is_err());
    }
}

#[test]
fn wide_hidden_equalities_need_no_enumeration_of_projected_values() {
    let x = var("x".into(), Sort::Bv(64));
    let y = var("y".into(), Sort::Bv(64));
    for shown in [x.clone(), y.clone()] {
        let projection = Env::from([("shown".into(), shown)]);
        let sampler =
            UniformSampler::new(&eq(x.clone(), y.clone()), &projection, Limits::default()).unwrap();
        assert_eq!(sampler.count(), &(BigUint::from(1u8) << 64usize));
        for rank in [0, 1, u64::MAX] {
            let sample = sampler.model_at(&rank.into()).unwrap();
            assert_eq!(sample.assignments["x"], sample.assignments["y"]);
            assert!(sample.original_formula_validated);
        }
    }
}

// As in class::constraint_powers_and_element_positions, multiple 64-bit
// strobes have a common random size and a separate array is sorted.
#[test]
fn independent_relations_and_shared_popcount_selector() {
    fn count(x: &Term, offset: u32, bits: u32) -> Term {
        if bits == 1 {
            return node(
                Sort::Bv(1),
                format!("(_ extract {offset} {offset})"),
                vec![x.clone()],
            );
        }
        let width = bits.ilog2() + 1;
        let half = |lo| {
            node(
                Sort::Bv(width),
                "(_ zero_extend 1)",
                vec![count(x, lo, bits / 2)],
            )
        };
        node(
            Sort::Bv(width),
            "bvadd",
            vec![half(offset), half(offset + bits / 2)],
        )
    }
    let size = var("size".into(), Sort::Bv(3));
    let mut projection = Env::from([("size".into(), size.clone())]);
    let shift = node(Sort::Bv(7), "(_ zero_extend 4)", vec![size.clone()]);
    let target = node(Sort::Bv(7), "bvshl", vec![bv(7, 1), shift]);
    let mut formula = node(Sort::Bool, "bvult", vec![size, bv(3, 3)]);
    for i in 0..3 {
        let name = format!("strobe{i}");
        let x = var(name.clone(), Sort::Bv(64));
        formula = and(formula, eq(count(&x, 0, 64), target.clone()));
        projection.insert(name, x);
    }
    let mut prev = None;
    let mut bounds = boolv(true);
    for i in 0..5 {
        let name = format!("sorted{i}");
        let x = var(name.clone(), Sort::Bv(32));
        if let Some(last) = prev {
            formula = and(formula, node(Sort::Bool, "bvslt", vec![last, x.clone()]));
        }
        bounds = and(
            bounds,
            node(Sort::Bool, "bvult", vec![x.clone(), bv(32, 10)]),
        );
        projection.insert(name, x.clone());
        prev = Some(x);
    }
    let formula = and(formula, bounds);
    let sampler = UniformSampler::new(&formula, &projection, Limits::default()).unwrap();
    let count = (64u128.pow(3) + 2016u128.pow(3) + 635376u128.pow(3)) * 252;
    assert_eq!(sampler.count(), &BigUint::from(count));
    assert!(
        sampler
            .model_at(&(count - 1).into())
            .unwrap()
            .original_formula_validated
    );
}

#[test]
fn dependent_products_with_residuals_preserve_every_projection() {
    let vars = ["x", "y", "p", "q"].map(|s| var(s.into(), Sort::Bv(2)));
    let [x, y, p, q] = vars.clone();
    let product = eq(p.clone(), node(Sort::Bv(2), "bvmul", vec![x.clone(), y]));
    let sum = eq(q.clone(), node(Sort::Bv(2), "bvadd", vec![p.clone(), x]));
    let keep = node(Sort::Bool, "bvult", vec![q, bv(2, 3)]);
    for mask in 0..16 {
        let bits: Vec<usize> = (0..4).filter(|i| mask & (1 << i) != 0).collect();
        let projection = bits
            .iter()
            .map(|&i| (format!("label{i}"), vars[i].clone()))
            .collect();
        let mut expected = BTreeSet::new();
        for a in 0..4 {
            for b in 0..4 {
                let c = (a * b) % 4;
                let d = (c + a) % 4;
                if d < 3 {
                    expected.insert(bits.iter().map(|&i| [a, b, c, d][i]).collect());
                }
            }
        }
        for pair in [
            and(product.clone(), sum.clone()),
            and(sum.clone(), product.clone()),
        ] {
            check_ranks(&and(pair, keep.clone()), &projection, expected.clone());
        }
    }
}

#[test]
fn cyclic_and_competing_definitions_and_conditional_equalities() {
    let x = var("x".into(), Sort::Bv(2));
    let y = var("y".into(), Sort::Bv(2));
    let projection = Env::from([("a".into(), x.clone()), ("b".into(), y.clone())]);
    let plus = |t: &Term, n| node(Sort::Bv(2), "bvadd", vec![t.clone(), bv(2, n)]);
    let relation = eq(x.clone(), plus(&y, 1));
    let inverse = eq(y.clone(), plus(&x, 3));
    let tuples = (0..4).map(|v| vec![(v + 1) % 4, v]).collect();
    check_ranks(&and(relation.clone(), inverse), &projection, tuples);
    check_ranks(
        &and(relation.clone(), eq(x.clone(), plus(&y, 2))),
        &projection,
        BTreeSet::new(),
    );
    let guard = eq(y.clone(), bv(2, 0));
    let conditional = node(Sort::Bool, "=>", vec![guard, relation]);
    check_ranks(
        &and(conditional, eq(x, bv(2, 2))),
        &projection,
        (1..4).map(|v| vec![2, v]).collect(),
    );
}

#[test]
fn independent_permutation_and_arithmetic_keep_their_own_plans() {
    let mut projection = Env::new();
    let mut relation = boolv(true);
    for i in 0..16 {
        let id = var(format!("id{i}"), Sort::Bv(4));
        for other in projection.values() {
            relation = and(relation, crate::not(eq(id.clone(), other.clone())));
        }
        projection.insert(format!("slot{i}"), id);
    }
    let [a, b, p] = ["a", "b", "p"].map(|s| var(s.into(), Sort::Bv(32)));
    for t in [&a, &b, &p] {
        projection.insert(t.0.op.clone(), t.clone());
    }
    let equation = eq(p, node(Sort::Bv(32), "bvmul", vec![a, b]));
    let formula = and(relation, equation);
    let sampler = UniformSampler::new(&formula, &projection, Limits::default()).unwrap();
    assert_eq!(
        *sampler.count(),
        BigUint::from(20_922_789_888_000u64) << 64usize
    );
    for rank in [BigUint::ZERO, 42u8.into(), sampler.count() - 1u8] {
        assert!(sampler.model_at(&rank).unwrap().original_formula_validated);
    }
}

#[test]
fn components_include_hidden_connections_and_free_projected_words() {
    let [x, y, h, z, free] =
        ["x", "y", "hidden", "z", "free"].map(|name| var(name.into(), Sort::Bv(2)));
    let projection = Env::from([
        ("a".into(), x.clone()),
        ("b".into(), y.clone()),
        ("c".into(), z.clone()),
        ("d".into(), free),
    ]);
    // The two equalities share only the hidden input. Splitting on
    // projection alone would allow x and y to disagree.
    let shared = and(eq(x, h.clone()), eq(h, y));
    let independent = node(Sort::Bool, "bvult", vec![z, bv(2, 3)]);
    let formula = and(shared.clone(), independent);
    let mut expected = BTreeSet::new();
    for value in 0..4 {
        for z in 0..3 {
            for free in 0..4 {
                expected.insert(vec![value, value, z, free]);
            }
        }
    }
    check_ranks(&formula, &projection, expected);
    check_ranks(&and(formula, boolv(false)), &projection, BTreeSet::new());
}

#[test]
fn independent_components_charge_one_query_budget() {
    let x = var("x".into(), Sort::Bool);
    let y = var("y".into(), Sort::Bool);
    let projection = Env::from([("a".into(), x.clone()), ("b".into(), y.clone())]);
    let formula = and(x, y);
    let prepare = |limits| UniformSampler::new(&formula, &projection, limits);
    let ok = prepare(Limits::default()).unwrap();
    for limits in [
        Limits {
            max_work: ok.preparation_work() - 1,
            ..Limits::default()
        },
        Limits {
            max_variables: 2,
            ..Limits::default()
        },
        Limits {
            max_clauses: 4,
            ..Limits::default()
        },
    ] {
        assert!(prepare(limits).is_err());
    }
}

#[test]
fn modular_products_match_every_small_target_and_projection() {
    for w in 1..=4 {
        let n = 1u64 << w;
        let x = var("x".into(), Sort::Bv(w));
        let y = var("y".into(), Sort::Bv(w));
        let mul = node(Sort::Bv(w), "bvmul", vec![x.clone(), y.clone()]);
        for k in 0..n {
            let predicate = eq(bv(w, k), mul.clone());
            let formula = crate::not(eq(ite(predicate, bv(1, 1), bv(1, 0)), bv(1, 0)));
            for bits in 0..4 {
                let mut env = Env::new();
                if bits & 1 != 0 {
                    env.insert("a".into(), x.clone());
                }
                if bits & 2 != 0 {
                    env.insert("b".into(), y.clone());
                }
                let mut expected = BTreeSet::new();
                for a in 0..n {
                    for b in 0..n {
                        if a * b % n == k {
                            expected.insert(match bits {
                                0 => vec![],
                                1 => vec![a],
                                2 => vec![b],
                                _ => vec![a, b],
                            });
                        }
                    }
                }
                check_ranks(&formula, &env, expected);
            }
        }
    }
}

#[test]
fn modular_products_span_wide_classes_and_keep_square_constraints() {
    let x = var("x".into(), Sort::Bv(64));
    let y = var("y".into(), Sort::Bv(64));
    let mul = node(Sort::Bv(64), "bvmul", vec![x.clone(), y.clone()]);
    let env = Env::from([("x".into(), x.clone()), ("y".into(), y)]);
    for (k, blocks) in [(3, 1u128), (1 << 63, 64), (0, 66)] {
        let formula = eq(mul.clone(), bv(64, k));
        let sampler = UniformSampler::new(&formula, &env, Limits::default()).unwrap();
        assert_eq!(sampler.count(), &BigUint::from(blocks << 63));
        for block in 0..blocks {
            for r in [block << 63, ((block + 1) << 63) - 1] {
                assert!(
                    sampler
                        .model_at(&r.into())
                        .unwrap()
                        .original_formula_validated
                );
            }
        }
    }
    let z = var("z".into(), Sort::Bv(3));
    let square = node(Sort::Bv(3), "bvmul", vec![z.clone(), z.clone()]);
    let env = Env::from([
        ("a".into(), z),
        ("b".into(), var("free".into(), Sort::Bool)),
    ]);
    check_ranks(
        &eq(square, bv(3, 1)),
        &env,
        (0..8).map(|i| vec![i | 1, i & 1]).collect(),
    );
}

#[test]
fn nested_exclusions_give_one_rank_per_legal_injection() {
    let [x, y, z] = ["x", "y", "z"].map(|name| var(name.into(), Sort::Bv(2)));
    let env = Env::from([
        ("a".into(), x.clone()),
        ("b".into(), y.clone()),
        ("c".into(), z.clone()),
    ]);
    let ne = |x: &Term, y: &Term| crate::not(eq(x.clone(), y.clone()));
    let graph = and(ne(&x, &y), and(ne(&y, &z), ne(&x, &z)));
    // A different variable starts with the smallest domain, and two
    // adjacent gaps can give the same dense index. Include incomparable
    // domains to exercise the decision diagram fallback.
    for deny in [
        [0, 3, 1],
        [1, 7, 3],
        [1, 2, 0],
        [8, 8, 8],
        [0, 15, 1],
        [5, 5, 5],
        [0, 9, 9],
    ] {
        let mut formula = graph.clone();
        for (v, set) in [&x, &y, &z].into_iter().zip(deny) {
            for k in 0..4 {
                if set & (1 << k) != 0 {
                    let pred = ne(&bv(2, k), v);
                    formula = and(
                        formula,
                        crate::not(eq(ite(pred, bv(1, 1), bv(1, 0)), bv(1, 0))),
                    );
                    formula = and(formula, ne(v, &bv(2, k)));
                }
            }
        }
        let mut expected = BTreeSet::new();
        for a in 0..4 {
            for b in 0..4 {
                for c in 0..4 {
                    if a != b
                        && b != c
                        && a != c
                        && [a, b, c]
                            .into_iter()
                            .zip(deny)
                            .all(|(v, s)| s & (1 << v) == 0)
                    {
                        expected.insert(vec![a, b, c]);
                    }
                }
            }
        }
        check_ranks(&formula, &env, expected);
    }
}

#[test]
fn wide_injection_releases_the_last_value() {
    let x = var("x".into(), Sort::Bv(64));
    let y = var("y".into(), Sort::Bv(64));
    let env = Env::from([("x".into(), x.clone()), ("y".into(), y.clone())]);
    let formula = and(
        crate::not(eq(x.clone(), y.clone())),
        crate::not(eq(y, bv(64, u64::MAX))),
    );
    let sampler = UniformSampler::new(&formula, &env, Limits::default()).unwrap();
    let size = BigUint::from(u64::MAX);
    assert_eq!(*sampler.count(), &size * &size);
    let last = sampler.model_at(&(sampler.count() - 1u8)).unwrap();
    assert_eq!(
        last.assignments["y"],
        Scalar::Bv {
            width: 64,
            value: u64::MAX - 1
        }
    );
    assert_eq!(
        last.assignments["x"],
        Scalar::Bv {
            width: 64,
            value: u64::MAX
        }
    );
}

#[test]
fn inferred_boolean_gates_match_every_polarity_and_projection() {
    let vars = ["a", "b", "c"].map(|name| var(name.into(), Sort::Bool));
    let or = |x, y| node(Sort::Bool, "or", vec![x, y]);
    for polarity in 0..8u64 {
        let [a, b, c] = [0, 1, 2].map(|i| {
            let term = vars[i].clone();
            if polarity & (1 << i) == 0 {
                term
            } else {
                crate::not(term)
            }
        });
        let clause = or(a.clone(), or(c.clone(), b.clone()));
        let ab = or(crate::not(b.clone()), crate::not(a.clone()));
        let ac = or(crate::not(a), crate::not(c));
        for pairs in 0..4 {
            let mut relation = clause.clone();
            if pairs & 1 != 0 {
                relation = and(relation, ab.clone());
            }
            if pairs & 2 != 0 {
                relation = and(relation, ac.clone());
            }
            for mask in 0..8 {
                let bits: Vec<usize> = (0..3).filter(|i| mask & (1 << i) != 0).collect();
                let projection = bits
                    .iter()
                    .map(|&i| (format!("out{i}"), vars[i].clone()))
                    .collect();
                let expected = (0..8u64)
                    .filter(|row| {
                        let lit = row ^ polarity;
                        lit != 0
                            && (pairs & 1 == 0 || lit & 3 != 3)
                            && (pairs & 2 == 0 || lit & 5 != 5)
                    })
                    .map(|row| bits.iter().map(|i| (row >> i) & 1).collect())
                    .collect();
                check_ranks(&relation, &projection, expected);
            }
        }
    }
}

#[test]
fn complemented_aliases_do_not_weight_hidden_witnesses() {
    let x = var("x".into(), Sort::Bool);
    let y = var("y".into(), Sort::Bool);
    let z = var("z".into(), Sort::Bool);
    let or = |x, y| node(Sort::Bool, "or", vec![x, y]);
    let opposite = and(
        or(x.clone(), y.clone()),
        or(crate::not(y.clone()), crate::not(x.clone())),
    );
    let formula = and(opposite, or(y.clone(), z));
    // x=0 allows both z values. x=1 requires z=1.
    for v in [x, y] {
        let env = Env::from([("shown".into(), v)]);
        check_ranks(&formula, &env, BTreeSet::from([vec![0], vec![1]]));
    }
}

#[test]
fn bounded_sums_match_all_small_targets_and_projections() {
    let vars = ["x", "y", "z"].map(|n| var(n.into(), Sort::Bv(3)));
    let add = |a, b| node(Sort::Bv(3), "bvadd", vec![a, b]);
    let sum = add(vars[0].clone(), add(vars[1].clone(), vars[2].clone()));
    let cmp = |op, x, y| node(Sort::Bool, op, vec![x, y]);
    // Signed x in -2..=1, unsigned y in 1..=2. The larger z cap
    // admits multiple totals congruent to the same three-bit target.
    for cap in [2, 7] {
        let limits = and(
            and(
                cmp("bvslt", bv(3, 5), vars[0].clone()),
                cmp("bvsle", vars[0].clone(), bv(3, 1)),
            ),
            and(
                cmp("bvule", bv(3, 1), vars[1].clone()),
                and(
                    cmp("bvult", vars[1].clone(), bv(3, 3)),
                    cmp("bvule", vars[2].clone(), bv(3, cap)),
                ),
            ),
        );
        for target in 0..8 {
            let formula = and(limits.clone(), eq(bv(3, target), sum.clone()));
            for mask in 0..8 {
                let bits: Vec<_> = (0..3).filter(|i| mask & (1 << i) != 0).collect();
                let projection = bits
                    .iter()
                    .map(|&i| (format!("out{i}"), vars[i].clone()))
                    .collect();
                let mut expected = BTreeSet::new();
                for x in [6, 7, 0, 1] {
                    for y in 1..=2 {
                        for z in 0..=cap {
                            if (x + y + z) % 8 == target {
                                expected.insert(bits.iter().map(|&i| [x, y, z][i]).collect());
                            }
                        }
                    }
                }
                check_ranks(&formula, &projection, expected);
            }
        }
    }
}

#[test]
fn bounded_sum_respects_other_predicates_and_repeated_variables() {
    let [x, y] = ["x", "y"].map(|n| var(n.into(), Sort::Bv(3)));
    let add = |a, b| node(Sort::Bv(3), "bvadd", vec![a, b]);
    let env = Env::from([("x".into(), x.clone()), ("y".into(), y.clone())]);
    let bound = node(Sort::Bool, "bvule", vec![x.clone(), bv(3, 3)]);
    let sum = add(x.clone(), y.clone());
    for (formula, expected) in [
        (
            eq(add(sum.clone(), x.clone()), bv(3, 4)),
            vec![vec![0, 4], vec![1, 2], vec![2, 0], vec![3, 6]],
        ),
        (
            and(
                eq(sum.clone(), bv(3, 4)),
                crate::not(eq(y.clone(), bv(3, 2))),
            ),
            vec![vec![0, 4], vec![1, 3], vec![3, 1]],
        ),
        (
            and(
                eq(sum.clone(), bv(3, 4)),
                node(Sort::Bool, "bvsle", vec![x.clone(), bv(3, 7)]),
            ),
            vec![],
        ),
        (and(eq(sum.clone(), bv(3, 4)), eq(sum, bv(3, 5))), vec![]),
    ] {
        check_ranks(
            &and(bound.clone(), formula),
            &env,
            expected.into_iter().collect(),
        );
    }
}

#[test]
fn bounded_sum_handles_unsigned_endpoints_and_independent_components() {
    let [x, y] = ["x", "y"].map(|n| var(n.into(), Sort::Bv(64)));
    let flag = var("flag".into(), Sort::Bool);
    let sum = node(Sort::Bv(64), "bvadd", vec![x.clone(), y.clone()]);
    let env = Env::from([
        ("x".into(), x.clone()),
        ("y".into(), y.clone()),
        ("z".into(), flag),
    ]);
    let bounds = and(
        node(Sort::Bool, "bvule", vec![bv(64, u64::MAX - 2), x]),
        node(Sort::Bool, "bvule", vec![y, bv(64, 4)]),
    );
    let formula = and(eq(sum, bv(64, 1)), bounds);
    let expected = (0..=2)
        .flat_map(|i| (0..2).map(move |f| vec![u64::MAX - i, 2 + i, f]))
        .collect();
    check_ranks(&formula, &env, expected);
}

#[test]
fn large_budget_keeps_exact_ranks_beyond_a_machine_word() {
    let slots: Env = (0..16)
        .map(|i| {
            let name = format!("slot{i:02}");
            (name.clone(), var(name, Sort::Bv(32)))
        })
        .collect();
    let sum = slots
        .values()
        .cloned()
        .reduce(|x, y| node(Sort::Bv(32), "bvadd", vec![x, y]))
        .unwrap();
    let sv = |p| crate::not(eq(ite(p, bv(1, 1), bv(1, 0)), bv(1, 0)));
    let mut formula = sv(eq(sum, bv(32, 1000)));
    for x in slots.values() {
        for (a, b) in [(bv(32, 10), x.clone()), (x.clone(), bv(32, 1000))] {
            formula = and(formula, sv(node(Sort::Bool, "bvsle", vec![a, b])));
        }
    }
    // C(840 + 15, 15) independent of any particular table layout.
    let count = (1..=15u64).fold(BigUint::from(1u8), |c, i| c * (840 + i) / i);
    let sampler = UniformSampler::new(&formula, &slots, Limits::default()).unwrap();
    assert_eq!(sampler.count(), &count);
    for rank in [BigUint::ZERO, BigUint::from(1u8) << 64usize, &count - 1u8] {
        assert!(sampler.model_at(&rank).unwrap().original_formula_validated);
    }
    let limits = Limits {
        max_work: sampler.preparation_work() - 1,
        ..Limits::default()
    };
    assert!(UniformSampler::new(&formula, &slots, limits).is_err());
}

#[test]
fn clause_counting_matches_every_projection_after_propagation() {
    let vars = ["a", "b", "c", "d", "z"].map(|n| var(n.into(), Sort::Bool));
    let or = |a, b| node(Sort::Bool, "or", vec![a, b]);
    // Branching on z leaves two disconnected clauses. Both branches
    // reach the same residual subproblems. Varying the signs also tests
    // forced values, overlap of witnesses and completely free variables.
    let odd_abc = [(7, 0), (1, 6), (2, 5), (4, 3)];
    let even_bcd = [(6, 8), (10, 4), (12, 2), (0, 14)];
    let system = [odd_abc, even_bcd].concat();
    for masks in [
        &[(19, 0), (3, 16), (28, 0), (12, 16)][..],
        &[(19, 0), (4, 16), (24, 0), (12, 0)],
        &[(16, 0), (1, 16), (0, 3), (0, 2)],
        &[(0, 16), (16, 0), (3, 4), (8, 1)],
        &[(1, 1), (2, 0), (12, 0), (16, 8)],
        // Overlapping ternary clauses with both signs and binary neighbours.
        &[(3, 4), (8, 6), (16, 9), (5, 16), (10, 0)],
        &[(7, 0), (12, 2), (17, 8), (18, 4)],
        // Four- and five-literal factors, including mixed polarities.
        &[(3, 12), (16, 7), (11, 4), (0, 26), (21, 10)],
        &[(15, 0), (0, 15), (17, 6), (26, 4), (0, 31)],
        // Binary cycles with a nontrivial separator and mixed signs.
        &[(3, 0), (2, 4), (8, 4), (0, 24), (17, 0)],
        &[(3, 0), (6, 0), (12, 0), (9, 0), (0, 3), (20, 0)],
        // The two parity blocks imply a != d. Add a redundant equation
        // and then its opposite to exercise dependent and inconsistent rows.
        &system,
        &[&system[..], &[(9, 0), (0, 9)]].concat(),
        &[&system[..], &[(1, 8), (8, 1)]].concat(),
        // Missing pattern replaced by a duplicate or the wrong parity.
        &[(7, 0), (1, 6), (2, 5), (2, 5)],
        &[(7, 0), (1, 6), (2, 5), (0, 7)],
    ] {
        let formula = masks
            .iter()
            .map(|&(pos, neg)| {
                let mut literals = Vec::new();
                for (i, v) in vars.iter().enumerate() {
                    if pos & (1 << i) != 0 {
                        literals.push(v.clone());
                    }
                    if neg & (1 << i) != 0 {
                        literals.push(crate::not(v.clone()));
                    }
                }
                literals.into_iter().reduce(or).unwrap()
            })
            .reduce(and)
            .unwrap();
        for shown in 0..32 {
            let indices: Vec<_> = (0..5).filter(|i| shown & (1 << i) != 0).collect();
            let projection = indices
                .iter()
                .map(|&i| (format!("label{i}"), vars[i].clone()))
                .collect();
            let expected = (0..32u64)
                .filter(|&v| masks.iter().all(|&(pos, neg)| (v & pos) | (!v & neg) != 0))
                .map(|v| indices.iter().map(|i| (v >> i) & 1).collect())
                .collect();
            check_ranks(&formula, &projection, expected);
        }
    }
}

#[test]
fn clause_counting_covers_the_top_bit_and_larger_diagrams() {
    fn disjunction(terms: &[Term]) -> Term {
        if let [v] = terms {
            return v.clone();
        }
        let (a, b) = terms.split_at(terms.len() / 2);
        node(Sort::Bool, "or", vec![disjunction(a), disjunction(b)])
    }
    for n in [128, 129, 256, 257, 1024, 1025] {
        let env: Env = (0..n)
            .map(|i| {
                let name = format!("v{i:03}");
                (name.clone(), var(name, Sort::Bool))
            })
            .collect();
        let vars = env.values().cloned().collect::<Vec<_>>();
        let formula = disjunction(&vars);
        let projection = Env::from([("high".into(), vars[n - 1].clone())]);
        check_ranks(
            &formula,
            &projection,
            [vec![0], vec![1]].into_iter().collect(),
        );

        let sampler = UniformSampler::new(&formula, &env, Limits::default()).unwrap();
        let count = (BigUint::from(1u8) << n) - 1u8;
        assert_eq!(sampler.count(), &count);
        for rank in [BigUint::ZERO, &count - 1u8] {
            assert!(sampler.model_at(&rank).unwrap().original_formula_validated);
        }
    }
}

#[test]
fn resolution_preserves_projected_dependencies_and_hidden_extensions() {
    let [a, b, x, y, z] = ["a", "b", "x", "y", "z"].map(|n| var(n.into(), Sort::Bool));
    let or = |a, b| node(Sort::Bool, "or", vec![a, b]);
    // x = a OR b, x implies y, y implies z. Depending on the
    // projection, y and z can be free, forced, or witnesses only.
    let formula = [
        or(crate::not(a.clone()), x.clone()),
        or(crate::not(b.clone()), x.clone()),
        or(or(a.clone(), b.clone()), crate::not(x.clone())),
        or(crate::not(x.clone()), y.clone()),
        or(crate::not(y.clone()), z.clone()),
    ]
    .into_iter()
    .reduce(and)
    .unwrap();
    let vars = [a, b, x, y, z];
    for shown in 0..32 {
        let ids = (0..5).filter(|i| shown & (1 << i) != 0).collect::<Vec<_>>();
        let projection = ids
            .iter()
            .map(|&i| (format!("label{i}"), vars[i].clone()))
            .collect();
        let expected = (0..32u64)
            .filter(|v| {
                let [a, b, x, y, z] = std::array::from_fn(|i| (v >> i) & 1 != 0);
                x == (a || b) && (!x || y) && (!y || z)
            })
            .map(|v| ids.iter().map(|&i| (v >> i) & 1).collect())
            .collect();
        check_ranks(&formula, &projection, expected);
    }
}

#[test]
fn ternary_separators_count_strings_without_three_consecutive_zeroes() {
    let env: Env = (0..100)
        .map(|i| {
            let name = format!("x{i:03}");
            (name.clone(), var(name, Sort::Bool))
        })
        .collect();
    let vars = env.values().cloned().collect::<Vec<_>>();
    let formula = vars
        .windows(3)
        .map(|triple| {
            triple
                .iter()
                .cloned()
                .reduce(|a, b| node(Sort::Bool, "or", vec![a, b]))
                .unwrap()
        })
        .reduce(and)
        .unwrap();
    // Classify valid strings by the number of trailing zeroes.
    let mut ways = [1u128, 0, 0];
    for _ in &vars {
        ways = [ways.iter().sum(), ways[0], ways[1]];
    }
    let count = BigUint::from(ways.iter().sum::<u128>());
    let sampler = UniformSampler::new(&formula, &env, Limits::default()).unwrap();
    assert_eq!(sampler.count(), &count);
    for rank in [BigUint::ZERO, &count >> 1usize, &count - 1u8] {
        assert!(sampler.model_at(&rank).unwrap().original_formula_validated);
    }
}

#[test]
fn separator_tables_decode_large_products() {
    let vars = (0..122)
        .map(|i| var(format!("v{i:03}"), Sort::Bool))
        .collect::<Vec<_>>();
    let env: Env = vars
        .iter()
        .enumerate()
        .map(|(i, t)| (format!("slot{i}"), t.clone()))
        .collect();
    // Two hubs joined by an OR. Each true hub releases its 60 leaves.
    // The two child counts must multiply even when the product exceeds u64.
    let edge = |i: usize, j: usize| node(Sort::Bool, "or", vec![vars[i].clone(), vars[j].clone()]);
    let formula = (2..122).map(|i| edge(i % 2, i)).fold(edge(0, 1), and);
    let count = (BigUint::from(1u8) << 120usize) + (BigUint::from(1u8) << 61usize);
    let sampler = UniformSampler::new(&formula, &env, Limits::default()).unwrap();
    assert_eq!(sampler.count(), &count);
    let mut seen = BTreeSet::new();
    for rank in [
        BigUint::ZERO,
        BigUint::from(1u8) << 60usize,
        BigUint::from(1u8) << 100usize,
        &count - 1u8,
    ] {
        let model = sampler.model_at(&rank).unwrap();
        assert!(model.original_formula_validated);
        assert!(
            seen.insert(
                model
                    .context_values
                    .values()
                    .map(|v| v.smt())
                    .collect::<Vec<_>>()
            )
        );
    }
}

#[test]
fn wide_separator_can_fall_back_to_branching() {
    let env: Env = (0..14)
        .map(|i| (i.to_string(), var(format!("x{i}"), Sort::Bool)))
        .collect();
    // Every pair contains a true bit. The first separator alone needs
    // 8192 entries, but branching quickly leaves at most one false bit.
    let mut clauses = Vec::new();
    for (i, x) in env.values().enumerate() {
        for y in env.values().take(i) {
            clauses.push(node(Sort::Bool, "or", vec![x.clone(), y.clone()]));
        }
    }
    let f = clauses.into_iter().reduce(and).unwrap();
    let sampler = UniformSampler::new(
        &f,
        &env,
        Limits {
            max_clauses: 640,
            ..Limits::default()
        },
    )
    .unwrap();
    assert_eq!(sampler.count(), &BigUint::from(15u8));
    let mut zeros = BTreeSet::new();
    for rank in 0..15u8 {
        let m = sampler.model_at(&rank.into()).unwrap();
        let zero = m
            .context_values
            .iter()
            .find(|(_, v)| **v == Scalar::Bool(false));
        assert!(zeros.insert(zero.map(|(label, _)| label.clone())));
    }
}

#[test]
fn bucket_projection_keeps_free_bits_and_merges_overlapping_witnesses() {
    let [a, b, h, free] = ["a", "b", "h", "free"].map(|name| var(name.into(), Sort::Bool));
    let or = |x, y| node(Sort::Bool, "or", vec![x, y]);
    // If both a and b hold either h works. A free projection bit belongs
    // to a separate component and must double the count exactly once.
    let formula = and(or(a.clone(), h.clone()), or(b.clone(), crate::not(h)));
    let projection = Env::from([("a".into(), a), ("b".into(), b), ("free".into(), free)]);
    let tuples = (2..8u64)
        .map(|v| vec![v >> 2, (v >> 1) & 1, v & 1])
        .collect();
    check_ranks(&formula, &projection, tuples);
}

#[test]
fn released_separator_tables_recover_every_rank() {
    // A clique of 16 variables produces consecutive large separators.
    // Only the all-true tuple and its 16 one-bit neighbours are allowed.
    let env: Env = (0..16)
        .map(|i| {
            let name = format!("v{i:02}");
            (name.clone(), var(name, Sort::Bool))
        })
        .collect();
    let mut clauses = Vec::new();
    for (i, x) in env.values().enumerate() {
        for y in env.values().take(i) {
            clauses.push(node(Sort::Bool, "or", vec![x.clone(), y.clone()]));
        }
    }
    let formula = clauses.into_iter().reduce(and).unwrap();
    let tuples = (0..=16)
        .map(|zero| (0..16).map(|i| u64::from(i != zero)).collect())
        .collect();
    check_ranks(&formula, &env, tuples);
}

#[test]
fn sum_intervals_preserve_every_projected_tuple_across_wraps() {
    let vars = ["x", "y", "z"].map(|name| var(name.into(), Sort::Bv(2)));
    let sum = vars
        .iter()
        .cloned()
        .reduce(|a, b| node(Sort::Bv(2), "bvadd", vec![a, b]))
        .unwrap();
    for signed in [false, true] {
        let op = if signed { "bvsle" } else { "bvule" };
        let sign = if signed { 2 } else { 0 };
        for lo in 0..4 {
            for hi in 0..4 {
                let formula = and(
                    node(Sort::Bool, op, vec![bv(2, lo), sum.clone()]),
                    node(Sort::Bool, op, vec![sum.clone(), bv(2, hi)]),
                );
                for shown in 0..8 {
                    let ids = (0..3).filter(|i| shown & (1 << i) != 0).collect::<Vec<_>>();
                    let projection = ids
                        .iter()
                        .map(|&i| (format!("v{i}"), vars[i].clone()))
                        .collect();
                    let expected = (0..64u64)
                        .filter_map(|v| {
                            let xyz = [v & 3, (v >> 2) & 3, v >> 4];
                            let value = (xyz.iter().sum::<u64>() & 3) ^ sign;
                            ((lo ^ sign)..=(hi ^ sign))
                                .contains(&value)
                                .then(|| ids.iter().map(|&i| xyz[i]).collect())
                        })
                        .collect();
                    check_ranks(&formula, &projection, expected);
                }
            }
        }
    }
}

#[test]
fn narrow_sum_near_upper_bound_uses_reflected_offsets() {
    let vars = ["x", "y", "z"].map(|name| var(name.into(), Sort::Bv(64)));
    let sum = vars
        .iter()
        .cloned()
        .reduce(|x, y| node(Sort::Bv(64), "bvadd", vec![x, y]))
        .unwrap();
    let cap = u64::MAX / 3;
    let mut formula = node(Sort::Bool, "bvult", vec![bv(64, u64::MAX - 2), sum]);
    for v in &vars {
        formula = and(
            formula,
            node(Sort::Bool, "bvule", vec![v.clone(), bv(64, cap)]),
        );
    }
    let projection = Env::from([("a".into(), vars[0].clone()), ("b".into(), vars[1].clone())]);
    check_ranks(
        &formula,
        &projection,
        [vec![cap, cap], vec![cap - 1, cap], vec![cap, cap - 1]]
            .into_iter()
            .collect(),
    );
}

#[test]
fn local_tables_rank_large_counts_across_more_than_1024_variables() {
    let env: Env = (0..1100)
        .map(|i| {
            let name = format!("b{i:04}");
            (name.clone(), var(name, Sort::Bool))
        })
        .collect();
    let literals = env
        .values()
        .cloned()
        .enumerate()
        .map(|(i, x)| if i % 2 == 0 { x } else { crate::not(x) })
        .collect::<Vec<_>>();
    let clauses = literals
        .windows(4)
        .map(|a| {
            a.iter()
                .cloned()
                .reduce(|x, y| node(Sort::Bool, "or", vec![x, y]))
                .unwrap()
        })
        .collect::<Vec<_>>();
    let formula = clauses
        .chunks(32)
        .map(|chunk| chunk.iter().cloned().reduce(and).unwrap())
        .reduce(and)
        .unwrap();
    // Negating every other input is a bijection. Count strings of literal
    // truth values by the number of trailing false literals.
    let mut states = [1u8, 0, 0, 0].map(BigUint::from);
    for _ in &literals {
        let next = states.iter().sum::<BigUint>();
        states.rotate_right(1);
        states[0] = next;
    }
    let count = states.iter().sum::<BigUint>();
    let sampler = UniformSampler::new(&formula, &env, Limits::default()).unwrap();
    assert_eq!(sampler.count(), &count);
    for rank in [BigUint::ZERO, &count >> 1usize, &count - 1u8] {
        assert!(sampler.model_at(&rank).unwrap().original_formula_validated);
    }
}

#[test]
fn projected_pairs_stay_interleaved_under_wide_disjunctions() {
    // Each hidden bit represents the shared value of one pair. A wide
    // clause excludes just the all-zero tuple. Putting every left bit
    // before every right bit would require an exponential equality test.
    let mut env = Env::new();
    let mut left = Vec::new();
    let mut clauses = Vec::new();
    let or = |a, b| node(Sort::Bool, "or", vec![a, b]);
    for i in 0..24 {
        let h = var(format!("h{i:02}"), Sort::Bool);
        for side in ["a", "b"] {
            let name = format!("{side}{i:02}");
            let v = var(name.clone(), Sort::Bool);
            env.insert(name, v.clone());
            if side == "a" {
                left.push(v.clone());
            }
            clauses.push(or(v.clone(), crate::not(h.clone())));
            clauses.push(or(crate::not(v), h.clone()));
        }
        clauses.push(or(
            env[&format!("a{i:02}")].clone(),
            crate::not(env[&format!("b{i:02}")].clone()),
        ));
    }
    clauses.push(left.into_iter().reduce(or).unwrap());
    let f = clauses.into_iter().reduce(and).unwrap();
    let sampler = UniformSampler::new(&f, &env, Limits::default()).unwrap();
    let count = BigUint::from((1u32 << 24) - 1);
    assert_eq!(sampler.count(), &count);
    for rank in [BigUint::ZERO, &count >> 1usize, &count - 1u8] {
        assert!(sampler.model_at(&rank).unwrap().original_formula_validated);
    }
}

#[test]
fn high_degree_hub_becomes_eligible_after_its_leaves() {
    // Initially the hub has too many neighbours for a local table.
    // Each removed leaf lowers its degree until the hub fits.
    let hub = var("hub".into(), Sort::Bool);
    let mut env = Env::from([("hub".into(), hub.clone())]);
    let clauses = (0..1024)
        .map(|i| {
            let name = format!("leaf{i}");
            let leaf = var(name.clone(), Sort::Bool);
            env.insert(name, leaf.clone());
            node(Sort::Bool, "or", vec![hub.clone(), leaf])
        })
        .collect::<Vec<_>>();
    let formula = clauses
        .chunks(32)
        .map(|chunk| chunk.iter().cloned().reduce(and).unwrap())
        .reduce(and)
        .unwrap();
    let limits = Limits {
        max_work: 300_000,
        ..Limits::default()
    };
    let sampler = UniformSampler::new(&formula, &env, limits).unwrap();
    // A true hub permits every leaf pattern. A false hub forces all leaves.
    let last = BigUint::from(1u8) << 1024usize;
    assert_eq!(sampler.count(), &(&last + 1u8));
    for rank in [BigUint::ZERO, last] {
        assert!(sampler.model_at(&rank).unwrap().original_formula_validated);
    }
}

#[test]
fn bounded_products_leave_exact_projected_address_counts() {
    let address = var("address".into(), Sort::Bv(64));
    let length = var("length".into(), Sort::Bv(32));
    let size = var("size".into(), Sort::Bv(32));
    let extend = |value| node(Sort::Bv(64), "(_ zero_extend 32)", vec![value]);
    let word = |op: &str, x, y| node(Sort::Bv(64), op, vec![x, y]);
    let le = |x, y| node(Sort::Bool, "bvsle", vec![x, y]);
    let mut valid = boolv(false);
    for exponent in 0..=7 {
        valid = node(
            Sort::Bool,
            "or",
            vec![valid, eq(size.clone(), bv(32, 1 << exponent))],
        );
    }
    let bytes = node(Sort::Bv(32), "bvmul", vec![bv(32, 8), size.clone()]);
    valid = and(valid, le(bytes, bv(32, 64)));
    valid = and(
        valid,
        and(
            le(bv(32, 1), length.clone()),
            le(length.clone(), bv(32, 256)),
        ),
    );
    let mask = word("bvsub", bv(64, 4096), extend(size.clone()));
    let low = word("bvand", address.clone(), mask);
    let end = word(
        "bvadd",
        low,
        word("bvmul", extend(size.clone()), extend(length.clone())),
    );
    valid = and(valid, node(Sort::Bool, "bvule", vec![end, bv(64, 4096)]));
    let mut projection = Env::from([("length".into(), length), ("size".into(), size)]);
    check_ranks(
        &valid,
        &projection,
        (1..=256)
            .flat_map(|len| [1, 2, 4, 8].map(|size| vec![len, size]))
            .collect(),
    );
    projection.insert("address".into(), address);
    let sampler = UniformSampler::new(&valid, &projection, Limits::default()).unwrap();
    // Each size permits every offset of a legal aligned transfer.
    let count = (1u64..=256)
        .map(|len| 4 * 4096 - 15 * (len - 1))
        .sum::<u64>();
    assert_eq!(sampler.count(), &(BigUint::from(count) << 52));
    for rank in [BigUint::default(), sampler.count() - 1u32] {
        assert!(sampler.model_at(&rank).unwrap().original_formula_validated);
    }
}
