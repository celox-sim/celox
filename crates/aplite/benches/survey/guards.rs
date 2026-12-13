//! Two-state path feasibility queries inspired by Veryl's comb-loop tests.
//! Each constraint is the guard for traversing one edge of a candidate cycle.
//! A SAT witness identifies inputs enabling the edges. Oscillation is a separate question.
use super::*;

pub(super) fn cases() -> Vec<Counted> {
    let flag = |s: &str| var(s.into(), Sort::Bool);
    let or = |a, b| compare("or", a, b);
    let differs = |a, b| not(eq(a, b));
    let [s, t, u] = ["sel", "enable", "valid"].map(flag);
    let ab = [s.clone(), t.clone()];
    let mut cases = Vec::new();

    // Separate statements read the same SSA version of a stable input.
    cases.push(counted(
        "guard_complement",
        std::slice::from_ref(&s),
        vec![s.clone(), not(s.clone())],
        0u8,
    ));
    cases.push(counted(
        "guard_same_arm",
        std::slice::from_ref(&s),
        vec![s.clone(), s.clone()],
        1u8,
    ));
    // If a write separates the reads, the second test has a different input.
    let next = flag("sel_next");
    cases.push(counted(
        "guard_after_write",
        &[s.clone(), next.clone()],
        vec![s.clone(), not(next)],
        1u8,
    ));

    let both = and(s.clone(), t.clone());
    let de_morgan = not(or(not(s.clone()), not(t.clone())));
    cases.push(counted(
        "guard_equivalent",
        &ab,
        vec![differs(both.clone(), de_morgan.clone())],
        0u8,
    ));
    cases.push(counted(
        "guard_opposite_arms",
        &ab,
        vec![both.clone(), not(de_morgan)],
        0u8,
    ));
    cases.push(counted(
        "guard_inequivalent",
        &ab,
        vec![differs(both.clone(), s.clone())],
        1u8,
    ));
    // Equivalence is stronger than the implication needed to exclude this cycle.
    cases.push(counted(
        "guard_implication",
        &ab,
        vec![both.clone(), not(s.clone())],
        0u8,
    ));
    cases.push(counted(
        "guard_reverse_implication",
        &ab,
        vec![s.clone(), not(both)],
        1u8,
    ));

    // Every pair of edges can be enabled. Only the entire cycle is infeasible.
    let abc = [s.clone(), t.clone(), u.clone()];
    let chain = vec![eq(s.clone(), t.clone()), eq(t.clone(), u.clone())];
    let mut conflict = chain.clone();
    conflict.push(differs(s.clone(), u.clone()));
    cases.push(counted("guard_three_way", &abc, conflict, 0u8));
    let mut feasible = chain;
    feasible.push(eq(s, u));
    cases.push(counted("guard_three_way_sat", &abc, feasible, 2u8));

    // Carry and unsigned boundary cases. Exhaust all 256 inputs independently.
    let count = |f: fn(u8) -> bool| (0..=u8::MAX).filter(|&x| f(x)).count();
    let x = word("index", 8);
    let increment = binary("bvadd", &x, bv(8, 1));
    let below = |a, b| compare("bvult", a, bv(8, b));
    let vars = std::slice::from_ref(&x);
    cases.push(counted(
        "guard_wrapping_increment",
        vars,
        vec![below(increment, 8), not(below(x.clone(), 7))],
        count(|x| x.wrapping_add(1) < 8 && x >= 7),
    ));
    let masked = eq(binary("bvand", &x, bv(8, 0xf0)), bv(8, 0x30));
    let range = and(not(below(x.clone(), 0x30)), below(x.clone(), 0x40));
    cases.push(counted(
        "guard_mask_range",
        vars,
        vec![differs(masked.clone(), range)],
        count(|x| (x & 0xf0 == 0x30) != (0x30..0x40).contains(&x)),
    ));
    cases.push(counted(
        "guard_range_overlap",
        vars,
        vec![masked, below(x.clone(), 0x38)],
        count(|x| x & 0xf0 == 0x30 && x < 0x38),
    ));
    cases
}
