use crate::{
    Env, Limits, Scalar, Sort, Verdict, and, boolv, bv, eq, node, not, solve, solve_seeded, var,
};
use std::collections::BTreeSet;

#[test]
fn seeds_reproduce_and_vary_unconstrained_inputs() {
    let x = var("x".into(), Sort::Bv(64));
    let flag = var("flag".into(), Sort::Bool);
    let context = Env::from([("x".into(), x), ("flag".into(), flag)]);
    let mut words = BTreeSet::new();
    let mut flags = BTreeSet::new();
    for seed in 0..64 {
        let a = solve_seeded(&boolv(true), &context, Limits::default(), seed);
        let b = solve_seeded(&boolv(true), &context, Limits::default(), seed);
        assert_eq!(a.verdict, Verdict::Sat);
        assert!(a.original_formula_validated);
        assert_eq!(a.assignments, b.assignments);
        assert_eq!(a.context_values, b.context_values);
        let Scalar::Bv { value, .. } = a.assignments["x"] else {
            panic!()
        };
        let Scalar::Bool(flag) = a.assignments["flag"] else {
            panic!()
        };
        words.insert(value);
        flags.insert(flag);
    }
    assert_eq!(words.len(), 64);
    assert_eq!(flags.len(), 2);
}

#[test]
fn constrained_models_preserve_relations_and_context_expressions() {
    let x = var("x".into(), Sort::Bv(4));
    let y = var("y".into(), Sort::Bv(4));
    let sum = node(Sort::Bv(4), "bvadd", vec![x.clone(), y.clone()]);
    let formula = and(
        eq(sum.clone(), bv(4, 9)),
        node(Sort::Bool, "bvult", vec![x.clone(), bv(4, 4)]),
    );
    let context = Env::from([("sum".into(), sum)]);
    let mut seen = BTreeSet::new();
    for seed in 0..128 {
        let result = solve_seeded(&formula, &context, Limits::default(), seed);
        assert_eq!(result.verdict, Verdict::Sat);
        assert!(result.original_formula_validated);
        let Scalar::Bv { value: x, .. } = result.assignments["x"] else {
            panic!()
        };
        let Scalar::Bv { value: y, .. } = result.assignments["y"] else {
            panic!()
        };
        assert!(x < 4);
        assert_eq!((x + y) & 15, 9);
        assert_eq!(
            result.context_values["sum"],
            Scalar::Bv { width: 4, value: 9 }
        );
        seen.insert(x);
    }
    assert_eq!(seen.len(), 4);
}

#[test]
fn seeds_cannot_change_unsatisfiability_or_unique_models() {
    let x = var("x".into(), Sort::Bv(8));
    let fixed = eq(x.clone(), bv(8, 37));
    let impossible = and(fixed.clone(), not(fixed.clone()));
    for seed in [0, 1, 42, u64::MAX] {
        assert_eq!(
            solve_seeded(&impossible, &Env::new(), Limits::default(), seed).verdict,
            Verdict::Unsat
        );
        let result = solve_seeded(&fixed, &Env::new(), Limits::default(), seed);
        assert_eq!(result.verdict, Verdict::Sat);
        assert_eq!(
            result.assignments["x"],
            Scalar::Bv {
                width: 8,
                value: 37
            }
        );
    }
    assert_eq!(
        solve(&impossible, &Env::new(), Limits::default()).verdict,
        Verdict::Unsat
    );
}

#[test]
fn unsupported_input_and_exhausted_budgets_are_unknown_without_models() {
    let x = var("x".into(), Sort::Bv(8));
    let context = Env::from([("x".into(), x)]);
    for limits in [
        Limits {
            max_work: 0,
            ..Limits::default()
        },
        Limits {
            max_variables: 1,
            ..Limits::default()
        },
        Limits {
            max_clauses: 0,
            ..Limits::default()
        },
    ] {
        let result = solve_seeded(&boolv(true), &context, limits, 0);
        assert_eq!(result.verdict, Verdict::Unknown);
        assert!(!result.original_formula_validated);
        assert!(result.assignments.is_empty());
    }
    let memory = Env::from([("m".into(), var("m".into(), Sort::Mem(4, 8)))]);
    let result = solve_seeded(&boolv(true), &memory, Limits::default(), 0);
    assert_eq!(result.verdict, Verdict::Unknown);
    assert!(result.reason.unwrap().contains("scalar"));
    let invalid = node(Sort::Bool, "unsupported", vec![]);
    assert_eq!(
        solve_seeded(&invalid, &Env::new(), Limits::default(), 0).verdict,
        Verdict::Unknown
    );
}

