//! Counted solver models corresponding to `verald.sv`, adapted from Verald's
//! constrained-random patterns (`https://github.com/taichi-ishitani/verald`,
//! MIT license). All reference counts are computed independently of the solver.
use super::*;

pub(super) fn cases() -> Vec<Counted> {
    let mut cases = Vec::new();
    scalar_basics(&mut cases);
    orders_and_grids(&mut cases);
    wide_words(&mut cases);
    bus_and_axi(&mut cases);
    division_and_remainder(&mut cases);
    nested_and_projections(&mut cases);
    cases
}

fn or(a: Term, b: Term) -> Term {
    node(Sort::Bool, "or", vec![a, b])
}

fn or_all(terms: impl IntoIterator<Item = Term>) -> Term {
    terms.into_iter().reduce(or).unwrap_or_else(|| boolv(false))
}

fn zext(from: u32, to: u32, a: &Term) -> Term {
    if from == to {
        return a.clone();
    }
    node(
        Sort::Bv(to),
        format!("(_ zero_extend {})", to - from),
        vec![a.clone()],
    )
}

fn extract(hi: u32, lo: u32, a: &Term) -> Term {
    node(
        Sort::Bv(hi - lo + 1),
        format!("(_ extract {hi} {lo})"),
        vec![a.clone()],
    )
}

fn choose(n: u64, k: u64) -> BigUint {
    let mut num = BigUint::from(1u8);
    let mut den = BigUint::from(1u8);
    for i in 0..k {
        num *= n - i;
        den *= i + 1;
    }
    num / den
}

// Strict 3x3 grid with entries in 0..bound (0 <= x[r][c] < bound).
// Shifting y[r][c] = x[r][c] - r - c yields a weakly increasing 3x3 array in
// 0..=(bound - 5), counted by MacMahon's box plane-partition formula.
fn strict_grid_3x3(bound: u64) -> BigUint {
    let c = bound - 5;
    let mut num = BigUint::from(1u8);
    let mut den = BigUint::from(1u8);
    for i in 0..3u64 {
        for j in 0..3u64 {
            num *= i + j + c + 1;
            den *= i + j + 1;
        }
    }
    num / den
}

