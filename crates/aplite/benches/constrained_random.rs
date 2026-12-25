//! Paired cold solves, or exact sampler setup and draws with `--uniform`.
mod survey;

use aplite::{
    Env, Limits, Outcome, Sort, Term, UniformSampler, Verdict, and, boolv, bv, eq, ite, node, not,
    solve_seeded, solve_seeded_cdcl, var,
};
use num_bigint::BigUint;
use std::{collections::BTreeSet, hint::black_box, time::Instant};

struct Case {
    name: String,
    formula: Term,
    context: Env,
    expected: Verdict,
}

fn word(name: &str, width: u32) -> Term {
    var(name.into(), Sort::Bv(width))
}

fn binary(op: &str, x: &Term, y: Term) -> Term {
    node(x.0.sort.clone(), op, vec![x.clone(), y])
}

fn compare(op: &str, x: Term, y: Term) -> Term {
    node(Sort::Bool, op, vec![x, y])
}

// The heap represents SV relations as one-bit values, then tests for nonzero.
fn sv(predicate: Term) -> Term {
    not(eq(ite(predicate, bv(1, 1), bv(1, 0)), bv(1, 0)))
}

fn all(mut terms: Vec<Term>) -> Term {
    if terms.len() <= 1 {
        return terms.pop().unwrap_or_else(|| boolv(true));
    }
    let right = terms.split_off(terms.len() / 2);
    and(all(terms), all(right))
}

