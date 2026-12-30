//! Same symbolic scalar semantics and proof obligations for the two native
//! targets. Target-specific instructions are handled in the parent modules.
use super::*;
use MInst::*;
use smt::{Exit, State};

pub(super) type Path = State<VReg, Bv>;

pub(super) fn word(value: u64) -> Bv {
    Bv::literal(64, value)
}

pub(super) fn offset(bytes: i32) -> usize {
    usize::try_from(bytes).expect("negative simulation offset") * 8
}

fn load(path: &Path, q: &mut Query, base: BaseReg, at: i32, size: OpSize) -> Bv {
    assert_eq!(base, BaseReg::SimState);
    path.load(q, "mem", offset(at), size.bytes() as usize * 8)
        .resize(64, false)
}

fn compare(k: CmpKind, x: &Bv, y: &Bv) -> String {
    use CmpKind::*;
    let op = match k {
        Eq => "=",
        Ne => "distinct",
        LtU => "bvult",
        LeU => "bvule",
        GtU => "bvugt",
        GeU => "bvuge",
        LtS => "bvslt",
        LeS => "bvsle",
        GtS => "bvsgt",
        GeS => "bvsge",
    };
    format!("({op} {x} {y})")
}

fn instruction(q: &mut Query, p: &mut Path, inst: &MInst) {
    let r = &p.regs;
    let low = |x: Bv| x.resize(32, false).resize(64, false);
    // Before legalization SMT's zero/sign fill models the MIR contract.
    // After legalization only the surrounding guard provides that behavior.
    let shift = |x: VReg, op: &str, y: &Bv| {
        if LEGALIZED_SHIFTS {
            r[&x].binary(op, &y.binary("bvand", &word(63)))
        } else {
            r[&x].binary(op, y)
        }
    };
    let flag = |cond: String| Bv::select(&cond, &word(1), &word(0));
    let value = match *inst {
        LoadImm { value, .. } => word(value),
        Mov { src, .. } => r[&src].clone(),
        Mov32 { src, .. } => low(r[&src].clone()),
        Load {
            base, offset, size, ..
        } => load(p, q, base, offset, size),
        Store {
            base,
            offset: at,
            src,
            size,
        } => {
            assert_eq!(base, BaseReg::SimState);
            let data = r[&src].resize(size.bytes() as usize * 8, false);
            p.store(q, "mem", offset(at), &data);
            return;
        }
        Add { lhs, rhs, .. } => r[&lhs].binary("bvadd", &r[&rhs]),
        Sub { lhs, rhs, .. } => r[&lhs].binary("bvsub", &r[&rhs]),
        Mul { lhs, rhs, .. } => r[&lhs].binary("bvmul", &r[&rhs]),
        And { lhs, rhs, .. } => r[&lhs].binary("bvand", &r[&rhs]),
        Or { lhs, rhs, .. } => r[&lhs].binary("bvor", &r[&rhs]),
        Xor { lhs, rhs, .. } => r[&lhs].binary("bvxor", &r[&rhs]),
        Add32 { lhs, rhs, .. } => low(r[&lhs].binary("bvadd", &r[&rhs])),
        Sub32 { lhs, rhs, .. } => low(r[&lhs].binary("bvsub", &r[&rhs])),
        Mul32 { lhs, rhs, .. } => low(r[&lhs].binary("bvmul", &r[&rhs])),
        And32 { lhs, rhs, .. } => low(r[&lhs].binary("bvand", &r[&rhs])),
        Or32 { lhs, rhs, .. } => low(r[&lhs].binary("bvor", &r[&rhs])),
        Xor32 { lhs, rhs, .. } => low(r[&lhs].binary("bvxor", &r[&rhs])),
        Shl { lhs, rhs, .. } => shift(lhs, "bvshl", &r[&rhs]),
        Shr { lhs, rhs, .. } => shift(lhs, "bvlshr", &r[&rhs]),
        Sar { lhs, rhs, .. } => shift(lhs, "bvashr", &r[&rhs]),
        ShlImm { src, imm, .. } => shift(src, "bvshl", &word(imm.into())),
        ShrImm { src, imm, .. } => shift(src, "bvlshr", &word(imm.into())),
        SarImm { src, imm, .. } => shift(src, "bvashr", &word(imm.into())),
        AndImm { src, imm, .. } => r[&src].binary("bvand", &word(imm)),
        AndImm32 { src, imm, .. } => r[&src].binary("bvand", &word(imm.into())),
        OrImm { src, imm, .. } => r[&src].binary("bvor", &word(imm)),
        AddImm { src, imm, .. } => r[&src].binary("bvadd", &word(imm as u64)),
        SubImm { src, imm, .. } => r[&src].binary("bvsub", &word(imm as u64)),
        BitNot { src, .. } => Bv::new(64, format!("(bvnot {})", r[&src])),
        Neg { src, .. } => Bv::new(64, format!("(bvneg {})", r[&src])),
        Cmp { lhs, rhs, kind, .. } => flag(compare(kind, &r[&lhs], &r[&rhs])),
        CmpImm { lhs, imm, kind, .. } => flag(compare(kind, &r[&lhs], &word(imm as u64))),
        Select {
            cond,
            true_val,
            false_val,
            ..
        } => Bv::select(&r[&cond].nonzero(), &r[&true_val], &r[&false_val]),
        CmpSelect {
            lhs,
            rhs,
            kind,
            true_val,
            false_val,
            ..
        } => Bv::select(
            &compare(kind, &r[&lhs], &r[&rhs]),
            &r[&true_val],
            &r[&false_val],
        ),
        CmpImmSelect {
            lhs,
            imm,
            kind,
            true_val,
            false_val,
            ..
        } => Bv::select(
            &compare(kind, &r[&lhs], &word(imm as u64)),
            &r[&true_val],
            &r[&false_val],
        ),
        _ => match target_inst(q, p, inst) {
            Some(x) => x,
            None => return,
        },
    };
    assert_eq!(value.width, 64);
    assert!(p.regs.insert(inst.def().unwrap(), q.bind(value)).is_none());
}