fn scalar_basics(cases: &mut Vec<Counted>) {
    let len = word("len", 32);
    cases.push(counted(
        "sv_verald_alone",
        std::slice::from_ref(&len),
        vec![
            sv(compare("bvule", bv(32, 1), len.clone())),
            sv(compare("bvule", len.clone(), bv(32, 32))),
        ],
        32u64,
    ));

    let beats = word("beats", 32);
    let rhs = extract(
        31,
        0,
        &binary(
            "bvlshr",
            &binary("bvadd", &zext(32, 33, &len), bv(33, 3)),
            bv(33, 2),
        ),
    );
    cases.push(counted(
        "sv_verald_narrow",
        &[len.clone(), beats.clone()],
        vec![
            sv(compare("bvule", bv(32, 1), len.clone())),
            sv(compare("bvule", len, bv(32, 32))),
            sv(eq(beats, rhs)),
        ],
        32u64,
    ));

    let addr = word("addr", 32);
    let size = word("size", 32);
    cases.push(counted(
        "sv_verald_sum",
        &[addr.clone(), size.clone()],
        vec![
            sv(eq(
                binary("bvadd", &zext(32, 33, &addr), zext(32, 33, &size)),
                bv(33, 0x1000),
            )),
            sv(compare("bvule", bv(32, 1), size.clone())),
            sv(compare("bvule", size, bv(32, 256))),
        ],
        256u64,
    ));

    let [b, c] = ["b", "c"].map(|n| word(n, 8));
    cases.push(counted(
        "sv_verald_sum_tied",
        &[b.clone(), c.clone()],
        vec![
            sv(eq(
                binary("bvadd", &zext(8, 9, &b), zext(8, 9, &c)),
                bv(9, 100),
            )),
            sv(compare("bvult", b, c)),
        ],
        50u64,
    ));

    let [x, y] = ["x", "y"].map(|n| word(n, 8));
    cases.push(counted(
        "sv_verald_pair",
        &[x.clone(), y.clone()],
        vec![
            sv(compare("bvule", x.clone(), bv(8, 7))),
            sv(compare("bvule", y.clone(), bv(8, 7))),
            sv(compare("bvult", x, y)),
        ],
        28u64,
    ));

    let addr64 = word("addr", 64);
    cases.push(counted(
        "sv_verald_mod_const",
        std::slice::from_ref(&addr64),
        vec![
            sv(eq(binary("bvlshr", &addr64, bv(64, 32)), bv(64, 0))),
            sv(eq(binary("bvand", &addr64, bv(64, 4095)), bv(64, 0))),
        ],
        1u64 << 20,
    ));

    let a32 = word("a", 32);
    cases.push(counted(
        "sv_verald_mask_fixed",
        std::slice::from_ref(&a32),
        vec![
            sv(eq(
                binary("bvand", &a32, bv(32, 0x00f0_0f0f)),
                bv(32, 0x0050_0101),
            )),
            sv(eq(binary("bvor", &a32, bv(32, 0x8000_0000)), a32.clone())),
        ],
        1u64 << 19,
    ));

    let len8 = word("len", 8);
    cases.push(counted(
        "sv_verald_mask_tied",
        &[addr.clone(), len8.clone()],
        vec![
            sv(eq(binary("bvand", &addr, bv(32, 0xfff)), bv(32, 0))),
            sv(compare("bvule", bv(8, 1), len8.clone())),
            sv(compare("bvule", len8.clone(), bv(8, 16))),
            sv(compare(
                "bvule",
                binary(
                    "bvadd",
                    &zext(32, 33, &addr),
                    binary("bvshl", &zext(8, 33, &len8), bv(33, 8)),
                ),
                bv(33, 0x10000),
            )),
        ],
        256u64,
    ));
}