fn corpus() -> Vec<Case> {
    let mut cases = Vec::new();
    let mut add = |name: &str, vars: &[Term], constraints, expected| {
        let context = vars
            .iter()
            .map(|t| (t.0.op[1..].into(), t.clone()))
            .collect();
        cases.push(Case {
            name: name.into(),
            formula: all(constraints),
            context,
            expected,
        });
    };
    use Verdict::{Sat, Unsat};

    // Adapted from class.vtest and celox-heap randomization tests.
    let x = word("x", 4);
    let y = word("y", 4);
    for (name, limit, expected) in [("packet", 4, Sat), ("packet_impossible", 1, Unsat)] {
        let extend = |t: &Term| node(Sort::Bv(32), "(_ zero_extend 28)", vec![t.clone()]);
        add(
            name,
            &[x.clone(), y.clone()],
            vec![
                sv(compare("bvult", extend(&x), bv(32, limit))),
                sv(compare("bvult", extend(&y), bv(32, 4))),
                sv(eq(binary("bvadd", &extend(&x), extend(&y)), bv(32, 5))),
            ],
            expected,
        );
    }
    let value = word("value", 12);
    add(
        "enum_1024",
        std::slice::from_ref(&value),
        vec![not(all((0..1024)
            .map(|i| not(eq(value.clone(), bv(12, i * 3))))
            .collect()))],
        Sat,
    );
    let ticket = word("ticket", 16);
    let payload = word("payload", 16);
    add(
        "randc_exclusions",
        &[ticket.clone(), payload.clone()],
        vec![
            sv(eq(ticket.clone(), payload)),
            all((0..64)
                .map(|i| not(eq(ticket.clone(), bv(16, i * 53))))
                .collect()),
        ],
        Sat,
    );
    let len = word("len", 32);
    let size = word("size", 32);
    add(
        "array_size",
        &[len.clone(), size.clone()],
        vec![
            sv(compare("bvsle", bv(32, 0), len.clone())),
            sv(compare("bvsle", len.clone(), bv(32, 15))),
            sv(eq(size, len)),
        ],
        Sat,
    );
    let addr = word("addr", 64);
    add(
        "region",
        std::slice::from_ref(&addr),
        vec![
            sv(compare("bvule", bv(64, 0x1000), addr.clone())),
            sv(compare("bvule", addr.clone(), bv(64, 0xffff))),
            sv(not(and(
                compare("bvule", addr.clone(), bv(64, 0x7fff)),
                compare("bvule", bv(64, 0x6000), binary("bvadd", &addr, bv(64, 63))),
            ))),
        ],
        Sat,
    );
    add(
        "packed_selects",
        std::slice::from_ref(&addr),
        vec![
            sv(eq(
                node(Sort::Bv(2), "(_ extract 1 0)", vec![addr.clone()]),
                bv(2, 0),
            )),
            sv(eq(
                node(Sort::Bv(8), "(_ extract 63 56)", vec![addr.clone()]),
                bv(8, 0xa5),
            )),
        ],
        Sat,
    );
    let lanes: Vec<_> = (0..32).map(|i| word(&format!("v{i}"), 32)).collect();
    add(
        "foreach_32",
        &lanes,
        lanes
            .iter()
            .flat_map(|x| {
                [
                    sv(compare("bvsle", bv(32, 10), x.clone())),
                    sv(compare("bvsle", x.clone(), bv(32, 20))),
                ]
            })
            .collect(),
        Sat,
    );

    // Synthetic scaling, arithmetic, mixed bitwise and fallback cases.
    add("free_32", &lanes, vec![], Sat);
    let ids: Vec<_> = (0..16).map(|i| word(&format!("id{i}"), 4)).collect();
    let mut distinct = Vec::new();
    for (i, x) in ids.iter().enumerate() {
        for y in &ids[..i] {
            distinct.push(not(eq(x.clone(), y.clone())));
        }
    }
    add("permutation_16", &ids, distinct, Sat);
    add(
        "aligned_64",
        std::slice::from_ref(&addr),
        vec![
            compare("bvult", addr.clone(), bv(64, 1 << 48)),
            eq(binary("bvand", &addr, bv(64, 4095)), bv(64, 0)),
        ],
        Sat,
    );
    let a = word("a", 32);
    let b = word("b", 32);
    let c = word("c", 32);
    add(
        "checksum_32",
        &[a.clone(), b.clone()],
        vec![eq(binary("bvadd", &a, b.clone()), bv(32, 0x12345678))],
        Sat,
    );
    add(
        "product_32",
        &[a.clone(), b.clone(), c.clone()],
        vec![eq(c, binary("bvmul", &a, b))],
        Sat,
    );
    add(
        "inverse_32",
        std::slice::from_ref(&a),
        vec![eq(
            binary("bvmul", &a, bv(32, 0x9e3779b9)),
            bv(32, 0x12345678),
        )],
        Sat,
    );
    let shift = word("shift", 8);
    add(
        "shift_8",
        std::slice::from_ref(&shift),
        vec![sv(eq(binary("bvshl", &bv(8, 1), shift.clone()), bv(8, 16)))],
        Sat,
    );
    add(
        "conflicting_bits",
        std::slice::from_ref(&a),
        vec![
            eq(binary("bvand", &a, bv(32, 3)), bv(32, 1)),
            eq(binary("bvand", &a, bv(32, 1)), bv(32, 0)),
        ],
        Unsat,
    );
    cases
}

#[derive(Default)]
struct Results {
    ns: Vec<u128>,
    work: u64,
    models: BTreeSet<Vec<String>>,
    word_hits: usize,
    limit: Option<(String, u128)>,
}

impl Results {
    fn record(&mut self, case: &Case, seed: u64, result: Outcome, ns: u128) {
        assert_eq!(
            result.verdict, case.expected,
            "{} seed {seed} {:?}",
            case.name, result.reason
        );
        if result.verdict == Verdict::Sat {
            assert!(result.original_formula_validated);
            assert_eq!(result.context_values.len(), case.context.len());
            self.models
                .insert(result.context_values.values().map(|v| v.smt()).collect());
            self.word_hits +=
                usize::from(result.search_strategy == aplite::finite::SearchStrategy::WordSearch);
        }
        self.ns.push(ns);
        self.work += result.stats.work;
    }

    fn latencies(&mut self) -> (u128, u128, u128) {
        self.ns.sort_unstable();
        let n = self.ns.len();
        let percentile = |p: usize| self.ns[(n * p).div_ceil(100) - 1];
        (
            self.ns.iter().sum::<u128>() / n as u128,
            percentile(50),
            percentile(95),
        )
    }

