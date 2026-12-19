//! Fixed configurations of SV transaction and instruction constraints.
//! Source links, parameter choices and omitted policies are in the README.
use super::*;
mod dma;

pub(super) fn cases() -> Vec<Counted> {
    let mut cases = Vec::new();
    spi(&mut cases);
    i2c(&mut cases);
    jtag(&mut cases);
    pages(&mut cases);
    jump(&mut cases);
    axi(&mut cases);
    dma::cases(&mut cases);
    cases
}

fn inside(x: &Term, bits: u32, set: &[u64]) -> Term {
    not(all(set
        .iter()
        .map(|&v| not(eq(x.clone(), bv(bits, v))))
        .collect()))
}

fn at_most(x: &Term, hi: u64) -> Term {
    compare("bvule", x.clone(), bv(32, hi))
}

fn spi(cases: &mut Vec<Counted>) {
    let kind = word("kind", 2);
    let write = word("write", 1);
    let lanes = word("lanes", 3);
    let clocks = word("clocks", 32);
    let duration = word("duration", 32);
    let mut terms = vec![
        sv(inside(&kind, 2, &[0, 1, 2])),
        sv(inside(&lanes, 3, &[0, 1, 2, 4])),
        sv(compare(
            "=>",
            eq(write.clone(), bv(1, 1)),
            eq(lanes.clone(), bv(3, 1)),
        )),
    ];
    for (mode, x) in [(1, &clocks), (2, &duration)] {
        let zero = eq(x.clone(), bv(32, 0));
        terms.push(sv(ite(
            eq(kind.clone(), bv(2, mode)),
            and(not(zero.clone()), at_most(x, 1000)),
            zero,
        )));
    }
    // Normal transfers have two zeros. Each dummy mode varies one counter.
    // Reads permit all four lane values, writes only one.
    let vars = [kind, write, lanes, clocks, duration];
    cases.push(counted(
        "sv_spi_transfer",
        &vars,
        terms.clone(),
        2001 * 5u64,
    ));
    cases.push(counted(
        "sv_spi_mode_write",
        &vars[..2],
        terms.clone(),
        6u64,
    ));
    cases.push(counted("sv_spi_timers", &vars[3..], terms.clone(), 2001u64));
    terms.push(sv(eq(vars[1].clone(), bv(1, 1))));
    terms.push(sv(eq(vars[2].clone(), bv(3, 4))));
    cases.push(counted("sv_spi_quad_write", &vars, terms, 0u64));
}

fn i2c(cases: &mut Vec<Counted>) {
    let byte = word("fbyte", 8);
    let [read, stop, cont] = ["read", "stop", "rcont"].map(|name| word(name, 1));
    let mut terms = vec![
        sv(compare("bvule", byte.clone(), bv(8, 127))),
        sv(compare(
            "=>",
            eq(read.clone(), bv(1, 1)),
            not(eq(stop.clone(), cont.clone())),
        )),
    ];
    // On writes all four flag pairs are possible. Reads admit two.
    let vars = [byte, read, stop, cont];
    cases.push(counted("sv_i2c_request", &vars, terms.clone(), 128 * 6u64));
    cases.push(counted("sv_i2c_flags", &vars[1..], terms.clone(), 6u64));
    cases.push(counted(
        "sv_i2c_stop_continue",
        &vars[2..],
        terms.clone(),
        4u64,
    ));
    terms.extend(vars[1..].iter().map(|x| sv(eq(x.clone(), bv(1, 1)))));
    cases.push(counted("sv_i2c_read_conflict", &vars, terms, 0u64));
}

fn jtag(cases: &mut Vec<Counted>) {
    let [ir, dr, count, cycle] =
        ["ir_len", "dr_len", "dr_pause_count", "dr_pause_cycle"].map(|n| word(n, 32));
    let pause = and(not(at_most(&count, 0)), not(at_most(&dr, 3)));
    let valid = and(
        not(at_most(&cycle, 0)),
        compare("bvule", cycle.clone(), binary("bvsub", &dr, bv(32, 3))),
    );
    let terms = vec![
        sv(at_most(&ir, 5)),
        sv(at_most(&dr, 32)),
        sv(at_most(&count, 40)),
        sv(not(and(at_most(&ir, 0), at_most(&dr, 0)))),
        sv(ite(pause, valid, at_most(&cycle, 0))),
    ];
    // For any DR length, count zero permits cycle zero. Each positive
    // count offers either a single zero or the DR length minus three slots.
    let total = (0..=32u64)
        .map(|len| {
            let ir_choices = if len == 0 { 5 } else { 6 };
            ir_choices * (1 + 40 * len.saturating_sub(3).max(1))
        })
        .sum::<u64>();
    let vars = [ir, dr, count, cycle];
    cases.push(counted("sv_jtag_pause", &vars, terms.clone(), total));
    cases.push(counted(
        "sv_jtag_lengths",
        &vars[..2],
        terms.clone(),
        6 * 33 - 1u64,
    ));
    cases.push(counted(
        "sv_jtag_count_cycle",
        &vars[2..],
        terms.clone(),
        1 + 40 * 30u64,
    ));
    cases.push(counted("sv_jtag_cycle", &vars[3..], terms, 30u64));
}