fn orders_and_grids(cases: &mut Vec<Counted>) {
    let [a, b, c, d] = ["a", "b", "c", "d"].map(|n| word(n, 8));
    let mut ordered_count = 0u64;
    for va in 0..=9u8 {
        for vb in (va + 1)..=9 {
            if vb == 4 {
                continue;
            }
            for vc in vb..=9 {
                ordered_count += u64::from(9 - vc);
            }
        }
    }
    cases.push(counted(
        "sv_verald_ordered",
        &[a.clone(), b.clone(), c.clone(), d.clone()],
        vec![
            sv(compare("bvult", a.clone(), b.clone())),
            sv(compare("bvule", b.clone(), c.clone())),
            sv(compare("bvult", c.clone(), d.clone())),
            sv(compare("bvule", d.clone(), bv(8, 9))),
            sv(not(eq(b.clone(), bv(8, 4)))),
        ],
        ordered_count,
    ));

    let mut spaced_count = 0u64;
    for va in 0..=12u8 {
        for vb in (va + 2)..=12 {
            for vc in (vb + 2)..=12 {
                spaced_count += u64::from(12 - vc.saturating_sub(3) + 1);
            }
        }
    }
    cases.push(counted(
        "sv_verald_spaced",
        &[a.clone(), b.clone(), c.clone(), d.clone()],
        vec![
            sv(compare(
                "bvsle",
                binary("bvadd", &zext(8, 10, &a), bv(10, 2)),
                zext(8, 10, &b),
            )),
            sv(compare(
                "bvslt",
                binary("bvadd", &zext(8, 10, &b), bv(10, 1)),
                zext(8, 10, &c),
            )),
            sv(compare(
                "bvsle",
                binary("bvsub", &zext(8, 10, &c), bv(10, 3)),
                zext(8, 10, &d),
            )),
            sv(compare("bvule", d, bv(8, 12))),
            sv(compare("bvule", c, bv(8, 12))),
        ],
        spaced_count,
    ));

    let [pa, pb, pc, pd] = ["a", "b", "c", "d"].map(|n| word(n, 16));
    let poset_count: u64 = (0..999u64)
        .map(|vc| {
            let ds = 999 - vc;
            let abs = 999 * 1000 / 2 - vc * (vc + 1) / 2;
            ds * abs
        })
        .sum();
    cases.push(counted(
        "sv_verald_poset",
        &[pa.clone(), pb.clone(), pc.clone(), pd.clone()],
        vec![
            sv(compare("bvult", pa, pb.clone())),
            sv(compare("bvult", pc.clone(), pb.clone())),
            sv(compare("bvult", pc, pd.clone())),
            sv(compare("bvult", pb, bv(16, 1000))),
            sv(compare("bvult", pd, bv(16, 1000))),
        ],
        poset_count,
    ));

    let [nx, ny, nz] = ["x", "y", "z"].map(|n| word(n, 8));
    let mut near_count = 0u64;
    for vx in 0..=9u16 {
        for vy in 0..=9u16 {
            if vx <= vy + 2 && vy <= vx + 2 {
                near_count += u64::from(9 - vy);
            }
        }
    }
    cases.push(counted(
        "sv_verald_near",
        &[nx.clone(), ny.clone(), nz.clone()],
        vec![
            sv(compare(
                "bvule",
                zext(8, 10, &nx),
                binary("bvadd", &zext(8, 10, &ny), bv(10, 2)),
            )),
            sv(compare(
                "bvule",
                zext(8, 10, &ny),
                binary("bvadd", &zext(8, 10, &nx), bv(10, 2)),
            )),
            sv(compare("bvult", ny, nz.clone())),
            sv(compare("bvule", nz, bv(8, 9))),
            sv(compare("bvule", nx, bv(8, 9))),
        ],
        near_count,
    ));

    let s4: Vec<_> = (0..4).map(|i| word(&format!("l{i}"), 8)).collect();
    let mut s4_terms: Vec<_> = s4
        .iter()
        .map(|v| sv(compare("bvult", v.clone(), bv(8, 8))))
        .collect();
    for i in 0..3 {
        s4_terms.push(sv(compare("bvule", s4[i].clone(), s4[i + 1].clone())));
    }
    cases.push(counted("sv_verald_sorted_4", &s4, s4_terms, choose(11, 4)));

    for (name, len, width) in [
        ("sv_verald_array_8", 8usize, 10u32),
        ("sv_verald_array_16", 16, 16),
    ] {
        let arr: Vec<_> = (0..len).map(|i| word(&format!("l{i:02}"), width)).collect();
        let mut terms: Vec<_> = arr
            .iter()
            .map(|v| sv(compare("bvult", v.clone(), bv(width, 1000))))
            .collect();
        for i in 0..(len - 1) {
            terms.push(sv(compare("bvult", arr[i].clone(), arr[i + 1].clone())));
        }
        cases.push(counted(name, &arr, terms, choose(1000, len as u64)));
    }

    for (name, width, bound) in [
        ("sv_verald_grid_5b", 5u32, 30u64),
        ("sv_verald_grid_16b", 16, 1000),
    ] {
        let g: Vec<_> = (0..9).map(|i| word(&format!("x{i}"), width)).collect();
        let terms = vec![
            sv(compare("bvult", g[8].clone(), bv(width, bound))),
            sv(compare("bvult", g[0].clone(), g[1].clone())),
            sv(compare("bvult", g[1].clone(), g[2].clone())),
            sv(compare("bvult", g[3].clone(), g[4].clone())),
            sv(compare("bvult", g[4].clone(), g[5].clone())),
            sv(compare("bvult", g[6].clone(), g[7].clone())),
            sv(compare("bvult", g[7].clone(), g[8].clone())),
            sv(compare("bvult", g[0].clone(), g[3].clone())),
            sv(compare("bvult", g[3].clone(), g[6].clone())),
            sv(compare("bvult", g[1].clone(), g[4].clone())),
            sv(compare("bvult", g[4].clone(), g[7].clone())),
            sv(compare("bvult", g[2].clone(), g[5].clone())),
            sv(compare("bvult", g[5].clone(), g[8].clone())),
        ];
        cases.push(counted(name, &g, terms, strict_grid_3x3(bound)));
    }

    let mut span_vars = Vec::new();
    let mut span_terms = Vec::new();
    for i in 0..4 {
        let lo = word(&format!("lo{i}"), 8);
        let hi = word(&format!("hi{i}"), 8);
        span_terms.push(sv(compare("bvult", lo.clone(), hi.clone())));
        span_terms.push(sv(compare("bvult", hi.clone(), bv(8, 8))));
        span_vars.push(lo);
        span_vars.push(hi);
    }
    cases.push(counted(
        "sv_verald_spans_4",
        &span_vars,
        span_terms,
        28u64.pow(4),
    ));
}