    fn report(&mut self, case: &Case, solver: &str) {
        let n = self.ns.len();
        let (mean, p50, p95) = self.latencies();
        println!(
            "{},{},{},{n},{mean},{p50},{p95},{},{},{}",
            case.name,
            solver,
            case.expected.as_str(),
            self.work / n as u64,
            self.word_hits,
            self.models.len()
        );
    }
}

fn uniform_cases() -> Vec<(Case, BigUint)> {
    let mut cases: Vec<_> = corpus()
        .into_iter()
        .map(|case| {
            let count = match case.name.as_str() {
                "packet" => BigUint::from(2u32),
                "packet_impossible" | "conflicting_bits" => BigUint::ZERO,
                "enum_1024" => BigUint::from(1024u32),
                "randc_exclusions" => BigUint::from((1u32 << 16) - 64),
                "array_size" => BigUint::from(16u32),
                "region" => BigUint::from(0xf000u32 - (0x2000 + 63)),
                "aligned_64" => BigUint::from(1u64 << 36),
                "checksum_32" => BigUint::from(1u64 << 32),
                "shift_8" | "inverse_32" => BigUint::from(1u8),
                "foreach_32" => BigUint::from(11u8).pow(32),
                "product_32" => BigUint::from(1u8) << 64usize,
                "permutation_16" => BigUint::from((1..=16u64).product::<u64>()),
                "packed_selects" => BigUint::from(1u64 << 54),
                "free_32" => BigUint::from(1u32) << 1024usize,
                name => panic!("missing exact count for {name}"),
            };
            (case, count)
        })
        .collect();
    // With the gate clear, all data values are legal. With it set, only zero is.
    let gate = var("gate".into(), Sort::Bool);
    let data = word("data", 32);
    let formula = compare("=>", gate.clone(), eq(data.clone(), bv(32, 0)));
    for (name, context, count) in [
        (
            "gate_data",
            Env::from([("gate".into(), gate.clone()), ("data".into(), data)]),
            (1u64 << 32) + 1,
        ),
        ("gate_projected", Env::from([("gate".into(), gate)]), 2),
    ] {
        cases.push((
            Case {
                name: name.into(),
                context,
                formula: formula.clone(),
                expected: Verdict::Sat,
            },
            BigUint::from(count),
        ));
    }
    cases
}

fn draws(case: &Case, sampler: &UniformSampler, samples: usize) -> Results {
    let mut results = Results::default();
    // A reproducible SplitMix64 stream shared by consecutive draws.
    let mut state = 0u64;
    let mut next = || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    for index in 0..samples {
        let start = Instant::now();
        let result = black_box(sampler.sample_with(&mut next));
        results.record(case, index as u64, result, start.elapsed().as_nanos());
    }
    results
}

fn uniform(samples: usize, filter: &str) {
    let mut matched = false;
    println!(
        "case,expected,samples,models,preparation_ns,preparation_work,mean_ns,p50_ns,p95_ns,distinct"
    );
    for (case, count) in uniform_cases() {
        if !case.name.contains(filter) {
            continue;
        }
        matched = true;
        let start = Instant::now();
        let sampler = UniformSampler::new(&case.formula, &case.context, Limits::default())
            .unwrap_or_else(|reason| panic!("{}: {reason}", case.name));
        let preparation_ns = start.elapsed().as_nanos();
        assert_eq!(sampler.count(), &count, "{}", case.name);
        let mut results = draws(&case, &sampler, samples);
        let (mean, p50, p95) = results.latencies();
        println!(
            "{},{},{samples},{count},{preparation_ns},{},{mean},{p50},{p95},{}",
            case.name,
            case.expected.as_str(),
            sampler.preparation_work(),
            results.models.len()
        );
    }
    assert!(matched, "no matching benchmarks");
}