fn pages(cases: &mut Vec<Counted>) {
    for (name, n, limit, shared) in [
        ("pair", 2, 4, false),
        ("full", 8, 8, false),
        ("sparse", 8, 1024, false),
        ("shared", 5, 16, true),
    ] {
        let ids = (0..n)
            .map(|i| word(&format!("page{i}"), 32))
            .collect::<Vec<_>>();
        let regs = (0..n)
            .map(|i| word(&format!("rs1_{i}"), 5))
            .collect::<Vec<_>>();
        let mut terms = distinct(&regs);
        for reg in &regs {
            for id in 0..8 {
                terms.push(sv(not(eq(reg.clone(), bv(5, id)))));
            }
        }
        for id in &ids {
            terms.push(sv(compare("bvult", id.clone(), bv(32, limit))));
        }
        if shared {
            terms.extend(ids.windows(2).map(|w| sv(eq(w[0].clone(), w[1].clone()))));
        } else {
            terms.extend(distinct(&ids));
        }
        let permutations = |k: u64| (0..n).fold(BigUint::from(1u8), |v, i| v * (k - i));
        let pages = if shared {
            BigUint::from(limit)
        } else {
            permutations(limit)
        };
        let mut vars = ids;
        vars.extend(regs);
        cases.push(counted(
            format!("sv_riscv_pages_{name}"),
            &vars,
            terms,
            pages * permutations(24),
        ));
    }
}

fn jump(cases: &mut Vec<Counted>) {
    for compressed in [false, true] {
        let reg = word("gpr", 5);
        let imm = word("imm", 32);
        let mixed = word("mixed", 32);
        let mut terms = vec![
            sv(not(inside(&reg, 5, &[0, 1, 2, 3]))),
            sv(compare(
                "bvsle",
                bv(32, (-1023i32) as u32 as u64),
                imm.clone(),
            )),
            sv(compare("bvsle", imm.clone(), bv(32, 1023))),
            sv(compare("bvule", bv(32, 5), mixed.clone())),
            sv(at_most(&mixed, 10)),
        ];
        if compressed {
            terms.push(sv(eq(imm.clone(), bv(32, 0))));
        }
        let name = if compressed {
            "sv_riscv_jump_compressed"
        } else {
            "sv_riscv_jump"
        };
        cases.push(counted(
            name,
            &[reg, imm, mixed],
            terms,
            28 * 6 * if compressed { 1u64 } else { 2047 },
        ));
    }
}

// PULP AXI generator, 64-bit data and a single region within one page.
// Widen LEN before adding one so that 255 still describes 256 beats.
fn axi(cases: &mut Vec<Counted>) {
    for (label, end, max_len) in [("short", 63u64, 15u64), ("page", 4095, 255)] {
        let addr = word("addr", 32);
        let len = word("len", 8);
        let size = word("size", 3);
        let wrap = word("wrap", 1);
        let extend = |x: Term, bits| node(Sort::Bv(32), format!("(_ zero_extend {bits})"), vec![x]);
        let beats = binary("bvadd", &extend(len.clone(), 24), bv(32, 1));
        let span = binary("bvshl", &beats, extend(size.clone(), 29));
        let terms = vec![
            sv(compare("bvule", len.clone(), bv(8, max_len))),
            sv(compare("bvule", size.clone(), bv(3, 3))),
            sv(compare(
                "=>",
                eq(wrap.clone(), bv(1, 1)),
                inside(&len, 8, &[1, 3, 7, 15]),
            )),
            sv(at_most(&addr, end)),
            sv(at_most(&binary("bvadd", &addr, span), end)),
        ];
        // Count feasible control tuples, then sum legal starting addresses.
        // The generator bounds the exclusive end by the region endpoint.
        let mut controls = 0u64;
        let mut total = 0u64;
        for beats in 1..=max_len + 1 {
            for bytes in [1, 2, 4, 8] {
                let span = beats * bytes;
                if span <= end {
                    let modes = 1 + u64::from([2, 4, 8, 16].contains(&beats));
                    controls += modes;
                    total += modes * (end + 1 - span);
                }
            }
        }
        let vars = [wrap, len, size, addr];
        cases.push(counted(
            format!("sv_axi_{label}"),
            &vars,
            terms.clone(),
            total,
        ));
        cases.push(counted(
            format!("sv_axi_{label}_control"),
            &vars[..3],
            terms.clone(),
            controls,
        ));
        cases.push(counted(
            format!("sv_axi_{label}_addr"),
            &vars[3..],
            terms,
            end,
        ));
    }
}
