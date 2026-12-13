//! Synthetic SV-style credit and signed offset budgets. Count prefixes by
//! direct convolution. A prefix is included once if any hidden total works.
use super::*;

fn reference(n: usize, shown: usize, accepts: impl Fn(usize) -> bool) -> u128 {
    let mut ways = vec![1u128];
    for _ in 0..shown {
        let mut next = vec![0; ways.len() + 15];
        for (sum, count) in ways.into_iter().enumerate() {
            for value in 0..=15 {
                next[sum + value] += count;
            }
        }
        ways = next;
    }
    ways.into_iter()
        .enumerate()
        .filter(|(prefix, _)| (0..=15 * (n - shown)).any(|h| accepts(prefix + h)))
        .map(|(_, count)| count)
        .sum()
}

pub(super) fn cases() -> Vec<Counted> {
    let mut cases = Vec::new();
    for n in [4, 8, 12, 16] {
        for (kind, width) in [("credits", 32), ("offsets", 32), ("wrapping", 6)] {
            let slots = (0..n)
                .map(|i| word(&format!("slot{i:02}"), width))
                .collect::<Vec<_>>();
            let sum = word_sum(&slots);
            let signed = kind == "offsets";
            let mut constraints = Vec::new();
            for x in &slots {
                if signed {
                    constraints.push(sv(compare("bvsle", bv(width, 0xffff_fff8), x.clone())));
                    constraints.push(sv(compare("bvslt", x.clone(), bv(width, 8))));
                } else {
                    constraints.push(sv(compare("bvule", x.clone(), bv(width, 15))));
                }
            }
            match kind {
                "credits" => {
                    constraints.push(sv(compare("bvult", sum, bv(width, (6 * n + 4) as u64))))
                }
                "offsets" => {
                    constraints.push(sv(compare("bvsle", bv(width, 0xffff_fffa), sum.clone())));
                    constraints.push(sv(compare("bvsle", sum, bv(width, 6))));
                }
                "wrapping" => {
                    constraints.push(sv(compare("bvult", bv(width, 7), sum.clone())));
                    constraints.push(sv(compare("bvule", sum, bv(width, 12))));
                }
                _ => unreachable!(),
            }
            for (suffix, shown) in [("", n), ("_prefix", n - 2)] {
                let count = reference(n, shown, |s| match kind {
                    "credits" => s <= 6 * n + 3,
                    "offsets" => s.abs_diff(8 * n) <= 6,
                    "wrapping" => (8..=12).contains(&(s % 64)),
                    _ => unreachable!(),
                });
                cases.push(counted(
                    format!("range_{kind}_{n}{suffix}"),
                    &slots[..shown],
                    constraints.clone(),
                    count,
                ));
            }
        }
    }
    cases
}
