//! Scalar models of selected public verification constraints. See the crate
//! README for source snapshots, fixed configuration and omitted fields.
use super::*;

pub(super) fn add(cases: &mut Vec<Counted>) {
    tilelink(cases);
    riscv(cases);
}

// Four-lane OpenTitan TL-UL request. Count set bits without widening beyond
// three bits. The largest possible result is four.
fn pop4(x: &Term) -> Term {
    (0..4)
        .map(|i| {
            let bit = node(Sort::Bv(1), format!("(_ extract {i} {i})"), vec![x.clone()]);
            node(Sort::Bv(3), "(_ zero_extend 2)", vec![bit])
        })
        .reduce(|a, b| binary("bvadd", &a, b))
        .unwrap()
}

fn tilelink(cases: &mut Vec<Counted>) {
    let opcode = word("opcode", 3);
    let addr = word("addr", 32);
    let size = word("size", 2);
    let mask = word("mask", 4);
    let offset = node(Sort::Bv(2), "(_ extract 1 0)", vec![addr.clone()]);
    let extend = |t| node(Sort::Bv(4), "(_ zero_extend 2)", vec![t]);
    let bytes = binary("bvshl", &bv(4, 1), extend(size.clone()));
    let ones = binary(
        "bvsub",
        &binary("bvshl", &bv(4, 1), bytes.clone()),
        bv(4, 1),
    );
    let active = binary("bvshl", &ones, extend(offset.clone()));
    let transitions = binary("bvxor", &mask, binary("bvshl", &mask, bv(4, 1)));
    let terms = vec![
        sv(not(all([0, 1, 4]
            .map(|op| not(eq(opcode.clone(), bv(3, op))))
            .to_vec()))),
        sv(compare("bvule", size.clone(), bv(2, 2))),
        sv(eq(
            binary("bvand", &extend(offset), binary("bvsub", &bytes, bv(4, 1))),
            bv(4, 0),
        )),
        sv(eq(binary("bvand", &mask, active), mask.clone())),
        sv(compare("bvule", pop4(&transitions), bv(3, 2))),
        sv(compare(
            "=>",
            eq(opcode.clone(), bv(3, 0)),
            eq(
                pop4(&mask),
                node(Sort::Bv(3), "(_ extract 2 0)", vec![bytes]),
            ),
        )),
    ];
    // Per aligned address, Get and PutPartial allow the empty mask and
    // every contiguous run. PutFull allows just the active mask.
    let choices = 4 * (2 * 2 + 1) + 2 * (2 * 4 + 1) + (2 * 11 + 1);
    cases.push(counted(
        "sv_tl_request",
        &[opcode.clone(), size.clone(), addr, mask],
        terms.clone(),
        (choices as u64) << 30,
    ));
    cases.push(counted("sv_tl_opcode_size", &[opcode, size], terms, 9u64));

    let timing = ["a_len", "d_len", "a_delay", "d_delay"].map(|n| word(n, 32));
    let mut terms = Vec::new();
    for (i, v) in timing.iter().enumerate() {
        let (lo, hi) = if i < 2 { (1, 10) } else { (0, 50) };
        terms.push(sv(compare("bvule", bv(32, lo), v.clone())));
        terms.push(sv(compare("bvule", v.clone(), bv(32, hi))));
    }
    cases.push(counted(
        "sv_tl_timing",
        &timing,
        terms,
        10 * 10 * 51 * 51u64,
    ));
}

fn riscv(cases: &mut Vec<Counted>) {
    let sp = word("sp", 5);
    let tp = word("tp", 5);
    let mut terms = vec![sv(not(eq(sp.clone(), tp.clone())))];
    for reg in [&sp, &tp] {
        for id in [0, 1, 3] {
            terms.push(sv(not(eq(reg.clone(), bv(5, id)))));
        }
    }
    cases.push(counted(
        "sv_riscv_sp_tp",
        &[sp.clone(), tp.clone()],
        terms.clone(),
        29 * 28u64,
    ));
    terms.push(sv(eq(sp.clone(), bv(5, 2))));
    cases.push(counted("sv_riscv_fixed_sp", &[sp, tp], terms, 28u64));

    // ZERO, RA, GP, sp, tp, scratch and two PMP registers occupy x0..x7.
    let regs = ["gpr0", "gpr1", "gpr2", "gpr3"].map(|n| word(n, 5));
    let mut terms = distinct(&regs);
    for reg in &regs {
        for id in 0..8 {
            terms.push(sv(not(eq(reg.clone(), bv(5, id)))));
        }
    }
    cases.push(counted("sv_riscv_gpr", &regs, terms, 24 * 23 * 22 * 21u64));

    // One main program and three subprograms, at least ten instructions
    // each. For total >= 40, distribute total-40 among four labeled slots.
    let slots = ["main", "sub0", "sub1", "sub2"].map(|n| word(n, 32));
    let sum = slots
        .iter()
        .cloned()
        .reduce(|x, y| binary("bvadd", &x, y))
        .unwrap();
    for (name, total, count) in [
        ("sv_riscv_program", 100, 63 * 62 * 61 / 6u64),
        ("sv_riscv_program_tight", 40, 1),
        ("sv_riscv_program_impossible", 39, 0),
    ] {
        let mut terms = vec![sv(eq(sum.clone(), bv(32, total)))];
        for slot in &slots {
            terms.push(sv(compare("bvsle", bv(32, 10), slot.clone())));
            terms.push(sv(compare("bvsle", slot.clone(), bv(32, total))));
        }
        cases.push(counted(name, &slots, terms, count));
    }
}