fn wide_words(cases: &mut Vec<Counted>) {
    // 512-bit integers split into eight 64-bit limbs using natural per-field names.
    let a: Vec<_> = (0..8).map(|i| word(&format!("a_{i}"), 64)).collect();
    let b: Vec<_> = (0..8).map(|i| word(&format!("b_{i}"), 64)).collect();
    let c: Vec<_> = (0..8).map(|i| word(&format!("c_{i}"), 64)).collect();
    let mut ult = boolv(false);
    for i in 0..8 {
        ult = or(
            compare("bvult", a[i].clone(), b[i].clone()),
            and(eq(a[i].clone(), b[i].clone()), ult),
        );
    }
    let mut terms = vec![sv(ult)];
    for i in 0..8 {
        terms.push(sv(eq(c[i].clone(), binary("bvxor", &a[i], b[i].clone()))));
    }
    let vars: Vec<_> = a.into_iter().chain(b).chain(c).collect();
    let two_512 = BigUint::from(1u8) << 512usize;
    let wide_tied_count = (&two_512 * (&two_512 - 1u8)) >> 1usize;
    cases.push(counted(
        "sv_verald_wide_tied_512",
        &vars,
        terms,
        wide_tied_count,
    ));

    let m: Vec<_> = (0..8).map(|i| word(&format!("m_{i}"), 64)).collect();
    let mut mask_vars = m.clone();
    let mut mask_terms = vec![sv(or_all(m.iter().map(|l| not(eq(l.clone(), bv(64, 0))))))];
    for j in 0..4 {
        for (i, limb) in m.iter().enumerate() {
            let d = word(&format!("d{j}_{i}"), 64);
            mask_terms.push(sv(eq(binary("bvand", &d, limb.clone()), d.clone())));
            mask_vars.push(d);
        }
    }
    let wide_mask_count = BigUint::from(17u8).pow(512) - 1u8;
    cases.push(counted(
        "sv_verald_wide_mask_4x512",
        &mask_vars,
        mask_terms,
        wide_mask_count,
    ));
}