fn paired(case: &Case, samples: usize, survey: bool) -> [(&'static str, Results); 2] {
    let solvers: [(&str, fn(&Term, &Env, Limits, u64) -> Outcome); 2] =
        [("cdcl", solve_seeded_cdcl), ("hybrid", solve_seeded)];
    let mut results = [Results::default(), Results::default()];
    for seed in 0..samples {
        for i in 0..solvers.len() {
            let index = (seed + i) % solvers.len();
            if results[index].limit.is_some() {
                continue;
            }
            let start = Instant::now();
            let result = black_box(solvers[index].1(
                &case.formula,
                &case.context,
                Limits::default(),
                seed as u64,
            ));
            let ns = start.elapsed().as_nanos();
            if survey && result.verdict == Verdict::Unknown {
                let reason = result.reason.expect("missing unknown reason");
                results[index].record_limit(case, reason, ns);
            } else {
                results[index].record(case, seed as u64, result, ns);
            }
        }
    }
    let [cdcl, hybrid] = results;
    [(solvers[0].0, cdcl), (solvers[1].0, hybrid)]
}

fn main() {
    let mut samples = if cfg!(debug_assertions) { 1usize } else { 64 };
    let mut filter = String::new();
    let mut large = false;
    let mut batches = false;
    let mut exact = false;
    let mut survey = false;
    let mut suite = survey::Corpus::Offline;
    for arg in std::env::args().skip(1) {
        if let Some(value) = arg.strip_prefix("--samples=") {
            samples = value.parse().expect("positive sample count");
        } else if let Some(dir) = arg.strip_prefix("--satlib=") {
            suite = survey::Corpus::Satlib(dir.into());
            survey = true;
        } else if let Some(dir) = arg.strip_prefix("--cnf-dir=") {
            suite = survey::Corpus::CnfDir(dir.into());
            survey = true;
        } else if let Some((flag, dir)) = arg.split_once('=')
            && flag.starts_with("--mc")
        {
            let (year, manifest) = match flag {
                "--mc2020" => (2020, include_str!("survey/mc2020.csv")),
                "--mc2021" => (2021, include_str!("survey/mc2021.csv")),
                "--mc2022" => (2022, include_str!("survey/mc2022.csv")),
                "--mc2023" => (2023, include_str!("survey/mc2023.csv")),
                "--mc2024" => (2024, include_str!("survey/mc2024.csv")),
                "--mc2024-extra" => (2024, include_str!("survey/mc2024_extra.csv")),
                "--mc2024-wide" => (2024, include_str!("survey/mc2024_wide.csv")),
                "--mc2025" => (2025, include_str!("survey/mc2025.csv")),
                "--mc2026" => (2026, include_str!("survey/mc2026.csv")),
                _ => panic!("unknown competition suite {flag}"),
            };
            suite = survey::Corpus::Mc(year, dir.into(), manifest);
            survey = true;
        } else if arg == "--sv-adversarial" {
            suite = survey::Corpus::Adversarial;
            survey = true;
        } else if arg == "--sv-transactions" {
            suite = survey::Corpus::Transactions;
            survey = true;
        } else if arg == "--sv-verald" {
            suite = survey::Corpus::Verald;
            survey = true;
        } else if arg == "--ranges" {
            suite = survey::Corpus::Ranges;
            survey = true;
        } else if arg == "--guard-batches" {
            batches = true;
        } else if arg == "--guards" {
            suite = survey::Corpus::Guards;
            survey = true;
        } else if arg == "--test" {
            samples = 1;
        } else if arg == "--survey" {
            survey = true;
        } else if arg == "--large-count" {
            large = true;
        } else if arg == "--uniform" {
            exact = true;
        } else if arg != "--bench" {
            filter = arg;
        }
    }
    assert!(samples > 0);
    if batches {
        assert!(
            !survey && !large && !exact && filter.is_empty(),
            "--guard-batches accepts only --samples"
        );
        return survey::guards::batches(samples);
    }
    assert!(
        !large || survey && exact,
        "--large-count requires a survey and --uniform"
    );
    if survey {
        return survey::run(samples, &filter, exact, suite, large);
    }
    if exact {
        return uniform(samples, &filter);
    }
    let cases: Vec<_> = corpus()
        .into_iter()
        .filter(|case| case.name.contains(&filter))
        .collect();
    assert!(!cases.is_empty(), "no matching benchmarks");
    println!("case,solver,expected,samples,mean_ns,p50_ns,p95_ns,mean_work,word_hits,distinct");
    for case in cases {
        for (name, mut result) in paired(&case, samples, false) {
            result.report(&case, name);
        }
    }
}
