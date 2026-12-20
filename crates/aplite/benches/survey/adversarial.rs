//! Synthetic counterparts of adversarial.sv. All reference counts are
//! computed before timing and without calling the solver.
use super::*;

pub(super) fn cases() -> Vec<Counted> {
    let mut cases = Vec::new();
    for n in [4usize, 8, 16] {
        crossbar(&mut cases, n);
        banks(&mut cases, n);
    }
    for n in [4, 6, 8] {
        grants(&mut cases, n);
    }
    byte_swap(&mut cases);
    credit_ring(&mut cases);
    masked_reverse(&mut cases);
    weighted(&mut cases);
    cases
}

fn ports(n: usize) -> Vec<Term> {
    assert!(n.is_power_of_two());
    (0..n)
        .map(|i| word(&format!("dst{i}"), n.ilog2()))
        .collect()
}

fn crossbar(cases: &mut Vec<Counted>, n: usize) {
    let mut dst = ports(n);
    let mut active = distinct(&dst);
    let mut idle = Vec::new();
    for (i, x) in dst.iter().enumerate() {
        let same = eq(x.clone(), bv(n.ilog2(), i as u64));
        active.push(not(same.clone()));
        idle.push(same);
    }
    // D(0) = 1, D(1) = 0. The cycle containing port 0 either has
    // length two or shrinks to a derangement on n-1 ports.
    let (mut prev, mut count) = (1u64, 0u64);
    for k in 2..=n as u64 {
        (prev, count) = (count, (k - 1) * (prev + count));
    }
    cases.push(counted(
        format!("sv_crossbar_active_{n}"),
        &dst,
        active.clone(),
        count,
    ));

    let enable = word("enable", 1);
    let terms = vec![sv(ite(
        eq(enable.clone(), bv(1, 1)),
        all(active),
        all(idle),
    ))];
    // Idle has exactly one witness. Hiding the routing gives both
    // values of enable one rank each, even when D(n) is enormous.
    cases.push(counted(
        format!("sv_crossbar_enable_{n}"),
        std::slice::from_ref(&enable),
        terms.clone(),
        2u64,
    ));
    dst.push(enable);
    cases.push(counted(
        format!("sv_crossbar_joint_{n}"),
        &dst,
        terms,
        count + 1,
    ));
}

fn banks(cases: &mut Vec<Counted>, n: usize) {
    let dst = ports(n);
    let mut terms = distinct(&dst);
    let even = |x: &Term| {
        let low = node(Sort::Bv(1), "(_ extract 0 0)", vec![x.clone()]);
        sv(eq(low, bv(1, 0)))
    };
    // The first half must exhaust the even destinations. The remaining
    // ports permute the odd destinations independently.
    terms.extend(dst[..n / 2].iter().map(even));
    let ways = (1..=(n / 2) as u64).product::<u64>().pow(2);
    cases.push(counted(
        format!("sv_banks_tight_{n}"),
        &dst,
        terms.clone(),
        ways,
    ));
    terms.push(even(&dst[n / 2]));
    // Hall violation despite having exactly n ports and n destinations.
    cases.push(counted(format!("sv_banks_over_{n}"), &dst, terms, 0u64));
}

// Add one labeled row at a time. Permuting columns with the same
// remaining workload preserves the number of completions. Keep every
// transition, including those leading to the same sorted state.
fn matrices(n: usize, rows: &[usize]) -> u64 {
    let mut states = BTreeMap::from([(vec![n / 2; n], 1u64)]);
    for left in (0..n).rev() {
        let mut next = BTreeMap::new();
        for (need, count) in states {
            for &mask in rows {
                let mut after = need.clone();
                let valid = after.iter_mut().enumerate().all(|(i, v)| {
                    let bit = (mask >> i) & 1;
                    if *v < bit {
                        return false;
                    }
                    *v -= bit;
                    *v <= left
                });
                if valid {
                    after.sort_unstable();
                    *next.entry(after).or_insert(0u64) += count;
                }
            }
        }
        states = next;
    }
    states[&vec![0; n]]
}

fn grants(cases: &mut Vec<Counted>, n: usize) {
    let cells: Vec<_> = (0..n * n).map(|i| word(&format!("grant{i}"), 1)).collect();
    let wide: Vec<_> = cells
        .iter()
        .map(|x| node(Sort::Bv(32), "(_ zero_extend 31)", vec![x.clone()]))
        .collect();
    let quota = n as u64 / 2;
    let mut terms = Vec::new();
    for row in wide.chunks_exact(n) {
        terms.push(sv(eq(word_sum(row), bv(32, quota))));
    }
    let column = |i, target| {
        let bits: Vec<_> = wide.iter().skip(i).step_by(n).cloned().collect();
        sv(eq(word_sum(&bits), bv(32, target)))
    };
    terms.extend((0..n).map(|i| column(i, quota)));
    let rows: Vec<_> = (0..1usize << n)
        .filter(|m| m.count_ones() as u64 == quota)
        .collect();
    cases.push(counted(
        format!("sv_grants_balanced_{n}"),
        &cells,
        terms.clone(),
        matrices(n, &rows),
    ));
    // Any first row extends by alternating it with its complement.
    cases.push(counted(
        format!("sv_grants_first_{n}"),
        &cells[..n],
        terms.clone(),
        rows.len(),
    ));
    // Replace the last quota. The row and column totals now disagree
    // by one, but no individual quota is out of range.
    terms.pop();
    terms.push(column(n - 1, quota + 1));
    cases.push(counted(format!("sv_grants_over_{n}"), &cells, terms, 0u64));
}