fn execute(q: &mut Query, f: &MFunction) -> Vec<Exit> {
    let mut todo = vec![(f.blocks[0].id, None, Path::new())];
    let mut exits = vec![];
    while let Some((id, pred, mut p)) = todo.pop() {
        p.enter(id.0 as usize);
        let block = f.blocks.iter().find(|b| b.id == id).unwrap();
        for phi in &block.phis {
            let mut sources = phi.sources.iter().filter(|(from, _)| Some(*from) == pred);
            let src = sources.next().unwrap().1;
            assert!(sources.next().is_none());
            let val = p.regs[&src].clone();
            assert!(p.regs.insert(phi.dst, val).is_none());
        }
        let (term, body) = block.insts.split_last().unwrap();
        for inst in body {
            instruction(q, &mut p, inst);
        }
        match *term {
            Return => exits.push(p.exit(0)),
            ReturnError { code } => {
                assert_ne!(code, 0);
                exits.push(p.exit(code));
            }
            Jump { target } => todo.push((target, Some(id), p)),
            Branch {
                true_bb, false_bb, ..
            }
            | BranchPred {
                true_bb, false_bb, ..
            } => {
                let r = &p.regs;
                let cond = match *term {
                    Branch { cond, .. } => r[&cond].nonzero(),
                    BranchPred { predicate, .. } => match predicate {
                        BranchPredicate::Compare { lhs, rhs, kind } => {
                            compare(kind, &r[&lhs], &r[&rhs])
                        }
                        BranchPredicate::CompareImm { lhs, imm, kind } => {
                            compare(kind, &r[&lhs], &word(imm as u64))
                        }
                        BranchPredicate::MemoryNonZero { base, offset, size } => {
                            load(&p, q, base, offset, size).nonzero()
                        }
                        #[allow(unreachable_patterns)]
                        other => target_predicate(&p, other),
                    },
                    _ => unreachable!(),
                };
                let (yes, no) = p.split(&cond);
                todo.push((true_bb, Some(id), yes));
                todo.push((false_bb, Some(id), no));
            }
            _ => panic!("unsupported MIR terminator {term:?}"),
        }
    }
    exits
}

fn equivalent(a: &MFunction, b: &MFunction) -> Result<(), String> {
    let mut q = Query::default();
    let before = execute(&mut q, a);
    let after = execute(&mut q, b);
    q.check(&before, &after)
}

fn block(id: u32, insts: Vec<MInst>) -> MBlock {
    let mut b = MBlock::new(BlockId(id));
    b.insts = insts;
    b
}

fn build(n: u32, blocks: Vec<MBlock>) -> MFunction {
    let mut regs = VRegAllocator::new();
    let mut spills = vec![];
    for _ in 0..n {
        regs.alloc();
        spills.push(SpillDesc::transient());
    }
    let mut f = function(regs, spills);
    f.blocks = blocks;
    f
}

