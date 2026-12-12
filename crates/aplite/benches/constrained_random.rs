//! Paired, cold scalar solves. Build terms outside the timed section.
use aplite::{
    Env, Limits, Outcome, Sort, Term, Verdict, and, boolv, bv, eq, ite, node, not, solve_seeded,
    solve_seeded_cdcl, var,
};
use std::{collections::BTreeSet, hint::black_box, time::Instant};

struct Case {
    name: &'static str,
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
    let mut add = |name, vars: &[Term], constraints, expected| {
        let context = vars
            .iter()
            .map(|t| (t.0.op[1..].into(), t.clone()))
            .collect();
        cases.push(Case {
            name,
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

    fn report(&mut self, case: &Case, solver: &str) {
        self.ns.sort_unstable();
        let n = self.ns.len();
        let percentile = |p: usize| self.ns[(n * p).div_ceil(100) - 1];
        println!(
            "{},{},{},{n},{},{},{},{},{},{}",
            case.name,
            solver,
            case.expected.as_str(),
            self.ns.iter().sum::<u128>() / n as u128,
            percentile(50),
            percentile(95),
            self.work / n as u64,
            self.word_hits,
            self.models.len()
        );
    }
}

fn main() {
    let mut samples = if cfg!(debug_assertions) { 1usize } else { 64 };
    let mut filter = String::new();
    for arg in std::env::args().skip(1) {
        if let Some(value) = arg.strip_prefix("--samples=") {
            samples = value.parse().expect("positive sample count");
        } else if arg == "--test" {
            samples = 1;
        } else if arg != "--bench" {
            filter = arg;
        }
    }
    assert!(samples > 0);
    let cases: Vec<_> = corpus()
        .into_iter()
        .filter(|case| case.name.contains(&filter))
        .collect();
    assert!(!cases.is_empty(), "no matching benchmarks");
    println!("case,solver,expected,samples,mean_ns,p50_ns,p95_ns,mean_work,word_hits,distinct");
    for case in cases {
        let solvers: [(&str, fn(&Term, &Env, Limits, u64) -> Outcome); 2] =
            [("cdcl", solve_seeded_cdcl), ("hybrid", solve_seeded)];
        let mut results = [Results::default(), Results::default()];
        for seed in 0..samples {
            for i in 0..solvers.len() {
                let index = (seed + i) % solvers.len();
                let start = Instant::now();
                let result = black_box(solvers[index].1(
                    &case.formula,
                    &case.context,
                    Limits::default(),
                    seed as u64,
                ));
                let ns = start.elapsed().as_nanos();
                results[index].record(&case, seed as u64, result, ns);
            }
        }
        for ((name, _), result) in solvers.into_iter().zip(&mut results) {
            result.report(&case, name);
        }
    }
}
