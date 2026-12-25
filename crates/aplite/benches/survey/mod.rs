//! Counted workloads for the opt-in coverage survey.
use super::*;
use std::{collections::BTreeMap, io::Write};

mod adversarial;
pub(super) mod guards;
mod ranges;
mod research;
mod sv_cases;
mod transactions;
mod verald;

type Counted = (Case, BigUint);

fn counted(
    name: impl Into<String>,
    vars: &[Term],
    constraints: Vec<Term>,
    count: impl Into<BigUint>,
) -> Counted {
    let name = name.into();
    let count = count.into();
    let context: Env = vars
        .iter()
        .map(|t| (t.0.op[1..].into(), t.clone()))
        .collect();
    assert_eq!(context.len(), vars.len(), "{name}");
    let expected = if count == BigUint::ZERO {
        Verdict::Unsat
    } else {
        Verdict::Sat
    };
    (
        Case {
            name,
            formula: all(constraints),
            context,
            expected,
        },
        count,
    )
}

fn distinct(vars: &[Term]) -> Vec<Term> {
    let mut terms = Vec::new();
    for (i, x) in vars.iter().enumerate() {
        for y in &vars[..i] {
            terms.push(not(eq(x.clone(), y.clone())));
        }
    }
    terms
}

fn word_sum(fields: &[Term]) -> Term {
    fields
        .iter()
        .cloned()
        .reduce(|x, y| binary("bvadd", &x, y))
        .unwrap()
}

// Eight independent four-bit quantities accumulated at different widths.
// For a nonwrapping sum s of n fields, inclusion-exclusion gives
// sum_j (-1)^j C(n,j) C(s - 16j + n - 1, n - 1).
fn budgets(cases: &mut Vec<Counted>) {
    let fields: Vec<_> = (0..8).map(|i| word(&format!("slot{i}"), 32)).collect();
    let mut terms = vec![eq(word_sum(&fields), bv(32, 60))];
    for field in &fields {
        terms.push(compare("bvule", field.clone(), bv(32, 15)));
    }
    // The first six slots must total 30..=60 to leave 0..=30 for the last two.
    cases.push(counted(
        "budget_capped",
        &fields,
        terms.clone(),
        128_912_240u64,
    ));
    cases.push(counted(
        "budget_capped_prefix",
        &fields[..6],
        terms,
        13_856_480u64,
    ));

    // Center each slot at a different signed offset. Translating by its
    // minimum preserves the count even though intermediate sums can wrap.
    let mut terms = Vec::new();
    for (i, field) in fields.iter().enumerate() {
        let lo = i as i32 - 11;
        terms.push(compare("bvsle", bv(32, lo as u32 as u64), field.clone()));
        terms.push(compare("bvsle", field.clone(), bv(32, (lo + 15) as u64)));
    }
    terms.push(eq(word_sum(&fields), bv(32, 0)));
    cases.push(counted("budget_signed", &fields, terms, 128_912_240u64));

    // With a four-bit accumulator every prefix fixes one final nibble.
    let fields: Vec<_> = (0..8).map(|i| word(&format!("slot{i}"), 4)).collect();
    cases.push(counted(
        "budget_wrapping",
        &fields,
        vec![eq(word_sum(&fields), bv(4, 12))],
        1u64 << 28,
    ));
}