#[test]
fn seeded_search_matches_every_two_boolean_truth_table() {
    let x = var("x".into(), Sort::Bool);
    let y = var("y".into(), Sort::Bool);
    let context = Env::from([("x".into(), x.clone()), ("y".into(), y.clone())]);
    for mask in 0..16u8 {
        let mut formula = boolv(false);
        for row in 0..4u8 {
            if mask & (1 << row) != 0 {
                let case = and(
                    eq(x.clone(), boolv(row & 1 != 0)),
                    eq(y.clone(), boolv(row & 2 != 0)),
                );
                formula = node(Sort::Bool, "or", vec![formula, case]);
            }
        }
        for seed in 0..16 {
            let result = solve_seeded(&formula, &context, Limits::default(), seed);
            if mask == 0 {
                assert_eq!(result.verdict, Verdict::Unsat);
            } else {
                assert_eq!(result.verdict, Verdict::Sat);
                assert!(result.original_formula_validated);
                let Scalar::Bool(x) = result.assignments["x"] else {
                    panic!()
                };
                let Scalar::Bool(y) = result.assignments["y"] else {
                    panic!()
                };
                let row = u8::from(x) | (u8::from(y) << 1);
                assert_ne!(mask & (1 << row), 0);
            }
        }
    }
}

#[test]
fn heap_truth_wrappers_and_aliases_preserve_the_narrower_domain() {
    use crate::{finite::SearchStrategy, ite};
    let len = var("len".into(), Sort::Bv(32));
    let size = var("size".into(), Sort::Bv(32));
    let truth = |p| not(eq(ite(p, bv(1, 1), bv(1, 0)), bv(1, 0)));
    let bounds = truth(and(
        node(Sort::Bool, "bvsle", vec![bv(32, 0), len.clone()]),
        node(Sort::Bool, "bvslt", vec![len.clone(), bv(32, 16)]),
    ));
    for alias in [eq(size.clone(), len.clone()), eq(len.clone(), size.clone())] {
        let formula = and(truth(alias), bounds.clone());
        let mut seen = BTreeSet::new();
        for seed in 0..64 {
            let result = solve_seeded(&formula, &Env::new(), Limits::default(), seed);
            assert_eq!(result.search_strategy, SearchStrategy::WordSearch);
            assert_eq!(result.stats.clauses, 0);
            assert_eq!(result.assignments["size"], result.assignments["len"]);
            let Scalar::Bv { value, .. } = result.assignments["len"] else {
                panic!()
            };
            assert!(value < 16);
            seen.insert(value);
        }
        assert!(seen.len() > 10);
    }
}

#[test]
fn signed_ranges_masks_and_modular_arithmetic_at_word_boundaries() {
    use crate::finite::SearchStrategy;
    let x = var("x".into(), Sort::Bv(64));
    let y = var("y".into(), Sort::Bv(64));
    let op = |name, a, b| node(Sort::Bv(64), name, vec![a, b]);
    let negative = node(Sort::Bool, "bvslt", vec![x.clone(), bv(64, 0)]);
    let aligned = eq(op("bvand", x.clone(), bv(64, 4095)), bv(64, 0));
    let product = op("bvmul", y.clone(), bv(64, 0xdead_beef));
    let formula = and(
        and(negative, aligned),
        eq(product.clone(), bv(64, u64::MAX)),
    );
    let context = Env::from([("product".into(), product)]);
    let limits = Limits {
        max_clauses: 1,
        ..Limits::default()
    };
    for seed in [0, 7, u64::MAX] {
        let result = solve_seeded(&formula, &context, limits.clone(), seed);
        assert_eq!(result.search_strategy, SearchStrategy::WordSearch);
        let Scalar::Bv { value: x, .. } = result.assignments["x"] else {
            panic!()
        };
        let Scalar::Bv { value: y, .. } = result.assignments["y"] else {
            panic!()
        };
        assert!(x >= 1 << 63);
        assert_eq!(x % 4096, 0);
        assert_eq!(y.wrapping_mul(0xdead_beef), u64::MAX);
        assert_eq!(
            result.context_values["product"],
            Scalar::Bv {
                width: 64,
                value: u64::MAX
            }
        );
    }
}

#[test]
fn misses_share_the_budget_and_leave_seeded_cdcl_unchanged() {
    use crate::{finite::SearchStrategy, solve_seeded_cdcl};
    let x = var("x".into(), Sort::Bv(8));
    let shift = node(Sort::Bv(8), "bvshl", vec![bv(8, 1), x.clone()]);
    let context = Env::from([("free".into(), var("hidden".into(), Sort::Bv(16)))]);
    for formula in [
        eq(shift, bv(8, 16)),
        and(eq(x.clone(), bv(8, 3)), eq(x.clone(), bv(8, 4))),
    ] {
        let reference = solve_seeded_cdcl(&formula, &context, Limits::default(), 42);
        let result = solve_seeded(&formula, &context, Limits::default(), 42);
        assert_eq!(result.search_strategy, SearchStrategy::SingleSearch);
        assert_eq!(result.verdict, reference.verdict);
        assert_ne!(result.verdict, Verdict::Unknown);
        assert_eq!(result.assignments, reference.assignments);
        assert_eq!(result.context_values, reference.context_values);
        assert!(result.stats.probe_work > 0);
        assert_eq!(
            result.stats.work,
            reference.stats.work + result.stats.probe_work
        );
        let short = Limits {
            max_work: result.stats.work - 1,
            ..Limits::default()
        };
        let result = solve_seeded(&formula, &context, short, 42);
        assert_eq!(result.verdict, Verdict::Unknown);
        assert!(result.assignments.is_empty() && result.context_values.is_empty());
    }
}