fn byte_swap(cases: &mut Vec<Counted>) {
    let vars = ["x", "y"].map(|s| word(s, 64));
    let extract = |x: &Term, lo: u32, n: u32| {
        node(
            Sort::Bv(n),
            format!("(_ extract {} {lo})", lo + n - 1),
            vec![x.clone()],
        )
    };
    let mut terms: Vec<_> = (0..8)
        .map(|i| {
            sv(eq(
                extract(&vars[0], 8 * i, 8),
                extract(&vars[1], 56 - 8 * i, 8),
            ))
        })
        .collect();
    cases.push(counted(
        "sv_swap_64",
        &vars,
        terms.clone(),
        BigUint::from(1u8) << 64usize,
    ));
    // A permutation preserves XOR parity.
    let parity = |x: &Term| {
        (0..64)
            .map(|i| extract(x, i, 1))
            .reduce(|a, b| binary("bvxor", &a, b))
            .unwrap()
    };
    terms.push(sv(not(eq(parity(&vars[0]), parity(&vars[1])))));
    cases.push(counted("sv_swap_bad_parity_64", &vars, terms, 0u64));
}

fn credit_ring(cases: &mut Vec<Counted>) {
    let vars: Vec<_> = (0..32).map(|i| word(&format!("q{i:02}"), 16)).collect();
    let wide: Vec<_> = vars
        .iter()
        .map(|v| node(Sort::Bv(32), "(_ zero_extend 16)", vec![v.clone()]))
        .collect();
    let pairs: Vec<_> = (0..32)
        .map(|i| {
            sv(compare(
                "bvsle",
                binary("bvadd", &wide[i], wide[(i + 1) % 32].clone()),
                bv(32, 65535),
            ))
        })
        .collect();
    // Every queue occurs twice. At the maximum all pairs must sum to
    // 65535, leaving only the first queue free.
    for (kind, total, count) in [("tight", 1048560, 65536u64), ("over", 1048561, 0)] {
        let mut terms = pairs.clone();
        terms.push(sv(eq(word_sum(&wide), bv(32, total))));
        cases.push(counted(format!("sv_ring_{kind}_32"), &vars, terms, count));
    }
}

fn masked_reverse(cases: &mut Vec<Counted>) {
    let vars = ["data", "mask", "result"].map(|s| word(s, 32));
    let bit = |x: &Term, i: u32| node(Sort::Bv(1), format!("(_ extract {i} {i})"), vec![x.clone()]);
    let terms: Vec<_> = (0..32)
        .map(|i| {
            sv(eq(
                bit(&vars[2], i),
                binary("bvand", &bit(&vars[0], 31 - i), bit(&vars[1], i)),
            ))
        })
        .collect();
    // Every pair of operands fixes one result. Every result is possible
    // with an all-ones mask, regardless of its other witnesses.
    cases.push(counted(
        "sv_masked_joint_32",
        &vars,
        terms.clone(),
        1u128 << 64,
    ));
    cases.push(counted(
        "sv_masked_output_32",
        &vars[2..],
        terms,
        1u64 << 32,
    ));
}

fn weighted(cases: &mut Vec<Counted>) {
    const TARGET: usize = 65000;
    let vars: Vec<_> = (0..8).map(|i| word(&format!("q{i}"), 12)).collect();
    let products: Vec<_> = vars
        .iter()
        .enumerate()
        .map(|(i, x)| {
            let wide = node(Sort::Bv(32), "(_ zero_extend 20)", vec![x.clone()]);
            binary("bvmul", &wide, bv(32, i as u64 + 1))
        })
        .collect();
    // Independent convolution with a sliding window per residue.
    // The whole domain has 96 bits, so each count fits u128.
    let mut ways = vec![0u128; TARGET + 1];
    ways[0] = 1;
    for weight in 1..=8 {
        let mut next = vec![0u128; TARGET + 1];
        for j in 0..=TARGET {
            next[j] = ways[j];
            if j >= weight {
                next[j] += next[j - weight];
            }
            if j >= 4096 * weight {
                next[j] -= ways[j - 4096 * weight];
            }
        }
        ways = next;
    }
    let sum = word_sum(&products);
    let target = bv(32, TARGET as u64);
    cases.push(counted(
        "sv_weighted_exact_8",
        &vars,
        vec![sv(eq(sum.clone(), target.clone()))],
        ways[TARGET],
    ));
    cases.push(counted(
        "sv_weighted_limit_8",
        &vars,
        vec![sv(compare("bvsle", sum.clone(), target))],
        ways.iter().sum::<u128>(),
    ));
    // The largest possible product is 442260. No wrap can supply
    // the missing residue modulo three.
    cases.push(counted(
        "sv_weighted_bad_residue_8",
        &vars,
        vec![sv(eq(binary("bvmul", &sum, bv(32, 3)), bv(32, 195001)))],
        0u64,
    ));
}