fn bus_and_axi(cases: &mut Vec<Counted>) {
    let size = word("size", 8);
    let addr = word("addr", 64);
    let align_mask = binary(
        "bvsub",
        &binary("bvshl", &bv(64, 1), zext(8, 64, &size)),
        bv(64, 1),
    );
    let aligned_count: u64 = (0..=7u32).map(|s| 1u64 << (32 - s)).sum();
    cases.push(counted(
        "sv_verald_aligned",
        &[size.clone(), addr.clone()],
        vec![
            sv(compare("bvule", size, bv(8, 7))),
            sv(eq(binary("bvlshr", &addr, bv(64, 32)), bv(64, 0))),
            sv(eq(binary("bvand", &addr, align_mask), bv(64, 0))),
        ],
        aligned_count,
    ));

    let op = word("op", 2);
    let [length, beats, atomic_op, code] =
        ["length", "beats", "atomic_op", "code"].map(|n| word(n, 32));
    let is_msg = eq(op.clone(), bv(2, 3));
    let is_atom = eq(op.clone(), bv(2, 2));
    let div4 = extract(
        31,
        0,
        &binary(
            "bvlshr",
            &binary("bvadd", &zext(32, 33, &length), bv(33, 3)),
            bv(33, 2),
        ),
    );
    let div2 = extract(
        31,
        0,
        &binary(
            "bvlshr",
            &binary("bvadd", &zext(32, 33, &length), bv(33, 1)),
            bv(33, 1),
        ),
    );
    cases.push(counted(
        "sv_verald_bus_req",
        &[
            op,
            length.clone(),
            beats.clone(),
            atomic_op.clone(),
            code.clone(),
        ],
        vec![
            sv(ite(
                is_msg.clone(),
                eq(length.clone(), bv(32, 0)),
                and(
                    compare("bvule", bv(32, 1), length.clone()),
                    compare("bvule", length, bv(32, 16)),
                ),
            )),
            sv(compare("bvule", beats.clone(), bv(32, 16))),
            sv(ite(
                is_msg.clone(),
                eq(beats.clone(), bv(32, 0)),
                ite(is_atom.clone(), eq(beats.clone(), div4), eq(beats, div2)),
            )),
            sv(ite(
                is_atom,
                eq(binary("bvlshr", &atomic_op, bv(32, 4)), bv(32, 0)),
                eq(atomic_op, bv(32, 0)),
            )),
            sv(ite(
                is_msg,
                eq(binary("bvlshr", &code, bv(32, 8)), bv(32, 0)),
                eq(code, bv(32, 0)),
            )),
        ],
        544u64,
    ));

    let cmd = word("cmd", 4);
    let [id, len, req_beats] = ["id", "len", "beats"].map(|n| word(n, 32));
    let offset = zext(2, 33, &extract(3, 2, &addr));
    let req_rhs = extract(
        31,
        0,
        &binary(
            "bvlshr",
            &binary(
                "bvadd",
                &binary("bvadd", &zext(32, 33, &len), offset),
                bv(33, 3),
            ),
            bv(33, 2),
        ),
    );
    cases.push(counted(
        "sv_verald_req_scalar",
        &[
            cmd.clone(),
            id.clone(),
            addr.clone(),
            len.clone(),
            req_beats.clone(),
        ],
        vec![
            sv(compare("bvule", bv(4, 1), cmd.clone())),
            sv(compare("bvule", cmd, bv(4, 8))),
            sv(eq(binary("bvlshr", &id, bv(32, 4)), bv(32, 0))),
            sv(eq(binary("bvlshr", &addr, bv(64, 32)), bv(64, 0))),
            sv(compare("bvule", bv(32, 1), len.clone())),
            sv(compare("bvule", len, bv(32, 32))),
            sv(eq(req_beats.clone(), req_rhs)),
            sv(compare("bvule", req_beats, bv(32, 32))),
        ],
        1u64 << 44,
    ));

    // AXI4 4 KiB boundary constraint (`tvip_axi_item::c_boundary_4kb`).
    let addr_lo = word("addr_lo", 12);
    let burst_length = word("burst_length", 9);
    let burst_size = word("burst_size", 6);
    let axi_count: u64 = [1u64, 2, 4, 8, 16, 32]
        .into_iter()
        .flat_map(|s| {
            (1..=256u64)
                .filter(move |&l| l * s <= 4096)
                .map(move |l| 4096 - (l - 1) * s)
        })
        .sum();
    let bs_in = or_all([1u64, 2, 4, 8, 16, 32].map(|v| eq(burst_size.clone(), bv(6, v))));
    let mask_4k = binary("bvsub", &bv(13, 0x1000), zext(6, 13, &burst_size));
    let boundary_mul = compare(
        "bvule",
        binary(
            "bvadd",
            &zext(13, 15, &binary("bvand", &zext(12, 13, &addr_lo), mask_4k)),
            binary(
                "bvmul",
                &zext(9, 15, &burst_length),
                zext(6, 15, &burst_size),
            ),
        ),
        bv(15, 4096),
    );
    let axi_vars = [addr_lo.clone(), burst_length.clone(), burst_size.clone()];
    cases.push(counted(
        "sv_verald_axi4_4kb_mul",
        &axi_vars,
        vec![
            sv(compare("bvule", bv(9, 1), burst_length.clone())),
            sv(compare("bvule", burst_length.clone(), bv(9, 256))),
            sv(bs_in),
            sv(boundary_mul),
        ],
        axi_count,
    ));

    let split_terms = or_all((0..6u32).map(|shift| {
        let bs = 1u64 << shift;
        let mask = 0x1000 - bs;
        and(
            eq(burst_size.clone(), bv(6, bs)),
            compare(
                "bvule",
                binary(
                    "bvadd",
                    &zext(12, 15, &binary("bvand", &addr_lo, bv(12, mask))),
                    binary(
                        "bvshl",
                        &zext(9, 15, &burst_length),
                        bv(15, u64::from(shift)),
                    ),
                ),
                bv(15, 4096),
            ),
        )
    }));
    cases.push(counted(
        "sv_verald_axi4_4kb_casesplit",
        &axi_vars,
        vec![
            sv(compare("bvule", bv(9, 1), burst_length.clone())),
            sv(compare("bvule", burst_length, bv(9, 256))),
            sv(split_terms),
        ],
        axi_count,
    ));
}