fn read(dst: u32, offset: i32, size: OpSize) -> MInst {
    Load {
        dst: VReg(dst),
        base: BaseReg::SimState,
        offset,
        size,
    }
}
fn write(src: u32, offset: i32, size: OpSize) -> MInst {
    Store {
        src: VReg(src),
        base: BaseReg::SimState,
        offset,
        size,
    }
}

fn diamond(kind: CmpKind) -> MFunction {
    use OpSize::S64;
    let mut join = block(3, vec![write(5, 16, S64), Return]);
    join.phis.push(PhiNode {
        dst: VReg(5),
        sources: vec![(BlockId(1), VReg(3)), (BlockId(2), VReg(4))],
    });
    build(
        6,
        vec![
            block(
                0,
                vec![
                    read(0, 0, S64),
                    read(1, 8, S64),
                    Cmp {
                        dst: VReg(2),
                        lhs: VReg(0),
                        rhs: VReg(1),
                        kind,
                    },
                    Branch {
                        cond: VReg(2),
                        true_bb: BlockId(1),
                        false_bb: BlockId(2),
                    },
                ],
            ),
            block(
                1,
                vec![
                    Mov {
                        dst: VReg(3),
                        src: VReg(0),
                    },
                    Jump { target: BlockId(3) },
                ],
            ),
            block(
                2,
                vec![
                    Mov {
                        dst: VReg(4),
                        src: VReg(1),
                    },
                    Jump { target: BlockId(3) },
                ],
            ),
            join,
        ],
    )
}

fn scalar(value: u64) -> MFunction {
    use OpSize::S64;
    let mut insts = vec![
        read(0, 0, S64),
        LoadImm {
            dst: VReg(1),
            value,
        },
    ];
    for (i, make) in [
        |dst, lhs, rhs| Add { dst, lhs, rhs },
        |dst, lhs, rhs| Sub { dst, lhs, rhs },
        |dst, lhs, rhs| Mul { dst, lhs, rhs },
        |dst, lhs, rhs| And { dst, lhs, rhs },
        |dst, lhs, rhs| Or { dst, lhs, rhs },
        |dst, lhs, rhs| Xor { dst, lhs, rhs },
        |dst, lhs, rhs| Add32 { dst, lhs, rhs },
        |dst, lhs, rhs| Sub32 { dst, lhs, rhs },
        |dst, lhs, rhs| Mul32 { dst, lhs, rhs },
        |dst, lhs, rhs| And32 { dst, lhs, rhs },
        |dst, lhs, rhs| Or32 { dst, lhs, rhs },
        |dst, lhs, rhs| Xor32 { dst, lhs, rhs },
        |dst, lhs, rhs| Shl { dst, lhs, rhs },
        |dst, lhs, rhs| Shr { dst, lhs, rhs },
        |dst, lhs, rhs| Sar { dst, lhs, rhs },
    ]
    .into_iter()
    .enumerate()
    {
        let id = i as u32 + 2;
        insts.push(make(VReg(id), VReg(0), VReg(1)));
        insts.push(write(id, id as i32 * 8, S64));
    }
    insts.push(Return);
    build(17, vec![block(0, insts)])
}

fn prove(mut f: MFunction) -> bool {
    prepare(&mut f);
    let mut optimized = f.clone();
    optimize(&mut optimized);
    equivalent(&f, &optimized)
        .unwrap_or_else(|model| panic!("{model}\n{:?}\n=>\n{:?}", f.blocks, optimized.blocks));
    f.blocks.len() != optimized.blocks.len()
        || f.blocks
            .iter()
            .zip(&optimized.blocks)
            .any(|(a, b)| a.insts != b.insts)
}

#[test]
#[ignore = "requires z3"]
fn formal_mir_integer_and_shifts() {
    let mut changes = 0;
    for k in [
        0,
        1,
        2,
        7,
        31,
        32,
        63,
        64,
        65,
        127,
        0x8000_0000,
        0xffff_ffff,
        1 << 63,
        u64::MAX,
    ] {
        changes += usize::from(prove(scalar(k)));
    }
    assert!(changes >= 8);
}

#[test]
#[ignore = "requires z3"]
fn formal_mir_variable_shifts() {
    use OpSize::S64;
    for make in [
        |dst, lhs, rhs| Shl { dst, lhs, rhs },
        |dst, lhs, rhs| Shr { dst, lhs, rhs },
        |dst, lhs, rhs| Sar { dst, lhs, rhs },
    ] {
        let insts = vec![
            read(0, 0, S64),
            read(1, 8, S64),
            make(VReg(2), VReg(0), VReg(1)),
            write(2, 16, S64),
            Return,
        ];
        let f = build(3, vec![block(0, insts)]);
        if LEGALIZED_SHIFTS {
            let mut guarded = f.clone();
            prepare(&mut guarded);
            // Omitting the guard exposes a raw shift by count modulo 64.
            assert!(equivalent(&guarded, &f).is_err());
        }
        prove(f);
    }
}

