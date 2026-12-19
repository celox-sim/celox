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