fn cases() -> Vec<Counted> {
    let mut cases = uniform_cases();
    research::add(&mut cases);
    sv_cases::add(&mut cases);
    budgets(&mut cases);

    // A single extra predicate can defeat functional elimination.
    for (width, odd, nonzero, sparse) in [
        (8, "mul_odd_8", "mul_nonzero_8", "mul_inverse_8"),
        (16, "mul_odd_16", "mul_nonzero_16", "mul_inverse_16"),
        (32, "mul_odd_32", "mul_nonzero_32", "mul_inverse_32"),
    ] {
        let [a, b, p] = ["a", "b", "p"].map(|n| word(n, width));
        let product = binary("bvmul", &a, b.clone());
        let definition = eq(p.clone(), product.clone());
        let vars = [a.clone(), b.clone(), p.clone()];
        let n = 1u64 << width;
        cases.push(counted(
            odd,
            &vars,
            vec![
                definition.clone(),
                eq(binary("bvand", &p, bv(width, 1)), bv(width, 1)),
            ],
            (n / 2).pow(2),
        ));
        cases.push(counted(
            nonzero,
            &vars,
            vec![definition, not(eq(a.clone(), bv(width, 0)))],
            (n - 1) * n,
        ));
        // Exactly the odd words have a unique multiplicative inverse.
        cases.push(counted(
            sparse,
            &[a, b],
            vec![eq(product, bv(width, 1))],
            n / 2,
        ));
    }

    for (name, bits) in [("permutation_except_8", 3), ("permutation_except_16", 4)] {
        let n = 1u64 << bits;
        let ids: Vec<_> = (0..n).map(|i| word(&format!("id{i}"), bits)).collect();
        let mut terms = distinct(&ids);
        terms.push(not(eq(ids[0].clone(), bv(bits, 0))));
        cases.push(counted(
            name,
            &ids,
            terms,
            (n - 1) * (1..n).product::<u64>(),
        ));
    }
    let holes: Vec<_> = (0..5).map(|i| word(&format!("hole{i}"), 2)).collect();
    cases.push(counted("pigeonhole_5_4", &holes, distinct(&holes), 0u64));

    // Independent components with very different preferred representations.
    let [a, b, p, addr] = ["a", "b", "p", "addr"].map(|n| word(n, 32));
    let product = eq(p.clone(), binary("bvmul", &a, b.clone()));
    cases.push(counted(
        "mixed_components",
        &[a.clone(), b.clone(), p.clone(), addr.clone()],
        vec![
            product.clone(),
            eq(binary("bvand", &addr, bv(32, 4095)), bv(32, 0)),
        ],
        BigUint::from(1u8) << 84usize,
    ));

    let mut ids: Vec<_> = (0..16).map(|i| word(&format!("id{i}"), 4)).collect();
    let mut terms = distinct(&ids);
    terms.push(product);
    ids.extend([a, b, p]);
    cases.push(counted(
        "mixed_permutation",
        &ids,
        terms,
        BigUint::from((1..=16u64).product::<u64>()) << 64usize,
    ));

    // Branch m has 2^m extensions. Hiding the payload should leave eight choices.
    let mode = word("mode", 3);
    let data = word("data", 8);
    let terms: Vec<_> = (0..8)
        .map(|m| {
            compare(
                "=>",
                eq(mode.clone(), bv(3, m)),
                compare("bvult", data.clone(), bv(8, 1 << m)),
            )
        })
        .collect();
    cases.push(counted(
        "skew_joint",
        &[mode.clone(), data],
        terms.clone(),
        255u64,
    ));
    cases.push(counted("skew_projected", &[mode], terms, 8u64));
    cases
}

impl Results {
    // Only resource exhaustion is an expected observation in survey mode.
    // Invalid queries, validation failures and unsupported operations stay fatal.
    pub(super) fn record_limit(&mut self, case: &Case, reason: String, ns: u128) {
        assert!(
            reason.ends_with("budget exhausted") || reason.ends_with("limit exceeded"),
            "{}: {reason}",
            case.name
        );
        self.limit = Some((reason, ns));
    }
}

// Check the complete rank map on small projections outside the timed draws.
// A hidden witness cannot make a repeated projected tuple count as distinct.
fn check_ranks(case: &Case, sampler: &UniformSampler, rank_limit: usize) {
    let Ok(n) = usize::try_from(sampler.count()) else {
        return;
    };
    if n > rank_limit {
        return;
    }
    let mut ranks = Results::default();
    for rank in 0..n {
        let model = sampler.model_at(&rank.into()).unwrap();
        ranks.record(case, rank as u64, model, 0);
    }
    assert_eq!(ranks.models.len(), n, "{}", case.name);
}

fn exact_results(
    case: &Case,
    count: &BigUint,
    samples: usize,
    limits: Limits,
    rank_limit: usize,
) -> (Results, u128) {
    let start = Instant::now();
    let prepared = UniformSampler::new(&case.formula, &case.context, limits);
    let setup = start.elapsed().as_nanos();
    let results = match prepared {
        Ok(sampler) => {
            assert_eq!(sampler.count(), count, "{}", case.name);
            let results = draws(case, &sampler, samples);
            check_ranks(case, &sampler, rank_limit);
            results
        }
        Err(reason) => {
            let mut results = Results::default();
            results.record_limit(case, reason, setup);
            results
        }
    };
    (results, setup)
}

