//! OpenTitan DMA copies. Keep absolute addresses in the query and
//! derive the reference count independently in relative coordinates.
use super::*;

#[derive(Clone, Copy)]
enum Mode {
    Cross { wrap: bool },
    Local,
    System { random_bases: bool },
}

fn extend(x: &Term) -> Term {
    node(Sort::Bv(64), "(_ zero_extend 32)", vec![x.clone()])
}

fn aligned(x: &Term) -> Term {
    sv(eq(
        node(Sort::Bv(2), "(_ extract 1 0)", vec![x.clone()]),
        bv(2, 0),
    ))
}

const LAST: u64 = u32::MAX as u64;
const MAX_BASE: u64 = u64::MAX - LAST;

pub(super) fn cases(cases: &mut Vec<Counted>) {
    for (label, mode) in [
        ("cross", Mode::Cross { wrap: false }),
        ("wrap", Mode::Cross { wrap: true }),
        ("local", Mode::Local),
        (
            "fixed",
            Mode::System {
                random_bases: false,
            },
        ),
        ("soc", Mode::System { random_bases: true }),
    ] {
        let total = word("total", 32);
        let chunk = word("chunk", 32);
        let mut fields = vec![total.clone(), chunk.clone()];
        let mut terms = vec![
            sv(compare("bvult", bv(32, 0), chunk.clone())),
            sv(compare("bvult", chunk.clone(), total.clone())),
            sv(at_most(&total, 1024)),
            aligned(&chunk),
        ];
        let [src, dst] = ["src", "dst"].map(|name| {
            let addr = word(name, 64);
            terms.push(aligned(&addr));
            fields.push(addr.clone());
            if let Mode::System { random_bases } = mode {
                let base = if random_bases {
                    let x = word(&format!("{name}_base"), 64);
                    fields.push(x.clone());
                    terms.push(sv(compare("bvule", x.clone(), bv(64, MAX_BASE))));
                    terms.push(aligned(&x));
                    x
                } else {
                    bv(
                        64,
                        if name == "src" {
                            0x1234_1234_0000_2020
                        } else {
                            0x4321_4321_0001_8080
                        },
                    )
                };
                terms.push(sv(compare("bvule", base.clone(), addr.clone())));
                let offset = binary("bvsub", &addr, base);
                let room = binary("bvsub", &bv(32, LAST), total.clone());
                terms.push(sv(compare("bvule", offset.clone(), extend(&room))));
                offset
            } else {
                terms.push(sv(eq(
                    node(Sort::Bv(32), "(_ extract 63 32)", vec![addr.clone()]),
                    bv(32, 0),
                )));
                addr
            }
        });
        if let Mode::Cross { wrap } = mode {
            terms.push(sv(compare("bvule", src.clone(), bv(64, 4096))));
            let room = binary("bvsub", &bv(64, 4096), src);
            terms.push(sv(compare("bvule", extend(&chunk), room.clone())));
            if !wrap {
                terms.push(sv(compare("bvule", extend(&total), room)));
            }
        } else {
            let end = |x: &Term| binary("bvadd", &binary("bvadd", x, extend(&total)), bv(64, 16));
            terms.push(sv(compare(
                "or",
                compare("bvult", end(&src), dst.clone()),
                compare("bvult", end(&dst), src.clone()),
            )));
        }
        let (joint, sizes) = counts(mode);
        cases.push(counted(
            format!("sv_dma_{label}"),
            &fields,
            terms.clone(),
            joint,
        ));
        cases.push(counted(
            format!("sv_dma_{label}_sizes"),
            &fields[..2],
            terms,
            sizes,
        ));
    }
}

fn counts(mode: Mode) -> (BigUint, u64) {
    let mut sizes = 0;
    let mut joint = 0u128;
    for total in 5..=1024u64 {
        for chunk in (4..total).step_by(4) {
            sizes += 1;
            let pairs = match mode {
                Mode::Cross { wrap } => {
                    let span = if wrap { chunk } else { total };
                    ((4096 - span) / 4 + 1) * (1 << 30)
                }
                Mode::Local | Mode::System { .. } => {
                    let last = if matches!(mode, Mode::Local) {
                        LAST
                    } else {
                        LAST - total
                    };
                    // From the aligned positions remove the minimum forbidden
                    // spacing. Choose two distinct positions in either order.
                    let n = last / 4 + 1 - (total + 16) / 4;
                    n * (n - 1)
                }
            };
            joint += u128::from(pairs);
        }
    }
    let bases = if matches!(mode, Mode::System { random_bases: true }) {
        MAX_BASE / 4 + 1
    } else {
        1
    };
    (BigUint::from(joint) * bases * bases, sizes)
}