fn division_and_remainder(cases: &mut Vec<Counted>) {
    // `ModOdd`: a >= 100 && a % 3 == 1, encoded via hidden quotient q.
    let a = word("a", 16);
    let q = word("q", 16);
    cases.push(counted(
        "sv_verald_mod_odd",
        std::slice::from_ref(&a),
        vec![
            sv(compare("bvule", bv(16, 100), a.clone())),
            sv(compare("bvule", q.clone(), bv(16, 21844))),
            sv(eq(
                zext(16, 18, &a),
                binary(
                    "bvadd",
                    &binary("bvmul", &zext(16, 18, &q), bv(18, 3)),
                    bv(18, 1),
                ),
            )),
        ],
        21_812u64,
    ));

    // `Div` narrowed to its natural bit widths (12-bit x/q, 5-bit y/r).
    let x12 = word("x", 12);
    let y5 = word("y", 5);
    let q12 = word("q", 12);
    let r5 = word("r", 5);
    cases.push(counted(
        "sv_verald_div_narrow",
        &[x12.clone(), y5.clone(), q12.clone()],
        vec![
            sv(compare("bvule", bv(5, 1), y5.clone())),
            sv(compare("bvule", y5.clone(), bv(5, 16))),
            sv(compare("bvult", r5.clone(), y5.clone())),
            sv(eq(
                zext(12, 17, &x12),
                binary(
                    "bvadd",
                    &binary("bvmul", &zext(12, 17, &q12), zext(5, 17, &y5)),
                    zext(5, 17, &r5),
                ),
            )),
        ],
        65_536u64,
    ));

    // `Div` at full 32-bit width without explicit upper bounds on q and r.
    let [x32, y32, q32, r32] = ["x", "y", "q", "r"].map(|n| word(n, 32));
    cases.push(counted(
        "sv_verald_div_u32",
        &[x32.clone(), y32.clone(), q32.clone()],
        vec![
            sv(compare("bvult", x32.clone(), bv(32, 4096))),
            sv(compare("bvule", bv(32, 1), y32.clone())),
            sv(compare("bvule", y32.clone(), bv(32, 16))),
            sv(compare("bvult", r32.clone(), y32.clone())),
            sv(eq(
                zext(32, 64, &x32),
                binary(
                    "bvadd",
                    &binary("bvmul", &zext(32, 64, &q32), zext(32, 64, &y32)),
                    zext(32, 64, &r32),
                ),
            )),
        ],
        65_536u64,
    ));
}