const DEADLINES_MS: [u128; 4] = [10, 100, 1000, 10000];

#[derive(Default)]
struct Coverage {
    total: usize,
    ok: usize,
    within: [usize; 4],
}

impl Coverage {
    fn report(
        &mut self,
        case: &Case,
        count: &BigUint,
        solver: &str,
        samples: usize,
        setup: u128,
        mut results: Results,
    ) {
        self.total += 1;
        let completed = results.ns.len();
        let latency = if let Some(first) = results.ns.first().copied() {
            let cold = setup + first;
            if results.limit.is_none() {
                self.ok += 1;
                for (within, ms) in self.within.iter_mut().zip(DEADLINES_MS) {
                    *within += usize::from(cold <= ms * 1_000_000);
                }
            }
            let (mean, p50, p95) = results.latencies();
            format!("{cold},{mean},{p50},{p95}")
        } else {
            ",,,".into()
        };
        let (status, failure) = match &results.limit {
            Some((reason, ns)) => ("limit", format!("{ns},\"{}\"", reason.replace('"', "\"\""))),
            None => ("ok", ",".to_owned()),
        };
        println!(
            "{},{solver},{},{count},{status},{samples},{completed},{setup},{latency},{},{failure}",
            case.name,
            case.expected.as_str(),
            results.models.len()
        );
    }
}

pub(super) enum Corpus {
    Offline,
    Transactions,
    Adversarial,
    Verald,
    Guards,
    Ranges,
    Satlib(std::path::PathBuf),
    Mc(u16, std::path::PathBuf, &'static str),
}

pub(super) fn run(samples: usize, filter: &str, exact: bool, suite: Corpus, large: bool) {
    let mut coverage = BTreeMap::<_, Coverage>::new();
    println!(
        "case,solver,expected,expected_models,status,requested,completed,preparation_ns,first_ns,mean_ns,p50_ns,p95_ns,distinct,limit_ns,reason"
    );
    // Include the sole idle tuple among all 14,834 eight-port routes.
    // A short random sample is unlikely to exercise that branch.
    let rank_limit = if matches!(suite, Corpus::Adversarial) {
        16_384
    } else {
        256
    };
    let inputs = match suite {
        Corpus::Offline => cases(),
        Corpus::Adversarial => adversarial::cases(),
        Corpus::Transactions => transactions::cases(),
        Corpus::Verald => verald::cases(),
        Corpus::Guards => guards::cases(),
        Corpus::Satlib(dir) => research::satlib(&dir),
        Corpus::Ranges => ranges::cases(),
        Corpus::Mc(year, dir, manifest) => research::mc(year, &dir, manifest),
    };
    for (case, count) in inputs {
        if !case.name.contains(filter) {
            continue;
        }
        if exact {
            let (solver, limits) = if large {
                (
                    "uniform_large",
                    Limits {
                        max_clauses: 1 << 27,
                        max_terms: 1 << 22,
                        max_work: 8_000_000_000,
                        timeout_ms: 120_000,
                        ..Limits::default()
                    },
                )
            } else {
                ("uniform", Limits::default())
            };
            let (results, setup) = exact_results(&case, &count, samples, limits, rank_limit);
            coverage
                .entry(solver)
                .or_default()
                .report(&case, &count, solver, samples, setup, results);
        } else {
            for (name, results) in paired(&case, samples, true) {
                coverage
                    .entry(name)
                    .or_default()
                    .report(&case, &count, name, samples, 0, results);
            }
        }
    }
    assert!(!coverage.is_empty(), "no matching benchmarks");
    let mut summary = std::io::stderr().lock();
    for (solver, c) in coverage {
        write!(
            summary,
            "{solver} completed {}/{} cases. First result within",
            c.ok, c.total
        )
        .unwrap();
        for (ms, n) in DEADLINES_MS.into_iter().zip(c.within) {
            write!(summary, " {ms}ms={n}").unwrap();
        }
        writeln!(summary).unwrap();
    }
}