#[test]
fn word_search_validates_dead_branches_context_and_limits_before_returning() {
    let x = var("x".into(), Sort::Bv(8));
    let formula = eq(x.clone(), bv(8, 7));
    let dead = node(
        Sort::Bool,
        "or",
        vec![boolv(true), node(Sort::Bool, "invalid", vec![])],
    );
    let inconsistent = Env::from([("alias".into(), var("x".into(), Sort::Bool))]);
    let ok = solve_seeded(&formula, &Env::new(), Limits::default(), 1);
    assert_eq!(ok.stats.probe_result, Some(Verdict::Sat));
    for result in [
        solve_seeded(&dead, &Env::new(), Limits::default(), 1),
        solve_seeded(&formula, &inconsistent, Limits::default(), 1),
        solve_seeded(
            &formula,
            &Env::new(),
            Limits {
                max_terms: 2,
                ..Limits::default()
            },
            1,
        ),
        solve_seeded(
            &formula,
            &Env::new(),
            Limits {
                max_depth: 0,
                ..Limits::default()
            },
            1,
        ),
        solve_seeded(
            &formula,
            &Env::new(),
            Limits {
                timeout_ms: 0,
                ..Limits::default()
            },
            1,
        ),
        solve_seeded(
            &formula,
            &Env::new(),
            Limits {
                max_work: ok.stats.work - 1,
                ..Limits::default()
            },
            1,
        ),
    ] {
        assert_eq!(result.verdict, Verdict::Unknown);
        assert!(!result.original_formula_validated);
        assert!(result.assignments.is_empty() && result.context_values.is_empty());
    }
}

#[test]
fn small_word_equations_match_exhaustive_models_including_failed_repairs() {
    let x = var("x".into(), Sort::Bv(3));
    let y = var("y".into(), Sort::Bv(3));
    for (op, apply) in [
        ("bvadd", u64::wrapping_add as fn(u64, u64) -> u64),
        ("bvsub", u64::wrapping_sub),
        ("bvmul", u64::wrapping_mul),
        ("bvxor", |x, y| x ^ y),
    ] {
        for target in 0..8 {
            let formula = and(
                and(
                    node(Sort::Bool, "bvult", vec![x.clone(), bv(3, 3)]),
                    not(eq(x.clone(), y.clone())),
                ),
                eq(
                    node(Sort::Bv(3), op, vec![x.clone(), y.clone()]),
                    bv(3, target),
                ),
            );
            let legal = |x, y| x < 3 && x != y && apply(x, y) & 7 == target;
            let sat = (0..3).any(|x| (0..8).any(|y| legal(x, y)));
            for seed in 0..8 {
                let result = solve_seeded(&formula, &Env::new(), Limits::default(), seed);
                if sat {
                    assert!(result.original_formula_validated);
                    let Scalar::Bv { value: x, .. } = result.assignments["x"] else {
                        panic!()
                    };
                    let Scalar::Bv { value: y, .. } = result.assignments["y"] else {
                        panic!()
                    };
                    assert!(legal(x, y));
                } else {
                    assert_eq!(result.verdict, Verdict::Unsat);
                    assert!(result.assignments.is_empty());
                }
            }
        }
    }
}

#[test]
fn packed_selects_and_exclusions_work_together() {
    use crate::finite::SearchStrategy;
    let addr = var("address".into(), Sort::Bv(64));
    let high = node(Sort::Bv(60), "(_ extract 63 4)", vec![addr.clone()]);
    let formula = and(eq(high, bv(60, u64::MAX)), not(eq(addr, bv(64, u64::MAX))));
    for seed in 0..64 {
        let result = solve_seeded(&formula, &Env::new(), Limits::default(), seed);
        assert_eq!(result.search_strategy, SearchStrategy::WordSearch);
        let Scalar::Bv { value, .. } = result.assignments["address"] else {
            panic!()
        };
        assert!((u64::MAX - 15..u64::MAX).contains(&value));
    }
}

#[test]
fn nonwrapping_sum_propagates_bounds_before_drawing() {
    let x = var("x".into(), Sort::Bv(32));
    let y = var("y".into(), Sort::Bv(32));
    let below = |v: &crate::Term| node(Sort::Bool, "bvult", vec![v.clone(), bv(32, 1000)]);
    let formula = and(
        eq(
            node(Sort::Bv(32), "bvadd", vec![x.clone(), y.clone()]),
            bv(32, 1998),
        ),
        and(below(&x), below(&y)),
    );
    let result = solve_seeded(&formula, &Env::new(), Limits::default(), 0);
    assert_eq!(
        result.search_strategy,
        crate::finite::SearchStrategy::WordSearch
    );
    for name in ["x", "y"] {
        assert_eq!(
            result.assignments[name],
            Scalar::Bv {
                width: 32,
                value: 999
            }
        );
    }
}