fn nested_and_projections(cases: &mut Vec<Counted>) {
    let x = word("x", 8);
    let y = word("y", 16);
    let skewed_terms = vec![
        sv(compare("bvult", x.clone(), bv(8, 4))),
        sv(ite(
            eq(x.clone(), bv(8, 0)),
            eq(y.clone(), bv(16, 1234)),
            compare("bvult", y.clone(), bv(16, 2000)),
        )),
    ];
    cases.push(counted(
        "sv_verald_skewed_joint",
        &[x.clone(), y.clone()],
        skewed_terms.clone(),
        6001u64,
    ));
    cases.push(counted(
        "sv_verald_skewed_x",
        std::slice::from_ref(&x),
        skewed_terms,
        4u64,
    ));

    let z = word("z", 8);
    let q = word("q", 7);
    let contradiction = and(
        compare("bvult", y.clone(), bv(16, 10)),
        compare("bvult", bv(16, 20), y.clone()),
    );
    let holes_terms = vec![
        sv(compare("bvult", x.clone(), bv(8, 4))),
        sv(compare("bvult", z.clone(), bv(8, 4))),
        sv(compare("bvule", q.clone(), bv(7, 65))),
        sv(eq(
            zext(16, 17, &y),
            binary(
                "bvadd",
                &binary("bvmul", &zext(7, 17, &q), bv(17, 1000)),
                bv(17, 7),
            ),
        )),
        sv(compare(
            "=>",
            eq(x.clone(), bv(8, 1)),
            contradiction.clone(),
        )),
        sv(compare(
            "=>",
            eq(binary("bvadd", &zext(8, 9, &x), zext(8, 9, &z)), bv(9, 5)),
            contradiction,
        )),
    ];
    cases.push(counted(
        "sv_verald_holes_joint",
        &[x.clone(), z.clone(), y],
        holes_terms.clone(),
        660u64,
    ));
    cases.push(counted("sv_verald_holes_xz", &[x, z], holes_terms, 10u64));

    let [op, length, beats] = ["op", "length", "beats"].map(|n| word(n, 8));
    cases.push(counted(
        "sv_verald_op_len",
        &[op.clone(), length.clone(), beats.clone()],
        vec![
            sv(compare("bvult", op.clone(), bv(8, 4))),
            sv(ite(
                eq(op, bv(8, 0)),
                eq(length.clone(), bv(8, 0)),
                and(
                    compare("bvule", bv(8, 1), length.clone()),
                    compare("bvule", length.clone(), bv(8, 16)),
                ),
            )),
            sv(eq(
                beats,
                extract(
                    7,
                    0,
                    &binary(
                        "bvlshr",
                        &binary("bvadd", &zext(8, 9, &length), bv(9, 1)),
                        bv(9, 1),
                    ),
                ),
            )),
        ],
        49u64,
    ));

    // Nested `Packet` with wrapped `foreach` conjunction and independent `len`.
    let len = word("len", 8);
    let [dmin, dmax] = ["dmin", "dmax"].map(|n| word(n, 8));
    let mut vars = vec![len.clone(), dmin.clone(), dmax.clone()];
    let mut terms = vec![
        sv(compare("bvule", bv(8, 1), len.clone())),
        sv(compare("bvule", len, bv(8, 2))),
        sv(compare("bvule", dmin.clone(), dmax.clone())),
        sv(compare("bvult", dmax.clone(), bv(8, 20))),
        sv(compare("bvult", bv(8, 5), dmin)),
    ];
    let mut foreach_eqs = Vec::new();
    for i in 0..3 {
        let bmin = word(&format!("bmin{i}"), 8);
        let bmax = word(&format!("bmax{i}"), 8);
        terms.push(sv(compare("bvule", bmin.clone(), bmax.clone())));
        terms.push(sv(compare("bvult", bmax.clone(), bv(8, 20))));
        foreach_eqs.push(sv(eq(bmax.clone(), dmax.clone())));
        vars.push(bmin);
        vars.push(bmax);
    }
    terms.push(sv(all(foreach_eqs)));
    let packet_count: u64 = 2 * (6..20u64).map(|dm| (dm - 5) * (dm + 1).pow(3)).sum::<u64>();
    cases.push(counted(
        "sv_verald_packet_nested",
        &vars,
        terms,
        packet_count,
    ));
}