#[test]
#[ignore = "requires z3"]
fn formal_mir_comparisons() {
    use CmpKind::*;
    use OpSize::S64;
    for kind in [Eq, Ne, LtU, LeU, GtU, GeU, LtS, LeS, GtS, GeS] {
        prove(diamond(kind));
        for value in [0, 0x8000_0000, u64::MAX] {
            let insts = vec![
                read(0, 0, S64),
                LoadImm {
                    dst: VReg(1),
                    value,
                },
                read(2, 8, S64),
                Cmp {
                    dst: VReg(3),
                    lhs: VReg(0),
                    rhs: VReg(1),
                    kind,
                },
                Select {
                    dst: VReg(4),
                    cond: VReg(3),
                    true_val: VReg(0),
                    false_val: VReg(2),
                },
                write(4, 16, S64),
                Return,
            ];
            assert!(prove(build(5, vec![block(0, insts)])));
        }
    }
}

#[test]
#[ignore = "requires z3"]
fn formal_mir_memory_and_masks() {
    use OpSize::*;
    for size in [S8, S16, S32, S64] {
        for start in [0, 1, 4, 7, 8] {
            let insts = vec![
                read(0, 16, S64),
                write(0, 0, S64),
                read(1, start, size),
                write(1, 24, S64),
                Return,
            ];
            prove(build(2, vec![block(0, insts)]));
        }
    }
    for shift in [0, 1, 7, 31, 32, 56, 63] {
        let insts = vec![
            read(0, 0, S64),
            LoadImm {
                dst: VReg(1),
                value: shift,
            },
            Shr {
                dst: VReg(2),
                lhs: VReg(0),
                rhs: VReg(1),
            },
            LoadImm {
                dst: VReg(3),
                value: 255,
            },
            And {
                dst: VReg(4),
                lhs: VReg(2),
                rhs: VReg(3),
            },
            write(4, 8, S64),
            Return,
        ];
        assert!(prove(build(5, vec![block(0, insts)])));
    }
    // The x86 optimizer switches to a different pipeline above 40 vregs.
    let mut insts = vec![read(0, 0, S64)];
    for i in 1..48 {
        insts.push(AndImm {
            dst: VReg(i),
            src: VReg(i - 1),
            imm: !(1 << (i % 31)),
        });
    }
    insts.extend([write(47, 8, S64), Return]);
    assert!(prove(build(48, vec![block(0, insts)])));
}

#[test]
#[ignore = "requires z3"]
fn formal_mir_rejects_mutations() {
    let f = diamond(CmpKind::LtS);
    assert!(equivalent(&f, &diamond(CmpKind::LtU)).is_err());
    let mut bad = f.clone();
    bad.blocks[3].insts[1] = ReturnError { code: 1 };
    assert!(equivalent(&f, &bad).is_err());
    bad.blocks[3].insts = vec![write(5, 17, OpSize::S64), Return];
    assert!(equivalent(&f, &bad).is_err());
}

// Exercise the actual target's KnownBits transfer functions before later
// cleanup can hide a bad mask. Low bits are fixed despite unknown high bits
// and a carry into the first unknown bit.
#[test]
#[ignore = "requires z3"]
fn formal_mir_known_bits() {
    use OpSize::S64;
    for n in [1, 7, 8, 15, 16, 31] {
        let mask = (1u64 << n) - 1;
        let insts = vec![
            read(0, 0, S64),
            read(1, 8, S64),
            OrImm {
                dst: VReg(2),
                src: VReg(0),
                imm: mask,
            },
            AndImm {
                dst: VReg(3),
                src: VReg(1),
                imm: !mask,
            },
            Add {
                dst: VReg(4),
                lhs: VReg(2),
                rhs: VReg(3),
            },
            AddImm {
                dst: VReg(5),
                src: VReg(4),
                imm: 1,
            },
            AndImm {
                dst: VReg(6),
                src: VReg(5),
                imm: mask,
            },
            write(6, 16, S64),
            write(5, 24, S64),
            Return,
        ];
        let mut f = build(7, vec![block(0, insts)]);
        prepare(&mut f);
        let mut folded = f.clone();
        super::super::known_bits::fold(&mut folded);
        assert_ne!(f.blocks[0].insts, folded.blocks[0].insts);
        equivalent(&f, &folded).unwrap();
    }
}
